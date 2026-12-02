//! A picture as brightness: one number to a pixel, with the few things the image half of 核查 does to one
//! (resized, blurred, turned over, cut). Everything here is plain arithmetic on a `Vec<f32>`: no codec and no
//! picture library, so the engine stays what it was in size and the tests need no files.

/// A picture's brightness, row by row, 0 (black) to 255 (white).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<f32>,
}

/// A picture in the three readings the image half goes by: how light each pixel looks (what gutters are found
/// in), the strongest of its three colours (what is compared), and how far its colours are apart (how coloured
/// it is: 0 for a gray).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tones {
    pub luma: Gray,
    pub strongest: Gray,
    pub chroma: Gray,
}

impl Tones {
    /// Of pixels in red, green and blue.
    pub fn of(w: usize, h: usize, rgb: &[u8]) -> Tones {
        Tones { luma: Gray::luma(w, h, rgb), strongest: Gray::strongest(w, h, rgb), chroma: Gray { w, h, px: rgb.as_chunks::<3>().0.iter().take(w * h).map(|p| (p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) as f32).collect() } }
    }

    /// Of a gray picture: no colour in it.
    pub fn gray(gray: &Gray) -> Tones {
        Tones { luma: gray.clone(), strongest: gray.clone(), chroma: Gray::new(gray.w, gray.h) }
    }

    pub fn cut(&self, rect: [usize; 4]) -> Tones {
        Tones { luma: self.luma.cut(rect), strongest: self.strongest.cut(rect), chroma: self.chroma.cut(rect) }
    }
}

/// The weights of a Gaussian of `sigma`, to four sigmas each side.
fn kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 4.0).ceil().max(1.0) as isize;
    let mut weights: Vec<f32> = (-radius..=radius).map(|at| (-((at * at) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = weights.iter().sum();
    for weight in weights.iter_mut() { *weight /= sum }
    weights
}

/// A place past the edge, read as the picture mirrored there (the edge pixel itself not said twice).
fn mirror(at: isize, len: usize) -> usize {
    if len == 1 { return 0 }
    let period = 2 * (len as isize - 1);
    let at = at.rem_euclid(period);
    (if at >= len as isize { period - at } else { at }) as usize
}

impl Gray {
    pub fn new(w: usize, h: usize) -> Gray {
        Gray { w, h, px: vec![0.0; w * h] }
    }

    /// Of pixels in red, green and blue: the strongest of the three, so a stain shown in green reads as it does
    /// shown in magenta.
    pub fn strongest(w: usize, h: usize, rgb: &[u8]) -> Gray {
        Gray { w, h, px: rgb.as_chunks::<3>().0.iter().take(w * h).map(|p| p[0].max(p[1]).max(p[2]) as f32).collect() }
    }

    /// Of pixels in red, green and blue: how light each looks.
    pub fn luma(w: usize, h: usize, rgb: &[u8]) -> Gray {
        Gray { w, h, px: rgb.as_chunks::<3>().0.iter().take(w * h).map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as f32).collect() }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.px[y * self.w + x]
    }

    pub fn row(&self, y: usize) -> &[f32] {
        &self.px[y * self.w..(y + 1) * self.w]
    }

    /// The part inside a box, left and top in, right and bottom out.
    pub fn cut(&self, [x0, y0, x1, y1]: [usize; 4]) -> Gray {
        let (x1, y1) = (x1.min(self.w), y1.min(self.h));
        let (x0, y0) = (x0.min(x1), y0.min(y1));
        let mut px = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 { px.extend_from_slice(&self.px[y * self.w + x0..y * self.w + x1]) }
        Gray { w: x1 - x0, h: y1 - y0, px }
    }

    /// Left and right changed over.
    pub fn mirrored(&self) -> Gray {
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..self.h { px.extend(self.row(y).iter().rev()) }
        Gray { w: self.w, h: self.h, px }
    }

    /// Light and dark changed over.
    pub fn inverted(&self) -> Gray {
        Gray { w: self.w, h: self.h, px: self.px.iter().map(|v| 255.0 - v).collect() }
    }

    /// Rows and columns changed over.
    pub fn turned(&self) -> Gray {
        let mut px = Vec::with_capacity(self.px.len());
        for x in 0..self.w { for y in 0..self.h { px.push(self.at(x, y)) } }
        Gray { w: self.h, h: self.w, px }
    }

    /// Stretched so its darkest pixel is 0 and its lightest 255; one tone throughout stays as it is.
    pub fn stretched(&self) -> Gray {
        let (low, high) = self.px.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(*v), high.max(*v)));
        if high <= low { return Gray { w: self.w, h: self.h, px: vec![0.0; self.px.len()] } }
        let by = 255.0 / (high - low);
        Gray { w: self.w, h: self.h, px: self.px.iter().map(|v| (v - low) * by).collect() }
    }

    /// Along one line of `len` pixels made `to` long: for each new pixel the old ones it is made of, with their
    /// shares. Made longer it is read between two neighbours; made shorter, every old pixel it covers counts by
    /// how much of it is covered, so nothing between samples is skipped.
    fn shares(len: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
        let step = len as f32 / to as f32;
        (0..to).map(|at| {
            if step <= 1.0 {
                let place = ((at as f32 + 0.5) * step - 0.5).clamp(0.0, len as f32 - 1.0);
                let low = place.floor() as usize;
                let part = place - low as f32;
                if part <= 0.0 || low + 1 >= len { vec![(low.min(len - 1), 1.0)] } else { vec![(low, 1.0 - part), (low + 1, part)] }
            } else {
                let (from, until) = (at as f32 * step, ((at + 1) as f32 * step).min(len as f32));
                let mut parts = vec![];
                let mut n = from.floor() as usize;
                while (n as f32) < until && n < len {
                    let covered = (until.min(n as f32 + 1.0) - from.max(n as f32)).max(0.0);
                    if covered > 0.0 { parts.push((n, covered / (until - from))) }
                    n += 1;
                }
                if parts.is_empty() { parts.push((n.min(len - 1), 1.0)) }
                parts
            }
        }).collect()
    }

    pub fn resized(&self, w: usize, h: usize) -> Gray {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.w, self.h) || self.w == 0 || self.h == 0 { return self.clone() }
        let across = Gray::shares(self.w, w);
        let mut wide = vec![0.0f32; w * self.h];
        for y in 0..self.h {
            let row = self.row(y);
            for (x, parts) in across.iter().enumerate() { wide[y * w + x] = parts.iter().map(|(at, share)| row[*at] * share).sum() }
        }
        let down = Gray::shares(self.h, h);
        let mut px = vec![0.0f32; w * h];
        for (y, parts) in down.iter().enumerate() {
            let out = &mut px[y * w..(y + 1) * w];
            for (at, share) in parts {
                let row = &wide[at * w..(at + 1) * w];
                for x in 0..w { out[x] += row[x] * share }
            }
        }
        Gray { w, h, px }
    }

    /// Every other pixel of every other row.
    pub fn halved(&self) -> Gray {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h { for x in 0..w { px.push(self.at((x * 2).min(self.w - 1), (y * 2).min(self.h - 1))) } }
        Gray { w, h, px }
    }

    /// Blurred with a Gaussian of `sigma`, the picture read as mirrored past its edges.
    pub fn blurred(&self, sigma: f32) -> Gray {
        if sigma <= 0.0 || self.px.is_empty() { return self.clone() }
        let weights = kernel(sigma);
        let radius = (weights.len() / 2) as isize;
        let (w, h) = (self.w, self.h);
        // Along the rows: the middle of a row needs no mirroring, which is nearly all of it.
        let mut wide = vec![0.0f32; w * h];
        for y in 0..h {
            let row = self.row(y);
            let out = &mut wide[y * w..(y + 1) * w];
            for (x, value) in out.iter_mut().enumerate() {
                let x = x as isize;
                *value = if x >= radius && x + radius < w as isize {
                    weights.iter().zip(&row[(x - radius) as usize..=(x + radius) as usize]).map(|(weight, v)| weight * v).sum()
                } else {
                    weights.iter().enumerate().map(|(k, weight)| weight * row[mirror(x + k as isize - radius, w)]).sum()
                };
            }
        }
        // Down the columns, a whole row at a time.
        let mut px = vec![0.0f32; w * h];
        for y in 0..h {
            let out = &mut px[y * w..(y + 1) * w];
            for (k, weight) in weights.iter().enumerate() {
                let from = mirror(y as isize + k as isize - radius, h);
                let row = &wide[from * w..(from + 1) * w];
                for x in 0..w { out[x] += weight * row[x] }
            }
        }
        Gray { w, h, px }
    }

    /// How steeply the brightness changes at each pixel (Sobel's two differences taken together).
    pub fn slope(&self) -> Gray {
        let (w, h) = (self.w, self.h);
        let mut px = vec![0.0f32; w * h];
        let at = |x: isize, y: isize| self.px[mirror(y, h) * w + mirror(x, w)];
        for y in 0..h as isize {
            for x in 0..w as isize {
                let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
                let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)) - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
                px[y as usize * w + x as usize] = gx.hypot(gy);
            }
        }
        Gray { w, h, px }
    }

    /// What is left of each pixel once a slight blur is taken away: grain and sensor noise, and the sharpest edges.
    pub fn grain(&self) -> Gray {
        let blurred = self.blurred(1.2);
        Gray { w: self.w, h: self.h, px: self.px.iter().zip(&blurred.px).map(|(v, b)| v - b).collect() }
    }

    /// Read between pixels; nothing outside the picture.
    #[inline]
    pub fn between(&self, x: f32, y: f32) -> Option<f32> {
        if x < 0.0 || y < 0.0 || x > self.w as f32 - 1.0 || y > self.h as f32 - 1.0 { return None }
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let top = self.at(x0, y0) * (1.0 - fx) + self.at(x1, y0) * fx;
        let bottom = self.at(x0, y1) * (1.0 - fx) + self.at(x1, y1) * fx;
        Some(top * (1.0 - fy) + bottom * fy)
    }
}

/// The value a share `q` (0 to 1) of sorted values lie under, read between the two nearest.
pub fn quantile(sorted: &[f32], q: f32) -> f32 {
    if sorted.is_empty() { return 0.0 }
    let place = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f32;
    let low = place.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (sorted[high] - sorted[low]) * (place - low as f32)
}

pub fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    quantile(values, 0.5)
}

/// Pixels that touch, taken together: every true cell gets the number of its group (from 1), and how many cells
/// each group has. Cells touch along an edge, not at a corner.
pub fn groups(mask: &[bool], w: usize, h: usize) -> (Vec<u32>, Vec<usize>) {
    let mut labels = vec![0u32; w * h];
    let mut sizes = vec![];
    let mut stack = vec![];
    for start in 0..w * h {
        if !mask[start] || labels[start] != 0 { continue }
        let label = sizes.len() as u32 + 1;
        let mut size = 0;
        labels[start] = label;
        stack.push(start);
        while let Some(at) = stack.pop() {
            size += 1;
            let (x, y) = (at % w, at / w);
            let mut visit = |next: usize| if mask[next] && labels[next] == 0 { labels[next] = label; stack.push(next) };
            if x > 0 { visit(at - 1) }
            if x + 1 < w { visit(at + 1) }
            if y > 0 { visit(at - w) }
            if y + 1 < h { visit(at + w) }
        }
        sizes.push(size);
    }
    (labels, sizes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_made_smaller_keeps_its_mean_and_made_larger_its_ramp() {
        let ramp = Gray { w: 8, h: 2, px: (0..16).map(|n| (n % 8) as f32 * 10.0).collect() };
        let small = ramp.resized(4, 1);
        assert_eq!(small.px, vec![5.0, 25.0, 45.0, 65.0]);
        let large = ramp.resized(16, 2);
        assert_eq!((large.w, large.h), (16, 2));
        assert!(large.row(0).windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!((large.at(0, 0), large.at(15, 0)), (0.0, 70.0));
        // Not a whole number of pixels to one: each counts by what is covered of it.
        let odd = Gray { w: 3, h: 1, px: vec![0.0, 30.0, 60.0] }.resized(2, 1);
        assert!((odd.px[0] - 10.0).abs() < 1e-4 && (odd.px[1] - 50.0).abs() < 1e-4);
    }

    #[test]
    fn a_blur_keeps_a_flat_picture_flat_and_spreads_a_point() {
        let flat = Gray { w: 9, h: 7, px: vec![40.0; 63] };
        assert!(flat.blurred(1.6).px.iter().all(|v| (v - 40.0).abs() < 1e-3));
        let mut point = Gray::new(21, 21);
        point.px[10 * 21 + 10] = 100.0;
        let spread = point.blurred(2.0);
        assert!((spread.px.iter().sum::<f32>() - 100.0).abs() < 0.5);
        assert!(spread.at(10, 10) > spread.at(12, 10) && spread.at(12, 10) > spread.at(15, 10));
        assert!((spread.at(8, 10) - spread.at(12, 10)).abs() < 1e-4 && (spread.at(10, 8) - spread.at(12, 10)).abs() < 1e-4);
        assert!(flat.grain().px.iter().all(|v| v.abs() < 1e-3) && flat.slope().px.iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn views_of_a_picture() {
        let gray = Gray { w: 3, h: 2, px: vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0] };
        assert_eq!(gray.mirrored().px, vec![20.0, 10.0, 0.0, 50.0, 40.0, 30.0]);
        assert_eq!(gray.turned().px, vec![0.0, 30.0, 10.0, 40.0, 20.0, 50.0]);
        assert_eq!(gray.inverted().px[0], 255.0);
        assert_eq!(gray.stretched().px, vec![0.0, 51.0, 102.0, 153.0, 204.0, 255.0]);
        assert_eq!(gray.cut([1, 0, 3, 2]).px, vec![10.0, 20.0, 40.0, 50.0]);
        assert_eq!(gray.halved().px, vec![0.0]);
        assert_eq!((gray.between(0.5, 0.0), gray.between(1.0, 0.5), gray.between(2.5, 0.0)), (Some(5.0), Some(25.0), None));
        assert_eq!(Gray::strongest(1, 1, &[10, 200, 30]).px, vec![200.0]);
        assert_eq!(Gray::luma(1, 1, &[255, 255, 255]).px, vec![255.0]);
    }

    #[test]
    fn cells_that_touch_are_one_group() {
        let mask = [true, true, false, false, false, true, true, false, false].to_vec();
        let (labels, sizes) = groups(&mask, 3, 3);
        assert_eq!(sizes, vec![2, 1, 1]);
        assert_eq!(labels, vec![1, 1, 0, 0, 0, 2, 3, 0, 0]);
        assert_eq!(quantile(&[0.0, 10.0, 20.0, 30.0], 0.25), 7.5);
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
    }
}
