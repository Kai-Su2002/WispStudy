//! 核查's figures in the window: the record of `wisp_core::audit::pictures` as a module of the column
//! (`audit_desk.rs`). The files handed in are read for their figures in the background (`picture_add`:
//! `wisp_net::pictured::find` writes each figure's picture into the check's folder and proposes its panels). Then
//! the person settles which panels are compared, on two things that are one (`picture_choosing`): the figure with its
//! panels framed on it, and under it a tray with every panel of that figure as a small picture with a tick, which is
//! enough to settle a figure by. What is pointed at in one is lit in the other, and what is picked in one is picked in
//! the other. A frame is drawn by dragging over the figure, picked by a click, moved by its edge and sized by its
//! handles (`wisp_core::handles`, as a frame on a PDF page is), or removed. The list of figures is in the order it came
//! to when the files were read (`Looking::order`): a tick moves no row of it.
//!
//! What the reading did not find is the person's to take. A file's chip shows that file alone (`Act::File`): its
//! figures, and after them the pages nothing was taken of, drawn for this in the background (`leaves`). A page is ticked
//! as a figure is, and is one then, whole, with panels to compare (`Act::Take`); so is a figure without a photograph, and
//! a figure that is only a part of what its page shows is changed for the page (`Act::Whole`). These are done one after
//! another (`wanted`) while the rest can be worked on. A tick on a figure in the list is all its panels'.
//!
//! Backspace or Delete removes the panel picked, and picks the next; with none picked, the figure on show
//! (`Act::Delete`). ⌘Z has the last thing removed back (`gone`).
//!
//! Nothing is compared before the person says so (`Act::Compare`). The comparing is one of the runs that go on when
//! their library is left (`works.rs`), and can be stopped: what was compared is kept beside the record
//! (`wisp_core::audit::pictures::Kept`), and the next comparing goes on from it, as does one after a panel was changed.
//! What comes of it is a list of leads (`picture_leads`), one open at a time: what was found in plain words, the panels
//! cut out of their figures with the places that agree outlined, and the numbers under a fold.
//!
//! The pictures shown here are all cut out of the figures' own (`panel_picture`): a figure is one picture on the screen
//! however many panels of it are shown.
//!
//! The record is kept after every change (`Store::save_picturing`). A comparison that the window was closed on
//! waits for the person again. Not built: the figure moved and made larger, a bar beside the frame picked, undo of
//! more than a removal, photographs parted by a line thinner than a gutter (a grid set close is one panel), and the two panels of a lead laid over one another.

use crate::app::{Cmd, Talk, Workspace};
use crate::audit::{current_mark, stepped, Do};
use crate::audit_desk::{file_name, fold_line, tick, Foot};
use crate::context::Nav;
use crate::i18n::t;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use wisp_core::audit::pictures::{self, Figure, Lead, Picturing, Progress, Source, Stage, MOST_PANELS};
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
const TRAY_HEAD: f32 = 34.;
const TRAY_ROWS: usize = 2;
/// The ground around the figure, with room for the numbers that hang outside its frames.
const GROUND: f32 = 18.;
/// How wide the leads are read at most: two pictures side by side want more than text does.
const READ_W: f32 = 960.;
/// How near, in the window's pixels, a pointer is to an edge or a handle to hold it, and a handle's size.
const REACH: f32 = 5.;
const GRIP: f32 = 8.;
const HANDLE: f32 = 8.;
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
    /// Backspace: the panel picked, else the figure on show; and what was last removed back again.
    Delete,
    Undo,
    /// A panel picked, in the tray as on the figure; pointed at, or no longer.
    Pick(usize),
    Hover(usize, bool),
    /// A panel left out of comparing, or taken in; every panel of the figure on show.
    Leave(usize, bool),
    LeaveAll(bool),
    LeaveFigure(usize, bool),
    Remove(usize),
    /// Compare the panels that are to be compared, or go on with it; stop it.
    Compare,
    Stop,
    /// Back to the panels from the leads, and to the leads from panels left as they were.
    Back,
    Leads,
    /// Read the files again that were not read.
    Again,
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
}

/// The kinds of lead as the list is sorted out by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Reuse,
    Within,
    Traces,
    Alike,
}

impl Group {
    const ALL: [(Group, &'static str); 4] = [(Group::Reuse, "两图重复"), (Group::Within, "图内"), (Group::Traces, "痕迹"), (Group::Alike, "相似的一组")];

    fn of(kind: &str) -> Group {
        match kind {
            "reuse" => Group::Reuse,
            "within" => Group::Within,
            "alike" => Group::Alike,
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
    Comparing(Option<Progress>),
    /// The first of `Looking::wanted` is made a figure.
    Taking,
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

/// Something removed, to be had back with Undo: a figure with its place in the record and in the list, and panels with
/// theirs.
#[derive(Clone, Debug, Default, PartialEq)]
struct Gone {
    figure: Option<(usize, usize, Figure)>,
    panels: Vec<(usize, pictures::Panel)>,
}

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
    /// Something was compared since the window has it: its end is worth saying.
    pub ran: bool,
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
    /// What was removed, the last last. It is let go of when a file comes or goes.
    gone: Vec<Gone>,
    /// The figure on show, the panel picked and the one pointed at, by their ids.
    figure: usize,
    picked: Option<usize>,
    hover: Option<usize>,
    /// What the pointer is over on the figure, when it is something to hold.
    over: Option<Grab>,
    drag: Option<Drag>,
    /// The leads shown, the one gone to, and what of the page is unfolded.
    group: Option<Group>,
    current: Option<usize>,
    basis: bool,
    struck: bool,
    about: bool,
    /// Where the figure on show was last drawn, and how many of the window's pixels make one of its own.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scale: Cell<f32>,
    list: ScrollHandle,
    tray: ScrollHandle,
    scroll: ScrollHandle,
}

impl Looking {
    pub(crate) fn new(run: Picturing) -> Looking {
        let mut looking = Looking { run, busy: None, halt: Default::default(), halting: false, ran: false, order: vec![], bare: false, file: None, leaves: vec![], leaves_error: String::new(), page: None, wanted: vec![], gone: vec![], figure: 0, picked: None, hover: None, over: None, drag: None, group: None, current: None, basis: false, struck: false, about: false, bounds: Rc::new(Cell::new(Bounds::default())), scale: Cell::new(0.), list: ScrollHandle::new(), tray: ScrollHandle::new(), scroll: ScrollHandle::new() };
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

    /// Show a row.
    fn show(&mut self, row: Row) {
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

    /// How far the comparing is, in panels: of as many as are compared. None while none goes on and none did.
    pub(crate) fn compared(&self) -> Option<(usize, usize)> {
        let of = self.run.pairs().0;
        match &self.busy {
            Some(Busy::Comparing(progress)) => Some(((progress.map_or(0., Progress::whole) * of as f32).floor() as usize, of)),
            Some(Busy::Finding(_) | Busy::Taking) => None,
            None if !self.ran => None,
            None => match (self.run.stage, self.run.stopped) {
                (Stage::Done, _) => Some((of, of)),
                (_, Some((done, pairs))) => Some(((done * of / pairs.max(1)).min(of.saturating_sub(1)), of)),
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
        (self.current, self.group, self.basis, self.struck, self.about) = (None, None, false, false, false);
    }

    /// A file is taken away.
    pub(crate) fn drop_source(&mut self, at: usize) {
        self.all_files();
        self.gone.clear();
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

    /// A panel goes, and the next one of its figure is picked when it was: the key goes on from panel to panel.
    fn remove_panel(&mut self, id: usize) {
        let Some(at) = self.run.panels.iter().position(|panel| panel.id == id) else { return };
        let panel = self.run.panels[at].clone();
        let own: Vec<usize> = self.run.panels_of(panel.figure).map(|panel| panel.id).collect();
        let nth = own.iter().position(|one| *one == id).unwrap_or(0);
        let next = own.get(nth + 1).or(nth.checked_sub(1).and_then(|before| own.get(before))).copied();
        self.run.remove(id);
        self.gone.push(Gone { panels: vec![(at, panel)], ..Default::default() });
        if self.picked == Some(id) { self.picked = next }
        if self.hover == Some(id) { self.hover = None }
    }

    /// A figure goes with its panels, and the next of the list is on show; with one file on show, its page, to be ticked
    /// again.
    fn remove_figure(&mut self, id: usize) {
        let Some(at) = self.run.figures.iter().position(|figure| figure.id == id) else { return };
        let figure = self.run.figures[at].clone();
        let place = self.order.iter().position(|one| *one == id).unwrap_or(self.order.len());
        // The one after it in the order they are listed, whether or not its panels went before it.
        let next = self.order.get(place + 1).or(place.checked_sub(1).and_then(|before| self.order.get(before))).copied();
        self.gone.push(Gone { figure: Some((at, place, figure.clone())), panels: self.run.panels.iter().cloned().enumerate().filter(|(_, panel)| panel.figure == id).collect() });
        self.run.give_back(id);
        self.order.retain(|one| *one != id);
        if self.figure == id {
            self.show(Row::Figure(next.unwrap_or(0)));
            if self.file.is_some() { self.page = Some(figure.page) }
        }
        self.stay();
    }

    /// What was last removed is there again, and on show. Whether there was something.
    fn undo(&mut self) -> bool {
        let Some(gone) = self.gone.pop() else { return false };
        let (figure, panel) = (gone.figure.as_ref().map(|(_, _, figure)| figure.id).or(gone.panels.first().map(|(_, panel)| panel.figure)), gone.panels.first().map(|(_, panel)| panel.id));
        let alone = gone.figure.is_none();
        if let Some((_, place, figure)) = &gone.figure { self.order.insert((*place).min(self.order.len()), figure.id) }
        self.run.restore(gone.figure.map(|(at, _, figure)| (at, figure)), gone.panels);
        if let Some(figure) = figure { self.show(Row::Figure(figure)) }
        if alone { self.picked = panel }
        true
    }

    /// Every file's figures again.
    fn all_files(&mut self) {
        (self.file, self.page, self.leaves, self.leaves_error) = (None, None, vec![], String::new());
        if self.run.figure(self.figure).is_none() { self.figure = self.order.first().copied().unwrap_or(0) }
    }

    /// The leads listed, by their ids: those not struck out, of the kind chosen.
    fn shown(&self) -> Vec<usize> {
        self.run.leads.iter().filter(|lead| !lead.cut && self.group.is_none_or(|group| group == Group::of(&lead.kind))).map(|lead| lead.id).collect()
    }

    /// The leads not looked at yet; with the module on show the one gone to is being looked at.
    pub(crate) fn unseen(&self, on_show: bool) -> usize {
        if self.run.stage != Stage::Done { return 0 }
        self.run.leads.iter().filter(|lead| !lead.cut && !lead.seen && !(on_show && self.current == Some(lead.id))).count()
    }

    /// Go to a lead: it and the one left were looked at.
    fn go(&mut self, to: Option<usize>) {
        for seen in self.current.into_iter().chain(to) { self.run.see(seen) }
        if self.current != to { self.basis = false }
        self.current = to;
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
        pictures::EMPTY if short => t("几乎空白"),
        _ => [pictures::PLOT, pictures::EMPTY, pictures::SMALL].into_iter().find(|known| *known == why).map_or("", t),
    }
}

fn boxed(rect: [usize; 4]) -> [f32; 4] {
    rect.map(|v| v as f32)
}

/// A figure as a line names it: by its legend, its page or its file, in the window's language. The record names it in
/// its own (`Picturing::figure_name`).
fn figure_words(run: &Picturing, id: usize) -> String {
    let Some(figure) = run.figure(id) else { return String::new() };
    if run.is_file(figure) { return run.sources.get(figure.source).map_or(String::new(), |source| source.name.clone()) }
    if !figure.label.is_empty() { return figure.label.clone() }
    if figure.whole { return tf!("第 {} 页", "Page {}", figure.page) }
    let nth = run.figures.iter().filter(|other| other.source == figure.source && other.page == figure.page).position(|other| other.id == id).unwrap_or(0) + 1;
    tf!("第 {} 页图 {nth}", "Page {}, figure {nth}", figure.page)
}

/// Whether the figures are of more files than one: a figure is then named with its file.
fn several(run: &Picturing) -> bool {
    run.figures.iter().any(|figure| figure.source != run.figures[0].source)
}

/// The panels of a lead on one line: each by its figure and its place in it, a figure they share named once and a long
/// name cut short.
fn pair_words(run: &Picturing, first: usize, second: usize) -> String {
    const LONG: usize = 24;
    let of = |id: usize| run.panel(id).map(|panel| (panel.figure, run.panels_of(panel.figure).position(|other| other.id == id).unwrap_or(0) + 1));
    let (Some(one), Some(other)) = (of(first), of(second)) else { return String::new() };
    let named = |(figure, nth): (usize, usize)| {
        let name = figure_words(run, figure);
        let name = if name.chars().count() > LONG { format!("{}…", name.chars().take(LONG - 1).collect::<String>().trim_end()) } else { name };
        format!("{name} · {nth}")
    };
    if first == second { named(one) } else if one.0 == other.0 { format!("{} ↔ {}", named(one), other.1) } else { format!("{} ↔ {}", named(one), named(other)) }
}

/// A panel as it is named under its picture: its file where there are several, its figure, its place in it.
fn panel_words(run: &Picturing, id: usize) -> String {
    let Some(panel) = run.panel(id) else { return String::new() };
    let nth = run.panels_of(panel.figure).position(|other| other.id == id).unwrap_or(0) + 1;
    let figure = figure_words(run, panel.figure);
    let file = run.figure(panel.figure).filter(|figure| !run.is_file(figure) && several(run)).and_then(|figure| run.sources.get(figure.source)).map_or(String::new(), |source| format!("{} · ", source.name));
    format!("{file}{figure} · {}", tf!("子图 {nth}", "panel {nth}"))
}

/// What a lead found, in a few plain words, and what there is to add: where it is, and what was done to one of the two.
fn conclusion(lead: &Lead) -> (String, Vec<String>) {
    let percent = |share: f32| format!("{:.0}%", share * 100.);
    let mut more = vec![];
    let found = match (lead.kind.as_str(), &lead.found) {
        ("within", Some(found)) => return (t("图内两处相同").into(), vec![tf!("各占子图的 {}、{}", "{} and {} of the panel", percent(found.cover_1), percent(found.cover_2)), t("噪点也一致").into()]),
        ("alike", _) => return (t("相似的一组").into(), vec![tn!("{n} 个子图彼此相似", "{n} like one another", lead.also.len() + 2, "panel")]),
        ("reuse", Some(found)) => found,
        (kind, _) => return (t(pictures::kind_label(kind)).into(), vec![]),
    };
    let shares = tf!("占左图 {}、右图 {}", "{} of the left, {} of the right", percent(found.cover_1), percent(found.cover_2));
    let head = if found.partial {
        more.push(shares);
        t("局部相同")
    } else if found.cover_1.min(found.cover_2) >= 0.8 {
        t("整幅重复")
    } else if found.cover_2 >= 0.8 {
        more.push(tf!("占左图 {}", "{} of the left", percent(found.cover_1)));
        t("右图是左图的局部")
    } else if found.cover_1 >= 0.8 {
        more.push(tf!("占右图 {}", "{} of the right", percent(found.cover_2)));
        t("左图是右图的局部")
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

/// About how long comparing takes, in words: some eighty milliseconds a panel and five a pair on the machine it was
/// measured on (39 panels, 741 pairs, six seconds).
fn how_long(panels: usize, pairs: usize) -> String {
    let seconds = panels as f32 * 0.08 + pairs as f32 * 0.005;
    if seconds < 12. { t("几秒").into() } else if seconds < 60. { t("不到一分钟").into() } else { tf!("大约 {} 分钟", "about {} min", (seconds / 60.).ceil() as usize) }
}

/// How far the comparing is, in words.
fn progress_words(progress: Progress) -> String {
    match progress {
        Progress::Ready(done, of) => tf!("找特征点 {} / {}", "Finding points {} of {}", done, of),
        Progress::Compared(done, of) => tf!("两两比对 {} / {}", "Comparing {} of {}", done, of),
        Progress::Traced(done, of) => tf!("查单图痕迹 {} / {}", "Reading for traces {} of {}", done, of),
    }
}

/// A part of a figure's picture, as large as fits in `room`, at most so many times its own size, with outlines drawn
/// over it in the part's own pixels. The figure is loaded once however many parts of it are shown.
fn panel_picture(folder: &Path, figure: &Figure, rect: [usize; 4], room: (f32, f32), most: f32, outlines: Vec<Vec<[f32; 2]>>) -> Div {
    let [x0, y0, x1, y1] = boxed(rect);
    let (w, h) = ((x1 - x0).max(1.), (y1 - y0).max(1.));
    let scale = (room.0 / w).min(room.1 / h).min(most);
    let drawn = !outlines.is_empty();
    div().relative().flex_none().w(px(w * scale)).h(px(h * scale)).overflow_hidden()
        .child(img(folder.join(&figure.picture)).absolute().left(px(-x0 * scale)).top(px(-y0 * scale)).w(px(figure.w as f32 * scale)).h(px(figure.h as f32 * scale)))
        .when(drawn, |d| d.child(canvas(|_, _, _| {}, move |bounds, _, window, _| {
            for outline in outlines.iter().filter(|outline| outline.len() > 2) {
                let at = |[x, y]: [f32; 2]| bounds.origin + point(px((x * scale).clamp(1., w * scale - 1.)), px((y * scale).clamp(1., h * scale - 1.)));
                let mut path = PathBuilder::stroke(px(2.5));
                path.move_to(at(outline[0]));
                for corner in &outline[1..] { path.line_to(at(*corner)) }
                path.close();
                if let Ok(path) = path.build() { window.paint_path(path, Theme::danger()) }
            }
        }).absolute().top_0().left_0().size_full()))
}

impl Workspace {
    /// Files handed to the figures' module: a check is made of them, or they are added to the one there, and they are
    /// read for their figures. What is there already stays as the person left it.
    pub(crate) fn picture_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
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
        looking.gone.clear();
        looking.busy = Some(Busy::Finding(t("正在找图…").into()));
        let (library, id) = (lib.info.id.clone(), looking.run.id.clone());
        let folder = lib.store.check_folder(&id);
        // Pictures of files added later are named apart from those there.
        let tag = if first == 0 { String::new() } else { format!("{}-", since_epoch()) };
        let (said, heard) = async_channel::unbounded::<Busy>();
        let names: Vec<Source> = files.iter().map(|(_, source)| source.clone()).collect();
        let work = cx.background_executor().spawn(async move {
            pictured::find(&files, &folder, &tag, &mut |at, of, name| { let _ = said.try_send(Busy::Finding(tf!("读 {}（{} / {}）", "Reading {} ({} of {})", name, at + 1, of))); })
        });
        self.picture_listen(library.clone(), id.clone(), heard, cx);
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id) else { return };
                lk.busy = None;
                let (sources, figures) = found.unwrap_or_else(|error| (names.into_iter().map(|source| Source { error: error.clone(), ..source }).collect(), vec![]));
                lk.run.read(first, sources, figures);
                lk.sort();
                // Nothing to go on: the pages themselves are.
                let bare = lk.run.sources.iter().position(has_pages).filter(|_| lk.run.figures.is_empty());
                this.audit_place();
                if let Some(at) = bare { this.picture_file(at, cx) }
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
                        lk.took(source, page, instead, figure, panels);
                        None
                    }
                    (Ok((_, panels)), Want::Panels(figure)) => {
                        lk.run.repropose(figure, panels);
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
    fn picture_listen(&self, library: String, run: String, heard: async_channel::Receiver<Busy>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok(at) = heard.recv().await {
                let told = this.update(cx, |this, cx| {
                    let lib = this.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| this.parked.iter_mut().find(|lib| lib.info.id == library));
                    let Some(lk) = lib.and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == run && lk.busy.as_ref().is_some_and(|busy| std::mem::discriminant(busy) == std::mem::discriminant(&at))) else { return };
                    lk.busy = Some(at);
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
    /// compared again.
    fn picture_compare(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| lk.busy.is_none() && lk.run.stage == Stage::Choosing) else { return };
        if lk.run.counts().1 == 0 { return }
        lk.run.stage = Stage::Comparing;
        (lk.busy, lk.drag, lk.picked, lk.hover, lk.ran, lk.halting) = (Some(Busy::Comparing(None)), None, None, None, true, false);
        lk.halt = Arc::new(AtomicBool::new(false));
        let (library, id, folder, run, halt) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id), lk.run.clone(), lk.halt.clone());
        // A lead's picture is named anew each time: a picture drawn before under the same name would be shown again.
        let tag = since_epoch().to_string();
        let (said, heard) = async_channel::unbounded::<Busy>();
        let work = cx.background_executor().spawn(async move {
            let mut last = std::time::Instant::now();
            pictured::compare(&run, &folder, &tag, &|| halt.load(Ordering::Relaxed), &mut |progress| {
                // Said a few times a second at the most: the comparisons come in thousands.
                if last.elapsed().as_millis() >= 150 {
                    last = std::time::Instant::now();
                    let _ = said.try_send(Busy::Comparing(Some(progress)));
                }
            })
        });
        self.picture_listen(library.clone(), id.clone(), heard, cx);
        cx.spawn(async move |this, cx| {
            let came = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id && lk.run.stage == Stage::Comparing) else { return };
                (lk.busy, lk.halting) = (None, false);
                match came {
                    Ok(came) => {
                        lk.run.finish(came);
                        lk.drop_kept_choice();
                        lk.current = lk.shown().first().copied();
                        lk.scroll = ScrollHandle::new();
                    }
                    Err((through, pairs)) => lk.run.stop(through, pairs),
                }
                this.picture_keep(cx);
            }));
        }).detach();
        self.picture_keep(cx);
    }

    pub(crate) fn run_picture(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut() else { return };
        let mut removed = None;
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
                lk.picked = if lk.picked == Some(id) { None } else { Some(id) };
                return cx.notify();
            }
            Act::Hover(id, on) => {
                if on { lk.hover = Some(id) } else if lk.hover == Some(id) { lk.hover = None }
                return cx.notify();
            }
            Act::Compare => return self.picture_compare(cx),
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
            Act::Show(group) => {
                lk.group = if lk.group == group { None } else { group };
                let shown = lk.shown();
                if lk.current.is_none_or(|current| !shown.contains(&current)) { lk.go(shown.first().copied()) }
            }
            Act::Open(id) => lk.go(if lk.current == Some(id) { None } else { Some(id) }),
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
            _ if lk.fixed() => return,
            Act::Leave(id, left) => lk.run.leave(id, left),
            Act::LeaveAll(left) => lk.run.leave_figure(lk.figure, left),
            Act::LeaveFigure(id, left) => lk.run.leave_figure(id, left),
            Act::GiveBack(id) => {
                lk.remove_figure(id);
                removed = Some(t("去掉了这张图。"));
            }
            Act::Remove(id) => lk.remove_panel(id),
            Act::Delete => {
                // Only while the panels are settled: among the leads the key strikes nothing out.
                if lk.run.stage != Stage::Choosing || lk.drag.is_some() || lk.page.is_some() { return }
                match lk.picked {
                    Some(id) => lk.remove_panel(id),
                    None if lk.run.figure(lk.figure).is_some() => {
                        lk.remove_figure(lk.figure);
                        removed = Some(t("去掉了这张图。"));
                    }
                    None => return,
                }
            }
            Act::Undo => {
                if matches!(lk.run.stage, Stage::Done) || !lk.undo() { return }
                // The way back that was said is gone back.
                self.toast = None;
            }
            Act::Back => lk.run.choose_again(),
            Act::Leads => lk.run.back_to_leads(),
            Act::Cut(id, true) if lk.current == Some(id) => return self.picture_strike(cx),
            Act::Cut(id, cut) => {
                lk.run.cut(id, cut);
                lk.run.see(id);
            }
        }
        // A panel is seen to go from the tray; a figure is more, and the way back is said.
        if let Some(words) = removed { self.say_undoable(words, Cmd::Audit(Do::Picture(Act::Undo)), cx) }
        self.picture_keep(cx);
    }

    /// An arrow: among the leads to the next, which opens; among the figures to the next one.
    pub(crate) fn picture_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        match lk.run.stage {
            Stage::Done => {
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
            Stage::Finding => {}
        }
    }

    /// X: the lead gone to is struck out, and the next one gone to; at the list's end the one before it.
    pub(crate) fn picture_strike(&mut self, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.stage == Stage::Done) else { return };
        let shown = lk.shown();
        let Some(id) = lk.current.filter(|id| shown.contains(id)) else { return };
        let next = stepped(&shown, Some(id), Nav::Down).or_else(|| stepped(&shown, Some(id), Nav::Up));
        lk.run.cut(id, true);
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

    /// What of a frame is under the pointer to be held: a handle or the edge of the picked panel, else another panel's edge.
    fn picture_grab(&self, at: (f32, f32), scale: f32) -> Option<(usize, Grab, [f32; 4])> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        let (reach, grip) = (REACH / scale, GRIP / scale);
        let held = lk.picked.and_then(|id| lk.run.panel(id)).filter(|panel| panel.figure == lk.figure).and_then(|panel| handles::grab_at(boxed(panel.rect), at, grip, reach).map(|grab| (panel.id, grab, boxed(panel.rect))));
        held.or_else(|| lk.run.panels_of(lk.figure).filter(|panel| handles::on_edge(boxed(panel.rect), at, reach)).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| (panel.id, Grab::Body, boxed(panel.rect))))
    }

    /// The smallest panel of the figure on show that holds a place of it.
    fn picture_under(&self, (x, y): (f32, f32)) -> Option<usize> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        lk.run.panels_of(lk.figure).filter(|panel| x >= panel.rect[0] as f32 && x <= panel.rect[2] as f32 && y >= panel.rect[1] as f32 && y <= panel.rect[3] as f32).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| panel.id)
    }

    /// The pointer went down on the figure: on a handle or the edge of the picked panel it holds that; on another
    /// panel's edge it picks and holds that one; anywhere else a new frame begins (a frame is hollow: inside a
    /// panel a smaller one can be drawn).
    fn picture_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some((at, scale)) = self.picture_at(event.position) else { return };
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
        lk.drag = match lk.drag {
            Some(Drag::Draw(from, _)) => Some(Drag::Draw(from, (at.0.clamp(0., size.0), at.1.clamp(0., size.1)))),
            Some(Drag::Hold(id, grab, from, rect, _)) => Some(Drag::Hold(id, grab, from, rect, handles::drag(rect, grab, from, at, size, LEAST))),
            None => None,
        };
        cx.notify();
    }

    /// The pointer was let go: a frame drawn large enough is a panel, picked; one that was only a click picks the
    /// smallest panel under it, or none; a panel held is where it was left.
    fn picture_release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).and_then(|lk| lk.drag.take()) else { return };
        let under = if let Drag::Draw(from, _) = drag { self.picture_under(from) } else { None };
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let size = lk.run.figure(lk.figure).map_or((0, 0), |figure| (figure.w, figure.h));
        match drag {
            Drag::Draw(from, to) if (to.0 - from.0).abs() >= LEAST && (to.1 - from.1).abs() >= LEAST => {
                if let Some(rect) = panels::clamped([from.0, from.1, to.0, to.1], size.0, size.1) { lk.picked = lk.run.draw(lk.figure, rect, "") }
            }
            Drag::Draw(..) => {
                lk.picked = under;
                self.picture_show_picked();
                return cx.notify();
            }
            Drag::Hold(id, _, _, was, now) => {
                if was == now {
                    self.picture_show_picked();
                    return cx.notify();
                }
                if let Some(rect) = panels::clamped(now, size.0, size.1) { lk.run.reshape(id, rect) }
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
        match self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).map(|lk| lk.run.stage) {
            None | Some(Stage::Finding) => 0,
            Some(Stage::Choosing) => 1,
            Some(Stage::Comparing) => 2,
            Some(Stage::Done) => 3,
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
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return (div(), None) };
        match lk.run.stage {
            // With nothing found, the pages of the file on show are what there is to choose from.
            Stage::Finding if lk.file.is_some() && !lk.fixed() => (self.picture_choosing(width, height, cx), Some(self.picture_foot(cx))),
            Stage::Finding => self.picture_finding(cx),
            Stage::Done => (self.picture_leads(width, height + f32::from(text_px(52.)), cx), None),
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
        if let Some(Busy::Comparing(progress)) = &lk.busy {
            // Its three parts side by side, each as wide as the time it takes.
            let parts = progress.map_or([0.; 3], Progress::parts);
            let bar = div().flex().flex_1().min_w_0().max_w(px(420.)).gap(px(3.)).children(parts.iter().zip(Progress::SHARES).map(|(part, share)| div().flex_none().w(relative(share * 0.98)).child(ui::progress_bar(1000, &[((part * 1000.) as usize, "", Theme::accent())]))));
            let words = if lk.halting { t("正在停下…").to_string() } else { progress.map_or_else(|| t("正在比对…").to_string(), progress_words) };
            let state = div().flex().flex_1().min_w_0().items_center().gap(px(12.)).child(div().flex_none().w(text_px(150.)).truncate().child(words)).child(bar);
            let stop = if lk.halting { div().into_any_element() } else { ui::secondary_button("picture-stop", t("停下")).tooltip(ui::tip(t("比过的会留着，之后接着比"))).on_click(self.on(act(Act::Stop), cx)).into_any_element() };
            return Foot { state: state.into_any_element(), act: stop };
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
        if run.settled() { return Foot::words(t("子图没有改动，线索都还在").into(), ui::primary_button("picture-leads", t("回到线索")).on_click(self.on(act(Act::Leads), cx)).into_any_element()) }
        if let Some((done, of)) = run.stopped {
            let words = tf!("已比过 {} / {} 对", "{} of {} pairs compared", done, of);
            return Foot::words(if lk.ran { words } else { format!("{} · {words}", t("上次停在这里")) }, ui::primary_button("picture-go", t("继续")).on_click(self.on(act(Act::Compare), cx)).into_any_element());
        }
        let button = ui::primary_button("picture-compare", tn!("比对 {n} 个子图", "Compare {n}", compared, "panel")).on_click(self.on(act(Act::Compare), cx)).into_any_element();
        if compared > MOST_PANELS { return Foot { state: div().flex().flex_1().min_w_0().items_center().gap(px(5.)).text_color(Theme::warning()).child(ui::icon("triangle-alert", 12., Theme::warning())).child(div().min_w_0().truncate().child(tf!("只比前 {} 个 · {} 对 · {}", "Only the first {} · {} pairs · {}", panels, pairs, how_long(panels, pairs)))).into_any_element(), act: button } }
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
        let rows = own.len().div_ceil(across).clamp(1, if height > 760. { TRAY_ROWS + 1 } else { TRAY_ROWS });
        let tray = if own.is_empty() { 24. } else { rows as f32 * row };
        let left = (height - if wide { 0. } else { 136. } - TRAY_HEAD * 2. - tray - 2. * GROUND - 20.).max(160.);
        let scale = ((room - 2. * GROUND) / figure.w.max(1) as f32).min(left / figure.h.max(1) as f32).min(1.5);
        lk.scale.set(scale);
        let file = run.sources.get(figure.source).filter(|_| several(run) && !run.is_file(figure)).map(|source| source.name.clone());
        let about = [file, (figure.page > 0 && !figure.label.is_empty()).then(|| tf!("第 {} 页", "Page {}", figure.page))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let head = div().flex().flex_none().items_center().gap(px(8.)).h(px(TRAY_HEAD))
            .child(div().min_w_0().truncate().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ui::one_line(&figure_words(run, figure.id)))))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(about))
            // The figure as it was cut is not what the page shows: the page in its place, or no figure at all.
            .when(!lk.fixed() && figure.page > 0, |d| if figure.whole {
                d.child(ui::ghost_button("picture-give-back", None, Some(t("不要这张图").into())).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(t("从图里去掉（退格键也行）；之后还能从这个文件的页里勾回来"))).on_click(self.on(Cmd::Audit(Do::Picture(Act::GiveBack(figure.id))), cx)))
            } else {
                d.child(ui::ghost_button("picture-whole", None, Some(t("改用整页").into())).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(t("图没有截全时：用这一页的全部内容代替在这一页上找到的图"))).on_click(self.on(Cmd::Audit(Do::Picture(Act::Whole(figure.id))), cx)))
            });
        let ground = div().flex().flex_none().justify_center().w_full().py(px(GROUND)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).child(self.picture_view(&folder, figure, &own, scale, cx));
        let view = div().flex().flex_col().flex_1().min_w_0().min_h_0()
            .child(div().id("picture-pane").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(16.)).pb(px(10.)).child(head).child(ground).child(self.picture_tray(&folder, figure, &own, picked, tray, cx)));
        if wide { div().flex().flex_1().min_h_0().child(list).child(view) } else { div().flex().flex_col().flex_1().min_h_0().child(list).child(view) }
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
    /// corner, those left out with a thin broken line, and their number once they are pointed at.
    fn picture_view(&self, folder: &Path, figure: &Figure, own: &[&pictures::Panel], scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div().id("picture-view") };
        let comparing = lk.fixed();
        let (w, h) = (figure.w as f32 * scale, figure.h as f32 * scale);
        let frames = own.iter().enumerate().map(|(nth, panel)| {
            let (picked, lit) = (lk.picked == Some(panel.id), lk.hover == Some(panel.id) && lk.drag.is_none());
            // A panel being held is drawn where it is held.
            let rect = match lk.drag { Some(Drag::Hold(id, _, _, _, now)) if id == panel.id => now, _ => boxed(panel.rect) };
            let colour = if picked { Theme::accent() } else if panel.left { if lit { Theme::text_secondary() } else { Theme::text_tertiary() } } else { Theme::success() };
            let grips = picked.then(|| handles::handles(rect, GRIP / scale).map(|handle| {
                let (hx, hy) = handles::handle_point(rect, handle);
                div().absolute().left(px((hx - rect[0]) * scale - HANDLE / 2. - 2.)).top(px((hy - rect[1]) * scale - HANDLE / 2. - 2.)).size(px(HANDLE)).rounded(px(2.)).bg(Theme::handle_fill()).border_1().border_color(Theme::handle_ring())
            }).collect::<Vec<_>>());
            let line = if panel.left && !picked && !lit { 1. } else { 2. };
            div().absolute().left(px(rect[0] * scale)).top(px(rect[1] * scale)).w(px((rect[2] - rect[0]) * scale)).h(px((rect[3] - rect[1]) * scale)).border_color(colour).map(|d| if line > 1. { d.border_2() } else { d.border_1() }).when(panel.left, |d| d.border_dashed()).when(lit, |d| d.bg(colour.opacity(0.16)))
                .when(!panel.left || picked || lit, |d| d.child(div().absolute().left(px(-line)).top(px(-15. - line)).h(px(15.)).px(px(4.)).rounded_t(px(4.)).bg(colour).whitespace_nowrap().text_size(px(10.)).line_height(px(15.)).text_color(Theme::on_accent()).child((nth + 1).to_string())))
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
            .when(!comparing, |d| d
                .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.picture_press(event, cx)))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.picture_move(event, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.picture_release(cx)))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| !*on && (lk.hover.is_some() || lk.over.is_some())) else { return };
                    (lk.hover, lk.over) = (None, None);
                    cx.notify();
                })))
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
                .child(tf!("选中了 {}", "{} picked", nth + 1))
                .child(ui::icon_action("picture-remove", "bin", Theme::text_secondary(), t("删掉这个框（退格键）")).on_click(self.on(act(Act::Remove(own[nth].id)), cx)))))
            .child(div().flex_1())
            .when(!comparing && !own.is_empty(), |d| d.child(quiet("picture-all", "都参与", Act::LeaveAll(false), self, cx)).child(quiet("picture-none", "都不参与", Act::LeaveAll(true), self, cx)));
        if own.is_empty() { return div().flex().flex_col().flex_none().child(head).child(div().h(px(tall)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("这张图没有找到照片：在图上拖一下，框出要比对的子图。"))) }
        let thumbs = own.iter().enumerate().map(|(nth, panel)| {
            let (id, left) = (panel.id, panel.left);
            let (picked, lit) = (lk.picked == Some(id), lk.hover == Some(id));
            let colour = if picked || lit { Theme::accent() } else if left { Theme::line_strong() } else { Theme::success() };
            let why = if left { if panel.why.is_empty() { t("不参与") } else { why_words(&panel.why, true) } } else { "" };
            let tip = match (left, panel.why.is_empty()) {
                (true, false) => tf!("子图 {}：{}", "Panel {}: {}", nth + 1, why_words(&panel.why, false)),
                _ => tf!("子图 {}", "Panel {}", nth + 1),
            };
            let picture = panel_picture(folder, figure, panel.rect, (THUMB.0 - 4., THUMB.1 - 4.), 4., vec![]);
            div().id(("picture-thumb", id)).flex().flex_col().flex_none().gap(px(4.)).w(px(THUMB.0)).cursor_pointer().tooltip(ui::tip(tip))
                .child(div().relative().flex().items_center().justify_center().w(px(THUMB.0)).h(px(THUMB.1)).rounded(px(6.)).overflow_hidden().border_2().border_color(colour).when(left, |d| d.border_dashed()).when(lit || picked, |d| d.bg(Theme::accent_soft()))
                    .child(div().when(left, |d| d.opacity(0.4)).child(picture))
                    .child(div().id(("picture-thumb-tick", id)).absolute().top(px(3.)).left(px(3.)).child(tick(Some(!left))).when(!comparing, |d| d.on_click(self.on_alone(act(Act::Leave(id, !left)), cx)))))
                .child(div().h(px(THUMB_WORDS)).truncate().text_size(px(11.)).line_height(px(THUMB_WORDS)).text_color(if left { Theme::text_tertiary() } else { Theme::text_secondary() }).child(if left { SharedString::from(why) } else { SharedString::from((nth + 1).to_string()) }))
                .on_hover(cx.listener(move |this, on: &bool, window, cx| this.run_picture(Act::Hover(id, *on), window, cx)))
                .when(!comparing, |d| d.on_click(self.on(act(Act::Pick(id)), cx)))
        });
        div().flex().flex_col().flex_none().child(head)
            .child(div().id("picture-tray").flex().flex_wrap().content_start().gap(px(THUMB_GAP)).h(px(tall)).overflow_y_scroll().track_scroll(&lk.tray).when(comparing, |d| d.opacity(0.55)).children(thumbs))
    }

    /// What comparing found: that these are leads, the kinds there are, and each lead, the one gone to open and the
    /// others a line; those struck out folded at the end.
    fn picture_leads(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(lk) = lib.picturing.as_ref() else { return div() };
        let run = &lk.run;
        let folder = lib.store.check_folder(&run.id);
        let read = (width - 64.).clamp(120., READ_W);
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let mut rows: Vec<AnyElement> = vec![];
        // That these are no conclusions, always; what was compared and what was not, under a fold.
        let (panels, pairs) = run.pairs();
        let compared = if run.untraced > 0 { tf!("比对了 {} 个子图、{} 对；{} 个没有查痕迹", "{} panels, {} pairs compared; {} not read for traces", panels, pairs, run.untraced) } else { tf!("比对了 {} 个子图、{} 对", "{} panels, {} pairs compared", panels, pairs) };
        rows.push(div().flex().flex_col().gap(px(4.))
            .child(div().flex().flex_wrap().items_start().gap_x(px(12.)).gap_y(px(2.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary())
                .child(div().child(t(DISCLAIMER)))
                .child(fold_line("picture-about", compared, lk.about).on_click(self.on(act(Act::About), cx))))
            .when(lk.about, |d| d
                .child(quiet(t("放大的插图、同一样品有意重复展示、通道与合成图、已声明的拼接都会留下同样的痕迹。").into()))
                .children(run.checks.iter().enumerate().map(|(n, check)| self.selectable(format!("picture-check-{n}"), check.clone(), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())))
                .child(quiet(t(pictures::NOT_DONE).into())))
            .into_any_element());
        // The kinds, with how many of each.
        let of = |group: Option<Group>| run.leads.iter().filter(|lead| !lead.cut && group.is_none_or(|group| group == Group::of(&lead.kind))).count();
        let kind = |n: usize, name: &'static str, group: Option<Group>, this: &Self, cx: &mut Context<Self>| {
            let (count, chosen) = (of(group), lk.group == group);
            div().id(("picture-kind", n)).flex().flex_none().items_center().gap(px(5.)).h(text_px(26.)).px(px(10.)).rounded(px(7.)).border_1().border_color(if chosen { Theme::accent() } else { Theme::line() }).when(chosen, |d| d.bg(Theme::accent_soft())).text_size(text_px(12.)).text_color(if chosen { Theme::accent() } else if count == 0 { Theme::text_tertiary() } else { Theme::text_secondary() }).when(count == 0 && !chosen, |d| d.opacity(0.6))
                .child(t(name)).child(count.to_string())
                .when(count > 0 || chosen, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(this.on(act(Act::Show(group)), cx)))
        };
        let kinds: Vec<Stateful<Div>> = std::iter::once((None, "全部")).chain(Group::ALL.map(|(group, name)| (Some(group), name))).enumerate().map(|(n, (group, name))| kind(n, name, group, self, cx)).collect();
        rows.push(if run.leads.is_empty() { div().py(px(14.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(t("没有找到重复或修改痕迹。没有找到不等于图片没有问题。")).into_any_element() } else { div().flex().flex_wrap().items_center().gap(px(6.)).py(px(4.)).children(kinds).into_any_element() });
        for id in lk.shown() { if let Some(lead) = run.lead(id) { rows.push(self.picture_lead(run, &folder, lead, read, height, cx)) } }
        let struck: Vec<&Lead> = run.leads.iter().filter(|lead| lead.cut).collect();
        if !struck.is_empty() {
            rows.push(div().flex().pt(px(8.)).child(fold_line("picture-struck", tf!("已划掉 {}", "Struck out {}", struck.len()), lk.struck).on_click(self.on(act(Act::Struck), cx))).into_any_element());
            if lk.struck { for lead in struck { rows.push(self.picture_lead(run, &folder, lead, read, height, cx)) } }
        }
        div().flex().flex_col().flex_1().min_h_0().child(div().id("picture-leads").flex_1().min_h_0().overflow_y_scroll().track_scroll(&lk.scroll).px(px(20.)).py(px(12.)).flex().flex_col().gap(px(4.))
            .children(rows.into_iter().map(|row| div().flex().flex_none().justify_center().child(div().flex().flex_col().flex_none().w(px(read)).child(row)))))
    }

    /// One lead: its number and what was found in plain words; open, the panels as large as the column has room for, each
    /// under its name, with the places that agree outlined, and the numbers under a fold. Not open, a line.
    fn picture_lead(&self, run: &Picturing, folder: &Path, lead: &Lead, read: f32, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div().into_any_element() };
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let id = lead.id;
        let open = lk.current == Some(id) && !lead.cut;
        let (found, more) = conclusion(lead);
        let names = pair_words(run, lead.first, lead.second);
        let fresh = !lead.cut && !lead.seen;
        let head = div().id(("picture-lead", id)).flex().items_center().gap(px(8.)).min_h(text_px(28.)).when(!lead.cut, |d| d.cursor_pointer().on_click(self.on(act(Act::Open(id)), cx)))
            .child(div().flex_none().w(text_px(34.)).h(text_px(22.)).flex().items_center().justify_center().rounded(px(5.)).bg(if fresh { Theme::note() } else { Theme::bg_sunken() }).text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(if fresh { Theme::warning() } else if lead.cut { Theme::text_tertiary() } else { Theme::text_secondary() }).child(format!("I{id}")))
            .child(div().flex_none().text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else { Theme::text() }).when(lead.cut, |d| d.line_through()).child(found))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(more.join(" · ")))
            .when(!open, |d| d.child(div().flex_none().max_w(relative(0.45)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&names)))))
            .when(open, |d| d.child(ui::icon_action(("picture-lead-hand", id), "quote", Theme::text_tertiary(), t("把这条线索交给对话")).on_click(self.on_alone(act(Act::Hand(Some(id))), cx))))
            .child(ui::icon_action(("picture-lead-cut", id), if lead.cut { "undo-2" } else { "x" }, Theme::text_tertiary(), if lead.cut { t("恢复这条线索").to_string() } else { t("划掉（X）：核对过了，或者不必看；交给对话或复制时不带它").to_string() }).on_click(self.on_alone(act(Act::Cut(id, !lead.cut)), cx)));
        // The line in the margin marks the one gone to: nothing in the card moves when it comes or goes.
        let card = div().relative().flex().flex_col().gap(px(8.)).py(px(7.)).border_b_1().border_color(Theme::line()).when(open, |d| d.child(current_mark())).child(head);
        if !open { return card.into_any_element() }
        // The panels: one, or two side by side over the whole width, no taller than leaves the card in the view.
        let alone = lead.first == lead.second;
        let each = if alone { read } else { (read - 12.) / 2. } - 18.;
        let tall = (height - 200.).clamp(180., 520.);
        let outlines = |nth: usize| match &lead.found {
            Some(found) if alone => vec![found.outline_1.clone(), found.outline_2.clone()],
            Some(found) => vec![if nth == 0 { found.outline_1.clone() } else { found.outline_2.clone() }],
            None => vec![lead.outline.clone()],
        };
        let shown = |nth: usize, id: usize, cx: &mut Context<Self>| {
            let panel = run.panel(id)?;
            let figure = run.figure(panel.figure)?;
            Some(div().flex().flex_col().flex_1().min_w_0().gap(px(6.)).p(px(8.)).rounded(px(8.)).border_1().border_color(Theme::line())
                .child(div().flex().flex_1().items_center().justify_center().child(panel_picture(folder, figure, panel.rect, (each, tall), 4., outlines(nth))))
                .child(self.selectable(format!("picture-lead-panel-{}-{nth}", lead.id), panel_words(run, id), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())))
        };
        let pictures: Vec<Div> = if alone { vec![shown(0, lead.first, cx)] } else { vec![shown(0, lead.first, cx), shown(1, lead.second, cx)] }.into_iter().flatten().collect();
        // The other panels of a group, small.
        let others = (!lead.also.is_empty()).then(|| div().flex().flex_wrap().gap(px(THUMB_GAP)).children(lead.also.iter().take(24).filter_map(|id| {
            let panel = run.panel(*id)?;
            Some(div().id(("picture-also", *id)).flex().flex_none().items_center().justify_center().w(px(THUMB.0)).h(px(THUMB.1)).rounded(px(6.)).overflow_hidden().border_1().border_color(Theme::line()).tooltip(ui::tip(panel_words(run, *id))).child(panel_picture(folder, run.figure(panel.figure)?, panel.rect, (THUMB.0 - 2., THUMB.1 - 2.), 4., vec![])))
        })));
        // What a trace or a group is says more than its numbers; of two places that agree the numbers are all there is to add:
        // the rest of the record's sentence is in the head already.
        let says = lead.found.is_none() || lead.kind == "alike";
        let numbers = lead.found.as_ref().map(|found| tf!("{} 对特征点一致 · 像素相关 {:.2} · 噪点相关 {:.2}", "{} pairs of points agree · pixels {:.2} · grain {:.2}", found.inliers, found.pixel, found.noise));
        let detail = says.then(|| self.selectable(format!("picture-lead-detail-{id}"), lead.detail.clone(), cx).text_size(text_px(12.5)).line_height(text_px(20.)).text_color(Theme::text_secondary()));
        let basis = numbers.map(|numbers| div().flex().flex_col().gap(px(3.)).child(div().flex().child(fold_line(("picture-lead-basis", id), t("依据").into(), lk.basis).on_click(self.on(act(Act::Basis), cx)))).when(lk.basis, |d| d.child(quiet(numbers).pl(px(15.)))));
        card.child(div().flex().gap(px(12.)).children(pictures)).children(others).children(detail).children(basis).pb(px(12.)).into_any_element()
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
    use super::{conclusion, how_long, pair_words, panel_words, progress_words, Busy, Group, Leaf, Looking, Row};
    use wisp_core::audit::pictures::{Compared, Figure, Lead, Picturing, Progress, Proposed, Source};
    use wisp_core::audit::reuse::Match;

    fn looking() -> Looking {
        let mut run = Picturing::new("paper", vec![]);
        let panel = |left: bool| Proposed { rect: [0, 0, 90, 90], left, why: "" };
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
        let panel = || vec![Proposed { rect: [0, 0, 9, 9], left: false, why: "" }];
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
    fn what_is_removed_comes_back_where_it_was() {
        let mut lk = looking();
        let (before, order, full) = (lk.run.clone(), lk.order.clone(), lk.run.figures[2].id);
        let own: Vec<usize> = lk.run.panels_of(full).map(|panel| panel.id).collect();
        // Panel after panel, then the figure: the next of the list is on show.
        lk.picked = Some(own[0]);
        lk.remove_panel(own[0]);
        assert_eq!(lk.picked, Some(own[1]));
        lk.remove_panel(own[1]);
        assert_eq!((lk.picked, lk.run.panels_of(full).count()), (None, 0));
        lk.remove_figure(full);
        assert_eq!((lk.run.figures.len(), lk.figure, lk.order.contains(&full)), (2, before.figures[1].id, false));
        // And back, the last first.
        assert!(lk.undo() && lk.figure == full && lk.order == order);
        assert!(lk.undo() && lk.picked == Some(own[1]) && lk.undo() && !lk.undo());
        assert_eq!((lk.run.figures, lk.run.panels), (before.figures, before.panels));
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
    fn a_lead_is_said_in_plain_words_first() {
        let lead = |kind: &str, found: Option<Match>| Lead { kind: kind.into(), found, ..Default::default() };
        let whole = Match { inliers: 377, scale: 1., stretch: 1., cover_1: 0.97, cover_2: 0.95, noise: 0.9, ..Default::default() };
        assert_eq!(conclusion(&lead("reuse", Some(whole.clone()))), ("整幅重复".to_string(), vec!["噪点也一致".to_string()]));
        let part = Match { partial: true, scale: 0.68, rotation: 358, mirrored: true, cover_1: 0.25, cover_2: 0.12, noise: 0.1, ..whole.clone() };
        assert_eq!(conclusion(&lead("reuse", Some(part))), ("局部相同".to_string(), vec!["占左图 25%、右图 12%".to_string(), "缩放 0.68 倍".into(), "镜像".into()]));
        assert_eq!(conclusion(&lead("reuse", Some(Match { cover_1: 0.3, ..whole.clone() }))).0, "右图是左图的局部");
        assert_eq!((conclusion(&lead("within", Some(whole))).0, conclusion(&lead("seam", None)).0, conclusion(&Lead { also: vec![4, 5], ..lead("alike", None) }).1), ("图内两处相同".to_string(), "拼接缝".to_string(), vec!["4 个子图彼此相似".to_string()]));
    }

    #[test]
    fn panels_are_named_and_the_comparing_is_said() {
        let mut lk = looking();
        let last = lk.run.panels.last().unwrap().id;
        let first = lk.run.panels[0].id;
        assert_eq!((panel_words(&lk.run, last), pair_words(&lk.run, last, last), pair_words(&lk.run, last - 1, last), pair_words(&lk.run, first, last)), ("Figure 3 · 子图 2".to_string(), "Figure 3 · 2".to_string(), "Figure 3 · 1 ↔ 2".to_string(), "Figure 2 · 1 ↔ Figure 3 · 2".to_string()));
        assert_eq!((progress_words(Progress::Ready(2, 9)), progress_words(Progress::Compared(30, 36)), progress_words(Progress::Traced(1, 9))), ("找特征点 2 / 9".to_string(), "两两比对 30 / 36".to_string(), "查单图痕迹 1 / 9".to_string()));
        assert_eq!((how_long(13, 78), how_long(90, 4005), how_long(400, 79_800)), ("几秒".to_string(), "不到一分钟".to_string(), "大约 8 分钟".to_string()));
        // How far it is, in panels, for what is said of it elsewhere.
        assert_eq!(lk.compared(), None);
        (lk.busy, lk.ran) = (Some(Busy::Comparing(Some(Progress::Traced(2, 2)))), true);
        assert_eq!(lk.compared(), Some((2, 2)));
        lk.busy = None;
        lk.run.stopped = Some((1, 3));
        assert_eq!(lk.compared(), Some((0, 2)));
    }
}
