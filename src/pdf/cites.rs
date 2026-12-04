//! The numbers a paper's text cites its reference list by (`wisp_core::citeref`): a click on one shows what it cites by
//! the number, as the paper's own list writes it. A row of the card goes to its entry in the list, and the place left is
//! kept to come back to, as 前往原位置 of a figure keeps it; at the row's end the library's side of it, as in 参考文献
//! (`references.rs`): a tick that opens the paper when the library has it, a 「+」 that takes it in when not. Only the
//! owner knows the library: it is asked when the card opens (`PdfEvent::Cites`) and answers with `hold_cited`.

use super::links::lines_in;
use super::*;
use wisp_core::citeref::{Place, Selected};
use wisp_core::reflist::Entry;

/// What the library has of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    No,
    /// It is being taken in.
    Working,
    Yes,
}

/// The card of a citation clicked, by its number.
#[derive(Clone)]
pub(super) struct CiteCard {
    /// The 0-based page it stands on, and the box of its line clicked in that page's points.
    page: usize,
    anchor: [f32; 4],
    /// Each number cited, with the place of its entry in the list; none for an entry that could not be cut out of it.
    cited: Vec<(u32, Option<usize>)>,
    /// The number the pointer was on.
    on: Option<u32>,
    /// What the library has of each, once the owner said.
    held: Vec<Option<Held>>,
    scroll: ScrollHandle,
}

/// How wide the card is, and how tall it is at most.
const CITE_W: f32 = 460.;
const CITE_TALL: f32 = 420.;
/// The most lines of an entry that are shown.
const ENTRY_LINES: usize = 7;
/// The room round a number that takes a click for it, in points: a raised one is four points high.
const REACH: f32 = 1.5;

impl PdfView {
    /// The places of a 0-based page that cite.
    fn cites_on(&self, page: usize) -> &[Place] {
        let places = &self.cited.places;
        &places[places.partition_point(|place| place.page < page)..places.partition_point(|place| place.page <= page)]
    }

    /// Whether a citation of a 0-based page stands over the middle of a box: a publisher's own link on the number, which
    /// the card takes the place of.
    pub(super) fn cite_over(&self, page: usize, b: &[f32; 4]) -> bool {
        let (x, y) = ((b[0] + b[2]) / 2., (b[1] + b[3]) / 2.);
        self.cite_under(page, x, y).is_some()
    }

    fn cite_under(&self, page: usize, x: f32, y: f32) -> Option<(&Place, [f32; 4])> {
        self.cites_on(page).iter().find_map(|place| Some((place, *place.boxes.iter().find(|b| x >= b[0] - REACH && x <= b[2] + REACH && y >= b[1] - REACH && y <= b[3] + REACH)?)))
    }

    /// Unseen boxes over the citations of a page in a view, as over a figure's number: the pointer's hand, and a line of
    /// the accent under the one hovered.
    pub(super) fn cite_boxes(&self, page: usize, scale: f32) -> Vec<Div> {
        self.cites_on(page).iter().flat_map(|place| place.boxes.iter()).map(|b| self.shown_rect(page, [b[0] - REACH, b[1] - REACH, b[2] + REACH, b[3]])).map(|b| div().absolute().left(px(b[0] * scale)).top(px(b[1] * scale)).w(px((b[2] - b[0]) * scale)).h(px((b[3] - b[1]) * scale + 1.)).cursor_pointer().border_b_1().border_color(gpui::transparent_black()).hover(|s| s.border_color(Theme::accent()))).collect()
    }

    /// The citation under a point of a 0-based page, as the card a click on it shows.
    pub(super) fn cite_at(&self, page: usize, x: f32, y: f32) -> Option<CiteCard> {
        let (place, anchor) = self.cite_under(page, x, y)?;
        let cited: Vec<(u32, Option<usize>)> = place.numbers.iter().map(|number| (*number, self.cited.entry(*number))).collect();
        Some(CiteCard { page, anchor, on: place.nearest(x, y), held: vec![None; cited.len()], cited, scroll: ScrollHandle::new() })
    }

    /// What the selected text cites, and the 1-based page it begins on; `None` when it cites nothing, the file is not read
    /// through yet, or the glyphs of a page of it are not at hand.
    fn selected_cites(&self) -> Option<(usize, Selected)> {
        let selection = self.selection?;
        if self.cited.entries.is_empty() { return None }
        let runs = self.selection_runs(selection);
        if runs.len() != selection.pages().count() { return None }
        let pages: Vec<(usize, &[Mark], Vec<std::ops::Range<usize>>)> = runs.into_iter().map(|(page, runs)| Some((page, self.marks.get(&page)?.as_slice(), runs))).collect::<Option<_>>()?;
        Some((selection.ends().0.0 + 1, self.cited.selected(&pages)?))
    }

    /// Whether the selection cites something, worked out when either changed: the bar over it is drawn in every frame.
    pub(super) fn selection_cites(&self) -> bool {
        let Some(selection) = self.selection else { return false };
        let of = (selection, self.cited.places.len(), self.cited.entries.len());
        if let Some((known, cites)) = self.cites_picked.get() && known == of { return cites }
        let cites = self.selected_cites().is_some();
        self.cites_picked.set(Some((of, cites)));
        cites
    }

    /// 引文核查: what is selected is handed to the owner with the entries it cites, and let go of.
    pub fn check_cites(&mut self, cx: &mut Context<Self>) {
        let Some((page, selected)) = self.selected_cites() else { return };
        let entries = selected.cited.iter().map(|(_, at)| at.and_then(|at| self.cited.entries.get(at).cloned())).collect();
        self.selection = None;
        cx.emit(PdfEvent::CheckCites { page, selected, entries });
        cx.notify();
    }

    /// Show the card, and ask the owner what the library has of what it lists.
    pub(super) fn show_cites(&mut self, card: CiteCard, cx: &mut Context<Self>) {
        // Of a long run, the one clicked is in sight.
        if let Some(at) = card.cited.iter().position(|(number, _)| Some(*number) == card.on) { card.scroll.scroll_to_item(at) }
        self.cite_card = Some(card);
        cx.emit(PdfEvent::Cites);
        cx.notify();
    }

    /// The card of the n-th citation (from 0) of a 0-based page, as a click on it shows (the debug step `pdfcite`); false
    /// when the page has no such place, or the file is not read through yet.
    pub(crate) fn open_cite_card(&mut self, page: usize, n: usize, cx: &mut Context<Self>) -> bool {
        let Some([x0, y0, x1, y1]) = self.cites_on(page).get(n).map(|place| place.boxes[0]) else { return false };
        let Some(card) = self.cite_at(page, (x0 + x1) / 2., (y0 + y1) / 2.) else { return false };
        self.show_cites(card, cx);
        true
    }

    /// The entries the card on show lists, in its order.
    pub(crate) fn cites_shown(&self) -> Option<Vec<Option<Entry>>> {
        let card = self.cite_card.as_ref()?;
        Some(card.cited.iter().map(|(_, at)| at.and_then(|at| self.cited.entries.get(at).cloned())).collect())
    }

    /// What the library has of them, as the owner knows it.
    pub(crate) fn hold_cited(&mut self, held: Vec<Option<Held>>, cx: &mut Context<Self>) {
        let Some(card) = self.cite_card.as_mut().filter(|card| card.held.len() == held.len() && card.held != held) else { return };
        card.held = held;
        cx.notify();
    }

    fn cite_entry(&self, n: usize) -> Option<&Entry> {
        self.cited.entries.get(self.cite_card.as_ref()?.cited.get(n)?.1?)
    }

    /// Go to the n-th entry of the card where the list has it, lit as a citation's sentence is; the place left is kept.
    pub(crate) fn go_to_cited(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.cite_entry(n).cloned() else { return };
        self.cite_card = None;
        if self.sizes.is_empty() { return }
        let here = self.here();
        self.returns.push(here);
        if self.returns.len() > RETURNS { self.returns.remove(0); }
        self.find(entry.page, &entry.text, cx);
        cx.notify();
    }

    /// The button at the end of the n-th entry: the owner opens the paper it is, or takes it in.
    pub(crate) fn take_cited(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(text) = self.cite_entry(n).map(|entry| entry.text.clone()) else { return };
        cx.emit(PdfEvent::TakeCited(text));
    }

    /// The card of the citation clicked: a row an entry, under its number.
    pub(super) fn cite_card(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selecting { return None }
        let card = self.cite_card.clone()?;
        let anchor = self.on_sheet(card.page, card.anchor)?;
        let close = div().id("pdf-cite-close").flex().flex_none().items_center().justify_center().size(px(24.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).child(ui::icon("x", 13., Theme::text_tertiary())).on_click(cx.listener(|this, _, _, cx| {
            this.cite_card = None;
            cx.notify();
        }));
        let several = card.cited.len() > 1;
        let title = if several { tf!("引用了 {} 条参考文献", "{} references cited", card.cited.len()) } else { t("参考文献").to_string() };
        let header = div().flex().flex_none().items_center().h(text_px(34.)).pl(px(12.)).pr(px(4.)).border_b_1().border_color(Theme::line())
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(title))
            .child(close);
        let width = CITE_W.min(self.width - 2. * CARD_EDGE).max(0.);
        // The number's column, the button's, the room between and at the edges.
        let number_w = f32::from(text_px(26.));
        let (line, text_w) = (f32::from(text_px(18.)), (width - number_w - 24. - 2. * 8. - 12. - 6. - 2.).max(80.));
        let mut tall = f32::from(text_px(34.)) + 2.;
        let mut rows: Vec<Stateful<Div>> = vec![];
        for (n, (number, at)) in card.cited.iter().enumerate() {
            let entry = at.and_then(|at| self.cited.entries.get(at));
            let words = entry.map_or_else(|| t("没有从参考文献表里认出这一条，请到表里看。").to_string(), |entry| entry.text.clone());
            tall += (lines_in(&words, text_w).min(ENTRY_LINES as f32) + if entry.is_some() { 1. } else { 0. }) * line + 17.;
            let clicked = several && card.on == Some(*number);
            let end = card.held.get(n).copied().flatten().map(|held| {
                let button = match held {
                    Held::Working => return div().flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::spinner(("pdf-cite-adding", n), 13., Theme::text_tertiary())).into_any_element(),
                    Held::Yes => ui::icon_action(("pdf-cite-open", n), "check", Theme::accent(), t("已在文献库中：点这里打开这篇文献")),
                    Held::No => ui::icon_action(("pdf-cite-add", n), "plus", Theme::text_tertiary(), t("把这条参考文献加入文献库，并查找它的全文")),
                };
                // The row under it goes to the list: the button takes the click for itself.
                button.occlude().on_click(cx.listener(move |this, _, _, cx| { cx.stop_propagation(); this.take_cited(n, cx) })).into_any_element()
            });
            rows.push(
                div().id(("pdf-cite", n)).flex().flex_none().items_start().gap(px(8.)).pl(px(12.)).pr(px(6.)).py(px(8.)).when(n > 0, |d| d.border_t_1().border_color(Theme::line()))
                    .child(div().flex_none().w(px(number_w)).text_color(if clicked { Theme::accent() } else { Theme::text_tertiary() }).child(number.to_string()))
                    .child(div().flex().flex_col().flex_none().w(px(text_w))
                        .child(div().w(px(text_w)).line_clamp(ENTRY_LINES).text_ellipsis().text_color(if entry.is_some() { Theme::text() } else { Theme::text_tertiary() }).child(words))
                        .children(entry.map(|entry| div().text_color(Theme::text_tertiary()).child(tf!("前往第 {} 页的这一条", "Go to this entry on page {}", entry.page)))))
                    .children(end)
                    .when(entry.is_some(), |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(cx.listener(move |this, _, _, cx| this.go_to_cited(n, cx)))),
            );
        }
        let place = card_place(anchor, width, tall.min(CITE_TALL), (self.width, self.height));
        Some(
            div()
                .id("pdf-cite-card")
                .absolute()
                .left(px(place.left))
                .when_some(place.top, |d, top| d.top(px(top)))
                .when_some(place.bottom, |d, bottom| d.bottom(px(bottom)))
                .w(px(place.width))
                .max_h(px(place.max_height))
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(10.))
                .bg(Theme::bg_body())
                .border_1()
                .border_color(Theme::line_strong())
                .shadow(crate::theme::shadow_card())
                .font(crate::theme::ui_font())
                .text_size(text_px(12.))
                .line_height(text_px(18.))
                .occlude()
                // A press on the card is not a press on the page.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(header)
                .child(div().id("pdf-cite-rows").flex().flex_col().flex_shrink().min_h_0().overflow_y_scroll().track_scroll(&card.scroll).children(rows))
                .into_any_element(),
        )
    }
}
