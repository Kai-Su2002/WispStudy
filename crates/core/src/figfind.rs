//! Where the figures of a page stand, read off what the page draws.
//!
//! A PDF does not say what a figure is. What it gives is glyphs, pictures and paths, and a figure is what
//! is left of a page once its running text is told apart: the pictures and paths that stand together, with
//! the short pieces of text among them (an axis's numbers, a panel's letter). So the page is read in that
//! order. Its text is cut into runs and the runs that make paragraphs are `prose`; what is drawn under
//! prose is the ground of a box, not a figure; the rest of what is drawn is gathered into pieces that
//! stand together with no prose between them; the loose text by a piece joins it. Only then are the
//! captions looked at: each takes the piece over it, beside it or under it, and a piece no caption takes
//! is still a figure when it is large (a graphical abstract, a figure whose legend is on the next page).
//!
//! `figref` asks this for the pieces and names them by their captions.

use crate::pdftext::{self, Drawing, Ink, Mark};

pub type Rect = [f32; 4];

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn area([x0, y0, x1, y1]: Rect) -> f32 {
    (x1 - x0).max(0.) * (y1 - y0).max(0.)
}

/// The area two boxes have in common.
fn shared(a: Rect, b: Rect) -> f32 {
    area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])])
}

/// How far apart two boxes stand, across and down; nothing where they share some of the page that way.
fn apart(a: Rect, b: Rect) -> (f32, f32) {
    ((a[0] - b[2]).max(b[0] - a[2]).max(0.), (a[1] - b[3]).max(b[1] - a[3]).max(0.))
}

fn wide(rect: Rect) -> f32 {
    rect[2] - rect[0]
}

fn tall(rect: Rect) -> f32 {
    rect[3] - rect[1]
}

/// A gap in a line wider than this many times its size ends a run of text: the next column, the next label.
const WORD_GAP: f32 = 1.5;
/// How far under a line the next line of its paragraph may stand, in the line's size: as text is usually
/// set, and as far as a manuscript set double-spaced has it, when its lines keep to that.
const NEAR_STEP: f32 = 2.1;
const FAR_STEP: f32 = 3.;
/// A shape thinner than this is a rule.
const RULE: f32 = 3.;
/// The side of a square of the grid the drawings are gathered on: what stands closer than this is one piece.
const CELL: f32 = 4.;
/// How far apart two pieces of one figure may stand, across and down.
const BETWEEN: (f32, f32) = (30., 30.);
/// A strip this many times as long as it is thin, and thinner than `STRIP`, is a rule as well: the picture
/// some journals part their columns with.
const STRIP: f32 = 16.;
const STRIP_LONG: f32 = 25.;
/// So many rules and specks that hang together are a plot drawn in thin lines.
const THIN_PLOT: usize = 12;
/// How far from a piece a rule or a speck may stand and still be its.
const TOUCH: f32 = 5.;
/// How much of a box of colour its text may fill before it is the ground of a text box and no figure, and
/// how much else may be drawn in it then.
const TEXT_GROUND: (f32, f32) = (0.12, 0.05);
/// How far from a piece a short run of text may stand and still be its label, across and down.
const LABEL: (f32, f32) = (12., 10.);
/// The least a figure is, each way.
const LEAST: f32 = 32.;
/// The least a figure with no caption by it is, across and down: smaller is a journal's mark or an icon.
const ALONE: (f32, f32) = (120., 90.);
/// A shape no larger than this each way may be a letter drawn as a shape.
const LETTER: f32 = 16.;
/// A piece of so few drawings with text in it is a box of text.
const FEW: usize = 40;
/// How far a figure may stand from its caption.
const FROM_CAPTION: f32 = 60.;
/// How far a table's first rule may stand under its caption, and one rule under the one before it.
const TABLE_TOP: f32 = 40.;
const TABLE_ROWS: f32 = 360.;

/// A run of text on one line: its box, where it starts, its baseline, its size and how many letters it has.
#[derive(Clone, Debug)]
struct Run {
    rect: Rect,
    y: f32,
    size: f32,
    letters: usize,
    /// How many marks of a sentence it has: a stop, a comma, a colon before a space or at its end.
    stops: usize,
}

/// A page's upright text as runs: a line is cut where a gap wider than words leave shows another column.
fn runs(marks: &[Mark]) -> Vec<Run> {
    let mut out = vec![];
    let mut start = 0;
    for at in 1..=marks.len() {
        let ends = at == marks.len() || pdftext::starts_line(&marks[at - 1], &marks[at]) || marks[at].x0 - marks[at - 1].x1 > marks[at - 1].size.max(marks[at].size) * WORD_GAP;
        if !ends { continue }
        if let Some(line) = pdftext::line_of(&marks[start..at]) {
            // Spaces set at a run's ends are not part of where it stands.
            let inked = marks[start..at].iter().filter(|mark| !mark.text.trim().is_empty());
            let (x0, x1) = inked.fold((f32::MAX, f32::MIN), |(x0, x1), mark| (x0.min(mark.x0), x1.max(mark.x1)));
            let text = line.text.trim_end();
            let stops = text.char_indices().filter(|(at, c)| matches!(c, '.' | ',' | ';' | ':' | '。' | '，' | '；' | '：') && text[at + c.len_utf8()..].chars().next().is_none_or(char::is_whitespace)).count();
            if x1 > x0 { out.push(Run { rect: [x0, line.y - line.size * 0.8, x1, line.y + line.size * 0.25], y: line.y, size: line.size, letters: text.chars().filter(|c| !c.is_whitespace()).count(), stops }) }
        }
        start = at;
    }
    out
}

/// The runs that stand under one another as the lines of a paragraph do: set alike, a line apart, starting
/// near the same place. Each group in reading order, top to bottom.
fn stacks(runs: &[Run]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..runs.len()).collect();
    order.sort_by(|a, b| runs[*a].y.total_cmp(&runs[*b].y));
    // For each run the nearest one under it that goes on from it.
    let mut below: Vec<Option<(usize, f32)>> = vec![None; runs.len()];
    for (at, &i) in order.iter().enumerate() {
        let a = &runs[i];
        for &j in &order[at + 1..] {
            let b = &runs[j];
            let step = b.y - a.y;
            if step > a.size * FAR_STEP { break }
            if step < a.size * 0.75 || (a.size - b.size).abs() > a.size * 0.08 { continue }
            let common = a.rect[2].min(b.rect[2]) - a.rect[0].max(b.rect[0]);
            if common < wide(a.rect).min(wide(b.rect)) * 0.5 || (a.rect[0] - b.rect[0]).abs() > a.size * 3. { continue }
            if below[i].is_none_or(|(_, least)| step < least) { below[i] = Some((j, step)) }
        }
    }
    // Lines far apart are one paragraph only when the next lines stand as far apart: a manuscript set
    // double-spaced. A running head over the first line of a column is no line of its paragraph.
    let mut over: Vec<Option<(usize, f32)>> = vec![None; runs.len()];
    let even = |a: f32, b: f32, size: f32| (a - b).abs() <= size * 0.3;
    for &i in &order {
        let Some((j, step)) = below[i] else { continue };
        let size = runs[i].size;
        let regular = step <= size * NEAR_STEP || below[j].is_some_and(|(_, next)| even(step, next, size)) || (0..runs.len()).any(|before| below[before].is_some_and(|(to, last)| to == i && even(step, last, size)));
        if regular && over[j].is_none_or(|(_, least)| step < least) { over[j] = Some((i, step)) }
    }
    // A run goes on from one run only, and one run is gone on from by one only: the nearest.
    let mut under: Vec<Option<usize>> = vec![None; runs.len()];
    for &j in &order {
        if let Some((i, _)) = over[j] && under[i].is_none() { under[i] = Some(j) }
    }
    let mut led = vec![false; runs.len()];
    for next in under.iter().flatten() { led[*next] = true }
    let mut out = vec![];
    for &first in &order {
        if led[first] { continue }
        let mut stack = vec![first];
        while let Some(next) = under[*stack.last().unwrap_or(&first)] { stack.push(next) }
        out.push(stack);
    }
    out
}

/// Whether a stack of runs is running text: lines of a paragraph, full to the column's edge but for the last,
/// starting under one another. A single long line is a title or a note. The names along an axis and the
/// entries of a legend are short, ragged, or few.
fn is_prose(runs: &[Run], stack: &[usize]) -> bool {
    let size = runs[stack[0]].size;
    let width = stack.iter().map(|at| wide(runs[*at].rect)).fold(0., f32::max);
    let letters = stack.iter().map(|at| runs[*at].letters).sum::<usize>() as f32 / stack.len() as f32;
    match stack.len() {
        1 => runs[stack[0]].letters >= 50 && width >= size * 20.,
        2 => runs[stack[0]].letters >= 40 && width >= (size * 16.).max(150.),
        lines => {
            let full = stack.iter().filter(|at| wide(runs[**at].rect) >= width * 0.85).count();
            let mut lefts: Vec<f32> = stack.iter().map(|at| runs[*at].rect[0]).collect();
            lefts.sort_by(f32::total_cmp);
            let left = lefts[lefts.len() / 2];
            let aligned = lefts.iter().filter(|x0| (**x0 - left).abs() <= 1.5).count();
            // Lines set ragged (a legend's "(A) …", one sentence a line) are prose by what they say: long, with the marks of sentences.
            let stops = stack.iter().map(|at| runs[*at].stops).sum::<usize>();
            // Three or four lines are a paragraph only when they are as wide as a column: the titles under an axis stack up too.
            let column = if lines <= 4 { (size * 16.).max(120.) } else { (size * 12.).max(100.) };
            width >= column && aligned * 10 >= lines * 6 && (letters >= 15. && full * 100 >= lines * 55 || letters >= 25. && stops >= lines)
        }
    }
}

/// The part of its pages a file sets its text in. What stands wholly outside it is the page's furniture: a
/// running head, a journal's mark, the page's number, a notice set sideways in the margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The size of the pages it was read from: a page of another size is not judged by it.
    pub page: (f32, f32),
    pub rect: Rect,
}

/// The box a page's paragraphs stand in: its runs of prose of four lines and more. None for a page without any.
pub fn text_box(marks: &[Mark]) -> Option<Rect> {
    let runs = runs(marks);
    stacks(&runs).iter().filter(|stack| stack.len() >= 4 && is_prose(&runs, stack)).flat_map(|stack| stack.iter().map(|at| runs[*at].rect)).reduce(union)
}

impl Frame {
    /// The frame of a file from its pages' sizes and text boxes (`text_box`): on each side the widest any
    /// page shows, but for one page set otherwise while the others agree (a notice in its head set as a
    /// paragraph). None when no page of the commonest size has paragraphs.
    pub fn of(pages: &[((f32, f32), Option<Rect>)]) -> Option<Frame> {
        let alike = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() <= 2. && (a.1 - b.1).abs() <= 2.;
        let page = pages.iter().map(|(size, _)| *size).max_by_key(|size| pages.iter().filter(|(other, _)| alike(*size, *other)).count())?;
        let boxes: Vec<Rect> = pages.iter().filter(|(size, _)| alike(*size, page)).filter_map(|(_, text)| *text).collect();
        if boxes.is_empty() { return None }
        // The widest on a side, least first for the left and the top (`sign` 1), greatest first for the others.
        let widest = |side: usize, sign: f32| {
            let mut all: Vec<f32> = boxes.iter().map(|rect| rect[side] * sign).collect();
            all.sort_by(f32::total_cmp);
            let odd = all.len() >= 4 && all[1] - all[0] > 15. && all[2] - all[1] <= 5.;
            all[odd as usize] * sign
        };
        Some(Frame { page, rect: [widest(0, 1.), widest(1, 1.), widest(2, -1.), widest(3, -1.)] })
    }

    /// Whether something on a page of this size stands wholly outside the frame.
    fn leaves_out(&self, page: (f32, f32), rect: Rect) -> bool {
        (self.page.0 - page.0).abs() <= 2. && (self.page.1 - page.1).abs() <= 2. && (rect[3] <= self.rect[1] - 1. || rect[1] >= self.rect[3] + 1. || rect[2] <= self.rect[0] - 1. || rect[0] >= self.rect[2] + 1.)
    }
}

/// What a caption says of the page's layout: where it stands, and whether it is a table's (a table stands
/// under its caption, between rules).
#[derive(Clone, Copy, Debug)]
pub struct Legend {
    pub rect: Rect,
    pub table: bool,
}

/// The figures of a page: for each caption handed in the piece it takes, if any, and the large pieces no
/// caption takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub captioned: Vec<Option<Rect>>,
    pub alone: Vec<Rect>,
}

/// A page as it was taken apart, for looking at what went wrong (`figure_probe --layers`).
#[derive(Clone, Debug, Default)]
pub struct Layers {
    /// The lines of running text, captions among them.
    pub prose: Vec<Rect>,
    /// The runs of text that are no prose, and sideways text, that no piece took for a label.
    pub loose: Vec<Rect>,
    /// What is drawn and counted, and whether it can start a figure.
    pub inks: Vec<(Rect, bool)>,
    /// The pieces before the captions take them, and what each is made of.
    pub pieces: Vec<Rect>,
    pub notes: Vec<String>,
    pub found: Found,
}

/// A piece of the page: drawings that stand together.
#[derive(Clone, Debug)]
struct Piece {
    rect: Rect,
    /// Something in it is more than a rule or a speck, or it is many of those.
    solid: bool,
}

/// Whether a rule may join a piece: it touches it, and does not reach far past it (a rule down the whole
/// page, the frame of a box of text, is not a figure's because the figure stands at it).
fn rule_joins(piece: Rect, rule: Rect) -> bool {
    let (across, down) = apart(piece, rule);
    let all = union(piece, rule);
    across <= TOUCH && down <= TOUCH && wide(all) <= wide(piece) * 1.5 + 20. && tall(all) <= tall(piece) * 1.5 + 20.
}

/// Whether taking two pieces for one would take running text in with them: a line of prose that neither
/// holds and their common box would.
fn takes_prose(all: Rect, a: Rect, b: Rect, prose: &[Rect]) -> bool {
    prose.iter().any(|line| {
        let whole = area(*line).max(1.);
        shared(*line, all) > whole * 0.5 && shared(*line, a) <= whole * 0.5 && shared(*line, b) <= whole * 0.5
    })
}

/// Boxes as pieces: what touches on a grid of `CELL` is one piece. Each with how many boxes it is made of.
fn gathered(boxes: &[Rect], page: (f32, f32)) -> Vec<(Rect, usize)> {
    let (across, down) = ((page.0 / CELL).ceil().max(1.) as usize + 1, (page.1 / CELL).ceil().max(1.) as usize + 1);
    let mut grid = vec![u32::MAX; across * down];
    let mut parent: Vec<u32> = (0..boxes.len() as u32).collect();
    fn root(parent: &mut [u32], mut at: u32) -> u32 {
        while parent[at as usize] != at {
            parent[at as usize] = parent[parent[at as usize] as usize];
            at = parent[at as usize];
        }
        at
    }
    let join = |parent: &mut [u32], a: u32, b: u32| {
        let (a, b) = (root(parent, a), root(parent, b));
        if a != b { parent[b as usize] = a }
    };
    let cell = |v: f32, most: usize| ((v / CELL).floor().max(0.) as usize).min(most - 1);
    for (at, rect) in boxes.iter().enumerate() {
        let (c0, c1, r0, r1) = (cell(rect[0], across), cell(rect[2], across), cell(rect[1], down), cell(rect[3], down));
        for row in r0..=r1 {
            for column in c0..=c1 {
                let held = &mut grid[row * across + column];
                if *held == u32::MAX { *held = at as u32 } else { join(&mut parent, *held, at as u32) }
            }
        }
    }
    for row in 0..down {
        for column in 0..across {
            let held = grid[row * across + column];
            if held == u32::MAX { continue }
            for (r, c) in [(row, column + 1), (row + 1, column), (row + 1, column + 1), (row + 1, column.wrapping_sub(1))] {
                if r < down && c < across && grid[r * across + c] != u32::MAX { join(&mut parent, held, grid[r * across + c]) }
            }
        }
    }
    let mut pieces: Vec<Option<(Rect, usize)>> = vec![None; boxes.len()];
    for (at, rect) in boxes.iter().enumerate() {
        let of = root(&mut parent, at as u32) as usize;
        pieces[of] = Some(pieces[of].map_or((*rect, 1), |(all, parts)| (union(all, *rect), parts + 1)));
    }
    pieces.into_iter().flatten().collect()
}

/// Pieces that stand near one another with no prose between them are one figure: the nearest two first,
/// until none are left to join.
fn joined(pieces: &mut Vec<Piece>, prose: &[Rect]) {
    loop {
        let mut best: Option<(usize, usize, f32)> = None;
        for a in 0..pieces.len() {
            for b in a + 1..pieces.len() {
                let (across, down) = apart(pieces[a].rect, pieces[b].rect);
                if across > BETWEEN.0 || down > BETWEEN.1 { continue }
                let far = across.max(down);
                if best.is_some_and(|(.., least)| far >= least) { continue }
                if takes_prose(union(pieces[a].rect, pieces[b].rect), pieces[a].rect, pieces[b].rect, prose) { continue }
                best = Some((a, b, far));
            }
        }
        let Some((a, b, _)) = best else { break };
        let taken = pieces.remove(b);
        pieces[a] = Piece { rect: union(pieces[a].rect, taken.rect), solid: pieces[a].solid || taken.solid };
    }
}

/// Rules and specks join the piece they touch: its axes, its frame, the ticks along them. Those a piece
/// holds already are its own. Whether any made a piece larger.
fn ruled(pieces: &mut [Piece], rules: &mut Vec<Rect>, prose: &[Rect]) -> bool {
    let mut any = false;
    loop {
        let mut grown = false;
        rules.retain(|rule| {
            let held = |piece: &Piece| rule[0] >= piece.rect[0] - 1. && rule[1] >= piece.rect[1] - 1. && rule[2] <= piece.rect[2] + 1. && rule[3] <= piece.rect[3] + 1.;
            if pieces.iter().any(held) { return false }
            let Some(of) = pieces.iter().position(|piece| rule_joins(piece.rect, *rule) && !takes_prose(union(piece.rect, *rule), piece.rect, *rule, prose)) else { return true };
            pieces[of].rect = union(pieces[of].rect, *rule);
            grown = true;
            false
        });
        if !grown { break }
        any = true;
    }
    any
}

/// A run of text that is no prose, or text set sideways: a label, when a figure stands by it.
#[derive(Clone, Copy, Debug)]
struct Label {
    rect: Rect,
    /// It reads as a heading of the page's text: it starts where a column of prose starts, set as large as
    /// that prose or larger. Such a line over a figure is not the figure's.
    heading: bool,
}

/// The short runs of text by a piece are its labels: those within it, and those just outside it that are
/// not as long as it is wide. Each goes to the piece nearest it. Whether any made a piece larger.
fn labelled(pieces: &mut [Piece], labels: &mut Vec<Label>, prose: &[Rect]) -> bool {
    let mut any = false;
    loop {
        let mut grown = false;
        let mut at = 0;
        while at < labels.len() {
            let label = labels[at];
            let text = label.rect;
            let mut best: Option<(usize, f32)> = None;
            for (of, piece) in pieces.iter().enumerate() {
                let (across, down) = apart(piece.rect, text);
                let within = shared(piece.rect, text) >= area(text) * 0.5;
                if !within && (label.heading || across > LABEL.0 || down > LABEL.1 || wide(text) > wide(piece.rect) * 0.6 && down > 0.) { continue }
                let far = if within { 0. } else { across.max(down) };
                if best.is_some_and(|(_, least)| far >= least) { continue }
                if !within && takes_prose(union(piece.rect, text), piece.rect, text, prose) { continue }
                best = Some((of, far));
            }
            match best {
                Some((of, _)) => {
                    let all = union(pieces[of].rect, text);
                    grown |= all != pieces[of].rect;
                    pieces[of].rect = all;
                    labels.swap_remove(at);
                }
                None => at += 1,
            }
        }
        if !grown { break }
        any = true;
    }
    any
}

/// A table under its caption: what stands between the rules across it.
fn table(caption: Rect, rules: &[Rect], below: f32) -> Option<Rect> {
    let mut rules: Vec<Rect> = rules.iter().copied().filter(|rule| tall(*rule) < RULE && wide(*rule) >= wide(caption) * 0.4 && rule[0] < caption[2] && caption[0] < rule[2] && rule[1] >= caption[3] - 2. && rule[3] <= below).collect();
    rules.sort_by(|a, b| a[1].total_cmp(&b[1]));
    let mut found: Option<Rect> = None;
    for rule in rules {
        let (last, reach) = found.map_or((caption[3], TABLE_TOP), |table| (table[3], TABLE_ROWS));
        if rule[1] - last > reach { break }
        found = Some(found.map_or(rule, |table| union(table, rule)));
    }
    found.filter(|table| tall(*table) >= LEAST / 2.)
}

/// A page taken apart, with every layer kept.
pub fn layers(marks: &[Mark], drawings: &[Drawing], page: (f32, f32), captions: &[Legend], frame: Option<&Frame>) -> Layers {
    let runs = runs(marks);
    let mut prose: Vec<Rect> = vec![];
    // The lines that stand between two figures when they stand between two pieces: a paragraph's, a
    // caption's. One long line alone may as well be a figure's own (the heads of its columns).
    let mut firm: Vec<Rect> = vec![];
    let mut prose_set: Vec<(f32, f32, usize)> = vec![];
    let mut loose: Vec<usize> = vec![];
    let within_caption = |rect: Rect| captions.iter().any(|caption| shared(caption.rect, rect) >= area(rect) * 0.5);
    let furniture = |rect: Rect| frame.is_some_and(|frame| frame.leaves_out(page, rect));
    for stack in stacks(&runs) {
        let running = is_prose(&runs, &stack);
        // A caption's lines go on under its first, however they are set.
        let mut captioned = false;
        let lines = stack.len();
        for at in stack {
            captioned |= within_caption(runs[at].rect);
            if running || captioned {
                prose.push(runs[at].rect);
                if captioned || lines > 1 { firm.push(runs[at].rect) }
                prose_set.push((runs[at].rect[0], runs[at].size, runs[at].letters));
            } else if !furniture(runs[at].rect) {
                loose.push(at);
            }
        }
    }
    // A caption is a line of prose even where its glyphs could not be read as runs.
    for caption in captions {
        if !prose.iter().any(|line| shared(*line, caption.rect) > 0.) {
            prose.push(caption.rect);
            firm.push(caption.rect);
        }
    }
    // The size most of the page's prose is set in. A line set larger is a heading of the text, as is one that
    // starts where a column of prose starts and is set about as large as it.
    let mut sizes: Vec<(f32, usize)> = vec![];
    for (_, size, letters) in &prose_set {
        match sizes.iter_mut().find(|(known, _)| (*known - size).abs() < 0.3) {
            Some((_, count)) => *count += letters,
            None => sizes.push((*size, *letters)),
        }
    }
    let body = sizes.iter().max_by_key(|(_, count)| *count).map(|(size, _)| *size);
    let mut labels: Vec<Label> = loose.iter().map(|at| {
        let run = &runs[*at];
        let heading = run.letters >= 6 && (body.is_some_and(|body| run.size > body * 1.1) || prose_set.iter().any(|(x0, size, _)| (run.rect[0] - x0).abs() <= 1.5 && run.size >= size * 0.85));
        Label { rect: run.rect, heading }
    }).collect();
    let texts: Vec<Rect> = runs.iter().map(|run| run.rect).collect();
    // What is drawn and shows: not white, not the page's own ground, not the ground under a box of text.
    let prose_within = |rect: Rect| prose.iter().map(|line| shared(*line, rect)).sum::<f32>();
    let mut inks: Vec<(Rect, bool)> = vec![];
    let mut kinds: Vec<(Ink, bool)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for drawing in drawings {
        let rect = drawing.rect;
        // A picture as large as the page may be a figure that fills it; a fill that large is the page's ground.
        // One that covers the page from edge to edge is the page itself: a scan.
        let whole = wide(rect) > page.0 * 0.8 && tall(rect) > page.1 * 0.8;
        let scan = wide(rect) > page.0 * 0.97 && tall(rect) > page.1 * 0.97;
        if drawing.pale || whole && drawing.ink != Ink::Picture || scan || furniture(rect) { continue }
        if drawing.ink == Ink::Sideways {
            labels.push(Label { rect, heading: false });
            continue;
        }
        if !seen.insert(rect.map(|v| (v * 2.).round() as i32)) { continue }
        if area(rect) >= 1500. && prose_within(rect) >= area(rect) * 0.25 { continue }
        let (thin, long) = (wide(rect).min(tall(rect)), wide(rect).max(tall(rect)));
        inks.push((rect, thin >= RULE && !(thin < STRIP && long >= thin * STRIP_LONG)));
        kinds.push((drawing.ink, drawing.square));
    }
    // A box of colour or a frame with text in it and little else is the ground of a text box: a listing, a
    // note, a key. What is drawn in it stays.
    let grounds: Vec<usize> = (0..inks.len()).filter(|at| {
        let (rect, strong) = inks[*at];
        if !strong || kinds[*at].0 == Ink::Picture || area(rect) < 1500. { return false }
        let text = texts.iter().map(|text| shared(*text, rect)).sum::<f32>();
        if text < area(rect) * TEXT_GROUND.0 { return false }
        let other = inks.iter().filter(|(other, strong)| *strong && area(*other) < area(rect) * 0.8).map(|(other, _)| shared(*other, rect)).sum::<f32>();
        other <= area(rect) * TEXT_GROUND.1
    }).collect();
    for at in grounds.into_iter().rev() {
        inks.remove(at);
        kinds.remove(at);
    }
    let strong: Vec<Rect> = inks.iter().filter(|(_, strong)| *strong).map(|(rect, _)| *rect).collect();
    let weak: Vec<Rect> = inks.iter().filter(|(_, strong)| !*strong).map(|(rect, _)| *rect).collect();
    // The tables first: what stands in one is no figure.
    let below = |caption: Rect| captions.iter().filter(|other| other.rect[0] < caption[2] && caption[0] < other.rect[2] && other.rect[1] >= caption[3]).map(|other| other.rect[1]).fold(page.1, f32::min);
    let mut captioned: Vec<Option<Rect>> = captions.iter().map(|caption| if caption.table { table(caption.rect, &weak, below(caption.rect)) } else { None }).collect();
    let tables: Vec<Rect> = captioned.iter().flatten().copied().collect();
    let in_table = |rect: Rect| tables.iter().any(|table| shared(*table, rect) >= area(rect).max(1.) * 0.5 || rect[1] >= table[1] - 2. && rect[3] <= table[3] + 2. && rect[0] < table[2] && table[0] < rect[2]);
    let mut pieces: Vec<Piece> = gathered(&strong, page).into_iter().map(|(rect, _)| Piece { rect, solid: true }).collect();
    // Many rules and specks that hang together are a plot drawn in thin lines; the others wait for a piece to join.
    // A rule most of the way across or down the page parts its columns or its head from its text: it hangs nothing together.
    let (short, mut rules): (Vec<Rect>, Vec<Rect>) = weak.iter().partition(|rule| wide(**rule) < page.0 * 0.6 && tall(**rule) < page.1 * 0.6);
    for (rect, parts) in gathered(&short, page) {
        if parts >= THIN_PLOT && wide(rect).min(tall(rect)) >= LEAST { pieces.push(Piece { rect, solid: true }) } else { rules.push(rect) }
    }
    pieces.retain(|piece| !in_table(piece.rect));
    rules.retain(|rule| !in_table(*rule));
    labels.retain(|label| !in_table(label.rect));
    let barriers: Vec<Rect> = firm.iter().chain(&tables).copied().collect();
    joined(&mut pieces, &barriers);
    for _ in 0..4 {
        let grown = ruled(&mut pieces, &mut rules, &barriers) | labelled(&mut pieces, &mut labels, &barriers);
        if !grown { break }
        joined(&mut pieces, &barriers);
    }
    let figures: Vec<Rect> = pieces.iter().filter(|piece| piece.solid && wide(piece.rect) >= LEAST && tall(piece.rect) >= LEAST).map(|piece| piece.rect).collect();
    // Each caption takes the piece nearest it: over it first, beside it, under it; a table's under it first.
    let mut pairs: Vec<(f32, usize, usize)> = vec![];
    for (c, caption) in captions.iter().enumerate() {
        if captioned[c].is_some() { continue }
        for (f, figure) in figures.iter().enumerate() {
            let (across, down) = apart(caption.rect, *figure);
            let abreast = caption.rect[2].min(figure[2]) - caption.rect[0].max(figure[0]) >= wide(caption.rect).min(wide(*figure)) * 0.3;
            let level = caption.rect[3].min(figure[3]) - caption.rect[1].max(figure[1]) >= tall(caption.rect).min(tall(*figure)) * 0.5;
            let over = figure[3] <= caption.rect[1] + 6.;
            // How far off it stands, and how much less likely that side is: a figure's caption stands under it.
            let (far, unlikely) = if abreast && across == 0. && (over || figure[1] >= caption.rect[3] - 6.) {
                (down, if over == caption.table { 40. } else { 0. })
            } else if level && down == 0. {
                (across, 20.)
            } else {
                continue;
            };
            if far <= FROM_CAPTION { pairs.push((far + unlikely, c, f)) }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut taken = vec![false; figures.len()];
    for (_, c, f) in pairs {
        if captioned[c].is_some() || taken[f] { continue }
        captioned[c] = Some(figures[f]);
        taken[f] = true;
    }
    // What no caption takes is a figure when it is large and looks like one, not like a table or a form.
    let mut notes = vec![];
    let mut alone = vec![];
    for (figure, taken) in figures.iter().zip(&taken) {
        let whole = area(*figure).max(1.);
        let within = |rect: Rect| shared(rect, *figure) >= area(rect).max(0.01) * 0.5;
        let text = texts.iter().filter(|text| within(**text)).map(|text| area(*text)).sum::<f32>() / whole;
        let lines = prose.iter().filter(|line| within(**line)).count();
        let pictures = inks.iter().zip(&kinds).filter(|((rect, _), (ink, _))| *ink == Ink::Picture && within(*rect)).map(|((rect, _), _)| area(*rect)).sum::<f32>() / whole;
        let (mut square, mut drawn, mut small) = (0, 0, 0);
        // The bands of colour under a table's rows: level boxes of a few widths, one for each of its columns.
        let mut bands_wide: Vec<i32> = vec![];
        let mut level = 0;
        // Where the small shapes stand down the piece, in bands of two points: letters drawn as shapes stand in rows.
        let mut bands = vec![false; (tall(*figure) / 2.).ceil() as usize + 1];
        for ((rect, _), (ink, is_square)) in inks.iter().zip(&kinds) {
            if !within(*rect) && shared(*rect, *figure) <= 0. { continue }
            drawn += 1;
            if *is_square && *ink != Ink::Picture { square += 1 }
            if *is_square && wide(*rect) >= tall(*rect) * 3. {
                level += 1;
                if tall(*rect) >= RULE { bands_wide.push((wide(*rect) / 3.).round() as i32) }
            }
            if wide(*rect).max(tall(*rect)) <= LETTER {
                small += 1;
                let band = (((rect[1] + rect[3]) / 2. - figure[1]) / 2.).max(0.) as usize;
                if let Some(held) = bands.get_mut(band) { *held = true }
            }
        }
        let banded = bands.iter().filter(|held| **held).count() as f32 / bands.len() as f32;
        // A table or a form is rules and boxes with text in them; a box of text is mostly text; a page whose
        // letters are drawn as shapes fills the page from edge to edge.
        let rows = bands_wide.len();
        bands_wide.sort_unstable();
        bands_wide.dedup();
        let striped = rows >= 5 && bands_wide.len() <= 4 && level * 10 >= drawn * 8;
        let table = pictures < 0.02 && square * 20 >= drawn * 19 && (text >= 0.12 || text >= 0.05 && striped);
        let wordy = text >= 0.25 && pictures < 0.1 || text >= 0.2 && lines >= 5 || text >= 0.1 && pictures < 0.02 && drawn <= FEW;
        let written = text < 0.005 && pictures < 0.2 && drawn >= 100 && small * 10 >= drawn * 9 && banded <= 0.6;
        let page_high = tall(*figure) >= page.1 * 0.95 && wide(*figure) >= page.0 * 0.9 && pictures < 0.5;
        let large = wide(*figure) >= ALONE.0 && tall(*figure) >= ALONE.1;
        notes.push(format!("text {text:.2} prose {lines} pictures {pictures:.2} square {square}/{drawn} small {small} banded {banded:.2} rows {rows} of {} widths, level {level}{}{}{}{}{}{}", bands_wide.len(), if *taken { " captioned" } else { "" }, if large { "" } else { " small" }, if table { " table" } else { "" }, if wordy { " wordy" } else { "" }, if page_high { " page" } else { "" }, if written { " written" } else { "" }));
        if !*taken && large && !table && !wordy && !page_high && !written { alone.push(*figure) }
    }
    Layers { prose, loose: labels.iter().map(|label| label.rect).collect(), inks, pieces: figures, notes, found: Found { captioned, alone } }
}

/// The figures of a page: `marks` are its glyphs, `drawings` what else it draws (`pdftext::page_drawn`),
/// `page` its size in points, `captions` the captions it shows, `frame` what the file sets its text in
/// when that is known.
pub fn figures(marks: &[Mark], drawings: &[Drawing], page: (f32, f32), captions: &[Legend], frame: Option<&Frame>) -> Found {
    layers(marks, drawings, page, captions, frame).found
}

/// A page that is a figure by itself: the page a program exports a figure to, without a caption and often without a
/// margin, which `figures` takes for the page's own ground. It draws over a good part of itself and holds next to no
/// running text. A scan is one too, for all its drawing says: one picture over the whole page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Figure,
    Scan,
}

/// Whether a page is a figure by itself. What stands outside the page (the rest of one that was cropped) does not count.
pub fn sheet(marks: &[Mark], drawings: &[Drawing], page: (f32, f32)) -> Option<Sheet> {
    /// The most of the page running text may cover, and the least that what is drawn reaches over.
    const PROSE: f32 = 0.08;
    const DRAWN: f32 = 0.2;
    let whole = [0., 0., page.0, page.1];
    let size = area(whole);
    if size <= 0. { return None }
    let marks: Vec<Mark> = marks.iter().filter(|mark| mark.x0 >= 0. && mark.x1 <= page.0 && mark.y >= 0. && mark.y <= page.1).cloned().collect();
    let runs = runs(&marks);
    let prose: f32 = stacks(&runs).iter().filter(|stack| stack.len() >= 3 && is_prose(&runs, stack)).flat_map(|stack| stack.iter().map(|at| area(runs[*at].rect))).sum();
    if prose > size * PROSE { return None }
    let drawn: Vec<&Drawing> = drawings.iter().filter(|drawing| !drawing.pale && drawing.ink != Ink::Sideways && shared(drawing.rect, whole) > 0.).collect();
    // The ground a program lays under its figure is no figure, nor are a title and the rule under it.
    let shown: Vec<Rect> = drawn.iter().filter(|drawing| drawing.ink == Ink::Picture || shared(drawing.rect, whole) < size * 0.9).map(|drawing| clip(drawing.rect, whole)).collect();
    let pictured = drawn.iter().any(|drawing| drawing.ink == Ink::Picture);
    if !pictured && shown.len() < 12 { return None }
    if shown.iter().copied().reduce(union).is_none_or(|reach| area(reach) < size * DRAWN) { return None }
    let scan = runs.is_empty() && shown.iter().any(|rect| area(*rect) >= size * 0.9);
    Some(if scan { Sheet::Scan } else { Sheet::Figure })
}

fn clip(a: Rect, b: Rect) -> Rect {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: (f32, f32) = (595., 842.);
    /// A line as long as a column is wide: 59 letters and spaces, 295 points at size 10.
    const LINE: &str = "Roots bend down within hours of being turned on their side.";

    /// Lines of text as a page's glyphs: one a character, half its size wide, `step` points apart from `top`.
    fn text(top: f32, left: f32, size: f32, step: f32, lines: &[&str]) -> Vec<Mark> {
        let mut marks = vec![];
        for (row, line) in lines.iter().enumerate() {
            for (column, c) in line.chars().enumerate() {
                let x0 = left + column as f32 * size * 0.5;
                marks.push(Mark { text: c.to_string(), x0, x1: x0 + size * 0.5, y: top + row as f32 * step, size, bold: false });
            }
        }
        marks
    }

    fn drawing(rect: Rect, ink: Ink) -> Drawing {
        Drawing { rect, ink, pale: false, square: ink != Ink::Picture }
    }

    /// How many lines of a page's text are taken for prose.
    fn prose(marks: &[Mark]) -> usize {
        layers(marks, &[], PAGE, &[], None).prose.len()
    }

    #[test]
    fn a_page_that_is_a_figure_by_itself() {
        let photo = |rect: Rect| drawing(rect, Ink::Picture);
        let labels = text(20., 60., 8., 200., &["A  Stages of regeneration", "B  Cell division", "C"]);
        // Photographs over the page and the names beside them; the same with a legend of a few lines under them.
        let grid = [photo([40., 40., 290., 300.]), photo([300., 40., 560., 300.]), photo([40., 320., 560., 700.])];
        assert_eq!(sheet(&labels, &grid, PAGE), Some(Sheet::Figure));
        let legend = [labels.clone(), text(730., 60., 9., 11., &[LINE, LINE, LINE])].concat();
        assert_eq!(sheet(&legend, &grid, PAGE), Some(Sheet::Figure));
        // One picture from edge to edge: a figure exported flat, or a page scanned.
        assert_eq!(sheet(&[], &[photo([0., 0., 595., 842.])], PAGE), Some(Sheet::Scan));
        // Drawn altogether, over a ground laid under it.
        let mut plot: Vec<Drawing> = (0..30).map(|n| drawing([60. + 15. * n as f32, 200., 70. + 15. * n as f32, 600.], Ink::Fill)).collect();
        plot.push(drawing([0., 0., 595., 842.], Ink::Fill));
        assert_eq!(sheet(&labels, &plot, PAGE), Some(Sheet::Figure));
        // A page of text with a photograph in it, a title with a rule under it, an empty page, a page with a small mark.
        let page: Vec<&str> = std::iter::repeat_n(LINE, 50).collect();
        assert_eq!(sheet(&text(60., 60., 10., 12., &page), &grid[..1], PAGE), None);
        assert_eq!(sheet(&labels, &[drawing([60., 60., 500., 61.], Ink::Line)], PAGE), None);
        assert_eq!((sheet(&[], &[], PAGE), sheet(&labels, &[photo([60., 60., 120., 120.])], PAGE)), (None, None));
        // What a cropped page no longer shows does not count.
        assert_eq!(sheet(&text(900., 60., 10., 12., &page), &grid, PAGE), Some(Sheet::Figure));
    }

    #[test]
    fn paragraphs_are_prose_and_what_a_figure_says_is_not() {
        // A paragraph, its last line short; a long line alone; two long lines.
        assert_eq!(prose(&text(100., 60., 10., 12., &[LINE, LINE, LINE, LINE, "Then they grow on."])), 5);
        assert_eq!(prose(&text(100., 60., 10., 12., &["Roots bend down within hours of being turned on their side again."])), 1);
        assert_eq!(prose(&text(100., 60., 10., 12., &["Roots bend down within hours."])), 0);
        assert_eq!(prose(&text(100., 60., 10., 12., &[LINE, "They grow."])), 2);
        // What stands under an axis: its numbers, its name, a key. Short, and not as wide as a column.
        assert_eq!(prose(&text(300., 155., 6.5, 10., &["-2", "Normalized enrichment score", "Mitochondrial-related gene sets"])), 0);
        // The names down the side of a plot: under one another, of every length, no sentence among them.
        let names = ["regulation of transcription by RNA polymerase II", "response to auxin", "cell wall organization or biogenesis", "pollen exine formation", "fatty-acyl-CoA biosynthetic process", "polyketide metabolic process", "response to endoplasmic reticulum stress", "NAD biosynthetic process"];
        assert_eq!(prose(&text(300., 300., 7., 10., &names)), 0);
        // A legend set one sentence a line is as ragged, and is prose by what it says.
        let legend = ["(A) Visualization of 23 cell clusters using UMAP. Dots, individual cells; color, cell clusters.", "(B) Expression pattern of marker genes.", "(C) Schematic of anatomy and cell types of the shoot apex. CZ, central zone; PZ, peripheral zone.", "(D) Visualization of 7 broad populations using UMAP. Color, population types."];
        assert_eq!(prose(&text(600., 60., 8., 10., &legend)), 4);
        // A manuscript set double-spaced is paragraphs all the same.
        assert_eq!(prose(&text(100., 60., 10., 26., &[LINE, LINE, LINE, LINE, LINE])), 5);
        // A running head over a column is no line of its paragraph: the frame of the text starts under it.
        let mut page = text(50., 60., 10., 12., &["B. Scheres et al."]);
        page.extend(text(72., 60., 10., 12., &[LINE, LINE, LINE, LINE, LINE]));
        assert_eq!(text_box(&page).map(|rect| rect[1]), Some(64.));
        assert_eq!(text_box(&text(50., 60., 10., 12., &["B. Scheres et al."])), None);
    }

    #[test]
    fn a_figure_is_what_stands_together_with_its_labels() {
        // Two panels, the axis beside them and its numbers, a letter over the first; a paragraph under them.
        let mut marks = text(140., 96., 6., 290., &["10", "0"]);
        marks.extend(text(138., 112., 8., 12., &["a"]));
        marks.extend(text(480., 60., 10., 12., &[LINE, LINE, LINE, LINE]));
        // A heading of the text right over the figure, where the column starts, is not its label.
        marks.extend(text(128., 60., 10., 12., &["Results and discussion"]));
        let mut drawings = vec![drawing([110., 150., 290., 440.], Ink::Fill), drawing([310., 150., 480., 440.], Ink::Picture), drawing([108., 150., 108.5, 440.], Ink::Line)];
        // The page's ground, a white box, a rule down the whole page beside the figure: none of the figure.
        drawings.extend([drawing([0., 0., 595., 842.], Ink::Fill), Drawing { pale: true, ..drawing([40., 100., 560., 470.], Ink::Fill) }, drawing([104., 20., 104.5, 820.], Ink::Line)]);
        let found = figures(&marks, &drawings, PAGE, &[], None);
        assert_eq!(found.alone.len(), 1);
        let [x0, y0, x1, y1] = found.alone[0];
        assert!((x0 - 96.).abs() < 1. && (y0 - 131.6).abs() < 1. && (x1 - 480.).abs() < 1. && (y1 - 440.).abs() < 2., "{:?}", found.alone);
        // Two figures with a paragraph between them stay two; without it, standing as near, they are one.
        let panels = [drawing([60., 100., 500., 200.], Ink::Picture), drawing([60., 226., 500., 400.], Ink::Picture)];
        assert_eq!(figures(&[], &panels, PAGE, &[], None).alone, vec![[60., 100., 500., 400.]]);
        assert_eq!(figures(&text(210., 60., 10., 12., &[LINE, LINE]), &panels, PAGE, &[], None).alone, vec![[60., 100., 500., 200.], [60., 226., 500., 400.]]);
        // What is small is a journal's mark, not a figure.
        assert_eq!(figures(&[], &[drawing([60., 40., 140., 70.], Ink::Picture)], PAGE, &[], None).alone, Vec::<Rect>::new());
    }

    #[test]
    fn what_is_drawn_and_is_no_figure() {
        // A box of colour with a listing in it: the ground of a text box.
        let listing = text(112., 70., 9., 12., &["library(clusterProfiler)", "data(geneList, package = DOSE)", "de <- names(geneList)[abs(geneList) > 2]", "ego <- enrichGO(de, OrgDb = org.Hs.eg.db)", "ego2 <- simplify(ego, cutoff = 0.7)", "kk <- gseKEGG(geneList, organism = hsa)", "head(kk)", "dotplot(ego2)"]);
        assert_eq!(figures(&listing, &[drawing([60., 100., 300., 200.], Ink::Fill)], PAGE, &[], None), Found::default());
        // A table with no caption on its page: bands of colour under its rows, of its columns' widths, and rules.
        let mut rows = vec![];
        let mut cells = vec![];
        for row in 0..12 {
            let top = 100. + row as f32 * 24.;
            cells.extend(text(top + 9., 64., 8., 10., &["Agarose"]));
            cells.extend(text(top + 9., 264., 8., 10., &["Sigma-Aldrich"]));
            if row % 2 == 0 { rows.extend([drawing([60., top, 250., top + 12.], Ink::Fill), drawing([260., top, 420., top + 12.], Ink::Fill)]) }
            rows.push(drawing([60., top + 12., 420., top + 12.5], Ink::Line));
        }
        assert_eq!(figures(&cells, &rows, PAGE, &[], None), Found::default());
        // A picture that covers the page is the page, scanned; one that leaves the margins is a figure that fills its page.
        assert_eq!(figures(&[], &[drawing([0., 0., 595., 842.], Ink::Picture)], PAGE, &[], None), Found::default());
        assert_eq!(figures(&[], &[drawing([20., 30., 575., 800.], Ink::Picture)], PAGE, &[], None).alone, vec![[20., 30., 575., 800.]]);
        // A page whose letters are drawn as shapes, in rows: a form, no figure.
        let mut letters = vec![];
        for row in 0..40 {
            for column in 0..60 { letters.push(Drawing { square: false, ..drawing([60. + column as f32 * 7., 100. + row as f32 * 14., 65. + column as f32 * 7., 107. + row as f32 * 14.], Ink::Fill) }) }
        }
        assert_eq!(figures(&[], &letters, PAGE, &[], None), Found::default());
    }

    #[test]
    fn a_caption_takes_the_piece_by_it() {
        let caption = |rect: Rect| Legend { rect, table: false };
        let lines = |top: f32, left: f32| text(top, left, 8., 10., &["Fig. 1 | Bending of the root after it was turned on its side.", "a, Control. b, Treated with auxin for two hours before it was turned."]);
        // Over its caption.
        let found = figures(&lines(460., 60.), &[drawing([60., 100., 500., 440.], Ink::Picture)], PAGE, &[caption([60., 452., 340., 472.])], None);
        assert_eq!((found.captioned, found.alone), (vec![Some([60., 100., 500., 440.])], vec![]));
        // Beside it, the caption in the column to its left.
        let found = figures(&lines(110., 40.), &[drawing([300., 100., 560., 440.], Ink::Picture)], PAGE, &[caption([40., 102., 290., 122.])], None);
        assert_eq!(found.captioned, vec![Some([300., 100., 560., 440.])]);
        // Under it, when nothing is over it.
        let found = figures(&lines(60., 60.), &[drawing([60., 100., 500., 440.], Ink::Picture)], PAGE, &[caption([60., 52., 340., 72.])], None);
        assert_eq!(found.captioned, vec![Some([60., 100., 500., 440.])]);
        // Of two figures each has its own caption, and a third piece that none takes is a figure alone.
        let mut marks = lines(310., 60.);
        marks.extend(lines(610., 60.));
        let drawings = [drawing([60., 100., 500., 290.], Ink::Picture), drawing([60., 400., 500., 590.], Ink::Picture), drawing([60., 660., 300., 800.], Ink::Picture)];
        let found = figures(&marks, &drawings, PAGE, &[caption([60., 302., 340., 322.]), caption([60., 602., 340., 622.])], None);
        assert_eq!((found.captioned, found.alone), (vec![Some([60., 100., 500., 290.]), Some([60., 400., 500., 590.])], vec![[60., 660., 300., 800.]]));
        // A table stands between the rules under its caption, and what is drawn in it is no figure.
        let rules = [drawing([60., 110., 400., 110.5], Ink::Line), drawing([60., 130., 400., 130.5], Ink::Line), drawing([60., 260., 400., 260.5], Ink::Line), drawing([70., 140., 390., 250.], Ink::Picture)];
        let found = figures(&text(100., 60., 8., 10., &["Table 1. Primers used in this study"]), &rules, PAGE, &[Legend { rect: [60., 92., 240., 104.], table: true }], None);
        assert_eq!((found.captioned, found.alone), (vec![Some([60., 110., 400., 260.5])], vec![]));
    }

    #[test]
    fn the_running_head_is_left_out_by_the_frame() {
        // A journal's band at the head of every page, 24 points over where the text and the figures start.
        let band = drawing([0., 42., 545., 76.], Ink::Fill);
        let figure = drawing([60., 100., 500., 440.], Ink::Picture);
        let head = text(60., 60., 14., 16., &["Developmental Cell"]);
        assert_eq!(figures(&head, &[band, figure], PAGE, &[], None).alone, vec![[0., 42., 545., 440.]]);
        // The file's other pages say where its text stands: the widest of them on each side.
        let paragraphs = |top: f32| text_box(&text(top, 60., 10., 12., &[LINE, LINE, LINE, LINE, LINE, LINE]));
        let frame = Frame::of(&[(PAGE, paragraphs(108.)), (PAGE, paragraphs(300.)), (PAGE, None), ((842., 595.), paragraphs(20.))]).unwrap();
        assert_eq!((frame.page, frame.rect), (PAGE, [60., 100., 355., 362.5]));
        assert_eq!(figures(&head, &[band, figure], PAGE, &[], Some(&frame)).alone, vec![[60., 100., 500., 440.]]);
        // A page of another size is not judged by it; a file without paragraphs has no frame.
        assert_eq!(figures(&head, &[band, figure], (842., 595.), &[], Some(&frame)).alone, vec![[0., 42., 545., 440.]]);
        assert_eq!(Frame::of(&[(PAGE, None)]), None);
        // One page set otherwise, where the others agree, does not widen it: a notice in its head set as a paragraph.
        let frame = Frame::of(&[(PAGE, paragraphs(40.)), (PAGE, paragraphs(108.)), (PAGE, paragraphs(108.)), (PAGE, paragraphs(110.))]).unwrap();
        assert_eq!(frame.rect[1], 100.);
    }
}
