//! 图片分析's hands: what `wisp_core::audit::pictures` decides is done to files here. The figures of a PDF are
//! cut out of its pages as pictures (the pages drawn with hayro, as the window draws them but for what a reader marked on
//! them: a highlight over a figure tints it, and is no part of it; where `figref` says
//! the figures are; a PDF that is a figure itself, exported to a page of its own, is taken whole, and so is any page
//! the person takes, `take`), a picture file is read as a figure by itself, the panels of a record are read out of their
//! figures' pictures to be compared, and what was found is drawn as a picture a person can look at: the two
//! panels side by side with the region they share outlined.

use crate::pages;
use image::{Rgb, RgbImage};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wisp_core::audit::gray::{median, Gray, Tones};
use wisp_core::audit::pictures::{self, Compared, Embedded, Figure, Finds, Kept, Lead, Likest, Picturing, Progress, Proposed, Read, Source, MOST_FIGURES};
use wisp_core::audit::reuse;
use wisp_core::figfind::{self, Sheet};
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
            if cut.len() > 1 { cut } else { vec![pictures::proposal(&tones, rect)] }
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

/// A file handed in that was marked before: its place among those handed in, the record it was marked in, with the
/// pictures named as they are in this check's folder now, its place there, and what was compared in it.
pub struct Earlier {
    pub at: usize,
    pub run: Picturing,
    pub source: usize,
    pub kept: Kept,
}

/// Read the files handed in as `find` does, but for those that were marked before in a library under `root`, which go
/// on from there: what was done last in any of them counts, and its pictures are copied into `folder`. Without a `root`
/// all are read. `own` is the check they come into, which is no earlier one.
pub fn bring(files: &[(PathBuf, Source)], root: Option<&Path>, own: &str, folder: &Path, tag: &str, said: &mut dyn FnMut(usize, usize, &str)) -> Result<(Found, Vec<Earlier>), String> {
    let files: Vec<(PathBuf, Source)> = files.iter().map(|(path, source)| (path.clone(), Source { sum: std::fs::read(path).map(|bytes| wisp_core::update::sha256(&bytes)).unwrap_or_default(), ..source.clone() })).collect();
    let mut marked: Vec<(String, PathBuf, Picturing)> = root.and_then(|root| std::fs::read_dir(root).ok()).into_iter().flatten().flatten()
        // Only a library with a check in it has the folder.
        .map(|entry| entry.path()).filter(|dir| dir.join("checks").is_dir())
        .flat_map(|dir| wisp_core::store::Store::picturings_in(&dir).into_iter().map(move |(at, run)| (at, dir.join("checks").join(&run.id), run)))
        .filter(|(_, _, run)| run.id != own).collect();
    marked.sort_by(|a, b| b.0.cmp(&a.0));
    let mut earlier: Vec<Earlier> = vec![];
    for (at, (path, file)) in files.iter().enumerate() {
        let found = marked.iter().find_map(|(_, from, run)| run.sources.iter().position(|source| same_file(path, file, source, run)).filter(|source| run.worked_on(*source)).map(|source| (from, run, source)));
        if let Some((from, run, source)) = found && let Some(run) = brought(from, run, source, folder, &format!("{tag}e{at}-")) {
            let kept = std::fs::read(from.join(KEPT)).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
            earlier.push(Earlier { at, run, source, kept });
        }
    }
    // The others are read; what comes is told by their places among all.
    let left: Vec<usize> = (0..files.len()).filter(|at| earlier.iter().all(|one| one.at != *at)).collect();
    let (read, mut figures) = find(&left.iter().map(|at| files[*at].clone()).collect::<Vec<_>>(), folder, tag, said)?;
    for (figure, _) in figures.iter_mut() { figure.source = left[figure.source] }
    let mut sources: Vec<Source> = files.into_iter().map(|(_, source)| source).collect();
    for (at, source) in left.into_iter().zip(read) { sources[at] = source }
    Ok(((sources, figures), earlier))
}

/// Whether a file is one a record was made of: by its bytes; a record of an earlier build has not written them down,
/// and there it is the same place, not written to since.
fn same_file(path: &Path, file: &Source, then: &Source, run: &Picturing) -> bool {
    if !then.sum.is_empty() { return then.sum == file.sum }
    let written = || std::fs::metadata(path).and_then(|about| about.modified()).ok().map(wisp_core::time::iso_at);
    !file.sum.is_empty() && Path::new(&then.from) == path && written().is_some_and(|written| written < run.created_at)
}

/// A record with the pictures of one of its files copied into another check's folder and named as they are there; none
/// when one of them is gone.
fn brought(from: &Path, run: &Picturing, source: usize, folder: &Path, tag: &str) -> Option<Picturing> {
    std::fs::create_dir_all(folder).ok()?;
    let mut run = run.clone();
    let copy = |name: &str| std::fs::copy(from.join(name), folder.join(format!("{tag}{name}"))).ok().map(|_| format!("{tag}{name}"));
    for figure in run.figures.iter_mut().filter(|figure| figure.source == source) { figure.picture = copy(&figure.picture)? }
    // A lead without its picture is one still.
    for lead in run.leads.iter_mut().filter(|lead| !lead.evidence.is_empty()) { lead.evidence = copy(&lead.evidence).unwrap_or_default() }
    Some(run)
}

/// What was compared of files that were marked before goes into this check's own, under the numbers their panels got.
pub fn carry_compared(folder: &Path, earlier: &[(Kept, std::collections::BTreeMap<usize, usize>)]) {
    let mut kept: Kept = std::fs::read(folder.join(KEPT)).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
    for (then, numbers) in earlier { kept.carry(then, numbers) }
    let _ = put(&kept, folder);
}

/// The pictures the pages of a PDF embed, each with its page from 0: a figure's photographs, where its charts are drawn.
fn embedded_on(data: Vec<u8>, pages: &[usize]) -> Vec<(usize, [f32; 4])> {
    let mut embedded = vec![];
    pdftext::pages_drawn(data, PAGES, &mut |page, _, drawings, _| {
        if pages.contains(&page) { embedded.extend(drawings.iter().filter(|drawing| drawing.ink == Ink::Picture && !drawing.pale).map(|drawing| (page, drawing.rect))) }
    });
    embedded
}

/// The scale a figure is cut at, for a page of this size.
fn scale_of(w: f32, h: f32) -> f32 {
    SCALE.min(LONGEST / w.max(h).max(1.))
}

/// Cut a box out of a drawn page as a figure, with the panels it proposes; its picture is written under `name`.
/// Nothing for a box too small to be one.
fn cut(page: &image::RgbaImage, number: usize, scale: f32, rect: [f32; 4], embedded: &[(usize, [f32; 4])], folder: &Path, name: String) -> Result<Option<(Figure, Vec<Proposed>)>, String> {
    let [x0, y0, x1, y1] = rect.map(|v| (v * scale).round().max(0.) as u32);
    let (x1, y1) = (x1.min(page.width()), y1.min(page.height()));
    if x1 <= x0 + 8 || y1 <= y0 + 8 { return Ok(None) }
    let picture = image::DynamicImage::ImageRgba8(image::imageops::crop_imm(page, x0, y0, x1 - x0, y1 - y0).to_image()).to_rgb8();
    keep(&picture, folder, &name)?;
    let here: Vec<[f32; 4]> = embedded.iter().filter(|(page, _)| page + 1 == number).map(|(_, rect)| *rect).collect();
    let panels = proposed_in(&picture, rect, &here, scale);
    Ok(Some((Figure { page: number, rect, picture: name, w: picture.width() as usize, h: picture.height() as usize, ..Default::default() }, panels)))
}

/// The part of a drawn page that holds something, in points with a little room around it: the page without its margins.
fn held(page: &image::RgbaImage, scale: f32) -> [f32; 4] {
    const ROOM: f32 = 6.;
    const NEAR: i32 = 8;
    let ground = page.get_pixel(0, 0).0;
    let (mut x0, mut y0, mut x1, mut y1) = (page.width(), page.height(), 0, 0);
    for (x, y, pixel) in page.enumerate_pixels() {
        if (0..3).any(|at| (pixel.0[at] as i32 - ground[at] as i32).abs() > NEAR) { (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)) }
    }
    let (w, h) = (page.width() as f32 / scale, page.height() as f32 / scale);
    if x1 <= x0 || y1 <= y0 { return [0., 0., w, h] }
    [(x0 as f32 / scale - ROOM).max(0.), (y0 as f32 / scale - ROOM).max(0.), (x1 as f32 / scale + ROOM).min(w), (y1 as f32 / scale + ROOM).min(h)]
}

/// The pages of a PDF in which nothing was found that are a figure by themselves (`figfind::sheet`), from 0. Where they
/// are scans, only of a file of a few: a longer one is a paper that was scanned, and its pages are the person's to take.
fn sheets(data: Vec<u8>) -> Vec<usize> {
    const FEW: usize = 3;
    let mut found = vec![];
    pdftext::pages_drawn(data, PAGES, &mut |page, marks, drawings, size| found.extend(figfind::sheet(marks, drawings, size).map(|sheet| (page, sheet))));
    let scans = found.iter().filter(|(_, sheet)| *sheet == Sheet::Scan).count();
    found.into_iter().filter(|(_, sheet)| *sheet == Sheet::Figure || scans <= FEW).map(|(page, _)| page).collect()
}

/// The figures of a PDF: where `figref` finds them, cut out of the pages as they are drawn. A file in which it finds
/// none with a legend is often a figure itself, exported to a page of its own: such pages are taken whole, not the pieces of them.
fn pdf_figures(path: &Path, source: usize, folder: &Path, tag: &str, line: &mut Source, figures: &mut Vec<(Figure, Vec<Proposed>)>) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|err| format!("无法读取文件：{err}"))?;
    let read = figref::file_index(data.clone(), PAGES).ok_or("无法解析这个 PDF。")?;
    let sizes = read.sizes.clone();
    line.pages = sizes.len();
    let kept = figref::to_keep(&read.index, |page| sizes.get(page).copied().unwrap_or((595., 842.)), "", &[]);
    // With a legend anywhere the file is a paper, and what is found on its pages stands.
    let alone = if kept.iter().all(|keep| keep.label.is_empty()) { sheets(data.clone()) } else { vec![] };
    let pages: Vec<usize> = kept.iter().map(|keep| keep.page - 1).chain(alone.iter().copied()).collect();
    if pages.is_empty() { return Ok(()) }
    let embedded = embedded_on(data.clone(), &pages);
    let mut failed = None;
    pages::draw_unmarked(data, |index| pages.contains(&index), pages.len(), scale_of, &mut |index, drawn| {
        let scale = drawn.width as f32 / drawn.size.0.max(1.);
        let Some(page) = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba) else { return Ok(()) };
        let boxes: Vec<([f32; 4], String)> = if alone.contains(&index) { vec![(held(&page, scale), String::new())] } else { kept.iter().filter(|keep| keep.page - 1 == index).map(|keep| (keep.bbox, keep.label.clone())).collect() };
        for (nth, (rect, label)) in boxes.into_iter().enumerate() {
            match cut(&page, index + 1, scale, rect, &embedded, folder, format!("{tag}s{source}-p{}-{}.png", index + 1, nth + 1)) {
                Ok(Some((figure, panels))) => figures.push((Figure { source, label, whole: alone.contains(&index), ..figure }, panels)),
                Ok(None) => {}
                Err(error) => failed = Some(error),
            }
        }
        Ok(())
    })?;
    match failed {
        Some(error) if figures.is_empty() => Err(error),
        _ => Ok(()),
    }
}

/// A page the person takes for a figure (from 1), whole but for its margins, with panels to compare whatever the page
/// says of itself: the photographs it embeds, else what its gutters part, else all of it.
pub fn take(path: &Path, number: usize, folder: &Path, tag: &str) -> Result<(Figure, Vec<Proposed>), String> {
    let data = std::fs::read(path).map_err(|err| format!("无法读取文件：{err}"))?;
    std::fs::create_dir_all(folder).map_err(|err| format!("无法建立存放图片的文件夹：{err}"))?;
    let embedded = embedded_on(data.clone(), &[number.saturating_sub(1)]);
    let mut taken = None;
    pages::draw_unmarked(data, |index| index + 1 == number, 1, scale_of, &mut |_, drawn| {
        let scale = drawn.width as f32 / drawn.size.0.max(1.);
        let Some(page) = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba) else { return Ok(()) };
        taken = cut(&page, number, scale, held(&page, scale), &embedded, folder, format!("{tag}-p{number}.png"))?;
        Ok(())
    })?;
    let (figure, panels) = taken.ok_or("这一页没有内容。")?;
    let panels = wanted(&folder.join(&figure.picture), panels)?;
    Ok((Figure { whole: true, ..figure }, panels))
}

/// Panels for a figure the person wants compared: those it proposed when one of them is compared, else what its gutters
/// part, else the figure as it is. Something is always compared: the person said so.
pub fn wanted(picture: &Path, panels: Vec<Proposed>) -> Result<Vec<Proposed>, String> {
    if panels.iter().any(|panel| !panel.left) { return Ok(panels) }
    let picture = open(picture)?;
    let mut parted = if panels.is_empty() { proposed(&picture) } else { panels };
    if parted.iter().all(|panel| panel.left) {
        for panel in parted.iter_mut().filter(|panel| panel.why == pictures::PLOT) { (panel.left, panel.why) = (false, "") }
    }
    if parted.iter().all(|panel| panel.left) { parted = vec![Proposed { rect: [0, 0, picture.width() as usize, picture.height() as usize], left: false, ..Default::default() }] }
    Ok(parted)
}

/// How long a page is drawn to be looked at.
const LEAF: f32 = 1100.0;

/// The pages of a PDF as pictures to look at and take from, in `folder`: each is handed to `each` as it is written,
/// with its number from 1, its file's name and its size; one that is there already is not drawn again. `each` says
/// whether to go on.
pub fn leaves(path: &Path, folder: &Path, tag: &str, each: &mut dyn FnMut(usize, String, (u32, u32)) -> bool) -> Result<usize, String> {
    const ENOUGH: &str = "enough";
    let data = std::fs::read(path).map_err(|err| format!("无法读取文件：{err}"))?;
    std::fs::create_dir_all(folder).map_err(|err| format!("无法建立存放图片的文件夹：{err}"))?;
    let name = |index: usize| format!("leaf-{tag}-{}.png", index + 1);
    let mut there = vec![];
    for index in 0..PAGES {
        let Ok(size) = image::image_dimensions(folder.join(name(index))) else { continue };
        there.push(index);
        if !each(index + 1, name(index), size) { return Ok(0) }
    }
    let drawn = pages::draw(data, |index| !there.contains(&index), PAGES, |w, h| LEAF / w.max(h).max(1.), &mut |index, drawn| {
        let size = (drawn.width, drawn.height);
        let Some(page) = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba) else { return Ok(()) };
        keep(&image::DynamicImage::ImageRgba8(page).to_rgb8(), folder, &name(index))?;
        if each(index + 1, name(index), size) { Ok(()) } else { Err(ENOUGH.into()) }
    });
    match drawn {
        Err(error) if error == ENOUGH => Ok(0),
        drawn => drawn,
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

/// The most a page is drawn finer than its figures' pictures, and the longest it is then; and from how much enlarging on
/// it is done.
const FINER: f32 = 3.;
const LONGEST_FINER: f32 = 7000.;
const FINER_FROM: f32 = 1.25;

/// How light a panel looks, when it is on a light ground and compared by that (`Read`).
fn by_light(tones: &Tones) -> Option<Gray> {
    const LIGHT: f32 = 128.;
    (median(&mut tones.luma.px.clone()) >= LIGHT).then(|| tones.luma.clone())
}

/// How the panels are compared: those on a light ground by how light they look, and those that are compared enlarged with the
/// pixels the PDF holds of them. A figure's picture has two and a half to the point, and what a page embeds often eight.
/// Their pages are drawn again for it, out of the file as it was handed in. A file that is gone, or a page that cannot be
/// drawn, leaves its panels to be enlarged from what there is.
pub fn read_pixels(run: &Picturing, folder: &Path, pixels: &[(usize, Gray)], stop: &dyn Fn() -> bool) -> std::collections::BTreeMap<usize, Read> {
    let mut read: std::collections::BTreeMap<usize, Read> = Default::default();
    for figure in run.figures.iter().filter(|figure| run.panels_of(figure.id).any(|panel| !panel.left)) {
        if stop() { return read }
        let Ok(picture) = open(&folder.join(&figure.picture)) else { continue };
        let tones = tones(&picture);
        for panel in run.panels_of(figure.id).filter(|panel| !panel.left) {
            if let Some(own) = by_light(&tones.cut(panel.rect)) { read.entry(panel.id).or_default().own = Some(own) }
        }
    }
    let wanted: Vec<(&Figure, [usize; 4], usize, f32)> = pixels.iter().filter_map(|(id, gray)| {
        let (by, panel) = (reuse::enlarged(gray.w, gray.h), run.panel(*id)?);
        let figure = run.figure(panel.figure)?;
        (by >= FINER_FROM && figure.page > 0 && reuse::big_enough(gray.w, gray.h)).then_some((figure, panel.rect, *id, by))
    }).collect();
    for (at, source) in run.sources.iter().enumerate() {
        let of = |page: usize| wanted.iter().filter(move |(figure, ..)| figure.source == at && figure.page == page + 1);
        if !is_pdf(Path::new(&source.from)) || wanted.iter().all(|(figure, ..)| figure.source != at) { continue }
        let Ok(data) = std::fs::read(&source.from) else { continue };
        let most = wanted.iter().filter(|(figure, ..)| figure.source == at).map(|(.., by)| *by).fold(1., f32::max).min(FINER);
        let _ = pages::draw_unmarked(data, |index| of(index).next().is_some(), PAGES, |w, h| (scale_of(w, h) * most).min(LONGEST_FINER / w.max(h).max(1.)), &mut |index, drawn| {
            if stop() { return Err(String::new()) }
            let fine = drawn.width as f32 / drawn.size.0.max(1.);
            let Some(page) = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba) else { return Ok(()) };
            for (figure, [x0, y0, x1, y1], id, _) in of(index) {
                // A figure's picture was cut out of the page at whole pixels of its own scale.
                let scale = scale_of(drawn.size.0, drawn.size.1);
                let by = fine / scale;
                let place = |v: usize, from: f32| ((v as f32 + (from * scale).round().max(0.)) * by).round() as u32;
                let (left, top) = (place(*x0, figure.rect[0]), place(*y0, figure.rect[1]));
                let (right, bottom) = (place(*x1, figure.rect[0]).min(page.width()), place(*y1, figure.rect[1]).min(page.height()));
                if right <= left || bottom <= top { continue }
                let part = image::DynamicImage::ImageRgba8(image::imageops::crop_imm(&page, left, top, right - left, bottom - top).to_image()).to_rgb8();
                let (tones, read) = (tones(&part), read.entry(*id).or_default());
                read.finer = Some(if read.own.is_some() { tones.luma } else { tones.strongest });
            }
            Ok(())
        });
        if stop() { break }
    }
    read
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
/// How often it is written while the comparing goes on. Of half a million pairs it is 5 MB and takes some milliseconds.
const KEEP_EVERY: Duration = Duration::from_secs(20);

/// What was compared before of the panels as they are now.
fn kept(run: &Picturing, folder: &Path) -> Kept {
    let mut kept: Kept = std::fs::read(folder.join(KEPT)).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
    kept.fit(run);
    kept
}

/// Written down beside its place and put there once it is whole: a program that ends in the middle leaves what was there.
fn put(kept: &Kept, folder: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let part = folder.join(format!("{KEPT}.part"));
    let mut file = std::fs::File::create(&part)?;
    file.write_all(&serde_json::to_vec(kept)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&part, folder.join(KEPT))
}

/// The panels most like each, of what was compared by now and written down.
pub fn likest(run: &Picturing, folder: &Path) -> Likest {
    kept(run, folder).likest()
}

/// What a comparing the program was closed on came to, as far as it was written down: as if it had been stopped there.
pub fn pick_up(run: &Picturing, folder: &Path, tag: &str) -> Option<Compared> {
    Some(drawn(run, folder, tag, kept(run, folder).result(run)?))
}

/// A picture for each lead of what comparing came to.
fn drawn(run: &Picturing, folder: &Path, tag: &str, mut came: Compared) -> Compared {
    for lead in came.leads.iter_mut() {
        let name = format!("lead-{tag}-{}.png", lead.id);
        if evidence(run, folder, lead).is_some_and(|picture| keep(&picture, folder, &name).is_ok()) { lead.evidence = name }
    }
    came
}

/// Compare the panels of a record that are to be compared, and write a picture for each lead into `folder`.
/// `tag` goes into those pictures' names, so that one comparison's are not taken for an earlier one's. What was
/// compared before (`Kept`, a file in `folder`) is not compared again, and what is done is written there as it goes, so that
/// no more than `KEEP_EVERY` is lost with the program. Stopped, what comes is the result of what was compared, which says
/// so (`Compared::partial`); where nothing was, how many pairs there are. `again`, what an earlier build compared is compared
/// again for how like its panels are (`Kept::again`).
pub fn compare(run: &Picturing, folder: &Path, tag: &str, again: bool, stop: &(dyn Fn() -> bool + Sync), report: &mut dyn FnMut(Progress, &Finds)) -> Result<Compared, (usize, usize)> {
    let pixels = panel_pixels(run, folder);
    let mut kept = Kept { again, ..kept(run, folder) };
    let mut last = Instant::now();
    // Only for what is still to be compared.
    let (through, of) = kept.through(run);
    let read = if again || through < of { read_pixels(run, folder, &pixels, stop) } else { Default::default() };
    let came = pictures::compare(&pixels, &read, &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, stop, &mut |progress, finds| {
        if last.elapsed() >= KEEP_EVERY {
            let _ = put(finds.kept(), folder);
            last = Instant::now();
        }
        report(progress, finds)
    });
    // Not kept, a later comparing begins anew: nothing is lost but its time.
    let _ = put(&kept, folder);
    let came = came.or_else(|| kept.result(run)).ok_or_else(|| kept.through(run))?;
    Ok(drawn(run, folder, tag, came))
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
    fn a_file_marked_in_another_library_goes_on_from_there() {
        let root = std::env::temp_dir().join(format!("wisp-marked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("files")).unwrap();
        let file = root.join("files").join("figure.png");
        let mut figure = RgbImage::from_pixel(520, 260, Rgb([255, 255, 255]));
        paint(&mut figure, [10, 10, 250, 250], 7);
        paint(&mut figure, [270, 10, 510, 250], 9);
        figure.save(&file).unwrap();
        let handed = |path: &Path| vec![(path.to_path_buf(), Source { name: "figure.png".into(), from: path.display().to_string(), ..Default::default() })];
        let mut store = wisp_core::store::Store::open(&root.join("one")).unwrap();
        let mut run = Picturing::new("figure", vec![]);
        let folder = store.check_folder(&run.id);
        let first = run.reading(handed(&file).into_iter().map(|(_, source)| source).collect());
        let ((sources, figures), earlier) = bring(&handed(&file), Some(&root), &run.id, &folder, "", &mut |_, _, _| {}).unwrap();
        assert!(earlier.is_empty() && figures.len() == 1 && !sources[0].sum.is_empty());
        run.read(first, sources, figures);
        store.save_picturing(&run).unwrap();
        // The same bytes under another name; only read, not marked: there is nothing to go on from.
        let copy = root.join("files").join("copy.png");
        std::fs::copy(&file, &copy).unwrap();
        let there = root.join("two").join("checks").join("G-new");
        let again = |root: Option<&Path>| bring(&handed(&copy), root, "G-new", &there, "", &mut |_, _, _| {}).unwrap();
        assert!(again(Some(&root)).1.is_empty());
        let before = run.clone();
        run.reshape(run.panels[0].id, [12, 10, 252, 250]);
        run.log(&before, "");
        store.save_picturing(&run).unwrap();
        // Read while the other library is open, as it is when the window has it.
        let ((sources, figures), earlier) = again(Some(&root));
        assert!(figures.is_empty() && earlier.len() == 1 && sources.len() == 1);
        let mut next = Picturing::new("copy", vec![]);
        next.read(0, sources, figures);
        next.carry(0, &earlier[0].run, earlier[0].source);
        assert_eq!(next.panels[0].rect, [12, 10, 252, 250]);
        assert!(there.join(&next.figures[0].picture).is_file());
        // Asked for anew, or with its picture gone, it is read.
        assert!(again(None).1.is_empty());
        std::fs::remove_file(folder.join(&run.figures[0].picture)).unwrap();
        let ((_, figures), earlier) = again(Some(&root));
        assert!(earlier.is_empty() && figures.len() == 1);
        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_figure_without_a_panel_is_given_some_when_it_is_wanted() {
        let folder = std::env::temp_dir().join(format!("wisp-wanted-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("figure.png");
        let mut figure = RgbImage::from_pixel(520, 260, Rgb([255, 255, 255]));
        paint(&mut figure, [10, 10, 250, 250], 7);
        paint(&mut figure, [270, 10, 510, 250], 9);
        figure.save(&file).unwrap();
        // What its gutters part; those proposed stay when one of them is compared.
        assert_eq!(wanted(&file, vec![]).unwrap().iter().map(|one| (one.rect, one.left)).collect::<Vec<_>>(), vec![([10, 10, 250, 250], false), ([270, 10, 510, 250], false)]);
        let one = vec![Proposed { rect: [0, 0, 80, 80], left: false, why: "", units: vec![] }];
        assert_eq!(wanted(&file, one.clone()).unwrap(), one);
        // All left out as plots: compared, since the person said so. Nothing there to compare: all of it.
        assert!(wanted(&file, vec![Proposed { rect: [0, 0, 80, 80], left: true, why: pictures::PLOT, units: vec![] }]).unwrap().iter().all(|one| !one.left));
        assert_eq!(wanted(&file, vec![Proposed { rect: [0, 0, 9, 9], left: true, why: pictures::SMALL, units: vec![] }]).unwrap().iter().map(|one| one.rect).collect::<Vec<_>>(), vec![[0, 0, 520, 260]]);
        // A page without its margins.
        let mut page = image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 255, 255, 255]));
        page.put_pixel(60, 40, image::Rgba([0, 0, 0, 255]));
        page.put_pixel(120, 70, image::Rgba([0, 0, 0, 255]));
        assert_eq!((held(&page, 2.), held(&image::RgbaImage::from_pixel(20, 10, image::Rgba([9, 9, 9, 255])), 2.)), ([24., 14., 66.5, 41.5], [0., 0., 10., 5.]));
        let _ = std::fs::remove_dir_all(&folder);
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
        assert_eq!(compare(&run, &check, "a", false, &|| true, &mut |_, _| {}), Err((0, 3)));
        assert_eq!(pick_up(&run, &check, "a"), None);
        let came = compare(&run, &check, "a", false, &|| false, &mut |_, _| {}).unwrap();
        assert_eq!((pick_up(&run, &check, "a").as_ref(), came.partial, check.join(format!("{KEPT}.part")).exists()), (Some(&came), None, false));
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
