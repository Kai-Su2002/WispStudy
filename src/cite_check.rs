//! 引文核查 as the window runs it (`wisp_core::citecheck` is the record and the question): a sentence selected in a PDF
//! with its citations is held against what the works it cites say.
//!
//! 「引文核查」 on the selection's bar goes to 助手 and puts a card over its box: the sentence, and a row for each work it
//! cites. A work the library has is taken as it is; the others are looked up by their entries and taken in, a few at a
//! time, with an open full text when one is to be had, quietly (the card says what came of each). One without a full text
//! waits for the person to bring the PDF: the card stays, in the library's database, over a restart too. Once every work
//! has its text the assistant is asked, by itself when nothing was said in its conversation yet, else by the card's button.
//!
//! Where each work stands is worked out when the library was read anew (`stale`), never in a frame.

use crate::app::{Cmd, Page, Talk, Workspace};
use crate::i18n::t;
use crate::library_find::Adding;
use crate::pdf::PdfView;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use wisp_core::citecheck::{self, Check, MOST, Ref, State};
use wisp_core::citeref::Selected;
use wisp_core::model::Paper;
use wisp_core::reflist::Entry;

/// The works looked up side by side: each asks several services.
const TOGETHER: usize = 2;
/// The tallest the works of a card stand before they scroll.
const ROWS_TALL: f32 = 190.;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Ask now, whatever has its text by now.
    Ask(String),
    /// The check is put away; what it took into the library stays.
    Drop(String),
    /// The n-th work is none of the check's.
    DropRef(String, usize),
    /// The n-th work looked up again.
    Again(String, usize),
    /// A check that waits is unfolded, in the place of the one that is.
    Show(String),
    /// Each a line again.
    Fold,
    /// The sentence, where it stands in its PDF.
    Go(String),
}

/// A work of a check as its row shows it.
#[derive(Clone)]
struct Work {
    state: State,
    /// The paper of the library it is, by its id, as it is named for short and its title.
    paper: Option<(String, String, String)>,
    /// It has a page on the web to open.
    link: bool,
}

/// The checks of a library that wait for their question.
#[derive(Default)]
pub struct CiteChecks {
    loaded: bool,
    /// The newest first.
    checks: Vec<Check>,
    /// Beside them, the works of each.
    works: Vec<Vec<Work>>,
    /// The library was read again, or a text.
    pub stale: bool,
    /// The one unfolded by hand; else the newest while nothing was said in the conversation, and none after: a card that may
    /// stand for days is a line over what is talked of meanwhile.
    shown: Option<String>,
    /// The entries being looked up for a check.
    looking: HashSet<String>,
    /// Those not asked by themselves (again): their question was refused, or the person was told they are ready.
    held: HashSet<String>,
    scroll: ScrollHandle,
}

impl CiteChecks {
    fn at(&self, id: &str) -> Option<usize> {
        self.checks.iter().position(|check| check.id == id)
    }

    fn states(&self, at: usize) -> Vec<State> {
        self.works.get(at).map(|works| works.iter().map(|work| work.state).collect()).unwrap_or_default()
    }
}

impl Workspace {
    /// 「引文核查」 was pressed over a selection (`PdfEvent::CheckCites`): 助手 is on show with the check over its box.
    pub(crate) fn cite_check_begin(&mut self, view: &Entity<PdfView>, page: usize, selected: Selected, entries: Vec<Option<Entry>>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(paper) = lib.apart(view).or_else(|| lib.selected.clone()) else { return };
        let apart = lib.windows.iter().any(|open| open.view == *view);
        self.cite_check_of(paper, page, selected, entries, apart, cx);
    }

    /// The same of a sentence of any paper, as 引文图 finds one. `apart`: it was asked for in a window of its own.
    pub(crate) fn cite_check_of(&mut self, paper: String, page: usize, selected: Selected, entries: Vec<Option<Entry>>, apart: bool, cx: &mut Context<Self>) {
        if selected.cited.len() > MOST { return self.fail(tf!("选中的文字引用了 {} 条文献，一次最多核查 {MOST} 条。少选几句再试。", "The selected text cites {} works; at most {MOST} can be checked at a time. Select fewer sentences.", selected.cited.len()), cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let refs = selected.cited.iter().zip(entries).map(|((number, _), entry)| Ref { number: *number, entry: entry.map(|entry| entry.text).unwrap_or_default(), ..Default::default() }).collect();
        let mut check = Check { paper, page, sentence: selected.text, refs, ..Default::default() };
        if let Err(error) = lib.store.save_cite_check(&mut check) { return self.fail(format!("{error:#}"), cx) }
        (lib.cite_checks.loaded, lib.cite_checks.stale) = (false, true);
        // In the one conversation of a draft something may have been said.
        lib.cite_checks.shown = lib.info.draft.then_some(check.id);
        // A viewer says it without its window, which is in use while it does; one in a window of its own hands over to the main one.
        let (window, this) = (self.main_window, cx.weak_entity());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if apart { window.activate_window() }
                this.update(cx, |this, cx| {
                    this.cite_check_room(window, cx);
                    if !this.in_draft() { this.run(Cmd::SetPage(Page::Ask), window, cx) }
                    cx.notify();
                })
            });
        });
    }

    /// The library's conversation is made ready for a check: a new one, unless nothing was said in it yet or it is the one
    /// conversation of a draft. What is being written in its box stays there.
    pub(crate) fn cite_check_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.lib.as_ref().filter(|lib| !lib.info.draft).map(|lib| &lib.library_chat) else { return };
        if chat.messages.is_empty() && chat.history.is_none() { return }
        let written = chat.input.read(cx).text().to_string();
        self.run(Cmd::NewChat(Talk::Library), window, cx);
        if let Some(lib) = self.lib.as_ref().filter(|_| !written.is_empty()) { lib.library_chat.input.update(cx, |input, cx| input.set_text(&written, cx)) }
    }

    /// Before a library is drawn: where its checks stand, when anything changed since; what is to be looked up is, and a
    /// check whose texts are all there is asked.
    pub(crate) fn tend_cite_checks(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if !lib.cite_checks.loaded {
            lib.cite_checks.checks = lib.store.cite_checks().unwrap_or_default();
            (lib.cite_checks.loaded, lib.cite_checks.stale) = (true, true);
        }
        if !lib.cite_checks.stale { return }
        lib.cite_checks.stale = false;
        lib.cite_checks.works.clear();
        if lib.cite_checks.checks.is_empty() { return }
        let english = crate::i18n::is_english();
        let (mut works, mut due, mut unread) = (vec![], vec![], false);
        for check in &mut lib.cite_checks.checks {
            // What the reference list's own 「+」 took in meanwhile is known by the entry.
            for cited in check.refs.iter_mut().filter(|cited| cited.paper.is_empty()) { if let Some(Adding::Done(id)) = lib.adding.get(&cited.entry) { cited.paper = id.clone() } }
            let held = citecheck::held(&check.refs, &lib.papers);
            works.push(check.refs.iter().zip(held).map(|(cited, paper): (&Ref, Option<&Paper>)| {
                // A file just taken in is there before its text is.
                let reading = paper.is_some_and(|paper| lib.files.iter().any(|file| file.paper_id == paper.id && file.kind == "fulltext" && (lib.extracting.contains(&file.id) || matches!(lib.store.fulltext_pages(&file.id), Ok(None)) && { unread = true; true })));
                let state = cited.state(paper, matches!(lib.adding.get(&cited.entry), Some(Adding::Working)), reading);
                if state == State::Due { due.push((check.id.clone(), cited.entry.clone())) }
                Work { state, link: paper.is_some_and(|paper| !paper.link().is_empty()), paper: paper.map(|paper| (paper.id.clone(), wisp_core::mention::short_name(paper, english), ui::one_line(&paper.title))) }
            }).collect::<Vec<_>>());
        }
        lib.cite_checks.works = works;
        let free = TOGETHER.saturating_sub(lib.cite_checks.looking.len());
        for (id, entry) in due.into_iter().take(free) { self.cite_check_look(id, entry, cx) }
        if unread { self.extract_missing(cx) }
        // Asked once this frame is drawn: a question changes the conversation being drawn.
        let ready = self.lib.as_ref().is_some_and(|lib| (0..lib.cite_checks.checks.len()).any(|at| !lib.cite_checks.held.contains(&lib.cite_checks.checks[at].id) && citecheck::ready(&lib.cite_checks.states(at))));
        if ready {
            let this = cx.weak_entity();
            cx.defer(move |cx| { let _ = this.update(cx, |this, cx| this.cite_check_ready(cx)); });
        }
    }

    /// A work is looked up by its entry: taken in unless the library has it, and its open full text with it.
    fn cite_check_look(&mut self, id: String, entry: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if !lib.cite_checks.looking.insert(entry.clone()) { return }
        let asked = entry.clone();
        self.fetch_reference(entry.clone(), String::new(), cx, move |this, came, cx| {
            let Some(lib) = this.lib.as_mut() else { return };
            lib.cite_checks.looking.remove(&asked);
            lib.cite_checks.stale = true;
            let (paper, reason) = match came {
                Ok(came) if !came.paper.is_empty() => (came.paper, String::new()),
                Ok(came) => (String::new(), match came.outcome.as_str() {
                    "in_trash" => t("它在回收站里。还原后会接着核查。").to_string(),
                    "not_found" => t("Crossref 里没有查到相符的记录。把它加进文献库后会自动认出来。").to_string(),
                    _ => crate::i18n::reasons(&came.reason),
                }),
                Err(error) => (String::new(), error),
            };
            // The same work may be cited by several sentences that wait.
            for check in &mut lib.cite_checks.checks {
                let mut changed = check.id == id;
                for cited in check.refs.iter_mut().filter(|cited| cited.entry == asked) {
                    (cited.looked, cited.reason, changed) = (true, reason.clone(), true);
                    if !paper.is_empty() { cited.paper = paper.clone() }
                }
                if changed { let _ = lib.store.save_cite_check(check); }
            }
            // The PDF on show may be this paper's. The next is looked up from here: a window out of sight draws nothing.
            if !this.away {
                this.ensure_pdf(cx);
                this.tend_cite_checks(cx);
            }
            cx.notify();
        });
        if let Some(lib) = self.lib.as_mut() { lib.cite_checks.stale = true }
        cx.notify();
    }

    /// Checks whose texts are all there: the first is asked when nothing was said in the conversation yet, and the person
    /// is told of the others once.
    fn cite_check_ready(&mut self, cx: &mut Context<Self>) {
        let configured = !self.chat_profile(crate::mention::Place::Chat(Talk::Library)).key().is_empty();
        let Some(lib) = self.lib.as_mut() else { return };
        let ready: Vec<String> = (0..lib.cite_checks.checks.len()).filter(|at| citecheck::ready(&lib.cite_checks.states(*at))).map(|at| lib.cite_checks.checks[at].id.clone()).filter(|id| !lib.cite_checks.held.contains(id)).collect();
        let Some(first) = ready.first().cloned() else { return };
        let on_show = lib.info.draft || lib.page == Page::Ask;
        lib.cite_checks.held.extend(ready);
        let chat = &lib.library_chat;
        let free = !chat.busy && chat.history.is_none() && (chat.messages.is_empty() || lib.info.draft);
        if configured && free && self.cite_check_ask(&first, cx) {
            if !on_show { self.say_with(t("引文核查要的全文齐了，助手开始核查。"), t("去看"), Cmd::SetPage(Page::Ask), cx) }
            return;
        }
        if let Some(lib) = self.lib.as_mut() { lib.cite_checks.shown = Some(first) }
        if !on_show { self.say_with(t("引文核查要的全文齐了，可以开始核查。"), t("去看"), Cmd::SetPage(Page::Ask), cx) }
        cx.notify();
    }

    /// The check is put to the library's conversation, the works it cites handed over whole when it is a new one. True when it was sent.
    fn cite_check_ask(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut() else { return false };
        let Some(at) = lib.cite_checks.at(id) else { return false };
        let check = &lib.cite_checks.checks[at];
        let named = |id: &str| lib.keys.key(id).map(wisp_core::mention::paper_token);
        let held: Vec<Option<String>> = lib.cite_checks.works.get(at).map(|works| works.iter().map(|work| work.paper.as_ref().map(|(id, ..)| id.clone())).collect()).unwrap_or_default();
        let citing = named(&check.paper).or_else(|| lib.paper(&check.paper).map(|paper| tf!("“{}”", "“{}”", ui::one_line(&paper.title)))).unwrap_or_default();
        let works: Vec<Option<String>> = held.iter().map(|id| named(id.as_ref()?)).collect();
        let question = check.question(&citing, &works, crate::i18n::is_english());
        let mut whole: Vec<String> = vec![];
        for id in held.into_iter().flatten() { if !whole.contains(&id) { whole.push(id) } }
        let chat = &mut lib.library_chat;
        if chat.messages.is_empty() { chat.whole = whole }
        if !self.send_question(Talk::Library, Some((question, vec![], vec![])), None, cx) {
            // What is asked here next is not about these works.
            if let Some(lib) = self.lib.as_mut().filter(|lib| lib.library_chat.messages.is_empty()) { lib.library_chat.whole.clear() }
            return false;
        }
        self.cite_check_drop(id);
        cx.notify();
        true
    }

    fn cite_check_drop(&mut self, id: &str) {
        let Some(lib) = self.lib.as_mut() else { return };
        let _ = lib.store.drop_cite_check(id);
        if let Some(at) = lib.cite_checks.at(id) {
            lib.cite_checks.checks.remove(at);
            if at < lib.cite_checks.works.len() { lib.cite_checks.works.remove(at); }
        }
        lib.cite_checks.held.remove(id);
        lib.cite_checks.shown = None;
    }

    pub(crate) fn run_cite_check(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match what {
            Do::Ask(id) => {
                if lib.info.draft && lib.library_chat.busy { return self.say(t("助手正在回答。等它答完再开始核查。"), cx) }
                self.cite_check_room(window, cx);
                self.cite_check_ask(&id, cx);
            }
            Do::Drop(id) => self.cite_check_drop(&id),
            Do::DropRef(id, n) => {
                let Some(at) = lib.cite_checks.at(&id) else { return };
                if lib.cite_checks.checks[at].refs.len() < 2 { return self.run_cite_check(Do::Drop(id), window, cx) }
                let check = &mut lib.cite_checks.checks[at];
                if n < check.refs.len() { check.refs.remove(n); }
                let _ = lib.store.save_cite_check(check);
                lib.cite_checks.stale = true;
            }
            Do::Again(id, n) => {
                let Some(at) = lib.cite_checks.at(&id) else { return };
                let check = &mut lib.cite_checks.checks[at];
                let Some(cited) = check.refs.get_mut(n) else { return };
                (cited.looked, cited.reason) = (false, String::new());
                let _ = lib.store.save_cite_check(check);
                lib.cite_checks.stale = true;
            }
            Do::Show(id) => {
                lib.cite_checks.shown = Some(id);
                lib.cite_checks.scroll = ScrollHandle::new();
            }
            Do::Fold => lib.cite_checks.shown = None,
            Do::Go(id) => {
                let Some(check) = lib.cite_checks.at(&id).map(|at| &lib.cite_checks.checks[at]) else { return };
                let go = Cmd::GotoFile(check.paper.clone(), None, Some(check.page), check.sentence.clone());
                self.run(go, window, cx);
            }
        }
        cx.notify();
    }

    /// The debug step `citecheck:`.
    #[cfg(debug_assertions)]
    pub(crate) fn cite_check_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kept) = self.lib.as_ref().map(|lib| &lib.cite_checks) else { return };
        let (what, n) = step.split_once(';').unwrap_or((step, ""));
        let nth = n.parse::<usize>().unwrap_or(0);
        let Some(id) = kept.shown.clone().filter(|id| kept.at(id).is_some()).or_else(|| kept.checks.first().map(|check| check.id.clone())) else { return eprintln!("citecheck: none waits") };
        let what = match what {
            "ask" | "now" => Do::Ask(id),
            "drop" if n.is_empty() => Do::Drop(id),
            "drop" => Do::DropRef(id, nth),
            "again" => Do::Again(id, nth),
            "show" => Do::Show(kept.checks.get(nth).map(|check| check.id.clone()).unwrap_or(id)),
            "fold" => Do::Fold,
            "go" => Do::Go(id),
            _ => return eprintln!("citecheck: no step {step}"),
        };
        self.run_cite_check(what, window, cx);
    }

    /// The card over the box of the library's conversation: the check on show, and a line for each other that waits.
    pub(crate) fn render_cite_checks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let kept = &lib.cite_checks;
        if kept.checks.is_empty() || kept.works.len() != kept.checks.len() { return None }
        let talked = !lib.library_chat.messages.is_empty();
        let shown = kept.shown.as_ref().and_then(|id| kept.at(id)).or((!talked).then_some(0));
        let lines = (0..kept.checks.len()).filter(|at| Some(*at) != shown).map(|at| {
            let check = &kept.checks[at];
            let lacking = kept.states(at).iter().filter(|state| state.wants()).count();
            let said = if citecheck::ready(&kept.states(at)) { t("可以开始").to_string() } else if kept.states(at).iter().any(|state| state.moving()) { t("查找中").to_string() } else { tf!("缺 {lacking} 篇全文", "{lacking} without full text") };
            div()
                .id(SharedString::from(format!("cite-check-{}", check.id)))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(text_px(26.))
                .px(px(6.))
                .mx(px(-6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .text_size(text_px(12.))
                .text_color(Theme::text_tertiary())
                .when(shown.is_none(), |d| d.child(div().flex_none().text_color(Theme::text_secondary()).child(t("引文核查"))))
                .child(div().flex_1().min_w_0().truncate().child(ui::one_line(&check.sentence)))
                .child(div().flex_none().child(said))
                .child(ui::icon("chevron-up", 13., Theme::text_tertiary()))
                .on_click(self.on(Cmd::CiteCheck(Do::Show(check.id.clone())), cx))
        }).collect::<Vec<_>>();
        let Some(shown) = shown else {
            return Some(div().flex().flex_col().px(px(14.)).py(px(4.)).rounded(px(12.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).children(lines).into_any_element());
        };
        let check = &kept.checks[shown];
        let (id, states) = (check.id.clone(), kept.states(shown));
        let title = lib.paper(&check.paper).map(|paper| ui::one_line(&paper.title)).unwrap_or_default();
        let rows: Vec<Div> = check.refs.iter().zip(&kept.works[shown]).enumerate().map(|(n, (cited, work))| self.render_cited_work(&id, n, cited, work, cx)).collect();
        let lacking = states.iter().filter(|state| state.wants()).count();
        let ready = citecheck::ready(&states);
        let moving = states.iter().any(|state| state.moving());
        let some = states.contains(&State::Ready) || kept.works[shown].iter().any(|work| work.paper.is_some());
        let said = if ready {
            t("全文齐了。")
        } else if moving {
            t("正在把引用的文献加进文献库，并查找全文…")
        } else if lacking > 0 {
            t("缺的全文请你下载后添加，齐了会自动开始核查。这张卡片会一直留着，可以先去做别的。")
        } else {
            t("参考文献表里没有认出这几条，查不到是哪篇文献。")
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(12.))
                .border_1()
                .border_color(Theme::line_strong())
                .bg(Theme::bg_sunken())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(t("引文核查")))
                        .child(div().id("cite-check-from").flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).cursor_pointer().hover(|s| s.text_color(Theme::accent())).child(tf!("第 {} 页 · {title}", "Page {} · {title}", check.page)).tooltip(ui::tip(t("回到 PDF 里的这句话"))).on_click(self.on(Cmd::CiteCheck(Do::Go(id.clone())), cx)))
                        .when(talked, |d| d.child(ui::ghost_button("cite-check-fold", Some("chevron-down"), None).h(text_px(22.)).min_w(px(22.)).tooltip(ui::tip(t("收成一行，继续等着"))).on_click(self.on(Cmd::CiteCheck(Do::Fold), cx))))
                        .child(ui::ghost_button("cite-check-drop", Some("x"), None).h(text_px(22.)).min_w(px(22.)).tooltip(ui::tip(t("不核查了。已经加进文献库的文献会留着"))).on_click(self.on(Cmd::CiteCheck(Do::Drop(id.clone())), cx))),
                )
                .child(div().pl(px(10.)).border_l_2().border_color(Theme::accent()).child(div().line_clamp(3).text_ellipsis().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(ui::one_line(&check.sentence))))
                .child(div().id("cite-check-works").flex().flex_col().max_h(text_px(ROWS_TALL)).overflow_y_scroll().track_scroll(&kept.scroll).children(rows))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(said))
                        .when(ready, |d| d.child(ui::primary_button("cite-check-ask", t("开始核查")).h(text_px(28.)).on_click(self.on(Cmd::CiteCheck(Do::Ask(id.clone())), cx))))
                        .when(!ready && some, |d| d.child(ui::secondary_button("cite-check-now", t("不等了，先核查")).h(text_px(28.)).tooltip(ui::tip(t("没有全文的文献只看摘要，不能下定论的会写明"))).on_click(self.on(Cmd::CiteCheck(Do::Ask(id.clone())), cx)))),
                )
                .when(!lines.is_empty(), |d| d.child(div().flex().flex_col().pt(px(6.)).border_t_1().border_color(Theme::line()).children(lines)))
                .into_any_element(),
        )
    }

    /// The n-th work a check cites: its number, what it is, where it stands, and what the person can do about that.
    fn render_cited_work(&self, check: &str, n: usize, cited: &Ref, work: &Work, cx: &mut Context<Self>) -> Div {
        let key = |what: &str| SharedString::from(format!("cite-work-{what}-{check}-{n}"));
        let button = |what: &str, label: &'static str, cmd: Cmd, this: &Self, cx: &mut Context<Self>| ui::ghost_button(key(what), None, Some(label.into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.)).text_color(Theme::accent()).on_click(this.on(cmd, cx));
        let (mark, colour) = match work.state {
            State::Ready => ("check", Theme::success()),
            State::Unlisted => ("minus", Theme::text_tertiary()),
            _ => ("triangle-alert", Theme::warning()),
        };
        let said = match work.state {
            State::Ready => "",
            State::Due => t("排队中"),
            State::Working if work.paper.is_some() => t("查找全文"),
            State::Working => t("查找中"),
            State::Reading => t("读取全文"),
            State::NoText => t("没找到公开全文"),
            State::Unreadable => t("PDF 无文字"),
            State::Missing => t("没有加进文献库"),
            State::Unlisted => t("没有认出"),
        };
        // Why, where a word does not say it.
        let why = match work.state {
            State::Missing => cited.reason.clone(),
            State::NoText => t("没有找到可以直接下载的全文。到文章页面下载 PDF 后添加。").to_string(),
            State::Unreadable => t("这个 PDF 里读不出文字，可能是扫描件。换一份有文字的，或用文字识别。").to_string(),
            State::Unlisted => t("从参考文献表里没能切分出这一条。请到 PDF 里看它是哪篇文献。").to_string(),
            _ => String::new(),
        };
        let name = match &work.paper {
            Some((id, short, title)) => div().id(key("open")).flex().flex_1().min_w_0().gap(px(6.)).cursor_pointer().hover(|s| s.text_color(Theme::accent())).child(div().flex_none().child(short.clone())).child(div().flex_1().min_w_0().truncate().text_color(Theme::text_tertiary()).child(title.clone())).on_click(self.on(Cmd::Select(id.clone()), cx)),
            None => div().id(key("entry")).flex_1().min_w_0().truncate().text_color(Theme::text_secondary()).child(if cited.entry.is_empty() { t("参考文献表里没有认出这一条").to_string() } else { ui::one_line(&cited.entry) }).when(!cited.entry.is_empty(), |d| d.tooltip(ui::tip(cited.entry.clone()))),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .min_h(text_px(26.))
            .text_size(text_px(12.))
            .children(cited.number.map(|number| div().flex_none().w(text_px(26.)).text_color(Theme::text_tertiary()).child(format!("[{number}]"))))
            .child(if work.state.moving() { ui::spinner(key("turning"), 13., Theme::text_tertiary()).into_any_element() } else { ui::icon(mark, 13., colour).into_any_element() })
            .child(name)
            .when(!said.is_empty(), |d| d.child(div().id(key("said")).flex_none().text_color(if work.state.wants() { Theme::warning() } else { Theme::text_tertiary() }).child(said).when(!why.is_empty(), |d| d.tooltip(ui::tip(why)))))
            .when(work.state == State::Missing, |d| d.child(button("again", t("重试"), Cmd::CiteCheck(Do::Again(check.to_string(), n)), self, cx)))
            .when_some(work.paper.as_ref().filter(|_| matches!(work.state, State::NoText | State::Unreadable)), |d, (id, ..)| {
                d.when(work.link, |d| d.child(button("link", t("打开网页"), Cmd::OpenLink(id.clone()), self, cx))).child(button("attach", t("添加 PDF"), Cmd::AttachPdf(id.clone()), self, cx))
            })
            .when(!work.state.moving(), |d| d.child(ui::ghost_button(key("drop"), Some("x"), None).h(text_px(22.)).min_w(px(22.)).tooltip(ui::tip(t("不核查这一条"))).on_click(self.on(Cmd::CiteCheck(Do::DropRef(check.to_string(), n)), cx))))
    }
}
