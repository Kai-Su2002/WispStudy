//! A report of the figures found in a PDF, for an issue: when a person thinks the figures of a file came out
//! wrong, one zip holds the file itself, byte for byte, and what was found in it as data, so that whoever opens
//! the issue can read the very file with `figure_probe` and see the same boxes.
//!
//! `figures.json` says, every page counted from 1 and every box `[x0, y0, x1, y1]` in the page's points from its
//! top left: the app's version; the file's name, size, `sha256` and page count; each page's size; what the file
//! sets its text in (`figfind::Frame`); every place of the `figref::Index` (the caption's number and box, how
//! surely it is one, the figure's box on that page when one was found there, the page and box of the figure when
//! it stands on another, and none at all for a caption that found nothing: a miss is as much a report as a wrong
//! box); every large piece no caption of its page takes; what the gallery showed (`figref::to_keep`), each with
//! what the person said is wrong with it (`Wrong`); and the person's own boxes (`Own`), for figures that were
//! not found at all. Of a legend only its first line goes in, and nothing else of the library.

use crate::figfind::Frame;
use crate::figref::{Index, Keep, Kind, Series};
use serde_json::{Value, json};

/// What GitHub takes as an attachment to an issue, at most.
pub const ATTACH_MOST: u64 = 25 * 1024 * 1024;

/// What a person says is wrong with a figure the gallery showed. The key is what the report says; the label
/// what the window says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrong {
    /// The box takes in more than the figure: text, a figure beside it.
    TooWide,
    /// The box leaves part of the figure out.
    CutShort,
    /// What the box frames is no figure.
    NotAFigure,
    /// The number or the legend is not this figure's.
    WrongCaption,
}

impl Wrong {
    pub const ALL: [Wrong; 4] = [Wrong::TooWide, Wrong::CutShort, Wrong::NotAFigure, Wrong::WrongCaption];

    pub fn key(self) -> &'static str {
        match self {
            Wrong::TooWide => "too_wide",
            Wrong::CutShort => "cut_short",
            Wrong::NotAFigure => "not_a_figure",
            Wrong::WrongCaption => "wrong_caption",
        }
    }

    /// In the interface's words (a key of the window's catalogue).
    pub fn label(self) -> &'static str {
        match self {
            Wrong::TooWide => "框得太大",
            Wrong::CutShort => "框得不全",
            Wrong::NotAFigure => "这不是图",
            Wrong::WrongCaption => "图号或图注不对",
        }
    }
}

/// A box the person drew themself on a page of the file: a figure that was not found, as they see it.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// 1-based.
    pub page: usize,
    pub bbox: [f32; 4],
    /// A dashed frame left with 截图 → 标记 (`marked`), or a figure of 图片库 cut from this file by hand (`kept`).
    pub from: &'static str,
}

/// The person's boxes of a file: every dashed frame on its pages, and every figure of the library cut from it
/// whose box matches none that was found (`figure::same_piece`). Pages are 1-based.
pub fn own_boxes(marked: &[(usize, [f32; 4])], kept: &[(usize, [f32; 4])], found: &[Keep]) -> Vec<Own> {
    let mut out: Vec<Own> = marked.iter().map(|(page, bbox)| Own { page: *page, bbox: *bbox, from: "marked" }).collect();
    for (page, bbox) in kept {
        if found.iter().any(|keep| keep.page == *page && crate::figure::same_piece(keep.bbox, *bbox)) { continue }
        out.push(Own { page: *page, bbox: *bbox, from: "kept" });
    }
    out.sort_by(|a, b| a.page.cmp(&b.page).then(a.bbox[1].total_cmp(&b.bbox[1])));
    out
}

/// What goes into a report besides the file's bytes.
pub struct Report<'a> {
    /// The app's version.
    pub app: &'a str,
    /// The file's own name, as it goes into the zip.
    pub name: &'a str,
    pub index: &'a Index,
    /// Each page's size in points, by 0-based page.
    pub sizes: &'a [(f32, f32)],
    pub frame: Option<Frame>,
    /// What the gallery showed, in its order, each with what the person said is wrong with it.
    pub shown: &'a [(Keep, Option<Wrong>)],
    pub own: &'a [Own],
}

const UNITS: &str = "Pages count from 1. Every box is [x0, y0, x1, y1] in the page's points (1/72 inch), measured from the page's top left corner, as the page is in the file (not turned).";

fn rounded(bbox: [f32; 4]) -> Vec<f64> {
    bbox.iter().map(|at| (*at as f64 * 100.).round() / 100.).collect()
}

fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

/// `figures.json`, of the file whose bytes are `pdf`.
pub fn json(report: &Report, pdf: &[u8]) -> Value {
    let kind = |kind: Kind| match kind { Kind::Figure => "figure", Kind::Table => "table", Kind::Scheme => "scheme" };
    let series = |series: Series| match series { Series::Main => "main", Series::Supplementary => "supplementary", Series::Extended => "extended" };
    let places: Vec<Value> = report.index.places().iter().map(|place| json!({
        "page": place.page + 1,
        "label": place.shown.label,
        "legend": first_line(&place.shown.legend),
        "key": { "kind": kind(place.shown.key.kind), "series": series(place.shown.key.series), "number": place.shown.key.number },
        "weight": place.shown.weight,
        "caption": rounded(place.shown.caption),
        "figure": place.shown.figure.map(rounded),
        "apart": place.apart.map(|(page, bbox)| json!({ "page": page + 1, "box": rounded(bbox) })),
    })).collect();
    let loose: Vec<Value> = report.index.loose().iter().map(|(page, bbox)| json!({ "page": page + 1, "box": rounded(*bbox) })).collect();
    let shown: Vec<Value> = report.shown.iter().map(|(keep, wrong)| json!({
        "page": keep.page,
        "box": rounded(keep.bbox),
        "label": keep.label,
        "legend": first_line(&keep.legend),
        "held": keep.held,
        "wrong": wrong.map(Wrong::key),
    })).collect();
    let person: Vec<Value> = report.own.iter().map(|own| json!({ "page": own.page, "box": rounded(own.bbox), "from": own.from })).collect();
    json!({
        "report": "wisp-study figures",
        "version": 1,
        "app": report.app,
        "units": UNITS,
        "file": { "name": report.name, "bytes": pdf.len(), "sha256": crate::update::sha256(pdf), "pages": report.sizes.len() },
        "pageSizes": report.sizes.iter().map(|(w, h)| vec![*w, *h]).collect::<Vec<_>>(),
        "frame": report.frame.map(|frame| json!({ "pageSize": [frame.page.0, frame.page.1], "box": rounded(frame.rect) })),
        "places": places,
        "loose": loose,
        "shown": shown,
        "person": person,
    })
}

/// What `README.txt` says.
fn readme(name: &str) -> String {
    format!(
        "Wisp Study figure report\n\
         ========================\n\n\
         A person found that the figures Wisp Study found in a PDF came out wrong. This archive holds the PDF\n\
         itself, unchanged ({name}), and what was found in it (figures.json).\n\n\
         To see the same result, run the finder on the very file from the repository:\n\n\
         \x20   cargo run --release -p wisp_net --example figure_probe -- \"{name}\" --pages --out <dir> --layers\n\n\
         and compare the boxes with figures.json.\n\n\
         figures.json\n\
         ------------\n\
         {UNITS}\n\n\
         - file: name, size, sha256 and page count of the PDF in this archive.\n\
         - pageSizes: each page's width and height in points.\n\
         - frame: what the file sets its text in (figfind::Frame), or null.\n\
         - places: every caption the finder read (figref::Index), with its number (key), how surely it is a\n\
         \x20 caption (weight), the caption's box, the figure's box when found on the same page, and `apart` (page and\n\
         \x20 box) when the figure was found on another page. A caption with neither found no figure.\n\
         - loose: large pieces no caption of their page takes.\n\
         - shown: the figures the gallery showed (figref::to_keep), with `held` (the library had kept it) and\n\
         \x20 `wrong`, what the person marked wrong: too_wide (the box takes in more than the figure), cut_short (it\n\
         \x20 leaves part of the figure out), not_a_figure, wrong_caption (the number or legend is not this figure's);\n\
         \x20 null when unmarked.\n\
         - person: boxes the person drew themself, for figures that were not found: `marked` is a frame left with\n\
         \x20 the screenshot tool's mark, `kept` a figure they cut by hand into the figure library that matches no\n\
         \x20 figure found.\n\n\
         Only the first line of a legend is included, and nothing else of the person's library.\n"
    )
}

/// The report as one zip: the file under its own name, `figures.json` and `README.txt`.
pub fn zip(report: &Report, pdf: &[u8]) -> Vec<u8> {
    let figures = serde_json::to_vec_pretty(&json(report, pdf)).unwrap_or_default();
    let readme = readme(report.name);
    crate::manuscript::stored_zip(&[(report.name, pdf), ("figures.json", &figures), ("README.txt", readme.as_bytes())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figref::{Key, Shown};

    fn shown(number: u16, caption: [f32; 4], figure: Option<[f32; 4]>) -> Shown {
        Shown { key: Key { kind: Kind::Figure, series: Series::Main, number }, label: format!("Fig. {number}"), legend: "First line.\nSecond line, left out.".into(), caption, figure, weight: 2 + 2 * figure.is_some() as u8 }
    }

    #[test]
    fn a_report_holds_the_file_what_was_found_and_what_the_person_said() {
        let mut index = Index::default();
        // Fig. 1 under its caption; Fig. 2's caption found nothing (a miss); a piece no caption takes on page 4, too
        // far from the caption to be its figure.
        index.add(0, vec![shown(1, [60., 400., 500., 412.], Some([60., 60., 500., 390.])), Shown { weight: 1, ..shown(2, [60., 700., 500., 712.], None) }], vec![], 842.);
        index.add(3, vec![], vec![[100., 300., 495., 560.]], 842.);
        index.settle();
        let sizes = [(595., 842.); 4];
        let kept = crate::figref::to_keep(&index, |page| sizes[page], "R1", &[]);
        let shown: Vec<(Keep, Option<Wrong>)> = kept.iter().cloned().zip([Some(Wrong::TooWide), None]).collect();
        // A dashed frame, a figure kept by hand that was found too, and one that was not.
        let own = own_boxes(&[(2, [50., 600., 300., 800.])], &[(1, [60., 60., 500., 390.]), (1, [300., 420., 560., 690.])], &kept);
        assert_eq!(own.iter().map(|own| (own.page, own.from)).collect::<Vec<_>>(), vec![(1, "kept"), (2, "marked")]);
        let pdf = b"%PDF-1.4 a file".to_vec();
        let report = Report { app: "9.9.9", name: "paper.pdf", index: &index, sizes: &sizes, frame: None, shown: &shown, own: &own };
        let value = json(&report, &pdf);
        assert_eq!(value["file"]["sha256"], crate::update::sha256(&pdf));
        assert_eq!((value["file"]["pages"].as_u64(), value["file"]["bytes"].as_u64()), (Some(4), Some(pdf.len() as u64)));
        let places = value["places"].as_array().unwrap();
        // Pages count from 1; the miss is there, with no figure; a legend is its first line.
        assert_eq!((places[0]["page"].as_u64(), places[0]["figure"][0].as_f64()), (Some(1), Some(60.)));
        assert_eq!((places[1]["label"].as_str(), places[1]["figure"].is_null(), places[1]["apart"].is_null()), (Some("Fig. 2"), true, true));
        assert_eq!(places[0]["legend"], "First line.");
        assert_eq!(value["loose"][0]["page"], 4);
        assert_eq!(value["shown"].as_array().unwrap().iter().map(|shown| shown["wrong"].as_str()).collect::<Vec<_>>(), vec![Some("too_wide"), None]);
        assert_eq!(value["shown"][0]["box"][0].as_f64(), Some(54.));
        assert_eq!(value["person"].as_array().unwrap().iter().map(|own| (own["page"].as_u64().unwrap(), own["from"].as_str().unwrap())).collect::<Vec<_>>(), vec![(1, "kept"), (2, "marked")]);
        // One zip: the file byte for byte, and the two texts.
        let zip = zip(&report, &pdf);
        assert!(zip.starts_with(b"PK\x03\x04"));
        assert!(zip.windows(pdf.len()).any(|window| window == pdf.as_slice()));
        for name in ["paper.pdf", "figures.json", "README.txt"] { assert!(zip.windows(name.len()).any(|window| window == name.as_bytes()), "{name}") }
    }
}
