//! Whether one picture shows up in another, or twice in itself: the image half of 核查's comparing.
//!
//! Two panels are held against each other by their points (`sift`): each point of one finds its nearest in the
//! other, the pairs that are clearly nearest are kept, and a placing of one panel on the other is looked for that
//! most of them agree on (`fit`): resized, turned and shifted, or, when that explains half again as many pairs,
//! each axis resized by itself (a blot squeezed into its lane). Points agreeing is not yet pixels agreeing: one
//! panel is then laid on the other by that placing and the pixels compared (`verify`), over the whole of what
//! overlaps or, when that does not hold, around the matched points only (lanes pasted into another blot). The
//! second panel is tried as it is, mirrored, inverted and both.
//!
//! A panel too small to have points of its own is read again out of its file, finer (`seen_finer`); one that is words and
//! not a picture is no find (`printed`, `lettered`).
//! Two strips, which have hardly a point between them, are laid on each other whole (`strips`).
//!
//! Inside one panel repeats are ordinary (lanes, wells, leaves), so a copy there (`within`) is asked more of:
//! the two places apart, and the grain agreeing as well as the picture.
//!
//! The method and its numbers are the reference's (`research-integrity-audit`, `ria/detect/images.py`), which had
//! them from one paper's 85 photo, blot and plate panels: none of its 3,570 real pairs passed, 40 of 46 doctored
//! copies did. What differs: the points are this crate's own SIFT and not OpenCV's, and the views are described
//! by reordering one description (`sift::viewed`) instead of being found four times.

use super::gray::{median, quantile, Gray};
use super::sift::{self, Features, DIMS, VIEWS};
use super::strips::{self, Strip};
use serde::{Deserialize, Serialize};

/// A pair of points counts when its nearest is this much nearer than its second nearest (Lowe's test).
const RATIO: f32 = 0.75;
/// Pairs that must agree on one placing: real look-alike panels topped out at 11, and those failed on their pixels.
pub const MIN_INLIERS: usize = 10;
/// The pixels of one panel laid on the other must agree this far, not only the points.
pub const MIN_PIXEL: f32 = 0.8;
/// A shared frame line or a patch of empty ground is not a picture used twice.
const MIN_COVER: f32 = 0.02;
/// Two units are asked to be one picture, so the points that agree lie over so much of one of them. A small place in a unit is
/// found in its panel as well; enlarged as a unit is, every scale bar and every letter in a corner agrees.
const UNIT_COVER: f32 = 0.25;
/// Grain that still lines up: the same exposure, not a second photograph of the same thing.
pub const SAME_CAPTURE: f32 = 0.5;
/// A panel is compared at a size between these: thumbnails and thin strips are enlarged so points are found.
const MIN_SIDE: f32 = 320.0;
const MAX_SIDE: f32 = 2048.0;
/// A blot squeezed into its lane is stretched up to this much along one axis; more is a bad fit.
const MAX_STRETCH: f32 = 2.0;
const MOST_POINTS: usize = 2000;
/// A panel with fewer points than this has too few to be told by, and is read finer where its file holds more of it; and how
/// many are taken then. The strips of a spot assay had three to four hundred, small micrographs five and more.
const FEW_POINTS: usize = 450;
const MOST_FINER: usize = 800;
/// How far, in pixels, a point may land from where a placing puts it.
const REACH: f32 = 3.0;
/// Too small to be a panel: a letter, an arrow, a journal's mark.
pub const MIN_PANEL_SIDE: usize = 16;
pub const MIN_PANEL_AREA: usize = 64 * 64;
/// Within one panel: closer than this share of its short side is one structure, not two places.
const MIN_SHIFT: f32 = 0.08;
const ROUNDS: usize = 3;
/// The least a copy inside one panel covers, in the panel's own pixels: a band.
const MIN_COPY_AREA: f32 = 16.0 * 16.0;
/// Resized pixels of the panels whose points are being found at once: what that takes in memory is some forty
/// times this many bytes.
const AT_ONCE: usize = 4_000_000;

/// Whether a picture is worth keeping as a panel: as large as a small one, or a strip as long as one (a row of a spot
/// assay, a blot cut to its band).
pub fn big_enough(w: usize, h: usize) -> bool {
    w.min(h) >= MIN_PANEL_SIDE && (w * h >= MIN_PANEL_AREA || w.max(h) >= 64 && w * h >= super::panels::MIN_TILE_AREA)
}

/// A placing of one picture on another: `[a, b, tx, c, d, ty]` takes (x, y) to (a x + b y + tx, c x + d y + ty).
pub type Map = [f32; 6];

fn apply(map: &Map, [x, y]: [f32; 2]) -> [f32; 2] {
    [map[0] * x + map[1] * y + map[2], map[3] * x + map[4] * y + map[5]]
}

fn det(map: &Map) -> f32 {
    map[0] * map[4] - map[1] * map[3]
}

fn inverse(map: &Map) -> Option<Map> {
    let det = det(map);
    if det.abs() < 1e-12 { return None }
    let (a, b, c, d) = (map[4] / det, -map[1] / det, -map[3] / det, map[0] / det);
    Some([a, b, -(a * map[2] + b * map[5]), c, d, -(c * map[2] + d * map[5])])
}

/// How much a placing resizes along its two axes, the more first.
fn axes(map: &Map) -> (f32, f32) {
    let (a, b, c, d) = (map[0] as f64, map[1] as f64, map[3] as f64, map[4] as f64);
    let (sum, diff) = (a * a + b * b + c * c + d * d, ((a * a + b * b - c * c - d * d).powi(2) + 4.0 * (a * c + b * d).powi(2)).sqrt());
    ((((sum + diff) / 2.0).max(0.0)).sqrt() as f32, (((sum - diff) / 2.0).max(0.0)).sqrt() as f32)
}

/// The corners of the smallest outline without a dent that holds every point.
fn hull(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup();
    if sorted.len() < 3 { return sorted }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut out: Vec<[f32; 2]> = vec![];
    for pass in 0..2 {
        let start = out.len();
        let walk: Box<dyn Iterator<Item = &[f32; 2]>> = if pass == 0 { Box::new(sorted.iter()) } else { Box::new(sorted.iter().rev()) };
        for point in walk {
            while out.len() >= start + 2 && cross(out[out.len() - 2], out[out.len() - 1], *point) <= 0.0 { out.pop(); }
            out.push(*point);
        }
        out.pop();
    }
    out
}

/// An outline's area, with the sign of the way its corners go round.
fn signed_area(outline: &[[f32; 2]]) -> f32 {
    let mut sum = 0.0f64;
    for (n, a) in outline.iter().enumerate() {
        let b = outline[(n + 1) % outline.len()];
        sum += a[0] as f64 * b[1] as f64 - b[0] as f64 * a[1] as f64;
    }
    (sum / 2.0) as f32
}

pub fn area(outline: &[[f32; 2]]) -> f32 {
    if outline.len() < 3 { 0.0 } else { signed_area(outline).abs() }
}

/// What two outlines without dents share.
fn shared(subject: &[[f32; 2]], clip: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if subject.len() < 3 || clip.len() < 3 { return vec![] }
    let mut clip = clip.to_vec();
    if signed_area(&clip) < 0.0 { clip.reverse() }
    let mut out = subject.to_vec();
    for n in 0..clip.len() {
        let (a, b) = (clip[n], clip[(n + 1) % clip.len()]);
        let side = |p: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let input = std::mem::take(&mut out);
        for (m, point) in input.iter().enumerate() {
            let before = input[(m + input.len() - 1) % input.len()];
            let (now, was) = (side(*point), side(before));
            if (now >= 0.0) != (was >= 0.0) {
                let share = was / (was - now);
                out.push([before[0] + (point[0] - before[0]) * share, before[1] + (point[1] - before[1]) * share]);
            }
            if now >= 0.0 { out.push(*point) }
        }
        if out.is_empty() { break }
    }
    out
}

/// Whether a point lies in an outline without a dent.
fn holds(outline: &[[f32; 2]], [x, y]: [f32; 2]) -> bool {
    let (mut plus, mut minus) = (false, false);
    for (n, a) in outline.iter().enumerate() {
        let b = outline[(n + 1) % outline.len()];
        let side = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        if side > 0.0 { plus = true } else if side < 0.0 { minus = true }
    }
    !(plus && minus)
}

/// A panel made ready to be compared: at the size it is compared at, its contrast stretched to the full range (so
/// a change of exposure reads the same), with its points.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub gray: Gray,
    /// How much larger than the panel's own pixels.
    pub factor: f32,
    pub found: Features,
    /// The same as a strip, when it is one.
    pub strip: Option<Strip>,
    /// It is a unit of a panel (`panels::units`).
    pub unit: bool,
}

/// Make a panel ready. `gray` is the panel in its own pixels, the strongest of its three colours.
pub fn seen(gray: &Gray) -> Seen {
    seen_finer(gray, None)
}

/// The same, `finer` being the same panel with more pixels, where there is one. A strip of a spot assay is enlarged four
/// times to be compared, and has few points in what that makes of it: they are then taken of what its file holds. One that
/// has enough keeps its own: the strongest points of a finer picture are its finest grain, which two channels of a field,
/// or two copies each compressed by itself, do not share. For the same reason the picture that is laid on another stays the
/// one made of the panel's own pixels. The size is the same either way, so places are told as before.
fn seen_finer(gray: &Gray, finer: Option<&Gray>) -> Seen {
    if gray.w == 0 || gray.h == 0 { return Seen::default() }
    let factor = enlarged(gray.w, gray.h);
    let (w, h) = (((gray.w as f32 * factor).round() as usize).max(1), ((gray.h as f32 * factor).round() as usize).max(1));
    let sized = |from: &Gray| (if (from.w, from.h) == (w, h) { from.clone() } else { from.resized(w, h) }).stretched();
    let own = sized(gray);
    let mut found = sift::features(&own, MOST_POINTS);
    if let Some(finer) = finer.filter(|finer| found.len() < FEW_POINTS && finer.w > gray.w && finer.h > gray.h) {
        let more = sift::features(&sized(finer), MOST_FINER);
        if more.len() > found.len() { found = more }
    }
    Seen { strip: strips::strip(gray, finer), gray: own, factor, found, unit: false }
}

/// How much larger than its own pixels a panel of this size is compared.
pub fn enlarged(w: usize, h: usize) -> f32 {
    let (short, long) = (w.min(h).max(1) as f32, w.max(h).max(1) as f32);
    (MIN_SIDE / short).max(1.0).min(MAX_SIDE / long)
}

/// How one panel shows up in another, or twice in itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Match {
    /// The pairs of points that agree on the placing.
    pub inliers: usize,
    /// The shared content's size in the second panel over its size in the first, in their own pixels.
    pub scale: f32,
    /// Degrees, 0 to 359.
    pub rotation: u32,
    /// The longer axis's resizing over the shorter's.
    pub stretch: f32,
    pub mirrored: bool,
    pub inverted: bool,
    /// Only the outlined regions agree, not all of what overlaps.
    pub partial: bool,
    /// The share of each panel the shared region covers.
    pub cover_1: f32,
    pub cover_2: f32,
    /// How far the pixels agree, and what is left of them after a slight blur (grain).
    pub pixel: f32,
    pub noise: f32,
    /// The shared region in each panel's own pixels.
    pub outline_1: Vec<[f32; 2]>,
    pub outline_2: Vec<[f32; 2]>,
    /// Both regions are in one panel.
    pub within: bool,
    /// Two strips laid on each other whole (`strips`): told by that, by no points and
    /// no grain.
    pub strip: bool,
}

impl Match {
    /// What finds are put in order by: the points that agree, and for strips, which are told by none, as many as make one sure.
    pub fn sure(&self) -> usize {
        const STRIPS: usize = 100;
        if self.strip { STRIPS } else { self.inliers }
    }

    /// What was found, in a sentence: where the two agree, what was done to one of them, and whether the grain agrees.
    pub fn how(&self, first: &str, second: &str) -> String {
        let percent = |share: f32| format!("{:.0}%", share * 100.0);
        if self.within { return format!("同一子图内两处相同（各占子图的 {}、{}）；噪点也一致", percent(self.cover_1), percent(self.cover_2)) }
        let place = if self.partial {
            format!("只有框出的区域相同（占{first}的 {}、{second}的 {}）", percent(self.cover_1), percent(self.cover_2))
        } else if self.cover_1.min(self.cover_2) >= 0.8 {
            "整幅重复".to_string()
        } else if self.cover_2 >= 0.8 {
            format!("{second}是{first}的局部（占{first}的 {}）", percent(self.cover_1))
        } else if self.cover_1 >= 0.8 {
            format!("{first}是{second}的局部（占{second}的 {}）", percent(self.cover_2))
        } else {
            format!("部分重叠（占{first}的 {}、{second}的 {}）", percent(self.cover_1), percent(self.cover_2))
        };
        let mut changes = vec![];
        if (self.scale - 1.0).abs() > 0.05 { changes.push(format!("缩放 {:.2} 倍", self.scale)) }
        if self.rotation.min(360 - self.rotation) > 2 { changes.push(format!("旋转 {}°", self.rotation)) }
        if self.stretch > 1.05 { changes.push(format!("单向拉伸 {:.2} 倍", self.stretch)) }
        if self.mirrored { changes.push("镜像".to_string()) }
        if self.inverted { changes.push("反相".to_string()) }
        let mut words = place;
        if !changes.is_empty() { words.push_str(&format!("；{}", changes.join("、"))) }
        if self.strip { words.push_str("；整条对齐后条带的边缘也吻合") }
        else if self.noise >= SAME_CAPTURE { words.push_str("；噪点也一致（同一次拍摄）") }
        words
    }
}

/// For each description of `a`, its nearest in `b` and how far the nearest and the second nearest are, squared.
/// `own` is set when both are the same list: a point is not its own neighbour.
///
/// Every one is held against every other, and how far apart they are is worked out from their lengths and their
/// product (`sift::product`): the lengths are needed once for each, which leaves one product to a pair. It is the
/// same whole number the squared differences sum to, so nothing is found or missed for it.
///
/// The others are gone through in blocks, all of `a` against one before the next: two thousand descriptions are a quarter of a
/// megabyte, which read from end to end for each one of `a` comes out of the slower memory every time. That is a third less on
/// eight threads (December 2026, Apple M6: 6.6 ms to 4.6 for two thousand against two thousand), and the same to the last digit.
fn nearest(a: &[u8], b: &[u8], own: bool) -> Vec<(usize, u32, u32)> {
    const BLOCK: usize = 128;
    let long = |of: &[[u8; DIMS]]| -> Vec<u32> { of.iter().map(|desc| sift::product(desc, desc)).collect() };
    let (a, b) = (a.as_chunks::<DIMS>().0, b.as_chunks::<DIMS>().0);
    let (lengths, other_lengths) = (long(a), long(b));
    let mut near = vec![(0, u32::MAX, u32::MAX); a.len()];
    for (block, (others, other_lengths)) in b.chunks(BLOCK).zip(other_lengths.chunks(BLOCK)).enumerate() {
        for (n, ((desc, length), near)) in a.iter().zip(&lengths).zip(near.iter_mut()).enumerate() {
            let (mut at, mut first, mut second) = *near;
            for (m, (other, other_length)) in others.iter().zip(other_lengths).enumerate() {
                let m = block * BLOCK + m;
                if own && m == n { continue }
                // The lengths first: their sum is never less than twice the product.
                let far = length + other_length - 2 * sift::product(desc, other);
                if far < first { (at, first, second) = (m, far, first) } else if far < second { second = far }
            }
            *near = (at, first, second);
        }
    }
    near
}

/// The pairs whose nearest is clearly nearer than the second: (place in `a`, place in `b`).
fn pairs(near: &[(usize, u32, u32)]) -> Vec<(usize, usize)> {
    near.iter().enumerate().filter(|(_, (_, first, second))| *second != u32::MAX && (*first as f64).sqrt() < RATIO as f64 * (*second as f64).sqrt()).map(|(n, (m, _, _))| (n, *m)).collect()
}

/// The placing, resized alike both ways, turned and shifted, that takes the picked `from` nearest to their `to`.
fn alike(from: &[[f32; 2]], to: &[[f32; 2]], picked: &[usize]) -> Option<Map> {
    let n = picked.len() as f64;
    let mean = |points: &[[f32; 2]]| picked.iter().fold((0.0f64, 0.0f64), |sum, at| (sum.0 + points[*at][0] as f64, sum.1 + points[*at][1] as f64));
    let ((px, py), (qx, qy)) = (mean(from), mean(to));
    let ((px, py), (qx, qy)) = ((px / n, py / n), (qx / n, qy / n));
    let (mut spread, mut a, mut b) = (0.0f64, 0.0f64, 0.0f64);
    for at in picked {
        let ((x, y), (u, v)) = ((from[*at][0] as f64 - px, from[*at][1] as f64 - py), (to[*at][0] as f64 - qx, to[*at][1] as f64 - qy));
        spread += x * x + y * y;
        a += x * u + y * v;
        b += x * v - y * u;
    }
    if spread < 1e-6 { return None }
    let (a, b) = (a / spread, b / spread);
    if a * a + b * b < 1e-12 { return None }
    Some([a as f32, -b as f32, (qx - (a * px - b * py)) as f32, b as f32, a as f32, (qy - (b * px + a * py)) as f32])
}

/// The placing, each axis resized by itself, that takes the picked `from` nearest to their `to`.
fn stretched(from: &[[f32; 2]], to: &[[f32; 2]], picked: &[usize]) -> Option<Map> {
    let n = picked.len() as f64;
    let mean = |points: &[[f32; 2]]| picked.iter().fold((0.0f64, 0.0f64), |sum, at| (sum.0 + points[*at][0] as f64, sum.1 + points[*at][1] as f64));
    let ((px, py), (qx, qy)) = (mean(from), mean(to));
    let ((px, py), (qx, qy)) = ((px / n, py / n), (qx / n, qy / n));
    let (mut xx, mut xy, mut yy, mut xu, mut yu, mut xv, mut yv) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for at in picked {
        let ((x, y), (u, v)) = ((from[*at][0] as f64 - px, from[*at][1] as f64 - py), (to[*at][0] as f64 - qx, to[*at][1] as f64 - qy));
        xx += x * x;
        xy += x * y;
        yy += y * y;
        xu += x * u;
        yu += y * u;
        xv += x * v;
        yv += y * v;
    }
    let det = xx * yy - xy * xy;
    // Points along one line place nothing across it.
    if det.abs() < 1e-6 * (xx * yy).max(1e-12) || det.abs() < 1e-9 { return None }
    let (a, b, c, d) = ((xu * yy - yu * xy) / det, (yu * xx - xu * xy) / det, (xv * yy - yv * xy) / det, (yv * xx - xv * xy) / det);
    if (a * d - b * c).abs() < 1e-9 { return None }
    Some([a as f32, b as f32, (qx - a * px - b * py) as f32, c as f32, d as f32, (qy - c * px - d * py) as f32])
}

/// The placing most pairs agree on, with which do: placings are made of `need` pairs drawn at random, the one
/// that the most others land near is kept (RANSAC) and then made again from all that agree. The draws are the
/// same for the same pairs, so the same pictures give the same answer.
fn fit(from: &[[f32; 2]], to: &[[f32; 2]], need: usize, placing: fn(&[[f32; 2]], &[[f32; 2]], &[usize]) -> Option<Map>) -> Option<(Map, Vec<bool>)> {
    const MOST: usize = 2000;
    let n = from.len();
    if n < need { return None }
    let agree = |map: &Map| -> Vec<bool> {
        from.iter().zip(to).map(|(p, q)| {
            let [x, y] = apply(map, *p);
            (x - q[0]).powi(2) + (y - q[1]).powi(2) <= REACH * REACH
        }).collect()
    };
    let count = |keep: &[bool]| keep.iter().filter(|kept| **kept).count();
    let mut state = 0x2545F4914F6CDD1Du64 ^ (n as u64).wrapping_mul(0x9E3779B97F4A7C15);
    let mut draw = |under: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as usize % under
    };
    let (mut best, mut most, mut wanted) = (None, 0, MOST);
    let mut turn = 0;
    while turn < wanted.min(MOST) {
        turn += 1;
        let mut picked = [0usize; 3];
        for at in 0..need {
            loop {
                let pick = draw(n);
                if !picked[..at].contains(&pick) {
                    picked[at] = pick;
                    break;
                }
            }
        }
        let Some(map) = placing(from, to, &picked[..need]) else { continue };
        let keep = agree(&map);
        let agreed = count(&keep);
        if agreed > most {
            (most, best) = (agreed, Some((map, keep)));
            // Enough draws that one made of agreeing pairs alone is all but sure to have come up.
            let share = (agreed as f64 / n as f64).powi(need as i32);
            wanted = if share >= 1.0 { 0 } else { ((0.01f64).ln() / (1.0 - share).max(1e-12).ln()).ceil() as usize };
        }
    }
    let (mut map, mut keep) = best?;
    if most < need { return None }
    for _ in 0..5 {
        let all: Vec<usize> = (0..n).filter(|at| keep[*at]).collect();
        let Some(again) = placing(from, to, &all) else { break };
        let kept = agree(&again);
        if count(&kept) < count(&keep) { break }
        let same = kept == keep;
        (map, keep) = (again, kept);
        if same { break }
    }
    Some((map, keep))
}

/// How far two pictures agree over the pixels marked: 1 when one is the other relit, 0 when they have nothing to
/// do with each other. Too few pixels say nothing.
fn agreement(left: &[f32], right: &[f32], mask: &[bool]) -> f32 {
    let n = mask.iter().filter(|m| **m).count();
    if n < 200 { return 0.0 }
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for at in 0..mask.len() {
        if mask[at] {
            a += left[at] as f64;
            b += right[at] as f64;
        }
    }
    let (a, b) = (a / n as f64, b / n as f64);
    let (mut aa, mut bb, mut ab) = (0.0f64, 0.0f64, 0.0f64);
    for at in 0..mask.len() {
        if mask[at] {
            let (x, y) = (left[at] as f64 - a, right[at] as f64 - b);
            aa += x * x;
            bb += y * y;
            ab += x * y;
        }
    }
    let scale = (aa * bb).sqrt();
    if scale > 0.0 { (ab / scale) as f32 } else { 0.0 }
}

/// Lay one panel on the other by a placing (`map` takes b's pixels to a's) and compare the pixels inside an
/// outline given in a's pixels: how far the pictures agree, and how far their grain does.
///
/// The comparing is done in the coarser of the two: detail the smaller copy never had cannot agree. The grain is
/// what is left after a slight blur, read in the calmer half of the region, where it is noise and not the edges
/// both copies share; it lines up only when both are the same exposure, and resizing weakens it, so it is said,
/// never required.
fn verify(a: &Gray, b: &Gray, map: &Map, outline: &[[f32; 2]]) -> (f32, f32) {
    const PAD: usize = 8;
    if outline.len() < 3 { return (0.0, 0.0) }
    let Some(back) = inverse(map) else { return (0.0, 0.0) };
    // `warp` takes the frame's pixels to the moving picture's.
    let (frame, moving, warp, outline) = if det(map).abs().sqrt() < 1.0 { (a, b, back, outline.to_vec()) } else { (b, a, *map, outline.iter().map(|point| apply(&back, *point)).collect()) };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y] in &outline { (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)) }
    let edge = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
    let (x0, y0) = (edge(x0.floor() - PAD as f32, frame.w), edge(y0.floor() - PAD as f32, frame.h));
    let (x1, y1) = (edge(x1.ceil() + PAD as f32 + 1.0, frame.w), edge(y1.ceil() + PAD as f32 + 1.0, frame.h));
    if x1 <= x0 + 4 || y1 <= y0 + 4 { return (0.0, 0.0) }
    let part = frame.cut([x0, y0, x1, y1]);
    let (w, h) = (part.w, part.h);
    let mut laid = Gray::new(w, h);
    let mut covered = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let [sx, sy] = apply(&warp, [(x + x0) as f32, (y + y0) as f32]);
            covered[y * w + x] = sx.round() >= 0.0 && sy.round() >= 0.0 && (sx.round() as usize) < moving.w && (sy.round() as usize) < moving.h;
            laid.px[y * w + x] = moving.between(sx.clamp(0.0, moving.w as f32 - 1.0), sy.clamp(0.0, moving.h as f32 - 1.0)).filter(|_| covered[y * w + x]).unwrap_or(0.0);
        }
    }
    // Two pixels in from where the moving picture ends: its rim is half made up.
    let mut mask = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if !holds(&outline, [(x + x0) as f32, (y + y0) as f32]) { continue }
            mask[y * w + x] = (y.saturating_sub(2)..(y + 3).min(h)).all(|near| covered[near * w + x.saturating_sub(2)..near * w + (x + 3).min(w)].iter().all(|c| *c));
        }
    }
    let pixel = agreement(&part.px, &laid.px, &mask);
    let slope = part.blurred(2.0).slope();
    let mut slopes: Vec<f32> = (0..w * h).filter(|at| mask[*at]).map(|at| slope.px[at]).collect();
    if slopes.is_empty() { return (pixel, 0.0) }
    slopes.sort_by(f32::total_cmp);
    let calm_under = quantile(&slopes, 0.5);
    let calm: Vec<bool> = (0..w * h).map(|at| mask[at] && slope.px[at] <= calm_under).collect();
    (pixel, agreement(&part.grain().px, &laid.grain().px, &calm))
}

/// Whether what a region holds is print: letters, axes and lines, which are thin strokes, where a band or a cell
/// is a blob. Print repeats pixel for pixel wherever the same words stand (the lane names under every blot), and
/// is no picture used twice. Print stands on a ground that is flat to the pixel (most of the region is exactly
/// its usual tone), which a photograph's ground, with its grain, is not; what differs from that tone is taken as
/// ink, and print is ink that all but vanishes when two pixels of the panel's own size are taken off its rim
/// (the stems of bold lane names are three pixels wide where a figure is cut at two and a half to the point).
fn printed(gray: &Gray, outline: &[[f32; 2]], factor: f32) -> bool {
    printed_in(gray, outline, factor, false)
}

/// The same; `line`, light on dark is taken for words whatever its panel has of it, where it is as low as a line of them.
fn printed_in(gray: &Gray, outline: &[[f32; 2]], factor: f32, line: bool) -> bool {
    const LABEL: f32 = 0.08;
    const LINE: f32 = 70.0;
    const INK: f32 = 30.0;
    const LEFT: f32 = 0.15;
    if outline.len() < 3 { return false }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y] in outline { (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)) }
    let edge = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
    let (x0, y0, x1, y1) = (edge(x0.floor(), gray.w), edge(y0.floor(), gray.h), edge(x1.ceil() + 1.0, gray.w), edge(y1.ceil() + 1.0, gray.h));
    if x1 <= x0 || y1 <= y0 { return false }
    let part = gray.cut([x0, y0, x1, y1]);
    let (w, h) = (part.w, part.h);
    let within: Vec<bool> = (0..w * h).map(|at| holds(outline, [(at % w + x0) as f32, (at / w + y0) as f32])).collect();
    let mut tones: Vec<f32> = (0..w * h).filter(|at| within[*at]).map(|at| part.px[at]).collect();
    if tones.len() < 200 { return false }
    tones.sort_by(f32::total_cmp);
    let usual = quantile(&tones, 0.5);
    if tones.iter().filter(|tone| (**tone - usual).abs() <= 2.0).count() * 2 < tones.len() { return lettered(&part, &within, factor, area(outline) < LABEL * (gray.w * gray.h) as f32 || line && (h as f32) < LINE * factor) }
    let ink: Vec<bool> = (0..w * h).map(|at| within[at] && (part.px[at] - usual).abs() > INK).collect();
    let inked = ink.iter().filter(|ink| **ink).count();
    if inked < 50 { return false }
    (inner(&ink, w, h, ((2.0 * factor).round() as usize).max(1)) as f32) < LEFT * inked as f32 && !speckled(&ink, &within, w, h, factor)
}

/// Whether a picture by itself is print and nothing else: on a light ground, since specks of fluorescence on black are as thin.
pub fn is_print(gray: &Gray) -> bool {
    const LIGHT: f32 = 160.0;
    let (w, h) = (gray.w as f32, gray.h as f32);
    median(&mut gray.px.clone()) >= LIGHT && printed(gray, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], 1.0)
}

/// Ink that is all over a region alike, as cells on a slide are: in nearly every place of sixteen pixels. Words and drawn
/// charts leave gaps: lines of them, and the room between axes and what is drawn.
fn speckled(ink: &[bool], within: &[bool], w: usize, h: usize, factor: f32) -> bool {
    const PLACE: f32 = 16.0;
    const PLACES: usize = 20;
    const ALL: f32 = 0.85;
    let side = ((PLACE * factor).round() as usize).max(4);
    let (mut places, mut held) = (0, 0);
    for top in (0..(h + 1).saturating_sub(side)).step_by(side) {
        for left in (0..(w + 1).saturating_sub(side)).step_by(side) {
            let all = || (top..top + side).flat_map(|y| y * w + left..y * w + left + side);
            if all().filter(|at| within[*at]).count() * 10 < side * side * 9 { continue }
            places += 1;
            held += usize::from(all().any(|at| ink[at]));
        }
    }
    // No line is left clear between two of words, either way.
    let clear = |line: &dyn Fn(usize) -> (bool, bool), of: usize| (0..of).map(line).filter(|(in_, inked)| *in_ && !*inked).count();
    let empty_rows = clear(&|y| (within[y * w..(y + 1) * w].iter().filter(|on| **on).count() * 2 > w, ink[y * w..(y + 1) * w].contains(&true)), h);
    let empty_columns = clear(&|x| ((0..h).filter(|y| within[y * w + x]).count() * 2 > h, (0..h).any(|y| ink[y * w + x])), w);
    places >= PLACES && held as f32 >= ALL * places as f32 && (empty_rows + empty_columns) * 50 < w + h
}

/// How many pixels of `ink` have ink all around them, `reach` pixels each way: along the rows, then down the columns.
pub(super) fn inner(ink: &[bool], w: usize, h: usize, reach: usize) -> usize {
    let mut along = vec![false; w * h];
    for y in 0..h {
        let mut run = 0;
        for x in 0..w {
            run = if ink[y * w + x] { run + 1 } else { 0 };
            if run > 2 * reach { along[y * w + x - reach] = true }
        }
    }
    let mut kept = 0;
    for x in 0..w {
        let mut run = 0;
        for y in 0..h {
            run = if along[y * w + x] { run + 1 } else { 0 };
            if run > 2 * reach { kept += 1 }
        }
    }
    kept
}

/// Print whose letters stand so close, or are so bold, that less than half of the region is ground, or whose ground a
/// JPEG has made uneven: every lane name of a figure that is one picture. The ground is the light end of the region
/// and a good part of it, and the ink, taken where it is half way to the darkest, is gone with two pixels off its rim.
///
/// On a dark ground only where the region is a small part of its panel (`label`): the filaments of a fluorescence picture
/// are as thin, on black, but two that agree do so over more than a word's room. And not where the ink lies in
/// long level stretches: those are the thin bands of a blot whose ground was pushed to white. On the 480 finds of 39
/// papers (December 2026) this took words and drawn charts only; every photograph among them had more than a tenth of
/// its ink left, a dark ground, or no even one.
fn lettered(part: &Gray, within: &[bool], factor: f32, label: bool) -> bool {
    const LIGHT: f32 = 200.0;
    const DARK: f32 = 60.0;
    const CONTRAST: f32 = 40.0;
    const EVEN: f32 = 8.0;
    const EVEN_SHARE: f32 = 0.38;
    const LEFT: f32 = 0.05;
    const LONG: f32 = 12.0;
    const LONG_SHARE: f32 = 0.3;
    let (w, h) = (part.w, part.h);
    // Two pixels around the region: it was drawn tight around the letters.
    let reach = ((2.0 * factor).round() as usize).max(1);
    let mut near = within.to_vec();
    for y in 0..h { for x in 0..w { near[y * w + x] = within[y * w + x.saturating_sub(reach)..y * w + (x + reach + 1).min(w)].contains(&true) } }
    let wide = near.clone();
    for y in 0..h { for x in 0..w { near[y * w + x] = (y.saturating_sub(reach)..(y + reach + 1).min(h)).any(|y| wide[y * w + x]) } }
    let mut tones: Vec<f32> = (0..w * h).filter(|at| near[*at]).map(|at| part.px[at]).collect();
    tones.sort_by(f32::total_cmp);
    let (light, dark) = (quantile(&tones, 0.95), quantile(&tones, 0.05));
    if light - dark < CONTRAST { return false }
    let on = |ground: f32| tones.iter().filter(|tone| (**tone - ground).abs() <= EVEN).count() as f32 >= EVEN_SHARE * tones.len() as f32;
    let ground = if light >= LIGHT && on(light) { light } else if label && dark <= DARK && on(dark) { dark } else { return false };
    let ink: Vec<bool> = (0..w * h).map(|at| near[at] && (ground - part.px[at]).abs() > 0.5 * (light - dark)).collect();
    let inked = ink.iter().filter(|ink| **ink).count();
    if inked < 50 || inner(&ink, w, h, reach) as f32 > LEFT * inked as f32 { return false }
    let long: usize = ink.chunks(w).flat_map(|row| row.chunk_by(|a, b| a == b)).filter(|run| run[0] && run.len() as f32 >= LONG * factor).map(|run| run.len()).sum();
    (long as f32) < LONG_SHARE * inked as f32 && !speckled(&ink, &near, w, h, factor)
}

fn rounded(value: f32, places: i32) -> f32 {
    let by = 10f32.powi(places);
    (value * by).round() / by
}

fn outlined(outline: &[[f32; 2]], factor: f32) -> Vec<[f32; 2]> {
    outline.iter().map(|[x, y]| [(x / factor).round(), (y / factor).round()]).collect()
}

/// A placing that makes a panel a tenth or less of its size, or ten times it or more, places nothing: many points of one
/// have their nearest at one spot of the other.
fn places(map: &Map) -> bool {
    let size = det(map).abs().sqrt();
    size > 0.1 && size < 10.0
}

/// How many pairs agree on one placing, of so few that every placing two of them make is tried: less work than the draws
/// of `fit`, and nothing is missed by them.
fn few(from: &[[f32; 2]], to: &[[f32; 2]]) -> usize {
    let agree = |map: &Map| -> Vec<usize> {
        (0..from.len()).filter(|at| {
            let [x, y] = apply(map, from[*at]);
            (x - to[*at][0]).powi(2) + (y - to[*at][1]).powi(2) <= REACH * REACH
        }).collect()
    };
    let mut most = 0;
    for one in 0..from.len() {
        for other in one + 1..from.len() {
            let Some(keep) = alike(from, to, &[one, other]).filter(places).map(|map| agree(&map)).filter(|keep| keep.len() > most) else { continue };
            // Made again from all that agree, it may hold one more.
            most = alike(from, to, &keep).filter(places).map_or(0, |map| agree(&map).len()).max(keep.len());
        }
    }
    most
}

/// What holding two panels against each other takes, in billionths of a second of one thread: each point of the one is held against
/// each of the other in every view, and one strip slid along the other. By that the time left is told while it goes on. Two
/// strips whose bands are near to one another take up to twice as long.
pub fn takes(a: &Seen, b: &Seen) -> f64 {
    const POINTS: f64 = 5.6;
    const ANY: f64 = 25_000.0;
    let points = if a.unit == b.unit { POINTS * (a.found.len() * b.found.len()) as f64 } else { 0.0 };
    let strips = a.strip.as_ref().zip(b.strip.as_ref()).map_or(0.0, |(a, b)| strips::takes(a, b));
    ANY + points + strips
}

/// Where panel `b`, or its mirror image or its inverse, shows up inside panel `a`, if anywhere; and whether or not it does,
/// how like the two are, by which panels are put in order of how like another they are (`pictures::Like`): the most pairs of
/// points that agree on one placing of the one on the other, and for strips found to be one, what is as sure. Two that have
/// nothing to do with each other agree on 4 to 12 by chance. A unit and a panel without units are two strips, and only laid on each
/// other: by its points the unit's own panel is held against the other.
pub fn held(a: &Seen, b: &Seen) -> (Option<Match>, usize) {
    let (found, points) = if a.unit == b.unit { by_points(a, b) } else { (None, 0) };
    let found = found.or_else(|| whole_strips(a, b));
    let sure = found.as_ref().map_or(0, Match::sure);
    (found, points.max(sure))
}

fn by_points(a: &Seen, b: &Seen) -> (Option<Match>, usize) {
    if a.found.len() < 2 || b.found.len() < 2 { return (None, 0) }
    let (mut best, mut points): (Option<Match>, usize) = (None, 0);
    for (mirrored, inverted) in VIEWS {
        let (of_b, descs): (Vec<[f32; 2]>, std::borrow::Cow<[u8]>) = if (mirrored, inverted) == (false, false) {
            (b.found.points.clone(), std::borrow::Cow::Borrowed(&b.found.descs))
        } else {
            (b.found.points.iter().map(|[x, y]| [if mirrored { b.gray.w as f32 - 1.0 - x } else { *x }, *y]).collect(), std::borrow::Cow::Owned(b.found.descs.as_chunks::<DIMS>().0.iter().flat_map(|desc| sift::viewed(desc, mirrored, inverted)).collect()))
        };
        let matched = pairs(&nearest(&a.found.descs, &descs, false));
        let in_a: Vec<[f32; 2]> = matched.iter().map(|(n, _)| a.found.points[*n]).collect();
        let in_b: Vec<[f32; 2]> = matched.iter().map(|(_, m)| of_b[*m]).collect();
        if matched.len() < MIN_INLIERS {
            points = points.max(few(&in_b, &in_a));
            continue;
        }
        // Resized, turned and shifted: a panel used again is not sheared. A blot stretched to its lane is none
        // of those, though: each axis by itself takes over when it explains half again as many pairs, since with
        // two more things free it always fits a few more by chance.
        let plain = fit(&in_b, &in_a, 2, alike);
        let free = fit(&in_b, &in_a, 3, stretched);
        let agreed = |fitted: &Option<(Map, Vec<bool>)>| fitted.as_ref().map_or(0, |(_, keep)| keep.iter().filter(|kept| **kept).count());
        if plain.as_ref().is_some_and(|(map, _)| places(map)) { points = points.max(agreed(&plain)) }
        let fitted = if agreed(&free) as f32 > (1.5 * agreed(&plain) as f32).max(MIN_INLIERS as f32 - 1.0) { free } else { plain };
        let Some((map, keep)) = fitted else { continue };
        let inliers = keep.iter().filter(|kept| **kept).count();
        if inliers < MIN_INLIERS || best.as_ref().is_some_and(|best| inliers <= best.inliers) { continue }
        let (more, less) = axes(&map);
        if less <= 0.0 || more / less > MAX_STRETCH { continue }
        let mut view = if inverted { b.gray.inverted() } else { b.gray.clone() };
        if mirrored { view = view.mirrored() }
        let around = hull(&in_a.iter().zip(&keep).filter(|(_, kept)| **kept).map(|(point, _)| *point).collect::<Vec<_>>());
        if (a.unit || b.unit) && area(&around) < UNIT_COVER * ((a.gray.w * a.gray.h) as f32).min((b.gray.w * b.gray.h) as f32 * det(&map).abs()) { continue }
        let (pixel, noise) = verify(&a.gray, &view, &map, &around);
        if pixel < MIN_PIXEL { continue }
        // A crop agrees over all of what the two frames share; lanes pasted into another blot agree only around
        // the matched points. Whichever region holds is the one said.
        let corners = |gray: &Gray| [[0.0, 0.0], [gray.w as f32, 0.0], [gray.w as f32, gray.h as f32], [0.0, gray.h as f32]];
        let overlap = shared(&corners(&view).map(|corner| apply(&map, corner)), &corners(&a.gray));
        let (whole, whole_noise) = if overlap.len() >= 3 { verify(&a.gray, &view, &map, &overlap) } else { (0.0, 0.0) };
        let partial = whole < MIN_PIXEL;
        let region_a = if partial { around } else { overlap };
        let Some(back) = inverse(&map) else { continue };
        let mut region_b: Vec<[f32; 2]> = region_a.iter().map(|point| apply(&back, *point)).collect();
        let (cover_1, cover_2) = (area(&region_a) / (a.gray.w * a.gray.h) as f32, area(&region_b) / (b.gray.w * b.gray.h) as f32);
        if cover_1.max(cover_2) < MIN_COVER { continue }
        if printed_in(&a.gray, &region_a, a.factor, a.unit && b.unit) { continue }
        if mirrored { for point in region_b.iter_mut() { point[0] = view.w as f32 - 1.0 - point[0] } }
        best = Some(Match {
            inliers,
            scale: rounded(a.factor / b.factor / det(&map).abs().sqrt(), 3),
            rotation: (map[3].atan2(map[0]).to_degrees().round() as i32).rem_euclid(360) as u32,
            stretch: rounded(more / less, 2),
            mirrored,
            inverted,
            partial,
            cover_1: rounded(cover_1, 3),
            cover_2: rounded(cover_2, 3),
            pixel: rounded(if partial { pixel } else { whole }, 3),
            noise: rounded(if partial { noise } else { whole_noise }, 3),
            outline_1: outlined(&region_a, a.factor),
            outline_2: outlined(&region_b, b.factor),
            within: false,
            strip: false,
        });
    }
    (best, points)
}

/// Where a panel shows up in another, if anywhere (`held`).
pub fn between(a: &Seen, b: &Seen) -> Option<Match> {
    held(a, b).0
}

/// The same for two strips, which have too few points: one laid on the other whole.
fn whole_strips(a: &Seen, b: &Seen) -> Option<Match> {
    let (one, other) = (a.strip.as_ref()?, b.strip.as_ref()?);
    let laid = strips::one(one, other)?;
    let (on, of, [across, down]) = laid.places(one, other);
    let outline = |[x0, y0, x1, y1]: [f32; 4], factor: f32| [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| [(x * factor).round(), (y * factor).round()]).to_vec();
    // A row of words is as long and as low.
    if printed(&a.gray, &outline(on, a.factor), a.factor) { return None }
    let cover = |outline: &[[f32; 2]], seen: &Seen| rounded((area(outline) * seen.factor * seen.factor / (seen.gray.w * seen.gray.h) as f32).min(1.0), 3);
    let (outline_1, outline_2) = (outline(on, 1.0), outline(of, 1.0));
    Some(Match {
        scale: rounded((across * down).sqrt(), 3),
        // Turned over top to bottom is mirrored and turned half round.
        rotation: if laid.down { 180 } else { 0 },
        stretch: rounded(across.max(down) / across.min(down), 2),
        mirrored: laid.across != laid.down,
        cover_1: cover(&outline_1, a),
        cover_2: cover(&outline_2, b),
        pixel: rounded(laid.whole, 3),
        outline_1,
        outline_2,
        strip: true,
        ..Default::default()
    })
}

/// Two places inside one panel that hold the same pixels: a lane pasted twice, or one field shown twice in a grid
/// the splitting left whole. Only plain copies: one mirrored or resized inside a panel is found once the panels
/// are cut apart.
pub fn within(a: &Seen) -> Option<Match> {
    if a.found.len() < 3 { return None }
    let matched = pairs(&nearest(&a.found.descs, &a.found.descs, true));
    if matched.len() < MIN_INLIERS { return None }
    let far = MIN_SHIFT * a.gray.w.min(a.gray.h) as f32;
    let (mut source, mut target): (Vec<[f32; 2]>, Vec<[f32; 2]>) = matched.iter().map(|(n, m)| (a.found.points[*n], a.found.points[*m])).filter(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]) >= far).unzip();
    // A bigger repeat (a row of lanes, a printed scale) may win the first fit: it is set aside and the rest fitted again.
    for _ in 0..ROUNDS {
        if source.len() < MIN_INLIERS { return None }
        let (map, keep) = fit(&source, &target, 2, alike)?;
        if keep.iter().filter(|kept| **kept).count() < MIN_INLIERS { return None }
        let part = |points: &[[f32; 2]], want: bool| -> Vec<[f32; 2]> { points.iter().zip(&keep).filter(|(_, kept)| **kept == want).map(|(point, _)| *point).collect() };
        if let Some(found) = copied(a, &map, &part(&source, true), &part(&target, true)) { return Some(found) }
        (source, target) = (part(&source, false), part(&target, false));
    }
    None
}

/// One fitted repeat inside a panel, if it is a copy: two regions apart, the same pixels, the same grain.
fn copied(a: &Seen, map: &Map, source: &[[f32; 2]], target: &[[f32; 2]]) -> Option<Match> {
    let (hull_1, hull_2) = (hull(source), hull(target));
    let (area_1, area_2) = (area(&hull_1), area(&hull_2));
    // A texture shifted by one period overlaps itself: two copies stand apart.
    if area_1 <= 0.0 || area_2 <= 0.0 || area(&shared(&hull_1, &hull_2)) > 0.2 * area_1.min(area_2) { return None }
    if area_1.min(area_2) / (a.factor * a.factor) < MIN_COPY_AREA { return None }
    let (pixel, noise) = verify(&a.gray, &a.gray, map, &hull_2);
    if pixel < MIN_PIXEL || noise < SAME_CAPTURE || printed(&a.gray, &hull_2, a.factor) { return None }
    let size = (a.gray.w * a.gray.h) as f32;
    Some(Match {
        inliers: source.len(),
        scale: rounded(det(map).abs().sqrt(), 3),
        rotation: (map[3].atan2(map[0]).to_degrees().round() as i32).rem_euclid(360) as u32,
        stretch: 1.0,
        partial: true,
        cover_1: rounded(area_1 / size, 3),
        cover_2: rounded(area_2 / size, 3),
        pixel: rounded(pixel, 3),
        noise: rounded(noise, 3),
        outline_1: outlined(&hull_1, a.factor),
        outline_2: outlined(&hull_2, a.factor),
        within: true,
        ..Default::default()
    })
}

/// Do every one of `count` pieces of work on as many threads as the machine has cores, of more than ten all but two, which the window
/// is drawn with, and hand each result to `each` on the calling thread as it comes. `cost` is what a piece weighs: pieces are held back while those under
/// way weigh more than `limit` together.
fn spread<T: Send>(count: usize, limit: usize, cost: &(dyn Fn(usize) -> usize + Sync), work: &(dyn Fn(usize) -> T + Sync), each: &mut dyn FnMut(usize, T)) {
    use std::sync::{atomic::{AtomicUsize, Ordering}, mpsc, Condvar, Mutex};
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let threads = cores.min(8).max(cores.saturating_sub(2)).min(count.max(1));
    let (next, weight, eased) = (AtomicUsize::new(0), Mutex::new(0usize), Condvar::new());
    let (said, heard) = mpsc::channel::<(usize, T)>();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let said = said.clone();
            let (next, weight, eased) = (&next, &weight, &eased);
            scope.spawn(move || loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= count { break }
                let mine = cost(at);
                let mut under_way = weight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                while *under_way > 0 && *under_way + mine > limit { under_way = eased.wait(under_way).unwrap_or_else(|poisoned| poisoned.into_inner()) }
                *under_way += mine;
                drop(under_way);
                let result = work(at);
                *weight.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) -= mine;
                eased.notify_all();
                if said.send((at, result)).is_err() { break }
            });
        }
        drop(said);
        for (at, result) in heard { each(at, result) }
    });
}

/// Make every panel ready, several at once, each from its own pixels and, where there are, finer ones. `each` is told as each is done: how many so far. Once `stop` says so no
/// more are begun: what comes is then not whole.
pub fn seen_all(grays: &[(&Gray, Option<&Gray>)], stop: &(dyn Fn() -> bool + Sync), each: &mut dyn FnMut(usize)) -> Vec<Seen> {
    let mut all: Vec<Seen> = vec![Seen::default(); grays.len()];
    let mut done = 0;
    let sized = |at: usize| {
        let gray = grays[at].0;
        ((gray.w * gray.h) as f32 * enlarged(gray.w, gray.h).powi(2)) as usize
    };
    spread(grays.len(), AT_ONCE, &sized, &|at| if stop() { Seen::default() } else { seen_finer(grays[at].0, grays[at].1) }, &mut |at, ready| {
        all[at] = ready;
        done += 1;
        each(done);
    });
    all
}

/// Pairs of panels held against each other, each by its places in `panels`; a panel with itself is searched for a
/// copy within it. `each` is told of every pair as it is done, with how the two agree when they do and how many points do
/// either way (`held`; none of a panel with itself). Once `stop` says so no more are begun, and those are not told.
pub fn scan(panels: &[Seen], pairs: &[(usize, usize)], stop: &(dyn Fn() -> bool + Sync), each: &mut dyn FnMut((usize, usize), Option<Match>, usize)) {
    spread(pairs.len(), usize::MAX, &|_| 1, &|at| {
        if stop() { return None }
        let (a, b) = pairs[at];
        Some(if a == b { (within(&panels[a]), 0) } else { held(&panels[a], &panels[b]) })
    }, &mut |at, result: Option<(Option<Match>, usize)>| if let Some((how, points)) = result { each(pairs[at], how, points) });
}

/// Every pair of so many panels, and each with itself, in the order they are held against each other.
pub fn every_pair(panels: usize) -> Vec<(usize, usize)> {
    (0..panels).flat_map(|a| (a..panels).map(move |b| (a, b))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::sift::tests::{apart, textured};

    /// A picture turned a quarter round (what was the top is the right).
    fn quarter(gray: &Gray) -> Gray {
        let mut px = Vec::with_capacity(gray.px.len());
        for x in 0..gray.w { for y in (0..gray.h).rev() { px.push(gray.at(x, y)) } }
        // Rows of the result are columns of the picture read from the bottom up.
        Gray { w: gray.h, h: gray.w, px }
    }

    #[test]
    fn outlines_and_placings() {
        let square = hull(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [2.0, 2.0], [1.0, 3.0]]);
        assert_eq!((square.len(), area(&square)), (4, 16.0));
        let part = shared(&square, &[[2.0, 2.0], [6.0, 2.0], [6.0, 6.0], [2.0, 6.0]]);
        assert_eq!(area(&part), 4.0);
        assert!(shared(&square, &[[5.0, 5.0], [6.0, 5.0], [6.0, 6.0]]).is_empty());
        assert!(holds(&square, [1.0, 1.0]) && holds(&square, [4.0, 2.0]) && !holds(&square, [4.5, 2.0]));
        let map: Map = [0.0, -2.0, 5.0, 2.0, 0.0, 1.0];
        let back = inverse(&map).unwrap();
        let there = apply(&map, [3.0, 4.0]);
        let here = apply(&back, there);
        assert!((here[0] - 3.0).abs() < 1e-5 && (here[1] - 4.0).abs() < 1e-5);
        let (more, less) = axes(&[3.0, 0.0, 0.0, 0.0, 1.5, 0.0]);
        assert!((more - 3.0).abs() < 1e-5 && (less - 1.5).abs() < 1e-5);
        assert!(big_enough(300, 20) && !big_enough(300, 12) && !big_enough(40, 40));
        // A strip of a row of them, and a square of its area.
        assert!(big_enough(80, 29) && !big_enough(48, 48) && !big_enough(80, 16));
    }

    /// `nearest` with the distance by its definition.
    fn nearest_by_differences(a: &[u8], b: &[u8], own: bool) -> Vec<(usize, u32, u32)> {
        a.as_chunks::<DIMS>().0.iter().enumerate().map(|(n, desc)| {
            let (mut at, mut first, mut second) = (0, u32::MAX, u32::MAX);
            for (m, other) in b.as_chunks::<DIMS>().0.iter().enumerate() {
                if own && m == n { continue }
                let far = apart(desc, other);
                if far < first { (at, first, second) = (m, far, first) } else if far < second { second = far }
            }
            (at, first, second)
        }).collect()
    }

    #[test]
    fn the_nearest_are_those_of_the_squared_differences_to_the_last_digit() {
        // Two pictures with nothing in common, and one with a part of it cut out and made smaller.
        let whole = textured(300, 220, 41);
        let (one, other, part) = (seen(&whole), seen(&textured(260, 200, 42)), seen(&whole.cut([50, 30, 250, 190]).resized(150, 120)));
        for (a, b) in [(&one, &other), (&other, &one), (&one, &part)] {
            assert!(a.found.len() > 50 && b.found.len() > 50, "{} {}", a.found.len(), b.found.len());
            for (mirrored, inverted) in VIEWS {
                let view: Vec<u8> = b.found.descs.as_chunks::<DIMS>().0.iter().flat_map(|desc| sift::viewed(desc, mirrored, inverted)).collect();
                assert_eq!(nearest(&a.found.descs, &view, false), nearest_by_differences(&a.found.descs, &view, false), "{mirrored} {inverted}");
            }
        }
        for panel in [&one, &other, &part] { assert_eq!(nearest(&panel.found.descs, &panel.found.descs, true), nearest_by_differences(&panel.found.descs, &panel.found.descs, true)) }
    }

    #[test]
    fn the_nearest_are_the_same_over_many_blocks() {
        // More than three blocks, with descriptions that are there twice, on both sides of a block's end: the first is the nearest.
        let mut state = 7u32;
        let mut descs: Vec<u8> = (0..400 * DIMS).map(|_| { state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (state >> 25) as u8 }).collect();
        for (from, to) in [(5, 127), (5, 128), (200, 399), (256, 255)] { descs.copy_within(from * DIMS..(from + 1) * DIMS, to * DIMS) }
        for own in [false, true] { assert_eq!(nearest(&descs, &descs, own), nearest_by_differences(&descs, &descs, own)) }
        assert_eq!(nearest(&descs[..30 * DIMS], &descs, false), nearest_by_differences(&descs[..30 * DIMS], &descs, false));
    }

    #[test]
    fn what_a_pair_takes_goes_by_its_points_and_its_strips() {
        let (large, small) = (seen(&textured(300, 220, 41)), seen(&textured(120, 110, 42)));
        assert!(takes(&large, &large) > takes(&large, &small) && takes(&large, &small) == takes(&small, &large) && takes(&Seen::default(), &large) > 0.0);
        // A unit and a whole are not held against each other by their points.
        assert!(takes(&Seen { unit: true, ..small.clone() }, &large) < takes(&small, &large));
        // Two strips are slid along each other as well.
        let row = |w: usize| { let mut gray = Gray { w, h: 50, px: vec![220.0; w * 50] }; for y in 18..32 { for x in (20..w - 30).filter(|x| x % 60 < 35) { gray.px[y * w + x] = 40.0 } } seen(&gray) };
        let (short, long) = (row(200), row(400));
        assert!(short.strip.is_some() && takes(&short, &long) > takes(&Seen { strip: None, ..short.clone() }, &long) && takes(&long, &long) > takes(&short, &short));
    }

    #[test]
    fn the_nearest_hold_at_the_ends_of_what_a_description_can_be() {
        const FULL: u32 = 255 * 255 * DIMS as u32;
        let (most, none) = ([255u8; DIMS], [0u8; DIMS]);
        // As far apart as two can be, either way round, and the longest there is against itself.
        assert_eq!(nearest(&most, &none, false), [(0, FULL, u32::MAX)]);
        assert_eq!(nearest(&none, &most, false), [(0, FULL, u32::MAX)]);
        assert_eq!(nearest(&most, &most, false), [(0, 0, u32::MAX)]);
        // Of several as near as each other the first is the nearest, and a point is not its own neighbour.
        let list = [most, none, most, none, most].concat();
        assert_eq!(nearest(&list, &list, false), [(0, 0, 0), (1, 0, 0), (0, 0, 0), (1, 0, 0), (0, 0, 0)]);
        assert_eq!(nearest(&list, &list, true), [(2, 0, 0), (3, 0, FULL), (0, 0, 0), (1, 0, FULL), (0, 0, 0)]);
        for own in [false, true] { assert_eq!(nearest(&list, &list, own), nearest_by_differences(&list, &list, own)) }
        assert_eq!((nearest(&most, &[], false), nearest(&most, &most, true)), (vec![(0, u32::MAX, u32::MAX)], vec![(0, u32::MAX, u32::MAX)]));
    }

    #[test]
    fn a_placing_is_found_among_pairs_that_do_not_agree() {
        let true_map: Map = [0.8, -0.6, 30.0, 0.6, 0.8, -12.0];
        let mut from: Vec<[f32; 2]> = (0..40).map(|n| [(n * 37 % 211) as f32, (n * 91 % 173) as f32]).collect();
        let mut to: Vec<[f32; 2]> = from.iter().map(|point| apply(&true_map, *point)).collect();
        // A third of the pairs are wrong.
        for n in 0..20 {
            from.push([(n * 53 % 199) as f32, (n * 29 % 157) as f32]);
            to.push([(n * 71 % 181) as f32, (n * 13 % 163) as f32]);
        }
        let (map, keep) = fit(&from, &to, 2, alike).unwrap();
        assert!(keep[..40].iter().all(|kept| *kept) && keep[40..].iter().filter(|kept| **kept).count() <= 2);
        assert!(map.iter().zip(true_map).all(|(got, want)| (got - want).abs() < 0.05), "{map:?}");
        // Each axis by itself.
        let squeezed: Map = [1.6, 0.0, 4.0, 0.0, 0.9, 7.0];
        let to: Vec<[f32; 2]> = from.iter().map(|point| apply(&squeezed, *point)).collect();
        let (map, keep) = fit(&from, &to, 3, stretched).unwrap();
        assert!(keep.iter().all(|kept| *kept) && map.iter().zip(squeezed).all(|(got, want)| (got - want).abs() < 0.01), "{map:?}");
        assert!(fit(&from, &to, 2, alike).is_some_and(|(_, keep)| keep.iter().filter(|kept| **kept).count() < 30));
        assert!(stretched(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], &[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], &[0, 1, 2]).is_none());
    }

    #[test]
    fn a_panel_used_again_is_found_however_it_was_changed() {
        let whole = textured(300, 220, 21);
        let first = seen(&whole);
        // A part of it, cut out.
        let cropped = seen(&whole.cut([60, 40, 240, 190]));
        let found = between(&first, &cropped).expect("a crop");
        assert!(!found.partial && !found.mirrored && !found.inverted && found.rotation == 0, "{found:?}");
        assert!((found.scale - 1.0).abs() < 0.05 && found.cover_2 > 0.9 && (found.cover_1 - 180.0 * 150.0 / (300.0 * 220.0)).abs() < 0.05, "{found:?}");
        assert!(found.pixel > 0.95 && found.noise > SAME_CAPTURE, "{found:?}");
        assert!(found.how("子图 1", "子图 2").starts_with("子图 2是子图 1的局部") && found.how("a", "b").ends_with("噪点也一致（同一次拍摄）"));
        // The outline is where it was cut, in the first panel's own pixels.
        let (x0, x1) = found.outline_1.iter().fold((f32::MAX, f32::MIN), |(low, high), point| (low.min(point[0]), high.max(point[0])));
        assert!((x0 - 60.0).abs() < 4.0 && (x1 - 240.0).abs() < 4.0, "{:?}", found.outline_1);
        // Mirrored and made smaller.
        let small = whole.cut([60, 40, 240, 190]).mirrored().resized(126, 105);
        let found = between(&first, &seen(&small)).expect("mirrored and smaller");
        assert!(found.mirrored && !found.inverted && (found.scale - 0.7).abs() < 0.05, "{found:?}");
        // Light and dark changed over, and turned a quarter round.
        let turned = quarter(&whole.cut([20, 20, 220, 200]).inverted());
        let found = between(&first, &seen(&turned)).expect("inverted and turned");
        assert!(found.inverted && !found.mirrored && (found.rotation == 90 || found.rotation == 270), "{found:?}");
        // Relit: darker, and with less contrast.
        let relit = Gray { w: whole.w, h: whole.h, px: whole.px.iter().map(|v| 20.0 + v * 0.5).collect() };
        let found = between(&first, &seen(&relit)).expect("relit");
        assert!(found.how("a", "b").starts_with("整幅重复") && found.pixel > 0.95, "{found:?}");
        // Squeezed along one axis.
        let squeezed = whole.resized(300, 150);
        let found = between(&first, &seen(&squeezed)).expect("squeezed");
        assert!((found.stretch - 1.47).abs() < 0.1 && found.how("a", "b").contains("单向拉伸"), "{found:?}");
    }

    #[test]
    fn two_pictures_of_the_same_kind_are_not_one_picture() {
        let panels: Vec<Seen> = (0..4).map(|seed| seen(&textured(260, 200, 100 + seed))).collect();
        for a in 0..panels.len() {
            for b in a + 1..panels.len() { assert_eq!(between(&panels[a], &panels[b]), None, "{a} {b}") }
            assert_eq!(within(&panels[a]), None, "{a}");
        }
    }

    #[test]
    fn how_many_points_agree_is_known_of_a_pair_that_is_none() {
        // Every placing two of them make is tried: those that agree are counted, however few, and no placing that makes the
        // panel nothing.
        let from = [[0.0, 0.0], [100.0, 0.0], [0.0, 80.0], [60.0, 50.0], [20.0, 70.0]];
        let map: Map = [0.0, -2.0, 5.0, 2.0, 0.0, 1.0];
        let mut to = from.map(|point| apply(&map, point));
        assert_eq!((few(&from, &to), few(&from[..2], &to[..2]), few(&from[..1], &to[..1]), few(&[], &[])), (5, 2, 0, 0));
        to[3] = [900.0, 900.0];
        assert_eq!(few(&from, &to), 4);
        assert_eq!(few(&from, &[[7.0, 7.0]; 5]), 0);
        // Two pictures of one kind agree on little; one and a part of it whose rest is something else on much more.
        let (one, other) = (textured(260, 200, 101), textured(260, 200, 102));
        let mut relit = one.clone();
        for (at, px) in relit.px.iter_mut().enumerate() { if (at / 13) % 3 == 0 { *px = other.px[at] } }
        let (one, other, relit) = (seen(&one), seen(&other), seen(&relit));
        let (found, most) = held(&one, &seen(&textured(260, 200, 101).mirrored()));
        assert_eq!(found.map(|found| found.inliers), Some(most));
        let points = [&other, &relit].map(|panel| held(&one, panel).1);
        assert!(held(&one, &other).0.is_none() && points[0] <= 12 && points[1] > points[0], "{points:?}");
    }

    #[test]
    fn a_patch_pasted_within_a_panel_or_into_another_is_found() {
        let mut one = textured(320, 240, 5);
        // A patch of the left pasted on the right.
        for y in 60..150 { for x in 20..110 { one.px[y * 320 + x + 180] = one.px[y * 320 + x] } }
        let found = within(&seen(&one)).expect("a copy within");
        assert!(found.within && found.partial && found.noise > SAME_CAPTURE && found.pixel > 0.9, "{found:?}");
        let middle = |outline: &[[f32; 2]]| outline.iter().fold(0.0, |sum, point| sum + point[0]) / outline.len() as f32;
        assert!((middle(&found.outline_1) - middle(&found.outline_2)).abs() > 150.0, "{found:?}");
        assert!(found.how("a", "b").starts_with("同一子图内两处相同"));
        // The same patch pasted into another picture: only that region agrees.
        let source = textured(320, 240, 6);
        let mut other = textured(320, 240, 8);
        for y in 70..170 { for x in 40..180 { other.px[(y + 30) * 320 + x + 90] = source.px[y * 320 + x] } }
        let found = between(&seen(&source), &seen(&other)).expect("a patch in another panel");
        assert!(found.partial && !found.within && found.cover_1 < 0.4 && found.how("甲", "乙").starts_with("只有框出的区域相同（占甲的"), "{found:?}");
    }

    #[test]
    fn the_same_words_under_two_panels_are_not_a_picture_used_twice() {
        // Two different pictures, each with the same line of print under it: strokes two pixels wide.
        let print = |gray: &mut Gray| {
            for y in 210..250 { for x in 0..gray.w { gray.px[y * gray.w + x] = 255.0 } }
            for n in 0..36usize {
                let (x, tall, bar) = (14 + n * 8, 8 + (n * 7) % 14, (n * 5) % 3 == 0);
                for y in 220..220 + tall { for dx in 0..2 { gray.px[y * gray.w + x + dx] = 0.0 } }
                if bar { for dx in 0..6 { for dy in 0..2 { gray.px[(226 + dy) * gray.w + x + dx] = 0.0 } } }
            }
        };
        let (mut one, mut other) = (textured(320, 250, 61), textured(320, 250, 62));
        print(&mut one);
        print(&mut other);
        assert_eq!(between(&seen(&one), &seen(&other)), None);
        // The print by itself is print; a picture is not.
        let whole = [[0.0, 0.0], [320.0, 0.0], [320.0, 250.0], [0.0, 250.0]];
        assert!(printed(&one, &[[0.0, 212.0], [320.0, 212.0], [320.0, 249.0], [0.0, 249.0]], 1.0) && !printed(&textured(320, 250, 61), &whole, 1.0));
        // Bands on a ground pushed to pure white are blobs, not strokes.
        let mut blot = Gray { w: 320, h: 120, px: vec![255.0; 320 * 120] };
        for n in 0..6 { for y in 40..58 { for x in 20 + n * 50..52 + n * 50 { blot.px[y * 320 + x] = 60.0 + (n * 20) as f32 } } }
        assert!(!printed(&blot, &[[0.0, 0.0], [320.0, 0.0], [320.0, 120.0], [0.0, 120.0]], 1.0));
    }

    #[test]
    fn bold_words_are_print_and_thin_bands_are_not() {
        // Letters four pixels wide, close together: less than half of the region is ground, and that is not even.
        let mut ground = textured(160, 60, 9);
        for v in ground.px.iter_mut() { *v = 246.0 + (*v % 7.0) }
        let region = [[6.0, 14.0], [154.0, 14.0], [154.0, 46.0], [6.0, 46.0]];
        let mut words = ground.clone();
        for n in 0..14usize {
            for y in 16..44 { for x in 8 + n * 10..12 + n * 10 { words.px[y * 160 + x] = 10.0 } }
            for x in 8 + n * 10..15 + n * 10 { for y in [16 + n % 3 * 8, 17 + n % 3 * 8, 18 + n % 3 * 8, 19 + n % 3 * 8] { words.px[y * 160 + x] = 10.0 } }
        }
        assert!(printed(&words, &region, 1.0));
        // Bands as thin, each as wide as its lane, on a ground pushed to white.
        let mut bands = ground.clone();
        for lane in 0..5 { for band in 0..3 { for y in 18 + band * 9..22 + band * 9 { for x in 10 + lane * 29..34 + lane * 29 { bands.px[y * 160 + x] = 30.0 } } } }
        assert!(!printed(&bands, &region, 1.0));
        // Light words on black are print where they are a small part of their panel, a label; as much of a panel may be a
        // fluorescence picture.
        let black = |gray: &Gray| Gray { px: gray.px.iter().map(|v| 255.0 - v).collect(), ..gray.clone() };
        assert!(!printed(&black(&words), &region, 1.0));
        let mut large = Gray { w: 400, h: 300, px: vec![4.0; 400 * 300] };
        for (at, v) in black(&words).px.iter().enumerate() { large.px[at / 160 * 400 + at % 160] = *v }
        assert!(printed(&large, &region, 1.0));
    }

    #[test]
    fn cells_all_over_a_light_ground_are_no_words() {
        // Rings as thin as strokes, on every spot of the picture and on no lines.
        let mut cells = Gray { w: 240, h: 200, px: vec![250.0; 240 * 200] };
        for n in 0..500usize {
            let (x, y) = (4 + (n * 137) % 232, 4 + (n * 89 + n / 7) % 192);
            for dy in -4..=4isize { for dx in -4..=4isize { if (9..=17).contains(&(dx * dx + dy * dy)) { cells.px[(y as isize + dy) as usize * 240 + (x as isize + dx) as usize] = 60.0 } } }
        }
        let whole = [[0.0, 0.0], [240.0, 0.0], [240.0, 200.0], [0.0, 200.0]];
        assert!(!printed(&cells, &whole, 1.0));
        // Lines of the same with room between them are.
        for line in 0..6 { for y in 12 + line * 33..30 + line * 33 { for x in 0..240 { if y < 200 { cells.px[y * 240 + x] = 250.0 } } } }
        assert!(printed(&cells, &whole, 1.0));
    }

    #[test]
    fn strips_without_points_are_told_by_laying_them_on_each_other() {
        // Four smooth bands, each of its own shape, and the same turned over and with other contrast.
        let blot = |shapes: [(f32, f32, f32); 4]| {
            let mut gray = Gray { w: 270, h: 60, px: vec![205.0; 270 * 60] };
            for (at, v) in gray.px.iter_mut().enumerate() {
                let (x, y) = ((at % 270) as f32, (at / 270) as f32);
                let ink = shapes.iter().map(|(middle, wide, lean)| { let (u, v) = ((x - middle) / wide, (y - 30.0 - lean * (x - middle)) / 9.0); (-(u.powi(4) + v * v)).exp() }).fold(0.0, f32::max);
                *v -= 170.0 * ink;
            }
            gray
        };
        let one = blot([(40.0, 22.0, 0.1), (105.0, 17.0, -0.2), (160.0, 24.0, 0.15), (228.0, 20.0, 0.0)]);
        let turned = Gray { px: one.px.iter().rev().map(|v| 30.0 + v * 0.8).collect(), ..one.clone() };
        let found = whole_strips(&seen(&one), &seen(&turned)).expect("the same strip");
        assert!(found.strip && found.rotation == 180 && !found.mirrored && found.cover_1 > 0.8 && found.sure() >= MIN_INLIERS && found.how("甲", "乙").ends_with("条带的边缘也吻合"), "{found:?}");
        assert_eq!(whole_strips(&seen(&one), &seen(&blot([(44.0, 18.0, -0.1), (103.0, 24.0, 0.2), (170.0, 19.0, 0.0), (226.0, 25.0, -0.15)]))), None);
    }

    #[test]
    fn a_small_panel_is_compared_by_what_its_file_holds() {
        // Two copies of a picture, cut small: as they are drawn, and with three times the pixels the file has.
        let whole = textured(330, 120, 51);
        let (first, second) = (whole.cut([0, 0, 300, 105]), whole.cut([12, 6, 312, 111]));
        let small = |gray: &Gray| gray.resized(100, 35);
        let (own, finer) = (|gray: &Gray| seen(&small(gray)), |gray: &Gray| seen_finer(&small(gray), Some(gray)));
        let (a, b) = (finer(&first), finer(&second));
        // As large as without, so places are told in the panel's own pixels still.
        assert_eq!((a.factor, a.gray.w, a.gray.h, &a.gray), (own(&first).factor, own(&first).gray.w, own(&first).gray.h, &own(&first).gray));
        let (found, before) = (between(&a, &b).expect("a copy"), between(&own(&first), &own(&second)));
        assert!(before.is_none_or(|before| found.inliers > before.inliers), "{found:?}");
        let (x, y) = (found.outline_1.iter().map(|point| point[0]).fold(f32::MAX, f32::min), found.outline_1.iter().map(|point| point[1]).fold(f32::MAX, f32::min));
        assert!((x - 4.0).abs() <= 2.0 && (y - 2.0).abs() <= 2.0, "{x} {y}");
        // Fewer pixels than the panel has are no help.
        assert_eq!(seen_finer(&first, Some(&small(&first))).found, seen(&first).found);
    }

    #[test]
    fn every_pair_is_compared_until_it_is_told_to_stop() {
        let whole = textured(260, 200, 31);
        let grays = [whole.clone(), textured(260, 200, 32), whole.cut([30, 20, 230, 180]), textured(200, 200, 33)];
        let mut readied = 0;
        let refs: Vec<(&Gray, Option<&Gray>)> = grays.iter().map(|gray| (gray, None)).collect();
        let panels = seen_all(&refs, &|| false, &mut |done| readied = done);
        assert_eq!((readied, panels.len()), (4, 4));
        assert_eq!(every_pair(3), vec![(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)]);
        let pairs = every_pair(4);
        let (mut said, mut found) = (vec![], vec![]);
        scan(&panels, &pairs, &|| false, &mut |pair, how, _| {
            said.push(pair);
            if how.is_some() { found.push(pair) }
        });
        said.sort();
        assert_eq!((said, found), (pairs.clone(), vec![(0, 2)]));
        // Told to stop before it began, it does nothing and says nothing.
        let mut said = 0;
        scan(&panels, &pairs, &|| true, &mut |_, _, _| said += 1);
        assert_eq!(said, 0);
    }
}
