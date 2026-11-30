//! A long page drawn by the rows in or near its view. A page of 写作 (a manuscript beside its version, read
//! through, 译文对照) or a conversation is a column of rows in a scrolled div; a frame used to build, lay out and
//! paint every row of it, though three or four are in view. Here a row that is out of view, and made of what it
//! was made of when it was last drawn (its `print`), stands as an empty block of the height it had then: nothing
//! of it is built, laid out or painted. The page keeps its height to the pixel, so its scroll handle, the place a
//! page is scrolled back to, a conversation following its answer to the bottom and every measure taken in terms
//! of the scrolled page go on as before (`docs/dev/app.md`, "What a frame keeps").
//!
//! What a row records of itself while it is painted (the tops of its units, the places search finds in it) is
//! recorded for it by its empty block too: the page says how (`Recording`), and the block plays back what the row
//! recorded the last time it was drawn, moved to where the block stands.
//!
//! A row is drawn whole when it is near the view (`band`: a view's height over and under it), when its print
//! changed (it is then measured again), and when the page says it is live (the pointer or the keyboard is in it, a
//! selection or a card stands in it, it is being gone to).

use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// What a row's empty block does in its row's place: what the row recorded, recorded again with the block's top
/// (in the scrolled page).
pub type Replay = Rc<dyn Fn(f32)>;

/// How a page's rows record themselves while painted, so their empty blocks can do the same: `mark` is told
/// before a row is painted, `taken` after, with what `mark` said and the row's top, and gives what the block plays.
#[derive(Clone)]
pub struct Recording {
    pub mark: Rc<dyn Fn() -> usize>,
    pub taken: Rc<dyn Fn(usize, f32) -> Replay>,
}

/// A row as it was last drawn whole: what it was made of, where it stood and how high it was, and what it recorded.
#[derive(Clone)]
struct Row {
    print: u64,
    top: f32,
    height: f32,
    replay: Option<Replay>,
    /// Asked for since the page's last `frame`.
    asked: bool,
}

/// The rows of one page, by an id that stays the row's from one frame to the next.
#[derive(Clone, Default)]
pub struct Rows {
    kept: Rc<RefCell<HashMap<u64, Row>>>,
    /// How the rows of the last frame were drawn: empty, and whole because new or made of something else since, live,
    /// or in the band (the `rows` debug step says it).
    drawn: Rc<std::cell::Cell<[usize; 4]>>,
}

/// The part of a scrolled page whose rows are drawn whole: what is in view and half a view's height over and under
/// it, in terms of the scrolled page. Everything, before the page was first laid out. A scroll is drawn with the
/// offset it comes to, so a row coming into view is drawn whole in the frame it shows in, however far the scroll
/// went: the wheel's offset is not yet held to the page's ends when the page is built, so it is held here, and a
/// scroll to the bottom waits for the layout that does it (`ScrollHandle::bottom_wanted`).
pub fn band(scroll: &ScrollHandle) -> Range<f32> {
    let height = f32::from(scroll.bounds().size.height);
    if height <= 0. { return f32::MIN..f32::MAX }
    let most = f32::from(scroll.max_offset().height).max(0.);
    let seen = if scroll.bottom_wanted() { most } else { (-f32::from(scroll.offset().y)).clamp(0., most) };
    seen - height / 2.0..seen + 1.5 * height
}

/// Where `bounds` stand in the scrolled page of `scroll`.
fn top_in(scroll: &ScrollHandle, bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.origin.y - scroll.bounds().origin.y - scroll.offset().y)
}

/// What a frame's look is made of besides a row's own words: the size of the text and the reading settings (设置 ›
/// 外观). A row's print holds it, so a change there has every row measured again.
pub fn look() -> u64 {
    crate::memo::key((crate::theme::ui_font(), f32::from(crate::theme::text_px(100.)).to_bits(), f32::from(crate::theme::body_line(100.)).to_bits(), f32::from(crate::theme::paragraph_gap(100.)).to_bits(), crate::i18n::is_english()))
}

impl Rows {
    /// Before a page's rows are asked for: rows no longer on the page since the last frame are forgotten.
    pub fn frame(&self) {
        let mut kept = self.kept.borrow_mut();
        kept.retain(|_, row| std::mem::take(&mut row.asked));
        self.drawn.set([0; 4]);
    }

    /// How the rows of the last frame were drawn: `[empty, whole as new or changed, whole as live, whole in the band]`.
    pub fn drawn(&self) -> [usize; 4] {
        self.drawn.get()
    }

    fn count(&self, how: usize) {
        let mut drawn = self.drawn.get();
        drawn[how] += 1;
        self.drawn.set(drawn);
    }

    /// Whether the row `id`, made of `print`, would stand as an empty block (out of `band`, drawn whole before with
    /// the same print, not `live`). The test of `row` without drawing.
    pub fn stands_empty(&self, id: u64, print: u64, live: bool, band: &Range<f32>) -> bool {
        !live && self.kept.borrow().get(&id).is_some_and(|row| row.print == print && (row.top + row.height < band.start || row.top > band.end))
    }

    /// The row `id` of a page scrolled by `scroll`: `build` drawn whole and measured, or the empty block of its height.
    pub fn row(&self, scroll: &ScrollHandle, id: u64, print: u64, live: bool, recording: Option<&Recording>, build: impl FnOnce() -> AnyElement) -> AnyElement {
        let band = band(scroll);
        let known = self.kept.borrow().get(&id).is_some_and(|row| row.print == print);
        self.count(if self.stands_empty(id, print, live, &band) { 0 } else if !known { 1 } else if live { 2 } else { 3 });
        if self.stands_empty(id, print, live, &band) {
            let mut kept = self.kept.borrow_mut();
            let row = kept.get_mut(&id).expect("a row that stands empty was drawn before");
            row.asked = true;
            let (height, replay) = (row.height, row.replay.clone());
            let (rows, scroll) = (self.kept.clone(), scroll.clone());
            let block = canvas(|_, _, _| (), move |bounds, _, window, _| {
                let top = top_in(&scroll, bounds);
                if let Some(row) = rows.borrow_mut().get_mut(&id) { row.top = top }
                if let Some(replay) = &replay { replay(top) }
                // Laid out in view after all (the page was scrolled by something its build could not see): drawn whole in the next frame.
                if bounds.intersects(&scroll.bounds()) { window.request_animation_frame() }
            });
            return div().flex_none().h(px(height)).child(block.size_full()).into_any_element();
        }
        if let Some(row) = self.kept.borrow_mut().get_mut(&id) { row.asked = true }
        let marked = Rc::new(std::cell::Cell::new(0));
        let start = recording.map(|recording| {
            let (mark, marked) = (recording.mark.clone(), marked.clone());
            canvas(|_, _, _| (), move |_, _, _, _| marked.set(mark())).absolute().top_0().left_0().size_full()
        });
        let (rows, scroll, taken) = (self.kept.clone(), scroll.clone(), recording.map(|recording| recording.taken.clone()));
        let end = canvas(|_, _, _| (), move |bounds, _, _, _| {
            let top = top_in(&scroll, bounds);
            let replay = taken.as_ref().map(|taken| taken(marked.get(), top));
            rows.borrow_mut().insert(id, Row { print, top, height: f32::from(bounds.size.height), replay, asked: true });
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div().relative().children(start).child(build()).child(end).into_any_element()
    }

    /// How many rows are known, and how many of them stood empty in the last frame drawn (`stands_empty`).
    #[cfg(test)]
    fn len(&self) -> usize {
        self.kept.borrow().len()
    }

    #[cfg(test)]
    fn known(&self, id: u64, print: u64, top: f32, height: f32) {
        self.kept.borrow_mut().insert(id, Row { print, top, height, replay: None, asked: true });
    }
}

#[cfg(test)]
mod tests {
    use super::Rows;

    #[test]
    fn a_row_stands_empty_only_out_of_the_band_and_as_it_was() {
        let rows = Rows::default();
        let band = 1000.0..3000.0;
        // Never drawn: drawn whole, wherever it is.
        assert!(!rows.stands_empty(1, 7, false, &band));
        rows.known(1, 7, 0., 400.);
        rows.known(2, 7, 900., 400.);
        rows.known(3, 7, 3100., 400.);
        rows.known(4, 7, 2900., 400.);
        assert!(rows.stands_empty(1, 7, false, &band), "above the band");
        assert!(!rows.stands_empty(2, 7, false, &band), "reaches into it");
        assert!(rows.stands_empty(3, 7, false, &band), "under it");
        assert!(!rows.stands_empty(4, 7, false, &band), "begins in it");
        // Made of something else since: drawn whole and measured again.
        assert!(!rows.stands_empty(1, 8, false, &band));
        // Live (the pointer in it, a card over it): drawn whole.
        assert!(!rows.stands_empty(3, 7, true, &band));
    }

    #[test]
    fn rows_not_asked_for_in_a_frame_are_forgotten() {
        let rows = Rows::default();
        rows.known(1, 7, 0., 400.);
        rows.known(2, 7, 400., 400.);
        rows.frame();
        assert_eq!(rows.len(), 2);
        // A frame that asks for row 2 alone: row 1 left the page.
        let band = 5000.0..6000.0;
        assert!(rows.stands_empty(2, 7, false, &band));
        rows.kept.borrow_mut().get_mut(&2).unwrap().asked = true;
        rows.frame();
        assert_eq!(rows.len(), 1);
    }
}
