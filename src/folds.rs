//! The long sections of a paper's 信息 folded to their first lines (#413): its abstract (or the translation shown in
//! its place) and the person's notes, so that opening a paper does not mean a long scroll before 正文 PDF and 附件.
//! A text that takes no more than one line more than the fold is never folded: there is nothing to save. The habit
//! is `Settings::fold_long` (设置 › 外观, on by default); opening or folding a section of one paper is for that paper
//! only, kept while the library is open, as a zoom is for the file it was made on (design rule 7).

use crate::app::{Library, Workspace};
use crate::theme::{self, Theme};
use gpui::{Context, Focusable, Pixels, SharedString, TextRun, Window};

/// A section of 信息 that folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
    Abstract,
    Notes,
}

/// The lines a folded section shows.
pub const FOLDED_LINES: usize = 3;

/// `text` wrapped at `width` in the interface font at `size`, cut after its first `lines` rows and ending in an
/// ellipsis on a whole character (design rule 9): the rows it keeps are the text's own, laid out as the whole is,
/// so they stand where they stood once it opens. None when the text takes no more than one row more than that.
pub fn folded_text(text: &str, width: Pixels, size: Pixels, lines: usize, window: &Window) -> Option<String> {
    let font = theme::ui_font();
    // The byte each row starts at, through the hard lines and the places they wrap.
    let rows = |text: &str| -> Option<Vec<usize>> {
        let run = TextRun { len: text.len(), font: font.clone(), color: Theme::text(), background_color: None, underline: None, strikethrough: None };
        let shaped = window.text_system().shape_text(SharedString::from(text.to_string()), size, &[run], Some(width), None).ok()?;
        let (mut starts, mut at) = (vec![], 0);
        for line in &shaped {
            starts.push(at);
            starts.extend(line.wrap_boundaries().iter().filter_map(|boundary| line.runs().get(boundary.run_ix)?.glyphs.get(boundary.glyph_ix)).map(|glyph| at + glyph.index));
            at += line.len() + 1;
        }
        Some(starts)
    };
    let starts = rows(text)?;
    if starts.len() <= lines + 1 { return None }
    // The rows kept, the last of them shortened until the ellipsis fits on it.
    let mut kept = text.get(..starts[lines]).unwrap_or(text).trim_end();
    for _ in 0..48 {
        let folded = format!("{kept}…");
        if kept.is_empty() || rows(&folded)?.len() <= lines { return Some(folded) }
        kept = kept[..kept.char_indices().last().map_or(0, |(at, _)| at)].trim_end();
    }
    Some(format!("{kept}…"))
}

impl Library {
    /// Whether `fold` of the paper `id` is open: as the person left it for that paper, else as the habit has it.
    pub fn fold_open(&self, id: &str, fold: Fold, fold_long: bool) -> bool {
        self.info_folds.get(&(id.to_string(), fold)).copied().unwrap_or(!fold_long)
    }

    /// `fold` of the paper `id` open from now on: what was just written there (an edit, an answer kept as a note),
    /// or words found there and shown, is not folded away.
    pub fn keep_open(&mut self, id: &str, fold: Fold) {
        self.info_folds.insert((id.to_string(), fold), true);
    }
}

impl Workspace {
    /// A click on a folding section's caption, or its mark in the margin: open, or folded, for the paper on show.
    /// Notes folded while they are written in give the keyboard back: notes that have it are never folded.
    pub(crate) fn toggle_fold(&mut self, fold: Fold, window: &mut Window, cx: &mut Context<Self>) {
        let fold_long = self.settings.fold_long;
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(id) = lib.selected.clone() else { return };
        let open = lib.fold_open(&id, fold, fold_long);
        lib.info_folds.insert((id, fold), !open);
        if fold == Fold::Notes && open && lib.notes.focus_handle(cx).is_focused(window) { window.focus(&self.focus) }
        cx.notify();
    }

    /// A click on folded notes, which are drawn as the field showing its first lines: they open with the keyboard
    /// in them, the caret where the click was (`at`, a byte of the notes: those rows are laid out as in the field).
    pub(crate) fn write_notes(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(id) = lib.selected.clone() else { return };
        lib.keep_open(&id, Fold::Notes);
        lib.notes.update(cx, |input, cx| input.select_range(at..at, cx));
        lib.notes.read(cx).focus(window);
        cx.notify();
    }

    /// The habit changed in 设置: every section follows it again, none kept the other way from before.
    pub(crate) fn toggle_fold_long(&mut self, cx: &mut Context<Self>) {
        self.settings.fold_long = !self.settings.fold_long;
        if let Some(lib) = self.lib.as_mut() { lib.info_folds.clear() }
        self.save_settings(cx);
        cx.notify();
    }
}
