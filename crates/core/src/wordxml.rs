//! A Word file's own XML, as an agent reads it.
//!
//! A manuscript made of a Word file says its words, in a text the person edits (`manuscript::from_word_file`). What
//! the file holds besides (a table, a footnote, an equation, a text box, which words are red or in italics, that a
//! paragraph is an item of a numbered list) is not in that text, and every way of saying it there is a translation
//! that can go wrong, as the raised numbers once did. So an agent that needs it reads the file itself: `lean` gives
//! the body's XML with only what says nothing to a reader taken out, and nothing put in its place.
//!
//! What goes: the numbers Word keeps of who edited what (`w:rsid…`, `w14:paraId`), marks of the spelling checker,
//! bookmarks, where a comment's range begins and ends (the comments come with the manuscript), fonts, sizes and the
//! spacing of paragraphs and letters, black as a colour, a section's page set-up, the geometry of a picture and of a
//! table. Runs side by side that are set alike are one run. What is fetched from beside the document and put where it
//! is referred to: a footnote's paragraphs inside its reference mark, a link's address on the link. A field's code
//! longer than a line is cut, with a comment saying by how much; a picture is its description, and the words of a
//! text box in it.

use crate::docx::{self, attr, children, element_end, inside, open_tag};
use anyhow::Result;

/// A file's body, block by block as `docx` reads it: a paragraph, a table, anything else. An empty string is a block
/// that says nothing (an empty paragraph, the page set-up, an end of a content control around paragraphs).
pub struct Lean {
    pub blocks: Vec<String>,
    /// The block each of `docx::Read::paragraphs` is.
    pub paragraphs: Vec<usize>,
}

struct Parts<'a> {
    footnotes: &'a str,
    endnotes: &'a str,
    rels: &'a str,
}

pub fn lean(bytes: &[u8]) -> Result<Lean> {
    let body = docx::body(bytes)?;
    let parts = Parts { footnotes: &body.footnotes, endnotes: &body.endnotes, rels: &body.rels };
    let blocks = body.blocks.iter().map(|xml| {
        let mut out = String::new();
        // The two ends of a content control around paragraphs are no elements.
        if xml.starts_with("</") || (xml.starts_with("<w:sdt") && !xml.ends_with("</w:sdt>")) { return out }
        within(xml, &parts, false, &mut out);
        out
    }).collect();
    Ok(Lean { blocks, paragraphs: body.paragraphs })
}

/// Elements that say nothing to a reader.
const GONE: [&str; 30] = [
    "w:proofErr", "w:bookmarkStart", "w:bookmarkEnd", "w:lastRenderedPageBreak", "w:commentRangeStart", "w:commentRangeEnd", "w:commentReference", "w:rPrChange", "w:pPrChange", "w:sectPr",
    "w:tblPr", "w:tblGrid", "w:trPr", "w:tblPrEx", "mc:Fallback", "w:fldData", "w:annotationRef", "w:footnoteRef", "w:endnoteRef", "w:separator",
    "w:continuationSeparator", "w:permStart", "w:permEnd", "w:softHyphen", "m:ctrlPr", "w:sdtPr", "w:sdtEndPr", "m:rPr", "w:moveFromRangeStart", "w:moveFromRangeEnd",
];

/// What stays of an element that holds settings: of a paragraph's, what it is (its style, an item of a list, a level
/// of the outline); of a run's, what a reader sees of its words; of a cell's, the cells it spans.
const KEPT: [(&str, &[&str]); 3] = [
    ("w:pPr", &["w:pStyle", "w:numPr", "w:outlineLvl"]),
    ("w:rPr", &["w:rStyle", "w:rFonts", "w:b", "w:i", "w:caps", "w:smallCaps", "w:strike", "w:dstrike", "w:vanish", "w:color", "w:position", "w:highlight", "w:u", "w:shd", "w:vertAlign", "w:em"]),
    ("w:tcPr", &["w:gridSpan", "w:vMerge"]),
];

/// Elements whose content is text, kept as written.
const TEXT: [&str; 5] = ["w:t", "w:delText", "w:instrText", "w:delInstrText", "m:t"];

/// The most of a field's code that is shown: a citation manager keeps a work's whole record in one.
const CODE: usize = 200;

/// The attributes of an opening tag, as written.
fn attrs(tag: &str) -> Vec<(&str, &str)> {
    let mut out = vec![];
    let mut rest = tag.trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
    rest = rest.split_once(char::is_whitespace).map_or("", |(_, rest)| rest);
    loop {
        rest = rest.trim_start();
        let Some((name, after)) = rest.split_once('=') else { return out };
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { return out };
        let Some(end) = after[1..].find(quote) else { return out };
        out.push((name.trim(), &after[1..1 + end]));
        rest = &after[end + 2..];
    }
}

/// Whether an attribute says something to a reader: not who edited what, when, or under which number.
fn said(element: &str, name: &str) -> bool {
    if name.starts_with("w:rsid") || name.starts_with("w14:") || name.starts_with("w15:") || name.starts_with("w16") || name.starts_with("wp14:") || name.starts_with("xmlns") || name.starts_with("mc:") || name == "xml:space" { return false }
    !(matches!(element, "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo") && matches!(name, "w:id" | "w:date"))
}

fn open(name: &str, tag: &str, out: &mut String) {
    out.push('<');
    out.push_str(name);
    for (attr, value) in attrs(tag).into_iter().filter(|(attr, _)| said(name, attr)) { out.push_str(&format!(" {attr}=\"{value}\"")) }
}

/// A setting of a run as far as a reader sees it; nothing for one that shows as the plain text does.
fn setting(name: &str, xml: &str, out: &mut String) {
    let tag = open_tag(xml);
    match name {
        // Black, and the colour the document's text has anyway, are no colour.
        "w:color" => {
            if let Some(value) = attr(tag, "w:val").filter(|value| !matches!(value.as_str(), "000000" | "auto")) { out.push_str(&format!("<w:color w:val=\"{value}\"/>")) }
        }
        "w:shd" => {
            if let Some(fill) = attr(tag, "w:fill").filter(|fill| !matches!(fill.as_str(), "auto" | "FFFFFF" | "ffffff")) { out.push_str(&format!("<w:shd w:fill=\"{fill}\"/>")) }
        }
        // A font is kept where its letters show other characters than they are.
        "w:rFonts" => {
            let font = ["w:ascii", "w:hAnsi"].iter().find_map(|name| attr(tag, name)).unwrap_or_default();
            if ["symbol", "wingdings", "webdings"].iter().any(|known| font.to_ascii_lowercase().starts_with(known)) { out.push_str(&format!("<w:rFonts w:ascii=\"{font}\"/>")) }
        }
        _ => {
            open(name, tag, out);
            out.push_str("/>");
        }
    }
}

/// The content of an element, piece by piece. Runs side by side that are set alike and hold only words are one.
fn within(inner: &str, parts: &Parts, math: bool, out: &mut String) {
    // The settings of the run of words last written here, while nothing came after it.
    let mut last: Option<String> = None;
    for (name, piece) in children(inner) {
        if name == "w:r" && !math {
            let mut settings = String::new();
            let mut content = String::new();
            let mut words = true;
            for (kid, xml) in children(inside(piece)) {
                if kid == "w:rPr" { kept("w:rPr", xml, parts, &mut settings) } else {
                    words &= kid == "w:t";
                    element(kid, xml, parts, false, &mut content);
                }
            }
            if content.is_empty() { continue }
            if words && last.as_deref() == Some(settings.as_str()) && out.ends_with("</w:t></w:r>") {
                // `<w:t>a</w:t><w:t>b</w:t>` of two runs set alike is `<w:t>ab</w:t>`.
                out.truncate(out.len() - "</w:t></w:r>".len());
                out.push_str(&content.replace("</w:t><w:t>", "")["<w:t>".len()..]);
                out.push_str("</w:r>");
                continue;
            }
            out.push_str(&format!("<w:r>{settings}{}</w:r>", if words { content.replace("</w:t><w:t>", "") } else { content }));
            last = words.then_some(settings);
            continue;
        }
        let before = out.len();
        element(name, piece, parts, math, out);
        if out.len() > before { last = None }
    }
}

/// An element holding settings, with those of them that stay; nothing when none does.
fn kept(name: &str, xml: &str, parts: &Parts, out: &mut String) {
    let Some((_, stay)) = KEPT.iter().find(|(known, _)| *known == name) else { return };
    let mut inner = String::new();
    for (kid, piece) in children(inside(xml)).into_iter().filter(|(kid, _)| stay.contains(kid)) {
        if name == "w:rPr" { setting(kid, piece, &mut inner) } else { element(kid, piece, parts, false, &mut inner) }
    }
    if !inner.is_empty() { out.push_str(&format!("<{name}>{inner}</{name}>")) }
}

fn element(name: &str, xml: &str, parts: &Parts, math: bool, out: &mut String) {
    if name.is_empty() || GONE.contains(&name) || (math && name == "w:rPr") { return }
    if KEPT.iter().any(|(known, _)| *known == name) { return kept(name, xml, parts, out) }
    let tag = open_tag(xml);
    if TEXT.contains(&name) {
        let text = inside(xml);
        if text.is_empty() { return }
        out.push_str(&format!("<{name}>"));
        match (name == "w:instrText" || name == "w:delInstrText").then(|| text.char_indices().nth(CODE)).flatten() {
            Some((cut, _)) => out.push_str(&format!("{}<!-- {} more characters -->", &text[..cut], text[cut..].chars().count())),
            None => out.push_str(text),
        }
        return out.push_str(&format!("</{name}>"));
    }
    match name {
        // A picture is what it is said to show, and the words of a text box in it.
        "w:drawing" | "w:pict" | "w:object" => {
            out.push_str("<w:drawing");
            if let Some(at) = xml.find("<wp:docPr") {
                for (attr, value) in attrs(open_tag(&xml[at..])).into_iter().filter(|(attr, value)| matches!(*attr, "name" | "descr" | "title") && !value.is_empty()) { out.push_str(&format!(" {attr}=\"{value}\"")) }
            }
            match xml.find("<w:txbxContent") {
                Some(at) => {
                    out.push_str("><w:txbxContent>");
                    within(inside(&xml[at..element_end(xml, at)]), parts, false, out);
                    out.push_str("</w:txbxContent></w:drawing>");
                }
                None => out.push_str("/>"),
            }
        }
        // What Word of another year would show instead is the same thing again.
        "mc:AlternateContent" => {
            for (_, choice) in children(inside(xml)).into_iter().filter(|(kid, _)| *kid == "mc:Choice") { within(inside(choice), parts, math, out) }
        }
        // A note's paragraphs stand in its mark.
        "w:footnoteReference" | "w:endnoteReference" => {
            let (notes, note) = if name == "w:footnoteReference" { (parts.footnotes, "w:footnote") } else { (parts.endnotes, "w:endnote") };
            let id = attr(tag, "w:id").unwrap_or_default();
            let found = notes.find(&format!("<{note}s")).and_then(|at| children(inside(&notes[at..])).into_iter().find(|(kid, piece)| *kid == note && attr(open_tag(piece), "w:id").as_deref() == Some(id.as_str())));
            out.push_str(&format!("<{name} w:id=\"{id}\""));
            match found {
                Some((_, piece)) => {
                    out.push('>');
                    within(inside(piece), parts, false, out);
                    out.push_str(&format!("</{name}>"));
                }
                None => out.push_str("/>"),
            }
        }
        // A link with the address it leads to, which the file keeps beside the document.
        "w:hyperlink" => {
            out.push_str("<w:hyperlink");
            let target = attr(tag, "r:id").and_then(|id| children(inside(&parts.rels[parts.rels.find("<Relationships")?..])).into_iter().find(|(_, piece)| attr(open_tag(piece), "Id").as_deref() == Some(id.as_str())).and_then(|(_, piece)| attr(open_tag(piece), "Target")));
            if let Some(target) = target { out.push_str(&format!(" w:href=\"{target}\"")) }
            if let Some(anchor) = attr(tag, "w:anchor") { out.push_str(&format!(" w:anchor=\"{anchor}\"")) }
            out.push('>');
            within(inside(xml), parts, math, out);
            out.push_str("</w:hyperlink>");
        }
        _ => {
            let math = math || name == "m:oMath" || name == "m:oMathPara";
            let mut inner = String::new();
            within(inside(xml), parts, math, &mut inner);
            // A paragraph, a run of a formula or a wrapper with nothing left in it says nothing.
            if inner.is_empty() && (!tag.ends_with("/>") || matches!(name, "w:p" | "w:r")) && !matches!(name, "w:tc") { return }
            open(name, tag, out);
            if inner.is_empty() { return out.push_str("/>") }
            out.push('>');
            out.push_str(&inner);
            out.push_str(&format!("</{name}>"));
        }
    }
}

/// What a stretch of a file's XML holds that a manuscript's text of it does not say, counted: so whoever reads the
/// text knows what there is to read in the file. Only what there is at least one of.
pub fn holds(xml: &str) -> Vec<(&'static str, usize)> {
    let count = |marks: &[&str]| marks.iter().map(|mark| xml.matches(mark).count()).sum::<usize>();
    let boxes = count(&["<w:txbxContent>"]);
    [
        ("tables", count(&["<w:tbl>"])),
        ("notes", count(&["<w:footnoteReference", "<w:endnoteReference"])),
        ("equations", count(&["<m:oMath>", "<m:oMath "])),
        ("textBoxes", boxes),
        ("pictures", count(&["<w:drawing"]).saturating_sub(boxes)),
        ("listItems", count(&["<w:numPr>"])),
        ("links", count(&["<w:hyperlink", "HYPERLINK "])),
        ("coloured", count(&["<w:color "])),
        ("highlighted", count(&["<w:highlight ", "<w:shd "])),
        ("italic", count(&["<w:i/>"])),
        ("bold", count(&["<w:b/>"])),
        ("revisions", count(&["<w:ins ", "<w:del ", "<w:moveFrom ", "<w:moveTo "])),
    ].into_iter().filter(|(_, n)| *n > 0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_xml_is_itself_without_what_says_nothing() {
        let noise = "<w:rFonts w:cs=\"Times New Roman\"/><w:color w:val=\"000000\" w:themeColor=\"text1\"/><w:sz w:val=\"24\"/><w:lang w:val=\"en-US\"/>";
        let body = format!("<w:p w14:paraId=\"4F89B064\" w:rsidR=\"00A01410\"><w:pPr><w:pStyle w:val=\"1\"/><w:spacing w:line=\"480\"/><w:rPr><w:b/></w:rPr></w:pPr><w:bookmarkStart w:id=\"0\" w:name=\"_Toc1\"/><w:r w:rsidRPr=\"00290E99\"><w:rPr>{noise}</w:rPr><w:t>Methods</w:t></w:r><w:bookmarkEnd w:id=\"0\"/></w:p>\
<w:p><w:r><w:rPr>{noise}</w:rPr><w:t xml:space=\"preserve\">The gene </w:t></w:r><w:proofErr w:type=\"spellStart\"/><w:r><w:rPr>{noise}<w:i/></w:rPr><w:t>MYB</w:t></w:r><w:proofErr w:type=\"spellEnd\"/><w:r><w:rPr><w:i/></w:rPr><w:t>28</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>72</w:t></w:r><w:r><w:rPr><w:color w:val=\"EE0000\"/><w:highlight w:val=\"yellow\"/></w:rPr><w:t xml:space=\"preserve\"> was</w:t></w:r><w:r><w:t xml:space=\"preserve\"> found</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r><w:r><w:t xml:space=\"preserve\">, see </w:t></w:r><w:hyperlink r:id=\"rId7\"><w:r><w:t>the data</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN EN.CITE {}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>(1)</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:commentRangeStart w:id=\"3\"/><w:r><w:commentReference w:id=\"3\"/></w:r></w:p>\
<w:p><w:pPr><w:spacing w:line=\"480\"/></w:pPr></w:p>\
<w:tbl><w:tblPr><w:tblW w:w=\"5000\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"2500\"/></w:tblGrid><w:tr w:rsidR=\"00A0\"><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w=\"2500\"/><w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:r><w:t>Gene</w:t></w:r></w:p></w:tc></w:tr></w:tbl>", "x".repeat(300));
        let mut zip = docx::Zip::read(&docx::tests::file(&body, "")).unwrap();
        zip.set("word/footnotes.xml", b"<?xml version=\"1.0\"?><w:footnotes><w:footnote w:type=\"separator\" w:id=\"0\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id=\"2\"><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr><w:r><w:footnoteRef/></w:r><w:r><w:t>Data of 2019 only.</w:t></w:r></w:p></w:footnote></w:footnotes>");
        zip.set("word/_rels/document.xml.rels", b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId7\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"https://example.org/data\" TargetMode=\"External\"/></Relationships>");
        let lean = lean(&zip.write()).unwrap();
        assert_eq!(lean.paragraphs, [0, 1]);
        assert_eq!(lean.blocks[0], "<w:p><w:pPr><w:pStyle w:val=\"1\"/></w:pPr><w:r><w:t>Methods</w:t></w:r></w:p>");
        // Runs set alike are one; fonts, sizes, black and the checker's marks are gone; a note stands in its mark, a
        // link has its address, a long code is cut and says so, and the comment's range is not here.
        let cut = format!("<w:instrText> ADDIN EN.CITE {}<!-- 115 more characters --></w:instrText>", "x".repeat(185));
        assert_eq!(lean.blocks[1], format!("<w:p><w:r><w:t>The gene </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>MYB28</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>72</w:t></w:r><w:r><w:rPr><w:color w:val=\"EE0000\"/><w:highlight w:val=\"yellow\"/></w:rPr><w:t> was</w:t></w:r><w:r><w:t> found</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr><w:r><w:t>Data of 2019 only.</w:t></w:r></w:p></w:footnoteReference></w:r><w:r><w:t>, see </w:t></w:r><w:hyperlink w:href=\"https://example.org/data\"><w:r><w:t>the data</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r>{cut}</w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>(1)</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>"));
        // An empty paragraph and the page set-up say nothing; a table is its cells, and which of them span others.
        assert_eq!((lean.blocks[2].as_str(), lean.blocks[3].as_str(), lean.blocks.len()), ("", "<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p><w:r><w:t>Gene</w:t></w:r></w:p></w:tc></w:tr></w:tbl>", 5));
        assert_eq!(holds(&lean.blocks.join("")), [("tables", 1), ("notes", 1), ("links", 1), ("coloured", 1), ("highlighted", 1), ("italic", 1)]);
    }
}
