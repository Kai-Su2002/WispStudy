//! 探索 in the window: the record of `wisp_core::explore` as a canvas beside the conversation. Ideas stand in
//! columns by how far they are from a seed, the paper that opened an idea stands on the line to it, and the whole
//! grows while the loop runs: `explore_pump` hands ideas to the background as `Exploration::next_job` gives them,
//! `explore_back` writes what came of one and hands out the next, and the record is kept after every step
//! (`Store::save_exploration`), so the canvas is there again when its library is opened.
//!
//! The canvas (`ExploreView`) is a sheet moved about and drawn larger or smaller as the mind map is; it only draws
//! and says what was pointed at (`MapEvent`). What the person does with an idea or a paper is in the column beside
//! the canvas (`explore_detail.rs`) and the canvas's head, all `Cmd::Explore(Do)`: cut a branch, star an idea, write one of their own,
//! take a paper into the library, hand an idea or the whole canvas to the conversation beside it. A right click
//! says where it was (`MapEvent::Menu`): on the ground, the menu that has the model propose one more idea or the
//! person write one, to stand where the click was; on an idea, the menu of that idea, with another round from it.
//! What the canvas has to do with the person's libraries (begun in one, the texts they hold, 补全文 and 复核) is in
//! `explore_library.rs`.

use crate::app::{Cmd, Edge, MenuItem, MenuKind, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::shortcuts::{ZoomFit, ZoomIn, ZoomOut};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};
use wisp_core::ai;
use wisp_core::explore_check;
use wisp_core::explore::{self, Basis, Exploration, Idea, Outcome, Outside, Plan, Progress, Role, State, Status};
use wisp_core::explore_shelf::Shelf;
use wisp_core::model::Paper;
use wisp_core::settings::Task;

/// An idea on the canvas, and the paper on the line to it.
const NODE: (f32, f32) = (236., 48.);
const PAPER: (f32, f32) = (104., 22.);
/// Between two columns of ideas (the paper stands there) and between two ideas one under the other.
const GAP: (f32, f32) = (140., 12.);
/// Around the whole canvas.
const EDGE: f32 = 28.;
/// How much smaller and larger the canvas is drawn, the step of a click or a key, and how small it is made to fit.
const ZOOM: (f32, f32) = (0.3, 2.);
const ZOOM_STEP: f32 = 1.2;
const FIT_LEAST: f32 = 0.5;
/// How strongly what is off the way to the idea pointed at is drawn: fainter than the way, its words still read on a
/// canvas of thirty ideas fitted into its column (at 0.45 they were not).
const OFF_WAY: f32 = 0.7;
/// What stands over the canvas's foot (the bar that sizes it, the row of what comes next): nothing is brought into view under it.
const FOOT: f32 = 30.;
/// How far the pointer goes with the ground held before it is a drag and not a click.
const DRAG: f32 = 4.;
/// How much of the canvas stays in view however far it is pulled away.
const KEEP: f32 = 56.;
/// The first ideas the box of 探索一个方向 offers to ask for, and the ideas it offers to look for at once.
pub(crate) const SEEDS: [usize; 4] = [3, 4, 6, 8];
pub(crate) const AT_ONCE: [usize; 3] = [1, 3, 6];

/// What is set beside the chip of 探索一个方向 before the keyword is sent: how many ideas come first, and how
/// many of them are looked for at once (`Plan::seeds`, `Plan::at_once`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub seeds: usize,
    pub at_once: usize,
}

impl Default for Setup {
    fn default() -> Self {
        let plan = Plan::default();
        Setup { seeds: plan.seeds, at_once: plan.at_once }
    }
}
/// How many more ideas 再展开 asks for a new one.
const MORE: usize = 4;
/// A page narrower than this puts the canvas over the conversation.
pub(crate) const STACK_UNDER: f32 = 860.;
/// The least the conversation beside a canvas is read at, and the least the canvas is looked at: the edge between them stops there.
pub(crate) const CHAT_MIN: f32 = 320.;
pub(crate) const CANVAS_MIN: f32 = 420.;

/// What is pointed at on the canvas: an idea by its number, a paper by its place in the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Idea(usize),
    Paper(usize),
    /// The papers of the canvas as a list (`explore_library.rs`): nothing on the canvas itself.
    Papers,
}

pub enum MapEvent {
    /// An idea or a paper was clicked, or the ground (nothing).
    Pick(Option<Pick>),
    /// The pointer came onto an idea or a paper, or left it: its row in the column beside is marked meanwhile.
    Hover(Pick, bool),
    /// An idea was moved by hand: how far it now stands from where it is placed.
    Moved(usize, (f32, f32)),
    /// Every idea is to go back where it is placed.
    Tidy,
    /// A right click: on an idea or on the ground, where in the window, and for the ground the point of the canvas
    /// (in its own points) an idea made there is to stand at.
    Menu(Option<usize>, Point<Pixels>, (f32, f32)),
}

/// What the pointer holds on the canvas.
#[derive(Clone, Copy)]
enum Grab {
    /// The ground, taken where it was pressed: the canvas follows the pointer.
    Ground { from: Point<Pixels>, pan: (f32, f32), moving: bool },
    /// An idea, with how far it stood from its place when it was taken: once the pointer has gone `DRAG` it follows, and what came from it with it.
    Idea { id: usize, from: Point<Pixels>, moved: (f32, f32), moving: bool },
}

impl Grab {
    fn moving(&self) -> bool {
        match self { Grab::Ground { moving, .. } | Grab::Idea { moving, .. } => *moving }
    }
}

/// The canvas: the record as it is drawn.
pub struct ExploreView {
    run: Exploration,
    /// What is being done for the ideas being looked for, in words.
    doing: HashMap<usize, String>,
    chosen: Option<Pick>,
    /// The papers of the record the library holds.
    kept: Vec<bool>,
    /// The first ideas are being asked for.
    seeding: bool,
    /// One more idea is being asked of the model: where on the canvas it is to stand, or under the rest.
    thinking: Option<Option<(f32, f32)>>,
    focus: FocusHandle,
    zoom: f32,
    pan: (f32, f32),
    view: Rc<Cell<Bounds<Pixels>>>,
    grab: Option<Grab>,
    /// An idea was just let go after being moved: the click that ends the drag points at nothing.
    dragged: bool,
    /// The canvas follows its own growth: fitted into the view anew when an idea comes onto it, until the person
    /// moves or sizes it; the button that fits it turns this on again.
    follows: bool,
    /// The canvas is to be fitted into the view when it is next drawn.
    fit: bool,
    /// What is pointed at is to be brought into view when it is next drawn: the column beside the canvas took room.
    reveal: bool,
    /// What the pointer is over in the column beside the canvas: marked on it (`mark`).
    marked: Option<Pick>,
    /// What is pointed at is to be brought into view once more in the next frame (`reveal`).
    reveal_again: bool,
    /// The list of papers came beside the canvas or left it: one that follows its own growth is fitted into the room
    /// it has, now and once more in the next frame, when the view has that width.
    refit: u8,
}

impl EventEmitter<MapEvent> for ExploreView {}

impl Focusable for ExploreView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ExploreView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        ExploreView { run: Exploration::default(), doing: HashMap::new(), chosen: None, kept: vec![], seeding: false, thinking: None, focus: cx.focus_handle(), zoom: 1., pan: (0., 0.), view: Rc::default(), grab: None, dragged: false, follows: true, fit: true, reveal: false, marked: None, reveal_again: false, refit: 0 }
    }

    /// The record as it stands now.
    pub fn set(&mut self, run: Exploration, doing: HashMap<usize, String>, chosen: Option<Pick>, kept: Vec<bool>, seeding: bool, thinking: Option<Option<(f32, f32)>>, cx: &mut Context<Self>) {
        if self.follows && run.ideas.len() != self.run.ideas.len() { self.fit = true }
        if chosen.is_some() && chosen != self.chosen { self.reveal = true }
        if self.follows && chosen != self.chosen && [chosen, self.chosen].contains(&Some(Pick::Papers)) { self.refit = 2 }
        (self.run, self.doing, self.chosen, self.kept, self.seeding, self.thinking) = (run, doing, chosen, kept, seeding, thinking);
        cx.notify();
    }

    /// Whether the library holds a paper of the record.
    pub(crate) fn keeps(&self, paper: usize) -> bool {
        self.kept.get(paper).copied().unwrap_or(false)
    }

    /// The person had an idea made at a place of the canvas: what they put somewhere stays there, so the canvas no
    /// longer fits itself anew when it comes.
    pub fn stay(&mut self) {
        self.follows = false;
    }

    /// A right click, for the menu of what is under it: `on` an idea, or on the ground.
    fn menu(&mut self, on: Option<usize>, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus);
        let at = self.in_view(event.position);
        // The point of the canvas under the pointer, and an idea made there with the pointer on its number.
        let spot = ((at.0 - self.pan.0) / self.zoom - 14., (at.1 - self.pan.1) / self.zoom - NODE.1 / 2.);
        cx.emit(MapEvent::Menu(on, event.position, spot));
    }

    fn in_view(&self, at: Point<Pixels>) -> (f32, f32) {
        let view = self.view.get();
        (f32::from(at.x - view.origin.x), f32::from(at.y - view.origin.y))
    }

    /// What the pointer is over in the column beside the canvas, to be marked on it; a colour, not a motion.
    pub fn mark(&mut self, marked: Option<Pick>, cx: &mut Context<Self>) {
        if self.marked != marked {
            self.marked = marked;
            cx.notify();
        }
    }

    /// An arrow key on the canvas moves what is pointed at along the tree, and the column beside follows.
    pub(crate) fn step(&mut self, to: crate::explore_detail::Step, cx: &mut Context<Self>) {
        let from = match self.chosen {
            Some(Pick::Idea(id)) => Some(id),
            Some(Pick::Paper(paper)) => self.run.ideas.iter().find(|idea| idea.paper == Some(paper)).map(|idea| idea.id),
            Some(Pick::Papers) | None => None,
        };
        let Some(next) = crate::explore_detail::step(&self.run, from, to) else { return };
        cx.emit(MapEvent::Pick(Some(Pick::Idea(next))));
    }

    /// Draw the canvas `to` times its own size, the point `about` of the view (its middle without one) staying put.
    fn zoom_to(&mut self, to: f32, about: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let to = to.clamp(ZOOM.0, ZOOM.1);
        if (to - self.zoom).abs() < 0.001 { return }
        let size = self.view.get().size;
        let about = about.unwrap_or((f32::from(size.width) / 2., f32::from(size.height) / 2.));
        let k = to / self.zoom;
        self.pan = (about.0 - (about.0 - self.pan.0) * k, about.1 - (about.1 - self.pan.1) * k);
        (self.zoom, self.follows) = (to, false);
        cx.notify();
    }

    /// The wheel moves the canvas; with ⌘ or Ctrl (a pinch comes as the wheel with Ctrl) it zooms about the pointer.
    fn wheel(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.secondary() || event.modifiers.control {
            if dy != 0. { self.zoom_to(self.zoom * (dy / 240.).exp(), Some(self.in_view(event.position)), cx) }
            return;
        }
        let (dx, dy) = if event.modifiers.shift && dx == 0. { (dy, 0.) } else { (dx, dy) };
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.follows = false;
        cx.notify();
    }

    fn drag(&mut self, at: Point<Pixels>, held: bool, cx: &mut Context<Self>) {
        let Some(grab) = self.grab else { return };
        if !held { return self.release(cx) }
        let gone = |from: Point<Pixels>| (f32::from(at.x - from.x), f32::from(at.y - from.y));
        let far = |by: (f32, f32)| by.0.abs().max(by.1.abs()) > DRAG;
        match grab {
            Grab::Ground { from, pan, moving } => {
                let (by, moving) = (gone(from), moving || far(gone(from)));
                self.grab = Some(Grab::Ground { from, pan, moving });
                if moving { self.pan = (pan.0 + by.0, pan.1 + by.1) }
            }
            Grab::Idea { id, from, moved, moving } => {
                let (by, moving) = (gone(from), moving || far(gone(from)));
                self.grab = Some(Grab::Idea { id, from, moved, moving });
                // The pointer's way is in the window's points; the idea's in the canvas's own.
                if moving { self.run.move_to(id, (moved.0 + by.0 / self.zoom, moved.1 + by.1 / self.zoom)) }
            }
        }
        // What the person put somewhere stays there: the canvas no longer fits itself anew.
        if self.grab.is_some_and(|grab| grab.moving()) { self.follows = false }
        cx.notify();
    }

    /// Let go: the ground pressed and not moved was a click on nothing, an idea moved is kept where it was put.
    fn release(&mut self, cx: &mut Context<Self>) {
        match self.grab.take() {
            Some(Grab::Ground { moving: false, .. }) => cx.emit(MapEvent::Pick(None)),
            Some(Grab::Idea { id, moving: true, .. }) => {
                self.dragged = true;
                if let Some(idea) = self.run.idea(id) { cx.emit(MapEvent::Moved(id, idea.moved)) }
            }
            _ => {}
        }
        cx.notify();
    }

    fn zoom_bar(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, icon: &'static str, tip: &'static str| {
            div().id(id).flex().flex_none().items_center().justify_center().size(text_px(22.)).rounded(px(5.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t(tip))).child(ui::icon(icon, 13., Theme::text_secondary()))
        };
        let percent = div().id("explore-zoom-reset").flex().flex_none().items_center().justify_center().w(text_px(42.)).h(text_px(22.)).rounded(px(5.)).text_size(text_px(11.)).text_color(Theme::text_secondary()).cursor_pointer().hover(|s| s.bg(Theme::hover()))
            .tooltip(ui::tip(t("原始大小")))
            .child(format!("{:.0}%", self.zoom * 100.))
            .on_click(cx.listener(|this, _, _, cx| this.zoom_to(1., None, cx)));
        div().absolute().right(px(10.)).bottom(px(10.)).flex().items_center().gap(px(1.)).p(px(2.)).rounded(px(7.)).bg(Theme::bg_body()).border_1().border_color(Theme::line())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(button("explore-zoom-out", "minus", "缩小").on_click(cx.listener(|this, _, _, cx| this.zoom_to(this.zoom / ZOOM_STEP, None, cx))))
            .child(percent)
            .child(button("explore-zoom-in", "plus", "放大").on_click(cx.listener(|this, _, _, cx| this.zoom_to(this.zoom * ZOOM_STEP, None, cx))))
            // The way back from an arrangement of one's own stands beside what sizes the canvas, and only then.
            .when(self.run.ideas.iter().any(|idea| idea.moved != (0., 0.)), |d| d.child(button("explore-tidy", "layout-grid", "把挪动过的节点放回自动排的位置").on_click(cx.listener(|_, _, _, cx| cx.emit(MapEvent::Tidy)))))
            .child(button("explore-fit", "scan", "整张画布放进这一栏").on_click(cx.listener(|this, _, _, cx| { (this.follows, this.fit) = (true, true); cx.notify() })))
    }

    /// What an idea's second line says: where it stands in the queue, what is being done for it, or what was read.
    fn standing(&self, idea: &Idea, cut: bool) -> String {
        if cut { return t("已剪掉").into() }
        match idea.state {
            State::Waiting if idea.known() == State::Checked && idea.queries.is_empty() => t("改了说法，排队重新查").into(),
            State::Waiting if idea.known() == State::Checked => t("排队，等着再展开一轮").into(),
            State::Waiting => t("排队，还没查").into(),
            State::Working => self.doing.get(&idea.id).cloned().unwrap_or_else(|| t("正在查…").into()),
            State::Unread => t("没有读到文献").into(),
            State::Checked => {
                let mut papers: Vec<usize> = idea.links.iter().map(|link| link.paper).collect();
                papers.sort_unstable();
                papers.dedup();
                let mut read = tf!("连着 {} 篇文献", "{} papers tied", papers.len());
                // A full text asks for other words: the person's to take.
                if idea.corrections.iter().any(|said| said.open()) { read = t("读全文后建议修正").into() }
                match idea.status {
                    Status::Alive => read,
                    Status::Done => format!("{read} · {}", t("模型：已有人做")),
                    Status::Refuted => format!("{read} · {}", t("模型：前提被否定")),
                }
            }
        }
    }
}

impl Render for ExploreView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view.get().size;
        let (wide, high) = (f32::from(view.width), f32::from(view.height));
        let placed = self.run.layout();
        // Where each idea stands at the canvas's own size: its place in the tree, and how far it was moved by hand.
        let at: Vec<(f32, f32)> = placed.iter().map(|placed| {
            let moved = self.run.moved(placed.id);
            (placed.depth as f32 * (NODE.0 + GAP.0) + moved.0, placed.row * (NODE.1 + GAP.1) + moved.1)
        }).collect();
        // What the canvas covers, the papers on the lines too: moved by hand, an idea may stand left of or above the seeds.
        let (mut least, mut most) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for (idea, (x, y)) in self.run.ideas.iter().zip(&at) {
            let left = if idea.paper.is_some() { x - GAP.0 / 2. - PAPER.0 / 2. } else { *x };
            (least, most) = ((least.0.min(left), least.1.min(*y)), (most.0.max(x + NODE.0), most.1.max(y + NODE.1)));
        }
        // The idea being asked of the model has its place already: where the person clicked, or under the rest.
        let ghost = self.thinking.map(|spot| spot.unwrap_or(if at.is_empty() { (0., 0.) } else { (least.0, most.1 + GAP.1) }));
        if let Some((x, y)) = ghost { (least, most) = ((least.0.min(x), least.1.min(y)), (most.0.max(x + NODE.0), most.1.max(y + NODE.1))) }
        if at.is_empty() && ghost.is_none() { (least, most) = ((0., 0.), (0., 0.)) }
        let own = (most.0 - least.0, most.1 - least.1);
        if self.refit > 0 {
            (self.refit, self.fit) = (self.refit - 1, true);
            window.request_animation_frame();
        }
        if self.fit && wide > 0. && own.0 > 0. {
            self.fit = false;
            let room = (wide - 2. * EDGE, high - 2. * EDGE - FOOT);
            self.zoom = (room.0 / own.0).min(room.1 / own.1).clamp(FIT_LEAST, 1.);
            // In the view's middle when it fits; from its top left when it does not, where the seeds are.
            let corner = (((wide - own.0 * self.zoom) / 2.).max(EDGE), ((room.1 - own.1 * self.zoom) / 2. + EDGE).max(EDGE));
            self.pan = (corner.0 - least.0 * self.zoom, corner.1 - least.1 * self.zoom);
        }
        let zoom = self.zoom;
        if wide > 0. && own.0 > 0. {
            // However far it is pulled, a piece of the canvas stays in view.
            let keep = |corner: f32, size: f32, view: f32| {
                let (least, most) = (KEEP.min(size) - size, view - KEEP);
                if least <= most { corner.clamp(least, most) } else { corner }
            };
            self.pan = (keep(self.pan.0 + least.0 * zoom, own.0 * zoom, wide) - least.0 * zoom, keep(self.pan.1 + least.1 * zoom, own.1 * zoom, high) - least.1 * zoom);
        }
        // What was just pointed at stays in sight when the column beside the canvas takes its room: once now, and
        // once more in the next frame, when the view has the width that column left it.
        let again = std::mem::take(&mut self.reveal_again);
        if std::mem::take(&mut self.reveal) {
            self.reveal_again = true;
            window.request_animation_frame();
        }
        if (self.reveal_again || again) && wide > 0. {
            // The idea pointed at, or the one a paper pointed at opened, with that paper on the line to it.
            let (shown, with_paper) = match self.chosen {
                Some(Pick::Idea(id)) => (Some(id), false),
                Some(Pick::Paper(paper)) => (self.run.ideas.iter().find(|idea| idea.paper == Some(paper)).map(|idea| idea.id), true),
                Some(Pick::Papers) | None => (None, false),
            };
            if let Some((id, (x, y))) = shown.and_then(|id| at.get(id.wrapping_sub(1)).map(|at| (id, *at))) {
                let own = ((if with_paper { x - GAP.0 / 2. - PAPER.0 / 2. } else { x }, y), (x + NODE.0, y + NODE.1));
                // With it, the ideas it opened: where the person goes next from it, which the column would stand over.
                let opened = if with_paper { vec![] } else { self.run.ideas.iter().filter(|idea| idea.parent == Some(id)).filter_map(|idea| at.get(idea.id - 1)).collect() };
                let around = opened.iter().fold(own, |(least, most), (x, y)| ((least.0.min(*x), least.1.min(*y)), (most.0.max(x + NODE.0), most.1.max(y + NODE.1))));
                // The least the canvas is moved for a stretch of it to be in the view; one longer than the view shows its start.
                let bring = |pan: f32, from: f32, to: f32, view: f32| {
                    let (near, far) = (pan + from * zoom, pan + to * zoom);
                    if near < EDGE { pan + EDGE - near } else if far > view - EDGE { pan - (far - (view - EDGE)).min(near - EDGE) } else { pan }
                };
                // All of them first, then the one pointed at: where the view has no room for all, it is the one in view.
                for (least, most) in [around, own] {
                    self.pan = (bring(self.pan.0, least.0, most.0, wide), bring(self.pan.1, least.1, most.1, high - FOOT));
                }
            }
        }
        // On the sheet, whose corner is the canvas's least: a point of the canvas keeps its place in the view whatever is moved.
        let spot = |id: usize| at.get(id.wrapping_sub(1)).map(|(x, y)| ((x - least.0) * zoom, (y - least.1) * zoom));
        let (node_w, node_h) = (NODE.0 * zoom, NODE.1 * zoom);
        let (paper_w, paper_h) = (PAPER.0 * zoom, PAPER.1 * zoom);
        // Where the paper that opened an idea stands: on the line to it, in the idea's own row.
        let paper_spot = |x: f32, y: f32| (x - GAP.0 * zoom / 2. - paper_w / 2., y + (node_h - paper_h) / 2.);

        // With an idea pointed at, the way from its seed to it is drawn in the accent and what is off it fainter.
        let way = match self.chosen { Some(Pick::Idea(id)) => crate::explore_detail::way(&self.run, id), _ => vec![] };
        // What came of it is where the way goes on: drawn as it is, so the idea is seen with what led to it and what it opened.
        let beyond = way.last().map_or(vec![], |id| crate::explore_detail::branch(&self.run, *id));
        let off = |id: usize| !way.is_empty() && !way.contains(&id) && !beyond.contains(&id);
        // The lines, under everything: from an idea to the paper it was read in, and on to the idea that opened.
        let mut lines: Vec<(Point<Pixels>, Point<Pixels>, bool, Hsla, f32)> = vec![];
        for idea in &self.run.ideas {
            // A first idea a paper of the person's own opened: that paper, and the line from it.
            if let (None, Some(_), Some((x, y))) = (idea.parent, idea.paper, spot(idea.id)) {
                let color = if way.contains(&idea.id) { Theme::accent() } else if self.run.is_cut(idea.id) || off(idea.id) { Theme::line() } else { Theme::line_strong() };
                lines.push((point(px(paper_spot(x, y).0 + paper_w), px(y + node_h / 2.)), point(px(x), px(y + node_h / 2.)), false, color, if way.contains(&idea.id) { 2. } else { 1.25 }));
            }
            let (Some(parent), Some((x, y))) = (idea.parent, spot(idea.id)) else { continue };
            let Some((from_x, from_y)) = spot(parent) else { continue };
            let on_way = way.contains(&idea.id);
            let color = if on_way { Theme::accent() } else if self.run.is_cut(idea.id) || off(idea.id) { Theme::line() } else if idea.far { Theme::accent() } else { Theme::line_strong() };
            let thick = if on_way { 2. } else { 1.25 };
            let (from, to) = (point(px(from_x + node_w), px(from_y + node_h / 2.)), point(px(x), px(y + node_h / 2.)));
            match idea.paper {
                Some(_) => {
                    let (paper_x, _) = paper_spot(x, y);
                    lines.push((from, point(px(paper_x), to.y), true, color, thick));
                    lines.push((point(px(paper_x + paper_w), to.y), to, false, color, thick));
                }
                None => lines.push((from, to, true, color, thick)),
            }
        }
        let links = canvas(|_, _, _| {}, move |bounds, _, window, _| {
            for (from, to, curved, color, thick) in &lines {
                let (from, to) = (bounds.origin + *from, bounds.origin + *to);
                let mut path = PathBuilder::stroke(px(thick * zoom.max(0.6)));
                path.move_to(from);
                if *curved {
                    let middle = (from.x + to.x) / 2.;
                    path.cubic_bezier_to(to, point(middle, from.y), point(middle, to.y));
                } else {
                    path.line_to(to);
                }
                if let Ok(path) = path.build() { window.paint_path(path, *color) }
            }
        }).absolute().size_full();

        let mut nodes: Vec<AnyElement> = vec![];
        for idea in &self.run.ideas {
            let Some((x, y)) = spot(idea.id) else { continue };
            let (id, cut) = (idea.id, self.run.is_cut(idea.id));
            let chosen = self.chosen == Some(Pick::Idea(id));
            let marked = self.marked == Some(Pick::Idea(id));
            // Off the way to what is pointed at: fainter, its words whole; a cut one is struck through besides.
            let fade = if off(id) && !marked { OFF_WAY } else { 1. };
            let seed = idea.parent.is_none();
            let ink = if cut { Theme::text_tertiary() } else { Theme::text() };
            let title = ui::one_line(&idea.title);
            let mark = if idea.state == State::Working && !cut {
                Some(ui::spinner(("explore-working", id), 12. * zoom, Theme::accent()).into_any_element())
            } else if idea.starred {
                Some(ui::icon("star", 12. * zoom, Theme::star()).into_any_element())
            } else if idea.basis == Basis::Own {
                Some(ui::icon("pen-line", 11. * zoom, Theme::text_tertiary()).into_any_element())
            } else {
                None
            };
            // The words have the node's width less its number and its mark: cut short, the whole is said on hover.
            let room = node_w - (20. + 26. + if mark.is_some() { 18. } else { 0. }) * zoom;
            let cut_short = ui::text_width(&title, text_px(13.) * zoom, window) > room;
            let card = div()
                .id(("explore-idea", id))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(node_w))
                .h(px(node_h))
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(1. * zoom))
                .px(px(10. * zoom))
                .rounded(px(8. * zoom))
                .bg(if seed && !cut { Theme::accent_soft() } else { Theme::bg_body() })
                .border_1()
                .border_color(if chosen || marked { Theme::accent() } else if seed && !cut && idea.state != State::Waiting { Theme::accent_soft() } else { Theme::line_strong() })
                // Not yet set beside the literature: its edge is not yet a whole line.
                .when(idea.state == State::Waiting && idea.known() != State::Checked && !chosen, |d| d.border_dashed())
                .when(chosen, |d| d.shadow(vec![BoxShadow { color: Theme::accent().opacity(0.35), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.5) }]))
                .cursor_pointer()
                .when(cut_short, |d| d.tooltip(ui::tip(title.clone())))
                .on_hover(cx.listener(move |_, on: &bool, _, cx| cx.emit(MapEvent::Hover(Pick::Idea(id), *on))))
                .child(
                    div().flex().items_center().gap(px(6. * zoom)).text_size(text_px(13.) * zoom).line_height(text_px(18.) * zoom).text_color(ink)
                        .child(div().flex_none().text_size(text_px(10.5) * zoom).text_color(Theme::text_tertiary()).child(format!("I{id}")))
                        .child(div().flex_1().min_w_0().truncate().when(seed, |d| d.font_weight(FontWeight::MEDIUM)).when(cut, |d| d.line_through()).child(SharedString::from(title)))
                        .children(mark.map(|mark| div().flex_none().child(mark))),
                )
                .child(div().truncate().text_size(text_px(10.5) * zoom).line_height(text_px(15.) * zoom).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&self.standing(idea, cut)))))
                // Held and moved, an idea goes where the pointer takes it, with what came from it; a click is still a click.
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus);
                    this.dragged = false;
                    let moved = this.run.idea(id).map_or((0., 0.), |idea| idea.moved);
                    this.grab = Some(Grab::Idea { id, from: event.position, moved, moving: false });
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.menu(Some(id), event, window, cx)))
                // A click points at it; the click that ends a drag of it does not.
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.grab.is_some_and(|grab| grab.moving()) || std::mem::take(&mut this.dragged) { return }
                    cx.emit(MapEvent::Pick(Some(Pick::Idea(id))));
                }));
            // An idea comes onto the canvas from its parent's side, once: its place under this id plays no second time.
            nodes.push(card.with_animation(("explore-in", id), Animation::new(Duration::from_millis(450)).with_easing(ease_out_quint()), move |card, shown| card.opacity(shown * fade).left(px(x - 16. * zoom * (1. - shown)))).into_any_element());

            let Some(paper) = idea.paper.filter(|paper| *paper < self.run.papers.len()) else { continue };
            let held = &self.run.papers[paper];
            let (paper_x, paper_y) = paper_spot(x, y);
            let picked = self.chosen == Some(Pick::Paper(paper)) || self.marked == Some(Pick::Paper(paper));
            let chip_fade = if self.marked == Some(Pick::Paper(paper)) { 1. } else { fade };
            let basis = if idea.basis == Basis::Fulltext { idea.spark_page.map_or(t("读全文想到").to_string(), |page| tf!("读全文第 {} 页想到", "from page {} of its full text", page)) } else { t("读摘要想到").to_string() };
            let tip = format!("{}\n{}{}", held.paper.title, basis, if idea.far { format!(" · {}", t("离开了原来的方向")) } else { String::new() });
            let kept = self.kept.get(paper).copied().unwrap_or(false);
            let chip = div()
                .id(("explore-paper", id))
                .absolute()
                .left(px(paper_x))
                .top(px(paper_y))
                .w(px(paper_w))
                .h(px(paper_h))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4. * zoom))
                .px(px(7. * zoom))
                .rounded(px(paper_h / 2.))
                .bg(if idea.basis == Basis::Fulltext && !cut { Theme::accent_soft() } else { Theme::bg_body() })
                .border_1()
                .border_color(if picked || (idea.far && !cut) { Theme::accent() } else { Theme::line_strong() })
                .text_size(text_px(10.5) * zoom)
                .text_color(if cut { Theme::text_tertiary() } else { Theme::text_secondary() })
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .tooltip(ui::tip(tip))
                .on_hover(cx.listener(move |_, on: &bool, _, cx| cx.emit(MapEvent::Hover(Pick::Paper(paper), *on))))
                .child(ui::icon(if kept { "check" } else { "file-text" }, 10. * zoom, if kept { Theme::success() } else { Theme::text_tertiary() }))
                .child(div().min_w_0().truncate().child(SharedString::from(explore::paper_name(&held.paper))))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus);
                }))
                // A paper has no menu, and is not the ground.
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(MapEvent::Pick(Some(Pick::Paper(paper))))));
            nodes.push(chip.with_animation(("explore-paper-in", id), Animation::new(Duration::from_millis(450)).with_easing(ease_out_quint()), move |chip, shown| chip.opacity(shown * chip_fade)).into_any_element());
        }
        // The idea the model is thinking of: a place held for it, where it will come to stand.
        if let Some((x, y)) = ghost {
            nodes.push(div().absolute().left(px((x - least.0) * zoom)).top(px((y - least.1) * zoom)).w(px(node_w)).h(px(node_h)).flex().items_center().gap(px(8. * zoom)).px(px(10. * zoom)).rounded(px(8. * zoom)).bg(Theme::bg_body()).border_1().border_dashed().border_color(Theme::accent())
                .text_size(text_px(12.) * zoom).text_color(Theme::text_tertiary())
                .child(ui::spinner("explore-thinking", 12. * zoom, Theme::accent()))
                .child(div().min_w_0().truncate().child(t("模型正在想一个新思路…")))
                .into_any_element());
        }
        // Before anything is on it, the canvas says what is coming.
        let waiting = (self.run.ideas.is_empty() && ghost.is_none()).then(|| {
            div().absolute().inset_0().flex().items_center().justify_center().gap(px(8.)).text_size(text_px(13.)).text_color(Theme::text_tertiary())
                .when(self.seeding, |d| d.child(ui::spinner("explore-seeding", 13., Theme::accent())).child(t("模型正在提出最初的几个思路…")))
                .when(!self.seeding, |d| d.child(t("画布还是空的：在空白处点右键，写下一个自己的想法，或让模型提一个。")))
        });
        let sheet = div().absolute().left(px(self.pan.0 + least.0 * zoom)).top(px(self.pan.1 + least.1 * zoom)).w(px(own.0 * zoom + 40.)).h(px(own.1 * zoom + 40.)).child(links).children(nodes);
        let moving = self.grab.is_some_and(|grab| grab.moving());
        let weak = cx.entity().downgrade();
        let bounds = self.view.clone();
        let held = self.grab.is_some();
        div()
            .id("explore-canvas")
            .key_context("Explore")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(Theme::bg_sunken())
            .cursor(if moving { CursorStyle::ClosedHand } else { CursorStyle::Arrow })
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_to(this.zoom * ZOOM_STEP, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_to(this.zoom / ZOOM_STEP, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| { (this.follows, this.fit) = (true, true); cx.notify() }))
            // The arrows go along the tree: to the parent, the first idea it opened, the one above or below.
            .on_action(cx.listener(|this, _: &crate::shortcuts::MoveLeft, _, cx| this.step(crate::explore_detail::Step::Left, cx)))
            .on_action(cx.listener(|this, _: &crate::shortcuts::MoveRight, _, cx| this.step(crate::explore_detail::Step::Right, cx)))
            .on_action(cx.listener(|this, _: &crate::shortcuts::MoveUp, _, cx| this.step(crate::explore_detail::Step::Up, cx)))
            .on_action(cx.listener(|this, _: &crate::shortcuts::MoveDown, _, cx| this.step(crate::explore_detail::Step::Down, cx)))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus);
                this.grab = Some(Grab::Ground { from: event.position, pan: this.pan, moving: false });
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, event: &MouseDownEvent, window, cx| this.menu(None, event, window, cx)))
            // Where the view stands in the window, for the pointer; and while the ground is held, the pointer anywhere.
            .child(canvas(move |bounds_now, _, _| bounds.set(bounds_now), move |_, _, window, _| {
                if !held { return }
                let up = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() { let _ = weak.update(cx, |this, cx| this.drag(event.position, event.pressed_button == Some(MouseButton::Left), cx)); }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left { let _ = up.update(cx, |this, cx| this.release(cx)); }
                });
            }).absolute().size_full())
            .child(sheet)
            .children(waiting)
            .when(moving, |d| d.child(div().id("explore-held").absolute().size_full().occlude().cursor_grabbing()))
            .child(self.zoom_bar(cx))
    }
}

/// What the person can do with an exploration.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Something on the canvas was pointed at, or the column of it closed.
    Pick(Option<Pick>),
    /// Hand out no more ideas; those being looked for come back.
    Stop,
    /// Go on: with the queue, or with the first ideas when they did not come.
    Go,
    /// Ask more of the plan: `MORE` further ideas are asked for a new one.
    More,
    Cut(usize, bool),
    Star(usize, bool),
    /// An idea was moved on the canvas by hand: how far it stands from where it is placed.
    Move(usize, (f32, f32)),
    /// Every idea goes back where it is placed.
    Tidy,
    /// The field for an idea of one's own: under that idea, beside the seeds (`Some(None)`), or closed.
    Own(Option<Option<usize>>),
    /// The field for an idea of one's own beside the seeds, to stand at this point of the canvas.
    OwnAt((f32, f32)),
    /// Have the model propose one more idea beside those there are, to stand at this point of the canvas when one is given.
    Think(Option<(f32, f32)>),
    /// Another round from an idea that was looked for: looked for again, and asked what else its papers open.
    Again(usize),
    /// What the field holds goes onto the canvas.
    AddOwn,
    /// Take a paper of the record into the library, or all that are tied to an idea still standing.
    Keep(Option<usize>),
    /// Hand an idea, or the whole canvas, to the conversation: a chip at its box.
    Hand(Option<usize>),
    /// Hand the whole canvas over and ask for the summary.
    Summarize,
    /// The canvas as text, to the clipboard.
    Copy,
    /// The canvas beside the conversation, or closed so the conversation has the page.
    Show(bool),
    /// The conversation folded away so the canvas has its width, or brought back (`explore_detail.rs`).
    Fold(bool),
    /// What the box under the canvas holds while the conversation is folded goes to the conversation, which comes back.
    Ask,
    /// The pointer came onto an idea or a paper (on the canvas, or named in the column beside it), or left it.
    Hover(Pick, bool),
    // What follows is in `explore_library.rs`.
    /// Where a canvas begins, in the place of the one on show: from these papers of the library, or from a direction alone.
    Start(Vec<String>),
    StartOff,
    StartSeeds(usize),
    StartAtOnce(usize),
    /// Not from this paper after all.
    StartWithout(String),
    /// Begin the canvas as it is set.
    Begin,
    /// A canvas the library keeps, in place of the one on show.
    Take(String),
    /// 补全文: take these papers in and look for their open full texts (all that lack one, or the one named).
    Fill(Option<usize>),
    /// 复核: hold the full texts at hand against what was judged from their abstracts (all of them, or the one named).
    Check(Option<usize>),
    /// Open a paper of the canvas where it is held, at the page a sentence stands on.
    Open(usize, Option<usize>, String),
    /// Take the new wording a full text asks for (the idea, the place of the correction), or leave the idea as it is.
    Adopt(usize, usize),
    Leave(usize, usize),
}

/// What came of a step that did not come for a reason of the moment: of an idea, or of a full text held against them.
pub(crate) enum Came {
    Idea(Box<Outcome>),
    Text(explore_check::Outcome),
}

/// How long what did not come for a reason of the moment (the network, a busy service) waits before it is tried
/// again, in seconds: one wait for each time it did not come. Past the last it is written down as it came, failed,
/// and the person's 继续 takes it up.
const WAITS: [u64; 5] = [10, 30, 60, 120, 300];

/// The steps of a run (an idea of 探索, a step of 审稿) that did not come for a reason of the moment and wait to be
/// tried again. In the record they are still at work, so nothing that waits for one goes on without it, and a
/// record read back has them wait (`resumed`).
pub(crate) struct Held<O> {
    /// Each with what came of it, which is put back with it.
    pub waiting: Vec<(usize, O)>,
    /// How many times each did not come.
    tried: HashMap<usize, usize>,
    /// Why the last of them did not.
    pub why: String,
    /// Counts the waits: one that ends after the person stopped or went on wakes nothing.
    turn: usize,
    timed: bool,
}

impl<O> Default for Held<O> {
    fn default() -> Self {
        Held { waiting: vec![], tried: HashMap::new(), why: String::new(), turn: 0, timed: false }
    }
}

impl<O> Held<O> {
    /// A step did not come. Held, it gives the wait to begin when none is under way (how long, and its turn); given
    /// back, it was tried long enough and is to be written down.
    pub fn hold(&mut self, step: usize, why: &str, outcome: O) -> Result<Option<(Duration, usize)>, O> {
        let tried = self.tried.entry(step).or_insert(0);
        if *tried >= WAITS.len() { return Err(outcome) }
        *tried += 1;
        let wait = Duration::from_secs(WAITS[*tried - 1]);
        self.waiting.push((step, outcome));
        self.why = why.to_string();
        if self.timed { return Ok(None) }
        (self.timed, self.turn) = (true, self.turn + 1);
        Ok(Some((wait, self.turn)))
    }

    /// A step came: it has all its tries again.
    pub fn came(&mut self, step: usize) {
        self.tried.remove(&step);
    }

    /// A wait ended: what was held, to be put back, unless the wait is not the one under way.
    pub fn wake(&mut self, turn: usize) -> Vec<(usize, O)> {
        if turn != self.turn || !self.timed { return vec![] }
        self.timed = false;
        std::mem::take(&mut self.waiting)
    }

    /// The person stopped or went on: what was held is put back now, with all its tries again when they went on.
    pub fn let_go(&mut self, forget: bool) -> Vec<(usize, O)> {
        (self.timed, self.turn) = (false, self.turn + 1);
        if forget { self.tried.clear() }
        std::mem::take(&mut self.waiting)
    }
}

/// A library's exploration as the window holds it.
pub(crate) struct Exploring {
    pub run: Exploration,
    pub view: Entity<ExploreView>,
    /// Ideas and full texts handed out and not yet back.
    pub out: usize,
    /// The person stopped it, or it was read back with ideas waiting: nothing is handed out until they go on.
    pub stopped: bool,
    /// The first ideas are being asked for.
    pub seeding: bool,
    /// Why the first ideas did not come.
    pub error: String,
    pub doing: HashMap<usize, String>,
    /// Ideas that could not be looked for (the network) and wait to be tried again.
    pub held: Held<Came>,
    /// Where the papers of the record are held, read in the background (`explore_shelf_read`), and the count of those readings.
    pub shelf: Vec<Option<wisp_core::explore_shelf::OnShelf>>,
    pub shelf_asked: usize,
    /// The round of 复核 last asked for: texts done, asked, and the judgements they correct.
    pub checks: (usize, usize, usize),
    /// The person stopped that round: a text that does not come now is not tried again by itself.
    pub checks_off: bool,
    pub chosen: Option<Pick>,
    /// Closed with its ×: the conversation has the page, and its header brings the canvas back.
    pub away: bool,
    /// The field for an idea of one's own, and where the idea would go (`Do::Own`).
    pub own: Entity<TextInput>,
    pub under: Option<Option<usize>>,
    /// Where on the canvas the idea being written is to stand, when the field was opened by a right click on the ground.
    pub own_at: Option<(f32, f32)>,
    /// One more idea is being asked of the model (`Do::Think`): where it is to stand, or under the rest.
    pub thinking: Option<Option<(f32, f32)>>,
    /// Something was looked for since the window has it: its end is worth saying.
    pub ran: bool,
    pub card_scroll: ScrollHandle,
    _heard: Vec<Subscription>,
}

impl Exploring {
    pub(crate) fn new(mut run: Exploration, window: &mut Window, cx: &mut Context<Workspace>) -> Exploring {
        // Texts asked about before the program was closed are not read by themselves either.
        run.unask_checks();
        let view = cx.new(ExploreView::new);
        let own = cx.new(|cx| TextInput::new("写下你的想法，回车放到画布上", cx));
        let heard = vec![
            cx.subscribe_in(&view, window, |this, _, event: &MapEvent, window, cx| match event {
                MapEvent::Pick(pick) => this.run_explore(Do::Pick(*pick), window, cx),
                MapEvent::Hover(pick, on) => this.run_explore(Do::Hover(*pick, *on), window, cx),
                MapEvent::Moved(id, by) => this.run_explore(Do::Move(*id, *by), window, cx),
                MapEvent::Tidy => this.run_explore(Do::Tidy, window, cx),
                MapEvent::Menu(Some(id), at, _) => this.open_menu(MenuKind::ExploreIdea(*id), *at, cx),
                MapEvent::Menu(None, at, spot) => this.open_menu(MenuKind::ExploreGround(*spot), *at, cx),
            }),
            cx.subscribe_in(&own, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Submit => this.run_explore(Do::AddOwn, window, cx),
                InputEvent::Cancel => this.run_explore(Do::Own(None), window, cx),
                _ => {}
            }),
        ];
        // Read back with ideas waiting, it waits for the person: opening a library asks nothing of a model.
        let stopped = !run.queue().is_empty();
        Exploring { run, view, out: 0, stopped, seeding: false, error: String::new(), doing: HashMap::new(), held: Held::default(), shelf: vec![], shelf_asked: 0, checks: (0, 0, 0), checks_off: false, chosen: None, away: false, own, under: None, own_at: None, thinking: None, ran: false, card_scroll: ScrollHandle::new(), _heard: heard }
    }

    /// Whether it is at work: asking for the first ideas or for one more, looking for some, about to hand the next
    /// out, or waiting to try again what the network kept from coming.
    pub fn busy(&self) -> bool {
        self.seeding || self.thinking.is_some() || self.out > 0 || !self.held.waiting.is_empty() || self.run.checking() > 0 || (!self.stopped && !self.run.queue().is_empty())
    }

    /// The ideas whose branch stands, and of those the ones that were looked for.
    pub fn counts(&self) -> (usize, usize) {
        let standing: Vec<&Idea> = self.run.ideas.iter().filter(|idea| !self.run.is_cut(idea.id)).collect();
        (standing.iter().filter(|idea| matches!(idea.state, State::Checked | State::Unread)).count(), standing.len())
    }

    /// The person asked for something to be looked for. A stop holds back what waits: with nothing waiting and
    /// nothing out it holds nothing, and what is asked now is looked for without 继续 being pressed first.
    fn asked(&mut self) {
        if self.out == 0 && self.run.queue().is_empty() { self.stopped = false }
    }

    /// What was held goes back into the queue.
    fn put_back(&mut self, held: Vec<(usize, Came)>) {
        for (id, came) in held {
            match came {
                Came::Idea(outcome) => {
                    self.doing.remove(&id);
                    self.run.put_back(id, *outcome);
                }
                Came::Text(outcome) => self.run.put_check_back(id - crate::explore_library::TEXTS, outcome),
            }
        }
    }

    /// The papers tied to an idea whose branch stands, or that opened one.
    pub(crate) fn tied(&self) -> Vec<usize> {
        let mut tied: Vec<usize> = self.run.ideas.iter().filter(|idea| !self.run.is_cut(idea.id)).flat_map(|idea| idea.paper.into_iter().chain(idea.links.iter().map(|link| link.paper))).filter(|paper| *paper < self.run.papers.len()).collect();
        tied.sort_unstable();
        tied.dedup();
        tied
    }
}

/// Have an idea stand at a point of the canvas: moved there from where the tree places it and its branch stands.
fn stand_at(run: &mut Exploration, id: usize, spot: (f32, f32)) {
    let Some(placed) = run.layout().into_iter().find(|placed| placed.id == id) else { return };
    let branch = run.idea(id).and_then(|idea| idea.parent).map_or((0., 0.), |parent| run.moved(parent));
    run.move_to(id, (spot.0 - placed.depth as f32 * (NODE.0 + GAP.0) - branch.0, spot.1 - placed.row * (NODE.1 + GAP.1) - branch.1));
}

/// What is being done for an idea, in the few words its node has room for.
fn doing_words(progress: &Progress) -> String {
    match progress {
        Progress::Searching(query) => tf!("检索：{}", "Searching: {}", query.query),
        Progress::Searched(ran) if !ran.error.is_empty() => t("检索没有成功").into(),
        Progress::Searched(ran) => tf!("命中 {} 条，取前 {} 条", "{} hits, the first {} taken", ran.total.map_or("?".to_string(), |n| n.to_string()), ran.got),
        Progress::Judging(hits) => tf!("读 {} 篇摘要…", "Reading {} abstracts…", hits),
        Progress::Opening(_) => t("找全文…").into(),
        Progress::Reading(title) => tf!("读全文：{}", "Reading the full text: {}", title),
    }
}

impl Workspace {
    /// Whether the canvas stands beside the library's conversation.
    pub(crate) fn explore_on_show(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.explore_side.start.is_some() || lib.exploring.as_ref().is_some_and(|ex| !ex.away))
    }

    /// The exploration a library just opened was last left with.
    pub(crate) fn explore_take_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().filter(|lib| lib.exploring.is_none()).and_then(|lib| lib.store.explorations().ok()).and_then(|runs| runs.into_iter().next()) else { return };
        let mut exploring = Exploring::new(run, window, cx);
        // In a library of the person's own 助手 is for more than a canvas begun there once: it is a click away.
        exploring.away = self.lib.as_ref().is_some_and(|lib| !lib.info.draft);
        if let Some(lib) = self.lib.as_mut() { lib.exploring = Some(exploring) }
        self.explore_show(cx);
        self.explore_shelf_read(cx);
    }

    /// From the home page's box: a conversation is made for the keyword, with its canvas, and the first ideas are asked for.
    pub(crate) fn explore_begin(&mut self, keyword: String, setup: Setup, window: &mut Window, cx: &mut Context<Self>) {
        let keyword = ui::one_line(&keyword);
        if keyword.is_empty() { return }
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("探索需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "Exploring needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let info = match wisp_core::libraries::create_draft(&self.root, &keyword) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        let exploring = Exploring::new(Exploration::new(&keyword, crate::explore_library::plan(setup)), window, cx);
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == info.id) else { return };
        lib.exploring = Some(exploring);
        self.explore_seed(cx);
    }

    /// Ask the model for the first ideas, with the papers of the library they may come of beside the question.
    pub(crate) fn explore_seed(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let libraries = self.libraries.clone();
        let Some(lib) = self.lib.as_mut() else { return };
        let (library, here) = (lib.info.id.clone(), lib.info.clone());
        let Some(ex) = lib.exploring.as_mut() else { return };
        (ex.seeding, ex.stopped, ex.ran) = (true, false, true);
        ex.error.clear();
        let (id, run) = (ex.run.id.clone(), ex.run.clone());
        let work = cx.background_executor().spawn(async move {
            let starts = explore::starts(&Shelf::new(&libraries, &here), &run);
            let prompt = run.seed_prompt_from(&starts, !run.from.is_empty());
            ai::talk_request(&profile, explore::SYSTEM, &[&prompt]).and_then(|request| wisp_net::complete(request, profile.protocol)).map(|reply| (reply, starts))
        });
        cx.spawn(async move |this, cx| {
            let reply = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(ex) = this.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == id) else { return };
                ex.seeding = false;
                if let Err(error) = reply.and_then(|(reply, starts)| ex.run.take_seeds_from(&reply, &starts)) { ex.error = error }
                this.explore_pump(cx);
            }));
        }).detach();
        self.explore_keep(cx);
    }

    /// Ask the model for one more idea beside those there are, to stand at `spot` of the canvas when one is given.
    /// It is the person's ask, so it is made whether the queue is stopped or not; one is asked for at a time.
    fn explore_think(&mut self, spot: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        if let Some(missing) = profile.missing() {
            return self.fail(tf!("探索需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "Exploring needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let Some(lib) = self.lib.as_mut() else { return };
        let library = lib.info.id.clone();
        let Some(ex) = lib.exploring.as_mut().filter(|ex| !ex.seeding && ex.thinking.is_none()) else { return };
        (ex.thinking, ex.ran) = (Some(spot), true);
        if spot.is_some() { ex.view.update(cx, |view, _| view.stay()) }
        let (id, prompt, known) = (ex.run.id.clone(), ex.run.another_prompt(), ex.run.clone());
        let work = cx.background_executor().spawn(async move {
            let ask = || ai::talk_request(&profile, explore::SYSTEM, &[&prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
            // An answer that gives nothing new to look for is asked for once more, as an idea's answers are.
            ask().and_then(|reply| if known.clone().take_another(&reply).is_ok() { Ok(reply) } else { ask() })
        });
        cx.spawn(async move |this, cx| {
            let reply = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(ex) = this.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == id) else { return };
                ex.thinking = None;
                ex.asked();
                match reply.and_then(|reply| ex.run.take_another(&reply)) {
                    Ok(idea) => {
                        if let Some(spot) = spot { stand_at(&mut ex.run, idea, spot) }
                        // What was asked for is shown, unless the person is reading something else by now.
                        if ex.chosen.is_none() { ex.chosen = Some(Pick::Idea(idea)) }
                        // The first ideas did not come, and this one did: the canvas has its start.
                        ex.error.clear();
                    }
                    Err(error) => this.fail(tf!("没有得到新的思路：{}", "No new idea came: {}", crate::i18n::reasons(&error)), cx),
                }
                this.explore_pump(cx);
            }));
        }).detach();
        self.explore_show(cx);
    }

    /// Hand ideas to the background while the queue has some and fewer than the plan's `at_once` are out, and keep the
    /// record. The full texts the person asked to have held against the ideas go before them.
    pub(crate) fn explore_pump(&mut self, cx: &mut Context<Self>) {
        self.explore_hand_checks(cx);
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let libraries = self.libraries.clone();
        let Some(lib) = self.lib.as_mut() else { return };
        let (library, here) = (lib.info.id.clone(), lib.info.clone());
        let Some(ex) = lib.exploring.as_mut() else { return };
        let mut jobs = vec![];
        while !ex.stopped && !ex.seeding && ex.out + jobs.len() < ex.run.plan.at_once.max(1) {
            let Some(job) = ex.run.next_job() else { break };
            jobs.push(job);
        }
        ex.out += jobs.len();
        if !jobs.is_empty() { ex.ran = true }
        let run = ex.run.id.clone();
        for job in jobs {
            let id = job.idea;
            ex.doing.insert(id, t("开始检索…").into());
            let (said, heard) = async_channel::unbounded::<Progress>();
            let (profile, libraries, here) = (profile.clone(), libraries.clone(), here.clone());
            let work = cx.background_executor().spawn(async move {
                // What a library holds is read before an open text is looked for, and its papers stand beside the databases'.
                let shelf = Shelf::new(&libraries, &here);
                let own = |query: &str, limit: usize| (!shelf.is_empty()).then(|| shelf.search(query, limit));
                let fetch = |url: &str| wisp_net::get_text(url);
                let download = |url: &str| wisp_net::download(url);
                let pages = |paper: &Paper| shelf.text(paper).or_else(|| explore::open_pages(paper, &fetch, &download));
                let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
                let report = |progress: Progress| { let _ = said.try_send(progress); };
                explore::work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &own }, &report)
            });
            // What is being done for it, as it is said: on the node while the canvas is on show, kept for it when it is not.
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                while let Ok(progress) = heard.recv().await {
                    if this.update(cx, |this, cx| this.explore_heard(&at, &of, id, &progress, cx)).is_err() { break }
                }
            }).detach();
            let (at, of) = (library.clone(), run.clone());
            cx.spawn(async move |this, cx| {
                let outcome = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.explore_back(&of, id, outcome, cx)));
            }).detach();
        }
        self.explore_keep(cx);
    }

    /// A step of the work on an idea was said, for the library on show or one left at work.
    fn explore_heard(&mut self, library: &str, run: &str, id: usize, progress: &Progress, cx: &mut Context<Self>) {
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| self.parked.iter_mut().find(|lib| lib.info.id == library));
        let Some(ex) = lib.and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run) else { return };
        if ex.run.idea(id).is_some_and(|idea| idea.state == State::Working) { ex.doing.insert(id, doing_words(progress)); }
        let (view, shown, doing, chosen, seeding, thinking) = (ex.view.clone(), ex.run.clone(), ex.doing.clone(), ex.chosen, ex.seeding, ex.thinking);
        view.update(cx, |view, cx| {
            let kept = std::mem::take(&mut view.kept);
            view.set(shown, doing, chosen, kept, seeding, thinking, cx)
        });
    }

    /// An idea came back: what was found goes into the record, and the next ideas are handed out.
    fn explore_back(&mut self, run: &str, id: usize, outcome: Outcome, cx: &mut Context<Self>) {
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run) else { return };
        ex.out = ex.out.saturating_sub(1);
        ex.doing.remove(&id);
        // Not looked for because the network or the service was not there: that says nothing of the idea. It waits and
        // is tried again; stopped, it waits for the person.
        let outcome = match outcome.unreached().map(String::from) {
            Some(_) if ex.stopped => {
                ex.run.put_back(id, outcome);
                return self.explore_keep(cx);
            }
            Some(why) => match self.explore_hold(run, id, &why, Came::Idea(Box::new(outcome)), cx) {
                Some(Came::Idea(outcome)) => *outcome,
                _ => return self.explore_pump(cx),
            },
            None => outcome,
        };
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()) else { return };
        ex.held.came(id);
        let papers = ex.run.papers.len();
        ex.run.finish(id, outcome);
        let more = ex.run.papers.len() > papers;
        self.explore_pump(cx);
        if more { self.explore_shelf_read(cx) }
    }

    /// A step that did not come for a reason of the moment is held, and the wait begun when none is under way. It is
    /// given back when it was tried long enough, to be written down as it came.
    pub(crate) fn explore_hold(&mut self, run: &str, step: usize, why: &str, came: Came, cx: &mut Context<Self>) -> Option<Came> {
        let lib = self.lib.as_mut()?;
        let library = lib.info.id.clone();
        let ex = lib.exploring.as_mut()?;
        match ex.held.hold(step, why, came) {
            Ok(wait) => {
                if step < crate::explore_library::TEXTS { ex.doing.insert(step, t("没有查成，等一会儿再试").into()); }
                if let Some((wait, turn)) = wait {
                    let run = run.to_string();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.explore_wake(&run, turn, cx)));
                    }).detach();
                }
                None
            }
            Err(came) => Some(came),
        }
    }

    /// The wait for the network is over: what was held goes back into the queue and is handed out again.
    fn explore_wake(&mut self, run: &str, turn: usize, cx: &mut Context<Self>) {
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run) else { return };
        let back = ex.held.wake(turn);
        if back.is_empty() { return }
        ex.put_back(back);
        self.explore_pump(cx);
    }

    /// Keep the record in the library as it stands, and draw it.
    pub(crate) fn explore_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(ex) = lib.exploring.as_ref() else { return };
        if let Err(err) = lib.store.save_exploration(&ex.run) { self.fail(format!("{err:#}"), cx) }
        self.explore_show(cx);
    }

    /// Give the canvas the record as it stands.
    pub(crate) fn explore_show(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(ex) = lib.exploring.as_ref() else { return };
        // A paper of the record the library holds, told as an import tells it.
        let kept: Vec<bool> = ex.run.papers.iter().map(|held| {
            let mut paper = held.paper.clone();
            paper.normalize();
            lib.store.existing_paper(&paper).ok().flatten().is_some()
        }).collect();
        let (view, shown, doing, chosen, seeding, thinking) = (ex.view.clone(), ex.run.clone(), ex.doing.clone(), ex.chosen, ex.seeding, ex.thinking);
        view.update(cx, |view, cx| view.set(shown, doing, chosen, kept, seeding, thinking, cx));
        cx.notify();
    }

    pub(crate) fn run_explore(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_explore_library(&what, window, cx) { return }
        // Where a canvas begins has the fold button too, before there is a canvas.
        if let Do::Fold(folded) = what { return self.explore_fold(folded, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(ex) = lib.exploring.as_mut() else { return };
        match what {
            Do::Pick(pick) => {
                // A file given to a paper meanwhile is seen when the papers are looked at.
                if matches!(pick, Some(Pick::Papers | Pick::Paper(_))) { cx.defer_in(window, |this, _, cx| this.explore_shelf_read(cx)) }
                if ex.chosen != pick { ex.card_scroll = ScrollHandle::new() }
                ex.chosen = pick;
                // A row clicked is gone from the column with what it named: its mark goes with it.
                lib.explore_side.hover = None;
                ex.view.update(cx, |view, cx| view.mark(None, cx));
            }
            Do::Stop => {
                ex.stopped = true;
                let held = ex.held.let_go(false);
                ex.put_back(held);
                ex.run.unask_checks();
                ex.checks_off = true;
            }
            Do::Go => {
                ex.stopped = false;
                if ex.run.ideas.is_empty() && !ex.seeding { return self.explore_seed(cx) }
                // What waits for the network is tried now, and what did not come is looked for again.
                let held = ex.held.let_go(true);
                ex.put_back(held);
                ex.run.retry();
                return self.explore_pump(cx);
            }
            Do::More => {
                ex.run.extend(MORE);
                ex.stopped = false;
                return self.explore_pump(cx);
            }
            Do::Cut(id, cut) => ex.run.cut(id, cut),
            Do::Move(id, by) => ex.run.move_to(id, by),
            Do::Tidy => { ex.run.tidy(); }
            Do::Star(id, starred) => {
                if starred { ex.asked() }
                ex.run.star(id, starred);
                // A star on an idea that was only looked for is going on from it.
                return self.explore_pump(cx);
            }
            Do::Again(id) => {
                ex.asked();
                if !ex.run.again(id) { return }
                return self.explore_pump(cx);
            }
            Do::Adopt(id, at) => {
                ex.asked();
                if !ex.run.adopt(id, at) { return }
                return self.explore_pump(cx);
            }
            Do::Leave(id, at) => { ex.run.leave(id, at); }
            Do::Think(spot) => return self.explore_think(spot, cx),
            Do::Own(under) => {
                (ex.under, ex.own_at) = (under, None);
                if under.is_some() { ex.own.read(cx).focus(window) } else { window.focus(&ex.view.focus_handle(cx)) }
            }
            Do::OwnAt(spot) => {
                (ex.under, ex.own_at) = (Some(None), Some(spot));
                ex.own.read(cx).focus(window);
            }
            Do::AddOwn => {
                let words = ex.own.read(cx).text().trim().to_string();
                let Some(under) = ex.under.take() else { return };
                let spot = ex.own_at.take();
                ex.own.update(cx, |input, cx| input.set_text("", cx));
                ex.asked();
                let Some(id) = ex.run.add_own(under, "", &words) else { return cx.notify() };
                if let Some(spot) = spot {
                    stand_at(&mut ex.run, id, spot);
                    ex.view.update(cx, |view, _| view.stay());
                }
                ex.chosen = Some(Pick::Idea(id));
                return self.explore_pump(cx);
            }
            Do::Keep(paper) => {
                let wanted: Vec<Paper> = paper.map_or_else(|| ex.tied(), |paper| vec![paper]).into_iter().filter_map(|n| ex.run.papers.get(n).map(|held| held.paper.clone())).collect();
                let mut said = String::new();
                if !self.change(cx, |lib| {
                    let taken = lib.store.import_records(wanted)?;
                    said = match (taken.added.len(), taken.skipped.len()) {
                        (0, _) => t("这些文献已经在这里了。").to_string(),
                        (added, 0) => tn!("收进了 {n} 篇文献。", "{n} taken in.", added, "paper"),
                        (added, held) => tf!("收进了 {} 篇，另有 {} 篇已经在这里。", "{} taken in; {} were here already.", added, held),
                    };
                    Ok(())
                }) { return }
                self.say(said, cx);
                self.explore_shelf_read(cx);
                return self.explore_show(cx);
            }
            Do::Hand(idea) => {
                let text = idea.map_or_else(|| ex.run.record_named(), |id| ex.run.about_named(id));
                if text.is_empty() { return }
                // What is handed to a folded conversation is seen arriving there: it comes back.
                self.explore_chat_back(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                lib.library_chat.input.read(cx).focus(window);
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Do::Summarize => {
                let text = ex.run.record_named();
                self.explore_chat_back(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                lib.library_chat.input.update(cx, |input, cx| input.set_text(t("汇总这次探索：最值得做的几个思路（各自读过的文献做到了哪里、没做什么、第一步做什么、最可能失败在哪里），放下的思路和原因，以及哪些还没有查到。"), cx));
                self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
                return self.ask_library(cx);
            }
            Do::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(ex.run.record()));
                return self.say(t("画布已作为大纲复制。"), cx);
            }
            Do::Show(show) => {
                ex.away = !show;
                return cx.notify();
            }
            Do::Ask => return self.explore_ask(window, cx),
            Do::Hover(pick, on) => return self.explore_hover(pick, on, cx),
            // Done above, or in `explore_library.rs`.
            _ => return,
        }
        self.explore_keep(cx);
    }

    /// The menu of a right click on the canvas. On the ground: an idea made where the click was, the model's or the
    /// person's. On an idea: another round from it, and what the column's head icons do, by the same names.
    pub(crate) fn explore_menu(&self, kind: &MenuKind) -> (Vec<MenuItem>, Vec<usize>) {
        let item = |label: &str, cmd: Do| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd: Cmd::Explore(cmd) };
        let (mut items, mut breaks) = (vec![], vec![]);
        let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) else { return (items, breaks) };
        match kind {
            MenuKind::ExploreGround(spot) => {
                // One is asked for at a time, and not while the first are.
                if !ex.seeding && ex.thinking.is_none() { items.push(item(t("让模型再提一个思路"), Do::Think(Some(*spot)))) }
                items.push(item(t("写一个自己的想法"), Do::OwnAt(*spot)));
            }
            MenuKind::ExploreIdea(id) => {
                let Some(idea) = ex.run.idea(*id) else { return (items, breaks) };
                let cut = ex.run.is_cut(*id);
                if !cut && idea.state == State::Checked { items.push(item(t("再展开一轮"), Do::Again(*id))) }
                items.push(item(t("在它之下写一个自己的想法"), Do::Own(Some(Some(*id)))));
                breaks.push(items.len());
                items.push(item(if idea.starred { t("取消星标") } else { t("加星") }, Do::Star(*id, !idea.starred)));
                if !cut || idea.cut { items.push(item(if idea.cut { t("恢复这一支") } else { t("剪掉这一支") }, Do::Cut(*id, !idea.cut))) }
                breaks.push(items.len());
                items.push(item(t("把这个思路交给对话"), Do::Hand(Some(*id))));
            }
            _ => {}
        }
        (items, breaks)
    }

    /// The assistant's page with the canvas beside the conversation: the conversation at the left, the canvas, which
    /// is what is looked at, with the rest of the page; over the conversation where both do not fit side by side.
    pub(crate) fn render_with_exploration(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_explore_page(width, window, cx)
    }

    /// A column of its own beside the library's conversation (the canvas, the report of 审稿 in `referee.rs`): the
    /// conversation at the left, the column with the rest of the page and the edge between them to drag; over the
    /// conversation where both do not fit side by side.
    pub(crate) fn render_beside_conversation(&mut self, width: f32, canvas: Div, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let stacked = width < STACK_UNDER;
        let chat_width = if stacked { width } else { self.explore_chat_width(width) };
        let chat = self.render_chat(Talk::Library, window, cx);
        if stacked {
            return div().id("explore-page").flex().flex_col().size_full()
                .child(div().flex().flex_none().w(px(width)).h(relative(0.54)).overflow_hidden().border_b_1().border_color(Theme::line()).child(canvas))
                .child(div().flex_1().min_h_0().w(px(width)).overflow_hidden().child(chat))
                .into_any_element();
        }
        // The edge between the two: drag it to give either more room, click it twice for the widths they came with.
        let held = self.resizing == Some(Edge::Canvas);
        let between = div()
            .id("explore-edge")
            .group("explore-edge")
            .absolute()
            .top_0()
            .left(px(chat_width - 4.))
            .w(px(9.))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    this.resizing = None;
                    this.settings.explore_chat_width = 0.;
                    this.save_settings(cx);
                } else {
                    this.resizing = Some(Edge::Canvas);
                }
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().w(px(2.)).h_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover("explore-edge", |s| s.bg(Theme::accent().opacity(0.5)))));
        div()
            .id("explore-page")
            .relative()
            .flex()
            .size_full()
            // Widths in pixels for both: a conversation that shares the row is measured wider than it is drawn.
            .child(div().flex_none().w(px(chat_width)).h_full().overflow_hidden().child(chat))
            .child(div().relative().flex().flex_none().w(px(width - chat_width)).h_full().border_l_1().border_color(Theme::line()).child(ui::strip_cap(Theme::bg_body())).child(canvas))
            .child(between)
            .into_any_element()
    }

    /// How wide the column beside the conversation is, of a page this wide: all of it where the two are stacked.
    pub(crate) fn beside_width(&self, page: f32) -> f32 {
        if page < STACK_UNDER { page } else { page - self.explore_chat_width(page) }
    }

    /// How wide the conversation stands beside the canvas, of a page this wide: as the person left the edge between
    /// them, or a little over a third; neither is pushed under what it is read or looked at in.
    pub(crate) fn explore_chat_width(&self, page: f32) -> f32 {
        let own = if self.settings.explore_chat_width > 0. { self.settings.explore_chat_width } else { (page * 0.36).clamp(360., 500.) };
        own.min(page - CANVAS_MIN).max(CHAT_MIN.min(page * 0.5))
    }

    /// The edge between the conversation and the canvas is being dragged: the conversation reaches from the page's left edge to the pointer.
    pub fn drag_canvas(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.resizing != Some(Edge::Canvas) { return }
        if event.pressed_button != Some(MouseButton::Left) { return self.end_drag(cx) }
        // Beside 核查's column the conversation stands right of the rail it folds to.
        let left = self.sidebar_width(window) + if self.audit_has_page() { crate::audit_desk::RAIL_W } else { 0. };
        let page = f32::from(window.viewport_size().width) - self.detail_width(window) - left - self.explore_detail_drawn();
        let width = (f32::from(event.position.x) - left).min(page - CANVAS_MIN).max(CHAT_MIN.min(page * 0.5));
        if (width - self.settings.explore_chat_width).abs() < 0.5 { return }
        self.settings.explore_chat_width = width;
        cx.notify();
    }

    /// The canvas's column: its head, the canvas, what comes next on it, the field for an idea of one's own, and the
    /// box that asks a folded conversation.
    pub(crate) fn render_exploration(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Some(start) = self.render_explore_start(window, cx) { return start }
        let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) else { return div() };
        let (looked, standing) = ex.counts();
        let busy = ex.busy();
        let state = if ex.seeding {
            t("正在提出思路").to_string()
        } else if ex.stopped && ex.out > 0 {
            t("正在停下：等正在查的做完").to_string()
        } else if !ex.held.waiting.is_empty() {
            tn!("{n} 个思路没有查成，等着再试", "{n} did not come and will be tried again", ex.held.waiting.len(), "idea")
        } else if ex.thinking.is_some() && ex.out == 0 {
            t("模型正在想一个新思路").to_string()
        } else if ex.run.checking() > 0 {
            tf!("正在读全文复核：{} / {}", "Checking against the full texts: {} of {}", ex.checks.0, ex.checks.1)
        } else if busy {
            tf!("思路 {} · 查过 {} · 正在查 {}", "{} ideas · {} looked for · {} under way", standing, looked, ex.out)
        } else if ex.stopped && !ex.run.queue().is_empty() {
            tf!("思路 {} · 查过 {} · 已停下", "{} ideas · {} looked for · stopped", standing, looked)
        } else {
            tf!("思路 {} · 文献 {}", "{} ideas · {} papers", standing, ex.tied().len())
        };
        let waiting = !ex.run.queue().is_empty();
        // What stop and go are about: the queue. One more idea being asked for is neither stopped nor in their way.
        let running = ex.out > 0 || ex.run.checking() > 0 || !ex.held.waiting.is_empty() || (!ex.stopped && waiting);
        let failed = ex.run.failed().len();
        let listed = ex.chosen == Some(Pick::Papers);
        // More can be asked of the plan once it is used up and something was only looked for.
        let more = !busy && ex.run.left() == 0 && ex.run.ideas.iter().any(|idea| idea.state == State::Checked && !idea.asked && !ex.run.is_cut(idea.id));
        let act = |id: &'static str, icon: &'static str, tip: String, cmd: Do, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), tip).on_click(this.on(Cmd::Explore(cmd), cx));
        let head = ui::column_head()
            .child(ui::icon("git-branch", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ex.run.keyword.clone())))
                .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(state)))
            .when(running && !ex.seeding, |d| d.child(act("explore-stop", "pause", t("停下：正在查的做完，不再查下一个").into(), Do::Stop, self, cx)))
            .when(!running && !ex.seeding && (waiting || failed > 0 || (ex.run.ideas.is_empty() && !ex.error.is_empty())), |d| d.child(act("explore-go", "play", if failed > 0 && !waiting { t("把没有查成的再查一次").into() } else { t("继续").into() }, Do::Go, self, cx)))
            .child(act("explore-own", "pen-line", t("写一个自己的想法").into(), Do::Own(Some(None)), self, cx))
            // The papers as a list: what the libraries hold of them, the full texts, and taking them in.
            .when(!ex.run.papers.is_empty(), |d| d.child(ui::icon_action("explore-papers", "library", if listed { Theme::accent() } else { Theme::text_secondary() }, t("画布上的文献：库里有哪些、补全文、读全文复核")).on_click(self.on(Cmd::Explore(Do::Pick((!listed).then_some(Pick::Papers))), cx))))
            .when(!ex.run.ideas.is_empty(), |d| d.child(act("explore-hand", "quote", t("把整张画布交给对话").into(), Do::Hand(None), self, cx)).child(act("explore-copy", "copy", t("复制为大纲").into(), Do::Copy, self, cx)))
            // Where the conversation is folded away and brought back: at the head's end, which stays put however the page is arranged.
            .child(div().flex_none().w(px(6.)))
            .child(act("explore-start-new", "plus", t("另起一张画布，或打开这里以前的画布").into(), Do::Start(vec![]), self, cx))
            .child(self.explore_fold_button(cx))
            .child(act("explore-close", "x", t("收起画布，只留对话").into(), Do::Show(false), self, cx));
        // What comes next, where the canvas ends: said once the queue is through, or when the first ideas did not come.
        let next = if !ex.error.is_empty() {
            Some(div().child(ui::error_line(&ex.error)).child(ui::secondary_button("explore-retry", t("再试一次")).on_click(self.on(Cmd::Explore(Do::Go), cx))))
        } else if !ex.held.waiting.is_empty() {
            // Why it waits, and the way not to: it tries again by itself, at longer and longer waits.
            Some(div().child(ui::error_line(&crate::i18n::reasons(&ex.held.why)).max_w(px(420.))).child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("过一会儿自动再试。"))).child(ui::secondary_button("explore-now", t("现在再试")).on_click(self.on(Cmd::Explore(Do::Go), cx))))
        } else if !busy && !waiting && failed > 0 {
            Some(div().child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(tn!("{n} 个思路没有查成。", "{n} could not be looked for.", failed, "idea")))
                .child(ui::secondary_button("explore-again", t("再试一次")).on_click(self.on(Cmd::Explore(Do::Go), cx)))
                .child(ui::secondary_button("explore-summarize", t("让助手汇总")).on_click(self.on(Cmd::Explore(Do::Summarize), cx))))
        } else if !busy && !waiting && looked > 0 {
            // What rests on abstracts alone comes before a summary of it: the list says which texts are here and which are not.
            let sorted = ex.sorted();
            let texts = if !sorted.ready.is_empty() { Some(tn!("{n} 篇有全文还没复核", "{n} to check", sorted.ready.len(), "paper")) } else if !sorted.lacking.is_empty() { Some(tn!("{n} 篇只读过摘要", "{n} by abstract only", sorted.lacking.len(), "paper")) } else { None };
            Some(div()
                .when(texts.is_none(), |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("都查过了。"))))
                .children(texts.filter(|_| !listed).map(|words| ui::secondary_button("explore-texts", words).tooltip(ui::tip(t("看这些文献：补全文，或读全文复核"))).on_click(self.on(Cmd::Explore(Do::Pick(Some(Pick::Papers))), cx))))
                .child(ui::secondary_button("explore-summarize", t("让助手汇总")).on_click(self.on(Cmd::Explore(Do::Summarize), cx)))
                .when(more, |d| d.child(ui::secondary_button("explore-more-here", tf!("再展开 {} 个", "{} more", MORE)).on_click(self.on(Cmd::Explore(Do::More), cx)))))
        } else {
            None
        };
        // It ends before the bar that sizes the canvas, going on under itself where the canvas is narrow.
        let next = next.map(|row| div().absolute().left(px(10.)).right(px(160.)).bottom(px(10.)).flex().child(row.on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation()).min_w_0().flex().flex_wrap().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(8.)).bg(Theme::bg_body()).border_1().border_color(Theme::line())));
        let own = ex.under.map(|under| {
            let under_words = match under.and_then(|id| ex.run.idea(id)) {
                Some(idea) => tf!("接在 I{} 之下", "Under I{}", idea.id),
                None => t("新的起点").to_string(),
            };
            div().flex().flex_none().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_body())
                .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(under_words))
                .child(div().flex_1().min_w_0().child(ui::field(&ex.own, window, cx)))
                .child(ui::icon_action("explore-own-close", "x", Theme::text_tertiary(), t("不写了")).on_click(self.on(Cmd::Explore(Do::Own(None)), cx)))
        });
        let view = ex.view.clone();
        let ask = self.explore_ask_box(window, cx);
        div().flex().flex_col().size_full().bg(Theme::bg_body())
            .child(head)
            .child(div().relative().flex_1().min_h_0().child(view).children(next))
            .children(own)
            .children(ask)
    }

    /// What the column beside the canvas says of what is pointed at (`explore_detail.rs` draws the column): its head's
    /// words and icons, and under them an idea with the way to it, where it came from, what was read for it and what
    /// it opened, or a paper with the ideas it is tied to.
    pub(crate) fn explore_detail_parts(&self, cx: &mut Context<Self>) -> Option<(Div, Vec<AnyElement>)> {
        let ex = self.lib.as_ref()?.exploring.as_ref()?;
        let run = &ex.run;
        let caption = |words: &str| ui::caption(SharedString::from(words.to_string())).pt(px(6.));
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text());
        let quoted = |d: Div| d.pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary());
        let act = |id: SharedString, icon: &'static str, color: Hsla, tip: String, cmd: Do, cx: &mut Context<Self>| ui::icon_action(id, icon, color, tip).on_click(self.on(Cmd::Explore(cmd), cx));
        let close = act("explore-card-close".into(), "x", Theme::text_tertiary(), t("收起").into(), Do::Pick(None), cx);
        // The column's head: what is pointed at by its number, and what can be done with it.
        let label = |kind: &str, number: String| div().flex_1().min_w_0().flex().items_baseline().gap(px(6.)).child(div().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(number)).child(div().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(SharedString::from(t(kind).to_string())));
        let title = |key: String, words: String, this: &Self, cx: &mut Context<Self>| this.selectable(key, words, cx).text_size(text_px(16.)).line_height(text_px(24.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).into_any_element();
        let mut rows: Vec<AnyElement> = vec![];
        let head;
        match ex.chosen? {
            Pick::Papers => return self.explore_papers_parts(cx),
            Pick::Idea(id) => {
                let idea = run.idea(id)?;
                let cut = run.is_cut(id);
                let own_cut = idea.cut;
                head = div().flex_1().min_w_0().flex().items_center().gap(px(4.)).child(label("思路", format!("I{id}")))
                    .child(act("explore-card-star".into(), "star", if idea.starred { Theme::star() } else { Theme::text_secondary() }, if idea.starred { t("取消星标").to_string() } else if idea.asked { t("加星：汇总时优先").to_string() } else { t("加星：排到最前，并从它继续展开").to_string() }, Do::Star(id, !idea.starred), cx))
                    .when(!cut || own_cut, |d| d.child(act("explore-card-cut".into(), if own_cut { "undo-2" } else { "scissors" }, Theme::text_secondary(), if own_cut { t("恢复这一支").to_string() } else { t("剪掉这一支：它和由它引出的思路不再往下查").to_string() }, Do::Cut(id, !own_cut), cx)))
                    .child(act("explore-card-own".into(), "pen-line", Theme::text_secondary(), t("在它之下写一个自己的想法").into(), Do::Own(Some(Some(id))), cx))
                    .child(act("explore-card-hand".into(), "quote", Theme::text_secondary(), t("把这个思路交给对话").into(), Do::Hand(Some(id)), cx))
                    .child(close);
                rows.push(title(format!("explore-title-{id}"), idea.title.clone(), self, cx));
                // The way to it from its seed, each idea and the paper that opened the next, to point at.
                if idea.parent.is_some() { rows.push(self.explore_way_line(id, cx)) }
                if cut && !own_cut { rows.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("它上游的思路被剪掉了：恢复那一支，这里才会接着查。")).into_any_element()) }
                if idea.statement != idea.title { rows.push(body(self.selectable(format!("explore-statement-{id}"), idea.statement.clone(), cx)).into_any_element()) }
                // Where it came from.
                if let Some(parent) = idea.parent.and_then(|parent| run.idea(parent)) {
                    match idea.paper.and_then(|paper| run.papers.get(paper).map(|held| (paper, held))) {
                        Some((paper, held)) => {
                            let from = tf!("由 I{} 读 {} 的{}想到", "From I{}, reading {} ({})", parent.id, explore::paper_name(&held.paper), if idea.basis == Basis::Fulltext { t("全文") } else { t("摘要") });
                            rows.push(caption(t("来历")).into_any_element());
                            rows.push(div().flex().items_center().flex_wrap().gap(px(6.)).text_size(text_px(12.5)).text_color(Theme::text_secondary())
                                .child(self.explore_named(div().id(("explore-from", id)).child(from), Pick::Paper(paper), cx))
                                .when(idea.far, |d| d.child(ui::chip(t("离开了原来的方向"), Theme::accent(), Theme::accent_soft())))
                                .into_any_element());
                            rows.push(quoted(self.selectable(format!("explore-spark-{id}"), idea.spark.clone(), cx)).into_any_element());
                            rows.push(self.explore_found(format!("explore-spark-found-{id}"), paper, idea.spark_found, idea.spark_page, &idea.spark, cx));
                        }
                        None => rows.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("你在 I{} 之下写的。", "Written by you under I{}.", parent.id)).into_any_element()),
                    }
                } else if let Some((paper, held)) = idea.paper.and_then(|paper| run.papers.get(paper).map(|held| (paper, held))) {
                    // A first idea a paper of the person's own opened.
                    rows.push(caption(t("来历")).into_any_element());
                    rows.push(self.explore_named(div().id(("explore-from", id)).text_size(text_px(12.5)).child(tf!("起点：由你文献库里的 {} 想到", "A start: from {} in your library", explore::paper_name(&held.paper))), Pick::Paper(paper), cx).into_any_element());
                    rows.push(quoted(self.selectable(format!("explore-spark-{id}"), idea.spark.clone(), cx)).into_any_element());
                    rows.push(self.explore_found(format!("explore-spark-found-{id}"), paper, idea.spark_found, idea.spark_page, &idea.spark, cx));
                } else {
                    rows.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(if idea.basis == Basis::Own { t("你写的。") } else { t("起点：查文献之前由模型提出。") }).into_any_element());
                }
                // What the model made of it: a remark, not a decision.
                // An idea going another round still says what the last one read.
                let again = idea.known() == State::Checked;
                match idea.state {
                    State::Waiting => rows.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(if again && idea.queries.is_empty() { t("改了说法，排队重新查：下面是按原来的说法查到的。") } else if again { t("排队，等着再展开一轮：再查一遍，看它的文献还能引出什么。") } else { t("还在排队，没有查过文献。") }).into_any_element()),
                    State::Working => rows.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(if again && idea.queries.is_empty() { t("正在按新的说法检索和阅读：下面是按原来的说法查到的。") } else { t("正在检索和阅读。") }).into_any_element()),
                    State::Unread | State::Checked => {}
                }
                // The last word first: the full texts read since, the latest before the others: what stands, what does not, and the words the idea might take.
                let said = self.explore_corrections(id, None, cx);
                if !said.is_empty() {
                    rows.push(caption(t("读全文复核")).into_any_element());
                    rows.extend(said);
                }
                if matches!(idea.state, State::Unread | State::Checked) || (again && !idea.verdict.is_empty()) {
                    // A text that corrected something is later than what was made of the abstracts.
                    let corrected = idea.corrections.iter().any(|said| !said.past && said.changes());
                    rows.push(caption(if corrected { t("复核之前，模型的看法") } else { t("读过文献之后，模型的看法") }).into_any_element());
                    rows.push(body(self.selectable(format!("explore-verdict-{id}"), idea.verdict.clone(), cx)).into_any_element());
                }
                if !idea.links.is_empty() { rows.push(caption(t("连着的文献")).into_any_element()) }
                // What counts is whether each sentence was found in the text; the roles are the model's.
                if !idea.links.is_empty() { rows.push(evidence_line(idea).into_any_element()) }
                for (role, links) in by_role(idea) {
                    rows.push(div().pt(px(4.)).flex().items_center().gap(px(6.)).child(ui::chip(t(role_label(role)), Theme::text_secondary(), Theme::bg_sunken())).child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(links.len().to_string())).into_any_element());
                    for n in links {
                        let link = &idea.links[n];
                        let Some(held) = run.papers.get(link.paper) else { continue };
                        let paper = link.paper;
                        // Its role is the full text's by now; the note and the sentence are still the abstract's.
                        let corrected = !link.role.of_fulltext() && idea.corrections.iter().any(|said| said.paper == paper && !said.past && said.was != said.now);
                        rows.push(div().flex().flex_col().gap(px(3.)).py(px(2.)).pl(px(10.))
                            .child(self.explore_named(div().id(("explore-link", id * 100 + n)).text_size(text_px(12.5)).truncate().child(SharedString::from(format!("P{} {} · {}", paper + 1, explore::paper_name(&held.paper), ui::one_line(&held.paper.title)))), Pick::Paper(paper), cx))
                            .when(corrected, |d| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("当时看摘要说的："))))
                            .when(!link.note.is_empty(), |d| d.child(self.selectable(format!("explore-note-{id}-{n}"), link.note.clone(), cx).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())))
                            .when(!link.quote.is_empty(), |d| d.child(quoted(self.selectable(format!("explore-quote-{id}-{n}"), link.quote.clone(), cx))).child(self.explore_found(format!("explore-found-{id}-{n}"), paper, link.found, link.page, &link.quote, cx)))
                            .into_any_element());
                    }
                }
                // What it opened: the way down the tree.
                let opened: Vec<&Idea> = run.ideas.iter().filter(|child| child.parent == Some(id)).collect();
                if !opened.is_empty() { rows.push(caption(t("由它引出的思路")).into_any_element()) }
                for child in opened {
                    let from = child.paper.and_then(|paper| run.papers.get(paper).map(|held| tf!("读 {} 想到", "from {}", explore::paper_name(&held.paper)))).unwrap_or_else(|| t("你写的").to_string());
                    rows.push(self.explore_named(div().id(("explore-opened", child.id)).flex().items_baseline().gap(px(6.)).text_size(text_px(12.5))
                        .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(format!("I{}", child.id)))
                        .child(div().flex_1().min_w_0().truncate().when(run.is_cut(child.id), |d| d.line_through().text_color(Theme::text_tertiary())).child(SharedString::from(ui::one_line(&child.title))))
                        .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(from)), Pick::Idea(child.id), cx).into_any_element());
                }
                if !idea.searched.is_empty() { rows.push(caption(t("查过的检索式")).into_any_element()) }
                for (n, ran) in idea.searched.iter().enumerate() {
                    let came = if ran.error.is_empty() { tf!("共 {} 条，读了前 {} 条", "{} hits, the first {} read", ran.total.map_or("?".to_string(), |n| n.to_string()), ran.got) } else { crate::i18n::reasons(&ran.error) };
                    rows.push(self.selectable(format!("explore-searched-{id}-{n}"), format!("{}：{} → {came}", if ran.source == explore::SHELF { t("文献库") } else { &ran.source }, ran.query), cx).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).into_any_element());
                }
            }
            Pick::Paper(paper) => {
                let held = run.papers.get(paper)?;
                let record = &held.paper;
                let kept = ex.view.read(cx).keeps(paper);
                let (acts, where_it_is) = self.explore_paper_actions(paper, cx);
                head = div().flex_1().min_w_0().flex().items_center().gap(px(4.)).child(label("文献", format!("P{}", paper + 1)))
                    .when(!kept, |d| d.child(act("explore-card-keep".into(), "library", Theme::text_secondary(), t("收进文献").into(), Do::Keep(Some(paper)), cx)))
                    .when(kept, |d| d.child(div().flex().flex_none().items_center().gap(px(4.)).pr(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(ui::icon("check", 11., Theme::success())).child(t("已在文献里"))))
                    .children(acts)
                    .child(close);
                rows.push(title(format!("explore-paper-title-{paper}"), record.title.clone(), self, cx));
                let source: Vec<String> = [ui::one_line(&record.authors), record.journal.clone(), record.year.map_or(String::new(), |year| year.to_string())].into_iter().filter(|part| !part.is_empty()).collect();
                rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(SharedString::from(source.join(" · "))).into_any_element());
                if !record.doi.is_empty() { rows.push(self.selectable_link(format!("explore-paper-doi-{paper}"), format!("doi:{}", record.doi), format!("https://doi.org/{}", record.doi), cx).text_size(text_px(12.)).into_any_element()) }
                rows.extend(where_it_is);
                // The ideas it is tied to: what it opened, and what it means for each.
                rows.push(caption(t("连着的思路")).into_any_element());
                for idea in &run.ideas {
                    let id = idea.id;
                    let jump = |words: String, key: usize, this: &Self, cx: &mut Context<Self>| this.explore_named(div().id(("explore-idea-link", key)).text_size(text_px(12.5)).line_height(text_px(19.)).child(SharedString::from(words)), Pick::Idea(id), cx);
                    if idea.paper == Some(paper) { rows.push(jump(tf!("引出了 I{} {}", "Opened I{} {}", id, ui::one_line(&idea.title)), id * 1000, self, cx).into_any_element()) }
                    for (n, link) in idea.links.iter().enumerate().filter(|(_, link)| link.paper == paper) {
                        rows.push(div().flex().flex_col().gap(px(3.)).py(px(3.))
                            .child(div().flex().items_center().gap(px(6.)).child(ui::chip(t(role_label(link.role)), Theme::text_secondary(), Theme::bg_sunken())).child(jump(format!("I{id} {}", ui::one_line(&idea.title)), id * 1000 + n + 1, self, cx).flex_1().min_w_0().truncate()))
                            .when(!link.quote.is_empty(), |d| d.child(quoted(self.selectable(format!("explore-paper-quote-{paper}-{id}-{n}"), link.quote.clone(), cx))).child(self.explore_found(format!("explore-paper-found-{paper}-{id}-{n}"), paper, link.found, link.page, &link.quote, cx)))
                            .into_any_element());
                    }
                    // What its full text said of the idea since.
                    let said = self.explore_corrections(id, Some(paper), cx);
                    if !said.is_empty() {
                        rows.push(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("读它的全文复核 I{}：", "Its full text on I{}:", id)).into_any_element());
                        rows.extend(said);
                    }
                }
                if !record.abstract_text.trim().is_empty() {
                    rows.push(caption(t("摘要")).into_any_element());
                    rows.push(self.selectable(format!("explore-paper-abstract-{paper}"), record.abstract_text.clone(), cx).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary()).into_any_element());
                }
            }
        }
        Some((head, rows))
    }
}

/// The roles in the order the column groups an idea's papers by: what speaks against it doing anything new first,
/// then what it stands on, then what it leaves open; each with the places of its links.
fn by_role(idea: &Idea) -> Vec<(Role, Vec<usize>)> {
    [Role::Done, Role::Covers, Role::Partial, Role::Against, Role::Ground, Role::Gap, Role::Open].into_iter()
        .map(|role| (role, idea.links.iter().enumerate().filter(|(_, link)| link.role == role).map(|(n, _)| n).collect::<Vec<_>>()))
        .filter(|(_, links)| !links.is_empty())
        .collect()
}

/// The papers tied to an idea, and of the sentences quoted from them how many were found in the text.
fn evidence(idea: &Idea) -> (usize, usize, usize) {
    let mut papers: Vec<usize> = idea.links.iter().map(|link| link.paper).collect();
    papers.sort_unstable();
    papers.dedup();
    let quoted: Vec<bool> = idea.links.iter().filter(|link| !link.quote.is_empty()).map(|link| link.found).collect();
    (papers.len(), quoted.len(), quoted.iter().filter(|found| **found).count())
}

/// The evidence of an idea in one line: the found mark is what counts.
fn evidence_line(idea: &Idea) -> Div {
    let (papers, quoted, found) = evidence(idea);
    let words = if quoted == 0 { tn!("{n} 篇文献，没有引原文", "{n}, no sentence quoted", papers, "paper") } else { tf!("{} 篇文献 · 引的 {} 句里 {} 句在原文里找到", "{} papers · of the {} sentences quoted, {} found in the text", papers, quoted, found) };
    let all = quoted > 0 && found == quoted;
    div().flex().items_center().gap(px(5.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
        .when(quoted > 0, |d| d.child(ui::icon(if all { "check" } else { "triangle-alert" }, 12., if all { Theme::success() } else { Theme::warning() })))
        .child(words)
}

/// What a paper of a role is called beside an idea: a key of `locales/en.json` (`Role::label` in Chinese).
fn role_label(role: Role) -> &'static str {
    role.label()
}

#[cfg(test)]
mod tests {
    use super::{by_role, doing_words, evidence, role_label};
    use wisp_core::explore::{Idea, Link, Progress, Query, Role, Searched};

    #[test]
    fn what_is_being_done_is_said_in_a_few_words() {
        assert_eq!(doing_words(&Progress::Searching(Query { source: "europepmc".into(), query: "root AND wall".into() })), "检索：root AND wall");
        assert_eq!(doing_words(&Progress::Searched(Searched { total: Some(31), got: 8, ..Default::default() })), "命中 31 条，取前 8 条");
        assert_eq!(doing_words(&Progress::Searched(Searched { error: "网络请求失败".into(), ..Default::default() })), "检索没有成功");
        assert_eq!(doing_words(&Progress::Judging(12)), "读 12 篇摘要…");
    }

    #[test]
    fn the_evidence_counts_what_was_found_and_groups_by_role() {
        let link = |paper: usize, role: Role, quote: &str, found: bool| Link { paper, role, quote: quote.into(), found, ..Default::default() };
        let idea = Idea { links: vec![link(0, Role::Partial, "a", true), link(1, Role::Done, "b", false), link(0, Role::Ground, "", false), link(2, Role::Partial, "c", true)], ..Default::default() };
        // Three papers; three sentences quoted, two found; the one without a sentence counts for nothing.
        assert_eq!(evidence(&idea), (3, 3, 2));
        assert_eq!(by_role(&idea), vec![(Role::Done, vec![1]), (Role::Partial, vec![0, 3]), (Role::Ground, vec![2])]);
    }

    #[test]
    fn every_role_has_english() {
        let english: std::collections::HashMap<String, String> = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
        for role in [Role::Done, Role::Partial, Role::Ground, Role::Against, Role::Gap, Role::Open, Role::Covers] { assert!(english.contains_key(role_label(role)), "{}", role_label(role)) }
    }
}
