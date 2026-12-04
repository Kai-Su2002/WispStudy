//! A reference as a paper's own list writes it: the entry of the list a place in a page's text stands in
//! (`entry_at`), and the record that entry means (`find`). 全库查找 offers a place found in a reference list as
//! a paper to add; `tools::add_reference` takes it in with its open copy.
//!
//! The list is cut by rule, from the page's lines as `pdftext` gives them. A numbered list by its numbers:
//! one opens an entry when the number before it or the one after it stands near, so a line of an entry that
//! happens to begin with a number ("2 Diabetes and Prediabetes", "91. https://…") opens nothing. A list without
//! numbers by its authors: a line that begins with a family name and initials opens an entry once the entry
//! before it has said its year and ended. What comes of it is asked of Crossref by its words, and only a record
//! whose title the entry itself says is taken: the first hit of a search is not the work meant (the data set of a
//! paper comes before the paper), so the journal, the year and the first author the entry names choose among them.
//!
//! A paper's whole list is `list`: cut over its pages as one text, so an entry that runs over a page's end is one
//! entry. A paper whose file gives no list has the one its publisher handed to Crossref, when it did (`deposited`).

use crate::lookup::{self, Identifier};
use crate::model::{Paper, title_key};
use crate::retraction::bare_title;
use crate::sources::Fetch;
use crate::structure;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

/// An entry is never longer than this many lines of its page: what runs on is the page after the list.
const MOST_LINES: usize = 14;
/// How far apart, in lines, two numbers of a list open their entries and still follow each other.
const REACH: usize = 16;
/// An entry shorter than this, in characters, names no work.
const SHORTEST: usize = 40;
/// The words of an entry Crossref is asked with: its authors, title and journal fit, the addresses after them do not matter.
const ASKED: usize = 400;
/// The records Crossref is asked for.
const ROWS: usize = 5;
/// A title one word in ten of which the entry writes differently is still the entry's, when the year and the first author agree.
const ALIKE: f32 = 0.9;

/// `12.`, `[12]`, `(12)` or `12)` and the entry's first character; a bare `12` before a capital too.
static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\[(\d{1,3})\]|\((\d{1,3})\)|(\d{1,3})[.)]|(\d{1,3})\s)\s*(\S)").unwrap());
/// A family name (with its particles) and initials, as a list without numbers opens an entry: "Hao, Y.", "Shaw R,",
/// "van Oudenaarden, A.", "Li H. 2023". An accent may stand beside its letter, as some fonts give it: "Carre` re, S.", "Kalo´ , P.".
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(?:van|von|de|del|della|der|den|di|du|da|dos|la|le|el|al|ten|ter)\s+){0,2}\p{Lu}(?:[\p{L}'’\-]|[´`¨ˆ^˜¸ˇ˚€]\s?)+(?:\s+\p{Lu}(?:[\p{L}'’\-]|[´`¨ˆ^˜¸ˇ˚€]\s?)+){0,2}(?:,\s*\p{Lu}\.|\s+\p{Lu}{1,3}[,.]\s+[\p{Lu}\d(])").unwrap());
/// The particle a family name may open with.
static PARTICLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:van|von|de|del|della|der|den|di|du|da|dos|la|le|el|al|ten|ter)\s+(?:[a-z]+\s+)?\p{Lu}").unwrap());
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:1[89]|20)\d\d[a-z]?\b").unwrap());
/// What an entry has beside its year and a sentence has not: pages, a volume with its issue, an address, "et al.", a kind in brackets.
static PLACED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\s*[–−-]\s*\d|\d\s?\(\d|[;:,]\s?[A-Za-z]{0,4}\d|(?i:doi|https?:|\bet al\b|\bpress\b|\bpreprint\b|arxiv)|\bpp?\.\s?\d|\[[A-Z](?:/[A-Z]{2})?\]").unwrap());
/// A word broken at a line's end, as the joined lines show it: "sequenc- ing".
static BROKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{Ll})- (\p{Ll})").unwrap());

/// An entry of a paper's reference list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// The number it stands under; none in a list without numbers, or one that came from Crossref.
    pub number: Option<u32>,
    /// The page it begins on, from 1; 0 when it came from Crossref.
    pub page: usize,
    /// Its words on one line, its number left off, a word broken at a line's end made whole.
    pub text: String,
    /// The DOI it is known by: the one it writes, or the one Crossref gives for it. Empty when neither does.
    pub doi: String,
}

struct Line<'a> {
    /// Where the line starts in its page.
    at: usize,
    text: &'a str,
    /// A blank line stands before it.
    gap: bool,
}

fn lines(page: &str) -> Vec<Line<'_>> {
    let (mut out, mut at, mut gap) = (vec![], 0, false);
    for line in page.split('\n') {
        let text = line.trim();
        if text.is_empty() {
            gap = true;
        } else {
            out.push(Line { at: at + (line.len() - line.trim_start().len()), text, gap });
            gap = false;
        }
        at += line.len() + 1;
    }
    out
}

/// The number a line opens an entry with, and how many bytes of the line it takes.
fn label(line: &str) -> Option<(u32, usize)> {
    let found = LABEL.captures(line)?;
    let first = found.get(5)?;
    let c = first.as_str().chars().next()?;
    // The entry's own words follow: a name, a quotation, a year in brackets. Not the rest of a number or of an address.
    let bare = found.get(4).is_some();
    let opens = c.is_uppercase() || (!c.is_ascii() && c.is_alphabetic()) || (!bare && PARTICLE.is_match(&line[first.start()..])) || (!bare && matches!(c, '"' | '“' | '‘' | '\'' | '(' | '['));
    if !opens { return None }
    let number = (1..=4).find_map(|n| found.get(n))?.as_str().parse().ok()?;
    Some((number, first.start()))
}

fn has_year(lines: &[Line]) -> bool {
    lines.iter().any(|line| YEAR.is_match(line.text))
}

/// The words read as an entry of a reference list: long enough to name a work, with its year and where it stands.
pub fn reads_as_entry(text: &str) -> bool {
    text.chars().count() >= SHORTEST && YEAR.is_match(text) && PLACED.is_match(text)
}

/// The line may be an entry's last: it ends as a sentence, a page range or an address does, or is the one word an
/// address broken over two lines leaves ("020-0292-x").
fn ends_entry(line: &str) -> bool {
    line.ends_with(['.', ')', ']', '。']) || line.chars().last().is_some_and(|c| c.is_ascii_digit()) || line.contains("doi") || line.contains("http") || !line.contains(' ')
}

/// The blank line at `to` is the one a hanging indent leaves under an entry's first line: that line alone names no work.
fn hangs(lines: &[Line], from: usize, to: usize) -> bool {
    to == from + 1 && !reads_as_entry(lines[from].text)
}

/// Where an entry opened at `from` ends when nothing opens after it: at a blank line once it has said its year and
/// ended, else after `MOST_LINES`. `None` when it ran that long without ending: no entry.
fn closes(lines: &[Line], from: usize) -> Option<usize> {
    for to in from + 1..=lines.len().min(from + MOST_LINES) {
        if to == lines.len() { return Some(to) }
        if lines[to].gap && has_year(&lines[from..to]) && ends_entry(lines[to - 1].text) && !hangs(lines, from, to) { return Some(to) }
    }
    None
}

/// The entries of a numbered list, as line ranges.
fn numbered(lines: &[Line]) -> Vec<Range<usize>> {
    let labels: Vec<(usize, u32)> = lines.iter().enumerate().filter_map(|(i, line)| label(line.text).map(|(n, _)| (i, n))).collect();
    let follows = |&(i, n): &(usize, u32)| labels.iter().any(|&(j, m)| (j < i && i - j <= REACH && m + 1 == n) || (j > i && j - i <= REACH && m == n + 1));
    let opens: Vec<usize> = labels.iter().filter(|label| follows(label)).map(|&(i, _)| i).collect();
    opens
        .iter()
        .enumerate()
        .filter_map(|(k, &from)| match opens.get(k + 1) {
            Some(&next) if next - from <= MOST_LINES => Some(from..next),
            _ => closes(lines, from).map(|to| from..to),
        })
        .collect()
}

/// The entries of a list without numbers, as line ranges.
fn by_author(lines: &[Line]) -> Vec<Range<usize>> {
    let (mut out, mut open): (Vec<Range<usize>>, Option<usize>) = (vec![], None);
    for (i, line) in lines.iter().enumerate() {
        let starts = AUTHOR.is_match(line.text);
        let Some(from) = open else {
            if starts { open = Some(i) }
            continue;
        };
        // A name after a blank line opens the next entry however the one before it ended.
        let said = has_year(&lines[from..i]);
        let done = said && (ends_entry(lines[i - 1].text) || (starts && line.gap));
        if done && (starts || (line.gap && !hangs(lines, from, i))) {
            out.push(from..i);
            open = starts.then_some(i);
        } else if i - from >= MOST_LINES {
            // It ran on without ending: text that began like a name.
            open = starts.then_some(i);
        }
    }
    if let Some(from) = open && has_year(&lines[from..]) && lines.len() - from <= MOST_LINES { out.push(from..lines.len()) }
    // One entry alone is a sentence that names somebody; a list has its entries one after another.
    let beside = |n: usize| (n > 0 && out[n - 1].end == out[n].start) || out.get(n + 1).is_some_and(|next| next.start == out[n].end);
    (0..out.len()).filter(|&n| beside(n)).map(|n| out[n].clone()).collect()
}

/// The lines of an entry as one line, its number left off.
fn joined(lines: &[Line]) -> String {
    let mut out = String::new();
    for (n, line) in lines.iter().enumerate() {
        let text = if n == 0 { label(line.text).map_or(line.text, |(_, at)| &line.text[at..]) } else { line.text };
        for word in text.split_whitespace() {
            if !out.is_empty() { out.push(' ') }
            out.push_str(word);
        }
    }
    out
}

/// Every entry of the reference list on a page, in the page's order: where it stands in the page's text, and its words on one line.
pub fn entries(page: &str) -> Vec<(Range<usize>, String)> {
    numbered_entries(page).into_iter().map(|(_, range, text)| (range, text)).collect()
}

/// `entries`, each with the number it stands under in a numbered list (none in a list cut by its authors).
pub fn numbered_entries(page: &str) -> Vec<(Option<u32>, Range<usize>, String)> {
    let mut lines = lines(page);
    numbers_apart(&mut lines);
    let found = numbered(&lines);
    let by_number = found.len() >= 2;
    let found = if by_number { found } else { by_author(&lines) };
    kept(&lines, found)
        .into_iter()
        .map(|range| (label(lines[range.start].text).filter(|_| by_number).map(|(number, _)| number), lines[range.start].at..lines.get(range.end).map_or(page.len(), |line| line.at), joined(&lines[range])))
        .collect()
}

/// Of the line ranges cut, those that read as entries and stand beside another that does.
fn kept(lines: &[Line], found: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let reads: Vec<bool> = found.iter().map(|range| reads_as_entry(&joined(&lines[range.clone()]))).collect();
    // A list has its entries one after another: a numbered step of the methods that names a year has no such neighbour.
    let beside = |n: usize| (n > 0 && reads[n - 1]) || reads.get(n + 1) == Some(&true);
    // One right between two that read is an entry though it says no more than a year: a book, a thesis, a program.
    let between = |n: usize| n > 0 && reads[n - 1] && reads.get(n + 1) == Some(&true) && found[n - 1].end == found[n].start && found[n].end == found[n + 1].start && has_year(&lines[found[n].clone()]) && joined(&lines[found[n].clone()]).chars().count() >= SHORTEST;
    let keep: Vec<bool> = (0..found.len()).map(|n| (reads[n] && beside(n)) || between(n)).collect();
    found.into_iter().zip(keep).filter(|(_, keep)| *keep).map(|(range, _)| range).collect()
}

/// A line that is the heading of a reference list.
pub fn is_heading(line: &str) -> bool {
    let line = line.trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ' ' | '#')).trim_end_matches([':', '：', '.']).trim().to_lowercase();
    matches!(line.as_str(), "references" | "reference" | "literature cited" | "bibliography" | "references and notes" | "works cited" | "references cited" | "参考文献" | "引用文献")
}

/// Where the reference list of a paper begins: the page, from 0, and the place in its text.
pub fn begins(pages: &[String]) -> Option<(usize, usize)> {
    // A heading of the list is one after which entries are cut, on its page or the two after it. The first such, past the
    // paper's first pages: a supplement after the list may have a list of its own.
    let mut headings: Vec<(usize, usize)> = vec![];
    for (at, page) in pages.iter().enumerate().skip(pages.len() / 5) {
        let mut offset = 0;
        for line in page.split('\n') {
            if is_heading(line) { headings.push((at, offset)) }
            offset += line.len() + 1;
        }
    }
    let lists = |&(at, offset): &(usize, usize)| numbered_entries(&pages[at][offset.min(pages[at].len())..]).len() + pages.iter().skip(at + 1).take(2).map(|next| numbered_entries(next).len()).sum::<usize>() >= 3;
    // A list under no heading the page's text has (one set as a picture, or in spaced capitals): from the first
    // entry of the first page that is mostly entries.
    let unheaded = (1.min(pages.len())..pages.len()).find_map(|at| {
        let found = numbered_entries(&pages[at]);
        // Extended data and a supplement can be most of a file, so a numbered list may stand early in it.
        (found.len() >= 5 && (found[0].0.is_some() || at >= pages.len() / 5)).then(|| (at, found[0].1.start, found[0].0))
    });
    let headed = headings.into_iter().find(lists);
    // The heading may be of the list's second half (Nature puts the references of the methods after the methods,
    // under a heading of their own, and the paper's own list under none): a numbered list on an earlier page is the list.
    let place = match (headed, unheaded) {
        (Some(headed), Some((at, offset, Some(_)))) if at < headed.0 => (at, offset),
        (Some(headed), _) => headed,
        (None, Some((at, offset, _))) => (at, offset),
        (None, None) => return None,
    };
    Some((place.0, place.1.min(pages[place.0].len())))
}

/// How many numbers a numbered list may skip where an entry could not be cut, and still go on.
const SKIPPED: u32 = 8;

/// The places in `numbers` of the list's own numbers, in the order the list counts. A page's columns may stand in its
/// text in another order than they are read in, so the numbers are taken as the runs they come in, and each run
/// follows the one it goes on from. A list that begins again at 1 (a supplement's) goes on from nothing.
fn counting(numbers: &[u32]) -> Vec<usize> {
    let mut runs: Vec<Vec<usize>> = vec![];
    for (at, &number) in numbers.iter().enumerate() {
        // The number wanted stands a little further on, and nothing goes on from this one: it is a page's own, or a line
        // that happens to begin with a number.
        if let Some(&last) = runs.last().and_then(|run| run.last()) {
            let (wanted, next) = (numbers[last] + 1, &numbers[at + 1..]);
            if number != wanted && (number + 1 == wanted || next.first() != Some(&(number + 1))) && next.iter().take(3).any(|&next| next == wanted) { continue }
        }
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|&last| number == numbers[last] + 1) => run.push(at),
            _ => runs.push(vec![at]),
        }
    }
    // The list begins with the lowest number; of two that begin with it, the first.
    let Some(first) = (0..runs.len()).min_by_key(|&n| (numbers[runs[n][0]], n)) else { return vec![] };
    let mut out = runs.remove(first);
    while let Some(next) = out.last().and_then(|&last| {
        (0..runs.len()).filter(|&n| numbers[runs[n][0]] > numbers[last] && numbers[runs[n][0]] - numbers[last] <= SKIPPED).min_by_key(|&n| (numbers[runs[n][0]], n))
    }) {
        out.extend(runs.remove(next));
    }
    out
}

/// The line begins with the number `wanted`, set as a list's are.
fn numbered_so(line: &str, wanted: u32) -> bool {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\[(\d{1,3})\]|\((\d{1,3})\)|(\d{1,3})[.)])\s*[^\s\d.,)]|^(?:\[(\d{1,3})\]|(\d{1,3})\.)\s+\d").unwrap());
    NUMBER.captures(line).and_then(|found| (1..=5).find_map(|n| found.get(n))).is_some_and(|number| number.as_str().parse() == Ok(wanted))
}

/// The entries of a numbered list that stand between two that were cut, or before the first or after the last: a line
/// that begins with the very number wanted there opens its entry, whatever the entry says (a data set without a year,
/// a name that begins with a digit).
fn mended(lines: &[Line], found: Vec<(u32, Range<usize>)>) -> Vec<(u32, Range<usize>)> {
    let opens = |at: usize, wanted: u32| numbered_so(lines[at].text, wanted);
    let mut out: Vec<(u32, Range<usize>)> = vec![];
    let mut push = |entry: (u32, Range<usize>), next: Option<&(u32, Range<usize>)>| {
        // Up to the next entry when it stands after this one, else no further than this one was cut.
        let (mut number, mut from, end) = (entry.0, entry.1.start, entry.1.end);
        let until = next.filter(|next| next.1.start > from && next.1.start - from <= MOST_LINES * (next.0 - number) as usize).map_or(end, |next| next.1.start);
        while next.is_none_or(|next| number + 1 < next.0) {
            let Some(at) = (from + 1..until).find(|&at| opens(at, number + 1)) else { break };
            out.push((number, from..at));
            (number, from) = (number + 1, at);
        }
        out.push((number, from..if from == entry.1.start { end } else { until.min(from + MOST_LINES) }));
    };
    // What stands before the first entry: the numbers from 1 to it.
    if let Some((number, range)) = found.first() && *number > 1 && let Some(at) = (range.start.saturating_sub(MOST_LINES * *number as usize)..range.start).find(|&at| opens(at, 1)) { push((1, at..range.start), found.first()) }
    for (n, entry) in found.iter().enumerate() { push(entry.clone(), found.get(n + 1)) }
    out
}

/// The reference list of a paper, from its pages as `fulltext` gives them: its entries in the order they stand.
/// An entry the rules cannot cut is left out, not cut wrong (`missing` says which numbers of a numbered list).
pub fn list(pages: &[String]) -> Vec<Entry> {
    let Some(text) = Following::of(pages) else { return vec![] };
    let mut lines = lines(&text.text);
    let found = cut(&text, &mut lines);
    let lexicon = structure::lexicon(pages);
    let page = |line: usize| text.place(lines[line].at).0;
    // The last entry of a page has the page's foot after it, where that is no line that comes back on other pages: it
    // ended before, when it reads as whole there. One that goes on over the page's end has not, and an address set
    // apart is still its own.
    let ended = |n: usize, range: &Range<usize>| {
        let here = page(range.start);
        if page(range.end - 1) != here || found.get(n + 1).is_some_and(|(_, next)| page(next.start) == here) { return range.end }
        closes(&lines, range.start).filter(|&to| to < range.end && reads_as_entry(&joined(&lines[range.start..to])) && !["http", "doi", "10."].iter().any(|head| lines[to].text.to_lowercase().starts_with(head))).unwrap_or(range.end)
    };
    found
        .iter()
        .enumerate()
        .map(|(n, (number, range))| {
            let (number, range) = (*number, range.start..ended(n, range));
            let mut entry = String::new();
            for (n, line) in lines[range.clone()].iter().enumerate() {
                let words = if n == 0 { line.text[opening(line.text, number)..].trim_start() } else { line.text };
                if entry.is_empty() { entry.push_str(words) } else { structure::join_text(&mut entry, words, &lexicon) }
            }
            let words = entry.split_whitespace().collect::<Vec<_>>().join(" ");
            Entry { number, page: text.place(lines[range.start].at).0 + 1, doi: lookup::find_doi(&words).unwrap_or_default(), text: words }
        })
        .collect()
}

/// A paper's pages as they are read for what they say: without the entries of its reference list.
pub struct Body {
    /// As many as the paper has, each with a word where entries stood.
    pub pages: Vec<String>,
    /// How many entries were left out.
    pub left_out: usize,
}

/// The pages of a paper without its reference list, which is a fifth to a third of many: what a model is handed to
/// read the paper. Only lines known for an entry's go, so the heading, an entry the rules did not cut and everything
/// between stay. `list` has what was left out.
pub fn body(pages: &[String]) -> Body {
    let whole = || Body { pages: pages.to_vec(), left_out: 0 };
    let Some(text) = Following::of(pages) else { return whole() };
    let mut lines = lines(&text.text);
    let found = cut(&text, &mut lines);
    if found.is_empty() { return whole() }
    // The lines that go, by page and where they begin in it; and how many entries begin on each page.
    let (mut gone, mut begun) = (HashSet::new(), vec![0; pages.len()]);
    for (_, range) in &found {
        begun[text.place(lines[range.start].at).0] += 1;
        // An entry may have been cut as far as the next one opens: what follows after it has ended is no part of it.
        let end = closes(&lines, range.start).map_or(range.end, |to| to.min(range.end));
        for line in &lines[range.start..end] { gone.insert(text.place(line.at)); }
    }
    let read = pages.iter().enumerate().map(|(at, page)| {
        let (mut out, mut offset, mut said, mut after) = (String::with_capacity(page.len()), 0, false, false);
        for line in page.split('\n') {
            let goes = gone.contains(&(at, offset));
            offset += line.len() + 1;
            if goes && !said {
                out.push_str(&if begun[at] > 0 { format!("（此处略去参考文献 {} 条）\n", begun[at]) } else { "（此处略去参考文献）\n".to_string() });
                said = true;
            }
            // The blank lines between entries go with them, and their numbers where those have lines of their own.
            if goes || (after && (line.trim().is_empty() || ALONE.is_match(line.trim()))) {
                after = true;
                continue;
            }
            // What stood apart from the entry before it still does.
            if after { out.push('\n') }
            after = false;
            out.push_str(line);
            out.push('\n');
        }
        if said { out.trim_end().to_string() } else { page.clone() }
    }).collect();
    Body { pages: read, left_out: found.len() }
}

/// The pages of a paper from where its reference list begins, as one text, what each has at its head and foot left
/// out: an entry goes on over it.
struct Following {
    text: String,
    /// Where each line begins: in the text, and the page (from 0) and the place in it that it was taken from.
    from: Vec<(usize, usize, usize)>,
}

impl Following {
    fn of(pages: &[String]) -> Option<Following> {
        let (first, begin) = begins(pages)?;
        let furniture = structure::furniture(pages);
        let mut out = Following { text: String::new(), from: vec![] };
        for (at, page) in pages.iter().enumerate().skip(first) {
            let mut offset = if at == first { begin } else { 0 };
            for line in page[offset..].split('\n') {
                let (bare, here) = (line.trim(), offset);
                offset += line.len() + 1;
                let number = !bare.is_empty() && bare.len() <= 4 && bare.bytes().all(|b| b.is_ascii_digit());
                if number || (bare.chars().any(char::is_alphabetic) && furniture.contains(&structure::shape(bare))) { continue }
                out.from.push((out.text.len(), at, here));
                out.text.push_str(line);
                out.text.push('\n');
            }
        }
        Some(out)
    }

    /// The line a place of the text stands in: its page, from 0, and where it begins there.
    fn place(&self, at: usize) -> (usize, usize) {
        let line = self.from.partition_point(|(start, ..)| *start <= at).saturating_sub(1);
        self.from.get(line).map_or((0, 0), |&(_, page, offset)| (page, offset))
    }
}

/// The entries of the list in `lines`, those of `text`: each with its number and its lines. Numbers on lines of their
/// own are taken out of `lines`.
fn cut(text: &Following, lines: &mut Vec<Line>) -> Vec<(Option<u32>, Range<usize>)> {
    let beside = numbers_apart(lines);
    let lines = &*lines;
    let page_of = |line: usize| text.place(lines[line].at).0 + 1;
    let (by_number, by_author) = (kept(lines, numbered(lines)), kept(lines, by_author(lines)));
    // Steps and tables after a list without numbers are numbered too: the list is the way most entries are cut by.
    if by_number.len() >= by_author.len() {
        let numbers: Vec<u32> = by_number.iter().map(|range| label(lines[range.start].text).map_or(0, |(number, _)| number)).collect();
        let counted = counting(&numbers).into_iter().map(|at| (numbers[at], by_number[at].clone())).collect();
        let mut whole = mended(lines, counted);
        // The last ones may stand over the page's end with none beside them, among what closes the paper: the number
        // wanted, on that page or the next, opens one when it reads as an entry.
        while let Some((number, range)) = whole.last() {
            let (wanted, page) = (number + 1, page_of(range.start));
            let next = (range.start + 1..lines.len()).take_while(|&at| page_of(at) <= page + 1).filter(|&at| numbered_so(lines[at].text, wanted)).find_map(|at| closes(lines, at).map(|to| at..to).filter(|range| reads_as_entry(&joined(&lines[range.clone()]))));
            let Some(next) = next else { break };
            whole.push((wanted, next));
        }
        whole.into_iter().map(|(number, range)| (Some(number), range)).collect()
    } else {
        // Without numbers nothing says that a list goes on after pages of other things: it ends where a page has none of it.
        let mut last = text.from.first().map_or(1, |(_, page, _)| page + 1);
        // One cut in the middle of its authors ("…, M., and") is the rest of an entry whose own first name was not known for one.
        let whole = |range: &Range<usize>| range.start == 0 || !(lines[range.start - 1].text.ends_with([',', '&', ';']) || lines[range.start - 1].text.ends_with(" and"));
        let found: Vec<Range<usize>> = by_author.into_iter().filter(whole).take_while(|range| {
            let page = page_of(range.start);
            let goes_on = page <= last + 1;
            if goes_on { last = page }
            goes_on
        }).collect();
        // Numbers on lines of their own stand before their entries or after them, all the same way; they are the
        // entries' when they count on.
        let before = found.first().is_some_and(|range| beside.iter().any(|(line, _)| *line == range.start));
        let numbers: Vec<Option<u32>> = found.iter().map(|range| beside.iter().find(|(line, _)| if before { *line == range.start } else { *line > range.start && *line <= range.end }).map(|(_, number)| *number)).collect();
        let counts = numbers.iter().flatten().zip(numbers.iter().flatten().skip(1)).all(|(one, next)| one < next);
        found.into_iter().zip(numbers).map(|(range, number)| (number.filter(|_| counts), range)).collect()
    }
}

/// How much of an entry's first line its number takes, when it stands there.
fn opening(line: &str, number: Option<u32>) -> usize {
    let Some(number) = number else { return 0 };
    let bare = line.trim_start_matches(['[', '(']);
    let Some(rest) = bare.strip_prefix(&number.to_string()) else { return 0 };
    line.len() - rest.trim_start_matches(['.', ')', ']']).len()
}

/// A number that is all its line has: `12.`, `[12]`.
static ALONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\[(\d{1,3})\]|(\d{1,3})[.)])$").unwrap());

/// The numbers of a list that stand on lines of their own (a margin the page's text gives apart), taken out of the
/// lines: each with the place of the line that came after it. Fewer than a list has are left where they are.
fn numbers_apart(lines: &mut Vec<Line>) -> Vec<(usize, u32)> {
    let alone = |line: &Line| ALONE.captures(line.text).and_then(|found| found.get(1).or(found.get(2))).and_then(|number| number.as_str().parse::<u32>().ok());
    if lines.iter().filter(|line| alone(line).is_some()).count() < 5 { return vec![] }
    let (mut out, mut kept) = (vec![], Vec::with_capacity(lines.len()));
    let mut apart = false;
    for mut line in lines.drain(..) {
        match alone(&line) {
            Some(number) => out.push((kept.len(), number)),
            None => {
                // What the number stood between is apart without it too.
                line.gap |= apart;
                kept.push(line);
            }
        }
        apart = out.last().is_some_and(|(at, _)| *at == kept.len());
    }
    *lines = kept;
    out
}

/// The numbers a numbered list has and `list` did not cut, as far as its last entry.
pub fn missing(entries: &[Entry]) -> Vec<u32> {
    let numbers: Vec<u32> = entries.iter().filter_map(|entry| entry.number).collect();
    let Some(&last) = numbers.iter().max() else { return vec![] };
    (1..=last).filter(|number| !numbers.contains(number)).collect()
}

/// The reference list a publisher handed to Crossref with a paper, asked for by the paper's DOI: for a paper whose
/// file gives none. Empty when Crossref knows the paper and has no list of it.
pub fn deposited(doi: &str, fetch: Fetch) -> Result<Vec<Entry>, String> {
    let body = fetch(&lookup::crossref_url(doi)).map_err(|err| format!("查询 Crossref 失败：{err}"))?;
    let body: Value = serde_json::from_str(&body).map_err(|err| format!("Crossref：无法解析返回内容：{err}"))?;
    Ok(body["message"]["reference"].as_array().into_iter().flatten().filter_map(deposit).collect())
}

/// One entry as Crossref keeps it: the words the publisher printed, or its parts put in the order a list has them.
fn deposit(reference: &Value) -> Option<Entry> {
    let part = |key: &str| crate::model::strip_markup(reference[key].as_str().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
    let doi = crate::model::normalize_doi(&part("DOI"));
    let mut text = part("unstructured");
    if text.is_empty() {
        let title = [part("article-title"), part("volume-title"), part("series-title")].into_iter().find(|title| !title.is_empty()).unwrap_or_default();
        let placed = [part("volume"), part("first-page")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
        let journal = [part("journal-title"), placed].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        let year = Some(part("year")).filter(|year| !year.is_empty()).map(|year| format!("({year})")).unwrap_or_default();
        let head = [part("author"), year].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        text = [head, title, journal].into_iter().filter(|part| !part.is_empty()).map(|part| part.trim_end_matches('.').to_string()).collect::<Vec<_>>().join(". ");
    }
    if text.is_empty() { text = doi.clone() }
    (!text.is_empty()).then_some(Entry { number: None, page: 0, text, doi })
}

/// Which of `papers` each entry names, by its place in the list: the titles are made ready once for a whole list.
pub fn holding(entries: &[Entry], papers: &[Paper]) -> Vec<Option<String>> {
    let shelf = Shelf::of(papers);
    entries.iter().map(|entry| shelf.holds(entry)).collect()
}

/// A library's papers made ready to be known in the entries of many lists.
pub struct Shelf<'a> {
    titles: Vec<(&'a Paper, String)>,
    /// The titles by the characters they begin with: an entry is gone through once, however many papers there are.
    heads: HashMap<String, Vec<usize>>,
    dois: HashMap<String, usize>,
    /// The papers by their first author's family name.
    families: HashMap<String, Vec<usize>>,
}

/// The characters a title is looked up by: as many as the shortest title that tells a paper has.
const HEAD: usize = 8;

impl<'a> Shelf<'a> {
    pub fn of(papers: &'a [Paper]) -> Shelf<'a> {
        let titles: Vec<(&Paper, String)> = papers.iter().map(|paper| (paper, title_key(bare_title(&paper.title)))).collect();
        let (mut heads, mut dois, mut families): (HashMap<String, Vec<usize>>, HashMap<String, usize>, HashMap<String, Vec<usize>>) = Default::default();
        for (at, (paper, title)) in titles.iter().enumerate() {
            if long_enough(title) { heads.entry(title.chars().take(HEAD).collect()).or_default().push(at) }
            if !paper.doi.is_empty() { dois.insert(crate::model::normalize_doi(&paper.doi), at); }
            if let Some((family, _)) = crate::model::author_names(&paper.authors).into_iter().next() { families.entry(family.to_lowercase()).or_default().push(at) }
        }
        Shelf { titles, heads, dois, families }
    }

    /// The paper an entry names: by the DOI it writes, else the one whose title it says (the longest, when one title
    /// stands in another), else the one of its author and year whose title it says nearly (a letter the page lost), or which is all of its title.
    pub fn holds(&self, entry: &Entry) -> Option<String> {
        if let Some(at) = self.dois.get(&entry.doi).filter(|_| !entry.doi.is_empty()) { return Some(self.titles[*at].0.id.clone()) }
        let key = entry_key(&entry.text);
        let starts: Vec<usize> = key.char_indices().map(|(at, _)| at).chain(std::iter::once(key.len())).collect();
        let said = starts.windows(HEAD + 1).filter_map(|window| Some((window[0], self.heads.get(&key[window[0]..window[HEAD]])?))).flat_map(|(from, at)| at.iter().map(move |at| (from, *at)));
        if let Some((_, at)) = said.filter(|(from, at)| key[*from..].starts_with(self.titles[*at].1.as_str())).max_by_key(|(from, at)| (self.titles[*at].1.len(), std::cmp::Reverse(*from))) { return Some(self.titles[at].0.id.clone()) }
        let written = words(&asked(&entry.text));
        let of = written.iter().take(12).filter_map(|word| self.families.get(word)).flatten();
        let mut parted = None;
        of.filter_map(|at| {
            let paper = self.titles[*at].0;
            let title = words(bare_title(&paper.title));
            let year = paper.year.is_some_and(|year| (year - 1..=year + 1).any(|year| entry.text.contains(&year.to_string())));
            let like = match year {
                true if title.len() >= 6 => share(&title, &written),
                // A title too short to be looked for in a text ("Centromeres"): the whole of what stands between two stops.
                true => { let own = &self.titles[*at].1; if !own.is_empty() && parted.get_or_insert_with(|| crate::citegraph::parts(&entry.text).into_iter().map(title_key).collect::<Vec<_>>()).contains(own) { 1. } else { 0. } }
                false => 0.,
            };
            (like >= ALIKE).then_some((like, paper))
        }).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, paper)| paper.id.clone())
    }
}

/// The entry of a reference list the place `at` of a page's text stands in, on one line; `None` where the page does
/// not read as a reference list.
pub fn entry_at(page: &str, at: &Range<usize>) -> Option<String> {
    entries(page).into_iter().find(|(range, _)| range.contains(&at.start)).map(|(_, text)| text)
}

/// What Crossref is asked with: the entry's words, a word broken at a line's end made whole.
fn asked(entry: &str) -> String {
    BROKEN.replace_all(entry, "$1$2").chars().take(ASKED).collect()
}

/// An entry as titles are looked for in it: its letters and digits, a word broken at a line's end made whole.
fn entry_key(entry: &str) -> String {
    title_key(&BROKEN.replace_all(entry, "$1$2"))
}

/// A title (its `title_key`) long enough to be known by standing in an entry: "Plant roots" stands in many.
fn long_enough(title: &str) -> bool {
    title.chars().count() >= if title.chars().any(crate::structure::is_cjk) { 8 } else { 16 }
}

/// The paper of a library an entry names (`Shelf::holds`).
pub fn held(entry: &str, papers: &[Paper]) -> Option<Paper> {
    let id = Shelf::of(papers).holds(&Entry { text: entry.into(), doi: lookup::find_doi(entry).unwrap_or_default(), ..Default::default() })?;
    papers.iter().find(|paper| paper.id == id).cloned()
}

pub fn search_url(entry: &str) -> String {
    format!("https://api.crossref.org/works?rows={ROWS}&query.bibliographic={}", lookup::encode(&asked(entry)))
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// How much of a title's words the entry says in the title's order, 0 to 1.
fn share(title: &[String], entry: &[String]) -> f32 {
    if title.is_empty() { return 0. }
    let mut row = vec![0usize; entry.len() + 1];
    for word in title {
        let mut diagonal = 0;
        for (at, other) in entry.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if word == other { diagonal + 1 } else { above.max(row[at]) };
            diagonal = above;
        }
    }
    row[entry.len()] as f32 / title.len() as f32
}

/// How well a record of Crossref's answers an entry: `None` when the entry does not say its title. The first of the
/// pair is whether the title stands in the entry as it is; the second counts what else agrees.
fn weight(entry: &str, work: &Value, paper: &Paper) -> Option<(bool, u32)> {
    // What is filed beside a paper under the paper's own title.
    let kind = work["type"].as_str().unwrap_or("");
    if matches!(kind, "dataset" | "component" | "peer-review" | "grant" | "journal-issue") { return None }
    // A paper retracted since has `RETRACTED:` before its title now; the entry says the title it had.
    let (key, title) = (entry_key(entry), title_key(bare_title(&paper.title)));
    let lower = entry.to_lowercase();
    let year = paper.year.is_some_and(|year| entry.contains(&year.to_string()));
    let family = work["author"][0]["family"].as_str().map(str::to_lowercase).filter(|family| family.chars().count() >= 2);
    let author = family.is_some_and(|family| lower.contains(&family));
    let exact = long_enough(&title) && key.contains(&title);
    if !exact {
        let title = words(bare_title(&paper.title));
        if title.len() < 6 || !year || !author || share(&title, &words(&asked(entry))) < ALIKE { return None }
    }
    let named = |name: &str| {
        let name = title_key(name);
        name.chars().count() >= 4 && key.contains(&name)
    };
    let journal = named(&paper.journal) || work["short-container-title"].as_array().into_iter().flatten().filter_map(Value::as_str).any(named);
    Some((exact, u32::from(journal) * 2 + u32::from(year) + u32::from(author) + u32::from(kind == "journal-article")))
}

/// The record of Crossref's answer the entry means, with its DOI.
pub fn picked(entry: &str, body: &Value) -> Option<Paper> {
    let mut best: Option<((bool, u32), Paper)> = None;
    for work in body["message"]["items"].as_array().into_iter().flatten() {
        let Some(paper) = lookup::crossref_work(work).filter(|paper| !paper.doi.is_empty()) else { continue };
        let Some(weight) = weight(entry, work, &paper) else { continue };
        // Of two that answer as well, the one Crossref put first.
        if best.as_ref().is_none_or(|(held, _)| weight > *held) { best = Some((weight, paper)) }
    }
    best.map(|(_, paper)| paper)
}

/// The paper an entry of a reference list means: by the DOI it writes, when the record of that DOI has the title the
/// entry says, else by its words in Crossref. `Ok(None)` when no record's title is the entry's.
pub fn find(entry: &str, fetch: Fetch) -> Result<Option<Paper>, String> {
    // The record whole: Europe PMC adds the abstract and the PMID.
    Ok(known(entry, fetch)?.map(|paper| lookup::find(&Identifier::Doi(paper.doi.clone()), fetch).unwrap_or(paper)))
}

/// `find` without reading the record whole: the record as Crossref's search gives it, which is enough to say that
/// the work exists and how it is written (审稿 looks a whole list up, one request an entry).
pub fn known(entry: &str, fetch: Fetch) -> Result<Option<Paper>, String> {
    let key = entry_key(entry);
    let says = |paper: &Paper| {
        let title = title_key(bare_title(&paper.title));
        long_enough(&title) && key.contains(&title)
    };
    // A DOI the page prints in pieces ("10. 1038/ nbt. 3820") reads as another: its record has to be this entry's.
    if let Some(doi) = lookup::find_doi(entry) && let Ok(paper) = lookup::find(&Identifier::Doi(doi), fetch) && says(&paper) { return Ok(Some(paper)) }
    let body = fetch(&search_url(entry)).map_err(|err| format!("查询 Crossref 失败：{err}"))?;
    Ok(picked(entry, &serde_json::from_str(&body).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NUMBERED: &str = "tome profiling of plant cell types. Cell Rep. 2019;27(7):2241-2247 e2244.\n12. Liu Q, Liang Z, Feng D, Jiang SJ, Wang YF, Du ZY, Li RX, Hu GH, Zhang\n\nPX, Ma YF, et al. Transcriptional landscape of rice roots at the single-cell\nresolution. Mol Plant. 2021;14(3):384–94.\n13. Denyer T, Ma X, Klesen S, Scacchi E, Nieselt K, Timmermans MCP.\n\nSpatiotemporal developmental trajectories in the Arabidopsis root\nrevealed using high-throughput single-cell RNA sequenc-\ning. Dev Cell. 2019;48(6):840-852 e845.\n14. Jean-Baptiste K, McFaline-Figueroa JL, Alexandre CM, Dorrity MW,\n\nSaunders L, Bubb KL, et al. Dynamics of gene expression in single root cells of Arabidopsis thaliana.\n2 Plant Cell. 2019;31(5):993–1011.\n91. https://doi.org/10.1105/tpc.18.00785\n\nPublisher's Note\n\nSpringer Nature remains neutral with regard to jurisdictional claims.\n";

    const BY_AUTHOR: &str = "foundation model on single-cell transcriptomics. Nat. Methods 21 (8), 1481–1491.\ndoi: 10.1038/s41592-024-02305-7\n\nHao, Y., Stuart, T., Kowalski, M. H., Choudhary, S., Hoffman, P., Hartman, A., et al.\n(2024b). Dictionary learning for integrative, multimodal and scalable single-cell\nanalysis. Nat. Biotechnol. 42, 293–304. doi: 10.1038/s41587-023-01767-y\n\nHe, J., and Pryhuber, G. S. (2025). Merfish 2.0 chemistry for FFPE for multiple tissues.\ndoi: 10.17504/protocols.io.kqdg31287l25/v1\nHie, B. L., Kim, S., Rando, T. A., Bryson, B., and Berger, B. (2024). Scanorama:\nintegrating large and diverse single-cell transcriptomic datasets. Nat. Protoc. 19, 2283–\n2297. doi: 10.1038/s41596-024-00991-3\n\nGrün, D., and van Oudenaarden, A. (2015). Design and analysis of single-cell\nsequencing experiments. Cell 163, 799–810. doi: 10.1016/j.cell.2015.10.039\n";

    fn at(page: &str, words: &str) -> Range<usize> {
        let start = page.find(words).unwrap();
        start..start + words.len()
    }

    #[test]
    fn a_numbered_list_is_cut_by_its_numbers() {
        let all: Vec<String> = entries(NUMBERED).into_iter().map(|(_, text)| text).collect();
        assert_eq!(all.len(), 3);
        // The number is left off, the blank line a hanging indent leaves is no break, and the lines are one.
        assert_eq!(all[0], "Liu Q, Liang Z, Feng D, Jiang SJ, Wang YF, Du ZY, Li RX, Hu GH, Zhang PX, Ma YF, et al. Transcriptional landscape of rice roots at the single-cell resolution. Mol Plant. 2021;14(3):384–94.");
        assert!(all[1].starts_with("Denyer T,") && all[1].ends_with("840-852 e845."));
        // A line of an entry that begins with a number opens nothing, and the last entry ends where the list does.
        assert!(all[2].starts_with("Jean-Baptiste K,") && all[2].contains("2 Plant Cell. 2019") && all[2].ends_with("tpc.18.00785"));
        assert_eq!(entry_at(NUMBERED, &at(NUMBERED, "Arabidopsis root")).as_deref(), Some(all[1].as_str()));
        // The end of an entry the page began before this one, and what follows the list, are no entry.
        assert_eq!(entry_at(NUMBERED, &at(NUMBERED, "tome profiling")), None);
        assert_eq!(entry_at(NUMBERED, &at(NUMBERED, "jurisdictional")), None);
    }

    #[test]
    fn a_list_without_numbers_is_cut_by_its_authors() {
        let all: Vec<String> = entries(BY_AUTHOR).into_iter().map(|(_, text)| text).collect();
        assert_eq!(all.len(), 4, "{all:#?}");
        // A line of authors that ends in "al." is not the end: the entry has not said its year.
        assert!(all[0].starts_with("Hao, Y., Stuart, T.,") && all[0].ends_with("s41587-023-01767-y"));
        assert!(all[1].starts_with("He, J., and Pryhuber") && all[1].ends_with("/v1"));
        // No blank line between two entries: the name opens the next.
        assert!(all[2].starts_with("Hie, B. L.,") && all[2].ends_with("s41596-024-00991-3"));
        assert!(all[3].starts_with("Grün, D.,"));
        assert_eq!(entry_at(BY_AUTHOR, &at(BY_AUTHOR, "Scanorama")).as_deref(), Some(all[2].as_str()));
        assert_eq!(entry_at(BY_AUTHOR, &at(BY_AUTHOR, "foundation model")), None);
    }

    #[test]
    fn the_text_of_a_paper_is_no_list() {
        let body = "Results\n\nZhang, T. Q. and colleagues showed in 2019 that the root has more cell types than\nwere known. We collected 2000 cells from each of three plants and sequenced them.\n1. The cells were washed twice.\n2. The cells were counted and loaded.\n\nSmith, J. reported the same in 2020.\n";
        assert_eq!(entries(body), vec![]);
    }

    /// Pages of a paper with a list that begins on the second and runs over a page's end.
    fn paper(list: [&str; 2]) -> Vec<String> {
        let page = |n: usize, text: &str| format!("Journal of Roots | Volume 12\n{text}\n{n}\n");
        vec![page(1, "Introduction\nRoots grow toward water."), page(2, "Discussion\nThey do [1,3].\n\nReferences"), page(3, list[0]), page(4, list[1]), page(5, "Supplementary methods\nSeeds were sown on wet paper.")]
    }

    #[test]
    fn a_whole_list_is_cut_over_its_pages() {
        let pages = paper([
            "1. Liu Q, Liang Z, Feng D. Transcriptional landscape of rice roots at the single-cell\nresolution. Mol Plant. 2021;14(3):384–94.\n2. Denyer T, Ma X, Klesen S. Spatiotemporal developmental trajectories in the Arabidopsis root revealed using high-throughput single-cell RNA sequenc-",
            "ing. Dev Cell. 2019;48(6):840-852.\n3. 10x Genomics. Datasets of single cells, https://support.10xgenomics.com/datasets\n4. van der Maaten L, Hinton G. Visualizing data using t-SNE. J Mach Learn Res. 2008;9:2579–605. https://doi.org/10.5555/tsne.2008\n5. Shaw R, Tian X. Single-cell transcriptome analysis in plants. Mol Plant. 2021;14(1):115–26.\n6. Grün D, van Oudenaarden A. Design and analysis of single-cell sequencing experiments. Cell. 2015;163:799–810.",
        ]);
        let found = list(&pages);
        assert_eq!(found.iter().map(|entry| (entry.number, entry.page)).collect::<Vec<_>>(), [(Some(1), 3), (Some(2), 3), (Some(3), 4), (Some(4), 4), (Some(5), 4), (Some(6), 4)]);
        // Over the page's end the entry goes on, without the running head and the page's number, and its broken word is whole.
        assert!(found[1].text.ends_with("single-cell RNA sequencing. Dev Cell. 2019;48(6):840-852."), "{}", found[1].text);
        // One without a year opens by the number wanted there, and is not the end of the one before it.
        assert!(found[2].text.starts_with("10x Genomics. Datasets"), "{}", found[2].text);
        assert_eq!((found[3].doi.as_str(), missing(&found)), ("10.5555/tsne.2008", vec![]));
        // The last one stands alone on the next page, among what closes the paper; a section with that number is none.
        let mut closing = pages.clone();
        closing.push("Peer review information thanks the reviewers.\n\n7. Federico A, Monti S. hypeR: an R package for geneset enrichment\n\nworkflows. Bioinformatics. 2020;36:1307–8.\n\nAcknowledgements\n\nWe thank them.".to_string());
        let found = list(&closing);
        assert_eq!((found.len(), found[6].page, found[6].text.as_str()), (7, 6, "Federico A, Monti S. hypeR: an R package for geneset enrichment workflows. Bioinformatics. 2020;36:1307–8."));
        closing[5] = "7. Supplementary methods\n\nCells were kept as before.".to_string();
        assert_eq!(list(&closing).len(), 6);
        // Nothing but text: no list.
        assert_eq!(list(&pages[..2]), vec![]);
    }

    #[test]
    fn numbers_count_whatever_order_the_columns_come_in() {
        // The right column of a page before its left, as some files have it.
        let at = counting(&[1, 2, 3, 7, 8, 9, 4, 5, 6, 10]);
        assert_eq!(at, [0, 1, 2, 6, 7, 8, 3, 4, 5, 9]);
        // A page's own number among them, and a supplement's list that begins again.
        assert_eq!(counting(&[1, 2, 16, 3, 4, 4, 5, 1, 2, 3]), [0, 1, 3, 4, 6]);
        assert_eq!(missing(&[Entry { number: Some(2), ..Default::default() }, Entry { number: Some(4), ..Default::default() }]), [1, 3]);
    }

    #[test]
    fn a_list_without_numbers_is_whole_too() {
        // A hanging indent leaves a blank line under an entry's first line, which may already hold a year and a full stop.
        let pages = paper([
            "Carre` re, S., Verdenaud, M., and Gamas, P. (2019).\n\nLeGOO: an expertized knowledge database for the model\nlegume. Plant Cell Physiol. 61:203–211.\n\nFeraru, E., and Friml, J. (2008). PIN polar targeting. Plant Physiol.\n\n147:1553–1559.",
            "Hwang, I., Sheen, J., and Muller, B. (2012). Cytokinin signaling networks.\n\nAnnu. Rev. Plant Biol. 63:353–380.\n\nWu, S., O’Lexy, R., Xu, M. (2016). Symplastic signaling instructs cell division. Plant Cell 28:1–12.",
        ]);
        let found = list(&pages);
        assert_eq!(found.iter().map(|entry| entry.text.split(',').next().unwrap()).collect::<Vec<_>>(), ["Carre` re", "Feraru", "Hwang", "Wu"]);
        assert!(found[1].text.ends_with("Plant Physiol. 147:1553–1559.") && found.iter().all(|entry| entry.number.is_none()));
        // The numbers of a margin the text gives on lines of their own, under their entries.
        let pages = paper([
            "Koren S, Bao Z, Guarracino A. 2024. Gapless assembly of complete chromosomes. Genome Research 34:1919−30\n\n1.\n\nCheng H, Li H. 2021. Haplotype-resolved de novo assembly. Nature Methods 18:170−75\n\n2.\n\nLi H. 2023. Protein-to-genome alignment with miniprot. Bioinformatics 39:btad014\n\n3.\n\nHaas BJ, Salzberg SL. 2008. Automated eukaryotic gene structure annotation. Genome Biology 9:R7\n\n4.\n\nGremme G, Kurtz S. 2005. Engineering a software tool for gene structure prediction. Information 47:965−78\n\n5.",
            "Author contributions\nAll of them.",
        ]);
        assert_eq!(list(&pages).iter().map(|entry| entry.number).collect::<Vec<_>>(), [Some(1), Some(2), Some(3), Some(4), Some(5)]);
    }

    #[test]
    fn a_list_comes_from_crossref_by_the_papers_doi() {
        let fetch = |url: &str| {
            assert_eq!(url, "https://api.crossref.org/works/10.1000/roots");
            Ok(json!({"message": {"reference": [
                {"key": "r1", "unstructured": "Shaw R. <i>Single-cell</i> transcriptome analysis in plants. 2021.", "DOI": "10.1016/J.MOLP.2020.10.012"},
                {"key": "r2", "author": "Liu", "year": "2021", "article-title": "Transcriptional landscape of rice roots", "journal-title": "Mol. Plant", "volume": "14", "first-page": "384"},
                {"key": "r3"},
            ]}}).to_string())
        };
        let found = deposited("10.1000/roots", &fetch).unwrap();
        assert_eq!(found.iter().map(|entry| entry.text.as_str()).collect::<Vec<_>>(), ["Shaw R. Single-cell transcriptome analysis in plants. 2021.", "Liu (2021). Transcriptional landscape of rice roots. Mol. Plant 14, 384"]);
        assert_eq!((found[0].doi.as_str(), found[0].page, found[0].number), ("10.1016/j.molp.2020.10.012", 0, None));
        // Which of them the library has: by the DOI, or by the title the entry says.
        let paper = |id: &str, title: &str, doi: &str| Paper { id: id.into(), title: title.into(), doi: doi.into(), ..Default::default() };
        let papers = [paper("a", "Another title altogether here", "10.1016/j.molp.2020.10.012"), paper("b", "Transcriptional Landscape of Rice Roots", "")];
        assert_eq!(holding(&found, &papers), [Some("a".to_string()), Some("b".to_string())]);
        assert_eq!(deposited("10.1000/roots", &|_: &str| Ok(json!({"message": {}}).to_string())).unwrap(), vec![]);
    }

    const ENTRY: &str = "Marteau, V. et al. Single-cell integration and multi-modal profiling reveals phenotypes and spatial organization of neutrophils in col- orectal cancer. Cancer Cell 44, 149–165 (2026).";

    fn work(doi: &str, title: &str, kind: &str, journal: &str, year: i32, family: &str) -> Value {
        json!({"DOI": doi, "title": [title], "type": kind, "container-title": [journal], "published": {"date-parts": [[year, 1]]}, "author": [{"family": family, "given": "V."}]})
    }

    #[test]
    fn the_record_is_the_one_the_entry_names() {
        let title = "Single-cell integration and multi-modal profiling reveals phenotypes and spatial organization of neutrophils in colorectal cancer";
        // As Crossref answered on 2026-11-30: the data set of the paper first, under the paper's own title.
        let body = json!({"message": {"items": [
            work("10.6019/s-biad2208", title, "dataset", "BioStudies Database", 2025, "Kirchmair"),
            work("10.1101/2025.01.01.000001", title, "posted-content", "", 2025, "Marteau"),
            work("10.1016/j.ccell.2025.12.003", title, "journal-article", "Cancer Cell", 2026, "Marteau"),
            work("10.2139/ssrn.7163191", "Single-cell and spatial transcriptomic profiling reveals impaired tertiary lymphoid structure maturation", "posted-content", "", 2026, "Niu"),
        ]}});
        assert_eq!(picked(ENTRY, &body).unwrap().doi, "10.1016/j.ccell.2025.12.003");
        // Only the preprint is known: it is the work, said as a preprint.
        let body = json!({"message": {"items": [work("10.1101/2025.01.01.000001", title, "posted-content", "", 2025, "Marteau")]}});
        assert_eq!(picked(ENTRY, &body).unwrap().publication_status, "preprint");
        // A title the entry does not say is never taken, however near the top.
        let body = json!({"message": {"items": [work("10.2139/ssrn.7163191", "Single-cell and spatial transcriptomic profiling reveals impaired tertiary lymphoid structure maturation", "journal-article", "Cancer Cell", 2026, "Marteau")]}});
        assert!(picked(ENTRY, &body).is_none());
        // A word written another way, the year and the first author agreeing: still this entry's.
        let near = title.replace("reveals", "reveal");
        let body = json!({"message": {"items": [work("10.1016/j.ccell.2025.12.003", &near, "journal-article", "Cancer Cell", 2026, "Marteau")]}});
        assert!(picked(ENTRY, &body).is_some());
        let body = json!({"message": {"items": [work("10.1016/j.ccell.2025.12.003", &near, "journal-article", "Cancer Cell", 2019, "Marteau")]}});
        assert!(picked(ENTRY, &body).is_none());
        // Retracted since the entry was written: its title now begins with that, and it is still the work meant.
        let body = json!({"message": {"items": [work("10.1016/j.ccell.2025.12.003", &format!("RETRACTED: {title}"), "journal-article", "Cancer Cell", 2026, "Marteau")]}});
        assert_eq!(picked(ENTRY, &body).unwrap().notice, "retracted");
    }

    #[test]
    fn a_paper_the_library_holds_is_known_by_its_title_in_the_entry() {
        let paper = |id: &str, title: &str, doi: &str| Paper { id: id.into(), title: title.into(), doi: doi.into(), ..Default::default() };
        let papers = vec![
            paper("a", "Colorectal cancer", ""),
            paper("b", "Single-cell integration and multi-modal profiling reveals phenotypes and spatial organization of neutrophils in colorectal cancer", ""),
            paper("c", "Nextflow enables reproducible computational workflows", "10.1038/NBT.3820"),
        ];
        // The whole title, over a line's break; not the short one that stands in it.
        assert_eq!(held(ENTRY, &papers).unwrap().id, "b");
        // By the DOI the entry writes, whatever the title.
        assert_eq!(held("Di Tommaso P, et al. Nextflow enables reproducible computa- tional work. Nat Biotechnol. 2017;35(4):316–9. https://doi.org/10.1038/nbt.3820", &papers).unwrap().id, "c");
        // One retracted since has that before its title now.
        let entry = Entry { text: ENTRY.into(), ..Default::default() };
        assert_eq!(holding(&[entry], &[paper("d", &format!("RETRACTED: {}", papers[1].title), "")]), [Some("d".to_string())]);
        assert!(held("Durrett R. Probability: theory and examples. 5th ed. Cambridge: Cambridge University Press; 2019.", &papers).is_none());
        // A title of one word is told when the author, the year and the whole of it agree; a long one when a letter was lost.
        let by = |id: &str, title: &str, year: i32| Paper { authors: "Kursel, L. E.; Malik, H. S.".into(), year: Some(year), ..paper(id, title, "") };
        let papers = vec![by("e", "Centromeres", 2016), by("f", "Recurrent gene duplication leads to diverse repertoires of centromeric histones in Drosophila and close relatives", 2017)];
        assert_eq!(held("Kursel, L. E. & Malik, H. S. Centromeres. Curr. Biol. 26, R487–R490 (2016).", &papers).unwrap().id, "e");
        assert!(held("Kursel, L. E. & Malik, H. S. Centromeres and their drive. Curr. Biol. 26, R487–R490 (2016).", &papers).is_none());
        assert!(held("Malik, H. S. Centromeres. Curr. Biol. 26, R487–R490 (2009).", &papers).is_none());
        assert_eq!(held("Kursel, L. E. & Malik, H. S. Recurrent gene duplication leads to diverse repertoires of centromeric histnes in Drosophila and close relatives. Mol. Biol. Evol. 34, 1445 (2017).", &papers).unwrap().id, "f");
    }

    #[test]
    fn a_reference_is_looked_up_by_its_words() {
        let asked = std::cell::RefCell::new(vec![]);
        let fetch = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            if url.contains("query.bibliographic") {
                // The word broken at the line's end is asked whole.
                assert!(url.contains("in%20colorectal%20cancer"), "{url}");
                return Ok(json!({"message": {"items": [work("10.1016/j.ccell.2025.12.003", "Single-cell integration and multi-modal profiling reveals phenotypes and spatial organization of neutrophils in colorectal cancer", "journal-article", "Cancer Cell", 2026, "Marteau")]}}).to_string());
            }
            Err("HTTP 404".to_string())
        };
        // The search's record stands when the DOI's own cannot be had.
        let paper = find(ENTRY, &fetch).unwrap().unwrap();
        assert_eq!((paper.doi.as_str(), paper.journal.as_str(), paper.year), ("10.1016/j.ccell.2025.12.003", "Cancer Cell", Some(2026)));
        assert!(asked.borrow()[0].starts_with("https://api.crossref.org/works?rows=5&query.bibliographic=Marteau"));
        // Nothing alike: said, not guessed.
        assert_eq!(find(ENTRY, &|_: &str| Ok(json!({"message": {"items": []}}).to_string())).unwrap(), None);
        assert!(find(ENTRY, &|_: &str| Err("连接超时".to_string())).unwrap_err().contains("Crossref"));
    }
}
