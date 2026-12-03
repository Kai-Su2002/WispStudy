//! Draws an answer of the assistant: the blocks `wisp_core::markdown` reads
//! from its Markdown, one under the other. Lists are set tight, tables as
//! rows whose columns are as wide as their words need, links open in the browser. Where the answer
//! cites (`[P3 p.5 "…"]`), a click is handed to whoever asked for it, and so is the pointer resting on a
//! citation (`Hover`: the card under it, `cite_card`). A closed block of Mermaid is drawn as the diagram it
//! describes (`diagram`).

use crate::theme::{self, Theme, text_px};
use gpui::{prelude::FluentBuilder, *};
use std::rc::Rc;
use wisp_core::ai::{self, Citation};
use wisp_core::markdown::{Align, Block, Marker, Rich, parse};
use wisp_core::mermaid;

/// What a click on a citation does.
pub type OnCite = Rc<dyn Fn(&Citation, &mut Window, &mut App)>;

/// What the citations of an answer do: a click on one goes to its paper, and whoever draws the card under the one
/// the pointer is on is told where that is.
#[derive(Clone)]
pub struct Citing {
    pub click: OnCite,
    pub hover: Option<OnHover>,
}

/// The citation the pointer is on in an answer: which answer (the `id` it was drawn with), the paper named under
/// the pointer (`[P7, P8]` names two, each over its own label), where it is written, and the box from the top of
/// its first line to the bottom of its last, in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Hovered {
    pub answer: String,
    pub citation: Citation,
    /// The piece of the answer's text (in the order `texts` gives them) and its bytes there.
    pub at: (usize, std::ops::Range<usize>),
    pub line: Bounds<Pixels>,
}

impl Hovered {
    /// The same citation of the same answer, wherever it is drawn now.
    pub fn same(&self, other: &Hovered) -> bool {
        self.answer == other.answer && self.at == other.at && self.citation == other.citation
    }
}

/// What the pointer did about an answer's citations.
#[derive(Clone, Debug, PartialEq)]
pub enum Hover {
    /// It moved onto a citation, or off all of them (or held a button down, as a selection is made).
    Moved(Option<Hovered>),
    /// It stayed where it was while the answer was drawn anew under it (scrolled, or written on): the citation now
    /// under it, which is a card's own only if it is the one the card was for.
    Drawn(Option<Hovered>),
    /// A button was pressed over the answer: the citation clicked leads away, and its card is done.
    Pressed,
}

/// Who is told what the pointer did about the citations of an answer, by the answer's id.
pub type OnHover = Rc<dyn Fn(&str, Hover, &mut Window, &mut App)>;

/// A place in an answer's text: which of its pieces (in the order `texts` gives them), and the byte in it. The
/// pieces are read in the engine (`wisp_core::markdown`), which ties a manuscript's preview to its text with them.
pub use wisp_core::markdown::{Place, text_between, texts};

/// What the pointer did over an answer's text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Down,
    /// Moved with the button held.
    Drag,
    Up,
    /// A double click: the word there is selected at once.
    Word,
}

/// Where a selection was drawn, in the window: the top left of its first
/// character, the top left of the place it ends and the height of that
/// line, and the top left and the size of the whole text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub start: Point<Pixels>,
    pub end: Point<Pixels>,
    pub line: Pixels,
    pub origin: Point<Pixels>,
    pub size: Size<Pixels>,
}

/// Where `place` was drawn among the pieces laid out, in the window, and the height of its line. None for a piece
/// not laid out in this frame.
fn drawn_at(layouts: &[Option<TextLayout>], (piece, byte): Place) -> Option<(Point<Pixels>, Pixels)> {
    let layout = layouts.get(piece)?.as_ref()?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.position_for_index(byte.min(layout.len())).map(|point| (point, layout.line_height())))).ok().flatten()
}

/// Who is told where a stretch of text came to be drawn, each frame once it is laid out.
pub type OnDrawn = Rc<dyn Fn(Drawn, &mut Window, &mut App)>;

/// Selecting in an answer: the stretch selected (from, to, in order), who
/// is told where the pointer goes, and who is told where the stretch was
/// drawn (each frame, once it is laid out).
#[derive(Clone)]
pub struct Selecting {
    pub selected: Option<(Place, Place)>,
    /// Stretches drawn on a tint of their own (the words a comment is about in a manuscript read through): from, to, tint.
    pub marks: Vec<(Place, Place, Hsla)>,
    /// The stretch whose place `drawn` is told, when it is not the one selected (the words of a comment whose card is open).
    pub spot: Option<(Place, Place)>,
    pub pointer: Rc<dyn Fn(Pointer, Place, &mut Window, &mut App)>,
    pub drawn: OnDrawn,
}

/// What is drawn with: an id that keeps the links of this text apart from
/// those of another, a count of the links so far, what a citation does,
/// and the layouts of the pieces drawn so far, for finding the pointer in them:
/// none for a piece drawn as something other than its text (a diagram).
struct Draw<'a> {
    id: &'a str,
    links: usize,
    /// The diagrams and formulas so far: what keeps the buttons of one apart from those of the next.
    diagrams: usize,
    cite: Option<Citing>,
    /// Each paper cited so far, where its label stands: the piece, the bytes of it a click on that paper takes, and the citation.
    cited: Vec<(usize, std::ops::Range<usize>, Citation)>,
    selected: Option<(Place, Place)>,
    marks: Vec<(Place, Place, Hsla)>,
    layouts: Vec<Option<TextLayout>>,
    /// How much larger than an answer's the text around is set, in pixels: the headings are larger by as much, and stand further from what is over them.
    lift: f32,
}

/// The size an answer's text is set in, which the sizes of its headings are chosen for.
const ANSWER_SIZE: f32 = 14.;

/// The blocks `text` reads as (`wisp_core::markdown::parse`), kept for the next frame (`memo.rs`): a manuscript's
/// paragraphs and an answer that is not being written stand as they were, and their Markdown is not read again.
/// An answer being streamed is a new text with every piece, read once each; the memo is bounded by how much text
/// it holds, so those go as it fills.
pub fn parsed(text: &str) -> Rc<Vec<Block>> {
    crate::memo!(PARSED: Rc<Vec<Block>>, 1 << 22);
    PARSED.with(|memo| memo.get_weighed(crate::memo::key(text), text.len(), || Rc::new(parse(text))))
}

/// `text` as elements.
pub fn render(id: &str, text: &str, cite: Option<Citing>, selecting: Option<Selecting>) -> Div {
    render_lifted(id, text, cite, selecting, 0.)
}

/// `text` as a page to read through, its words set in `size`: a heading keeps its distance from the words, so
/// the lowest one is never smaller than they are, and has more room over it than under it.
pub fn render_page(id: &str, text: &str, size: f32) -> Div {
    render_page_selecting(id, text, size, None)
}

/// `render_page` whose words can be selected, and some of them tinted (a manuscript read through).
pub fn render_page_selecting(id: &str, text: &str, size: f32, selecting: Option<Selecting>) -> Div {
    render_lifted(id, text, None, selecting, size - ANSWER_SIZE).text_size(text_px(size))
}

/// `render_page` for a translated block: draws sentence-level tint `marks`, reports the `Place` under the pointer
/// on hover (`None` when leaving), and reports the `Place` clicked to open inline editing at that sentence. `spot`
/// is a stretch whose place is told each frame once it is drawn (the sentence hovered, which a card stands over).
pub fn render_page_interactive(
    id: &str,
    text: &str,
    size: f32,
    marks: Vec<(Place, Place, Hsla)>,
    spot: Option<((Place, Place), OnDrawn)>,
    on_hover_place: Rc<dyn Fn(Option<Place>, &mut Window, &mut App)>,
    on_click_place: Rc<dyn Fn(Option<Place>, &mut Window, &mut App)>,
) -> AnyElement {
    let mut draw = Draw { id, links: 0, diagrams: 0, cite: None, cited: vec![], selected: None, marks, layouts: vec![], lift: size - ANSWER_SIZE };
    let drawn = div().flex().flex_col().gap(theme::paragraph_gap(10.)).children(blocks(&parsed(text), &mut draw)).text_size(text_px(size));
    let layouts = Rc::new(draw.layouts);
    let measure = spot.map(|((from, to), told)| {
        let layouts = layouts.clone();
        canvas(
            move |bounds, window, cx| {
                if let (Some((start, _)), Some((end, line))) = (drawn_at(&layouts, from), drawn_at(&layouts, to)) { told(Drawn { start, end, line, origin: bounds.origin, size: bounds.size }, window, cx) }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    let drawn = drawn.children(measure);
    let place = move |position: Point<Pixels>| -> Option<Place> {
        let mut nearest: Option<((Pixels, Pixels), Place)> = None;
        for (at, layout) in layouts.iter().enumerate() {
            let Some(layout) = layout else { continue };
            let Ok(bounds) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.bounds())) else { continue };
            let (down, index) = if position.y < bounds.top() {
                (bounds.top() - position.y, 0)
            } else if position.y >= bounds.bottom() {
                (position.y - bounds.bottom(), layout.len())
            } else {
                (px(0.), layout.index_for_position(position).unwrap_or_else(|index| index))
            };
            let across = (bounds.left() - position.x).max(position.x - bounds.right()).max(px(0.));
            if nearest.is_none_or(|(best, _)| (down, across) < best) { nearest = Some(((down, across), (at, index))) }
        }
        nearest.map(|(_, place)| place)
    };
    let (place_move, hover_move) = (place.clone(), on_hover_place.clone());
    let hover_leave = on_hover_place;
    drawn
        .id(SharedString::from(format!("{id}-interactive")))
        .on_mouse_move(move |event, window, cx| hover_move(place_move(event.position), window, cx))
        .on_hover(move |hovered, window, cx| if !*hovered { hover_leave(None, window, cx) })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            on_click_place(place(event.position), window, cx);
        })
        .into_any_element()
}

fn render_lifted(id: &str, text: &str, cite: Option<Citing>, selecting: Option<Selecting>, lift: f32) -> Div {
    let (selected, marks) = selecting.as_ref().map_or((None, vec![]), |selecting| (selecting.selected, selecting.marks.clone()));
    let mut draw = Draw { id, links: 0, diagrams: 0, cite, cited: vec![], selected, marks, layouts: vec![], lift };
    let drawn = div().flex().flex_col().gap(theme::paragraph_gap(10.)).children(blocks(&parsed(text), &mut draw));
    let layouts = Rc::new(draw.layouts);
    let hovering = draw.cite.and_then(|citing| citing.hover).filter(|_| !draw.cited.is_empty()).map(|told| hover_layer(id.to_string(), layouts.clone(), Rc::new(draw.cited), told));
    let drawn = drawn.children(hovering);
    let Some(selecting) = selecting else { return drawn };
    // Where the pointer is among the pieces: in the one it is over, else at the near end of the one nearest above or below.
    // The cells of a table's row stand side by side: of pieces as near up and down, the one nearest across.
    let drawn_layouts = layouts.clone();
    let place = move |position: Point<Pixels>| -> Option<Place> {
        let mut nearest: Option<((Pixels, Pixels), Place)> = None;
        for (at, layout) in layouts.iter().enumerate() {
            let Some(layout) = layout else { continue };
            // A piece not laid out in this frame has no place to be found in.
            let Ok(bounds) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.bounds())) else { continue };
            let (down, index) = if position.y < bounds.top() {
                (bounds.top() - position.y, 0)
            } else if position.y >= bounds.bottom() {
                (position.y - bounds.bottom(), layout.len())
            } else {
                (px(0.), layout.index_for_position(position).unwrap_or_else(|index| index))
            };
            let across = (bounds.left() - position.x).max(position.x - bounds.right()).max(px(0.));
            if nearest.is_none_or(|(best, _)| (down, across) < best) { nearest = Some(((down, across), (at, index))) }
        }
        nearest.map(|(_, place)| place)
    };
    // Where the selection came to be drawn, worked out after the text is laid out: the bar beside it goes by this.
    // The div hears the pointer only over itself, and a drag from the end back to the start easily
    // overshoots the text's left or top edge: while this answer holds the selection, the pointer is
    // also heard outside it, so the selection still follows and the release still ends it (#142).
    let (place_out, pointer_out) = (place.clone(), selecting.pointer.clone());
    let holding = selecting.selected.is_some();
    let measure = selecting.spot.or(selecting.selected).map(|(from, to)| {
        let (layouts, told) = (drawn_layouts, selecting.drawn.clone());
        canvas(
            move |bounds, window, cx| {
                if let (Some((start, _)), Some((end, line))) = (drawn_at(&layouts, from), drawn_at(&layouts, to)) { told(Drawn { start, end, line, origin: bounds.origin, size: bounds.size }, window, cx) }
            },
            move |bounds, _, window, _| {
                // Only while there is a selection to follow the pointer.
                if !holding { return }
                let (place_moved, pointer_moved) = (place_out.clone(), pointer_out.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left) && !bounds.contains(&event.position) && let Some(place) = place_moved(event.position) { pointer_moved(Pointer::Drag, place, window, cx) }
                });
                let (place_up, pointer_up) = (place_out.clone(), pointer_out.clone());
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && !bounds.contains(&event.position) && let Some(place) = place_up(event.position) { pointer_up(Pointer::Up, place, window, cx) }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    let (down, drag, up) = (selecting.pointer.clone(), selecting.pointer.clone(), selecting.pointer);
    let (place_down, place_drag, place_up) = (place.clone(), place.clone(), place);
    drawn
        .children(measure)
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let Some(place) = place_down(event.position) else { return };
            if event.click_count != 2 { return down(Pointer::Down, place, window, cx) }
            down(Pointer::Word, place, window, cx);
            // The word is selected and done: the window's own press handler, which ends a selection that is done, is not to hear of this press.
            cx.stop_propagation();
        })
        .on_mouse_move(move |event, window, cx| {
            if event.pressed_button == Some(MouseButton::Left) && let Some(place) = place_drag(event.position) { drag(Pointer::Drag, place, window, cx) }
        })
        .on_mouse_up(MouseButton::Left, move |event, window, cx| {
            if let Some(place) = place_up(event.position) { up(Pointer::Up, place, window, cx) }
        })
}

/// A layer over an answer that hears the pointer for its citations: which one it is on, as it moves and as the
/// answer is drawn anew under it. It takes no clicks: the text under it keeps its own, and its pointing hand.
fn hover_layer(answer: String, layouts: Rc<Vec<Option<TextLayout>>>, cited: Rc<Vec<(usize, std::ops::Range<usize>, Citation)>>, told: OnHover) -> impl IntoElement {
    let id: Rc<str> = Rc::from(answer.as_str());
    let find = move |position: Point<Pixels>| -> Option<Hovered> {
        cited.iter().find_map(|(piece, range, citation)| {
            let layout = layouts.get(*piece)?.as_ref()?;
            // A piece not laid out in this frame has nothing under the pointer.
            let bounds = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.bounds())).ok()?;
            if !bounds.contains(&position) { return None }
            let index = layout.index_for_position(position).ok()?;
            if !range.contains(&index) { return None }
            let (start, _) = drawn_at(&layouts, (*piece, range.start))?;
            let (end, line) = drawn_at(&layouts, (*piece, range.end))?;
            Some(Hovered { answer: answer.clone(), citation: citation.clone(), at: (*piece, range.clone()), line: Bounds::from_corners(start, point(end.x.max(start.x), end.y + line)) })
        })
    };
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            // What is under a pointer that stayed, told once the frame is drawn (the answer may have moved under it).
            let now = if hitbox.is_hovered(window) { find(window.mouse_position()) } else { None };
            let (drawn_id, drawn_told) = (id.clone(), told.clone());
            window.defer(cx, move |window, cx| drawn_told(&drawn_id, Hover::Drawn(now), window, cx));
            let (moved_id, moved_told, moved_hitbox) = (id.clone(), told.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble { return }
                // While a button is held a selection is being made: no card comes up over it.
                let under = (event.pressed_button.is_none() && moved_hitbox.is_hovered(window)).then(|| find(event.position)).flatten();
                moved_told(&moved_id, Hover::Moved(under), window, cx);
            });
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) { told(&id, Hover::Pressed, window, cx) }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The part of the piece now being drawn that is selected. The ends are
/// moved back to the start of a character: an answer still being written
/// may have changed under a selection made a moment ago.
fn selected_in(draw: &Draw, piece: &str) -> Option<std::ops::Range<usize>> {
    stretch_in(draw.selected?, draw.layouts.len(), piece)
}

/// The part of the piece `at` that lies in the stretch from, to.
fn stretch_in((from, to): (Place, Place), at: usize, piece: &str) -> Option<std::ops::Range<usize>> {
    if at < from.0 || at > to.0 { return None }
    let whole = |byte: usize| (0..=byte.min(piece.len())).rev().find(|byte| piece.is_char_boundary(*byte)).unwrap_or(0);
    let (start, end) = (if at == from.0 { whole(from.1) } else { 0 }, if at == to.0 { whole(to.1) } else { piece.len() });
    (start < end).then_some(start..end)
}

/// The tinted stretches of the piece now being drawn, laid over its marks: under the selection, which is laid over all.
fn with_tints(mut marks: Vec<(std::ops::Range<usize>, HighlightStyle)>, draw: &Draw, piece: &str) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    for &(from, to, tint) in &draw.marks {
        if let Some(range) = stretch_in((from, to), draw.layouts.len(), piece) { marks = laid_over(marks, range, |style| style.background_color = Some(tint)) }
    }
    marks
}

/// Marks that do not overlap, with the selection laid over them: every
/// stretch between two edges gets the mark it stands in, and the
/// selection's ground where it is selected.
fn with_selection(marks: Vec<(std::ops::Range<usize>, HighlightStyle)>, selected: Option<std::ops::Range<usize>>) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let Some(selected) = selected else { return marks };
    laid_over(marks, selected, |style| style.background_color = Some(Theme::selection()))
}

/// Marks that do not overlap, with one more laid over a stretch of them: every stretch between two edges keeps
/// the mark it stands in, changed where it lies in `over`. In order, and still without overlap.
fn laid_over(marks: Vec<(std::ops::Range<usize>, HighlightStyle)>, over: std::ops::Range<usize>, change: impl Fn(&mut HighlightStyle)) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let mut edges: Vec<usize> = marks.iter().flat_map(|(range, _)| [range.start, range.end]).chain([over.start, over.end]).collect();
    edges.sort();
    edges.dedup();
    let mut out = vec![];
    for pair in edges.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let mut style = marks.iter().find(|(range, _)| range.start <= start && end <= range.end).map(|(_, style)| *style).unwrap_or_default();
        if over.start <= start && end <= over.end { change(&mut style) }
        if style != HighlightStyle::default() { out.push((start..end, style)) }
    }
    out
}

/// The citations of a text that are drawn as citations and answer a click: all of them, in bold, in italics or in
/// code as the model wrote them (it often sets `**[P3]**`), but for one that runs into a link, where a click
/// already goes to the link's address.
fn cited_ranges(cited: Vec<std::ops::Range<usize>>, links: &[std::ops::Range<usize>]) -> Vec<(usize, std::ops::Range<usize>)> {
    cited.into_iter().enumerate().filter(|(_, range)| !links.iter().any(|link| link.start < range.end && range.start < link.end)).collect()
}

/// The parts of a citation's brackets (`range` of `text`) each paper named in them answers for: from where the one
/// before ends to the end of its own label, the last reaching the closing bracket. `[P7, P8]` is `[P7` and `, P8]`;
/// a label not found (which `citation_spans` does not give) leaves its part to the one before.
fn label_parts(text: &str, range: std::ops::Range<usize>, named: Vec<Citation>) -> Vec<(std::ops::Range<usize>, Citation)> {
    let mut parts: Vec<(std::ops::Range<usize>, Citation)> = vec![];
    let mut from = range.start;
    for citation in named {
        // `P1` is not the start of `P12`.
        let end = text.get(from..range.end).and_then(|rest| rest.match_indices(citation.label.as_str()).map(|(at, label)| from + at + label.len()).find(|end| !text.as_bytes().get(*end).is_some_and(u8::is_ascii_digit)));
        let Some(end) = end else { continue };
        parts.push((from..end, citation));
        from = end;
    }
    if let Some((last, _)) = parts.last_mut() { last.end = range.end }
    parts
}

fn blocks(blocks: &[Block], links: &mut Draw) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = vec![];
    let mut at = 0;
    while at < blocks.len() {
        // The items of one list stand closer together than paragraphs do.
        let items = blocks[at..].iter().take_while(|block| matches!(block, Block::Item { .. })).count();
        if items > 0 {
            out.push(div().flex().flex_col().gap(px(4.)).children(blocks[at..at + items].iter().map(|item| block(item, links))).into_any_element());
            at += items;
        } else {
            out.push(block(&blocks[at], links));
            at += 1;
        }
    }
    out
}

fn block(block: &Block, links: &mut Draw) -> AnyElement {
    match block {
        Block::Paragraph(text) => div().line_height(theme::body_line(22.)).child(rich(text, links)).into_any_element(),
        Block::Heading(level, text) => {
            let (size, line) = match level {
                1 => (19., 28.),
                2 => (17., 26.),
                3 => (15., 24.),
                _ => (14., 22.),
            };
            let lift = links.lift.max(0.);
            div().pt(px(4. + 8. * lift)).text_size(text_px(size + lift)).line_height(theme::body_line(line + 1.5 * lift)).font_weight(FontWeight::SEMIBOLD).child(rich(text, links)).into_any_element()
        }
        Block::Item { marker, text, children } => {
            let mark = match marker {
                Marker::Bullet => "•".to_string(),
                Marker::Number(n) => format!("{n}."),
                Marker::Todo(true) => "☑".to_string(),
                Marker::Todo(false) => "☐".to_string(),
            };
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .line_height(theme::body_line(22.))
                .child(div().flex_none().min_w(px(16.)).text_right().text_color(Theme::text_secondary()).child(mark))
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.)).child(rich(text, links)).children(blocks(children, links)))
                .into_any_element()
        }
        Block::Code { lang, text, closed } => {
            // A block of Mermaid that is written to its end is a diagram: drawn as one, unless the person asked for
            // its source or it cannot be drawn. One still being written stays code: half a diagram is not shown.
            let diagram = (*closed && mermaid::is_mermaid(lang)).then(|| {
                links.diagrams += 1;
                (format!("{}-diagram-{}", links.id, links.diagrams), crate::diagram::drawn(text))
            });
            if let Some((id, Ok(drawn))) = &diagram && !crate::diagram::as_source(text) {
                // Still a piece of the answer, so the places after it count as they do in `texts`; there is no text of it to select.
                links.layouts.push(None);
                return crate::diagram::picture(id, text, drawn);
            }
            let code = StyledText::new(text.clone()).with_highlights(with_selection(with_tints(vec![], links, text), selected_in(links, text)));
            links.layouts.push(Some(code.layout().clone()));
            let code = div().px(px(12.)).py(px(10.)).rounded(px(6.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).font_family(theme::MONO_FONT).text_size(text_px(12.5)).line_height(theme::body_line(19.)).child(code).into_any_element();
            match diagram {
                Some((id, drawn)) => crate::diagram::source(&id, text, code, drawn.err().as_deref()),
                None => code,
            }
        }
        Block::Math { tex, closed } => {
            // A formula written to its end is typeset; one still being written, or one that cannot be set, shows its TeX.
            links.diagrams += 1;
            let id = format!("{}-formula-{}", links.id, links.diagrams);
            let set = closed.then(|| crate::formula::set(tex, f32::from(text_px(ANSWER_SIZE + links.lift))));
            if let Some(Ok(set)) = &set {
                // Still a piece of the answer, so the places after it count as they do in `texts`; there is no text of it to select.
                links.layouts.push(None);
                return crate::formula::picture(&id, tex, set);
            }
            let code = StyledText::new(tex.clone()).with_highlights(with_selection(with_tints(vec![], links, tex), selected_in(links, tex)));
            links.layouts.push(Some(code.layout().clone()));
            let code = div().font_family(theme::MONO_FONT).text_size(text_px(12.5)).line_height(theme::body_line(19.)).text_color(Theme::text_secondary()).child(code).into_any_element();
            crate::formula::source(&id, tex, code, set.and_then(Result::err).as_deref())
        }
        Block::Quote(inner) => div().flex().flex_col().gap(theme::paragraph_gap(8.)).pl(px(12.)).border_l_2().border_color(Theme::line_strong()).text_color(Theme::text_secondary()).children(blocks(inner, links)).into_any_element(),
        Block::Rule => div().h(px(1.)).bg(Theme::line()).into_any_element(),
        Block::Table { aligns, rows } => {
            // Rows of cells, each column a share of the width: a cell's words wrap inside it. (As a grid, a cell
            // was measured for two lines and then drawn on one, over the cell beside it.)
            let shares = column_shares(rows);
            let mut lines: Vec<Div> = vec![];
            for (r, row) in rows.iter().enumerate() {
                let mut cells: Vec<Div> = vec![];
                for (c, cell) in row.iter().enumerate() {
                    cells.push(
                        div()
                            .w(relative(shares.get(c).copied().unwrap_or(0.)))
                            .min_w_0()
                            .px(px(10.))
                            .py(px(6.))
                            .border_color(Theme::line())
                            .when(c > 0, |d| d.border_l_1())
                            .map(|d| match aligns.get(c) {
                                Some(Align::Center) => d.text_center(),
                                Some(Align::Right) => d.text_right(),
                                _ => d,
                            })
                            .child(rich(cell, links)),
                    );
                }
                lines.push(div().flex().w_full().border_color(Theme::line()).when(r > 0, |d| d.border_t_1()).when(r == 0, |d| d.bg(Theme::bg_sunken()).font_weight(FontWeight::MEDIUM)).children(cells));
            }
            div().flex().flex_col().rounded(px(8.)).border_1().border_color(Theme::line()).overflow_hidden().text_size(text_px(13.)).line_height(theme::body_line(20.)).children(lines).into_any_element()
        }
    }
}

/// The share of a table's width each of its columns gets (`markdown::column_shares`, which a Word file follows too).
fn column_shares(rows: &[Vec<Rich>]) -> Vec<f32> {
    let widths: Vec<Vec<usize>> = rows.iter().map(|row| row.iter().map(|cell| wisp_core::markdown::width(&cell.text)).collect()).collect();
    wisp_core::markdown::column_shares(&widths)
}

/// What a click in a text leads to.
enum Target {
    Url(String),
    Cite(Citation),
}

/// Text with its marks; links in it open on a click, citations go to whoever draws the answer.
fn rich(rich: &Rich, draw: &mut Draw) -> AnyElement {
    let mut highlights = vec![];
    let (mut ranges, mut targets) = (vec![], vec![]);
    for (range, marks) in rich.spans() {
        let mut style = HighlightStyle::default();
        if marks.bold { style.font_weight = Some(FontWeight::SEMIBOLD) }
        if marks.italic { style.font_style = Some(FontStyle::Italic) }
        if marks.strike { style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None }) }
        // A manuscript's spans of colour, as the editor draws them.
        if let Some(ink) = &marks.color { style.color = Some(Theme::written_ink(ink)) }
        // Raised and lowered words (`10^5^`, `H~2~O`) cannot be drawn off the line here, and their characters stay the text's own, since
        // what is selected and marked is found by them: they are set back a little, so `10` and `5` do not read `105`.
        if (marks.sup || marks.sub) && style.color.is_none() { style.color = Some(Theme::text_secondary()) }
        if let Some(marker) = &marks.background { style.background_color = Some(Theme::written_marker(marker)) }
        if marks.underline { style.underline = Some(UnderlineStyle { thickness: px(1.), color: None, wavy: false }) }
        if marks.code { style.background_color = Some(Theme::groove()) }
        if let Some(url) = &marks.link {
            style.color = Some(Theme::accent());
            style.underline = Some(UnderlineStyle { thickness: px(1.), color: None, wavy: false });
            ranges.push(range.clone());
            targets.push(Target::Url(url.clone()));
        }
        if style != HighlightStyle::default() { highlights.push((range, style)) }
    }
    // Where the text cites: in the accent, and a click away from the page cited. The accent is laid over the marks
    // the citation stands in, so one the model set in bold (`**[P3]**`) is a bold citation, not bold text.
    // Brackets that name several papers (`[P7, P8]`) lead to each over its own label.
    let piece = draw.layouts.len();
    if draw.cite.is_some() {
        let spans = ai::citation_spans(&rich.text);
        let mut cited: Vec<Vec<Citation>> = spans.iter().map(|(_, cited)| cited.clone()).collect();
        for (at, range) in cited_ranges(spans.into_iter().map(|(range, _)| range).collect(), &ranges) {
            let named = std::mem::take(&mut cited[at]);
            highlights = laid_over(highlights, range.clone(), |style| style.color = Some(Theme::accent()));
            for (part, citation) in label_parts(&rich.text, range, named) {
                draw.cited.push((piece, part.clone(), citation.clone()));
                ranges.push(part);
                targets.push(Target::Cite(citation));
            }
        }
    }
    highlights.sort_by_key(|(range, _)| range.start);
    let highlights = with_tints(highlights, draw, &rich.text);
    let text = StyledText::new(rich.text.clone()).with_highlights(with_selection(highlights, selected_in(draw, &rich.text)));
    draw.layouts.push(Some(text.layout().clone()));
    if targets.is_empty() { return text.into_any_element() }
    draw.links += 1;
    let cite = draw.cite.as_ref().map(|citing| citing.click.clone());
    InteractiveText::new(SharedString::from(format!("{}-link-{}", draw.id, draw.links)), text)
        .on_click(ranges, move |at, window, cx| match &targets[at] {
            Target::Url(url) => cx.open_url(url),
            Target::Cite(citation) => {
                if let Some(cite) = &cite { cite(citation, window, cx) }
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{cited_ranges, column_shares, label_parts, laid_over, text_between, texts, with_selection};
    use gpui::{FontWeight, HighlightStyle};
    use wisp_core::ai;
    use wisp_core::markdown::{Block, parse};

    #[test]
    fn pieces_and_what_lies_between() {
        let answer = "# 结论\n\n根尖用了 **10x** 平台。\n\n- 第一条\n  - 里面一条\n- 第二条\n\n| 文献 | 平台 |\n|---|---|\n| P1 | 10x |\n\n```\nlet x = 1;\n```";
        assert_eq!(texts(answer), ["结论", "根尖用了 10x 平台。", "第一条", "里面一条", "第二条", "文献", "平台", "P1", "10x", "let x = 1;"]);
        // Within a piece; from the middle of one to the middle of a later one; a byte inside a character is moved back to its start.
        assert_eq!(text_between(answer, (1, 0), (1, 6)), "根尖");
        assert_eq!(text_between(answer, (1, 13), (3, 6)), "10x 平台。\n第一条\n里面");
        assert_eq!(text_between(answer, (1, 1), (1, 6)), "根尖");
        assert_eq!(text_between(answer, (9, 0), (40, 0)), "let x = 1;");
        // A diagram is drawn as a picture and still counted as the piece its source is: what follows it keeps its place.
        assert_eq!(texts("前文\n\n```mermaid\ngraph LR\n  A --> B\n```\n\n后文"), ["前文", "graph LR\n  A --> B", "后文"]);
    }

    #[test]
    fn a_table_gives_its_columns_the_room_their_words_need() {
        let table = |text: &str| match parse(text).remove(0) {
            Block::Table { rows, .. } => rows,
            other => panic!("a table: {other:?}"),
        };
        // A column of labels beside two of sentences: narrow, and the two alike.
        let shares = column_shares(&table("| 维度 | 顶刊那几批，自造数据并做了功能验证的研究 | 子刊那批，多用已发布数据做二次挖掘的研究 |\n|---|---|---|\n| 数据来源 | 自造 | 二次挖掘 |"));
        assert!((shares.iter().sum::<f32>() - 1.).abs() < 1e-4 && shares[0] < 0.2 && shares[1] == shares[2], "{shares:?}");
        // Columns alike in what they hold share the width evenly, however short.
        assert_eq!(column_shares(&table("| a | b |\n|---|---|\n| 1 | 2 |")), [0.5, 0.5]);
        // One very long cell does not take the table: the short column keeps room for a word.
        let shares = column_shares(&table(&format!("| P1 | {} |\n|---|---|\n| P2 | x |", "long ".repeat(60))));
        assert!(shares[0] > 0.15, "{shares:?}");
    }

    #[test]
    fn selection_over_marks() {
        let bold = HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        let laid = with_selection(vec![(4..8, bold)], Some(2..6));
        assert_eq!(laid.iter().map(|(range, _)| range.clone()).collect::<Vec<_>>(), [2..4, 4..6, 6..8]);
        assert!(laid[0].1.background_color.is_some() && laid[0].1.font_weight.is_none());
        assert!(laid[1].1.background_color.is_some() && laid[1].1.font_weight.is_some());
        assert!(laid[2].1.background_color.is_none() && laid[2].1.font_weight.is_some());
        assert_eq!(with_selection(vec![(4..8, bold)], None).len(), 1);
    }

    #[test]
    fn a_citation_in_bold_is_still_a_citation() {
        // What a model writes: the label in bold, in italics, part of a bold sentence, plain, and inside a link.
        let answer = "**[P20]** 用 10x，*[P5]* 是综述；**多数研究在拟南芥 [P7, P8]，水稻次之**，另见 [P3 p.4] 和 [原文 [P9]](https://example.org)。";
        let blocks = parse(answer);
        let Block::Paragraph(rich) = &blocks[0] else { panic!("a paragraph") };
        let spans = ai::citation_spans(&rich.text);
        assert_eq!(spans.iter().map(|(range, _)| &rich.text[range.clone()]).collect::<Vec<_>>(), ["[P20]", "[P5]", "[P7, P8]", "[P3 p.4]", "[P9]"]);
        let links: Vec<_> = rich.spans().filter(|(_, marks)| marks.link.is_some()).map(|(range, _)| range).collect();
        let kept = cited_ranges(spans.iter().map(|(range, _)| range.clone()).collect(), &links);
        // All but the one inside the link, whatever marks they stand in.
        assert_eq!(kept.iter().map(|(at, range)| (*at, &rich.text[range.clone()])).collect::<Vec<_>>(), [(0, "[P20]"), (1, "[P5]"), (2, "[P7, P8]"), (3, "[P3 p.4]")]);

        // The accent is laid over the bold: the label keeps its weight and gains the colour, the words around it keep theirs.
        let bold = HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        let accent = gpui::red();
        let laid = laid_over(vec![(0..5, bold), (20..40, bold)], 26..34, |style| style.color = Some(accent));
        assert_eq!(laid.iter().map(|(range, _)| range.clone()).collect::<Vec<_>>(), [0..5, 20..26, 26..34, 34..40]);
        assert!(laid[2].1.color == Some(accent) && laid[2].1.font_weight.is_some());
        assert!(laid.iter().enumerate().all(|(at, (_, style))| at == 2 || (style.color.is_none() && style.font_weight.is_some())));
        // Over plain text it is a mark of its own; marks stay in order and never overlap.
        let laid = laid_over(laid, 8..12, |style| style.color = Some(accent));
        assert_eq!(laid.iter().map(|(range, _)| range.clone()).collect::<Vec<_>>(), [0..5, 8..12, 20..26, 26..34, 34..40]);
        assert!(laid[1].1.color == Some(accent) && laid[1].1.font_weight.is_none());
    }

    #[test]
    fn each_paper_of_a_citation_answers_over_its_own_label() {
        let parts = |text: &str| {
            let (range, named) = ai::citation_spans(text).remove(0);
            label_parts(text, range, named).into_iter().map(|(part, citation)| (text[part].to_string(), citation.label, citation.page)).collect::<Vec<_>>()
        };
        assert_eq!(parts("见 [P7]。"), [("[P7]".to_string(), "P7".to_string(), None)]);
        // Two papers: the first up to its label, the second the rest; a page stays with its own paper.
        assert_eq!(parts("见 [P7, P8 p.3]。"), [("[P7".to_string(), "P7".to_string(), None), (", P8 p.3]".to_string(), "P8".to_string(), Some(3))]);
        // `P1` is not found in `P12`, nor a label in the sentence quoted after it.
        assert_eq!(parts("[P12, P1 \"P12 is cited\"]").iter().map(|(part, label, _)| (part.as_str(), label.as_str())).collect::<Vec<_>>(), [("[P12", "P12"), (", P1 \"P12 is cited\"]", "P1")]);
        // A label written after the manuscript's `@`.
        assert_eq!(parts("[@P3 p.5]").iter().map(|(part, ..)| part.as_str()).collect::<Vec<_>>(), ["[@P3 p.5]"]);
    }
}
