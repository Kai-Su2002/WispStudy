//! The points of a picture that can be found again in a copy of it: SIFT (Lowe 2004), written out here so that
//! comparing pictures needs no library of its own. A point is an extremum of the difference of two blurs, in place
//! and in scale, kept when it has contrast and is no edge; it is described by which way the brightness slopes
//! around it (4 by 4 cells, 8 directions each, 128 numbers), measured from the point's own direction and at its
//! own scale, so the description is the same in a copy that was resized, turned or relit.
//!
//! The numbers are those of the reference (`research-integrity-audit`, which calls OpenCV's `SIFT_create(2000, 3,
//! 0.005, 30)`): three layers to an octave, a low contrast limit and a loose edge limit, since the bands of a blot
//! are faint, long blobs.
//!
//! A copy that was mirrored, or whose light and dark were changed over, is described differently, but by the same
//! numbers in another order (`viewed`): the points of the four views are found once, not four times.

use super::gray::Gray;

/// Layers to an octave, the blur of an octave's first picture, and the limits on contrast and on edges.
const LAYERS: usize = 3;
const SIGMA: f32 = 1.6;
const CONTRAST: f32 = 0.005;
const EDGE: f32 = 30.0;
/// No point this close to a picture's rim.
const BORDER: usize = 5;
/// Steps a point is moved by while its place between pixels is looked for.
const STEPS: usize = 5;
/// Directions the slopes around a point are counted in when its own direction is looked for.
const DIRECTIONS: usize = 36;
/// A description: `CELLS` by `CELLS` cells of `BINS` directions each.
const CELLS: usize = 4;
const BINS: usize = 8;
pub const DIMS: usize = CELLS * CELLS * BINS;

/// What was found in a picture: each point's place in the picture's own pixels, and its description.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Features {
    pub points: Vec<[f32; 2]>,
    /// `DIMS` numbers to a point, one point after another.
    pub descs: Vec<u8>,
}

impl Features {
    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// A point as it is found in one octave.
struct Key {
    octave: usize,
    layer: usize,
    /// Its place in the octave's pixels, between pixels, and the pixel it was found at.
    x: f32,
    y: f32,
    at: (usize, usize),
    /// Its scale in the octave's pixels.
    scale: f32,
    contrast: f32,
    /// Its direction, in degrees.
    angle: f32,
}

/// The direction of a slope in degrees, 0 to 360, with up counted as rising.
#[inline]
fn direction(dy: f32, dx: f32) -> f32 {
    let angle = dy.atan2(dx).to_degrees();
    if angle < 0.0 { angle + 360.0 } else { angle }
}

/// Solve a 3 by 3 system; nothing where it has no one answer.
fn solve(h: [[f32; 3]; 3], d: [f32; 3]) -> [f32; 3] {
    let h = h.map(|row| row.map(|v| v as f64));
    let d = d.map(|v| v as f64);
    let det = h[0][0] * (h[1][1] * h[2][2] - h[1][2] * h[2][1]) - h[0][1] * (h[1][0] * h[2][2] - h[1][2] * h[2][0]) + h[0][2] * (h[1][0] * h[2][1] - h[1][1] * h[2][0]);
    if det.abs() < 1e-30 { return [0.0; 3] }
    let column = |n: usize| {
        let mut m = h;
        for row in 0..3 { m[row][n] = d[row] }
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    [(column(0) / det) as f32, (column(1) / det) as f32, (column(2) / det) as f32]
}

/// Where an extremum found at a pixel of a layer really lies, between pixels and between layers; none when it
/// wanders off, has too little contrast or lies along an edge.
fn settle(dog: &[Gray], mut layer: usize, mut r: usize, mut c: usize) -> Option<(usize, usize, usize, [f32; 3], f32)> {
    const SCALE: f32 = 1.0 / 255.0;
    let (w, h) = (dog[0].w, dog[0].h);
    let mut shift = [0.0f32; 3];
    let mut slope = [0.0f32; 3];
    let mut settled = false;
    for _ in 0..STEPS {
        let (img, prev, next) = (&dog[layer], &dog[layer - 1], &dog[layer + 1]);
        slope = [(img.at(c + 1, r) - img.at(c - 1, r)) * SCALE * 0.5, (img.at(c, r + 1) - img.at(c, r - 1)) * SCALE * 0.5, (next.at(c, r) - prev.at(c, r)) * SCALE * 0.5];
        let twice = img.at(c, r) * 2.0;
        let dxx = (img.at(c + 1, r) + img.at(c - 1, r) - twice) * SCALE;
        let dyy = (img.at(c, r + 1) + img.at(c, r - 1) - twice) * SCALE;
        let dss = (next.at(c, r) + prev.at(c, r) - twice) * SCALE;
        let dxy = (img.at(c + 1, r + 1) - img.at(c - 1, r + 1) - img.at(c + 1, r - 1) + img.at(c - 1, r - 1)) * SCALE * 0.25;
        let dxs = (next.at(c + 1, r) - next.at(c - 1, r) - prev.at(c + 1, r) + prev.at(c - 1, r)) * SCALE * 0.25;
        let dys = (next.at(c, r + 1) - next.at(c, r - 1) - prev.at(c, r + 1) + prev.at(c, r - 1)) * SCALE * 0.25;
        let moved = solve([[dxx, dxy, dxs], [dxy, dyy, dys], [dxs, dys, dss]], slope);
        shift = [-moved[0], -moved[1], -moved[2]];
        if shift.iter().all(|v| v.abs() < 0.5) {
            settled = true;
            break;
        }
        if shift.iter().any(|v| !v.is_finite() || v.abs() > 1e6) { return None }
        let (to_c, to_r, to_layer) = (c as isize + shift[0].round() as isize, r as isize + shift[1].round() as isize, layer as isize + shift[2].round() as isize);
        if to_layer < 1 || to_layer > LAYERS as isize || to_c < BORDER as isize || to_c >= (w - BORDER) as isize || to_r < BORDER as isize || to_r >= (h - BORDER) as isize { return None }
        (c, r, layer) = (to_c as usize, to_r as usize, to_layer as usize);
    }
    if !settled { return None }
    let img = &dog[layer];
    let contrast = img.at(c, r) * SCALE + 0.5 * (slope[0] * shift[0] + slope[1] * shift[1] + slope[2] * shift[2]);
    if contrast.abs() * (LAYERS as f32) < CONTRAST { return None }
    // Along an edge the brightness curves one way only.
    let twice = img.at(c, r) * 2.0;
    let dxx = (img.at(c + 1, r) + img.at(c - 1, r) - twice) * SCALE;
    let dyy = (img.at(c, r + 1) + img.at(c, r - 1) - twice) * SCALE;
    let dxy = (img.at(c + 1, r + 1) - img.at(c - 1, r + 1) - img.at(c + 1, r - 1) + img.at(c - 1, r - 1)) * SCALE * 0.25;
    let (trace, det) = (dxx + dyy, dxx * dyy - dxy * dxy);
    if det <= 0.0 || trace * trace * EDGE >= (EDGE + 1.0) * (EDGE + 1.0) * det { return None }
    Some((layer, r, c, shift, contrast.abs()))
}

/// Which ways the brightness slopes around a point, counted in `DIRECTIONS`, the near slopes for more.
fn directions(img: &Gray, (c, r): (usize, usize), radius: isize, sigma: f32) -> [f32; DIRECTIONS] {
    let mut raw = [0.0f32; DIRECTIONS];
    let fall = -1.0 / (2.0 * sigma * sigma);
    for i in -radius..=radius {
        let y = r as isize + i;
        if y <= 0 || y >= img.h as isize - 1 { continue }
        for j in -radius..=radius {
            let x = c as isize + j;
            if x <= 0 || x >= img.w as isize - 1 { continue }
            let (x, y) = (x as usize, y as usize);
            let (dx, dy) = (img.at(x + 1, y) - img.at(x - 1, y), img.at(x, y - 1) - img.at(x, y + 1));
            let weight = (((i * i + j * j) as f32) * fall).exp();
            let bin = (direction(dy, dx) * DIRECTIONS as f32 / 360.0).round() as usize % DIRECTIONS;
            raw[bin] += weight * dx.hypot(dy);
        }
    }
    let at = |n: isize| raw[n.rem_euclid(DIRECTIONS as isize) as usize];
    let mut smooth = [0.0f32; DIRECTIONS];
    for (n, value) in smooth.iter_mut().enumerate() {
        let n = n as isize;
        *value = (at(n - 2) + at(n + 2)) / 16.0 + (at(n - 1) + at(n + 1)) * 4.0 / 16.0 + at(n) * 6.0 / 16.0;
    }
    smooth
}

/// A point described: the slopes around it, counted by cell and by direction from the point's own.
fn describe(img: &Gray, x: f32, y: f32, angle: f32, scale: f32) -> [u8; DIMS] {
    const D: i32 = CELLS as i32;
    const N: i32 = BINS as i32;
    const SIDE: usize = CELLS + 2;
    const DEEP: usize = BINS + 2;
    let (px, py) = (x.round() as i32, y.round() as i32);
    let (rows, cols) = (img.h as i32, img.w as i32);
    let width = 3.0 * scale;
    let radius = ((width * std::f32::consts::SQRT_2 * (D + 1) as f32 * 0.5).round() as i32).min(((rows * rows + cols * cols) as f32).sqrt() as i32);
    let (cos, sin) = (angle.to_radians().cos() / width, angle.to_radians().sin() / width);
    let fall = -1.0 / (D * D) as f32 * 2.0;
    let mut hist = [0.0f32; SIDE * SIDE * DEEP];
    for i in -radius..=radius {
        let r = py + i;
        if r <= 0 || r >= rows - 1 { continue }
        for j in -radius..=radius {
            let c = px + j;
            if c <= 0 || c >= cols - 1 { continue }
            let (c_rot, r_rot) = (j as f32 * cos - i as f32 * sin, j as f32 * sin + i as f32 * cos);
            let (rbin, cbin) = (r_rot + D as f32 / 2.0 - 0.5, c_rot + D as f32 / 2.0 - 0.5);
            if rbin <= -1.0 || rbin >= D as f32 || cbin <= -1.0 || cbin >= D as f32 { continue }
            let (c, r) = (c as usize, r as usize);
            let (dx, dy) = (img.at(c + 1, r) - img.at(c - 1, r), img.at(c, r - 1) - img.at(c, r + 1));
            let mag = dx.hypot(dy) * ((c_rot * c_rot + r_rot * r_rot) * fall).exp();
            let obin = (direction(dy, dx) - angle) * N as f32 / 360.0;
            let (r0, c0, o0) = (rbin.floor(), cbin.floor(), obin.floor());
            let (fr, fc, fo) = (rbin - r0, cbin - c0, obin - o0);
            let o0 = (o0 as i32).rem_euclid(N) as usize;
            // Shared between the two nearest cells each way and the two nearest directions.
            let (r1, c1, o1) = (mag * fr, fc, fo);
            let r0v = mag - r1;
            let (rc11, rc01) = (r1 * c1, r0v * c1);
            let (rc10, rc00) = (r1 - rc11, r0v - rc01);
            let at = ((r0 as i32 + 1) as usize * SIDE + (c0 as i32 + 1) as usize) * DEEP + o0;
            hist[at] += rc00 - rc00 * o1;
            hist[at + 1] += rc00 * o1;
            hist[at + DEEP] += rc01 - rc01 * o1;
            hist[at + DEEP + 1] += rc01 * o1;
            hist[at + SIDE * DEEP] += rc10 - rc10 * o1;
            hist[at + SIDE * DEEP + 1] += rc10 * o1;
            hist[at + (SIDE + 1) * DEEP] += rc11 - rc11 * o1;
            hist[at + (SIDE + 1) * DEEP + 1] += rc11 * o1;
        }
    }
    // The directions go round: what was counted past the last is the first's.
    let mut desc = [0.0f32; DIMS];
    for i in 0..CELLS {
        for j in 0..CELLS {
            let at = ((i + 1) * SIDE + (j + 1)) * DEEP;
            hist[at] += hist[at + BINS];
            hist[at + 1] += hist[at + BINS + 1];
            desc[(i * CELLS + j) * BINS..(i * CELLS + j + 1) * BINS].copy_from_slice(&hist[at..at + BINS]);
        }
    }
    // No one strong slope (a frame line) decides the whole: each number is held under a fifth of the length.
    let limit = desc.iter().map(|v| v * v).sum::<f32>().sqrt() * 0.2;
    for value in desc.iter_mut() { *value = value.min(limit) }
    let by = 512.0 / desc.iter().map(|v| v * v).sum::<f32>().sqrt().max(f32::EPSILON);
    let mut out = [0u8; DIMS];
    for (to, value) in out.iter_mut().zip(desc) { *to = (value * by).round().clamp(0.0, 255.0) as u8 }
    out
}

/// The points of a picture, the `most` with the most contrast, each with its description.
pub fn features(gray: &Gray, most: usize) -> Features {
    if gray.w < 8 || gray.h < 8 { return Features::default() }
    // The finest points lie between the pixels of the picture as it is: it is doubled first, and blurred to the
    // first octave's blur (a picture as it comes counts as blurred by half a pixel already).
    let mut base = gray.resized(gray.w * 2, gray.h * 2).blurred((SIGMA * SIGMA - 1.0).max(0.01).sqrt());
    let octaves = (((base.w.min(base.h) as f32).log2() - 2.0).round() as isize + 1).max(1) as usize;
    let step = 2f32.powf(1.0 / LAYERS as f32);
    let blurs: Vec<f32> = (1..LAYERS + 3).map(|i| {
        let before = step.powi(i as i32 - 1) * SIGMA;
        ((before * step).powi(2) - before * before).sqrt()
    }).collect();
    let mut keys: Vec<Key> = vec![];
    let mut kept: Vec<(usize, Vec<Gray>)> = vec![];
    for octave in 0..octaves {
        if base.w <= 2 * BORDER + 2 || base.h <= 2 * BORDER + 2 { break }
        let mut gauss = vec![base];
        for blur in &blurs {
            let next = gauss[gauss.len() - 1].blurred(*blur);
            gauss.push(next);
        }
        let dog: Vec<Gray> = gauss.windows(2).map(|pair| Gray { w: pair[0].w, h: pair[0].h, px: pair[1].px.iter().zip(&pair[0].px).map(|(b, a)| b - a).collect() }).collect();
        let (w, h) = (dog[0].w, dog[0].h);
        let before = keys.len();
        for layer in 1..=LAYERS {
            let (img, prev, next) = (&dog[layer], &dog[layer - 1], &dog[layer + 1]);
            for r in BORDER..h - BORDER {
                for c in BORDER..w - BORDER {
                    let value = img.px[r * w + c];
                    if value == 0.0 { continue }
                    // The most, or the least, of its 26 neighbours in place and in scale.
                    let mut extreme = true;
                    'around: for near in [img, prev, next] {
                        for y in r - 1..=r + 1 {
                            let row = &near.px[y * w + c - 1..y * w + c + 2];
                            if (value > 0.0 && row.iter().any(|v| *v > value)) || (value < 0.0 && row.iter().any(|v| *v < value)) {
                                extreme = false;
                                break 'around;
                            }
                        }
                    }
                    if !extreme { continue }
                    let Some((layer, r, c, shift, contrast)) = settle(&dog, layer, r, c) else { continue };
                    let scale = SIGMA * 2f32.powf((layer as f32 + shift[2]) / LAYERS as f32);
                    let hist = directions(&gauss[layer], (c, r), (4.5 * scale).round() as isize, 1.5 * scale);
                    let peak = hist.iter().fold(0.0f32, |most, v| most.max(*v)) * 0.8;
                    // A point with two strong directions is two points.
                    for n in 0..DIRECTIONS {
                        let (left, right) = (hist[(n + DIRECTIONS - 1) % DIRECTIONS], hist[(n + 1) % DIRECTIONS]);
                        if hist[n] > left && hist[n] > right && hist[n] >= peak {
                            let bin = (n as f32 + 0.5 * (left - right) / (left - 2.0 * hist[n] + right)).rem_euclid(DIRECTIONS as f32);
                            keys.push(Key { octave, layer, x: c as f32 + shift[0], y: r as f32 + shift[1], at: (c, r), scale, contrast, angle: bin * 360.0 / DIRECTIONS as f32 });
                        }
                    }
                }
            }
        }
        // The next octave begins at the layer blurred twice as much, every other pixel of it.
        base = gauss[LAYERS].halved();
        if keys.len() > before { kept.push((octave, gauss)) }
    }
    keys.sort_by(|a, b| b.contrast.total_cmp(&a.contrast));
    keys.truncate(most);
    let mut found = Features { points: Vec::with_capacity(keys.len()), descs: Vec::with_capacity(keys.len() * DIMS) };
    for key in &keys {
        let Some((_, gauss)) = kept.iter().find(|(octave, _)| *octave == key.octave) else { continue };
        let _ = key.at;
        // An octave's pixel is two to the octave of the doubled picture's, which are half the picture's own.
        let by = (1u32 << key.octave) as f32 * 0.5;
        found.points.push([key.x * by, key.y * by]);
        found.descs.extend_from_slice(&describe(&gauss[key.layer], key.x, key.y, key.angle, key.scale));
    }
    found
}

/// The four views a picture is compared in: as it is, mirrored, inverted, and both.
pub const VIEWS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

/// The description the same point has in the picture mirrored (left and right changed over), inverted (light and
/// dark changed over), or both. Inverting turns every slope, and the point's own direction with it: the cells
/// change places through the middle and the directions stay. Mirroring turns the point's frame over: the rows of
/// cells change places and the directions run the other way round.
pub fn viewed(desc: &[u8], mirrored: bool, inverted: bool) -> [u8; DIMS] {
    let mut out = [0u8; DIMS];
    for i in 0..CELLS {
        for j in 0..CELLS {
            for k in 0..BINS {
                let (si, sj, sk) = match (mirrored, inverted) {
                    (false, false) => (i, j, k),
                    (false, true) => (CELLS - 1 - i, CELLS - 1 - j, k),
                    (true, false) => (CELLS - 1 - i, j, (BINS - k) % BINS),
                    (true, true) => (i, CELLS - 1 - j, (BINS - k) % BINS),
                };
                out[(i * CELLS + j) * BINS + k] = desc[(si * CELLS + sj) * BINS + sk];
            }
        }
    }
    out
}

/// The products of two descriptions' numbers, summed; of a description with itself, its length squared. How far
/// apart two are, squared, is `product(a, a) + product(b, b) - 2 * product(a, b)`: the sum of the squared
/// differences to the last digit, since all of it is whole numbers and none can overflow (128 products of two
/// bytes come to 8.4 million at most).
///
/// Nearly all the time of comparing two pictures is spent in here, so it is written for the compiler to make into
/// the processor's own instructions for such sums, 16 places at a time. One sum over all 128 does as well on Apple
/// Silicon, but for x86-64 the compiler then takes 4 bytes at a time and leaves its instruction for this unused.
#[inline]
pub fn product(a: &[u8; DIMS], b: &[u8; DIMS]) -> u32 {
    let mut sum = 0u32;
    for (x, y) in a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0) {
        sum += x.iter().zip(y).map(|(x, y)| *x as u32 * *y as u32).sum::<u32>();
    }
    sum
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up picture with things to find in it: blobs of every size on an uneven ground, the same for the same seed.
    pub(crate) fn textured(w: usize, h: usize, seed: u64) -> Gray {
        let mut state = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f32 / (1u64 << 53) as f32
        };
        let mut gray = Gray { w, h, px: vec![90.0; w * h] };
        for _ in 0..(w * h / 260).max(12) {
            let (cx, cy, radius, tone) = (next() * w as f32, next() * h as f32, 2.0 + next() * 9.0, (next() - 0.5) * 220.0);
            let (x0, x1, y0, y1) = ((cx - 3.0 * radius).max(0.0) as usize, ((cx + 3.0 * radius) as usize).min(w - 1), (cy - 3.0 * radius).max(0.0) as usize, ((cy + 3.0 * radius) as usize).min(h - 1));
            let squeeze = 0.5 + next();
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let (dx, dy) = ((x as f32 - cx) / radius, (y as f32 - cy) / (radius * squeeze));
                    gray.px[y * w + x] += tone * (-(dx * dx + dy * dy) / 2.0).exp();
                }
            }
        }
        for value in gray.px.iter_mut() { *value = (*value + (next() - 0.5) * 6.0).clamp(0.0, 255.0) }
        gray
    }

    /// How far apart two descriptions are, squared, by its definition: what the quicker way by `product` is held to.
    pub(crate) fn apart(a: &[u8; DIMS], b: &[u8; DIMS]) -> u32 {
        a.iter().zip(b).map(|(x, y)| (*x as i32 - *y as i32).pow(2) as u32).sum()
    }

    /// For each point of `a`, the nearest of `b` when it is clearly nearer than the second nearest.
    fn pairs(a: &Features, b: &[u8]) -> Vec<(usize, usize)> {
        let mut found = vec![];
        for (n, desc) in a.descs.as_chunks::<DIMS>().0.iter().enumerate() {
            let mut best = (u32::MAX, u32::MAX, 0);
            for (m, other) in b.as_chunks::<DIMS>().0.iter().enumerate() {
                let far = apart(desc, other);
                if far < best.0 { best = (far, best.0, m) } else if far < best.1 { best.1 = far }
            }
            if (best.0 as f32) < 0.5625 * best.1 as f32 { found.push((n, best.2)) }
        }
        found
    }

    #[test]
    fn a_picture_has_points_and_a_flat_one_has_none() {
        let gray = textured(160, 120, 7);
        let found = features(&gray, 2000);
        assert!(found.len() > 40, "{}", found.len());
        assert_eq!(found.descs.len(), found.len() * DIMS);
        assert!(found.points.iter().all(|[x, y]| *x >= 0.0 && *x < 160.0 && *y >= 0.0 && *y < 120.0));
        assert!(features(&Gray { w: 80, h: 80, px: vec![128.0; 6400] }, 2000).is_empty());
        assert!(features(&gray, 50).len() <= 50);
    }

    #[test]
    fn a_shifted_copy_has_the_same_points_where_they_went() {
        let gray = textured(220, 160, 3);
        let (whole, part) = (features(&gray, 2000), features(&gray.cut([40, 30, 200, 150]), 2000));
        let matched = pairs(&part, &whole.descs);
        assert!(matched.len() > 40, "{}", matched.len());
        let right = matched.iter().filter(|(n, m)| (part.points[*n][0] + 40.0 - whole.points[*m][0]).abs() < 1.5 && (part.points[*n][1] + 30.0 - whole.points[*m][1]).abs() < 1.5).count();
        assert!(right * 10 >= matched.len() * 9, "{right} of {}", matched.len());
    }

    #[test]
    fn a_view_is_described_by_the_same_numbers_in_another_order() {
        let gray = textured(200, 150, 11);
        let plain = features(&gray, 2000);
        for (mirrored, inverted) in [(false, true), (true, false), (true, true)] {
            let mut view = if mirrored { gray.mirrored() } else { gray.clone() };
            if inverted { view = view.inverted() }
            let direct = features(&view, 2000);
            let derived: Vec<u8> = plain.descs.as_chunks::<DIMS>().0.iter().flat_map(|desc| viewed(desc, mirrored, inverted)).collect();
            let matched = pairs(&direct, &derived);
            assert!(matched.len() * 2 > direct.len(), "{mirrored} {inverted}: {} of {}", matched.len(), direct.len());
            // The point itself is where the view puts it.
            let right = matched.iter().filter(|(n, m)| {
                let [x, y] = plain.points[*m];
                let x = if mirrored { 199.0 - x } else { x };
                (direct.points[*n][0] - x).abs() < 1.5 && (direct.points[*n][1] - y).abs() < 1.5
            }).count();
            assert!(right * 10 >= matched.len() * 9, "{mirrored} {inverted}: {right} of {}", matched.len());
            // And without the change of order the views do not match.
            assert!(pairs(&direct, &plain.descs).len() * 4 < matched.len(), "{mirrored} {inverted}");
        }
        assert_eq!(viewed(&viewed(&plain.descs[..DIMS], true, true), true, true), plain.descs[..DIMS]);
    }
}
