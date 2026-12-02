//! 核查 in the window: the record of `wisp_core::audit` as a column beside the conversation. The column itself,
//! how it is opened (only by a command typed in full, never offered) and its two modules are `audit_desk.rs`; the
//! figures' module is `audit_pictures.rs`. This file is the tables' run and its record: the table files handed in
//! (and the paper's PDF when there is one, taken in as the library's paper) are hung on a paper as attachments,
//! read for the tables they hold, and the steps handed to the background as `Auditing::next_job` gives them
//! (`audit_pump`); nothing is screened until the person has chosen the tables (`audit_desk.rs`). `audit_back`
//! writes what came of a step and hands out the next; the record is kept after every step
//! (`Store::save_auditing`), so the column is there again when its library is opened.
//!
//! The column is read by parts (`Shown`): the leads, each with the cells it is about as the file has them; the
//! tables that were read and what the rules say of what they did; and what the paper says of its data. What the
//! person does is `Cmd::Audit(Do)`: strike a lead out, unfold its cells, go to the paper's sentence a reading goes
//! by, hand a lead or the whole record to the conversation. Everywhere a lead is shown it is said to be a lead and
//! no conclusion.

use crate::app::{Cmd, Talk, Workspace};
use crate::explore::Held;
use crate::i18n::t;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::{collections::{HashMap, HashSet}, path::PathBuf, sync::Arc};
use wisp_core::ai;
use wisp_core::audit::{self, cells, screen, Auditing, Given, Kind, Lead, Material, Outcome, Outside, Plan, Progress, Reading, Script, State};
use wisp_core::settings::Task;

/// Steps done at once: the parts of the leads go to the model side by side.
const AT_ONCE: usize = 3;
/// How wide the record is read at most, in its column.
const READ_W: f32 = 720.;
/// How wide a lead's number is, at the type's size: the same for T3 and T12.
const NUMBER_W: f32 = 34.;
/// A cell of a table shown under a lead, and the cell that names its row.
const CELL_W: f32 = 92.;
const ROW_W: f32 = 44.;

/// Which part of the record the column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Leads,
    /// The files and tables read, and what the rules say of what they did.
    Tables,
    /// What the paper says of its data.
    Paper,
}

/// What the person can do with a check.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Hand out no more steps; those under way come back.
    Stop,
    /// Go on, the steps that did not come tried again.
    Go,
    Show(Shown),
    /// Strike a lead out, or take it up again.
    Cut(usize, bool),
    /// A lead's cells unfolded, or folded again.
    Detail(usize),
    /// Go to a page of the paper, at a sentence.
    Goto(usize, String),
    /// Hand a lead, or the whole record, to the conversation: a chip at its box.
    Hand(Option<usize>),
    /// Hand the whole record over and ask for a written account of it.
    Digest,
    /// The record as text, to the clipboard.
    Copy,
    /// The column beside the conversation, or closed so the conversation has the page.
    Beside(bool),
    /// Which of the column's two modules is on show.
    Module(crate::audit_desk::Module),
    /// The panel of the system for a module's files.
    Files(crate::audit_desk::Module),
    /// A table found, chosen or left out; every table of a file, or of what the search shows.
    Pick(usize, bool),
    PickAll(bool),
    /// The table whose first rows are on show.
    Look(usize),
    /// Whether a model reads the leads once the tables are screened.
    Review(bool),
    /// The choice is made: screen the chosen tables.
    Confirm,
    /// Back to choosing the tables.
    ChooseAgain,
    /// What is done with the figures (`audit_pictures.rs`).
    Picture(crate::audit_pictures::Act),
}

/// A library's check as the window holds it.
pub(crate) struct Checking {
    pub run: Auditing,
    /// The plan, the table files and the paper's PDF of a check whose paper is still being taken in: `run` is
    /// made once it is.
    pub pending: Option<(Plan, Vec<PathBuf>, Option<PathBuf>)>,
    /// The paper's text, read from the library when a step first needs it.
    script: Option<Arc<Script>>,
    /// A PDF was handed in and gave no text: the tables are checked without it.
    textless: bool,
    /// Steps handed out and not yet back.
    pub out: usize,
    pub stopped: bool,
    /// Why nothing can be done.
    pub error: String,
    /// What is being done for the steps under way, in words.
    doing: HashMap<usize, String>,
    /// Steps that did not come (the network) and wait to be tried again.
    held: Held<Outcome>,
    shown: Option<Shown>,
    /// The leads whose cells are unfolded.
    open: HashSet<usize>,
    /// Something was done since the window has it: its end is worth saying.
    pub ran: bool,
    scroll: ScrollHandle,
}

impl Checking {
    pub(crate) fn new(run: Auditing, pending: Option<(Plan, Vec<PathBuf>, Option<PathBuf>)>) -> Checking {
        // Read back with steps waiting, it waits for the person: opening a library asks nothing of a model.
        let stopped = pending.is_none() && !run.queue().is_empty();
        Checking { run, pending, script: None, textless: false, out: 0, stopped, error: String::new(), doing: HashMap::new(), held: Held::default(), shown: None, open: HashSet::new(), ran: false, scroll: ScrollHandle::new() }
    }

    /// Whether it is at work: its paper being taken in, steps under way, the next about to be handed out, or steps
    /// waiting to be tried again that the network kept from coming.
    pub fn busy(&self) -> bool {
        self.error.is_empty() && (self.pending.is_some() || self.out > 0 || !self.held.waiting.is_empty() || (!self.stopped && !self.run.queue().is_empty()))
    }

    fn put_back(&mut self, held: Vec<(usize, Outcome)>) {
        for (step, outcome) in held {
            self.doing.remove(&step);
            self.run.put_back(step, outcome);
        }
    }

    /// The part on show: the one chosen, else the leads.
    fn showing(&self) -> Shown {
        self.shown.filter(|shown| *shown != Shown::Paper || self.run.brief.is_some()).unwrap_or(Shown::Leads)
    }
}

/// What is being done for a step, in a few words.
fn doing_words(kind: Kind, progress: &Progress) -> String {
    match progress {
        Progress::File(at, total, name) => tf!("读入 {}（{} / {}）", "Reading {} ({} of {})", name, at + 1, total),
        Progress::Table(at, total) => tf!("按规则筛查第 {} / {} 张表", "Screening table {} of {}", at + 1, total),
        Progress::Across => t("把各张表放在一起对照…").into(),
        Progress::Asking if kind == Kind::Read => t("读论文对数据的交代…").into(),
        Progress::Asking => t("模型在复核线索…").into(),
    }
}

/// What a kind of step is called.
fn step_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Tables => "规则筛查",
        Kind::Find => "读入数据表",
        Kind::Read => "读论文",
        Kind::Review => "模型复核",
    }
}

/// Whether a file is a table 核查 reads.
pub(crate) fn is_table(path: &std::path::Path) -> bool {
    path.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(wisp_core::table::is_table)
}

/// The colour a lead's strength is said in.
fn band_colour(score: f64) -> Hsla {
    match cells::band(score) {
        "critical" => Theme::danger(),
        "high" => Theme::warning(),
        _ => Theme::text_secondary(),
    }
}

fn reading_colour(reading: Reading) -> Hsla {
    match reading {
        Reading::Stands => Theme::warning(),
        Reading::Explained => Theme::success(),
        _ => Theme::text_secondary(),
    }
}

/// One lead as it is handed to a conversation: where it is, what it says, and that it is a lead.
fn lead_in_words(run: &Auditing, lead: &Lead) -> String {
    let place = run.sheet(lead.file, &lead.table).map_or(String::new(), |sheet| format!("（工作表 {}，{}）", sheet.worksheet, sheet.range));
    format!("《{}》数据核查里的一条线索，在文件 {} 的表 {}{place}。{}数据表是这次对话里这篇文献的附件。\n{}", run.title, run.file_name(lead.file), lead.table, audit::DISCLAIMER, run.lead_in_words(lead))
}

impl Workspace {
    /// Whether the check's column stands beside the library's conversation.
    pub(crate) fn audit_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.audit_desk.open)
    }

    /// The checks a library just opened was last left with. In a conversation made for them the column stands
    /// open; in a library it waits behind the conversation's header.
    pub(crate) fn audit_take_up(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.auditing.is_none() && let Some(run) = lib.store.auditings().ok().and_then(|runs| runs.into_iter().next()) { lib.auditing = Some(Checking::new(run, None)) }
        if lib.picturing.is_none() && let Some(run) = lib.store.picturings().ok().and_then(|runs| runs.into_iter().next()) { lib.picturing = Some(crate::audit_pictures::Looking::new(run)) }
        if lib.auditing.is_none() && lib.picturing.is_none() { return }
        lib.audit_desk.open = lib.info.draft;
        lib.audit_desk.module = Some(if lib.auditing.is_some() { crate::audit_desk::Module::Tables } else { crate::audit_desk::Module::Pictures });
    }

    /// Table files handed to the column, with the paper's PDF when one came with them: the PDF is taken in as the
    /// library's paper first, unless the library holds it already, and the check starts once it is in (`audit_start`).
    pub(crate) fn audit_tables_begin(&mut self, tables: Vec<PathBuf>, paper: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.auditing.as_ref().is_some_and(|ck| ck.busy()) { return self.fail(t("数据核查还在进行：先停下它，再换一批文件。"), cx) }
        let library = lib.info.id.clone();
        let language = if crate::i18n::is_english() { "en" } else { "zh" };
        let plan = Plan { language: language.into(), review: lib.audit_desk.review, ..Default::default() };
        let held = paper.as_ref().is_some_and(|paper| lib.store.paper_holding(paper).ok().flatten().is_some());
        lib.auditing = Some(Checking::new(Auditing::default(), Some((plan, tables, paper.clone()))));
        (lib.audit_desk.module, lib.audit_desk.look) = (Some(crate::audit_desk::Module::Tables), 0);
        match paper {
            // The PDF is taken in as any first question's is; its end comes to `draft_file_done`, which starts the check.
            Some(paper) if !held => {
                self.home.waiting = Some((library.clone(), 1));
                self.draft_take_pdf(library, paper, cx);
            }
            _ => { self.audit_start(&library, cx); }
        }
        cx.notify();
    }

    /// The paper of a check is in (or there is none): the table files are hung on it, the record made and the
    /// first step handed out. Whether this conversation was waiting to be checked.
    pub(crate) fn audit_start(&mut self, library: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == library) else { return false };
        let Some((plan, tables, pdf)) = lib.auditing.as_mut().and_then(|ck| ck.pending.take()) else { return false };
        // The paper is the one that holds the PDF handed in, whatever else the library holds.
        let paper = pdf.as_ref().and_then(|pdf| lib.store.paper_holding(pdf).ok().flatten()).and_then(|id| lib.papers.iter().find(|paper| paper.id == id)).map(|paper| (paper.id.clone(), paper.title.clone()));
        let had_pdf = pdf.is_some();
        let stem = tables.first().and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let made = (|| -> anyhow::Result<(String, String, Vec<Material>)> {
            // Tables alone hang on a paper made for them, named after the first.
            let (id, title) = match paper {
                Some(paper) => paper,
                None => {
                    let added = lib.store.add_paper(wisp_core::model::Paper { title: stem, source: t("数据核查").into(), ..Default::default() })?;
                    (added.id, added.title)
                }
            };
            let mut materials = vec![];
            for path in &tables {
                let file = lib.store.import_file(&id, path, "supplement")?;
                materials.push(Material { file: file.id, name: file.title, ..Default::default() });
            }
            lib.reload()?;
            Ok((id, title, materials))
        })();
        let (id, title, materials) = match made {
            Ok(made) => made,
            Err(err) => {
                if let Some(ck) = lib.auditing.as_mut() { (ck.run, ck.error) = (Auditing { id: wisp_core::model::new_id("K"), plan, ..Default::default() }, format!("{err:#}")) }
                cx.notify();
                return true;
            }
        };
        let script = lib.store.paper_pages(&id).ok().flatten().filter(|pages| pages.iter().map(|page| page.trim().len()).sum::<usize>() >= 400).map(|pages| Script::paged(&title, &pages));
        let mut run = Auditing::staged(&title, script.as_ref(), materials, plan);
        run.paper = id;
        let Some(ck) = lib.auditing.as_mut() else { return true };
        (ck.run, ck.textless, ck.script, ck.stopped) = (run, had_pdf && script.is_none(), script.map(Arc::new), false);
        self.audit_pump(cx);
        true
    }

    /// Hand steps to the background while some can be done and fewer than `AT_ONCE` are out, and keep the record.
    fn audit_pump(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(ck) = lib.auditing.as_mut() else { return };
        let mut jobs = vec![];
        while !ck.stopped && ck.error.is_empty() && ck.out + jobs.len() < AT_ONCE {
            let Some(job) = ck.run.next_job() else { break };
            jobs.push(job);
        }
        // What the steps are handed of the library, read here and not by them: the paper's text for the one that
        // reads it, each table file's place for the one that screens them.
        if ck.script.is_none() && ck.run.pages > 0 && jobs.iter().any(|job| job.kind == Kind::Read) {
            ck.script = lib.store.paper_pages(&ck.run.paper).ok().flatten().map(|pages| Arc::new(Script::paged(&ck.run.title, &pages)));
        }
        let files: Vec<PathBuf> = if jobs.iter().any(|job| matches!(job.kind, Kind::Tables | Kind::Find)) {
            let held = lib.store.paper_files(&ck.run.paper).unwrap_or_default();
            ck.run.materials.iter().map(|material| held.iter().find(|file| file.id == material.file).map_or(PathBuf::new(), |file| lib.store.file_path(file))).collect()
        } else {
            vec![]
        };
        ck.out += jobs.len();
        if !jobs.is_empty() { ck.ran = true }
        let run = ck.run.id.clone();
        for job in jobs {
            let (step, kind) = (job.step, job.kind);
            ck.doing.insert(step, if matches!(kind, Kind::Tables | Kind::Find) { t("读入数据表…").to_string() } else { doing_words(kind, &Progress::Asking) });
            let (said, heard) = async_channel::unbounded::<Progress>();
            let (profile, script, files) = (profile.clone(), ck.script.clone(), files.clone());
            let work = cx.background_executor().spawn(async move {
                let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
                let report = |progress: Progress| { let _ = said.try_send(progress); };
                audit::work(&job, &Given { script: script.as_deref(), files: &files }, &Outside { ask: &ask }, &report)
            });
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                while let Ok(progress) = heard.recv().await {
                    if this.update(cx, |this, cx| this.audit_heard(&at, &of, step, kind, &progress, cx)).is_err() { break }
                }
            }).detach();
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                let outcome = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.audit_back(&of, step, outcome, cx)));
            }).detach();
        }
        self.audit_keep(cx);
    }

    /// A step's progress was said, for the library on show or one left at work.
    fn audit_heard(&mut self, library: &str, run: &str, step: usize, kind: Kind, progress: &Progress, cx: &mut Context<Self>) {
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| self.parked.iter_mut().find(|lib| lib.info.id == library));
        let Some(ck) = lib.and_then(|lib| lib.auditing.as_mut()).filter(|ck| ck.run.id == run) else { return };
        if let Some(doing) = ck.doing.get_mut(&step) { *doing = doing_words(kind, progress) }
        cx.notify();
    }

    /// A step came back: what it came to goes into the record, and the next steps are handed out.
    fn audit_back(&mut self, run: &str, step: usize, outcome: Outcome, cx: &mut Context<Self>) {
        let Some(ck) = self.lib.as_mut().and_then(|lib| lib.auditing.as_mut()).filter(|ck| ck.run.id == run) else { return };
        ck.out = ck.out.saturating_sub(1);
        ck.doing.remove(&step);
        // Not come because the network or the service was not there: the step waits and is tried again; stopped,
        // it waits for the person.
        let outcome = match outcome.unreached().map(String::from) {
            Some(_) if ck.stopped => {
                ck.run.put_back(step, outcome);
                return self.audit_keep(cx);
            }
            Some(why) => match ck.held.hold(step, &why, outcome) {
                Ok(wait) => {
                    ck.doing.insert(step, t("没有做成，等一会儿再试").into());
                    if let Some((wait, turn)) = wait {
                        let (library, run) = (self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default(), run.to_string());
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(wait).await;
                            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.audit_wake(&run, turn, cx)));
                        }).detach();
                    }
                    return self.audit_pump(cx);
                }
                Err(outcome) => outcome,
            },
            None => outcome,
        };
        ck.held.came(step);
        ck.run.finish(step, outcome);
        self.audit_pump(cx);
    }

    /// The wait for the network is over: what was held goes back into the queue and is handed out again.
    fn audit_wake(&mut self, run: &str, turn: usize, cx: &mut Context<Self>) {
        let Some(ck) = self.lib.as_mut().and_then(|lib| lib.auditing.as_mut()).filter(|ck| ck.run.id == run) else { return };
        let back = ck.held.wake(turn);
        if back.is_empty() { return }
        ck.put_back(back);
        self.audit_pump(cx);
    }

    /// Keep the record in the library as it stands.
    fn audit_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(ck) = lib.auditing.as_ref().filter(|ck| !ck.run.id.is_empty()) else { return cx.notify() };
        if let Err(err) = lib.store.save_auditing(&ck.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    pub(crate) fn run_audit(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        // What is the column's own, or the figures', first.
        let Some(what) = self.run_audit_desk(what, window, cx) else { return };
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(ck) = lib.auditing.as_mut() else { return };
        match what {
            Do::Module(_) | Do::Files(_) | Do::Review(_) | Do::Picture(_) => return,
            Do::Pick(at, on) => ck.run.pick(at, on),
            Do::Look(at) => {
                lib.audit_desk.look = at;
                return cx.notify();
            }
            Do::Confirm => {
                // Whether a model reads the leads is decided here, where the screening starts.
                let review = lib.audit_desk.review;
                if review && let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
                    return self.fail(tf!("请模型复核需要一个模型服务（{}）。在设置 › AI 里配置，或者改成「只用规则」。", "Having a model read the leads needs a model service ({}). Set one up in Settings › AI, or choose “Rules only”.", t(missing)), cx);
                }
                ck.run.plan.review = review;
                if !ck.run.confirm() { return }
                (ck.stopped, ck.shown) = (false, None);
                return self.audit_pump(cx);
            }
            Do::ChooseAgain => {
                if !ck.run.choose_again() { return }
                (ck.shown, ck.open) = (None, HashSet::new());
            }
            Do::PickAll(on) => {
                // Of what the search shows; with no search, of the file whose table is on show.
                let shown = crate::audit_desk::shown_tables(&ck.run, &lib.audit_desk.finding(cx));
                let file = ck.run.found.get(lib.audit_desk.look).map(|table| table.file);
                let searching = shown.len() != ck.run.found.len();
                let of: Vec<usize> = shown.into_iter().filter(|at| searching || ck.run.found.get(*at).map(|table| table.file) == file).collect();
                for at in of { ck.run.pick(at, on) }
            }
            Do::Stop => {
                ck.stopped = true;
                let held = ck.held.let_go(false);
                ck.put_back(held);
            }
            Do::Go => {
                (ck.stopped, ck.error) = (false, String::new());
                let held = ck.held.let_go(true);
                ck.put_back(held);
                ck.run.retry();
                return self.audit_pump(cx);
            }
            Do::Show(shown) => {
                if ck.shown != Some(shown) { ck.scroll = ScrollHandle::new() }
                ck.shown = Some(shown);
                return cx.notify();
            }
            Do::Cut(id, cut) => ck.run.cut(id, cut),
            Do::Detail(id) => {
                if !ck.open.remove(&id) { ck.open.insert(id); }
                return cx.notify();
            }
            Do::Goto(page, quote) => {
                let paper = ck.run.paper.clone();
                return self.run(Cmd::GotoFile(paper, None, Some(page), quote), window, cx);
            }
            Do::Hand(lead) => {
                let text = match lead {
                    Some(id) => ck.run.lead(id).map(|lead| lead_in_words(&ck.run, lead)).unwrap_or_default(),
                    None => ck.run.record(),
                };
                if text.is_empty() { return }
                lib.library_chat.input.read(cx).focus(window);
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Do::Digest => {
                let (text, request) = (ck.run.record(), ck.run.digest_request());
                lib.library_chat.input.update(cx, |input, cx| input.set_text(t(request), cx));
                self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
                return self.ask_library(cx);
            }
            Do::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(ck.run.record()));
                return self.say(t("核查记录已复制。"), cx);
            }
            Do::Beside(_) => return,
        }
        self.audit_keep(cx);
    }

    /// The assistant's page with the check beside the conversation.
    pub(crate) fn render_with_audit(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.render_audit(self.beside_width(width), cx);
        self.render_beside_conversation(width, column, window, cx)
    }

    /// The tables' record in the column, once the tables were screened: the parts to read as tabs, and the part chosen.
    pub(crate) fn audit_record(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let tabs = self.audit_tabs(cx);
        let rows = self.audit_rows(cx);
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return div() };
        // The column of text has its width in pixels, in a row that centres it (see `render_referee`).
        let read = (width - 40.).clamp(120., READ_W);
        let column = |inner: Div| div().flex().justify_center().child(inner.flex_none().w(px(read)));
        div().flex().flex_col().flex_1().min_h_0()
            .when(!tabs.is_empty(), |d| d.child(div().flex_none().px(px(20.)).py(px(9.)).border_b_1().border_color(Theme::line()).child(column(div().flex().flex_wrap().items_center().gap(px(6.)).children(tabs)))))
            .child(div().id("audit-record").flex_1().min_h_0().overflow_y_scroll().track_scroll(&ck.scroll).px(px(20.)).py(px(14.)).flex().flex_col().gap(px(8.))
                .children(rows.into_iter().map(|row| column(div().flex().flex_col().child(row)))))
    }

    /// What the tables' check is at, in a few words, for the column's head; and what its head offers: stop or
    /// go, the record handed over or copied.
    pub(crate) fn audit_tables_head(&self, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return (t("还没有数据表").into(), vec![]) };
        let run = &ck.run;
        let busy = ck.busy();
        let (open, explained, _) = run.counts();
        let (done, total) = run.progress();
        let screened = run.step(Kind::Tables, 0).is_some_and(|step| step.state == State::Done);
        let counted = tf!("待核对 {} · 有解释 {}", "{} to check · {} explained", open, explained);
        let state = if ck.pending.is_some() {
            t("正在读入论文…").to_string()
        } else if !ck.error.is_empty() {
            t("没有开始").to_string()
        } else if run.choosing() {
            t("选要筛查的表").to_string()
        } else if ck.stopped && ck.out > 0 {
            t("正在停下：等正在做的做完").to_string()
        } else if !ck.held.waiting.is_empty() {
            tn!("{n} 步没有做成，等着再试", "{n} did not come and will be tried again", ck.held.waiting.len(), "step")
        } else if busy && run.step(Kind::Tables, 0).is_none() {
            t("正在读入数据表").to_string()
        } else if busy && !screened {
            t("正在按规则筛查数据表").to_string()
        } else if busy {
            tf!("模型复核 · 第 {} / {} 步", "Model reading · step {} of {}", (done + 1).min(total), total)
        } else if ck.stopped && !run.queue().is_empty() {
            format!("{} · {counted}", t("已停下"))
        } else {
            counted
        };
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Audit(cmd), cx)).into_any_element();
        let waiting = !run.queue().is_empty() || !run.failed().is_empty();
        let mut acts = vec![];
        if busy && ck.pending.is_none() { acts.push(act("audit-stop", "pause", t("停下：正在做的做完，不再做下一步").into(), Do::Stop, self, cx)) }
        if !busy && waiting && ck.pending.is_none() { acts.push(act("audit-go", "play", t("继续").into(), Do::Go, self, cx)) }
        if !run.leads.is_empty() {
            acts.push(act("audit-hand", "quote", t("把整份核查记录交给对话").into(), Do::Hand(None), self, cx));
            acts.push(act("audit-copy", "copy", t("复制核查记录").into(), Do::Copy, self, cx));
        }
        (state, acts)
    }

    /// The parts of the record as tabs: the leads, the tables read, and the paper once it was read.
    fn audit_tabs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()).filter(|ck| ck.pending.is_none() && ck.error.is_empty() && !ck.run.sheets.is_empty()) else { return vec![] };
        let run = &ck.run;
        let showing = ck.showing();
        let tab = |id: &'static str, chosen: bool, words: &'static str, mark: Option<AnyElement>, cmd: Do, this: &Self, cx: &mut Context<Self>| {
            div().id(id).flex().flex_none().items_center().gap(px(6.)).h(text_px(28.)).px(px(10.)).rounded(px(7.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).bg(if chosen { Theme::accent_soft() } else { Theme::bg_body() }).text_size(text_px(12.5)).text_color(if chosen { Theme::accent() } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(t(words))
                .children(mark)
                .on_click(this.on(Cmd::Audit(cmd), cx))
        };
        let count = |n: usize| Some(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(n.to_string()).into_any_element());
        let reviewing = matches!(run.state_of(Kind::Review), Some(State::Working | State::Waiting)) && !ck.stopped;
        let lead_mark = if reviewing { Some(ui::spinner("audit-tab-leads-working", 11., Theme::accent()).into_any_element()) } else { count(run.leads.iter().filter(|lead| lead.open()).count()) };
        let mut tabs = vec![
            tab("audit-tab-leads", showing == Shown::Leads, "线索", lead_mark, Do::Show(Shown::Leads), self, cx).into_any_element(),
            tab("audit-tab-tables", showing == Shown::Tables, "数据表", count(run.sheets.len()), Do::Show(Shown::Tables), self, cx).into_any_element(),
        ];
        let reading = run.state_of(Kind::Read);
        if run.brief.is_some() || reading.is_some() {
            let mark: Option<AnyElement> = match reading {
                Some(State::Working) => Some(ui::spinner("audit-tab-paper-working", 11., Theme::accent()).into_any_element()),
                Some(State::Failed) => Some(ui::icon("triangle-alert", 11., Theme::warning()).into_any_element()),
                _ => run.brief.as_ref().and_then(|brief| count(brief.notes.len())),
            };
            if run.brief.is_some() { tabs.push(tab("audit-tab-paper", showing == Shown::Paper, "论文的交代", mark, Do::Show(Shown::Paper), self, cx).into_any_element()) }
        }
        tabs
    }

    /// What the part of the record on show reads, top to bottom.
    fn audit_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return vec![] };
        let run = &ck.run;
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let under_way = |key: &'static str, words: String| div().flex().items_center().gap(px(8.)).py(px(4.)).text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(ui::spinner(key, 12., Theme::accent())).child(words);
        let mut rows: Vec<AnyElement> = vec![];
        if ck.pending.is_some() {
            rows.push(div().flex().items_center().gap(px(8.)).py(px(24.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("audit-taking", 14., Theme::accent())).child(t("正在读入论文，读完就开始核查数据表…")).into_any_element());
            return rows;
        }
        if !ck.error.is_empty() {
            rows.push(ui::error_line(&ck.error).into_any_element());
            return rows;
        }
        if !ck.held.waiting.is_empty() {
            rows.push(div().flex().items_center().gap(px(10.))
                .child(ui::error_line(&format!("{}{} {}", crate::i18n::reasons(&ck.held.why).trim_end_matches(['。', '.']), tf!("。", "."), t("过一会儿自动再试。"))).flex_1().min_w_0())
                .child(ui::secondary_button("audit-now", t("现在再试")).on_click(self.on(Cmd::Audit(Do::Go), cx))).into_any_element());
        }
        // The files first: being read for their tables, or not read.
        if let Some((at, step)) = run.steps.iter().enumerate().find(|(_, step)| step.kind == Kind::Find).filter(|(_, step)| step.state != State::Done) {
            match step.state {
                State::Failed => {
                    rows.push(ui::error_line(&crate::i18n::reasons(&step.error)).into_any_element());
                    rows.push(div().flex().child(ui::secondary_button("audit-find-retry", t("再试一次")).on_click(self.on(Cmd::Audit(Do::Go), cx))).into_any_element());
                }
                State::Waiting if ck.stopped => rows.push(quiet(t("还没有读入数据表。点上方的继续。").into()).into_any_element()),
                _ => rows.push(div().flex().items_center().gap(px(8.)).py(px(24.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("audit-finding", 14., Theme::accent())).child(ck.doing.get(&at).cloned().unwrap_or_else(|| t("读入数据表…").into())).into_any_element()),
            }
            return rows;
        }
        // Then the rules: under way, failed, or what they brought.
        let (tables_at, tables) = run.steps.iter().enumerate().find(|(_, step)| step.kind == Kind::Tables).map_or((0, State::Waiting), |(at, step)| (at, step.state));
        match tables {
            State::Failed => {
                rows.push(ui::error_line(&crate::i18n::reasons(&run.steps[tables_at].error)).into_any_element());
                rows.push(div().flex().child(ui::secondary_button("audit-retry", t("再试一次")).on_click(self.on(Cmd::Audit(Do::Go), cx))).into_any_element());
                return rows;
            }
            State::Waiting if ck.stopped => {
                rows.push(quiet(t("还没有开始筛查。点上方的继续。").into()).into_any_element());
                return rows;
            }
            State::Waiting | State::Working => {
                rows.push(div().flex().items_center().gap(px(8.)).py(px(24.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("audit-screening", 14., Theme::accent())).child(ck.doing.get(&tables_at).cloned().unwrap_or_else(|| t("读入数据表…").into())).into_any_element());
                return rows;
            }
            State::Done => {}
        }
        match ck.showing() {
            Shown::Leads => {
                // What a lead is, before any is read.
                rows.push(div().flex().items_start().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(8.)).bg(Theme::bg_sunken())
                    .child(div().flex_none().pt(px(2.)).child(ui::icon("info", 13., Theme::text_tertiary())))
                    .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(format!("{}{}", t(audit::DISCLAIMER), t("单位换算、四舍五入、派生的统计表都会留下同样的痕迹。"))))
                    .into_any_element());
                if ck.textless { rows.push(quiet(t("这份 PDF 没有读出文字（多半是扫描件）：只核查了数据表，没有对照论文。").into()).into_any_element()) }
                // The model's part: under way, failed, or not asked for.
                let parts: Vec<(usize, &audit::Step)> = run.steps.iter().enumerate().filter(|(_, step)| matches!(step.kind, Kind::Read | Kind::Review)).collect();
                let through = parts.iter().filter(|(_, step)| matches!(step.state, State::Done | State::Failed)).count();
                if parts.iter().any(|(_, step)| matches!(step.state, State::Working | State::Waiting)) && !ck.stopped {
                    let doing = parts.iter().find(|(_, step)| step.state == State::Working).and_then(|(at, _)| ck.doing.get(at).cloned()).unwrap_or_else(|| t("模型在复核线索…").into());
                    rows.push(under_way("audit-reviewing", format!("{doing} {through} / {}", parts.len())).into_any_element());
                }
                for (at, step) in parts.iter().filter(|(_, step)| step.state == State::Failed) {
                    rows.push(div().flex().items_center().gap(px(10.)).child(ui::error_line(&format!("{}：{}", t(step_label(step.kind)), crate::i18n::reasons(&step.error))).flex_1().min_w_0()).child(ui::secondary_button(("audit-again", *at), t("再试一次")).on_click(self.on(Cmd::Audit(Do::Go), cx))).into_any_element());
                }
                if run.leads.is_empty() {
                    rows.push(div().py(px(18.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(t("规则没有筛出线索。通过筛查不等于数据真实。")).into_any_element());
                    return rows;
                }
                let score = run.score();
                rows.push(div().flex().items_start().gap(px(8.)).pt(px(4.))
                    .child(ui::chip(tf!("最强的线索：{}", "Strongest lead: {}", t(audit::band_label(score))), band_colour(score), Theme::bg_sunken()).flex_none())
                    .child(div().flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary()).child(t(screen::conclusion(score))))
                    .into_any_element());
                // What still wants checking first; what a model found explained after it. One struck out stays where it was.
                let groups: [(&str, Box<dyn Fn(&&Lead) -> bool>); 2] = [("待核对", Box::new(|lead| lead.reading != Reading::Explained)), ("模型认为有合理解释", Box::new(|lead| lead.reading == Reading::Explained))];
                for (name, belongs) in groups {
                    let leads: Vec<&Lead> = run.leads.iter().filter(|lead| belongs(lead)).collect();
                    if leads.is_empty() { continue }
                    rows.push(ui::caption(SharedString::from(format!("{} {}", t(name), leads.iter().filter(|lead| !lead.cut).count()))).pt(px(12.)).into_any_element());
                    for lead in leads { rows.push(self.audit_lead(run, lead, cx)) }
                }
                if run.left_out > 0 { rows.push(quiet(tn!("另有 {n} 条较弱的线索没有列出。", "{n} were not listed.", run.left_out, "weaker lead")).pt(px(6.)).into_any_element()) }
                if !ck.busy() && run.leads.iter().any(|lead| !lead.cut) {
                    rows.push(div().flex().items_center().gap(px(10.)).pt(px(18.)).pb(px(24.))
                        .child(ui::secondary_button("audit-digest", t("让助手写核查说明")).on_click(self.on(Cmd::Audit(Do::Digest), cx)))
                        .child(div().flex_1().min_w_0().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("划掉的线索不会交过去。每一条都请对照原始记录再下判断。")))
                        .into_any_element());
                }
            }
            Shown::Tables => self.audit_table_rows(&mut rows, cx),
            Shown::Paper => self.audit_paper_rows(&mut rows, cx),
        }
        rows
    }

    /// One lead as a card: its number and what it is, where it is, what the rule says, how a model read it, and
    /// under a fold the cells themselves as the file has them.
    fn audit_lead(&self, run: &Auditing, lead: &Lead, cx: &mut Context<Self>) -> AnyElement {
        let id = lead.id;
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return div().into_any_element() };
        let open = ck.open.contains(&id);
        let act = |key: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(SharedString::from(format!("{key}-{id}")), icon, Theme::text_tertiary(), tip).on_click(this.on(Cmd::Audit(cmd), cx));
        let number = div().flex_none().w(text_px(NUMBER_W)).h(text_px(22.)).flex().items_center().justify_center().rounded(px(5.)).bg(Theme::bg_sunken())
            .text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else { band_colour(lead.score) })
            .child(format!("T{id}"));
        let title = format!("{} · {}", t(cells::kind_label(&lead.kind)), lead.target);
        let head = div().flex().items_start().gap(px(8.))
            .child(number)
            .child(self.selectable(format!("audit-lead-title-{id}"), title, cx).flex_1().min_w_0().text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else { Theme::text() }).when(lead.cut, |d| d.line_through()))
            .children((lead.reading != Reading::Unread && !lead.cut).then(|| ui::chip(t(lead.reading.label()), reading_colour(lead.reading), Theme::bg_sunken()).flex_none()))
            .child(act("audit-lead-cut", if lead.cut { "undo-2" } else { "x" }, if lead.cut { t("恢复这条线索").to_string() } else { t("划掉：核对过了，或者不必看；交给对话或复制时不带它").to_string() }, Do::Cut(id, !lead.cut), self, cx));
        let card = div().flex().flex_col().gap(px(6.)).py(px(10.)).border_b_1().border_color(Theme::line()).child(head);
        if lead.cut { return card.into_any_element() }
        let place = match run.sheet(lead.file, &lead.table) {
            // A table that is its worksheet is named once.
            Some(sheet) if sheet.worksheet == lead.table => format!("{} {}", run.table_name(lead.file, &lead.table), sheet.range),
            Some(sheet) => format!("{} · {} {}", run.table_name(lead.file, &lead.table), sheet.worksheet, sheet.range),
            None => run.table_name(lead.file, &lead.table),
        };
        let likeness = screen::likeness(&lead.kind, &lead.target, &lead.detail);
        let note = lead.note.checked_sub(1).and_then(|at| run.brief.as_ref()?.notes.get(at));
        let cells = if lead.block.is_some() { t("统计表").to_string() } else { tn!("{n} 个单元格", "{n}", lead.marked, "cell") };
        let has_cells = lead.excerpt.is_some() || lead.block.is_some() || !lead.sides.is_empty();
        let foot = div().flex().items_center().gap(px(6.)).min_h(text_px(24.))
            .when(has_cells, |d| d.child(div().id(("audit-lead-cells", id)).flex().flex_none().items_center().gap(px(4.)).h(text_px(24.)).px(px(8.)).rounded(px(6.)).border_1().border_color(if open { Theme::accent() } else { Theme::line() }).bg(if open { Theme::accent_soft() } else { Theme::bg_body() })
                .text_size(text_px(12.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .tooltip(ui::tip(if open { t("收起") } else { t("展开：表里的这一段，标出线索说的单元格") }))
                .child(ui::icon("layout-grid", 12., Theme::accent())).child(cells).child(ui::icon(if open { "chevron-up" } else { "chevron-down" }, 12., Theme::accent()))
                .on_click(self.on(Cmd::Audit(Do::Detail(id)), cx))))
            .child(div().flex_1())
            .child(act("audit-lead-hand", "quote", t("把这条线索交给对话").into(), Do::Hand(Some(id)), self, cx));
        let mut body = div().flex().flex_col().gap(px(6.)).pl(text_px(NUMBER_W) + px(8.))
            .child(self.selectable(format!("audit-lead-place-{id}"), place, cx).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()))
            .child(self.selectable(format!("audit-lead-detail-{id}"), lead.detail.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()));
        if lead.reading != Reading::Unread && !lead.reason.is_empty() {
            body = body.child(div().flex().items_start().gap(px(8.))
                .child(div().flex_none().pt(px(1.)).text_size(text_px(11.5)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(t("模型")))
                .child(self.selectable(format!("audit-lead-reason-{id}"), lead.reason.clone(), cx).flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary())));
        }
        if let Some(note) = note {
            body = body.child(div().flex().items_start().gap(px(8.)).pl(px(10.)).border_l_2().border_color(Theme::line_strong())
                .child(self.selectable(format!("audit-lead-note-{id}"), format!("N{} {}", lead.note, note.says), cx).flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()))
                .children(note.page.filter(|_| note.found).map(|page| self.audit_page_chip(format!("audit-lead-note-page-{id}").into(), page, note.quote.clone(), cx))));
        }
        if !lead.check.is_empty() {
            body = body.child(div().flex().items_start().gap(px(8.))
                .child(div().flex_none().pt(px(1.)).text_size(text_px(11.5)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(t("该核对")))
                .child(self.selectable(format!("audit-lead-check-{id}"), lead.check.clone(), cx).flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())));
        }
        body = body.child(foot);
        if open {
            if let Some((name, means)) = likeness { body = body.child(div().text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(format!("{}：{}", t(name), t(means)))) }
            if let Some(excerpt) = &lead.excerpt { body = body.child(excerpt_grid(format!("audit-excerpt-{id}").into(), excerpt)) }
            if let Some(block) = &lead.block { body = body.child(block_grid(format!("audit-block-{id}").into(), block)) }
            for (n, side) in lead.sides.iter().enumerate() {
                body = body.child(div().pt(px(2.)).text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(run.table_name(side.file, &side.table))).child(excerpt_grid(format!("audit-side-{id}-{n}").into(), &side.excerpt));
            }
        }
        card.child(body).into_any_element()
    }

    /// A page of the paper as a chip that opens the PDF at a sentence.
    fn audit_page_chip(&self, key: SharedString, page: usize, quote: String, cx: &mut Context<Self>) -> Stateful<Div> {
        div().id(key).flex().flex_none().items_center().h(text_px(20.)).px(px(6.)).rounded(px(5.)).border_1().border_color(Theme::line()).text_size(text_px(11.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t("在 PDF 里打开这句话"))).child(tf!("第 {} 页", "Page {}", page)).on_click(self.on(Cmd::Audit(Do::Goto(page, quote)), cx))
    }

    /// The files and the tables read of them, and what the rules say of what they looked at and did not do.
    fn audit_table_rows(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return };
        let run = &ck.run;
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        for (at, material) in run.materials.iter().enumerate() {
            rows.push(div().flex().items_center().gap(px(8.)).pt(px(if at == 0 { 4. } else { 14. }))
                .child(ui::icon("file-text", 13., Theme::text_tertiary()))
                .child(self.selectable(format!("audit-file-{at}"), material.name.clone(), cx).flex_1().min_w_0().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
                .child(div().flex_none().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(tn!("{n} 张表", "{n}", material.tables, "table")))
                .into_any_element());
            if !material.error.is_empty() { rows.push(ui::error_line(&crate::i18n::reasons(&material.error)).into_any_element()) }
            for (n, sheet) in run.sheets.iter().enumerate().filter(|(_, sheet)| sheet.file == at) {
                let leads = run.leads.iter().filter(|lead| lead.file == at && lead.table == sheet.name && lead.open()).count();
                rows.push(div().flex().items_center().gap(px(8.)).py(px(6.)).border_b_1().border_color(Theme::line())
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                        .child(self.selectable(format!("audit-sheet-{n}"), sheet.name.clone(), cx).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()))
                        .child(quiet(tf!("{} · {} 行 × {} 列", "{} · {} rows × {} columns", sheet.range, sheet.rows, sheet.width))))
                    .when(leads > 0, |d| d.child(ui::chip(tn!("{n} 条线索", "{n}", leads, "lead"), band_colour(sheet.score), Theme::bg_sunken()).flex_none()))
                    .into_any_element());
            }
        }
        // The tables found and not chosen, and the way back to the choice.
        if !run.found.is_empty() {
            let (picked, all) = run.picked(None);
            rows.push(div().flex().items_center().gap(px(10.)).pt(px(10.))
                .child(quiet(tf!("文件里共找到 {} 张表，筛查了选中的 {} 张。", "{} tables were found in the files; the {} chosen were screened.", all, picked)).flex_1().min_w_0())
                .when(!ck.busy(), |d| d.child(ui::secondary_button("audit-choose-again", t("重新选表")).tooltip(ui::tip(t("回到选表：这次筛出的线索和模型的复核会清掉"))).on_click(self.on(Cmd::Audit(Do::ChooseAgain), cx))))
                .into_any_element());
        }
        rows.push(ui::caption(t("规则做了什么")).pt(px(14.)).into_any_element());
        rows.push(quiet(format!("{}{}", t("每张表查：数值重复、行与行的倍数或差值、取整断层、两列固定关系、均值能否由整数得到（GRIM）、统计表能否由原始数据复算、数字分布；表与表之间查共有的数值。"), t(audit::NOT_DONE))).into_any_element());
        for (n, check) in run.checks.iter().enumerate() {
            rows.push(self.selectable(format!("audit-check-{n}"), check.clone(), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).into_any_element());
        }
    }

    /// What the paper is and what it says of its data, each note with its sentence and the way to it.
    fn audit_paper_rows(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(ck) = self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()) else { return };
        let run = &ck.run;
        let Some(brief) = run.brief.as_ref() else { return };
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        rows.push(self.selectable("audit-summary", brief.summary.clone(), cx).pt(px(4.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()).into_any_element());
        rows.push(quiet([brief.field.clone(), tf!("{} 页", "{} pages", run.pages)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")).into_any_element());
        if run.read_to < run.pages { rows.push(div().flex().items_center().gap(px(5.)).text_size(text_px(12.)).text_color(Theme::warning()).child(ui::icon("triangle-alert", 12., Theme::warning())).child(tf!("论文太长，只读到第 {} 页（共 {}）", "The paper is long: read up to page {} of {}", run.read_to, run.pages)).into_any_element()) }
        rows.push(ui::caption(SharedString::from(format!("{} {}", t("论文对数据的交代"), brief.notes.len()))).pt(px(12.)).into_any_element());
        if brief.notes.is_empty() { rows.push(quiet(t("没有读到：论文里没有交代测量、重复、换算或统计的句子，或者模型没有摘出来。").into()).into_any_element()) }
        for (n, note) in brief.notes.iter().enumerate() {
            rows.push(div().flex().flex_col().gap(px(4.)).py(px(8.)).border_b_1().border_color(Theme::line())
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().flex_none().text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(format!("N{}", n + 1)))
                    .child(ui::chip(t(audit::about_label(&note.about)), Theme::text_secondary(), Theme::bg_sunken()).flex_none())
                    .child(div().flex_1())
                    .children(match (note.page, note.found) {
                        (Some(page), true) => Some(self.audit_page_chip(format!("audit-note-page-{n}").into(), page, note.quote.clone(), cx).into_any_element()),
                        _ if !note.quote.is_empty() => Some(div().flex().flex_none().items_center().gap(px(4.)).text_size(text_px(11.5)).text_color(Theme::warning()).child(ui::icon("triangle-alert", 11., Theme::warning())).child(t("原文里没有找到这句话")).into_any_element()),
                        _ => None,
                    }))
                .child(self.selectable(format!("audit-note-says-{n}"), note.says.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()))
                .when(!note.quote.is_empty(), |d| d.child(self.selectable(format!("audit-note-quote-{n}"), note.quote.clone(), cx).pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary())))
                .into_any_element());
        }
        rows.push(quiet(t("这些是模型从论文里摘出的句子：页码只在原文里找到这句话时才给。").into()).pt(px(4.)).into_any_element());
    }
}

/// One cell of a table shown under a lead.
pub(crate) fn grid_cell(words: &str, width: f32, colour: Hsla, fill: Option<Hsla>) -> Div {
    div().flex_none().w(px(width)).px(px(5.)).py(px(2.)).truncate().text_color(colour).when_some(fill, |d, fill| d.bg(fill)).child(SharedString::from(ui::one_line(words)))
}

/// The part of a table a lead is about, as the file has it: every column under its name and its address, every
/// row under its number, the cells the lead names filled, the columns it is about in the text's own colour and
/// the rest quieter. It scrolls sideways where the column is narrower than its cells.
fn excerpt_grid(key: SharedString, excerpt: &screen::Excerpt) -> Stateful<Div> {
    let head = div().flex().border_b_1().border_color(Theme::line())
        .child(grid_cell(if excerpt.sideways { t("列") } else { t("行") }, ROW_W, Theme::text_tertiary(), None))
        .children(excerpt.columns.iter().map(|column| div().flex_none().w(px(CELL_W)).px(px(5.)).py(px(2.)).flex().flex_col()
            .child(div().truncate().font_weight(if column.flagged { FontWeight::MEDIUM } else { FontWeight::NORMAL }).text_color(if column.flagged { Theme::text() } else { Theme::text_secondary() }).child(SharedString::from(ui::one_line(&column.name))))
            .child(div().truncate().text_color(Theme::text_tertiary()).child(SharedString::from(column.at.clone())))));
    let rows = excerpt.rows.iter().map(|row| {
        div().flex().flex_col()
            // Rows left out between two that are shown.
            .when(row.gap, |d| d.child(div().pl(px(5.)).text_color(Theme::text_tertiary()).child("⋯")))
            .child(div().flex().child(grid_cell(&row.at, ROW_W, Theme::text_tertiary(), None)).children(row.cells.iter().map(|(value, mark)| match mark {
                2 => grid_cell(value, CELL_W, Theme::text(), Some(Theme::found())),
                1 => grid_cell(value, CELL_W, Theme::text(), None),
                _ => grid_cell(value, CELL_W, Theme::text_tertiary(), None),
            })))
    });
    div().id(key).overflow_x_scroll().rounded(px(6.)).border_1().border_color(Theme::line()).text_size(text_px(11.5)).line_height(text_px(17.))
        .child(div().flex().flex_col().child(head).children(rows)
            .when(excerpt.more_rows > 0, |d| d.child(div().px(px(5.)).py(px(2.)).text_color(Theme::text_tertiary()).child(tn!("另有 {n} 行没有显示", "{n} not shown", excerpt.more_rows, "more row")))))
}

/// A statistics table a lead is about, the rows it names filled.
fn block_grid(key: SharedString, block: &cells::BlockView) -> Stateful<Div> {
    let head = div().flex().border_b_1().border_color(Theme::line()).children(block.header.iter().map(|name| grid_cell(name, CELL_W, Theme::text_secondary(), None)));
    let rows = block.rows.iter().enumerate().map(|(n, row)| {
        let hit = block.hits.contains(&n);
        div().flex().when(hit, |d| d.bg(Theme::found())).children(row.iter().map(|value| grid_cell(value, CELL_W, if hit { Theme::text() } else { Theme::text_secondary() }, None)))
    });
    div().id(key).overflow_x_scroll().rounded(px(6.)).border_1().border_color(Theme::line()).text_size(text_px(11.5)).line_height(text_px(17.))
        .child(div().flex().flex_col().child(div().px(px(5.)).py(px(2.)).text_color(Theme::text_tertiary()).child(tf!("统计表，起于 {}", "Statistics table from {}", block.at))).child(head).children(rows))
}

#[cfg(test)]
mod tests {
    use super::{doing_words, lead_in_words, step_label};
    use wisp_core::audit::{self, cells, screen, Auditing, Kind, Lead, Material, Progress, Reading};

    #[test]
    fn what_is_being_done_is_said_in_a_few_words() {
        assert_eq!(doing_words(Kind::Tables, &Progress::File(0, 2, "S1.xlsx".into())), "读入 S1.xlsx（1 / 2）");
        assert_eq!(doing_words(Kind::Tables, &Progress::Table(3, 10)), "按规则筛查第 4 / 10 张表");
        assert_eq!((doing_words(Kind::Read, &Progress::Asking), doing_words(Kind::Review, &Progress::Asking)), ("读论文对数据的交代…".to_string(), "模型在复核线索…".to_string()));
    }

    #[test]
    fn a_lead_handed_over_says_where_it_is_and_that_it_is_a_lead() {
        let run = Auditing { title: "T".into(), materials: vec![Material { name: "S1.xlsx".into(), ..Default::default() }], ..Default::default() };
        let lead = Lead { id: 3, kind: "copied_values".into(), table: "Fig2".into(), target: "WT".into(), score: 80.0, detail: "第 3–6 行与第 9–12 行完全相同。".into(), ..Default::default() };
        assert_eq!(lead_in_words(&run, &lead), format!("《T》数据核查里的一条线索，在文件 S1.xlsx 的表 Fig2。{}数据表是这次对话里这篇文献的附件。\n- T3 〔数值重复 · 很强〕WT：第 3–6 行与第 9–12 行完全相同。", audit::DISCLAIMER));
    }

    #[test]
    fn every_label_of_the_engine_has_english() {
        let english: std::collections::HashMap<String, String> = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
        let mut labels: Vec<&str> = cells::KINDS.iter().map(|kind| kind.1).collect();
        labels.extend(audit::ABOUTS.iter().map(|about| about.1));
        labels.extend([Reading::Explained, Reading::Stands, Reading::Unclear].map(Reading::label));
        labels.extend([90.0, 60.0, 30.0, 0.0].map(audit::band_label));
        labels.extend([90.0, 60.0, 30.0, 0.0].map(screen::conclusion));
        labels.extend([Kind::Tables, Kind::Read, Kind::Review, Kind::Find].map(step_label));
        labels.extend(audit::pictures::KINDS.iter().map(|kind| kind.1));
        labels.extend([audit::pictures::PLOT, audit::pictures::EMPTY, audit::pictures::SMALL, audit::pictures::NOT_DONE]);
        labels.extend(crate::audit_desk::LABELS);
        labels.extend(crate::audit_desk::WHYS);
        labels.extend(crate::audit_pictures::LABELS);
        labels.extend([audit::DISCLAIMER, audit::NOT_DONE, Auditing::default().digest_request()]);
        // What the marks on a lead's cells mean, by the words of the rule that made it.
        for (kind, detail) in [("fixed_relation", "3 个对应列均保持同一差值"), ("copied_values", "模板循环重复"), ("copied_values", "只差整十"), ("copied_values", "同一差值"), ("copied_values", "同一比例"), ("copied_values", "复制后改了"), ("copied_values", "完全相同")] {
            let (name, means) = screen::likeness(kind, "", detail).unwrap();
            labels.extend([name, means]);
        }
        for label in labels { assert!(english.contains_key(label), "{label}") }
    }
}
