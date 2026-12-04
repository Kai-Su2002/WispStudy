//! 引文图: which papers of a library cite which, and what they cite together that the library has not got. Every paper is
//! a node and an entry of its reference list that names another is an edge, from the one that cites to the one cited.
//!
//! - The lists are read once and kept (`Store::read_lists`): cut out of a paper's own text by `reflist`, nothing sent
//!   anywhere; where that gives none, the one its publisher handed to Crossref, when the person asks for it. A paper with
//!   neither cites nobody knows what (`Listed::Unknown`), which is not the same as citing nothing.
//! - Which paper of the library an entry names is worked out anew whenever the graph is built, since papers come and go.
//! - A work no library paper is, cited by `SHARED` of them or more, is a node as well. Lists write one work in many ways,
//!   so entries are put together by what they say: the first author, the year, the title (`Work`).
//! - `Graph::place` sets the nodes out by year, the older to the left, so every line goes back in time.
//! - Why one paper cites another is in its text: `passages` finds the sentences that do.

use crate::citeref::{self, Cited, Place, Reader, Selected};
use crate::mention::short_name;
use crate::model::{Paper, normalize_doi, title_key};
use crate::pdftext::{self, Mark};
use crate::reflist::{self, Entry};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use regex::Regex;
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

/// A work of no paper on show is a node when this many of them cite it.
pub const SHARED: usize = 2;
/// Raised when `reflist` cuts lists another way: those kept are read again.
const VERSION: i64 = 1;

pub(crate) const SCHEMA: &str = r#"
-- 引文图 (`citegraph`): the reference list of a paper as it was read. `source` is `pdf`, `crossref`, or empty where there was
-- none to be had; `read_of` the full text it was looked for in, so another one is read again; `asked` that Crossref was.
CREATE TABLE IF NOT EXISTS reference_lists (
    paper_id TEXT PRIMARY KEY NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    source TEXT NOT NULL DEFAULT '',
    read_of TEXT NOT NULL DEFAULT '',
    asked INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 0,
    entries TEXT NOT NULL DEFAULT '[]',
    read_at TEXT NOT NULL
);
"#;

/// Where what a paper cites is known from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Listed {
    /// Its own full text prints it.
    Pdf,
    /// Its publisher handed it to Crossref.
    Crossref,
    #[default]
    Unknown,
}

/// A paper's reference list as it is kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub listed: Listed,
    pub entries: Vec<Entry>,
    /// Crossref was asked for it: with `Listed::Unknown`, it has none.
    pub asked: bool,
}

impl Store {
    /// The reference lists kept, by paper.
    pub fn reference_lists(&self) -> Result<BTreeMap<String, List>> {
        let mut stmt = self.db.prepare("SELECT paper_id, source, asked, entries FROM reference_lists")?;
        let rows = stmt.query_map([], |r| {
            let listed = match r.get::<_, String>(1)?.as_str() { "pdf" => Listed::Pdf, "crossref" => Listed::Crossref, _ => Listed::Unknown };
            Ok((r.get::<_, String>(0)?, List { listed, asked: r.get(2)?, entries: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default() }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The full text of each paper that has one with words in it, and when it was read: what a list is kept by.
    fn texts_by_paper(&self) -> Result<HashMap<String, (String, String)>> {
        let mut stmt = self.db.prepare("SELECT r.paper_id, r.id, t.extracted_at FROM resources r JOIN fulltext_text t ON t.resource_id = r.id WHERE r.resource_type = 'fulltext' AND t.error = '' ORDER BY r.added_at, r.rowid")?;
        let mut out = HashMap::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
            let (paper, file, read) = row?;
            out.entry(paper).or_insert_with(|| (file.clone(), format!("{file} {read}")));
        }
        Ok(out)
    }

    /// Which of `papers` have a full text their list was not yet looked for in.
    pub fn lists_to_read(&self, papers: &[String]) -> Result<Vec<String>> {
        let texts = self.texts_by_paper()?;
        let mut stmt = self.db.prepare("SELECT paper_id, read_of FROM reference_lists WHERE version = ?1")?;
        let read: HashMap<String, String> = stmt.query_map([VERSION], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(papers.iter().filter(|id| texts.get(*id).is_some_and(|(_, of)| read.get(*id) != Some(of))).cloned().collect())
    }

    /// Cut the reference list out of each of `papers`' full text and keep it. `each` hears how many are done and stops the
    /// reading by answering `false`.
    pub fn read_lists(&mut self, papers: &[String], mut each: impl FnMut(usize) -> bool) -> Result<()> {
        let texts = self.texts_by_paper()?;
        for (n, id) in papers.iter().enumerate() {
            if !each(n) { break }
            let Some((file, of)) = texts.get(id) else { continue };
            let entries = match self.fulltext_pages(file)? { Some(Ok(pages)) => reflist::list(&pages), _ => vec![] };
            // Crossref's, asked for earlier, stands where the new text has none either.
            let source: Option<String> = self.db.query_row("SELECT source FROM reference_lists WHERE paper_id = ?1", [id], |r| r.get(0)).optional()?;
            if entries.is_empty() && source.as_deref() == Some("crossref") {
                self.db.execute("UPDATE reference_lists SET read_of = ?2, version = ?3 WHERE paper_id = ?1", params![id, of, VERSION])?;
                continue;
            }
            self.db.execute(
                "INSERT INTO reference_lists(paper_id, source, read_of, version, entries, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(paper_id) DO UPDATE SET source = excluded.source, read_of = excluded.read_of, version = excluded.version, entries = excluded.entries, read_at = excluded.read_at",
                params![id, if entries.is_empty() { "" } else { "pdf" }, of, VERSION, serde_json::to_string(&entries)?, now_iso()],
            )?;
        }
        Ok(())
    }

    /// Keep what Crossref answered for a paper's list; empty says it has none. A list the paper prints is left alone.
    pub fn save_deposited(&mut self, paper: &str, entries: &[Entry]) -> Result<()> {
        self.db.execute(
            "INSERT INTO reference_lists(paper_id, source, asked, version, entries, read_at) SELECT ?1, ?2, 1, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM papers WHERE id = ?1) \
             ON CONFLICT(paper_id) DO UPDATE SET source = excluded.source, asked = 1, entries = excluded.entries, read_at = excluded.read_at WHERE reference_lists.source <> 'pdf'",
            params![paper, if entries.is_empty() { "" } else { "crossref" }, VERSION, serde_json::to_string(entries)?, now_iso()],
        )?;
        Ok(())
    }
}

/// What an entry says of the work it names, as far as rules read it: enough to know the same work in another list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    /// The first author's family name; empty when the entry opens with none.
    pub family: String,
    pub year: Option<i32>,
    /// As the entry writes it; empty where it has none (a list that leaves titles out) or it could not be told.
    pub title: String,
    doi: String,
    /// The DOI is Crossref's own, not read off a page.
    sure: bool,
    /// The entry's letters and digits, and its title's.
    key: String,
    title_key: String,
    /// Its volume, its pages: what names a work in a list without titles.
    numbers: Vec<u32>,
}

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b((?:1[89]|20)\d\d)[a-z]?\b").unwrap());
/// The year where authors end with it: `Zhang, A. (2019). `, `Zhang A. 2019. `.
static DATED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\(\s*((?:1[89]|20)\d\d)[a-z]?(?:,[^)]{0,20})?\)|[.,;]\s((?:1[89]|20)\d\d)[a-z]?)\s*[.,:]?\s+").unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[“"]([^”"]{12,400})[”"]"#).unwrap());
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:https?://|www\.|doi:?\s|doi\.org)\S*").unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());
const PARTICLES: [&str; 16] = ["van", "von", "de", "del", "della", "der", "den", "di", "du", "da", "dos", "la", "le", "el", "al", "ten"];

/// A title is this long at least to tell a work by, in letters and digits: one written in Chinese needs fewer.
fn tells(key: &str) -> bool {
    key.chars().count() >= if key.chars().any(crate::structure::is_cjk) { 8 } else { 16 }
}

/// A title this long, in letters and digits, names a work without its author.
const ALONE: usize = 30;

impl Work {
    pub fn of(entry: &Entry) -> Work {
        let text = ADDRESS.replace_all(&entry.text, " ");
        let title = title_in(&text);
        let mut numbers: Vec<u32> = vec![];
        let years: Vec<i32> = YEAR.captures_iter(&text).filter_map(|found| found[1].parse().ok()).collect();
        // The year in brackets is the work's; a title may name others ("the 2003 heatwave").
        let bracketed = text.match_indices('(').find_map(|(at, _)| YEAR.captures(text.get(at + 1..).unwrap_or("")).filter(|found| found.get(0).is_some_and(|f| f.start() == 0)).and_then(|found| found[1].parse().ok()));
        let outside: Vec<i32> = YEAR.captures_iter(&text.replacen(title.as_str(), " ", usize::from(!title.is_empty()))).filter_map(|found| found[1].parse().ok()).collect();
        let year = bracketed.or(outside.first().copied()).or(years.first().copied());
        for found in NUMBER.find_iter(&text.replacen(title.as_str(), " ", usize::from(!title.is_empty()))) {
            if let Ok(number) = found.as_str().parse::<u32>() && Some(number as i32) != year && !numbers.contains(&number) { numbers.push(number) }
        }
        Work { family: family(&text), year, title_key: title_key(&title), title, doi: entry.doi.clone(), sure: entry.page == 0, key: title_key(&text), numbers }
    }

    /// Whether two entries name one work. A DOI the page broke at a line's end is the head of many (`10.1126/science.`), so
    /// one that is printed is taken at its word only beside the author's name; two that differ say nothing.
    pub fn same(&self, other: &Work) -> bool {
        if !self.doi.is_empty() && self.doi == other.doi && ((self.sure && other.sure) || fold(&self.family) == fold(&other.family)) { return true }
        let (Some(a), Some(b)) = (self.year, other.year) else { return tells(&self.title_key) && self.title_key == other.title_key };
        // A paper out online in one year and in print in the next is cited by either.
        if (a - b).abs() > 1 { return false }
        // A long title is the work's own, whatever became of the name before it (`Abdelall`, `Rong, S.` for `She, R.`).
        if self.title_key.chars().count() >= ALONE && self.title_key == other.title_key { return true }
        if fold(&self.family) != fold(&other.family) { return false }
        let says = |title: &Work, entry: &Work| tells(&title.title_key) && entry.key.contains(&title.title_key);
        if says(self, other) || says(other, self) { return true }
        // Without titles a work is its volume and its pages.
        let untitled = !tells(&self.title_key) || !tells(&other.title_key);
        untitled && a == b && !self.family.is_empty() && self.numbers.iter().filter(|number| other.numbers.contains(number)).count() >= 2 && self.numbers.iter().any(|number| *number >= 100 && other.numbers.contains(number))
    }

    /// As a node is named: the first author and the year.
    pub fn name(&self) -> String {
        match (self.family.is_empty(), self.year) {
            (false, Some(year)) => format!("{} {year}", self.family),
            (false, None) => self.family.clone(),
            (true, _) => cut(if self.title.is_empty() { &self.key } else { &self.title }, 18),
        }
    }
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most { return text.to_string() }
    text.chars().take(most).chain(std::iter::once('…')).collect()
}

/// What a name is compared by: its consonants, since lists and fonts each write an accented vowel their own way
/// (`Müller`, `Muller`, `Mu¨ller`). It stands beside a title or a page, never alone.
fn fold(name: &str) -> String {
    let plain: String = name.chars().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_lowercase()).filter(|c| !"aeiou".contains(*c)).collect();
    if plain.is_empty() { name.to_lowercase() } else { plain }
}

/// The family name an entry opens with, past the initials some lists put first, with no particle before it.
fn family(entry: &str) -> String {
    for word in entry.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | ':' | '、' | '(' | '&')).filter(|word| !word.is_empty()).take(8) {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        // `J.`, `J.-M.`, `JM`: initials. A name in Chinese is one word of two letters or more.
        let letters = bare.chars().filter(|c| c.is_alphabetic()).count();
        let initials = letters < 2 || (word.contains('.') && bare.split(['.', '-']).all(|part| part.chars().count() < 3)) || (letters < 3 && bare.chars().all(char::is_uppercase));
        if initials && !bare.chars().any(crate::structure::is_cjk) { continue }
        if PARTICLES.contains(&bare.to_lowercase().as_str()) { continue }
        return bare.to_string();
    }
    String::new()
}

/// The title an entry gives, guessed: what stands in quotation marks, else after a year the authors end with, else the
/// first part between full stops that reads as words and not as names. Empty when none does.
fn title_in(entry: &str) -> String {
    let tidy = |title: &str| title.trim().trim_end_matches(['.', ',', ';']).trim().to_string();
    if let Some(found) = QUOTED.captures(entry) { return tidy(&found[1]) }
    // Words written small, as a title's are and names, initials and journals' abbreviations are not.
    let small = |text: &str| text.split(|c: char| !c.is_alphabetic()).filter(|word| word.chars().count() >= 4 && word.chars().all(char::is_lowercase)).count();
    let cjk = |text: &str| text.chars().filter(|c| crate::structure::is_cjk(*c)).count();
    let reads = |text: &str| !text.trim_end_matches('.').ends_with("et al") && !text.contains("doi") && (small(text) >= 2 || (small(text) >= 1 && text.split_whitespace().count() >= 3) || cjk(text) >= 6);
    for found in DATED.captures_iter(entry) {
        let rest = &entry[found.get(0).map_or(0, |found| found.end())..];
        let first = parts(rest).into_iter().next().unwrap_or("");
        if reads(first) { return tidy(first) }
    }
    let all = parts(entry);
    let found = all.iter().find(|part| reads(part)).copied().or_else(|| {
        // Every Word of It Large: the first part of some words, none of them an initial.
        all.iter().skip(1).find(|part| { let words: Vec<&str> = part.split_whitespace().collect(); words.len() >= 3 && words.iter().filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() >= 4).count() >= 2 && !part.contains(',') && !part.chars().any(|c| c.is_ascii_digit()) }).copied()
    });
    let Some(mut title) = found else { return String::new() };
    // `K. Doe, Roots of rice`, `Li Q, Wang Y: Roots of rice`: the last names before it.
    if let Some((names, rest)) = title.split_once(": ") && small(names) == 0 && names.contains(' ') && reads(rest) { title = rest }
    while let Some((name, rest)) = title.split_once(", ") && small(name) == 0 && cjk(name) == 0 && name.split_whitespace().count() <= 4 && reads(rest) { title = rest }
    tidy(title)
}

/// An entry between its full stops and question marks, those after an initial or an abbreviation included.
pub(crate) fn parts(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut from = 0;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let next = text[end..].chars().next();
        let stops = matches!(c, '。' | '．' | '？') || (matches!(c, '.' | '?' | '!') && next.is_none_or(char::is_whitespace)) || (c == '.' && cjk_before(text, at));
        if !stops { continue }
        let part = text[from..end].trim();
        if !part.is_empty() { out.push(part) }
        from = end;
    }
    let rest = text[from..].trim();
    if !rest.is_empty() { out.push(rest) }
    out
}

fn cjk_before(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_some_and(crate::structure::is_cjk)
}

/// What a node is to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One of the papers the graph is of.
    Here,
    /// The library has it, the graph is not of it: the list on show leaves it out.
    Held,
    /// The library has not got it.
    Outside,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: Kind,
    /// The library's paper; empty for `Outside`.
    pub paper: String,
    /// For `Outside`, the entry that says most of it.
    pub entry: Entry,
    pub name: String,
    pub title: String,
    pub year: Option<i32>,
    pub listed: Listed,
    /// How many of the graph's papers cite it, and how many of the graph's nodes it cites.
    pub cited: usize,
    pub cites: usize,
}

/// One paper cites another.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// The entry of `from`'s list that names it.
    pub entry: Entry,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

/// The graph of `here` (by their ids, in their order), of a library's `papers`, with the lists read of them.
pub fn build(here: &[String], papers: &[Paper], lists: &BTreeMap<String, List>, english: bool) -> Graph {
    let by_id: HashMap<&str, &Paper> = papers.iter().map(|paper| (paper.id.as_str(), paper)).collect();
    let node = |paper: &Paper, kind: Kind| Node { kind, paper: paper.id.clone(), entry: Entry::default(), name: short_name(paper, english), title: paper.title.clone(), year: paper.year, listed: lists.get(&paper.id).map_or(Listed::Unknown, |list| list.listed), cited: 0, cites: 0 };
    let mut nodes: Vec<Node> = here.iter().filter_map(|id| by_id.get(id.as_str())).map(|paper| node(paper, Kind::Here)).collect();
    let mut at: HashMap<String, usize> = nodes.iter().enumerate().map(|(at, node)| (node.paper.clone(), at)).collect();
    let shelf = reflist::Shelf::of(papers);
    // What else is cited, by how many: the library's papers that are not `here`, and the works it has not got.
    let mut held: BTreeMap<String, Vec<(usize, Entry)>> = BTreeMap::new();
    let mut works: Vec<(Work, Vec<(usize, Entry)>)> = vec![];
    let mut near: HashMap<String, Vec<usize>> = HashMap::new();
    let mut edges: Vec<Edge> = vec![];
    for (from, node) in nodes.iter().enumerate() {
        let Some(list) = lists.get(&node.paper) else { continue };
        let mut had: HashSet<usize> = HashSet::new();
        for entry in &list.entries {
            if let Some(id) = shelf.holds(entry) {
                match at.get(&id) {
                    // Its own title may stand in its list: a correction, a file with two papers.
                    Some(to) if *to == from => {}
                    Some(to) => if had.insert(*to) { edges.push(Edge { from, to: *to, entry: entry.clone() }) },
                    None => { let by = held.entry(id).or_default(); if by.last().is_none_or(|(last, _)| *last != from) { by.push((from, entry.clone())) } }
                }
                continue;
            }
            let work = Work::of(entry);
            // Looked for among those of its first author, of its title and of its DOI.
            let keys = [fold(&work.family), if work.title_key.chars().count() >= ALONE { format!("={}", work.title_key) } else { String::new() }, work.doi.clone()];
            let known = keys.iter().filter(|key| !key.is_empty()).flat_map(|key| near.get(key).into_iter().flatten()).copied().find(|at| works[*at].0.same(&work));
            let place = known.unwrap_or_else(|| { works.push((work.clone(), vec![])); works.len() - 1 });
            for key in keys.into_iter().filter(|key| !key.is_empty()) { let places = near.entry(key).or_default(); if !places.contains(&place) { places.push(place) } }
            let (kept, by) = &mut works[place];
            if by.last().is_none_or(|(last, _)| *last != from) { by.push((from, entry.clone())) }
            // The entry that says most of the work stands for it: its title, else its DOI.
            if (kept.title.is_empty() && !work.title.is_empty()) || (kept.doi.is_empty() && !work.doi.is_empty() && !work.title.is_empty()) { *kept = Work { doi: if work.doi.is_empty() { kept.doi.clone() } else { work.doi.clone() }, ..work } }
        }
    }
    for (id, by) in held.into_iter().filter(|(_, by)| by.len() >= SHARED) {
        let Some(paper) = by_id.get(id.as_str()) else { continue };
        at.insert(id, nodes.len());
        edges.extend(by.into_iter().map(|(from, entry)| Edge { from, to: nodes.len(), entry }));
        nodes.push(node(paper, Kind::Held));
    }
    for (work, by) in works.into_iter().filter(|(_, by)| by.len() >= SHARED) {
        // As most of the lists have its title; the entry with that title says the work best, one with a DOI before others.
        let told: Vec<Work> = by.iter().map(|(_, entry)| Work::of(entry)).collect();
        let agreed = |work: &Work| if tells(&work.title_key) { told.iter().filter(|other| other.title_key == work.title_key).count() } else { 0 };
        let best = (0..told.len()).max_by_key(|at| (agreed(&told[*at]), by[*at].1.page == 0 && !by[*at].1.doi.is_empty(), !by[*at].1.doi.is_empty(), std::cmp::Reverse(*at))).unwrap_or(0);
        let (entry, title) = (by[best].1.clone(), if told[best].title.is_empty() { by[best].1.text.clone() } else { told[best].title.clone() });
        edges.extend(by.into_iter().map(|(from, entry)| Edge { from, to: nodes.len(), entry }));
        nodes.push(Node { kind: Kind::Outside, paper: String::new(), name: work.name(), title, year: work.year, entry, listed: Listed::Unknown, cited: 0, cites: 0 });
    }
    for edge in &edges {
        nodes[edge.from].cites += 1;
        nodes[edge.to].cited += 1;
    }
    Graph { nodes, edges }
}

/// Where a node stands when the graph is drawn at its own size: the middle of its dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub node: usize,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub spots: Vec<Spot>,
    /// The bands, the older first: the first and the last year of each, its left and its right. What has no year (`None`) is
    /// before them all when it is only cited, and after them when it cites.
    pub years: Vec<(Option<(i32, i32)>, f32, f32)>,
    pub width: f32,
    pub height: f32,
}

/// A column of dots with their names at their right, and how close two dots stand one over the other.
const COLUMN: f32 = 118.;
const ROW: f32 = 25.;
/// Years that follow one another share a band as long as it holds no more than this and nothing in it cites another.
const SHARES: usize = 12;
/// The smallest and the largest dot.
const DOT: (f32, f32) = (4.5, 15.);
/// The most dots one over the other before a year takes another column.
const TALL: usize = 16;
/// The most nodes the shortest ways are followed from.
const STARTS: usize = 1500;
/// How often the dots are drawn to what they are tied to.
const ROUNDS: usize = 40;

impl Graph {
    /// The edges that leave a node and those that come to it, by their places.
    pub fn around(&self, node: usize) -> (Vec<usize>, Vec<usize>) {
        let of = |end: fn(&Edge) -> usize| (0..self.edges.len()).filter(|at| end(&self.edges[*at]) == node).collect();
        (of(|edge| edge.from), of(|edge| edge.to))
    }

    /// The papers the graph is of that nothing ties to another of its nodes, by their places.
    pub fn alone(&self) -> Vec<usize> {
        self.here().filter(|at| self.nodes[*at].cited + self.nodes[*at].cites == 0).collect()
    }

    /// Those whose list is not known.
    pub fn unknown(&self) -> Vec<usize> {
        self.here().filter(|at| self.nodes[*at].listed == Listed::Unknown).collect()
    }

    fn here(&self) -> impl Iterator<Item = usize> {
        (0..self.nodes.len()).filter(|at| self.nodes[*at].kind == Kind::Here)
    }

    /// The library's papers most cited here, the most first; those one paper cites alone are no centre of anything.
    pub fn core(&self) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.nodes.len()).filter(|at| self.nodes[*at].kind != Kind::Outside && self.nodes[*at].cited >= 2).collect();
        out.sort_by_key(|at| (std::cmp::Reverse(self.nodes[*at].cited), self.nodes[*at].year, *at));
        out
    }

    /// The works the library has not got, the most cited first.
    pub fn missing(&self) -> Vec<usize> {
        let mut out: Vec<usize> = (0..self.nodes.len()).filter(|at| self.nodes[*at].kind == Kind::Outside).collect();
        out.sort_by_key(|at| (std::cmp::Reverse(self.nodes[*at].cited), std::cmp::Reverse(self.nodes[*at].year), *at));
        out
    }

    /// For each node, how many of the shortest ways between two others go over it, whichever way the citations point:
    /// what holds parts of the graph together has many. Of a large graph the ways from some nodes stand for all.
    fn between(&self) -> Vec<f32> {
        let count = self.nodes.len();
        let mut ties: Vec<Vec<usize>> = vec![vec![]; count];
        for edge in &self.edges { ties[edge.from].push(edge.to); ties[edge.to].push(edge.from) }
        let mut out = vec![0f32; count];
        let every = count.div_ceil(STARTS).max(1);
        for start in (0..count).step_by(every) {
            let (mut ways, mut far, mut before, mut order) = (vec![0f64; count], vec![usize::MAX; count], vec![vec![]; count], vec![]);
            (ways[start], far[start]) = (1., 0);
            let mut queue = std::collections::VecDeque::from([start]);
            while let Some(at) = queue.pop_front() {
                order.push(at);
                for &to in &ties[at] {
                    if far[to] == usize::MAX { far[to] = far[at] + 1; queue.push_back(to) }
                    if far[to] == far[at] + 1 { ways[to] += ways[at]; before[to].push(at) }
                }
            }
            let mut owed = vec![0f64; count];
            for &at in order.iter().rev() {
                for &from in &before[at] { owed[from] += ways[from] / ways[at] * (1. + owed[at]) }
                if at != start { out[at] += owed[at] as f32 * every as f32 / 2. }
            }
        }
        out
    }

    /// The library's papers that join what is otherwise far apart, the one that joins most first: those over which a good
    /// part of the ways between two others go. A graph all of whose papers are tied to one another has none.
    pub fn bridges(&self) -> Vec<usize> {
        let tied = self.nodes.iter().filter(|node| node.cited + node.cites > 0).count();
        if tied < 6 { return vec![] }
        let between = self.between();
        let pairs = ((tied - 1) * (tied - 2) / 2) as f32;
        let mut out: Vec<usize> = (0..self.nodes.len()).filter(|at| self.nodes[*at].kind != Kind::Outside && between[*at] / pairs >= 0.1 && self.nodes[*at].cited + self.nodes[*at].cites >= 3).collect();
        out.sort_by(|a, b| between[*b].total_cmp(&between[*a]).then(a.cmp(b)));
        out
    }

    /// The nodes to draw, `most` of them at the most, those with the most ties first; of `outside` only when asked for.
    /// What is left with no tie among them is left out: it is a name in a list and says nothing on the graph.
    pub fn chosen(&self, most: usize, outside: bool) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.nodes.len()).filter(|at| (outside || self.nodes[*at].kind != Kind::Outside) && self.nodes[*at].cited + self.nodes[*at].cites > 0).collect();
        // Of as many ties, the person's own papers.
        order.sort_by_key(|at| (std::cmp::Reverse(self.nodes[*at].cited + self.nodes[*at].cites), self.nodes[*at].kind == Kind::Outside, *at));
        order.truncate(most);
        loop {
            let kept: HashSet<usize> = order.iter().copied().collect();
            let tied: HashSet<usize> = self.edges.iter().filter(|edge| kept.contains(&edge.from) && kept.contains(&edge.to)).flat_map(|edge| [edge.from, edge.to]).collect();
            if tied.len() == order.len() { break }
            order.retain(|at| tied.contains(at));
        }
        order.sort_unstable();
        order
    }

    /// The nodes `chosen` set out: a band for each year, or for some of few papers, the older to the left, and in it each
    /// as near as it can be to what it cites and what cites it.
    pub fn place(&self, chosen: &[usize]) -> Layout {
        if chosen.is_empty() { return Layout::default() }
        let most = chosen.iter().map(|at| self.nodes[*at].cited).max().unwrap_or(0).max(1) as f32;
        let radius = |at: usize| DOT.0 + (DOT.1 - DOT.0) * (self.nodes[at].cited as f32 / most).sqrt();
        let mut by_year: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for at in chosen { by_year.entry(self.nodes[*at].year.unwrap_or(if self.nodes[*at].cites > 0 { i32::MAX } else { i32::MIN })).or_default().push(*at) }
        let mut bands: Vec<(Option<(i32, i32)>, Vec<usize>)> = vec![];
        for (year, nodes) in by_year {
            let year = Some(year).filter(|year| *year > i32::MIN && *year < i32::MAX);
            if let (Some(year), Some((Some((_, last)), held))) = (year, bands.last_mut()) && held.len() + nodes.len() <= SHARES {
                let tied = self.edges.iter().any(|edge| (held.contains(&edge.from) && nodes.contains(&edge.to)) || (nodes.contains(&edge.from) && held.contains(&edge.to)));
                if !tied {
                    *last = year;
                    held.extend(nodes);
                    continue;
                }
            }
            bands.push((year.map(|year| (year, year)), nodes));
        }
        // Columns, each with its nodes.
        let (mut columns, mut years): (Vec<Vec<usize>>, Vec<(Option<(i32, i32)>, f32, f32)>) = (vec![], vec![]);
        for (band, nodes) in bands {
            let from = columns.len();
            let wide = nodes.len().div_ceil(TALL);
            for n in 0..wide { columns.push(nodes.iter().copied().skip(n).step_by(wide).collect()) }
            years.push((band, from as f32 * COLUMN, columns.len() as f32 * COLUMN));
        }
        let place: HashMap<usize, usize> = chosen.iter().enumerate().map(|(n, at)| (*at, n)).collect();
        let mut ties: Vec<Vec<usize>> = vec![vec![]; chosen.len()];
        for edge in &self.edges {
            if let (Some(a), Some(b)) = (place.get(&edge.from), place.get(&edge.to)) { ties[*a].push(*b); ties[*b].push(*a) }
        }
        let mut y = vec![0f32; chosen.len()];
        for column in &columns { for (n, at) in column.iter().enumerate() { y[place[at]] = (n as f32 - (column.len() as f32 - 1.) / 2.) * ROW } }
        let mut order: Vec<Vec<usize>> = columns.iter().map(|column| column.iter().map(|at| place[at]).collect()).collect();
        let apart = |a: usize, b: usize| (radius(chosen[a]) + radius(chosen[b]) + 6.).max(ROW);
        for round in 0..ROUNDS {
            // Forth and back over the years, so what one column gives way reaches the last.
            let turn: Vec<usize> = if round % 2 == 0 { (0..order.len()).collect() } else { (0..order.len()).rev().collect() };
            for column in turn {
                let nodes = &mut order[column];
                let mut wanted: Vec<(usize, f32)> = nodes.iter().map(|at| {
                    let ties = &ties[*at];
                    // Drawn to what it is tied to, and a little to the middle, so parts with no tie to each other do not drift off.
                    let mean = if ties.is_empty() { y[*at] } else { ties.iter().map(|to| y[*to]).sum::<f32>() / ties.len() as f32 };
                    (*at, (y[*at] * 0.35 + mean * 0.65) * 0.97)
                }).collect();
                wanted.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                // Each is pushed down by the one over it, then all of them are moved back by what that cost on the whole.
                let before: f32 = wanted.iter().map(|(_, y)| y).sum();
                for n in 1..wanted.len() { wanted[n].1 = wanted[n].1.max(wanted[n - 1].1 + apart(wanted[n - 1].0, wanted[n].0)) }
                let moved = (wanted.iter().map(|(_, y)| y).sum::<f32>() - before) / wanted.len().max(1) as f32;
                for (at, to) in &wanted { y[*at] = to - moved }
                *nodes = wanted.into_iter().map(|(at, _)| at).collect();
            }
        }
        let least = (0..chosen.len()).map(|at| y[at] - radius(chosen[at])).fold(f32::MAX, f32::min);
        let mut spots = vec![];
        for (column, nodes) in order.iter().enumerate() {
            for at in nodes { spots.push(Spot { node: chosen[*at], x: column as f32 * COLUMN + DOT.1 + 4., y: y[*at] - least, radius: radius(chosen[*at]) }) }
        }
        let height = spots.iter().map(|spot| spot.y + spot.radius).fold(0., f32::max);
        Layout { spots, years, width: columns.len() as f32 * COLUMN, height }
    }

    /// The graph in words, for a model: `named` says how a paper of the library is named to it.
    pub fn record(&self, named: impl Fn(&Node) -> String) -> String {
        const MOST: usize = 200;
        let called = |at: usize| { let node = &self.nodes[at]; if node.kind == Kind::Outside { node.name.clone() } else { named(node) } };
        let year = |node: &Node| node.year.map_or("年份不明".to_string(), |year| year.to_string());
        let mut papers: Vec<usize> = (0..self.nodes.len()).filter(|at| self.nodes[*at].kind != Kind::Outside).collect();
        papers.sort_by_key(|at| (self.nodes[*at].year, *at));
        let inner = self.edges.iter().filter(|edge| self.nodes[edge.to].kind != Kind::Outside).count();
        let mut out = format!("引文图：{} 篇文献之间的 {inner} 条引用关系，从各篇的参考文献表里读出来的。「被引」只数这批文献里有几篇引用它。\n\n## 文献，按年份\n", papers.len());
        for at in papers.iter().take(MOST) {
            let node = &self.nodes[*at];
            let mut notes = vec![format!("被引 {}", node.cited)];
            if node.listed == Listed::Unknown && node.kind == Kind::Here { notes.push("引用了什么不清楚".into()) }
            if node.kind == Kind::Held { notes.push("在文献库里，不在当前列表".into()) }
            out.push_str(&format!("- {} {} {}（{}）\n", year(node), called(*at), node.title, notes.join("，")));
        }
        if papers.len() > MOST { out.push_str(&format!("（另有 {} 篇没有列出）\n", papers.len() - MOST)) }
        out.push_str("\n## 谁引用了谁\n");
        for at in papers.iter().take(MOST) {
            let cites: Vec<String> = self.edges.iter().filter(|edge| edge.from == *at && self.nodes[edge.to].kind != Kind::Outside).map(|edge| called(edge.to)).collect();
            if !cites.is_empty() { out.push_str(&format!("- {} 引用了 {}\n", called(*at), cites.join("、"))) }
        }
        let missing = self.missing();
        if !missing.is_empty() {
            out.push_str("\n## 文献库里没有、但被其中至少两篇引用的\n");
            for at in missing.iter().take(40) {
                let by: Vec<String> = self.edges.iter().filter(|edge| edge.to == *at).map(|edge| called(edge.from)).collect();
                out.push_str(&format!("- {} {}（被 {} 篇引用：{}）\n", self.nodes[*at].name, cut(&self.nodes[*at].title, 200), by.len(), by.join("、")));
            }
            if missing.len() > 40 { out.push_str(&format!("（另有 {} 篇没有列出）\n", missing.len() - 40)) }
        }
        out
    }
}

/// A sentence of a paper that cites the work asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// From 1.
    pub page: usize,
    /// The sentence and all it cites, as a selection of it would be read (`citecheck`).
    pub selected: Selected,
}

/// The most sentences shown of one paper citing another.
const PASSAGES: usize = 24;

/// The sentences of a file that cite `entry`, and the file's own list. `None` when it cannot be read.
pub fn passages(data: Vec<u8>, entry: &Entry) -> Option<(Vec<Passage>, Cited)> {
    let pages = pdftext::file_marks(data)?;
    let mut reader = Reader::default();
    for marks in &pages { reader.page(marks) }
    let cited = reader.cited();
    // The list was cut out of the text as it is kept; here out of the glyphs, which may part a line elsewhere.
    let key = title_key(&entry.text);
    let Some(at) = cited.entries.iter().position(|own| own.text == entry.text).or_else(|| entry.number.and_then(|number| cited.entry(number))).or_else(|| {
        let work = Work::of(entry);
        cited.entries.iter().position(|own| title_key(&own.text) == key || Work::of(own).same(&work))
    }) else { return Some((vec![], cited)) };
    let mut out: Vec<Passage> = vec![];
    let keep = |out: &mut Vec<Passage>, page: usize, selected: Selected| if !out.iter().any(|had| had.page == page && had.selected.text == selected.text) { out.push(Passage { page, selected }) };
    match cited.entries[at].number.filter(|_| !cited.places.is_empty()) {
        Some(number) => for place in cited.places.iter().filter(|place| place.numbers.contains(&number)) {
            let marks = &pages[place.page];
            let runs = sentence_at(marks, place, &cited.places);
            if let Some(selected) = cited.selected(&[(place.page, marks, runs)]) { keep(&mut out, place.page + 1, selected) }
        },
        None => {
            let texts: Vec<String> = pages.iter().map(|marks| pdftext::page_text(marks)).collect();
            let family = Work::of(&cited.entries[at]).family;
            for (page, text) in reflist::body(&texts).pages.iter().enumerate() {
                for sentence in crate::structure::split_sentences(&text.split("\n\n").map(|part| part.lines().map(str::trim).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n\n")) {
                    if family.is_empty() || !sentence.contains(&family) { continue }
                    let all = citeref::named(&sentence, &cited.entries);
                    if all.contains(&at) { keep(&mut out, page + 1, Selected { text: sentence, cited: all.into_iter().map(|at| (cited.entries[at].number, Some(at))).collect() }) }
                }
            }
        }
    }
    out.truncate(PASSAGES);
    Some((out, cited))
}

/// The glyphs of the sentence a citation stands in, as runs of its page. A raised number after the full stop belongs to
/// the sentence it closes.
fn sentence_at(marks: &[Mark], place: &Place, places: &[Place]) -> Vec<Range<usize>> {
    let within = |mark: &Mark, b: &[f32; 4], slack: f32| { let [x0, y0, x1, y1] = pdftext::mark_box(mark); let (x, y) = ((x0 + x1) / 2., (y0 + y1) / 2.); x >= b[0] - slack && x <= b[2] + slack && y >= b[1] - slack && y <= b[3] + slack };
    let Some(first) = marks.iter().position(|mark| !mark.text.trim().is_empty() && place.boxes.iter().any(|b| within(mark, b, 0.))) else { return vec![] };
    // The paragraph it stands in, the smallest there is: the rest of the page is another's.
    let paragraph = pdftext::page_paragraphs(marks).into_iter().map(|paragraph| paragraph.rect).filter(|rect| within(&marks[first], rect, 3.)).min_by(|a, b| ((a[2] - a[0]) * (a[3] - a[1])).total_cmp(&((b[2] - b[0]) * (b[3] - b[1]))));
    let raised: Vec<[f32; 4]> = places.iter().filter(|other| other.page == place.page).flat_map(|other| other.boxes.clone()).collect();
    let mut text = String::new();
    // Where each glyph taken stands in the text.
    let mut taken: Vec<(usize, usize)> = vec![];
    let (mut last, mut here): (Option<usize>, usize) = (None, 0);
    for (at, mark) in marks.iter().enumerate() {
        if paragraph.is_some_and(|rect| !within(mark, &rect, 3.)) && !place.boxes.iter().any(|b| within(mark, b, 0.)) { continue }
        if at == first { here = text.len() }
        // What cites is no part of how the sentence reads: `soil.5 They` ends at the stop.
        let cites = raised.iter().any(|b| within(mark, b, 0.)) && mark.text.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '–' | '-' | '−' | '‐') || c.is_whitespace());
        if let Some(before) = last.map(|last| &marks[last]) {
            let broken = pdftext::starts_line(before, mark) && !before.text.ends_with('-');
            if !cites && (broken || pdftext::spaced(before, mark)) && !text.ends_with(' ') { text.push(' ') }
        }
        taken.push((at, text.len()));
        if cites { continue }
        last = Some(at);
        text.push_str(&mark.text);
    }
    let found = crate::citefind::whole_sentences(&text).into_iter().rfind(|range| range.start <= here).unwrap_or(0..text.len());
    let mut runs: Vec<Range<usize>> = vec![];
    for (at, stands) in taken {
        // A glyph that cites stands between two of the text: with the one before it.
        let cites = raised.iter().any(|b| within(&marks[at], b, 0.));
        let inside = if cites && !found.contains(&stands) { stands > found.start && stands <= found.end + 1 } else { found.contains(&stands) };
        if !inside { continue }
        match runs.last_mut() { Some(run) if run.end == at => run.end = at + 1, _ => runs.push(at..at + 1) }
    }
    runs
}

/// The DOI a paper's publisher may have handed its list to Crossref under.
pub fn askable(paper: &Paper, list: Option<&List>) -> bool {
    !normalize_doi(&paper.doi).is_empty() && list.is_none_or(|list| list.listed == Listed::Unknown && !list.asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Entry {
        Entry { page: 1, text: text.into(), ..Default::default() }
    }

    fn work(text: &str) -> Work {
        Work::of(&entry(text))
    }

    #[test]
    fn an_entry_says_who_when_and_what() {
        let of = |text: &str| { let work = work(text); (work.family.clone(), work.year, work.title.clone()) };
        let said = |family: &str, year: i32, title: &str| (family.to_string(), Some(year), title.to_string());
        assert_eq!(of("Shaw, R. & Tian, X. A root atlas of rice. Mol. Plant 14, 384–394 (2021)."), said("Shaw", 2021, "A root atlas of rice"));
        assert_eq!(of("van der Maaten, L., and Hinton, G. (2008). Visualizing data using t-SNE. J. Mach. Learn. Res. 9, 2579–2605."), said("Maaten", 2008, "Visualizing data using t-SNE"));
        assert_eq!(of("J.-M. Dupont, K. Doe, Roots of rice in the 2003 drought. Science 301, 12–15 (2005)."), said("Dupont", 2005, "Roots of rice in the 2003 drought"));
        assert_eq!(of("Li Q, Wang Y: The growth of root hairs. Plant J 2019, 12:33-40."), said("Li", 2019, "The growth of root hairs"));
        assert_eq!(of("Zhou et al. “How roots find their water in soil,” Nature 12, 4 (2011)."), said("Zhou", 2011, "How roots find their water in soil"));
        assert_eq!(of("张三, 李四. 水稻根系生长的调控机制研究. 植物学报, 2018, 53(2): 101-110."), said("张三", 2018, "水稻根系生长的调控机制研究"));
        // A list that leaves titles out.
        assert_eq!(of("A. Regev et al., eLife 6, e27041 (2017)."), said("Regev", 2017, ""));
    }

    #[test]
    fn one_work_is_known_in_the_ways_lists_write_it() {
        let a = work("Müller, R. & Tian, X. A root atlas of rice. Mol. Plant 14, 384–394 (2021).");
        assert!(a.same(&work("Muller R, Tian X. A root atlas of rice. Molecular Plant. 2021;14(3):384–94.")));
        // Out online the year before; with no title, by its volume and its page.
        assert!(a.same(&work("R. Müller, X. Tian, A root atlas of rice. Mol. Plant (2020).")));
        assert!(a.same(&work("R. Müller, X. Tian, Mol. Plant 14, 384 (2021).")));
        assert!(!a.same(&work("R. Müller, X. Tian, Mol. Plant 14, 512 (2021).")));
        assert!(!a.same(&work("Müller, R. A leaf atlas of maize. Mol. Plant 15, 384–394 (2021).")));
        assert!(!a.same(&work("Wang, R. A root atlas of rice. Plant J. 2, 1–9 (2021).")));
        // A long title is its own; a short one wants its author.
        let long = work("She, R. Single-cell analysis of root hair development in rice and maize. Cell 1, 2–3 (2019).");
        assert!(long.same(&work("Rong, S. Single-cell analysis of root hair development in rice and maize. Cell 1, 2–3 (2019).")));
        // A DOI broken at the end of a line is the head of many works'.
        let broken = |text: &str| Work::of(&Entry { doi: "10.1126/science".into(), ..entry(text) });
        assert!(!broken("Hart, A. On the light of stars. Science 1, 22 (2005).").same(&broken("Lund, B. On the depth of the sea. Science 2, 44 (2005).")));
        let sure = |text: &str| Work::of(&Entry { page: 0, doi: "10.1/x".into(), ..entry(text) });
        assert!(sure("Hart 2005").same(&sure("On the light of stars")));
    }

    /// A library of papers, each by the first author's name with the year, and what each cites.
    fn library(papers: &[(&str, i32, &str)], cites: &[(&str, &[&str])]) -> (Vec<String>, Vec<Paper>, BTreeMap<String, List>) {
        let held: Vec<Paper> = papers.iter().map(|(id, year, title)| Paper { id: id.to_string(), title: title.to_string(), authors: format!("{id}, A."), year: Some(*year), ..Default::default() }).collect();
        let lists = cites.iter().map(|(id, entries)| (id.to_string(), List { listed: Listed::Pdf, entries: entries.iter().map(|text| entry(text)).collect(), asked: false })).collect();
        (held.iter().map(|paper| paper.id.clone()).collect(), held, lists)
    }

    const PAPERS: [(&str, i32, &str); 5] = [("Adams", 2010, "The growth of root hairs in soil"), ("Baker", 2014, "Auxin moves along the root tip"), ("Clark", 2018, "Water is found by growing roots"), ("Davis", 2020, "A map of every cell of a root"), ("Evans", 2021, "Leaves turn toward the morning sun")];
    const ADAMS: &str = "Adams, A. The growth of root hairs in soil. Plant J. 1, 2–9 (2010).";
    const BAKER: &str = "Baker, A. Auxin moves along the root tip. Cell 3, 4–9 (2014).";
    const CLARK: &str = "Clark, A. Water is found by growing roots. Cell 8, 14–19 (2018).";
    const OLD: &str = "Frank, A. On the statics of roots and shoots. Bot. Z. 1, 100–120 (1968).";
    const CITES: [(&str, &[&str]); 4] = [("Adams", &[OLD]), ("Baker", &[ADAMS, "Frank A. On the statics of roots and shoots. Bot Z. 1968;1:100–20."]), ("Clark", &[ADAMS, BAKER, ADAMS, "Gray, B. Seen by one paper alone in all of it. Cell 1, 1–2 (2001)."]), ("Davis", &[CLARK, BAKER, "Davis, A. A map of every cell of a root. Cell 1, 2–3 (2020)."])];

    fn edges(graph: &Graph) -> Vec<(String, String)> {
        graph.edges.iter().map(|edge| (graph.nodes[edge.from].name.clone(), graph.nodes[edge.to].name.clone())).collect()
    }

    #[test]
    fn papers_are_tied_by_what_they_cite() {
        let (here, papers, lists) = library(&PAPERS, &CITES);
        let graph = build(&here, &papers, &lists, true);
        // A work cited twice in a list is one edge; a paper does not cite itself; a work one paper cites is no node.
        let names = |at: Vec<usize>| at.into_iter().map(|at| graph.nodes[at].paper.clone()).collect::<Vec<_>>();
        assert_eq!(graph.nodes.len(), 6);
        assert_eq!(graph.edges.len(), 7, "{:?}", edges(&graph));
        let old = &graph.nodes[5];
        assert_eq!((old.kind, old.name.as_str(), old.title.as_str(), old.year, old.cited), (Kind::Outside, "Frank 1968", "On the statics of roots and shoots", Some(1968), 2));
        assert_eq!(graph.missing(), [5]);
        assert_eq!(names(graph.core()), ["Adams", "Baker"]);
        // Evans has no list, which is said beside its having no tie.
        assert_eq!((names(graph.alone()), names(graph.unknown())), (vec!["Evans".into()], vec!["Evans".into()]));
        let (out, into) = graph.around(2);
        assert_eq!((out.len(), into.len()), (2, 1));
    }

    #[test]
    fn a_paper_left_out_of_the_list_is_there_when_two_cite_it() {
        let (here, papers, lists) = library(&PAPERS, &CITES);
        let graph = build(&here[1..], &papers, &lists, true);
        let adams = graph.nodes.iter().find(|node| node.paper == "Adams").unwrap();
        assert_eq!((adams.kind, adams.cited, adams.cites), (Kind::Held, 2, 0));
        // Of Clark and Davis alone, one cites it.
        assert!(build(&here[2..4], &papers, &lists, true).nodes.iter().all(|node| node.paper != "Adams"));
    }

    #[test]
    fn the_older_stand_to_the_left_and_no_dot_on_another() {
        let (here, papers, lists) = library(&PAPERS, &CITES);
        let graph = build(&here, &papers, &lists, true);
        let chosen = graph.chosen(80, true);
        assert_eq!(chosen, [0, 1, 2, 3, 5]);
        assert_eq!(graph.chosen(80, false), [0, 1, 2, 3]);
        // The fewest: those with the most ties.
        assert_eq!(graph.chosen(2, true), [0, 1]);
        let layout = graph.place(&chosen);
        let x = |node: usize| layout.spots.iter().find(|spot| spot.node == node).unwrap().x;
        for edge in &graph.edges { if chosen.contains(&edge.from) { assert!(x(edge.to) < x(edge.from)) } }
        assert_eq!(layout.years.iter().map(|(years, ..)| years.unwrap()).collect::<Vec<_>>(), [(1968, 1968), (2010, 2010), (2014, 2014), (2018, 2018), (2020, 2020)]);
        // Years that nothing ties to one another are one band.
        let of = |id: &'static str, year: i32, title: &'static str| (id, year, title);
        let (here, papers, lists) = library(&[of("Adams", 2001, "The growth of root hairs in soil"), of("Baker", 2003, "Auxin moves along the root tip"), of("Clark", 2018, "Water is found by growing roots")], &[("Clark", &["Adams, A. The growth of root hairs in soil. Cell 1, 2 (2001).", "Baker, A. Auxin moves along the root tip. Cell 3, 4 (2003)."])]);
        let shared = build(&here, &papers, &lists, true);
        assert_eq!(shared.place(&shared.chosen(80, true)).years.iter().map(|(years, ..)| years.unwrap()).collect::<Vec<_>>(), [(2001, 2003), (2018, 2018)]);
        // A year of many papers.
        let many: Vec<(String, String)> = (0..40).map(|n| (format!("P{n}"), format!("Paper number {n} on the matter of roots"))).collect();
        let papers: Vec<(&str, i32, &str)> = many.iter().map(|(id, title)| (id.as_str(), 2015, title.as_str())).chain([("Adams", 2010, PAPERS[0].2)]).collect();
        let cites: Vec<(&str, &[&str])> = many.iter().map(|(id, _)| (id.as_str(), [ADAMS].as_slice())).collect();
        let (here, papers, lists) = library(&papers, &cites);
        let graph = build(&here, &papers, &lists, true);
        let layout = graph.place(&graph.chosen(80, true));
        assert_eq!(layout.spots.len(), 41);
        for (n, a) in layout.spots.iter().enumerate() {
            assert!(a.x - a.radius >= 0. && a.y - a.radius >= -0.01 && a.x < layout.width && a.y + a.radius <= layout.height + 0.01);
            for b in &layout.spots[n + 1..] { assert!((a.x - b.x).abs() > 50. || (a.y - b.y).abs() >= a.radius + b.radius) }
        }
        assert!(layout.height < 700., "{}", layout.height);
    }

    #[test]
    fn what_joins_two_parts_is_found() {
        // Two parts of three, and one that cites of both.
        let papers = [("Adams", 2001, "The first paper about the roots"), ("Baker", 2002, "The second paper about the roots"), ("Clark", 2003, "The third paper about the roots"), ("Davis", 2001, "The first paper about the leaves"), ("Evans", 2002, "The second paper about the leaves"), ("Frank", 2003, "The third paper about the leaves"), ("Gray", 2010, "Where the roots and leaves do meet")];
        let of = |n: usize| format!("{}, A. {}. Cell 1, 2–3 ({}).", papers[n].0, papers[n].2, papers[n].1);
        let texts: Vec<String> = (0..6).map(of).collect();
        let t = |n: usize| texts[n].as_str();
        let cites: Vec<(&str, Vec<&str>)> = vec![("Baker", vec![t(0)]), ("Clark", vec![t(0), t(1)]), ("Evans", vec![t(3)]), ("Frank", vec![t(3), t(4)]), ("Gray", vec![t(2), t(5), t(1)])];
        let cites: Vec<(&str, &[&str])> = cites.iter().map(|(id, entries)| (*id, entries.as_slice())).collect();
        let (here, held, lists) = library(&papers, &cites);
        let graph = build(&here, &held, &lists, true);
        assert_eq!(graph.nodes[graph.bridges()[0]].paper, "Gray");
        // Where all are tied to one another nothing joins.
        let (here, held, lists) = library(&PAPERS, &CITES);
        assert!(build(&here, &held, &lists, true).bridges().is_empty());
    }

    #[test]
    fn a_model_is_told_the_graph_in_words() {
        let (here, papers, lists) = library(&PAPERS, &CITES);
        let said = build(&here, &papers, &lists, true).record(|node| format!("[@{}]", node.paper));
        assert!(said.contains("5 篇文献之间的 5 条引用关系"), "{said}");
        assert!(said.contains("- 2018 [@Clark] Water is found by growing roots（被引 1）") && said.contains("- [@Clark] 引用了 [@Adams]、[@Baker]"));
        assert!(said.contains("[@Evans] Leaves turn toward the morning sun（被引 0，引用了什么不清楚）"));
        assert!(said.contains("- Frank 1968 On the statics of roots and shoots（被 2 篇引用：[@Adams]、[@Baker]）"));
    }

    #[test]
    fn lists_are_read_once_for_a_text() {
        let dir = std::env::temp_dir().join(format!("wisp-citegraph-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir).unwrap();
        let one = store.add_paper(Paper { title: "Roots".into(), doi: "10.1234/a".into(), ..Default::default() }).unwrap();
        let none = store.add_paper(Paper { title: "Leaves".into(), doi: "10.1234/b".into(), ..Default::default() }).unwrap();
        let ids = [one.id.clone(), none.id.clone()];
        assert!(store.lists_to_read(&ids).unwrap().is_empty());
        let text = |most: usize| format!("The text of the paper.\n\nReferences\n{}", (1..=most).map(|n| format!("{n}. Name{}, A. B. A study of roots and their growth. Plant J. {n}1, 10-2{n} (2011).\n", char::from(b'a' + n as u8))).collect::<String>());
        let path = dir.join("one.txt");
        std::fs::write(&path, "words").unwrap();
        let file = store.import_file(&one.id, &path, "fulltext").unwrap();
        store.save_fulltext_pages(&file.id, &Ok(vec![text(9)])).unwrap();
        assert_eq!(store.lists_to_read(&ids).unwrap(), ids[..1]);
        // Stopped before the first: nothing is kept.
        store.read_lists(&ids, |_| false).unwrap();
        assert!(store.reference_lists().unwrap().is_empty());
        store.read_lists(&ids, |_| true).unwrap();
        assert!(store.lists_to_read(&ids).unwrap().is_empty());
        let lists = store.reference_lists().unwrap();
        assert_eq!((lists[&one.id].listed, lists[&one.id].entries.len(), lists.get(&none.id)), (Listed::Pdf, 9, None));
        // Crossref's list does not take the place of the paper's own, and is what there is for one without a text.
        let deposited = [Entry { text: "Doe 2001".into(), doi: "10.1/c".into(), ..Default::default() }];
        store.save_deposited(&one.id, &deposited).unwrap();
        assert!(askable(&none, None) && !askable(&one, Some(&lists[&one.id])));
        store.save_deposited(&none.id, &deposited).unwrap();
        let lists = store.reference_lists().unwrap();
        assert_eq!((lists[&one.id].listed, lists[&none.id].listed, lists[&none.id].entries.len()), (Listed::Pdf, Listed::Crossref, 1));
        store.save_deposited(&none.id, &[]).unwrap();
        let lists = store.reference_lists().unwrap();
        assert!(lists[&none.id].listed == Listed::Unknown && !askable(&none, Some(&lists[&none.id])));
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
