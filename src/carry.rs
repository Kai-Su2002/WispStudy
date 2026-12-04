//! 拖动换位: a pane of the reading area held by its head and carried to another place in the row it stands
//! in. The conversation beside the papers is held by the line over it, a paper by the bar over its pages
//! (its title, or the room after it): carried past the middle of the pane beside it, the two change places
//! then and there, so what is on screen while the button is down is what letting go leaves
//! (`wisp_core::panes::carried`). The conversation stands at one end of the row or the other
//! (`Settings::pdf_first`, what `Cmd::SwapPanes` turns); the papers are in the order of their panes
//! (`Library::order_panes`). Nothing is made anew: the same viewers and the same conversation are drawn
//! in another order. A view inside one viewer (原文, 译文) is carried by its own label (`pdf.rs`).

use gpui::{prelude::FluentBuilder, *};
use wisp_core::{floating as geo, panes};

use crate::app::Workspace;
use crate::theme::Theme;

/// What is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// The conversation about the papers on show.
    Chat,
    /// The pane of a paper, by the paper's id.
    Paper(String),
}

/// A pane held by its head (`Library::carry`).
pub struct Carry {
    pub held: Held,
    /// Where the pointer was when the button went down.
    from: Point<Pixels>,
    /// The pointer has gone far enough for a drag: until then the press may still be a click on what it is on.
    pub moved: bool,
}

/// The row of panes as it was last drawn (`Library::row`), measured from the detail panel's left edge.
#[derive(Default)]
pub struct Row {
    /// The conversation standing beside the papers: its left edge and its width. None while it is not on show,
    /// or floats over them.
    pub chat: Option<(f32, f32)>,
    /// The left edge of the papers' area.
    pub area: f32,
    /// The papers drawn, in their order, each with the width of its pane (its translation's column with it).
    pub panes: Vec<(String, f32)>,
}

/// What the row is to be once a pane was carried in it: the conversation's end of it, the papers in their order.
#[derive(Debug, PartialEq)]
struct Place {
    /// The papers stand before the conversation (`Settings::pdf_first`); None where there is no conversation in the row.
    pdf_first: Option<bool>,
    /// The papers drawn, in the order they are to stand in.
    papers: Vec<String>,
}

/// Where everything stands with `held` carried to `x` of `row` (from the panel's left edge).
fn place(row: &Row, held: &Held, x: f32) -> Option<Place> {
    let papers = || row.panes.iter().map(|pane| pane.0.clone()).collect::<Vec<_>>();
    let drawn_first = row.chat.map(|chat| chat.0 > row.area);
    match held {
        // The conversation changes ends past the middle of the papers' area, however many papers stand in it.
        Held::Chat => {
            let (chat, first) = (row.chat?, drawn_first?);
            let area: f32 = row.panes.iter().map(|pane| pane.1).sum::<f32>() + row.panes.len().saturating_sub(1) as f32;
            let (widths, at, left) = if first { ([area, chat.1], 1, row.area) } else { ([chat.1, area], 0, chat.0) };
            let to = panes::carried(&widths, 0., at, x - left);
            Some(Place { pdf_first: Some(first != (to != at)), papers: papers() })
        }
        // A paper changes places with the papers beside it; past the conversation, the conversation has the other end.
        Held::Paper(id) => {
            let at = row.panes.iter().position(|pane| &pane.0 == id)?;
            let mut widths: Vec<f32> = row.panes.iter().map(|pane| pane.1).collect();
            // The conversation as one more pane of the row, at the end it is drawn at.
            let (at, left, chat_at) = match (row.chat, drawn_first) {
                (Some(chat), Some(true)) => { widths.push(chat.1); (at, row.area, Some(widths.len() - 1)) }
                (Some(chat), _) => { widths.insert(0, chat.1); (at + 1, chat.0, Some(0)) }
                _ => (at, row.area, None),
            };
            let to = panes::carried(&widths, 1., at, x - left);
            let order = panes::moved(widths.len(), at, to);
            // The conversation is at an end of the row: a paper past it stands where it stood.
            let crossed = chat_at == Some(to);
            let offset = if chat_at == Some(0) { 1 } else { 0 };
            let papers = order.into_iter().filter(|pane| Some(*pane) != chat_at).map(|pane| row.panes[pane - offset].0.clone()).collect();
            Some(Place { pdf_first: drawn_first.map(|first| first != crossed), papers })
        }
    }
}

impl Workspace {
    /// Whether a pane can be carried now: there is a pane beside it to change places with.
    pub(crate) fn carries(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.row.chat.is_some() || !lib.pins.is_empty())
    }

    /// The part of a pane's head it is held by: a press on it takes hold of the pane, and it hears the moves
    /// and the release made over itself (a tap is over before `render_carry_layer` is drawn). With `hand`,
    /// the pointer over it is an open hand; a part that is also a thing to click keeps its own.
    pub(crate) fn held_by<E: InteractiveElement + Styled>(&self, element: E, held: Held, hand: bool, cx: &mut Context<Self>) -> E {
        if !self.carries() { return element }
        let element = if hand { element.cursor(CursorStyle::OpenHand) } else { element };
        element
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| this.carry_press(held.clone(), event.position, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| this.carry_move(event, window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.carry_release(cx)))
    }

    fn carry_press(&mut self, held: Held, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.carry = Some(Carry { held, from: at, moved: false });
        cx.notify();
    }

    /// The pointer moved with a pane held: once it has gone far enough for a drag, the pane stands where
    /// the pointer has carried it. What is asked for is the row as it is to be, not a step from the row as it
    /// is: a move heard twice before the window is drawn again changes nothing the second time.
    pub(crate) fn carry_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let panel = f32::from(window.viewport_size().width) - self.detail_width(window);
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(carry) = lib.carry.as_mut() else { return };
        // Let go outside the window: the button is up by the time the pointer is back.
        if event.pressed_button != Some(MouseButton::Left) { return self.carry_release(cx) }
        if !carry.moved {
            if !geo::is_drag((f32::from(event.position.x - carry.from.x), f32::from(event.position.y - carry.from.y))) { return }
            carry.moved = true;
            cx.notify();
        }
        let Some(place) = place(&lib.row, &carry.held, f32::from(event.position.x) - panel) else { return };
        // The papers drawn take, among all the panes, the places the papers drawn had.
        let mut order = lib.pane_order();
        let places: Vec<usize> = order.iter().enumerate().filter(|(_, id)| place.papers.contains(id)).map(|(at, _)| at).collect();
        if places.len() == place.papers.len() {
            let before = order.clone();
            for (at, id) in places.into_iter().zip(place.papers) { order[at] = id }
            if order != before {
                lib.order_panes(&order);
                cx.notify();
            }
        }
        if let Some(first) = place.pdf_first && first != self.settings.pdf_first {
            self.settings.pdf_first = first;
            cx.notify();
        }
    }

    /// The pane was let go: it stays where it was carried to, and the conversation's side is kept for the next time.
    pub(crate) fn carry_release(&mut self, cx: &mut Context<Self>) {
        let Some(carry) = self.lib.as_mut().and_then(|lib| lib.carry.take()) else { return };
        if carry.moved { self.save_settings(cx) }
        cx.notify();
    }

    /// Over the pane that is carried: a frame of the accent around it, so the eye stays on it as it changes places.
    pub(crate) fn carry_mark(&self, held: &Held) -> Option<Div> {
        let carry = self.lib.as_ref()?.carry.as_ref()?;
        (carry.moved && &carry.held == held).then(|| div().absolute().top_0().left_0().size_full().border_2().border_color(Theme::accent()).bg(Theme::accent().opacity(0.04)))
    }

    /// While a pane is held, a layer over the whole window hears the pointer wherever it goes (drawn in
    /// home.rs, like the edges'). Until the press has become a drag it is in nobody's way: what was pressed
    /// still hears its click.
    pub(crate) fn render_carry_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let carry = self.lib.as_ref()?.carry.as_ref()?;
        Some(
            div()
                .id("carry-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(carry.moved, |d| d.occlude().cursor(CursorStyle::ClosedHand))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| this.carry_move(event, window, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.carry_release(cx)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Held, Place, Row, place};

    fn paper(id: &str) -> Held {
        Held::Paper(id.to_string())
    }

    fn names(papers: &[&str]) -> Vec<String> {
        papers.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn the_conversation_and_a_paper_change_ends() {
        // The conversation 400 wide at the left, one paper in the 800 after it.
        let row = Row { chat: Some((0., 400.)), area: 400., panes: vec![("a".into(), 800.)] };
        assert_eq!(place(&row, &Held::Chat, 700.), Some(Place { pdf_first: Some(false), papers: names(&["a"]) }));
        assert_eq!(place(&row, &Held::Chat, 801.), Some(Place { pdf_first: Some(true), papers: names(&["a"]) }));
        // The paper held instead: past the conversation's middle.
        assert_eq!(place(&row, &paper("a"), 201.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &paper("a"), 199.).unwrap().pdf_first, Some(true));
        // Changed, neither pointer changes them back where it is.
        let row = Row { chat: Some((800., 400.)), area: 0., panes: vec![("a".into(), 800.)] };
        assert_eq!(place(&row, &Held::Chat, 801.).unwrap().pdf_first, Some(true));
        assert_eq!(place(&row, &paper("a"), 199.).unwrap().pdf_first, Some(true));
        assert_eq!(place(&row, &Held::Chat, 399.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &paper("a"), 1002.).unwrap().pdf_first, Some(false));
    }

    #[test]
    fn papers_change_places_among_themselves_and_past_the_conversation() {
        // No conversation in the row: three papers from the panel's left edge.
        let row = Row { chat: None, area: 0., panes: vec![("a".into(), 300.), ("b".into(), 300.), ("c".into(), 300.)] };
        assert_eq!(place(&row, &paper("a"), 460.), Some(Place { pdf_first: None, papers: names(&["b", "a", "c"]) }));
        assert_eq!(place(&row, &paper("c"), 100.), Some(Place { pdf_first: None, papers: names(&["c", "a", "b"]) }));
        assert_eq!(place(&row, &paper("b"), 450.).unwrap().papers, names(&["a", "b", "c"]));
        assert_eq!(place(&row, &Held::Chat, 100.), None);
        assert_eq!(place(&row, &paper("z"), 100.), None);
        // The conversation at the left of two papers.
        let row = Row { chat: Some((0., 400.)), area: 400., panes: vec![("a".into(), 400.), ("b".into(), 400.)] };
        assert_eq!(place(&row, &paper("b"), 590.), Some(Place { pdf_first: Some(false), papers: names(&["b", "a"]) }));
        // Carried on past the conversation, the paper is at the row's far end and the conversation at the other.
        assert_eq!(place(&row, &paper("b"), 100.), Some(Place { pdf_first: Some(true), papers: names(&["b", "a"]) }));
        assert_eq!(place(&row, &paper("a"), 100.), Some(Place { pdf_first: Some(true), papers: names(&["a", "b"]) }));
        // The conversation past the middle of both papers together.
        assert_eq!(place(&row, &Held::Chat, 790.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &Held::Chat, 810.), Some(Place { pdf_first: Some(true), papers: names(&["a", "b"]) }));
        // The conversation at the right.
        let row = Row { chat: Some((801., 400.)), area: 0., panes: vec![("a".into(), 400.), ("b".into(), 400.)] };
        assert_eq!(place(&row, &paper("a"), 1100.), Some(Place { pdf_first: Some(false), papers: names(&["b", "a"]) }));
        assert_eq!(place(&row, &paper("b"), 900.).unwrap().pdf_first, Some(true));
    }
}
