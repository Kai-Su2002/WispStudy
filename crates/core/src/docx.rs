//! Word files (.docx) for 写作. One is read into its paragraphs, its
//! headings and the comments on them (`read`), and written again saying what
//! the manuscript says now, with the manuscript's comments (`rewrite`).
//!
//! Writing again changes as little as it can. The paragraphs of the file
//! and of the manuscript are matched by what they say (`align`); one that
//! says the same is left as it is to the byte, with its formatting, fields
//! and pictures; one that changed is changed inside the runs it has
//! (`Para::edited`), so the words that stayed keep their formatting and
//! what was put in takes that of the words before it. Tables, pictures,
//! footnotes, headers and everything else the manuscript does not hold stay
//! where they were. With `Options::track` the changes are written as Word's
//! revisions (`w:ins`, `w:del`), for the reader to accept or reject.
//!
//! A table written in the manuscript (`Wanted::table`) is matched with
//! nothing the file has: it is put in after the paragraph before it, as
//! Word's own table (`Table::xml`).
//!
//! A comment is Word's own (`word/comments.xml`, with the range it is about
//! marked in the text); those the file came with are never touched.
//!
//! The archive and the XML are read by hand: a paragraph that is not
//! changed must come out as it went in, which a parser that builds a tree
//! and writes it again would not promise.

use crate::ai::diff_tokens;
use crate::manuscript::{crc32, xml_escape as escape};
pub use crate::markdown::Align;
pub use crate::pptx::Picture;
use anyhow::{Result, anyhow, bail};
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::ops::Range;

const NOT_DOCX: &str = "这不是 Word 的 .docx 文件（旧的 .doc 和加了密码的文件读不了）。";

// ---- the archive

struct Entry {
    name: String,
    /// 0 stored, 8 deflated: `data` is as it stands in the archive.
    method: u16,
    crc: u32,
    size: u32,
    data: Vec<u8>,
}

/// A zip archive: read whole, its entries kept as they are packed, so one that is not changed is written back unchanged.
#[derive(Default)]
pub struct Zip {
    entries: Vec<Entry>,
}

fn le(bytes: &[u8], at: usize, width: usize) -> Result<usize> {
    let piece = at.checked_add(width).and_then(|end| bytes.get(at..end)).ok_or_else(|| anyhow!(NOT_DOCX))?;
    Ok(piece.iter().rev().fold(0usize, |n, b| n << 8 | *b as usize))
}

impl Zip {
    pub fn read(bytes: &[u8]) -> Result<Zip> {
        // The directory is named at the end of the file, before at most a comment.
        let end = (0..bytes.len().saturating_sub(21)).rev().take(70_000).find(|&at| bytes[at..].starts_with(b"PK\x05\x06")).ok_or_else(|| anyhow!(NOT_DOCX))?;
        let (count, mut at) = (le(bytes, end + 10, 2)?, le(bytes, end + 16, 4)?);
        if count == 0xFFFF || at == 0xFFFF_FFFF { bail!("这个文件太大，读不了。") }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if le(bytes, at, 4)? != 0x0201_4b50 { bail!(NOT_DOCX) }
            let (flags, method, crc, packed, size) = (le(bytes, at + 8, 2)?, le(bytes, at + 10, 2)?, le(bytes, at + 16, 4)?, le(bytes, at + 20, 4)?, le(bytes, at + 24, 4)?);
            let (name, extra, comment, local) = (le(bytes, at + 28, 2)?, le(bytes, at + 30, 2)?, le(bytes, at + 32, 2)?, le(bytes, at + 42, 4)?);
            if flags & 1 != 0 { bail!("这个 Word 文件加了密码，读不了。") }
            if method != 0 && method != 8 { bail!(NOT_DOCX) }
            let start = local + 30 + le(bytes, local + 26, 2)? + le(bytes, local + 28, 2)?;
            let data = start.checked_add(packed).and_then(|end| bytes.get(start..end)).ok_or_else(|| anyhow!(NOT_DOCX))?.to_vec();
            let name_bytes = bytes.get(at + 46..at + 46 + name).ok_or_else(|| anyhow!(NOT_DOCX))?;
            entries.push(Entry { name: String::from_utf8_lossy(name_bytes).into_owned(), method: method as u16, crc: crc as u32, size: size as u32, data });
            at += 46 + name + extra + comment;
        }
        Ok(Zip { entries })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.iter().any(|entry| entry.name == name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.name.as_str())
    }

    /// An entry's content, unpacked.
    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.entries.iter().find(|entry| entry.name == name) else { return Ok(None) };
        if entry.method == 0 { return Ok(Some(entry.data.clone())) }
        // The size an archive claims is a hint, not a promise: a damaged one may claim gigabytes.
        let mut out = Vec::with_capacity((entry.size as usize).min(1 << 20));
        // No part of a document is this large: an archive that says so is not one.
        flate2::read::DeflateDecoder::new(&entry.data[..]).take(1 << 29).read_to_end(&mut out).map_err(|_| anyhow!(NOT_DOCX))?;
        Ok(Some(out))
    }

    /// An entry as text; empty when it is not there.
    pub fn text(&self, name: &str) -> Result<String> {
        Ok(self.get(name)?.map(|bytes| String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()).unwrap_or_default())
    }

    /// Put an entry in, or another content in its place.
    pub fn set(&mut self, name: &str, data: &[u8]) {
        let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = packer.write_all(data).and_then(|_| packer.finish()).ok().filter(|packed| packed.len() < data.len());
        let entry = Entry { name: name.to_string(), method: if packed.is_some() { 8 } else { 0 }, crc: crc32(data), size: data.len() as u32, data: packed.unwrap_or_else(|| data.to_vec()) };
        match self.entries.iter_mut().find(|entry| entry.name == name) {
            Some(found) => *found = entry,
            None => self.entries.push(entry),
        }
    }

    pub fn write(&self) -> Vec<u8> {
        let (mut out, mut central) = (Vec::new(), Vec::new());
        let u16le = |v: &mut Vec<u8>, n: u16| v.extend_from_slice(&n.to_le_bytes());
        let u32le = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
        for entry in &self.entries {
            let (offset, packed) = (out.len() as u32, entry.data.len() as u32);
            // Version 2.0, UTF-8 names (bit 11), dated 1980-01-01.
            u32le(&mut out, 0x0403_4b50);
            for n in [20, 0x0800, entry.method, 0, 0x21] { u16le(&mut out, n) }
            for n in [entry.crc, packed, entry.size] { u32le(&mut out, n) }
            u16le(&mut out, entry.name.len() as u16);
            u16le(&mut out, 0);
            out.extend_from_slice(entry.name.as_bytes());
            out.extend_from_slice(&entry.data);
            u32le(&mut central, 0x0201_4b50);
            for n in [20, 20, 0x0800, entry.method, 0, 0x21] { u16le(&mut central, n) }
            for n in [entry.crc, packed, entry.size] { u32le(&mut central, n) }
            for n in [entry.name.len() as u16, 0, 0, 0, 0] { u16le(&mut central, n) }
            u32le(&mut central, 0);
            u32le(&mut central, offset);
            central.extend_from_slice(entry.name.as_bytes());
        }
        let (start, length) = (out.len() as u32, central.len() as u32);
        out.extend_from_slice(&central);
        u32le(&mut out, 0x0605_4b50);
        for n in [0, 0, self.entries.len() as u16, self.entries.len() as u16] { u16le(&mut out, n) }
        u32le(&mut out, length);
        u32le(&mut out, start);
        u16le(&mut out, 0);
        out
    }

    /// The part that holds the document's text: named by the package, `word/document.xml` by custom.
    fn main(&self) -> Result<String> {
        let named = relationships(&self.text("_rels/.rels")?).into_iter().find(|(kind, _)| kind.ends_with("/officeDocument")).map(|(_, target)| target.trim_start_matches('/').to_string());
        let main = named.unwrap_or_else(|| "word/document.xml".into());
        if !self.has(&main) { bail!("这个文件里没有 Word 文档的正文。") }
        Ok(main)
    }
}

/// The relationships of a part: (type, target).
fn relationships(xml: &str) -> Vec<(String, String)> {
    let (mut out, mut at) = (vec![], 0);
    while let Some(found) = xml[at..].find("<Relationship ") {
        let Some((Node::Open(_, tag) | Node::Empty(_, tag), end)) = node(xml, at + found) else { break };
        out.push((attr(tag, "Type").unwrap_or_default(), attr(tag, "Target").unwrap_or_default()));
        at = end;
    }
    out
}

/// Where a part's relationships are kept.
pub(crate) fn rels_of(part: &str) -> String {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    if folder.is_empty() { format!("_rels/{file}.rels") } else { format!("{folder}/_rels/{file}.rels") }
}

/// The part a relationship of `part` leads to.
pub(crate) fn beside(part: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') { return absolute.to_string() }
    let mut path: Vec<&str> = part.split('/').collect();
    path.pop();
    for piece in target.split('/') {
        match piece {
            ".." => drop(path.pop()),
            "." | "" => {}
            piece => path.push(piece),
        }
    }
    path.join("/")
}

// ---- XML, as it is written

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Node<'a> {
    /// A tag that opens an element: its name, and the tag as written.
    Open(&'a str, &'a str),
    /// An element without content.
    Empty(&'a str, &'a str),
    Close,
    /// Text between tags; a comment or an instruction, which are kept the same way.
    Text(&'a str),
}

/// The piece of XML that starts at `at`, and where the next one starts.
pub(crate) fn node(src: &str, at: usize) -> Option<(Node<'_>, usize)> {
    let rest = src.get(at..).filter(|rest| !rest.is_empty())?;
    if !rest.starts_with('<') {
        let end = rest.find('<').unwrap_or(rest.len());
        return Some((Node::Text(&rest[..end]), at + end));
    }
    for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>"), ("<!", ">")] {
        if rest.starts_with(open) {
            let end = rest.find(close).map_or(rest.len(), |i| i + close.len());
            return Some((Node::Text(&rest[..end]), at + end));
        }
    }
    // The tag ends at the first `>` outside a quoted value.
    let (mut quote, mut end) = (0u8, rest.len());
    for (i, b) in rest.bytes().enumerate() {
        if quote != 0 {
            if b == quote { quote = 0 }
        } else if b == b'"' || b == b'\'' {
            quote = b
        } else if b == b'>' {
            end = i + 1;
            break;
        }
    }
    let tag = &rest[..end];
    if tag.starts_with("</") { return Some((Node::Close, at + end)) }
    let name = tag[1..].split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().unwrap_or("");
    Some((if tag.ends_with("/>") { Node::Empty(name, tag) } else { Node::Open(name, tag) }, at + end))
}

/// Where the element (or other piece) that starts at `at` ends.
pub(crate) fn element_end(src: &str, at: usize) -> usize {
    let (mut depth, mut at) = (0usize, at);
    while let Some((piece, end)) = node(src, at) {
        match piece {
            Node::Open(..) => depth += 1,
            Node::Close => depth = depth.saturating_sub(1),
            _ => {}
        }
        at = end;
        if depth == 0 { break }
    }
    at
}

/// The pieces of an element's content: each element whole under its name, anything else without one.
pub(crate) fn children(inner: &str) -> Vec<(&str, &str)> {
    let (mut out, mut at) = (vec![], 0);
    while let Some((piece, end)) = node(inner, at) {
        let (name, end) = match piece {
            Node::Open(name, _) => (name, element_end(inner, at)),
            Node::Empty(name, _) => (name, end),
            Node::Close | Node::Text(_) => ("", end),
        };
        out.push((name, &inner[at..end]));
        at = end;
    }
    out
}

pub(crate) fn open_tag(xml: &str) -> &str {
    match node(xml, 0) {
        Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) => tag,
        _ => "",
    }
}

/// What is between an element's opening and closing tags.
pub(crate) fn inside(xml: &str) -> &str {
    let open = open_tag(xml);
    if open.is_empty() || open.ends_with("/>") { return "" }
    let end = xml.rfind("</").unwrap_or(xml.len());
    xml.get(open.len()..end).unwrap_or("")
}

fn has_content(xml: &str) -> bool {
    let open = open_tag(xml);
    !open.is_empty() && !open.ends_with("/>")
}

pub(crate) fn attr(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = tag[from..].find(name) {
        let at = from + found;
        let after = &tag[at + name.len()..];
        if tag[..at].ends_with(char::is_whitespace) && after.starts_with('=') {
            let quote = after[1..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let value = &after[2..];
            return Some(unescape(&value[..value.find(quote)?]));
        }
        from = at + name.len();
    }
    None
}

/// The `w:val` of the first element of this name in `xml`.
fn val_of(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let mut from = 0;
    while let Some(found) = xml[from..].find(&open) {
        let at = from + found;
        if xml[at + open.len()..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            return match node(xml, at) {
                Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) => attr(tag, "w:val"),
                _ => None,
            };
        }
        from = at + open.len();
    }
    None
}

/// The switch of this name (`w:b`, `w:i`) is set in `xml`: there, and its `w:val` not one that turns it off.
fn switched_on(xml: &str, name: &str) -> bool {
    let open = format!("<{name}");
    let mut from = 0;
    while let Some(found) = xml[from..].find(&open) {
        let at = from + found;
        if xml[at + open.len()..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            return !matches!(val_of(&xml[at..], name).as_deref(), Some("0" | "false" | "off"));
        }
        from = at + open.len();
    }
    false
}

/// `xml` without the elements of this name.
pub(crate) fn without(xml: &str, name: &str) -> String {
    let (mut out, mut at, open) = (String::new(), 0, format!("<{name}"));
    while let Some(found) = xml[at..].find(&open) {
        let start = at + found;
        let after = start + open.len();
        if xml[after..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            out.push_str(&xml[at..start]);
            at = element_end(xml, start);
        } else {
            out.push_str(&xml[at..after]);
            at = after;
        }
    }
    out.push_str(&xml[at..]);
    out
}

pub(crate) fn unescape(text: &str) -> String {
    if !text.contains('&') { return text.to_string() }
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..end];
            let code = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) { u32::from_str_radix(hex, 16).ok() } else { name.strip_prefix('#').and_then(|n| n.parse().ok()) };
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => code.and_then(char::from_u32),
            };
            c.map(|c| (c, end + 1))
        });
        match named {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn text_xml(tag: &str, text: &str) -> String {
    format!("<{tag} xml:space=\"preserve\">{}</{tag}>", escape(text))
}

// ---- a paragraph

/// A paragraph as far as its text goes: runs of text, what wraps runs (a
/// link, a field, another's insertion), and everything else as written.
#[derive(Clone, Debug)]
struct Para {
    /// The opening tag.
    open: String,
    /// `w:pPr` as written; empty without one.
    ppr: String,
    items: Vec<Item>,
}

#[derive(Clone, Debug)]
enum Item {
    Run(Run),
    /// `ins`: the runs inside are another's insertion that is not accepted yet.
    Wrap { open: String, close: String, items: Vec<Item>, ins: bool },
    /// Without text of its own: a bookmark, where a comment starts, text that was struck, an equation.
    Raw(String),
}

#[derive(Clone, Debug)]
struct Run {
    open: String,
    rpr: String,
    parts: Vec<Part>,
}

#[derive(Clone, Debug)]
enum Part {
    Text(String),
    /// A tab or a line break: written as it was, read as this one character.
    Shown(String, &'static str),
    /// A footnote's number, a picture, a field's code: no text.
    Raw(String),
}

impl Part {
    fn len(&self) -> usize {
        match self {
            Part::Text(text) => text.len(),
            Part::Shown(_, shown) => shown.len(),
            Part::Raw(_) => 0,
        }
    }
}

/// What goes with the words around it when they are struck: a picture or a note's number, not a mark that has its other half elsewhere.
fn is_content(xml: &str) -> bool {
    ["<w:drawing", "<w:pict", "<w:object", "<w:footnoteReference", "<w:endnoteReference", "<w:sym", "<mc:AlternateContent"].iter().any(|open| xml.starts_with(open))
}

// ---- how a file is read

/// The reading a manuscript taken in now is made by, kept with it (`manuscript::Source::reading`). The first one
/// (1) read a run's words as written whatever its font (a letter set in Symbol, which shows μ, as `m`), read hidden
/// words, and read nothing of a symbol put in, of a page break, or of the paragraphs in a content control around
/// them. What a file's paragraphs say is what a manuscript is compared with when it is written back, so a
/// manuscript of the first reading has its file read that way for good (`reading`).
pub const READING: u8 = 2;

thread_local! {
    static FIRST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it is held, this thread reads files as the reading `version` did.
pub struct ReadAs(bool);

pub fn reading(version: u8) -> ReadAs {
    ReadAs(FIRST.with(|first| first.replace(version == 1)))
}

impl Drop for ReadAs {
    fn drop(&mut self) {
        FIRST.with(|first| first.set(self.0));
    }
}

fn first_reading() -> bool {
    FIRST.with(|first| first.get())
}

/// What Word shows for a character of the Symbol font, by its code there (Adobe's Symbol encoding, as Unicode
/// publishes it: `MAPPINGS/VENDORS/ADOBE/symbol.txt`); the codes that show the character they are (digits, brackets)
/// and the pieces large brackets are built of are not among them. Where the table names two (`6D`: micro sign or mu)
/// the Greek letter is taken.
const SYMBOLS: [(u8, &str); 133] = [(0x22, "∀"), (0x24, "∃"), (0x27, "∋"), (0x2A, "∗"), (0x2D, "−"), (0x40, "≅"), (0x41, "Α"), (0x42, "Β"), (0x43, "Χ"), (0x44, "Δ"), (0x45, "Ε"), (0x46, "Φ"), (0x47, "Γ"), (0x48, "Η"), (0x49, "Ι"), (0x4A, "ϑ"), (0x4B, "Κ"), (0x4C, "Λ"), (0x4D, "Μ"), (0x4E, "Ν"), (0x4F, "Ο"), (0x50, "Π"), (0x51, "Θ"), (0x52, "Ρ"), (0x53, "Σ"), (0x54, "Τ"), (0x55, "Υ"), (0x56, "ς"), (0x57, "Ω"), (0x58, "Ξ"), (0x59, "Ψ"), (0x5A, "Ζ"), (0x5C, "∴"), (0x5E, "⊥"), (0x61, "α"), (0x62, "β"), (0x63, "χ"), (0x64, "δ"), (0x65, "ε"), (0x66, "φ"), (0x67, "γ"), (0x68, "η"), (0x69, "ι"), (0x6A, "ϕ"), (0x6B, "κ"), (0x6C, "λ"), (0x6D, "μ"), (0x6E, "ν"), (0x6F, "ο"), (0x70, "π"), (0x71, "θ"), (0x72, "ρ"), (0x73, "σ"), (0x74, "τ"), (0x75, "υ"), (0x76, "ϖ"), (0x77, "ω"), (0x78, "ξ"), (0x79, "ψ"), (0x7A, "ζ"), (0x7E, "∼"), (0xA0, "€"), (0xA1, "ϒ"), (0xA2, "′"), (0xA3, "≤"), (0xA4, "⁄"), (0xA5, "∞"), (0xA6, "ƒ"), (0xA7, "♣"), (0xA8, "♦"), (0xA9, "♥"), (0xAA, "♠"), (0xAB, "↔"), (0xAC, "←"), (0xAD, "↑"), (0xAE, "→"), (0xAF, "↓"), (0xB0, "°"), (0xB1, "±"), (0xB2, "″"), (0xB3, "≥"), (0xB4, "×"), (0xB5, "∝"), (0xB6, "∂"), (0xB7, "•"), (0xB8, "÷"), (0xB9, "≠"), (0xBA, "≡"), (0xBB, "≈"), (0xBC, "…"), (0xBF, "↵"), (0xC0, "ℵ"), (0xC1, "ℑ"), (0xC2, "ℜ"), (0xC3, "℘"), (0xC4, "⊗"), (0xC5, "⊕"), (0xC6, "∅"), (0xC7, "∩"), (0xC8, "∪"), (0xC9, "⊃"), (0xCA, "⊇"), (0xCB, "⊄"), (0xCC, "⊂"), (0xCD, "⊆"), (0xCE, "∈"), (0xCF, "∉"), (0xD0, "∠"), (0xD1, "∇"), (0xD2, "®"), (0xD3, "©"), (0xD4, "™"), (0xD5, "∏"), (0xD6, "√"), (0xD7, "⋅"), (0xD8, "¬"), (0xD9, "∧"), (0xDA, "∨"), (0xDB, "⇔"), (0xDC, "⇐"), (0xDD, "⇑"), (0xDE, "⇒"), (0xDF, "⇓"), (0xE0, "◊"), (0xE1, "〈"), (0xE2, "®"), (0xE3, "©"), (0xE4, "™"), (0xE5, "∑"), (0xF1, "〉"), (0xF2, "∫"), (0xF3, "⌠"), (0xF5, "⌡")];

pub(crate) fn symbol(code: u32) -> Option<&'static str> {
    // Word keeps such a character as its code, or as the code in the private-use row `F0xx`.
    let code = match code {
        0xF020..=0xF0FF => code - 0xF000,
        0x20..=0xFF => code,
        _ => return None,
    };
    SYMBOLS.iter().find(|(known, _)| *known as u32 == code).map(|(_, shown)| *shown)
}

/// Whether a run is set in the Symbol font, where a letter shows another character.
fn symbol_font(rpr: &str) -> bool {
    if rpr.is_empty() { return false }
    children(inside(rpr)).into_iter().find(|(name, _)| *name == "w:rFonts").is_some_and(|(_, fonts)| ["w:ascii", "w:hAnsi"].iter().any(|name| attr(open_tag(fonts), name).is_some_and(|font| font.eq_ignore_ascii_case("Symbol"))))
}

/// A content control around paragraphs: where its content begins and ends in it. Not a table of contents, which
/// Word keeps in one.
fn sdt_blocks(xml: &str) -> Option<(usize, usize)> {
    let (_, content) = children(inside(xml)).into_iter().find(|(name, piece)| *name == "w:sdtContent" && has_content(piece))?;
    let start = content.as_ptr() as usize - xml.as_ptr() as usize;
    let (opened, closed) = (start + open_tag(content).len(), start + content.len() - "</w:sdtContent>".len());
    (content.ends_with("</w:sdtContent>") && closed >= opened && !xml[..opened].contains("Table of Contents")).then_some((opened, closed))
}

fn parse_run(xml: &str) -> Run {
    let mut run = Run { open: open_tag(xml).to_string(), rpr: String::new(), parts: vec![] };
    let first = first_reading();
    let (mut hidden, mut symbols) = (false, false);
    for (name, piece) in children(inside(xml)) {
        match name {
            "w:rPr" if run.rpr.is_empty() && run.parts.is_empty() => {
                run.rpr = piece.to_string();
                (hidden, symbols) = (!first && switched_on(&run.rpr, "w:vanish"), !first && symbol_font(&run.rpr));
            }
            // Hidden words are no words to a reader: they stay where they are, and nothing reads them.
            _ if hidden => run.parts.push(Part::Raw(piece.to_string())),
            // In the Symbol font each character is read as what it shows, and kept as it is written.
            "w:t" if has_content(piece) && symbols => {
                let mut plain = String::new();
                for c in unescape(inside(piece)).chars() {
                    let Some(shown) = symbol(c as u32) else {
                        plain.push(c);
                        continue;
                    };
                    if !plain.is_empty() { run.parts.push(Part::Text(std::mem::take(&mut plain))) }
                    run.parts.push(Part::Shown(text_xml("w:t", &c.to_string()), shown));
                }
                if !plain.is_empty() { run.parts.push(Part::Text(plain)) }
            }
            "w:t" if has_content(piece) => run.parts.push(Part::Text(unescape(inside(piece)))),
            "w:tab" | "w:cr" => run.parts.push(Part::Shown(piece.to_string(), " ")),
            // A break to a new page or column parts two words as a break of the line does.
            "w:br" if !first || matches!(attr(open_tag(piece), "w:type").as_deref(), None | Some("textWrapping")) => run.parts.push(Part::Shown(piece.to_string(), " ")),
            "w:noBreakHyphen" => run.parts.push(Part::Shown(piece.to_string(), "-")),
            // A symbol put in from the Symbol font (`w:sym`): the character it shows.
            "w:sym" if !first && attr(open_tag(piece), "w:font").is_some_and(|font| font.eq_ignore_ascii_case("Symbol")) => {
                match attr(open_tag(piece), "w:char").and_then(|code| u32::from_str_radix(&code, 16).ok()).and_then(symbol) {
                    Some(shown) => run.parts.push(Part::Shown(piece.to_string(), shown)),
                    None => run.parts.push(Part::Raw(piece.to_string())),
                }
            }
            _ => run.parts.push(Part::Raw(piece.to_string())),
        }
    }
    run
}

fn parse_item(name: &str, xml: &str) -> Item {
    if !has_content(xml) { return Item::Raw(xml.to_string()) }
    match name {
        "w:r" => Item::Run(parse_run(xml)),
        "w:hyperlink" | "w:smartTag" | "w:fldSimple" | "w:ins" | "w:moveTo" | "w:customXml" | "w:dir" | "w:bdo" => {
            Item::Wrap { open: open_tag(xml).to_string(), close: format!("</{name}>"), items: children(inside(xml)).into_iter().map(|(name, piece)| parse_item(name, piece)).collect(), ins: name == "w:ins" || name == "w:moveTo" }
        }
        // A content control: its runs are in `w:sdtContent`, after its properties.
        "w:sdt" => {
            let Some((_, content)) = children(inside(xml)).into_iter().find(|(name, piece)| *name == "w:sdtContent" && has_content(piece)) else { return Item::Raw(xml.to_string()) };
            let start = content.as_ptr() as usize - xml.as_ptr() as usize;
            let (opened, closed) = (start + open_tag(content).len(), start + content.len() - "</w:sdtContent>".len());
            if !content.ends_with("</w:sdtContent>") || closed < opened { return Item::Raw(xml.to_string()) }
            Item::Wrap { open: xml[..opened].to_string(), close: xml[closed..].to_string(), items: children(&xml[opened..closed]).into_iter().map(|(name, piece)| parse_item(name, piece)).collect(), ins: false }
        }
        _ => Item::Raw(xml.to_string()),
    }
}

/// What a paragraph is made of, in order.
enum Leaf<'a> {
    Text(&'a str),
    Raw(&'a str),
}

fn leaves<'a>(items: &'a [Item], f: &mut dyn FnMut(Leaf<'a>)) {
    for item in items {
        match item {
            Item::Raw(xml) => f(Leaf::Raw(xml)),
            Item::Wrap { items, .. } => leaves(items, f),
            Item::Run(run) => {
                for part in &run.parts {
                    match part {
                        Part::Text(text) => f(Leaf::Text(text)),
                        Part::Shown(_, shown) => f(Leaf::Text(shown)),
                        Part::Raw(xml) => f(Leaf::Raw(xml)),
                    }
                }
            }
        }
    }
}

fn write_items(items: &[Item], out: &mut String) {
    for item in items {
        match item {
            Item::Raw(xml) => out.push_str(xml),
            Item::Wrap { open, close, items, .. } => {
                out.push_str(open);
                write_items(items, out);
                out.push_str(close);
            }
            Item::Run(run) => {
                out.push_str(&run.open);
                out.push_str(&run.rpr);
                for part in &run.parts {
                    match part {
                        Part::Text(text) => out.push_str(&text_xml("w:t", text)),
                        Part::Shown(xml, _) | Part::Raw(xml) => out.push_str(xml),
                    }
                }
                out.push_str("</w:r>");
            }
        }
    }
}

impl Run {
    fn len(&self) -> usize {
        self.parts.iter().map(Part::len).sum()
    }

    /// Cut the run in two at byte `cut` of its text: this one keeps what is before, the one returned has the rest.
    fn split(&mut self, cut: usize) -> Run {
        let mut right = Run { open: self.open.clone(), rpr: self.rpr.clone(), parts: vec![] };
        let mut pos = 0;
        for part in std::mem::take(&mut self.parts) {
            let len = part.len();
            if pos + len <= cut {
                self.parts.push(part);
            } else if pos >= cut {
                right.parts.push(part);
            } else if let Part::Text(text) = part {
                let at = text.floor_char_boundary(cut - pos);
                self.parts.push(Part::Text(text[..at].to_string()));
                right.parts.push(Part::Text(text[at..].to_string()));
            } else {
                right.parts.push(part);
            }
            pos += len;
        }
        right
    }
}

/// How many bytes of text these items hold.
fn width(items: &[Item]) -> usize {
    let mut bytes = 0;
    leaves(items, &mut |leaf| {
        if let Leaf::Text(text) = leaf { bytes += text.len() }
    });
    bytes
}

/// Put `xml` at byte `at` of the text these items hold, cutting a run where it falls inside one. Whether it found the place.
///
/// `through`: the thing is a field's mark, which stands inside an insertion like the words it is about.
fn place(items: &mut Vec<Item>, pos: &mut usize, at: usize, xml: &str, end: bool, through: bool) -> bool {
    let mut n = 0;
    while n < items.len() {
        let mut cut = None;
        match &mut items[n] {
            Item::Raw(_) => {}
            // A revision is not cut by a range: one that starts or ends in another's insertion or in one just made
            // stands before or after all of it. A mark inside `w:ins` is itself read as inserted, and some readers
            // (LibreOffice) then take the words the range covers before the insertion as inserted too.
            Item::Wrap { items: inner, ins: true, .. } if !through => {
                let (from, to) = (*pos, *pos + width(inner));
                *pos = to;
                if if end { from < at && at <= to } else { from <= at && at < to } { cut = Some((if end { n + 1 } else { n }, None)) }
            }
            Item::Wrap { items: inner, .. } => {
                if place(inner, pos, at, xml, end, through) { return true }
            }
            Item::Run(run) => {
                let (from, to) = (*pos, *pos + run.len());
                *pos = to;
                // A range starts before the character at `at`, and ends after the one before it.
                if if end { from < at && at <= to } else { from <= at && at < to } {
                    cut = Some(if at == from { (n, None) } else if at == to { (n + 1, None) } else { (n + 1, Some(run.split(at - from))) });
                }
            }
        }
        if let Some((index, right)) = cut {
            items.insert(index, Item::Raw(xml.to_string()));
            if let Some(right) = right { items.insert(index + 1, Item::Run(right)) }
            return true;
        }
        n += 1;
    }
    false
}

impl Para {
    fn parse(xml: &str) -> Para {
        let open = open_tag(xml);
        let mut para = Para { open: open.strip_suffix("/>").map_or(open.to_string(), |tag| format!("{}>", tag.trim_end())), ppr: String::new(), items: vec![] };
        for (name, piece) in children(inside(xml)) {
            if name == "w:pPr" && para.ppr.is_empty() && para.items.is_empty() { para.ppr = piece.to_string() } else { para.items.push(parse_item(name, piece)) }
        }
        para
    }

    /// What the paragraph says: text that was struck does not count, text put in does.
    /// Who inserted most of its words as a tracked change not accepted yet (`w:ins`'s `w:author`): the one
    /// whose insertions are at least half of them; empty when nobody's are.
    fn inserted_by(&self) -> String {
        fn count(items: &[Item], by: Option<&str>, tally: &mut Vec<(String, usize)>, total: &mut usize) {
            for item in items {
                match item {
                    Item::Wrap { open, items, ins, .. } => {
                        let author = if *ins { attr(open, "w:author") } else { None };
                        count(items, author.as_deref().or(by), tally, total);
                    }
                    Item::Run(run) => {
                        let words: usize = run.parts.iter().map(|part| match part { Part::Text(text) => text.chars().filter(|c| !c.is_whitespace()).count(), Part::Shown(..) | Part::Raw(_) => 0 }).sum();
                        *total += words;
                        if let Some(by) = by.filter(|by| !by.trim().is_empty() && words > 0) {
                            match tally.iter_mut().find(|(name, _)| name == by) {
                                Some(held) => held.1 += words,
                                None => tally.push((by.to_string(), words)),
                            }
                        }
                    }
                    Item::Raw(_) => {}
                }
            }
        }
        let (mut tally, mut total) = (vec![], 0);
        count(&self.items, None, &mut tally, &mut total);
        tally.into_iter().max_by_key(|(_, n)| *n).filter(|(_, n)| total > 0 && n * 2 >= total).map(|(name, _)| name.trim().to_string()).unwrap_or_default()
    }

    fn text(&self) -> String {
        let mut out = String::new();
        leaves(&self.items, &mut |leaf| {
            if let Leaf::Text(text) = leaf { out.push_str(text) }
        });
        out
    }

    /// The words whose run is set a way (`set`, of a run's properties), in bytes of the text without the spaces around it.
    fn set_so(&self, set: &dyn Fn(&str) -> bool) -> Vec<Range<usize>> {
        let text = self.text();
        let (lead, length) = (text.len() - text.trim_start().len(), text.trim().len());
        let place = |at: usize| at.saturating_sub(lead).min(length);
        let (mut out, mut at): (Vec<Range<usize>>, usize) = (vec![], 0);
        for run in self.runs() {
            let (start, end) = (place(at), place(at + run.len()));
            at += run.len();
            if !set(&run.rpr) { continue }
            match out.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ if end > start => out.push(start..end),
                _ => {}
            }
        }
        out
    }

    /// `ReadPara::set`.
    fn set(&self) -> Vec<(Range<usize>, Set)> {
        let text = self.text();
        let (lead, length) = (text.len() - text.trim_start().len(), text.trim().len());
        let place = |at: usize| at.saturating_sub(lead).min(length);
        let (mut out, mut at): (Vec<(Range<usize>, Set)>, usize) = (vec![], 0);
        for run in self.runs() {
            let (start, end) = (place(at), place(at + run.len()));
            at += run.len();
            let set = Set::of(&run.rpr);
            if end <= start || set == Set::default() { continue }
            match out.last_mut() {
                Some((last, same)) if last.end == start && *same == set => last.end = end,
                _ => out.push((start..end, set)),
            }
        }
        out
    }

    /// The runs with words in them, in order.
    fn runs(&self) -> Vec<&Run> {
        fn runs<'a>(items: &'a [Item], out: &mut Vec<&'a Run>) {
            for item in items {
                match item {
                    Item::Run(run) if run.len() > 0 => out.push(run),
                    Item::Wrap { items, .. } => runs(items, out),
                    _ => {}
                }
            }
        }
        let mut found = vec![];
        runs(&self.items, &mut found);
        found
    }

    /// Where in the text the words turn to another setting a reader sees: raised or lowered, italics, bold, the Symbol font. A word
    /// of the comparison (`ops`) may run across one, `29` of a gene's name in italics and the raised `72` after it.
    fn seams(&self) -> Vec<usize> {
        let set = |run: &Run| (val_of(&run.rpr, "w:vertAlign"), lift(&run.rpr).signum(), switched_on(&run.rpr, "w:i"), switched_on(&run.rpr, "w:b"), symbol_font(&run.rpr));
        let found = self.runs();
        let (mut out, mut at) = (vec![], 0);
        for pair in found.windows(2) {
            at += pair[0].len();
            if set(pair[0]) != set(pair[1]) { out.push(at) }
        }
        out
    }

    /// Every run with words in it is set in bold: a heading made by hand, without a heading style.
    fn bold(&self) -> bool {
        fn runs(items: &[Item], seen: &mut usize, bold: &mut bool) {
            for item in items {
                match item {
                    Item::Run(run) => {
                        if run.parts.iter().any(|part| matches!(part, Part::Text(text) if !text.trim().is_empty())) {
                            *seen += 1;
                            *bold &= switched_on(&run.rpr, "w:b");
                        }
                    }
                    Item::Wrap { items, .. } => runs(items, seen, bold),
                    Item::Raw(_) => {}
                }
            }
        }
        let (mut seen, mut bold) = (0, true);
        runs(&self.items, &mut seen, &mut bold);
        seen > 0 && bold
    }

    fn xml(&self) -> String {
        let mut out = format!("{}{}", self.open, self.ppr);
        write_items(&self.items, &mut out);
        out.push_str("</w:p>");
        out
    }

    /// Put something without width at byte `at` of the text: where a comment's range starts, or (`end`) where it ends.
    fn insert(&mut self, at: usize, xml: &str, end: bool) {
        self.insert_as(at, xml, end, false)
    }

    fn insert_as(&mut self, at: usize, xml: &str, end: bool, through: bool) {
        let mut pos = 0;
        if place(&mut self.items, &mut pos, at, xml, end, through) { return }
        // Before all text, or after all of it.
        if end && at == 0 { self.items.insert(0, Item::Raw(xml.to_string())) } else { self.items.push(Item::Raw(xml.to_string())) }
    }

    /// The heading's level as the paragraph itself says it; its style may say one too.
    fn outline(&self) -> Option<u8> {
        val_of(&self.ppr, "w:outlineLvl").and_then(|level| level.parse::<u8>().ok()).filter(|level| *level < 9).map(|level| level + 1)
    }

    fn style(&self) -> String {
        val_of(&self.ppr, "w:pStyle").unwrap_or_default()
    }

    /// A paragraph that cannot go when its text does: it ends a section of the document, or holds a picture.
    fn must_stay(&self) -> bool {
        let mut content = self.ppr.contains("<w:sectPr");
        leaves(&self.items, &mut |leaf| {
            if let Leaf::Raw(xml) = leaf { content |= is_content(xml) || xml.starts_with("<m:oMath") }
        });
        content
    }

    /// The run properties of the paragraph's mark, when they are plain formatting.
    fn mark_rpr(&self) -> String {
        let rpr = children(inside(&self.ppr)).into_iter().find(|(name, _)| *name == "w:rPr").map(|(_, piece)| piece.to_string()).unwrap_or_default();
        if ["<w:ins", "<w:del", "<w:moveFrom", "<w:moveTo", "<w:rPrChange"].iter().any(|mark| rpr.contains(mark)) { String::new() } else { rpr }
    }

    /// The properties a new paragraph after this one starts with, and those of its text: the run that says most.
    fn template(&self) -> (String, String) {
        let mut ppr = self.ppr.clone();
        for name in ["w:sectPr", "w:pPrChange", "w:ins", "w:del", "w:moveFrom", "w:moveTo"] { ppr = without(&ppr, name) }
        fn runs<'a>(items: &'a [Item], plain: bool, out: &mut Vec<(bool, &'a Run)>) {
            for item in items {
                match item {
                    Item::Run(run) => out.push((plain, run)),
                    Item::Wrap { items, ins, .. } => runs(items, plain && *ins, out),
                    Item::Raw(_) => {}
                }
            }
        }
        let mut found = vec![];
        runs(&self.items, true, &mut found);
        // A link's formatting is the link's, not the paragraph's.
        let rpr = found.iter().filter(|(_, run)| run.len() > 0).max_by_key(|(plain, run)| (*plain, run.len())).map(|(_, run)| without(&run.rpr, "w:rPrChange")).unwrap_or_else(|| self.mark_rpr());
        (ppr, rpr)
    }

    /// The paragraph saying `new`. What stayed keeps its runs; what went
    /// is left out, or struck when the changes are tracked; what came
    /// stands in the run of the text before it.
    fn edited(&self, new: &str, track: Option<&mut Track>) -> String {
        let old = self.text();
        // The spaces around the text are the file's own: the manuscript holds the text without them.
        let lead = old.len() - old.trim_start().len();
        let trail = old.trim_end().len().max(lead);
        let mut ops = ops(&old[lead..trail], new.trim());
        for op in &mut ops { op.at += lead }
        kept_to_seams(&mut ops, &old, &self.seams());
        self.changed(&ops, track)
    }

    /// `edited`, by the changes the caller names when they do make `new` of this paragraph's text.
    fn edited_by(&self, new: &str, edits: &[(Range<usize>, String)], track: Option<&mut Track>) -> String {
        let old = self.text();
        let lead = old.len() - old.trim_start().len();
        let said = old.trim();
        let (mut made, mut at, mut fits) = (String::new(), 0, !edits.is_empty());
        for (range, ins) in edits {
            if range.start < at || range.end < range.start || !said.is_char_boundary(range.start) || !said.is_char_boundary(range.end) || range.end > said.len() {
                fits = false;
                break;
            }
            made.push_str(&said[at..range.start]);
            made.push_str(ins);
            at = range.end;
        }
        if !fits || format!("{made}{}", &said[at..]) != new.trim() { return self.edited(new, track) }
        let ops: Vec<Op> = edits.iter().filter(|(range, ins)| !range.is_empty() || !ins.is_empty()).map(|(range, ins)| Op { at: lead + range.start, del: range.len(), ins: ins.clone() }).collect();
        self.changed(&ops, track)
    }

    fn changed(&self, ops: &[Op], track: Option<&mut Track>) -> String {
        let mut editor = Editor { ops, used: vec![false; ops.len()], pos: 0, track };
        let mut body = String::new();
        editor.items(&self.items, false, &mut body);
        // Text for a paragraph that had none.
        for (n, op) in ops.iter().enumerate() {
            if editor.used[n] || op.ins.is_empty() { continue }
            let run = format!("<w:r>{}{}</w:r>", self.mark_rpr(), text_xml("w:t", &op.ins));
            body.push_str(&match editor.track.as_mut() {
                Some(track) => format!("<w:ins{}>{run}</w:ins>", track.attrs()),
                None => run,
            });
        }
        format!("{}{}{body}</w:p>", self.open, self.ppr)
    }

    /// The paragraph with its revisions of the text rejected: what was put in gone, what was taken out back as text,
    /// the note on its mark taken off. None when it was put in, mark and words, and nothing of it stays. A change of
    /// formatting (`w:rPrChange`, `w:pPrChange`) is no change of the text: it stays as it is, for Word to decide.
    fn before(&self) -> Option<Para> {
        let (ppr, put_in) = mark_settled(&self.ppr);
        let para = Para { open: self.open.clone(), ppr, items: unrevised(&self.items, false) };
        if put_in && para.text().trim().is_empty() && !para.must_stay() { return None }
        Some(para)
    }

    /// The paragraph with its revisions of the text accepted.
    fn accepted(&self) -> Para {
        Para { open: self.open.clone(), ppr: mark_settled(&self.ppr).0, items: unrevised(&self.items, true) }
    }

    /// What the paragraph said before its revisions.
    fn before_text(&self) -> String {
        self.before().map(|para| para.text()).unwrap_or_default()
    }

    /// The paragraph taken out, as a tracked change: its text struck, and its mark with it.
    fn struck(&self, track: &mut Track) -> String {
        let whole = [Op { at: 0, del: self.text().len(), ins: String::new() }];
        let para = Para { open: self.open.clone(), ppr: marked(&self.ppr, &format!("<w:del{}/>", track.attrs())), items: self.items.clone() };
        para.changed(&whole, Some(track))
    }
}

/// Whether a paragraph as written holds a revision of its text not accepted yet: words or its mark put in, taken
/// out or moved.
fn has_revisions(xml: &str) -> bool {
    ["<w:ins ", "<w:ins>", "<w:ins/>", "<w:del ", "<w:del>", "<w:del/>", "<w:moveFrom ", "<w:moveFrom>", "<w:moveTo ", "<w:moveTo>"].iter().any(|open| xml.contains(open))
}

/// Words taken out as a revision: `w:del`, or the place words were moved from.
fn is_deletion(xml: &str) -> bool {
    ["<w:del ", "<w:del>", "<w:moveFrom ", "<w:moveFrom>"].iter().any(|open| xml.starts_with(open))
}

/// Items with their revisions of the text accepted (`accept`) or rejected: what was put in is plain text or gone,
/// what was taken out is gone or text again (its `w:delText` a `w:t`).
fn unrevised(items: &[Item], accept: bool) -> Vec<Item> {
    let mut out = vec![];
    for item in items {
        match item {
            Item::Wrap { items, ins: true, .. } => {
                if accept { out.extend(unrevised(items, accept)) }
            }
            Item::Wrap { open, close, items, ins: false } => out.push(Item::Wrap { open: open.clone(), close: close.clone(), items: unrevised(items, accept), ins: false }),
            Item::Raw(xml) if is_deletion(xml) => {
                if accept { continue }
                let inner = inside(xml).replace("<w:delText", "<w:t").replace("</w:delText>", "</w:t>").replace("<w:delInstrText", "<w:instrText").replace("</w:delInstrText>", "</w:instrText>");
                let parsed: Vec<Item> = children(&inner).into_iter().map(|(name, piece)| parse_item(name, piece)).collect();
                out.extend(unrevised(&parsed, accept));
            }
            item => out.push(item.clone()),
        }
    }
    out
}

/// A paragraph's properties without the note that its mark was put in or taken out (`w:ins` / `w:del` in the mark's
/// `w:rPr`), and whether it was put in.
fn mark_settled(ppr: &str) -> (String, bool) {
    if !has_content(ppr) { return (ppr.to_string(), false) }
    let (mut out, mut put_in) = (open_tag(ppr).to_string(), false);
    for (name, piece) in children(inside(ppr)) {
        if name == "w:rPr" && has_content(piece) {
            let inner = inside(piece);
            put_in |= children(inner).iter().any(|(name, _)| *name == "w:ins" || *name == "w:moveTo");
            let rest = ["w:ins", "w:del", "w:moveTo", "w:moveFrom"].iter().fold(inner.to_string(), |rest, name| without(&rest, name));
            if !rest.trim().is_empty() { out.push_str(&format!("{}{rest}</w:rPr>", open_tag(piece))) }
            continue;
        }
        out.push_str(piece);
    }
    // Nothing left in it: no properties at all.
    if out == open_tag(ppr) { return (String::new(), put_in) }
    out.push_str("</w:pPr>");
    (out, put_in)
}

/// A paragraph's properties with its mark (the break after it) noted as put in or taken out.
fn marked(ppr: &str, mark: &str) -> String {
    if !has_content(ppr) { return format!("<w:pPr><w:rPr>{mark}</w:rPr></w:pPr>") }
    let kids = children(inside(ppr));
    let mut out = open_tag(ppr).to_string();
    let mut placed = false;
    for (name, piece) in &kids {
        if *name == "w:rPr" && !placed {
            // Put in comes before taken out, both before the formatting.
            let inner = inside(piece);
            let first = children(inner).first().map_or(0, |(name, piece)| if *name == "w:ins" && mark.starts_with("<w:del") { piece.len() } else { 0 });
            out.push_str(&format!("<w:rPr>{}{mark}{}</w:rPr>", &inner[..first], &inner[first..]));
            placed = true;
            continue;
        }
        if (*name == "w:sectPr" || *name == "w:pPrChange") && !placed {
            out.push_str(&format!("<w:rPr>{mark}</w:rPr>"));
            placed = true;
        }
        out.push_str(piece);
    }
    if !placed { out.push_str(&format!("<w:rPr>{mark}</w:rPr>")) }
    out.push_str("</w:pPr>");
    out
}

/// A paragraph that was not in the file.
fn new_para(ppr: &str, rpr: &str, text: &str, track: Option<&mut Track>) -> String {
    let run = format!("<w:r>{rpr}{}</w:r>", text_xml("w:t", text));
    match track {
        Some(track) => format!("<w:p>{}<w:ins{}>{run}</w:ins></w:p>", marked(ppr, &format!("<w:ins{}/>", track.attrs())), track.attrs()),
        None => format!("<w:p>{ppr}{run}</w:p>"),
    }
}

// ---- changing a paragraph's text

/// One change to a text: at byte `at`, `del` bytes go and `ins` comes.
#[derive(Clone, Debug, PartialEq)]
struct Op {
    at: usize,
    del: usize,
    ins: String,
}

/// The most words of a paragraph compared one by one; a longer one is replaced between what its two versions share at the start and the end.
const DIFF_TOKENS: usize = 2000;

/// A stretch that both versions share between two changes is not kept apart from them when it is this short (characters that are not spaces).
const TOO_SHORT: usize = 3;

/// What turns `old` into `new`, word by word.
fn ops(old: &str, new: &str) -> Vec<Op> {
    if old == new { return vec![] }
    let (a, b) = (diff_tokens(old), diff_tokens(new));
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    // Stretches of the middle: shared or not, and how many words of each version.
    let mut runs: Vec<(bool, usize, usize)> = vec![];
    let push = |runs: &mut Vec<(bool, usize, usize)>, same: bool, x: usize, y: usize| match runs.last_mut() {
        Some((last, p, q)) if *last == same => {
            *p += x;
            *q += y;
        }
        _ => runs.push((same, x, y)),
    };
    if !mid_a.is_empty() && !mid_b.is_empty() && mid_a.len() <= DIFF_TOKENS && mid_b.len() <= DIFF_TOKENS {
        let width = mid_b.len() + 1;
        let mut table = vec![0u16; (mid_a.len() + 1) * width];
        for i in (0..mid_a.len()).rev() {
            for j in (0..mid_b.len()).rev() {
                table[i * width + j] = if mid_a[i] == mid_b[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < mid_a.len() || j < mid_b.len() {
            if i < mid_a.len() && j < mid_b.len() && mid_a[i] == mid_b[j] {
                push(&mut runs, true, 1, 1);
                (i, j) = (i + 1, j + 1);
            } else if i < mid_a.len() && (j == mid_b.len() || table[(i + 1) * width + j] >= table[i * width + j + 1]) {
                push(&mut runs, false, 1, 0);
                i += 1;
            } else {
                push(&mut runs, false, 0, 1);
                j += 1;
            }
        }
    } else {
        push(&mut runs, false, mid_a.len(), mid_b.len());
    }
    // A word or two that both versions happen to share between two changes: one change reads better than three.
    let mut at = head;
    let mut tidy: Vec<(bool, usize, usize)> = vec![];
    for (n, &(same, x, y)) in runs.iter().enumerate() {
        let between = n > 0 && n + 1 < runs.len();
        let short = same && between && a[at..at + x].iter().flat_map(|word| word.chars()).filter(|c| !c.is_whitespace()).count() <= TOO_SHORT;
        push(&mut tidy, same && !short, x, y);
        at += x;
    }
    let bytes = |words: &[&str]| words.iter().map(|word| word.len()).sum::<usize>();
    let (mut out, mut i, mut j) = (vec![], head, head);
    let mut offset = bytes(&a[..head]);
    for (same, x, y) in tidy {
        let gone = bytes(&a[i..i + x]);
        if !same { out.push(Op { at: offset, del: gone, ins: b[j..j + y].concat() }) }
        offset += gone;
        (i, j) = (i + x, j + y);
    }
    out
}

/// A change that takes words set one way together with words set another, because the comparison reads them as one
/// word (`MYB28/29` in italics and the raised `72` after it are `2972` to it), leaves alone the part it writes
/// again as it was: the change begins, or ends, at the place the setting turns (`Para::seams`). So `29` stays in
/// its italics, and only `72` goes for what comes.
fn kept_to_seams(ops: &mut [Op], old: &str, seams: &[usize]) {
    for op in ops.iter_mut() {
        // From the front, as far as a seam the new words reach unchanged; then from the back.
        let end = op.at + op.del;
        let front = seams.iter().rev().copied().find(|&seam| op.at < seam && seam < end && old.get(op.at..seam).is_some_and(|same| op.ins.starts_with(same)));
        if let Some(seam) = front {
            op.ins.drain(..seam - op.at);
            (op.at, op.del) = (seam, end - seam);
        }
        let back = seams.iter().copied().find(|&seam| op.at < seam && seam < end && old.get(seam..end).is_some_and(|same| op.ins.ends_with(same)));
        if let Some(seam) = back {
            op.ins.truncate(op.ins.len() - (end - seam));
            op.del = seam - op.at;
        }
    }
}

/// Who makes the tracked changes, and the number of the next one.
struct Track {
    author: String,
    date: String,
    next: u32,
}

impl Track {
    fn attrs(&mut self) -> String {
        self.next += 1;
        format!(" w:id=\"{}\" w:author=\"{}\" w:date=\"{}\"", self.next - 1, escape(&self.author), escape(&self.date))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Keep,
    Del,
    Ins,
}

/// Writes a paragraph's items with changes made to its text.
struct Editor<'a, 'b> {
    ops: &'a [Op],
    /// Whether what each change puts in was written.
    used: Vec<bool>,
    /// How far into the old text the writing is, in bytes.
    pos: usize,
    track: Option<&'b mut Track>,
}

impl Editor<'_, '_> {
    /// The pieces a stretch of the old text becomes: what stays, what goes,
    /// and what a change that ends in it puts in.
    fn cut(&mut self, text: &str) -> Vec<(Kind, String)> {
        let (from, to) = (self.pos, self.pos + text.len());
        self.pos = to;
        let (mut out, mut at) = (vec![], from);
        for (n, op) in self.ops.iter().enumerate() {
            let (start, end) = (op.at, op.at + op.del);
            if start > to { break }
            if end < from { continue }
            let (a, b) = (start.clamp(from, to), end.clamp(from, to));
            if a > at { out.push((Kind::Keep, text[at - from..a - from].to_string())) }
            if b > a { out.push((Kind::Del, text[a - from..b - from].to_string())) }
            at = at.max(b);
            // What comes stands after the last character it replaces, or after the one before it; at the very start, before the first.
            if !op.ins.is_empty() && !self.used[n] && ((from < end && end <= to) || end == 0) {
                out.push((Kind::Ins, op.ins.clone()));
                self.used[n] = true;
            }
        }
        if to > at { out.push((Kind::Keep, text[at - from..].to_string())) }
        out
    }

    fn run(&mut self, run: &Run, in_ins: bool, out: &mut String) {
        let tracked = self.track.is_some();
        // What comes into a run of the Symbol font is not set in it, where an `m` would show μ: it stays a run of its own.
        let symbols = !first_reading() && symbol_font(&run.rpr);
        // What the run becomes, in order: stretches that stay, go or come, each made of text and of things written as they were.
        let mut pieces: Vec<(Kind, Vec<Result<String, String>>)> = vec![];
        let mut push = |kind: Kind, piece: Result<String, String>| {
            // Not tracked, what goes is gone and what comes is text like the rest; so is text put into another's insertion.
            let kind = match kind {
                Kind::Del if !tracked => return,
                Kind::Ins if (!tracked || in_ins) && !symbols => Kind::Keep,
                kind => kind,
            };
            if pieces.last().is_none_or(|(last, _)| *last != kind) { pieces.push((kind, vec![])) }
            let Some((_, list)) = pieces.last_mut() else { return };
            match (list.last_mut(), piece) {
                (Some(Ok(text)), Ok(more)) => text.push_str(&more),
                (_, piece) => list.push(piece),
            }
        };
        for part in &run.parts {
            match part {
                Part::Text(text) => {
                    for (kind, piece) in self.cut(text) { push(kind, Ok(piece)) }
                }
                Part::Shown(xml, shown) => {
                    for (kind, piece) in self.cut(shown) { push(kind, if kind == Kind::Ins { Ok(piece) } else { Err(xml.clone()) }) }
                }
                Part::Raw(xml) => {
                    let gone = is_content(xml) && self.ops.iter().any(|op| op.at < self.pos && self.pos < op.at + op.del);
                    push(if gone { Kind::Del } else { Kind::Keep }, Err(xml.clone()));
                }
            }
        }
        for (kind, list) in pieces {
            let inner: String = list.into_iter().map(|piece| match piece {
                Ok(text) => text_xml(if kind == Kind::Del { "w:delText" } else { "w:t" }, &text),
                Err(xml) => xml,
            }).collect();
            let rpr = if kind == Kind::Ins && symbols { without(&run.rpr, "w:rFonts") } else { run.rpr.clone() };
            let run = format!("{}{rpr}{inner}</w:r>", run.open);
            match (kind, self.track.as_mut()) {
                (Kind::Del, Some(track)) => out.push_str(&format!("<w:del{}>{run}</w:del>", track.attrs())),
                (Kind::Ins, Some(track)) if !in_ins => out.push_str(&format!("<w:ins{}>{run}</w:ins>", track.attrs())),
                _ => out.push_str(&run),
            }
        }
    }

    fn items(&mut self, items: &[Item], in_ins: bool, out: &mut String) {
        for item in items {
            match item {
                Item::Raw(xml) => out.push_str(xml),
                Item::Run(run) => self.run(run, in_ins, out),
                Item::Wrap { open, close, items, ins } => {
                    let mut inner = String::new();
                    self.items(items, in_ins || *ins, &mut inner);
                    // A link whose words all went goes with them.
                    if !inner.is_empty() || items.is_empty() {
                        out.push_str(open);
                        out.push_str(&inner);
                        out.push_str(close);
                    }
                }
            }
        }
    }
}

// ---- matching the file's paragraphs with the manuscript's

/// What becomes of a paragraph of the file (the first number) or of the manuscript (the second, or the only one of `Added`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Same(usize, usize),
    Changed(usize, usize),
    Removed(usize),
    Added(usize),
}

/// Two paragraphs this much alike (`likeness`) are one paragraph that was changed.
const ALIKE: f32 = 0.45;

/// How much two texts share, from 0 to 1: by their pairs of neighbouring characters, which works for words and for Chinese alike.
pub(crate) fn likeness(a: &str, b: &str) -> f32 {
    let pairs = |text: &str| {
        let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        let mut pairs: Vec<(char, char)> = chars.windows(2).map(|pair| (pair[0], pair[1])).collect();
        pairs.sort_unstable();
        pairs
    };
    let (x, y) = (pairs(a), pairs(b));
    if x.is_empty() || y.is_empty() { return 0. }
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < x.len() && j < y.len() {
        match x[i].cmp(&y[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                (i, j) = (i + 1, j + 1);
            }
        }
    }
    2. * shared as f32 / (x.len() + y.len()) as f32
}

/// The pairs that go together, in order, when each pair is worth `worth(i, j)` (nothing: not a pair) and the worth is to be the most.
pub(crate) fn best_pairs(rows: usize, columns: usize, worth: impl Fn(usize, usize) -> Option<f32>) -> Vec<(usize, usize)> {
    let width = columns + 1;
    let mut table = vec![0f32; (rows + 1) * width];
    for i in (0..rows).rev() {
        for j in (0..columns).rev() {
            let skip = table[(i + 1) * width + j].max(table[i * width + j + 1]);
            table[i * width + j] = worth(i, j).map_or(skip, |worth| skip.max(worth + table[(i + 1) * width + j + 1]));
        }
    }
    let (mut pairs, mut i, mut j) = (vec![], 0, 0);
    while i < rows && j < columns {
        let here = table[i * width + j];
        if worth(i, j).is_some_and(|worth| here == worth + table[(i + 1) * width + j + 1]) {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// The paragraphs between two that say the same on both sides: those alike
/// are one paragraph changed, and what is left over is changed in place
/// when as many came as went, else taken out and put in.
fn gap(old: &[&str], new: &[&str], o: usize, n: usize, steps: &mut Vec<Step>) {
    let pairs = if old.is_empty() || new.is_empty() || old.len() * new.len() > 40_000 { vec![] } else { best_pairs(old.len(), new.len(), |i, j| Some(likeness(old[i], new[j])).filter(|alike| *alike >= ALIKE)) };
    let (mut i, mut j) = (0, 0);
    for (x, y) in pairs.into_iter().chain([(old.len(), new.len())]) {
        if x - i == y - j {
            steps.extend((0..x - i).map(|k| Step::Changed(o + i + k, n + j + k)));
        } else {
            steps.extend((i..x).map(|k| Step::Removed(o + k)));
            steps.extend((j..y).map(|k| Step::Added(n + k)));
        }
        if x < old.len() { steps.push(Step::Changed(o + x, n + y)) }
        (i, j) = (x + 1, y + 1);
    }
}

fn align(old: &[&str], new: &[&str]) -> Vec<Step> {
    let head = old.iter().zip(new).take_while(|(x, y)| x == y).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut steps: Vec<Step> = (0..head).map(|n| Step::Same(n, n)).collect();
    let same = if a.len() * b.len() > 4_000_000 { vec![] } else { best_pairs(a.len(), b.len(), |i, j| (a[i] == b[j]).then_some(1.)) };
    let (mut i, mut j) = (0, 0);
    for (x, y) in same.into_iter().chain([(a.len(), b.len())]) {
        gap(&a[i..x], &b[j..y], head + i, head + j, &mut steps);
        if x < a.len() { steps.push(Step::Same(head + x, head + y)) }
        (i, j) = (x + 1, y + 1);
    }
    steps.extend((0..tail).map(|n| Step::Same(old.len() - tail + n, new.len() - tail + n)));
    steps
}

// ---- the document

enum Block {
    /// A paragraph of the body: as written, and read.
    Para(String, Para),
    /// A table, a content control, the section's properties: kept as written.
    Other(String),
}

struct Document {
    /// Up to the body's first block, and from its closing tag on.
    head: String,
    blocks: Vec<Block>,
    tail: String,
}

impl Document {
    fn parse(xml: &str) -> Result<Document> {
        let unreadable = || anyhow!("读不懂这个 Word 文件的正文。");
        let body = xml.find("<w:body").ok_or_else(unreadable)?;
        let Some((Node::Open(..), start)) = node(xml, body) else { return Err(unreadable()) };
        let end = xml.rfind("</w:body>").filter(|end| *end >= start).ok_or_else(unreadable)?;
        // The paragraphs in a content control around them are paragraphs of the body, between the control's two ends.
        fn blocks_of(xml: &str, out: &mut Vec<Block>) {
            for (name, piece) in children(xml) {
                match (name, sdt_blocks(piece).filter(|_| name == "w:sdt" && !first_reading())) {
                    ("w:p", _) => out.push(Block::Para(piece.to_string(), Para::parse(piece))),
                    (_, Some((opened, closed))) => {
                        out.push(Block::Other(piece[..opened].to_string()));
                        blocks_of(&piece[opened..closed], out);
                        out.push(Block::Other(piece[closed..].to_string()));
                    }
                    _ => out.push(Block::Other(piece.to_string())),
                }
            }
        }
        let mut blocks = vec![];
        blocks_of(&xml[start..end], &mut blocks);
        Ok(Document { head: xml[..start].to_string(), blocks, tail: xml[end..].to_string() })
    }

    /// The paragraphs a manuscript is made of, by their place among the blocks: those that say something and are not a table of contents.
    fn readable(&self, styles: &Styles) -> Vec<usize> {
        self.readable_as(styles, Reading::Accepted)
    }

    /// `readable`, the file read as it says now or as it said before its revisions.
    fn readable_as(&self, styles: &Styles, reading: Reading) -> Vec<usize> {
        self.blocks.iter().enumerate().filter(|(_, block)| matches!(block, Block::Para(_, para) if !reading.text(para).trim().is_empty() && !styles.named(&para.style(), "toc"))).map(|(n, _)| n).collect()
    }

    fn para(&self, block: usize) -> &Para {
        match &self.blocks[block] {
            Block::Para(_, para) => para,
            Block::Other(_) => unreachable!("only paragraphs are asked for"),
        }
    }
}

/// The paragraph styles of a document, as far as they say what a paragraph is.
#[derive(Default)]
struct Styles {
    /// By id: the name in lower case, the style it is based on, its outline level.
    list: BTreeMap<String, (String, String, Option<u8>)>,
}

impl Styles {
    fn read(xml: &str) -> Styles {
        let (mut list, mut at) = (BTreeMap::new(), 0);
        while let Some(found) = xml[at..].find("<w:style ") {
            let start = at + found;
            at = element_end(xml, start).max(start + 1);
            let style = &xml[start..at];
            let Some(id) = attr(open_tag(style), "w:styleId") else { continue };
            let level = val_of(style, "w:outlineLvl").and_then(|level| level.parse::<u8>().ok()).filter(|level| *level < 9).map(|level| level + 1);
            list.insert(id, (val_of(style, "w:name").unwrap_or_default().to_lowercase(), val_of(style, "w:basedOn").unwrap_or_default(), level));
        }
        Styles { list }
    }

    /// The style and those it is based on, nearest first.
    fn chain<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a (String, String, Option<u8>)> {
        let mut next = self.list.get(id);
        let mut left = 12;
        std::iter::from_fn(move || {
            let style = next.filter(|_| left > 0)?;
            left -= 1;
            next = self.list.get(&style.1);
            Some(style)
        })
    }

    /// The level of the heading a style makes: `heading 2` by name (Word keeps the English name in every language), or by its outline level.
    fn level(&self, id: &str) -> Option<u8> {
        self.chain(id).find_map(|(name, _, outline)| {
            let numbered = name.strip_prefix("heading ").or(name.strip_prefix("标题 ")).and_then(|n| n.trim().parse::<u8>().ok()).filter(|n| (1..=9).contains(n));
            numbered.or(*outline)
        })
    }

    /// Whether the style, or one it is based on, has a name that starts so.
    fn named(&self, id: &str, start: &str) -> bool {
        self.chain(id).any(|(name, _, _)| name == start || name.strip_prefix(start).is_some_and(|rest| rest.starts_with(' ')))
    }
}

/// How a file's paragraphs are read: as they say with their revisions accepted (what Word shows as the text), or as
/// they said before them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    Accepted,
    Before,
}

impl Reading {
    fn text(self, para: &Para) -> String {
        match self {
            Reading::Accepted => para.text(),
            Reading::Before => para.before_text(),
        }
    }
}

/// The file with every revision of its text rejected: what it said before them. A paragraph without one is written
/// as it was; a file without any comes back as it was.
pub fn rejected(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let doc = Document::parse(&xml)?;
    if !doc.blocks.iter().any(|block| matches!(block, Block::Para(xml, _) if has_revisions(xml))) { return Ok(bytes.to_vec()) }
    let body: String = doc.blocks.iter().map(|block| match block {
        Block::Para(xml, para) if has_revisions(xml) => para.before().map_or(String::new(), |para| para.xml()),
        Block::Para(xml, _) | Block::Other(xml) => xml.clone(),
    }).collect();
    zip.set(&main, format!("{}{body}{}", doc.head, doc.tail).as_bytes());
    Ok(zip.write())
}

// ---- reading

/// How a run's words are set apart from plain ones, as its own properties say (not its style's).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Set {
    pub raised: bool,
    pub lowered: bool,
    pub struck: bool,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    /// The words' colour, `0xRRGGBB`; none for the colour the text has anyway (`auto`).
    pub color: Option<u32>,
    /// Word's highlighter, by the name Word gives the colour (`yellow`, `cyan` …).
    pub highlight: Option<String>,
}

impl Set {
    fn of(rpr: &str) -> Set {
        Set {
            raised: is_raised(rpr),
            lowered: is_lowered(rpr),
            struck: is_struck(rpr),
            italic: switched_on(rpr, "w:i"),
            bold: switched_on(rpr, "w:b"),
            underline: val_of(rpr, "w:u").is_some_and(|line| line != "none"),
            color: val_of(rpr, "w:color").filter(|color| color.len() == 6).and_then(|color| u32::from_str_radix(&color, 16).ok()),
            highlight: val_of(rpr, "w:highlight").filter(|name| name != "none"),
        }
    }
}

/// A paragraph of a Word file that says something.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadPara {
    pub text: String,
    /// Its raised words, in bytes of `text`: the numbers it cites by, an exponent. A manuscript made of the file
    /// writes them as raised (`^72^`), since the words alone run a gene's `29` and the `72` after it together.
    pub raised: Vec<Range<usize>>,
    /// Its lowered words (the `2` of H₂O), and those struck through by hand, which Word still shows and counts.
    pub lowered: Vec<Range<usize>>,
    pub struck: Vec<Range<usize>>,
    /// How its words are set where they are set apart at all, run by run in bytes of `text`, runs set alike as one:
    /// what a manuscript made of the file shows of it (`manuscript::kept_set`).
    pub set: Vec<(Range<usize>, Set)>,
    /// The level of the heading it is, from 1.
    pub level: Option<u8>,
    /// It is the document's title.
    pub title: bool,
    /// All its words are set in bold.
    pub bold: bool,
    /// Who inserted it as a tracked change not accepted yet (`Para::inserted_by`); empty when nobody did.
    pub inserted_by: String,
}

/// A comment a Word file came with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadComment {
    pub author: String,
    /// As the file says it: `2026-11-12T09:00:00Z`.
    pub date: String,
    pub body: String,
    /// The paragraph it is about, by its place in `Read::paragraphs`; none for one in a table or on a picture.
    pub paragraph: Option<usize>,
    /// The words it is about, within that paragraph; empty for one about a place and not about words.
    pub quote: String,
}

/// What a Word file holds for a manuscript.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub paragraphs: Vec<ReadPara>,
    pub comments: Vec<ReadComment>,
    /// Tables and pictures: not in the manuscript, kept in the file.
    pub tables: usize,
    pub pictures: usize,
    /// The file has changes that were tracked and not accepted yet: it is read as if they were.
    pub tracked: bool,
}

fn id_of(xml: &str) -> Option<String> {
    attr(open_tag(xml), "w:id")
}

/// The part with the comments, when the document has one.
fn comments_part(zip: &Zip, main: &str) -> Result<Option<String>> {
    let rels = zip.text(&rels_of(main))?;
    Ok(relationships(&rels).into_iter().find(|(kind, _)| kind.ends_with("/comments")).map(|(_, target)| beside(main, &target)).filter(|part| zip.has(part)))
}

fn styles_of(zip: &Zip, main: &str) -> Result<Styles> {
    let rels = zip.text(&rels_of(main))?;
    let part = relationships(&rels).into_iter().find(|(kind, _)| kind.ends_with("/styles")).map(|(_, target)| beside(main, &target)).unwrap_or_else(|| beside(main, "styles.xml"));
    Ok(Styles::read(&zip.text(&part)?))
}

pub fn read(bytes: &[u8]) -> Result<Read> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let styles = styles_of(&zip, &main)?;
    let doc = Document::parse(&xml)?;
    let readable = doc.readable(&styles);
    let paragraphs: Vec<ReadPara> = readable
        .iter()
        .map(|&block| {
            let para = doc.para(block);
            let style = para.style();
            ReadPara { text: para.text().trim().to_string(), raised: para.set_so(&is_raised), lowered: para.set_so(&is_lowered), struck: para.set_so(&is_struck), set: para.set(), level: para.outline().or_else(|| styles.level(&style)), title: styles.named(&style, "title"), bold: para.bold(), inserted_by: para.inserted_by() }
        })
        .collect();
    // Where each comment's range starts and ends: the words between, as far as they are in the paragraph it starts in.
    let mut anchors: BTreeMap<String, (Option<usize>, String)> = BTreeMap::new();
    let mut open: BTreeMap<String, (Option<usize>, String)> = BTreeMap::new();
    for (n, block) in doc.blocks.iter().enumerate() {
        let Block::Para(_, para) = block else { continue };
        let place = readable.iter().position(|block| *block == n);
        let mut started: Vec<(String, usize)> = vec![];
        let mut text = String::new();
        leaves(&para.items, &mut |leaf| match leaf {
            Leaf::Text(piece) => text.push_str(piece),
            Leaf::Raw(xml) if xml.starts_with("<w:commentRangeStart") => {
                if let Some(id) = id_of(xml) { started.push((id, text.len())) }
            }
            Leaf::Raw(xml) if xml.starts_with("<w:commentRangeEnd") => {
                let Some(id) = id_of(xml) else { return };
                if let Some(at) = started.iter().position(|(other, _)| *other == id) {
                    let (_, from) = started.remove(at);
                    anchors.insert(id, (place, text[from..].to_string()));
                } else if let Some(found) = open.remove(&id) {
                    anchors.insert(id, found);
                }
            }
            Leaf::Raw(xml) if xml.starts_with("<w:commentReference") => {
                if let Some(id) = id_of(xml) { anchors.entry(id).or_insert((place, String::new())); }
            }
            Leaf::Raw(_) => {}
        });
        // A range that goes on into the next paragraph is about what it covers of this one.
        for (id, from) in started { open.insert(id, (place, text[from..].to_string())); }
    }
    let mut comments = vec![];
    if let Some(part) = comments_part(&zip, &main)? {
        let xml = zip.text(&part)?;
        let mut at = 0;
        while let Some(found) = xml[at..].find("<w:comment ") {
            let start = at + found;
            at = element_end(&xml, start).max(start + 1);
            let comment = &xml[start..at];
            let tag = open_tag(comment);
            let body: Vec<String> = children(inside(comment)).into_iter().filter(|(name, _)| *name == "w:p").map(|(_, piece)| Para::parse(piece).text().trim().to_string()).filter(|line| !line.is_empty()).collect();
            let (paragraph, quote) = attr(tag, "w:id").and_then(|id| anchors.get(&id).cloned()).unwrap_or_default();
            let quote = quote.trim().to_string();
            comments.push(ReadComment { author: attr(tag, "w:author").unwrap_or_default(), date: attr(tag, "w:date").unwrap_or_default(), body: body.join("\n"), paragraph, quote });
        }
    }
    let body: String = doc.blocks.iter().map(|block| match block {
        Block::Para(xml, _) | Block::Other(xml) => xml.as_str(),
    }).collect();
    Ok(Read { paragraphs, comments, tables: doc.blocks.iter().filter(|block| matches!(block, Block::Other(xml) if xml.starts_with("<w:tbl"))).count(), pictures: body.matches("<w:drawing").count() + body.matches("<w:pict>").count() + body.matches("<w:pict ").count(), tracked: body.contains("<w:ins ") || body.contains("<w:del ") })
}

// ---- fields

/// A field of the body: a code Word (or Zotero, EndNote) works out, and the words it shows for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    /// As the file says it: ` ADDIN ZOTERO_ITEM CSL_CITATION {…}`, ` HYPERLINK \l "x"`.
    pub code: String,
    /// What its opening mark carries beside the code (`w:fldData`), as written there: EndNote keeps a citation's
    /// records in it, in base 64, when they are too long for the code.
    pub data: String,
    /// The paragraphs, by their place in `Read::paragraphs`, its shown words begin and end in.
    pub from: usize,
    pub to: usize,
    /// Where they begin in `from` and end in `to`, in bytes of the paragraph's text.
    pub start: usize,
    pub end: usize,
    /// It begins and ends in paragraphs of the body, so `unfielded` can take its marks out.
    pub whole: bool,
}

/// What a file's paragraphs hold beside their words, as far as citations go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// The fields that begin in a paragraph of the body, in the file's order; one inside another comes after it.
    pub fields: Vec<Field>,
    /// The raised words of each of `Read::paragraphs`, in bytes of its text.
    pub raised: Vec<Vec<Range<usize>>>,
    /// The citation fields that stand where none of this reads, in the cells of tables and in footnotes and endnotes,
    /// counted by their codes as the XML has them. `asides` reads them; what it does not find of them (one in a
    /// text box, in a revision that took it out) is the difference.
    pub tabled: usize,
    pub noted: usize,
}

/// The citation fields of Zotero's, Mendeley's and EndNote's in a piece of a file's XML, counted by their codes.
fn citation_fields(xml: &str) -> usize {
    xml.matches("ADDIN EN.CITE").count() - xml.matches("ADDIN EN.CITE.DATA").count() + xml.matches("ADDIN ZOTERO_ITEM").count() + xml.matches("ADDIN CSL_CITATION").count()
}

fn field_mark(xml: &str) -> Option<String> {
    if !xml.starts_with("<w:fldChar") { return None }
    attr(open_tag(xml), "w:fldCharType")
}

/// What a paragraph is made of, in order, as far as fields and raised words go: each piece of its text (`true`, and
/// whether it is raised) and everything else as written.
fn walk<'a>(items: &'a [Item], f: &mut dyn FnMut(&'a str, bool, bool)) {
    for item in items {
        match item {
            Item::Raw(xml) => f(xml, false, false),
            Item::Wrap { items, .. } => walk(items, f),
            Item::Run(run) => {
                // Raised by its setting, or (as LibreOffice writes it) lifted off the line.
                let raised = is_raised(&run.rpr);
                for part in &run.parts {
                    match part {
                        Part::Text(text) => f(text, true, raised),
                        Part::Shown(_, shown) => f(shown, true, raised),
                        Part::Raw(xml) => f(xml, false, false),
                    }
                }
            }
        }
    }
}

/// What a field's opening mark carries beside the code (`w:fldData`), as written there.
fn field_data(mark: &str) -> String {
    mark.split_once("<w:fldData").and_then(|(_, rest)| rest.split_once('>')).and_then(|(_, rest)| rest.split_once("</w:fldData>")).map(|(data, _)| data.to_string()).unwrap_or_default()
}

/// A file's body as written, for whoever reads its own XML (`wordxml`): each block (a paragraph, a table, anything
/// else; the two ends of a content control around paragraphs are blocks of their own), the block each of
/// `Read::paragraphs` is, and what the document keeps beside itself: its notes and where its links lead.
pub(crate) struct Body {
    pub blocks: Vec<String>,
    pub paragraphs: Vec<usize>,
    pub footnotes: String,
    pub endnotes: String,
    pub rels: String,
}

pub(crate) fn body(bytes: &[u8]) -> Result<Body> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let doc = Document::parse(&zip.text(&main)?)?;
    let paragraphs = doc.readable(&styles_of(&zip, &main)?);
    let blocks = doc.blocks.iter().map(|block| match block { Block::Para(xml, _) | Block::Other(xml) => xml.clone() }).collect();
    let beside = |name: &str| zip.text(name).unwrap_or_default();
    let rels = match main.rsplit_once('/') {
        Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
        None => format!("_rels/{main}.rels"),
    };
    Ok(Body { blocks, paragraphs, footnotes: beside("word/footnotes.xml"), endnotes: beside("word/endnotes.xml"), rels: beside(&rels) })
}

/// The paragraph of the file (its place in `Read::paragraphs`) each of `texts` is taken for when the file is written
/// to say them, as `rewrite` matches them: the same one, or one changed. None for a text the file has no paragraph for.
pub fn placed(source: &[u8], texts: &[&str]) -> Result<Vec<Option<usize>>> {
    let old: Vec<String> = read(source)?.paragraphs.into_iter().map(|para| para.text).collect();
    let mut out = vec![None; texts.len()];
    for step in align(&old.iter().map(String::as_str).collect::<Vec<_>>(), &texts.iter().map(|text| text.trim()).collect::<Vec<_>>()) {
        if let Step::Same(o, w) | Step::Changed(o, w) = step { out[w] = Some(o) }
    }
    Ok(out)
}

/// The fields and raised words of a file's body.
pub fn marks(bytes: &[u8]) -> Result<Marks> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let styles = styles_of(&zip, &main)?;
    let doc = Document::parse(&xml)?;
    let readable = doc.readable(&styles);
    // A place in the file, block and byte of its text, as a place in the paragraphs read: the paragraph's text is trimmed.
    let leads: Vec<(usize, usize)> = readable.iter().map(|&block| {
        let text = doc.para(block).text();
        (text.len() - text.trim_start().len(), text.trim().len())
    }).collect();
    let begins = |block: usize, at: usize| match readable.iter().position(|known| *known >= block) {
        Some(n) if readable[n] == block => (n, at.saturating_sub(leads[n].0).min(leads[n].1)),
        Some(n) => (n, 0),
        None => (readable.len(), 0),
    };
    let ends = |block: usize, at: usize| match readable.iter().rposition(|known| *known <= block) {
        Some(n) if readable[n] == block => (n, at.saturating_sub(leads[n].0).min(leads[n].1)),
        Some(n) => (n, leads[n].1),
        None => (0, 0),
    };
    struct Open {
        code: String,
        data: String,
        shown: Option<(usize, usize)>,
    }
    let tabled = doc.blocks.iter().map(|block| match block { Block::Other(xml) if xml.starts_with("<w:tbl") => citation_fields(xml), _ => 0 }).sum();
    let noted = ["word/footnotes.xml", "word/endnotes.xml"].iter().map(|part| zip.text(part).map_or(0, |xml| citation_fields(&xml))).sum();
    let mut marks = Marks { fields: vec![], raised: vec![vec![]; readable.len()], tabled, noted };
    // The fields not ended yet: each with its place in `fields`.
    let mut open: Vec<(usize, Open)> = vec![];
    for (n, block) in doc.blocks.iter().enumerate() {
        let Block::Para(_, para) = block else { continue };
        let place = readable.iter().position(|known| *known == n);
        let mut at = 0;
        walk(&para.items, &mut |piece, text, raised| {
            if text {
                if let (true, Some(place)) = (raised, place) {
                    let (start, end) = (begins(n, at).1, begins(n, at + piece.len()).1);
                    match marks.raised[place].last_mut() {
                        Some(last) if last.end == start => last.end = end,
                        _ if end > start => marks.raised[place].push(start..end),
                        _ => {}
                    }
                }
                at += piece.len();
                return;
            }
            if piece.starts_with("<w:instrText") {
                if let Some((_, field)) = open.last_mut().filter(|(_, field)| field.shown.is_none()) { field.code.push_str(&unescape(inside(piece))) }
                return;
            }
            match field_mark(piece).as_deref() {
                Some("begin") => {
                    open.push((marks.fields.len(), Open { code: String::new(), data: field_data(piece), shown: None }));
                    marks.fields.push(Field::default());
                }
                Some("separate") => {
                    if let Some((_, field)) = open.last_mut() { field.shown = Some((n, at)) }
                }
                Some("end") => {
                    let Some((index, field)) = open.pop() else { return };
                    let (from, start) = field.shown.map_or_else(|| begins(n, at), |(block, at)| begins(block, at));
                    let (to, end) = ends(n, at);
                    marks.fields[index] = Field { code: field.code, data: field.data, from, to: to.max(from.min(readable.len().saturating_sub(1))), start, end: if to < from { start } else { end }, whole: true };
                }
                _ => {}
            }
        });
    }
    // One that never ends in a paragraph of the body (its end is in a table) is known by its code alone.
    for (index, field) in open {
        let (from, start) = field.shown.map_or((readable.len(), 0), |(block, at)| begins(block, at));
        marks.fields[index] = Field { code: field.code, data: field.data, from, to: readable.len().saturating_sub(1), start, end: leads.last().map_or(0, |last| last.1), whole: false };
    }
    Ok(marks)
}

/// Fields being taken out of the paragraphs they stand in: which go (by their number among the fields gone past),
/// and how far the taking is.
struct Strip<'a> {
    wanted: &'a [usize],
    whole: &'a [bool],
    next: usize,
    /// Whether each field not ended yet goes.
    open: Vec<bool>,
    gone: usize,
}

impl Strip<'_> {
    fn keeps(&mut self, xml: &str) -> bool {
        let inside_one = self.open.last().copied().unwrap_or(false);
        let keep = if xml.starts_with("<w:instrText") {
            !inside_one
        } else {
            match field_mark(xml).as_deref() {
                Some("begin") => {
                    let goes = inside_one || (self.wanted.contains(&self.next) && self.whole.get(self.next) == Some(&true));
                    self.next += 1;
                    self.open.push(goes);
                    !goes
                }
                Some("separate") => !inside_one,
                Some("end") => !self.open.pop().unwrap_or(false),
                _ => true,
            }
        };
        if !keep { self.gone += 1 }
        keep
    }
}

/// Take the fields that go out of these items: their marks and codes, and those of the fields inside them.
fn strip(items: &mut Vec<Item>, state: &mut Strip) {
    for item in items.iter_mut() {
        match item {
            Item::Raw(xml) => {
                // A mark outside any run is not what Word writes; it is counted so the fields keep their places.
                if field_mark(xml).as_deref() == Some("begin") { state.next += 1; state.open.push(false) } else if field_mark(xml).as_deref() == Some("end") { state.open.pop(); }
            }
            Item::Wrap { items, .. } => strip(items, state),
            Item::Run(run) => run.parts.retain(|part| !matches!(part, Part::Raw(xml) if !state.keeps(xml))),
        }
    }
    // A run that held nothing but a mark goes with it.
    items.retain(|item| !matches!(item, Item::Run(run) if run.parts.is_empty()));
}

/// The file with these fields (by their place in `Marks::fields`) no fields any more: the words they show stay as
/// ordinary text, their codes and marks go, and with them those of the fields inside them. A citation of Zotero's or
/// EndNote's that is written anew must not stay a field of theirs, which would write the old words back.
pub fn unfielded(bytes: &[u8], fields: &[usize]) -> Result<Vec<u8>> {
    let whole: Vec<bool> = marks(bytes)?.fields.iter().map(|field| field.whole).collect();
    if !fields.iter().any(|field| whole.get(*field) == Some(&true)) { return Ok(bytes.to_vec()) }
    let mut zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let doc = Document::parse(&xml)?;
    let mut state = Strip { wanted: fields, whole: &whole, next: 0, open: vec![], gone: 0 };
    let mut body = String::with_capacity(xml.len());
    for block in &doc.blocks {
        match block {
            Block::Other(xml) => body.push_str(xml),
            Block::Para(xml, para) => {
                let before = state.gone;
                let mut para = para.clone();
                strip(&mut para.items, &mut state);
                if state.gone == before { body.push_str(xml) } else { body.push_str(&para.xml()) }
            }
        }
    }
    zip.set(&main, format!("{}{body}{}", doc.head, doc.tail).as_bytes());
    Ok(zip.write())
}

// ---- fields aside of the body's paragraphs

/// A field that stands aside of the body's paragraphs: in the cell of a table, or in a footnote or an endnote.
/// `rewrite` leaves those places as they are, so a citation there is read and written by itself (`asides`,
/// `asides_anew`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aside {
    /// As `Field::code` and `Field::data`.
    pub code: String,
    pub data: String,
    /// `table`, `footnote` or `endnote`.
    pub place: &'static str,
    /// The text of the paragraph it begins in, as the file has it (with the spaces around it), and where the words it
    /// shows begin and end in that text, in bytes.
    pub text: String,
    pub start: usize,
    pub end: usize,
    /// A number its paragraph has among those that stand aside: two fields of one paragraph have the same.
    pub within: usize,
    /// Where it stands in the order of the document: before what follows byte `at` of this one of
    /// `Read::paragraphs`. A table stands before the first paragraph after it, a note where its reference mark does
    /// (in the body, or in a table); `paragraph` is the count of the paragraphs when none follows.
    pub paragraph: usize,
    pub at: usize,
    /// Some of the words it shows are raised.
    pub raised: bool,
    /// It begins and ends in one paragraph and shows words there, so `asides_anew` can write it anew.
    pub whole: bool,
    /// It stands inside another field: in its code (EndNote's `EN.CITE.DATA`) or among the words it shows.
    pub inner: bool,
}

/// What stands aside of the body's paragraphs, as far as citations go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asides {
    /// The fields in the cells of the body's tables (tables inside them too) and in the footnotes and endnotes, in
    /// the order of the document: a table's by its rows and cells, a note's where the note is referred to, the notes
    /// nothing refers to last.
    pub fields: Vec<Aside>,
    /// The footnotes and endnotes a person wrote: not the lines that part them from the text.
    pub notes: usize,
}

/// What a field that stands aside is made into.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Anew {
    /// The field, by its place in `Asides::fields`.
    pub field: usize,
    /// The words that go, in bytes of the field's paragraph (`Aside::text`): those it shows, some of them, or more
    /// before them.
    pub range: Range<usize>,
    /// What stands there now, and how it is set.
    pub text: String,
    pub looks: Vec<(Range<usize>, Look)>,
    /// The new words stand on the line, whatever raised the old ones.
    pub level: bool,
}

/// Where a piece that holds paragraphs aside of the body's is kept: a block of the body, or a note of a notes part
/// (footnotes 0, endnotes 1) by its place among that part's notes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Home {
    Block(usize),
    Note(usize, usize),
}

/// What such a piece holds, in order: a field, or the mark that refers to a note.
enum Sight {
    Field(Aside),
    Note(usize, String),
}

/// The paragraphs of a piece of XML that stand in no other paragraph (a text box's are part of the paragraph that
/// holds the box): where each begins and ends.
fn paragraphs_in(xml: &str) -> Vec<Range<usize>> {
    let (mut out, mut at) = (vec![], 0);
    while let Some((piece, end)) = node(xml, at) {
        let end = if matches!(piece, Node::Open("w:p", _)) { element_end(xml, at) } else { end };
        if matches!(piece, Node::Open("w:p", _) | Node::Empty("w:p", _)) { out.push(at..end) }
        at = end;
    }
    out
}

/// The mark in a paragraph that refers to a note: which part the note is in.
fn note_reference(xml: &str) -> Option<usize> {
    ["<w:footnoteReference", "<w:endnoteReference"].iter().position(|open| xml.starts_with(open))
}

/// The notes of a notes part that a person wrote (`name` is `w:footnote` or `w:endnote`), each by its `w:id` with
/// where it stands in the part. The lines that part the notes from the text are notes of other types.
fn notes_in(xml: &str, name: &str) -> Vec<(String, Range<usize>)> {
    let open = format!("<{name}");
    let (mut out, mut at) = (vec![], 0);
    while let Some(found) = xml[at..].find(&open) {
        let start = at + found;
        at = start + open.len();
        // `w:footnotes`, `w:footnotePr` and `w:footnoteRef` begin so too.
        if !xml[at..].starts_with(|c: char| c.is_whitespace() || c == '>') { continue }
        let tag = open_tag(&xml[start..]);
        at = element_end(xml, start).max(at);
        if let (None | Some("normal"), Some(id)) = (attr(tag, "w:type").as_deref(), attr(tag, "w:id")) { out.push((id, start..at)) }
    }
    out
}

/// The parts that hold a document's footnotes and its endnotes: each by its name, with its text (empty without one).
fn notes_parts(zip: &Zip, main: &str) -> Result<[(String, String); 2]> {
    let rels = relationships(&zip.text(&rels_of(main))?);
    let part = |kind: &str| -> Result<(String, String)> {
        let name = rels.iter().find(|(known, _)| known.ends_with(&format!("/{kind}"))).map(|(_, target)| beside(main, target)).unwrap_or_else(|| beside(main, &format!("{kind}.xml")));
        let text = zip.text(&name)?;
        Ok((name, text))
    };
    Ok([part("footnotes")?, part("endnotes")?])
}

/// The fields and note references of one piece (a table, a note), in order. A field's number among the fields of
/// its piece is the one `Strip` knows it by; `within` counts the paragraphs gone past, here and in the pieces before.
fn sights(xml: &str, place: &'static str, within: &mut usize) -> Vec<Sight> {
    /// A field not ended yet: its place in `out`, the paragraph it began in, and where its shown words begin.
    struct Open {
        index: usize,
        para: usize,
        shown: Option<(usize, usize)>,
    }
    let mut out: Vec<Sight> = vec![];
    let mut open: Vec<Open> = vec![];
    for range in paragraphs_in(xml) {
        let para = Para::parse(&xml[range]);
        let (n, first) = (*within, out.len());
        *within += 1;
        let mut text = String::new();
        walk(&para.items, &mut |piece, said, raised| {
            if said {
                text.push_str(piece);
                if raised && !piece.trim().is_empty() {
                    for field in open.iter().filter(|field| field.shown.is_some()) {
                        if let Sight::Field(aside) = &mut out[field.index] { aside.raised = true }
                    }
                }
                return;
            }
            if piece.starts_with("<w:instrText") {
                if let Some(Sight::Field(aside)) = open.last().filter(|field| field.shown.is_none()).map(|field| &mut out[field.index]) { aside.code.push_str(&unescape(inside(piece))) }
                return;
            }
            if let (Some(part), Some(id)) = (note_reference(piece), id_of(piece)) {
                out.push(Sight::Note(part, id));
                return;
            }
            match field_mark(piece).as_deref() {
                Some("begin") => {
                    open.push(Open { index: out.len(), para: n, shown: None });
                    out.push(Sight::Field(Aside { data: field_data(piece), place, within: n, inner: open.len() > 1, ..Default::default() }));
                }
                Some("separate") => {
                    if let Some(field) = open.last_mut() { field.shown = Some((n, text.len())) }
                }
                Some("end") => {
                    let Some(field) = open.pop() else { return };
                    let (Sight::Field(aside), Some((_, start))) = (&mut out[field.index], field.shown.filter(|(shown, _)| *shown == n && field.para == n)) else { return };
                    (aside.start, aside.end, aside.whole) = (start, text.len(), text.len() > start);
                }
                _ => {}
            }
        });
        for sight in &mut out[first..] {
            if let Sight::Field(aside) = sight { aside.text = text.clone() }
        }
    }
    out
}

/// Every field that stands aside, in the order of the document, with where it is kept and its number among the
/// fields of its piece; and how many notes a person wrote.
fn aside_fields(doc: &Document, styles: &Styles, parts: &[(String, String); 2]) -> (Vec<(Home, usize, Aside)>, usize) {
    let readable = doc.readable(styles);
    // A place in the file as a place in the paragraphs read, as `marks` has it.
    let begins = |block: usize, at: usize| match readable.iter().position(|known| *known >= block) {
        Some(n) if readable[n] == block => {
            let text = doc.para(block).text();
            (n, at.saturating_sub(text.len() - text.trim_start().len()).min(text.trim().len()))
        }
        Some(n) => (n, 0),
        None => (readable.len(), 0),
    };
    let notes = [notes_in(&parts[0].1, "w:footnote"), notes_in(&parts[1].1, "w:endnote")];
    let mut taken = [vec![false; notes[0].len()], vec![false; notes[1].len()]];
    let (mut out, mut within) = (vec![], 0);
    // A note's fields stand where the note is first referred to.
    let mut note = |part: usize, index: usize, paragraph: usize, at: usize, out: &mut Vec<(Home, usize, Aside)>, within: &mut usize| {
        if std::mem::replace(&mut taken[part][index], true) { return }
        let fields = sights(&parts[part].1[notes[part][index].1.clone()], if part == 0 { "footnote" } else { "endnote" }, within).into_iter().filter_map(|sight| match sight {
            Sight::Field(aside) => Some(aside),
            Sight::Note(..) => None,
        });
        out.extend(fields.enumerate().map(|(ordinal, aside)| (Home::Note(part, index), ordinal, Aside { paragraph, at, ..aside })));
    };
    let known = |part: usize, id: &str| notes[part].iter().position(|(known, _)| known == id);
    for (n, block) in doc.blocks.iter().enumerate() {
        match block {
            Block::Para(_, para) => {
                let (mut at, mut referred) = (0, vec![]);
                leaves(&para.items, &mut |leaf| match leaf {
                    Leaf::Text(text) => at += text.len(),
                    Leaf::Raw(xml) => {
                        if let Some(index) = note_reference(xml).zip(id_of(xml)).and_then(|(part, id)| Some((part, known(part, &id)?))) { referred.push((index, at)) }
                    }
                });
                for ((part, index), at) in referred {
                    let (paragraph, at) = begins(n, at);
                    note(part, index, paragraph, at, &mut out, &mut within);
                }
            }
            Block::Other(xml) if is_table(xml) => {
                let (paragraph, at) = begins(n, 0);
                let mut ordinal = 0;
                for sight in sights(xml, "table", &mut within) {
                    match sight {
                        Sight::Field(aside) => {
                            out.push((Home::Block(n), ordinal, Aside { paragraph, at, ..aside }));
                            ordinal += 1;
                        }
                        Sight::Note(part, id) => {
                            if let Some(index) = known(part, &id) { note(part, index, paragraph, at, &mut out, &mut within) }
                        }
                    }
                }
            }
            Block::Other(_) => {}
        }
    }
    // The notes nothing refers to come last.
    for (part, written) in notes.iter().enumerate() {
        for index in 0..written.len() { note(part, index, readable.len(), 0, &mut out, &mut within) }
    }
    (out, notes[0].len() + notes[1].len())
}

/// The fields of a file that stand aside of its body's paragraphs: in the cells of its tables and in its notes.
pub fn asides(bytes: &[u8]) -> Result<Asides> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let doc = Document::parse(&zip.text(&main)?)?;
    let (fields, notes) = aside_fields(&doc, &styles_of(&zip, &main)?, &notes_parts(&zip, &main)?);
    Ok(Asides { fields: fields.into_iter().map(|(_, _, aside)| aside).collect(), notes })
}

/// One piece (a table, a note) with some of its fields written anew, each by its number among the piece's fields:
/// their marks and codes taken out (`strip`), the words changed as a paragraph of the body's are (`Para::changed`),
/// then set (`restyle`). A paragraph none of them stands in is the XML it was.
fn piece_anew(xml: &str, chosen: &[(usize, &Anew)], mut track: Option<&mut Track>) -> String {
    let wanted: Vec<usize> = chosen.iter().map(|(ordinal, _)| *ordinal).collect();
    let whole = vec![true; wanted.iter().max().map_or(0, |most| most + 1)];
    let mut state = Strip { wanted: &wanted, whole: &whole, next: 0, open: vec![], gone: 0 };
    let (mut out, mut last) = (String::with_capacity(xml.len()), 0);
    for range in paragraphs_in(xml) {
        out.push_str(&xml[last..range.start]);
        last = range.end;
        let mut para = Para::parse(&xml[range.clone()]);
        let (first, gone) = (state.next, state.gone);
        strip(&mut para.items, &mut state);
        // Those that began in this paragraph: each one's words are in it.
        let here: Vec<&Anew> = chosen.iter().filter(|(ordinal, _)| (first..state.next).contains(ordinal)).map(|(_, anew)| *anew).collect();
        if state.gone == gone && here.is_empty() {
            out.push_str(&xml[range]);
            continue;
        }
        let ops: Vec<Op> = here.iter().map(|anew| Op { at: anew.range.start, del: anew.range.len(), ins: anew.text.clone() }).collect();
        let written = para.changed(&ops, track.as_deref_mut());
        if here.iter().all(|anew| !anew.level && anew.looks.is_empty()) {
            out.push_str(&written);
            continue;
        }
        // Where each stands in the paragraph as it reads now.
        let mut para = Para::parse(&written);
        let mut moved = 0isize;
        for anew in here {
            let start = anew.range.start.saturating_add_signed(moved);
            moved += anew.text.len() as isize - anew.range.len() as isize;
            if anew.level { restyle(&mut para.items, &mut 0, &(start..start + anew.text.len()), &lowered) }
            for (range, look) in &anew.looks {
                let (from, to) = (start + range.start.min(anew.text.len()), start + range.end.min(anew.text.len()));
                if to > from { restyle(&mut para.items, &mut 0, &(from..to), &|rpr| with_look(rpr, *look)) }
            }
        }
        out.push_str(&para.xml());
    }
    out.push_str(&xml[last..]);
    out
}

/// The file with these fields that stand aside written anew where they stand: no fields any more (their marks and
/// codes go, as `unfielded` takes a field of the body out), the words of `Anew::range` replaced and set as words
/// changed in a paragraph of the body are, as revisions with `Options::track`. Everything else of a table or a note
/// is as it was, to the byte. One that cannot be written (not `Aside::whole`, a range that is not in its paragraph
/// or that begins before the end of the one before it) is left as it is.
pub fn asides_anew(bytes: &[u8], anew: &[Anew], options: &Options) -> Result<Vec<u8>> {
    if anew.is_empty() { return Ok(bytes.to_vec()) }
    let mut zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let doc = Document::parse(&xml)?;
    let mut parts = notes_parts(&zip, &main)?;
    let (fields, _) = aside_fields(&doc, &styles_of(&zip, &main)?, &parts);
    let mut order: Vec<&Anew> = anew.iter().collect();
    order.sort_by_key(|anew| anew.field);
    // How far each paragraph is written.
    let mut ends: BTreeMap<usize, usize> = BTreeMap::new();
    let mut chosen: Vec<(Home, usize, &Anew)> = vec![];
    for anew in order {
        let Some((home, ordinal, aside)) = fields.get(anew.field) else { continue };
        let fits = aside.whole && anew.range.start <= anew.range.end && anew.range.end <= aside.text.len() && aside.text.is_char_boundary(anew.range.start) && aside.text.is_char_boundary(anew.range.end);
        if !fits || ends.get(&aside.within).is_some_and(|end| anew.range.start < *end) || chosen.iter().any(|(known, number, _)| known == home && number == ordinal) { continue }
        ends.insert(aside.within, anew.range.end);
        chosen.push((*home, *ordinal, anew));
    }
    if chosen.is_empty() { return Ok(bytes.to_vec()) }
    // The revisions take the numbers after the largest of the three parts, the notes' before the tables': the
    // document then holds the largest of them, and `rewrite` numbers the body's after it.
    let largest = [&xml, &parts[0].1, &parts[1].1].into_iter().map(|part| largest_id(part, &[])).max().unwrap_or(0);
    let mut track = options.track.then(|| Track { author: options.author.clone(), date: options.date.clone(), next: largest + 1 });
    let of = |home: Home| -> Vec<(usize, &Anew)> { chosen.iter().filter(|(known, ..)| *known == home).map(|(_, ordinal, anew)| (*ordinal, *anew)).collect() };
    for (part, (name, text)) in parts.iter_mut().enumerate() {
        if !chosen.iter().any(|(home, ..)| matches!(home, Home::Note(known, _) if *known == part)) { continue }
        let (mut out, mut last) = (String::with_capacity(text.len()), 0);
        for (index, (_, range)) in notes_in(text, if part == 0 { "w:footnote" } else { "w:endnote" }).into_iter().enumerate() {
            out.push_str(&text[last..range.start]);
            last = range.end;
            let here = of(Home::Note(part, index));
            if here.is_empty() { out.push_str(&text[range]) } else { out.push_str(&piece_anew(&text[range], &here, track.as_mut())) }
        }
        out.push_str(&text[last..]);
        zip.set(name, out.as_bytes());
    }
    if chosen.iter().any(|(home, ..)| matches!(home, Home::Block(_))) {
        let mut body = String::with_capacity(xml.len());
        for (n, block) in doc.blocks.iter().enumerate() {
            match block {
                Block::Other(xml) if !of(Home::Block(n)).is_empty() => body.push_str(&piece_anew(xml, &of(Home::Block(n)), track.as_mut())),
                Block::Para(xml, _) | Block::Other(xml) => body.push_str(xml),
            }
        }
        zip.set(&main, format!("{}{body}{}", doc.head, doc.tail).as_bytes());
    }
    Ok(zip.write())
}

// ---- writing again

/// What a paragraph of the manuscript is in the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    Title,
    Heading,
    #[default]
    Body,
}

/// How some words are set apart from those around them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub italic: bool,
    pub bold: bool,
    pub sup: bool,
    pub sub: bool,
    pub small_caps: bool,
    pub underline: bool,
    pub strike: bool,
    /// Set in the font code is set in (`MONO`).
    pub mono: bool,
    /// The words' colour, `0xRRGGBB` (`w:color`).
    pub color: Option<u32>,
    /// Marked with Word's highlighter in one of its colours (`w:highlight`: `yellow`, `cyan` …).
    pub highlight: Option<&'static str>,
    /// Shaded in a colour of any other kind, `0xRRGGBB` (`w:shd`).
    pub shade: Option<u32>,
}

impl Look {
    /// What a manuscript's marks set of words in a Word file: bold, italics, strike-through, code, an underline
    /// (a link's too) and the colours of a span (`tint`): Word's highlighter where it has the colour, else shading.
    pub fn of(marks: &crate::markdown::Marks) -> Look {
        let background = marks.background.as_deref();
        let highlight = background.and_then(crate::tint::word_highlight);
        Look {
            bold: marks.bold,
            italic: marks.italic,
            strike: marks.strike,
            mono: marks.code,
            underline: marks.underline || marks.link.is_some(),
            color: marks.color.as_deref().and_then(crate::tint::ink),
            highlight,
            shade: background.filter(|_| highlight.is_none()).and_then(crate::tint::marker),
            sup: marks.sup,
            sub: marks.sub,
            ..Look::default()
        }
    }

    /// Its parts of a run's properties, in the order the format wants them (`RPR_ORDER`, `RPR_LATE`).
    pub(crate) fn properties(&self) -> String {
        let mut out = String::new();
        if self.mono { out.push_str(&format!("<w:rFonts w:ascii=\"{MONO}\" w:hAnsi=\"{MONO}\"/>")) }
        if self.bold { out.push_str("<w:b/>") }
        if self.italic { out.push_str("<w:i/>") }
        if self.small_caps { out.push_str("<w:smallCaps/>") }
        if self.strike { out.push_str("<w:strike/>") }
        if let Some(rgb) = self.color { out.push_str(&format!("<w:color w:val=\"{rgb:06X}\"/>")) }
        if let Some(name) = self.highlight { out.push_str(&format!("<w:highlight w:val=\"{name}\"/>")) }
        if self.underline { out.push_str("<w:u w:val=\"single\"/>") }
        if let Some(rgb) = self.shade { out.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{rgb:06X}\"/>")) }
        match (self.sup, self.sub) {
            (true, _) => out.push_str("<w:vertAlign w:val=\"superscript\"/>"),
            (_, true) => out.push_str("<w:vertAlign w:val=\"subscript\"/>"),
            _ => {}
        }
        out
    }
}

/// The font code is set in.
pub(crate) const MONO: &str = "Consolas";

/// Words that lead to another paragraph when clicked: a citation, to its entry in the reference list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// In bytes of the paragraph's text.
    pub range: Range<usize>,
    /// The `anchor` of the paragraph it leads to.
    pub to: String,
}

/// Words that are what a field of another program shows: a citation a reference manager's plug-in keeps
/// (`citefields`). The field's code is the caller's, written as given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coded {
    /// In bytes of the paragraph's text.
    pub range: Range<usize>,
    pub code: String,
    /// What the field's opening mark carries beside the code (`w:fldData`), written as given; empty for none.
    /// EndNote keeps a citation's records there when they are too long for the code, and once more in a field
    /// inside it, named by the code with `.DATA` after it (`Field::data`).
    pub data: String,
}

/// A comment to put on a paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// The words it is about, in bytes of the paragraph's text; empty for the whole paragraph.
    pub range: Range<usize>,
    pub author: String,
    /// `2026-11-12T09:00:00Z`.
    pub date: String,
    pub body: String,
}

/// A paragraph of the manuscript as it stands now.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub text: String,
    pub role: Role,
    pub notes: Vec<Note>,
    /// What links lead here by: the paragraph is bookmarked under a name made for it.
    pub anchor: Option<String>,
    /// Written as Word's fields (`HYPERLINK \l`), which jump to the bookmark; one whose anchor no paragraph has is left out.
    pub links: Vec<Link>,
    /// Words written as the result of a field with a code of the caller's.
    pub fields: Vec<Coded>,
    /// A field that shows more than one paragraph (a reference list a plug-in writes anew): the code of one that
    /// begins before this paragraph's words, and whether one ends after them. The first paragraph has the code,
    /// the last the end; a field of one paragraph has both.
    pub opens: Option<String>,
    pub closes: bool,
    pub looks: Vec<(Range<usize>, Look)>,
    /// Words that are set on the line whatever the file's own words there were: a citation that was a raised number and is one no more.
    pub level: Vec<Range<usize>>,
    /// The changes that make this text of the file's paragraph, when whoever asks knows them: what stands now in
    /// place of each stretch of the paragraph's text as the file has it (in bytes, in order). They are made as given
    /// when the paragraph this one is taken for reads so; otherwise, and without any, the two texts are compared word
    /// by word, which takes `grow1.` for one word, and keeps `grow` out of the change only as far as it is set otherwise
    /// than the number and written again as it was (`kept_to_seams`).
    pub edits: Vec<(Range<usize>, String)>,
    /// Never one of the file's paragraphs changed: written anew, set like the nearest of its kind. An entry of a
    /// reference list in another style, which would else keep the italics of the words it shares with the old one.
    pub fresh: bool,
    /// Pictures the manuscript has by this paragraph and the file has not: each a paragraph of its own, over it (a
    /// figure over its caption) or under it (one without a caption, after the paragraph before it).
    pub above: Vec<Picture>,
    pub below: Vec<Picture>,
    /// This is no paragraph but a table the manuscript has and the file has not: `text` says nothing, it is matched
    /// with no paragraph of the file, and it is written after the paragraph before it. Its pictures stand over and
    /// under it as they do by a paragraph.
    pub table: Option<Table>,
    /// For a heading, how deep in the manuscript's outline it is (a section 1, a subsection 2); 0 when nobody
    /// says. A heading the file has not got is set like the nearest of the file's that stands for one as deep.
    pub depth: u8,
}

/// A table to put into a document.
#[derive(Clone, Debug, Default)]
pub struct Table {
    /// How each column's words are set: one for every column, a column without one to the left.
    pub aligns: Vec<Align>,
    /// The first row is the header. A cell is its paragraphs, each with its looks, its links and its comments; one
    /// without any is empty.
    pub rows: Vec<Vec<Vec<Wanted>>>,
}

/// The width of the text on a page a document is made with here (`manuscript::docx`), in twentieths of a point:
/// A4 with inch margins. What a table is as wide as in a file that does not say its page.
const TEXT_WIDTH: u32 = 9026;

/// The width of the text where a document ends, in twentieths of a point: the page without its margins.
fn text_width(xml: &str) -> u32 {
    let section = xml.rfind("<w:sectPr").map_or("", |at| &xml[at..]);
    let read = |element: &str, name: &str| section.find(&format!("<{element} ")).and_then(|at| attr(open_tag(&section[at..]), name)).and_then(|value| value.parse::<u32>().ok());
    match (read("w:pgSz", "w:w"), read("w:pgMar", "w:left"), read("w:pgMar", "w:right")) {
        (Some(page), Some(left), Some(right)) if page > left + right + 1440 => page - left - right,
        _ => TEXT_WIDTH,
    }
}

impl Table {
    /// The paragraphs of its cells, row by row.
    pub fn paragraphs_mut(&mut self) -> impl Iterator<Item = &mut Wanted> {
        self.rows.iter_mut().flatten().flatten()
    }

    /// The table as Word's, `width` wide: a grid of thin lines, the columns sharing the width by what they hold
    /// (`markdown::column_shares`, as the app draws it), the first row in bold and said again at the top of each
    /// page the table goes on to. A cell's paragraph is one of the document's own style without its indent, its
    /// text set by `rpr`; `set` gives each its looks, links and comments. With `track`, every row is one put in.
    fn xml(&self, width: u32, rpr: &str, mut track: Option<&mut Track>, set: &mut dyn FnMut(String, &Wanted) -> String) -> String {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let widths: Vec<Vec<usize>> = self.rows.iter().map(|row| row.iter().map(|cell| cell.iter().map(|para| crate::markdown::width(&para.text)).max().unwrap_or(0)).collect()).collect();
        let shares = crate::markdown::column_shares(&widths);
        let mut wide: Vec<u32> = (0..columns).map(|c| (width as f32 * shares.get(c).copied().unwrap_or(1. / columns as f32)) as u32).collect();
        // What rounding left over goes to the last column: the columns are as wide as the table.
        let left = width.saturating_sub(wide.iter().sum());
        if let Some(last) = wide.last_mut() { *last += left }
        let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|side| format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>")).collect();
        let grid: String = wide.iter().map(|w| format!("<w:gridCol w:w=\"{w}\"/>")).collect();
        let mut out = format!("<w:tbl><w:tblPr><w:tblW w:w=\"{width}\" w:type=\"dxa\"/><w:tblBorders>{borders}</w:tblBorders><w:tblCellMar><w:left w:w=\"108\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>{grid}</w:tblGrid>");
        let bold = with_look(rpr, Look { bold: true, ..Default::default() });
        let none: Vec<Wanted> = vec![];
        for (r, row) in self.rows.iter().enumerate() {
            let head = if r == 0 { "<w:tblHeader/>" } else { "" };
            let put_in = track.as_deref_mut().map(|track| format!("<w:ins{}/>", track.attrs())).unwrap_or_default();
            out.push_str("<w:tr>");
            if !head.is_empty() || !put_in.is_empty() { out.push_str(&format!("<w:trPr>{head}{put_in}</w:trPr>")) }
            for (c, wide) in wide.iter().enumerate() {
                let side = match self.aligns.get(c) {
                    Some(Align::Center) => "center",
                    Some(Align::Right) => "right",
                    _ => "left",
                };
                // Whatever the document's text has for a first line or between its lines, a cell's is plain.
                let ppr = format!("<w:pPr><w:spacing w:before=\"60\" w:after=\"60\" w:line=\"240\" w:lineRule=\"auto\"/><w:ind w:leftChars=\"0\" w:left=\"0\" w:firstLineChars=\"0\" w:firstLine=\"0\"/><w:jc w:val=\"{side}\"/></w:pPr>");
                let rpr = if r == 0 { bold.as_str() } else { rpr };
                out.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{wide}\" w:type=\"dxa\"/></w:tcPr>"));
                let paras: Vec<&Wanted> = row.get(c).unwrap_or(&none).iter().filter(|para| !para.text.trim().is_empty()).collect();
                for para in &paras { out.push_str(&set(new_para(&ppr, rpr, para.text.trim(), track.as_deref_mut()), para)) }
                // A cell ends in a paragraph, also one that says nothing.
                if paras.is_empty() {
                    let ppr = match track.as_deref_mut() {
                        Some(track) => marked(&ppr, &format!("<w:ins{}/>", track.attrs())),
                        None => ppr,
                    };
                    out.push_str(&format!("<w:p>{ppr}</w:p>"));
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        out
    }

    /// The table in a document made here, with the looks of its cells and nothing else: no links, no comments.
    pub(crate) fn plain(&self) -> String {
        self.xml(TEXT_WIDTH, "", None, &mut |para, wanted| dressed(para, wanted, &Anchors::new()))
    }
}

/// Whether a piece of a document's body is a table.
fn is_table(xml: &str) -> bool {
    xml.starts_with("<w:tbl>") || xml.starts_with("<w:tbl ")
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Write the changes as Word's revisions, to be accepted or rejected there.
    pub track: bool,
    /// Whose changes they are, and when they were made.
    pub author: String,
    pub date: String,
    /// A value an add-in keeps with the document, by its name (`keep_property`).
    pub property: Option<(String, String)>,
}

/// A Word file written again, and what was done to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewritten {
    pub bytes: Vec<u8>,
    /// Paragraphs left as they were, changed, put in and taken out.
    pub kept: usize,
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
    /// Comments put in.
    pub comments: usize,
    /// Pictures put in.
    pub pictures: usize,
    /// Tables put in.
    pub tables: usize,
    /// The pictures the manuscript names that were not put in, by their addresses: said by whoever read them
    /// (`Store::manuscript_word`), not by `rewrite`.
    pub left_out: Vec<String>,
    /// The citations asked for as a reference manager's fields (`Wanted::fields`): said by whoever asked, too.
    pub fields: usize,
}

/// The widest and the tallest a picture is set in a document, in EMU (914400 to the inch): the text of a page with
/// inch margins is a little wider and taller than this, on A4 as on Letter.
const PICTURE_MOST: (u64, u64) = (5_486_400, 7_315_200);
/// A pixel of a picture, at the 96 to the inch a screen has.
const EMU_PER_PIXEL: u64 = 9525;

/// The size a picture of so many pixels is set at, in EMU: its own, or the largest that fits a page.
fn picture_extent(width: u32, height: u32) -> (u64, u64) {
    let (w, h) = (width.max(1) as u64 * EMU_PER_PIXEL, height.max(1) as u64 * EMU_PER_PIXEL);
    if w <= PICTURE_MOST.0 && h <= PICTURE_MOST.1 { return (w, h) }
    // By the side that is further over.
    if w * PICTURE_MOST.1 >= h * PICTURE_MOST.0 { (PICTURE_MOST.0, (h * PICTURE_MOST.0 / w).max(1)) } else { ((w * PICTURE_MOST.1 / h).max(1), PICTURE_MOST.1) }
}

/// The pictures put into a document: the parts they are kept in, the relationships that name them, and the numbers
/// the next one takes.
struct Media {
    /// (part, bytes) of each picture.
    files: Vec<(String, Vec<u8>)>,
    /// The relationships to add to the main part's.
    added: String,
    /// The number of the next drawing, after the file's largest.
    drawing: u32,
    jpeg: bool,
    png: bool,
}

impl Media {
    /// A paragraph that draws `picture`, which becomes a part of the file beside `main`. With `keep` it stays on
    /// the page of the paragraph after it: a figure over its caption.
    fn para(&mut self, picture: &Picture, keep: bool, zip: &Zip, main: &str, rels: &str) -> String {
        let mut n = self.files.len() + 1;
        let (part, target, id) = loop {
            let target = format!("media/wisp{n}.{}", picture.kind);
            let (part, id) = (beside(main, &target), format!("rIdWisp{n}"));
            if !zip.has(&part) && !rels.contains(&format!("\"{id}\"")) && !self.files.iter().any(|(held, _)| *held == part) { break (part, target, id) }
            n += 1;
        };
        self.files.push((part, picture.bytes.clone()));
        self.added.push_str(&format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>"));
        if picture.kind == "png" { self.png = true } else { self.jpeg = true }
        self.drawing += 1;
        let (number, (cx, cy)) = (self.drawing, picture_extent(picture.width, picture.height));
        // In the middle of the line, as the manuscript shows it; a first-line indent of the file's style would push it off.
        let ppr = format!("<w:pPr>{}<w:ind w:firstLineChars=\"0\" w:firstLine=\"0\"/><w:jc w:val=\"center\"/></w:pPr>", if keep { "<w:keepNext/>" } else { "" });
        // The names are said on the elements that use them: the document's root may not have them.
        format!(
            "<w:p>{ppr}<w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{number}\" name=\"Picture {number}\"/>\
<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{number}\" name=\"Picture {number}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
        )
    }

    /// Put the pictures into the archive: their parts, the main part's relationships to them, and what kind of file each is.
    fn write(self, zip: &mut Zip, main: &str) -> Result<usize> {
        if self.files.is_empty() { return Ok(0) }
        for (part, bytes) in &self.files { zip.set(part, bytes) }
        let rels_part = rels_of(main);
        let rels = zip.text(&rels_part)?;
        let rels = match rels.rfind("</Relationships>") {
            Some(end) => format!("{}{}{}", &rels[..end], self.added, &rels[end..]),
            None => format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", self.added),
        };
        zip.set(&rels_part, rels.as_bytes());
        let mut types = zip.text("[Content_Types].xml")?;
        let lower = types.to_ascii_lowercase();
        for (wanted, extension, kind) in [(self.png, "png", "image/png"), (self.jpeg, "jpg", "image/jpeg")] {
            if !wanted || lower.contains(&format!("extension=\"{extension}\"")) { continue }
            let end = types.rfind("</Types>").ok_or_else(|| anyhow!(NOT_DOCX))?;
            types.insert_str(end, &format!("<Default Extension=\"{extension}\" ContentType=\"{kind}\"/>"));
        }
        zip.set("[Content_Types].xml", types.as_bytes());
        Ok(self.files.len())
    }
}

/// The comments to add to a document, and the number of the next one.
struct Comments {
    next: u32,
    added: String,
    count: usize,
}

impl Comments {
    fn add(&mut self, note: &Note) -> u32 {
        let id = self.next;
        self.next += 1;
        self.count += 1;
        let initials: String = note.author.chars().filter(|c| c.is_alphanumeric()).take(1).flat_map(char::to_uppercase).collect();
        let lines: String = note.body.lines().map(str::trim).filter(|line| !line.is_empty()).map(|line| format!("<w:p><w:r>{}</w:r></w:p>", text_xml("w:t", line))).collect();
        let lines = if lines.is_empty() { "<w:p/>".to_string() } else { lines };
        self.added.push_str(&format!("<w:comment w:id=\"{id}\" w:author=\"{}\" w:date=\"{}\" w:initials=\"{}\">{lines}</w:comment>", escape(&note.author), escape(&note.date), escape(&initials)));
        id
    }
}

/// The largest number given as `w:id` in `xml` to an element whose tag starts with one of `opens`; every `w:id` when there are none.
fn largest_id(xml: &str, opens: &[&str]) -> u32 {
    let (mut largest, mut at) = (0, 0);
    while let Some(found) = xml[at..].find(" w:id=\"") {
        let start = at + found + 7;
        at = start;
        let tag_start = xml[..start].rfind('<').unwrap_or(0);
        if !opens.is_empty() && !opens.iter().any(|open| xml[tag_start..].starts_with(open)) { continue }
        let digits: String = xml[start..].chars().take_while(char::is_ascii_digit).collect();
        largest = largest.max(digits.parse::<u32>().unwrap_or(0));
    }
    largest
}

/// A paragraph with its comments marked in it. `xml` says the paragraph's text with the file's own spaces around it.
fn noted(xml: String, notes: &[Note], comments: &mut Comments) -> String {
    if notes.is_empty() { return xml }
    let mut para = Para::parse(&xml);
    let text = para.text();
    let lead = text.len() - text.trim_start().len();
    let length = text.trim().len();
    for note in notes {
        let (start, end) = (text.floor_char_boundary(lead + note.range.start.min(length)), text.floor_char_boundary(lead + note.range.end.min(length)));
        let (start, end) = if end > start { (start, end) } else { (lead, lead + length) };
        let id = comments.add(note);
        para.insert(start, &format!("<w:commentRangeStart w:id=\"{id}\"/>"), false);
        para.insert(end, &format!("<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>"), true);
    }
    para.xml()
}

/// The children of `w:rPr` in the order the format wants them, as far as a look sets one.
const RPR_ORDER: [&str; 24] = ["w:rStyle", "w:rFonts", "w:b", "w:bCs", "w:i", "w:iCs", "w:caps", "w:smallCaps", "w:strike", "w:dstrike", "w:outline", "w:shadow", "w:emboss", "w:imprint", "w:noProof", "w:snapToGrid", "w:vanish", "w:webHidden", "w:color", "w:spacing", "w:w", "w:kern", "w:position", "w:sz"];
const RPR_LATE: [&str; 9] = ["w:szCs", "w:highlight", "w:u", "w:effect", "w:bdr", "w:shd", "w:fitText", "w:vertAlign", "w:rtl"];

/// A run's properties with a look added: each of its settings in the place the format gives it, instead of one the run had.
fn with_look(rpr: &str, look: Look) -> String {
    let rank = |name: &str| RPR_ORDER.iter().chain(&RPR_LATE).position(|known| *known == name).unwrap_or(usize::MAX);
    let mut kids: Vec<(String, String)> = children(inside(rpr)).into_iter().map(|(name, piece)| (name.to_string(), piece.to_string())).collect();
    let align = if look.sup { Some("superscript") } else if look.sub { Some("subscript") } else { None };
    let add = [(look.mono, "w:rFonts", format!("<w:rFonts w:ascii=\"{MONO}\" w:hAnsi=\"{MONO}\"/>")), (look.bold, "w:b", "<w:b/>".to_string()), (look.italic, "w:i", "<w:i/>".to_string()), (look.small_caps, "w:smallCaps", "<w:smallCaps/>".to_string()), (look.strike && !switched_on(rpr, "w:dstrike"), "w:strike", "<w:strike/>".to_string()), (look.underline, "w:u", "<w:u w:val=\"single\"/>".to_string()), (align.is_some(), "w:vertAlign", format!("<w:vertAlign w:val=\"{}\"/>", align.unwrap_or_default()))];
    let painted = [
        (look.color.is_some(), "w:color", format!("<w:color w:val=\"{:06X}\"/>", look.color.unwrap_or_default())),
        (look.highlight.is_some(), "w:highlight", format!("<w:highlight w:val=\"{}\"/>", look.highlight.unwrap_or_default())),
        (look.shade.is_some(), "w:shd", format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{:06X}\"/>", look.shade.unwrap_or_default())),
    ];
    let add = add.into_iter().chain(painted);
    for (on, name, xml) in add {
        if !on { continue }
        kids.retain(|(kid, _)| kid != name);
        let at = kids.iter().position(|(kid, _)| !kid.is_empty() && rank(kid) > rank(name)).unwrap_or(kids.len());
        kids.insert(at, (name.to_string(), xml));
    }
    format!("<w:rPr>{}</w:rPr>", kids.into_iter().map(|(_, xml)| xml).collect::<String>())
}

/// Give the text of `range` a look, cutting the runs it starts and ends in.
fn restyle(items: &mut Vec<Item>, pos: &mut usize, range: &Range<usize>, look: &dyn Fn(&str) -> String) {
    let mut n = 0;
    while n < items.len() {
        let mut cut = None;
        match &mut items[n] {
            Item::Raw(_) => {}
            Item::Wrap { items: inner, .. } => restyle(inner, pos, range, look),
            Item::Run(run) => {
                let (from, to) = (*pos, *pos + run.len());
                if from < range.end && range.start < to {
                    if range.start > from {
                        // What is before the range stays as it is; the rest is looked at again.
                        cut = Some(run.split(range.start - from));
                        *pos = range.start;
                    } else {
                        if range.end < to { cut = Some(run.split(range.end - from)) }
                        run.rpr = look(&run.rpr);
                        *pos += run.len();
                    }
                } else {
                    *pos = to;
                }
            }
        }
        // A run that cannot be cut there (a tab) keeps what it has: nothing comes of the cut.
        if let Some(right) = cut.filter(|right| !right.parts.is_empty()) { items.insert(n + 1, Item::Run(right)) }
        n += 1;
    }
}

/// Whether all the text of `range` has a look as the file is written.
fn worn(items: &[Item], pos: &mut usize, range: &Range<usize>, look: Look) -> bool {
    items.iter().all(|item| match item {
        Item::Raw(_) => true,
        Item::Wrap { items, .. } => worn(items, pos, range, look),
        Item::Run(run) => {
            let from = *pos;
            *pos += run.len();
            !(from < range.end && range.start < *pos) || wears(&run.rpr, look)
        }
    })
}

/// Whether a run's own properties show a look already, however they are written: in another order, with a theme's
/// colour named beside the colour, struck twice where once is asked.
fn wears(rpr: &str, look: Look) -> bool {
    // Code's font is the one thing only the same words say.
    if look.mono { return with_look(rpr, look) == rpr }
    let set = Set::of(rpr);
    let shade = || children(inside(rpr)).into_iter().find(|(name, _)| *name == "w:shd").and_then(|(_, shd)| attr(open_tag(shd), "w:fill")).and_then(|fill| u32::from_str_radix(&fill, 16).ok());
    (!look.italic || set.italic) && (!look.bold || set.bold) && (!look.strike || set.struck) && (!look.sup || set.raised) && (!look.sub || set.lowered) && (!look.underline || set.underline)
        && (!look.small_caps || switched_on(rpr, "w:smallCaps"))
        && look.color.is_none_or(|rgb| set.color == Some(rgb))
        && look.highlight.is_none_or(|name| set.highlight.as_deref() == Some(name))
        && look.shade.is_none_or(|rgb| !rpr.is_empty() && shade() == Some(rgb))
}

/// How far a run's words are lifted off the line by `w:position`, as LibreOffice raises and lowers them: under the line below 0.
fn lift(rpr: &str) -> i32 {
    val_of(rpr, "w:position").and_then(|lift| lift.parse::<i32>().ok()).unwrap_or(0)
}

/// Raised by its setting, or lifted off the line.
fn is_raised(rpr: &str) -> bool {
    val_of(rpr, "w:vertAlign").as_deref() == Some("superscript") || lift(rpr) > 0
}

fn is_lowered(rpr: &str) -> bool {
    val_of(rpr, "w:vertAlign").as_deref() == Some("subscript") || lift(rpr) < 0
}

/// Struck through by hand, with one line or two: no revision, the words are the paragraph's still.
fn is_struck(rpr: &str) -> bool {
    switched_on(rpr, "w:strike") || switched_on(rpr, "w:dstrike")
}

/// A run's properties without what raised it: the setting, or the lift off the line and the smaller size that goes with it.
fn lowered(rpr: &str) -> String {
    if rpr.is_empty() { return String::new() }
    let level = without(rpr, "w:vertAlign");
    if val_of(rpr, "w:position").is_none() { return level }
    ["w:position", "w:sz", "w:szCs"].iter().fold(level, |rpr, name| without(&rpr, name))
}

/// The bookmarks links lead to, by the anchor of the paragraph each is on: its number among the document's marks, and its name.
type Anchors = BTreeMap<String, (u32, String)>;

/// A bookmark's name begins so: with `_`, Word keeps it out of the list of bookmarks a person made.
const BOOKMARK: &str = "_WPREF_";

const FIELD_END: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

/// A field up to the words it shows: its opening mark, its code, and the mark that parts the code from the words.
/// The code's quotation marks stay as they are, as Word writes them: text between tags needs only `&`, `<` and `>` said otherwise.
fn field_start(code: &str) -> String {
    field_start_with(code, "")
}

/// `field_start` for a field whose opening mark carries `data` (`Coded::data`): the data stands in the mark, and
/// in the mark of a field inside the code, as EndNote writes a citation too long for its code.
fn field_start_with(code: &str, data: &str) -> String {
    let code = code.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    if data.is_empty() { return format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>") }
    let begin = format!("<w:r><w:fldChar w:fldCharType=\"begin\"><w:fldData xml:space=\"preserve\">{data}</w:fldData></w:fldChar></w:r>");
    format!("{begin}<w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>{begin}<w:r><w:instrText xml:space=\"preserve\"> {code}.DATA </w:instrText></w:r>{FIELD_END}<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>")
}

/// A paragraph with its looks, its links as fields and its bookmark. `xml` says the paragraph's text with the file's own spaces around it.
fn dressed(xml: String, wanted: &Wanted, anchors: &Anchors) -> String {
    let anchor = wanted.anchor.as_ref().and_then(|anchor| anchors.get(anchor));
    let rest = !wanted.level.is_empty() || anchor.is_some() || !wanted.fields.is_empty() || wanted.opens.is_some() || wanted.closes || wanted.links.iter().any(|link| anchors.contains_key(&link.to));
    if wanted.looks.is_empty() && !rest { return xml }
    let mut para = Para::parse(&xml);
    let text = para.text();
    let lead = text.len() - text.trim_start().len();
    let length = text.trim().len();
    let within = |range: &Range<usize>| (text.floor_char_boundary(lead + range.start.min(length)), text.floor_char_boundary(lead + range.end.min(length)));
    // Words the file sets so already (its own raised number, read as raised) are not cut out of their runs for it;
    // with nothing else to do, the paragraph is the XML it was.
    let looks: Vec<(usize, usize, Look)> = wanted.looks.iter().map(|(range, look)| (within(range), *look)).filter(|((start, end), look)| end > start && !worn(&para.items, &mut 0, &(*start..*end), *look)).map(|((start, end), look)| (start, end, look)).collect();
    if looks.is_empty() && !rest { return xml }
    for range in &wanted.level {
        let (start, end) = within(range);
        if end > start { restyle(&mut para.items, &mut 0, &(start..end), &lowered) }
    }
    for (start, end, look) in looks { restyle(&mut para.items, &mut 0, &(start..end), &|rpr| with_look(rpr, look)) }
    for link in &wanted.links {
        let (Some((_, name)), (start, end)) = (anchors.get(&link.to), within(&link.range)) else { continue };
        if end <= start { continue }
        // A field, as Word's own cross-references are: its code, then the words it shows, which stay the paragraph's runs.
        para.insert_as(start, &field_start(&format!("HYPERLINK \\l \"{name}\"")), false, true);
        para.insert_as(end, FIELD_END, true, true);
    }
    for field in &wanted.fields {
        let (start, end) = within(&field.range);
        if end <= start { continue }
        para.insert_as(start, &field_start_with(&field.code, &field.data), false, true);
        para.insert_as(end, FIELD_END, true, true);
    }
    // A field of several paragraphs stands around all their words.
    if let Some(code) = &wanted.opens { para.items.insert(0, Item::Raw(field_start(code))) }
    if wanted.closes { para.items.push(Item::Raw(FIELD_END.to_string())) }
    if let Some((id, name)) = anchor {
        para.items.insert(0, Item::Raw(format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/>")));
        para.items.push(Item::Raw(format!("<w:bookmarkEnd w:id=\"{id}\"/>")));
    }
    para.xml()
}

/// The Word file `source` saying what `wanted` says, paragraph by
/// paragraph, with the comments of `wanted`. See the top of this file for
/// what is kept and how.
pub fn rewrite(source: &[u8], wanted: &[Wanted], options: &Options) -> Result<Rewritten> {
    rewrite_as(source, wanted, options, Reading::Accepted)
}

/// The Word file `source` saying what a manuscript said when 修订模式 began (`before`), then what it says now
/// (`after`) with the changes between the two as revisions (`Options::track`): what 修订模式 writes of a manuscript
/// from a Word file. The revisions the file came with stay, with their authors, on each paragraph whose words the
/// baseline has as the file had them before those revisions while something of them still stands; a paragraph
/// whose revisions were decided in the window (all rejected, or the baseline moved past them) is first set as it read
/// before them, and one the file put in that the baseline took is set as it reads with them. Then the baseline goes
/// in plainly and the text as revisions, so a paragraph nobody touched comes back as the file has it. Only the words
/// of `before` are used: its tables, pictures, comments and citations' fields are those of `after`.
pub fn revised(source: &[u8], before: &[Wanted], after: &[Wanted], options: &Options) -> Result<Rewritten> {
    let plain: Vec<Wanted> = before.iter().filter(|wanted| wanted.table.is_none()).map(|wanted| Wanted { text: wanted.text.clone(), role: wanted.role, depth: wanted.depth, ..Default::default() }).collect();
    let settled = settle(source, &plain, after)?;
    let based = rewrite_as(&settled, &plain, &Options::default(), Reading::Before)?;
    rewrite(&based.bytes, after, options)
}

/// `source` with the revisions of each paragraph settled as `revised` says, before the baseline is written into it.
fn settle(source: &[u8], before: &[Wanted], after: &[Wanted]) -> Result<Vec<u8>> {
    let mut zip = Zip::read(source)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let styles = styles_of(&zip, &main)?;
    let doc = Document::parse(&xml)?;
    // The file's paragraphs that say something either way: the words they had before their revisions, or (one the
    // revisions put in) those they have now; whether they hold revisions, and whether they were put in.
    struct Row { block: usize, words: String, before: String, revised: bool, put_in: bool }
    let rows: Vec<Row> = doc.blocks.iter().enumerate().filter_map(|(n, block)| {
        let Block::Para(xml, para) = block else { return None };
        if styles.named(&para.style(), "toc") { return None }
        let (was, is) = (para.before_text().trim().to_string(), para.text().trim().to_string());
        if was.is_empty() && is.is_empty() { return None }
        Some(Row { block: n, words: if was.is_empty() { is } else { was.clone() }, before: was.clone(), revised: has_revisions(xml), put_in: was.is_empty() })
    }).collect();
    if !rows.iter().any(|row| row.revised) { return Ok(source.to_vec()) }
    let want: Vec<&str> = before.iter().map(|wanted| wanted.text.trim()).collect();
    let now: Vec<&str> = after.iter().filter(|wanted| wanted.table.is_none()).map(|wanted| wanted.text.trim()).collect();
    // What each paragraph of the baseline is now.
    let mut then: Vec<Option<&str>> = vec![None; want.len()];
    for step in align(&want, &now) {
        if let Step::Same(w, n) | Step::Changed(w, n) = step { then[w] = Some(now[n]) }
    }
    let mut matched: Vec<Option<(usize, bool)>> = vec![None; rows.len()];
    for step in align(&rows.iter().map(|row| row.words.as_str()).collect::<Vec<_>>(), &want) {
        match step {
            Step::Same(o, w) => matched[o] = Some((w, true)),
            Step::Changed(o, w) => matched[o] = Some((w, false)),
            _ => {}
        }
    }
    let mut out: Vec<Option<String>> = doc.blocks.iter().map(|block| match block {
        Block::Para(xml, _) | Block::Other(xml) => Some(xml.clone()),
    }).collect();
    for (row, matched) in rows.iter().zip(&matched) {
        if !row.revised { continue }
        let para = doc.para(row.block);
        let settled = match *matched {
            // Put in by the file's revisions and taken into the baseline: it is the baseline's now, plainly.
            Some(_) if row.put_in => Some(para.accepted().xml()),
            // The baseline says what the file said before them, and something of them stands: they stay, with their authors.
            Some((w, true)) if then[w].unwrap_or("") != row.before => continue,
            // Decided: as it read before them, for the baseline to be written over.
            Some(_) => para.before().map(|para| para.xml()),
            // Put in and taken into the baseline elsewhere (paragraphs moved since): the baseline's, plainly.
            None if row.put_in && want.contains(&row.words.as_str()) => Some(para.accepted().xml()),
            // Put in, not in the baseline: still waiting while the text has it, else rejected.
            None if row.put_in && now.contains(&row.words.as_str()) => continue,
            None => para.before().map(|para| para.xml()),
        };
        out[row.block] = settled;
    }
    let body: String = out.into_iter().flatten().collect();
    zip.set(&main, format!("{}{body}{}", doc.head, doc.tail).as_bytes());
    Ok(zip.write())
}

/// `rewrite`, the file's paragraphs read as `reading` says.
fn rewrite_as(source: &[u8], wanted: &[Wanted], options: &Options, reading: Reading) -> Result<Rewritten> {
    let mut zip = Zip::read(source)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let styles = styles_of(&zip, &main)?;
    let doc = Document::parse(&xml)?;
    let readable = doc.readable_as(&styles, reading);
    let old: Vec<String> = readable.iter().map(|&block| reading.text(doc.para(block)).trim().to_string()).collect();
    // A table is matched with nothing the file has: the paragraphs are, and each table follows the one before it.
    let flow: Vec<usize> = (0..wanted.len()).filter(|&w| wanted[w].table.is_none()).collect();
    let new: Vec<&str> = flow.iter().map(|&w| wanted[w].text.trim()).collect();
    // A paragraph to be written anew is no paragraph of the file changed, however alike the two read.
    let steps: Vec<Step> = align(&old.iter().map(String::as_str).collect::<Vec<_>>(), &new).into_iter().flat_map(|step| match step {
        Step::Same(o, w) => vec![Step::Same(o, flow[w])],
        Step::Changed(o, w) if wanted[flow[w]].fresh => vec![Step::Removed(o), Step::Added(flow[w])],
        Step::Changed(o, w) => vec![Step::Changed(o, flow[w])],
        Step::Added(w) => vec![Step::Added(flow[w])],
        step => vec![step],
    }).collect();

    let comments_part = comments_part(&zip, &main)?;
    let comments_xml = match &comments_part {
        Some(part) => zip.text(part)?,
        None => String::new(),
    };
    let mut comments = Comments { next: largest_id(&comments_xml, &["<w:comment "]).max(largest_id(&xml, &["<w:commentRangeStart", "<w:commentReference"])) + 1, added: String::new(), count: 0 };
    // The bookmarks take the numbers after the file's largest, the revisions those after them; a name is one the file has not got.
    let named = xml.match_indices(BOOKMARK).filter_map(|(at, _)| xml[at + BOOKMARK.len()..].split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()).max().unwrap_or(0);
    let mut anchors = Anchors::new();
    for anchor in wanted.iter().filter_map(|wanted| wanted.anchor.as_ref()) {
        let n = anchors.len() as u32 + 1;
        anchors.entry(anchor.clone()).or_insert((largest_id(&xml, &[]) + n, format!("{BOOKMARK}{}", named + n)));
    }
    let mut track = options.track.then(|| Track { author: options.author.clone(), date: options.date.clone(), next: largest_id(&xml, &[]) + anchors.len() as u32 + 1 });

    // What each paragraph of the file is, a heading or text: by its style, and by what the manuscript takes it for. A new paragraph is set like the nearest of its kind.
    let mut heading: Vec<bool> = readable.iter().map(|&block| doc.para(block).outline().is_some() || styles.level(&doc.para(block).style()).is_some() || styles.named(&doc.para(block).style(), "title")).collect();
    // How deep in the manuscript's outline the heading each paragraph of the file is taken for stands (0: none, or nobody says).
    let mut depth: Vec<u8> = vec![0; heading.len()];
    for step in &steps {
        if let Step::Same(o, w) | Step::Changed(o, w) = *step {
            heading[o] = wanted[w].role != Role::Body;
            if heading[o] { depth[o] = wanted[w].depth }
        }
    }
    let template = |w: usize, after: Option<usize>| -> (String, String) {
        let wants = wanted[w].role != Role::Body;
        let before = after.map_or(0, |o| o + 1);
        let nearest = |like: &dyn Fn(usize) -> bool| (0..before).rev().chain(before..heading.len()).find(|&o| like(o));
        // A subsection's heading looks like the file's subsections' headings, not like the section's it is under.
        let deep = wanted[w].depth;
        let found = if wants && deep > 0 { nearest(&|o| heading[o] && depth[o] == deep).or_else(|| nearest(&|o| heading[o] == wants)) } else { nearest(&|o| heading[o] == wants) };
        match found {
            Some(o) => doc.para(readable[o]).template(),
            None if wants => ("<w:pPr><w:keepNext/></w:pPr>".into(), "<w:rPr><w:b/></w:rPr>".into()),
            None => Default::default(),
        }
    };

    // The pictures that stand by a paragraph: each a paragraph of its own, before it or after it.
    let main_rels = zip.text(&rels_of(&main))?;
    let drawings = xml.match_indices("<wp:docPr ").filter_map(|(at, _)| attr(open_tag(&xml[at..]), "id")?.parse::<u32>().ok()).max().unwrap_or(0);
    let mut media = Media { files: vec![], added: String::new(), drawing: drawings, jpeg: false, png: false };
    let mut with_pictures = |para: String, wanted: &Wanted| -> Vec<String> {
        if wanted.above.is_empty() && wanted.below.is_empty() { return vec![para] }
        let mut paras: Vec<String> = wanted.above.iter().map(|picture| media.para(picture, true, &zip, &main, &main_rels)).collect();
        paras.push(para);
        paras.extend(wanted.below.iter().map(|picture| media.para(picture, false, &zip, &main, &main_rels)));
        paras
    };

    let mut out: Vec<Vec<String>> = doc.blocks.iter().map(|block| match block {
        Block::Para(xml, _) | Block::Other(xml) => vec![xml.clone()],
    }).collect();
    let mut front: Vec<String> = vec![];
    // The paragraph of the file last gone past: among the blocks, and among the paragraphs.
    let (mut last, mut last_old): (Option<usize>, Option<usize>) = (None, None);
    let mut done = Rewritten::default();
    // The tables made here, by where each is: the block it stands after (none: in `front`) and its place there.
    let mut made: Vec<(Option<usize>, usize)> = vec![];
    let width = text_width(&xml);
    // Before the first step: the tables that stand before every paragraph of the manuscript.
    for step in std::iter::once(None).chain(steps.iter().copied().map(Some)) {
        // The paragraph of the manuscript after the one just written: the tables that stand there follow it.
        let next = match step {
            None => 0,
            Some(Step::Same(o, w)) => {
                let block = readable[o];
                let written = std::mem::take(&mut out[block][0]);
                out[block] = with_pictures(dressed(noted(written, &wanted[w].notes, &mut comments), &wanted[w], &anchors), &wanted[w]);
                (last, last_old, done.kept) = (Some(block), Some(o), done.kept + 1);
                w + 1
            }
            Some(Step::Changed(o, w)) => {
                let block = readable[o];
                out[block] = with_pictures(dressed(noted(doc.para(block).edited_by(&wanted[w].text, &wanted[w].edits, track.as_mut()), &wanted[w].notes, &mut comments), &wanted[w], &anchors), &wanted[w]);
                (last, last_old, done.changed) = (Some(block), Some(o), done.changed + 1);
                w + 1
            }
            Some(Step::Removed(o)) => {
                let block = readable[o];
                let para = doc.para(block);
                out[block] = match track.as_mut() {
                    Some(track) => vec![para.struck(track)],
                    None if para.must_stay() => vec![para.edited("", None)],
                    None => vec![],
                };
                (last, last_old, done.removed) = (Some(block), Some(o), done.removed + 1);
                continue;
            }
            Some(Step::Added(w)) => {
                let (ppr, rpr) = template(w, last_old);
                let paras = with_pictures(dressed(noted(new_para(&ppr, &rpr, wanted[w].text.trim(), track.as_mut()), &wanted[w].notes, &mut comments), &wanted[w], &anchors), &wanted[w]);
                match last {
                    Some(block) => out[block].extend(paras),
                    None => front.extend(paras),
                }
                done.added += 1;
                w + 1
            }
        };
        for (w, table) in wanted.iter().enumerate().skip(next).map_while(|(w, wanted)| Some((w, wanted.table.as_ref()?))) {
            // Its words are set like the text around it.
            let (_, rpr) = template(w, last_old);
            let xml = table.xml(width, &rpr, track.as_mut(), &mut |para, cell| dressed(noted(para, &cell.notes, &mut comments), cell, &anchors));
            let pieces = with_pictures(xml, &wanted[w]);
            let into = match last {
                Some(block) => &mut out[block],
                None => &mut front,
            };
            made.push((last, into.len() + wanted[w].above.len()));
            into.extend(pieces);
            done.tables += 1;
        }
    }
    // What comes before every paragraph of the file stands before the first of them; in a file without any, before the page's properties at the end.
    let front_at = readable.first().copied().or_else(|| doc.blocks.iter().rposition(|block| matches!(block, Block::Other(xml) if xml.starts_with("<w:sectPr")))).unwrap_or(doc.blocks.len());
    let mut body = String::with_capacity(xml.len() + 1024);
    // Two tables that touch are one table to Word, and a document does not end in a table: an empty paragraph keeps
    // a table made here apart from the table before or after it and from the page's properties at the end.
    let mut before: Option<bool> = None;
    let mut put = |body: &mut String, piece: &str, here: bool| {
        if piece.is_empty() { return }
        let apart = if is_table(piece) { before.is_some_and(|was| was || here) } else { piece.starts_with("<w:sectPr") && before == Some(true) };
        if apart {
            body.push_str(&match track.as_mut() {
                Some(track) => format!("<w:p>{}</w:p>", marked("", &format!("<w:ins{}/>", track.attrs()))),
                None => "<w:p/>".to_string(),
            });
        }
        body.push_str(piece);
        before = is_table(piece).then_some(here);
    };
    for (n, pieces) in out.iter().enumerate() {
        if n == front_at { front.iter().enumerate().for_each(|(k, para)| put(&mut body, para, made.contains(&(None, k)))) }
        pieces.iter().enumerate().for_each(|(k, piece)| put(&mut body, piece, made.contains(&(Some(n), k))));
    }
    if front_at >= out.len() { front.iter().enumerate().for_each(|(k, para)| put(&mut body, para, made.contains(&(None, k)))) }
    if before == Some(true) { body.push_str("<w:p/>") }
    zip.set(&main, format!("{}{body}{}", doc.head, doc.tail).as_bytes());
    done.pictures = media.write(&mut zip, &main)?;

    if comments.count > 0 {
        // The names the document itself uses: a file in the strict form of the format has others.
        let strict = xml.contains("http://purl.oclc.org/ooxml/wordprocessingml/main");
        match comments_part {
            Some(part) => {
                let whole = match comments_xml.rfind("</w:comments>") {
                    Some(end) => format!("{}{}{}", &comments_xml[..end], comments.added, &comments_xml[end..]),
                    // A part with no comment yet is one empty element.
                    None => match comments_xml.rfind("/>") {
                        Some(end) => format!("{}>{}</w:comments>", &comments_xml[..end], comments.added),
                        None => bail!("读不懂这个 Word 文件的批注。"),
                    },
                };
                zip.set(&part, whole.as_bytes());
            }
            None => {
                let part = beside(&main, "comments.xml");
                let space = if strict { "http://purl.oclc.org/ooxml/wordprocessingml/main" } else { "http://schemas.openxmlformats.org/wordprocessingml/2006/main" };
                zip.set(&part, format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:comments xmlns:w=\"{space}\">{}</w:comments>", comments.added).as_bytes());
                let rels_part = rels_of(&main);
                let rels = zip.text(&rels_part)?;
                let kind = if strict { "http://purl.oclc.org/ooxml/officeDocument/relationships/comments" } else { "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" };
                let mut id = 1;
                while rels.contains(&format!("\"rIdNote{id}\"")) { id += 1 }
                let relationship = format!("<Relationship Id=\"rIdNote{id}\" Type=\"{kind}\" Target=\"comments.xml\"/>");
                let rels = match rels.rfind("</Relationships>") {
                    Some(end) => format!("{}{relationship}{}", &rels[..end], &rels[end..]),
                    None => format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{relationship}</Relationships>"),
                };
                zip.set(&rels_part, rels.as_bytes());
                let types = zip.text("[Content_Types].xml")?;
                if !types.contains(&format!("\"/{part}\"")) {
                    let end = types.rfind("</Types>").ok_or_else(|| anyhow!(NOT_DOCX))?;
                    let kind = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
                    zip.set("[Content_Types].xml", format!("{}<Override PartName=\"/{part}\" ContentType=\"{kind}\"/>{}", &types[..end], &types[end..]).as_bytes());
                }
            }
        }
    }
    done.comments = comments.count;
    if let Some((name, value)) = &options.property { keep_property(&mut zip, name, value)? }
    done.bytes = zip.write();
    Ok(done)
}

/// The most characters Word lets one custom property hold.
const PROPERTY_MOST: usize = 255;

/// Keep `value` with the document as custom properties (`docProps/custom.xml`) named `<name>_1`, `<name>_2`…,
/// each a piece of at most 255 characters: how an add-in keeps what one property is too short for (Zotero, a
/// document's preferences under `ZOTERO_PREF`). The file's own properties of those names go, so no piece of an
/// older value is left behind a shorter one; its other properties stay, numbered anew.
fn keep_property(zip: &mut Zip, name: &str, value: &str) -> Result<()> {
    const KIND: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
    let rels = zip.text("_rels/.rels")?;
    let named = relationships(&rels).into_iter().find(|(kind, _)| kind.ends_with("/custom-properties")).map(|(_, target)| target.trim_start_matches('/').to_string());
    let part = named.clone().unwrap_or_else(|| "docProps/custom.xml".into());
    let had = zip.text(&part)?;
    let root = had.find("<Properties").map_or("", |at| &had[at..]);
    let ours = |tag: &str| attr(tag, "name").is_some_and(|known| known.strip_prefix(name).and_then(|rest| rest.strip_prefix('_')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    let mut properties: Vec<String> = children(inside(root)).into_iter().filter(|(kind, xml)| *kind == "property" && !ours(open_tag(xml))).map(|(_, xml)| xml.to_string()).collect();
    let characters: Vec<char> = value.chars().collect();
    for (n, piece) in characters.chunks(PROPERTY_MOST).enumerate() {
        properties.push(format!("<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"0\" name=\"{}_{}\"><vt:lpwstr>{}</vt:lpwstr></property>", crate::manuscript::xml_escape(name), n + 1, crate::manuscript::xml_escape(&piece.iter().collect::<String>())));
    }
    // A property's number is its own in the part, from 2 on.
    let mut body = String::new();
    for (n, property) in properties.iter().enumerate() {
        let tag = open_tag(property);
        match tag.find(" pid=\"").map(|at| at + " pid=\"".len()) {
            Some(from) => body.push_str(&format!("{}{}{}", &tag[..from], n + 2, &tag[from + tag[from..].find('"').unwrap_or(0)..])),
            None => body.push_str(tag),
        }
        body.push_str(&property[tag.len()..]);
    }
    zip.set(&part, format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">{body}</Properties>").as_bytes());
    if named.is_none() {
        let mut id = 1;
        while rels.contains(&format!("\"rIdKept{id}\"")) { id += 1 }
        let relationship = format!("<Relationship Id=\"rIdKept{id}\" Type=\"{KIND}\" Target=\"{part}\"/>");
        let end = rels.rfind("</Relationships>").ok_or_else(|| anyhow!(NOT_DOCX))?;
        zip.set("_rels/.rels", format!("{}{relationship}{}", &rels[..end], &rels[end..]).as_bytes());
    }
    let types = zip.text("[Content_Types].xml")?;
    if !types.contains(&format!("\"/{part}\"")) {
        let end = types.rfind("</Types>").ok_or_else(|| anyhow!(NOT_DOCX))?;
        zip.set("[Content_Types].xml", format!("{}<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/>{}", &types[..end], &types[end..]).as_bytes());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

    /// A Word file with this body, and these comments when there are any.
    pub(crate) fn file(body: &str, comments: &str) -> Vec<u8> {
        let mut zip = Zip { entries: vec![] };
        let comment_type = if comments.is_empty() { "" } else { "<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>" };
        zip.set("[Content_Types].xml", format!("<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>{comment_type}</Types>").as_bytes());
        zip.set("_rels/.rels", b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>");
        let comment_rel = if comments.is_empty() { "" } else { "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>" };
        zip.set("word/_rels/document.xml.rels", format!("<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>{comment_rel}</Relationships>").as_bytes());
        zip.set("word/styles.xml", format!("<?xml version=\"1.0\"?><w:styles {W}><w:style w:type=\"paragraph\" w:styleId=\"1\"><w:name w:val=\"heading 1\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"Sub\"><w:name w:val=\"Sub\"/><w:basedOn w:val=\"1\"/><w:pPr><w:outlineLvl w:val=\"1\"/></w:pPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"a3\"><w:name w:val=\"Title\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"TOC1\"><w:name w:val=\"toc 1\"/></w:style></w:styles>").as_bytes());
        zip.set("word/document.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<w:document {W}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>").as_bytes());
        if !comments.is_empty() { zip.set("word/comments.xml", format!("<?xml version=\"1.0\"?><w:comments {W}>{comments}</w:comments>").as_bytes()) }
        zip.write()
    }

    /// A file with these footnotes and endnotes after the lines that part a page's notes from its text, as Word keeps them.
    pub(crate) fn with_notes(source: &[u8], footnotes: &str, endnotes: &str) -> Vec<u8> {
        let mut zip = Zip::read(source).unwrap();
        for (name, notes) in [("footnote", footnotes), ("endnote", endnotes)] {
            zip.set(&format!("word/{name}s.xml"), format!("<?xml version=\"1.0\"?><w:{name}s {W}><w:{name} w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:{name}><w:{name} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{name}>{notes}</w:{name}s>").as_bytes());
        }
        zip.write()
    }

    pub(crate) fn body_of(bytes: &[u8]) -> String {
        let xml = Zip::read(bytes).unwrap().text("word/document.xml").unwrap();
        let start = xml.find("<w:body>").unwrap() + 8;
        xml[start..xml.rfind("<w:sectPr>").unwrap()].to_string()
    }

    fn body(text: &str) -> Wanted {
        Wanted { text: text.into(), ..Default::default() }
    }

    fn texts(bytes: &[u8]) -> Vec<String> {
        read(bytes).unwrap().paragraphs.into_iter().map(|para| para.text).collect()
    }

    const BODY: &str = "<w:p><w:pPr><w:pStyle w:val=\"a3\"/></w:pPr><w:r><w:t>Roots &amp; shoots</w:t></w:r></w:p>\
<w:p><w:pPr><w:pStyle w:val=\"TOC1\"/></w:pPr><w:r><w:t>Introduction 1</w:t></w:r></w:p>\
<w:p><w:pPr><w:pStyle w:val=\"1\"/></w:pPr><w:r><w:t>Introduction</w:t></w:r></w:p>\
<w:p><w:pPr><w:ind w:firstLine=\"420\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Roots grow </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>down</w:t></w:r><w:r><w:t xml:space=\"preserve\"> into the </w:t></w:r><w:commentRangeStart w:id=\"4\"/><w:r><w:t>soil</w:t></w:r><w:commentRangeEnd w:id=\"4\"/><w:r><w:commentReference w:id=\"4\"/></w:r><w:r><w:t>.</w:t></w:r></w:p>\
<w:p/>\
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
<w:p><w:pPr><w:pStyle w:val=\"Sub\"/></w:pPr><w:r><w:t>Hairs</w:t></w:r></w:p>\
<w:p><w:r><w:t>Root hairs take up </w:t></w:r><w:ins w:id=\"9\" w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"><w:r><w:t>water</w:t></w:r></w:ins><w:del w:id=\"10\" w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"><w:r><w:delText>nothing</w:delText></w:r></w:del><w:r><w:tab/><w:t>(Fig. 1)</w:t><w:footnoteReference w:id=\"2\"/><w:t>.</w:t></w:r></w:p>";

    const COMMENT: &str = "<w:comment w:id=\"4\" w:author=\"Li Hua\" w:date=\"2026-01-02T03:04:05Z\" w:initials=\"L\"><w:p><w:r><w:annotationRef/></w:r><w:r><w:t>Which soil?</w:t></w:r></w:p><w:p><w:r><w:t>Say more.</w:t></w:r></w:p></w:comment>";

    #[test]
    fn an_archive_is_read_and_written_with_its_entries_as_they_were() {
        let mut zip = Zip { entries: vec![] };
        zip.set("a.xml", "<a>啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊</a>".as_bytes());
        zip.set("b", b"x");
        let bytes = zip.write();
        let read = Zip::read(&bytes).unwrap();
        assert_eq!(read.names().collect::<Vec<_>>(), ["a.xml", "b"]);
        assert_eq!(read.entries.iter().map(|entry| entry.method).collect::<Vec<_>>(), [8, 0], "what packing does not make smaller is stored");
        assert_eq!(read.text("a.xml").unwrap(), "<a>啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊啊</a>");
        assert_eq!(read.get("b").unwrap().unwrap(), b"x");
        assert_eq!(read.write(), bytes);
        assert!(Zip::read(b"not a zip at all, only words").is_err());
        assert!(Zip::read(&bytes[..bytes.len() - 30]).is_err());
        assert_eq!((beside("word/document.xml", "comments.xml"), beside("word/document.xml", "../custom/a.xml"), beside("word/document.xml", "/word/x.xml")), ("word/comments.xml".into(), "custom/a.xml".into(), "word/x.xml".into()));
        assert_eq!(rels_of("word/document.xml"), "word/_rels/document.xml.rels");
    }

    #[test]
    fn xml_is_taken_apart_as_written() {
        let xml = "<a x=\"1>2\" y='q'><b/>text &amp; more<c><c>in</c></c><!-- <d> --></a>";
        assert_eq!(children(inside(xml)), [("b", "<b/>"), ("", "text &amp; more"), ("c", "<c><c>in</c></c>"), ("", "<!-- <d> -->")]);
        assert_eq!((attr(open_tag(xml), "x").unwrap(), attr(open_tag(xml), "y").unwrap(), attr(open_tag(xml), "z")), ("1>2".into(), "q".into(), None));
        assert_eq!(unescape("a &lt; b &amp;&amp; &#x4e2d;&#25991; &unknown; &"), "a < b && 中文 &unknown; &");
        assert_eq!(without("<p><x a=\"1\"><y/></x><xy/><x/>t</p>", "x"), "<p><xy/>t</p>");
        assert_eq!(val_of("<w:pPr><w:pStyleX w:val=\"no\"/><w:pStyle w:val=\"Heading1\"/></w:pPr>", "w:pStyle").unwrap(), "Heading1");
    }

    #[test]
    fn a_file_is_read_into_paragraphs_headings_and_comments() {
        let read = read(&file(BODY, COMMENT)).unwrap();
        let shown: Vec<(&str, Option<u8>, bool)> = read.paragraphs.iter().map(|para| (para.text.as_str(), para.level, para.title)).collect();
        assert_eq!(shown, [("Roots & shoots", None, true), ("Introduction", Some(1), false), ("Roots grow down into the soil.", None, false), ("Hairs", Some(2), false), ("Root hairs take up water (Fig. 1).", None, false)]);
        assert_eq!(read.comments, [ReadComment { author: "Li Hua".into(), date: "2026-01-02T03:04:05Z".into(), body: "Which soil?\nSay more.".into(), paragraph: Some(2), quote: "soil".into() }]);
        assert_eq!((read.tables, read.pictures, read.tracked), (1, 0, true));
    }

    #[test]
    fn a_comment_over_several_paragraphs_is_about_the_first() {
        let body = "<w:p><w:r><w:t>One. </w:t></w:r><w:commentRangeStart w:id=\"0\"/><w:r><w:t>Two.</w:t></w:r></w:p><w:p><w:r><w:t>Three.</w:t></w:r><w:commentRangeEnd w:id=\"0\"/><w:r><w:commentReference w:id=\"0\"/></w:r></w:p><w:p><w:r><w:t>Four.</w:t></w:r><w:r><w:commentReference w:id=\"1\"/></w:r></w:p>";
        let comments = "<w:comment w:id=\"0\" w:author=\"A\"><w:p><w:r><w:t>both</w:t></w:r></w:p></w:comment><w:comment w:id=\"1\" w:author=\"A\"><w:p><w:r><w:t>here</w:t></w:r></w:p></w:comment><w:comment w:id=\"7\" w:author=\"A\"><w:p><w:r><w:t>nowhere</w:t></w:r></w:p></w:comment>";
        let read = read(&file(body, comments)).unwrap();
        assert_eq!(read.comments.iter().map(|c| (c.body.as_str(), c.paragraph, c.quote.as_str())).collect::<Vec<_>>(), [("both", Some(0), "Two."), ("here", Some(2), ""), ("nowhere", None, "")]);
    }

    #[test]
    fn nothing_changed_writes_the_document_as_it_was() {
        let source = file(BODY, COMMENT);
        let wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        assert_eq!(body_of(&done.bytes), body_of(&source));
        assert_eq!((done.kept, done.changed, done.added, done.removed, done.comments), (5, 0, 0, 0, 0));
        assert_eq!(Zip::read(&done.bytes).unwrap().text("word/comments.xml").unwrap(), Zip::read(&source).unwrap().text("word/comments.xml").unwrap());
    }

    #[test]
    fn a_changed_paragraph_keeps_the_runs_of_what_stayed() {
        let source = file(BODY, COMMENT);
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        wanted[2].text = "Roots grow steadily down into the wet soil.".into();
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        let out = body_of(&done.bytes);
        // The bold word is still bold and alone in its run; what came stands with the words before it; the comment's range is where it was.
        assert!(out.contains("<w:pPr><w:ind w:firstLine=\"420\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Roots grow steadily </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">down</w:t></w:r><w:r><w:t xml:space=\"preserve\"> into the wet </w:t></w:r><w:commentRangeStart w:id=\"4\"/><w:r><w:t xml:space=\"preserve\">soil</w:t></w:r><w:commentRangeEnd w:id=\"4\"/>"), "{out}");
        assert_eq!((done.kept, done.changed), (4, 1));
        assert_eq!(texts(&done.bytes)[2], "Roots grow steadily down into the wet soil.");
        // The table and the empty paragraph are where they were, and the other paragraphs as written.
        assert!(out.contains("<w:p/><w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:pPr><w:pStyle w:val=\"Sub\"/></w:pPr><w:r><w:t>Hairs</w:t></w:r></w:p>"));
    }

    /// A body with what a reader sees and the words alone do not say: a letter and a put-in symbol of the Symbol font,
    /// hidden words, a page break between two words, a paragraph in a content control, a table of contents in
    /// another, words struck by hand and a lowered number.
    pub(crate) fn seen_body() -> String {
        let symbol = "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\"/></w:rPr>";
        format!("<w:p><w:r><w:t xml:space=\"preserve\">dose of 5 </w:t></w:r><w:r>{symbol}<w:t>m</w:t></w:r><w:r><w:t xml:space=\"preserve\">g at 37 </w:t><w:sym w:font=\"Symbol\" w:char=\"F0B0\"/><w:t xml:space=\"preserve\">C, </w:t></w:r><w:r>{symbol}<w:t>\u{f061}</w:t></w:r><w:r><w:t>-tubulin</w:t></w:r></w:p>\
<w:p><w:r><w:t xml:space=\"preserve\">shown </w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t xml:space=\"preserve\">a hidden note </w:t></w:r><w:r><w:t>too</w:t><w:br w:type=\"page\"/><w:t>next</w:t></w:r></w:p>\
<w:sdt><w:sdtPr><w:alias w:val=\"Abstract\"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>In a control.</w:t></w:r></w:p></w:sdtContent></w:sdt>\
<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val=\"Table of Contents\"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Contents</w:t></w:r></w:p></w:sdtContent></w:sdt>\
<w:p><w:r><w:t xml:space=\"preserve\">n = </w:t></w:r><w:r><w:rPr><w:strike/></w:rPr><w:t>12</w:t></w:r><w:r><w:t>15 of H</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"subscript\"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t>O</w:t></w:r></w:p>")
    }

    #[test]
    fn a_file_is_read_as_its_reader_sees_it() {
        let written = seen_body();
        let source = file(&written, "");
        let seen = ["dose of 5 μg at 37 °C, α-tubulin", "shown too next", "In a control.", "n = 1215 of H2O"];
        assert_eq!(texts(&source), seen);
        let last = &read(&source).unwrap().paragraphs[3];
        assert_eq!((last.struck.first(), last.struck.len(), last.lowered.first(), last.lowered.len(), last.raised.is_empty()), (Some(&(4..6)), 1, Some(&(13..14)), 1, true));
        // The first reading is still there for a manuscript made by it: the letters as written, hidden words read, nothing of a symbol put in, a page break or a control's paragraph.
        {
            let _first = reading(1);
            assert_eq!(texts(&source), ["dose of 5 mg at 37 C, \u{f061}-tubulin", "shown a hidden note toonext", "n = 1215 of H2O"]);
        }
        assert_eq!(texts(&source), seen);
        // Written back with nothing changed, the body is the bytes it was.
        let mut wanted: Vec<Wanted> = seen.iter().map(|text| body(text)).collect();
        assert_eq!(body_of(&rewrite(&source, &wanted, &Options::default()).unwrap().bytes), written);
        // Changed: `m` stays the Symbol font's, the letter that comes for α is not set in that font (`b` would show β,
        // and `β` nothing), the hidden words stay where they were, and the control's paragraph is changed inside it.
        wanted[0].text = "dose of 5 μg at 37 °C, β-tubulin".into();
        wanted[1].text = "shown as well next".into();
        wanted[2].text = "Within a control.".into();
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        let out = body_of(&done.bytes);
        assert_eq!((done.kept, done.changed, texts(&done.bytes)), (1, 3, vec!["dose of 5 μg at 37 °C, β-tubulin".to_string(), "shown as well next".into(), "Within a control.".into(), "n = 1215 of H2O".into()]));
        let symbol = "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\"/></w:rPr>";
        assert!(out.contains(&format!("<w:r>{symbol}<w:t xml:space=\"preserve\">m</w:t></w:r>")) && out.contains("<w:sym w:font=\"Symbol\" w:char=\"F0B0\"/>"), "{out}");
        assert!(out.contains("<w:r><w:rPr></w:rPr><w:t xml:space=\"preserve\">β</w:t></w:r>") && !out.contains('\u{f061}'), "{out}");
        assert!(out.contains("<w:r><w:rPr><w:vanish/></w:rPr><w:t xml:space=\"preserve\">a hidden note </w:t></w:r>") && out.contains("<w:br w:type=\"page\"/>"), "{out}");
        assert!(out.contains("<w:sdtContent><w:p><w:r><w:t xml:space=\"preserve\">Within a control.</w:t></w:r></w:p></w:sdtContent></w:sdt>") && out.contains("<w:t>Contents</w:t>"), "{out}");
    }

    #[test]
    fn a_change_stops_where_the_words_are_set_otherwise() {
        // Italics, then a raised number with no space between: one word to the comparison.
        let (slanted, raised) = ("<w:r><w:rPr><w:i/></w:rPr><w:t>MYB28/29</w:t></w:r>", "<w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>");
        let source = file(&format!("<w:p><w:r><w:t xml:space=\"preserve\">The regulators </w:t></w:r>{slanted}<w:r>{raised}<w:t>72</w:t></w:r><w:r><w:t>; and m</w:t></w:r><w:r>{raised}<w:t>2</w:t></w:r><w:r><w:t>.</w:t></w:r></w:p>"), "");
        assert_eq!(read(&source).unwrap().paragraphs[0].raised, [23..25, 32..33]);
        let who = "w:author=\"Wisp\" w:date=\"2026-12-01T00:00:00Z\"";
        let track = Options { track: true, author: "Wisp".into(), date: "2026-12-01T00:00:00Z".into(), ..Default::default() };
        // The number gives way to a citation on the line: the name keeps its run, and only the number is struck.
        let cited = Wanted { text: "The regulators MYB28/29 (72); and m2.".into(), level: std::iter::once(23..28).collect(), ..Default::default() };
        let out = body_of(&rewrite(&source, std::slice::from_ref(&cited), &track).unwrap().bytes);
        assert!(out.contains(&format!("<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">MYB28/29</w:t></w:r><w:del w:id=\"1\" {who}><w:r>{raised}<w:delText xml:space=\"preserve\">72</w:delText></w:r></w:del><w:ins w:id=\"2\" {who}><w:r><w:rPr></w:rPr><w:t xml:space=\"preserve\"> (72)</w:t></w:r></w:ins><w:r><w:t xml:space=\"preserve\">; and m</w:t></w:r>")), "{out}");
        // A raised word changed is still raised, and the letter before it is not.
        let squared = Wanted { text: "The regulators MYB28/2972; and m3.".into(), ..Default::default() };
        let out = body_of(&rewrite(&source, &[squared], &Options::default()).unwrap().bytes);
        assert!(out.contains(&format!("<w:r><w:t xml:space=\"preserve\">; and m</w:t></w:r><w:r>{raised}<w:t xml:space=\"preserve\">3</w:t></w:r>")), "{out}");
        // Words that end as the old ones did keep that end's run too.
        let named = Wanted { text: "The regulators MYB2972; and m2.".into(), ..Default::default() };
        let out = body_of(&rewrite(&source, &[named], &Options::default()).unwrap().bytes);
        assert!(out.contains(&format!("<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">MYB29</w:t></w:r><w:r>{raised}<w:t xml:space=\"preserve\">72</w:t></w:r>")), "{out}");
    }

    #[test]
    fn a_change_around_a_footnote_a_tab_and_anothers_revisions_keeps_them() {
        let source = file(BODY, COMMENT);
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        wanted[4].text = "Fine root hairs take up water and salts (Fig. 1).".into();
        let out = body_of(&rewrite(&source, &wanted, &Options::default()).unwrap().bytes);
        assert!(out.contains("<w:r><w:t xml:space=\"preserve\">Fine root hairs take up </w:t></w:r><w:ins w:id=\"9\" w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"><w:r><w:t xml:space=\"preserve\">water and salts</w:t></w:r></w:ins><w:del w:id=\"10\" w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"><w:r><w:delText>nothing</w:delText></w:r></w:del><w:r><w:tab/><w:t xml:space=\"preserve\">(Fig. 1)</w:t><w:footnoteReference w:id=\"2\"/><w:t xml:space=\"preserve\">.</w:t></w:r></w:p>"), "{out}");
    }

    #[test]
    fn tracked_changes_strike_what_went_and_mark_what_came() {
        let source = file(BODY, COMMENT);
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        wanted[2].text = "Roots grow down into the wet ground.".into();
        wanted.remove(3);
        wanted.push(body("A new paragraph."));
        let options = Options { track: true, author: "Xu & Co".into(), date: "2026-11-12T00:00:00Z".into(), ..Default::default() };
        let done = rewrite(&source, &wanted, &options).unwrap();
        let out = body_of(&done.bytes);
        let who = "w:author=\"Xu &amp; Co\" w:date=\"2026-11-12T00:00:00Z\"";
        // Numbers go on from the largest the file has (10).
        assert!(out.contains(&format!("<w:r><w:t xml:space=\"preserve\"> into the </w:t></w:r><w:commentRangeStart w:id=\"4\"/><w:del w:id=\"11\" {who}><w:r><w:delText xml:space=\"preserve\">soil</w:delText></w:r></w:del><w:ins w:id=\"12\" {who}><w:r><w:t xml:space=\"preserve\">wet ground</w:t></w:r></w:ins><w:commentRangeEnd w:id=\"4\"/>")), "{out}");
        // The heading taken out is struck with its mark; the new paragraph is marked as put in, set like the body text before it.
        assert!(out.contains(&format!("<w:p><w:pPr><w:pStyle w:val=\"Sub\"/><w:rPr><w:del w:id=\"13\" {who}/></w:rPr></w:pPr><w:del w:id=\"14\" {who}><w:r><w:delText xml:space=\"preserve\">Hairs</w:delText></w:r></w:del></w:p>")), "{out}");
        assert!(out.ends_with(&format!("<w:p><w:pPr><w:rPr><w:ins w:id=\"15\" {who}/></w:rPr></w:pPr><w:ins w:id=\"16\" {who}><w:r><w:t xml:space=\"preserve\">A new paragraph.</w:t></w:r></w:ins></w:p>")), "{out}");
        assert_eq!((done.kept, done.changed, done.added, done.removed), (3, 1, 1, 1));
        // Read as if the changes were accepted, the file says what was wanted.
        assert_eq!(texts(&done.bytes), wanted.iter().map(|w| w.text.clone()).collect::<Vec<_>>());
    }

    /// Li's revisions not accepted yet: in the second paragraph `water` put in and `nothing` taken out, the third put
    /// in whole, the fourth taken out whole; the first and the last untouched.
    const LI: &str = "w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"";

    fn with_revisions() -> Vec<u8> {
        file(&format!("<w:p><w:r><w:t>Nobody touched this one.</w:t></w:r></w:p>\
<w:p><w:r><w:t xml:space=\"preserve\">Roots take up </w:t></w:r><w:ins w:id=\"9\" {LI}><w:r><w:t>water</w:t></w:r></w:ins><w:del w:id=\"10\" {LI}><w:r><w:delText>nothing</w:delText></w:r></w:del><w:r><w:t xml:space=\"preserve\"> from the soil.</w:t></w:r></w:p>\
<w:p><w:pPr><w:rPr><w:ins w:id=\"11\" {LI}/></w:rPr></w:pPr><w:ins w:id=\"12\" {LI}><w:r><w:t>A paragraph Li added.</w:t></w:r></w:ins></w:p>\
<w:p><w:pPr><w:rPr><w:del w:id=\"13\" {LI}/></w:rPr></w:pPr><w:del w:id=\"14\" {LI}><w:r><w:delText>A paragraph Li took out.</w:delText></w:r></w:del></w:p>\
<w:p><w:r><w:t>Last one.</w:t></w:r></w:p>"), "")
    }

    const BEFORE: [&str; 4] = ["Nobody touched this one.", "Roots take up nothing from the soil.", "A paragraph Li took out.", "Last one."];
    const AFTER: [&str; 4] = ["Nobody touched this one.", "Roots take up water from the soil.", "A paragraph Li added.", "Last one."];

    #[test]
    fn a_file_is_read_as_it_said_before_its_revisions() {
        let source = with_revisions();
        assert_eq!(texts(&source), AFTER);
        assert_eq!(texts(&rejected(&source).unwrap()), BEFORE);
        // A file without revisions is what it was.
        let plain = file(BODY.split("<w:p><w:r><w:t>Root hairs").next().unwrap(), "");
        assert_eq!(rejected(&plain).unwrap(), plain);
    }

    #[test]
    fn revisions_nobody_decided_come_back_as_the_file_has_them() {
        let source = with_revisions();
        let (before, after): (Vec<Wanted>, Vec<Wanted>) = (BEFORE.iter().map(|text| body(text)).collect(), AFTER.iter().map(|text| body(text)).collect());
        let options = Options { track: true, author: "Xu".into(), date: "2026-11-29T00:00:00Z".into(), ..Default::default() };
        let done = revised(&source, &before, &after, &options).unwrap();
        assert_eq!(body_of(&done.bytes), body_of(&source));
        assert_eq!((done.changed, done.added, done.removed), (0, 0, 0));
    }

    #[test]
    fn revisions_decided_in_the_window_are_settled_and_the_rest_tracked() {
        let source = with_revisions();
        // Li's change rejected, the paragraph Li added accepted, the one Li took out kept: the baseline moved so, and
        // since then the last paragraph was changed.
        let before: Vec<Wanted> = ["Nobody touched this one.", "Roots take up nothing from the soil.", "A paragraph Li added.", "A paragraph Li took out.", "Last one."].iter().map(|text| body(text)).collect();
        let after: Vec<Wanted> = ["Nobody touched this one.", "Roots take up nothing from the soil.", "A paragraph Li added.", "A paragraph Li took out.", "The last one."].iter().map(|text| body(text)).collect();
        let options = Options { track: true, author: "Xu".into(), date: "2026-11-29T00:00:00Z".into(), ..Default::default() };
        let done = revised(&source, &before, &after, &options).unwrap();
        let out = body_of(&done.bytes);
        // Nothing of Li's is waiting any more; the change since is Xu's.
        assert!(!out.contains("w:author=\"Li\""), "{out}");
        assert!(out.contains("<w:ins w:id=") && out.contains("w:author=\"Xu\""), "{out}");
        assert!(out.starts_with("<w:p><w:r><w:t>Nobody touched this one.</w:t></w:r></w:p>"), "{out}");
        // Accepted, the file says the text; rejected, the baseline.
        assert_eq!(texts(&done.bytes), after.iter().map(|w| w.text.clone()).collect::<Vec<_>>());
        assert_eq!(texts(&rejected(&done.bytes).unwrap()), before.iter().map(|w| w.text.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_change_over_anothers_revisions_leaves_them_theirs() {
        let source = with_revisions();
        let before: Vec<Wanted> = BEFORE.iter().map(|text| body(text)).collect();
        let mut after: Vec<Wanted> = AFTER.iter().map(|text| body(text)).collect();
        after[1].text = "Roots take up water from the wet soil.".into();
        let options = Options { track: true, author: "Xu".into(), date: "2026-11-29T00:00:00Z".into(), ..Default::default() };
        let done = revised(&source, &before, &after, &options).unwrap();
        let out = body_of(&done.bytes);
        assert!(out.contains(&format!("<w:ins w:id=\"9\" {LI}>")) && out.contains(&format!("<w:del w:id=\"10\" {LI}>")), "{out}");
        assert!(out.contains("w:author=\"Xu\""), "{out}");
        assert_eq!(texts(&done.bytes), after.iter().map(|w| w.text.clone()).collect::<Vec<_>>());
        assert_eq!(texts(&rejected(&done.bytes).unwrap()), BEFORE);
    }

    #[test]
    fn a_citation_is_a_field_that_jumps_to_its_entry_also_in_a_file_written_again() {
        // The file already has a bookmark of an earlier export and a mark numbered 7; the citation comes as a tracked change.
        let source = file("<w:p><w:bookmarkStart w:id=\"7\" w:name=\"_WPREF_3\"/><w:r><w:rPr><w:sz w:val=\"21\"/></w:rPr><w:t>Roots differ.</w:t></w:r><w:bookmarkEnd w:id=\"7\"/></w:p>", "");
        let text = "Roots differ [1].";
        let cited = Wanted { text: text.into(), links: vec![Link { range: 14..15, to: "P1".into() }, Link { range: 0..5, to: "nothing".into() }], looks: vec![(14..15, Look { sup: true, ..Default::default() })], ..Default::default() };
        let entry = Wanted { text: "[1] Zhang, W. Atlas. Cell.".into(), anchor: Some("P1".into()), looks: vec![(21..25, Look { italic: true, ..Default::default() })], ..Default::default() };
        let options = Options { track: true, author: "Xu".into(), date: "2026-11-12T00:00:00Z".into(), ..Default::default() };
        let done = rewrite(&source, &[cited.clone(), entry.clone()], &options).unwrap();
        if let Ok(path) = std::env::var("DOCX_DUMP") { std::fs::write(path, &done.bytes).unwrap() }
        let out = body_of(&done.bytes);
        let who = "w:author=\"Xu\" w:date=\"2026-11-12T00:00:00Z\"";
        let field = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> HYPERLINK \\l \"_WPREF_4\" </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
        // The field stands inside the insertion, around the number alone, which is raised and keeps the run's size; a link to nothing is left out.
        assert!(out.contains(&format!("<w:ins w:id=\"9\" {who}><w:r><w:rPr><w:sz w:val=\"21\"/></w:rPr><w:t xml:space=\"preserve\"> [</w:t></w:r>{field}<w:r><w:rPr><w:sz w:val=\"21\"/><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:rPr><w:sz w:val=\"21\"/></w:rPr><w:t xml:space=\"preserve\">]</w:t></w:r></w:ins>")), "{out}");
        assert_eq!(out.matches("HYPERLINK").count(), 1);
        // The bookmark has a number and a name the file had not got, and the entry's journal is in italics before its size.
        assert!(out.contains("<w:bookmarkStart w:id=\"8\" w:name=\"_WPREF_4\"/>") && out.contains("<w:bookmarkEnd w:id=\"8\"/></w:p>"), "{out}");
        assert!(out.contains("<w:rPr><w:i/><w:sz w:val=\"21\"/></w:rPr><w:t xml:space=\"preserve\">Cell</w:t>"), "{out}");
        assert_eq!(texts(&done.bytes), [text, "[1] Zhang, W. Atlas. Cell."]);
        // Written again from what was written: a paragraph that says the same is not given a second field.
        let plain = rewrite(&source, &[body("Roots differ."), entry], &Options::default()).unwrap();
        assert!(!body_of(&plain.bytes).contains("fldChar"));
    }

    #[test]
    fn a_comment_on_a_tracked_insertion_stays_outside_it() {
        // A sentence added after one that stays, with a comment on the paragraph as it now reads (what a change by the assistant leaves).
        let source = file("<w:p><w:r><w:t>Roots grow down into the soil.</w:t></w:r></w:p><w:p><w:r><w:t>Hairs take up water.</w:t></w:r></w:p>", "");
        let text = "Roots grow down into the soil. They branch where water is.";
        let note = |range: std::ops::Range<usize>| Note { range, author: "助手".into(), date: "2026-11-12T00:00:00Z".into(), body: "补了一句".into() };
        let wanted = vec![Wanted { text: text.into(), notes: vec![note(0..text.len())], ..Default::default() }, body("Hairs take up water.")];
        let options = Options { track: true, author: "Xu".into(), date: "2026-11-12T00:00:00Z".into(), ..Default::default() };
        let done = rewrite(&source, &wanted, &options).unwrap();
        if let Ok(path) = std::env::var("DOCX_DUMP") { std::fs::write(path, &done.bytes).unwrap() }
        let out = body_of(&done.bytes);
        let who = "w:author=\"Xu\" w:date=\"2026-11-12T00:00:00Z\"";
        // The insertion holds the new sentence and nothing else: where the comment ends and its mark stand after it.
        assert_eq!(out, format!("<w:p><w:commentRangeStart w:id=\"1\"/><w:r><w:t xml:space=\"preserve\">Roots grow down into the soil.</w:t></w:r><w:ins w:id=\"1\" {who}><w:r><w:t xml:space=\"preserve\"> They branch where water is.</w:t></w:r></w:ins><w:commentRangeEnd w:id=\"1\"/><w:r><w:commentReference w:id=\"1\"/></w:r></w:p><w:p><w:r><w:t>Hairs take up water.</w:t></w:r></w:p>"));
        assert_eq!(texts(&done.bytes), [text, "Hairs take up water."]);
        // A comment that starts or ends inside the insertion covers all of it instead: a range mark never stands inside a revision.
        let inside = text.find("branch").unwrap();
        for range in [inside..text.len(), 6..inside + 6, inside..inside + 6] {
            let wanted = vec![Wanted { text: text.into(), notes: vec![note(range.clone())], ..Default::default() }, body("Hairs take up water.")];
            let out = body_of(&rewrite(&source, &wanted, &options).unwrap().bytes);
            let ins = &out[out.find("<w:ins").unwrap()..out.find("</w:ins>").unwrap()];
            assert!(!ins.contains("comment"), "{range:?}: {out}");
            assert!(out.contains("<w:commentRangeStart w:id=\"1\"/>") && out.contains("<w:commentRangeEnd w:id=\"1\"/><w:r><w:commentReference w:id=\"1\"/></w:r>"), "{range:?}: {out}");
            assert!(out.find("<w:commentRangeStart").unwrap() < out.find("<w:commentRangeEnd").unwrap(), "{range:?}: {out}");
        }
    }

    #[test]
    fn paragraphs_are_put_in_and_taken_out_where_they_belong() {
        let source = file(BODY, "");
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        wanted[0].role = Role::Title;
        wanted[1].role = Role::Heading;
        wanted[3].role = Role::Heading;
        wanted.remove(2);
        wanted.insert(2, body("Shoots grow up."));
        wanted.insert(3, body("Leaves follow the light."));
        wanted.insert(0, body("A line before all."));
        wanted.push(Wanted { text: "Outlook".into(), role: Role::Heading, ..Default::default() });
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        assert_eq!(texts(&done.bytes), wanted.iter().map(|w| w.text.clone()).collect::<Vec<_>>());
        let out = body_of(&done.bytes);
        assert!(out.starts_with("<w:p><w:pPr><w:ind w:firstLine=\"420\"/></w:pPr><w:r><w:t xml:space=\"preserve\">A line before all.</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val=\"a3\"/>"), "{out}");
        // One paragraph went and two came: the old one is gone, the new ones are set like body text, before the table that followed.
        assert!(out.contains("<w:p><w:pPr><w:ind w:firstLine=\"420\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Shoots grow up.</w:t></w:r></w:p><w:p><w:pPr><w:ind w:firstLine=\"420\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Leaves follow the light.</w:t></w:r></w:p><w:p/><w:tbl>"), "{out}");
        // A new heading is set like the heading before it.
        assert!(out.ends_with("<w:p><w:pPr><w:pStyle w:val=\"Sub\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Outlook</w:t></w:r></w:p>"), "{out}");
        assert_eq!((done.kept, done.changed, done.added, done.removed), (4, 0, 4, 1));
    }

    #[test]
    fn a_table_is_put_in_after_the_paragraph_before_it_and_matched_with_none() {
        let source = file(BODY, "");
        let cell = |text: &str| vec![body(text)];
        let table = |name: &str| Wanted { table: Some(Table { aligns: vec![Align::Left, Align::Right], rows: vec![vec![cell(name), cell("n")], vec![cell("Roots grow down into the soil."), vec![]]] }), ..Default::default() };
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        // One before every paragraph, two after the paragraph the file's own table follows, one at the end.
        wanted.insert(3, table("second"));
        wanted.insert(3, table("first"));
        wanted.insert(0, table("front"));
        wanted.push(table("last"));
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        // A cell that says what a paragraph says is not that paragraph: every one of the file's stays as it was.
        assert_eq!((done.kept, done.changed, done.added, done.removed, done.tables), (5, 0, 0, 0, 4));
        assert_eq!(texts(&done.bytes), texts(&source));
        let out = body_of(&done.bytes);
        let made = |name: &str| format!("<w:tbl><w:tblPr><w:tblW w:w=\"9026\" w:type=\"dxa\"/>{}", &out[out.find("<w:tblBorders>").unwrap()..out.find(name).unwrap() + name.len()]);
        assert!(out.starts_with(&made("front")) && out.contains("</w:tbl><w:p><w:pPr><w:pStyle w:val=\"a3\"/>"), "{out}");
        // Two made here that touch are kept apart by an empty paragraph; the file's own empty paragraph already keeps its table
        // apart, and the table at the document's end has a paragraph after it.
        assert!(out.contains("<w:t>.</w:t></w:r></w:p><w:tbl><w:tblPr>") && out.contains("</w:tbl><w:p/><w:tbl><w:tblPr>") && out.contains("</w:tbl><w:p/><w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t>") && out.ends_with("</w:tbl><w:p/>"), "{out}");
        assert_eq!((out.matches("<w:tbl>").count(), out.matches("<w:p/>").count()), (5, 3));
        // The second column is set to the right, and a cell without words holds an empty paragraph.
        assert!(out.contains("<w:jc w:val=\"right\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">n</w:t></w:r></w:p></w:tc></w:tr>") && out.contains("<w:jc w:val=\"right\"/></w:pPr></w:p></w:tc></w:tr></w:tbl>"), "{out}");
        // A page of its own size gives the table its width.
        let narrow = String::from_utf8(Zip::read(&source).unwrap().get("word/document.xml").unwrap().unwrap()).unwrap().replace("<w:pgSz w:w=\"11906\" w:h=\"16838\"/>", "<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1800\" w:bottom=\"1440\" w:left=\"1800\"/>");
        assert_eq!((text_width(&narrow), text_width("<w:body/>")), (8306, TEXT_WIDTH));
    }

    #[test]
    fn comments_are_put_on_their_words_beside_those_of_the_file() {
        let source = file(BODY, COMMENT);
        let mut wanted: Vec<Wanted> = texts(&source).iter().map(|text| body(text)).collect();
        let note = |range: Range<usize>, body: &str| Note { range, author: "助手".into(), date: "2026-11-12T00:00:00Z".into(), body: body.into() };
        wanted[2].notes = vec![note(6..15, "为什么是 down？\n第二行 <b>")];
        wanted[1].notes = vec![note(0..0, "whole")];
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        let read = read(&done.bytes).unwrap();
        let shown: Vec<(&str, &str, Option<usize>, &str)> = read.comments.iter().map(|c| (c.author.as_str(), c.body.as_str(), c.paragraph, c.quote.as_str())).collect();
        assert_eq!(shown, [("Li Hua", "Which soil?\nSay more.", Some(2), "soil"), ("助手", "whole", Some(1), "Introduction"), ("助手", "为什么是 down？\n第二行 <b>", Some(2), "grow down")]);
        let out = body_of(&done.bytes);
        // The range cuts the runs it starts and ends in; each half keeps its formatting.
        assert!(out.contains("<w:r><w:t xml:space=\"preserve\">Roots </w:t></w:r><w:commentRangeStart w:id=\"6\"/><w:r><w:t xml:space=\"preserve\">grow </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">down</w:t></w:r><w:commentRangeEnd w:id=\"6\"/><w:r><w:commentReference w:id=\"6\"/></w:r><w:r><w:t xml:space=\"preserve\"> into the </w:t></w:r>"), "{out}");
        assert_eq!(done.comments, 2);
        // A file without comments gets the part, its relationship and its type.
        let plain = file(BODY, "");
        let done = rewrite(&plain, &wanted, &Options::default()).unwrap();
        let zip = Zip::read(&done.bytes).unwrap();
        assert!(zip.text("word/comments.xml").unwrap().contains("<w:comment w:id=\"5\" w:author=\"助手\" w:date=\"2026-11-12T00:00:00Z\" w:initials=\"助\"><w:p><w:r><w:t xml:space=\"preserve\">whole</w:t></w:r></w:p></w:comment>"));
        assert!(zip.text("word/_rels/document.xml.rels").unwrap().contains("Id=\"rIdNote1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\""));
        assert!(zip.text("[Content_Types].xml").unwrap().contains("<Override PartName=\"/word/comments.xml\""));
        assert_eq!(super::read(&done.bytes).unwrap().comments.len(), 2);
    }

    #[test]
    fn changes_are_found_word_by_word() {
        let op = |at: usize, del: usize, ins: &str| Op { at, del, ins: ins.into() };
        assert_eq!(ops("same", "same"), []);
        assert_eq!(ops("Roots grow down.", "Roots grow steadily down."), [op(11, 0, "steadily ")]);
        assert_eq!(ops("细胞图谱数据", "单细胞图谱的数据"), [op(0, 0, "单"), op(12, 0, "的")]);
        assert_eq!(ops("a cell wall", "a wall"), [op(2, 5, "")]);
        // A short word that both happen to have between two changes is not kept apart.
        assert_eq!(ops("We saw big roots of old plants here.", "We saw small leaves of young trees here."), [op(7, 23, "small leaves of young trees")]);
        assert_eq!(ops("", "new"), [op(0, 0, "new")]);
        assert_eq!(ops("old", ""), [op(0, 3, "")]);
    }

    #[test]
    fn paragraphs_are_matched_by_what_they_say() {
        use Step::*;
        assert_eq!(align(&["a", "b", "c"], &["a", "b", "c"]), [Same(0, 0), Same(1, 1), Same(2, 2)]);
        // One changed in place, one taken out, one put in elsewhere.
        assert_eq!(align(&["title", "roots grow down into the soil", "gone", "end"], &["title", "roots grow deep down into the soil", "end", "new"]), [Same(0, 0), Changed(1, 1), Removed(2), Same(3, 2), Added(3)]);
        // As many came as went: each stands for the one in its place, alike or not.
        assert_eq!(align(&["a", "x", "y", "b"], &["a", "完全不同", "another", "b"]), [Same(0, 0), Changed(1, 1), Changed(2, 2), Same(3, 3)]);
        // A paragraph cut in two: the half more like it is the paragraph changed, the other is new.
        assert_eq!(align(&["a", "roots grow down into the soil and take up water from it", "b"], &["a", "roots grow down into the soil", "and take up water", "b"]), [Same(0, 0), Changed(1, 1), Added(2), Same(2, 3)]);
        assert_eq!(align(&[], &["a"]), [Added(0)]);
        assert_eq!(align(&["a"], &[]), [Removed(0)]);
        assert!(likeness("单细胞时空组学", "单细胞时空组学如何") > 0.8 && likeness("abc", "xyz") == 0.);
    }

    #[test]
    fn a_paragraph_that_holds_more_than_text_stays_when_its_text_goes() {
        let body = "<w:p><w:r><w:t>Keep.</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:type w:val=\"continuous\"/></w:sectPr></w:pPr><w:r><w:t>Goes, its section break stays.</w:t></w:r></w:p><w:p><w:r><w:t>Plain, goes.</w:t></w:r></w:p>";
        let done = rewrite(&file(body, ""), &[super::tests::body("Keep.")], &Options::default()).unwrap();
        assert_eq!(body_of(&done.bytes), "<w:p><w:r><w:t>Keep.</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:type w:val=\"continuous\"/></w:sectPr></w:pPr></w:p>");
        // An empty file takes the text before its page properties.
        let done = rewrite(&file("", ""), &[super::tests::body("First words.")], &Options::default()).unwrap();
        assert_eq!(body_of(&done.bytes), "<w:p><w:r><w:t xml:space=\"preserve\">First words.</w:t></w:r></w:p>");
    }

    /// A field as Word writes one: its code over two runs, then what it shows.
    pub(crate) fn field(code: &str, shown: &str) -> String {
        let (a, b) = code.split_at(code.floor_char_boundary(code.len() / 2));
        format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\">{}</w:instrText></w:r><w:r><w:instrText xml:space=\"preserve\">{}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{shown}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>", escape(a), escape(b))
    }

    #[test]
    fn fields_are_read_with_what_they_show_and_taken_out_whole() {
        let cited = field(" ADDIN ZOTERO_ITEM CSL_CITATION {\"a\": \"<1 & 2>\"} ", "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>1,2</w:t></w:r>");
        // EndNote keeps its data in a field of its own inside the code.
        let nested = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN EN.CITE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"begin\"><w:fldData>AAAA</w:fldData></w:fldChar></w:r><w:r><w:instrText> ADDIN EN.CITE.DATA </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>(Li, 2020)</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
        let list = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN ZOTERO_BIBL </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1. First.</w:t></w:r></w:p><w:p><w:r><w:t>2. Second.</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>";
        let source = file(&format!("<w:p><w:r><w:t xml:space=\"preserve\"> Roots grow</w:t></w:r>{cited}<w:r><w:t xml:space=\"preserve\"> down </w:t></w:r>{nested}<w:r><w:t>.</w:t></w:r></w:p><w:p><w:r><w:t>Untouched.</w:t></w:r></w:p>{list}"), "");
        let found = marks(&source).unwrap();
        assert_eq!(texts(&source)[0], "Roots grow1,2 down (Li, 2020).");
        assert_eq!(found.fields.iter().map(|field| field.code.trim()).collect::<Vec<_>>(), ["ADDIN ZOTERO_ITEM CSL_CITATION {\"a\": \"<1 & 2>\"}", "ADDIN EN.CITE", "ADDIN EN.CITE.DATA", "ADDIN ZOTERO_BIBL"]);
        assert_eq!(found.fields.iter().map(|field| (field.from, field.start, field.to, field.end)).collect::<Vec<_>>(), [(0, 10, 0, 13), (0, 19, 0, 29), (0, 19, 0, 19), (2, 0, 3, 10)]);
        assert_eq!(found.raised.iter().map(|ranges| ranges.iter().map(|range| (range.start, range.end)).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec![(10, 13)], vec![], vec![], vec![]]);
        // Taken out: the words stay, the data inside goes with its field, the others are as they were.
        let plain = unfielded(&source, &[1]).unwrap();
        assert_eq!(texts(&plain), texts(&source));
        assert_eq!(marks(&plain).unwrap().fields.iter().map(|field| field.code.trim().to_string()).collect::<Vec<_>>(), ["ADDIN ZOTERO_ITEM CSL_CITATION {\"a\": \"<1 & 2>\"}", "ADDIN ZOTERO_BIBL"]);
        assert!(body_of(&plain).contains("<w:p><w:r><w:t>Untouched.</w:t></w:r></w:p>") && !body_of(&plain).contains("EN.CITE"));
        let bare = unfielded(&source, &[0, 3]).unwrap();
        assert_eq!(body_of(&bare).matches("<w:fldChar ").count(), 5);
        assert!(!body_of(&bare).contains("ZOTERO") && body_of(&bare).contains("<w:p><w:r><w:t xml:space=\"preserve\">2. Second.</w:t></w:r></w:p>"));
        assert_eq!(unfielded(&source, &[]).unwrap(), source);
    }

    #[test]
    fn fields_in_tables_and_notes_are_read_where_they_stand_and_written_anew() {
        let run = |text: &str| format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
        let para = |text: &str| format!("<w:p>{}</w:p>", run(text));
        let raised = "<w:r><w:rPr><w:b/><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>2</w:t></w:r>";
        // A table with a note referred to in its first cell; in its second two fields in one paragraph, then a table of its own.
        let first = "<w:tc><w:tcPr><w:tcW w:w=\"4153\" w:type=\"dxa\"/></w:tcPr><w:p w:rsidR=\"00A1\"><w:r><w:t>Cell</w:t></w:r><w:r><w:endnoteReference w:id=\"1\"/></w:r></w:p></w:tc>";
        let inner = format!("<w:tbl><w:tr><w:tc><w:p>{}</w:p></w:tc></w:tr></w:tbl>", field(" ADDIN ZOTERO_ITEM C ", &run("[3]")));
        let table = format!("<w:tbl><w:tblPr/><w:tr>{first}<w:tc><w:p w:rsidR=\"00B2\">{}{}{}{}</w:p>{inner}<w:p/></w:tc></w:tr></w:tbl>", run("Cited "), field(" ADDIN ZOTERO_ITEM A ", &run("(A, 2020)")), run(" and"), field(" ADDIN ZOTERO_ITEM B ", raised));
        let noted = format!("<w:p>{}<w:r><w:footnoteReference w:id=\"2\"/></w:r>{}</w:p>", run(" Noted"), run(" here."));
        let body = format!("{}{noted}{table}{}", para("Before."), para("After."));
        // A footnote whose field keeps its data in a field inside it, as EndNote's long ones do; an endnote whose field runs over two paragraphs.
        let long = format!("<w:r><w:fldChar w:fldCharType=\"begin\"><w:fldData xml:space=\"preserve\">QUJD</w:fldData></w:fldChar></w:r><w:r><w:instrText> ADDIN EN.CITE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"begin\"><w:fldData>QUJD</w:fldData></w:fldChar></w:r><w:r><w:instrText> ADDIN EN.CITE.DATA </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>", "<w:r><w:rPr><w:noProof/></w:rPr><w:t>(D, 2021)</w:t></w:r>");
        let footnote = format!("<w:footnote w:id=\"2\"><w:p><w:pPr><w:pStyle w:val=\"a5\"/></w:pPr><w:r><w:footnoteRef/></w:r>{}{long}{}</w:p></w:footnote>", run(" See "), run("."));
        let endnote = "<w:endnote w:id=\"1\"><w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN ZOTERO_ITEM E </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>(E,</w:t></w:r></w:p><w:p><w:r><w:t>2022)</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p></w:endnote>";
        let source = with_notes(&file(&body, ""), &footnote, endnote);
        let found = asides(&source).unwrap();
        // In the order of the document: the footnote where it is referred to, the endnote where the table's first cell refers to it, then the cells.
        assert_eq!(found.fields.iter().map(|aside| (aside.code.trim(), aside.place, aside.text.get(aside.start..aside.end).unwrap_or("?"), (aside.paragraph, aside.at), aside.whole, aside.raised, aside.inner)).collect::<Vec<_>>(), [
            ("ADDIN EN.CITE", "footnote", "(D, 2021)", (1, 5), true, false, false),
            ("ADDIN EN.CITE.DATA", "footnote", "", (1, 5), false, false, true),
            ("ADDIN ZOTERO_ITEM E", "endnote", "", (2, 0), false, false, false),
            ("ADDIN ZOTERO_ITEM A", "table", "(A, 2020)", (2, 0), true, false, false),
            ("ADDIN ZOTERO_ITEM B", "table", "2", (2, 0), true, true, false),
            ("ADDIN ZOTERO_ITEM C", "table", "[3]", (2, 0), true, false, false),
        ]);
        assert_eq!((found.notes, found.fields[0].data.as_str(), found.fields[0].text.as_str(), found.fields[3].text.as_str()), (2, "QUJD", " See (D, 2021).", "Cited (A, 2020) and2"));
        assert!(found.fields[3].within == found.fields[4].within && found.fields[4].within != found.fields[5].within);
        // The body's own fields are as they were read before: none of these is among them.
        assert!(marks(&source).unwrap().fields.is_empty());

        let sup = Look { sup: true, ..Default::default() };
        let anew = [
            Anew { field: 0, range: 5..14, text: "(D 2021)".into(), looks: vec![(1..2, Look { italic: true, ..Default::default() })], level: false },
            // Not whole, no such field, and words that are not in its paragraph: left as they are.
            Anew { field: 2, range: 0..3, text: "x".into(), ..Default::default() },
            Anew { field: 9, range: 0..3, text: "x".into(), ..Default::default() },
            Anew { field: 5, range: 0..30, text: "x".into(), ..Default::default() },
            // A number against the word before it, and words where a raised number stood.
            Anew { field: 3, range: 5..15, text: "1".into(), looks: vec![(0..1, sup)], level: false },
            Anew { field: 4, range: 19..20, text: " (B, 2021)".into(), looks: vec![], level: true },
        ];
        let done = asides_anew(&source, &anew, &Options::default()).unwrap();
        let body = body_of(&done);
        // The cell reads the new words, set like the words that stood there; the marks and codes are gone, nothing else is touched.
        let cell = "<w:p w:rsidR=\"00B2\"><w:r><w:t xml:space=\"preserve\">Cited</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1</w:t></w:r><w:r><w:t xml:space=\"preserve\"> and</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\"> (B, 2021)</w:t></w:r></w:p>";
        assert_eq!(body, format!("{}{noted}<w:tbl><w:tblPr/><w:tr>{first}<w:tc>{cell}{inner}<w:p/></w:tc></w:tr></w:tbl>{}", para("Before."), para("After.")));
        let zip = Zip::read(&done).unwrap();
        let notes = zip.text("word/footnotes.xml").unwrap();
        assert!(notes.contains("<w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:id=\"2\"><w:p><w:pPr><w:pStyle w:val=\"a5\"/></w:pPr><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> See </w:t></w:r><w:r><w:rPr><w:noProof/></w:rPr><w:t xml:space=\"preserve\">(</w:t></w:r><w:r><w:rPr><w:i/><w:noProof/></w:rPr><w:t xml:space=\"preserve\">D</w:t></w:r><w:r><w:rPr><w:noProof/></w:rPr><w:t xml:space=\"preserve\"> 2021)</w:t></w:r><w:r><w:t xml:space=\"preserve\">.</w:t></w:r></w:p></w:footnote></w:footnotes>"), "{notes}");
        assert_eq!(zip.text("word/endnotes.xml").unwrap(), Zip::read(&source).unwrap().text("word/endnotes.xml").unwrap());
        assert_eq!(asides(&done).unwrap().fields.iter().map(|aside| aside.code.trim().to_string()).collect::<Vec<_>>(), ["ADDIN ZOTERO_ITEM E", "ADDIN ZOTERO_ITEM C"]);
        // Nothing to write: the file as it was.
        assert_eq!(asides_anew(&source, &anew[1..4], &Options::default()).unwrap(), source);
        assert_eq!(asides_anew(&source, &[], &Options::default()).unwrap(), source);

        // As revisions: the old words struck, the new ones put in, numbered after the file's largest, the note's before the table's.
        let tracked = asides_anew(&source, &anew, &Options { track: true, author: "Wisp".into(), date: "2026-11-30T00:00:00Z".into(), ..Default::default() }).unwrap();
        let body = body_of(&tracked);
        assert!(body.contains("<w:del w:id=\"5\" w:author=\"Wisp\" w:date=\"2026-11-30T00:00:00Z\"><w:r><w:delText xml:space=\"preserve\"> </w:delText></w:r></w:del><w:del w:id=\"6\" w:author=\"Wisp\" w:date=\"2026-11-30T00:00:00Z\"><w:r><w:delText xml:space=\"preserve\">(A, 2020)</w:delText></w:r></w:del><w:ins w:id=\"7\" w:author=\"Wisp\" w:date=\"2026-11-30T00:00:00Z\"><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1</w:t></w:r></w:ins>"), "{body}");
        assert!(Zip::read(&tracked).unwrap().text("word/footnotes.xml").unwrap().contains("<w:delText xml:space=\"preserve\">(D, 2021)</w:delText>"));
        assert_eq!(asides(&tracked).unwrap().fields.len(), 2);
        assert_eq!(texts(&tracked), texts(&source));
    }

    #[test]
    fn a_paragraph_is_written_anew_and_raised_words_are_set_on_the_line() {
        let source = file("<w:p><w:r><w:t>Roots grow</w:t></w:r><w:r><w:rPr><w:b/><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t>1</w:t></w:r><w:r><w:t>.</w:t></w:r></w:p><w:p><w:pPr><w:ind w:left=\"420\"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Zhang W. Roots. Nature 2024.</w:t></w:r></w:p>", "");
        let wanted = [Wanted { text: "Roots grow [1].".into(), level: std::iter::once(10..14).collect(), edits: vec![(10..11, " [1]".into())], ..Default::default() }, Wanted { text: "[1] Zhang W. Roots. Nature 2024.".into(), fresh: true, ..Default::default() }];
        let done = rewrite(&source, &wanted, &Options::default()).unwrap();
        assert_eq!((done.changed, done.removed, done.added), (1, 1, 1));
        let body = body_of(&done.bytes);
        assert!(body.starts_with("<w:p><w:r><w:t xml:space=\"preserve\">Roots grow</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\"> [1]</w:t></w:r>"), "{body}");
        // The new entry is set like the old one's paragraph, with none of the looks its words had.
        assert!(body.contains("<w:ind w:left=\"420\"/>") && body.ends_with("<w:t xml:space=\"preserve\">[1] Zhang W. Roots. Nature 2024.</w:t></w:r></w:p>"), "{body}");
        assert_eq!(texts(&done.bytes), ["Roots grow [1].", "[1] Zhang W. Roots. Nature 2024."]);
        // LibreOffice raises by lifting the words and setting them smaller: read as raised, and both go.
        let lifted = file("<w:p><w:r><w:t>Roots grow</w:t></w:r><w:r><w:rPr><w:position w:val=\"8\"/><w:sz w:val=\"19\"/></w:rPr><w:t>1</w:t></w:r></w:p>", "");
        assert_eq!(marks(&lifted).unwrap().raised[0].len(), 1);
        let done = rewrite(&lifted, &[Wanted { text: "Roots grow [1]".into(), level: std::iter::once(10..14).collect(), edits: vec![(10..11, " [1]".into())], ..Default::default() }], &Options::default()).unwrap();
        assert!(body_of(&done.bytes).ends_with("<w:r><w:rPr></w:rPr><w:t xml:space=\"preserve\"> [1]</w:t></w:r></w:p>"), "{}", body_of(&done.bytes));
    }

    #[test]
    fn words_shown_by_a_field_of_another_program_and_what_it_keeps_with_the_document() {
        let source = file("<w:p><w:r><w:t>Roots grow (1) deep.</w:t></w:r></w:p><w:p><w:r><w:t>1. First.</w:t></w:r></w:p><w:p><w:r><w:t>2. Second.</w:t></w:r></w:p>", "");
        let wanted = [
            Wanted { text: "Roots grow (1) deep.".into(), fields: vec![Coded { range: 11..14, code: "ADDIN X {\"a\":\"<1 & 2>\"}".into(), ..Default::default() }], ..Default::default() },
            Wanted { text: "1. First.".into(), opens: Some("ADDIN LIST".into()), ..Default::default() },
            Wanted { text: "2. Second.".into(), closes: true, ..Default::default() },
        ];
        let done = rewrite(&source, &wanted, &Options { property: Some(("KEPT".into(), "x".repeat(300))), ..Default::default() }).unwrap();
        assert_eq!((done.kept, texts(&done.bytes)), (3, vec!["Roots grow (1) deep.".to_string(), "1. First.".into(), "2. Second.".into()]));
        // The code is as given, its quotation marks as Word writes them; the list's field stands around both its paragraphs.
        assert!(body_of(&done.bytes).contains("<w:instrText xml:space=\"preserve\"> ADDIN X {\"a\":\"&lt;1 &amp; 2&gt;\"} </w:instrText>"), "{}", body_of(&done.bytes));
        let found = marks(&done.bytes).unwrap();
        assert_eq!(found.fields.iter().map(|field| (field.code.trim(), field.from, field.to, field.start, field.end, field.whole)).collect::<Vec<_>>(), [("ADDIN X {\"a\":\"<1 & 2>\"}", 0, 0, 11, 14, true), ("ADDIN LIST", 1, 2, 0, 10, true)]);
        // What is kept is cut into pieces a property can hold, in a part the package names.
        let zip = Zip::read(&done.bytes).unwrap();
        let custom = zip.text("docProps/custom.xml").unwrap();
        assert!(custom.contains(&format!("pid=\"2\" name=\"KEPT_1\"><vt:lpwstr>{}</vt:lpwstr>", "x".repeat(255))) && custom.contains(&format!("pid=\"3\" name=\"KEPT_2\"><vt:lpwstr>{}</vt:lpwstr>", "x".repeat(45))), "{custom}");
        assert_eq!((zip.text("_rels/.rels").unwrap().matches("/custom-properties\"").count(), zip.text("[Content_Types].xml").unwrap().matches("/docProps/custom.xml").count()), (1, 1));
        // Written again with a shorter value: no piece of the longer one is left, and a property of someone else's stays, numbered anew.
        let mut theirs = Zip::read(&done.bytes).unwrap();
        theirs.set("docProps/custom.xml", custom.replace("</Properties>", "<property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"9\" name=\"KEPT_BY\"><vt:lpwstr>them</vt:lpwstr></property></Properties>").as_bytes());
        let again = rewrite(&theirs.write(), &wanted, &Options { property: Some(("KEPT".into(), "short".into())), ..Default::default() }).unwrap();
        let zip = Zip::read(&again.bytes).unwrap();
        let custom = zip.text("docProps/custom.xml").unwrap();
        assert!(custom.ends_with("pid=\"2\" name=\"KEPT_BY\"><vt:lpwstr>them</vt:lpwstr></property><property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"3\" name=\"KEPT_1\"><vt:lpwstr>short</vt:lpwstr></property></Properties>") && !custom.contains("KEPT_2"), "{custom}");
        assert_eq!((zip.text("_rels/.rels").unwrap().matches("/custom-properties\"").count(), zip.text("[Content_Types].xml").unwrap().matches("/docProps/custom.xml").count()), (1, 1));
    }
}
