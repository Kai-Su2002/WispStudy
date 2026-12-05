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

// ---- a Word file as lines of text

/// A Word file as the lines `read_text_file` and `search_text_file` read it (#567: a paper's supplement, its
/// figure legends and tables, kept as a `.docx`): a paragraph to a line, a heading with as many `#` as its
/// level; a table is a line `[表格 n]` and a line to each of its rows, the cells parted by ` | `; a picture
/// stands where it is as `[图片 n]` with what it is said to show, since the picture itself is not read; a
/// note is in brackets in its mark, and a text box's words are where the box is. Raised and lowered words are
/// `^72^` and `~2~`, as a manuscript writes them: `MYB28/29` with a raised `72` would read `MYB28/2972`. The
/// text is as Word shows it, its tracked changes accepted: what was struck is not there, nor a field's code.
pub fn lines(bytes: &[u8]) -> Result<Vec<String>> {
    let body = docx::body(bytes)?;
    let read = docx::read(bytes)?;
    let levels: std::collections::HashMap<usize, u8> = body.paragraphs.iter().zip(&read.paragraphs).filter_map(|(block, para)| Some((*block, para.level.or(para.title.then_some(1))?))).collect();
    let parts = Parts { footnotes: &body.footnotes, endnotes: &body.endnotes, rels: &body.rels };
    let mut count = Count::default();
    let mut out = vec![];
    for (n, xml) in body.blocks.iter().enumerate() {
        // The two ends of a content control around paragraphs say nothing.
        if xml.starts_with("</") || (xml.starts_with("<w:sdt") && !xml.ends_with("</w:sdt>")) { continue }
        let at = out.len();
        block(xml, &parts, &mut count, &mut out);
        if let (Some(level), true) = (levels.get(&n), out.len() == at + 1) { out[at] = format!("{} {}", "#".repeat(*level as usize), out[at]) }
    }
    Ok(out)
}

/// The tables and pictures met so far, to number the next.
#[derive(Default)]
struct Count {
    tables: usize,
    pictures: usize,
}

/// A block of the body as lines: a paragraph, a table, the paragraphs and tables in a content control.
fn block(xml: &str, parts: &Parts, count: &mut Count, out: &mut Vec<String>) {
    let name = match docx::node(xml, 0) {
        Some((docx::Node::Open(name, _) | docx::Node::Empty(name, _), _)) => name,
        _ => return,
    };
    match name {
        "w:p" => {
            let line = line_of(xml, parts, count);
            if !line.trim().is_empty() { out.push(line.trim().to_string()) }
        }
        "w:tbl" => {
            count.tables += 1;
            out.push(format!("[表格 {}]", count.tables));
            for (_, row) in children(inside(xml)).into_iter().filter(|(kid, _)| *kid == "w:tr") {
                let cells: Vec<String> = children(inside(row)).into_iter().filter(|(kid, _)| *kid == "w:tc").map(|(_, cell)| {
                    let mut lines = vec![];
                    for (_, piece) in children(inside(cell)) { block(piece, parts, count, &mut lines) }
                    lines.join(" ")
                }).collect();
                if cells.iter().any(|cell| !cell.is_empty()) { out.push(cells.join(" | ")) }
            }
        }
        "w:sdt" | "w:sdtContent" | "w:customXml" => {
            for (kid, piece) in children(inside(xml)) {
                if kid != "w:sdtPr" && kid != "w:sdtEndPr" { block(piece, parts, count, out) }
            }
        }
        _ => {}
    }
}

/// What a paragraph says, on one line.
fn line_of(xml: &str, parts: &Parts, count: &mut Count) -> String {
    let mut out = String::new();
    words(inside(xml), parts, count, None, &mut out);
    // Raised words of runs side by side are one: `^7^^2^` is `^72^`.
    out.replace("^^", "").replace("~~", "")
}

/// A mark put among the words (a picture, a note), a space on each side and no more.
fn aside(out: &mut String, mark: &str) {
    if !out.is_empty() && !out.ends_with(char::is_whitespace) { out.push(' ') }
    out.push_str(mark);
    out.push(' ');
}

/// The words of a stretch of a paragraph; `mark` is `^` or `~` inside a run set raised or lowered.
fn words(inner: &str, parts: &Parts, count: &mut Count, mark: Option<char>, out: &mut String) {
    for (name, piece) in children(inner) {
        match name {
            "w:t" | "m:t" => {
                let text = docx::unescape(inside(piece));
                if text.is_empty() { continue }
                match mark {
                    Some(mark) => out.push_str(&format!("{mark}{text}{mark}")),
                    None => out.push_str(&text),
                }
            }
            "w:tab" | "w:ptab" => out.push('\t'),
            "w:br" | "w:cr" => out.push(' '),
            "w:noBreakHyphen" => out.push('-'),
            "w:r" => {
                let rpr = children(inside(piece)).into_iter().find(|(kid, _)| *kid == "w:rPr").map_or("", |(_, rpr)| rpr);
                let set = rpr.find("<w:vertAlign").and_then(|at| attr(open_tag(&rpr[at..]), "w:val"));
                let mark = match set.as_deref() {
                    Some("superscript") => Some('^'),
                    Some("subscript") => Some('~'),
                    _ => None,
                };
                words(inside(piece), parts, count, mark, out);
            }
            // A picture is said where it is; a text box is its words.
            "w:drawing" | "w:pict" | "w:object" => match piece.find("<w:txbxContent") {
                Some(at) => {
                    let mut lines = vec![];
                    for (_, kid) in children(inside(&piece[at..element_end(piece, at)])) { block(kid, parts, count, &mut lines) }
                    if !lines.is_empty() { aside(out, &format!("[文本框：{}]", lines.join(" "))) }
                }
                None => {
                    count.pictures += 1;
                    let tag = piece.find("<wp:docPr").map_or("", |at| open_tag(&piece[at..]));
                    let about = ["descr", "title"].iter().filter_map(|name| attr(tag, name).map(|value| docx::unescape(&value).trim().to_string())).find(|value| !value.is_empty());
                    match about {
                        Some(about) => aside(out, &format!("[图片 {}：{about}]", count.pictures)),
                        None => aside(out, &format!("[图片 {}]", count.pictures)),
                    }
                }
            },
            // What Word of another year would show instead is the same thing again.
            "mc:AlternateContent" => {
                for (_, choice) in children(inside(piece)).into_iter().filter(|(kid, _)| *kid == "mc:Choice").take(1) { words(inside(choice), parts, count, mark, out) }
            }
            "w:footnoteReference" | "w:endnoteReference" => {
                let (notes, note) = if name == "w:footnoteReference" { (parts.footnotes, "w:footnote") } else { (parts.endnotes, "w:endnote") };
                let id = attr(open_tag(piece), "w:id").unwrap_or_default();
                let found = notes.find(&format!("<{note}s")).and_then(|at| children(inside(&notes[at..])).into_iter().find(|(kid, xml)| *kid == note && attr(open_tag(xml), "w:id").as_deref() == Some(id.as_str())));
                if let Some((_, xml)) = found {
                    let mut lines = vec![];
                    for (_, kid) in children(inside(xml)) { block(kid, parts, count, &mut lines) }
                    if !lines.is_empty() { aside(out, &format!("[注：{}]", lines.join(" "))) }
                }
            }
            // Struck words, a field's code and the settings say nothing here.
            "w:del" | "w:moveFrom" | "w:delText" | "w:instrText" | "w:delInstrText" | "w:pPr" | "w:rPr" | "w:fldData" | "mc:Fallback" | "" => {}
            _ => words(inside(piece), parts, count, mark, out),
        }
    }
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

    #[test]
    fn a_supplement_in_a_word_file_is_lines_of_its_text() {
        let up = "<w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>";
        let picture = "<w:drawing><wp:inline><wp:docPr id=\"1\" name=\"Picture 1\" descr=\"Gut sections &amp; staining\"/></wp:inline></w:drawing>";
        let body = format!("<w:p><w:pPr><w:pStyle w:val=\"1\"/></w:pPr><w:r><w:t>Supplementary Figures</w:t></w:r></w:p>\
<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"wps\">{picture}</mc:Choice><mc:Fallback><w:pict><v:shape/></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>\
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">Figure S1. </w:t></w:r><w:r><w:t>Villus length of</w:t></w:r><w:del w:id=\"1\" w:author=\"A\"><w:r><w:delText> old</w:delText></w:r></w:del><w:r><w:t xml:space=\"preserve\"> MYB28/29</w:t></w:r><w:r>{up}<w:t>7</w:t></w:r><w:r>{up}<w:t>2</w:t></w:r><w:r><w:t xml:space=\"preserve\"> in H</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"subscript\"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t>O</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN EN.CITE x</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>(1)</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>\
<w:p/>\
<w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>Gene</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Primer</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Muc2</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>ACGT</w:t></w:r></w:p><w:p><w:r><w:t>TGCA</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>\
<w:p><w:r><w:drawing><wp:anchor><wp:docPr id=\"2\" name=\"Text Box 2\"/><wps:txbx><w:txbxContent><w:p><w:r><w:t>Scale bar 50 µm</w:t></w:r></w:p></w:txbxContent></wps:txbx></wp:anchor></w:drawing></w:r><w:r><w:t>Figure S2. </w:t></w:r><w:r>{picture}</w:r></w:p>");
        let file = docx::tests::with_notes(&docx::tests::file(&body, ""), "<w:footnote w:id=\"1\"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>Mice of 8 weeks.</w:t></w:r></w:p></w:footnote>", "");
        assert_eq!(lines(&file).unwrap(), [
            "# Supplementary Figures",
            "[图片 1：Gut sections & staining]",
            "Figure S1. Villus length of MYB28/29^72^ in H~2~O [注：Mice of 8 weeks.] (1)",
            "[表格 1]",
            "Gene | Primer",
            "Muc2 | ACGT TGCA",
            "[文本框：Scale bar 50 µm] Figure S2. [图片 2：Gut sections & staining]",
        ]);
        // Read through the tools as a text file, and searched; an old .doc is told apart.
        let dir = std::env::temp_dir().join(format!("wisp-word-lines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("gut sup.docx"), &file).unwrap();
        let read = crate::pasted::read_file(&dir, "gut sup.docx", 1, 100, 0, 12_000).unwrap();
        assert_eq!(read["totalLines"].as_u64(), Some(7));
        let found = crate::pasted::search_file(&dir, "gut sup.docx", "muc2", false, false, 0, 30, 1).unwrap();
        assert_eq!(found["hunks"][0]["matchedLines"][0].as_u64(), Some(6));
        std::fs::write(dir.join("old.doc"), b"\xD0\xCF\x11\xE0").unwrap();
        assert!(crate::pasted::read_file(&dir, "old.doc", 1, 100, 0, 12_000).unwrap_err().to_string().contains(".docx"));
        std::fs::remove_dir_all(dir).ok();
    }
}
