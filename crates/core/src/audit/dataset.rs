//! The panels a person settled on as training data: one zip of the figures' pictures and what is framed in them, in
//! COCO's detection format, which the common trainers read as it is, with what was done to the frames beside it.
//!
//! `annotations.json` has an image for every figure and an annotation for every panel, its box `[x, y, width, height]` in
//! the picture's pixels. What the person said of a frame is in three things, and they are kept apart because they mean
//! different things to whoever learns from them: one ticked is wanted (`compared`); one only unticked is framed as it
//! should be and not wanted (`left_out`); one removed was no panel (`removed`, with the box it was proposed with). A part
//! of a picture without a frame says nothing: what was not found and is not needed is not drawn.
//!
//! A panel may have units (`panels::units`), each an annotation of its own that names the one it is in (`parent_id`): who wants
//! one frame to an exposure takes those without, and who learns where an exposure parts takes both.
//!
//! Beside COCO's own fields, which a reader passes over: where the figure came from, whether a person drew or moved the
//! box and what had been proposed, and the whole log (`operations`, as `marks::Operation` has it). The pictures are named
//! by the check too, so that the exports of many papers go into one folder.

use super::panels::Box4;
use super::pictures::{Picturing, EMPTY, PLOT, SMALL};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// The categories, by their numbers.
const CATEGORIES: [(usize, &str); 2] = [(1, "compared"), (2, "left_out")];

const README: &str = "Panels framed in the figures of papers, as training data.\n\n\
    images/            the figures, as pictures\n\
    annotations.json   the frames, in COCO's detection format; every box is [x, y, width, height] in the picture's pixels\n\n\
    What the frames mean\n\
    \x20 category 1, compared   a panel the person wants compared: as a rule a photograph (a micrograph, a blot)\n\
    \x20 category 2, left_out   a panel framed as it is, and not wanted: unticked, or left out when it was proposed\n\
    \x20 removed                boxes that were proposed and that the person removed: no panel, or framed wrongly\n\
    \x20 no frame               says nothing: panels that were not found and are not needed are not drawn.\n\
    \x20                        Do not take the rest of a picture for background.\n\n\
    Fields beside COCO's own\n\
    \x20 images: source (the file), sha256 (of that file), page (from 1; 0 for a picture file), page_box\n\
    \x20   ([x0, y0, x1, y1] in the page's points from its top left), label (what the legend calls it)\n\
    \x20 annotations: parent_id (null for a panel: one exposure, such as a photograph, a plate or a strip of a blot; for a\n\
    \x20   unit of one, such as a row of the plate or a cell of a grid, the annotation it lies in), by_hand (a person drew,\n\
    \x20   cut, moved or resized this box), proposed_bbox (the box it was proposed with; null for one a person drew or cut),\n\
    \x20   because (why it was left out when it was proposed: chart, empty, small; empty\n\
    \x20   once a person decided)\n\n\
    operations, in the order they were done\n\
    \x20 what: draw, move, resize, tick, untick, remove (a panel); cut (a unit that came of a person cutting a panel into\n\
    \x20   rows and columns, one entry for each, all with one time; parent_id is the panel); propose (panels looked for in a figure on request);\n\
    \x20   add_figure, remove_figure (a figure with all its panels); restore (a panel back by undo or redo)\n\
    \x20 by: undo or redo, when that did it. An operation taken back stays in the list, followed by its undo.\n\
    \x20 image_id, annotation_id (null for a figure), page, sha256, parent_id, from and to (boxes)\n\
    \x20 Presses of an arrow key that follow one another are one move.\n";

/// What a figure's picture is called in the zip.
fn picture_name(run: &Picturing, picture: &str) -> String {
    format!("{}-{picture}", run.id)
}

/// A box as COCO has it.
fn bbox([x0, y0, x1, y1]: Box4) -> [usize; 4] {
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

/// The figures and their panels as COCO has them. `app` is the version that wrote it.
pub fn coco(run: &Picturing, app: &str) -> Value {
    let images: Vec<Value> = run.figures.iter().map(|figure| {
        let source = run.sources.get(figure.source).cloned().unwrap_or_default();
        json!({
            "id": figure.id, "file_name": picture_name(run, &figure.picture), "width": figure.w, "height": figure.h,
            "source": source.name, "sha256": source.sum, "page": figure.page, "page_box": figure.rect, "label": figure.label,
        })
    }).collect();
    let annotations: Vec<Value> = run.panels.iter().map(|panel| {
        let [x0, y0, x1, y1] = panel.rect;
        let because = match panel.why.as_str() { PLOT => "chart", EMPTY => "empty", SMALL => "small", _ => "" };
        json!({
            "id": panel.id, "image_id": panel.figure, "category_id": CATEGORIES[usize::from(panel.left)].0,
            "bbox": bbox(panel.rect), "area": x1.saturating_sub(x0) * y1.saturating_sub(y0), "iscrowd": 0, "segmentation": [[x0, y0, x1, y0, x1, y1, x0, y1]],
            "parent_id": (panel.of > 0).then_some(panel.of), "by_hand": panel.by_hand, "proposed_bbox": run.proposed(panel.id).map(bbox), "because": because,
        })
    }).collect();
    // Those proposed and gone, of the figures that are still there.
    let gone: BTreeSet<(usize, usize)> = run.operations.iter().filter(|done| done.what == "remove" && run.panel(done.panel).is_none() && run.figure(done.figure).is_some()).map(|done| (done.figure, done.panel)).collect();
    let removed: Vec<Value> = gone.into_iter().filter_map(|(figure, panel)| Some(json!({ "id": panel, "image_id": figure, "bbox": bbox(run.proposed(panel)?) }))).collect();
    let operations: Vec<Value> = run.operations.iter().map(|done| json!({
        "at": done.at, "what": done.what, "by": done.by, "image_id": done.figure, "annotation_id": (done.panel > 0).then_some(done.panel), "parent_id": (done.of > 0).then_some(done.of),
        "page": done.page, "sha256": done.file, "from": done.from.map(bbox), "to": done.to.map(bbox),
    })).collect();
    json!({
        "info": { "description": "Panels framed in the figures of a paper", "version": app, "date_created": crate::time::now_iso() },
        "licenses": [],
        "categories": CATEGORIES.map(|(id, name)| json!({ "id": id, "name": name, "supercategory": "panel" })),
        "images": images,
        "annotations": annotations,
        "removed": removed,
        "operations": operations,
    })
}

/// All of it as one zip; `read` gives a figure's picture by its file name in the check's folder.
pub fn zip(run: &Picturing, app: &str, read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let frames = serde_json::to_vec_pretty(&coco(run, app)).map_err(|err| err.to_string())?;
    let pictures = run.figures.iter().map(|figure| Ok((format!("images/{}", picture_name(run, &figure.picture)), read(&figure.picture)?))).collect::<Result<Vec<_>, String>>()?;
    let mut parts: Vec<(&str, &[u8])> = vec![("annotations.json", &frames), ("README.txt", README.as_bytes())];
    parts.extend(pictures.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())));
    Ok(crate::manuscript::stored_zip(&parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::pictures::{Figure, Proposed, Source};

    #[test]
    fn the_frames_are_coco_with_what_the_person_did_to_them() {
        let mut run = Picturing::new("paper", vec![]);
        let figure = |page: usize| Figure { page, label: format!("Fig. {page}"), rect: [10., 20., 300., 200.], picture: format!("p{page}.png"), w: 600, h: 400, ..Default::default() };
        let panel = |rect, why: &'static str| Proposed { rect, left: !why.is_empty(), why, units: vec![] };
        run.found(vec![Source { name: "paper.pdf".into(), sum: "aa".into(), ..Default::default() }], vec![(figure(1), vec![panel([10, 20, 110, 70], ""), panel([200, 0, 300, 90], PLOT), panel([400, 0, 500, 90], "")]), (figure(2), vec![])]);
        let ids: Vec<usize> = run.panels.iter().map(|panel| panel.id).collect();
        let first = run.figures[0].id;
        let steps: [&dyn Fn(&mut Picturing); 4] = [&|run| run.reshape(ids[0], [12, 20, 112, 70]), &|run| run.remove(ids[2]), &|run| { run.draw(first, [0, 100, 50, 150], ""); }, &|run| { let drawn = run.panels.last().unwrap().id; run.remove(drawn) }];
        for step in steps {
            let before = run.clone();
            step(&mut run);
            run.log(&before, "");
        }
        let value = coco(&run, "9.9.9");
        let (images, frames) = (value["images"].as_array().unwrap(), value["annotations"].as_array().unwrap());
        assert_eq!((images.len(), frames.len()), (2, 2));
        assert_eq!((images[0]["source"].as_str(), images[0]["sha256"].as_str(), images[0]["page"].as_u64(), images[0]["width"].as_u64()), (Some("paper.pdf"), Some("aa"), Some(1), Some(600)));
        assert_eq!((&frames[0]["bbox"], &frames[0]["proposed_bbox"], &frames[0]["area"], &frames[0]["image_id"]), (&json!([12, 20, 100, 50]), &json!([10, 20, 100, 50]), &json!(5000), &images[0]["id"]));
        assert_eq!((&frames[0]["category_id"], &frames[0]["by_hand"], &frames[0]["because"]), (&json!(1), &json!(true), &json!("")));
        assert_eq!((&frames[1]["category_id"], &frames[1]["by_hand"], &frames[1]["because"]), (&json!(2), &json!(false), &json!("chart")));
        // Removed is the one proposed, not the slip drawn and removed again; the log has both.
        assert_eq!(value["removed"], json!([{ "id": ids[2], "image_id": first, "bbox": [400, 0, 100, 90] }]));
        assert_eq!(value["operations"].as_array().unwrap().iter().map(|done| done["what"].as_str().unwrap()).collect::<Vec<_>>(), vec!["move", "remove", "draw", "remove"]);
        // Cut by hand: the units name the panel they are in, and so does the log.
        let mut cut = run.clone();
        assert!(cut.part(ids[0], 2, 1));
        cut.log(&run, "");
        let parted = coco(&cut, "9.9.9");
        let (frames, done) = (parted["annotations"].as_array().unwrap(), parted["operations"].as_array().unwrap());
        assert_eq!(frames.iter().map(|one| (one["bbox"].clone(), one["parent_id"].as_u64(), one["by_hand"].as_bool().unwrap())).collect::<Vec<_>>()[..3], [(json!([12, 20, 100, 50]), None, true), (json!([12, 20, 100, 25]), Some(ids[0] as u64), true), (json!([12, 45, 100, 25]), Some(ids[0] as u64), true)]);
        assert_eq!(done[4..].iter().map(|one| (one["what"].as_str().unwrap(), one["parent_id"].as_u64(), one["to"].clone())).collect::<Vec<_>>(), vec![("cut", Some(ids[0] as u64), json!([12, 20, 100, 25])), ("cut", Some(ids[0] as u64), json!([12, 45, 100, 25]))]);
        // The zip holds each picture under the name the data calls it by; one that cannot be read is said.
        let zipped = zip(&run, "9.9.9", |name| Ok(format!("bytes of {name}").into_bytes())).unwrap();
        for part in [format!("images/{}", images[1]["file_name"].as_str().unwrap()), "bytes of p2.png".into(), "annotations.json".into()] { assert!(zipped.windows(part.len()).any(|window| window == part.as_bytes()), "{part}") }
        assert_eq!(zip(&run, "9.9.9", |name| Err(name.to_string())).unwrap_err(), "p1.png");
    }
}
