//! Readers of reference files: what reference managers, databases and publisher sites hand out for a paper or
//! a list of them. A file is told by what it holds, not by its name (`parse_references`): BibTeX, RIS, EndNote's
//! tagged text and its XML, PubMed's `.nbib`, Web of Science's tagged text, RefWorks, NoteExpress and CSL JSON;
//! and EndNote's library itself (`.enl`), a database, by its first bytes (`parse_reference_file`).

use crate::model::{Paper, clean_pages, clean_strings, normalize_doi, normalize_pmid, split_list, valid_doi};

/// The kinds of file read, as a sentence names them to a person.
pub const FORMATS: &str = "BibTeX、RIS、EndNote（.enl 文库、.enw 和 XML）、PubMed（.nbib）、Web of Science、RefWorks、NoteExpress、CSL JSON";

/// What the names of such files end in, for a dialog that offers files to choose: a file dropped or named is read
/// whatever its name.
pub const EXTENSIONS: [&str; 10] = ["bib", "ris", "enw", "enl", "nbib", "ciw", "xml", "net", "json", "txt"];

/// A file's bytes as text: UTF-16 when it begins with that mark, else UTF-8.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |big: bool| String::from_utf16_lossy(&bytes[2..].as_chunks::<2>().0.iter().map(|&pair| if big { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) }).collect::<Vec<_>>());
    match bytes {
        [0xFF, 0xFE, ..] => wide(false),
        [0xFE, 0xFF, ..] => wide(true),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Read a reference file's bytes: an EndNote library by the mark a SQLite database begins with, any other as
/// text (`decode`, `parse_references`).
pub fn parse_reference_file(bytes: &[u8], source: &str) -> Result<Vec<Paper>, String> {
    if !bytes.starts_with(SQLITE) { return parse_references(&decode(bytes), source) }
    let mut papers = parse_endnote_library(bytes)?;
    if papers.is_empty() { return Err("这个 EndNote 文库里没有文献条目。".into()) }
    for paper in &mut papers {
        paper.source = source.to_string();
    }
    Ok(papers)
}

/// Read a file by its content. The marks are looked for from the most telling to the least: XML and JSON by
/// how the file begins, the tagged formats by the tag a record begins with, and BibTeX last, by an `@`, which
/// an address in any of the others holds as well (and EndNote's `%@`).
pub fn parse_references(text: &str, source: &str) -> Result<Vec<Paper>, String> {
    let text = text.trim_start_matches('\u{FEFF}');
    let head = text.trim_start();
    let begins = |tag: &str| text.lines().any(|line| line.starts_with(tag));
    let mut papers = if head.starts_with('<') {
        parse_endnote_xml(text)
    } else if let Some(records) = csl_records(head) {
        records.iter().filter_map(crate::csl::paper_of).collect()
    } else if text.lines().any(|l| l.trim_start().starts_with("TY  -")) {
        parse_ris(text)
    } else if begins("PMID-") {
        parse_medline(text)
    } else if begins("%0 ") {
        parse_endnote_tagged(text)
    } else if begins("{Reference Type}") {
        parse_noteexpress(text)
    } else if begins("RT ") && begins("T1 ") {
        parse_refworks(text)
    } else if begins("PT ") && text.lines().any(|line| line.trim_end() == "ER") {
        parse_wos(text)
    } else if text.contains('@') {
        parse_bibtex(text)
    } else {
        vec![]
    };
    if papers.is_empty() { return Err(format!("没有在文件中找到文献条目（支持 {FORMATS}）。")) }
    for paper in &mut papers {
        paper.source = source.to_string();
    }
    Ok(papers)
}

// ---- BibTeX

/// Every entry with a title. `@comment`, `@string` and `@preamble` are skipped.
pub fn parse_bibtex(text: &str) -> Vec<Paper> {
    let chars: Vec<char> = text.chars().collect();
    let mut papers = vec![];
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '@' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut j = start;
        while j < chars.len() && chars[j].is_alphabetic() { j += 1 }
        let kind: String = chars[start..j].iter().collect::<String>().to_lowercase();
        while j < chars.len() && chars[j].is_whitespace() { j += 1 }
        if j >= chars.len() || (chars[j] != '{' && chars[j] != '(') || kind.is_empty() {
            i = j.max(i + 1);
            continue;
        }
        let close = if chars[j] == '{' { '}' } else { ')' };
        // The entry body runs to the matching close, braces inside nest.
        let body_start = j + 1;
        let mut depth = 0i32;
        let mut k = body_start;
        while k < chars.len() {
            match chars[k] {
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                c if c == close && depth == 0 => break,
                _ => {}
            }
            k += 1;
        }
        let body: String = chars[body_start..k.min(chars.len())].iter().collect();
        i = k + 1;
        if ["comment", "string", "preamble"].contains(&kind.as_str()) { continue }
        if let Some(paper) = bib_entry(&kind, &body) { papers.push(paper) }
    }
    papers
}

fn bib_entry(kind: &str, body: &str) -> Option<Paper> {
    let (_key, rest) = body.split_once(',')?;
    let fields = bib_fields(rest);
    let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap_or_default();
    let title = get("title");
    if title.is_empty() { return None }
    let (doi, page) = doi_field(&get("doi"));
    let url = Some(get("url")).filter(|url| !url.is_empty()).unwrap_or(page);
    let mut paper = Paper {
        title,
        authors: get("author").split(" and ").map(str::trim).filter(|a| !a.is_empty() && *a != "others").collect::<Vec<_>>().join("; "),
        journal: [get("journal"), get("journaltitle"), get("booktitle"), get("publisher")].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
        volume: get("volume"),
        issue: [get("number"), get("issue")].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
        pages: crate::model::clean_pages(&[get("pages"), get("eid"), get("article-number")].into_iter().find(|v| !v.is_empty()).unwrap_or_default()),
        year: [get("year"), get("date")].iter().find_map(|v| first_year(v)),
        doi,
        pmid: pmid_field(&get("pmid")),
        url,
        abstract_text: get("abstract"),
        tags: split_list(&get("keywords")),
        notes: get("annote"),
        ..Default::default()
    };
    let archive = format!("{} {} {}", get("archiveprefix"), get("eprinttype"), paper.journal).to_lowercase();
    if kind == "unpublished" || get("note").to_lowercase().contains("preprint") || ["arxiv", "biorxiv", "medrxiv"].iter().any(|a| archive.contains(a)) {
        paper.publication_status = "preprint".into();
    } else if ["article", "inproceedings", "book", "incollection"].contains(&kind) {
        paper.publication_status = "published".into();
    }
    Some(paper)
}

/// `name = {value}`, `name = "value"` or `name = 2024`, comma separated.
fn bib_fields(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut fields = vec![];
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') { i += 1 }
        let start = i;
        while i < chars.len() && chars[i] != '=' && chars[i] != ',' { i += 1 }
        if i >= chars.len() || chars[i] != '=' { continue }
        let name: String = chars[start..i].iter().collect::<String>().trim().to_lowercase();
        i += 1;
        // A value is one or more pieces joined by `#`.
        let mut value = String::new();
        loop {
            while i < chars.len() && chars[i].is_whitespace() { i += 1 }
            if i >= chars.len() { break }
            match chars[i] {
                '{' => {
                    let mut depth = 0;
                    let begin = i + 1;
                    while i < chars.len() {
                        match chars[i] {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 { break }
                            }
                            '\\' => i += 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    value.extend(&chars[begin.min(chars.len())..i.min(chars.len())]);
                    i += 1;
                }
                '"' => {
                    let begin = i + 1;
                    i += 1;
                    let mut depth = 0;
                    while i < chars.len() && !(chars[i] == '"' && depth == 0) {
                        match chars[i] {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            '\\' => i += 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    value.extend(&chars[begin.min(chars.len())..i.min(chars.len())]);
                    i += 1;
                }
                _ => {
                    let begin = i;
                    while i < chars.len() && chars[i] != ',' && chars[i] != '#' { i += 1 }
                    value.push_str(chars[begin..i].iter().collect::<String>().trim());
                }
            }
            while i < chars.len() && chars[i].is_whitespace() { i += 1 }
            if i < chars.len() && chars[i] == '#' { i += 1 } else { break }
        }
        if !name.is_empty() { fields.push((name, untex(&value))) }
    }
    fields
}

/// Plain text out of a BibTeX value: braces dropped, the common escapes and accents undone.
fn untex(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' | '}' => {}
            '~' => out.push(' '),
            '\\' if i + 1 < chars.len() => {
                i += 1;
                let c = chars[i];
                if c.is_alphabetic() {
                    let begin = i;
                    while i + 1 < chars.len() && chars[i + 1].is_alphabetic() { i += 1 }
                    let command: String = chars[begin..=i].iter().collect();
                    match command.as_str() {
                        "textbackslash" => out.push('\\'),
                        "textasciitilde" => out.push('~'),
                        "textasciicircum" => out.push('^'),
                        "ss" => out.push('ß'),
                        "o" => out.push('ø'),
                        "O" => out.push('Ø'),
                        "ae" => out.push('æ'),
                        "AE" => out.push('Æ'),
                        "l" => out.push('ł'),
                        "L" => out.push('Ł'),
                        "i" => out.push('i'),
                        // \c{c}, \v{s}, \emph{…}: keep what the command wraps.
                        _ => {}
                    }
                    if i + 1 < chars.len() && chars[i + 1] == ' ' { i += 1 }
                } else if "'`^\"~".contains(c) {
                    // An accent applies to the next letter, possibly braced.
                    let mut j = i + 1;
                    while j < chars.len() && chars[j] == '{' { j += 1 }
                    if j < chars.len() {
                        out.push(accent(c, chars[j]));
                        i = j;
                    }
                } else {
                    out.push(c);
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn accent(mark: char, letter: char) -> char {
    const TABLE: [(char, &str, &str); 5] = [
        ('\'', "aeiouyAEIOUYcnszCNSZ", "áéíóúýÁÉÍÓÚÝćńśźĆŃŚŹ"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('"', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
        ('~', "anoANO", "ãñõÃÑÕ"),
    ];
    for (m, plain, accented) in TABLE {
        if m == mark && let Some(at) = plain.chars().position(|c| c == letter) {
            return accented.chars().nth(at).unwrap_or(letter);
        }
    }
    letter
}

fn first_year(value: &str) -> Option<i32> {
    let digits: Vec<char> = value.chars().collect();
    digits.windows(4).find(|w| w.iter().all(char::is_ascii_digit)).and_then(|w| w.iter().collect::<String>().parse().ok()).filter(|y| (1800..=2200).contains(y))
}

/// A DOI field as reference managers fill it: the DOI, a DOI with a word
/// beside it (`10.1038/nmeth.3696 [doi]`), a link that carries one
/// (`…/doi/10.1002/…`), or the publisher's page with none (EndNote writes
/// `http://www.nature.com/…/nmeth.3696.html` there). The DOI when one is
/// written, else empty, so one odd field does not stop the record; and a web
/// address that is not a DOI link, for the record's link when it has none.
fn doi_field(value: &str) -> (String, String) {
    let doi = normalize_doi(value);
    if valid_doi(&doi) { return (doi, String::new()) }
    let value = value.trim();
    let lower = value.to_lowercase();
    let page = lower.starts_with("http://") || lower.starts_with("https://");
    let doi = (if page { crate::webpage::doi_in_address(value) } else { None }).or_else(|| crate::lookup::find_doi(value)).unwrap_or_default();
    (doi, if page { value.to_string() } else { String::new() })
}

/// A PMID field: the number, with or without its label or PubMed link; anything else is left out.
fn pmid_field(value: &str) -> String {
    let pmid = normalize_pmid(value);
    if pmid.bytes().all(|b| b.is_ascii_digit()) { pmid } else { String::new() }
}

// ---- RIS

/// Records between `TY  -` and `ER  -`.
pub fn parse_ris(text: &str) -> Vec<Paper> {
    let mut papers = vec![];
    let mut current: Option<Paper> = None;
    let mut authors: Vec<String> = vec![];
    let mut last_tag = String::new();
    // `SP` and `EP`; some files write the whole range in `SP`.
    let (mut first_page, mut last_page) = (String::new(), String::new());
    // A page address written as the DOI (EndNote), the link when `UR` gives none.
    let mut doi_page = String::new();
    for line in text.lines() {
        let line = line.trim_end();
        let tagged = line.len() >= 5 && line.is_char_boundary(2) && line.is_char_boundary(5) && &line[2..5] == "  -" && line[..2].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        let (tag, value) = if tagged {
            last_tag = line[..2].to_string();
            (last_tag.clone(), line[5..].trim().to_string())
        } else if current.is_some() && !line.trim().is_empty() {
            // An untagged line continues the previous field (long abstracts).
            (last_tag.clone(), line.trim().to_string())
        } else {
            continue;
        };
        if tag == "TY" {
            let status = if value == "UNPB" { "preprint" } else if ["JOUR", "CONF", "CPAPER", "BOOK", "CHAP"].contains(&value.as_str()) { "published" } else { "" };
            current = Some(Paper { publication_status: status.to_string(), ..Default::default() });
            authors.clear();
            (first_page, last_page) = (String::new(), String::new());
            doi_page.clear();
            continue;
        }
        let Some(paper) = current.as_mut() else { continue };
        let append = |target: &mut String, value: &str| {
            if !target.is_empty() { target.push(' ') }
            target.push_str(value);
        };
        match tag.as_str() {
            "TI" | "T1" => append(&mut paper.title, &value),
            "AU" | "A1" => authors.push(value),
            "JO" | "JF" | "T2" | "J2" if paper.journal.is_empty() || !tagged => {
                if tagged { paper.journal = value } else { append(&mut paper.journal, &value) }
            }
            "VL" if tagged => paper.volume = value,
            "IS" if tagged => paper.issue = value,
            "SP" if tagged => first_page = value,
            "EP" if tagged => last_page = value,
            "PY" | "Y1" | "DA" if paper.year.is_none() => paper.year = first_year(&value),
            "DO" => {
                let (doi, page) = doi_field(&value);
                if !doi.is_empty() { paper.doi = doi }
                if doi_page.is_empty() { doi_page = page }
            }
            "AB" | "N2" => append(&mut paper.abstract_text, &value),
            "KW" => paper.tags.push(value),
            "UR" if paper.url.is_empty() => paper.url = value,
            "N1" => append(&mut paper.notes, &value),
            "AN" if value.to_lowercase().starts_with("pmid") || (paper.pmid.is_empty() && value.bytes().all(|b| b.is_ascii_digit())) => paper.pmid = pmid_field(&value),
            "ER" => {
                let mut done = current.take().unwrap();
                done.authors = authors.join("; ");
                done.tags = clean_strings(&done.tags);
                done.pages = crate::model::clean_pages(&if last_page.is_empty() || first_page.contains('-') { first_page.clone() } else { format!("{first_page}-{last_page}") });
                if done.url.is_empty() { done.url = std::mem::take(&mut doi_page) }
                // The DOI sometimes stands only in the link: `doi.org/10.…`, `…/doi/10.…`.
                if done.doi.is_empty() && let Some(doi) = crate::webpage::doi_in_address(&done.url) {
                    done.doi = doi;
                }
                if !done.title.is_empty() { papers.push(done) }
            }
            _ => {}
        }
    }
    papers
}

// ---- Tagged text: EndNote, PubMed, Web of Science, RefWorks, NoteExpress

/// The records of a file of tagged lines, each the (tag, value) pairs in the order written. `split` gives a
/// line's tag and value when it has one, and a record begins at the tag `first`. A line without a tag goes on
/// with the field above it: joined to it by a space, or, under the tags of `apart`, as a value of its own (the
/// way some files list authors and keywords under one tag).
fn tagged(text: &str, first: &str, apart: &[&str], split: fn(&str) -> Option<(&str, &str)>) -> Vec<Vec<(String, String)>> {
    let mut records: Vec<Vec<(String, String)>> = vec![];
    for line in text.lines() {
        let line = line.trim_end();
        if let Some((tag, value)) = split(line) {
            if tag == first { records.push(vec![]) }
            if let Some(record) = records.last_mut() { record.push((tag.to_string(), value.trim().to_string())) }
        } else if !line.trim().is_empty() && let Some(record) = records.last_mut() && let Some((tag, value)) = record.last_mut() {
            if apart.contains(&tag.as_str()) {
                let tag = tag.clone();
                record.push((tag, line.trim().to_string()));
            } else {
                if !value.is_empty() { value.push(' ') }
                value.push_str(line.trim());
            }
        }
    }
    records
}

/// `%T value`: EndNote's tags are one character after a `%`.
fn percent_tag(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('%')?;
    let tag = rest.chars().next()?;
    let value = &rest[tag.len_utf8()..];
    (value.is_empty() || value.starts_with(' ')).then_some((&rest[..tag.len_utf8()], value))
}

/// `TI  - value`: PubMed's tags are up to four capitals, filled to four, before a `-`.
fn dashed_tag(line: &str) -> Option<(&str, &str)> {
    let (tag, value) = (line.get(..4)?.trim_end(), line.get(4..)?.strip_prefix('-')?);
    (!tag.is_empty() && tag.bytes().all(|b| b.is_ascii_uppercase()) && (value.is_empty() || value.starts_with(' '))).then_some((tag, value))
}

/// `TI value`: two capitals or digits and a blank at the very start of the line (Web of Science, RefWorks).
fn two_letter_tag(line: &str) -> Option<(&str, &str)> {
    let (tag, value) = (line.get(..2)?, line.get(2..)?);
    (tag.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) && (value.is_empty() || value.starts_with(' '))).then_some((tag, value))
}

/// `{Title}: value`: NoteExpress names its fields in braces.
fn braced_tag(line: &str) -> Option<(&str, &str)> {
    let (tag, value) = line.strip_prefix('{')?.split_once("}:")?;
    (!tag.is_empty() && !tag.contains(['{', '}'])).then_some((tag, value))
}

/// A record's fields by tag.
struct Fields<'a>(&'a [(String, String)]);

impl Fields<'_> {
    /// Every value written under one of `tags`, in the order of the file.
    fn all(&self, tags: &[&str]) -> Vec<String> {
        self.0.iter().filter(|(tag, value)| tags.contains(&tag.as_str()) && !value.is_empty()).map(|(_, value)| value.clone()).collect()
    }

    /// The value under the first of `tags` that has one.
    fn get(&self, tags: &[&str]) -> String {
        tags.iter().find_map(|wanted| self.0.iter().find(|(tag, value)| tag.as_str() == *wanted && !value.is_empty()).map(|(_, value)| value.clone())).unwrap_or_default()
    }
}

/// Authors as the library keeps them, `; ` between: several written on one line (`张三;李四`) are taken apart.
fn names(written: &[String]) -> String {
    written.iter().flat_map(|line| line.split([';', '；'])).map(|name| name.trim().trim_end_matches(',').trim()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join("; ")
}

/// An accession number as a PMID when it is one: a number, or said to be (`PMID: 123`); a database's own (`WOS:000…`) is not.
fn accession(value: &str) -> String {
    if value.to_lowercase().starts_with("pmid") || value.bytes().all(|b| b.is_ascii_digit()) { pmid_field(value) } else { String::new() }
}

/// What a record's kind, as a file names it (`Journal Article`, `Unpublished Work`), says of the work: published, a preprint, or nothing.
fn status_of(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    if kind.contains("unpublished") || kind.contains("preprint") { "preprint" } else if ["journal", "conference", "book"].iter().any(|word| kind.contains(word)) { "published" } else { "" }
}

/// The pages of a record that writes the first and the last apart; either may already be the whole range.
fn page_range(first: &str, last: &str) -> String {
    clean_pages(&if first.is_empty() { last.to_string() } else if last.is_empty() || first.contains('-') { first.to_string() } else if last.contains('-') { last.to_string() } else { format!("{first}-{last}") })
}

/// Where every reader below ends: none without a title, and a DOI that stands only in the link is taken from it.
fn finished(mut paper: Paper) -> Option<Paper> {
    if paper.title.is_empty() { return None }
    if paper.doi.is_empty() && let Some(doi) = crate::webpage::doi_in_address(&paper.url) { paper.doi = doi }
    Some(paper)
}

/// EndNote's tagged text, a record from each `%0`: what EndNote exports as "Refer", and what Google Scholar
/// and CNKI hand out under EndNote's name (`.enw`, `.txt`).
pub fn parse_endnote_tagged(text: &str) -> Vec<Paper> {
    tagged(text, "0", &["A", "E", "K", "U"], percent_tag).iter().filter_map(|record| {
        let f = Fields(record);
        let (doi, page) = doi_field(&f.get(&["R"]));
        finished(Paper {
            title: f.get(&["T"]),
            authors: names(&f.all(&["A"])),
            journal: f.get(&["J", "B", "I"]),
            volume: f.get(&["V"]),
            issue: f.get(&["N"]),
            pages: clean_pages(&f.get(&["P"])),
            year: [f.get(&["D"]), f.get(&["8"])].iter().find_map(|v| first_year(v)),
            doi,
            pmid: accession(&f.get(&["M"])),
            url: [f.get(&["U"]), page].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
            abstract_text: f.get(&["X"]),
            tags: clean_strings(f.all(&["K"]).iter().flat_map(|line| split_list(line))),
            notes: f.get(&["Z"]),
            publication_status: status_of(&f.get(&["0"])).into(),
            ..Default::default()
        })
    }).collect()
}

/// PubMed's citation file (`.nbib`, the MEDLINE format), a record from each `PMID-`. Its MeSH headings (`MH`)
/// are not taken as tags, being a dozen a paper and most of them `Humans` or `Female`; the authors' own
/// keywords (`OT`) are.
pub fn parse_medline(text: &str) -> Vec<Paper> {
    tagged(text, "PMID", &[], dashed_tag).iter().filter_map(|record| {
        let f = Fields(record);
        // The full names when the record has them; else `Wang J` is written as the others are, the family name first and apart.
        let mut authors = f.all(&["FAU"]);
        if authors.is_empty() {
            authors = f.all(&["AU"]).iter().map(|name| match name.rsplit_once(' ') {
                Some((family, given)) if given.len() <= 4 && given.bytes().all(|b| b.is_ascii_uppercase()) => format!("{family}, {given}"),
                _ => name.clone(),
            }).collect();
        }
        if authors.is_empty() { authors = f.all(&["CN"]) }
        finished(Paper {
            // PubMed ends a title with a full stop; its search results are read without it too (`sources`).
            title: f.get(&["TI", "BTI", "TT"]).trim_end_matches('.').to_string(),
            authors: names(&authors),
            journal: f.get(&["JT", "TA"]),
            volume: f.get(&["VI"]),
            issue: f.get(&["IP"]),
            pages: clean_pages(&f.get(&["PG"])),
            year: first_year(&f.get(&["DP"])),
            // `LID` and `AID` hold several identifiers, each saying what it is: `S0092-8674(18)31564-2 [pii]`.
            doi: f.all(&["LID", "AID"]).iter().filter_map(|id| id.strip_suffix("[doi]")).map(normalize_doi).find(|doi| !doi.is_empty() && valid_doi(doi)).unwrap_or_default(),
            pmid: pmid_field(&f.get(&["PMID"])),
            abstract_text: f.get(&["AB"]),
            tags: clean_strings(f.all(&["OT"])),
            publication_status: if f.all(&["PT"]).iter().any(|kind| kind == "Preprint") { "preprint" } else { "published" }.into(),
            ..Default::default()
        })
    }).collect()
}

/// Web of Science's tagged text ("Plain text file", and the `.ciw` it makes for EndNote), a record from each
/// `PT` to its `ER`. A journal's name stays as the file writes it, in capitals: which of its words are
/// initials (`PLOS ONE`, `BMC GENOMICS`) the file does not say, and a name guessed looks right when it is not.
pub fn parse_wos(text: &str) -> Vec<Paper> {
    tagged(text, "PT", &["AU", "AF"], two_letter_tag).iter().filter_map(|record| {
        let f = Fields(record);
        let (first, number) = (f.get(&["BP"]), f.get(&["AR"]));
        let (doi, _) = doi_field(&f.get(&["DI"]));
        // The names in full when the record has them (`AF`), else as `Zhang, W` (`AU`).
        let authors = Some(f.all(&["AF"])).filter(|full| !full.is_empty()).unwrap_or_else(|| f.all(&["AU"]));
        finished(Paper {
            title: f.get(&["TI"]),
            authors: names(&authors),
            journal: f.get(&["SO"]),
            volume: f.get(&["VL"]),
            issue: f.get(&["IS"]),
            pages: if first.is_empty() { clean_pages(&number) } else { page_range(&first, &f.get(&["EP"])) },
            year: first_year(&f.get(&["PY"])),
            doi,
            pmid: pmid_field(&f.get(&["PM"])),
            abstract_text: f.get(&["AB"]),
            tags: split_list(&f.get(&["DE"])),
            publication_status: "published".into(),
            ..Default::default()
        })
    }).collect()
}

/// RefWorks' tagged text, a record from each `RT`: one of the files CNKI offers.
pub fn parse_refworks(text: &str) -> Vec<Paper> {
    tagged(text, "RT", &["A1", "K1"], two_letter_tag).iter().filter_map(|record| {
        let f = Fields(record);
        let (doi, page) = doi_field(&f.get(&["DO"]));
        finished(Paper {
            title: f.get(&["T1"]),
            authors: names(&f.all(&["A1"])),
            journal: f.get(&["JF", "JO", "T2", "PB"]),
            volume: f.get(&["VO"]),
            issue: f.get(&["IS"]),
            pages: page_range(&f.get(&["SP"]), &f.get(&["OP"])),
            year: [f.get(&["YR"]), f.get(&["FD"])].iter().find_map(|v| first_year(v)),
            doi,
            url: [f.get(&["UL", "LK"]), page].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
            abstract_text: f.get(&["AB"]),
            tags: clean_strings(f.all(&["K1"]).iter().flat_map(|line| split_list(line))),
            notes: f.get(&["NO"]),
            publication_status: status_of(&f.get(&["RT"])).into(),
            ..Default::default()
        })
    }).collect()
}

/// NoteExpress's text (`.net`), a record from each `{Reference Type}`: another of the files CNKI offers.
pub fn parse_noteexpress(text: &str) -> Vec<Paper> {
    tagged(text, "Reference Type", &["Author", "Keywords"], braced_tag).iter().filter_map(|record| {
        let f = Fields(record);
        let (doi, page) = doi_field(&f.get(&["DOI"]));
        finished(Paper {
            title: f.get(&["Title"]),
            authors: names(&f.all(&["Author"])),
            journal: f.get(&["Journal", "Secondary Title", "Publisher"]),
            volume: f.get(&["Volume"]),
            issue: f.get(&["Issue"]),
            pages: clean_pages(&f.get(&["Pages"])),
            year: [f.get(&["Year"]), f.get(&["Date"])].iter().find_map(|v| first_year(v)),
            doi,
            url: [f.get(&["URL"]), page].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
            abstract_text: f.get(&["Abstract"]),
            tags: clean_strings(f.all(&["Keywords"]).iter().flat_map(|line| split_list(line))),
            notes: f.get(&["Notes"]),
            publication_status: status_of(&f.get(&["Reference Type"])).into(),
            ..Default::default()
        })
    }).collect()
}

// ---- EndNote XML

/// The records of EndNote's XML (File › Export, "XML"), which is also what this app writes for EndNote
/// (`export::endnote_xml`). EndNote wraps a value in `<style>` runs, one for each change of typeface: the text
/// of them together is the value.
pub fn parse_endnote_xml(text: &str) -> Vec<Paper> {
    inside_all(text, "record").into_iter().filter_map(endnote_record).collect()
}

/// One `<record>` of EndNote's, by what stands inside it: a record of its XML export, or of a citation field of
/// a Word file (`restyle`), where the values stand without `<style>` runs.
pub(crate) fn endnote_record(record: &str) -> Option<Paper> {
    let one = |name: &str| inside_all(record, name).first().map(|inside| xml_text(inside)).unwrap_or_default();
    // `<ref-type name="Journal Article">17</ref-type>`: the name says it, the number is EndNote's own.
    let kind = record.split_once("<ref-type").and_then(|(_, rest)| rest.split_once('>')).and_then(|(tag, _)| tag.split_once("name=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(name, _)| name).unwrap_or_default();
    // The authors, not the editors beside them (`<secondary-authors>`).
    let authors: Vec<String> = inside_all(record, "authors").first().map(|authors| inside_all(authors, "author").into_iter().map(xml_text).collect()).unwrap_or_default();
    let (doi, page) = doi_field(&one("electronic-resource-num"));
    let pmid = accession(&one("accession-num"));
    // The record's pages on the web; the PDFs EndNote keeps for it (`<pdf-urls>`) are addresses inside its own library.
    let link = inside_all(record, "related-urls").first().and_then(|urls| inside_all(urls, "url").first().map(|url| xml_text(url))).unwrap_or_default();
    finished(Paper {
        title: one("title"),
        authors: names(&authors),
        journal: [one("secondary-title"), one("full-title"), one("alt-title"), one("publisher")].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
        volume: one("volume"),
        issue: one("number"),
        pages: clean_pages(&one("pages")),
        year: first_year(&one("year")),
        doi,
        tags: authors_keywords(inside_all(record, "keyword").into_iter().map(xml_text).collect(), &pmid),
        pmid,
        url: [link, page].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
        abstract_text: one("abstract"),
        notes: [one("notes"), one("research-notes")].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join("\n\n"),
        publication_status: status_of(kind).into(),
        ..Default::default()
    })
}

/// What stands inside each `<name …>` … `</name>` of `xml`, in order. One of the same name inside another is
/// not found apart, which no element read here has.
pub(crate) fn inside_all<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let (mut found, mut rest) = (vec![], xml);
    while let Some(at) = rest.find(&open) {
        let after = &rest[at + open.len()..];
        // `<title` is also how `<titles` begins.
        if !after.starts_with(['>', '/', ' ', '\t', '\r', '\n']) { rest = after; continue }
        let Some(tag_end) = after.find('>') else { break };
        // `<name/>` holds nothing.
        if after[..tag_end].ends_with('/') { rest = &after[tag_end + 1..]; continue }
        let body = &after[tag_end + 1..];
        let Some(end) = body.find(&close) else { break };
        found.push(&body[..end]);
        rest = &body[end + close.len()..];
    }
    found
}

/// The text of what an element holds: its tags left out, its entities read, its blanks one each.
pub(crate) fn xml_text(inside: &str) -> String {
    let (mut text, mut rest) = (String::new(), inside);
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = rest[at..].find('>').map_or("", |end| &rest[at + end + 1..]);
    }
    text.push_str(rest);
    crate::docx::unescape(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- EndNote library

/// How every SQLite database begins.
const SQLITE: &[u8] = b"SQLite format 3\0";

/// The records of an EndNote library (`.enl`): since EndNote X8 a SQLite database, one row a record (of `refs`
/// as EndNote 2025 writes a library, of `enl_refs` in one of an earlier build), the fields its columns and the values of a list (authors, keywords, links) one to a line, lines
/// ended by `\r`. A record in EndNote's trash is left out. The PDFs stand beside it in `<name>.Data/PDF` and
/// are not taken. The columns read are the ones EndNote's XML export of the same record fills (`endnote_record`),
/// so the two give the same papers.
pub fn parse_endnote_library(bytes: &[u8]) -> Result<Vec<Paper>, String> {
    use rusqlite::OptionalExtension;
    let read = || -> rusqlite::Result<Option<Vec<Paper>>> {
        let mut db = rusqlite::Connection::open_in_memory()?;
        db.deserialize_read_exact(rusqlite::MAIN_DB, bytes, bytes.len(), true)?;
        // `refs` in a library EndNote 2025 has saved, `enl_refs` in one of an earlier build (which EndNote 2025 opens and rewrites).
        let table: Option<String> = db.query_row("SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('refs', 'enl_refs') ORDER BY name = 'refs' DESC LIMIT 1", [], |row| row.get(0)).optional()?;
        let Some(table) = table else { return Ok(None) };
        let mut query = db.prepare(&format!("SELECT reference_type, title, author, secondary_title, alternate_title, publisher, volume, number, pages, year, date, electronic_resource_number, accession_number, url, abstract, keywords, notes, research_notes FROM {table} WHERE trash_state = 0 ORDER BY id"))?;
        let rows = query.query_map([], |row| {
            let text = |at: usize| -> rusqlite::Result<String> { Ok(row.get::<_, Option<String>>(at)?.unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n").trim().to_string()) };
            let lines = |at: usize| -> rusqlite::Result<Vec<String>> { Ok(text(at)?.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect()) };
            let (doi, page) = doi_field(&text(11)?);
            let pmid = accession(&text(12)?);
            Ok(finished(Paper {
                tags: authors_keywords(lines(15)?, &pmid),
                title: text(1)?.split_whitespace().collect::<Vec<_>>().join(" "),
                authors: names(&lines(2)?),
                journal: [text(3)?, text(4)?, text(5)?].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
                volume: text(6)?,
                issue: text(7)?,
                pages: clean_pages(&text(8)?),
                year: first_year(&text(9)?).or(first_year(&text(10)?)),
                doi,
                pmid,
                url: [lines(13)?.into_iter().next().unwrap_or_default(), page].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
                abstract_text: text(14)?,
                notes: [text(16)?, text(17)?].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join("\n\n"),
                publication_status: status_of(endnote_kind(row.get::<_, Option<i64>>(0)?.unwrap_or(0))).into(),
                ..Default::default()
            }))
        })?;
        Ok(Some(rows.filter_map(|row| row.transpose()).collect::<rusqlite::Result<_>>()?))
    };
    match read() {
        Ok(Some(papers)) => Ok(papers),
        Ok(None) => Err("这个 SQLite 数据库不是 EndNote 文库（.enl）。".into()),
        Err(err) => Err(format!("无法读取 EndNote 文库：{err}")),
    }
}

/// The name of one of EndNote's kinds of record by the number its library keeps for it, for those that say
/// whether the work was published (`status_of`); the rest are none.
fn endnote_kind(number: i64) -> &'static str {
    match number {
        0 => "Journal Article",
        1 => "Book",
        3 => "Conference Proceedings",
        7 => "Book Section",
        9 => "Edited Book",
        34 => "Unpublished Work",
        _ => "",
    }
}

/// The keywords of an EndNote record that are tags. A record EndNote took from PubMed holds its MeSH headings
/// first and the authors' keywords after, all as keywords; MeSH headings are not tags, as in `parse_medline`
/// (a dozen a paper, most of them `Humans` or `Animals`: 187 records of a library came to 1224 tags). The
/// headings are told by a mark only MeSH writes, a major topic starred (`*Regeneration`) or a qualifier in lower
/// case (`Arabidopsis/genetics/growth & development`); they run to the last heading so marked and the
/// inverted ones right after it (`Genome, Plant`), and the keywords after those are the authors'. A record with no PMID came from
/// elsewhere and keeps every keyword: an author's `Cytokinin oxidase/dehydrogenase` is no heading.
fn authors_keywords(keywords: Vec<String>, pmid: &str) -> Vec<String> {
    let heading = |keyword: &str| keyword.starts_with('*') || keyword.split_once('/').is_some_and(|(_, qualifiers)| qualifiers.split('/').all(|q| { let q = q.trim().trim_start_matches('*'); q.starts_with(|c: char| c.is_ascii_lowercase()) && q.chars().all(|c| c.is_ascii_lowercase() || c == ' ' || c == '&') }));
    let start = if pmid.is_empty() { 0 } else { keywords.iter().rposition(|k| heading(k)).map_or(0, |last| keywords[..=last].len() + keywords[last + 1..].iter().take_while(|k| k.contains(", ")).count()) };
    clean_strings(keywords.into_iter().skip(start))
}

// ---- CSL JSON

/// The records of a CSL JSON file (Zotero's "CSL JSON", a Pandoc bibliography): a list of them, one alone,
/// or a list under `items`. None when the text is not JSON of that shape.
fn csl_records(text: &str) -> Option<Vec<crate::csl::Record>> {
    use serde_json::Value;
    if !text.starts_with(['[', '{']) { return None }
    let list = match serde_json::from_str(text).ok()? {
        Value::Array(list) => list,
        Value::Object(mut one) => match one.remove("items") {
            Some(Value::Array(list)) => list,
            Some(_) => return None,
            None => vec![Value::Object(one)],
        },
        _ => return None,
    };
    Some(list.into_iter().filter_map(|item| match item { Value::Object(record) => Some(record), _ => None }).collect())
}

/// The PDFs under a folder, at any depth, each with the folders between the
/// one picked and the file as its tags: `Root/植物/光合/a.pdf` is tagged
/// 「植物」 and 「光合」, a PDF lying in `Root` itself none. The picked folder's
/// own name is left out, being as often 「下载」 as a topic. Hidden files and
/// folders are skipped, and a linked folder is not followed (it may lead back
/// up). Sorted by path, so a folder is imported in the order it shows.
pub fn folder_pdfs(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<String>)> {
    scan_pdf_folder(root).files
}

#[derive(Default)]
pub struct PdfFolder {
    pub files: Vec<(std::path::PathBuf, Vec<String>)>,
    pub errors: Vec<(std::path::PathBuf, String)>,
}

/// Like the window's folder picker, with traversal failures retained for a
/// batch caller instead of silently reporting an unreadable folder as empty.
pub fn scan_pdf_folder(root: &std::path::Path) -> PdfFolder {
    fn walk(dir: &std::path::Path, tags: &[String], out: &mut PdfFolder) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => { out.errors.push((dir.to_path_buf(), error.to_string())); return }
        };
        let mut entries: Vec<_> = entries.filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => { out.errors.push((dir.to_path_buf(), error.to_string())); None }
        }).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') { continue }
            let path = entry.path();
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) => { out.errors.push((path, error.to_string())); continue }
            };
            if kind.is_dir() {
                let mut inner = tags.to_vec();
                inner.push(name);
                walk(&path, &clean_strings(inner), out);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) && (kind.is_file() || path.is_file()) {
                out.files.push((path, tags.to_vec()));
            }
        }
    }
    let mut out = PdfFolder::default();
    walk(root, &[], &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_told_by_what_it_holds() {
        // An address in a PubMed record, and EndNote's own `%@`, do not make BibTeX of a file.
        assert_eq!(parse_references("PMID- 1\nTI  - One.\nAD  - A lab. a@b.org\n", "").unwrap()[0].title, "One");
        assert_eq!(parse_references("%0 Journal Article\n%T Two\n%@ 1674-3466\n", "").unwrap()[0].title, "Two");
        let said = parse_references("just words", "").unwrap_err();
        assert!(said.contains("EndNote") && said.contains("PubMed"), "{said}");
        // A web page saved under a reference file's name holds no record.
        assert!(parse_references("<html><body>Sign in</body></html>", "").is_err());
        // Braces begin NoteExpress's text as they do JSON.
        assert_eq!(parse_references("{Reference Type}: Journal Article\n{Title}: Three\n", "").unwrap()[0].title, "Three");
        // A file that begins with the mark of UTF-16.
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("%0 Journal Article\n%T 题目\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(parse_references(&decode(&wide), "x").unwrap()[0].title, "题目");
        assert_eq!(decode("\u{FEFF}%0 Book".as_bytes()), "\u{FEFF}%0 Book");
    }

    #[test]
    fn endnote_tagged_records() {
        // What the "EndNote" link of Google Scholar's Cite box downloads (`scholar.enw`).
        let scholar = "%0 Journal Article\n%T Attention is all you need\n%A Vaswani, Ashish\n%A Shazeer, Noam\n%J Advances in neural information processing systems\n%V 30\n%D 2017\n";
        let papers = parse_references(scholar, "导入 · scholar.enw").unwrap();
        assert_eq!(papers.len(), 1);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str(), p.volume.as_str(), p.year), ("Attention is all you need", "Vaswani, Ashish; Shazeer, Noam", "Advances in neural information processing systems", "30", Some(2017)));
        assert_eq!((p.publication_status.as_str(), p.source.as_str()), ("published", "导入 · scholar.enw"));
        // Records as CNKI and EndNote write them: authors one a line or several on one, keywords on one line or one a line,
        // an abstract that goes on, a DOI with its label, a PMID as the accession number; a record without a title is no paper.
        let text = "%0 Journal Article\n%A 张伟\n%A 李娜;王芳\n%+ 某大学生命科学学院;\n%T 拟南芥根尖干细胞的维持\n%J 植物学报\n%D 2023\n%V 58\n%N 03\n%K 根尖;干细胞\n%X 以拟南芥根尖为材料，\n构建了单细胞转录组图谱。\n%P 345-356\n%@ 1674-3466\n%W CNKI\n\n\
                    %0 Journal Article\n%T A root atlas\n%A Smith, John A.\n%J Nature\n%D 2020 Dec 16\n%P 123-30\n%K Root\nStem cell\n%R doi:10.1038/S41586-020-00000-1\n%M 33333333\n%U https://www.nature.com/articles/s41586-020-00000-1\n%Z read twice\n\n\
                    %0 Unpublished Work\n%A Nobody\n\n%0 Thesis\n%T A thesis\n%A 赵六\n%I 某大学\n%D 2021\n%M WOS:000600000000001\n%U https://example.org/doi/10.1000/thesis.1\n";
        let papers = parse_endnote_tagged(text);
        assert_eq!(papers.len(), 3);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str(), p.year, p.volume.as_str(), p.issue.as_str(), p.pages.as_str()), ("拟南芥根尖干细胞的维持", "张伟; 李娜; 王芳", "植物学报", Some(2023), "58", "03", "345-356"));
        assert_eq!((p.tags.clone(), p.abstract_text.as_str()), (vec!["根尖".to_string(), "干细胞".to_string()], "以拟南芥根尖为材料， 构建了单细胞转录组图谱。"));
        let p = &papers[1];
        assert_eq!((p.authors.as_str(), p.year, p.pages.as_str(), p.doi.as_str(), p.pmid.as_str(), p.url.as_str(), p.notes.as_str()), ("Smith, John A.", Some(2020), "123-130", "10.1038/s41586-020-00000-1", "33333333", "https://www.nature.com/articles/s41586-020-00000-1", "read twice"));
        assert_eq!(p.tags, vec!["Root".to_string(), "Stem cell".to_string()]);
        // A thesis is of its school, a database's own number is no PMID, and the DOI is read out of the link.
        let p = &papers[2];
        assert_eq!((p.journal.as_str(), p.pmid.as_str(), p.doi.as_str(), p.publication_status.as_str()), ("某大学", "", "10.1000/thesis.1", ""));
    }

    #[test]
    fn pubmed_records() {
        // PMID 30550787 as PubMed's "Citation manager" file gives it, with fewer authors and less of the abstract.
        let text = "\nPMID- 30550787\nOWN - NLM\nSTAT- MEDLINE\nIS  - 1097-4172 (Electronic)\nIS  - 0092-8674 (Linking)\nVI  - 175\nIP  - 7\nDP  - 2018 Dec 13\n\
TI  - Asymmetric Expression of LincGET Biases Cell Fate in Two-Cell Mouse Embryos.\nPG  - 1887-1901.e18\nLID - S0092-8674(18)31564-2 [pii]\nLID - 10.1016/j.cell.2018.11.039 [doi]\n\
AB  - In early mammalian embryos, it remains unclear how the first cell fate bias is \n      initially triggered and amplified toward cell fate segregation. Here, we report \n      that a long noncoding RNA, LincGET, is transiently and asymmetrically expressed \n      in the nucleus of two- to four-cell mouse embryos.\n\
FAU - Wang, Jiaqiang\nAU  - Wang J\nAD  - State Key Laboratory of Stem Cell and Reproductive Biology, Institute of Zoology, \n      Chinese Academy of Sciences, 100101 Beijing, China.\nFAU - Wang, Leyun\nAU  - Wang L\nFAU - Feng, Guihai\nAU  - Feng G\n\
LA  - eng\nPT  - Journal Article\nPT  - Research Support, Non-U.S. Gov't\nTA  - Cell\nJT  - Cell\nMH  - Animals\nMH  - Blastocyst/cytology/*metabolism\nOTO - NOTNLM\nOT  - CARM1\nOT  - cell fate determination\n\
AID - S0092-8674(18)31564-2 [pii]\nAID - 10.1016/j.cell.2018.11.039 [doi]\nSO  - Cell. 2018 Dec 13;175(7):1887-1901.e18. doi: 10.1016/j.cell.2018.11.039.\n\n\
PMID- 2\nTI  - An old record, with initials only.\nAU  - Smith JA\nAU  - van der Berg P\nDP  - 1975\nTA  - Lancet\nPT  - Journal Article\n\nPMID- 3\nTI  - A preprint.\nCN  - The Consortium\nPT  - Preprint\n";
        let papers = parse_references(text, "").unwrap();
        assert_eq!(papers.len(), 3);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str()), ("Asymmetric Expression of LincGET Biases Cell Fate in Two-Cell Mouse Embryos", "Wang, Jiaqiang; Wang, Leyun; Feng, Guihai", "Cell"));
        assert_eq!((p.volume.as_str(), p.issue.as_str(), p.pages.as_str(), p.year, p.doi.as_str(), p.pmid.as_str(), p.publication_status.as_str()), ("175", "7", "1887-1901.e18", Some(2018), "10.1016/j.cell.2018.11.039", "30550787", "published"));
        assert!(p.abstract_text.starts_with("In early mammalian embryos, it remains unclear how the first cell fate bias is initially triggered") && p.abstract_text.ends_with("four-cell mouse embryos."), "{}", p.abstract_text);
        assert_eq!(p.tags, vec!["CARM1".to_string(), "cell fate determination".to_string()]);
        assert_eq!((papers[1].authors.as_str(), papers[1].journal.as_str(), papers[1].year), ("Smith, JA; van der Berg, P", "Lancet", Some(1975)));
        assert_eq!((papers[2].authors.as_str(), papers[2].publication_status.as_str()), ("The Consortium", "preprint"));
    }

    #[test]
    fn web_of_science_records() {
        let text = "FN Clarivate Analytics Web of Science\nVR 1.0\nPT J\nAU Zhang, W\n   Smith, JA\nAF Zhang, Wei\n   Smith, John A.\nTI A single-cell atlas of the root tip reveals how\n   stem cells are kept\nSO JOURNAL OF EXPERIMENTAL BOTANY\nLA English\nDT Article\nDE root; stem cell\nID ARABIDOPSIS; NICHE\nAB Stem cells persist\n   through the life of a plant.\nPY 2020\nVL 71\nIS 12\nBP 123\nEP 130\nDI 10.1093/jxb/eraa001\nPM 33333333\nUT WOS:000600000000001\nER\n\n\
PT J\nAU Li, N\nTI An article with a number for its pages\nSO PLOS ONE\nPY 2019\nVL 14\nAR e0210000\nER\n\nEF\n";
        let papers = parse_references(text, "").unwrap();
        assert_eq!(papers.len(), 2);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str()), ("A single-cell atlas of the root tip reveals how stem cells are kept", "Zhang, Wei; Smith, John A.", "JOURNAL OF EXPERIMENTAL BOTANY"));
        assert_eq!((p.year, p.volume.as_str(), p.issue.as_str(), p.pages.as_str(), p.doi.as_str(), p.pmid.as_str(), p.abstract_text.as_str()), (Some(2020), "71", "12", "123-130", "10.1093/jxb/eraa001", "33333333", "Stem cells persist through the life of a plant."));
        assert_eq!(p.tags, vec!["root".to_string(), "stem cell".to_string()]);
        assert_eq!((papers[1].authors.as_str(), papers[1].pages.as_str()), ("Li, N", "e0210000"));
    }

    #[test]
    fn refworks_and_noteexpress_records() {
        let refworks = "RT Journal Article\nSR 1\nA1 张伟\nA1 李娜\nAD 某大学生命科学学院;\nT1 拟南芥根尖干细胞的维持\nJF 植物学报\nYR 2023\nIS 03\nVO 58\nSP 345\nOP 356\nK1 根尖;干细胞\nAB 以拟南芥根尖为材料。\nSN 1674-3466\nDS CNKI\n\nRT Dissertation/Thesis\nA1 赵六\nT1 一篇学位论文\nPB 某大学\nYR 2021\nOP 1-80\n";
        let papers = parse_references(refworks, "").unwrap();
        assert_eq!(papers.len(), 2);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str(), p.year, p.volume.as_str(), p.issue.as_str(), p.pages.as_str(), p.publication_status.as_str()), ("拟南芥根尖干细胞的维持", "张伟; 李娜", "植物学报", Some(2023), "58", "03", "345-356", "published"));
        assert_eq!((p.tags.clone(), p.abstract_text.as_str()), (vec!["根尖".to_string(), "干细胞".to_string()], "以拟南芥根尖为材料。"));
        assert_eq!((papers[1].journal.as_str(), papers[1].pages.as_str(), papers[1].publication_status.as_str()), ("某大学", "1-80", ""));

        let noteexpress = "{Reference Type}: Journal Article\n{Title}: 拟南芥根尖干细胞的维持\n{Author}: 张伟\n{Author}: 李娜\n{Author Address}: 某大学生命科学学院;\n{Journal}: 植物学报\n{Year}: 2023\n{Volume}: 58\n{Issue}: 03\n{Pages}: 345-356\n{Keywords}: 根尖;干细胞\n{Abstract}: 以拟南芥根尖为材料。\n{ISBN/ISSN}: 1674-3466\n{DOI}: 10.11983/CBB22000\n{Database Provider}: CNKI\n";
        let papers = parse_references(noteexpress, "").unwrap();
        let p = &papers[0];
        assert_eq!((papers.len(), p.title.as_str(), p.authors.as_str(), p.journal.as_str(), p.year, p.pages.as_str(), p.doi.as_str()), (1, "拟南芥根尖干细胞的维持", "张伟; 李娜", "植物学报", Some(2023), "345-356", "10.11983/cbb22000"));
        assert_eq!(p.tags, vec!["根尖".to_string(), "干细胞".to_string()]);
    }

    #[test]
    fn endnote_xml_records() {
        // A record the way EndNote writes it: every value in `<style>` runs, a word in italics a run of its own.
        let run = |text: &str| format!("<style face=\"normal\" font=\"default\" size=\"100%\">{text}</style>");
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" ?><xml><records><record><database name=\"My EndNote Library.enl\" path=\"C:\\My EndNote Library.enl\">My EndNote Library.enl</database><source-app name=\"EndNote\" version=\"20.4\">EndNote</source-app><rec-number>12</rec-number>\
             <ref-type name=\"Journal Article\">17</ref-type><contributors><authors><author>{}</author><author>{}</author></authors><secondary-authors><author>{}</author></secondary-authors></contributors>\
             <titles><title>{}<style face=\"italic\" font=\"default\" size=\"100%\">Arabidopsis</style>{}</title><secondary-title>{}</secondary-title></titles><periodical><full-title>{}</full-title></periodical>\
             <pages>123-30</pages><volume>{}</volume><number>7838</number><keywords><keyword>{}</keyword><keyword>{}</keyword></keywords><dates><year>{}</year><pub-dates><date>Dec 16</date></pub-dates></dates>\
             <accession-num>33333333</accession-num><abstract>{}</abstract><notes>{}</notes><research-notes>{}</research-notes>\
             <urls><related-urls><url>{}</url></related-urls><pdf-urls><url>internal-pdf://0123456789/Zhang-2020.pdf</url></pdf-urls></urls><electronic-resource-num>{}</electronic-resource-num></record>\
             <record><ref-type name=\"Book\">6</ref-type><titles><title/></titles></record></records></xml>",
            run("Zhang, Wei"), run("Smith, John A."), run("An Editor"), run("A root atlas of "), run(" &amp; rice"), run("Nature"), run("Nature"), run("588"), run("Root"), run("Stem cell"), run("2020"),
            run("Stem cells persist.&#xD;Here we profile them."), run("read twice"), run("for the review"), run("https://www.nature.com/articles/s41586-020-00000-1"), run("10.1038/s41586-020-00000-1"));
        let papers = parse_references(&text, "").unwrap();
        assert_eq!(papers.len(), 1);
        let p = &papers[0];
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.journal.as_str()), ("A root atlas of Arabidopsis & rice", "Zhang, Wei; Smith, John A.", "Nature"));
        assert_eq!((p.volume.as_str(), p.issue.as_str(), p.pages.as_str(), p.year, p.doi.as_str(), p.pmid.as_str(), p.publication_status.as_str()), ("588", "7838", "123-130", Some(2020), "10.1038/s41586-020-00000-1", "33333333", "published"));
        assert_eq!((p.abstract_text.as_str(), p.notes.as_str(), p.url.as_str()), ("Stem cells persist. Here we profile them.", "read twice\n\nfor the review", "https://www.nature.com/articles/s41586-020-00000-1"));
        assert_eq!(p.tags, vec!["Root".to_string(), "Stem cell".to_string()]);

        // What this app writes for EndNote comes back as it went.
        let mine = Paper { title: "单细胞图谱 <root> & shoot".into(), authors: "张伟; Smith, John A.".into(), journal: "Nature Plants".into(), year: Some(2024), volume: "10".into(), issue: "3".into(), pages: "357-362".into(), doi: "10.1000/abc_1".into(), pmid: "12345678".into(), abstract_text: "Line one.".into(), tags: vec!["root".into()], ..Default::default() };
        let back = parse_references(&crate::export::endnote_xml(&[&mine]), "").unwrap();
        let b = &back[0];
        assert_eq!((back.len(), &b.title, &b.authors, &b.journal, b.year, &b.volume, &b.issue, &b.pages, &b.doi, &b.pmid, &b.abstract_text, &b.tags), (1, &mine.title, &mine.authors, &mine.journal, mine.year, &mine.volume, &mine.issue, &mine.pages, &mine.doi, &mine.pmid, &mine.abstract_text, &mine.tags));
    }

    #[test]
    fn endnote_library_records() {
        // The table as EndNote 20 writes it into a library.
        const TABLE: &str = "CREATE TABLE enl_refs(id INTEGER PRIMARY KEY AUTOINCREMENT,trash_state INTEGER NOT NULL DEFAULT 0,text_styles TEXT NOT NULL DEFAULT \"\",reference_type INTEGER NOT NULL DEFAULT 0,author TEXT NOT NULL DEFAULT \"\",year TEXT NOT NULL DEFAULT \"\",title TEXT NOT NULL DEFAULT \"\",pages TEXT NOT NULL DEFAULT \"\",secondary_title TEXT NOT NULL DEFAULT \"\",volume TEXT NOT NULL DEFAULT \"\",number TEXT NOT NULL DEFAULT \"\",number_of_volumes TEXT NOT NULL DEFAULT \"\",secondary_author TEXT NOT NULL DEFAULT \"\",place_published TEXT NOT NULL DEFAULT \"\",publisher TEXT NOT NULL DEFAULT \"\",subsidiary_author TEXT NOT NULL DEFAULT \"\",edition TEXT NOT NULL DEFAULT \"\",keywords TEXT NOT NULL DEFAULT \"\",type_of_work TEXT NOT NULL DEFAULT \"\",date TEXT NOT NULL DEFAULT \"\",abstract TEXT NOT NULL DEFAULT \"\",label TEXT NOT NULL DEFAULT \"\",url TEXT NOT NULL DEFAULT \"\",tertiary_title TEXT NOT NULL DEFAULT \"\",tertiary_author TEXT NOT NULL DEFAULT \"\",notes TEXT NOT NULL DEFAULT \"\",isbn TEXT NOT NULL DEFAULT \"\",custom_1 TEXT NOT NULL DEFAULT \"\",custom_2 TEXT NOT NULL DEFAULT \"\",custom_3 TEXT NOT NULL DEFAULT \"\",custom_4 TEXT NOT NULL DEFAULT \"\",alternate_title TEXT NOT NULL DEFAULT \"\",accession_number TEXT NOT NULL DEFAULT \"\",call_number TEXT NOT NULL DEFAULT \"\",short_title TEXT NOT NULL DEFAULT \"\",custom_5 TEXT NOT NULL DEFAULT \"\",custom_6 TEXT NOT NULL DEFAULT \"\",section TEXT NOT NULL DEFAULT \"\",original_publication TEXT NOT NULL DEFAULT \"\",reprint_edition TEXT NOT NULL DEFAULT \"\",reviewed_item TEXT NOT NULL DEFAULT \"\",author_address TEXT NOT NULL DEFAULT \"\",caption TEXT NOT NULL DEFAULT \"\",custom_7 TEXT NOT NULL DEFAULT \"\",electronic_resource_number TEXT NOT NULL DEFAULT \"\",translated_author TEXT NOT NULL DEFAULT \"\",translated_title TEXT NOT NULL DEFAULT \"\",name_of_database TEXT NOT NULL DEFAULT \"\",database_provider TEXT NOT NULL DEFAULT \"\",research_notes TEXT NOT NULL DEFAULT \"\",language TEXT NOT NULL DEFAULT \"\",access_date TEXT NOT NULL DEFAULT \"\",last_modified_date TEXT NOT NULL DEFAULT \"\",record_properties TEXT NOT NULL DEFAULT \"\",added_to_library INTEGER NOT NULL DEFAULT 0,record_last_updated INTEGER NOT NULL DEFAULT 0,reserved3 INTEGER NOT NULL DEFAULT 0,fulltext_downloads TEXT NOT NULL DEFAULT \"\",read_status TEXT NOT NULL DEFAULT \"\",rating TEXT NOT NULL DEFAULT \"\",reserved7 TEXT NOT NULL DEFAULT \"\",reserved8 TEXT NOT NULL DEFAULT \"\",reserved9 TEXT NOT NULL DEFAULT \"\",reserved10 TEXT NOT NULL DEFAULT \"\")";
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(TABLE).unwrap();
        let add = "INSERT INTO enl_refs (trash_state, reference_type, author, year, title, pages, secondary_title, volume, number, keywords, date, url, electronic_resource_number, accession_number, abstract, notes, research_notes) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)";
        // A record from PubMed as EndNote keeps it: every list a line each, ended by `\r`, the MeSH headings before the authors' keywords.
        db.execute(add, rusqlite::params![0, 0, "Bely, A. E.\rNyberg, K. G.", "2010", "Evolution of animal regeneration: re-emergence of a field", "161-70", "Trends Ecol Evol", "25", "3", "Animals\r*Regeneration/physiology\rGenome, Plant\rplanarian\rstem cells", "Mar", "https://www.ncbi.nlm.nih.gov/pubmed/19800144\rhttps://example.org/second", "10.1016/j.tree.2009.08.005", "19800144", "Regeneration is widespread.\rIt is old.", "read twice", "for the review"]).unwrap();
        // A book section with a single-word author as EndNote writes one (`Madhu,`) and no volume; a web page with only a link; one in EndNote's trash.
        db.execute(add, rusqlite::params![0, 7, "Madhu,\rKaur, Amandeep", "2023", "Role of somatic embryogenesis receptor-like kinase family in plants", "149-166", "Plant Receptor-Like Kinases", "", "", "Cytokinin oxidase/dehydrogenase\rSERK", "2023/01/01/", "", "10.1016/b978-0-323-90594-7.00015-6", "", "", "", ""]).unwrap();
        db.execute(add, rusqlite::params![0, 16, "Smit, A. F. A.", "2013-2015", "RepeatMasker Open-4.0", "", "", "", "", "", "", "http://www.repeatmasker.org", "", "", "", "", ""]).unwrap();
        db.execute(add, rusqlite::params![1, 0, "Gone, A.", "2020", "Thrown away", "", "", "", "", "", "", "", "", "", "", "", ""]).unwrap();
        db.execute(add, rusqlite::params![0, 0, "", "2020", "", "", "", "", "", "", "", "", "", "", "", "", ""]).unwrap();
        let bytes = db.serialize(rusqlite::MAIN_DB).unwrap().to_vec();

        let papers = parse_reference_file(&bytes, "导入 · a.enl").unwrap();
        assert_eq!(papers.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Evolution of animal regeneration: re-emergence of a field", "Role of somatic embryogenesis receptor-like kinase family in plants", "RepeatMasker Open-4.0"]);
        let p = &papers[0];
        assert_eq!((p.authors.as_str(), p.journal.as_str(), p.volume.as_str(), p.issue.as_str(), p.pages.as_str(), p.year, p.doi.as_str(), p.pmid.as_str(), p.publication_status.as_str(), p.source.as_str()), ("Bely, A. E.; Nyberg, K. G.", "Trends Ecol Evol", "25", "3", "161-170", Some(2010), "10.1016/j.tree.2009.08.005", "19800144", "published", "导入 · a.enl"));
        assert_eq!((p.url.as_str(), p.abstract_text.as_str(), p.notes.as_str(), &p.tags), ("https://www.ncbi.nlm.nih.gov/pubmed/19800144", "Regeneration is widespread.\nIt is old.", "read twice\n\nfor the review", &vec!["planarian".to_string(), "stem cells".to_string()]));
        assert_eq!((papers[1].authors.as_str(), papers[1].journal.as_str(), papers[1].year, papers[1].publication_status.as_str()), ("Madhu; Kaur, Amandeep", "Plant Receptor-Like Kinases", Some(2023), "published"));
        // MeSH headings are left out of the tags only where PubMed put them: this record has no PMID.
        assert_eq!(papers[1].tags, ["Cytokinin oxidase/dehydrogenase", "SERK"]);
        assert_eq!((papers[2].url.as_str(), papers[2].year, papers[2].publication_status.as_str()), ("http://www.repeatmasker.org", Some(2013), ""));

        // A library EndNote 2025 has saved: the same table named `refs`, beside tables whose collations and triggers only EndNote defines.
        let current = rusqlite::Connection::open_in_memory().unwrap();
        current.execute_batch(&TABLE.replace("enl_refs", "refs")).unwrap();
        current.execute(&add.replace("enl_refs", "refs"), rusqlite::params![0, 0, "Reddien, P. W.", "2018", "The Cellular and Molecular Basis for Planarian Regeneration", "327-345", "Cell", "175", "2", "", "", "", "10.1016/j.cell.2018.09.021", "30290140", "", "", ""]).unwrap();
        current.execute_batch("CREATE TABLE refs_ord(ro_id INTEGER PRIMARY KEY, ro_key_2 TEXT); CREATE TRIGGER refs__refs_ord_AI AFTER INSERT ON refs BEGIN INSERT INTO refs_ord (ro_id, ro_key_2) VALUES (new.id, EN_MAKE_SORT_KEY(new.author, 2, 12)); END;").unwrap();
        let read = parse_reference_file(&current.serialize(rusqlite::MAIN_DB).unwrap(), "").unwrap();
        assert_eq!((read.len(), read[0].doi.as_str(), read[0].year), (1, "10.1016/j.cell.2018.09.021", Some(2018)));

        // Another SQLite database is not taken for one, and a text file is read as text still.
        let other = rusqlite::Connection::open_in_memory().unwrap();
        other.execute_batch("CREATE TABLE items (id INTEGER)").unwrap();
        assert!(parse_reference_file(&other.serialize(rusqlite::MAIN_DB).unwrap(), "").unwrap_err().contains("不是 EndNote 文库"));
        assert_eq!(parse_reference_file(b"TY  - JOUR\nTI  - Plain\nER  -\n", "").unwrap()[0].title, "Plain");
    }

    #[test]
    fn csl_json_records() {
        let text = r#"[{"id": "zhang2020", "type": "article-journal", "title": "A root atlas", "container-title": "Nature", "volume": "588", "page": "123-130", "DOI": "10.1038/s41586-020-00000-1",
            "author": [{"family": "Zhang", "given": "Wei"}, {"family": "Smith", "given": "John A."}], "issued": {"date-parts": [[2020, 12, 16]]}}, {"id": "untitled", "type": "book"}, 7]"#;
        let papers = parse_references(text, "").unwrap();
        assert_eq!(papers.len(), 1);
        assert_eq!((papers[0].title.as_str(), papers[0].authors.as_str(), papers[0].journal.as_str(), papers[0].year, papers[0].doi.as_str()), ("A root atlas", "Zhang, Wei; Smith, John A.", "Nature", Some(2020), "10.1038/s41586-020-00000-1"));
        // One record alone, and a list under `items`.
        assert_eq!(parse_references(r#"{"type": "article-journal", "title": "Alone"}"#, "").unwrap()[0].title, "Alone");
        assert_eq!(parse_references(r#"{"items": [{"title": "Listed"}]}"#, "").unwrap()[0].title, "Listed");
    }

    #[test]
    fn folder_levels_become_tags() {
        let root = std::env::temp_dir().join(format!("wisp-folder-{}", crate::model::new_id("T")));
        for dir in ["植物/光合", "植物/.cache", ".hidden", "空的", "Methods/Methods"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["top.PDF", "notes.txt", "植物/a.pdf", "植物/光合/b.pdf", "植物/光合/c.txt", "植物/.cache/d.pdf", ".hidden/e.pdf", "Methods/Methods/f.pdf", "植物/.g.pdf"] {
            std::fs::write(root.join(file), b"%PDF-1.4").unwrap();
        }
        let found: Vec<(String, Vec<String>)> = folder_pdfs(&root).into_iter().map(|(path, tags)| (path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), tags)).collect();
        let tags = |list: &[&str]| list.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(found, vec![
            ("Methods/Methods/f.pdf".to_string(), tags(&["Methods"])),
            ("top.PDF".to_string(), tags(&[])),
            ("植物/a.pdf".to_string(), tags(&["植物"])),
            ("植物/光合/b.pdf".to_string(), tags(&["植物", "光合"])),
        ]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bibtex_entries() {
        let text = r#"
% a comment
@string{np = "Nature Plants"}
@article{zhang2024, title = {{Single-cell} atlas of {A}rabidopsis \& rice},
  author = "Zhang, Wei and M{\"u}ller, J\'an and others",
  journal = {Nature Plants}, year = 2024, doi = {https://doi.org/10.1000/ABC_1},
  volume = 10, number = {3}, pages = {357--362},
  keywords = {root, atlas; root},
  abstract = {Line one
     line two.}
}
@misc{pre, title="A preprint", author={Li, Na}, eprinttype={arXiv}, date={2023-05-01}}
@article{untitled, author={Nobody}}
"#;
        let papers = parse_bibtex(text);
        assert_eq!(papers.len(), 2);
        let p = &papers[0];
        assert_eq!(p.title, "Single-cell atlas of Arabidopsis & rice");
        assert_eq!(p.authors, "Zhang, Wei; Müller, Ján");
        assert_eq!((p.journal.as_str(), p.year, p.doi.as_str()), ("Nature Plants", Some(2024), "10.1000/abc_1"));
        assert_eq!((p.volume.as_str(), p.issue.as_str(), p.pages.as_str()), ("10", "3", "357-362"));
        assert_eq!(p.tags, ["root", "atlas"]);
        assert_eq!(p.abstract_text, "Line one line two.");
        assert_eq!(p.publication_status, "published");
        assert_eq!((papers[1].publication_status.as_str(), papers[1].year), ("preprint", Some(2023)));
    }

    #[test]
    fn export_then_import() {
        let mut original = Paper { title: "Cost of 100% {braces} & more_stuff".into(), authors: "Smith, Alice; Jones, Bob".into(), journal: "J. Tests".into(), volume: "7".into(), issue: "S1".into(), pages: "12-19".into(), year: Some(2020), doi: "10.1000/x_y".into(), ..Default::default() };
        original.normalize();
        let read = parse_bibtex(&crate::export::bibtex(&[&original]));
        assert_eq!(read.len(), 1);
        assert_eq!((read[0].title.as_str(), read[0].authors.as_str(), read[0].doi.as_str()), ("Cost of 100% {braces} & more_stuff", "Smith, Alice; Jones, Bob", "10.1000/x_y"));
        assert_eq!((read[0].volume.as_str(), read[0].issue.as_str(), read[0].pages.as_str()), ("7", "S1", "12-19"));
    }

    #[test]
    fn ris_records() {
        let text = "TY  - JOUR\nTI  - Root cell atlas\nAU  - Zhang, Wei\nAU  - Li, Na\nJO  - Plant Cell\nVL  - 34\nIS  - 2\nSP  - 101\nEP  - 15\nPY  - 2022/03/01\nDO  - 10.1000/ris\nAB  - First line\nsecond line\nKW  - root\nKW  - atlas\nER  - \n\nTY  - UNPB\nT1  - Draft\nER  - \n";
        let papers = parse_references(text, "RIS 导入").unwrap();
        assert_eq!(papers.len(), 2);
        assert_eq!(papers[0].authors, "Zhang, Wei; Li, Na");
        assert_eq!((papers[0].year, papers[0].doi.as_str(), papers[0].abstract_text.as_str()), (Some(2022), "10.1000/ris", "First line second line"));
        assert_eq!(papers[0].tags, ["root", "atlas"]);
        // The last page written short is read in full.
        assert_eq!((papers[0].volume.as_str(), papers[0].issue.as_str(), papers[0].pages.as_str()), ("34", "2", "101-115"));
        assert_eq!(papers[1].publication_status, "preprint");
        assert_eq!(papers[1].source, "RIS 导入");
        assert!(parse_references("just words", "x").is_err());
    }

    #[test]
    fn odd_doi_fields() {
        // EndNote writes the publisher's page as the DOI (issue 350): no DOI, the page kept as the link.
        let nature = "http://www.nature.com/nmeth/journal/vaop/ncurrent/abs/nmeth.3696.html#supplementary-information";
        let text = format!("TY  - JOUR\nTI  - Page as DOI\nDO  - {nature}\nER  - \n\
            TY  - JOUR\nTI  - Page as DOI, own link\nDO  - {nature}\nUR  - https://example.org/own\nER  - \n\
            TY  - JOUR\nTI  - Word beside it\nDO  - 10.1038/NMETH.3696 [doi]\nER  - \n\
            TY  - JOUR\nTI  - Link with a DOI\nDO  - https://onlinelibrary.wiley.com/doi/full/10.1111/nph.17000\nER  - \n\
            TY  - JOUR\nTI  - DOI only in the link\nUR  - https://onlinelibrary.wiley.com/doi/10.1111/nph.18000\nAN  - PMID: 12345\nER  - \n\
            TY  - JOUR\nTI  - Two DOI lines\nDO  - 10.1000/kept\nDO  - n/a\nAN  - PMID: none\nER  - \n");
        let papers = parse_ris(&text);
        let read: Vec<(&str, &str, &str)> = papers.iter().map(|p| (p.doi.as_str(), p.url.as_str(), p.pmid.as_str())).collect();
        assert_eq!(read, [
            ("", nature, ""),
            ("", "https://example.org/own", ""),
            ("10.1038/nmeth.3696", "", ""),
            ("10.1111/nph.17000", "https://onlinelibrary.wiley.com/doi/full/10.1111/nph.17000", ""),
            ("10.1111/nph.18000", "https://onlinelibrary.wiley.com/doi/10.1111/nph.18000", "12345"),
            ("10.1000/kept", "", ""),
        ]);
        let bib = format!("@article{{a, title = {{Page as DOI}}, doi = {{{nature}}}, pmid = {{n/a}}}}\n@article{{b, title = {{Labelled}}, doi = {{doi: 10.1000/b}}, pmid = {{PMID: 678}}, url = {{https://example.org/b}}}}");
        let papers = parse_bibtex(&bib);
        assert_eq!((papers[0].doi.as_str(), papers[0].url.as_str(), papers[0].pmid.as_str()), ("", nature, ""));
        assert_eq!((papers[1].doi.as_str(), papers[1].url.as_str(), papers[1].pmid.as_str()), ("10.1000/b", "https://example.org/b", "678"));
        for mut paper in papers {
            paper.normalize();
            assert_eq!(paper.validate(), Ok(()));
        }
    }
}
