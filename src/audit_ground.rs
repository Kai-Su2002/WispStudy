//! A figure in a room of its own, in which it is made larger and moved: where the panels are settled (`audit_pictures.rs`)
//! and beside the leads (`audit_where.rs`). The wheel with ⌘ or Ctrl, a pinch, the buttons and the keys make it larger, a
//! double click goes to a panel and back. Larger than its room it goes with the wheel, with the middle button and with the
//! ground beside it. A place is one of the room's unless it is said to be one of the figure, which is in the figure's pixels.

use crate::app::Workspace;
use crate::audit_pictures::Zoom;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// The ground around the figure, with room for the numbers that hang outside its frames.
pub(crate) const GROUND: f32 = 18.;
/// A step of the zoom's buttons and keys; the most of the window's pixels one of a figure's own is made, and the most when
/// it fits.
pub(crate) const ZOOM_STEP: f32 = 1.4;
pub(crate) const ZOOM_MOST: f32 = 8.;
const FIT_MOST: f32 = 1.5;
/// How much larger a double click makes a figure beside its panels.
pub(crate) const SPOT: f32 = 3.;

type At = (f32, f32);

/// Where a figure of this size stands in its room, when it would stand at `at`: in the middle while it fits, else with
/// no more ground beside it than there is around one that fits.
pub(crate) fn placed(size: At, room: At, at: At) -> At {
    let one = |size: f32, room: f32, at: f32| if size + 2. * GROUND <= room + 0.5 { (room - size) / 2. } else { at.clamp(room - size - GROUND, GROUND) };
    (one(size.0, room.0, at.0), one(size.1, room.1, at.1))
}

/// Which figure a hand is on: the one whose panels are settled, or one of those the open lead is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    Settled,
    Lit(usize),
}

/// How much larger than it fits a figure is, and where its corner stands in the room it has; how it was last drawn (the
/// room, the scale it fits at, and where the room is in the window); and where a hand holds it to move it.
pub(crate) struct Ground {
    pub zoom: f32,
    pub pan: At,
    pub room: Cell<At>,
    pub fits: Cell<f32>,
    pub place: Rc<Cell<Bounds<Pixels>>>,
    pub hand: Option<(Point<Pixels>, At)>,
}

impl Default for Ground {
    fn default() -> Ground {
        Ground { zoom: 1., pan: (0., 0.), room: Cell::new((0., 0.)), fits: Cell::new(0.), place: Rc::new(Cell::new(Bounds::default())), hand: None }
    }
}

impl Ground {
    /// The scale a figure fits a room at.
    pub fn fit(size: At, room: At) -> f32 {
        ((room.0 - 2. * GROUND) / size.0.max(1.)).min((room.1 - 2. * GROUND) / size.1.max(1.)).min(FIT_MOST)
    }

    /// The room the figure is drawn in from now on.
    pub fn lay(&self, size: At, room: At) {
        self.room.set(room);
        self.fits.set(Self::fit(size, room).max(0.001));
    }

    /// As it fits.
    pub fn reset(&mut self) {
        (self.zoom, self.pan, self.hand) = (1., (0., 0.), None);
    }

    pub fn scale(&self) -> f32 {
        self.fits.get() * self.zoom
    }

    /// Where the figure's corner stands.
    pub fn corner(&self, size: At) -> At {
        let scale = self.scale();
        placed((size.0 * scale, size.1 * scale), self.room.get(), self.pan)
    }

    /// A place of the window.
    pub fn about(&self, at: Point<Pixels>) -> At {
        let origin = self.place.get().origin;
        (f32::from(at.x - origin.x), f32::from(at.y - origin.y))
    }

    /// The place of the figure under a place.
    pub fn under(&self, size: At, at: At) -> At {
        let (corner, scale) = (self.corner(size), self.scale().max(1e-6));
        ((at.0 - corner.0) / scale, (at.1 - corner.1) / scale)
    }

    fn most(&self) -> f32 {
        (ZOOM_MOST / self.fits.get()).max(1.)
    }

    /// Make the figure so much larger than it fits, the place `about` staying where it is.
    pub fn zoom_to(&mut self, size: At, to: f32, about: At) {
        if self.fits.get() <= 0. { return }
        let (at, was) = (self.corner(size), self.scale());
        self.zoom = to.clamp(1., self.most());
        let now = self.scale();
        self.pan = (about.0 - (about.0 - at.0) * now / was, about.1 - (about.1 - at.1) * now / was);
        self.pan = self.corner(size);
    }

    /// A button or a key: about the middle of a box of the figure when that is in view, else of the room.
    pub fn step(&mut self, size: At, to: Zoom, about: Option<[f32; 4]>) {
        let (room, corner, scale) = (self.room.get(), self.corner(size), self.scale());
        let middle = about.map(|[x0, y0, x1, y1]| (corner.0 + (x0 + x1) / 2. * scale, corner.1 + (y0 + y1) / 2. * scale)).filter(|(x, y)| *x > 0. && *y > 0. && *x < room.0 && *y < room.1).unwrap_or((room.0 / 2., room.1 / 2.));
        let zoom = match to {
            Zoom::In => self.zoom * ZOOM_STEP,
            Zoom::Out => self.zoom / ZOOM_STEP,
            _ => 1.,
        };
        self.zoom_to(size, zoom, middle);
    }

    /// How much larger than it fits the figure is when a box of it fills the room.
    fn filled(&self, [x0, y0, x1, y1]: [f32; 4]) -> f32 {
        let room = self.room.get();
        (((room.0 - 4. * GROUND) / (x1 - x0).max(1.)).min((room.1 - 4. * GROUND) / (y1 - y0).max(1.)) / self.fits.get()).clamp(1., self.most())
    }

    fn sees(&self, size: At, [x0, y0, x1, y1]: [f32; 4]) -> bool {
        let (at, room, scale) = (self.corner(size), self.room.get(), self.scale());
        at.0 + x0 * scale >= 0. && at.1 + y0 * scale >= 0. && at.0 + x1 * scale <= room.0 && at.1 + y1 * scale <= room.1
    }

    /// A box of the figure in the middle of the room: as large as fits there, or at the size the figure has, and then only
    /// when it is not in view.
    pub fn look_at(&mut self, size: At, of: [f32; 4], larger: bool) {
        if self.fits.get() <= 0. { return }
        if larger { self.zoom = self.filled(of) }
        if larger || !self.sees(size, of) {
            let (room, scale) = (self.room.get(), self.scale());
            self.pan = (room.0 / 2. - (of[0] + of[2]) / 2. * scale, room.1 / 2. - (of[1] + of[3]) / 2. * scale);
        }
        self.pan = self.corner(size);
    }

    /// The same for what is to be seen whole: a figure too large for that is made smaller until it is, and one in view is
    /// left as it is.
    pub fn bring(&mut self, size: At, of: [f32; 4]) {
        if self.zoom <= 1. || self.fits.get() <= 0. || self.sees(size, of) { return }
        self.zoom = self.zoom.min(self.filled(of));
        self.look_at(size, of, false);
    }

    /// The wheel over it: with ⌘ or Ctrl (a pinch comes as the wheel with Ctrl) it is made larger about the pointer, and
    /// once it is larger than its room the wheel moves it. Whether it did either: one that fits leaves the wheel to the page.
    pub fn wheel(&mut self, size: At, event: &ScrollWheelEvent) -> bool {
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.secondary() || event.modifiers.control {
            let about = self.about(event.position);
            self.zoom_to(size, self.zoom * (dy / 240.).exp(), about);
            return true;
        }
        if self.zoom <= 1. { return false }
        // A wheel that only turns one way moves sideways with Shift held.
        let (dx, dy) = if event.modifiers.shift && dx == 0. { (dy, 0.) } else { (dx, dy) };
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.pan = self.corner(size);
        true
    }

    /// The hand that holds it moved, or let go where this could not hear it. Whether one held it.
    pub fn carry(&mut self, size: At, event: &MouseMoveEvent) -> bool {
        let Some((from, pan)) = self.hand else { return false };
        if event.pressed_button.is_none() { self.hand = None } else {
            self.pan = (pan.0 + f32::from(event.position.x - from.x), pan.1 + f32::from(event.position.y - from.y));
            self.pan = self.corner(size);
        }
        true
    }
}

impl Workspace {
    /// A figure's ground with the figure's size, when that figure is on show.
    fn ground(&mut self, which: Which) -> Option<(&mut Ground, At)> {
        self.lib.as_mut()?.picturing.as_mut()?.ground_of(which)
    }

    pub(crate) fn ground_wheel(&mut self, which: Which, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if self.ground(which).is_some_and(|(ground, size)| ground.wheel(size, event)) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn ground_carry(&mut self, which: Which, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.ground(which).is_some_and(|(ground, size)| ground.carry(size, event)) { cx.notify() }
    }
}
