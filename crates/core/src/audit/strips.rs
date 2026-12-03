//! Whether two strips are one: a blot cut to its band, a row of a spot assay, the bands of a gel. A few smooth blobs on an
//! even ground have hardly a point to be told by (`sift`), and the same strip is put into a figure squeezed, turned over or
//! with other contrast; but laid on each other exactly, the two are the same in every edge. So a strip is compared whole:
//! one is laid on the other in every size, shift and turning over, roughly first (`roughly`) and then as well as it goes
//! (`closely`), and what is asked is how far the two agree then, in the bands and in their detail with the bands taken out.
//!
//! The numbers are from the 29 pairs of strips that notices of PLOS ONE name in 16 papers (December 2026) and 400 pairs of
//! strips of different papers. Fifteen of the named agreed to 0.993 and more, with their detail to 0.9 and more; of the others
//! the best had 0.988 and 0.92, since any two rows of bands can be laid on each other to 0.95. Roughly laid, the two kinds are
//! not apart: what tells them is that the same strip goes on getting better.
//!
//! Round spots can be laid on each other to 0.994, with their detail to 0.97: every row of a plate is three or four circles as far
//! apart as the pipette's tips. So two strips must agree in what they have beyond the outlines of their bands as well. The 48 pairs of
//! strips found in the 16 papers agree in that to 0.45 and more; the rows of one plate, seven of them held against each other,
//! to 0.08 to 0.21, and one of them copied, made larger, relit and kept as a JPEG of 80, to 0.58.

use super::gray::{groups, quantile, Gray};

/// How high a strip is compared, in pixels: the smallest in a figure are about as high as that where its file is sharp.
const TALL: usize = 40;
/// A strip is so many times as long as it is high, and no higher than this in the pixels of a figure's picture.
const LONG: f32 = 1.8;
const HIGHEST: usize = 100;
const LOWEST: usize = 14;
/// Less between its ground and its darkest than this is no band.
const CONTRAST: f32 = 25.0;
/// How much of the shorter strip must lie on the other.
const LEAST: f32 = 0.6;
/// Worth being laid closely; and one strip twice: how far the whole agrees, and how far the detail. One of the two may be a
/// little less when the other is that much surer.
const ROUGH: f32 = 0.86;
const SURE: [(f32, f32); 2] = [(0.992, 0.95), (0.996, 0.9)];
/// And how far they agree in what they have beyond the outlines of their bands (`beyond_outline`).
const FINE: f32 = 0.35;

/// A strip made ready: its ink from 0 to about 1, at `TALL`, without its rim, which is often a drawn line; what of it is
/// detail; and how its pixels are in those of its panel (a size and a start, across and down).
#[derive(Clone, Debug, Default)]
pub struct Strip {
    ink: Gray,
    detail: Gray,
    small: Gray,
    to_own: [f32; 4],
}

/// How one strip lies on another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    /// How far the two agree, and their detail.
    pub whole: f32,
    pub detail: f32,
    /// The second is mirrored left to right, and top to bottom.
    pub across: bool,
    pub down: bool,
    /// Its size on the first, across and down, where it begins there, and how much it leans.
    at: [f32; 5],
}

/// Whether a panel of this size is as long and as low as a strip.
pub fn is_shaped(w: usize, h: usize) -> bool {
    (LOWEST..=HIGHEST).contains(&h) && w as f32 >= LONG * h as f32
}

/// A panel as a strip, when it is one. `finer` is the same with more pixels, where there is one.
pub fn strip(own: &Gray, finer: Option<&Gray>) -> Option<Strip> {
    if !is_shaped(own.w, own.h) { return None }
    let from = finer.filter(|finer| finer.w > own.w && finer.h > own.h).unwrap_or(own);
    let rim = (from.h * 7 / 100).max(2 * from.h / own.h);
    let part = from.cut([rim, rim, from.w - rim, from.h - rim]);
    let (w, by) = ((part.w * TALL / part.h).max(TALL), TALL as f32 / part.h as f32);
    let mut ink = part.resized(w, TALL);
    let mut tones = ink.px.clone();
    tones.sort_by(f32::total_cmp);
    let (low, middle, high) = (quantile(&tones, 0.01), quantile(&tones, 0.5), quantile(&tones, 0.99));
    if high - low < CONTRAST { return None }
    // Ink is what is not the ground: dark on light, or light on dark.
    let dark = middle - low > high - middle;
    let (ground, end) = if dark { (quantile(&tones, 0.9), low) } else { (quantile(&tones, 0.1), high) };
    for v in ink.px.iter_mut() { *v = ((*v - ground) / (end - ground)).clamp(0.0, 1.2) }
    let to = own.h as f32 / from.h as f32;
    let blurred = ink.blurred(1.0);
    let wide = ink.blurred(3.0);
    let detail = Gray { px: blurred.px.iter().zip(&wide.px).map(|(a, b)| a - b).collect(), ..blurred.clone() };
    let small = blurred.resized((w / 4).max(8), TALL / 4);
    Some(Strip { ink: blurred, detail, small, to_own: [to / by, to / by, rim as f32 * to, rim as f32 * to] })
}

fn turned_over(gray: &Gray, across: bool, down: bool) -> Gray {
    let mut out = if across { gray.mirrored() } else { gray.clone() };
    if down { out = Gray { px: out.px.chunks(out.w).rev().flatten().copied().collect(), ..out } }
    out
}

/// How far what is summed up agrees: n, the sums, the sums of squares and of products.
fn agreement([n, a, b, aa, bb, ab]: [f32; 6]) -> f32 {
    let spread = (aa - a * a / n) * (bb - b * b / n);
    if n < 1.0 || spread <= 1e-9 { -1.0 } else { (ab - a * b / n) / spread.sqrt() }
}

/// The sums of a picture's values, and of their squares, along each row up to each place: what a stretch of one sums to is
/// the one at its end less the one at its beginning.
fn summed(gray: &Gray) -> Vec<[f32; 2]> {
    let mut sums = Vec::with_capacity((gray.w + 1) * gray.h);
    for row in gray.px.chunks_exact(gray.w) {
        let mut sum = [0.0f32; 2];
        sums.push(sum);
        for v in row {
            sum = [sum[0] + v, sum[1] + v * v];
            sums.push(sum);
        }
    }
    sums
}

/// What two stretches sum to, value by value multiplied: eight at once.
fn multiplied(one: &[f32], other: &[f32]) -> f32 {
    let ((one, ends), (other, other_ends)) = (one.as_chunks::<8>(), other.as_chunks::<8>());
    let mut sums = [0.0f32; 8];
    for (p, q) in one.iter().zip(other) { for n in 0..8 { sums[n] += p[n] * q[n] } }
    sums.iter().sum::<f32>() + ends.iter().zip(other_ends).map(|(p, q)| p * q).sum::<f32>()
}

/// The best places one strip has on another when it is slid over it in every size, small and quick; the likest first. `sums` are
/// the first one's (`summed`).
fn roughly(a: &Gray, sums: &[[f32; 2]], b: &Gray) -> Vec<(f32, [f32; 4])> {
    const ACROSS: [f32; 8] = [0.7, 0.78, 0.87, 0.95, 1.05, 1.15, 1.28, 1.42];
    const DOWN: [f32; 5] = [0.75, 0.87, 1.0, 1.15, 1.33];
    let mut found = vec![];
    for sx in ACROSS {
        for sy in DOWN {
            let laid = b.resized(((b.w as f32 * sx).round() as usize).max(4), ((b.h as f32 * sy).round() as usize).max(4));
            let others = summed(&laid);
            let least = (LEAST * a.w.min(laid.w) as f32) as isize;
            let mut best = (-1.0f32, 0isize, 0isize);
            for dy in -2isize..=2 {
                let (top, bottom) = (dy.max(0), (a.h as isize).min(laid.h as isize + dy));
                if ((bottom - top) as f32) < 0.6 * a.h.min(laid.h) as f32 { continue }
                for dx in least - laid.w as isize..=a.w as isize - least {
                    let (left, right) = (dx.max(0), (a.w as isize).min(laid.w as isize + dx));
                    if right - left < least { continue }
                    let (left, right, from, to) = (left as usize, right as usize, (left - dx) as usize, (right - dx) as usize);
                    let mut all = [((right - left) * (bottom - top) as usize) as f32, 0.0, 0.0, 0.0, 0.0, 0.0];
                    for y in top..bottom {
                        let (y, other) = (y as usize, (y - dy) as usize);
                        let stretch = |sums: &[[f32; 2]], at: usize, from: usize, to: usize| { let (end, start) = (sums[at + to], sums[at + from]); [end[0] - start[0], end[1] - start[1]] };
                        let ([p, pp], [q, qq]) = (stretch(sums, y * (a.w + 1), left, right), stretch(&others, other * (laid.w + 1), from, to));
                        (all[1], all[2], all[3], all[4], all[5]) = (all[1] + p, all[2] + q, all[3] + pp, all[4] + qq, all[5] + multiplied(&a.row(y)[left..right], &laid.row(other)[from..to]));
                    }
                    let agree = agreement(all);
                    if agree > best.0 { best = (agree, dx, dy) }
                }
            }
            if best.0 >= ROUGH { found.push((best.0, [sx, sy, best.1 as f32, best.2 as f32])) }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found
}

/// How far `b`, laid on `a` as `at` says, agrees with it where it lies, every `step`th pixel; nothing where too little does.
fn laid(a: &Gray, b: &Gray, [sx, sy, dx, dy, lean]: [f32; 5], step: usize) -> f32 {
    if sx < 0.3 || sy < 0.3 { return -1.0 }
    let mut sums = [0.0f32; 6];
    // Where each column falls in the other, and how far it leans, are the same in every row.
    let (right, bottom) = (b.w as f32 - 1.0, b.h as f32 - 1.0);
    let columns: Vec<(usize, usize, f32, f32)> = (0..a.w).step_by(step).filter_map(|x| {
        let from = (x as f32 - dx) / sx;
        (from >= 0.0 && from <= right).then(|| (x, from as usize, from - from.floor(), lean * (x as f32 - a.w as f32 / 2.0)))
    }).collect();
    for y in (0..a.h).step_by(step) {
        let on = a.row(y);
        for (x, left, part, leant) in &columns {
            let from = (y as f32 - leant - dy) / sy;
            if !(0.0..=bottom).contains(&from) { continue }
            let (top, down) = (from as usize, from - from.floor());
            let (above, below) = (b.row(top), b.row((top + 1).min(b.h - 1)));
            let next = (left + 1).min(b.w - 1);
            let (upper, lower) = (above[*left] + (above[next] - above[*left]) * part, below[*left] + (below[next] - below[*left]) * part);
            let (p, q) = (on[*x], upper + (lower - upper) * down);
            (sums[0], sums[1], sums[2], sums[3], sums[4], sums[5]) = (sums[0] + 1.0, sums[1] + p, sums[2] + q, sums[3] + p * p, sums[4] + q * q, sums[5] + p * q);
        }
    }
    let whole = (a.w.min((b.w as f32 * sx) as usize) * a.h.min((b.h as f32 * sy) as usize)) as f32 / (step * step) as f32;
    if sums[0] < LEAST * whole { -1.0 } else { agreement(sums) }
}

/// How far a placing must agree once no step of so many pixels helps, to be worth smaller ones. Of 26 000 placings of strips in 17 papers
/// (December 2026) 272 came to `SURE`, and those had 0.858, 0.862, 0.960, 0.979 and 0.986 by then at the least, of the last four
/// half the others no more than 0.91 and three quarters no more than 0.94: nearly all the time went into those.
const HOPE: [(f32, f32); 5] = [(3.0, 0.8), (1.5, 0.84), (0.75, 0.94), (0.375, 0.97), (0.1875, 0.98)];

/// The placing made better with steps of one size, every `fine`th pixel looked at, until none of them helps.
fn settled(a: &Gray, b: &Gray, (mut best, mut at): (f32, [f32; 5]), step: [f32; 5], fine: usize) -> (f32, [f32; 5]) {
    loop {
        let mut moved = false;
        // Each by itself, then size and shift together: made larger, a strip moves too.
        let single = (0..5).flat_map(|n| [1.0f32, -1.0].map(|way| [(n, way), (n, 0.0)]));
        let both = [(0, 2, 1.0f32), (1, 3, 4.0)].into_iter().flat_map(|(size, shift, more)| [(1.0f32, 1.0f32), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| [(size, x), (shift, y * more)]));
        for change in single.chain(both) {
            let mut next = at;
            for (n, way) in change { next[n] += way * step[n] }
            let agree = laid(a, b, next, fine);
            if agree > best + 1e-5 { (best, at, moved) = (agree, next, true) }
        }
        if !moved { return (best, at) }
    }
}

/// The placing made better step by step, the steps smaller and smaller, as long as there is hope for it.
fn closely(a: &Gray, b: &Gray, at: [f32; 5]) -> (f32, [f32; 5]) {
    let mut step = [0.06f32, 0.08, 3.0, 2.0, 0.02];
    let mut fine = 2;
    let mut now = (laid(a, b, at, fine), at);
    loop {
        now = settled(a, b, now, step, fine);
        let hopeless = |agree: f32, shift: f32| HOPE.iter().any(|(of, least)| *of == shift && agree < *least);
        if step[2] < 0.15 || hopeless(now.0, step[2]) { return now }
        for size in step.iter_mut() { *size /= 2.0 }
        if fine > 1 && step[2] < 1.0 {
            // Every pixel is four times the work: whether it is worth it, every second one tells.
            if hopeless(settled(a, b, now, step, fine).0, step[2]) { return now }
            (fine, now.0) = (1, laid(a, b, now.1, 1));
        }
    }
}

/// What a strip's bands or spots are beyond their outline: its ink less, for each of them, what is usual as far from the middle
/// as that, measured along its two axes; and of that the detail. A row of round spots has nothing but its outlines in common with
/// every other: what is its own is where the single colonies lie.
fn beyond_outline(ink: &Gray) -> Gray {
    const INKED: f32 = 0.5;
    const LEAST: usize = 40;
    const RINGS: usize = 24;
    const REACHED: f32 = 1.6;
    let (w, h) = (ink.w, ink.h);
    let mask: Vec<bool> = ink.px.iter().map(|v| *v > INKED).collect();
    let (labels, sizes) = groups(&mask, w, h);
    // Of each: how many pixels, their middle, and how they lie around it.
    let mut sums = vec![[0.0f32; 6]; sizes.len()];
    for at in (0..w * h).filter(|at| labels[*at] > 0) {
        let (x, y, sum) = ((at % w) as f32, (at / w) as f32, &mut sums[labels[at] as usize - 1]);
        for (sum, add) in sum.iter_mut().zip([1.0, x, y, x * x, y * y, x * y]) { *sum += add }
    }
    let blobs: Vec<[f32; 5]> = sums.into_iter().filter(|sum| sum[0] >= LEAST as f32).filter_map(|[n, x, y, xx, yy, xy]| {
        let (x, y) = (x / n, y / n);
        let (xx, yy, xy) = (xx / n - x * x, yy / n - y * y, xy / n - x * y);
        let det = xx * yy - xy * xy;
        // An even ellipse reaches to twice its spread.
        (det > 1e-3).then(|| [x, y, yy / det / 4.0, xx / det / 4.0, -2.0 * xy / det / 4.0])
    }).collect();
    let ring = |at: usize| {
        let (x, y) = ((at % w) as f32, (at / w) as f32);
        blobs.iter().enumerate().map(|(n, [cx, cy, a, b, c])| (n, (a * (x - cx).powi(2) + b * (y - cy).powi(2) + c * (x - cx) * (y - cy)).max(0.0).sqrt())).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, far)| *far < REACHED).map(|(n, far)| n * RINGS + ((far / REACHED * RINGS as f32) as usize).min(RINGS - 1))
    };
    let rings: Vec<Option<usize>> = (0..w * h).map(ring).collect();
    let mut usual = vec![(0.0f32, 0.0f32); blobs.len() * RINGS];
    for (ring, v) in rings.iter().zip(&ink.px) { if let Some(ring) = ring { usual[*ring] = (usual[*ring].0 + 1.0, usual[*ring].1 + v) } }
    let beyond = Gray { w, h, px: rings.iter().zip(&ink.px).map(|(ring, v)| ring.map_or(0.0, |ring| v - usual[ring].1 / usual[ring].0)).collect() };
    let wide = beyond.blurred(2.0);
    Gray { px: beyond.px.iter().zip(&wide.px).map(|(a, b)| a - b).collect(), ..beyond }
}

/// What `one` takes, in billionths of a second of one thread (`reuse::takes`).
pub fn takes(a: &Strip, b: &Strip) -> f64 {
    800_000.0 + 55.0 * (a.ink.w * b.ink.w) as f64
}

/// How `b` lies on `a` when they are one strip.
pub fn one(a: &Strip, b: &Strip) -> Option<Laid> {
    let mut best: Option<Laid> = None;
    let sums = summed(&a.small);
    for (across, down) in [(false, false), (true, true), (true, false), (false, true)] {
        let (ink, small) = (turned_over(&b.ink, across, down), turned_over(&b.small, across, down));
        for (_, [sx, sy, dx, dy]) in roughly(&a.small, &sums, &small).into_iter().take(2) {
            // The small ones are a quarter as large.
            let (whole, at) = closely(&a.ink, &ink, [sx, sy, dx * 4.0, dy * 4.0, 0.0]);
            if best.is_none_or(|best| whole > best.whole) { best = Some(Laid { whole, detail: 0.0, across, down, at }) }
        }
    }
    let mut best = best?;
    best.detail = laid(&a.detail, &turned_over(&b.detail, best.across, best.down), best.at, 1);
    if !SURE.iter().any(|(whole, detail)| best.whole >= *whole && best.detail >= *detail) { return None }
    let fine = laid(&beyond_outline(&a.ink), &turned_over(&beyond_outline(&b.ink), best.across, best.down), best.at, 1);
    (fine >= FINE).then_some(best)
}

impl Laid {
    /// Where the two lie on each other, as a box in each panel's own pixels; and the second's size on the first, across and down.
    pub fn places(&self, a: &Strip, b: &Strip) -> ([f32; 4], [f32; 4], [f32; 2]) {
        let [sx, sy, dx, dy, _] = self.at;
        let on = [dx.max(0.0), dy.max(0.0), (dx + sx * b.ink.w as f32).min(a.ink.w as f32), (dy + sy * b.ink.h as f32).min(a.ink.h as f32)];
        let mut of = [(on[0] - dx) / sx, (on[1] - dy) / sy, (on[2] - dx) / sx, (on[3] - dy) / sy];
        if self.across { (of[0], of[2]) = (b.ink.w as f32 - of[2], b.ink.w as f32 - of[0]) }
        if self.down { (of[1], of[3]) = (b.ink.h as f32 - of[3], b.ink.h as f32 - of[1]) }
        let own = |[x0, y0, x1, y1]: [f32; 4], [w, h, x, y]: [f32; 4]| [x0 * w + x, y0 * h + y, x1 * w + x, y1 * h + y];
        (own(on, a.to_own), own(of, b.to_own), [b.to_own[0] / (sx * a.to_own[0]), b.to_own[1] / (sy * a.to_own[1])])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blot: `bands` as (where across, how wide, how dark), on an even ground with some grain.
    fn blot(w: usize, h: usize, bands: &[(f32, f32, f32)], seed: u64) -> Gray {
        let mut state = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let mut next = move || { state ^= state << 13; state ^= state >> 7; state ^= state << 17; (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5 };
        let mut gray = Gray { w, h, px: vec![0.0; w * h] };
        for y in 0..h {
            for x in 0..w {
                let mut ink = 0.0f32;
                for (n, (at, wide, dark)) in bands.iter().enumerate() {
                    let (u, v) = ((x as f32 - at) / wide, (y as f32 - h as f32 * 0.5 - ((x as f32 - at) / 9.0 + n as f32 * 2.1).sin() * 1.6) / (h as f32 * (0.15 + 0.03 * ((n * 7) % 4) as f32)));
                    ink = ink.max(dark * (-(u.powi(4) + v * v)).exp());
                }
                gray.px[y * w + x] = 205.0 - 170.0 * ink + next() * 5.0;
            }
        }
        gray
    }

    #[test]
    fn one_strip_is_told_however_it_was_put_in() {
        let bands = [(40.0, 22.0, 0.9), (105.0, 18.0, 0.6), (160.0, 24.0, 1.0), (228.0, 20.0, 0.75)];
        let first = blot(270, 60, &bands, 3);
        let a = strip(&first, None).unwrap();
        // Another height and width, and other contrast.
        let squeezed = first.resized(230, 66);
        let relit = Gray { px: squeezed.px.iter().map(|v| 60.0 + v * 0.6).collect(), ..squeezed };
        let found = one(&a, &strip(&relit, None).unwrap()).expect("squeezed and relit");
        assert!(!found.across && !found.down && found.whole > 0.995, "{found:?}");
        // Turned half round.
        let turned = Gray { px: first.px.iter().rev().copied().collect(), ..first.clone() };
        let found = one(&a, &strip(&turned, None).unwrap()).expect("turned");
        assert!(found.across && found.down, "{found:?}");
        // Three of its four lanes: told where they are.
        let part = strip(&first.cut([70, 0, 270, 60]), None).unwrap();
        let found = one(&a, &part).expect("a part");
        let (on, of, _) = found.places(&a, &part);
        assert!((on[0] - 74.0).abs() < 4.0 && of[0] < 6.0 && of[2] > 190.0, "{on:?} {of:?}");
    }

    #[test]
    fn two_rows_of_bands_are_not_one() {
        let first = strip(&blot(270, 60, &[(40.0, 22.0, 0.9), (105.0, 22.0, 0.9), (165.0, 22.0, 0.9), (228.0, 22.0, 0.9)], 3), None).unwrap();
        let second = strip(&blot(270, 60, &[(42.0, 20.0, 0.9), (103.0, 24.0, 0.8), (170.0, 21.0, 0.9), (226.0, 23.0, 1.0)], 5), None).unwrap();
        assert_eq!(one(&first, &second), None);
        // No strip: too high, too short, or nothing on it.
        assert!(strip(&blot(270, 140, &[(40.0, 22.0, 0.9)], 1), None).is_none() && strip(&blot(80, 60, &[(40.0, 22.0, 0.9)], 1), None).is_none() && strip(&blot(270, 60, &[], 1), None).is_none());
    }
}
