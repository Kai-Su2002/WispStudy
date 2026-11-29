//! A section's text changed in the library while the editor held another: the two put together.
//!
//! The window saves the section being written with every key (`Store::save_typed`), and a round of 共享文件夹 or of
//! the group's server puts another's changes into the same section on a connection of its own meanwhile
//! (`share::replay`). Saving the editor's text as it stands would put back the words those changes replaced and take
//! away what they added, and the records would say this person did it, to everyone at the next round. So three texts
//! are put together (`merge3`): what the editor last had in common with the library (the base), the editor's text
//! (this side's, `mine`) and the library's (the other side's, `theirs`).
//!
//! Each side is compared with the base paragraph by paragraph, and inside the paragraphs that were changed word by
//! word (Myers' shortest way, `hunks`), so a paragraph broken in two or two joined is a line break put in or taken out,
//! and two changes in one paragraph are two. Every change of one side that no change of the other meets is made; a
//! paragraph one side took out and put in again elsewhere takes the other's changes of it along (`follow_moves`).
//! Where the two meet on the same words and say otherwise, `Meet` decides: a text being saved keeps the editor's
//! words, and the other's wait beside them in 批注 as a proposal (design rule 81, `Merged::met`); a text Undo goes
//! back to keeps the library's, so going back never takes the other's words out. Words only one side took out, where
//! the other changed them, stand as changed: a removal is only a remark. More in `docs/dev/core.md`.
//!
//! `edits` and `moved` are what the editor is given instead of a new text, so the caret, the selection and Undo stay
//! with their words.

use crate::changes;
use crate::comment::{self, Comment};
use crate::model::new_id;
use crate::roundtrip;
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;
use std::ops::Range;

/// Past this many steps apart two runs of lines or words are compared no further: what lies between their same
/// head and tail is one change.
const LIMIT: isize = 1000;

/// How alike a line taken out and one put in elsewhere must be to be the same line moved (`changes::alike`).
const MOVED: f64 = 0.6;

/// A stretch of the base one side replaced: its bytes, and what stands there instead.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hunk {
    start: usize,
    end: usize,
    text: String,
}

/// The text with the line breaks a Windows file carries as the editor holds it (`TextInput::set_text`).
pub fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Han, kana and hangul: written without spaces, each character is a word of its own here.
fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ac00}'..='\u{d7af}' | '\u{20000}'..='\u{2ffff}')
}

/// A line's words and what is between them: a run of letters or digits, a run of spaces, a line break, each Han,
/// kana or hangul character, each other character.
fn tokens(text: &str) -> Vec<&str> {
    let class = |c: char| if c == '\n' { 0 } else if c.is_whitespace() { 1 } else if cjk(c) { 2 } else if c.is_alphanumeric() { 3 } else { 4 };
    let (mut out, mut start, mut last) = (vec![], 0, None);
    for (at, c) in text.char_indices() {
        let now = class(c);
        if let Some(was) = last && !(was == now && (now == 1 || now == 3)) {
            out.push(&text[start..at]);
            start = at;
        }
        last = Some(now);
    }
    if start < text.len() { out.push(&text[start..]) }
    out
}

/// Where each piece starts, and the end.
fn starts(pieces: &[&str]) -> Vec<usize> {
    let mut out = Vec::with_capacity(pieces.len() + 1);
    let mut at = 0;
    out.push(0);
    for piece in pieces {
        at += piece.len();
        out.push(at);
    }
    out
}

/// The places two runs of pieces have the same piece at, in order, along the shortest way from one to the other
/// (Myers); none when that is more than `LIMIT` steps.
fn matched(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = n + m;
    let at = |k: isize| (k + max + 1) as usize;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    // What `v` held before each step, from diagonal -(d + 1) to d + 1: enough to find the way back.
    let mut trace: Vec<Vec<isize>> = vec![];
    let mut end = None;
    'search: for d in 0..=max.min(LIMIT) {
        trace.push(v[at(-d - 1)..=at(d + 1)].to_vec());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) { v[at(k + 1)] } else { v[at(k - 1)] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                end = Some(d);
                break 'search;
            }
            k += 2;
        }
    }
    let end = end?;
    let (mut same, mut x, mut y) = (vec![], n, m);
    for d in (0..=end).rev() {
        let before = &trace[d as usize];
        let get = |k: isize| before[(k + d + 1) as usize];
        let k = x - y;
        let back = if k == -d || (k != d && get(k - 1) < get(k + 1)) { k + 1 } else { k - 1 };
        let (px, py) = (get(back), get(back) - back);
        while x > px && y > py {
            x -= 1;
            y -= 1;
            same.push((x as usize, y as usize));
        }
        (x, y) = (px, py);
    }
    same.reverse();
    Some(same)
}

/// Where two runs of pieces differ, in order: pairs of ranges of places, the pieces between them the same.
fn runs(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if x.is_empty() && y.is_empty() { return vec![] }
    let whole = vec![(head..head + x.len(), head..head + y.len())];
    if x.is_empty() || y.is_empty() { return whole }
    let Some(same) = matched(x, y) else { return whole };
    let (mut out, mut i, mut j) = (vec![], 0, 0);
    for (p, q) in same.into_iter().chain(std::iter::once((x.len(), y.len()))) {
        if p > i || q > j { out.push((head + i..head + p, head + j..head + q)) }
        (i, j) = (p + 1, q + 1);
    }
    out
}

/// Of two runs of a line's pieces compared (`runs`), whether the one was changed into the other rather than
/// replaced by it: at least half their words stand in both (Dice). Replaced ones are one change, which
/// `follow_moves` reads for paragraphs moved.
fn related(a: &[&str], b: &[&str], differ: &[(Range<usize>, Range<usize>)]) -> bool {
    let words = |pieces: &[&str]| pieces.iter().filter(|piece| piece.chars().next().is_some_and(char::is_alphanumeric)).count();
    let (all_a, all_b) = (words(a), words(b));
    let kept = all_a - differ.iter().map(|(from, _)| words(&a[from.clone()])).sum::<usize>();
    4 * kept >= all_a + all_b
}

/// A text cut into paragraphs: a run of lines with words in them and the empty lines after it. Empty lines are no
/// paragraphs of their own: one would tie a paragraph broken in two to the wrong half.
fn paragraphs(text: &str) -> Vec<&str> {
    let (mut out, mut start, mut at, mut after_blank) = (vec![], 0, 0, false);
    for line in text.split_inclusive('\n') {
        let blank = line.trim().is_empty();
        if !blank && after_blank && at > start {
            out.push(&text[start..at]);
            start = at;
        }
        after_blank = blank;
        at += line.len();
    }
    if start < text.len() { out.push(&text[start..]) }
    out
}

/// How `new` differs from `old`, in bytes of `old`: the paragraphs that differ, and inside those that are related
/// the words that do.
fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    if old == new { return vec![] }
    let (a, b) = (paragraphs(old), paragraphs(new));
    let (sa, sb) = (starts(&a), starts(&b));
    // Paragraphs are the same by their words: the last one has no empty line after it, wherever it went.
    let (ka, kb): (Vec<&str>, Vec<&str>) = (a.iter().map(|p| p.trim_end()).collect(), b.iter().map(|p| p.trim_end()).collect());
    let mut out = vec![];
    let (mut i, mut j) = (0, 0);
    let found = runs(&ka, &kb);
    for (ra, rb) in found.iter().cloned().chain(std::iter::once((a.len()..a.len(), b.len()..b.len()))) {
        // The same words with other space after them: that space.
        for (p, q) in (i..ra.start).zip(j..rb.start) {
            if a[p] != b[q] {
                let (was, now) = (&a[p][ka[p].len()..], &b[q][kb[q].len()..]);
                let (x, y) = differ(was, now);
                let at = sa[p] + ka[p].len();
                out.push(Hunk { start: at + x.start, end: at + x.end, text: now[y].to_string() });
            }
        }
        (i, j) = (ra.end, rb.end);
        if ra.is_empty() && rb.is_empty() { continue }
        let (from, to) = (sa[ra.start]..sa[ra.end], sb[rb.start]..sb[rb.end]);
        // One paragraph changed where it stands is compared word by word however much changed: nothing moved there.
        if let Some(words) = refined(old, new, from.clone(), to.clone(), ra.len() == 1 && rb.len() == 1) {
            out.extend(words);
            continue;
        }
        // Not one changed into the other as a whole: paragraph by paragraph, in order, each changed one with the
        // one it was made of, the others taken out or put in whole (as `changes::diff` pairs blocks).
        let mut p = ra.start;
        for q in rb.clone() {
            let made_of = (p..ra.end).find_map(|k| refined(old, new, sa[k]..sa[k + 1], sb[q]..sb[q + 1], false).map(|words| (k, words)));
            match made_of {
                Some((k, words)) => {
                    if k > p { out.push(Hunk { start: sa[p], end: sa[k], text: String::new() }) }
                    out.extend(words);
                    p = k + 1;
                }
                None => out.push(Hunk { start: sa[p], end: sa[p], text: b[q].to_string() }),
            }
        }
        if p < ra.end { out.push(Hunk { start: sa[p], end: sa[ra.end], text: String::new() }) }
    }
    // Stretches that touch are one change: a paragraph put in where one is taken out replaced it.
    let mut joined: Vec<Hunk> = vec![];
    for hunk in out {
        match joined.last_mut() {
            Some(last) if last.end == hunk.start => {
                last.end = hunk.end;
                last.text.push_str(&hunk.text);
            }
            _ => joined.push(hunk),
        }
    }
    joined
}

/// The words that differ between `old[from]` and `new[to]` when the one was changed into the other (`related`, or
/// `anyway`); none when one replaced the other.
fn refined(old: &str, new: &str, from: Range<usize>, to: Range<usize>, anyway: bool) -> Option<Vec<Hunk>> {
    let (x, y) = (&old[from.clone()], &new[to]);
    if x.is_empty() || y.is_empty() { return None }
    let (ta, tb) = (tokens(x), tokens(y));
    let differ = runs(&ta, &tb);
    if !anyway && !related(&ta, &tb, &differ) { return None }
    let (pa, pb) = (starts(&ta), starts(&tb));
    Some(differ.into_iter().map(|(qa, qb)| Hunk { start: from.start + pa[qa.start], end: from.start + pa[qa.end], text: y[pb[qb.start]..pb[qb.end]].to_string() }).collect())
}

/// Where two texts differ: the bytes of each from the first letter that differs to the last.
fn differ(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let start = a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map_or(a.len().min(b.len()), |((at, _), _)| at);
    let tail: usize = a[start..].chars().rev().zip(b[start..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    (start..a.len() - tail, start..b.len() - tail)
}

/// A paragraph of a text with words in it (`paragraphs`).
struct Unit<'a> {
    /// Where it begins, empty lines before it with it.
    start: usize,
    /// Where its words begin.
    from: usize,
    /// Its words, without the space around them.
    words: &'a str,
    /// Where it ends, the empty lines after it with it.
    end: usize,
}

fn units(text: &str) -> Vec<Unit<'_>> {
    let mut at = 0;
    paragraphs(text).into_iter().filter_map(|paragraph| {
        let (start, end) = (at, at + paragraph.len());
        at = end;
        let words = paragraph.trim();
        (!words.is_empty()).then(|| Unit { start, from: start + paragraph.len() - paragraph.trim_start().len(), words, end })
    }).collect()
}

/// Paragraphs `mover` took out whole and put in again elsewhere, as they were or changed (`MOVED`): what `other`
/// changed of one of them (its words, or the whole of it) goes with it, put together with how the mover has it there,
/// instead of meeting the taking out. Paragraphs `other` put in before or after it stay where they were put.
fn follow_moves(base: &str, mover: &mut [Hunk], other: &mut Vec<Hunk>, meet: Meet) {
    if mover.len() < 2 || other.is_empty() { return }
    let (mut gone, mut into): (Vec<usize>, Vec<(usize, Range<usize>, String)>) = (vec![], vec![]);
    for unit in units(base) {
        let (from, to) = (unit.from, unit.from + unit.words.len());
        let Some(out) = mover.iter().position(|h| h.start <= from && to <= h.end) else { continue };
        // Still there in the stretch that took it out: no move.
        if units(&mover[out].text).iter().any(|put| put.words == unit.words) { continue }
        // A paragraph put in before or after it, as a paragraph of its own.
        let beside = |h: &Hunk| h.start == h.end && ((h.start <= from && h.text.ends_with('\n')) || h.start >= to && h.text.starts_with('\n') || h.start == unit.end);
        // What the other did to it: changed its words, or took it out.
        let inside: Vec<usize> = (0..other.len()).filter(|&n| !gone.contains(&n) && unit.start <= other[n].start && other[n].end <= unit.end && other[n].start <= to && from <= other[n].end && !beside(&other[n])).collect();
        if inside.is_empty() { continue }
        // Taken out with a paragraph put in just before it: that one stands for it.
        let replaced = inside.iter().any(|&n| other[n].start <= from && to <= other[n].end);
        let stands_for: Vec<usize> = if replaced { (0..other.len()).filter(|&n| !gone.contains(&n) && !inside.contains(&n) && other[n].start == other[n].end && (other[n].start == unit.start || other[n].start == from)).collect() } else { vec![] };
        // Where it went: the paragraph put in elsewhere most like it. One put in beside the stretch that took it
        // out replaced it there.
        let (gone_from, gone_to) = (mover[out].start, mover[out].end);
        let best = mover.iter().enumerate().filter(|(n, h)| *n != out && h.end != gone_from && h.start != gone_from && h.start != gone_to)
            .flat_map(|(n, h)| units(&h.text).into_iter().map(move |put| (n, put.from, put.words)))
            .map(|(n, at, put)| (changes::alike(unit.words, put), n, at, put.to_string()))
            .filter(|(score, ..)| *score >= MOVED).max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, n, at, put)) = best else { continue };
        let mut theirs: Vec<Hunk> = stands_for.iter().chain(&inside).map(|&k| other[k].clone()).collect();
        theirs.sort_by_key(|h| (h.start, h.end));
        let (lo, hi) = (theirs.iter().map(|h| h.start).min().unwrap_or(from).min(from), theirs.iter().map(|h| h.end).max().unwrap_or(to).max(to));
        let changed = apply(base, lo, hi, &theirs);
        into.push((n, at..at + put.len(), merged(unit.words, &put, changed.trim(), meet, false).text));
        gone.extend(inside);
        gone.extend(stands_for);
    }
    if into.is_empty() { return }
    into.sort_by_key(|(n, range, _)| std::cmp::Reverse((*n, range.start)));
    for (n, range, text) in into { mover[n].text.replace_range(range, &text) }
    let mut n = 0;
    other.retain(|_| { n += 1; !gone.contains(&(n - 1)) });
}

/// Words taken out, or put in, that meet the other's stretches only by which of equal spaces they took or where among
/// equal spaces they were put (a word taken out with the space after it, beside a change of that space): moved across
/// those spaces to where they meet none, the text they make the same.
fn slide(base: &str, side: &mut [Hunk], other: &[Hunk]) {
    let meets = |lo: usize, hi: usize| other.iter().any(|t| (t.start < hi && lo < t.end) || (t.start == t.end && lo < t.start && t.start < hi));
    for n in 0..side.len() {
        let hunk = side[n].clone();
        let (out, put) = (hunk.text.is_empty() && hunk.start < hunk.end, hunk.start == hunk.end && !hunk.text.is_empty());
        if !(out || put) || !meets(hunk.start, hunk.end) { continue }
        let (floor, ceiling) = (if n > 0 { side[n - 1].end } else { 0 }, side.get(n + 1).map_or(base.len(), |h| h.start));
        let mut found = None;
        // Back, while the space before is the one it ends with.
        let (mut lo, mut hi, mut text) = (hunk.start, hunk.end, hunk.text.clone());
        while found.is_none() && lo > floor {
            let Some(c) = base[..lo].chars().next_back().filter(|c| c.is_whitespace()) else { break };
            if (if out { base[..hi].chars().next_back() } else { text.chars().next_back() }) != Some(c) { break }
            (lo, hi) = (lo - c.len_utf8(), hi - c.len_utf8());
            if put { text = format!("{c}{}", &text[..text.len() - c.len_utf8()]) }
            if !meets(lo, hi) { found = Some((lo, hi, text.clone())) }
        }
        // On, while the space after is the one it begins with.
        let (mut lo, mut hi, mut text) = (hunk.start, hunk.end, hunk.text.clone());
        while found.is_none() && hi < ceiling {
            let Some(c) = base[hi..].chars().next().filter(|c| c.is_whitespace()) else { break };
            if (if out { base[lo..].chars().next() } else { text.chars().next() }) != Some(c) { break }
            (lo, hi) = (lo + c.len_utf8(), hi + c.len_utf8());
            if put { text = format!("{}{c}", &text[c.len_utf8()..]) }
            if !meets(lo, hi) { found = Some((lo, hi, text.clone())) }
        }
        if let Some((start, end, text)) = found {
            side[n] = Hunk { start, end, text };
            continue;
        }
        // A taking out that meets the other only in spaces at its edge (the empty line before a paragraph taken
        // out, which ends the other's paragraph): those spaces are the other's.
        if !out { continue }
        for t in other {
            let (lo, hi) = (side[n].start.max(t.start), side[n].end.min(t.end));
            if lo >= hi || !base[lo..hi].trim().is_empty() { continue }
            if lo == side[n].start && hi < side[n].end { side[n].start = hi } else if hi == side[n].end && lo > side[n].start { side[n].end = lo }
        }
    }
}

/// The base from `lo` to `hi` with one side's stretches there put in.
fn apply(base: &str, lo: usize, hi: usize, hunks: &[Hunk]) -> String {
    let (mut out, mut at) = (String::new(), lo);
    for hunk in hunks {
        out.push_str(&base[at..hunk.start]);
        out.push_str(&hunk.text);
        at = hunk.end;
    }
    out.push_str(&base[at..hi]);
    out
}

/// Words put in at `at` that are whole paragraphs of their own.
fn whole_lines(base: &str, at: usize, words: &str) -> bool {
    let (starts_line, ends_line) = (at == 0 || base[..at].ends_with('\n'), at == base.len() || base[at..].starts_with('\n'));
    (starts_line && words.ends_with('\n')) || (ends_line && words.starts_with('\n'))
}

/// One side's stretches where they meet the other's, when all they do is put whole paragraphs in (`whole_lines`):
/// those put in where the stretch begins, and the others. None when they take words out or change them.
fn paragraphs_put(base: &str, lo: usize, hunks: &[Hunk]) -> Option<(String, String)> {
    if !hunks.iter().all(|h| h.start == h.end && !h.text.trim().is_empty() && whole_lines(base, h.start, &h.text)) { return None }
    let (before, after): (Vec<&Hunk>, Vec<&Hunk>) = hunks.iter().partition(|h| h.start == lo);
    Some((before.iter().map(|h| h.text.as_str()).collect(), after.iter().map(|h| h.text.as_str()).collect()))
}

/// Paragraphs put after words: on a line of their own, an empty line before them, and none after them at the end of the text.
fn put_after(text: &mut String, paragraphs: &str, at_end: bool) {
    if paragraphs.is_empty() { return }
    if !text.is_empty() && !text.ends_with('\n') && !paragraphs.starts_with('\n') { text.push_str("\n\n") }
    text.push_str(paragraphs);
    if at_end { text.truncate(text.trim_end_matches('\n').len()) }
}

/// Which side's words stay where both changed the same words otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meet {
    /// The editor's, the library's waiting beside them (`Merged::met`): a text being saved. Where the editor only
    /// took words out, the library's stand.
    Mine,
    /// The library's: a text Undo goes back to, which must not take the other's words out.
    Theirs,
}

/// Three texts put together (`merge3`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// Where both changed the same words otherwise and the editor's were kept (`Meet::Mine`).
    pub met: Vec<Met>,
}

/// Words both sides changed otherwise, the editor's kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Met {
    /// The editor's words there, in `Merged::text`.
    pub at: Range<usize>,
    /// The library's words for them.
    pub theirs: String,
    /// Where those stand in the library's text.
    pub theirs_at: usize,
}

/// The editor's text (`mine`) and the library's (`theirs`), each changed from `base`, put together (see the module's note).
pub fn merge3(base: &str, mine: &str, theirs: &str, meet: Meet) -> Merged {
    merged(base, mine, theirs, meet, true)
}

/// `merge3`; `moves`: lines moved take the other's changes along (inside one such line, none are looked for).
fn merged(base: &str, mine: &str, theirs: &str, meet: Meet, moves: bool) -> Merged {
    if theirs == base || mine == theirs { return Merged { text: mine.to_string(), met: vec![] } }
    if mine == base { return Merged { text: theirs.to_string(), met: vec![] } }
    let (mut ours, mut other) = (hunks(base, mine), hunks(base, theirs));
    if moves {
        follow_moves(base, &mut ours, &mut other, meet);
        follow_moves(base, &mut other, &mut ours, match meet { Meet::Mine => Meet::Theirs, Meet::Theirs => Meet::Mine });
    }
    slide(base, &mut ours, &other);
    slide(base, &mut other, &ours);
    let joins = |hunk: &Hunk, lo: usize, hi: usize| hunk.start < hi || (lo == hi && hunk.start == lo && hunk.end == lo);
    let (mut text, mut met, mut pos, mut shift) = (String::new(), vec![], 0, 0isize);
    let (mut i, mut j) = (0, 0);
    while i < ours.len() || j < other.len() {
        let first_ours = j >= other.len() || (i < ours.len() && (ours[i].start, ours[i].end) <= (other[j].start, other[j].end));
        let (lo, mut hi) = if first_ours { (ours[i].start, ours[i].end) } else { (other[j].start, other[j].end) };
        let (i0, j0) = (i, j);
        if first_ours { i += 1 } else { j += 1 }
        loop {
            if i < ours.len() && joins(&ours[i], lo, hi) {
                hi = hi.max(ours[i].end);
                i += 1;
            } else if j < other.len() && joins(&other[j], lo, hi) {
                hi = hi.max(other[j].end);
                j += 1;
            } else {
                break;
            }
        }
        let (mine_words, their_words) = (apply(base, lo, hi, &ours[i0..i]), apply(base, lo, hi, &other[j0..j]));
        text.push_str(&base[pos..lo]);
        let (at, theirs_at) = (text.len(), (lo as isize + shift) as usize);
        shift += their_words.len() as isize - (hi - lo) as isize;
        if j == j0 || mine_words == their_words {
            text.push_str(&mine_words);
        } else if i == i0 {
            text.push_str(&their_words);
        } else if lo == hi && !(mine_words.chars().next_back().is_some_and(char::is_alphanumeric) && their_words.chars().next().is_some_and(char::is_alphanumeric)) {
            // Both put words in at one place and took none out: both stand, the editor's first, so what is being
            // typed goes on where it is typed; unless that would run two words into one.
            text.push_str(&mine_words);
            text.push_str(&their_words);
        } else if let Some(put) = paragraphs_put(base, lo, &other[j0..j]) {
            // The other only put whole paragraphs in among words the editor changed: the editor's change, and the
            // paragraphs beside it.
            text.push_str(&put.0);
            text.push_str(&mine_words);
            put_after(&mut text, &put.1, hi == base.len());
        } else if let Some(put) = paragraphs_put(base, lo, &ours[i0..i]) {
            text.push_str(&put.0);
            text.push_str(&their_words);
            put_after(&mut text, &put.1, hi == base.len());
        } else if meet == Meet::Mine && !mine_words.trim().is_empty() {
            text.push_str(&mine_words);
            met.push(Met { at: at..text.len(), theirs: their_words, theirs_at });
        } else {
            text.push_str(&their_words);
        }
        pos = hi;
    }
    text.push_str(&base[pos..]);
    Merged { text, met }
}

/// The editor's text and the library's put together where a text Undo goes back to is concerned (`Meet::Theirs`).
pub fn merge(base: &str, mine: &str, theirs: &str) -> String {
    merge3(base, mine, theirs, Meet::Theirs).text
}

/// The replacements that make `new` of `old`, in the order of the text, each cut down to the words that differ:
/// bytes of `old`, and the bytes of `new` that stand there instead.
pub fn edits(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let mut shift = 0isize;
    hunks(old, new).into_iter().map(|hunk| {
        let start = (hunk.start as isize + shift) as usize;
        shift += hunk.text.len() as isize - (hunk.end - hunk.start) as isize;
        (hunk.start..hunk.end, start..start + hunk.text.len())
    }).collect()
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

/// Whether a replacement of `edits` meets the stretch `range` (an input method's composition): inside it, or across one of its ends.
pub fn meets(range: &Range<usize>, edits: &[(Range<usize>, Range<usize>)]) -> bool {
    edits.iter().any(|(old, _)| (old.start < range.end && range.start < old.end) || (old.is_empty() && range.start < old.start && old.start < range.end))
}

/// What `Store::save_typed` kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// What the section says now.
    pub text: String,
    /// What the library said instead of the base when it was saved: another's change had come into the section
    /// since the editor last agreed with it, and is in `text` too.
    pub came: Option<String>,
    /// Whose words, where both changed the same words, wait in 批注 beside the editor's (their names).
    pub proposed: Vec<String>,
}

impl Store {
    /// Save what the editor holds of a section, `base` being what it last had in common with the library (the text
    /// it was given or last saved). Another's change that came into the section since is put together with it in the
    /// same write (`merge3`, `Meet::Mine`), so it is neither undone nor recorded as this person's; where both changed
    /// the same words, the editor's stay and the other's wait as a proposal, as a round leaves them (`roundtrip::BOTH`).
    /// A library that already says what the editor says is left as it is: the window wrote it there itself.
    pub fn save_typed(&mut self, section: &str, base: &str, text: &str) -> Result<Typed> {
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        let done = self.save_typed_in(section, &plain(base), &plain(text));
        let ended = self.db.execute_batch(if done.is_ok() { "COMMIT" } else { "ROLLBACK" });
        if ended.is_err() { let _ = self.db.execute_batch("ROLLBACK"); }
        ended?;
        done
    }

    fn save_typed_in(&mut self, section: &str, base: &str, text: &str) -> Result<Typed> {
        let Some(held) = self.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get::<_, String>(0)).optional()? else { bail!("没有这一节：{section}") };
        let stored = plain(&held);
        if stored == base || stored == text {
            if text != held { self.save_section_body(section, text)? }
            return Ok(Typed { text: text.to_string(), came: None, proposed: vec![] });
        }
        let merged = merge3(base, text, &stored, Meet::Mine);
        // Whose words wait beside: read before this write gives the blocks other places.
        let mut waiting = vec![];
        for met in &merged.met {
            if let Some(proposal) = self.proposal_for(section, &stored, &merged.text, met)? { waiting.push(proposal) }
        }
        if merged.text != held { self.save_section_body(section, &merged.text)? }
        // A proposal is this copy's, as a round's are: not recorded, so not sent.
        if !waiting.is_empty() {
            self.db.execute("UPDATE temp.wisp_acting SET quiet = 1", [])?;
            let put: rusqlite::Result<()> = waiting.iter().try_for_each(|proposal| comment::insert_comment(&self.db, proposal));
            self.db.execute("UPDATE temp.wisp_acting SET quiet = 0", [])?;
            put?;
        }
        let mut proposed: Vec<String> = waiting.into_iter().map(|proposal| proposal.author).collect();
        proposed.dedup();
        Ok(Typed { text: merged.text, came: Some(stored), proposed })
    }

    /// The proposal for words both changed: the blocks of `text` the editor's words stand in as the quote, the same
    /// with the library's words as the suggestion, from the member who last wrote the library's block there. None
    /// when that is this person (their own words from elsewhere, an MCP client) or nobody is known.
    fn proposal_for(&self, section: &str, stored: &str, text: &str, met: &Met) -> Result<Option<Comment>> {
        let pieces = changes::pieces(text);
        let (first, last) = match pieces.is_empty() {
            true => (0..text.len(), 0..text.len()),
            false => {
                let first = pieces.iter().position(|r| met.at.start < r.end).unwrap_or(pieces.len() - 1);
                let last = pieces.iter().rposition(|r| r.start < met.at.end.max(met.at.start + 1)).unwrap_or(first).max(first);
                (pieces[first].clone(), pieces[last].clone())
            }
        };
        let (from, to) = (first.start, last.end);
        let quote = text[from..to].trim();
        let suggestion = format!("{}{}{}", &text[from..met.at.start], met.theirs, &text[met.at.end..to]);
        if quote.is_empty() || quote == suggestion.trim() { return Ok(None) }
        // The library's block the other words stand in, and who last wrote it; else whoever else last wrote in the section.
        let ids: Vec<String> = {
            let mut stmt = self.db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
            stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let theirs = changes::pieces(stored);
        let block = theirs.iter().position(|r| met.theirs_at < r.end).unwrap_or(theirs.len().saturating_sub(1));
        let last = changes::ORDER_LAST;
        let by_block: Option<String> = match ids.get(block).filter(|_| ids.len() == theirs.len()) {
            Some(id) => self.db.query_row(&format!("SELECT member FROM changes WHERE entity = 'block' AND entity_id = ?1 ORDER BY {last} LIMIT 1"), [id], |r| r.get(0)).optional()?,
            None => None,
        };
        let by_section = || -> Result<Option<String>> { Ok(self.db.query_row(&format!("SELECT member FROM changes WHERE parent = ?1 AND member != ?2 ORDER BY {last} LIMIT 1"), params![section, self.me.member], |r| r.get(0)).optional()?) };
        let Some(member) = (match by_block { Some(member) => Some(member), None => by_section()? }) else { return Ok(None) };
        if member.is_empty() || member == self.me.member { return Ok(None) }
        let author: String = self.db.query_row("SELECT name FROM members WHERE id = ?1", [&member], |r| r.get(0)).optional()?.unwrap_or_default();
        let manuscript: String = self.db.query_row("SELECT manuscript_id FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0))?;
        // Words of theirs only taken out are a remark: the editor's words stay, nothing to put in their place.
        let kind = if met.theirs.trim().is_empty() && suggestion.trim().is_empty() { roundtrip::REMOVE_CHANGED } else { roundtrip::BOTH };
        Ok(Some(Comment { id: new_id("C"), manuscript_id: manuscript, section_id: section.into(), quote: quote.into(), author, origin: comment::MEMBER.into(), suggestion: suggestion.trim().into(), state: comment::OPEN.into(), created_at: now_iso(), member, proposal: kind.into(), ..Default::default() }))
    }

    /// How far the records that came from other devices go (their row in `changes`): what a window has read from elsewhere.
    pub fn others_mark(&self) -> Result<i64> {
        Ok(self.db.query_row("SELECT COALESCE(MAX(rowid), 0) FROM changes WHERE device != ?1", [&self.me.device], |r| r.get(0))?)
    }

    /// The sections records from other devices changed after `mark` (`others_mark`).
    pub fn others_since(&self, mark: i64) -> Result<BTreeSet<String>> {
        let mut stmt = self.db.prepare("SELECT DISTINCT CASE entity WHEN 'section' THEN entity_id ELSE parent END FROM changes WHERE rowid > ?1 AND device != ?2 AND entity IN ('section', 'block')")?;
        Ok(stmt.query_map(params![mark, self.me.device], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{ADD, Me, SET};
    use crate::model::Paper;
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

    /// What Ann's records say she did to the blocks after she first wrote them: (op, before, after) by their words.
    fn hers(ann: &Store, manuscript: &str) -> Vec<(String, String, String)> {
        ann.manuscript_changes(manuscript).unwrap().into_iter().filter(|change| change.member == "U-ann" && change.entity == changes::BLOCK && change.op != ADD)
            .map(|change| (change.op, changes::key(change.before.as_deref().unwrap_or_default()).to_string(), changes::key(change.after.as_deref().unwrap_or_default()).to_string())).collect()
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
        assert_eq!((kept.text.as_str(), kept.came.as_deref(), kept.proposed.len()), (both, Some(bens), 0));
        assert_eq!(body(&ann, &intro), both);
        // Her records since she wrote the three paragraphs say the first one, nothing of Ben's put back or taken away.
        // (Saved as the editor had it, they said she set his paragraph back and removed his new one.)
        assert_eq!(hers(&ann, &manuscript), vec![(SET.to_string(), "Roots sense water.".to_string(), "Roots sense water and salt.".to_string())]);
        // The next round takes all three to Ben.
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &intro), both);
    }

    #[test]
    fn the_same_words_changed_on_both_sides_keep_the_editors_and_the_others_wait_in_comments() {
        let (mut ann, mut ben, manuscript, intro, _) = shared();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought alters branching, says Ben.\n\nThe question is open.").unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        // Ann, before her window read his change, changed the same word otherwise.
        let kept = ann.save_typed(&intro, WAS, "Roots sense water.\n\nDrought shapes branching.\n\nThe question is open.").unwrap();
        // Hers stays where she wrote it; what he added beside it stands too.
        assert_eq!(kept.text, "Roots sense water.\n\nDrought shapes branching, says Ben.\n\nThe question is open.");
        assert_eq!(kept.proposed, vec!["Ben".to_string()]);
        let waiting: Vec<_> = ann.comments(&manuscript).unwrap().into_iter().filter(|c| c.origin == comment::MEMBER).collect();
        assert_eq!(waiting.len(), 1);
        let card = &waiting[0];
        assert_eq!((card.quote.as_str(), card.suggestion.as_str(), card.member.as_str(), card.author.as_str(), card.proposal.as_str()), ("Drought shapes branching, says Ben.", "Drought alters branching, says Ben.", "U-ben", "Ben", roundtrip::BOTH));
        // The card is this copy's: nothing of it is sent.
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert!(ben.comments(&manuscript).unwrap().iter().all(|c| c.origin != comment::MEMBER));
        // 忽略 records the block as hers, as after a round's proposal.
        ann.keep_mine(card).unwrap();
    }

    #[test]
    fn a_round_that_brought_nothing_for_the_section_leaves_the_editor_alone() {
        let (mut ann, mut ben, manuscript, intro, paper) = shared();
        let mark = ann.others_mark().unwrap();
        // Ben tags the paper and writes in another section of the manuscript.
        let mut record = ben.get_paper(&paper).unwrap();
        record.tags = vec!["roots".into()];
        ben.save_paper(&mut record).unwrap();
        let methods = ben.manuscripts().unwrap().into_iter().find(|m| m.id == manuscript).unwrap().sections[1].id.clone();
        ben.save_section_body(&methods, "Ben's methods.").unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert!(synced.received > 0 && synced.theirs > 0, "{synced:?}");
        // What came is about Methods, as the records from his device say.
        assert_eq!(ann.others_since(mark).unwrap(), BTreeSet::from([methods.clone()]));
        assert!(ann.others_since(ann.others_mark().unwrap()).unwrap().is_empty());
        // The section Ann has on show says what her editor was given: nothing to take, nothing written.
        let kept = ann.save_typed(&intro, WAS, WAS).unwrap();
        assert_eq!(kept, Typed { text: WAS.into(), came: None, proposed: vec![] });
        let typed = format!("{WAS} Still.");
        assert_eq!(ann.save_typed(&intro, WAS, &typed).unwrap().came, None);
        assert_eq!(body(&ann, &methods), "Ben's methods.");
    }

    #[test]
    fn what_the_window_wrote_itself_is_no_change_from_elsewhere() {
        let (mut ann, _, _, intro, _) = shared();
        // A tool of the window's wrote the section; the editor then took the same words.
        let tool = format!("{WAS}\n\nThe assistant adds this.");
        ann.save_section_body(&intro, &tool).unwrap();
        assert_eq!(ann.save_typed(&intro, WAS, &tool).unwrap().came, None);
        // A library holding Windows line breaks says the same as the editor, which holds none.
        ann.save_section_body(&intro, &tool.replace('\n', "\r\n")).unwrap();
        assert_eq!(ann.save_typed(&intro, &tool, &tool).unwrap().came, None);
        assert_eq!(body(&ann, &intro), tool);
        // A section another took away cannot be saved into.
        ann.db.execute("DELETE FROM manuscript_sections WHERE id = ?1", [&intro]).unwrap();
        assert!(ann.save_typed(&intro, WAS, "x").is_err());
    }

    #[test]
    fn a_line_broken_or_joined_takes_the_others_change_once() {
        // Backspace at the start of a line joins it to the one before; the other changed the second.
        assert_eq!(merge3("R.\nD changes.\nEnd.", "R.D changes.\nEnd.", "R.\nD alters.\nEnd.", Meet::Mine).text, "R.D alters.\nEnd.");
        assert_eq!(merge3("Roots sense water.\n\nDrought changes branching.", "Roots sense water. Drought changes branching.", "Roots sense water.\n\nDrought alters branching.", Meet::Mine).text, "Roots sense water. Drought alters branching.");
        // Enter in the middle of a paragraph breaks it in two.
        assert_eq!(merge3("Roots sense water. Drought changes branching.\nEnd.", "Roots sense water.\n Drought changes branching.\nEnd.", "Roots sense water. Drought alters branching.\nEnd.", Meet::Mine).text, "Roots sense water.\n Drought alters branching.\nEnd.");
        // A text Undo goes back to, before the break, with the other's change in the second half.
        assert_eq!(merge("Roots sense water.\n\nDrought changes branching.", "Roots sense water. Drought changes branching.", "Roots sense water.\n\nDrought alters branching."), "Roots sense water. Drought alters branching.");
    }

    #[test]
    fn changes_in_one_paragraph_that_stand_apart_are_all_made() {
        // Two of the editor's on either side of the other's.
        assert_eq!(merge3("Alpha beta gamma delta epsilon.", "Alphaa beta gamma delta epsilonn.", "Alpha beta GAMMA delta epsilon.", Meet::Mine).text, "Alphaa beta GAMMA delta epsilonn.");
        assert_eq!(merge3("Roots sense water in dry soil.\n\nNext.", "Most roots sense water in dry soil.\n\nNext.", "Roots sense water in dry, sandy soil.\n\nNext.", Meet::Mine).text, "Most roots sense water in dry, sandy soil.\n\nNext.");
        assert_eq!(merge3("根感知水分。\n\n下一段。", "多数根感知水分。\n\n下一段。", "根感知土壤水分。\n\n下一段。", Meet::Mine).text, "多数根感知土壤水分。\n\n下一段。");
        // Lines of a list.
        assert_eq!(merge3("- a\n- b\n- c", "- a\n- b, mine\n- c", "- a, theirs\n- b\n- c", Meet::Mine).text, "- a, theirs\n- b, mine\n- c");
        // The same paragraph, each another copy of it.
        assert_eq!(merge3("Same.\n\nSame.\n\nEnd.", "Same.\n\nSame!\n\nEnd.", "Same.\n\nSame.\n\nEnd, theirs.", Meet::Mine).text, "Same.\n\nSame!\n\nEnd, theirs.");
        assert_eq!(merge3("Same.\n\nX.\n\nSame.", "Same.\n\nX.\n\nSame, mine.", "Same, theirs.\n\nX.\n\nSame.", Meet::Mine).text, "Same, theirs.\n\nX.\n\nSame, mine.");
    }

    #[test]
    fn where_both_changed_the_same_words_meet_decides() {
        let (base, mine, theirs) = ("Roots feel water.", "Roots sense water.", "Roots detect water.");
        let kept = merge3(base, mine, theirs, Meet::Mine);
        assert_eq!(kept.text, mine);
        assert_eq!(kept.met, vec![Met { at: 6..11, theirs: "detect".into(), theirs_at: 6 }]);
        assert_eq!(merge3(base, mine, theirs, Meet::Theirs), Merged { text: theirs.into(), met: vec![] });
        // Both went on at the end of one paragraph, taking nothing out: both stand, the editor's first.
        assert_eq!(merge3("Roots sense water.", "Roots sense water. Mine", "Roots sense water. Theirs", Meet::Mine), Merged { text: "Roots sense water. Mine Theirs".into(), met: vec![] });
        // Words the editor only took out, where the other changed them, stand as changed.
        assert_eq!(merge3("A one.\n\nB two.", "", "A one.\n\nB two, theirs.", Meet::Mine), Merged { text: "A one.\n\nB two, theirs.".into(), met: vec![] });
        // A paragraph the other took out that the editor changed stays, beside a remark.
        let kept = merge3("A.\n\nB.\n\nC.", "A.\n\nB!\n\nC.", "A.\n\nC.", Meet::Mine);
        assert_eq!((kept.text.as_str(), kept.met.len()), ("A.\n\nB!\n\nC.", 1));
        assert_eq!(merge("A.\n\nB.\n\nC.", "A.\n\nB!\n\nC.", "A.\n\nC."), "A.\n\nC.");
        // Paragraphs both put in at one place both stand.
        assert_eq!(merge3("A one.\n\nB two.", "A one.\n\nB two.\n\nMine.", "A one.\n\nB two.\n\nTheirs.", Meet::Mine).text, "A one.\n\nB two.\n\nMine.\n\nTheirs.");
    }

    #[test]
    fn a_paragraph_moved_takes_the_others_change_along() {
        // The other moved the last paragraph to the top; the editor changed the first. Nothing is added at the end.
        assert_eq!(merge3("A one.\n\nB two.\n\nC three.", "A one!\n\nB two.\n\nC three.", "C three.\n\nA one.\n\nB two.", Meet::Mine).text, "C three.\n\nA one!\n\nB two.");
        // The editor moved a paragraph the other changed: the change goes with it, the paragraph is there once.
        let base = "First paragraph here.\n\nSecond one is this.\n\nThird is last.";
        let mine = "Second one is this.\n\nFirst paragraph here.\n\nThird is last.";
        let theirs = "First paragraph here, theirs.\n\nSecond one is this.\n\nThird is last.";
        assert_eq!(merge3(base, mine, theirs, Meet::Mine).text, "Second one is this.\n\nFirst paragraph here, theirs.\n\nThird is last.");
        // Moved, then changed where it went; the other changed it where it was.
        let mine = "Second one is this.\n\nThird is last.\n\nFirst paragraph here, and more.";
        assert_eq!(merge(base, mine, theirs), "Second one is this.\n\nThird is last.\n\nFirst paragraph here, and more, theirs.");
    }

    #[test]
    fn the_others_spaces_and_line_breaks_stay() {
        assert_eq!(merge3("A one.\n\nB two.", "A one, mine.\n\nB two.", "A one.\n\n\n\nB two.  ", Meet::Mine).text, "A one, mine.\n\n\n\nB two.  ");
        // An Enter typed after the first paragraph while the other changed it.
        assert_eq!(merge3("A one.\n\nB two.", "A one.\n\n\n\nB two.", "A one, theirs.\n\nB two.", Meet::Mine).text, "A one, theirs.\n\n\n\nB two.");
        assert_eq!(merge3("A one.", "A one. ", "A one.\n\nB two.", Meet::Mine).text, "A one. \n\nB two.");
    }

    #[test]
    fn edits_keep_the_places_of_the_words_around_them() {
        let (old, new) = ("Roots sense water.\n\nDrought changes branching.\n\nThe end.", "Roots sense water.\n\nDrought changes the branching of roots.\n\nThe end, says Ben.");
        let edits = edits(old, new);
        let mut made = old.to_string();
        for (from, to) in edits.iter().rev() { made.replace_range(from.clone(), &new[to.clone()]) }
        assert_eq!(made, new);
        // A caret in the first paragraph stays; one after a change moves with its words; one in replaced words goes after them.
        let at = |words: &str| old.find(words).unwrap();
        assert_eq!(moved(5, &edits), 5);
        assert_eq!(&new[moved(at("The end"), &edits)..][..7], "The end");
        assert_eq!(&new[moved(at("branching") + 1, &edits)..][..8], "ranching");
        assert_eq!(moved(old.len(), &edits), new.len());
        assert!(super::edits(old, old).is_empty());
        // A composition the change reaches into, or one it stands beside.
        assert!(meets(&(at("changes")..at("branching") + 3), &edits) && !meets(&(0..5), &edits) && !meets(&(at("changes")..at("changes") + 3), &edits));
    }

    /// A few-line generator of numbers, the same for the same seed.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n.max(1)
        }
    }

    fn words_of(text: &str) -> Vec<Range<usize>> {
        let (mut out, mut start) = (vec![], None);
        for (at, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => { out.push(from..at); start = None }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn a_step_saved_over_another_change_keeps_every_word_of_both_once() {
        for seed in 0..3000u64 {
            let mut dice = Dice(seed * 104729 + 7);
            let base = (0..5).map(|p| (0..4).map(|w| format!("w{}", p * 4 + w)).collect::<Vec<_>>().join(" ") + ".").collect::<Vec<_>>().join(if dice.below(3) == 0 { "\n" } else { "\n\n" });
            let words = words_of(&base);
            let word = words[dice.below(words.len())].clone();
            // One step of the editor's, as the race leaves it: a word put in or replaced, a paragraph broken or joined, one moved.
            let mine = match dice.below(5) {
                0 => format!("{}a1 {}", &base[..word.start], &base[word.start..]),
                1 => format!("{}a1{}", &base[..word.start], &base[word.end..]),
                2 if base[..word.start].ends_with(' ') => format!("{}\n\n{}", &base[..word.start - 1], &base[word.start..]),
                3 => match base.match_indices("\n\n").map(|(at, _)| at).nth(dice.below(4)) { Some(at) => format!("{} {}", &base[..at], &base[at + 2..]), None => base.clone() },
                _ => {
                    let mut paragraphs: Vec<&str> = base.split("\n\n").collect();
                    let moved = paragraphs.remove(dice.below(paragraphs.len()));
                    paragraphs.insert(dice.below(paragraphs.len() + 1), moved);
                    paragraphs.join("\n\n")
                }
            };
            // The other's: two words of his, and a paragraph of his.
            let mut theirs = base.clone();
            for b in 1..=2 {
                let words: Vec<_> = words_of(&theirs).into_iter().filter(|w| theirs[w.clone()].starts_with('w')).collect();
                let word = words[dice.below(words.len())].clone();
                theirs = format!("{}b{b}{}", &theirs[..word.start], &theirs[word.end..]);
            }
            let breaks: Vec<usize> = std::iter::once(theirs.len()).chain(theirs.match_indices("\n\n").map(|(at, _)| at)).collect();
            let at = breaks[dice.below(breaks.len())];
            theirs = format!("{}\n\nb3 b4.{}", &theirs[..at], &theirs[at..]);
            for meet in [Meet::Mine, Meet::Theirs] {
                let merged = merge3(&base, &mine, &theirs, meet);
                let said: Vec<&str> = words_of(&merged.text).into_iter().map(|w| &merged.text[w]).collect();
                let why = format!("seed {seed}, {meet:?}: {:?} (base {base:?}, mine {mine:?}, theirs {theirs:?})", merged.text);
                let mut seen = std::collections::HashSet::new();
                for word in &said { assert!(seen.insert(*word), "{word} twice: {why}") }
                // His words are in the text, or in a proposal beside the editor's words.
                for b in ["b1", "b2", "b3", "b4"] { assert!(said.contains(&b) || merged.met.iter().any(|met| met.theirs.contains(b)), "{b} lost: {why}") }
                if meet == Meet::Theirs { assert!(merged.met.is_empty()) }
            }
        }
    }

    #[test]
    fn far_apart_texts_are_one_change() {
        // Past the limit of steps the middle is one stretch, and the merge still makes the other's change.
        let base: String = (0..3000).map(|n| format!("w{n} ")).collect();
        let mine: String = (0..3000).map(|n| if n % 2 == 0 { format!("m{n} ") } else { format!("w{n} ") }).collect();
        let theirs = format!("{base}tail");
        assert_eq!(merge3(&base, &mine, &theirs, Meet::Mine).text, format!("{mine}tail"));
    }
}
