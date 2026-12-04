//! 审稿 in the window: the record of `wisp_core::referee` as a column beside the conversation. It begins on the
//! home page (the start 审一份稿件: a file, the side the person is on, the way of reviewing (`Setup`) and, when one
//! is written, the journal the manuscript is sent to), which makes
//! a conversation, takes the file in as its paper (a PDF) or its manuscript (a Word file) and hands the steps to the
//! background as `Refereeing::next_job` gives them (`referee_pump`). `referee_back` writes what came of one and
//! hands out the next; the record is kept after every step (`Store::save_refereeing`), so the column is there again
//! when its library is opened.
//!
//! The column is read by parts (`Shown`): one referee's report at a time, what the journal named published of late
//! with the manuscript set beside it, and what a strict review looked up. What
//! the person does is `Cmd::Referee(Do)`: strike a comment out, go to the sentence it is about in the PDF, hand a
//! comment or the whole record to the conversation, ask for a referee of their own.

use crate::app::{Cmd, Library, Talk, Workspace};
use crate::explore::Held;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::{collections::{HashMap, HashSet}, path::PathBuf, sync::Arc};
use wisp_core::ai;
use wisp_core::referee::{self, Angle, Comment, Differ, Entry, Kind, Looked, Mode, Outcome, Outside, Plan, Progress, Referee, Refereeing, Script, Standing, State, Support, Verdict};
use wisp_core::settings::Task;

/// Steps done at once: the readings of a strict review and the parts of its reference list go side by side, one
/// asking the model and the other Crossref.
const AT_ONCE: usize = 6;
/// How wide the report is read at most, in its column.
const READ_W: f32 = 720.;
/// How wide a comment's number is, at the type's size: the same for C3 and C12, so every title starts at one line.
const NUMBER_W: f32 = 34.;

/// What the home page's box holds of a review before it starts: the side the person is on, and the way of reviewing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub angle: Angle,
    pub mode: Mode,
}

/// Which part of the record the column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The editor's reading: what the manuscript does and claims.
    Brief,
    /// A referee's report, by the referee's number.
    Referee(usize),
    /// What a strict review looked up: the reference list, citing sentences, earlier work.
    Checks,
    /// The journal the manuscript is sent to: its articles of the manuscript's kind, and the manuscript beside them.
    Journal,
}

/// What the person can do with a review.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Hand out no more steps; those under way come back.
    Stop,
    /// Go on, the steps that did not come tried again.
    Go,
    Show(Shown),
    /// Strike a comment out, or take it up again.
    Cut(usize, bool),
    /// The field for a referee of one's own, open or closed.
    Own(bool),
    /// What the field holds is asked to review.
    AddOwn,
    /// Go to a page of the manuscript, at a sentence.
    Goto(usize, String),
    /// Go to the sentence a comment is about, by the comment's number: that comment is the one marked as at.
    Place(usize),
    /// A comment's detail (the sentence it is about, what would answer it) unfolded, or folded again.
    Detail(usize),
    /// Hand a comment, or the whole record, to the conversation: a chip at its box.
    Hand(Option<usize>),
    /// Hand the whole record over and ask for what the person's side wants of it.
    Digest,
    /// The record as text, to the clipboard.
    Copy,
    /// The column beside the conversation, or closed so the conversation has the page.
    Beside(bool),
}

/// A library's review as the window holds it.
pub(crate) struct Reviewing {
    pub run: Refereeing,
    /// The plan of a review whose file is still being taken in: `run` is made once it is.
    pub pending: Option<Plan>,
    /// The manuscript's text, read from the library when a step first needs it.
    script: Option<Arc<Script>>,
    /// Steps handed out and not yet back.
    pub out: usize,
    pub stopped: bool,
    /// Why nothing can be done: the file gave no text.
    pub error: String,
    /// What is being done for the steps under way, in words.
    doing: HashMap<usize, String>,
    /// How many entries each part of the reference list under way has looked up so far.
    looking: HashMap<usize, usize>,
    /// Steps that did not come (the network) and wait to be tried again.
    held: Held<Outcome>,
    shown: Option<Shown>,
    /// The comment whose sentence was gone to last: its card is marked, so the PDF beside says which one it shows.
    at: Option<usize>,
    /// That card is to be scrolled to in the next frame: opening the PDF beside narrows the report and moves it.
    reach: bool,
    /// The comments whose detail is unfolded.
    open: HashSet<usize>,
    /// Closed with its ×: the conversation has the page, and its header brings the column back.
    pub away: bool,
    own: Entity<TextInput>,
    adding: bool,
    /// Something was done since the window has it: its end is worth saying.
    pub ran: bool,
    scroll: ScrollHandle,
    _heard: Subscription,
}

impl Reviewing {
    fn new(run: Refereeing, pending: Option<Plan>, window: &mut Window, cx: &mut Context<Workspace>) -> Reviewing {
        let own = cx.new(|cx| TextInput::new("这位审稿人是谁？如「生物统计学家」，回车请他来审", cx));
        let heard = cx.subscribe_in(&own, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => this.run_referee(Do::AddOwn, window, cx),
            InputEvent::Cancel => this.run_referee(Do::Own(false), window, cx),
            _ => {}
        });
        // Read back with steps waiting, it waits for the person: opening a library asks nothing of a model.
        let stopped = pending.is_none() && !run.queue().is_empty();
        Reviewing { run, pending, script: None, out: 0, stopped, error: String::new(), doing: HashMap::new(), looking: HashMap::new(), held: Held::default(), shown: None, at: None, reach: false, open: HashSet::new(), away: false, own, adding: false, ran: false, scroll: ScrollHandle::new(), _heard: heard }
    }

    /// Whether it is at work: its file being taken in, steps under way, the next about to be handed out, or steps
    /// waiting to be tried again that the network kept from coming.
    pub fn busy(&self) -> bool {
        self.error.is_empty() && (self.pending.is_some() || self.out > 0 || !self.held.waiting.is_empty() || (!self.stopped && !self.run.queue().is_empty()))
    }

    /// What was held goes back into the queue.
    fn put_back(&mut self, held: Vec<(usize, Outcome)>) {
        for (step, outcome) in held {
            self.doing.remove(&step);
            self.run.put_back(step, outcome);
        }
    }

    /// The part on show: the one chosen; else the first report that has something to read, and until one has, the
    /// editor's reading.
    fn showing(&self) -> Shown {
        let chosen = self.shown.filter(|shown| match shown {
            Shown::Brief => true,
            Shown::Referee(id) => self.run.referee(*id).is_some(),
            Shown::Checks => self.run.plan.mode == Mode::Picky,
            Shown::Journal => referee::venue(&self.run.plan.journal).is_some(),
        });
        let written = |referee: &&Referee| referee.report.verdict != Verdict::Unsaid || !referee.report.comments.is_empty();
        chosen.or_else(|| self.run.referees.iter().find(written).map(|referee| Shown::Referee(referee.id))).unwrap_or(Shown::Brief)
    }
}

/// The manuscript a review is of, read from its library: the pages of its paper's full text, or the sections of
/// its manuscript.
fn script_of(lib: &Library, run: &Refereeing) -> Result<Script, String> {
    if !run.paper.is_empty() {
        let pages = lib.store.paper_pages(&run.paper).map_err(|err| format!("{err:#}"))?.unwrap_or_default();
        if pages.iter().map(|page| page.trim().len()).sum::<usize>() < 400 { return Err(t("这份 PDF 没有读出文字（多半是扫描件）。先在它的 PDF 页做文字识别，再回来点继续。").into()) }
        return Ok(Script::paged(&run.title, &pages));
    }
    let Some(manuscript) = lib.writing.manuscripts.iter().find(|m| m.id == run.manuscript) else { return Err(t("这份稿件已经不在这次对话里了。").into()) };
    let sections: Vec<(String, String)> = manuscript.sections.iter().filter(|section| !section.body.trim().is_empty()).map(|section| (section.name.clone(), section.body.clone())).collect();
    if sections.is_empty() { return Err(t("这份稿件里没有读出文字。").into()) }
    Ok(Script::sectioned(&run.title, sections))
}

/// What is being done for a step, in a few words.
fn doing_words(kind: Kind, progress: &Progress) -> String {
    match progress {
        Progress::Asking if kind == Kind::Read => t("通读稿件，安排审稿人…").into(),
        Progress::Asking if kind == Kind::Verdict => t("写总评…").into(),
        Progress::Asking => t("正在读稿、写意见…").into(),
        Progress::Entry(done, total) => tf!("核对参考文献 {} / {}", "Looking up references {} / {}", done + 1, total),
        Progress::Abstract(done, total) => tf!("读被引文献的摘要 {} / {}", "Reading the abstracts of what is cited {} / {}", done + 1, total),
        Progress::Claims(sentences) => tf!("对照 {} 句引用和被引文献的摘要…", "Setting {} citing sentences beside abstracts…", sentences),
        Progress::Searching(query) => tf!("检索：{}", "Searching: {}", query.query),
        Progress::Judging(hits) => tf!("读 {} 篇摘要…", "Reading {} abstracts…", hits),
    }
}

/// What a kind of step is called in the strip of a strict review.
fn step_label(kind: Kind, of: usize) -> &'static str {
    match kind {
        Kind::Read => "通读",
        Kind::Review => "审稿",
        Kind::Lens => referee::LENSES.get(of).map_or("", |lens| lens.1),
        Kind::References => "参考文献",
        Kind::Claims => "引用对照",
        Kind::Novelty => "已有工作",
        Kind::Verdict => "总评",
        Kind::Journal => "期刊对照",
    }
}

fn verdict_label(verdict: Verdict) -> &'static str {
    verdict.label()
}

fn differ_words(differ: &Differ) -> String {
    match differ {
        Differ::Year(written, record) => tf!("年份写的是 {}，查到的记录是 {}", "The year is written {}; the record found says {}", written, record),
        Differ::Author(family) => tf!("查到的记录第一作者是 {}，这一条里没有这个姓", "The record found has {} as first author, a name this entry does not say", family),
    }
}

/// A journal as the window names it: its name, and its metrics when the table of journals has them.
fn journal_words(name: &str) -> String {
    let Some(venue) = referee::venue(name) else { return String::new() };
    let metrics = wisp_core::journals::find(name).map(crate::library::journal_line).unwrap_or_default();
    if metrics.is_empty() { venue.name } else { format!("{} · {metrics}", venue.name) }
}

/// Under the home page's box while 审稿 is chosen: what sending sets going, and what a journal's name was taken for.
pub(crate) fn setup_line(setup: Setup, has_file: bool, journal: &str) -> String {
    if !has_file { return t("先附上要审的稿件（PDF 或 Word 文件）；框里可以写想让审稿人特别看的地方，也可以不写").into() }
    if let Some(venue) = referee::venue(journal) {
        // The line has room for a name and one number: the rest of the journal's metrics are on the review's own page.
        let impact = wisp_core::journals::find(journal).and_then(|journal| journal.impact_text()).map_or(String::new(), |impact| format!(" · IF {impact}"));
        return if venue.known { tf!("{}{}：先找它近三年发表的同类文章，审稿人按它们的水平衡量稿件", "{}{}: its articles of the last three years on the same matter are looked for, and the referees measure the manuscript by them", venue.name, impact) } else { tf!("期刊表里没有「{}」：照这个名字到 Europe PMC 找它近三年的文章", "The journal table has no “{}”: Europe PMC is asked for its last three years under this name", venue.name) };
    }
    match setup.mode {
        Mode::Quick => tf!("发送后先通读稿件，再请 {} 位专长不同的审稿人各自独立审，一两分钟出报告", "On send the manuscript is read, then {} referees of different fields review it independently; a minute or two", Plan::default().referees),
        Mode::Picky => t("发送后请一位严格的审稿人分几遍细读，并核对参考文献、引用和已有工作，要几分钟").into(),
    }
}

impl Workspace {
    /// Whether the review's column stands beside the library's conversation.
    pub(crate) fn referee_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.refereeing.as_ref().is_some_and(|rv| !rv.away))
    }

    /// The review a library just opened was last left with.
    pub(crate) fn referee_take_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().filter(|lib| lib.refereeing.is_none()).and_then(|lib| lib.store.refereeings().ok()).and_then(|runs| runs.into_iter().next()) else { return };
        let reviewing = Reviewing::new(run, None, window, cx);
        if let Some(lib) = self.lib.as_mut() { lib.refereeing = Some(reviewing) }
    }

    /// From the home page's box: a conversation is made for the manuscript and the file taken into it; the review
    /// starts once it is in (`referee_start`).
    pub(crate) fn referee_begin(&mut self, file: PathBuf, setup: Setup, journal: String, note: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("审稿需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "Refereeing needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let stem = file.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let info = match wisp_core::libraries::create_draft(&self.root, &tf!("审稿：{}", "Review: {}", stem)) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        let language = if crate::i18n::is_english() { "en" } else { "zh" };
        let plan = Plan { angle: setup.angle, mode: setup.mode, language: language.into(), note: ui::one_line(&note), journal: ui::one_line(&journal), ..Default::default() };
        let reviewing = Reviewing::new(Refereeing::default(), Some(plan), window, cx);
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == info.id) else { return };
        lib.refereeing = Some(reviewing);
        // The file is taken in as any first question's is; its end comes to `draft_file_done`, which starts the review.
        self.home.waiting = Some((info.id.clone(), 1));
        if crate::comments::is_word(&file) { self.import_manuscript_files(vec![file], cx) } else { self.draft_take_pdf(info.id.clone(), file, cx) }
        cx.notify();
    }

    /// The file of a review is in (or could not be): the record is made of what the conversation now holds, and
    /// the first step handed out. Whether this conversation was waiting to be reviewed.
    pub(crate) fn referee_start(&mut self, library: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == library) else { return false };
        let Some(plan) = lib.refereeing.as_mut().and_then(|rv| rv.pending.take()) else { return false };
        // What was taken in: the conversation's manuscript when the file was a Word file, else its paper.
        let manuscript = lib.writing.current().filter(|m| m.sections.iter().any(|section| !section.body.trim().is_empty())).map(|m| (m.id.clone(), m.title.clone()));
        let paper = lib.papers.iter().max_by(|a, b| a.added_at.cmp(&b.added_at)).map(|paper| (paper.id.clone(), paper.title.clone()));
        let mut run = Refereeing { plan: plan.clone(), ..Default::default() };
        match (manuscript, paper) {
            (Some((id, title)), _) => (run.manuscript, run.title) = (id, title),
            (None, Some((id, title))) => (run.paper, run.title) = (id, title),
            (None, None) => {
                if let Some(rv) = lib.refereeing.as_mut() { rv.error = t("稿件没有读进来，审稿没有开始。").into() }
                cx.notify();
                return true;
            }
        }
        let made = script_of(lib, &run).map(|script| {
            let mut made = Refereeing::new(&script, plan);
            (made.paper, made.manuscript) = (run.paper.clone(), run.manuscript.clone());
            (made, Arc::new(script))
        });
        let Some(rv) = lib.refereeing.as_mut() else { return true };
        match made {
            Ok((made, script)) => (rv.run, rv.script, rv.stopped) = (made, Some(script), false),
            Err(error) => (rv.run, rv.error) = (Refereeing { id: wisp_core::model::new_id("V"), ..run }, error),
        }
        self.referee_pump(cx);
        true
    }

    /// The field for a referee of one's own, filled by a scripted step.
    #[cfg(debug_assertions)]
    pub(crate) fn referee_own_words(&mut self, words: &str, cx: &mut Context<Self>) {
        if let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) { rv.own.update(cx, |input, cx| input.set_text(words, cx)) }
    }

    /// Hand steps to the background while some can be done and fewer than `AT_ONCE` are out, and keep the record.
    fn referee_pump(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        // The manuscript's text, read once for the steps to come.
        let read = match lib.refereeing.as_ref() {
            Some(rv) if rv.script.is_none() && rv.pending.is_none() && !rv.stopped && !rv.run.queue().is_empty() => Some(script_of(lib, &rv.run)),
            _ => None,
        };
        let Some(rv) = lib.refereeing.as_mut() else { return };
        match read {
            Some(Ok(script)) => rv.script = Some(Arc::new(script)),
            Some(Err(error)) => (rv.error, rv.stopped) = (error, true),
            None => {}
        }
        let mut jobs = vec![];
        if let Some(script) = rv.script.clone() {
            while !rv.stopped && rv.out + jobs.len() < AT_ONCE {
                let Some(job) = rv.run.next_job() else { break };
                jobs.push((job, script.clone()));
            }
        }
        rv.out += jobs.len();
        if !jobs.is_empty() { rv.ran = true }
        let run = rv.run.id.clone();
        for (job, script) in jobs {
            let (step, kind) = (job.step, job.kind);
            rv.doing.insert(step, doing_words(kind, &Progress::Asking));
            let (said, heard) = async_channel::unbounded::<Progress>();
            let profile = profile.clone();
            let work = cx.background_executor().spawn(async move {
                let fetch = |url: &str| wisp_net::get_text(url);
                let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
                let report = |progress: Progress| { let _ = said.try_send(progress); };
                referee::work(&job, &script, &Outside { fetch: &fetch, ask: &ask }, &report)
            });
            // What is being done, as it is said: on the column while it is on show, kept for it when it is not.
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                while let Ok(progress) = heard.recv().await {
                    if this.update(cx, |this, cx| this.referee_heard(&at, &of, step, kind, &progress, cx)).is_err() { break }
                }
            }).detach();
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                let outcome = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.referee_back(&of, step, outcome, cx)));
            }).detach();
        }
        self.referee_keep(cx);
    }

    /// A step's progress was said, for the library on show or one left at work.
    fn referee_heard(&mut self, library: &str, run: &str, step: usize, kind: Kind, progress: &Progress, cx: &mut Context<Self>) {
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| self.parked.iter_mut().find(|lib| lib.info.id == library));
        let Some(rv) = lib.and_then(|lib| lib.refereeing.as_mut()).filter(|rv| rv.run.id == run) else { return };
        // Only of a step still out: one that came back meanwhile has nothing under way to say.
        if let Some(doing) = rv.doing.get_mut(&step) {
            *doing = doing_words(kind, progress);
            if let Progress::Entry(done, _) = progress { rv.looking.insert(step, *done); }
        }
        cx.notify();
    }

    /// A step came back: what it came to goes into the record, and the next steps are handed out.
    fn referee_back(&mut self, run: &str, step: usize, outcome: Outcome, cx: &mut Context<Self>) {
        let Some(rv) = self.lib.as_mut().and_then(|lib| lib.refereeing.as_mut()).filter(|rv| rv.run.id == run) else { return };
        rv.out = rv.out.saturating_sub(1);
        rv.doing.remove(&step);
        rv.looking.remove(&step);
        // Not come because the network or the service was not there: that says nothing of the manuscript. The step
        // waits and is tried again, and what waits for it (the verdict) is not written without it; stopped, it waits
        // for the person.
        let outcome = match outcome.unreached().map(String::from) {
            Some(_) if rv.stopped => {
                rv.run.put_back(step, outcome);
                return self.referee_keep(cx);
            }
            Some(why) => match rv.held.hold(step, &why, outcome) {
                Ok(wait) => {
                    rv.doing.insert(step, t("没有做成，等一会儿再试").into());
                    if let Some((wait, turn)) = wait {
                        let (library, run) = (self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default(), run.to_string());
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(wait).await;
                            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.referee_wake(&run, turn, cx)));
                        }).detach();
                    }
                    return self.referee_pump(cx);
                }
                Err(outcome) => outcome,
            },
            None => outcome,
        };
        rv.held.came(step);
        rv.run.finish(step, outcome);
        self.referee_pump(cx);
    }

    /// The wait for the network is over: what was held goes back into the queue and is handed out again.
    fn referee_wake(&mut self, run: &str, turn: usize, cx: &mut Context<Self>) {
        let Some(rv) = self.lib.as_mut().and_then(|lib| lib.refereeing.as_mut()).filter(|rv| rv.run.id == run) else { return };
        let back = rv.held.wake(turn);
        if back.is_empty() { return }
        rv.put_back(back);
        self.referee_pump(cx);
    }

    /// Keep the record in the library as it stands.
    fn referee_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rv) = lib.refereeing.as_ref().filter(|rv| !rv.run.id.is_empty()) else { return cx.notify() };
        if let Err(err) = lib.store.save_refereeing(&rv.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    pub(crate) fn run_referee(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(rv) = lib.refereeing.as_mut() else { return };
        match what {
            Do::Stop => {
                rv.stopped = true;
                let held = rv.held.let_go(false);
                rv.put_back(held);
            }
            Do::Go => {
                (rv.stopped, rv.error) = (false, String::new());
                // What waits for the network is tried now, and what did not come is done again.
                let held = rv.held.let_go(true);
                rv.put_back(held);
                rv.run.retry();
                return self.referee_pump(cx);
            }
            Do::Show(shown) => {
                if rv.shown != Some(shown) { rv.scroll = ScrollHandle::new() }
                rv.shown = Some(shown);
                return cx.notify();
            }
            Do::Cut(id, cut) => rv.run.cut(id, cut),
            Do::Own(open) => {
                rv.adding = open;
                if open { rv.own.read(cx).focus(window) } else { window.focus(&self.focus) }
                return cx.notify();
            }
            Do::AddOwn => {
                let role = rv.own.read(cx).text().trim().to_string();
                rv.adding = false;
                rv.own.update(cx, |input, cx| input.set_text("", cx));
                let Some(id) = rv.run.add_referee(&role) else { return cx.notify() };
                (rv.shown, rv.stopped) = (Some(Shown::Referee(id)), false);
                return self.referee_pump(cx);
            }
            Do::Place(id) => {
                let Some((page, quote)) = rv.run.comments().find(|comment| comment.id == id).and_then(|comment| Some((comment.page?, comment.quote.clone()))) else { return };
                self.run_referee(Do::Goto(page, quote), window, cx);
                let Some(rv) = self.lib.as_mut().and_then(|lib| lib.refereeing.as_mut()) else { return };
                rv.at = Some(id);
                rv.open.insert(id);
                rv.reach = true;
                return cx.notify();
            }
            Do::Detail(id) => {
                if !rv.open.remove(&id) { rv.open.insert(id); }
                return cx.notify();
            }
            Do::Goto(page, quote) => {
                // A place that is no comment's (a row of 核对): no card is the one shown beside any more.
                rv.at = None;
                let paper = rv.run.paper.clone();
                // A PDF: its page, at the sentence. A Word file: the manuscript, which stands where the report did.
                if !paper.is_empty() { return self.run(Cmd::GotoFile(paper, None, Some(page), quote), window, cx) }
                rv.away = true;
                lib.writing.away = false;
                // The part a comment names is the n-th section with text, as the manuscript was read.
                let section = lib.writing.manuscripts.iter().find(|m| m.id == rv.run.manuscript).and_then(|m| m.sections.iter().filter(|section| !section.body.trim().is_empty()).nth(page.saturating_sub(1))).map(|section| section.id.clone());
                if let Some(section) = section { self.run(Cmd::WriteSection(section), window, cx) }
                return cx.notify();
            }
            Do::Hand(comment) => {
                let text = match comment {
                    Some(id) => rv.run.referees.iter().find_map(|referee| referee.report.comments.iter().find(|comment| comment.id == id).map(|comment| comment_in_words(&rv.run, referee, comment))).unwrap_or_default(),
                    None => rv.run.record(),
                };
                if text.is_empty() { return }
                lib.library_chat.input.read(cx).focus(window);
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Do::Digest => {
                let (text, request) = (rv.run.record(), rv.run.digest_request());
                lib.library_chat.input.update(cx, |input, cx| input.set_text(t(request), cx));
                self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
                return self.ask_library(cx);
            }
            Do::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(rv.run.record()));
                return self.say(t("审稿记录已复制。"), cx);
            }
            Do::Beside(show) => {
                rv.away = !show;
                return cx.notify();
            }
        }
        self.referee_keep(cx);
    }

    /// The assistant's page with the review beside the conversation.
    pub(crate) fn render_with_referee(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.render_referee(self.beside_width(width), window, cx);
        self.render_beside_conversation(width, column, window, cx)
    }

    /// The review's column: its head, the field for a referee of one's own, and the record read by parts.
    fn render_referee(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return div() };
        let run = &rv.run;
        let busy = rv.busy();
        let (major, minor) = run.counts();
        let (done, total) = run.progress();
        let read = run.brief.is_some();
        let written = run.referees.iter().filter(|referee| referee.report.verdict != Verdict::Unsaid || !referee.report.comments.is_empty()).count();
        let state = if rv.pending.is_some() {
            t("正在读入稿件…").to_string()
        } else if !rv.error.is_empty() {
            t("没有开始").to_string()
        } else if rv.stopped && rv.out > 0 {
            t("正在停下：等正在做的做完").to_string()
        } else if !rv.held.waiting.is_empty() {
            tn!("{n} 步没有做成，等着再试", "{n} did not come and will be tried again", rv.held.waiting.len(), "step")
        } else if busy && !read {
            t("编辑正在通读稿件，安排审稿人").to_string()
        } else if busy && run.plan.mode == Mode::Quick {
            tf!("{} 位审稿人 · 写完 {} 位", "{} referees · {} done", run.referees.len(), written)
        } else if busy {
            tf!("挑刺 · 第 {} / {} 步", "Strict · step {} of {}", (done + 1).min(total), total)
        } else if rv.stopped && !run.queue().is_empty() {
            tf!("已停下 · 重要 {} · 次要 {}", "Stopped · {} major · {} minor", major, minor)
        } else {
            tf!("重要 {} · 次要 {}", "{} major · {} minor", major, minor)
        };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Referee(cmd), cx));
        let waiting = !run.queue().is_empty() || run.retriable();
        let title = if run.title.is_empty() { t("审稿").to_string() } else { run.title.clone() };
        let head = ui::column_head()
            .child(ui::icon("scan-text", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ui::one_line(&title))))
                .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(state)))
            .when(busy && rv.pending.is_none(), |d| d.child(act("referee-stop", "pause", t("停下：正在做的做完，不再做下一步").into(), Do::Stop, self, cx)))
            .when(!busy && waiting && rv.pending.is_none(), |d| d.child(act("referee-go", "play", t("继续").into(), Do::Go, self, cx)))
            .when(read, |d| d.child(act("referee-own", "plus", t("再请一位审稿人").into(), Do::Own(true), self, cx)))
            .when(major + minor > 0, |d| d.child(act("referee-hand", "quote", t("把整份审稿记录交给对话").into(), Do::Hand(None), self, cx)).child(act("referee-copy", "copy", t("复制审稿记录").into(), Do::Copy, self, cx)))
            .child(act("referee-close", "x", t("收起审稿，只留对话").into(), Do::Beside(false), self, cx));
        let own = rv.adding.then(|| {
            div().flex().flex_none().items_center().gap(px(8.)).px(px(16.)).py(px(8.)).border_b_1().border_color(Theme::line()).bg(Theme::bg_body())
                .child(div().flex_1().min_w_0().child(ui::field(&rv.own, window, cx)))
                .child(ui::icon_action("referee-own-close", "x", Theme::text_tertiary(), t("不请了")).on_click(self.on(Cmd::Referee(Do::Own(false)), cx)))
        });
        let tabs = self.referee_tabs(cx);
        let (rows, marked) = self.referee_rows(cx);
        // The card whose sentence was just gone to: scrolled to the top once this frame has laid the report out at its
        // width beside the PDF.
        if let Some(rv) = self.lib.as_mut().and_then(|lib| lib.refereeing.as_mut()).filter(|rv| rv.reach) {
            rv.reach = false;
            if let Some(at) = marked { rv.scroll.scroll_to_top_of_item(at) }
        }
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return div() };
        // The column of text has its width in pixels, in a row that centres it: wrapping text nested in a wider column
        // is measured at the wider width and would run past both edges.
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .children(own)
            // The parts to read stay in sight over the part chosen.
            .when(!tabs.is_empty(), |d| d.child(div().flex_none().px(px(20.)).py(px(9.)).border_b_1().border_color(Theme::line()).child(column(div().flex().flex_wrap().items_center().gap(px(6.)).children(tabs)))))
            // Each row is a child of the scrolled element itself, so the card gone to can be scrolled to by its place.
            .child(div().id("referee-report").flex_1().min_h_0().overflow_y_scroll().track_scroll(&rv.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(8.))
                .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row)))))
    }

    /// The parts of the record as tabs: the editor's reading, a referee each, and what a strict review looked up.
    fn referee_tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()).filter(|rv| rv.run.brief.is_some() && rv.error.is_empty()) else { return vec![] };
        let run = &rv.run;
        let showing = rv.showing();
        let tab = |id: SharedString, chosen: bool, words: String, mark: Option<AnyElement>, cmd: Do, this: &Self, cx: &mut Context<Self>| {
            div().id(id).flex().flex_none().items_center().gap(px(6.)).h(text_px(28.)).px(px(10.)).rounded(px(7.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).bg(if chosen { Theme::accent_soft() } else { Theme::bg_body() }).text_size(text_px(12.5)).text_color(if chosen { Theme::accent() } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(div().max_w(px(180.)).truncate().child(SharedString::from(words)))
                .children(mark)
                .on_click(this.on(Cmd::Referee(cmd), cx))
        };
        let mut tabs: Vec<AnyElement> = vec![tab("referee-tab-brief".into(), showing == Shown::Brief, t("稿件").into(), None, Do::Show(Shown::Brief), self, cx).into_any_element()];
        // The journal before the referees, who are handed what it published.
        if referee::venue(&run.plan.journal).is_some() {
            let mark: Option<AnyElement> = match run.state_of(Kind::Journal) {
                Some(State::Working) => Some(ui::spinner("referee-tab-journal", 11., Theme::accent()).into_any_element()),
                Some(State::Waiting) if !rv.stopped => Some(ui::spinner("referee-tab-journal", 11., Theme::text_tertiary()).into_any_element()),
                Some(State::Failed) => Some(ui::icon("triangle-alert", 11., Theme::warning()).into_any_element()),
                _ if !run.peers.articles.is_empty() => Some(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(run.peers.articles.len().to_string()).into_any_element()),
                _ => None,
            };
            tabs.push(tab("referee-tab-journal-part".into(), showing == Shown::Journal, t("期刊对照").into(), mark, Do::Show(Shown::Journal), self, cx).into_any_element());
        }
        for referee in &run.referees {
            let id = referee.id;
            let own_step = run.step(Kind::Review, id);
            // A strict review's referee is at work for as long as any of their readings is.
            let state = match own_step {
                Some(step) => step.state,
                None => [Kind::Lens, Kind::Verdict].into_iter().filter_map(|kind| run.state_of(kind)).fold(State::Done, |so_far, state| match (so_far, state) {
                    (State::Working, _) | (_, State::Working) => State::Working,
                    (State::Waiting, _) | (_, State::Waiting) => State::Waiting,
                    (State::Failed, _) | (_, State::Failed) => State::Failed,
                    _ => State::Done,
                }),
            };
            let mark: Option<AnyElement> = match state {
                State::Working => Some(ui::spinner(("referee-tab-working", id), 11., Theme::accent()).into_any_element()),
                State::Waiting if !rv.stopped => Some(ui::spinner(("referee-tab-waiting", id), 11., Theme::text_tertiary()).into_any_element()),
                State::Failed if referee.report.comments.is_empty() => Some(ui::icon("triangle-alert", 11., Theme::warning()).into_any_element()),
                _ if referee.report.verdict != Verdict::Unsaid => Some(div().text_size(text_px(11.)).text_color(verdict_colour(referee.report.verdict)).child(t(verdict_label(referee.report.verdict))).into_any_element()),
                _ => None,
            };
            tabs.push(tab(format!("referee-tab-{id}").into(), showing == Shown::Referee(id), referee.role.clone(), mark, Do::Show(Shown::Referee(id)), self, cx).into_any_element());
        }
        if run.plan.mode == Mode::Picky {
            let checking = [Kind::References, Kind::Claims, Kind::Novelty].into_iter().filter_map(|kind| run.state_of(kind)).any(|state| matches!(state, State::Working | State::Waiting));
            let found = run.looked().2 + run.looked().3 + run.refs.unlisted.len() + run.refs.claims.iter().filter(|claim| matches!(claim.support, Support::Partial | Support::Unsupported)).count() + run.novelty.related.len();
            let mark: Option<AnyElement> = if checking && !rv.stopped { Some(ui::spinner("referee-tab-checking", 11., Theme::accent()).into_any_element()) } else if found > 0 { Some(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(found.to_string()).into_any_element()) } else { None };
            tabs.push(tab("referee-tab-checks".into(), showing == Shown::Checks, t("核对").into(), mark, Do::Show(Shown::Checks), self, cx).into_any_element());
        }
        tabs
    }

    /// What the part of the record on show reads, top to bottom, and which of its rows is the card whose sentence was
    /// gone to last.
    fn referee_rows(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<usize>) {
        let mut marked = None;
        let rows = self.referee_rows_in(&mut marked, cx);
        (rows, marked)
    }

    fn referee_rows_in(&self, marked: &mut Option<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return vec![] };
        let run = &rv.run;
        let caption = |words: String| ui::caption(SharedString::from(words)).pt(px(10.));
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text());
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let mut rows: Vec<AnyElement> = vec![];
        if rv.pending.is_some() {
            rows.push(div().flex().items_center().gap(px(8.)).py(px(24.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("referee-taking", 14., Theme::accent())).child(t("正在读入稿件，读完就开始审…")).into_any_element());
            return rows;
        }
        if !rv.error.is_empty() {
            rows.push(ui::error_line(&rv.error).into_any_element());
            rows.push(div().flex().child(ui::secondary_button("referee-retry", t("继续")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element());
            return rows;
        }
        // Why steps wait, and the way not to: they are tried again by themselves, at longer and longer waits.
        if !rv.held.waiting.is_empty() {
            rows.push(div().flex().items_center().gap(px(10.))
                .child(ui::error_line(&format!("{}{} {}", crate::i18n::reasons(&rv.held.why).trim_end_matches(['。', '.']), tf!("。", "."), t("过一会儿自动再试。"))).flex_1().min_w_0())
                .child(ui::secondary_button("referee-now", t("现在再试")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element());
        }
        // The editor's reading: under way, failed, or the brief.
        let reading = run.step(Kind::Read, 0);
        let Some(brief) = run.brief.as_ref() else {
            match reading.map(|step| step.state) {
                Some(State::Failed) => {
                    rows.push(ui::error_line(&crate::i18n::reasons(&reading.map_or(String::new(), |step| step.error.clone()))).into_any_element());
                    rows.push(div().flex().child(ui::secondary_button("referee-retry", t("再试一次")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element());
                }
                Some(State::Waiting) if rv.stopped => rows.push(quiet(t("还没有开始读稿。点上方的继续。").into()).into_any_element()),
                _ => rows.push(div().flex().items_center().gap(px(8.)).py(px(24.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("referee-reading", 14., Theme::accent())).child(t("编辑正在通读稿件，看它做了什么、该请谁来审…")).into_any_element()),
            }
            return rows;
        };
        match rv.showing() {
            Shown::Brief => {
                let unit = |n: usize| if run.sections { tf!("第 {} 部分", "part {}", n) } else { tf!("第 {} 页", "page {}", n) };
                rows.push(ui::caption(t("稿件概述")).into_any_element());
                rows.push(body(self.selectable("referee-summary", brief.summary.clone(), cx)).into_any_element());
                let about: Vec<String> = [brief.field.clone(), brief.kind.clone(), if run.sections { tf!("{} 个部分", "{} parts", run.pages) } else { tf!("{} 页", "{} pages", run.pages) }].into_iter().filter(|part| !part.is_empty()).collect();
                rows.push(quiet(about.join(" · ")).into_any_element());
                if run.read_to < run.pages { rows.push(div().flex().items_center().gap(px(5.)).text_size(text_px(12.)).text_color(Theme::warning()).child(ui::icon("triangle-alert", 12., Theme::warning())).child(tf!("稿件太长，只读到{}（共 {}）", "The manuscript is long: read up to {} of {}", unit(run.read_to), run.pages)).into_any_element()) }
                if !brief.claims.is_empty() {
                    rows.push(caption(t("它的主要结论").into()).into_any_element());
                    for (n, claim) in brief.claims.iter().enumerate() {
                        rows.push(div().flex().items_start().gap(px(8.)).child(div().flex_none().w(px(14.)).pt(px(1.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{}", n + 1))).child(body(self.selectable(format!("referee-claim-{n}"), claim.clone(), cx)).flex_1().min_w_0()).into_any_element());
                    }
                }
                // Until a report is in, what is under way is said under the brief.
                if rv.busy() { rows.push(div().flex().items_center().gap(px(8.)).pt(px(14.)).text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(ui::spinner("referee-brief-working", 12., Theme::accent())).child(if run.plan.mode == Mode::Picky { t("审稿人正在细读，并核对参考文献和已有工作…") } else { t("审稿人正在各自读稿、写意见…") }).into_any_element()) }
            }
            Shown::Referee(id) => *marked = self.referee_report_rows(id, &mut rows, cx),
            Shown::Checks => self.referee_check_rows(&mut rows, cx),
            Shown::Journal => self.referee_journal_rows(&mut rows, cx),
        }

        // Where the record ends, once nothing is under way: what the person's side wants of it.
        if !rv.busy() && run.counts() != (0, 0) {
            let words = if run.plan.angle == Angle::Author { t("让助手排修改计划") } else { t("让助手起草审稿报告") };
            rows.push(div().flex().items_center().gap(px(10.)).pt(px(18.)).pb(px(24.))
                .child(ui::secondary_button("referee-digest", words).on_click(self.on(Cmd::Referee(Do::Digest), cx)))
                .child(div().flex_1().min_w_0().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("划掉的意见不会交过去。审稿人是模型扮的：每条意见请对照原文再用。")))
                .into_any_element());
        }
        rows
    }

    /// One referee's report.
    fn referee_report_rows(&self, id: usize, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) -> Option<usize> {
        let rv = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref())?;
        let run = &rv.run;
        let referee = run.referee(id)?;
        let mut marked = None;
        let report = &referee.report;
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text());
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let who: Vec<String> = [referee.field.clone(), referee.focus.clone()].into_iter().filter(|part| !part.is_empty()).collect();
        if !who.is_empty() { rows.push(div().pt(px(4.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(SharedString::from(who.join(" "))).into_any_element()) }
        if referee.own && who.is_empty() { rows.push(quiet(t("你请来的审稿人。").into()).pt(px(4.)).into_any_element()) }

        // The steps this referee's report comes of: one for a report written at once, the readings of a strict one.
        let steps: Vec<(usize, &referee::Step)> = run.steps.iter().enumerate().filter(|(_, step)| match step.kind {
            Kind::Review => step.of == id,
            Kind::Lens | Kind::Verdict => run.referees.first().is_some_and(|first| first.id == id),
            _ => false,
        }).collect();
        if steps.len() > 1 {
            rows.push(div().flex().flex_wrap().items_center().gap(px(6.)).children(steps.iter().map(|(at, step)| {
                let (icon, colour): (Option<AnyElement>, Hsla) = match step.state {
                    State::Done => (Some(ui::icon("check", 11., Theme::success()).into_any_element()), Theme::text_secondary()),
                    State::Working => (Some(ui::spinner(("referee-step", *at), 11., Theme::accent()).into_any_element()), Theme::text()),
                    State::Failed => (Some(ui::icon("triangle-alert", 11., Theme::warning()).into_any_element()), Theme::warning()),
                    State::Waiting => (None, Theme::text_tertiary()),
                };
                div().flex().flex_none().items_center().gap(px(4.)).h(text_px(22.)).px(px(7.)).rounded(px(5.)).bg(Theme::bg_sunken()).text_size(text_px(11.5)).text_color(colour).children(icon).child(t(step_label(step.kind, step.of)))
            })).into_any_element());
        }
        for (at, step) in &steps {
            match step.state {
                State::Working if steps.len() == 1 => rows.push(div().flex().items_center().gap(px(8.)).py(px(16.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner(("referee-writing", *at), 13., Theme::accent())).child(rv.doing.get(at).cloned().unwrap_or_else(|| t("正在读稿、写意见…").into())).into_any_element()),
                State::Waiting if steps.len() == 1 => rows.push(quiet(if rv.stopped { t("还没有审。点上方的继续。").into() } else { t("排队中…").into() }).py(px(12.)).into_any_element()),
                State::Failed => rows.push(div().flex().items_center().gap(px(10.)).child(ui::error_line(&format!("{}：{}", t(step_label(step.kind, step.of)), crate::i18n::reasons(&step.error))).flex_1().min_w_0()).child(ui::secondary_button(("referee-again", *at), t("再试一次")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element()),
                _ => {}
            }
        }

        if report.verdict != Verdict::Unsaid {
            rows.push(div().flex().items_start().gap(px(8.)).pt(px(8.))
                .child(ui::chip(t(verdict_label(report.verdict)), verdict_colour(report.verdict), Theme::bg_sunken()).flex_none())
                .child(body(self.selectable(format!("referee-reason-{id}"), report.reason.clone(), cx)).flex_1().min_w_0())
                .into_any_element());
        }
        if !report.summary.is_empty() { rows.push(body(self.selectable(format!("referee-report-{id}"), report.summary.clone(), cx)).into_any_element()) }
        if !report.strengths.is_empty() {
            rows.push(ui::caption(t("优点")).pt(px(10.)).into_any_element());
            for (n, strength) in report.strengths.iter().enumerate() {
                rows.push(div().flex().items_start().gap(px(8.)).child(div().flex_none().pt(px(4.)).child(ui::icon("plus", 12., Theme::success()))).child(body(self.selectable(format!("referee-strength-{id}-{n}"), strength.clone(), cx)).flex_1().min_w_0()).into_any_element());
            }
        }
        let ordered = referee::ordered(&report.comments);
        for (major, name) in [(true, "重要意见"), (false, "次要意见")] {
            let comments: Vec<&&Comment> = ordered.iter().filter(|comment| comment.major == major).collect();
            if comments.is_empty() { continue }
            rows.push(ui::caption(SharedString::from(format!("{} {}", t(name), comments.iter().filter(|comment| !comment.cut).count()))).pt(px(14.)).into_any_element());
            for comment in comments {
                if rv.at == Some(comment.id) { marked = Some(rows.len()) }
                rows.push(self.referee_comment(run, comment, cx));
            }
        }
        marked
    }

    /// One comment as a card: its number and title, what it says, then a row with the way to its sentence and what can
    /// be done with it. The sentence itself and what would answer it are its detail, folded until asked for or until
    /// the PDF beside is opened at it; the card whose sentence was gone to last has a rail in the margin.
    fn referee_comment(&self, run: &Refereeing, comment: &Comment, cx: &mut Context<Self>) -> AnyElement {
        let id = comment.id;
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return div().into_any_element() };
        let (at, open) = (rv.at == Some(id), rv.open.contains(&id));
        let act = |key: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(SharedString::from(format!("{key}-{id}")), icon, Theme::text_tertiary(), tip).on_click(this.on(Cmd::Referee(cmd), cx));
        let lens = referee::LENSES.iter().find(|lens| lens.0 == comment.lens).map(|lens| lens.1);
        // The number the record and the conversation call it by; a major one's in the danger colour.
        let number = div().flex_none().w(text_px(NUMBER_W)).h(text_px(22.)).flex().items_center().justify_center().rounded(px(5.)).bg(Theme::bg_sunken())
            .text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(if comment.cut { Theme::text_tertiary() } else if comment.major { Theme::danger() } else { Theme::text_secondary() })
            .child(format!("C{id}"));
        let head = div().flex().items_start().gap(px(8.))
            .child(number)
            .child(self.selectable(format!("referee-comment-title-{id}"), comment.title.clone(), cx).flex_1().min_w_0().text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(if comment.cut { Theme::text_tertiary() } else { Theme::text() }).when(comment.cut, |d| d.line_through()))
            .children(lens.filter(|_| !comment.cut).map(|lens| ui::chip(t(lens), Theme::text_tertiary(), Theme::bg_sunken()).flex_none()))
            .child(act("referee-comment-cut", if comment.cut { "undo-2" } else { "x" }, if comment.cut { t("恢复这条意见").to_string() } else { t("划掉：不采纳这条，交给对话或复制时不带它").to_string() }, Do::Cut(id, !comment.cut), self, cx));
        // The rail stands in the margin left of the card, so nothing in it moves when it comes or goes.
        let card = div().relative().flex().flex_col().gap(px(6.)).py(px(10.)).border_b_1().border_color(Theme::line()).child(head)
            .when(at && !comment.cut, |d| d.child(div().absolute().left(px(-12.)).top(px(10.)).bottom(px(10.)).w(px(2.)).rounded(px(1.)).bg(Theme::accent())));
        if comment.cut { return card.into_any_element() }
        // Where the sentence stands: the way to it when it was found, said plainly when it was not.
        let place = match (comment.page, comment.found) {
            (Some(page), true) => Some(div().id(("referee-goto", id)).flex().flex_none().items_center().gap(px(4.)).h(text_px(24.)).px(px(8.)).rounded(px(6.)).border_1()
                .border_color(if at { Theme::accent() } else { Theme::line() }).bg(if at { Theme::accent_soft() } else { Theme::bg_body() })
                .text_size(text_px(12.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .tooltip(ui::tip(if run.paper.is_empty() { t("回到稿件") } else { t("在 PDF 里打开这句话") }))
                .child(ui::icon("file-text", 12., Theme::accent()))
                .child(match run.sections { true => tf!("第 {} 部分", "Part {}", page), false => tf!("第 {} 页", "Page {}", page) })
                .on_click(self.on(Cmd::Referee(Do::Place(id)), cx)).into_any_element()),
            (_, false) if !comment.quote.is_empty() => Some(div().flex().flex_none().items_center().gap(px(4.)).text_size(text_px(11.5)).text_color(Theme::warning()).child(ui::icon("triangle-alert", 11., Theme::warning())).child(t("原文里没有找到这句话")).into_any_element()),
            _ => None,
        };
        let detail = !comment.quote.is_empty() || !comment.ask.is_empty();
        let answer = if run.plan.angle == Angle::Author { t("可以这样改") } else { t("需要作者回应") };
        let foot = div().flex().items_center().gap(px(6.)).min_h(text_px(24.))
            .children(place)
            .child(div().flex_1())
            .when(detail, |d| d.child(act("referee-comment-detail", if open { "chevron-up" } else { "chevron-down" }, (if open { t("收起") } else if run.plan.angle == Angle::Author { t("展开：针对的原文和可以这样改") } else { t("展开：针对的原文和需要作者回应") }).into(), Do::Detail(id), self, cx)))
            .child(act("referee-comment-hand", "quote", t("把这条意见交给对话").into(), Do::Hand(Some(id)), self, cx));
        card.child(div().flex().flex_col().gap(px(6.)).pl(text_px(NUMBER_W) + px(8.))
            .child(self.selectable(format!("referee-comment-body-{id}"), comment.body.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()))
            .when(open && !comment.quote.is_empty(), |d| d.child(self.selectable(format!("referee-comment-quote-{id}"), comment.quote.clone(), cx).pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary())))
            .when(open && !comment.ask.is_empty(), |d| d.child(div().flex().items_start().gap(px(8.))
                .child(div().flex_none().pt(px(1.)).text_size(text_px(11.5)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(answer))
                .child(self.selectable(format!("referee-comment-ask-{id}"), comment.ask.clone(), cx).flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text()))))
            .child(foot))
            .into_any_element()
    }

    /// The journal the manuscript is sent to: how the manuscript stands beside its articles of the same kind, what
    /// they did that it does not, and the articles themselves, each with the sentence of its abstract gone by.
    fn referee_journal_rows(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return };
        let run = &rv.run;
        let peers = &run.peers;
        let caption = |words: String| ui::caption(SharedString::from(words)).pt(px(12.));
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text());
        let line = |d: Div| d.text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text());
        let quoted = |d: Div| d.pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary());
        rows.push(div().pt(px(4.)).text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(journal_words(&run.plan.journal))).into_any_element());
        let step = run.steps.iter().enumerate().find(|(_, step)| step.kind == Kind::Journal);
        match step.map(|(_, step)| step.state) {
            Some(State::Working) => rows.push(div().flex().items_center().gap(px(8.)).py(px(12.)).text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(ui::spinner("referee-journal-working", 12., Theme::accent())).child(step.and_then(|(at, _)| rv.doing.get(&at).cloned()).unwrap_or_else(|| t("正在找这本期刊近三年发表的同类文章…").into())).into_any_element()),
            Some(State::Waiting) => rows.push(quiet(if rv.stopped { t("还没有查。点上方的继续。").into() } else { t("排队中…").into() }).py(px(12.)).into_any_element()),
            Some(State::Failed) => rows.push(div().flex().items_center().gap(px(10.)).child(ui::error_line(&crate::i18n::reasons(&step.map_or(String::new(), |(_, step)| step.error.clone()))).flex_1().min_w_0()).child(ui::secondary_button("referee-journal-again", t("再试一次")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element()),
            _ => {}
        }
        if step.is_none_or(|(_, step)| step.state != State::Done) { return }
        let years = format!("{}–{}", peers.years.0, peers.years.1);
        if peers.held == Some(0) {
            rows.push(quiet(tf!("Europe PMC 里没有这本期刊 {} 年的文章（它主要收生命科学和医学的期刊），没有对照。审稿人照他们对这本期刊的了解来定结论。", "Europe PMC holds no article of this journal from {} (it mostly holds journals of the life sciences and medicine): nothing was compared, and the referees go by what they know of the journal.", years)).into_any_element());
            return;
        }
        if peers.articles.is_empty() {
            rows.push(quiet(tf!("在 Europe PMC 里检索了本刊 {} 年发表的文章，没有读到与稿件同类的，没有对照。", "The journal's articles of {} were searched in Europe PMC; none of the manuscript's kind was read, and nothing was compared.", years)).into_any_element());
        } else {
            let colour = match peers.standing {
                Standing::Above => Theme::success(),
                Standing::Below => Theme::warning(),
                Standing::Level => Theme::text_secondary(),
                Standing::Unclear => Theme::text_tertiary(),
            };
            rows.push(div().flex().items_start().gap(px(8.)).pt(px(6.))
                .child(ui::chip(t(peers.standing.label()), colour, Theme::bg_sunken()).flex_none())
                .into_any_element());
            rows.push(body(self.selectable("referee-journal-summary", peers.summary.clone(), cx)).into_any_element());
            for (key, name, items, icon, tint) in [("lack", "同刊同类文章做到了、稿件没有做到的", &peers.lacks, "minus", Theme::warning()), ("add", "稿件做到了、这些文章没有的", &peers.adds, "plus", Theme::success())] {
                if items.is_empty() { continue }
                rows.push(caption(t(name).into()).into_any_element());
                for (n, item) in items.iter().enumerate() {
                    rows.push(div().flex().items_start().gap(px(8.)).child(div().flex_none().pt(px(4.)).child(ui::icon(icon, 12., tint))).child(body(self.selectable(format!("referee-journal-{key}-{n}"), item.clone(), cx)).flex_1().min_w_0()).into_any_element());
                }
            }
            rows.push(caption(tf!("本刊 {} 年发表的同类文章 {}", "The journal's articles of the same kind, {}: {}", years, peers.articles.len())).into_any_element());
            for (n, peer) in peers.articles.iter().enumerate() {
                let paper = &peer.paper;
                let source: Vec<String> = [ui::one_line(&paper.authors).chars().take(60).collect::<String>(), paper.year.map_or(String::new(), |year| year.to_string())].into_iter().filter(|part| !part.is_empty()).collect();
                rows.push(div().flex().flex_col().gap(px(3.)).py(px(6.)).border_b_1().border_color(Theme::line())
                    .child(div().flex().items_start().gap(px(8.))
                        .child(div().flex_none().pt(px(1.)).text_size(text_px(12.)).line_height(text_px(20.)).text_color(Theme::text_tertiary()).child(format!("J{}", n + 1)))
                        .child(self.selectable(format!("referee-peer-title-{n}"), paper.title.clone(), cx).flex_1().min_w_0().text_size(text_px(13.)).line_height(text_px(20.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text())))
                    .child(quiet(source.join(" · ")))
                    .when(!paper.doi.is_empty(), |d| d.child(self.selectable_link(format!("referee-peer-doi-{n}"), format!("doi:{}", paper.doi), format!("https://doi.org/{}", paper.doi), cx).text_size(text_px(12.))))
                    .when(!peer.note.is_empty(), |d| d.child(line(self.selectable(format!("referee-peer-note-{n}"), peer.note.clone(), cx))))
                    .when(!peer.quote.is_empty(), |d| d.child(quoted(self.selectable(format!("referee-peer-quote-{n}"), peer.quote.clone(), cx))).when(!peer.found, |d| d.child(quiet(t("摘要里没有找到这句话").into()))))
                    .into_any_element());
            }
            rows.push(quiet(t("只读了这些文章的摘要，对照是模型扮的编辑做的：下结论之前，请点开几篇自己看一眼。").into()).pt(px(4.)).into_any_element());
        }
        if let Some(held) = peers.held { rows.push(quiet(tf!("Europe PMC 里这本期刊 {} 年的文章共 {} 篇。", "Europe PMC holds {1} articles of this journal from {0}.", years, held)).pt(px(6.)).into_any_element()) }
        for (n, ran) in peers.searched.iter().enumerate() {
            let came = if ran.error.is_empty() { tf!("共 {} 条，读了前 {} 条", "{} hits, the first {} read", ran.total.map_or("?".to_string(), |n| n.to_string()), ran.got) } else { crate::i18n::reasons(&ran.error) };
            rows.push(self.selectable(format!("referee-journal-searched-{n}"), format!("{} → {came}", ran.query), cx).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).into_any_element());
        }
    }

    /// What a strict review looked up: the reference list, citing sentences, earlier work.
    fn referee_check_rows(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rv) = self.lib.as_ref().and_then(|lib| lib.refereeing.as_ref()) else { return };
        let run = &rv.run;
        let caption = |words: String| ui::caption(SharedString::from(words)).pt(px(12.));
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let line = |d: Div| d.text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text());
        let quoted = |d: Div| d.pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary());
        let page_chip = |key: SharedString, page: usize, quote: String, this: &Self, cx: &mut Context<Self>| div().id(key).flex().flex_none().items_center().h(text_px(20.)).px(px(6.)).rounded(px(5.)).border_1().border_color(Theme::line()).text_size(text_px(11.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.bg(Theme::hover())).child(match run.sections { true => tf!("第 {} 部分", "Part {}", page), false => tf!("第 {} 页", "Page {}", page) }).on_click(this.on(Cmd::Referee(Do::Goto(page, quote)), cx));
        let working = |kind: Kind| run.steps.iter().enumerate().filter(|(_, step)| step.kind == kind && step.state == State::Working).filter_map(|(at, _)| rv.doing.get(&at).cloned()).next();
        let failed = |kind: Kind| run.steps.iter().find(|step| step.kind == kind && step.state == State::Failed).map(|step| step.error.clone());
        let under_way = |key: &'static str, words: String| div().flex().items_center().gap(px(8.)).text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(ui::spinner(key, 12., Theme::accent())).child(words);

        // The reference list.
        rows.push(caption(t("参考文献表").into()).into_any_element());
        let (looked, found, differs, missing, unasked) = run.looked();
        if run.refs.entries.is_empty() {
            rows.push(quiet(t("没有在稿件里认出参考文献表，没有核对。").into()).into_any_element());
        } else {
            // The parts of the list go side by side: what is said is how far they are together.
            if working(Kind::References).is_some() { rows.push(under_way("referee-refs-working", tf!("正在到 Crossref 逐条核对：{} / {} 条", "Looking each entry up in Crossref: {} of {}", looked + unasked + run.short() + rv.looking.values().sum::<usize>(), run.refs.entries.len())).into_any_element()) }
            if looked > 0 {
                let mut said = tf!("按题目在 Crossref 里核对了 {} 条：{} 条查到且相符，{} 条与记录不符，{} 条没有查到。", "{} entries looked up in Crossref by title: {} found and agreeing, {} differing from the record, {} not found.", looked, found, differs, missing);
                if run.refs.more > 0 { said.push_str(&tf!("另有 {} 条没有核对。", " {} more were not looked up.", run.refs.more)) }
                if run.short() > 0 { said.push_str(&tf!("{} 条里没有可以去查的题目（在页尾或栏尾断开的，或者软件、数据集一类），没有核对。", " {} hold no title to ask by (cut at the foot of a page or column, or software and data sets) and were not looked up.", run.short())) }
                rows.push(line(div()).child(said).into_any_element());
            }
            if unasked > 0 { rows.push(div().flex().items_center().gap(px(10.)).child(ui::error_line(&tf!("{} 条因为网络没有查成。", "{} could not be asked over the network.", unasked)).flex_1().min_w_0()).child(ui::secondary_button("referee-refs-again", t("再试一次")).on_click(self.on(Cmd::Referee(Do::Go), cx))).into_any_element()) }
            let entry_row = |entry: &Entry, mark: &'static str, colour: Hsla, detail: Option<String>, this: &Self, cx: &mut Context<Self>| {
                let n = entry.n;
                div().flex().flex_col().gap(px(3.)).py(px(6.)).border_b_1().border_color(Theme::line())
                    .child(div().flex().items_center().gap(px(6.)).child(ui::chip(t(mark), colour, Theme::bg_sunken()).flex_none()).child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(referee::entry_name(entry))).child(div().flex_1()).child(page_chip(format!("referee-entry-page-{mark}-{n}").into(), entry.page, entry.text.chars().take(80).collect(), this, cx)))
                    .children(detail.map(|detail| line(div()).child(detail)))
                    .child(quoted(this.selectable(format!("referee-entry-{mark}-{n}"), entry.text.clone(), cx)))
                    .children(entry.record.as_ref().filter(|_| entry.looked == Looked::Differs).map(|record| quiet(tf!("查到的记录：{} ({}) {}. {}", "The record found: {} ({}) {}. {}", ui::one_line(&record.authors).chars().take(60).collect::<String>(), record.year.map_or(String::new(), |year| year.to_string()), record.title, record.journal))))
            };
            for (entry, record) in run.retracted() {
                let found = if record.doi.is_empty() { record.title.clone() } else { format!("{} doi:{}", record.title, record.doi) };
                let retracted = record.notice == "retracted";
                rows.push(entry_row(entry, if retracted { "已撤稿" } else { "关注声明" }, if retracted { Theme::danger() } else { Theme::warning() }, Some(found), self, cx).into_any_element());
            }
            for entry in run.refs.entries.iter().filter(|entry| entry.looked == Looked::Differs) {
                rows.push(entry_row(entry, "与记录不符", Theme::warning(), Some(entry.differs.iter().map(differ_words).collect::<Vec<_>>().join(if crate::i18n::is_english() { "; " } else { "；" })), self, cx).into_any_element());
            }
            for entry in run.refs.entries.iter().filter(|entry| entry.looked == Looked::Missing) {
                rows.push(entry_row(entry, "没有查到", Theme::danger(), None, self, cx).into_any_element());
            }
            if missing > 0 { rows.push(quiet(t("没有查到不等于写错：书、学位论文、软件、网页和一些预印本在 Crossref 里查不到。期刊论文查不到，才可能是题目写错，或者这篇文献并不存在。").into()).into_any_element()) }
            if !run.refs.unlisted.is_empty() { rows.push(line(div()).pt(px(4.)).child(tf!("正文引用了、参考文献表里没有的：{}", "Cited in the text, not in the list: {}", run.refs.unlisted.join(if crate::i18n::is_english() { ", " } else { "、" }))).into_any_element()) }
            let uncited = run.uncited();
            if !uncited.is_empty() {
                rows.push(line(div()).pt(px(4.)).child(tf!("参考文献表里列了、正文里没有找到引用的：{}", "Listed, with no citation found in the text: {}", uncited.iter().map(|entry| referee::entry_name(entry)).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" }))).into_any_element());
                rows.push(quiet(t("只看了正文的文字：引用在图、表或补充材料里的，这里看不到。").into()).into_any_element());
            }
            if run.refs.style == referee::Style::Unknown && looked > 0 { rows.push(quiet(t("正文的引用是上标数字或别的认不出的写法，没有逐条对照正文引了哪些。").into()).into_any_element()) }
        }

        // Citing sentences beside the abstracts of what they cite.
        if run.step(Kind::Claims, 0).is_some() {
            rows.push(caption(t("引用是否支持所述").into()).into_any_element());
            if let Some(words) = working(Kind::Claims) { rows.push(under_way("referee-claims-working", words).into_any_element()) }
            if let Some(error) = failed(Kind::Claims) { rows.push(ui::error_line(&crate::i18n::reasons(&error)).into_any_element()) }
            let doubted: Vec<&referee::Claim> = run.refs.claims.iter().filter(|claim| matches!(claim.support, Support::Partial | Support::Unsupported)).collect();
            if !run.refs.claims.is_empty() { rows.push(line(div()).child(tf!("抽了 {} 句只引一篇文献的话，对照被引文献的摘要：{} 句有出入。只对照了摘要，全文里也许有依据。", "{} sentences that cite one work were set beside its abstract: {} do not agree. Only abstracts were read; the full text may bear them out.", run.refs.claims.len(), doubted.len())).into_any_element()) } else if run.state_of(Kind::Claims) == Some(State::Done) { rows.push(quiet(t("没有可对照的句子：查到的被引文献都没有摘要，或者没有只引一篇文献的句子。").into()).into_any_element()) }
            for (n, claim) in doubted.into_iter().enumerate() {
                let entry = run.refs.entries.get(claim.entry);
                rows.push(div().flex().flex_col().gap(px(3.)).py(px(6.)).border_b_1().border_color(Theme::line())
                    .child(div().flex().items_center().gap(px(6.)).child(ui::chip(if claim.support == Support::Unsupported { t("不支持") } else { t("只支持一部分") }, if claim.support == Support::Unsupported { Theme::danger() } else { Theme::warning() }, Theme::bg_sunken()).flex_none()).child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(SharedString::from(entry.map_or(String::new(), |entry| format!("{} {}", referee::entry_name(entry), entry.record.as_ref().map_or(String::new(), |record| ui::one_line(&record.title))))))).child(page_chip(format!("referee-claim-page-{n}").into(), claim.page, claim.sentence.clone(), self, cx)))
                    .child(quoted(self.selectable(format!("referee-claim-sentence-{n}"), claim.sentence.clone(), cx)))
                    .child(line(self.selectable(format!("referee-claim-note-{n}"), claim.note.clone(), cx)))
                    .when(!claim.quote.is_empty(), |d| d.child(quiet(format!("{}{}", tf!("摘要原文：“{}”", "The abstract: “{}”", claim.quote), if claim.found { String::new() } else { t("（摘要里没有找到这句话）").to_string() }))))
                    .into_any_element());
            }
        }

        // Earlier work.
        rows.push(caption(t("已有工作").into()).into_any_element());
        if let Some(words) = working(Kind::Novelty) { rows.push(under_way("referee-novelty-working", words).into_any_element()) }
        if let Some(error) = failed(Kind::Novelty) { rows.push(ui::error_line(&crate::i18n::reasons(&error)).into_any_element()) }
        if run.state_of(Kind::Novelty) == Some(State::Done) && run.novelty.related.is_empty() { rows.push(quiet(t("检索没有读到与稿件新意直接有关的文献。没有读到，不等于没有人做过。").into()).into_any_element()) }
        for (n, related) in run.novelty.related.iter().enumerate() {
            let paper = &related.paper;
            let source: Vec<String> = [ui::one_line(&paper.authors).chars().take(60).collect::<String>(), paper.journal.clone(), paper.year.map_or(String::new(), |year| year.to_string())].into_iter().filter(|part| !part.is_empty()).collect();
            rows.push(div().flex().flex_col().gap(px(3.)).py(px(6.)).border_b_1().border_color(Theme::line())
                .child(div().flex().items_center().gap(px(6.))
                    .child(ui::chip(t(related.bearing.label()), if related.bearing == referee::Bearing::Done { Theme::danger() } else { Theme::text_secondary() }, Theme::bg_sunken()).flex_none())
                    .child(ui::chip(if related.listed { t("稿件已引用") } else { t("稿件没有引用") }, if related.listed { Theme::text_tertiary() } else { Theme::warning() }, Theme::bg_sunken()).flex_none()))
                .child(self.selectable(format!("referee-related-title-{n}"), paper.title.clone(), cx).text_size(text_px(13.)).line_height(text_px(20.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
                .child(quiet(source.join(" · ")))
                .when(!paper.doi.is_empty(), |d| d.child(self.selectable_link(format!("referee-related-doi-{n}"), format!("doi:{}", paper.doi), format!("https://doi.org/{}", paper.doi), cx).text_size(text_px(12.))))
                .child(line(self.selectable(format!("referee-related-note-{n}"), related.note.clone(), cx)))
                .when(!related.quote.is_empty(), |d| d.child(quoted(self.selectable(format!("referee-related-quote-{n}"), related.quote.clone(), cx))).when(!related.found, |d| d.child(quiet(t("摘要里没有找到这句话").into()))))
                .into_any_element());
        }
        for (n, ran) in run.novelty.searched.iter().enumerate() {
            let came = if ran.error.is_empty() { tf!("共 {} 条，读了前 {} 条", "{} hits, the first {} read", ran.total.map_or("?".to_string(), |n| n.to_string()), ran.got) } else { crate::i18n::reasons(&ran.error) };
            rows.push(self.selectable(format!("referee-searched-{n}"), format!("{}：{} → {came}", ran.source, ran.query), cx).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).into_any_element());
        }
    }
}

/// The colour a verdict is said in: the heavier, the stronger.
fn verdict_colour(verdict: Verdict) -> Hsla {
    match verdict {
        Verdict::Reject => Theme::danger(),
        Verdict::Major => Theme::warning(),
        Verdict::Accept => Theme::success(),
        _ => Theme::text_secondary(),
    }
}

/// One comment as it is handed to a conversation: who made it, what it says and the sentence it is about.
fn comment_in_words(run: &Refereeing, referee: &Referee, comment: &Comment) -> String {
    let place = match (comment.page, comment.found) {
        (Some(page), true) => format!("（第 {page} {}）", if run.sections { "部分" } else { "页" }),
        _ => "（原文里没有找到这句话）".into(),
    };
    let mut words = format!("审稿人 R{}（{}）对稿件《{}》的一条{}意见 C{}：\n**{}**：{}", referee.id, referee.role, run.title, if comment.major { "重要" } else { "次要" }, comment.id, comment.title, comment.body);
    if !comment.quote.is_empty() { words.push_str(&format!("\n针对的原文{place}：“{}”", comment.quote)) }
    if !comment.ask.is_empty() { words.push_str(&format!("\n{}：{}", if run.plan.angle == Angle::Author { "审稿人建议" } else { "需要作者回应" }, comment.ask)) }
    words
}

#[cfg(test)]
mod tests {
    use super::{comment_in_words, differ_words, doing_words, setup_line, step_label, verdict_label, Setup};
    use wisp_core::referee::{self, Angle, Bearing, Comment, Differ, Kind, Mode, Plan, Progress, Referee, Refereeing, Standing, Verdict};

    #[test]
    fn what_is_being_done_is_said_in_a_few_words() {
        assert_eq!(doing_words(Kind::Read, &Progress::Asking), "通读稿件，安排审稿人…");
        assert_eq!(doing_words(Kind::Review, &Progress::Asking), "正在读稿、写意见…");
        assert_eq!(doing_words(Kind::References, &Progress::Entry(3, 10)), "核对参考文献 4 / 10");
        assert_eq!(differ_words(&Differ::Year(2019, 2022)), "年份写的是 2019，查到的记录是 2022");
        assert!(setup_line(Setup::default(), false, "").starts_with("先附上要审的稿件") && setup_line(Setup { mode: Mode::Picky, ..Default::default() }, true, " ").contains("严格的审稿人"));
        // A journal's name is said back as what it was taken for.
        assert!(setup_line(Setup::default(), true, "nature genetics").starts_with("nature genetics · IF ") && setup_line(Setup::default(), true, "nature genetics").contains("：先找它近三年发表的同类文章"), "{}", setup_line(Setup::default(), true, "nature genetics"));
        assert!(setup_line(Setup::default(), true, "Journal of Made Up Results").starts_with("期刊表里没有「Journal of Made Up Results」"));
    }

    #[test]
    fn a_comment_handed_over_says_who_made_it_and_where_it_stands() {
        let run = Refereeing { title: "T".into(), ..Default::default() };
        let referee = Referee { id: 2, role: "统计学家".into(), ..Default::default() };
        let comment = Comment { id: 5, major: true, title: "样本量".into(), body: "太小。".into(), quote: "n = 3".into(), found: true, page: Some(4), ask: "补重复。".into(), ..Default::default() };
        assert_eq!(comment_in_words(&run, &referee, &comment), "审稿人 R2（统计学家）对稿件《T》的一条重要意见 C5：\n**样本量**：太小。\n针对的原文（第 4 页）：“n = 3”\n需要作者回应：补重复。");
    }

    #[test]
    fn every_label_of_the_engine_has_english() {
        let english: std::collections::HashMap<String, String> = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
        let mut labels: Vec<&str> = referee::LENSES.iter().map(|lens| lens.1).collect();
        labels.extend([Verdict::Accept, Verdict::Minor, Verdict::Major, Verdict::Reject].map(verdict_label));
        labels.extend([Bearing::Done, Bearing::Partial, Bearing::Related].map(Bearing::label));
        labels.extend([Kind::Read, Kind::Review, Kind::References, Kind::Claims, Kind::Novelty, Kind::Verdict, Kind::Journal].map(|kind| step_label(kind, 0)));
        labels.extend([Standing::Above, Standing::Level, Standing::Below, Standing::Unclear].map(Standing::label));
        // What the conversation is asked to make of a record, on either side.
        labels.extend([Angle::Referee, Angle::Author].map(|angle| Refereeing { plan: Plan { angle, ..Default::default() }, ..Default::default() }.digest_request()));
        for label in labels { assert!(english.contains_key(label), "{label}") }
    }
}
