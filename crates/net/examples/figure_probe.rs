//! How well the figures of a PDF are found, measured against boxes a person drew:
//!
//!     cargo run --release -p wisp_net --example figure_probe -- <folder or a.pdf> [--out <folder>] [--dump] [--pages] [--all] [--layers] [--only 3,7] [--inks 3]
//!
//! Each PDF carries its answer in itself: every `/Square` annotation is a figure as a person framed it.
//! `--dump` prints those boxes and stops. Otherwise every file is read as the reader reads it
//! (`figref::file_index`) and each found figure is held against the person's boxes: a figure is found when
//! the two boxes share `FOUND` of their union. A line a file, then the sum. `--pages` adds a line for every
//! box that went wrong; `--out` draws every page that has a box of either kind as a PNG, the person's boxes
//! in green and the found ones in red (`--all`: also the pages where all is right).
//! `--cut <folder>` writes every figure found as a picture of its own, named by its file, page and number.
//! The other switches are in docs/dev/debugging.md.

use hayro::hayro_interpret::TransformExt;
use hayro::hayro_interpret::kurbo::{Point, Rect};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name};
use std::path::{Path, PathBuf};
use wisp_core::figref::{self, Kind};

/// The share of their union two boxes have in common when a figure counts as found, and as found roughly.
const FOUND: f32 = 0.8;
const NEAR: f32 = 0.5;
/// How much of the person's box a found figure may go past it, or leave out of it, before that is counted.
const WIDE: f32 = 0.05;

/// A box on a 0-based page, in points from the top left.
#[derive(Clone, Debug)]
struct Piece {
    page: usize,
    rect: [f32; 4],
    /// What it is called: a found figure's number; nothing for a person's box.
    name: String,
}

/// The `/Square` annotations of a file, and each page's size.
fn squares(data: Vec<u8>) -> Option<(Vec<Piece>, Vec<(f32, f32)>)> {
    let pdf = Pdf::new(data).ok()?;
    let mut out = vec![];
    let mut sizes = vec![];
    for (index, page) in pdf.pages().iter().enumerate() {
        sizes.push(page.render_dimensions());
        let Some(annots) = page.raw().get::<Array>("Annots") else { continue };
        let place = page.initial_transform(true).to_kurbo();
        for annot in annots.iter::<Dict>() {
            if annot.get::<Name>("Subtype").is_none_or(|kind| kind.as_str() != "Square") { continue }
            let Some([x0, y0, x1, y1]) = annot.get::<[f32; 4]>("Rect") else { continue };
            let shown = place.transform_rect_bbox(Rect::from_points(Point::new(x0 as f64, y0 as f64), Point::new(x1 as f64, y1 as f64)));
            // A box of a point or two is a slip of the pointer, not a figure.
            if shown.width() < 8. || shown.height() < 8. { continue }
            out.push(Piece { page: index, rect: [shown.x0 as f32, shown.y0 as f32, shown.x1 as f32, shown.y1 as f32], name: String::new() });
        }
    }
    Some((out, sizes))
}

/// The figures a file shows, as the reader finds them: those its captions take, and the large pieces no
/// caption of their page takes. Tables are left out: the person framed figures.
fn found(data: Vec<u8>) -> Vec<Piece> {
    let Some(read) = figref::file_index(data, usize::MAX) else { return vec![] };
    let mut out: Vec<Piece> = vec![];
    for place in read.index.places() {
        if place.shown.key.kind == Kind::Table { continue }
        if let Some(rect) = place.shown.figure { out.push(Piece { page: place.page, rect, name: place.shown.label.clone() }) }
    }
    for (page, rect) in read.index.loose() {
        let name = read.index.places().iter().find(|place| place.apart == Some((*page, *rect))).map_or("(no caption)".to_string(), |place| place.shown.label.clone());
        out.push(Piece { page: *page, rect: *rect, name });
    }
    out
}

/// A page as it was taken apart (`figfind::Layers`), for the pages `wanted` names.
fn layers(data: Vec<u8>, wanted: &dyn Fn(usize) -> bool) -> Vec<(usize, wisp_core::figfind::Layers)> {
    let mut out = vec![];
    let frame = figref::file_frame(data.clone(), usize::MAX);
    wisp_core::pdftext::pages_drawn(data, usize::MAX, &mut |page, marks, drawings, size| {
        if wanted(page) { out.push((page, figref::taken_apart(marks, drawings, size, frame.as_ref()).1)) }
    });
    out
}

fn area([x0, y0, x1, y1]: [f32; 4]) -> f32 {
    (x1 - x0).max(0.) * (y1 - y0).max(0.)
}

/// The share of their union two boxes have in common.
fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let both = area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]);
    let either = area(a) + area(b) - both;
    if either <= 0. { 0. } else { both / either }
}

/// How much of a found figure lies outside the person's box, and how much of the person's box it leaves
/// out, each as a share of the person's box: a figure framed too wide, and one cut short.
fn spill_and_cut(person: [f32; 4], found: [f32; 4]) -> (f32, f32) {
    let both = area([person[0].max(found[0]), person[1].max(found[1]), person[2].min(found[2]), person[3].min(found[3])]);
    ((area(found) - both) / area(person).max(1.), (area(person) - both) / area(person).max(1.))
}

/// For each of the person's boxes, the found figure that fits it best and by how much: each found figure
/// goes to one box, the best pairs first.
fn paired(drawn: &[Piece], found: &[Piece]) -> Vec<Option<(usize, f32)>> {
    let mut pairs: Vec<(usize, usize, f32)> = vec![];
    for (d, person) in drawn.iter().enumerate() {
        for (f, piece) in found.iter().enumerate() {
            if person.page != piece.page { continue }
            let share = overlap(person.rect, piece.rect);
            if share > 0.05 { pairs.push((d, f, share)) }
        }
    }
    pairs.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut out = vec![None; drawn.len()];
    let mut taken = vec![false; found.len()];
    for (d, f, share) in pairs {
        if out[d].is_some() || taken[f] { continue }
        out[d] = Some((f, share));
        taken[f] = true;
    }
    out
}

fn files(path: &Path) -> Vec<PathBuf> {
    if path.is_file() { return vec![path.to_path_buf()] }
    let mut found: Vec<PathBuf> = std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))).collect();
    found.sort();
    found
}

/// The outline of a box on a drawn page, `thick` pixels wide.
fn outline(rgba: &mut [u8], (width, height): (u32, u32), scale: f32, rect: [f32; 4], colour: [u8; 3], thick: i32) {
    let [x0, y0, x1, y1] = rect.map(|v| (v * scale).round() as i32);
    let mut dot = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 { return }
        let at = (y as usize * width as usize + x as usize) * 4;
        rgba[at..at + 3].copy_from_slice(&colour);
    };
    for t in 0..thick {
        for x in x0..=x1 { dot(x, y0 + t); dot(x, y1 - t) }
        for y in y0..=y1 { dot(x0 + t, y); dot(x1 - t, y) }
    }
}

/// Write the pages kept as one picture, four across, and keep none.
fn written(out: &Path, sheet: &mut Vec<wisp_net::pages::Drawn>, count: &mut usize) -> Result<(), String> {
    let (across, gap) = (4, 6);
    let (wide, high) = (sheet.iter().map(|page| page.width).max().unwrap_or(1), sheet.iter().map(|page| page.height).max().unwrap_or(1));
    let (width, height) = ((wide + gap) * across, (high + gap) * (sheet.len() as u32).div_ceil(across));
    let mut rgba = vec![90u8; (width * height * 4) as usize];
    for (at, page) in sheet.iter().enumerate() {
        let (left, top) = ((at as u32 % across) * (wide + gap), (at as u32 / across) * (high + gap));
        for row in 0..page.height {
            let from = (row * page.width * 4) as usize;
            let to = (((top + row) * width + left) * 4) as usize;
            rgba[to..to + (page.width * 4) as usize].copy_from_slice(&page.rgba[from..from + (page.width * 4) as usize]);
        }
    }
    sheet.clear();
    *count += 1;
    std::fs::write(out.join(format!("sheet-{:03}.png", *count)), wisp_net::pages::png(wisp_net::pages::Drawn { width, height, rgba, size: (0., 0.) })?).map_err(|err| err.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else { return println!("usage: figure_probe <folder or a.pdf> [--out <folder>] [--dump] [--pages] [--all]") };
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let out = args.iter().position(|arg| arg == "--out").and_then(|at| args.get(at + 1)).map(PathBuf::from);
    // The pixels to a point of the pages drawn: `--scale 0.8`.
    let scale: f32 = args.iter().position(|arg| arg == "--scale").and_then(|at| args.get(at + 1)).and_then(|scale| scale.parse().ok()).unwrap_or(1.5);
    let sheets = flag("--sheets");
    let (mut sheet, mut sheet_count): (Vec<wisp_net::pages::Drawn>, usize) = (vec![], 0);
    let mut sum = (0, 0, 0, 0, 0., 0);
    // Of the figures found at least roughly: the sum of what lies outside the person's boxes and of what is left out of them, and how many go wide or fall short by more than `WIDE`.
    let mut fit = (0f32, 0f32, 0usize, 0usize);
    for file in files(Path::new(path)) {
        let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
        let Ok(data) = std::fs::read(&file) else { println!("{name}: cannot read"); continue };
        let Some((drawn, sizes)) = squares(data.clone()) else { println!("{name}: cannot parse"); continue };
        if flag("--dump") {
            println!("{name}: {} pages, {} boxes", sizes.len(), drawn.len());
            for d in &drawn {
                let [x0, y0, x1, y1] = d.rect;
                println!("  p{:<3} [{x0:.0},{y0:.0} {x1:.0},{y1:.0}] of {:.0}x{:.0}", d.page + 1, sizes[d.page].0, sizes[d.page].1);
            }
            continue;
        }
        let rect = |[x0, y0, x1, y1]: [f32; 4]| format!("[{x0:.0},{y0:.0} {x1:.0},{y1:.0}]");
        // What one page draws, the large things first: `--inks <page>`.
        if let Some(page) = args.iter().position(|arg| arg == "--inks").and_then(|at| args.get(at + 1)).and_then(|page| page.parse::<usize>().ok()) {
            wisp_core::pdftext::pages_drawn(data.clone(), usize::MAX, &mut |at, _, drawings, size| {
                if at + 1 != page { return }
                println!("{name} p{page}: {:.0}x{:.0}, {} drawings", size.0, size.1, drawings.len());
                let mut large: Vec<_> = drawings.iter().collect();
                large.sort_by(|a, b| area(b.rect).total_cmp(&area(a.rect)));
                for drawing in large.iter().take(40) {
                    let [x0, y0, x1, y1] = drawing.rect;
                    println!("    {:?}{} [{x0:.0},{y0:.0} {x1:.0},{y1:.0}]", drawing.ink, if drawing.pale { " pale" } else { "" });
                }
            });
            continue;
        }
        let started = std::time::Instant::now();
        let found = found(data.clone());
        let took = started.elapsed().as_millis();
        let pairs = paired(&drawn, &found);
        let good = pairs.iter().flatten().filter(|(_, share)| *share >= FOUND).count();
        let near = pairs.iter().flatten().filter(|(_, share)| *share >= NEAR).count();
        let mean = pairs.iter().map(|pair| pair.map_or(0., |(_, share)| share)).sum::<f32>() / drawn.len().max(1) as f32;
        let matched: Vec<usize> = pairs.iter().flatten().filter(|(_, share)| *share >= NEAR).map(|(f, _)| *f).collect();
        // Found and no figure of the person's; a figure of the person's not found, even roughly.
        let (extra, missed) = (found.len() - matched.len(), drawn.len() - near);
        // Of those found at least roughly: how far past the person's box the widest goes, and how much the shortest leaves out.
        let fits: Vec<(f32, f32)> = drawn.iter().zip(&pairs).filter_map(|(d, pair)| pair.filter(|(_, share)| *share >= NEAR).map(|(f, _)| spill_and_cut(d.rect, found[f].rect))).collect();
        let (spill, cut) = fits.iter().fold((0f32, 0f32), |(spill, cut), fit| (spill.max(fit.0), cut.max(fit.1)));
        println!("{name:<32} boxes {:>2}  found {:>2}  right {good:>2}  missed {missed:>2}  extra {extra:>2}  mean {mean:.2}  widest +{:.0}%  shortest -{:.0}%  {took} ms{}", drawn.len(), found.len(), spill * 100., cut * 100., if drawn.is_empty() { "  (no boxes: not counted)" } else { "" });
        // A file the person framed nothing in says nothing about what was found in it.
        if !drawn.is_empty() {
            sum = (sum.0 + drawn.len(), sum.1 + found.len(), sum.2 + good, sum.3 + near, sum.4 + mean * drawn.len() as f32, sum.5 + extra);
            fit.0 += fits.iter().map(|fit| fit.0).sum::<f32>();
            fit.1 += fits.iter().map(|fit| fit.1).sum::<f32>();
            fit.2 += fits.iter().filter(|fit| fit.0 > WIDE).count();
            fit.3 += fits.iter().filter(|fit| fit.1 > WIDE).count();
        }
        // What every piece of the pages named is made of: `--notes 3,7`.
        if let Some(pages) = args.iter().position(|arg| arg == "--notes").and_then(|at| args.get(at + 1)) {
            let pages: Vec<usize> = pages.split(',').filter_map(|page| page.parse().ok()).collect();
            for (page, layers) in layers(data.clone(), &|page| pages.is_empty() || pages.contains(&(page + 1))) {
                for (piece, note) in layers.pieces.iter().zip(&layers.notes) {
                    let person = drawn.iter().filter(|d| d.page == page).map(|d| overlap(d.rect, *piece)).fold(0., f32::max);
                    println!("    p{:<3} {} {note} person {person:.2}", page + 1, rect(*piece));
                }
            }
        }
        // The captions that found no figure, by any page: `--alone`. In a file nobody framed, where a figure may have been missed.
        if flag("--alone") && let Some(read) = figref::file_index(data.clone(), usize::MAX) {
            let numbers = |pictured: bool| read.index.places().iter().filter(|place| place.shown.key.kind != Kind::Table && place.pictured() == pictured).map(|place| place.shown.key).collect::<Vec<_>>();
            let (with, without) = (numbers(true), numbers(false));
            for place in read.index.places().iter().filter(|place| place.shown.key.kind != Kind::Table && !place.pictured() && !with.contains(&place.shown.key)) {
                println!("    p{:<3} {} w{} has no figure: {}", place.page + 1, place.shown.label, place.shown.weight, place.shown.legend.chars().take(60).collect::<String>());
            }
            let _ = without;
            if flag("--places") {
                for place in read.index.places() { println!("    place p{} {} w{} caption {} figure {:?} apart {:?}", place.page + 1, place.shown.label, place.shown.weight, rect(place.shown.caption), place.shown.figure.map(rect), place.apart.map(|(page, piece)| (page + 1, rect(piece)))) }
                for (page, piece) in read.index.loose() { println!("    loose p{} {}", page + 1, rect(*piece)) }
            }
        }
        if flag("--frame") { println!("    frame {:?}", figref::file_frame(data.clone(), usize::MAX)) }
        if flag("--pages") {
            for (d, pair) in drawn.iter().zip(&pairs) {
                match pair {
                    Some((f, share)) if *share >= FOUND => {
                        let (spill, cut) = spill_and_cut(d.rect, found[*f].rect);
                        if spill > WIDE || cut > WIDE { println!("    p{:<3} {} right, as {} {} share {share:.2}, +{:.0}% -{:.0}%", d.page + 1, rect(d.rect), found[*f].name, rect(found[*f].rect), spill * 100., cut * 100.) }
                    }
                    Some((f, share)) => {
                        let (spill, cut) = spill_and_cut(d.rect, found[*f].rect);
                        println!("    p{:<3} {} found as {} {} share {share:.2}, +{:.0}% -{:.0}%", d.page + 1, rect(d.rect), found[*f].name, rect(found[*f].rect), spill * 100., cut * 100.)
                    }
                    None => println!("    p{:<3} {} not found", d.page + 1, rect(d.rect)),
                }
            }
            for (f, piece) in found.iter().enumerate() {
                if !matched.contains(&f) && !pairs.iter().flatten().any(|(at, _)| *at == f) { println!("    p{:<3} {} {} is no figure of the person's", piece.page + 1, piece.name, rect(piece.rect)) }
            }
        }
        // Every figure found, cut out of its page as a picture of its own: `--cut DIR`, two pixels to the point unless `--scale` says otherwise.
        if let Some(folder) = args.iter().position(|arg| arg == "--cut").and_then(|at| args.get(at + 1)).map(PathBuf::from) {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let _ = std::fs::create_dir_all(&folder);
            let sharp = if flag("--scale") { scale } else { 2. };
            let cut = wisp_net::pages::draw(data.clone(), |page| found.iter().any(|piece| piece.page == page), usize::MAX, |_, _| sharp, &mut |page, picture| {
                for (n, piece) in found.iter().filter(|piece| piece.page == page).enumerate() {
                    // A point of room around it, within the page.
                    let [x0, y0, x1, y1] = [((piece.rect[0] - 1.) * sharp).floor().max(0.) as u32, ((piece.rect[1] - 1.) * sharp).floor().max(0.) as u32, (((piece.rect[2] + 1.) * sharp).ceil() as u32).min(picture.width), (((piece.rect[3] + 1.) * sharp).ceil() as u32).min(picture.height)];
                    if x1 <= x0 || y1 <= y0 { continue }
                    let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
                    for row in y0..y1 { rgba.extend_from_slice(&picture.rgba[((row * picture.width + x0) * 4) as usize..((row * picture.width + x1) * 4) as usize]) }
                    let name = piece.name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-");
                    let path = folder.join(format!("{stem}-p{:03}-{name}{}.png", page + 1, if n > 0 { format!("-{}", n + 1) } else { String::new() }));
                    std::fs::write(path, wisp_net::pages::png(wisp_net::pages::Drawn { width: x1 - x0, height: y1 - y0, rgba, size: picture.size })?).map_err(|err| err.to_string())?;
                }
                Ok(())
            });
            if let Err(err) = cut { println!("    cannot cut: {err}") }
        }
        if let Some(out) = &out {
            let wrong = |page: usize| drawn.iter().zip(&pairs).any(|(d, pair)| d.page == page && pair.is_none_or(|(_, share)| share < FOUND)) || found.iter().enumerate().any(|(f, piece)| piece.page == page && !pairs.iter().flatten().any(|(at, share)| *at == f && *share >= FOUND));
            let only: Vec<usize> = args.iter().position(|arg| arg == "--only").and_then(|at| args.get(at + 1)).map(|pages| pages.split(',').filter_map(|page| page.parse().ok()).collect()).unwrap_or_default();
            let wanted = |page: usize| if !only.is_empty() { only.contains(&(page + 1)) } else if flag("--all") { drawn.iter().chain(&found).any(|piece| piece.page == page) } else { wrong(page) };
            let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let _ = std::fs::create_dir_all(out);
            let apart = if flag("--layers") { layers(data.clone(), &wanted) } else { vec![] };
            let drew = wisp_net::pages::draw(data, wanted, usize::MAX, |_, _| scale, &mut |page, mut picture| {
                let size = (picture.width, picture.height);
                // The page as it was taken apart: prose grey, loose text blue, what is drawn orange (a rule yellow), the pieces purple.
                if let Some((_, layers)) = apart.iter().find(|(at, _)| *at == page) {
                    for rect in &layers.prose { outline(&mut picture.rgba, size, scale, *rect, [150, 150, 150], 1) }
                    for rect in &layers.loose { outline(&mut picture.rgba, size, scale, *rect, [0, 120, 255], 1) }
                    for (rect, strong) in &layers.inks { outline(&mut picture.rgba, size, scale, *rect, if *strong { [255, 140, 0] } else { [230, 200, 0] }, 1) }
                    for rect in &layers.pieces { outline(&mut picture.rgba, size, scale, [rect[0] - 1., rect[1] - 1., rect[2] + 1., rect[3] + 1.], [160, 0, 200], 1) }
                }
                for piece in drawn.iter().filter(|piece| piece.page == page) { outline(&mut picture.rgba, size, scale, piece.rect, [0, 170, 0], 3) }
                for piece in found.iter().filter(|piece| piece.page == page) { outline(&mut picture.rgba, size, scale, [piece.rect[0] - 2., piece.rect[1] - 2., piece.rect[2] + 2., piece.rect[3] + 2.], [230, 0, 0], 2) }
                // Many pages are looked over quicker side by side: `--sheets` keeps them for sheets of eight.
                if sheets {
                    sheet.push(picture);
                    if sheet.len() == 8 { written(out, &mut sheet, &mut sheet_count)? }
                    return Ok(());
                }
                std::fs::write(out.join(format!("{stem}-p{:03}.png", page + 1)), wisp_net::pages::png(picture)?).map_err(|err| err.to_string())
            });
            if let Err(err) = drew { println!("    cannot draw: {err}") }
        }
    }
    if let Some(out) = &out && !sheet.is_empty() && let Err(err) = written(out, &mut sheet, &mut sheet_count) { println!("cannot write a sheet: {err}") }
    if sum.0 > 0 {
        let (boxes, near) = (sum.0 as f32, (sum.3 as f32).max(1.));
        println!("{:<32} boxes {}  found {}  right {} ({:.1}%)  roughly {} ({:.1}%)  mean share {:.3}", "all", sum.0, sum.1, sum.2, sum.2 as f32 * 100. / boxes, sum.3, sum.3 as f32 * 100. / boxes, sum.4 / boxes);
        println!("{:<32} missed {} of {} (recall {:.1}%)  extra {} of {} (precision {:.1}%)", "", sum.0 - sum.3, sum.0, sum.3 as f32 * 100. / boxes, sum.5, sum.1, (sum.1 - sum.5) as f32 * 100. / (sum.1 as f32).max(1.));
        println!("{:<32} framed too wide by {:.1}% on average, {} by more than {:.0}%;  cut short by {:.1}% on average, {} by more than {:.0}%", "", fit.0 * 100. / near, fit.2, WIDE * 100., fit.1 * 100. / near, fit.3, WIDE * 100.);
    }
}
