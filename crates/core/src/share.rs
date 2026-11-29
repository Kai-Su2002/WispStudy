//! 共享文件夹: a library several people keep in step through a folder a sync service shares (坚果云, OneDrive,
//! iCloud Drive, a NAS share). The database never goes there. The folder holds:
//!
//! - `wisp-share.json`: what the share is (`ShareInfo`: its id, its name, the form of what is in it).
//! - `devices/<device>/device.json`: who writes from that device (`DeviceInfo`).
//! - `devices/<device>/<first seq>-<last seq>.jsonl`: change records, one JSON object a line, written once and
//!   never again (a `.tmp` renamed when whole). A device writes only into its own folder, so two devices never
//!   write the same file; a device's file may carry records of others it holds (a 稿件往返包 taken in).
//! - `files/<sha256>.<ext>`: the full texts and the pictures of figures, each once, by its bytes.
//!
//! `Store::sync_share` sends the records this library holds that the folder lacks (`share_sent`), and replays the
//! others' (`Store::replay`): each device's records in the order of their numbers, a device whose earlier records
//! are not there yet waiting at the gap; a record whose paper or section has not come yet waits too, holding back
//! only what needs it, and a file or a picture follows its record whenever it comes; one of a newer form stops its
//! device, refused rather than guessed at. Replaying twice, or files arriving late, half
//! written or out of order, changes nothing that was right: a record is put in once, by its device and number.
//! A paper's field goes to the last writer (in the records' order, `changes::ORDER`: a logical clock, then the
//! device; never by when, since two computers' clocks disagree); a section's text merges by block, and a block
//! both sides changed keeps both: this side's in the text, the other's as a proposal (`roundtrip::BOTH`).
//! Shared: papers' records, tags and notes, their files, figures, the glossary, manuscripts and comments. Each
//! person's own: screening, reading state and star, reading places, PDF marks, conversations, settings.
//! A paper another member brings in after this library joined waits in its inbox (`store::INBOX`), as one a search
//! brought in here does: screening is each person's own, so the list is too. What arrives in the round that joins
//! the library (it holds nobody else's records yet) is the library as it was, and goes straight in.

use crate::changes::{self, ADD, BLOCK, COMMENT, Change, FIGURE, FILE, MANUSCRIPT, MOVE, Me, Member, PAPER, REMOVE, SECTION, SET, TERM};
use crate::comment::{self, Comment};
use crate::model::{Paper, new_id};
use crate::roundtrip;
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The form of a shared folder; a newer one is refused.
pub const FORMAT: u32 = 1;
pub const SHARE_FILE: &str = "wisp-share.json";
const DEVICES: &str = "devices";
pub(crate) const FILES: &str = "files";
/// What a round says when another copy wrote under this copy's device id, and this copy took one of its own. Not
/// which computer: two libraries here kept in step with one share, or a library connected to the server this same
/// installation runs, are another copy too.
pub(crate) const RENEWED: &str = "这个文献库所用的设备编号，另一份副本也在用（拷过设置或整个文献库、从备份恢复过，或同一个共享连着这台电脑上的两个文献库，都会这样）：这个文献库已换用一个新编号，改动照常同步。";

/// Two things a round says, the first first; either may be none.
pub(crate) fn told(first: Option<String>, then: Option<String>) -> Option<String> {
    match (first, then) {
        (Some(first), Some(then)) if first != then => Some(format!("{first}{then}")),
        (first, then) => first.or(then),
    }
}

pub(crate) const SCHEMA: &str = r#"
-- The shared folder this library keeps in step with, as this computer reaches it.
CREATE TABLE IF NOT EXISTS share_link (
    share_id TEXT PRIMARY KEY NOT NULL,
    folder TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    joined_at TEXT NOT NULL
);
-- How far each device's records are in the folder.
CREATE TABLE IF NOT EXISTS share_sent (
    share_id TEXT NOT NULL,
    device TEXT NOT NULL,
    upto INTEGER NOT NULL,
    PRIMARY KEY (share_id, device)
);
-- A paper, file or figure another copy has under another id: (entity, their id, ours).
CREATE TABLE IF NOT EXISTS share_aliases (
    entity TEXT NOT NULL,
    theirs TEXT NOT NULL,
    ours TEXT NOT NULL,
    PRIMARY KEY (entity, theirs)
);
-- A device id another copy writes under too (settings or the library copied with it, a backup restored), and
-- the one this copy writes under in its stead (`Store::renew_device`).
CREATE TABLE IF NOT EXISTS device_renewals (
    old TEXT PRIMARY KEY NOT NULL,
    new TEXT NOT NULL,
    at TEXT NOT NULL
);
-- Others' records that came and wait (`Store::replay`), kept so they are tried again though nobody sends them twice.
CREATE TABLE IF NOT EXISTS share_waiting (
    device TEXT NOT NULL,
    seq INTEGER NOT NULL,
    record TEXT NOT NULL,
    PRIMARY KEY (device, seq)
);
-- Records refused for what they name (`sound`): never put in, never waited for.
CREATE TABLE IF NOT EXISTS share_refused (
    device TEXT NOT NULL,
    seq INTEGER NOT NULL,
    entity TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op TEXT NOT NULL,
    PRIMARY KEY (device, seq)
);
-- A file or a figure whose record is in and whose bytes have not come: put in when they do (`Store::put_due`).
-- `tries` and `after`: a fetch that found nothing, or bytes that were not whole, is tried again ever more rarely.
CREATE TABLE IF NOT EXISTS share_due (
    device TEXT NOT NULL,
    seq INTEGER NOT NULL,
    tries INTEGER NOT NULL DEFAULT 0,
    after TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (device, seq)
);
"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ShareInfo {
    pub format: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub app_version: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceInfo {
    pub format: u32,
    pub device: String,
    pub member: Member,
    pub app_version: String,
    pub updated_at: String,
}

/// What replaying others' records did.
pub(crate) struct Replayed {
    pub received: usize,
    pub theirs: usize,
    pub proposals: usize,
    pub waiting: usize,
    pub refused: Option<String>,
    pub from: Vec<String>,
}

/// What one round with the folder did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Synced {
    pub sent: usize,
    pub files_sent: usize,
    pub received: usize,
    /// Of those, the ones not this person's: other members', and nobody's (what a library held before it kept
    /// records). This person's own words, applied elsewhere and coming back, are not among them.
    pub theirs: usize,
    /// Records that came but wait: for earlier ones of their device, or for what they are about.
    pub waiting: usize,
    /// Blocks both sides changed: the other's words wait as proposals.
    pub proposals: usize,
    /// The names of the other members whose records came; never this person's own, and no name for nobody's.
    pub from: Vec<String>,
    /// With a group server: this person's role there (`serve::OWNER`, `WRITER`, `READER`).
    pub role: String,
    /// With a group server that lets this person only read: how many of their changes stayed here, not sent.
    pub kept: usize,
    /// What the person is to be told of the round first: why a device's records were not read (a newer Wisp Study
    /// wrote them), or that this computer took a new device id here (`RENEWED`).
    pub refused: Option<String>,
}

/// The name under `files/` of a file or a picture by its bytes: `<sha256>.<ext>`, or none when the record's hash is
/// not a SHA-256 or its extension not a short run of letters and digits (it could lead anywhere else).
pub(crate) fn file_name(sha: &str, ext: &str) -> Option<String> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return None }
    if !plain_ext(ext) { return None }
    Some(if ext.is_empty() { sha.to_string() } else { format!("{sha}.{ext}") })
}

fn plain_ext(ext: &str) -> bool {
    ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The name under `files/` of the file or picture a record adding a file or a figure names, when it names one.
pub(crate) fn named_file(change: &Change) -> Option<String> {
    if change.op != ADD || (change.entity != FILE && change.entity != FIGURE) { return None }
    let row: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
    file_name(&text(&row, "sha256"), &text(&row, if change.entity == FILE { "format" } else { "ext" }))
}

/// A record that says nothing that could reach past what it is about: a file's or a figure's id, which names its
/// file here, is letters, digits, `-` and `_`; the hash and the extension it is kept by in `files/` are a SHA-256 and
/// a short run of letters and digits (no hash: a file that can never come, `apply`); a field is a plain name.
/// Anyone who can write records (a member, whoever can write the shared folder, a writer's token) could send
/// another, so one is refused whoever sent it.
fn sound(change: &Change) -> bool {
    let plain = |id: &str| !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if change.field.len() > 64 || !change.field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return false }
    if change.entity != FILE && change.entity != FIGURE { return true }
    if !plain(&change.entity_id) { return false }
    if change.op != ADD { return true }
    let row: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
    let (sha, ext) = (text(&row, "sha256"), text(&row, if change.entity == FILE { "format" } else { "ext" }));
    if sha.is_empty() { plain_ext(&ext) } else { file_name(&sha, &ext).is_some() }
}

/// What a record is about (first) and what else must stand here before it can be put in: a record of a device
/// waits behind an earlier one of the same device that waits only when it names what that one is about.
fn needs(change: &Change) -> Vec<(String, String)> {
    let mut out = vec![(change.entity.clone(), change.entity_id.clone())];
    let after: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
    let before: Value = change.before.as_deref().and_then(|b| serde_json::from_str(b).ok()).unwrap_or_default();
    let mut also = vec![];
    match (change.entity.as_str(), change.op.as_str()) {
        (SECTION, _) => also.push((MANUSCRIPT, change.parent.clone())),
        (BLOCK, _) | (COMMENT, _) => {
            also.push((SECTION, change.parent.clone()));
            also.push((BLOCK, change.place.clone()));
            if change.op == MOVE { also.push((SECTION, text(&before, "parent"))) }
        }
        (FILE, ADD) => also.push((PAPER, text(&after, "paper_id"))),
        (FILE, SET) if change.field == "paper_id" => also.push((PAPER, change.after.clone().unwrap_or_default())),
        (FIGURE, ADD) => { also.push((PAPER, text(&after, "paper_id"))); also.push((FILE, text(&after, "resource_id"))) }
        _ => {}
    }
    out.extend(also.into_iter().filter(|(_, id)| !id.is_empty()).map(|(entity, id)| (entity.to_string(), id)));
    // The papers its words cite (`Change::keys`): read in this copy's keys once they are here (`citekeys::awaited`).
    for paper in change.keys.values().filter(|paper| !paper.is_empty()) {
        let wanted = (PAPER.to_string(), paper.clone());
        if !out.contains(&wanted) { out.push(wanted) }
    }
    out
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// A file written whole or not at all: beside it first, then renamed.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
    let partial = path.with_extension(format!("{}.tmp", path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()));
    std::fs::write(&partial, bytes).with_context(|| format!("无法写入 {}", partial.display()))?;
    std::fs::rename(&partial, path).with_context(|| format!("无法写入 {}", path.display()))?;
    Ok(())
}

/// The info of the share at `folder`, refused when a newer Wisp Study made it.
pub fn info(folder: &Path) -> Result<Option<ShareInfo>> {
    let path = folder.join(SHARE_FILE);
    if !path.exists() { return Ok(None) }
    let info: ShareInfo = read_json(&path).ok_or_else(|| anyhow!("{} 读不出来：它不是 Wisp Study 的共享文件夹，或还没有同步完整。", path.display()))?;
    if info.format > FORMAT { bail!("这个共享文件夹由更新版本的 Wisp Study（{}）建立，请升级后再同步。", info.app_version) }
    Ok(Some(info))
}

/// The records a device's file holds, up to the first line that is not whole (a file still being synced).
fn read_log(path: &Path) -> Vec<Change> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let mut out = vec![];
    let mut rest = text.as_str();
    while let Some(end) = rest.find('\n') {
        let line = &rest[..end];
        rest = &rest[end + 1..];
        if line.trim().is_empty() { continue }
        match serde_json::from_str::<Change>(line) {
            Ok(change) => out.push(change),
            Err(_) => break,
        }
    }
    out
}

fn alias(db: &Connection, entity: &str, id: &str) -> Result<String> {
    Ok(db.query_row("SELECT ours FROM share_aliases WHERE entity = ?1 AND theirs = ?2", params![entity, id], |r| r.get(0)).optional()?.unwrap_or_else(|| id.to_string()))
}

fn put_alias(db: &Connection, entity: &str, theirs: &str, ours: &str) -> Result<()> {
    if theirs != ours { db.execute("INSERT OR REPLACE INTO share_aliases(entity, theirs, ours) VALUES (?1, ?2, ?3)", params![entity, theirs, ours])?; }
    Ok(())
}

/// No later record says otherwise of the same field: this one's value is the one to stand. Later is in the records'
/// order (`changes::ORDER`: their logical clock, then device, then number), so a change made after seeing another's
/// stands over it whatever either computer's clock said.
fn wins(db: &Connection, change: &Change) -> Result<bool> {
    let later: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM changes WHERE entity = ?1 AND entity_id = ?2 AND field = ?3 AND op IN ('add', 'set') AND (clock > ?4 OR (clock = ?4 AND device > ?5) OR (clock = ?4 AND device = ?5 AND seq > ?6)))",
        params![change.entity, change.entity_id, change.field, change.clock, change.device, change.seq],
        |r| r.get(0),
    )?;
    Ok(!later)
}

/// What happened to one record replayed.
enum Applied {
    Done,
    /// What it is about has not come yet.
    Waits,
    /// A block both changed: theirs waits as a proposal.
    Proposed,
}

/// A section's blocks as they stand here: (id, piece).
fn section_pieces(db: &Connection, section: &str) -> Result<Option<Vec<(String, String)>>> {
    let body: Option<String> = db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).optional()?;
    let Some(body) = body else { return Ok(None) };
    let mut stmt = db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
    let ids: Vec<String> = stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let ranges = changes::pieces(&body);
    let ids = if ids.len() == ranges.len() { ids } else { ranges.iter().map(|_| new_id("B")).collect() };
    Ok(Some(ids.into_iter().zip(ranges).map(|(id, range)| (id, body[range].to_string())).collect()))
}

fn write_pieces(db: &Connection, section: &str, list: &[(String, String)]) -> Result<()> {
    let texts: Vec<String> = list.iter().map(|(_, text)| text.clone()).collect();
    let body = changes::joined(&texts);
    db.execute("UPDATE manuscript_sections SET body = ?2, updated_at = ?3 WHERE id = ?1", params![section, body, now_iso()])?;
    db.execute("DELETE FROM section_blocks WHERE section_id = ?1", [section])?;
    for (position, (id, text)) in list.iter().enumerate() {
        use sha2::{Digest, Sha256};
        let hash: String = Sha256::digest(changes::key(text).as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        db.execute("INSERT INTO section_blocks(section_id, position, block_id, hash) VALUES (?1, ?2, ?3, ?4)", params![section, position as i64, id, hash])?;
    }
    Ok(())
}

/// The section a block stands in here, the one its record names first.
fn block_home(db: &Connection, block: &str, named: &str) -> Result<Option<String>> {
    let named_has: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM section_blocks WHERE section_id = ?1 AND block_id = ?2)", params![named, block], |r| r.get(0))?;
    if named_has { return Ok(Some(named.to_string())) }
    Ok(db.query_row("SELECT section_id FROM section_blocks WHERE block_id = ?1 LIMIT 1", [block], |r| r.get(0)).optional()?)
}

fn proposal(db: &Connection, change: &Change, names: &HashMap<String, String>, kind: &str, quote: &str, suggestion: &str) -> Result<()> {
    let made = Comment { id: new_id("C"), manuscript_id: change.manuscript.clone(), section_id: change.parent.clone(), quote: quote.trim().into(), author: names.get(&change.member).cloned().unwrap_or_default(), origin: comment::MEMBER.into(), suggestion: suggestion.trim().into(), state: comment::OPEN.into(), created_at: now_iso(), member: change.member.clone(), proposal: kind.into(), ..Default::default() };
    comment::insert_comment(db, &made)?;
    Ok(())
}

/// Not here, and nothing on its way will bring it: it was here once (its `add` is held) or went (its removal is
/// held, this side's or another's put in), or its `add` was refused. What is about it does not wait for it.
fn settled(db: &Connection, entity: &str, id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM changes WHERE entity = ?1 AND entity_id = ?2 AND op IN ('add', 'remove')) OR EXISTS(SELECT 1 FROM share_refused WHERE entity = ?1 AND entity_id = ?2 AND op = 'add')",
        params![entity, id],
        |r| r.get(0),
    )?)
}

/// Any record of the block is held, or was refused: it is not on its way.
fn known(db: &Connection, block: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE entity = 'block' AND entity_id = ?1) OR EXISTS(SELECT 1 FROM share_refused WHERE entity = 'block' AND entity_id = ?1)", [block], |r| r.get(0))?)
}

/// A block put into a section by a record (its `add`, or a `move` into it): what it was put after, and where the
/// record stands among the records.
struct Put {
    block: String,
    place: String,
    order: (i64, String, i64),
}

/// The puts into `section` the records hold, oldest first. A record stands by the clock it was written with: a later
/// edit of a block folded into its `add` moves that record's clock on (`changes::write`), so a record counts as no
/// later than any later one of its device (the least clock from it on). The records a device folds into are sent in
/// one round, so every copy that has them counts them alike.
fn puts(db: &Connection, section: &str) -> Result<Vec<Put>> {
    let mut stmt = db.prepare("SELECT entity_id, place, device, seq FROM changes WHERE entity = 'block' AND op IN ('add', 'move') AND parent = ?1")?;
    let rows: Vec<(String, String, String, i64)> = stmt.query_map([section], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut first: BTreeMap<String, i64> = BTreeMap::new();
    for (_, _, device, seq) in &rows { let at = first.entry(device.clone()).or_insert(*seq); *at = (*at).min(*seq); }
    let mut least: HashMap<(String, i64), i64> = HashMap::new();
    for (device, from) in first {
        let mut stmt = db.prepare("SELECT seq, clock FROM changes WHERE device = ?1 AND seq >= ?2 ORDER BY seq DESC")?;
        let later: Vec<(i64, i64)> = stmt.query_map(params![device, from], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut low = i64::MAX;
        for (seq, clock) in later { low = low.min(clock); least.insert((device.clone(), seq), low); }
    }
    let mut out: Vec<Put> = rows.into_iter().map(|(block, place, device, seq)| Put { block, place, order: (least.get(&(device.clone(), seq)).copied().unwrap_or(0), device, seq) }).collect();
    out.sort_by(|a, b| a.order.cmp(&b.order));
    Ok(out)
}

/// The puts in the order RGA gives them: each right after the latest put of its place before it (one whose place
/// was never put here before it: at the start), the later of two put after the same one first, as a paragraph typed
/// there now is, and after each what was put after it. A put of a block since taken out or moved away keeps its
/// spot, so what was put after it lands where it would have.
fn ranked(puts: &[Put]) -> Vec<usize> {
    let n = puts.len();
    let mut latest: HashMap<&str, usize> = HashMap::new();
    let mut children: Vec<Vec<usize>> = vec![vec![]; n + 1];
    for (i, put) in puts.iter().enumerate() {
        let parent = if put.place.is_empty() { n } else { latest.get(put.place.as_str()).copied().unwrap_or(n) };
        children[parent].push(i);
        latest.insert(put.block.as_str(), i);
    }
    let mut out = Vec::with_capacity(n);
    let mut stack = children[n].clone();
    while let Some(i) = stack.pop() {
        out.push(i);
        stack.extend(children[i].iter().copied());
    }
    out
}

/// Of each block, its last put here: where it stands.
fn last_puts(puts: &[Put]) -> HashMap<&str, usize> {
    puts.iter().enumerate().map(|(i, put)| (put.block.as_str(), i)).collect()
}

/// The section's blocks in the order their last puts stand in (`ranked`), so every copy that holds the same records
/// has them in one order, whichever came first; a block no record put here keeps to the block before it. The last
/// one ends with its words, as a text written straight through does.
fn arrange(db: &Connection, section: &str, pieces: Vec<(String, String)>) -> Result<Vec<(String, String)>> {
    let puts = puts(db, section)?;
    let last = last_puts(&puts);
    let ranks: Vec<String> = {
        let standing: BTreeSet<&str> = pieces.iter().map(|(id, _)| id.as_str()).collect();
        ranked(&puts).into_iter().filter(|&i| last.get(puts[i].block.as_str()) == Some(&i) && standing.contains(puts[i].block.as_str())).map(|i| puts[i].block.clone()).collect()
    };
    let recorded: BTreeSet<&str> = ranks.iter().map(String::as_str).collect();
    let (mut out, mut groups, mut owner): (Vec<(String, String)>, HashMap<String, Vec<(String, String)>>, Option<String>) = (vec![], HashMap::new(), None);
    for (id, words) in pieces {
        if recorded.contains(id.as_str()) {
            owner = Some(id.clone());
            groups.entry(id.clone()).or_default().push((id, words));
        } else if let Some(owner) = &owner {
            groups.entry(owner.clone()).or_default().push((id, words));
        } else {
            out.push((id, words));
        }
    }
    for id in &ranks { out.extend(groups.remove(id).unwrap_or_default()) }
    if let Some((_, words)) = out.last_mut() { words.truncate(words.trim_end().len()) }
    Ok(out)
}

/// Where a block taken out of `section` stood, as the records order it: the standing block before it (true), or
/// at the start the one after it (false).
fn neighbour(db: &Connection, section: &str, pieces: &[(String, String)], block: &str) -> Result<Option<(String, bool)>> {
    let puts = puts(db, section)?;
    let last = last_puts(&puts);
    let standing: BTreeSet<&str> = pieces.iter().map(|(id, _)| id.as_str()).collect();
    let live = |i: usize| last.get(puts[i].block.as_str()) == Some(&i) && standing.contains(puts[i].block.as_str());
    let order = ranked(&puts);
    let Some(at) = order.iter().position(|&i| puts[i].block == block && last.get(block) == Some(&i)) else { return Ok(None) };
    if let Some(&i) = order[..at].iter().rev().find(|&&i| live(i)) { return Ok(Some((puts[i].block.clone(), true))) }
    Ok(order[at + 1..].iter().find(|&&i| live(i)).map(|&i| (puts[i].block.clone(), false)))
}

/// Another's words of a block this side took out: a proposal to put them back where it stood (`roundtrip::ADD`, as a
/// 稿件往返包 does), one however often they write on; the person decides.
fn propose_back(db: &Connection, change: &Change, names: &HashMap<String, String>) -> Result<Applied> {
    let Some(pieces) = section_pieces(db, &change.parent)? else { return Ok(Applied::Done) };
    let words = changes::key(change.after.as_deref().unwrap_or_default()).to_string();
    let waiting = proposed_back(db, &change.member, &change.entity_id)?;
    if words.is_empty() { forget(db, &waiting)?; return Ok(Applied::Done) }
    let near = neighbour(db, &change.parent, &pieces, &change.entity_id)?.and_then(|(id, before)| pieces.iter().find(|(held, _)| *held == id).map(|(_, text)| (text.clone(), before)));
    let (quote, suggestion) = match near {
        Some((text, true)) => (text.trim().to_string(), format!("{}\n\n{words}", changes::key(&text))),
        Some((text, false)) => (text.trim().to_string(), format!("{words}\n\n{}", changes::key(&text))),
        None => (String::new(), words.clone()),
    };
    let blocks = serde_json::to_string(&[(words, change.entity_id.clone())])?;
    match waiting.split_first() {
        Some((kept, rest)) => {
            db.execute("UPDATE manuscript_comments SET section_id = ?2, quote = ?3, suggestion = ?4, blocks = ?5, created_at = ?6 WHERE id = ?1", params![kept, change.parent, quote, suggestion, blocks, now_iso()])?;
            forget(db, rest)?;
        }
        None => {
            let made = Comment { id: new_id("C"), manuscript_id: change.manuscript.clone(), section_id: change.parent.clone(), quote, author: names.get(&change.member).cloned().unwrap_or_default(), origin: comment::MEMBER.into(), suggestion, state: comment::OPEN.into(), created_at: now_iso(), member: change.member.clone(), proposal: roundtrip::ADD.into(), blocks, ..Default::default() };
            comment::insert_comment(db, &made)?;
        }
    }
    Ok(Applied::Proposed)
}

/// Their proposals, still waiting, to put back a block this side took out.
fn proposed_back(db: &Connection, member: &str, block: &str) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT id FROM manuscript_comments WHERE member = ?1 AND origin = ?2 AND proposal = ?3 AND state = ?4 AND instr(blocks, ?5) > 0 ORDER BY created_at, id")?;
    Ok(stmt.query_map(params![member, comment::MEMBER, roundtrip::ADD, comment::OPEN, format!("\"{block}\"")], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// The latest outline of a manuscript the records hold, put in again: after a section came back.
fn refit_outline(db: &Connection, manuscript: &str) -> Result<()> {
    let latest: Option<Option<String>> = db.query_row(&format!("SELECT after FROM changes WHERE entity = 'manuscript' AND entity_id = ?1 AND field = ?2 ORDER BY {} LIMIT 1", changes::ORDER_LAST), params![manuscript, changes::OUTLINE], |r| r.get(0)).optional()?;
    let Some(order) = latest.flatten().and_then(|after| serde_json::from_str::<Vec<(String, i64)>>(&after).ok()) else { return Ok(()) };
    put_outline(db, manuscript, &order)
}

/// The sections of a manuscript in the order of an outline, with its levels; those it does not name after them in
/// the order their records put them in (one with no record first, then by id), so every copy stands them alike.
fn put_outline(db: &Connection, manuscript: &str, order: &[(String, i64)]) -> Result<()> {
    let here: Vec<String> = {
        let mut stmt = db.prepare("SELECT id FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
        stmt.query_map([manuscript], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let mut position = 0i64;
    for (id, level) in order.iter().filter(|(id, _)| here.contains(id)) {
        db.execute("UPDATE manuscript_sections SET position = ?2, level = ?3 WHERE id = ?1", params![id, position, level])?;
        position += 1;
    }
    let mut rest: Vec<(Option<(i64, String, i64)>, String)> = vec![];
    for id in here.into_iter().filter(|id| !order.iter().any(|(o, _)| o == id)) {
        let first: Option<(i64, String, i64)> = db.query_row(&format!("SELECT clock, device, seq FROM changes WHERE entity = 'section' AND entity_id = ?1 AND op = 'add' ORDER BY {} LIMIT 1", changes::ORDER), [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        rest.push((first, id));
    }
    rest.sort();
    for (_, id) in rest {
        db.execute("UPDATE manuscript_sections SET position = ?2 WHERE id = ?1", params![id, position])?;
        position += 1;
    }
    Ok(())
}

/// A name for a file or a picture here, made where nothing is (`create_new`): on a disk that does not tell `R-x` from
/// `r-x` another's id never lands on a file already here. False when one is there.
fn reserve(path: &Path) -> std::io::Result<bool> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// The local path of a new file or picture under `folder`: `id` (or, taken, a fresh one of `prefix`) reserved.
fn reserved(root: &Path, folder: &str, id: &str, ext: &str, prefix: &str) -> std::io::Result<(String, String)> {
    let mut id = id.to_string();
    for _ in 0..8 {
        let relative = if ext.is_empty() { format!("{folder}/{id}") } else { format!("{folder}/{id}.{ext}") };
        if reserve(&root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR)))? { return Ok((id, relative)) }
        id = new_id(prefix);
    }
    Err(std::io::Error::other("no free name"))
}

/// An error that may pass (the database busy with another program, a disk that failed for a moment): the record is
/// tried again, not set aside.
fn passing(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.downcast_ref::<std::io::Error>().is_some()
            || cause.downcast_ref::<rusqlite::Error>().is_some_and(|e| {
                use rusqlite::ErrorCode as Code;
                // What the computer could not do just now, not what the record asks for: a full disk or a failed read is
                // no reason to refuse a record for good (refused, nothing about what it names would wait for it again).
                matches!(e.sqlite_error_code(), Some(Code::DatabaseBusy | Code::DatabaseLocked | Code::DiskFull | Code::SystemIoFailure | Code::OutOfMemory | Code::CannotOpen | Code::ReadOnly | Code::OperationInterrupted | Code::FileLockingProtocolFailed | Code::PermissionDenied | Code::DatabaseCorrupt | Code::NotADatabase))
            })
    })
}

/// When a file not fetched, or not whole, is tried next: a minute, then twice as long each time, at most a day.
fn later(tries: i64) -> String {
    let wait = 60i64.saturating_mul(1i64 << tries.clamp(0, 11)).min(86_400);
    (chrono::Utc::now() + chrono::Duration::seconds(wait)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A section this side took out, made again as it stood when it went: its words from the record of its removal,
/// its blocks under the ids their records last gave them, at the end of its manuscript (where the other side, whose
/// copy kept it, puts it after this side's outline). Its manuscript's id, or none when no record says what it was.
fn restore_section(db: &Connection, section: &str) -> Result<Option<String>> {
    let removal: Option<(Option<String>, String, String)> = db.query_row(&format!("SELECT before, manuscript, keys FROM changes WHERE entity = 'section' AND entity_id = ?1 AND op = 'remove' ORDER BY {} LIMIT 1", changes::ORDER_LAST), [section], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((before, manuscript, keys)) = removal else { return Ok(None) };
    let Some(row) = before.and_then(|b| serde_json::from_str::<Value>(&b).ok()) else { return Ok(None) };
    let held: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1)", [&manuscript], |r| r.get(0))?;
    if !held { return Ok(None) }
    let position: i64 = db.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM manuscript_sections WHERE manuscript_id = ?1", [&manuscript], |r| r.get(0))?;
    let kind = Some(text(&row, "kind")).filter(|k| crate::manuscript::is_kind(k)).unwrap_or_else(|| "other".into());
    db.execute("INSERT INTO manuscript_sections(id, manuscript_id, position, name, kind, body, updated_at, bare, level) VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8)", params![section, manuscript, position, text(&row, "name"), kind, now_iso(), number(&row, "bare"), number(&row, "level").max(1)])?;
    // Each block the records last left in it, with its words then (in this copy's keys), in the order they were first put in.
    let mut stmt = db.prepare(&format!("SELECT entity_id, op, parent, after, keys FROM changes WHERE entity = 'block' AND aside = 0 AND entity_id IN (SELECT entity_id FROM changes WHERE entity = 'block' AND parent = ?1) ORDER BY {}", changes::ORDER))?;
    let rows: Vec<(String, String, String, Option<String>, String)> = stmt.query_map([section], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut here = crate::citekeys::Here::new(db);
    let mut last: Vec<(String, String, String)> = vec![];
    for (id, op, parent, after, keys) in rows {
        let at = last.iter().position(|(held, ..)| *held == id);
        let words = changes::key(after.as_deref().unwrap_or_default());
        match (op.as_str(), at) {
            (ADD | SET, Some(at)) => (last[at].1, last[at].2) = (parent, crate::citekeys::local(&mut here, words, &changes::keys_read(&keys))?),
            (ADD | SET, None) => { let words = crate::citekeys::local(&mut here, words, &changes::keys_read(&keys))?; last.push((id, parent, words)) }
            (MOVE, Some(at)) => last[at].1 = parent,
            (REMOVE, Some(at)) => { last.remove(at); }
            _ => {}
        }
    }
    let mut free: Vec<(String, String)> = last.into_iter().filter(|(_, parent, _)| parent == section).map(|(id, _, words)| (id, words)).collect();
    // The text it had, in this copy's keys: the removal may be another's.
    let body = crate::citekeys::local(&mut here, &text(&row, "body"), &changes::keys_read(&keys))?;
    let mut pieces: Vec<(String, String)> = vec![];
    for range in changes::pieces(&body) {
        let piece = body[range].to_string();
        let mut found = None;
        for (n, (_, words)) in free.iter().enumerate() { if crate::citekeys::same(&mut here, words, changes::key(&piece))? { found = Some(n); break } }
        let id = match found { Some(n) => free.remove(n).0, None => new_id("B") };
        pieces.push((id, piece));
    }
    write_pieces(db, section, &pieces)?;
    Ok(Some(manuscript))
}

/// Another's change of words in a section this side took out: the section comes back (`restore_section`) with a word
/// of whose change brought it (`roundtrip::SECTION_ADDED`), as a 稿件往返包 does, so nothing they wrote is lost.
fn bring_back(db: &Connection, section: &str, change: &Change, names: &HashMap<String, String>) -> Result<bool> {
    let Some(manuscript) = restore_section(db, section)? else { return Ok(false) };
    // Where the outline that stands puts it, as on the copy that kept it.
    refit_outline(db, &manuscript)?;
    proposal(db, &Change { parent: section.into(), manuscript, ..change.clone() }, names, roundtrip::SECTION_ADDED, "", "")?;
    Ok(true)
}

/// Their proposals of this block still waiting here (`roundtrip::BOTH`, open), oldest first: known by their words,
/// those of their records of it set aside as proposals.
fn standing(db: &Connection, change: &Change, section: &str) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT after, keys FROM changes WHERE entity = 'block' AND entity_id = ?1 AND member = ?2 AND op = 'set' AND aside = 1")?;
    let rows: Vec<(Option<String>, String)> = stmt.query_map(params![change.entity_id, change.member], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    // Their words in this copy's keys, as the proposals made of them were written.
    let mut here = crate::citekeys::Here::new(db);
    let mut theirs: Vec<String> = vec![];
    for (after, keys) in rows { theirs.push(crate::citekeys::local(&mut here, changes::key(after.as_deref().unwrap_or_default()), &changes::keys_read(&keys))?) }
    let mut stmt = db.prepare("SELECT id, suggestion FROM manuscript_comments WHERE section_id = ?1 AND member = ?2 AND origin = ?3 AND proposal = ?4 AND state = ?5 ORDER BY created_at, id")?;
    let open: Vec<(String, String)> = stmt.query_map(params![section, change.member, comment::MEMBER, roundtrip::BOTH, comment::OPEN], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, suggestion) in open {
        let mut found = false;
        for words in &theirs { if crate::citekeys::same(&mut here, words, suggestion.trim())? { found = true; break } }
        if found { out.push(id) }
    }
    Ok(out)
}

/// Proposals their latest words leave with nothing to propose.
fn forget(db: &Connection, proposals: &[String]) -> Result<()> {
    for id in proposals { db.execute("DELETE FROM manuscript_comments WHERE id = ?1", [id])?; }
    Ok(())
}

/// A file's or figure's record whose bytes are not in `files/` (yet, or whole): it goes in, its file when it comes.
fn due(db: &Connection, change: &Change) -> Result<Applied> {
    db.execute("INSERT OR IGNORE INTO share_due(device, seq) VALUES (?1, ?2)", params![change.device, change.seq])?;
    Ok(Applied::Done)
}

/// A file or a figure taken out: its bytes are waited for no more.
fn undue(db: &Connection, entity: &str, id: &str) -> Result<()> {
    db.execute("DELETE FROM share_due WHERE (device, seq) IN (SELECT device, seq FROM changes WHERE entity = ?1 AND entity_id = ?2 AND op = 'add')", params![entity, id])?;
    Ok(())
}

fn sha256_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The records whose files are due, each with when it is to be tried next (empty: now).
fn due_records(db: &Connection) -> Result<Vec<(Change, String)>> {
    let columns = changes::CHANGE_COLUMNS.split(", ").map(|c| format!("c.{c}")).collect::<Vec<_>>().join(", ");
    let mut stmt = db.prepare(&format!("SELECT {columns}, d.after FROM changes c JOIN share_due d ON d.device = c.device AND d.seq = c.seq"))?;
    Ok(stmt.query_map([], |r| Ok((read_change(r)?, r.get(17)?)))?.collect::<rusqlite::Result<_>>()?)
}

fn text(value: &Value, field: &str) -> String {
    match value.get(field) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn number(value: &Value, field: &str) -> i64 {
    value.get(field).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0)
}

/// A paper as the shared part of its record makes it, the rest as a new paper has it.
fn paper_from(id: &str, view: &Value) -> Paper {
    let authors: Vec<String> = serde_json::from_str(&text(view, "authors")).unwrap_or_default();
    let now = now_iso();
    Paper {
        id: id.into(), title: text(view, "title"), abstract_text: text(view, "abstract"), authors: authors.join("; "), journal: text(view, "journal"),
        year: text(view, "year").parse().ok(), publication_status: Some(text(view, "publication_state")).filter(|s| !s.is_empty()).unwrap_or_else(|| "unknown".into()),
        url: text(view, "url"), source: text(view, "source"), tags: serde_json::from_str(&text(view, "tags")).unwrap_or_default(), notes: text(view, "notes"),
        volume: text(view, "volume"), issue: text(view, "issue"), pages: text(view, "pages"), doi: text(view, "doi"), pmid: text(view, "pmid"),
        // When it came here: a paper that comes later never takes a key from one already here (`cite::Index`).
        screening: "pending".into(), reading: "unread".into(), added_at: now.clone(), updated_at: now, ..Default::default()
    }
}

/// One shared field of a paper written here.
fn set_paper_field(db: &Connection, paper: &str, field: &str, value: Option<&str>) -> Result<()> {
    let value = value.unwrap_or_default();
    match field {
        "doi" | "pmid" => {
            db.execute("DELETE FROM paper_identifiers WHERE paper_id = ?1 AND namespace = ?2", params![paper, field])?;
            if !value.is_empty() { db.execute("INSERT OR IGNORE INTO paper_identifiers(paper_id, namespace, value) VALUES (?1, ?2, ?3)", params![paper, field, value])?; }
        }
        "trashed" => {
            if value == "1" { db.execute("INSERT OR IGNORE INTO trashed_papers(paper_id, deleted_at) VALUES (?1, ?2)", params![paper, now_iso()])?; } else { db.execute("DELETE FROM trashed_papers WHERE paper_id = ?1", [paper])?; }
        }
        "year" => { db.execute("UPDATE papers SET year = ?2 WHERE id = ?1", params![paper, value.parse::<i64>().ok()])?; }
        "title" => { db.execute("UPDATE papers SET title = ?2, title_key = ?3 WHERE id = ?1", params![paper, value, crate::model::title_key(value)])?; }
        _ => {
            let column = match field { "authors" => "authors_json", "tags" => "tags_json", other => other };
            if !changes::PAPER_FIELDS.contains(&field) { return Ok(()) }
            db.execute(&format!("UPDATE papers SET {column} = ?2 WHERE id = ?1"), params![paper, value])?;
        }
    }
    Ok(())
}

fn refresh_view(db: &Connection, paper: &str) -> Result<()> {
    if let Some(view) = changes::paper_view(db, paper)? {
        db.execute("INSERT INTO paper_views(paper_id, view) VALUES (?1, ?2) ON CONFLICT(paper_id) DO UPDATE SET view = excluded.view", params![paper, view.to_string()])?;
    }
    Ok(())
}

/// The device id this copy of a library writes under for the installation's `device`: the one it took in its
/// stead (`device_renewals`, followed to the last), or `device` itself. `Store::open` writes under it.
pub(crate) fn renewed_device(db: &Connection, device: &str) -> Result<String> {
    Ok(renewed(&renewals(db)?, device))
}

/// The device ids this copy gave up, each with the one it took in its stead.
fn renewals(db: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt = db.prepare("SELECT old, new FROM device_renewals")?;
    Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// What a store open since before this copy took a device id of its own (`Store::renew_device`) wrote under the
/// old one, put under `device`, the one this copy writes under: it never left. Everything this copy had under the
/// old id was sealed or moved when it took the new one, and all that comes under it is put in sealed, so a record
/// there not sealed was written here since. Until that store takes the new id up (`Store::own_device`, which the
/// window's runs with every reload), each round does this before it reads what goes and before anything comes.
fn gather_strays(db: &Connection, device: &str) -> Result<()> {
    let renewals = renewals(db)?;
    for old in renewals.keys() {
        if renewed(&renewals, old) != device { continue }
        let strays: Vec<i64> = {
            let mut stmt = db.prepare("SELECT seq FROM changes WHERE device = ?1 AND sealed = 0 ORDER BY seq")?;
            stmt.query_map([old], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for seq in strays {
            let next: i64 = db.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM changes WHERE device = ?1", [device], |r| r.get(0))?;
            db.execute("UPDATE changes SET device = ?3, seq = ?4 WHERE device = ?1 AND seq = ?2", params![old, seq, device, next])?;
        }
    }
    Ok(())
}

/// The id a device id was renewed to in this copy, followed to the last (`device_renewals`); itself when it was not.
fn renewed(renewals: &HashMap<String, String>, device: &str) -> String {
    let mut at = device.to_string();
    for _ in 0..=renewals.len() {
        match renewals.get(&at) {
            Some(next) => at = next.clone(),
            None => break,
        }
    }
    at
}

impl Store {
    /// The shared folder this library keeps in step with, when its folder is reachable here.
    pub fn share(&self) -> Result<Option<(ShareInfo, PathBuf)>> {
        let link: Option<(String, String)> = self.db.query_row("SELECT share_id, folder FROM share_link LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((id, folder)) = link else { return Ok(None) };
        let folder = PathBuf::from(folder);
        match info(&folder)? {
            Some(info) if info.id == id => Ok(Some((info, folder))),
            _ => bail!("共享文件夹 {} 不在了，或已不是这个文献库的共享文件夹：在这台电脑上重新选一次。", folder.display()),
        }
    }

    /// Keep this library in step with `folder`: a share there is joined, an empty folder becomes one (named
    /// `name`). Everything the library held before it kept records is recorded once, as nobody's in particular,
    /// so that the others receive it. Then one round of `sync_share`.
    pub fn share_to(&mut self, folder: &Path, name: &str) -> Result<(ShareInfo, Synced)> {
        std::fs::create_dir_all(folder).with_context(|| format!("无法打开文件夹 {}", folder.display()))?;
        let info = match info(folder)? {
            Some(info) => info,
            None => {
                let used = std::fs::read_dir(folder)?.filter_map(|e| e.ok()).any(|e| !e.file_name().to_string_lossy().starts_with('.'));
                if used { bail!("{} 里已经有别的文件：选一个空文件夹来新建共享，或选别人已经建好的共享文件夹。", folder.display()) }
                let info = ShareInfo { format: FORMAT, id: new_id("H"), name: name.trim().to_string(), created_at: now_iso(), app_version: env!("CARGO_PKG_VERSION").into() };
                write_whole(&folder.join(SHARE_FILE), &serde_json::to_vec_pretty(&info)?)?;
                info
            }
        };
        let other: Option<String> = self.db.query_row("SELECT share_id FROM share_link WHERE share_id != ?1 LIMIT 1", [&info.id], |r| r.get(0)).optional()?;
        if other.is_some() { bail!("这个文献库已经和另一个共享文件夹同步；先停止那个共享。") }
        self.db.execute("INSERT INTO share_link(share_id, folder, name, joined_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(share_id) DO UPDATE SET folder = excluded.folder", params![info.id, folder.display().to_string(), info.name, now_iso()])?;
        self.own_device()?;
        self.record_everything()?;
        let synced = self.sync_share()?;
        Ok((info, synced))
    }

    /// Stop keeping the library in step: the link goes, the folder and the library stay as they are.
    pub fn leave_share(&mut self) -> Result<()> {
        self.db.execute("DELETE FROM share_link", [])?;
        Ok(())
    }

    /// Records, as nobody's, of what the library holds that no record says: papers, files, figures, terms, and
    /// manuscripts written before records were kept (with their sections, blocks and comments).
    pub(crate) fn record_everything(&mut self) -> Result<()> {
        self.settle_changes()?;
        // What the keys written before it was shared name here goes with it (`citekeys::hold_written`), and so does a
        // paper a record written then cites, whether or not it waits in this person's inbox.
        crate::citekeys::hold_written(&self.db)?;
        let device = self.me().device.clone();
        let now = now_iso();
        for paper in crate::citekeys::named_by_records(&self.db)? {
            self.db.execute("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op) SELECT ?1, '', ?2, '', 'paper', ?3, 'cited' WHERE EXISTS(SELECT 1 FROM papers WHERE id = ?3) AND ?3 NOT IN (SELECT paper_id FROM paper_views)", params![now, device, paper])?;
        }
        let queue = |sql: &str| -> Result<()> { self.db.execute(sql, params![now, device])?; Ok(()) };
        queue("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op) SELECT ?1, '', ?2, '', 'paper', id, 'touch' FROM papers WHERE id NOT IN (SELECT paper_id FROM paper_views)")?;
        let json = |columns: &[&str]| -> String { format!("json_object({})", columns.iter().map(|c| format!("'{c}', {c}")).collect::<Vec<_>>().join(", ")) };
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'manuscript', id, 'insert', {} FROM manuscripts WHERE id NOT IN (SELECT entity_id FROM changes WHERE entity = 'manuscript' AND op = 'add')", json(&["title", "language", "removed_at", "cite_style", "requirement"])))?;
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'section', id, 'insert', {} FROM manuscript_sections WHERE id NOT IN (SELECT entity_id FROM changes WHERE entity = 'section' AND op = 'add') ORDER BY manuscript_id, position", json(&["manuscript_id", "position", "name", "kind", "body", "level", "bare"])))?;
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'comment', id, 'insert', {} FROM manuscript_comments WHERE origin != 'member' AND id NOT IN (SELECT entity_id FROM changes WHERE entity = 'comment' AND op = 'add')", json(&["manuscript_id", "section_id", "quote", "body", "author", "origin", "suggestion", "replaced", "state", "created_at"])))?;
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'file', id, 'insert', {} FROM resources WHERE id NOT IN (SELECT entity_id FROM changes WHERE entity = 'file' AND op = 'add')", json(&["paper_id", "resource_type", "title", "format", "size_bytes", "sha256", "added_at", "note", "local_path"])))?;
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'figure', id, 'insert', {} FROM figures WHERE id NOT IN (SELECT entity_id FROM changes WHERE entity = 'figure' AND op = 'add')", json(&["paper_id", "resource_id", "page", "bbox", "label", "legend", "notes", "tags_json", "local_path", "width", "height", "origin", "file_name", "added_at"])))?;
        queue(&format!("INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, new) SELECT ?1, '', ?2, '', 'term', zh || '|' || language, 'insert', {} FROM glossary_terms WHERE zh || '|' || language NOT IN (SELECT entity_id FROM changes WHERE entity = 'term' AND op = 'add')", json(&["zh", "other", "language", "created_at"])))?;
        self.settle_changes()
    }

    /// One round with the shared folder: this library's records the folder lacks are sent, the others' replayed.
    pub fn sync_share(&mut self) -> Result<Synced> {
        let Some((info, folder)) = self.share()? else { bail!("这个文献库没有共享文件夹。") };
        let mut synced = Synced::default();
        self.own_device()?;
        self.send(&info, &folder, &mut synced)?;
        // What sending had to say stays, whatever receiving says after it.
        let sent = synced.refused.take();
        self.receive(&folder, &mut synced)?;
        synced.refused = told(sent, synced.refused.take());
        Ok(synced)
    }

    fn send(&mut self, info: &ShareInfo, folder: &Path, synced: &mut Synced) -> Result<()> {
        self.settle_changes()?;
        if self.me().device.is_empty() { bail!("这台电脑还没有设备编号，不能同步。") }
        // What the folder holds under this copy's device id is what this copy holds there; else another copy writes
        // under the same id, and this one takes its own before anything of it goes.
        let records = self.folder_records(folder);
        let under_mine: Vec<&Change> = records.iter().filter(|c| c.device == self.me().device).collect();
        if let Some(agreed) = self.device_clash(&under_mine)? {
            self.renew_device(&agreed)?;
            synced.refused = Some(RENEWED.into());
        }
        let me = self.me().clone();
        let mine = folder.join(DEVICES).join(&me.device);
        let device = DeviceInfo { format: FORMAT, device: me.device.clone(), member: Member { id: me.member.clone(), name: me.name.clone(), color: me.color.clone() }, app_version: env!("CARGO_PKG_VERSION").into(), updated_at: now_iso() };
        write_whole(&mine.join("device.json"), &serde_json::to_vec_pretty(&device)?)?;
        // What the folder already has of every device: none of it is sent again.
        let mut there: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
        for change in records { there.entry(change.device).or_default().insert(change.seq); }
        // Read and sealed at once, before anything is written: what goes is what stays here.
        let (sent, going) = self.outgoing(&info.id, &there, None)?;
        // The files and pictures the records name, each once by its bytes.
        for change in going.iter().filter(|c| (c.entity == FILE || c.entity == FIGURE) && c.op == ADD) {
            let row: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
            let (sha, ext) = (text(&row, "sha256"), if change.entity == FILE { text(&row, "format") } else { text(&row, "ext") });
            let Some(name) = file_name(&sha, &ext) else { continue };
            let target = folder.join(FILES).join(name);
            if target.exists() { continue }
            let table = if change.entity == FILE { "resources" } else { "figures" };
            let local: Option<String> = self.db.query_row(&format!("SELECT local_path FROM {table} WHERE id = ?1"), [&alias(&self.db, &change.entity, &change.entity_id)?], |r| r.get(0)).optional()?;
            let Some(local) = local else { continue };
            let source = self.root().join(local.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Ok(bytes) = std::fs::read(&source) {
                write_whole(&target, &bytes)?;
                synced.files_sent += 1;
            }
        }
        if !going.is_empty() {
            let mut lines = String::new();
            for change in &going { lines.push_str(&serde_json::to_string(change)?); lines.push('\n'); }
            let own: Vec<i64> = going.iter().filter(|c| c.device == me.device).map(|c| c.seq).collect();
            let (first, last) = (own.first().copied().unwrap_or(0), own.last().copied().unwrap_or(0));
            let name = format!("{:010}-{:010}-{}.jsonl", first, last, new_id("F"));
            write_whole(&mine.join(name), lines.as_bytes())?;
            synced.sent = going.len();
        }
        // Counted as sent once they are there: a round stopped short sends them again next time, as they were.
        let tx = self.db.transaction()?;
        let mut upto: BTreeMap<String, i64> = sent;
        for change in &going { let at = upto.entry(change.device.clone()).or_insert(0); *at = (*at).max(change.seq); }
        for (device, seq) in &upto { tx.execute("INSERT INTO share_sent(share_id, device, upto) VALUES (?1, ?2, ?3) ON CONFLICT(share_id, device) DO UPDATE SET upto = MAX(upto, excluded.upto)", params![info.id, device, seq])?; }
        tx.commit()?;
        Ok(())
    }

    /// The records a round sends to `key` (a share's id, or `server:<url>`), read and sealed in one IMMEDIATE
    /// transaction, which every settling waits for: once read to go, nothing is folded into a record, so what goes
    /// is what stays here and the next words are a record of their own. They are the ones past how far their device
    /// went there (`share_sent`, given back too) and not `there` already; of `only` when a device is named. First
    /// what a store open since before this copy took its own device id wrote under the old one goes under the new
    /// (`gather_strays`).
    pub(crate) fn outgoing(&self, key: &str, there: &BTreeMap<String, BTreeSet<i64>>, only: Option<&str>) -> Result<(BTreeMap<String, i64>, Vec<Change>)> {
        let device = self.me().device.clone();
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        gather_strays(&tx, &device)?;
        let sent: BTreeMap<String, i64> = {
            let mut stmt = tx.prepare("SELECT device, upto FROM share_sent WHERE share_id = ?1")?;
            stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let all: Vec<Change> = {
            let mut stmt = tx.prepare(&format!("SELECT {} FROM changes WHERE ?1 IS NULL OR device = ?1 ORDER BY device, seq", changes::CHANGE_COLUMNS))?;
            stmt.query_map([only], read_change)?.collect::<rusqlite::Result<_>>()?
        };
        let going: Vec<Change> = all.into_iter().filter(|c| c.seq > sent.get(&c.device).copied().unwrap_or(0) && !there.get(&c.device).is_some_and(|seqs| seqs.contains(&c.seq))).collect();
        tx.execute("UPDATE changes SET sealed = 1 WHERE sealed = 0 AND (?1 IS NULL OR device = ?1)", [only])?;
        tx.commit()?;
        Ok((sent, going))
    }

    /// Write under the device id this copy writes under: the installation's (`changes::Me::device`), or the one
    /// this copy took in its stead because another copy writes under that too (`renew_device`). A store opened
    /// since does already (`Store::open`); one open before (the window's) takes it up here, and a round does first.
    pub fn own_device(&mut self) -> Result<()> {
        let device = renewed_device(&self.db, &self.me().device)?;
        if device != self.me().device {
            let me = Me { device, ..self.me().clone() };
            self.act_as(&me)?;
        }
        Ok(())
    }

    /// The records a folder holds under this copy's device id (`theirs`), against what this copy holds: `None` when
    /// every one is here as it is there. Else another copy wrote under the same id, and these are the numbers of
    /// this copy's records the folder holds as they are here (every version of them, when it holds two).
    fn device_clash(&self, theirs: &[&Change]) -> Result<Option<BTreeSet<i64>>> {
        if theirs.is_empty() { return Ok(None) }
        let ours: HashMap<i64, Change> = {
            let mut stmt = self.db.prepare(&format!("SELECT {} FROM changes WHERE device = ?1", changes::CHANGE_COLUMNS))?;
            stmt.query_map([&self.me().device], read_change)?.map(|change| change.map(|c| (c.seq, c))).collect::<rusqlite::Result<_>>()?
        };
        let mut same: BTreeMap<i64, bool> = BTreeMap::new();
        for change in theirs { *same.entry(change.seq).or_insert(true) &= ours.get(&change.seq) == Some(*change) }
        if same.values().all(|&same| same) { return Ok(None) }
        Ok(Some(same.into_iter().filter(|&(_, same)| same).map(|(seq, _)| seq).collect()))
    }

    /// Another copy writes under this copy's device id (the settings or the library copied with it to another
    /// computer, the library restored from a backup): this copy takes an id of its own, for this library
    /// (`device_renewals`; each round takes it up through `own_device`). Its records under the old id that
    /// are elsewhere as they are here (`agreed`) stay, sealed; the others never left this copy and go under the new
    /// id in their order. What elsewhere holds under the old id comes in from now on as another device's.
    pub(crate) fn renew_device(&mut self, agreed: &BTreeSet<i64>) -> Result<()> {
        self.settle_changes()?;
        let (old, new) = (self.me().device.clone(), new_id("D"));
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let seqs: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT seq FROM changes WHERE device = ?1 ORDER BY seq")?;
            stmt.query_map([&old], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut next = 0;
        for seq in seqs {
            if agreed.contains(&seq) {
                tx.execute("UPDATE changes SET sealed = 1 WHERE device = ?1 AND seq = ?2", params![old, seq])?;
            } else {
                next += 1;
                tx.execute("UPDATE changes SET device = ?3, seq = ?4 WHERE device = ?1 AND seq = ?2", params![old, seq, new, next])?;
            }
        }
        tx.execute("INSERT OR REPLACE INTO device_renewals(old, new, at) VALUES (?1, ?2, ?3)", params![old, new, now_iso()])?;
        tx.commit()?;
        let me = Me { device: new, ..self.me().clone() };
        self.act_as(&me)
    }

    fn folder_records(&self, folder: &Path) -> Vec<Change> {
        let mut out = vec![];
        let Ok(devices) = std::fs::read_dir(folder.join(DEVICES)) else { return out };
        for device in devices.filter_map(|e| e.ok()) {
            let Ok(files) = std::fs::read_dir(device.path()) else { continue };
            let mut logs: Vec<PathBuf> = files.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
            logs.sort();
            for log in logs { out.extend(read_log(&log)) }
        }
        out
    }

    fn receive(&mut self, folder: &Path, synced: &mut Synced) -> Result<()> {
        let me = self.me().clone();
        // A record written under a device id this copy gave up must not stand where one of that id would come.
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        gather_strays(&tx, &me.device)?;
        tx.commit()?;
        // Who writes from each device there: kept as members.
        let mut names: HashMap<String, String> = self.members()?.into_iter().map(|m| (m.id, m.name)).collect();
        let mut homes: BTreeSet<String> = BTreeSet::new();
        if let Ok(devices) = std::fs::read_dir(folder.join(DEVICES)) {
            for device in devices.filter_map(|e| e.ok()) {
                let Some(info) = read_json::<DeviceInfo>(&device.path().join("device.json")) else { continue };
                if info.format > FORMAT { synced.refused = Some(format!("{} 用更新版本的 Wisp Study（{}）同步，它的改动要升级后才能收到。", info.member.name, info.app_version)); continue }
                homes.insert(info.device.clone());
                if info.member.id.is_empty() || info.member.id == me.member { continue }
                self.db.execute("INSERT INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color", params![info.member.id, info.member.name, info.member.color, now_iso()])?;
                names.insert(info.member.id.clone(), info.member.name.clone());
            }
        }
        let records = self.folder_records(folder);
        let replayed = self.replay(records, &homes, folder, &names)?;
        synced.refused = synced.refused.take().or(replayed.refused);
        (synced.received, synced.theirs, synced.waiting, synced.proposals, synced.from) = (replayed.received, replayed.theirs, replayed.waiting, replayed.proposals, replayed.from);
        Ok(())
    }

    /// Put others' records into this library (see the module's note): those of `ordered` devices in the order of
    /// their numbers, waiting at a gap; each applied once, in rounds until none moves. Past a gap a record waits only
    /// behind an earlier one of its device that waits for what it needs (`needs`), and what still waits is kept
    /// (`share_waiting`) for the next time. A record `sound` refuses, or one this library cannot take, is never put
    /// in nor waited for, and said in `refused`; each record goes in in a transaction of its own, so none fails the
    /// round. The sections blocks came into are put in their records' order at the end (`arrange`). `files` is the
    /// folder whose `files/` holds the files and pictures the records name.
    pub(crate) fn replay(&mut self, records: Vec<Change>, ordered: &BTreeSet<String>, files: &Path, names: &HashMap<String, String>) -> Result<Replayed> {
        let me = self.me().clone();
        // What is held, and what was refused once: neither is put in again.
        let held: BTreeSet<(String, i64)> = {
            let mut stmt = self.db.prepare("SELECT device, seq FROM changes UNION SELECT device, seq FROM share_refused")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut coming: BTreeMap<String, BTreeMap<i64, Change>> = BTreeMap::new();
        for change in records {
            if change.device == me.device || held.contains(&(change.device.clone(), change.seq)) { continue }
            coming.entry(change.device.clone()).or_default().insert(change.seq, change);
        }
        // What waited before, though nobody sends it twice (a server keeps no record it could not put in).
        let kept: Vec<String> = {
            let mut stmt = self.db.prepare("SELECT record FROM share_waiting")?;
            stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for change in kept.iter().filter_map(|record| serde_json::from_str::<Change>(record).ok()) {
            if change.device == me.device || held.contains(&(change.device.clone(), change.seq)) { continue }
            coming.entry(change.device.clone()).or_default().entry(change.seq).or_insert(change);
        }
        let mut known: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
        for (device, seq) in &held { known.entry(device.clone()).or_default().insert(*seq); }
        let mut from: BTreeSet<String> = BTreeSet::new();
        let (mut refused, mut proposals, mut received, mut theirs) = (None, 0, 0, 0);
        let mut rejected: BTreeMap<String, usize> = BTreeMap::new();
        // Records this library refused to take (an error of its own), whose, how many, and the first error.
        let mut failed: BTreeMap<String, (usize, String)> = BTreeMap::new();
        // The sections blocks were put into: their order is made again once all are in (`arrange`).
        let mut touched: BTreeSet<String> = BTreeSet::new();
        let root = self.root().to_path_buf();
        // The round that joins the library: what comes is the library as it was, not something new to decide on.
        let joining = !self.db.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE device != ?1)", [&me.device], |r| r.get::<_, bool>(0))?;
        self.quietly(|store| {
            store.put_due(&root, files, names, joining)?;
            loop {
                let mut moved = false;
                for (device, records) in coming.iter_mut() {
                    // A device read in order waits at the first number that has not come at all. Records only
                    // relayed by others come as they are.
                    let seen = known.entry(device.clone()).or_default();
                    let gap = ordered.contains(device).then(|| (1..).find(|n| !seen.contains(n) && !records.contains_key(n)).unwrap_or(i64::MAX));
                    // What the records of this device that wait are about: a later one that needs it waits too.
                    let mut stalled: BTreeSet<(String, String)> = BTreeSet::new();
                    for seq in records.keys().copied().collect::<Vec<_>>() {
                        let change = &records[&seq];
                        if !changes::readable(change) {
                            refused = Some(format!("{} 的改动由更新版本的 Wisp Study 写成，要升级后才能收到。", names.get(&change.member).cloned().unwrap_or_default()));
                            break;
                        }
                        if gap.is_some_and(|gap| seq > gap) { break }
                        if !sound(change) {
                            store.db.execute("INSERT OR IGNORE INTO share_refused(device, seq, entity, entity_id, op) VALUES (?1, ?2, ?3, ?4, ?5)", params![change.device, change.seq, change.entity, change.entity_id, change.op])?;
                            store.db.execute("DELETE FROM share_waiting WHERE device = ?1 AND seq = ?2", params![change.device, change.seq])?;
                            *rejected.entry(names.get(&change.member).cloned().unwrap_or_default()).or_default() += 1;
                            seen.insert(seq);
                            records.remove(&seq);
                            moved = true;
                            continue;
                        }
                        let wanted = needs(change);
                        if wanted.iter().any(|name| stalled.contains(name)) { stalled.insert(wanted[0].clone()); continue }
                        // Each record in a transaction of its own: one that cannot go in never fails the round.
                        let outcome = (|| -> Result<Applied> {
                            let tx = store.db.transaction()?;
                            let applied = apply(&tx, &root, files, change, names, joining)?;
                            if matches!(applied, Applied::Waits) { return Ok(applied) }
                            // One that waits as a proposal counts for nobody here until it is taken (`changes.aside`).
                            let aside = matches!(applied, Applied::Proposed) as i64;
                            // Kept as it came, in its writer's keys: it is sent on as it is.
                            tx.execute(&format!("INSERT OR IGNORE INTO changes({}, sealed, aside) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 1, ?18)", changes::CHANGE_COLUMNS), params![change.device, change.seq, change.member, change.agent, change.at, change.format, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, change.clock, changes::keys_column(&change.keys), aside])?;
                            tx.execute("DELETE FROM share_waiting WHERE device = ?1 AND seq = ?2", params![change.device, change.seq])?;
                            tx.commit()?;
                            Ok(applied)
                        })();
                        let applied = match outcome {
                            Ok(Applied::Waits) => { stalled.insert(wanted[0].clone()); continue }
                            Ok(applied) => applied,
                            // Busy, or a disk that failed for a moment: tried again.
                            Err(error) if passing(&error) => { stalled.insert(wanted[0].clone()); continue }
                            // This library refuses it (its own rule): set aside, said, and holding nothing back.
                            Err(error) => {
                                store.db.execute("INSERT OR IGNORE INTO share_refused(device, seq, entity, entity_id, op) VALUES (?1, ?2, ?3, ?4, ?5)", params![change.device, change.seq, change.entity, change.entity_id, change.op])?;
                                store.db.execute("DELETE FROM share_waiting WHERE device = ?1 AND seq = ?2", params![change.device, change.seq])?;
                                failed.entry(names.get(&change.member).cloned().unwrap_or_default()).or_insert((0, format!("{error:#}"))).0 += 1;
                                seen.insert(seq);
                                records.remove(&seq);
                                moved = true;
                                continue;
                            }
                        };
                        if change.entity == BLOCK && (change.op == ADD || change.op == MOVE) { touched.insert(change.parent.clone()); }
                        if matches!(applied, Applied::Proposed) { proposals += 1 }
                        received += 1;
                        // This person's own words that another applied come back as theirs (their member): not news.
                        // What a library held before it kept records is nobody's, and news to whoever joins.
                        if change.member.is_empty() || change.member != me.member {
                            theirs += 1;
                            if !change.member.is_empty() { from.insert(names.get(&change.member).cloned().unwrap_or_default()); }
                        }
                        seen.insert(seq);
                        records.remove(&seq);
                        moved = true;
                    }
                }
                if !moved { break }
            }
            // The sections blocks came into, in the order their records give them now all are in. An order that
            // cannot be made is left as it stands: the next block put there makes it again.
            for section in &touched {
                let _ = (|| -> Result<()> {
                    let tx = store.db.transaction()?;
                    let Some(pieces) = section_pieces(&tx, section)? else { return Ok(()) };
                    let arranged = arrange(&tx, section, pieces.clone())?;
                    if arranged != pieces { write_pieces(&tx, section, &arranged)?; }
                    tx.commit()?;
                    Ok(())
                })();
            }
            // What still waits is tried again next time, whether or not it is sent again; one this build cannot read
            // is not kept (read again, it would lack what a newer build wrote), it waits where it came from.
            for change in coming.values().flat_map(|records| records.values()).filter(|change| changes::readable(change)) {
                store.db.execute("INSERT OR REPLACE INTO share_waiting(device, seq, record) VALUES (?1, ?2, ?3)", params![change.device, change.seq, serde_json::to_string(change)?])?;
            }
            Ok(())
        })?;
        if !rejected.is_empty() {
            let whose: Vec<String> = rejected.iter().map(|(name, n)| if name.is_empty() { format!("{n} 条") } else { format!("{name} 的 {n} 条") }).collect();
            let said = format!("{}改动记录里的编号、哈希或扩展名不合规矩（会把文件写到别处），没有收下。", whose.join("、"));
            refused = Some(match refused { Some(first) => format!("{first}{said}"), None => said });
        }
        if !failed.is_empty() {
            let whose: Vec<String> = failed.iter().map(|(name, (n, _))| if name.is_empty() { format!("{n} 条") } else { format!("{name} 的 {n} 条") }).collect();
            let first = failed.values().next().map(|(_, error)| error.clone()).unwrap_or_default();
            let said = format!("{}改动放不进这个文献库，已跳过（{first}）。", whose.join("、"));
            refused = Some(match refused { Some(before) => format!("{before}{said}"), None => said });
        }
        Ok(Replayed { received, theirs, proposals, waiting: coming.values().map(|records| records.len()).sum(), refused, from: from.into_iter().filter(|name| !name.is_empty()).collect() })
    }

    /// Files and pictures whose records came before their bytes (`share_due`): put in once the bytes are in `files`,
    /// with what their records set meanwhile, each in a transaction of its own. One taken out meanwhile, or whose
    /// paper went for good, is waited for no more; bytes not whole are tried again ever more rarely (`later`); one
    /// that cannot be put in is given up, never failing the round.
    fn put_due(&mut self, root: &Path, files: &Path, names: &HashMap<String, String>, joining: bool) -> Result<()> {
        let now = now_iso();
        for (change, after) in due_records(&self.db)? {
            let row: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
            let ended = (|| -> Result<bool> {
                let removed: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE entity = ?1 AND entity_id = ?2 AND op = 'remove')", params![change.entity, change.entity_id], |r| r.get(0))?;
                let paper = alias(&self.db, PAPER, &text(&row, "paper_id"))?;
                let held: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM papers WHERE id = ?1)", [&paper], |r| r.get(0))?;
                Ok(removed || (!paper.is_empty() && !held && settled(&self.db, PAPER, &paper)?))
            })()?;
            let finish = |db: &Connection| db.execute("DELETE FROM share_due WHERE device = ?1 AND seq = ?2", params![change.device, change.seq]);
            if ended { finish(&self.db)?; continue }
            if after > now || !named_file(&change).is_some_and(|name| files.join(FILES).join(name).is_file()) { continue }
            let placed = (|| -> Result<bool> {
                let tx = self.db.transaction()?;
                apply(&tx, root, files, &change, names, joining)?;
                let (table, entity) = if change.entity == FILE { ("resources", FILE) } else { ("figures", FIGURE) };
                let ours = alias(&tx, entity, &change.entity_id)?;
                let placed: bool = tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"), [&ours], |r| r.get(0))?;
                tx.commit()?;
                Ok(placed)
            })();
            match placed {
                Ok(true) => {
                    finish(&self.db)?;
                    // What its records set while its bytes were on their way, each on its own.
                    let sets: Vec<Change> = {
                        let mut stmt = self.db.prepare(&format!("SELECT {} FROM changes WHERE entity = ?1 AND entity_id = ?2 AND op = 'set' ORDER BY {}", changes::CHANGE_COLUMNS, changes::ORDER))?;
                        stmt.query_map(params![change.entity, change.entity_id], read_change)?.collect::<rusqlite::Result<_>>()?
                    };
                    for set in &sets {
                        let _ = (|| -> Result<()> { let tx = self.db.transaction()?; apply(&tx, root, files, set, names, joining)?; tx.commit()?; Ok(()) })();
                    }
                }
                // Not whole yet, or this disk failed: again later, ever more rarely.
                Ok(false) => { self.db.execute("UPDATE share_due SET tries = tries + 1, after = ?3 WHERE device = ?1 AND seq = ?2", params![change.device, change.seq, later(self.due_tries(&change)? + 1)])?; }
                Err(error) if passing(&error) => { self.db.execute("UPDATE share_due SET tries = tries + 1, after = ?3 WHERE device = ?1 AND seq = ?2", params![change.device, change.seq, later(self.due_tries(&change)? + 1)])?; }
                Err(_) => { finish(&self.db)?; }
            }
        }
        Ok(())
    }

    fn due_tries(&self, change: &Change) -> Result<i64> {
        Ok(self.db.query_row("SELECT tries FROM share_due WHERE device = ?1 AND seq = ?2", params![change.device, change.seq], |r| r.get(0)).optional()?.unwrap_or(0))
    }

    /// The names under `files/` of the files and pictures whose records are in and whose bytes are not, that are to
    /// be tried now.
    pub(crate) fn due_files(&self) -> Result<Vec<String>> {
        let now = now_iso();
        Ok(due_records(&self.db)?.into_iter().filter(|(_, after)| *after <= now).filter_map(|(change, _)| named_file(&change)).collect())
    }

    /// A file asked for by name and not found: asked for again ever more rarely (`later`).
    pub(crate) fn not_fetched(&self, name: &str) -> Result<()> {
        for (change, _) in due_records(&self.db)?.into_iter().filter(|(change, _)| named_file(change).as_deref() == Some(name)) {
            self.db.execute("UPDATE share_due SET tries = tries + 1, after = ?3 WHERE device = ?1 AND seq = ?2", params![change.device, change.seq, later(self.due_tries(&change)? + 1)])?;
        }
        Ok(())
    }
}

pub(crate) fn read_change(r: &rusqlite::Row) -> rusqlite::Result<Change> {
    changes::read_change(r)
}

/// Put one record of another's into this library. A paper new to it waits in its inbox, unless the library is `joining`.
fn apply(tx: &rusqlite::Transaction, root: &Path, folder: &Path, change: &Change, names: &HashMap<String, String>, joining: bool) -> Result<Applied> {
    // A paper its words cite that is on its way: it waits for it, and is then read as this copy cites that paper.
    if crate::citekeys::awaited(tx, change, |paper| settled(tx, PAPER, paper))? { return Ok(Applied::Waits) }
    // Its words as this copy writes them: each key as this copy cites the paper it named where it was written
    // (`citekeys`). What is compared below and what goes into the text and the proposals is in this copy's keys.
    let translated = crate::citekeys::translated(tx, change)?;
    let change = &translated;
    let mut reading = crate::citekeys::Here::new(tx);
    let after: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
    let before: Value = change.before.as_deref().and_then(|b| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
    let exists = |table: &str, id: &str| -> Result<bool> { Ok(tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"), [id], |r| r.get(0))?) };
    let now = now_iso();
    match (change.entity.as_str(), change.op.as_str()) {
        (MANUSCRIPT, ADD) => {
            if !exists("manuscripts", &change.entity_id)? {
                let language = Some(text(&after, "language")).filter(|l| crate::manuscript::is_language(l)).unwrap_or_else(|| crate::manuscript::DEFAULT_LANGUAGE.into());
                tx.execute("INSERT INTO manuscripts(id, title, language, created_at, updated_at, removed_at, cite_style, requirement) VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7)", params![change.entity_id, text(&after, "title"), language, change.at, text(&after, "removed_at"), text(&after, "cite_style"), text(&after, "requirement")])?;
            }
        }
        (MANUSCRIPT, SET) => {
            if !exists("manuscripts", &change.entity_id)? { return Ok(if settled(tx, MANUSCRIPT, &change.entity_id)? { Applied::Done } else { Applied::Waits }) }
            if !wins(tx, change)? { return Ok(Applied::Done) }
            if change.field == changes::OUTLINE {
                let order: Vec<(String, i64)> = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
                put_outline(tx, &change.entity_id, &order)?;
            } else if ["title", "language", "removed_at", "cite_style", "requirement"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE manuscripts SET {} = ?2 WHERE id = ?1", change.field), params![change.entity_id, change.after.clone().unwrap_or_default()])?;
            }
        }
        (SECTION, ADD) => {
            if !exists("manuscripts", &change.parent)? { return Ok(if settled(tx, MANUSCRIPT, &change.parent)? { Applied::Done } else { Applied::Waits }) }
            if !exists("manuscript_sections", &change.entity_id)? {
                let position: i64 = tx.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM manuscript_sections WHERE manuscript_id = ?1", [&change.parent], |r| r.get(0))?;
                let kind = Some(text(&after, "kind")).filter(|k| crate::manuscript::is_kind(k)).unwrap_or_else(|| "other".into());
                tx.execute("INSERT INTO manuscript_sections(id, manuscript_id, position, name, kind, body, updated_at, bare, level) VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8)", params![change.entity_id, change.parent, position, text(&after, "name"), kind, now, number(&after, "bare"), number(&after, "level").max(1)])?;
            }
        }
        (SECTION, SET) => {
            // A name for a section taken out here: their copy lets it go too once this side's removal reaches it.
            if !exists("manuscript_sections", &change.entity_id)? { return Ok(if settled(tx, SECTION, &change.entity_id)? { Applied::Done } else { Applied::Waits }) }
            if wins(tx, change)? && ["name", "kind", "bare"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE manuscript_sections SET {} = ?2 WHERE id = ?1", change.field), params![change.entity_id, change.after.clone().unwrap_or_default()])?;
            }
        }
        (SECTION, REMOVE) => {
            let Some(pieces) = section_pieces(tx, &change.entity_id)? else { return Ok(Applied::Done) };
            // Compared in the order the records give its blocks (blocks put in by this round stand there at the end).
            let pieces = arrange(tx, &change.entity_id, pieces)?;
            let here: Vec<&str> = pieces.iter().map(|(_, t)| changes::key(t)).filter(|t| !t.is_empty()).collect();
            let theirs: Vec<String> = changes::pieces(&text(&before, "body")).into_iter().map(|r| changes::key(&text(&before, "body")[r]).to_string()).filter(|t| !t.is_empty()).collect();
            let mut alike = here.len() == theirs.len();
            for (mine, theirs) in here.iter().zip(&theirs) { alike = alike && crate::citekeys::same(&mut reading, mine, theirs)? }
            if alike {
                tx.execute("DELETE FROM section_blocks WHERE section_id = ?1", [&change.entity_id])?;
                tx.execute("DELETE FROM manuscript_sections WHERE id = ?1", [&change.entity_id])?;
            } else {
                // Written in here since: it stays, with a word of what they did.
                proposal(tx, &Change { parent: change.entity_id.clone(), ..change.clone() }, names, roundtrip::SECTION_REMOVED, "", "")?;
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, ADD) => {
            let mut pieces = match section_pieces(tx, &change.parent)? {
                Some(pieces) => pieces,
                None if bring_back(tx, &change.parent, change, names)? => section_pieces(tx, &change.parent)?.unwrap_or_default(),
                None => return Ok(if settled(tx, SECTION, &change.parent)? { Applied::Done } else { Applied::Waits }),
            };
            if pieces.iter().any(|(id, _)| *id == change.entity_id) { return Ok(Applied::Done) }
            // Put after a block never seen here: that block is on its way.
            if !change.place.is_empty() && !pieces.iter().any(|(id, _)| *id == change.place) && !known(tx, &change.place)? { return Ok(Applied::Waits) }
            // In at the end for now: once the round's records are in, the section is put in their order (`arrange`).
            pieces.push((change.entity_id.clone(), change.after.clone().unwrap_or_default()));
            write_pieces(tx, &change.parent, &pieces)?;
        }
        (BLOCK, SET) => {
            let home = match block_home(tx, &change.entity_id, &change.parent)? {
                Some(home) => home,
                None if !exists("manuscript_sections", &change.parent)? && bring_back(tx, &change.parent, change, names)? => match block_home(tx, &change.entity_id, &change.parent)? {
                    Some(home) => home,
                    // It was taken out before its section went.
                    None => return propose_back(tx, change, names),
                },
                // Taken out here: their words of it wait as a proposal to put it back, the person decides.
                None if exists("manuscript_sections", &change.parent)? && settled(tx, BLOCK, &change.entity_id)? => return propose_back(tx, change, names),
                // In a section that went for good, or not here yet.
                None => return Ok(if !exists("manuscript_sections", &change.parent)? && settled(tx, SECTION, &change.parent)? { Applied::Done } else { Applied::Waits }),
            };
            let Some(mut pieces) = section_pieces(tx, &home)? else { return Ok(Applied::Waits) };
            let Some(at) = pieces.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Waits) };
            let (here, was, now) = (changes::key(&pieces[at].1).to_string(), changes::key(change.before.as_deref().unwrap_or_default()).to_string(), changes::key(change.after.as_deref().unwrap_or_default()).to_string());
            // What they proposed of it before and is still waiting: this record says what they stand by now.
            let waiting = standing(tx, change, &home)?;
            if crate::citekeys::same(&mut reading, &here, &now)? { forget(tx, &waiting)?; return Ok(Applied::Done) }
            if crate::citekeys::same(&mut reading, &here, &was)? {
                let gap = pieces[at].1[pieces[at].1.trim_end().len()..].to_string();
                pieces[at].1 = format!("{now}{gap}");
                write_pieces(tx, &home, &pieces)?;
                forget(tx, &waiting)?;
            } else {
                // Changed on both sides since they last agreed: this side's stays, theirs waits beside it, one
                // proposal however often they write on.
                match waiting.split_first() {
                    Some((kept, rest)) => {
                        tx.execute("UPDATE manuscript_comments SET quote = ?2, suggestion = ?3, created_at = ?4 WHERE id = ?1", params![kept, here, now, now_iso()])?;
                        forget(tx, rest)?;
                    }
                    None => proposal(tx, &Change { parent: home, ..change.clone() }, names, roundtrip::BOTH, &here, &now)?,
                }
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, REMOVE) => {
            // Gone here already: their own removal answers what they proposed of it meanwhile.
            let Some(home) = block_home(tx, &change.entity_id, &change.parent)? else { forget(tx, &proposed_back(tx, &change.member, &change.entity_id)?)?; return Ok(Applied::Done) };
            let Some(mut pieces) = section_pieces(tx, &home)? else { return Ok(Applied::Done) };
            let Some(at) = pieces.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Done) };
            if crate::citekeys::same(&mut reading, changes::key(&pieces[at].1), changes::key(change.before.as_deref().unwrap_or_default()))? {
                pieces.remove(at);
                write_pieces(tx, &home, &pieces)?;
            } else {
                proposal(tx, &Change { parent: home, ..change.clone() }, names, roundtrip::REMOVE_CHANGED, &pieces[at].1.clone(), "")?;
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, MOVE) => {
            // The section it left, as the record says: taken out here, it comes back for the move to take it from.
            let left = text(&before, "parent");
            let home = match block_home(tx, &change.entity_id, "")? {
                Some(home) => home,
                None if !left.is_empty() && !exists("manuscript_sections", &left)? && bring_back(tx, &left, change, names)? => match block_home(tx, &change.entity_id, "")? {
                    Some(home) => home,
                    None => return Ok(Applied::Done),
                },
                None => return Ok(if settled(tx, BLOCK, &change.entity_id)? { Applied::Done } else { Applied::Waits }),
            };
            // Moved since by a later record (another's, made apart): the later move stands.
            let later: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE entity = 'block' AND entity_id = ?1 AND op IN ('add', 'move') AND (clock > ?2 OR (clock = ?2 AND (device > ?3 OR (device = ?3 AND seq > ?4)))))", params![change.entity_id, change.clock, change.device, change.seq], |r| r.get(0))?;
            if later { return Ok(Applied::Done) }
            let Some(mut from) = section_pieces(tx, &home)? else { return Ok(Applied::Waits) };
            let Some(at) = from.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Waits) };
            let mut into = if home == change.parent { vec![] } else {
                match section_pieces(tx, &change.parent)? {
                    Some(into) => into,
                    None if bring_back(tx, &change.parent, change, names)? => section_pieces(tx, &change.parent)?.unwrap_or_default(),
                    // Into a section that went for good: it stays where it is.
                    None => return Ok(if settled(tx, SECTION, &change.parent)? { Applied::Done } else { Applied::Waits }),
                }
            };
            // Put after a block never seen here: that block is on its way.
            let there = if home == change.parent { &from } else { &into };
            if !change.place.is_empty() && !there.iter().any(|(id, _)| *id == change.place) && !known(tx, &change.place)? { return Ok(Applied::Waits) }
            // At the end for now: the section is put in the records' order once the round's records are in (`arrange`).
            let moving = from.remove(at);
            if home == change.parent {
                from.push(moving);
                write_pieces(tx, &home, &from)?;
            } else {
                write_pieces(tx, &home, &from)?;
                into.push(moving);
                write_pieces(tx, &change.parent, &into)?;
            }
        }
        (COMMENT, ADD) => {
            // A remark in a section taken out here goes with it, as it does on their side once this side's removal
            // reaches them (their words in it stood as this side's, or a change of them would have brought it back).
            if !exists("manuscript_sections", &change.parent)? { return Ok(if settled(tx, SECTION, &change.parent)? { Applied::Done } else { Applied::Waits }) }
            tx.execute("INSERT OR IGNORE INTO manuscript_comments(id, manuscript_id, section_id, quote, body, author, origin, suggestion, replaced, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![change.entity_id, change.manuscript, change.parent, text(&after, "quote"), text(&after, "body"), text(&after, "author"), text(&after, "origin"), text(&after, "suggestion"), text(&after, "replaced"), Some(text(&after, "state")).filter(|s| !s.is_empty()).unwrap_or_else(|| comment::OPEN.into()), text(&after, "created_at")])?;
        }
        (COMMENT, SET) => {
            if !exists("manuscript_comments", &change.entity_id)? { return Ok(Applied::Done) }
            if wins(tx, change)? && ["section_id", "quote", "body", "suggestion", "replaced", "state", "author"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE manuscript_comments SET {} = ?2 WHERE id = ?1", change.field), params![change.entity_id, change.after.clone().unwrap_or_default()])?;
            }
        }
        (COMMENT, REMOVE) => { tx.execute("DELETE FROM manuscript_comments WHERE id = ?1 AND origin != 'file'", [&change.entity_id])?; }
        (PAPER, ADD) => {
            let ours = alias(tx, PAPER, &change.entity_id)?;
            if exists("papers", &ours)? { return Ok(Applied::Done) }
            let paper = paper_from(&change.entity_id, &after);
            match crate::store::existing_paper(tx, &paper)? {
                // The same paper added on both sides: one record here, their id leading to it. A key held for their
                // id names it from now on (`citekeys::joining`).
                Some(held) => { crate::citekeys::joining(tx, &change.entity_id, &held)?; put_alias(tx, PAPER, &change.entity_id, &held)? }
                None => {
                    crate::store::write_paper(tx, &paper)?;
                    if !joining { tx.execute("INSERT OR IGNORE INTO inbox_papers(paper_id, batch_id, added_at) VALUES (?1, '', ?2)", params![paper.id, now])?; }
                    if text(&after, "trashed") == "1" { set_paper_field(tx, &paper.id, "trashed", Some("1"))? }
                    refresh_view(tx, &paper.id)?;
                }
            }
        }
        (PAPER, SET) => {
            let ours = alias(tx, PAPER, &change.entity_id)?;
            // Deleted for good here: their change of it has nothing to change.
            if !exists("papers", &ours)? { return Ok(if settled(tx, PAPER, &ours)? || settled(tx, PAPER, &change.entity_id)? { Applied::Done } else { Applied::Waits }) }
            if wins(tx, change)? {
                set_paper_field(tx, &ours, &change.field, change.after.as_deref())?;
                refresh_view(tx, &ours)?;
            }
        }
        (PAPER, REMOVE) => {
            // Deleted for good there: here it goes to the trash, which keeps it.
            let ours = alias(tx, PAPER, &change.entity_id)?;
            if exists("papers", &ours)? { set_paper_field(tx, &ours, "trashed", Some("1"))?; refresh_view(tx, &ours)?; }
        }
        (FILE, ADD) => {
            let paper = alias(tx, PAPER, &text(&after, "paper_id"))?;
            if !exists("papers", &paper)? { return Ok(if settled(tx, PAPER, &paper)? { Applied::Done } else { Applied::Waits }) }
            if exists("resources", &alias(tx, FILE, &change.entity_id)?)? { return Ok(Applied::Done) }
            let sha = text(&after, "sha256");
            let held: Option<String> = tx.query_row("SELECT id FROM resources WHERE paper_id = ?1 AND sha256 = ?2 AND sha256 != ''", params![paper, sha], |r| r.get(0)).optional()?;
            if let Some(held) = held { put_alias(tx, FILE, &change.entity_id, &held)?; return Ok(Applied::Done) }
            let format = text(&after, "format");
            // No hash names no file: none can ever come by it.
            let Some(name) = file_name(&sha, &format) else { return Ok(Applied::Done) };
            let source = folder.join(FILES).join(name);
            // Its bytes not here yet (a big file syncs slowly; one gone from the sender's disk never comes): the
            // record goes in and holds nothing back, the file follows whenever it comes (`Store::put_due`).
            if !source.is_file() { return due(tx, change) }
            let id = if exists("resources", &change.entity_id)? { new_id("R") } else { change.entity_id.clone() };
            // Where no file is, even on a disk that does not tell `R-x` from `r-x`: else a name of this side's own.
            let Ok((id, relative)) = reserved(root, "papers", &id, &format, "R") else { return due(tx, change) };
            let copied = crate::store::copy_hashed(&source, &root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR)));
            let Some(size) = copied.ok().filter(|(_, copied)| *copied == sha).map(|(size, _)| size) else { let _ = std::fs::remove_file(root.join(&relative)); return due(tx, change) };
            let kind = Some(text(&after, "resource_type")).filter(|k| ["fulltext", "supplement", "other"].contains(&k.as_str())).unwrap_or_else(|| "other".into());
            tx.execute("INSERT INTO resources(id, paper_id, resource_type, title, format, local_path, size_bytes, sha256, added_at, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)", params![id, paper, kind, text(&after, "title"), format, relative, size as i64, sha, now, text(&after, "note")])?;
            put_alias(tx, FILE, &change.entity_id, &id)?;
        }
        (FILE, SET) => {
            let ours = alias(tx, FILE, &change.entity_id)?;
            // One whose bytes have not come is given what this sets when they do (`Store::put_due`).
            if !exists("resources", &ours)? { return Ok(if settled(tx, FILE, &change.entity_id)? || settled(tx, FILE, &ours)? { Applied::Done } else { Applied::Waits }) }
            let field = change.field.as_str();
            if wins(tx, change)? && ["title", "note", "resource_type"].contains(&field) {
                tx.execute(&format!("UPDATE resources SET {field} = ?2 WHERE id = ?1"), params![ours, change.after.clone().unwrap_or_default()])?;
            } else if wins(tx, change)? && field == "paper_id" {
                let paper = alias(tx, PAPER, change.after.as_deref().unwrap_or_default())?;
                // Filed under a paper deleted for good here: it stays where it is.
                if !exists("papers", &paper)? { return Ok(if settled(tx, PAPER, &paper)? { Applied::Done } else { Applied::Waits }) }
                tx.execute("UPDATE resources SET paper_id = ?2 WHERE id = ?1", params![ours, paper])?;
            }
        }
        (FILE, REMOVE) => {
            // Its file is set aside in `removed/`, as when it is taken off here; one whose bytes never came is waited for no more.
            undue(tx, FILE, &change.entity_id)?;
            let ours = alias(tx, FILE, &change.entity_id)?;
            let local: Option<String> = tx.query_row("SELECT local_path FROM resources WHERE id = ?1", [&ours], |r| r.get(0)).optional()?;
            if let Some(local) = local {
                let from = root.join(local.replace('/', std::path::MAIN_SEPARATOR_STR));
                let aside = root.join("removed").join(from.file_name().unwrap_or_default());
                let _ = std::fs::create_dir_all(root.join("removed"));
                let _ = std::fs::rename(&from, &aside);
                tx.execute("DELETE FROM resources WHERE id = ?1", [&ours])?;
            }
        }
        (FIGURE, ADD) => {
            if exists("figures", &alias(tx, FIGURE, &change.entity_id)?)? { return Ok(Applied::Done) }
            let paper = alias(tx, PAPER, &text(&after, "paper_id"))?;
            if !paper.is_empty() && !exists("papers", &paper)? { return Ok(if settled(tx, PAPER, &paper)? { Applied::Done } else { Applied::Waits }) }
            let (sha, ext) = (text(&after, "sha256"), text(&after, "ext"));
            let Some(name) = file_name(&sha, &ext) else { return Ok(Applied::Done) };
            // As a file's: the picture follows when it comes, and only whole.
            let Some(bytes) = std::fs::read(folder.join(FILES).join(name)).ok().filter(|bytes| sha256_of(bytes) == sha) else { return due(tx, change) };
            let id = if exists("figures", &change.entity_id)? { new_id("G") } else { change.entity_id.clone() };
            // As a file's: where no picture is, else a name of this side's own.
            let Ok((id, relative)) = reserved(root, crate::figure::FOLDER, &id, if ext.is_empty() { "png" } else { &ext }, "G") else { return due(tx, change) };
            let place = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            if write_whole(&place, &bytes).is_err() { let _ = std::fs::remove_file(&place); return due(tx, change) }
            put_alias(tx, FIGURE, &change.entity_id, &id)?;
            tx.execute("INSERT INTO figures(id, paper_id, resource_id, page, bbox, label, legend, notes, tags_json, local_path, width, height, size_bytes, added_at, updated_at, origin, file_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?15, ?16)",
                params![id, paper, alias(tx, FILE, &text(&after, "resource_id"))?, number(&after, "page"), text(&after, "bbox"), text(&after, "label"), text(&after, "legend"), text(&after, "notes"), Some(text(&after, "tags_json")).filter(|t| !t.is_empty()).unwrap_or_else(|| "[]".into()), relative, number(&after, "width"), number(&after, "height"), bytes.len() as i64, now, text(&after, "origin"), text(&after, "file_name")])?;
        }
        (FIGURE, SET) => {
            let ours = alias(tx, FIGURE, &change.entity_id)?;
            if !exists("figures", &ours)? { return Ok(if settled(tx, FIGURE, &change.entity_id)? || settled(tx, FIGURE, &ours)? { Applied::Done } else { Applied::Waits }) }
            if wins(tx, change)? && ["page", "bbox", "label", "legend", "notes", "tags_json"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE figures SET {} = ?2 WHERE id = ?1", change.field), params![ours, change.after.clone().unwrap_or_default()])?;
            }
        }
        (FIGURE, REMOVE) => {
            undue(tx, FIGURE, &change.entity_id)?;
            let ours = alias(tx, FIGURE, &change.entity_id)?;
            let local: Option<String> = tx.query_row("SELECT local_path FROM figures WHERE id = ?1", [&ours], |r| r.get(0)).optional()?;
            if let Some(local) = local {
                let from = root.join(local.replace('/', std::path::MAIN_SEPARATOR_STR));
                let _ = std::fs::create_dir_all(root.join("removed"));
                let _ = std::fs::rename(&from, root.join("removed").join(from.file_name().unwrap_or_default()));
                tx.execute("DELETE FROM figures WHERE id = ?1", [&ours])?;
            }
        }
        (TERM, ADD) => {
            tx.execute("INSERT OR IGNORE INTO glossary_terms(zh, other, language, created_at) VALUES (?1, ?2, ?3, ?4)", params![text(&after, "zh"), text(&after, "other"), text(&after, "language"), now])?;
        }
        (TERM, SET) => {
            if wins(tx, change)? && let Some((zh, language)) = change.entity_id.split_once('|') {
                tx.execute("UPDATE glossary_terms SET other = ?3 WHERE zh = ?1 AND language = ?2", params![zh, language, change.after.clone().unwrap_or_default()])?;
            }
        }
        (TERM, REMOVE) => {
            if let Some((zh, language)) = change.entity_id.split_once('|') { tx.execute("DELETE FROM glossary_terms WHERE zh = ?1 AND language = ?2", params![zh, language])?; }
        }
        _ => {}
    }
    Ok(Applied::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::Me;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-share-{name}-{}", new_id("T")));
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

    /// Ann's library with a paper, its PDF, a term and a manuscript, shared into a new folder; Ben's empty one joining it.
    fn shared() -> (Store, Store, PathBuf, String, String) {
        let mut ann = person(&folder("ann"), "U-ann", "Ann");
        let paper = ann.add_paper(Paper { title: "Hydrotropism in roots".into(), doi: "10.1105/tpc.21.00001".into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() }).unwrap();
        let pdf = folder("pdf").join("roots.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 roots and water").unwrap();
        ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        ann.add_term("向水性", "hydrotropism", "en").unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.").unwrap();
        let place = folder("shared");
        let (info, synced) = ann.share_to(&place, "根").unwrap();
        assert_eq!(info.name, "根");
        assert!(synced.sent > 0 && synced.files_sent == 1);
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        let (joined, synced) = ben.share_to(&place, "").unwrap();
        assert_eq!(joined.id, info.id);
        assert!(synced.received > 0 && synced.waiting == 0, "{synced:?}");
        (ann, ben, place, paper.id, intro)
    }

    #[test]
    fn a_record_read_to_go_is_never_folded_into() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let share = ann.share().unwrap().unwrap().0.id;
        // The window's connection to Ann's library, where she types; the round runs on another.
        let mut window = person(ann.root(), "U-ann", "Ann");
        window.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and\n\nThe question is open.").unwrap();
        window.settle_changes().unwrap();
        // The round reads what it sends. While it copies files and writes the folder, she types on in the same
        // paragraph, well within the time a record is folded into.
        let (_, going) = ann.outgoing(&share, &BTreeMap::new(), None).unwrap();
        let read = going.iter().rev().find(|c| c.entity == BLOCK && c.after.as_deref() == Some("Drought changes branching, and\n\n")).cloned().expect("the paragraph goes");
        window.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and so does the angle of the roots.\n\nThe question is open.").unwrap();
        window.settle_changes().unwrap();
        // What was read is what stays here; the later words are a record of their own, which the next round sends.
        let now: Change = ann.db.query_row(&format!("SELECT {} FROM changes WHERE device = ?1 AND seq = ?2", changes::CHANGE_COLUMNS), params![read.device, read.seq], read_change).unwrap();
        assert_eq!(now, read);
        let later: Vec<Change> = {
            let mut stmt = ann.db.prepare(&format!("SELECT {} FROM changes WHERE entity_id = ?1 AND seq > ?2 ORDER BY seq", changes::CHANGE_COLUMNS)).unwrap();
            stmt.query_map(params![read.entity_id, read.seq], read_change).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        assert_eq!(later.iter().map(|c| c.after.as_deref()).collect::<Vec<_>>(), vec![Some("Drought changes branching, and so does the angle of the roots.\n\n")]);
        assert!(ann.outgoing(&share, &BTreeMap::new(), None).unwrap().1.iter().any(|c| c.seq == later[0].seq && c.device == later[0].device));
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
    }

    /// The record of the block whose text is `text` now, as `store` holds it, and whether it is sealed.
    fn block_record(store: &Store, text: &str) -> (Change, bool) {
        store.db.query_row(&format!("SELECT {}, sealed FROM changes WHERE entity = 'block' AND after = ?1", changes::CHANGE_COLUMNS), [text], |r| Ok((read_change(r)?, r.get::<_, i64>(17)? == 1))).unwrap()
    }

    #[test]
    fn a_round_stopped_short_sends_the_same_records_again() {
        let (mut ann, mut ben, place, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and\n\nThe question is open.").unwrap();
        let paper = ann.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let pdf = folder("pdf").join("drought.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 lateral roots").unwrap();
        ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        // The folder's files/ is gone, a file in its place: the round reads what goes, then cannot copy the PDF.
        std::fs::remove_dir_all(place.join(FILES)).unwrap();
        std::fs::write(place.join(FILES), b"not a folder").unwrap();
        assert!(ann.sync_share().is_err());
        // What it read was sealed before anything was written, so what she types on is a record of its own.
        let (read, sealed) = block_record(&ann, "Drought changes branching, and\n\n");
        assert!(sealed);
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and so does the angle of the roots.\n\nThe question is open.").unwrap();
        assert_eq!(block_record(&ann, "Drought changes branching, and\n\n").0, read);
        // Nothing of the round counts as sent: the next one sends it all, the first record as it was read.
        std::fs::remove_file(place.join(FILES)).unwrap();
        std::fs::create_dir_all(place.join(FILES)).unwrap();
        ann.sync_share().unwrap();
        assert!(ann.folder_records(&place).contains(&read));
        let came = ben.sync_share().unwrap();
        assert_eq!(came.waiting, 0, "{came:?}");
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        assert!(ben.papers_with_inbox().unwrap().iter().any(|p| p.title == "Lateral roots under drought"));
        assert_eq!(ben.list_files().unwrap().len(), 2);
    }

    #[test]
    fn a_new_device_id_and_a_newer_member_are_both_said() {
        let mut desktop = person(&folder("desktop"), "U-ann", "Ann");
        desktop.create_manuscript("Roots", "en").unwrap();
        let place = folder("shared");
        desktop.share_to(&place, "roots").unwrap();
        // Someone syncs with a newer Wisp Study.
        let newer = DeviceInfo { format: FORMAT + 1, device: "D-newer".into(), member: Member { id: "U-cy".into(), name: "Cy".into(), color: String::new() }, app_version: "99.0.0".into(), updated_at: now_iso() };
        write_whole(&place.join(DEVICES).join("D-newer").join("device.json"), &serde_json::to_vec(&newer).unwrap()).unwrap();
        let mut laptop = person(&folder("laptop"), "U-ann", "Ann");
        let (_, joined) = laptop.share_to(&place, "").unwrap();
        let said = joined.refused.unwrap_or_default();
        assert!(said.starts_with(RENEWED) && said.contains("99.0.0"), "{said}");
    }

    #[test]
    fn a_store_opened_on_a_library_that_took_its_own_device_id_writes_under_it() {
        let dir = folder("renewed");
        // Whatever this process writes as, the library took another id in its stead.
        let installation = changes::me().device;
        Store::open(&dir).unwrap().db.execute("INSERT INTO device_renewals(old, new, at) VALUES (?1, 'D-first', ''), ('D-first', 'D-mine', '')", [&installation]).unwrap();
        let store = Store::open(&dir).unwrap();
        assert_eq!(store.me().device, "D-mine");
        let acting: String = store.db.query_row("SELECT device FROM temp.wisp_acting", [], |r| r.get(0)).unwrap();
        assert_eq!(acting, "D-mine");
    }

    #[test]
    fn one_persons_two_computers_with_one_device_id_keep_each_other_in_step() {
        let mut desktop = person(&folder("desktop"), "U-ann", "Ann");
        let manuscript = desktop.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        desktop.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.").unwrap();
        let place = folder("shared");
        desktop.share_to(&place, "roots").unwrap();
        // Her laptop has her settings and with them (copied by hand, or a whole folder copied) the same device id.
        // It holds a paper of its own, recorded under that id before it joins.
        let mut laptop = person(&folder("laptop"), "U-ann", "Ann");
        laptop.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let (_, joined) = laptop.share_to(&place, "").unwrap();
        assert_ne!(laptop.me().device, "D-U-ann");
        assert!(joined.refused.as_deref().is_some_and(|said| said.contains("编号")), "{joined:?}");
        assert_eq!(body(&laptop, &intro), "Roots sense water.\n\nDrought changes branching.");
        // What the laptop writes reaches the desktop, the paper it had too.
        let own = laptop.create_manuscript("Written on the laptop", "en").unwrap();
        let theirs = own.sections[0].id.clone();
        laptop.save_section_body(&theirs, "A paragraph from the laptop.").unwrap();
        assert!(laptop.sync_share().unwrap().sent > 0);
        assert!(desktop.sync_share().unwrap().received > 0);
        assert_eq!(body(&desktop, &theirs), "A paragraph from the laptop.");
        assert!(desktop.list_papers().unwrap().iter().any(|p| p.title == "Lateral roots under drought"));
        // The desktop writes on under the id it always had, and nobody takes another.
        desktop.save_section_body(&intro, "Roots sense water, the desktop says.\n\nDrought changes branching.").unwrap();
        assert!(desktop.sync_share().unwrap().refused.is_none());
        assert!(laptop.sync_share().unwrap().refused.is_none());
        assert_eq!(body(&laptop, &intro), body(&desktop, &intro));
        assert_eq!(desktop.me().device, "D-U-ann");
        // A store opened on the laptop's library before (the window's) still writes under the old id: what it
        // writes goes out under the laptop's own.
        let mut window = person(laptop.root(), "U-ann", "Ann");
        window.save_section_body(&theirs, "A paragraph from the laptop, changed in the window.").unwrap();
        window.settle_changes().unwrap();
        laptop.sync_share().unwrap();
        desktop.sync_share().unwrap();
        assert_eq!(body(&desktop, &theirs), "A paragraph from the laptop, changed in the window.");
        // The window takes the library's id up (with its next reload) and writes under it; a package exported
        // before the next round seals the manuscript's records, and they go all the same.
        window.own_device().unwrap();
        assert_eq!(window.me().device, laptop.me().device);
        window.save_section_body(&theirs, "A paragraph from the laptop, then exported.").unwrap();
        window.export_manuscript_package(&own.id, &folder("package").join("roots.wispms"), false).unwrap();
        laptop.sync_share().unwrap();
        desktop.sync_share().unwrap();
        assert_eq!(body(&desktop, &theirs), "A paragraph from the laptop, then exported.");
        // Under the old id, only the desktop's records: the folder and both copies agree.
        let held = |store: &Store| -> Vec<Change> {
            let mut stmt = store.db.prepare(&format!("SELECT {} FROM changes WHERE device = 'D-U-ann' ORDER BY seq", changes::CHANGE_COLUMNS)).unwrap();
            stmt.query_map([], read_change).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        assert_eq!(held(&laptop), held(&desktop));
        let mut there: Vec<Change> = desktop.folder_records(&place).into_iter().filter(|c| c.device == "D-U-ann").collect();
        there.sort_by_key(|c| c.seq);
        there.dedup();
        assert_eq!(there, held(&desktop));
        // Someone joining later gets both computers' words.
        let mut ben = person(&folder("ben"), "U-ben", "Ben");
        ben.share_to(&place, "").unwrap();
        assert_eq!((body(&ben, &intro), body(&ben, &theirs)), (body(&desktop, &intro), body(&desktop, &theirs)));
    }

    #[test]
    fn a_library_restored_from_a_backup_gets_back_what_it_lost_and_sends_what_it_wrote_since() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let backup = folder("backup").join("backup.sqlite");
        ann.db.execute(&format!("VACUUM INTO '{}'", backup.display().to_string().replace('\'', "''")), []).unwrap();
        // After the backup Ann writes on, and Ben gets it.
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, after the backup.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert!(body(&ben, &intro).contains("after the backup"));
        // Her library comes back from the backup, without what she wrote since; she writes before the first round,
        // so her new records have the numbers the lost ones had.
        let (dir, me) = (ann.root().to_path_buf(), ann.me().clone());
        drop(ann);
        for end in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(dir.join(format!("{}{end}", crate::store::DB_FILE))); }
        std::fs::copy(&backup, dir.join(crate::store::DB_FILE)).unwrap();
        let mut ann = Store::open(&dir).unwrap();
        ann.act_as(&me).unwrap();
        assert!(!body(&ann, &intro).contains("after the backup"));
        let since = ann.create_manuscript("After the restore", "en").unwrap();
        let section = since.sections[0].id.clone();
        ann.save_section_body(&section, "Written after the restore.").unwrap();
        let round = ann.sync_share().unwrap();
        assert!(round.refused.is_some(), "{round:?}");
        // What she lost comes back; what she wrote since goes out.
        assert!(body(&ann, &intro).contains("after the backup"));
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &section), "Written after the restore.");
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        // And she goes on writing in the paragraph she got back.
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, after the backup and the restore.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
    }

    #[test]
    fn a_paper_another_brings_in_later_waits_in_the_inbox() {
        let (mut ann, mut ben, _, paper, intro) = shared();
        // What the library held when Ben joined is his list.
        assert!(!ben.in_inbox(&paper).unwrap() && ben.list_papers().unwrap().iter().any(|p| p.id == paper));
        // Later Ann adds a paper and cites it.
        let later = ann.add_paper(Paper { title: "Roots under drought".into(), doi: "10.1000/drought".into(), authors: "Li, Na".into(), year: Some(2022), ..Default::default() }).unwrap();
        ann.save_section_body(&intro, "Roots sense water [@Li2022].\n\nDrought changes branching.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        // Hers on her side; on his it waits in 筛选, out of his list, as one his own search brought would.
        assert!(!ann.in_inbox(&later.id).unwrap());
        assert!(ben.in_inbox(&later.id).unwrap() && !ben.list_papers().unwrap().iter().any(|p| p.id == later.id));
        // The citation still names it there.
        let papers = ben.papers_with_inbox().unwrap();
        let index = crate::cite::Index::new(&papers, [], &ben.cite_keys().unwrap());
        let cited: Vec<String> = crate::cite::find(&body(&ben, &intro), &index).into_iter().filter_map(|one| one.found.paper().map(str::to_string)).collect();
        assert_eq!(cited, vec![later.id.clone()]);
        // His decision takes it into his list.
        let mut record = ben.get_paper(&later.id).unwrap();
        record.decide("included", "");
        ben.save_paper(&mut record).unwrap();
        assert!(!ben.in_inbox(&later.id).unwrap() && ben.list_papers().unwrap().iter().any(|p| p.id == later.id));
    }

    #[test]
    fn a_paper_waiting_in_an_inbox_is_not_sent_until_it_is_decided() {
        let (mut ann, mut ben, _, _, _) = shared();
        let found = crate::sources::Found { papers: vec![Paper { title: "Roots in salt".into(), doi: "10.1000/salt".into(), ..Default::default() }, Paper { title: "Roots in sand".into(), doi: "10.1000/sand".into(), ..Default::default() }], ..Default::default() };
        let (_, result) = ann.import_batch("S-roots", "PubMed：roots", found, 50, true).unwrap();
        let (salt, sand) = (result.added[0].id.clone(), result.added[1].id.clone());
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        // What Ann's search brought waits in her inbox: nobody else is sent it.
        assert!(ben.get_paper(&salt).is_err() && ben.get_paper(&sand).is_err());
        // Decided by her, one goes out; given a file, the other is let in and goes out before its file.
        let mut record = ann.get_paper(&salt).unwrap();
        record.decide("included", "");
        ann.save_paper(&mut record).unwrap();
        let pdf = folder("sand").join("sand.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 roots in sand").unwrap();
        ann.import_file(&sand, &pdf, "fulltext").unwrap();
        ann.sync_share().unwrap();
        let synced = ben.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        // For Ben they are new: they wait in his inbox for his own decision.
        assert!(ben.in_inbox(&salt).unwrap() && ben.in_inbox(&sand).unwrap());
        assert_eq!(ben.paper_files(&sand).unwrap().len(), 1);
        // Taken back to waiting on her side, a paper already sent stays sent.
        record.decide("pending", "");
        ann.save_paper(&mut record).unwrap();
        ann.sync_share().unwrap();
        assert_eq!(ben.sync_share().unwrap().waiting, 0);
        assert!(ben.get_paper(&salt).is_ok());
    }

    #[test]
    fn a_library_comes_whole_through_the_folder() {
        let (ann, ben, place, paper, intro) = shared();
        let theirs = ben.get_paper(&paper).unwrap();
        assert_eq!((theirs.title.as_str(), theirs.doi.as_str(), theirs.screening.as_str()), ("Hydrotropism in roots", "10.1105/tpc.21.00001", "pending"));
        assert_eq!(ben.paper_files(&paper).unwrap().len(), 1);
        assert_eq!(std::fs::read(ben.file_path(&ben.paper_files(&paper).unwrap()[0])).unwrap(), b"%PDF-1.4 roots and water");
        assert_eq!(ben.glossary().unwrap()[0].other, "hydrotropism");
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        assert_eq!(ben.block_signs(&intro).unwrap().iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann"; 3]);
        // The database never goes into the folder; each device has its own.
        assert!(!place.join(crate::store::DB_FILE).exists());
        let devices: Vec<String> = std::fs::read_dir(place.join(DEVICES)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert!(devices.contains(&"D-U-ann".to_string()) && devices.contains(&"D-U-ben".to_string()));
    }

    #[test]
    fn changes_go_both_ways_and_twice_is_once() {
        let (mut ann, mut ben, _, paper, intro) = shared();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ben says.\n\nThe question is open.").unwrap();
        let mut record = ben.get_paper(&paper).unwrap();
        record.journal = "Plant Cell".into();
        record.tags = vec!["roots".into()];
        record.screening = "included".into();
        ben.save_paper(&mut record).unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!((synced.proposals, synced.waiting), (0, 0));
        assert_eq!(synced.from, vec!["Ben".to_string()]);
        assert!(body(&ann, &intro).contains("Ben says"));
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ben");
        let here = ann.get_paper(&paper).unwrap();
        assert_eq!((here.journal.as_str(), here.tags.clone(), here.screening.as_str()), ("Plant Cell", vec!["roots".to_string()], "pending"), "screening stays each person's own");
        // Ann writes back.
        ann.save_section_body(&intro, "Roots sense water, Ann adds.\n\nDrought changes branching, Ben says.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        // Again: nothing comes twice, nothing changes.
        assert_eq!(ann.sync_share().unwrap().received, 0);
        assert_eq!(ben.sync_share().unwrap().received, 0);
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        // The last writer's journal stands on both sides.
        let mut mine = ann.get_paper(&paper).unwrap();
        mine.journal = "The Plant Cell".into();
        ann.save_paper(&mut mine).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(ben.get_paper(&paper).unwrap().journal, "The Plant Cell");
    }

    #[test]
    fn a_change_made_after_seeing_another_stands_whatever_the_clocks_say() {
        let (mut ann, mut ben, _, paper, _) = shared();
        let mut record = ann.get_paper(&paper).unwrap();
        record.journal = "Ann's journal".into();
        ann.save_paper(&mut record).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(ben.get_paper(&paper).unwrap().journal, "Ann's journal");
        // Ben changes it after seeing Ann's change, on a computer whose clock is an hour behind.
        let mut record = ben.get_paper(&paper).unwrap();
        record.journal = "Ben's journal".into();
        ben.save_paper(&mut record).unwrap();
        ben.settle_changes().unwrap();
        let hers: String = ann.db.query_row("SELECT at FROM changes WHERE entity = 'paper' AND field = 'journal'", [], |r| r.get(0)).unwrap();
        let behind = (chrono::DateTime::parse_from_rfc3339(&hers).unwrap() - chrono::Duration::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        ben.db.execute("UPDATE changes SET at = ?1 WHERE entity = 'paper' AND field = 'journal' AND device = 'D-U-ben'", [&behind]).unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(ann.get_paper(&paper).unwrap().journal, "Ben's journal");
        assert_eq!(ben.get_paper(&paper).unwrap().journal, "Ben's journal");
    }

    #[test]
    fn two_changes_of_one_field_in_the_same_millisecond_settle_alike_on_both_sides() {
        let (mut ann, mut ben, _, paper, _) = shared();
        for (store, journal) in [(&mut ann, "A"), (&mut ben, "B")] {
            let mut record = store.get_paper(&paper).unwrap();
            record.journal = journal.into();
            store.save_paper(&mut record).unwrap();
            store.settle_changes().unwrap();
            store.db.execute("UPDATE changes SET at = '2026-01-01T00:00:00.000Z' WHERE entity = 'paper' AND field = 'journal'", []).unwrap();
        }
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        // Made apart, they stand in the same order on both sides: the same value wins on each.
        assert_eq!(ann.get_paper(&paper).unwrap().journal, ben.get_paper(&paper).unwrap().journal);
    }

    #[test]
    fn a_block_both_changed_keeps_both() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ann.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ben.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        let synced = ben.sync_share().unwrap();
        assert_eq!(synced.proposals, 1);
        ann.sync_share().unwrap();
        assert!(body(&ann, &intro).contains("says Ann") && body(&ben, &intro).contains("says Ben"));
        for (store, theirs, member) in [(&ann, "says Ben", "U-ben"), (&ben, "says Ann", "U-ann")] {
            let proposal = store.comments(&store.manuscripts().unwrap()[0].id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
            assert!(proposal.suggestion.contains(theirs) && proposal.member == member && proposal.proposal == roundtrip::BOTH);
            // While it waits, the paragraph is signed by whose words stand in it, and the other's change counts for nothing.
            let own = if member == "U-ben" { "U-ann" } else { "U-ben" };
            assert_eq!(store.block_signs(&intro).unwrap()[1].member, own);
            let other = store.contributions(&proposal.manuscript_id).unwrap().shares.into_iter().find(|s| s.member == member).unwrap_or_default();
            assert_eq!(other.edited, 0, "{other:?}");
        }
    }

    #[test]
    fn what_a_library_held_before_its_records_is_news_to_who_joins() {
        // Ann's library had a paper before any record was kept: sharing records it as nobody's.
        let mut ann = person(&folder("ann-before"), "U-ann", "Ann");
        ann.quietly(|store| { store.add_paper(Paper { title: "Roots before records".into(), doi: "10.1000/before".into(), ..Default::default() })?; Ok(()) }).unwrap();
        let place = folder("shared-before");
        ann.share_to(&place, "根").unwrap();
        let mut ben = person(&folder("ben-before"), "U-ben", "Ben");
        let (_, synced) = ben.share_to(&place, "").unwrap();
        // It is news to Ben: counted, though it names nobody.
        assert!(synced.received > 0 && synced.theirs == synced.received, "{synced:?}");
        assert!(synced.from.is_empty(), "{synced:?}");
    }

    #[test]
    fn your_own_words_taken_by_another_are_not_news_to_you() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ann.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ben.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        // Ben takes Ann's version of the paragraph they both changed: the words are recorded as hers.
        let hers = ben.comments(&ben.manuscripts().unwrap()[0].id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
        let text = body(&ben, &intro);
        let range = comment::locate(&text, &hers.quote, None).unwrap();
        let mut now = text.clone();
        now.replace_range(range, &hers.suggestion);
        ben.credit_proposal(&hers).unwrap();
        ben.save_section_body(&intro, &now).unwrap();
        ben.save_comment(&hers.taken()).unwrap();
        ben.sync_share().unwrap();
        // What comes to Ann is her own words: put in, but nobody's news, so no name and nothing counted.
        let synced = ann.sync_share().unwrap();
        assert!(synced.received > 0, "{synced:?}");
        assert_eq!((synced.theirs, synced.from.clone()), (0, Vec::<String>::new()), "{synced:?}");
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ann");
        // Ben's own change afterwards is his, counted and named.
        ben.save_section_body(&intro, &format!("{now}\n\nBen adds one.")).unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!((synced.theirs, synced.from.clone()), (1, vec!["Ben".to_string()]), "{synced:?}");
    }

    #[test]
    fn late_half_written_and_newer_files_are_waited_for_or_refused() {
        let (mut ann, mut ben, place, _, intro) = shared();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.\n\nOne.").unwrap();
        ben.sync_share().unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.\n\nOne, then two.").unwrap();
        ben.sync_share().unwrap();
        // Ben's first file has not reached Ann's computer yet: the second waits at the gap.
        let logs = place.join(DEVICES).join("D-U-ben");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&logs).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
        files.sort();
        let first = files[files.len() - 2].clone();
        let away = first.with_extension("away");
        std::fs::rename(&first, &away).unwrap();
        let synced = ann.sync_share().unwrap();
        assert!(synced.waiting > 0 && synced.received == 0, "{synced:?}");
        assert!(!body(&ann, &intro).contains("One"));
        // A line still being written is not read.
        std::fs::write(logs.join("9999999999-9999999999-half.jsonl"), b"{\"device\":\"D-U-ben\",\"seq\":99").unwrap();
        std::fs::rename(&away, &first).unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!(synced.waiting, 0);
        assert!(body(&ann, &intro).contains("One, then two."));
        // A record of a newer form is refused, not guessed at.
        let mut newer = ben.manuscript_changes(&ben.manuscripts().unwrap()[0].id).unwrap().pop().unwrap();
        (newer.seq, newer.format, newer.after) = (10_000, changes::FORMAT + 1, Some("from the future".into()));
        let mut line = serde_json::to_string(&newer).unwrap();
        line.push('\n');
        std::fs::write(logs.join("0000010000-0000010000-new.jsonl"), line).unwrap();
        let synced = ann.sync_share().unwrap();
        assert!(synced.refused.is_some());
        assert!(!body(&ann, &intro).contains("from the future"));
    }

    #[test]
    fn a_newer_folder_is_refused() {
        let place = folder("newer");
        std::fs::write(place.join(SHARE_FILE), serde_json::to_vec(&ShareInfo { format: FORMAT + 1, id: "H-x".into(), name: "x".into(), created_at: now_iso(), app_version: "99.0.0".into() }).unwrap()).unwrap();
        let mut ann = person(&folder("ann2"), "U-ann", "Ann");
        assert!(ann.share_to(&place, "").unwrap_err().to_string().contains("更新版本"));
        let full = folder("full");
        std::fs::write(full.join("notes.txt"), b"mine").unwrap();
        assert!(ann.share_to(&full, "").unwrap_err().to_string().contains("空文件夹"));
    }

    #[test]
    fn the_same_paper_added_on_both_sides_is_one() {
        let (mut ann, mut ben, _, _, _) = shared();
        let doi = "10.1038/s41586-020-2649-2";
        let mine = ann.add_paper(Paper { title: "Array programming".into(), doi: doi.into(), ..Default::default() }).unwrap();
        let theirs = ben.add_paper(Paper { title: "Array programming with NumPy".into(), doi: doi.into(), ..Default::default() }).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(ann.list_papers().unwrap().iter().filter(|p| p.doi == doi).count(), 1);
        assert_eq!(ben.list_papers().unwrap().iter().filter(|p| p.doi == doi).count(), 1);
        assert_ne!(mine.id, theirs.id);
    }

    /// The section after `intro` in its manuscript, given words both sides hold.
    fn methods(ann: &mut Store, ben: &mut Store, intro: &str) -> String {
        let methods: String = ann.db.query_row("SELECT id FROM manuscript_sections WHERE manuscript_id = (SELECT manuscript_id FROM manuscript_sections WHERE id = ?1) AND id != ?1 ORDER BY position LIMIT 1", [intro], |r| r.get(0)).unwrap();
        ann.save_section_body(&methods, "Methods one.\n\nMethods two.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(ben, &methods), "Methods one.\n\nMethods two.");
        methods
    }

    fn has_section(store: &Store, section: &str) -> bool {
        store.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscript_sections WHERE id = ?1)", [section], |r| r.get(0)).unwrap()
    }

    fn remarks(store: &Store, kind: &str) -> Vec<Comment> {
        store.comments(&store.manuscripts().unwrap()[0].id).unwrap().into_iter().filter(|c| c.origin == comment::MEMBER && c.proposal == kind).collect()
    }

    /// A record as another device wrote it into the folder, by hand.
    fn put_record(place: &Path, device: &str, seq: i64, record: Value) {
        let mut record = record;
        let fields = record.as_object_mut().unwrap();
        for (key, value) in [("device", Value::from(device)), ("seq", seq.into()), ("member", "U-other".into()), ("at", "2026-11-29T00:00:00.000Z".into()), ("format", 1.into()), ("clock", 999.into())] { fields.entry(key).or_insert(value); }
        let dir = place.join(DEVICES).join(device);
        std::fs::create_dir_all(&dir).unwrap();
        // A device with a folder of its own: read in the order of its numbers.
        let info = DeviceInfo { format: FORMAT, device: device.into(), member: Member { id: "U-other".into(), name: "Otto".into(), color: String::new() }, ..Default::default() };
        std::fs::write(dir.join("device.json"), serde_json::to_vec(&info).unwrap()).unwrap();
        std::fs::write(dir.join(format!("{seq:010}-{seq:010}-F-x.jsonl")), format!("{record}\n")).unwrap();
    }

    #[test]
    fn a_remark_in_a_section_removed_on_this_side_holds_nothing_back() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let methods = methods(&mut ann, &mut ben, &intro);
        let manuscript = ann.manuscripts().unwrap()[0].id.clone();
        // Ann takes the section out; Ben, not having synced, remarks on it, then works on elsewhere.
        ann.remove_section(&methods).unwrap();
        ben.add_comment(&manuscript, &methods, "Methods one.", "Is this right?", "Ben", comment::PERSON).unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open, says Ben.").unwrap();
        ben.add_term("根", "root", "en").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert!(body(&ann, &intro).contains("says Ben"));
        assert_eq!(ann.glossary().unwrap().len(), ben.glossary().unwrap().len());
        // Ben's words in it were as Ann's, so it goes on his side too: both copies stand alike.
        assert!(!has_section(&ann, &methods) && !has_section(&ben, &methods));
        assert_eq!(ben.sync_share().unwrap().waiting, 0);
        // What Ben does afterwards comes too.
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open, says Ben.\n\nBen's later paragraph.").unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
    }

    #[test]
    fn words_written_in_a_section_removed_on_this_side_bring_it_back() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let methods = methods(&mut ann, &mut ben, &intro);
        ann.remove_section(&methods).unwrap();
        ben.save_section_body(&methods, "Methods one.\n\nMethods two, as Ben does it.\n\nBen's third method.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.\n\nThe question is open, says Ben.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        let synced = ann.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert!(body(&ann, &intro).contains("says Ben"));
        // Nothing of Ben's is lost: the section is back on Ann's side with his words, and a word of what he did.
        assert_eq!(body(&ann, &methods), "Methods one.\n\nMethods two, as Ben does it.\n\nBen's third method.");
        assert_eq!(body(&ann, &methods), body(&ben, &methods));
        let back = remarks(&ann, roundtrip::SECTION_ADDED);
        assert!(back.len() == 1 && back[0].member == "U-ben" && back[0].section_id == methods, "{back:?}");
        // On his side it stays, with a word of Ann's removal.
        assert_eq!(ben.sync_share().unwrap().waiting, 0);
        assert!(remarks(&ben, roundtrip::SECTION_REMOVED).iter().any(|c| c.member == "U-ann" && c.section_id == methods));
        // Ben's sentence counts for him there, as it stands in his words.
        let signs = ann.block_signs(&methods).unwrap();
        assert_eq!(signs.iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann", "U-ben", "U-ben"]);
    }

    #[test]
    fn two_paragraphs_added_at_one_place_stand_alike_on_both_sides() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let three = "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.";
        ann.save_section_body(&intro, &format!("{three}\n\nAnn's new last paragraph.")).unwrap();
        ben.save_section_body(&intro, &format!("{three}\n\nBen's new last paragraph.")).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        assert!(body(&ann, &intro).contains("Ann's new last paragraph.") && body(&ann, &intro).contains("Ben's new last paragraph."));
        // Each writes on after their own and one more at the top, apart again: still one order.
        let (mine, theirs) = (body(&ann, &intro), body(&ben, &intro));
        ann.save_section_body(&intro, &format!("Ann on top.\n\n{}", mine.replace("Ann's new last paragraph.", "Ann's new last paragraph.\n\nAnn's next."))).unwrap();
        ben.save_section_body(&intro, &format!("Ben on top.\n\n{}", theirs.replace("Ben's new last paragraph.", "Ben's new last paragraph.\n\nBen's next."))).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        let text = body(&ann, &intro);
        let at = |words: &str| text.find(words).unwrap();
        assert!(at("Ann's new last paragraph.") < at("Ann's next.") && at("Ben's new last paragraph.") < at("Ben's next."), "{text}");
        assert!(at("on top.") < at("Roots sense water."), "{text}");
    }

    #[test]
    fn a_block_both_changed_keeps_one_proposal_while_the_other_writes_on() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ann.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, says Ben.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(remarks(&ann, roundtrip::BOTH).len(), 1);
        for n in 1..=5 {
            ben.save_section_body(&intro, &format!("Roots sense water.\n\nDrought changes branching, says Ben, and more {n}.\n\nThe question is open.")).unwrap();
            ben.sync_share().unwrap();
            ann.sync_share().unwrap();
        }
        // One card for the paragraph, with his latest words; Ann's still in the text.
        let waiting = remarks(&ann, roundtrip::BOTH);
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!((waiting[0].quote.as_str(), waiting[0].suggestion.as_str()), ("Drought changes branching, says Ann.", "Drought changes branching, says Ben, and more 5."));
        assert!(body(&ann, &intro).contains("says Ann."));
        // None of his words counts while it waits; taken, they are his.
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ann");
        let text = body(&ann, &intro);
        let mut now = text.clone();
        now.replace_range(comment::locate(&text, &waiting[0].quote, None).unwrap(), &waiting[0].suggestion);
        ann.credit_proposal(&waiting[0]).unwrap();
        ann.save_section_body(&intro, &now).unwrap();
        ann.save_comment(&waiting[0].taken()).unwrap();
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ben");
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        // A clash again, and then he comes round to her words: the card he no longer stands by goes.
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ann thinks.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ben thinks.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(remarks(&ann, roundtrip::BOTH).iter().filter(|c| c.state == comment::OPEN).count(), 1);
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ann thinks.\n\nThe question is open.").unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(remarks(&ann, roundtrip::BOTH).iter().filter(|c| c.state == comment::OPEN).count(), 0);
    }

    #[test]
    fn a_record_whose_ids_would_leave_the_library_is_refused() {
        use sha2::{Digest, Sha256};
        let (mut ann, _ben, place, _, _) = shared();
        let bytes = b"written by a record";
        let sha: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(place.join(FILES).join(format!("{sha}.txt")), bytes).unwrap();
        let outside = format!("wisp-share-outside-{}", new_id("X"));
        let land = ann.root().parent().unwrap().join(&outside);
        // A picture whose id climbs out, a file whose extension does, a hash that is a path.
        put_record(&place, "D-other", 1, serde_json::json!({ "entity": "figure", "entityId": format!("../../{outside}/dropped"), "op": "add", "after": serde_json::json!({"paper_id": "", "sha256": sha, "ext": "txt"}).to_string() }));
        put_record(&place, "D-other", 2, serde_json::json!({ "entity": "file", "entityId": "R-fine", "op": "add", "after": serde_json::json!({"paper_id": "", "sha256": sha, "format": format!("txt/../../../{outside}/x")}).to_string() }));
        put_record(&place, "D-other", 3, serde_json::json!({ "entity": "figure", "entityId": "G-fine", "op": "add", "after": serde_json::json!({"paper_id": "", "sha256": format!("../../{outside}/y"), "ext": "txt"}).to_string() }));
        put_record(&place, "D-other", 4, serde_json::json!({ "entity": "paper", "entityId": "P-x", "op": "set", "field": "title = 'x', notes", "after": "x" }));
        // What the same device writes next is fine, and comes.
        put_record(&place, "D-other", 5, serde_json::json!({ "entity": "term", "entityId": "根|en", "op": "add", "after": serde_json::json!({"zh": "根", "other": "root", "language": "en"}).to_string() }));
        let synced = ann.sync_share().unwrap();
        assert!(!land.exists(), "a file was written outside the library: {land:?}");
        let _ = std::fs::remove_dir_all(&land);
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert!(synced.refused.as_deref().is_some_and(|said| said.contains('4')), "{synced:?}");
        assert!(ann.glossary().unwrap().iter().any(|t| t.zh == "根"));
        // Refused once: the next round neither waits for them nor says it again.
        let again = ann.sync_share().unwrap();
        assert_eq!((again.waiting, again.received, again.refused.clone()), (0, 0, None), "{again:?}");
        // The names a file is kept by in the folder are only ever a hash and a short extension.
        assert_eq!(file_name(&sha, "pdf"), Some(format!("{sha}.pdf")));
        assert_eq!(file_name(&sha, ""), Some(sha.clone()));
        for (sha, ext) in [(sha.as_str(), "../x"), (sha.as_str(), "p.df"), ("../x", "pdf"), ("", "pdf"), (&sha[1..], "pdf")] { assert_eq!(file_name(sha, ext), None, "{sha} {ext}") }
    }

    #[test]
    fn an_attachment_whose_file_is_not_there_holds_nothing_back() {
        let mut ann = person(&folder("lost"), "U-ann", "Ann");
        let paper = ann.add_paper(Paper { title: "Hydrotropism in roots".into(), doi: "10.1105/tpc.21.00001".into(), ..Default::default() }).unwrap();
        let pdf = folder("lost-pdf").join("roots.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 roots and water").unwrap();
        let file = ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        // The file went from Ann's disk (by hand, or a cloud drive that took it away): it can never be sent.
        std::fs::remove_file(ann.root().join(&file.local_path)).unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.").unwrap();
        let place = folder("lost-shared");
        ann.share_to(&place, "roots").unwrap();
        let mut ben = person(&folder("lost-ben"), "U-ben", "Ben");
        let (_, synced) = ben.share_to(&place, "").unwrap();
        // Everything else comes; the attachment is not there, as on Ann's side.
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert_eq!((ben.list_papers().unwrap().len(), ben.manuscripts().unwrap().len()), (1, 1));
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        assert!(ben.paper_files(&paper.id).unwrap().is_empty());
        // Ann attaches another PDF; the folder has her records before her file (a big file syncs slowly).
        let later = folder("lost-later").join("drought.pdf");
        std::fs::write(&later, b"%PDF-1.4 roots under drought").unwrap();
        ann.import_file(&paper.id, &later, "supplement").unwrap();
        let second = ann.add_paper(Paper { title: "Roots in salt".into(), doi: "10.1000/salt".into(), ..Default::default() }).unwrap();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ann adds.").unwrap();
        ann.sync_share().unwrap();
        let stored: Vec<PathBuf> = std::fs::read_dir(place.join(FILES)).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(stored.len(), 1);
        let away = place.join("away.pdf");
        std::fs::rename(&stored[0], &away).unwrap();
        let synced = ben.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        assert!(body(&ben, &intro).contains("Ann adds") && ben.get_paper(&second.id).is_ok());
        assert!(ben.paper_files(&paper.id).unwrap().is_empty());
        // The file comes, whenever: it is put in then.
        std::fs::rename(&away, &stored[0]).unwrap();
        let synced = ben.sync_share().unwrap();
        assert_eq!(synced.waiting, 0, "{synced:?}");
        let files = ben.paper_files(&paper.id).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(std::fs::read(ben.file_path(&files[0])).unwrap(), b"%PDF-1.4 roots under drought");
    }

    #[test]
    fn a_record_that_waits_holds_back_only_what_needs_it() {
        let (mut ann, _ben, place, _, intro) = shared();
        // Another device's paragraph in a section nobody has sent yet: it waits for that section...
        put_record(&place, "D-other", 1, serde_json::json!({ "entity": "block", "entityId": "B-waits", "op": "add", "parent": "S-coming", "after": "A paragraph of a section on its way." }));
        put_record(&place, "D-other", 2, serde_json::json!({ "entity": "block", "entityId": "B-next", "op": "add", "parent": "S-coming", "place": "B-waits", "after": "And the next." }));
        // ...and what of the same device is about other things comes all the same.
        put_record(&place, "D-other", 3, serde_json::json!({ "entity": "term", "entityId": "根|en", "op": "add", "after": serde_json::json!({"zh": "根", "other": "root", "language": "en"}).to_string() }));
        let synced = ann.sync_share().unwrap();
        assert_eq!((synced.received, synced.waiting), (1, 2), "{synced:?}");
        assert!(ann.glossary().unwrap().iter().any(|t| t.zh == "根"));
        assert!(!body(&ann, &intro).contains("on its way"));
        // What waited is kept, though it is not sent again: when the section comes, they go in after it.
        for file in std::fs::read_dir(place.join(DEVICES).join("D-other")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")) { std::fs::remove_file(file).unwrap() }
        let manuscript = ann.manuscripts().unwrap()[0].id.clone();
        put_record(&place, "D-later", 1, serde_json::json!({ "entity": "section", "entityId": "S-coming", "op": "add", "parent": manuscript, "manuscript": manuscript, "after": serde_json::json!({"name": "Coming", "kind": "other", "level": 1}).to_string() }));
        let synced = ann.sync_share().unwrap();
        assert_eq!((synced.received, synced.waiting), (3, 0), "{synced:?}");
        assert_eq!(body(&ann, "S-coming"), "A paragraph of a section on its way.\n\nAnd the next.");
        let kept: i64 = ann.db.query_row("SELECT count(*) FROM share_waiting", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 0);
    }

    fn ids_of(store: &Store, section: &str) -> Vec<String> {
        let mut stmt = store.db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position").unwrap();
        stmt.query_map([section], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn keys(store: &Store, section: &str) -> Vec<String> {
        let text = body(store, section);
        changes::pieces(&text).into_iter().map(|range| changes::key(&text[range]).to_string()).filter(|key| !key.is_empty()).collect()
    }

    #[test]
    fn a_paragraph_put_after_one_still_on_its_way_waits_for_it() {
        let (mut ann, mut ben, place, _, intro) = shared();
        let ids = ids_of(&ann, &intro);
        // Cy puts Y after the first paragraph; Dan, having seen it, puts X after Y.
        put_record(&place, "D-b", 1, serde_json::json!({ "entity": "block", "entityId": "B-y", "op": "add", "parent": intro, "place": ids[0], "after": "Y para.", "clock": 500 }));
        ann.sync_share().unwrap();
        put_record(&place, "D-a", 1, serde_json::json!({ "entity": "block", "entityId": "B-x", "op": "add", "parent": intro, "place": "B-y", "after": "X para.", "clock": 501 }));
        // Ann has them one after the other, Ben both in one round, Dan's read first.
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(keys(&ann, &intro), keys(&ben, &intro));
        assert_eq!(keys(&ann, &intro)[..3], ["Roots sense water.", "Y para.", "X para."]);
    }

    #[test]
    fn a_paragraph_put_after_one_taken_out_here_lands_where_it_stood() {
        let (mut ann, mut ben, place, _, intro) = shared();
        let ids = ids_of(&ann, &intro);
        put_record(&place, "D-x", 1, serde_json::json!({ "entity": "block", "entityId": "B-x", "op": "add", "parent": intro, "place": ids[1], "after": "X para.", "clock": 500 }));
        // Ben has X before Ann's removal of the paragraph it was put after; Ann the other way round.
        ben.sync_share().unwrap();
        ann.save_section_body(&intro, "Roots sense water.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(keys(&ann, &intro), keys(&ben, &intro));
        assert_eq!(keys(&ann, &intro), ["Roots sense water.", "X para.", "The question is open."]);
    }

    #[test]
    fn a_file_that_comes_late_and_cannot_be_put_where_its_records_say_fails_no_round() {
        use sha2::{Digest, Sha256};
        let (mut ann, _ben, place, paper, _) = shared();
        // Another's paper, which Ann deletes for good.
        put_record(&place, "D-o", 1, serde_json::json!({ "entity": "paper", "entityId": "P-two", "op": "add", "after": serde_json::json!({"title": "Second paper on roots"}).to_string() }));
        put_record(&place, "D-o", 2, serde_json::json!({ "entity": "paper", "entityId": "P-two", "op": "remove" }));
        ann.sync_share().unwrap();
        ann.purge_trashed("P-two").unwrap();
        // A file of theirs for the first paper, its bytes late, then filed under the deleted one.
        let bytes = b"%PDF late bytes";
        let sha: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        put_record(&place, "D-o", 3, serde_json::json!({ "entity": "file", "entityId": "R-late", "op": "add", "after": serde_json::json!({"paper_id": paper, "sha256": sha, "format": "pdf", "resource_type": "fulltext", "title": "late"}).to_string() }));
        put_record(&place, "D-o", 4, serde_json::json!({ "entity": "file", "entityId": "R-late", "op": "set", "field": "paper_id", "after": "P-two" }));
        ann.sync_share().unwrap();
        std::fs::write(place.join(FILES).join(format!("{sha}.pdf")), bytes).unwrap();
        for _ in 0..2 {
            let synced = ann.sync_share().unwrap();
            assert_eq!(synced.waiting, 0, "{synced:?}");
        }
        // It is in, with the paper it was given; nothing is due any more.
        assert!(ann.paper_files(&paper).unwrap().iter().any(|f| f.title == "late"));
        let due: i64 = ann.db.query_row("SELECT count(*) FROM share_due", [], |r| r.get(0)).unwrap();
        assert_eq!(due, 0);
    }

    #[test]
    fn ones_own_paragraphs_keep_their_order_when_a_later_edit_folds_into_one() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let three = "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.";
        for text in [format!("{three}\n\nA first."), format!("{three}\n\nA second, put before.\n\nA first."), format!("{three}\n\nA second, put before.\n\nA first, edited.")] {
            ann.save_section_body(&intro, &text).unwrap();
            ann.settle_changes().unwrap();
        }
        // The edit went into the first one's record, which keeps its clock (`changes::write`): where a block stands
        // is its `add`'s, whatever is typed in it after.
        let clock = |words: &str| -> i64 { ann.db.query_row("SELECT clock FROM changes WHERE entity = 'block' AND op = 'add' AND after LIKE ?1", [format!("{words}%")], |r| r.get(0)).unwrap() };
        assert!(clock("A first") < clock("A second"));
        assert_eq!(ann.db.query_row::<i64, _, _>("SELECT count(*) FROM changes WHERE entity = 'block' AND op = 'add' AND after LIKE 'A first, edited%'", [], |r| r.get(0)).unwrap(), 1);
        ben.save_section_body(&intro, &format!("{three}\n\nBen's.")).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(keys(&ann, &intro), keys(&ben, &intro));
        let text = keys(&ann, &intro);
        let at = |words: &str| text.iter().position(|k| k.starts_with(words)).unwrap();
        assert!(at("A second") < at("A first"), "{text:?}");
    }

    /// One person's change of a section's four paragraphs, made apart from the others'.
    #[derive(Clone, Copy, Debug)]
    enum Step { After(usize), Top, Remove(usize), Move(usize, Option<usize>) }

    const FOUR: [&str; 4] = ["One.", "Two.", "Three.", "Four."];

    fn stepped(step: Step, words: &str) -> String {
        let mut list: Vec<String> = FOUR.iter().map(|w| w.to_string()).collect();
        match step {
            Step::After(n) => list.insert(n + 1, words.into()),
            Step::Top => list.insert(0, words.into()),
            Step::Remove(n) => { list.remove(n); }
            Step::Move(n, after) => {
                list.retain(|w| w != FOUR[n]);
                let at = after.map_or(0, |m| list.iter().position(|w| w == FOUR[m]).unwrap() + 1);
                list.insert(at, FOUR[n].into());
            }
        }
        list.join("\n\n")
    }

    /// Ann's, Ben's and Cy's copies of one section of four paragraphs, on devices of these names.
    fn trio(devices: [&str; 3]) -> (Vec<Store>, String, HashMap<String, String>) {
        let who = [("U-ann", "Ann"), ("U-ben", "Ben"), ("U-cy", "Cy")];
        let names: HashMap<String, String> = who.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
        let mut people: Vec<Store> = who.iter().zip(devices).map(|((member, name), device)| {
            let mut store = Store::open(&folder(name)).unwrap();
            store.act_as(&Me { member: member.to_string(), name: name.to_string(), color: changes::color_for(member).into(), device: device.into() }).unwrap();
            store.set_agent("").unwrap();
            store
        }).collect();
        let manuscript = people[0].create_manuscript("Roots", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        people[0].save_section_body(&section, &FOUR.join("\n\n")).unwrap();
        let base = records_after(&mut people[0], 0);
        for store in &mut people[1..] {
            store.replay(base.clone(), &BTreeSet::new(), Path::new("."), &names).unwrap();
            assert_eq!(keys(store, &section), FOUR);
        }
        (people, section, names)
    }

    fn records_after(store: &mut Store, seq: i64) -> Vec<Change> {
        store.settle_changes().unwrap();
        let device = store.me().device.clone();
        let mut stmt = store.db.prepare(&format!("SELECT {} FROM changes WHERE device = ?1 AND seq > ?2 ORDER BY seq", changes::CHANGE_COLUMNS)).unwrap();
        stmt.query_map(params![device, seq], read_change).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn paragraphs_added_removed_and_moved_apart_stand_alike_however_they_come() {
        let ann = [Step::After(1), Step::Remove(1), Step::Move(1, Some(3))];
        let ben = [Step::After(1), Step::Top, Step::Move(2, None)];
        let cy = [Step::After(1), Step::Remove(2), Step::Move(1, None)];
        for a in ann {
            for b in ben {
                for c in cy {
                    let steps = [a, b, c];
                    let mut seen: Vec<(String, Vec<String>)> = vec![];
                    // Apart, one sender after another either way; or both in one round, the devices read in either order.
                    for (mode, devices) in [("apart", ["D-U-ann", "D-U-ben", "D-U-cy"]), ("apart back", ["D-U-ann", "D-U-ben", "D-U-cy"]), ("together", ["D-U-ann", "D-U-ben", "D-U-cy"]), ("together, read the other way", ["D-3", "D-2", "D-1"])] {
                        let (mut people, section, names) = trio(devices);
                        let mut batches = vec![];
                        for (n, store) in people.iter_mut().enumerate() {
                            let from: i64 = store.db.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE device = ?1", [&store.me().device], |r| r.get(0)).unwrap();
                            store.save_section_body(&section, &stepped(steps[n], &format!("{} adds.", ["Ann", "Ben", "Cy"][n]))).unwrap();
                            batches.push(records_after(store, from));
                        }
                        for (n, store) in people.iter_mut().enumerate() {
                            let mut others: Vec<usize> = (0..3).filter(|&m| m != n).collect();
                            if mode == "apart back" { others.reverse() }
                            if mode.starts_with("together") {
                                let all: Vec<Change> = others.iter().flat_map(|&m| batches[m].clone()).collect();
                                store.replay(all, &BTreeSet::new(), Path::new("."), &names).unwrap();
                            } else {
                                for m in others { store.replay(batches[m].clone(), &BTreeSet::new(), Path::new("."), &names).unwrap(); }
                            }
                        }
                        let texts: Vec<Vec<String>> = people.iter().map(|store| keys(store, &section)).collect();
                        assert!(texts.iter().all(|t| *t == texts[0]), "{steps:?} {mode}: {texts:#?}");
                        // Every paragraph added is there once; one taken out is not.
                        for (n, step) in steps.iter().enumerate() {
                            let added = format!("{} adds.", ["Ann", "Ben", "Cy"][n]);
                            assert_eq!(texts[0].iter().filter(|k| **k == added).count(), matches!(step, Step::After(_) | Step::Top) as usize, "{steps:?} {mode}: {:?}", texts[0]);
                            if let Step::Remove(m) = step { assert!(!texts[0].iter().any(|k| k == FOUR[*m]), "{steps:?} {mode}: {:?}", texts[0]) }
                        }
                        seen.push((mode.to_string(), texts[0].clone()));
                    }
                    // On the same devices, the order is the same however the records came.
                    assert!(seen[..3].iter().all(|(_, t)| *t == seen[0].1), "{steps:?}: {seen:#?}");
                }
            }
        }
    }

    #[test]
    fn a_section_brought_back_stands_where_the_outline_that_stands_puts_it() {
        let (mut ann, mut ben, _, _, intro) = shared();
        let methods = methods(&mut ann, &mut ben, &intro);
        let manuscript = ann.manuscripts().unwrap()[0].id.clone();
        ann.remove_section(&methods).unwrap();
        // Ben adds a section (his outline names Methods among the others), then writes in Methods.
        ben.add_section(&manuscript, "Outlook", "other").unwrap();
        ben.settle_changes().unwrap();
        ben.save_section_body(&methods, "Methods one.\n\nMethods two.\n\nBen's third method.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        let outline = |store: &Store| -> Vec<String> {
            let mut stmt = store.db.prepare("SELECT id FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id").unwrap();
            stmt.query_map([&manuscript], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        assert!(has_section(&ann, &methods));
        assert_eq!(outline(&ann), outline(&ben));
    }

    #[test]
    fn their_words_of_a_paragraph_taken_out_here_wait_as_a_proposal_to_put_it_back() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ben found.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        // He writes on in it: still one card, with his latest words, where it stood.
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ben found in rice.\n\nThe question is open.").unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(body(&ann, &intro), "Roots sense water.\n\nThe question is open.");
        let back = remarks(&ann, roundtrip::ADD);
        assert_eq!(back.len(), 1, "{back:?}");
        assert_eq!((back[0].quote.as_str(), back[0].suggestion.as_str(), back[0].member.as_str()), ("Roots sense water.", "Roots sense water.\n\nDrought changes branching, Ben found in rice.", "U-ben"));
        assert!(remarks(&ben, roundtrip::REMOVE_CHANGED).iter().any(|c| c.member == "U-ann"));
        // Taken, both copies stand alike.
        let text = body(&ann, &intro);
        let mut now = text.clone();
        now.replace_range(comment::locate(&text, &back[0].quote, None).unwrap(), &back[0].suggestion);
        ann.credit_proposal(&back[0]).unwrap();
        ann.save_section_body(&intro, &now).unwrap();
        ann.save_comment(&back[0].taken()).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        assert_eq!(keys(&ann, &intro), keys(&ben, &intro));
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ben");
    }

    #[test]
    fn their_own_removal_answers_their_proposal_to_put_a_paragraph_back() {
        let (mut ann, mut ben, _, _, intro) = shared();
        ann.save_section_body(&intro, "Roots sense water.\n\nThe question is open.").unwrap();
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ben found.\n\nThe question is open.").unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert_eq!(remarks(&ann, roundtrip::ADD).len(), 1);
        // Ben agrees with the removal.
        ben.save_section_body(&intro, "Roots sense water.\n\nThe question is open.").unwrap();
        ben.sync_share().unwrap();
        ann.sync_share().unwrap();
        assert!(remarks(&ann, roundtrip::ADD).is_empty());
        assert_eq!(keys(&ann, &intro), keys(&ben, &intro));
    }

    #[test]
    fn a_file_whose_bytes_are_not_whole_is_tried_again_ever_more_rarely() {
        let (mut ann, mut ben, place, paper, _) = shared();
        let pdf = folder("rare").join("rare.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 a rarely whole file").unwrap();
        ann.import_file(&paper, &pdf, "supplement").unwrap();
        ann.sync_share().unwrap();
        // The folder's copy is not whole (a sync service still writing it).
        let stored = std::fs::read_dir(place.join(FILES)).unwrap().map(|e| e.unwrap().path()).find(|p| std::fs::read(p).unwrap() == b"%PDF-1.4 a rarely whole file").unwrap();
        std::fs::write(&stored, b"%PDF-1.4 a rar").unwrap();
        let tries = |store: &Store| -> (i64, String) { store.db.query_row("SELECT tries, after FROM share_due", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap() };
        ben.sync_share().unwrap();
        assert_eq!(ben.sync_share().unwrap().waiting, 0);
        let (first, after) = tries(&ben);
        assert!(first >= 1 && after > now_iso(), "{first} {after}");
        // Not tried again before its time.
        ben.sync_share().unwrap();
        assert_eq!(tries(&ben).0, first);
        // Taken off by Ann, it is waited for no more.
        let theirs = ann.paper_files(&paper).unwrap().into_iter().find(|f| f.kind == "supplement").unwrap();
        ann.remove_file(&theirs.id).unwrap();
        ann.sync_share().unwrap();
        ben.sync_share().unwrap();
        let due: i64 = ben.db.query_row("SELECT count(*) FROM share_due", [], |r| r.get(0)).unwrap();
        assert_eq!(due, 0);
    }

    #[test]
    fn another_id_that_differs_only_in_case_never_writes_over_a_file_here() {
        use sha2::{Digest, Sha256};
        let (_ann, mut ben, place, paper, _) = shared();
        let held = ben.paper_files(&paper).unwrap().remove(0);
        let before = std::fs::read(ben.file_path(&held)).unwrap();
        let bytes = b"%PDF-1.4 another file";
        let sha: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(place.join(FILES).join(format!("{sha}.pdf")), bytes).unwrap();
        put_record(&place, "D-o", 1, serde_json::json!({ "entity": "file", "entityId": held.id.to_lowercase(), "op": "add", "after": serde_json::json!({"paper_id": paper, "sha256": sha, "format": "pdf", "resource_type": "supplement", "title": "other"}).to_string() }));
        assert_eq!(ben.sync_share().unwrap().waiting, 0);
        assert_eq!(std::fs::read(ben.file_path(&held)).unwrap(), before);
        let other = ben.paper_files(&paper).unwrap().into_iter().find(|f| f.title == "other").unwrap();
        assert_eq!(std::fs::read(ben.file_path(&other)).unwrap(), bytes);
    }
}
