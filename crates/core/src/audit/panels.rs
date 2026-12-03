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
//! cell. So what stands on the ground by itself and is a picture gets its frame whatever the cutting made of it
//! (`with_standing`). Of the 50 pairs that notices of PLOS ONE name in 16 papers, that let six more be found.

use super::gray::{groups, median, Gray};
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

fn standing(gray: &Gray, area: Box4, ground: f32) -> Standing {
    let [x0, y0, x1, y1] = area;
    let (w, h) = (x1 - x0, y1 - y0);
    let mask: Vec<bool> = (0..w * h).map(|at| (gray.at(x0 + at % w, y0 + at / w) - ground).abs() > TOLERANCE).collect();
    let (labels, sizes) = groups(&mask, w, h);
    let mut held = vec![(usize::MAX, usize::MAX, 0, 0); sizes.len()];
    for at in (0..w * h).filter(|at| labels[*at] > 0) {
        let (x, y, box_) = (at % w, at / w, &mut held[labels[at] as usize - 1]);
        *box_ = (box_.0.min(x), box_.1.min(y), box_.2.max(x + 1), box_.3.max(y + 1));
    }
    let mut found = Standing { pictures: vec![], rest: vec![] };
    for ((left, top, right, bottom), size) in held.into_iter().zip(sizes) {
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
    let same = |a: Box4, b: Box4| shared(a, b) * 10 > (size(a) + size(b) - shared(a, b)) * 7;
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
/// each pixel looks.
pub fn boxes(gray: &Gray) -> Vec<Box4> {
    if gray.w == 0 || gray.h == 0 { return vec![] }
    let whole = [0, 0, gray.w, gray.h];
    let mut found = vec![];
    // The ground is the whole figure's: a cell's own rim is often its panel.
    let tone = ground(gray, whole);
    cut(gray, whole, tone, 0, &mut found);
    found = with_standing(gray, found, tone);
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
        assert_eq!(boxes(&figure(400, 300, &panels)), panels.to_vec());
        // No gutter: the figure itself.
        assert_eq!(boxes(&figure(300, 200, &[[0, 0, 300, 200]])), vec![[0, 0, 300, 200]]);
        assert_eq!(boxes(&figure(60, 60, &[[0, 0, 60, 60]])), vec![[0, 0, 60, 60]]);
        assert_eq!(boxes(&Gray::default()), Vec::<Box4>::new());
    }

    #[test]
    fn rows_that_do_not_share_their_columns_are_cut_each_by_itself() {
        // One wide panel over three narrow ones.
        let panels = [[10, 10, 590, 150], [10, 180, 190, 330], [210, 180, 390, 330], [410, 180, 590, 330]];
        assert_eq!(boxes(&figure(600, 340, &panels)), panels.to_vec());
        // A legend under a panel is not the panel: the largest piece of the cell is.
        let mut gray = figure(400, 300, &[[20, 20, 380, 200]]);
        for x in 40..200 { for y in 204..207 { gray.px[y * 400 + x] = 0.0 } }
        assert_eq!(boxes(&gray), vec![[20, 20, 380, 200]]);
    }

    #[test]
    fn rows_of_small_pictures_beside_words_are_each_a_panel() {
        // Strips a few pixels apart, with words beside them that reach over the gaps.
        let strips: Vec<Box4> = (0..6).map(|n| [200, 20 + n * 33, 282, 49 + n * 33]).collect();
        let mut gray = figure(300, 230, &strips);
        for n in 0..14 { for y in 24 + n * 14..31 + n * 14 { for x in 130..196 { if x % 9 < 6 { gray.px[y * 300 + x] = 0.0 } } } }
        let inside: Vec<Box4> = strips.iter().map(|[x0, y0, x1, y1]| [x0 + 1, y0 + 1, x1 - 1, y1 - 1]).collect();
        let mut found = boxes(&gray);
        found.sort();
        assert_eq!(found, inside);
        // The bars of a chart and the cells of a heat map are as solid, and drawn: one tone each.
        for (n, [x0, y0, x1, y1]) in strips.iter().enumerate() { for y in *y0..*y1 { for x in *x0..*x1 { gray.px[y * 300 + x] = 90.0 + n as f32 * 20.0 } } }
        assert!(boxes(&gray).iter().all(|found| found[3] - found[1] > 60));
        // Two are no set: the piece stays as it was.
        assert!(tiles(&figure(300, 90, &strips[..2]), [0, 0, 300, 90], 255.0).is_empty());
    }

    #[test]
    fn a_strip_that_stands_by_itself_has_its_frame() {
        // Lower than a panel, between two gutters: cutting leaves it out.
        let (panel, strip) = ([20, 20, 380, 200], [60, 230, 260, 262]);
        assert_eq!(boxes(&figure(400, 300, &[panel, strip])), vec![panel, [61, 231, 259, 261]]);
        // A line around the figure is not its ground.
        let mut gray = figure(400, 300, &[panel, strip]);
        for x in 0..400 { for y in [0, 1, 298, 299] { gray.px[y * 400 + x] = 0.0 } }
        for y in 0..300 { for x in [0, 1, 398, 399] { gray.px[y * 400 + x] = 0.0 } }
        assert_eq!(ground(&gray, [0, 0, 400, 300]), 255.0);
        let found = boxes(&gray);
        assert!(found.iter().any(|found| shared(*found, strip) * 10 > size(strip) * 8 && size(*found) < 2 * size(strip)), "{found:?}");
    }

    #[test]
    fn an_empty_panel_and_a_box_drawn_by_hand() {
        assert!(content(&Gray { w: 50, h: 50, px: vec![255.0; 2500] }) < MIN_CONTENT);
        assert!(content(&figure(100, 100, &[[10, 10, 90, 90]])) > 0.3);
        assert_eq!(clamped([120.4, 80.0, -5.0, 20.2], 100, 60), Some([0, 20, 100, 60]));
        assert_eq!(clamped([10.0, 10.0, 12.0, 50.0], 100, 60), None);
    }
}
