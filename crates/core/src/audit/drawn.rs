//! Whether a picture was drawn or printed rather than taken: a chart, a heat map, a map of cells, a drawing, words on a
//! coloured ground. Such pictures are no panels to compare: two charts made by one program agree in all it draws, and in 39
//! papers (December 2026) they were half of the panels compared and most of the leads.
//!
//! What was drawn has tones that stay the same to the pixel and edges that are over in one; what was taken has grain and
//! edges that take a few. Saving as a JPEG blurs both, so there are several signs, and each is asked only where photographs do
//! not show it: in colour for one, since blots are gray and as flat and hard as a chart when their ground was pushed to
//! white; and nothing is said of a dark picture, as fluorescence on black is even too.
//!
//! How the bounds were found: the 2951 panels that were compared in 55 papers were looked at one by one and are 1391
//! photographs, 1513 that are not, and 47 that are neither (models of proteins, pictures of machines). These signs tell
//! 1282 of the 1513 and take 5 photographs with them: two plants cut out on white, and three strips of a blot with little on
//! them but what is written below. What they do not tell are heat maps of blurred or tiny cells and drawings in soft colours.
//! Of 330 leads in the 39 papers 162 are left, all those about two photographs among them, and of the 50 pairs named in the notices
//! of 16 others the same 34 are found.
//! A photograph taken for a drawing is one that is not compared until the person ticks it, so a bound is moved only with both
//! counted again.

use super::gray::{quantile, Gray, Tones};
use super::reuse::inner;

/// A pixel is not paper when it is darker than this, and is coloured when its colours are this far apart.
const PAPER: f32 = 240.0;
const COLOURED: f32 = 30.0;

/// What is asked of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signs {
    /// Of what is not paper, the share that is coloured; and of everything, the share that is, and that is strongly.
    pub coloured: f32,
    pub colour: f32,
    pub vivid: f32,
    /// The middle tone, and the share of white paper.
    pub median: f32,
    pub white: f32,
    /// The share of the blocks of four pixels a side that are of one tone to the pixel, black aside; and of those that are
    /// neither white nor black the share that is (a fill), and that has a little spread, which is grain.
    pub even: f32,
    pub fills: f32,
    pub grain: f32,
    /// Of all the places where the tone changes, the share where it jumps: by much, and by less.
    pub sharp: f32,
    pub hard: f32,
    /// The share of the picture's rim that is white.
    pub rim: f32,
    /// The share of its rows, or of its columns, that are of one tone from end to end.
    pub bars: f32,
    /// The share of its edges that stand in the 15% of its rows, or of its columns, that have the most.
    pub gathered: f32,
    /// Of its strong edges, the share with a level tone on both sides.
    pub steps: f32,
    /// Of its ink, the share with ink all around it.
    pub thick: f32,
}

/// The share of `n` in `of`.
fn share(n: usize, of: usize) -> f32 {
    n as f32 / of.max(1) as f32
}

/// The share of the rows of a picture, its margins aside, that are of one tone from end to end.
fn one_toned(gray: &Gray) -> f32 {
    const ONE: f32 = 4.0;
    let (across, down) = ((gray.w / 10).max(1), (gray.h / 10).max(1));
    if gray.w <= 20 || gray.h <= 20 { return 0.0 }
    let even = (down..gray.h - down).filter(|y| {
        let mut row = gray.row(*y)[across..gray.w - across].to_vec();
        row.sort_by(f32::total_cmp);
        quantile(&row, 0.9) - quantile(&row, 0.1) <= ONE
    }).count();
    share(even, gray.h - 2 * down)
}

/// The share of the edges of a picture between its rows that stand in the 15% of the rows that have the most.
fn gathered(gray: &Gray) -> f32 {
    const EDGE: f32 = 20.0;
    const FEW: usize = 20;
    let mut edges: Vec<usize> = (2..gray.h).map(|y| gray.row(y).iter().zip(gray.row(y - 2)).filter(|(a, b)| (*a - *b).abs() > EDGE).count()).collect();
    let all: usize = edges.iter().sum();
    if all < FEW { return 0.0 }
    edges.sort_by(|a, b| b.cmp(a));
    share(edges.iter().take((edges.len() * 3 / 20).max(1)).sum(), all)
}

/// The strong edges along the rows of a picture: those with a level tone on both sides, a pixel away from the edge, and all.
fn steps(gray: &Gray) -> (usize, usize) {
    const STRONG: f32 = 40.0;
    const LEVEL: f32 = 3.0;
    let (mut level, mut all) = (0, 0);
    for y in 0..gray.h {
        for around in gray.row(y).windows(10).filter(|around| (around[5] - around[4]).abs() > STRONG) {
            all += 1;
            level += usize::from((around[2] - around[0]).abs() <= LEVEL && (around[9] - around[7]).abs() <= LEVEL);
        }
    }
    (level, all)
}

impl Signs {
    pub fn of(tones: &Tones) -> Signs {
        const BLOCK: usize = 4;
        const BLACK: f32 = 12.0;
        const VIVID: f32 = 100.0;
        const GRAIN: f32 = 25.0;
        const INK: f32 = 30.0;
        let (luma, chroma) = (&tones.luma, &tones.chroma);
        let (w, h) = (luma.w, luma.h);
        if w < 2 * BLOCK || h < 2 * BLOCK { return Signs::default() }
        let mut signs = Signs::default();
        let mut sorted = luma.px.clone();
        sorted.sort_by(f32::total_cmp);
        let dark = luma.px.iter().zip(&chroma.px).filter(|(tone, _)| **tone < PAPER);
        let (inked, coloured) = dark.fold((0, 0), |(all, on), (_, colour)| (all + 1, on + usize::from(*colour > COLOURED)));
        signs.median = quantile(&sorted, 0.5);
        let paper = |at: usize| luma.px[at] >= PAPER - 2.0 && chroma.px[at] < 16.0;
        signs.white = share((0..w * h).filter(|at| paper(*at)).count(), w * h);
        signs.coloured = share(coloured, inked);
        signs.colour = share(chroma.px.iter().filter(|colour| **colour > COLOURED).count(), w * h);
        signs.vivid = share(chroma.px.iter().filter(|colour| **colour > VIVID).count(), w * h);

        let (mut blocks, mut even, mut between, mut fills, mut grain) = (0, 0, 0, 0, 0);
        for top in (0..h + 1 - BLOCK).step_by(BLOCK) {
            for left in (0..w + 1 - BLOCK).step_by(BLOCK) {
                let (mut low, mut high) = (f32::MAX, f32::MIN);
                for y in top..top + BLOCK { for tone in &luma.row(y)[left..left + BLOCK] { (low, high) = (low.min(*tone), high.max(*tone)) } }
                let spread = high - low;
                blocks += 1;
                if high <= BLACK { continue }
                even += usize::from(spread <= 1.0);
                if low >= 235.0 { continue }
                between += 1;
                fills += usize::from(spread <= 1.0);
                grain += usize::from(spread > 2.0 && spread <= GRAIN);
            }
        }
        (signs.even, signs.fills, signs.grain) = (share(even, blocks), share(fills, between), share(grain, between));

        let mut jumps = [0; 4];
        for y in 0..h - 1 {
            let (row, below) = (luma.row(y), luma.row(y + 1));
            for x in 0..w - 1 {
                let jump = (row[x + 1] - row[x]).abs().max((below[x] - row[x]).abs());
                for (count, least) in jumps.iter_mut().zip([2.0, 50.0, 4.0, 30.0]) { *count += usize::from(jump > least) }
            }
        }
        (signs.sharp, signs.hard) = (share(jumps[1], jumps[0]), share(jumps[3], jumps[2]));

        let inset = 3.min(w.min(h) / 4);
        let rim = (0..w).flat_map(|x| [(x, inset), (x, h - 1 - inset)]).chain((0..h).flat_map(|y| [(inset, y), (w - 1 - inset, y)])).filter(|(x, y)| paper(y * w + x)).count();
        signs.rim = share(rim, 2 * (w + h));

        let turned = luma.turned();
        if quantile(&sorted, 0.98) - quantile(&sorted, 0.02) > 30.0 { signs.bars = one_toned(luma).max(one_toned(&turned)) }
        signs.gathered = gathered(luma).max(gathered(&turned));
        let (along, down) = (steps(luma), steps(&turned));
        signs.steps = share(along.0 + down.0, along.1 + down.1);

        // The tone there is most of, five taken together.
        let mut tally = [0usize; 256];
        for tone in &luma.px { tally[(*tone as usize).min(255)] += 1 }
        let usual = (0..256usize).max_by_key(|at| (tally[at.saturating_sub(2)..(at + 3).min(256)].iter().sum::<usize>(), 256 - at)).unwrap_or(0) as f32;
        let ink: Vec<bool> = luma.px.iter().map(|tone| (tone - usual).abs() > INK).collect();
        signs.thick = share(inner(&ink, w, h, 2), ink.iter().filter(|on| **on).count());
        signs
    }

    /// Whether they are those of something drawn.
    pub fn drawn(&self) -> bool {
        const DARK: f32 = 40.0;
        if self.median <= DARK { return false }
        // On white paper, and what stands on it filled with one tone.
        if self.white > 0.45 && self.fills > 0.05 { return true }
        if self.coloured > 0.01 {
            // Flat colours with edges, or fewer of them where there is no grain between.
            return self.even >= 0.25 && self.sharp >= 0.05 || self.even >= 0.12 && self.grain < 0.22
                // Strong colours with edges: an animal on a blue mat has the colour, and no hard edge.
                || self.even > 0.1 && self.vivid > 0.14 && self.sharp > 0.1
                // Standing on white paper all around.
                || self.rim > 0.8
                // A key of colours, or a heat map whose rows are.
                || self.bars > 0.7 && self.colour > 0.1
                // Words, and lines.
                || self.sharp > 0.45
        }
        // All edges hard, and all over it: the edges of a blot are soft, or where its bands are.
        if self.hard > 0.7 && self.gathered < 0.55 { return true }
        // On white paper: thin lines and nothing else, or tones that stay level up to the edge.
        self.white > 0.4 && self.even > 0.2 && (self.thick < 0.05 || self.steps > 0.4)
    }

    /// Whether what is on it are bands: gray, thick and soft at their edges. Then it is a blot however much of its ground was
    /// pushed to white.
    pub fn banded(&self) -> bool {
        self.coloured <= 0.01 && self.thick > 0.3 && self.hard < 0.65 && self.steps < 0.2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random and are the same every time.
    fn noise(x: usize, y: usize) -> f32 {
        let n = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263));
        ((n ^ (n >> 13)).wrapping_mul(1_274_126_177) >> 16) as u8 as f32 / 255.0 - 0.5
    }

    fn picture(w: usize, h: usize, of: impl Fn(usize, usize) -> [f32; 3]) -> Tones {
        Tones::of(w, h, &(0..w * h).flat_map(|at| of(at % w, at / w)).map(|v| v.clamp(0.0, 255.0) as u8).collect::<Vec<u8>>())
    }

    fn gray(v: f32) -> [f32; 3] {
        [v, v, v]
    }

    #[test]
    fn what_was_drawn_is_told_from_what_was_taken() {
        let drawn = |tones: &Tones| Signs::of(tones).drawn();
        // A heat map: cells of one colour each.
        assert!(drawn(&picture(160, 120, |x, y| { let v = noise(x / 16, y / 12); [200.0 + 100.0 * v, 120.0, 200.0 - 100.0 * v] })));
        // Words on a coloured ground, here strokes three pixels wide; a key whose columns are of one colour.
        assert!(drawn(&picture(160, 60, |x, y| if (20..40).contains(&y) && x % 11 < 3 { gray(20.0) } else { [230.0, 120.0, 130.0] })));
        assert!(drawn(&picture(200, 60, |x, _| [40.0 + x as f32, 90.0, 240.0 - x as f32])));
        // Hatched bars on white, saved so that the white is not quite even.
        let bar = |x: usize, y: usize| x % 40 > 12 && y > 30 + (x / 40) * 15;
        assert!(drawn(&picture(200, 160, |x, y| gray(if bar(x, y) && (x + y) % 4 < 2 { 40.0 } else { 252.0 + 6.0 * noise(x, y) }))));
        // Dots of colour on white, with the edges a JPEG leaves.
        assert!(drawn(&picture(200, 160, |x, y| { let (dx, dy) = (x as f32 % 25.0 - 12.0, y as f32 % 25.0 - 12.0); let on = (6.0 - dx.hypot(dy)).clamp(0.0, 1.0); [255.0 - 60.0 * on, 255.0 - 160.0 * on, 255.0 - 180.0 * on] })));

        // A stained section and the same in gray; bands on a gray strip; cells in two colours on black.
        let tissue = |x: usize, y: usize| 170.0 + 50.0 * ((x as f32 * 0.21).sin() * (y as f32 * 0.17).cos()) + 24.0 * noise(x, y);
        assert!(!drawn(&picture(200, 160, |x, y| { let v = tissue(x, y); [v + 20.0, v * 0.7, v * 0.9] })));
        assert!(!drawn(&picture(200, 160, |x, y| gray(tissue(x, y)))));
        let band = |x: usize, y: usize| { let (dx, dy) = ((x % 50) as f32 - 25.0, y as f32 - 20.0); (-(dx / 16.0).powi(4) - (dy / 7.0).powi(4)).exp() };
        assert!(!drawn(&picture(200, 40, |x, y| gray(205.0 - 170.0 * band(x, y) + 8.0 * noise(x, y)))));
        assert!(!drawn(&picture(200, 160, |x, y| { let (dx, dy) = (x as f32 % 40.0 - 20.0, y as f32 % 40.0 - 20.0); if dx.hypot(dy) < 8.0 { [0.0, 180.0, 20.0] } else { gray(0.0) } })));

        // Bands whose ground was pushed to white, even to the pixel, are bands still; bars of the same size are not.
        let pushed = Signs::of(&picture(200, 70, |x, y| gray(if y < 40 { 255.0 - 225.0 * band(x, y) } else { 255.0 })));
        assert!(pushed.banded() && !pushed.drawn(), "{pushed:?}");
        assert!(!Signs::of(&picture(200, 70, |x, y| gray(if x % 50 > 9 && (13..27).contains(&y) { 30.0 } else { 255.0 }))).banded());
        // Something laid on a mat of one strong colour and photographed.
        assert!(!drawn(&picture(120, 140, |x, y| { let on = (12.0 - (x as f32 - 60.0).hypot((y as f32 - 70.0) * 0.6)).clamp(0.0, 6.0) / 6.0; let v = 8.0 * noise(x / 3, y / 3); [10.0 + 140.0 * on + v, 100.0 + v, 190.0 - 90.0 * on + v] })));
        // Too small to say anything of.
        assert!(!drawn(&picture(6, 6, |_, _| gray(255.0))));
    }
}
