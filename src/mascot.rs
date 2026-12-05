//! Pixel-art researcher state machine and miniature progress-desk diorama.
//!
//! Driven by real task state (`Activity`, `done / total`) and rendered directly
//! via GPUI `canvas` + `paint_quad` using `Theme::*` semantic tokens so light
//! and dark themes, high contrast, and all seven library accents match.
//!
//! Two drawings, by how much room there is: the desk (`desk`, `desk_large`), a scene with the researcher at work
//! and the run's progress as two piles of paper, and the face (`inline`, `inline_large`), which is what a line of
//! text has room for. Either is drawn in cells of whole pixels of the screen (`whole_cell`).

use crate::theme::{self, Theme};
use crate::ui;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How wide a frame of the desk's researcher is; its frames are checked against it.
#[cfg(test)]
const SPRITE_W: usize = 16;
const DESK_SPRITE_H: usize = 15;
const SCENE_W: f32 = 38.;
const SCENE_H: f32 = 26.;
const MAX_STACK_SHEETS: usize = 6;

/// What the pixel researcher is doing right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Activity {
    Reading,
    Searching,
    Thinking,
    Writing,
    Drawing,
    Compacting,
    Importing,
    #[allow(dead_code)]
    Listening,
    WaitingUser,
    /// Nothing to do: the face on the box of a conversation between two questions.
    Idle,
    Done,
    Paused,
}

impl Activity {
    /// Map a formatted tool call line (e.g. `"检索全文：query"`) to an activity.
    pub fn from_tool_call(call: &str) -> Self {
        let title = call.split('：').next().unwrap_or(call).trim();
        if ["搜", "检", "查", "找", "期刊"].iter().any(|k| title.contains(k)) {
            Self::Searching
        } else if ["导入", "导出", "保存笔记", "新建文献库", "整理"].iter().any(|k| title.contains(k)) {
            Self::Importing
        } else if ["写", "改", "批注", "大纲", "幻灯片", "引用", "翻译", "预览笔记"].iter().any(|k| title.contains(k)) {
            Self::Writing
        } else if title.contains('画') && !title.contains("导图") {
            Self::Drawing
        } else if ["读", "看", "附表", "导图", "筛选", "词条", "文献库"].iter().any(|k| title.contains(k)) {
            Self::Reading
        } else {
            Self::Thinking
        }
    }

    /// Map a background batch run's state to an activity.
    pub fn from_run(running: bool, done: usize, total: usize, active: Self) -> Self {
        if running {
            active
        } else if total > 0 && done >= total {
            Self::Done
        } else {
            Self::Paused
        }
    }

    fn is_looping(self) -> bool {
        !matches!(self, Self::Done | Self::Paused)
    }
}

/// Compute `(left_todo_sheets, right_done_sheets)` bound to `done / total`.
pub fn paper_stacks(done: usize, total: usize, max_sheets: usize) -> (usize, usize) {
    if total == 0 || max_sheets == 0 {
        return (0, 0);
    }
    let clamped = done.min(total);
    let left = if clamped >= total {
        0
    } else {
        (((total - clamped) as f32 / total as f32) * max_sheets as f32).ceil().clamp(1.0, max_sheets as f32) as usize
    };
    let right = if clamped == 0 {
        0
    } else {
        ((clamped as f32 / total as f32) * max_sheets as f32).ceil().clamp(1.0, max_sheets as f32) as usize
    };
    (left, right)
}

/// Miniature researcher-at-desk diorama (`76 × 52` logical px).
pub fn desk(id: impl std::fmt::Display, activity: Activity, progress: Option<(usize, usize)>) -> AnyElement {
    desk_sized(id, activity, progress, 2.0)
}

/// Larger researcher-at-desk diorama (`114 × 78` logical px), e.g. for figure drawing.
pub fn desk_large(id: impl std::fmt::Display, activity: Activity, progress: Option<(usize, usize)>) -> AnyElement {
    desk_sized(id, activity, progress, 3.0)
}

/// The researcher's face beside a line of text (`24 × 18` logical px, cells of two): a card's waiting line, a heading.
pub fn inline(id: impl std::fmt::Display, activity: Activity) -> AnyElement {
    inline_sized(id, activity, 2.)
}

/// The face on a line it has to itself (`36 × 27` logical px, cells of three): the one line of a conversation that
/// says the assistant is at work.
pub fn inline_large(id: impl std::fmt::Display, activity: Activity) -> AnyElement {
    inline_sized(id, activity, 3.)
}

/// The face in cells of `cell` logical pixels. There is no size in between: a cell is a whole number of pixels,
/// or its edges are soft and the face cannot be made out (what sixteen cells in eighteen pixels looked like).
fn inline_sized(id: impl std::fmt::Display, activity: Activity, cell: f32) -> AnyElement {
    if !theme::work_animation() {
        return quiet_inline(id, activity, if cell > 2. { 19. } else { 18. });
    }
    let face = move |beat: usize| canvas(|_, _, _| (), move |bounds, _, window, _| paint_inline(bounds, cell, activity, beat, window)).size_full();
    let frame = move |beat: usize| div().flex_none().w(px(INLINE_W as f32 * cell)).h(px(INLINE_H as f32 * cell)).child(face(beat)).into_any_element();
    // With nothing to do it stands here; what it does of itself on the box of a conversation is `idler`.
    if !activity.is_looping() || activity == Activity::Idle {
        return frame(0);
    }
    // Keyed by what it does as well: another activity begins its loop anew.
    let beats = Beats::new(format!("{id}-{activity:?}"), INLINE_BEATS, frame);
    // Waiting it is still for most of its beats, and nothing beside it counts the time: it is drawn when its picture
    // changes. At work a time is counted beside it, which every beat keeps right.
    if activity == Activity::WaitingUser { beats.resting(move |one, other| inline_frame(activity, one) == inline_frame(activity, other)).into_any_element() } else { beats.into_any_element() }
}

fn quiet_inline(id: impl std::fmt::Display, activity: Activity, size_px: f32) -> AnyElement {
    let icon_size = (size_px - 5.).max(11.);
    match activity {
        Activity::WaitingUser => ui::icon("info", icon_size.max(13.), Theme::accent()).into_any_element(),
        Activity::Idle => div().into_any_element(),
        Activity::Done => ui::icon("check", icon_size.max(13.), Theme::success()).into_any_element(),
        Activity::Paused => ui::icon("pause", icon_size.max(12.), Theme::text_tertiary()).into_any_element(),
        _ => ui::spinner(SharedString::from(format!("{id}-quiet")), icon_size, Theme::accent()).into_any_element(),
    }
}

fn desk_sized(id: impl std::fmt::Display, activity: Activity, progress: Option<(usize, usize)>, scale: f32) -> AnyElement {
    if !theme::work_animation() {
        return quiet_desk(id, activity, scale);
    }
    let w = SCENE_W * scale;
    let h = SCENE_H * scale;
    let card = move |beat: usize| {
        let scene = canvas(|_, _, _| (), move |bounds, _, window, _| paint_desk_scene(bounds, scale, activity, progress, beat, window)).size_full();
        div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_body()).overflow_hidden().child(scene).into_any_element()
    };
    let id = format!("{id}-{activity:?}");
    match activity {
        Activity::Paused => card(0),
        // Twelve beats of being pleased, and it rests in the last.
        Activity::Done => Beats::new(id, DESK_DONE_BEATS, card).once().into_any_element(),
        _ => Beats::new(id, DESK_BEATS, card).into_any_element(),
    }
}

fn quiet_desk(id: impl std::fmt::Display, activity: Activity, scale: f32) -> AnyElement {
    let w = (21. * scale).round();
    let h = (27. * scale).round();
    let lines = [1., 1., 1., 0.6].map(|width| div().h(px(2.)).w(relative(width)).rounded_full().bg(Theme::line_strong()));
    let sheet = div()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .justify_center()
        .gap(px(6.))
        .w(px(w))
        .h(px(h))
        .px(px(8.))
        .rounded(px(4.))
        .border_1()
        .border_color(Theme::line_strong())
        .bg(Theme::bg_body())
        .children(lines);
    if !activity.is_looping() {
        return sheet.into_any_element();
    }
    let scan = div().absolute().left(px(-4.)).right(px(-4.)).h(px(2.)).rounded_full().bg(Theme::accent());
    sheet
        .child(scan.with_animation(SharedString::from(format!("{id}-quiet-scan")), Animation::new(Duration::from_millis(2400)).repeat().with_easing(pulsating_between(0., 1.)), move |line, at| {
            line.top(px(5. + (h - 12.) * at))
        }))
        .into_any_element()
}

// ---- drawn in beats
//
// The researcher moves in beats of a fifth of a second, and a drawing in beats is drawn anew when its picture
// changes, not with every frame of the screen. `with_animation` asks for the next frame each time it is drawn, and a
// frame is the whole window, laid out anew: the face idling on the box of a long conversation had that conversation
// laid out with every frame for a blink every eight seconds, and on Windows a file dialog of the system, which runs
// on the window's own thread, waited behind those frames with 「正在处理…」 (issue 374).

/// How long a beat lasts.
const BEAT_MS: u64 = 200;
/// Beats in one loop of the researcher at the desk, and in its being pleased once a run is done.
const DESK_BEATS: usize = 32;
const DESK_DONE_BEATS: usize = 12;

/// For how many beats from `beat` the picture stays as it is; `None` when it does not change again. `same` says
/// whether two beats are one picture.
fn held(beat: usize, count: usize, once: bool, same: impl Fn(usize, usize) -> bool) -> Option<usize> {
    if once { return (beat + 1..count).find(|later| !same(beat, *later)).map(|later| later - beat) }
    (1..count).find(|ahead| !same(beat, (beat + ahead) % count))
}

/// A drawing of `count` beats: `draw` is asked for the beat on show, and the view it stands in is drawn again when
/// the picture changes, by a timer. Nothing is asked of the frames in between.
pub(crate) struct Beats {
    id: ElementId,
    count: usize,
    once: bool,
    same: Option<Box<dyn Fn(usize, usize) -> bool>>,
    draw: Box<dyn Fn(usize) -> AnyElement>,
    /// How long a beat lasts, in milliseconds.
    every: u64,
    /// Counted from when the window began, not from when it was first drawn: every drawing of the kind is in the
    /// same beat, so several turning at once ask for one frame a beat, not one each.
    together: bool,
}

/// When the beats of drawings counted `together` began.
static TOGETHER: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// When a drawing began, and whether a timer is on its way to draw it again.
struct BeatClock {
    start: Instant,
    waking: Rc<Cell<bool>>,
}

impl Beats {
    fn new(id: String, count: usize, draw: impl Fn(usize) -> AnyElement + 'static) -> Self {
        Self { id: SharedString::from(id).into(), count: count.max(1), once: false, same: None, draw: Box::new(draw), every: BEAT_MS, together: false }
    }

    /// A drawing that turns: `count` beats of `every` milliseconds, in step with every other one (`together`). The
    /// turning mark (`ui::spinner`) is one.
    pub(crate) fn turning(id: ElementId, count: usize, every: u64, draw: impl Fn(usize) -> AnyElement + 'static) -> Self {
        Self { id, count: count.max(1), once: false, same: None, draw: Box::new(draw), every: every.max(1), together: true }
    }

    /// Beats of another length than a fifth of a second.
    fn every(mut self, milliseconds: u64) -> Self {
        self.every = milliseconds.max(1);
        self
    }

    /// Played once: it stays in its last beat.
    fn once(mut self) -> Self {
        self.once = true;
        self
    }

    /// Beats that are one picture are not drawn twice: `same` tells them.
    fn resting(mut self, same: impl Fn(usize, usize) -> bool + 'static) -> Self {
        self.same = Some(Box::new(same));
        self
    }
}

impl IntoElement for Beats {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Beats {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, global_id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, AnyElement) {
        window.with_element_state(global_id.unwrap(), |clock: Option<BeatClock>, window| {
            let clock = clock.unwrap_or_else(|| BeatClock { start: if self.together { *TOGETHER } else { Instant::now() }, waking: Rc::default() });
            let passed = (clock.start.elapsed().as_millis() / self.every as u128) as usize;
            let beat = if self.once { passed.min(self.count - 1) } else { passed % self.count };
            let ahead = match &self.same {
                Some(same) => held(beat, self.count, self.once, same),
                None => held(beat, self.count, self.once, |one, other| one == other),
            };
            // One timer at a time: a drawing asked for by something else in between finds this one on its way.
            if let Some(ahead) = ahead && !clock.waking.get() {
                clock.waking.set(true);
                let (view, waking) = (window.current_view(), clock.waking.clone());
                // The beat the picture changes in is always ahead: `passed` is rounded down.
                let wait = (clock.start + Duration::from_millis((passed + ahead) as u64 * self.every)).saturating_duration_since(Instant::now());
                let timer = cx.background_executor().timer(wait);
                cx.spawn(async move |cx| {
                    timer.await;
                    waking.set(false);
                    cx.update(|cx| cx.notify(view)).ok();
                })
                .detach();
            }
            let mut element = (self.draw)(beat);
            ((element.request_layout(window, cx), element), clock)
        })
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, element: &mut AnyElement, window: &mut Window, cx: &mut App) {
        element.prepaint(window, cx);
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, element: &mut AnyElement, _: &mut (), window: &mut Window, cx: &mut App) {
        element.paint(window, cx);
    }
}

// ---- semantic colour palette & crisp pixel painting

fn palette_color(glyph: u8) -> Option<Hsla> {
    match glyph {
        b'.' | b' ' => None,
        b'#' => Some(Theme::text()),
        b'@' => Some(Theme::text_secondary()),
        b'+' => Some(Theme::text_tertiary()),
        b'-' => Some(Theme::line_strong()),
        b'w' => Some(Theme::bg_body()),
        b'p' => Some(Theme::bg_sunken()),
        b'*' => Some(Theme::accent()),
        b's' => Some(Theme::accent_soft()),
        b'g' => Some(Theme::success()),
        b'y' => Some(Theme::warning()),
        _ => None,
    }
}

/// A cell of `nominal` logical pixels as this screen can draw it: a whole number of the screen's own pixels. A cell
/// that ends between two of them is drawn with soft edges, and pixel art of soft edges is a blur: at 125 % two
/// logical pixels are two and a half of the screen's. `grow` takes the nearer whole number, for a sprite that may
/// reach a little past its box; without it the cell only gets smaller, for one that has to stay inside.
pub(crate) fn whole_cell(nominal: f32, scale_factor: f32, grow: bool) -> f32 {
    let device = nominal * scale_factor;
    (if grow { device.round() } else { device.floor() }).max(1.) / scale_factor
}

/// A coordinate moved to the nearest pixel of the screen.
fn on_pixel(at: f32, scale_factor: f32) -> f32 {
    (at * scale_factor).round() / scale_factor
}

/// A rectangle of the grid, each edge on a pixel of the screen: neighbours share their edges, so no line shows between them.
pub(crate) fn paint_rect(origin: Point<Pixels>, scale: f32, gx: f32, gy: f32, gw: f32, gh: f32, color: Hsla, window: &mut Window) {
    let scale_factor = window.scale_factor();
    let edge = |from: Pixels, cells: f32| px(on_pixel(f32::from(from) + cells * scale, scale_factor));
    let rect = Bounds::from_corners(point(edge(origin.x, gx), edge(origin.y, gy)), point(edge(origin.x, gx + gw), edge(origin.y, gy + gh)));
    window.paint_quad(fill(rect, color));
}

/// Rows of glyphs, a rectangle for each run of one colour.
fn paint_grid<Row: AsRef<[u8]>>(origin: Point<Pixels>, scale: f32, rows: &[Row], color_of: fn(u8) -> Option<Hsla>, window: &mut Window) {
    for (y, row) in rows.iter().enumerate() {
        let bytes = row.as_ref();
        let mut x = 0;
        while x < bytes.len() {
            let ch = bytes[x];
            let start = x;
            while x < bytes.len() && bytes[x] == ch {
                x += 1;
            }
            if let Some(color) = color_of(ch) {
                paint_rect(origin, scale, start as f32, y as f32, (x - start) as f32, 1., color, window);
            }
        }
    }
}

// ---- desk diorama scene (38 × 26 grid)

fn researcher_holds_mug(activity: Activity, beat: usize) -> bool {
    match activity {
        Activity::Reading | Activity::Writing | Activity::Thinking => (24..=29).contains(&beat),
        Activity::Searching => (27..=29).contains(&beat),
        Activity::Drawing => (26..=29).contains(&beat),
        Activity::Done => beat >= 4,
        _ => false,
    }
}

fn paint_desk_scene(bounds: Bounds<Pixels>, scale: f32, activity: Activity, progress: Option<(usize, usize)>, beat: usize, window: &mut Window) {
    // Cells of whole pixels that fit the card, and the scene in the middle of what a smaller cell leaves free.
    let scale = whole_cell(scale, window.scale_factor(), false);
    let origin = point(bounds.origin.x + (bounds.size.width - px(SCENE_W * scale)) / 2., bounds.origin.y + (bounds.size.height - px(SCENE_H * scale)) / 2.);
    let sprite_origin = point(px(f32::from(origin.x) + 10. * scale), px(f32::from(origin.y) + 4. * scale));

    // 1. Desk surface, underside shadow, and legs.
    paint_rect(origin, scale, 2., 19., 34., 1., Theme::line_strong(), window);
    paint_rect(origin, scale, 3., 20., 32., 1., Theme::bg_sunken(), window);
    paint_rect(origin, scale, 4., 21., 2., 4., Theme::line_strong(), window);
    paint_rect(origin, scale, 32., 21., 2., 4., Theme::line_strong(), window);

    // 2. Props & real-progress paper stacks on the desk.
    let holding_mug = researcher_holds_mug(activity, beat);
    let mut mug_x = Some(25.);
    match progress {
        Some((done, total)) => {
            let (left, right) = paper_stacks(done, total, MAX_STACK_SHEETS);
            paint_paper_stack(origin, scale, 2., 18., left, false, false, window);
            paint_paper_stack(origin, scale, 29., 18., right, true, activity == Activity::Done, window);
            // Flying paper arc from left stack to right stack on page-flip beats.
            if activity == Activity::Reading && left > 0 && beat < 24 && beat % 8 == 3 {
                paint_rect(origin, scale, 18., 8., 3., 2., Theme::accent(), window);
                paint_rect(origin, scale, 19., 9., 1., 1., Theme::bg_body(), window);
            }
            if activity == Activity::Reading && left > 0 && beat < 24 && beat % 8 == 4 {
                paint_rect(origin, scale, 24., 10., 3., 2., Theme::accent(), window);
                paint_rect(origin, scale, 25., 11., 1., 1., Theme::bg_body(), window);
            }
        }
        None => match activity {
            Activity::Drawing => {
                mug_x = Some(4.);
                paint_easel(origin, scale, beat, window);
            }
            Activity::Importing => {
                let carried = (beat / 4) % 4 + 1;
                paint_paper_stack(origin, scale, 2., 18., 4 - (carried % 3), false, false, window);
                paint_bookshelf(origin, scale, carried, window);
                mug_x = Some(24.);
            }
            Activity::Compacting => {
                paint_paper_stack(origin, scale, 2., 18., 5 - (beat % 4), false, false, window);
                paint_scroll_bundle(origin, scale, beat, window);
            }
            _ => {
                paint_paper_stack(origin, scale, 2., 18., 3, false, false, window);
                paint_pen_cup(origin, scale, window);
            }
        },
    }

    // Always keep the researcher's steaming coffee mug on the desk unless they are holding it!
    if !holding_mug && let Some(mx) = mug_x {
        paint_desk_mug(origin, scale, mx, beat, window);
    }

    // 3. Pixel researcher sprite (16 × 15 at gx=10, gy=4).
    paint_grid(sprite_origin, scale, desk_sprite(activity, beat), palette_color, window);

    // 4. Activity status badge on paused/done states.
    if activity == Activity::Paused {
        paint_grid(point(px(f32::from(origin.x) + 27. * scale), px(f32::from(origin.y) + 4. * scale)), scale, PAUSE_MARK, palette_color, window);
    }
}

fn paint_paper_stack(origin: Point<Pixels>, scale: f32, x: f32, base_y: f32, sheets: usize, done_side: bool, finished: bool, window: &mut Window) {
    for idx in 0..sheets {
        let y = base_y - (idx as f32 * 2.);
        let jitter = if idx % 2 == 1 { 0.5 } else { 0. };
        paint_rect(origin, scale, x + jitter, y - 1., 6., 1., Theme::bg_body(), window);
        paint_rect(origin, scale, x + jitter, y, 6., 1., Theme::line_strong(), window);
        if done_side && idx + 1 == sheets {
            let mark = if finished { Theme::success() } else { Theme::accent() };
            paint_rect(origin, scale, x + jitter + 4., y - 1., 2., 1., mark, window);
        }
    }
}

/// The steam over the mug, beat by beat: the column of the mug its lower puff is over, and the one the puff above has
/// drifted to. A dot is a beat without any.
const PUFF: &[u8; DESK_BEATS] = b"11221112211221.122112221.2211221";
const DRIFTED: &[u8; DESK_BEATS] = b"22221112122222.212122111.1212222";
/// Both puffs of a beat, the lower one first; 0 is none.
static STEAM: [[u8; 2]; DESK_BEATS] = {
    let mut steam = [[0; 2]; DESK_BEATS];
    let mut beat = 0;
    while beat < DESK_BEATS {
        if PUFF[beat] != b'.' { steam[beat] = [PUFF[beat] - b'0', DRIFTED[beat] - b'0'] }
        beat += 1;
    }
    steam
};

fn paint_desk_mug(origin: Point<Pixels>, scale: f32, x: f32, beat: usize, window: &mut Window) {
    // Mug body + rim + handle
    paint_rect(origin, scale, x, 16., 3., 1., Theme::bg_body(), window);
    paint_rect(origin, scale, x, 17., 3., 2., Theme::text_secondary(), window);
    paint_rect(origin, scale, x + 3., 17., 1., 2., Theme::text_tertiary(), window);
    // Steam: straight up or curling, and now and then none.
    for (column, y, color) in [(STEAM[beat % DESK_BEATS][0], 14., Theme::text_tertiary()), (STEAM[beat % DESK_BEATS][1], 13., Theme::line_strong())] {
        if column > 0 { paint_rect(origin, scale, x + f32::from(column), y, 1., 1., color, window) }
    }
}

fn paint_pen_cup(origin: Point<Pixels>, scale: f32, window: &mut Window) {
    paint_rect(origin, scale, 31., 16., 3., 3., Theme::line_strong(), window);
    paint_rect(origin, scale, 32., 14., 1., 2., Theme::accent(), window);
    paint_rect(origin, scale, 33., 15., 1., 1., Theme::text_tertiary(), window);
}

fn paint_easel(origin: Point<Pixels>, scale: f32, beat: usize, window: &mut Window) {
    // Easel legs + shelf
    paint_rect(origin, scale, 30., 6., 1., 1., Theme::text_tertiary(), window);
    paint_rect(origin, scale, 28., 15., 1., 4., Theme::text_tertiary(), window);
    paint_rect(origin, scale, 33., 15., 1., 4., Theme::text_tertiary(), window);
    paint_rect(origin, scale, 27., 15., 8., 1., Theme::line_strong(), window);
    // Canvas frame + white surface
    paint_rect(origin, scale, 27., 7., 8., 8., Theme::line_strong(), window);
    paint_rect(origin, scale, 28., 8., 6., 6., Theme::bg_body(), window);
    // Progressive pixel strokes on canvas
    let stage = (beat / 4) % 6;
    paint_rect(origin, scale, 29., 11., 4., 2., Theme::accent_soft(), window);
    if stage >= 1 {
        paint_rect(origin, scale, 29., 9., 2., 2., Theme::accent(), window);
    }
    if stage >= 2 {
        paint_rect(origin, scale, 31., 10., 2., 1., Theme::text_secondary(), window);
    }
    if stage >= 3 {
        paint_rect(origin, scale, 30., 12., 3., 1., Theme::accent(), window);
    }
    if stage >= 4 {
        paint_rect(origin, scale, 32., 9., 1., 1., Theme::warning(), window);
    }
}

fn paint_bookshelf(origin: Point<Pixels>, scale: f32, count: usize, window: &mut Window) {
    paint_rect(origin, scale, 29., 10., 7., 9., Theme::line_strong(), window);
    paint_rect(origin, scale, 30., 11., 5., 7., Theme::bg_sunken(), window);
    let colors = [Theme::accent(), Theme::text_secondary(), Theme::success(), Theme::text_tertiary()];
    for (i, &color) in colors.iter().take(count).enumerate() {
        paint_rect(origin, scale, 30. + i as f32 * 1.2, 13., 1., 5., color, window);
    }
}

fn paint_scroll_bundle(origin: Point<Pixels>, scale: f32, beat: usize, window: &mut Window) {
    let squish = beat % 4;
    let h = (5 - squish).max(2) as f32;
    paint_rect(origin, scale, 29., 19. - h, 6., h, Theme::bg_body(), window);
    paint_rect(origin, scale, 29., 19. - h, 6., 1., Theme::line_strong(), window);
    paint_rect(origin, scale, 31., 19. - h, 2., h, Theme::accent(), window);
}

const PAUSE_MARK: &[&str] = &[
    ".yyy.",
    "y...y",
    "...y.",
    "..y..",
    ".....",
    "..y..",
];

// ---- desk researcher 16 × 15 frames

fn desk_sprite(activity: Activity, beat: usize) -> &'static [&'static str; DESK_SPRITE_H] {
    match activity {
        Activity::Reading => match beat {
            24 | 25 => DESK_COFFEE_LIFT,
            26 => DESK_COFFEE_SIP_A,
            27 => DESK_COFFEE_SIP_B,
            28 | 29 => DESK_COFFEE_SIP_A,
            30 | 31 => DESK_GLASSES_GLINT,
            b => match b % 4 {
                0 => DESK_READ_LEFT,
                1 => DESK_READ_MID,
                2 => DESK_READ_RIGHT,
                _ => DESK_READ_FLIP,
            },
        },
        Activity::Searching => match beat {
            24 | 25 => DESK_GLASSES_GLINT,
            26 => DESK_COFFEE_LIFT,
            27 => DESK_COFFEE_SIP_A,
            28 => DESK_COFFEE_SIP_B,
            29 => DESK_COFFEE_LIFT,
            30 | 31 => DESK_SEARCH_MID,
            b => match b % 4 {
                0 => DESK_SEARCH_LEFT,
                1 => DESK_SEARCH_MID,
                2 => DESK_SEARCH_RIGHT,
                _ => DESK_SEARCH_MID,
            },
        },
        Activity::Writing => match beat {
            24 | 25 => DESK_COFFEE_LIFT,
            26 => DESK_COFFEE_SIP_A,
            27 => DESK_COFFEE_SIP_B,
            28 | 29 => DESK_COFFEE_SIP_A,
            30 | 31 => DESK_GLASSES_GLINT,
            b => match b % 4 {
                0 => DESK_WRITE_A,
                1 => DESK_WRITE_B,
                2 => DESK_WRITE_C,
                _ => DESK_WRITE_B,
            },
        },
        Activity::Drawing => match beat {
            24 | 25 => DESK_DRAW_ADMIRE,
            26 => DESK_COFFEE_LIFT,
            27 => DESK_COFFEE_SIP_A,
            28 => DESK_COFFEE_SIP_B,
            29 => DESK_COFFEE_LIFT,
            30 | 31 => DESK_DRAW_ADMIRE,
            b => match b % 4 {
                0 => DESK_DRAW_A,
                1 => DESK_DRAW_B,
                2 => DESK_DRAW_C,
                _ => DESK_DRAW_B,
            },
        },
        Activity::Thinking => match beat {
            24 | 25 => DESK_COFFEE_LIFT,
            26 => DESK_COFFEE_SIP_A,
            27 => DESK_COFFEE_SIP_B,
            28 | 29 => DESK_COFFEE_SIP_A,
            30 | 31 => DESK_GLASSES_GLINT,
            b => match b % 4 {
                0 => DESK_THINK_A,
                1 => DESK_THINK_B,
                2 => DESK_THINK_C,
                _ => DESK_THINK_B,
            },
        },
        Activity::Importing => match beat {
            24 | 25 => DESK_WIPE_BROW,
            26..=29 => DESK_STRETCH,
            30 | 31 => DESK_GLASSES_GLINT,
            b => match b % 4 {
                0 => DESK_IMPORT_A,
                1 => DESK_IMPORT_B,
                2 => DESK_IMPORT_C,
                _ => DESK_IMPORT_B,
            },
        },
        Activity::Compacting => match beat {
            24 | 25 => DESK_WIPE_BROW,
            26..=29 => DESK_STRETCH,
            30 | 31 => DESK_GLASSES_GLINT,
            b => match b % 4 {
                0 => DESK_COMPACT_A,
                1 => DESK_COMPACT_B,
                2 => DESK_COMPACT_C,
                _ => DESK_COMPACT_B,
            },
        },
        Activity::Listening => match beat % 4 {
            0 => DESK_LISTEN_A,
            1 => DESK_LISTEN_B,
            2 => DESK_LISTEN_C,
            _ => DESK_LISTEN_B,
        },
        Activity::WaitingUser | Activity::Idle => match beat % 4 {
            0 | 2 => DESK_WAIT_A,
            _ => DESK_WAIT_B,
        },
        Activity::Done => match beat {
            0..=3 => DESK_DONE_CELEBRATE,
            4 | 5 => DESK_COFFEE_SIP_A,
            6..=8 => DESK_COFFEE_SIP_B,
            _ => DESK_DONE_REST,
        },
        Activity::Paused => DESK_PAUSED,
    }
}

const DESK_READ_LEFT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...##ww###ww#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "...+wwww*wwww+..",
    "..+wwwwww*wwww+.",
    "..------------..",
];

const DESK_READ_MID: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "...+wwww*wwww+..",
    "..+wwwwww*wwww+.",
    "..------------..",
];

const DESK_READ_RIGHT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "...+wwww*wwww+..",
    "..+wwwwww*wwww+.",
    "..------------..",
];

const DESK_READ_FLIP: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@+*+..",
    "....@@@@@@@*w*..",
    "...+wwww*www*+..",
    "..+wwwwww*wwww+.",
    "..------------..",
];

const DESK_SEARCH_LEFT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...##ww###ww#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "..***@@@@@@@....",
    ".*ss*+@@@@@@+...",
    "..***@@@@@@@+...",
    "...+wwwwwwww+...",
    "..+wwwwwwwwww+..",
    "..------------..",
];

const DESK_SEARCH_MID: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    ".....***@@@@....",
    "...+*ss*@@@@+...",
    "...++***@@@@+...",
    "...+wwwwwwww+...",
    "..+wwwwwwwwww+..",
    "..------------..",
];

const DESK_SEARCH_RIGHT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    ".......@@@@***..",
    "...+@@@@@@+*ss*.",
    "...+@@@@@@@***..",
    "...+wwwwwwww+...",
    "..+wwwwwwwwww+..",
    "..------------..",
];

const DESK_WRITE_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...##ww###ww#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@*@@....",
    "...+wwww*wwww+..",
    "..+www**wwwww+..",
    "..------------..",
];

const DESK_WRITE_B: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@*@@...",
    "...+wwwwww*ww+..",
    "..+www***wwww+..",
    "..------------..",
];

const DESK_WRITE_C: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@*@...",
    "...+wwwwwww*w+..",
    "..+www****www+..",
    "..------------..",
];

const DESK_DRAW_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@+**..",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_DRAW_B: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@.+..",
    "...@@@@@@@@+*...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_DRAW_C: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@++...",
    "...++@@@@@@+**..",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_DRAW_ADMIRE: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "...@@@@@@@@.....",
    "..@@@@@@@@@.....",
    "...++@@@@@@++...",
    "...+@++++@@+*...",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_THINK_A: &[&str; DESK_SPRITE_H] = &[
    ".........*......",
    ".....######.....",
    "....########....",
    "....#w#ww#w#....",
    "...#www##www#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######+....",
    "....@@@@@@+@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_THINK_B: &[&str; DESK_SPRITE_H] = &[
    ".......*...*....",
    ".....######.....",
    "....########....",
    "....#w#ww#w#....",
    "...#www##www#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######+....",
    "....@@@@@@+@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_THINK_C: &[&str; DESK_SPRITE_H] = &[
    "......*..*..*...",
    ".....######.....",
    "....########....",
    "....#w#ww#w#....",
    "...#www##www#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######+....",
    "....@@@@@@+@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_IMPORT_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@wwwwww@@...",
    "...+@------@+...",
    "...+@wwwwww@+...",
    "....@------@....",
    "....@@@@@@@@....",
    "...----------...",
];

const DESK_IMPORT_B: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...+@wwwwww@+...",
    "...+@------@+...",
    "....@wwwwww@....",
    "....@------@....",
    "...----------...",
];

const DESK_IMPORT_C: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@+*w*.",
    "....@@@@@@@@*--.",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_COMPACT_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...+@@@@@@@@+...",
    "....+wwwwww+....",
    "....+------+....",
    "....+wwwwww+....",
    "....+------+....",
    "...----------...",
];

const DESK_COMPACT_B: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...+@@@@@@@@+...",
    "....+ww**ww+....",
    "....+--**--+....",
    "....+ww**ww+....",
    "...----------...",
];

const DESK_COMPACT_C: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....+ww**ww+....",
    "....+--**--+....",
    "...----------...",
];

const DESK_LISTEN_A: &[&str; DESK_SPRITE_H] = &[
    ".........*......",
    ".....######.....",
    "....*######*....",
    "...*#wwwwww#*...",
    "...*#w#ww#w#*...",
    "...*###ww###*...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_LISTEN_B: &[&str; DESK_SPRITE_H] = &[
    "........*..**...",
    ".....######.....",
    "....*######*....",
    "...*#wwwwww#*...",
    "...*#w#ww#w#*...",
    "...*###ww###*...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_LISTEN_C: &[&str; DESK_SPRITE_H] = &[
    ".......*...*....",
    "....*######*....",
    "...*########*...",
    "...*#wwwwww#*...",
    "...*#w#ww#w#*...",
    "....###ww###....",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_WAIT_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########..*.",
    "....#wwwwww#.*w*",
    "...#w#w##w#w#***",
    "...####ww####.+.",
    "....#wwwwww#..+.",
    ".....######..++.",
    "....@@@@@@@@@...",
    "...@@@@@@@@@@...",
    "...++@@@@@@.....",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_WAIT_B: &[&str; DESK_SPRITE_H] = &[
    ".............*..",
    ".....######.*w*.",
    "....########***.",
    "....#wwwwww#.+..",
    "...#w#w##w#w#+..",
    "...####ww####+..",
    "....#wwwwww#.+..",
    ".....######.++..",
    "....@@@@@@@@@...",
    "...@@@@@@@@@@...",
    "...++@@@@@@.....",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

// ---- expressive coffee-sipping, glasses-glint, wipe-brow & done frames (16 × 15)

const DESK_COFFEE_LIFT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#ww###ww##...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@.+..",
    "...@@@@@@@@@@+..",
    "...++@@@@@@www..",
    "....@@@@@@@+@@+.",
    "....@@@@@@@+@@..",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_COFFEE_SIP_A: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w##ww##w#...",
    "...####ww####...",
    "....#wwwwww#.+..",
    ".....##www##+...",
    "....@@@+@@+@@...",
    "...@@@@@@@+@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_COFFEE_SIP_B: &[&str; DESK_SPRITE_H] = &[
    "........+.......",
    ".....######.....",
    "....########....",
    "....#wwwwww#+...",
    "...#w##ww##w#...",
    "...####ww####...",
    "....#wwwwww#+...",
    ".....##www##....",
    "....@@@+@@+@@...",
    "...@@@@@@@+@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_GLASSES_GLINT: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "..+#*w*##*w*#...",
    "..+####ww####...",
    "...+#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_WIPE_BROW: &[&str; DESK_SPRITE_H] = &[
    "............y...",
    ".....######.y...",
    "....########....",
    "..++#wwwwww#....",
    "..+####ww####...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "....@@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_STRETCH: &[&str; DESK_SPRITE_H] = &[
    "................",
    "..+..######..+..",
    "..+.########.+..",
    "..+.#wwwwww#.+..",
    "...#w##ww##w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_DONE_CELEBRATE: &[&str; DESK_SPRITE_H] = &[
    ".............g..",
    "..+..######.g...",
    "..+.########g...",
    "..+.#wwwwww#....",
    "...#w##ww##w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_DONE_REST: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w##ww##w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.+...",
    "....@@@@@@@@+...",
    "...@@@@@@@@www..",
    "...++@@@@@@+@@+.",
    "....@@@@@@@+@@..",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

const DESK_PAUSED: &[&str; DESK_SPRITE_H] = &[
    "................",
    ".....######.....",
    "....########....",
    "....#wwwwww#....",
    "...#w#w##w#w#...",
    "...####ww####...",
    "....#wwwwww#....",
    ".....######.....",
    "....@@@@@@@@....",
    "...@@@@@@@@@@...",
    "...++@@@@@@++...",
    "....@@@@@@@@....",
    "....@@@@@@@@....",
    "...+wwwwwwww+...",
    "...----------...",
];

// ---- the researcher's face for a line of text (12 × 9 cells)
//
// A line of text is some twenty pixels tall, which is nine cells of two. The desk's researcher (hair, a face,
// glasses, a body, a desk, in six tones) does not fit into that: sixteen cells in eighteen pixels were a grey
// smudge whose frames differed by two pixels. So a line gets the face alone: one fill with the two lenses cut out
// of it, and what it is doing is said by what moves as a whole (where the eyes look, a blink, a squat, a tapping
// foot, a line growing under it). The frames are made from a pose, not drawn one by one.

const INLINE_W: usize = 12;
const INLINE_H: usize = 9;
/// Beats in one loop of the face at work.
const INLINE_BEATS: usize = 12;

const FACE: [&[u8; INLINE_W]; INLINE_H] = [
    b"..********..",
    b".**********.",
    b"************",
    b"**www**www**",
    b"**www**www**",
    b"**www**www**",
    b"************",
    b".**********.",
    b"..**....**..",
];
/// A line being written, on the row the feet stand on.
const WRITTEN: &[u8; INLINE_W] = b".##.###.###.";
/// Where each lens begins; a lens is three cells each way.
const LENSES: [usize; 2] = [2, 7];
const LENS_TOP: usize = 3;
/// The two cells of each foot.
const FEET: [[usize; 2]; 2] = [[2, 3], [8, 9]];

/// The eyes of one beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eyes {
    /// Looking at a column of the lens (0 to 2), up or down: a pupil two cells tall.
    At(usize, bool),
    /// Looking out of the screen, at the reader.
    Out,
    Shut,
    /// Shut and pleased: `^ ^`.
    Glad,
}

/// What the face does in one beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pose {
    eyes: Eyes,
    /// A cell lower, on its feet.
    squat: bool,
    /// Which feet are on the ground.
    feet: [bool; 2],
    /// How far the line under it is written; `None` where it stands and writes nothing.
    written: Option<usize>,
}

/// On its feet, looking out of the screen.
const STANDING: Pose = Pose { eyes: Eyes::Out, squat: false, feet: [true, true], written: None };

/// Four things a face of this size can be seen doing, its standing by, and two it rests in. The desk has room to tell searching
/// from reading and drawing from writing; here they share a pose.
fn pose(activity: Activity, beat: usize) -> Pose {
    use Eyes::{At, Glad, Out, Shut};
    let beat = beat % INLINE_BEATS;
    let standing = STANDING;
    match activity {
        // Along a line, a rest at its end, back to the start of the next; a blink after the third.
        Activity::Reading | Activity::Importing | Activity::Listening => Pose { eyes: if beat == 11 { Shut } else { At([0, 1, 2, 2][beat % 4], false) }, ..standing },
        // Around: down to the left, up, across, down to the right, back.
        Activity::Searching => Pose { eyes: [At(0, false), At(0, true), At(1, true), At(2, true), At(2, false), At(1, false)][beat / 2], ..standing },
        // Up to one side, then to the other, with a dip between.
        Activity::Thinking => Pose { eyes: At([2, 2, 2, 2, 2, 1, 0, 0, 0, 0, 0, 1][beat], true), squat: beat % 6 == 5, ..standing },
        // The eyes follow the line as it grows; it is read over, and a blink clears it.
        Activity::Writing | Activity::Drawing | Activity::Compacting => {
            let written = if beat == 11 { 0 } else { (beat + 1).min(INLINE_W - 2) };
            Pose { eyes: if beat == 11 { Shut } else { At(written * 3 / (INLINE_W - 1), false) }, written: Some(written), ..standing }
        }
        // Looking at the reader, a foot tapping twice.
        Activity::WaitingUser => Pose { eyes: if beat == 9 { Shut } else { Out }, feet: [true, !matches!(beat, 2 | 4)], ..standing },
        // Between two questions it stands and looks out; what it does there of itself is `idle_stance`.
        Activity::Idle => standing,
        Activity::Done => Pose { eyes: Glad, ..standing },
        Activity::Paused => Pose { eyes: Shut, ..standing },
    }
}

/// The cells of the face in one beat: `*` the body (`+` where it rests), `w` a lens, `o` a pupil, `#` what it wrote.
fn inline_frame(activity: Activity, beat: usize) -> [[u8; INLINE_W]; INLINE_H] {
    frame_of(pose(activity, beat), if activity == Activity::Paused { b'+' } else { b'*' })
}

/// The cells of a pose, its body filled with `body`.
fn frame_of(pose: Pose, body: u8) -> [[u8; INLINE_W]; INLINE_H] {
    let mut rows = FACE.map(|row| row.map(|cell| if cell == b'*' { body } else { cell }));
    for left in LENSES {
        let mut lens = |x: usize, y: usize, glyph: u8| rows[LENS_TOP + y][left + x] = glyph;
        match pose.eyes {
            Eyes::At(x, up) => {
                let top = if up { 0 } else { 1 };
                lens(x, top, b'o');
                lens(x, top + 1, b'o');
            }
            Eyes::Out => lens(1, 1, b'o'),
            Eyes::Shut => (0..3).for_each(|x| {
                lens(x, 0, body);
                lens(x, 2, body);
            }),
            Eyes::Glad => (0..3).for_each(|x| (0..3).for_each(|y| lens(x, y, if (x, y) == (1, 0) || (x != 1 && y == 1) { b'w' } else { body }))),
        }
    }
    let ground = INLINE_H - 1;
    match pose.written {
        Some(written) => rows[ground] = std::array::from_fn(|x| if WRITTEN[x] == b'#' && x <= written { b'#' } else { b'.' }),
        None => FEET.iter().zip(pose.feet).filter(|(_, down)| !down).for_each(|(foot, _)| foot.iter().for_each(|&x| rows[ground][x] = b'.')),
    }
    if pose.squat {
        rows.copy_within(0..ground, 1);
        rows[0] = [b'.'; INLINE_W];
    }
    rows
}

fn face_color(glyph: u8) -> Option<Hsla> {
    // The white of an eye is the lighter of paper and ink in either set of colours, the pupil the darker.
    let (white, pupil) = if theme::dark() { (Theme::text(), Theme::bg_body()) } else { (Theme::bg_body(), Theme::text()) };
    match glyph {
        b'*' => Some(Theme::accent()),
        b'+' => Some(Theme::text_tertiary()),
        b'w' => Some(white),
        b'o' => Some(pupil),
        b'#' => Some(Theme::text()),
        _ => None,
    }
}

/// The face as the games of `play.rs` draw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// Running ahead, to the right, which foot down.
    Run(bool),
    /// In the air, pleased.
    Air,
    /// Fallen over: eyes shut, in grey.
    Down,
}

/// The face of `look` with its top left corner at `origin`, `cell` a whole number of the screen's pixels.
pub(crate) fn paint_face(origin: Point<Pixels>, cell: f32, look: Look, window: &mut Window) {
    let (pose, body) = match look {
        Look::Run(left) => (Pose { eyes: Eyes::At(2, false), feet: [left, !left], ..STANDING }, b'*'),
        Look::Air => (Pose { eyes: Eyes::Glad, ..STANDING }, b'*'),
        Look::Down => (Pose { eyes: Eyes::Shut, ..STANDING }, b'+'),
    };
    paint_grid(origin, cell, &frame_of(pose, body), face_color, window);
}

fn paint_inline(bounds: Bounds<Pixels>, cell: f32, activity: Activity, beat: usize, window: &mut Window) {
    // The nearer whole number of the screen's pixels: at 125 % the face is a little past its box, not smaller than meant.
    let cell = whole_cell(cell, window.scale_factor(), true);
    let origin = point(bounds.origin.x + (bounds.size.width - px(INLINE_W as f32 * cell)) / 2., bounds.origin.y + (bounds.size.height - px(INLINE_H as f32 * cell)) / 2.);
    paint_grid(origin, cell, &inline_frame(activity, beat), face_color, window);
}

// ---- the face with nothing to do: its rounds on the box of a conversation
//
// Between two questions the face has the strip over the box to itself, and it does not only stand there: every round
// it does one thing (it tucks itself into a ball and rolls along the box and back, it jumps, it walks out and looks
// up at what was said, it sleeps), and it may say a line (`chat.rs`, `reflect.rs`). It is still for most of a round,
// and drawn only when its picture changes (`Beats::resting`); what it does ends within a few seconds.
//
// How it moves follows the twelve principles animators at Disney wrote down, as far as nine rows of cells can show
// them. Squash and stretch: it is wider and lower where it gathers itself and where it lands, narrower and taller
// where it leaves the ground, and as many cells either way (`Shape`). Anticipation: it looks where it is about to
// go, then crouches and leans the other way before it does. Staging: one thing at a time, and it stands still and
// looks at the reader while its line is on show. Pose to pose: a round is a list of poses by tick (`idle_stance`),
// not a simulation. Follow through and overlapping action: the ball rolls a little past where it stops and rocks
// back, a landing is a squash and a rebound, and the eyes arrive after the body. Slow in and slow out: the way
// along the box is eased (`eased`), and a jump hangs at its top. Arcs: a jump that goes somewhere goes over a curve.
// Secondary action: a blink once it is up, pleased eyes in the air, a bob in its walk, z's over its sleep. Timing:
// a jump is a second, a roll two, breathing asleep one breath in two seconds. Exaggeration: a cell of squash is an
// eighth of it. Solid drawing: the ball turns by how far it has gone, so it turns back on its way home. Appeal is
// for whoever looks at it to say.

/// How long a tick of the idling face lasts: half a beat, since it travels.
const TICK_MS: u64 = 100;
/// Ticks in one round: it stands, says a line if it has one, stands, does one thing, stands.
const ROUND: usize = 320;
/// When in a round a line is on show: nine seconds, time to read one.
const SAYING: std::ops::Range<usize> = 14..104;
/// When in a round it does what the round is for.
const ACT: usize = 140;
/// What it does, a round each.
const ACTS: [Act; 4] = [Act::Roll, Act::Hop, Act::Stroll, Act::Nap];
const IDLE_TICKS: usize = ROUND * ACTS.len();
/// Its way along the box is counted in so many parts.
const WAY: i16 = 240;
/// How far it goes at most, in cells, and how many of them a quarter of a turn of the ball takes (its girth is 9π).
const REACH: f32 = 80.;
const QUARTER: f32 = 7.;
/// The ticks a roll along the whole way takes, and one over half of it.
const ROLL: usize = 22;
const HALF_ROLL: usize = 14;
/// How far a jump along the box goes, in parts, and how high each of its six ticks in the air is, in cells.
const LEAP: i16 = 36;
const JUMP: [u8; 6] = [1, 2, 3, 3, 2, 1];
/// Its blinks once it is home from a roll, from jumping and from a walk, until the round is over. Nobody blinks to a
/// clock: for how many ticks its eyes are open before each (shorter out of breath from jumping), and shut in it. A
/// nap has none: it wakes with a blink of its own.
const OPEN: [[u8; 4]; 3] = [[23, 6, 13, 19], [6, 4, 12, 5], [21, 19, 0, 0]];
const SHUT: [[u8; 4]; 3] = [[3, 2, 2, 2], [1, 1, 2, 2], [3, 2, 0, 0]];
/// From its eyes opening to their opening again.
static APART: [[u8; 4]; 3] = {
    let mut apart = OPEN;
    let mut n = 0;
    while n < 12 {
        apart[n / 4][n % 4] += SHUT[n / 4][n % 4];
        n += 1;
    }
    apart
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Into a ball, along the box, a look back, and home the same way.
    Roll,
    /// A jump where it stands, one along the box and one back.
    Hop,
    /// Out on foot, a look up at what was said, and home as a ball.
    Stroll,
    /// Sitting, eyes shut, breathing, a z or two over it.
    Nap,
}

/// Squash and stretch: the same cells, put wider and lower or narrower and taller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Even,
    /// Two cells wider and a row lower: gathering itself, landing, breathing out.
    Squashed,
    /// Two cells narrower and a row taller: leaving the ground, coming down, getting up.
    Stretched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Up(Pose, Shape),
    /// Tucked in; how far it is turned is read off where it is (`paint_idler`), so it turns back on its way home.
    Ball,
}

/// The idling face in one tick: its shape and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stance {
    form: Form,
    /// How far along the box, in `WAY`ths of the way it has room for; a little under none where it leans back.
    out: i16,
    /// Cells off the ground.
    lift: u8,
    /// The z's over it, a bit each.
    zs: u8,
}

/// The ball it rolls as: the two lenses in its upper half, so a turn can be seen.
const BALL: [&[u8; BALL_SIZE]; BALL_SIZE] = [
    b"..*****..",
    b".*******.",
    b"*www*www*",
    b"*wow*wow*",
    b"*********",
    b"*********",
    b"*********",
    b".*******.",
    b"..*****..",
];
const BALL_SIZE: usize = 9;
const Z: [&[u8; 4]; 4] = [b"++++", b"..+.", b".+..", b"++++"];
/// Where the z's stand, in cells from the face's upper left corner.
const ZS: [(f32, f32); 2] = [(13., 3.), (17., -1.)];

/// The ball after so many quarters of a turn to the right.
fn ball(quarters: usize) -> [[u8; BALL_SIZE]; BALL_SIZE] {
    let mut rows = BALL.map(|row| *row);
    for _ in 0..quarters % 4 {
        let before = rows;
        rows = std::array::from_fn(|y| std::array::from_fn(|x| before[BALL_SIZE - 1 - x][y]));
    }
    rows
}

/// The cells of a pose in a shape. Squashed, the row over the lenses is gone and every row has a cell more at each
/// side; stretched, the columns at its sides are gone and the row under the lenses is there twice. The lenses are
/// three cells each way in all three, so the eyes are the same eyes, and so is the number of its cells: it is put
/// another way, not made more or less of.
fn shaped(pose: Pose, shape: Shape) -> Vec<Vec<u8>> {
    let rows = frame_of(pose, b'*');
    match shape {
        Shape::Even => rows.iter().map(|row| row.to_vec()).collect(),
        // Without feet it sits, and there is no row under it.
        Shape::Squashed => rows.iter().enumerate().filter(|(y, row)| *y != LENS_TOP - 1 && (*y != INLINE_H - 1 || row.contains(&b'*'))).map(|(_, row)| [&row[..2], &row[1..INLINE_W - 1], &row[INLINE_W - 2..]].concat()).collect(),
        Shape::Stretched => rows.iter().enumerate().flat_map(|(y, row)| std::iter::repeat_n(row[1..INLINE_W - 1].to_vec(), if y == LENS_TOP + 3 { 2 } else { 1 })).collect(),
    }
}

/// How far along a way of `whole` parts it is after `k` of `n` ticks, slow at both ends (slow in and slow out).
fn eased(k: usize, n: usize, whole: i16) -> i16 {
    let u = k.min(n) as f32 / n as f32;
    (f32::from(whole) * u * u * (3. - 2. * u)).round() as i16
}

/// Whether its eyes are shut in a blink, `since` ticks after they opened at the end of what it did.
fn blinks(act: Act, since: usize) -> bool {
    let mut opens = 0;
    APART[act as usize].iter().zip(SHUT[act as usize]).any(|(apart, shut)| {
        opens += usize::from(*apart);
        (opens - usize::from(shut)..opens).contains(&since)
    })
}

/// The blinks read as letters, a word a round.
pub(crate) fn blinked() -> [String; 3] {
    APART.map(|round| round.iter().filter(|apart| **apart > 0).map(|apart| char::from(b'`' + apart)).collect())
}

/// Whether a line is on show in this tick, for a face that has one to say.
fn saying(tick: usize) -> bool {
    SAYING.contains(&(tick % ROUND))
}

/// What the idling face does in a tick. `calls` is whether it has a line to say this round: it jumps before it speaks.
fn idle_stance(tick: usize, calls: bool) -> Stance {
    use Eyes::{At, Glad, Out, Shut};
    use Shape::{Even, Squashed, Stretched};
    let (act, t) = (ACTS[tick / ROUND % ACTS.len()], tick % ROUND);
    let looking = |eyes: Eyes| Pose { eyes, ..STANDING };
    // On its feet somewhere along the box, and the ball there.
    let at = |out: i16, eyes: Eyes, shape: Shape| Stance { form: Form::Up(looking(eyes), shape), out, lift: 0, zs: 0 };
    let up = |eyes: Eyes| at(0, eyes, Even);
    let rolling = |out: i16| Stance { form: Form::Ball, out, lift: 0, zs: 0 };
    // In the air, `k` ticks into a jump: narrow on its way up and down, itself at the top, where it hangs for two.
    let air = |k: usize, out: i16| Stance { lift: JUMP[k], ..at(out, Glad, if matches!(k, 2 | 3) { Even } else { Stretched }) };
    // The rest of a round: on its feet at home, its eyes open since `opened`, and blinking.
    let rest = |a: usize, opened: usize| up(if blinks(act, a - opened) { Shut } else { Out });
    // A small jump before it speaks, so the line is seen to be its own: down, up, and down again as the line comes.
    if calls && (SAYING.start - 4..SAYING.start + 2).contains(&t) {
        return match t + 4 - SAYING.start {
            0 => at(0, Out, Squashed),
            k @ 1..=3 => Stance { lift: [1, 2, 1][k - 1], ..at(0, Glad, if k == 2 { Even } else { Stretched }) },
            4 => at(0, Out, Squashed),
            _ => at(0, Out, Stretched),
        };
    }
    // Until its act it stands and looks out: a blink, and a look to either side.
    if t < ACT { return up(match t { 60 | 61 => Shut, 112..=117 => At(0, false), 122..=127 => At(2, false), _ => Out }) }
    let a = t - ACT;
    match act {
        Act::Roll => match a {
            // It looks where it will go, crouches and leans back, and goes.
            0..=3 => up(At(2, false)),
            4 | 5 => at(if a == 4 { -2 } else { -4 }, At(2, false), Squashed),
            6..=27 => rolling(eased(a - 5, ROLL, WAY)),
            // A little past where it stops, and back.
            28 | 29 => rolling(WAY + if a == 28 { 6 } else { 3 }),
            // Up: low, tall, itself; a blink, and a long look back at where it came from.
            30 => at(WAY, Shut, Squashed),
            31 => at(WAY, Out, Stretched),
            32..=53 => at(WAY, match a { 34 | 35 => Shut, 40..=53 => At(0, false), _ => Out }, Even),
            54 | 55 => at(WAY + if a == 54 { 2 } else { 4 }, At(0, false), Squashed),
            56..=77 => rolling(WAY - eased(a - 55, ROLL, WAY)),
            78 | 79 => rolling(if a == 78 { -6 } else { -3 }),
            80 => at(0, Shut, Squashed),
            81 => at(0, Out, Stretched),
            _ => rest(a, 81),
        },
        Act::Hop => match a {
            // Where it stands: down, up, a hang at the top, down, and the landing gives and comes back.
            0 | 1 | 8 | 9 => at(0, Out, Squashed),
            2..=7 => air(a - 2, 0),
            10 => at(0, Out, Stretched),
            11..=13 => up(At(2, false)),
            // Along the box, over an arc, and back over another.
            14 | 15 => at(0, At(2, false), Squashed),
            16..=21 => air(a - 16, LEAP * (a as i16 - 15) / 6),
            22 | 23 | 30 | 31 => at(LEAP, if a < 30 { Out } else { At(0, false) }, Squashed),
            24 => at(LEAP, Out, Stretched),
            25..=29 => at(LEAP, if a < 27 { Out } else { At(0, false) }, Even),
            32..=37 => air(a - 32, LEAP - LEAP * (a as i16 - 31) / 6),
            38 | 39 => at(0, Shut, Squashed),
            40 => at(0, Out, Stretched),
            _ => rest(a, 40),
        },
        Act::Stroll => match a {
            0..=3 => up(At(2, false)),
            // A foot down at a time and a bob with each step, looking where it goes: half of the way, slow at both ends.
            4..=35 => {
                let k = a - 4;
                Stance { form: Form::Up(Pose { eyes: At(2, false), feet: [(k / 2).is_multiple_of(2), !(k / 2).is_multiple_of(2)], ..STANDING }, Even), out: eased(k + 1, 32, WAY / 2), lift: (k % 2) as u8, zs: 0 }
            }
            // It has stopped before its eyes have; then it looks up at what was said over it.
            36..=58 => at(WAY / 2, match a { 36 | 37 => At(2, false), 38..=52 => At(1, true), 53 | 54 => Shut, _ => At(0, false) }, Even),
            59 | 60 => at(WAY / 2 + if a == 59 { 2 } else { 4 }, At(0, false), Squashed),
            61..=74 => rolling(WAY / 2 - eased(a - 60, HALF_ROLL, WAY / 2)),
            75 | 76 => rolling(if a == 75 { -5 } else { -2 }),
            77 => at(0, Shut, Squashed),
            78 => at(0, Out, Stretched),
            _ => rest(a, 78),
        },
        Act::Nap => match a {
            // Its eyes fall shut, open once more, and it sits down.
            0 | 1 | 4..=9 => up(Shut),
            2 | 3 => up(Out),
            // Asleep it breathes, out and in, a breath in two seconds; a z comes, another, and they go.
            10..=85 => {
                let out = ((a - 10) / 10).is_multiple_of(2);
                let sitting = Pose { eyes: Shut, squat: !out, feet: [false, false], ..STANDING };
                Stance { form: Form::Up(sitting, if out { Squashed } else { Even }), out: 0, lift: 0, zs: [0, 1, 3, 2][(a - 10) / 8 % 4] }
            }
            // It wakes with a start.
            86 => at(0, Out, Stretched),
            88 | 89 => up(Shut),
            _ => up(Out),
        },
    }
}

fn paint_idler(bounds: Bounds<Pixels>, nominal: f32, stance: Stance, window: &mut Window) {
    let scale_factor = window.scale_factor();
    let cell = whole_cell(nominal, scale_factor, true);
    // Its place at the strip's left is the one the working face has (`paint_inline` in a box of `nominal` cells).
    let home = INLINE_W as f32 * nominal;
    // As far as there is room for, with a little kept for rolling past the end, and no further than it gets in the ticks it has.
    let reach = (f32::from(bounds.size.width) - home - 3. * cell).clamp(0., REACH * cell);
    let gone = reach * f32::from(stance.out) / f32::from(WAY);
    let left = on_pixel(f32::from(bounds.origin.x) + (home - INLINE_W as f32 * cell) / 2. + gone, scale_factor);
    let top = f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - INLINE_H as f32 * cell) / 2. - f32::from(stance.lift) * cell;
    // Whatever its shape, it stands on the same ground, in the middle of its place.
    let within = |wide: usize, tall: usize| point(px(left + (INLINE_W as f32 - wide as f32) / 2. * cell), px(top + (INLINE_H as f32 - tall as f32) * cell));
    match stance.form {
        Form::Up(pose, shape) => {
            let rows = shaped(pose, shape);
            paint_grid(within(rows[0].len(), rows.len()), cell, &rows, face_color, window)
        }
        Form::Ball => paint_grid(within(BALL_SIZE, BALL_SIZE), cell, &ball((gone / (QUARTER * cell)).floor().rem_euclid(4.) as usize), face_color, window),
    }
    for (n, (x, y)) in ZS.iter().enumerate() {
        if stance.zs & (1 << n) != 0 { paint_grid(point(px(left + x * cell), px(top + y * cell)), cell, &Z, face_color, window) }
    }
}

/// The face with nothing to do, on the strip over the box of a conversation, which it has to itself: a row as wide
/// as the strip, the face at its left (where `inline_large` stands while the assistant works) and going along it in
/// what it does. `says` is asked in every drawing, with whether a line is on show in it, for the line: it stands
/// beside the face's place. `calls` is whether there is a line for this round.
pub(crate) fn idler(id: impl std::fmt::Display, cell: f32, calls: bool, says: impl Fn(bool) -> Option<AnyElement> + 'static) -> AnyElement {
    let scene = move |tick: usize| (idle_stance(tick, calls), saying(tick));
    let draw = move |tick: usize| {
        let stance = idle_stance(tick, calls);
        let face = canvas(|_, _, _| (), move |bounds, _, window, _| paint_idler(bounds, cell, stance, window)).absolute().top_0().left_0().size_full();
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(8.))
            .child(face)
            .child(div().flex_none().w(px(INLINE_W as f32 * cell)))
            .children(says(saying(tick)))
            .into_any_element()
    };
    Beats::new(format!("{id}-idler"), IDLE_TICKS, draw).every(TICK_MS).resting(move |one, other| scene(one) == scene(other)).into_any_element()
}

// ---- the face calling at the assistant's door, in the home page's corner
//
// The assistant of the home page is a round button in the window's corner, and a button nobody has pressed says little
// of what is behind it. With nothing done for a while the face comes up from the window's lower edge, walks to the
// button, knocks, and the button is a door for as long as it takes the face to go in: it swings open on a lit room,
// the face jumps in, looks back at the reader, and the door shuts and is the button again, with a twinkle. It is the
// idler's face and moves by its rules (squash and stretch, a look before it goes, eased ways), and it is drawn in
// ticks only when the picture changes, so the minutes in between ask for nothing.

/// Ticks from the home page being shown to the first call at the door, and from one call to the next.
const CALL_AFTER: usize = 80;
const CALLS_EVERY: usize = 1200;
/// How wide the door is (as wide as the face) and how tall, in cells; where its floor is under the button's middle.
const DOOR_W: u8 = 12;
const DOOR_H: usize = 13;
const DOOR_FLOOR: f32 = 7.;
/// Between where it stands before the door and the button, and from where it comes up to there, in cells.
const DOORSTEP: f32 = 1.;
const WALK: f32 = 24.;
/// The twinkles round the button once the door is the button again, as hours on a clock face round it: the first
/// at nine, the side the face came from, and each next one so many hours on round the clock, so that two in a row
/// are not on one side. They come one a tick, a tick apart where `AFTER` leaves one out.
const FIRST_HOUR: u8 = 9;
const HOURS_ON: [u8; 9] = [7, 2, 2, 8, 11, 3, 10, 5, 11];
const AFTER: [u8; 10] = [0, 1, 2, 3, 5, 6, 7, 8, 10, 11];
static TWINKLE_HOURS: [u8; 10] = {
    let mut hours = [FIRST_HOUR; 10];
    let mut n = 1;
    while n < 10 {
        hours[n] = (hours[n - 1] + HOURS_ON[n - 1]) % 12;
        n += 1;
    }
    hours
};
/// How far out of the button's edge the twinkles are, in cells, in turn.
const TWINKLE_OUT: [f32; 2] = [6., 9.];
/// The ticks the twinkles take: the last comes `AFTER` its own and lasts five.
const TWINKLING: u8 = 16;

/// The face at the door in a tick: what it looks like and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caller {
    pose: Pose,
    shape: Shape,
    /// How far along: none where it comes up, `WAY` before the door, twice that in the doorway.
    along: i16,
    /// A cell nearer the door: a knock.
    nudge: bool,
    /// Cells over its ground (the button's lower edge, then the door's floor).
    lift: u8,
    /// How far up the step to the door's floor, in sixths.
    step: u8,
    /// How far under the window's edge, in eighths of the way it comes up.
    deep: u8,
}

/// The corner in a tick: the face, the door (how many cells of its leaf are across the doorway, from the hinge at
/// its right), whether the leaf is in front of the face (shutting it in), and the twinkles' stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Visit {
    caller: Option<Caller>,
    leaf: Option<u8>,
    shut_in: bool,
    twinkle: u8,
}

/// What the corner shows in a tick: mostly nothing.
fn visit(tick: usize) -> Visit {
    use Eyes::{At, Glad, Out, Shut};
    use Shape::{Even, Squashed, Stretched};
    let t = tick % CALLS_EVERY;
    if t < CALL_AFTER { return Visit::default() }
    let a = t - CALL_AFTER;
    let calls = |eyes: Eyes, shape: Shape, along: i16| Caller { pose: Pose { eyes, ..STANDING }, shape, along, nudge: false, lift: 0, step: 0, deep: 0 };
    let only = |caller: Caller| Visit { caller: Some(caller), ..Visit::default() };
    let door = |caller: Caller, leaf: u8| Visit { caller: Some(caller), leaf: Some(leaf), ..Visit::default() };
    let at_door = |eyes: Eyes| calls(eyes, Even, WAY);
    let inside = |eyes: Eyes, shape: Shape| Caller { step: 6, ..calls(eyes, shape, 2 * WAY) };
    match a {
        // Up from under the window's edge: narrow on the way, itself at the top, where it hangs, and a landing.
        0..=2 => only(Caller { deep: [8, 5, 2][a], ..calls(Glad, Stretched, 0) }),
        3..=6 => only(Caller { lift: [2, 3, 3, 1][a - 3], ..calls(Glad, if a == 6 { Stretched } else { Even }, 0) }),
        7 => only(calls(Out, Squashed, 0)),
        8 => only(calls(Out, Stretched, 0)),
        // It looks at the reader, blinks, and looks at the button.
        9..=24 => only(calls(match a { 14 | 15 => Shut, 18.. => At(2, false), _ => Out }, Even, 0)),
        // On foot to the door, a bob with each step, slow at both ends.
        25..=56 => {
            let k = a - 25;
            only(Caller { pose: Pose { eyes: At(2, false), feet: [(k / 2).is_multiple_of(2), !(k / 2).is_multiple_of(2)], ..STANDING }, lift: (k % 2) as u8, ..calls(At(2, false), Even, eased(k + 1, 32, WAY)) })
        }
        57..=60 => only(at_door(At(2, false))),
        // Two knocks.
        61..=64 => only(Caller { nudge: a % 2 == 1, ..at_door(At(2, false)) }),
        // The button is a door; it looks at the reader while nobody comes, and the door swings open.
        65..=67 => door(at_door(Out), DOOR_W),
        68..=72 => door(at_door(if a < 71 { At(2, false) } else { Glad }), [10, 7, 4, 2, 2][a - 68]),
        // It gathers itself and jumps in, up the step and over an arc.
        73 | 74 => door(calls(At(2, false), Squashed, WAY), 2),
        75..=80 => {
            let k = a - 75;
            door(Caller { lift: [2, 3, 3, 3, 2, 1][k], step: k as u8 + 1, ..calls(Glad, if matches!(k, 0 | 5) { Stretched } else { Even }, WAY + WAY * (k as i16 + 1) / 6) }, 2)
        }
        81 => door(inside(Out, Squashed), 2),
        82 => door(inside(Out, Stretched), 2),
        // In the doorway it looks back at the reader, pleased, and the door shuts it in.
        83..=90 => door(inside(match a { 86 => Shut, 88.. => Glad, _ => Out }, Even), 2),
        91..=95 => Visit { shut_in: true, ..door(inside(Glad, Even), [2, 4, 7, 10, DOOR_W][a - 91]) },
        96..=101 => Visit { leaf: Some(DOOR_W), ..Visit::default() },
        // The button again, and a twinkle round it.
        102.. if a - 101 <= usize::from(TWINKLING) => Visit { twinkle: (a - 101) as u8, ..Visit::default() },
        _ => Visit::default(),
    }
}

/// The cells of the doorway's row `y` (from its top): rounded at the top.
fn door_row(y: usize) -> (u8, u8) {
    match y {
        0 => (2, DOOR_W - 2),
        1 => (1, DOOR_W - 1),
        _ => (0, DOOR_W),
    }
}

/// Paints the corner, `bounds` having the button's lower right corner as its own; `button` is how wide the button is,
/// `below` how far the window's edge is under it.
fn paint_visit(bounds: Bounds<Pixels>, button: f32, below: f32, visit: Visit, window: &mut Window) {
    let scale_factor = window.scale_factor();
    // The lower whole number: the door has to stay inside the button.
    let cell = whole_cell(2., scale_factor, false);
    let snap = |at: f32| on_pixel(at, scale_factor);
    let (right, ground) = (f32::from(bounds.origin.x + bounds.size.width), f32::from(bounds.origin.y + bounds.size.height));
    let (mid_x, mid_y) = (right - button / 2., ground - button / 2.);
    let door_left = snap(mid_x - f32::from(DOOR_W) / 2. * cell);
    let floor = snap(mid_y + DOOR_FLOOR * cell);
    let door_top = floor - DOOR_H as f32 * cell;
    // The leaf is the sparkle's colour and the room behind it lit, so the door is seen to open.
    let (white, wall, room) = (Theme::on_accent(), Theme::accent(), Theme::star());
    if visit.leaf.is_some() {
        let disc = Bounds::new(point(px(right - button), px(ground - button)), size(px(button), px(button)));
        window.paint_quad(fill(disc, wall).corner_radii(px(button / 2.)));
        let origin = point(px(door_left), px(door_top));
        for y in 0..DOOR_H {
            let (from, to) = door_row(y);
            paint_rect(origin, cell, f32::from(from), y as f32, f32::from(to - from), 1., room, window);
        }
    }
    let paint_leaf = |window: &mut Window| {
        let Some(leaf) = visit.leaf else { return };
        let origin = point(px(door_left), px(door_top));
        for y in 0..DOOR_H {
            let (from, to) = door_row(y);
            let from = from.max(DOOR_W - leaf);
            if from < to { paint_rect(origin, cell, f32::from(from), y as f32, f32::from(to - from), 1., white, window) }
        }
        // The knob, while the leaf is across enough of the doorway to show it.
        if leaf >= 6 { paint_rect(origin, cell, f32::from(DOOR_W - leaf + 1), DOOR_H as f32 - 6., 1., 1., room, window) }
    };
    if visit.shut_in { paint_leaf(window) }
    if let Some(caller) = visit.caller {
        let stand = right - button - DOORSTEP * cell - INLINE_W as f32 * cell;
        let start = stand - WALK * cell;
        let along = f32::from(caller.along) / f32::from(WAY);
        let x = if along <= 1. { start + (stand - start) * along } else { stand + (door_left - stand) * (along - 1.) } + if caller.nudge { cell } else { 0. };
        let bottom = ground - f32::from(caller.lift) * cell - (ground - floor) * f32::from(caller.step) / 6. + (below + (INLINE_H as f32 + 1.) * cell) * f32::from(caller.deep) / 8.;
        let rows = shaped(caller.pose, caller.shape);
        let (wide, tall) = (rows[0].len() as f32, rows.len() as f32);
        let origin = point(px(snap(x + (INLINE_W as f32 - wide) / 2. * cell)), px(snap(bottom - tall * cell)));
        // Over the button it is the button's colour: an edge of the sparkle's colour keeps it in sight.
        if visit.leaf.is_some() && x + INLINE_W as f32 * cell > right - button {
            for (y, row) in rows.iter().enumerate() {
                for (x, glyph) in row.iter().enumerate() {
                    if *glyph != b'.' { paint_rect(origin, cell, x as f32 - 1., y as f32 - 1., 3., 3., white, window) }
                }
            }
        }
        paint_grid(origin, cell, &rows, face_color, window);
        // A knock is heard: two short strokes between its head and the button.
        if caller.nudge {
            let at = point(px(snap(right - button - DOORSTEP * cell)), px(snap(ground - (INLINE_H as f32 + 3.) * cell)));
            for (x, y) in [(0., 0.), (2., -1.)] { paint_rect(at, cell, x, y, 1., 2., Theme::text_tertiary(), window) }
        }
    }
    if !visit.shut_in { paint_leaf(window) }
    // Each twinkle a dot, a small cross, a larger one, and back, one after the other.
    for (n, (hour, after)) in TWINKLE_HOURS.iter().zip(AFTER).enumerate() {
        let stage = usize::from(visit.twinkle).wrapping_sub(usize::from(after));
        if !(1..=5).contains(&stage) { continue }
        let (angle, out) = (f32::from(*hour) * std::f32::consts::PI / 6., button / 2. + TWINKLE_OUT[n % 2] * cell);
        let (cx, cy) = (mid_x + out * angle.sin(), mid_y - out * angle.cos());
        let origin = point(px(snap(cx)), px(snap(cy)));
        let arm = [0., 1., 2., 1., 0.][stage - 1];
        paint_rect(origin, cell, -arm, 0., 2. * arm + 1., 1., Theme::accent(), window);
        paint_rect(origin, cell, 0., -arm, 1., 2. * arm + 1., Theme::accent(), window);
    }
}

/// The face calling at the assistant's door: an element as wide as `room` and as tall as `high`, to stand with its
/// lower right corner on the button's, which is `button` wide with the window's edge `below` it. Nothing without the
/// work animation.
pub(crate) fn caller(id: impl std::fmt::Display, button: f32, below: f32, room: f32, high: f32) -> AnyElement {
    if !theme::work_animation() { return div().into_any_element() }
    let draw = move |tick: usize| {
        let visit = visit(tick);
        canvas(|_, _, _| (), move |bounds, _, window, _| paint_visit(bounds, button, below, visit, window)).size_full().into_any_element()
    };
    div().w(px(room)).h(px(high)).child(Beats::new(format!("{id}-caller"), CALLS_EVERY, draw).every(TICK_MS).resting(|one, other| visit(one) == visit(other))).into_any_element()
}

#[cfg(test)]
mod tests {
    // Do not `use super::*;` here: `gpui::*` in the parent module brings in gpui's own `#[test]` attribute.
    use super::{
        Activity, DESK_COFFEE_LIFT, DESK_COFFEE_SIP_A, DESK_COFFEE_SIP_B, DESK_COMPACT_A, DESK_COMPACT_B, DESK_COMPACT_C,
        DESK_DONE_CELEBRATE, DESK_DONE_REST, DESK_DRAW_A, DESK_DRAW_ADMIRE, DESK_DRAW_B, DESK_DRAW_C, DESK_GLASSES_GLINT,
        DESK_IMPORT_A, DESK_IMPORT_B, DESK_IMPORT_C, DESK_LISTEN_A, DESK_LISTEN_B, DESK_LISTEN_C, DESK_PAUSED, DESK_READ_FLIP,
        DESK_READ_LEFT, DESK_READ_MID, DESK_READ_RIGHT, DESK_SEARCH_LEFT, DESK_SEARCH_MID, DESK_SEARCH_RIGHT, DESK_SPRITE_H,
        DESK_STRETCH, DESK_THINK_A, DESK_THINK_B, DESK_THINK_C, DESK_WAIT_A, DESK_WAIT_B, DESK_WIPE_BROW, DESK_WRITE_A,
        DESK_WRITE_B, DESK_WRITE_C, Eyes, FACE, held, INLINE_BEATS, inline_frame, INLINE_H, INLINE_W, LENS_TOP, LENSES, on_pixel,
        paper_stacks, pose, SPRITE_W, whole_cell, CALL_AFTER, CALLS_EVERY, DOOR_FLOOR, AFTER, TWINKLE_HOURS, TWINKLING, DOOR_H, DOOR_W, door_row, visit, Visit, ACT, ACTS, Act, BALL, BALL_SIZE, Form, HALF_ROLL, IDLE_TICKS, ROLL, ROUND, SAYING, STANDING, Shape, Stance, WAY, ball, eased, frame_of, idle_stance, saying, shaped, DESK_BEATS, STEAM,
    };

    const VALID_GLYPHS: &[u8] = b". #@+-wp*sgy";

    #[test]
    fn desk_sprites_have_exact_dimensions_and_valid_glyphs() {
        let frames: &[&[&str; DESK_SPRITE_H]] = &[
            DESK_READ_LEFT, DESK_READ_MID, DESK_READ_RIGHT, DESK_READ_FLIP,
            DESK_SEARCH_LEFT, DESK_SEARCH_MID, DESK_SEARCH_RIGHT,
            DESK_WRITE_A, DESK_WRITE_B, DESK_WRITE_C,
            DESK_DRAW_A, DESK_DRAW_B, DESK_DRAW_C, DESK_DRAW_ADMIRE,
            DESK_THINK_A, DESK_THINK_B, DESK_THINK_C,
            DESK_IMPORT_A, DESK_IMPORT_B, DESK_IMPORT_C,
            DESK_COMPACT_A, DESK_COMPACT_B, DESK_COMPACT_C,
            DESK_LISTEN_A, DESK_LISTEN_B, DESK_LISTEN_C,
            DESK_WAIT_A, DESK_WAIT_B,
            DESK_COFFEE_LIFT, DESK_COFFEE_SIP_A, DESK_COFFEE_SIP_B,
            DESK_GLASSES_GLINT, DESK_WIPE_BROW, DESK_STRETCH,
            DESK_DONE_CELEBRATE, DESK_DONE_REST, DESK_PAUSED,
        ];
        for (idx, frame) in frames.iter().enumerate() {
            assert_eq!(frame.len(), DESK_SPRITE_H, "desk frame {idx} height");
            for (y, row) in frame.iter().enumerate() {
                assert!(row.is_ascii(), "desk frame {idx} row {y} must be ASCII");
                assert_eq!(row.len(), SPRITE_W, "desk frame {idx} row {y} width: {row}");
                for byte in row.as_bytes() {
                    assert!(VALID_GLYPHS.contains(byte), "desk frame {idx} row {y} invalid glyph {:?}", *byte as char);
                }
            }
        }
    }

    /// What it is doing in a tick of its idling, once the round's act has begun.
    fn act_of(tick: usize) -> Option<Act> {
        (tick % ROUND >= ACT).then(|| ACTS[tick / ROUND % ACTS.len()])
    }

    const ALL: [Activity; 12] = [
        Activity::Idle,
        Activity::Reading, Activity::Searching, Activity::Thinking, Activity::Writing, Activity::Drawing, Activity::Compacting,
        Activity::Importing, Activity::Listening, Activity::WaitingUser, Activity::Done, Activity::Paused,
    ];

    #[test]
    fn the_face_keeps_its_shape_in_every_beat() {
        for activity in ALL {
            for beat in 0..INLINE_BEATS {
                let frame = inline_frame(activity, beat);
                let body = if activity == Activity::Paused { b'+' } else { b'*' };
                for (y, row) in frame.iter().enumerate() {
                    for (x, &cell) in row.iter().enumerate() {
                        assert!(b".*+wo#".contains(&cell), "{activity:?} beat {beat}: glyph {:?} at {x};{y}", cell as char);
                        // Only one fill: a face at rest is all `+`, one at work all `*`.
                        assert!(cell != if body == b'*' { b'+' } else { b'*' }, "{activity:?} beat {beat}: two fills");
                    }
                }
                // A squat moves the head a row down and nothing else; the pupils stay inside the lenses either way.
                let down = usize::from(pose(activity, beat).squat);
                for (y, row) in frame.iter().enumerate() {
                    for (x, &cell) in row.iter().enumerate() {
                        let in_lens = (LENS_TOP + down..LENS_TOP + down + 3).contains(&y) && LENSES.iter().any(|&left| (left..left + 3).contains(&x));
                        if matches!(cell, b'o' | b'w') { assert!(in_lens, "{activity:?} beat {beat}: an eye outside its lens at {x};{y}") }
                        if cell == b'#' { assert_eq!(y, INLINE_H - 1, "{activity:?} beat {beat}: writing off the ground") }
                    }
                }
                // The outline is the one drawn, wherever the eyes look: what moves is inside it or under it.
                for y in 0..INLINE_H - 1 - down {
                    for x in 0..INLINE_W {
                        assert_eq!(frame[y + down][x] == b'.', FACE[y][x] == b'.', "{activity:?} beat {beat}: outline at {x};{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn what_the_face_does_can_be_told_apart() {
        let frames = |activity| (0..INLINE_BEATS).map(|beat| inline_frame(activity, beat)).collect::<Vec<_>>();
        // The four it can be seen doing differ from one another, and each of them moves.
        let shown = [Activity::Reading, Activity::Thinking, Activity::Writing, Activity::WaitingUser];
        for (n, a) in shown.iter().enumerate() {
            let of_a = frames(*a);
            assert!(of_a.iter().any(|frame| *frame != of_a[0]), "{a:?} stands still");
            for b in &shown[n + 1..] { assert_ne!(of_a, frames(*b), "{a:?} and {b:?} look the same") }
        }
        // Reading goes along a line and blinks at the end of the third; thinking looks up and dips twice.
        assert_eq!((0..4).map(|beat| pose(Activity::Reading, beat).eyes).collect::<Vec<_>>(), [Eyes::At(0, false), Eyes::At(1, false), Eyes::At(2, false), Eyes::At(2, false)]);
        assert_eq!(pose(Activity::Reading, 11).eyes, Eyes::Shut);
        assert!((0..INLINE_BEATS).all(|beat| matches!(pose(Activity::Thinking, beat).eyes, Eyes::At(_, true))));
        assert_eq!((0..INLINE_BEATS).filter(|&beat| pose(Activity::Thinking, beat).squat).count(), 2);
        // A line is written from its first word to its last, the eyes going with it, and cleared.
        let written: Vec<usize> = (0..INLINE_BEATS).map(|beat| pose(Activity::Writing, beat).written.unwrap()).collect();
        assert_eq!(written, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 0]);
        assert_eq!([0, 5, 9].map(|beat| pose(Activity::Writing, beat).eyes), [Eyes::At(0, false), Eyes::At(1, false), Eyes::At(2, false)]);
        assert_eq!(inline_frame(Activity::Writing, 9)[INLINE_H - 1], *b".##.###.###.");
        assert_eq!(inline_frame(Activity::Writing, 11)[INLINE_H - 1], *b"............");
        // Waiting looks at the reader and taps one foot; the two at rest do not move.
        assert_eq!(inline_frame(Activity::WaitingUser, 0)[INLINE_H - 1], *b"..**....**..");
        assert_eq!(inline_frame(Activity::WaitingUser, 2)[INLINE_H - 1], *b"..**........");
        // With nothing to do it stands as it does when it waits; what it does of itself there is `idle_stance`.
        assert_eq!(inline_frame(Activity::Idle, 0), inline_frame(Activity::WaitingUser, 0));
        for still in [Activity::Idle, Activity::Done, Activity::Paused] { assert!(frames(still).iter().all(|frame| *frame == inline_frame(still, 0))) }
    }

    #[test]
    fn a_drawing_in_beats_is_drawn_when_its_picture_changes() {
        let same = |activity: Activity| move |one: usize, other: usize| inline_frame(activity, one) == inline_frame(activity, other);
        // Waiting, the foot taps and the eyes blink: never further than the loop is long, and never at once.
        for beat in 0..INLINE_BEATS { assert!((1..INLINE_BEATS).contains(&held(beat, INLINE_BEATS, false, same(Activity::WaitingUser)).unwrap())) }
        // Told nothing about its pictures, a drawing takes every beat for one; played once, it ends in its last.
        assert_eq!(held(31, 32, false, |one, other| one == other), Some(1));
        assert_eq!(held(10, 12, true, |one, other| one == other), Some(1));
        assert_eq!(held(11, 12, true, |one, other| one == other), None);
        // A picture that never changes is never drawn again.
        assert_eq!(held(0, INLINE_BEATS, false, same(Activity::Done)), None);
    }

    #[test]
    fn with_nothing_to_do_it_does_one_thing_a_round_and_comes_home() {
        let home = Stance { form: Form::Up(STANDING, Shape::Even), out: 0, lift: 0, zs: 0 };
        let round = |act: Act| ACTS.iter().position(|a| *a == act).unwrap() * ROUND;
        for calls in [false, true] {
            for tick in 0..IDLE_TICKS {
                let (stance, t) = (idle_stance(tick, calls), tick % ROUND);
                assert!((-6..=WAY + 6).contains(&stance.out) && stance.lift <= 3, "tick {tick}: {stance:?}");
                // It goes along the box, never from one place to another: a tick of rolling at its fastest at most.
                let next = idle_stance((tick + 1) % IDLE_TICKS, calls);
                assert!(stance.out.abs_diff(next.out) <= 17, "tick {tick}: from {} to {}", stance.out, next.out);
                // A round begins and ends at home, and until its act the face is there.
                if t == 0 || t == ROUND - 1 { assert_eq!(stance, home, "tick {tick}") }
                if t < ACT { assert!(stance.out == 0 && stance.zs == 0 && matches!(stance.form, Form::Up(..)), "tick {tick}: {stance:?}") }
                // Staging: while a line is on show it stands beside it and looks at the reader, but for the landing the line comes with.
                if saying(tick) && t >= SAYING.start + 2 { assert!(stance.lift == 0 && matches!(stance.form, Form::Up(pose, Shape::Even) if matches!(pose.eyes, Eyes::Out | Eyes::Shut)), "tick {tick}: {stance:?}") }
                // The ball is on the ground, and only a face on its feet sleeps.
                if stance.form == Form::Ball { assert!(stance.lift == 0 && stance.zs == 0, "tick {tick}: {stance:?}") }
                // Squash and stretch: narrow in the air but at the top of a jump, never wide there; wide only on the ground.
                if let Form::Up(_, shape) = stance.form {
                    if stance.lift > 0 && stance.zs == 0 && act_of(tick) != Some(Act::Stroll) { assert_eq!(shape == Shape::Even, stance.lift >= 2 && (stance.lift == 3 || t < ACT), "tick {tick}: {stance:?}") }
                    if shape == Shape::Squashed { assert_eq!(stance.lift, 0, "tick {tick}") }
                }
            }
        }
        assert_eq!((SAYING.start, SAYING.end < ACT), (14, true));
        // It jumps before it speaks, and only then: down, up, and down again as the line comes.
        assert_eq!([10, 11, 12, 13, 14, 15].map(|t| idle_stance(t, true).lift), [0, 1, 2, 1, 0, 0]);
        assert_eq!([10, 14].map(|t| idle_stance(t, true).form), [Form::Up(STANDING, Shape::Squashed); 2]);
        assert!((0..SAYING.end).all(|t| idle_stance(t, false) == Stance { form: idle_stance(t, false).form, ..home } && matches!(idle_stance(t, false).form, Form::Up(_, Shape::Even))));
        let of = |act: Act| (ACT..ROUND).map(|t| idle_stance(round(act) + t, false)).collect::<Vec<_>>();
        let shape = |stance: &Stance| match stance.form { Form::Up(_, shape) => Some(shape), Form::Ball => None };
        let eyes = |stance: &Stance| match stance.form { Form::Up(pose, _) => Some(pose.eyes), Form::Ball => None };

        // Rolling. Anticipation: it looks where it will go, then crouches and leans the other way.
        let roll = of(Act::Roll);
        assert_eq!(roll[..6].iter().map(eyes).collect::<Vec<_>>(), [Some(Eyes::At(2, false)); 6]);
        assert_eq!(roll[4..6].iter().map(|s| (shape(s), s.out)).collect::<Vec<_>>(), [(Some(Shape::Squashed), -2), (Some(Shape::Squashed), -4)]);
        // Slow in and slow out: the first and the last ticks of the way are the shortest, the middle ones the longest.
        let steps: Vec<i16> = roll[5..28].windows(2).map(|pair| pair[1].out - pair[0].out).collect();
        assert!(steps[1] < steps[5] && steps[5] < steps[10] && steps[21] < steps[16] && steps[16] < steps[11], "{steps:?}");
        assert!(steps[1..].iter().all(|step| *step > 0) && roll[27].out == WAY);
        // Follow through: past where it stops and back, then up through low and tall, and a blink.
        assert_eq!(roll[27..33].iter().map(|s| (shape(s), s.out)).collect::<Vec<_>>(), [(None, WAY), (None, WAY + 6), (None, WAY + 3), (Some(Shape::Squashed), WAY), (Some(Shape::Stretched), WAY), (Some(Shape::Even), WAY)]);
        assert_eq!(eyes(&roll[34]), Some(Eyes::Shut));
        // And home the same way: a look, a lean, the ball, past home and back.
        assert_eq!((eyes(&roll[50]), roll[55].out, roll[78].out, roll[79].out, roll[82]), (Some(Eyes::At(0, false)), WAY + 4, -6, -3, home));
        assert_eq!(roll.iter().filter(|s| s.form == Form::Ball).count(), 2 * (ROLL + 2));

        // Jumping: a second each, pleased in the air, a hang at the top, and the landing gives.
        let hop = of(Act::Hop);
        assert_eq!(hop[..12].iter().map(|s| s.lift).collect::<Vec<_>>(), [0, 0, 1, 2, 3, 3, 2, 1, 0, 0, 0, 0]);
        assert_eq!(hop[..11].iter().map(shape).collect::<Vec<_>>(), [Shape::Squashed, Shape::Squashed, Shape::Stretched, Shape::Stretched, Shape::Even, Shape::Even, Shape::Stretched, Shape::Stretched, Shape::Squashed, Shape::Squashed, Shape::Stretched].map(Some));
        assert!(hop.iter().all(|s| (s.lift > 0) == (eyes(s) == Some(Eyes::Glad))));
        // Arcs: the one that goes somewhere goes evenly along and up and down a curve, and comes back over another.
        assert_eq!(hop[15..23].iter().map(|s| (s.out, s.lift)).collect::<Vec<_>>(), [(0, 0), (6, 1), (12, 2), (18, 3), (24, 3), (30, 2), (36, 1), (36, 0)]);
        assert_eq!(hop[31..39].iter().map(|s| (s.out, s.lift)).collect::<Vec<_>>(), [(36, 0), (30, 1), (24, 2), (18, 3), (12, 3), (6, 2), (0, 1), (0, 0)]);

        // Walking: a look first, then out on one foot and the other with a bob, half of the way, slow at both ends.
        let stroll = of(Act::Stroll);
        let feet: Vec<([bool; 2], u8)> = stroll[4..12].iter().map(|s| match s.form { Form::Up(pose, _) => (pose.feet, s.lift), Form::Ball => ([false; 2], 9) }).collect();
        assert_eq!(feet, [([true, false], 0), ([true, false], 1), ([false, true], 0), ([false, true], 1), ([true, false], 0), ([true, false], 1), ([false, true], 0), ([false, true], 1)]);
        assert!(stroll[5].out - stroll[4].out < stroll[20].out - stroll[19].out && stroll[35].out == WAY / 2);
        // Overlapping action: it has stopped while its eyes still look ahead; then they go up to what was said.
        assert_eq!([36, 37, 38].map(|a| (stroll[a].out, eyes(&stroll[a]))), [(WAY / 2, Some(Eyes::At(2, false))), (WAY / 2, Some(Eyes::At(2, false))), (WAY / 2, Some(Eyes::At(1, true)))]);
        assert_eq!((stroll.iter().map(|s| s.out).max(), stroll.iter().filter(|s| s.form == Form::Ball).count()), (Some(WAY / 2 + 4), HALF_ROLL + 2));

        // Home again it blinks, unevenly, and is done with it before the round is over: the ticks its eyes open in.
        let opens = |round: &[Stance], from: usize| (from + 1..round.len()).filter(|&a| eyes(&round[a - 1]) == Some(Eyes::Shut) && eyes(&round[a]) == Some(Eyes::Out)).collect::<Vec<_>>();
        assert_eq!([opens(&roll, 80), opens(&hop, 38), opens(&stroll, 77)], [vec![81, 107, 115, 130, 151], vec![40, 47, 52, 66, 73], vec![78, 102, 123]]);

        // Sleeping: sitting with its eyes shut, a breath in two seconds, a z coming and going, and awake with a start.
        let nap = of(Act::Nap);
        assert!(nap.iter().filter(|s| s.zs != 0).all(|s| matches!(s.form, Form::Up(pose, _) if pose.feet == [false; 2] && pose.eyes == Eyes::Shut)));
        assert_eq!([1, 2, 3].map(|zs| nap.iter().any(|s| s.zs == zs)), [true; 3]);
        assert_eq!([10, 19, 20, 29, 30].map(|a| shape(&nap[a])), [Shape::Squashed, Shape::Squashed, Shape::Even, Shape::Even, Shape::Squashed].map(Some));
        assert_eq!((shape(&nap[86]), nap[90]), (Some(Shape::Stretched), home));
    }

    #[test]
    fn squashed_and_stretched_it_is_the_same_face() {
        let cells = |rows: &[Vec<u8>], glyphs: &[u8]| rows.iter().flatten().filter(|cell| glyphs.contains(cell)).count();
        for pose in [STANDING, super::Pose { eyes: Eyes::Shut, ..STANDING }, super::Pose { eyes: Eyes::Glad, ..STANDING }, super::Pose { feet: [true, false], ..STANDING }] {
            let (even, squashed, stretched) = (shaped(pose, Shape::Even), shaped(pose, Shape::Squashed), shaped(pose, Shape::Stretched));
            assert_eq!(even, frame_of(pose, b'*').map(|row| row.to_vec()));
            // Wider and lower, narrower and taller: two cells and a row each way.
            assert_eq!([(squashed[0].len(), squashed.len()), (stretched[0].len(), stretched.len())], [(INLINE_W + 2, INLINE_H - 1), (INLINE_W - 2, INLINE_H + 1)]);
            assert!(squashed.iter().all(|row| row.len() == squashed[0].len()) && stretched.iter().all(|row| row.len() == stretched[0].len()));
            // The eyes are the same eyes, and it is as much of a face: not a cell more or less.
            for other in [&squashed, &stretched] {
                assert_eq!((cells(other, b"wo"), cells(other, b"*wo")), (cells(&even, b"wo"), cells(&even, b"*wo")), "{pose:?}");
            }
            // The feet stay under it.
            assert_eq!(cells(&squashed[squashed.len() - 1..], b"*"), cells(&even[INLINE_H - 1..], b"*"));
            assert_eq!(cells(&stretched[stretched.len() - 1..], b"*"), cells(&even[INLINE_H - 1..], b"*"));
        }
        // Asleep it sits: breathing out it is low and wide on the ground, breathing in it is itself there.
        let sitting = super::Pose { eyes: Eyes::Shut, feet: [false; 2], ..STANDING };
        let (out, within) = (shaped(sitting, Shape::Squashed), shaped(super::Pose { squat: true, ..sitting }, Shape::Even));
        assert_eq!((out.len(), out[out.len() - 1].as_slice(), within[INLINE_H - 1].as_slice()), (INLINE_H - 2, b".************.".as_slice(), b".**********.".as_slice()));
        assert_eq!(shaped(STANDING, Shape::Squashed)[0], b"...********...");
        assert_eq!(shaped(STANDING, Shape::Stretched)[0], b".********.");
        // Eased, a way is gone slowly at both ends and is whole at its end.
        assert_eq!([0, 1, 11, 21, 22, 30].map(|k| eased(k, 22, WAY)), [0, 1, 120, 239, 240, 240]);
    }

    #[test]
    fn the_ball_turns_as_it_rolls() {
        assert_eq!(ball(0), BALL.map(|row| *row));
        assert_eq!(ball(4), ball(0));
        // A quarter to the right, the lenses are at its right, one over the other; half a turn, under it.
        let lenses = |quarters: usize| {
            let rows = ball(quarters);
            let cells: Vec<(usize, usize)> = (0..BALL_SIZE).flat_map(|y| (0..BALL_SIZE).map(move |x| (x, y))).filter(|&(x, y)| matches!(rows[y][x], b'w' | b'o')).collect();
            (cells.iter().map(|c| c.0).min().unwrap(), cells.iter().map(|c| c.0).max().unwrap(), cells.iter().map(|c| c.1).min().unwrap(), cells.iter().map(|c| c.1).max().unwrap())
        };
        assert_eq!([lenses(0), lenses(1), lenses(2), lenses(3)], [(1, 7, 2, 3), (5, 6, 1, 7), (1, 7, 5, 6), (2, 3, 1, 7)]);
        // It stays round: every turn has the outline of the first.
        let outline = |rows: [[u8; BALL_SIZE]; BALL_SIZE]| rows.map(|row| row.map(|cell| cell == b'.'));
        for quarters in 1..4 { assert_eq!(outline(ball(quarters)), outline(ball(0))) }
    }

    #[test]
    fn the_idling_face_is_drawn_when_it_moves() {
        // Four rounds are 128 seconds; it is still for most of them, and drawn only when its picture changes.
        for calls in [false, true] {
            let scene = move |tick: usize| (idle_stance(tick, calls), saying(tick));
            let (mut tick, mut drawn) = (0, 0);
            while tick < IDLE_TICKS {
                tick += held(tick % IDLE_TICKS, IDLE_TICKS, false, |one, other| scene(one) == scene(other)).unwrap();
                drawn += 1;
            }
            assert!((150..300).contains(&drawn), "{drawn} drawings in four rounds");
        }
        // A line comes and goes in a drawing of its own, whether or not the face moved with it.
        let scene = |tick: usize| (idle_stance(tick, false), saying(tick));
        assert_eq!(held(0, IDLE_TICKS, false, |one, other| scene(one) == scene(other)), Some(SAYING.start));
        assert_eq!(held(62, IDLE_TICKS, false, |one, other| scene(one) == scene(other)), Some(SAYING.end - 62));
    }

    #[test]
    fn the_steam_stays_over_the_mug() {
        let beats = |is: fn([u8; 2]) -> bool| (0..DESK_BEATS).filter(|&beat| is(STEAM[beat])).collect::<Vec<_>>();
        // Over one of the two columns right of the rim's edge, both puffs or neither.
        assert!(STEAM.iter().all(|puffs| *puffs == [0, 0] || puffs.iter().all(|column| matches!(column, 1 | 2))));
        // The beats it is gone in, and those it curls in; in the others it goes straight up.
        assert_eq!(beats(|puffs| puffs == [0, 0]), [14, 24]);
        assert_eq!(beats(|[low, high]| low != high), [0, 1, 8, 9, 10, 13, 15, 16, 19, 21, 22, 25, 28, 31]);
    }

    #[test]
    fn cells_are_whole_pixels_of_the_screen() {
        for scale_factor in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
            for nominal in [2., 3.] {
                for grow in [false, true] {
                    let cell = whole_cell(nominal, scale_factor, grow);
                    let device = cell * scale_factor;
                    assert!((device - device.round()).abs() < 1e-4 && device >= 1., "{nominal} px at {scale_factor}: {device} device px");
                    if !grow { assert!(cell <= nominal + 1e-4, "{nominal} px at {scale_factor} grew to {cell}") }
                    assert!((cell - nominal).abs() <= 0.5 / scale_factor + 1e-4 || !grow, "{nominal} px at {scale_factor}: {cell}");
                    // Every edge of a row of cells is on a pixel, and the cells are all as wide, wherever the row begins.
                    let edges: Vec<f32> = (0..=INLINE_W).map(|n| on_pixel(13.37 + n as f32 * cell, scale_factor) * scale_factor).collect();
                    for pair in edges.windows(2) {
                        assert!((pair[0] - pair[0].round()).abs() < 1e-3, "an edge between two pixels at {scale_factor}");
                        assert!((pair[1] - pair[0] - device).abs() < 1e-3, "cells of two widths at {scale_factor}");
                    }
                }
            }
        }
        // On the screens most have, a cell is what was asked for.
        assert_eq!([1., 2.].map(|scale_factor| whole_cell(2., scale_factor, true)), [2., 2.]);
        assert_eq!(whole_cell(2., 1.5, false), 2.);
        // At 125 % the face takes three of the screen's pixels a cell and the desk, which must fit its card, two.
        assert_eq!((whole_cell(2., 1.25, true) * 1.25, whole_cell(2., 1.25, false) * 1.25), (3., 2.));
    }

    #[test]
    fn tool_calls_map_to_expected_activities() {
        assert_eq!(Activity::from_tool_call("检索全文：root hair"), Activity::Searching);
        assert_eq!(Activity::from_tool_call("搜索网页：CRISPR"), Activity::Searching);
        assert_eq!(Activity::from_tool_call("查期刊分区与影响因子：Nature"), Activity::Searching);
        assert_eq!(Activity::from_tool_call("读取文献：P1"), Activity::Reading);
        assert_eq!(Activity::from_tool_call("读取思维导图：P2"), Activity::Reading);
        assert_eq!(Activity::from_tool_call("改写段落：Methods"), Activity::Writing);
        assert_eq!(Activity::from_tool_call("留批注：Intro"), Activity::Writing);
        assert_eq!(Activity::from_tool_call("导入本地 PDF：a.pdf"), Activity::Importing);
        assert_eq!(Activity::from_tool_call("生图画机制图：diagram"), Activity::Drawing);
        assert_eq!(Activity::from_tool_call("其他未命名工具"), Activity::Thinking);
    }

    #[test]
    fn run_state_and_paper_stacks_handle_boundaries() {
        assert_eq!(Activity::from_run(true, 3, 10, Activity::Reading), Activity::Reading);
        assert_eq!(Activity::from_run(false, 10, 10, Activity::Reading), Activity::Done);
        assert_eq!(Activity::from_run(false, 12, 10, Activity::Reading), Activity::Done);
        assert_eq!(Activity::from_run(false, 4, 10, Activity::Reading), Activity::Paused);
        assert_eq!(Activity::from_run(false, 0, 0, Activity::Reading), Activity::Paused);

        assert_eq!(paper_stacks(0, 0, 6), (0, 0));
        assert_eq!(paper_stacks(0, 10, 6), (6, 0));
        assert_eq!(paper_stacks(5, 10, 6), (3, 3));
        assert_eq!(paper_stacks(10, 10, 6), (0, 6));
        assert_eq!(paper_stacks(12, 10, 6), (0, 6));
    }

    #[test]
    fn the_door_is_the_button_again_after_every_call() {
        let visits: Vec<Visit> = (0..CALLS_EVERY).map(visit).collect();
        // Nothing before the call and long after it: the button as it is, and nothing drawn in those ticks.
        assert!(visits[..CALL_AFTER].iter().all(|v| *v == Visit::default()));
        assert!(visits[CALL_AFTER + 120..].iter().all(|v| *v == Visit::default()));
        assert_eq!(visit(CALLS_EVERY + CALL_AFTER), visit(CALL_AFTER));
        for (tick, pair) in visits.windows(2).enumerate() {
            let (before, after) = (pair[0], pair[1]);
            // The door comes and goes shut: the button is never an open doorway from one tick to the next.
            if before.leaf.is_none() && after.leaf.is_some() { assert_eq!(after.leaf, Some(DOOR_W), "tick {}", tick + 1) }
            if before.leaf.is_some() && after.leaf.is_none() { assert_eq!(before.leaf, Some(DOOR_W), "tick {tick}") }
            // It is gone only behind the shut door.
            if before.caller.is_some() && after.caller.is_none() { assert!(before.shut_in && after.leaf == Some(DOOR_W), "tick {tick}") }
        }
        for (tick, v) in visits.iter().enumerate() {
            if let Some(caller) = v.caller {
                // Over the button only while it is a door: up the step and in the doorway it is on the lit room.
                if caller.step > 0 || caller.along > super::WAY { assert!(v.leaf.is_some(), "tick {tick}") }
                assert!(caller.step <= 6 && caller.deep <= 8);
            }
            if v.shut_in { assert!(v.caller.is_some()) }
            if v.twinkle > 0 { assert!(v.caller.is_none() && v.leaf.is_none()) }
        }
        // Every twinkle is seen whole: the last one's five ticks are within the ticks they take.
        assert_eq!(visits.iter().map(|v| v.twinkle).max(), Some(TWINKLING));
        assert_eq!(AFTER[AFTER.len() - 1] + 5, TWINKLING);
        assert!(visits.iter().any(|v| v.caller.is_some_and(|c| c.step == 6)), "it goes in");
    }

    #[test]
    fn the_doorway_is_inside_the_button() {
        // The largest cell the door is drawn in is two pixels, in a button of 48.
        let (cell, radius) = (2., 24.);
        for y in 0..DOOR_H {
            let (from, to) = door_row(y);
            let top = DOOR_FLOOR - DOOR_H as f32 + y as f32;
            for x in [from, to] {
                for dy in [top, top + 1.] {
                    let (dx, dy) = ((f32::from(x) - f32::from(DOOR_W) / 2.) * cell, dy * cell);
                    assert!(dx.hypot(dy) < radius, "row {y}: corner {x} outside the button");
                }
            }
        }
    }


    #[test]
    fn the_twinkles_go_round_the_clock() {
        // Where each twinkle comes up, in the order they come: never twice on one hour in a row.
        assert_eq!(TWINKLE_HOURS, [9, 4, 6, 8, 4, 3, 6, 4, 9, 8]);
        assert!(TWINKLE_HOURS.windows(2).all(|pair| pair[0] != pair[1]));
        assert!(AFTER.windows(2).all(|pair| pair[0] < pair[1]));
    }

}
