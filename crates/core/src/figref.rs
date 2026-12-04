//! Figures as a paper's own text points at them (#229): where a page
//! speaks of "Fig. 3B" (`mentions`), where the file shows the figure of
//! that number (`shown`: its caption, and the piece of the page the figure
//! takes, found from what the page draws by the caption), and which of
//! several places a number means (`Index::find`). The reader makes a
//! number in the text a thing to click, and shows that piece beside it.
//!
//! A PDF does not say what a figure is. Where the pieces of a page are that
//! look like figures is `figfind`'s to say, from what the page draws once
//! its running text is told apart; here each caption is given the piece by
//! it, and a caption with no piece on its own page the piece of the page
//! before or after (`Index::settle`). Where nothing is drawn, the caption
//! alone is what is shown.

use crate::figfind::{self, Frame, Legend, union};
use crate::figure;
use crate::pdftext::{self, Drawing, Line, Mark};

/// What a number counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Figure,
    Table,
    Scheme,
}

/// Which run of numbers it belongs to: the paper's own, its supplement's
/// ("Fig. S2", "Supplementary Table 1"), or Extended Data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Series {
    Main,
    Supplementary,
    Extended,
}

/// A figure or table as its number names it, however the number is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: Kind,
    pub series: Series,
    pub number: u16,
}

/// The words a number comes after, the longer first: the kind, and whether it speaks of several.
const WORDS: [(&str, Kind, bool); 8] = [
    ("figures", Kind::Figure, true),
    ("figure", Kind::Figure, false),
    ("figs", Kind::Figure, true),
    ("fig", Kind::Figure, false),
    ("tables", Kind::Table, true),
    ("table", Kind::Table, false),
    ("schemes", Kind::Scheme, true),
    ("scheme", Kind::Scheme, false),
];

/// The words that put a number in the supplement's run, the longer first.
const SUPPLEMENT: [&str; 5] = ["supplementary", "supplemental", "supporting", "suppl", "supp"];

fn starts(text: &str, word: &str) -> bool {
    text.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
}

/// The bytes of white space a text opens with.
fn blank(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

/// The words before a number at the start of `rest` ("Fig.", "Supplementary Table", "图"): what they count,
/// in which run, whether they speak of several, and the bytes they take.
fn opener(rest: &str) -> Option<(Kind, Series, bool, usize)> {
    // In Chinese a list needs no plural: 图2、3.
    for (word, kind, series) in [("附图", Kind::Figure, Series::Supplementary), ("附表", Kind::Table, Series::Supplementary), ("图", Kind::Figure, Series::Main), ("表", Kind::Table, Series::Main)] {
        if rest.starts_with(word) { return Some((kind, series, true, word.len())) }
    }
    let (mut at, mut series) = (0, Series::Main);
    if starts(rest, "extended data") {
        (at, series) = ("extended data".len(), Series::Extended);
    } else if let Some(word) = SUPPLEMENT.iter().find(|word| starts(rest, word)) {
        (at, series) = (word.len(), Series::Supplementary);
        if rest[at..].starts_with('.') { at += 1 }
    }
    if at > 0 {
        let apart = blank(&rest[at..]);
        if apart == 0 && !rest[..at].ends_with('.') { return None }
        at += apart;
    }
    let (word, kind, plural) = WORDS.iter().find(|(word, ..)| starts(&rest[at..], word))?;
    at += word.len();
    // "Figured", "Tablet".
    if rest[at..].starts_with(char::is_alphabetic) { return None }
    if rest[at..].starts_with('.') { at += 1 }
    Some((*kind, series, *plural, at))
}

/// A number at the start of `rest`, with the letters of its panels: "3", "S12", "3B", "2a–c", "4A,B". Its
/// value, whether the S puts it in the supplement, and the bytes it takes.
fn number(rest: &str) -> Option<(u16, bool, usize)> {
    let supplement = rest.starts_with(['S', 's']) && rest[1..].starts_with(|c: char| c.is_ascii_digit());
    let mut at = supplement as usize;
    let digits = rest[at..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 { return None }
    let value = rest[at..at + digits].parse().ok()?;
    at += digits;
    // "Figure 3.5" is a book's numbering by chapter, not figure 3.
    if rest[at..].starts_with('.') && rest[at + 1..].starts_with(|c: char| c.is_ascii_digit()) { return None }
    // A panel is one letter that no word goes on from.
    let panel = |at: usize| rest[at..].starts_with(|c: char| c.is_ascii_alphabetic()) && !rest[at + 1..].starts_with(char::is_alphanumeric);
    if panel(at) {
        at += 1;
        while let Some(between) = rest[at..].chars().next().filter(|c| matches!(c, '–' | '—' | '-' | ',')) {
            if !panel(at + between.len_utf8()) { break }
            at += between.len_utf8() + 1;
        }
    }
    Some((value, supplement, at))
}

/// What stands between two numbers of one list, at the start of `rest`: the bytes up to the next number,
/// and whether it says "through" ("2–4", "2 to 4") rather than "and". A comma lists only after a plural
/// ("Figs. 2, 3"): "in Fig. 2, 30 cells" is one figure.
fn listed(rest: &str, plural: bool) -> Option<(usize, bool)> {
    let before = blank(rest);
    let tail = &rest[before..];
    let (word, always) = [("and", true), ("&", true), ("to", true), ("–", true), ("—", true), ("-", true), ("~", true), ("～", true), ("至", true), ("和", true), ("及", true), ("与", true), (",", false), (";", false), ("，", false), ("、", false)].into_iter().find(|(word, _)| starts(tail, word))?;
    let through = matches!(word, "to" | "–" | "—" | "-" | "~" | "～" | "至");
    if !always && !plural { return None }
    let mut at = before + word.len();
    // "and" and "to" are words: "2 and 3", not "2 android".
    if word.is_ascii() && word.chars().all(char::is_alphabetic) && blank(&rest[at..]) == 0 { return None }
    at += blank(&rest[at..]);
    number(&rest[at..]).map(|_| (at, through))
}

/// The figure a caption's number names: "Fig. 3", "Supplementary Figure S12", "图 3".
pub fn key_of(label: &str) -> Option<Key> {
    let label = label.trim_start();
    let (kind, series, _, taken) = opener(label)?;
    let rest = &label[taken..];
    let (number, supplement, _) = number(&rest[blank(rest)..])?;
    Some(Key { kind, series: if supplement && series == Series::Main { Series::Supplementary } else { series }, number })
}

/// A place where a page's text speaks of a figure: the marks that say so (the first and the last, as the
/// page's glyphs are numbered) and the figure meant. "Figs. 2 and 3" is two: `Figs. 2`, and `3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mention {
    pub from: usize,
    pub to: usize,
    pub key: Key,
    /// The first number the words stand for: the number itself, but at the end of a run ("Figs. 2–5": the
    /// `5`) the one after the run's first, since the figures between are written nowhere else.
    pub since: u16,
}

/// The most figures a run ("Figs. 2–5") is taken to name: past that the two numbers are something else.
const RUN: u16 = 12;

impl Mention {
    /// The figures the words stand for, in order: one, or those a run ends with.
    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        (self.since.min(self.key.number)..=self.key.number).map(|number| Key { number, ..self.key })
    }
}

/// Every place a page's glyphs speak of a figure, a table or a scheme by its number, in reading order. A
/// caption's own number is among them: whoever resolves a mention leaves out the one that is its target.
pub fn mentions(marks: &[Mark]) -> Vec<Mention> {
    // The page as one text, a space wherever a line ends or the page sets two glyphs apart.
    let mut text = String::new();
    let mut starts = Vec::with_capacity(marks.len());
    for (at, mark) in marks.iter().enumerate() {
        if at > 0 && (pdftext::starts_line(&marks[at - 1], mark) || pdftext::spaced(&marks[at - 1], mark)) && !text.ends_with(' ') { text.push(' ') }
        starts.push(text.len());
        text.push_str(&mark.text);
    }
    let mark_of = |byte: usize| starts.partition_point(|start| *start <= byte).saturating_sub(1);
    let mut out = vec![];
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let first = rest.chars().next().unwrap_or(' ');
        // A word of Latin letters starts where no letter comes before it: "config. 3" names no figure.
        let begins = !first.is_ascii() || !text[..at].chars().next_back().is_some_and(char::is_alphanumeric);
        if begins && let Some((kind, series, plural, taken)) = opener(rest) {
            let mut from = at;
            let mut end = at + taken + blank(&text[at + taken..]);
            let mut any = false;
            // The number a run began at, when the words before this number said "through".
            let mut run: Option<(u16, Series)> = None;
            while let Some((number, supplement, taken)) = number(&text[end..]) {
                let series = if supplement && series == Series::Main { Series::Supplementary } else { series };
                let since = run.filter(|(first, of)| *of == series && number > first + 1 && number - first < RUN).map_or(number, |(first, _)| first + 1);
                out.push(Mention { from: mark_of(from), to: mark_of(end + taken - 1), key: Key { kind, series, number }, since });
                any = true;
                end += taken;
                let Some((between, through)) = listed(&text[end..], plural) else { break };
                run = through.then_some((number, series));
                from = end + between;
                end = from;
            }
            if any {
                at = end;
                continue;
            }
        }
        at += first.len_utf8();
    }
    out
}

/// A figure or a table where a page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub key: Key,
    /// The number as the page writes it ("Fig. 3"), and the legend after it.
    pub label: String,
    pub legend: String,
    /// The caption's lines, in the page's points from the top left.
    pub caption: [f32; 4],
    /// The piece of the page the figure itself takes, when what the page draws by the caption tells.
    pub figure: Option<[f32; 4]>,
    /// How surely this is the figure's caption, and not a line of running text that begins with its number.
    pub weight: u8,
}

/// The room left around a piece that is shown.
const PAD: f32 = 6.;

impl Shown {
    /// The piece of the page to look at: the figure with its caption, or the caption alone.
    pub fn piece(&self, page: (f32, f32)) -> [f32; 4] {
        let [x0, y0, x1, y1] = self.figure.map_or(self.caption, |figure| union(figure, self.caption));
        [(x0 - PAD).max(0.), (y0 - PAD).max(0.), (x1 + PAD).min(page.0), (y1 + PAD).min(page.1)]
    }
}

fn line_box(line: &Line) -> [f32; 4] {
    [line.x0, line.y - line.size * 0.8, line.x1, line.y + line.size * 0.25]
}

/// The figures and tables a page shows, in the order it draws their captions, and the large pieces it
/// draws that none of its captions takes (the figure of a caption on another page: a legend carried over
/// to the next page, or the legends listed apart from the figures, as a manuscript has them; a graphical
/// abstract). `marks` are its glyphs, `drawings` what else it draws (`pdftext::page_drawn`), `page` its
/// size in points. Where the pieces are is `figfind`'s to say.
pub fn seen(marks: &[Mark], drawings: &[Drawing], page: (f32, f32), frame: Option<&Frame>) -> (Vec<Shown>, Vec<[f32; 4]>) {
    let (shown, layers) = taken_apart(marks, drawings, page, frame);
    (shown, layers.found.alone)
}

/// `seen`, with the page as `figfind` took it apart: for looking at a page that comes out wrong.
pub fn taken_apart(marks: &[Mark], drawings: &[Drawing], page: (f32, f32), frame: Option<&Frame>) -> (Vec<Shown>, figfind::Layers) {
    let lines = pdftext::lines(marks);
    let spans = figure::caption_spans(&lines);
    let rects: Vec<[f32; 4]> = spans.iter().map(|(start, end, _)| lines[*start..*end].iter().map(line_box).reduce(union).unwrap_or_default()).collect();
    let keys: Vec<Option<Key>> = spans.iter().map(|(.., caption)| key_of(&caption.label)).collect();
    let legends: Vec<Legend> = rects.iter().zip(&keys).map(|(rect, key)| Legend { rect: *rect, table: key.is_some_and(|key| key.kind == Kind::Table) }).collect();
    let layers = figfind::layers(marks, drawings, page, &legends, frame);
    let found = &layers.found;
    let mut out = vec![];
    for (at, (start, _, caption)) in spans.iter().enumerate() {
        let Some(key) = keys[at] else { continue };
        let line = &lines[*start];
        let figure = found.captioned[at];
        // Running text that happens to begin a line with "Fig. 3. The…" looks like a caption too. A real one
        // is set apart from the line before it, opens in bold, says something, and has its figure by it.
        let apart = start.checked_sub(1).map(|before| &lines[before]).is_none_or(|before| {
            let leading = line.y - before.y;
            leading < 0. || leading > line.size.max(before.size) * 1.6 || before.x1 <= line.x0 || before.x0 >= line.x1 || (before.size - line.size).abs() > line.size * 0.06
        });
        let weight = 2 * (line.bold || line.bold_opening > 0) as u8 + apart as u8 + !caption.legend.is_empty() as u8 + 2 * figure.is_some() as u8;
        out.push(Shown { key, label: caption.label.clone(), legend: caption.legend.clone(), caption: rects[at], figure, weight });
    }
    (out, layers)
}

/// The figures and tables a page shows (`seen`), without what no caption takes.
pub fn shown(marks: &[Mark], drawings: &[Drawing], page: (f32, f32)) -> Vec<Shown> {
    seen(marks, drawings, page, None).0
}

/// How surely a line must be a caption (`Shown::weight`) to be given a figure from another page.
const CAPTION: u8 = 2;

/// Lone legends and lone figures paired, each by its page and both in the file's order: a legend goes with
/// a figure on the page before or after its own, no two pairs cross, and as many are paired as can be. Of
/// two ways to pair as many, the one with more legends after their figures, the commoner order. Each pair
/// is a legend and a figure as they are numbered in what was handed in.
fn paired(legends: &[usize], figures: &[usize]) -> Vec<(usize, usize)> {
    // best[l][f]: of the legends from `l` on and the figures from `f` on, how many pair, and how many of those after their figure.
    let (n, m) = (legends.len(), figures.len());
    let mut best = vec![vec![(0u32, 0u32); m + 1]; n + 1];
    let fits = |l: usize, f: usize| legends[l] == figures[f] + 1 || legends[l] + 1 == figures[f];
    for l in (0..n).rev() {
        for f in (0..m).rev() {
            let mut most = best[l + 1][f].max(best[l][f + 1]);
            if fits(l, f) {
                let both = best[l + 1][f + 1];
                most = most.max((both.0 + 1, both.1 + (legends[l] > figures[f]) as u32));
            }
            best[l][f] = most;
        }
    }
    let (mut l, mut f, mut out) = (0, 0, vec![]);
    while l < n && f < m {
        let both = best[l + 1][f + 1];
        if fits(l, f) && best[l][f] == (both.0 + 1, both.1 + (legends[l] > figures[f]) as u32) {
            out.push((l, f));
            (l, f) = (l + 1, f + 1);
        } else if best[l][f] == best[l + 1][f] {
            l += 1;
        } else {
            f += 1;
        }
    }
    out
}

/// Where a file shows its figures: every page's `shown`, by 0-based page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    places: Vec<Place>,
    /// What each page draws that none of its captions claims (`unclaimed`), with the page's height.
    loose: Vec<(usize, [f32; 4])>,
    heights: Vec<(usize, f32)>,
}

/// A figure where the file shows it: the page of its caption (0-based) and, when the figure itself is
/// drawn on another page, that page and the piece of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub page: usize,
    pub shown: Shown,
    pub apart: Option<(usize, [f32; 4])>,
}

impl Place {
    /// What to look at, in reading order: the figure with its caption as one piece of a page, or, when
    /// they are on two pages, the figure and then the caption. `size` is a page's size in points.
    pub fn pieces(&self, size: impl Fn(usize) -> (f32, f32)) -> Vec<(usize, [f32; 4])> {
        let padded = |[x0, y0, x1, y1]: [f32; 4], page: (f32, f32)| [(x0 - PAD).max(0.), (y0 - PAD).max(0.), (x1 + PAD).min(page.0), (y1 + PAD).min(page.1)];
        match self.apart {
            Some((page, figure)) => vec![(page, padded(figure, size(page))), (self.page, padded(self.shown.caption, size(self.page)))],
            None => vec![(self.page, self.shown.piece(size(self.page)))],
        }
    }

    /// Whether the figure itself was found, not its caption alone.
    pub fn pictured(&self) -> bool {
        self.shown.figure.is_some() || self.apart.is_some()
    }
}

/// A figure of a file as 图片库 keeps it (一键提取, `to_keep`).
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    /// The 1-based page the figure itself stands on (not its legend's, when that is another), and its box
    /// there in points from the top left, with `PAD` around it: never its caption.
    pub page: usize,
    pub bbox: [f32; 4],
    /// Its number as the page writes it ("Fig. 3") and its legend; both empty for a piece no caption takes.
    pub label: String,
    pub legend: String,
    /// The library holds this piece already (`figure::holding`).
    pub held: bool,
}

/// Every figure a file shows, as 图片库 would keep it, in reading order: each caption's figure, on the
/// caption's page or, its legend standing apart, on the page next to it; and the large pieces no caption
/// takes (a graphical abstract), without a number. Tables are left out: their boxes were never measured
/// against a person's. A piece two captions take is kept once, with the surer (`Shown::weight`), and one a
/// table's caption takes is no figure. `size` is a 0-based page's size in points, `kept` the library's
/// figures, to say which of this file's (`resource_id`) it holds already.
pub fn to_keep(index: &Index, size: impl Fn(usize) -> (f32, f32), resource_id: &str, kept: &[figure::Figure]) -> Vec<Keep> {
    // Each piece with how surely it is its caption's (a piece no caption takes: 0), whether that is a table's, its
    // 0-based page and its box, its number and its legend.
    let mut found: Vec<(u8, bool, usize, [f32; 4], &str, &str)> = vec![];
    for place in &index.places {
        let Some((page, piece)) = place.apart.or(place.shown.figure.map(|figure| (place.page, figure))) else { continue };
        found.push((place.shown.weight, place.shown.key.kind == Kind::Table, page, piece, &place.shown.label, &place.shown.legend));
    }
    let taken: Vec<(usize, [f32; 4])> = index.places.iter().filter_map(|place| place.apart).collect();
    for &(page, piece) in &index.loose {
        if !taken.contains(&(page, piece)) { found.push((0, false, page, piece, "", "")) }
    }
    found.sort_by_key(|one| std::cmp::Reverse(one.0));
    let mut chosen: Vec<(u8, bool, usize, [f32; 4], &str, &str)> = vec![];
    for one in found {
        if !chosen.iter().any(|other| other.2 == one.2 && figure::same_piece(other.3, one.3)) { chosen.push(one) }
    }
    chosen.retain(|(_, table, ..)| !table);
    chosen.sort_by(|a, b| a.2.cmp(&b.2).then(a.3[1].total_cmp(&b.3[1])).then(a.3[0].total_cmp(&b.3[0])));
    chosen.into_iter().map(|(_, _, page, [x0, y0, x1, y1], label, legend)| {
        let (width, height) = size(page);
        let bbox = [(x0 - PAD).max(0.), (y0 - PAD).max(0.), (x1 + PAD).min(width), (y1 + PAD).min(height)];
        Keep { page: page + 1, bbox, label: label.to_string(), legend: legend.to_string(), held: figure::holding(kept, resource_id, page + 1, bbox).is_some() }
    }).collect()
}

/// A PDF of a paper, for finding a figure named in another: where it shows its figures, and whether it
/// is the paper's main text (else an attachment: a supplement).
#[derive(Clone, Copy)]
pub struct File<'a> {
    pub index: &'a Index,
    pub main: bool,
}

/// Where a number written in one of a paper's files (`files[here]`) may lead, among all of them: the file
/// and the place in it, this file's first and then the others in their order. More than one is a choice
/// for the reader. The supplement's and Extended Data's numbers are looked for in every file. A plain
/// number ("Fig. 3") is this file's, or the main text's when it is written in a supplement: the main text
/// never means an attachment's Figure 3 by it. And when no file has a "Fig. S2" by that name, a supplement
/// that numbers its own figures plainly ("Figure 2") is what the main text's "Supplementary Fig. 2" means.
pub fn places<'a>(key: Key, files: &[File<'a>], here: usize) -> Vec<(usize, &'a Place)> {
    let order = || std::iter::once(here).chain((0..files.len()).filter(move |at| *at != here)).filter(|at| *at < files.len());
    let named: Vec<(usize, &Place)> = order().filter(|at| *at == here || key.series != Series::Main || files[*at].main).filter_map(|at| Some((at, files[at].index.find(key)?))).collect();
    if !named.is_empty() || key.series != Series::Supplementary { return named }
    let plain = Key { series: Series::Main, ..key };
    order().filter(|at| *at != here && !files[*at].main).filter_map(|at| Some((at, files[at].index.find(plain)?))).collect()
}

/// A place where a file's text speaks of a figure, with the paragraph it stands in: what is listed when
/// one asks, at a figure, where the text discusses it (#229, step 3).
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    /// 0-based.
    pub page: usize,
    pub mention: Mention,
    /// Where the mention's first glyph stands, for `own_at`, and one box per line of its words.
    pub at: (f32, f32),
    pub boxes: Vec<[f32; 4]>,
    /// The paragraph around it, from the sentence the mention is in (`SNIPPET` characters at most), and
    /// the paragraph's box on the page.
    pub text: String,
    pub rect: [f32; 4],
    /// The part of the paper it stands in: a key of `structure::SECTIONS`, empty where no heading said.
    pub section: String,
}

/// The most of a paragraph that is kept to show, in characters.
const SNIPPET: usize = 280;

/// A paragraph as it is shown: all of it when it is short, else cut from the start of the sentence `words`
/// are in (or a little before them, when the sentence is long), `SNIPPET` characters, with … where it was cut.
fn snippet(paragraph: &str, words: &str) -> String {
    let chars: Vec<char> = paragraph.chars().collect();
    if chars.len() <= SNIPPET { return paragraph.to_string() }
    let found = paragraph.find(words).map(|byte| paragraph[..byte].chars().count()).unwrap_or(0);
    // Back to where the sentence begins: after a full stop and a space, or a Chinese one.
    let lead = 120.min(found);
    let mut start = found - lead;
    // "Fig. 1 and" is no sentence's end: after the stop a sentence opens with a capital.
    if let Some(begin) = (found - lead..found).rev().find(|at| *at == 0 || matches!(chars[*at - 1], '。' | '！' | '？') || *at >= 2 && chars[*at - 1] == ' ' && matches!(chars[*at - 2], '.' | '!' | '?') && chars[*at].is_uppercase()) {
        start = begin;
    } else if start > 0 {
        // No sentence begins near: at a word.
        start = (start..found).find(|at| chars[*at - 1] == ' ').unwrap_or(start);
    }
    let end = (start + SNIPPET).min(chars.len());
    let mut out = String::new();
    if start > 0 { out.push('…') }
    out.extend(&chars[start..end]);
    if end < chars.len() { out.push('…') }
    out
}

/// The places a page's text speaks of a figure, each with its paragraph. `section` is the part of the
/// paper the page opens in and is left as the part it ends in: a heading on the way that names a part
/// (`structure::canonical`) changes it. Pages are handed in order.
pub fn spoken(page: usize, marks: &[Mark], section: &mut String) -> Vec<Spoken> {
    let found = mentions(marks);
    let paragraphs = pdftext::page_paragraphs(marks);
    // The part each paragraph stands in, as the page is read down.
    let mut parts = Vec::with_capacity(paragraphs.len());
    for paragraph in &paragraphs {
        if paragraph.lines == 1 && paragraph.text.chars().count() <= 60 && let Some(part) = crate::structure::canonical(&paragraph.text) {
            *section = if part == crate::structure::SKIP { String::new() } else { part.to_string() };
        }
        parts.push(section.clone());
    }
    found.into_iter().filter_map(|mention| {
        let glyphs = marks.get(mention.from..=mention.to)?;
        let first = glyphs.first()?;
        let at = ((first.x0 + first.x1) / 2., first.y - first.size * 0.3);
        // The paragraph the words stand in; in the margin of none, the nearest.
        let away = |[x0, y0, x1, y1]: [f32; 4]| (x0 - at.0).max(at.0 - x1).max(0.) + (y0 - at.1).max(at.1 - y1).max(0.);
        let (n, paragraph) = paragraphs.iter().enumerate().min_by(|a, b| away(a.1.rect).total_cmp(&away(b.1.rect)))?;
        Some(Spoken { page, mention, at, boxes: pdftext::mark_boxes(glyphs), text: snippet(&paragraph.text, &pdftext::marks_text(glyphs)), rect: paragraph.rect, section: parts[n].clone() })
    }).collect()
}

/// A file read for its figures: where it shows them (settled), where its text speaks of them, and the
/// sizes of its pages in points. Read off the same glyphs, what it cites (`citeref`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub index: Index,
    pub spoken: Vec<Spoken>,
    pub sizes: Vec<(f32, f32)>,
    pub cited: std::sync::Arc<crate::citeref::Cited>,
}

/// A whole file read for its figures; `None` when it cannot be parsed. Of a long file the first `most`
/// pages are read.
pub fn file_index(data: Vec<u8>, most: usize) -> Option<Read> {
    let (mut boxes, mut cites) = (vec![], crate::citeref::Reader::default());
    pdftext::pages_marks(data.clone(), most, &mut |marks, size| {
        boxes.push((size, figfind::text_box(marks)));
        cites.page(marks);
    })?;
    let frame = Frame::of(&boxes);
    let mut read = Read { cited: std::sync::Arc::new(cites.cited()), ..Read::default() };
    let mut section = String::new();
    read.sizes = pdftext::pages_drawn(data, most, &mut |page, marks, drawings, size| {
        let (shown, loose) = seen(marks, drawings, size, frame.as_ref());
        read.index.add(page, shown, loose, size.1);
        read.spoken.extend(spoken(page, marks, &mut section));
    })?;
    read.index.settle();
    Some(read)
}

/// What a file sets its text in (`figfind::Frame`), from its first `most` pages: read before its figures
/// are looked for, since a page does not say by itself what on it is the running head.
pub fn file_frame(data: Vec<u8>, most: usize) -> Option<Frame> {
    let mut pages = vec![];
    pdftext::pages_marks(data, most, &mut |marks, size| pages.push((size, figfind::text_box(marks))))?;
    Frame::of(&pages)
}

/// The places in a paper's files whose text speaks of one figure: `place`, in `files[there]`. Each is the
/// file and the mention with its paragraph; the main text's first, then the other files in their order,
/// and a paragraph that names the figure several times once. `spoken[n]` is what `files[n]` says. A mention
/// counts when the figure is among those it may lead to (`places`), and it stands within no figure it
/// names: not this one's caption, nor the caption of another file's figure of the same number.
pub fn speaking<'a>(place: &Place, there: usize, files: &[File], spoken: &[&'a [Spoken]]) -> Vec<(usize, &'a Spoken)> {
    let same = |other: &Place| other.page == place.page && other.shown.key == place.shown.key && other.shown.caption == place.shown.caption;
    let mut order: Vec<usize> = (0..files.len().min(spoken.len())).collect();
    order.sort_by_key(|at| !files[*at].main);
    let mut out: Vec<(usize, &Spoken)> = vec![];
    for file in order {
        for said in spoken[file] {
            if file == there && own_at(said.at, said.page, place) { continue }
            // A caption's own number, in whichever file, speaks of no figure but its own.
            if said.mention.keys().any(|key| files[file].index.find(key).is_some_and(|own| own_at(said.at, said.page, own))) { continue }
            if !said.mention.keys().any(|key| places(key, files, file).iter().any(|(at, found)| *at == there && same(found))) { continue }
            if out.last().is_some_and(|(of, last)| *of == file && last.page == said.page && last.rect == said.rect) { continue }
            out.push((file, said));
        }
    }
    out
}

/// Whether a mention on a 0-based page stands within the figure it would lead to: the caption's own
/// number, words of its legend, or a label in the figure itself. It leads nowhere but to where it is.
pub fn own(marks: &[Mark], mention: &Mention, page: usize, place: &Place) -> bool {
    let Some(first) = marks.get(mention.from) else { return false };
    own_at(((first.x0 + first.x1) / 2., first.y - first.size * 0.3), page, place)
}

/// `own`, for a mention whose first glyph stands at a point of the page.
pub fn own_at((x, y): (f32, f32), page: usize, place: &Place) -> bool {
    let inside = |[x0, y0, x1, y1]: [f32; 4]| x >= x0 - 1. && x <= x1 + 1. && y >= y0 - 1. && y <= y1 + 1.;
    page == place.page && (inside(place.shown.caption) || place.shown.figure.is_some_and(inside)) || place.apart.is_some_and(|(at, figure)| at == page && inside(figure))
}

/// Whether a mention on a 0-based page is the number a figure's caption opens with: at the figure, it is
/// what leads to the text that speaks of it.
pub fn opens(marks: &[Mark], mention: &Mention, page: usize, place: &Place) -> bool {
    let Some(first) = marks.get(mention.from) else { return false };
    let [x0, y0, ..] = place.shown.caption;
    page == place.page && mention.key == place.shown.key && first.x0 - x0 < first.size * 2. && (first.y - first.size * 0.8 - y0).abs() < first.size * 0.8
}

impl Index {
    /// A page's figures, the pieces it draws that no caption of it takes (`seen`), and its height in points.
    pub fn add(&mut self, page: usize, shown: Vec<Shown>, loose: Vec<[f32; 4]>, height: f32) {
        self.places.extend(shown.into_iter().map(|shown| Place { page, shown, apart: None }));
        self.loose.extend(loose.into_iter().map(|loose| (page, loose)));
        self.heights.push((page, height));
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The pieces the pages draw that no caption of their own page takes, each with its 0-based page.
    pub fn loose(&self) -> &[(usize, [f32; 4])] {
        &self.loose
    }

    /// Once every page is in: give the captions that have no figure by them the figures that have no
    /// caption. A figure and its legend on two pages follow each other: the legend on the page after
    /// its figure, or on the page before it, and where two legends share a page the upper is of the
    /// figure before and the lower of the figure after. So the lone captions, in the order the file
    /// shows them, are paired with the lone figures of the pages next to theirs in that same order, as
    /// many as can be (`paired`). Legends still alone then are a list of them, and the figures follow on
    /// pages of their own in the same order: matched when there are at least as many figures as
    /// legends. Only a caption that reads as one is given a figure (`CAPTION`), not running text that
    /// begins a line with a number, and none whose number another caption shows already.
    pub fn settle(&mut self) {
        self.places.sort_by(|a, b| a.page.cmp(&b.page).then(a.shown.caption[1].total_cmp(&b.shown.caption[1])));
        let shown: Vec<Key> = self.places.iter().filter(|place| place.shown.figure.is_some()).map(|place| place.shown.key).collect();
        let alone = |place: &Place| place.shown.key.kind != Kind::Table && place.shown.figure.is_none() && place.apart.is_none() && place.shown.weight >= CAPTION && !shown.contains(&place.shown.key);
        // The largest lone piece of each page, in the order of the pages.
        let mut figures: Vec<(usize, [f32; 4])> = vec![];
        let mut loose = self.loose.clone();
        loose.sort_by_key(|(page, _)| *page);
        let size = |piece: [f32; 4]| (piece[2] - piece[0]) * (piece[3] - piece[1]);
        for piece in loose {
            match figures.last_mut() {
                Some(last) if last.0 == piece.0 => if size(piece.1) > size(last.1) { *last = piece },
                _ => figures.push(piece),
            }
        }
        let legends: Vec<usize> = (0..self.places.len()).filter(|at| alone(&self.places[*at])).collect();
        let pages: Vec<usize> = legends.iter().map(|at| self.places[*at].page).collect();
        let mut found: Vec<(usize, usize)> = paired(&pages, &figures.iter().map(|(page, _)| *page).collect::<Vec<_>>()).into_iter().map(|(legend, figure)| (legends[legend], figure)).collect();
        // The legends still alone, and the figures on the pages after the last of them that no caption stands on.
        let listed: Vec<usize> = legends.iter().copied().filter(|at| !found.iter().any(|(taken, _)| taken == at)).collect();
        if let Some(last) = listed.iter().map(|at| self.places[*at].page).max() {
            let captioned: Vec<usize> = self.places.iter().map(|place| place.page).collect();
            let after: Vec<usize> = (0..figures.len()).filter(|at| figures[*at].0 > last && !captioned.contains(&figures[*at].0) && !found.iter().any(|(_, taken)| taken == at)).collect();
            if after.len() >= listed.len() { found.extend(listed.into_iter().zip(after)) }
        }
        for (at, figure) in found {
            self.places[at].apart = Some(figures[figure]);
            self.places[at].shown.weight += 2;
        }
    }

    /// The place a number means: of the captions that name it, the surest; of equals, the first in the file.
    pub fn find(&self, key: Key) -> Option<&Place> {
        let mut best: Option<&Place> = None;
        for place in self.places.iter().filter(|place| place.shown.key == key) {
            if best.is_none_or(|best| place.shown.weight > best.shown.weight || place.shown.weight == best.shown.weight && place.page < best.page) { best = Some(place) }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of text as a page's glyphs: one a character, 5 points wide, a line every 12 points from `top`.
    fn glyphs(top: f32, left: f32, lines: &[&str]) -> Vec<Mark> {
        let mut marks = vec![];
        for (row, line) in lines.iter().enumerate() {
            for (column, c) in line.chars().enumerate() {
                let x0 = left + column as f32 * 5.;
                marks.push(Mark { text: c.to_string(), x0, x1: x0 + 5., y: top + row as f32 * 12., size: 10., bold: false });
            }
        }
        marks
    }

    fn figure(number: u16) -> Key {
        Key { kind: Kind::Figure, series: Series::Main, number }
    }

    /// What a page's text names, as written and as meant.
    fn named(lines: &[&str]) -> Vec<(String, Key)> {
        let marks = glyphs(100., 50., lines);
        mentions(&marks).into_iter().map(|mention| (pdftext::marks_text(&marks[mention.from..=mention.to]), mention.key)).collect()
    }

    #[test]
    fn numbers_in_running_text() {
        let supplement = Key { kind: Kind::Figure, series: Series::Supplementary, number: 2 };
        let table = Key { kind: Kind::Table, series: Series::Main, number: 1 };
        assert_eq!(
            named(&["as shown in Fig. 3B and Figs. 2 and 4a–c (Supplementary Fig. S2, Table 1)."]),
            vec![("Fig. 3B".to_string(), figure(3)), ("Figs. 2".to_string(), figure(2)), ("4a–c".to_string(), figure(4)), ("Supplementary Fig. S2".to_string(), supplement), ("Table 1".to_string(), table)]
        );
        // Written without the word, the S alone says it is the supplement's; Extended Data is a run of its own.
        assert_eq!(named(&["(Fig.S2c; Extended Data Fig. 4)"]), vec![("Fig.S2c".to_string(), supplement), ("Extended Data Fig. 4".to_string(), Key { kind: Kind::Figure, series: Series::Extended, number: 4 })]);
        // A number broken off its word at the line's end is still that figure's.
        assert_eq!(named(&["the roots bend (Fig.", "3) within hours"]), vec![("Fig. 3".to_string(), figure(3))]);
        // A run names the figures between its ends too: they are reached from its last number.
        let runs = |line: &str| mentions(&glyphs(100., 50., &[line])).iter().map(|mention| mention.keys().map(|key| key.number).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(runs("Figs. 2–5 and 7"), vec![vec![2], vec![3, 4, 5], vec![7]]);
        assert_eq!(runs("Figures 2 to 3, and Fig. 4a–c"), vec![vec![2], vec![3], vec![4]]);
        assert_eq!(runs("Fig. 3-1998"), vec![vec![3]]);
        // A list after a plural; a comma after one figure lists nothing.
        assert_eq!(named(&["Figures 2, 3 and 5"]).iter().map(|(_, key)| key.number).collect::<Vec<_>>(), vec![2, 3, 5]);
        assert_eq!(named(&["in Fig. 2, 30 cells were counted"]), vec![("Fig. 2".to_string(), figure(2))]);
    }

    #[test]
    fn words_that_name_no_figure() {
        assert_eq!(named(&["see config. 3, the Tablet 2 and what was Figured 4"]), vec![]);
        // A book's numbering by chapter is not figure 3.
        assert_eq!(named(&["Figure 3.5 shows"]), vec![]);
        assert_eq!(named(&["Fig. A1 and Table of contents"]), vec![]);
    }

    #[test]
    fn numbers_in_chinese() {
        let table = |number| Key { kind: Kind::Table, series: Series::Main, number };
        assert_eq!(
            named(&["如图3所示，结果见表 2、3 和附图 1。"]),
            vec![("图3".to_string(), figure(3)), ("表 2".to_string(), table(2)), ("3".to_string(), table(3)), ("附图 1".to_string(), Key { kind: Kind::Figure, series: Series::Supplementary, number: 1 })]
        );
        assert_eq!(named(&["结果表明 3 个样本"]), vec![]);
    }

    #[test]
    fn a_caption_names_its_figure() {
        assert_eq!(key_of("Fig. 3"), Some(figure(3)));
        assert_eq!(key_of("FIGURE 12"), Some(figure(12)));
        assert_eq!(key_of("图 3"), Some(figure(3)));
        assert_eq!(key_of("Supplementary Figure S12"), Some(Key { kind: Kind::Figure, series: Series::Supplementary, number: 12 }));
        assert_eq!(key_of("Supplemental Table 2"), Some(Key { kind: Kind::Table, series: Series::Supplementary, number: 2 }));
        assert_eq!(key_of("Table S1"), Some(Key { kind: Kind::Table, series: Series::Supplementary, number: 1 }));
        assert_eq!(key_of("Extended Data Fig. 4"), Some(Key { kind: Kind::Figure, series: Series::Extended, number: 4 }));
        assert_eq!(key_of("Scheme 1"), Some(Key { kind: Kind::Scheme, series: Series::Main, number: 1 }));
        assert_eq!(key_of("Figure"), None);
    }

    const PAGE: (f32, f32) = (595., 842.);

    /// Boxes as what a page draws: fills, and strokes where they are thin.
    fn drawn(boxes: &[[f32; 4]]) -> Vec<Drawing> {
        boxes.iter().map(|rect| Drawing { rect: *rect, ink: if (rect[2] - rect[0]).min(rect[3] - rect[1]) < 3. { pdftext::Ink::Line } else { pdftext::Ink::Fill }, pale: false, square: true }).collect()
    }

    #[test]
    fn a_figure_is_what_is_drawn_over_its_caption() {
        // Text, a figure of two panels with an axis and its numbers, the caption, text again.
        let mut marks = glyphs(80., 60., &["Roots bend down within hours of being turned on their side."]);
        marks.extend(glyphs(318., 96., &["0", "", "", "", "", "", "", "", "", "", "10"]));
        marks.extend(glyphs(460., 60., &["Fig. 1 | Bending of the root.", "a, Control. b, Treated with auxin."]));
        marks.extend(glyphs(520., 60., &["The response was the same in every line that was looked at here."]));
        let shapes = drawn(&[[110., 150., 290., 440.], [300., 150., 480., 440.], [108., 150., 108., 440.], [0., 0., 595., 842.], [60., 40., 535., 40.5]]);
        let (shown, loose) = seen(&marks, &shapes, PAGE, None);
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].key, shown[0].label.as_str()), (figure(1), "Fig. 1"));
        let [x0, y0, x1, y1] = shown[0].figure.expect("the figure is found");
        // The two panels, the rule that is the axis, and the numbers along it; not the page's ground, the rule under its header, or the text.
        assert!((90. ..=108.).contains(&x0) && (y0 - 150.).abs() < 1. && (x1 - 480.).abs() < 1. && (y1 - 440.).abs() < 12., "{:?}", shown[0].figure);
        // What is looked at is the figure with its caption under it.
        let piece = shown[0].piece(PAGE);
        assert!(piece[1] < 150. && piece[3] > 472. && piece[3] < 500., "{piece:?}");
        assert_eq!(loose, Vec::<[f32; 4]>::new());
    }

    #[test]
    fn a_figure_stops_at_the_caption_of_the_one_over_it() {
        let mut marks = glyphs(300., 60., &["Fig. 1 | The first."]);
        marks.extend(glyphs(560., 60., &["Fig. 2 | The second."]));
        let shapes = drawn(&[[80., 100., 500., 280.], [80., 330., 500., 540.]]);
        let shown = shown(&marks, &shapes, PAGE);
        assert_eq!(shown.iter().map(|shown| shown.figure.map(|figure| (figure[1], figure[3]))).collect::<Vec<_>>(), vec![Some((100., 280.)), Some((330., 540.))]);
    }

    #[test]
    fn a_table_is_what_stands_between_the_rules_under_its_caption() {
        let mut marks = glyphs(100., 60., &["Table 1. Primers used in this study"]);
        marks.extend(glyphs(125., 60., &["Gene      Forward        Reverse", "WOX5      ATGGC          TTAGC", "PIN2      ATGAT          TCAAA"]));
        let shapes = drawn(&[[60., 110., 400., 110.5], [60., 130., 400., 130.5], [60., 160., 400., 160.5]]);
        let shown = shown(&marks, &shapes, PAGE);
        let table = shown[0].figure.expect("the table is found");
        assert!((table[1] - 110.).abs() < 1. && (table[3] - 160.5).abs() < 1., "{table:?}");
        // A caption with nothing drawn by it is shown alone.
        let alone = super::shown(&glyphs(100., 60., &["Fig. 2 | Nothing here."]), &[], PAGE);
        assert_eq!(alone[0].figure, None);
        assert_eq!(alone[0].piece(PAGE), [54., 86., 60. + 22. * 5. + 6., 108.5]);
    }

    fn caption(number: u16, top: f32, figure: Option<[f32; 4]>) -> Shown {
        Shown { key: self::figure(number), label: format!("Fig. {number}"), legend: "A legend.".into(), caption: [60., top, 500., top + 12.], figure, weight: 2 + 2 * figure.is_some() as u8 }
    }

    #[test]
    fn a_legend_takes_the_figure_of_the_page_next_to_its_own() {
        let piece = [50., 50., 540., 600.];
        // The legend on the page after its figure, wherever on that page it stands.
        for top in [51., 600.] {
            let mut index = Index::default();
            index.add(0, vec![], vec![piece], 782.);
            index.add(1, vec![caption(3, top, None)], vec![], 782.);
            index.settle();
            let place = index.find(figure(3)).unwrap();
            assert_eq!((place.page, place.apart), (1, Some((0, piece))));
            // The figure first, then its caption, each on its own page.
            assert_eq!(place.pieces(|_| (595., 782.)).iter().map(|(page, _)| *page).collect::<Vec<_>>(), vec![0, 1]);
        }
        // The legend on the page before its figure: every figure of the file is found that way and no other.
        let mut index = Index::default();
        for number in 1..=3 {
            index.add(number as usize * 2 - 1, vec![caption(number, 600., None)], vec![], 782.);
            index.add(number as usize * 2, vec![], vec![piece], 782.);
        }
        index.settle();
        assert_eq!([1, 2, 3].map(|number| index.find(figure(number)).unwrap().apart.map(|(page, _)| page)), [Some(2), Some(4), Some(6)]);
        // Two legends on one page: the upper is of the figure before, the lower of the figure after. The
        // page's own pieces are told apart by their size: a journal's mark is not the figure.
        let mut index = Index::default();
        index.add(1, vec![], vec![[400., 700., 530., 800.], piece], 782.);
        index.add(2, vec![caption(2, 500., None), caption(1, 60., None)], vec![], 782.);
        index.add(3, vec![], vec![piece], 782.);
        index.settle();
        assert_eq!([1, 2].map(|number| index.find(figure(number)).unwrap().apart), [Some((1, piece)), Some((3, piece))]);
        // Running text that begins a line with a number is given no figure, nor is a caption whose figure another page shows.
        let mut index = Index::default();
        index.add(0, vec![], vec![piece], 782.);
        index.add(1, vec![Shown { weight: 1, ..caption(3, 51., None) }, caption(4, 400., None)], vec![], 782.);
        index.add(2, vec![caption(4, 300., Some([60., 60., 500., 290.]))], vec![], 782.);
        index.settle();
        assert_eq!(index.places().iter().map(|place| place.apart).collect::<Vec<_>>(), vec![None, None, None]);
        // A pairing never crosses another, and as many pair as can.
        assert_eq!(paired(&[3, 3, 5, 8, 8], &[2, 4, 6, 7, 9]), vec![(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
        assert_eq!(paired(&[4, 6, 8], &[1, 3, 5, 7]), vec![(0, 1), (1, 2), (2, 3)]);
        assert_eq!(paired(&[2, 4, 7], &[3, 5, 8, 12]), vec![(0, 0), (1, 1), (2, 2)]);
        assert_eq!(paired(&[5], &[4, 6]), vec![(0, 0)]);
        assert_eq!(paired(&[5, 9], &[]), vec![]);
    }

    #[test]
    fn legends_listed_apart_take_the_figures_that_follow_in_order() {
        let pages = |figures: usize| {
            let mut index = Index::default();
            index.add(4, vec![caption(1, 100., None), caption(2, 480., None)], vec![], 842.);
            index.add(5, vec![caption(3, 300., None)], vec![], 842.);
            for page in 0..figures { index.add(8 + page, vec![], vec![[72., 72., 523., 400. + page as f32]], 842.) }
            index.settle();
            index
        };
        let index = pages(3);
        assert_eq!([1, 2, 3].map(|number| index.find(figure(number)).unwrap().apart.map(|(page, _)| page)), [Some(8), Some(9), Some(10)]);
        assert!(index.find(figure(2)).unwrap().pictured());
        // More figures than legends: the first are theirs, what follows is the supplement's.
        let index = pages(4);
        assert_eq!([1, 2, 3].map(|number| index.find(figure(number)).unwrap().apart.map(|(page, _)| page)), [Some(8), Some(9), Some(10)]);
        // A figure fewer than there are legends: which is whose is not known.
        let index = pages(2);
        assert_eq!([1, 2, 3].map(|number| index.find(figure(number)).unwrap().apart), [None, None, None]);
    }

    #[test]
    fn a_number_leads_to_the_file_that_has_its_figure() {
        let file = |numbers: &[(u16, Series)]| {
            let mut index = Index::default();
            index.add(0, numbers.iter().map(|(number, series)| Shown { key: Key { kind: Kind::Figure, series: *series, number: *number }, ..caption(*number, 300., Some([60., 100., 500., 290.])) }).collect(), vec![], 842.);
            index
        };
        let (text, supplement, plain) = (file(&[(1, Series::Main), (2, Series::Main)]), file(&[(1, Series::Supplementary), (2, Series::Supplementary)]), file(&[(1, Series::Main), (3, Series::Main)]));
        let supp = |number| Key { kind: Kind::Figure, series: Series::Supplementary, number };
        let found = |key, files: &[File], here| places(key, files, here).iter().map(|(at, _)| *at).collect::<Vec<_>>();
        let files = [File { index: &text, main: true }, File { index: &supplement, main: false }, File { index: &plain, main: false }];
        // Read in the main text: its own figure; the supplement's by its S; never an attachment's plain Figure 3.
        assert_eq!(found(figure(2), &files, 0), vec![0]);
        assert_eq!(found(supp(2), &files, 0), vec![1]);
        assert_eq!(found(figure(3), &files, 0), Vec::<usize>::new());
        // Read in the supplement: a plain number is the main text's; one both have is a choice, this file's first.
        assert_eq!(found(figure(2), &files, 1), vec![0]);
        assert_eq!(found(figure(1), &files, 2), vec![2, 0]);
        // No file calls it S3: the supplement that numbers its figures plainly is meant.
        assert_eq!(found(supp(3), &files, 0), vec![2]);
        assert_eq!(found(supp(1), &files, 0), vec![1]);
    }

    #[test]
    fn the_paragraphs_that_speak_of_a_figure() {
        // The main text: a heading, two paragraphs that name figure 2 (one twice), one that names the
        // supplement's, and figure 2 itself with its caption.
        let mut marks = glyphs(60., 60., &["Results"]);
        marks.extend(glyphs(90., 60., &["Roots bend down within hours. The bend is slower in mosses", "(Fig. 2a) and faster in seed plants (Fig. 2b)."]));
        marks.extend(glyphs(140., 60., &["The same is seen in ferns (Supplementary Fig. 2)."]));
        marks.extend(glyphs(190., 60., &["Discussion"]));
        marks.extend(glyphs(220., 60., &["Why the bend is fast (Fig. 2) is not known."]));
        marks.extend(glyphs(620., 60., &["Fig. 2 | The bend of the root.", "a, Mosses. b, Seed plants, as in Fig. 2 of the first report."]));
        let shapes = drawn(&[[80., 300., 500., 600.]]);
        let mut section = String::new();
        let said = spoken(0, &marks, &mut section);
        assert_eq!(section, "discussion");
        assert_eq!(said.iter().map(|said| (said.mention.key.number, said.section.as_str())).collect::<Vec<_>>(), vec![(2, "results"), (2, "results"), (2, "results"), (2, "discussion"), (2, "discussion"), (2, "discussion")]);
        assert_eq!(said[0].text, "Roots bend down within hours. The bend is slower in mosses (Fig. 2a) and faster in seed plants (Fig. 2b).");
        let mut text = Index::default();
        let shown = shown(&marks, &shapes, PAGE);
        text.add(0, shown, vec![], PAGE.1);
        // The supplement numbers its own figures plainly, and speaks of the main text's by the same words.
        let mut extra = glyphs(620., 60., &["Figure 2. Ferns."]);
        extra.extend(glyphs(90., 60., &["Ferns bend as slowly as the mosses of the main text do."]));
        let mut supplement = Index::default();
        supplement.add(0, super::shown(&extra, &drawn(&[[80., 300., 500., 600.]]), PAGE), vec![], PAGE.1);
        let said_there = spoken(0, &extra, &mut String::new());
        let files = [File { index: &text, main: true }, File { index: &supplement, main: false }];
        let all: [&[Spoken]; 2] = [&said, &said_there];
        // Figure 2 of the main text: a paragraph of Results once, though it names it twice, and one of
        // Discussion; not its own caption, nor the legend's words.
        let found = speaking(text.find(figure(2)).unwrap(), 0, &files, &all);
        assert_eq!(found.iter().map(|(file, said)| (*file, said.section.as_str(), said.text.chars().take(12).collect::<String>())).collect::<Vec<_>>(), vec![(0, "results", "Roots bend d".to_string()), (0, "discussion", "Why the bend".to_string())]);
        // The supplement's Figure 2: the main text's paragraph that says "Supplementary Fig. 2".
        let found = speaking(supplement.find(figure(2)).unwrap(), 1, &files, &all);
        assert_eq!(found.iter().map(|(file, said)| (*file, said.text.as_str())).collect::<Vec<_>>(), vec![(0, "The same is seen in ferns (Supplementary Fig. 2).")]);
        // A caption's number opens it; the same words in the text do not.
        let place = text.find(figure(2)).unwrap();
        let found = mentions(&marks);
        assert_eq!(found.iter().map(|mention| opens(&marks, mention, 0, place)).collect::<Vec<_>>(), vec![false, false, false, false, true, false]);
    }

    #[test]
    fn a_long_paragraph_is_shown_from_the_sentence_that_names_the_figure() {
        let before = "Auxin moves down the root. ".repeat(12);
        let after = " The cells then grow.".repeat(30);
        let cut = snippet(&format!("{before}It gathers at the tip (Fig. 3).{after}"), "Fig. 3");
        assert!(cut.starts_with("…It gathers at the tip (Fig. 3). The cells then grow.") && cut.ends_with('…'), "{cut}");
        assert_eq!(cut.chars().count(), SNIPPET + 2);
        assert_eq!(snippet("如图3所示，根尖向下弯曲。", "图3"), "如图3所示，根尖向下弯曲。");
        // The stop of "Fig." ends no sentence: the second mention is shown from its own sentence's start.
        let cut = snippet(&format!("{before}It is seen in mosses (Fig. 1 and Supplementary Fig. 1a).{after}"), "Supplementary Fig. 1a");
        assert!(cut.starts_with("…It is seen in mosses (Fig. 1 and Supplementary Fig. 1a)."), "{cut}");
    }

    #[test]
    fn of_two_places_the_surer_is_meant_and_a_caption_does_not_lead_to_itself() {
        // Running text that begins a line with the number, and the caption itself with its figure.
        let mut index = Index::default();
        index.add(1, vec![Shown { weight: 1, ..caption(2, 300., None) }], vec![], 842.);
        index.add(3, vec![caption(2, 500., Some([60., 100., 500., 490.]))], vec![], 842.);
        index.settle();
        let place = index.find(figure(2)).unwrap();
        assert_eq!(place.page, 3);
        // On the figure's page: its caption's own number, and a word in the text over the figure.
        let mut marks = glyphs(510., 60., &["Fig. 2 | A legend."]);
        marks.extend(glyphs(60., 60., &["as Fig. 2 shows"]));
        let found = mentions(&marks);
        assert_eq!(found.iter().map(|mention| own(&marks, mention, 3, place)).collect::<Vec<_>>(), vec![true, false]);
        // The same words on another page lead to it.
        assert!(!own(&marks, &found[0], 0, place));
    }

    #[test]
    fn every_figure_is_kept_once_by_its_own_piece_and_no_table() {
        let size = |_| (595., 842.);
        let mut index = Index::default();
        // Page 0: Fig. 1 under its caption, a line of running text that takes the same piece, and a table.
        let table = Shown { key: Key { kind: Kind::Table, series: Series::Main, number: 1 }, label: "Table 1".into(), ..caption(1, 600., Some([60., 620., 500., 800.])) };
        index.add(0, vec![caption(1, 400., Some([60., 60., 500., 390.])), Shown { weight: 3, ..caption(9, 395., Some([60., 60., 500., 390.])) }, table], vec![], 842.);
        // Fig. 2 on page 1, its legend alone on page 2; a graphical abstract on page 3 no caption takes.
        index.add(1, vec![], vec![[50., 50., 540., 600.]], 842.);
        index.add(2, vec![caption(2, 60., None)], vec![], 842.);
        index.add(3, vec![], vec![[100., 300., 495., 560.]], 842.);
        index.settle();
        let kept = to_keep(&index, size, "R1", &[]);
        assert_eq!(kept.iter().map(|keep| (keep.page, keep.label.as_str())).collect::<Vec<_>>(), vec![(1, "Fig. 1"), (2, "Fig. 2"), (4, "")]);
        // The figure's own piece with room around it, on the page the figure stands on: never its caption.
        assert_eq!(kept[0].bbox, [54., 54., 506., 396.]);
        assert_eq!(kept[1].bbox, [44., 44., 546., 606.]);
        assert_eq!((kept[1].legend.as_str(), kept[2].legend.as_str()), ("A legend.", ""));
        assert!(kept.iter().all(|keep| !keep.held));
        // Kept before from this file, nearly where it is found: held. From another file, or a panel of it: not.
        let held = |resource: &str, page: usize, bbox: [f32; 4]| figure::Figure { resource_id: resource.into(), page, bbox: Some(bbox), ..Default::default() };
        let library = [held("R1", 1, [60., 60., 500., 390.]), held("R2", 2, [44., 44., 546., 606.]), held("R1", 4, [100., 300., 300., 430.])];
        assert_eq!(to_keep(&index, size, "R1", &library).iter().map(|keep| keep.held).collect::<Vec<_>>(), vec![true, false, false]);
    }
}
