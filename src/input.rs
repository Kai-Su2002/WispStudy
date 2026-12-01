//! The text field: one line, or several with wrapping. Handles selection,
//! the clipboard and IME composition (marked text), which GPUI leaves to the
//! application.

use crate::theme::Theme;
use gpui::*;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use wisp_core::selection::{self, Unit};
use wisp_core::tint::Paint;
use unicode_segmentation::UnicodeSegmentation;

actions!(text_input, [Backspace, Delete, Left, Right, SelectLeft, SelectRight, Home, End, SelectHome, SelectEnd, SelectAll, Copy, Cut, Paste, Enter, ShiftEnter, SubmitNow, Escape, Up, Down, Complete, Undo, Redo, Bold, Italic, Underline]);

pub fn bind_keys(cx: &mut App) {
    let c = Some("TextInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("secondary-a", SelectAll, c),
        KeyBinding::new("secondary-c", Copy, c),
        KeyBinding::new("secondary-x", Cut, c),
        KeyBinding::new("secondary-v", Paste, c),
        KeyBinding::new("enter", Enter, c),
        KeyBinding::new("shift-enter", ShiftEnter, c),
        KeyBinding::new("secondary-enter", SubmitNow, c),
        KeyBinding::new("escape", Escape, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("tab", Complete, c),
        KeyBinding::new("secondary-z", Undo, c),
        KeyBinding::new("secondary-shift-z", Redo, c),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Changed,
    /// Enter in a single-line field, or in a multi-line one that sends on Enter.
    Submit,
    Cancel,
    /// While `choosing`: the arrow keys and Tab go to the list the owner shows, not to the caret.
    Up,
    Down,
    Tab,
    /// Pictures were pasted (a field that `accepts_images`); the owner takes them with `take_images`.
    Images,
    /// Very long text was pasted (a field that `accepts_long_paste`); the owner takes it with `take_long_pastes`.
    LongPaste,
    /// Text was pasted into a field that `asks_paste`; the owner takes it with `take_pasted`.
    Pasted,
    /// A click (not a drag) inside one of the stretches `set_marks` gave: its place in that list.
    MarkClicked(usize),
    /// The pointer came onto one of the stretches `set_links` gave, or left it: `hovered_link` says which.
    LinkHovered,
    /// ⌘ (Ctrl elsewhere) and a click on a link: its place in that list, and the byte clicked.
    LinkClicked(usize, usize),
    /// A click on words `set_ghosts` gave: their place in that list.
    GhostClicked(usize),
}

/// Words drawn where nothing is written: in 修订模式, what the baseline had there, struck through. They are never
/// in the text, so never selected, copied or typed into; a click on them puts the caret at the byte they stand at.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    /// The byte of the text they stand at.
    pub at: usize,
    /// On one line: the owner makes them so.
    pub text: String,
    pub place: Place,
    pub color: Hsla,
    /// Drawn behind them (the one being looked at).
    pub ground: Option<Hsla>,
}

/// Where words drawn where nothing is written stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Inside a line, before what is written at their byte.
    Inline,
    /// On a line of their own, before the line that starts at their byte.
    Before,
    /// On a line of their own after all the text.
    End,
}

/// What the last paint laid out, for hit-testing and the IME.
struct Layout {
    rows: Vec<Row>,
    /// How the drawn text stands to the text.
    map: DisplayMap,
    bounds: Bounds<Pixels>,
    scroll_x: Pixels,
}

/// A paragraph as drawn: its wrapped line, where it starts in the drawn
/// text, its top, how far in from the left it is set, the height of each of
/// its lines, and what is drawn behind it.
struct Row {
    line: WrappedLine,
    start: usize,
    top: Pixels,
    x: Pixels,
    line_height: Pixels,
    decor: Decor,
    /// The picture this line is (`![caption](address)`), drawn over its words at this size, this far from the
    /// text's left edge (in the middle of the column): the room for it is above `top`.
    picture: Option<(Arc<RenderImage>, Size<Pixels>, Pixels)>,
}

impl Row {
    fn height(&self) -> Pixels {
        self.line.size(self.line_height).height
    }
}

/// What a paragraph of Markdown has behind its text.
#[derive(Clone, Copy, PartialEq)]
enum Decor {
    None,
    /// A bar at the left for each level.
    Quote(u8),
    /// A line across, where `---` is not shown.
    Rule,
    /// A ground, for fenced code.
    Code,
}

/// How the drawn text stands to the text: stretches of each in order, and
/// whether a stretch is drawn as written (else it is hidden, `**`, or drawn
/// as something else, a bullet). With none, the text is drawn as written.
#[derive(Default)]
struct DisplayMap {
    segs: Vec<Seg>,
    /// Words drawn where nothing is written, saying what to write there (under a picture without a caption): where
    /// they are drawn, and the byte of the text they stand at. A click on them puts the caret at that byte.
    invites: Vec<(Range<usize>, usize)>,
    /// Stretches drawn as other words (`TextInput::set_folds`): where the words are drawn, and the stretch of the text.
    folds: Vec<(Range<usize>, Range<usize>)>,
    /// Words drawn where nothing is written (`TextInput::set_ghosts`), in the order drawn: where they are drawn (a line
    /// of their own with its line break), where their words begin, and their place in the owner's list.
    ghosts: Vec<(Range<usize>, usize, usize)>,
}

struct Seg {
    src: Range<usize>,
    shown: Range<usize>,
    same: bool,
}

impl DisplayMap {
    /// Where byte `o` of the text is drawn.
    fn to_shown(&self, o: usize) -> usize {
        if self.segs.is_empty() { return o }
        let Some(seg) = self.segs[..self.segs.partition_point(|seg| seg.src.start <= o)].last() else { return 0 };
        if seg.same { seg.shown.start + (o - seg.src.start).min(seg.shown.len()) } else if o <= seg.src.start { seg.shown.start } else { seg.shown.end }
    }

    /// The byte of the text drawn at `d`: among stretches that meet there,
    /// one drawn as written, the first; so a click by a bold word puts the
    /// caret outside its `**`, and one at a heading's start after its `# `.
    fn to_source(&self, d: usize) -> usize {
        if self.segs.is_empty() { return d }
        let first = self.segs.partition_point(|seg| seg.shown.end < d);
        let mut at = first;
        while let Some(seg) = self.segs.get(at).filter(|seg| seg.shown.start <= d) {
            if seg.same { return seg.src.start + (d - seg.shown.start) }
            at += 1;
        }
        match self.segs.get(first).or(self.segs.last()) {
            Some(seg) if d <= seg.shown.start => seg.src.start,
            Some(seg) => seg.src.end,
            None => d,
        }
    }
}

pub struct TextInput {
    focus: FocusHandle,
    text: String,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    /// Wrap onto more lines; Enter inserts a line break.
    pub multiline: bool,
    /// In a multi-line field, Enter submits and Shift+Enter breaks the line.
    pub submit_on_enter: bool,
    /// Draw bullets instead of the characters (API keys).
    pub masked: bool,
    /// The least height of a multi-line field, in lines.
    pub min_lines: usize,
    /// The owner is showing a list to choose from (the slash commands): Up,
    /// Down and Tab are its keys, and Escape closes it and nothing else.
    pub choosing: bool,
    /// Pasting a picture hands it to the owner instead of being ignored.
    pub accepts_images: bool,
    /// Pasting very long text hands it to the owner (to turn into a local file) instead of filling the box.
    pub accepts_long_paste: bool,
    /// Pasted text is handed to the owner first (`InputEvent::Pasted`, `take_pasted`), who may keep it as something
    /// else than words in the box (a passage of the manuscript, quoted) or put it in after all (`paste_text`).
    pub asks_paste: bool,
    /// Draw the text as the Markdown in it says (headings, emphasis, lists,
    /// quotes, code), its syntax shown only on the lines being edited. The
    /// text itself stays the Markdown as written.
    pub markdown: bool,
    /// While the button is held, the lines that show their syntax stay those
    /// of the press, so the text does not move under a drag.
    reveal_held: Option<Range<usize>>,
    pasted: Vec<Image>,
    pasted_long: Vec<String>,
    pasted_text: Vec<String>,
    layout: Option<Layout>,
    selecting: bool,
    /// A press that selected a word, sentence or paragraph: what it selected,
    /// which a drag then grows by the same unit.
    grain: Option<(Unit, Range<usize>)>,
    scroll_x: Pixels,
    /// The text and selection before each change, to go back to; what was undone, to go forward to (`History`).
    history: History,
    /// The text as its owner last gave it (`set_text`) or kept it (`set_saved`): what the owner's store and this
    /// field last agreed on, which a change made to the store elsewhere meanwhile is put together with (`absorb`).
    saved: String,
    /// The last change was a character typed: the next one joins its step.
    typing: bool,
    /// Stretches of the text drawn on a tint (bytes, and the tint): the words a comment is about.
    marks: Vec<(Range<usize>, Hsla)>,
    /// How far below the top of the text each mark begins, as last drawn.
    mark_tops: Vec<Pixels>,
    /// Stretches that lead somewhere (a manuscript's citations): the pointer over one is told to the owner,
    /// and ⌘ or Ctrl with a click follows it instead of selecting a sentence.
    links: Vec<Range<usize>>,
    /// The pictures a text drawn as Markdown shows, by the addresses its picture lines name: each is drawn over its line.
    pictures: HashMap<String, Arc<RenderImage>>,
    /// Where the links were last drawn, in the window: a box for each line of each, with its place in `links`.
    link_boxes: Vec<(usize, Bounds<Pixels>)>,
    /// Stretches drawn as other words in a text drawn as Markdown, while the caret is not in them and nothing of them
    /// is selected: a manuscript's citations, as a reader will read them. Each is one citation as the Markdown reads it.
    /// In a field not drawn as Markdown (the question box's mentions) each is one thing: always drawn so, in the accent,
    /// the caret never inside it, and Backspace or Delete beside it takes it away whole.
    folds: Vec<(Range<usize>, String)>,
    /// Counts the changes of the text, so an owner that gives folds for it knows when they are due again (`revision`).
    revision: u64,
    /// The link under the pointer, and the box of the line of it the pointer is on.
    hovered: Option<(usize, Bounds<Pixels>)>,
    /// Updated during prepaint, so a selection toolbar follows wrapping and scrolling in this frame.
    selection_geometry: Option<SelectionGeometry>,
    selection_toolbar_visible: bool,
    selection_toolbar_dismissed: bool,
    /// The scroll area a growing multi-line field is shown in (the chat's question box): moving the caret
    /// or typing scrolls it so the caret stays in sight. Scrolling by hand is left alone until the caret moves again.
    pub follow: Option<ScrollHandle>,
    /// The caret, the length of the text and the field's width when the caret was last brought into sight:
    /// text wrapped anew to another width moves the caret too.
    followed: (usize, usize, Pixels),
    /// Written on a PDF page (a text box): the caret in these words' colour and the placeholder a faint one of
    /// it, since the page is white under them whatever the window's theme.
    paper_ink: Option<Hsla>,
    /// Words drawn where nothing is written, in a text drawn as Markdown (`Ghost`).
    ghosts: Vec<Ghost>,
    /// The press was on such words: the release says so to the owner.
    pressed_ghost: Option<usize>,
}

/// The most changes a field can go back through.
const UNDO_STEPS: usize = 200;

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const BULLET: &str = "•";

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        TextInput {
            focus: cx.focus_handle(),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            marked: None,
            placeholder: placeholder.into(),
            multiline: false,
            submit_on_enter: false,
            masked: false,
            min_lines: 1,
            choosing: false,
            accepts_images: false,
            accepts_long_paste: false,
            asks_paste: false,
            pasted_text: vec![],
            markdown: false,
            reveal_held: None,
            pasted: vec![],
            pasted_long: vec![],
            layout: None,
            selecting: false,
            grain: None,
            scroll_x: px(0.),
            history: History::default(),
            saved: String::new(),
            typing: false,
            marks: vec![],
            mark_tops: vec![],
            links: vec![],
            pictures: HashMap::new(),
            link_boxes: vec![],
            folds: vec![],
            revision: 0,
            hovered: None,
            selection_geometry: None,
            selection_toolbar_visible: false,
            selection_toolbar_dismissed: false,
            follow: None,
            followed: (0, 0, px(0.)),
            paper_ink: None,
            ghosts: vec![],
            pressed_ghost: None,
        }
    }

    pub fn multiline(mut self, min_lines: usize) -> Self {
        self.multiline = true;
        self.min_lines = min_lines;
        self
    }

    /// Written on a PDF page in `ink` (`paper_ink`); the owner sets it anew when the words change colour.
    pub fn set_paper_ink(&mut self, ink: Hsla) {
        self.paper_ink = Some(ink);
    }

    /// Draw the text as Markdown (`markdown`).
    pub fn markdown(mut self) -> Self {
        self.markdown = true;
        self
    }

    pub fn with_text(mut self, text: &str) -> Self {
        self.text = if self.multiline { text.replace("\r\n", "\n") } else { text.replace(['\n', '\r'], " ") };
        self.sel = self.text.len()..self.text.len();
        self.saved = self.text.clone();
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether an input method is composing in the field: the letters in it are not yet what is being written.
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        self.text = if self.multiline { text.replace("\r\n", "\n") } else { text.replace(['\n', '\r'], " ") };
        self.sel = self.text.len()..self.text.len();
        self.marked = None;
        self.scroll_x = px(0.);
        // What was laid out was the old text: nothing is placed by it until this one is drawn (`top_of`).
        self.layout = None;
        self.folds.clear();
        self.revision += 1;
        // Another text altogether (a draft of another part): its changes are not this one's.
        (self.history, self.typing) = (History::default(), false);
        self.saved = self.text.clone();
        cx.notify();
    }

    /// The text as the owner last gave it or kept it (`saved`).
    pub fn saved(&self) -> &str {
        &self.saved
    }

    /// The owner kept this text in its store: it is what a change made there elsewhere is put together with.
    pub fn set_saved(&mut self, text: &str) {
        self.saved = text.to_string();
    }

    /// The owner's store holds `text` now, a change made elsewhere (another person's words, come in with a round)
    /// put together with what was typed here (`wisp_core::threeway`). Only what differs is put in: the caret, the
    /// selection and what is being composed stay with their words (a composition the change reaches into ends), the
    /// view where it is. It is not a step of Undo, which goes on taking back this person's own steps from the text as
    /// it then is (`History`), so going back never takes the other's words out.
    pub fn absorb(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = if self.multiline { text.replace("\r\n", "\n") } else { text.replace(['\n', '\r'], " ") };
        self.history.came(&self.text);
        if text != self.text {
            let edits = wisp_core::threeway::edits(&self.text, &text);
            (self.sel, self.marked) = absorbed(&edits, self.sel.clone(), self.marked.take());
            self.text = text.clone();
            (self.hovered, self.grain) = (None, None);
            self.revision += 1;
        }
        self.typing = false;
        self.saved = text;
        cx.notify();
    }

    /// Draw these stretches of the text on a tint. The owner gives them anew when the text or what they mark changes; nothing is redrawn for it.
    pub fn set_marks(&mut self, marks: Vec<(Range<usize>, Hsla)>) {
        self.marks = marks;
    }

    /// Words to draw where nothing is written (`Ghost`), in the order of the text. The owner gives them anew when the
    /// text or what they say changes; one that stands at no byte of the text as it is now is not drawn.
    pub fn set_ghosts(&mut self, ghosts: Vec<Ghost>) {
        self.ghosts = ghosts;
    }

    /// Stretches that lead somewhere. The owner gives them anew when the text changes; a change lets go of the one under the pointer.
    pub fn set_links(&mut self, links: Vec<Range<usize>>) {
        if self.links == links { return }
        self.links = links;
        self.hovered = None;
    }

    /// Stretches to draw as other words while the caret is not in them (`folds`). The owner gives them anew when the
    /// text changes; one that is no longer a citation where it stands is drawn as written.
    pub fn set_folds(&mut self, folds: Vec<(Range<usize>, String)>) {
        self.folds = folds;
    }

    /// How many times the text has changed: the owner gives folds anew when this is not what it was when it last did.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The stretches drawn as other words that are still a citation in its brackets where they stand: a manuscript's
    /// citations in a field drawn as Markdown, a question's mentions in a plain one (`mention.rs`). A selection takes
    /// each whole (`whole_cites`, `stepped`).
    fn cites(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let on = !self.masked;
        self.folds.iter().map(|(range, _)| range.clone()).filter(move |range| on && self.text.get(range.clone()).is_some_and(|written| written.starts_with('[') && written.ends_with(']')))
    }

    /// The stretch drawn as other words that ends (`before`) or begins at `o`, while it is drawn so: a citation of a
    /// manuscript, or a mention in a plain field (`mention.rs`).
    fn fold_beside(&self, o: usize, before: bool) -> Option<Range<usize>> {
        if self.masked { return None }
        let text = &self.text;
        self.folds.iter().map(|(range, _)| range.clone()).find(|range| (if before { range.end == o } else { range.start == o }) && text.get(range.clone()).is_some_and(|written| written.starts_with('[') && written.ends_with(']')))
    }

    /// A selection takes a citation whole or lies inside it: an end standing in one that the selection is not
    /// within goes out to that citation's edge, so what is selected is what is drawn as selected.
    fn whole_cites(&self, sel: Range<usize>) -> Range<usize> {
        widened(self.cites(), sel)
    }

    /// The pictures the text's picture lines show, by their addresses. The owner gives them anew as they are read;
    /// a line whose picture is not among them is its words alone.
    pub fn set_pictures(&mut self, pictures: Vec<(String, Arc<RenderImage>)>) {
        if self.pictures.len() == pictures.len() && pictures.iter().all(|(address, image)| self.pictures.get(address).is_some_and(|held| Arc::ptr_eq(held, image))) { return }
        self.pictures = pictures.into_iter().collect();
    }

    /// The link under the pointer (its place in `set_links`'s list) and the box of the line of it the pointer is on, in the window.
    /// The box reaches down to the link's last line, so what is shown under it never covers the rest of the link.
    pub fn hovered_link(&self) -> Option<(usize, Bounds<Pixels>)> {
        let (n, line) = self.hovered?;
        let bottom = self.link_boxes.iter().filter(|(at, _)| *at == n).map(|(_, b)| b.bottom()).fold(line.bottom(), |a, b| if b > a { b } else { a });
        Some((n, Bounds::from_corners(line.origin, point(line.right(), bottom))))
    }

    fn leave_link(&mut self, cx: &mut Context<Self>) {
        if self.hovered.take().is_none() { return }
        cx.emit(InputEvent::LinkHovered);
        cx.notify();
    }

    /// How far below the top of the text each stretch `set_marks` gave begins, as last drawn: one per mark,
    /// or fewer before they were drawn. A frame that moves them draws another, so the owner catches up.
    pub fn mark_tops(&self) -> &[Pixels] {
        &self.mark_tops
    }

    /// How far below the top of the text byte `at` was last drawn; none before the first frame.
    pub fn top_of(&self, at: usize) -> Option<Pixels> {
        let layout = self.layout.as_ref()?;
        Some(self.position_in(layout, self.to_display(&layout.map, at.min(self.text.len())))?.y)
    }

    /// What is selected, in bytes; empty at the caret.
    pub fn selection(&self) -> Range<usize> {
        self.sel.clone()
    }

    /// Select `range` (bytes, kept within the text).
    pub fn select_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        let at = |o: usize| self.text.floor_char_boundary(o.min(self.text.len()));
        (self.sel, self.reversed, self.typing) = (at(range.start)..at(range.end.max(range.start)), false, false);
        cx.notify();
    }

    /// Put `text` in place of `range` as one step that Undo takes back, and select it.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let range = self.text.floor_char_boundary(range.start.min(self.text.len()))..self.text.floor_char_boundary(range.end.min(self.text.len()));
        self.typing = false;
        let start = range.start;
        self.replace(range, text, cx);
        self.typing = false;
        self.sel = start..self.sel.end;
        cx.notify();
    }

    /// Put `text` in place of `range` as one step that Undo takes back, the caret and the selection staying
    /// with the words they were at: a change made by someone else than the person at the keyboard.
    pub fn replace_apart(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let range = self.text.floor_char_boundary(range.start.min(self.text.len()))..self.text.floor_char_boundary(range.end.min(self.text.len()));
        let (sel, reversed) = (self.sel.clone(), self.reversed);
        self.typing = false;
        self.replace(range.clone(), text, cx);
        self.typing = false;
        // `replace` left the caret after what it put in: that is how long it is as kept.
        let put = self.sel.end - range.start;
        let moved = |at: usize| if at <= range.start { at } else if at >= range.end { at - range.len() + put } else { range.start + put };
        (self.sel, self.reversed) = (moved(sel.start)..moved(sel.end), reversed);
        cx.notify();
    }

    /// ⌘B (`strong`) or ⌘I in a field drawn as Markdown: the selection, or what is typed next at the caret, becomes
    /// bold or italic, or stops being so (`markdown::emphasize`); one step of Undo. Elsewhere the key goes on.
    fn emphasize(&mut self, strong: bool, cx: &mut Context<Self>) {
        if !self.markdown || self.masked { return cx.propagate() }
        // While a word is being composed (an input method) the key is the composition's.
        if self.marked.is_some() { return }
        let Some(edit) = wisp_core::markdown::emphasize(&self.text, self.sel.clone(), strong) else { return };
        if !edit.range.is_empty() || !edit.text.is_empty() { self.replace_range(edit.range, &edit.text, cx) }
        self.select_range(edit.select, cx);
    }

    /// A colour, a colour under the words or an underline (`tint::Paint`) for what is selected, in a field drawn as
    /// Markdown (`markdown::paint`): `None` takes it off. One step of Undo; the words stay selected.
    pub fn paint(&mut self, paint: Paint, value: Option<&str>, cx: &mut Context<Self>) {
        if !self.markdown || self.masked || self.marked.is_some() { return }
        let Some(edit) = wisp_core::markdown::paint(&self.text, self.sel.clone(), paint, value) else { return };
        if !edit.range.is_empty() || !edit.text.is_empty() { self.replace_range(edit.range, &edit.text, cx) }
        self.select_range(edit.select, cx);
    }

    /// What every word selected has of `paint`: a colour's key or `tint::UNDERLINE`, `Some(None)` when none has any,
    /// `None` when they differ (`markdown::painted`).
    pub fn painted(&self, paint: Paint) -> Option<Option<String>> {
        if self.sel.is_empty() { return None }
        wisp_core::markdown::painted(&self.text, self.sel.clone(), paint)
    }

    /// ⌘U in a field drawn as Markdown: what is selected is underlined, or stops being so when all of it is.
    /// Elsewhere the key goes on.
    fn underline(&mut self, cx: &mut Context<Self>) {
        if !self.markdown || self.masked { return cx.propagate() }
        let on = !matches!(self.painted(Paint::Underline), Some(Some(_)));
        self.paint(Paint::Underline, on.then_some(wisp_core::tint::UNDERLINE), cx);
    }

    /// What an empty field says; it changes with what the field is for at the moment.
    pub fn set_placeholder(&mut self, placeholder: &'static str) {
        if self.placeholder.as_ref() != placeholder { self.placeholder = placeholder.into() }
    }

    /// The pictures pasted since this was last asked.
    pub fn take_images(&mut self) -> Vec<Image> {
        std::mem::take(&mut self.pasted)
    }

    /// Very long texts pasted since this was last asked (`accepts_long_paste`).
    pub fn take_long_pastes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pasted_long)
    }

    /// The texts pasted since this was last asked (`asks_paste`).
    pub fn take_pasted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pasted_text)
    }

    /// Pasted text goes in where the selection is, or to the owner as a very long one.
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.accepts_long_paste && wisp_core::pasted::is_very_long(text) {
            self.pasted_long.push(wisp_core::pasted::normalize(text));
            return cx.emit(InputEvent::LongPaste);
        }
        self.replace(self.sel.clone(), text, cx)
    }

    pub fn focus(&self, window: &mut Window) {
        window.focus(&self.focus);
    }

    /// What is selected; empty when nothing is.
    pub fn selected(&self) -> &str {
        &self.text[self.sel.clone()]
    }

    /// Where the caret stands, in bytes from the start of the text.
    pub fn caret(&self) -> usize {
        self.cursor()
    }

    /// Put text in place of a piece of the text (in bytes), as if it were typed there.
    pub fn replace_text(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.marked = None;
        self.replace(range, text, cx);
    }

    /// Put text in at the caret, over what is selected, as if it were typed.
    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self.marked.take().unwrap_or(self.sel.clone());
        self.replace(range, text, cx);
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.sel.start } else { self.sel.end }
    }

    fn move_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        self.typing = false;
        self.sel = o..o;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        let (was, anchor) = if self.reversed { (self.sel.start, self.sel.end) } else { (self.sel.end, self.sel.start) };
        let (anchor, o) = stepped(self.cites(), was, anchor, o);
        self.reversed = o < anchor;
        self.sel = anchor.min(o)..anchor.max(o);
        cx.notify();
    }

    fn prev(&self, o: usize) -> usize {
        let p = self.text.grapheme_indices(true).rev().find_map(|(i, _)| (i < o).then_some(i)).unwrap_or(0);
        self.whole_fold_at(p).map_or(p, |fold| fold.start)
    }

    fn next(&self, o: usize) -> usize {
        let n = self.text.grapheme_indices(true).find_map(|(i, _)| (i > o).then_some(i)).unwrap_or(self.text.len());
        self.whole_fold_at(n).map_or(n, |fold| fold.end)
    }

    /// The fold of a field not drawn as Markdown that `o` is inside of: the caret goes past it, not into it.
    fn whole_fold_at(&self, o: usize) -> Option<Range<usize>> {
        if self.markdown || self.masked { return None }
        self.folds.iter().map(|(range, _)| range.clone()).find(|range| range.start < o && o < range.end && range.end <= self.text.len())
    }

    fn line_start(&self, o: usize) -> usize {
        self.text[..o].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, o: usize) -> usize {
        self.text[o..].find('\n').map_or(self.text.len(), |i| o + i)
    }

    fn replace(&mut self, range: Range<usize>, s: &str, cx: &mut Context<Self>) {
        self.edit(range, s, true, cx)
    }

    /// Change the text; `keep` makes it a step to undo (a composition was kept when it began).
    fn edit(&mut self, range: Range<usize>, s: &str, keep: bool, cx: &mut Context<Self>) {
        self.hovered = None;
        let s = if self.multiline { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.replace(['\n', '\r'], " ") };
        if keep { self.remember(&range, &s) }
        self.text.replace_range(range.clone(), &s);
        self.revision += 1;
        let o = range.start + s.len();
        self.sel = o..o;
        self.reversed = false;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Keep the text as it is before a change. Letters typed one after
    /// another are one step, until a space, a line break or a move.
    fn remember(&mut self, range: &Range<usize>, s: &str) {
        let typed = range.is_empty() && s.chars().count() == 1 && !s.contains(char::is_whitespace);
        if !(typed && self.typing) { self.history.keep(self.text.clone(), self.sel.clone()) }
        self.history.redo.clear();
        self.typing = typed;
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_last(cx)
    }

    /// Go back to before the last change, as Cmd/Ctrl+Z does.
    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        let Some((text, sel)) = self.history.back(self.text.clone(), self.sel.clone()) else { return };
        self.text = text;
        self.restore(sel, cx);
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        let Some((text, sel)) = self.history.forward(self.text.clone(), self.sel.clone()) else { return };
        self.text = text;
        self.restore(sel, cx);
    }

    fn restore(&mut self, sel: Range<usize>, cx: &mut Context<Self>) {
        self.revision += 1;
        let end = self.text.len();
        self.sel = sel.start.min(end)..sel.end.min(end);
        (self.reversed, self.marked, self.typing) = (false, None, false);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        // Beside a citation drawn as a reader reads it, the first press selects it whole, as it is drawn, and the next takes it away.
        // A mention in a plain field goes at once: it is one thing.
        if self.sel.is_empty() && let Some(range) = self.fold_beside(self.cursor(), true) {
            if !self.markdown { return self.replace(range, "", cx) }
            (self.sel, self.reversed, self.typing) = (range, true, false);
            return cx.notify();
        }
        if self.sel.is_empty() {
            let p = self.prev(self.cursor());
            self.select_to(p, cx);
        }
        if !self.sel.is_empty() { self.replace(self.sel.clone(), "", cx) }
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() && let Some(range) = self.fold_beside(self.cursor(), false) {
            if !self.markdown { return self.replace(range, "", cx) }
            (self.sel, self.reversed, self.typing) = (range, false, false);
            return cx.notify();
        }
        if self.sel.is_empty() {
            let n = self.next(self.cursor());
            self.select_to(n, cx);
        }
        if !self.sel.is_empty() { self.replace(self.sel.clone(), "", cx) }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let o = if self.sel.is_empty() { self.prev(self.cursor()) } else { self.sel.start };
        self.move_to(o, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let o = if self.sel.is_empty() { self.next(self.cursor()) } else { self.sel.end };
        self.move_to(o, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let p = self.prev(self.cursor());
        self.select_to(p, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.next(self.cursor());
        self.select_to(n, cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let o = self.line_start(self.cursor());
        self.move_to(o, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let o = self.line_end(self.cursor());
        self.move_to(o, cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        let o = self.line_start(self.cursor());
        self.select_to(o, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        let o = self.line_end(self.cursor());
        self.select_to(o, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        self.sel = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.sel.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.sel.clone()].to_string()));
            self.replace(self.sel.clone(), "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        // A screenshot may come with a text fallback beside it: where pictures are taken, the picture is what was meant.
        if self.accepts_images {
            let images: Vec<Image> = item.entries().iter().filter_map(|entry| if let ClipboardEntry::Image(image) = entry { Some(image.clone()) } else { None }).collect();
            if !images.is_empty() {
                self.pasted.extend(images);
                return cx.emit(InputEvent::Images);
            }
        }
        if let Some(t) = item.text() {
            if self.asks_paste {
                self.pasted_text.push(t);
                return cx.emit(InputEvent::Pasted);
            }
            // Words copied in a word processor come with how they are set, where the field shows such marks.
            let html = if self.markdown { cx.read_html_from_clipboard() } else { None };
            self.paste_copied(&t, html.as_deref(), cx)
        }
    }

    /// Paste words that were copied as `text` and, by a program that sets words, as `html` too: in a field that
    /// shows marks they come with what the HTML sets them with (`wisp_core::copied`: raised, in italics, in a colour).
    pub fn paste_copied(&mut self, text: &str, html: Option<&str>, cx: &mut Context<Self>) {
        match html.filter(|_| self.markdown).and_then(|html| wisp_core::copied::copied(html, text)) {
            Some(set) => self.paste_text(&set, cx),
            None => self.paste_text(text, cx),
        }
    }

    fn enter(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline && !self.submit_on_enter {
            // In a list or a quote the next line goes on with it; Enter on an empty item ends it.
            if self.markdown && self.sel.is_empty() && self.marked.is_none() {
                let (start, at) = (self.line_start(self.cursor()), self.cursor());
                match wisp_core::markdown::continued(&self.text[start..self.line_end(at)]) {
                    Some(next) if at >= start + next.marker && next.empty => return self.replace(start..self.line_end(at), "", cx),
                    Some(next) if at >= start + next.marker => return self.replace(at..at, &format!("\n{}", next.prefix), cx),
                    _ => {}
                }
            }
            return self.replace(self.sel.clone(), "\n", cx);
        }
        cx.emit(InputEvent::Submit);
    }

    fn shift_enter(&mut self, _: &ShiftEnter, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.replace(self.sel.clone(), "\n", cx);
        }
        cx.emit(InputEvent::Submit);
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection_toolbar_visible { return self.dismiss_selection_toolbar(cx) }
        cx.emit(InputEvent::Cancel);
        // The dialog or panel around the field handles Escape too, unless it only closes the list.
        if !self.choosing { cx.propagate() }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.choosing { return cx.emit(InputEvent::Up) }
        // Nowhere to go in one line or in an empty field: the key is the window's, which moves in its list.
        if !self.multiline || self.text.is_empty() { return cx.propagate() }
        self.move_line(-1., cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.choosing { return cx.emit(InputEvent::Down) }
        if !self.multiline || self.text.is_empty() { return cx.propagate() }
        self.move_line(1., cx);
    }

    fn tab(&mut self, _: &Complete, _: &mut Window, cx: &mut Context<Self>) {
        if self.choosing { cx.emit(InputEvent::Tab) } else { cx.propagate() }
    }

    /// Move the caret a visual line up or down; past the first or last line it goes to the start or end.
    fn move_line(&mut self, dir: f32, cx: &mut Context<Self>) {
        if !self.multiline {
            return cx.propagate();
        }
        let Some(l) = &self.layout else { return };
        let shown = self.to_display(&l.map, self.cursor());
        let (Some(at), Some(row)) = (self.position_in(l, shown), row_of(l, shown)) else { return };
        let n = l.rows.iter().position(|r| std::ptr::eq(r, row)).unwrap_or(0);
        // The middle of the line above or below: in this paragraph, else in the one before or after it.
        let y = at.y + row.line_height * (0.5 + dir);
        let y = if y < row.top {
            n.checked_sub(1).map(|n| &l.rows[n]).map(|r| r.top + r.height() - r.line_height * 0.5)
        } else if y >= row.top + row.height() {
            l.rows.get(n + 1).map(|r| r.top + r.line_height * 0.5)
        } else {
            Some(y)
        };
        let target = match y {
            None if dir < 0. => 0,
            None => self.text.len(),
            Some(y) => self.text_offset(&l.map, self.index_in(l, point(at.x, y))),
        };
        self.move_to(target, cx);
    }

    // ---- displayed text (bullets when masked, Markdown drawn)

    fn display_text(&self) -> String {
        if self.masked { BULLET.repeat(self.text.chars().count()) } else { self.text.clone() }
    }

    fn to_display(&self, map: &DisplayMap, o: usize) -> usize {
        if self.masked { self.text[..o.min(self.text.len())].chars().count() * BULLET.len() } else { map.to_shown(o.min(self.text.len())) }
    }

    fn text_offset(&self, map: &DisplayMap, d: usize) -> usize {
        if !self.masked { return self.text.floor_char_boundary(map.to_source(d).min(self.text.len())) }
        self.text.char_indices().nth(d / BULLET.len()).map_or(self.text.len(), |(i, _)| i)
    }

    /// Where display offset `o` is drawn, relative to the text origin.
    fn position_in(&self, l: &Layout, o: usize) -> Option<Point<Pixels>> {
        let row = row_of(l, o)?;
        let p = row.line.position_for_index((o - row.start).min(row.line.len()), row.line_height)?;
        Some(point(row.x + p.x, p.y + row.top))
    }

    /// The display offset closest to a point relative to the text origin.
    fn index_in(&self, l: &Layout, p: Point<Pixels>) -> usize {
        // A picture over a line is that line's: a click on it goes to its caption, not to the paragraph before it.
        let over = |row: &Row| row.picture.as_ref().map_or(px(0.), |(_, drawn, _)| drawn.height + px(crate::write_figures::SHOT_GAP));
        let Some(row) = l.rows.iter().rev().find(|row| row.top - over(row) <= p.y).or(l.rows.first()) else { return 0 };
        let local = point((p.x - row.x).max(px(0.)), (p.y - row.top).max(px(0.)).min(row.height() - px(1.)));
        row.start + match row.line.closest_index_for_position(local, row.line_height) {
            Ok(i) | Err(i) => i,
        }
    }

    fn index_for_mouse(&self, p: Point<Pixels>) -> usize {
        let Some(l) = &self.layout else { return 0 };
        let local = point(p.x - l.bounds.left() + l.scroll_x, p.y - l.bounds.top());
        let drawn = self.index_in(l, local);
        if let Some((_, stands_at)) = l.map.invites.iter().find(|(shown, _)| shown.start <= drawn && drawn <= shown.end) { return *stands_at }
        self.text_offset(&l.map, drawn)
    }

    /// The stretch drawn as other words that a point is inside of, not at an edge of: a click there opens it.
    fn fold_under(&self, p: Point<Pixels>) -> Option<Range<usize>> {
        let l = self.layout.as_ref()?;
        let drawn = self.index_in(l, point(p.x - l.bounds.left() + l.scroll_x, p.y - l.bounds.top()));
        l.map.folds.iter().find(|(shown, _)| shown.start < drawn && drawn < shown.end).map(|(_, src)| src.clone())
    }

    /// The words drawn where nothing is written that a point is on: their place in the owner's list.
    fn ghost_under(&self, p: Point<Pixels>) -> Option<usize> {
        let l = self.layout.as_ref()?;
        let drawn = self.index_in(l, point(p.x - l.bounds.left() + l.scroll_x, p.y - l.bounds.top()));
        l.map.ghosts.iter().find(|(shown, _, _)| shown.start <= drawn && drawn <= shown.end).map(|(_, _, n)| *n)
    }

    /// How far below the top of the text the words `set_ghosts` gave as the n-th were last drawn; none before they were.
    pub fn ghost_top(&self, n: usize) -> Option<Pixels> {
        let layout = self.layout.as_ref()?;
        let &(_, start, _) = layout.map.ghosts.iter().find(|(_, _, at)| *at == n)?;
        Some(self.position_in(layout, start)?.y)
    }

    fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = false;
        window.focus(&self.focus);
        let i = self.index_for_mouse(ev.position);
        // Words that are not written are not selected: two or three clicks on them put the caret where they stand.
        self.pressed_ghost = if ev.modifiers.shift { None } else { self.ghost_under(ev.position) };
        if self.pressed_ghost.is_some() && ev.click_count > 1 {
            self.grain = None;
            return self.move_to(i, cx);
        }
        // ⌘ or Ctrl and a click on a link follows it; the caret stays where it was.
        if ev.modifiers.secondary() && !ev.modifiers.shift && ev.click_count == 1 && let Some(&(n, _)) = self.link_boxes.iter().find(|(_, b)| b.contains(&ev.position)) {
            self.leave_link(cx);
            cx.emit(InputEvent::LinkClicked(n, i));
            return;
        }
        self.selecting = true;
        // A click on a citation drawn as a reader reads it opens it: the caret goes in, before its closing bracket, and it is written out.
        let i = match self.fold_under(ev.position).filter(|_| self.markdown) {
            Some(fold) if ev.click_count == 1 && !ev.modifiers.shift && !ev.modifiers.secondary() => fold.end - 1,
            _ => i,
        };
        if self.markdown { self.reveal_held = Some(i..i) }
        // Two clicks a word, three a paragraph, ⌘ or Ctrl with one a sentence, as in Word.
        let unit = match ev.click_count {
            2 => Some(Unit::Word),
            n if n >= 3 => Some(Unit::Paragraph),
            _ => (ev.modifiers.secondary() && !ev.modifiers.shift).then_some(Unit::Sentence),
        };
        self.grain = None;
        let Some(unit) = unit else {
            return if ev.modifiers.shift { self.select_to(i, cx) } else { self.move_to(i, cx) };
        };
        // A hidden text gives nothing away about its words.
        if self.masked {
            self.selecting = false;
            self.sel = 0..self.text.len();
            self.reversed = false;
            return cx.notify();
        }
        let range = self.whole_cites(selection::around(&self.text, i, unit));
        self.grain = Some((unit, range.clone()));
        self.typing = false;
        self.selection_toolbar_dismissed = false;
        self.sel = range;
        self.reversed = false;
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            let hit = self.link_boxes.iter().find(|(_, b)| b.contains(&ev.position)).copied();
            if hit != self.hovered {
                self.hovered = hit;
                cx.emit(InputEvent::LinkHovered);
                cx.notify();
            }
        }
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            let i = self.index_for_mouse(ev.position);
            let Some((unit, first)) = &self.grain else { return self.select_to(i, cx) };
            let (sel, reversed) = selection::extend(&self.text, first, i, *unit);
            let sel = self.whole_cites(sel);
            if (&sel, reversed) != (&self.sel, self.reversed) {
                (self.sel, self.reversed) = (sel, reversed);
                cx.notify();
            }
        }
    }

    fn on_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.selecting = false;
            self.grain = None;
            self.reveal_held = None;
            // A click on marked words: the owner says what they are marked for.
            let at = self.cursor();
            if let Some(n) = self.pressed_ghost.take().filter(|_| self.sel.is_empty()) {
                cx.emit(InputEvent::GhostClicked(n));
            } else if self.sel.is_empty() && let Some(n) = self.marks.iter().position(|(range, _)| range.start <= at && at <= range.end && range.start < range.end) {
                cx.emit(InputEvent::MarkClicked(n))
            }
            cx.notify();
        }
    }

    fn dismiss_selection_toolbar(&mut self, cx: &mut Context<Self>) {
        self.selection_toolbar_dismissed = true;
        self.selection_toolbar_visible = false;
        cx.notify();
    }

    // ---- UTF-16 offsets, which the platform's input methods speak

    fn to16(&self, o: usize) -> usize {
        self.text[..o.min(self.text.len())].encode_utf16().count()
    }

    fn from16(&self, o16: usize) -> usize {
        let mut n = 0;
        for (i, ch) in self.text.char_indices() {
            if n >= o16 { return i }
            n += ch.len_utf16();
        }
        self.text.len()
    }

    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        self.to16(r.start)..self.to16(r.end)
    }

    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        self.from16(r.start)..self.from16(r.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let r = self.range8(&range);
        actual.replace(self.range16(&r));
        Some(self.text[r].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.sel), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, s: &str, _: &mut Window, cx: &mut Context<Self>) {
        let r = range.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.sel.clone());
        let composed = self.marked.take().is_some();
        self.edit(r, s, !composed, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, s: &str, new_sel: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let r = range.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.sel.clone());
        // Undo goes back to before the composition, not to the letters typed for it.
        if self.marked.is_none() {
            self.typing = false;
            self.remember(&r, "");
        }
        self.text.replace_range(r.clone(), s);
        self.revision += 1;
        self.marked = (!s.is_empty()).then(|| r.start..r.start + s.len());
        self.sel = new_sel
            .map(|ns| {
                let base16 = self.to16(r.start);
                self.from16(base16 + ns.start)..self.from16(base16 + ns.end)
            })
            .unwrap_or(r.start + s.len()..r.start + s.len());
        self.reversed = false;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let r = self.range8(&range);
        let l = self.layout.as_ref()?;
        let origin = point(l.bounds.left() - l.scroll_x, l.bounds.top());
        let (a, b) = (self.to_display(&l.map, r.start), self.to_display(&l.map, r.end));
        let line_height = row_of(l, b)?.line_height;
        let (a, b) = (self.position_in(l, a)?, self.position_in(l, b)?);
        Some(Bounds::from_corners(origin + a, origin + point(b.x, b.y + line_height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to16(self.index_for_mouse(p)))
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("text-input")
            // A field drawn as Markdown (the manuscript) is also `Markdown`: bold and italic have their keys there (shortcuts.rs).
            .key_context(if self.markdown { "TextInput Markdown" } else { "TextInput" })
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .flex_1()
            .min_w_0()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::shift_enter))
            .on_action(cx.listener(|_, _: &SubmitNow, _, cx| cx.emit(InputEvent::Submit)))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &Bold, _, cx| this.emphasize(true, cx)))
            .on_action(cx.listener(|this, _: &Italic, _, cx| this.emphasize(false, cx)))
            .on_action(cx.listener(|this, _: &Underline, _, cx| this.underline(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
            // A link is let go of when the pointer leaves the field, or the text moves under it.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| if !*hovered { this.leave_link(cx) }))
            .on_scroll_wheel(cx.listener(|this, _: &ScrollWheelEvent, _, cx| this.leave_link(cx)))
            .child(InputElement { input: cx.entity() })
    }
}

struct InputElement {
    input: Entity<TextInput>,
}

#[derive(Clone, Copy)]
struct SelectionGeometry {
    first: Bounds<Pixels>,
    last: Bounds<Pixels>,
    /// Where the toolbar may stand: what clips the field (the page it scrolls in), not the field's own bounds,
    /// which for a field a line or two high leave no room for it.
    viewport: Bounds<Pixels>,
}

impl SelectionGeometry {
    fn toolbar_origin(self, toolbar: Size<Pixels>) -> Point<Pixels> {
        let inset = px(6.);
        let gap = px(8.);
        // Under the last selected line, where a selection is let go of; over the first when there is no room
        // under it; with room at neither end (a selection taller than the view), at the foot of the view.
        let (above, below) = (self.first.top() - gap - toolbar.height, self.last.bottom() + gap);
        let (line, y) = if below + toolbar.height <= self.viewport.bottom() - inset || above < self.viewport.top() + inset { (self.last, below) } else { (self.first, above) };
        let left = self.viewport.left() + inset;
        let top = self.viewport.top() + inset;
        point(
            (line.center().x - toolbar.width / 2.).clamp(left, (self.viewport.right() - inset - toolbar.width).max(left)),
            y.clamp(top, (self.viewport.bottom() - inset - toolbar.height).max(top)),
        )
    }
}

/// Draw the editor normally, then place its toolbar using this frame's selection geometry.
/// Deferring the toolbar keeps it above the text and outside the scroll area's clipping layer.
pub fn with_selection_toolbar(input: &Entity<TextInput>, toolbar: impl IntoElement) -> impl IntoElement {
    SelectionToolbar { input: input.clone(), editor: input.clone().into_any_element(), toolbar: Some(toolbar.into_any_element()) }
}

struct SelectionToolbar {
    input: Entity<TextInput>,
    editor: AnyElement,
    toolbar: Option<AnyElement>,
}

impl IntoElement for SelectionToolbar {
    type Element = Self;
    fn into_element(self) -> Self { self }
}

impl Element for SelectionToolbar {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.editor.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.editor.prepaint(window, cx);
        let input = self.input.read(cx);
        if input.selecting || input.selection_toolbar_dismissed || !input.focus.is_focused(window) || input.selected().trim().is_empty() { return }
        let Some(geometry) = input.selection_geometry else { return };
        let available = geometry.viewport.size - size(px(12.), px(12.));
        if available.width <= px(0.) || available.height <= px(0.) { return }
        let Some(toolbar) = self.toolbar.take() else { return };
        let outside = self.input.clone();
        let clicked = self.input.clone();
        let mut toolbar = div()
            .id("text-selection-toolbar")
            .max_w(available.width)
            .max_h(available.height)
            .overflow_y_scroll()
            .rounded(px(10.))
            .border_1()
            .border_color(Theme::line_strong())
            .bg(Theme::bg_body())
            .shadow(crate::theme::shadow_panel())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(move |_, _, cx| outside.update(cx, |input, cx| input.dismiss_selection_toolbar(cx)))
            .on_click(move |_, _, cx| clicked.update(cx, |input, cx| input.dismiss_selection_toolbar(cx)))
            .child(toolbar)
            .into_any_element();
        let measured = toolbar.layout_as_root(size(AvailableSpace::MaxContent, AvailableSpace::MaxContent), window, cx);
        window.defer_draw(toolbar, geometry.toolbar_origin(measured), 1);
        self.input.update(cx, |input, _| input.selection_toolbar_visible = true);
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.editor.paint(window, cx);
    }
}

struct Prepaint {
    rows: Vec<Row>,
    map: DisplayMap,
    /// Behind the text: quote bars, rules, the ground of code.
    decor: Vec<PaintQuad>,
    /// Under the text whether the field has the keyboard or not.
    marks: Vec<PaintQuad>,
    selection: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    scroll_x: Pixels,
    /// The pictures of the lines that are pictures, where each is drawn.
    pictures: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
}

impl IntoElement for InputElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

/// The row a display offset is drawn in.
fn row_of(l: &Layout, o: usize) -> Option<&Row> {
    l.rows.iter().rev().find(|row| row.start <= o).or(l.rows.first())
}

/// The text to draw with its runs: the placeholder when empty, the marked
/// (composing) range underlined; Markdown drawn as it says (`shape_markdown`).
fn shape(input: &TextInput, style: &TextStyle, window: &mut Window, wrap: Option<Pixels>) -> (Vec<Row>, DisplayMap) {
    if input.markdown && (!input.text.is_empty() || !input.ghosts.is_empty()) && !input.masked { return shape_markdown(input, style, window, wrap) }
    if !input.text.is_empty() && !input.masked && !input.folds.is_empty() { return shape_folded(input, style, window, wrap) }
    let display = input.display_text();
    let (text, color) = if display.is_empty() { (crate::i18n::t(&input.placeholder).to_string(), input.paper_ink.map_or(Theme::text_placeholder(), |ink| ink.opacity(0.4))) } else { (display, style.color) };
    let run = TextRun { len: text.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
    let plain = DisplayMap::default();
    let marked = input.marked.as_ref().filter(|_| !input.text.is_empty()).map(|m| input.to_display(&plain, m.start)..input.to_display(&plain, m.end));
    let runs: Vec<TextRun> = match marked {
        Some(m) => vec![
            TextRun { len: m.start, ..run.clone() },
            TextRun { len: m.end - m.start, underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }), ..run.clone() },
            TextRun { len: text.len() - m.end, ..run },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        None => vec![run],
    };
    let font_size = style.font_size.to_pixels(window.rem_size());
    // From the style given, not the window's: the height is measured after the ancestors' text styles are gone.
    let line_height = style.line_height_in_pixels(window.rem_size());
    let shaped = window.text_system().shape_text(text.into(), font_size, &runs, wrap, None).unwrap_or_default();
    let mut rows = vec![];
    let (mut start, mut top) = (0, px(0.));
    for line in shaped {
        let len = line.len();
        let row = Row { line, start, top, x: px(0.), line_height, decor: Decor::None, picture: None };
        top += row.height();
        rows.push(row);
        start += len + 1;
    }
    (rows, plain)
}

/// A plain text with its folds drawn as their words in the accent (the question box's mentions), always: the caret
/// never goes inside one (`TextInput::whole_fold_at`). A fold that no longer is a bracketed stretch of the text, or
/// that overlaps the one before, is drawn as written.
fn shape_folded(input: &TextInput, style: &TextStyle, window: &mut Window, wrap: Option<Pixels>) -> (Vec<Row>, DisplayMap) {
    let text = &input.text;
    let mut folds: Vec<(Range<usize>, &str)> = input.folds.iter().filter(|(range, label)| !label.is_empty() && text.get(range.clone()).is_some_and(|written| written.starts_with('[') && written.ends_with(']'))).map(|(range, label)| (range.clone(), label.as_str())).collect();
    folds.sort_by_key(|(range, _)| range.start);
    let mut map = DisplayMap::default();
    let mut shown = String::new();
    let mut runs: Vec<TextRun> = vec![];
    let plain = TextRun { len: 0, font: style.font(), color: style.color, background_color: None, underline: None, strikethrough: None };
    // Written text, the letters being composed underlined.
    let written = |src: Range<usize>, shown: &mut String, map: &mut DisplayMap, runs: &mut Vec<TextRun>| {
        if src.is_empty() { return }
        let from = shown.len();
        shown.push_str(&text[src.clone()]);
        map.segs.push(Seg { src: src.clone(), shown: from..shown.len(), same: true });
        let m = input.marked.as_ref().map(|m| m.start.clamp(src.start, src.end)..m.end.clamp(src.start, src.end)).filter(|m| !m.is_empty());
        let underline = Some(UnderlineStyle { color: Some(style.color), thickness: px(1.), wavy: false });
        let parts = match m { Some(m) => [(m.start - src.start, None), (m.len(), underline), (src.end - m.end, None)], None => [(src.len(), None), (0, None), (0, None)] };
        for (len, underline) in parts {
            if len > 0 { runs.push(TextRun { len, underline, ..plain.clone() }) }
        }
    };
    let mut at = 0;
    for (range, label) in folds {
        if range.start < at { continue }
        written(at..range.start, &mut shown, &mut map, &mut runs);
        let from = shown.len();
        shown.push_str(label);
        map.segs.push(Seg { src: range.clone(), shown: from..shown.len(), same: false });
        map.folds.push((from..shown.len(), range.clone()));
        let mut font = style.font();
        font.weight = FontWeight::MEDIUM;
        runs.push(TextRun { len: label.len(), font, color: Theme::accent(), ..plain.clone() });
        at = range.end;
    }
    written(at..text.len(), &mut shown, &mut map, &mut runs);
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line_height = style.line_height_in_pixels(window.rem_size());
    let shaped = window.text_system().shape_text(shown.into(), font_size, &runs, wrap, None).unwrap_or_default();
    let mut rows = vec![];
    let (mut start, mut top) = (0, px(0.));
    for line in shaped {
        let len = line.len();
        let row = Row { line, start, top, x: px(0.), line_height, decor: Decor::None, picture: None };
        top += row.height();
        rows.push(row);
        start += len + 1;
    }
    (rows, map)
}

/// How much larger a heading is set than the text, by its level.
fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 1.4,
        2 => 1.25,
        3 => 1.12,
        _ => 1.,
    }
}

/// How far a quote's text is set in, per level.
const QUOTE_INDENT: f32 = 16.;
/// How far code is set in from its ground's edge.
const CODE_INDENT: f32 = 10.;

/// Whether a stretch drawn as other words is written out: the caret is inside it (at an edge it stays as it is
/// drawn, so typing next to it moves nothing), or what is selected is all inside it, a part of it being changed.
/// A selection that reaches past it leaves it as it is drawn: selecting a paragraph moves none of its words.
fn opens(range: &Range<usize>, reveal: &Range<usize>) -> bool {
    range.start < reveal.start && reveal.end < range.end
}

/// A selection from `anchor` whose other end goes from `was` to `o`, among citations drawn as a reader reads them.
/// A citation is one thing to a selection that is not all inside it: the end that moves steps over it, the way it
/// was going, and the end that stays takes it in.
fn stepped(cites: impl Iterator<Item = Range<usize>>, was: usize, mut anchor: usize, mut o: usize) -> (usize, usize) {
    for cite in cites {
        let within = |at: usize| cite.start < at && at < cite.end;
        match (within(anchor), within(o)) {
            (false, true) => o = if o < was { cite.start } else { cite.end },
            (true, false) => anchor = if o < anchor { cite.end } else { cite.start },
            _ => {}
        }
    }
    (anchor, o)
}

/// `sel` with each end that stands in a citation the selection is not within moved out to that citation's edge.
fn widened(cites: impl Iterator<Item = Range<usize>>, mut sel: Range<usize>) -> Range<usize> {
    if sel.is_empty() { return sel }
    for cite in cites {
        if opens(&cite, &sel) { continue }
        if cite.start < sel.start && sel.start < cite.end { sel.start = cite.start }
        if cite.start < sel.end && sel.end < cite.end { sel.end = cite.end }
    }
    sel
}

/// The selection and the composition after a change from elsewhere (`edits` of the text): each stays with its words;
/// a composition the change reaches into ends, so it never covers the other's words.
fn absorbed(edits: &[(Range<usize>, Range<usize>)], sel: Range<usize>, marked: Option<Range<usize>>) -> (Range<usize>, Option<Range<usize>>) {
    let at = |o: usize| wisp_core::threeway::moved(o, edits);
    (at(sel.start)..at(sel.end), marked.filter(|marked| !wisp_core::threeway::meets(marked, edits)).map(|marked| at(marked.start)..at(marked.end)))
}

/// A text Undo or Redo goes to: the text and selection before a step, and the text the step left when a change from
/// elsewhere came after it (else that is the text kept above it, or the field's own).
struct Kept {
    text: String,
    sel: Range<usize>,
    after: Option<String>,
}

/// What Undo and Redo go back and forward to: the text and selection before each step, and after each one undone.
/// Going back takes back one step from the text as it is now: when a change came from elsewhere since the step
/// (`TextInput::absorb`), the step's own change is taken out of what the field holds now (`threeway::merge3`, the
/// library's words kept where they meet), so going back never takes the other's words out, and only that one step,
/// a local change, is put together, once, when it is taken.
#[derive(Default)]
struct History {
    undo: Vec<Kept>,
    redo: Vec<Kept>,
}

impl History {
    /// The text before a step, to go back to.
    fn keep(&mut self, text: String, sel: Range<usize>) {
        self.undo.push(Kept { text, sel, after: None });
        if self.undo.len() > UNDO_STEPS { self.undo.remove(0); }
    }

    /// A change from elsewhere is about to come into `now`: what the last step each way left is kept as it was.
    fn came(&mut self, now: &str) {
        for stack in [&mut self.undo, &mut self.redo] {
            if let Some(top) = stack.last_mut() && top.after.is_none() { top.after = Some(now.to_string()) }
        }
    }

    /// Undo: `now` with the last step taken back; `now` is kept for Redo.
    fn back(&mut self, now: String, sel: Range<usize>) -> Option<(String, Range<usize>)> {
        let kept = self.undo.pop()?;
        let made = Self::taken_back(&mut self.undo, kept, &now);
        self.redo.push(Kept { text: now, sel, after: None });
        Some(made)
    }

    /// Redo: `now` with the last Undo taken back; `now` is kept for Undo.
    fn forward(&mut self, now: String, sel: Range<usize>) -> Option<(String, Range<usize>)> {
        let kept = self.redo.pop()?;
        let made = Self::taken_back(&mut self.redo, kept, &now);
        self.undo.push(Kept { text: now, sel, after: None });
        Some(made)
    }

    /// The text before a step taken from `stack`, as `now` holds it. The step below learns what it left: this one's text.
    fn taken_back(stack: &mut [Kept], kept: Kept, now: &str) -> (String, Range<usize>) {
        if let Some(below) = stack.last_mut() && below.after.is_none() { below.after = Some(kept.text.clone()) }
        let after = kept.after.as_deref().unwrap_or(now);
        if after == now { return (kept.text, kept.sel) }
        let text = wisp_core::threeway::merge3(after, &kept.text, now, wisp_core::threeway::Meet::Theirs).text;
        let sel = absorbed(&wisp_core::threeway::edits(&kept.text, &text), kept.sel, None).0;
        (text, sel)
    }
}

/// Markdown drawn as it says, a paragraph at a time: headings larger,
/// emphasis, code and links in their style, a bullet for `-`, quotes set in
/// behind a bar. The syntax is hidden but on the lines the selection or the
/// caret is on, where it is drawn faintly so it can be edited.
fn shape_markdown(input: &TextInput, style: &TextStyle, window: &mut Window, wrap: Option<Pixels>) -> (Vec<Row>, DisplayMap) {
    use wisp_core::markdown::{self, Part};
    let text = &input.text;
    let focused = input.focus.is_focused(window);
    let reveal = input.reveal_held.clone().unwrap_or(input.sel.clone());
    let font_size = style.font_size.to_pixels(window.rem_size());
    let base_height = style.line_height_in_pixels(window.rem_size());
    let mut map = DisplayMap::default();
    let mut rows: Vec<Row> = vec![];
    let (mut start, mut top) = (0usize, px(0.));
    let lines = markdown::lines(text);
    let empty = |n: usize| text[lines[n].range.clone()].trim().is_empty();
    // A blank line's height, which parts a paragraph not written from those around it as a blank line would.
    let blank = base_height * crate::theme::paragraph_factor();
    for (n, line) in lines.iter().enumerate() {
        // The paragraphs not written that stood before this one: each on a line of its own, parted from it as the one before it is.
        for (g, ghost) in input.ghosts.iter().enumerate().filter(|(_, ghost)| ghost.place == Place::Before && ghost.at == line.range.start) {
            put_ghost_row(ghost, g, ghost.at, false, style.font(), font_size, base_height, wrap, window, &mut rows, &mut map, &mut start, &mut top);
            if n > 0 && empty(n - 1) { top += blank }
        }
        let revealed = focused && line.range.start <= reveal.end && reveal.start <= line.range.end;
        let mut shown = String::new();
        let mut runs: Vec<TextRun> = vec![];
        let base_color = if line.quote > 0 { Theme::text_secondary() } else { style.color };
        // The words not written that stand inside this line, in order: before what is written at their byte.
        let inline: Vec<(usize, usize)> = input.ghosts.iter().enumerate().filter(|(_, ghost)| ghost.place == Place::Inline && line.range.start <= ghost.at && ghost.at <= line.range.end && text.is_char_boundary(ghost.at)).map(|(n, ghost)| (ghost.at, n)).collect();
        let mut next = 0;
        for piece in &line.pieces {
            let written = &text[piece.range.clone()];
            let hidden = piece.part == Part::Syntax && !revealed;
            // A citation as a reader will read it, unless the caret or all of what is selected is inside it.
            let folded = piece.cite.then(|| input.folds.iter().find(|(range, _)| *range == piece.range)).flatten().filter(|(range, _)| !(focused && opens(range, &reveal))).map(|(_, label)| label.as_str());
            // Raised words (`^72^`) in raised characters, lowered ones (`~2~`) in lowered, while their marks are out of sight: nothing here is drawn off the line.
            let raised = ((piece.marks.sup || piece.marks.sub) && piece.part == Part::Text && !revealed && folded.is_none()).then(|| if piece.marks.sup { wisp_core::markdown::raised(written) } else { wisp_core::markdown::lowered(written) }).flatten();
            let drawn: &str = if let Some(label) = folded { label } else if let Some(raised) = &raised { raised } else if piece.part == Part::Bullet && !revealed { "•" } else if hidden { "" } else { written };
            let same = drawn.len() == written.len() && !hidden && drawn == written;
            let marks = &piece.marks;
            let mut font = style.font();
            if marks.bold || line.heading > 0 { font.weight = FontWeight::SEMIBOLD }
            if marks.italic { font.style = FontStyle::Italic }
            if marks.code || line.code { font.family = crate::theme::MONO_FONT.into() }
            let color = match piece.part {
                Part::Syntax => Theme::text_tertiary(),
                Part::Bullet => Theme::text_secondary(),
                Part::Text if marks.link.is_some() || piece.cite => Theme::accent(),
                // Words the person gave a colour (`[words]{color=red}`).
                Part::Text if marks.color.is_some() => Theme::written_ink(marks.color.as_deref().unwrap_or_default()),
                // Raised words with no raised characters to draw them in (`n^th^`), their carets out of sight: set back a little.
                Part::Text if (marks.sup || marks.sub) && raised.is_none() && !revealed => Theme::text_secondary(),
                // A picture's caption is set a little back from the text.
                Part::Text if line.picture.is_some() => Theme::text_secondary(),
                Part::Text => base_color,
            };
            let run = TextRun {
                len: 0,
                font,
                color,
                background_color: (marks.code && !line.code).then(Theme::groove).or_else(|| marks.background.as_deref().map(Theme::written_marker)),
                underline: match &marks.link {
                    Some(_) => Some(UnderlineStyle { color: Some(Theme::accent().opacity(0.5)), thickness: px(1.), wavy: false }),
                    None => marks.underline.then_some(UnderlineStyle { color: None, thickness: px(1.), wavy: false }),
                },
                strikethrough: marks.strike.then(|| StrikethroughStyle { thickness: px(1.), color: None }),
            };
            // Words not written stand inside words drawn as written; before anything else (a citation drawn as read, a mark).
            let cuttable = same && folded.is_none() && piece.part == Part::Text;
            while let Some(&(at, n)) = inline.get(next).filter(|(at, _)| *at <= piece.range.start || (!cuttable && *at < piece.range.end)) {
                put_ghost(&input.ghosts[n], n, at.min(piece.range.start), &run, start, &mut shown, &mut runs, &mut map);
                next += 1;
            }
            // The letters being composed are underlined; they are always drawn as typed.
            let marked = input.marked.as_ref().filter(|_| piece.part != Part::Bullet);
            let mut from = piece.range.start;
            loop {
                let cut = inline.get(next).map(|(at, _)| *at).filter(|at| cuttable && from < *at && *at < piece.range.end);
                let to = cut.unwrap_or(piece.range.end);
                put_stretch(from..to, if cuttable { &text[from..to] } else { drawn }, same, folded.is_some(), &run, marked, start, &mut shown, &mut runs, &mut map);
                let Some(at) = cut else { break };
                put_ghost(&input.ghosts[inline[next].1], inline[next].1, at, &run, start, &mut shown, &mut runs, &mut map);
                next += 1;
                from = at;
            }
        }
        // Those at the end of the line.
        let plain = TextRun { len: 0, font: style.font(), color: base_color, background_color: None, underline: None, strikethrough: None };
        for &(_, n) in &inline[next..] { put_ghost(&input.ghosts[n], n, line.range.end, &plain, start, &mut shown, &mut runs, &mut map) }
        // A picture without a caption says where one is written, while its line is not being edited. A click on
        // those words lands between the brackets: they stand for the empty caption there.
        if line.picture.is_some() && shown.is_empty() && !revealed && let Some(last) = map.segs.pop() {
            let invite = if line.picture.as_ref().is_some_and(|address| input.pictures.contains_key(&text[address.clone()])) { crate::i18n::t("在这里写图注…") } else { crate::i18n::t("图片 · 在这里写图注…") };
            let from = start;
            map.invites.push((from..from + invite.len(), last.src.start));
            map.segs.push(Seg { src: last.src.start..last.src.start, shown: from..from + invite.len(), same: false });
            map.segs.push(Seg { src: last.src, shown: from + invite.len()..from + invite.len(), same: false });
            shown.push_str(invite);
            runs.push(TextRun { len: invite.len(), font: style.font(), color: Theme::text_placeholder(), background_color: None, underline: None, strikethrough: None });
        }
        let scale = heading_scale(line.heading);
        let (size, mut line_height) = if line.code { (font_size * 0.9, base_height) } else { (font_size * scale, (base_height * scale).round()) };
        let x = px(QUOTE_INDENT * line.quote as f32) + if line.code { px(CODE_INDENT) } else { px(0.) };
        let decor = if line.code {
            Decor::Code
        } else if line.rule && shown.is_empty() {
            Decor::Rule
        } else if line.quote > 0 {
            Decor::Quote(line.quote)
        } else {
            Decor::None
        };
        // Room between paragraphs, more over a heading; none inside a list, a quote or code.
        let gap = if n == 0 || empty(n) || empty(n - 1) {
            px(0.)
        } else if line.heading > 0 {
            (base_height * 0.5).round()
        } else if (line.item.is_some() && lines[n - 1].item.is_some()) || (line.code && lines[n - 1].code) || (line.quote > 0 && lines[n - 1].quote > 0) {
            px(0.)
        } else {
            (base_height * 0.3).round()
        };
        // A blank line is the paragraph separator in Markdown. Its visual height can change
        // without inserting/removing characters, and the caret/selection use the same row metrics.
        let paragraph_factor = crate::theme::paragraph_factor();
        if empty(n) && !line.code { line_height *= paragraph_factor }
        top += gap * paragraph_factor;
        let len = shown.len();
        // A picture's line has its picture over it, whole in the column and in the middle of it: the room is made above the words.
        let picture = line.picture.as_ref().and_then(|address| input.pictures.get(&text[address.clone()])).zip(wrap).map(|(image, wrap)| {
            let natural = image.size(0);
            let (w, h) = crate::write_figures::shot_size((natural.width.0 as f32, natural.height.0 as f32), f32::from(wrap - x), window.scale_factor().min(2.));
            (image.clone(), gpui::size(px(w), px(h)), x + ((wrap - x - px(w)) / 2.).max(px(0.)).floor())
        });
        if let Some((_, drawn, _)) = &picture { top += drawn.height + px(crate::write_figures::SHOT_GAP) }
        let wrap = wrap.map(|w| (w - x).max(px(40.)));
        let shaped = window.text_system().shape_text(shown.into(), size, &runs, wrap, None).unwrap_or_default();
        let Some(shaped) = shaped.into_iter().next() else { continue };
        let row = Row { line: shaped, start, top, x, line_height, decor, picture };
        top += row.height();
        rows.push(row);
        start += len + 1;
        // The line break, drawn as written.
        if line.range.end < text.len() { map.segs.push(Seg { src: line.range.end..line.range.end + 1, shown: start - 1..start, same: true }) }
    }
    // The paragraphs not written that stood after all the text, parted from it as by a blank line.
    let mut parted = !lines.is_empty() && !empty(lines.len() - 1);
    for (g, ghost) in input.ghosts.iter().enumerate().filter(|(_, ghost)| ghost.place == Place::End) {
        if parted { top += blank }
        put_ghost_row(ghost, g, text.len(), true, style.font(), font_size, base_height, wrap, window, &mut rows, &mut map, &mut start, &mut top);
        parted = true;
    }
    (rows, map)
}

/// The struck look of words drawn where nothing is written, in the font of the words around them.
fn ghost_run(ghost: &Ghost, font: Font, len: usize) -> TextRun {
    TextRun { len, font, color: ghost.color, background_color: ghost.ground, underline: None, strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: Some(ghost.color) }) }
}

/// A stretch of a line drawn: `drawn` for the bytes `src` of the text, in `run`'s look, the letters being composed
/// (`marked`) underlined where it is drawn as written.
#[allow(clippy::too_many_arguments)]
fn put_stretch(src: Range<usize>, drawn: &str, same: bool, folded: bool, run: &TextRun, marked: Option<&Range<usize>>, start: usize, shown: &mut String, runs: &mut Vec<TextRun>, map: &mut DisplayMap) {
    let from = start + shown.len();
    map.segs.push(Seg { src: src.clone(), shown: from..from + drawn.len(), same });
    if folded { map.folds.push((from..from + drawn.len(), src.clone())) }
    if drawn.is_empty() { return }
    shown.push_str(drawn);
    let run = TextRun { len: drawn.len(), ..run.clone() };
    match marked.filter(|m| same && m.start < src.end && src.start < m.end) {
        Some(m) => {
            let (a, b) = (m.start.max(src.start) - src.start, m.end.min(src.end) - src.start);
            let underline = Some(UnderlineStyle { color: Some(run.color), thickness: px(1.), wavy: false });
            for (len, underline) in [(a, run.underline), (b - a, underline), (drawn.len() - b, run.underline)] {
                if len > 0 { runs.push(TextRun { len, underline, ..run.clone() }) }
            }
        }
        None => runs.push(run),
    }
}

/// Words not written put into a line at byte `at`, in the font of `run`.
#[allow(clippy::too_many_arguments)]
fn put_ghost(ghost: &Ghost, n: usize, at: usize, run: &TextRun, start: usize, shown: &mut String, runs: &mut Vec<TextRun>, map: &mut DisplayMap) {
    let from = start + shown.len();
    map.segs.push(Seg { src: at..at, shown: from..from + ghost.text.len(), same: false });
    map.ghosts.push((from..from + ghost.text.len(), from, n));
    if ghost.text.is_empty() { return }
    shown.push_str(&ghost.text);
    runs.push(ghost_run(ghost, run.font.clone(), ghost.text.len()));
}

/// A paragraph not written, on a line of its own: before the line that starts at byte `at`, or (`end`) after all the
/// text. It stands at `at`, a click on it puts the caret there; its line break is drawn with it.
#[allow(clippy::too_many_arguments)]
fn put_ghost_row(ghost: &Ghost, n: usize, at: usize, end: bool, font: Font, size: Pixels, line_height: Pixels, wrap: Option<Pixels>, window: &mut Window, rows: &mut Vec<Row>, map: &mut DisplayMap, start: &mut usize, top: &mut Pixels) {
    let runs = [ghost_run(ghost, font, ghost.text.len())];
    let runs: &[TextRun] = if ghost.text.is_empty() { &[] } else { &runs };
    let shaped = window.text_system().shape_text(ghost.text.clone().into(), size, runs, wrap.map(|w| w.max(px(40.))), None).unwrap_or_default();
    let Some(line) = shaped.into_iter().next() else { return };
    let (from, len) = (*start, ghost.text.len());
    // After the text there is no line break of its own before the row: the one drawn there is the row's.
    let drawn = if end { from.saturating_sub(1)..from + len } else { from..from + len + 1 };
    map.segs.push(Seg { src: at..at, shown: drawn.clone(), same: false });
    map.ghosts.push((drawn, from, n));
    let row = Row { line, start: from, top: *top, x: px(0.), line_height, decor: Decor::None, picture: None };
    *top += row.height();
    rows.push(row);
    *start += len + 1;
}

impl Element for InputElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let line_height = window.line_height();
        let input = self.input.read(cx);
        if !input.multiline {
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        let entity = self.input.clone();
        let text_style = window.text_style();
        let min = line_height * input.min_lines as f32;
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let (rows, _) = shape(entity.read(cx), &text_style, window, width);
            let height = rows.last().map_or(px(0.), |row| row.top + row.height());
            size(width.unwrap_or(px(240.)), height.max(min))
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Prepaint {
        let input = self.input.read(cx);
        let style = window.text_style();
        let (rows, map) = shape(input, &style, window, input.multiline.then_some(bounds.size.width));
        let probe = Layout { rows, map, bounds, scroll_x: px(0.) };
        let cursor = input.to_display(&probe.map, input.cursor());
        let caret_at = input.position_in(&probe, cursor).unwrap_or_default();
        // A single line scrolls sideways to keep the caret in view.
        let mut scroll_x = px(0.);
        if !input.multiline {
            let width = bounds.size.width - px(2.);
            // Unfocused, a long value shows its beginning rather than wherever the caret was left.
            scroll_x = if input.focus.is_focused(window) { input.scroll_x.min(caret_at.x).max(caret_at.x - width).max(px(0.)) } else { px(0.) };
        }
        // In a scroll area of its owner, the caret that moved (or text typed) is brought into sight there.
        let at = (input.cursor(), input.text.len(), bounds.size.width);
        let follow = input.follow.clone().filter(|_| input.multiline && input.focus.is_focused(window) && at != input.followed);
        if let Some(handle) = &follow {
            let view = handle.bounds();
            let line = row_of(&probe, cursor).map_or(window.line_height(), |row| row.line_height);
            let (top, bottom) = (bounds.top() + caret_at.y, bounds.top() + caret_at.y + line);
            let mut offset = handle.offset();
            if top < view.top() { offset.y += view.top() - top } else if bottom > view.bottom() { offset.y -= bottom - view.bottom() }
            if offset != handle.offset() {
                handle.set_offset(offset);
                window.refresh();
            }
        }
        let origin = point(bounds.left() - scroll_x, bounds.top());
        // The rows a stretch of the drawn text covers, line by line.
        let quads = |a: usize, b: usize, color: Hsla| {
            let mut quads = vec![];
            for row in &probe.rows {
                let (line, start, top, line_height) = (&row.line, row.start, row.top, row.line_height);
                let (from, to) = (a.max(start), b.min(start + line.len()));
                if from > to || (from == to && !(a < start && b > start + line.len())) { continue }
                let (Some(mut p), Some(q)) = (line.position_for_index(from - start, line_height), line.position_for_index(to - start, line_height)) else { continue };
                // A stretch that begins where the line wraps begins on the next line, not at the end of this one.
                if from < to {
                    let next = (from - start + 1..=line.text.len()).find(|at| line.text.is_char_boundary(*at));
                    if let Some(after) = next.and_then(|at| line.position_for_index(at, line_height)) && after.y > p.y { p = point(px(0.), after.y) }
                }
                let x0 = row.x;
                let quad = |l: Pixels, r: Pixels, y: Pixels| fill(Bounds::from_corners(origin + point(l, top + y), origin + point(r, top + y + line_height)), color);
                if p.y == q.y {
                    quads.push(quad(x0 + p.x, x0 + q.x, p.y));
                } else {
                    quads.push(quad(x0 + p.x, bounds.size.width, p.y));
                    let mut y = p.y + line_height;
                    while y < q.y {
                        quads.push(quad(x0, bounds.size.width, y));
                        y += line_height;
                    }
                    quads.push(quad(x0, x0 + q.x, q.y));
                }
            }
            quads
        };
        // What is drawn where nothing is written is never selected nor marked: a stretch over it is drawn on either side of it.
        let apart = |a: usize, b: usize| -> Vec<(usize, usize)> {
            let (mut out, mut at) = (vec![], a);
            for (ghost, _, _) in &probe.map.ghosts {
                if ghost.end <= at || ghost.start >= b { continue }
                if ghost.start > at { out.push((at, ghost.start)) }
                at = at.max(ghost.end);
            }
            if at < b || out.is_empty() { out.push((at.min(b), b)) }
            out
        };
        let selection = if input.sel.is_empty() { vec![] } else { apart(input.to_display(&probe.map, input.sel.start), input.to_display(&probe.map, input.sel.end)).into_iter().flat_map(|(a, b)| quads(a, b, Theme::selection())).collect() };
        let mut marks: Vec<PaintQuad> = input.marks.iter().filter(|(range, _)| range.start < range.end && range.end <= input.text.len() && !input.masked).flat_map(|(range, color)| apart(input.to_display(&probe.map, range.start), input.to_display(&probe.map, range.end)).into_iter().flat_map(|(a, b)| quads(a, b, *color)).collect::<Vec<_>>()).collect();
        // The links where they are drawn and can be pointed at; the one under the pointer on a faint tint.
        let shown = bounds.intersect(&window.content_mask().bounds);
        let link_boxes: Vec<(usize, Bounds<Pixels>)> = input
            .links
            .iter()
            .enumerate()
            .filter(|(_, range)| range.start < range.end && range.end <= input.text.len() && !input.masked)
            .flat_map(|(n, range)| quads(input.to_display(&probe.map, range.start), input.to_display(&probe.map, range.end), Theme::link_hover()).into_iter().map(move |quad| (n, quad)))
            .filter(|(_, quad)| !quad.bounds.intersect(&shown).is_empty())
            .map(|(n, quad)| {
                if input.hovered.is_some_and(|(at, _)| at == n) { marks.push(quad.clone()) }
                (n, quad.bounds.intersect(&shown))
            })
            .collect();
        let line_height = row_of(&probe, cursor).map_or(window.line_height(), |row| row.line_height);
        let caret = input.sel.is_empty().then(|| fill(Bounds::new(origin + point(caret_at.x, caret_at.y + px(1.)), size(px(1.5), line_height - px(2.))), input.paper_ink.unwrap_or(Theme::text())));
        let decor = probe
            .rows
            .iter()
            .flat_map(|row| {
                let (top, height) = (row.top, row.height());
                match row.decor {
                    Decor::None => vec![],
                    Decor::Quote(depth) => (0..depth).map(|n| fill(Bounds::new(origin + point(px(QUOTE_INDENT * n as f32 + 2.), top), size(px(3.), height)), Theme::line_strong())).collect(),
                    Decor::Rule => vec![fill(Bounds::new(origin + point(px(0.), top + (height / 2.).round()), size(bounds.size.width, px(1.))), Theme::line_strong())],
                    Decor::Code => vec![fill(Bounds::new(origin + point(row.x - px(CODE_INDENT), top), size(bounds.size.width - row.x + px(CODE_INDENT), height)), Theme::bg_sunken())],
                }
            })
            .collect();
        let pictures = probe.rows.iter().filter_map(|row| row.picture.as_ref().map(|(image, drawn, left)| (Bounds::new(origin + point(*left, row.top - drawn.height - px(crate::write_figures::SHOT_GAP)), *drawn), image.clone()))).collect();
        // The lines of the selection the field shows; its toolbar may stand outside the field, in what clips it.
        let visible: Vec<_> = selection.iter().map(|quad| quad.bounds.intersect(&shown)).filter(|bounds| !bounds.is_empty()).collect();
        let geometry = visible.first().zip(visible.last()).map(|(&first, &last)| SelectionGeometry { first, last, viewport: window.content_mask().bounds });
        self.input.update(cx, |input, cx| {
            // The text moved under the pointer (the page around it changed): the link is let go of, and the owner's card with it.
            if input.hovered.is_some_and(|hovered| !link_boxes.contains(&hovered)) {
                input.hovered = None;
                cx.emit(InputEvent::LinkHovered);
            }
            if follow.is_some() { input.followed = at }
            input.link_boxes = link_boxes;
            input.selection_geometry = geometry;
            input.selection_toolbar_visible = false;
        });
        Prepaint { rows: probe.rows, map: probe.map, decor, marks, selection, caret, scroll_x, pictures }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), prepaint: &mut Prepaint, window: &mut Window, cx: &mut App) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let origin = point(bounds.left() - prepaint.scroll_x, bounds.top());
        let rows = std::mem::take(&mut prepaint.rows);
        let focused = focus.is_focused(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in prepaint.decor.drain(..) {
                window.paint_quad(quad);
            }
            // What the runs lay under their words (a span marked with a colour, code), under a comment's tint.
            for row in &rows {
                let _ = row.line.paint_background(origin + point(row.x, row.top), row.line_height, TextAlign::Left, None, window, cx);
            }
            for quad in prepaint.marks.drain(..) {
                window.paint_quad(quad);
            }
            for (at, image) in prepaint.pictures.drain(..) {
                // On the white of a page, as the figure library shows it: a picture with a clear ground reads the same in the dark.
                window.paint_quad(fill(at, gpui::white()));
                let _ = window.paint_image(at, Corners::default(), image, 0, false);
            }
            if focused {
                for quad in prepaint.selection.drain(..) {
                    window.paint_quad(quad);
                }
            }
            for row in &rows {
                let _ = row.line.paint(origin + point(row.x, row.top), row.line_height, TextAlign::Left, None, window, cx);
            }
            if focused && let Some(caret) = prepaint.caret.take() {
                window.paint_quad(caret);
            }
        });
        let scroll_x = prepaint.scroll_x;
        let map = std::mem::take(&mut prepaint.map);
        self.input.update(cx, |input, _| {
            input.scroll_x = scroll_x;
            let layout = Layout { rows, map, bounds, scroll_x };
            let tops: Vec<Pixels> = input.marks.iter().map(|(range, _)| input.position_in(&layout, input.to_display(&layout.map, range.start.min(input.text.len()))).map_or(px(0.), |p| p.y)).collect();
            // What the owner drew beside the marks was placed by the last frame's: draw again with these.
            if tops != input.mark_tops {
                input.mark_tops = tops;
                window.request_animation_frame();
            }
            input.layout = Some(layout);
        });
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{DisplayMap, History, Seg, absorbed, opens, stepped, widened};

    /// Ann's History after she typed `steps` (each the text after it), a change from elsewhere having come into the last.
    fn history_of(steps: &[String]) -> History {
        let mut history = History::default();
        for text in &steps[..steps.len() - 1] { history.keep(text.clone(), 0..0) }
        history.came(&steps[steps.len() - 1]);
        history
    }

    #[test]
    fn undo_after_another_change_came_in_takes_back_only_ones_own() {
        // Ann typed twice in the first paragraph, each saved. Then a round put Ben's third paragraph into what she last saved.
        let steps = ["Roots sense water.\n\nDrought.\n\nOpen.", "Roots sense water and.\n\nDrought.\n\nOpen.", "Roots sense water and salt.\n\nDrought.\n\nOpen."].map(String::from);
        let theirs = "Roots sense water and salt.\n\nDrought.\n\nSettled, says Ben.";
        let mut history = history_of(&steps);
        // Going back takes out her words, never his.
        let (back, _) = history.back(theirs.into(), 0..0).unwrap();
        assert_eq!(back, "Roots sense water and.\n\nDrought.\n\nSettled, says Ben.");
        let (back, _) = history.back(back, 0..0).unwrap();
        assert_eq!(back, "Roots sense water.\n\nDrought.\n\nSettled, says Ben.");
        assert!(history.back(back.clone(), 0..0).is_none());
        // Forward again to the text the round left; nothing waits to be put in any more.
        let (forward, _) = history.forward(back, 0..0).unwrap();
        let (forward, _) = history.forward(forward, 0..0).unwrap();
        assert_eq!(forward, theirs);
        // Ann had broken a paragraph in two; Ben changed the second half. Going back joins them again, his word in it once.
        let steps = ["Roots sense water. Drought changes branching.", "Roots sense water.\n\nDrought changes branching."].map(String::from);
        let mut history = history_of(&steps);
        assert_eq!(history.back("Roots sense water.\n\nDrought alters branching.".into(), 0..0).unwrap().0, "Roots sense water. Drought alters branching.");
    }

    #[test]
    fn a_change_from_elsewhere_leaves_the_caret_and_the_composition_with_their_words() {
        let (old, new) = ("Roots sense water.\n\nDrought changes branching.", "Roots, says Ben, sense water.\n\nDrought changes branching.");
        let edits = wisp_core::threeway::edits(old, new);
        let at = |words: &str| new.find(words).unwrap();
        // The caret in the second paragraph goes with its words; a selection of "water" too.
        let caret = old.find("changes").unwrap();
        assert_eq!(absorbed(&edits, caret..caret, None).0, at("changes")..at("changes"));
        let water = old.find("water").unwrap();
        assert_eq!(absorbed(&edits, water..water + 5, None).0, at("water")..at("water") + 5);
        // A composition beside the change stays, moved; one the change reaches into ends.
        assert_eq!(absorbed(&edits, caret..caret, Some(caret..caret + 3)).1, Some(at("changes")..at("changes") + 3));
        assert_eq!(absorbed(&edits, 0..0, Some(0..8)).1, None);
    }

    /// A few-line generator of numbers, the same for the same seed.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n.max(1)
        }
    }

    fn words_of(text: &str) -> Vec<std::ops::Range<usize>> {
        let (mut out, mut start) = (vec![], None);
        for (at, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => { out.push(from..at); start = None }
                _ => {}
            }
        }
        out
    }

    /// One change of Ann's: a word put in, taken out or replaced, a paragraph broken in two or joined to the next,
    /// a paragraph moved, or two words replaced at once. Every word put in is new.
    fn edit(text: &str, dice: &mut Dice, fresh: &mut impl FnMut() -> String) -> String {
        let words = words_of(text);
        if words.is_empty() { return format!("{text}{}", fresh()) }
        let word = words[dice.below(words.len())].clone();
        match dice.below(7) {
            0 => format!("{}{} {}", &text[..word.start], fresh(), &text[word.start..]),
            1 if words.len() > 3 => {
                let end = if text[word.end..].starts_with(' ') { word.end + 1 } else { word.end };
                format!("{}{}", &text[..word.start], &text[end..])
            }
            2 | 1 => format!("{}{}{}", &text[..word.start], fresh(), &text[word.end..]),
            3 if text[..word.start].ends_with(' ') => format!("{}\n\n{}", &text[..word.start - 1], &text[word.start..]),
            4 => {
                let breaks: Vec<usize> = text.match_indices("\n\n").map(|(at, _)| at).collect();
                if breaks.is_empty() { return text.to_string() }
                let at = breaks[dice.below(breaks.len())];
                format!("{} {}", &text[..at], &text[at + 2..])
            }
            5 => {
                let mut paragraphs: Vec<&str> = text.split("\n\n").collect();
                if paragraphs.len() < 3 { return text.to_string() }
                let moved = paragraphs.remove(dice.below(paragraphs.len()));
                paragraphs.insert(dice.below(paragraphs.len() + 1), moved);
                paragraphs.join("\n\n")
            }
            6 => {
                let once = format!("{}{}{}", &text[..word.start], fresh(), &text[word.end..]);
                let again = words_of(&once);
                let other = again[dice.below(again.len())].clone();
                format!("{}{}{}", &once[..other.start], fresh(), &once[other.end..])
            }
            _ => text.to_string(),
        }
    }

    #[test]
    fn going_back_after_a_change_came_in_never_takes_the_others_words_out_or_doubles_any() {
        let (mut runs, mut met) = (0, 0);
        for seed in 0..3000u64 {
            let mut dice = Dice(seed * 7919 + 1);
            let start = (0..6).map(|p| (0..5).map(|w| format!("w{}", p * 5 + w)).collect::<Vec<_>>().join(" ") + ".").collect::<Vec<_>>().join("\n\n");
            let (mut made, mut bens) = (0, 0);
            let mut steps = vec![start];
            for _ in 0..1 + dice.below(20) {
                let next = edit(steps.last().unwrap(), &mut dice, &mut || { made += 1; format!("a{made}") });
                if next != *steps.last().unwrap() { steps.push(next) }
            }
            if steps.len() < 2 { continue }
            // Ben's change to what Ann last saved: two words of his in place of hers, and a paragraph of his.
            let last = steps.last().unwrap().clone();
            let mut theirs = last.clone();
            for _ in 0..2 {
                let words: Vec<_> = words_of(&theirs).into_iter().filter(|w| !theirs[w.clone()].starts_with('b')).collect();
                let word = words[dice.below(words.len())].clone();
                bens += 1;
                theirs = format!("{}b{bens}{}", &theirs[..word.start], &theirs[word.end..]);
            }
            let breaks: Vec<usize> = std::iter::once(theirs.len()).chain(theirs.match_indices("\n\n").map(|(at, _)| at)).collect();
            let at = breaks[dice.below(breaks.len())];
            bens += 1;
            theirs = format!("{}\n\nb{bens} b{}.{}", &theirs[..at], bens + 1, &theirs[at..]);
            bens += 1;
            let his: Vec<String> = words_of(&theirs).into_iter().map(|w| theirs[w].to_string()).filter(|w| w.starts_with('b')).collect();
            assert_eq!(his.len(), bens);
            let mut history = history_of(&steps);
            let mut now = theirs.clone();
            for k in (0..steps.len() - 1).rev() {
                let (back, _) = history.back(now.clone(), 0..0).unwrap();
                let said: Vec<&str> = words_of(&back).into_iter().map(|w| &back[w]).collect();
                let why = format!("seed {seed}, step {k}: {back:?} (hers then {:?}, last {last:?}, his {theirs:?})", steps[k]);
                // His words, each once; no word twice.
                for word in &his { assert_eq!(said.iter().filter(|w| *w == word).count(), 1, "{word}: {why}") }
                let mut seen = std::collections::HashSet::new();
                for word in &said { assert!(seen.insert(*word), "{word} twice: {why}") }
                now = back;
            }
            // All her steps taken back, none of her words is left, but where his change met hers on the same words.
            runs += 1;
            if words_of(&now).into_iter().any(|w| now[w].starts_with('a')) { met += 1 }
            while let Some((forward, _)) = history.forward(now.clone(), 0..0) { now = forward }
            assert_eq!(now, theirs, "seed {seed}");
        }
        assert!(met * 100 <= runs, "{met} of {runs} went back to texts with words of hers left");
    }

    /// `a **b**` drawn as `a b`, then a line break and `- c` drawn as `• c`.
    fn map() -> DisplayMap {
        let seg = |src: std::ops::Range<usize>, shown: std::ops::Range<usize>, same: bool| Seg { src, shown, same };
        DisplayMap { segs: vec![seg(0..2, 0..2, true), seg(2..4, 2..2, false), seg(4..5, 2..3, true), seg(5..7, 3..3, false), seg(7..8, 3..4, true), seg(8..9, 4..7, false), seg(9..11, 7..9, true)], invites: vec![], folds: vec![], ghosts: vec![] }
    }

    #[test]
    fn drawn_and_written_places_meet() {
        let map = map();
        // Inside the hidden `**` the caret is drawn where the stars would be.
        assert_eq!([0, 2, 3, 4, 5, 6, 7, 8, 9, 11].map(|o| map.to_shown(o)), [0, 2, 2, 2, 3, 3, 3, 4, 7, 9]);
        // A click beside the bold word lands outside its stars; one after the bullet, after the marker.
        assert_eq!([0, 2, 3, 4, 7, 9].map(|d| map.to_source(d)), [0, 2, 5, 8, 9, 11]);
        assert_eq!(DisplayMap::default().to_source(5), 5);
    }

    /// `The cat sat.\nEnd.` drawn with `big ` struck before `cat`, and a paragraph that went (`Gone.`) on a line of
    /// its own before `End.`: `The big cat sat.` / `Gone.` / `End.`.
    fn ghosted() -> DisplayMap {
        let seg = |src: std::ops::Range<usize>, shown: std::ops::Range<usize>, same: bool| Seg { src, shown, same };
        DisplayMap {
            // `The ` 0..4, the struck `big ` 4..8 at byte 4, `cat sat.` 8..16, its line break, `Gone.` 17..22 and its own line break at byte 13, `End.` 23..27.
            segs: vec![seg(0..4, 0..4, true), seg(4..4, 4..8, false), seg(4..12, 8..16, true), seg(12..13, 16..17, true), seg(13..13, 17..23, false), seg(13..17, 23..27, true)],
            invites: vec![],
            folds: vec![],
            ghosts: vec![(4..8, 4, 0), (17..23, 17, 1)],
        }
    }

    #[test]
    fn words_not_written_are_drawn_where_they_stood_and_never_entered() {
        let map = ghosted();
        // The caret at the byte they stand at is drawn after them: what is typed there follows what went.
        assert_eq!([0, 4, 5, 12, 13, 15, 17].map(|o| map.to_shown(o)), [0, 8, 9, 16, 23, 25, 27]);
        // A click anywhere on them is that byte; beside them, the words beside them.
        assert_eq!([4, 6, 8, 9].map(|d| map.to_source(d)), [4, 4, 4, 5]);
        // On the line of a paragraph that went, the start of the one after it.
        assert_eq!([17, 20, 23, 24].map(|d| map.to_source(d)), [13, 13, 13, 14]);
        // At the end of the line before it, that line's end.
        assert_eq!(map.to_source(16), 12);
    }

    /// `ab [@Key p.2] cd`: the citation is bytes 3..13.
    const CITE: std::ops::Range<usize> = 3..13;

    #[test]
    fn a_selection_leaves_a_citation_as_it_is_drawn() {
        // The caret inside it writes it out; at its edges it does not.
        assert!(opens(&CITE, &(5..5)));
        assert!(!opens(&CITE, &(3..3)) && !opens(&CITE, &(13..13)));
        // A part of it selected, short of its brackets, is someone changing it.
        assert!(opens(&CITE, &(9..12)));
        // A selection that goes through it, takes it whole or reaches one of its edges is not.
        assert!(!opens(&CITE, &(0..16)) && !opens(&CITE, &CITE) && !opens(&CITE, &(0..8)) && !opens(&CITE, &(3..8)) && !opens(&CITE, &(8..13)));
    }

    #[test]
    fn a_selection_takes_a_citation_whole() {
        let cites = || std::iter::once(CITE);
        // Shift and an arrow from outside: one press goes over the whole of it, either way.
        assert_eq!(stepped(cites(), 3, 0, 4), (0, 13));
        assert_eq!(stepped(cites(), 13, 16, 12), (16, 3));
        // From its own edge too, and the next press the other way lets go of it again.
        assert_eq!(stepped(cites(), 13, 13, 12), (13, 3));
        assert_eq!(stepped(cites(), 3, 13, 4), (13, 13));
        // Inside it, written out, the selection moves by letters.
        assert_eq!(stepped(cites(), 9, 8, 10), (8, 10));
        // Leaving it with a selection begun inside takes all of it.
        assert_eq!(stepped(cites(), 12, 8, 13), (3, 13));
        assert_eq!(stepped(cites(), 4, 8, 1), (13, 1));
        // A word or a sentence taken by clicks that ends in it reaches its edge; one inside it stays.
        assert_eq!(widened(cites(), 0..8), 0..13);
        assert_eq!(widened(cites(), 8..16), 3..16);
        assert_eq!(widened(cites(), 3..8), 3..13);
        assert_eq!(widened(cites(), 5..9), 5..9);
        assert_eq!(widened(cites(), 8..8), 8..8);
    }
}
