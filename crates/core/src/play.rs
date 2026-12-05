//! Small games the researcher on a conversation's box offers when it is double-clicked (`src/play.rs` draws them).
//!
//! Three, each a few hundred bytes of rules and no picture of its own: they are drawn in the researcher's cells, so they
//! add nothing to the package but their code. `Trail` gathers papers into a growing trail, `Leap` jumps over piles of
//! paper coming along a desk, `Pairs` turns cards two at a time to find the eight pairs. A game is a state the window
//! steps (`Trail::step` and `Leap::step` on a timer) and tells what was pressed; nothing here knows of time or keys.

use std::collections::VecDeque;

/// A small generator of numbers, so a game can be replayed from its seed in a test.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// xorshift64*.
    pub fn number(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number from 0 to `n - 1`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.number() % n.max(1) as u64) as usize
    }

    /// A number between `from` and `to`.
    pub fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.number() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Trail,
    Leap,
    Pairs,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Trail, Kind::Leap, Kind::Pairs];

    /// The key its best is kept under (`Settings::play_best`).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Trail => "trail",
            Kind::Leap => "leap",
            Kind::Pairs => "pairs",
        }
    }

    /// Pairs counts the turns it took: fewer is better. The other two count what was done.
    pub fn fewer_is_better(self) -> bool {
        self == Kind::Pairs
    }

    /// Whether `score` beats `best`, a game over.
    pub fn beats(self, score: u32, best: Option<u32>) -> bool {
        match best {
            None => self.fewer_is_better() || score > 0,
            Some(best) if self.fewer_is_better() => score < best,
            Some(best) => score > best,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Laid out, waiting for the first key.
    Ready,
    On,
    /// Lost, or (Pairs, a full trail) won.
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    fn step(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }

    fn back(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }
}

// ---- Trail: papers gathered into a trail that grows by each

pub const TRAIL_W: i32 = 22;
pub const TRAIL_H: i32 = 14;

#[derive(Clone, Debug)]
pub struct Trail {
    /// Its cells, the head first.
    pub body: VecDeque<(i32, i32)>,
    heading: Dir,
    /// Turns pressed and not yet taken, at most two: two keys within one step both count.
    turns: VecDeque<Dir>,
    pub paper: (i32, i32),
    pub score: u32,
    pub state: State,
    rng: Rng,
}

impl Trail {
    pub fn new(seed: u64) -> Trail {
        let y = TRAIL_H / 2;
        let mut trail = Trail { body: VecDeque::from([(5, y), (4, y), (3, y)]), heading: Dir::Right, turns: VecDeque::new(), paper: (0, 0), score: 0, state: State::Ready, rng: Rng::new(seed) };
        trail.lay_paper();
        trail
    }

    pub fn heading(&self) -> Dir {
        self.turns.front().copied().unwrap_or(self.heading)
    }

    /// A key: the way to go from the next step. Straight back into itself is no way; the first key starts the game.
    pub fn turn(&mut self, dir: Dir) {
        if self.state == State::Over { return }
        let last = self.turns.back().copied().unwrap_or(self.heading);
        if self.state == State::Ready { self.state = State::On }
        if dir == last || dir == last.back() || self.turns.len() >= 2 { return }
        self.turns.push_back(dir);
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        if let Some(dir) = self.turns.pop_front() { self.heading = dir }
        let (x, y) = self.body[0];
        let (dx, dy) = self.heading.step();
        let next = (x + dx, y + dy);
        let eats = next == self.paper;
        // The tail moves out of the way in the same step, unless it grows.
        let body = if eats { self.body.len() } else { self.body.len() - 1 };
        if !(0..TRAIL_W).contains(&next.0) || !(0..TRAIL_H).contains(&next.1) || self.body.iter().take(body).any(|&cell| cell == next) {
            self.state = State::Over;
            return;
        }
        self.body.push_front(next);
        if eats {
            self.score += 1;
            self.lay_paper();
        } else {
            self.body.pop_back();
        }
    }

    /// A paper somewhere free; with none left the board is full, which ends the game.
    fn lay_paper(&mut self) {
        let free: Vec<(i32, i32)> = (0..TRAIL_H).flat_map(|y| (0..TRAIL_W).map(move |x| (x, y))).filter(|cell| !self.body.contains(cell)).collect();
        if free.is_empty() { self.state = State::Over; return }
        self.paper = free[self.rng.below(free.len())];
    }

    /// How long a step lasts: quicker with every paper, down to a floor.
    pub fn interval_ms(&self) -> u64 {
        150u64.saturating_sub(self.score as u64 * 4).max(70)
    }
}

// ---- Leap: piles of paper coming along the desk, jumped over

pub const LEAP_W: f32 = 144.;
pub const LEAP_H: f32 = 40.;
/// Where the runner stands, and its size: the face of `mascot.rs`, twelve cells by nine.
pub const RUNNER_X: f32 = 12.;
pub const RUNNER_W: f32 = 12.;
pub const RUNNER_H: f32 = 9.;
pub const LEAP_TICK_MS: u64 = 33;
const JUMP: f32 = 3.6;
const GRAVITY: f32 = 0.3;
const START_SPEED: f32 = 2.2;
const SPEED_UP: f32 = 0.0012;
const TOP_SPEED: f32 = 4.2;
/// Ticks in the air from a jump, a little more: the least gap is what it runs in them.
const AIR: f32 = 2. * JUMP / GRAVITY + 6.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pile {
    pub x: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct Leap {
    /// How high the runner's feet are over the desk, in cells.
    pub lift: f32,
    rise: f32,
    pub piles: Vec<Pile>,
    speed: f32,
    /// Until the next pile comes in at the right edge.
    until: f32,
    pub ticks: u32,
    /// How far the desk has gone by, in cells: the marks on it move by this.
    pub travelled: f32,
    pub score: u32,
    pub state: State,
    rng: Rng,
}

impl Leap {
    pub fn new(seed: u64) -> Leap {
        Leap { lift: 0., rise: 0., piles: vec![], speed: START_SPEED, until: 30., ticks: 0, travelled: 0., score: 0, state: State::Ready, rng: Rng::new(seed) }
    }

    pub fn grounded(&self) -> bool {
        self.lift <= 0. && self.rise <= 0.
    }

    /// A key or a click: up, if it is on the desk; the first starts the game.
    pub fn jump(&mut self) {
        if self.state == State::Over { return }
        self.state = State::On;
        if self.grounded() { self.rise = JUMP }
    }

    pub fn step(&mut self) {
        if self.state != State::On { return }
        self.ticks += 1;
        self.speed = (START_SPEED + self.ticks as f32 * SPEED_UP).min(TOP_SPEED);
        self.lift += self.rise;
        self.rise -= GRAVITY;
        if self.lift <= 0. {
            self.lift = 0.;
            self.rise = 0.;
        }
        let speed = self.speed;
        self.travelled += speed;
        for pile in &mut self.piles {
            let was = pile.x + pile.w;
            pile.x -= speed;
            if was >= RUNNER_X && pile.x + pile.w < RUNNER_X { self.score += 1 }
        }
        self.piles.retain(|pile| pile.x + pile.w > 0.);
        self.until -= speed;
        if self.until <= 0. {
            let pile = Pile { x: LEAP_W, w: self.rng.below(5) as f32 + 5., h: self.rng.below(9) as f32 + 6. };
            self.piles.push(pile);
            self.until = pile.w + speed * AIR + self.rng.between(0., 80.);
        }
        // A cell of grace on either side: a corner brushed is no fall.
        let (left, right) = (RUNNER_X + 1.5, RUNNER_X + RUNNER_W - 1.5);
        if self.piles.iter().any(|pile| pile.x < right && left < pile.x + pile.w && self.lift < pile.h - 0.5) { self.state = State::Over }
    }

    /// Which foot is down as it runs.
    pub fn stride(&self) -> bool {
        (self.ticks / 3).is_multiple_of(2)
    }
}

// ---- Pairs: sixteen cards, eight pictures twice

pub const PAIR_COLUMNS: usize = 4;
pub const CARDS: usize = 16;

#[derive(Clone, Debug)]
pub struct Pairs {
    /// The picture of each card, 0 to 7.
    pub cards: [u8; CARDS],
    pub matched: [bool; CARDS],
    /// The cards face up and not yet matched: one, or two that are not a pair until the next card is turned.
    pub up: Vec<usize>,
    pub turns: u32,
    /// The card the arrow keys are on.
    pub cursor: usize,
    pub state: State,
}

impl Pairs {
    pub fn new(seed: u64) -> Pairs {
        let mut rng = Rng::new(seed);
        let mut cards: [u8; CARDS] = std::array::from_fn(|i| (i / 2) as u8);
        for i in (1..CARDS).rev() { cards.swap(i, rng.below(i + 1)) }
        Pairs { cards, matched: [false; CARDS], up: vec![], turns: 0, cursor: 0, state: State::Ready }
    }

    pub fn shown(&self, card: usize) -> bool {
        self.matched[card] || self.up.contains(&card)
    }

    /// Two face up that are no pair, to be turned back.
    pub fn missed(&self) -> bool {
        self.up.len() == 2
    }

    /// Turn a card. A pair stays up; two that are not turn back when the next card is turned, or `settle` is called.
    pub fn flip(&mut self, card: usize) {
        if self.state == State::Over || card >= CARDS || self.shown(card) { return }
        self.state = State::On;
        self.cursor = card;
        if self.missed() { self.up.clear() }
        self.up.push(card);
        if let [a, b] = self.up[..] {
            self.turns += 1;
            if self.cards[a] == self.cards[b] {
                self.matched[a] = true;
                self.matched[b] = true;
                self.up.clear();
                if self.matched.iter().all(|&m| m) { self.state = State::Over }
            }
        }
    }

    pub fn settle(&mut self) {
        if self.missed() { self.up.clear() }
    }

    pub fn move_cursor(&mut self, dir: Dir) {
        let (dx, dy) = dir.step();
        let (x, y) = ((self.cursor % PAIR_COLUMNS) as i32 + dx, (self.cursor / PAIR_COLUMNS) as i32 + dy);
        let rows = (CARDS / PAIR_COLUMNS) as i32;
        let (x, y) = (x.rem_euclid(PAIR_COLUMNS as i32), y.rem_euclid(rows));
        self.cursor = (y * PAIR_COLUMNS as i32 + x) as usize;
    }
}

/// One of the three, being played.
#[derive(Clone, Debug)]
pub enum Game {
    Trail(Trail),
    Leap(Leap),
    Pairs(Pairs),
}

impl Game {
    pub fn new(kind: Kind, seed: u64) -> Game {
        match kind {
            Kind::Trail => Game::Trail(Trail::new(seed)),
            Kind::Leap => Game::Leap(Leap::new(seed)),
            Kind::Pairs => Game::Pairs(Pairs::new(seed)),
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Game::Trail(_) => Kind::Trail,
            Game::Leap(_) => Kind::Leap,
            Game::Pairs(_) => Kind::Pairs,
        }
    }

    pub fn state(&self) -> State {
        match self {
            Game::Trail(game) => game.state,
            Game::Leap(game) => game.state,
            Game::Pairs(game) => game.state,
        }
    }

    /// What it counts: papers gathered, piles cleared, turns taken.
    pub fn score(&self) -> u32 {
        match self {
            Game::Trail(game) => game.score,
            Game::Leap(game) => game.score,
            Game::Pairs(game) => game.turns,
        }
    }

    /// How long until the next step, for the two that move by themselves while on.
    pub fn interval_ms(&self) -> Option<u64> {
        match self {
            Game::Trail(game) => Some(game.interval_ms()),
            Game::Leap(_) => Some(LEAP_TICK_MS),
            Game::Pairs(_) => None,
        }
    }

    pub fn step(&mut self) {
        match self {
            Game::Trail(game) => game.step(),
            Game::Leap(game) => game.step(),
            Game::Pairs(_) => {}
        }
    }
}

/// Another game than `not`, by `seed`; any of them with none.
pub fn pick(seed: u64, not: Option<Kind>) -> Kind {
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|kind| Some(*kind) != not).collect();
    kinds[Rng::new(seed).below(kinds.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_grows_by_a_paper_and_ends_at_a_wall() {
        let mut trail = Trail::new(7);
        trail.step();
        assert_eq!(trail.body[0], (5, TRAIL_H / 2), "it waits for the first key");
        // A paper right ahead of it.
        trail.paper = (6, TRAIL_H / 2);
        trail.turn(Dir::Left);
        assert_eq!(trail.state, State::On);
        trail.step();
        assert_eq!((trail.score, trail.body.len(), trail.body[0]), (1, 4, (6, TRAIL_H / 2)), "straight back is no way, and the paper made it longer");
        assert!(!trail.body.contains(&trail.paper));
        trail.paper = (0, 0);
        for _ in 0..TRAIL_W { trail.step() }
        assert_eq!(trail.state, State::Over);
        assert_eq!(trail.body[0].0, TRAIL_W - 1);
    }

    #[test]
    fn two_turns_in_one_step_both_count_and_it_runs_into_itself() {
        let mut trail = Trail::new(1);
        trail.paper = (0, 0);
        trail.body = VecDeque::from([(5, 5), (4, 5), (3, 5), (2, 5), (1, 5)]);
        trail.turn(Dir::Down);
        trail.turn(Dir::Left);
        trail.step();
        trail.step();
        assert_eq!(trail.body[0], (4, 6));
        trail.turn(Dir::Up);
        trail.step();
        assert_eq!(trail.state, State::Over, "up from (4, 6) is its own body");
        // Following its own tail is no collision: the tail moves on in the same step.
        let mut round = Trail::new(1);
        round.paper = (20, 0);
        round.body = VecDeque::from([(5, 5), (5, 6), (6, 6), (6, 5)]);
        round.heading = Dir::Right;
        round.state = State::On;
        round.step();
        assert_eq!((round.state, round.body[0]), (State::On, (6, 5)));
    }

    #[test]
    fn a_leap_clears_every_pile_and_standing_still_does_not() {
        let mut leap = Leap::new(3);
        leap.step();
        assert_eq!(leap.ticks, 0, "it waits for the first jump");
        leap.jump();
        let mut highest: f32 = 0.;
        // Jump whenever a pile is close and the runner is down: every pile is cleared.
        for _ in 0..3000 {
            if leap.grounded() && leap.piles.iter().any(|pile| pile.x > RUNNER_X && pile.x - (RUNNER_X + RUNNER_W) < 6. * leap.speed) { leap.jump() }
            leap.step();
            highest = highest.max(leap.lift);
            assert_ne!(leap.state, State::Over, "fell at tick {} with {:?}", leap.ticks, leap.piles);
        }
        assert!(leap.score > 20, "{}", leap.score);
        assert!(highest < LEAP_H - RUNNER_H, "the runner stays on the board: {highest}");
        let mut still = Leap::new(3);
        still.jump();
        while still.state == State::On && still.ticks < 2000 { still.step() }
        assert_eq!(still.state, State::Over);
    }

    #[test]
    fn piles_come_far_enough_apart_to_land_between() {
        let mut leap = Leap::new(11);
        leap.jump();
        for _ in 0..4000 {
            leap.lift = 0.;
            leap.rise = 0.;
            leap.state = State::On;
            leap.step();
            for pair in leap.piles.windows(2) { assert!(pair[1].x - (pair[0].x + pair[0].w) >= leap.speed * (AIR - 1.), "{pair:?}") }
        }
    }

    #[test]
    fn pairs_stay_up_and_misses_turn_back() {
        let mut pairs = Pairs::new(5);
        let mut counts = [0; 8];
        pairs.cards.iter().for_each(|&card| counts[card as usize] += 1);
        assert_eq!(counts, [2; 8]);
        let first = pairs.cards[0];
        let twin = (1..CARDS).find(|&i| pairs.cards[i] == first).unwrap();
        let other = (1..CARDS).find(|&i| pairs.cards[i] != first).unwrap();
        pairs.flip(0);
        pairs.flip(other);
        assert!(pairs.missed() && pairs.shown(other));
        pairs.flip(0);
        assert!(pairs.missed(), "a card face up is no turn");
        // The next card turns the two back.
        pairs.flip(twin);
        assert_eq!((pairs.up.clone(), pairs.turns), (vec![twin], 1));
        pairs.flip(0);
        assert!(pairs.matched[0] && pairs.matched[twin] && pairs.up.is_empty());
        assert_eq!(pairs.turns, 2);
        for card in 0..CARDS {
            if pairs.matched[card] { continue }
            let twin = (0..CARDS).find(|&i| i != card && pairs.cards[i] == pairs.cards[card]).unwrap();
            pairs.flip(card);
            pairs.flip(twin);
        }
        assert_eq!((pairs.state, pairs.turns), (State::Over, 9), "the miss and the seven other pairs");
        pairs.cursor = 0;
        pairs.move_cursor(Dir::Left);
        pairs.move_cursor(Dir::Up);
        assert_eq!(pairs.cursor, CARDS - 1);
    }

    #[test]
    fn a_best_is_more_or_fewer_by_the_game() {
        assert!(Kind::Trail.beats(3, Some(2)) && !Kind::Trail.beats(2, Some(2)) && !Kind::Trail.beats(0, None));
        assert!(Kind::Pairs.beats(9, Some(12)) && !Kind::Pairs.beats(12, Some(9)) && Kind::Pairs.beats(20, None));
        for seed in 0..50 { assert_ne!(pick(seed, Some(Kind::Leap)), Kind::Leap) }
        assert!(Kind::ALL.iter().all(|kind| (0..50).any(|seed| pick(seed, None) == *kind)));
    }
}
