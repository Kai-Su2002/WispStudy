//! A manuscript's citations as the fields of a reference manager's Word plug-in, so that whoever opens the
//! exported file with that program goes on from there: adds and removes citations and has the numbers and the
//! list follow, changes the style (#439). A citation written as words, or as a link to its entry
//! (`docx::Link`), is where the road ends in Word; one written as the program's own field is where its plug-in
//! takes over. Zotero's are written; EndNote's are not yet.
//!
//! Zotero's, as its `integration.js` (Zotero 7) reads them:
//!
//! - A citation is a field `ADDIN ZOTERO_ITEM CSL_CITATION {…}`. The JSON names each work by `uris` and carries
//!   its record as `itemData` (CSL-JSON, `csl::record_of`). A work whose `uris` lead to no item of the
//!   reader's own library is taken from `itemData`, so the file needs nobody's library. `uris` must be there
//!   all the same (Zotero reads their length), and be the same in every citation of a work: that is how it
//!   knows two citations cite one work, and lists it once.
//! - `properties` has no `plainCitation`. With one, Zotero compares it with the words the field shows and asks
//!   about every citation where the two differ, and what Word hands it as a field's words is not ours to
//!   promise. Without, the first Refresh writes every citation anew and asks nothing.
//! - The reference list is one field around all its paragraphs, `ADDIN ZOTERO_BIBL {…} CSL_BIBLIOGRAPHY`.
//! - The document's preferences (the style, and that citations are fields) are the custom properties
//!   `ZOTERO_PREF_n` (`docx::Options::property`). They are written only for a style Zotero can know by its id,
//!   one of its own repository, which it installs by itself when it lacks it. For any other (the two simple
//!   styles, a style adjusted here, a file of the person's own) none are written, and Zotero asks for a style
//!   the first time it is used on the file.
//!
//! `restyle` reads all of it back (`from_fields`), which is what the tests check. Whether Zotero's plug-in
//! takes the file over is seen only in Word.

use crate::cite::Style;
use crate::csl;
use crate::model::{Paper, new_id};
use serde_json::json;

/// The custom property Zotero keeps a document's preferences under, in numbered pieces.
pub const PREFERENCES: &str = "ZOTERO_PREF";

/// The code of the field around the reference list: no work added to it, none left out, no entry written by hand.
pub const LIST: &str = r#"ADDIN ZOTERO_BIBL {"uncited":[],"omitted":[],"custom":[]} CSL_BIBLIOGRAPHY"#;

const SCHEMA: &str = "https://github.com/citation-style-language/schema/raw/master/csl-citation.json";

/// What a work is known by in every citation of it: its DOI where it has one, which is the same whoever wrote
/// the file and from which library; else its id in this library.
pub fn uri(paper: &Paper) -> String {
    match paper.doi.trim() {
        "" => format!("urn:wisp-study:paper:{}", paper.id),
        doi => format!("https://doi.org/{doi}"),
    }
}

/// Sixteen characters no other citation or document has.
fn fresh() -> String {
    new_id("").rsplit('-').next().unwrap_or_default().to_string()
}

/// The code of the field of one citation, which cites `papers` in the order given.
pub fn citation(papers: &[&Paper]) -> String {
    let items: Vec<serde_json::Value> = papers.iter().map(|paper| json!({"id": paper.id, "uris": [uri(paper)], "itemData": csl::record_of(paper)})).collect();
    format!("ADDIN ZOTERO_ITEM CSL_CITATION {}", json!({"citationID": fresh(), "properties": {"noteIndex": 0}, "citationItems": items, "schema": SCHEMA}))
}

/// The document's preferences as Zotero keeps them, for a style of its repository; none for any other.
/// `language` is the manuscript's: the locale the style's terms are asked in.
pub fn preferences(style: &Style, language: &str) -> Option<String> {
    let Style::Csl(style) = style else { return None };
    let id = style.id().trim();
    let known = ["http://www.zotero.org/styles/", "https://www.zotero.org/styles/", "http://zotero.org/styles/", "https://zotero.org/styles/"].iter().any(|start| id.starts_with(start));
    if !known { return None }
    let locale = if language == "zh" { "zh-CN" } else { "en-US" };
    // The list's paragraphs are not set yet as the style wants them (its hanging indent, its spacing): Zotero does that when it first writes the list.
    Some(format!("<data data-version=\"3\" zotero-version=\"7.0\"><session id=\"{}\"/><style id=\"{}\" locale=\"{locale}\" hasBibliography=\"1\" bibliographyStyleHasBeenSet=\"0\"/><prefs><pref name=\"fieldType\" value=\"Field\"/></prefs></data>", fresh(), crate::manuscript::xml_escape(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, doi: &str) -> Paper {
        Paper { id: id.into(), title: "Root hairs and water".into(), authors: "Zhang, Wei; 李强".into(), year: Some(2024), journal: "Plant Cell".into(), doi: doi.into(), ..Default::default() }
    }

    #[test]
    fn a_citation_carries_its_works_and_names_each_the_same_every_time() {
        let (first, second) = (paper("P1", "10.1/abc"), paper("P2", ""));
        let code = citation(&[&first, &second]);
        let json: serde_json::Value = serde_json::from_str(code.strip_prefix("ADDIN ZOTERO_ITEM CSL_CITATION ").unwrap()).unwrap();
        assert_eq!(json["citationItems"][0]["uris"], json!(["https://doi.org/10.1/abc"]));
        assert_eq!(json["citationItems"][1]["uris"], json!(["urn:wisp-study:paper:P2"]));
        assert_eq!((json["citationItems"][0]["itemData"]["title"].as_str(), json["citationItems"][0]["itemData"]["author"][1]["family"].as_str()), (Some("Root hairs and water"), Some("李强")));
        // Nothing for Zotero to compare the shown words with, and a number of its own for each citation.
        assert_eq!(json["properties"], json!({"noteIndex": 0}));
        assert_ne!(json["citationID"], serde_json::from_str::<serde_json::Value>(citation(&[&first]).split_once("CSL_CITATION ").unwrap().1).unwrap()["citationID"]);
        assert!(json["citationID"].as_str().is_some_and(|id| id.len() == 16));
    }

    #[test]
    fn preferences_only_for_a_style_zotero_knows() {
        assert_eq!(preferences(&Style::Numeric, "en"), None);
        assert_eq!(preferences(&Style::AuthorYear, "zh"), None);
        let root = std::env::temp_dir();
        let nature = csl::style("csl:nature", &root).unwrap();
        let written = preferences(&nature, "zh").unwrap();
        assert!(written.starts_with("<data data-version=\"3\"") && written.contains("<style id=\"http://www.zotero.org/styles/nature\" locale=\"zh-CN\" hasBibliography=\"1\" bibliographyStyleHasBeenSet=\"0\"/>") && written.contains("<pref name=\"fieldType\" value=\"Field\"/>"), "{written}");
    }
}
