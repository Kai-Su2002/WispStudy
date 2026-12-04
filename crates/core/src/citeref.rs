//! The numbers a paper's text cites its reference list by (`[12]`, `[3–5]`, a raised `6,7`, Science's `(12)`), each led
//! to the entries of the list it means (`reflist::list`). Read off a file's glyphs, since the text kept of a page has
//! the raised ones left out; what the window makes a click on one of them show.
//!
//! A number on a page is many things besides a citation: a power, an isotope, an author's institute, an equation. What
//! decides is first the file as a whole. A paper cites in one form, and in that form it names nearly all of its list, so
//! the form whose numbers cover most of the list is the paper's and the others are none; a list that no form covers has
//! no citations that can be followed (a paper that cites by author and year). Then the place: what stands before a raised
//! number and after it (`cites`).

use crate::pdftext::{self, Mark};
use crate::reflist::{self, Entry};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// How a number is set where it cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Small and raised: `niche⁶,⁷`.
    Raised,
    /// In square brackets, raised or not: `[6, 7]`, `【6】`.
    Square,
    /// In round ones: `(6, 7)`.
    Round,
    /// In words, as a paper that raises its numbers writes them where a raised one would be misread: `(ref. 6)`.
    Word,
}

/// A place of the text that cites: one raised run or one bracket, however many numbers it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// 0-based.
    pub page: usize,
    /// The entries cited, in the order written, those between the ends of a run among them.
    pub numbers: Vec<u32>,
    /// One box a line, in page points from the top left, as `pdftext::Mark`s stand.
    pub boxes: Vec<[f32; 4]>,
    /// The numbers as they are written, each where it stands: of `3–5`, the 3 and the 5.
    pub written: Vec<(u32, [f32; 4])>,
}

impl Place {
    /// The number written nearest to a point of the page: the one a click there is on.
    pub fn nearest(&self, x: f32, y: f32) -> Option<u32> {
        let away = |b: &[f32; 4]| (b[0] - x).max(x - b[2]).max(0.) + 4. * (b[1] - y).max(y - b[3]).max(0.);
        self.written.iter().min_by(|a, b| away(&a.1).total_cmp(&away(&b.1))).map(|(number, _)| *number)
    }
}

/// A file read for what it cites: its reference list, and the places that cite it by number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cited {
    pub entries: Vec<Entry>,
    pub places: Vec<Place>,
}

impl Cited {
    /// The entry that stands under a number, by its place in the list.
    pub fn entry(&self, number: u32) -> Option<usize> {
        self.entries.iter().position(|entry| entry.number == Some(number))
    }
}

/// The citations in a stretch of text selected (`Cited::selected`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selected {
    /// The text as it reads, the numbers in square brackets wherever they are raised.
    pub text: String,
    /// What it cites, each once, in the order met: the number, and the place of its entry in the list; a number without
    /// one could not be cut out of the list, and an entry without a number is cited by its author and year.
    pub cited: Vec<(Option<u32>, Option<usize>)>,
}

impl Cited {
    /// What a selection cites: each page it covers (0-based) with its glyphs and the runs of them taken. A number the
    /// selection stops just before is taken with it: a sentence is dragged over by its words. `None` without any.
    pub fn selected(&self, pages: &[(usize, &[Mark], Vec<std::ops::Range<usize>>)]) -> Option<Selected> {
        let mut taken: Vec<(Vec<Mark>, Vec<std::ops::Range<usize>>)> = vec![];
        let mut cited: Vec<(Option<u32>, Option<usize>)> = vec![];
        for (n, (page, marks, runs)) in pages.iter().enumerate() {
            let (mut marks, mut runs) = (marks.to_vec(), runs.clone());
            let places: Vec<(std::ops::Range<usize>, &Place)> = self.places.iter().filter(|place| place.page == *page).filter_map(|place| Some((glyphs(&marks, place)?, place))).collect();
            // A word the pointer began or stopped in the middle of is whole.
            let in_word = |at: usize| at > 0 && at < marks.len() && marks[at].text.chars().all(char::is_alphabetic) && marks[at - 1].text.ends_with(char::is_alphabetic) && !pdftext::starts_line(&marks[at - 1], &marks[at]) && !pdftext::spaced(&marks[at - 1], &marks[at]);
            if n == 0 && let Some(run) = runs.first_mut() { while in_word(run.start) { run.start -= 1 } }
            if n + 1 == pages.len() && let Some(run) = runs.last_mut() {
                while in_word(run.end) { run.end += 1 }
                // The stop before a raised number, and room.
                let next = (run.end..marks.len()).take(4).find(|at| !marks[*at].text.trim().is_empty() && !matches!(marks[*at].text.trim(), "." | "," | "。" | "，"));
                if let Some((glyphs, _)) = next.and_then(|next| places.iter().find(|(glyphs, _)| glyphs.start == next)) { run.end = run.end.max(glyphs.end) }
            }
            let covered = |at: usize| runs.iter().any(|run| run.contains(&at));
            let mut here: Vec<&(std::ops::Range<usize>, &Place)> = places.iter().filter(|(glyphs, _)| glyphs.clone().any(covered)).collect();
            here.sort_by_key(|(glyphs, _)| glyphs.start);
            for (glyphs, place) in here {
                for number in &place.numbers { if !cited.iter().any(|(had, _)| had == &Some(*number)) { cited.push((Some(*number), self.entry(*number))) } }
                // A number the selection begins or ends in the middle of is whole.
                for run in runs.iter_mut().filter(|run| glyphs.start < run.end && run.start < glyphs.end) { (run.start, run.end) = (run.start.min(glyphs.start), run.end.max(glyphs.end)) }
                // Brackets of the page's own stand already (`(ref. 6)`, `[6, 7]`, a raised `[6]`).
                let written: String = marks[glyphs.clone()].iter().map(|mark| mark.text.as_str()).collect();
                if !written.chars().all(|c| c.is_ascii_digit() || is_dash(c) || is_comma(c) || c.is_whitespace()) || written.trim().is_empty() { continue }
                let before = glyphs.start.checked_sub(1).map(|at| marks[at].text.clone()).unwrap_or_default();
                if before.ends_with(['(', '[', '（', '［', '【']) { continue }
                let kept = written.split_whitespace().collect::<String>();
                for mark in &mut marks[glyphs.clone()] { mark.text.clear() }
                marks[glyphs.start].text = format!("[{kept}]");
            }
            taken.push((marks, runs));
        }
        let text = pdftext::span_text(&taken.iter().map(|(marks, runs)| (marks.as_slice(), runs.clone())).collect::<Vec<_>>());
        // A paper that cites by author and year has no places of its own.
        if cited.is_empty() && self.places.is_empty() { cited = named(&text, &self.entries).into_iter().map(|at| (self.entries[at].number, Some(at))).collect() }
        (!cited.is_empty()).then_some(Selected { text, cited })
    }
}

/// The glyphs a place takes on its page, from the first to the last.
fn glyphs(marks: &[Mark], place: &Place) -> Option<std::ops::Range<usize>> {
    let inside = |mark: &Mark| {
        let [x0, y0, x1, y1] = pdftext::mark_box(mark);
        let (x, y) = ((x0 + x1) / 2., (y0 + y1) / 2.);
        !mark.text.trim().is_empty() && place.boxes.iter().any(|b| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3])
    };
    Some(marks.iter().position(inside)?..marks.iter().rposition(inside)? + 1)
}

/// An author and what follows up to a year: `Zhang et al., 2019`, `Smith and Jones (2020a`, `Smith & Jones, 2020`.
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"(?:(?:van|von|der|den|de|di|da|la|le)\s+)*\p{Lu}[\p{L}'’\-‐–]+";
    Regex::new(&format!(r"({name})(?:\s+et\s+al\.?(?:['’]s)?|\s*(?:,|and|&|und|et)\s+({name}))?(?:\s*,?\s+(?:and|&)\s+{name})?\s*[,(\[]*\s*((?:19|20)\d\d[a-z]?(?:\s*[,;]\s*(?:(?:19|20)\d\d[a-z]?|[a-z]\b))*)")).unwrap()
});
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"((?:19|20)\d\d)([a-z]?)|\b([a-z])\b").unwrap());
/// How far into an entry its first authors stand.
const AUTHORS: usize = 60;
/// Entries one name and year may mean before it says nothing.
const ALIKE: usize = 3;

/// The entries a text cites by author and year, by their places in the list: the family name is the entry's first, the
/// second one (of two) stands behind it, and the entry says the year, with its letter where the text has one.
pub fn named(text: &str, entries: &[Entry]) -> Vec<usize> {
    let word = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect::<Vec<_>>().join(" ");
    let heads: Vec<String> = entries.iter().map(|entry| word(&entry.text.chars().take(AUTHORS).collect::<String>())).collect();
    let mut out: Vec<usize> = vec![];
    for found in NAMED.captures_iter(text) {
        let (first, second) = (word(&found[1]), found.get(2).map(|name| word(name.as_str())));
        // Initials may come before the family name (`A. B. Smith`).
        let led = |head: &str| head.split(' ').skip_while(|word| word.chars().count() == 1).collect::<Vec<_>>().join(" ").strip_prefix(first.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
        let of: Vec<usize> = (0..entries.len()).filter(|at| led(&heads[*at]) && second.as_ref().is_none_or(|second| format!(" {} ", heads[*at]).contains(&format!(" {second} ")))).collect();
        let mut year = String::new();
        for said in YEAR.captures_iter(&found[3]) {
            let letter = match (said.get(1), said.get(3)) {
                (Some(of), _) => { year = of.as_str().to_string(); said.get(2).map_or("", |letter| letter.as_str()) }
                (None, letter) => letter.map_or("", |letter| letter.as_str()),
            };
            let says = |at: &usize, written: &str| entries[*at].text.match_indices(written).any(|(from, _)| !entries[*at].text[from + written.len()..].starts_with(|c: char| c.is_ascii_alphanumeric()));
            let lettered: Vec<usize> = of.iter().copied().filter(|at| says(at, &format!("{year}{letter}"))).collect();
            // A list without letters (one cut short, or the journal's own) still says the year.
            let meant = if lettered.is_empty() && !letter.is_empty() { of.iter().copied().filter(|at| says(at, &year)).collect() } else { lettered };
            if meant.len() > ALIKE { continue }
            for at in meant { if !out.contains(&at) { out.push(at) } }
        }
    }
    out
}

/// The most entries one run names (`12–40`): past that the two numbers are something else.
const RUN: u32 = 60;
/// The least part of a list a form has to cite to be the paper's: round brackets hold much else, so more of them is asked.
const COVERS: f32 = 0.3;
const COVERS_ROUND: f32 = 0.5;
/// A size is the text's when at least one glyph in so many of the file is set in it.
const TEXT: usize = 12;
/// A numbered list shorter than this is not one to lead to.
const LEAST: usize = 3;

fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '−' | '‒' | '‐' | '‑' | '~' | '～')
}

fn is_comma(c: char) -> bool {
    matches!(c, ',' | ';' | '，' | '、' | '；')
}

/// Numbers as a citation lists them: the entries meant, and each number written with the characters it takes. `None` where
/// the text is anything else.
type Numbers = (Vec<u32>, Vec<(u32, std::ops::Range<usize>)>);

fn numbers(text: &[char]) -> Option<Numbers> {
    let (mut meant, mut written): Numbers = (vec![], vec![]);
    let mut at = 0;
    // What stood since the last number: a comma, a dash, or nothing yet.
    let (mut comma, mut dash) = (false, false);
    while at < text.len() {
        let c = text[at];
        if c.is_ascii_digit() {
            let from = at;
            while at < text.len() && text[at].is_ascii_digit() { at += 1 }
            let number: u32 = Some(&text[from..at]).filter(|digits| digits.len() <= 3 && digits[0] != '0')?.iter().collect::<String>().parse().ok()?;
            match written.last() {
                // Two numbers with only room between them may be one set wide.
                Some(_) if !comma && !dash => return None,
                Some(&(first, _)) if dash => {
                    if number <= first || number - first > RUN { return None }
                    meant.extend(first + 1..=number);
                }
                _ => meant.push(number),
            }
            written.push((number, from..at));
            (comma, dash) = (false, false);
            continue;
        }
        if is_dash(c) {
            // "−2" is a power, and "3,–5" is nothing.
            if written.is_empty() || comma || dash { return None }
            dash = true;
        } else if is_comma(c) {
            if written.is_empty() || comma || dash { return None }
            comma = true;
        } else if !c.is_whitespace() {
            return None;
        }
        at += 1;
    }
    (!written.is_empty() && !dash).then_some((meant, written))
}

/// Units a raised 2 or 3 makes an area or a volume of.
const UNITS: [&str; 9] = ["m", "cm", "mm", "dm", "km", "nm", "μm", "µm", "ft"];

/// Words of a line of names that are no names.
const BETWEEN_NAMES: [&str; 14] = ["and", "et", "de", "del", "della", "der", "den", "da", "di", "van", "von", "la", "le", "dos"];

/// The glyphs of a page as one text with the glyph each character came from; a space where a line ends or the page sets
/// two apart.
fn flowing(marks: &[Mark]) -> (Vec<char>, Vec<usize>) {
    let (mut text, mut from) = (vec![], vec![]);
    for (at, mark) in marks.iter().enumerate() {
        if at > 0 && (pdftext::starts_line(&marks[at - 1], mark) || pdftext::spaced(&marks[at - 1], mark)) && text.last() != Some(&' ') {
            text.push(' ');
            from.push(at);
        }
        for c in mark.text.chars() {
            text.push(c);
            from.push(at);
        }
    }
    (text, from)
}

/// A place that may cite, before the file has said in which form it does.
#[derive(Clone, Debug)]
struct Found {
    form: Form,
    place: Place,
    /// What follows it on the page, its letters and digits alone: an entry's own number in the list is followed by the entry.
    after: String,
    /// The size of the text it stands in.
    size: f32,
}

/// How many letters and digits after a number are held against the entry's own.
const OPENING: usize = 12;

fn opening(text: impl Iterator<Item = char>) -> String {
    text.filter(|c| c.is_alphanumeric()).take(OPENING).flat_map(char::to_lowercase).collect()
}

/// The place some characters of a page take, from the numbers among them. `at` is the first character `numbers` read.
fn placed(page: usize, marks: &[Mark], from: &[usize], taken: std::ops::Range<usize>, at: usize, (meant, written): Numbers) -> Option<Place> {
    let boxes = |range: std::ops::Range<usize>| Some(pdftext::mark_boxes(marks.get(*from.get(range.start)?..=*from.get(range.end - 1)?)?));
    let written = written.into_iter().filter_map(|(number, range)| Some((number, *boxes(range.start + at..range.end + at)?.first()?))).collect();
    Some(Place { page, numbers: meant, boxes: boxes(taken)?, written })
}

/// The raised numbers of a page that may cite.
fn raised(page: usize, marks: &[Mark]) -> Vec<Found> {
    let blank = |at: usize| marks[at].text.trim().is_empty();
    // The page's lines, each with the size most of it is set in, and which of its glyphs are small and raised in it.
    let mut lines: Vec<(std::ops::Range<usize>, f32)> = vec![];
    let mut small = vec![false; marks.len()];
    let mut start = 0;
    for end in 1..=marks.len() {
        if end < marks.len() && !pdftext::starts_line(&marks[end - 1], &marks[end]) { continue }
        let line = std::mem::replace(&mut start, end)..end;
        let mut sizes: Vec<(f32, usize)> = vec![];
        for mark in &marks[line.clone()] {
            let letters = mark.text.trim().chars().count();
            match sizes.iter_mut().find(|(size, _)| (*size - mark.size).abs() < 0.3) {
                Some((_, count)) => *count += letters,
                None => sizes.push((mark.size, letters)),
            }
        }
        let Some(&(size, _)) = sizes.iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0))) else { continue };
        let body: Vec<f32> = marks[line.clone()].iter().filter(|mark| (mark.size - size).abs() < 0.3).map(|mark| mark.y).collect();
        let y = body.iter().sum::<f32>() / body.len().max(1) as f32;
        for at in line.clone() { small[at] = marks[at].size < size * 0.82 && marks[at].y < y - size * 0.12 }
        lines.push((line, size));
    }
    let mut out = vec![];
    for (n, (line, size)) in lines.iter().enumerate() {
        let first = out.len();
        let mut listed = 0;
        let mut at = line.start;
        while at < line.end {
            if !small[at] || blank(at) { at += 1; continue }
            let mut end = at + 1;
            while end < line.end && small[end] { end += 1 }
            let mut run = at..end;
            at = end;
            // "1–" at a line's end goes on with the "4" the next line begins with.
            let goes_on = marks[run.clone()].iter().rev().flat_map(|mark| mark.text.chars().rev()).find(|c| !c.is_whitespace()).is_some_and(|c| is_dash(c) || is_comma(c));
            if goes_on && (end..line.end).all(blank) && let Some((next, _)) = lines.get(n + 1) {
                // Told by its size: a paragraph may end with it, on a line that has nothing else.
                let like = |at: &usize| (marks[*at].size - marks[run.start].size).abs() < 0.3 && marks[*at].text.chars().all(|c| c.is_ascii_digit() || is_dash(c) || is_comma(c));
                run.end = next.clone().find(|at| !like(at)).unwrap_or(next.end).max(run.end);
            }
            let (text, from) = flowing(&marks[run.clone()]);
            // The comma before what follows the citation may be raised with it.
            let kept = text.iter().rposition(|c| !c.is_whitespace() && !is_comma(*c)).map_or(0, |last| last + 1);
            let Some(read) = numbers(&text[..kept]) else { continue };
            if !cites(marks, line.start, &run, &read.0) { continue }
            let from: Vec<usize> = from.into_iter().map(|mark| mark + run.start).collect();
            let Some(place) = placed(page, marks, &from, 0..kept, 0, read) else { continue };
            if marks.get(run.end).is_some_and(|next| next.text.starts_with([',', ';', '，', '、'])) && marks[..run.start].last().is_some_and(|last| last.text.ends_with(char::is_alphabetic)) { listed += 1 }
            out.push(Found { form: Form::Raised, place, after: String::new(), size: *size });
        }
        // A line of authors, each with the number of an institute; past the first pages, one of a consortium's members,
        // where the number stands before the comma and several names have one.
        if page < 2 && out.len() > first || listed >= 2 {
            let mut words = String::new();
            for at in line.clone().filter(|at| !small[*at]) {
                if at > line.start && pdftext::spaced(&marks[at - 1], &marks[at]) { words.push(' ') }
                words.push_str(&marks[at].text);
            }
            if names(&words) { out.truncate(first) }
        }
    }
    out
}

/// Whether a line is made of names and what stands between them.
fn names(line: &str) -> bool {
    let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '*' | '·')).map(|word| word.trim_matches(|c: char| !c.is_alphanumeric())).filter(|word| word.chars().any(char::is_alphabetic)).collect();
    words.len() >= 2 && words.iter().all(|word| word.chars().next().is_some_and(|c| !c.is_lowercase()) || BETWEEN_NAMES.contains(word))
}

/// Whether raised numbers cite, by what stands beside them on their line (which begins at `start`): after a word or the
/// end of a clause they do; after a number they are a power, after a unit an area, and with a letter right after them
/// part of a name (`m⁶A`, `¹³C`).
fn cites(marks: &[Mark], start: usize, run: &std::ops::Range<usize>, numbers: &[u32]) -> bool {
    let apart = |at: usize| marks[at].text.trim().is_empty() || pdftext::starts_line(&marks[at - 1], &marks[at]) || pdftext::spaced(&marks[at - 1], &marks[at]);
    if run.end < marks.len() && !apart(run.end) && marks[run.end].text.starts_with(char::is_alphanumeric) { return false }
    // The word before: a space may stand between.
    let mut to = run.start;
    while to > start && marks[to - 1].text.trim().is_empty() { to -= 1 }
    if to == start { return false }
    let mut from = to - 1;
    while from > start && !apart(from) && !marks[from - 1].text.trim().is_empty() { from -= 1 }
    let word: String = marks[from..to].iter().map(|mark| mark.text.trim()).collect();
    let Some(last) = word.chars().next_back() else { return false };
    let power = matches!(numbers, [1..=3]);
    // A term of a sum.
    if power && marks[run.end..].iter().find_map(|mark| mark.text.trim().chars().next()).is_some_and(|next| matches!(next, '+' | '=' | '−' | '×' | '/')) { return false }
    let letters = |text: &str| text.chars().filter(|c| c.is_alphabetic()).count();
    // "(G − Ĝ)²" closes no words.
    if matches!(last, ')' | ']') && power && letters(&word) < 2 { return false }
    if !last.is_alphanumeric() { return !is_dash(last) && !matches!(last, '+' | '=' | '×' | '<' | '>' | '/' | '*' | '(' | '[') }
    let token = word.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    if token.chars().all(|c| c.is_ascii_digit()) {
        // A year ends a clause as a word does; "COVID-19" is a word, "v0.4.2" a name; and nothing is raised to the 129th.
        let year = token.len() == 4 && (token.starts_with("19") || token.starts_with("20"));
        let large = token != "10" && numbers.iter().all(|number| *number > 12);
        return year || large || letters(&word) >= 2 || word.matches('.').count() >= 2;
    }
    let single = token.chars().count() == 1 && !crate::structure::is_cjk(last);
    // "from 2 to 6 h¹¹" ends with a unit and cites: no such power is written.
    !(power && UNITS.contains(&token)) && !(single && (power || (last.is_lowercase() && matches!(numbers, [..=9]))))
}

static SQUARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[［【〔]([\d\s,;，、；\-–—−‒‐‑~～]+)[\]］】〕]").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:[Rr]ef\.|[Rr]efs\.?|REFS?\.?|references)\s*(\d[\d\s,;\-–—−‒‐‑]*(?:(?:and|&)\s*\d{1,3}\b)?)").unwrap());
static ROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(（]([\d\s,;，、；\-–—−‒‐‑~～]+)[)）]").unwrap());

/// The numbers in brackets of a page that may cite, or those after "ref.".
fn bracketed(page: usize, marks: &[Mark], form: Form) -> Vec<Found> {
    let (chars, from) = flowing(marks);
    let text: String = chars.iter().collect();
    // Characters, not bytes: where each character begins.
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let char_at = |byte: usize| starts.partition_point(|start| *start < byte);
    let mut out: Vec<Found> = vec![];
    // The last number of the bracket before and where that ended: "[3]–[5]" names the 4 too.
    let mut before: Option<(u32, usize)> = None;
    let written_as = match form { Form::Square => &SQUARE, Form::Round => &ROUND, Form::Raised | Form::Word => &WORD };
    for found in written_as.captures_iter(&text) {
        let (Some(whole), Some(inner)) = (found.get(0), found.get(1)) else { continue };
        let (start, mut end, inside) = (char_at(whole.start()), char_at(whole.end()), char_at(inner.start()));
        let mut said = chars[inside..char_at(inner.end())].to_vec();
        if form == Form::Word {
            // "6, 7 and 8," lists them as commas would, and the comma after them is the sentence's.
            if let Some(and) = said.iter().position(|c| *c == 'a') { said[and..and + 3].copy_from_slice(&[',', ' ', ' ']) }
            if let Some(and) = said.iter().position(|c| *c == '&') { said[and] = ',' }
            said.truncate(said.iter().rposition(char::is_ascii_digit).map_or(0, |last| last + 1));
            end = inside + said.len();
        }
        let Some((mut meant, written)) = numbers(&said) else { continue };
        // "35(4)" is an issue, "f(2)" a value; "in humans(1)" is a citation set close.
        if form == Form::Round {
            let close: Vec<char> = chars[..start].iter().rev().take(2).copied().collect();
            if close.first().is_some_and(|c| c.is_alphanumeric()) && !close.first().is_some_and(|c| crate::structure::is_cjk(*c)) && !(close.len() == 2 && close.iter().all(|c| c.is_alphabetic())) { continue }
        }
        if let Some((last, ended)) = before && let Some(&first) = meant.first() && first > last && first - last <= RUN {
            let between: String = chars[ended..start].iter().collect();
            if between.trim().chars().count() == 1 && between.trim().starts_with(is_dash) { meant.splice(0..0, last + 1..first); }
        }
        before = meant.last().map(|last| (*last, end));
        let size = marks[from[start]].size;
        let after = opening(chars[end..].iter().copied().take(OPENING * 4));
        let Some(place) = placed(page, marks, &from, start..end, inside, (meant, written)) else { continue };
        out.push(Found { form, place, after, size });
    }
    out
}

/// Reads a file for what it cites: its pages in order (`page`), then all of it together (`cited`).
#[derive(Default)]
pub struct Reader {
    pages: Vec<String>,
    found: Vec<Found>,
    /// How many glyphs the file sets in each size, in tenths of a point.
    sizes: std::collections::BTreeMap<i32, usize>,
}

impl Reader {
    pub fn page(&mut self, marks: &[Mark]) {
        let page = self.pages.len();
        // A manuscript's line numbers stand between the lines of its text.
        let margin = pdftext::line_numbers(marks);
        let read: Vec<Mark> = if margin.contains(&true) { marks.iter().zip(&margin).filter(|(_, margin)| !**margin).map(|(mark, _)| mark.clone()).collect() } else { vec![] };
        self.pages.push(pdftext::page_text(marks));
        for mark in marks { *self.sizes.entry((mark.size * 10.).round() as i32).or_default() += 1 }
        let marks = if read.is_empty() { marks } else { &read };
        self.found.extend(raised(page, marks));
        for form in [Form::Square, Form::Round, Form::Word] { self.found.extend(bracketed(page, marks, form)) }
    }

    pub fn cited(self) -> Cited {
        let entries = reflist::list(&self.pages);
        let held: HashSet<u32> = entries.iter().filter_map(|entry| entry.number).collect();
        let Some(&last) = held.iter().max().filter(|_| held.len() >= LEAST) else { return Cited { entries, places: vec![] } };
        // The largest size a good part of the file is set in: its methods and its list are often set smaller.
        let glyphs: usize = self.sizes.values().sum();
        let body = self.sizes.iter().rev().find(|(_, count)| **count * TEXT >= glyphs).map_or(0., |(size, _)| *size as f32 / 10.);
        let cites = |found: &Found| {
            let place = &found.place;
            // A title and the names under it are set larger than the text.
            let set = found.form != Form::Raised || found.size <= body * 1.15;
            // The number an entry of the list itself stands under.
            let own = place.numbers.len() == 1 && entries.iter().any(|entry| entry.number == Some(place.numbers[0]) && entry.page == place.page + 1 && !found.after.is_empty() && found.after == opening(entry.text.chars()));
            set && !own && place.numbers.iter().all(|number| *number <= last) && place.numbers.iter().any(|number| held.contains(number))
        };
        let found: Vec<Found> = self.found.into_iter().filter(cites).collect();
        let covers = |form: Form| {
            let named: HashSet<u32> = found.iter().filter(|found| found.form == form).flat_map(|found| found.place.numbers.iter().copied()).filter(|number| held.contains(number)).collect();
            named.len() as f32 / held.len() as f32
        };
        let form = [(Form::Raised, COVERS), (Form::Square, COVERS), (Form::Round, COVERS_ROUND)].into_iter().map(|(form, least)| (form, covers(form), least)).filter(|(_, covered, least)| covered >= least).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(form, ..)| form);
        let places = found.into_iter().filter(|found| Some(found.form) == form || (found.form == Form::Word && form == Some(Form::Raised))).map(|found| found.place).collect();
        Cited { entries, places }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of a page as marks: each a y and runs of text, those after a `^` raised, a letter 5 points wide at 10.
    fn page(lines: &[(f32, &str)]) -> Vec<Mark> {
        let mut out = vec![];
        for (y, line) in lines {
            let mut x = 50.;
            for (n, run) in line.split('^').enumerate() {
                let up = n % 2 == 1;
                let (size, wide, y) = if up { (6., 3., y - 3.5) } else { (10., 5., *y) };
                for c in run.chars() {
                    out.push(Mark { text: c.to_string(), x0: x, x1: x + wide, y, size, bold: false });
                    x += wide;
                }
            }
        }
        out
    }

    /// A page with a list of `most` entries.
    fn list(most: u32) -> Vec<Mark> {
        let lines: Vec<(f32, String)> = std::iter::once((40., "References".to_string())).chain((1..=most).map(|n| (40. + 12. * n as f32, format!("{n}. Name{}, A. B. A study of roots and their growth. Plant J. {n}1, 10-2{n} (2011).", char::from(b'a' + n as u8))))).collect();
        page(&lines.iter().map(|(y, line)| (*y, line.as_str())).collect::<Vec<_>>())
    }

    fn read(lines: &[&str], most: u32) -> Cited {
        let mut reader = Reader::default();
        reader.page(&page(&[(60., "A page before the text of the paper begins, with nothing on it that cites.")]));
        reader.page(&page(&[(60., "Another page before the text of the paper begins, with nothing that cites.")]));
        reader.page(&page(&lines.iter().enumerate().map(|(n, line)| (60. + 12. * n as f32, *line)).collect::<Vec<_>>()));
        reader.page(&list(most));
        reader.cited()
    }

    fn meant(cited: &Cited) -> Vec<Vec<u32>> {
        cited.places.iter().map(|place| place.numbers.clone()).collect()
    }

    #[test]
    fn numbers_are_read_as_a_citation_lists_them() {
        let read = |text: &str| numbers(&text.chars().collect::<Vec<_>>()).map(|(meant, _)| meant);
        assert_eq!(read("6,7"), Some(vec![6, 7]));
        assert_eq!(read("1, 3–5; 9"), Some(vec![1, 3, 4, 5, 9]));
        for none in ["", "−2", "6 7", "2020", "0", "5–3", "1–900", "6,,7", "6–", "6a"] { assert_eq!(read(none), None, "{none}") }
    }

    #[test]
    fn raised_numbers_lead_to_their_entries() {
        let cited = read(&["Even under normoxic conditions^6,7^. Direct measurements revealed that", "the zone resides within a hypoxic niche^6^. Within this domain^1–3^ and after", "COVID-19^4^ it was so in 2019^5^, as others found (ref. 8) and said (refs. 1, 2 and 8)."], 8);
        assert_eq!(cited.entries.len(), 8);
        let mut found = meant(&cited);
        found.sort();
        assert_eq!(found, [vec![1, 2, 3], vec![1, 2, 8], vec![4], vec![5], vec![6], vec![6, 7], vec![8]]);
        let first = cited.places.iter().find(|place| place.numbers == [6, 7]).unwrap();
        assert_eq!((first.page, first.boxes.len(), first.written.len()), (2, 1, 2));
        // The number the pointer is on.
        let [x0, y0, x1, y1] = first.boxes[0];
        assert_eq!((first.nearest(x0, (y0 + y1) / 2.), first.nearest(x1, (y0 + y1) / 2.)), (Some(6), Some(7)));
        assert_eq!(cited.entry(7), Some(6));
    }

    #[test]
    fn a_raised_number_that_does_not_cite_leads_nowhere() {
        // A power, an area, an isotope, a letter after it, a term of a sum, names with their institutes.
        let cited = read(&["The roots^1,2^ grow^3^ and branch^4^ in a field of soil^5^", "with 10^6^ cells in 5 cm^2^ and 4 mm^3^ of ^13^C or m^6^A at R^2^ over 0.5", "and score^2^ + other terms, or 10^−5^ of it", "Wei Zhang^1,2^, Anna Schmidt^3^, Li Na^4^ and Jan de Vries^5^"], 5);
        assert_eq!(meant(&cited), [vec![1, 2], vec![3], vec![4], vec![5]]);
    }

    #[test]
    fn a_run_broken_at_a_lines_end_is_one_place() {
        let cited = read(&["The roots^5^ are known for the growth of their cells^1-^", "^4^ and much besides that is said here of them"], 5);
        assert_eq!(meant(&cited), [vec![5], vec![1, 2, 3, 4]]);
        assert_eq!(cited.places[1].boxes.len(), 2);
    }

    #[test]
    fn brackets_lead_to_their_entries() {
        let cited = read(&["Roots grow toward water [1, 2], as was seen [3]–[5] and again^[6]^ in", "soil【7】 and in sand［8］ over the interval [0, 1] in 2 of 3 plants^2^ (4)."], 8);
        assert_eq!(meant(&cited), [vec![1, 2], vec![3], vec![4, 5], vec![6], vec![7], vec![8]]);
        // Round ones, set apart or close, not an issue's number nor a function's.
        let cited = read(&["Roots grow toward water (1, 2), as was seen in humans(3) and in", "mice (4-6). It says so in 35(4), and f(2) is its value."], 6);
        assert_eq!(meant(&cited), [vec![1, 2], vec![3], vec![4, 5, 6]]);
    }

    #[test]
    fn a_selection_is_read_with_what_it_cites() {
        let lines = ["Roots grow toward water^1,3^, as was seen. They branch in soil^5^.", "Nobody knows why they do, and that is all that is said of it here."];
        let cited = read(&lines, 5);
        let marks = page(&lines.iter().enumerate().map(|(n, line)| (60. + 12. * n as f32, *line)).collect::<Vec<_>>());
        let of = |from: &str, to: usize| {
            let text: String = marks.iter().map(|mark| mark.text.as_str()).collect();
            let start = text.find(from).unwrap();
            cited.selected(&[(2, &marks, std::iter::once(start..start + to).collect())])
        };
        let whole = of("Roots grow", "Roots grow toward water1,3, as was seen.".len()).unwrap();
        assert_eq!(whole.text, "Roots grow toward water[1,3], as was seen.");
        assert_eq!(whole.cited, [(Some(1), Some(0)), (Some(3), Some(2))]);
        // Stopped just before the number, or in the middle of it: the number is the sentence's.
        assert_eq!(of("They branch", "They branch in soil".len()).unwrap().text, "They branch in soil[5]");
        assert_eq!(of("ey branch", "ey branch in so".len()).unwrap().text, "They branch in soil[5]");
        assert_eq!(of("They branch", "They branch in".len()), None);
        assert_eq!(of("grow toward", "grow toward water1".len()).unwrap().text, "grow toward water[1,3]");
        // Nothing cited, nothing to check.
        assert_eq!(of("Nobody knows", 20), None);
        assert_eq!(of("as was seen", 11), None);
        // Brackets of the page's own stay as they are.
        let lines = ["Roots grow toward water [1, 2], as was seen [3]–[5] again."];
        let (cited, marks) = (read(&lines, 5), page(&[(60., lines[0])]));
        let read = cited.selected(&[(2, &marks, std::iter::once(0..marks.len()).collect())]).unwrap();
        assert_eq!((read.text.as_str(), read.cited.len()), (lines[0], 5));
    }

    #[test]
    fn names_and_years_lead_to_their_entries() {
        let entry = |text: &str| Entry { text: text.into(), ..Default::default() };
        let entries = [
            entry("Smith J, Jones K (2020) Roots and their growth. Plant J 1: 2–3"),
            entry("Smith J, Li W, Wu H (2020a) Roots in soil. Plant J 1: 4–5"),
            entry("Smith J, Li W, Wu H (2020b) Roots in sand. Plant J 1: 6–7"),
            entry("van der Berg, A. 2018. Roots of old. New Phytologist 4: 1–20"),
            entry("Zhang, T.-Q., Chen, Y., and Wang, J.-W. (2021). A root atlas. Dev. Cell 56, 1056–1074."),
        ];
        assert_eq!(named("Roots grow (Smith and Jones, 2020; Zhang et al., 2021).", &entries), [0, 4]);
        assert_eq!(named("As Zhang et al. (2021) saw, and van der Berg (2018) before.", &entries), [4, 3]);
        assert_eq!(named("They do (Smith et al., 2020a, b).", &entries), [1, 2]);
        assert!(named("In 2020 Smith was here; see Table 2021 and Li et al., 2020.", &entries).is_empty());
    }

    #[test]
    fn a_list_the_text_does_not_cite_by_number_is_not_led_to() {
        // A paper that cites by author and year has numbered steps.
        let cited = read(&["Roots grow (Zhang et al., 2019). We (1) washed and (2) counted them."], 9);
        assert_eq!((cited.entries.len(), cited.places.len()), (9, 0));
        // The numbers the entries themselves stand under are none.
        let mut reader = Reader::default();
        reader.page(&page(&[(60., "Roots grow toward water [1, 2], as was seen [3-5] again and again")]));
        reader.page(&page(&(1..=5).map(|n| (40. + 12. * n as f32, ["[1] Namea, A. B. A study of roots and growth. Plant J. 11, 10-21 (2011).", "[2] Nameb, A. B. A study of roots and growth. Plant J. 21, 10-22 (2011).", "[3] Namec, A. B. A study of roots and growth. Plant J. 31, 10-23 (2011).", "[4] Named, A. B. A study of roots and growth. Plant J. 41, 10-24 (2011).", "[5] Namee, A. B. A study of roots and growth. Plant J. 51, 10-25 (2011)."][n - 1])).collect::<Vec<_>>()));
        assert_eq!(meant(&reader.cited()), [vec![1, 2], vec![3, 4, 5]]);
    }
}
