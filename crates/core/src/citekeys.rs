//! 引用键 in a shared library (共享文件夹, `wisp serve`): a key a manuscript cites, `[@Zhang2021]`, names the same
//! paper in every copy, though each copy gives its papers keys by itself.
//!
//! A copy's keys (`cite::Index`) are the keys kept from earlier citations, then the rest in the order the papers came
//! in; two copies differ in that order and in what they hold (each person's inbox, what has not come yet), so one
//! derived key can be two papers. Nobody's key wins and no text is written anew. Instead:
//!
//! - Every record that carries words a citation can stand in (a block's, a comment's quote, suggestion and remark, a
//!   removed section's text: `texts`) says what each key they cite named where it was written (`Change::keys`: the
//!   key → the paper, by that copy's id; `meant`). A key that named no paper there is left out.
//! - A copy reads another's record in its own keys (`translated`), once the papers it cites are here (`awaited`): a
//!   key that names here the paper it named there, or names nothing here, stays as it is; else it is written as this
//!   copy cites that paper, or, for a paper deleted here for good, as a key free here (`<key>-2`, which no paper is
//!   ever given). Whatever it is written as is held to that paper from then on (`cite_held`, read with the kept keys:
//!   `kept`), so a later paper never takes it.
//! - A shared copy holds the keys of what it writes too, as it records them (`hold_meant`), and of everything written
//!   before it was shared, as its records say they were written (`hold_written`): a key is what it named when it went,
//!   whatever comes or goes after. The writes that can move a key settle first, so what was typed is recorded as it read.
//! - Words compared with this copy's (a block's words before another's change, a section they removed) are the same
//!   when they cite the same papers by other keys (`same`).
//!
//! A copy that is not shared never holds a key for what is typed: its records say what their keys name, and nothing
//! else. A paper is shown by the key last given it (`kept`, `cite::HELD`); giving a paper a key of its own (`keep`,
//! what `Store::keep_cite_key` does) holds the key it had first, so no other paper's key moves (`cite::Index` gives the
//! next paper the place a kept one leaves).

use crate::changes::{BLOCK, COMMENT, Change, MOVE, REMOVE, SECTION, SET};
use crate::cite::{self, Index};
use crate::model::Paper;
use crate::time::now_iso;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const SCHEMA: &str = r#"
-- A key a shared copy's records use, held to the paper it named (`citekeys`): read with the kept keys, so it names
-- that paper whatever comes or goes. Never a key `cite_keys` holds; the paper may not have come yet.
CREATE TABLE IF NOT EXISTS cite_held (
    key TEXT PRIMARY KEY NOT NULL COLLATE NOCASE,
    paper_id TEXT NOT NULL,
    made_at TEXT NOT NULL
);
"#;

/// The fields of a comment's row a citation can stand in.
const COMMENT_TEXTS: [&str; 3] = ["quote", "suggestion", "body"];

/// The kept keys and the held ones, the kept first where both have a key: key → the paper as this copy has it
/// (another copy's id of a paper held here under its own leads to this one's). What `cite::Index` reads
/// (`Store::cite_keys`). A paper is shown by the key last given it (`cite_keys`, newest): its other keys, and the
/// held ones, name it with `cite::HELD` before its id.
pub(crate) fn kept(db: &Connection) -> Result<BTreeMap<String, String>> {
    let read = |table: &str| -> Result<Vec<(String, String)>> {
        let mut stmt = db.prepare(&format!("SELECT key, COALESCE((SELECT ours FROM share_aliases WHERE entity = 'paper' AND theirs = {table}.paper_id), paper_id) FROM {table} ORDER BY made_at DESC, rowid DESC"))?;
        Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    };
    let kept = read("cite_keys")?;
    let taken: BTreeSet<String> = kept.iter().map(|(key, _)| key.to_lowercase()).collect();
    let mut out: BTreeMap<String, String> = read("cite_held")?.into_iter().filter(|(key, _)| !taken.contains(&key.to_lowercase())).map(|(key, paper)| (key, format!("{}{paper}", cite::HELD))).collect();
    let mut shown: BTreeSet<String> = BTreeSet::new();
    for (key, paper) in kept {
        let value = if shown.insert(paper.clone()) { paper } else { format!("{}{paper}", cite::HELD) };
        out.insert(key, value);
    }
    Ok(out)
}

/// A kept key's paper without the mark of a key only held.
fn unmarked(paper: &str) -> &str {
    paper.strip_prefix(cite::HELD).unwrap_or(paper)
}

/// A library kept in step with others: through a shared folder, a server, or as the server.
pub(crate) fn shared(db: &Connection) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM share_link) OR EXISTS(SELECT 1 FROM serve_link) OR EXISTS(SELECT 1 FROM serve_devices)", [], |r| r.get(0))?)
}

/// The texts of a record a citation can stand in, those of before it and those of after it.
pub(crate) fn texts(change: &Change) -> (Vec<String>, Vec<String>) {
    let fields = |value: Option<&str>, names: &[&str]| -> Vec<String> {
        let Some(row) = value.and_then(|text| serde_json::from_str::<Value>(text).ok()) else { return vec![] };
        names.iter().filter_map(|name| row.get(*name).and_then(Value::as_str).map(str::to_string)).collect()
    };
    let plain = |value: &Option<String>| value.iter().cloned().collect::<Vec<_>>();
    match (change.entity.as_str(), change.op.as_str()) {
        (BLOCK, MOVE) => (vec![], vec![]),
        (BLOCK, _) => (plain(&change.before), plain(&change.after)),
        (COMMENT, SET) if COMMENT_TEXTS.contains(&change.field.as_str()) => (plain(&change.before), plain(&change.after)),
        (COMMENT, SET) => (vec![], vec![]),
        (COMMENT, _) => (fields(change.before.as_deref(), &COMMENT_TEXTS), fields(change.after.as_deref(), &COMMENT_TEXTS)),
        (SECTION, REMOVE) => (fields(change.before.as_deref(), &["body"]), vec![]),
        _ => (vec![], vec![]),
    }
}

/// The record with each of its texts (`texts`) made anew by `made`.
fn rewritten(change: &Change, made: &mut impl FnMut(&str) -> Result<String>) -> Result<Change> {
    let mut out = change.clone();
    let mut fields = |value: &mut Option<String>, names: &[&str]| -> Result<()> {
        let Some(mut row) = value.as_deref().and_then(|text| serde_json::from_str::<Value>(text).ok()) else { return Ok(()) };
        let mut changed = false;
        for name in names {
            let Some(text) = row.get(*name).and_then(Value::as_str) else { continue };
            let now = made(text)?;
            if now != text { row[*name] = Value::String(now); changed = true }
        }
        if changed { *value = Some(row.to_string()) }
        Ok(())
    };
    match (change.entity.as_str(), change.op.as_str()) {
        (BLOCK, MOVE) => {}
        (BLOCK, _) => {
            if let Some(text) = &change.before { out.before = Some(made(text)?) }
            if let Some(text) = &change.after { out.after = Some(made(text)?) }
        }
        (COMMENT, SET) if COMMENT_TEXTS.contains(&change.field.as_str()) => {
            if let Some(text) = &change.before { out.before = Some(made(text)?) }
            if let Some(text) = &change.after { out.after = Some(made(text)?) }
        }
        (COMMENT, SET) => {}
        (COMMENT, _) => {
            fields(&mut out.before, &COMMENT_TEXTS)?;
            fields(&mut out.after, &COMMENT_TEXTS)?;
        }
        (SECTION, REMOVE) => fields(&mut out.before, &["body"])?,
        _ => {}
    }
    Ok(out)
}

/// The keys a text cites, as written.
fn cited(text: &str) -> Vec<&str> {
    cite::keys_in(text).into_iter().map(|range| &text[range]).collect()
}

/// A record's map (`Change::keys`) read by a key as written: its letters compared without their case.
fn lookup<'a>(keys: &'a BTreeMap<String, String>, key: &str) -> Option<&'a String> {
    keys.get(key).or_else(|| keys.iter().find(|(said, _)| said.eq_ignore_ascii_case(key)).map(|(_, paper)| paper))
}

/// The years a key can be of, as `cite::Index` makes keys: its base ends with the year (or with `-nd`, `None`, for a
/// paper without one), and a letter or `-n` after it tells papers of one base apart. Every run of the digits it ends
/// with is a year it could be, so a name that ends with digits is never missed. Empty: no paper is given this key.
fn years(key: &str) -> Vec<Option<i64>> {
    let mut bases = vec![key];
    if let Some(stripped) = key.strip_suffix(|c: char| c.is_ascii_alphabetic()) { bases.push(stripped) }
    if let Some((base, n)) = key.rsplit_once('-') && !n.is_empty() && (n.bytes().all(|b| b.is_ascii_digit()) || n.len() == 1) { bases.push(base) }
    let mut out: Vec<Option<i64>> = vec![];
    for base in bases {
        if base.to_ascii_lowercase().ends_with("-nd") {
            if !out.contains(&None) { out.push(None) }
            continue;
        }
        let digits = base.len() - base.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        for from in (base.len() - digits.min(9))..base.len() {
            if let Ok(year) = base[from..].parse::<i64>() && !out.contains(&Some(year)) { out.push(Some(year)) }
        }
    }
    out
}

/// What keys name in this copy, as `cite::Index` reads them from the kept keys and the papers, but reading only the
/// papers a key can be of (`years`): never the whole library, so a settling that meets a key no paper has costs one
/// small read.
pub(crate) struct Here<'a> {
    db: &'a Connection,
    /// As `kept` gives them, marks and all: what the index of the papers read is made with.
    kept: Option<BTreeMap<String, String>>,
    /// Of the kept keys, by the key in lower case: the paper; and the key each paper is shown by, as `cite::Index` shows it.
    lower: HashMap<String, String>,
    shown: HashMap<String, String>,
    loaded: BTreeSet<Option<i64>>,
    papers: Vec<(Paper, bool)>,
    /// Of the papers read: the key in lower case → the paper, and the paper → its key.
    holders: HashMap<String, String>,
    keys: HashMap<String, String>,
    /// What it holds is written (`hold`); else only remembered, for a reading that changes nothing.
    holding: bool,
}

impl<'a> Here<'a> {
    pub(crate) fn new(db: &'a Connection) -> Here<'a> {
        Here { db, kept: None, lower: HashMap::new(), shown: HashMap::new(), loaded: BTreeSet::new(), papers: vec![], holders: HashMap::new(), keys: HashMap::new(), holding: true }
    }

    fn kept(&mut self) -> Result<&BTreeMap<String, String>> {
        if self.kept.is_none() {
            let kept = kept(self.db)?;
            self.lower = kept.iter().map(|(key, paper)| (key.to_lowercase(), unmarked(paper).to_string())).collect();
            for held in [false, true] {
                for (key, paper) in kept.iter().filter(|(_, paper)| paper.starts_with(cite::HELD) == held) { self.shown.entry(unmarked(paper).to_string()).or_insert_with(|| key.clone()); }
            }
            self.kept = Some(kept);
        }
        Ok(self.kept.as_ref().expect("read just now"))
    }

    /// The papers of these years read, and what their keys are made again.
    fn load(&mut self, years: &[Option<i64>]) -> Result<()> {
        let wanted: Vec<Option<i64>> = years.iter().copied().filter(|year| !self.loaded.contains(year)).collect();
        if wanted.is_empty() { return Ok(()) }
        let numbers: Vec<String> = wanted.iter().flatten().map(|year| year.to_string()).collect();
        let mut sql = "SELECT id, title, authors_json, year, first_seen_at, EXISTS(SELECT 1 FROM trashed_papers t WHERE t.paper_id = papers.id) FROM papers WHERE 0".to_string();
        if !numbers.is_empty() { sql.push_str(&format!(" OR year IN ({})", numbers.join(", "))) }
        if wanted.contains(&None) { sql.push_str(" OR year IS NULL") }
        {
            let mut stmt = self.db.prepare(&sql)?;
            let rows = stmt.query_map([], |r| {
                let authors: Vec<String> = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
                Ok((Paper { id: r.get(0)?, title: r.get(1)?, authors: authors.join("; "), year: r.get(3)?, added_at: r.get(4)?, ..Default::default() }, r.get::<_, bool>(5)?))
            })?;
            for row in rows { self.papers.push(row?) }
        }
        self.loaded.extend(wanted);
        // A base is of one year: the keys of these papers are what the whole library's index gives them.
        let kept = self.kept()?.clone();
        let index = Index::new(self.papers.iter().filter(|(_, trashed)| !trashed).map(|(paper, _)| paper), self.papers.iter().filter(|(_, trashed)| *trashed).map(|(paper, _)| paper), &kept);
        self.holders.clear();
        self.keys.clear();
        for (paper, _) in &self.papers {
            let Some(key) = index.key(&paper.id) else { continue };
            self.holders.insert(key.to_lowercase(), paper.id.clone());
            self.keys.insert(paper.id.clone(), key.to_string());
        }
        Ok(())
    }

    /// The paper a key names here (as this copy has it, which may be one no longer here), none when it names none.
    pub(crate) fn names(&mut self, key: &str) -> Result<Option<String>> {
        self.kept()?;
        let lower = key.to_lowercase();
        if let Some(paper) = self.lower.get(&lower) { return Ok(Some(paper.clone())) }
        self.load(&years(key))?;
        Ok(self.holders.get(&lower).cloned())
    }

    /// The key a paper is cited by here; none for a paper not here and kept by no key.
    pub(crate) fn key(&mut self, paper: &str) -> Result<Option<String>> {
        self.kept()?;
        if let Some(key) = self.shown.get(paper) { return Ok(Some(key.clone())) }
        let year: Option<Option<i64>> = self.db.query_row("SELECT year FROM papers WHERE id = ?1", [paper], |r| r.get(0)).optional()?;
        let Some(year) = year else { return Ok(None) };
        self.load(&[year])?;
        Ok(self.keys.get(paper).cloned())
    }

    /// The key is kept or held here.
    fn pinned(&mut self, key: &str) -> Result<bool> {
        self.kept()?;
        Ok(self.lower.contains_key(&key.to_lowercase()))
    }

    /// Hold `key` to `paper` from now on, unless a key of its letters is kept or held already. Only ever a key that
    /// names that paper here now, or names none: no other paper's key moves.
    fn hold(&mut self, key: &str, paper: &str) -> Result<()> {
        if self.pinned(key)? { return Ok(()) }
        if self.holding { self.db.execute("INSERT OR IGNORE INTO cite_held(key, paper_id, made_at) SELECT ?1, ?2, ?3 WHERE NOT EXISTS (SELECT 1 FROM cite_keys WHERE key = ?1)", params![key, paper, now_iso()])?; }
        let ours = self.db.query_row("SELECT ours FROM share_aliases WHERE entity = 'paper' AND theirs = ?1", [paper], |r| r.get::<_, String>(0)).optional()?.unwrap_or_else(|| paper.to_string());
        self.lower.insert(key.to_lowercase(), ours.clone());
        self.shown.entry(ours.clone()).or_insert_with(|| key.to_string());
        if let Some(kept) = self.kept.as_mut() { kept.insert(key.to_string(), format!("{}{ours}", cite::HELD)); }
        Ok(())
    }

    /// The key as the paper it names is given it here, when the letters are the same: what a key typed in another case
    /// is held as, so the paper is shown by its own.
    fn spelled(&mut self, key: &str, paper: &str) -> Result<String> {
        Ok(self.key(paper)?.filter(|given| given.eq_ignore_ascii_case(key)).unwrap_or_else(|| key.to_string()))
    }
}

fn present(db: &Connection, paper: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM papers WHERE id = ?1)", [paper], |r| r.get(0))?)
}

fn ours(db: &Connection, paper: &str) -> Result<String> {
    Ok(db.query_row("SELECT ours FROM share_aliases WHERE entity = 'paper' AND theirs = ?1", [paper], |r| r.get(0)).optional()?.unwrap_or_else(|| paper.to_string()))
}

/// What each key a record's texts cite names here, the record being written here (`Change::keys`): key as written →
/// the paper by this copy's id. A key that names no paper is left out; one that names a paper gone from here that no
/// record of this copy ever brought, so none is on its way anywhere, names `""` (`never`).
pub(crate) fn meant(here: &mut Here, change: &Change) -> Result<BTreeMap<String, String>> {
    let (before, after) = texts(change);
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for text in before.iter().chain(&after) {
        if !text.contains('@') { continue }
        for key in cited(text) {
            if lookup(&out, key).is_some() { continue }
            let Some(paper) = here.names(key)? else { continue };
            let paper = if never(here.db, &paper)? { String::new() } else { paper };
            out.insert(key.to_string(), paper);
        }
    }
    Ok(out)
}

/// A paper not here that no record here ever brought and no other copy's words named: it can never come to anyone
/// (one waiting unrecorded in an inbox, deleted for good before it was shared). What is about it waits for nothing.
fn never(db: &Connection, paper: &str) -> Result<bool> {
    Ok(db.query_row("SELECT NOT EXISTS(SELECT 1 FROM papers WHERE id = ?1) AND NOT EXISTS(SELECT 1 FROM changes WHERE entity = 'paper' AND entity_id = ?1 AND op = 'add') AND NOT EXISTS(SELECT 1 FROM cite_held WHERE paper_id = ?1) AND NOT EXISTS(SELECT 1 FROM share_aliases WHERE entity = 'paper' AND ours = ?1)", [paper], |r| r.get(0))?)
}

/// The papers a record's words cite that are not here and are on their way: it waits for them, so its keys are read
/// as this copy cites those papers once they have come. One deleted here for good, or that will never come, is waited
/// for no more (`settled`).
pub(crate) fn awaited(db: &Connection, change: &Change, settled: impl Fn(&str) -> Result<bool>) -> Result<bool> {
    for paper in change.keys.values().filter(|paper| !paper.is_empty()) {
        let ours = ours(db, paper)?;
        if !present(db, &ours)? && !settled(paper)? && !settled(&ours)? { return Ok(true) }
    }
    Ok(false)
}

/// A folded record's map: what the one held said of the keys its words before cite, and what the change folded into
/// it says of the keys its words after cite (a key whose paper changed in between is read as it is now).
pub(crate) fn folded(held: &Change, change: &Change) -> BTreeMap<String, String> {
    let (before, _) = texts(held);
    let (_, after) = texts(change);
    let wanted = |texts: &[String]| -> BTreeSet<String> { texts.iter().flat_map(|text| cited(text)).map(str::to_lowercase).collect() };
    let (was, now) = (wanted(&before), wanted(&after));
    let mut out: BTreeMap<String, String> = held.keys.iter().filter(|(key, _)| was.contains(&key.to_lowercase())).map(|(key, paper)| (key.clone(), paper.clone())).collect();
    for (key, paper) in change.keys.iter().filter(|(key, _)| now.contains(&key.to_lowercase())) {
        out.retain(|said, _| !said.eq_ignore_ascii_case(key));
        out.insert(key.clone(), paper.clone());
    }
    out
}

/// A shared copy holds what the keys of a record it writes name (`meant`), so they go on naming it here.
pub(crate) fn hold_meant(here: &mut Here, keys: &BTreeMap<String, String>) -> Result<()> {
    for (key, paper) in keys {
        if here.pinned(key)? || here.names(key)?.as_deref() != Some(paper.as_str()) { continue }
        let key = here.spelled(key, paper)?;
        here.hold(&key, paper)?;
    }
    Ok(())
}

/// A library being shared holds what every key its manuscripts and comments cite named when it was written: what the
/// last record of those words says (`Change::keys`), which goes to the others with them, or, for words no record
/// says, what the key names now. A key two words of this copy cite for two papers is held to neither: it reads here
/// as it reads now.
pub(crate) fn hold_written(db: &Connection) -> Result<()> {
    // Each text with what its last record says of its keys, when a record carries those very words.
    let mut written: Vec<(String, BTreeMap<String, String>)> = vec![];
    let last = |entity: &str, id: &str, field: Option<&str>, words: &str| -> Result<BTreeMap<String, String>> {
        let mut stmt = db.prepare(&format!("SELECT {} FROM changes WHERE entity = ?1 AND entity_id = ?2 AND op IN ('add', 'set') AND aside = 0 ORDER BY {}", crate::changes::CHANGE_COLUMNS, crate::changes::ORDER_LAST))?;
        let records: Vec<Change> = stmt.query_map(params![entity, id], crate::changes::read_change)?.collect::<rusqlite::Result<_>>()?;
        for record in records {
            if field.is_some_and(|field| record.op == SET && record.field != field) { continue }
            let (_, after) = texts(&record);
            let said = match field {
                Some(field) if record.op != SET => record.after.as_deref().and_then(|row| serde_json::from_str::<Value>(row).ok()).and_then(|row| row.get(field).and_then(Value::as_str).map(str::to_string)),
                _ => after.into_iter().next(),
            };
            let Some(said) = said else { continue };
            return Ok(if crate::changes::key(&said) == crate::changes::key(words) { record.keys } else { BTreeMap::new() });
        }
        Ok(BTreeMap::new())
    };
    let sections: Vec<(String, String)> = {
        let mut stmt = db.prepare("SELECT id, body FROM manuscript_sections WHERE instr(body, '@') > 0")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (section, body) in sections {
        let ids: Vec<String> = {
            let mut stmt = db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
            stmt.query_map([&section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let ranges = crate::changes::pieces(&body);
        if ids.len() != ranges.len() { written.push((body.clone(), BTreeMap::new())); continue }
        for (id, range) in ids.iter().zip(ranges) {
            let piece = body[range].to_string();
            if !piece.contains('@') { continue }
            let keys = last(BLOCK, id, None, &piece)?;
            written.push((piece, keys));
        }
    }
    {
        let rows: Vec<(String, [String; 3])> = {
            let mut stmt = db.prepare("SELECT id, quote, suggestion, body FROM manuscript_comments WHERE origin != 'member' AND instr(quote || suggestion || body, '@') > 0")?;
            stmt.query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?])))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, fields) in rows {
            for (field, words) in COMMENT_TEXTS.iter().zip(fields) {
                if !words.contains('@') { continue }
                let keys = last(COMMENT, &id, Some(field), &words)?;
                written.push((words, keys));
            }
        }
    }
    // What each key is to name, read all before any is held: a key held moves the keys a later paper is given.
    let mut here = Here::new(db);
    let mut meaning: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    for (text, keys) in &written {
        for key in cited(text) {
            let paper = match lookup(keys, key) {
                Some(paper) if !paper.is_empty() => Some(ours(db, paper)?),
                Some(_) => None,
                None => here.names(key)?,
            };
            let Some(paper) = paper else { continue };
            meaning.entry(key.to_lowercase()).or_insert_with(|| (key.to_string(), BTreeSet::new())).1.insert(paper);
        }
    }
    let mut holding = vec![];
    for (spelling, papers) in meaning.into_values() {
        if papers.len() != 1 || here.pinned(&spelling)? { continue }
        let paper = papers.into_iter().next().expect("one");
        holding.push((here.spelled(&spelling, &paper)?, paper));
    }
    for (key, paper) in holding { here.hold(&key, &paper)? }
    Ok(())
}

/// How this copy writes a key another copy wrote for `theirs` (that copy's id of the paper), and holds it to it.
fn local_key(here: &mut Here, key: &str, theirs: &str) -> Result<String> {
    let ours = ours(here.db, theirs)?;
    let named = here.names(key)?;
    if named.as_deref() == Some(ours.as_str()) {
        let key = here.spelled(key, &ours)?;
        here.hold(&key, &ours)?;
        return Ok(key);
    }
    if present(here.db, &ours)? && let Some(given) = here.key(&ours)? {
        here.hold(&given, &ours)?;
        return Ok(given);
    }
    // Not here: yet, or any more. A key that names it already; else theirs when it is free here; else one that is.
    if let Some(given) = here.key(&ours)? { return Ok(given) }
    if named.is_none() {
        here.hold(key, theirs)?;
        return Ok(key.to_string());
    }
    for n in 2.. {
        let fresh = format!("{key}-{n}");
        if here.names(&fresh)?.is_none() {
            here.hold(&fresh, theirs)?;
            return Ok(fresh);
        }
    }
    unreachable!("a free key is always found")
}

/// A text another copy wrote, its keys as this copy writes them (`local_key`); `keys` is what its record said they named.
pub(crate) fn local(here: &mut Here, text: &str, keys: &BTreeMap<String, String>) -> Result<String> {
    if keys.is_empty() || !text.contains('@') { return Ok(text.to_string()) }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![];
    for range in cite::keys_in(text) {
        let key = &text[range.clone()];
        let Some(theirs) = lookup(keys, key) else { continue };
        let now = local_key(here, key, theirs)?;
        if now != key { edits.push((range, now)) }
    }
    let mut out = text.to_string();
    for (range, now) in edits.into_iter().rev() { out.replace_range(range, &now) }
    Ok(out)
}

/// Another's record as this copy reads it: every text written in this copy's keys (`local`).
pub(crate) fn translated(db: &Connection, change: &Change) -> Result<Change> {
    if change.keys.is_empty() { return Ok(change.clone()) }
    let mut here = Here::new(db);
    rewritten(change, &mut |text| local(&mut here, text, &change.keys))
}

/// Another's record read in this copy's keys as `translated` reads it, holding nothing: a 稿件往返包's records,
/// measured against this library's words once (the package's own keys are kept as it is taken in).
pub(crate) fn read_here(db: &Connection, change: &Change) -> Result<Change> {
    if change.keys.is_empty() { return Ok(change.clone()) }
    let mut here = Here { holding: false, ..Here::new(db) };
    rewritten(change, &mut |text| local(&mut here, text, &change.keys))
}

/// A text with each key that names a paper here written as that paper's id: two texts say the same when these are.
fn canonical(here: &mut Here, text: &str) -> Result<String> {
    if !text.contains('@') { return Ok(text.to_string()) }
    let mut out = text.to_string();
    for range in cite::keys_in(text).into_iter().rev() {
        if let Some(paper) = here.names(&text[range.clone()])? { out.replace_range(range, &format!("\u{1}{paper}\u{1}")) }
    }
    Ok(out)
}

/// Two texts of this copy say the same: the same words, a key and another that name one paper here counting alike.
pub(crate) fn same(here: &mut Here, a: &str, b: &str) -> Result<bool> {
    if a == b { return Ok(true) }
    if !a.contains('@') || !b.contains('@') { return Ok(false) }
    Ok(canonical(here, a)? == canonical(here, b)?)
}

/// Another copy's paper (`theirs`) is found to be one held here (`ours`), as an alias is about to say: a key held or
/// kept for theirs names ours from now on, so ours's own key is held first, lest the place it leaves go to another.
pub(crate) fn joining(db: &Connection, theirs: &str, ours: &str) -> Result<()> {
    let named: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM cite_keys WHERE paper_id = ?1) OR EXISTS(SELECT 1 FROM cite_held WHERE paper_id = ?1)", [theirs], |r| r.get(0))?;
    if !named { return Ok(()) }
    let mut here = Here::new(db);
    if let Some(given) = here.key(ours)? { here.hold(&given, ours)? }
    Ok(())
}

/// Keep `key` for `paper` (`Store::keep_cite_key`): left as it is when the key is kept, or held for another paper.
/// A key of its own for a paper here holds the paper's key as it stands first, so no other paper's moves.
pub(crate) fn keep(db: &Connection, paper: &str, key: &str) -> Result<()> {
    let mut here = Here::new(db);
    let named = here.names(key)?;
    if here.pinned(key)? && named.as_deref() != Some(paper) { return Ok(()) }
    if named.as_deref() != Some(paper) && present(db, paper)? && let Some(given) = here.key(paper)? && !here.pinned(&given)? { here.hold(&given, paper)? }
    db.execute("INSERT OR IGNORE INTO cite_keys(key, paper_id, made_at) VALUES (?1, ?2, ?3)", params![key, paper, now_iso()])?;
    Ok(())
}

/// The papers a record's map names that wait unrecorded in this person's inbox: what a shared copy sends with the
/// text that cites them, the inbox left as it is.
pub(crate) fn waiting_cited(db: &Connection, keys: &BTreeMap<String, String>) -> Result<Vec<String>> {
    let mut out = vec![];
    for paper in keys.values() {
        if out.contains(paper) { continue }
        let waiting: bool = db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM papers WHERE id = ?1 AND {}) AND NOT EXISTS(SELECT 1 FROM paper_views WHERE paper_id = ?1)", crate::store::INBOX), [paper], |r| r.get(0))?;
        if waiting { out.push(paper.clone()) }
    }
    Ok(out)
}

/// The papers any record's map names, by this copy's ids: what a library being shared sends whether or not they wait
/// in the inbox.
pub(crate) fn named_by_records(db: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = db.prepare("SELECT keys FROM changes WHERE keys != ''")?;
    let rows: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = BTreeSet::new();
    for row in rows {
        let keys: BTreeMap<String, String> = serde_json::from_str(&row).unwrap_or_default();
        for paper in keys.into_values() { out.insert(ours(db, &paper)?); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{self, Me};
    use crate::cite::Found;
    use crate::model::new_id;
    use crate::store::Store;
    use std::path::{Path, PathBuf};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-citekeys-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn person(dir: &Path, member: &str, name: &str) -> Store {
        let mut store = Store::open(dir).unwrap();
        store.act_as(&Me { member: member.into(), name: name.into(), color: changes::color_for(member).into(), device: format!("D-{member}") }).unwrap();
        store.set_agent("").unwrap();
        store
    }

    fn zhang(title: &str, doi: &str) -> Paper {
        Paper { title: title.into(), doi: doi.into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() }
    }

    fn body(store: &Store, section: &str) -> String {
        store.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).unwrap()
    }

    fn index_of(store: &Store) -> (Vec<Paper>, Vec<Paper>, BTreeMap<String, String>) {
        (store.papers_with_inbox().unwrap(), store.list_trash().unwrap().into_iter().map(|entry| entry.paper).collect(), store.cite_keys().unwrap())
    }

    /// What each citation of a text names in this copy: the DOI of its paper (`(trash)` after it for one in the
    /// trash), `gone` for a paper not here, `none` for a key no paper has.
    fn meaning(store: &Store, text: &str) -> Vec<String> {
        let (open, trash, kept) = index_of(store);
        let index = Index::new(&open, &trash, &kept);
        cite::find(text, &index).into_iter().filter(|one| !one.old).map(|one| match one.found {
            Found::Paper(id) => index.paper(&id).unwrap().doi.clone(),
            Found::Trashed(id) => format!("{} (trash)", index.paper(&id).unwrap().doi),
            Found::Removed => "gone".into(),
            _ => "none".into(),
        }).collect()
    }

    fn key_of(store: &Store, paper: &str) -> String {
        let (open, trash, kept) = index_of(store);
        Index::new(&open, &trash, &kept).key(paper).unwrap().to_string()
    }

    /// A sentence citing a paper by the key this copy gives it, saying which paper it means: `about <doi> [@key]`.
    fn citing(store: &Store, words: &str, paper: &Paper) -> String {
        format!("{words} about {} [@{}].", paper.doi, key_of(store, &paper.id))
    }

    /// Every citation of a text names, in this copy, the paper the words before it say its writer meant.
    fn faithful(store: &Store, text: &str, whose: &str) {
        let (open, trash, kept) = index_of(store);
        let index = Index::new(&open, &trash, &kept);
        for one in cite::find(text, &index).into_iter().filter(|one| !one.old) {
            let meant = text[..one.group.start].trim_end().rsplit(' ').next().unwrap_or_default();
            let found = one.found.paper().and_then(|id| index.paper(id)).map(|paper| paper.doi.clone()).unwrap_or_default();
            assert_eq!(found, meant, "{whose}: {} in {text:?} names {:?}", one.written, one.found);
        }
    }

    fn rounds(stores: &mut [&mut Store], n: usize) {
        for _ in 0..n { for store in stores.iter_mut() { store.sync_share().unwrap(); } }
    }

    /// These papers came into this copy long ago, a day apart in this order, whatever the clock said: two added in one
    /// millisecond go by their ids, which are random, and so do their keys (`cite::Index`).
    fn came_in_order(store: &Store, papers: &[&Paper]) {
        for (n, paper) in papers.iter().enumerate() { store.db.execute("UPDATE papers SET first_seen_at = ?2 WHERE id = ?1", params![paper.id, format!("2020-01-0{}T00:00:00.000Z", n + 1)]).unwrap(); }
    }

    /// Ann's library with a manuscript of three paragraphs, shared; Ben's empty one joining it.
    fn shared() -> (Store, Store, PathBuf, String, String) {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "First.\n\nSecond.\n\nThird.").unwrap();
        let place = folder("shared");
        ann.share_to(&place, "roots").unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        (ann, ben, place, manuscript.id, intro)
    }

    fn paragraph(text: &str, n: usize) -> String {
        text.split("\n\n").nth(n).unwrap_or_default().to_string()
    }

    fn with_paragraph(text: &str, n: usize, words: &str) -> String {
        let mut list: Vec<String> = text.split("\n\n").map(str::to_string).collect();
        list[n] = words.to_string();
        list.join("\n\n")
    }

    #[test]
    fn a_key_is_of_the_years_its_digits_can_be() {
        assert!(years("Zhang2021").contains(&Some(2021)));
        assert!(years("Zhang2021b").contains(&Some(2021)));
        assert!(years("Zhang2021-27").contains(&Some(2021)));
        assert_eq!(years("Zhang-nd"), vec![None]);
        assert_eq!(years("Zhang-nd-b"), vec![None]);
        assert!(years("Covid192020").contains(&Some(2020)));
        assert!(years("Nobody").is_empty());
    }

    #[test]
    fn what_a_key_names_here_is_read_as_the_whole_librarys_index_reads_it() {
        let mut store = person(&folder("here"), "U-ann", "Ann");
        for (n, (who, year)) in [("Zhang, Wei", Some(2021)), ("Zhang, Li", Some(2021)), ("Li, Na", Some(2019)), ("Zhang, Wei", None), ("Covid19, X", Some(2020)), ("Zhang, Wei", Some(2021))].into_iter().enumerate() {
            store.add_paper(Paper { title: format!("Paper {n}"), doi: format!("10.1000/{n}"), authors: who.into(), year, ..Default::default() }).unwrap();
        }
        let papers = store.list_papers().unwrap();
        store.keep_cite_key(&papers[1].id, "Mine2021").unwrap();
        let (open, trash, kept) = index_of(&store);
        let index = Index::new(&open, &trash, &kept);
        let mut here = Here::new(&store.db);
        for paper in &papers {
            let key = index.key(&paper.id).unwrap().to_string();
            assert_eq!(here.names(&key).unwrap().as_deref(), Some(paper.id.as_str()), "{key}");
            assert_eq!(here.names(&key.to_uppercase()).unwrap().as_deref(), Some(paper.id.as_str()), "{key}");
            assert_eq!(here.key(&paper.id).unwrap().as_deref(), Some(key.as_str()));
        }
        assert_eq!(here.names("Nobody1999").unwrap(), None);
        assert_eq!(here.names("Zhang2021-2").unwrap(), None, "a key of the form a copy writes for a paper not there is never given");
    }

    /// Problem p18: Ann and Ben each add a paper of the same first author and year, and each cites their own as
    /// `[@Zhang2021]`. Each sentence names, in both copies, the paper its writer meant.
    #[test]
    fn one_key_two_papers_cites_each_writers_own_in_every_copy() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &leaves));
        ben.save_section_body(&intro, &text).unwrap();
        assert!(body(&ann, &intro).contains("[@Zhang2021]") && body(&ben, &intro).contains("[@Zhang2021]"));
        rounds(&mut [&mut ann, &mut ben], 2);
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/leaves"], "{who}");
        }
        // Each keeps the key it wrote with; the other's is written as this copy cites it.
        assert!(body(&ann, &intro).starts_with("First about 10.1000/roots [@Zhang2021]."));
        assert!(body(&ben, &intro).ends_with("Third about 10.1000/leaves [@Zhang2021]."));
    }

    /// The reviewer's three members and a late reader: Ann cites hers, Cara cites it too, Ben (away) cites his by the
    /// same key, Cara then cites Ben's by the key she sees; Dan joins after all of it.
    #[test]
    fn a_late_reader_reads_every_sentence_as_its_writer_meant() {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "First.\n\nSecond.\n\nThird.\n\nFourth.").unwrap();
        let place = folder("shared");
        ann.share_to(&place, "roots").unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        let mut cara = person(&folder("cara"), "U-aaa", "Cara");
        cara.share_to(&place, "").unwrap();
        ann.add_paper(Paper { title: "Other".into(), doi: "10.1000/o".into(), authors: "Li, Na".into(), year: Some(2000), ..Default::default() }).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        ann.sync_share().unwrap();
        cara.sync_share().unwrap();
        let roots_there = cara.get_paper(&roots.id).unwrap();
        let text = with_paragraph(&body(&cara, &intro), 1, &citing(&cara, "Second", &roots_there));
        cara.save_section_body(&intro, &text).unwrap();
        cara.sync_share().unwrap();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &leaves));
        ben.save_section_body(&intro, &text).unwrap();
        ben.sync_share().unwrap();
        cara.sync_share().unwrap();
        let leaves_there = cara.get_paper(&leaves.id).unwrap();
        let text = with_paragraph(&body(&cara, &intro), 3, &citing(&cara, "Fourth", &leaves_there));
        cara.save_section_body(&intro, &text).unwrap();
        cara.sync_share().unwrap();
        let mut dan = person(&folder("dan"), "U-dan", "Dan");
        dan.share_to(&place, "").unwrap();
        rounds(&mut [&mut ann, &mut ben, &mut cara, &mut dan], 3);
        for (who, store) in [("ann", &ann), ("ben", &ben), ("cara", &cara), ("dan", &dan)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/roots", "10.1000/leaves", "10.1000/leaves"], "{who}: {}", body(store, &intro));
            assert!(store.comments(&manuscript.id).unwrap().is_empty(), "{who}: nothing both changed");
        }
    }

    /// The reviewer's change of words and a concurrent edit: Ben changes Ann's sentence, which he sees by another key,
    /// before anything else: it comes to Ann as a change of her words, not as a second version beside them.
    #[test]
    fn a_change_of_words_another_cites_by_another_key_is_a_change_of_them() {
        let (mut ann, mut ben, _, manuscript, intro) = shared();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &leaves));
        ben.save_section_body(&intro, &text).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        // Ben sees Ann's sentence under another key, and changes its words; Ann meanwhile changes another paragraph.
        let first = paragraph(&body(&ben, &intro), 0);
        assert!(!first.contains("[@Zhang2021]"), "Ann's paper is not Zhang2021 where Ben's is: {first}");
        let text = with_paragraph(&body(&ben, &intro), 0, &first.replace("First about", "First, as shown, about"));
        ben.save_section_body(&intro, &text).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 1, "Second, said again.");
        ann.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ann, &mut ben], 3);
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            let text = body(store, &intro);
            faithful(store, &text, who);
            assert!(text.starts_with("First, as shown, about 10.1000/roots") && text.contains("Second, said again."), "{who}: {text}");
            assert!(store.comments(&manuscript).unwrap().is_empty(), "{who}: no proposal");
        }
        // Ann's own key stays in her words.
        assert!(body(&ann, &intro).starts_with("First, as shown, about 10.1000/roots [@Zhang2021]."));
    }

    /// The reviewer's week away: Ben writes for a week without a round, citing papers whose keys are Ann's papers' here.
    /// Nothing Ann wrote is written anew, nobody's binding wins, and every sentence names what its writer meant.
    #[test]
    fn a_week_away_changes_nothing_written_meanwhile() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let stems = ann.add_paper(zhang("Stems and sugar", "10.1000/stems")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &format!("{} {}", citing(&ann, "First", &roots), citing(&ann, "And", &stems)));
        ann.save_section_body(&intro, &text).unwrap();
        ann.sync_share().unwrap();
        let ann_before = body(&ann, &intro);
        let seq_before: i64 = ann.db.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE device = 'D-U-ann'", [], |r| r.get(0)).unwrap();
        // A week of Ben's alone: papers of the same author and year, each cited, written and written again.
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &leaves));
        ben.save_section_body(&intro, &text).unwrap();
        let seeds = ben.add_paper(zhang("Seeds and time", "10.1000/seeds")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 1, &citing(&ben, "Second", &seeds));
        ben.save_section_body(&intro, &text).unwrap();
        ben.db.execute("UPDATE changes SET at = '2020-01-01T00:00:00.000Z'", []).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &format!("{} Again.", paragraph(&body(&ben, &intro), 2)));
        ben.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ben, &mut ann], 3);
        // Ann's words as she wrote them, and no record of hers written for them.
        assert_eq!(paragraph(&body(&ann, &intro), 0), paragraph(&ann_before, 0));
        let ann_wrote: i64 = ann.db.query_row("SELECT COUNT(*) FROM changes WHERE device = 'D-U-ann' AND seq > ?1 AND entity = 'block'", [seq_before], |r| r.get(0)).unwrap();
        assert_eq!(ann_wrote, 0, "nothing written anew");
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/stems", "10.1000/seeds", "10.1000/leaves"], "{who}: {}", body(store, &intro));
        }
    }

    /// How the copies of a run keep in step: one shared folder, or a server whose own library is the first copy.
    enum Way<'a> {
        Folder(PathBuf),
        Server(Vec<Local<'a>>),
    }

    impl Way<'_> {
        fn round(&self, store: &mut Store, n: usize) {
            match self {
                Way::Folder(_) => { store.sync_share().unwrap(); }
                Way::Server(carriers) => { if n > 0 { store.sync_server(&carriers[n - 1], None).unwrap(); } else { store.settle_changes().unwrap(); } }
            }
        }

        fn join(&self, store: &mut Store, n: usize) {
            match self {
                Way::Folder(place) => { store.share_to(place, "").unwrap(); }
                Way::Server(carriers) => { store.connect_server("http://central", &carriers[n - 1]).unwrap(); }
            }
        }
    }

    /// A run of `steps` steps a seed decides, by four people (the first starts the library, the others join along the
    /// way), on four papers of one first author and year: adding (some with an earlier time of their own), citing (typed
    /// by hand or kept by the picker, as a paragraph or after one), changing words, correcting a paper's year or first
    /// author after it was cited, the trash and back, keys of one's own, rounds. Then every copy, in the text and in
    /// what waits as a proposal, names at every citation the paper its writer meant; copies of the same words cite the
    /// same papers.
    fn run(seed: u64, steps: usize, way: &Way, mut people: Vec<Store>) {
        let pool = [("Roots and water", "10.1000/a"), ("Leaves and light", "10.1000/b"), ("Stems and sugar", "10.1000/c"), ("Seeds and time", "10.1000/d")];
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(99);
        let mut roll = |n: u64| -> u64 { state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (state >> 33) % n };
        let manuscript = people[0].create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        people[0].save_section_body(&intro, "P0.\n\nP1.\n\nP2.\n\nP3.").unwrap();
        if let Way::Folder(place) = way { people[0].share_to(place, "roots").unwrap(); }
        let mut joined = [true, false, false, false];
        let mut done = vec![];
        for step in 0..steps {
            let who = roll(4) as usize;
            if !joined[who] { way.join(&mut people[who], who); joined[who] = true; done.push(format!("{who} joins")); continue }
            let store = &mut people[who];
            match roll(9) {
                0 | 1 => {
                    let (title, doi) = pool[roll(4) as usize];
                    if store.papers_with_inbox().unwrap().iter().chain(store.list_trash().unwrap().iter().map(|e| &e.paper)).all(|p| p.doi != doi) {
                        let paper = store.add_paper(zhang(title, doi)).unwrap();
                        if roll(2) == 0 { store.db.execute("UPDATE papers SET first_seen_at = ?2 WHERE id = ?1", params![paper.id, format!("2019-0{}-01T00:00:00.000Z", 1 + roll(9))]).unwrap(); }
                        done.push(format!("{who} adds {doi}"));
                    }
                }
                2 => {
                    let held = store.papers_with_inbox().unwrap();
                    if held.is_empty() { continue }
                    let paper = held[roll(held.len() as u64) as usize].clone();
                    let n = roll(4) as usize;
                    let words = citing(store, &format!("P{n} by {who} at {step}"), &paper);
                    if roll(2) == 0 { store.keep_cite_key(&paper.id, &key_of(store, &paper.id)).unwrap() }
                    let text = if roll(2) == 0 { with_paragraph(&body(store, &intro), n, &words) } else { let old = paragraph(&body(store, &intro), n); with_paragraph(&body(store, &intro), n, &format!("{old} {words}")) };
                    store.save_section_body(&intro, &text).unwrap();
                    done.push(format!("{who} cites {} in P{n}", paper.doi));
                }
                3 => {
                    let n = roll(4) as usize;
                    let text = body(store, &intro);
                    store.save_section_body(&intro, &with_paragraph(&text, n, &format!("And {}", paragraph(&text, n)))).unwrap();
                    done.push(format!("{who} changes P{n}"));
                }
                4 => {
                    let held = store.list_papers().unwrap();
                    if held.is_empty() { continue }
                    let mut paper = held[roll(held.len() as u64) as usize].clone();
                    if roll(2) == 0 { paper.year = Some(if paper.year == Some(2021) { 2022 } else { 2021 }) } else { paper.authors = if paper.authors.starts_with("Zhang") { "Wang, Li".into() } else { "Zhang, Wei".into() } }
                    store.save_paper(&mut paper).unwrap();
                    done.push(format!("{who} corrects {} to {} {:?}", paper.doi, paper.authors, paper.year));
                }
                5 => {
                    let held = store.papers_with_inbox().unwrap();
                    let trash = store.list_trash().unwrap();
                    if roll(2) == 0 && !held.is_empty() { let paper = &held[roll(held.len() as u64) as usize]; store.trash_paper(&paper.id).unwrap(); done.push(format!("{who} trashes {}", paper.doi)) }
                    else if !trash.is_empty() { let paper = &trash[0].paper; store.restore_paper(&paper.id).unwrap(); done.push(format!("{who} restores {}", paper.doi)) }
                }
                6 => {
                    let held = store.papers_with_inbox().unwrap();
                    if held.is_empty() { continue }
                    let paper = held[roll(held.len() as u64) as usize].clone();
                    let key = format!("Mine{who}x{step}");
                    store.keep_cite_key(&paper.id, &key).unwrap();
                    done.push(format!("{who} keeps {key} for {}", paper.doi));
                }
                _ => {
                    way.round(store, who);
                    done.push(format!("{who} syncs"));
                }
            }
        }
        for (n, store) in people.iter_mut().enumerate() { if !joined[n] { way.join(store, n) } }
        for _ in 0..4 { for (n, store) in people.iter_mut().enumerate() { way.round(store, n) } }
        let copies: Vec<&Store> = people.iter().collect();
        for (n, store) in copies.iter().enumerate() {
            let whose = format!("seed {seed}, person {n}, after {done:?}");
            faithful(store, &body(store, &intro), &whose);
            assert!(!meaning(store, &body(store, &intro)).iter().any(|said| said == "gone" || said == "none"), "{whose}: {}", body(store, &intro));
            for comment in store.comments(&manuscript.id).unwrap() {
                faithful(store, &comment.quote, &whose);
                faithful(store, &comment.suggestion, &whose);
            }
            // A key only ever written for a paper not here yet stays no longer than the paper is away.
            assert!(!body(store, &intro).contains("-2]"), "{whose}: {}", body(store, &intro));
        }
        let words = |text: &str| text.split("[@").map(|piece| piece.split_once(']').map_or(piece, |(_, rest)| rest).to_string()).collect::<Vec<_>>();
        // The papers, whether or not in the trash: a paper joined under two ids does not take another's trash along
        // (`share_aliases`, a matter of its own).
        let papers = |store: &Store, text: &str| -> Vec<String> { meaning(store, text).into_iter().map(|said| said.trim_end_matches(" (trash)").to_string()).collect() };
        for p in 0..4 {
            let base = paragraph(&body(copies[0], &intro), p);
            for store in &copies[1..] {
                let other = paragraph(&body(store, &intro), p);
                if words(&other) == words(&base) { assert_eq!(papers(store, &other), papers(copies[0], &base), "seed {seed}: P{p} {base:?} / {other:?} after {done:?}") }
            }
        }
    }

    #[test]
    fn every_order_of_writing_and_rounds_reads_as_written() {
        for seed in 0..24u64 {
            let people: Vec<Store> = [("U-ann", "Ann"), ("U-ben", "Ben"), ("U-cy", "Cy"), ("U-dee", "Dee")].iter().map(|(member, name)| person(&folder(name), member, name)).collect();
            run(seed, 40, &Way::Folder(folder("shared")), people);
        }
    }

    #[test]
    fn every_order_through_a_server_reads_as_written() {
        use crate::serve::{self, Server};
        for seed in 0..8u64 {
            let central = folder("central");
            let tokens = folder("tokens").join(serve::TOKENS_FILE);
            let owner = person(&central, "U-own", "Owner");
            let server = Server::new(&central, &tokens);
            let carriers: Vec<Local> = ["Ben", "Cy", "Dee"].iter().map(|name| Local { server: &server, token: serve::make_token(&tokens, name, serve::WRITER).unwrap() }).collect();
            let mut people = vec![owner];
            people.extend([("U-ben", "Ben"), ("U-cy", "Cy"), ("U-dee", "Dee")].iter().map(|(member, name)| person(&folder(name), member, name)));
            run(seed, 30, &Way::Server(carriers), people);
        }
    }

    /// A section whose citation Ben reads by another key: taken out on Ann's side, it goes on his as it stood with him;
    /// taken out again after Ben changed a paragraph of it, it comes back on Ann's side with her words and his, each
    /// citation as it was meant.
    #[test]
    fn a_section_taken_out_is_measured_by_what_it_cites() {
        let (mut ann, mut ben, _, manuscript, _) = shared();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        came_in_order(&ben, &[&leaves]);
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let stems = ann.add_paper(zhang("Stems and sugar", "10.1000/stems")).unwrap();
        // Roots is Zhang2021 with Ann, as leaves is with Ben.
        came_in_order(&ann, &[&roots, &stems]);
        let methods = ann.add_section(&manuscript, "Methods", "methods").unwrap().id;
        ann.save_section_body(&methods, &format!("{}\n\n{}", citing(&ann, "One", &roots), citing(&ann, "Two", &stems))).unwrap();
        let results = ann.add_section(&manuscript, "Results", "results").unwrap().id;
        ann.save_section_body(&results, &citing(&ann, "Found", &roots)).unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        assert_ne!(body(&ben, &results), body(&ann, &results), "Ben cites it by another key");
        // Taken out on Ann's side, nobody having changed it: it goes on Ben's too, and nothing is left to say.
        ann.remove_section(&results).unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        let exists = |store: &Store, id: &str| -> bool { store.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscript_sections WHERE id = ?1)", [id], |r| r.get(0)).unwrap() };
        assert!(!exists(&ben, &results));
        assert!(ben.comments(&manuscript).unwrap().is_empty(), "{:?}", ben.comments(&manuscript).unwrap());
        // Taken out while Ben changes a paragraph of it: it comes back on Ann's side whole.
        ann.remove_section(&methods).unwrap();
        let text = with_paragraph(&body(&ben, &methods), 1, &format!("And {}", paragraph(&body(&ben, &methods), 1)));
        ben.save_section_body(&methods, &text).unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        assert!(exists(&ann, &methods));
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            faithful(store, &body(store, &methods), who);
            assert_eq!(meaning(store, &body(store, &methods)), ["10.1000/roots", "10.1000/stems"], "{who}: {}", body(store, &methods));
            assert!(body(store, &methods).contains("And Two about"), "{who}");
        }
        // Ann's words are as she wrote them, keys and all.
        assert!(body(&ann, &methods).starts_with(&citing(&ann, "One", &roots)));
    }

    /// Ben cites Ann's paper by a key of his own since her sentence came (the picker kept one for it): her change of
    /// the sentence finds his words the same as hers, by what they cite, and is a change of them, not a proposal.
    #[test]
    fn words_citing_one_paper_by_two_keys_here_are_the_same_words() {
        let (mut ann, mut ben, _, manuscript, intro) = shared();
        ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        ben.keep_cite_key(&roots.id, "Abc2021").unwrap();
        assert_eq!(key_of(&ben, &roots.id), "Abc2021");
        let text = with_paragraph(&body(&ann, &intro), 0, &paragraph(&body(&ann, &intro), 0).replace("First about", "First, it seems, about"));
        ann.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        assert!(ben.comments(&manuscript).unwrap().is_empty(), "{:?}", ben.comments(&manuscript).unwrap());
        assert!(body(&ben, &intro).starts_with("First, it seems, about 10.1000/roots"), "{}", body(&ben, &intro));
        faithful(&ben, &body(&ben, &intro), "ben");
    }

    /// A paper that comes from another copy is put after those here, however early it came into that one: a key this
    /// copy gave a paper of its own, cited or not (a draft, a conversation, a .bib exported), stays that paper's.
    #[test]
    fn a_paper_that_comes_takes_no_key_from_one_here() {
        let (mut ann, mut ben, _, _, _) = shared();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        ann.db.execute("UPDATE papers SET first_seen_at = '2019-01-01T00:00:00.000Z' WHERE id = ?1", [&roots.id]).unwrap();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        came_in_order(&ben, &[&leaves]);
        assert_eq!(key_of(&ben, &leaves.id), "Zhang2021");
        rounds(&mut [&mut ann, &mut ben], 2);
        assert_eq!((key_of(&ben, &leaves.id), key_of(&ben, &roots.id)), ("Zhang2021".to_string(), "Zhang2021b".to_string()));
        assert_eq!((key_of(&ann, &roots.id), key_of(&ann, &leaves.id)), ("Zhang2021".to_string(), "Zhang2021b".to_string()));
    }

    /// Ann cites roots before her library is shared, then corrects its year, so her key now reads as leaves here. Shared,
    /// the key goes on naming what she wrote it for, as her record says, in her copy and in Ben's.
    #[test]
    fn a_key_whose_paper_changed_before_the_library_was_shared_names_what_it_was_written_for() {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let leaves = ann.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        ann.db.execute("UPDATE papers SET first_seen_at = CASE id WHEN ?1 THEN '2020-01-01T00:00:00.000Z' ELSE '2020-01-02T00:00:00.000Z' END", [&roots.id]).unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, &citing(&ann, "First", &roots)).unwrap();
        ann.settle_changes().unwrap();
        let mut record = ann.get_paper(&roots.id).unwrap();
        record.year = Some(2020);
        ann.save_paper(&mut record).unwrap();
        assert_eq!(key_of(&ann, &leaves.id), "Zhang2021", "not shared, the key moved as it always has");
        let place = folder("shared");
        ann.share_to(&place, "roots").unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        rounds(&mut [&mut ann, &mut ben], 2);
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots"], "{who}");
        }
    }

    /// Ann types a key and corrects the paper's year before anything settled what she typed: what she typed is recorded
    /// with what it named before the correction, in a shared library and in one not shared yet.
    #[test]
    fn a_paper_corrected_right_after_it_is_cited_is_still_the_one_cited() {
        for shared_first in [true, false] {
            let mut ann = person(&folder("ann"), "U-ann", "Ann");
            let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
            let leaves = ann.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
            ann.db.execute("UPDATE papers SET first_seen_at = CASE id WHEN ?1 THEN '2020-01-01T00:00:00.000Z' ELSE '2020-01-02T00:00:00.000Z' END", [&roots.id]).unwrap();
            let manuscript = ann.create_manuscript("Roots", "en").unwrap();
            let intro = manuscript.sections[0].id.clone();
            let place = folder("shared");
            if shared_first { ann.share_to(&place, "roots").unwrap(); }
            ann.save_section_body(&intro, &citing(&ann, "First", &roots)).unwrap();
            let mut record = ann.get_paper(&roots.id).unwrap();
            record.authors = "Wang, Li".into();
            ann.save_paper(&mut record).unwrap();
            let _ = leaves;
            if !shared_first { ann.share_to(&place, "roots").unwrap(); }
            let mut ben = person(&folder("ben"), "U-ben", "Ben");
            ben.share_to(&place, "").unwrap();
            rounds(&mut [&mut ann, &mut ben], 2);
            for (who, store) in [("ann", &ann), ("ben", &ben)] {
                faithful(store, &body(store, &intro), who);
                assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots"], "{who}, shared first: {shared_first}");
            }
        }
    }

    /// Cara (whose device's records Ben reads first) cites Ann's paper; Ben's own paper has the key. Ben's copy waits
    /// for Ann's paper before it puts Cara's words in, and then cites it by the key it gives it: no key made for a paper
    /// not there stays once it is.
    #[test]
    fn a_text_that_comes_before_the_paper_it_cites_waits_for_it() {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "First.\n\nSecond.").unwrap();
        let place = folder("shared");
        ann.share_to(&place, "roots").unwrap();
        let mut cara = person(&folder("cara"), "U-aaa", "Cara");
        cara.share_to(&place, "").unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        rounds(&mut [&mut ann, &mut cara, &mut ben], 1);
        ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        ann.sync_share().unwrap();
        cara.sync_share().unwrap();
        let there = cara.get_paper(&roots.id).unwrap();
        let text = with_paragraph(&body(&cara, &intro), 1, &citing(&cara, "Second", &there));
        cara.save_section_body(&intro, &text).unwrap();
        cara.sync_share().unwrap();
        // Ben's copy reads Cara's records before Ann's: her words wait until the paper is in.
        let mut records: Vec<Change> = vec![];
        for store in [&mut cara, &mut ann] {
            store.settle_changes().unwrap();
            let device = store.me().device.clone();
            let mut stmt = store.db.prepare(&format!("SELECT {} FROM changes WHERE device = ?1 ORDER BY seq", changes::CHANGE_COLUMNS)).unwrap();
            records.extend(stmt.query_map([&device], changes::read_change).unwrap().map(|c| c.unwrap()));
        }
        let names: HashMap<String, String> = [("U-ann", "Ann"), ("U-aaa", "Cara")].iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
        let (theirs, paper): (Vec<Change>, Vec<Change>) = records.into_iter().partition(|c| !(c.entity == changes::PAPER && c.entity_id == roots.id));
        ben.replay(theirs, &BTreeSet::new(), Path::new("."), &names).unwrap();
        assert!(!body(&ben, &intro).contains("[@"), "{}", body(&ben, &intro));
        ben.replay(paper, &BTreeSet::new(), Path::new("."), &names).unwrap();
        rounds(&mut [&mut ann, &mut cara, &mut ben], 2);
        for (who, store) in [("ann", &ann), ("cara", &cara), ("ben", &ben)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots"], "{who}");
            assert!(!key_of(store, &roots.id).contains('-'), "{who}: {}", key_of(store, &roots.id));
            assert!(body(store, &intro).contains(&format!("[@{}]", key_of(store, &roots.id))), "{who}: {}", body(store, &intro));
        }
    }

    /// A key a person gives a paper is the one it is shown by and the picker puts in, in a library not shared too; the
    /// key it had goes on naming it (held, so that no other paper takes its place). The same for a key a 稿件往返包
    /// brings that is free here.
    #[test]
    fn a_key_given_to_a_paper_is_the_one_it_is_shown_by() {
        let mut store = person(&folder("solo"), "U-solo", "Solo");
        let roots = store.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        store.keep_cite_key(&roots.id, "roots").unwrap();
        assert_eq!(key_of(&store, &roots.id), "roots");
        assert_eq!(meaning(&store, "[@roots] [@Zhang2021]"), ["10.1000/roots", "10.1000/roots"]);
        store.keep_cite_key(&roots.id, "water").unwrap();
        assert_eq!(key_of(&store, &roots.id), "water", "the last given");
        // A package citing a paper by a key that is free here and is not the key this library would give it.
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let older = ann.add_paper(zhang("Older and other", "10.1000/older")).unwrap();
        let leaves = ann.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        ann.db.execute("UPDATE papers SET first_seen_at = CASE id WHEN ?1 THEN '2020-01-01T00:00:00.000Z' ELSE '2020-01-02T00:00:00.000Z' END", [&older.id]).unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        ann.save_section_body(&manuscript.sections[0].id, &citing(&ann, "First", &leaves)).unwrap();
        assert!(body(&ann, &manuscript.sections[0].id).contains("[@Zhang2021b]"));
        let out = folder("out").join("roots.wispms");
        ann.export_manuscript_package(&manuscript.id, &out, false).unwrap();
        let mut bo = person(&folder("bo"), "U-bo", "Bo");
        bo.take_manuscript_package(&out).unwrap();
        let here = bo.papers_with_inbox().unwrap().into_iter().find(|p| p.doi == "10.1000/leaves").unwrap();
        assert!(body(&bo, &manuscript.sections[0].id).contains("[@Zhang2021b]"));
        assert_eq!(key_of(&bo, &here.id), "Zhang2021b", "the picker puts in the key the text cites it by");
    }

    /// The same paper added on both sides is one paper (`share_aliases`); each cites it by its own key, and a key
    /// held for the other's id before the two were found to be one names it.
    #[test]
    fn the_same_paper_added_on_both_sides_is_cited_alike() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ben.add_paper(zhang("Older and other", "10.1000/older")).unwrap();
        let theirs = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let ours = ben.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        assert_ne!(theirs.id, ours.id);
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &theirs));
        ann.save_section_body(&intro, &text).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &ours));
        ben.save_section_body(&intro, &text).unwrap();
        let older_key = key_of(&ben, &ben.list_papers().unwrap().iter().find(|p| p.doi == "10.1000/older").unwrap().id);
        rounds(&mut [&mut ann, &mut ben], 2);
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/roots"], "{who}");
        }
        // Ben's other paper keeps its key.
        assert_eq!(key_of(&ben, &ben.list_papers().unwrap().iter().find(|p| p.doi == "10.1000/older").unwrap().id), older_key);
    }

    /// A paper in the trash is cited as one in the trash everywhere; deleted for good in one copy, its key there names
    /// no paper, never the next one of its author and year.
    #[test]
    fn a_paper_in_the_trash_or_gone_for_good_is_never_another() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let leaves = ann.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &format!("{} {}", citing(&ann, "First", &roots), citing(&ann, "And", &leaves)));
        ann.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ann, &mut ben], 1);
        ann.trash_paper(&roots.id).unwrap();
        rounds(&mut [&mut ann, &mut ben], 1);
        for (who, store) in [("ann", &ann), ("ben", &ben)] {
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots (trash)", "10.1000/leaves"], "{who}");
        }
        // Deleted for good on Ann's side, before anything else: hers names no paper, and the next paper of that author
        // and year she adds takes neither key. Ben's copy keeps it in the trash.
        ann.purge_trashed(&roots.id).unwrap();
        let stems = ann.add_paper(zhang("Stems and sugar", "10.1000/stems")).unwrap();
        assert!(!["zhang2021", "zhang2021b"].contains(&key_of(&ann, &stems.id).to_lowercase().as_str()));
        rounds(&mut [&mut ann, &mut ben], 2);
        assert_eq!(meaning(&ann, &body(&ann, &intro)), ["gone", "10.1000/leaves"]);
        assert_eq!(meaning(&ben, &body(&ben, &intro)), ["10.1000/roots (trash)", "10.1000/leaves"]);
        // What Ben writes of it now comes to Ann as a paper she no longer has, not as another.
        let roots_there = ben.get_paper(&roots.id).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &roots_there));
        ben.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ben, &mut ann], 1);
        assert_eq!(meaning(&ann, &body(&ann, &intro)), ["gone", "10.1000/leaves", "gone"]);
    }

    /// A paper a search brought into Ann's inbox, which she cites: it goes with her text and stays in her inbox. Where
    /// the text comes before the paper, it waits for it, and then cites it by the key this copy gives it.
    #[test]
    fn a_cited_paper_waiting_in_the_inbox_goes_with_the_text_and_stays_there() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let found = crate::sources::Found { papers: vec![Paper { title: "Water in roots".into(), doi: "10.1000/inbox".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }], ..Default::default() };
        let (_, result) = ann.import_batch("S-x", "PubMed：roots", found, 50, true).unwrap();
        let waiting = result.added[0].clone();
        assert!(ann.in_inbox(&waiting.id).unwrap());
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &waiting));
        ann.save_section_body(&intro, &text).unwrap();
        // Cy's copy has a paper of its own under that key, and the text before the paper.
        let mut cy = person(&folder("cy"), "U-cy", "Cy");
        let place = folder("cy-shared");
        cy.share_to(&place, "").unwrap();
        cy.add_paper(Paper { title: "Another Li".into(), doi: "10.1000/other".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }).unwrap();
        ann.settle_changes().unwrap();
        let all: Vec<Change> = {
            let mut stmt = ann.db.prepare(&format!("SELECT {} FROM changes ORDER BY device, seq", changes::CHANGE_COLUMNS)).unwrap();
            stmt.query_map([], changes::read_change).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        assert!(all.iter().any(|c| c.entity == changes::PAPER && c.entity_id == waiting.id && c.op == changes::ADD), "the cited paper is recorded");
        let names: HashMap<String, String> = [("U-ann".to_string(), "Ann".to_string())].into_iter().collect();
        let (paper, rest): (Vec<Change>, Vec<Change>) = all.into_iter().partition(|c| c.entity == changes::PAPER && c.entity_id == waiting.id);
        let replayed = cy.replay(rest, &BTreeSet::new(), Path::new("."), &names).unwrap();
        assert!(replayed.waiting > 0 && !body(&cy, &intro).contains("[@"), "the words wait for the paper: {}", body(&cy, &intro));
        cy.replay(paper, &BTreeSet::new(), Path::new("."), &names).unwrap();
        faithful(&cy, &body(&cy, &intro), "cy");
        assert_eq!(meaning(&cy, &body(&cy, &intro)), ["10.1000/inbox"]);
        // Through the folder: Ben receives it into his inbox; Ann's stays as it was.
        rounds(&mut [&mut ann, &mut ben], 1);
        faithful(&ben, &body(&ben, &intro), "ben");
        assert!(ben.in_inbox(&waiting.id).unwrap());
        assert!(ann.in_inbox(&waiting.id).unwrap());
    }

    /// Keys typed by hand before the library was shared, in its text and in a comment's suggestion, among them a
    /// paper waiting in the inbox: Ben, whose own older paper has the key, reads each as Ann meant.
    #[test]
    fn keys_cited_before_the_library_was_shared_go_with_it() {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        ben.add_paper(Paper { title: "Another Li".into(), doi: "10.1000/other".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let found = crate::sources::Found { papers: vec![Paper { title: "Water in roots".into(), doi: "10.1000/inbox".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }], ..Default::default() };
        let (_, result) = ann.import_batch("S-x", "PubMed：roots", found, 50, true).unwrap();
        let waiting = result.added[0].clone();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        let text = format!("{}\n\n{}", citing(&ann, "First", &roots), citing(&ann, "Second", &waiting));
        ann.save_section_body(&intro, &text).unwrap();
        let comment = ann.add_comment(&manuscript.id, &intro, "First", "Cite it", "Ann", crate::comment::PERSON).unwrap();
        ann.save_comment(&crate::comment::Comment { suggestion: citing(&ann, "First, again", &roots), ..comment }).unwrap();
        ann.settle_changes().unwrap();
        let rows: i64 = ann.db.query_row("SELECT (SELECT COUNT(*) FROM cite_keys) + (SELECT COUNT(*) FROM cite_held)", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0, "a library not shared keeps no key by itself");
        let place = folder("shared");
        ann.share_to(&place, "roots").unwrap();
        ben.share_to(&place, "").unwrap();
        rounds(&mut [&mut ann, &mut ben], 1);
        faithful(&ben, &body(&ben, &intro), "ben");
        assert_eq!(meaning(&ben, &body(&ben, &intro)), ["10.1000/roots", "10.1000/inbox"], "{}", body(&ben, &intro));
        let theirs = ben.comments(&manuscript.id).unwrap();
        assert_eq!(theirs.len(), 1);
        faithful(&ben, &theirs[0].suggestion, "ben's comment");
        assert!(ann.in_inbox(&waiting.id).unwrap());
    }

    /// The server itself, as a client reaches it with a token.
    struct Local<'a> {
        server: &'a crate::serve::Server,
        token: String,
    }

    impl crate::serve::Carrier for Local<'_> {
        fn get(&self, path: &str) -> Result<Value> { let r = self.ask("GET", path, vec![]); crate::serve::answered(r.status, &r.body) }
        fn post(&self, path: &str, body: &Value) -> Result<Value> { let r = self.ask("POST", path, body.to_string().into_bytes()); crate::serve::answered(r.status, &r.body) }
        fn get_bytes(&self, path: &str) -> Result<Option<Vec<u8>>> { let r = self.ask("GET", path, vec![]); Ok((r.status == 200).then_some(r.body)) }
        fn put_bytes(&self, path: &str, bytes: &[u8]) -> Result<()> { let r = self.ask("PUT", path, bytes.to_vec()); crate::serve::answered(r.status, &r.body).map(|_| ()) }
    }

    impl Local<'_> {
        fn ask(&self, method: &str, path: &str, body: Vec<u8>) -> crate::serve::Response {
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            self.server.handle(&crate::serve::Request { method: method.into(), path: path.into(), query: query.into(), token: self.token.clone(), protocol: Some(crate::serve::PROTOCOL), body })
        }
    }

    /// Problem p18 through a server: the server's library, Ann's and Ben's copies each read each sentence as its
    /// writer meant.
    #[test]
    fn through_a_server_one_key_two_papers_cites_each_writers_own() {
        use crate::serve::{self, Server};
        let central = folder("central");
        let tokens = folder("tokens").join(serve::TOKENS_FILE);
        let mut owner = person(&central, "U-own", "Owner");
        let manuscript = owner.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        owner.save_section_body(&intro, "First.\n\nSecond.\n\nThird.").unwrap();
        owner.settle_changes().unwrap();
        let server = Server::new(&central, &tokens);
        let to_ann = Local { server: &server, token: serve::make_token(&tokens, "Ann", serve::WRITER).unwrap() };
        let to_ben = Local { server: &server, token: serve::make_token(&tokens, "Ben", serve::WRITER).unwrap() };
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        ann.connect_server("http://central", &to_ann).unwrap();
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.connect_server("http://central", &to_ben).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        let leaves = ben.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        let text = with_paragraph(&body(&ben, &intro), 2, &citing(&ben, "Third", &leaves));
        ben.save_section_body(&intro, &text).unwrap();
        for _ in 0..3 {
            ann.sync_server(&to_ann, None).unwrap();
            ben.sync_server(&to_ben, None).unwrap();
        }
        let owner = Store::open(&central).unwrap();
        for (who, store) in [("ann", &ann), ("ben", &ben), ("server", &owner)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/leaves"], "{who}: {}", body(store, &intro));
        }
    }

    /// Ann's manuscript goes as a 稿件往返包 to Bo, who is in no share, and comes back with a paragraph citing his own
    /// paper by the key it has with him; Ann takes it, and her share sends it all on to Cara (the share's second member).
    #[test]
    fn a_package_taken_back_and_sent_on_through_a_share_reads_as_written() {
        let (mut ann, mut cara, _, manuscript, intro) = shared();
        cara.add_paper(zhang("Cara's own", "10.1000/cara")).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let text = with_paragraph(&body(&ann, &intro), 0, &citing(&ann, "First", &roots));
        ann.save_section_body(&intro, &text).unwrap();
        rounds(&mut [&mut ann, &mut cara], 1);
        let out = folder("out").join("roots.wispms");
        ann.export_manuscript_package(&manuscript, &out, false).unwrap();
        let mut bo = person(&folder("bo"), "U-bo", "Bo");
        let leaves = bo.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        bo.take_manuscript_package(&out).unwrap();
        faithful(&bo, &body(&bo, &intro), "bo");
        let text = format!("{}\n\n{}", body(&bo, &intro), citing(&bo, "Fourth", &leaves));
        bo.save_section_body(&intro, &text).unwrap();
        let back = folder("back").join("roots.wispms");
        bo.export_manuscript_package(&manuscript, &back, false).unwrap();
        ann.take_manuscript_package(&back).unwrap();
        for proposal in ann.comments(&manuscript).unwrap() {
            faithful(&ann, &proposal.suggestion, "ann's proposal");
            let text = body(&ann, &intro);
            let ids = ann.section_blocks(&intro).unwrap();
            let Some((range, words)) = crate::roundtrip::taking(&text, &proposal, &ids) else { continue };
            let mut now = text.clone();
            now.replace_range(range, &words);
            ann.credit_proposal(&proposal).unwrap();
            ann.save_section_body(&intro, &now).unwrap();
            ann.save_comment(&proposal.taken()).unwrap();
        }
        assert!(body(&ann, &intro).contains("Fourth about 10.1000/leaves"));
        rounds(&mut [&mut ann, &mut cara], 2);
        for (who, store) in [("ann", &ann), ("cara", &cara)] {
            faithful(store, &body(store, &intro), who);
            assert_eq!(meaning(store, &body(store, &intro)), ["10.1000/roots", "10.1000/leaves"], "{who}: {}", body(store, &intro));
        }
    }

    /// What settling costs on a library of 5,000 papers, shared and not, for a text that cites a key no paper has, a
    /// key typed by hand, a kept one and none; and what another's record citing a key costs to put in. Run with
    /// `cargo test -p wisp_core --release settling_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn settling_costs_on_five_thousand_papers() {
        for shared in [false, true] {
            let mut store = person(&folder("big"), "U-big", "Big");
            store.quietly(|store| {
                for n in 0..5000 { store.add_paper(Paper { title: format!("Paper {n}"), doi: format!("10.9999/{n}"), authors: format!("Author{}, A; Second, B", n % 700), year: Some(2000 + n % 20), ..Default::default() })?; }
                Ok(())
            }).unwrap();
            let manuscript = store.create_manuscript("Big", "en").unwrap();
            let section = manuscript.sections[0].id.clone();
            if shared { store.share_to(&folder("big-shared"), "big").unwrap(); }
            store.settle_changes().unwrap();
            let kept = store.list_papers().unwrap()[7].id.clone();
            let kept_key = key_of(&store, &kept);
            store.keep_cite_key(&kept, &kept_key).unwrap();
            let typed = key_of(&store, &store.list_papers().unwrap()[11].id.clone());
            for (label, key) in [("no paper has the key", "Nobody1999".to_string()), ("typed by hand", typed), ("kept", kept_key), ("no key", String::new())] {
                let mut total = std::time::Duration::ZERO;
                for n in 0..40 {
                    let cite = if key.is_empty() { String::new() } else { format!(" [@{key}]") };
                    store.save_section_body(&section, &format!("Text {n}{cite}.\n\nMore {n}.")).unwrap();
                    let at = std::time::Instant::now();
                    store.settle_changes().unwrap();
                    total += at.elapsed();
                }
                eprintln!("shared={shared} {label}: {:?} a settling", total / 40);
            }
        }
        // Another's records put in, each citing a key: read in this copy's keys and held.
        let (mut ann, mut ben, _, _, intro) = shared();
        ben.quietly(|store| {
            for n in 0..5000 { store.add_paper(Paper { title: format!("Paper {n}"), doi: format!("10.9999/{n}"), authors: format!("Zhang{}, A", n % 700), year: Some(2000 + n % 20), ..Default::default() })?; }
            Ok(())
        }).unwrap();
        let roots = ann.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        for n in 0..40 {
            let text = with_paragraph(&body(&ann, &intro), n % 3, &citing(&ann, &format!("Step {n}"), &roots));
            ann.save_section_body(&intro, &text).unwrap();
            ann.settle_changes().unwrap();
            ann.db.execute("UPDATE changes SET sealed = 1", []).unwrap();
        }
        ann.sync_share().unwrap();
        let at = std::time::Instant::now();
        let synced = ben.sync_share().unwrap();
        let cited: i64 = ben.db.query_row("SELECT COUNT(*) FROM changes WHERE keys != '' AND device = 'D-U-ann'", [], |r| r.get(0)).unwrap();
        eprintln!("ben puts in {} records, {cited} of them citing a key, in {:?}", synced.received, at.elapsed());
        faithful(&ben, &body(&ben, &intro), "ben");
    }

    /// Typing keys a letter at a time in a library that is not shared, each step saved and settled: no key is kept or
    /// held, the inbox stays, and undoing the import does what it does where nothing was typed.
    #[test]
    fn typing_in_a_library_not_shared_keeps_nothing() {
        let make = |name: &str| -> (Store, String, String, String) {
            let mut store = person(&folder(name), "U-solo", "Solo");
            let found = crate::sources::Found { papers: vec![Paper { title: "Inbox Li".into(), doi: "10.1000/li".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }], ..Default::default() };
            let (batch, result) = store.import_batch("S-x", "PubMed：x", found, 50, true).unwrap();
            store.add_paper(Paper { title: "Li b".into(), doi: "10.1000/lib".into(), authors: "Li, Na".into(), year: Some(2019), ..Default::default() }).unwrap();
            let manuscript = store.create_manuscript("Solo", "en").unwrap();
            (store, batch.id, result.added[0].id.clone(), manuscript.sections[0].id.clone())
        };
        let (mut typed, batch, li, section) = make("typed");
        let target = key_of(&typed, &typed.list_papers().unwrap().iter().find(|p| p.doi == "10.1000/lib").unwrap().id);
        let inbox_key = key_of(&typed, &li);
        for n in 1..=target.len() {
            typed.save_section_body(&section, &format!("Text [@{}] and [@{inbox_key}].", &target[..n])).unwrap();
            typed.settle_changes().unwrap();
        }
        let rows: i64 = typed.db.query_row("SELECT (SELECT COUNT(*) FROM cite_keys) + (SELECT COUNT(*) FROM cite_held)", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
        assert!(typed.in_inbox(&li).unwrap());
        let undone = typed.undo_batch(&batch).unwrap();
        let (mut plain, plain_batch, _, _) = make("plain");
        let alike = plain.undo_batch(&plain_batch).unwrap();
        assert_eq!((undone.kept.len(), undone.removed), (alike.kept.len(), alike.removed));
    }

    /// Keeping a key of its own for a paper (a package's key, say) moves no other paper's key: the place its own key
    /// had is not given to the next paper of its author and year.
    #[test]
    fn a_key_kept_of_its_own_moves_no_other_papers_key() {
        let mut store = person(&folder("own"), "U-ann", "Ann");
        let roots = store.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let leaves = store.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        // Added one after the other, whatever the clock said (two in one millisecond go by their ids).
        store.db.execute("UPDATE papers SET first_seen_at = CASE id WHEN ?1 THEN '2020-01-01T00:00:00.000Z' ELSE '2020-01-02T00:00:00.000Z' END", [&roots.id]).unwrap();
        assert_eq!((key_of(&store, &roots.id), key_of(&store, &leaves.id)), ("Zhang2021".to_string(), "Zhang2021b".to_string()));
        store.keep_cite_key(&roots.id, "Wei2021").unwrap();
        assert_eq!(key_of(&store, &leaves.id), "Zhang2021b");
        assert_eq!(meaning(&store, "[@Zhang2021] [@Wei2021] [@Zhang2021b]"), ["10.1000/roots", "10.1000/roots", "10.1000/leaves"]);
        let stems = store.add_paper(zhang("Stems and sugar", "10.1000/stems")).unwrap();
        assert_eq!(key_of(&store, &stems.id), "Zhang2021c");
    }
}
