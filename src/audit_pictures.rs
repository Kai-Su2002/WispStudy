//! 核查's figures in the window: the record of `wisp_core::audit::pictures` as a module of the column
//! (`audit_desk.rs`). The files handed in are read for their figures in the background (`picture_add`:
//! `wisp_net::pictured::find` writes each figure's picture into the check's folder and proposes its panels). Then
//! the person settles which panels are compared, on two things that are one (`picture_choosing`): the figure with its
//! panels framed on it, and under it a tray with every panel of that figure as a small picture with a tick, which is
//! enough to settle a figure by. What is pointed at in one is lit in the other, and what is picked in one is picked in
//! the other. A frame is drawn by dragging over the figure, picked by a click, moved by its edge or, once it is picked,
//! from anywhere in it, sized by its handles (`wisp_core::handles`, as a frame on a PDF page is), or removed. The list of figures is in the order it came
//! to when the files were read (`Looking::order`): a tick moves no row of it.
//!
//! The arrows are the picked panel's: a press moves it by what is just seen at the size the figure is shown at, with
//! Shift ten times that (`Looking::nudge`); presses that follow one another are one step of Undo. With none picked they
//! go from figure to figure, as J and K always do. Esc picks none.
//!
//! A panel that the picture shows to be several (strips stacked with a line between them, a grid of micrographs) comes with a
//! frame for each, its units, and the person cuts one into rows and columns where the picture shows nothing (`Act::Part`): at
//! the tray's head while it is picked, or with Alt and the arrows, down and right for one more, up and left for one fewer. It is
//! cut evenly, and each line can be put right as any frame is. Steps that follow one another are one of Undo and one in the log.
//! A panel and its units are gone into as a group is: a click picks the panel, the next one in it the unit under it, and
//! until then the units are only lines that nothing catches on. What is done to the panel is done to its units.
//!
//! What the reading did not find is the person's to take. A file's chip shows that file alone (`Act::File`): its
//! figures, and after them the pages nothing was taken of, drawn for this in the background (`leaves`). A page is ticked
//! as a figure is, and is one then, whole, with panels to compare (`Act::Take`); so is a figure without a photograph, and
//! a figure that is only a part of what its page shows is changed for the page (`Act::Whole`). These are done one after
//! another (`wanted`) while the rest can be worked on. A tick on a figure in the list is all its panels'.
//!
//! Two keys for two things a frame can be, which is what the marks are worth something by later (`Act::Export`): Backspace
//! unticks the panel picked, which is framed as it should be and not wanted (`Act::Untick`); Delete, or ⌘ or Ctrl with
//! Backspace where a keyboard has none, removes it, which is none, and picks the next (`Act::Delete`). With no panel
//! picked they are about the figure on show. Every change to the figures and their panels is a step of Undo and Redo (`Looking::step`), which is
//! the record as it was: the leads a change took away come back with it. Among the leads Undo takes the one last struck
//! out up again.
//!
//! The figure has a room of its own that it is made larger in (`audit_ground.rs`): the wheel with ⌘ or Ctrl, a pinch, the keys
//! that size a PDF, the buttons at its head, a double click on a panel. Larger than its room it goes with the wheel, with
//! the middle button, with the ground beside it, and along with a frame drawn to the edge.
//!
//! Nothing is compared before the person says so (`Act::Compare`). The comparing is one of the runs that go on when
//! their library is left (`works.rs`), and can be stopped: what was compared is kept beside the record
//! (`wisp_core::audit::pictures::Kept`), and the next comparing goes on from it, as does one after a panel was changed.
//! It can take minutes, so what it finds is there to be looked at while it goes on: the likeliest pairs are compared first
//! (`pictures::sooner`), the foot says how many were found and, where it is minutes, how long it still takes (`Pace`), and
//! the leads' page shows them in the order they came (`Looking::early`), each a lead to open and to strike out, without a
//! number yet. The page does not turn by itself: it is one click, and the way back stands where it does in the end. A new
//! one is put last and moves nothing; four panels that turn out to be alike draw together into one lead, in the place of
//! the first. At the end the final list takes their place (`Looking::finish`), the same as if nobody had looked: the lead
//! that was open is open still, or the group it went into, and those looked at and struck out are.
//!
//! Stopping is an ordinary way to end it. What was compared by then is a result as at the end, numbered, to be handed on
//! and copied, and it says wherever it is said that it is of a part. The person stays on the page they are on: to see the
//! leads, or to change a panel. Going on (`Act::Compare` again) ends in the list there would have been without the stop. A
//! program closed or killed in the middle is a stop a moment before (`picture_pick_up`).
//!
//! What comes of it is a list of leads (`picture_leads`), one open at a time: what was found in plain words, and the numbers
//! under a fold. Beside the list, where the column is wide enough, stand the figure the open one is on, lit where it is, and
//! its panels with the places that agree outlined (`audit_where.rs`), made larger together (`audit_compare.rs`); in a narrow
//! column the panels are in the open lead's card. A list of hundreds is as quick as one of ten: what is out of view is not
//! built (`rows.rs`; 210 leads took 3 ms a frame in December 2026, in a debug build).
//!
//! What the comparing found no repeat in it has measured all the same: with a panel picked, here and in the figure beside the
//! leads, a row shows the panels most like it, to be held against it and, if the person finds so, taken down as a lead of their
//! own (`audit_like.rs`).
//!
//! The pictures shown here are all cut out of the figures' own (`panel_picture`): a figure is one picture on the screen
//! however many panels of it are shown.
//!
//! What is marked is worth something by itself: it goes out as training data with what was done to every frame
//! (`picture_export`, `wisp_core::audit::dataset`, `marks`). And it is not done twice: a file marked before is known by its
//! bytes in any library and goes on from where it was left (`pictured::bring`), unless the person has it read anew
//! (`Act::Afresh`). Checked in a window in December 2026 with the program killed a moment after a frame was moved.
//!
//! The record is kept after every change (`Store::save_picturing`). A comparison that the window was closed on
//! waits for the person again. Not built: a bar beside the frame picked, photographs parted by a line thinner than a gutter (a grid set close is one panel), and the two panels of a lead laid over one another.

use crate::app::{Cmd, Talk, Workspace};
use crate::audit::{current_mark, stepped, Do};
use crate::audit_compare::Shown;
use crate::audit_desk::{file_name, fold_line, tick, Foot, FOOT_H};
use crate::audit_ground::{Ground, Which, GROUND, SPOT};
use crate::audit_like::Alike;
use crate::audit_where::{Lit, Parts};
use crate::context::Nav;
use crate::i18n::t;
use crate::rows::Rows;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use std::time::{Duration, Instant};
use wisp_core::audit::pictures::{self, Figure, Lead, Picturing, Progress, Source, Stage, Steps};
use wisp_core::audit::reuse::SAME_CAPTURE;
use wisp_core::audit::{panels, DISCLAIMER};
use wisp_core::handles::{self, Grab};
use wisp_net::pictured;

/// How wide the list of figures is beside the figure on show, and how large a figure is shown in it.
const LIST_W: f32 = 176.;
const LIST_PICTURE: (f32, f32) = (148., 84.);
/// A column narrower than this has the list over the figure.
const STACK_UNDER: f32 = 560.;
/// A panel in the tray, the words under it and the gap to the next; the tray's head; and how many rows it has before
/// it is moved in itself.
const THUMB: (f32, f32) = (96., 62.);
const THUMB_WORDS: f32 = 16.;
const THUMB_GAP: f32 = 10.;
/// Of the other panels of a group, as many are shown.
const MOST_ALSO: usize = 24;
const TRAY_HEAD: f32 = 34.;
const TRAY_ROWS: usize = 2;
/// How wide the leads are read at most: two pictures side by side want more than text does. What is left and right of them
/// where their figure stands beside the list: at the left the mark of the open one has its place.
const READ_W: f32 = 960.;
const LIST_PAD: (f32, f32) = (22., 12.);
/// How much of a lead's line there where it is may have; so many letters of a figure's name are left where that is too little.
const LINE_SHARE: f32 = 0.56;
pub(crate) const SHORT: usize = 11;
/// A panel less than that across in the window has a thin frame.
const THIN: f32 = 16.;
/// How near, in the window's pixels, a pointer is to an edge or a handle to hold it, and a handle's size.
const REACH: f32 = 5.;
const GRIP: f32 = 8.;
const HANDLE: f32 = 8.;
/// How far a pointer goes, in the window's pixels, before what it holds goes with it.
const STILL: f32 = 3.;
/// The least a frame drawn by hand is across, in the figure's pixels.
const LEAST: f32 = 12.;

/// Words of this file a label table would hold: said in English too (`audit::tests`).
#[cfg(test)]
pub(crate) const LABELS: [&str; 10] = ["找图", "定子图", "比对", "正在找图…", "两图重复", "图内", "痕迹", "像画出来的图", "几乎空白", "找特征点"];

/// What is done with the figures.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The figure on show.
    Figure(usize),
    /// The figures without a panel listed, or folded to a line.
    Bare,
    /// A file's figures and pages alone, or every file's again; a page of it that is no figure.
    File(usize),
    Page(usize),
    /// A page of the file on show taken for a figure, or no longer waiting to be; a figure's panels made for it.
    Take(usize),
    Frame(usize),
    /// The page a figure was found on in its place; a figure that is none after all.
    Whole(usize),
    GiveBack(usize),
    /// Backspace: the panel picked is not compared, else none of the figure on show.
    Untick,
    /// Delete: the panel picked, else the figure on show, goes; and what was last done back again.
    Delete,
    Undo,
    Redo,
    Zoom(Zoom),
    /// The open lead's two panels made larger, or one of the figures it is on (`audit_where.rs`).
    ZoomPair(Zoom),
    ZoomLit(usize, Zoom),
    /// The leads about a panel, or all of them again; the next figures of a group on several, or those before.
    Of(Option<usize>),
    Turn(bool),
    /// One of those most like the panel picked set beside it, or no longer; the two a lead of the person's; the lead there is of
    /// them; and how like the panels are worked out for a record that does not have it (`audit_like.rs`).
    Pair(usize),
    Unpair,
    Note,
    ToLead(usize),
    Relike,
    /// A panel picked, in the tray as on the figure; pointed at, or no longer.
    Pick(usize),
    Hover(usize, bool),
    /// A panel left out of comparing, or taken in; every panel of the figure on show.
    Leave(usize, bool),
    LeaveAll(bool),
    LeaveFigure(usize, bool),
    Remove(usize),
    /// The panel picked cut into so many more rows and columns than it is, or fewer.
    Part(isize, isize),
    /// Compare the panels that are to be compared, or go on with it; stop it.
    Compare,
    Stop,
    /// Back to the panels from the leads, and to the leads from panels left as they were.
    Back,
    Leads,
    /// Read the files again that were not read; those that went on from where they were left before, as if they never were.
    Again,
    Afresh,
    /// The leads of one kind alone, or all; a lead gone to, or folded; the numbers it goes by; the ones struck out;
    /// what was compared and what was not.
    Show(Option<Group>),
    Open(usize),
    Basis,
    Struck,
    About,
    Cut(usize, bool),
    /// Hand a lead, or the whole record, to the conversation.
    Hand(Option<usize>),
    Copy,
    /// The figures and the panels framed in them, as data to train on.
    Export,
}

/// The kinds of lead as the list is sorted out by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Reuse,
    Within,
    Traces,
    Alike,
    Own,
}

impl Group {
    const ALL: [(Group, &'static str); 5] = [(Group::Reuse, "两图重复"), (Group::Within, "图内"), (Group::Traces, "痕迹"), (Group::Alike, "相似的一组"), (Group::Own, "自己记的")];

    fn of(kind: &str) -> Group {
        match kind {
            "reuse" => Group::Reuse,
            "within" => Group::Within,
            "alike" => Group::Alike,
            pictures::OWN => Group::Own,
            _ => Group::Traces,
        }
    }
}

/// A frame being drawn or held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A new frame, from where the pointer went down to where it is.
    Draw((f32, f32), (f32, f32)),
    /// A panel held by its edge or a handle: where it was held, its box then and now.
    Hold(usize, Grab, (f32, f32), [f32; 4], [f32; 4]),
}

/// What is being done in the background.
#[derive(Clone, Debug, PartialEq)]
enum Busy {
    /// The files are read for their figures: which of them now.
    Finding(String),
    /// The panels are compared: how far, once that is known.
    Comparing(Option<Far>),
    /// The first of `Looking::wanted` is made a figure.
    Taking,
}

/// How far the comparing is, and the minutes it still takes, 0 for less than one; none when it is a matter of seconds or
/// cannot be said yet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Far {
    progress: Progress,
    steps: Steps,
    left: Option<usize>,
}

/// What is heard of the work in the background: where it is, what it found by now when that is more than before, and from
/// time to time how like the panels are to one another.
type Heard = (Busy, Option<Vec<Lead>>, Option<pictures::Likest>);
/// How long that is not told anew.
const LIKE_EVERY: Duration = Duration::from_secs(4);

/// How fast the comparing goes: what is said of the time left comes of all that was done since the pairs began, by what
/// they take (`Finds::worked`), so that it is steady. Their number would not do: the likest come first and take twice as long.
/// On 177 panels, 40 seconds, the share of the work went with the clock to within a few seconds from the fifth on.
#[derive(Default)]
struct Pace {
    /// When the points began and how long they took; the time spent on pairs, and when that was last counted.
    points: Option<Instant>,
    ready: Duration,
    spent: Duration,
    last: Option<Instant>,
    /// The panels were read for traces, which comes between the pairs.
    traced: bool,
    said: Option<usize>,
}

impl Pace {
    /// Nothing is said of the time left before so long, nor of less than so many seconds.
    const FROM: Duration = Duration::from_secs(5);
    const SECONDS: f64 = 15.;

    /// The minutes left (`Far::left`), with so much of the pairs' work done.
    fn left(&mut self, progress: Progress, worked: f64, now: Instant) -> Option<usize> {
        match progress {
            Progress::Ready(..) => {
                self.points.get_or_insert(now);
                return None;
            }
            Progress::Traced(..) => {
                (self.traced, self.last) = (true, None);
                return self.said;
            }
            Progress::Paged(..) | Progress::Compared(..) => {}
        }
        if let Some(points) = self.points.take() { self.ready = now.duration_since(points) }
        self.spent += self.last.map_or(Duration::ZERO, |last| now.duration_since(last));
        self.last = Some(now);
        if self.spent < Self::FROM || worked <= 0. { return None }
        let traces = if self.traced { 0. } else { self.ready.as_secs_f64() * f64::from(Steps::TRACES / Steps::POINTS) };
        let seconds = self.spent.as_secs_f64() * (1. - worked).max(0.) / worked + traces;
        let minutes = if seconds < Self::SECONDS { None } else if seconds < 60. { Some(0) } else { Some((seconds / 60.).round() as usize) };
        // A minute more than was said is the pace wavering: the number only goes down, unless it was far out.
        if minutes.zip(self.said).is_none_or(|(now, said)| now < said || now > said + 1 + said / 4) { self.said = minutes }
        self.said
    }
}

/// Something the person wants compared that is not yet: a page of a file (from 1), perhaps in the place of the figures
/// found on it, or a figure without panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Page { source: usize, page: usize, instead: bool },
    Panels(usize),
}

/// A page of the file on show as it is drawn to be looked at: its number, its picture and its size.
#[derive(Clone, Debug, Default, PartialEq)]
struct Leaf {
    page: usize,
    picture: String,
    w: usize,
    h: usize,
}

/// The figures as they were at one moment, with what of them was on show: a step of Undo.
#[derive(Clone, Debug)]
struct Step {
    run: Picturing,
    order: Vec<usize>,
    figure: usize,
    page: Option<usize>,
    picked: Option<usize>,
}

/// Steps that are kept.
const STEPS: usize = 60;
/// Presses of the arrows this near one another move a panel in one step of Undo: longer than a key held waits to repeat.
const ONE_MOVE: Duration = Duration::from_millis(1000);
/// How much further a press goes with Shift.
const FAR: f32 = 10.;

/// How a figure is made larger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    In,
    Out,
    Fit,
    /// So that a panel fills the room there is.
    Panel(usize),
}

/// How near the edge of its room a frame being drawn moves a figure made larger along, and by how much at a time.
const NEAR_EDGE: f32 = 28.;
const ALONG: f32 = 14.;

/// A row of the list while one file is on show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Figure(usize),
    Page(usize),
}

/// A library's check of figures as the window holds it.
pub(crate) struct Looking {
    pub run: Picturing,
    busy: Option<Busy>,
    /// Told to the comparing: stop. And that it was told.
    halt: Arc<AtomicBool>,
    halting: bool,
    /// What a comparing the program was closed on had done is being read (`picture_pick_up`).
    recalling: bool,
    /// Something was compared since the window has it: its end is worth saying.
    pub ran: bool,
    /// What was found while the comparing goes on, in the order it came; and whether the leads' page is on show with it.
    early: Vec<Lead>,
    pub(crate) early_open: bool,
    /// It only compares again what an earlier build did (`Act::Relike`).
    again: bool,
    /// The figures in the order they are listed: those with panels to compare, those with panels, those with none.
    order: Vec<usize>,
    bare: bool,
    /// The file shown alone, by its place among the sources, its pages, why they could not be drawn, and the one of
    /// them on show in place of a figure.
    file: Option<usize>,
    leaves: Vec<Leaf>,
    leaves_error: String,
    page: Option<usize>,
    wanted: Vec<Want>,
    /// What the figures were before each change, the last last, and after those taken back. They are let go of when a
    /// file comes or goes. And the leads struck out, to be taken up again.
    undone: (Vec<Step>, Vec<Step>),
    cuts: Vec<usize>,
    /// The panel the last change moved with an arrow, and when: the next press goes on with that step.
    nudged: Option<(usize, Instant)>,
    /// And the one that was cut, the same way.
    parted: Option<(usize, Instant)>,
    /// The files last handed in that went on from where they were left before.
    carried: Vec<String>,
    /// What stands beside the leads: the figures the open one is on (`audit_where.rs`).
    pub(crate) lit: Lit,
    /// The panels most like the one picked, and the one of them held against it (`audit_like.rs`).
    pub(crate) alike: Alike,
    /// The pictures of the open lead, and how much larger they were made (`audit_compare.rs`).
    pub(crate) compared: crate::audit_compare::Compared,
    /// The room the figure on show is made larger in (`audit_ground.rs`).
    pub(crate) ground: Ground,
    /// The figure on show, the panel picked and the one pointed at, by their ids.
    pub(crate) figure: usize,
    pub(crate) picked: Option<usize>,
    hover: Option<usize>,
    /// What the pointer is over on the figure, when it is something to hold.
    over: Option<Grab>,
    drag: Option<Drag>,
    /// The leads shown, the one gone to, and what of the page is unfolded.
    pub(crate) group: Option<Group>,
    pub(crate) current: Option<usize>,
    basis: bool,
    struck: bool,
    about: bool,
    /// Where the figure on show was last drawn, and how many of the window's pixels make one of its own.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scale: Cell<f32>,
    list: ScrollHandle,
    tray: ScrollHandle,
    scroll: ScrollHandle,
    /// The leads out of view stand as empty blocks (`rows.rs`): there can be hundreds.
    rows: Rows,
}

impl Looking {
    pub(crate) fn new(run: Picturing) -> Looking {
        let mut looking = Looking { run, busy: None, halt: Default::default(), halting: false, recalling: false, ran: false, early: vec![], early_open: false, order: vec![], bare: false, file: None, leaves: vec![], leaves_error: String::new(), page: None, wanted: vec![], undone: (vec![], vec![]), cuts: vec![], nudged: None, parted: None, carried: vec![], lit: Default::default(), alike: Default::default(), again: false, compared: Default::default(), ground: Default::default(), figure: 0, picked: None, hover: None, over: None, drag: None, group: None, current: None, basis: false, struck: false, about: false, bounds: Rc::new(Cell::new(Bounds::default())), scale: Cell::new(0.), list: ScrollHandle::new(), tray: ScrollHandle::new(), scroll: ScrollHandle::new(), rows: Rows::default() };
        looking.sort();
        looking.current = looking.shown().first().copied();
        looking
    }

    pub(crate) fn working(&self) -> bool {
        self.busy.is_some()
    }

    /// Whether the panels are as they are: files are read, or the panels compared. A page being taken changes none.
    fn fixed(&self) -> bool {
        matches!(self.busy, Some(Busy::Finding(_) | Busy::Comparing(_)))
    }

    /// The file on show, by its place.
    pub(crate) fn file(&self) -> Option<usize> {
        self.file
    }

    /// The rows of the file on show: its figures, then its pages no figure is of.
    fn rows(&self) -> Vec<Row> {
        let Some(at) = self.file else { return vec![] };
        let of = |id: &usize| self.run.figure(*id).filter(|figure| figure.source == at);
        let figures: Vec<usize> = self.order.iter().copied().filter(|id| of(id).is_some()).collect();
        let held: Vec<usize> = figures.iter().filter_map(of).map(|figure| figure.page).collect();
        figures.into_iter().map(Row::Figure).chain(self.leaves.iter().map(|leaf| leaf.page).filter(|page| !held.contains(page)).map(Row::Page)).collect()
    }

    /// Show a row. Another figure is shown as it fits.
    fn show(&mut self, row: Row) {
        if row != self.page.map_or(Row::Figure(self.figure), Row::Page) { self.ground.reset() }
        match row {
            Row::Figure(id) => (self.figure, self.page) = (id, None),
            Row::Page(page) => self.page = Some(page),
        }
        (self.picked, self.hover, self.drag, self.over) = (None, None, None, None);
        self.tray = ScrollHandle::new();
    }

    /// With one file on show, something of it is: what is, else its first row.
    fn stay(&mut self) {
        let rows = self.rows();
        let now = self.page.map_or(Row::Figure(self.figure), Row::Page);
        if self.file.is_some() && !rows.contains(&now) {
            match rows.first() {
                Some(row) => self.show(*row),
                None => self.page = None,
            }
        }
    }

    /// Whether there is something to look at of a comparing that goes on.
    fn meanwhile(&self) -> bool {
        !self.early.is_empty() && self.run.stage == Stage::Comparing
    }

    /// Whether the leads' page is on show: at the end, or while there are only those found so far.
    pub(crate) fn on_leads(&self) -> bool {
        self.run.stage == Stage::Done || self.early_open && self.meanwhile()
    }

    /// Whether the leads of that page are final, with their numbers: the comparing is at its end, or goes on over what it
    /// compared already, by which nothing is found (`Act::Relike`).
    pub(crate) fn numbered(&self) -> bool {
        self.run.stage == Stage::Done || self.again && self.run.stopped.is_none()
    }

    /// The leads of that page: the final ones, or those found so far.
    pub(crate) fn leads(&self) -> &[Lead] {
        if self.run.stage == Stage::Done { &self.run.leads } else if self.on_leads() { &self.early } else { &[] }
    }

    /// What was found so far, when the window is told of it: what was looked at and struck out is still, and the lead on
    /// show stays on show, or the group it went into comes in its place.
    pub(crate) fn bring(&mut self, mut leads: Vec<Lead>) {
        if self.numbered() { return }
        pictures::put_own(&mut leads, self.run.leads.iter(), pictures::OWN_FROM);
        for lead in leads.iter_mut() { lead.cut = self.run.is_struck(lead) }
        let before = std::mem::take(&mut self.early);
        let row = |lk: &Looking| lk.current.and_then(|id| lk.shown().iter().position(|one| *one == id));
        self.early = before.clone();
        let was = row(self);
        self.follow(&before, &mut leads);
        self.early = leads;
        // It moves where a comparing is gone on with, whose leads were in the order of the end, and a trace as a pair is found.
        if let Some(at) = row(self).filter(|at| Some(*at) != was) { self.scroll.scroll_to_item(at + LEADS_FROM) }
    }

    /// A lead the person took down just now is among those found so far as well.
    pub(crate) fn put_early(&mut self) {
        if self.run.stage != Stage::Comparing { return }
        let mut early = std::mem::take(&mut self.early);
        early.retain(|lead| !lead.is_own());
        pictures::put_own(&mut early, self.run.leads.iter(), if self.numbered() { 0 } else { pictures::OWN_FROM });
        for lead in early.iter_mut() { lead.cut = self.run.is_struck(lead) }
        self.early = early;
    }

    /// The leads `before` give their place to `leads`.
    fn follow(&mut self, before: &[Lead], leads: &mut [Lead]) {
        pictures::carry_seen(before, leads);
        let Some(open) = self.current.and_then(|id| before.iter().find(|lead| lead.id == id)) else { return };
        let to = pictures::held(leads, open).map(|at| &leads[at]);
        self.compared.follow(open, to);
        self.current = to.map(|lead| lead.id);
    }

    /// What comparing came to, or what it had when it was stopped. With what was found so far on show, the person goes on
    /// where they are; on the panels, stopped, they stay there.
    pub(crate) fn finish(&mut self, came: pictures::Compared) {
        let again = std::mem::take(&mut self.again);
        let (before, stays, panels) = (std::mem::take(&mut self.early), self.early_open && self.current.is_some(), (came.partial.is_some() || again) && !self.early_open);
        self.run.finish(came);
        let mut leads = std::mem::take(&mut self.run.leads);
        self.follow(&before, &mut leads);
        self.run.leads = leads;
        self.cuts.clear();
        if std::mem::take(&mut self.early_open) {
            self.about = false;
            if stays && self.current.is_none() { self.current = self.shown().first().copied() }
            if let Some(row) = self.current.and_then(|id| self.shown().iter().position(|one| *one == id)) { self.scroll.scroll_to_item(row + LEADS_FROM) }
        } else {
            self.drop_kept_choice();
            self.current = self.shown().first().copied();
            self.scroll = ScrollHandle::new();
        }
        if panels { self.run.choose_again() }
    }

    /// The comparing begins, or goes on with what it had found in view; `again`, it has found all there is.
    pub(crate) fn begin(&mut self, again: bool) {
        self.again = again;
        if self.run.stopped.is_some() || again {
            (self.early, self.early_open) = (self.run.leads.clone(), self.run.stage == Stage::Done && !self.run.leads.is_empty());
        } else { (self.early, self.early_open, self.current, self.compared) = (vec![], false, None, Default::default()) }
        self.run.begin();
        self.put_early();
        (self.busy, self.drag, self.picked, self.hover, self.ran, self.halting) = (Some(Busy::Comparing(None)), None, None, None, true, false);
        (self.halt, self.cuts) = (Arc::new(AtomicBool::new(false)), vec![]);
    }

    /// Strike a lead out, or take it up again. One found so far is remembered by what it is, until the end.
    pub(crate) fn strike(&mut self, id: usize, cut: bool) {
        if self.run.stage == Stage::Done { return self.run.cut(id, cut) }
        let Some(lead) = self.early.iter_mut().find(|lead| lead.id == id) else { return };
        lead.cut = cut;
        self.run.strike(lead, cut);
    }

    /// How far the comparing is, in panels: of as many as are compared. None while none goes on and none did.
    pub(crate) fn compared(&self) -> Option<(usize, usize)> {
        let of = self.run.pairs().0;
        match &self.busy {
            Some(Busy::Comparing(far)) => Some(((far.map_or(0., |far| far.steps.whole(far.progress)) * of as f32).floor() as usize, of)),
            Some(Busy::Finding(_) | Busy::Taking) => None,
            None if !self.ran => None,
            None => match (self.run.stage, self.run.stopped) {
                (_, Some((done, pairs))) => Some(((done * of / pairs.max(1)).min(of.saturating_sub(1)), of)),
                (Stage::Done, _) => Some((of, of)),
                _ => None,
            },
        }
    }

    /// The figures in the order they are listed from now on, and the one on show among them.
    fn sort(&mut self) {
        let rank = |id: usize| if self.run.panels_of(id).any(|panel| !panel.left) { 0 } else if self.run.panels_of(id).next().is_some() { 1 } else { 2 };
        let mut order: Vec<usize> = self.run.figures.iter().map(|figure| figure.id).collect();
        order.sort_by_key(|id| rank(*id));
        self.order = order;
        if !self.order.contains(&self.figure) { (self.figure, self.picked) = (self.order.first().copied().unwrap_or(0), None) }
        (self.hover, self.drag, self.over) = (None, None, None);
    }

    /// The figures with panels, and those without any, which are folded to a line.
    fn listed(&self) -> (Vec<usize>, Vec<usize>) {
        self.order.iter().copied().partition(|id| self.run.panels_of(*id).next().is_some())
    }

    /// Whether the figures without a panel are listed: when the person wants them, when there are no others, and while
    /// one of them is on show.
    fn bare_listed(&self) -> bool {
        let (with, without) = self.listed();
        self.bare || with.is_empty() || without.contains(&self.figure)
    }

    fn drop_kept_choice(&mut self) {
        (self.current, self.group, self.basis, self.struck, self.about, self.lit.of) = (None, None, false, false, false, None);
    }

    /// A file is taken away.
    pub(crate) fn drop_source(&mut self, at: usize) {
        self.all_files();
        self.undone = (vec![], vec![]);
        self.run.drop_source(at);
        self.drop_kept_choice();
        self.sort();
    }

    /// A page became a figure: it is listed last, so that no row moves, and shown where its page was. `instead`, the
    /// figures found on the page go.
    fn took(&mut self, source: usize, page: usize, instead: bool, figure: Figure, panels: Vec<pictures::Proposed>) {
        let gone: Vec<usize> = self.run.figures.iter().filter(|one| instead && one.source == source && one.page == page).map(|one| one.id).collect();
        // It is that figure still, by its legend, where it was the only one there.
        let label = if let [one] = gone[..] { self.run.figure(one).map(|one| one.label.clone()).unwrap_or_default() } else { String::new() };
        let Some(id) = self.run.take(source, Figure { label, ..figure }, panels) else { return };
        let place = self.order.iter().position(|one| gone.contains(one)).unwrap_or(self.order.len());
        self.order.insert(place, id);
        for one in &gone { self.run.give_back(*one) }
        self.order.retain(|one| !gone.contains(one));
        if gone.contains(&self.figure) && self.page.is_none() || (self.file, self.page) == (Some(source), Some(page)) || self.run.figures.len() == 1 { self.show(Row::Figure(id)) }
    }

    /// The figures as they are now.
    fn now(&self) -> Step {
        Step { run: self.run.clone(), order: self.order.clone(), figure: self.figure, page: self.page, picked: self.picked }
    }

    /// Something is done to the figures or their panels: a step of Undo, when it changed any.
    fn step<T>(&mut self, change: impl FnOnce(&mut Looking) -> T) -> T {
        let before = self.now();
        (self.nudged, self.parted) = (None, None);
        let came = change(self);
        if before.run.figures != self.run.figures || before.run.panels != self.run.panels {
            self.run.log(&before.run, "");
            self.undone.0.push(before);
            if self.undone.0.len() > STEPS { self.undone.0.remove(0); }
            self.undone.1.clear();
        }
        came
    }

    /// A step back, or on again. Whether there was one.
    fn walk(&mut self, back: bool) -> bool {
        let Some(to) = (if back { self.undone.0.pop() } else { self.undone.1.pop() }) else { return false };
        let now = self.now();
        (self.nudged, self.parted) = (None, None);
        self.run.back_to(to.run);
        self.run.log(&now.run, if back { "undo" } else { "redo" });
        if back { self.undone.1.push(now) } else { self.undone.0.push(now) }
        self.order = to.order;
        // What was changed is seen: a page only where its file is still shown alone.
        self.show(match to.page.filter(|_| self.file.is_some()) { Some(page) => Row::Page(page), None => Row::Figure(to.figure) });
        self.picked = to.picked;
        self.drop_kept_choice();
        self.stay();
        true
    }

    /// The lead whose pictures are on show, or the two set beside one another in its place (`pair`).
    pub(crate) fn open_lead(&self) -> Option<&Lead> {
        self.pair().or_else(|| self.lead_gone_to())
    }

    fn lead_gone_to(&self) -> Option<&Lead> {
        self.current.and_then(|id| self.leads().iter().find(|lead| lead.id == id)).filter(|lead| !lead.cut)
    }

    /// Whether there is a figure on show that can be made larger.
    pub(crate) fn zooms(&self) -> bool {
        matches!(self.run.stage, Stage::Choosing | Stage::Comparing) && !self.on_leads() && self.page.is_none() && self.pair().is_none() && self.run.figure(self.figure).is_some() && self.ground.fits.get() > 0.
    }

    /// The size of the figure on show.
    pub(crate) fn size(&self) -> (f32, f32) {
        self.run.figure(self.figure).map_or((0., 0.), |figure| (figure.w as f32, figure.h as f32))
    }

    /// A panel of the figure on show in the middle of its room (`Ground::look_at`).
    fn look_at(&mut self, id: usize, larger: bool) {
        let size = self.size();
        let Some(of) = self.run.panel(id).filter(|panel| panel.figure == self.figure).map(|panel| boxed(panel.rect)) else { return };
        self.ground.look_at(size, of, larger);
    }

    /// The panel the arrows move: the one picked, while the panels are settled and none is held.
    pub(crate) fn movable(&self) -> Option<usize> {
        if self.run.stage != Stage::Choosing || self.on_leads() || self.fixed() || self.page.is_some() || self.drag.is_some() || self.pair().is_some() { return None }
        self.picked.filter(|id| self.run.panel(*id).is_some_and(|panel| panel.figure == self.figure))
    }

    /// An arrow moves the panel picked: by one of the window's pixels, or one of the figure's own where that is more
    /// (a large figure is shown small, and a pixel of it would not be seen), and no further than the figure goes.
    /// Whether it moved.
    fn nudge(&mut self, nav: Nav, when: Instant) -> bool {
        let (x, y) = match nav {
            Nav::Left | Nav::MarkLeft => (-1., 0.),
            Nav::Right | Nav::MarkRight => (1., 0.),
            Nav::Up | Nav::MarkUp => (0., -1.),
            Nav::Down | Nav::MarkDown => (0., 1.),
            _ => return false,
        };
        let Some(panel) = self.movable().and_then(|id| self.run.panel(id)) else { return false };
        let Some(figure) = self.run.figure(panel.figure) else { return false };
        let (id, was, scale) = (panel.id, panel.rect, self.scale.get());
        let by = if scale > 0. { (1. / scale).round().max(1.) } else { 1. } * if matches!(nav, Nav::MarkLeft | Nav::MarkRight | Nav::MarkUp | Nav::MarkDown) { FAR } else { 1. };
        let to = handles::drag(boxed(was), Grab::Body, (0., 0.), (x * by, y * by), (figure.w as f32, figure.h as f32), LEAST);
        let Some(rect) = panels::clamped(to, figure.w, figure.h).filter(|rect| *rect != was) else { return false };
        if self.nudged.is_some_and(|(last, then)| last == id && when.duration_since(then) < ONE_MOVE) {
            self.run.reshape(id, rect);
            self.run.moved_on(id);
        } else { self.step(|lk| lk.run.reshape(id, rect)) }
        self.nudged = Some((id, when));
        // Out of the room it comes back into view; one larger than the room, or at its edge, stays where the eye is.
        let (at, room, scale) = (self.ground.corner(self.size()), self.ground.room.get(), self.ground.scale());
        let [x0, y0, x1, y1] = boxed(rect);
        if at.0 + x1 * scale <= 0. || at.1 + y1 * scale <= 0. || at.0 + x0 * scale >= room.0 || at.1 + y0 * scale >= room.1 { self.look_at(id, false) }
        true
    }

    /// The panel picked, or the one the unit picked is of, cut into so many more rows and columns than it is. Steps that follow one
    /// another are one, in Undo and in the log. Whether it was.
    fn part(&mut self, more: (isize, isize), when: Instant) -> bool {
        let Some(panel) = self.movable().and_then(|id| self.run.panel(id)) else { return false };
        let id = if panel.of > 0 { panel.of } else { panel.id };
        let now = self.run.parted(id);
        let to = (now.0.saturating_add_signed(more.0).max(1), now.1.saturating_add_signed(more.1).max(1));
        if to == now { return false }
        if self.parted.is_some_and(|(last, then)| last == id && when.duration_since(then) < ONE_MOVE) && let Some(before) = self.undone.0.last().map(|step| step.run.clone()) {
            if !self.run.part(id, to.0, to.1) { return false }
            self.run.operations.truncate(before.operations.len());
            self.run.log(&before, "");
        } else if !self.step(|lk| lk.run.part(id, to.0, to.1)) { return false }
        (self.parted, self.picked, self.hover) = (Some((id, when)), Some(id), None);
        true
    }

    /// The panel whose units are seen and held by themselves: the one picked, or the one of the unit picked.
    fn opened(&self) -> Option<usize> {
        self.picked.and_then(|id| self.run.panel(id)).map(|panel| if panel.of > 0 { panel.of } else { panel.id })
    }

    /// A panel goes, and the next one of its figure is picked when it was: the key goes on from panel to panel.
    fn remove_panel(&mut self, id: usize) {
        let Some(panel) = self.run.panel(id).cloned() else { return };
        // After a whole the next whole, after a unit the next of its panel: the units go with it.
        let own: Vec<usize> = self.run.panels_of(panel.figure).filter(|one| one.of == panel.of).map(|panel| panel.id).collect();
        let nth = own.iter().position(|one| *one == id).unwrap_or(0);
        let next = own.get(nth + 1).or(nth.checked_sub(1).and_then(|before| own.get(before))).copied();
        self.run.remove(id);
        if self.picked == Some(id) { self.picked = next }
        if self.hover == Some(id) { self.hover = None }
    }

    /// A figure goes with its panels, and the next of the list is on show; with one file on show, its page, to be ticked
    /// again.
    fn remove_figure(&mut self, id: usize) {
        let Some(figure) = self.run.figure(id).cloned() else { return };
        let place = self.order.iter().position(|one| *one == id).unwrap_or(self.order.len());
        // The one after it in the order they are listed, whether or not its panels went before it.
        let next = self.order.get(place + 1).or(place.checked_sub(1).and_then(|before| self.order.get(before))).copied();
        self.run.give_back(id);
        self.order.retain(|one| *one != id);
        if self.figure == id {
            self.show(Row::Figure(next.unwrap_or(0)));
            if self.file.is_some() { self.page = Some(figure.page) }
        }
        self.stay();
    }

    /// Every file's figures again.
    fn all_files(&mut self) {
        (self.file, self.page, self.leaves, self.leaves_error) = (None, None, vec![], String::new());
        if self.run.figure(self.figure).is_none() { self.figure = self.order.first().copied().unwrap_or(0) }
    }

    /// Whether a lead is listed: one not struck out, of the kind chosen and about the panel asked about (`asked`).
    fn lists(&self, lead: &Lead, asked: Option<usize>) -> bool {
        !lead.cut && self.group.is_none_or(|group| group == Group::of(&lead.kind)) && asked.is_none_or(|panel| self.concerns(lead, panel))
    }

    /// The leads listed, by their ids.
    pub(crate) fn shown(&self) -> Vec<usize> {
        let asked = self.asked();
        self.leads().iter().filter(|lead| self.lists(lead, asked)).map(|lead| lead.id).collect()
    }

    /// The leads not looked at yet; with the module on show the one gone to is being looked at.
    pub(crate) fn unseen(&self, on_show: bool) -> usize {
        if self.run.stage != Stage::Done { return 0 }
        self.run.leads.iter().filter(|lead| !lead.cut && !lead.seen && !(on_show && self.current == Some(lead.id))).count()
    }

    /// The person had a lead open.
    fn see(&mut self, id: usize) {
        if self.run.stage == Stage::Done { self.run.see(id) } else if let Some(lead) = self.early.iter_mut().find(|lead| lead.id == id) { lead.seen = true }
    }

    /// Go to a lead: it and the one left were looked at.
    pub(crate) fn go(&mut self, to: Option<usize>) {
        for seen in self.current.into_iter().chain(to) { self.see(seen) }
        let same = self.current == to;
        self.alike.unpair();
        if !same { self.basis = false }
        self.current = to;
        self.turn_to(same);
        if let Some(row) = to.and_then(|to| self.shown().iter().position(|id| *id == to)) { self.scroll.scroll_to_item(row + LEADS_FROM) }
    }
}

/// The rows over the leads on their page: what a lead is, and the kinds.
const LEADS_FROM: usize = 2;

/// Why a panel was left out at first, in the window's language: one of the engine's few reasons. Short enough to stand
/// under its picture, or whole.
fn why_words(why: &str, short: bool) -> &'static str {
    match why {
        pictures::PLOT if short => t("像画出来的图"),
        pictures::PLOT => t("像画出来或印出来的图，不像照片"),
        pictures::EMPTY if short => t("几乎空白"),
        _ => [pictures::EMPTY, pictures::SMALL].into_iter().find(|known| *known == why).map_or("", t),
    }
}

/// The keys that remove, as they are said: a Mac's own keyboard has no Delete of its own.
fn remove_keys() -> String {
    let delete = crate::shortcuts::pretty("delete");
    if cfg!(target_os = "macos") { tf!("{} 或 {}", "{} or {}", format!("Del {delete}"), crate::shortcuts::pretty("secondary-backspace")) } else { delete }
}

/// Whether a place is in a box.
fn within([x0, y0, x1, y1]: [f32; 4], (x, y): (f32, f32)) -> bool {
    x >= x0 && x <= x1 && y >= y0 && y <= y1
}

pub(crate) fn boxed(rect: [usize; 4]) -> [f32; 4] {
    rect.map(|v| v as f32)
}

/// A figure as a line names it: by its legend, its page or its file, in the window's language. The record names it in
/// its own (`Picturing::figure_name`).
pub(crate) fn figure_words(run: &Picturing, id: usize) -> String {
    let Some(figure) = run.figure(id) else { return String::new() };
    if run.is_file(figure) { return run.sources.get(figure.source).map_or(String::new(), |source| source.name.clone()) }
    if !figure.label.is_empty() { return figure.label.clone() }
    if figure.whole { return tf!("第 {} 页", "Page {}", figure.page) }
    let nth = run.figures.iter().filter(|other| other.source == figure.source && other.page == figure.page).position(|other| other.id == id).unwrap_or(0) + 1;
    tf!("第 {} 页图 {nth}", "Page {}, figure {nth}", figure.page)
}

/// Whether the figures are of more files than one: a figure is then named with its file.
pub(crate) fn several(run: &Picturing) -> bool {
    run.figures.iter().any(|figure| figure.source != run.figures[0].source)
}

/// The panels of a lead on one line: each by its figure and its place in it, a figure they share named once and a long
/// name cut short.
fn pair_words(run: &Picturing, first: usize, second: usize) -> String {
    const LONG: usize = 24;
    let of = |id: usize| run.panel(id).map(|panel| (panel.figure, run.nth(id)));
    let (Some(one), Some(other)) = (of(first), of(second)) else { return String::new() };
    let named = |(figure, nth): (usize, String)| {
        let name = figure_words(run, figure);
        let name = if name.chars().count() > LONG { format!("{}…", name.chars().take(LONG - 1).collect::<String>().trim_end()) } else { name };
        format!("{name} · {nth}")
    };
    if first == second { named(one) } else if one.0 == other.0 { format!("{} ↔ {}", named(one), other.1) } else { format!("{} ↔ {}", named(one), named(other)) }
}

/// What a panel is named by: its figure, its place in it, and its file where there are several.
pub(crate) fn panel_name(run: &Picturing, id: usize) -> (String, String, String) {
    let Some(panel) = run.panel(id) else { return Default::default() };
    let nth = run.nth(id);
    let file = run.figure(panel.figure).filter(|figure| !run.is_file(figure) && several(run)).and_then(|figure| run.sources.get(figure.source)).map_or(String::new(), |source| source.name.clone());
    (ui::one_line(&figure_words(run, panel.figure)), nth, ui::one_line(&file))
}

/// A name of more letters than that without its first words: what tells one figure from the next is at its end (Extended
/// Data Fig. 7).
pub(crate) fn short(name: String, most: usize) -> String {
    if name.chars().count() <= most { return name }
    let ends = name.char_indices().filter(|(_, c)| *c == ' ').map(|(at, _)| &name[at + 1..]).find(|end| end.chars().count() < most && end.contains(' '));
    ends.map_or_else(|| name.clone(), |end| format!("…{end}"))
}

pub(crate) fn nth_words(nth: &str) -> String {
    tf!("子图 {nth}", "panel {nth}")
}

/// A panel as it is named under its picture, the file first.
pub(crate) fn panel_words(run: &Picturing, id: usize) -> String {
    let (figure, nth, file) = panel_name(run, id);
    format!("{}{figure} · {}", if file.is_empty() { file } else { format!("{file} · ") }, nth_words(&nth))
}

/// The panels of a lead as `pair_words` names them, on a line that may be too short for it: the figures' names are cut, not
/// the numbers. With so much room as they take they are whole.
fn pair_line(run: &Picturing, first: usize, second: usize, wide: f32) -> Div {
    let figure = |name: String| div().min_w_0().truncate().child(SharedString::from(name));
    let number = |words: String| div().flex_none().whitespace_nowrap().child(words);
    let of = |id: usize| run.panel(id).map(|panel| panel.figure);
    // As letters are wide at this size.
    const LETTER: f32 = 7.;
    let (one, other) = (panel_name(run, first), panel_name(run, second));
    let letters = one.0.chars().count() + 5 + if of(first) == of(second) { 5 } else { other.0.chars().count() + 8 };
    let cut = |(figure, nth, _): (String, String, String)| (if letters as f32 * LETTER > wide { short(figure, SHORT) } else { figure }, nth);
    let (one, other) = (cut(one), cut(other));
    let line = div().flex().min_w_0().child(figure(one.0)).child(number(format!("\u{a0}· {}", one.1)));
    if first == second { line } else if of(first) == of(second) { line.child(number(format!("\u{a0}↔ {}", other.1))) } else { line.child(number("\u{a0}↔\u{a0}".into())).child(figure(other.0)).child(number(format!("\u{a0}· {}", other.1))) }
}

/// Where a part of a frame is once the frame is another: at the same shares of it.
fn carried(part: [f32; 4], was: [f32; 4], now: [f32; 4]) -> [f32; 4] {
    let along = |v: f32, low: usize| now[low] + (v - was[low]) * (now[low + 2] - now[low]) / (was[low + 2] - was[low]).max(1.);
    [along(part[0], 0), along(part[1], 1), along(part[2], 0), along(part[3], 1)]
}

/// The smallest panel of a figure that holds a place of it. The units of the one `opened` are among them, and no others.
pub(crate) fn panel_under(run: &Picturing, figure: usize, at: (f32, f32), opened: Option<usize>) -> Option<usize> {
    run.panels_of(figure).filter(|panel| panel.of == 0 || Some(panel.of) == opened).filter(|panel| within(boxed(panel.rect), at)).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| panel.id)
}

/// The panels of a lead that are looked at together, each with what is outlined in it.
pub(crate) fn shown_of<'a>(run: &'a Picturing, lead: &Lead) -> Vec<(usize, Shown<'a>)> {
    let ids = if lead.first == lead.second { vec![lead.first] } else { vec![lead.first, lead.second] };
    ids.into_iter().filter_map(|id| {
        let panel = run.panel(id)?;
        Some((id, Shown { figure: run.figure(panel.figure)?, rect: panel.rect, outlines: lead.outlines(id).into_iter().cloned().collect() }))
    }).collect()
}

/// What a lead found, in a few plain words, and what there is to add: where it is, and what was done to one of the two.
/// `over`, the first of its pictures stands over the second, not to the left of it.
fn conclusion(lead: &Lead, over: bool) -> (String, Vec<String>) {
    let percent = |share: f32| format!("{:.0}%", share * 100.);
    let mut more = vec![];
    let found = match (lead.kind.as_str(), &lead.found) {
        ("within", Some(found)) => return (t("图内两处相同").into(), vec![tf!("各占子图的 {}、{}", "{} and {} of the panel", percent(found.cover_1), percent(found.cover_2)), t("噪点也一致").into()]),
        (pictures::OWN, _) => return (t("自己记的").into(), vec![]),
        ("alike", _) => return (t("相似的一组").into(), vec![tn!("{n} 个子图彼此相似", "{n} like one another", lead.also.len() + 2, "panel")]),
        ("reuse", Some(found)) => found,
        (kind, _) => return (t(pictures::kind_label(kind)).into(), vec![]),
    };
    let (one, other) = if over { (t("上图"), t("下图")) } else { (t("左图"), t("右图")) };
    let shares = tf!("占{one} {}、{other} {}", "{} of the {one}, {} of the {other}", percent(found.cover_1), percent(found.cover_2));
    let head = if found.partial {
        more.push(shares);
        t("局部相同")
    } else if found.cover_1.min(found.cover_2) >= 0.8 {
        t("整幅重复")
    } else if found.cover_2 >= 0.8 {
        more.push(tf!("占{one} {}", "{} of the {one}", percent(found.cover_1)));
        if over { t("下图是上图的局部") } else { t("右图是左图的局部") }
    } else if found.cover_1 >= 0.8 {
        more.push(tf!("占{other} {}", "{} of the {other}", percent(found.cover_2)));
        if over { t("上图是下图的局部") } else { t("左图是右图的局部") }
    } else {
        more.push(shares);
        t("部分重叠")
    };
    if (found.scale - 1.).abs() > 0.05 { more.push(tf!("缩放 {:.2} 倍", "resized {:.2}×", found.scale)) }
    if found.rotation.min(360 - found.rotation.min(360)) > 2 { more.push(tf!("旋转 {}°", "turned {}°", found.rotation)) }
    if found.stretch > 1.05 { more.push(tf!("单向拉伸 {:.2} 倍", "stretched one way {:.2}×", found.stretch)) }
    if found.mirrored { more.push(t("镜像").into()) }
    if found.inverted { more.push(t("反相").into()) }
    if found.noise >= SAME_CAPTURE { more.push(t("噪点也一致").into()) }
    (head.into(), more)
}

/// About how long comparing takes, in words, by what it took where it was measured (`Steps`).
pub(crate) fn how_long(panels: usize, pairs: usize) -> String {
    let seconds = (panels as f32 * (Steps::POINTS + Steps::TRACES) + pairs as f32 * Steps::PAIR) / 1000.;
    if seconds < 12. { t("几秒").into() } else if seconds < 60. { t("不到一分钟").into() } else { about((seconds / 60.).round() as usize) }
}

/// So many minutes, and from an hour on in halves of one.
fn about(minutes: usize) -> String {
    if minutes < 60 { return tf!("大约 {minutes} 分钟", "about {minutes} min") }
    let halves = (minutes + 15) / 30;
    let hours = if halves.is_multiple_of(2) { (halves / 2).to_string() } else { format!("{}.5", halves / 2) };
    tf!("大约 {hours} 小时", "about {hours} h")
}

/// How far the comparing is, in words, with how many it found and how long it still takes.
fn progress_words(Far { progress, left, .. }: Far, found: usize) -> String {
    let at = match progress {
        Progress::Ready(done, of) => tf!("找特征点 {} / {}", "Finding points {} of {}", done, of),
        Progress::Paged(done, of) => tf!("先比同一页的 {} / {}", "Panels of one page first {} of {}", done, of),
        Progress::Compared(done, of) => tf!("两两比对 {} / {}", "Comparing {} of {}", done, of),
        Progress::Traced(done, of) => tf!("查单图痕迹 {} / {}", "Reading for traces {} of {}", done, of),
    };
    let left = left.map(|minutes| if minutes == 0 { t("还要不到一分钟").into() } else { tf!("还要{}", "{} left", about(minutes)) });
    [Some(at), (found > 0).then(|| found_words(found)), left].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn found_words(found: usize) -> String {
    tf!("找到 {found} 处", "{found} found")
}

/// A part of a figure's picture, as large as fits in `room`, at most so many times its own size, with outlines drawn
/// over it in the part's own pixels. The figure is loaded once however many parts of it are shown.
pub(crate) fn panel_picture(folder: &Path, figure: &Figure, rect: [usize; 4], room: (f32, f32), most: f32, outlines: Vec<Vec<[f32; 2]>>) -> Div {
    let [x0, y0, x1, y1] = boxed(rect);
    let (w, h) = ((x1 - x0).max(1.), (y1 - y0).max(1.));
    panel_at(folder, figure, rect, (room.0 / w).min(room.1 / h).min(most), outlines)
}

/// The same at a scale.
pub(crate) fn panel_at(folder: &Path, figure: &Figure, rect: [usize; 4], scale: f32, outlines: Vec<Vec<[f32; 2]>>) -> Div {
    let [x0, y0, x1, y1] = boxed(rect);
    let (w, h) = ((x1 - x0).max(1.), (y1 - y0).max(1.));
    div().relative().flex_none().w(px(w * scale)).h(px(h * scale)).overflow_hidden()
        .child(img(folder.join(&figure.picture)).absolute().left(px(-x0 * scale)).top(px(-y0 * scale)).w(px(figure.w as f32 * scale)).h(px(figure.h as f32 * scale)))
        .when(!outlines.is_empty(), |d| d.child(outlines_over(outlines, scale, (w * scale, h * scale), 2.5)))
}

/// Outlines drawn over a picture of `size` in the window that is shown at `scale`, in the picture's own pixels, with a line
/// so thick.
pub(crate) fn outlines_over(outlines: Vec<Vec<[f32; 2]>>, scale: f32, size: (f32, f32), thick: f32) -> impl IntoElement {
    canvas(|_, _, _| {}, move |bounds, _, window, _| {
        for outline in outlines.iter().filter(|outline| outline.len() > 2) {
            let at = |[x, y]: [f32; 2]| bounds.origin + point(px((x * scale).clamp(1., (size.0 - 1.).max(1.))), px((y * scale).clamp(1., (size.1 - 1.).max(1.))));
            let mut path = PathBuilder::stroke(px(thick));
            path.move_to(at(outline[0]));
            for corner in &outline[1..] { path.line_to(at(*corner)) }
            path.close();
            if let Ok(path) = path.build() { window.paint_path(path, Theme::danger()) }
        }
    }).absolute().top_0().left_0().size_full()
}

/// The number hung over the corner of the `nth` of so many frames, in the window's pixels: how high it is, and how wide at
/// most. Whether it would cover another of them: strips set close under one another would not be seen for their numbers.
pub(crate) const NUMBER: (f32, f32) = (17., 24.);
pub(crate) fn covers(frames: &[[f32; 4]], nth: usize) -> bool {
    let [x, y, ..] = frames[nth];
    frames.iter().enumerate().any(|(other, [x0, y0, x1, y1])| other != nth && *x0 < x + NUMBER.1 && *x1 > x && *y0 < y - 1. && *y1 > y - NUMBER.0 + 1.)
}

/// What a button does when it is clicked.
pub(crate) type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The buttons that make a picture larger and smaller, with how much larger than it fits it is, which is the way back.
/// `more` is said of what else does it.
pub(crate) fn zoom_tools(id: &'static str, zoom: f32, more: String, keys: &std::collections::BTreeMap<String, String>, mut on: impl FnMut(Zoom) -> Click) -> Div {
    let key = |id: &str| crate::shortcuts::pretty(&crate::shortcuts::key_of(id, keys));
    let larger = zoom > 1.01;
    let words = if larger { format!("{:.0}%", zoom * 100.) } else { t("适应").to_string() };
    let wheel = if cfg!(target_os = "macos") { "⌘ " } else { "Ctrl+" };
    div().flex().flex_none().items_center().gap(px(2.))
        .child(ui::icon_action(SharedString::from(format!("{id}-zoom-out")), "zoom-out", if larger { Theme::text_secondary() } else { Theme::line_strong() }, format!("{} {}", t("缩小"), key("zoom-out"))).on_click(on(Zoom::Out)))
        .child(div().id(SharedString::from(format!("{id}-zoom-fit"))).flex().flex_none().items_center().justify_center().w(text_px(44.)).h(text_px(24.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).text_size(text_px(12.)).text_color(if larger { Theme::accent() } else { Theme::text_tertiary() }).tooltip(ui::tip(format!("{} {}", t("整张图放进来"), key("zoom-fit")))).child(words).on_click(on(Zoom::Fit)))
        .child(ui::icon_action(SharedString::from(format!("{id}-zoom-in")), "zoom-in", Theme::text_secondary(), tf!("放大 {}\n也可以双指捏合、{}滚轮；{}", "Larger {}\nA pinch or {}wheel does it too. {}", key("zoom-in"), wheel, more)).on_click(on(Zoom::In)))
}

impl Workspace {
    /// Files handed to the figures' module: a check is made of them, or they are added to the one there, and they are
    /// read for their figures. What is there already stays as the person left it, and a file marked before, in this
    /// conversation or another, goes on from there (`pictured::bring`).
    pub(crate) fn picture_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.picture_bring(paths, false, cx)
    }

    /// The same; `afresh`, what was marked of the files before is left alone and they are read again.
    fn picture_bring(&mut self, paths: Vec<PathBuf>, afresh: bool, cx: &mut Context<Self>) {
        let root = (!afresh).then(|| self.root.clone());
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.picturing.as_ref().is_some_and(|lk| lk.working()) { return }
        let files: Vec<(PathBuf, Source)> = paths.into_iter().map(|path| {
            let source = Source { name: file_name(&path), from: path.display().to_string(), ..Default::default() };
            (path, source)
        }).collect();
        let title = files.iter().find(|(path, _)| pictured::is_pdf(path)).or(files.first()).and_then(|(path, _)| path.file_stem()).map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let looking = lib.picturing.get_or_insert_with(|| Looking::new(Picturing::new(&title, vec![])));
        let first = looking.run.reading(files.iter().map(|(_, source)| source.clone()).collect());
        looking.drop_kept_choice();
        looking.all_files();
        looking.undone = (vec![], vec![]);
        looking.busy = Some(Busy::Finding(t("正在找图…").into()));
        let (library, id) = (lib.info.id.clone(), looking.run.id.clone());
        let folder = lib.store.check_folder(&id);
        // Pictures of files added later are named apart from those there.
        let tag = if first == 0 { String::new() } else { format!("{}-", since_epoch()) };
        let (said, heard) = async_channel::unbounded::<Heard>();
        let names: Vec<Source> = files.iter().map(|(_, source)| source.clone()).collect();
        let (own, place) = (id.clone(), folder.clone());
        let work = cx.background_executor().spawn(async move {
            pictured::bring(&files, root.as_deref(), &own, &folder, &tag, &mut |at, of, name| { let _ = said.try_send((Busy::Finding(tf!("读 {}（{} / {}）", "Reading {} ({} of {})", name, at + 1, of)), None, None)); })
        });
        self.picture_listen(library.clone(), id.clone(), heard, cx);
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id) else { return };
                lk.busy = None;
                let ((sources, figures), earlier) = found.unwrap_or_else(|error| ((names.into_iter().map(|source| Source { error: error.clone(), ..source }).collect(), vec![]), vec![]));
                lk.run.read(first, sources, figures);
                let before = lk.run.panels.len();
                let done = earlier.len() == 1 && earlier[0].run.stage == Stage::Done;
                lk.carried = earlier.iter().filter_map(|one| lk.run.sources.get(first + one.at)).map(|source| source.from.clone()).collect();
                let compared: Vec<_> = earlier.into_iter().map(|one| (one.kept, lk.run.carry(first + one.at, &one.run, one.source))).collect();
                if !compared.is_empty() { pictured::carry_compared(&place, &compared) }
                lk.sort();
                // The leads came along with the only file there is: they are where it was left.
                if done { lk.run.back_to_leads() }
                lk.current = lk.shown().first().copied();
                let carried = lk.run.panels.len() - before;
                // Nothing to go on: the pages themselves are.
                let bare = lk.run.sources.iter().position(has_pages).filter(|_| lk.run.figures.is_empty());
                this.audit_place();
                this.picture_pick_up(cx);
                this.picture_like(cx);
                if let Some(at) = bare { this.picture_file(at, cx) }
                if !compared.is_empty() { this.say_with(tn!("这个文件标过：接着上次的 {n} 个框", "Marked before: going on with the {n} from last time", carried, "frame"), t("重新找"), Cmd::Audit(Do::Picture(Act::Afresh)), cx) }
                this.picture_keep(cx);
            }));
        }).detach();
        self.picture_keep(cx);
    }

    /// A file shown alone, with its pages drawn in the background for what was not found in them; shown already, every
    /// file is again. A picture has no pages: it is gone to.
    fn picture_file(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| at < lk.run.sources.len()) else { return };
        let again = lk.file == Some(at);
        lk.all_files();
        lk.list = ScrollHandle::new();
        let path = PathBuf::from(&lk.run.sources[at].from);
        if again { return cx.notify() }
        if !pictured::is_pdf(&path) {
            let first = lk.run.figures.iter().find(|figure| figure.source == at).map(|figure| figure.id);
            if let Some(id) = first { lk.show(Row::Figure(id)) }
            return cx.notify();
        }
        lk.file = Some(at);
        lk.stay();
        let (library, id, folder) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id));
        let (said, heard) = async_channel::unbounded::<Leaf>();
        let work = cx.background_executor().spawn(async move {
            // Nobody listening any more, the drawing ends.
            pictured::leaves(&path, &folder, &leaf_tag(&path), &mut |page, picture, (w, h)| said.try_send(Leaf { page, picture, w: w as usize, h: h as usize }).is_ok())
        });
        cx.spawn(async move |this, cx| {
            while let Ok(leaf) = heard.recv().await {
                let on = this.update(cx, |this, cx| {
                    let Some(lk) = this.picture_of(&library, &id).filter(|lk| lk.file == Some(at)) else { return false };
                    if !lk.leaves.iter().any(|one| one.page == leaf.page) { lk.leaves.push(leaf) }
                    lk.leaves.sort_by_key(|leaf| leaf.page);
                    if lk.page.is_none() { lk.stay() }
                    cx.notify();
                    true
                });
                if !on.unwrap_or(false) { return }
            }
            if let Err(error) = work.await {
                let _ = this.update(cx, |this, cx| if let Some(lk) = this.picture_of(&library, &id).filter(|lk| lk.file == Some(at)) {
                    lk.leaves_error = error;
                    cx.notify();
                });
            }
        }).detach();
        cx.notify();
    }

    /// A check of figures by its library and its own id, on show or left.
    fn picture_of(&mut self, library: &str, run: &str) -> Option<&mut Looking> {
        self.lib.as_mut().filter(|lib| lib.info.id == library)?.picturing.as_mut().filter(|lk| lk.run.id == run)
    }

    /// Something wanted as well; wanted already and not begun, it is not any more.
    fn picture_want(&mut self, want: Want, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| !lk.fixed()) else { return };
        match lk.wanted.iter().position(|one| *one == want) {
            Some(0) => return,
            Some(at) => { lk.wanted.remove(at); }
            None => lk.wanted.push(want),
        }
        self.picture_take(cx);
        cx.notify();
    }

    /// The first thing wanted is made a figure with panels in the background, and the next after it.
    fn picture_take(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| lk.busy.is_none()) else { return };
        let Some(want) = lk.wanted.first().copied() else { return };
        let (library, id, folder) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id));
        lk.busy = Some(Busy::Taking);
        let (path, picture) = match want {
            Want::Page { source, .. } => (lk.run.sources.get(source).map(|source| PathBuf::from(&source.from)).unwrap_or_default(), String::new()),
            Want::Panels(figure) => (PathBuf::new(), lk.run.figure(figure).map(|figure| figure.picture.clone()).unwrap_or_default()),
        };
        let tag = since_epoch().to_string();
        let work = cx.background_executor().spawn(async move {
            match want {
                Want::Page { page, .. } => pictured::take(&path, page, &folder, &tag).map(|(figure, panels)| (Some(figure), panels)),
                Want::Panels(_) => pictured::wanted(&folder.join(picture), vec![]).map(|panels| (None, panels)),
            }
        });
        cx.spawn(async move |this, cx| {
            let came = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id) else { return };
                lk.busy = None;
                lk.wanted.retain(|one| *one != want);
                let failed = match (came, want) {
                    (Ok((Some(figure), panels)), Want::Page { source, page, instead }) => {
                        lk.step(|lk| lk.took(source, page, instead, figure, panels));
                        None
                    }
                    (Ok((_, panels)), Want::Panels(figure)) => {
                        // Taken back meanwhile, it is not there to have any.
                        lk.step(|lk| if lk.run.figure(figure).is_some() { lk.run.repropose(figure, panels) });
                        None
                    }
                    (Ok(_), _) => None,
                    (Err(error), _) => Some(error),
                };
                if let Some(error) = failed { this.fail(crate::i18n::reasons(&error), cx) }
                this.picture_keep(cx);
                this.picture_take(cx);
            }));
        }).detach();
    }

    /// What the background work says it is at, for the library on show or one left at work.
    fn picture_listen(&self, library: String, run: String, heard: async_channel::Receiver<Heard>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok((at, finds, like)) = heard.recv().await {
                let told = this.update(cx, |this, cx| {
                    let lib = this.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| this.parked.iter_mut().find(|lib| lib.info.id == library));
                    let Some(lk) = lib.and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == run && lk.busy.as_ref().is_some_and(|busy| std::mem::discriminant(busy) == std::mem::discriminant(&at))) else { return };
                    lk.busy = Some(at);
                    if let Some(finds) = finds { lk.bring(finds) }
                    if let Some(like) = like { lk.alike.take(like) }
                    cx.notify();
                });
                if told.is_err() { break }
            }
        }).detach();
    }

    /// Keep the record in the library as it stands.
    pub(crate) fn picture_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_ref().filter(|lk| !lk.run.id.is_empty()) else { return cx.notify() };
        if let Err(err) = lib.store.save_picturing(&lk.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// Compare the panels in the background, and write a picture for each lead. What was compared before is not
    /// compared again, but `again`, when an earlier build did it, for how like the panels are.
    fn picture_compare(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| lk.busy.is_none() && (lk.run.stage == Stage::Choosing || lk.run.stage == Stage::Done && (again || lk.run.stopped.is_some()))) else { return };
        if lk.run.counts().1 == 0 { return }
        lk.begin(again);
        let (library, id, folder, run, halt) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id), lk.run.clone(), lk.halt.clone());
        // A lead's picture is named anew each time: a picture drawn before under the same name would be shown again.
        let tag = since_epoch().to_string();
        let (said, heard) = async_channel::unbounded::<Heard>();
        let work = cx.background_executor().spawn(async move {
            let (mut last, mut gap, mut pace, mut told, mut likened) = (Instant::now(), Duration::ZERO, Pace::default(), 0, Instant::now());
            pictured::compare(&run, &folder, &tag, again, &|| halt.load(Ordering::Relaxed), &mut |progress, found| {
                // Said a few times a second at the most: the comparisons come in thousands, and a list of thousands takes a
                // while to make.
                let now = Instant::now();
                let left = pace.left(progress, found.worked(), now);
                if now.duration_since(last) < gap.max(Duration::from_millis(150)) { return }
                let more = found.count() != told;
                let finds = more.then(|| found.leads());
                (last, gap, told) = (Instant::now(), now.elapsed() * 10, found.count());
                let like = (now.duration_since(likened) >= LIKE_EVERY).then(|| found.kept().likest());
                if like.is_some() { likened = Instant::now() }
                let _ = said.try_send((Busy::Comparing(Some(Far { progress, left, steps: found.steps() })), finds, like));
            })
        });
        self.picture_listen(library.clone(), id.clone(), heard, cx);
        cx.spawn(async move |this, cx| {
            let came = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id && lk.run.stage == Stage::Comparing) else { return };
                (lk.busy, lk.halting) = (None, false);
                match came {
                    Ok(came) => lk.finish(came),
                    Err((through, pairs)) => lk.run.stop(through, pairs),
                }
                this.picture_like(cx);
                this.picture_keep(cx);
            }));
        }).detach();
        self.picture_keep(cx);
    }

    /// The program was closed or killed while it compared: what was written down by then is made a result, as if the person
    /// had stopped it there, unless they did something about it first.
    pub(crate) fn picture_pick_up(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| lk.run.lost() && !lk.working()) else { return };
        lk.recalling = true;
        let (library, id, folder, run) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id), lk.run.clone());
        let work = cx.background_executor().spawn(async move { pictured::pick_up(&run, &folder, &since_epoch().to_string()) });
        cx.spawn(async move |this, cx| {
            let came = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id) else { return };
                lk.recalling = false;
                cx.notify();
                let Some(came) = came.filter(|_| lk.run.lost() && !lk.working()) else { return };
                lk.finish(came);
                this.picture_keep(cx);
            }));
        }).detach();
    }

    pub(crate) fn run_picture(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut() else { return };
        let mut removed = None;
        // Among the leads the keys are for what was last worked in: the open one's panels, or a figure it is on.
        let act = match act {
            Act::Zoom(to) if lk.on_leads() || lk.pair().is_some() => lk.led().map_or(Act::ZoomPair(to), |nth| Act::ZoomLit(nth, to)),
            act => act,
        };
        match act {
            Act::Figure(id) => {
                lk.show(Row::Figure(id));
                return cx.notify();
            }
            Act::Page(page) => {
                lk.show(Row::Page(page));
                return cx.notify();
            }
            Act::File(at) => return self.picture_file(at, cx),
            Act::Take(page) => {
                let Some(source) = lk.file else { return };
                return self.picture_want(Want::Page { source, page, instead: false }, cx);
            }
            Act::Frame(id) => return self.picture_want(Want::Panels(id), cx),
            Act::Whole(id) => {
                let Some(figure) = lk.run.figure(id).filter(|figure| figure.page > 0 && !figure.whole) else { return };
                let want = Want::Page { source: figure.source, page: figure.page, instead: true };
                return self.picture_want(want, cx);
            }
            Act::Bare => {
                // Folded while one of them is on show, the first of the others is.
                let open = lk.bare_listed();
                lk.bare = !open;
                if open && let (with, without) = lk.listed() && without.contains(&lk.figure) && let Some(first) = with.first() { (lk.figure, lk.picked) = (*first, None) }
                return cx.notify();
            }
            Act::Pick(id) => {
                lk.alike.unpair();
                lk.picked = if lk.picked == Some(id) { None } else { Some(id) };
                // In a figure made larger, what is picked in the tray is brought into view.
                if lk.ground.zoom > 1. && let Some(id) = lk.picked { lk.look_at(id, false) }
                return cx.notify();
            }
            Act::ZoomPair(to) => {
                lk.lit.led_away();
                if let Some(lead) = lk.open_lead().cloned() { lk.compared.step(&lead, to) }
                return cx.notify();
            }
            Act::ZoomLit(nth, to) => {
                lk.zoom_lit(nth, to);
                return cx.notify();
            }
            Act::Turn(on) => {
                lk.turn(on);
                return cx.notify();
            }
            Act::Pair(other) => lk.set_beside(other),
            Act::Unpair => {
                lk.alike.unpair();
                return cx.notify();
            }
            Act::Note => lk.note_pair(),
            Act::ToLead(id) => {
                lk.run.back_to_leads();
                if lk.run.stage != Stage::Done { return }
                (lk.group, lk.lit.of) = (None, None);
                lk.go(Some(id));
            }
            Act::Of(panel) => {
                if !lk.on_leads() || panel.is_none() && lk.lit.of.is_none() { return }
                lk.ask(panel);
            }
            Act::Zoom(to) => {
                if !lk.zooms() { return }
                if let Zoom::Panel(id) = to {
                    lk.picked = Some(id);
                    lk.look_at(id, true);
                } else {
                    // About the panel picked, when it is in view: it is what the person wants to see larger.
                    let (size, picked) = (lk.size(), lk.picked.and_then(|id| lk.run.panel(id)).filter(|panel| panel.figure == lk.figure).map(|panel| boxed(panel.rect)));
                    lk.ground.step(size, to, picked);
                }
                return cx.notify();
            }
            Act::Hover(id, on) => {
                if on { lk.hover = Some(id) } else if lk.hover == Some(id) { lk.hover = None }
                return cx.notify();
            }
            Act::Compare => return self.picture_compare(false, cx),
            Act::Relike => return self.picture_compare(true, cx),
            Act::Stop => {
                lk.halt.store(true, Ordering::Relaxed);
                lk.halting = lk.busy.is_some();
                return cx.notify();
            }
            Act::Hand(lead) => {
                let text = match lead {
                    Some(id) => lk.run.lead(id).map(|lead| format!("《{}》图片核查里的一条线索。{DISCLAIMER}\n{}", lk.run.title, lk.run.lead_in_words(lead))).unwrap_or_default(),
                    None => lk.run.record(),
                };
                if text.is_empty() { return }
                lib.library_chat.input.read(cx).focus(window);
                // What is handed to a folded conversation is seen arriving there: it comes back.
                self.audit_chat_back();
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Act::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(lk.run.record()));
                return self.say(t("核查记录已复制。"), cx);
            }
            Act::Export => return self.picture_export(None, cx),
            Act::Show(group) => {
                lk.group = if lk.group == group { None } else { group };
                lk.lit.of = None;
                let shown = lk.shown();
                if lk.current.is_none_or(|current| !shown.contains(&current)) { lk.go(shown.first().copied()) }
            }
            // Beside its figure the open lead is the one the page is about, and there is nothing to fold.
            Act::Open(id) => lk.go(if lk.current == Some(id) && !lk.lit.beside.get() { None } else { Some(id) }),
            Act::Basis | Act::Struck | Act::About => {
                let fold = match act { Act::Basis => &mut lk.basis, Act::Struck => &mut lk.struck, _ => &mut lk.about };
                *fold = !*fold;
                return cx.notify();
            }
            Act::Again => {
                let again: Vec<PathBuf> = lk.run.sources.iter().filter(|source| read_again(source)).map(|source| PathBuf::from(&source.from)).collect();
                for at in (0..lk.run.sources.len()).rev() { if read_again(&lk.run.sources[at]) { lk.run.drop_source(at) } }
                return self.picture_add(again, cx);
            }
            Act::Afresh => {
                if lk.working() { return }
                let files = std::mem::take(&mut lk.carried);
                for at in (0..lk.run.sources.len()).rev() { if files.contains(&lk.run.sources[at].from) { lk.drop_source(at) } }
                self.toast = None;
                return self.picture_bring(files.into_iter().map(PathBuf::from).collect(), true, cx);
            }
            Act::Back if lk.run.stage != Stage::Done => {
                lk.early_open = false;
                return cx.notify();
            }
            Act::Leads if lk.meanwhile() => {
                lk.early_open = true;
                if lk.open_lead().is_none() { lk.go(lk.shown().first().copied()) }
                return cx.notify();
            }
            _ if lk.fixed() && !(lk.on_leads() && matches!(act, Act::Cut(..) | Act::Undo | Act::Redo)) => return,
            Act::Leave(id, left) => lk.step(|lk| lk.run.leave(id, left)),
            Act::LeaveAll(left) => lk.step(|lk| lk.run.leave_figure(lk.figure, left)),
            Act::LeaveFigure(id, left) => lk.step(|lk| lk.run.leave_figure(id, left)),
            Act::GiveBack(id) => {
                lk.step(|lk| lk.remove_figure(id));
                removed = Some(t("去掉了这张图。"));
            }
            Act::Remove(id) => lk.step(|lk| lk.remove_panel(id)),
            Act::Part(rows, columns) => {
                if !lk.part((rows, columns), Instant::now()) { return }
                cx.notify();
            }
            Act::Untick => {
                if lk.run.stage != Stage::Choosing || lk.on_leads() || lk.drag.is_some() || lk.page.is_some() { return }
                lk.step(|lk| match lk.picked {
                    Some(id) => lk.run.leave(id, true),
                    None => lk.run.leave_figure(lk.figure, true),
                })
            }
            Act::Delete => return self.picture_remove(cx),
            // Among the leads, the one last struck out is taken up again.
            Act::Undo | Act::Redo if lk.on_leads() => {
                let Some(id) = (act == Act::Undo).then(|| lk.cuts.pop()).flatten() else { return };
                lk.strike(id, false);
                if !lk.shown().contains(&id) { (lk.group, lk.lit.of) = (None, None) }
                lk.go(Some(id));
            }
            Act::Undo | Act::Redo => {
                if lk.drag.is_some() || !lk.walk(act == Act::Undo) { return }
                // The way back that was said is gone back.
                self.toast = None;
            }
            Act::Back => lk.run.choose_again(),
            Act::Leads => lk.run.back_to_leads(),
            Act::Cut(id, true) if lk.current == Some(id) => return self.picture_strike(cx),
            Act::Cut(id, cut) => {
                lk.cuts.retain(|one| *one != id);
                if cut { lk.cuts.push(id) }
                lk.strike(id, cut);
                lk.see(id);
            }
        }
        // A panel is seen to go from the tray; a figure is more, and the way back is said.
        if let Some(words) = removed { self.say_undoable(words, Cmd::Audit(Do::Picture(Act::Undo)), cx) }
        self.picture_keep(cx);
    }

    /// The panels settled so far as training data (`wisp_core::audit::dataset`): a zip written where the person
    /// chooses, or to `to` without asking (a scripted run's).
    pub(crate) fn picture_export(&mut self, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(run) = lib.picturing.as_ref().map(|lk| lk.run.clone()).filter(|run| !run.panels.is_empty()) else { return };
        let folder = lib.store.check_folder(&run.id);
        // Named by the first file, as the conversation is.
        let first = run.sources.first().map_or(run.title.as_str(), |source| source.name.as_str());
        let stem = wisp_core::archive::file_stem(&Path::new(first).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default(), "figures");
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(crate::app::Pick::Frames, &directory, &tf!("{stem}（子图标注）.zip", "{stem} (panels).zip"), cx));
        cx.spawn(async move |this, cx| {
            let path = match (picked, to) {
                (Some(picked), _) => match picked.await {
                    Ok(Ok(Some(path))) => path,
                    Ok(Ok(None)) => return,
                    Ok(Err(err)) => return drop(this.update(cx, |this, cx| this.fail(format!("{err:#}"), cx))),
                    Err(_) => return,
                },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            let path = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) { path } else {
                let mut named = path.into_os_string();
                named.push(".zip");
                PathBuf::from(named)
            };
            let (target, figures, panels) = (path.clone(), run.figures.len(), run.panels.len());
            let written = cx.background_executor().spawn(async move {
                let zip = wisp_core::audit::dataset::zip(&run, env!("CARGO_PKG_VERSION"), |name| std::fs::read(folder.join(name)).map_err(|err| format!("{name}：{err}")))?;
                std::fs::write(&target, zip).map_err(|err| format!("{}：{err}", target.display()))
            }).await;
            this.update(cx, |this, cx| match written {
                Ok(()) => this.say_with(tf!("已导出 {figures} 张图、{panels} 个框到 {}", "Exported {figures} figures with {panels} frames to {}", path.display()), ui::reveal_label(), Cmd::RevealPath(path), cx),
                Err(err) => this.fail(tf!("没有导出：{err}", "Not exported: {err}"), cx),
            }).ok();
        }).detach();
    }

    /// Whether the arrows move a panel: one is picked on the figure on show.
    pub(crate) fn picture_moves(&self) -> bool {
        self.audit_has_page() && self.lib.as_ref().is_some_and(|lib| lib.audit_desk.module == crate::audit_desk::Module::Pictures && lib.picturing.as_ref().is_some_and(|lk| lk.movable().is_some()))
    }

    /// Alt and an arrow: the panel picked has a row or a column more, or one fewer. Whether there was one.
    pub(crate) fn picture_part_key(&mut self, rows: isize, columns: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let on = self.modal.is_none() && self.menu.is_none() && self.picture_moves();
        if on { self.run_picture(Act::Part(rows, columns), window, cx) }
        on
    }

    /// No panel is picked any more, and the arrows go from figure to figure again. Whether one was.
    pub(crate) fn picture_unpick(&mut self) -> bool {
        self.picture_moves() && self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).is_some_and(|lk| lk.picked.take().is_some())
    }

    /// Esc: no panel is picked any more; among the leads none is asked about. Whether one was.
    pub(crate) fn picture_escape(&mut self) -> bool {
        let here = self.audit_has_page() && self.lib.as_ref().is_some_and(|lib| lib.audit_desk.module == crate::audit_desk::Module::Pictures);
        // The two set beside one another first: the panel stays picked.
        if let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| here && lk.pair().is_some()) {
            lk.alike.unpair();
            return true;
        }
        if self.picture_unpick() { return true }
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| here && lk.on_leads() && lk.lit.of.is_some()) else { return false };
        lk.ask(None);
        true
    }

    /// The panel picked goes, else the figure on show: while the panels are settled (among the leads the key strikes
    /// nothing out). A panel is seen to go from the tray; a figure is more, and the way back is said.
    fn picture_remove(&mut self, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.stage == Stage::Choosing && !lk.on_leads() && !lk.fixed() && lk.drag.is_none() && lk.page.is_none()) else { return };
        match lk.picked {
            Some(id) => lk.step(|lk| lk.remove_panel(id)),
            None if lk.run.figure(lk.figure).is_some() => {
                lk.step(|lk| lk.remove_figure(lk.figure));
                self.say_undoable(t("去掉了这张图。"), Cmd::Audit(Do::Picture(Act::Undo)), cx);
            }
            None => return,
        }
        self.picture_keep(cx);
    }

    /// An arrow: the panel picked moves; else among the leads to the next, which opens; among the figures to the next one.
    pub(crate) fn picture_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        if nav == Nav::Trash { return self.picture_remove(cx) }
        if lk.movable().is_some() && matches!(nav, Nav::Left | Nav::Right | Nav::Up | Nav::Down | Nav::MarkLeft | Nav::MarkRight | Nav::MarkUp | Nav::MarkDown) {
            if lk.nudge(nav, Instant::now()) { self.picture_keep(cx) }
            return;
        }
        match lk.run.stage {
            _ if lk.on_leads() => {
                let Some(to) = stepped(&lk.shown(), lk.current, nav) else { return };
                lk.go(Some(to));
                self.picture_keep(cx);
            }
            Stage::Choosing | Stage::Comparing => {
                if lk.file.is_some() {
                    // The rows by their places, since a figure and a page may have one number.
                    let rows = lk.rows();
                    let now = lk.page.map_or(Row::Figure(lk.figure), Row::Page);
                    let Some(to) = stepped(&(0..rows.len()).collect::<Vec<_>>(), rows.iter().position(|row| *row == now), nav) else { return };
                    lk.show(rows[to]);
                    lk.list.scroll_to_item(to + 1 + usize::from(matches!(rows[to], Row::Page(_))));
                    return cx.notify();
                }
                let (mut listed, bare) = lk.listed();
                if lk.bare_listed() { listed.extend(bare) }
                let Some(to) = stepped(&listed, Some(lk.figure), nav) else { return };
                (lk.figure, lk.picked, lk.hover) = (to, None, None);
                if let Some(row) = listed.iter().position(|id| *id == to) { lk.list.scroll_to_item(row) }
                cx.notify();
            }
            Stage::Finding | Stage::Done => {}
        }
    }

    /// X: the lead gone to is struck out, and the next one gone to; at the list's end the one before it.
    pub(crate) fn picture_strike(&mut self, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.on_leads()) else { return };
        let shown = lk.shown();
        let Some(id) = lk.current.filter(|id| shown.contains(id)) else { return };
        // The last one about the panel asked about: the others are there again.
        let shown = if shown.len() == 1 && lk.lit.of.take().is_some() { lk.shown() } else { shown };
        let next = stepped(&shown, Some(id), Nav::Down).or_else(|| stepped(&shown, Some(id), Nav::Up));
        lk.strike(id, true);
        lk.cuts.push(id);
        lk.go(next);
        self.picture_keep(cx);
    }

    /// Where the pointer is on the figure on show, in the figure's own pixels.
    fn picture_at(&self, position: Point<Pixels>) -> Option<((f32, f32), f32)> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        let (bounds, scale) = (lk.bounds.get(), lk.scale.get());
        if scale <= 0. || lk.fixed() || lk.page.is_some() || lk.run.stage != Stage::Choosing { return None }
        Some(((f32::from(position.x - bounds.origin.x) / scale, f32::from(position.y - bounds.origin.y) / scale), scale))
    }

    /// What of a frame is under the pointer to be held: a handle or the edge of the picked panel, else another panel's
    /// edge, else the picked panel from inside.
    fn picture_grab(&self, at: (f32, f32), scale: f32) -> Option<(usize, Grab, [f32; 4])> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        let (reach, grip) = (REACH / scale, GRIP / scale);
        let held = lk.picked.and_then(|id| lk.run.panel(id)).filter(|panel| panel.figure == lk.figure).and_then(|panel| handles::grab_at(boxed(panel.rect), at, grip, reach).map(|grab| (panel.id, grab, boxed(panel.rect))));
        let opened = lk.opened();
        held.or_else(|| lk.run.panels_of(lk.figure).filter(|panel| panel.of == 0 || Some(panel.of) == opened).filter(|panel| handles::on_edge(boxed(panel.rect), at, reach)).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| (panel.id, Grab::Body, boxed(panel.rect))))
            .or_else(|| lk.movable().and_then(|id| lk.run.panel(id)).map(|panel| (panel.id, Grab::Body, boxed(panel.rect))).filter(|(_, _, rect)| within(*rect, at)))
    }

    /// The smallest panel of the figure on show that holds a place of it.
    fn picture_under(&self, at: (f32, f32)) -> Option<usize> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        panel_under(&lk.run, lk.figure, at, lk.opened())
    }

    /// The pointer went down on the figure: on a handle or the edge of the picked panel it holds that; on another
    /// panel's edge it picks and holds that one; inside the picked panel it holds that too; anywhere else a new frame
    /// begins (a frame not picked is hollow: inside a panel a smaller one can be drawn). Twice, it makes what it is on larger, or the figure as it fits again.
    fn picture_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        // The ground under the figure has a press of its own.
        cx.stop_propagation();
        let Some((at, scale)) = self.picture_at(event.position) else { return };
        if event.click_count == 2 {
            let under = self.picture_under(at);
            let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
            let (about, size) = (lk.ground.about(event.position), lk.size());
            match under {
                _ if lk.ground.zoom > 1.01 => lk.ground.zoom_to(size, 1., about),
                Some(id) => {
                    lk.picked = Some(id);
                    lk.look_at(id, true);
                }
                None => lk.ground.zoom_to(size, SPOT, about),
            }
            return cx.notify();
        }
        let grabbed = self.picture_grab(at, scale);
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        lk.drag = Some(match grabbed {
            Some((id, grab, rect)) => {
                lk.picked = Some(id);
                Drag::Hold(id, grab, at, rect, rect)
            }
            None => Drag::Draw(at, at),
        });
        cx.notify();
    }

    fn picture_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((at, scale)) = self.picture_at(event.position) else { return };
        let dragging = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).is_some_and(|lk| lk.drag.is_some());
        // The button was let go where this could not hear it.
        if dragging && event.pressed_button != Some(MouseButton::Left) { return self.picture_release(cx) }
        if !dragging {
            // Pointed at: the panel lights up here and in the tray, and the pointer says what it would hold.
            let (hover, over) = (self.picture_under(at), self.picture_grab(at, scale).map(|(_, grab, _)| grab));
            let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.hover != hover || lk.over != over) else { return };
            (lk.hover, lk.over) = (hover, over);
            if let Some(nth) = hover.and_then(|id| lk.run.panels_of(lk.figure).position(|panel| panel.id == id)) { lk.tray.scroll_to_item(nth) }
            return cx.notify();
        }
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let size = lk.run.figure(lk.figure).map_or((0., 0.), |figure| (figure.w as f32, figure.h as f32));
        // A click is never quite still: a panel goes with the pointer once that has gone somewhere.
        if let Some(Drag::Hold(_, Grab::Body, from, was, now)) = lk.drag && was == now && (at.0 - from.0).abs().max((at.1 - from.1).abs()) * scale < STILL { return }
        lk.drag = match lk.drag {
            Some(Drag::Draw(from, _)) => Some(Drag::Draw(from, (at.0.clamp(0., size.0), at.1.clamp(0., size.1)))),
            Some(Drag::Hold(id, grab, from, rect, _)) => Some(Drag::Hold(id, grab, from, rect, handles::drag(rect, grab, from, at, size, LEAST))),
            None => None,
        };
        // Near the edge of its room, a figure made larger comes along: a frame may be longer than is seen at once.
        if lk.ground.zoom > 1. {
            let ((x, y), room) = (lk.ground.about(event.position), lk.ground.room.get());
            let along = |at: f32, room: f32| if at < NEAR_EDGE { ALONG } else if at > room - NEAR_EDGE { -ALONG } else { 0. };
            lk.ground.pan = (lk.ground.pan.0 + along(x, room.0), lk.ground.pan.1 + along(y, room.1));
            lk.ground.pan = lk.ground.corner(size);
        }
        cx.notify();
    }

    /// The ground is taken hold of, with the left button beside the figure or the middle one anywhere: the figure goes
    /// with the hand.
    fn picture_hold(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.zooms()) else { return };
        if event.button == MouseButton::Left { lk.picked = None }
        if lk.ground.zoom > 1. { lk.ground.hand = Some((event.position, lk.ground.corner(lk.size()))) }
        cx.notify();
    }

    /// The keys that size a PDF size the figure while one is on show to be settled, and the pictures of an open lead.
    /// Whether they did.
    pub(crate) fn picture_zoom_key(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let on = self.audit_has_page() && self.lib.as_ref().is_some_and(|lib| lib.audit_desk.module == crate::audit_desk::Module::Pictures && lib.picturing.as_ref().is_some_and(|lk| lk.zooms() || lk.open_lead().is_some()));
        if on { self.run_picture(Act::Zoom(match id { "zoom-in" => Zoom::In, "zoom-out" => Zoom::Out, _ => Zoom::Fit }), window, cx) }
        on
    }

    /// The pointer was let go: a frame drawn large enough is a panel, picked; one that was only a click picks the
    /// smallest panel under it, or none; a panel held is where it was left.
    fn picture_release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).and_then(|lk| lk.drag.take()) else { return };
        let (Drag::Draw(from, _) | Drag::Hold(_, _, from, ..)) = drag;
        let under = self.picture_under(from);
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let size = lk.run.figure(lk.figure).map_or((0, 0), |figure| (figure.w, figure.h));
        match drag {
            Drag::Draw(from, to) if (to.0 - from.0).abs() >= LEAST && (to.1 - from.1).abs() >= LEAST => {
                if let Some(rect) = panels::clamped([from.0, from.1, to.0, to.1], size.0, size.1) { lk.picked = lk.step(|lk| lk.run.draw(lk.figure, rect, "")) }
            }
            Drag::Draw(..) => {
                lk.picked = under;
                self.picture_show_picked();
                return cx.notify();
            }
            Drag::Hold(id, grab, from, was, now) => {
                if was == now {
                    // Only a click: in the picked panel, on a smaller one in it, that is picked.
                    let scale = lk.scale.get().max(0.01);
                    if grab == Grab::Body && !handles::on_edge(was, from, REACH / scale) { lk.picked = under }
                    self.picture_show_picked();
                    return cx.notify();
                }
                if let Some(rect) = panels::clamped(now, size.0, size.1) { lk.step(|lk| lk.run.reshape(id, rect)) }
            }
        }
        self.picture_show_picked();
        self.picture_keep(cx);
    }

    /// The picked panel's picture is brought into the tray's view.
    fn picture_show_picked(&self) {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return };
        if let Some(nth) = lk.picked.and_then(|id| lk.run.panels_of(lk.figure).position(|panel| panel.id == id)) { lk.tray.scroll_to_item(nth) }
    }

    /// Which of its four steps the figures' check is at, from 0: the figures found, the panels settled, compared, the leads.
    pub(crate) fn picture_step(&self) -> usize {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return 0 };
        match lk.run.stage {
            Stage::Finding => 0,
            Stage::Choosing => 1,
            Stage::Comparing => 2,
            Stage::Done => 3,
        }
    }

    /// What the figures' check is at, in a few words, for the column's head.
    pub(crate) fn picture_state(&self) -> String {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return String::new() };
        let run = &lk.run;
        let files = tn!("{n} 个文件", "{n}", run.sources.len(), "file");
        match run.stage {
            Stage::Finding => files,
            Stage::Done => {
                let cut = run.leads.iter().filter(|lead| lead.cut).count();
                let unseen = tn!("{n} 条没看", "{n} not looked at", lk.unseen(true), "lead");
                if cut > 0 { format!("{unseen} · {}", tf!("{} 条划掉", "{} struck out", cut)) } else { unseen }
            }
            _ => {
                let (all, compared) = run.counts();
                format!("{files} · {}", tf!("{} 张图 · {} / {} 个子图参与比对", "{} figures · {} of {} panels compared", run.figures.len(), compared, all))
            }
        }
    }

    /// The figures' page: the files being read, the figures with their panels to settle, or the leads; with its foot.
    /// `height` is the room between the column's rows and the foot.
    pub(crate) fn picture_page(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> (Div, Option<Foot>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return (div(), None) };
        if lk.on_leads() {
            // Without a foot the page has its room as well.
            let foot = lk.run.stage != Stage::Done || lk.run.stopped.is_some();
            let parts = crate::audit_where::parts(width, if foot { height } else { height + f32::from(text_px(FOOT_H)) }).filter(|_| !lk.leads().is_empty());
            lk.light(parts);
            // In a narrow column the pictures are as large while there is a foot as they are in the end.
            return (self.picture_leads(width, height + f32::from(text_px(FOOT_H)), parts, cx), foot.then(|| self.picture_foot(cx)));
        }
        match lk.run.stage {
            // With nothing found, the pages of the file on show are what there is to choose from.
            Stage::Finding if lk.file.is_some() && !lk.fixed() => (self.picture_choosing(width, height, cx), Some(self.picture_foot(cx))),
            Stage::Finding => self.picture_finding(cx),
            _ => (self.picture_choosing(width, height, cx), Some(self.picture_foot(cx))),
        }
    }

    /// The files are being read for their figures, or no figure came of them.
    fn picture_finding(&self, cx: &mut Context<Self>) -> (Div, Option<Foot>) {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return (div(), None) };
        let page = |line: AnyElement| div().flex().flex_col().flex_1().min_h_0().px(px(20.)).py(px(24.)).child(line);
        if let Some(Busy::Finding(words)) = &lk.busy {
            return (page(div().flex().items_center().gap(px(8.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("picture-finding", 14., Theme::accent())).child(words.clone()).into_any_element()), None);
        }
        let none = lk.run.sources.iter().all(|source| source.error == pictured::NO_FIGURE);
        let quiet = |words: &'static str| div().max_w(px(560.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(words).into_any_element();
        // Nothing went wrong: the person removed them all.
        let emptied = lk.run.sources.iter().all(|source| source.error.is_empty());
        let line = if emptied { quiet(t("图都去掉了。撤销可以找回来；PDF 还可以点上面的文件，从它的页里重新勾。")) } else if none { quiet(t("没有自动找到图。点上面的文件看它的每一页，把有图的页勾上。")) } else { ui::error_line(&crate::i18n::reasons(&lk.run.error)).into_any_element() };
        let act = if lk.run.sources.iter().any(read_again) { ui::primary_button("picture-again", t("再读一次")).on_click(self.on(Cmd::Audit(Do::Picture(Act::Again)), cx)) } else if let Some(at) = lk.run.sources.iter().position(has_pages) { ui::primary_button("picture-pages", t("看每一页")).on_click(self.on(Cmd::Audit(Do::Picture(Act::File(at))), cx)) } else { ui::primary_button("picture-more", t("添加文件")).on_click(self.on(Cmd::Audit(Do::Files), cx)) };
        (page(line), Some(Foot::words(t("还没有可以比对的图").into(), act.into_any_element())))
    }

    /// The foot while the panels are settled or compared: what comparing takes, how far it is, and the button.
    fn picture_foot(&self, cx: &mut Context<Self>) -> Foot {
        let none = || Foot::none("先定下要比对的子图");
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return Foot::words(String::new(), none()) };
        let run = &lk.run;
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        // What was found so far is looked at on the leads' page, from which the way back is at its head.
        let found = if lk.meanwhile() { &lk.early } else { &run.leads }.iter().filter(|lead| !lead.cut).count();
        let look = (!lk.on_leads() && (lk.meanwhile() && found > 0 || run.settled())).then(|| ui::secondary_button("picture-early", if found > 0 { t("看找到的") } else { t("回到线索") }).when(lk.working(), |d| d.tooltip(ui::tip(t("比对接着进行")))));
        if let Some(Busy::Comparing(far)) = &lk.busy {
            // Its steps side by side, each as wide as the time it takes; the words over them, which may be of any length.
            let steps = far.map_or(([0.; 4], Steps { panels: run.counts().1, near: 0, far: run.pairs().1 }.shares()), |far| (far.steps.parts(far.progress), far.steps.shares()));
            let bar = div().flex().w_full().max_w(px(560.)).gap(px(3.)).children(steps.0.iter().zip(steps.1).filter(|(_, share)| *share > 0.004).map(|(part, share)| div().flex_none().min_w(px(5.)).w(relative(share * 0.96)).child(ui::progress_bar(1000, &[((part * 1000.) as usize, "", Theme::accent())]))));
            let words = if lk.halting { t("正在停下…").to_string() } else { far.map_or_else(|| t("正在比对…").to_string(), |far| progress_words(far, if lk.meanwhile() { found } else { 0 })) };
            let state = div().flex().flex_col().flex_1().min_w_0().gap(px(5.)).child(div().w_full().truncate().child(words)).child(bar);
            // With the pairs of one page through, what is left is the less likely the further it goes.
            let stop = if matches!(far, Some(Far { progress: Progress::Compared(..), .. })) { t("最可能的先比过了，越往后越不像。停下后，到这里为止的结果就能用，之后也可以接着比") } else { t("停下后，到这里为止的结果就能用，之后也可以接着比") };
            let act = div().flex().flex_none().items_center().gap(px(8.)).when(!lk.halting, |d| d
                .children(look.map(|button| button.on_click(self.on(act(Act::Leads), cx))))
                .child(ui::secondary_button("picture-stop", t("停下")).tooltip(ui::tip(stop)).on_click(self.on(act(Act::Stop), cx))));
            return Foot { state: state.into_any_element(), act: act.into_any_element() };
        }
        if lk.busy == Some(Busy::Taking) {
            let words = match lk.wanted.len() {
                0 | 1 => t("正在取这一页…").to_string(),
                n => tf!("正在取，还有 {} 个在等", "Taking it, {} more waiting", n - 1),
            };
            return Foot { state: div().flex().flex_1().items_center().gap(px(8.)).child(ui::spinner("picture-taking", 12., Theme::accent())).child(words).into_any_element(), act: div().into_any_element() };
        }
        let (panels, pairs) = run.pairs();
        let compared = run.counts().1;
        if compared == 0 { return Foot::words(String::new(), none()) }
        if run.settled() && run.stopped.is_none() { return Foot::words(t("子图没有改动，线索都还在").into(), ui::primary_button("picture-leads", t("回到线索")).on_click(self.on(act(Act::Leads), cx)).into_any_element()) }
        if lk.recalling && run.lost() { return Foot::words(t("正在读上次比过的…").into(), div().into_any_element()) }
        if let Some((done, of)) = run.stopped {
            let words = [(!lk.ran).then(|| t("上次停在这里").to_string()), Some(tf!("比了 {} / {} 对，其余没有看", "{} of {} pairs compared, the rest not looked at", done, of)), (found > 0 && !lk.on_leads()).then(|| found_words(found))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let buttons = div().flex().flex_none().items_center().gap(px(8.))
                .children(look.map(|button| button.on_click(self.on(act(Act::Leads), cx))))
                .child(ui::primary_button("picture-go", t("继续")).on_click(self.on(act(Act::Compare), cx)));
            return Foot::words(words, buttons.into_any_element());
        }
        let button = ui::primary_button("picture-compare", tn!("比对 {n} 个子图", "Compare {n}", compared, "panel")).on_click(self.on(act(Act::Compare), cx)).into_any_element();
        if compared == 1 { return Foot::words(t("1 个子图 · 只查图内重复和痕迹").into(), button) }
        Foot::words(tf!("{} 个子图 · {} 对 · {}", "{} panels · {} pairs · {}", panels, pairs, how_long(panels, pairs)), button)
    }

    /// The figures and their panels, to settle: the figures as a list of small pictures, the one on show with its panels
    /// framed, and under it the tray of those panels.
    fn picture_choosing(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(lk) = lib.picturing.as_ref() else { return div() };
        let run = &lk.run;
        let folder = lib.store.check_folder(&run.id);
        let wide = width >= STACK_UNDER;
        let list = self.picture_list(&folder, wide, cx);
        if let Some(page) = lk.page { return div().flex().flex_1().min_h_0().when(!wide, |d| d.flex_col()).child(list).child(self.picture_leaf(&folder, page, if wide { width - LIST_W } else { width }, height - if wide { 0. } else { 136. }, cx)) }
        let Some(figure) = run.figure(lk.figure) else { return div().flex().flex_1().min_h_0().child(list).child(div().flex_1()) };
        let own: Vec<&pictures::Panel> = run.panels_of(figure.id).collect();
        let picked = lk.picked.and_then(|id| own.iter().position(|panel| panel.id == id));
        // How much each part of the page has: the tray as its rows take, the figure the rest.
        let room = (if wide { width - LIST_W } else { width } - 32.).max(120.);
        let across = ((room + THUMB_GAP) / (THUMB.0 + THUMB_GAP)).floor().max(1.) as usize;
        let row = THUMB.1 + THUMB_WORDS + 4. + THUMB_GAP;
        // Once something was compared, a row under the tray for those most like the panel picked; in a low window the tray gives
        // way to it, not the figure.
        let likens = lk.likens();
        let rows = own.len().div_ceil(across).clamp(1, if height > 760. && !likens { TRAY_ROWS + 1 } else if likens && height < 660. { 1 } else { TRAY_ROWS });
        let tray = if own.is_empty() { 24. } else { rows as f32 * row };
        let like = if likens { crate::audit_like::tall(run, room, 1) } else { 0. };
        let left = (height - if wide { 0. } else { 136. } - TRAY_HEAD * 2. - tray - like - 2. * GROUND - 20.).max(160.);
        // The room the figure has stands whatever the figure is, so that one made larger has all of it.
        let (across_room, down_room) = (room - 2., left + 2. * GROUND);
        lk.ground.lay(lk.size(), (across_room, down_room));
        let scale = lk.ground.scale();
        lk.scale.set(scale);
        let corner = lk.ground.corner(lk.size());
        let file = run.sources.get(figure.source).filter(|_| several(run) && !run.is_file(figure)).map(|source| source.name.clone());
        let about = [file, (figure.page > 0 && !figure.label.is_empty()).then(|| tf!("第 {} 页", "Page {}", figure.page))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let head = div().flex().flex_none().items_center().gap(px(8.)).h(px(TRAY_HEAD))
            .child(div().min_w_0().truncate().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ui::one_line(&figure_words(run, figure.id)))))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(about))
            // The figure as it was cut is not what the page shows: the page in its place, or no figure at all.
            .when(!lk.fixed() && figure.page > 0, |d| if figure.whole {
                d.child(ui::ghost_button("picture-give-back", None, Some(t("不要这张图").into())).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(tf!("从图里去掉（{}）；之后还能从这个文件的页里勾回来", "Takes it off the figures ({}); it can be ticked again among the file’s pages", remove_keys()))).on_click(self.on(Cmd::Audit(Do::Picture(Act::GiveBack(figure.id))), cx)))
            } else {
                d.child(ui::ghost_button("picture-whole", None, Some(t("改用整页").into())).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(t("图没有截全时：用这一页的全部内容代替在这一页上找到的图"))).on_click(self.on(Cmd::Audit(Do::Picture(Act::Whole(figure.id))), cx)))
            });
        let head = head.child(self.picture_tools(lk, cx));
        let bounds = lk.ground.place.clone();
        let ground = div().id("picture-ground").relative().flex_none().w_full().h(px(down_room + 2.)).overflow_hidden().rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
            .when(lk.ground.zoom > 1., |d| d.cursor(if lk.ground.hand.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
            .child(canvas(move |now, _, _| bounds.set(now), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(div().absolute().left(px(corner.0)).top(px(corner.1)).child(self.picture_view(&folder, figure, &own, scale, cx)))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| this.ground_wheel(Which::Settled, event, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.picture_hold(event, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(|this, event: &MouseDownEvent, _, cx| this.picture_hold(event, cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.ground_carry(Which::Settled, event, cx)));
        let view = div().flex().flex_col().flex_1().min_w_0().min_h_0()
            .child(div().id("picture-pane").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(16.)).pb(px(10.))
                // Two set beside one another have the figure's place.
                .map(|d| match lk.pair() {
                    Some(pair) => d.child(self.lead_pair(run, &folder, pair, (room, down_room + 2.), false, cx)),
                    None => d.child(head).child(ground),
                })
                .child(self.picture_tray(&folder, figure, &own, picked, tray, cx))
                .when(likens, |d| d.child(self.like_row(lk, &folder, room, 1, cx))));
        if wide { div().flex().flex_1().min_h_0().child(list).child(view) } else { div().flex().flex_col().flex_1().min_h_0().child(list).child(view) }
    }

    /// At the figure's head: a step back, and the figure made larger and smaller.
    fn picture_tools(&self, lk: &Looking, cx: &mut Context<Self>) -> Div {
        let some = !lk.undone.0.is_empty() && !lk.fixed();
        let undo = ui::icon_action("picture-undo", "undo-2", if some { Theme::text_secondary() } else { Theme::line_strong() }, tf!("撤销上一步 {}，重做 {}", "Undo the last change {}, redo {}", crate::shortcuts::pretty("secondary-z"), crate::shortcuts::pretty("secondary-shift-z"))).when(some, |d| d.on_click(self.on(Cmd::Audit(Do::Picture(Act::Undo)), cx)));
        let more = tf!("双击一个子图，放大到它", "Double-click a panel to fill the view with it");
        div().flex().flex_none().items_center().gap(px(2.)).child(undo)
            .child(div().flex_none().w(px(1.)).h(text_px(14.)).mx(px(4.)).bg(Theme::line()))
            .child(zoom_tools("picture", lk.ground.zoom, more, &self.settings.shortcuts, |zoom| Box::new(self.on(Cmd::Audit(Do::Picture(Act::Zoom(zoom))), cx))))
    }

    /// The figures as small pictures, those with panels to compare first, and those without any panel folded to a line.
    fn picture_list(&self, folder: &Path, wide: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div().id("picture-figures") };
        let run = &lk.run;
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let entry = |id: usize, this: &Self, cx: &mut Context<Self>| {
            let figure = run.figure(id)?;
            let (of, on) = (run.panels_of(id).count(), run.panels_of(id).filter(|panel| !panel.left).count());
            let chosen = id == lk.figure && lk.page.is_none();
            let name = figure_words(run, id);
            let file = run.sources.get(figure.source).filter(|_| several(run) && !run.is_file(figure)).map(|source| source.name.clone());
            let tip = file.as_ref().map_or_else(|| name.clone(), |file| format!("{file} · {name}"));
            let small = panel_picture(folder, figure, [0, 0, figure.w, figure.h], LIST_PICTURE, 1., vec![]);
            let ticked = if on == 0 { Some(false) } else if on == of { Some(true) } else { None };
            let (toggle, says) = if of == 0 { (Act::Frame(id), t("把这张图也拿来比：自动框出子图")) } else if on == of { (Act::LeaveFigure(id, true), t("这张图都不比")) } else { (Act::LeaveFigure(id, false), t("这张图都比")) };
            let waits = lk.wanted.contains(&Want::Panels(id));
            Some(div().id(("picture-figure", id)).flex().flex_col().flex_none().gap(px(3.)).p(px(5.)).rounded(px(8.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).when(chosen, |d| d.bg(Theme::accent_soft())).cursor_pointer().hover(|s| s.bg(if chosen { Theme::accent_soft() } else { Theme::hover() })).tooltip(ui::tip(tip))
                .child(div().relative().flex().items_center().justify_center().w(px(LIST_PICTURE.0)).h(px(LIST_PICTURE.1)).rounded(px(4.)).overflow_hidden().bg(gpui::white()).child(div().when(of == 0, |d| d.opacity(0.7)).child(small))
                    .child(this.picture_tick(SharedString::from(format!("picture-figure-tick-{id}")), ticked, waits, says, toggle, cx)))
                .child(div().flex().items_center().gap(px(6.)).w(px(LIST_PICTURE.0)).text_size(text_px(12.)).line_height(text_px(17.))
                    .child(div().flex_1().min_w_0().truncate().text_color(if on > 0 || chosen { Theme::text() } else { Theme::text_secondary() }).child(SharedString::from(ui::one_line(&name))))
                    .children((of > 0).then(|| div().flex_none().text_size(text_px(11.)).text_color(if on > 0 { Theme::text_secondary() } else { Theme::text_tertiary() }).child(format!("{on} / {of}")))))
                .when_some(file, |d, file| d.child(div().w(px(LIST_PICTURE.0)).truncate().text_size(text_px(10.5)).line_height(text_px(14.)).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&file)))))
                .on_click(this.on(act(Act::Figure(id)), cx)))
        };
        let place = |list: Stateful<Div>| if wide { list.flex_col().flex_none().items_center().overflow_y_scroll().w(px(LIST_W)).h_full().border_r_1().border_color(Theme::line()) } else { list.flex_none().overflow_x_scroll().w_full().h(px(136.)).border_b_1().border_color(Theme::line()) };
        // One file alone: its figures, and the pages nothing was taken of.
        if let Some(source) = lk.file.and_then(|at| run.sources.get(at)) {
            let all = lk.rows();
            let others = all.iter().filter(|row| matches!(row, Row::Page(_))).count();
            let back = || div().id("picture-all-files").flex().flex_none().items_center().gap(px(5.)).when(wide, |d| d.w_full()).h(text_px(24.)).px(px(6.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(tf!("现在只列出 {}", "Only {} is listed now", source.name)))
                .child(ui::icon("arrow-left", 12., Theme::accent())).child(t("所有文件的图")).on_click(self.on(act(Act::File(lk.file.unwrap_or(0))), cx)).into_any_element();
            // Of one file nothing was found in, there is nothing else to go back to.
            let mut rows: Vec<AnyElement> = (run.sources.len() > 1 || !run.figures.is_empty()).then(back).into_iter().collect();
            let first = all.iter().position(|row| matches!(row, Row::Page(_)));
            for (n, row) in all.into_iter().enumerate() {
                match row {
                    Row::Figure(id) => rows.extend(entry(id, self, cx).map(IntoElement::into_any_element)),
                    Row::Page(page) => {
                        if first == Some(n) { rows.push(div().flex().flex_none().items_center().when(wide, |d| d.w_full()).px(px(6.)).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(tf!("没取的页 {} · 勾上就当作图", "Pages not taken {} · tick to take", others)).into_any_element()) }
                        let Some(leaf) = lk.leaves.iter().find(|leaf| leaf.page == page) else { continue };
                        let chosen = lk.page == Some(page);
                        let waits = lk.wanted.iter().any(|want| matches!(want, Want::Page { source, page: one, .. } if Some(*source) == lk.file && *one == page));
                        let scale = (LIST_PICTURE.0 / leaf.w.max(1) as f32).min(LIST_PICTURE.1 / leaf.h.max(1) as f32);
                        rows.push(div().id(("picture-page", page)).flex().flex_col().flex_none().gap(px(3.)).p(px(5.)).rounded(px(8.)).border_1().border_dashed().border_color(if chosen { Theme::accent() } else { Theme::line_strong() }).when(chosen, |d| d.bg(Theme::accent_soft())).cursor_pointer().hover(|s| s.bg(if chosen { Theme::accent_soft() } else { Theme::hover() }))
                            .child(div().relative().flex().items_center().justify_center().w(px(LIST_PICTURE.0)).h(px(LIST_PICTURE.1)).rounded(px(4.)).overflow_hidden().bg(gpui::white())
                                .child(img(folder.join(&leaf.picture)).w(px(leaf.w as f32 * scale)).h(px(leaf.h as f32 * scale)))
                                .child(self.picture_tick(SharedString::from(format!("picture-page-tick-{page}")), Some(false), waits, t("把这一页当作图"), Act::Take(page), cx)))
                            .child(div().w(px(LIST_PICTURE.0)).truncate().text_size(text_px(12.)).line_height(text_px(17.)).text_color(if chosen { Theme::text() } else { Theme::text_secondary() }).child(tf!("第 {} 页", "Page {}", page)))
                            .on_click(self.on(act(Act::Page(page)), cx)).into_any_element());
                    }
                }
            }
            if !lk.leaves_error.is_empty() { rows.push(ui::error_line(&crate::i18n::reasons(&lk.leaves_error)).into_any_element()) }
            else if lk.leaves.len() < source.pages { rows.push(div().flex().flex_none().items_center().gap(px(6.)).px(px(6.)).text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(ui::spinner("picture-leaves", 11., Theme::accent())).child(tf!("画出各页 {} / {}", "Drawing the pages {} of {}", lk.leaves.len(), source.pages)).into_any_element()) }
            return place(div().id("picture-figures").flex().track_scroll(&lk.list).p(px(8.)).gap(px(8.)).children(rows));
        }
        let (with, without) = lk.listed();
        let open = lk.bare_listed();
        let mut rows: Vec<AnyElement> = with.iter().filter_map(|id| entry(*id, self, cx)).map(IntoElement::into_any_element).collect();
        if !without.is_empty() {
            // With no other to list there is nothing to fold them for.
            let line = fold_line("picture-bare", tf!("没有照片的图 {}", "No photographs {}", without.len()), open);
            rows.push(div().flex().flex_none().when(wide, |d| d.w_full()).py(px(4.)).child(if with.is_empty() { line.into_any_element() } else { line.on_click(self.on(act(Act::Bare), cx)).into_any_element() }).into_any_element());
            if open { rows.extend(without.iter().filter_map(|id| entry(*id, self, cx)).map(IntoElement::into_any_element)) }
        }
        place(div().id("picture-figures").flex().track_scroll(&lk.list).p(px(8.)).gap(px(8.)).children(rows))
    }

    /// The tick on a picture of the list; a turning mark while what it asks for is being done or waits to be.
    fn picture_tick(&self, id: SharedString, on: Option<bool>, waits: bool, says: &'static str, what: Act, cx: &mut Context<Self>) -> Stateful<Div> {
        let fixed = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).is_none_or(|lk| lk.fixed());
        let mark = if waits { div().size(text_px(15.)).flex().items_center().justify_center().rounded(px(4.)).bg(Theme::bg_body()).child(ui::spinner(SharedString::from(format!("{id}-waits")), 12., Theme::accent())) } else { tick(on) };
        // Larger than the box is drawn: the picture under it has a click of its own.
        div().id(id).absolute().top_0().left_0().p(px(4.)).child(mark).when(!fixed, |d| d.cursor_pointer().tooltip(ui::tip(says)).on_click(self.on_alone(Cmd::Audit(Do::Picture(what)), cx)))
    }

    /// A page no figure is of, as large as there is room for, and the way to take it.
    fn picture_leaf(&self, folder: &Path, page: usize, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div() };
        let Some(leaf) = lk.leaves.iter().find(|leaf| leaf.page == page) else { return div().flex_1() };
        let (wide, tall) = ((width - 32. - 2. * GROUND).max(80.), (height - TRAY_HEAD - 2. * GROUND - 20.).max(120.));
        let scale = (wide / leaf.w.max(1) as f32).min(tall / leaf.h.max(1) as f32).min(1.);
        let waits = lk.wanted.iter().any(|want| matches!(want, Want::Page { source, page: one, .. } if Some(*source) == lk.file && *one == page));
        let name = lk.file.and_then(|at| lk.run.sources.get(at)).map(|source| source.name.clone()).unwrap_or_default();
        let head = div().flex().flex_none().items_center().gap(px(8.)).h(px(TRAY_HEAD + 8.))
            .child(div().flex_none().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("第 {} 页", "Page {}", page)))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{name} · {}", t("这一页还没有取作图"))))
            .when(!lk.fixed() && !waits, |d| d.child(ui::secondary_button("picture-take", t("把这一页当作图")).h(text_px(28.)).text_size(text_px(12.5)).on_click(self.on(Cmd::Audit(Do::Picture(Act::Take(page))), cx))))
            .when(waits, |d| d.child(ui::spinner("picture-leaf-waits", 13., Theme::accent())));
        div().flex().flex_col().flex_1().min_w_0().min_h_0().child(div().id("picture-leaf").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(16.)).pb(px(10.)).child(head)
            .child(div().flex().flex_none().justify_center().w_full().py(px(GROUND)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).child(img(folder.join(&leaf.picture)).w(px(leaf.w as f32 * scale)).h(px(leaf.h as f32 * scale)))))
    }

    /// The figure on show with its panels framed: those compared with a full line and their number hung outside the
    /// corner, those left out with a thin broken line, and their number once they are pointed at, as it is of one whose number
    /// would cover another panel.
    fn picture_view(&self, folder: &Path, figure: &Figure, own: &[&pictures::Panel], scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div().id("picture-view") };
        let (run, comparing) = (&lk.run, lk.fixed());
        let (w, h) = (figure.w as f32 * scale, figure.h as f32 * scale);
        let places: Vec<[f32; 4]> = own.iter().map(|panel| boxed(panel.rect).map(|v| v * scale)).collect();
        let opened = lk.opened();
        // The one picked over the others: its units stand along its edge.
        let mut order: Vec<usize> = (0..own.len()).collect();
        order.sort_by_key(|nth| lk.picked == Some(own[*nth].id));
        let frames = order.into_iter().map(|nth| {
            let panel = own[nth];
            let (picked, lit) = (lk.picked == Some(panel.id), lk.hover == Some(panel.id) && lk.drag.is_none());
            // A panel being held is drawn where it is held, and the units cut by hand go with it.
            let rect = match lk.drag {
                Some(Drag::Hold(id, _, _, _, now)) if id == panel.id => now,
                Some(Drag::Hold(id, _, _, was, now)) if id == panel.of && panel.by_hand => carried(boxed(panel.rect), was, now),
                _ => boxed(panel.rect),
            };
            let colour = if picked { Theme::accent() } else if panel.left { if lit { Theme::text_secondary() } else { Theme::text_tertiary() } } else { Theme::success() };
            let grips = (picked && !comparing).then(|| handles::handles(rect, GRIP / scale).map(|handle| {
                let (hx, hy) = handles::handle_point(rect, handle);
                div().absolute().left(px((hx - rect[0]) * scale - HANDLE / 2. - 2.)).top(px((hy - rect[1]) * scale - HANDLE / 2. - 2.)).size(px(HANDLE)).rounded(px(2.)).bg(Theme::handle_fill()).border_1().border_color(Theme::handle_ring())
            }).collect::<Vec<_>>());
            // Of a strip some pixels high two lines of two would leave nothing to see.
            let thin = (rect[2] - rect[0]).min(rect[3] - rect[1]) * scale < THIN;
            // A unit is a line in its panel, until that is picked.
            let quiet = panel.of > 0 && opened != Some(panel.of);
            let line = if (panel.left || thin || panel.of > 0) && !picked && !lit { 1. } else { 2. };
            div().absolute().left(px(rect[0] * scale)).top(px(rect[1] * scale)).w(px((rect[2] - rect[0]) * scale)).h(px((rect[3] - rect[1]) * scale)).border_color(colour).map(|d| if line > 1. { d.border_2() } else { d.border_1() }).when(panel.left, |d| d.border_dashed()).when(lit, |d| d.bg(colour.opacity(0.16)))
                .when(quiet, |d| d.opacity(0.6))
                .when(picked || lit || panel.of == 0 && !panel.left && !covers(&places, nth), |d| d.child(div().absolute().left(px(-line)).top(px(-15. - line)).h(px(15.)).px(px(4.)).rounded_t(px(4.)).bg(colour).whitespace_nowrap().text_size(px(10.)).line_height(px(15.)).text_color(Theme::on_accent()).child(run.nth(panel.id))))
                .children(grips.into_iter().flatten())
        });
        let drawing = match lk.drag {
            Some(Drag::Draw(from, to)) => Some(div().absolute().left(px(from.0.min(to.0) * scale)).top(px(from.1.min(to.1) * scale)).w(px((to.0 - from.0).abs() * scale)).h(px((to.1 - from.1).abs() * scale)).border_2().border_color(Theme::accent()).bg(Theme::selection())),
            _ => None,
        };
        let cursor = match (lk.drag, lk.over) {
            _ if comparing => CursorStyle::Arrow,
            (Some(Drag::Hold(_, grab, ..)), _) | (None, Some(grab)) => crate::pdf::grab_cursor(grab),
            _ => CursorStyle::Crosshair,
        };
        let bounds = lk.bounds.clone();
        div().id("picture-view").relative().flex_none().w(px(w)).h(px(h)).bg(gpui::white()).cursor(cursor)
            .child(img(folder.join(&figure.picture)).w(px(w)).h(px(h)))
            // Where the picture is in the window, for the pointer: laid over the picture itself, not after it.
            .child(canvas(move |now, _, _| bounds.set(now), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .children(frames)
            .children(drawing)
            .when(comparing, |d| d.on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                cx.stop_propagation();
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
                let (origin, scale) = (lk.bounds.get().origin, lk.scale.get().max(1e-6));
                lk.picked = panel_under(&lk.run, lk.figure, (f32::from(event.position.x - origin.x) / scale, f32::from(event.position.y - origin.y) / scale), lk.opened());
                cx.notify();
            })))
            .when(!comparing, |d| d
                .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    this.picture_press(event, cx)
                }))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.picture_move(event, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.picture_release(cx)))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| !*on && (lk.hover.is_some() || lk.over.is_some())) else { return };
                    (lk.hover, lk.over) = (None, None);
                    cx.notify();
                })))
    }

    /// How many rows and columns the panel picked is cut into, with one fewer and one more of each.
    fn picture_part(&self, lk: &Looking, panel: &pictures::Panel, cx: &mut Context<Self>) -> Div {
        let (rows, columns) = lk.run.parted(if panel.of > 0 { panel.of } else { panel.id });
        let step = |id: &'static str, now: usize, words: String, tip: &'static str, keys: [&str; 2], (down, across): (isize, isize), cx: &mut Context<Self>| {
            let tip = format!("{}{}", t(tip), tf!("（{} / {}）", " ({} / {})", crate::shortcuts::pretty(keys[0]), crate::shortcuts::pretty(keys[1])));
            let mut button = |way: &str, icon: &str, on: bool, by: isize| ui::icon_action(SharedString::from(format!("{id}-{way}")), icon, if on { Theme::text_secondary() } else { Theme::line_strong() }, tip.clone()).when(on, |d| d.on_click(self.on(Cmd::Audit(Do::Picture(Act::Part(down * by, across * by))), cx)));
            div().flex().flex_none().items_center().child(button("fewer", "minus", now > 1, -1)).child(div().min_w(text_px(34.)).flex().justify_center().whitespace_nowrap().text_color(Theme::text_secondary()).child(words)).child(button("more", "plus", true, 1))
        };
        div().flex().flex_none().items_center().gap(px(6.))
            .child(step("picture-rows", rows, tf!("{rows} 行", "{rows} rows"), "把这个框均匀切成几行", ["alt-up", "alt-down"], (1, 0), cx))
            .child(step("picture-columns", columns, tf!("{columns} 列", "{columns} cols"), "把这个框均匀切成几列", ["alt-left", "alt-right"], (0, 1), cx))
    }

    /// The tray under the figure: every panel of it as a small picture with its tick, and why one was left out at first
    /// under it; with the ticks of all of them at its head, and what is done with the one picked.
    fn picture_tray(&self, folder: &Path, figure: &Figure, own: &[&pictures::Panel], picked: Option<usize>, tall: f32, cx: &mut Context<Self>) -> Div {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div() };
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let comparing = lk.fixed();
        let on = own.iter().filter(|panel| !panel.left).count();
        let quiet = |id: &'static str, words: &'static str, what: Act, this: &Self, cx: &mut Context<Self>| ui::ghost_button(id, None, Some(t(words).into())).h(text_px(26.)).text_size(text_px(12.)).on_click(this.on(act(what), cx));
        let head = div().flex().flex_none().items_center().gap(px(6.)).h(px(TRAY_HEAD)).text_size(text_px(12.)).text_color(Theme::text_secondary())
            .child(div().flex_none().child(t("这张图的子图")))
            .when(!own.is_empty(), |d| d.child(div().flex_none().text_color(Theme::text_tertiary()).child(tf!("{} / {} 参与", "{} of {} compared", on, own.len()))))
            .children(picked.filter(|_| !comparing).map(|nth| div().flex().flex_none().items_center().gap(px(2.)).ml(px(8.)).pl(px(10.)).border_l_1().border_color(Theme::line()).text_color(Theme::accent())
                .child(div().id("picture-picked").child(tf!("选中了 {}", "{} picked", lk.run.nth(own[nth].id))).tooltip(ui::tip(tf!("拖动或用方向键微调位置，按住 Shift 一次挪得多些\n框得对但用不上：{} 取消勾选", "Drag it, or move it a little with the arrow keys; hold Shift to go further\nFramed well but not needed: {} unticks it", crate::shortcuts::pretty("backspace")))))
                .child(ui::icon_action("picture-remove", "bin", Theme::text_secondary(), tf!("框错了：删掉这个框（{}）", "Framed wrongly: remove this frame ({})", remove_keys())).on_click(self.on(act(Act::Remove(own[nth].id)), cx)))
                .child(div().flex_none().w(px(1.)).h(text_px(14.)).mx(px(6.)).bg(Theme::line()))
                .child(self.picture_part(lk, own[nth], cx))))
            .child(div().flex_1())
            .when(!comparing && !own.is_empty(), |d| d.child(quiet("picture-all", "都参与", Act::LeaveAll(false), self, cx)).child(quiet("picture-none", "都不参与", Act::LeaveAll(true), self, cx)));
        if own.is_empty() { return div().flex().flex_col().flex_none().child(head).child(div().h(px(tall)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("这张图没有找到照片：在图上拖一下，框出要比对的子图。"))) }
        let thumbs = own.iter().map(|panel| {
            let (id, left, number) = (panel.id, panel.left, lk.run.nth(panel.id));
            let (picked, lit) = (lk.picked == Some(id), lk.hover == Some(id));
            let colour = if picked || lit { Theme::accent() } else if left { Theme::line_strong() } else { Theme::success() };
            let why = if left { if panel.why.is_empty() { t("不参与") } else { why_words(&panel.why, true) } } else { "" };
            let tip = match (left, panel.why.is_empty()) {
                (true, false) => tf!("子图 {}：{}", "Panel {}: {}", number, why_words(&panel.why, false)),
                _ => tf!("子图 {}", "Panel {}", number),
            };
            let picture = panel_picture(folder, figure, panel.rect, (THUMB.0 - 4., THUMB.1 - 4.), 4., vec![]);
            div().id(("picture-thumb", id)).flex().flex_col().flex_none().gap(px(4.)).w(px(THUMB.0)).cursor_pointer().tooltip(ui::tip(tip))
                .child(div().relative().flex().items_center().justify_center().w(px(THUMB.0)).h(px(THUMB.1)).rounded(px(6.)).overflow_hidden().border_2().border_color(colour).when(left, |d| d.border_dashed()).when(lit || picked, |d| d.bg(Theme::accent_soft()))
                    .child(div().when(left, |d| d.opacity(0.4)).child(picture))
                    .child(div().id(("picture-thumb-tick", id)).absolute().top(px(3.)).left(px(3.)).child(tick(Some(!left))).when(!comparing, |d| d.on_click(self.on_alone(act(Act::Leave(id, !left)), cx)))))
                .child(div().h(px(THUMB_WORDS)).truncate().text_size(px(11.)).line_height(px(THUMB_WORDS)).text_color(if left { Theme::text_tertiary() } else { Theme::text_secondary() }).child(if left { SharedString::from(why) } else { SharedString::from(number) }))
                .on_hover(cx.listener(move |this, on: &bool, window, cx| this.run_picture(Act::Hover(id, *on), window, cx)))
                // While they are compared a panel is picked for those most like it.
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.run(Cmd::Audit(Do::Picture(if event.click_count() == 2 && !comparing { Act::Zoom(Zoom::Panel(id)) } else { Act::Pick(id) })), window, cx)))
        });
        div().flex().flex_col().flex_none().child(head)
            .child(div().id("picture-tray").flex().flex_wrap().content_start().gap(px(THUMB_GAP)).h(px(tall)).overflow_y_scroll().track_scroll(&lk.tray).when(comparing, |d| d.opacity(0.55)).children(thumbs))
    }

    /// What comparing found: that these are leads, the kinds there are, and each lead, the one gone to open and the
    /// others a line; those struck out folded at the end. Beside it, where there is room (`parts`), the figures the open one
    /// is on and its panels (`audit_where.rs`).
    fn picture_leads(&self, width: f32, height: f32, parts: Option<Parts>, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(lk) = lib.picturing.as_ref() else { return div() };
        let (run, leads, early) = (&lk.run, lk.leads(), !lk.numbered());
        let folder = lib.store.check_folder(&run.id);
        let read = parts.map_or((width - 64.).clamp(120., READ_W), |parts| parts.list - LIST_PAD.0 - LIST_PAD.1);
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let mut rows: Vec<AnyElement> = vec![];
        // That these are no conclusions, always; what was compared and what was not, under a fold.
        let (panels, pairs) = run.pairs();
        let compared = if run.untraced > 0 { tf!("比对了 {} 个子图、{} 对；{} 个没有查痕迹", "{} panels, {} pairs compared; {} not read for traces", panels, pairs, run.untraced) } else { tf!("比对了 {} 个子图、{} 对", "{} panels, {} pairs compared", panels, pairs) };
        // Stopped, how much of them stands at the foot, beside the way on.
        let compared = if run.stopped.is_some() { t("只比了一部分").to_string() } else { compared };
        rows.push(div().flex().flex_col().gap(px(4.))
            .child(div().flex().flex_wrap().items_start().gap_x(px(12.)).gap_y(px(2.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary())
                .child(div().max_w(px(read)).child(t(DISCLAIMER)))
                .when(early, |d| d.child(div().max_w(px(read)).child(t("还在比：找到的先列在这里，比完再编号、排序"))))
                .when(!early, |d| d.child(fold_line("picture-about", compared, lk.about).on_click(self.on(act(Act::About), cx)))))
            .when(lk.about && !early, |d| d
                .child(quiet(t("放大的插图、同一样品有意重复展示、通道与合成图、已声明的拼接都会留下同样的痕迹。").into()))
                .children(run.checks.iter().enumerate().map(|(n, check)| self.selectable(format!("picture-check-{n}"), check.clone(), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())))
                .child(quiet(t(pictures::NOT_DONE).into())))
            .into_any_element());
        // The kinds, with how many of each.
        let of = |group: Option<Group>| leads.iter().filter(|lead| !lead.cut && group.is_none_or(|group| group == Group::of(&lead.kind))).count();
        let kind = |n: usize, name: &'static str, group: Option<Group>, this: &Self, cx: &mut Context<Self>| {
            let (count, chosen) = (of(group), lk.group == group);
            div().id(("picture-kind", n)).flex().flex_none().items_center().gap(px(5.)).h(text_px(26.)).px(px(10.)).rounded(px(7.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).when(chosen, |d| d.bg(Theme::accent_soft())).text_size(text_px(12.)).text_color(if chosen { Theme::accent() } else if count == 0 { Theme::text_tertiary() } else { Theme::text_secondary() }).when(count == 0 && !chosen, |d| d.opacity(0.6))
                .child(t(name)).child(count.to_string())
                .when(count > 0 || chosen, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(this.on(act(Act::Show(group)), cx)))
        };
        let kinds: Vec<Stateful<Div>> = std::iter::once((None, "全部")).chain(Group::ALL.map(|(group, name)| (Some(group), name))).enumerate().filter(|(_, (group, _))| *group != Some(Group::Own) || of(*group) > 0 || lk.group == *group).map(|(n, (group, name))| kind(n, name, group, self, cx)).collect();
        rows.push(if leads.is_empty() { div().py(px(14.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(if run.stopped.is_some() { t("比过的部分里没有找到重复或修改痕迹，其余的还没有看。") } else { t("没有找到重复或修改痕迹。没有找到不等于图片没有问题。") }).into_any_element() } else { div().flex().flex_wrap().items_center().gap(px(6.)).py(px(4.)).children(kinds).into_any_element() });
        // The panel whose leads these are, and the way back to all of them.
        if let Some(panel) = lk.asked() {
            let words = tn!("{} 的 {n} 条线索", "{n} about {}", lk.shown().len(), "lead", { let (figure, nth, _) = panel_name(run, panel); format!("{figure} · {}", nth_words(&nth)) });
            rows.push(div().flex().pb(px(4.)).child(div().id("picture-asked").flex().items_center().gap(px(6.)).max_w(px(read)).h(text_px(26.)).pl(px(10.)).pr(px(7.)).rounded(px(7.)).bg(Theme::accent_soft()).cursor_pointer().hover(|s| s.bg(Theme::hover())).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(tf!("看全部线索 {}", "All leads again {}", crate::shortcuts::pretty("escape"))))
                .child(div().min_w_0().truncate().child(SharedString::from(ui::one_line(&words)))).child(ui::icon("x", 12., Theme::accent())).on_click(self.on(act(Act::Of(None)), cx))).into_any_element());
        }
        let asked = lk.asked();
        // A lead out of view is an empty block as high as it was when it was last drawn: what its height comes of is its print.
        lk.rows.frame();
        let look = crate::rows::look();
        let row = |lead: &Lead, cx: &mut Context<Self>| {
            let open = lk.current == Some(lead.id) && !lead.cut;
            let print = crate::memo::key((look, read.to_bits(), height.to_bits(), parts.is_some(), open, lk.basis));
            lk.rows.row(&lk.scroll, crate::memo::key((lead.id, lead.cut)), print, open, None, || self.picture_lead(run, &folder, lead, read, height, parts, cx))
        };
        for lead in leads.iter().filter(|lead| lk.lists(lead, asked)) { rows.push(row(lead, cx)) }
        let struck: Vec<&Lead> = leads.iter().filter(|lead| lead.cut).collect();
        if !struck.is_empty() {
            rows.push(div().flex().pt(px(8.)).child(fold_line("picture-struck", tf!("已划掉 {}", "Struck out {}", struck.len()), lk.struck).on_click(self.on(act(Act::Struck), cx))).into_any_element());
            if lk.struck { for lead in struck { rows.push(row(lead, cx)) } }
        }
        let list = div().id("picture-leads").min_h_0().overflow_y_scroll().track_scroll(&lk.scroll).py(px(12.)).flex().flex_col().gap(px(if parts.is_some() { 0. } else { 4. }));
        let rows = rows.into_iter().map(|row| div().flex().flex_none().justify_center().child(div().flex().flex_col().flex_none().w(px(read)).child(row)));
        match parts {
            None => div().flex().flex_col().flex_1().min_h_0().child(list.flex_1().px(px(20.)).children(rows)),
            Some(parts) => div().flex().flex_1().min_h_0()
                .child(list.flex_none().w(px(parts.list)).h_full().pl(px(LIST_PAD.0)).pr(px(LIST_PAD.1)).children(rows))
                .child(self.picture_where(&folder, parts, cx)),
        }
    }

    /// One lead: its number and what was found in plain words; open, the panels as large as the column has room for, each
    /// under its name, with the places that agree outlined, and the numbers under a fold. Not open, a line. Where its figure
    /// stands beside the list (`parts`), the panels do too, and what it found is said of them there; the line has where it is.
    fn picture_lead(&self, run: &Picturing, folder: &Path, lead: &Lead, read: f32, height: f32, parts: Option<Parts>, cx: &mut Context<Self>) -> AnyElement {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div().into_any_element() };
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let id = lead.id;
        let open = lk.current == Some(id) && !lead.cut;
        let (found, more) = conclusion(lead, parts.is_some_and(|parts| parts.aside));
        let beside = parts.is_some();
        let names = pair_words(run, lead.first, lead.second);
        let fresh = !lead.cut && !lead.seen;
        // Found so far, it has no number to be spoken of by: neither said here nor handed to the conversation.
        let early = !lk.numbered();
        let head = div().id(("picture-lead", id)).flex().items_center().gap(px(8.)).min_h(text_px(28.)).when(!lead.cut, |d| d.cursor_pointer().on_click(self.on(act(Act::Open(id)), cx)))
            .child(div().flex_none().w(text_px(34.)).h(text_px(22.)).flex().items_center().justify_center().rounded(px(5.)).bg(if fresh { Theme::note() } else { Theme::bg_sunken() }).text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(if fresh { Theme::warning() } else if lead.cut { Theme::text_tertiary() } else { Theme::text_secondary() }).child(if early { "…".to_string() } else { format!("I{id}") }))
            .child(div().map(|d| if beside && !open { d.min_w_0().truncate() } else { d.flex_none() }).text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else { Theme::text() }).when(lead.cut, |d| d.line_through()).child(found))
            // Beside its figure the line has where it is, for which what was found gives way; not in the open one, whose panels are
            // named beside it.
            .when(beside && several(run), |d| d.tooltip(ui::tip(if lead.first == lead.second { panel_words(run, lead.first) } else { format!("{}\n{}", panel_words(run, lead.first), panel_words(run, lead.second)) })))
            .when(beside, |d| d.child(div().flex().map(|d| if open { d.min_w_0() } else { d.flex_none().max_w(px(read * LINE_SHARE)) }).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(pair_line(run, lead.first, lead.second, read * LINE_SHARE))).child(div().flex_1()))
            .when(!beside, |d| d.child(div().flex_1().min_w_0().truncate().text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(more.join(" · "))))
            .when(!open && !beside, |d| d.child(div().flex_none().max_w(relative(0.45)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&names)))))
            .when(open && !beside, |d| d.child(self.lead_tools(&lk.compared, lead, cx)))
            .when(open && !early, |d| d.child(ui::icon_action(("picture-lead-hand", id), "quote", Theme::text_tertiary(), t("把这条线索交给对话")).on_click(self.on_alone(act(Act::Hand(Some(id))), cx))))
            .child(ui::icon_action(("picture-lead-cut", id), if lead.cut { "undo-2" } else { "x" }, Theme::text_tertiary(), if lead.cut { t("恢复这条线索").to_string() } else { t("划掉（X）：核对过了，或者不必看；交给对话或复制时不带它").to_string() }).on_click(self.on_alone(act(Act::Cut(id, !lead.cut)), cx)));
        // The line in the margin marks the one gone to: nothing in the card moves when it comes or goes.
        let card = div().relative().flex().flex_col().gap(px(8.)).py(px(7.)).border_b_1().border_color(Theme::line()).when(open, |d| d.child(current_mark())).child(head);
        if !open { return card.into_any_element() }
        // The panels: one, or two side by side over the whole width, no taller than leaves the card in the view. A group's
        // small pictures are under them, in as many rows as they take.
        let pictures = || {
            let n = if lead.first == lead.second { 1. } else { 2. };
            let each = (read - (n - 1.) * 12.) / n - 18.;
            let also = lead.also.len().min(MOST_ALSO);
            let across = ((read + THUMB_GAP) / (THUMB.0 + THUMB_GAP)).floor().max(1.) as usize;
            let tall = (height - 200. - also.div_ceil(across) as f32 * (THUMB.1 + THUMB_GAP)).clamp(180., 520.);
            let (ids, parts): (Vec<usize>, Vec<Shown>) = shown_of(run, lead).into_iter().unzip();
            let pictures: Vec<Div> = self.lead_pictures(&lk.compared, folder, lead, parts, (each, tall), false, cx).into_iter().zip(ids).enumerate().map(|(nth, (picture, id))| {
                div().flex().flex_col().flex_1().min_w_0().gap(px(6.)).p(px(8.)).rounded(px(8.)).border_1().border_color(Theme::line()).child(picture)
                    .child(self.selectable(format!("picture-lead-panel-{}-{nth}", lead.id), panel_words(run, id), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()))
            }).collect();
            // The other panels of a group, small. Without its width in pixels the row is measured with each on a line of its
            // own, and the card is as much too tall.
            let others = (!lead.also.is_empty()).then(|| div().flex().flex_wrap().w(px(read)).gap(px(THUMB_GAP)).children(lead.also.iter().take(MOST_ALSO).filter_map(|id| {
                let panel = run.panel(*id)?;
                Some(div().id(("picture-also", *id)).flex().flex_none().items_center().justify_center().w(px(THUMB.0)).h(px(THUMB.1)).rounded(px(6.)).overflow_hidden().border_1().border_color(Theme::line()).tooltip(ui::tip(panel_words(run, *id))).child(panel_picture(folder, run.figure(panel.figure)?, panel.rect, (THUMB.0 - 2., THUMB.1 - 2.), 4., vec![])))
            })));
            div().flex().flex_col().gap(px(8.)).child(div().flex().gap(px(12.)).children(pictures)).children(others)
        };
        let pictures = (!beside).then(pictures);
        // What there is to add then stands under it.
        let more = (beside && !more.is_empty()).then(|| div().w(px(read)).text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary()).child(more.join(" · ")));
        // What a trace or a group is says more than its numbers; of two places that agree the numbers are all there is to add:
        // the rest of the record's sentence is in the head already.
        let says = lead.found.is_none() || lead.kind == "alike" || lead.is_own();
        let numbers = lead.found.as_ref().map(|found| if found.strip { tf!("整条对齐后相关 {:.3}", "Laid on each other whole, they agree to {:.3}", found.pixel) } else { tf!("{} 对特征点一致 · 像素相关 {:.2} · 噪点相关 {:.2}", "{} pairs of points agree · pixels {:.2} · grain {:.2}", found.inliers, found.pixel, found.noise) });
        // A group's panels are shown, so that its words need not name them.
        let detail = if lead.is_own() { t("你对照着看过后记下的，不是比对认定的。").to_string() } else if lead.kind == "alike" { t("同一张底图换了着色或标注（一张细胞图上逐个基因着色）时会这样；框出的是其中最像的一对。").to_string() } else { lead.detail.clone() };
        let detail = says.then(|| self.selectable(format!("picture-lead-detail-{id}"), detail, cx).text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary()));
        let basis = numbers.map(|numbers| div().flex().flex_col().gap(px(3.)).child(div().flex().child(fold_line(("picture-lead-basis", id), t("依据").into(), lk.basis).on_click(self.on(act(Act::Basis), cx)))).when(lk.basis, |d| d.child(quiet(numbers).pl(px(15.)))));
        card.children(pictures).children(more).children(detail).children(basis).pb(px(if beside { 9. } else { 12. })).into_any_element()
    }
}

fn quiet(words: String) -> Div {
    div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words)
}

/// Whether a file that gave nothing is worth reading again: it is still there, and it was not that it holds no figure.
fn read_again(source: &Source) -> bool {
    !source.error.is_empty() && source.error != pictured::NO_FIGURE && Path::new(&source.from).is_file()
}

/// Whether a file nothing was found in has pages to look at and take from.
fn has_pages(source: &Source) -> bool {
    (source.error.is_empty() || source.error == pictured::NO_FIGURE) && pictured::is_pdf(Path::new(&source.from)) && Path::new(&source.from).is_file()
}

/// What the pictures of a file's pages are named by: the file, and when it was last written.
fn leaf_tag(path: &Path) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (path, std::fs::metadata(path).ok().and_then(|about| about.modified().ok())).hash(&mut hash);
    format!("{:016x}", hash.finish())
}

/// A number no earlier one is like, for the names of files.
fn since_epoch() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis())
}

#[cfg(test)]
mod tests {
    use super::{about, carried, conclusion, how_long, pair_words, panel_under, panel_words, progress_words, Busy, Far, Group, Leaf, Looking, Pace, Row};
    use crate::context::Nav;
    use std::time::{Duration, Instant};
    use wisp_core::audit::pictures::{Compared, Figure, Lead, Picturing, Progress, Proposed, Source, Stage, Steps};
    use wisp_core::audit::reuse::Match;

    fn looking() -> Looking {
        let mut run = Picturing::new("paper", vec![]);
        let panel = |left: bool| Proposed { rect: [0, 0, 90, 90], left, why: "", units: vec![] };
        let figure = |page: usize| Figure { page, label: format!("Figure {page}"), ..Default::default() };
        run.found(vec![Source { name: "paper.pdf".into(), ..Default::default() }], vec![(figure(1), vec![]), (figure(2), vec![panel(true)]), (figure(3), vec![panel(false), panel(false)])]);
        Looking::new(run)
    }

    #[test]
    fn the_figures_to_settle_come_first_and_a_tick_moves_none() {
        let mut lk = looking();
        let ids: Vec<usize> = lk.run.figures.iter().map(|figure| figure.id).collect();
        assert_eq!((lk.order.clone(), lk.figure), (vec![ids[2], ids[1], ids[0]], ids[2]));
        assert_eq!((lk.listed(), lk.bare_listed()), ((vec![ids[2], ids[1]], vec![ids[0]]), false));
        lk.run.leave_figure(ids[2], true);
        assert_eq!(lk.listed().0, vec![ids[2], ids[1]]);
        // One framed by hand is listed with the others; while one without is on show, those are.
        lk.figure = ids[0];
        assert!(lk.bare_listed());
        lk.run.draw(ids[0], [0, 0, 50, 50], "");
        assert_eq!((lk.listed().0.len(), lk.bare_listed()), (3, false));
        assert_eq!((Looking::new(Picturing::default()).figure, Looking::new(Picturing::default()).bare_listed()), (0, true));
    }

    #[test]
    fn a_file_shown_alone_lists_its_pages_and_one_taken_is_a_figure_in_its_place() {
        let mut lk = looking();
        let leaf = |page: usize| Leaf { page, w: 10, h: 10, ..Default::default() };
        let (bare, mixed, full) = (lk.run.figures[0].id, lk.run.figures[1].id, lk.run.figures[2].id);
        assert!(lk.rows().is_empty());
        (lk.file, lk.leaves) = (Some(0), (1..=5).map(leaf).collect());
        // Its figures as they are listed, then the pages no figure is of.
        assert_eq!(lk.rows(), vec![Row::Figure(full), Row::Figure(mixed), Row::Figure(bare), Row::Page(4), Row::Page(5)]);
        lk.show(Row::Page(5));
        let panel = || vec![Proposed { rect: [0, 0, 9, 9], left: false, why: "", units: vec![] }];
        // Taken, it is listed last of the figures and shown where its page was.
        lk.took(0, 5, false, Figure { page: 5, whole: true, ..Default::default() }, panel());
        let taken = lk.figure;
        assert_eq!((lk.page, lk.rows()), (None, vec![Row::Figure(full), Row::Figure(mixed), Row::Figure(bare), Row::Figure(taken), Row::Page(4)]));
        // The page in the place of the figure found on it.
        lk.show(Row::Figure(full));
        lk.took(0, 3, true, Figure { page: 3, whole: true, ..Default::default() }, panel());
        assert!(lk.run.figure(full).is_none() && lk.order[0] == lk.figure && lk.figure != full);
        assert_eq!(lk.run.figure_name(lk.figure), "Figure 3");
        // Every file again: something is still on show.
        lk.show(Row::Page(4));
        lk.all_files();
        assert!(lk.page.is_none() && lk.file.is_none() && lk.run.figure(lk.figure).is_some());
    }

    #[test]
    fn every_change_is_a_step_back_and_on_again() {
        let mut lk = looking();
        let (before, order, full) = (lk.run.clone(), lk.order.clone(), lk.run.figures[2].id);
        let own: Vec<usize> = lk.run.panels_of(full).map(|panel| panel.id).collect();
        // A tick, a frame drawn, moved, and panels and then the figure removed: the next of the list is on show.
        lk.step(|lk| lk.run.leave(own[0], true));
        lk.picked = lk.step(|lk| lk.run.draw(full, [1, 1, 50, 50], ""));
        let drawn = lk.picked.unwrap();
        lk.step(|lk| lk.run.reshape(drawn, [5, 5, 60, 60]));
        lk.step(|lk| lk.remove_panel(drawn));
        assert_eq!(lk.picked, Some(own[1]));
        lk.step(|lk| lk.remove_figure(full));
        let after = lk.run.clone();
        assert_eq!((lk.run.figures.len(), lk.figure, lk.order.contains(&full), lk.undone.0.len()), (2, before.figures[1].id, false, 5));
        // What changes nothing is no step.
        lk.step(|lk| lk.run.remove(999));
        assert_eq!(lk.undone.0.len(), 5);
        assert!(lk.walk(true) && lk.figure == full && lk.order == order);
        assert!(lk.walk(true) && lk.run.panel(drawn).is_some_and(|panel| panel.rect == [5, 5, 60, 60]) && lk.picked == Some(drawn));
        for _ in 0..3 { assert!(lk.walk(true)) }
        assert!(!lk.walk(true) && lk.run.figures == before.figures && lk.run.panels == before.panels);
        // And on again to the end; a change made on the way leaves nothing to go on to.
        for _ in 0..5 { assert!(lk.walk(false)) }
        assert!(!lk.walk(false) && lk.run.figures == after.figures && lk.run.panels == after.panels);
        lk.walk(true);
        lk.step(|lk| lk.run.leave(own[1], true));
        assert!(!lk.walk(false));
        // The leads a change took away are back with it.
        lk.run.finish(Compared { leads: vec![Lead { id: 1, kind: "reuse".into(), ..Default::default() }], checks: vec!["one".into()], ..Default::default() });
        lk.run.choose_again();
        lk.step(|lk| lk.run.leave(own[0], false));
        assert!(lk.run.leads.is_empty() && lk.walk(true) && lk.run.leads.len() == 1 && lk.run.settled());
    }

    #[test]
    fn a_panel_is_cut_step_by_step_in_one_step_of_undo() {
        let mut lk = looking();
        for figure in lk.run.figures.iter_mut() { (figure.w, figure.h) = (800, 400) }
        let (id, start) = (lk.run.panels_of(lk.figure).next().unwrap().id, Instant::now());
        let after = |ms: u64| start + Duration::from_millis(ms);
        lk.run.reshape(id, [100, 100, 400, 310]);
        let (all, before) = (lk.run.panels.len(), lk.run.operations.len());
        // Nothing is picked: there is nothing to cut.
        assert!(!lk.part((1, 0), start));
        lk.picked = Some(id);
        for n in 0..6 { assert!(lk.part((1, 0), after(n * 200))) }
        assert!(lk.part((0, 1), after(1300)) && lk.part((0, 1), after(1500)));
        assert_eq!((lk.run.parted(id), lk.run.units(id).count(), lk.picked), ((7, 3), 21, Some(id)));
        // One entry for each unit there came to be, and none of those on the way.
        let said: Vec<(&str, usize)> = lk.run.operations[before..].iter().map(|one| (one.what.as_str(), one.of)).collect();
        assert_eq!(said, vec![("cut", id); 21]);
        // A unit picked: the cut is of its panel, which is picked again. No fewer than one, and no slivers.
        let unit = lk.run.units(id).nth(4).unwrap().id;
        lk.picked = Some(unit);
        assert!(lk.part((0, -1), after(9000)) && lk.picked == Some(id) && lk.run.parted(id) == (7, 2));
        assert!(!lk.part((20, 0), after(9100)) && lk.run.parted(id) == (7, 2));
        assert!(lk.walk(true) && lk.run.parted(id) == (7, 3) && lk.walk(true) && lk.run.panels.len() == all && lk.run.panel(unit).is_none());
        assert!(lk.walk(false) && lk.run.parted(id) == (7, 3));
        // Into one of each again, it is as it was.
        for n in 0..8 { lk.part((-1, if n < 2 { -1 } else { 0 }), after(20_000 + n)); }
        assert_eq!((lk.run.parted(id), lk.run.panels.len()), ((1, 1), all));
    }

    #[test]
    fn a_panel_with_units_is_gone_into_as_a_group_is() {
        let mut lk = looking();
        for figure in lk.run.figures.iter_mut() { (figure.w, figure.h) = (800, 400) }
        let (figure, id) = (lk.figure, lk.run.panels_of(lk.figure).next().unwrap().id);
        lk.run.reshape(id, [100, 100, 400, 300]);
        for panel in lk.run.panels.iter_mut().filter(|panel| panel.figure == figure && panel.id != id) { panel.rect = [600, 0, 700, 50] }
        assert!(lk.run.part(id, 2, 1));
        let units: Vec<usize> = lk.run.units(id).map(|unit| unit.id).collect();
        let under = |lk: &Looking, y: f32| panel_under(&lk.run, figure, (200., y), lk.opened());
        assert_eq!(under(&lk, 150.), Some(id));
        lk.picked = Some(id);
        assert_eq!((under(&lk, 150.), under(&lk, 250.)), (Some(units[0]), Some(units[1])));
        lk.picked = Some(units[0]);
        assert_eq!((under(&lk, 150.), under(&lk, 250.)), (Some(units[0]), Some(units[1])));
        // A unit removed, the next of them is picked; the panel removed, the next panel, and no unit is left.
        lk.remove_panel(units[0]);
        assert_eq!(lk.picked, Some(units[1]));
        lk.picked = Some(id);
        lk.remove_panel(id);
        assert!(lk.run.panel(units[1]).is_none() && lk.picked.is_none_or(|next| lk.run.panel(next).is_some_and(|panel| panel.of == 0)));
        // Held, the cut is drawn where the frame is.
        assert_eq!(carried([100., 200., 400., 300.], [100., 100., 400., 300.], [110., 100., 410., 200.]), [110., 150., 410., 200.]);
    }

    #[test]
    fn the_arrows_move_the_panel_picked() {
        let mut lk = looking();
        for figure in lk.run.figures.iter_mut() { (figure.w, figure.h) = (800, 400) }
        lk.ground.room.set((436., 236.));
        lk.ground.fits.set(0.5);
        lk.scale.set(0.5);
        let (id, start) = (lk.run.panels_of(lk.figure).next().unwrap().id, Instant::now());
        let at = |lk: &Looking| lk.run.panel(id).unwrap().rect;
        let after = |ms: u64| start + Duration::from_millis(ms);
        // None picked, or at the figure's edge: nothing moves, and it is no step.
        assert!(!lk.nudge(Nav::Right, start));
        lk.picked = Some(id);
        assert!(!lk.nudge(Nav::Left, start) && !lk.nudge(Nav::MarkUp, start) && !lk.nudge(Nav::First, start) && lk.undone.0.is_empty());
        // What is just seen at half its size is two of the figure's pixels, with Shift ten times that; the size stays.
        assert!(lk.nudge(Nav::Right, start) && at(&lk) == [2, 0, 92, 90]);
        assert!(lk.nudge(Nav::MarkDown, after(300)) && at(&lk) == [2, 20, 92, 110]);
        // Made larger, it is one.
        lk.scale.set(4.);
        assert!(lk.nudge(Nav::Up, after(600)) && at(&lk) == [2, 19, 92, 109]);
        assert_eq!(lk.undone.0.len(), 1);
        // After a rest it is a step of its own; each goes back whole, and the press after is a new one.
        assert!(lk.nudge(Nav::Left, after(5000)) && at(&lk) == [1, 19, 91, 109]);
        assert!(lk.walk(true) && at(&lk) == [2, 19, 92, 109] && lk.picked == Some(id));
        assert!(lk.nudge(Nav::MarkRight, after(5100)) && at(&lk) == [12, 19, 102, 109] && !lk.walk(false));
        assert!(lk.walk(true) && lk.walk(true) && at(&lk) == [0, 0, 90, 90] && !lk.walk(true));
        // Not further than the figure goes, and not while it is compared.
        for n in 0..30 { lk.nudge(Nav::MarkRight, after(6000 + n)); lk.nudge(Nav::MarkDown, after(6000 + n)); }
        lk.scale.set(0.5);
        for n in 0..30 { lk.nudge(Nav::MarkRight, after(6100 + n)); lk.nudge(Nav::MarkDown, after(6100 + n)); }
        assert_eq!(at(&lk), [710, 310, 800, 400]);
        lk.busy = Some(Busy::Comparing(None));
        assert!(!lk.nudge(Nav::Left, after(7000)));
    }

    #[test]
    fn a_figure_made_larger_stays_in_its_room() {
        let mut lk = looking();
        let id = lk.figure;
        for figure in lk.run.figures.iter_mut() { (figure.w, figure.h) = (800, 400) }
        let size = (800., 400.);
        lk.ground.room.set((836., 636.));
        lk.ground.fits.set(1.);
        // It fits: in the middle, wherever it was.
        assert_eq!((lk.ground.corner(size), crate::audit_ground::placed((800., 400.), (836., 636.), (-99., 7.))), ((18., 118.), (18., 118.)));
        // Larger about a place, which stays under the pointer.
        lk.ground.zoom_to(size, 2., (418., 318.));
        assert_eq!((lk.ground.zoom, lk.ground.corner(size)), (2., (-382., -82.)));
        // Never past its edge, never smaller than it fits, never larger than the most.
        lk.ground.pan = (500., -5000.);
        assert_eq!(lk.ground.corner(size), (18., 636. - 800. - 18.));
        lk.ground.zoom_to(size, 0.2, (0., 0.));
        assert_eq!((lk.ground.zoom, lk.ground.corner(size)), (1., (18., 118.)));
        lk.ground.zoom_to(size, 99., (0., 0.));
        assert_eq!(lk.ground.zoom, crate::audit_ground::ZOOM_MOST);
        // A panel fills the room, in the middle of it.
        let panel = lk.run.draw(id, [100, 100, 300, 200], "").unwrap();
        lk.look_at(panel, true);
        let (scale, corner) = (lk.ground.zoom, lk.ground.corner(size));
        assert!((corner.0 + 200. * scale - 418.).abs() < 0.1 && (corner.1 + 150. * scale - 318.).abs() < 0.1 && (scale - (836. - 72.) / 200.).abs() < 0.01);
        // Another figure is shown as it fits.
        lk.show(Row::Figure(lk.order[1]));
        assert_eq!((lk.ground.zoom, lk.ground.pan), (1., (0., 0.)));
    }

    #[test]
    fn the_leads_are_gone_through_one_at_a_time() {
        let mut lk = looking();
        let lead = |id: usize, kind: &str| Lead { id, kind: kind.into(), first: 1, second: 1, ..Default::default() };
        lk.run.finish(Compared { leads: vec![lead(1, "reuse"), lead(2, "seam"), lead(3, "alike")], ..Default::default() });
        lk.current = lk.shown().first().copied();
        // The one gone to is being looked at; where the module is not on show nothing is.
        assert_eq!((lk.unseen(true), lk.unseen(false)), (2, 3));
        lk.go(Some(2));
        assert_eq!((lk.unseen(true), lk.unseen(false), lk.current), (1, 1, Some(2)));
        lk.group = Some(Group::Traces);
        assert_eq!(lk.shown(), vec![2]);
        assert_eq!((Group::of("smoothed"), Group::of("within")), (Group::Traces, Group::Within));
    }

    #[test]
    fn the_time_left_is_said_once_it_is_steady_and_only_goes_down() {
        let (mut pace, start) = (Pace::default(), Instant::now());
        let at = |seconds: f32| start + Duration::from_secs_f32(seconds);
        let (paged, compared) = (Progress::Paged(1, 79_800), Progress::Compared(9000, 79_800));
        assert_eq!((pace.left(Progress::Ready(1, 400), 0., start), pace.left(paged, 0., at(10.))), (None, None));
        // Eight hundred seconds' work, and two for the traces: not said at once, then thirteen minutes.
        assert_eq!((pace.left(paged, 3. / 800., at(13.)), pace.left(paged, 5. / 800., at(15.))), (None, Some(13)));
        // A little slower for a while, it stays; the minutes go down one by one, then less than one, then nothing.
        assert_eq!(pace.left(paged, 13. / 800., at(24.5)), Some(13));
        let mut steps: Vec<Option<usize>> = (15..798).map(|n| pace.left(compared, n as f64 / 800., at(10. + n as f32 + (n % 7) as f32 / 3.))).collect();
        steps.dedup();
        assert_eq!(steps, (0..14).rev().map(Some).chain([None]).collect::<Vec<_>>());
        // The traces between the pairs count for none of them, however long they take.
        let mut pace = Pace::default();
        assert_eq!((pace.left(paged, 0., start), pace.left(paged, 0.05, at(6.)), pace.left(Progress::Traced(1, 400), 0.05, at(90.)), pace.left(compared, 0.05, at(200.)), pace.left(compared, 0.06, at(201.2))), (None, Some(2), Some(2), Some(2), Some(2)));
        // A matter of seconds is not said at all; one that turns out much slower than it looked is said anew.
        let mut pace = Pace::default();
        assert!((0..=40).all(|n| pace.left(compared, n as f64 / 72., at(n as f32 / 4.)).is_none()));
        let mut pace = Pace::default();
        assert_eq!((pace.left(compared, 0., start), pace.left(compared, 0.05, at(6.)), pace.left(compared, 0.06, at(30.))), (None, Some(2), Some(8)));
    }

    #[test]
    fn what_was_found_so_far_is_looked_at_and_gives_its_place_to_the_end() {
        let mut lk = looking();
        let lead = |id: usize, kind: &str, first: usize, second: usize, also: Vec<usize>| Lead { id, kind: kind.into(), first, second, also, ..Default::default() };
        lk.run.stage = Stage::Comparing;
        // Nothing to look at yet; then there is, and the page is turned to by the person only.
        (lk.early_open, lk.current) = (false, None);
        assert!(!lk.meanwhile() && !lk.on_leads());
        lk.bring(vec![lead(1, "reuse", 1, 2, vec![]), lead(2, "reuse", 8, 9, vec![])]);
        assert!(lk.meanwhile() && !lk.on_leads() && lk.shown().is_empty() && lk.run.leads.is_empty());
        lk.early_open = true;
        lk.go(Some(1));
        // More of them: the one open stays, what was looked at and struck out does too.
        lk.go(Some(2));
        lk.strike(1, true);
        lk.bring(vec![lead(1, "reuse", 1, 2, vec![]), lead(2, "reuse", 8, 9, vec![]), lead(3, "within", 5, 5, vec![])]);
        assert_eq!((lk.shown(), lk.current, lk.early.iter().map(|lead| (lead.cut, lead.seen)).collect::<Vec<_>>()), (vec![2, 3], Some(2), vec![(true, true), (false, true), (false, false)]));
        // What was open turns out to be one of a group, which stands in its place, not looked at before.
        lk.bring(vec![lead(1, "reuse", 1, 2, vec![]), lead(2, "alike", 7, 8, vec![9, 10]), lead(3, "within", 5, 5, vec![])]);
        assert_eq!((lk.current, lk.early[1].seen), (Some(2), false));
        // Stopped, it is a result, on the page the person is on, with the way on; gone on with, they are there still.
        lk.finish(Compared { leads: vec![lead(1, "reuse", 1, 2, vec![]), lead(2, "alike", 7, 8, vec![9, 10])], checks: vec!["a part".into()], partial: Some((3, 6)), ..Default::default() });
        assert_eq!((lk.run.stage, lk.run.stopped, lk.current, lk.on_leads(), lk.early.len(), lk.shown()), (Stage::Done, Some((3, 6)), Some(2), true, 0, vec![2]));
        lk.begin(false);
        assert_eq!((lk.run.stage, lk.on_leads(), lk.current, lk.shown()), (Stage::Comparing, true, Some(2), vec![2]));
        lk.bring(vec![lead(1, "reuse", 1, 2, vec![]), lead(4, "within", 5, 5, vec![]), lead(7, "alike", 7, 8, vec![9, 10])]);
        assert_eq!((lk.current, lk.shown()), (Some(7), vec![4, 7]));
        lk.finish(Compared { leads: vec![lead(1, "within", 5, 5, vec![]), lead(2, "reuse", 1, 2, vec![]), lead(3, "alike", 7, 8, vec![9, 10])], checks: vec!["one".into()], ..Default::default() });
        assert_eq!((lk.run.stage, lk.current, lk.early_open, lk.early.len()), (Stage::Done, Some(3), false, 0));
        assert_eq!(lk.run.leads.iter().map(|lead| (lead.cut, lead.seen)).collect::<Vec<_>>(), vec![(false, false), (true, true), (false, false)]);
        // Stopped from the panels, the person stays at them, with the leads to go to; begun anew after a change, nothing is found yet.
        let mut lk = looking();
        lk.begin(false);
        lk.bring(vec![lead(1, "reuse", 8, 9, vec![])]);
        lk.finish(Compared { leads: vec![lead(1, "reuse", 8, 9, vec![])], checks: vec!["a part".into()], partial: Some((1, 6)), ..Default::default() });
        assert_eq!((lk.run.stage, lk.run.settled(), lk.current), (Stage::Choosing, true, Some(1)));
        let panel = lk.run.panels[0].id;
        lk.run.leave(panel, true);
        lk.begin(false);
        assert!(lk.early.is_empty() && !lk.meanwhile() && lk.run.stopped.is_none() && lk.current.is_none());
        // Nobody looked: the first lead is open, as ever.
        let mut lk = looking();
        lk.run.stage = Stage::Comparing;
        lk.bring(vec![lead(1, "reuse", 8, 9, vec![])]);
        lk.finish(Compared { leads: vec![lead(1, "reuse", 1, 2, vec![]), lead(2, "reuse", 8, 9, vec![])], ..Default::default() });
        assert_eq!((lk.current, lk.shown()), (Some(1), vec![1, 2]));
    }

    #[test]
    fn a_number_does_not_stand_on_another_panel() {
        // Three strips close under one another, one far under them, and one to the left whose corner none is over.
        let frames = [[100., 100., 160., 112.], [100., 116., 160., 128.], [100., 150., 160., 162.], [10., 112., 90., 124.], [118., 90., 200., 95.]];
        assert_eq!((0..5).map(|nth| super::covers(&frames, nth)).collect::<Vec<_>>(), vec![true, true, false, false, false]);
        assert!(!super::covers(&frames[..1], 0));
    }

    #[test]
    fn a_lead_is_said_in_plain_words_first() {
        let lead = |kind: &str, found: Option<Match>| Lead { kind: kind.into(), found, ..Default::default() };
        let whole = Match { inliers: 377, scale: 1., stretch: 1., cover_1: 0.97, cover_2: 0.95, noise: 0.9, ..Default::default() };
        assert_eq!(conclusion(&lead("reuse", Some(whole.clone())), false), ("整幅重复".to_string(), vec!["噪点也一致".to_string()]));
        let part = Match { partial: true, scale: 0.68, rotation: 358, mirrored: true, cover_1: 0.25, cover_2: 0.12, noise: 0.1, ..whole.clone() };
        assert_eq!(conclusion(&lead("reuse", Some(part)), false), ("局部相同".to_string(), vec!["占左图 25%、右图 12%".to_string(), "缩放 0.68 倍".into(), "镜像".into()]));
        assert_eq!([false, true].map(|over| conclusion(&lead("reuse", Some(Match { cover_1: 0.3, ..whole.clone() })), over).0), ["右图是左图的局部", "下图是上图的局部"]);
        assert_eq!((conclusion(&lead("within", Some(whole)), false).0, conclusion(&lead("seam", None), false).0, conclusion(&Lead { also: vec![4, 5], ..lead("alike", None) }, false).1), ("图内两处相同".to_string(), "拼接缝".to_string(), vec!["4 个子图彼此相似".to_string()]));
    }

    #[test]
    fn panels_are_named_and_the_comparing_is_said() {
        let mut lk = looking();
        let last = lk.run.panels.last().unwrap().id;
        let first = lk.run.panels[0].id;
        assert_eq!(["Fig. 2", "Extended Data Fig. 7", "Supplementary Figure 12a", "a_name_without_a_space.png", "One Two"].map(|name| super::short(name.into(), 11)), ["Fig. 2", "…Fig. 7", "…Figure 12a", "a_name_without_a_space.png", "One Two"]);
        assert_eq!((panel_words(&lk.run, last), pair_words(&lk.run, last, last), pair_words(&lk.run, last - 1, last), pair_words(&lk.run, first, last)), ("Figure 3 · 子图 2".to_string(), "Figure 3 · 2".to_string(), "Figure 3 · 1 ↔ 2".to_string(), "Figure 2 · 1 ↔ Figure 3 · 2".to_string()));
        let steps = Steps { panels: 2, near: 0, far: 1 };
        let words = |progress: Progress, found: usize, left: Option<usize>| progress_words(Far { progress, steps, left }, found);
        assert_eq!((words(Progress::Ready(2, 9), 0, None), words(Progress::Compared(30, 36), 0, None), words(Progress::Traced(1, 9), 0, None)), ("找特征点 2 / 9".to_string(), "两两比对 30 / 36".to_string(), "查单图痕迹 1 / 9".to_string()));
        assert_eq!((words(Progress::Paged(30, 405), 2, Some(3)), words(Progress::Compared(3000, 4005), 1, Some(0)), words(Progress::Compared(3000, 499_500), 0, Some(100))), ("先比同一页的 30 / 405 · 找到 2 处 · 还要大约 3 分钟".to_string(), "两两比对 3000 / 4005 · 找到 1 处 · 还要不到一分钟".to_string(), "两两比对 3000 / 499500 · 还要大约 1.5 小时".to_string()));
        assert_eq!((how_long(13, 78), how_long(177, 15_576), how_long(400, 79_800), how_long(1000, 499_500)), ("几秒".to_string(), "不到一分钟".to_string(), "大约 2 分钟".to_string(), "大约 11 分钟".to_string()));
        // From an hour on in halves.
        assert_eq!([59, 60, 74, 75, 104, 105, 400].map(about), ["大约 59 分钟", "大约 1 小时", "大约 1 小时", "大约 1.5 小时", "大约 1.5 小时", "大约 2 小时", "大约 6.5 小时"].map(String::from));
        // How far it is, in panels, for what is said of it elsewhere.
        assert_eq!(lk.compared(), None);
        (lk.busy, lk.ran) = (Some(Busy::Comparing(Some(Far { progress: Progress::Compared(1, 1), steps, left: None }))), true);
        assert_eq!(lk.compared(), Some((2, 2)));
        lk.busy = None;
        lk.run.stopped = Some((1, 3));
        assert_eq!(lk.compared(), Some((0, 2)));
    }
}
