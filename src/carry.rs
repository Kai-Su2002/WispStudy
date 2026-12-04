//! 拖动换位: a pane of the reading area held by its head and carried to another place in the row it stands
//! in. The conversation beside the papers is held by the line over it, a paper by the bar over its pages
//! (its title, or the room after it). Held, the pane is lifted off the row and goes with the pointer; the
//! place it is to come down in stays open under it, outlined. Over the middle of the pane beside it, that one
//! slides across to make room, and the open place is on the other side (`wisp_core::panes::carried`); let go,
//! the pane slides into it. The conversation stands at one end of the row or the other
//! (`Settings::pdf_first`, what `Cmd::SwapPanes` turns); the papers are in the order of their panes
//! (`Library::order_panes`). Nothing is made anew: the same viewers and the same conversation are drawn
//! in another order. A view inside one viewer (原文, 译文) is carried by its own label (`pdf.rs`).

use std::time::{Duration, Instant};

use gpui::{prelude::FluentBuilder, *};
use wisp_core::{floating as geo, panes};

use crate::app::Workspace;
use crate::theme::{self, Theme};

/// How long a pane takes to slide to its place, and the one held to come off the row.
const SLIDE: Duration = Duration::from_millis(220);
const LIFT: Duration = Duration::from_millis(120);
/// How far down a lifted pane stands off the row: its upper edge is seen, with the open place over it.
const OFF: f32 = 8.;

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
    /// Since when the pane is off the row: the pointer had gone far enough for a drag. None while the press may still be a click on what it is on.
    lifted: Option<Instant>,
    /// From the pane's left edge to the pointer, and where that edge is now (from the detail panel's left edge).
    grip: f32,
    x: f32,
}

/// What of the row is on its way to its place (`Library::motion`): the panes that make room, and the one let go.
#[derive(Default)]
pub struct Motion {
    slides: Vec<Slide>,
    /// The pane let go, still over the others until it is down: how far it was off the row then, and when.
    settling: Option<(Held, f32, Instant)>,
    /// The pane off the row as it was drawn in this frame, and its place in the row: its left edge and its width.
    up: Option<(AnyElement, f32, f32)>,
}

/// A pane sliding to its place from where it was seen.
struct Slide {
    held: Held,
    from: f32,
    since: Instant,
}

/// How far through `takes` something begun at `since` is, quick at first and slow at its end.
fn eased(since: Instant, takes: Duration) -> f32 {
    1. - (1. - (since.elapsed().as_secs_f32() / takes.as_secs_f32()).min(1.)).powi(3)
}

impl Motion {
    /// The left edge a pane is seen at, whose place in the row is at `home`.
    fn seen(&self, held: &Held, home: f32) -> f32 {
        self.slides.iter().find(|slide| &slide.held == held).map_or(home, |slide| slide.from + (home - slide.from) * eased(slide.since, SLIDE))
    }

    /// Have a pane slide from `from` to wherever its place is when it is next drawn.
    fn slide(&mut self, held: Held, from: f32) {
        self.slides.retain(|slide| slide.held != held);
        self.slides.push(Slide { held, from, since: Instant::now() });
    }

    /// What has come to its place is drawn as it stands from here on.
    fn tidy(&mut self) {
        self.slides.retain(|slide| slide.since.elapsed() < SLIDE);
        if self.settling.as_ref().is_some_and(|(_, _, since)| since.elapsed() >= SLIDE) { self.settling = None }
        self.up = None;
    }

    fn moving(&self) -> bool {
        !self.slides.is_empty() || self.settling.is_some()
    }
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

impl Row {
    /// Every pane of the row with its left edge and its width.
    fn homes(&self) -> Vec<(Held, f32, f32)> {
        let mut left = self.area;
        let mut homes: Vec<(Held, f32, f32)> = self.chat.iter().map(|(at, width)| (Held::Chat, *at, *width)).collect();
        for (paper, width) in &self.panes {
            homes.push((Held::Paper(paper.clone()), left, *width));
            left += width + 1.;
        }
        homes
    }
}

/// What the row is to be once a pane was carried in it: the conversation's end of it, the papers in their order.
#[derive(Debug, PartialEq)]
struct Place {
    /// The papers stand before the conversation (`Settings::pdf_first`); None where there is no conversation in the row.
    pdf_first: Option<bool>,
    /// The papers drawn, in the order they are to stand in.
    papers: Vec<String>,
}

/// Where everything stands with the left edge of `held` carried to `x` of `row` (from the panel's left edge).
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
    /// the pointer over it is an open hand, closed from the press on; a part that is also a thing to click keeps its own.
    pub(crate) fn held_by<E: InteractiveElement + Styled>(&self, element: E, held: Held, hand: bool, cx: &mut Context<Self>) -> E {
        if !self.carries() { return element }
        let pressed = self.lib.as_ref().and_then(|lib| lib.carry.as_ref()).is_some_and(|carry| carry.held == held);
        let element = if hand { element.cursor(if pressed { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }) } else { element };
        element
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| this.carry_press(held.clone(), event.position, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| this.carry_move(event, window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.carry_release(cx)))
    }

    fn carry_press(&mut self, held: Held, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.carry = Some(Carry { held, from: at, lifted: None, grip: 0., x: 0. });
        cx.notify();
    }

    /// The pointer moved with a pane held: once it has gone far enough for a drag, the pane is off the row and
    /// goes with the pointer, as far as the row goes, and the others make room for it. What is asked for is the row as it is to be, not a step from the row as it
    /// is: a move heard twice before the window is drawn again changes nothing the second time.
    pub(crate) fn carry_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let panel = f32::from(window.viewport_size().width) - self.detail_width(window);
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(carry) = lib.carry.as_mut() else { return };
        // Let go outside the window: the button is up by the time the pointer is back.
        if event.pressed_button != Some(MouseButton::Left) { return self.carry_release(cx) }
        let homes = lib.row.homes();
        let Some((_, home, width)) = homes.iter().find(|(held, ..)| held == &carry.held) else { return };
        if carry.lifted.is_none() {
            if !geo::is_drag((f32::from(event.position.x - carry.from.x), f32::from(event.position.y - carry.from.y))) { return }
            // Taken hold of again on its way down, it is held where it is seen.
            carry.grip = f32::from(carry.from.x) - panel - lib.motion.seen(&carry.held, *home);
            carry.lifted = Some(Instant::now());
            lib.motion.settling = None;
            lib.motion.slides.retain(|slide| slide.held != carry.held);
        }
        let end = homes.iter().map(|(_, left, width)| left + width).fold(0., f32::max);
        // A whole pixel: the words of the pages are not drawn anew between two.
        carry.x = (f32::from(event.position.x) - panel - carry.grip).round().min(end - width).max(0.);
        cx.notify();
        let Some(place) = place(&lib.row, &carry.held, carry.x) else { return };
        let mut changed = false;
        // The papers drawn take, among all the panes, the places the papers drawn had.
        let mut order = lib.pane_order();
        let places: Vec<usize> = order.iter().enumerate().filter(|(_, id)| place.papers.contains(id)).map(|(at, _)| at).collect();
        if places.len() == place.papers.len() {
            let before = order.clone();
            for (at, id) in places.into_iter().zip(place.papers) { order[at] = id }
            if order != before {
                lib.order_panes(&order);
                changed = true;
            }
        }
        if let Some(first) = place.pdf_first && first != self.settings.pdf_first {
            self.settings.pdf_first = first;
            changed = true;
        }
        if !changed { return }
        // The others go to their new places from where they are seen now.
        let held = lib.carry.as_ref().map(|carry| carry.held.clone());
        for (other, home, _) in homes {
            if Some(&other) == held.as_ref() { continue }
            let from = lib.motion.seen(&other, home);
            lib.motion.slide(other, from);
        }
    }

    /// The pane was let go: it slides into the place open for it, and the conversation's side is kept for the next time.
    pub(crate) fn carry_release(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(carry) = lib.carry.take() else { return };
        if let Some(since) = carry.lifted {
            lib.motion.slide(carry.held.clone(), carry.x);
            lib.motion.settling = Some((carry.held, eased(since, LIFT), Instant::now()));
            self.save_settings(cx);
        }
        cx.notify();
    }

    /// Whether a pane is off the row or on its way to its place: what stands between two panes is not drawn then.
    pub(crate) fn row_moves(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.motion.moving() || lib.carry.as_ref().is_some_and(|carry| carry.lifted.is_some()))
    }

    /// The row is about to be drawn anew: where its panes stand is noted as they are.
    pub(crate) fn begin_row(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.row = Row::default();
        lib.motion.tidy();
    }

    /// A pane as it is drawn in the row, its place there being `width` wide at `home` (from the panel's left edge).
    /// One on its way is drawn where it is by now, on a ground of its own: it passes over the open place. One off the row leaves its place empty, and is drawn over
    /// all of them by `over_row`: not `deferred`, since a viewer and a conversation have cards of their own that are.
    pub(crate) fn in_row(&mut self, held: Held, home: f32, width: f32, pane: Div) -> Div {
        let Some(lib) = self.lib.as_mut() else { return pane };
        let motion = &mut lib.motion;
        let carried = lib.carry.as_ref().filter(|carry| carry.held == held).and_then(|carry| carry.lifted.map(|since| (carry.x, eased(since, LIFT))));
        let seen = motion.seen(&held, home).round();
        let settling = motion.settling.as_ref().filter(|(pane, ..)| pane == &held).map(|(_, off, since)| (seen, off * (1. - eased(*since, SLIDE))));
        let Some((x, off)) = carried.or(settling) else { return if seen == home.round() { pane } else { pane.relative().left(px(seen - home)).bg(Theme::bg_body()) } };
        let up = div().absolute().top(px((OFF * off).round())).left(px(x)).w(px(width)).h_full().bg(Theme::bg_body()).shadow(theme::shadow_lifted(off)).child(pane)
            .child(div().absolute().top_0().left_0().size_full().border_1().border_color(Theme::line_strong().opacity(off)));
        motion.up = Some((up.into_any_element(), home, width));
        div().flex_none().w(px(width)).h_full()
    }

    /// The row with the pane that is off it over everything, and under everything the place it is to come down in.
    pub(crate) fn over_row(&mut self, row: AnyElement, window: &mut Window) -> Div {
        let shell = div().relative().flex().flex_col().flex_1().min_h_0();
        let Some(lib) = self.lib.as_mut() else { return shell.child(row) };
        if lib.motion.moving() || lib.carry.as_ref().and_then(|carry| carry.lifted).is_some_and(|since| since.elapsed() < LIFT) { window.request_animation_frame() }
        let Some((up, home, width)) = lib.motion.up.take() else { return shell.child(row) };
        let open = div().absolute().top_0().left(px(home)).w(px(width)).h_full().p(px(8.)).bg(Theme::bg_sunken())
            .child(div().size_full().rounded(px(10.)).border_2().border_dashed().border_color(Theme::accent().opacity(0.55)).bg(Theme::accent().opacity(0.06)));
        shell.overflow_hidden().child(open).child(row).child(up)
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
                .when(carry.lifted.is_some(), |d| d.occlude().cursor(CursorStyle::ClosedHand))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| this.carry_move(event, window, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.carry_release(cx)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Held, Motion, Place, Row, SLIDE, Slide, place};
    use std::time::Instant;

    fn paper(id: &str) -> Held {
        Held::Paper(id.to_string())
    }

    fn names(papers: &[&str]) -> Vec<String> {
        papers.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn the_conversation_and_a_paper_change_ends() {
        // The conversation 400 wide at the left, one paper in the 800 after it: the paper's middle is at 800, the conversation's at 200.
        let row = Row { chat: Some((0., 400.)), area: 400., panes: vec![("a".into(), 800.)] };
        assert_eq!(place(&row, &Held::Chat, 399.), Some(Place { pdf_first: Some(false), papers: names(&["a"]) }));
        assert_eq!(place(&row, &Held::Chat, 401.), Some(Place { pdf_first: Some(true), papers: names(&["a"]) }));
        // The paper held instead: its left edge past the conversation's middle.
        assert_eq!(place(&row, &paper("a"), 201.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &paper("a"), 199.).unwrap().pdf_first, Some(true));
        // Changed, neither changes back where it is.
        let row = Row { chat: Some((800., 400.)), area: 0., panes: vec![("a".into(), 800.)] };
        assert_eq!(place(&row, &Held::Chat, 401.).unwrap().pdf_first, Some(true));
        assert_eq!(place(&row, &paper("a"), 199.).unwrap().pdf_first, Some(true));
        assert_eq!(place(&row, &Held::Chat, 399.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &paper("a"), 202.).unwrap().pdf_first, Some(false));
    }

    #[test]
    fn papers_change_places_among_themselves_and_past_the_conversation() {
        // No conversation in the row: three papers from the panel's left edge.
        let row = Row { chat: None, area: 0., panes: vec![("a".into(), 300.), ("b".into(), 300.), ("c".into(), 300.)] };
        assert_eq!(place(&row, &paper("a"), 160.), Some(Place { pdf_first: None, papers: names(&["b", "a", "c"]) }));
        assert_eq!(place(&row, &paper("c"), 100.), Some(Place { pdf_first: None, papers: names(&["c", "a", "b"]) }));
        assert_eq!(place(&row, &paper("b"), 301.).unwrap().papers, names(&["a", "b", "c"]));
        assert_eq!(place(&row, &Held::Chat, 100.), None);
        assert_eq!(place(&row, &paper("z"), 100.), None);
        // The conversation at the left of two papers.
        let row = Row { chat: Some((0., 400.)), area: 400., panes: vec![("a".into(), 400.), ("b".into(), 400.)] };
        assert_eq!(place(&row, &paper("b"), 590.), Some(Place { pdf_first: Some(false), papers: names(&["b", "a"]) }));
        // Carried on past the conversation, the paper is at the row's far end and the conversation at the other.
        assert_eq!(place(&row, &paper("b"), 100.), Some(Place { pdf_first: Some(true), papers: names(&["b", "a"]) }));
        assert_eq!(place(&row, &paper("a"), 100.), Some(Place { pdf_first: Some(true), papers: names(&["a", "b"]) }));
        // The conversation's right edge past the middle of both papers together.
        assert_eq!(place(&row, &Held::Chat, 390.).unwrap().pdf_first, Some(false));
        assert_eq!(place(&row, &Held::Chat, 410.), Some(Place { pdf_first: Some(true), papers: names(&["a", "b"]) }));
        // The conversation at the right.
        let row = Row { chat: Some((801., 400.)), area: 0., panes: vec![("a".into(), 400.), ("b".into(), 400.)] };
        assert_eq!(place(&row, &paper("a"), 700.).unwrap(), Place { pdf_first: Some(false), papers: names(&["b", "a"]) });
        assert_eq!(place(&row, &paper("b"), 620.).unwrap().pdf_first, Some(false));
    }

    #[test]
    fn a_pane_can_reach_every_place_within_the_row() {
        // A pane is carried no further than the row goes (`carry_move`): at either end it must have changed with all the others.
        for (chat, area) in [((0., 400.), 400.), ((1101., 400.), 0.)] {
            let row = Row { chat: Some(chat), area, panes: vec![("a".into(), 800.), ("b".into(), 300.)] };
            let homes = row.homes();
            let end = homes.iter().map(|(_, left, width)| left + width).fold(0., f32::max);
            assert_eq!(end, 1501.);
            for (held, _, width) in &homes {
                let (first, last) = (place(&row, held, 0.).unwrap(), place(&row, held, end - width).unwrap());
                match held {
                    Held::Chat => assert_eq!((first.pdf_first, last.pdf_first), (Some(false), Some(true))),
                    Held::Paper(id) => {
                        assert_eq!((first.pdf_first, &first.papers[0]), (Some(true), id));
                        assert_eq!((last.pdf_first, &last.papers[1]), (Some(false), id));
                    }
                }
            }
        }
    }

    #[test]
    fn a_pane_slides_from_where_it_is_seen_to_its_place() {
        let mut motion = Motion::default();
        assert_eq!(motion.seen(&Held::Chat, 800.), 800.);
        motion.slides.push(Slide { held: Held::Chat, from: 0., since: Instant::now() - SLIDE / 2 });
        let half = motion.seen(&Held::Chat, 800.);
        // Quick at first: well past the half way at half the time.
        assert!(half > 600. && half < 800., "{half}");
        assert_eq!(motion.seen(&paper("a"), 400.), 400.);
        // Turned round on its way, it goes on from there.
        motion.slide(Held::Chat, half);
        assert!((motion.seen(&Held::Chat, 0.) - half).abs() < half / 2.);
        assert_eq!(motion.slides.len(), 1);
        motion.slides[0].since = Instant::now() - SLIDE;
        assert_eq!(motion.seen(&Held::Chat, 0.), 0.);
        motion.tidy();
        assert!(!motion.moving());
    }
}
