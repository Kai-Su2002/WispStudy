//! A list to choose from at a question box: the slash commands, what `@` names. It stands over the box where the
//! window has room for a full list there, and otherwise on the side of the box with more room, never taller than
//! the room on its side: its rows scroll then, the line saying the keys stays under them, and the row Enter takes is
//! kept in view. Which side is the window's and the box's to say, not the list's: a list that gets shorter as its
//! query is typed stays where it opened. It is drawn after the page and over it (`deferred`), so a page that scrolls
//! (the home page's) does not cut it at its own edge.

use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;

/// How far the list keeps from the window's edges.
const MARGIN: f32 = 8.;
/// A row's height, at the text's size 1.
const ROW: f32 = 32.;
/// How many rows' height a full list is counted at: the eight rows `@` offers, the captions of their kinds and the
/// line saying the keys.
const FULL_ROWS: f32 = 10.5;

/// What the window keeps of the list on show: how far down it is, and the row last brought into view.
#[derive(Default)]
pub(crate) struct Offer {
    scroll: ScrollHandle,
    followed: Cell<Option<usize>>,
}

impl Offer {
    /// No list is on show, or what it lists changed: the next one drawn is brought to its picked row anew.
    pub(crate) fn rest(&self) {
        self.followed.set(None);
    }
}

/// Whether a list stands over its box, with `above` and `below` of room on the box's two sides and a full list
/// `full` tall: over it where a full list fits there, else on the side with more room.
pub(crate) fn over(above: f32, below: f32, full: f32) -> bool {
    above >= full || above >= below
}

/// The list over (or under) the box it is a child of, which is `relative()`: its rows (each a `choice_row`, or a
/// caption between them), and a line under them saying the keys. `left` is where the box's text begins, `gap` how
/// far from the box the list stands, `room` how wide it may be (a narrow column, the paper's conversation beside its
/// PDF), 0 for no bound. `picked` is the place among `rows` of the one Enter or Tab takes.
pub(crate) fn choices(offer: &Offer, left: f32, gap: f32, room: f32, picked: usize, rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    let room = if room > 0. { room.clamp(200., 560.) } else { 560. };
    if offer.followed.replace(Some(picked)) != Some(picked) {
        // The first row comes with what stands over it, the caption of its kind.
        if picked <= 1 { offer.scroll.set_offset(point(px(0.), px(0.))) } else { offer.scroll.scroll_to_item(picked) }
    }
    let list = ui::popover()
        .min_w(px(room.min(340.)))
        .max_w(px(room))
        // Of the room `Placed` lays it out in: nothing where the list is measured, the room on its side where it is too tall for it.
        .max_h(relative(1.))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .child(div().id("offer-rows").flex().flex_col().min_h_0().overflow_y_scroll().track_scroll(&offer.scroll).children(rows))
                .child(crate::scrollbar::scrollbar("offer-bar", offer.scroll.clone())),
        )
        .child(div().flex_none().px(px(8.)).pt(px(5.)).pb(px(2.)).mt(px(3.)).border_t_1().border_color(Theme::line()).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("↑↓ 选择 · Enter 或 Tab 确认 · Esc 关闭")))
        .into_any_element();
    deferred(Placed { list, left: px(left), gap: px(gap) }).with_priority(1).into_any_element()
}

/// A row of such a list: lit while it is the one Enter or Tab takes.
pub(crate) fn choice_row(id: SharedString, picked: bool) -> Stateful<Div> {
    div().id(id).flex().flex_none().items_center().gap(px(10.)).h(text_px(ROW)).px(px(8.)).rounded(px(6.)).cursor_pointer().when(picked, |d| d.bg(Theme::hover())).hover(|s| s.bg(Theme::hover()))
}

/// The list set by its box: it takes the box's place in the layout without taking room there, and once the box is
/// where it is in the window, the list is measured and stood over or under it.
struct Placed {
    list: AnyElement,
    left: Pixels,
    gap: Pixels,
}

impl IntoElement for Placed {
    type Element = Self;
    fn into_element(self) -> Self { self }
}

impl Element for Placed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style { position: Position::Absolute, ..Default::default() };
        style.inset = Edges { top: px(0.).into(), right: px(0.).into(), bottom: px(0.).into(), left: px(0.).into() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let viewport = window.viewport_size();
        let margin = px(MARGIN);
        // As wide as the box leaves it from where its text begins, and no wider than the window does.
        let left = (bounds.left() + self.left).max(margin);
        let width = AvailableSpace::Definite((bounds.right().min(viewport.width - margin) - left).max(px(0.)));
        let above = bounds.top() - self.gap - margin;
        let below = viewport.height - margin - bounds.bottom() - self.gap;
        let over = over(f32::from(above), f32::from(below), f32::from(text_px(ROW)) * FULL_ROWS);
        let room = if over { above } else { below }.max(px(0.));
        let mut tall = self.list.layout_as_root(size(width, AvailableSpace::MaxContent), window, cx).height;
        if tall > room { tall = self.list.layout_as_root(size(width, AvailableSpace::Definite(room)), window, cx).height.min(room) }
        let top = if over { bounds.top() - self.gap - tall } else { bounds.bottom() + self.gap };
        self.list.prepaint_at(point(left, top), window, cx);
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.list.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::over;

    #[test]
    fn a_list_stands_where_a_full_one_has_room() {
        // A conversation's box, at the foot of the window: over it.
        assert!(over(600., 10., 336.));
        // The home page's box, near the top of its page: a full list has no room over it, and the window has more under it.
        assert!(!over(170., 440., 336.));
        // Room for a full list on both sides: over the box, as everywhere.
        assert!(over(400., 500., 336.));
        // A window too low for a full list on either side: the side with more room, and the box's own on a tie.
        assert!(over(200., 120., 336.));
        assert!(!over(120., 200., 336.));
        assert!(over(150., 150., 336.));
    }
}
