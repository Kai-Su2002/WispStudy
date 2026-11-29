//! 修订模式: a manuscript put into it keeps what each of its sections said
//! then (the section's baseline), and from then on what is written is
//! compared with that as it stands. Nothing is recorded as it is typed: the
//! changes are what the two texts differ by, worked out anew whenever
//! either changes, so a change typed and typed away again is no change.
//!
//! The comparison goes by paragraphs first, a paragraph being a line that
//! says something (as everywhere in a manuscript): those that stand as they
//! were are matched in order, then those alike enough among the rest, and a
//! paragraph matched with one alike is compared word by word (`words`:
//! Unicode's words with ICU's dictionaries, so Chinese comes apart into its
//! words; a citation `[@…]` is one word). A paragraph matched with none
//! came or went whole.
//!
//! Accepting a change moves the baseline forward at that stretch; rejecting
//! puts the baseline's words back into the text. Both are edits of one text
//! (`accepting`, `rejecting`), so the window makes a rejection one step of
//! the editor's Undo. What lies between paragraphs (blank lines, spaces) is
//! compared too, as changes that show nothing (`Change::shows`), so that
//! accepting or rejecting all of them ends with the two texts the same.
//!
//! The baselines are this copy's own: their tables are not among those
//! `changes` watches, so they are neither recorded, packed (`roundtrip`) nor
//! shared (`share`). What comes from another member is written into the
//! section's text and so shows here as a change against the baseline, to
//! accept or reject like one's own.

use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use icu_segmenter::WordSegmenter;
use icu_segmenter::options::WordBreakInvariantOptions;
use rusqlite::params;
use std::collections::HashMap;
use std::ops::Range;

/// The tables, made with the library's own (`store::SCHEMA`): an older build does not know them and reads the
/// rest as before.
pub(crate) const SCHEMA: &str = r#"
-- The manuscripts in 修订模式, since when.
CREATE TABLE IF NOT EXISTS tracked_manuscripts (
    manuscript_id TEXT PRIMARY KEY NOT NULL REFERENCES manuscripts(id) ON DELETE CASCADE,
    since TEXT NOT NULL
);
-- What a section of such a manuscript said when 修订模式 began, as accepted since. A section without one was added
-- after: all of its text is new.
CREATE TABLE IF NOT EXISTS section_baselines (
    section_id TEXT PRIMARY KEY NOT NULL REFERENCES manuscript_sections(id) ON DELETE CASCADE,
    body TEXT NOT NULL
);
"#;

/// What a change is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Words put into a paragraph that stands.
    Added,
    /// Words taken out of one.
    Removed,
    /// Words in place of others.
    Replaced,
    /// A paragraph that was not there.
    ParagraphAdded,
    /// A paragraph that is there no more.
    ParagraphRemoved,
}

/// Where the text differs from its baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    /// Bytes of the text as it stands: what came. Empty for what only went: where it stood.
    pub now: Range<usize>,
    /// Bytes of the baseline: what went. Empty for what only came: where it was put.
    pub was: Range<usize>,
}

impl Change {
    /// The baseline's words that went.
    pub fn removed<'a>(&self, base: &'a str) -> &'a str {
        base.get(self.was.clone()).unwrap_or("")
    }

    /// The words that came.
    pub fn added<'a>(&self, now: &'a str) -> &'a str {
        now.get(self.now.clone()).unwrap_or("")
    }

    /// It has words on either side, not only spaces and line breaks: one to show and to count.
    pub fn shows(&self, base: &str, now: &str) -> bool {
        !self.removed(base).trim().is_empty() || !self.added(now).trim().is_empty()
    }

    /// A whole paragraph came or went.
    pub fn paragraph(&self) -> bool {
        matches!(self.kind, Kind::ParagraphAdded | Kind::ParagraphRemoved)
    }
}

/// Two paragraphs this much alike (`docx::likeness`) are one paragraph that was changed; less, one went and the
/// other came.
const ALIKE: f32 = 0.45;

/// The most words of a paragraph compared one by one; beyond that, what lies between what the two versions share
/// at the start and the end is one change.
const MOST_WORDS: usize = 1500;

/// A paragraph that went and one that came in its place are one paragraph changed when this share of the words of
/// the shorter stand in both (`kin`): letters that are alike count for little where a citation went.
const KIN: f32 = 0.6;

/// How much of the shorter of two paragraphs stands in the other, word by word: its letters (not spaces) outside
/// the changes, over all of them.
fn kin(old: &str, new: &str) -> f32 {
    let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let changed: usize = word_changes(old, new).iter().map(|(gone, _)| letters(&old[gone.clone()])).sum();
    let shorter = letters(old).min(letters(new));
    if shorter == 0 { return 0. }
    (letters(old).saturating_sub(changed)) as f32 / shorter as f32
}

/// The paragraphs of a text: its lines that say something, without their line breaks.
fn paragraphs(text: &str) -> Vec<Range<usize>> {
    let (mut out, mut start) = (vec![], 0);
    for line in text.split('\n') {
        let range = start..start + line.len();
        start = range.end + 1;
        if !line.trim().is_empty() { out.push(range) }
    }
    out
}

/// What became of the paragraphs of the baseline (the first number) and of the text (the second).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Same(usize, usize),
    Changed(usize, usize),
}

/// The paragraphs matched: those that say the same, the most of them in order, then among the rest between two
/// such those alike. Those matched with none came or went.
fn matched(old: &[&str], new: &[&str]) -> Vec<Step> {
    let head = old.iter().zip(new).take_while(|(x, y)| x == y).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut steps: Vec<Step> = (0..head).map(|n| Step::Same(n, n)).collect();
    let same = if a.len() * b.len() > 4_000_000 { vec![] } else { crate::docx::best_pairs(a.len(), b.len(), |i, j| (a[i] == b[j]).then_some(1.)) };
    let (mut i, mut j) = (0, 0);
    for (x, y) in same.into_iter().chain([(a.len(), b.len())]) {
        let (gap_a, gap_b) = (&a[i..x], &b[j..y]);
        if !gap_a.is_empty() && !gap_b.is_empty() && gap_a.len() * gap_b.len() <= 40_000 {
            let alike = crate::docx::best_pairs(gap_a.len(), gap_b.len(), |p, q| Some(crate::docx::likeness(gap_a[p], gap_b[q])).filter(|alike| *alike >= ALIKE));
            // Between two of those, one that went and one that came are one paragraph changed when most of the words stand.
            let (mut p, mut q) = (0, 0);
            for (x, y) in alike.into_iter().chain([(gap_a.len(), gap_b.len())]) {
                if x == p + 1 && y == q + 1 && kin(gap_a[p], gap_b[q]) >= KIN { steps.push(Step::Changed(head + i + p, head + j + q)) }
                if x < gap_a.len() { steps.push(Step::Changed(head + i + x, head + j + y)) }
                (p, q) = (x + 1, y + 1);
            }
        }
        if x < a.len() { steps.push(Step::Same(head + x, head + y)) }
        (i, j) = (x + 1, y + 1);
    }
    steps.extend((0..tail).map(|n| Step::Same(old.len() - tail + n, new.len() - tail + n)));
    steps
}

/// Where the text `now` differs from its baseline `base`, in the order of the text: a removed paragraph stands
/// where it was, before what came in its place.
pub fn compare(base: &str, now: &str) -> Vec<Change> {
    if base == now { return vec![] }
    let (old, new) = (paragraphs(base), paragraphs(now));
    let said = |text: &'_ str, ranges: &[Range<usize>]| -> Vec<String> { ranges.iter().map(|range| text[range.clone()].to_string()).collect() };
    let (old_said, new_said) = (said(base, &old), said(now, &new));
    let steps = matched(&old_said.iter().map(String::as_str).collect::<Vec<_>>(), &new_said.iter().map(String::as_str).collect::<Vec<_>>());
    let pairs: Vec<(usize, usize, bool)> = steps.iter().map(|step| match *step {
        Step::Same(o, n) => (o, n, true),
        Step::Changed(o, n) => (o, n, false),
    }).collect();
    let mut out = vec![];
    // Each stretch between two matched paragraphs (and before the first, after the last), then the next match.
    for k in 0..=pairs.len() {
        let before = k.checked_sub(1).map(|k| pairs[k]);
        let after = pairs.get(k).copied();
        let gone: Vec<usize> = (before.map_or(0, |(o, _, _)| o + 1)..after.map_or(old.len(), |(o, _, _)| o)).collect();
        let came: Vec<usize> = (before.map_or(0, |(_, n, _)| n + 1)..after.map_or(new.len(), |(_, n, _)| n)).collect();
        if gone.is_empty() && came.is_empty() {
            // Only what lies between the paragraphs: a change that shows nothing when it differs.
            let was = before.map_or(0, |(o, _, _)| old[o].end)..after.map_or(base.len(), |(o, _, _)| old[o].start);
            let here = before.map_or(0, |(_, n, _)| new[n].end)..after.map_or(now.len(), |(_, n, _)| new[n].start);
            if base[was.clone()] != now[here.clone()] { out.push(Change { kind: kind_of(&was, &here), now: here, was }) }
        } else {
            // A paragraph that went stands where it was: before those that came there, else before the next one, else after the last.
            let at = came.first().map(|&n| new[n].start).or(after.map(|(_, n, _)| new[n].start)).or(before.map(|(_, n, _)| new[n].end)).unwrap_or(0);
            out.extend(gone.iter().map(|&o| Change { kind: Kind::ParagraphRemoved, now: at..at, was: old[o].clone() }));
            // One that came would go into the baseline before the next paragraph there, else after the last.
            let into = after.map(|(o, _, _)| old[o].start).or(gone.last().map(|&o| old[o].end)).or(before.map(|(o, _, _)| old[o].end)).unwrap_or(0);
            out.extend(came.iter().map(|&n| Change { kind: Kind::ParagraphAdded, now: new[n].clone(), was: into..into }));
        }
        if let Some((o, n, false)) = after {
            for (gone, came) in word_changes(&base[old[o].clone()], &now[new[n].clone()]) {
                let (was, here) = (old[o].start + gone.start..old[o].start + gone.end, new[n].start + came.start..new[n].start + came.end);
                out.push(Change { kind: kind_of(&was, &here), now: here, was });
            }
        }
    }
    out
}

fn kind_of(was: &Range<usize>, now: &Range<usize>) -> Kind {
    match (was.is_empty(), now.is_empty()) {
        (true, _) => Kind::Added,
        (_, true) => Kind::Removed,
        _ => Kind::Replaced,
    }
}

/// The Pandoc citation `[@…]` (or `[-@…]`) that starts at byte `at`: where it ends.
fn citation_at(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    if !(rest.starts_with("[@") || rest.starts_with("[-@")) { return None }
    let close = rest.find(']')?;
    (!rest[1..close].contains('[') && !rest[..close].contains('\n')).then_some(at + close + 1)
}

/// The words a paragraph is compared by, as bytes of it, end to end: Unicode's words with ICU's dictionaries (a
/// run of Chinese comes apart into its words, not its characters), each space and mark between them, and a
/// citation whole, since it is drawn as one.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let segmenter = WordSegmenter::new_dictionary(WordBreakInvariantOptions::default());
    let mut out = vec![];
    let cut = |from: usize, to: usize, out: &mut Vec<Range<usize>>| {
        if from >= to { return }
        let mut breaks = segmenter.segment_str(&text[from..to]);
        let mut last = breaks.next().unwrap_or(0);
        for next in breaks {
            out.push(from + last..from + next);
            last = next;
        }
        if from + last < to { out.push(from + last..to) }
    };
    let (mut at, mut from) = (0, 0);
    while at < text.len() {
        if let Some(end) = text.as_bytes()[at].eq(&b'[').then(|| citation_at(text, at)).flatten() {
            cut(from, at, &mut out);
            out.push(at..end);
            (at, from) = (end, end);
            continue;
        }
        at += text[at..].chars().next().map_or(1, char::len_utf8);
    }
    cut(from, text.len(), &mut out);
    out
}

/// Whether the words two changes share between them keep them apart: a word of two letters or more, or two
/// Chinese characters. A space, a mark, `a` or `的` alone between two changes reads better as part of one.
fn weighty(shared: &str) -> bool {
    let cjk = shared.chars().filter(|c| crate::structure::is_cjk(*c)).count();
    cjk >= 2 || shared.split(|c: char| !c.is_alphanumeric() || crate::structure::is_cjk(c)).any(|word| word.chars().count() >= 2)
}

/// Where two versions of a paragraph differ, word by word: the bytes of the old and of the new, in order.
pub fn word_changes(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    if old == new { return vec![] }
    let (a, b) = (words(old), words(new));
    let (wa, wb): (Vec<&str>, Vec<&str>) = (a.iter().map(|r| &old[r.clone()]).collect(), b.iter().map(|r| &new[r.clone()]).collect());
    let head = wa.iter().zip(&wb).take_while(|(x, y)| x == y).count();
    let tail = wa[head..].iter().rev().zip(wb[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (&wa[head..wa.len() - tail], &wb[head..wb.len() - tail]);
    // Stretches of the middle: shared or not, and how many words of each version.
    let mut runs: Vec<(bool, usize, usize)> = vec![];
    let push = |runs: &mut Vec<(bool, usize, usize)>, same: bool, x: usize, y: usize| match runs.last_mut() {
        Some((last, p, q)) if *last == same => (*p, *q) = (*p + x, *q + y),
        _ => runs.push((same, x, y)),
    };
    if !ma.is_empty() && !mb.is_empty() && ma.len() <= MOST_WORDS && mb.len() <= MOST_WORDS {
        let width = mb.len() + 1;
        let mut table = vec![0u16; (ma.len() + 1) * width];
        for i in (0..ma.len()).rev() {
            for j in (0..mb.len()).rev() {
                table[i * width + j] = if ma[i] == mb[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < ma.len() || j < mb.len() {
            if i < ma.len() && j < mb.len() && ma[i] == mb[j] {
                push(&mut runs, true, 1, 1);
                (i, j) = (i + 1, j + 1);
            } else if i < ma.len() && (j == mb.len() || table[(i + 1) * width + j] >= table[i * width + j + 1]) {
                push(&mut runs, false, 1, 0);
                i += 1;
            } else {
                push(&mut runs, false, 0, 1);
                j += 1;
            }
        }
    } else {
        push(&mut runs, false, ma.len(), mb.len());
    }
    // What two changes share between them, when it is not a word that stands: one change.
    let mut tidy: Vec<(bool, usize, usize)> = vec![];
    let mut at = head;
    for (n, &(same, x, y)) in runs.iter().enumerate() {
        let between = n > 0 && n + 1 < runs.len();
        let joined = same && between && !weighty(&wa[at..at + x].concat());
        push(&mut tidy, same && !joined, x, y);
        at += x;
    }
    let place = |ranges: &[Range<usize>], n: usize, text: &str| ranges.get(n).map_or(text.len(), |range| range.start);
    let (mut out, mut i, mut j) = (vec![], head, head);
    for (same, x, y) in tidy {
        if !same { out.push(narrowed(old, new, place(&a, i, old)..place(&a, i + x, old), place(&b, j, new)..place(&b, j + y, new))) }
        (i, j) = (i + x, j + y);
    }
    out
}

/// A change whose words on one side begin or end the other's is words put in or taken out, not replaced: 有 → 有明显
/// is 明显 put in, as it would have been typed, however the words were cut.
fn narrowed(old: &str, new: &str, gone: Range<usize>, came: Range<usize>) -> (Range<usize>, Range<usize>) {
    let (o, n) = (&old[gone.clone()], &new[came.clone()]);
    if o.is_empty() || n.is_empty() { return (gone, came) }
    if n.starts_with(o) { return (gone.end..gone.end, came.start + o.len()..came.end) }
    if n.ends_with(o) { return (gone.start..gone.start, came.start..came.end - o.len()) }
    if o.starts_with(n) { return (gone.start + n.len()..gone.end, came.end..came.end) }
    if o.ends_with(n) { return (gone.start..gone.end - n.len(), came.start..came.start) }
    (gone, came)
}

/// Where the next paragraph after byte `at` starts, if one does.
fn next_paragraph(text: &str, at: usize) -> Option<usize> {
    paragraphs(text).into_iter().find(|range| range.start >= at).map(|range| range.start)
}

/// Where the last paragraph before byte `at` ends, if there is one.
fn last_paragraph(text: &str, at: usize) -> Option<usize> {
    paragraphs(text).into_iter().rev().find(|range| range.end <= at).map(|range| range.end)
}

/// The paragraph at `range` of `source` put into `target` at byte `at`, with what parted it from its neighbours
/// there: before the paragraph that starts at `at`, or after the last one.
fn put_paragraph(target: &str, at: usize, source: &str, range: Range<usize>) -> (Range<usize>, String) {
    let words = &source[range.clone()];
    if target.trim().is_empty() { return (0..target.len(), words.to_string()) }
    let after = next_paragraph(source, range.end).map(|next| &source[range.end..next]);
    let before = last_paragraph(source, range.start).map(|last| &source[last..range.start]);
    let at = target.floor_char_boundary(at.min(target.len()));
    let starts = at == 0 || target.as_bytes()[at - 1] == b'\n';
    if starts && !target[at..].trim().is_empty() { return (at..at, format!("{words}{}", after.or(before).unwrap_or("\n\n"))) }
    let end = last_paragraph(target, at.max(1)).or_else(|| last_paragraph(target, target.len())).unwrap_or(target.len());
    (end..end, format!("{}{words}", before.or(after).unwrap_or("\n\n")))
}

/// The paragraph at `range` taken out of `text`, with the space after it (or, the last, before it).
fn take_paragraph(text: &str, range: Range<usize>) -> (Range<usize>, String) {
    match (next_paragraph(text, range.end), last_paragraph(text, range.start)) {
        (Some(next), _) => (range.start..next, String::new()),
        (None, Some(last)) => (last..range.end, String::new()),
        (None, None) => (0..text.len(), String::new()),
    }
}

/// What rejecting `change` does to the text `now`: these bytes of it become these words, the baseline's.
pub fn rejecting(base: &str, now: &str, change: &Change) -> (Range<usize>, String) {
    match change.kind {
        Kind::ParagraphRemoved => put_paragraph(now, change.now.start, base, change.was.clone()),
        Kind::ParagraphAdded => take_paragraph(now, change.now.clone()),
        _ => (change.now.clone(), change.removed(base).to_string()),
    }
}

/// What accepting `change` does to the baseline `base`: these bytes of it become these words, the text's.
pub fn accepting(base: &str, now: &str, change: &Change) -> (Range<usize>, String) {
    match change.kind {
        Kind::ParagraphRemoved => take_paragraph(base, change.was.clone()),
        Kind::ParagraphAdded => put_paragraph(base, change.was.start, now, change.now.clone()),
        _ => (change.was.clone(), change.added(now).to_string()),
    }
}

fn applied(text: &str, (range, words): (Range<usize>, String)) -> String {
    let mut out = text.to_string();
    out.replace_range(range, &words);
    out
}

/// The text with `change` rejected.
pub fn reject(base: &str, now: &str, change: &Change) -> String {
    applied(now, rejecting(base, now, change))
}

/// The baseline with `change` accepted.
pub fn accept(base: &str, now: &str, change: &Change) -> String {
    applied(base, accepting(base, now, change))
}

/// The one stretch of `from` that differs from `to`, and what stands there in `to`: a whole text put in place of
/// another as one small change, so a caret before or after it stays where it was.
pub fn between(from: &str, to: &str) -> (Range<usize>, String) {
    let head = from.char_indices().zip(to.chars()).take_while(|((_, a), b)| a == b).last().map_or(0, |((at, a), _)| at + a.len_utf8());
    let head = if from[..head] == to[..head.min(to.len())] { head } else { 0 };
    let tail = from[head..].chars().rev().zip(to[head..].chars().rev()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
    (head..from.len() - tail, to[head..to.len() - tail].to_string())
}

/// A paragraph that went is drawn before the line that starts at `at` (the paragraph after it), else after the
/// line that ends there (the last one).
pub fn stands_before(now: &str, at: usize) -> bool {
    at <= now.len() && (at == 0 || now.as_bytes()[at - 1] == b'\n') && !now[at..].split('\n').next().unwrap_or("").trim().is_empty()
}

impl Store {
    /// Whether the manuscript is in 修订模式.
    pub fn tracking(&self, manuscript_id: &str) -> Result<bool> {
        Ok(self.db.query_row("SELECT count(*) FROM tracked_manuscripts WHERE manuscript_id = ?1", [manuscript_id], |r| r.get::<_, i64>(0))? > 0)
    }

    /// The manuscripts in 修订模式.
    pub fn tracked_manuscripts(&self) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare("SELECT manuscript_id FROM tracked_manuscripts ORDER BY since, manuscript_id")?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Put a manuscript into 修订模式: from now on its text is compared with what each section says now.
    pub fn start_tracking(&mut self, manuscript_id: &str) -> Result<()> {
        self.start_tracking_from(manuscript_id, &[])
    }

    /// Put a manuscript into 修订模式 with these baselines (section id, text): what a Word file said before its
    /// revisions. A section not among them starts from what it says now.
    pub fn start_tracking_from(&mut self, manuscript_id: &str, baselines: &[(String, String)]) -> Result<()> {
        let tx = self.db.transaction()?;
        let sections: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, body FROM manuscript_sections WHERE manuscript_id = ?1")?;
            stmt.query_map([manuscript_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        if sections.is_empty() && tx.query_row("SELECT count(*) FROM manuscripts WHERE id = ?1", [manuscript_id], |r| r.get::<_, i64>(0))? == 0 { anyhow::bail!("没有这份稿件") }
        tx.execute("INSERT OR REPLACE INTO tracked_manuscripts(manuscript_id, since) VALUES (?1, ?2)", params![manuscript_id, now_iso()])?;
        for (id, body) in &sections {
            let base = baselines.iter().find(|(section, _)| section == id).map_or(body.as_str(), |(_, base)| base.as_str());
            tx.execute("INSERT OR REPLACE INTO section_baselines(section_id, body) VALUES (?1, ?2)", params![id, base])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Out of 修订模式: the text stays as it stands, the baselines go.
    pub fn stop_tracking(&mut self, manuscript_id: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM section_baselines WHERE section_id IN (SELECT id FROM manuscript_sections WHERE manuscript_id = ?1)", [manuscript_id])?;
        tx.execute("DELETE FROM tracked_manuscripts WHERE manuscript_id = ?1", [manuscript_id])?;
        tx.commit()?;
        Ok(())
    }

    /// The baselines of a manuscript's sections, by section id. A section added since 修订模式 began has none.
    pub fn baselines(&self, manuscript_id: &str) -> Result<HashMap<String, String>> {
        let mut stmt = self.db.prepare("SELECT b.section_id, b.body FROM section_baselines b JOIN manuscript_sections s ON s.id = b.section_id WHERE s.manuscript_id = ?1")?;
        Ok(stmt.query_map([manuscript_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// A section's baseline moved: what was accepted is in it.
    pub fn set_baseline(&mut self, section_id: &str, body: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO section_baselines(section_id, body) VALUES (?1, ?2)", params![section_id, body])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The changes with the words each stands for: (kind, what went, what came).
    fn said<'a>(base: &'a str, now: &'a str) -> Vec<(Kind, &'a str, &'a str)> {
        compare(base, now).iter().filter(|change| change.shows(base, now)).map(|change| (change.kind, change.removed(base), change.added(now))).collect()
    }

    #[test]
    fn words_are_compared_word_by_word() {
        let (base, now) = ("The roots grew fast in dry soil.", "The roots grew slowly in wet soil.");
        assert_eq!(said(base, now), [(Kind::Replaced, "fast", "slowly"), (Kind::Replaced, "dry", "wet")]);
        assert_eq!(said("We measured the roots.", "We measured the lateral roots."), [(Kind::Added, "", "lateral ")]);
        assert_eq!(said("We measured the lateral roots.", "We measured the roots."), [(Kind::Removed, "lateral ", "")]);
        // A word or a mark between two changes is part of one.
        assert_eq!(said("It was a big, red box.", "It was a small blue box."), [(Kind::Replaced, "big, red", "small blue")]);
    }

    #[test]
    fn chinese_comes_apart_into_its_words() {
        assert_eq!(said("我们研究了水稻的根系。", "我们分析了水稻的根系。"), [(Kind::Replaced, "研究", "分析")]);
        assert_eq!(said("干旱使根系变长。", "干旱使水稻根系明显变长。"), [(Kind::Added, "", "水稻"), (Kind::Added, "", "明显")]);
        // English terms in Chinese text stand as words of their own.
        assert_eq!(said("我们用 CRISPR 敲除了 OsSPL14。", "我们用 CRISPR-Cas9 敲除了 OsSPL14 和 OsGW2。"), [(Kind::Added, "", "-Cas9"), (Kind::Added, "", " 和 OsGW2")]);
        assert_eq!(said("这一结果与 DRO1 的表达有关。", "这一结果与 DRO1 的表达无关。"), [(Kind::Replaced, "有关", "无关")]);
    }

    #[test]
    fn a_citation_and_emphasis_are_words_of_their_own() {
        assert_eq!(said("Roots respond to drought [@Smith2020].", "Roots respond to drought [@Lee2021; @Smith2020]."), [(Kind::Replaced, "[@Smith2020]", "[@Lee2021; @Smith2020]")]);
        assert_eq!(said("根系对干旱有响应 [@Smith2020]。", "根系对干旱有明显响应。"), [(Kind::Added, "", "明显"), (Kind::Removed, " [@Smith2020]", "")]);
        assert_eq!(said("It is **very** small.", "It is **rather** small."), [(Kind::Replaced, "very", "rather")]);
    }

    #[test]
    fn paragraphs_come_and_go_whole() {
        let base = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.";
        let now = "First paragraph.\n\nThird paragraph.";
        let changes = compare(base, now);
        assert_eq!(said(base, now), [(Kind::ParagraphRemoved, "Second paragraph.", "")]);
        // It stands where it was: before the paragraph that followed it.
        assert_eq!(changes[0].now, 18..18);
        assert!(stands_before(now, changes[0].now.start));
        let added = "First paragraph.\n\nA new one, quite unlike the rest.\n\nSecond paragraph.\n\nThird paragraph.";
        assert_eq!(said(base, added), [(Kind::ParagraphAdded, "", "A new one, quite unlike the rest.")]);
        // The last one gone stands after the paragraph before it.
        let last = compare(base, "First paragraph.\n\nSecond paragraph.");
        assert_eq!((last[0].kind, last[0].now.clone()), (Kind::ParagraphRemoved, 35..35));
        assert!(!stands_before("First paragraph.\n\nSecond paragraph.", 35));
        // One rewritten in its place: the old one went before the new one came.
        assert_eq!(said("开头。\n\n旧的一段，讲的是别的事情。\n\n结尾。", "开头。\n\n全新的段落完全不同。\n\n结尾。"), [(Kind::ParagraphRemoved, "旧的一段，讲的是别的事情。", ""), (Kind::ParagraphAdded, "", "全新的段落完全不同。")]);
        // Lines of a list are paragraphs.
        assert_eq!(said("- a item\n- b item\n- c item", "- a item\n- c item"), [(Kind::ParagraphRemoved, "- b item", "")]);
    }

    #[test]
    fn changes_are_in_the_order_of_the_text_and_their_bytes_are_right() {
        let base = "Alpha one.\n\nBeta two three.\n\nGamma.";
        let now = "Alpha uno.\n\nDelta, all new here.\n\nBeta two four.\n\nGamma.";
        let changes = compare(base, now);
        assert!(changes.windows(2).all(|w| w[0].now.start <= w[1].now.start));
        for change in &changes {
            assert!(base.is_char_boundary(change.was.start) && base.is_char_boundary(change.was.end));
            assert!(now.is_char_boundary(change.now.start) && now.is_char_boundary(change.now.end));
        }
        assert_eq!(said(base, now), [(Kind::Replaced, "one", "uno"), (Kind::ParagraphAdded, "", "Delta, all new here."), (Kind::Replaced, "three", "four")]);
    }

    #[test]
    fn one_change_accepted_or_rejected() {
        let (base, now) = ("The roots grew fast.", "The roots grew slowly.");
        let change = &compare(base, now)[0];
        assert_eq!(reject(base, now, change), base);
        assert_eq!(accept(base, now, change), now);
        let base = "A one.\n\nB two.\n\nC three.";
        let now = "A one.\n\nC three.";
        let change = &compare(base, now)[0];
        assert_eq!(reject(base, now, change), base);
        assert_eq!(accept(base, now, change), now);
        // The last paragraph taken away and put back, with what parted it from the one before.
        let now = "A one.\n\nB two.";
        let change = &compare(base, now)[0];
        assert_eq!((reject(base, now, change), accept(base, now, change)), (base.to_string(), now.to_string()));
        let (base, now) = ("- a\n- b", "- a\n- b\n- c");
        let change = &compare(base, now)[0];
        assert_eq!((reject(base, now, change), accept(base, now, change)), (base.to_string(), now.to_string()));
        // A section written from nothing, and one emptied.
        let change = &compare("", "New text.")[0];
        assert_eq!((reject("", "New text.", change), accept("", "New text.", change)), (String::new(), "New text.".to_string()));
        let change = &compare("Old text.", "")[0];
        assert_eq!((reject("Old text.", "", change), accept("Old text.", "", change)), ("Old text.".to_string(), String::new()));
    }

    /// Accepting and rejecting the changes one at a time, in an order `pick` chooses, until none is left.
    fn settle(base: &str, now: &str, mut pick: impl FnMut(usize) -> (usize, bool)) -> (String, String) {
        let (mut base, mut now) = (base.to_string(), now.to_string());
        for _ in 0..200 {
            let changes = compare(&base, &now);
            if changes.is_empty() { break }
            let (n, accepted) = pick(changes.len());
            let change = &changes[n % changes.len()];
            if accepted { base = accept(&base, &now, change) } else { now = reject(&base, &now, change) }
        }
        (base, now)
    }

    #[test]
    fn every_change_accepted_or_rejected_in_any_order_ends_with_one_text() {
        let pairs = [
            ("The roots grew fast in dry soil.\n\nThey were long.", "The roots grew slowly in wet soil.\n\nThey were long and thin.\n\nA new closing paragraph here."),
            ("开头一段。\n\n我们研究了水稻的根系 [@Smith2020]。\n\n旧的一段，讲的是别的事情。\n\n结尾。", "我们分析了水稻的根系 [@Lee2021]，用了 CRISPR-Cas9。\n\n全新的段落完全不同。\n\n结尾。\n\n"),
            ("# Methods\n\n- one\n- two\n- three\n\n**Bold** words here.", "# Materials and methods\n\n- one\n- three\n- four\n\n*Italic* words here, more.\n\n| a | b |\n|---|---|\n| 1 | 2 |"),
            ("", "Written from nothing.\n\nTwo paragraphs."),
            ("Emptied.\n\nAll of it.", ""),
            ("A.\n\n\n\nB.  ", "A.\nB."),
            ("Same paragraph.\n\nSame paragraph.\n\nOther.", "Same paragraph.\n\nOther.\n\nSame paragraph."),
        ];
        for (base, now) in pairs {
            // All accepted, all rejected, and orders mixed by a small generator.
            assert_eq!(settle(base, now, |_| (0, true)), (now.to_string(), now.to_string()), "accepting {base:?} → {now:?}");
            assert_eq!(settle(base, now, |_| (0, false)), (base.to_string(), base.to_string()), "rejecting {base:?} → {now:?}");
            for seed in 1..40u64 {
                let mut state = seed;
                let (b, n) = settle(base, now, |len| {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (((state >> 33) as usize) % len.max(1), (state >> 32) & 1 == 1)
                });
                assert_eq!(b, n, "seed {seed}: {base:?} → {now:?}");
            }
        }
    }

    #[test]
    fn a_citation_is_one_word_and_the_words_are_the_text() {
        let text = "根系 [@Smith2020, p. 3] grew [-@Lee2021]，很快。";
        let cut = words(text);
        assert!(cut.windows(2).all(|w| w[0].end == w[1].start) && cut[0].start == 0 && cut.last().unwrap().end == text.len());
        let said: Vec<&str> = cut.iter().map(|range| &text[range.clone()]).collect();
        assert!(said.contains(&"[@Smith2020, p. 3]") && said.contains(&"[-@Lee2021]") && said.contains(&"根系"));
        // A bracket that is no citation is a mark like any other.
        assert!(words("a [b] c").iter().all(|range| range.len() <= 1 || range.start == 3));
    }

    #[test]
    fn a_long_paragraph_is_compared_where_it_changed() {
        let long: String = (0..3000).map(|n| format!("w{n} ")).collect();
        let changed = long.replacen("w1500 ", "changed ", 1);
        let start = std::time::Instant::now();
        assert_eq!(said(&long, &changed), [(Kind::Replaced, "w1500", "changed")]);
        assert!(start.elapsed().as_secs() < 2);
        // Changed all through, past what is compared word by word: what lies between the shared ends is one change.
        let other: String = (0..3000).map(|n| format!("v{n} ")).collect();
        let (base, now) = (format!("Start. {long}End."), format!("Start. {other}End."));
        let changes = compare(&base, &now);
        assert_eq!(changes.len(), 1);
        assert_eq!(reject(&base, &now, &changes[0]), base);
    }

    #[test]
    fn a_whole_text_put_in_as_one_small_change() {
        assert_eq!(between("The roots grew fast.", "The roots grew slowly."), (15..19, "slowly".to_string()));
        assert_eq!(between("根系生长", "根系很快生长"), (6..6, "很快".to_string()));
        assert_eq!(between("same", "same"), (4..4, String::new()));
        assert_eq!(between("aa", "a"), (1..2, String::new()));
    }

    #[test]
    fn a_manuscript_is_put_into_and_out_of_tracking() {
        let mut store = Store::in_memory(Path::new("/tmp/wisp-tracking-test")).unwrap();
        let made = store.create_manuscript("Roots", "en").unwrap();
        let (first, second) = (made.sections[0].id.clone(), made.sections[1].id.clone());
        store.save_section_body(&first, "What it said.").unwrap();
        assert!(!store.tracking(&made.id).unwrap());
        store.start_tracking(&made.id).unwrap();
        assert!(store.tracking(&made.id).unwrap());
        assert_eq!(store.tracked_manuscripts().unwrap(), std::slice::from_ref(&made.id));
        let baselines = store.baselines(&made.id).unwrap();
        assert_eq!(baselines.get(&first).map(String::as_str), Some("What it said."));
        assert_eq!(baselines.get(&second).map(String::as_str), Some(""));
        // Writing on leaves the baseline; accepting moves it.
        store.save_section_body(&first, "What it says now.").unwrap();
        assert_eq!(store.baselines(&made.id).unwrap()[&first], "What it said.");
        store.set_baseline(&first, "What it says now.").unwrap();
        assert_eq!(store.baselines(&made.id).unwrap()[&first], "What it says now.");
        // A section removed takes its baseline along; one added has none.
        store.remove_section(&second).unwrap();
        assert!(!store.baselines(&made.id).unwrap().contains_key(&second));
        // Given baselines win over the text, out of tracking leaves the text.
        store.start_tracking_from(&made.id, &[(first.clone(), "Before the revisions.".into())]).unwrap();
        assert_eq!(store.baselines(&made.id).unwrap()[&first], "Before the revisions.");
        store.stop_tracking(&made.id).unwrap();
        assert!(!store.tracking(&made.id).unwrap() && store.baselines(&made.id).unwrap().is_empty());
        assert_eq!(store.manuscript(&made.id).unwrap().unwrap().section(&first).unwrap().body, "What it says now.");
    }

    /// The paragraphs of a Word file as read with its revisions accepted, and with them rejected.
    fn word_texts(bytes: &[u8]) -> (Vec<String>, Vec<String>) {
        let texts = |bytes: &[u8]| crate::docx::read(bytes).unwrap().paragraphs.into_iter().map(|para| para.text).collect::<Vec<_>>();
        (texts(bytes), texts(&crate::docx::rejected(bytes).unwrap()))
    }

    #[test]
    fn a_word_file_with_revisions_comes_in_with_them_open_and_goes_out_with_what_stands() {
        use crate::{cite, docx, manuscript};
        let dir = std::env::temp_dir().join(format!("wisp-tracking-word-{}", crate::model::new_id("T")));
        let mut store = Store::open(&dir).unwrap();
        let li = "w:author=\"Li\" w:date=\"2026-01-01T00:00:00Z\"";
        let heading = |name: &str| format!("<w:p><w:pPr><w:pStyle w:val=\"1\"/></w:pPr><w:r><w:t>{name}</w:t></w:r></w:p>");
        let body = format!("{}<w:p><w:r><w:t xml:space=\"preserve\">Roots take up </w:t></w:r><w:ins w:id=\"9\" {li}><w:r><w:t>water</w:t></w:r></w:ins><w:del w:id=\"10\" {li}><w:r><w:delText>nothing</w:delText></w:r></w:del><w:r><w:t xml:space=\"preserve\"> from the soil.</w:t></w:r></w:p>\
<w:p><w:pPr><w:rPr><w:ins w:id=\"11\" {li}/></w:rPr></w:pPr><w:ins w:id=\"12\" {li}><w:r><w:t>Li wrote this new sentence.</w:t></w:r></w:ins></w:p>\
<w:p><w:pPr><w:rPr><w:del w:id=\"13\" {li}/></w:rPr></w:pPr><w:del w:id=\"14\" {li}><w:r><w:delText>An old claim that Li struck.</w:delText></w:r></w:del></w:p>{}<w:p><w:r><w:t>We grew plants.</w:t></w:r></w:p>", heading("Introduction"), heading("Methods"));
        let bytes = docx::tests::file(&body, "");
        let read = docx::read(&bytes).unwrap();
        assert!(read.tracked);
        let made = store.import_manuscript(&manuscript::from_word(&read, "Roots.docx"), "docx", "Roots.docx", Some(&bytes)).unwrap();
        assert!(store.track_from_word(&made, &bytes, "Roots.docx").unwrap());
        let (intro, methods) = (made.sections[0].id.clone(), made.sections[1].id.clone());
        // The text is the file's with its revisions accepted; the baseline, rejected: Li's revisions stand as changes.
        let base = store.baselines(&made.id).unwrap()[&intro].clone();
        let now = made.sections[0].body.clone();
        assert_eq!((base.as_str(), now.as_str()), ("Roots take up nothing from the soil.\n\nAn old claim that Li struck.", "Roots take up water from the soil.\n\nLi wrote this new sentence."));
        assert_eq!(said(&base, &now), [(Kind::Replaced, "nothing", "water"), (Kind::ParagraphRemoved, "An old claim that Li struck.", ""), (Kind::ParagraphAdded, "", "Li wrote this new sentence.")]);
        assert_eq!(store.baselines(&made.id).unwrap()[&methods], "We grew plants.");

        // Nothing decided yet: written as revisions, the file is what it was, Li's revisions Li's.
        let ms = store.manuscript(&made.id).unwrap().unwrap();
        let (out, from_file) = store.manuscript_word(&ms, &[], true, "Xu", cite::Style::AuthorYear).unwrap();
        assert!(from_file);
        assert_eq!(docx::tests::body_of(&out.bytes), docx::tests::body_of(&bytes));

        // Li's word rejected, the paragraph Li added accepted, the one Li took out kept; then a change of one's own.
        let changes = compare(&base, &now);
        let now = reject(&base, &now, &changes[0]);
        let changes = compare(&base, &now);
        let added = changes.iter().find(|change| change.kind == Kind::ParagraphAdded).unwrap();
        let base = accept(&base, &now, added);
        let removed = compare(&base, &now).into_iter().find(|change| change.kind == Kind::ParagraphRemoved).unwrap();
        let now = reject(&base, &now, &removed);
        assert_eq!(base, now);
        store.set_baseline(&intro, &base).unwrap();
        store.save_section_body(&intro, &now).unwrap();
        store.save_section_body(&methods, "We grew plants in pots.").unwrap();
        let ms = store.manuscript(&made.id).unwrap().unwrap();
        let (out, _) = store.manuscript_word(&ms, &[], true, "Xu", cite::Style::AuthorYear).unwrap();
        let xml = docx::tests::body_of(&out.bytes);
        assert!(!xml.contains("w:author=\"Li\"") && xml.contains("w:author=\"Xu\""), "{xml}");
        // Accepted in Word, the text as it stands; rejected, the baseline.
        let (accepted, rejected) = word_texts(&out.bytes);
        assert_eq!(accepted, ["Introduction", "Roots take up nothing from the soil.", "An old claim that Li struck.", "Li wrote this new sentence.", "Methods", "We grew plants in pots."]);
        assert_eq!(rejected, ["Introduction", "Roots take up nothing from the soil.", "An old claim that Li struck.", "Li wrote this new sentence.", "Methods", "We grew plants."]);
        // Out of 修订模式 the revisions are against the file again, as before.
        store.stop_tracking(&made.id).unwrap();
        let (out, _) = store.manuscript_word(&ms, &[], true, "Xu", cite::Style::AuthorYear).unwrap();
        assert!(docx::tests::body_of(&out.bytes).contains("w:author=\"Li\""));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_manuscript_written_here_goes_out_with_its_changes_as_revisions() {
        use crate::{cite, docx};
        let mut store = Store::in_memory(Path::new("/tmp/wisp-tracking-test")).unwrap();
        let made = store.create_manuscript("Roots", "en").unwrap();
        let intro = made.sections.iter().find(|section| section.kind == "introduction").unwrap().id.clone();
        store.save_section_body(&intro, "Roots grow fast.\n\nAn old paragraph here.").unwrap();
        store.start_tracking(&made.id).unwrap();
        store.save_section_body(&intro, "Roots grow slowly.\n\nA new one.").unwrap();
        let ms = store.manuscript(&made.id).unwrap().unwrap();
        let (out, from_file) = store.manuscript_word(&ms, &[], true, "Xu", cite::Style::AuthorYear).unwrap();
        assert!(!from_file);
        let xml = docx::tests::body_of(&out.bytes);
        assert!(xml.contains("<w:del ") && xml.contains("<w:ins ") && xml.contains("w:author=\"Xu\""), "{xml}");
        let (accepted, rejected) = word_texts(&out.bytes);
        let heading = ms.sections.iter().find(|section| section.id == intro).unwrap().name.clone();
        assert_eq!(accepted, ["Roots".to_string(), heading.clone(), "Roots grow slowly.".into(), "A new one.".into()]);
        assert_eq!(rejected, ["Roots".to_string(), heading, "Roots grow fast.".into(), "An old paragraph here.".into()]);
        // Not as revisions: the text as it stands, nothing tracked.
        let (plain, _) = store.manuscript_word(&ms, &[], false, "Xu", cite::Style::AuthorYear).unwrap();
        assert!(!docx::read(&plain.bytes).unwrap().tracked);
    }

    #[test]
    fn baselines_are_not_recorded() {
        let mut store = Store::in_memory(Path::new("/tmp/wisp-tracking-test")).unwrap();
        let made = store.create_manuscript("Roots", "en").unwrap();
        store.settle_changes().unwrap();
        let before = store.manuscript_changes(&made.id).unwrap().len();
        store.start_tracking(&made.id).unwrap();
        store.set_baseline(&made.sections[0].id, "Accepted words.").unwrap();
        store.settle_changes().unwrap();
        assert_eq!(store.manuscript_changes(&made.id).unwrap().len(), before);
    }
}
