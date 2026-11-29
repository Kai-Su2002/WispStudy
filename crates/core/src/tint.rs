//! Colour in a manuscript's text (写作): words written in a colour, marked with one as a highlighter marks
//! them, and underlined. A section's text says it as Pandoc writes attributes on a span: `[words]{color=red}`,
//! `[words]{bg=yellow}`, `[words]{.underline}`, all three `[words]{.underline color=red bg=yellow}`; `==words==`
//! and `[words]{.mark}` read as words marked yellow (Typora's and Pandoc's highlight). A colour is a key of
//! `NAMED` or `#rrggbb`. The editor and the preview draw it (`markdown::Marks`), a Word file is given it
//! (`ink`, `marker`, `word_highlight`), a Markdown file gets HTML that readers of Markdown draw or pass over
//! to the words (`portable`), and such HTML in a Markdown file taken in is the syntax again (`native`).

use std::ops::Range;

use crate::annotation;
use crate::annotpdf::{HIGHLIGHT_ALPHA, hsl, over_white};
use crate::markdown;

/// The colours the toolbar writes words in: a text box's inks on a PDF page, without black.
pub const INKS: &[&str] = &["red", "orange", "green", "blue", "purple", "gray"];
/// The colours the toolbar marks words with: a PDF highlight's (`annotation::COLORS`).
pub const MARKERS: &[&str] = annotation::COLORS;
/// What `==words==` and `{.mark}` mark with.
pub const MARK: &str = "yellow";
/// What `Dress::get` says of underlined words.
pub const UNDERLINE: &str = "underline";
/// Every colour a span may name by a word; anything else is `#rrggbb`.
const NAMED: &[&str] = &["yellow", "green", "blue", "pink", "purple", "red", "orange", "gray"];

/// What a span changes of its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Color,
    Background,
    Underline,
}

/// What a span says of its words: their colour, the colour under them, whether they are underlined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dress {
    pub color: Option<String>,
    pub background: Option<String>,
    pub underline: bool,
}

impl Dress {
    /// What the braces after a span's words say (`.underline color=red bg=yellow`, without the braces). `None` when
    /// they say nothing, or anything else (a class or attribute of Pandoc's own): that stays as it is written.
    pub fn read(attrs: &str) -> Option<Dress> {
        let mut dress = Dress::default();
        let mut said = false;
        for token in attrs.split_whitespace() {
            match token {
                ".underline" => dress.underline = true,
                ".mark" => {
                    dress.background.get_or_insert_with(|| MARK.to_string());
                }
                _ => {
                    let (name, value) = token.split_once('=')?;
                    let value = key(value)?;
                    match name {
                        "color" => dress.color = Some(value),
                        "bg" | "background" => dress.background = Some(value),
                        _ => return None,
                    }
                }
            }
            said = true;
        }
        said.then_some(dress)
    }

    /// The braces as the toolbar writes them: the class first, as Pandoc writes it.
    pub fn written(&self) -> String {
        let mut said = vec![];
        if self.underline { said.push(".underline".to_string()) }
        if let Some(color) = &self.color { said.push(format!("color={color}")) }
        if let Some(background) = &self.background { said.push(format!("bg={background}")) }
        format!("{{{}}}", said.join(" "))
    }

    pub fn is_empty(&self) -> bool {
        self.color.is_none() && self.background.is_none() && !self.underline
    }

    /// What it says of one paint: a colour's key, `UNDERLINE`, or nothing.
    pub fn get(&self, paint: Paint) -> Option<&str> {
        match paint {
            Paint::Color => self.color.as_deref(),
            Paint::Background => self.background.as_deref(),
            Paint::Underline => self.underline.then_some(UNDERLINE),
        }
    }

    /// The same with `paint` set to `value` (a kept key, any for an underline), or taken off with `None`.
    pub fn with(&self, paint: Paint, value: Option<&str>) -> Dress {
        let mut out = self.clone();
        match paint {
            Paint::Color => out.color = value.map(str::to_string),
            Paint::Background => out.background = value.map(str::to_string),
            Paint::Underline => out.underline = value.is_some(),
        }
        out
    }

    /// This worn under `inner`, a span inside it: what the inner one says goes, the rest of this stays.
    pub fn under(&self, inner: &Dress) -> Dress {
        Dress { color: inner.color.clone().or_else(|| self.color.clone()), background: inner.background.clone().or_else(|| self.background.clone()), underline: self.underline || inner.underline }
    }
}

/// A colour as a span may name it, as it is kept: a word of `NAMED` (`grey` too; any case, quoted or not) or
/// `#rgb` / `#rrggbb`, given back as `gray` or `#1f6feb`. `None` for anything else.
pub fn key(value: &str) -> Option<String> {
    let value = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if value == "grey" { return Some("gray".into()) }
    if NAMED.contains(&value.as_str()) { return Some(value) }
    let hex = value.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None }
    match hex.len() {
        6 => Some(format!("#{hex}")),
        3 => Some(format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>())),
        _ => None,
    }
}

/// A kept `#rrggbb` as its number.
pub fn hex(key: &str) -> Option<u32> {
    let digits = key.strip_prefix('#')?;
    if digits.len() != 6 { return None }
    u32::from_str_radix(digits, 16).ok()
}

fn packed(rgb: [f32; 3]) -> u32 {
    rgb.iter().fold(0, |acc, c| (acc << 8) | (c.clamp(0., 1.) * 255.).round() as u32)
}

/// The colour of words written in `key` on white paper: a text box's ink on a PDF page (`Theme::text_ink`). What a
/// Word file and a Markdown file are given, and what the window draws on its light set.
pub fn ink(key: &str) -> Option<u32> {
    if key.starts_with('#') { return hex(key) }
    if key == "gray" { return Some(packed(hsl((0., 0., 0.42)))) }
    if !NAMED.contains(&key) { return None }
    let (h, s, _) = annotation::hue(key);
    Some(packed(hsl((h, s.min(0.85), 0.38))))
}

/// The colour under words marked with `key`, on white paper: a PDF highlight's, as a PDF exported with its marks has it.
pub fn marker(key: &str) -> Option<u32> {
    if key.starts_with('#') { return hex(key) }
    if key == "gray" { return Some(packed(over_white(hsl((0., 0., 0.5)), HIGHLIGHT_ALPHA))) }
    if !NAMED.contains(&key) { return None }
    Some(packed(over_white(hsl(annotation::hue(key)), HIGHLIGHT_ALPHA)))
}

/// Word's own highlighter colour near a marker's, where it has one: a reader of the file takes it off again with
/// the highlighter. Any other colour is shading in `marker`'s colour.
pub fn word_highlight(key: &str) -> Option<&'static str> {
    match key {
        "yellow" => Some("yellow"),
        "green" => Some("green"),
        "blue" => Some("cyan"),
        "pink" => Some("magenta"),
        "gray" => Some("lightGray"),
        _ => None,
    }
}

/// A colour as CSS writes it.
fn css(rgb: u32) -> String {
    format!("#{rgb:06x}")
}

/// A span's words as HTML: the tags before them and after. `<mark>` is a highlighter's yellow wherever HTML is
/// drawn, another colour is its `background-color`; `<u>` underlines.
pub fn html(dress: &Dress) -> (String, String) {
    let (mut open, mut close) = (String::new(), String::new());
    if let Some(rgb) = dress.color.as_deref().and_then(ink) {
        open.push_str(&format!("<span style=\"color: {}\">", css(rgb)));
        close.insert_str(0, "</span>");
    }
    if let Some(background) = &dress.background {
        match marker(background).filter(|_| background != MARK) {
            Some(rgb) => open.push_str(&format!("<mark style=\"background-color: {}\">", css(rgb))),
            None => open.push_str("<mark>"),
        }
        close.insert_str(0, "</mark>");
    }
    if dress.underline {
        open.push_str("<u>");
        close.insert_str(0, "</u>");
    }
    (open, close)
}

/// `text` (a section's Markdown) with each span of colour written as `html` writes it: what a Markdown file is
/// given, which every reader of Markdown takes, drawing the colours or passing over to the words (GitHub leaves
/// the colours out; Pandoc keeps a `<span>`'s).
pub fn portable(text: &str) -> String {
    let tinted = markdown::tinted(text);
    if tinted.is_empty() { return text.to_string() }
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    for span in &tinted {
        let (open, close) = html(&span.dress);
        edits.push((span.open.clone(), open));
        edits.push((span.close.clone(), close));
    }
    spliced(text, edits)
}

/// `text` without the marks of its spans of colour, the rest as written.
pub fn bare(text: &str) -> String {
    spliced(text, markdown::tinted(text).into_iter().flat_map(|span| [(span.open, String::new()), (span.close, String::new())]).collect())
}

/// `text` with each of `edits` (none overlapping another) put in place of its range.
fn spliced(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let (mut out, mut at) = (String::with_capacity(text.len() + 32 * edits.len()), 0);
    for (range, put) in edits {
        if range.start < at { continue }
        out.push_str(&text[at..range.start]);
        out.push_str(&put);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// A tag of HTML at the start of `s`: its name (lower case), whether it closes, what it holds after the name, and its length.
fn tag_at(s: &str) -> Option<(String, bool, &str, usize)> {
    let end = s.find('>')?;
    let inner = &s[1..end];
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name_len = inner.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(inner.len());
    if name_len == 0 { return None }
    Some((inner[..name_len].to_ascii_lowercase(), closing, inner[name_len..].trim(), end + 1))
}

/// What a tag of `native`'s kinds says of the words it holds; `None` for one that says anything else.
fn tag_dress(name: &str, attrs: &str) -> Option<Dress> {
    let style = if attrs.is_empty() {
        ""
    } else {
        let value = attrs.strip_prefix("style")?.trim_start().strip_prefix('=')?.trim();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value = value[1..].strip_suffix(quote)?;
        if value.contains(quote) { return None }
        value
    };
    let mut dress = Dress::default();
    match name {
        "mark" => dress.background = Some(MARK.into()),
        "u" => dress.underline = true,
        "span" if !style.is_empty() => {}
        _ => return None,
    }
    for declaration in style.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let (property, value) = declaration.split_once(':')?;
        let value = value.trim();
        match property.trim().to_ascii_lowercase().as_str() {
            "color" => dress.color = Some(css_key(value, ink)?),
            "background-color" | "background" => dress.background = Some(css_key(value, marker)?),
            "text-decoration" | "text-decoration-line" if value.eq_ignore_ascii_case("underline") => dress.underline = true,
            _ => return None,
        }
    }
    Some(dress)
}

/// A colour as CSS gives it, as kept: the word of `NAMED` whose colour (`ink` or `marker`) it is, else its `#rrggbb`.
fn css_key(value: &str, colour: fn(&str) -> Option<u32>) -> Option<String> {
    let kept = key(value)?;
    let Some(rgb) = hex(&kept) else { return Some(kept) };
    Some(NAMED.iter().find(|name| colour(name) == Some(rgb)).map_or(kept, |name| name.to_string()))
}

/// A Markdown file's HTML of the kinds `portable` writes (`<span style="color: …; background-color: …">`,
/// `<mark>`, `<u>`), each closed on its own line, as the spans of colour it stands for; a tag that wraps another
/// round the same words is one span with it. Tags of any other kind or style stay as written, and so does code.
pub fn native(text: &str) -> String {
    if !text.contains('<') { return text.to_string() }
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    for line in markdown::lines(text) {
        if line.code { continue }
        let code: Vec<Range<usize>> = line.pieces.iter().filter(|piece| piece.marks.code).map(|piece| piece.range.clone()).collect();
        edits.extend(native_line(text, line.range.clone(), &code));
    }
    if edits.is_empty() { text.to_string() } else { spliced(text, edits) }
}

/// A pair of tags `native` turns into a span: where each is, in bytes of the text, and what they say.
struct Pair {
    open: Range<usize>,
    close: Range<usize>,
    dress: Dress,
    merged: bool,
}

fn native_line(text: &str, line: Range<usize>, code: &[Range<usize>]) -> Vec<(Range<usize>, String)> {
    // The tags open: name, where, and what it says (`None`: a tag of another kind, closed but left alone).
    let mut open: Vec<(String, Range<usize>, Option<Dress>)> = vec![];
    let mut pairs: Vec<Pair> = vec![];
    let mut at = line.start;
    while let Some(found) = text[at..line.end].find('<') {
        let start = at + found;
        at = start + 1;
        if code.iter().any(|range| range.start <= start && start < range.end) { continue }
        let Some((name, closing, attrs, len)) = tag_at(&text[start..line.end]) else { continue };
        let range = start..start + len;
        at = range.end;
        if !matches!(name.as_str(), "span" | "mark" | "u") { continue }
        if !closing {
            let dress = tag_dress(&name, attrs);
            open.push((name, range, dress));
            continue;
        }
        // A closing tag that is not the last one opened: the line is not what this reads, and stays as written.
        let Some((last, _, _)) = open.last() else { return vec![] };
        if *last != name { return vec![] }
        let (_, opened, dress) = open.pop().unwrap();
        if let Some(dress) = dress { pairs.push(Pair { open: opened, close: range, dress, merged: false }) }
    }
    // Words a span cannot hold as written (brackets that do not pair, a citation's `@` first) keep their tags.
    pairs.retain(|pair| {
        let words = &text[pair.open.end..pair.close.start];
        let mut depth = 0i32;
        let paired = words.chars().all(|c| {
            depth += match c { '[' => 1, ']' => -1, _ => 0 };
            depth >= 0
        }) && depth == 0;
        paired && !words.starts_with('@') && !words.starts_with("-@")
    });
    // Inside out: a tag right round another's words is one span with it.
    pairs.sort_by_key(|pair| pair.close.end - pair.open.start);
    for n in 0..pairs.len() {
        let (inner_open, inner_close) = (pairs[n].open.clone(), pairs[n].close.clone());
        let Some(outer) = (n + 1..pairs.len()).find(|&o| !pairs[o].merged && pairs[o].open.end == inner_open.start && inner_close.end == pairs[o].close.start) else { continue };
        pairs[outer].dress = pairs[outer].dress.under(&pairs[n].dress);
        pairs[n].merged = true;
    }
    let mut edits = vec![];
    for pair in &pairs {
        let words = &text[pair.open.end..pair.close.start];
        let (open, close) = if pair.merged || words.trim().is_empty() { (String::new(), String::new()) } else { ("[".to_string(), format!("]{}", pair.dress.written())) };
        edits.push((pair.open.clone(), open));
        edits.push((pair.close.clone(), close));
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_read_and_written() {
        let dress = Dress::read("color=red bg=#FFEEAA .underline").unwrap();
        assert_eq!(dress, Dress { color: Some("red".into()), background: Some("#ffeeaa".into()), underline: true });
        assert_eq!(dress.written(), "{.underline color=red bg=#ffeeaa}");
        assert_eq!(Dress::read(".mark").unwrap().background.as_deref(), Some("yellow"));
        assert_eq!(Dress::read("bg=green .mark").unwrap().background.as_deref(), Some("green"));
        assert_eq!(Dress::read("color=\"Grey\"").unwrap().color.as_deref(), Some("gray"));
        // Anything else is Pandoc's own and stays as written.
        assert_eq!(Dress::read(".smallcaps"), None);
        assert_eq!(Dress::read("color=red lang=en"), None);
        assert_eq!(Dress::read("color=reddish"), None);
        assert_eq!(Dress::read(""), None);
        assert_eq!(key("#abc").as_deref(), Some("#aabbcc"));
    }

    #[test]
    fn colours_on_paper() {
        // A text box's ink and a highlight on a PDF page, so the file has what the window shows.
        assert_eq!(ink("gray"), Some(0x6b6b6b));
        assert_eq!(ink("#1f6feb"), Some(0x1f6feb));
        assert!(ink("red").is_some_and(|rgb| rgb >> 16 > (rgb >> 8 & 0xff) + 0x40));
        assert!(marker("yellow").is_some_and(|rgb| rgb & 0xff < 0xe0 && rgb >> 16 > 0xf0));
        assert_eq!(ink("teal"), None);
        assert_eq!((word_highlight("blue"), word_highlight("orange")), (Some("cyan"), None));
    }

    #[test]
    fn markdown_gets_html() {
        assert_eq!(portable("a [b]{color=red} c"), format!("a <span style=\"color: {}\">b</span> c", css(ink("red").unwrap())));
        assert_eq!(portable("==b== and [c]{.underline bg=yellow}"), "<mark>b</mark> and <mark><u>c</u></mark>");
        assert_eq!(portable("[[@Key]]{bg=green}"), format!("<mark style=\"background-color: {}\">[@Key]</mark>", css(marker("green").unwrap())));
        // Code is code.
        assert_eq!(portable("`[b]{color=red}`\n```\n[c]{color=red}\n```"), "`[b]{color=red}`\n```\n[c]{color=red}\n```");
    }

    #[test]
    fn html_comes_back() {
        for written in ["a [b **c**]{color=red} d", "[x]{.underline color=blue bg=pink} y", "==m== [n]{bg=#123456}", "[[@Key]]{color=green}", "| a | [b]{color=red} |"] {
            let back = native(&portable(written));
            assert_eq!(markdown::plain(&back), markdown::plain(written), "{written}");
            assert_eq!(markdown::tinted(&back).iter().map(|t| t.dress.clone()).collect::<Vec<_>>(), markdown::tinted(written).iter().map(|t| t.dress.clone()).collect::<Vec<_>>(), "{written}");
        }
        assert_eq!(native("<span style=\"color:#C00\">a</span>"), "[a]{color=#cc0000}");
        assert_eq!(native("<span style='background-color: yellow; color: red'><u>a</u></span>"), "[a]{.underline color=red bg=yellow}");
        // Anything else stays as written: another style, another tag, tags that do not pair, code.
        for kept in ["<span style=\"font-size: 2em\">a</span>", "<span class=\"x\">a</span>", "<b>a</b>", "<mark>a", "<u>a</mark></u>", "`<u>a</u>`", "```\n<u>a</u>\n```"] {
            assert_eq!(native(kept), kept);
        }
    }
}
