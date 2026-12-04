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

use crate::lookup::{self, Identifier};
use crate::model::{Paper, title_key};
use crate::retraction::bare_title;
use crate::sources::Fetch;
use regex::Regex;
use serde_json::Value;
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
/// A family name (with its particles) and initials, as a list without numbers opens an entry: "Hao, Y.", "Shaw R,", "van Oudenaarden, A.".
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:(?:van|von|de|del|della|der|den|di|du|da|dos|la|le|el|al|ten|ter)\s+){0,2}\p{Lu}[\p{L}'’\-]+(?:\s+\p{Lu}[\p{L}'’\-]+){0,2}(?:,\s*\p{Lu}\.|\s+\p{Lu}{1,3}[,.]\s+\p{Lu})").unwrap());
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:1[89]|20)\d\d[a-z]?\b").unwrap());
/// What an entry has beside its year and a sentence has not: pages, a volume with its issue, an address, "et al.", a kind in brackets.
static PLACED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\s*[–-]\s*\d|\d\s?\(\d|[;:,]\s?\d|(?i:doi|https?:|\bet al\b|\bpp?\.|\bpress\b|\bpreprint\b|arxiv)|\[[A-Z](?:/[A-Z]{2})?\]").unwrap());
/// A word broken at a line's end, as the joined lines show it: "sequenc- ing".
static BROKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{Ll})- (\p{Ll})").unwrap());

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
    let opens = c.is_uppercase() || (!c.is_ascii() && c.is_alphabetic()) || (!bare && matches!(c, '"' | '“' | '‘' | '\'' | '(' | '['));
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

/// Where an entry opened at `from` ends when nothing opens after it: at a blank line once it has said its year and
/// ended, else after `MOST_LINES`. `None` when it ran that long without ending: no entry.
fn closes(lines: &[Line], from: usize) -> Option<usize> {
    for to in from + 1..=lines.len().min(from + MOST_LINES) {
        if to == lines.len() { return Some(to) }
        if lines[to].gap && has_year(&lines[from..to]) && ends_entry(lines[to - 1].text) { return Some(to) }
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
        if done && (starts || line.gap) {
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
    let lines = lines(page);
    let mut found = numbered(&lines);
    let by_number = found.len() >= 2;
    if !by_number { found = by_author(&lines) }
    let texts: Vec<String> = found.iter().map(|range| joined(&lines[range.clone()])).collect();
    let reads: Vec<bool> = texts.iter().map(|text| reads_as_entry(text)).collect();
    // A list has its entries one after another: a numbered step of the methods that names a year has no such neighbour.
    let beside = |n: usize| (n > 0 && reads[n - 1]) || reads.get(n + 1) == Some(&true);
    found
        .into_iter()
        .zip(texts)
        .enumerate()
        .filter(|(n, _)| reads[*n] && beside(*n))
        .map(|(_, (range, text))| (label(lines[range.start].text).filter(|_| by_number).map(|(number, _)| number), lines[range.start].at..lines.get(range.end).map_or(page.len(), |line| line.at), text))
        .collect()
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

/// The paper of a library an entry names: by the DOI it writes, else the one whose title it says (the longest, when
/// one title stands in another).
pub fn held(entry: &str, papers: &[Paper]) -> Option<Paper> {
    if let Some(doi) = lookup::find_doi(entry) && let Some(paper) = papers.iter().find(|paper| !paper.doi.is_empty() && crate::model::normalize_doi(&paper.doi) == doi) { return Some(paper.clone()) }
    let key = entry_key(entry);
    papers.iter().map(|paper| (paper, title_key(bare_title(&paper.title)))).filter(|(_, title)| long_enough(title) && key.contains(title.as_str())).max_by_key(|(_, title)| title.len()).map(|(paper, _)| paper.clone())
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
        assert!(held("Durrett R. Probability: theory and examples. 5th ed. Cambridge: Cambridge University Press; 2019.", &papers).is_none());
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
