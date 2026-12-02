//! The text of a PDF's pages, read with hayro (the interpreter the preview
//! draws with) from where each glyph stands: glyphs become lines, lines
//! become paragraphs, and a blank line is put wherever the page shows a
//! break that plain text would lose: a larger gap, a change of size or
//! weight (a heading), a first-line indent, a jump to the next column. A
//! bold title that runs into its paragraph gets a line of its own, and the
//! raised citation numbers of a sentence are left out. `structure` reads
//! paragraphs and headings off that text.

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};
use hayro_interpret::{BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData, ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, SoftMask, TransformExt, interpret_page};

/// One glyph as the page draws it, in points from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub text: String,
    /// Where it starts and ends along the line.
    pub x0: f32,
    pub x1: f32,
    /// Its baseline.
    pub y: f32,
    /// The size of its font.
    pub size: f32,
    pub bold: bool,
}

/// What a page draws beside upright text: a picture, a filled shape, a line, or text set sideways (the
/// name along a figure's upright axis).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Picture,
    Fill,
    Line,
    Sideways,
}

/// One thing a page draws beside upright text: its box in points from the top left, as far as the clip in
/// force lets it show, and what it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawing {
    pub rect: [f32; 4],
    pub ink: Ink,
    /// Drawn in white, or in no colour at all: it is there and shows nothing on a white page (the ground
    /// under a figure, a mask over part of one).
    pub pale: bool,
    /// A path of upright and level strokes only: a rule, a box, a cell. What a table and a form are made of,
    /// and a figure seldom wholly.
    pub square: bool,
}

#[derive(Default)]
struct Marks {
    marks: Vec<Mark>,
    /// Glyphs the font gives no character for.
    unreadable: usize,
    /// Where the page draws something that is not upright text: the box of every picture, path and run of
    /// sideways text, as far as the clip in force lets it show. Read only when asked for (`shapes`), since
    /// most readers want the text alone.
    shapes: Option<Vec<Drawing>>,
    /// The clips in force, each within the one before it; `None` is one that lets nothing through.
    clips: Vec<Option<Rect>>,
    /// The page's size in points.
    page: (f64, f64),
}

/// The part of a box a clip lets show; none when they do not meet. A line (no width or no height) is kept.
fn within(rect: Rect, clip: Rect) -> Option<Rect> {
    let (x0, y0, x1, y1) = (rect.x0.max(clip.x0), rect.y0.max(clip.y0), rect.x1.min(clip.x1), rect.y1.min(clip.y1));
    (x1 >= x0 && y1 >= y0).then(|| Rect::new(x0, y0, x1, y1))
}

/// Whether a paint shows nothing on a white page: white, or all but clear.
fn pale(paint: &Paint) -> bool {
    match paint {
        Paint::Color(colour) => {
            let [r, g, b, a] = colour.to_rgba().to_rgba8();
            a < 8 || r.min(g).min(b) >= 250
        }
        Paint::Pattern(_) => false,
    }
}

/// A picture at least this large each way, in points, is looked into for the white round it.
const TRIMMED: f64 = 60.;

/// The part of a picture that shows something, as shares of its width and height (`[x0, y0, x1, y1]`, from
/// its top left): the rows and columns between the first and the last that are not all white or clear. None
/// when it cannot be read, or shows nothing. Read small: the edge is found to a pixel or two of the page.
fn inked(image: &Image) -> Option<[f64; 4]> {
    let Image::Raster(raster) = image else { return None };
    let mut found = None;
    raster.with_rgba(|data, alpha| {
        let (width, height) = (data.width() as usize, data.height() as usize);
        if width == 0 || height == 0 { return }
        let clear = |at: usize| alpha.as_ref().is_some_and(|alpha| alpha.data.len() == width * height && alpha.data[at] < 16);
        let white = |at: usize| clear(at) || match &data {
            ImageData::Rgb(rgb) => rgb.data[at * 3..at * 3 + 3].iter().all(|v| *v >= 242),
            ImageData::Luma(luma) => luma.data[at] >= 242,
        };
        // A row or a column shows something with a few dark pixels, more than the speckle of a scan or of JPEG coding.
        let (mut rows, mut columns) = (vec![0u32; height], vec![0u32; width]);
        for (y, row) in rows.iter_mut().enumerate() {
            for (x, column) in columns.iter_mut().enumerate() {
                if !white(y * width + x) {
                    *row += 1;
                    *column += 1;
                }
            }
        }
        let (least_row, least_column) = ((width / 400).max(1) as u32, (height / 400).max(1) as u32);
        let span = |counts: &[u32], least: u32| Some((counts.iter().position(|n| *n >= least)?, counts.iter().rposition(|n| *n >= least)? + 1));
        let (Some((y0, y1)), Some((x0, x1))) = (span(&rows, least_row), span(&columns, least_column)) else { return };
        found = Some([x0 as f64 / width as f64, y0 as f64 / height as f64, x1 as f64 / width as f64, y1 as f64 / height as f64]);
    }, Some((600, 600)));
    found
}

/// Whether a path, as the page shows it, is made of upright and level strokes only.
fn square(path: &BezPath, place: Affine) -> bool {
    let level = |a: Point, b: Point| (a.x - b.x).abs() < 0.2 || (a.y - b.y).abs() < 0.2;
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(to) => (first, last) = (place * to, place * to),
            PathEl::LineTo(to) => {
                if !level(last, place * to) { return false }
                last = place * to;
            }
            PathEl::ClosePath => {
                if !level(last, first) { return false }
                last = first;
            }
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => return false,
        }
    }
    true
}

impl Marks {
    /// Note a box something is drawn in, cut to the clip in force.
    fn drawn(&mut self, rect: Rect, ink: Ink, pale: bool, square: bool) {
        if self.shapes.is_none() || !rect.is_finite() { return }
        let shown = match self.clips.last() {
            Some(None) => return,
            Some(Some(clip)) => within(rect, *clip),
            None => Some(rect),
        };
        if let (Some(shown), Some(shapes)) = (shown, self.shapes.as_mut()) { shapes.push(Drawing { rect: [shown.x0 as f32, shown.y0 as f32, shown.x1 as f32, shown.y1 as f32], ink, pale, square }) }
    }
}

impl<'a> Device<'a> for Marks {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let mut sideways: Option<Rect> = None;
        // A run is set in one font: its weight is read once.
        let bold = run.glyphs().iter().find_map(|glyph| match &**glyph {
            Glyph::Outline(outline) => outline.font_data().map(|font| font.weight.is_some_and(|w| w >= 600) || font.postscript_name.is_some_and(|name| ["bold", "black", "heavy", "semibold", "demi"].iter().any(|word| name.to_lowercase().contains(word)))),
            Glyph::Type3(_) => None,
        });
        for glyph in run.glyphs() {
            let text = match glyph.as_unicode() {
                // A ligature is spelled out, so a word reads the same however it was set.
                Some(BfString::Char(c)) => match c {
                    'ﬀ' => "ff".into(),
                    'ﬁ' => "fi".into(),
                    'ﬂ' => "fl".into(),
                    'ﬃ' => "ffi".into(),
                    'ﬄ' => "ffl".into(),
                    // The non-breaking hyphen some journals break words with is a hyphen to a reader.
                    '\u{2011}' => "-".into(),
                    c => c.to_string(),
                },
                Some(BfString::String(text)) => text,
                None => {
                    self.unreadable += 1;
                    continue;
                }
            };
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(type3) => type3.advance_width(),
            };
            // Glyph space is a thousandth of the font size.
            let place = props.transform * glyph.transform();
            let (origin, right, up) = (place * Point::new(0., 0.), place * Point::new(advance.unwrap_or(500.) as f64, 0.), place * Point::new(0., 1000.));
            let size = (up - origin).hypot() as f32;
            // Text set sideways or upside down is a figure's, or a notice in the margin.
            if (right.y - origin.y).abs() > (right.x - origin.x).abs() || right.x < origin.x || !(1. ..400.).contains(&size) {
                // Where it stands is still part of what the page draws: the box from its baseline to its capitals' tops.
                if self.shapes.is_some() && (1. ..400.).contains(&size) && !text.trim().is_empty() && !matches!(mode, DrawMode::Invisible) {
                    let top = (up - origin) * 0.75;
                    let glyph = Rect::from_points(origin, right).union(Rect::from_points(origin + top, right + top));
                    sideways = Some(sideways.map_or(glyph, |run: Rect| run.union(glyph)));
                }
                continue;
            }
            self.marks.push(Mark { text, x0: origin.x as f32, x1: right.x as f32, y: origin.y as f32, size, bold: bold.unwrap_or(false) });
        }
        if let Some(run) = sideways { self.drawn(run, Ink::Sideways, pale(&props.paint), false) }
    }
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if self.shapes.is_none() || matches!(mode, DrawMode::Invisible) { return }
        let rect = props.transform.transform_rect_bbox(path.bounding_box());
        let ink = if matches!(mode, DrawMode::Stroke(_)) { Ink::Line } else { Ink::Fill };
        self.drawn(rect, ink, pale(&props.paint), square(path, props.transform));
    }
    fn push_clip_path(&mut self, clip: &ClipPath) {
        if self.shapes.is_none() { return }
        // A clip is given in the page's own space, and holds within the clips around it.
        let own = clip.path.bounding_box();
        let inner = match self.clips.last() {
            Some(None) => None,
            Some(Some(outer)) => within(own, *outer),
            None => Some(own),
        };
        self.clips.push(inner);
    }
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        if self.shapes.is_none() { return }
        let whole = Rect::new(0., 0., image.width() as f64, image.height() as f64);
        // A large picture is noted as far as it shows something: the white round a figure saved with margins is not the figure.
        let shown = props.transform.transform_rect_bbox(whole);
        // One that covers the page is the page itself, a scan, and is noted whole so that it is known for one.
        let covers = shown.width() >= self.page.0 * 0.97 && shown.height() >= self.page.1 * 0.97;
        let inked = if shown.width().min(shown.height()) >= TRIMMED && !covers { inked(&image).map_or(whole, |[x0, y0, x1, y1]| Rect::new(whole.x1 * x0, whole.y1 * y0, whole.x1 * x1, whole.y1 * y1)) } else { whole };
        self.drawn(props.transform.transform_rect_bbox(inked), Ink::Picture, false, false);
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn pop_transparency_group(&mut self) {}
}

/// The text of every page of a PDF. An error when the file cannot be
/// parsed, or when too many of its glyphs name no character for the text
/// to be trusted.
pub fn pages(data: Vec<u8>) -> Result<Vec<String>, String> {
    let pdf = Pdf::new(data).map_err(|err| match err {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => crate::fulltext::LOCKED.to_string(),
        LoadPdfError::Decryption(other) => format!("这个 PDF 加了密，用的方式这里解不开（{other:?}）。"),
        LoadPdfError::Invalid => "无法解析这个 PDF 的结构。".to_string(),
    })?;
    let cache = InterpreterCache::new();
    let mut out = vec![];
    let (mut read, mut unreadable) = (0, 0);
    for page in pdf.pages().iter() {
        let marks = read_marks(page, &cache);
        read += marks.marks.len();
        unreadable += marks.unreadable;
        out.push(page_text(&marks.marks));
    }
    if unreadable > read { return Err(crate::fulltext::NO_ENCODING.into()) }
    Ok(out)
}

/// The glyphs of a page as it is interpreted; none when the interpreter gives up on it.
fn read_marks<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>) -> Marks {
    read_page(page, cache, false)
}

/// A page as it is interpreted: its glyphs and, when `shapes` asks, where it draws pictures and paths.
fn read_page<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, shapes: bool) -> Marks {
    let (width, height) = page.render_dimensions();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut marks = Marks { shapes: shapes.then(Vec::new), page: (width as f64, height as f64), ..Marks::default() };
        let mut context = Context::new(page.initial_transform(true).to_kurbo(), Rect::new(0., 0., width as f64, height as f64), cache, page.xref(), InterpreterSettings::default());
        interpret_page(page, &mut context, &mut marks);
        marks
    }))
    .unwrap_or_default()
}

/// The glyphs of one page in the order they are drawn, for the preview:
/// what a pointer dragged over the page selects.
pub fn page_marks<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>) -> Vec<Mark> {
    read_marks(page, cache).marks
}

/// The glyphs of one page and what it draws beside upright text (pictures, lines, fills, sideways text),
/// in points from the top left: what `figref` finds a figure's place from.
pub fn page_drawn<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>) -> (Vec<Mark>, Vec<Drawing>) {
    let read = read_page(page, cache, true);
    (read.marks, read.shapes.unwrap_or_default())
}

/// Every page of a PDF in turn, as `page_drawn` reads it: `each` is handed the 0-based page, its glyphs,
/// what it draws beside text and its size, for the first `most` pages. The sizes of all pages
/// come back; `None` when the file cannot be parsed. A page is let go of before the next is read.
pub fn pages_drawn(data: Vec<u8>, most: usize, each: &mut dyn FnMut(usize, &[Mark], &[Drawing], (f32, f32))) -> Option<Vec<(f32, f32)>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let pdf = Pdf::new(data).ok()?;
        let cache = InterpreterCache::new();
        let pages = pdf.pages();
        for (index, page) in pages.iter().enumerate().take(most) {
            let (marks, shapes) = page_drawn(page, &cache);
            each(index, &marks, &shapes, page.render_dimensions());
        }
        Some(pages.iter().map(|page| page.render_dimensions()).collect())
    }))
    .ok()
    .flatten()
}

/// Every page of a PDF in turn, its glyphs alone and its size, for the first `most` pages; `None` when the
/// file cannot be parsed. A page is let go of before the next is read.
pub fn pages_marks(data: Vec<u8>, most: usize, each: &mut dyn FnMut(&[Mark], (f32, f32))) -> Option<()> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let pdf = Pdf::new(data).ok()?;
        let cache = InterpreterCache::new();
        for page in pdf.pages().iter().take(most) { each(&page_marks(page, &cache), page.render_dimensions()) }
        Some(())
    }))
    .ok()
    .flatten()
}

/// A page as `figref` reads it: its glyphs, what it draws beside text, and its size.
pub type Drawn = (Vec<Mark>, Vec<Drawing>, (f32, f32));

/// Every page's glyphs and drawings (`page_drawn`); `None` when the file cannot be parsed.
pub fn file_drawn(data: Vec<u8>) -> Option<Vec<Drawn>> {
    std::panic::catch_unwind(|| {
        let pdf = Pdf::new(data).ok()?;
        let cache = InterpreterCache::new();
        Some(pdf.pages().iter().map(|page| {
            let (marks, shapes) = page_drawn(page, &cache);
            (marks, shapes, page.render_dimensions())
        }).collect())
    })
    .ok()
    .flatten()
}

/// Whether a mark starts another line than the one before it stands on.
pub(crate) fn starts_line(last: &Mark, next: &Mark) -> bool {
    let size = last.size.max(next.size);
    // Another baseline, or back to the left: a new line.
    (next.y - last.y).abs() > size * 0.55 || next.x0 < last.x1 - size * 2.
}

/// The box a mark takes on the page: from above its capitals to below its descenders.
pub(crate) fn mark_box(mark: &Mark) -> [f32; 4] {
    [mark.x0, mark.y - mark.size * 0.8, mark.x1, mark.y + mark.size * 0.25]
}

/// The mark a point of the page is on, or the nearest to it: the line
/// counts for more than the place along it, so a pointer in the margin
/// takes the end of the line beside it.
pub fn mark_at(marks: &[Mark], x: f32, y: f32) -> Option<usize> {
    let away = |low: f32, high: f32, at: f32| if at < low { low - at } else if at > high { at - high } else { 0. };
    let distance = |mark: &Mark| {
        let [x0, y0, x1, y1] = mark_box(mark);
        away(y0, y1, y) * 4. + away(x0, x1, x)
    };
    (0..marks.len()).min_by(|a, b| distance(&marks[*a]).total_cmp(&distance(&marks[*b])))
}

/// One box per line for a stretch of marks: what a selection covers.
pub fn mark_boxes(marks: &[Mark]) -> Vec<[f32; 4]> {
    let mut boxes: Vec<[f32; 4]> = vec![];
    for (at, mark) in marks.iter().enumerate() {
        let own = mark_box(mark);
        match boxes.last_mut() {
            Some(line) if at > 0 && !starts_line(&marks[at - 1], mark) => *line = [line[0].min(own[0]), line[1].min(own[1]), line[2].max(own[2]), line[3].max(own[3])],
            _ => boxes.push(own),
        }
    }
    boxes
}

/// A stretch of marks as it reads: words apart where the page sets them
/// apart, a space where a line ends, and a word broken at a line's end
/// put together again.
pub fn marks_text(marks: &[Mark]) -> String {
    marks_read(marks)
}

/// Marks one after another as `marks_text` reads them, from wherever they are taken.
fn marks_read<'a>(marks: impl IntoIterator<Item = &'a Mark>) -> String {
    let mut text = String::new();
    let mut last: Option<&Mark> = None;
    for mark in marks {
        if let Some(last) = last {
            if starts_line(last, mark) {
                go_on(&mut text, &mark.text);
            } else if spaced(last, mark) && !text.ends_with(' ') && !mark.text.starts_with(' ') {
                text.push(' ')
            }
        }
        text.push_str(&mark.text);
        last = Some(mark);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text read so far goes on with `next` on a new line: a space between, or a word broken at the line's end
/// put together again. `devel-` / `opment`: one word. `single-` / `Cell`, or a dash after a space, stays as set.
fn go_on(text: &mut String, next: &str) {
    let broken = text.ends_with('-') && text.chars().rev().nth(1).is_some_and(char::is_alphabetic) && next.chars().next().is_some_and(char::is_lowercase);
    if broken { text.pop(); } else if !text.is_empty() && !text.ends_with(' ') { text.push(' ') }
}

/// A stretch selected over several pages as it reads: each page's glyphs and the runs of them taken (`seam_runs`),
/// in the order of the pages. Each page is read as `marks_text` reads one and goes on from the page before as a
/// line goes on from the line above it, so a sentence broken at a page's foot reads whole.
pub fn span_text(pages: &[(&[Mark], Vec<std::ops::Range<usize>>)]) -> String {
    let mut text = String::new();
    for (marks, runs) in pages {
        let read = marks_read(runs.iter().filter_map(|run| marks.get(run.clone())).flatten());
        if read.is_empty() { continue }
        go_on(&mut text, &read);
        text.push_str(&read);
    }
    text
}

/// The share of a page's height, at its top and at its foot, its furniture stands in: a running head, the page's
/// number, the journal's line under the text.
const SEAM_BAND: f32 = 0.12;

/// The glyphs `from` to `to` (in the page's order) of a page a selection goes over the edge of, as runs: `head`
/// when it comes onto the page over its top, `foot` when it goes on past the page's foot. The page's furniture at
/// such an edge is left out, since what reads on over a page break is the text and not the running head between:
/// a line in the band of that edge (`SEAM_BAND` of the page's `height`) that stands off the next line inward by
/// more than its height and twice the gap after that, and every line between it and the edge. The line of the
/// glyph the selection begins at (on the page it leaves) or ends at (on the page it comes onto) is never furniture:
/// pulled into the margin, the selection wants what it covers there, and nothing is left out on that side.
pub fn seam_runs(marks: &[Mark], from: usize, to: usize, height: f32, head: bool, foot: bool) -> Vec<std::ops::Range<usize>> {
    if marks.is_empty() { return vec![] }
    let to = to.min(marks.len() - 1);
    let from = from.min(to);
    if !head && !foot { return std::iter::once(from..to + 1).collect() }
    // The page's lines, each a run of its glyphs with the box round them.
    let mut lines: Vec<(std::ops::Range<usize>, [f32; 4])> = vec![];
    for (at, mark) in marks.iter().enumerate() {
        let own = mark_box(mark);
        match lines.last_mut() {
            Some((run, line)) if !starts_line(&marks[at - 1], mark) => {
                run.end = at + 1;
                *line = [line[0].min(own[0]), line[1].min(own[1]), line[2].max(own[2]), line[3].max(own[3])];
            }
            _ => lines.push((at..at + 1, own)),
        }
    }
    let line_of = |at: usize| lines.iter().position(|(run, _)| run.contains(&at));
    let mut furniture = vec![false; lines.len()];
    // From the edge inward, the lines the furniture of that edge is; none when the line kept is among them.
    let mut leave_out = |inward: Vec<usize>, band: &dyn Fn(&[f32; 4]) -> bool, gap: &dyn Fn(&[f32; 4], &[f32; 4]) -> f32, kept: Option<usize>| {
        let boxes: Vec<[f32; 4]> = inward.iter().map(|&n| lines[n].1).collect();
        let mut count = 0;
        for at in 0..boxes.len() {
            if !band(&boxes[at]) { break }
            let Some(next) = boxes.get(at + 1) else { break };
            let off = gap(&boxes[at], next);
            let after = boxes.get(at + 2).map_or(0., |then| gap(next, then).max(0.));
            let tall = (boxes[at][3] - boxes[at][1]).max(next[3] - next[1]);
            if off > tall && off > after * 2. { count = at + 1 }
        }
        if kept.is_some_and(|kept| inward[..count].contains(&kept)) { return }
        for &n in &inward[..count] { furniture[n] = true }
    };
    let mut inward: Vec<usize> = (0..lines.len()).collect();
    if head {
        inward.sort_by(|a, b| lines[*a].1[1].total_cmp(&lines[*b].1[1]));
        leave_out(inward.clone(), &|line| line[3] <= height * SEAM_BAND, &|outer, inner| inner[1] - outer[3], (!foot).then(|| line_of(to)).flatten());
    }
    if foot {
        inward.sort_by(|a, b| lines[*b].1[3].total_cmp(&lines[*a].1[3]));
        leave_out(inward, &|line| line[1] >= height * (1. - SEAM_BAND), &|outer, inner| outer[1] - inner[3], (!head).then(|| line_of(from)).flatten());
    }
    // What is left of from..=to, the furniture's lines taken out.
    let mut runs: Vec<std::ops::Range<usize>> = vec![];
    for (n, (run, _)) in lines.iter().enumerate() {
        if furniture[n] { continue }
        let (start, end) = (run.start.max(from), run.end.min(to + 1));
        if start >= end { continue }
        match runs.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => runs.push(start..end),
        }
    }
    runs
}

/// Whether the page sets two marks of a line apart by a gap, not by a space glyph.
pub(crate) fn spaced(last: &Mark, next: &Mark) -> bool {
    let gap = next.x0 - last.x1;
    gap > last.size.max(next.size) * 0.11 || gap < -last.size
}

/// The first and last mark of the word mark `at` is in, by the rule of a
/// double click in any text (`selection::word_at`). A word ends with its line.
pub fn word_marks(marks: &[Mark], at: usize) -> (usize, usize) {
    let mut text = String::new();
    let mut starts = Vec::with_capacity(marks.len());
    for (i, mark) in marks.iter().enumerate() {
        if i > 0 && (starts_line(&marks[i - 1], mark) || spaced(&marks[i - 1], mark)) { text.push(' ') }
        starts.push(text.len());
        text.push_str(&mark.text);
    }
    let Some(&start) = starts.get(at) else { return (at, at) };
    let word = crate::selection::word_at(&text, start);
    // The marks whose text the word touches.
    let first = starts.partition_point(|s| *s <= word.start).saturating_sub(1);
    let last = starts.partition_point(|s| *s < word.end).saturating_sub(1).max(first);
    (first, last)
}

/// A line of a page: its text, where it stands and how it is set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) y: f32,
    pub(crate) size: f32,
    pub(crate) bold: bool,
    /// When the line opens in bold and goes on in regular: the bytes of the bold opening.
    pub(crate) bold_opening: usize,
}

/// Whether a raised run of small glyphs is a citation: numbers, commas and dashes only.
fn is_citation(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | '–' | ' ' | '\u{a0}'))
}

/// The marks of one line made into its text.
pub(crate) fn line_of(marks: &[Mark]) -> Option<Line> {
    // The size most of the line is set in, and the baseline of that text.
    let mut sizes: Vec<(f32, usize)> = vec![];
    for mark in marks {
        match sizes.iter_mut().find(|(size, _)| (*size - mark.size).abs() < 0.3) {
            Some((_, count)) => *count += mark.text.len(),
            None => sizes.push((mark.size, mark.text.len())),
        }
    }
    let size = sizes.iter().max_by_key(|(_, count)| *count)?.0;
    let body: Vec<&Mark> = marks.iter().filter(|m| (m.size - size).abs() < 0.3).collect();
    let y = body.iter().map(|m| m.y).sum::<f32>() / body.len() as f32;
    let raised = |m: &Mark| m.size < size * 0.82 && m.y < y - size * 0.12;

    let mut text = String::new();
    let (mut bold_bytes, mut plain_bytes, mut bold_opening, mut opening_over) = (0, 0, 0, false);
    // Where the glyph before ended, a left-out citation included.
    let mut last: Option<f32> = None;
    let mut at = 0;
    while at < marks.len() {
        let mark = &marks[at];
        if raised(mark) {
            let end = (at..marks.len()).find(|i| !raised(&marks[*i])).unwrap_or(marks.len());
            let run: String = marks[at..end].iter().map(|m| m.text.as_str()).collect();
            let before = text.trim_end().chars().last();
            // After a word or a clause, raised numbers cite; after a digit they are a power.
            if is_citation(&run) && before.is_none_or(|c| !c.is_ascii_digit()) {
                last = Some(marks[end - 1].x1);
                at = end;
                continue;
            }
        }
        if let Some(last) = last {
            let gap = mark.x0 - last;
            if (gap > size * 0.11 || gap < -size) && !text.ends_with(' ') && !mark.text.starts_with(' ') { text.push(' ') }
        }
        if !mark.text.trim().is_empty() {
            if mark.bold { bold_bytes += mark.text.len() } else { plain_bytes += mark.text.len() }
            if !mark.bold { opening_over = true }
        }
        text.push_str(&mark.text);
        if !opening_over { bold_opening = text.len() }
        last = Some(mark.x1);
        at += 1;
    }
    let trimmed = text.trim_end();
    if trimmed.trim().is_empty() { return None }
    let bold_opening = if opening_over && bold_opening < trimmed.len() { bold_opening } else { 0 };
    Some(Line { text: trimmed.to_string(), x0: marks.iter().map(|m| m.x0).fold(f32::MAX, f32::min), x1: marks.iter().map(|m| m.x1).fold(f32::MIN, f32::max), y, size, bold: bold_bytes > plain_bytes * 3, bold_opening })
}

/// The marks of a page, in the order they are drawn, as its lines.
pub(crate) fn lines(marks: &[Mark]) -> Vec<Line> {
    let mut out = vec![];
    let mut start = 0;
    for at in 1..=marks.len() {
        let ends = at == marks.len() || starts_line(&marks[at - 1], &marks[at]);
        if ends {
            out.extend(line_of(&marks[start..at]));
            start = at;
        }
    }
    out
}

/// The first letter of a line, past the spaces set before it.
fn first_letter(text: &str) -> Option<char> {
    text.trim_start().chars().next()
}

/// A short line that opens with a section number (`1.2`, `2.1.3`) and a
/// word, and does not end as a sentence does.
fn numbered_title(line: &Line, size: f32) -> bool {
    let text = line.text.trim();
    let number = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let (digits, rest) = text.split_at(number);
    let dotted = digits.matches('.').count();
    // `1.2` and `2.1.3`, not `1` alone (a list, a count) or `3.5` and a unit (`3.5 mM`) set on a line's start.
    let section = dotted >= 1 && !digits.ends_with('.') && digits.split('.').all(|part| !part.is_empty() && part.len() <= 2) && (dotted >= 2 || !digits.starts_with('0'));
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace());
    // A word (`Plant`), not a unit or a symbol (`mM`, `PCR`), unless the title is in Chinese or Japanese (`CCK-8检测`).
    let starts = rest.chars().next().is_some_and(|c| capital(c) && (!c.is_ascii() || rest.chars().nth(1).is_some_and(char::is_lowercase) || rest.chars().any(|c| !c.is_ascii() && c.is_alphabetic() && !c.is_lowercase() && !c.is_uppercase())));
    section && rest.len() > 1 && starts && line.x1 - line.x0 < size * 22. && !text.ends_with(['.', ',', ';', ':', '。', '，', '；', '：', '、'])
}

/// A letter a sentence or a title may open with: a capital, or one of a script without capitals.
fn capital(c: char) -> bool {
    c.is_alphabetic() && !c.is_lowercase()
}

/// How far apart the lines of a page's text usually are, by the size they
/// are set in: Chinese and Japanese are set with more space between lines
/// (1.75 times the size and more), which is no break between paragraphs.
fn usual_leading(lines: &[Line]) -> impl Fn(f32) -> f32 {
    // (size, distance to the next line in tenths of a point, how many such pairs)
    let mut seen: Vec<(f32, i32, usize)> = vec![];
    for pair in lines.windows(2) {
        let (last, line) = (&pair[0], &pair[1]);
        let gap = line.y - last.y;
        if (line.size - last.size).abs() >= 0.3 || gap <= last.size * 0.9 || gap > last.size * 3. { continue }
        let step = (gap * 10.).round() as i32;
        match seen.iter_mut().find(|(size, at, _)| (*size - last.size).abs() < 0.3 && (*at - step).abs() <= 2) {
            Some((_, _, count)) => *count += 1,
            None => seen.push((last.size, step, 1)),
        }
    }
    move |size: f32| {
        // A spacing seen a few times at least, not a pair of lines that happen to stand apart.
        seen.iter().filter(|(at, _, count)| (*at - size).abs() < 0.3 && *count >= 4).max_by_key(|(_, _, count)| *count).map_or(0., |(_, step, _)| *step as f32 / 10.)
    }
}

/// For each line of a page, whether the page shows a break before it: the
/// line opens a paragraph, a title, another column.
fn breaks(lines: &[Line]) -> Vec<bool> {
    let leading = usual_leading(lines);
    let mut out = vec![false; lines.len()];
    let mut opens = true;
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let last = &lines[index - 1];
            let size = last.size.max(line.size);
            let breaks = line.y < last.y - size * 0.5
                || line.y - last.y > (size * 1.75).max(leading(size) * 1.25)
                || (line.size - last.size).abs() > 0.6
                || line.bold != last.bold
                || (line.x0 > last.x0 + size * 0.9 && line.x0 < last.x0 + size * 4. && last.x1 - last.x0 > size * 12.)
                || (line.x0 - last.x0).abs() > size * 5.
                // A short line that opens a paragraph and stops without a mark, before a full line: a title set like the text.
                // (A capital, or a letter of a script without capitals: `1.1 材料` / `CAL27耐药细胞株…`.)
                || (opens && last.x1 - last.x0 < (line.x1 - line.x0) * 0.75 && !last.text.ends_with(['.', ',', ';', ':', '-', '‑', '。', '，', '；', '：', '、']) && first_letter(&line.text).is_some_and(capital) && first_letter(&last.text).is_some_and(|c| capital(c) || c.is_ascii_digit()))
                // A numbered title set like the text (`1.2 方法`, `2.1 Plant material`): it stands alone, before and after.
                || numbered_title(line, size)
                || numbered_title(last, size);
            opens = breaks;
            out[index] = breaks;
        }
    }
    out
}

/// A paragraph as one page shows it: the lines between two breaks, with
/// the box they stand in (`[left, top, right, bottom]`, points from the top
/// left). One that runs on in the next column or page is two.
#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub text: String,
    pub rect: [f32; 4],
    /// The size its first line is set in.
    pub size: f32,
    pub bold: bool,
    pub lines: usize,
}

/// The paragraphs of a page with where they stand, cut where `page_text`
/// puts its blank lines: what a translation set in their place goes by.
pub fn page_paragraphs(marks: &[Mark]) -> Vec<Paragraph> {
    let lines = lines(marks);
    let breaks = breaks(&lines);
    let mut out: Vec<Paragraph> = vec![];
    for (index, line) in lines.iter().enumerate() {
        let rect = [line.x0, line.y - line.size * 0.8, line.x1, line.y + line.size * 0.25];
        match out.last_mut().filter(|_| index > 0 && !breaks[index]) {
            Some(paragraph) => {
                let text = &mut paragraph.text;
                // `devel-` / `opment`: one word. Chinese and Japanese run on without a space.
                let broken = text.ends_with('-') && text.chars().rev().nth(1).is_some_and(char::is_alphabetic) && line.text.chars().next().is_some_and(char::is_lowercase);
                let unspaced = text.chars().last().is_some_and(crate::structure::is_cjk) && line.text.chars().next().is_some_and(crate::structure::is_cjk);
                if broken { text.pop(); } else if !unspaced { text.push(' ') }
                text.push_str(line.text.trim());
                paragraph.rect = [paragraph.rect[0].min(rect[0]), paragraph.rect[1].min(rect[1]), paragraph.rect[2].max(rect[2]), paragraph.rect[3].max(rect[3])];
                paragraph.lines += 1;
            }
            None => out.push(Paragraph { text: line.text.trim().to_string(), rect, size: line.size, bold: line.bold, lines: 1 }),
        }
    }
    out
}

/// The text of a page from its marks: one line of text per line of the
/// page, a blank line wherever the page shows a break.
pub fn page_text(marks: &[Mark]) -> String {
    let lines = lines(marks);
    let breaks = breaks(&lines);
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        let opens = index == 0 || breaks[index];
        if index > 0 { out.push_str(if breaks[index] { "\n\n" } else { "\n" }) }
        // A bold title run into its paragraph: `Plant materials. Seeds were sown…`.
        let opening = &line.text[..line.bold_opening];
        if opens && opening.trim().chars().count() >= 8 && opening.split_whitespace().count() >= 2 && line.text.len() - line.bold_opening >= 20 {
            out.push_str(opening.trim());
            out.push_str("\n\n");
            out.push_str(line.text[line.bold_opening..].trim());
        } else {
            out.push_str(&line.text);
        }
    }
    out
}

/// The title a first page shows: the largest run of lines that reads like
/// one (a few words, a few lines at most), which leaves out the journal's
/// name over it and the text under it. A guess for a person to correct.
pub fn title_of(marks: &[Mark]) -> Option<String> {
    let lines = lines(marks);
    // Runs of lines set alike, one under the other.
    let mut runs: Vec<Vec<&Line>> = vec![];
    for line in &lines {
        match runs.last_mut().filter(|run| run.last().is_some_and(|last| (last.size - line.size).abs() < 0.6 && last.bold == line.bold && line.y > last.y && line.y - last.y < last.size * 2.2)) {
            Some(run) => run.push(line),
            None => runs.push(vec![line]),
        }
    }
    let reads_like_one = |run: &Vec<&Line>| {
        let text: String = run.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join(" ");
        run.len() <= 6 && text.split_whitespace().count() >= 3 && text.chars().filter(|c| c.is_alphabetic()).count() >= 20
    };
    let run = runs.iter().filter(|run| reads_like_one(run)).max_by(|a, b| a[0].size.total_cmp(&b[0].size))?;
    // Set no larger than most of the page: there is no telling it from the text.
    let larger = lines.iter().filter(|line| line.size > run[0].size - 0.6).map(|line| line.text.len()).sum::<usize>();
    if larger * 2 > lines.iter().map(|line| line.text.len()).sum::<usize>() { return None }
    let mut title = String::new();
    for line in run {
        let broken = title.ends_with('-') && title.chars().rev().nth(1).is_some_and(char::is_alphabetic) && line.text.chars().next().is_some_and(char::is_lowercase);
        if broken { title.pop(); } else if !title.is_empty() { title.push(' ') }
        title.push_str(line.text.trim());
    }
    Some(title.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The glyphs of every page of a PDF, in the order each page draws them; none when the file cannot be read.
pub fn file_marks(data: Vec<u8>) -> Option<Vec<Vec<Mark>>> {
    std::panic::catch_unwind(|| {
        let pdf = Pdf::new(data).ok()?;
        let cache = InterpreterCache::new();
        Some(pdf.pages().iter().map(|page| read_marks(page, &cache).marks).collect())
    })
    .ok()
    .flatten()
}

/// The title on the first page of a PDF, when the page can be read and shows one.
pub fn title_guess(data: Vec<u8>) -> Option<String> {
    std::panic::catch_unwind(|| {
        let pdf = Pdf::new(data).ok()?;
        let cache = InterpreterCache::new();
        let pages = pdf.pages();
        title_of(&read_marks(pages.iter().next()?, &cache).marks)
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of text set glyph by glyph from `x`, each half its size wide.
    fn set(text: &str, x: f32, y: f32, size: f32, bold: bool) -> Vec<Mark> {
        text.chars().enumerate().map(|(i, c)| Mark { text: c.to_string(), x0: x + i as f32 * size * 0.5, x1: x + (i + 1) as f32 * size * 0.5, y, size, bold }).collect()
    }

    #[test]
    fn a_path_of_level_and_upright_strokes() {
        let mut cell = BezPath::new();
        cell.move_to((10., 10.));
        cell.line_to((60., 10.));
        cell.line_to((60., 22.));
        cell.line_to((10., 22.));
        cell.close_path();
        assert!(square(&cell, Affine::IDENTITY) && square(&cell, Affine::scale_non_uniform(2., -1.)));
        // Turned, it is no box of a table; nor is a stroke that slants, or one that bends.
        assert!(!square(&cell, Affine::rotate(0.3)));
        let mut slanted = BezPath::new();
        slanted.move_to((10., 10.));
        slanted.line_to((60., 40.));
        let mut bent = BezPath::new();
        bent.move_to((10., 10.));
        bent.quad_to((30., 30.), (60., 10.));
        assert!(!square(&slanted, Affine::IDENTITY) && !square(&bent, Affine::IDENTITY));
    }

    #[test]
    fn the_title_of_a_first_page() {
        let mut marks = set("Molecular Plant", 50., 40., 22., true);
        marks.extend(set("Research Article", 50., 70., 9., false));
        marks.extend(set("A single-cell atlas of the devel-", 50., 100., 18., true));
        marks.extend(set("oping Arabidopsis root", 50., 122., 18., true));
        marks.extend(set("Tian-Qi Zhang, Jia-Wei Wang", 50., 150., 11., false));
        for row in 0..12 {
            marks.extend(set("Roots take up water and anchor the plant in the soil it grows in.", 50., 180. + row as f32 * 12., 9., false));
        }
        assert_eq!(title_of(&marks).as_deref(), Some("A single-cell atlas of the developing Arabidopsis root"));
        // A page set in one size throughout shows no title to tell from its text.
        let plain: Vec<Mark> = (0..8).flat_map(|row| set("Roots take up water and anchor the plant.", 50., 100. + row as f32 * 12., 9., false)).collect();
        assert_eq!(title_of(&plain), None);
        assert_eq!((title_of(&[]), title_guess(b"not a pdf".to_vec())), (None, None));
    }

    #[test]
    fn a_word_of_a_page() {
        let mut marks = set("the inflammation, of", 50., 100., 10., false);
        // A word set apart by a gap, and one on the next line.
        marks.extend(set("Single-cell", 160., 100., 10., false));
        marks.extend(set("roots", 50., 114., 10., false));
        let word = |at: usize| { let (a, b) = word_marks(&marks, at); marks_text(&marks[a..=b]) };
        assert_eq!(word(6), "inflammation");
        assert_eq!(word(4), "inflammation");
        // On the comma just after it: the word before; on the space after the comma, that space.
        assert_eq!(word(16), "inflammation");
        assert_eq!(word_marks(&marks, 17), (17, 17));
        assert_eq!(word(23), "Single-cell");
        assert_eq!(word(20), "Single-cell");
        assert_eq!(word(marks.len() - 1), "roots");
        assert_eq!(word_marks(&marks, 99), (99, 99));
    }

    #[test]
    fn a_stretch_of_a_page() {
        let mut marks = set("Roots adapt to devel-", 50., 100., 10., false);
        marks.extend(set("opment in soil", 50., 114., 10., false));
        // A word set apart by a gap and not by a space glyph.
        marks.extend(set("deeply", 150., 114., 10., false));
        assert_eq!(marks_text(&marks), "Roots adapt to development in soil deeply");
        assert_eq!(marks_text(&marks[6..11]), "adapt");
        // The pointer on a letter, between the lines, and out in the right margin of the first.
        assert_eq!(mark_at(&marks, 51., 97.), Some(0));
        assert_eq!(marks[mark_at(&marks, 76., 113.).unwrap()].text, "t");
        assert_eq!(mark_at(&marks, 400., 99.), Some(20));
        assert_eq!(mark_at(&[], 1., 1.), None);
        // One box a line, each as wide as what is taken of that line.
        let boxes = mark_boxes(&marks[15..25]);
        assert_eq!(boxes.len(), 2);
        assert_eq!((boxes[0][0], boxes[0][2], boxes[1][0], boxes[1][2]), (125., 155., 50., 70.));
        assert!(boxes[0][1] < 100. && boxes[0][3] > 100.);
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn a_stretch_over_a_page_break() {
        // The page left: a running head drawn first, the text down to its foot, the page's number under it.
        let mut left = set("Nature 512", 50., 40., 8., false);
        for row in 0..54 {
            left.extend(set("Roots take up water.", 50., 80. + row as f32 * 12., 10., false));
        }
        let from = left.len();
        left.extend(set("Roots grow by devel-", 50., 80. + 54. * 12., 10., false));
        left.extend(set("3", 300., 770., 8., false));
        // The page it goes on to: its running head, then its text.
        let mut right = set("Article", 50., 40., 8., false);
        right.extend(set("opment of their tips.", 50., 80., 10., false));
        let to = right.len() - 1;
        right.extend(set("Water comes in.", 50., 92., 10., false));
        let (leaving, coming) = (seam_runs(&left, from, left.len() - 1, 792., false, true), seam_runs(&right, 0, to, 792., true, false));
        assert_eq!((leaving.clone(), coming.clone()), (vec![from..from + 20], vec![7..to + 1]));
        assert_eq!(span_text(&[(&left, leaving), (&right, coming)]), "Roots grow by development of their tips.");
        // A page the selection does not go over the edge of is all its own; one that runs through, all but its furniture.
        assert_eq!(seam_runs(&right, 2, 9, 792., false, false), vec![2..10]);
        assert_eq!(seam_runs(&left, 0, left.len() - 1, 792., true, true), vec![10..from + 20]);
        // Pulled onto the running head itself, the selection keeps what it covers.
        assert_eq!(seam_runs(&right, 0, 3, 792., true, false), vec![0..4]);
        // Set double-spaced, the text's first line stands off the next as much as any line does: no running head.
        let mut preprint = set("bioRxiv preprint", 50., 20., 8., false);
        for row in 0..6 {
            preprint.extend(set("Roots take up water.", 50., 72. + row as f32 * 24., 10., false));
        }
        assert_eq!(seam_runs(&preprint, 0, 55, 792., true, false), vec![16..56]);
        assert_eq!((seam_runs(&[], 0, 3, 792., true, true), span_text(&[])), (vec![], String::new()));
    }

    #[test]
    fn lines_and_breaks() {
        let mut marks = vec![];
        marks.extend(set("Results", 50., 100., 12., true));
        marks.extend(set("Roots adapt to compacted soil in many ways", 50., 116., 10., false));
        // A raised citation after the word, then the sentence goes on.
        marks.extend(set("1,2", 260., 112., 6., false));
        marks.extend(set(". They grow.", 269., 116., 10., false));
        marks.extend(set("and they thicken as the soil gets harder", 50., 128., 10., false));
        // An indented first line opens the next paragraph.
        marks.extend(set("A second paragraph starts here.", 62., 140., 10., false));
        // The next column starts higher up.
        marks.extend(set("The other column.", 320., 100., 10., false));
        assert_eq!(page_text(&marks), "Results\n\nRoots adapt to compacted soil in many ways. They grow.\nand they thicken as the soil gets harder\n\nA second paragraph starts here.\n\nThe other column.");
    }

    #[test]
    fn chinese_set_with_wide_lines() {
        // 四川大学学报（医学版）: 9.5 point text 16.7 points apart, a numbered title set like the text.
        let mut marks = set("1 材料与方法", 308., 100., 12., false);
        marks.extend(set("\u{a0}1.1 \u{a0} \u{a0}材料", 308., 124.7, 9.5, false));
        let lines = ["CAL27耐药细胞株由四川大学华西口腔医院构建；", "南美胎牛血清（FBS-PAN）购自成都宝科生物科技有限公", "司；DMEM高糖培养基、Opti-MEM培养基购自美国", "Gibco公司；PBS缓冲液、CCK-8试剂盒及青霉素-链霉素"];
        for (row, line) in lines.iter().enumerate() {
            marks.extend(set(line, if row == 0 { 327. } else { 308. }, 141.4 + row as f32 * 16.7, 9.5, false));
        }
        marks.extend(set("1.2 方法", 308., 141.4 + 4. * 16.7, 9.5, false));
        marks.extend(set("CAL27细胞采用含10%胎牛血清的DMEM高糖培养基进行培养。", 308., 141.4 + 5. * 16.7, 9.5, false));
        let text = page_text(&marks);
        assert_eq!(text.split("\n\n").map(str::trim).collect::<Vec<_>>(), ["1 材料与方法", "1.1 \u{a0} \u{a0}材料", &lines.join("\n"), "1.2 方法", "CAL27细胞采用含10%胎牛血清的DMEM高糖培养基进行培养。"]);
        // In English a number at a line's start is not a title: `2.5 mM`, `3.5 cm`, or a line ending a sentence.
        let english = |text: &str| Line { text: text.into(), x0: 50., x1: 50. + text.len() as f32 * 5., y: 100., size: 10., bold: false, bold_opening: 0 };
        assert!(numbered_title(&english("2.1 Plant material"), 10.) && numbered_title(&english("3.2.1 Total RNA extraction"), 10.));
        for not in ["2.5 mM MgCl2 and", "1 Department of Biology", "3.5 cm long roots were cut.", "0.5 Units of enzyme"] {
            assert!(!numbered_title(&english(not), 10.), "{not}");
        }
    }

    #[test]
    fn spaces_powers_and_run_in_titles() {
        // Words set apart by a gap and no space glyph; a power stays, unlike a citation.
        let mut marks = set("about", 50., 100., 10., false);
        marks.extend(set("10", 80., 100., 10., false));
        marks.extend(set("5", 90., 96., 6., false));
        marks.extend(set("cells", 98., 100., 10., false));
        assert_eq!(page_text(&marks), "about 105 cells");
        let mut marks = set("Plant materials.", 50., 100., 10., true);
        marks.extend(set(" Seeds were sown on soil.", 130., 100., 10., false));
        assert_eq!(page_text(&marks), "Plant materials.\n\nSeeds were sown on soil.");
        assert_eq!(page_text(&[]), "");
    }
}
