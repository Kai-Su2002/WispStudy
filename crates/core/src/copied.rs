//! Words copied in a word processor, pasted into a manuscript with what sets them apart.
//!
//! A clipboard holds what was copied twice: as plain text, and (from Word, a browser, most programs that set
//! words) as HTML. Pasted as plain text, `MYB28/29` with a raised `72` after it is `MYB28/2972`, as it was when
//! a Word file was read by its words alone. `copied` takes the words from the plain text, as a paste always
//! did, and from the HTML only how they are set: raised, lowered, struck, italics, bold, an underline, a
//! colour, a highlighter's. They are written as a section's marks, each read back as it is put
//! (`manuscript::Marked`), so nothing shows that was not copied.
//!
//! The two must say the same words, character by character with the spaces between left aside; where they do
//! not (a list's numbers that only one of them has, an entity this reader does not know), nothing is made of
//! the HTML and the paste is the plain text it always was.

use crate::manuscript::Marked;
use crate::markdown::Marks;
use crate::tutorial::{self, Node};

/// One character the HTML shows that is no space: how it is set, and for one of the Symbol font the character
/// it shows.
struct Seen {
    written: char,
    marks: Marks,
    shown: Option<&'static str>,
}

/// `plain` as a section's text with the marks `html` sets its words with; None when the HTML sets nothing
/// apart, or does not say the words the plain text says.
pub fn copied(html: &str, plain: &str) -> Option<String> {
    let mut seen = vec![];
    // A browser writes every word's colour as its page's style sheet set it, which nobody chose; a word processor
    // writes the colour somebody gave the words.
    let chosen = html.contains("urn:schemas-microsoft-com:office") || html.contains("mso-");
    walk(&tutorial::parse(html), &Marks::default(), false, chosen, &mut seen);
    if seen.iter().all(|seen| seen.marks == Marks::default() && seen.shown.is_none()) { return None }
    let mut next = seen.iter();
    let mut lines = vec![];
    for line in plain.split('\n') {
        // Stretches of the line set alike: a space goes with the words before it.
        let mut runs: Vec<(String, Marks)> = vec![];
        for c in line.trim_end_matches('\r').chars() {
            if c.is_whitespace() {
                match runs.last_mut() {
                    Some((words, _)) => words.push(c),
                    None => runs.push((c.to_string(), Marks::default())),
                }
                continue;
            }
            let seen = next.next()?;
            // A character of the Symbol font is copied as the letter it is written with, or under its private code.
            let same = seen.written == c || seen.shown.is_some_and(|shown| shown.chars().eq([c]) || c as u32 == 0xF000 + seen.written as u32);
            if !same { return None }
            let said = seen.shown.map_or(c.to_string(), str::to_string);
            match runs.last_mut() {
                Some((words, marks)) if *marks == seen.marks => words.push_str(&said),
                _ => runs.push((said, seen.marks.clone())),
            }
        }
        let mut marked = Marked::default();
        for (words, marks) in &runs {
            // With all it is set with; else with what cannot be left out; else its words.
            let least = Marks { sup: marks.sup, sub: marks.sub, strike: marks.strike, ..Marks::default() };
            if *marks == Marks::default() { marked.put(words, &[]) } else { marked.put(words, &[marks.clone(), least]) }
        }
        lines.push(marked.out);
    }
    next.next().is_none().then(|| lines.join("\n"))
}

fn walk(nodes: &[Node], marks: &Marks, symbols: bool, chosen: bool, out: &mut Vec<Seen>) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                for c in text.chars().filter(|c| !c.is_whitespace()) {
                    out.push(Seen { written: c, marks: marks.clone(), shown: symbols.then(|| crate::docx::symbol(c as u32)).flatten() });
                }
            }
            Node::Element { name, attrs, children } => {
                if matches!(name.as_str(), "head" | "style" | "script" | "title" | "xml") { continue }
                let (mut marks, mut symbols) = (marks.clone(), symbols);
                match name.as_str() {
                    "i" | "em" => marks.italic = true,
                    "b" | "strong" => marks.bold = true,
                    "sup" => (marks.sup, marks.sub) = (true, false),
                    "sub" => (marks.sub, marks.sup) = (true, false),
                    "s" | "strike" | "del" => marks.strike = true,
                    "u" => marks.underline = true,
                    _ => {}
                }
                let attr = |key: &str| attrs.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str());
                if let Some(color) = attr("color").filter(|_| name == "font") { marks.color = ink(color) }
                let mut hidden = false;
                for (property, value) in attr("style").unwrap_or_default().split(';').filter_map(|said| said.split_once(':')) {
                    let value = value.trim().to_ascii_lowercase();
                    match property.trim().to_ascii_lowercase().as_str() {
                        "color" if chosen => marks.color = ink(&value),
                        "background" | "background-color" | "mso-highlight" if chosen => marks.background = marker(&value),
                        "font-style" => marks.italic = value == "italic" || value == "oblique",
                        "font-weight" => marks.bold = matches!(value.as_str(), "bold" | "bolder") || value.parse::<u32>().is_ok_and(|weight| weight >= 600),
                        "vertical-align" => (marks.sup, marks.sub) = (value == "super", value == "sub"),
                        "text-decoration" | "text-decoration-line" => {
                            marks.strike = value.contains("line-through");
                            marks.underline = value.contains("underline");
                        }
                        "font-family" => symbols = value.trim_matches(['"', '\'']).starts_with("symbol"),
                        "display" => hidden |= value == "none",
                        "mso-hide" => hidden |= value == "all",
                        _ => {}
                    }
                }
                if !hidden { walk(children, &marks, symbols, chosen, out) }
            }
        }
    }
}

/// A colour of CSS as a span's key (`#ee0000`); none for one that is black to a reader, or white, or not known.
fn ink(value: &str) -> Option<String> {
    let rgb = rgb(value)?;
    let parts = [rgb >> 16, rgb >> 8 & 0xFF, rgb & 0xFF];
    (parts.iter().any(|part| *part > 0x60) && rgb != 0xFFFFFF).then(|| format!("#{rgb:06x}"))
}

/// The marker of the page that is a highlighter's colour of CSS, as Word's highlighter names go (`tint::word_highlight`).
fn marker(value: &str) -> Option<String> {
    let key = match rgb(value.split_whitespace().next()?)? {
        0xFFFF00 => "yellow",
        0x00FF00 | 0x008000 => "green",
        0x00FFFF => "blue",
        0xFF00FF => "pink",
        0xC0C0C0 | 0xD3D3D3 => "gray",
        _ => return None,
    };
    Some(key.to_string())
}

fn rgb(value: &str) -> Option<u32> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            6 => u32::from_str_radix(hex, 16).ok(),
            3 => u32::from_str_radix(&hex.chars().flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
            _ => None,
        };
    }
    if let Some(parts) = value.strip_prefix("rgb(").and_then(|rest| rest.strip_suffix(')')) {
        let parts: Vec<u32> = parts.split(',').filter_map(|part| part.trim().parse().ok()).collect();
        return (parts.len() == 3 && parts.iter().all(|part| *part < 256)).then(|| parts[0] << 16 | parts[1] << 8 | parts[2]);
    }
    Some(match value.as_str() {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "blue" => 0x0000FF,
        "green" => 0x008000,
        "lime" => 0x00FF00,
        "yellow" => 0xFFFF00,
        "aqua" | "cyan" => 0x00FFFF,
        "fuchsia" | "magenta" => 0xFF00FF,
        "silver" => 0xC0C0C0,
        "lightgrey" | "lightgray" => 0xD3D3D3,
        "gray" | "grey" => 0x808080,
        "purple" => 0x800080,
        "orange" => 0xFFA500,
        "maroon" => 0x800000,
        "navy" => 0x000080,
        "teal" => 0x008080,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Word writes what it copies: every run a `span` with its font, the settings as elements around it, the
    /// lines of the HTML broken where no word is.
    const WORD: &str = "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><meta charset=utf-8><style><!-- p.MsoNormal {margin:0cm;} --></style></head><body lang=EN-US style='tab-interval:21.0pt'><!--StartFragment--><p class=MsoNormal><span lang=EN-US style='font-size:12.0pt;font-family:\"Times New Roman\",serif;color:black;mso-themecolor:text1'>including the\nregulators </span><i><span lang=EN-US style='font-size:12.0pt;color:black'>MYB28/29</span></i><sup><span lang=EN-US style='font-size:12.0pt;color:black'>72</span></sup><span lang=EN-US style='color:black'>; expression of </span><i><span lang=EN-US style='color:#EE0000'>BnCYP79B3</span></i><span lang=EN-US> by Wang et al.</span><sup><span lang=EN-US style='color:#EE0000;background:yellow;mso-highlight:yellow'>14</span></sup><span lang=EN-US>, at 5&nbsp;</span><span lang=EN-US style='font-family:Symbol'>m</span><span lang=EN-US>g and H</span><sub><span lang=EN-US>2</span></sub><span lang=EN-US>O<o:p></o:p></span></p><p class=MsoNormal><b><span lang=EN-US>Second</span></b><span lang=EN-US> line, <s>12</s>15 p * q.<o:p></o:p></span></p><!--EndFragment--></body></html>";

    #[test]
    fn what_is_copied_in_word_keeps_how_it_is_set() {
        let plain = "including the regulators MYB28/2972; expression of BnCYP79B3 by Wang et al.14, at 5\u{a0}mg and H2O\r\nSecond line, 1215 p * q.";
        assert_eq!(copied(WORD, plain).as_deref(), Some("including the regulators *MYB28/29*^72^; expression of [*BnCYP79B3*]{color=#ee0000} by Wang et al.[^14^]{color=#ee0000 bg=yellow}, at 5\u{a0}μg and H~2~O\n**Second** line, ~~12~~15 p * q."));
        // The plain text may have the Symbol font's letter as the character it shows.
        assert!(copied(WORD, &plain.replace("mg", "μg")).is_some_and(|text| text.contains("μg")));
        // Nothing set apart, or other words than the plain text's: the paste is the plain text, as it was.
        assert_eq!(copied("<p><span style='font-size:12pt;color:black'>plain words</span></p>", "plain words"), None);
        assert_eq!(copied(WORD, &plain.replace("regulators", "regulator")), None);
        assert_eq!(copied(WORD, &format!("{plain} and more")), None);
        assert_eq!(copied(WORD, &plain[..40]), None);
        // A browser's way of saying the same; the colours it writes are its page's, and are left.
        assert_eq!(copied("<meta charset='utf-8'><span>10<sup>5</sup> cells of <em>A. thaliana</em>, <span style=\"font-weight: 700; color: rgb(192, 0, 0);\">key</span></span>", "105 cells of A. thaliana, key").as_deref(), Some("10^5^ cells of *A. thaliana*, **key**"));
    }
}
