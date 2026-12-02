//! 图片分析's hands: what `wisp_core::audit::pictures` decides is done to files here. The figures of a PDF are
//! cut out of its pages as pictures (the pages drawn with hayro, as the window draws them, where `figref` says
//! the figures are), a picture file is read as a figure by itself, the panels of a record are read out of their
//! figures' pictures to be compared, and what was found is drawn as a picture a person can look at: the two
//! panels side by side with the region they share outlined.

use crate::pages;
use image::{Rgb, RgbImage};
use std::path::{Path, PathBuf};
use wisp_core::audit::gray::{Gray, Tones};
use wisp_core::audit::pictures::{self, Compared, Embedded, Figure, Kept, Lead, Picturing, Progress, Proposed, Source, MOST_FIGURES};
use wisp_core::figref;
use wisp_core::pdftext::{self, Ink};

/// Pixels to a point a figure is cut at, and the longest a page is drawn.
const SCALE: f32 = 2.5;
const LONGEST: f32 = 4200.0;
/// Pages of a PDF read for figures.
const PAGES: usize = 400;
/// How large a panel is shown in a lead's picture, and the gap between two.
const SHOWN: (u32, u32) = (560, 420);
const GAP: u32 = 24;
const OUTLINE: Rgb<u8> = Rgb([230, 30, 30]);

/// Said of a file that was read and holds no figure.
pub const NO_FIGURE: &str = "没有找到图。";

/// The picture formats a figure can be handed in as.
pub const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];

pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURES.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// A picture in the readings the engine wants.
pub fn tones(picture: &RgbImage) -> Tones {
    Tones::of(picture.width() as usize, picture.height() as usize, picture.as_raw())
}

pub fn open(path: &Path) -> Result<RgbImage, String> {
    Ok(image::open(path).map_err(|err| format!("图片读不出来：{err}"))?.to_rgb8())
}

/// The panels a picture proposes when nothing says what in it is a photograph: cut along its gutters.
pub fn proposed(picture: &RgbImage) -> Vec<Proposed> {
    pictures::propose(&tones(picture), None)
}

/// The panels a figure of a PDF proposes: the photographs its page embeds there, each cut along its own gutters
/// when it has some (a plate of micrographs set as one picture); nothing for a figure that is drawn.
fn proposed_in(picture: &RgbImage, figure: [f32; 4], embedded: &[[f32; 4]], scale: f32) -> Vec<Proposed> {
    let tones = tones(picture);
    match pictures::embedded(figure, embedded, scale, (tones.luma.w, tones.luma.h)) {
        Embedded::Drawn => vec![],
        Embedded::Whole(whole) => pictures::propose(&tones, Some(whole)),
        Embedded::Photographs(found) => found.into_iter().flat_map(|rect| {
            let cut = pictures::propose(&tones, Some(rect));
            if cut.len() > 1 { cut } else {
                let why = pictures::judged(&tones.cut(rect));
                vec![Proposed { rect, left: !why.is_empty(), why }]
            }
        }).collect(),
    }
}

/// What is to be said of a box drawn by hand in a figure: whether it is compared as it stands.
pub fn judged(picture: &RgbImage, rect: [usize; 4]) -> &'static str {
    pictures::judged(&tones(picture).cut(rect))
}

/// What reading files for their figures brings: each file's line, with why it gave nothing when it did, and every
/// figure with the panels it proposes.
pub type Found = (Vec<Source>, Vec<(Figure, Vec<Proposed>)>);

/// Read the files for their figures, and write each figure's picture into `folder`. `files` are each file's
/// place and the record's line for it. `tag` begins the names of the pictures, so that those of files added later
/// are not written over the ones there. `said` is told which file is being read.
pub fn find(files: &[(PathBuf, Source)], folder: &Path, tag: &str, said: &mut dyn FnMut(usize, usize, &str)) -> Result<Found, String> {
    std::fs::create_dir_all(folder).map_err(|err| format!("无法建立存放图片的文件夹：{err}"))?;
    let (mut sources, mut figures): (Vec<Source>, Vec<(Figure, Vec<Proposed>)>) = (vec![], vec![]);
    for (at, (path, source)) in files.iter().enumerate() {
        said(at, files.len(), &source.name);
        let mut source = Source { error: String::new(), ..source.clone() };
        let before = figures.len();
        let read = if figures.len() >= MOST_FIGURES { Err(format!("图已经有 {MOST_FIGURES} 张，没有再读。")) } else if is_pdf(path) { pdf_figures(path, at, folder, tag, &mut source, &mut figures) } else { picture_figure(path, at, folder, tag, &mut figures) };
        match read {
            Err(error) => source.error = error,
            Ok(()) if figures.len() == before => source.error = NO_FIGURE.into(),
            Ok(()) => {}
        }
        sources.push(source);
    }
    figures.truncate(MOST_FIGURES);
    Ok((sources, figures))
}

fn keep(picture: &RgbImage, folder: &Path, name: &str) -> Result<(), String> {
    picture.save_with_format(folder.join(name), image::ImageFormat::Png).map_err(|err| format!("图片写不出来：{err}"))
}

/// A picture file is a figure by itself.
fn picture_figure(path: &Path, source: usize, folder: &Path, tag: &str, figures: &mut Vec<(Figure, Vec<Proposed>)>) -> Result<(), String> {
    let picture = open(path)?;
    let name = format!("{tag}s{source}.png");
    keep(&picture, folder, &name)?;
    figures.push((Figure { source, picture: name, w: picture.width() as usize, h: picture.height() as usize, ..Default::default() }, proposed(&picture)));
    Ok(())
}

/// The figures of a PDF: where `figref` finds them, cut out of the pages as they are drawn.
fn pdf_figures(path: &Path, source: usize, folder: &Path, tag: &str, line: &mut Source, figures: &mut Vec<(Figure, Vec<Proposed>)>) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|err| format!("无法读取文件：{err}"))?;
    let read = figref::file_index(data.clone(), PAGES).ok_or("无法解析这个 PDF。")?;
    let sizes = read.sizes.clone();
    line.pages = sizes.len();
    let kept = figref::to_keep(&read.index, |page| sizes.get(page).copied().unwrap_or((595., 842.)), "", &[]);
    let pages: Vec<usize> = kept.iter().map(|keep| keep.page - 1).collect();
    // What each of those pages embeds as a picture: a figure's photographs, where its charts are drawn.
    let mut embedded: Vec<(usize, [f32; 4])> = vec![];
    pdftext::pages_drawn(data.clone(), PAGES, &mut |page, _, drawings, _| {
        if pages.contains(&page) { embedded.extend(drawings.iter().filter(|drawing| drawing.ink == Ink::Picture && !drawing.pale).map(|drawing| (page, drawing.rect))) }
    });
    let mut failed = None;
    pages::draw(data, |index| pages.contains(&index), pages.len().max(1), |w, h| SCALE.min(LONGEST / w.max(h).max(1.)), &mut |index, drawn| {
        let scale = drawn.width as f32 / drawn.size.0.max(1.);
        let Some(page) = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba) else { return Ok(()) };
        for (nth, one) in kept.iter().filter(|keep| keep.page - 1 == index).enumerate() {
            let [x0, y0, x1, y1] = one.bbox.map(|v| (v * scale).round().max(0.) as u32);
            let (x1, y1) = (x1.min(drawn.width), y1.min(drawn.height));
            if x1 <= x0 + 8 || y1 <= y0 + 8 { continue }
            let picture = image::DynamicImage::ImageRgba8(image::imageops::crop_imm(&page, x0, y0, x1 - x0, y1 - y0).to_image()).to_rgb8();
            let name = format!("{tag}s{source}-p{}-{}.png", index + 1, nth + 1);
            if let Err(error) = keep(&picture, folder, &name) {
                failed = Some(error);
                continue;
            }
            let here: Vec<[f32; 4]> = embedded.iter().filter(|(page, _)| *page == index).map(|(_, rect)| *rect).collect();
            let panels = proposed_in(&picture, one.bbox, &here, scale);
            figures.push((Figure { source, page: index + 1, label: one.label.clone(), rect: one.bbox, picture: name, w: picture.width() as usize, h: picture.height() as usize, ..Default::default() }, panels));
        }
        Ok(())
    })?;
    match failed {
        Some(error) if figures.is_empty() => Err(error),
        _ => Ok(()),
    }
}

/// The pixels of the panels that are compared, each by its id: every figure's picture is read once.
pub fn panel_pixels(run: &Picturing, folder: &Path) -> Vec<(usize, Gray)> {
    let mut pixels = vec![];
    for figure in &run.figures {
        let wanted: Vec<_> = run.panels_of(figure.id).filter(|panel| !panel.left).collect();
        if wanted.is_empty() { continue }
        let Ok(picture) = open(&folder.join(&figure.picture)) else { continue };
        let strongest = tones(&picture).strongest;
        pixels.extend(wanted.into_iter().map(|panel| (panel.id, strongest.cut(panel.rect))));
    }
    pixels
}

/// A panel cut out of its figure, made no larger than it is shown, and by how much it was made smaller.
fn shown(run: &Picturing, folder: &Path, panel: usize) -> Option<(RgbImage, f32)> {
    let panel = run.panel(panel)?;
    let figure = run.figure(panel.figure)?;
    let picture = open(&folder.join(&figure.picture)).ok()?;
    let [x0, y0, x1, y1] = panel.rect.map(|v| v as u32);
    let (x1, y1) = (x1.min(picture.width()), y1.min(picture.height()));
    if x1 <= x0 || y1 <= y0 { return None }
    let cut = image::imageops::crop_imm(&picture, x0, y0, x1 - x0, y1 - y0).to_image();
    let by = (SHOWN.0 as f32 / cut.width() as f32).min(SHOWN.1 as f32 / cut.height() as f32).min(1.0);
    if by >= 1.0 { return Some((cut, 1.0)) }
    Some((image::imageops::resize(&cut, ((cut.width() as f32 * by).round() as u32).max(1), ((cut.height() as f32 * by).round() as u32).max(1), image::imageops::FilterType::Triangle), by))
}

/// A line three pixels wide.
fn line(picture: &mut RgbImage, from: [f32; 2], to: [f32; 2]) {
    let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).ceil().max(1.0) as usize;
    for step in 0..=steps {
        let share = step as f32 / steps as f32;
        let (x, y) = ((from[0] + (to[0] - from[0]) * share).round() as i64, (from[1] + (to[1] - from[1]) * share).round() as i64);
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (x, y) = (x + dx, y + dy);
            if x >= 0 && y >= 0 && (x as u32) < picture.width() && (y as u32) < picture.height() { picture.put_pixel(x as u32, y as u32, OUTLINE) }
        }
    }
}

fn outline(picture: &mut RgbImage, corners: &[[f32; 2]], by: f32) {
    for (n, corner) in corners.iter().enumerate() {
        let next = corners[(n + 1) % corners.len()];
        line(picture, [corner[0] * by, corner[1] * by], [next[0] * by, next[1] * by]);
    }
}

/// What a lead found, as a picture: the two panels side by side with the region they share outlined; for a lead
/// within one panel, that panel with both places, or with the trace, outlined.
pub fn evidence(run: &Picturing, folder: &Path, lead: &Lead) -> Option<RgbImage> {
    let (mut first, by) = shown(run, folder, lead.first)?;
    match &lead.found {
        Some(found) => {
            outline(&mut first, &found.outline_1, by);
            if lead.first == lead.second {
                outline(&mut first, &found.outline_2, by);
                return Some(first);
            }
            let (mut second, by) = shown(run, folder, lead.second)?;
            outline(&mut second, &found.outline_2, by);
            let mut both = RgbImage::from_pixel(first.width() + GAP + second.width(), first.height().max(second.height()), Rgb([255, 255, 255]));
            image::imageops::replace(&mut both, &first, 0, 0);
            image::imageops::replace(&mut both, &second, (first.width() + GAP) as i64, 0);
            Some(both)
        }
        None => {
            if lead.outline.len() >= 3 { outline(&mut first, &lead.outline, by) }
            Some(first)
        }
    }
}

/// The file beside a record's pictures that holds what was compared so far.
const KEPT: &str = "compared.json";

/// Compare the panels of a record that are to be compared, and write a picture for each lead into `folder`.
/// `tag` goes into those pictures' names, so that one comparison's are not taken for an earlier one's. What was
/// compared before (`Kept`, a file in `folder`) is not compared again. Stopped, what comes is how many pairs are
/// through, of how many; what was compared is kept.
pub fn compare(run: &Picturing, folder: &Path, tag: &str, stop: &(dyn Fn() -> bool + Sync), report: &mut dyn FnMut(Progress)) -> Result<Compared, (usize, usize)> {
    let pixels = panel_pixels(run, folder);
    let mut kept: Kept = std::fs::read(folder.join(KEPT)).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
    kept.fit(run);
    let came = pictures::compare(&pixels, &|id| run.panel_name(id), &mut kept, stop, report);
    // Not kept, a later comparing begins anew: nothing is lost but its time.
    if let Ok(body) = serde_json::to_vec(&kept) { let _ = std::fs::write(folder.join(KEPT), body); }
    let Some(mut came) = came else { return Err(kept.through(run)) };
    for lead in came.leads.iter_mut() {
        let name = format!("lead-{tag}-{}.png", lead.id);
        if evidence(run, folder, lead).is_some_and(|picture| keep(&picture, folder, &name).is_ok()) { lead.evidence = name }
    }
    Ok(came)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::audit::pictures::Stage;

    /// A picture with a grainy, blobby ground at a box, white elsewhere: something a photograph's points are found in.
    fn paint(picture: &mut RgbImage, [x0, y0, x1, y1]: [u32; 4], seed: u32) {
        let mut state = seed.wrapping_mul(2654435761) | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let blobs: Vec<(f32, f32, f32, f32)> = (0..((x1 - x0) * (y1 - y0) / 240).max(10)).map(|_| ((x0 + next() % (x1 - x0)) as f32, (y0 + next() % (y1 - y0)) as f32, 3.0 + (next() % 8) as f32, (next() % 200) as f32 - 100.0)).collect();
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut tones = vec![110.0f32; w * h];
        for (cx, cy, radius, tone) in blobs {
            for y in (cy - 3.0 * radius).max(y0 as f32) as u32..((cy + 3.0 * radius) as u32).min(y1) {
                for x in (cx - 3.0 * radius).max(x0 as f32) as u32..((cx + 3.0 * radius) as u32).min(x1) {
                    let (dx, dy) = ((x as f32 - cx) / radius, (y as f32 - cy) / radius);
                    tones[(y - y0) as usize * w + (x - x0) as usize] += tone * (-(dx * dx + dy * dy) / 2.0).exp();
                }
            }
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let tone = (tones[(y - y0) as usize * w + (x - x0) as usize] + (next() % 9) as f32 - 4.0).clamp(0.0, 250.0) as u8;
                picture.put_pixel(x, y, Rgb([tone, tone, tone]));
            }
        }
    }

    #[test]
    fn a_picture_file_is_a_figure_its_panels_are_compared_and_the_lead_is_drawn() {
        let folder = std::env::temp_dir().join(format!("wisp-pictured-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        // Two panels side by side, the second a part of the first, and a third that is something else.
        let mut figure = RgbImage::from_pixel(760, 260, Rgb([255, 255, 255]));
        paint(&mut figure, [10, 10, 250, 250], 7);
        paint(&mut figure, [510, 10, 750, 250], 9);
        for y in 0..200 { for x in 0..200 { let pixel = *figure.get_pixel(30 + x, 30 + y); figure.put_pixel(280 + x, 30 + y, pixel) } }
        let file = folder.join("figure.png");
        figure.save(&file).unwrap();
        assert!(is_picture(&file) && !is_pdf(&file) && is_pdf(Path::new("a.PDF")) && !is_picture(Path::new("a.xlsx")));
        let check = folder.join("check");
        let mut said = vec![];
        let (sources, figures) = find(&[(file, Source { name: "figure.png".into(), ..Default::default() })], &check, "a-", &mut |at, of, name| said.push((at, of, name.to_string()))).unwrap();
        assert_eq!((said, sources[0].error.as_str(), figures.len()), (vec![(0, 1, "figure.png".to_string())], "", 1));
        assert_eq!(figures[0].1.iter().map(|one| (one.rect, one.left)).collect::<Vec<_>>(), vec![([10, 10, 250, 250], false), ([280, 30, 480, 230], false), ([510, 10, 750, 250], false)]);
        let mut run = Picturing::new("figure", sources.clone());
        run.found(sources, figures);
        assert!(check.join(&run.figures[0].picture).is_file());
        assert_eq!(panel_pixels(&run, &check).iter().map(|(id, gray)| (*id, gray.w, gray.h)).collect::<Vec<_>>(), vec![(2, 240, 240), (3, 200, 200), (4, 240, 240)]);
        assert_eq!(compare(&run, &check, "a", &|| true, &mut |_| {}), Err((0, 3)));
        let came = compare(&run, &check, "a", &|| false, &mut |_| {}).unwrap();
        let (leads, checks) = (&came.leads, &came.checks);
        assert_eq!(leads.iter().map(|lead| (lead.kind.as_str(), lead.first, lead.second, lead.evidence.as_str())).collect::<Vec<_>>(), vec![("reuse", 2, 3, "lead-a-1.png")], "{checks:?}");
        // The lead's picture: both panels, the shared region outlined in each.
        let drawn = open(&check.join("lead-a-1.png")).unwrap();
        assert_eq!((drawn.width(), drawn.height()), (240 + GAP + 200, 240));
        assert!(drawn.pixels().filter(|pixel| **pixel == OUTLINE).count() > 2000);
        run.finish(came);
        assert_eq!(run.stage, Stage::Done);
        // A box drawn by hand on the white between the panels is all but empty.
        let picture = open(&check.join(&run.figures[0].picture)).unwrap();
        assert_eq!((judged(&picture, [252, 0, 278, 260]), judged(&picture, [10, 10, 250, 250])), (pictures::EMPTY, ""));
        // A file that is no picture says so, and with nothing read there is nothing to go on.
        let bad = folder.join("bad.png");
        std::fs::write(&bad, b"not a picture").unwrap();
        let (sources, figures) = find(&[(bad, Source { name: "bad.png".into(), ..Default::default() })], &check, "b-", &mut |_, _, _| {}).unwrap();
        run.found(sources, figures);
        assert!(run.stage == Stage::Finding && run.error.starts_with("bad.png：图片读不出来"), "{}", run.error);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
