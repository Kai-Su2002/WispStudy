//! 引文图: the papers on show in the list as a graph of who cites whom (`wisp_core::citegraph` reads the lists, ties the
//! papers and sets them out). It stands in the list's place, so the search, the filters and the tags of the sidebar choose
//! what it is of; with papers marked it is of those alone.
//!
//! - The graph is made anew on the background executor when the list, the library or a text changed (`stale`), and kept
//!   with all that is drawn of it (`Drawn`); a frame works nothing out.
//! - `GraphView` is the canvas: dots by year, the older to the left, with the pointer's doings on it. What it is told to
//!   show and what was clicked go between it and the column beside it through `Pick`.
//! - The column says what the graph says (what is cited most, what joins, what is missing), or what is picked: a paper
//!   with its ties, or a tie with the sentences it stands in, read from the PDF when it is asked for.
//! - Nothing goes out of the machine but the DOIs of papers whose list no file gives, on the person's click.

use crate::app::{Cmd, Page, Tab, Workspace};
use crate::i18n::t;
use crate::library_find::Adding;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use wisp_core::citegraph::{self, Edge, Graph, Kind, Layout, List, Listed, Node, Passage};
use wisp_core::model::Paper;
use wisp_core::reflist::{self, Entry};
use wisp_core::store::Store;

/// The dots drawn at first, and how many times more each 「再画出」 draws.
const MOST: usize = 60;
const MORE: usize = 3;
/// A page narrower than this has the column under the canvas.
const STACK_UNDER: f32 = 720.;
const COLUMN_W: f32 = 320.;
/// The canvas is drawn between these, at most its own size when it is fitted, and not under `FIT_LEAST` then.
const ZOOM: (f32, f32) = (0.25, 3.);
const FIT_LEAST: f32 = 0.72;
const FIT_MOST: f32 = 1.25;
const ZOOM_STEP: f32 = 1.25;
/// The rows of the graph are drawn further apart where its view has the height, so many times at most.
const APART: f32 = 1.9;
/// Room around the graph in its view, and the strip of years over it.
const EDGE: f32 = 18.;
const YEARS_H: f32 = 26.;
/// However far it is pulled, so much of the graph stays in view.
const KEEP: f32 = 90.;
/// The ground pressed and moved no further is a click.
const DRAG: f32 = 4.;
/// A line is under the pointer this near to it.
const NEAR: f32 = 6.;
/// The points a line's curve is followed by.
const POINTS: usize = 24;
/// Under this size only the names asked for are written: the others would be too small to read.
const NAMES_FROM: f32 = 0.7;
/// What is not tied to what is picked.
const FAINT: f32 = 0.22;
/// The rows a part of the column shows before it is unfolded.
const ROWS: usize = 6;
/// The most of a title a row has.
const LONG: usize = 160;
/// Papers asked for at Crossref side by side.
const TOGETHER: usize = 3;

/// What is picked on the graph, by its place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Node(usize),
    /// One paper citing another.
    Edge(usize),
}

/// A part of the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Core,
    Bridges,
    Missing,
    Unknown,
    Alone,
    Cites,
    Cited,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The graph in the list's place: of the papers marked when there are several, else of the list. Open already, the list again.
    Toggle,
    /// The graph of these papers alone.
    Of(Vec<String>),
    /// Of the whole list again.
    Whole,
    Close,
    Pick(Option<Pick>),
    /// The works the library has not got, drawn or not.
    Outside,
    More,
    Unfold(Part),
    /// The work a node is joins the library.
    Add(usize),
    /// Open the paper of a node beside the graph.
    Open(usize),
    /// Ask Crossref for the lists no file gives, or leave off asking.
    Ask,
    /// The n-th sentence of the tie picked, in its PDF.
    See(usize),
    /// 引文核查 of it.
    Check(usize),
    /// The graph in words, to the assistant: a chip at its box.
    Hand,
}

/// A tie as it is drawn: from the dot that cites, at its left, to the right of the one cited.
struct Line {
    edge: usize,
    from: (f32, f32),
    to: (f32, f32),
    bends: ((f32, f32), (f32, f32)),
    points: Vec<(f32, f32)>,
}

/// A graph as it is drawn.
pub struct Drawn {
    graph: Arc<Graph>,
    said: Arc<Said>,
    layout: Layout,
    /// Where a node's dot is among `Layout::spots`.
    spots: HashMap<usize, usize>,
    lines: Vec<Line>,
    /// The nodes with a tie to draw that are not drawn.
    left: usize,
}

/// What a graph says as a whole, by the places of its nodes: worked out once, however it is drawn.
struct Said {
    core: Vec<usize>,
    bridges: Vec<usize>,
    missing: Vec<usize>,
    unknown: Vec<usize>,
    /// Those with no tie whose list is known.
    alone: Vec<usize>,
    /// Papers the graph is of, and the ties among them and others of the library.
    here: usize,
    ties: usize,
    /// Papers Crossref can be asked for, with their DOIs.
    askable: Vec<(String, String)>,
}

fn curve(from: (f32, f32), bends: ((f32, f32), (f32, f32)), to: (f32, f32), at: f32) -> (f32, f32) {
    let left = 1. - at;
    let (a, b, c, d) = (left * left * left, 3. * left * left * at, 3. * left * at * at, at * at * at);
    (a * from.0 + b * bends.0.0 + c * bends.1.0 + d * to.0, a * from.1 + b * bends.0.1 + c * bends.1.1 + d * to.1)
}

impl Said {
    fn of(graph: &Graph, lists: &BTreeMap<String, List>, papers: &[Paper]) -> Said {
        let unknown = graph.unknown();
        let by_id: HashMap<&str, &Paper> = papers.iter().map(|paper| (paper.id.as_str(), paper)).collect();
        Said {
            here: graph.nodes.iter().filter(|node| node.kind == Kind::Here).count(),
            ties: graph.edges.iter().filter(|edge| graph.nodes[edge.to].kind != Kind::Outside).count(),
            core: graph.core(),
            bridges: graph.bridges(),
            missing: graph.missing(),
            askable: unknown.iter().filter_map(|at| by_id.get(graph.nodes[*at].paper.as_str())).filter(|paper| citegraph::askable(paper, lists.get(&paper.id))).map(|paper| (paper.id.clone(), paper.doi.clone())).collect(),
            alone: graph.alone().into_iter().filter(|at| !unknown.contains(at)).collect(),
            unknown,
        }
    }
}

impl Drawn {
    fn of(graph: Arc<Graph>, said: Arc<Said>, most: usize, outside: bool, shown: Option<usize>) -> Drawn {
        let mut chosen = graph.chosen(most, outside);
        // What is picked is drawn, with what it is tied to: it may have been picked in the column.
        if let Some(node) = shown.filter(|node| !chosen.contains(node)) {
            let (out, into) = graph.around(node);
            let others = out.iter().map(|at| graph.edges[*at].to).chain(into.iter().map(|at| graph.edges[*at].from)).filter(|at| outside || graph.nodes[*at].kind != Kind::Outside);
            chosen.extend(std::iter::once(node).chain(others.take(ROWS)));
            chosen.sort_unstable();
            chosen.dedup();
        }
        let layout = graph.place(&chosen);
        let spots: HashMap<usize, usize> = layout.spots.iter().enumerate().map(|(at, spot)| (spot.node, at)).collect();
        let lines = graph.edges.iter().enumerate().filter_map(|(at, edge)| {
            let (from, to) = (&layout.spots[*spots.get(&edge.from)?], &layout.spots[*spots.get(&edge.to)?]);
            let start = (from.x - from.radius, from.y);
            // Of one column, or a year that is wrong: round the left of both.
            let (end, bends) = if to.x + to.radius < start.0 {
                let end = (to.x + to.radius, to.y);
                let middle = (start.0 + end.0) / 2.;
                (end, ((middle, start.1), (middle, end.1)))
            } else {
                let end = (to.x - to.radius, to.y);
                let out = start.0.min(end.0) - 34.;
                (end, ((out, start.1), (out, end.1)))
            };
            Some(Line { edge: at, from: start, to: end, bends, points: (0..=POINTS).map(|n| curve(start, bends, end, n as f32 / POINTS as f32)).collect() })
        }).collect();
        Drawn { left: graph.chosen(usize::MAX, outside).len().saturating_sub(layout.spots.len()), lines, spots, layout, said, graph }
    }

    /// The nodes tied to what is picked, itself among them, and the ties.
    fn lit(&self, pick: Option<Pick>) -> Option<(HashSet<usize>, HashSet<usize>)> {
        let edges: Vec<usize> = match pick? {
            Pick::Node(node) => { let (out, into) = self.graph.around(node); out.into_iter().chain(into).collect() }
            Pick::Edge(edge) => vec![edge],
        };
        let nodes = edges.iter().filter_map(|at| self.graph.edges.get(*at)).flat_map(|edge| [edge.from, edge.to]).chain(match pick { Some(Pick::Node(node)) => Some(node), _ => None }).collect();
        Some((nodes, edges.into_iter().collect()))
    }
}

pub enum GraphEvent {
    Pick(Option<Pick>),
    /// A dot clicked twice: its paper is opened.
    Open(usize),
}

/// The canvas.
pub struct GraphView {
    drawn: Arc<Drawn>,
    pick: Option<Pick>,
    lit: Option<(HashSet<usize>, HashSet<usize>)>,
    /// What the pointer is over in the column, and the tie it is over on the canvas.
    marked: Option<usize>,
    over: Option<usize>,
    focus: FocusHandle,
    zoom: f32,
    /// How much further apart the rows are than `Layout` has them.
    apart: f32,
    pan: (f32, f32),
    view: Rc<Cell<Bounds<Pixels>>>,
    /// The ground held: where it was pressed, where the graph stood then, and whether it was moved since.
    grab: Option<(Point<Pixels>, (f32, f32), bool)>,
    /// The graph is fitted into its view anew until the person moves or sizes it.
    follows: bool,
    /// The size the graph was fitted into.
    fitted: (f32, f32),
    /// What is picked is brought into the view when it is next drawn.
    reveal: bool,
}

impl EventEmitter<GraphEvent> for GraphView {}

impl GraphView {
    fn new(drawn: Arc<Drawn>, cx: &mut Context<Self>) -> Self {
        GraphView { drawn, pick: None, lit: None, marked: None, over: None, focus: cx.focus_handle(), zoom: 1., apart: 1., pan: (0., 0.), view: Rc::default(), grab: None, follows: true, fitted: (0., 0.), reveal: false }
    }

    fn set(&mut self, drawn: Arc<Drawn>, pick: Option<Pick>, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(&drawn, &self.drawn) { (self.fitted, self.over, self.marked) = ((0., 0.), None, None) }
        if pick != self.pick { self.reveal = pick.is_some() }
        self.lit = drawn.lit(pick);
        (self.drawn, self.pick) = (drawn, pick);
        cx.notify();
    }

    fn mark(&mut self, node: Option<usize>, cx: &mut Context<Self>) {
        if self.marked == node { return }
        self.marked = node;
        cx.notify();
    }

    fn in_view(&self, at: Point<Pixels>) -> (f32, f32) {
        let view = self.view.get();
        (f32::from(at.x - view.origin.x), f32::from(at.y - view.origin.y))
    }

    /// Where a point of the graph is in the view.
    fn spot(&self, at: (f32, f32)) -> (f32, f32) {
        (self.pan.0 + at.0 * self.zoom, self.pan.1 + at.1 * self.zoom * self.apart)
    }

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

    /// The wheel moves the graph; with ⌘ or Ctrl (a pinch comes as the wheel with Ctrl) it zooms about the pointer.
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
        let Some((from, pan, moving)) = self.grab else { return };
        if !held { return self.release(cx) }
        let by = (f32::from(at.x - from.x), f32::from(at.y - from.y));
        let moving = moving || by.0.abs().max(by.1.abs()) > DRAG;
        self.grab = Some((from, pan, moving));
        if moving { (self.pan, self.follows) = ((pan.0 + by.0, pan.1 + by.1), false) }
        cx.notify();
    }

    /// Let go: the ground pressed and not moved was a click on the tie under the pointer, or on nothing.
    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some((_, _, false)) = self.grab.take() { cx.emit(GraphEvent::Pick(self.over.map(Pick::Edge))) }
        cx.notify();
    }

    /// The tie under a point of the view: the nearest, of those that are lit when something is picked; none under a dot.
    fn tie_at(&self, at: (f32, f32)) -> Option<usize> {
        if self.drawn.layout.spots.iter().any(|spot| { let (x, y) = self.spot((spot.x, spot.y)); (x - at.0).hypot(y - at.1) < spot.radius * self.zoom + 2. }) { return None }
        let lit = |edge: usize| match (self.pick, &self.lit) { (Some(Pick::Node(_)), Some((_, edges))) => edges.contains(&edge), _ => true };
        self.drawn.lines.iter().filter(|line| lit(line.edge)).filter_map(|line| {
            let points: Vec<(f32, f32)> = line.points.iter().map(|point| self.spot(*point)).collect();
            let away = points.windows(2).map(|pair| away(pair[0], pair[1], at)).fold(f32::MAX, f32::min);
            (away < NEAR).then_some((away, line.edge))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, edge)| edge)
    }

    fn pointer(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.grab.is_some() { return }
        let over = Some(self.in_view(at)).filter(|at| at.1 > YEARS_H).and_then(|at| self.tie_at(at));
        if over != self.over {
            self.over = over;
            cx.notify();
        }
    }

    /// The graph in its view: whole when it can be read so, else by its height with the newest papers in sight.
    fn fit(&mut self, wide: f32, high: f32) {
        let layout = &self.drawn.layout;
        let room = (wide - 2. * EDGE, high - YEARS_H - 2. * EDGE - 30.);
        self.zoom = (room.0 / layout.width).min(room.1 / layout.height).clamp(FIT_LEAST, FIT_MOST);
        self.apart = (room.1 * 0.92 / (layout.height * self.zoom)).clamp(1., APART);
        let own = (layout.width * self.zoom, layout.height * self.zoom * self.apart);
        self.pan = (if own.0 <= room.0 { (wide - own.0) / 2. } else { wide - EDGE - own.0 }, YEARS_H + EDGE + ((room.1 - own.1) / 2.).max(0.));
        self.fitted = (wide, high);
    }

    fn zoom_bar(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, icon: &'static str, tip: &'static str| div().id(id).flex().flex_none().items_center().justify_center().size(text_px(22.)).rounded(px(5.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t(tip))).child(ui::icon(icon, 13., Theme::text_secondary()));
        div().absolute().right(px(10.)).bottom(px(10.)).flex().items_center().gap(px(1.)).p(px(2.)).rounded(px(7.)).bg(Theme::bg_body()).border_1().border_color(Theme::line())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(button("graph-zoom-out", "minus", "缩小").on_click(cx.listener(|this, _, _, cx| this.zoom_to(this.zoom / ZOOM_STEP, None, cx))))
            .child(button("graph-zoom-in", "plus", "放大").on_click(cx.listener(|this, _, _, cx| this.zoom_to(this.zoom * ZOOM_STEP, None, cx))))
            .child(button("graph-fit", "scan", "整张图放进这一栏").on_click(cx.listener(|this, _, _, cx| { (this.follows, this.fitted) = (true, (0., 0.)); cx.notify() })))
    }
}

/// How far a point is from a stretch of a line.
fn away(a: (f32, f32), b: (f32, f32), at: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let along = if long == 0. { 0. } else { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / long).clamp(0., 1.) };
    (a.0 + along * dx - at.0).hypot(a.1 + along * dy - at.1)
}

/// A dot by what it is: filled for the papers the graph is of, paler for others of the library, a ring for what it has not got.
fn dot(kind: Kind, size: f32) -> Div {
    let d = div().flex_none().size(px(size)).rounded(px(size / 2.));
    match kind {
        Kind::Here => d.bg(Theme::accent()),
        Kind::Held => d.bg(Theme::accent_soft()).border_1().border_color(Theme::accent()),
        Kind::Outside => d.bg(Theme::bg_body()).border_1().border_color(Theme::text_tertiary()),
    }
}

impl Render for GraphView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view.get().size;
        let (wide, high) = (f32::from(view.width), f32::from(view.height));
        let drawn = self.drawn.clone();
        let (layout, graph) = (&drawn.layout, &drawn.graph);
        if wide > 0. {
            if self.follows && self.fitted != (wide, high) {
                self.fit(wide, high);
                self.reveal |= self.pick.is_some();
            }
            let own = (layout.width * self.zoom, layout.height * self.zoom * self.apart);
            if std::mem::take(&mut self.reveal) {
                let nodes: Vec<usize> = match self.pick { Some(Pick::Node(node)) => vec![node], Some(Pick::Edge(edge)) => drawn.graph.edges.get(edge).map_or(vec![], |edge| vec![edge.to, edge.from]), None => vec![] };
                for spot in nodes.iter().filter_map(|node| drawn.spots.get(node)).map(|at| &layout.spots[*at]) {
                    let bring = |pan: f32, at: f32, least: f32, most: f32| { let now = pan + at * self.zoom; if now < least { pan + least - now } else if now > most { pan + most - now } else { pan } };
                    self.pan = (bring(self.pan.0, spot.x, 40., wide - 110.), bring(self.pan.1, spot.y * self.apart, YEARS_H + 30., high - 50.));
                }
            }
            let keep = |pan: f32, size: f32, least: f32, view: f32| pan.clamp((least + KEEP - size).min(view - KEEP), (view - KEEP).max(least + KEEP - size));
            self.pan = (keep(self.pan.0, own.0, 0., wide), keep(self.pan.1, own.1, YEARS_H, high));
        }
        let (zoom, pan) = (self.zoom, self.pan);
        let apart = self.apart;
        let spot = |at: (f32, f32)| (pan.0 + at.0 * zoom, pan.1 + at.1 * zoom * apart);

        // Where one band ends and the next begins, behind everything.
        let bands: Vec<f32> = layout.years.iter().skip(1).map(|(_, from, _)| pan.0 + from * zoom).collect();
        // The ties: those of what is picked over the others, the one under the pointer over those.
        let mut lines: Vec<(usize, u8)> = drawn.lines.iter().enumerate().map(|(at, line)| {
            let rank = if self.over == Some(line.edge) || self.pick == Some(Pick::Edge(line.edge)) { 3 } else { match &self.lit { Some((_, edges)) if edges.contains(&line.edge) => 2, Some(_) => 0, None => 1 } };
            (at, rank)
        }).collect();
        lines.sort_by_key(|(_, rank)| *rank);
        let strokes: Vec<_> = lines.into_iter().filter_map(|(at, rank)| {
            let line = &drawn.lines[at];
            // What is off the view is not drawn: the curve lies within its ends and its bends.
            let ends = [line.from, line.bends.0, line.bends.1, line.to].map(spot);
            let outside = |of: fn(&(f32, f32)) -> f32, least: f32, most: f32| ends.iter().all(|end| of(end) < least) || ends.iter().all(|end| of(end) > most);
            if outside(|end| end.0, 0., wide) || outside(|end| end.1, 0., high) { return None }
            let color = match rank { 0 => Theme::line(), 1 => Theme::line_strong(), _ => Theme::accent() };
            let [from, one, two, to] = ends;
            Some((from, one, two, to, color, match rank { 3 => 2.4, 2 => 1.5, _ => 1. }))
        }).collect();
        let ground = canvas(|_, _, _| {}, move |bounds, _, window, _| {
            for left in &bands { window.paint_quad(fill(Bounds::new(bounds.origin + point(px(*left), px(0.)), size(px(1.), bounds.size.height)), Theme::line().opacity(0.6))) }
            for (from, one, two, to, color, thick) in &strokes {
                let at = |(x, y): &(f32, f32)| bounds.origin + point(px(*x), px(*y));
                // A coarser curve than it comes with: there may be hundreds, and each corner is sent with every frame.
                let mut path = PathBuilder::stroke(px(*thick)).with_style(PathStyle::Stroke(StrokeOptions::default().with_line_width(*thick).with_tolerance(0.35)));
                path.move_to(at(from));
                path.cubic_bezier_to(at(to), at(one), at(two));
                if let Ok(path) = path.build() { window.paint_path(path, *color) }
            }
        }).absolute().size_full();

        let mut nodes: Vec<AnyElement> = vec![];
        for placed in &layout.spots {
            let at = placed.node;
            let node = &graph.nodes[at];
            let (x, y) = spot((placed.x, placed.y));
            let size = (placed.radius * 2. * zoom).max(5.);
            if x < -160. || x > wide + size || y < -size || y > high + size { continue }
            let picked = self.pick == Some(Pick::Node(at)) || self.marked == Some(at);
            let lit = self.lit.as_ref().is_none_or(|(nodes, _)| nodes.contains(&at)) || picked;
            let named = zoom >= NAMES_FROM || (lit && self.lit.is_some()) || picked;
            let hit = size.max(16.);
            let tip = format!("{}\n{}", node.title, said(node));
            nodes.push(
                div().id(("graph-node", at)).absolute().left(px(x - hit / 2.)).top(px(y - hit / 2.)).size(px(hit)).flex().items_center().justify_center().rounded(px(hit / 2.)).cursor_pointer()
                    .when(!lit, |d| d.opacity(FAINT))
                    .child(dot(node.kind, size).when(picked, |d| d.shadow(vec![BoxShadow { color: Theme::accent().opacity(0.4), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.) }])))
                    .tooltip(ui::tip(tip))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.focus);
                    }))
                    .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| cx.emit(if event.click_count() >= 2 { GraphEvent::Open(at) } else { GraphEvent::Pick(Some(Pick::Node(at))) })))
                    .into_any_element(),
            );
            if !named { continue }
            // A band of one year says it: the name alone stands beside the dot.
            let one_year = layout.years.iter().any(|(years, from, to)| placed.x >= *from && placed.x < *to && years.is_some_and(|(first, last)| first == last));
            let name = node.name.replace(" 等", "").replace(" et al.", "");
            let name = match node.year { Some(year) if one_year => name.trim_end_matches(&year.to_string()).trim_end().to_string(), _ => name };
            // A paper with no author and no title's words has its year alone.
            let name = if name.is_empty() { node.name.clone() } else { name };
            let scale = zoom.clamp(0.85, 1.4);
            nodes.push(
                div().absolute().left(px(x + size / 2.)).top(px(y - 7. * scale)).h(px(14. * scale)).max_w(px(88. * zoom.max(0.85))).flex().items_center().pl(px(4.)).pr(px(3.))
                    // The ties of a dot come to it behind its name.
                    .bg(Theme::bg_body())
                    .text_size(text_px(11.) * scale)
                    .text_color(if picked { Theme::accent() } else if node.kind == Kind::Outside { Theme::text_tertiary() } else { Theme::text_secondary() })
                    .when(!lit, |d| d.opacity(FAINT))
                    .child(div().min_w_0().truncate().child(SharedString::from(name)))
                    .into_any_element(),
            );
        }

        // The years stay over the graph however it is moved.
        let years = div().absolute().top_0().left_0().w_full().h(px(YEARS_H)).overflow_hidden().bg(Theme::bg_body()).border_b_1().border_color(Theme::line()).children(layout.years.iter().map(|(years, from, to)| {
            let wide = (to - from) * zoom;
            let said = match years {
                None => t("年份不明").to_string(),
                Some((first, last)) if first == last => first.to_string(),
                // As much of a run of years as its band has room for.
                Some((first, last)) if wide > 72. => format!("{first}–{last}"),
                Some((first, last)) => format!("{first}–{:02}", last % 100),
            };
            div().absolute().top_0().left(px(pan.0 + from * zoom)).w(px(wide)).h_full().flex().items_center().pl(px(8.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(div().min_w_0().truncate().child(said))
        }));
        // What the dots are, at the foot; under the pointer, which paper cites which.
        let foot = match self.over.and_then(|edge| graph.edges.get(edge)) {
            Some(edge) => div().child(tf!("{} 引用 {}：点开看原句", "{} cites {}: click for the sentences", graph.nodes[edge.from].name, graph.nodes[edge.to].name)).text_color(Theme::text_secondary()),
            None => {
                let key = |kind: Kind, words: &'static str| div().flex().items_center().gap(px(5.)).child(dot(kind, 9.)).child(t(words));
                div().flex().items_center().gap(px(12.)).text_color(Theme::text_tertiary())
                    .child(key(Kind::Here, "这些文献"))
                    .when(layout.spots.iter().any(|spot| graph.nodes[spot.node].kind == Kind::Held), |d| d.child(key(Kind::Held, "文献库里的其他文献")))
                    .when(layout.spots.iter().any(|spot| graph.nodes[spot.node].kind == Kind::Outside), |d| d.child(key(Kind::Outside, "文献库里没有")))
            }
        };
        let moving = self.grab.is_some_and(|(_, _, moving)| moving);
        let held = self.grab.is_some();
        let weak = cx.entity().downgrade();
        let bounds = self.view.clone();
        div()
            .id("graph-canvas")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(Theme::bg_body())
            .cursor(if moving { CursorStyle::ClosedHand } else if self.over.is_some() { CursorStyle::PointingHand } else { CursorStyle::Arrow })
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.pointer(event.position, cx)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| if !over && this.over.take().is_some() { cx.notify() }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus);
                this.pointer(event.position, cx);
                this.grab = Some((event.position, this.pan, false));
                cx.notify();
            }))
            .child(canvas(move |now, window, _| {
                // The first frame has no size to fit the graph into.
                if bounds.replace(now).size != now.size { window.request_animation_frame() }
            }, move |_, _, window, _| {
                if !held { return }
                let up = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() { let _ = weak.update(cx, |this, cx| this.drag(event.position, event.pressed_button == Some(MouseButton::Left), cx)); }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble() && event.button == MouseButton::Left { let _ = up.update(cx, |this, cx| this.release(cx)); }
                });
            }).absolute().size_full())
            .child(ground)
            .children(nodes)
            .child(years)
            .child(div().absolute().left(px(12.)).bottom(px(12.)).right(px(110.)).text_size(text_px(11.)).child(div().flex().child(foot.px(px(6.)).py(px(3.)).rounded(px(5.)).bg(Theme::bg_body().opacity(0.85)))))
            .when(moving, |d| d.child(div().id("graph-held").absolute().size_full().occlude().cursor_grabbing()))
            .child(self.zoom_bar(cx))
    }
}

/// A node as a line under its title: who, when, and how many of the graph's papers cite it.
fn said(node: &Node) -> String {
    if node.cited == 0 { return node.name.clone() }
    format!("{} · {}", node.name, tf!("被引 {}", "cited by {}", node.cited))
}

/// The sentences one paper cites another in.
enum Why {
    Reading,
    /// Each with the entries of all that it cites.
    Found(Vec<(Passage, Vec<Option<Entry>>)>),
    /// The paper has no PDF, or it cannot be read.
    NoText,
}

/// Crossref being asked for the lists no file gives.
#[derive(Default)]
struct Asking {
    queue: VecDeque<(String, String)>,
    out: usize,
    done: usize,
    total: usize,
    found: usize,
    error: String,
}

/// Told to the reading of the lists when the graph is put away, or its library.
#[derive(Default)]
struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct CiteGraph {
    pub open: bool,
    /// The paper that was open when the graph was: picked in it once it is made.
    from: Option<String>,
    /// The papers it is of; `None` for the list as it is.
    of: Option<Vec<String>>,
    /// The list, the library or what is to be drawn changed since the graph was made.
    pub stale: bool,
    working: bool,
    /// Lists read of those to be read, while it is being made.
    read: Arc<(AtomicUsize, AtomicUsize)>,
    stop: Stop,
    lists: Option<Arc<BTreeMap<String, List>>>,
    drawn: Option<Arc<Drawn>>,
    /// Not the works the library has not got.
    within: bool,
    most: usize,
    pick: Option<Pick>,
    unfolded: HashSet<Part>,
    /// By the paper that cites and its entry.
    whys: HashMap<(String, String), Why>,
    asking: Option<Asking>,
    view: Option<Entity<GraphView>>,
    scroll: ScrollHandle,
    _heard: Option<Subscription>,
}

impl CiteGraph {
    /// It is of papers chosen by hand, whatever the list shows.
    pub(crate) fn marked(&self) -> bool {
        self.of.is_some()
    }

    fn node(&self, at: usize) -> Option<&Node> {
        self.drawn.as_ref()?.graph.nodes.get(at)
    }

    /// What was picked in the graph before, found in the one made anew.
    fn again(&self, graph: &Graph, adding: &HashMap<String, Adding>) -> Option<Pick> {
        let old = &self.drawn.as_ref()?.graph;
        let find = |at: usize| {
            let node = old.nodes.get(at)?;
            // A work taken in meanwhile is a paper now.
            let paper = match adding.get(&node.entry.text) { Some(Adding::Done(id)) if node.paper.is_empty() => id, _ => &node.paper };
            graph.nodes.iter().position(|other| if paper.is_empty() { other.paper.is_empty() && other.title == node.title && other.year == node.year } else { other.paper == *paper })
        };
        match self.pick? {
            Pick::Node(at) => find(at).map(Pick::Node),
            Pick::Edge(at) => {
                let edge = old.edges.get(at)?;
                let (from, to) = (find(edge.from)?, find(edge.to)?);
                graph.edges.iter().position(|edge| edge.from == from && edge.to == to).map(Pick::Edge)
            }
        }
    }
}

impl Workspace {
    /// Before a library is drawn: the graph is made anew when it is on show and something changed since.
    pub(crate) fn tend_cite_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.graph.open && lib.page == Page::Papers) else { return };
        if !lib.graph.stale || lib.graph.working { return }
        (lib.graph.stale, lib.graph.working) = (false, true);
        let here: Vec<String> = match &lib.graph.of { Some(of) => of.clone(), None => lib.shown.iter().map(|&at| lib.papers[at].id.clone()).collect() };
        let (library, dir, papers, english) = (lib.info.id.clone(), lib.info.dir.clone(), lib.papers.clone(), crate::i18n::is_english());
        let (read, stop, kept) = (lib.graph.read.clone(), lib.graph.stop.0.clone(), lib.graph.lists.clone());
        read.0.store(0, Ordering::Relaxed);
        read.1.store(0, Ordering::Relaxed);
        let mine = stop.clone();
        let work = cx.background_executor().spawn(async move {
            let mut store = Store::open(&dir)?;
            let wanted = store.lists_to_read(&here)?;
            if !wanted.is_empty() {
                read.1.store(wanted.len(), Ordering::Relaxed);
                store.read_lists(&wanted, |done| { read.0.store(done, Ordering::Relaxed); !stop.load(Ordering::Relaxed) })?;
            }
            let lists = match kept.filter(|_| wanted.is_empty()) { Some(kept) => kept, None => Arc::new(store.reference_lists()?) };
            let graph = citegraph::build(&here, &papers, &lists, english);
            let said = Said::of(&graph, &lists, &papers);
            anyhow::Ok((Arc::new(graph), Arc::new(said), lists))
        });
        // How far the reading is, while it goes on.
        let counting = cx.entity().downgrade();
        let of = library.clone();
        cx.spawn(async move |_, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let more = counting.update(cx, |this, cx| {
                let working = this.lib.as_ref().is_some_and(|lib| lib.info.id == of && lib.graph.working);
                if working { cx.notify() }
                working
            });
            if !more.unwrap_or(false) { break }
        }).detach();
        cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            this.update_in(cx, |this, window, cx| {
                // Closed meanwhile, and perhaps opened again: that one makes its own.
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library && Arc::ptr_eq(&lib.graph.stop.0, &mine)) else { return };
                lib.graph.working = false;
                let (graph, said, lists) = match made { Ok(made) => made, Err(error) => return this.fail(format!("{error:#}"), cx) };
                // Opened over a paper, the graph shows where that one stands.
                let pick = if lib.graph.drawn.is_some() { lib.graph.again(&graph, &lib.adding) } else { lib.graph.from.take().and_then(|id| graph.nodes.iter().position(|node| node.paper == id)).map(Pick::Node) };
                let shown = match pick { Some(Pick::Node(node)) => Some(node), _ => None };
                let drawn = Arc::new(Drawn::of(graph, said, lib.graph.most.max(MOST), !lib.graph.within, shown));
                (lib.graph.lists, lib.graph.drawn, lib.graph.pick) = (Some(lists), Some(drawn), pick);
                this.graph_show(window, cx);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// The canvas is told what there is to draw and what is picked.
    fn graph_show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(drawn) = lib.graph.drawn.clone() else { return };
        if lib.graph.view.is_none() {
            let view = cx.new(|cx| GraphView::new(drawn.clone(), cx));
            let heard = cx.subscribe_in(&view, window, |this, _, event: &GraphEvent, window, cx| match event {
                GraphEvent::Pick(pick) => this.run_cite_graph(Do::Pick(*pick), window, cx),
                GraphEvent::Open(node) => this.run_cite_graph(Do::Open(*node), window, cx),
            });
            (lib.graph.view, lib.graph._heard) = (Some(view), Some(heard));
        }
        let pick = lib.graph.pick;
        if let Some(view) = &lib.graph.view { view.update(cx, |view, cx| view.set(drawn, pick, cx)) }
    }

    pub(crate) fn run_cite_graph(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match what {
            Do::Toggle if lib.graph.open && !lib.finding.open => return self.run_cite_graph(Do::Close, window, cx),
            Do::Toggle => {
                let of = (lib.marked.len() > 1).then(|| lib.marked.clone());
                return self.graph_open(of, window, cx);
            }
            Do::Of(papers) => return self.graph_open(Some(papers), window, cx),
            Do::Whole => (lib.graph.of, lib.graph.most, lib.graph.stale) = (None, MOST, true),
            Do::Close => {
                // What was read of the PDFs is in the library; the rest is made again in a moment.
                let (within, adding) = (lib.graph.within, lib.graph.asking.take());
                lib.graph = CiteGraph { within, asking: adding, ..Default::default() };
            }
            Do::Pick(pick) => {
                if pick == lib.graph.pick { return }
                lib.graph.pick = pick;
                lib.graph.scroll.set_offset(point(px(0.), px(0.)));
                lib.graph.unfolded.remove(&Part::Cites);
                lib.graph.unfolded.remove(&Part::Cited);
                let drawn = lib.graph.drawn.clone();
                match (pick, drawn) {
                    (Some(Pick::Node(at)), Some(drawn)) => {
                        // Not on the canvas yet, though it has ties: it is drawn with them.
                        let node = drawn.graph.nodes.get(at);
                        if !drawn.spots.contains_key(&at) && node.is_some_and(|node| node.cited + node.cites > 0) { self.graph_redraw(cx) }
                        // The paper open beside the graph is the one picked.
                        let paper = node.map(|node| node.paper.clone()).filter(|paper| !paper.is_empty());
                        if let Some(paper) = paper && self.lib.as_ref().is_some_and(|lib| lib.selected.as_ref().is_some_and(|open| *open != paper)) { self.run(Cmd::Select(paper), window, cx) }
                    }
                    (Some(Pick::Edge(edge)), _) => self.graph_why(edge, cx),
                    _ => {}
                }
                self.graph_show(window, cx);
            }
            Do::Outside => {
                lib.graph.within = !lib.graph.within;
                self.graph_redraw(cx);
                self.graph_show(window, cx);
            }
            Do::More => {
                lib.graph.most = lib.graph.most.max(MOST) * MORE;
                self.graph_redraw(cx);
                self.graph_show(window, cx);
            }
            Do::Unfold(part) => if !lib.graph.unfolded.remove(&part) { lib.graph.unfolded.insert(part); },
            Do::Add(at) => {
                let Some(node) = lib.graph.node(at) else { return };
                // A DOI read off a page may have been printed in pieces: only Crossref's own is taken at its word.
                let (entry, doi) = (node.entry.text.clone(), if node.entry.page == 0 { node.entry.doi.clone() } else { String::new() });
                self.add_reference(entry, doi, window, cx);
            }
            Do::Open(at) => {
                let Some(paper) = lib.graph.node(at).map(|node| node.paper.clone()).filter(|paper| !paper.is_empty()) else { return };
                self.run(Cmd::OpenPaper(paper, Tab::Info), window, cx);
            }
            Do::Ask => {
                match lib.graph.asking.as_mut() {
                    Some(asking) => asking.queue.clear(),
                    None => {
                        let Some(queue) = lib.graph.drawn.as_ref().map(|drawn| drawn.said.askable.iter().cloned().collect::<VecDeque<_>>()).filter(|queue| !queue.is_empty()) else { return };
                        let many = queue.len();
                        lib.graph.asking = Some(Asking { total: many, queue, ..Default::default() });
                        for _ in 0..TOGETHER.min(many) { self.graph_ask(cx) }
                    }
                }
            }
            Do::See(n) => {
                let Some((paper, passage, _)) = self.graph_passage(n) else { return };
                self.run(Cmd::GotoFile(paper, None, Some(passage.page), passage.selected.text), window, cx);
            }
            Do::Check(n) => {
                let Some((paper, passage, entries)) = self.graph_passage(n) else { return };
                self.cite_check_of(paper, passage.page, passage.selected, entries, false, cx);
            }
            Do::Hand => {
                let Some(drawn) = lib.graph.drawn.clone() else { return };
                let text = drawn.graph.record(|node| lib.keys.key(&node.paper).map_or_else(|| node.name.clone(), wisp_core::mention::paper_token));
                // In a conversation of its own, unless nothing was said yet in the one there is.
                self.cite_check_room(window, cx);
                let Some(lib) = self.lib.as_mut() else { return };
                // A chip at the box, as a long paste is: what the assistant is given is seen, and can be taken away.
                lib.library_chat.pastes.push(crate::chat_state::PendingPaste::from_text(text, None));
                let input = lib.library_chat.input.clone();
                if input.read(cx).text().trim().is_empty() { input.update(cx, |input, cx| input.set_text(t("根据这张引文图，说说这批文献的脉络：分成哪几个方向，各自从哪几篇来，之间靠哪些文献连着，还缺哪些该读的。"), cx)) }
                self.run(Cmd::SetPage(Page::Ask), window, cx);
                input.read(cx).focus(window);
            }
        }
        cx.notify();
    }

    fn graph_open(&mut self, of: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_page(Page::Papers, None, window, cx);
        if self.lib.as_ref().is_some_and(|lib| lib.finding.open) { self.run_find(crate::library_find::Do::Close, window, cx) }
        // The graph wants the width: the paper that was open is picked in it, and opens again from there.
        let from = self.lib.as_ref().and_then(|lib| lib.selected.clone());
        if from.is_some() { self.select(None, window, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.graph.drawn.is_none() { lib.graph.from = from }
        (lib.graph.open, lib.graph.stale, lib.graph.most, lib.graph.of) = (true, true, MOST, of);
        lib.marked.clear();
        cx.notify();
    }

    /// The same graph drawn another way: more of it, or without what the library has not got.
    fn graph_redraw(&mut self, _: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(drawn) = &lib.graph.drawn else { return };
        let shown = match lib.graph.pick { Some(Pick::Node(node)) => Some(node), _ => None };
        lib.graph.drawn = Some(Arc::new(Drawn::of(drawn.graph.clone(), drawn.said.clone(), lib.graph.most.max(MOST), !lib.graph.within, shown)));
    }

    /// The next paper whose list Crossref is asked for, and the one after it.
    fn graph_ask(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(asking) = lib.graph.asking.as_mut() else { return };
        let Some((paper, doi)) = asking.queue.pop_front() else {
            if asking.out > 0 { return }
            // All of them came, or the rest was left.
            let Some(asking) = lib.graph.asking.take() else { return };
            lib.graph.lists = None;
            lib.graph.stale = true;
            if !asking.error.is_empty() { return self.fail(asking.error, cx) }
            let none = asking.done - asking.found;
            let said = if none == 0 { tn!("取到了 {n} 篇的参考文献表。", "Got the reference lists of {n}.", asking.found, "paper") } else { tf!("取到了 {} 篇的参考文献表；另有 {} 篇，出版商没有在 Crossref 登记。", "Got {} reference lists; for {} more the publisher registered none with Crossref.", asking.found, none) };
            return self.say(said, cx);
        };
        asking.out += 1;
        let library = lib.info.id.clone();
        let work = cx.background_executor().spawn(async move { reflist::deposited(&doi, &wisp_net::get_text) });
        cx.spawn(async move |this, cx| {
            let came = work.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) else { return };
                let Some(asking) = lib.graph.asking.as_mut() else { return };
                asking.out -= 1;
                // A DOI of another agency is one Crossref does not know: it has no list of it.
                let came = match came { Err(error) if error.contains("404") => Ok(vec![]), came => came };
                match came {
                    Ok(entries) => {
                        (asking.done, asking.found) = (asking.done + 1, asking.found + usize::from(!entries.is_empty()));
                        if let Err(error) = lib.store.save_deposited(&paper, &entries) { (asking.error, asking.queue) = (format!("{error:#}"), VecDeque::new()) }
                    }
                    Err(error) => (asking.error, asking.queue) = (crate::i18n::reasons(&error), VecDeque::new()),
                }
                this.graph_ask(cx);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// The sentences a tie stands in, looked for in the PDF of the paper that cites.
    fn graph_why(&mut self, edge: usize, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some((paper, entry)) = lib.graph.drawn.as_ref().and_then(|drawn| { let edge = drawn.graph.edges.get(edge)?; Some((drawn.graph.nodes[edge.from].paper.clone(), edge.entry.clone())) }) else { return };
        let key = (paper.clone(), entry.text.clone());
        if lib.graph.whys.contains_key(&key) { return }
        let Some(path) = lib.main_pdf(&paper).map(|file| lib.store.file_path(file)) else {
            lib.graph.whys.insert(key, Why::NoText);
            return;
        };
        lib.graph.whys.insert(key.clone(), Why::Reading);
        let library = lib.info.id.clone();
        let work = cx.background_executor().spawn(async move { citegraph::passages(std::fs::read(path).ok()?, &entry) });
        cx.spawn(async move |this, cx| {
            let came = work.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library && lib.graph.open) else { return };
                let why = came.map_or(Why::NoText, |(found, cited)| Why::Found(found.into_iter().map(|passage| {
                    let entries = passage.selected.cited.iter().map(|(_, at)| at.and_then(|at| cited.entries.get(at).cloned())).collect();
                    (passage, entries)
                }).collect()));
                lib.graph.whys.insert(key, why);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// The n-th sentence of the tie picked, with the paper it stands in and the entries it cites.
    fn graph_passage(&self, n: usize) -> Option<(String, Passage, Vec<Option<Entry>>)> {
        let graph = &self.lib.as_ref()?.graph;
        let Some(Pick::Edge(at)) = graph.pick else { return None };
        let drawn = graph.drawn.as_ref()?;
        let edge = drawn.graph.edges.get(at)?;
        let paper = drawn.graph.nodes[edge.from].paper.clone();
        let Some(Why::Found(found)) = graph.whys.get(&(paper.clone(), edge.entry.text.clone())) else { return None };
        let (passage, entries) = found.get(n)?.clone();
        Some((paper, passage, entries))
    }

    /// A step of `WISP_STUDY_DEV` (dev.rs).
    #[cfg(debug_assertions)]
    pub(crate) fn graph_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut words = arg.split(';');
        let name = words.next().unwrap_or("");
        let said: Vec<&str> = words.collect();
        let find = |words: &str| self.lib.as_ref().and_then(|lib| lib.graph.drawn.as_ref()).and_then(|drawn| drawn.graph.nodes.iter().position(|node| node.name.contains(words) || node.title.contains(words)));
        let n = said.first().and_then(|n| n.parse().ok()).unwrap_or(0);
        let what = match name {
            "" => Some(Do::Toggle),
            "none" => Some(Do::Pick(None)),
            "outside" => Some(Do::Outside),
            "more" => Some(Do::More),
            "ask" => Some(Do::Ask),
            "hand" => Some(Do::Hand),
            "whole" => Some(Do::Whole),
            "of" => self.lib.as_ref().map(|lib| Do::Of(lib.shown.iter().take(n).map(|&at| lib.papers[at].id.clone()).collect())),
            "see" => Some(Do::See(n)),
            "check" => Some(Do::Check(n)),
            "pick" => said.first().and_then(|words| find(words)).map(|at| Do::Pick(Some(Pick::Node(at)))),
            "add" => said.first().and_then(|words| find(words)).map(Do::Add),
            "tie" if said.len() == 2 => self.lib.as_ref().and_then(|lib| lib.graph.drawn.as_ref()).and_then(|drawn| {
                let like = |at: usize, words: &str| { let node = &drawn.graph.nodes[at]; node.name.contains(words) || node.title.contains(words) };
                drawn.graph.edges.iter().position(|edge| like(edge.from, said[0]) && like(edge.to, said[1]))
            }).map(|at| Do::Pick(Some(Pick::Edge(at)))),
            _ => None,
        };
        match what { Some(what) => self.run_cite_graph(what, window, cx), None => eprintln!("graph: nothing for {arg}") }
    }

    /// Esc on the graph: what is picked is let go, then the list is back. False when there is nothing of it on show.
    pub(crate) fn graph_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.page == Page::Papers && lib.graph.open) else { return false };
        let what = if lib.graph.pick.is_some() { Do::Pick(None) } else { Do::Close };
        self.run_cite_graph(what, window, cx);
        true
    }

    /// The line over the graph, where the column names are over the list: what it is of, how much is on it, what is done with it.
    pub(crate) fn render_graph_head(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let graph = &lib.graph;
        let roomy = width >= f32::from(text_px(560.));
        let (read, all) = (graph.read.0.load(Ordering::Relaxed), graph.read.1.load(Ordering::Relaxed));
        let said = match &graph.drawn {
            _ if graph.working && all > 0 => tf!("正在读参考文献表，{read} / {all}", "Reading reference lists, {read} / {all}"),
            None => t("正在整理引用关系…").into(),
            Some(drawn) => tf!("{}，{}", "{}, {}", tn!("{n} 篇文献", "{n}", drawn.said.here, "paper"), tn!("{n} 条引用", "{n}", drawn.said.ties, "citation")),
        };
        let button = |id: &'static str, icon: &'static str, words: String, lit: bool| {
            let color = if lit { Theme::accent() } else { Theme::text_secondary() };
            div().id(id).flex().flex_none().items_center().justify_center().gap(px(4.)).h(text_px(24.)).min_w(px(24.)).px(px(6.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).text_color(color).child(ui::icon(icon, 13., color))
                .map(|d| if roomy { d.child(words) } else { d.tooltip(ui::tip(words)) })
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(text_px(32.))
            .px(px(16.))
            .border_t_1()
            .border_b_1()
            .border_color(Theme::line())
            .bg(Theme::bg_sunken())
            .text_size(text_px(12.))
            .text_color(Theme::text_secondary())
            .when(graph.working, |d| d.child(ui::spinner("graph-working", 13., Theme::text_tertiary())))
            .when_some(graph.of.as_ref(), |d, of| d.child(
                div().id("graph-whole").flex().flex_none().items_center().gap(px(4.)).h(text_px(20.)).px(px(7.)).rounded(px(10.)).bg(Theme::accent_soft()).text_color(Theme::accent()).cursor_pointer()
                    .child(tf!("选中的 {} 篇", "{} selected", of.len()))
                    .child(ui::icon("x", 11., Theme::accent()))
                    .tooltip(ui::tip(t("改为整个列表的引文图")))
                    .on_click(self.on(Cmd::CiteGraph(Do::Whole), cx)),
            ))
            .child(div().flex_1().min_w_0().truncate().child(said))
            .when_some(graph.drawn.as_ref().filter(|drawn| drawn.left > 0), |d, drawn| d.child(button("graph-more", "plus", tf!("再画出 {} 篇", "Draw {} more", drawn.left.min(drawn.layout.spots.len() * (MORE - 1))), false).on_click(self.on(Cmd::CiteGraph(Do::More), cx))))
            .when(graph.drawn.as_ref().is_some_and(|drawn| !drawn.said.missing.is_empty()), |d| d.child(button("graph-outside", if graph.within { "eye-off" } else { "eye" }, t("库外文献").into(), !graph.within).on_click(self.on(Cmd::CiteGraph(Do::Outside), cx))))
            .when(graph.drawn.as_ref().is_some_and(|drawn| !drawn.graph.edges.is_empty()), |d| d.child(button("graph-hand", "message-square", t("交给助手").into(), false).on_click(self.on(Cmd::CiteGraph(Do::Hand), cx))))
            .child(ui::ghost_button("graph-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("回到文献列表（Esc）"))).on_click(self.on(Cmd::CiteGraph(Do::Close), cx)))
            .into_any_element()
    }

    /// The graph in the list's place, with its column beside it, or under it where the page is narrow.
    pub(crate) fn render_graph(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let Some(drawn) = lib.graph.drawn.clone() else {
            return div().flex().flex_1().items_center().justify_center().child(ui::spinner("graph-making", 18., Theme::text_tertiary())).into_any_element();
        };
        let stacked = width < STACK_UNDER;
        let column_w = if stacked { width } else { COLUMN_W };
        let canvas = match (&lib.graph.view, drawn.layout.spots.is_empty()) {
            (Some(view), false) => view.clone().into_any_element(),
            _ => {
                // A paper whose list is not known is never said to cite nothing.
                let (title, hint) = match drawn.said.unknown.len() {
                    0 => (t("这些文献之间没有引用关系"), t("它们既没有互相引用，也没有共同引用的文献。放宽筛选，或换一个标签看看。")),
                    unknown if unknown == drawn.said.here => (t("还不知道这些文献引用了什么"), t("参考文献表是从 PDF 里读出来的。给文献附上 PDF，或从 Crossref 获取出版商登记的那一份。")),
                    _ => (t("没有看到引用关系"), t("读出了参考文献表的几篇之间没有；其余的引用未知，给它们附上 PDF，或从 Crossref 获取参考文献表，再看一次。")),
                };
                ui::empty_state("waypoints", title, hint).size_full().into_any_element()
            }
        };
        let column = div().id("graph-column").flex().flex_col().size_full().overflow_y_scroll().track_scroll(&lib.graph.scroll).pb(px(16.)).children(self.graph_column(&drawn, column_w, cx));
        let column = div().relative().child(column).child(crate::scrollbar::scrollbar("graph-column-bar", lib.graph.scroll.clone()));
        if stacked {
            return div().flex().flex_col().flex_1().min_h_0()
                .child(div().flex_none().w(px(width)).h(relative(0.56)).border_b_1().border_color(Theme::line()).child(canvas))
                .child(column.flex_1().min_h_0().w(px(width)))
                .into_any_element();
        }
        div().flex().flex_1().min_h_0()
            .child(div().flex_none().w(px(width - column_w)).h_full().child(canvas))
            .child(column.flex_none().w(px(column_w)).h_full().border_l_1().border_color(Theme::line()))
            .into_any_element()
    }

    fn graph_column(&self, drawn: &Arc<Drawn>, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        match lib.graph.pick {
            Some(Pick::Node(at)) if at < drawn.graph.nodes.len() => self.graph_of_node(drawn, at, width, cx),
            Some(Pick::Edge(at)) if at < drawn.graph.edges.len() => self.graph_of_tie(drawn, &drawn.graph.edges[at], width, cx),
            _ => self.graph_overview(drawn, width, cx),
        }
    }

    /// A part's name, with how many it has and what it means on hover.
    fn graph_caption(&self, id: &'static str, label: &'static str, count: usize, tip: &'static str) -> AnyElement {
        div().id(id).flex().flex_none().items_center().gap(px(6.)).px(px(16.)).pt(px(16.)).pb(px(4.)).text_size(text_px(12.)).text_color(Theme::text_tertiary())
            .child(div().font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(t(label)))
            .when(count > 0, |d| d.child(count.to_string()))
            .when(!tip.is_empty(), |d| d.tooltip(ui::tip(t(tip))))
            .into_any_element()
    }

    /// A paper or a work as a row: its title, who and when, and what can be done with it at its end.
    fn graph_row(&self, part: Part, node: &Node, at: usize, width: f32, end: Option<(AnyElement, f32)>, cx: &mut Context<Self>) -> AnyElement {
        let title = ui::one_line(&node.title);
        // Without a title the whole entry stands for a work.
        let title = if title.is_empty() { t("（无题目）").to_string() } else if title.chars().count() > LONG { format!("{}…", title.chars().take(LONG).collect::<String>()) } else { title };
        // The words have a width in pixels: what wraps in a share of a row is measured wider than it is drawn.
        let (end, ends) = end.map_or((None, 0.), |(end, wide)| (Some(end), wide + 9.));
        let view = self.lib.as_ref().and_then(|lib| lib.graph.view.clone());
        // A paper with no author and no year is named by its title, which is there already.
        let under = Some(said(node)).filter(|said| *said != title);
        div()
            .id((SharedString::from(format!("graph-row-{part:?}")), at))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .pl(px(16.))
            .pr(px(10.))
            .py(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(Theme::hover()))
            .child(dot(node.kind, 8.))
            .child(
                div().flex().flex_col().flex_none().w(px(width - 43. - if end.is_some() { ends } else { 0. }))
                    .child(div().text_size(text_px(13.)).line_height(text_px(18.)).text_color(Theme::text()).child(SharedString::from(title)))
                    .children(under.map(|under| div().truncate().text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(SharedString::from(under)))),
            )
            .children(end)
            .on_hover(move |over, _, cx| if let Some(view) = &view { view.update(cx, |view, cx| view.mark(over.then_some(at), cx)) })
            .on_click(self.on(Cmd::CiteGraph(Do::Pick(Some(Pick::Node(at)))), cx))
            .into_any_element()
    }

    /// The end of a row: a work the library has not got is taken in.
    fn graph_add(&self, node: &Node, at: usize, cx: &mut Context<Self>) -> Option<(AnyElement, f32)> {
        if node.kind != Kind::Outside { return None }
        let state = self.lib.as_ref()?.adding.get(&node.entry.text);
        Some((self.render_add(at, &node.entry.text, state, Cmd::CiteGraph(Do::Add(at)), cx), 24.))
    }

    /// The first of a part's rows, and the way to the rest.
    fn graph_rows(&self, part: Part, nodes: &[usize], drawn: &Drawn, width: f32, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let open = self.lib.as_ref().is_some_and(|lib| lib.graph.unfolded.contains(&part));
        let most = if open || nodes.len() <= ROWS + 1 { nodes.len() } else { ROWS };
        for &at in &nodes[..most] { out.push(self.graph_row(part, &drawn.graph.nodes[at], at, width, self.graph_add(&drawn.graph.nodes[at], at, cx), cx)) }
        self.graph_rest(part, nodes.len(), most, open, out, cx);
    }

    fn graph_rest(&self, part: Part, all: usize, shown: usize, open: bool, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        if shown == all && !(open && all > ROWS + 1) { return }
        let words = if open { t("收起").to_string() } else { tf!("还有 {} 篇", "{} more", all - shown) };
        out.push(div().id((SharedString::from("graph-rest"), part as usize)).flex().flex_none().px(px(33.)).py(px(4.)).text_size(text_px(12.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.underline()).child(words).on_click(self.on(Cmd::CiteGraph(Do::Unfold(part)), cx)).into_any_element());
    }

    /// Nothing picked: what the graph as a whole says.
    fn graph_overview(&self, drawn: &Arc<Drawn>, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let (mut out, said) = (vec![], &drawn.said);
        if !said.core.is_empty() {
            out.push(self.graph_caption("graph-core", "被引最多", said.core.len(), "这批文献里至少有两篇引用它。「被引」只数这批文献，不是它在全世界的被引次数。"));
            self.graph_rows(Part::Core, &said.core, drawn, width, &mut out, cx);
        }
        if !said.bridges.is_empty() {
            out.push(self.graph_caption("graph-bridges", "连接不同部分", said.bridges.len(), "去掉它，图上原本连着的几部分就疏远了：常是综述，或把两个方向接起来的工作。"));
            self.graph_rows(Part::Bridges, &said.bridges, drawn, width, &mut out, cx);
        }
        if !said.missing.is_empty() {
            out.push(self.graph_caption("graph-missing", "多篇引用，文献库里没有", said.missing.len(), "这批文献里至少有两篇引用它。点右边的加号，查到它并加入文献库。"));
            self.graph_rows(Part::Missing, &said.missing, drawn, width, &mut out, cx);
        }
        if !said.unknown.is_empty() {
            out.push(self.graph_caption("graph-unknown", "引用未知", said.unknown.len(), "没有读出它们的参考文献表，所以不知道它们引用了什么；别的文献引用它们仍然画得出来。"));
            let asking = lib.graph.asking.as_ref();
            if !said.askable.is_empty() || asking.is_some() {
                let words = match asking {
                    Some(asking) => tf!("正在从 Crossref 获取，{} / {}", "Getting them from Crossref, {} / {}", asking.done, asking.total),
                    None => tn!("其中 {n} 篇可以改用出版商登记在 Crossref 的参考文献表，查询时会发送它们的 DOI。", "For {n} the list the publisher registered with Crossref can be used instead; looking it up sends the DOIs.", said.askable.len(), "paper"),
                };
                out.push(div().flex().flex_none().flex_col().items_start().gap(px(8.)).px(px(16.)).pt(px(2.)).pb(px(8.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                    .child(words)
                    .child(ui::secondary_button("graph-ask", if asking.is_some() { t("停止") } else { t("从 Crossref 获取") }).h(text_px(28.)).text_size(text_px(12.)).on_click(self.on(Cmd::CiteGraph(Do::Ask), cx)))
                    .into_any_element());
            }
            self.graph_rows(Part::Unknown, &said.unknown, drawn, width, &mut out, cx);
        }
        if !said.alone.is_empty() {
            out.push(self.graph_caption("graph-alone", "没有联系", said.alone.len(), "读出了参考文献表，但和这批文献既没有互相引用，也没有共同引用的文献。"));
            self.graph_rows(Part::Alone, &said.alone, drawn, width, &mut out, cx);
        }
        out
    }

    /// The way back from what is picked, over it.
    fn graph_back(&self, cx: &mut Context<Self>) -> AnyElement {
        div().flex().flex_none().items_center().px(px(8.)).pt(px(8.)).child(ui::ghost_button("graph-back", Some("arrow-left"), Some(t("整张图").into())).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::CiteGraph(Do::Pick(None)), cx))).into_any_element()
    }

    /// A paper or a work, and what it is tied to.
    fn graph_of_node(&self, drawn: &Arc<Drawn>, at: usize, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let node = &drawn.graph.nodes[at];
        let mut out = vec![self.graph_back(cx)];
        let adding = lib.adding.get(&node.entry.text);
        out.push(
            div().flex().flex_none().flex_col().items_start().gap(px(6.)).px(px(16.)).pt(px(6.)).pb(px(4.))
                .child(self.selectable("graph-title", node.title.clone(), cx).w(px(width - 32.)).text_size(text_px(14.)).line_height(text_px(21.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
                .children(Some(match node.kind { Kind::Here => said(node), Kind::Held => format!("{} · {}", said(node), t("在文献库里，不在当前列表")), Kind::Outside => format!("{} · {}", said(node), t("文献库里没有")) }).filter(|said| *said != node.title).map(|said| div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(said)))
                .child(match (node.kind, adding) {
                    (Kind::Outside, Some(Adding::Working)) => div().flex().items_center().gap(px(6.)).h(text_px(28.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::spinner("graph-adding", 13., Theme::text_tertiary())).child(t("正在查找并加入…")).into_any_element(),
                    (Kind::Outside, _) => ui::secondary_button("graph-add", t("加入文献库")).h(text_px(28.)).text_size(text_px(12.)).on_click(self.on(Cmd::CiteGraph(Do::Add(at)), cx)).into_any_element(),
                    _ => ui::secondary_button("graph-open", t("打开")).h(text_px(28.)).text_size(text_px(12.)).on_click(self.on(Cmd::CiteGraph(Do::Open(at)), cx)).into_any_element(),
                })
                .into_any_element(),
        );
        let (cites, cited) = drawn.graph.around(at);
        // What it cites: the library's own first, the most cited of them first. What cites it: the newest first.
        let order = |mut edges: Vec<usize>, end: fn(&Edge) -> usize, cites: bool| {
            let of = |edge: &usize| &drawn.graph.nodes[end(&drawn.graph.edges[*edge])];
            edges.sort_by_key(|edge| { let node = of(edge); (cites && node.kind == Kind::Outside, std::cmp::Reverse(if cites { node.cited } else { 0 }), std::cmp::Reverse(node.year)) });
            edges
        };
        for (part, id, label, edges, end) in [(Part::Cites, "graph-cites", "它引用", order(cites, |edge| edge.to, true), (|edge| edge.to) as fn(&Edge) -> usize), (Part::Cited, "graph-cited", "引用它的", order(cited, |edge| edge.from, false), (|edge| edge.from) as fn(&Edge) -> usize)] {
            if edges.is_empty() {
                let words = match node.kind {
                    Kind::Here if node.listed == Listed::Unknown => "没有读出它的参考文献表，不知道它引用了什么。",
                    Kind::Here => "它的参考文献表里没有图上的文献。",
                    Kind::Held => "它不在当前列表里，没有看它引用了什么。",
                    Kind::Outside => "",
                };
                if part == Part::Cites && !words.is_empty() { out.push(div().px(px(16.)).pt(px(16.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t(words)).into_any_element()) }
                continue;
            }
            out.push(self.graph_caption(id, label, edges.len(), ""));
            let open = lib.graph.unfolded.contains(&part);
            let most = if open || edges.len() <= 2 * ROWS { edges.len() } else { 2 * ROWS };
            for &edge in &edges[..most] {
                let other = end(&drawn.graph.edges[edge]);
                // The sentences are in the PDF of the one that cites.
                let from = &drawn.graph.nodes[drawn.graph.edges[edge].from];
                let why = (from.listed == Listed::Pdf).then(|| ui::icon_action(("graph-why", edge), "quote", Theme::text_tertiary(), t("看引用它的原句")).occlude().on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run(Cmd::CiteGraph(Do::Pick(Some(Pick::Edge(edge)))), window, cx);
                })));
                let add = self.graph_add(&drawn.graph.nodes[other], other, cx);
                let wide = if why.is_some() { 24. } else { 0. } + add.as_ref().map_or(0., |(_, wide)| *wide);
                let end = div().flex().flex_none().items_center().children(why).children(add.map(|(add, _)| add));
                out.push(self.graph_row(part, &drawn.graph.nodes[other], other, width, Some((end.into_any_element(), wide)), cx));
            }
            self.graph_rest(part, edges.len(), most, open, &mut out, cx);
        }
        out
    }

    /// One paper citing another: both, and the sentences it is done in.
    fn graph_of_tie(&self, drawn: &Arc<Drawn>, edge: &Edge, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let (from, to) = (&drawn.graph.nodes[edge.from], &drawn.graph.nodes[edge.to]);
        let mut out = vec![self.graph_back(cx)];
        out.push(self.graph_row(Part::Cited, from, edge.from, width, None, cx));
        out.push(div().flex_none().px(px(33.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("引用了")).into_any_element());
        out.push(self.graph_row(Part::Cites, to, edge.to, width, self.graph_add(to, edge.to, cx), cx));
        let note = |words: &'static str| div().flex_none().px(px(16.)).pt(px(16.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t(words)).into_any_element();
        match lib.graph.whys.get(&(from.paper.clone(), edge.entry.text.clone())) {
            None | Some(Why::NoText) => out.push(note("没有它的 PDF，或者 PDF 读不出文字，看不到引用处的原句。")),
            Some(Why::Reading) => out.push(div().flex().flex_none().items_center().gap(px(6.)).px(px(16.)).pt(px(16.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::spinner("graph-reading", 13., Theme::text_tertiary())).child(t("正在 PDF 里找引用处…")).into_any_element()),
            Some(Why::Found(found)) if found.is_empty() => out.push(note("参考文献表里有这一条，正文里没有认出引用它的句子。它可能只在图注、表格或补充材料里被引用。")),
            Some(Why::Found(found)) => {
                out.push(self.graph_caption("graph-whys", "引用处的原句", found.len(), ""));
                for (n, (passage, _)) in found.iter().enumerate() {
                    out.push(
                        div().flex().flex_none().flex_col().items_start().gap(px(4.)).px(px(16.)).pt(px(8.)).pb(px(6.))
                            .child(self.selectable(format!("graph-why-{n}"), passage.selected.text.clone(), cx).w(px(width - 32.)).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()))
                            .child(
                                div().flex().items_center().gap(px(2.)).ml(px(-8.))
                                    .child(ui::ghost_button(("graph-see", n), None, Some(tf!("第 {} 页", "p. {}", passage.page).into())).h(text_px(24.)).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(t("在 PDF 里看这一句"))).on_click(self.on(Cmd::CiteGraph(Do::See(n)), cx)))
                                    .child(ui::ghost_button(("graph-check", n), None, Some(t("引文核查").into())).h(text_px(24.)).text_size(text_px(12.)).tooltip(ui::tip(t("核查被引用的文献有没有说过这句话"))).on_click(self.on(Cmd::CiteGraph(Do::Check(n)), cx))),
                            )
                            .into_any_element(),
                    );
                }
            }
        }
        out.push(self.graph_caption("graph-entry", "参考文献表里的这一条", edge.entry.number.unwrap_or(0) as usize, ""));
        out.push(self.selectable("graph-entry-text", edge.entry.text.clone(), cx).flex_none().w(px(width - 32.)).mx(px(16.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{away, curve};

    #[test]
    fn a_line_is_under_the_pointer_when_it_is_near() {
        assert_eq!(away((0., 0.), (10., 0.), (5., 3.)), 3.);
        assert_eq!(away((0., 0.), (10., 0.), (14., 3.)), 5.);
        assert_eq!(away((2., 2.), (2., 2.), (2., 6.)), 4.);
        let ends = [0., 1.].map(|at| curve((1., 2.), ((5., 2.), (5., 8.)), (9., 8.), at));
        assert_eq!(ends, [(1., 2.), (9., 8.)]);
    }
}
