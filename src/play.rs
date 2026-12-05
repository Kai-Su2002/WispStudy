//! 小游戏: what the researcher on a conversation's box offers when it is double-clicked (`chat.rs`, `face_on_box`). A
//! menu of three games and 随便玩一个, a dialog that plays one, a timer that steps it. The rules are
//! `wisp_core::play`; everything here is drawn in cells as the researcher is, with no picture of its own, so the games
//! add their code to the package and nothing else.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::app::{Cmd, Modal, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::mascot::{Look, paint_face, paint_rect, whole_cell};
use crate::menus::MenuItem;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::play::{self, Dir, Game, Kind, Pairs, State};

/// What a click or a key asks of the games.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// A game of the menu; `None` is 随便玩一个.
    Start(Option<Kind>),
    /// The same game anew.
    Again,
    /// 换一个: another of the three.
    Other,
    /// A card of Pairs, clicked.
    Flip(usize),
    /// The board of Leap, clicked.
    Jump,
}

/// A game being played in its dialog (`Modal::Play`).
pub struct Playing {
    pub game: Game,
    /// Which game this is: the timer of an earlier one stops when it finds another.
    round: u64,
    best: Option<u32>,
    new_best: bool,
}

static ROUNDS: AtomicU64 = AtomicU64::new(0);

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |since| since.as_nanos() as u64)
}

/// A game's name, the key of its English.
pub(crate) fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Trail => "捡文献",
        Kind::Leap => "跳纸堆",
        Kind::Pairs => "翻牌配对",
    }
}

/// The eight pictures of Pairs, seven cells by seven.
const PICTURES: [[&[u8; 7]; 7]; 8] = [
    // A page with a corner folded.
    [b"#####..", b"#...##.", b"#.##.##", b"#.....#", b"#.###.#", b"#.....#", b"#######"],
    // An open book.
    [b".......", b"##...##", b"#.#.#.#", b"#..#..#", b"#..#..#", b"#..#..#", b".##.##."],
    // A flask.
    [b"..###..", b"...#...", b"...#...", b"..#.#..", b".#...#.", b"#.###.#", b"#######"],
    // A mug.
    [b".......", b"#####..", b"#...###", b"#...#.#", b"#...###", b"#...#..", b"#####.."],
    // A magnifying glass.
    [b".###...", b"#...#..", b"#...#..", b"#...#..", b".###...", b"....##.", b".....##"],
    // A bulb.
    [b"..###..", b".#...#.", b".#...#.", b".#...#.", b"..#.#..", b"..###..", b"..###.."],
    // A pen.
    [b".....##", b"....###", b"...###.", b"..###..", b".###...", b"##.....", b"#......"],
    // A star.
    [b"...#...", b"...#...", b"#######", b".#####.", b"..###..", b".##.##.", b"##...##"],
];

/// Pixels of a cell of Trail, of Leap, of a picture of Pairs.
const TRAIL_CELL: f32 = 16.;
const LEAP_CELL: f32 = 3.;
const CARD: f32 = 64.;
const CARD_GAP: f32 = 8.;
const PICTURE_CELL: f32 = 6.;

impl Workspace {
    /// The menu of a double click on the researcher: 随便玩一个, then the three, each with its best beside it.
    pub(crate) fn games_menu(&self) -> (Vec<MenuItem>, Vec<usize>) {
        let mut items = vec![MenuItem { label: t("随便玩一个").into(), checked: false, note: None, cmd: Cmd::Play(Do::Start(None)) }];
        for kind in Kind::ALL {
            let note = self.settings.play_best.get(kind.key()).map(|best| best_words(kind, *best).into());
            items.push(MenuItem { label: t(name(kind)).into(), checked: false, note, cmd: Cmd::Play(Do::Start(Some(kind))) });
        }
        (items, vec![1])
    }

    pub(crate) fn play(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.playing().map(|playing| playing.game.kind());
        match what {
            Do::Start(kind) => self.start_game(kind.unwrap_or_else(|| play::pick(seed(), None)), window, cx),
            Do::Other => self.start_game(play::pick(seed(), now), window, cx),
            Do::Again => {
                if let Some(kind) = now { self.start_game(kind, window, cx) }
            }
            Do::Flip(card) => self.flip_card(card, cx),
            Do::Jump => {
                if let Some(Game::Leap(leap)) = self.playing_mut().map(|playing| &mut playing.game) { leap.jump() }
                cx.notify();
            }
        }
    }

    /// `playstep:<n>` (`dev.rs`): n steps of the game on show, with Leap jumping in time.
    #[cfg(debug_assertions)]
    pub(crate) fn play_steps(&mut self, steps: usize, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        for _ in 0..steps {
            if let Game::Leap(leap) = &mut playing.game
                && leap.grounded()
                && leap.piles.iter().any(|pile| pile.x > play::RUNNER_X && pile.x - (play::RUNNER_X + play::RUNNER_W) < 14.)
            {
                leap.jump()
            }
            match &mut playing.game {
                Game::Trail(trail) if trail.state == State::Ready => trail.turn(Dir::Down),
                Game::Leap(leap) if leap.state == State::Ready => leap.jump(),
                _ => {}
            }
            playing.game.step();
        }
        if playing.game.state() == State::Over { self.game_over(cx) }
        cx.notify();
    }

    fn playing(&self) -> Option<&Playing> {
        match &self.modal {
            Some(Modal::Play(playing)) => Some(playing),
            _ => None,
        }
    }

    fn playing_mut(&mut self) -> Option<&mut Playing> {
        match &mut self.modal {
            Some(Modal::Play(playing)) => Some(playing),
            _ => None,
        }
    }

    fn start_game(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let round = ROUNDS.fetch_add(1, Ordering::Relaxed) + 1;
        let best = self.settings.play_best.get(kind.key()).copied();
        let game = Game::new(kind, seed());
        let moves = game.interval_ms().is_some();
        self.modal = Some(Modal::Play(Box::new(Playing { game, round, best, new_best: false })));
        // The keys are the window's, not the box's the face stood on.
        window.focus(&self.focus);
        if moves { self.play_clock(round, window, cx) }
        cx.notify();
    }

    /// The steps of a game that moves by itself, for as long as its dialog is open. While it waits for its first key,
    /// once it is over, and behind another window it is not stepped and not drawn.
    fn play_clock(&mut self, round: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| loop {
            let wait = this.update(cx, |this, _| this.playing().filter(|playing| playing.round == round).and_then(|playing| playing.game.interval_ms())).ok().flatten();
            let Some(wait) = wait else { break };
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            if this.update_in(cx, |this, window, cx| this.play_tick(round, window.is_window_active(), cx)).is_err() { break }
        })
        .detach();
    }

    fn play_tick(&mut self, round: u64, active: bool, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut().filter(|playing| playing.round == round) else { return };
        // Behind another window it waits: a run of piles is not lost while the person looks elsewhere.
        if !active || playing.game.state() != State::On { return }
        playing.game.step();
        if playing.game.state() == State::Over { self.game_over(cx) }
        cx.notify();
    }

    /// A game ended: a best is kept in the settings.
    fn game_over(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        let (kind, score) = (playing.game.kind(), playing.game.score());
        if !kind.beats(score, playing.best) { return }
        playing.best = Some(score);
        playing.new_best = true;
        self.settings.play_best.insert(kind.key().to_string(), score);
        self.save_settings(cx);
    }

    fn flip_card(&mut self, card: usize, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        let round = playing.round;
        let Game::Pairs(pairs) = &mut playing.game else { return };
        pairs.flip(card);
        let (missed, turns, over) = (pairs.missed(), pairs.turns, pairs.state == State::Over);
        if over { self.game_over(cx) }
        // Two that are no pair are looked at for a moment and turn back, unless another card is turned first.
        if missed {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(900)).await;
                this.update(cx, |this, cx| {
                    if let Some(Game::Pairs(pairs)) = this.playing_mut().filter(|playing| playing.round == round).map(|playing| &mut playing.game)
                        && pairs.turns == turns
                    {
                        pairs.settle();
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// The arrow keys and Enter while a game is open: they are the game's.
    pub(crate) fn play_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(playing) = self.playing_mut() else { return false };
        if nav == Nav::Open { self.play_enter(window, cx); return true }
        let dir = match nav {
            Nav::Up => Dir::Up,
            Nav::Down => Dir::Down,
            Nav::Left => Dir::Left,
            Nav::Right => Dir::Right,
            _ => return true,
        };
        match &mut playing.game {
            Game::Trail(trail) => trail.turn(dir),
            Game::Leap(leap) => {
                if dir == Dir::Up { leap.jump() }
            }
            Game::Pairs(pairs) => pairs.move_cursor(dir),
        }
        cx.notify();
        true
    }

    /// Enter, the space bar, the dialog's own Enter: the game's one action, or another round once it is over.
    pub(crate) fn play_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playing) = self.playing_mut() else { return };
        if playing.game.state() == State::Over { return self.play(Do::Again, window, cx) }
        match &mut playing.game {
            Game::Trail(_) => {}
            Game::Leap(leap) => leap.jump(),
            Game::Pairs(pairs) => {
                let card = pairs.cursor;
                return self.flip_card(card, cx);
            }
        }
        cx.notify();
    }

    /// The space bar, which no binding has: heard by the window while a game is open.
    pub(crate) fn play_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.playing().is_none() || event.keystroke.key != "space" || event.keystroke.modifiers.modified() { return }
        cx.stop_propagation();
        if !event.is_held { self.play_enter(window, cx) }
    }

    pub(crate) fn render_play_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let playing = self.playing()?;
        let game = &playing.game;
        let kind = game.kind();
        let state = game.state();
        let score = game.score();
        let counted = match kind {
            Kind::Trail => tf!("捡到 {score} 篇", "{score} papers"),
            Kind::Leap => tf!("越过 {score} 堆", "{score} piles cleared"),
            Kind::Pairs => tf!("翻了 {score} 次", "{score} turns"),
        };
        let best = playing.best.map(|best| best_words(kind, best));
        let how = match kind {
            Kind::Trail => t("方向键转向，捡起文献；别撞墙，也别撞上自己。"),
            Kind::Leap => t("↑、空格、Enter 或点一下起跳，越过纸堆。"),
            Kind::Pairs => t("点牌翻开，或用方向键和空格；两张一样就留下。"),
        };
        let said = match (state, kind) {
            (State::Ready, Kind::Trail) => Some(t("按方向键开始").to_string()),
            (State::Ready, Kind::Leap) => Some(t("按 ↑ 或空格开始").to_string()),
            (State::Over, Kind::Pairs) => Some(t("都配上了！").to_string()),
            (State::Over, Kind::Trail) if matches!(game, Game::Trail(trail) if trail.body.len() as i32 == play::TRAIL_W * play::TRAIL_H) => Some(t("铺满了！").to_string()),
            (State::Over, Kind::Trail) => Some(t("撞上了").to_string()),
            (State::Over, Kind::Leap) => Some(t("绊倒了").to_string()),
            _ => None,
        };
        let said = said.map(|said| if state == State::Over { if playing.new_best { tf!("{said}　新纪录！空格再来一局", "{said} A new best! Space plays again") } else { tf!("{said}　空格再来一局", "{said} Space plays again") } } else { said });
        let board = match game {
            Game::Trail(trail) => trail_board(trail.clone()).into_any_element(),
            Game::Leap(leap) => {
                let leap = leap.clone();
                div()
                    .id("play-leap")
                    .w(px(play::LEAP_W * LEAP_CELL))
                    .h(px(play::LEAP_H * LEAP_CELL))
                    .rounded(px(8.))
                    .bg(Theme::bg_sunken())
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.play(Do::Jump, window, cx)))
                    .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_leap(bounds, &leap, window)).size_full())
                    .into_any_element()
            }
            Game::Pairs(pairs) => self.pairs_board(pairs, cx).into_any_element(),
        };
        let status = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .text_size(text_px(12.))
            .text_color(Theme::text_secondary())
            .child(div().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(counted))
            .children(said.map(|said| div().min_w_0().truncate().text_color(if playing.new_best { Theme::success() } else { Theme::text_secondary() }).child(said)))
            .children(best.map(|best| div().flex_none().text_color(Theme::text_tertiary()).child(best)));
        Some(
            ui::dialog(480.)
                .child(ui::dialog_title(t(name(kind))))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .px(px(20.))
                        .py(px(8.))
                        .child(status)
                        .child(div().flex().justify_center().child(board))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(how)),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(20.))
                        .py(px(14.))
                        .child(ui::secondary_button("play-other", t("换一个")).on_click(self.on(Cmd::Play(Do::Other), cx)))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))
                                .child(ui::primary_button("play-again", t("再来一局")).on_click(self.on(Cmd::Play(Do::Again), cx))),
                        ),
                ),
        )
    }

    fn pairs_board(&self, pairs: &Pairs, cx: &mut Context<Self>) -> Div {
        let cards = (0..play::CARDS).map(|card| {
            let (shown, matched, at) = (pairs.shown(card), pairs.matched[card], pairs.cursor == card);
            let picture = pairs.cards[card] as usize;
            let face = div()
                .id(("play-card", card))
                .flex()
                .items_center()
                .justify_center()
                .size(px(CARD))
                .rounded(px(10.))
                .border_2()
                .border_color(if at { Theme::text() } else if shown && !matched { Theme::accent() } else { gpui::transparent_black() })
                .bg(if matched { Theme::bg_sunken() } else if shown { Theme::bg_body() } else { Theme::accent() })
                .when(!shown, |d| d.cursor_pointer().hover(|s| s.opacity(0.85)))
                .on_click(self.on(Cmd::Play(Do::Flip(card)), cx));
            let size = 7. * PICTURE_CELL;
            if shown {
                face.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_picture(bounds, picture, if matched { Theme::text_tertiary() } else { Theme::accent() }, window)).size(px(size)))
            } else {
                // The back of a card: the researcher's lenses.
                face.child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_back(bounds, window)).size(px(size)))
            }
        });
        let width = play::PAIR_COLUMNS as f32 * CARD + (play::PAIR_COLUMNS - 1) as f32 * CARD_GAP;
        div().flex().flex_wrap().gap(px(CARD_GAP)).w(px(width)).children(cards)
    }
}

/// 最好 n: the most for two games, the fewest turns for Pairs.
fn best_words(kind: Kind, best: u32) -> String {
    if kind.fewer_is_better() { tf!("最少 {best} 次", "Best: {best} turns") } else { tf!("最好 {best}", "Best: {best}") }
}

fn trail_board(trail: play::Trail) -> impl IntoElement {
    div()
        .w(px(play::TRAIL_W as f32 * TRAIL_CELL))
        .h(px(play::TRAIL_H as f32 * TRAIL_CELL))
        .rounded(px(8.))
        .bg(Theme::bg_sunken())
        .child(canvas(|_, _, _| (), move |bounds, _, window, _| paint_trail(bounds, &trail, window)).size_full())
}

/// A cell of Trail is eight units of two pixels: a paper in it, or a piece of the trail with a unit of gap around it.
fn paint_trail(bounds: Bounds<Pixels>, trail: &play::Trail, window: &mut Window) {
    let unit = whole_cell(TRAIL_CELL / 8., window.scale_factor(), false);
    let at = |x: i32, y: i32| (x as f32 * 8., y as f32 * 8.);
    let origin = bounds.origin;
    let (px_, py_) = at(trail.paper.0, trail.paper.1);
    // The sheet is the lighter of paper and ink, as the white of the researcher's eye: on the board in either set of colours.
    let (white, pupil) = if crate::theme::dark() { (Theme::text(), Theme::bg_body()) } else { (Theme::bg_body(), Theme::text()) };
    if trail.state != State::Over || trail.body.len() as i32 != play::TRAIL_W * play::TRAIL_H {
        paint_rect(origin, unit, px_ + 1.5, py_ + 1., 5., 6., Theme::line_strong(), window);
        paint_rect(origin, unit, px_ + 2., py_ + 1.5, 4., 5., white, window);
        for line in [2.5, 4., 5.5] { paint_rect(origin, unit, px_ + 2.5, py_ + line, if line > 5. { 2. } else { 3. }, 0.5, Theme::text_tertiary(), window) }
    }
    let body = if trail.state == State::Over { Theme::text_tertiary() } else { Theme::accent() };
    for &(x, y) in trail.body.iter().rev() {
        let (gx, gy) = at(x, y);
        paint_rect(origin, unit, gx + 0.5, gy + 0.5, 7., 7., body, window);
    }
    // The head looks where it goes: two lenses with a pupil each, turned that way.
    let (hx, hy) = at(trail.body[0].0, trail.body[0].1);
    let (lenses, look): ([(f32, f32); 2], (f32, f32)) = match trail.heading() {
        Dir::Right => ([(4.5, 1.5), (4.5, 4.5)], (1., 0.5)),
        Dir::Left => ([(1.5, 1.5), (1.5, 4.5)], (0., 0.5)),
        Dir::Up => ([(1.5, 1.5), (4.5, 1.5)], (0.5, 0.)),
        Dir::Down => ([(1.5, 4.5), (4.5, 4.5)], (0.5, 1.)),
    };
    for (lx, ly) in lenses {
        paint_rect(origin, unit, hx + lx, hy + ly, 2., 2., white, window);
        if trail.state == State::Over {
            paint_rect(origin, unit, hx + lx, hy + ly + 0.75, 2., 0.5, pupil, window);
        } else {
            paint_rect(origin, unit, hx + lx + look.0, hy + ly + look.1, 1., 1., pupil, window);
        }
    }
}

/// The desk, the piles on it and the researcher running along.
fn paint_leap(bounds: Bounds<Pixels>, leap: &play::Leap, window: &mut Window) {
    let cell = whole_cell(LEAP_CELL, window.scale_factor(), false);
    let origin = bounds.origin;
    let ground = play::LEAP_H - 3.;
    paint_rect(origin, cell, 0., ground, play::LEAP_W, 1., Theme::line_strong(), window);
    // Marks along the desk's edge, going by as it runs.
    let gone = leap.travelled % 18.;
    let mut x = -gone;
    while x < play::LEAP_W {
        if x >= 0. { paint_rect(origin, cell, x, ground + 1.5, 4., 0.5, Theme::line(), window) }
        x += 18.;
    }
    for pile in &leap.piles {
        let (left, width) = (pile.x.max(0.), (pile.x + pile.w).min(play::LEAP_W) - pile.x.max(0.));
        if width <= 0. { continue }
        let top = ground - pile.h;
        // Sheets: paper and its edge by turns, the one on top a little darker.
        let mut y = top;
        let mut sheet = 0;
        while y < ground {
            let color = if sheet == 0 { Theme::text_tertiary() } else if sheet % 2 == 1 { Theme::bg_body() } else { Theme::line_strong() };
            paint_rect(origin, cell, left, y, width, 1., color, window);
            y += 1.;
            sheet += 1;
        }
    }
    let face = whole_cell(LEAP_CELL, window.scale_factor(), false);
    let look = match leap.state {
        State::Over => Look::Down,
        _ if !leap.grounded() => Look::Air,
        State::Ready => Look::Run(true),
        State::On => Look::Run(leap.stride()),
    };
    let top = ground - play::RUNNER_H - leap.lift.round();
    let at = point(origin.x + px(play::RUNNER_X * face), origin.y + px(top * face));
    paint_face(at, face, look, window);
}

fn paint_picture(bounds: Bounds<Pixels>, picture: usize, color: Hsla, window: &mut Window) {
    let cell = whole_cell(PICTURE_CELL, window.scale_factor(), false);
    for (y, row) in PICTURES[picture].iter().enumerate() {
        for (x, glyph) in row.iter().enumerate() {
            if *glyph == b'#' { paint_rect(bounds.origin, cell, x as f32, y as f32, 1., 1., color, window) }
        }
    }
}

/// The back of a card: two lenses, as the researcher wears them, on the library's colour.
fn paint_back(bounds: Bounds<Pixels>, window: &mut Window) {
    let cell = whole_cell(PICTURE_CELL, window.scale_factor(), false);
    let lens = Theme::on_accent().opacity(0.85);
    for left in [0., 4.] {
        paint_rect(bounds.origin, cell, left, 2., 3., 3., lens, window);
        paint_rect(bounds.origin, cell, left + 1., 3., 1., 1., Theme::accent(), window);
    }
}
