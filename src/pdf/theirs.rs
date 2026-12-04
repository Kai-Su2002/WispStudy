//! The words of a translation, where a view shows the pages translated (`Shows::Theirs`), selected and copied as any
//! text is (#554): a drag from one paragraph to another, over a page's foot and past the view's edge, where the
//! pages scroll on; a double click a word, a third the paragraph; ⌘C / Ctrl+C, or 复制 under it. It is a selection
//! apart from the one of the page's own glyphs (`Selection`): what stands there are other words, so the marks, the
//! quotations and the conversation, which go by the original's, are not offered for it. Only one of the two is
//! there at a time. A paragraph not translated yet shows the page itself, and is selected as that is.

use super::*;
use crate::select::{index_at, place_in, word_at};

/// A place in a translation: its 0-based page, the paragraph among the page's (`FacingPiece`), the byte of its words.
type Place = (usize, usize, usize);

/// What is selected of a translation, from where the pointer went down to where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Taken {
    anchor: Place,
    focus: Place,
}

impl Taken {
    fn ends(&self) -> (Place, Place) {
        if self.anchor <= self.focus { (self.anchor, self.focus) } else { (self.focus, self.anchor) }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }

    /// What it takes of a paragraph's words; nothing of one it does not reach.
    pub(super) fn of(&self, page: usize, piece: usize, text: &str) -> Option<std::ops::Range<usize>> {
        let (first, last) = self.ends();
        let here = (page, piece);
        if here < (first.0, first.1) || here > (last.0, last.1) { return None }
        let range = if here == (first.0, first.1) { first.2 } else { 0 }..if here == (last.0, last.1) { last.2 } else { text.len() };
        // A paragraph translated anew since has other words.
        (range.start < range.end && text.get(range.clone()).is_some()).then_some(range)
    }
}

/// How far a point is from a box, in the box's own measure: nothing inside it.
fn away(rect: [f32; 4], (x, y): (f32, f32)) -> f32 {
    let (dx, dy) = ((rect[0] - x).max(x - rect[2]).max(0.), (rect[1] - y).max(y - rect[3]).max(0.));
    dx.hypot(dy)
}

impl PdfView {
    /// The translated paragraph of a 0-based page nearest to a point of it, and how far that is.
    fn theirs_near(&self, page: usize, at: (f32, f32)) -> Option<(usize, f32)> {
        let pieces = self.facing.as_ref()?.get(&page)?;
        pieces.iter().enumerate().filter(|(_, piece)| piece.text.is_some()).map(|(n, piece)| (n, away(piece.rect, at))).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The byte of a translated paragraph's words under a point of the window, as a view last drew them.
    fn theirs_byte(&self, page: usize, piece: usize, position: Point<Pixels>) -> Option<(SharedString, usize)> {
        let text = self.facing.as_ref()?.get(&page)?.get(piece)?.text.clone()?;
        let at = index_at(self.theirs_laid.get(&(self.held, page, piece))?, &text, position);
        Some((text, at))
    }

    /// The pointer went down at a point of a page in a view. On a translated paragraph of a view that shows the
    /// translation, what is selected begins there, and the page's own glyphs under it are left alone.
    pub(super) fn press_theirs(&mut self, pane: usize, (page, x, y): (usize, f32, f32), event: &MouseDownEvent) -> bool {
        if self.shown().get(pane).is_none_or(|view| view.shows != Shows::Theirs) { return false }
        let Some((piece, _)) = self.theirs_near(page, (x, y)).filter(|(_, away)| *away <= 2.) else { return false };
        let Some((text, at)) = self.theirs_byte(page, piece, event.position) else { return false };
        let range = match event.click_count {
            0 | 1 => at..at,
            2 => word_at(&text, at),
            _ => 0..text.len(),
        };
        self.theirs = Some(Taken { anchor: (page, piece, range.start), focus: (page, piece, range.end) });
        self.selecting = event.click_count < 2;
        true
    }

    /// The pointer at `position` in the window while a selection of the translation is drawn out: its end goes into the
    /// paragraph under the pointer, or the one nearest to it on that page.
    pub(super) fn reach_theirs(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(page) = self.nearest_page(self.held, position) else { return };
        let Some((piece, _)) = self.point_on(self.held, page, position).and_then(|at| self.theirs_near(page, at)) else { return };
        let Some((_, at)) = self.theirs_byte(page, piece, position) else { return };
        if let Some(taken) = self.theirs.as_mut().filter(|taken| taken.focus != (page, piece, at)) {
            taken.focus = (page, piece, at);
            cx.notify();
        }
    }

    /// The words selected of the translation, a line to a paragraph.
    pub(super) fn theirs_text(&self) -> Option<String> {
        let (taken, facing) = (self.theirs?, self.facing.as_ref()?);
        let (first, last) = taken.ends();
        let parts: Vec<&str> = (first.0..=last.0).filter_map(|page| Some((page, facing.get(&page)?))).flat_map(|(page, pieces)| pieces.iter().enumerate().filter_map(move |(n, piece)| {
            let text = piece.text.as_ref()?;
            text.get(taken.of(page, n, text)?)
        })).collect();
        let text = parts.join("\n");
        (!text.trim().is_empty()).then_some(text)
    }

    /// 复制, under where the selection of the translation ends.
    pub(super) fn theirs_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selecting { return None }
        self.theirs_text()?;
        let (_, (page, piece, at)) = self.theirs?.ends();
        let rect = self.facing.as_ref()?.get(&page)?.get(piece)?.rect;
        let [left, top, _, foot] = self.on_sheet(page, rect)?;
        // Where its last word stands in the paragraph, as last drawn; else under the paragraph.
        let (right, below) = self.theirs_laid.get(&(self.held, page, piece)).and_then(|layout| place_in(layout, at)).map_or((0., foot - top), |place| (f32::from(place.x), f32::from(place.y)));
        Some(
            div()
                .id("pdf-theirs-bar")
                .absolute()
                .left(px((left + right - 24.).clamp(8., (self.width - 80.).max(8.))))
                .top(px((top + below + 6.).clamp(8., (self.height - 48.).max(8.))))
                .p(px(3.))
                .rounded(px(8.))
                .bg(Theme::bg_body())
                .border_1()
                .border_color(Theme::line_strong())
                .shadow(crate::theme::shadow_card())
                .text_size(text_px(12.))
                .occlude()
                // A press on the bar is not a press on the page.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().id("pdf-theirs-copy").flex().items_center().h(text_px(26.)).px(px(9.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).child(t("复制")).on_click(cx.listener(|this, _, _, cx| this.copy(cx))))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Taken, away};

    #[test]
    fn a_selection_of_the_translation_goes_over_paragraphs_and_pages() {
        // Drawn upwards: from the third paragraph of page 2 back into the second of page 1.
        let taken = Taken { anchor: (1, 2, 6), focus: (0, 1, 3) };
        assert_eq!((taken.of(0, 0, "根毛"), taken.of(0, 1, "根毛长"), taken.of(0, 5, "根毛")), (None, Some(3..9), Some(0..6)));
        assert_eq!((taken.of(1, 0, "根"), taken.of(1, 2, "根毛长"), taken.of(1, 3, "根")), (Some(0..3), Some(0..6), None));
        // Within one paragraph; nothing where it only touches; words changed since are not cut within a letter.
        let one = Taken { anchor: (0, 0, 3), focus: (0, 0, 6) };
        assert_eq!((one.of(0, 0, "根毛长"), one.of(0, 0, "ab根")), (Some(3..6), None));
        assert!(Taken { anchor: (0, 0, 3), focus: (0, 0, 3) }.is_empty() && Taken { anchor: (0, 0, 9), focus: (0, 1, 0) }.of(0, 1, "根").is_none());
    }

    #[test]
    fn the_paragraph_nearest_is_the_one_the_pointer_is_in_or_by() {
        let rect = [10., 10., 110., 30.];
        assert_eq!((away(rect, (50., 20.)), away(rect, (50., 34.)), away(rect, (7., 6.))), (0., 4., 5.));
    }
}
