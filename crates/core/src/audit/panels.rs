//! A figure cut into its panels along the gutters between them: the white or even strips a compound figure is
//! laid out with. It is a proposal for the person to correct (boxes drawn, moved and removed by hand), not a
//! reading of the figure: letters, arrows and legends are not told from photographs here.
//!
//! The cut is the reference's (`ria/detect/images.py`, `_panel_boxes`: rows and columns that are nearly the
//! ground, bands of content between them, the largest piece of each cell). What differs: the reference cuts once,
//! rows by columns; here each cell is cut again by itself until it has no gutter left, so a figure whose rows do
//! not share their columns comes apart too.
//!
//! A piece without gutters may still be many pictures: rows of small ones set close together, with words beside them
//! that reach over the gaps (the strips of a spot assay, each with its genotypes; a plate of micrographs a few pixels
//! apart). They are seen by their own shape (`tiles`): solid rectangles that something is photographed in. Left
//! together they are one panel, in which the words repeat before a strip does.
//!
//! And cutting leaves pictures out: a strip lower than a panel between two gutters, whatever is not the largest piece of its
//! cell. So what stands on the ground by itself and is a picture gets its frame whatever the cutting made of it (a strip of a blot
//! that is hardly there but for its bands, `blots`)
//! (`with_standing`). Of the 50 pairs that notices of PLOS ONE name in 16 papers, that let six more be found.
//!
//! How finely a figure is cut. A panel is one exposure: one photograph, one plate, one strip of a blot. It is cut where there
//! is a gap or a line, never around single things in it: a spot or a band by itself has no texture that could tell it from
//! another, and cells multiply the pairs and the false finds. Inside a panel there may be units (`units`), which repeat as it
//! was made: strips of a blot stacked with a thin gap, the cells of a grid of micrographs, the rows of a plate of spots. They are
//! frames of their own that belong to the panel, which stays. They are cut only along a seam the picture itself shows, a thin
//! line across all of it; where there is none, the person cuts (`pictures::Picturing::part`).
//! Of the same 50 pairs 28 were found before there were units, and 34 with them, none lost (December 2026): most of the new ones
//! are strips of a blot that stand under another. In 39 ordinary papers they brought 56 pairs, all of one field in two channels or
//! one map of cells coloured by two genes, which are 9 leads more.
//!
//! A jump of the ground is a seam too, and is the person's to cut: looked for in 55 papers (December 2026: two rows or columns
//! that differ everywhere by a step of one pixel), it cut some 270 panels, nearly all of them heat maps, charts
//! and blots along the edge of a band; the two montages of spots among them came apart in part only.

use super::drawn::Signs;
use super::gray::{groups, median, quantile, Gray, Tones};
use super::reuse::inner;

/// The least a panel is across, and the least a gutter, in pixels.
const MIN_PANEL: usize = 64;
const GUTTER: usize = 10;
/// How far from the ground a pixel may be and still be ground.
const TOLERANCE: f32 = 14.0;
/// How deep cells are cut again.
const DEPTH: usize = 4;
/// A panel with less content than this is all but empty: it matches every other empty panel.
pub const MIN_CONTENT: f32 = 0.03;

/// The least a picture set in rows is across and high, and in area; how much of its box it fills; and from how many on
/// a piece is taken for a set of them.
const MIN_TILE: usize = 16;
pub const MIN_TILE_AREA: usize = 1600;
const SOLID: f32 = 0.92;
const A_SET: usize = 3;

/// A line between two units is lighter than what is on both sides of it by so much, over so much of its length, and even: its
/// tones but for a tenth at either end are within so many of each other. It is no wider than this.
const STEP: f32 = 10.0;
const ALONG: f32 = 0.95;
const EVEN: f32 = 16.0;
const WIDEST: usize = 24;
/// How often a unit is cut again.
const AGAIN: usize = 3;

/// A box in a picture's pixels: left, top, right, bottom, the last two outside it.
pub type Box4 = [usize; 4];

/// The share of a picture's pixels that differ from its most usual tone.
pub fn content(gray: &Gray) -> f32 {
    if gray.px.is_empty() { return 0.0 }
    let middle = median(&mut gray.px.clone());
    gray.px.iter().filter(|v| (**v - middle).abs() > TOLERANCE).count() as f32 / gray.px.len() as f32
}

/// The tone of a picture's ground: the middle one of its rim; white, where much of the picture is and the rim is not: a
/// figure with a line drawn around it.
fn ground(gray: &Gray, [x0, y0, x1, y1]: Box4) -> f32 {
    const WHITE: f32 = 250.0;
    const MUCH: usize = 4;
    let mut rim: Vec<f32> = (x0..x1).flat_map(|x| [gray.at(x, y0), gray.at(x, y1 - 1)]).chain((y0..y1).flat_map(|y| [gray.at(x0, y), gray.at(x1 - 1, y)])).collect();
    let tone = median(&mut rim);
    let white = || (y0..y1).map(|y| gray.row(y)[x0..x1].iter().filter(|v| **v >= WHITE).count()).sum::<usize>();
    if tone < WHITE - TOLERANCE && white() * MUCH > (x1 - x0) * (y1 - y0) { 255.0 } else { tone }
}

/// For each row of a box (or each column, `down`), whether it is all but ground: nearly every pixel near the
/// ground's tone and no spread to speak of.
fn gutters(gray: &Gray, [x0, y0, x1, y1]: Box4, ground: f32, down: bool) -> Vec<bool> {
    let (lines, along) = if down { (x1 - x0, y1 - y0) } else { (y1 - y0, x1 - x0) };
    (0..lines).map(|line| {
        let (mut near, mut sum, mut squares) = (0usize, 0.0f64, 0.0f64);
        for at in 0..along {
            let value = if down { gray.at(x0 + line, y0 + at) } else { gray.at(x0 + at, y0 + line) };
            if (value - ground).abs() <= TOLERANCE { near += 1 }
            sum += value as f64;
            squares += (value as f64).powi(2);
        }
        let mean = sum / along as f64;
        near as f32 / along as f32 >= 0.92 && (squares / along as f64 - mean * mean).max(0.0).sqrt() <= TOLERANCE as f64
    }).collect()
}

/// The stretches of content between gutters wide enough to be one.
fn bands(gutter: &[bool]) -> Vec<(usize, usize)> {
    let length = gutter.len();
    let (mut found, mut start, mut at) = (vec![], 0, 0);
    while at < length {
        if !gutter[at] {
            at += 1;
            continue;
        }
        let mut run = at;
        while run < length && gutter[run] { run += 1 }
        if run - at >= GUTTER && at - start >= MIN_PANEL {
            found.push((start, at));
            start = run;
        }
        at = run;
    }
    if length - start >= MIN_PANEL { found.push((start, length)) }
    if found.is_empty() { vec![(0, length)] } else { found }
}

/// Without legends and uneven margins: the largest piece of content in a cell, when it is a panel by itself.
fn largest(gray: &Gray, cell: Box4, ground: f32) -> Box4 {
    let [x0, y0, x1, y1] = cell;
    let (w, h) = (x1 - x0, y1 - y0);
    let mask: Vec<bool> = (0..w * h).map(|at| (gray.at(x0 + at % w, y0 + at / w) - ground).abs() > TOLERANCE).collect();
    let (labels, sizes) = groups(&mask, w, h);
    let Some((pick, size)) = sizes.iter().enumerate().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0))).map(|(n, size)| (n as u32 + 1, *size)) else { return cell };
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for at in (0..w * h).filter(|at| labels[*at] == pick) { (left, top, right, bottom) = (left.min(at % w), top.min(at / w), right.max(at % w + 1), bottom.max(at / w + 1)) }
    if size < MIN_PANEL * MIN_PANEL / 4 || right - left < MIN_PANEL || bottom - top < MIN_PANEL { return cell }
    [x0 + left, y0 + top, x0 + right, y0 + bottom]
}

/// Whether a box holds a photograph and nothing drawn: few of its small blocks are of one tone to the pixel, as the cells
/// of a heat map, a key or a word on a coloured ground are, and some have a spread. Black is let pass: that is the ground
/// of a fluorescence picture.
fn photographed(gray: &Gray, [x0, y0, x1, y1]: Box4) -> bool {
    const BLOCK: usize = 4;
    const BLACK: f32 = 12.0;
    let (mut blocks, mut even, mut spread) = (0, 0, 0);
    for top in (y0..(y1 + 1).saturating_sub(BLOCK)).step_by(BLOCK) {
        for left in (x0..(x1 + 1).saturating_sub(BLOCK)).step_by(BLOCK) {
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for y in top..top + BLOCK { for x in left..left + BLOCK { (low, high) = (low.min(gray.at(x, y)), high.max(gray.at(x, y))) } }
            blocks += 1;
            if high - low <= 1.0 && high > BLACK { even += 1 }
            if high - low > 2.0 { spread += 1 }
        }
    }
    even * 20 < blocks * 9 && spread * 5 > blocks
}

/// What stands on the ground of a part of a figure by itself, in pieces that touch: the pictures, each a solid rectangle,
/// without its rim, which is half ground; and whatever else is large enough to be a panel.
struct Standing {
    pictures: Vec<Box4>,
    rest: Vec<Box4>,
}

/// Whether a piece fills its box as a picture does: nearly all of it; or most of it and up to its sides, for one as large as
/// a panel or a strip as long as one. A pale stain is near the ground in places, and a label set into a picture takes a piece
/// out of its edge. A strip with a line around it is a blot however little of it is dark, when there are blots in it and not
/// letters.
fn solid(mask: &[bool], w: usize, [x0, y0, x1, y1]: Box4) -> bool {
    const MOSTLY: f32 = 0.7;
    const LINED: f32 = 0.12;
    const BLOTS: f32 = 0.03;
    const REACH: usize = 4;
    let (across, high) = (x1 - x0, y1 - y0);
    let held = (y0..y1).map(|y| mask[y * w + x0..y * w + x1].iter().filter(|on| **on).count()).sum::<usize>() as f32 / (across * high) as f32;
    if held >= SOLID { return true }
    let strip = across >= MIN_PANEL && across >= 3 * high;
    if held < if strip { LINED } else { MOSTLY } || across < MIN_PANEL || high < MIN_PANEL && !strip { return false }
    let row = |y: usize, from: usize, to: usize| mask[y * w + from..y * w + to].contains(&true);
    let column = |x: usize, from: usize, to: usize| (from..to).any(|y| mask[y * w + x]);
    let share = |reached: usize, of: usize| reached as f32 / of as f32;
    let mut sides = [
        share((y0..y1).filter(|y| row(*y, x0, x0 + REACH)).count(), high), share((y0..y1).filter(|y| row(*y, x1 - REACH, x1)).count(), high),
        share((x0..x1).filter(|x| column(*x, y0, y0 + REACH)).count(), across), share((x0..x1).filter(|x| column(*x, y1 - REACH, y1)).count(), across),
    ];
    sides.sort_by(f32::total_cmp);
    if held >= MOSTLY { return sides[1] >= 0.85 && sides[0] >= 0.3 }
    let within: Vec<bool> = (y0 + REACH..y1 - REACH).flat_map(|y| mask[y * w + x0 + REACH..y * w + x1 - REACH].iter().copied()).collect();
    sides[0] >= 0.95 && inner(&within, across - 2 * REACH, high - 2 * REACH, 2) as f32 >= BLOTS * within.len() as f32
}

/// The pieces of a mask that touch, each with its box and how many pixels it has.
fn pieces(mask: &[bool], w: usize, h: usize) -> Vec<(Box4, usize)> {
    let (labels, sizes) = groups(mask, w, h);
    let mut held = vec![[usize::MAX, usize::MAX, 0, 0]; sizes.len()];
    for at in (0..w * h).filter(|at| labels[*at] > 0) {
        let (x, y, [x0, y0, x1, y1]) = (at % w, at / w, &mut held[labels[at] as usize - 1]);
        (*x0, *y0, *x1, *y1) = ((*x0).min(x), (*y0).min(y), (*x1).max(x + 1), (*y1).max(y + 1));
    }
    held.into_iter().zip(sizes).collect()
}

fn standing(gray: &Gray, area: Box4, ground: f32) -> Standing {
    let [x0, y0, x1, y1] = area;
    let (w, h) = (x1 - x0, y1 - y0);
    let mask: Vec<bool> = (0..w * h).map(|at| (gray.at(x0 + at % w, y0 + at / w) - ground).abs() > TOLERANCE).collect();
    let mut found = Standing { pictures: vec![], rest: vec![] };
    for ([left, top, right, bottom], size) in pieces(&mask, w, h) {
        let (across, high) = (right - left, bottom - top);
        let place = [x0 + left, y0 + top, x0 + right, y0 + bottom];
        if across >= MIN_TILE && high >= MIN_TILE && across * high >= MIN_TILE_AREA && solid(&mask, w, [left, top, right, bottom]) && photographed(gray, place) { found.pictures.push([place[0] + 1, place[1] + 1, place[2] - 1, place[3] - 1]) }
        else if across >= MIN_PANEL && high >= MIN_PANEL && size >= MIN_PANEL * MIN_PANEL / 4 { found.rest.push(place) }
    }
    found
}

/// The pictures of a piece that is a set of them, with whatever else of it is large enough to be a panel. None when it is no
/// set.
fn tiles(gray: &Gray, area: Box4, ground: f32) -> Vec<Box4> {
    let Standing { mut pictures, rest } = standing(gray, area, ground);
    if pictures.len() < A_SET { return vec![] }
    pictures.extend(rest);
    pictures
}

/// How much two boxes share.
fn shared(a: Box4, b: Box4) -> usize {
    a[2].min(b[2]).saturating_sub(a[0].max(b[0])) * a[3].min(b[3]).saturating_sub(a[1].max(b[1]))
}

fn size([x0, y0, x1, y1]: Box4) -> usize {
    (x1 - x0) * (y1 - y0)
}

/// Panels cut along the gutters, with every picture that stands by itself. Cutting leaves some out: a strip lower than a
/// panel between two gutters, and what is not the largest piece of its cell. One that a cut panel is already stays that
/// panel; a cut panel that holds pictures is let go for them, and for what else of it is large enough.
fn with_standing(gray: &Gray, cut: Vec<Box4>, ground: f32) -> Vec<Box4> {
    let Standing { pictures, rest } = standing(gray, [0, 0, gray.w, gray.h], ground);
    let inside = |small: Box4, large: Box4| shared(small, large) * 10 > size(small) * 8;
    let mut found: Vec<Box4> = vec![];
    let mut opened = vec![];
    for panel in &cut {
        if pictures.iter().any(|picture| same(*picture, *panel)) { found.push(*panel) }
        else if pictures.iter().any(|picture| inside(*picture, *panel)) { opened.push(*panel) }
        // A part of a picture is that picture.
        else if !pictures.iter().any(|picture| inside(*panel, *picture)) { found.push(*panel) }
    }
    found.extend(rest.into_iter().filter(|piece| opened.iter().any(|panel| inside(*piece, *panel)) && !pictures.iter().any(|picture| shared(*picture, *piece) > 0)));
    let more: Vec<Box4> = pictures.into_iter().filter(|picture| !found.iter().any(|panel| same(*picture, *panel))).collect();
    found.extend(more);
    found
}

/// The box a piece has drawn around it, when what is joined to that (a tick, the weight beside it, the words above) makes the piece
/// larger: from the first row to the last that has a line along it, and as far as those lines go.
fn lined(mask: &[bool], w: usize, [x0, y0, x1, y1]: Box4) -> Option<Box4> {
    const LONG: f32 = 0.6;
    const APART: usize = 3;
    let run = |y: usize| {
        let (mut at, mut best) = (x0, (0, 0));
        for run in mask[y * w + x0..y * w + x1].chunk_by(|a, b| a == b) {
            if run[0] && run.len() > best.1 - best.0 { best = (at, at + run.len()) }
            at += run.len();
        }
        Some(best).filter(|(from, to)| (to - from) as f32 >= LONG * (x1 - x0) as f32)
    };
    let (top, (left, right)) = (y0..y1).find_map(|y| Some((y, run(y)?)))?;
    let bottom = (top..y1).rev().find(|y| run(*y).is_some_and(|(from, to)| from.abs_diff(left) <= APART && to.abs_diff(right) <= APART))? + 1;
    let side = |from: usize| (from..from + APART).any(|x| (top..bottom).filter(|y| mask[y * w + x]).count() * 20 >= (bottom - top) * 19);
    (bottom - top >= MIN_TILE && right - left >= MIN_PANEL && side(left) && side(right - APART)).then_some([left, top, right, bottom])
}

/// The strips of blots that stand by themselves and are no solid rectangle, or one of an even tone: those whose ground is all but
/// the paper's, so that only the bands and what is around them differ from it, and those with words joined to the line around
/// them. They are gray, thick and soft at their edges, as words, bars and arrows are not (`drawn`), and have more than one band: a band by
/// itself is no strip. In 55 papers (December 2026) 34 strips had no
/// frame for this, and nothing else got one; a pair that a notice names was among them.
pub fn blots(tones: &Tones) -> Vec<Box4> {
    const HIGHEST: usize = 140;
    const HELD: f32 = 0.6;
    const RIM: usize = 4;
    let gray = &tones.luma;
    let (w, h) = (gray.w, gray.h);
    if w == 0 || h == 0 { return vec![] }
    let tone = ground(gray, [0, 0, w, h]);
    let mask: Vec<bool> = gray.px.iter().map(|v| (v - tone).abs() > TOLERANCE).collect();
    let mut found = vec![];
    for (piece, held) in pieces(&mask, w, h) {
        let strip = |[x0, y0, x1, y1]: Box4| x1 - x0 >= MIN_PANEL && (MIN_TILE..=HIGHEST).contains(&(y1 - y0)) && x1 - x0 >= 2 * (y1 - y0);
        if piece[2] - piece[0] < MIN_PANEL || piece[3] - piece[1] < MIN_TILE { continue }
        let line = lined(&mask, w, piece).filter(|line| strip(*line));
        let Some(place) = line.or(Some(piece).filter(|piece| strip(*piece) && held as f32 >= HELD * size(*piece) as f32)) else { continue };
        // Without the line around it, which is as hard as any.
        let [x0, y0, x1, y1] = place;
        let inset = if line.is_some() { RIM } else { 0 };
        let part = tones.cut([x0 + inset, y0 + inset, x1 - inset, y1 - inset]);
        let signs = Signs::of(&part);
        // On a ground of its own thin bands are enough, and harder ones: what else is so and gray has no ink but that of words.
        let (thick, hard) = if solid(&mask, w, place) { (0.1, 0.7) } else { (0.24, 0.55) };
        if signs.coloured < 0.02 && signs.thick > thick && signs.hard < hard && signs.steps < 0.1 && bands_of(&part.luma) > 1 {
            // A piece without a line around it ends where its ink does, and has no rim to leave out.
            let rim = usize::from(line.is_some());
            found.push([x0 + rim, y0 + rim, x1 - rim, y1 - rim]);
        }
    }
    found
}

/// How many bands a strip has: pieces nearer to its darkest than to its ground, each a two hundredth of it and more. Twelve lanes
/// of thin ones are a little more than that.
fn bands_of(gray: &Gray) -> usize {
    let mut tones = gray.px.clone();
    tones.sort_by(f32::total_cmp);
    let middle = (quantile(&tones, 0.02) + quantile(&tones, 0.95)) / 2.0;
    let mask: Vec<bool> = gray.px.iter().map(|v| *v < middle).collect();
    groups(&mask, gray.w, gray.h).1.into_iter().filter(|size| size * 200 >= gray.px.len()).count()
}

/// The lines across a picture that part its rows: from which row to which. Light ones; and dark ones, where what they part is
/// as low as a strip, since blots are stacked with a line between them, and a line drawn across a photograph (the edges of a
/// wound) parts nothing.
fn seams(gray: &Gray, dark: bool) -> Vec<(usize, usize)> {
    const NEAR: usize = 3;
    const STRIP: usize = 2;
    const LOW: usize = 100;
    let (w, h) = (gray.w, gray.h);
    if w == 0 || h < 2 * MIN_TILE { return vec![] }
    let over = |line: usize, side: usize, sign: f32| {
        let mut misses = ((1.0 - ALONG) * w as f32) as usize;
        gray.row(line).iter().zip(gray.row(side)).all(|(on, off)| {
            if (on - off) * sign >= STEP { return true }
            misses = misses.wrapping_sub(1);
            misses != usize::MAX
        })
    };
    let mut found: Vec<(usize, usize, f32)> = vec![];
    for y in NEAR..h - NEAR {
        for sign in [1.0, -1.0] {
            if sign < 0.0 && !dark || !(1..=NEAR).any(|up| over(y, y - up, sign)) { continue }
            let mut tones = gray.row(y).to_vec();
            tones.sort_by(f32::total_cmp);
            if quantile(&tones, 0.9) - quantile(&tones, 0.1) > EVEN { continue }
            let middle = quantile(&tones, 0.5);
            let on = |row: usize| gray.row(row).iter().filter(|v| (**v - middle).abs() <= TOLERANCE).count() * 10 >= w * 9;
            let mut below = None;
            for down in 1..WIDEST.min(h - y) {
                if over(y, y + down, sign) { below = Some(y + down); break }
                if down > NEAR && !on(y + down) { break }
            }
            let Some(below) = below else { continue };
            match found.last_mut().filter(|(_, to, of)| y <= to + 1 && *of == sign) {
                Some(last) => last.1 = last.1.max(below),
                None => found.push((y, below, sign)),
            }
        }
    }
    let parted: Vec<(usize, usize)> = found.iter().map(|(from, to, _)| (*from, *to)).collect();
    let high = |at: usize| {
        let (top, bottom) = (if at == 0 { 0 } else { parted[at - 1].1 }, parted.get(at).map_or(h, |next| next.0));
        bottom.saturating_sub(top)
    };
    found.iter().enumerate().filter(|(at, (_, _, sign))| *sign > 0.0 || [high(*at), high(at + 1)].iter().all(|high| *high <= LOW && high * STRIP <= w)).map(|(_, (from, to, _))| (*from, *to)).collect()
}

/// What is left between lines, without the pixel beside each, which is half line; slivers are a rim and no unit.
fn between(lines: &[(usize, usize)], length: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mut from = 0;
    for (start, end) in lines.iter().copied().chain([(length, length)]) {
        let to = if start == length { length } else { start - 1 };
        if to >= from + MIN_TILE { found.push((from, to)) }
        from = end + 1;
    }
    found
}

fn part(gray: &Gray, area: Box4, depth: usize, out: &mut Vec<Box4>) {
    let [x0, y0, x1, y1] = area;
    let own = gray.cut(area);
    let lines = |of: &Gray, dark: bool| between(&seams(of, dark), of.h);
    let (rows, columns) = (lines(&own, true), lines(&own.turned(), false));
    let all = |rows: &[(usize, usize)], columns: &[(usize, usize)]| -> Vec<Box4> { rows.iter().flat_map(|(top, bottom)| columns.iter().map(move |(left, right)| [x0 + left, y0 + top, x0 + right, y0 + bottom])).collect() };
    // As a grid; where its cells would be too small, by its rows or its columns alone.
    let cells = [all(&rows, &columns), all(&rows, &[(0, x1 - x0)]), all(&[(0, y1 - y0)], &columns)].into_iter().find(|cells| cells.len() > 1 && cells.iter().all(|[x0, y0, x1, y1]| super::reuse::big_enough(x1 - x0, y1 - y0)));
    match cells.filter(|_| depth < AGAIN) {
        Some(cells) => for cell in cells { part(gray, cell, depth + 1, out) },
        None => out.push(area),
    }
}

/// The units of a panel, where lines across it part it, in reading order; none for one that is a whole.
pub fn units(gray: &Gray, panel: Box4) -> Vec<Box4> {
    let mut found = vec![];
    if panel[0] >= panel[2] || panel[1] >= panel[3] { return found }
    part(gray, panel, 0, &mut found);
    if found.len() > 1 { found } else { vec![] }
}

/// A panel cut into so many rows and columns of the same size, in reading order; none where that makes slivers.
pub fn divided([x0, y0, x1, y1]: Box4, rows: usize, columns: usize) -> Vec<Box4> {
    if rows == 0 || columns == 0 || (x1 - x0) / columns < MIN_TILE || (y1 - y0) / rows < MIN_TILE { return vec![] }
    let at = |from: usize, to: usize, of: usize, nth: usize| from + ((to - from) * nth + of / 2) / of;
    (0..rows).flat_map(|row| (0..columns).map(move |column| [at(x0, x1, columns, column), at(y0, y1, rows, row), at(x0, x1, columns, column + 1), at(y0, y1, rows, row + 1)])).collect()
}

/// Whether two boxes are of one place.
pub fn same(a: Box4, b: Box4) -> bool {
    shared(a, b) * 10 > (size(a) + size(b) - shared(a, b)) * 7
}

fn blank(gray: &Gray, [x0, y0, x1, y1]: Box4, ground: f32) -> bool {
    let n = ((x1 - x0) * (y1 - y0)) as f64;
    let (mut off, mut sum, mut squares) = (0.0f64, 0.0f64, 0.0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            let value = gray.at(x, y) as f64;
            off += (value - ground as f64).abs();
            sum += value;
            squares += value * value;
        }
    }
    off / n < 6.0 && (squares / n - (sum / n).powi(2)).max(0.0).sqrt() < 8.0
}

fn cut(gray: &Gray, area: Box4, ground: f32, depth: usize, out: &mut Vec<Box4>) {
    let [x0, y0, x1, y1] = area;
    let (rows, cols) = if y1 - y0 < MIN_PANEL * 2 && x1 - x0 < MIN_PANEL * 2 { (vec![(0, y1 - y0)], vec![(0, x1 - x0)]) } else { (bands(&gutters(gray, area, ground, false)), bands(&gutters(gray, area, ground, true))) };
    if rows.len() <= 1 && cols.len() <= 1 {
        // Nothing to cut along: the piece itself, drawn in to its content. A whole figure with no margin is left
        // as it is: its rim is the picture, and nothing says what its ground is.
        let (top, bottom) = rows[0];
        let (left, right) = cols[0];
        let whole = [x0 + left, y0 + top, x0 + right, y0 + bottom];
        if right - left < MIN_PANEL || bottom - top < MIN_PANEL || blank(gray, whole, ground) { return }
        let set = tiles(gray, whole, ground);
        if !set.is_empty() { out.extend(set) } else { out.push(if depth > 0 || whole != area { largest(gray, whole, ground) } else { whole }) }
        return;
    }
    for (top, bottom) in &rows {
        for (left, right) in &cols {
            if right - left < MIN_PANEL || bottom - top < MIN_PANEL { continue }
            let cell = [x0 + left, y0 + top, x0 + right, y0 + bottom];
            if blank(gray, cell, ground) { continue }
            if depth + 1 < DEPTH { cut(gray, cell, ground, depth + 1, out) } else {
                let set = tiles(gray, cell, ground);
                if set.is_empty() { out.push(largest(gray, cell, ground)) } else { out.extend(set) }
            }
        }
    }
}

/// The panels a figure proposes, in reading order; the whole figure when it has no gutters. `gray` is how light
/// each pixel looks; `blots` are strips found in another way, which are panels where there is none.
pub fn boxes(gray: &Gray, blots: &[Box4]) -> Vec<Box4> {
    if gray.w == 0 || gray.h == 0 { return vec![] }
    let whole = [0, 0, gray.w, gray.h];
    let mut found = vec![];
    // The ground is the whole figure's: a cell's own rim is often its panel.
    let tone = ground(gray, whole);
    cut(gray, whole, tone, 0, &mut found);
    found = with_standing(gray, found, tone);
    let bare: Vec<Box4> = blots.iter().copied().filter(|blot| !found.iter().any(|panel| shared(*blot, *panel) * 2 > size(*blot).min(size(*panel)))).collect();
    found.extend(bare);
    if found.is_empty() { return vec![whole] }
    // Rows first: panels whose tops are within a third of a panel's least height of each other are one row.
    found.sort_by_key(|b| (b[1] / MIN_PANEL, b[0]));
    found
}

/// A box drawn by hand, kept inside the picture; none when it is a sliver.
pub fn clamped([x0, y0, x1, y1]: [f32; 4], w: usize, h: usize) -> Option<Box4> {
    let edge = |v: f32, most: usize| (v.round().max(0.0) as usize).min(most);
    let (left, right) = (edge(x0.min(x1), w), edge(x0.max(x1), w));
    let (top, bottom) = (edge(y0.min(y1), h), edge(y0.max(y1), h));
    (right - left >= 4 && bottom - top >= 4).then_some([left, top, right, bottom])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white figure with gray panels at the boxes given.
    fn figure(w: usize, h: usize, panels: &[Box4]) -> Gray {
        let mut gray = Gray { w, h, px: vec![255.0; w * h] };
        for (n, [x0, y0, x1, y1]) in panels.iter().enumerate() {
            for y in *y0..*y1 { for x in *x0..*x1 { gray.px[y * w + x] = 60.0 + (n * 20) as f32 + ((x * 7 + y * 13) % 40) as f32 } }
        }
        gray
    }

    #[test]
    fn a_grid_comes_apart_along_its_gutters() {
        let panels = [[10, 10, 190, 130], [210, 10, 390, 130], [10, 150, 190, 290], [210, 150, 390, 290]];
        assert_eq!(boxes(&figure(400, 300, &panels), &[]), panels.to_vec());
        // No gutter: the figure itself.
        assert_eq!(boxes(&figure(300, 200, &[[0, 0, 300, 200]]), &[]), vec![[0, 0, 300, 200]]);
        assert_eq!(boxes(&figure(60, 60, &[[0, 0, 60, 60]]), &[]), vec![[0, 0, 60, 60]]);
        assert_eq!(boxes(&Gray::default(), &[]), Vec::<Box4>::new());
    }

    #[test]
    fn rows_that_do_not_share_their_columns_are_cut_each_by_itself() {
        // One wide panel over three narrow ones.
        let panels = [[10, 10, 590, 150], [10, 180, 190, 330], [210, 180, 390, 330], [410, 180, 590, 330]];
        assert_eq!(boxes(&figure(600, 340, &panels), &[]), panels.to_vec());
        // A legend under a panel is not the panel: the largest piece of the cell is.
        let mut gray = figure(400, 300, &[[20, 20, 380, 200]]);
        for x in 40..200 { for y in 204..207 { gray.px[y * 400 + x] = 0.0 } }
        assert_eq!(boxes(&gray, &[]), vec![[20, 20, 380, 200]]);
    }

    #[test]
    fn rows_of_small_pictures_beside_words_are_each_a_panel() {
        // Strips a few pixels apart, with words beside them that reach over the gaps.
        let strips: Vec<Box4> = (0..6).map(|n| [200, 20 + n * 33, 282, 49 + n * 33]).collect();
        let mut gray = figure(300, 230, &strips);
        for n in 0..14 { for y in 24 + n * 14..31 + n * 14 { for x in 130..196 { if x % 9 < 6 { gray.px[y * 300 + x] = 0.0 } } } }
        let inside: Vec<Box4> = strips.iter().map(|[x0, y0, x1, y1]| [x0 + 1, y0 + 1, x1 - 1, y1 - 1]).collect();
        let mut found = boxes(&gray, &[]);
        found.sort();
        assert_eq!(found, inside);
        // The bars of a chart and the cells of a heat map are as solid, and drawn: one tone each.
        for (n, [x0, y0, x1, y1]) in strips.iter().enumerate() { for y in *y0..*y1 { for x in *x0..*x1 { gray.px[y * 300 + x] = 90.0 + n as f32 * 20.0 } } }
        assert!(boxes(&gray, &[]).iter().all(|found| found[3] - found[1] > 60));
        // Two are no set: the piece stays as it was.
        assert!(tiles(&figure(300, 90, &strips[..2]), [0, 0, 300, 90], 255.0).is_empty());
    }

    #[test]
    fn a_strip_that_stands_by_itself_has_its_frame() {
        // Lower than a panel, between two gutters: cutting leaves it out.
        let (panel, strip) = ([20, 20, 380, 200], [60, 230, 260, 262]);
        assert_eq!(boxes(&figure(400, 300, &[panel, strip]), &[]), vec![panel, [61, 231, 259, 261]]);
        // A line around the figure is not its ground.
        let mut gray = figure(400, 300, &[panel, strip]);
        for x in 0..400 { for y in [0, 1, 298, 299] { gray.px[y * 400 + x] = 0.0 } }
        for y in 0..300 { for x in [0, 1, 398, 399] { gray.px[y * 400 + x] = 0.0 } }
        assert_eq!(ground(&gray, [0, 0, 400, 300]), 255.0);
        let found = boxes(&gray, &[]);
        assert!(found.iter().any(|found| shared(*found, strip) * 10 > size(strip) * 8 && size(*found) < 2 * size(strip)), "{found:?}");
    }

    /// A photograph of so many pixels: a ground with grain, a slow shade, and spots as a plate has them.
    fn plate(w: usize, h: usize, spots: &[(f32, f32, f32)]) -> Gray {
        let mut state = 0x9E3779B97F4A7C15u64;
        let mut next = move || { state ^= state << 13; state ^= state >> 7; state ^= state << 17; (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5 };
        let mut gray = Gray::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let on = spots.iter().any(|(cx, cy, r)| (x as f32 - cx).hypot(y as f32 - cy) < *r);
                gray.px[y * w + x] = if on { 205.0 } else { 120.0 + x as f32 * 0.05 } + next() * 8.0;
            }
        }
        gray
    }

    fn lined(gray: &mut Gray, rows: &[usize], columns: &[usize], tone: f32) {
        for y in rows { for x in 0..gray.w { for y in *y..y + 2 { gray.px[y * gray.w + x] = tone } } }
        for x in columns { for y in 0..gray.h { for x in *x..x + 2 { gray.px[y * gray.w + x] = tone } } }
    }

    #[test]
    fn a_panel_is_parted_where_a_line_across_it_shows_the_seam() {
        // Four rows of three spots, a line between the first two and the last two: the picture does not show the other seams.
        let spots: Vec<(f32, f32, f32)> = (0..12).map(|n| (30.0 + (n % 3) as f32 * 60.0, 25.0 + (n / 3) as f32 * 50.0, 16.0)).collect();
        let whole = plate(180, 200, &spots);
        assert_eq!(units(&whole, [0, 0, 180, 200]), Vec::<Box4>::new());
        let mut gray = whole.clone();
        lined(&mut gray, &[49, 149], &[], 250.0);
        assert_eq!(units(&gray, [0, 0, 180, 200]), vec![[0, 0, 180, 48], [0, 52, 180, 148], [0, 152, 180, 200]]);
        // A line that ends on the way, and one that is no line but the edge of a lighter ground, part nothing.
        let mut gray = whole.clone();
        for x in 0..150 { for y in 49..51 { gray.px[y * 180 + x] = 250.0 } }
        for y in 120..200 { for x in 0..180 { gray.px[y * 180 + x] += 20.0 } }
        assert_eq!(units(&gray, [0, 0, 180, 200]), Vec::<Box4>::new());
        // A grid, in the place it has in its figure; a cell that is parted again.
        let mut gray = plate(400, 300, &[]);
        lined(&mut gray, &[149], &[199], 250.0);
        for y in 70..72 { for x in 0..199 { gray.px[y * 400 + x] = 250.0 } }
        assert_eq!(units(&gray, [0, 0, 400, 300]), vec![[0, 0, 198, 69], [0, 73, 198, 148], [202, 0, 400, 148], [0, 152, 198, 300], [202, 152, 400, 300]]);
        assert_eq!(units(&gray, [100, 100, 400, 300]), vec![[100, 100, 198, 148], [202, 100, 400, 148], [100, 152, 198, 300], [202, 152, 400, 300]]);
    }

    #[test]
    fn a_dark_line_parts_strips_and_not_a_photograph_it_is_drawn_on() {
        let mut blots = plate(300, 120, &[]);
        lined(&mut blots, &[59], &[], 10.0);
        assert_eq!(units(&blots, [0, 0, 300, 120]), vec![[0, 0, 300, 58], [0, 62, 300, 120]]);
        let mut wound = plate(300, 260, &[]);
        lined(&mut wound, &[129], &[99, 199], 10.0);
        assert_eq!(units(&wound, [0, 0, 300, 260]), Vec::<Box4>::new());
    }

    #[test]
    fn a_panel_is_divided_into_rows_and_columns() {
        assert_eq!(divided([10, 20, 110, 80], 2, 3), vec![[10, 20, 43, 50], [43, 20, 77, 50], [77, 20, 110, 50], [10, 50, 43, 80], [43, 50, 77, 80], [77, 50, 110, 80]]);
        assert!(divided([0, 0, 100, 100], 7, 1).is_empty() && divided([0, 0, 100, 100], 0, 1).is_empty());
    }

    #[test]
    fn an_empty_panel_and_a_box_drawn_by_hand() {
        assert!(content(&Gray { w: 50, h: 50, px: vec![255.0; 2500] }) < MIN_CONTENT);
        assert!(content(&figure(100, 100, &[[10, 10, 90, 90]])) > 0.3);
        assert_eq!(clamped([120.4, 80.0, -5.0, 20.2], 100, 60), Some([0, 20, 100, 60]));
        assert_eq!(clamped([10.0, 10.0, 12.0, 50.0], 100, 60), None);
    }

    #[test]
    fn a_strip_of_a_blot_has_its_frame_though_its_ground_is_nearly_the_papers() {
        // Four bands with soft edges, as dark as `ink` on a ground of `ground`; the figure beside them has a photograph.
        let band = |x: f32, y: f32, every: f32, (wide, high): (f32, f32)| (-((x.rem_euclid(every) - every / 2.0) / wide).powi(4) - (y / high).powi(4)).exp();
        let with = |draw: &dyn Fn(usize, usize) -> Option<f32>| {
            let mut gray = figure(500, 290, &[[20, 20, 480, 180]]);
            for y in 200..290 { for x in 0..500 { if let Some(v) = draw(x, y) { gray.px[y * 500 + x] = v } } }
            gray
        };
        let framed = |gray: &Gray| -> Vec<Box4> { boxes(gray, &blots(&Tones::gray(gray))).into_iter().filter(|b| b[1] >= 200).collect() };
        let near = |found: &[Box4], want: Box4| found.len() == 1 && found[0].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 6);
        let at = |x: usize, y: usize, [x0, y0, x1, y1]: Box4| (x0..x1).contains(&x) && (y0..y1).contains(&y);
        // A ground of one pale tone, and twelve thin bands.
        let place = [60, 230, 300, 280];
        let even = with(&|x, y| at(x, y, place).then(|| 234.0 - 200.0 * (-(((x - 60) % 20) as f32 - 10.0).powi(2) / 40.0 - (y as f32 - 252.0).powi(2) / 14.0).exp()));
        assert!(near(&framed(&even), place), "{:?}", framed(&even));
        // No ground to speak of: the bands and the haze that joins them.
        let haze = with(&|x, y| at(x, y, place).then(|| 246.0 - 200.0 * band(x as f32 - 60.0, y as f32 - 255.0, 60.0, (24.0, 8.0)) - 40.0 * (-((y as f32 - 255.0) / 14.0).powi(4)).exp()));
        assert!(near(&framed(&haze), [60, 240, 300, 270]), "{:?}", framed(&haze));
        // A line around it, a tick that touches it and a word at the end of that: the frame is the line's.
        let lined = with(&|x, y| {
            if at(x, y, place) { return Some(if at(x, y, [62, 232, 298, 278]) { 250.0 - 210.0 * band(x as f32 - 60.0, y as f32 - 255.0, 60.0, (22.0, 8.0)) } else { 10.0 }) }
            (at(x, y, [300, 254, 312, 257]) || at(x, y, [312, 244, 360, 268]) && (x / 3 + y / 5) % 2 == 0).then_some(0.0)
        });
        assert!(near(&framed(&lined), place), "{:?}", framed(&lined));
        let none = |gray: &Gray| blots(&Tones::gray(gray)).is_empty();
        // One band by itself, an arrow, a line of letters and a bar in colour are none.
        assert!(none(&with(&|x, y| at(x, y, [60, 230, 140, 265]).then(|| 255.0 - 215.0 * band(x as f32 - 60.0, y as f32 - 247.0, 80.0, (33.0, 12.0))))));
        assert!(none(&with(&|x, y| (at(x, y, [60, 252, 260, 258]) || x >= 260 && y.abs_diff(255) + (x - 260) < 16).then_some(0.0))));
        assert!(none(&with(&|x, y| (at(x, y, place) && (y == 254 || (x / 4) % 3 == 0)).then_some(20.0))));
        let bar = with(&|x, y| at(x, y, place).then(|| 246.0 - 200.0 * band(x as f32 - 60.0, y as f32 - 255.0, 60.0, (24.0, 8.0)) - 40.0 * (-((y as f32 - 255.0) / 14.0).powi(4)).exp()));
        let coloured = Tones { chroma: Gray { px: bar.px.iter().map(|v| 255.0 - v).collect(), ..bar.clone() }, ..Tones::gray(&bar) };
        assert!(!blots(&Tones::gray(&bar)).is_empty() && blots(&coloured).is_empty());
    }
}
