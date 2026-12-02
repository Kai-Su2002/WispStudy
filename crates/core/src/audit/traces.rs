//! Traces of editing inside one photograph, needing no second copy of it.
//!
//! Three things are asked of a blot or a micrograph by itself: does the ground jump along a straight line (lanes
//! put together from two exposures), is a patch far smoother than what surrounds it (a band erased or healed
//! over), and has the ground been pushed to pure white (the contrast clipped, faint bands gone with it). Each is
//! something for the eye, never a verdict: a splice the legend declares, a scanner's white margin and an
//! overexposed field leave the same marks. A copy with its grain copied along is `reuse::within`, not this.
//!
//! A port of the reference's `ria/detect/forensics.py`, numbers and all; they were set on made-up blots and
//! micrographs, and on the panels of three papers this gives the reference's own traces. What differs is what is
//! read at all: the reference reads the panels a person or a detector called a blot or a micrograph, and here a
//! panel's kind is not known. So a panel whose ground is pure white or pure black over more than a tenth of it
//! is not read (`readable`): print and charts on white are that, and so is a blot or a field whose contrast was
//! pushed to the limit, where a seam has no ground to show in and nothing has grain to be smoother than. Such a
//! panel is counted, not listed as a lead: on real papers three panels in four are of that kind.

use super::gray::{groups, median, quantile, Gray};

/// Pixels each side of a line that may be a seam; a thinner panel has no room for them.
const WINDOW: usize = 8;
const MIN_SIDE: usize = 64;
/// Gray levels a column's bright and dark quarters must both jump by.
const LEVEL_STEP: f32 = 5.0;
/// Grain on one side of a line this many times the other's, in three of four quarters.
const NOISE_RATIO: f32 = 1.8;
/// Smoothness is judged block by block; a patch this share as grainy as the panel's middle block is smoothed over.
const BLOCK: usize = 12;
const SMOOTH: f32 = 0.35;
const MIN_SMOOTH_BLOCKS: usize = 4;
const MIN_SMOOTH_AREA: f32 = 0.01;
/// A panel with more than this share of its blocks flat at pure white or pure black is not read for traces.
const CLIPPED: f32 = 0.1;
const SATURATED: (f32, f32) = (3.0, 252.0);
/// A panel whose middle block has less grain than this is a drawing, or clipped already.
pub const GRAIN: f32 = 0.6;

/// One trace: what it is (`seam`, `smoothed`), in words, and where in the panel's own pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub what: &'static str,
    pub detail: String,
    pub outline: Vec<[f32; 2]>,
}

/// The grain of each block of a panel and its tone, with how many blocks across and down.
fn blocks(gray: &Gray, grain: &Gray) -> (Vec<f32>, Vec<f32>, usize, usize) {
    let (rows, cols) = (gray.h / BLOCK, gray.w / BLOCK);
    let (mut noise, mut tone) = (vec![0.0f32; rows * cols], vec![0.0f32; rows * cols]);
    for by in 0..rows {
        for bx in 0..cols {
            let (mut n, mut t) = (0.0f32, 0.0f32);
            for y in by * BLOCK..(by + 1) * BLOCK {
                for x in bx * BLOCK..(bx + 1) * BLOCK {
                    n += grain.at(x, y);
                    t += gray.at(x, y);
                }
            }
            (noise[by * cols + bx], tone[by * cols + bx]) = (n / (BLOCK * BLOCK) as f32, t / (BLOCK * BLOCK) as f32);
        }
    }
    (noise, tone, rows, cols)
}

/// How grainy a panel is: the grain of its middle block, among those neither pure white nor pure black. A
/// photograph has grain all over; a chart or a drawing is flat but for its lines. None for a panel too small to say.
pub fn graininess(gray: &Gray) -> Option<f32> {
    if gray.w.min(gray.h) < 3 * BLOCK { return None }
    let grain = roughness(gray);
    let (noise, tone, _, _) = blocks(gray, &grain);
    let mut valid: Vec<f32> = noise.iter().zip(&tone).filter(|(_, tone)| **tone > SATURATED.0 && **tone < SATURATED.1).map(|(noise, _)| *noise).collect();
    if valid.len() < 9 { return None }
    Some(median(&mut valid))
}

/// Every block of a panel: its grain and its tone. For whoever wants to see what `graininess` goes by.
pub fn block_stats(gray: &Gray) -> Vec<(f32, f32)> {
    if gray.w < BLOCK || gray.h < BLOCK { return vec![] }
    let (noise, tone, _, _) = blocks(gray, &roughness(gray));
    noise.into_iter().zip(tone).collect()
}

/// How far each pixel is from the picture slightly blurred.
fn roughness(gray: &Gray) -> Gray {
    let mut grain = gray.grain();
    for value in grain.px.iter_mut() { *value = value.abs() }
    grain
}

/// Whether a panel can be read for traces: large enough, and its ground not pure white or black (see the head
/// of this file).
pub fn readable(gray: &Gray) -> bool {
    if gray.w.min(gray.h) < MIN_SIDE { return false }
    let (rows, cols) = (gray.h / BLOCK, gray.w / BLOCK);
    let mut clipped = 0;
    for by in 0..rows {
        for bx in 0..cols {
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for y in by * BLOCK..(by + 1) * BLOCK {
                for value in &gray.px[y * gray.w + bx * BLOCK..y * gray.w + (bx + 1) * BLOCK] { (low, high) = (low.min(*value), high.max(*value)) }
            }
            if high - low <= 2.0 && (low >= SATURATED.1 || high <= SATURATED.0) { clipped += 1 }
        }
    }
    (clipped as f32) <= CLIPPED * (rows * cols) as f32
}

/// The traces of one panel, in its own pixels (the strongest of its three colours); none of one that cannot be read.
pub fn inspect(gray: &Gray) -> Vec<Trace> {
    if !readable(gray) { return vec![] }
    let grain = roughness(gray);
    let mut found = vec![];
    found.extend(seam(gray, &grain, true));
    found.extend(seam(&gray.turned(), &grain.turned(), false));
    found.extend(smoothed(gray, &grain));
    found
}

/// A straight line across the whole panel where the ground's level or its grain changes: lanes put side by side
/// (`upright`), or one strip over another (the panel is handed in turned).
///
/// A seam is a step, not an edge: on either side the whole column shifts, bright ground and dark bands alike,
/// where a band's edge moves only the dark quarter of its rows. So the 25th and the 75th percentile of each
/// column must both step, and stay stepped further out; and no window may touch a saturated pixel, since a
/// scanner's white margin or a black field is a step too, of the wrong kind.
fn seam(g: &Gray, grain: &Gray, upright: bool) -> Option<Trace> {
    let (height, width, w) = (g.h, g.w, WINDOW);
    if width < 8 * w { return None }
    let (lo, hi) = (3 * w, width - 3 * w);
    // The mean of `line` over the columns from `a` to `b` beside each candidate line.
    let mean = |line: &[f32], a: isize, b: isize| -> Vec<f32> {
        let mut sums = vec![0.0f64; line.len() + 1];
        for (n, value) in line.iter().enumerate() { sums[n + 1] = sums[n] + *value as f64 }
        (lo..hi).map(|c| ((sums[(c as isize + b) as usize] - sums[(c as isize + a) as usize]) / (b - a) as f64) as f32).collect()
    };
    let w = w as isize;
    let mut column = vec![0.0f32; height];
    let mut saturated = vec![0.0f32; width];
    let (mut dark, mut bright) = (vec![0.0f32; width], vec![0.0f32; width]);
    for x in 0..width {
        for (y, value) in column.iter_mut().enumerate() { *value = g.at(x, y) }
        saturated[x] = column.iter().filter(|v| **v <= SATURATED.0 || **v >= SATURATED.1).count() as f32 / height as f32;
        column.sort_by(f32::total_cmp);
        (dark[x], bright[x]) = (quantile(&column, 0.25), quantile(&column, 0.75));
    }
    let touched: Vec<bool> = mean(&saturated, -3 * w, 3 * w).iter().map(|share| *share > 0.0).collect();
    let steps: Vec<(Vec<f32>, Vec<f32>)> = [&dark, &bright].iter().map(|profile| {
        let near: Vec<f32> = mean(profile, 0, w).iter().zip(mean(profile, -w, 0)).map(|(right, left)| right - left).collect();
        let far: Vec<f32> = mean(profile, w, 3 * w).iter().zip(mean(profile, -3 * w, -w)).map(|(right, left)| right - left).collect();
        (near, far)
    }).collect();
    let middle = median(&mut steps[0].0.clone());
    let threshold = LEVEL_STEP.max(4.0 * median(&mut steps[0].0.iter().map(|v| (v - middle).abs()).collect::<Vec<_>>()));
    let count = hi - lo;
    let level: Vec<bool> = (0..count).map(|n| !touched[n] && (steps.iter().all(|(near, far)| near[n] > threshold && far[n] > threshold / 2.0) || steps.iter().all(|(near, far)| near[n] < -threshold && far[n] < -threshold / 2.0))).collect();
    let jump: Vec<f32> = (0..count).map(|n| (steps[0].0[n] + steps[1].0[n]) / 2.0).collect();
    // Grain: each quarter of the rows gives the columns' middle grain; three quarters must agree.
    let mut votes = vec![0usize; count];
    let quarter = |part: usize| -> (usize, usize) {
        let (each, more) = (height / 4, height % 4);
        let from = part * each + part.min(more);
        (from, from + each + usize::from(part < more))
    };
    for part in 0..4 {
        let (from, until) = quarter(part);
        if until <= from { continue }
        let mut noise = vec![0.0f32; width];
        let mut rows = vec![0.0f32; until - from];
        for (x, value) in noise.iter_mut().enumerate() {
            for y in from..until { rows[y - from] = grain.at(x, y) }
            *value = median(&mut rows);
        }
        let sides = [(mean(&noise, -w, 0), mean(&noise, 0, w)), (mean(&noise, -3 * w, -w), mean(&noise, w, 3 * w))];
        for n in 0..count {
            let ratio = |(left, right): &(Vec<f32>, Vec<f32>)| if left[n].min(right[n]) >= 0.8 { right[n] / left[n] } else { 1.0 };
            let (near, far) = (ratio(&sides[0]), ratio(&sides[1]));
            let (coarser, finer) = (near >= NOISE_RATIO && far >= NOISE_RATIO, near <= 1.0 / NOISE_RATIO && far <= 1.0 / NOISE_RATIO);
            if (coarser || finer) && !touched[n] { votes[n] += 1 }
        }
    }
    let grainy: Vec<bool> = votes.iter().map(|votes| *votes >= 3).collect();
    let weight = |n: usize| if level[n] { jump[n].abs() / threshold } else { 0.0 } + if grainy[n] { 1.0 } else { 0.0 };
    let best = (0..count).filter(|n| level[*n] || grainy[*n]).max_by(|a, b| weight(*a).total_cmp(&weight(*b)).then(b.cmp(a)))?;
    let c = (best + lo) as f32;
    let mut how = vec![];
    if level[best] {
        let (after, before) = if upright { ("右侧", "左侧") } else { ("下方", "上方") };
        how.push(format!("{after}整体比{before}{}约 {:.0} 个灰度级", if jump[best] > 0.0 { "亮" } else { "暗" }, jump[best].abs()));
    }
    if grainy[best] { how.push("两侧噪点粗细不同".to_string()) }
    let long = height as f32 - 1.0;
    let (place, outline) = if upright { (format!("x≈{c:.0}"), vec![[c - 2.0, 0.0], [c + 2.0, 0.0], [c + 2.0, long], [c - 2.0, long]]) } else { (format!("y≈{c:.0}"), vec![[0.0, c - 2.0], [long, c - 2.0], [long, c + 2.0], [0.0, c + 2.0]]) };
    Some(Trace { what: "seam", outline, detail: format!("{}拼接缝（{place}）：{}。泳道来自不同的膜或曝光时会留下这样的直线；已声明的拼接要在图注里写明。", if upright { "竖直" } else { "水平" }, how.join("，")) })
}

/// A patch whose grain is a fraction of the panel's: healed over, blurred, or filled flat.
fn smoothed(gray: &Gray, grain: &Gray) -> Option<Trace> {
    let (noise, tone, rows, cols) = blocks(gray, grain);
    if rows < 3 || cols < 3 { return None }
    let valid: Vec<bool> = tone.iter().map(|tone| *tone > SATURATED.0 && *tone < SATURATED.1).collect();
    let mut among: Vec<f32> = noise.iter().zip(&valid).filter(|(_, valid)| **valid).map(|(noise, _)| *noise).collect();
    if among.len() < 9 { return None }
    let typical = median(&mut among);
    // No grain anywhere: a drawing, or a panel clipped already.
    if typical < GRAIN { return None }
    let smooth: Vec<bool> = noise.iter().zip(&valid).map(|(noise, valid)| *valid && *noise < SMOOTH * typical).collect();
    let (labels, sizes) = groups(&smooth, cols, rows);
    let (pick, size) = sizes.iter().enumerate().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0))).map(|(n, size)| (n as u32 + 1, *size))?;
    if size < MIN_SMOOTH_BLOCKS || ((size * BLOCK * BLOCK) as f32) < MIN_SMOOTH_AREA * (gray.w * gray.h) as f32 { return None }
    let (mut left, mut top, mut right, mut bottom, mut sum) = (cols, rows, 0, 0, 0.0f32);
    for at in (0..rows * cols).filter(|at| labels[*at] == pick) {
        (left, top, right, bottom) = (left.min(at % cols), top.min(at / cols), right.max(at % cols + 1), bottom.max(at / cols + 1));
        sum += noise[at];
    }
    let (left, top, right, bottom) = ((left * BLOCK) as f32, (top * BLOCK) as f32, (right * BLOCK) as f32, (bottom * BLOCK) as f32);
    Some(Trace {
        what: "smoothed",
        outline: vec![[left, top], [right, top], [right, bottom], [left, bottom]],
        detail: format!("框内一块区域（约 {:.0}% 的子图）噪点只有周围的 {:.0}%，像被抹平或用修复工具填过；条带被擦除、背景被清理都会留下这样的平滑区。", (size * BLOCK * BLOCK) as f32 / (gray.w * gray.h) as f32 * 100.0, sum / size as f32 / typical * 100.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up blot: a grainy ground of `tone`, with dark bands in it, each well under a quarter of a row or a column.
    fn blot(w: usize, h: usize, tone: f32, grain: f32, seed: u64) -> Gray {
        let mut state = seed | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f32 / (1u64 << 53) as f32 - 0.5
        };
        let mut gray = Gray { w, h, px: vec![0.0; w * h] };
        for y in 0..h {
            for x in 0..w {
                let band = if (y % 60) > 24 && (y % 60) < 34 && (x % 50) > 8 && (x % 50) < 19 { -90.0 } else { 0.0 };
                gray.px[y * w + x] = (tone + band + next() * grain).clamp(0.0, 255.0);
            }
        }
        gray
    }

    #[test]
    fn a_plain_blot_has_no_trace() {
        let gray = blot(240, 180, 180.0, 24.0, 3);
        assert_eq!(inspect(&gray), vec![]);
        assert!(graininess(&gray).unwrap() > GRAIN);
        // A drawing: flat, with lines.
        let mut drawn = Gray { w: 240, h: 180, px: vec![250.0; 240 * 180] };
        for x in 20..220 { drawn.px[90 * 240 + x] = 0.0 }
        assert!(graininess(&drawn).unwrap() < GRAIN);
        assert_eq!(inspect(&blot(40, 40, 180.0, 24.0, 3)), vec![]);
    }

    #[test]
    fn lanes_of_two_exposures_leave_a_seam() {
        let (left, right) = (blot(240, 180, 150.0, 24.0, 5), blot(240, 180, 190.0, 24.0, 9));
        let mut gray = left.clone();
        for y in 0..180 { for x in 130..240 { gray.px[y * 240 + x] = right.px[y * 240 + x] } }
        let found = inspect(&gray);
        let seam = found.iter().find(|trace| trace.what == "seam").expect("a seam");
        assert!(seam.detail.starts_with("竖直拼接缝") && seam.detail.contains("右侧整体比左侧亮约 4"), "{}", seam.detail);
        assert!((seam.outline[0][0] + 2.0 - 130.0).abs() <= 3.0, "{:?}", seam.outline);
        // One strip over another reads as a level seam.
        let found = inspect(&gray.turned());
        assert!(found.iter().any(|trace| trace.what == "seam" && trace.detail.starts_with("水平拼接缝") && trace.detail.contains("下方整体比上方亮")), "{found:?}");
        // Finer grain on one side, at the same level.
        let fine = blot(240, 180, 150.0, 6.0, 11);
        let mut gray = left;
        for y in 0..180 { for x in 0..110 { gray.px[y * 240 + x] = fine.px[y * 240 + x] } }
        let found = inspect(&gray);
        assert!(found.iter().any(|trace| trace.what == "seam" && trace.detail.contains("两侧噪点粗细不同")), "{found:?}");
    }

    #[test]
    fn a_patch_filled_flat_is_said_and_a_clipped_ground_is_not_read() {
        let mut gray = blot(240, 180, 170.0, 24.0, 7);
        for y in 60..120 { for x in 48..132 { gray.px[y * 240 + x] = 170.0 } }
        let found = inspect(&gray);
        let patch = found.iter().find(|trace| trace.what == "smoothed").expect("a smoothed patch");
        assert!(patch.outline[0][0] >= 36.0 && patch.outline[0][0] <= 60.0 && patch.outline[2][1] >= 108.0 && patch.outline[2][1] <= 132.0, "{:?}", patch.outline);
        assert!(patch.detail.contains("噪点只有周围的"));
        // Half of it pure white: its ground is gone, and it is not read.
        let mut white = blot(240, 180, 170.0, 24.0, 8);
        for y in 0..180 { for x in 0..120 { white.px[y * 240 + x] = 255.0 } }
        assert!(!readable(&white) && inspect(&white).is_empty() && readable(&gray));
        // A narrow white margin leaves it readable, and is no seam: the windows that touch it do not count.
        let mut margin = blot(240, 180, 170.0, 24.0, 8);
        for y in 0..180 { for x in 0..18 { margin.px[y * 240 + x] = 255.0 } }
        assert!(readable(&margin) && !inspect(&margin).iter().any(|trace| trace.what == "seam"));
    }
}
