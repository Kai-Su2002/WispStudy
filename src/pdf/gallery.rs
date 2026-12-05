//! 图片 (`Shows::Figures`): the figures of the file as a column of the reader, beside its pages as 导图 is, and
//! told to come and go the same way (the bar's mark, a view's label, 关闭这一栏). What it lists is what the viewer
//! read of its own file for its figures (`figure_places`, `figref::to_keep`): each caption's figure, on its page or
//! on the page next to it when the legend stands apart, and the large pieces no caption takes; no tables. Until
//! the file is read through it says so and fills in when it is.
//!
//! Each figure is a picture as large as the column allows, its number (没有图号 for one without) and its page. A
//! click on the picture brings the pages to the figure as 前往原位置 does, the place left kept for 返回刚才位置, and
//! the column stays, so the reader goes from figure to figure. Nothing is kept by looking: a figure's star, or
//! 全部收藏 in the head, hands figures to the owner (`PdfEvent::KeepFigures`), who keeps them in 图片库 as hand-cut
//! figures are kept; one the library holds already (`figure::same_piece` with a figure of the library cut from
//! this file, `KeptFigure`) shows a tick instead and is not kept again.
//!
//! The pictures are cut from the pages drawn off the main thread (`page_cuts`, page by page) at the screen's density
//! (`SHOWN_SCALE`), kept no larger than they are shown (`PICTURE_EDGE`), and never shown larger than their own pixels
//! give: a picture stretched over more of the screen's pixels than it has is soft, its text most of all. They are let go of once no view shows the column; only the rows in view are built in a frame
//! (`uniform_list`).
//!
//! 只看图片 (the expand mark at the end of the column's head) shows the same figures over the whole viewer, several
//! to a row, as 页面总览 shows the pages: a click on one brings the pages back at that figure, and the shrink mark in
//! the same place, or Esc, brings them back as they were. In the library's window that is the tab 图库 of the paper
//! (`Tab::Figures`, `figures_tab`), between PDF and 提问; beside the conversation it is the viewer's own.
//!
//! 反馈, for figures that came out wrong: each picture has a quiet mark to say what is wrong with it (`Wrong`: a box
//! too wide, one that cuts the figure short, no figure, the wrong number or legend), one reason a figure, kept as
//! long as the viewer is and written nowhere but into the report; marking keeps and changes nothing. A figure not
//! found at all is framed with 截图 → 标记, whose dashed frames go into the report as the person's own boxes, with
//! the figures of the library cut from this file that match none found (`figreport::own_boxes`). The head's 反馈
//! hands the owner what the report needs (`figure_report`, `PdfEvent::FigureReport`).

use super::*;
use wisp_core::figref::Keep;
use wisp_core::figreport::{Own, Wrong};

/// The longest edge a figure is shown at, in logical pixels, and so kept at, times the screen's density: past this
/// a wide column or 只看图片 leaves room round it rather than keep more of every figure.
const PICTURE_EDGE: f32 = 720.;
/// The most logical pixels to a point of the page a figure is shown at (150 % of the page): a figure of one column
/// is not blown up to the width of the column. Its page is drawn at this times the screen's density, at most
/// `DRAWN_MOST` pixels to the point.
const SHOWN_SCALE: f32 = 2.;
const DRAWN_MOST: f32 = 5.;
/// The room around a figure, the head's height, the height of the words under a picture.
const GAP: f32 = 12.;
const HEAD_H: f32 = 40.;
const WORDS_H: f32 = 42.;
/// The narrowest the column shows a legend's first line at: narrower, the number and page alone read better.
const LEGEND_MIN: f32 = 220.;
/// The narrowest a figure stands in 只看图片: as many to a row as are this wide.
const CARD_MIN: f32 = 260.;
/// What the head leaves free at its right for 标注's button (`annotation_panel`).
const ANNOTATIONS_W: f32 = 104.;

/// The column's state: the file's figures, their pictures, those handed over to keep.
pub(super) struct Gallery {
    /// The file's figures, once it is read through for them and the column has been shown.
    found: Option<Arc<Vec<Keep>>>,
    /// Their pictures as drawn, by place in `found`, each with the screen's density it was drawn for: `None` for one
    /// that could not be drawn.
    pictures: HashMap<usize, Option<(Arc<RenderImage>, f32)>>,
    /// A drawing is under way. `run` tells it apart from one started before the pictures were let go of.
    drawing: bool,
    run: u64,
    /// Figures handed to the owner to keep, not in the library yet.
    keeping: HashSet<usize>,
    scroll: UniformListScrollHandle,
    /// 只看图片: the figures over the whole viewer in place of the pages, and the rows they stand in there.
    only: bool,
    /// The owner shows them so on a tab of their own (图库): the other tabs are the way back, not a mark or Esc.
    tabbed: bool,
    grid: UniformListScrollHandle,
    /// What the person marked wrong, by place in `found`, and the figure whose menu of reasons is open.
    wrong: HashMap<usize, Wrong>,
    wrong_menu: Option<usize>,
}

/// What a report of the file's figures needs from the viewer (`PdfView::figure_report`); the owner reads the file.
pub(crate) struct ReportFrom {
    pub path: PathBuf,
    pub index: figref::Index,
    pub sizes: Vec<(f32, f32)>,
    pub shown: Vec<(Keep, Option<Wrong>)>,
    pub own: Vec<Own>,
}

impl Gallery {
    pub(super) fn new() -> Self {
        Gallery { found: None, pictures: HashMap::new(), drawing: false, run: 0, keeping: HashSet::new(), scroll: UniformListScrollHandle::new(), only: false, tabbed: false, grid: UniformListScrollHandle::new(), wrong: HashMap::new(), wrong_menu: None }
    }

    /// Every picture, to be let go of.
    pub(super) fn drain(&mut self) -> Vec<Arc<RenderImage>> {
        self.run += 1;
        self.drawing = false;
        self.pictures.drain().filter_map(|(_, picture)| picture.map(|(picture, _)| picture)).collect()
    }
}

/// A piece cut from a page as GPUI draws it (BGRA), for a screen of `density` device pixels to the logical one: its
/// longest edge `PICTURE_EDGE` logical pixels at most.
fn small(cut: image::RgbImage, density: f32) -> image::RgbaImage {
    let picture = image::DynamicImage::ImageRgb8(cut);
    let edge = (PICTURE_EDGE * density).round() as u32;
    let picture = if picture.width().max(picture.height()) > edge { picture.resize(edge, edge, image::imageops::FilterType::Lanczos3) } else { picture };
    let mut pixels = picture.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    pixels
}

impl PdfView {
    /// 图片 on the reader's bar, as `toggle_map` is 导图: a view shows the figures, it is closed; one or two views,
    /// the figures are a column more at the right; three views, nothing changes and `false` says so.
    pub fn toggle_figures(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = self.shown();
        if let Some(view) = shown.iter().position(|view| view.shows == Shows::Figures) {
            self.close_view(view, cx);
            return true;
        }
        if shown.len() >= 3 { return false }
        if shown.len() == 2 { self.stood = self.split }
        self.stand(if shown.len() == 2 { Split::Triple } else if self.width >= crate::facing::FACING_MIN { Split::Side } else { Split::Stacked }, cx);
        self.shows[shown.len()] = Shows::Figures;
        self.facing_auto = false;
        self.settle();
        self.want_gallery(cx);
        cx.notify();
        true
    }

    /// The column is on show: its figures once the file is read through, and their pictures drawn.
    pub(super) fn want_gallery(&mut self, cx: &mut Context<Self>) {
        if !self.figures_shown() && !self.gallery.only { return }
        if self.gallery.found.is_none() && self.figures_settled {
            let sizes = self.sizes.clone();
            self.gallery.found = Some(Arc::new(figref::to_keep(&self.figure_places, |page| sizes.get(page).copied().unwrap_or((595., 842.)), "", &[])));
        }
        self.draw_gallery(cx);
    }

    /// Draw the pictures not drawn yet, a page at a time in the file's order, off the main thread.
    fn draw_gallery(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.gallery.found.clone() else { return };
        if self.gallery.drawing { return }
        let mut pages: Vec<(usize, Vec<(usize, [f32; 4])>)> = vec![];
        for (at, keep) in found.iter().enumerate().filter(|(at, _)| !self.gallery.pictures.contains_key(at)) {
            match pages.iter_mut().find(|(page, _)| *page == keep.page) {
                Some((_, pieces)) => pieces.push((at, keep.bbox)),
                None => pages.push((keep.page, vec![(at, keep.bbox)])),
            }
        }
        if pages.is_empty() { return }
        self.gallery.drawing = true;
        // Drawn for the screen it is shown on: a picture of fewer pixels than it covers is soft.
        let (run, path, density) = (self.gallery.run, self.path.clone(), self.device_scale.max(1.));
        let scale = (SHOWN_SCALE * density).min(DRAWN_MOST);
        cx.spawn(async move |this, cx| {
            for (page, pieces) in pages {
                let (path, rects) = (path.clone(), pieces.iter().map(|(_, rect)| *rect).collect::<Vec<_>>());
                let drawn = cx.background_executor().spawn(async move { page_cuts(&path, page - 1, &rects, scale).into_iter().map(|cut| cut.map(|cut| small(cut, density))).collect::<Vec<_>>() }).await;
                let going = this.update(cx, |this, cx| {
                    // Let go of since: what was drawn is for nobody.
                    if this.gallery.run != run { return false }
                    for ((at, _), picture) in pieces.into_iter().zip(drawn) {
                        this.gallery.pictures.insert(at, picture.map(|picture| (Arc::new(RenderImage::new(vec![image::Frame::new(picture)])), density)));
                    }
                    cx.notify();
                    true
                });
                if !matches!(going, Ok(true)) { return }
            }
            let _ = this.update(cx, |this, _| if this.gallery.run == run { this.gallery.drawing = false });
        })
        .detach();
    }

    /// No view shows the column: its pictures go.
    pub(super) fn let_gallery_go(&mut self, cx: &mut Context<Self>) {
        if self.gallery.pictures.is_empty() && !self.gallery.drawing { return }
        for picture in self.gallery.drain() { cx.drop_image(picture, None) }
    }

    /// The n-th figure is marked wrong for this reason, or (`None`) no longer. Nothing is kept or changed: it is what the report will say.
    pub fn mark_wrong(&mut self, at: usize, wrong: Option<Wrong>, cx: &mut Context<Self>) {
        match wrong {
            Some(wrong) => { self.gallery.wrong.insert(at, wrong); }
            None => { self.gallery.wrong.remove(&at); }
        }
        self.gallery.wrong_menu = None;
        cx.notify();
    }

    /// The menu of reasons of the n-th figure, as a click on its mark opens it.
    pub fn open_wrong_menu(&mut self, at: usize, cx: &mut Context<Self>) {
        self.gallery.wrong_menu = Some(at);
        cx.notify();
    }

    /// What a report of the file's figures needs (`figreport`): its path, the index and pages read, what the gallery
    /// shows with what was marked wrong, and the person's own boxes (the dashed frames of 截图 → 标记, and figures of
    /// the library cut from this file that match none found). `None` until the file is read through.
    pub(crate) fn figure_report(&self) -> Option<ReportFrom> {
        if !self.figures_settled { return None }
        let found = match self.gallery.found.as_ref() {
            Some(found) => found.as_ref().clone(),
            None => figref::to_keep(&self.figure_places, |page| self.sizes.get(page).copied().unwrap_or((595., 842.)), "", &[]),
        };
        let shown = found.iter().enumerate().map(|(at, keep)| (Keep { held: self.gallery_held(keep), ..keep.clone() }, self.gallery.wrong.get(&at).copied())).collect();
        let marked: Vec<(usize, [f32; 4])> = self.annotations.iter().filter(|mark| mark.kind == Kind::Cut).map(|mark| (mark.page, self.rect_of(mark))).collect();
        let kept: Vec<(usize, [f32; 4])> = self.figures.iter().map(|figure| (figure.page, figure.rect)).collect();
        let own = wisp_core::figreport::own_boxes(&marked, &kept, &found);
        Some(ReportFrom { path: self.path.clone(), index: self.figure_places.clone(), sizes: self.sizes.clone(), shown, own })
    }

    /// Whether the library holds this figure already: a figure of it cut from this file, on its page, of nearly its box.
    fn gallery_held(&self, keep: &Keep) -> bool {
        self.figures.iter().any(|figure| figure.page == keep.page && wisp_core::figure::same_piece(figure.rect, keep.bbox))
    }

    /// The pages go to the n-th figure of the column, the place left kept to come back to.
    pub fn go_to_gallery(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(keep) = self.gallery.found.as_ref().and_then(|found| found.get(at)).cloned() else { return };
        self.go_to_spot(keep.page - 1, keep.bbox[1], keep.bbox[0], cx);
    }

    /// Hand the n-th figure, or (`None`) every figure the library does not hold yet, to the owner to keep.
    pub fn keep_from_gallery(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        let Some(found) = self.gallery.found.clone() else { return };
        let chosen: Vec<usize> = (0..found.len()).filter(|n| at.is_none_or(|at| at == *n) && !self.gallery.keeping.contains(n) && !self.gallery_held(&found[*n])).collect();
        if chosen.is_empty() { return }
        self.gallery.keeping.extend(chosen.iter().copied());
        cx.emit(PdfEvent::KeepFigures(chosen.iter().map(|n| found[*n].clone()).collect()));
        cx.notify();
    }

    /// The owner has kept what was handed over, or failed to: the figures held say so now (`set_figures`).
    pub fn gallery_kept(&mut self, cx: &mut Context<Self>) {
        self.gallery.keeping.clear();
        cx.notify();
    }

    /// 只看图片: the figures over the whole viewer, several to a row, in place of the pages, or the pages again. A
    /// click on one goes back to the pages, at that figure.
    pub fn figures_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.gallery.only == on { return }
        self.gallery.only = on;
        if on {
            self.overview = false;
            self.want_gallery(cx);
        } else if !self.figures_shown() {
            self.let_gallery_go(cx);
        }
        cx.notify();
    }

    /// The same by a click in the viewer: the owner hears of it.
    pub fn choose_figures_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.figures_only(on, cx);
        cx.emit(PdfEvent::FiguresOnly(on));
    }

    /// The owner's tab 图库 is on show, or no longer.
    pub fn figures_tab(&mut self, on: bool, cx: &mut Context<Self>) {
        self.gallery.tabbed = on;
        self.figures_only(on, cx);
    }

    pub fn figures_tabbed(&self) -> bool {
        self.gallery.tabbed
    }

    pub fn figures_only_open(&self) -> bool {
        self.gallery.only
    }

    /// The head of the column, and of 只看图片 (`only`): what was found, 全部收藏, and at its end the way between the two.
    /// In the column it starts `label_room` from its left edge, clear of the view's label.
    fn gallery_head(&self, only: bool, label_room: f32, cx: &mut Context<Self>) -> Div {
        let found = self.gallery.found.clone();
        let held = found.as_ref().map_or(0, |found| found.iter().filter(|keep| self.gallery_held(keep)).count());
        let keeping = !self.gallery.keeping.is_empty();
        // In the column: after the view's label at the left, and clear of 标注's button over the viewer's top right corner.
        let head = div().flex().flex_none().items_center().gap(px(8.)).h(px(HEAD_H)).text_size(text_px(12.)).text_color(Theme::text_tertiary());
        let head = if only { head.px(px(GAP + 8.)) } else { head.pl(px(label_room)).pr(px(ANNOTATIONS_W)) };
        let head = match found.as_ref() {
            // Still read: not an empty column, as if the paper had none.
            None => head.child(ui::spinner(if only { "pdf-gallery-only-reading" } else { "pdf-gallery-reading" }, 12., Theme::text_tertiary())).child(div().min_w_0().truncate().child(t("正在读这篇 PDF 里的图…"))),
            Some(found) if found.is_empty() => head,
            Some(found) => {
                let said = if held == found.len() { tf!("{} 张图，都已在图片库", "{} figures, all in the figure library", found.len()) } else if held > 0 { tf!("{} 张图，{held} 张已在图片库", "{} figures, {held} in the figure library", found.len()) } else { tf!("{} 张图", "{} figures", found.len()) };
                let all = (held < found.len()).then(|| {
                    let button = ui::ghost_button(if only { "pdf-gallery-only-keep-all" } else { "pdf-gallery-keep-all" }, None, Some(t("全部收藏").into())).flex_none().h(text_px(24.)).px(px(6.)).gap(px(4.)).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(t("把还不在图片库里的图都收藏进去")));
                    if keeping { button.child(ui::spinner(if only { "pdf-gallery-only-keeping" } else { "pdf-gallery-keeping" }, 12., Theme::accent())) } else { button.on_click(cx.listener(|this, _, _, cx| this.keep_from_gallery(None, cx))) }
                });
                head.child(div().flex_shrink().min_w_0().truncate().child(said)).children(all)
            }
        };
        // 反馈: quiet while nothing is marked; with marks it says how many, and is the same one click.
        let marked = self.gallery.wrong.len();
        let report = (found.is_some() && self.figures_settled).then(|| {
            let about = t("提取得不对？生成反馈文件：这篇 PDF 和找到的每张图的位置打成一个文件，可以附在 GitHub 的 issue 里。文件里有整篇 PDF，能不能公开发由你判断。漏掉的图先用「截图」→「标记」框出来，也会写进去。");
            let tip = if marked > 0 { format!("{}\n{about}", tf!("已标 {marked} 张不对。", "{marked} marked wrong.")) } else { about.to_string() };
            let button = ui::ghost_button(if only { "pdf-gallery-only-report" } else { "pdf-gallery-report" }, None, None).flex_none().h(text_px(24.)).min_w(px(24.)).px(px(if marked > 0 { 5. } else { 0. })).gap(px(3.)).text_size(text_px(12.)).tooltip(ui::tip(tip));
            // Marked, it says how many by the mark the figures carry; the words are in its tooltip, the head being narrow.
            let button = if marked > 0 { button.text_color(Theme::warning()).child(ui::icon("triangle-alert", 13., Theme::warning())).child(marked.to_string()) } else { button.child(ui::icon("triangle-alert", 14., Theme::text_tertiary())) };
            button.on_click(cx.listener(|_, _, _, cx| cx.emit(PdfEvent::FigureReport)))
        });
        // 只看图片 and back are one pair in one place (design.md, 操作直觉 24): the figures over the whole viewer, the pages again.
        let (id, icon, tip) = if only { ("pdf-gallery-pages", "shrink", t("回到页面（Esc）")) } else { ("pdf-gallery-only", "expand", t("只看图片：图片铺满阅读区，点一张回到页面上的它")) };
        let way = (!(only && self.gallery.tabbed)).then(|| ui::ghost_button(id, None, None).flex_none().size(px(24.)).child(ui::icon(icon, 14., Theme::text_secondary())).tooltip(ui::tip(tip)).on_click(cx.listener(move |this, _, _, cx| this.choose_figures_only(!only, cx))));
        head.child(div().flex_1()).children(report).children(way)
    }

    /// What stands under the head when there is no list: a file with no figures says so.
    fn gallery_empty(&self) -> Option<AnyElement> {
        self.gallery.found.as_ref().filter(|found| found.is_empty()).map(|_| div().px(px(GAP + 8.)).py(px(8.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(t("这篇 PDF 里没有找到图。要收藏某一块，用「截图」框出来。")).into_any_element())
    }

    /// The column: its head, then the figures one under another, the rows in view built.
    pub(super) fn gallery_view(&mut self, label_room: f32, cx: &mut Context<Self>) -> AnyElement {
        let (width, height) = self.pane_size();
        let head = self.gallery_head(false, label_room, cx);
        let count = self.gallery.found.as_ref().map_or(0, |found| found.len());
        let body = if count == 0 { self.gallery_empty() } else {
            let inner = (width - 2. * GAP - crate::scrollbar::STRIP).max(40.);
            let tall = (inner * 0.75).min(height - HEAD_H - WORDS_H - 3. * GAP).max(80.);
            let list = uniform_list("pdf-gallery", count, cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|at| Some(div().w_full().h(px(GAP + tall + 6. + WORDS_H)).pt(px(GAP)).px(px(GAP)).child(this.gallery_card(at, (inner, tall), false, cx)?).into_any_element())).collect::<Vec<_>>()
            })).track_scroll(self.gallery.scroll.clone()).size_full();
            Some(div().relative().flex_1().min_h_0().child(list).child(crate::scrollbar::scrollbar("pdf-gallery-bar", self.gallery.scroll.clone())).into_any_element())
        };
        // A press here is the column's: nothing on the pages under it starts.
        div().size_full().flex().flex_col().bg(Theme::bg_sunken()).occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(head).children(body).into_any_element()
    }

    /// 只看图片 over the whole viewer: the head, then the figures in rows of as many as the width has room for.
    pub(super) fn gallery_layer(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.gallery.only { return None }
        let head = self.gallery_head(true, 0., cx);
        let count = self.gallery.found.as_ref().map_or(0, |found| found.len());
        // The first frame of a viewer does not know its height yet: figures sized by it would be small, and jump.
        let body = if count == 0 { self.gallery_empty() } else if self.height <= 0. { None } else {
            let room = (self.width - 2. * GAP - crate::scrollbar::STRIP).max(40.);
            let columns = (((room + GAP) / (CARD_MIN + GAP)).floor() as usize).clamp(1, count);
            let cell = (room - GAP * (columns - 1) as f32) / columns as f32;
            let tall = (cell * 0.8).min(self.height - HEAD_H - WORDS_H - 3. * GAP).max(80.);
            let list = uniform_list("pdf-gallery-only", count.div_ceil(columns), cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.map(|row| {
                    let cards: Vec<Stateful<Div>> = (row * columns..((row + 1) * columns).min(count)).filter_map(|at| this.gallery_card(at, (cell, tall), true, cx)).collect();
                    div().w_full().h(px(GAP + tall + 6. + WORDS_H)).pt(px(GAP)).px(px(GAP)).flex().gap(px(GAP)).children(cards).into_any_element()
                }).collect::<Vec<_>>()
            })).track_scroll(self.gallery.grid.clone()).size_full();
            Some(div().relative().flex_1().min_h_0().child(list).child(crate::scrollbar::scrollbar("pdf-gallery-only-bar", self.gallery.grid.clone())).into_any_element())
        };
        // It takes the viewer's presses and its wheel, as 页面总览 does: nothing of the pages under it is selected or scrolled meanwhile.
        Some(div().absolute().top_0().left_0().size_full().flex().flex_col().bg(Theme::bg_sunken()).occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(head).children(body))
    }

    /// A figure: its picture in a box `room` (width, height) large, as large as the box allows, with its number, page,
    /// the legend's first line where there is room for it, and its star or tick. A click on the picture goes to the
    /// figure on its page; from 只看图片 (`only`) the pages come back for it.
    fn gallery_card(&mut self, at: usize, (inner, tall): (f32, f32), only: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let keep = self.gallery.found.as_ref()?.get(at)?.clone();
        let held = self.gallery_held(&keep);
        let id = |name: &'static str| ElementId::from((if only { SharedString::from(format!("{name}-only")) } else { SharedString::from(name) }, at));
        let picture = match self.gallery.pictures.get(&at) {
            Some(Some((image, density))) => {
                // Its own size on the screen: a pixel of the picture to a pixel of the screen.
                let (w, h) = (image.size(0).width.0 as f32 / density, image.size(0).height.0 as f32 / density);
                // As large as the room allows, whichever way the figure runs, and no larger than its own size.
                let scale = (inner / w.max(1.)).min(tall / h.max(1.)).min(1.);
                div().bg(gpui::white()).shadow(crate::theme::shadow_card()).child(img(image.clone()).w(px(w * scale)).h(px(h * scale))).into_any_element()
            }
            Some(None) => ui::icon("image-broken", 24., Theme::text_placeholder()).into_any_element(),
            None => ui::spinner(id("pdf-gallery-drawing"), 14., Theme::text_tertiary()).into_any_element(),
        };
        let label = if keep.label.is_empty() { t("没有图号").to_string() } else { keep.label.clone() };
        let legend = keep.legend.lines().map(str::trim).find(|line| !line.is_empty()).filter(|_| inner >= LEGEND_MIN).map(ui::one_line);
        let mark = if held {
            div().id(id("pdf-gallery-held")).flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::icon("check", 14., Theme::success())).tooltip(ui::tip(t("已在图片库"))).into_any_element()
        } else if self.gallery.keeping.contains(&at) {
            div().flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::spinner(id("pdf-gallery-keeping"), 12., Theme::accent())).into_any_element()
        } else {
            ui::ghost_button(id("pdf-gallery-keep"), None, None).flex_none().size(px(24.)).child(ui::icon("star", 14., Theme::text_secondary())).tooltip(ui::tip(t("收藏到图片库"))).on_click(cx.listener(move |this, _, _, cx| this.keep_from_gallery(Some(at), cx))).into_any_element()
        };
        let page = keep.page;
        let wrong = self.gallery.wrong.get(&at).copied();
        // What is wrong with it: quiet until marked, then the reason in the warning colour; a click has the reasons.
        let open = self.gallery.wrong_menu == Some(at) && self.gallery.only == only;
        let menu = open.then(|| {
            let rows = Wrong::ALL.into_iter().map(|reason| ui::menu_row(id(match reason { Wrong::TooWide => "pdf-gallery-too-wide", Wrong::CutShort => "pdf-gallery-cut-short", Wrong::NotAFigure => "pdf-gallery-not-figure", Wrong::WrongCaption => "pdf-gallery-wrong-caption" }), t(reason.label()), wrong == Some(reason), None).on_click(cx.listener(move |this, _, _, cx| this.mark_wrong(at, Some(reason), cx))).into_any_element());
            let clear = wrong.is_some().then(|| ui::menu_row(id("pdf-gallery-not-wrong"), t("取消标记"), false, None).on_click(cx.listener(move |this, _, _, cx| this.mark_wrong(at, None, cx))).into_any_element());
            deferred(anchored().anchor(Corner::TopRight).snap_to_window_with_margin(px(8.)).child(
                ui::popover().id(id("pdf-gallery-wrong-menu")).w(px(224.)).p(px(5.)).mt(px(26.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| if this.gallery.wrong_menu.take().is_some() { cx.notify() }))
                    .child(div().px(px(8.)).py(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("这张哪里不对？只写进反馈文件")))
                    .children(rows)
                    .children(clear),
            )).with_priority(2)
        });
        let flag = div().relative().flex_none().child(
            ui::ghost_button(id("pdf-gallery-wrong"), None, None).size(px(24.)).child(ui::icon("triangle-alert", 13., if wrong.is_some() { Theme::warning() } else { Theme::text_placeholder() }))
                .tooltip(ui::tip(match wrong { Some(reason) => tf!("标为不对：{}。点一下改或取消", "Marked wrong: {}. Click to change or clear", t(reason.label())), None => t("这张提取得不对？标出来，写进反馈文件").to_string() }))
                .on_click(cx.listener(move |this, _, _, cx| if this.gallery.wrong_menu == Some(at) { this.gallery.wrong_menu = None; cx.notify() } else { this.open_wrong_menu(at, cx) })),
        ).children(menu);
        Some(
            div()
                .id(id("pdf-gallery-card"))
                .flex()
                .flex_col()
                .flex_none()
                .w(px(inner))
                .child(
                    div()
                        .id(id("pdf-gallery-picture"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .w(px(inner))
                        .h(px(tall))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::hover()))
                        .tooltip(ui::tip(tf!("前往第 {page} 页的这张图", "Go to this figure on page {page}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if only { this.choose_figures_only(false, cx) }
                            this.go_to_gallery(at, cx);
                            cx.emit(PdfEvent::Worked);
                        }))
                        .child(picture),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(inner))
                        .pt(px(6.))
                        .gap(px(6.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(if keep.label.is_empty() { Theme::text_tertiary() } else { Theme::text() }).child(label)).child(div().flex_none().text_color(Theme::text_tertiary()).child(tf!("第 {page} 页", "Page {page}"))).children(wrong.map(|reason| div().min_w_0().truncate().text_color(Theme::warning()).child(t(reason.label())))))
                                .children(legend.map(|legend| div().w_full().truncate().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(legend))),
                        )
                        .child(flag)
                        .child(mark),
                ),
        )
    }
}
