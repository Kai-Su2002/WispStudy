//! 全库查找 (#273): the words in the list's search box looked for through the whole library, exactly, in
//! every full text and attachment, in the reading marks (the text marked and what was written on them), in
//! the notes, titles and abstracts (`wisp_core::find`). Enter in the search box, the offer at its end or the
//! palette shows the places where the list is, by paper, each with its page and its sentence; a click opens
//! the PDF there with the sentence or the mark lit, or the notes. Esc, or 返回列表, is the list again.
//! The search runs on the background executor, a stale one stops, and nothing is written.
//!
//! A place found in a paper's reference list is a work the library may not hold: its row ends in a 「+」 that
//! looks the entry up and takes the paper in with its open copy (`tools::add_reference`), on the person's click
//! only. What is looked up is the entry the row's tooltip shows, never the words in the search box.

use crate::app::{Cmd, Page, Tab, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use wisp_core::annotation::Kind;
use wisp_core::find::{self, Found, Hit, Place};
use wisp_core::store::Store;

/// The places of one paper listed at most; the paper's row says how many it has.
const PER_PAPER: usize = 30;
/// While the places are on show the search follows what is typed, after this pause.
const PAUSE: Duration = Duration::from_millis(350);
/// Characters of a passage shown ahead of the words, so they stay in view on one line.
const AHEAD: usize = 36;
/// Characters of a reference's entry its button says on hover: its authors, its title and most of its journal.
const ENTRY_SHOWN: usize = 260;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Look for what the search box holds (Enter in it, the offer at its end).
    Open,
    /// Look for these words: the palette's row. They are put in the search box first.
    Query(String),
    /// Back to the list.
    Close,
    /// The n-th row: a paper is shown, a place gone to.
    Go(usize),
    /// The n-th row, a place in a reference list: the work its entry cites joins the library, with its PDF when
    /// an open copy is to be had. Once it has, the same button opens that paper.
    Add(usize),
}

/// A reference being taken in, or the paper it became.
pub(crate) enum Adding {
    Working,
    Done(String),
}

enum Row {
    /// A paper: its id, how many places it has, how many are listed.
    Paper(String, usize, usize),
    /// A place: its index in `Found::hits`.
    Hit(usize),
}

#[derive(Default)]
pub struct Finding {
    /// The places are on show in the list's place.
    pub open: bool,
    /// The words asked for last, and whether that search is still going.
    asked: String,
    running: bool,
    /// The answer on show, and the words it is for.
    found: Option<Found>,
    shown: String,
    rows: Vec<Row>,
    /// The row the arrow keys are on.
    cursor: Option<usize>,
    /// Counts the searches asked: one whose number is no longer this stops, and its answer is dropped.
    asks: Arc<AtomicU64>,
    scroll: UniformListScrollHandle,
}

impl Finding {
    fn rows_of(found: &Found) -> Vec<Row> {
        let mut rows = vec![];
        for (n, hit) in found.hits.iter().enumerate() {
            if n == 0 || found.hits[n - 1].paper_id != hit.paper_id {
                let listed = found.hits[n..].iter().take_while(|h| h.paper_id == hit.paper_id).count();
                rows.push(Row::Paper(hit.paper_id.clone(), found.counts.get(&hit.paper_id).copied().unwrap_or(listed), listed));
            }
            rows.push(Row::Hit(n));
        }
        rows
    }
}

/// What became of an entry looked up (`Workspace::fetch_reference`): the row of `tools::add_reference`.
#[derive(Default)]
pub(crate) struct Fetched {
    pub outcome: String,
    pub pdf: String,
    pub title: String,
    /// The paper of the library it is; empty when it was not taken in.
    pub paper: String,
    pub reason: String,
    /// The tags it was put under, as a message ends, and why it could not be.
    pub under: String,
    pub untagged: Option<String>,
}

impl Workspace {
    pub(crate) fn run_find(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match what {
            Do::Open => {
                let query = lib.search.read(cx).text().trim().to_string();
                if query.is_empty() { return lib.search.read(cx).focus(window) }
                self.turn_page(Page::Papers, None, window, cx);
                let Some(lib) = self.lib.as_mut() else { return };
                // Enter on a row the arrows chose goes there; else the words are looked for (again).
                if lib.finding.open && lib.finding.asked == query && !lib.finding.running && let Some(at) = lib.finding.cursor { return self.run_find(Do::Go(at), window, cx) }
                self.find_start(query, false, cx);
            }
            Do::Query(words) => {
                // The list under the places is narrowed by the same words, as if they were typed.
                lib.search.update(cx, |input, cx| input.set_text(&words, cx));
                lib.search.read(cx).focus(window);
                lib.filters.search = words.clone();
                lib.refilter();
                self.turn_page(Page::Papers, None, window, cx);
                self.find_start(words.trim().to_string(), false, cx);
            }
            Do::Close => {
                lib.finding.asks.fetch_add(1, Ordering::Relaxed);
                lib.finding = Finding { asks: lib.finding.asks.clone(), ..Finding::default() };
            }
            Do::Go(at) => {
                lib.finding.cursor = Some(at);
                match lib.finding.rows.get(at) {
                    Some(Row::Paper(id, ..)) => {
                        let id = id.clone();
                        self.run(Cmd::Select(id), window, cx);
                    }
                    Some(Row::Hit(n)) => {
                        let Some(hit) = lib.finding.found.as_ref().and_then(|found| found.hits.get(*n)).cloned() else { return };
                        self.go_to_hit(hit, window, cx);
                    }
                    None => {}
                }
            }
            Do::Add(at) => {
                let entry = match lib.finding.rows.get(at) {
                    Some(Row::Hit(n)) => lib.finding.found.as_ref().and_then(|found| found.hits.get(*n)).map(|hit| hit.reference.clone()).unwrap_or_default(),
                    _ => String::new(),
                };
                self.add_reference(entry, String::new(), window, cx);
            }
        }
        cx.notify();
    }

    /// Take the work an entry of a reference list cites into the library: looked up by the entry's words, added
    /// unless the library holds it, its PDF fetched when an open copy is to be had. The entry's rows turn while it
    /// works; what came of it is said in a sentence that opens the paper. Nothing is added when no record says
    /// the entry's title.
    ///
    /// Also what the 「+」 of a paper's 参考文献 does (references.rs), where `doi` may be known from Crossref; what is
    /// under way is kept once for both (`Library::adding`), by the entry's words: several places may stand in one entry.
    pub(crate) fn add_reference(&mut self, entry: String, doi: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if entry.is_empty() { return }
        match lib.adding.get(&entry) {
            Some(Adding::Working) => return,
            Some(Adding::Done(id)) => {
                let id = id.clone();
                return self.run(Cmd::OpenPaper(id, Tab::Info), window, cx);
            }
            None => {}
        }
        self.fetch_reference(entry, doi, cx, |this, came, cx| {
            // Its library is off screen: what a sentence said would open there is in another one.
            if this.away { return }
            let Fetched { outcome, pdf, title, paper, reason, under, untagged } = match came {
                Ok(came) => came,
                Err(error) => return this.fail(error, cx),
            };
            if paper.is_empty() {
                let reason = match outcome.as_str() {
                    "in_trash" => tf!("「{title}」在回收站里，没有加入。", "“{title}” is in the trash and was not added."),
                    "not_found" => tf!("Crossref 里没有题目和这条参考文献相符的记录，没有加入。可以复制题目，到期刊或数据库里找到它的 DOI 或网址，再用「通过 DOI / PMID / 网址添加」。", "Crossref has no record whose title matches this reference, so nothing was added. Copy the title, find its DOI or web address at the journal or a database, then use “Add by DOI / PMID / web address”."),
                    _ => crate::i18n::reasons(&reason),
                };
                return this.fail(reason, cx);
            }
            let message = match (outcome.as_str(), pdf.as_str()) {
                ("added", "saved") => tf!("已加入文献库，并取到了全文：「{title}」。", "Added with its full text: “{title}”."),
                ("added", _) => tf!("已加入文献库：「{title}」。没有找到开放获取的全文。", "Added: “{title}”. No open-access full text was found."),
                (_, "saved") => tf!("文献库里已有「{title}」，这次取到了它的全文。", "“{title}” was in this library already; its full text was fetched."),
                _ => tf!("文献库里已有「{title}」。", "“{title}” is in this library already."),
            };
            this.say_with(format!("{message}{under}"), t("打开"), Cmd::OpenPaper(paper, if pdf == "none" { Tab::Info } else { Tab::Pdf }), cx);
            if let Some(error) = untagged { this.fail(error, cx) }
            this.ensure_pdf(cx);
            cx.notify();
        });
    }

    /// Look an entry up and take the work into the library, in the background; `adding` says so meanwhile, and after.
    /// `then` is told what came of it, with the library as the open one; it says what is to be said.
    pub(crate) fn fetch_reference(&mut self, entry: String, doi: String, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Result<Fetched, String>, &mut Context<Self>) + 'static) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.adding.insert(entry.clone(), Adding::Working);
        self.tell_cited_soon(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let (library, dir, tags) = (lib.info.id.clone(), lib.info.dir.clone(), lib.import_tags());
        let asked = entry.clone();
        let work = cx.background_executor().spawn(async move {
            let mut store = Store::open(&dir).map_err(|e| format!("{e:#}"))?;
            wisp_core::tools::add_reference(&mut store, &asked, &doi, &wisp_net::get_text, &wisp_net::download).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            // The library was left meanwhile: what was added is in it when it is opened again, unless it goes on off screen.
            this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lib) = this.lib.as_mut() else { return };
                lib.adding.remove(&entry);
                // A citation's card in the PDF says so too, once what came of it is known below.
                this.tell_cited_soon(cx);
                let Some(lib) = this.lib.as_mut() else { return };
                let row = match result {
                    Ok(row) => row,
                    Err(error) => return then(this, Err(error), cx),
                };
                let said = |key: &str| row[key].as_str().unwrap_or("").to_string();
                let mut came = Fetched { outcome: said("outcome"), pdf: said("pdf"), title: ui::one_line(&said("title")), reason: said("reason"), ..Default::default() };
                let Some(id) = row["paperId"].as_str().map(str::to_string).filter(|_| matches!(came.outcome.as_str(), "added" | "held")) else { return then(this, Ok(came), cx) };
                // The paper, new or held, is put under the tags lit in the sidebar, as every import is.
                let untagged = if tags.is_empty() { None } else { lib.store.tag_papers(std::slice::from_ref(&id), &tags, &[]).err() };
                let _ = lib.reload();
                if came.pdf == "saved" {
                    lib.texts_changed();
                    if lib.selected.as_ref() == Some(&id) { lib.close_pdf() }
                }
                lib.adding.insert(entry, Adding::Done(id.clone()));
                came.under = crate::importing::under_tags(&tags, usize::from(untagged.is_none()));
                (came.paper, came.untagged) = (id, untagged.map(|error| format!("{error:#}")));
                then(this, Ok(came), cx);
            }))
            .ok();
        })
        .detach();
    }

    /// The search box changed while the places are on show: they follow it after a pause; emptied, the list is back.
    pub(crate) fn find_typed(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.finding.open) else { return };
        if text.trim().is_empty() {
            lib.finding.asks.fetch_add(1, Ordering::Relaxed);
            lib.finding = Finding { asks: lib.finding.asks.clone(), ..Finding::default() };
            return cx.notify();
        }
        self.find_start(text.trim().to_string(), true, cx);
    }

    /// Look for `query` on the background executor, after `PAUSE` when `typed`; a newer search stops it.
    fn find_start(&mut self, query: String, typed: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let ask = lib.finding.asks.fetch_add(1, Ordering::Relaxed) + 1;
        if !lib.finding.open { lib.finding.scroll = UniformListScrollHandle::new() }
        (lib.finding.open, lib.finding.asked, lib.finding.running) = (true, query.clone(), true);
        let (library, dir, asks) = (lib.info.id.clone(), lib.info.dir.clone(), lib.finding.asks.clone());
        let executor = cx.background_executor().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            if typed {
                executor.timer(PAUSE).await;
                if asks.load(Ordering::Relaxed) != ask { return }
            }
            let current = asks.clone();
            let found = executor
                .spawn(async move {
                    let store = Store::open(&dir).map_err(|e| format!("{e:#}"))?;
                    find::in_library(&store, &query, None, find::Texts::All, PER_PAPER, &|| current.load(Ordering::Relaxed) != ask).map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |this, cx| {
                // The library closed meanwhile, or a newer search asked: this answer is not wanted.
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) else { return };
                if asks.load(Ordering::Relaxed) != ask { return }
                match found {
                    Ok(found) if !found.stopped => {
                        let finding = &mut lib.finding;
                        let moved = finding.shown != finding.asked;
                        (finding.rows, finding.shown, finding.running) = (Finding::rows_of(&found), finding.asked.clone(), false);
                        finding.found = Some(found);
                        if moved {
                            finding.cursor = None;
                            finding.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        lib.finding.running = false;
                        this.fail(error, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Open the place a hit names: the PDF at its page with the sentence or the mark lit, or the record and its notes.
    fn go_to_hit(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let id = hit.paper_id.clone();
        // The file is a PDF of the paper's; the main text is named by none, as a citation names it.
        let pdf = lib.paper_files(&id).into_iter().any(|f| f.id == hit.file && f.format == "pdf");
        let file = (lib.main_pdf(&id).map(|f| f.id.as_str()) != Some(hit.file.as_str())).then(|| hit.file.clone());
        match hit.place {
            Place::Text if pdf => self.run(Cmd::GotoFile(id, file, Some(hit.page), hit.passage.clone()), window, cx),
            Place::Mark if pdf => {
                self.show_file(&id, file, cx);
                self.select(Some(id), window, cx);
                if let Some(lib) = self.lib.as_mut() { lib.tab = Tab::Pdf }
                self.ensure_pdf(cx);
                let mark = hit.mark.clone();
                // A highlight or an underline is lit line by line; a mark placed on the page is gone to as it is drawn.
                let lines = mark.as_ref().filter(|m| matches!(m.kind, Kind::Highlight | Kind::Underline)).map(|m| m.boxes.clone()).unwrap_or_default();
                let top = mark.as_ref().and_then(|m| m.boxes.first()).map_or(0., |b| b[1]);
                if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.show_mark(hit.page, top, lines, cx)) }
            }
            Place::Notes => {
                // The words in the notes selected, with the keyboard there, and the notes kept open after it (#413).
                if let Some(lib) = self.lib.as_mut() { lib.keep_open(&id, crate::app::Fold::Notes) }
                self.run(Cmd::OpenPaper(id, Tab::Info), window, cx);
                if let Some(lib) = self.lib.as_ref() {
                    let notes = lib.notes.clone();
                    notes.update(cx, |input, cx| {
                        let words = hit.at.clone();
                        if input.text().get(words.clone()).is_some() { input.select_range(words, cx) }
                    });
                    notes.read(cx).focus(window);
                }
            }
            _ => self.run(Cmd::OpenPaper(id, Tab::Info), window, cx),
        }
    }

    /// The arrow keys and Enter while the places are on show.
    pub(crate) fn find_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let Some(finding) = self.lib.as_mut().map(|lib| &mut lib.finding) else { return };
        let count = finding.rows.len();
        if count == 0 { return }
        let at = match (nav, finding.cursor) {
            (Nav::Down, None) | (Nav::First, _) => 0,
            (Nav::Down, Some(at)) => (at + 1).min(count - 1),
            (Nav::Up, at) => at.unwrap_or(1).saturating_sub(1),
            (Nav::Last, _) => count - 1,
            (Nav::Open, Some(at)) => return self.run_find(Do::Go(at), window, cx),
            _ => return,
        };
        finding.cursor = Some(at);
        finding.scroll.scroll_to_item(at, ScrollStrategy::Center);
        cx.notify();
    }

    /// The offer at the end of the search box: look for its words in the full texts and the marks too.
    pub(crate) fn find_offer(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        if lib.finding.open || lib.search.read(cx).text().trim().is_empty() { return None }
        let words = width >= f32::from(text_px(520.));
        let tip = t("在全文、附件、标注和笔记里逐字查找这个词（Enter）");
        Some(
            div()
                .id("find-everywhere")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(text_px(24.))
                .px(px(7.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(text_px(12.))
                .text_color(Theme::text_tertiary())
                .hover(|s| s.bg(Theme::hover()).text_color(Theme::text_secondary()))
                .child(ui::icon("file-text", 13., Theme::text_tertiary()))
                .when(words, |d| d.child(t("查全文与标注")).child(div().text_color(Theme::text_placeholder()).child("↵")))
                .tooltip(ui::tip(tip))
                .on_click(self.on(Cmd::LibraryFind(Do::Open), cx))
                .into_any_element(),
        )
    }

    /// What the foot of the list says under the places: how many full texts were looked through.
    pub(crate) fn found_foot(&self) -> Option<String> {
        let found = self.lib.as_ref().filter(|lib| lib.finding.open)?.finding.found.as_ref()?;
        Some(tn!("查了 {n} 篇的全文", "Searched the full text of {n}", found.searched, "paper"))
    }

    /// The line over the places, where the column names are over the list: what was looked for and how much came of it.
    pub(crate) fn render_found_head(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let finding = &lib.finding;
        let said = match finding.found.as_ref().filter(|_| !finding.shown.is_empty()) {
            Some(found) if found.total > 0 => {
                let papers = found.counts.len();
                let (places, papers) = (tn!("{n} 处", "{n}", found.total, "place"), tn!("{n} 篇", "{n}", papers, "paper"));
                tf!("「{}」：{}，{}", "“{}”: {} in {}", finding.shown, places, papers)
            }
            Some(_) => tf!("「{}」", "“{}”", finding.shown),
            None => tf!("正在查找「{}」…", "Looking for “{}”…", finding.asked),
        };
        // Papers with a PDF whose text was not read: what they say was not looked through.
        let unseen = finding.found.as_ref().map_or(0, |found| found.textless.len() + found.unread.len());
        let unseen_tip = finding.found.as_ref().map(|found| tf!("{} 篇的 PDF 没有读出文字（扫描件、加密或无文字层），{} 篇还没有读取全文：它们的正文这次没有查到，没找到不说明里面没有。可以在文献详情里「识别页面文字」，或按「全文」筛选出「PDF 无文字」。", "{} papers have a PDF that gave no text (scanned, locked or without a text layer) and {} have not been read yet: their text was not searched, so “not found” does not mean they lack the words. Use “Read page text” in a paper's details, or filter Full text by “PDF without text”.", found.textless.len(), found.unread.len()));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .h(text_px(32.))
            .px(px(16.))
            .border_t_1()
            .border_b_1()
            .border_color(Theme::line())
            .bg(Theme::bg_sunken())
            .text_size(text_px(12.))
            .text_color(Theme::text_secondary())
            .when(finding.running, |d| d.child(ui::spinner("find-running", 13., Theme::text_tertiary())))
            .child(div().flex_1().min_w_0().truncate().child(ui::one_line(&said)))
            .when(unseen > 0, |d| {
                d.child(div().id("find-unseen").flex_none().text_color(Theme::text_tertiary()).child(tn!("{n} 篇读不出正文", "{n} unread", unseen, "PDF")).when_some(unseen_tip, |d, tip| d.tooltip(ui::tip(tip))))
            })
            .child(ui::ghost_button("find-close", Some("x"), Some(t("返回列表").into())).h(text_px(24.)).text_size(text_px(12.)).tooltip(ui::tip(t("回到文献列表（Esc）"))).on_click(self.on(Cmd::LibraryFind(Do::Close), cx)))
            .into_any_element()
    }

    /// The places, by paper, in the list's place.
    pub(crate) fn render_found(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let finding = &lib.finding;
        match finding.found.as_ref() {
            None => return div().flex().flex_1().into_any_element(),
            Some(found) if found.hits.is_empty() => {
                let hint = if found.textless.len() + found.unread.len() > 0 { tn!("题目、摘要、笔记、标注和已读出文字的全文里都没有这几个字。另有 {n} 篇 PDF 没有读出文字，没有查到。", "Not in any title, abstract, note, mark or full text that was read; the text of {n} could not be searched.", found.textless.len() + found.unread.len(), "PDF") } else { t("题目、摘要、笔记、标注和全文里都没有这几个字。").to_string() };
                return ui::empty_state("search", &tf!("没有找到「{}」", "“{}” was not found", finding.shown), &hint).child(ui::secondary_button("find-back", t("返回列表")).on_click(self.on(Cmd::LibraryFind(Do::Close), cx))).into_any_element();
            }
            Some(_) => {}
        }
        let count = finding.rows.len();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(uniform_list("found", count, cx.processor(move |this, range: Range<usize>, _window, cx| this.render_found_rows(range, width, cx))).track_scroll(finding.scroll.clone()).flex_1())
            .child(crate::scrollbar::scrollbar("found-bar", finding.scroll.clone()))
            .into_any_element()
    }

    fn render_found_rows(&mut self, range: Range<usize>, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let finding = &lib.finding;
        let Some(found) = finding.found.as_ref() else { return vec![] };
        let label_w = if crate::i18n::is_english() { 124. } else { 108. };
        range
            .filter_map(|i| {
                let row = div().id(("found-row", i)).w_full().h(text_px(30.)).flex().items_center().gap(px(10.)).px(px(16.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).when(finding.cursor == Some(i), |d| d.bg(Theme::accent_soft())).on_click(self.on(Cmd::LibraryFind(Do::Go(i)), cx));
                Some(match finding.rows.get(i)? {
                    Row::Paper(id, count, listed) => {
                        let title = lib.papers.iter().find(|p| &p.id == id).map_or(String::new(), |p| p.title.clone());
                        let title = if title.is_empty() { t("（无题目）").to_string() } else { ui::one_line(&title) };
                        let said = if count > listed { tf!("{} 处，列出 {}", "{} places, {} listed", count, listed) } else { tn!("{n} 处", "{n}", *count, "place") };
                        row.when(i > 0, |d| d.border_t_1().border_color(Theme::line()))
                            .child(div().flex_1().min_w_0().truncate().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(title))
                            .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(said))
                            .into_any_element()
                    }
                    Row::Hit(n) => {
                        let hit = found.hits.get(*n)?;
                        let (text, words) = hit.shown(if width < 560. { AHEAD / 2 } else { AHEAD });
                        let lit = HighlightStyle { background_color: Some(Theme::found()), color: Some(Theme::text()), ..Default::default() };
                        row.pl(px(28.))
                            .child(div().flex_none().w(text_px(label_w)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(self.place_label(hit)))
                            .child(div().flex_1().min_w_0().truncate().text_size(text_px(13.)).text_color(Theme::text_secondary()).child(StyledText::new(text).with_highlights([(words, lit)])))
                            .when(!hit.reference.is_empty(), |d| d.child(self.render_add(i, &hit.reference, lib.adding.get(&hit.reference), Cmd::LibraryFind(Do::Add(i)), cx)))
                            .into_any_element()
                    }
                })
            })
            .collect()
    }

    /// The end of a row whose place stands in a reference list: 「+」 takes the cited work in, and says which entry
    /// it read; a turning mark while it is looked up; a tick that opens the paper once the library has it.
    pub(crate) fn render_add(&self, row: usize, entry: &str, state: Option<&Adding>, add: Cmd, cx: &mut Context<Self>) -> AnyElement {
        // The mark turns under an id of the entry, not of the row: the rows are made anew with every answer.
        let turning = entry.bytes().fold(0usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte as usize));
        let shown: String = if entry.chars().count() > ENTRY_SHOWN { format!("{}…", entry.chars().take(ENTRY_SHOWN).collect::<String>()) } else { entry.to_string() };
        let button = match state {
            Some(Adding::Working) => return div().flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::spinner(("found-adding", turning), 13., Theme::text_tertiary())).into_any_element(),
            Some(Adding::Done(_)) => ui::icon_action(("found-added", row), "check", Theme::accent(), t("已在文献库中：点这里打开这篇文献")),
            None => ui::icon_action(("found-add", row), "plus", Theme::text_tertiary(), tf!("把这条参考文献加入文献库，并查找它的全文：{}", "Add this reference to the library and look for its full text: {}", shown)),
        };
        // The row under it goes to the place: the button takes the click for itself.
        button.occlude().on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.run(add.clone(), window, cx);
        })).into_any_element()
    }

    /// Where in the paper a place is, in a few words: 第 5 页, S1 第 2 页, 高亮 · 第 3 页, 笔记.
    fn place_label(&self, hit: &Hit) -> String {
        let attachment = self.lib.as_ref().and_then(|lib| lib.attachments(&hit.paper_id).iter().position(|f| f.id == hit.file)).map(|n| n + 1);
        let page = match attachment {
            Some(n) => tf!("S{} 第 {} 页", "S{} p. {}", n, hit.page),
            None => tf!("第 {} 页", "p. {}", hit.page),
        };
        match hit.place {
            Place::Title => t("题目").to_string(),
            Place::Abstract => t("摘要").to_string(),
            Place::Notes => t("笔记").to_string(),
            Place::Text => page,
            Place::Mark => {
                let Some(mark) = hit.mark.as_ref() else { return page };
                let kind = match mark.kind {
                    Kind::Highlight => t("高亮"),
                    Kind::Underline => t("下划线"),
                    Kind::Box => t("方框"),
                    Kind::Note => t("便签"),
                    Kind::Text => t("文本框"),
                    Kind::Cut => t("标记"),
                };
                // What was written on a highlight or an underline, apart from the text it marks.
                if mark.written && matches!(mark.kind, Kind::Highlight | Kind::Underline) { tf!("{}的批注 · {}", "{} note · {}", kind, page) } else { tf!("{} · {}", "{} · {}", kind, page) }
            }
        }
    }
}
