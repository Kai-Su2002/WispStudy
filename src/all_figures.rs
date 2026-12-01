//! 一键提取: every figure of the PDF on show into 图片库 at once, after the
//! person has looked the list over. The entrance is in the PDF view's tools,
//! beside 截图, which cuts one piece by hand.
//!
//! What is listed is what the viewer read of its file for its figures
//! (`PdfView::figures_read`, `figref::to_keep`): each caption's figure, on its
//! own page or on the one next to it when the legend stands apart, and the
//! large pieces no caption takes, with the number and legend the page gives.
//! No tables. Until the viewer has read the file through, the dialog says so
//! and fills in when it has (`PdfEvent::FiguresRead`). Each figure is drawn as
//! a figure for a question is (`pdf::page_pieces`), page by page off the main
//! thread, and is listed ticked; a figure the library holds already (the same
//! file, page and nearly the same box, `figure::holding`) is listed as held
//! and cannot be ticked. Confirming keeps the ticked ones as hand-cut figures
//! are kept, with their paper, file, page and box, so that both are the same
//! thing afterwards.

use crate::app::{Cmd, Library, Modal, Workspace};
use crate::extract::tick_box;
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use std::sync::Arc;
use wisp_core::figref::{self, Keep};
use wisp_core::figure::{self, Figure};

/// The longest edge of a row's picture, in pixels: twice what the row shows, for a screen of two pixels to the point.
const THUMB_EDGE: u32 = 240;
/// The room a row's picture is drawn in.
const THUMB_W: f32 = 112.;
const THUMB_H: f32 = 84.;

/// What the dialog does.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// List the figures of the PDF on show.
    Open,
    /// Tick a figure, or take its tick away.
    Tick(usize),
}

/// The dialog's state, kept in the library it was opened in (`Library::all_figures`).
pub struct Harvest {
    pub paper_id: String,
    pub resource_id: String,
    path: PathBuf,
    /// The figures found, once the file has been read through for them; `None` while it is read.
    rows: Option<Vec<Row>>,
    /// Told apart from a dialog opened before: what is drawn for that one is not this one's.
    run: u64,
}

/// A figure listed: where it is and what the page says of it, whether it is to be kept, and its picture.
pub struct Row {
    keep: Keep,
    ticked: bool,
    picture: Picture,
}

pub enum Picture {
    Waiting,
    /// The PNG to keep, and the small picture the row shows.
    Drawn(Arc<Vec<u8>>, Arc<RenderImage>),
    Broken,
}

impl Harvest {
    /// The figures to keep: those ticked, each with its picture once it is drawn.
    fn chosen(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().flatten().filter(|row| row.ticked && !row.keep.held)
    }

    /// Whether every figure ticked has its picture: until then nothing can be kept.
    fn drawn(&self) -> bool {
        self.chosen().all(|row| !matches!(row.picture, Picture::Waiting))
    }

    /// The small pictures the rows show, to be let go of with the dialog.
    fn thumbs(self) -> Vec<Arc<RenderImage>> {
        self.rows.into_iter().flatten().filter_map(|row| match row.picture { Picture::Drawn(_, thumb) => Some(thumb), _ => None }).collect()
    }
}

impl Workspace {
    pub(crate) fn run_all_figures(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Open => self.open_all_figures(cx),
            Do::Tick(at) => {
                if let Some(row) = self.lib.as_mut().and_then(|lib| lib.all_figures.as_mut()).and_then(|harvest| harvest.rows.as_mut()?.get_mut(at)).filter(|row| !row.keep.held) { row.ticked = !row.ticked }
                cx.notify();
            }
        }
    }

    /// The dialog for the PDF on show: filled at once when its viewer has read the file through for its figures,
    /// else when it has (`all_figures_read`).
    fn open_all_figures(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
        let (paper_id, resource_id, path, read) = {
            let view = view.read(cx);
            (view.paper_id().to_string(), view.resource_id().to_string(), view.path().to_path_buf(), view.figures_read().map(|(index, sizes)| (index.clone(), sizes.to_vec())))
        };
        let Some(lib) = self.lib.as_mut() else { return };
        let run = lib.all_figures.as_ref().map_or(0, |harvest| harvest.run + 1);
        // One opened before and not let go of yet: its pictures go now.
        if let Some(old) = lib.all_figures.take() { for thumb in old.thumbs() { cx.drop_image(thumb, None) } }
        lib.all_figures = Some(Harvest { paper_id, resource_id, path, rows: None, run });
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        self.modal = Some(Modal::AllFigures);
        if let Some((index, sizes)) = read { self.fill_all_figures(&index, &sizes, cx) }
        cx.notify();
    }

    /// A viewer has read its file through for its figures: the dialog waiting for them fills in.
    pub(crate) fn all_figures_read(&mut self, view: &Entity<crate::pdf::PdfView>, cx: &mut Context<Self>) {
        let waiting = self.lib.as_ref().and_then(|lib| lib.all_figures.as_ref()).is_some_and(|harvest| harvest.rows.is_none() && harvest.resource_id == view.read(cx).resource_id());
        if !waiting || !matches!(self.modal, Some(Modal::AllFigures)) { return }
        let Some((index, sizes)) = view.read(cx).figures_read().map(|(index, sizes)| (index.clone(), sizes.to_vec())) else { return };
        self.fill_all_figures(&index, &sizes, cx);
    }

    /// List what the file shows, the figures the library holds already marked so, and draw their pictures, a page at a time.
    fn fill_all_figures(&mut self, index: &figref::Index, sizes: &[(f32, f32)], cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(harvest) = lib.all_figures.as_mut() else { return };
        let found = figref::to_keep(index, |page| sizes.get(page).copied().unwrap_or((595., 842.)), &harvest.resource_id, &lib.gallery.items);
        harvest.rows = Some(found.into_iter().map(|keep| Row { ticked: !keep.held, keep, picture: Picture::Waiting }).collect());
        let (library, run, path) = (lib.info.id.clone(), harvest.run, harvest.path.clone());
        // Each page once, in the file's order, with the rows of its figures.
        let mut pages: Vec<(usize, Vec<usize>)> = vec![];
        for (at, row) in harvest.rows.iter().flatten().enumerate() {
            match pages.iter_mut().find(|(page, _)| *page == row.keep.page) {
                Some((_, rows)) => rows.push(at),
                None => pages.push((row.keep.page, vec![at])),
            }
        }
        let rects: Vec<Vec<[f32; 4]>> = pages.iter().map(|(_, rows)| rows.iter().filter_map(|at| harvest.rows.as_ref()?.get(*at).map(|row| row.keep.bbox)).collect()).collect();
        cx.spawn(async move |this, cx| {
            for ((page, rows), rects) in pages.into_iter().zip(rects) {
                let path = path.clone();
                let drawn = cx.background_executor().spawn(async move {
                    crate::pdf::page_pieces(&path, page - 1, &rects).into_iter().map(|png| png.and_then(|png| Some((crate::figures::pixels(&png, THUMB_EDGE)?, png)))).collect::<Vec<_>>()
                }).await;
                let going = this.update(cx, |this, cx| {
                    // Left, or another dialog by now: what was drawn is for nobody.
                    let Some(harvest) = this.lib.as_mut().filter(|lib| lib.info.id == library).and_then(|lib| lib.all_figures.as_mut()).filter(|harvest| harvest.run == run) else { return false };
                    let Some(listed) = harvest.rows.as_mut() else { return false };
                    for (at, picture) in rows.into_iter().zip(drawn) {
                        let Some(row) = listed.get_mut(at) else { continue };
                        row.picture = match picture {
                            Some((thumb, png)) => Picture::Drawn(Arc::new(png), Arc::new(RenderImage::new(vec![image::Frame::new(thumb)]))),
                            None => Picture::Broken,
                        };
                    }
                    cx.notify();
                    true
                });
                if !matches!(going, Ok(true)) { return }
            }
        })
        .detach();
    }

    /// Before the dialogs are drawn: the pictures of the dialog put away, however it was, are let go of.
    pub(crate) fn tend_all_figures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.modal, Some(Modal::AllFigures)) { return }
        let Some(harvest) = self.lib.as_mut().and_then(|lib| lib.all_figures.take()) else { return };
        for thumb in harvest.thumbs() { cx.drop_image(thumb, Some(window)) }
    }

    /// Keep the figures ticked, each as a figure cut by hand is kept, and say how many were kept and how many the
    /// library held already. One kept meanwhile (by hand, or by this dialog opened twice) is not kept again.
    pub(crate) fn keep_all_figures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(harvest) = self.lib.as_ref().and_then(|lib| lib.all_figures.as_ref()) else { return };
        if harvest.rows.is_none() || !harvest.drawn() { return }
        let (paper_id, resource_id) = (harvest.paper_id.clone(), harvest.resource_id.clone());
        let chosen: Vec<(Keep, Arc<Vec<u8>>)> = harvest.chosen().filter_map(|row| match &row.picture { Picture::Drawn(png, _) => Some((row.keep.clone(), png.clone())), _ => None }).collect();
        let mut held = harvest.rows.iter().flatten().filter(|row| row.keep.held).count();
        if chosen.is_empty() { return }
        let mut kept = 0;
        let done = self.change(cx, |lib: &mut Library| {
            let mut figures = lib.store.list_figures()?;
            for (keep, png) in &chosen {
                if figure::holding(&figures, &resource_id, keep.page, keep.bbox).is_some() {
                    held += 1;
                    continue;
                }
                let mut figure = Figure { paper_id: paper_id.clone(), resource_id: resource_id.clone(), page: keep.page, bbox: Some(keep.bbox), label: keep.label.clone(), legend: keep.legend.clone(), ..Default::default() };
                lib.store.add_figure(&mut figure, png)?;
                figures.push(figure);
                kept += 1;
            }
            Ok(())
        });
        if !done { return }
        self.run(Cmd::CloseModal, window, cx);
        let said = if held > 0 { tf!("已收藏 {kept} 张图到图片库，{held} 张已在图片库里，没有再收。", "Kept {kept} figures in the figure library; {held} were there already and were skipped.") } else { tf!("已收藏 {kept} 张图到图片库。", "Kept {kept} figures in the figure library.") };
        self.say(said, cx);
    }

    pub(crate) fn render_all_figures_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let harvest = lib.all_figures.as_ref()?;
        let body = div().id("modal-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(2.)).px(px(12.)).py(px(8.));
        let note = |text: String| div().px(px(8.)).py(px(6.)).text_color(Theme::text_secondary()).line_height(text_px(21.)).child(text);
        let (body, count) = match harvest.rows.as_ref() {
            // Still read: not an empty list, as if the paper had none.
            None => (
                body.child(div().flex().items_center().gap(px(8.)).px(px(8.)).py(px(18.)).text_color(Theme::text_secondary()).child(ui::spinner("all-figures-reading", 14., Theme::text_tertiary())).child(t("正在读这篇 PDF 里的图，读完整篇就列出来…"))),
                String::new(),
            ),
            Some(rows) if rows.is_empty() => (body.child(note(t("这篇 PDF 里没有找到图。要收藏某一块，用「截图」框出来。").to_string())), String::new()),
            Some(rows) => {
                let chosen = harvest.chosen().count();
                let held = rows.iter().filter(|row| row.keep.held).count();
                let waiting = rows.iter().filter(|row| matches!(row.picture, Picture::Waiting)).count();
                let mut count = if held == rows.len() { tf!("这 {} 张图都已在图片库里。", "All {} figures are in the figure library already.", rows.len()) } else { tf!("找到 {} 张图，勾选了 {chosen} 张", "{} figures found, {chosen} ticked", rows.len()) };
                if held > 0 && held < rows.len() { count.push_str(&tf!("，{held} 张已在图片库里", "; {held} already in the library")) }
                if waiting > 0 { count.push_str(&tf!("，正在准备图片 {}/{}", " · preparing pictures {}/{}", rows.len() - waiting, rows.len())) }
                (body.children(rows.iter().enumerate().map(|(at, row)| self.render_all_figures_row(at, row, cx))), count)
            }
        };
        let chosen = harvest.chosen().count();
        let able = harvest.rows.is_some() && chosen > 0 && harvest.drawn();
        let confirm = if chosen > 0 { tf!("收藏 {chosen} 张到图片库", "Keep {chosen} in the figure library") } else { t("收藏到图片库").to_string() };
        Some(
            ui::dialog(640.)
                .h(px(620.))
                .child(ui::dialog_title(t("提取这篇的全部图片")))
                .child(div().px(px(20.)).pb(px(4.)).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(t("按页面上的图号和图注收藏到图片库，不要的取消勾选。已在图片库里的不再收藏；表格不在其中。")))
                .child(body)
                .child(ui::error_line(&self.modal_error))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .px(px(20.))
                        .py(px(14.))
                        .child(div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(count))
                        .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                        .child(ui::primary_button("modal-ok", confirm).when(!able, |d| d.opacity(0.4)).when(able, |d| d.on_click(self.on(Cmd::SubmitModal, cx)))),
                ),
        )
    }

    /// A figure listed: its tick, its picture, its number and the first line of its legend, its page.
    fn render_all_figures_row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let held = row.keep.held;
        let picture = match &row.picture {
            Picture::Drawn(_, thumb) => {
                let (w, h) = crate::figures::fit((thumb.size(0).width.0 as f32 / 2., thumb.size(0).height.0 as f32 / 2.), (THUMB_W, THUMB_H));
                img(thumb.clone()).w(px(w)).h(px(h)).into_any_element()
            }
            Picture::Waiting => ui::spinner(("all-figures-drawing", at), 14., Theme::text_tertiary()).into_any_element(),
            Picture::Broken => ui::icon("image-broken", 20., Theme::text_placeholder()).into_any_element(),
        };
        let first = row.keep.legend.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
        let label = if row.keep.label.is_empty() { t("没有图号").to_string() } else { row.keep.label.clone() };
        div()
            .id(("all-figures-row", at))
            .flex()
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .when(!held, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(self.on(Cmd::AllFigures(Do::Tick(at)), cx)))
            .child(tick_box(row.ticked && !held, !held))
            .child(div().flex().flex_none().items_center().justify_center().w(px(THUMB_W)).h(px(THUMB_H)).rounded(px(4.)).bg(Theme::bg_sunken()).overflow_hidden().when(held, |d| d.opacity(0.5)).child(picture))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(div().flex().items_center().gap(px(8.)).child(div().flex_none().font_weight(FontWeight::MEDIUM).when(row.keep.label.is_empty(), |d| d.text_color(Theme::text_tertiary())).child(label)).when(held, |d| d.child(ui::chip(t("已在图片库"), Theme::text_secondary(), Theme::bg_sunken()))))
                    .when(!first.is_empty(), |d| d.child(div().w_full().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::one_line(first)).truncate()))
                    .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("第 {} 页", "Page {}", row.keep.page))),
            )
            .into_any_element()
    }
}
