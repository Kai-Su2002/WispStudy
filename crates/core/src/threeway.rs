//! A section's text changed in the library while the editor held another: the two put together, block by block.
//!
//! The window saves the section being written with every key (`Store::save_typed`), and a round of 共享文件夹 or of
//! the group's server puts another's changes into the same section on a connection of its own meanwhile
//! (`share::replay`). Saving the editor's text as it stands would put back the words those changes replaced and
//! take away the blocks they added, and the records would say this person did it, to everyone at the next round.
//! So three texts are put together (`merge`): what the editor last had in common with the library (the base), the
//! editor's text (this side's) and the library's (the other side's). A block only one side changed is that side's; a
//! block both changed takes both changes when they stand apart in it and the library's words where they meet: the
//! other's words are never undone unseen, while a key of one's own lost there is lost in front of one's eyes. A
//! block both changed before the round is no such block: the round left this side's words in the library and the
//! other's in 批注 (`roundtrip::BOTH`), so the library agrees with the base there and the block is this side's.
//!
//! `edits` and `moved` are what the editor is given instead of a new text, so the caret, the selection and Undo stay
//! with their words.

use crate::changes::{self, Step};
use crate::store::Store;
use anyhow::{Result, bail};
use rusqlite::OptionalExtension;
use std::ops::Range;

/// A text cut into the pieces of its blocks (`changes::pieces`), which put end to end are the text; a text with no
/// block (spaces and line breaks) is one piece.
fn cut(text: &str) -> Vec<&str> {
    let pieces: Vec<&str> = changes::pieces(text).into_iter().map(|range| &text[range]).collect();
    if pieces.is_empty() && !text.is_empty() { vec![text] } else { pieces }
}

/// What became of a block of the base on one side: the same words at that side's block, other words there, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Kept(usize),
    Changed(usize),
    Gone,
}

/// One side measured against the base: each base block's fate, and the blocks that side added in each gap (the
/// first gap is before the first block, gap `i + 1` after block `i`).
struct Side {
    fate: Vec<Fate>,
    added: Vec<Vec<usize>>,
}

fn side(base: &[&str], other: &[&str]) -> Side {
    let mut fate = vec![Fate::Gone; base.len()];
    let mut added = vec![vec![]; base.len() + 1];
    // `diff` gives the steps in the order of the other text: the next of its blocks, and the gap last passed.
    let (mut next, mut gap) = (0, 0);
    for step in changes::diff(base, other) {
        match step {
            Step::Keep(i) => (fate[i], next, gap) = (Fate::Kept(next), next + 1, i + 1),
            Step::Edit(i, j) => (fate[i], next, gap) = (Fate::Changed(j), j + 1, i + 1),
            Step::Add(j) => { added[gap].push(j); next = j + 1 }
            Step::Remove(i) => gap = i + 1,
        }
    }
    Side { fate, added }
}

/// A piece's spaces before and after its words, around other words.
fn dressed(piece: &str, words: &str) -> String {
    let start = piece.len() - piece.trim_start().len();
    let end = piece.trim_end().len().max(start);
    format!("{}{words}{}", &piece[..start], &piece[end..])
}

/// Where two texts differ: the bytes of each from the first letter that differs to the last.
fn differ(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let start = a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map_or(a.len().min(b.len()), |((at, _), _)| at);
    let tail: usize = a[start..].chars().rev().zip(b[start..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    (start..a.len() - tail, start..b.len() - tail)
}

/// A block both sides changed: both changes when they stand apart in it (each side's one stretch from its first
/// changed letter to its last), none when they meet.
fn both(base: &str, mine: &str, theirs: &str) -> Option<String> {
    let ((my, my_words), (their, their_words)) = (differ(base, mine), differ(base, theirs));
    let (mine, theirs) = ((my, &mine[my_words]), (their, &theirs[their_words]));
    let (first, second) = if mine.0.end <= theirs.0.start { (mine, theirs) } else if theirs.0.end <= mine.0.start { (theirs, mine) } else { return None };
    Some(format!("{}{}{}{}{}", &base[..first.0.start], first.1, &base[first.0.end..second.0.start], second.1, &base[second.0.end..]))
}

/// The editor's text (`mine`) and the library's (`theirs`), each changed from `base`, put together. Blocks are told
/// apart by their words (`changes::key`); the spaces around a block are as the editor has them. A block one side took
/// away and the other changed stays, as it was changed, as a round keeps it (`share::replay`). Blocks added in the same
/// gap stand the library's first, as a round puts another's in right after the block before; one both added is there once.
pub fn merge(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base || mine == theirs { return mine.to_string() }
    if mine == base { return theirs.to_string() }
    let (b, m, t) = (cut(base), cut(mine), cut(theirs));
    let (ours, other) = (side(&b, &m), side(&b, &t));
    let key = changes::key;
    let mut out: Vec<String> = vec![];
    for gap in 0..=b.len() {
        if gap > 0 {
            let i = gap - 1;
            match (ours.fate[i], other.fate[i]) {
                (Fate::Kept(j) | Fate::Changed(j), Fate::Kept(_)) | (Fate::Changed(j), Fate::Gone) => out.push(m[j].to_string()),
                (Fate::Kept(j), Fate::Changed(k)) => out.push(dressed(m[j], key(t[k]))),
                (Fate::Changed(j), Fate::Changed(k)) if key(m[j]) == key(t[k]) => out.push(m[j].to_string()),
                (Fate::Changed(j), Fate::Changed(k)) => out.push(dressed(m[j], &both(key(b[i]), key(m[j]), key(t[k])).unwrap_or_else(|| key(t[k]).to_string()))),
                (Fate::Gone, Fate::Changed(k)) => out.push(t[k].to_string()),
                (Fate::Kept(_) | Fate::Gone, Fate::Gone) | (Fate::Gone, Fate::Kept(_)) => {}
            }
        }
        let theirs_added: Vec<&str> = other.added[gap].iter().map(|&k| t[k]).collect();
        out.extend(theirs_added.iter().map(|piece| piece.to_string()));
        out.extend(ours.added[gap].iter().map(|&j| m[j]).filter(|piece| !theirs_added.iter().any(|added| key(added) == key(piece))).map(str::to_string));
    }
    changes::joined(&out)
}

/// The replacements that make `new` of `old`, in the order of the text: one for each block that changed, came or
/// went, cut down to the letters that differ (bytes of `old`, and the bytes of `new` that stand there instead). Two
/// changed blocks next to each other are two, so a place between them stays where it is.
pub fn edits(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    if old == new { return vec![] }
    let (a, b) = (cut(old), cut(new));
    let (mut out, mut at, mut next) = (vec![], (0, 0), 0);
    for step in changes::diff(&a, &b) {
        let (from, to) = match step {
            Step::Keep(i) => (Some(i), Some(next)),
            Step::Edit(i, j) => (Some(i), Some(j)),
            Step::Add(j) => (None, Some(j)),
            Step::Remove(i) => (Some(i), None),
        };
        if let Some(j) = to { next = j + 1 }
        let was = from.map_or(at.0..at.0, |i| at.0..at.0 + a[i].len());
        let now = to.map_or(at.1..at.1, |j| at.1..at.1 + b[j].len());
        at = (was.end, now.end);
        let (x, y) = differ(&old[was.clone()], &new[now.clone()]);
        if !x.is_empty() || !y.is_empty() { out.push((was.start + x.start..was.start + x.end, now.start + y.start..now.start + y.end)) }
    }
    out
}

/// Where byte `at` of the old text stands in the new one (`edits`): it keeps its words; at the start of a
/// replacement it stays before what came, inside one it goes after it.
pub fn moved(at: usize, edits: &[(Range<usize>, Range<usize>)]) -> usize {
    let mut by = 0isize;
    for (old, new) in edits {
        if at <= old.start { break }
        if at < old.end { return new.end }
        by = new.end as isize - old.end as isize;
    }
    (at as isize + by).max(0) as usize
}

/// What `Store::save_typed` kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// What the section says now.
    pub text: String,
    /// What the library said instead of the base when it was saved: another's change had come into the section
    /// since the editor last agreed with it, and is in `text` too.
    pub came: Option<String>,
}

impl Store {
    /// Save what the editor holds of a section, `base` being what it last had in common with the library (the text
    /// it was given or last saved). Another's change that came into the section since is put together with it in
    /// the same write (`merge`), so it is neither undone nor recorded as this person's. A library that already says
    /// what the editor says is left as it is: the window wrote it there itself.
    pub fn save_typed(&mut self, section: &str, base: &str, text: &str) -> Result<Typed> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let done = self.save_typed_in(section, base, text);
        let ended = self.db.execute_batch(if done.is_ok() { "COMMIT" } else { "ROLLBACK" });
        if ended.is_err() { let _ = self.db.execute_batch("ROLLBACK"); }
        ended?;
        done
    }

    fn save_typed_in(&mut self, section: &str, base: &str, text: &str) -> Result<Typed> {
        let Some(stored) = self.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get::<_, String>(0)).optional()? else { bail!("没有这一节：{section}") };
        let (text, came) = if stored == base || stored == text { (text.to_string(), None) } else { (merge(base, text, &stored), Some(stored.clone())) };
        if text != stored { self.save_section_body(section, &text)? }
        Ok(Typed { text, came })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{ADD, Me, SET};
    use crate::model::{Paper, new_id};
    use std::path::{Path, PathBuf};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-threeway-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn person(dir: &Path, member: &str, name: &str) -> Store {
        let mut store = Store::open(dir).unwrap();
        store.act_as(&Me { member: member.into(), name: name.into(), color: changes::color_for(member).into(), device: format!("D-{member}") }).unwrap();
        store.set_agent("").unwrap();
        store
    }

    fn body(store: &Store, section: &str) -> String {
        store.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).unwrap()
    }

    const WAS: &str = "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.";

    /// Ann's library with a paper and a manuscript of three paragraphs, shared; Ben's joining it. Ann's manuscript, its first section.
    fn shared() -> (Store, Store, String, String, String) {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let paper = ann.add_paper(Paper { title: "Hydrotropism in roots".into(), doi: "10.1105/tpc.21.00001".into(), ..Default::default() }).unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, WAS).unwrap();
        let place = folder("shared");
        ann.share_to(&place, "根").unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        assert_eq!(body(&ben, &intro), WAS);
        (ann, ben, manuscript.id, intro, paper.id)
    }

    #[test]
    fn a_key_typed_while_another_change_came_in_keeps_both() {
        let (mut ann, mut ben, manuscript, intro, _) = shared();
        // Ben changes the third paragraph and adds a fourth; his round brings them into Ann's library, off her window's thread.
        let bens = "Roots sense water.\n\nDrought changes branching.\n\nThe question is settled, says Ben.\n\nBen adds a paragraph.";
        ben.save_section_body(&intro, bens).unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(body(&ann, &intro), bens);
        // Ann's editor still holds the text it was given, and she types in the first paragraph before it is read again.
        let typed = "Roots sense water and salt.\n\nDrought changes branching.\n\nThe question is open.";
        let kept = ann.save_typed(&intro, WAS, typed).unwrap();
        let both = "Roots sense water and salt.\n\nDrought changes branching.\n\nThe question is settled, says Ben.\n\nBen adds a paragraph.";
        assert_eq!((kept.text.as_str(), kept.came.as_deref()), (both, Some(bens)));
        assert_eq!(body(&ann, &intro), both);
        // What her records say she did since she wrote the three paragraphs is the first one: nothing of Ben's put
        // back or taken away. (Saved as the editor had it, they said she set his paragraph back and removed his new one.)
        let hers: Vec<(String, String, String)> = ann.manuscript_changes(&manuscript).unwrap().into_iter().filter(|change| change.member == "U-ann" && change.entity == changes::BLOCK && change.op != ADD)
            .map(|change| (change.op, changes::key(change.before.as_deref().unwrap_or_default()).to_string(), changes::key(change.after.as_deref().unwrap_or_default()).to_string())).collect();
        assert_eq!(hers, vec![(SET.to_string(), "Roots sense water.".to_string(), "Roots sense water and salt.".to_string())]);
        // The next round takes all three to Ben.
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &intro), both);
    }

    #[test]
    fn a_round_that_brought_nothing_for_the_section_leaves_the_editor_alone() {
        let (mut ann, mut ben, manuscript, intro, paper) = shared();
        // Ben tags the paper and writes in another section of the manuscript.
        let mut record = ben.get_paper(&paper).unwrap();
        record.tags = vec!["roots".into()];
        ben.save_paper(&mut record).unwrap();
        let methods = ben.manuscripts().unwrap().into_iter().find(|m| m.id == manuscript).unwrap().sections[1].id.clone();
        ben.save_section_body(&methods, "Ben's methods.").unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert!(synced.received > 0 && synced.theirs > 0, "{synced:?}");
        // The section Ann has on show says what her editor was given: nothing to take, nothing written.
        let kept = ann.save_typed(&intro, WAS, WAS).unwrap();
        assert_eq!(kept, Typed { text: WAS.into(), came: None });
        // Her own key goes in as typed.
        let typed = format!("{WAS} Still.");
        assert_eq!(ann.save_typed(&intro, WAS, &typed).unwrap(), Typed { text: typed.clone(), came: None });
        assert_eq!(body(&ann, &methods), "Ben's methods.");
    }

    #[test]
    fn what_the_window_wrote_itself_is_no_change_from_elsewhere() {
        let (mut ann, _, _, intro, _) = shared();
        // A tool of the window's wrote the section; the editor then took the same words.
        let tool = format!("{WAS}\n\nThe assistant adds this.");
        ann.save_section_body(&intro, &tool).unwrap();
        assert_eq!(ann.save_typed(&intro, WAS, &tool).unwrap(), Typed { text: tool, came: None });
        // A section another took away cannot be saved into.
        ann.db.execute("DELETE FROM manuscript_sections WHERE id = ?1", [&intro]).unwrap();
        assert!(ann.save_typed(&intro, WAS, "x").is_err());
    }

    #[test]
    fn blocks_one_side_changed_are_that_sides() {
        let base = "A one.\n\nB two.\n\nC three.";
        // This side changed the first, the other the third and added one at the end.
        assert_eq!(merge(base, "A one, changed.\n\nB two.\n\nC three.", "A one.\n\nB two.\n\nC three, theirs.\n\nD four."), "A one, changed.\n\nB two.\n\nC three, theirs.\n\nD four.");
        // Either side alone, or both the same.
        assert_eq!(merge(base, base, "A one.\n\nC three."), "A one.\n\nC three.");
        assert_eq!(merge(base, "B two.", base), "B two.");
        assert_eq!(merge(base, "X.", "X."), "X.");
        // A block one side took away and the other did not change goes; one the other changed stays, as changed.
        assert_eq!(merge(base, "A one.\n\nC three.", "A one.\n\nB two!\n\nC three."), "A one.\n\nB two!\n\nC three.");
        assert_eq!(merge(base, "A one.\n\nB two, mine.\n\nC three.", "A one.\n\nC three."), "A one.\n\nB two, mine.\n\nC three.");
        // Added in the same gap: the library's first, and one both added once.
        assert_eq!(merge(base, "A one.\n\nMine.\n\nB two.\n\nC three.", "A one.\n\nTheirs.\n\nB two.\n\nC three."), "A one.\n\nTheirs.\n\nMine.\n\nB two.\n\nC three.");
        assert_eq!(merge(base, "A one.\n\nSame.\n\nB two.\n\nC three.", "Z.\n\nA one.\n\nSame.\n\nB two.\n\nC three."), "Z.\n\nA one.\n\nSame.\n\nB two.\n\nC three.");
    }

    #[test]
    fn a_block_both_changed_takes_both_changes_apart_and_the_librarys_where_they_meet() {
        let base = "Roots sense water in dry soil.\n\nNext.";
        // Apart in the block: both.
        assert_eq!(merge(base, "Most roots sense water in dry soil.\n\nNext.", "Roots sense water in dry, sandy soil.\n\nNext."), "Most roots sense water in dry, sandy soil.\n\nNext.");
        // On the same words: the library's, so nothing of the other's is undone unseen.
        assert_eq!(merge(base, "Roots feel water in dry soil.\n\nNext.", "Roots detect water in dry soil.\n\nNext."), "Roots detect water in dry soil.\n\nNext.");
        // Chinese, letters of more than one byte.
        assert_eq!(merge("根感知水分。\n\n下一段。", "多数根感知水分。\n\n下一段。", "根感知土壤水分。\n\n下一段。"), "多数根感知土壤水分。\n\n下一段。");
    }

    #[test]
    fn the_editors_spaces_stay() {
        // An Enter typed after the first block while the other changed it: the line break stays, and the caret's place with it.
        assert_eq!(merge("A one.\n\nB two.", "A one.\n\n\n\nB two.", "A one, theirs.\n\nB two."), "A one, theirs.\n\n\n\nB two.");
        // A space typed at the end of the last block, the other's block added after it.
        assert_eq!(merge("A one.", "A one. ", "A one.\n\nB two."), "A one. \n\nB two.");
    }

    #[test]
    fn edits_keep_the_places_of_the_words_around_them() {
        let (old, new) = ("Roots sense water.\n\nDrought changes branching.\n\nThe end.", "Roots sense water.\n\nDrought changes the branching of roots.\n\nThe end, says Ben.");
        let edits = edits(old, new);
        assert_eq!(edits.len(), 2);
        let mut made = old.to_string();
        for (from, to) in edits.iter().rev() { made.replace_range(from.clone(), &new[to.clone()]) }
        assert_eq!(made, new);
        // A caret in the first paragraph stays; one after a change moves with its words; one in replaced words goes after them.
        let at = |words: &str| old.find(words).unwrap();
        assert_eq!(moved(5, &edits), 5);
        assert_eq!(&new[moved(at("The end"), &edits)..][..7], "The end");
        assert_eq!(moved(old.len(), &edits), new.len());
        let inside = at("branching") + 3;
        assert_eq!(&new[..moved(inside, &edits)], &new[..new.find("of roots").unwrap() + "of roots".len()]);
        assert!(super::edits(old, old).is_empty());
    }
}
