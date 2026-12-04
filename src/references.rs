//! 参考文献: the tab of a paper that lists what it cites (`wisp_core::reflist`), between 图库 and 提问. The list is cut
//! out of the paper's own full text when the tab is opened, on the background executor, and nothing is sent anywhere
//! for it. Each entry stands as the paper writes it, under its number; a click goes to it in the PDF. At its end a
//! tick opens the paper when the library has it, and a 「+」 takes it in when not, as 全库查找 does with a place in a
//! reference list (`library_find.rs`, `Library::adding`).
//!
//! A paper whose file gives no list has the one its publisher handed to Crossref, when the person asks for it: that
//! sends the paper's DOI.

use crate::app::{Cmd, Tab, Workspace};
use crate::i18n::t;
use crate::library_find::Adding;
use crate::pdf::{Held, PdfView};
use crate::rows::Rows;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::reflist::{self, Entry};
use wisp_core::store::Store;

/// The widest an entry's text is set: a panel dragged wide, or reading mode, does not make longer lines of it.
const TEXT_W: f32 = 760.;
/// The column of the numbers, and of the button at an entry's end.
const NUMBER_W: f32 = 30.;
const END_W: f32 = 24.;
const GAP: f32 = 10.;
/// How many numbers that were not read are named; the rest are only counted.
const NAMED: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The n-th entry, where it stands in the PDF.
    Go(usize),
    /// The n-th entry: the paper it is, when the library has it, else taken in.
    Add(usize),
    /// The list as Crossref has it, by the paper's DOI.
    Ask,
}

/// The references of the paper on show.
#[derive(Default)]
pub struct References {
    /// The paper they are of; empty before the tab was ever opened.
    of: String,
    entries: Vec<Entry>,
    /// The paper of the library each entry is.
    held: Vec<Option<String>>,
    /// The entries came from Crossref, not from the paper's own text.
    crossref: bool,
    /// Why there is none to show.
    none: String,
    /// The text is being read, or Crossref asked.
    working: bool,
    /// The library was read again, or a text: what is shown is looked at again before it is drawn.
    pub stale: bool,
    scroll: ScrollHandle,
    rows: Rows,
}

impl Workspace {
    /// Before a library is drawn: with 参考文献 on show, the list of the paper on show is read when it is another's or
    /// something changed since. Nothing is read here.
    pub(crate) fn tend_references(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.tab == Tab::References) else { return };
        let Some(paper) = lib.selected.clone() else { return };
        let references = &mut lib.references;
        if references.of != paper { *references = References { of: paper.clone(), stale: true, ..Default::default() } }
        if !references.stale || references.working { return }
        (references.stale, references.working) = (false, true);
        // What Crossref gave stands; only which of it the library has may be another now.
        let given = references.crossref.then(|| references.entries.clone());
        let (library, dir, papers) = (lib.info.id.clone(), lib.info.dir.clone(), lib.papers.clone());
        let work = cx.background_executor().spawn({
            let paper = paper.clone();
            async move {
                let entries = match given {
                    Some(entries) => entries,
                    None => {
                        let mut store = Store::open(&dir).map_err(|e| format!("{e:#}"))?;
                        wisp_core::tools::printed_references(&mut store, &paper).map_err(|e| format!("{e:#}"))??
                    }
                };
                let held = reflist::holding(&entries, &papers);
                Ok((entries, held))
            }
        });
        self.cited_came(library, paper, false, work, cx);
    }

    /// The entries `work` comes to, shown unless another paper is by then. `crossref` says they were asked for there.
    fn cited_came(&mut self, library: String, paper: String, crossref: bool, work: Task<Result<(Vec<Entry>, Vec<Option<String>>), String>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let came = work.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library && lib.references.of == paper) else { return };
                let references = &mut lib.references;
                references.working = false;
                match came {
                    Ok((entries, held)) => {
                        references.none.clear();
                        references.crossref |= crossref;
                        (references.entries, references.held) = (entries, held);
                    }
                    Err(error) if crossref => this.fail(error, cx),
                    Err(none) => (references.entries, references.held, references.none) = (vec![], vec![], none),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn run_references(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let references = &mut lib.references;
        match what {
            Do::Go(at) => {
                let Some(entry) = references.entries.get(at).filter(|entry| entry.page > 0) else { return };
                let go = Cmd::GotoFile(references.of.clone(), None, Some(entry.page), entry.text.clone());
                self.run(go, window, cx);
            }
            Do::Add(at) => {
                if let Some(id) = references.held.get(at).cloned().flatten() { return self.run(Cmd::OpenPaper(id, Tab::Info), window, cx) }
                let Some(entry) = references.entries.get(at) else { return };
                // A DOI read off the page may have been printed in pieces: only Crossref's own is taken at its word.
                let doi = if references.crossref { entry.doi.clone() } else { String::new() };
                let text = entry.text.clone();
                self.add_reference(text, doi, window, cx);
            }
            Do::Ask => {
                let paper = references.of.clone();
                let Some(doi) = lib.papers.iter().find(|p| p.id == paper).map(|p| p.doi.clone()).filter(|doi| !doi.is_empty()) else { return };
                if lib.references.working { return }
                lib.references.working = true;
                let (library, papers) = (lib.info.id.clone(), lib.papers.clone());
                let work = cx.background_executor().spawn(async move {
                    let entries = reflist::deposited(&doi, &wisp_net::get_text)?;
                    if entries.is_empty() { return Err(t("Crossref 没有登记这篇文献的参考文献。").to_string()) }
                    let held = reflist::holding(&entries, &papers);
                    Ok((entries, held))
                });
                self.cited_came(library, paper, true, work, cx);
            }
        }
        cx.notify();
    }

    /// Every viewer with a citation's card open is told what the library has of what the card lists (`pdf/cites.rs`).
    pub(crate) fn tell_cited(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let views: Vec<Entity<PdfView>> = lib.pdf.iter().chain(lib.beside.as_ref().map(|beside| &beside.view)).chain(lib.pins.iter().map(|pin| &pin.view)).chain(lib.windows.iter().map(|w| &w.view)).cloned().collect();
        for view in views {
            let Some(shown) = view.read(cx).cites_shown() else { continue };
            let entries: Vec<Entry> = shown.iter().flatten().cloned().collect();
            let mut held = reflist::holding(&entries, &lib.papers).into_iter();
            let held = shown.iter().map(|entry| entry.as_ref().map(|entry| match (held.next().flatten(), lib.adding.get(&entry.text)) {
                (Some(_), _) | (None, Some(Adding::Done(_))) => Held::Yes,
                (None, Some(Adding::Working)) => Held::Working,
                (None, None) => Held::No,
            })).collect();
            view.update(cx, |pdf, cx| pdf.hold_cited(held, cx));
        }
    }

    /// `tell_cited` once what is being done now is done.
    pub(crate) fn tell_cited_soon(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| { let _ = this.update(cx, |this, cx| this.tell_cited(cx)); });
    }

    /// The button at the end of an entry in a citation's card: the paper it is, else it is taken in.
    pub(crate) fn take_cited(&mut self, entry: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let cited = Entry { doi: wisp_core::lookup::find_doi(&entry).unwrap_or_default(), text: entry.clone(), ..Default::default() };
        let held = reflist::holding(&[cited], &lib.papers).pop().flatten();
        // A viewer says it without its window, which is in use while it does.
        let (window, this) = (self.main_window, cx.weak_entity());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| this.update(cx, |this, cx| match held {
                Some(id) => this.run(Cmd::OpenPaper(id, Tab::Info), window, cx),
                // A DOI read off the page may have been printed in pieces: the entry is looked up by its words.
                None => this.add_reference(entry, String::new(), window, cx),
            }));
        });
    }

    pub(crate) fn render_cited(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let references = &lib.references;
        if references.entries.is_empty() {
            if references.working || references.none.is_empty() {
                return div().flex().size_full().items_center().justify_center().child(ui::spinner("references-reading", 16., Theme::text_tertiary())).into_any_element();
            }
            let known = lib.selected_paper().is_some_and(|paper| !paper.doi.is_empty());
            let ask = if known { tf!("{}可以改用出版商登记在 Crossref 的那一份，查询时会发送这篇文献的 DOI。", "{} The list its publisher registered with Crossref can be used instead; looking it up sends this paper's DOI.", crate::i18n::phrase(&references.none)) } else { crate::i18n::phrase(&references.none).to_string() };
            return ui::empty_state("list", t("没有可列出的参考文献"), &ask)
                .when(known, |d| d.child(ui::secondary_button("references-ask", t("从 Crossref 获取")).on_click(self.on(Cmd::References(Do::Ask), cx))))
                .size_full()
                .into_any_element();
        }
        // The numbers have a column of their own only where the list has any.
        let numbered = references.entries.iter().any(|entry| entry.number.is_some());
        let aside = 32. + END_W + GAP + if numbered { NUMBER_W + GAP } else { 0. };
        let text_w = (width - aside).clamp(120., TEXT_W);
        // In a place wider than that, the list stands in its middle.
        let edge = 16. + ((width - aside - text_w) / 2.).max(0.);
        let look = crate::rows::look();
        references.rows.frame();
        let rows: Vec<AnyElement> = references.entries.iter().enumerate().map(|(at, entry)| {
            let held = references.held.get(at).cloned().flatten();
            let state = held.map(Adding::Done);
            let state = state.as_ref().or_else(|| lib.adding.get(&entry.text));
            let shown = match state { None => 0, Some(Adding::Working) => 1, Some(Adding::Done(_)) => 2 };
            let print = crate::memo::key((look, text_w.to_bits(), edge.to_bits(), &entry.text, shown));
            references.rows.row(&references.scroll, at as u64, print, shown == 1, None, || {
                let key = format!("reference-{at}");
                let text = if entry.page > 0 { self.selectable_marked_or_click(key, entry.text.clone(), vec![], Cmd::References(Do::Go(at)), cx) } else { self.selectable(key, entry.text.clone(), cx) };
                div()
                    .id(("reference", at))
                    .flex()
                    .items_start()
                    .gap(px(GAP))
                    .px(px(edge))
                    .py(px(6.))
                    .hover(|s| s.bg(Theme::hover()))
                    .when(numbered, |d| d.child(div().flex().flex_none().w(px(NUMBER_W)).justify_end().text_size(text_px(12.)).line_height(theme::body_line(20.)).text_color(Theme::text_tertiary()).children(entry.number.map(|number| number.to_string()))))
                    .child(text.flex_none().w(px(text_w)).text_size(text_px(13.)).line_height(theme::body_line(20.)).text_color(Theme::text_secondary()))
                    .child(self.render_add(at, &entry.text, state, Cmd::References(Do::Add(at)), cx))
                    .into_any_element()
            })
        }).collect();
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_cited_head(edge))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(div().id("references").flex().flex_col().size_full().overflow_y_scroll().track_scroll(&references.scroll).py(px(6.)).children(rows))
                    .child(crate::scrollbar::scrollbar("references-bar", references.scroll.clone())),
            )
            .into_any_element()
    }

    /// The line over the entries: how many, how many of them the library has, and what is not among them.
    fn render_cited_head(&self, edge: f32) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let references = &lib.references;
        let here = references.held.iter().flatten().count();
        let missing = reflist::missing(&references.entries);
        let mut said = vec![tn!("{n} 条", "{n}", references.entries.len(), "reference")];
        if here > 0 { said.push(tf!("文献库里有 {here} 条", "{here} in this library")) }
        if references.crossref { said.push(t("来自 Crossref").to_string()) }
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(text_px(32.))
            .px(px(edge))
            .border_b_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .text_color(Theme::text_tertiary())
            .child(div().min_w_0().truncate().child(said.join(" · ")))
            .when(!missing.is_empty(), |d| {
                let mut named = missing.iter().take(NAMED).map(u32::to_string).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
                if missing.len() > NAMED { named.push('…') }
                d.child(div().id("references-missing").flex_none().text_color(Theme::warning()).child(tn!("{n} 条没有认出", "{n} not read", missing.len(), "entry")).tooltip(ui::tip(tf!("从版面上没能切分出来的编号：{named}。请到 PDF 里看。", "Numbers that could not be read off the page: {named}. Look them up in the PDF."))))
            })
            .into_any_element()
    }
}
