//! 探索's page as columns: the library's conversation, the canvas, and the column of what is pointed at on it.
//!
//! The canvas is what is looked at, so the conversation gives way to it: it can be folded away (a habit, kept in
//! `Settings::explore_chat_folded`), and a one-line box under the canvas then asks it, bringing it back with the
//! answer coming. With an idea or a paper pointed at (`Exploring::chosen`) the column beside the canvas says all of
//! it, from the head line to the window's foot; where the page has no room for the three, the conversation is
//! folded for as long as that column is open, without the habit being rewritten. The canvas and the column answer
//! each other: the way to the idea pointed at is drawn in the accent on the canvas, the pointer over a paper or an
//! idea named in the column marks it on the canvas and the other way round, and the arrows on the canvas move what
//! is pointed at along the tree (`step`), the column following. What the column says is `explore_detail_parts`
//! (`explore.rs`); this file arranges the page and draws the column round it.

use crate::app::{Cmd, Edge, Talk, Workspace};
use crate::explore::{Do, Pick, CANVAS_MIN, CHAT_MIN, STACK_UNDER};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::explore::Exploration;

/// The column of what is pointed at: the width it comes with, and the least it is read at.
const DETAIL_W: f32 = 380.;
pub(crate) const DETAIL_MIN: f32 = 360.;

/// What 探索's page holds beside the record (`Library::explore_side`).
pub(crate) struct Side {
    /// The box under the canvas while the conversation is folded.
    pub ask: Entity<TextInput>,
    /// Where a canvas begins, while it is on show, and the field of its direction (`explore_library.rs`).
    pub start: Option<crate::explore_library::Start>,
    pub keyword: Entity<TextInput>,
    /// The idea or paper the pointer is over, on the canvas or named in the column beside it: marked on both.
    pub hover: Option<Pick>,
    /// The page as it was last drawn: how wide, whether the conversation was in it, and how wide it and the column
    /// beside the canvas were (0 when not drawn). The edges dragged and what brings the conversation back read it.
    pub page: f32,
    pub chat_hidden: bool,
    pub chat: f32,
    pub detail: f32,
}

impl Side {
    pub fn new(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Workspace>) -> Side {
        let ask = cx.new(|cx| TextInput::new("就这张画布提问…", cx));
        subscriptions.push(cx.subscribe_in(&ask, window, |this, _, event: &InputEvent, window, cx| if *event == InputEvent::Submit { this.run_explore(Do::Ask, window, cx) }));
        let keyword = crate::explore_library::keyword_input(subscriptions, window, cx);
        Side { ask, start: None, keyword, hover: None, page: 0., chat_hidden: false, chat: 0., detail: 0. }
    }
}

/// How the page is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Arrange {
    /// Side by side: each column's width, 0 for the conversation or the column of what is pointed at when not drawn.
    Row { chat: f32, canvas: f32, detail: f32 },
    /// Too narrow for the canvas beside anything: the canvas over the conversation or the column of what is pointed
    /// at, or alone.
    Stack(Under),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Under {
    Chat,
    Detail,
    Nothing,
}

impl Arrange {
    /// Whether the conversation is on the page.
    fn chat_shown(self) -> bool {
        matches!(self, Arrange::Row { chat, .. } if chat > 0.) || self == Arrange::Stack(Under::Chat)
    }
}

/// Whether a page this wide has room for the conversation, the canvas and the column of what is pointed at side by side.
pub(crate) fn fits_three(page: f32) -> bool {
    page >= CHAT_MIN + CANVAS_MIN + DETAIL_MIN
}

/// How a page `page` wide is laid out: the conversation folded by habit or not, the column of what is pointed at
/// open or not and as wide as the person left it (`detail_own`, 0 for the width it comes with), and `chat` the
/// conversation's width beside the canvas of a page that wide (`Workspace::explore_chat_width`). The conversation
/// gives way first, then the column narrows to its least; no column goes under what it is read at.
pub(crate) fn arrange(page: f32, folded: bool, detail: bool, detail_own: f32, chat: impl Fn(f32) -> f32) -> Arrange {
    let own = if detail_own > 0. { detail_own } else { DETAIL_W };
    let detail_in = |room: f32| own.min(room).max(DETAIL_MIN);
    if detail {
        if !folded && fits_three(page) {
            let detail = detail_in(page - CHAT_MIN - CANVAS_MIN);
            let chat = chat(page - detail);
            return Arrange::Row { chat, canvas: page - detail - chat, detail };
        }
        if page >= CANVAS_MIN + DETAIL_MIN {
            let detail = detail_in(page - CANVAS_MIN);
            return Arrange::Row { chat: 0., canvas: page - detail, detail };
        }
        return Arrange::Stack(Under::Detail);
    }
    if page < STACK_UNDER { return Arrange::Stack(if folded { Under::Nothing } else { Under::Chat }) }
    if folded { return Arrange::Row { chat: 0., canvas: page, detail: 0. } }
    let chat = chat(page);
    Arrange::Row { chat, canvas: page - chat, detail: 0. }
}

/// The way from an idea's seed to it, the seed first.
pub(crate) fn way(run: &Exploration, id: usize) -> Vec<usize> {
    let mut way = vec![];
    let mut at = run.idea(id).map(|idea| idea.id);
    // A record whose parents went round in a ring would not end: no way is longer than the ideas there are.
    while let Some(id) = at.filter(|_| way.len() <= run.ideas.len()) {
        way.push(id);
        at = run.idea(id).and_then(|idea| idea.parent);
    }
    way.reverse();
    way
}

/// What came of an idea: the ideas it opened and those they opened, itself not among them.
pub(crate) fn branch(run: &Exploration, id: usize) -> Vec<usize> {
    let mut branch = vec![];
    // An idea is written after the one it came from, so one pass finds them all.
    for idea in &run.ideas {
        if idea.parent.is_some_and(|parent| parent == id || branch.contains(&parent)) { branch.push(idea.id) }
    }
    branch
}

/// An arrow key on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// To the idea it came from.
    Left,
    /// To the first idea it opened.
    Right,
    /// To the one above or below it in its column.
    Up,
    Down,
}

/// Where an arrow key goes from the idea pointed at: along the tree as it is placed (`Exploration::layout`), the
/// first seed when nothing is pointed at; nothing where there is no further to go.
pub(crate) fn step(run: &Exploration, from: Option<usize>, to: Step) -> Option<usize> {
    let placed = run.layout();
    let row = |a: &&wisp_core::explore::Placed, b: &&wisp_core::explore::Placed| a.row.total_cmp(&b.row);
    let Some(me) = from.and_then(|id| placed.iter().find(|placed| placed.id == id)) else {
        return placed.iter().filter(|placed| placed.depth == 0).min_by(row).map(|placed| placed.id);
    };
    match to {
        Step::Left => run.idea(me.id).and_then(|idea| idea.parent),
        Step::Right => placed.iter().filter(|placed| run.idea(placed.id).is_some_and(|idea| idea.parent == Some(me.id))).min_by(row).map(|placed| placed.id),
        Step::Up => placed.iter().filter(|placed| placed.depth == me.depth && placed.row < me.row).max_by(row).map(|placed| placed.id),
        Step::Down => placed.iter().filter(|placed| placed.depth == me.depth && placed.row > me.row).min_by(row).map(|placed| placed.id),
    }
}

impl Workspace {
    /// 探索's page: the conversation (unless folded), the canvas, and the column of what is pointed at, as `arrange`
    /// lays them out for a page this wide.
    pub(crate) fn render_explore_page(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let detail = self.lib.as_ref().filter(|lib| lib.explore_side.start.is_none()).and_then(|lib| lib.exploring.as_ref()).is_some_and(|ex| match ex.chosen {
            Some(Pick::Papers) => !ex.run.papers.is_empty(),
            Some(Pick::Idea(id)) => ex.run.idea(id).is_some(),
            Some(Pick::Paper(paper)) => paper < ex.run.papers.len(),
            None => false,
        });
        let arranged = arrange(width, self.settings.explore_chat_folded, detail, self.settings.explore_detail_width, |page| self.explore_chat_width(page));
        if let Some(lib) = self.lib.as_mut() {
            let side = &mut lib.explore_side;
            (side.page, side.chat_hidden) = (width, !arranged.chat_shown());
            (side.chat, side.detail) = match arranged { Arrange::Row { chat, detail, .. } => (chat, detail), Arrange::Stack(_) => (0., 0.) };
        }
        let canvas = self.render_exploration(window, cx);
        let Arrange::Row { chat, canvas: canvas_width, detail } = arranged else {
            let under = match arranged {
                Arrange::Stack(Under::Chat) => Some(div().flex_1().min_h_0().w(px(width)).overflow_hidden().child(self.render_chat(Talk::Library, window, cx)).into_any_element()),
                Arrange::Stack(Under::Detail) => self.render_explore_detail(width, false, cx).map(|column| column.flex_1().min_h_0().into_any_element()),
                _ => None,
            };
            let alone = under.is_none();
            return div().id("explore-page").flex().flex_col().size_full()
                .child(div().flex().flex_none().w(px(width)).when(alone, |d| d.flex_1().min_h_0()).when(!alone, |d| d.h(relative(0.54)).border_b_1().border_color(Theme::line())).overflow_hidden().child(canvas))
                .children(under)
                .into_any_element();
        };
        let shown = chat > 0.;
        let column = div().relative().flex().flex_none().w(px(canvas_width)).h_full()
            // Beside the conversation the canvas's column is carried up through the title strip; at the page's left
            // edge it stands under the strip as the conversation alone does.
            .when(shown, |d| d.border_l_1().border_color(Theme::line()).child(ui::strip_cap(Theme::bg_body())))
            .child(canvas);
        let held = self.resizing;
        // Widths in pixels for all: a column that shares the row is measured wider than it is drawn.
        div()
            .id("explore-page")
            .relative()
            .flex()
            .size_full()
            .when(shown, |d| d.child(div().flex_none().w(px(chat)).h_full().overflow_hidden().child(self.render_chat(Talk::Library, window, cx))))
            .child(column)
            .children((detail > 0.).then(|| self.render_explore_detail(detail, true, cx)).flatten())
            .when(shown, |d| d.child(edge("explore-edge", chat, Edge::Canvas, held == Some(Edge::Canvas), cx)))
            .when(detail > 0., |d| d.child(edge("explore-detail-edge", chat + canvas_width, Edge::CanvasDetail, held == Some(Edge::CanvasDetail), cx)))
            .into_any_element()
    }

    /// The column of what is pointed at: its head in the band the canvas's head is in, and what it says under it,
    /// scrolled in itself. `beside`: standing beside the canvas, carried up through the title strip as it is.
    fn render_explore_detail(&self, width: f32, beside: bool, cx: &mut Context<Self>) -> Option<Div> {
        let (head, rows) = self.explore_detail_parts(cx)?;
        let ex = self.lib.as_ref()?.exploring.as_ref()?;
        Some(div().relative().flex().flex_col().flex_none().w(px(width)).when(beside, |d| d.h_full()).bg(Theme::bg_body())
            .when(beside, |d| d.border_l_1().border_color(Theme::line()).child(ui::strip_cap(Theme::bg_body())))
            .child(ui::column_head().child(head))
            .child(div().id("explore-detail").flex_1().min_h_0().overflow_y_scroll().track_scroll(&ex.card_scroll)
                .child(div().flex().flex_col().gap(px(6.)).w(px(width)).px(px(16.)).pt(px(12.)).pb(px(24.)).children(rows))))
    }

    /// The button at the end of the canvas's head that folds the conversation away and brings it back.
    pub(crate) fn explore_fold_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let hidden = self.lib.as_ref().is_some_and(|lib| lib.explore_side.chat_hidden);
        let tip = if hidden { t("展开对话") } else { t("收起对话，让画布占满") };
        ui::icon_action("explore-fold", "panel-left", if hidden { Theme::accent() } else { Theme::text_secondary() }, tip).on_click(self.on(Cmd::Explore(Do::Fold(!hidden)), cx))
    }

    /// The box under the canvas while the conversation is folded: what is sent there goes to the conversation.
    pub(crate) fn explore_ask_box(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let side = &self.lib.as_ref()?.explore_side;
        if !side.chat_hidden { return None }
        Some(div().flex().flex_none().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).border_t_1().border_color(Theme::line()).bg(Theme::bg_body())
            .child(ui::icon("message-square", 14., Theme::text_tertiary()))
            .child(div().flex_1().min_w_0().child(ui::field(&side.ask, window, cx)))
            .child(ui::icon_action("explore-ask-send", "send", Theme::text_secondary(), t("发给对话，对话随之展开")).on_click(self.on(Cmd::Explore(Do::Ask), cx))))
    }

    /// An idea or a paper named in the column: a click points at it, the pointer over it marks it on the canvas,
    /// and the pointer over it on the canvas marks it here.
    pub(crate) fn explore_named(&self, named: Stateful<Div>, pick: Pick, cx: &mut Context<Self>) -> Stateful<Div> {
        let marked = self.lib.as_ref().is_some_and(|lib| lib.explore_side.hover == Some(pick));
        named.cursor_pointer().rounded(px(4.)).px(px(4.)).mx(px(-4.))
            .text_color(if marked { Theme::accent() } else { Theme::text() })
            .when(marked, |d| d.bg(Theme::hover()))
            .hover(|s| s.text_color(Theme::accent()))
            .on_hover(cx.listener(move |this, on: &bool, window, cx| this.run_explore(Do::Hover(pick, *on), window, cx)))
            .on_click(self.on(Cmd::Explore(Do::Pick(Some(pick))), cx))
    }

    /// The way from an idea's seed to it as a line: each idea, and the paper that opened the next.
    pub(crate) fn explore_way_line(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()).map(|ex| &ex.run) else { return div().into_any_element() };
        let arrow = || div().flex_none().text_color(Theme::text_tertiary()).child("→");
        let mut line = div().flex().flex_wrap().items_center().gap(px(4.)).text_size(text_px(12.));
        let way = way(run, id);
        for (n, step) in way.iter().copied().enumerate() {
            let Some(idea) = run.idea(step) else { continue };
            if n > 0 {
                if let Some(held) = idea.paper.and_then(|paper| run.papers.get(paper).map(|held| (paper, held))) {
                    let (paper, held) = held;
                    line = line.child(arrow()).child(self.explore_named(div().id(("explore-way-paper", step)).flex_none().tooltip(ui::tip(held.paper.title.clone())).child(format!("P{}", paper + 1)), Pick::Paper(paper), cx));
                }
                line = line.child(arrow());
            }
            line = if step == id {
                line.child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(format!("I{step}")))
            } else {
                line.child(self.explore_named(div().id(("explore-way-idea", step)).flex_none().tooltip(ui::tip(idea.title.clone())).child(format!("I{step}")), Pick::Idea(step), cx))
            };
        }
        line.into_any_element()
    }

    /// The conversation comes back: what speaks to it while it is folded is seen arriving there. Where the page has
    /// no room for all three, the column of what is pointed at gives way to it.
    pub(crate) fn explore_chat_back(&mut self, cx: &mut Context<Self>) {
        if self.settings.explore_chat_folded {
            self.settings.explore_chat_folded = false;
            self.save_settings(cx);
        }
        let Some(lib) = self.lib.as_mut() else { return };
        let page = lib.explore_side.page;
        let Some(ex) = lib.exploring.as_mut() else { return };
        if ex.chosen.is_some() && !fits_three(page) {
            ex.chosen = None;
            self.explore_show(cx);
        }
        cx.notify();
    }

    /// The button in the canvas's head: the conversation folded away, a habit kept, or brought back.
    pub(crate) fn explore_fold(&mut self, folded: bool, cx: &mut Context<Self>) {
        if !folded { return self.explore_chat_back(cx) }
        self.settings.explore_chat_folded = true;
        self.save_settings(cx);
        cx.notify();
    }

    /// What the box under the canvas holds goes to the library's conversation the way its own box sends, and the
    /// conversation comes back with the answer coming. A question half written in the conversation's box is not
    /// lost: the words go after it there, to be sent from there.
    pub(crate) fn explore_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let words = lib.explore_side.ask.read(cx).text().trim().to_string();
        if words.is_empty() { return }
        lib.explore_side.ask.update(cx, |input, cx| input.set_text("", cx));
        let draft = lib.library_chat.input.read(cx).text().to_string();
        self.explore_chat_back(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let input = lib.library_chat.input.clone();
        input.read(cx).focus(window);
        if draft.trim().is_empty() {
            input.update(cx, |input, cx| input.replace_range(0..draft.len(), &words, cx));
            return self.ask_library(cx);
        }
        input.update(cx, |input, cx| input.replace_range(draft.len()..draft.len(), &format!("\n{words}"), cx));
        cx.notify();
    }

    /// The pointer came onto an idea or a paper, or left it: marked on the canvas and in the column while it is there.
    pub(crate) fn explore_hover(&mut self, pick: Pick, on: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let side = &mut lib.explore_side;
        // Leaving one row for the next may be heard after coming onto the next.
        let now = if on { Some(pick) } else if side.hover == Some(pick) { None } else { return };
        if side.hover == now { return }
        side.hover = now;
        if let Some(ex) = lib.exploring.as_ref() { ex.view.update(cx, |view, cx| view.mark(now, cx)) }
        cx.notify();
    }

    /// How wide the column of what is pointed at was last drawn beside the canvas: 0 when it was not, or when the
    /// page on show is another that shares the conversation's edge (审稿's has the page before 探索's).
    pub(crate) fn explore_detail_drawn(&self) -> f32 {
        if self.referee_on_show() || self.audit_on_show() || !self.explore_on_show() { return 0. }
        self.lib.as_ref().map_or(0., |lib| lib.explore_side.detail)
    }

    /// The edge between the canvas and the column of what is pointed at is being dragged: the column reaches from
    /// the pointer to the page's right edge, the canvas keeping what it is looked at in.
    pub fn drag_canvas_detail(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.resizing != Some(Edge::CanvasDetail) { return }
        if event.pressed_button != Some(MouseButton::Left) { return self.end_drag(cx) }
        let Some(side) = self.lib.as_ref().map(|lib| &lib.explore_side) else { return self.end_drag(cx) };
        let right = f32::from(window.viewport_size().width) - self.detail_width(window);
        let room = side.page - CANVAS_MIN - side.chat;
        let width = (right - f32::from(event.position.x)).min(room).max(DETAIL_MIN);
        if (width - self.settings.explore_detail_width).abs() < 0.5 { return }
        self.settings.explore_detail_width = width;
        cx.notify();
    }
}

/// An edge between two of the page's columns, `left` from the page's left: drag it to give either more room, click
/// it twice for the widths they came with.
pub(crate) fn edge(id: &'static str, left: f32, which: Edge, held: bool, cx: &mut Context<Workspace>) -> Stateful<Div> {
    div()
        .id(id)
        .group(id)
        .absolute()
        .top_0()
        .left(px(left - 4.))
        .w(px(9.))
        .h_full()
        .flex()
        .justify_center()
        .cursor_col_resize()
        .occlude()
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            if event.click_count >= 2 {
                this.resizing = None;
                match which {
                    Edge::CanvasDetail => this.settings.explore_detail_width = 0.,
                    _ => this.settings.explore_chat_width = 0.,
                }
                this.save_settings(cx);
            } else {
                this.resizing = Some(which);
            }
            cx.notify();
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
        .child(div().w(px(2.)).h_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover(id, |s| s.bg(Theme::accent().opacity(0.5)))))
}

#[cfg(test)]
mod tests {
    use super::{arrange, branch, fits_three, step, way, Arrange, Step, Under, DETAIL_MIN};
    use crate::explore::{CANVAS_MIN, CHAT_MIN};
    use wisp_core::explore::{Exploration, Idea, Plan};

    /// The conversation's width beside a canvas as `Workspace::explore_chat_width` gives it with no width of the person's.
    fn chat(page: f32) -> f32 {
        (page * 0.36).clamp(360., 500.).min(page - CANVAS_MIN).max(CHAT_MIN.min(page * 0.5))
    }

    #[test]
    fn three_columns_where_there_is_room_and_the_conversation_gives_way_first() {
        // Wide: all three, the column at its own width, none under its least.
        let Arrange::Row { chat: c, canvas, detail } = arrange(1400., false, true, 0., chat) else { panic!() };
        assert_eq!(detail, 380.);
        assert!(c >= CHAT_MIN && canvas >= CANVAS_MIN && (c + canvas + detail - 1400.).abs() < 0.01);
        // Just too narrow for three: the conversation is folded, not the habit.
        let narrow = CHAT_MIN + CANVAS_MIN + DETAIL_MIN - 1.;
        assert!(!fits_three(narrow));
        assert_eq!(arrange(narrow, false, true, 0., chat), Arrange::Row { chat: 0., canvas: narrow - 380., detail: 380. });
        // Closed, the conversation is back.
        assert!(matches!(arrange(narrow, false, false, 0., chat), Arrange::Row { chat, .. } if chat > 0.));
        // Folded by habit: the canvas has the page, or the page less the column.
        assert_eq!(arrange(1400., true, false, 0., chat), Arrange::Row { chat: 0., canvas: 1400., detail: 0. });
        assert_eq!(arrange(1400., true, true, 0., chat), Arrange::Row { chat: 0., canvas: 1020., detail: 380. });
        // A column dragged wide gives the canvas no less than its least.
        let Arrange::Row { canvas, detail, .. } = arrange(1000., true, true, 900., chat) else { panic!() };
        assert_eq!((canvas, detail), (CANVAS_MIN, 580.));
        // Too narrow for the canvas beside anything: stacked.
        assert_eq!(arrange(700., false, true, 0., chat), Arrange::Stack(Under::Detail));
        assert_eq!(arrange(700., false, false, 0., chat), Arrange::Stack(Under::Chat));
        assert_eq!(arrange(700., true, false, 0., chat), Arrange::Stack(Under::Nothing));
        // Under the old line for stacking, the canvas and the column still stand side by side where both fit.
        assert_eq!(arrange(800., false, true, 0., chat), Arrange::Row { chat: 0., canvas: 420., detail: 380. });
        assert_eq!(arrange(790., false, true, 0., chat), Arrange::Row { chat: 0., canvas: 420., detail: 370. });
    }

    fn tree() -> Exploration {
        // 1 and 2 are seeds; 3 and 4 came of 1, 5 of 3.
        let idea = |id: usize, parent: Option<usize>| Idea { id, parent, title: format!("idea {id}"), ..Default::default() };
        let mut run = Exploration::new("roots", Plan::default());
        run.ideas = vec![idea(1, None), idea(2, None), idea(3, Some(1)), idea(4, Some(1)), idea(5, Some(3))];
        run
    }

    #[test]
    fn the_way_to_an_idea_starts_at_its_seed() {
        let run = tree();
        assert_eq!(way(&run, 5), vec![1, 3, 5]);
        assert_eq!(way(&run, 2), vec![2]);
        assert!(way(&run, 9).is_empty());
        // A ring of parents ends.
        let mut ring = tree();
        ring.ideas[0].parent = Some(5);
        assert!(way(&ring, 5).len() <= ring.ideas.len() + 1);
    }

    #[test]
    fn what_came_of_an_idea_is_its_branch_without_itself() {
        let run = tree();
        assert_eq!(branch(&run, 1), vec![3, 4, 5]);
        assert_eq!(branch(&run, 3), vec![5]);
        assert!(branch(&run, 2).is_empty());
        assert!(branch(&run, 5).is_empty());
    }

    #[test]
    fn the_arrows_go_along_the_tree() {
        let run = tree();
        assert_eq!(step(&run, None, Step::Down), Some(1));
        assert_eq!(step(&run, Some(5), Step::Left), Some(3));
        assert_eq!(step(&run, Some(1), Step::Left), None);
        assert_eq!(step(&run, Some(1), Step::Right), Some(3));
        assert_eq!(step(&run, Some(3), Step::Down), Some(4));
        assert_eq!(step(&run, Some(4), Step::Up), Some(3));
        assert_eq!(step(&run, Some(1), Step::Up), None);
        assert_eq!(step(&run, Some(4), Step::Right), None);
    }
}
