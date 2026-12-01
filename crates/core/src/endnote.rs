//! A manuscript handed to EndNote: its citations as the fields of EndNote's Word plug-in (Cite While You
//! Write), and the works it cites as a library file to open beside it (#479, #478). The way back of
//! `restyle`'s reading of such fields and of `import::parse_endnote_library`.
//!
//! What EndNote's fields are was read off files Word wrote with EndNote 20 and X7 (the ones `restyle` names,
//! and one with a table and a footnote attached to #439), not guessed:
//!
//! - A citation is a field `ADDIN EN.CITE <EndNote><Cite>…</Cite>…</EndNote>`, a `<Cite>` for each work:
//!   `<Author>`, `<Year>` and `<RecNum>` say which, `<DisplayText>` in the first one is the words the field
//!   shows, and `<record>` is the work itself as EndNote's XML says a record, with its number
//!   (`<rec-number>`) and the library it is of (`<foreign-keys><key app="EN" db-id="…">`). The records are
//!   what EndNote calls the travelling library: a reader whose own library lacks a work formats it from the
//!   file. Its text is XML, written into the field's code escaped once more.
//! - A citation too long for a code (EndNote X7 wrote 2990 bytes so, EndNote 20 wrote 1986 into the code)
//!   has the bare code `ADDIN EN.CITE` and its XML in base 64 in the data of the field's opening mark
//!   (`w:fldData`), and once more in a field `ADDIN EN.CITE.DATA` inside the code (`docx::Coded::data`).
//! - The reference list is one field, `ADDIN EN.REFLIST`, around its paragraphs.
//! - The style and the libraries are document variables (`EN.Layout`, `EN.Libraries`, `EN.InstantFormat` in
//!   `word/settings.xml`). None are written: a file that came from EndNote keeps its own, and for any other
//!   EndNote formats with the style chosen in it, as it does a citation pasted into a new document.
//!
//! A work is to EndNote its number in a library. One that came here in a field of a Word file keeps what
//! that field said of it (`Store::keep_endnote_record`): library, number and record are written back as they
//! came, so the file returns to the person's own library as it left. Any other work gets a number of this
//! library's own (`Store::endnote_known`), under an id made for it, and travels in the file.
//!
//! `library` writes the cited works as an `.enl`, the form EndNote X8 to 21 keep one in: a SQLite database
//! with the one table `enl_refs`, a row a record, its id the number the file's citations name it by. EndNote
//! 2025 opens it, says that it has no `.Data` folder, keeps a copy and rewrites it in its own newer form (the
//! records and their numbers stay: seen with a library of 187, #478). That newer form cannot be written
//! from outside (its sort keys are EndNote's own code), which is why the older one is.
//!
//! Not seen: that EndNote's plug-in takes such a file over. No machine here has Word with EndNote; the tests
//! read the file back with `restyle::inspect`, as EndNote's own files are read.

use crate::import::{inside_all, xml_text};
use crate::model::Paper;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use std::path::Path;

pub(crate) const SCHEMA: &str = r#"
-- What EndNote knows a paper by (`endnote`): the library it is of there and its number in it, and for a
-- work that came in a citation field of a Word file its record as that field held it; empty for a number
-- given here.
CREATE TABLE IF NOT EXISTS endnote_records (
    paper_id TEXT PRIMARY KEY NOT NULL,
    library TEXT NOT NULL,
    number INTEGER NOT NULL,
    record TEXT NOT NULL DEFAULT ''
);
"#;

/// The code of the field around the reference list.
pub const LIST: &str = "ADDIN EN.REFLIST";

/// The code of a citation's field, before its XML (in the code, or in the data).
const CITE: &str = "ADDIN EN.CITE";

/// A citation's XML up to this many bytes stands in the field's code: EndNote 20 wrote one of 1986 so, EndNote
/// X7 one of 2990 into the data.
const IN_CODE: usize = 2000;

/// What EndNote knows a paper by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    /// The id of the EndNote library the work is of (`db-id`): 36 letters and digits.
    pub library: String,
    /// Its number there (`rec-number`, the `#12` EndNote shows).
    pub number: i64,
    /// What stands inside its `<record>` in the field it came in; empty for a work numbered here, whose record
    /// is written from the paper.
    pub record: String,
}

/// 36 lower-case letters and digits, as EndNote names a library.
fn library_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let letters = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::new();
    while out.len() < 36 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_i64(crate::time::now_millis() + out.len() as i64);
        let mut bits = hasher.finish();
        for _ in 0..12 {
            if out.len() < 36 { out.push(letters[(bits % 36) as usize] as char) }
            bits /= 36;
        }
    }
    out
}

/// A paper's `<record>` whole. One that came in a field is as it came; any other says the paper as the XML
/// export does (`export::endnote_fields`), after its number and library. `label` is the key the manuscript
/// cites it by, written in EndNote's Label field. In a citation's field (`travelling`) the abstract and the
/// keywords are left out, as EndNote leaves them out of the records it puts there.
pub fn record(paper: &Paper, known: &Known, label: &str, travelling: bool) -> String {
    if !known.record.is_empty() { return format!("<record>{}</record>", known.record) }
    let brief;
    let said = if travelling {
        brief = Paper { abstract_text: String::new(), tags: vec![], fields: Default::default(), ..paper.clone() };
        &brief
    } else {
        paper
    };
    let stamp = (crate::time::millis(&paper.added_at) / 1000).max(0);
    format!("<record><rec-number>{0}</rec-number><foreign-keys><key app=\"EN\" db-id=\"{1}\" timestamp=\"{stamp}\">{0}</key></foreign-keys>{2}</record>", known.number, known.library, crate::export::endnote_fields(if travelling { "" } else { label }, said))
}

/// `value` in lines of 76 characters of base 64, as Word writes a field's data.
fn data_lines(value: &str) -> String {
    let coded = crate::ai::base64(value.as_bytes());
    let mut out = String::with_capacity(coded.len() + coded.len() / 76 + 2);
    for (n, c) in coded.chars().enumerate() {
        if n > 0 && n % 76 == 0 { out.push('\n') }
        out.push(c);
    }
    out.push('\n');
    out
}

/// The field of one citation, which cites `works` in the order given and shows `shown`: its code, and what
/// its opening mark carries (`docx::Coded`).
pub fn citation(works: &[(&Paper, &Known)], shown: &str) -> (String, String) {
    let mut xml = String::from("<EndNote>");
    for (n, (paper, known)) in works.iter().enumerate() {
        xml.push_str("<Cite>");
        // Who and when, as the record says them: the first author's family name, the year.
        let (family, year) = match known.record.as_str() {
            "" => (crate::model::author_names(&paper.authors).first().map(|(family, _)| family.clone()).unwrap_or_default(), paper.year.map(|year| year.to_string()).unwrap_or_default()),
            carried => (inside_all(carried, "author").first().map(|author| xml_text(author)).map(|name| name.split(',').next().unwrap_or_default().trim().to_string()).unwrap_or_default(), inside_all(carried, "year").first().map(|year| xml_text(year)).unwrap_or_default()),
        };
        crate::export::en_element(&mut xml, "Author", &family);
        crate::export::en_element(&mut xml, "Year", &year);
        xml.push_str(&format!("<RecNum>{}</RecNum>", known.number));
        // The words EndNote wrote for the whole field stand with its first work.
        if n == 0 { crate::export::en_element(&mut xml, "DisplayText", shown) }
        xml.push_str(&record(paper, known, "", true));
        xml.push_str("</Cite>");
    }
    xml.push_str("</EndNote>");
    if xml.len() <= IN_CODE { (format!("{CITE} {xml}"), String::new()) } else { (CITE.to_string(), data_lines(&xml)) }
}

// ---- the library beside the file

/// The columns of `enl_refs`, the one table of an EndNote library as EndNote X8 to 21 keep it (and
/// `import::parse_endnote_library` reads it).
const TABLE: &str = "CREATE TABLE enl_refs(id INTEGER PRIMARY KEY AUTOINCREMENT,trash_state INTEGER NOT NULL DEFAULT 0,text_styles TEXT NOT NULL DEFAULT \"\",reference_type INTEGER NOT NULL DEFAULT 0,author TEXT NOT NULL DEFAULT \"\",year TEXT NOT NULL DEFAULT \"\",title TEXT NOT NULL DEFAULT \"\",pages TEXT NOT NULL DEFAULT \"\",secondary_title TEXT NOT NULL DEFAULT \"\",volume TEXT NOT NULL DEFAULT \"\",number TEXT NOT NULL DEFAULT \"\",number_of_volumes TEXT NOT NULL DEFAULT \"\",secondary_author TEXT NOT NULL DEFAULT \"\",place_published TEXT NOT NULL DEFAULT \"\",publisher TEXT NOT NULL DEFAULT \"\",subsidiary_author TEXT NOT NULL DEFAULT \"\",edition TEXT NOT NULL DEFAULT \"\",keywords TEXT NOT NULL DEFAULT \"\",type_of_work TEXT NOT NULL DEFAULT \"\",date TEXT NOT NULL DEFAULT \"\",abstract TEXT NOT NULL DEFAULT \"\",label TEXT NOT NULL DEFAULT \"\",url TEXT NOT NULL DEFAULT \"\",tertiary_title TEXT NOT NULL DEFAULT \"\",tertiary_author TEXT NOT NULL DEFAULT \"\",notes TEXT NOT NULL DEFAULT \"\",isbn TEXT NOT NULL DEFAULT \"\",custom_1 TEXT NOT NULL DEFAULT \"\",custom_2 TEXT NOT NULL DEFAULT \"\",custom_3 TEXT NOT NULL DEFAULT \"\",custom_4 TEXT NOT NULL DEFAULT \"\",alternate_title TEXT NOT NULL DEFAULT \"\",accession_number TEXT NOT NULL DEFAULT \"\",call_number TEXT NOT NULL DEFAULT \"\",short_title TEXT NOT NULL DEFAULT \"\",custom_5 TEXT NOT NULL DEFAULT \"\",custom_6 TEXT NOT NULL DEFAULT \"\",section TEXT NOT NULL DEFAULT \"\",original_publication TEXT NOT NULL DEFAULT \"\",reprint_edition TEXT NOT NULL DEFAULT \"\",reviewed_item TEXT NOT NULL DEFAULT \"\",author_address TEXT NOT NULL DEFAULT \"\",caption TEXT NOT NULL DEFAULT \"\",custom_7 TEXT NOT NULL DEFAULT \"\",electronic_resource_number TEXT NOT NULL DEFAULT \"\",translated_author TEXT NOT NULL DEFAULT \"\",translated_title TEXT NOT NULL DEFAULT \"\",name_of_database TEXT NOT NULL DEFAULT \"\",database_provider TEXT NOT NULL DEFAULT \"\",research_notes TEXT NOT NULL DEFAULT \"\",language TEXT NOT NULL DEFAULT \"\",access_date TEXT NOT NULL DEFAULT \"\",last_modified_date TEXT NOT NULL DEFAULT \"\",record_properties TEXT NOT NULL DEFAULT \"\",added_to_library INTEGER NOT NULL DEFAULT 0,record_last_updated INTEGER NOT NULL DEFAULT 0,reserved3 INTEGER NOT NULL DEFAULT 0,fulltext_downloads TEXT NOT NULL DEFAULT \"\",read_status TEXT NOT NULL DEFAULT \"\",rating TEXT NOT NULL DEFAULT \"\",reserved7 TEXT NOT NULL DEFAULT \"\",reserved8 TEXT NOT NULL DEFAULT \"\",reserved9 TEXT NOT NULL DEFAULT \"\",reserved10 TEXT NOT NULL DEFAULT \"\")";

/// The number an EndNote library keeps for a kind of record, by the name its XML gives the kind: those
/// `import::endnote_kind` reads, the way back. Any other is a journal article there (0), which keeps every
/// field a paper has.
fn kind_number(name: &str) -> i64 {
    match name {
        "Book" => 1,
        "Conference Proceedings" => 3,
        "Book Section" => 7,
        "Edited Book" => 9,
        "Unpublished Work" => 34,
        _ => 0,
    }
}

/// A record's XML as the columns of its row: (column, value), the values of a list one to a line, lines ended
/// by `\r`, as EndNote keeps them.
fn row(record: &str) -> Vec<(&'static str, String)> {
    let one = |name: &str| inside_all(record, name).first().map(|inside| xml_text(inside)).unwrap_or_default();
    let lines = |outer: &str, name: &str| inside_all(record, outer).first().map(|inside| inside_all(inside, name).into_iter().map(xml_text).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\r")).unwrap_or_default();
    // A paragraph break of an abstract is a carriage return in the XML (`&#xD;`), which `xml_text` reads as a blank.
    let paragraphs = |name: &str| inside_all(record, name).first().map(|inside| inside.replace("&#xD;", "\r").replace("&#xd;", "\r").replace("&#13;", "\r").split('\r').map(xml_text).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\r")).unwrap_or_default();
    let kind = record.split_once("<ref-type").and_then(|(_, rest)| rest.split_once('>')).and_then(|(tag, _)| tag.split_once("name=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(name, _)| name).unwrap_or_default();
    let journal = [one("secondary-title"), one("full-title")].into_iter().find(|value| !value.is_empty()).unwrap_or_default();
    vec![
        ("reference_type", kind_number(kind).to_string()),
        ("author", lines("authors", "author")),
        ("secondary_author", lines("secondary-authors", "author")),
        ("tertiary_author", lines("tertiary-authors", "author")),
        ("year", one("year")),
        ("title", one("title")),
        ("secondary_title", journal),
        ("tertiary_title", one("tertiary-title")),
        ("alternate_title", one("alt-title")),
        ("short_title", one("short-title")),
        ("pages", one("pages")),
        ("volume", one("volume")),
        ("number", one("number")),
        ("edition", one("edition")),
        ("section", one("section")),
        ("place_published", one("pub-location")),
        ("publisher", one("publisher")),
        ("keywords", lines("keywords", "keyword")),
        ("type_of_work", one("work-type")),
        ("date", inside_all(record, "pub-dates").first().map(|dates| xml_text(dates)).unwrap_or_default()),
        ("abstract", paragraphs("abstract")),
        ("label", one("label")),
        ("url", lines("related-urls", "url")),
        ("notes", paragraphs("notes")),
        ("research_notes", paragraphs("research-notes")),
        ("isbn", one("isbn")),
        ("accession_number", one("accession-num")),
        ("call_number", one("call-num")),
        ("author_address", one("auth-address")),
        ("electronic_resource_number", one("electronic-resource-num")),
        ("name_of_database", one("remote-database-name")),
        ("database_provider", one("remote-database-provider")),
        ("language", one("language")),
        ("access_date", one("access-date")),
    ]
}

/// An EndNote library (`.enl`) of these records at `path`, which must not be there yet: each record
/// (`record`, whole) under the number given, as the citations of the Word file beside it name it. Two
/// records under one number (works of two EndNote libraries) cannot both keep it: the later one gets the
/// next free number, and is found in the library by what it is, not by that number.
pub fn library(path: &Path, records: &[(i64, String)]) -> Result<()> {
    if path.exists() { bail!("{} 已存在，不会覆盖。", path.display()) }
    let written = (|| -> rusqlite::Result<()> {
        let mut db = rusqlite::Connection::open(path)?;
        let tx = db.transaction()?;
        tx.execute_batch(TABLE)?;
        let now = crate::time::now_millis() / 1000;
        let mut taken: Vec<i64> = vec![];
        let mut free = records.iter().map(|(number, _)| *number).max().unwrap_or(0);
        for (number, record) in records {
            let id = if *number > 0 && !taken.contains(number) { *number } else { free += 1; free };
            taken.push(id);
            let values = row(record);
            let columns: Vec<&str> = values.iter().map(|(column, _)| *column).collect();
            let marks: Vec<String> = (0..values.len()).map(|n| format!("?{}", n + 4)).collect();
            let mut given: Vec<&dyn rusqlite::ToSql> = vec![&id, &now, &now];
            given.extend(values.iter().map(|(_, value)| value as &dyn rusqlite::ToSql));
            tx.execute(&format!("INSERT INTO enl_refs (id, added_to_library, record_last_updated, {}) VALUES (?1, ?2, ?3, {})", columns.join(", "), marks.join(", ")), given.as_slice())?;
        }
        tx.commit()
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(path);
        return Err(err).with_context(|| format!("无法写入 {}", path.display()));
    }
    Ok(())
}

impl Store {
    /// Keep what a citation field of EndNote's said a paper is: the library, the number and the record.
    /// The first one kept for a paper stays: a paper is one record to EndNote.
    pub fn keep_endnote_record(&self, paper_id: &str, known: &Known) -> Result<()> {
        if known.library.trim().is_empty() || known.number <= 0 { return Ok(()) }
        // A number given here gives way to the record of the person's own library.
        self.db.execute("DELETE FROM endnote_records WHERE paper_id = ?1 AND record = '' AND ?2 != ''", params![paper_id, known.record])?;
        self.db.execute("INSERT OR IGNORE INTO endnote_records(paper_id, library, number, record) VALUES (?1, ?2, ?3, ?4)", params![paper_id, known.library.trim(), known.number, known.record])?;
        Ok(())
    }

    /// What EndNote knows each of these papers by. One it does not know yet gets a number of this library's
    /// own, after every number kept, under the id EndNote is to know this library by (made the first time),
    /// and keeps it: a file exported again names its works as the one before did.
    pub fn endnote_known(&self, paper_ids: &[&str]) -> Result<HashMap<String, Known>> {
        let mut out = HashMap::new();
        for id in paper_ids {
            let kept = self.db.query_row("SELECT library, number, record FROM endnote_records WHERE paper_id = ?1", [id], |r| Ok(Known { library: r.get(0)?, number: r.get(1)?, record: r.get(2)? })).optional()?;
            let known = match kept {
                Some(known) => known,
                None => {
                    let own: Option<String> = self.db.query_row("SELECT library FROM endnote_records WHERE record = '' LIMIT 1", [], |r| r.get(0)).optional()?;
                    let known = Known { library: own.unwrap_or_else(library_id), number: self.db.query_row("SELECT COALESCE(MAX(number), 0) + 1 FROM endnote_records", [], |r| r.get(0))?, record: String::new() };
                    self.db.execute("INSERT INTO endnote_records(paper_id, library, number, record) VALUES (?1, ?2, ?3, '')", params![id, known.library, known.number])?;
                    known
                }
            };
            out.insert(id.to_string(), known);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, authors: &str, year: i32, title: &str) -> Paper {
        Paper { id: id.into(), title: title.into(), authors: authors.into(), year: Some(year), journal: "Plant Cell".into(), volume: "36".into(), pages: "1-9".into(), doi: format!("10.1234/{id}"), abstract_text: "Water moves.\nRoots follow.".into(), tags: vec!["roots".into()], added_at: "2026-11-30T08:00:00Z".into(), ..Default::default() }
    }

    #[test]
    fn a_citation_says_its_works_as_endnote_does_and_a_long_one_carries_them_as_data() {
        let (first, second) = (paper("p1", "Zhang, Wei; Li, Qiang", 2024, "Root hairs & water <i>in situ</i>"), paper("p2", "MacFarlane, John", 2014, "Assessment sensitivity"));
        let own = Known { library: "w".repeat(36), number: 7, record: String::new() };
        // One that came in a field: its record is written back as it came, and names its author and year.
        let theirs = Known { library: "v52s5axvrte9t2edsv5vwfxixve0v2e9szrr".into(), number: 3, record: "<rec-number>3</rec-number><foreign-keys><key app=\"EN\" db-id=\"v52s5axvrte9t2edsv5vwfxixve0v2e9szrr\" timestamp=\"1643592602\">3</key></foreign-keys><ref-type name=\"Book\">6</ref-type><contributors><authors><author>MacFarlane, John</author></authors></contributors><titles><title>Assessment sensitivity</title></titles><dates><year>2014</year></dates><publisher>OUP Oxford</publisher>".into() };
        let (code, data) = citation(&[(&first, &own), (&second, &theirs)], "(Zhang & Li, 2024; MacFarlane, 2014)");
        assert!(data.is_empty());
        let xml = code.strip_prefix("ADDIN EN.CITE ").unwrap();
        assert!(xml.starts_with("<EndNote><Cite><Author>Zhang</Author><Year>2024</Year><RecNum>7</RecNum><DisplayText>(Zhang &amp; Li, 2024; MacFarlane, 2014)</DisplayText><record><rec-number>7</rec-number><foreign-keys><key app=\"EN\" db-id=\"wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww\" timestamp=\"1796025600\">7</key></foreign-keys><ref-type name=\"Journal Article\">17</ref-type><contributors><authors><author>Zhang, Wei</author><author>Li, Qiang</author></authors></contributors><titles><title>Root hairs &amp; water &lt;i&gt;in situ&lt;/i&gt;</title>"), "{xml}");
        // No abstract and no keywords travel in a field.
        assert!(!xml.contains("<abstract>") && !xml.contains("<keywords>"), "{xml}");
        assert!(xml.ends_with(&format!("<Cite><Author>MacFarlane</Author><Year>2014</Year><RecNum>3</RecNum><record>{}</record></Cite></EndNote>", theirs.record)), "{xml}");
        // Read back as EndNote's own are (`import::endnote_record`).
        let read = crate::import::parse_endnote_xml(xml);
        assert_eq!(read.iter().map(|paper| (paper.title.as_str(), paper.authors.as_str(), paper.year, paper.doi.as_str())).collect::<Vec<_>>(), [("Root hairs & water <i>in situ</i>", "Zhang, Wei; Li, Qiang", Some(2024), "10.1234/p1"), ("Assessment sensitivity", "MacFarlane, John", Some(2014), "")]);

        let many: Vec<Paper> = (0..6).map(|n| paper(&format!("m{n}"), "Maginn, E. J.; Elliott, J. R.", 2010, "Historical Perspective and Current Outlook for Molecular Dynamics As a Chemical Engineering Tool")).collect();
        let (code, data) = citation(&many.iter().map(|paper| (paper, &own)).collect::<Vec<_>>(), "[1-6]");
        assert_eq!(code, "ADDIN EN.CITE");
        assert!(data.lines().all(|line| line.len() <= 76) && data.ends_with('\n'));
        let xml = String::from_utf8(crate::imagegen::unbase64(&data).unwrap()).unwrap();
        assert!(xml.len() > IN_CODE && xml.starts_with("<EndNote><Cite><Author>Maginn</Author>") && xml.ends_with("</Cite></EndNote>") && xml.matches("<Cite>").count() == 6, "{xml}");
    }

    #[test]
    fn a_library_file_holds_each_record_under_its_number_and_is_read_back() {
        let folder = std::env::temp_dir().join(crate::model::new_id("enl"));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("cited.enl");
        let (first, second) = (paper("p1", "Zhang, Wei; Li, Qiang", 2024, "Root hairs & water"), paper("p2", "Bono, M", 2019, "根毛"));
        let own = |number| Known { library: "w".repeat(36), number, record: String::new() };
        let book = "<record><rec-number>12</rec-number><ref-type name=\"Book\">6</ref-type><contributors><authors><author>MacFarlane, John</author></authors></contributors><titles><title>Assessment sensitivity</title></titles><dates><year>2014</year></dates><pub-location>Oxford</pub-location><publisher>OUP Oxford</publisher><isbn>0191021245</isbn></record>".to_string();
        // Two records under 12: the second one of them gets the next free number.
        library(&path, &[(12, book), (3, record(&first, &own(3), "Zhang2024", false)), (12, record(&second, &own(12), "Bono2019", false))]).unwrap();
        let db = rusqlite::Connection::open(&path).unwrap();
        let rows: Vec<(i64, i64, String, String, String, String, String, String)> = db.prepare("SELECT id, reference_type, author, title, year, publisher, label, abstract FROM enl_refs ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(rows, [
            (3, 0, "Zhang, Wei\rLi, Qiang".to_string(), "Root hairs & water".to_string(), "2024".to_string(), String::new(), "Zhang2024".to_string(), "Water moves.\rRoots follow.".to_string()),
            (12, 1, "MacFarlane, John".to_string(), "Assessment sensitivity".to_string(), "2014".to_string(), "OUP Oxford".to_string(), String::new(), String::new()),
            (13, 0, "Bono, M".to_string(), "根毛".to_string(), "2019".to_string(), String::new(), "Bono2019".to_string(), "Water moves.\rRoots follow.".to_string()),
        ]);
        drop(db);
        // The reader of EndNote's libraries takes it for one.
        let read = crate::import::parse_reference_file(&std::fs::read(&path).unwrap(), "导入 · cited.enl").unwrap();
        assert_eq!(read.iter().map(|paper| (paper.title.as_str(), paper.authors.as_str(), paper.doi.as_str(), paper.journal.as_str())).collect::<Vec<_>>(), [("Root hairs & water", "Zhang, Wei; Li, Qiang", "10.1234/p1", "Plant Cell"), ("Assessment sensitivity", "MacFarlane, John", "", "OUP Oxford"), ("根毛", "Bono, M", "10.1234/p2", "Plant Cell")]);
        // A file that is there is never written over.
        assert!(library(&path, &[]).unwrap_err().to_string().contains("已存在"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_paper_keeps_the_number_endnote_knows_it_by() {
        let store = Store::in_memory(&std::env::temp_dir()).unwrap();
        let theirs = Known { library: "v".repeat(36), number: 40, record: "<rec-number>40</rec-number>".into() };
        store.keep_endnote_record("P1", &theirs).unwrap();
        // Kept once: what a later file says of the same paper does not replace it.
        store.keep_endnote_record("P1", &Known { number: 99, ..theirs.clone() }).unwrap();
        let known = store.endnote_known(&["P1", "P2", "P3"]).unwrap();
        assert_eq!(known["P1"], theirs);
        // Numbers of this library's own come after every number kept, under one id.
        assert_eq!((known["P2"].number, known["P3"].number, known["P2"].record.as_str()), (41, 42, ""));
        assert!(known["P2"].library == known["P3"].library && known["P2"].library.len() == 36 && known["P2"].library != theirs.library && known["P2"].library.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        assert_eq!(store.endnote_known(&["P3", "P2"]).unwrap()["P2"], known["P2"]);
        // A number given here gives way when the person's own file says what the paper is.
        store.keep_endnote_record("P2", &Known { library: "v".repeat(36), number: 8, record: "<rec-number>8</rec-number>".into() }).unwrap();
        assert_eq!(store.endnote_known(&["P2"]).unwrap()["P2"].number, 8);
    }
}
