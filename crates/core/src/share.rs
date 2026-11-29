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
//! are not there yet waiting at the gap; a record whose paper, section or file has not come yet waits too; one of
//! a newer form stops its device, refused rather than guessed at. Replaying twice, or files arriving late, half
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
        let device = self.me().device.clone();
        let now = now_iso();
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
            if sha.is_empty() { continue }
            let target = folder.join(FILES).join(if ext.is_empty() { sha.clone() } else { format!("{sha}.{ext}") });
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
    /// their numbers, waiting at a gap; each applied once, in rounds until none moves. `files` is the folder whose
    /// `files/` holds the files and pictures the records name.
    pub(crate) fn replay(&mut self, records: Vec<Change>, ordered: &BTreeSet<String>, files: &Path, names: &HashMap<String, String>) -> Result<Replayed> {
        let me = self.me().clone();
        let held: BTreeSet<(String, i64)> = {
            let mut stmt = self.db.prepare("SELECT device, seq FROM changes")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut coming: BTreeMap<String, BTreeMap<i64, Change>> = BTreeMap::new();
        for change in records {
            if change.device == me.device || held.contains(&(change.device.clone(), change.seq)) { continue }
            coming.entry(change.device.clone()).or_default().insert(change.seq, change);
        }
        let mut known: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
        for (device, seq) in &held { known.entry(device.clone()).or_default().insert(*seq); }
        let mut from: BTreeSet<String> = BTreeSet::new();
        let (mut refused, mut proposals, mut received, mut theirs) = (None, 0, 0, 0);
        let root = self.root().to_path_buf();
        // The round that joins the library: what comes is the library as it was, not something new to decide on.
        let joining = !self.db.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE device != ?1)", [&me.device], |r| r.get::<_, bool>(0))?;
        self.quietly(|store| {
            loop {
                let mut moved = false;
                for (device, records) in coming.iter_mut() {
                    while let Some((&seq, change)) = records.iter().next() {
                        if !changes::readable(change) {
                            refused = Some(format!("{} 的改动由更新版本的 Wisp Study 写成，要升级后才能收到。", names.get(&change.member).cloned().unwrap_or_default()));
                            break;
                        }
                        // A device read in order whose earlier records have not come waits at the gap. Records only
                        // relayed by others come as they are.
                        let seen = known.entry(device.clone()).or_default();
                        if ordered.contains(device) && (1..seq).any(|n| !seen.contains(&n)) { break }
                        let tx = store.db.transaction()?;
                        let applied = apply(&tx, &root, files, change, names, joining)?;
                        if matches!(applied, Applied::Waits) { drop(tx); break }
                        // One that waits as a proposal counts for nobody here until it is taken (`changes.aside`).
                        let aside = matches!(applied, Applied::Proposed) as i64;
                        tx.execute(&format!("INSERT OR IGNORE INTO changes({}, sealed, aside) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1, ?17)", changes::CHANGE_COLUMNS), params![change.device, change.seq, change.member, change.agent, change.at, change.format, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, change.clock, aside])?;
                        tx.commit()?;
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
            Ok(())
        })?;
        Ok(Replayed { received, theirs, proposals, waiting: coming.values().map(|records| records.len()).sum(), refused, from: from.into_iter().filter(|name| !name.is_empty()).collect() })
    }
}

pub(crate) fn read_change(r: &rusqlite::Row) -> rusqlite::Result<Change> {
    changes::read_change(r)
}

/// Put one record of another's into this library. A paper new to it waits in its inbox, unless the library is `joining`.
fn apply(tx: &rusqlite::Transaction, root: &Path, folder: &Path, change: &Change, names: &HashMap<String, String>, joining: bool) -> Result<Applied> {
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
            if !exists("manuscripts", &change.entity_id)? { return Ok(Applied::Waits) }
            if !wins(tx, change)? { return Ok(Applied::Done) }
            if change.field == changes::OUTLINE {
                let order: Vec<(String, i64)> = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
                let here: Vec<String> = {
                    let mut stmt = tx.prepare("SELECT id FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
                    stmt.query_map([&change.entity_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                };
                let mut position = 0i64;
                for (id, level) in order.iter().filter(|(id, _)| here.contains(id)) {
                    tx.execute("UPDATE manuscript_sections SET position = ?2, level = ?3 WHERE id = ?1", params![id, position, level])?;
                    position += 1;
                }
                for id in here.iter().filter(|id| !order.iter().any(|(o, _)| o == *id)) {
                    tx.execute("UPDATE manuscript_sections SET position = ?2 WHERE id = ?1", params![id, position])?;
                    position += 1;
                }
            } else if ["title", "language", "removed_at", "cite_style", "requirement"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE manuscripts SET {} = ?2 WHERE id = ?1", change.field), params![change.entity_id, change.after.clone().unwrap_or_default()])?;
            }
        }
        (SECTION, ADD) => {
            if !exists("manuscripts", &change.parent)? { return Ok(Applied::Waits) }
            if !exists("manuscript_sections", &change.entity_id)? {
                let position: i64 = tx.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM manuscript_sections WHERE manuscript_id = ?1", [&change.parent], |r| r.get(0))?;
                let kind = Some(text(&after, "kind")).filter(|k| crate::manuscript::is_kind(k)).unwrap_or_else(|| "other".into());
                tx.execute("INSERT INTO manuscript_sections(id, manuscript_id, position, name, kind, body, updated_at, bare, level) VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8)", params![change.entity_id, change.parent, position, text(&after, "name"), kind, now, number(&after, "bare"), number(&after, "level").max(1)])?;
            }
        }
        (SECTION, SET) => {
            if !exists("manuscript_sections", &change.entity_id)? { return Ok(Applied::Waits) }
            if wins(tx, change)? && ["name", "kind", "bare"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE manuscript_sections SET {} = ?2 WHERE id = ?1", change.field), params![change.entity_id, change.after.clone().unwrap_or_default()])?;
            }
        }
        (SECTION, REMOVE) => {
            let Some(pieces) = section_pieces(tx, &change.entity_id)? else { return Ok(Applied::Done) };
            let here: Vec<&str> = pieces.iter().map(|(_, t)| changes::key(t)).filter(|t| !t.is_empty()).collect();
            let theirs: Vec<String> = changes::pieces(&text(&before, "body")).into_iter().map(|r| changes::key(&text(&before, "body")[r]).to_string()).filter(|t| !t.is_empty()).collect();
            if here.iter().copied().eq(theirs.iter().map(String::as_str)) {
                tx.execute("DELETE FROM section_blocks WHERE section_id = ?1", [&change.entity_id])?;
                tx.execute("DELETE FROM manuscript_sections WHERE id = ?1", [&change.entity_id])?;
            } else {
                // Written in here since: it stays, with a word of what they did.
                proposal(tx, &Change { parent: change.entity_id.clone(), ..change.clone() }, names, roundtrip::SECTION_REMOVED, "", "")?;
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, ADD) => {
            let Some(mut pieces) = section_pieces(tx, &change.parent)? else { return Ok(Applied::Waits) };
            if pieces.iter().any(|(id, _)| *id == change.entity_id) { return Ok(Applied::Done) }
            let words = change.after.clone().unwrap_or_default();
            let at = if change.place.is_empty() { 0 } else { pieces.iter().position(|(id, _)| *id == change.place).map_or(pieces.len(), |n| n + 1) };
            // A block before the new one ends its line and leaves a blank one.
            if at > 0 && !pieces[at - 1].1.ends_with('\n') { pieces[at - 1].1.push_str("\n\n") }
            let mut words = words;
            if at < pieces.len() && !words.ends_with('\n') { words.push_str("\n\n") }
            pieces.insert(at, (change.entity_id.clone(), words));
            write_pieces(tx, &change.parent, &pieces)?;
        }
        (BLOCK, SET) => {
            let Some(home) = block_home(tx, &change.entity_id, &change.parent)? else {
                return Ok(if exists("manuscript_sections", &change.parent)? && removed_here(tx, &change.entity_id)? { Applied::Done } else { Applied::Waits });
            };
            let Some(mut pieces) = section_pieces(tx, &home)? else { return Ok(Applied::Waits) };
            let Some(at) = pieces.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Waits) };
            let (here, was, now) = (changes::key(&pieces[at].1).to_string(), changes::key(change.before.as_deref().unwrap_or_default()).to_string(), changes::key(change.after.as_deref().unwrap_or_default()).to_string());
            if here == now { return Ok(Applied::Done) }
            if here == was {
                let gap = pieces[at].1[pieces[at].1.trim_end().len()..].to_string();
                pieces[at].1 = format!("{now}{gap}");
                write_pieces(tx, &home, &pieces)?;
            } else {
                // Changed on both sides since they last agreed: this side's stays, theirs waits beside it.
                proposal(tx, &Change { parent: home, ..change.clone() }, names, roundtrip::BOTH, &here, &now)?;
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, REMOVE) => {
            let Some(home) = block_home(tx, &change.entity_id, &change.parent)? else { return Ok(Applied::Done) };
            let Some(mut pieces) = section_pieces(tx, &home)? else { return Ok(Applied::Done) };
            let Some(at) = pieces.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Done) };
            if changes::key(&pieces[at].1) == changes::key(change.before.as_deref().unwrap_or_default()) {
                pieces.remove(at);
                write_pieces(tx, &home, &pieces)?;
            } else {
                proposal(tx, &Change { parent: home, ..change.clone() }, names, roundtrip::REMOVE_CHANGED, &pieces[at].1.clone(), "")?;
                return Ok(Applied::Proposed);
            }
        }
        (BLOCK, MOVE) => {
            let Some(home) = block_home(tx, &change.entity_id, "")? else { return Ok(Applied::Waits) };
            let Some(mut from) = section_pieces(tx, &home)? else { return Ok(Applied::Waits) };
            let Some(at) = from.iter().position(|(id, _)| *id == change.entity_id) else { return Ok(Applied::Waits) };
            let moving = from.remove(at);
            if home == change.parent {
                let to = if change.place.is_empty() { 0 } else { from.iter().position(|(id, _)| *id == change.place).map_or(from.len(), |n| n + 1) };
                from.insert(to, moving);
                write_pieces(tx, &home, &from)?;
            } else {
                let Some(mut into) = section_pieces(tx, &change.parent)? else { return Ok(Applied::Waits) };
                write_pieces(tx, &home, &from)?;
                let to = if change.place.is_empty() { 0 } else { into.iter().position(|(id, _)| *id == change.place).map_or(into.len(), |n| n + 1) };
                into.insert(to, moving);
                write_pieces(tx, &change.parent, &into)?;
            }
        }
        (COMMENT, ADD) => {
            if !exists("manuscript_sections", &change.parent)? { return Ok(Applied::Waits) }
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
                // The same paper added on both sides: one record here, their id leading to it.
                Some(held) => put_alias(tx, PAPER, &change.entity_id, &held)?,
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
            if !exists("papers", &ours)? { return Ok(Applied::Waits) }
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
            if !exists("papers", &paper)? { return Ok(Applied::Waits) }
            if exists("resources", &alias(tx, FILE, &change.entity_id)?)? { return Ok(Applied::Done) }
            let sha = text(&after, "sha256");
            let held: Option<String> = tx.query_row("SELECT id FROM resources WHERE paper_id = ?1 AND sha256 = ?2 AND sha256 != ''", params![paper, sha], |r| r.get(0)).optional()?;
            if let Some(held) = held { put_alias(tx, FILE, &change.entity_id, &held)?; return Ok(Applied::Done) }
            let format = text(&after, "format");
            let source = folder.join(FILES).join(if format.is_empty() { sha.clone() } else { format!("{sha}.{format}") });
            if sha.is_empty() || !source.is_file() { return Ok(Applied::Waits) }
            let id = if exists("resources", &change.entity_id)? { new_id("R") } else { change.entity_id.clone() };
            let relative = if format.is_empty() { format!("papers/{id}") } else { format!("papers/{id}.{format}") };
            let (size, copied) = crate::store::copy_hashed(&source, &root.join(&relative))?;
            if copied != sha { let _ = std::fs::remove_file(root.join(&relative)); return Ok(Applied::Waits) }
            let kind = Some(text(&after, "resource_type")).filter(|k| ["fulltext", "supplement", "other"].contains(&k.as_str())).unwrap_or_else(|| "other".into());
            tx.execute("INSERT INTO resources(id, paper_id, resource_type, title, format, local_path, size_bytes, sha256, added_at, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)", params![id, paper, kind, text(&after, "title"), format, relative, size as i64, sha, now, text(&after, "note")])?;
            put_alias(tx, FILE, &change.entity_id, &id)?;
        }
        (FILE, SET) => {
            let ours = alias(tx, FILE, &change.entity_id)?;
            if !exists("resources", &ours)? { return Ok(Applied::Waits) }
            let field = change.field.as_str();
            if wins(tx, change)? && ["title", "note", "resource_type"].contains(&field) {
                tx.execute(&format!("UPDATE resources SET {field} = ?2 WHERE id = ?1"), params![ours, change.after.clone().unwrap_or_default()])?;
            } else if wins(tx, change)? && field == "paper_id" {
                tx.execute("UPDATE resources SET paper_id = ?2 WHERE id = ?1", params![ours, alias(tx, PAPER, change.after.as_deref().unwrap_or_default())?])?;
            }
        }
        (FILE, REMOVE) => {
            // Its file is set aside in `removed/`, as when it is taken off here.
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
            let (sha, ext) = (text(&after, "sha256"), text(&after, "ext"));
            let source = folder.join(FILES).join(if ext.is_empty() { sha.clone() } else { format!("{sha}.{ext}") });
            let Ok(bytes) = std::fs::read(&source) else { return Ok(Applied::Waits) };
            let paper = alias(tx, PAPER, &text(&after, "paper_id"))?;
            if !paper.is_empty() && !exists("papers", &paper)? { return Ok(Applied::Waits) }
            let relative = format!("{}/{}.{}", crate::figure::FOLDER, change.entity_id, if ext.is_empty() { "png" } else { &ext });
            write_whole(&root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR)), &bytes)?;
            tx.execute("INSERT INTO figures(id, paper_id, resource_id, page, bbox, label, legend, notes, tags_json, local_path, width, height, size_bytes, added_at, updated_at, origin, file_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?15, ?16)",
                params![change.entity_id, paper, alias(tx, FILE, &text(&after, "resource_id"))?, number(&after, "page"), text(&after, "bbox"), text(&after, "label"), text(&after, "legend"), text(&after, "notes"), Some(text(&after, "tags_json")).filter(|t| !t.is_empty()).unwrap_or_else(|| "[]".into()), relative, number(&after, "width"), number(&after, "height"), bytes.len() as i64, now, text(&after, "origin"), text(&after, "file_name")])?;
        }
        (FIGURE, SET) => {
            let ours = alias(tx, FIGURE, &change.entity_id)?;
            if !exists("figures", &ours)? { return Ok(Applied::Waits) }
            if wins(tx, change)? && ["page", "bbox", "label", "legend", "notes", "tags_json"].contains(&change.field.as_str()) {
                tx.execute(&format!("UPDATE figures SET {} = ?2 WHERE id = ?1", change.field), params![ours, change.after.clone().unwrap_or_default()])?;
            }
        }
        (FIGURE, REMOVE) => {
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

/// This side took the block out: another's later change of it is answered by that.
fn removed_here(db: &Connection, block: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM changes WHERE entity = 'block' AND entity_id = ?1 AND op = 'remove')", [block], |r| r.get(0))?)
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
        store.db.query_row(&format!("SELECT {}, sealed FROM changes WHERE entity = 'block' AND after = ?1", changes::CHANGE_COLUMNS), [text], |r| Ok((read_change(r)?, r.get::<_, i64>(16)? == 1))).unwrap()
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
}
