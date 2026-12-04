//! The detail panel of the selected paper: 信息 (record, statuses, custom
//! fields, notes, files), PDF (preview) and 提问 (questions about this paper).

use crate::i18n::{label, t};
use crate::app::{Cmd, Edge, Fold, MenuKind, Tab, Talk, Translated, Workspace};
use crate::carry::Held;
use crate::folds::{self, FOLDED_LINES};
use crate::read_aloud::Kind;
use crate::pdf::{Split, Tool, Zoom, ZoomTo};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::model::*;
use wisp_core::store::translation_key;
use wisp_core::{ai, time};
use wisp_core::floating as geo;
use wisp_core::panes::{self, Column, Pane, Placement};

/// The narrowest detail panel that shows a PDF and the paper's conversation side by side.
pub const SPLIT_MIN: f32 = 760.;

/// A pane's bar over its pages: one line of this height whatever the pane's width, as tall as the header of the
/// paper's conversation beside it, so that the lines under them run on as one (docs/dev/design.md: the frame
/// stays and the content gives way).
pub const BAR_H: f32 = 40.;
/// The levels the bar of the paper on show gives way by to stay one line, each with all before it: every button
/// by its icon (the names in their tooltips), all of them at this one step, so that the bar never reads half in
/// words and half in icons (译文, 导图 and the way back to the fit among them); the zoom as its percentage alone;
/// the tools under ⋯ (`Workspace::more_items`); the translation's count in a tooltip; the zoom's steps under ⋯
/// too; 留在旁边 and the translation's next step under ⋯.
pub const BAR_ICONS: usize = 1;
pub const BAR_SHORT_ZOOM: usize = 2;
pub const BAR_NO_TOOLS: usize = 3;
pub const BAR_BRIEF_FACING: usize = 4;
pub const BAR_NO_ZOOM: usize = 5;
pub const BAR_NO_KEEP: usize = 6;
const BAR_LEVELS: usize = 7;
/// What a bar keeps for its title at the least: the rest of a long title is cut with an ellipsis.
const BAR_TITLE_MIN: f32 = 72.;

/// What the bar of the paper on show draws (`Workspace::pdf_bar`).
struct PdfBar {
    width: f32,
    file_id: String,
    paper_id: String,
    file_title: String,
    /// The paper has other PDFs: the title is a menu of them.
    others: bool,
    page: usize,
    count: usize,
    /// 页面总览 is on show over the pages.
    overview: bool,
    /// The find bar is open over the pages.
    finding: bool,
    /// The page read is turned (旋转).
    turned: bool,
    percent: f32,
    zoom: Zoom,
    /// The fit the reader reads at, which a zoom by hand goes back to.
    fit: Zoom,
    cutting: bool,
    split: Split,
    pen: Tool,
    facing: bool,
    /// The paper's mind map stands in a column of the viewer.
    map: bool,
    /// 图片 is on show: a view shows the file's figures.
    figures: bool,
    /// The tools float at the page's edge (`Settings::pdf_tools_floating`).
    floating: bool,
    /// 分屏 自由 (`Settings::pdf_split_free`): the halves are dragged wider or narrower, each zoomed on its own.
    free: bool,
    can_pin: bool,
    keep: bool,
    /// Beside the conversation: the bar ends in the way to put the PDF away.
    beside: bool,
    aloud: Option<(Kind, crate::read_aloud::Status)>,
    /// One of several panes: the bar names its paper, as theirs do, and ends in the way to close this pane.
    paned: bool,
    /// The papers the window has no room for, when this is the last pane drawn (`Workspace::panes_behind`).
    hidden: Vec<String>,
    /// The tab 图库: no pages on show, so nothing of the bar but which file it is and what is of the pane.
    figures_tab: bool,
}

/// The width a row of a bar takes: its parts', the gaps between them and the bar's own padding.
fn bar_need(parts: &[(AnyElement, f32)]) -> f32 {
    parts.iter().map(|part| part.1).sum::<f32>() + ui::BAR_GAP * parts.len().saturating_sub(1) as f32 + 24.
}

impl Workspace {
    pub fn render_detail(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Where the conversation and the papers stand is noted as they are drawn (carry.rs).
        self.begin_row();
        let lib = self.lib.as_ref().unwrap();
        let Some(p) = lib.selected_paper() else { return div().into_any_element() };
        let tab = lib.tab;
        let reading = lib.reading;
        // Asked about with the PDF beside: the panel is what the narrow list leaves of the window (`Workspace::asking`).
        let asking = self.asking(window);
        // The edge at the panel's left is there to drag while something stands at its left.
        let edged = !reading && (!asking || self.ask_list_width(window) > 0.);
        // The narrow list put away: its two top buttons stand at the head of the paper's line, where they were.
        let folded = asking && self.ask_list_folded(window);
        // Beside the narrow list the one-line header is the title strip itself, level with the list's way back.
        // So it is in reading mode: where it comes over the pages alone (immersed.rs), it stands on the other tabs too.
        let immersed = self.immersed();
        let in_strip = (asking && (edged || folded) || reading && !window.is_fullscreen()) && ui::custom_titlebar();
        let has_pdf = lib.pdf_file(&p.id).is_some();
        let title = if lib.show_translation && let Some(Translated::Done(text)) = lib.translations.get(&translation_key(&p.title, ai::translation_prompt(&self.settings.translation_prompt))) { text } else { &p.title };
        // Asking about a paper: the conversation, and the paper's PDF to its right where the panel has room for both
        // (to its left once the reader swapped them, `Settings::pdf_first`).
        // A paper without one keeps the layout it is asked about in, with the ways to get its PDF in the PDF's place.
        let split = lib.split && tab == Tab::Ask && (has_pdf || asking) && width >= SPLIT_MIN;
        let pdf_first = self.settings.pdf_first;
        // Two panes side by side can change places; a conversation floating over the PDF has no side.
        // The button stays where it is whichever side each pane is on: a second click undoes the first. An id of
        // each order: the tooltip under the pointer is made anew after the click, saying what the next click does.
        let swap = (split && !(has_pdf && self.settings.floating.on)).then(|| {
            ui::ghost_button(if pdf_first { "split-swap-back" } else { "split-swap" }, Some("arrow-left-right"), None).h(text_px(26.)).min_w(text_px(26.)).occlude()
                .tooltip(ui::tip(if pdf_first { t("把 PDF 移回右边；也可以按住一栏的顶栏拖过去") } else { t("把 PDF 移到左边；也可以按住一栏的顶栏拖过去") }))
                .on_click(self.on(Cmd::SwapPanes, cx))
        });
        let tab_button = |id: &'static str, label: &'static str, value: Tab, this: &Self, cx: &mut Context<Self>| {
            let active = tab == value;
            div()
                .id(id)
                .flex()
                .items_center()
                .h_full()
                .px(px(4.))
                .border_b_2()
                .cursor_pointer()
                .occlude()
                .border_color(if active { Theme::accent() } else { gpui::transparent_black() })
                .text_color(if active { Theme::text() } else { Theme::text_tertiary() })
                .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                .hover(|s| s.text_color(Theme::text()))
                .on_click(this.on(Cmd::SetTab(value), cx))
                .child(label)
                // 新手引导 points at the three of them as one place (tour.rs).
                .children(this.tour_spot(id))
        };
        // The paper's own two buttons, the last of its header in the panel and in reading mode alike, as a window's
        // are: the paper takes the window or gives it back, then the paper is closed. The way out of reading mode is
        // where the way in was, so the pointer need not move. An id of each: the tooltip is made anew after the click.
        // Before them, as one of the same row, 收进文献库 of a PDF in no library; beside its conversation, the conversation has it (chat.rs).
        // Over the pages alone it stands on the strip, with the header away and while that comes and goes: the header leaves its place free.
        let strip = if immersed { self.render_shelve_strip(window, cx) } else { None };
        let shelve = match &strip {
            Some(_) => Some(ui::ghost_button("shelve-space", Some("book-plus"), None).invisible()),
            None if reading => self.shelve_icon("shelve-header", cx),
            None => None,
        };
        let corner = {
            let key = crate::shortcuts::key_of("reading", &self.settings.shortcuts);
            let (id, icon, tip) = if reading {
                ("reading-leave", "shrink", tf!("退出阅读模式 {}", "Leave reading mode {}", crate::shortcuts::pretty("escape")))
            } else {
                ("reading-enter", "expand", tf!("阅读模式：窗口里只留论文，鼠标移到左、右、上边缘时出现导航、提问和工具 {}", "Reading mode: only the paper in the window; navigation, chat and tools come at the left, right and top edges {}", crate::shortcuts::pretty(&key)).trim_end().to_string())
            };
            div().flex().flex_none().items_center().gap(px(6.))
                .children(shelve)
                .child(ui::ghost_button(id, Some(icon), None).occlude().tooltip(ui::tip(tip)).on_click(self.on(Cmd::ToggleReading, cx)))
                .child(ui::ghost_button("detail-close", Some("x"), None).occlude().tooltip(ui::tip(t("关闭文献"))).on_click(self.on(Cmd::CloseDetail, cx)))
        };
        // Reading mode, and a paper that is asked about, keep one line over the paper: what is read, the three tabs, and the way back.
        let header = if reading || asking {
            (if in_strip { ui::title_strip() } else { div().flex().flex_none().items_center().h(text_px(36.)) })
                .gap(px(16.))
                .px(px(16.))
                .when(in_strip && reading, |d| d.pl(px(16. + ui::traffic_lights_width())))
                .when(in_strip && cfg!(target_os = "windows"), |d| d.pr(px(3. * ui::CONTROL_W + 8.)))
                .border_b_1()
                .border_color(Theme::line())
                .when(folded, |d| d.pl(px(10. + ui::traffic_lights_width())).child(self.corner_buttons(true, true, cx)))
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(title.clone()))
                .child(tab_button("tab-info", t("信息"), Tab::Info, self, cx))
                .child(tab_button("tab-pdf", if has_pdf { "PDF" } else { t("PDF（无）") }, Tab::Pdf, self, cx))
                .child(tab_button("tab-figures", t("图库"), Tab::Figures, self, cx))
                .child(tab_button("tab-references", t("参考文献"), Tab::References, self, cx))
                .child(tab_button("tab-ask", t("提问"), Tab::Ask, self, cx))
                .when(tab == Tab::Ask && has_pdf && !(lib.split && width >= SPLIT_MIN), |d| d.child(ui::ghost_button("beside-pdf", Some("file-text"), Some(t("对照 PDF").into())).h(text_px(26.)).text_size(text_px(12.)).occlude().on_click(self.on(Cmd::BesidePdf(true), cx))))
                .when_some(swap, |d, swap| d.child(swap))
                .child(if reading {
                    corner
                } else {
                    div().flex_none().child(ui::ghost_button("ask-leave", Some("x"), Some(tf!("退出提问 {}", "Leave chat {}", crate::shortcuts::pretty("escape")).into())).h(text_px(26.)).text_size(text_px(12.)).occlude().on_click(self.on(Cmd::LeaveAsk, cx)))
                })
        } else {
            // The title fills the band the column beside it uses for its header, and the tabs the band of the
            // table's column names under that: the lines under both run on across the window.
            let beside_table = lib.page == crate::app::Page::Papers && !lib.wide;
            // The table's column names have a line over them as well as under: beside them the title's line is that
            // upper one and the tabs, one pixel shorter, end on the lower one.
            let (band, tabs) = if beside_table { (Self::papers_head() + px(1.), text_px(32.) - px(1.)) } else { (ui::head_h(), text_px(32.)) };
            div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(band)
                    .px(px(16.))
                    .border_b_1()
                    .border_color(Theme::line())
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .gap(px(6.))
                            .child(self.selectable("detail-title", title.clone(), cx).flex_1().min_w_0().line_clamp(if beside_table { 3 } else { 2 }).text_size(text_px(ui::HEAD_TITLE)).line_height(text_px(22.)).font_weight(FontWeight::SEMIBOLD))
                            .child(corner),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(16.))
                    .h(tabs)
                    .px(px(16.))
                    .border_b_1()
                    .border_color(Theme::line())
                    .bg(Theme::bg_sunken())
                    .child(tab_button("tab-info", t("信息"), Tab::Info, self, cx))
                    .child(tab_button("tab-pdf", if has_pdf { "PDF" } else { t("PDF（无）") }, Tab::Pdf, self, cx))
                    .child(tab_button("tab-figures", t("图库"), Tab::Figures, self, cx))
                    .child(tab_button("tab-references", t("参考文献"), Tab::References, self, cx))
                    .child(tab_button("tab-ask", t("提问"), Tab::Ask, self, cx))
                    .child(div().flex_1())
                    // Asking with the PDF put away, or in a panel too narrow for both: one click brings it beside the conversation.
                    .when(tab == Tab::Ask && has_pdf && !(lib.split && width >= SPLIT_MIN), |d| d.child(ui::ghost_button("beside-pdf", Some("file-text"), Some(t("对照 PDF").into())).h(text_px(26.)).text_size(text_px(12.)).occlude().on_click(self.on(Cmd::BesidePdf(true), cx))))
                    .when_some(swap, |d, swap| d.child(swap)),
            ) };
        if immersed {
            return self.render_immersed(header.into_any_element(), strip, width, window, cx);
        }
        let body = match tab {
            Tab::Ask if split && has_pdf && self.settings.floating.on => self.render_floating(width, window, cx),
            Tab::Ask if split => {
                // The conversation keeps its width on either side; the PDF has the rest.
                let chat_width = self.chat_width(width, window);
                // Either is carried to the other's side by its head (carry.rs): where they stand, for that.
                if let Some(lib) = self.lib.as_mut() { (lib.row.chat, lib.row.area) = (Some((if pdf_first { width - chat_width } else { 0. }, chat_width)), if pdf_first { 0. } else { chat_width }) }
                let chat = self.render_chat(Talk::Paper, window, cx);
                let pdf = self.render_paper_area(width - chat_width, window, cx);
                let between = (!self.row_moves()).then(|| self.render_split_edge(if pdf_first { width - chat_width } else { chat_width }, cx));
                // Swapped, only the order changes: the PDF and the conversation are the same entities, drawn at the other side.
                let chat = div().relative().flex_none().w(px(chat_width)).h_full().border_color(Theme::line()).map(|d| if pdf_first { d.border_l_1() } else { d.border_r_1() }).child(chat);
                let chat = self.in_row(Held::Chat, if pdf_first { width - chat_width } else { 0. }, chat_width, chat);
                let pdf = div().flex_1().min_w_0().h_full().child(pdf);
                div().relative().flex().size_full().map(|d| if pdf_first { d.child(pdf).child(chat) } else { d.child(chat).child(pdf) }).children(between).into_any_element()
            }
            Tab::Info => self.render_info(width, window, cx),
            Tab::Pdf | Tab::Figures => self.render_paper_area(width, window, cx),
            Tab::References => self.render_cited(width, cx),
            Tab::Ask => self.render_chat(Talk::Paper, window, cx),
        };
        let body = self.over_row(body, window);
        // The panel's left edge: drag it to give the list or the paper more room, click it twice for the width it came with.
        let resizing = self.resizing == Some(Edge::Detail);
        let edge = div()
            .id("detail-edge")
            .group("detail-edge")
            .absolute()
            .top_0()
            .left(px(-4.))
            .w(px(9.))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    this.resizing = None;
                    // Beside a paper that is asked about, the edge is the narrow list's.
                    if asking { this.settings.ask_list_width = 0. } else { this.settings.detail_width = 0. }
                    if let Some(lib) = this.lib.as_mut() { lib.wide = false }
                    this.save_settings(cx);
                } else {
                    this.resizing = Some(Edge::Detail);
                }
                cx.notify();
            }))
            // A tap is over before the layer that follows the pointer is drawn: the edge hears the end of it itself.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().w(px(2.)).h_full().when(resizing, |d| d.bg(Theme::accent())).when(!resizing, |d| d.group_hover("detail-edge", |s| s.bg(Theme::accent().opacity(0.5)))));
        // Where the panel is the window (reading mode, or asked about without the list): no edge to drag, no line at its left.
        div().relative().flex().flex_col().flex_none().w(px(width)).h_full().bg(Theme::bg_body()).when(edged, |d| d.border_l_1().border_color(Theme::line())).when(!in_strip, |d| d.child(ui::title_strip())).child(header).child(body).when(edged, |d| d.child(edge)).into_any_element()
    }

    /// The edge between a paper's conversation and its PDF, `at` from the left: drag it to give either more room,
    /// click it twice for the widths they came with.
    pub(crate) fn render_split_edge(&self, at: f32, cx: &mut Context<Self>) -> AnyElement {
        let held = self.resizing == Some(Edge::Split);
        div()
            .id("split-edge")
            .group("split-edge")
            .absolute()
            .top_0()
            .left(px(at - 5.))
            .w(px(9.))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    this.resizing = None;
                    // With papers kept beside, the width dragged is this arrangement's (`Library::pane_chat`).
                    match this.lib.as_mut().filter(|lib| !lib.pins.is_empty()) {
                        Some(lib) => lib.pane_chat = 0.,
                        None => this.settings.chat_width = 0.,
                    }
                    this.save_settings(cx);
                } else {
                    this.resizing = Some(Edge::Split);
                }
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().w(px(2.)).h_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover("split-edge", |s| s.bg(Theme::accent().opacity(0.5)))))
            .into_any_element()
    }

    /// The abstract as 信息 shows it: the translation in place of its source while 显示译文 is on and it is ready;
    /// until then the source, readable beside the progress or a retry (`translation_status`).
    fn abstract_shown(&self, p: &Paper) -> String {
        let translated = self.lib.as_ref().filter(|lib| lib.show_translation).and_then(|lib| match lib.translations.get(&translation_key(&p.abstract_text, ai::translation_prompt(&self.settings.translation_prompt))) {
            Some(Translated::Done(text)) => Some(text.clone()),
            _ => None,
        });
        translated.unwrap_or_else(|| p.abstract_text.clone())
    }

    /// Under the abstract while 显示译文 is on: the title or abstract being translated, or why it was not.
    fn translation_status(&self, p: &Paper, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref().filter(|l| l.show_translation) else { return vec![] };
        let prompt = ai::translation_prompt(&self.settings.translation_prompt);
        let states: Vec<&Translated> = [&p.title, &p.abstract_text].into_iter().filter(|text| !text.trim().is_empty()).filter_map(|text| lib.translations.get(&translation_key(text, prompt))).collect();
        let mut lines = vec![];
        if states.iter().any(|state| matches!(state, Translated::Busy)) {
            lines.push(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::accent()).child(ui::spinner("translating", 13., Theme::accent())).child(t("正在翻译…")).into_any_element());
        }
        if let Some(error) = states.iter().find_map(|state| match state {
            Translated::Failed(error) => Some(error.clone()),
            _ => None,
        }) {
            lines.push(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(ui::error_line(&error))).child(ui::ghost_button("translate-retry", None, Some(t("重试").into())).on_click(self.on(Cmd::RetryTranslation, cx))).into_any_element());
        }
        lines
    }

    fn render_info(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let Some(p) = lib.selected_paper() else { return div().into_any_element() };
        let id = p.id.clone();
        let section = |title: &'static str| div().flex().flex_col().gap(px(6.)).child(ui::caption(title));
        // A status the reader changes with one click.
        let pick = |element_id: &'static str, value: &str, text: &str, kind: MenuKind, this: &Self, cx: &mut Context<Self>| {
            let (color, fill) = theme::status_colors(value);
            div()
                .id(element_id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(3.))
                .h(text_px(24.))
                .pl(px(9.))
                .pr(px(6.))
                .rounded(px(12.))
                .bg(fill)
                .text_color(color)
                .text_size(text_px(12.))
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .on_click(this.on_menu(kind, cx))
                .child(text.to_string())
                .child(ui::icon("chevron-down", 11., color))
        };
        let link = p.link();
        let mut source_line = vec![];
        // `Nature 585(7825), 357–362`: where in the journal, when the record says.
        if !p.journal.is_empty() { source_line.push(format!("{} {}", p.journal, p.placed()).trim().to_string()) }
        if let Some(year) = p.year { source_line.push(year.to_string()) }
        if p.publication_status != "unknown" { source_line.push(label(&PUBLICATION_STATUSES, &p.publication_status).to_string()) }
        // The journal's impact factor and zones, when the table the app carries knows it; its categories, editions and the name it was found under on hover.
        let journal = wisp_core::journals::find(&p.journal).filter(|j| !crate::library::journal_line(j).is_empty() || !j.warning.is_empty());
        let metrics = journal.map(|j| {
            let mut about = vec![];
            if wisp_core::journals::key(j.name()) != wisp_core::journals::key(&p.journal) { about.push(tf!("按「{}」查到", "Matched as \"{}\"", j.name())) }
            if !j.quartile_category.is_empty() { about.push(tf!("JCR {}：{}", "JCR {}: {}", j.quartile, j.quartile_category)) }
            // The categories and the lists' names are the table's own words: a label table, read in the interface's language.
            if !j.cas_category.is_empty() { about.push(tf!("{}：{}", "{}: {}", t("中科院大类"), t(&j.cas_category))) }
            if !j.xr_category.is_empty() { about.push(tf!("{}：{}", "{}: {}", t("新锐大类"), t(&j.xr_category))) }
            about.push(t(wisp_core::journals::EDITIONS).to_string());
            div()
                .id("detail-journal")
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .text_size(text_px(12.))
                .text_color(Theme::text_tertiary())
                .child(crate::library::journal_line(j))
                .when(!j.warning.is_empty(), |d| d.child(div().text_color(Theme::warning()).child(t(&j.warning).to_string())))
                .tooltip(ui::tip(about.join("\n")))
        });
        let identifiers: Vec<AnyElement> = [("DOI", &p.doi, format!("https://doi.org/{}", p.doi)), ("PMID", &p.pmid, format!("https://pubmed.ncbi.nlm.nih.gov/{}/", p.pmid))]
            .into_iter()
            .filter(|(_, value, _)| !value.is_empty())
            .map(|(name, value, url)| div().flex().gap(px(6.)).text_size(text_px(12.)).child(div().flex_none().w(px(40.)).text_color(Theme::text_tertiary()).child(name)).child(self.selectable_link(name, value.clone(), url, cx).min_w_0()).into_any_element())
            .collect();
        let notices = self.render_notices(lib, p, cx);
        let field_rows = self.render_field_rows(p, cx);
        let files = lib.paper_files(&id);
        // The file read in the viewer, and the numbers the attachments are cited by.
        let (shown, attachments) = (lib.pdf_file(&id).map(|f| f.id.clone()), lib.attachments(&id).iter().map(|f| f.id.clone()).collect::<Vec<_>>());
        let (main_rows, attachment_rows): (Vec<(bool, AnyElement)>, Vec<(bool, AnyElement)>) = files
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let reading = lib.extracting.contains(&file.id);
                let shrinking = lib.shrinking.contains(&file.id);
                // A heavy PDF is offered to be made smaller, until it has been or turned out not to get smaller.
                let heavy = file.format == "pdf" && file.size_bytes >= wisp_core::shrink::HEAVY && !lib.shrunk.contains(&file.id) && !lib.no_smaller.contains(&file.id);
                // By a model's eyes, when the file gave no text of its own.
                let by_eye = lib.writing.sorting.reading && lib.writing.sorting.working.contains(&file.id);
                let text = lib.store.fulltext_pages(&file.id).ok().flatten();
                let failure = match &text {
                    Some(Err(error)) if !reading && !by_eye => Some(error.clone()),
                    _ => None,
                };
                let note = match &text {
                    _ if shrinking => t("正在压缩…").to_string(),
                    _ if reading => t("正在提取文字…").to_string(),
                    _ if by_eye => t("正在识别页面文字…").to_string(),
                    Some(Ok(pages)) => {
                        // How much of the file gave text: a page without any is a figure, or a page that could not be read.
                        let with_text = pages.iter().filter(|page| !page.trim().is_empty()).count();
                        let count = if with_text == pages.len() { tf!("{} 页文字可用于提问", "{} pages available for chat", pages.len()) } else { tf!("{} 页中 {with_text} 页有文字，可用于提问", "{with_text} of {} pages contain text for chat", pages.len()) };
                        match lib.writing.structures.get(&file.id).filter(|info| !info.text_by.is_empty()) {
                            Some(info) if info.read_in_part() => tf!("{count}（由 {} 读出，全文 {} 页，还有 {} 页没读）", "{count} (read by {}; {} pages total, {} unread)", info.text_by, info.page_count, info.page_count - info.pages_read),
                            Some(info) => tf!("{count}（由 {} 读出）", "{count} (read by {})", info.text_by),
                            None => count,
                        }
                    }
                    Some(Err(error)) => tf!("没读出文字：{}", "No text extracted: {}", t(wisp_core::fulltext::failure_brief(error))),
                    None => String::new(),
                };
                // A fetched file says where it is from.
                let note = match lib.origins.get(&file.id) {
                    Some((_, source, version)) => tf!("{note} · 来自 {}", "{note} · From {}", [source.as_str(), t(wisp_core::openaccess::version_label(version))].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")),
                    None => note,
                };
                let small = |id: (&'static str, usize), text: &'static str| ui::secondary_button(id, text).h(text_px(24.)).px(px(8.)).text_size(text_px(12.));
                let row = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(Theme::line())
                    .when(shown.as_deref() == Some(file.id.as_str()) && files.iter().filter(|f| f.format == "pdf").count() > 1, |d| d.border_color(Theme::accent()))
                    .on_mouse_down(MouseButton::Right, self.on_context(MenuKind::File(file.id.clone()), cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(if reading || by_eye || shrinking { ui::spinner(SharedString::from(format!("file-busy-{}", file.id)), 16., Theme::accent()).into_any_element() } else { ui::icon("file-text", 18., Theme::accent()).into_any_element() })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(file.title.clone()))
                                    .child(div().truncate().text_size(text_px(12.)).text_color(if failure.is_some() { Theme::warning() } else { Theme::text_tertiary() }).child(format!("{} · {}{}", match attachments.iter().position(|a| a == &file.id) { Some(n) => format!("S{}", n + 1), None if file.kind == "fulltext" => t("正文").to_string(), None => t("附件").to_string() }, file_size(file.size_bytes), if note.is_empty() { String::new() } else { format!(" · {note}") })))
                                    // What the person noted about the file (#359); a click writes it again.
                                    .when(!file.note.is_empty(), |d| d.child(div().id(("file-note", i)).mt(px(2.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).cursor_pointer().hover(|s| s.text_color(Theme::text())).child(file.note.clone()).tooltip(ui::tip(t("编辑备注"))).on_click(self.on(Cmd::EditFileNote(file.id.clone()), cx)))),
                            )
                            // A PDF is read in the viewer here, an attachment as well as the main text.
                            .when(heavy && !shrinking, |d| d.child(small(("file-compress", i), t("压缩")).tooltip(ui::tip(t("把过大的图片缩小，文字、页面和标注不变。原文件移到 removed 文件夹。"))).on_click(self.on(Cmd::CompressFile(file.id.clone()), cx))))
                            .when(file.format == "pdf", |d| d.child(small(("file-read", i), crate::i18n::tc("阅读·打开文件", "阅读")).on_click(self.on(Cmd::ReadFile(file.id.clone()), cx))))
                            .child(ui::ghost_button(("file-open", i), Some("link"), None).tooltip(ui::tip(t("用系统应用打开"))).on_click(self.on(Cmd::OpenFile(file.id.clone()), cx)))
                            // The file's menu, as its right click opens it: 换成另一个文件…, 备注 and the rest (#359).
                            .child(ui::ghost_button(("file-more", i), Some("ellipsis"), None).tooltip(ui::tip(t("更多操作"))).on_click(self.on_menu(MenuKind::File(file.id.clone()), cx)))
                            .child(ui::ghost_button(("file-remove", i), Some("x"), None).tooltip(ui::tip(t("移除附件"))).on_click(self.on(Cmd::RemoveFile(file.id.clone()), cx))),
                    )
                    // A file without text: why, what it means for questions, and the two things to try.
                    .when_some(failure, |d, error| {
                        d.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tf!("{}在读出文字之前，提问只能用到这篇文献的记录和摘要。", "{} Until text is extracted, questions use only this paper's record and abstract.", crate::i18n::text_failure(&error))))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(small(("file-reread", i), t("重新读取")).on_click(self.on(Cmd::RereadFile(file.id.clone()), cx)))
                                    .when(file.format == "pdf" && wisp_core::fulltext::readable_by_eye(&error), |d| d.child(small(("file-by-eye", i), t("识别页面文字")).on_click(self.on(Cmd::ReadPages(file.id.clone()), cx)))),
                            )
                            .when(lib.writing.sorting.reading && !lib.writing.sorting.error.is_empty(), |d| d.child(ui::error_line(&lib.writing.sorting.error)))
                    })
                    // Pages whose text was read off them and came back empty: those pages again, while any is.
                    .when_some(match &text { Some(Ok(pages)) if !by_eye && !reading && file.format == "pdf" => Some(wisp_core::ocr::blank_pages(lib.writing.structures.get(&file.id), pages).len()).filter(|n| *n > 0), _ => None }, |d, blank| {
                        d.child(div().flex().child(ui::secondary_button(("file-read-blank", i), tn!("识别没有文字的 {n} 页", "Recognise the {n} without text", blank, "page")).h(text_px(24.)).px(px(8.)).text_size(text_px(12.)).tooltip(ui::tip(t("只把这些页再送去识别，读出的文字放回原处；只有图的页面多半还是读不出文字。"))).on_click(self.on(Cmd::ReadPages(file.id.clone()), cx))))
                    })
                    // Pages a model read in part: the rest are read from where it stopped.
                    .when(!by_eye && file.format == "pdf" && lib.writing.structures.get(&file.id).is_some_and(|info| info.read_in_part()), |d| d.child(div().flex().child(small(("file-read-rest", i), t("读完剩下的页面")).on_click(self.on(Cmd::ReadPages(file.id.clone()), cx)))))
                    .into_any_element();
                (file.kind == "fulltext", row)
            })
            .partition(|(main, _)| *main);
        let (main_rows, attachment_rows): (Vec<AnyElement>, Vec<AnyElement>) = (main_rows.into_iter().map(|(_, row)| row).collect(), attachment_rows.into_iter().map(|(_, row)| row).collect());
        let has_fields = !lib.fields.is_empty();
        let translating = lib.show_translation;
        // A long abstract and long notes are folded to their first lines (#413, `folds.rs`), measured at the width they
        // are drawn at: the column less its padding and its line at the left, the notes less their field's box too.
        let column = px((width - 33.).max(80.));
        let fold_long = self.settings.fold_long;
        let abstract_text = self.abstract_shown(p);
        let abstract_fold = if abstract_text.is_empty() { None } else { folds::folded_text(&abstract_text, column, text_px(13.), FOLDED_LINES, window) };
        let abstract_state = abstract_fold.as_ref().map(|_| (lib.fold_open(&id, Fold::Abstract, fold_long), crate::write::length_label(&abstract_text)));
        let notes_text = lib.notes.read(cx).text().to_string();
        let notes_fold = folds::folded_text(&notes_text, column - px(22.), text_px(13.), FOLDED_LINES, window);
        // Notes being written in stay open, whatever their length comes to.
        let notes_state = notes_fold.as_ref().map(|_| (lib.notes.focus_handle(cx).is_focused(window) || lib.fold_open(&id, Fold::Notes, fold_long), crate::write::length_label(&notes_text)));
        let mut abstract_body = div().flex().flex_col().gap(px(6.)).child(match abstract_fold.filter(|_| abstract_state.as_ref().is_some_and(|(open, _)| !open)) {
            _ if abstract_text.is_empty() => div().text_color(Theme::text_placeholder()).child(t("没有摘要")),
            // Folded, a click on its lines opens it; a drag over them still selects.
            Some(folded) => self.selectable_marked_or_click("detail-abstract-folded", folded, vec![], Cmd::ToggleFold(Fold::Abstract), cx).text_color(Theme::text_secondary()).line_height(theme::body_line(21.)),
            None => self.selectable("detail-abstract", abstract_text.clone(), cx).text_color(Theme::text_secondary()).line_height(theme::body_line(21.)),
        });
        abstract_body = abstract_body.children(self.translation_status(p, cx));
        // Folded notes are the field showing its first lines: a click there opens them with the caret where it was.
        let notes_body = match notes_fold.filter(|_| notes_state.as_ref().is_some_and(|(open, _)| !open)) {
            Some(folded) => {
                let shown = StyledText::new(folded.clone());
                let layout = shown.layout().clone();
                let kept = folded.len() - '…'.len_utf8();
                ui::field_shell(false, true)
                    .id("notes-folded")
                    .cursor_text()
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        // A text not laid out in this frame has no place to be found in (`select.rs`).
                        let at = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.index_for_position(event.position()).unwrap_or_else(|at| at))).unwrap_or(kept);
                        let at = (0..=at.min(kept)).rev().find(|at| folded.is_char_boundary(*at)).unwrap_or(0);
                        this.write_notes(at, window, cx);
                    }))
                    .child(shown)
                    .into_any_element()
            }
            None => ui::field(&lib.notes, window, cx).into_any_element(),
        };
        // The caption of a section that folds is the switch, its mark hanging in the margin before it (design rule 39):
        // the caption stands where the others do, and a section too short to fold has neither. Folded, how long it is.
        let fold_caption = |id: &'static str, title: &'static str, fold: Fold, state: &Option<(bool, String)>, this: &Self, cx: &mut Context<Self>| match state {
            None => div().flex_1().min_w_0().child(ui::caption(title)).into_any_element(),
            Some((open, length)) => div()
                .id(id)
                .group(id)
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .ml(px(-15.))
                .cursor_pointer()
                .child(div().flex().flex_none().w(px(15.)).justify_center().child(ui::icon(if *open { "chevron-down" } else { "chevron-right" }, 12., if *open { Theme::text_secondary() } else { Theme::text_tertiary() })))
                .child(ui::caption(title).group_hover(id, |s| s.text_color(Theme::text_secondary())))
                .when(!open, |d| d.child(div().ml(px(6.)).text_size(text_px(11.)).text_color(Theme::text_placeholder()).child(length.clone())))
                .on_click(this.on(Cmd::ToggleFold(fold), cx))
                .into_any_element(),
        };
        let abstract_head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(fold_caption("fold-abstract", t("摘要"), Fold::Abstract, &abstract_state, self, cx))
            .child(ui::ghost_button("translate", None, Some(if translating { t("显示原文").into() } else { t("显示译文").into() })).h(text_px(22.)).text_size(text_px(12.)).when(translating, |d| d.text_color(Theme::accent())).on_click(self.on(Cmd::ToggleTranslation, cx)));
        let notes_head = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(fold_caption("fold-notes", t("我的笔记"), Fold::Notes, &notes_state, self, cx))
            .when_some(lib.note_links.get(&id).cloned(), |d, url| d.child(
                ui::ghost_button("note-link", Some("link"), Some("Notion".into()))
                    .h(text_px(22.)).px(px(6.)).text_size(text_px(12.))
                    .tooltip(|_, cx| cx.new(|_| crate::write_assist::Tip(t("打开 Notion").into())).into())
                    .on_click(self.on(Cmd::OpenUrl(url), cx)),
            ))
            .child(ui::ghost_button("note-export", None, Some(t("保存 / 导出").into()))
                .h(text_px(22.)).text_size(text_px(12.))
                .on_click(self.on(Cmd::NoteOpen(None, true), cx)));
        div()
            .id("detail-info")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&lib.detail_scroll)
            .p(px(16.))
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(if p.authors.is_empty() { div().text_color(Theme::text_secondary()).child(t("作者待补")) } else { self.selectable("detail-authors", p.authors.clone(), cx).text_color(Theme::text_secondary()) })
                    .when(!source_line.is_empty(), |d| d.child(self.selectable("detail-source", source_line.join(" · "), cx).text_size(text_px(12.)).text_color(Theme::text_tertiary())))
                    .children(metrics)
                    .children(identifiers)
                    .children(notices),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(pick("pick-reading", &p.reading, label(&READINGS, &p.reading), MenuKind::Reading(id.clone()), self, cx))
                    .child(pick("pick-screening", &p.screening, label(&SCREENINGS, &p.screening), MenuKind::Screening(id.clone()), self, cx))
                    .child(ui::status_chip(&p.fulltext, label(&FULLTEXTS, &p.fulltext)))
                    .child(ui::ghost_button("detail-star", Some("star"), Some(if p.starred { t("已收藏").into() } else { t("收藏").into() })).when(p.starred, |d| d.text_color(Theme::star())).on_click(self.on(Cmd::ToggleStar(id.clone()), cx))),
            )
            // A paper of the inbox is not on the list: said under its decision, which is what takes it there.
            .when(lib.in_inbox(&id), |d| d.child(div().mt(px(-10.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("还在筛选里等你判断：判断之后才进入文献列表。"))))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(ui::secondary_button("detail-edit", t("编辑信息与词条")).on_click(self.on(Cmd::EditPaper(id.clone()), cx)))
                    // A record without a number of its own can be looked for by its title.
                    .when(p.doi.is_empty() && p.pmid.is_empty(), |d| d.child(ui::secondary_button("detail-complete", t("按题目补全")).on_click(self.on(Cmd::CompletePaper(id.clone()), cx))))
                    // One with its number and a gap in what it says can be completed from the record the number names.
                    .when((!p.doi.is_empty() || !p.pmid.is_empty()) && (p.journal.is_empty() || p.authors.is_empty() || p.year.is_none()), |d| d.child(ui::secondary_button("detail-complete-id", if p.doi.is_empty() { t("按 PMID 补全") } else { t("按 DOI 补全") }).on_click(self.on(Cmd::CompleteById(id.clone()), cx))))
                    .when(!link.is_empty(), |d| d.child(ui::secondary_button("detail-link", t("打开网页")).on_click(self.on(Cmd::OpenLink(id.clone()), cx))))
                    // Filing and removing are rarer: under ⋯, by the names and commands of the paper's right-click menu
                    // (`MenuKind::PaperMore`), so the row stays one line and the PDF and attachments stay in sight.
                    .child(ui::ghost_button("detail-more", Some("ellipsis"), None).h(text_px(32.)).min_w(text_px(32.)).tooltip(ui::tip(t("更多操作"))).on_click(self.on_menu(MenuKind::PaperMore(id.clone()), cx))),
            )
            // Each tag is a menu (only its papers, or off this one); the + after them opens 管理标签 for this paper, where
            // the library's tags are to be taken with a click (#412). With no tag yet the entrance says what it is.
            .child(section(t("标签")).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(p.tags.iter().enumerate().map(|(i, tag)| { let (text, fill) = crate::tag_list::ink(&lib.info.tag_look, tag); ui::chip(format!("#{tag}"), text, fill).id(("detail-tag", i)).cursor_pointer().hover(|s| s.opacity(0.8)).on_click(self.on_menu(MenuKind::PaperTag(id.clone(), tag.clone()), cx)) }))
                    .child(ui::ghost_button("detail-tag-add", Some("plus"), p.tags.is_empty().then(|| t("添加标签").into())).h(text_px(22.)).min_w(text_px(22.)).rounded(px(11.)).when(!p.tags.is_empty(), |d| d.tooltip(ui::tip(t("管理标签")))).on_click(self.on(Cmd::TagPapers(vec![id.clone()]), cx))),
            ))
            .child(section(t("自定义词条")).child(if has_fields {
                div().flex().flex_col().gap(px(8.)).children(field_rows)
            } else {
                div().text_color(Theme::text_placeholder()).child(t("这个文献库还没有自定义词条。在左下角「自定义词条」里添加，例如物种、研究方法、所属课题。"))
            }))
            .child(div().flex().flex_col().gap(px(6.)).child(abstract_head).child(abstract_body))
            .child(div().flex().flex_col().gap(px(6.)).child(notes_head).child(notes_body))
            // The paper itself and what comes with it, each with its own way to add one.
            .child(section(t("正文 PDF")).child(div().flex().flex_col().gap(px(6.)).children(main_rows).child(div().flex().child(ui::secondary_button("attach-main", t("添加正文 PDF")).on_click(self.on(Cmd::AttachAs(id.clone(), "fulltext"), cx))))))
            .child(section(t("附件／补充材料")).child(div().flex().flex_col().gap(px(6.)).children(attachment_rows).when(files.iter().all(|f| f.kind == "fulltext"), |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_placeholder()).child(t("补图、补表、补充方法等文件放在这里；PDF 附件可以在阅读器里打开，提问时会和正文一起读。")))).child(div().flex().child(ui::secondary_button("attach-more", t("添加附件")).on_click(self.on(Cmd::AttachAs(id.clone(), "supplement"), cx))))))
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("来源：{} · 添加于 {}", "Source: {} · Added {}", crate::i18n::phrase(&p.source), time::date_text(&p.added_at))))
            .into_any_element()
    }

    /// The paper on show and those kept beside it (#194), each in a pane of its own laid out by
    /// `wisp_core::panes` in the order they stand in (`Library::pane_order`): side by side while the width has
    /// room for them. Where it has room for fewer, as many as fit are drawn, those next to each other that
    /// include the paper on show (`Library::panes_from`, moved no further than that takes), and the others are
    /// behind `+N` on the bar of the last pane drawn (a menu of them: one chosen is worked in, and so drawn).
    /// No pane changes its place for that. The pane of the paper on show is marked by a line over it, and a
    /// press in another pane makes that the paper on show where it is. With 译文 on, each paper has its translation as a
    /// column of the same width next to it where there is room (the viewer's two halves side by side: one
    /// scale, one scroll), else under it in its own pane.
    pub fn render_paper_area(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_mut() else { return div().into_any_element() };
        if lib.pins.is_empty() {
            (lib.main_at, lib.panes_from, lib.panes_shown) = (0, 0, 1);
            let paper = lib.selected.clone().unwrap_or_default();
            lib.row.panes = vec![(paper.clone(), width)];
            let pane = self.render_pdf_tab(width, &[], window, cx);
            let home = self.lib.as_ref().map_or(0., |lib| lib.row.area);
            return self.in_row(Held::Paper(paper), home, width, div().size_full().child(pane)).into_any_element();
        }
        lib.main_at = lib.main_at.min(lib.pins.len());
        // How many papers the width has room for side by side, and which: those from `panes_from` on, moved only as far as the paper on show needs.
        let all = lib.pins.len() + 1;
        let shown = panes::arrange(&vec![Column { pane: Pane::Paper, units: 1 }; all], width, 1.).iter().filter(|placed| placed.shown()).count().max(1);
        let from = lib.panes_from.min(all - shown).min(lib.main_at).max((lib.main_at + 1).saturating_sub(shown));
        (lib.panes_from, lib.panes_shown) = (from, shown);
        // Those panes in their order (None is the paper on show, else the n-th kept beside), each paper's column, its
        // translation's next to it while its viewer shows one (`owner` is the pane of each column), and where each is drawn.
        let laid_out = |lib: &crate::app::Library, cx: &App| {
            let mut panes: Vec<Option<usize>> = (0..lib.pins.len()).map(Some).collect();
            panes.insert(lib.main_at, None);
            let panes: Vec<Option<usize>> = panes.into_iter().skip(from).take(shown).collect();
            let (mut columns, mut owner) = (vec![], vec![]);
            for (k, pane) in panes.iter().enumerate() {
                columns.push(Column { pane: Pane::Paper, units: 1 });
                owner.push(k);
                let view = match pane { None => lib.pdf.as_ref(), Some(n) => Some(&lib.pins[*n].view) };
                if view.is_some_and(|view| view.read(cx).facing_beside()) {
                    columns.push(Column { pane: Pane::Translation, units: 1 });
                    owner.push(k);
                }
            }
            let placed = panes::arrange(&columns, width, 1.);
            (panes, columns, owner, placed)
        };
        let (panes, columns, owner, placed) = laid_out(lib, cx);
        // The papers with no room, in their order; the last pane drawn says how many and leads to them.
        let hidden = lib.panes_behind();
        let last = (0..columns.len()).rev().find(|&i| columns[i].pane == Pane::Paper && placed[i].shown());
        let views: Vec<Option<Entity<crate::pdf::PdfView>>> = panes.iter().map(|pane| match pane { None => lib.pdf.clone(), Some(n) => Some(lib.pins[*n].view.clone()) }).collect();
        // Each pane's paper and, noted as it is drawn, its width: a pane carried by its bar changes places among them (carry.rs).
        let papers: Vec<String> = panes.iter().map(|pane| match pane { None => lib.selected.clone().unwrap_or_default(), Some(n) => lib.pins[*n].paper.clone() }).collect();
        let mut drawn = vec![];
        let mut left = lib.row.area;
        // A pane on its way to its place may come from outside the papers' area (the conversation changed ends).
        let moves = self.row_moves();
        let mut row = div().flex().size_full().when(!moves, |d| d.overflow_hidden());
        let mut first = true;
        for (i, placement) in placed.iter().enumerate() {
            let Placement::Shown { width: own, .. } = *placement else { continue };
            if columns[i].pane != Pane::Paper { continue }
            // A translation of its own column widens the pane over both; else it stands under the pages.
            let translation = (i + 1 < columns.len() && columns[i + 1].pane == Pane::Translation && owner[i + 1] == owner[i]).then_some(i + 1);
            let wide = translation.and_then(|t| match placed[t] { Placement::Shown { width, .. } => Some(width + 1.), _ => None });
            let own = own + wide.unwrap_or(0.);
            let k = owner[i];
            if let Some(view) = &views[k] && view.read(cx).facing_beside() {
                view.update(cx, |pdf, cx| pdf.set_split(if wide.is_some() { Split::Side } else { Split::Stacked }, cx));
            }
            let behind: &[String] = if Some(i) == last { &hidden } else { &[] };
            let pane = match panes[k] {
                None => self.render_pdf_tab(own, behind, window, cx),
                Some(n) => self.render_pinned(n, own, behind, window, cx),
            };
            // The pane worked in: a line of the accent over it, where a tab has its line under it.
            let worked_in = panes[k].is_none();
            if !first { row = row.child(div().flex_none().w(px(1.)).h_full().bg(Theme::line())) }
            first = false;
            let pane = div().relative().flex_none().w(px(own)).h_full().overflow_hidden().child(pane).when(worked_in, |d| d.child(div().absolute().top_0().left_0().w_full().h(px(2.)).bg(Theme::accent())));
            row = row.child(self.in_row(Held::Paper(papers[k].clone()), left, own, pane));
            drawn.push((papers[k].clone(), own));
            left += own + 1.;
        }
        if let Some(lib) = self.lib.as_mut() { lib.row.panes = drawn }
        row.into_any_element()
    }

    /// `+N` on the bar of the last pane drawn: the papers the window has no room for, as a menu to show one of
    /// them in that pane. With the width it takes.
    fn panes_behind(&self, hidden: &[String], window: &Window, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let label = format!("+{}", hidden.len());
        let width = ui::text_width(&label, text_px(12.), window) + 27.;
        (div().id("panes-behind").flex().flex_none().items_center().gap(px(2.)).h(text_px(22.)).px(px(6.)).rounded(px(5.)).bg(Theme::bg_sunken()).cursor_pointer().text_color(Theme::text_secondary()).hover(|s| s.text_color(Theme::text())).child(label).child(ui::icon("chevron-down", 11., Theme::text_tertiary())).on_click(self.on_menu(MenuKind::Panes, cx)).into_any_element(), width)
    }

    /// The pane of a paper kept beside: a bar with its title, its page, its translation and the way to close it,
    /// over its PDF. A press in it, or on its title, makes it the paper on show where it is. One line as tall as
    /// every pane's (`BAR_H`): in a narrow pane the title is cut, then the translation's count goes into a tooltip.
    /// `hidden` are the papers with no room, which the last pane's bar leads to.
    fn render_pinned(&mut self, n: usize, width: f32, hidden: &[String], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let Some(pin) = lib.pins.get(n) else { return div().into_any_element() };
        let (paper, view) = (pin.paper.clone(), pin.view.clone());
        let title = lib.paper(&paper).map_or(String::new(), |p| ui::one_line(&p.title));
        let library_chat = lib.page == crate::app::Page::Ask;
        view.update(cx, |pdf, _| {
            pdf.set_width(width);
            pdf.library_chat = library_chat;
            pdf.translates = true;
            pdf.maps = true;
            pdf.clear = None;
        });
        let (page, count) = { let view = view.read(cx); (view.current_page(), view.page_count()) };
        let window: &Window = window;
        let wide = |text: &str| ui::text_width(text, text_px(12.), window);
        let pages = tf!("{page} / {count} 页", "{page} / {count} pages");
        // What the bar holds beside the translation: the title, the page, the papers with no room, the close.
        let fixed = |facing: Vec<(AnyElement, f32)>, cx: &mut Context<Self>| -> Vec<(AnyElement, f32)> {
            // The title and the room after it are what the pane is held by, to carry it to another place (carry.rs); a press on the title that does not move is still its click.
            let mut parts = vec![(self.held_by(div().id(SharedString::from(format!("pin-title-{paper}"))).flex_shrink().min_w_0().truncate().cursor_pointer().text_color(Theme::text_secondary()).hover(|s| s.text_color(Theme::text())).child(title.clone()).tooltip(ui::tip(title.clone())).on_click(self.on(Cmd::WorkInPane(paper.clone()), cx)), Held::Paper(paper.clone()), false, cx).into_any_element(), BAR_TITLE_MIN)];
            parts.push((self.held_by(div().flex_1().h_full(), Held::Paper(paper.clone()), true, cx).into_any_element(), 0.));
            if count > 0 { parts.push((div().flex_none().child(pages.clone()).into_any_element(), wide(&pages))) }
            parts.extend(facing);
            if !hidden.is_empty() { parts.push(self.panes_behind(hidden, window, cx)) }
            parts.push((ui::ghost_button(SharedString::from(format!("pin-close-{paper}")), Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("关掉这一栏"))).on_click(self.on(Cmd::ClosePane(paper.clone()), cx)).into_any_element(), 24.));
            parts
        };
        // The translation's count and next step while they have room, else the step alone, else neither.
        let facing = self.pinned_facing_controls(n, false, window, cx);
        let mut parts = fixed(facing, cx);
        if bar_need(&parts) > width {
            let facing = self.pinned_facing_controls(n, true, window, cx);
            parts = fixed(facing, cx);
        }
        if bar_need(&parts) > width { parts = fixed(vec![], cx) }
        let bar = div().flex().flex_none().items_center().gap(px(ui::BAR_GAP)).h(text_px(BAR_H)).px(px(12.)).overflow_hidden().border_b_1().border_color(Theme::line()).text_size(text_px(12.)).text_color(Theme::text_tertiary()).children(parts.into_iter().map(|part| part.0));
        div().flex().flex_col().size_full().child(bar).child(div().flex_1().min_h_0().child(view)).into_any_element()
    }

    pub fn render_pdf_tab(&mut self, width: f32, hidden: &[String], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (bar, pages) = self.render_pdf_parts(width, hidden, None, window, cx);
        if bar.is_none() { return pages }
        div().flex().flex_col().size_full().children(bar).child(div().flex_1().min_h_0().relative().child(pages)).into_any_element()
    }

    /// The PDF's bar, and its pages with what stands over them; without a PDF, no bar and what is said instead.
    /// `clear` is for the pages alone (`PdfView::clear`): how far down them the header reaches that is over them, 0 while it is away.
    pub(crate) fn render_pdf_parts(&mut self, width: f32, hidden: &[String], clear: Option<f32>, window: &mut Window, cx: &mut Context<Self>) -> (Option<AnyElement>, AnyElement) {
        let lib = self.lib.as_ref().unwrap();
        let Some(p) = lib.selected_paper() else { return (None, div().into_any_element()) };
        let Some(file) = lib.pdf_file(&p.id) else {
            let looking = lib.fetching.as_ref().is_some_and(|run| run.running() && (run.working.contains(&p.id)));
            let last = lib.fetching.as_ref().and_then(|run| run.rows.iter().rev().find(|row| row.paper_id == p.id)).map(|row| row.detail.clone()).filter(|detail| !detail.is_empty());
            // Another library may hold it already: that comes before a search on the network, and the file picker steps back.
            let near = self.pdf_elsewhere(&p.id);
            let about = match &near {
                Some((library, _)) => tf!("文献库「{library}」里有这篇的 PDF，可以在这里也放一份：在同一块磁盘上不多占空间，标注和笔记留在那边。", "The library “{library}” has this paper's PDF. You can put it here too: on the same disk it takes no extra space, and the marks and notes stay there."),
                None if lib.tab == Tab::Figures => t("添加后会自动找出里面的图，列在这里。也可以替你找开放获取的版本：只取能免费合法获取的，查找时会把 DOI 或 PMID 发给 OpenAlex、Europe PMC 和出版商。").to_string(),
                None => t("添加后可以在这里预览，全文也会用于提问。也可以替你找开放获取的版本：只取能免费合法获取的，查找时会把 DOI 或 PMID 发给 OpenAlex、Europe PMC 和出版商。").to_string(),
            };
            let attach = if near.is_some() { ui::secondary_button("pdf-attach", t("添加 PDF")) } else { ui::primary_button("pdf-attach", t("添加 PDF")) }.on_click(self.on(Cmd::AttachPdf(p.id.clone()), cx));
            let take = near.map(|(library, taking)| if taking { ui::primary_button("pdf-near", t("正在放…")).opacity(0.5) } else { ui::primary_button("pdf-near", tf!("用「{library}」里的 PDF", "Use the PDF in “{library}”")).on_click(self.on(Cmd::Elsewhere(crate::elsewhere::Do::Take(p.id.clone())), cx)) });
            return (None, ui::empty_state("file-text", t("这篇文献还没有 PDF"), &about)
                .child(div().flex().flex_wrap().justify_center().gap(px(8.)).children(take).child(attach).child(if looking { ui::secondary_button("pdf-find", t("正在查找…")) } else { ui::secondary_button("pdf-find", t("查找开放全文")).on_click(self.on(Cmd::FindPdfs(Some(p.id.clone())), cx)) }))
                .when_some(last, |d, detail| d.child(div().max_w(px(420.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(detail)))
                .size_full()
                .into_any_element());
        };
        let Some(pdf) = lib.pdf.clone() else { return (None, div().into_any_element()) };
        let (file_id, file_title, paper_id) = (file.id.clone(), file.title.clone(), p.id.clone());
        // The paper's PDFs beyond the one on show: the title becomes a menu of them, saying which is read.
        let attachments = lib.attachments(&p.id);
        let number = attachments.iter().position(|f| f.id == file_id).map(|i| i + 1);
        let others = lib.paper_files(&p.id).iter().filter(|f| f.format == "pdf").count() > 1;
        // Among the panes of several papers each bar names its paper, whichever is worked in: the title over them names one only.
        let paned = !lib.pins.is_empty();
        let paper_title = ui::one_line(&p.title);
        let file_title = match number {
            Some(n) if paned => tf!("附件 S{n} · {paper_title}", "Attachment S{n} · {paper_title}"),
            None if paned => paper_title,
            Some(n) => tf!("附件 S{n} · {file_title}", "Attachment S{n} · {file_title}"),
            None if others => tf!("正文 · {file_title}", "Main text · {file_title}"),
            None => file_title,
        };
        let beside = lib.split && lib.tab == Tab::Ask;
        let can_pin = lib.pins.len() < crate::app::MAX_PINS && !lib.pins.iter().any(|pin| pin.paper == p.id);
        let facing = lib.facing;
        // 朗读 or 播客: how the reading of this file stands, while it is read.
        let aloud = lib.playing_here(&file_id).and_then(|kind| Some((kind, lib.aloud_shown.clone()?)));
        // With the library's conversation on show as well, a selection can go to either.
        let library_chat = lib.page == crate::app::Page::Ask;
        // Another file of the paper in the other half: each half is a viewer of its own, drawn in its place
        // whichever is worked in.
        // 图库 is one file's figures: the other half waits with the pages.
        let figures_tab = lib.tab == Tab::Figures;
        let pair = lib.beside.as_ref().filter(|_| !figures_tab).map(|beside| (beside.view.clone(), beside.split, beside.first));
        let pdf_height = lib.pdf_area(cx).1;
        // 自由, the halves share the room as the band between them was dragged; 固定, evenly.
        let free = self.settings.pdf_split_free;
        let share = if free { lib.split_share } else { 0.5 };
        let room = (width - crate::pdf::DIVIDER).max(0.);
        let first_width = (room * share).round();
        let widths = match &pair {
            // The viewer worked in, the other one.
            Some((_, Split::Side, first)) => if *first { (room - first_width, first_width) } else { (first_width, room - first_width) },
            _ => (width, width),
        };
        for (view, half_width) in std::iter::once((&pdf, widths.0)).chain(pair.as_ref().map(|(view, ..)| (view, widths.1))) {
            view.update(cx, |pdf, cx| {
                pdf.set_width(half_width);
                pdf.clear = clear;
                pdf.library_chat = library_chat;
            pdf.translates = true;
            pdf.maps = true;
                // Alone in the area, the translation goes beside or under the pages by the width; beside other panes the layout places it (`render_paper_area`).
                if !paned { pdf.fit_facing(cx) }
            });
        }
        let (page, count, percent, zoom, cutting, split, pen, marks_open, overview, finding, turned) = {
            let view = pdf.read(cx);
            (view.current_page(), view.page_count(), view.percent(), view.zoom(), view.cutting(), pair.as_ref().map_or(view.split(), |(_, split, _)| *split), view.tool(), view.annotations_open(), view.overview_open(), view.finding(), view.page_turned())
        };
        let viewer = match pair {
            None => pdf.into_any_element(),
            Some((other, split, first)) => {
                let (one, two) = if first { (other, pdf) } else { (pdf, other) };
                // The half worked in (the toolbar, the keys and the wheel's zoom speak of it) has a line of the accent along its top.
                let worked = if first { 1 } else { 0 };
                let half = |view: Entity<crate::pdf::PdfView>, grow: f32, at: usize| {
                    let mut half = div().relative().flex_basis(px(0.)).min_w_0().min_h_0().overflow_hidden().child(view);
                    half.style().flex_grow = Some(grow);
                    half.when(at == worked, |d| d.child(div().absolute().top_0().left_0().w_full().h(px(2.)).bg(Theme::accent())))
                };
                // The same band as between the halves of one file split.
                let stacked = split == Split::Stacked;
                let line = div().flex_none().bg(Theme::line_strong());
                let line = if stacked { line.h(px(crate::pdf::DIVIDER)).w_full() } else { line.w(px(crate::pdf::DIVIDER)).h_full() };
                let halves = div().size_full().flex().when(stacked, |d| d.flex_col()).child(half(one, share, 0)).child(line).child(half(two, 1. - share, 1));
                // 自由: the band is taken and dragged; twice, the halves are even again. Over both halves, so neither takes the press.
                let grip = free.then(|| {
                    let held = self.resizing == Some(Edge::Halves);
                    let length = if stacked { (pdf_height - crate::pdf::DIVIDER).max(0.) } else { room };
                    let at = (length * share).round() + crate::pdf::DIVIDER / 2.;
                    let grip = div().id("pdf-halves-edge").group("pdf-halves-edge").absolute().flex().justify_center().items_center().occlude();
                    let grip = if stacked { grip.left_0().w_full().top(px(at - 4.5)).h(px(9.)).cursor_row_resize() } else { grip.top_0().h_full().left(px(at - 4.5)).w(px(9.)).cursor_col_resize() };
                    let mark = div().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover("pdf-halves-edge", |s| s.bg(Theme::accent().opacity(0.5))));
                    let mark = if stacked { mark.h(px(2.)).w_full() } else { mark.w(px(2.)).h_full() };
                    grip.on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let Some(lib) = this.lib.as_mut() else { return };
                        if event.click_count >= 2 {
                            this.resizing = None;
                            lib.split_share = 0.5;
                        } else {
                            let along = if stacked { f32::from(event.position.y) } else { f32::from(event.position.x) };
                            lib.halves_drag = Some((along, lib.split_share, length));
                            this.resizing = Some(Edge::Halves);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
                    .child(mark)
                });
                div().size_full().relative().child(halves).children(grip).into_any_element()
            }
        };
        // The tools stand in the toolbar, or float at the page's right edge: a habit, kept for every paper.
        let floating = self.settings.pdf_tools_floating;
        let pdf_map = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).is_some_and(|pdf| pdf.read(cx).map_shown());
        let pdf_figures = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).is_some_and(|pdf| pdf.read(cx).figures_shown());
        let bar = PdfBar { width, file_id: file_id.clone(), paper_id, file_title, others, page, count, overview, finding, turned, percent, zoom, fit: lib.zoom, cutting, split, pen, facing, map: pdf_map, figures: pdf_figures, floating, free, can_pin, keep: lib.keep, beside, aloud, paned, hidden: hidden.to_vec(), figures_tab };
        // One line whatever the width: what it has no room for gives way level by level, the last of them under ⋯.
        let mut level = 0;
        let parts = loop {
            let parts = self.pdf_bar(&bar, level, window, cx);
            if bar_need(&parts) <= width || level + 1 >= BAR_LEVELS { break parts }
            level += 1;
        };
        if let Some(lib) = self.lib.as_mut() { lib.bar_level = level }
        let bar = div().flex().flex_none().items_center().gap(px(ui::BAR_GAP)).h(text_px(BAR_H)).px(px(12.)).overflow_hidden().border_b_1().border_color(Theme::line()).text_size(text_px(12.)).text_color(Theme::text_tertiary()).children(parts.into_iter().map(|part| part.0));
        // The floating tools go with the bar they were taken from, in the pages alone as well.
        let tools = (floating && count > 0 && !overview && !figures_tab && clear.is_none_or(|clear| clear > 0.)).then(|| self.pdf_tool_column(file_id.clone(), width, pdf_height, clear.unwrap_or(0.), cutting, split, pen, marks_open, cx));
        let pages = div().size_full().relative().child(viewer).children(self.player_on_page(&file_id, width, cx)).children(tools);
        // On 图库 the figures have a head of their own: a bar over it only where it says something, which file or which pane.
        ((!figures_tab || others || paned).then(|| bar.into_any_element()), pages.into_any_element())
    }

    /// The bar of the paper on show at a `level` of giving way (`BAR_ICONS` …), each part with the width it
    /// takes: which file is read, the page, the zoom, 译文, the tools, 留在旁边, the ways out. The title takes
    /// what the others leave and is cut where that is less than its words.
    fn pdf_bar(&self, bar: &PdfBar, level: usize, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let wide = |text: &str| ui::text_width(text, text_px(12.), window);
        let (named, tools, zooms, keeps) = (level < BAR_ICONS, level < BAR_NO_TOOLS, level < BAR_NO_ZOOM, level < BAR_NO_KEEP);
        let has = bar.count > 0 && !bar.figures_tab;
        let docked = has && !bar.floating && tools;
        // A thing to click by its name (`icon` before it), or, once names have no room, by `mark` alone with the name in its tooltip.
        let button = |id: &'static str, icon: Option<&'static str>, mark: &'static str, label: &str, lit: bool, tip: Option<String>, named: bool| -> (Stateful<Div>, f32) {
            if named {
                let button = ui::ghost_button(id, icon, Some(label.to_string().into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.)).when(lit, |d| d.text_color(Theme::accent())).when_some(tip, |d, tip| d.tooltip(ui::tip(tip)));
                (button, wide(label) + 12. + if icon.is_some() { 21. } else { 0. })
            } else {
                (ui::ghost_button(id, None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon(mark, 16., if lit { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(tip.unwrap_or_else(|| label.to_string()))), 24.)
            }
        };
        let mut parts: Vec<(AnyElement, f32)> = vec![];
        let mut put = |part: (Stateful<Div>, f32)| parts.push((part.0.into_any_element(), part.1));
        // Which file is read, and the way to the others: 正文 and each attachment.
        // The title and the room after it are also what the pane is held by, to carry it to the other side of the
        // conversation or among the papers beside it (carry.rs). A title that is a menu keeps its own pointer.
        let held = || Held::Paper(bar.paper_id.clone());
        put((self.held_by(if bar.others {
            div().id("pdf-files").flex().flex_shrink().min_w_0().max_w(px(320.)).items_center().gap(px(4.)).cursor_pointer().rounded(px(5.)).hover(|s| s.text_color(Theme::text_secondary())).child(div().min_w_0().truncate().child(bar.file_title.clone())).child(ui::icon("chevron-down", 11., Theme::text_tertiary())).on_click(self.on_menu(MenuKind::PdfFiles, cx))
        } else {
            div().id("pdf-files").flex_shrink().min_w_0().truncate().child(bar.file_title.clone()).tooltip(ui::tip(bar.file_title.clone()))
        // Among several panes, the one worked in has its title in the colour of what is read.
        }.when(bar.paned, |d| d.text_color(Theme::text()).font_weight(FontWeight::MEDIUM)), held(), !bar.others, cx), BAR_TITLE_MIN));
        // The title is only as wide as it reads; the space after it is no button.
        put((self.held_by(div().id("pdf-bar-space").flex_1().h_full(), held(), true, cx), 0.));
        if has {
            let pages = tf!("{} / {} 页", "{} / {} pages", bar.page, bar.count);
            let width = wide(&pages);
            // The three ways to a place in the file stand together: by its words, by the look of its page, by its number.
            // The find bar's button is lit while the bar is open and puts it away again; its tooltip names the key.
            let find_tip = if bar.finding { t("收起查找").to_string() } else { tf!("在 PDF 里查找 {}", "Find in PDF {}", crate::shortcuts::pretty(&crate::shortcuts::key_of("search", &self.settings.shortcuts))).trim_end().to_string() };
            put((ui::ghost_button(if bar.finding { "pdf-find-close-bar" } else { "pdf-find" }, None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("search", 14., if bar.finding { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(find_tip)).on_click(self.on(Cmd::PdfFind(!bar.finding), cx)), 24.));
            // All the pages small, to go to one by the look of it: beside the count, which goes to one by its number.
            put((ui::ghost_button("pdf-overview", None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("layout-grid", 14., if bar.overview { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t("页面总览"))).on_click(self.on(Cmd::PdfOverview, cx)), 24.));
            // Where it is read, and the way to a page by its number.
            put((div().id("pdf-pages").flex_none().rounded(px(5.)).cursor_pointer().hover(|s| s.text_color(Theme::text_secondary())).child(pages).tooltip(ui::tip(t("跳到第几页…"))).on_click(self.on(Cmd::AskPdfPage, cx)), width));
            // Smaller, the size in force (a menu of sizes), larger; the whole page in one click; zoomed by hand, the
            // way back to the fit the reader reads at. In a narrow bar the size alone: its menu and ⋯ have the rest.
            let fit_label = |zoom: Zoom| if zoom == Zoom::FitPage { t("适应整页") } else { t("适应宽度") };
            let size = if bar.zoom.fits() && level < BAR_SHORT_ZOOM { format!("{} · {}%", fit_label(bar.zoom), bar.percent.round()) } else { format!("{}%", bar.percent.round()) };
            let step = |id: &'static str, icon: &'static str| ui::ghost_button(id, Some(icon), None).h(text_px(24.)).min_w(px(24.));
            let back = (zooms && !bar.zoom.fits() && bar.fit != Zoom::FitPage).then(|| fit_label(bar.fit));
            // By its name while names have room, then by its icon like every other button of the bar.
            let width = wide(&size) + 12. + if zooms { 96. + back.map_or(0., |back| if named { wide(back) + 12. } else { 24. }) } else { 0. };
            put((div()
                .id("pdf-zoom-group")
                .flex()
                .flex_none()
                .items_center()
                .when(zooms, |d| d.child(step("pdf-zoom-out", "minus").tooltip(ui::tip(t("缩小"))).on_click(self.on(Cmd::PdfZoom(ZoomTo::Out), cx))))
                .child(ui::ghost_button("pdf-zoom", None, Some(size.into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.)).on_click(self.on_menu(MenuKind::PdfZoom, cx)))
                .when(zooms, |d| {
                    d.child(step("pdf-zoom-in", "plus").tooltip(ui::tip(t("放大"))).on_click(self.on(Cmd::PdfZoom(ZoomTo::In), cx)))
                        // The whole page in one click from any size; in force it is marked, and a click brings the page's top back.
                        .child(ui::ghost_button("pdf-zoom-page", None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("scan", 16., if bar.zoom == Zoom::FitPage { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t("适应整页"))).on_click(self.on(Cmd::PdfZoom(ZoomTo::Set(Zoom::FitPage)), cx)))
                        // The page read a quarter turn clockwise (a table set sideways, #460); lit while it stands turned.
                        .child(ui::ghost_button("pdf-turn", None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("rotate-cw-square", 16., if bar.turned { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(if bar.turned { t("本页已旋转：再点继续顺时针旋转，转满一圈复原") } else { t("顺时针旋转本页") })).on_click(self.on(Cmd::PdfTurn, cx)))
                })
                .when_some(back, |d, back| {
                    let fit = if named { ui::ghost_button("pdf-zoom-fit", None, Some(back.into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.)) } else { ui::ghost_button("pdf-zoom-fit", None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("move-horizontal", 16., Theme::text_secondary())).tooltip(ui::tip(back)) };
                    d.child(fit.on_click(self.on(Cmd::PdfZoom(ZoomTo::Set(bar.fit)), cx)))
                }), width));
            // How the paper is read, a switch on what it changes: the pages again beside themselves, their
            // paragraphs translated in place. Lit while on, with how far the translation is and the one thing to do next.
            let (switch, width) = button("pdf-facing", Some("languages"), "languages", t("译文"), bar.facing, Some(if bar.facing { t("收起译文") } else { t("对照译文：左边原文，右边把每段换成译文的页面") }.to_string()), named);
            put((switch.on_click(self.on(Cmd::ToggleFacing, cx)), width));
            // The paper's mind map, a column more beside the pages: made by hand, or drafted by the model and then changed.
            let (map, width) = button("pdf-map", Some("git-branch"), "git-branch", t("导图"), bar.map, Some(if bar.map { t("收起思维导图") } else { t("思维导图：在旁边一栏整理这篇文献的要点，节点可以连回原文") }.to_string()), named);
            put((map.on_click(self.on(Cmd::PdfMap, cx)), width));
            // The file's figures, a column more beside the pages as the map is: a click on one goes to it, and its star keeps it in 图片库.
            let (figures, width) = button("pdf-figures", Some("images"), "images", t("图片"), bar.figures, Some(if bar.figures { t("收起图片") } else { t("图片：在旁边一栏列出这篇 PDF 里的所有图，点一张就跳到它所在的位置，也可以收藏到图片库") }.to_string()), named);
            put((figures.on_click(self.on(Cmd::PdfFigures, cx)), width));
            // 版面: the three above, the conversation and the tools themselves as one choice. A menu, never lit: its tooltip
            // names the layout the window is in. It stays on the bar however narrow, as they do, floating tools or not.
            let tip = match self.layout_name(cx) { Some(name) => tf!("版面：{name}。换一种读法，或把现在的样子存成自己的版面", "Layout: {name}. Read it another way, or keep the window as it stands as a layout of your own"), None => t("版面：换一种读法，或把现在的样子存成自己的版面").to_string() };
            let (layout, width) = button("pdf-layout", Some("layout-template"), "layout-template", t("版面"), false, Some(tip), named);
            put((layout.on_click(self.on_menu(MenuKind::Layout, cx)), width));
        }
        drop(put);
        if has && keeps { parts.extend(self.facing_controls(level >= BAR_BRIEF_FACING, window, cx)) }
        let mut put = |part: (Stateful<Div>, f32)| parts.push((part.0.into_any_element(), part.1));
        if docked {
            // The same file twice, side by side or one over the other: a figure in one half, the page that speaks of it in the other.
            // With 译文 on it says where the translation stands, on the pages themselves among the places.
            let replaced = bar.facing && self.settings.facing_in_place;
            let split_label = match bar.split { _ if replaced => t("原地替换"), Split::Off => t("分屏"), Split::Side => t("左右分屏"), Split::Stacked => t("上下分屏"), Split::Triple => t("三栏对照") };
            let (split, width) = button("pdf-split", None, "columns-2", split_label, replaced || bar.split != Split::Off, None, named);
            put((split.on_click(self.on_menu(MenuKind::PdfSplit, cx)), width));
            // Split, how the halves are held: 固定, even and zoomed together; 自由, the band dragged and each half zoomed on its own.
            if bar.split != Split::Off && !bar.facing && !bar.map {
                let (label, icon, tip) = if bar.free { (t("自由"), "lock-open", t("自由：拖动中间的分隔线调整两边宽度；点一下某一边，缩放只改这一边。点此改回固定")) } else { (t("固定"), "lock", t("固定：两边一样宽，缩放一起变。点此改为自由：分隔线可以拖动，两边各自缩放")) };
                let (hold, width) = button("pdf-split-free", Some(icon), icon, label, bar.free, Some(tip.to_string()), named);
                put((hold.on_click(self.on(Cmd::PdfSplitFree(!bar.free), cx)), width));
            }
            // Cut a piece out of a page (a figure, a table): to keep in the figure library, or as a picture for the next question.
            let (cut, width) = button("pdf-cut", None, "scissors", if bar.cutting { t("取消截图") } else { t("截图") }, bar.cutting, None, named);
            put((cut.on_click(self.on(Cmd::PdfCut, cx)), width));
            // The pages moved by hand, zoomed in on a figure (#521); the middle button does it under any tool.
            let (hand, width) = button("pdf-hand", Some("hand"), "hand", t("移动"), bar.pen == Tool::Hand, Some(t("拖动页面来移动，放大后看图更方便；随时也可以按住鼠标中键拖动").to_string()), named);
            put((hand.on_click(self.on(Cmd::PdfTool(Tool::Hand), cx)), width));
            // Marks placed on the page rather than its text: a box round a figure or a passage, a sticky note anywhere.
            let (boxed, width) = button("pdf-box", Some("square"), "square", t("方框"), bar.pen == Tool::Box, Some(t("在页面上拖出方框，框住图表或文字").to_string()), named);
            put((boxed.on_click(self.on(Cmd::PdfTool(Tool::Box), cx)), width));
            let (note, width) = button("pdf-note", Some("sticky-note"), "sticky-note", t("便签"), bar.pen == Tool::Note, Some(t("点击页面任意位置添加便签").to_string()), named);
            put((note.on_click(self.on(Cmd::PdfTool(Tool::Note), cx)), width));
            let (text, width) = button("pdf-text", Some("type"), "type", t("文本框"), bar.pen == Tool::Text, Some(t("在页面上拖出文本框，直接在框里写字").to_string()), named);
            put((text.on_click(self.on(Cmd::PdfTool(Tool::Text), cx)), width));
        }
        drop(put);
        // 朗读 from the page in view, 播客 of the whole paper; while one plays (the player at the pages' foot says where),
        // its button pauses it and goes on, and stays on the bar when the other tools have gone under ⋯.
        if has && !bar.floating {
            let kept = self.lib.as_ref().is_some_and(|lib| crate::app::podcast_files(lib, &bar.paper_id).0.is_some());
            for kind in [Kind::Aloud, Kind::Podcast] {
                let playing = bar.aloud.as_ref().is_some_and(|(playing, _)| *playing == kind);
                if !tools && !playing { continue }
                parts.push(self.read_aloud_button(kind, bar.aloud.as_ref(), kept, if playing { !zooms } else { !named }, window, cx));
            }
            if tools && let Some(save) = self.podcast_save_button("pdf-podcast-save", &bar.paper_id, 24., cx) { parts.push((save, 24.)) }
        }
        let mut put = |part: (Stateful<Div>, f32)| parts.push((part.0.into_any_element(), part.1));
        // 留在旁边: this paper stays in a pane of its own when the next one is chosen (#194). Lit while it waits for that one.
        if has && bar.can_pin && keeps {
            let tip = if bar.keep { t("已留住：再选一篇文献，这篇留在旁边的一栏里。再点一下取消") } else { t("留住这篇：再选别的文献时，它留在旁边的一栏里，两篇并排对照") };
            let (keep, width) = button("pdf-pin", Some("pin"), "pin", t("留在旁边"), bar.keep, Some(tip.to_string()), named);
            put((keep.on_click(self.on(Cmd::KeepPane, cx)), width));
        }
        // This paper in a window of its own: the library's window is free for the list (#194).
        if has && tools {
            let (apart, width) = button("pdf-window", None, "app-window", t("新窗口"), false, Some(t("在新窗口中阅读：文献库的窗口留给列表和别的文献").to_string()), named);
            put((apart.on_click(self.on(Cmd::PaperWindow(bar.paper_id.clone()), cx)), width));
        }
        // Floating, the column has it; a file that could not be read keeps it here, the way to read it elsewhere.
        if ((!bar.floating && tools) || !has) && !bar.figures_tab {
            let (open, width) = button("pdf-open", Some("link"), "link", t("用系统应用打开"), false, None, named && bar.width >= 700.);
            put((open.on_click(self.on(Cmd::OpenFile(bar.file_id.clone()), cx)), width));
        }
        // Where the tools stand; the same click in the same place puts them back.
        // Not `panel-right`: in Zotero and every editor that one opens a side panel, and was read so (#446).
        if has && tools { put((ui::ghost_button("pdf-tools-float", None, None).h(text_px(24.)).min_w(px(24.)).child(ui::icon("picture-in-picture-2", 16., if bar.floating { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(if bar.floating { t("把工具放回工具栏") } else { t("工具悬浮在页面右侧") })).on_click(self.on(Cmd::FloatPdfTools(!bar.floating), cx)), 24.)) }
        // What the bar has no room for.
        if has && !tools { put((ui::ghost_button("pdf-more", Some("ellipsis"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("更多工具"))).on_click(self.on_menu(MenuKind::PdfMore, cx)), 24.)) }
        drop(put);
        // The papers the window has no room for, on the last pane's bar.
        if !bar.hidden.is_empty() { parts.push(self.panes_behind(&bar.hidden, window, cx)) }
        let mut put = |part: (Stateful<Div>, f32)| parts.push((part.0.into_any_element(), part.1));
        // One of several panes: close this one, the next is worked in. Else, beside the conversation: put the PDF away again.
        if bar.paned {
            put((ui::ghost_button("pdf-pane-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("关掉这一栏"))).on_click(self.on(Cmd::ClosePane(bar.paper_id.clone()), cx)), 24.));
        } else if bar.beside {
            put((ui::ghost_button("pdf-beside-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("收起对照的 PDF"))).on_click(self.on(Cmd::BesidePdf(false), cx)), 24.));
        }
        drop(put);
        parts
    }

    /// 朗读 or 播客 in the PDF's toolbar: from the page in view (朗读) or the whole paper talked over by
    /// two hosts (播客; the one `kept`, when there is one). While it plays, the same button, lit and with the
    /// same words, pauses it and goes on (a spinner while the next sound, or a podcast's script, is on its
    /// way); the player at the pages' foot has the rest. `brief` is its mark alone, what it says in its
    /// tooltip. With the width it takes on the bar.
    fn read_aloud_button(&self, kind: Kind, aloud: Option<&(Kind, crate::read_aloud::Status)>, kept: bool, brief: bool, window: &Window, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let podcast = kind == Kind::Podcast;
        let (id, icon, cmd) = if podcast { ("pdf-podcast", "headphones", Cmd::Podcast) } else { ("pdf-read-aloud", "volume-2", Cmd::ReadAloud) };
        let button = ui::ghost_button(id, None, None).h(text_px(24.)).gap(px(4.)).text_size(text_px(12.)).on_click(self.on(cmd, cx));
        let button = if brief { button.min_w(px(24.)) } else { button.px(px(6.)) };
        let label = if podcast { t("播客") } else { t("朗读") };
        let tip = match aloud.filter(|(playing, _)| *playing == kind) {
            None if podcast && kept => t("播放这篇存下的播客，从上次停下的地方接着放；要重新生成，在播放器的 ⋯ 里"),
            None if podcast => t("一女一男两位主持人聊这篇论文：模型先写对话稿，再用 DeepSeek 的两种声音读出来。离开这篇也接着播，窗口底部有回来的入口；全部生成后，声音和稿子存为这篇的附件，旁边的按钮可以下载"),
            None => t("从这一页起朗读，读到参考文献为止；读到哪一句，页面上就标出哪一句"),
            Some((_, status)) if status.paused => t("继续"),
            Some(_) => t("暂停"),
        };
        let width = if brief { 24. } else { ui::text_width(label, text_px(12.), window) + 30. };
        let button = match aloud.filter(|(playing, _)| *playing == kind) {
            None => button.child(ui::icon(icon, 14., Theme::text_secondary())).when(!brief, |d| d.child(label)),
            Some((_, status)) => button
                .text_color(Theme::accent())
                .child(if status.waiting && !status.paused { ui::spinner(if podcast { "pdf-podcast-wait" } else { "pdf-read-aloud-wait" }, 14., Theme::accent()).into_any_element() } else { ui::icon(icon, 14., Theme::accent()).into_any_element() })
                .when(!brief, |d| d.child(label)),
        };
        (button.tooltip(ui::tip(tip)).into_any_element(), width)
    }

    /// Beside 播客, once a podcast of the paper is kept: a menu to save its sound or its script elsewhere.
    pub(crate) fn podcast_save_button(&self, id: &'static str, paper: &str, size: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let (sound, script) = crate::app::podcast_files(lib, paper);
        if sound.is_none() && script.is_none() { return None }
        Some(ui::ghost_button(id, None, None).size(px(size)).child(ui::icon("export", if size >= 28. { 16. } else { 14. }, Theme::text_secondary())).tooltip(ui::tip(t("下载播客的音频或稿子"))).on_click(self.on_menu(MenuKind::PodcastFiles(paper.to_string()), cx)).into_any_element())
    }

    /// The PDF's tools as a column of icons at the page's right edge, under 标注 (or beside its list
    /// while that is open): at hand wherever the page is read, the names in the tooltips.
    #[allow(clippy::too_many_arguments)]
    fn pdf_tool_column(&self, file_id: String, width: f32, pdf_height: f32, clear: f32, cutting: bool, split: Split, pen: Tool, marks_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.lib.as_ref().and_then(|lib| lib.playing_here(&file_id));
        let (aloud, podcast) = (playing == Some(Kind::Aloud), playing == Some(Kind::Podcast));
        // While one plays its button pauses it and goes on.
        let paused = self.lib.as_ref().and_then(|lib| lib.aloud_shown.as_ref()).is_some_and(|status| status.paused);
        let pause_tip = if paused { "继续" } else { "暂停" };
        let tool = |id: &'static str, icon: &'static str, lit: bool, tip: &'static str| ui::ghost_button(id, None, None).size(px(28.)).child(ui::icon(icon, 16., if lit { Theme::accent() } else { Theme::text_secondary() })).tooltip(ui::tip(t(tip)));
        let line = || div().flex_none().h(px(1.)).mx(px(4.)).my(px(2.)).bg(Theme::line());
        // Where the reader dragged it, or under 标注; there, it stands to the left of the list of marks
        // while that is open and leaves room (as wide as `PdfView::annotation_panel` makes it).
        let area = (width, pdf_height);
        let (mut right, top) = geo::tools_at(self.settings.pdf_tools_at, area);
        let list = (width - 24.).clamp(0., 360.);
        if self.settings.pdf_tools_at.is_none() && marks_open && width - list - 24. >= geo::TOOLS.0 + 8. { right = list + 24. }
        let held = self.lib.as_ref().and_then(|lib| lib.float_drag).is_some_and(|drag| drag.held_tools());
        let split_tip = match split { Split::Off => "分屏", Split::Side => "左右分屏", Split::Stacked => "上下分屏", Split::Triple => "三栏对照" };
        let free = self.settings.pdf_split_free;
        let facing = self.lib.as_ref().is_some_and(|lib| lib.facing_shown());
        div()
            .absolute()
            .top(px(top + clear))
            .right(px(right))
            .w(px(geo::TOOLS.0))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(8.))
            .bg(Theme::bg_body())
            .border_1()
            .border_color(Theme::line_strong())
            // A press on the column is not a press on the page: no selection, cut or mark starts under it.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // The grip: drag the column anywhere over the page; twice, it goes home under 标注.
            .child(
                div()
                    .id("pdf-float-grip")
                    .flex()
                    .flex_none()
                    .justify_center()
                    .items_center()
                    .h(px(10.))
                    .rounded(px(4.))
                    .cursor(if held { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
                    .hover(|s| s.bg(Theme::hover()))
                    .child(div().w(px(14.)).h(px(2.)).rounded(px(1.)).bg(Theme::line_strong()))
                    .tooltip(ui::tip(t("拖动以移动，双击放回原处")))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.tools_press(event, cx);
                    })),
            )
            .child(tool("pdf-float-split", "columns-2", split != Split::Off, split_tip).on_click(self.on_menu(MenuKind::PdfSplit, cx)))
            .when(split != Split::Off && !facing, |d| d.child(if free {
                tool("pdf-float-split-free", "lock-open", true, "自由：拖动中间的分隔线调整两边宽度；点一下某一边，缩放只改这一边。点此改回固定").on_click(self.on(Cmd::PdfSplitFree(false), cx))
            } else {
                tool("pdf-float-split-free", "lock", false, "固定：两边一样宽，缩放一起变。点此改为自由：分隔线可以拖动，两边各自缩放").on_click(self.on(Cmd::PdfSplitFree(true), cx))
            }))
            .child(tool("pdf-float-cut", "scissors", cutting, if cutting { "取消截图" } else { "截图" }).on_click(self.on(Cmd::PdfCut, cx)))
            .child(tool("pdf-float-hand", "hand", pen == Tool::Hand, "拖动页面来移动，放大后看图更方便；随时也可以按住鼠标中键拖动").on_click(self.on(Cmd::PdfTool(Tool::Hand), cx)))
            .child(tool("pdf-float-box", "square", pen == Tool::Box, "在页面上拖出方框，框住图表或文字").on_click(self.on(Cmd::PdfTool(Tool::Box), cx)))
            .child(tool("pdf-float-note", "sticky-note", pen == Tool::Note, "点击页面任意位置添加便签").on_click(self.on(Cmd::PdfTool(Tool::Note), cx)))
            .child(tool("pdf-float-text", "type", pen == Tool::Text, "在页面上拖出文本框，直接在框里写字").on_click(self.on(Cmd::PdfTool(Tool::Text), cx)))
            .child(tool("pdf-float-read", "volume-2", aloud, if aloud { pause_tip } else { "从这一页起朗读" }).on_click(self.on(Cmd::ReadAloud, cx)))
            .child(tool("pdf-float-podcast", "headphones", podcast, if podcast { pause_tip } else { "播客：两位主持人聊这篇论文" }).on_click(self.on(Cmd::Podcast, cx)))
            .children(self.lib.as_ref().and_then(|lib| lib.files.iter().find(|f| f.id == file_id)).map(|f| f.paper_id.clone()).and_then(|paper| self.podcast_save_button("pdf-float-podcast-save", &paper, 28., cx)))
            .child(line())
            .child(tool("pdf-float-open", "link", false, "用系统应用打开").on_click(self.on(Cmd::OpenFile(file_id), cx)))
            .into_any_element()
    }
}
