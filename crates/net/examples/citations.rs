//! The numbers of a PDF's text that a click leads to its reference list from (`citeref`):
//! `cargo run --release -p wisp_net --example citations -- FILE.pdf…` prints every place that cites, its page, what is
//! written there and the entries meant, the line it stands on beside it. A folder is read for its PDFs. With `--sum`
//! one line a file: how many places, how much of the list they name, and, where the publisher set links of its own from
//! the text to the list (`CR12`, `bib12`, `b12`, `cite.…`), how many of those a place stands over (held) and how many
//! places on those pages no link does (extra). `--miss` lists both.

use hayro::hayro_interpret::InterpreterCache;
use hayro::hayro_interpret::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, String as PdfString};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Point;
use std::path::PathBuf;
use wisp_core::citeref::Reader;
use wisp_core::pdftext::{self, Mark};

/// The publisher's own links from a page to its list: the name each leads to, and its box from the top left. One that
/// names no place (a page and a point of it) is one when the words under it are a number.
fn linked(page: &Page<'_>, marks: &[Mark]) -> Vec<(String, [f32; 4])> {
    let place = page.initial_transform(true).to_kurbo();
    let mut out = vec![];
    for annot in page.raw().get::<Array>(b"Annots").iter().flat_map(|annots| annots.iter::<Dict>().collect::<Vec<_>>()) {
        if annot.get::<Name>(b"Subtype").is_none_or(|name| name.as_str() != "Link") { continue }
        let named = |dict: &Dict, key: &[u8]| dict.get::<PdfString>(key).map(|name| String::from_utf8_lossy(name.as_bytes()).to_string()).or_else(|| dict.get::<Name>(key).map(|name| name.as_str().to_string()));
        let action = annot.get::<Dict>(b"A").filter(|action| action.get::<Name>(b"S").is_some_and(|name| name.as_str() == "GoTo"));
        let name = named(&annot, b"Dest").or_else(|| action.as_ref().and_then(|action| named(action, b"D")));
        let placed = annot.contains_key(b"Dest") || action.is_some();
        let bare = name.clone().unwrap_or_default().to_lowercase();
        let bare = bare.rsplit([':', '#', '/']).next().unwrap_or("").to_string();
        let to_list = ["cr", "bib", "b", "cite.", "ref", "r", "c", "rf", "bb"].iter().any(|head| bare.strip_prefix(head).is_some_and(|rest| rest.trim_start_matches(['-', '_', '.', '0']).starts_with(|c: char| c.is_ascii_digit()))) || bare.contains("cite.") || bare.contains("bib");
        let Some(rect) = annot.get::<Vec<f64>>(b"Rect").filter(|rect| rect.len() == 4) else { continue };
        let (a, b) = (place * Point::new(rect[0], rect[1]), place * Point::new(rect[2], rect[3]));
        let own = [a.x.min(b.x) as f32, a.y.min(b.y) as f32, a.x.max(b.x) as f32, a.y.max(b.y) as f32];
        let under = pdftext::marks_text(&marks.iter().filter(|m| (m.x0 + m.x1) / 2. > own[0] && (m.x0 + m.x1) / 2. < own[2] && m.y - m.size * 0.3 > own[1] - 1. && m.y - m.size * 0.3 < own[3] + 1.).cloned().collect::<Vec<_>>());
        let number = under.chars().any(|c| c.is_ascii_digit()) && under.chars().all(|c| c.is_ascii_digit() || " ,;–-[]()".contains(c));
        if !to_list && !(placed && name.is_none() && number) { continue }
        let name = name.unwrap_or_default();
        out.push((name, own));
    }
    out
}

fn meet(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// What a page says about some boxes: the line from a little before them to a little after.
fn around(marks: &[Mark], b: &[f32; 4]) -> String {
    let near: Vec<Mark> = marks.iter().filter(|m| m.y > b[1] - 2. && m.y < b[3] + 6. && m.x1 > b[0] - 70. && m.x0 < b[2] + 40.).cloned().collect();
    pdftext::marks_text(&near)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let mut files: Vec<PathBuf> = vec![];
    for arg in args.iter().filter(|arg| !arg.starts_with("--")) {
        let path = PathBuf::from(arg);
        if path.is_dir() { files.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("pdf")))) } else { files.push(path) }
    }
    files.sort();
    if files.is_empty() { return eprintln!("usage: citations FILE.pdf|FOLDER… [--sum] [--miss]") }
    for path in files {
        let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        let Some(pdf) = std::fs::read(&path).ok().and_then(|data| Pdf::new(data).ok()) else { println!("{name}: not read"); continue };
        let cache = InterpreterCache::new();
        let pages: Vec<(Vec<Mark>, Vec<(String, [f32; 4])>)> = pdf.pages().iter().map(|page| {
            let marks = pdftext::page_marks(page, &cache);
            let linked = linked(page, &marks);
            (marks, linked)
        }).collect();
        let started = std::time::Instant::now();
        let mut reader = Reader::default();
        for (marks, _) in &pages { reader.page(marks) }
        let cited = reader.cited();
        let took = started.elapsed().as_millis();
        if !has("--sum") {
            for place in &cited.places { println!("p{} {:?}  {}", place.page + 1, place.numbers, around(&pages[place.page].0, &place.boxes[0])) }
        }
        let numbers: std::collections::HashSet<u32> = cited.places.iter().flat_map(|place| place.numbers.iter().copied()).collect();
        let listed: Vec<u32> = cited.entries.iter().filter_map(|entry| entry.number).collect();
        let unnamed: Vec<u32> = listed.iter().copied().filter(|number| !numbers.contains(number)).collect();
        let (mut links, mut held, mut extra) = (0, 0, 0);
        for (at, (marks, linked)) in pages.iter().enumerate() {
            let places: Vec<_> = cited.places.iter().filter(|place| place.page == at).collect();
            for (to, link) in linked {
                links += 1;
                if places.iter().any(|place| place.boxes.iter().any(|b| meet(b, link))) { held += 1 } else if has("--miss") { println!("  missed p{} {to}: {}", at + 1, around(marks, link)) }
            }
            for place in places {
                if pages.iter().any(|(_, linked)| !linked.is_empty()) && !linked.iter().any(|(_, link)| place.boxes.iter().any(|b| meet(b, link))) {
                    extra += 1;
                    if has("--miss") { println!("  extra p{} {:?}: {}", at + 1, place.numbers, around(marks, &place.boxes[0])) }
                }
            }
        }
        println!("{name}: {} entries ({} numbered), {} places, not cited {:?}; links {links}, held {held}, extra {extra}; {took} ms", cited.entries.len(), listed.len(), cited.places.len(), unnamed);
    }
}
