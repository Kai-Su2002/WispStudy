//! The pages of a PDF as pictures: for a model that reads a file whose pages
//! give no text, and for the system's own recognition (`sight`). Drawn with
//! hayro, the renderer the window shows pages with, so `wisp` draws what the
//! window draws.

use hayro::hayro_interpret::{InterpreterSettings, RenderContent, TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{PixmapSettings, RenderCache, RenderSettings, render, render_into};
use std::path::Path;

/// A page as it was drawn: its pixels (RGBA, on white, so every one is opaque) and the page's size in points.
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub size: (f32, f32),
}

/// Draw the pages of a PDF that `wanted` names (from 0), `limit` at the most, each `scale(width, height)`
/// pixels to the point, and hand each to `each` with its number; how many pages the file has. A page is let
/// go of before the next is drawn. What `each` refuses stops the file.
pub fn draw(data: Vec<u8>, wanted: impl Fn(usize) -> bool, limit: usize, scale: impl Fn(f32, f32) -> f32, each: &mut dyn FnMut(usize, Drawn) -> Result<(), String>) -> Result<usize, String> {
    drawn(data, RenderContent::all(), wanted, limit, scale, each)
}

/// The same without what was laid on the pages after they were printed: the highlights, notes and strokes of a reader.
pub fn draw_unmarked(data: Vec<u8>, wanted: impl Fn(usize) -> bool, limit: usize, scale: impl Fn(f32, f32) -> f32, each: &mut dyn FnMut(usize, Drawn) -> Result<(), String>) -> Result<usize, String> {
    drawn(data, RenderContent::PAGE, wanted, limit, scale, each)
}

fn drawn(data: Vec<u8>, render_content: RenderContent, wanted: impl Fn(usize) -> bool, limit: usize, scale: impl Fn(f32, f32) -> f32, each: &mut dyn FnMut(usize, Drawn) -> Result<(), String>) -> Result<usize, String> {
    let pdf = Pdf::new(data).map_err(|err| format!("无法解析这个 PDF（{err:?}）。"))?;
    let (cache, interpreter, settings) = (RenderCache::new(), InterpreterSettings { render_content, ..Default::default() }, RenderSettings::default());
    let count = pdf.pages().len();
    for (index, page) in pdf.pages().iter().enumerate().filter(|(index, _)| wanted(*index)).take(limit) {
        let (w, h) = page.render_dimensions();
        let scale = scale(w, h);
        let pixmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(page, &cache, &interpreter, &settings, &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE }))).map_err(|_| "这个 PDF 的页面画不出来。".to_string())?;
        each(index, Drawn { width: pixmap.width() as u32, height: pixmap.height() as u32, rgba: pixmap.data_as_u8_slice().to_vec(), size: (w, h) })?;
    }
    Ok(count)
}

/// The pixels `[left, top, right, bottom]` of a page as it is drawn whole `scale` pixels to the point and turned
/// `turn` quarter turns clockwise, drawn by themselves on white, and upright: turned as the whole page's picture
/// is turned, they are those pixels. The page is moved by the part's corner onto a pixmap of the part's size, so
/// each pixel is the very one the whole page has there. The window's PDF view draws so the part of a page in view
/// where the whole page at that scale would be too large a picture. Drawn upright, its text is hinted as the whole
/// page's is: hayro hints no glyph drawn on its side.
pub fn draw_part<'a>(page: &'a Page<'a>, cache: &RenderCache<'a>, interpreter: &InterpreterSettings, settings: &RenderSettings, scale: f32, turn: u8, [left, top, right, bottom]: [u32; 4]) -> Pixmap {
    let (w, h) = page.render_dimensions();
    let (s, w, h) = (scale as f64, w as f64 * scale as f64, h as f64 * scale as f64);
    let (x0, y0, x1, y1) = (left as f64, top as f64, right as f64, bottom as f64);
    let (across, down) = (right.saturating_sub(left), bottom.saturating_sub(top));
    // Where the part's corner is on the page upright, in its pixels, and how wide and high the part is there: the
    // window's `turned_point` undone.
    let (corner, across, down) = match turn % 4 {
        1 => ((y0, h - x1), down, across),
        2 => ((w - x1, h - y1), across, down),
        3 => ((w - y1, x0), down, across),
        _ => ((x0, y0), across, down),
    };
    let transform = Affine::translate((-corner.0, -corner.1)) * Affine::scale(s) * page.initial_transform(true).to_kurbo();
    let side = |n: u32| n.clamp(1, u16::MAX as u32) as u16;
    let mut ctx = RenderContext::new(side(across), side(down));
    render_into(page, cache, interpreter, settings, &mut ctx, transform);
    ctx.flush();
    let mut pixmap = Pixmap::new(ctx.width(), ctx.height());
    ctx.render_with(&mut pixmap, &mut Resources::default(), RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() });
    pixmap
}

/// A drawn page as a PNG without its transparency: on white, the colour kept is the colour itself.
pub fn png(drawn: Drawn) -> Result<Vec<u8>, String> {
    let picture = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba).ok_or("这个 PDF 的页面画不出来。")?;
    let mut png = vec![];
    image::DynamicImage::ImageRgba8(picture).to_rgb8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|err| format!("页面图像写不出来：{err}"))?;
    Ok(png)
}

/// The pages of a PDF from `skip` on, at most `limit` of them, as PNG
/// pictures for a model to read a file that gives no text of its own, and
/// how many pages the file has. One and a half pixels per point: enough
/// to read print by, and small enough to send.
pub fn pictures(path: &Path, skip: usize, limit: usize) -> Result<(Vec<Vec<u8>>, usize), String> {
    pictures_of(path, |index| index >= skip, limit)
}

/// Pictures of these pages (from 0) of a PDF, in order: pages read again.
pub fn pictures_at(path: &Path, at: &[usize]) -> Result<Vec<Vec<u8>>, String> {
    let (pictures, _) = pictures_of(path, |index| at.contains(&index), at.len())?;
    if pictures.len() != at.len() { return Err("要读的页面不在这个 PDF 里。".into()) }
    Ok(pictures)
}

fn pictures_of(path: &Path, wanted: impl Fn(usize) -> bool, limit: usize) -> Result<(Vec<Vec<u8>>, usize), String> {
    let data = std::fs::read(path).map_err(|err| format!("无法读取文件：{err}"))?;
    let mut out = vec![];
    let count = draw(data, wanted, limit, |w, h| 1.5_f32.min(2000. / w.max(h).max(1.)), &mut |_, drawn| {
        out.push(png(drawn)?);
        Ok(())
    })?;
    if out.is_empty() { return Err("这个 PDF 没有页面。".into()) }
    Ok((out, count))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PDF of one page a text, each line of a text set under the one before it in Helvetica.
    pub(crate) fn pdf_saying(pages: &[&[&str]]) -> Vec<u8> {
        let mut objects: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into(), String::new(), "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()];
        let mut kids = vec![];
        for lines in pages {
            let text: String = lines.iter().enumerate().map(|(n, line)| format!("BT /F1 14 Tf 72 {} Td ({line}) Tj ET\n", 700 - n * 24)).collect();
            objects.push(format!("<< /Length {} >>\nstream\n{text}endstream", text.len()));
            objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", objects.len()));
            kids.push(format!("{} 0 R", objects.len()));
        }
        objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len());
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![];
        for (n, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", n + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets { out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes()) }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    /// A PDF of these objects (the first the catalog), numbered from 1 in order.
    fn pdf_of(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![];
        for (n, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", n + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets { out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes()) }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    #[test]
    fn a_highlight_painted_opaque_leaves_the_words_under_it_to_be_read() {
        // Ink on the page, and over it and round it two marks whose appearance paints an opaque colour without
        // saying how it blends (as Zotero writes a highlight, #521): a highlight, and a square.
        let stream = |body: &str, extra: &str| format!("<< /Type /XObject /Subtype /Form /BBox [0 0 100 100]{extra} /Length {} >>\nstream\n{body}\nendstream", body.len());
        let ink = "0 0 0 rg 100 600 100 40 re f 100 300 100 40 re f";
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [5 0 R 7 0 R] >>".to_string(),
            format!("<< /Length {} >>\nstream\n{ink}\nendstream", ink.len()),
            "<< /Type /Annot /Subtype /Highlight /Rect [50 550 350 690] /QuadPoints [50 690 350 690 50 550 350 550] /C [1 1 0] /AP << /N 6 0 R >> >>".to_string(),
            stream("1 1 0 rg 0 0 100 100 re f", ""),
            "<< /Type /Annot /Subtype /Square /Rect [50 250 350 390] /AP << /N 8 0 R >> >>".to_string(),
            stream("0 0 1 rg 0 0 100 100 re f", ""),
        ];
        let mut pixels = vec![];
        draw(pdf_of(&objects), |_| true, 1, |_, _| 1., &mut |_, drawn| {
            // A point of the page, from its bottom left as the PDF counts.
            let at = |x: usize, y: usize| { let i = ((792 - y) * drawn.width as usize + x) * 4; [drawn.rgba[i], drawn.rgba[i + 1], drawn.rgba[i + 2]] };
            pixels = vec![at(150, 620), at(300, 660), at(150, 320), at(300, 360)];
            Ok(())
        }).unwrap();
        // Under the highlight the ink stays black and the paper beside it turns yellow; the square still covers what it covers.
        assert!(pixels[0].iter().all(|c| *c < 40), "{pixels:?}");
        assert!(pixels[1][0] > 220 && pixels[1][1] > 220 && pixels[1][2] < 40, "{pixels:?}");
        assert_eq!((pixels[2], pixels[3]), ([0, 0, 255], [0, 0, 255]));
    }

    #[test]
    fn pages_are_drawn_as_pictures() {
        let pdf = pdf_saying(&[&["Root hairs"], &["Shoots"], &["Leaves"]]);
        // Every page asked for, at the scale asked for, with ink on it; and how many the file has.
        let mut seen = vec![];
        let count = draw(pdf.clone(), |index| index != 1, 5, |_, _| 2., &mut |index, drawn| {
            let inked = drawn.rgba.as_chunks::<4>().0.iter().filter(|pixel| pixel[0] < 128).count();
            seen.push((index, drawn.width, drawn.height, drawn.size, inked > 50, drawn.rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)));
            Ok(())
        }).unwrap();
        assert_eq!((count, seen), (3, vec![(0, 1224, 1584, (612., 792.), true, true), (2, 1224, 1584, (612., 792.), true, true)]));
        // What `each` refuses stops the file; a file that is no PDF says so.
        assert_eq!(draw(pdf.clone(), |_| true, 5, |_, _| 1., &mut |_, _| Err("够了".into())), Err("够了".to_string()));
        assert!(draw(b"not a pdf".to_vec(), |_| true, 5, |_, _| 1., &mut |_, _| Ok(())).unwrap_err().contains("无法解析"));
        // As files for a model: from a page on, or the pages named, each a PNG.
        let path = std::env::temp_dir().join(format!("wisp-pages-{}.pdf", std::process::id()));
        std::fs::write(&path, &pdf).unwrap();
        let (drawn, count) = pictures(&path, 1, 40).unwrap();
        assert_eq!((drawn.len(), count), (2, 3));
        assert!(drawn.iter().all(|png| png.starts_with(b"\x89PNG")));
        assert_eq!(image::load_from_memory(&drawn[0]).map(|picture| (picture.width(), picture.height())).ok(), Some((918, 1188)));
        assert_eq!(pictures_at(&path, &[2]).unwrap().len(), 1);
        assert!(pictures_at(&path, &[7]).is_err() && pictures(&path, 9, 40).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_page_is_drawn_with_a_readers_marks_and_without() {
        // A highlight over the upper half of a page with one black square in the lower.
        let objects = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Annots [5 0 R] >>",
            "<< /Length 21 >>\nstream\n0 g 10 10 20 20 re f\n\nendstream",
            "<< /Type /Annot /Subtype /Highlight /Rect [0 50 100 100] /C [1 1 0] /F 4 /AP << /N 6 0 R >> >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 50 100 100] /Length 25 >>\nstream\n1 1 0 rg 0 50 100 50 re f\n\nendstream"];
        let (mut pdf, mut offsets) = (String::from("%PDF-1.4\n"), vec![]);
        for (n, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
        }
        let start = pdf.len();
        pdf += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets { pdf += &format!("{offset:010} 00000 n \n") }
        pdf += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1);
        let mut seen: Vec<[[u8; 3]; 2]> = vec![];
        let mut see = |_: usize, drawn: Drawn| {
            let at = |x: usize, y: usize| { let pixel = &drawn.rgba[(y * drawn.width as usize + x) * 4..]; [pixel[0], pixel[1], pixel[2]] };
            seen.push([at(50, 25), at(20, 80)]);
            Ok(())
        };
        draw(pdf.clone().into_bytes(), |_| true, 1, |_, _| 1., &mut see).unwrap();
        draw_unmarked(pdf.into_bytes(), |_| true, 1, |_, _| 1., &mut see).unwrap();
        assert_eq!(seen, vec![[[255, 255, 0], [0, 0, 0]], [[255, 255, 255], [0, 0, 0]]]);
    }

    #[test]
    fn a_part_of_a_page_is_drawn_as_the_whole_page_has_it() {
        let pdf = Pdf::new(pdf_saying(&[&["Root hairs grow at their tips", "by a flux of vesicles", "and of calcium"]])).unwrap();
        let page = &pdf.pages()[0];
        let (cache, interpreter, settings) = (RenderCache::new(), InterpreterSettings::default(), RenderSettings::default());
        let scale = 3.;
        let whole = render(page, &cache, &interpreter, &settings, &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE });
        // The pixel at (x, y) of a picture `w` by `h` turned so many quarter turns clockwise, as the window turns its pictures.
        let turned = |pixels: &[u8], (w, h): (usize, usize), turn: u8, (x, y): (usize, usize)| -> [u8; 4] {
            let (x, y) = match turn { 1 => (y, h - 1 - x), 2 => (w - 1 - x, h - 1 - y), 3 => (w - 1 - y, x), _ => (x, y) };
            pixels[(y * w + x) * 4..][..4].try_into().unwrap()
        };
        let size = (whole.width() as usize, whole.height() as usize);
        // The three lines stand between 72 and 300 points across and 78 and 140 down; each part takes them in as turned.
        for (turn, rect) in [(0, [150, 200, 950, 450]), (1, [1900, 150, 2200, 950]), (2, [900, 1900, 1650, 2200]), (3, [200, 900, 450, 1650])] {
            let part = draw_part(page, &cache, &interpreter, &settings, scale, turn, rect);
            let (across, down) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
            // Drawn upright: a quarter turn from the page as read, it is as wide as the part is high.
            let upright = (part.width() as usize, part.height() as usize);
            assert_eq!(upright, if turn % 2 == 1 { (down, across) } else { (across, down) });
            let (mut inked, mut apart, mut worst) = (0, 0, 0);
            for (x, y) in (0..down).flat_map(|y| (0..across).map(move |x| (x, y))) {
                let mine = turned(part.data_as_u8_slice(), upright, turn, (x, y));
                let theirs = turned(whole.data_as_u8_slice(), size, turn, (rect[0] as usize + x, rect[1] as usize + y));
                let off = mine.iter().zip(theirs).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0);
                if mine[0] < 128 { inked += 1 }
                if off > 2 { apart += 1 }
                worst = worst.max(off);
            }
            assert!(inked > 2000 && apart == 0, "turn {turn}: {inked} pixels inked, {apart} apart from the whole page's (by {worst} at most)");
        }
    }
}
