//! 核对撤稿: the window's side of `wisp_core::retraction`. Papers are asked about from their right-click menu, the whole
//! library from the menu of the list's filter 撤稿; a library that updates on its own is also looked after by
//! `watch_searches`. What is known is said beside the paper's title in the list, in 筛选 and in 参考文献, with its date
//! and its notice on the paper's 信息, and once more before a manuscript that cites such a paper is written out.

use crate::app::{Cmd, Library, Modal, Page, Workspace};
use crate::i18n::{label, t};
use crate::manuscripts::ManuscriptExport;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use wisp_core::filter::Filters;
use wisp_core::manuscript::Manuscript;
use wisp_core::model::Paper;
use wisp_core::retraction::{self, Notice, STANDINGS};
use wisp_core::tools;

/// How many papers are named where they are said one by one; the rest are counted.
const NAMED: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// These papers; the whole library when there are none.
    Check(Vec<String>),
    /// The list with only what is retracted or under an expression of concern.
    Show,
    /// 仍要导出: the manuscript as it is, whatever it cites.
    Export(ManuscriptExport),
}

/// What a library knows of its papers, read in `Library::reload`.
#[derive(Default)]
pub struct Known {
    /// Every notice kept, by paper.
    pub notices: HashMap<String, Vec<Notice>>,
    /// The papers a list says something of (`retraction::grave`), the inbox's among them, with how they stand.
    pub grave: HashMap<String, String>,
}

impl Known {
    pub fn of<'a>(notices: HashMap<String, Vec<Notice>>, papers: impl Iterator<Item = &'a Paper>) -> Self {
        Known { notices, grave: papers.filter(|p| retraction::grave(&p.notice)).map(|p| (p.id.clone(), p.notice.clone())).collect() }
    }
}

/// How a paper stands, in the colour it is said in, for the line under its title; nothing for a paper in order.
pub fn mark(standing: &str) -> Option<Div> {
    retraction::grave(standing).then(|| div().flex_none().text_color(theme::status_colors(standing).0).child(t(label(&STANDINGS, standing)).to_string()))
}

/// What a check came to, in words.
fn came_to(checked: usize, retracted: usize, concern: usize, unasked: usize) -> String {
    let mut said = tn!("核对了 {n} 篇：", "{n} checked: ", checked, "paper");
    said.push_str(&match (retracted, concern) {
        (0, 0) => t("没有查到撤稿或关注声明。").to_string(),
        (retracted, 0) => tf!("{retracted} 篇已撤稿。", "{retracted} retracted."),
        (0, concern) => tf!("{concern} 篇有关注声明。", "{concern} under an expression of concern."),
        (retracted, concern) => tf!("{retracted} 篇已撤稿，{concern} 篇有关注声明。", "{retracted} retracted, {concern} under an expression of concern."),
    });
    if unasked > 0 { said.push_str(&tf!("另有 {unasked} 篇没有 DOI，或 Crossref 里没有，核对不了。", " {unasked} more could not be checked: no DOI, or none that Crossref knows.")) }
    said
}

/// How many of a tool's `papers` stand as `standing`.
fn count(papers: &Value, standing: &str) -> usize {
    papers.as_array().into_iter().flatten().filter(|paper| paper["notice"] == standing).count()
}

impl Workspace {
    pub(crate) fn run_retractions(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Check(ids) => self.check_retractions(ids, cx),
            Do::Show => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.filters = Filters { notice: "yes".into(), sort: lib.filters.sort.clone(), ..Default::default() };
                    lib.search.update(cx, |input, cx| input.set_text("", cx));
                    lib.refilter();
                }
                self.turn_page(Page::Papers, None, window, cx);
            }
            Do::Export(kind) => {
                self.modal = None;
                if let Some(manuscript) = self.lib.as_ref().and_then(|lib| lib.writing.current()).cloned() { self.export_this(manuscript, kind, cx) }
            }
        }
        cx.notify();
    }

    /// Ask Crossref in the background. It goes on when the library is left: what it finds is kept by a store of its own.
    fn check_retractions(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        if !self.retracting.insert(library.clone()) { return self.say(t("正在核对，稍等。"), cx) }
        self.say(t("正在到 Crossref 核对…"), cx);
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let asked = library.clone();
            let outcome = cx.background_executor().spawn(async move {
                let args = if ids.is_empty() { json!({"library": asked}) } else { json!({"library": asked, "paperIds": ids}) };
                tools::call(&root, "check_retractions", &args, &wisp_net::get_text, &wisp_net::download)
            }).await;
            this.update(cx, |this, cx| {
                this.retracting.remove(&library);
                if this.lib.as_ref().is_some_and(|lib| lib.info.id == library) { this.change(cx, |_| Ok(())); }
                match outcome {
                    Ok(found) => this.say_retractions(&library, &found, cx),
                    Err(error) => this.fail(error, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn say_retractions(&mut self, library: &str, found: &Value, cx: &mut Context<Self>) {
        let number = |key: &str| found[key].as_u64().unwrap_or_default() as usize;
        let mut said = came_to(number("checked"), count(&found["papers"], "retracted"), count(&found["papers"], "concern"), number("unknown") + number("noDoi"));
        if let Some(error) = found["stopped"].as_str() { said.push_str(&tf!("没有核对完：{}", " Not all were checked: {}", crate::i18n::reasons(error))) }
        self.say_found(library, said, cx);
    }

    /// What a library that updates on its own found by itself (`sync_searches`): said, and shown if it is the one open.
    pub(crate) fn note_retractions(&mut self, found: &Value, cx: &mut Context<Self>) {
        for entry in found.as_array().into_iter().flatten() {
            let library = entry["libraryId"].as_str().unwrap_or_default().to_string();
            if self.lib.as_ref().is_some_and(|lib| lib.info.id == library) { self.change(cx, |_| Ok(())); }
            let (name, papers) = (entry["library"].as_str().unwrap_or_default(), entry["papers"].as_array().map_or(0, Vec::len));
            let title = entry["papers"][0]["title"].as_str().map(ui::one_line).unwrap_or_default();
            let said = if papers == 1 { tf!("「{name}」里的《{title}》被撤稿或有了关注声明。", "“{title}” in “{name}” was retracted or put under an expression of concern.") } else { tf!("「{name}」里有 {papers} 篇文献被撤稿或有了关注声明。", "{papers} papers in “{name}” were retracted or put under an expression of concern.") };
            self.say_found(&library, said, cx);
        }
    }

    /// With the way to the papers, when the list of the open library holds any.
    fn say_found(&mut self, library: &str, said: String, cx: &mut Context<Self>) {
        let listed = self.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.papers.iter().any(|p| retraction::grave(&p.notice)));
        if listed { self.say_with(said, t("查看"), Cmd::Retractions(Do::Show), cx) } else { self.say(said, cx) }
    }

    /// What is known of a paper, under its identifiers: each notice with its day and where it stands.
    pub(crate) fn render_notices(&self, lib: &Library, p: &Paper, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let notices = lib.retractions.notices.get(&p.id).map(Vec::as_slice).unwrap_or_default();
        let row = |standing: &str, name: &str| div().flex().flex_wrap().items_center().gap(px(6.)).text_size(text_px(12.)).child(ui::status_chip(standing, name));
        let mut rows: Vec<AnyElement> = notices
            .iter()
            .enumerate()
            .map(|(n, notice)| {
                row(notice.standing(), t(notice.label()))
                    .when(!notice.date.is_empty(), |d| d.child(div().text_color(Theme::text_tertiary()).child(notice.date.clone())))
                    .when(!notice.doi.is_empty(), |d| d.child(self.selectable_link(SharedString::from(format!("notice-{n}")), notice.doi.clone(), format!("https://doi.org/{}", notice.doi), cx).min_w_0()))
                    .into_any_element()
            })
            .collect();
        // Only the title says so.
        if rows.is_empty() && retraction::grave(&p.notice) { rows.push(row(&p.notice, t(label(&STANDINGS, &p.notice))).child(div().text_color(Theme::text_tertiary()).child(t("题目里标明的"))).into_any_element()) }
        rows
    }

    /// What is to be asked before a manuscript is written out that cites papers retracted or under an expression of
    /// concern: the question and the papers. Nothing when it cites none.
    pub(crate) fn cites_retracted(&self, manuscript: &Manuscript) -> Option<(String, String)> {
        let lib = self.lib.as_ref()?;
        if lib.retractions.grave.is_empty() { return None }
        let index = crate::cite::index(lib);
        let cited: BTreeSet<&str> = manuscript.sections.iter().flat_map(|section| wisp_core::cite::find(&section.body, &index)).filter_map(|one| one.found.paper().and_then(|id| lib.retractions.grave.get_key_value(id)).map(|(id, _)| id.as_str())).collect();
        if cited.is_empty() { return None }
        let mut named: Vec<String> = cited.iter().take(NAMED).filter_map(|id| Some(tf!("《{}》（{}）", "“{}” ({})", ui::one_line(&index.paper(id)?.title), t(label(&STANDINGS, lib.retractions.grave.get(*id)?))))).collect();
        if cited.len() > NAMED { named.push(tf!("另外 {} 篇", "{} more", cited.len() - NAMED)) }
        Some((tn!("稿件引用了 {n} 篇有撤稿或关注声明的文献，仍要导出？", "Export with {n} retracted or under an expression of concern?", cited.len(), "cited paper"), named.join(if crate::i18n::is_english() { "; " } else { "；" })))
    }

    /// A manuscript on its way into a file: asked about first when it cites such papers.
    pub(crate) fn export_asking(&mut self, manuscript: Manuscript, kind: ManuscriptExport, cx: &mut Context<Self>) {
        match self.cites_retracted(&manuscript).filter(|_| kind != ManuscriptExport::Copy) {
            Some((title, message)) => {
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title, message, action: t("仍要导出").into(), cmd: Cmd::Retractions(Do::Export(kind)) });
            }
            None => self.export_this(manuscript, kind, cx),
        }
    }
}
