//! 图片分析: the figures of a paper read for pictures that are used twice, and for traces of editing in one.
//!
//! It goes by stages the person steps through (`Stage`). The files handed in (a paper's PDF, or picture files)
//! are read for their figures first: where the figures of a PDF's pages are is what `figfind` and `figref` say,
//! and a picture file is a figure by itself. Each figure then proposes its panels. In a PDF the page itself says
//! what is a photograph: the pictures it embeds are (`embedded`), and what it draws with lines and fills is a
//! chart, which is no panel. A figure that is one picture altogether (a page of a scan, a picture file) is cut
//! along its gutters instead (`propose`), and there a chart is told from a photograph by its pixels (`drawn`). Either way it is a
//! proposal: the person draws, moves and removes boxes and says which panels are compared. Only then is anything
//! compared (`compare`): every pair of panels, each panel within itself, and each by itself for traces.
//!
//! All the panels ticked are compared, however many. Pairs grow with the square of them, so a large comparing is one that
//! can be ended anywhere: it goes from the likeliest pairs to the least (`sooner`), what it did is kept as it goes (`Kept`),
//! and stopped it has a result like the one of the end, which says how much was not looked at (`Kept::result`) and which
//! going on turns into the one there would have been without the stop. What it takes, on a Mac with 10 threads at it in
//! December 2026, over 55 papers: 15 milliseconds a panel for the points, 1 for the traces, and from 0.4 to 2 a pair, by how many
//! points the two have and whether they are strips, which is 22 seconds for the slowest of them, with 289 panels and 38 000 pairs.
//! A thousand panels of real papers (989 points each) took 1.5 GB of memory at most, half of it the panels' pixels as they are
//! compared, and 5 MB of `Kept`.
//!
//! The record (`Picturing`) keeps where things are and what was found; the pictures themselves are files beside
//! it, and reading, cutting and drawing them is the caller's (`wisp_net::pictured`). Like a lead of the tables, a
//! lead here is something to look at against the original images, never a finding of misconduct: a zoomed inset,
//! a sample shown twice on purpose and a declared splice all leave the same marks.

//!
//! This module is described here and nowhere else, on purpose (see the head of `audit.rs`). How it was measured,
//! December 2026, with the example `ria_probe` of `wisp_net` (its head says how it is run): the reference's own
//! Python was run on the same panel pictures of three papers (`--panels` writes them), and gave the same traces
//! on every panel (181 of 181, 32 of 32, 13 of 13) and nearly the same pairs (224 of 262 shared on one paper, the
//! rest at ten to forty agreeing points). On papers as they come, the worst being those whose plots are set as
//! pictures, one paper's leads went from 422 pairs and 319 traces to 16 pairs, one group and 21 traces with the
//! plot test (`judged`), the print filter (`reuse`), the readable ground (`traces`) and the groups (`families`).
//! No paper with a known reused picture was run. A change to `sift`, `reuse` or `traces` is measured against
//! the reference again; a change to what is proposed or left out, by looking at the probe's sheets of real papers.

use super::drawn::Signs;
use super::gray::{Gray, Tones};
use super::panels::{self, Box4};
use super::reuse::{self, Match};
use super::sift::{viewed, DIMS, VIEWS};
use super::{strips, traces};
use super::DISCLAIMER;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Figures taken of the files in all.
pub const MOST_FIGURES: usize = 200;
/// What a lead counts for when leads are put in order: two pictures agreeing is a candidate however exact, and
/// so is a trace.
const CANDIDATE: f64 = 30.0;
/// Panels that agree with one another, this many or more, are one drawing shown many times (one map of cells
/// coloured by one gene after another), not a picture used twice: they are one lead, and a weaker one.
const FAMILY: usize = 4;
const ALIKE: f64 = 15.0;

/// The kinds of lead, with what each is called.
pub const KINDS: [(&str, &str); 6] = [("reuse", "图片重复"), ("within", "图内重复"), ("seam", "拼接缝"), ("smoothed", "抹平区"), ("alike", "相似的一组"), (OWN, "自己记的")];
/// A pair the person took down (`Picturing::note`), and what the record says of it.
pub const OWN: &str = "own";
pub const OWN_WORDS: &str = "人对照着看过后记下的两个子图，不是比对认定的重复。";

pub fn kind_label(kind: &str) -> &'static str {
    KINDS.iter().find(|(key, _)| *key == kind).map_or("", |(_, label)| label)
}

/// Why a panel is left out of comparing at first. The first stands in records as it is here; the window says it in other
/// words, since an even ground is no longer all it goes by (`drawn`).
pub const PLOT: &str = "像画出来或印出来的图：底色是平整的浅色";
pub const EMPTY: &str = "几乎是空白";
pub const SMALL: &str = "太小";

/// The program was closed before a file was read.
const UNREAD: &str = "上次没有读完这些文件。";

/// What was not looked at, said in the record.
pub const NOT_DONE: &str = "没有做：子图的类型没有识别（整张图是一幅图片时，图表和照片靠人来分）；透视变形、单通道伪彩反相后的重复找不回来。";

/// Where the check stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// The files are being read for their figures.
    #[default]
    Finding,
    /// The figures and their proposed panels wait for the person.
    Choosing,
    Comparing,
    Done,
}

/// A file handed in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// The file among the paper's attachments.
    pub file: String,
    pub name: String,
    /// Where it was handed in from, so that it can be read again.
    pub from: String,
    /// The SHA-256 of its bytes: the same file is known by it wherever it comes from (`marks`).
    pub sum: String,
    pub pages: usize,
    pub error: String,
}

/// A figure: a region of a page of a PDF, or a picture file, kept as a picture beside the record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Figure {
    pub id: usize,
    /// Its file's place in `Picturing::sources`.
    pub source: usize,
    /// The page it is on, from 1; 0 for a picture file.
    pub page: usize,
    /// What its legend calls it (`Fig. 2`), when it has one.
    pub label: String,
    /// Where on the page, in points from the top left.
    pub rect: [f32; 4],
    /// The whole of its page but for the margins, not a part found on it.
    pub whole: bool,
    /// The picture's file name in the check's folder, and its size in pixels.
    pub picture: String,
    pub w: usize,
    pub h: usize,
}

/// A panel: a box in a figure's pixels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Panel {
    pub id: usize,
    pub figure: usize,
    /// The panel it is a unit of (`panels::units`); 0 for one that is a whole, as every one of an earlier build is.
    pub of: usize,
    pub rect: Box4,
    pub by_hand: bool,
    /// Not compared: set by `propose` at first, then the person's.
    pub left: bool,
    /// Why it was left out at first; empty for one that was not, and once the person decided.
    pub why: String,
}

/// A lead: two panels that agree, two places of one that do, or a trace in one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lead {
    /// Its number in the record (I3).
    pub id: usize,
    /// A key of `KINDS`.
    pub kind: String,
    /// The panels it is about; the same one twice for a lead within one panel.
    pub first: usize,
    pub second: usize,
    pub score: f64,
    pub detail: String,
    /// How the two agree, for a lead of two places.
    pub found: Option<Match>,
    /// Where a trace is, in its panel's pixels.
    pub outline: Vec<[f32; 2]>,
    /// For a group of panels that agree with one another (`alike`): the others of the group beside the two.
    pub also: Vec<usize>,
    /// The picture that shows it, in the check's folder.
    pub evidence: String,
    /// The person struck it out, and had it open once.
    pub cut: bool,
    pub seen: bool,
}

impl Lead {
    /// The panels it is about; one within a panel names that twice.
    pub fn panels(&self) -> impl Iterator<Item = usize> {
        [self.first, self.second].into_iter().chain(self.also.iter().copied())
    }

    pub fn is_about(&self, panel: usize) -> bool {
        self.panels().any(|one| one == panel)
    }

    /// What is outlined of it in one of its panels, in that panel's own pixels: the place that agrees with the other, both
    /// places where they are in one panel, or the trace. Of a group only the pair that stands for it is outlined.
    pub fn outlines(&self, panel: usize) -> Vec<&Vec<[f32; 2]>> {
        match &self.found {
            Some(found) if self.first == self.second && panel == self.first => vec![&found.outline_1, &found.outline_2],
            Some(found) if panel == self.first => vec![&found.outline_1],
            Some(found) if panel == self.second => vec![&found.outline_2],
            None if panel == self.first => vec![&self.outline],
            _ => vec![],
        }.into_iter().filter(|outline| outline.len() > 2).collect()
    }

    /// Whether the person took it down.
    pub fn is_own(&self) -> bool {
        self.kind == OWN
    }

    /// Whether it is of two panels and no others, whichever comes first.
    pub fn is_of(&self, a: usize, b: usize) -> bool {
        matches!(self.kind.as_str(), "reuse" | OWN) && [(a, b), (b, a)].contains(&(self.first, self.second))
    }

    /// Whether another lead is the same one, whatever its number and what was done with it.
    pub fn same(&self, other: &Lead) -> bool {
        (&self.kind, self.first, self.second, &self.outline) == (&other.kind, other.first, other.second, &other.outline)
    }
}

/// A check of a paper's figures.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Picturing {
    pub id: String,
    pub created_at: String,
    pub title: String,
    /// The library's paper the files hang on.
    pub paper: String,
    pub stage: Stage,
    /// Why a stage did not come.
    pub error: String,
    pub sources: Vec<Source>,
    pub figures: Vec<Figure>,
    pub panels: Vec<Panel>,
    pub leads: Vec<Lead>,
    /// What was compared and what was not.
    pub checks: Vec<String>,
    /// How many of the panels compared were not read for traces (`traces::readable`).
    pub untraced: usize,
    /// The comparing was stopped: how many pairs were compared by then, of how many. What was compared is beside
    /// the record (`Kept`), and the next comparing goes on from it. With leads or `checks`, they are those of that part.
    pub stopped: Option<(usize, usize)>,
    /// The leads struck out by the last comparing that panels were changed after, and those struck out while this one goes
    /// on, by kind and panels: found again, they are struck out still.
    pub struck: Vec<(String, usize, usize)>,
    /// What the person did to the figures and their panels, the first first (`marks`).
    pub operations: Vec<super::marks::Operation>,
    /// The number the next figure or panel gets.
    pub next: usize,
}

/// A panel proposed for a figure, with its units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proposed {
    pub rect: Box4,
    pub left: bool,
    pub why: &'static str,
    pub units: Vec<Proposed>,
}

/// A plot set as a picture (a scatter of cells, a heat map, a Manhattan plot) stands on a ground that is flat
/// to the pixel and light, and its marks are coloured; a photograph's ground has grain, a blot's bands are gray,
/// and a micrograph's ground, where it is flat, is dark. Blocks of this many pixels a side are read.
const PLOT_BLOCK: usize = 12;
/// A block is flat ground when its lightest and darkest pixel are this close and it is this light.
const FLAT: f32 = 2.0;
const LIGHT: f32 = 200.0;
/// A plot: this share of its blocks flat light ground, and this share of its pixels coloured; or so much of it
/// flat light ground that it is print or a plot whatever its colours, unless what stands on it are the bands of a blot
/// whose ground was pushed to pure white (`Signs::banded`).
const FLAT_SHARE: f32 = 0.12;
const COLOURED: f32 = 30.0;
const COLOURED_SHARE: f32 = 0.04;
const MOSTLY_FLAT: f32 = 0.45;

/// What a picture's ground and colours are like: the share of its blocks that are flat light ground, and the share
/// of its pixels that are coloured.
pub fn plot_numbers(tones: &Tones) -> (f32, f32) {
    let (luma, chroma) = (&tones.luma, &tones.chroma);
    let (rows, cols) = (luma.h / PLOT_BLOCK, luma.w / PLOT_BLOCK);
    if rows == 0 || cols == 0 { return (0.0, 0.0) }
    let mut flat = 0;
    for by in 0..rows {
        for bx in 0..cols {
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for y in by * PLOT_BLOCK..(by + 1) * PLOT_BLOCK {
                for value in &luma.px[y * luma.w + bx * PLOT_BLOCK..y * luma.w + (bx + 1) * PLOT_BLOCK] { (low, high) = (low.min(*value), high.max(*value)) }
            }
            if high - low <= FLAT && low >= LIGHT { flat += 1 }
        }
    }
    (flat as f32 / (rows * cols) as f32, chroma.px.iter().filter(|v| **v > COLOURED).count() as f32 / chroma.px.len().max(1) as f32)
}

/// Whether a panel is compared as it stands, and why not: too small, all but empty, or a plot set as a picture, by its
/// ground or by other signs of having been drawn (`drawn`). `tones` is the panel in its own pixels.
pub fn judged(tones: &Tones) -> &'static str {
    let strongest = &tones.strongest;
    if !reuse::big_enough(strongest.w, strongest.h) { return SMALL }
    if panels::content(strongest) < panels::MIN_CONTENT { return EMPTY }
    let (flat, coloured) = plot_numbers(tones);
    let signs = Signs::of(tones);
    if flat >= MOSTLY_FLAT && !signs.banded() || flat >= FLAT_SHARE && coloured >= COLOURED_SHARE || signs.drawn() { return PLOT }
    ""
}

/// Whether a picture is drawn in colours: nearly all of it coloured, and a good part of it, black and white aside, of one tone
/// to the pixel. Of 180 panels that lines part, in 55 papers (December 2026), some 25 are so: heat maps, stacked bars and tables
/// on a coloured ground. The nearest photographs, scans of stained sections, have an eighth of one tone. A heat map with
/// cells smaller than a block is not told by this.
fn painted(tones: &Tones) -> bool {
    const BLOCK: usize = 4;
    const ONE_TONE: f32 = 0.15;
    const COLOURED: f32 = 0.6;
    let (luma, chroma) = (&tones.luma, &tones.chroma);
    let (mut blocks, mut flat, mut coloured) = (0, 0, 0);
    for top in (0..(luma.h + 1).saturating_sub(BLOCK)).step_by(BLOCK) {
        for left in (0..(luma.w + 1).saturating_sub(BLOCK)).step_by(BLOCK) {
            let (mut low, mut high, mut colour) = (f32::MAX, f32::MIN, 0.0);
            for y in top..top + BLOCK { for x in left..left + BLOCK { (low, high, colour) = (low.min(luma.at(x, y)), high.max(luma.at(x, y)), colour + chroma.at(x, y)) } }
            blocks += 1;
            flat += usize::from(high - low <= 1.0 && low > 30.0 && high < 235.0);
            coloured += usize::from(colour > 30.0 * (BLOCK * BLOCK) as f32);
        }
    }
    flat as f32 >= ONE_TONE * blocks as f32 && coloured as f32 >= COLOURED * blocks as f32
}

/// A panel to propose, judged by its own pixels; one that is to be compared with its units, when two of them and more are to
/// be. A unit with nothing on it (a row where nothing grew) is there and left out: empty is like empty; one that is words (what
/// stands under a blot) is none. The cells of a heat map are no pictures.
pub fn proposal(tones: &Tones, rect: Box4) -> Proposed {
    let one = |rect: Box4| {
        let why = judged(&tones.cut(rect));
        Proposed { rect, left: !why.is_empty(), why, units: vec![] }
    };
    let whole = one(rect);
    if whole.left { return whole }
    let parts = panels::units(&tones.luma, rect);
    if parts.is_empty() || painted(&tones.cut(rect)) { return whole }
    let units: Vec<Proposed> = parts.into_iter().filter(|part| !reuse::is_print(&tones.luma.cut(*part))).map(one).collect();
    if units.iter().filter(|unit| !unit.left).count() < 2 { whole } else { Proposed { units, ..whole } }
}

/// The panels a picture proposes, in reading order: cut along its gutters, each judged by its own pixels. Slivers
/// are not proposed at all. `within` is the part of the picture that is cut, the whole of it when none is given.
pub fn propose(tones: &Tones, within: Option<Box4>) -> Vec<Proposed> {
    let luma = &tones.luma;
    let [x0, y0, _, _] = within.unwrap_or([0, 0, luma.w, luma.h]);
    let part = within.map(|within| tones.cut(within));
    let part = part.as_ref().unwrap_or(tones);
    let mut found: Vec<Proposed> = panels::boxes(&part.luma, &panels::blots(part)).into_iter().filter(|[left, top, right, bottom]| reuse::big_enough(right - left, bottom - top)).map(|[left, top, right, bottom]| proposal(tones, [left + x0, top + y0, right + x0, bottom + y0])).collect();
    // What stands by itself in a panel and is a unit of it is there once.
    let units: Vec<Box4> = found.iter().flat_map(|one| one.units.iter().map(|unit| unit.rect)).collect();
    found.retain(|one| !one.units.is_empty() || !units.iter().any(|unit| panels::same(*unit, one.rect)));
    found
}

/// What the pictures a page embeds say of a figure's panels.
#[derive(Clone, Debug, PartialEq)]
pub enum Embedded {
    /// The figure embeds no picture: it is drawn, and proposes no panel.
    Drawn,
    /// One picture is most of the figure (a scan, a figure set as one image): it is to be cut along its gutters.
    Whole(Box4),
    /// The photographs among what the figure draws, in reading order.
    Photographs(Vec<Box4>),
}

/// A picture that is this much of its figure is the figure.
const MOST_OF: f32 = 0.6;

/// Read a figure's panels off the pictures its page embeds. `figure` is the figure's box and `pictures` the
/// boxes of the pictures the page draws, all in points; `scale` is how many pixels of the figure's own picture
/// make a point, `size` that picture's size. A picture counts when most of it is in the figure; one drawn twice
/// (with its mask) counts once; strips of one picture set edge to edge are put together again.
pub fn embedded(figure: [f32; 4], pictures: &[[f32; 4]], scale: f32, size: (usize, usize)) -> Embedded {
    let area = |[x0, y0, x1, y1]: [f32; 4]| (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let clip = |a: [f32; 4], b: [f32; 4]| [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    let mut inside: Vec<[f32; 4]> = pictures.iter().filter(|picture| area(**picture) > 0.0 && area(clip(**picture, figure)) >= 0.8 * area(**picture)).map(|picture| clip(*picture, figure)).collect();
    // Strips and tiles of one picture: two that share a whole edge are one.
    let abut = |a: [f32; 4], b: [f32; 4]| {
        const NEAR: f32 = 1.0;
        let level = (a[1] - b[1]).abs() <= NEAR && (a[3] - b[3]).abs() <= NEAR && ((a[2] - b[0]).abs() <= NEAR || (b[2] - a[0]).abs() <= NEAR);
        let upright = (a[0] - b[0]).abs() <= NEAR && (a[2] - b[2]).abs() <= NEAR && ((a[3] - b[1]).abs() <= NEAR || (b[3] - a[1]).abs() <= NEAR);
        level || upright
    };
    let same = |a: [f32; 4], b: [f32; 4]| {
        let shared = area(clip(a, b));
        shared >= 0.9 * area(a).min(area(b))
    };
    loop {
        let mut joined = false;
        'pairs: for a in 0..inside.len() {
            for b in a + 1..inside.len() {
                if abut(inside[a], inside[b]) || same(inside[a], inside[b]) {
                    // One inside another is the larger; two side by side are both together.
                    let (one, other) = (inside[a], inside[b]);
                    inside[a] = [one[0].min(other[0]), one[1].min(other[1]), one[2].max(other[2]), one[3].max(other[3])];
                    inside.remove(b);
                    joined = true;
                    break 'pairs;
                }
            }
        }
        if !joined { break }
    }
    let pixels = |[x0, y0, x1, y1]: [f32; 4]| -> Box4 {
        let edge = |v: f32, most: usize| ((v * scale).round().max(0.0) as usize).min(most);
        [edge(x0 - figure[0], size.0), edge(y0 - figure[1], size.1), edge(x1 - figure[0], size.0), edge(y1 - figure[1], size.1)]
    };
    if let Some(whole) = inside.iter().find(|picture| area(**picture) >= MOST_OF * area(figure)) { return Embedded::Whole(pixels(*whole)) }
    let mut found: Vec<Box4> = inside.into_iter().map(pixels).filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0 && reuse::big_enough(x1 - x0, y1 - y0)).collect();
    if found.is_empty() { return Embedded::Drawn }
    let row = (size.1 / 24).max(1);
    found.sort_by_key(|rect| (rect[1] / row, rect[0]));
    Embedded::Photographs(found)
}

/// How far the comparing is, in the order it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Panels made ready (their points found), of how many.
    Ready(usize, usize),
    /// Pairs of panels of one page compared, of how many (each panel's search within itself goes along uncounted). They
    /// come first (`sooner`); where all the panels are of one page there is no such step.
    Paged(usize, usize),
    /// Panels read for traces, of how many. It takes so little that a comparing stopped among the other pairs has them.
    Traced(usize, usize),
    /// Pairs compared, of all there are, while the others are.
    Compared(usize, usize),
}

/// What there is to a comparing: its panels, the pairs of one page, and the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    pub panels: usize,
    pub near: usize,
    pub far: usize,
}

impl Steps {
    /// What a panel's points, its traces and a pair take on the average, in milliseconds with all threads at it (measured at the
    /// head; a little more than that, since most machines are slower). Once the points are there, what each pair takes is
    /// known better (`reuse::takes`).
    pub const POINTS: f32 = 15.;
    pub const TRACES: f32 = 1.;
    pub const PAIR: f32 = 1.;

    /// What each step takes of the time, roughly.
    pub fn shares(self) -> [f32; 4] {
        let took = [self.panels as f32 * Self::POINTS, self.near as f32 * Self::PAIR, self.panels as f32 * Self::TRACES, self.far as f32 * Self::PAIR];
        let all = took.iter().sum::<f32>().max(1e-6);
        took.map(|one| one / all)
    }

    /// How far each step is, from 0 to 1.
    pub fn parts(self, progress: Progress) -> [f32; 4] {
        let share = |done: usize, of: usize| if of == 0 { 1.0 } else { (done as f32 / of as f32).min(1.0) };
        match progress {
            Progress::Ready(done, of) => [share(done, of), 0.0, 0.0, 0.0],
            Progress::Paged(done, of) => [1.0, share(done, of), 0.0, 0.0],
            Progress::Traced(done, of) => [1.0, 1.0, share(done, of), 0.0],
            Progress::Compared(done, _) => [1.0, 1.0, 1.0, share(done.saturating_sub(self.near), self.far)],
        }
    }

    /// How far all of it is, from 0 to 1.
    pub fn whole(self, progress: Progress) -> f32 {
        self.parts(progress).iter().zip(self.shares()).map(|(part, share)| part * share).sum()
    }
}

/// Which panels are held against each other: every two that are wholes, and a unit with its siblings and with the units of other
/// panels. A unit is not held against a whole, which its own panel is held against already, but for one that has no units
/// where both are strips: those are told by being laid on each other whole (`strips`), which takes the unit. So a unit is
/// never held against its own panel. A unit whose panel is gone or left out of comparing is a whole. Only what is not a whole
/// without units and no strip is written down here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kin(BTreeMap<usize, One>);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct One {
    /// The panel it is a unit of, 0 for a whole; and whether it has units.
    of: usize,
    parted: bool,
    strip: bool,
}

impl Kin {
    fn of(run: &Picturing) -> Kin {
        let compared: BTreeMap<usize, &Panel> = run.panels.iter().filter(|panel| !panel.left).map(|panel| (panel.id, panel)).collect();
        let whole = |panel: &Panel| if compared.contains_key(&panel.of) { panel.of } else { 0 };
        let parted: BTreeSet<usize> = compared.values().map(|panel| whole(panel)).collect();
        Kin(compared.iter().map(|(id, panel)| (*id, One { of: whole(panel), parted: parted.contains(id), strip: strips::is_shaped(panel.rect[2] - panel.rect[0], panel.rect[3] - panel.rect[1]) })).filter(|(_, one)| *one != One::default()).collect())
    }

    fn one(&self, id: usize) -> One {
        self.0.get(&id).copied().unwrap_or_default()
    }

    /// The panel a unit belongs to.
    fn whole(&self, id: usize) -> Option<usize> {
        Some(self.one(id).of).filter(|of| *of > 0)
    }

    /// Whether two are held against each other.
    fn meet(&self, a: usize, b: usize) -> bool {
        let (one, other) = (self.one(a), self.one(b));
        match (one.of, other.of) {
            (0, 0) => true,
            (0, _) | (_, 0) => !one.parted && !other.parted && one.strip && other.strip,
            _ => true,
        }
    }

    /// How many pairs so many panels make.
    fn pairs(&self, ids: impl Iterator<Item = usize>) -> usize {
        let (mut wholes, mut units, mut whole_strips, mut unit_strips) = (0, 0, 0, 0);
        for one in ids.map(|id| self.one(id)) {
            if one.of == 0 { (wholes, whole_strips) = (wholes + 1, whole_strips + usize::from(one.strip && !one.parted)) } else { (units, unit_strips) = (units + 1, unit_strips + usize::from(one.strip)) }
        }
        pairs(wholes) + pairs(units) + whole_strips * unit_strips
    }
}

/// What was compared so far, kept beside the record: a comparing that was stopped goes on from it, and one begun
/// anew after a panel was changed compares only what that changed. Panels are named by their ids, which are never
/// given twice; whatever is known of a panel goes once its box is another (`fit`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub boxes: BTreeMap<usize, Box4>,
    /// The pairs held against each other, the same panel twice for one searched for a copy within itself.
    pub done: BTreeSet<(usize, usize)>,
    /// Those of them that agree, and how.
    pub found: Vec<(usize, usize, Match)>,
    /// The panels read for traces: whether one could be, and the leads that came of it.
    pub traced: BTreeMap<usize, (bool, Vec<Lead>)>,
    /// The panels too small or all but empty to be compared, though the record has them ticked.
    pub small: BTreeSet<usize>,
    /// For each panel those most like it of all it was held against, the likest first, `MOST_LIKE` at most.
    pub like: BTreeMap<usize, Vec<Like>>,
    /// The pairs compared by a build that did not keep that, of which it is not known; and whether a build that does wrote this.
    pub blind: BTreeSet<(usize, usize)>,
    pub likened: bool,
    /// The panels that lie on each other in one figure, a part of one drawn as a panel of its own (`fit`).
    #[serde(skip)]
    pub meeting: BTreeSet<(usize, usize)>,
    /// Which of them are units, and of what (`fit`).
    #[serde(skip)]
    pub kin: Kin,
    /// Compare those again for it, which the person asked for: nothing is found anew by it.
    #[serde(skip)]
    pub again: bool,
}

/// Another panel and how like it is: how many pairs of points agree on one placing of the two (`reuse::held`), and, for those
/// with as many, how like their points are on the whole (`gist`), in ten thousandths.
///
/// Measured in December 2026 on 612 panels of 38 papers, with a probe that was not kept: of 103 copies altered past what the
/// comparing finds, the panel a copy was made of was among the first 8 for 55 in this order, for 47 by the points alone and for
/// 18 by the likeness alone. Two that have nothing to do with each other agree on 4 to 12 points, so the number is not shown.
/// The points are nearly all worked out by the comparing anyway: on four papers of 54 to 91 panels, four times each in turn with a
/// build without this, it took 0.6% more of the processor and 1% more time. Of 38 papers and 8 of them at once (311 panels) every
/// lead was the same before and after, to the number and the order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "(usize, u16, u16)", into = "(usize, u16, u16)")]
pub struct Like {
    pub panel: usize,
    pub points: u16,
    pub gist: u16,
}

impl From<(usize, u16, u16)> for Like {
    fn from((panel, points, gist): (usize, u16, u16)) -> Like { Like { panel, points, gist } }
}

impl From<Like> for (usize, u16, u16) {
    fn from(like: Like) -> (usize, u16, u16) { (like.panel, like.points, like.gist) }
}

impl Like {
    /// The likest first; of two that are as like the one that came first into the record, whatever order they were compared in.
    fn order(&self) -> impl Ord + use<> {
        (std::cmp::Reverse((self.points, self.gist)), self.panel)
    }
}

/// So many are kept of each panel, and so many are shown: some of them may be gone by then, or left out of comparing.
pub const MOST_LIKE: usize = 24;
pub const LIKE_SHOWN: usize = 8;

/// The panels most like each, as they are shown: what the window holds of `Kept`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Likest {
    boxes: BTreeMap<usize, Box4>,
    /// Those that agree first, the surest first, and how they do, the panel's own outline the first of the two.
    of: BTreeMap<usize, Vec<(usize, Option<Match>)>>,
    blind: BTreeSet<usize>,
    small: BTreeSet<usize>,
}

/// What is known of the panels most like one.
#[derive(Clone, Debug, PartialEq)]
pub enum Known<'a> {
    /// It is not compared, or too small for it; or it was not yet as it is now.
    Left,
    Not,
    /// An earlier build compared it and kept nothing of this.
    Old,
    /// The likest first, with how it agrees where it is the same picture; and whether an earlier build compared some of the
    /// others, which may be as like.
    Of(Vec<(usize, Option<&'a Match>)>, bool),
}

impl Likest {
    pub fn is_empty(&self) -> bool {
        self.of.is_empty() && self.blind.is_empty()
    }

    /// Whether there are pairs to compare again for it.
    pub fn is_old(&self) -> bool {
        !self.blind.is_empty()
    }

    /// The panels most like one of a record as it is now.
    pub fn of(&self, run: &Picturing, panel: usize) -> Known<'_> {
        let here = |id: usize| run.panel(id).filter(|one| self.boxes.get(&id) == Some(&one.rect));
        if run.panel(panel).is_none_or(|one| one.left) { return Known::Left }
        if here(panel).is_none() { return Known::Not }
        if self.small.contains(&panel) { return Known::Left }
        let blind = self.blind.contains(&panel);
        let Some(of) = self.of.get(&panel) else { return if blind { Known::Old } else { Known::Not } };
        Known::Of(of.iter().filter(|(id, _)| here(*id).is_some_and(|one| !one.left)).take(LIKE_SHOWN).map(|(id, how)| (*id, how.as_ref())).collect(), blind)
    }

    /// How two panels agree, when they do.
    pub fn how(&self, first: usize, second: usize) -> Option<&Match> {
        self.of.get(&first)?.iter().find(|(id, _)| *id == second)?.1.as_ref()
    }
}

/// How the same two agree, seen from the second.
fn turned(how: &Match) -> Match {
    let (one, other) = (how.outline_1.clone(), how.outline_2.clone());
    Match { outline_1: other, outline_2: one, cover_1: how.cover_2, cover_2: how.cover_1, scale: if how.scale > 0.0 { 1.0 / how.scale } else { 0.0 }, rotation: if how.mirrored { how.rotation } else { (360 - how.rotation.min(360)) % 360 }, ..how.clone() }
}

impl Kept {
    /// Written by a build that did not keep how like the panels are: what it compared is marked so.
    pub(super) fn age(&mut self) {
        if !std::mem::replace(&mut self.likened, true) { self.blind = self.done.iter().filter(|(a, b)| a != b).copied().collect() }
    }

    /// How like two panels are, kept for both.
    fn liken(&mut self, a: usize, b: usize, points: usize, gist: f32) {
        let (points, gist) = (points.min(u16::MAX as usize) as u16, (gist.clamp(0.0, 1.0) * 10_000.0).round() as u16);
        for (of, panel) in [(a, b), (b, a)] {
            let (like, all) = (Like { panel, points, gist }, self.like.entry(of).or_default());
            all.retain(|one| one.panel != panel);
            let at = all.partition_point(|one| one.order() < like.order());
            all.insert(at, like);
            all.truncate(MOST_LIKE);
        }
    }

    /// The panels most like each, to be shown.
    pub fn likest(&self) -> Likest {
        let mut of: BTreeMap<usize, Vec<(usize, Option<Match>)>> = BTreeMap::new();
        let mut found: Vec<&(usize, usize, Match)> = self.found.iter().filter(|(a, b, _)| a != b).collect();
        found.sort_by(|one, other| other.2.sure().cmp(&one.2.sure()).then((one.0, one.1).cmp(&(other.0, other.1))));
        let mut put = |panel: usize, other: usize, how: Option<Match>| {
            let all = of.entry(panel).or_default();
            if all.len() < MOST_LIKE && !all.iter().any(|(id, _)| *id == other) { all.push((other, how)) }
        };
        for (a, b, how) in found {
            put(*a, *b, Some(how.clone()));
            put(*b, *a, Some(turned(how)));
        }
        for (panel, like) in &self.like { for one in like { put(*panel, one.panel, None) } }
        // A record of an earlier build has the pairs that agree, and nothing to show after them.
        for panel in self.blind.iter().flat_map(|(a, b)| [a, b]) { if !self.like.contains_key(panel) { of.remove(panel); } }
        Likest { boxes: self.boxes.clone(), of, blind: self.blind.iter().flat_map(|(a, b)| [*a, *b]).collect(), small: self.small.clone() }
    }

    /// Let go of what is known of panels that are gone or whose box is another than it was.
    pub fn fit(&mut self, run: &Picturing) {
        self.age();
        let now: BTreeMap<usize, Box4> = run.panels.iter().map(|panel| (panel.id, panel.rect)).collect();
        let same = |id: &usize| self.boxes.get(id).is_some_and(|rect| now.get(id) == Some(rect));
        self.done.retain(|(a, b)| same(a) && same(b));
        self.found.retain(|(a, b, _)| same(a) && same(b));
        self.traced.retain(|id, _| same(id));
        self.small.retain(same);
        self.blind.retain(|(a, b)| same(a) && same(b));
        self.like.retain(|id, _| same(id));
        for like in self.like.values_mut() { like.retain(|one| same(&one.panel)) }
        self.boxes = now;
        self.kin = Kin::of(run);
        let meet = |a: &Box4, b: &Box4| a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3]);
        self.meeting = run.figures.iter().flat_map(|figure| {
            let panels: Vec<&Panel> = run.panels_of(figure.id).filter(|panel| !panel.left).collect();
            panels.iter().enumerate().flat_map(|(n, one)| panels[n + 1..].iter().filter(|other| meet(&one.rect, &other.rect)).map(|other| (one.id.min(other.id), one.id.max(other.id)))).collect::<Vec<_>>()
        }).collect();
        let found = std::mem::take(&mut self.found);
        self.found = found.into_iter().filter(|(a, b, how)| !self.itself(*a, *b, how)).collect();
    }

    /// Whether what agrees in units was found in the panels they are of: each place of it is in one of that, the two in either
    /// order.
    fn told(&self, (a, b, how): &(usize, usize, Match), order: &BTreeMap<usize, usize>) -> bool {
        const MOSTLY: f32 = 0.6;
        let (one, other) = (self.kin.whole(*a), self.kin.whole(*b));
        if one.is_none() && other.is_none() { return false }
        let wholes = (one.unwrap_or(*a), other.unwrap_or(*b));
        let place = |id: usize, outline: &[[f32; 2]]| {
            let rect = self.boxes.get(&id)?;
            let edge = |n: usize, most: bool| outline.iter().map(|point| point[n] + rect[n] as f32).reduce(if most { f32::max } else { f32::min });
            Some([edge(0, false)?, edge(1, false)?, edge(0, true)?, edge(1, true)?])
        };
        let inside = |small: Option<[f32; 4]>, large: Option<[f32; 4]>| {
            let (Some(small), Some(large)) = (small, large) else { return false };
            let over = (small[2].min(large[2]) - small[0].max(large[0])).max(0.0) * (small[3].min(large[3]) - small[1].max(large[1])).max(0.0);
            over >= MOSTLY * (small[2] - small[0]) * (small[3] - small[1])
        };
        let here = [place(*a, &how.outline_1), place(*b, &how.outline_2)];
        self.found.iter().filter(|(x, y, _)| ((*x, *y) == wholes || (*y, *x) == wholes) && order.contains_key(x) && order.contains_key(y)).any(|(x, y, how)| {
            let there = [place(*x, &how.outline_1), place(*y, &how.outline_2)];
            inside(here[0], there[0]) && inside(here[1], there[1]) || inside(here[0], there[1]) && inside(here[1], there[0])
        })
    }

    /// Whether what agrees is one place of a figure that is in both panels: nothing was used twice there. Nor is it in two units
    /// that lie on either side of their panel's diagonal and are each other's mirror image in it: a matrix is.
    fn itself(&self, a: usize, b: usize, how: &Match) -> bool {
        const NEAR: f32 = 6.0;
        if a == b { return false }
        let middle = |id: usize, outline: &[[f32; 2]]| self.boxes.get(&id).filter(|_| !outline.is_empty()).map(|rect| [0, 1].map(|n| rect[n] as f32 + outline.iter().map(|point| point[n]).sum::<f32>() / outline.len() as f32));
        let (Some(one), Some(other)) = (middle(a, &how.outline_1), middle(b, &how.outline_2)) else { return false };
        let near = |one: [f32; 2], other: [f32; 2], by: f32| (one[0] - other[0]).abs() <= by && (one[1] - other[1]).abs() <= by;
        if how.mirrored && (how.rotation % 180).abs_diff(90) <= 3 && let Some(whole) = self.kin.whole(a).filter(|whole| self.kin.whole(b) == Some(*whole)).and_then(|id| self.boxes.get(&id)) {
            let [x0, y0, x1, y1] = whole.map(|v| v as f32);
            let (across, down) = ((other[1] - y0) * (x1 - x0) / (y1 - y0), (other[0] - x0) * (y1 - y0) / (x1 - x0));
            // From the top left to the bottom right, or the other one.
            if [[x0 + across, y0 + down], [x1 - across, y1 - down]].iter().any(|there| near(one, *there, 0.1 * (x1 - x0).max(y1 - y0))) { return true }
        }
        self.meeting.contains(&(a.min(b), a.max(b))) && near(one, other, NEAR)
    }

    /// The panels of a record that are held against each other, in the order they are.
    fn panels(&self, run: &Picturing) -> Vec<usize> {
        run.figures.iter().flat_map(|figure| run.panels_of(figure.id)).filter(|panel| !panel.left && !self.small.contains(&panel.id)).map(|panel| panel.id).collect()
    }

    /// How many pairs of the panels a record compares are through, of how many.
    pub fn through(&self, run: &Picturing) -> (usize, usize) {
        self.through_of(&places(&self.panels(run)))
    }

    fn through_of(&self, order: &BTreeMap<usize, usize>) -> (usize, usize) {
        (self.done.iter().filter(|(a, b)| a != b && order.contains_key(a) && order.contains_key(b) && self.kin.meet(*a, *b)).count(), self.kin.pairs(order.keys().copied()))
    }

    /// What a comparing that did not come to its end came to: as at the end, of what was done, and saying so. Nothing when
    /// nothing was done.
    pub fn result(&self, run: &Picturing) -> Option<Compared> {
        let order = places(&self.panels(run));
        if !self.done.iter().any(|(a, b)| order.contains_key(a) && order.contains_key(b)) { return None }
        Some(self.concluded(&order, &|id| run.panel_name(id)))
    }

    /// The leads of what was compared among the panels of `order`, numbered, and what is to be said of it.
    fn concluded(&self, order: &BTreeMap<usize, usize>, name: &dyn Fn(usize) -> String) -> Compared {
        let mut checks = vec![];
        let total = order.len();
        if !self.small.is_empty() { checks.push(format!("{} 个子图太小或几乎空白，没有参与比对。", self.small.len())) }
        let leads = agreeing(self, order, name);
        let leads_found = leads.len();
        let mut leads = families(leads, name);
        let (groups, alike) = (leads.iter().filter(|lead| lead.kind == "alike").count(), leads.iter().filter(|lead| lead.kind != "alike").count());
        if groups > 0 { checks.push(format!("{} 处重复里有 {groups} 组是 {FAMILY} 个以上子图彼此相似（同一张底图换了着色或标注时会这样），每组只列一条。", leads_found)) }
        let mut taken: Vec<(usize, usize)> = order.iter().map(|(id, at)| (*at, *id)).collect();
        taken.sort();
        let units = order.keys().filter(|id| self.kin.whole(**id).is_some()).count();
        // A unit is read for traces with its panel: what is known of it from when it was a whole is said of that.
        let traced: Vec<&(bool, Vec<Lead>)> = taken.iter().filter(|(_, id)| self.kin.whole(*id).is_none()).filter_map(|(_, id)| self.traced.get(id)).collect();
        let untraced = traced.iter().filter(|(readable, _)| !readable).count();
        leads.extend(traced.iter().flat_map(|(_, leads)| leads.iter().cloned()));
        if untraced > 0 { checks.push(format!("{untraced} 个子图太小，或者底色是纯白、纯黑（对比度到顶，或是印出来的图）：没有查拼接缝和抹平区。")) }
        // The groups last: they say least.
        leads.sort_by(|a, b| b.score.total_cmp(&a.score));
        for (n, lead) in leads.iter_mut().enumerate() { lead.id = n + 1 }
        let (done, of) = self.through_of(order);
        let (unsearched, unread) = (order.keys().filter(|id| !self.done.contains(&(**id, **id))).count(), total - units - traced.len());
        let partial = (done < of || unsearched > 0 || unread > 0).then_some((done, of));
        let found = format!("找到 {alike} 处重复、{} 处单图痕迹。允许缩放、裁剪、旋转、镜像、反相、单向拉伸和调色。", leads.len() - alike - groups);
        if partial.is_some() {
            if unread > 0 { checks.insert(0, format!("{unread} 个子图还没有查单图痕迹。")) }
            if unsearched > 0 { checks.insert(0, format!("{unsearched} 个子图还没有查图内重复。")) }
            checks.insert(0, format!("停在中途，不是完整的结果：{total} 个子图{} {of} 对，比了 {done} 对（先比同一页的，再从最像的往后比），其余 {} 对没有看。到这里{found}", if units > 0 { format!("（其中 {units} 个是子图里的小图，只和小图比）有") } else { "有".into() }, of - done));
        } else {
            checks.insert(0, if total < 2 { format!("参与比对的子图只有 {total} 个：没有可以两两比对的。") } else { format!("{total} 个子图两两比对（{of} 对{}），每个子图查图内重复和单图痕迹：{found}", if units > 0 { format!("；其中 {units} 个是子图里的小图，只和小图比") } else { String::new() }) });
        }
        Compared { leads, checks, untraced, partial }
    }
}

/// So many panels make so many pairs.
fn pairs(panels: usize) -> usize {
    panels * panels.saturating_sub(1) / 2
}

/// Each panel with its place among them.
fn places(panels: &[usize]) -> BTreeMap<usize, usize> {
    panels.iter().enumerate().map(|(at, id)| (*id, at)).collect()
}

/// What a comparing came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compared {
    pub leads: Vec<Lead>,
    pub checks: Vec<String>,
    pub untraced: usize,
    /// It is the result of a part only: how many pairs were compared, of how many.
    pub partial: Option<(usize, usize)>,
}

/// Where the numbers of the traces begin while the comparing goes on: past any find's.
const TRACE: usize = 1 << 40;

/// What was found by some moment of a comparing, asked for while it goes on: nothing is made before it is asked for,
/// since the pairs come in thousands.
pub struct Finds<'a> {
    kept: &'a Kept,
    /// The panels compared, each with its place among them.
    order: &'a BTreeMap<usize, usize>,
    steps: Steps,
    /// How much of the work the pairs asked for are is through, from 0 to 1.
    worked: f64,
    name: &'a dyn Fn(usize) -> String,
}

impl Finds<'_> {
    /// How much of the comparing of pairs that is to be done now is through, from 0 to 1, by what each takes
    /// (`reuse::takes`) and not by their number: the likest, which come first, have the most points and take the longest.
    pub fn worked(&self) -> f64 {
        self.worked
    }

    /// Another number than before: there is something new.
    pub fn count(&self) -> usize {
        self.kept.found.len() + self.traces().len()
    }

    /// What there is to this comparing.
    pub fn steps(&self) -> Steps {
        self.steps
    }

    /// What was compared by now, to be written down before the end.
    pub fn kept(&self) -> &Kept {
        self.kept
    }

    /// The leads of the traces by now, in the order of their panels.
    fn traces(&self) -> Vec<&Lead> {
        let mut read: Vec<(usize, usize)> = self.order.iter().map(|(id, at)| (*at, *id)).collect();
        read.sort();
        read.iter().filter(|(_, id)| self.kept.kin.whole(*id).is_none()).filter_map(|(_, id)| self.kept.traced.get(id)).flat_map(|(_, leads)| leads).collect()
    }

    /// The leads there would be if nothing more were found, in the order they came, so that a new one moves none of
    /// those there but the traces, which say less and stand after them. A lead's number is the place its find came at: a pair
    /// that turns out to be one of a group leaves its place to the group, which has that of its first pair. They are for
    /// looking at meanwhile; what is kept are the leads of the end (`Compared`).
    pub fn leads(&self) -> Vec<Lead> {
        let (pairs, mut came) = (agreeing(self.kept, self.order, self.name), BTreeMap::new());
        for (at, (a, b, _)) in self.kept.found.iter().enumerate() {
            came.entry((*a, *b)).or_insert(at + 1);
            if a != b { for panel in [a, b] { came.entry((*panel, usize::MAX)).or_insert(at + 1); } }
        }
        let first = |lead: &Lead| if lead.kind == "alike" { lead.panels().filter_map(|panel| came.get(&(panel, usize::MAX))).min() } else { came.get(&(lead.first, lead.second)) };
        let mut leads: Vec<Lead> = families(pairs, self.name).into_iter().map(|lead| Lead { id: first(&lead).copied().unwrap_or_default(), ..lead }).collect();
        leads.sort_by_key(|lead| lead.id);
        leads.extend(self.traces().into_iter().enumerate().map(|(n, lead)| Lead { id: TRACE + n, ..lead.clone() }));
        leads
    }
}

/// Every two places that agree as a lead, the surest first, whatever order they were found in. Two places in units that the
/// panels they are in were found to agree in are one lead, the panels'.
fn agreeing(kept: &Kept, order: &BTreeMap<usize, usize>, name: &dyn Fn(usize) -> String) -> Vec<Lead> {
    let mut found: Vec<(usize, usize, &(usize, usize, Match))> = kept.found.iter().filter(|one| !kept.told(one, order)).filter_map(|one| Some((*order.get(&one.0)?, *order.get(&one.1)?, one))).collect();
    found.sort_by(|a, b| b.2.2.sure().cmp(&a.2.2.sure()).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, (first, second, how))| Lead { kind: if how.within { "within" } else { "reuse" }.into(), first: *first, second: *second, score: CANDIDATE, detail: how.how(&name(*first), &name(*second)), found: Some(how.clone()), ..Default::default() }).collect()
}

/// The leads the person took down put after those the comparing found, with numbers after theirs: but for one the
/// comparing came to find as well.
pub fn put_own<'a>(leads: &mut Vec<Lead>, own: impl Iterator<Item = &'a Lead>, from: usize) {
    for lead in own.filter(|lead| lead.is_own()) {
        if leads.iter().any(|one| one.is_of(lead.first, lead.second)) { continue }
        let id = leads.iter().map(|lead| lead.id).max().unwrap_or(0).max(from) + 1;
        leads.push(Lead { id, ..lead.clone() });
    }
}

/// Where the numbers of the person's own begin while the comparing goes on: past the traces'.
pub const OWN_FROM: usize = 1 << 41;

/// The lead that tells what `lead` told, among leads made later: the same, or the group its two panels turned out to
/// be of. Its place among them.
pub fn held(leads: &[Lead], lead: &Lead) -> Option<usize> {
    let of_panels = matches!(lead.kind.as_str(), "reuse" | "alike");
    leads.iter().position(|one| one.same(lead)).or_else(|| leads.iter().position(|one| lead.is_own() && one.is_of(lead.first, lead.second))).or_else(|| leads.iter().position(|one| of_panels && one.kind == "alike" && [lead.first, lead.second].iter().all(|id| one.panels().any(|panel| panel == *id))))
}

/// What was looked at among earlier leads was looked at in later ones. A pair that went into a group was not: the group
/// says something else.
pub fn carry_seen(before: &[Lead], leads: &mut [Lead]) {
    for lead in before.iter().filter(|lead| lead.seen) { if let Some(at) = held(leads, lead).filter(|at| leads[*at].kind == lead.kind) { leads[at].seen = true } }
}

/// What the points of a panel are like on the whole: the mean of their descriptions, one unit long, in each of the views
/// a panel is tried in. A panel with no points has nothing to it.
fn gist(descs: &[u8]) -> Vec<Vec<f32>> {
    let mut sums = [0u64; DIMS];
    for desc in descs.as_chunks::<DIMS>().0 { for (sum, value) in sums.iter_mut().zip(desc) { *sum += *value as u64 } }
    let points = (descs.len() / DIMS).max(1) as f32;
    let mean = sums.map(|sum| (sum as f32 / points).round() as u8);
    VIEWS.iter().map(|(mirrored, inverted)| {
        let view = viewed(&mean, *mirrored, *inverted).map(|value| value as f32);
        let long = view.iter().map(|value| value * value).sum::<f32>().sqrt().max(1.0);
        view.iter().map(|value| value / long).collect()
    }).collect()
}

/// How like two panels are on the whole (`gist`), in the view they are likest in: 1 when they are the same.
fn likeness(one: &[Vec<f32>], other: &[Vec<f32>]) -> f32 {
    other.iter().map(|view| one[0].iter().zip(view).map(|(one, other)| one * other).sum::<f32>()).fold(f32::MIN, f32::max)
}

/// The pairs in the order they are held against each other: those of one page first (a panel within itself among them),
/// then those of two pages, the units in each after the wholes, whose finds say theirs (`told`), and the liker two panels are (`gist`), the sooner. Every pair is compared whatever the order;
/// it only has the finds come early, so that the person has something to look at while the rest goes on, and loses little
/// by stopping it there.
///
/// Measured on 38 papers in December 2026, with a probe that was not kept (26 with a find, 462 finds): 393 finds were on one page, the panel within itself
/// counted in. Averaged over the papers, a find came after 59% of the pairs in the order of the panels, after 23% with the page
/// first, after 15% with the likeness as well. Parts of panels, turned over and relit, had their own panel as the
/// likest on average after 4% of the others. How the tones are spread did worse (17% and 8%), the shape of the box
/// worse still, and neither added anything to this one, which takes 0.04 ms a panel.
fn sooner(pairs: Vec<(usize, usize)>, pages: &[(usize, usize)], units: &[bool], gists: &[Vec<Vec<f32>>]) -> Vec<(usize, usize)> {
    let mut ranked: Vec<((bool, bool), f32, (usize, usize))> = pairs.into_iter().map(|(a, b)| ((pages[a] != pages[b], units[a] || units[b]), if a == b { 0.0 } else { 1.0 - likeness(&gists[a], &gists[b]) }, (a, b))).collect();
    ranked.sort_by(|one, other| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)).then(one.2.cmp(&other.2)));
    ranked.into_iter().map(|(_, _, pair)| pair).collect()
}

/// How a panel is compared, where that is not by its own pixels as they are: a panel on a light ground by how light it looks,
/// since what is stained there takes light away in some colours only; a small one with the pixels its file has of it.
#[derive(Clone, Debug, Default)]
pub struct Read {
    pub own: Option<Gray>,
    pub finer: Option<Gray>,
}

/// Hold the panels against each other (`Kin`) and read each for traces, the units with the panel they are of. `pixels` are the panels to compare, each by its
/// id with its own pixels (the strongest of the three colours); `read` says which are compared otherwise; `name` says what a panel is called, and `page` which
/// page it is on, by which it is settled what is compared first (`sooner`); `kept` is what was compared before, which
/// is not done again (`Kept::again` but for how like its panels are), and holds what is done here. `report` is told how far it is, and can ask what was found by then.
/// What comes are the leads, numbered, without their pictures, and what is to be said of the comparing; nothing when
/// `stop` ended it, with what was compared by then in `kept` (`Kept::result`).
pub fn compare(pixels: &[(usize, Gray)], read: &BTreeMap<usize, Read>, name: &dyn Fn(usize) -> String, page: &dyn Fn(usize) -> (usize, usize), kept: &mut Kept, stop: &(dyn Fn() -> bool + Sync), report: &mut dyn FnMut(Progress, &Finds)) -> Option<Compared> {
    let (small, taken): (Vec<&(usize, Gray)>, Vec<&(usize, Gray)>) = pixels.iter().partition(|(_, gray)| !reuse::big_enough(gray.w, gray.h) || panels::content(gray) < panels::MIN_CONTENT);
    kept.small = small.iter().map(|(id, _)| *id).collect();
    kept.age();
    let total = taken.len();
    let id = |at: usize| taken[at].0;
    let order = places(&taken.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    let pages: Vec<(usize, usize)> = taken.iter().map(|(id, _)| page(*id)).collect();
    // Of one page all of them, none is nearer than another by it.
    let several = pages.iter().any(|one| *one != pages[0]);
    let near = |(a, b): (usize, usize)| several && pages[a] == pages[b];
    let two = |of: &[(usize, usize)]| of.iter().filter(|(a, b)| a != b).count();
    // Only what is not known yet is done, and only the panels that takes are made ready for it.
    let every: Vec<(usize, usize)> = reuse::every_pair(total).into_iter().filter(|(a, b)| kept.kin.meet(id(*a), id(*b))).collect();
    let units: Vec<bool> = (0..total).map(|at| kept.kin.whole(id(at)).is_some()).collect();
    let of_page = every.iter().filter(|pair| pair.0 != pair.1 && near(**pair)).count();
    let steps = Steps { panels: total, near: of_page, far: every.iter().filter(|(a, b)| a != b).count() - of_page };
    let all = steps.near + steps.far;
    let left: Vec<(usize, usize)> = every.into_iter().filter(|(a, b)| !kept.done.contains(&(id(*a), id(*b))) || kept.again && kept.blind.contains(&(id(*a), id(*b)))).collect();
    let mut wanted = vec![false; total];
    for (a, b) in &left { (wanted[*a], wanted[*b]) = (true, true) }
    let needed: Vec<usize> = (0..total).filter(|at| wanted[*at]).collect();
    let grays: Vec<(&Gray, Option<&Gray>)> = needed.iter().map(|at| {
        let read = read.get(&id(*at));
        (read.and_then(|read| read.own.as_ref()).unwrap_or(&taken[*at].1), read.and_then(|read| read.finer.as_ref()))
    }).collect();
    let mut seen = reuse::seen_all(&grays, stop, &mut |done| report(Progress::Ready(done, needed.len()), &Finds { kept, order: &order, steps, worked: 0.0, name }));
    for (one, at) in seen.iter_mut().zip(&needed) { one.unit = units[*at] }
    if stop() { return None }
    let mut place = vec![0; total];
    for (n, at) in needed.iter().enumerate() { place[*at] = n }
    let gists: Vec<Vec<Vec<f32>>> = seen.iter().map(|one| gist(&one.found.descs)).collect();
    let asked = sooner(left.iter().map(|(a, b)| (place[*a], place[*b])).collect(), &needed.iter().map(|at| pages[*at]).collect::<Vec<_>>(), &needed.iter().map(|at| units[*at]).collect::<Vec<_>>(), &gists);
    let (first, then): (Vec<(usize, usize)>, Vec<(usize, usize)>) = asked.into_iter().partition(|(a, b)| near((needed[*a], needed[*b])));
    // A panel searched within itself is held against itself in one view.
    let takes = |(a, b): (usize, usize)| if a == b { reuse::takes(&seen[a], &seen[a]) / VIEWS.len() as f64 } else { reuse::takes(&seen[a], &seen[b]) };
    let (work, mut worked) = (first.iter().chain(&then).map(|pair| takes(*pair)).sum::<f64>().max(1.0), 0.0);
    let mut hold = |of: &[(usize, usize)], mut done: usize, said: &dyn Fn(usize) -> Progress, kept: &mut Kept, report: &mut dyn FnMut(Progress, &Finds)| reuse::scan(&seen, of, stop, &mut |(a, b), how, points| {
        let pair = (id(needed[a]), id(needed[b]));
        done += usize::from(a != b);
        worked += takes((a, b));
        // Compared again for how like they are, two that agree are there already.
        let anew = kept.done.insert(pair);
        kept.blind.remove(&pair);
        let itself = how.as_ref().is_some_and(|how| kept.itself(pair.0, pair.1, how));
        // Of two that were only laid on each other, nothing is known but whether they are one.
        if a != b && !itself && (points > 0 || units[needed[a]] == units[needed[b]]) { kept.liken(pair.0, pair.1, points, likeness(&gists[a], &gists[b])) }
        if let Some(how) = how.filter(|_| anew && !itself) { kept.found.push((pair.0, pair.1, how)) }
        report(said(done), &Finds { kept, order: &order, steps, worked: worked / work, name });
    });
    hold(&first, steps.near - two(&first), &|done| Progress::Paged(done, steps.near), kept, report);
    if stop() { return None }
    let through = first.iter().map(|pair| takes(*pair)).sum::<f64>() / work;
    let wholes: Vec<&&(usize, Gray)> = taken.iter().zip(&units).filter(|(_, unit)| !**unit).map(|(one, _)| one).collect();
    for (n, (id, gray)) in wholes.iter().enumerate() {
        report(Progress::Traced(n, wholes.len()), &Finds { kept, order: &order, steps, worked: through, name });
        if stop() { return None }
        kept.traced.entry(*id).or_insert_with(|| (traces::readable(gray), traces::inspect(gray).into_iter().map(|trace| Lead { kind: trace.what.into(), first: *id, second: *id, score: CANDIDATE, detail: trace.detail, outline: trace.outline, ..Default::default() }).collect()));
    }
    hold(&then, all - two(&then), &|done| Progress::Compared(done, all), kept, report);
    if stop() && !then.iter().all(|(a, b)| kept.done.contains(&(id(needed[*a]), id(needed[*b])))) { return None }
    Some(kept.concluded(&order, name))
}

/// Pairs of panels that hang together in a group of `FAMILY` or more made one lead for the group, which keeps the
/// surest pair as what is shown; the other leads as they are.
fn families(leads: Vec<Lead>, name: &dyn Fn(usize) -> String) -> Vec<Lead> {
    let mut group: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    fn head(group: &std::collections::HashMap<usize, usize>, mut id: usize) -> usize {
        while let Some(next) = group.get(&id).filter(|next| **next != id) { id = *next }
        id
    }
    for lead in leads.iter().filter(|lead| lead.kind == "reuse") {
        let (a, b) = (head(&group, lead.first), head(&group, lead.second));
        group.insert(a.max(b), a.min(b));
        group.entry(a.min(b)).or_insert(a.min(b));
    }
    let mut members: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for id in group.keys() { members.entry(head(&group, *id)).or_default().push(*id) }
    let mut kept: Vec<Lead> = vec![];
    let mut made: Vec<usize> = vec![];
    for lead in leads {
        let of = if lead.kind == "reuse" { head(&group, lead.first) } else { usize::MAX };
        let Some(all) = members.get(&of).filter(|all| all.len() >= FAMILY) else {
            kept.push(lead);
            continue;
        };
        // The pairs come surest first: the first of a group stands for it.
        if made.contains(&of) { continue }
        made.push(of);
        let mut all = all.clone();
        all.sort();
        let also: Vec<usize> = all.iter().copied().filter(|id| *id != lead.first && *id != lead.second).collect();
        let named: Vec<String> = all.iter().take(6).map(|id| name(*id)).collect();
        kept.push(Lead { kind: "alike".into(), score: ALIKE, detail: format!("{} 个子图彼此相似：{}{}。同一张底图换了着色或标注（一张细胞图上逐个基因着色）时会这样；框出的是其中最像的一对。", all.len(), named.join("、"), if all.len() > 6 { " 等" } else { "" }), also, ..lead });
    }
    kept
}

impl Picturing {
    pub fn new(title: &str, sources: Vec<Source>) -> Picturing {
        Picturing { id: crate::model::new_id("G"), created_at: crate::time::now_iso(), title: title.trim().to_string(), sources, next: 1, ..Default::default() }
    }

    /// A record read back after the program was closed while it worked: comparing waits for the person again,
    /// and so does a reading of the files that did not end.
    pub fn resumed(mut self) -> Picturing {
        if self.stage == Stage::Comparing {
            // What it had done is beside the record, up to a moment before; the leads are made of that anew (`lost`).
            (self.stage, self.stopped) = (Stage::Choosing, self.stopped.or(Some((0, self.pairs().1))));
            self.checks.clear();
        }
        if self.stage == Stage::Finding && self.error.is_empty() {
            let read: Vec<bool> = (0..self.sources.len()).map(|at| self.figures.iter().any(|figure| figure.source == at)).collect();
            for (source, read) in self.sources.iter_mut().zip(read) {
                if !read && source.error.is_empty() { source.error = UNREAD.into() }
            }
            if self.figures.is_empty() { self.error = UNREAD.into() } else { self.stage = Stage::Choosing }
        }
        self
    }

    pub fn figure(&self, id: usize) -> Option<&Figure> {
        self.figures.iter().find(|figure| figure.id == id)
    }

    pub fn panel(&self, id: usize) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.id == id)
    }

    pub fn panels_of(&self, figure: usize) -> impl Iterator<Item = &Panel> {
        self.panels.iter().filter(move |panel| panel.figure == figure)
    }

    pub fn lead(&self, id: usize) -> Option<&Lead> {
        self.leads.iter().find(|lead| lead.id == id)
    }

    /// Where a lead is, one look after another: first the figures of the two panels that stand for it, each with every panel
    /// of it that is there; then, of a group that is on more figures, each of those by itself.
    pub fn places(&self, lead: &Lead) -> Vec<Vec<(usize, Vec<usize>)>> {
        let (mut figures, mut first): (Vec<(usize, Vec<usize>)>, usize) = (vec![], 0);
        for (nth, id) in lead.panels().enumerate() {
            let Some(panel) = self.panel(id) else { continue };
            match figures.iter_mut().find(|(figure, _)| *figure == panel.figure) {
                Some((_, own)) => if !own.contains(&id) { own.push(id) },
                None => figures.push((panel.figure, vec![id])),
            }
            if nth < 2 { first = figures.len() }
        }
        let others = figures.split_off(first);
        Some(figures).filter(|figures| !figures.is_empty()).into_iter().chain(others.into_iter().map(|one| vec![one])).collect()
    }

    /// Whether a figure is all there is of its file, which it is called by: a picture, or a page that is the whole PDF.
    pub fn is_file(&self, figure: &Figure) -> bool {
        figure.page == 0 || figure.whole && figure.label.is_empty() && self.sources.get(figure.source).is_some_and(|source| source.pages == 1)
    }

    /// What a figure is called: by its legend, else by its page, else by its file.
    pub fn figure_name(&self, id: usize) -> String {
        let Some(figure) = self.figure(id) else { return String::new() };
        let file = if self.sources.len() > 1 { self.sources.get(figure.source).map_or(String::new(), |source| format!("{} · ", source.name)) } else { String::new() };
        if self.is_file(figure) { return self.sources.get(figure.source).map_or(String::new(), |source| source.name.clone()) }
        if !figure.label.is_empty() { return format!("{file}{}", figure.label) }
        if figure.whole { return format!("{file}第 {} 页", figure.page) }
        let nth = self.figures.iter().filter(|other| other.source == figure.source && other.page == figure.page).position(|other| other.id == id).unwrap_or(0) + 1;
        format!("{file}第 {} 页图 {nth}", figure.page)
    }

    /// The page a panel is on: its file's place and the page's number, 0 for the one picture a picture file is.
    pub fn page_of(&self, panel: usize) -> (usize, usize) {
        self.panel(panel).and_then(|panel| self.figure(panel.figure)).map_or((0, 0), |figure| (figure.source, figure.page))
    }

    /// What a panel is called: its figure, and its place among the figure's panels.
    pub fn panel_name(&self, id: usize) -> String {
        let Some(panel) = self.panel(id) else { return String::new() };
        format!("{} 子图 {}", self.figure_name(panel.figure), self.nth(id))
    }

    /// A panel's place among the panels of its figure that are no units, and a unit's in its panel after that: 3, and 3-2.
    pub fn nth(&self, id: usize) -> String {
        let Some(panel) = self.panel(id) else { return String::new() };
        let place = |of: usize, id: usize| self.panels_of(panel.figure).filter(|other| other.of == of).position(|other| other.id == id).unwrap_or(0) + 1;
        if panel.of == 0 { place(0, id).to_string() } else { format!("{}-{}", place(0, panel.of), place(panel.of, id)) }
    }

    /// The units of a panel.
    pub fn units(&self, of: usize) -> impl Iterator<Item = &Panel> {
        self.panels.iter().filter(move |panel| of > 0 && panel.of == of)
    }

    /// The figures and their proposed panels are in: they wait for the person.
    pub fn found(&mut self, sources: Vec<Source>, figures: Vec<(Figure, Vec<Proposed>)>) {
        (self.sources, self.figures, self.panels) = (vec![], vec![], vec![]);
        let first = self.reading(sources.clone());
        self.read(first, sources, figures);
    }

    /// More files are handed in and being read: those there already stay as the person left them. Where the new ones
    /// begin among the sources.
    pub fn reading(&mut self, sources: Vec<Source>) -> usize {
        let first = self.sources.len();
        self.sources.extend(sources);
        self.error.clear();
        self.touched();
        self.stage = Stage::Finding;
        first
    }

    /// What reading the files from `first` on brought: their figures come after those there, each figure's source
    /// counted among the files that were read. With no figure in any file there is nothing to go on (`error`).
    pub fn read(&mut self, first: usize, sources: Vec<Source>, figures: Vec<(Figure, Vec<Proposed>)>) {
        self.sources.truncate(first);
        self.sources.extend(sources);
        for (mut figure, proposed) in figures {
            (figure.id, figure.source) = (self.next.max(1), figure.source + first);
            self.next = figure.id + 1;
            self.put(figure.id, proposed);
            self.figures.push(figure);
        }
        self.settle();
    }

    /// A page the person took for a figure, of a file read before: it comes after the figures there. Its id. A file
    /// nothing was found in is one something was found in now.
    pub fn take(&mut self, source: usize, mut figure: Figure, proposed: Vec<Proposed>) -> Option<usize> {
        self.sources.get_mut(source)?.error.clear();
        let id = self.next.max(1);
        (figure.id, figure.source, self.next) = (id, source, id + 1);
        self.figures.push(figure);
        self.repropose(id, proposed);
        self.settle();
        Some(id)
    }

    /// The record as it was before something was changed, or is again after that was taken back: its figures, panels
    /// and what was found of them. A number once given is not given again, so what was compared of a panel holds; and
    /// what was done stays in the log.
    pub fn back_to(&mut self, then: Picturing) {
        let (next, operations, leads) = (self.next.max(then.next), std::mem::take(&mut self.operations), std::mem::take(&mut self.leads));
        *self = Picturing { next, operations, ..then };
        self.take_own(&leads);
    }

    /// A figure is none after all: it goes, with its panels.
    pub fn give_back(&mut self, figure: usize) {
        self.figures.retain(|one| one.id != figure);
        self.panels.retain(|panel| panel.figure != figure);
        self.touched();
        self.settle();
    }

    /// A file is taken away, with its figures and their panels.
    pub fn drop_source(&mut self, at: usize) {
        if at >= self.sources.len() { return }
        self.sources.remove(at);
        let gone: Vec<usize> = self.figures.iter().filter(|figure| figure.source == at).map(|figure| figure.id).collect();
        self.figures.retain(|figure| figure.source != at);
        for figure in self.figures.iter_mut().filter(|figure| figure.source > at) { figure.source -= 1 }
        self.panels.retain(|panel| !gone.contains(&panel.figure));
        self.touched();
        self.settle();
    }

    /// Where the files leave the check: at the panels, or with nothing to go on and why.
    pub(super) fn settle(&mut self) {
        let why = self.sources.iter().find(|source| !source.error.is_empty()).map_or("没有可以核查的图片。".to_string(), |source| format!("{}：{}", source.name, source.error));
        (self.stage, self.error) = if self.figures.is_empty() { (Stage::Finding, why) } else { (Stage::Choosing, String::new()) };
    }

    /// The files could not be read for figures.
    pub fn failed(&mut self, error: String) {
        self.error = error;
    }

    /// A panel drawn by hand. `left` and `why` are what `judged` says of its pixels. Its id.
    pub fn draw(&mut self, figure: usize, rect: Box4, why: &str) -> Option<usize> {
        self.figure(figure)?;
        let id = self.next.max(1);
        self.next = id + 1;
        // Among its figure's panels in reading order, as the proposed ones are.
        self.panels.push(Panel { id, figure, of: 0, rect, by_hand: true, left: false, why: why.to_string() });
        self.touched();
        Some(id)
    }

    /// A panel moved or resized by hand. The units it was cut into by hand go with it; those the picture showed the seams of stay
    /// where the seams are.
    pub fn reshape(&mut self, id: usize, rect: Box4) {
        self.touched();
        let Some(was) = self.panel(id).map(|panel| panel.rect) else { return };
        let units: Vec<usize> = self.units(id).filter(|unit| unit.by_hand).map(|unit| unit.id).collect();
        self.struck.retain(|(_, first, second)| ![*first, *second].iter().any(|one| *one == id || units.contains(one)));
        let along = |v: usize, low: usize| {
            let (from, to) = (was[low + 2].saturating_sub(was[low]).max(1), rect[low + 2].saturating_sub(rect[low]));
            (rect[low] as f32 + (v as f32 - was[low] as f32) * to as f32 / from as f32).round().clamp(rect[low] as f32, rect[low + 2] as f32) as usize
        };
        for panel in self.panels.iter_mut() {
            if units.contains(&panel.id) { panel.rect = [along(panel.rect[0], 0), along(panel.rect[1], 1), along(panel.rect[2], 0), along(panel.rect[3], 1)] }
            if panel.id == id { (panel.rect, panel.by_hand) = (rect, true) }
        }
    }

    /// A panel goes, and its units with it.
    pub fn remove(&mut self, id: usize) {
        self.panels.retain(|panel| panel.id != id && (panel.of != id || id == 0));
        self.touched();
    }

    /// The person cuts a panel into so many rows and columns, in place of the units it had; into one of each it has none. They are
    /// compared when it is. Whether it could be: no unit is a sliver, and a unit is not cut again.
    pub fn part(&mut self, id: usize, rows: usize, columns: usize) -> bool {
        let Some(at) = self.panels.iter().position(|panel| panel.id == id && panel.of == 0) else { return false };
        let whole = self.panels[at].clone();
        let cells = if rows * columns == 1 { vec![] } else { panels::divided(whole.rect, rows, columns) };
        if cells.is_empty() && rows * columns != 1 { return false }
        self.panels.retain(|panel| panel.of != id);
        // The panel's own place: its units before this stood after it.
        let first = self.next.max(1);
        self.next = first + cells.len();
        self.panels.splice(at + 1..at + 1, cells.into_iter().enumerate().map(|(nth, rect)| Panel { id: first + nth, figure: whole.figure, of: id, rect, by_hand: true, left: whole.left, why: String::new() }));
        self.touched();
        true
    }

    /// How many rows and columns the units of a panel stand in; one of each without any.
    pub fn parted(&self, id: usize) -> (usize, usize) {
        let count = |low: usize| {
            let mut spans: Vec<(usize, usize)> = self.units(id).map(|unit| (unit.rect[low + 2], unit.rect[low])).collect();
            spans.sort();
            // So many of them one after another, none before the last one is nearly through.
            let (mut found, mut through) = (0, 0);
            for (to, from) in spans { if found == 0 || from + (to - from) / 4 >= through { (found, through) = (found + 1, to) } }
            found.max(1)
        };
        (count(1), count(0))
    }

    /// Leave a panel out of comparing, or take it in: the person's from then on. Its units go with it, but for those that were
    /// left out for themselves.
    pub fn leave(&mut self, id: usize, left: bool) {
        for panel in self.panels.iter_mut().filter(|panel| panel.id == id || id > 0 && panel.of == id && panel.why.is_empty()) { (panel.left, panel.why) = (left, String::new()) }
        self.touched();
    }

    /// Leave every panel of a figure out, or take them all in.
    pub fn leave_figure(&mut self, figure: usize, left: bool) {
        for panel in self.panels.iter_mut().filter(|panel| panel.figure == figure) { (panel.left, panel.why) = (left, String::new()) }
        self.touched();
    }

    /// A figure's panels as they were proposed anew, in place of what it had.
    pub fn repropose(&mut self, figure: usize, proposed: Vec<Proposed>) {
        self.panels.retain(|panel| panel.figure != figure);
        self.put(figure, proposed);
        self.touched();
    }

    /// Proposed panels put after those there, each with its units after it.
    fn put(&mut self, figure: usize, proposed: Vec<Proposed>) {
        for one in proposed {
            let whole = self.next;
            for (nth, one) in std::iter::once(&one).chain(&one.units).enumerate() {
                self.panels.push(Panel { id: self.next, figure, of: if nth == 0 { 0 } else { whole }, rect: one.rect, by_hand: false, left: one.left, why: one.why.into() });
                self.next += 1;
            }
        }
    }

    /// Take in the leads a person took down of panels that are here.
    pub(super) fn take_own(&mut self, leads: &[Lead]) {
        let own: Vec<&Lead> = leads.iter().filter(|lead| lead.panels().all(|id| self.panel(id).is_some())).collect();
        let mut all = std::mem::take(&mut self.leads);
        put_own(&mut all, own.into_iter(), 0);
        self.leads = all;
    }

    /// The person takes two panels down as a lead of their own, with how they agree where that is known. Its number; that of the
    /// lead there is of the two already, which counts again if it was struck out.
    pub fn note(&mut self, first: usize, second: usize, found: Option<Match>) -> Option<usize> {
        if first == second || self.panel(first).is_none() || self.panel(second).is_none() { return None }
        self.struck.retain(|(kind, a, b)| kind != OWN || ![(first, second), (second, first)].contains(&(*a, *b)));
        if let Some(lead) = self.leads.iter_mut().find(|lead| lead.is_of(first, second)) {
            (lead.cut, lead.seen) = (false, true);
            return Some(lead.id);
        }
        let id = self.leads.iter().map(|lead| lead.id).max().unwrap_or(0) + 1;
        self.leads.push(Lead { id, kind: OWN.into(), first, second, score: CANDIDATE, detail: OWN_WORDS.into(), found, seen: true, ..Default::default() });
        Some(id)
    }

    /// The panels changed: what was found of the old ones no longer holds. What was struck out of it is remembered, and what the
    /// person took down of panels that are still there stays.
    pub(super) fn touched(&mut self) {
        self.stopped = None;
        for lead in self.leads.iter().filter(|lead| lead.cut) {
            let struck = (lead.kind.clone(), lead.first, lead.second);
            if !self.struck.contains(&struck) { self.struck.push(struck) }
        }
        if self.stage == Stage::Done { self.stage = Stage::Choosing }
        let leads = std::mem::take(&mut self.leads);
        self.take_own(&leads);
        (self.checks, self.untraced) = (vec![], 0);
    }

    /// Back to the panels from what was found.
    pub fn choose_again(&mut self) {
        if self.stage == Stage::Done { self.stage = Stage::Choosing }
    }

    /// Whether what was found is still there to go back to: no panel was changed since.
    pub fn settled(&self) -> bool {
        self.stage == Stage::Choosing && !self.checks.is_empty()
    }

    /// Back to what was found, from panels that were only looked at again.
    pub fn back_to_leads(&mut self) {
        if self.settled() { self.stage = Stage::Done }
    }

    /// The comparing was stopped, with so many pairs compared of so many: it waits for the person.
    pub fn stop(&mut self, done: usize, of: usize) {
        if self.stage == Stage::Comparing { (self.stage, self.stopped) = (Stage::Choosing, Some((done, of))) }
    }

    /// Whether the comparing ended without a word, as the program was closed on it, and its result is yet to be made of what
    /// was kept.
    pub fn lost(&self) -> bool {
        self.stage == Stage::Choosing && self.stopped.is_some() && self.checks.is_empty()
    }

    /// The comparing begins, or goes on from where it was stopped: the leads there are stay until it ends, and what was struck
    /// out of them is struck out then.
    pub fn begin(&mut self) {
        for lead in self.leads.clone().iter().filter(|lead| lead.cut) { self.strike(lead, true) }
        self.stage = Stage::Comparing;
    }

    /// The panels that are compared: (all, of them compared).
    pub fn counts(&self) -> (usize, usize) {
        (self.panels.len(), self.panels.iter().filter(|panel| !panel.left).count())
    }

    /// The panels to compare, each with its figure and its box.
    pub fn compared(&self) -> Vec<&Panel> {
        self.panels.iter().filter(|panel| !panel.left).collect()
    }

    /// How many panels are held against each other, and the pairs that makes.
    pub fn pairs(&self) -> (usize, usize) {
        (self.counts().1, Kin::of(self).pairs(self.panels.iter().filter(|panel| !panel.left).map(|panel| panel.id)))
    }

    /// What comparing brought, all of it or a part (`stopped`). What was struck out before a panel was changed or the rest
    /// was compared is struck out still, and what was looked at was. What the person took down is there after it.
    pub fn finish(&mut self, came: Compared) {
        let before = std::mem::replace(&mut self.leads, came.leads);
        self.take_own(&before);
        (self.checks, self.untraced, self.stage, self.error, self.stopped) = (came.checks, came.untraced, Stage::Done, String::new(), came.partial);
        carry_seen(&before, &mut self.leads);
        let cut: Vec<bool> = self.leads.iter().map(|lead| self.is_struck(lead)).collect();
        for (lead, cut) in self.leads.iter_mut().zip(cut) { lead.cut = cut }
        // Not found again in a part, it may be in the rest.
        let leads = &self.leads;
        self.struck.retain(|(kind, first, second)| came.partial.is_some() && !leads.iter().any(|lead| (&lead.kind, lead.first, lead.second) == (kind, *first, *second)));
    }

    /// Whether a lead was struck out before the leads of the end are there.
    pub fn is_struck(&self, lead: &Lead) -> bool {
        self.struck.iter().any(|(kind, first, second)| *kind == lead.kind && (*first, *second) == (lead.first, lead.second))
    }

    /// Strike out a lead found while the comparing goes on, or take it up again: so it is at the end (`finish`).
    pub fn strike(&mut self, lead: &Lead, cut: bool) {
        self.struck.retain(|(kind, first, second)| (kind, *first, *second) != (&lead.kind, lead.first, lead.second));
        if cut { self.struck.push((lead.kind.clone(), lead.first, lead.second)) }
    }

    pub fn cut(&mut self, id: usize, cut: bool) {
        if let Some(lead) = self.leads.iter_mut().find(|lead| lead.id == id) { lead.cut = cut }
    }

    /// The leads that still count.
    pub fn open(&self) -> usize {
        self.leads.iter().filter(|lead| !lead.cut).count()
    }

    /// The person had a lead open.
    pub fn see(&mut self, id: usize) {
        if let Some(lead) = self.leads.iter_mut().find(|lead| lead.id == id) { lead.seen = true }
    }

    /// One lead as a line of the record.
    pub fn lead_in_words(&self, lead: &Lead) -> String {
        let place = if lead.first == lead.second { self.panel_name(lead.first) } else if lead.kind == "alike" { format!("{} 等 {} 个子图", self.panel_name(lead.first), lead.also.len() + 2) } else { format!("{} 与 {}", self.panel_name(lead.first), self.panel_name(lead.second)) };
        let agree = lead.found.as_ref().map_or(String::new(), |found| if found.strip { format!("（整条对齐后相关 {:.3}）", found.pixel) } else { format!("（{} 对特征点一致，像素相关 {:.2}，噪点相关 {:.2}）", found.inliers, found.pixel, found.noise) });
        format!("- I{} 〔{}〕{place}：{}{agree}", lead.id, kind_label(&lead.kind), lead.detail)
    }

    /// The whole record as text, the leads the person struck out left off.
    pub fn record(&self) -> String {
        let mut record = format!("# 图片核查记录：《{}》\n\n{DISCLAIMER}\n\n", self.title);
        record.push_str(&format!("核查的文件：{}。\n", self.sources.iter().map(|source| if source.error.is_empty() { source.name.clone() } else { format!("{} 没有读成：{}", source.name, source.error) }).collect::<Vec<_>>().join("；")));
        let (all, compared) = self.counts();
        record.push_str(&format!("{} 张图，{all} 个子图，其中 {compared} 个参与比对（其余是图表、示意图或被排除的）。\n", self.figures.len()));
        for check in &self.checks { record.push_str(&format!("{check}\n")) }
        record.push_str(&format!("{NOT_DONE}\n\n## 线索\n\n"));
        let kept: Vec<&Lead> = self.leads.iter().filter(|lead| !lead.cut).collect();
        if kept.is_empty() { record.push_str(if self.stopped.is_some() { "比过的部分里没有找到重复或单图痕迹，其余的还没有看。没有找到不等于图片没有问题。\n" } else { "没有找到重复或单图痕迹。没有找到不等于图片没有问题。\n" }) }
        for lead in kept {
            record.push_str(&self.lead_in_words(lead));
            record.push('\n');
        }
        record.push_str("\n放大的插图、同一样品有意重复展示、通道与合成图、已声明的拼接都会留下同样的痕迹，每一条都要对照图注和原图判断。\n");
        record
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::sift::tests::textured;

    fn record() -> Picturing {
        let mut run = Picturing::new("paper", vec![Source { name: "paper.pdf".into(), pages: 9, ..Default::default() }]);
        let figure = |page: usize, label: &str| Figure { page, label: label.into(), picture: format!("f{page}.png"), w: 600, h: 400, ..Default::default() };
        let boxed = |rect: Box4, why: &'static str| Proposed { rect, left: !why.is_empty(), why, units: vec![] };
        run.found(run.sources.clone(), vec![
            (figure(3, "Fig. 1"), vec![boxed([0, 0, 290, 400], ""), boxed([310, 0, 600, 400], EMPTY)]),
            (figure(5, ""), vec![boxed([0, 0, 600, 400], "")]),
        ]);
        run
    }

    #[test]
    fn figures_and_panels_are_numbered_and_named() {
        let mut run = record();
        assert_eq!((run.stage, run.figures.iter().map(|figure| figure.id).collect::<Vec<_>>(), run.panels.iter().map(|panel| panel.id).collect::<Vec<_>>()), (Stage::Choosing, vec![1, 4], vec![2, 3, 5]));
        assert_eq!((run.figure_name(1), run.figure_name(4), run.panel_name(3), run.panel_name(5)), ("Fig. 1".to_string(), "第 5 页图 1".to_string(), "Fig. 1 子图 2".to_string(), "第 5 页图 1 子图 1".to_string()));
        assert_eq!(run.counts(), (3, 2));
        // What was left out at first is the person's once they say.
        run.leave(3, false);
        assert_eq!((run.counts(), run.panel(3).unwrap().why.as_str()), ((3, 3), ""));
        run.leave_figure(1, true);
        assert_eq!(run.compared().iter().map(|panel| panel.id).collect::<Vec<_>>(), vec![5]);
        // Drawn, moved and removed by hand.
        let id = run.draw(4, [10, 10, 200, 200], EMPTY).unwrap();
        assert_eq!((id, run.panel(id).unwrap().by_hand, run.panel(id).unwrap().why.as_str()), (6, true, EMPTY));
        assert_eq!(run.draw(99, [0, 0, 9, 9], ""), None);
        run.reshape(5, [0, 0, 300, 400]);
        assert!(run.panel(5).unwrap().by_hand && run.panel(5).unwrap().rect == [0, 0, 300, 400]);
        run.remove(6);
        run.repropose(4, vec![Proposed { rect: [0, 0, 100, 100], left: false, why: "", units: vec![] }]);
        assert_eq!(run.panels_of(4).map(|panel| (panel.id, panel.by_hand)).collect::<Vec<_>>(), vec![(7, false)]);
        // A page taken for a figure by hand, and given back.
        run.sources[0].error = "没有找到图。".into();
        let id = run.take(0, Figure { page: 7, whole: true, w: 100, h: 100, ..Default::default() }, vec![Proposed { rect: [0, 0, 100, 100], left: false, why: "", units: vec![] }]).unwrap();
        assert_eq!((id, run.figure(id).map(|figure| (figure.whole, figure.source)), run.panels_of(id).count(), run.sources[0].error.as_str(), run.figure_name(id)), (8, Some((true, 0)), 1, "", "第 7 页".to_string()));
        run.sources[0].pages = 1;
        assert_eq!(run.figure_name(id), "paper.pdf");
        run.sources[0].pages = 9;
        run.give_back(id);
        assert_eq!((run.figure(id), run.panels_of(id).count(), run.stage), (None, 0, Stage::Choosing));
        assert_eq!(run.take(9, Figure::default(), vec![]), None);
        // Back to what it was, but for the numbers given since.
        let then = run.clone();
        let drawn = run.draw(4, [1, 1, 99, 99], "").unwrap();
        run.back_to(then.clone());
        assert_eq!((run.panels.clone(), run.next, run.draw(4, [1, 1, 99, 99], "")), (then.panels, drawn + 1, Some(drawn + 1)));
        run.remove(drawn + 1);
        // Several files: a figure says which it is of; a picture file is called by its name.
        run.sources.push(Source { name: "blot.png".into(), ..Default::default() });
        run.figures.push(Figure { id: 20, source: 1, ..Default::default() });
        assert_eq!((run.figure_name(1), run.figure_name(20)), ("paper.pdf · Fig. 1".to_string(), "blot.png".to_string()));
    }

    #[test]
    fn a_lead_says_where_it_is_on_its_figures() {
        let mut run = record();
        // Figure 1 has panels 2, 3 and 6, figure 4 panel 5, a third one panels 8 and 9.
        let more = run.draw(1, [0, 0, 90, 90], "").unwrap();
        let third = run.take(0, Figure { page: 8, w: 100, h: 100, ..Default::default() }, vec![Proposed { rect: [0, 0, 50, 50], left: false, why: "", units: vec![] }, Proposed { rect: [50, 0, 99, 50], left: false, why: "", units: vec![] }]).unwrap();
        assert_eq!((more, third), (6, 7));
        let outline = |x: f32| vec![[x, 0.0], [x + 9.0, 0.0], [x, 9.0]];
        let found = Some(Match { outline_1: outline(1.0), outline_2: outline(2.0), ..Default::default() });
        let lead = |kind: &str, first: usize, second: usize, also: Vec<usize>, found: Option<Match>| Lead { kind: kind.into(), first, second, also, found, ..Default::default() };
        // Of one figure, of two, and within one panel, where both places are of that panel.
        let one = lead("reuse", 2, 6, vec![], found.clone());
        assert_eq!((run.places(&one), one.outlines(2), one.outlines(6), one.outlines(3)), (vec![vec![(1, vec![2, 6])]], vec![&outline(1.0)], vec![&outline(2.0)], vec![]));
        assert_eq!(run.places(&lead("reuse", 3, 5, vec![], found.clone())), vec![vec![(1, vec![3]), (4, vec![5])]]);
        let within = lead("within", 5, 5, vec![], found.clone());
        assert_eq!((run.places(&within), within.outlines(5)), (vec![vec![(4, vec![5])]], vec![&outline(1.0), &outline(2.0)]));
        // A trace has an outline of its own; one with none has nothing to outline.
        let trace = Lead { outline: outline(3.0), ..lead("seam", 2, 2, vec![], None) };
        assert_eq!((trace.outlines(2), lead("seam", 2, 2, vec![], None).outlines(2)), (vec![&outline(3.0)], vec![]));
        // A group: the figures of its surest pair with all of it that is there, then the others one by one.
        let group = lead("alike", 2, 5, vec![3, 6, 8, 9], found.clone());
        assert_eq!(run.places(&group), vec![vec![(1, vec![2, 3, 6]), (4, vec![5])], vec![(7, vec![8, 9])]]);
        assert_eq!((group.outlines(5), group.outlines(8)), (vec![&outline(2.0)], vec![]));
        assert_eq!([2, 5, 9, 7].map(|panel| group.is_about(panel)), [true, true, true, false]);
        // Panels that are gone are nowhere.
        assert!(run.places(&lead("reuse", 90, 91, vec![], found)).is_empty());
    }

    #[test]
    fn panels_are_compared_and_what_changes_them_takes_the_leads_away() {
        let mut run = record();
        let whole = textured(260, 200, 41);
        let pixels = vec![(2, whole.clone()), (5, whole.cut([20, 20, 240, 180])), (3, Gray { w: 20, h: 300, px: vec![9.0; 6000] })];
        let mut said = vec![];
        let mut kept = Kept::default();
        kept.fit(&run);
        let came = compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| false, &mut |progress, _| said.push(progress)).unwrap();
        let Compared { leads, checks, .. } = came.clone();
        assert_eq!(leads.iter().map(|lead| (lead.id, lead.kind.as_str(), lead.first, lead.second)).collect::<Vec<_>>(), vec![(1, "reuse", 2, 5)]);
        assert!(leads[0].detail.starts_with("第 5 页图 1 子图 1是Fig. 1 子图 1的局部"), "{}", leads[0].detail);
        assert_eq!(checks, vec!["2 个子图两两比对（1 对），每个子图查图内重复和单图痕迹：找到 1 处重复、0 处单图痕迹。允许缩放、裁剪、旋转、镜像、反相、单向拉伸和调色。".to_string(), "1 个子图太小或几乎空白，没有参与比对。".to_string()]);
        assert!(said.contains(&Progress::Ready(2, 2)) && said.contains(&Progress::Compared(1, 1)) && said.contains(&Progress::Traced(1, 2)));
        let steps = Steps { panels: 100, near: 450, far: 4500 };
        assert_eq!((steps.parts(Progress::Ready(1, 2)), steps.parts(Progress::Paged(45, 450)), steps.parts(Progress::Compared(2700, 4950))), ([0.5, 0.0, 0.0, 0.0], [1.0, 0.1, 0.0, 0.0], [1.0, 1.0, 1.0, 0.5]));
        assert!((steps.whole(Progress::Compared(4950, 4950)) - 1.0).abs() < 1e-4 && steps.whole(Progress::Traced(0, 100)) < 0.3 && steps.shares().iter().sum::<f32>() > 0.999);
        // Compared again, nothing is done that was done before, and the same comes of it.
        let mut said = vec![];
        assert_eq!(compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| false, &mut |progress, _| said.push(progress)).unwrap(), came);
        assert!(!said.iter().any(|progress| matches!(progress, Progress::Ready(..) | Progress::Compared(..))), "{said:?}");
        run.finish(came.clone());
        assert_eq!((run.stage, run.open()), (Stage::Done, 1));
        let words = run.record();
        assert!(words.contains("- I1 〔图片重复〕Fig. 1 子图 1 与 第 5 页图 1 子图 1：") && words.contains(DISCLAIMER) && words.contains("2 张图，3 个子图，其中 2 个参与比对"), "{words}");
        run.cut(1, true);
        assert!(run.open() == 0 && run.record().contains("没有找到重复或单图痕迹"));
        // Back to the panels, the leads are still there to come back to; a panel changed, and they are gone.
        run.choose_again();
        assert_eq!((run.stage, run.leads.len(), run.settled()), (Stage::Choosing, 1, true));
        run.back_to_leads();
        assert_eq!(run.stage, Stage::Done);
        run.choose_again();
        run.leave(3, false);
        assert_eq!((run.stage, run.leads.len(), run.settled()), (Stage::Choosing, 0, false));
        // Struck out before, the same lead is struck out when it is found again, but not of a panel that is another now.
        run.finish(came.clone());
        assert!(run.leads[0].cut && run.struck.is_empty());
        run.reshape(5, [0, 0, 500, 400]);
        run.finish(came);
        assert!(!run.leads[0].cut);
        // Read back mid-comparison, it waits for the person.
        run.stage = Stage::Comparing;
        assert_eq!(run.clone().resumed().stage, Stage::Choosing);
        assert!(!Picturing::new("x", vec![]).resumed().error.is_empty());
    }

    /// A panel of strips stacked with a thin line between them, not as white as the ground of a figure.
    fn stacked(strips: &[Gray]) -> Gray {
        let w = strips[0].w;
        let mut px = strips[0].px.clone();
        for strip in &strips[1..] {
            px.extend(vec![228.0; 2 * w]);
            px.extend(&strip.px);
        }
        Gray { w, h: px.len() / w, px }
    }

    #[test]
    fn a_panel_is_proposed_with_its_units() {
        let panel = stacked(&[textured(300, 60, 3), Gray { w: 300, h: 60, px: vec![90.0; 18000] }, textured(300, 60, 5)]);
        let mut figure = Gray { w: 340, h: 420, px: vec![255.0; 340 * 420] };
        for (from, gray) in [(20, &panel), (230, &textured(300, 180, 8))] { for y in 0..gray.h { figure.px[(from + y) * 340 + 20..(from + y) * 340 + 320].copy_from_slice(gray.row(y)) } }
        let found = propose(&Tones::gray(&figure), None);
        // The one that nothing is on is there and is not compared; the second panel is a whole.
        assert_eq!(found.iter().map(|one| (one.rect, one.left, one.units.iter().map(|unit| (unit.rect, unit.why)).collect::<Vec<_>>())).collect::<Vec<_>>(), vec![
            ([20, 20, 320, 204], false, vec![([20, 20, 320, 79], ""), ([20, 83, 320, 141], EMPTY), ([20, 145, 320, 204], "")]),
            ([20, 230, 320, 410], false, vec![]),
        ]);
        let mut run = Picturing::new("paper", vec![Source::default()]);
        run.found(run.sources.clone(), vec![(Figure { page: 1, label: "Fig. 1".into(), w: 340, h: 420, ..Default::default() }, found)]);
        assert_eq!(run.panels.iter().map(|panel| (panel.id, panel.of, run.nth(panel.id))).collect::<Vec<_>>(), [(2, 0, "1"), (3, 2, "1-1"), (4, 2, "1-2"), (5, 2, "1-3"), (6, 0, "2")].map(|(id, of, nth)| (id, of, nth.to_string())));
        assert_eq!((run.panel_name(4), run.units(2).count(), run.units(6).count()), ("Fig. 1 子图 1-2".to_string(), 3, 0));
        // A record of a build that knew of no units: each panel is a whole.
        let before = serde_json::from_str::<Panel>(r#"{"id":4,"figure":1,"rect":[0,0,9,9],"byHand":true,"left":false,"why":""}"#).unwrap();
        assert_eq!((before.id, before.of, before.by_hand), (4, 0, true));
    }

    #[test]
    fn a_panel_is_cut_into_rows_and_columns_and_its_units_go_with_it() {
        let mut run = record();
        run.leave(3, false);
        assert!(run.part(2, 2, 3) && !run.part(2, 40, 1) && !run.part(99, 2, 2));
        let units: Vec<(usize, Box4)> = run.units(2).map(|unit| (unit.id, unit.rect)).collect();
        assert_eq!((units.len(), units[0].1, units[5].1, run.parted(2), run.parted(3)), (6, [0, 0, 97, 200], [193, 200, 290, 400], (2, 3), (1, 1)));
        assert_eq!((run.panels[..8].iter().map(|panel| panel.of).collect::<Vec<_>>(), run.nth(units[4].0), run.nth(3)), (vec![0, 2, 2, 2, 2, 2, 2, 0], "1-5".to_string(), "2".to_string()));
        assert!(!run.part(units[0].0, 2, 2));
        // Moved and made larger, the cut goes with it; one that was drawn in to its row by hand keeps its share.
        run.reshape(2, [10, 20, 300, 420]);
        assert_eq!(run.units(2).map(|unit| unit.rect).nth(5), Some([203, 220, 300, 420]));
        run.reshape(2, [10, 20, 300, 220]);
        assert_eq!((run.units(2).map(|unit| unit.rect).nth(5), run.parted(2)), (Some([203, 120, 300, 220]), (2, 3)));
        // Cut anew, the units before are gone; not compared, nor are they, but for one ticked by itself, which is a whole then.
        assert!(run.part(2, 3, 1) && run.panels.iter().all(|panel| units.iter().all(|(id, _)| *id != panel.id)));
        let ids: Vec<usize> = run.units(2).map(|unit| unit.id).collect();
        run.leave(2, true);
        assert!(run.units(2).all(|unit| unit.left));
        run.leave(ids[1], false);
        assert_eq!((run.counts(), run.pairs()), ((6, 3), (3, 3)));
        run.leave(2, false);
        // Four wholes and units: the panel with the two others, and its three units with one another.
        assert_eq!(run.pairs(), (6, 6));
        // Into one of each it has none; and gone, they are gone with it.
        assert!(run.part(2, 1, 1) && run.units(2).count() == 0 && run.panel(2).is_some() && run.part(2, 2, 1));
        run.remove(2);
        assert_eq!(run.panels.iter().map(|panel| panel.id).collect::<Vec<_>>(), vec![3, 5]);
        // Those the picture showed stay at their seams when their panel is put right.
        run.repropose(1, vec![Proposed { rect: [0, 0, 100, 100], units: vec![Proposed { rect: [0, 0, 100, 48], ..Default::default() }, Proposed { rect: [0, 52, 100, 100], ..Default::default() }], ..Default::default() }]);
        let (whole, first) = (run.panels[1].id, run.panels[2].id);
        run.reshape(whole, [0, 5, 100, 105]);
        assert_eq!((run.panel(first).unwrap().rect, run.parted(whole)), ([0, 0, 100, 48], (2, 1)));
    }

    /// A row of a plate: round spots, the same size and as far apart as in every other, each with its own colonies, and with
    /// nothing on it, only the plate's grain.
    fn spotted(seed: u64, spots: usize) -> Gray {
        let mut state = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let mut next = move || { state ^= state << 13; state ^= state >> 7; state ^= state << 17; (state >> 40) as f32 / (1u64 << 24) as f32 };
        let (w, h) = (200, 56);
        let mut gray = Gray { w, h, px: vec![105.0; w * h] };
        for spot in 0..spots {
            let (cx, cy, r) = (36.0 + spot as f32 * 62.0 + next() * 3.0, 28.0 + next() * 2.0, 19.0);
            for y in 0..h { for x in 0..w { if (x as f32 - cx).hypot(y as f32 - cy) < r { gray.px[y * w + x] = 198.0 } } }
            // The thinner the drop, the more its colonies stand apart.
            for _ in 0..24 {
                let (turn, far, size, tone) = (next() * std::f32::consts::TAU, next().sqrt() * r, 1.5 + next() * 2.0, 18.0 + 22.0 * spot as f32);
                let (px, py) = (cx + far * turn.cos(), cy + far * turn.sin());
                for y in 0..h { for x in 0..w { gray.px[y * w + x] -= tone * (-((x as f32 - px).powi(2) + (y as f32 - py).powi(2)) / (2.0 * size * size)).exp() * if (x as f32 - cx).hypot(y as f32 - cy) < r { 1.0 } else { 0.0 } } }
            }
        }
        for v in gray.px.iter_mut() { *v += (next() - 0.5) * 6.0 }
        gray
    }

    /// Compare one figure with these panels, each with the boxes its units have in it.
    fn compared(panels: &[(Gray, Vec<Box4>)]) -> (Picturing, Kept, Compared) {
        let (mut top, mut proposed) = (0, vec![]);
        for (gray, units) in panels {
            let at = |[x0, y0, x1, y1]: Box4| Proposed { rect: [x0, y0 + top, x1, y1 + top], ..Default::default() };
            proposed.push(Proposed { units: units.iter().map(|unit| at(*unit)).collect(), ..at([0, 0, gray.w, gray.h]) });
            top += gray.h + 20;
        }
        let mut run = Picturing::new("paper", vec![Source::default()]);
        run.found(run.sources.clone(), vec![(Figure { page: 1, w: 400, h: top, ..Default::default() }, proposed)]);
        let mut wholes = panels.iter();
        let mut whole: Option<(&Gray, Box4)> = None;
        let pixels: Vec<(usize, Gray)> = run.panels.iter().map(|panel| {
            if panel.of == 0 { whole = wholes.next().map(|(gray, _)| (gray, panel.rect)) }
            let (gray, [_, from, ..]) = whole.unwrap();
            (panel.id, gray.cut([panel.rect[0], panel.rect[1] - from, panel.rect[2], panel.rect[3] - from]))
        }).collect();
        let mut kept = Kept::default();
        kept.fit(&run);
        let came = compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| false, &mut |_, _| {}).unwrap();
        (run, kept, came)
    }

    fn rows(gray: &Gray) -> Vec<Box4> {
        panels::units(gray, [0, 0, gray.w, gray.h])
    }

    #[test]
    fn a_row_copied_in_a_plate_is_found_and_two_rows_alike_are_not() {
        let row: Vec<Gray> = (1..=5).map(|seed| spotted(seed * 7, 3)).collect();
        let plain = stacked(&row);
        assert_eq!(rows(&plain).len(), 5);
        let (_, kept, came) = compared(&[(plain.clone(), rows(&plain))]);
        // Each row was held against each other, and the outlines agree as they do in any plate.
        assert_eq!((kept.done.iter().filter(|(a, b)| a != b).count(), kept.found.len(), came.leads.iter().filter(|lead| lead.found.is_some()).count()), (10, 0, 0));
        // The second once more as the fourth: a little larger, relit, with grain of its own.
        let larger = row[1].resized(210, 59).cut([5, 1, 205, 57]);
        let grain = spotted(99, 0);
        let again = Gray { px: larger.px.iter().zip(&grain.px).map(|(v, grain)| v * 0.9 + 14.0 + (grain - 105.0) * 0.6).collect(), ..larger };
        let copied = stacked(&[row[0].clone(), row[1].clone(), row[2].clone(), again, row[4].clone()]);
        let (run, kept, came) = compared(&[(copied.clone(), rows(&copied))]);
        let ids: Vec<usize> = run.units(run.panels[0].id).map(|unit| unit.id).collect();
        assert_eq!(kept.found.iter().filter(|(a, b, _)| ids.contains(a) && ids.contains(b)).map(|(a, b, _)| (*a, *b)).collect::<Vec<_>>(), vec![(ids[1], ids[3])]);
        // One lead, whether it was the rows or the plate they are in.
        assert_eq!(came.leads.iter().filter(|lead| lead.found.is_some()).count(), 1, "{:?}", came.leads);
    }

    #[test]
    fn a_unit_is_held_against_its_siblings_and_the_units_of_others() {
        // Two panels of strips, one of their strips with nothing on it, a strip by itself and a photograph.
        let one = stacked(&[textured(260, 60, 3), Gray { w: 260, h: 60, px: vec![90.0; 15600] }, textured(260, 60, 5)]);
        let other = stacked(&[textured(260, 60, 6), textured(260, 60, 7)]);
        let (mut run, kept, came) = compared(&[(one.clone(), rows(&one)), (other.clone(), rows(&other)), (textured(260, 60, 8), vec![]), (textured(260, 220, 9), vec![])]);
        let whole: Vec<usize> = run.panels.iter().filter(|panel| panel.of == 0).map(|panel| panel.id).collect();
        let units: Vec<Vec<usize>> = whole.iter().map(|of| run.units(*of).map(|unit| unit.id).collect()).collect();
        assert_eq!(units.iter().map(|units| units.len()).collect::<Vec<_>>(), vec![3, 2, 0, 0]);
        let held = |a: usize, b: usize| kept.done.contains(&(a.min(b), a.max(b)));
        assert!(held(units[0][0], units[0][2]) && held(units[0][0], units[1][1]) && held(units[1][0], whole[2]));
        // Not against its own panel, nor another that has units, nor one that is no strip: its panel is.
        assert!(!held(units[0][0], whole[0]) && !held(units[0][0], whole[1]) && !held(units[0][0], whole[3]) && held(whole[0], whole[3]));
        // Empty is like empty.
        assert!(kept.small.contains(&units[0][1]) && !kept.done.iter().any(|(a, b)| [a, b].contains(&&units[0][1])));
        // Six of the wholes, six of the four units, and each of those with the strip by itself: that many are said, before and after.
        assert_eq!((kept.through(&run), came.partial, came.checks.iter().any(|check| check.contains("（16 对；其中 4 个是子图里的小图"))), ((16, 16), None, true), "{:?}", came.checks);
        assert_eq!(run.pairs().1, 6 + 10 + 5);
        // A unit is read for traces with its panel.
        assert_eq!(kept.traced.keys().copied().collect::<Vec<_>>(), whole);
        // Where its panel is not compared, a unit is a whole.
        run.leave(whole[1], true);
        for unit in &units[1] { run.leave(*unit, false) }
        let mut kept = kept.clone();
        kept.fit(&run);
        assert!(kept.kin.meet(units[1][0], whole[3]) && !kept.kin.meet(units[0][0], whole[3]) && kept.through(&run).0 < kept.through(&run).1);
    }

    #[test]
    fn a_panel_and_the_one_that_holds_it_are_no_picture_used_twice() {
        let mut run = Picturing::new("paper", vec![Source { name: "paper.pdf".into(), pages: 9, ..Default::default() }]);
        let boxed = |rect: Box4| Proposed { rect, left: false, why: "", units: vec![] };
        run.found(run.sources.clone(), vec![(Figure { page: 1, picture: "f1.png".into(), w: 600, h: 400, ..Default::default() }, vec![boxed([10, 10, 270, 210]), boxed([30, 30, 250, 190]), boxed([300, 10, 520, 170])])]);
        let ids: Vec<usize> = run.panels.iter().map(|panel| panel.id).collect();
        // The second is a part of the first where it stands; the third is the same part put elsewhere.
        let whole = textured(260, 200, 41);
        let part = whole.cut([20, 20, 240, 180]);
        let pixels = vec![(ids[0], whole), (ids[1], part.clone()), (ids[2], part)];
        let mut kept = Kept::default();
        kept.fit(&run);
        compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| false, &mut |_, _| {}).unwrap();
        let mut found: Vec<(usize, usize)> = kept.found.iter().map(|(a, b, _)| (*a, *b)).collect();
        found.sort();
        assert_eq!(found, vec![(ids[0], ids[2]), (ids[1], ids[2])]);
        assert!(kept.done.contains(&(ids[0], ids[1])) && !kept.like[&ids[0]].iter().any(|like| like.panel == ids[1]));
        // What an earlier build wrote down of the two goes when it is read.
        let mut before = kept.clone();
        let how = Match { inliers: 99, outline_1: vec![[20.0, 20.0], [240.0, 180.0]], outline_2: vec![[0.0, 0.0], [220.0, 160.0]], ..Default::default() };
        before.found.push((ids[0], ids[1], how));
        before.fit(&run);
        assert_eq!(before, kept);
    }

    #[test]
    fn a_comparing_that_is_stopped_goes_on_from_what_was_compared() {
        let mut run = record();
        let whole = textured(260, 200, 41);
        let pixels = vec![(2, whole.clone()), (3, textured(260, 200, 42)), (5, whole.cut([20, 20, 240, 180]))];
        let name = |id: usize| format!("子图 {id}");
        let mut kept = Kept::default();
        kept.fit(&run);
        // Stopped once a pair is through; those begun by then are done, and where that was all it is at its end.
        let through = std::sync::atomic::AtomicUsize::new(0);
        let stop = || through.load(std::sync::atomic::Ordering::Relaxed) >= 1;
        let came = compare(&pixels, &BTreeMap::new(), &name, &|_| (0, 0), &mut kept, &stop, &mut |progress, _| if let Progress::Compared(done, _) = progress { through.store(done, std::sync::atomic::Ordering::Relaxed) });
        assert!(came.is_none_or(|came| came.partial.is_none() && kept.done.len() == 6));
        assert!(!kept.done.is_empty() && kept.done.len() <= 6);
        // Written and read back, it goes on, and comes to what one that was never stopped comes to.
        let mut kept: Kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        let (before, mut first) = (kept.through(&run).0, None);
        let on = compare(&pixels, &BTreeMap::new(), &name, &|_| (0, 0), &mut kept, &|| false, &mut |progress, _| if let Progress::Compared(done, of) = progress { first.get_or_insert((done, of)); }).unwrap();
        assert!(first.is_none_or(|(done, of)| of == 3 && done >= before), "{first:?} {before}");
        assert_eq!(Some(on), compare(&pixels, &BTreeMap::new(), &name, &|_| (0, 0), &mut Kept::default(), &|| false, &mut |_, _| {}));
        // What is known of a panel goes with its box.
        run.reshape(5, [0, 0, 300, 400]);
        kept.fit(&run);
        assert_eq!((kept.done.iter().copied().collect::<Vec<_>>(), kept.traced.keys().copied().collect::<Vec<_>>()), (vec![(2, 2), (2, 3), (3, 3)], vec![2, 3]));
        run.stage = Stage::Comparing;
        run.stop(3, 6);
        assert_eq!((run.stage, run.stopped), (Stage::Choosing, Some((3, 6))));
        run.leave(3, true);
        assert_eq!(run.stopped, None);
    }

    /// A record of one figure with so many panels, by their ids.
    fn row(panels: usize) -> (Picturing, Vec<usize>) {
        let mut run = Picturing::new("paper", vec![Source { name: "paper.pdf".into(), pages: 9, ..Default::default() }]);
        run.found(run.sources.clone(), vec![(Figure { page: 1, w: 90 * panels, h: 90, ..Default::default() }, (0..panels).map(|n| Proposed { rect: [n * 90, 0, n * 90 + 80, 80], left: false, why: "", units: vec![] }).collect())]);
        let ids = run.panels.iter().map(|panel| panel.id).collect();
        (run, ids)
    }

    /// What is known of the panels most like one, by their places, and which of them agree.
    fn known(likest: &Likest, run: &Picturing, ids: &[usize], at: usize) -> Vec<(usize, bool)> {
        let Known::Of(of, _) = likest.of(run, ids[at]) else { return vec![] };
        of.into_iter().map(|(id, how)| (ids.iter().position(|one| *one == id).unwrap(), how.is_some())).collect()
    }

    #[test]
    fn the_panels_most_like_one_are_those_with_most_points_and_then_the_likest() {
        let (mut run, ids) = row(6);
        let mut kept = Kept::default();
        kept.fit(&run);
        // More points first; with as many the likeness; with both the same the order of the record. Told both ways round, in
        // whatever order they are compared.
        let mut told = vec![(0, 1, 7, 0.5), (0, 2, 9, 0.1), (3, 0, 7, 0.6), (0, 4, 7, 0.5), (5, 0, 0, 0.9), (1, 2, 5, 0.5)];
        let orders = [told.clone(), { told.reverse(); told }];
        for told in orders {
            let mut kept = kept.clone();
            for (a, b, points, gist) in told { kept.liken(ids[a], ids[b], points, gist) }
            let likest = kept.likest();
            assert_eq!(known(&likest, &run, &ids, 0), vec![(2, false), (3, false), (1, false), (4, false), (5, false)]);
            assert_eq!((known(&likest, &run, &ids, 2), known(&likest, &run, &ids, 5)), (vec![(0, false), (1, false)], vec![(0, false)]));
        }
        for (a, b, points) in [(0, 1, 7), (0, 2, 9), (0, 3, 7), (0, 4, 3)] { kept.liken(ids[a], ids[b], points, 0.5) }
        // Those that agree come first, the surest first, with how they do from either side.
        let outline = |x: f32| vec![[x, 0.0], [x + 5.0, 0.0], [x, 5.0]];
        let how = |inliers: usize, x: f32| Match { inliers, scale: 2.0, outline_1: outline(x), outline_2: outline(x + 50.0), ..Default::default() };
        kept.found = vec![(ids[0], ids[4], how(12, 1.0)), (ids[3], ids[0], how(40, 2.0)), (ids[0], ids[0], how(99, 3.0))];
        let likest = kept.likest();
        assert_eq!(known(&likest, &run, &ids, 0), vec![(3, true), (4, true), (2, false), (1, false)]);
        assert_eq!((likest.how(ids[0], ids[3]).map(|how| (how.outline_1.clone(), how.scale)), likest.how(ids[3], ids[0]).map(|how| how.outline_1.clone()), likest.how(ids[0], ids[1])), (Some((outline(52.0), 0.5)), Some(outline(2.0)), None));
        // One left out of comparing or gone is none of them; nothing is said of one whose box is another now.
        run.leave(ids[3], true);
        run.remove(ids[2]);
        assert_eq!((known(&likest, &run, &ids, 0), likest.of(&run, ids[3]), likest.of(&run, ids[2])), (vec![(4, true), (1, false)], Known::Left, Known::Left));
        run.reshape(ids[1], [90, 0, 160, 80]);
        assert_eq!((known(&likest, &run, &ids, 0), likest.of(&run, ids[1]), likest.of(&run, ids[5])), (vec![(4, true)], Known::Not, Known::Not));
        // What is kept goes with it, for both.
        kept.small.insert(ids[5]);
        assert_eq!(kept.likest().of(&run, ids[5]), Known::Left);
        kept.fit(&run);
        assert_eq!((kept.like[&ids[0]].iter().map(|like| like.panel).collect::<Vec<_>>(), kept.like.contains_key(&ids[1]), kept.like.contains_key(&ids[2])), (vec![ids[3], ids[4]], false, false));
    }

    #[test]
    fn so_many_likest_are_kept_and_written_down_in_little() {
        let (run, ids) = row(MOST_LIKE + 10);
        let mut kept = Kept::default();
        kept.fit(&run);
        for (n, id) in ids.iter().enumerate().skip(1) { kept.liken(ids[0], *id, n, 0.25) }
        assert_eq!((kept.like[&ids[0]].len(), kept.like[&ids[0]][0].panel, kept.like[&ids[0]].last().unwrap().panel, kept.like[&ids[1]].len()), (MOST_LIKE, *ids.last().unwrap(), ids[10], 1));
        assert_eq!(known(&kept.likest(), &run, &ids, 0).len(), LIKE_SHOWN);
        let written = serde_json::to_string(&kept).unwrap();
        assert!(written.contains(&format!("[{},1,2500]", ids[0])), "{written}");
        assert_eq!(serde_json::from_str::<Kept>(&written).unwrap(), kept);
    }

    #[test]
    fn what_an_earlier_build_compared_is_compared_again_only_when_it_is_asked_for() {
        let run = record();
        let whole = textured(260, 200, 41);
        let pixels = vec![(2, whole.clone()), (3, textured(260, 200, 42)), (5, whole.cut([20, 20, 240, 180]))];
        let name = |id: usize| format!("子图 {id}");
        let pairs = |kept: &mut Kept| {
            let mut pairs = 0;
            let came = compare(&pixels, &BTreeMap::new(), &name, &|_| (0, 0), kept, &|| false, &mut |progress, _| pairs += usize::from(matches!(progress, Progress::Compared(..)))).unwrap();
            (came, pairs)
        };
        let mut kept = Kept::default();
        kept.fit(&run);
        let (came, _) = pairs(&mut kept);
        let mut like: Vec<(usize, Vec<usize>)> = kept.like.iter().map(|(id, like)| (*id, like.iter().map(|one| one.panel).collect())).collect();
        like.sort();
        assert_eq!(like, vec![(2, vec![5, 3]), (3, like[1].1.clone()), (5, vec![2, 3])]);
        assert!(kept.like[&2][0].points as usize >= reuse::MIN_INLIERS && kept.likest().of(&run, 2) != Known::Old && !kept.likest().is_old());
        // As an earlier build wrote it.
        let mut value = serde_json::to_value(&kept).unwrap();
        for new in ["like", "blind", "likened"] { value.as_object_mut().unwrap().remove(new); }
        let mut old: Kept = serde_json::from_value(value).unwrap();
        old.fit(&run);
        assert_eq!((old.likest().of(&run, 2), old.likest().is_old(), old.blind.len()), (Known::Old, true, 3));
        // Gone on with, nothing of it is done again: a panel of its own has some of it.
        assert_eq!(pairs(&mut old), (came.clone(), 0));
        assert!(old.likest().is_old());
        // Asked for, it is, and nothing is found by it that was not.
        let before = old.found.clone();
        old.again = true;
        assert_eq!(pairs(&mut old), (came, 3));
        assert_eq!((old.like.clone(), old.found.clone(), old.blind.is_empty(), old.likest()), (kept.like.clone(), before, true, kept.likest()));
    }

    #[test]
    fn a_lead_the_person_took_down_is_there_through_whatever_is_compared() {
        let (mut run, ids) = row(5);
        let found = |pairs: &[(usize, usize)], partial: Option<(usize, usize)>| Compared { leads: pairs.iter().enumerate().map(|(n, (a, b))| Lead { id: n + 1, kind: "reuse".into(), first: ids[*a], second: ids[*b], score: CANDIDATE, ..Default::default() }).collect(), checks: vec!["one".into()], untraced: 0, partial };
        run.finish(found(&[(0, 1)], Some((3, 10))));
        // After those there, a lead as any other, and of two panels there is one.
        let id = run.note(ids[2], ids[3], None).unwrap();
        assert_eq!((id, run.note(ids[3], ids[2], None), run.note(ids[1], ids[0], None), run.open(), run.note(ids[2], ids[2], None), run.note(ids[2], 999, None)), (2, Some(2), Some(1), 2, None, None));
        let words = run.record();
        assert!(words.contains("- I2 〔自己记的〕第 1 页图 1 子图 3 与 第 1 页图 1 子图 4：人对照着看过后记下的") && words.contains("- I1 〔图片重复〕"), "{words}");
        // Read back, and through the rest of the comparing: after what was found, and struck out still when it was.
        let mut run: Picturing = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        run.begin();
        run.finish(found(&[(0, 4), (0, 1)], Some((7, 10))));
        let told = |run: &Picturing| run.leads.iter().map(|lead| (lead.id, lead.kind.clone(), lead.cut, lead.seen)).collect::<Vec<_>>();
        assert_eq!(told(&run)[2], (3, "own".into(), false, true));
        run.cut(3, true);
        run.begin();
        run.finish(found(&[(0, 4), (0, 1), (1, 4)], None));
        assert_eq!((told(&run)[3].clone(), run.open()), ((4, "own".into(), true, true), 3));
        // Taken down again, it counts again.
        assert_eq!((run.note(ids[2], ids[3], None), run.open()), (Some(4), 4));
        // Another panel changed takes the others' leads away and leaves it; an undo gives those back with it, also when it was
        // taken down after.
        run.choose_again();
        let then = run.clone();
        run.reshape(ids[0], [0, 0, 60, 60]);
        assert_eq!((told(&run).len(), run.leads[0].is_own(), run.settled()), (1, true, false));
        run.note(ids[1], ids[2], None);
        run.back_to(then);
        assert_eq!(run.leads.iter().map(|lead| (lead.id, lead.is_own())).collect::<Vec<_>>(), vec![(1, false), (2, false), (3, false), (4, true), (5, true)]);
        // Found by the comparing after all, it is that lead, which says something else and was not looked at.
        run.begin();
        run.finish(found(&[(2, 1)], None));
        assert_eq!(told(&run), vec![(1, "reuse".into(), false, false), (2, "own".into(), false, true)]);
        // One of its panels gone, it is too; left out of comparing, it is not.
        run.leave(ids[3], true);
        assert_eq!(run.leads.len(), 1);
        run.remove(ids[3]);
        assert!(run.leads.is_empty());
    }

    #[test]
    fn the_pairs_of_one_page_are_compared_first_and_then_the_likest() {
        // Four panels, the first two of one page; 0 and 3 are like one another, the others not.
        let towards = |at: usize| { let mut one = vec![0.0f32; DIMS]; one[at] = 1.0; vec![one; VIEWS.len()] };
        let (pages, gists) = ([(0, 1), (0, 1), (0, 2), (0, 3)], [towards(0), towards(1), towards(2), towards(0)]);
        assert_eq!(sooner(reuse::every_pair(4), &pages, &[false; 4], &gists), vec![(0, 0), (1, 1), (2, 2), (3, 3), (0, 1), (0, 3), (0, 2), (1, 2), (1, 3), (2, 3)]);
        // A panel's points are like those of its own part, also mirrored and inverted, more than those of another kind of
        // picture (drawn out to one side).
        let points = |gray: &Gray| gist(&reuse::seen(gray).found.descs);
        let (whole, other) = (textured(260, 200, 41), textured(60, 200, 42).resized(260, 200));
        let part = whole.cut([40, 20, 240, 180]).mirrored().inverted();
        assert_eq!(sooner(vec![(0, 1), (0, 2)], &[(0, 1), (0, 2), (0, 3)], &[false; 3], &[points(&whole), points(&other), points(&part)]), vec![(0, 2), (0, 1)]);
        assert!(gist(&[]).iter().all(|view| view.iter().all(|value| *value == 0.0)));
    }

    #[test]
    fn what_is_found_meanwhile_leads_to_the_same_end_whatever_the_order() {
        // Four panels that are one drawing, a fifth used twice, and one by itself.
        let (map, photo) = (textured(220, 180, 71), textured(220, 180, 72));
        let pixels = vec![(1, map.clone()), (2, photo.clone()), (3, map.cut([10, 10, 210, 170])), (4, map.mirrored()), (5, textured(220, 180, 73)), (6, map.inverted()), (7, photo.cut([20, 10, 200, 170]))];
        let name = |id: usize| format!("子图 {id}");
        let run = |page: &dyn Fn(usize) -> (usize, usize), kept: &mut Kept, most: usize| {
            let (pairs, mut seen, mut words) = (std::sync::atomic::AtomicUsize::new(0), Vec::<Vec<Lead>>::new(), vec![]);
            let came = compare(&pixels, &BTreeMap::new(), &name, page, kept, &|| pairs.load(std::sync::atomic::Ordering::Relaxed) >= most, &mut |progress, finds| {
                if matches!(progress, Progress::Paged(..) | Progress::Compared(..)) { pairs.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                let leads = finds.leads();
                if seen.last() != Some(&leads) { seen.push(leads) }
                words.push(progress);
            });
            (came, seen, words)
        };
        let (came, seen, words) = run(&|_| (0, 1), &mut Kept::default(), usize::MAX);
        let came = came.unwrap();
        let told = |leads: &[Lead]| { let mut told: Vec<(String, usize, usize, Vec<usize>)> = leads.iter().map(|lead| (lead.kind.clone(), lead.first, lead.second, lead.also.clone())).collect(); told.sort(); told };
        assert!(came.leads.iter().any(|lead| lead.kind == "alike" && lead.also.len() == 2) && came.leads.iter().any(|lead| (lead.kind.as_str(), lead.first, lead.second) == ("reuse", 2, 7)), "{:?}", told(&came.leads));
        assert!(!words.iter().any(|one| matches!(one, Progress::Paged(..))), "all of one page is no batch of its own");
        // Every lead told of on the way has its place at the end, by itself or in its group; a new one is put after those
        // there, and each has a number of its own.
        assert_eq!(told(seen.last().unwrap()), told(&came.leads));
        for (before, after) in seen.iter().zip(&seen[1..]) {
            let places: Vec<(usize, bool)> = before.iter().map(|lead| held(after, lead).unwrap()).zip(before).map(|(at, lead)| (at, after[at].kind == lead.kind)).collect();
            assert!(places.iter().filter(|(_, same)| *same).is_sorted(), "{places:?}");
            // Those that went into a group went up to the first of them, or stayed.
            assert!(before.iter().zip(&places).all(|(lead, (at, _))| after[*at].id <= lead.id), "{places:?}");
            assert!(after.windows(2).all(|two| two[0].id < two[1].id));
            assert!(before.iter().all(|lead| held(&came.leads, lead).is_some()));
        }
        // Other pages are another order: the same comes of it, to the number. The pairs of a page are told as such.
        for page in [(|id| (0, id)) as fn(usize) -> (usize, usize), |id| (id % 2, 1), |id| (0, id / 3)] {
            let (other, _, words) = run(&page, &mut Kept::default(), usize::MAX);
            assert_eq!(other.as_ref(), Some(&came));
            // The points, the pairs of one page, the traces and then the others.
            let steps: Vec<usize> = words.iter().map(|one| match one { Progress::Ready(..) => 0, Progress::Paged(..) => 1, Progress::Traced(..) => 2, Progress::Compared(..) => 3 }).collect();
            assert!(steps.is_sorted() && (0..4).all(|step| steps.contains(&step)), "{words:?}");
            assert_eq!(words.last(), Some(&Progress::Compared(21, 21)));
        }
        // Stopped again and again, and gone on with from what was kept, likewise; and what had been found is there meanwhile.
        let (mut kept, mut stops, mut leads) = (Kept::default(), 0, 0);
        loop {
            let (other, seen, _) = run(&|id| (0, id / 3), &mut kept, 4);
            // What was found before is told of at once, and nothing of it goes.
            assert!(seen.first().is_none_or(|first| first.len() >= leads.min(1)), "{stops}");
            leads = seen.last().map_or(0, Vec::len);
            kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
            if let Some(other) = other { break assert_eq!(other, came) }
            // What there is of it can be used: it is numbered as at the end, and says what it is of.
            let order: Vec<usize> = pixels.iter().map(|(id, _)| *id).collect();
            let part = kept.concluded(&places(&order), &name);
            let (done, of) = part.partial.unwrap();
            assert!(done < of && of == 21 && part.leads.iter().enumerate().all(|(n, lead)| lead.id == n + 1), "{part:?}");
            assert!(part.checks[0].starts_with(&format!("停在中途，不是完整的结果：7 个子图有 21 对，比了 {done} 对")) && part.checks[0].contains(&format!("其余 {} 对没有看", of - done)), "{:?}", part.checks);
            if kept.traced.len() < 7 { assert!(part.checks.iter().any(|check| check.ends_with("个子图还没有查单图痕迹。")), "{:?}", part.checks) }
            stops += 1;
            assert!(stops < 60);
        }
        assert!(stops > 0);
    }

    #[test]
    fn every_panel_is_compared_however_many_and_only_what_is_missing() {
        // Nothing is found in a panel half dark and half light, so that the pairs are quick; the last is the first's copy.
        let photo = textured(90, 80, 81);
        let mut pixels: Vec<(usize, Gray)> = (1..=409).map(|id| (id, Gray { w: 72, h: 64, px: (0..72 * 64).map(|at| if at % 72 < 36 { 20.0 } else { 220.0 }).collect() })).collect();
        pixels[0].1 = photo.clone();
        pixels.push((410, photo));
        let (name, page) = (|id: usize| format!("子图 {id}"), |id: usize| (0, id / 10));
        // As a comparing left it that ended with four hundred of them: what is in it is not done again.
        let mut kept = Kept { done: reuse::every_pair(400).into_iter().map(|(a, b)| (a + 1, b + 1)).collect(), traced: (1..=400).map(|id| (id, (false, vec![]))).collect(), ..Default::default() };
        let (mut pairs, mut ready) = (0, 0);
        let came = compare(&pixels, &BTreeMap::new(), &name, &page, &mut kept, &|| false, &mut |progress, _| match progress {
            Progress::Ready(_, of) => ready = of,
            Progress::Paged(..) | Progress::Compared(..) => pairs += 1,
            Progress::Traced(..) => {}
        }).unwrap();
        assert_eq!((pairs, ready), (410 * 411 / 2 - 400 * 401 / 2, 410));
        assert_eq!(came.leads.iter().map(|lead| (lead.kind.as_str(), lead.first, lead.second)).collect::<Vec<_>>(), vec![("reuse", 1, 410)]);
        assert!(came.partial.is_none() && came.checks[0].starts_with("410 个子图两两比对（83845 对）") && came.checks.iter().all(|check| !check.contains("上限")), "{:?}", came.checks);
        assert_eq!((kept.done.len(), kept.traced.len()), (410 * 411 / 2, 410));
    }

    #[test]
    fn the_result_of_a_part_says_so_and_goes_on_from_there() {
        let mut run = record();
        let whole = textured(260, 200, 41);
        run.leave(3, false);
        let pixels = vec![(2, whole.clone()), (3, textured(260, 200, 42)), (5, whole.cut([20, 20, 240, 180]))];
        let full = compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut Kept::default(), &|| false, &mut |_, _| {}).unwrap();
        // The program ended in it, before anything was written down and after: all of one page was through by then.
        run.begin();
        let mut run = run.resumed();
        assert!(run.lost() && run.stopped == Some((0, 3)));
        let mut kept = Kept::default();
        kept.fit(&run);
        assert_eq!(kept.result(&run), None);
        let stop = std::sync::atomic::AtomicBool::new(false);
        assert_eq!(compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| stop.load(std::sync::atomic::Ordering::Relaxed), &mut |progress, _| if matches!(progress, Progress::Traced(2, _)) { stop.store(true, std::sync::atomic::Ordering::Relaxed) }), None);
        let part = kept.result(&run).unwrap();
        assert_eq!((part.partial, part.leads.len(), kept.through(&run), kept.traced.len()), (Some((1, 3)), 0, (1, 3), 2));
        assert!(part.checks[1] == "1 个子图还没有查单图痕迹。", "{:?}", part.checks);
        // Stopped as the pairs of different pages begin, every panel was read for traces.
        let (last, asked) = (std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicUsize::new(0));
        let stop = || last.load(std::sync::atomic::Ordering::Relaxed) && asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 0;
        assert_eq!(compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &stop, &mut |progress, _| if progress == Progress::Traced(2, 3) { last.store(true, std::sync::atomic::Ordering::Relaxed) }), None);
        let part = kept.result(&run).unwrap();
        assert!((part.partial, kept.traced.len()) == (Some((1, 3)), 3) && part.checks.iter().all(|check| !check.contains("还没有查")), "{:?}", part.checks);
        run.finish(part);
        assert!(!run.lost() && run.stage == Stage::Done);
        let words = run.record();
        assert!(words.contains("停在中途，不是完整的结果：3 个子图有 3 对，比了 1 对") && words.contains("其余 2 对没有看") && words.contains("比过的部分里没有找到重复或单图痕迹，其余的还没有看。"), "{words}");
        // Seen and struck out in a part, a lead is in the rest; one struck out before and not found yet is when it is found.
        let lead = |kind: &str, first: usize, second: usize| Lead { id: 1, kind: kind.into(), first, second, ..Default::default() };
        run.strike(&lead("reuse", 2, 5), true);
        run.finish(Compared { leads: vec![lead("within", 3, 3)], checks: vec!["a part".into()], partial: Some((2, 3)), ..Default::default() });
        assert!(run.struck.len() == 1 && run.stopped == Some((2, 3)));
        run.see(1);
        run.cut(1, true);
        run.choose_again();
        assert!(run.settled());
        run.begin();
        let mut came = compare(&pixels, &BTreeMap::new(), &|id| run.panel_name(id), &|id| run.page_of(id), &mut kept, &|| false, &mut |_, _| {}).unwrap();
        assert_eq!(came, full);
        came.leads.push(lead("within", 3, 3));
        run.finish(came);
        assert_eq!((run.stopped, run.struck.len(), run.leads.iter().map(|lead| (lead.kind.as_str(), lead.cut, lead.seen)).collect::<Vec<_>>()), (None, 0, vec![("reuse", true, false), ("within", true, true)]));
        assert!(!run.record().contains("停在中途"));
    }

    #[test]
    fn files_are_added_and_taken_away_without_touching_the_others() {
        let mut run = record();
        run.leave(2, true);
        let source = |name: &str, error: &str| Source { name: name.into(), error: error.into(), ..Default::default() };
        let figure = |of: usize| Figure { source: of, picture: format!("b{of}.png"), w: 300, h: 300, ..Default::default() };
        let first = run.reading(vec![source("a.png", ""), source("b.png", "")]);
        assert_eq!((first, run.stage, run.sources.len()), (1, Stage::Finding, 3));
        run.read(first, vec![source("a.png", "图片读不出来"), source("b.png", "")], vec![(figure(1), vec![Proposed { rect: [0, 0, 300, 300], left: false, why: "", units: vec![] }])]);
        assert_eq!((run.stage, run.figures.len(), run.figures[2].source, run.panel_name(run.panels[3].id), run.panel(2).unwrap().left), (Stage::Choosing, 3, 2, "b.png 子图 1".to_string(), true));
        // One taken away that gave nothing moves the others up; the paper taken away leaves the picture.
        run.drop_source(1);
        assert_eq!((run.sources.len(), run.figures[2].source), (2, 1));
        run.drop_source(0);
        assert_eq!((run.stage, run.figures.len(), run.panels.len(), run.figures[0].source), (Stage::Choosing, 1, 1, 0));
        run.drop_source(0);
        assert!(run.stage == Stage::Finding && run.sources.is_empty() && run.panels.is_empty());
        // Closed while a second file was read: the first stays, the second says so.
        let mut run = record();
        run.reading(vec![source("late.pdf", "")]);
        let run = run.resumed();
        assert_eq!((run.stage, run.sources[0].error.as_str(), run.sources[1].error.as_str()), (Stage::Choosing, "", UNREAD));
    }

    #[test]
    fn panels_that_all_agree_with_one_another_are_one_lead() {
        let pair = |first: usize, second: usize| Lead { kind: "reuse".into(), first, second, score: CANDIDATE, ..Default::default() };
        let trace = Lead { kind: "seam".into(), first: 3, second: 3, score: CANDIDATE, ..Default::default() };
        // 1, 2, 3 and 4 hang together; 7 and 8 are a pair by themselves.
        let made = families(vec![pair(1, 2), pair(7, 8), pair(2, 3), pair(3, 4), pair(1, 4), trace.clone()], &|id| format!("子图 {id}"));
        assert_eq!(made.iter().map(|lead| (lead.kind.as_str(), lead.first, lead.second, lead.also.clone())).collect::<Vec<_>>(), vec![("alike", 1, 2, vec![3, 4]), ("reuse", 7, 8, vec![]), ("seam", 3, 3, vec![])]);
        assert!(made[0].detail.starts_with("4 个子图彼此相似：子图 1、子图 2、子图 3、子图 4。") && made[0].score < made[1].score);
        // Three that agree are three leads still.
        assert_eq!(families(vec![pair(1, 2), pair(2, 3), pair(1, 3)], &|id| id.to_string()).len(), 3);
    }

    #[test]
    fn a_panel_is_judged_by_its_pixels_and_a_picture_cut_along_its_gutters() {
        let photo = textured(200, 160, 51);
        assert_eq!(judged(&Tones::gray(&photo)), "");
        assert_eq!(judged(&Tones::gray(&Gray { w: 30, h: 30, px: vec![0.0; 900] })), SMALL);
        assert_eq!(judged(&Tones::gray(&Gray { w: 200, h: 160, px: vec![255.0; 32000] })), EMPTY);
        // A plot set as a picture: coloured dots on a flat white ground. A photograph in colour has no
        // flat ground.
        let mut rgb = vec![255u8; 200 * 160 * 3];
        for n in 0..900usize {
            let (x, y) = (60 + (n * 37) % 80, 40 + (n * 91) % 70);
            for (dx, dy) in (0..4).flat_map(|dx| (0..4).map(move |dy| (dx, dy))) { rgb[((y + dy) * 200 + x + dx) * 3..((y + dy) * 200 + x + dx) * 3 + 3].copy_from_slice(&[200, 40, 40]) }
        }
        let plot = Tones::of(200, 160, &rgb);
        assert_eq!(judged(&plot), PLOT);
        // In gray it is a plot still, by how much of it is flat ground; and with less ground, by its edges.
        assert_eq!((judged(&Tones::gray(&plot.luma)), judged(&Tones::gray(&plot.luma.cut([48, 28, 152, 122])))), (PLOT, PLOT));
        let coloured: Vec<u8> = photo.px.iter().flat_map(|v| [*v as u8, (*v * 0.5) as u8, 30]).collect();
        assert_eq!(judged(&Tones::of(200, 160, &coloured)), "");
        // A picture of two photographs side by side proposes both; cut within a part of it, only what is there.
        let mut figure = Gray { w: 440, h: 180, px: vec![255.0; 440 * 180] };
        for y in 0..160 {
            for x in 0..200 {
                figure.px[(y + 10) * 440 + x + 10] = photo.px[y * 200 + x];
                figure.px[(y + 10) * 440 + x + 230] = photo.px[y * 200 + 199 - x];
            }
        }
        let figure = Tones::gray(&figure);
        assert_eq!(propose(&figure, None).iter().map(|one| (one.rect, one.left)).collect::<Vec<_>>(), vec![([10, 10, 210, 170], false), ([230, 10, 430, 170], false)]);
        assert_eq!(propose(&figure, Some([220, 0, 440, 180])).iter().map(|one| one.rect).collect::<Vec<_>>(), vec![[230, 10, 430, 170]]);
        assert_eq!(kind_label("seam"), "拼接缝");
    }

    #[test]
    fn the_pictures_a_page_embeds_are_a_figures_photographs() {
        // A figure 400 by 300 points at (50, 100), its picture two pixels to the point.
        let figure = [50.0, 100.0, 450.0, 400.0];
        let read = |pictures: &[[f32; 4]]| embedded(figure, pictures, 2.0, (800, 600));
        // Drawn with lines only: no panel.
        assert_eq!(read(&[]), Embedded::Drawn);
        // A logo in the page's head is not the figure's; an icon is too small to be a panel.
        assert_eq!(read(&[[60.0, 20.0, 200.0, 60.0], [60.0, 110.0, 70.0, 120.0]]), Embedded::Drawn);
        // Two photographs, the second drawn twice (its mask), in reading order whatever order the page draws them in.
        let found = read(&[[260.0, 110.0, 440.0, 230.0], [260.0, 110.0, 440.0, 230.0], [60.0, 112.0, 240.0, 230.0]]);
        assert_eq!(found, Embedded::Photographs(vec![[20, 24, 380, 260], [420, 20, 780, 260]]));
        // Strips of one picture set edge to edge are one panel.
        let strips: Vec<[f32; 4]> = (0..6).map(|n| [60.0, 120.0 + 20.0 * n as f32, 240.0, 140.0 + 20.0 * n as f32]).collect();
        assert_eq!(read(&strips), Embedded::Photographs(vec![[20, 40, 380, 280]]));
        // One picture that is most of the figure is the figure: to be cut along its gutters.
        assert_eq!(read(&[[50.0, 100.0, 450.0, 380.0]]), Embedded::Whole([0, 0, 800, 560]));
        // Half out of the figure: not its own.
        assert_eq!(read(&[[300.0, 300.0, 600.0, 500.0]]), Embedded::Drawn);
    }
}
