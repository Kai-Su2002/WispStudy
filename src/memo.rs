//! What a frame makes of a text, kept for the next frame. A frame builds the window anew from the state; what it
//! reads out of a manuscript, a version or an answer (a section's blocks, a paragraph's Markdown, the words an
//! assistant changed) is the same as the frame before as long as those words are, so it is taken from here instead
//! of being worked out again (`docs/dev/app.md`, "What a frame keeps").
//!
//! An entry is found by what it was made of (`key`: a hash of every input), so no change anywhere has to say that it
//! changed something: changed words are another key, and an entry is made for them. What no frame asked for since the
//! cache last filled up goes (`Memo`: two generations, the older one dropped when the newer is full).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
#[cfg(debug_assertions)]
use std::rc::Rc;
use std::hash::{Hash, Hasher};

/// A number standing for `value`: the key of what is made of it.
pub fn key(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// What was made, by the key of what it was made of. `get` takes an entry from the older generation into the newer
/// one; once the newer one holds `cap` (entries, or what `get_weighed` says they weigh) it becomes the older, and the
/// older one is dropped: what is asked for in every frame stays, what was last asked for two fillings ago goes.
pub struct Memo<V> {
    /// How often it was asked, and how often it made what was asked: the `memos` debug step reads them.
    #[cfg(debug_assertions)]
    tally: Rc<Cell<(usize, usize)>>,
    cap: usize,
    now: RefCell<HashMap<u64, V>>,
    /// What the entries of `now` weigh together.
    weight: Cell<usize>,
    last: RefCell<HashMap<u64, V>>,
}

impl<V: Clone> Memo<V> {
    #[cfg(test)]
    pub fn new(cap: usize) -> Memo<V> {
        Self::named("", cap)
    }

    /// A memo the `memos` debug step names (debug builds).
    #[cfg_attr(not(debug_assertions), allow(unused_variables))]
    pub fn named(name: &'static str, cap: usize) -> Memo<V> {
        #[cfg(debug_assertions)]
        let tally = { let tally = Rc::new(Cell::new((0, 0))); TALLIES.with(|all| all.borrow_mut().push((name, tally.clone()))); tally };
        Memo {
            #[cfg(debug_assertions)]
            tally,
            cap: cap.max(1),
            now: RefCell::default(),
            weight: Default::default(),
            last: RefCell::default(),
        }
    }

    /// What was made for `key`, or `make` run now and kept. `make` may ask this memo for something else.
    pub fn get(&self, key: u64, make: impl FnOnce() -> V) -> V {
        self.get_weighed(key, 1, make)
    }

    /// `get` for an entry that weighs `weight` of the memo's `cap` (a text's length): a memo of what is made of long
    /// texts is bounded by how much text, not by how many.
    pub fn get_weighed(&self, key: u64, weight: usize, make: impl FnOnce() -> V) -> V {
        #[cfg(debug_assertions)]
        self.tally.set((self.tally.get().0 + 1, self.tally.get().1));
        if let Some(value) = self.now.borrow().get(&key) { return value.clone() }
        let older = self.last.borrow_mut().remove(&key);
        let value = match older {
            Some(value) => value,
            None => {
                #[cfg(debug_assertions)]
                self.tally.set((self.tally.get().0, self.tally.get().1 + 1));
                make()
            }
        };
        let mut now = self.now.borrow_mut();
        if self.weight.get() >= self.cap {
            *self.last.borrow_mut() = std::mem::take(&mut *now);
            self.weight.set(0);
        }
        self.weight.set(self.weight.get() + weight.max(1));
        now.insert(key, value.clone());
        value
    }

    /// How many entries are kept, in both generations.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.now.borrow().len() + self.last.borrow().len()
    }
}

/// A section's Markdown as the preview reads it (`manuscript::section_markdown`), kept for the next frame.
pub fn section_markdown(text: &str, depth: u8) -> String {
    crate::memo!(SECTION_MARKDOWN: std::rc::Rc<String>, 1 << 21);
    SECTION_MARKDOWN.with(|memo| memo.get_weighed(key((text, depth)), text.len(), || std::rc::Rc::new(wisp_core::manuscript::section_markdown(text, depth)))).to_string()
}

/// A section's blocks as its translation pairs them (`bilingual::blocks`), kept for the next frame.
pub fn blocks(body: &str) -> std::rc::Rc<Vec<wisp_core::bilingual::Block>> {
    crate::memo!(BLOCKS: std::rc::Rc<Vec<wisp_core::bilingual::Block>>, 1 << 21);
    BLOCKS.with(|memo| memo.get_weighed(key(body), body.len(), || std::rc::Rc::new(wisp_core::bilingual::blocks(body))))
}

/// The lines of a section that put a picture in (`manuscript::picture_lines`), kept for the next frame.
pub fn picture_lines(body: &str) -> std::rc::Rc<Vec<wisp_core::manuscript::PictureLine>> {
    crate::memo!(PICTURE_LINES: std::rc::Rc<Vec<wisp_core::manuscript::PictureLine>>, 1 << 21);
    PICTURE_LINES.with(|memo| memo.get_weighed(key(body), body.len(), || std::rc::Rc::new(wisp_core::manuscript::picture_lines(body))))
}

#[cfg(debug_assertions)]
thread_local! {
    /// Every named memo's tally of asks and makes.
    static TALLIES: RefCell<Vec<(&'static str, Rc<Cell<(usize, usize)>>)>> = RefCell::default();
}

/// Each memo's asks and makes since the last call (the `memos` debug step): a memo that makes nearly all it is asked
/// for in frames that changed nothing is not keeping what it should.
#[cfg(debug_assertions)]
pub fn tallied() -> Vec<(&'static str, usize, usize)> {
    TALLIES.with(|all| all.borrow().iter().map(|(name, tally)| { let (asked, made) = tally.replace((0, 0)); (*name, asked, made) }).collect())
}

/// `memo!(NAME: Type, cap)` declares a memo of the thread that draws the window, for a function of its inputs.
#[macro_export]
macro_rules! memo {
    ($name:ident: $ty:ty, $cap:expr) => {
        thread_local! { static $name: $crate::memo::Memo<$ty> = $crate::memo::Memo::named(stringify!($name), $cap); }
    };
}

#[cfg(test)]
mod tests {
    use super::{Memo, key};
    use std::cell::Cell;

    #[test]
    fn what_was_made_is_made_once_for_the_same_input() {
        let memo: Memo<String> = Memo::new(8);
        let made = Cell::new(0);
        let make = |text: &str| memo.get(key(text), || { made.set(made.get() + 1); text.to_uppercase() });
        assert_eq!(make("roots"), "ROOTS");
        assert_eq!(make("roots"), "ROOTS");
        assert_eq!(made.get(), 1);
        // Changed words are another key: made anew, with nobody telling the memo.
        assert_eq!(make("shoots"), "SHOOTS");
        assert_eq!(made.get(), 2);
    }

    #[test]
    fn what_is_asked_for_stays_and_the_rest_goes() {
        let memo: Memo<usize> = Memo::new(2);
        let made = Cell::new(0);
        let get = |n: usize| memo.get(n as u64, || { made.set(made.get() + 1); n });
        // A frame that asks for 0 and 1 again and again, then for 2 and 3 a while: 0 and 1 go, made again when asked.
        for _ in 0..3 { get(0); get(1); }
        assert_eq!(made.get(), 2);
        for _ in 0..3 { get(2); get(3); }
        assert_eq!(made.get(), 4);
        assert!(memo.len() <= 4);
        get(4);
        get(0);
        assert_eq!(made.get(), 6);
        // Asked for in every frame, an entry never goes however small the memo.
        for n in 10..40 { get(5); get(n); }
        let before = made.get();
        get(5);
        assert_eq!(made.get(), before);
    }

    #[test]
    fn a_memo_of_long_texts_is_bounded_by_how_much_text() {
        // An answer streamed piece by piece: each piece a longer text, a new entry. What the frame keeps asking for
        // (a manuscript's paragraph) stays, and the pieces before go as the memo fills by their length.
        let memo: Memo<usize> = Memo::new(1000);
        let made = Cell::new(0);
        let get = |text: &str| memo.get_weighed(key(text), text.len(), || { made.set(made.get() + 1); text.len() });
        let mut answer = String::new();
        for _ in 0..400 {
            answer.push_str("a word ");
            get("a paragraph of the manuscript");
            get(&answer);
        }
        assert_eq!(made.get(), 401);
        assert!(memo.len() < 60, "{}", memo.len());
    }

    #[test]
    fn making_may_ask_the_same_memo() {
        let memo: Memo<usize> = Memo::new(4);
        let outer = memo.get(1, || memo.get(2, || 2) + 1);
        assert_eq!(outer, 3);
        assert_eq!(memo.get(2, || 0), 2);
    }
}
