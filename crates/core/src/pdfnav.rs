//! The headings of a PDF, to go through it by them: the bookmarks the file brings (`/Outlines`), or where it
//! brings none, the headings its pages show, told by how they are set. The window lists them at the left of a
//! paper read in reading mode (`src/immersed.rs`). Nothing here is kept: a file is read for them when it is read.

use crate::pdftext::{self, Mark, Paragraph};
use crate::structure::{canonical, is_button, is_cjk, is_notice, looks_like_caption, shape, width};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString};
use hayro_interpret::kurbo::Point;
use hayro_interpret::{InterpreterCache, TransformExt};
use std::collections::{HashMap, HashSet};

/// A heading and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub title: String,
    /// 1 for the file's highest, 2 for those under them, …
    pub level: u8,
    /// 1-based.
    pub page: usize,
    /// How far down the page, in points from its top.
    pub top: f32,
}

/// Fewer bookmarks than this say nothing of the paper: a publisher's one mark on the title.
const FEWEST: usize = 3;
/// The most entries taken, and how deep they nest: a file's bookmarks are its own word, and may go in circles.
const MOST: usize = 1500;
const DEEPEST: u8 = 6;

/// The headings of a file: its bookmarks, else what its first `most` pages show. None when it cannot be read or shows none.
pub fn of_file(data: Vec<u8>, most: usize) -> Vec<Heading> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(pdf) = Pdf::new(data) else { return vec![] };
        let cache = InterpreterCache::new();
        let marked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bookmarks(&pdf))).unwrap_or_default();
        if marked.len() >= FEWEST { return settled(marked, |page| pdf.pages().get(page - 1).map(|page| pdftext::page_marks(page, &cache)).unwrap_or_default()) }
        let pages: Vec<Vec<Mark>> = pdf.pages().iter().take(most).map(|page| pdftext::page_marks(page, &cache)).collect();
        let shown = shown(&pages);
        // One or two lines that look like headings are no way through a paper, and the file's own word is better than as few of ours.
        if shown.len() >= FEWEST { shown } else { settled(marked, |page| pages.get(page - 1).cloned().unwrap_or_default()) }
    }))
    .unwrap_or_default()
}

/// The heading a place in the file stands under: the last one at or above it, else the first of its page. `headings` are in reading order.
pub fn at(headings: &[Heading], page: usize, down: f32) -> Option<usize> {
    headings.iter().rposition(|h| (h.page, h.top) <= (page, down)).or_else(|| headings.iter().position(|h| h.page == page))
}

/// Bookmarks with their places known: one that says only its page (Elsevier's) stands where the page shows its words, else at its top.
fn settled(marked: Vec<(Heading, bool)>, marks: impl Fn(usize) -> Vec<Mark>) -> Vec<Heading> {
    let mut read: HashMap<usize, Vec<Paragraph>> = HashMap::new();
    marked.into_iter().map(|(mut heading, placed)| {
        if placed { return heading }
        let page = read.entry(heading.page).or_insert_with(|| pdftext::page_paragraphs(&marks(heading.page)));
        let wanted: String = crate::fulltext::bare(&heading.title).chars().take(40).collect();
        let found = page.iter().find(|paragraph| !wanted.is_empty() && crate::fulltext::bare(&paragraph.text).starts_with(&wanted));
        if let Some(paragraph) = found { heading.top = paragraph.rect[1].max(0.) }
        heading
    }).collect()
}

/// The file's bookmarks that lead to one of its pages, in their order, each with whether it says how far down the
/// page it stands. Those of figures and tables (Nature's) are none of the headings.
fn bookmarks(pdf: &Pdf) -> Vec<(Heading, bool)> {
    let Some(root) = pdf.xref().get::<Dict>(pdf.xref().root_id()) else { return vec![] };
    let Some(first) = root.get::<Dict>(b"Outlines").and_then(|outlines| outlines.get::<Dict>(b"First")) else { return vec![] };
    let pages: HashMap<ObjectIdentifier, usize> = pdf.pages().iter().enumerate().filter_map(|(index, page)| Some((page.raw().obj_id()?, index))).collect();
    let named = Named::of(&root);
    let mut out = vec![];
    let mut seen = HashSet::new();
    // Depth first, by hand: each entry, what stands under it, the next beside it.
    let mut waiting = vec![(first, 1u8)];
    while let Some((item, level)) = waiting.pop() {
        if out.len() >= MOST || item.obj_id().is_some_and(|id| !seen.insert(id)) || seen.len() > MOST * 2 { break }
        if let Some(next) = item.get::<Dict>(b"Next") { waiting.push((next, level)) }
        if level < DEEPEST && let Some(child) = item.get::<Dict>(b"First") { waiting.push((child, level + 1)) }
        let title = item.get::<PdfString>(b"Title").map(|title| crate::pdflink::decode(title.as_bytes())).unwrap_or_default();
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || looks_like_caption(title.trim_start_matches('\u{feff}')) { continue }
        let goes = item.get::<Object>(b"Dest").or_else(|| item.get::<Dict>(b"A").filter(|action| action.get::<Name>(b"S").is_some_and(|kind| kind.as_str() == "GoTo")).and_then(|action| action.get::<Object>(b"D")));
        let Some((index, top)) = goes.and_then(|goes| named.place(goes, &pages)) else { continue };
        let Some(page) = pdf.pages().get(index) else { continue };
        let height = page.render_dimensions().1;
        // The file counts from the page's foot, and from where its box starts.
        let top = top.map(|top| (page.initial_transform(true).to_kurbo() * Point::new(0., top as f64)).y as f32).filter(|top| top.is_finite());
        // The very top of the page is a page and no more.
        let top = top.filter(|top| *top > 2.);
        out.push((Heading { title, level, page: index + 1, top: top.unwrap_or(0.).clamp(0., height) }, top.is_some()));
    }
    unwrapped(out)
}

/// One entry over all the others (the paper's title, as many publishers have it) is no level: what stands under it is the highest.
fn unwrapped(mut headings: Vec<(Heading, bool)>) -> Vec<(Heading, bool)> {
    while headings.len() > FEWEST && headings.iter().filter(|(h, _)| h.level == 1).count() == 1 && headings[0].0.level == 1 {
        headings.remove(0);
        for (heading, _) in &mut headings { heading.level -= 1 }
    }
    headings
}

/// The places a file gives names to.
struct Named<'a> {
    places: HashMap<Vec<u8>, Object<'a>>,
}

impl<'a> Named<'a> {
    fn of(root: &Dict<'a>) -> Self {
        let mut places = HashMap::new();
        // The old way: a dictionary of names. The present one: a tree of them.
        if let Some(dests) = root.get::<Dict>(b"Dests") {
            for key in dests.keys() {
                if let Some(place) = dests.get::<Object>(&*key) { places.insert(key.to_vec(), place); }
            }
        }
        let mut waiting: Vec<Dict> = root.get::<Dict>(b"Names").and_then(|names| names.get::<Dict>(b"Dests")).into_iter().collect();
        let mut nodes = 0;
        while let Some(node) = waiting.pop() {
            nodes += 1;
            if nodes > 20_000 { break }
            if let Some(kids) = node.get::<Array>(b"Kids") { waiting.extend(kids.iter::<Dict>()) }
            if let Some(names) = node.get::<Array>(b"Names") {
                let mut pairs = names.iter::<Object>();
                while let (Some(key), Some(place)) = (pairs.next(), pairs.next()) {
                    if let Object::String(key) = key { places.insert(key.as_bytes().to_vec(), place); }
                }
            }
        }
        Named { places }
    }

    /// The 0-based page a destination leads to, and how far up it in the file's own points when it says.
    fn place(&self, goes: Object<'a>, pages: &HashMap<ObjectIdentifier, usize>) -> Option<(usize, Option<f32>)> {
        let mut goes = goes;
        // A name leads to a place, which may stand in a dictionary; never further than that.
        for _ in 0..3 {
            goes = match goes {
                Object::Array(place) => return array_place(&place, pages),
                Object::Dict(dict) => dict.get::<Object>(b"D")?,
                Object::String(name) => self.places.get(name.as_bytes())?.clone(),
                Object::Name(name) => self.places.get(&*name)?.clone(),
                _ => return None,
            };
        }
        None
    }
}

fn array_place(place: &Array, pages: &HashMap<ObjectIdentifier, usize>) -> Option<(usize, Option<f32>)> {
    let mut raw = place.raw_iter();
    let index = match raw.next()? {
        MaybeRef::Ref(page) => *pages.get(&page.into())?,
        MaybeRef::NotRef(Object::Number(index)) => usize::try_from(index.as_i64()).ok()?,
        _ => return None,
    };
    let rest: Vec<Object> = place.iter::<Object>().skip(1).collect();
    let number = |at: usize| match rest.get(at) { Some(Object::Number(n)) => Some(n.as_f64() as f32), _ => None };
    let top = match rest.first() {
        Some(Object::Name(kind)) => match kind.as_str() { "XYZ" => number(2), "FitH" | "FitBH" => number(1), "FitR" => number(4), _ => None },
        _ => None,
    };
    Some((index, top))
}

/// How a paragraph is set: its size in halves of a point, and whether it is bold. Headings of one level are set alike.
type Look = (i32, bool);

fn look(paragraph: &Paragraph) -> Look {
    ((paragraph.size * 2.).round() as i32, paragraph.bold)
}

/// How a heading is numbered: `2.1 Plant material` is of the second level. None without a number.
fn numbered(title: &str) -> Option<u8> {
    let number = title.split_whitespace().next()?.trim_end_matches(['.', '、', '．']);
    let parts: Vec<&str> = number.split('.').collect();
    let counts = |part: &&str| !part.is_empty() && part.len() <= 2 && part.chars().all(|c| c.is_ascii_digit());
    (title.len() > number.len() + 1 && parts.len() <= 4 && parts.iter().all(counts)).then_some(parts.len() as u8)
}

/// The headings the pages show, in reading order: short lines standing alone that name a part of a paper, or are set
/// larger or bolder than its text. The title and what stands over it on the first page are none, nor are running
/// heads, captions and the small print.
pub fn shown(pages: &[Vec<Mark>]) -> Vec<Heading> {
    let pages: Vec<Vec<Paragraph>> = pages.iter().map(|marks| pdftext::page_paragraphs(marks)).collect();
    // The size most of the file is set in.
    let mut sizes: HashMap<i32, usize> = HashMap::new();
    for paragraph in pages.iter().flatten() { *sizes.entry(look(paragraph).0).or_default() += paragraph.text.chars().count() }
    let Some(body) = sizes.into_iter().max_by_key(|(size, count)| (*count, *size)).map(|(size, _)| size as f32 / 2.) else { return vec![] };
    // What comes back page after page is no heading.
    let mut seen: HashMap<String, HashSet<usize>> = HashMap::new();
    for (index, page) in pages.iter().enumerate() {
        for paragraph in page { seen.entry(shape(&paragraph.text)).or_default().insert(index); }
    }
    // The title: what the first page sets largest, a few words of it at least.
    let title = pages.first().and_then(|page| page.iter().enumerate().filter(|(_, p)| p.size > body * 1.2 && width(&p.text) >= 20 && p.lines <= 8 && p.text.split_whitespace().count() + p.text.chars().filter(|c| is_cjk(*c)).count() >= 4).max_by(|a, b| a.1.size.total_cmp(&b.1.size)).map(|(at, _)| at));
    let mut found: Vec<(Heading, Look, bool)> = vec![];
    for (index, page) in pages.iter().enumerate() {
        for (at, paragraph) in page.iter().enumerate() {
            if index == 0 && title.is_some_and(|title| at <= title) { continue }
            let text = paragraph.text.trim();
            let named = canonical(text).is_some();
            if !reads_like_one(paragraph, text, named) { continue }
            if seen.get(&shape(text)).is_some_and(|on| on.len() >= 3) { continue }
            let set_apart = paragraph.size > body * 1.07 || (paragraph.bold && paragraph.size >= body * 0.93);
            if !(set_apart || (named && paragraph.size >= body * 0.85)) { continue }
            found.push((Heading { title: text.to_string(), level: 1, page: index + 1, top: paragraph.rect[1].max(0.) }, look(paragraph), named));
        }
    }
    // A look that comes many times a page is not the headings': gene names in bold, the rows of a table.
    let mut looks: HashMap<Look, (usize, usize)> = HashMap::new();
    for (_, look, named) in &found {
        let count = looks.entry(*look).or_default();
        count.0 += 1;
        count.1 += usize::from(*named);
    }
    found.retain(|(_, look, named)| *named || looks[look].0 <= (pages.len() * 5).max(12));
    // The highest level is how the parts every paper has are set; what is set smaller, or as large and not bold, stands under them.
    let parts = looks.iter().filter(|(_, count)| count.1 > 0).max_by_key(|(look, count)| (count.1, look.0)).map(|(look, _)| *look);
    for (heading, look, named) in &mut found {
        heading.level = match (numbered(&heading.title), parts) {
            (Some(level), _) => level,
            _ if *named => 1,
            (None, Some(part)) if look.0 > part.0 || *look == part => 1,
            (None, Some(_)) => 2,
            (None, None) => 1,
        };
    }
    found.into_iter().map(|(heading, ..)| heading).collect()
}

/// Whether a paragraph is short enough and worded as a heading is; `named` is one that names a part of a paper.
fn reads_like_one(paragraph: &Paragraph, text: &str, named: bool) -> bool {
    let count = width(text);
    if paragraph.lines > 4 || !(3..=180).contains(&count) { return false }
    if named { return true }
    let Some(first) = text.chars().next() else { return false };
    if !(first.is_ascii_digit() || (first.is_alphabetic() && !first.is_lowercase())) { return false }
    if text.ends_with([',', ';', ':', '，', '；', '：', '、', '。', '-']) || (text.ends_with('.') && count > 60) { return false }
    // The end of a sentence, set alone by a break: `Supplementary Table 12).`
    if text.matches(['(', '（']).count() != text.matches([')', '）']).count() { return false }
    if looks_like_caption(text) || is_button(text) || is_notice(text) || text.contains('@') || text.contains("http") { return false }
    let letters: usize = text.chars().filter(|c| c.is_alphabetic()).map(|c| if is_cjk(c) { 3 } else { 1 }).sum();
    // A word at least: the letters of a figure's panels and the numbers of its axes are none.
    let longest = text.split(|c: char| !c.is_alphabetic()).map(width).max().unwrap_or(0);
    letters * 10 >= count * 6 && longest >= 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Document, Object as Raw, Stream, dictionary};

    /// A file of pages with these content streams, and the bookmarks `marks` makes of the pages' ids.
    fn file(pages: &[&str], marks: impl Fn(&[lopdf::ObjectId]) -> Vec<lopdf::Dictionary>) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let tree = doc.new_object_id();
        let plain = doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"});
        let bold = doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold"});
        let ids: Vec<lopdf::ObjectId> = pages.iter().map(|words| {
            let content = doc.add_object(Stream::new(dictionary! {}, words.as_bytes().to_vec()));
            doc.add_object(dictionary! {"Type" => "Page", "Parent" => tree, "Contents" => content, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()], "Resources" => dictionary! {"Font" => dictionary! {"F1" => plain, "F2" => bold}}})
        }).collect();
        doc.objects.insert(tree, Raw::Dictionary(dictionary! {"Type" => "Pages", "Count" => ids.len() as i64, "Kids" => ids.iter().map(|id| Raw::Reference(*id)).collect::<Vec<_>>()}));
        let mut root = dictionary! {"Type" => "Catalog", "Pages" => tree};
        let marks = marks(&ids);
        if !marks.is_empty() {
            let own: Vec<lopdf::ObjectId> = marks.iter().map(|_| doc.new_object_id()).collect();
            for (at, mut mark) in marks.into_iter().enumerate() {
                if let Some(next) = own.get(at + 1) { mark.set("Next", Raw::Reference(*next)) }
                doc.objects.insert(own[at], Raw::Dictionary(mark));
            }
            let outlines = doc.add_object(dictionary! {"Type" => "Outlines", "First" => own[0]});
            root.set("Outlines", Raw::Reference(outlines));
        }
        let root = doc.add_object(root);
        doc.trailer.set("Root", root);
        let mut bytes = vec![];
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    fn mark(title: &str, dest: Vec<Raw>) -> lopdf::Dictionary {
        dictionary! {"Title" => Raw::string_literal(title), "Dest" => dest}
    }

    const TEXT: &str = "/F1 10 Tf 0 -14 Td (The roots of seedlings were sampled on the tenth day and kept on ice until they) Tj 0 -12 Td (were taken apart into single cells, which were counted twice before the library.) Tj";

    #[test]
    fn a_files_bookmarks_are_its_headings_where_they_lead() {
        let page = format!("BT /F2 14 Tf 72 700 Td (Methods) Tj {TEXT} ET");
        let headings = of_file(file(&[&page, &page], |ids| vec![
            mark("Introduction", vec![ids[0].into(), "XYZ".into(), 0.into(), 500.into(), 0.into()]),
            // Only the page: where the page shows the words.
            mark("Methods", vec![ids[1].into(), "Fit".into()]),
            mark("Fig. 2 Cells of the root", vec![ids[1].into(), "Fit".into()]),
            mark("Discussion", vec![ids[1].into(), "FitH".into(), 92.into()]),
        ]), 10);
        let places: Vec<(&str, usize, i32)> = headings.iter().map(|h| (h.title.as_str(), h.page, h.top.round() as i32)).collect();
        assert_eq!((places[0], places[2], places.len()), (("Introduction", 1, 292), ("Discussion", 2, 700), 3));
        assert!(places[1].0 == "Methods" && places[1].1 == 2 && (75..95).contains(&places[1].2), "{places:?}");
    }

    #[test]
    fn bookmarks_that_go_in_circles_end() {
        let mut bytes = Document::load_mem(&file(&["BT ET"], |ids| ["One", "Two", "Three"].map(|title| mark(title, vec![ids[0].into(), "Fit".into()])).to_vec())).unwrap();
        let ids: Vec<lopdf::ObjectId> = bytes.objects.iter().filter(|(_, object)| object.as_dict().is_ok_and(|dict| dict.has(b"Title"))).map(|(id, _)| *id).collect();
        for id in &ids { bytes.get_object_mut(*id).unwrap().as_dict_mut().unwrap().set("Next", Raw::Reference(ids[0])) }
        let mut out = vec![];
        bytes.save_to(&mut out).unwrap();
        assert!(of_file(out, 10).len() <= 3);
    }

    #[test]
    fn without_bookmarks_the_headings_are_what_the_pages_set_apart() {
        let first = format!("BT /F2 18 Tf 72 720 Td (A cell atlas of the seedling root in drought) Tj 0 -30 Td /F2 12 Tf (Introduction) Tj {TEXT} ET");
        let second = format!("BT /F2 12 Tf 72 720 Td (Results) Tj 0 -20 Td /F2 11 Tf (Cells of the endodermis are lost first) Tj {TEXT} ET");
        let third = format!("BT /F2 12 Tf 72 720 Td (Discussion) Tj {TEXT} 0 -40 Td /F2 10 Tf (Figure 3 Cells that were lost) Tj ET");
        let headings = of_file(file(&[&first, &second, &third], |_| vec![]), 10);
        assert_eq!(headings.iter().map(|h| (h.title.as_str(), h.level, h.page)).collect::<Vec<_>>(), [("Introduction", 1, 1), ("Results", 1, 2), ("Cells of the endodermis are lost first", 2, 2), ("Discussion", 1, 3)]);
    }

    #[test]
    fn a_place_stands_under_the_heading_over_it() {
        let heading = |page, top| Heading { title: String::new(), level: 1, page, top };
        let headings = [heading(1, 300.), heading(2, 100.), heading(4, 50.)];
        assert_eq!([(1, 350.), (2, 99.), (2, 100.), (3, 0.), (9, 0.)].map(|(page, down)| at(&headings, page, down)), [Some(0), Some(0), Some(1), Some(1), Some(2)]);
        // Over the first heading, on its page: that one is what is come to. Before its page there is none.
        assert_eq!((at(&headings, 1, 0.), at(&headings[1..], 1, 0.)), (Some(0), None));
        assert_eq!((numbered("2.1 | Ethics"), numbered("3. Results"), numbered("2024"), numbered("Results")), (Some(2), Some(1), None, None));
    }
}
