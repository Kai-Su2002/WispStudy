//! BibTeX, EndNote XML and CSV writers.

use crate::model::{FieldDef, Paper, clean_strings};
use std::collections::HashMap;

/// The papers as `@article` entries. Titles are brace-protected so BibTeX
/// styles keep their capitalisation; authors stored as "A; B" become
/// "A and B". Keys are author-year-word and get a letter suffix on collision.
/// Tags and custom field values go into `keywords`.
pub fn bibtex(papers: &[&Paper]) -> String {
    let mut used: HashMap<String, usize> = HashMap::new();
    let keys: Vec<String> = papers
        .iter()
        .map(|p| {
            let base = bib_key(p);
            let n = used.entry(base.clone()).or_default();
            *n += 1;
            // a … z for the second to the 27th paper of a key, then numbers: no two share a key, however many there are.
            match *n { 1 => base, 2..=27 => format!("{base}{}", (b'a' + (*n - 2) as u8) as char), n => format!("{base}{n}") }
        })
        .collect();
    bibtex_keyed(&keys.iter().map(String::as_str).zip(papers.iter().copied()).collect::<Vec<_>>())
}

/// The same with the keys given: those a manuscript cites the papers by (`cite::bibtex`).
pub fn bibtex_keyed(papers: &[(&str, &Paper)]) -> String {
    let mut out = String::new();
    for &(key, p) in papers {
        let year = p.year.map(|y| y.to_string()).unwrap_or_default();
        let mut fields: Vec<(&str, String)> = vec![
            ("title", format!("{{{}}}", bib_escape(&p.title))),
            ("author", bib_escape(&bib_authors(&p.authors))),
            ("journal", bib_escape(&p.journal)),
            ("volume", bib_escape(&p.volume)),
            ("number", bib_escape(&p.issue)),
            ("pages", bib_escape(&p.pages.replace('-', "--"))),
            ("year", year),
            ("doi", bib_escape(&p.doi)),
        ];
        if !p.doi.is_empty() {
            fields.push(("url", format!("https://doi.org/{}", bib_escape(&p.doi))));
        } else if !p.url.is_empty() {
            fields.push(("url", bib_escape(&p.url)));
        }
        if !p.pmid.is_empty() { fields.push(("pmid", bib_escape(&p.pmid))) }
        if p.publication_status == "preprint" { fields.push(("note", "Preprint".into())) }
        let keywords = clean_strings(p.tags.iter().chain(p.fields.values().flatten()));
        if !keywords.is_empty() { fields.push(("keywords", bib_escape(&keywords.join(", ")))) }
        if !p.abstract_text.is_empty() {
            fields.push(("abstract", bib_escape(&p.abstract_text.split_whitespace().collect::<Vec<_>>().join(" "))));
        }
        out.push_str(&format!("@article{{{key},\n"));
        for (name, value) in fields {
            if value.is_empty() || value == "{}" { continue }
            out.push_str(&format!("  {name} = {{{value}}},\n"));
        }
        out.push_str("}\n\n");
    }
    out
}

fn ascii_key(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// "surname2024word": the first author, the year and the first title word
/// longer than three letters, ASCII only.
fn bib_key(p: &Paper) -> String {
    let mut surname = crate::model::author_names(&p.authors).first().map(|(family, _)| ascii_key(family)).unwrap_or_default();
    if surname.is_empty() { surname = "anon".into() }
    let word = p.title.split_whitespace().map(ascii_key).find(|w| w.len() > 3).unwrap_or_default();
    format!("{surname}{}{word}", p.year.map(|y| y.to_string()).unwrap_or_default()).to_lowercase()
}

/// "A; B" → "A and B".
fn bib_authors(authors: &str) -> String {
    author_list(authors).join(" and ")
}

/// The names one by one. A comma-separated list is split only when every
/// piece holds several words, so "Smith, Alice" stays one name while
/// "Alice Smith, Bob Jones" becomes two.
fn author_list(authors: &str) -> Vec<String> {
    let mut sep = ';';
    if !authors.contains(';') && !authors.contains(" and ") && authors.contains(',') {
        sep = ',';
        if authors.split(',').any(|piece| piece.split_whitespace().count() < 2) { sep = ';' }
    }
    // `Bono M` would be read by BibTeX and EndNote alike as a given name and the family name M: written `Bono, M`.
    let names = authors.split(sep).map(str::trim).filter(|n| !n.is_empty()).collect::<Vec<_>>().join("; ");
    crate::model::family_first(&names).split("; ").filter(|n| !n.is_empty()).map(String::from).collect()
}

/// Protect the characters BibTeX and LaTeX treat specially.
fn bib_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.trim().chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            _ => out.push(c),
        }
    }
    out
}

/// The papers as EndNote XML, which EndNote takes in through File › Import ›
/// File with the import option "EndNote generated XML". EndNote's own `.enl`
/// library is no file another program can write: it is a database whose
/// sort keys and collations are EndNote's own code, mirrored and indexed in
/// the `.Data` folder beside it, so a library is what EndNote makes of this.
/// Every paper is a Journal Article (17), its fields where EndNote's own
/// export puts them (Zotero's too): the DOI in `electronic-resource-num`,
/// the PMID in `accession-num` (as EndNote's PubMed filter does), the
/// journal both as `secondary-title` and `periodical/full-title`. Tags and
/// custom field values are keywords, as in `bibtex`.
pub fn endnote_xml(papers: &[&Paper]) -> String {
    endnote_xml_labelled(&papers.iter().map(|&p| ("", p)).collect::<Vec<_>>())
}

/// The same with a label for each paper: the key a manuscript cites it by
/// (`cite::endnote`), written in EndNote's Label field; an empty one is left out.
pub fn endnote_xml_labelled(papers: &[(&str, &Paper)]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xml><records>");
    for &(label, p) in papers {
        out.push_str("<record><database name=\"Wisp Study\">Wisp Study</database><source-app name=\"Wisp Study\">Wisp Study</source-app>");
        out.push_str(&endnote_fields(label, p));
        out.push_str("</record>");
    }
    out.push_str("</records></xml>\n");
    out
}

/// What a `<record>` of EndNote's says of a paper, from its kind on: the children that follow the record's
/// number and library in EndNote's DTD, in its order. The XML export's records and the ones a citation field
/// of a Word file carries (`endnote::record`) are the same from here.
pub(crate) fn endnote_fields(label: &str, p: &Paper) -> String {
    // Children in the order of EndNote's DTD.
    let mut out = String::from("<ref-type name=\"Journal Article\">17</ref-type>");
    let authors = author_list(&p.authors);
    if !authors.is_empty() {
        out.push_str("<contributors><authors>");
        for name in &authors { en_element(&mut out, "author", &en_line(name)) }
        out.push_str("</authors></contributors>");
    }
    let (title, journal) = (en_line(&p.title), en_line(&p.journal));
    if !title.is_empty() || !journal.is_empty() {
        out.push_str("<titles>");
        en_element(&mut out, "title", &title);
        en_element(&mut out, "secondary-title", &journal);
        out.push_str("</titles>");
    }
    if !journal.is_empty() {
        out.push_str("<periodical>");
        en_element(&mut out, "full-title", &journal);
        out.push_str("</periodical>");
    }
    en_element(&mut out, "pages", &en_line(&p.pages));
    en_element(&mut out, "volume", &en_line(&p.volume));
    en_element(&mut out, "number", &en_line(&p.issue));
    let keywords = clean_strings(p.tags.iter().chain(p.fields.values().flatten()));
    if !keywords.is_empty() {
        out.push_str("<keywords>");
        for keyword in &keywords { en_element(&mut out, "keyword", &en_line(keyword)) }
        out.push_str("</keywords>");
    }
    if let Some(year) = p.year {
        out.push_str("<dates>");
        en_element(&mut out, "year", &year.to_string());
        out.push_str("</dates>");
    }
    en_element(&mut out, "accession-num", &en_line(&p.pmid));
    en_element(&mut out, "electronic-resource-num", &en_line(&p.doi));
    // Paragraphs kept: EndNote writes a line break as a carriage return.
    let paragraphs: Vec<String> = p.abstract_text.lines().map(en_line).filter(|line| !line.is_empty()).collect();
    en_element(&mut out, "abstract", &paragraphs.join("\r"));
    en_element(&mut out, "label", &en_line(label));
    if p.publication_status == "preprint" { en_element(&mut out, "notes", "Preprint") }
    let url = if !p.doi.trim().is_empty() { format!("https://doi.org/{}", p.doi.trim()) } else { en_line(&p.url) };
    if !url.is_empty() {
        out.push_str("<urls><related-urls>");
        en_element(&mut out, "url", &url);
        out.push_str("</related-urls></urls>");
    }
    out
}

/// One line of text: runs of white space, line breaks among them, made one space.
fn en_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `<name>value</name>`, nothing when the value is empty. The value is
/// escaped for XML; a character XML 1.0 cannot hold is left out, and a
/// carriage return is written `&#xD;`, as EndNote writes its line breaks.
pub(crate) fn en_element(out: &mut String, name: &str, value: &str) {
    if value.is_empty() { return }
    out.push_str(&format!("<{name}>"));
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            '\t' | '\n' => out.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
    out.push_str(&format!("</{name}>"));
}

/// RFC 4180 CSV with CRLF line ends and a UTF-8 BOM, so spreadsheets open it
/// correctly. A cell starting with a formula character gets an apostrophe in
/// front so no spreadsheet evaluates it.
pub fn csv_table(header: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::from("\u{FEFF}");
    let mut write = |row: &[String], guard: bool| {
        let cells: Vec<String> = row
            .iter()
            .map(|cell| {
                let cell = if guard && cell.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{cell}") } else { cell.clone() };
                if cell.contains([',', '"', '\n', '\r']) { format!("\"{}\"", cell.replace('"', "\"\"")) } else { cell }
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    };
    write(header, false);
    for row in rows {
        write(row, true);
    }
    out
}

/// One row per paper; multi-valued cells are joined by "; ". Each custom
/// field is a column named after it.
pub fn papers_csv(papers: &[&Paper], fields: &[FieldDef]) -> String {
    let mut header: Vec<String> = ["id", "title", "authors", "journal", "volume", "issue", "pages", "year", "doi", "pmid", "url", "publication_status", "screening", "screening_reason", "reading", "fulltext", "starred", "tags"].map(String::from).to_vec();
    header.extend(fields.iter().map(|f| f.name.clone()));
    header.extend(["notes", "abstract", "source", "added_at"].map(String::from));
    let rows: Vec<Vec<String>> = papers
        .iter()
        .map(|p| {
            let mut row = vec![
                p.id.clone(), p.title.clone(), p.authors.clone(), p.journal.clone(), p.volume.clone(), p.issue.clone(), p.pages.clone(), p.year.map(|y| y.to_string()).unwrap_or_default(),
                p.doi.clone(), p.pmid.clone(), p.url.clone(), p.publication_status.clone(), p.screening.clone(), p.screening_reason.clone(),
                p.reading.clone(), p.fulltext.clone(), if p.starred { "yes".into() } else { String::new() }, p.tags.join("; "),
            ];
            row.extend(fields.iter().map(|f| p.fields.get(&f.id).map(|v| v.join("; ")).unwrap_or_default()));
            row.extend([p.notes.clone(), p.abstract_text.clone(), p.source.clone(), p.added_at.clone()]);
            row
        })
        .collect();
    csv_table(&header, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FieldKind;

    fn paper() -> Paper {
        Paper {
            id: "P-1".into(),
            title: "Single-cell atlas of Arabidopsis & rice roots".into(),
            authors: "Zhang, Wei; O'Brien, Ann".into(),
            journal: "Nature Plants".into(),
            year: Some(2024),
            doi: "10.1000/abc_1".into(),
            tags: vec!["root".into()],
            fields: [("F1".to_string(), vec!["Arabidopsis thaliana".to_string()])].into(),
            ..Default::default()
        }
    }

    #[test]
    fn bibtex_entry() {
        let p = paper();
        let text = bibtex(&[&p, &p]);
        assert!(text.starts_with("@article{zhang2024singlecell,\n  title = {{Single-cell atlas of Arabidopsis \\& rice roots}},\n  author = {Zhang, Wei and O'Brien, Ann},\n  journal = {Nature Plants},\n  year = {2024},\n  doi = {10.1000/abc\\_1},\n  url = {https://doi.org/10.1000/abc\\_1},\n  keywords = {root, Arabidopsis thaliana},\n}\n"), "{text}");
        assert!(text.contains("@article{zhang2024singlecella,"));
        let placed = Paper { volume: "10".into(), issue: "3".into(), pages: "357-362".into(), ..paper() };
        assert!(bibtex(&[&placed]).contains("  journal = {Nature Plants},\n  volume = {10},\n  number = {3},\n  pages = {357--362},\n  year = {2024},\n"));
        // However many papers share a key, no two entries do.
        let many = bibtex(&vec![&p; 300]);
        assert!(many.contains("@article{zhang2024singlecellz,") && many.contains("@article{zhang2024singlecell28,") && many.matches("@article{zhang2024singlecell300,").count() == 1);
    }

    #[test]
    fn endnote_record() {
        let p = Paper { volume: "10".into(), issue: "3".into(), pages: "357-362".into(), pmid: "38000001".into(), abstract_text: "Background: roots\n\n  grow.\nResults:\tmore <cells>.\u{1}".into(), ..paper() };
        let text = endnote_xml(&[&p]);
        assert_eq!(text, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xml><records><record><database name=\"Wisp Study\">Wisp Study</database><source-app name=\"Wisp Study\">Wisp Study</source-app><ref-type name=\"Journal Article\">17</ref-type><contributors><authors><author>Zhang, Wei</author><author>O'Brien, Ann</author></authors></contributors><titles><title>Single-cell atlas of Arabidopsis &amp; rice roots</title><secondary-title>Nature Plants</secondary-title></titles><periodical><full-title>Nature Plants</full-title></periodical><pages>357-362</pages><volume>10</volume><number>3</number><keywords><keyword>root</keyword><keyword>Arabidopsis thaliana</keyword></keywords><dates><year>2024</year></dates><accession-num>38000001</accession-num><electronic-resource-num>10.1000/abc_1</electronic-resource-num><abstract>Background: roots&#xD;grow.&#xD;Results: more &lt;cells&gt;.</abstract><urls><related-urls><url>https://doi.org/10.1000/abc_1</url></related-urls></urls></record></records></xml>\n");
        // What a record lacks is left out, not written empty; a name ending in initials is turned family first, as EndNote reads it.
        let bare = Paper { title: "单细胞图谱".into(), authors: "Bono M; 张伟".into(), url: "https://example.org/a?b=1&c=2".into(), publication_status: "preprint".into(), ..Default::default() };
        let text = endnote_xml_labelled(&[("Bono2024", &bare), ("", &p)]);
        assert!(text.contains("<record><database name=\"Wisp Study\">Wisp Study</database><source-app name=\"Wisp Study\">Wisp Study</source-app><ref-type name=\"Journal Article\">17</ref-type><contributors><authors><author>Bono, M</author><author>张伟</author></authors></contributors><titles><title>单细胞图谱</title></titles><label>Bono2024</label><notes>Preprint</notes><urls><related-urls><url>https://example.org/a?b=1&amp;c=2</url></related-urls></urls></record><record>"), "{text}");
        assert_eq!(text.matches("<record>").count(), 2);
        assert_eq!(text.matches("<label>").count(), 1);
    }

    #[test]
    fn author_splitting() {
        assert_eq!(bib_authors("Smith, Alice"), "Smith, Alice");
        assert_eq!(bib_authors("Alice Smith, Bob Jones"), "Alice Smith and Bob Jones");
        assert_eq!(bib_authors("A B; C D"), "A B and C D");
        assert_eq!(bib_authors("Bono M; de Melo AV"), "Bono, M and de Melo, AV");
    }

    #[test]
    fn csv_guards_formulas_and_quotes() {
        let mut p = paper();
        p.title = "=SUM(A1), \"quoted\"".into();
        let fields = [FieldDef { id: "F1".into(), name: "物种".into(), kind: FieldKind::Tags, ..Default::default() }];
        let text = papers_csv(&[&p], &fields);
        assert!(text.starts_with("\u{FEFF}id,title,"));
        assert!(text.contains(",物种,notes,"));
        assert!(text.contains("\"'=SUM(A1), \"\"quoted\"\"\""));
        assert!(text.contains(",Arabidopsis thaliana,"));
        assert!(text.ends_with("\r\n"));
    }
}
