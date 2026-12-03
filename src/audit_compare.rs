//! The pictures of an open lead of the figures (`audit_pictures.rs`), made larger to be held against each other. Two
//! panels are looked at together: what is done to one is done to the other at the place that agrees with it, also where
//! the second was turned, mirrored or resized, since the outlines of what they share go corner by corner (`between`). At
//! first each is as large as fits; made larger, what they share comes to one size in both (`scales`).
//!
//! The wheel with ⌘ or Ctrl (a pinch comes as that), the keys that size a PDF, the buttons at the lead's head, and a
//! double click, which goes to what agrees, and back. Larger than its room a picture goes with the wheel and the hand;
//! one that fits leaves the wheel to the list. The look is the open lead's (`Look::lead`): another lead begins as it fits.

use crate::app::{Cmd, Workspace};
use crate::audit::Do;
use crate::audit_pictures::{zoom_tools, Act, Zoom};
use crate::theme::Theme;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use wisp_core::audit::pictures::{Figure, Lead};

/// The least a picture's room is high, so that there is some to make a strip larger in; and the most it is made of a
/// panel's own pixels when it fits.
const LEAST_TALL: f32 = 240.;
const MOST_FIT: f32 = 4.;
/// A step of the buttons and keys; the most of the window's pixels one of a panel's own is made, and how much larger than
/// it fits a small one may be made whatever its pixels.
const STEP: f32 = 1.4;
const MOST: f32 = 8.;
const MOST_TIMES: f32 = 4.;
/// How much larger a double click makes a place nothing is outlined at.
const SPOT: f32 = 3.;
/// From this on, what two panels share is of one size in both.
const ALIKE_FROM: f32 = 1.6;

/// A place in a panel, or in its room, across and down.
type At = (f32, f32);
/// Takes a place of the first panel to the one that agrees with it in the second: `[a, b, x, c, d, y]`.
type Map = [f32; 6];

/// A picture of the open lead as it was last drawn: the panel's size, the room it has, the scale it fits at, and where the
/// room is in the window.
#[derive(Clone, Debug)]
pub(crate) struct Side {
    size: At,
    room: At,
    fit: f32,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

/// How a lead's pictures are looked at: how much larger than they fit, and the place of the first in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    lead: usize,
    zoom: f32,
    at: At,
}

/// The pictures of the open lead and how they are looked at.
#[derive(Default)]
pub(crate) struct Compared {
    look: Option<Look>,
    sides: std::cell::RefCell<Vec<Side>>,
    /// A picture held: which, from where in the window, and what was in its middle.
    hand: Option<(usize, Point<Pixels>, At)>,
}

/// What an outline spans: left, top, right, bottom.
fn spans<'a>(outlines: impl Iterator<Item = &'a Vec<[f32; 2]>>) -> Option<[f32; 4]> {
    outlines.flatten().fold(None, |all: Option<[f32; 4]>, [x, y]| Some(all.map_or([*x, *y, *x, *y], |[x0, y0, x1, y1]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)])))
}

/// What is outlined in the first picture of a lead: the place that agrees, both of them where they are in one panel, or
/// the trace.
fn outlined(lead: &Lead) -> Vec<Vec<[f32; 2]>> {
    match &lead.found {
        Some(found) if lead.first == lead.second => vec![found.outline_1.clone(), found.outline_2.clone()],
        Some(found) => vec![found.outline_1.clone()],
        None => vec![lead.outline.clone()],
    }
}

/// The places of one outline taken to those of another, corner by corner, as nearly as one placing can. None for outlines
/// that do not go together.
fn fitted(from: &[[f32; 2]], to: &[[f32; 2]]) -> Option<Map> {
    if from.len() < 3 || from.len() != to.len() { return None }
    let n = from.len() as f32;
    let middle = |points: &[[f32; 2]]| points.iter().fold((0., 0.), |sum, [x, y]| (sum.0 + x / n, sum.1 + y / n));
    let (p, q) = (middle(from), middle(to));
    let (mut xx, mut xy, mut yy, mut xu, mut yu, mut xv, mut yv) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
    for ([x, y], [u, v]) in from.iter().zip(to) {
        let (x, y, u, v) = (x - p.0, y - p.1, u - q.0, v - q.1);
        (xx, xy, yy) = (xx + x * x, xy + x * y, yy + y * y);
        (xu, yu, xv, yv) = (xu + x * u, yu + y * u, xv + x * v, yv + y * v);
    }
    let det = xx * yy - xy * xy;
    if det <= 1e-4 * xx * yy || det <= 0. { return None }
    let (a, b, c, d) = ((xu * yy - yu * xy) / det, (yu * xx - xu * xy) / det, (xv * yy - yv * xy) / det, (yv * xx - xv * xy) / det);
    ((a * d - b * c).abs() > 1e-4).then_some([a, b, q.0 - a * p.0 - b * p.1, c, d, q.1 - c * p.0 - d * p.1])
}

/// How the two panels of a lead go together; by their sizes where their outlines do not say.
fn between(lead: &Lead, sides: &[Side]) -> Option<Map> {
    let [one, other] = sides else { return None };
    let by_size = [other.size.0 / one.size.0.max(1.), 0., 0., 0., other.size.1 / one.size.1.max(1.), 0.];
    Some(lead.found.as_ref().and_then(|found| fitted(&found.outline_1, &found.outline_2)).unwrap_or(by_size))
}

fn there(map: &Map, (x, y): At) -> At {
    (map[0] * x + map[1] * y + map[2], map[3] * x + map[4] * y + map[5])
}

fn back(map: &Map, (x, y): At) -> At {
    let det = map[0] * map[4] - map[1] * map[3];
    let (x, y) = (x - map[2], y - map[5]);
    ((map[4] * x - map[1] * y) / det, (map[0] * y - map[3] * x) / det)
}

/// The scale each picture is drawn at, so much larger than it fits.
fn scales(sides: &[Side], map: Option<&Map>, zoom: f32) -> Vec<f32> {
    let first = sides.first().map_or(1., |side| side.fit * zoom);
    sides.iter().enumerate().map(|(nth, side)| match map.filter(|_| nth == 1) {
        None => side.fit * zoom,
        Some(map) => {
            // From its own fit to the size that makes what they share alike, little by little.
            let alike = first / (map[0] * map[4] - map[1] * map[3]).abs().sqrt();
            let share = together(zoom);
            ((side.fit * zoom).ln() * (1. - share) + alike.ln() * share).exp().max(side.fit)
        }
    }).collect()
}

/// How far two pictures are past their own fits, from 0 to 1 at `ALIKE_FROM`, where they go wholly together.
fn together(zoom: f32) -> f32 {
    ((zoom - 1.) / (ALIKE_FROM - 1.)).clamp(0., 1.)
}

/// What is in the middle of a picture's room when `at` would be. One by itself shows no ground beside it once it is larger
/// than its room (`loose` 0). Of two that go together any place may be in the middle (1): at the edge of the one the other
/// would go on alone, and they would no longer stand at the same place.
fn held(side: &Side, scale: f32, at: At, loose: f32) -> At {
    let one = |size: f32, room: f32, at: f32| {
        let least = (room / scale / 2.).min(size / 2.) * (1. - loose);
        at.clamp(least, size - least)
    };
    (one(side.size.0, side.room.0, at.0), one(side.size.1, side.room.1, at.1))
}

/// What is in the middle of each picture's room.
fn middles(sides: &[Side], map: Option<&Map>, look: &Look) -> Vec<At> {
    let (scales, loose) = (scales(sides, map, look.zoom), map.map_or(0., |_| together(look.zoom)));
    sides.iter().zip(scales).enumerate().map(|(nth, (side, scale))| held(side, scale, match map.filter(|_| nth == 1) { Some(map) => there(map, look.at), None => look.at }, loose)).collect()
}

/// The look with `at` of picture `nth` in the middle of its room.
fn centred(sides: &[Side], map: Option<&Map>, look: &Look, nth: usize, at: At) -> Look {
    let at = match map.filter(|_| nth == 1) { Some(map) => back(map, at), None => at };
    let Some(side) = sides.first() else { return *look };
    let loose = map.map_or(0., |_| together(look.zoom));
    let at = held(side, scales(sides, map, look.zoom)[0], at, loose);
    // Nor past the edge of the other, where it would stand still.
    let at = match (map, sides.get(1)) {
        (Some(map), Some(other)) if nth == 1 && loose >= 1. => held(side, 1., back(map, held(other, 1., there(map, at), 1.)), 1.),
        _ => at,
    };
    Look { at, ..*look }
}

/// The look made so much larger than it fits, the place under `about` (from the middle of picture `nth`'s room) staying
/// there.
fn larger(sides: &[Side], map: Option<&Map>, look: &Look, zoom: f32, nth: usize, about: At) -> Look {
    let Some(first) = sides.first().filter(|_| nth < sides.len()) else { return *look };
    let zoom = zoom.clamp(1., (MOST / first.fit).max(MOST_TIMES));
    let (was, now) = (scales(sides, map, look.zoom)[nth], scales(sides, map, zoom)[nth]);
    let middle = middles(sides, map, look)[nth];
    centred(sides, map, &Look { zoom, ..*look }, nth, (middle.0 + about.0 / was - about.0 / now, middle.1 + about.1 / was - about.1 / now))
}

/// The look that fills the first picture's room with a box of it. None when that is hardly larger than it fits.
fn filled(sides: &[Side], map: Option<&Map>, look: &Look, [x0, y0, x1, y1]: [f32; 4]) -> Option<Look> {
    let side = sides.first()?;
    let scale = (side.room.0 / (x1 - x0).max(1.)).min(side.room.1 / (y1 - y0).max(1.)) * 0.8;
    let zoom = (scale / side.fit).min((MOST / side.fit).max(MOST_TIMES));
    (zoom > 1.2).then(|| centred(sides, map, &Look { zoom, ..*look }, 0, ((x0 + x1) / 2., (y0 + y1) / 2.)))
}

impl Compared {
    /// How a lead is looked at: as it fits, unless something was done to it.
    fn look(&self, lead: usize) -> Look {
        self.look.filter(|look| look.lead == lead).unwrap_or(Look { lead, zoom: 1., at: self.sides.borrow().first().map_or((0., 0.), |side| (side.size.0 / 2., side.size.1 / 2.)) })
    }

    /// The lead on show is another one now: the same two pictures under another number are looked at as they were.
    pub(crate) fn follow(&mut self, from: &Lead, to: Option<&Lead>) {
        let same = to.filter(|to| (to.first, to.second) == (from.first, from.second));
        match (self.look.as_mut().filter(|look| look.lead == from.id), same) {
            (Some(look), Some(to)) => look.lead = to.id,
            _ => (self.look, self.hand) = (None, None),
        }
    }

    pub(crate) fn zoom(&self, lead: usize) -> f32 {
        self.look(lead).zoom
    }

    /// A button or a key: about what is outlined in the first picture, when it is in view, else about its middle.
    pub(crate) fn step(&mut self, lead: &Lead, to: Zoom) {
        let look = self.look(lead.id);
        let zoom = match to {
            Zoom::In => look.zoom * STEP,
            Zoom::Out => look.zoom / STEP,
            _ => 1.,
        };
        let about = {
            let sides = self.sides.borrow();
            let map = between(lead, &sides);
            let scale = scales(&sides, map.as_ref(), look.zoom).first().copied().unwrap_or(1.);
            let middle = middles(&sides, map.as_ref(), &look).first().copied().unwrap_or_default();
            let room = sides.first().map_or((0., 0.), |side| side.room);
            spans(outlined(lead).iter()).map(|[x0, y0, x1, y1]| (((x0 + x1) / 2. - middle.0) * scale, ((y0 + y1) / 2. - middle.1) * scale)).filter(|(x, y)| x.abs() < room.0 / 2. && y.abs() < room.1 / 2.).unwrap_or_default()
        };
        self.zoom_to(lead, zoom, 0, about);
    }

    fn zoom_to(&mut self, lead: &Lead, zoom: f32, nth: usize, about: At) {
        let look = self.look(lead.id);
        let sides = self.sides.get_mut();
        self.look = Some(larger(sides, between(lead, sides).as_ref(), &look, zoom, nth, about));
    }

    /// A place of the window from the middle of a picture's room.
    fn about(&self, nth: usize, at: Point<Pixels>) -> At {
        let sides = self.sides.borrow();
        sides.get(nth).map_or((0., 0.), |side| {
            let middle = side.bounds.get().center();
            (f32::from(at.x - middle.x), f32::from(at.y - middle.y))
        })
    }

    /// Twice: to what agrees, or to the place clicked where that is all of it; larger already, as it fits again.
    fn twice(&mut self, lead: &Lead, nth: usize, at: Point<Pixels>) {
        let (look, about) = (self.look(lead.id), self.about(nth, at));
        if look.zoom > 1.01 { return self.zoom_to(lead, 1., nth, about) }
        let sides = self.sides.get_mut();
        let to = spans(outlined(lead).iter()).and_then(|of| filled(sides, between(lead, sides).as_ref(), &look, of));
        match to {
            Some(to) => self.look = Some(to),
            None => self.zoom_to(lead, SPOT, nth, about),
        }
    }

    /// A picture moved by so much from where it had `from` in its middle.
    fn carry(&mut self, lead: &Lead, nth: usize, from: At, by: At) {
        let look = self.look(lead.id);
        let sides = self.sides.get_mut();
        let map = between(lead, sides);
        let Some(scale) = scales(sides, map.as_ref(), look.zoom).get(nth).copied() else { return };
        self.look = Some(centred(sides, map.as_ref(), &look, nth, (from.0 - by.0 / scale, from.1 - by.1 / scale)));
    }

    fn middle(&self, lead: &Lead, nth: usize) -> Option<At> {
        let sides = self.sides.borrow();
        middles(&sides, between(lead, &sides).as_ref(), &self.look(lead.id)).get(nth).copied()
    }
}

/// A part of a figure as a lead shows it: its picture, the part, and the outlines drawn over it.
pub(crate) struct Shown<'a> {
    pub figure: &'a Figure,
    pub rect: [usize; 4],
    pub outlines: Vec<Vec<[f32; 2]>>,
}

impl Workspace {
    /// The open lead and how its pictures are looked at, when there is one.
    fn compared<T>(&mut self, act: impl FnOnce(&mut Compared, &Lead) -> T) -> Option<T> {
        let lk = self.lib.as_mut()?.picturing.as_mut()?;
        let lead = lk.open_lead()?.clone();
        Some(act(&mut lk.compared, &lead))
    }

    /// The pictures of the open lead, each in a room `wide` across, in the middle of which they stand while they fit.
    pub(crate) fn lead_pictures(&self, compared: &Compared, folder: &Path, lead: &Lead, shown: Vec<Shown>, wide: f32, tall: f32, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let size = |one: &Shown| ((one.rect[2] - one.rect[0]).max(1) as f32, (one.rect[3] - one.rect[1]).max(1) as f32);
        let fit = |one: &Shown| (wide / size(one).0).min(tall / size(one).1).min(MOST_FIT);
        let high = shown.iter().map(|one| size(one).1 * fit(one)).fold(LEAST_TALL.min(tall), f32::max);
        // Where the rooms were in the window is kept: the pointer is told by it between two drawings.
        let before: Vec<Rc<Cell<Bounds<Pixels>>>> = compared.sides.borrow().iter().map(|side| side.bounds.clone()).collect();
        let sides: Vec<Side> = shown.iter().enumerate().map(|(nth, one)| Side { size: size(one), room: (wide, high), fit: fit(one), bounds: before.get(nth).cloned().unwrap_or_default() }).collect();
        compared.sides.replace(sides.clone());
        let map = between(lead, &sides);
        let look = compared.look(lead.id);
        let (scales, middles) = (scales(&sides, map.as_ref(), look.zoom), middles(&sides, map.as_ref(), &look));
        let held = compared.hand.is_some();
        shown.into_iter().enumerate().map(|(nth, one)| {
            let (side, scale, middle) = (&sides[nth], scales[nth], middles[nth]);
            let bounds = side.bounds.clone();
            let picture = crate::audit_pictures::panel_at(folder, one.figure, one.rect, scale, one.outlines);
            div().id(("lead-picture", nth)).relative().flex_none().w(px(wide)).h(px(high)).overflow_hidden().rounded(px(4.))
                .when(look.zoom > 1.01, |d| d.bg(Theme::bg_sunken()).cursor(if held { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
                .child(canvas(move |now, _, _| bounds.set(now), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .child(div().absolute().left(px(wide / 2. - middle.0 * scale)).top(px(high / 2. - middle.1 * scale)).child(picture))
                .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| this.lead_wheel(nth, event, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    this.compared(|compared, lead| if event.click_count == 2 {
                        compared.hand = None;
                        compared.twice(lead, nth, event.position);
                    } else if compared.zoom(lead.id) > 1.01 {
                        compared.hand = compared.middle(lead, nth).map(|at| (nth, event.position, at));
                    });
                    cx.notify();
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| if this.compared(|compared, _| compared.hand.take().is_some()) == Some(true) { cx.notify() }))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    let moved = this.compared(|compared, lead| {
                        let Some((nth, from, at)) = compared.hand else { return false };
                        // The button was let go where this could not hear it.
                        if event.pressed_button != Some(MouseButton::Left) { compared.hand = None } else { compared.carry(lead, nth, at, (f32::from(event.position.x - from.x), f32::from(event.position.y - from.y))) }
                        true
                    });
                    if moved == Some(true) { cx.notify() }
                }))
        }).collect()
    }

    fn lead_wheel(&mut self, nth: usize, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let zooms = event.modifiers.secondary() || event.modifiers.control;
        let taken = self.compared(|compared, lead| {
            let zoom = compared.zoom(lead.id);
            if zooms {
                let about = compared.about(nth, event.position);
                compared.zoom_to(lead, zoom * (dy / 240.).exp(), nth, about);
            } else if zoom > 1.01 && let Some(at) = compared.middle(lead, nth) {
                // A wheel that only turns one way moves sideways with Shift held.
                compared.carry(lead, nth, at, if event.modifiers.shift && dx == 0. { (dy, 0.) } else { (dx, dy) });
            } else {
                return false;
            }
            true
        });
        if taken == Some(true) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The zoom's buttons for the head of the open lead.
    pub(crate) fn lead_tools(&self, compared: &Compared, lead: &Lead, cx: &mut Context<Self>) -> Div {
        let more = if lead.first == lead.second { tf!("双击，放大到框出的地方", "Double-click to go to what is outlined") } else { tf!("两张一起放大，始终对着同一处；双击，放大到相同的地方", "Both go together and stay at the same place; double-click to go to what they share") };
        zoom_tools("lead", compared.zoom(lead.id), more, &self.settings.shortcuts, |zoom| Box::new(self.on_alone(Cmd::Audit(Do::Picture(Act::Zoom(zoom))), cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{back, between, centred, filled, fitted, larger, middles, scales, there, Look, Side};
    use std::rc::Rc;
    use wisp_core::audit::pictures::Lead;
    use wisp_core::audit::reuse::Match;

    fn side(size: (f32, f32), fit: f32) -> Side {
        Side { size, room: (400., 300.), fit, bounds: Rc::default() }
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.2 && (a.1 - b.1).abs() < 0.2
    }

    /// The second panel is the first's right half, mirrored and at half the size.
    fn lead() -> Lead {
        let found = Match { outline_1: vec![[200., 0.], [400., 0.], [400., 300.], [200., 300.]], outline_2: vec![[100., 0.], [0., 0.], [0., 150.], [100., 150.]], mirrored: true, ..Default::default() };
        Lead { id: 4, first: 1, second: 2, found: Some(found), ..Default::default() }
    }

    #[test]
    fn a_place_of_one_is_the_place_that_agrees_in_the_other() {
        let sides = [side((400., 300.), 1.), side((100., 150.), 2.)];
        let map = between(&lead(), &sides).unwrap();
        assert!(near(there(&map, (300., 100.)), (50., 50.)) && near(there(&map, (400., 300.)), (0., 150.)) && near(back(&map, (50., 50.)), (300., 100.)));
        // Turned a quarter.
        let turned = fitted(&[[0., 0.], [10., 0.], [10., 20.], [0., 20.]], &[[20., 0.], [20., 10.], [0., 10.], [0., 0.]]).unwrap();
        assert!(near(there(&turned, (5., 5.)), (15., 5.)));
        // Outlines that say nothing: by the sizes. One picture: nothing to go together with.
        assert!(fitted(&[[0., 0.], [1., 1.], [2., 2.]], &[[0., 0.], [1., 1.], [2., 2.]]).is_none() && fitted(&[[0., 0.]], &[[0., 0.]]).is_none());
        let plain = between(&Lead::default(), &sides).unwrap();
        assert!(near(there(&plain, (400., 300.)), (100., 150.)) && between(&lead(), &sides[..1]).is_none());
    }

    #[test]
    fn both_are_made_larger_about_the_same_place() {
        let sides = [side((400., 300.), 1.), side((100., 150.), 2.)];
        let map = between(&lead(), &sides);
        let map = map.as_ref();
        let look = Look { lead: 4, zoom: 1., at: (200., 150.) };
        // As they fit, each by itself and in the middle; larger, what they share is of one size.
        assert_eq!((scales(&sides, map, 1.), middles(&sides, map, &look)), (vec![1., 2.], vec![(200., 150.), (50., 75.)]));
        let wide = scales(&sides, map, 3.);
        assert!((wide[0] - 3.).abs() < 0.01 && (wide[1] - 6.).abs() < 0.01, "{wide:?}");
        // The place under the pointer stays there, and the other picture shows the one that agrees with it.
        let to = larger(&sides, map, &look, 3., 0, (100., -30.));
        let middle = middles(&sides, map, &to);
        assert!(near((middle[0].0 + 100. / 3., middle[0].1 - 30. / 3.), (300., 120.)) && near(middle[1], there(map.unwrap(), middle[0])), "{middle:?}");
        // The same from the other picture, whose room has the pointer.
        let to = larger(&sides, map, &to, 4., 1, (0., 0.));
        assert!(near(middles(&sides, map, &to)[1], middle[1]));
        // Any place of them may be in the middle, so that both stand at the same one to the edge; a picture by itself shows no
        // ground beside it.
        let edge = centred(&sides, map, &to, 1, (0., 75.));
        assert!(near(edge.at, (400., 150.)) && near(middles(&sides, map, &edge)[1], (0., 75.)));
        assert!(near(centred(&sides, map, &to, 0, (-500., 9999.)).at, (0., 300.)));
        assert!(near(centred(&sides[..1], None, &to, 0, (-500., 9999.)).at, (50., 300. - 37.5)));
        // Moved by the second, the first does not go on where the second ends.
        assert!(near(centred(&sides, map, &to, 1, (500., 75.)).at, (200., 150.)));
        assert_eq!(middles(&sides, map, &larger(&sides, map, &to, 0.1, 0, (0., 0.))), vec![(200., 150.), (50., 75.)]);
        assert_eq!(larger(&sides, map, &to, 99., 0, (0., 0.)).zoom, 8.);
        // A double click fills the room with what is outlined, when that is larger than it stands.
        let close = filled(&sides, map, &look, [300., 100., 340., 130.]).unwrap();
        assert!((close.zoom - 8.).abs() < 0.01 && near(close.at, (320., 115.)));
        assert!(filled(&sides, map, &look, [0., 0., 400., 300.]).is_none());
    }
}
