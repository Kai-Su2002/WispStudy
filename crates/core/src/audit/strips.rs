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

use super::gray::{quantile, Gray};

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

/// A panel as a strip, when it is one. `finer` is the same with more pixels, where there is one.
pub fn strip(own: &Gray, finer: Option<&Gray>) -> Option<Strip> {
    if own.h < LOWEST || own.h > HIGHEST || (own.w as f32) < LONG * own.h as f32 { return None }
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

/// The best places one strip has on another when it is slid over it in every size, small and quick; the likest first.
fn roughly(a: &Gray, b: &Gray) -> Vec<(f32, [f32; 4])> {
    const ACROSS: [f32; 8] = [0.7, 0.78, 0.87, 0.95, 1.05, 1.15, 1.28, 1.42];
    const DOWN: [f32; 5] = [0.75, 0.87, 1.0, 1.15, 1.33];
    let mut found = vec![];
    for sx in ACROSS {
        for sy in DOWN {
            let laid = b.resized(((b.w as f32 * sx).round() as usize).max(4), ((b.h as f32 * sy).round() as usize).max(4));
            let least = (LEAST * a.w.min(laid.w) as f32) as isize;
            let mut best = (-1.0f32, 0isize, 0isize);
            for dy in -2isize..=2 {
                let (top, bottom) = (dy.max(0), (a.h as isize).min(laid.h as isize + dy));
                if ((bottom - top) as f32) < 0.6 * a.h.min(laid.h) as f32 { continue }
                for dx in least - laid.w as isize..=a.w as isize - least {
                    let (left, right) = (dx.max(0), (a.w as isize).min(laid.w as isize + dx));
                    if right - left < least { continue }
                    let mut sums = [0.0f32; 6];
                    for y in top..bottom {
                        let one = &a.row(y as usize)[left as usize..right as usize];
                        let other = &laid.row((y - dy) as usize)[(left - dx) as usize..(right - dx) as usize];
                        for (p, q) in one.iter().zip(other) { (sums[1], sums[2], sums[3], sums[4], sums[5]) = (sums[1] + p, sums[2] + q, sums[3] + p * p, sums[4] + q * q, sums[5] + p * q) }
                    }
                    sums[0] = ((right - left) * (bottom - top)) as f32;
                    let agree = agreement(sums);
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
    for y in (0..a.h).step_by(step) {
        for x in (0..a.w).step_by(step) {
            let (from_x, from_y) = ((x as f32 - dx) / sx, (y as f32 - lean * (x as f32 - a.w as f32 / 2.0) - dy) / sy);
            if from_x < 0.0 || from_y < 0.0 || from_x > b.w as f32 - 1.0 || from_y > b.h as f32 - 1.0 { continue }
            let Some(q) = b.between(from_x, from_y) else { continue };
            let p = a.px[y * a.w + x];
            (sums[0], sums[1], sums[2], sums[3], sums[4], sums[5]) = (sums[0] + 1.0, sums[1] + p, sums[2] + q, sums[3] + p * p, sums[4] + q * q, sums[5] + p * q);
        }
    }
    let whole = (a.w.min((b.w as f32 * sx) as usize) * a.h.min((b.h as f32 * sy) as usize)) as f32 / (step * step) as f32;
    if sums[0] < LEAST * whole { -1.0 } else { agreement(sums) }
}

/// The placing made better step by step, each time in the direction that helps, until no small step does.
fn closely(a: &Gray, b: &Gray, mut at: [f32; 5]) -> (f32, [f32; 5]) {
    let mut step = [0.06f32, 0.08, 3.0, 2.0, 0.02];
    let mut fine = 2;
    let mut best = laid(a, b, at, fine);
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
        if moved { continue }
        if step[2] < 0.15 { return (best, at) }
        for size in step.iter_mut() { *size /= 2.0 }
        if fine > 1 && step[2] < 1.0 { (fine, best) = (1, laid(a, b, at, 1)) }
    }
}

/// How `b` lies on `a` when they are one strip.
pub fn one(a: &Strip, b: &Strip) -> Option<Laid> {
    let mut best: Option<Laid> = None;
    for (across, down) in [(false, false), (true, true), (true, false), (false, true)] {
        let (ink, small) = (turned_over(&b.ink, across, down), turned_over(&b.small, across, down));
        for (_, [sx, sy, dx, dy]) in roughly(&a.small, &small).into_iter().take(2) {
            // The small ones are a quarter as large.
            let (whole, at) = closely(&a.ink, &ink, [sx, sy, dx * 4.0, dy * 4.0, 0.0]);
            if best.is_none_or(|best| whole > best.whole) { best = Some(Laid { whole, detail: 0.0, across, down, at }) }
        }
    }
    let mut best = best?;
    best.detail = laid(&a.detail, &turned_over(&b.detail, best.across, best.down), best.at, 1);
    SURE.iter().any(|(whole, detail)| best.whole >= *whole && best.detail >= *detail).then_some(best)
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
