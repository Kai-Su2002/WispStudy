//! 稿件往返包: one manuscript sent to a co-author and taken back, with whose every change is.
//!
//! A `.wispms` file is a gzipped tar (written and read by `archive.rs`'s tar code): `wispms.json` first (the
//! `Manifest`, so `peek` reads only the head), then `package.json` (a `Package`: the manuscript as it stands, its
//! sections with the ids of their blocks, its comments, the papers it cites with the keys that name them, the
//! members, and every change record of the manuscript), then `files/<sha256>.pdf` for the cited papers' full
//! texts when they were asked for.
//!
//! Taken in where the manuscript is not held (`Store::take_manuscript_package`), it is made as it stands, its
//! records kept as they came: the receiver writes on under their own member and exports it back. Taken in where
//! it is held, the records this library has not seen are kept (they are what the other did), and what they changed
//! becomes proposals: comments of `comment::MEMBER`, each the other's (`Comment::member`), standing on the words
//! they would change, taken or left by the person in 批注 like the assistant's. A block both sides changed keeps
//! both: this side's in the text, the other's in the proposal (`BOTH`). Nothing the other did is put into the text
//! without the person, but what loses nothing here: a section they added (with a remark that says so), a section
//! of an empty one, a name or a title nobody here changed, the outline when it was not changed here, their comments.
//! Those are written quietly (`Store::quietly`): the records that came say whose they are.

use crate::archive::{self, TarWriter};
use crate::changes::{self, BLOCK, COMMENT, Change, MANUSCRIPT, Member, SECTION};
use crate::comment::{self, Comment};
use crate::model::{Paper, new_id};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Context, Result, anyhow, bail};
use flate2::Compression;
use flate2::write::GzEncoder;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufWriter, Write};
use std::path::Path;

/// The extension of a 稿件往返包.
pub const EXTENSION: &str = "wispms";

/// Bumped when an older build would misread a package; a newer one is refused.
pub const FORMAT: u32 = 1;

const MANIFEST: &str = "wispms.json";
const PACKAGE: &str = "package.json";
const FILES: &str = "files";
const NOT_PACKAGE: &str = "这不是 Wisp Study 的稿件往返包（.wispms）。";

/// What kind of change of the other's a proposal stands for (`Comment::proposal`).
pub const EDIT: &str = "edit";
/// They changed a block this side changed too: theirs is the proposal, this side's stays in the text.
pub const BOTH: &str = "both";
pub const ADD: &str = "add";
pub const REMOVE: &str = "remove";
/// They took out a block this side changed: a remark, the block stays.
pub const REMOVE_CHANGED: &str = "remove-changed";
pub const SECTION_ADDED: &str = "section-added";
pub const SECTION_REMOVED: &str = "section-removed";
/// They renamed a section, or retitled the manuscript, that this side renamed too: the remark's body is their name.
pub const RENAMED: &str = "renamed";
pub const TITLE: &str = "title";
/// They changed the outline this side changed too: a remark.
pub const OUTLINE: &str = "outline";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Manifest {
    pub format: u32,
    pub app_version: String,
    pub manuscript: String,
    pub title: String,
    /// Who sent it.
    pub from: Member,
    pub exported_at: String,
    pub papers: usize,
    pub files: usize,
    pub changes: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SectionState {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub level: u8,
    pub bare: bool,
    pub body: String,
    /// The ids of its blocks (`changes::pieces`), in order.
    pub blocks: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ManuscriptState {
    pub id: String,
    pub title: String,
    pub language: String,
    pub cite_style: String,
    pub requirement: String,
    pub created_at: String,
    pub sections: Vec<SectionState>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommentState {
    pub id: String,
    pub section_id: String,
    pub quote: String,
    pub body: String,
    pub author: String,
    pub origin: String,
    pub suggestion: String,
    pub replaced: String,
    pub state: String,
    pub created_at: String,
}

/// A paper the manuscript cites: its record, the key the manuscript names it by, its full texts in the package.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CitedPaper {
    pub key: String,
    pub paper: Paper,
    /// Paths inside the package (`files/<sha256>.pdf`).
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Package {
    pub manuscript: ManuscriptState,
    pub comments: Vec<CommentState>,
    pub papers: Vec<CitedPaper>,
    pub members: Vec<Member>,
    pub changes: Vec<Change>,
}

/// What taking a package in did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenBack {
    pub manuscript: String,
    pub title: String,
    pub from: String,
    /// The manuscript was not here: it was made as it came.
    pub opened: bool,
    /// Records this library had not seen.
    pub changes: usize,
    /// Proposals waiting for the person, and how many of them are blocks both sides changed.
    pub proposals: usize,
    pub both: usize,
    /// What was put in without asking, because it loses nothing here.
    pub applied: usize,
    pub papers_added: usize,
    pub papers_joined: usize,
    pub files: usize,
    /// Citation keys written anew, because another paper holds them here: (theirs, ours).
    pub rekeyed: Vec<(String, String)>,
}

/// The manifest of a package, read from its head.
pub fn peek(path: &Path) -> Result<Manifest> {
    let mut tar = archive::open(path)?;
    read_manifest(&mut tar)
}

fn read_manifest(tar: &mut archive::TarReader<impl std::io::Read>) -> Result<Manifest> {
    let first = loop {
        match tar.next() {
            Ok(Some((path, _))) if archive::apple_fork(&path) => continue,
            Ok(entry) => break entry,
            Err(_) => bail!(NOT_PACKAGE),
        }
    };
    let Some((path, size)) = first else { bail!(NOT_PACKAGE) };
    if archive::inside(&path).as_deref() != Some(MANIFEST) || size > archive::SMALL { bail!(NOT_PACKAGE) }
    let manifest: Manifest = tar.read_small().ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).ok_or_else(|| anyhow!(NOT_PACKAGE))?;
    if manifest.format == 0 { bail!(NOT_PACKAGE) }
    if manifest.format > FORMAT { bail!("这个稿件往返包由更新版本的 Wisp Study（{}）导出，请升级后再收回。", manifest.app_version) }
    Ok(manifest)
}

/// A text with its citation keys written as this library names the papers (`renamed`: theirs lowercased → ours).
fn rekeyed(text: &str, index: &crate::cite::Index, renamed: &HashMap<String, String>) -> String {
    if renamed.is_empty() { return text.to_string() }
    let mut edits: Vec<(std::ops::Range<usize>, &str)> = vec![];
    for one in crate::cite::find(text, index).into_iter().filter(|one| !one.old) {
        if let Some(now) = renamed.get(&one.written.trim_start_matches('@').to_lowercase()) { edits.push((one.range.start + 1..one.range.end, now.as_str())) }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = text.to_string();
    for (range, now) in edits { out.replace_range(range, now) }
    out
}

/// A block of a section as one side has it.
#[derive(Clone, Debug)]
struct Held {
    id: String,
    text: String,
}

fn held_blocks(body: &str, ids: &[String]) -> Vec<Held> {
    let ranges = changes::pieces(body);
    if ranges.len() != ids.len() { return ranges.into_iter().map(|range| Held { id: String::new(), text: body[range].to_string() }).collect() }
    ids.iter().zip(ranges).map(|(id, range)| Held { id: id.clone(), text: body[range].to_string() }).collect()
}

impl Store {
    fn block_ids(&self, section: &str) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
        Ok(stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Write a manuscript as a 稿件往返包 at `target` (never over a file there), with the PDFs of the papers it
    /// cites when `with_files`. Its records are sealed: they have left this device, and are never folded into again.
    pub fn export_manuscript_package(&self, manuscript_id: &str, target: &Path, with_files: bool) -> Result<Manifest> {
        if target.exists() { bail!("{} 已经存在，换个文件名再导出。", target.display()) }
        self.settle_changes()?;
        let manuscript = self.manuscript(manuscript_id)?.ok_or_else(|| anyhow!("没有这份稿件：{manuscript_id}"))?;
        let mut sections = vec![];
        for section in &manuscript.sections {
            sections.push(SectionState { id: section.id.clone(), name: section.name.clone(), kind: section.kind.clone(), level: section.level, bare: section.bare, body: section.body.clone(), blocks: self.block_ids(&section.id)? });
        }
        let state = ManuscriptState { id: manuscript.id.clone(), title: manuscript.title.clone(), language: manuscript.language.clone(), cite_style: manuscript.cite_style.clone(), requirement: manuscript.requirement.clone(), created_at: manuscript.created_at.clone(), sections };
        let comments: Vec<CommentState> = self.comments(manuscript_id)?.into_iter().filter(|c| c.origin != comment::MEMBER).map(|c| CommentState { id: c.id, section_id: c.section_id, quote: c.quote, body: c.body, author: c.author, origin: c.origin, suggestion: c.suggestion, replaced: c.replaced, state: c.state, created_at: c.created_at }).collect();
        // The papers it cites, by the keys it cites them with.
        let (open, trash, kept) = (self.papers_with_inbox()?, self.list_trash()?, self.cite_keys()?);
        let index = crate::cite::Index::new(&open, trash.iter().map(|entry| &entry.paper), &kept);
        let mut papers: Vec<CitedPaper> = vec![];
        let mut files: Vec<(String, std::path::PathBuf)> = vec![];
        for section in &manuscript.sections {
            for one in crate::cite::find(&section.body, &index).into_iter().filter(|one| !one.old) {
                let (key, Some(paper)) = (one.written.trim_start_matches('@'), one.found.paper()) else { continue };
                if papers.iter().any(|p| p.key.eq_ignore_ascii_case(key) || p.paper.id == paper) { continue }
                let record = self.get_paper(paper)?;
                let mut held = vec![];
                if with_files {
                    let mut stmt = self.db.prepare("SELECT local_path, sha256 FROM resources WHERE paper_id = ?1 AND resource_type = 'fulltext' AND lower(format) = 'pdf' AND sha256 != ''")?;
                    let found: Vec<(String, String)> = stmt.query_map([paper], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                    for (local, sha) in found {
                        let path = self.root().join(local.replace('/', std::path::MAIN_SEPARATOR_STR));
                        if !path.is_file() { continue }
                        let inside = format!("{FILES}/{sha}.pdf");
                        if !files.iter().any(|(name, _)| *name == inside) { files.push((inside.clone(), path)) }
                        held.push(inside);
                    }
                }
                papers.push(CitedPaper { key: key.to_string(), paper: record, files: held });
            }
        }
        let mut stmt = self.db.prepare(&format!("SELECT {} FROM changes WHERE manuscript = ?1 ORDER BY device, seq", changes::CHANGE_COLUMNS))?;
        let records: Vec<Change> = stmt.query_map([manuscript_id], changes::read_change)?.collect::<rusqlite::Result<_>>()?;
        let me = self.me();
        let from = Member { id: me.member.clone(), name: me.name.clone(), color: me.color.clone() };
        let manifest = Manifest { format: FORMAT, app_version: env!("CARGO_PKG_VERSION").into(), manuscript: manuscript.id.clone(), title: manuscript.title.clone(), from, exported_at: now_iso(), papers: papers.len(), files: files.len(), changes: records.len() };
        let package = Package { manuscript: state, comments, papers, members: self.members()?, changes: records };
        let partial = target.with_extension(format!("{EXTENSION}.part"));
        let written = (|| -> Result<()> {
            let file = std::fs::File::create(&partial).with_context(|| format!("无法写入 {}", partial.display()))?;
            let mut tar = TarWriter { out: GzEncoder::new(BufWriter::new(file), Compression::fast()) };
            tar.add_bytes(MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
            tar.add_bytes(PACKAGE, &serde_json::to_vec(&package)?)?;
            for (inside, path) in &files {
                let size = std::fs::metadata(path)?.len();
                tar.add_file(inside, path, size)?;
            }
            let mut buffered = tar.finish()?.finish()?;
            buffered.flush()?;
            buffered.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            std::fs::rename(&partial, target).with_context(|| format!("无法写入 {}", target.display()))?;
            Ok(())
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        self.db.execute("UPDATE changes SET sealed = 1 WHERE manuscript = ?1", [manuscript_id])?;
        Ok(manifest)
    }

    /// Take a 稿件往返包 in (see the module's note). The cited papers are joined to the ones held here as an import
    /// joins them (DOI, PMID, title, a file's bytes), the others added with their full texts; a key another paper
    /// holds here is written anew in what comes. Refused when it is from a newer build, or holds a record of a form
    /// this build cannot read.
    pub fn take_manuscript_package(&mut self, path: &Path) -> Result<TakenBack> {
        let mut tar = archive::open(path)?;
        let manifest = read_manifest(&mut tar)?;
        let staging = self.root().join(format!(".taking-{}", new_id("T")));
        let read = (|| -> Result<Package> {
            let mut package: Option<Package> = None;
            while let Some((name, size)) = tar.next()? {
                if archive::apple_fork(&name) { tar.read_into(&mut std::io::sink())?; continue }
                let Some(name) = archive::inside(&name) else { tar.read_into(&mut std::io::sink())?; continue };
                if name == PACKAGE {
                    let mut bytes = Vec::with_capacity(size as usize);
                    tar.read_into(&mut bytes)?;
                    package = Some(serde_json::from_slice(&bytes).map_err(|_| anyhow!(NOT_PACKAGE))?);
                } else if let Some(file) = name.strip_prefix(&format!("{FILES}/")).filter(|file| !file.contains('/')) {
                    std::fs::create_dir_all(&staging)?;
                    let mut out = std::fs::File::create(staging.join(file))?;
                    tar.read_into(&mut out)?;
                } else {
                    tar.read_into(&mut std::io::sink())?;
                }
            }
            package.ok_or_else(|| anyhow!(NOT_PACKAGE))
        })();
        let taken = read.and_then(|package| {
            if package.changes.iter().any(|change| !changes::readable(change)) { bail!("这个稿件往返包里有更新版本的 Wisp Study 才认识的改动记录，请升级后再收回。") }
            if package.manuscript.id != manifest.manuscript { bail!(NOT_PACKAGE) }
            self.take_package(&manifest, package, &staging)
        });
        let _ = std::fs::remove_dir_all(&staging);
        // A manuscript taken in is the first real one: the empty one 写作 opened the library with gives way to it.
        if let Ok(taken) = &taken && taken.opened { self.retire_blank_manuscripts(&taken.manuscript)?; }
        taken
    }

    fn take_package(&mut self, manifest: &Manifest, mut package: Package, staging: &Path) -> Result<TakenBack> {
        let mut taken = TakenBack { manuscript: package.manuscript.id.clone(), title: package.manuscript.title.clone(), from: manifest.from.name.clone(), ..Default::default() };
        // The papers first: each is the same paper here, joined or added.
        let theirs: Vec<Paper> = package.papers.iter().map(|cited| cited.paper.clone()).collect();
        let their_keys: BTreeMap<String, String> = package.papers.iter().map(|cited| (cited.key.clone(), cited.paper.id.clone())).collect();
        let mut here: HashMap<String, String> = HashMap::new();
        for cited in &package.papers {
            let mut held = self.existing_paper(&cited.paper)?;
            if held.is_none() {
                for file in &cited.files {
                    let Ok(bytes) = std::fs::read(staging.join(file.trim_start_matches(&format!("{FILES}/")))) else { continue };
                    if let Some(paper) = self.paper_holding_bytes(&bytes)? { held = Some(paper); break }
                }
            }
            let id = match held {
                Some(id) => {
                    if self.in_trash(&id)? { self.restore_paper(&id)? }
                    taken.papers_joined += 1;
                    id
                }
                None => {
                    let added = self.add_paper(Paper { fulltext: String::new(), ..cited.paper.clone() })?;
                    taken.papers_added += 1;
                    added.id
                }
            };
            for file in &cited.files {
                let source = staging.join(file.trim_start_matches(&format!("{FILES}/")));
                let Ok(bytes) = std::fs::read(&source) else { continue };
                if self.paper_holding_bytes(&bytes)?.is_some() { continue }
                self.import_file(&id, &source, "fulltext")?;
                taken.files += 1;
            }
            here.insert(cited.paper.id.clone(), id);
        }
        // The keys: kept where they are free or name the same paper here, else written as this library names it.
        let index = crate::cite::Index::new(&theirs, [], &their_keys);
        let mut renamed: HashMap<String, String> = HashMap::new();
        for cited in &package.papers {
            let Some(paper) = here.get(&cited.paper.id) else { continue };
            let (ours, our_trash, our_kept) = (self.papers_with_inbox()?, self.list_trash()?, self.cite_keys()?);
            let our_index = crate::cite::Index::new(&ours, our_trash.iter().map(|entry| &entry.paper), &our_kept);
            let now = match our_index.holder(&cited.key) {
                Some(holder) if holder != paper => our_index.key(paper).map(str::to_string).unwrap_or_else(|| (2..).map(|n| format!("{}{n}", cited.key)).find(|key| our_index.holder(key).is_none()).unwrap_or_default()),
                _ => cited.key.clone(),
            };
            self.keep_cite_key(paper, &now)?;
            if now != cited.key {
                renamed.insert(cited.key.to_lowercase(), now.clone());
                taken.rekeyed.push((cited.key.clone(), now));
            }
        }
        for section in &mut package.manuscript.sections { section.body = rekeyed(&section.body, &index, &renamed) }
        for comment in &mut package.comments {
            comment.quote = rekeyed(&comment.quote, &index, &renamed);
            comment.suggestion = rekeyed(&comment.suggestion, &index, &renamed);
        }
        self.settle_changes()?;
        let held: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1)", [&package.manuscript.id], |r| r.get(0))?;
        let removed: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1 AND removed_at != '')", [&package.manuscript.id], |r| r.get(0))?;
        if removed { bail!("这份稿件在这个文献库里已经移除了，收回前先在别的文献库里打开它，或请对方另存一份。") }
        // What this library knew of the manuscript before: the records its decisions are measured against.
        let known: HashSet<(String, i64)> = {
            let mut stmt = self.db.prepare("SELECT device, seq FROM changes WHERE manuscript = ?1")?;
            stmt.query_map([&package.manuscript.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let fresh: Vec<Change> = package.changes.iter().filter(|change| !known.contains(&(change.device.clone(), change.seq))).cloned().collect();
        taken.changes = fresh.len();
        let me = self.me().member.clone();
        self.quietly(|store| {
            let tx = store.db.transaction()?;
            for member in &package.members {
                if member.id == me || member.id.is_empty() { continue }
                tx.execute("INSERT INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color", params![member.id, member.name, member.color, now_iso()])?;
            }
            for change in &fresh {
                tx.execute(
                    &format!("INSERT OR IGNORE INTO changes({}, sealed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1)", changes::CHANGE_COLUMNS),
                    params![change.device, change.seq, change.member, change.agent, change.at, change.format, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, change.clock],
                )?;
            }
            if held {
                merge(&tx, &package, &fresh, &mut taken)?;
            } else {
                open_new(&tx, &package)?;
                taken.opened = true;
            }
            tx.commit()?;
            Ok(())
        })?;
        Ok(taken)
    }
}

impl Store {
    /// The person left another's change of a block as it was (`EDIT`, `BOTH`): recorded as this person writing
    /// their words over the other's, so the next package sent back asks the other about them in turn. The
    /// proposal itself goes (`Store::remove_comment`); the other's words stay in the records.
    pub fn keep_mine(&mut self, proposal: &Comment) -> Result<()> {
        if proposal.origin != comment::MEMBER { return Ok(()) }
        if proposal.proposal == EDIT || proposal.proposal == BOTH {
            self.settle_changes()?;
            let body: Option<String> = self.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [&proposal.section_id], |r| r.get(0)).optional()?;
            if let Some(body) = body {
                let ids = self.block_ids(&proposal.section_id)?;
                let ranges = changes::pieces(&body);
                let at = ranges.iter().position(|range| changes::key(&body[range.clone()]) == changes::key(&proposal.quote));
                if let (Some(at), true) = (at, ids.len() == ranges.len()) {
                    let manuscript: String = self.db.query_row("SELECT manuscript_id FROM manuscript_sections WHERE id = ?1", [&proposal.section_id], |r| r.get(0))?;
                    let change = Change { entity: BLOCK.into(), entity_id: ids[at].clone(), op: changes::SET.into(), field: "text".into(), parent: proposal.section_id.clone(), manuscript, before: Some(proposal.suggestion.clone()), after: Some(body[ranges[at].clone()].to_string()), ..Default::default() };
                    self.record(&change)?;
                }
            }
        }
        self.remove_comment(&proposal.id)
    }
}

fn put_blocks(tx: &rusqlite::Transaction, section: &str, body: &str, ids: &[String]) -> Result<()> {
    tx.execute("DELETE FROM section_blocks WHERE section_id = ?1", [section])?;
    let ranges = changes::pieces(body);
    let fresh: Vec<String>;
    let ids = if ids.len() == ranges.len() { ids } else { fresh = ranges.iter().map(|_| new_id("B")).collect(); &fresh };
    for (position, (id, range)) in ids.iter().zip(ranges).enumerate() {
        let words = changes::key(&body[range]);
        tx.execute("INSERT INTO section_blocks(section_id, position, block_id, hash) VALUES (?1, ?2, ?3, ?4)", params![section, position as i64, id, block_hash(words)])?;
    }
    Ok(())
}

fn block_hash(words: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(words.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn insert_section(tx: &rusqlite::Transaction, manuscript: &str, position: i64, section: &SectionState, now: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO manuscript_sections(id, manuscript_id, position, name, kind, body, updated_at, bare, level) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![section.id, manuscript, position, section.name, if crate::manuscript::is_kind(&section.kind) { section.kind.as_str() } else { "other" }, section.body, now, section.bare, section.level.max(1)],
    )?;
    put_blocks(tx, &section.id, &section.body, &section.blocks)
}

fn insert_their_comment(tx: &rusqlite::Transaction, manuscript: &str, theirs: &CommentState) -> Result<()> {
    let made = Comment { id: theirs.id.clone(), manuscript_id: manuscript.into(), section_id: theirs.section_id.clone(), quote: theirs.quote.clone(), body: theirs.body.clone(), author: theirs.author.clone(), origin: theirs.origin.clone(), suggestion: theirs.suggestion.clone(), replaced: theirs.replaced.clone(), state: theirs.state.clone(), created_at: theirs.created_at.clone(), ..Default::default() };
    tx.execute("INSERT OR IGNORE INTO manuscript_comments(id, manuscript_id, section_id, quote, body, author, origin, suggestion, replaced, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)", params![made.id, made.manuscript_id, made.section_id, made.quote, made.body, made.author, made.origin, made.suggestion, made.replaced, made.state, made.created_at])?;
    Ok(())
}

/// The manuscript was not here: made as it stands in the package.
fn open_new(tx: &rusqlite::Transaction, package: &Package) -> Result<()> {
    let m = &package.manuscript;
    let now = now_iso();
    let language = if crate::manuscript::is_language(&m.language) { m.language.as_str() } else { crate::manuscript::DEFAULT_LANGUAGE };
    tx.execute("INSERT INTO manuscripts(id, title, language, created_at, updated_at, cite_style, requirement) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![m.id, m.title, language, if m.created_at.is_empty() { &now } else { &m.created_at }, now, m.cite_style, m.requirement])?;
    for (position, section) in m.sections.iter().enumerate() { insert_section(tx, &m.id, position as i64, section, &now)? }
    for theirs in &package.comments {
        if m.sections.iter().any(|s| s.id == theirs.section_id) { insert_their_comment(tx, &m.id, theirs)? }
    }
    Ok(())
}

/// Changes of theirs to wait here, signed with their member and name; written once all are known, so that blocks
/// they added after a block they changed go with that change, and taking one never leaves the other without words.
struct Proposals {
    manuscript: String,
    names: HashMap<String, String>,
    made: Vec<Comment>,
    /// The proposal that changes a block, by the block's id.
    edits: HashMap<String, usize>,
    /// The blocks whose records wait in a proposal: theirs, not in the text, so counting for nobody until taken.
    waiting: HashSet<String>,
}

impl Proposals {
    fn put(&mut self, member: &str, section: &str, kind: &str, quote: &str, suggestion: &str, body: &str) -> usize {
        let author = self.names.get(member).cloned().unwrap_or_default();
        self.made.push(Comment { id: new_id("C"), manuscript_id: self.manuscript.clone(), section_id: section.into(), quote: quote.trim().into(), body: body.into(), author, origin: comment::MEMBER.into(), suggestion: suggestion.trim().into(), state: comment::OPEN.into(), created_at: now_iso(), member: member.into(), proposal: kind.into(), ..Default::default() });
        self.made.len() - 1
    }

    /// The blocks a proposal brings, by their words, with their ids in the other's copy.
    fn bring(&mut self, at: usize, ids: Vec<(String, String)>) {
        let mut held: Vec<(String, String)> = serde_json::from_str(&self.made[at].blocks).unwrap_or_default();
        held.extend(ids);
        self.made[at].blocks = serde_json::to_string(&held).unwrap_or_default();
    }

    fn write(&self, tx: &rusqlite::Transaction, fresh: &[&Change]) -> Result<()> {
        for made in &self.made { comment::insert_comment(tx, made)? }
        for change in fresh.iter().filter(|c| c.entity == BLOCK && self.waiting.contains(&c.entity_id)) {
            tx.execute("UPDATE changes SET aside = 1 WHERE device = ?1 AND seq = ?2", params![change.device, change.seq])?;
        }
        Ok(())
    }
}

/// The manuscript is here: what they changed that this library has not seen, as proposals, and what loses nothing put in.
fn merge(tx: &rusqlite::Transaction, package: &Package, fresh: &[Change], taken: &mut TakenBack) -> Result<()> {
    let m = &package.manuscript;
    let now = now_iso();
    let mut proposals = Proposals { manuscript: m.id.clone(), names: package.members.iter().map(|member| (member.id.clone(), member.name.clone())).collect(), made: vec![], edits: HashMap::new(), waiting: HashSet::new() };
    // Their records by what they are about, oldest first.
    let mut fresh: Vec<&Change> = fresh.iter().collect();
    // In the records' own order (`changes::ORDER`), not their computers' clocks.
    fresh.sort_by(|a, b| (a.clock, &a.device, a.seq).cmp(&(b.clock, &b.device, b.seq)));
    let of = |entity: &str, id: &str| -> Vec<&Change> { fresh.iter().copied().filter(|c| c.entity == entity && c.entity_id == id && !c.empty()).collect() };
    let by = |list: &[&Change]| list.last().map(|c| c.member.clone()).unwrap_or_default();
    // The sections here, with their blocks.
    let local: Vec<(String, String, String, i64)> = {
        let mut stmt = tx.prepare("SELECT id, name, body, position FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
        stmt.query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let ids_of = |section: &str| -> Result<Vec<String>> {
        let mut stmt = tx.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
        Ok(stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    };
    // The title.
    let titles = of(MANUSCRIPT, &m.id).into_iter().filter(|c| c.field == "title").collect::<Vec<_>>();
    if let Some(first) = titles.first() {
        let here: String = tx.query_row("SELECT title FROM manuscripts WHERE id = ?1", [&m.id], |r| r.get(0))?;
        if here != m.title {
            if Some(here.as_str()) == first.before.as_deref() {
                tx.execute("UPDATE manuscripts SET title = ?2 WHERE id = ?1", params![m.id, m.title])?;
                taken.applied += 1;
            } else if let Some((section, ..)) = local.first() {
                proposals.put(&by(&titles), section, TITLE, "", "", &m.title);
            }
        }
    }
    // Sections they added, or wrote in after this side took them out: made here after the one before them.
    for (at, section) in m.sections.iter().enumerate() {
        if local.iter().any(|(id, ..)| *id == section.id) { continue }
        let touched = of(SECTION, &section.id).iter().any(|c| c.op == changes::ADD) || fresh.iter().any(|c| c.entity == BLOCK && c.parent == section.id);
        if !touched { continue }
        let positions: Vec<(String, i64)> = {
            let mut stmt = tx.prepare("SELECT id, position FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
            stmt.query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let after = m.sections[..at].iter().rev().find_map(|before| positions.iter().find(|(id, _)| *id == before.id).map(|(_, position)| *position));
        let position = after.map_or(0, |p| p + 1);
        tx.execute("UPDATE manuscript_sections SET position = position + 1 WHERE manuscript_id = ?1 AND position >= ?2", params![m.id, position])?;
        insert_section(tx, &m.id, position, section, &now)?;
        let member = by(&of(SECTION, &section.id)).to_string();
        let member = if member.is_empty() { fresh.iter().rev().find(|c| c.parent == section.id).map(|c| c.member.clone()).unwrap_or_default() } else { member };
        proposals.put(&member, &section.id, SECTION_ADDED, "", "", "");
        taken.applied += 1;
    }
    for (id, name, body, _) in &local {
        let Some(theirs) = m.sections.iter().find(|s| s.id == *id) else {
            // They took the section out: a remark, the section stays until the person removes it.
            let removed = of(SECTION, id).into_iter().filter(|c| c.op == changes::REMOVE).collect::<Vec<_>>();
            if !removed.is_empty() { proposals.put(&by(&removed), id, SECTION_REMOVED, "", "", ""); }
            continue;
        };
        // The name.
        let names = of(SECTION, id).into_iter().filter(|c| c.field == "name").collect::<Vec<_>>();
        if let Some(first) = names.first() && *name != theirs.name {
            if Some(name.as_str()) == first.before.as_deref() {
                tx.execute("UPDATE manuscript_sections SET name = ?2 WHERE id = ?1", params![id, theirs.name])?;
                taken.applied += 1;
            } else {
                proposals.put(&by(&names), id, RENAMED, "", "", &theirs.name);
            }
        }
        // The text, block by block.
        let ours = held_blocks(body, &ids_of(id)?);
        let mine = held_blocks(&theirs.body, &theirs.blocks);
        if ours.iter().all(|block| changes::key(&block.text).is_empty()) && !mine.is_empty() && fresh.iter().any(|c| c.entity == BLOCK && c.parent == *id) {
            // Nothing written here: theirs goes in as it is.
            tx.execute("UPDATE manuscript_sections SET body = ?2 WHERE id = ?1", params![id, theirs.body])?;
            put_blocks(tx, id, &theirs.body, &theirs.blocks)?;
            taken.applied += 1;
            continue;
        }
        let mut j = 0;
        while j < mine.len() {
            let block = &mine[j];
            let records = of(BLOCK, &block.id);
            if block.id.is_empty() || records.is_empty() { j += 1; continue }
            if let Some(here) = ours.iter().find(|b| b.id == block.id) {
                if changes::key(&here.text) == changes::key(&block.text) { j += 1; continue }
                let base = records.iter().find(|c| c.op == changes::SET).and_then(|c| c.before.as_deref()).map(changes::key);
                let kind = if base == Some(changes::key(&here.text)) { EDIT } else { BOTH };
                let made = proposals.put(&by(&records), id, kind, &here.text, &block.text, "");
                proposals.edits.insert(block.id.clone(), made);
                proposals.waiting.insert(block.id.clone());
                j += 1;
                continue;
            }
            // Blocks of theirs not here: one proposal for the run of them, standing on the block before (or after) it.
            let start = j;
            while j < mine.len() && !mine[j].id.is_empty() && !ours.iter().any(|b| b.id == mine[j].id) && !of(BLOCK, &mine[j].id).is_empty() { j += 1 }
            let run: Vec<&str> = mine[start..j].iter().map(|b| changes::key(&b.text)).collect();
            let ids: Vec<(String, String)> = mine[start..j].iter().map(|b| (changes::key(&b.text).to_string(), b.id.clone())).collect();
            proposals.waiting.extend(ids.iter().map(|(_, id)| id.clone()));
            let member = by(&of(BLOCK, &mine[j - 1].id));
            let before = mine[..start].iter().rev().find_map(|b| ours.iter().find(|o| o.id == b.id));
            let after = mine[j..].iter().find_map(|b| ours.iter().find(|o| o.id == b.id));
            match (before, after) {
                // After a block they changed too: one proposal brings both.
                (Some(anchor), _) if proposals.edits.contains_key(&anchor.id) => {
                    let at = proposals.edits[&anchor.id];
                    let grown = format!("{}\n\n{}", proposals.made[at].suggestion, run.join("\n\n"));
                    proposals.made[at].suggestion = grown;
                    proposals.bring(at, ids);
                }
                (Some(anchor), _) => { let at = proposals.put(&member, id, ADD, &anchor.text, &format!("{}\n\n{}", changes::key(&anchor.text), run.join("\n\n")), ""); proposals.bring(at, ids); }
                (None, Some(anchor)) => { let at = proposals.put(&member, id, ADD, &anchor.text, &format!("{}\n\n{}", run.join("\n\n"), changes::key(&anchor.text)), ""); proposals.bring(at, ids); }
                (None, None) => { let at = proposals.put(&member, id, ADD, "", &run.join("\n\n"), ""); proposals.bring(at, ids); }
            }
        }
        // Blocks here they took out.
        for (n, here) in ours.iter().enumerate() {
            if here.id.is_empty() || mine.iter().any(|b| b.id == here.id) { continue }
            let removed = of(BLOCK, &here.id).into_iter().filter(|c| c.op == changes::REMOVE || c.op == changes::MOVE).collect::<Vec<_>>();
            let Some(last) = removed.last() else { continue };
            proposals.waiting.insert(here.id.clone());
            // Moved into another section of theirs: there it comes as an addition, here it goes as a removal.
            let unchanged = removed.iter().find(|c| c.op == changes::REMOVE).and_then(|c| c.before.as_deref()).map(changes::key) == Some(changes::key(&here.text));
            if !unchanged && last.op == changes::REMOVE {
                proposals.put(&last.member, id, REMOVE_CHANGED, &here.text, "", "");
                continue;
            }
            // The words with the block before it (or after it), put back without it.
            let start = changes::pieces(body)[n].start;
            if n > 0 {
                let previous = changes::pieces(body)[n - 1].clone();
                let end = start + here.text.trim_end().len();
                proposals.put(&last.member, id, REMOVE, &body[previous.start..end], changes::key(&ours[n - 1].text), "");
            } else if let Some(next) = ours.get(1) {
                let range = changes::pieces(body)[1].clone();
                proposals.put(&last.member, id, REMOVE, &body[start..range.start + next.text.trim_end().len()], changes::key(&next.text), "");
            } else {
                proposals.put(&last.member, id, REMOVE, &here.text, "", "");
            }
        }
    }
    // The outline: theirs when this side left it as it was.
    let outlines = of(MANUSCRIPT, &m.id).into_iter().filter(|c| c.field == changes::OUTLINE).collect::<Vec<_>>();
    if let Some(first) = outlines.first() {
        let here: Vec<(String, i64)> = {
            let mut stmt = tx.prepare("SELECT id, level FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
            stmt.query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let theirs: Vec<(String, i64)> = m.sections.iter().map(|s| (s.id.clone(), s.level as i64)).collect();
        let base: Option<Vec<(String, i64)>> = first.before.as_deref().and_then(|text| serde_json::from_str(text).ok());
        let held_here: Vec<(String, i64)> = here.iter().filter(|(id, _)| theirs.iter().any(|(t, _)| t == id)).cloned().collect();
        let base_held: Option<Vec<(String, i64)>> = base.map(|base| base.into_iter().filter(|(id, _)| here.iter().any(|(h, _)| h == id)).collect());
        if held_here != theirs.iter().filter(|(id, _)| here.iter().any(|(h, _)| h == id)).cloned().collect::<Vec<_>>() {
            if base_held.as_ref() == Some(&held_here) || base_held.is_none() {
                // In their order, the sections only here after the one they followed.
                let mut order: Vec<(String, i64)> = theirs.iter().filter(|(id, _)| here.iter().any(|(h, _)| h == id)).cloned().collect();
                for (n, (id, level)) in here.iter().enumerate() {
                    if order.iter().any(|(o, _)| o == id) { continue }
                    let at = here[..n].iter().rev().find_map(|(before, _)| order.iter().position(|(o, _)| o == before)).map_or(0, |p| p + 1);
                    order.insert(at, (id.clone(), *level));
                }
                for (position, (id, level)) in order.iter().enumerate() {
                    tx.execute("UPDATE manuscript_sections SET position = ?2, level = ?3 WHERE id = ?1", params![id, position as i64, level])?;
                }
                taken.applied += 1;
            } else if let Some((section, _)) = here.first() {
                proposals.put(&by(&outlines), section, OUTLINE, "", "", "");
            }
        }
    }
    // Their comments, and what they did with the comments both have.
    for theirs in &package.comments {
        let records = of(COMMENT, &theirs.id);
        if records.is_empty() { continue }
        let here: Option<(String, String)> = tx.query_row("SELECT state, body FROM manuscript_comments WHERE id = ?1", [&theirs.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        match here {
            None => {
                let section_here: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM manuscript_sections WHERE id = ?1)", [&theirs.section_id], |r| r.get(0))?;
                if section_here {
                    insert_their_comment(tx, &m.id, theirs)?;
                    taken.applied += 1;
                }
            }
            Some((state, body)) => {
                for (field, now, value) in [("state", &state, &theirs.state), ("body", &body, &theirs.body)] {
                    let first = records.iter().find(|c| c.field == field);
                    if let Some(first) = first && now != value && first.before.as_deref() == Some(now.as_str()) {
                        tx.execute(&format!("UPDATE manuscript_comments SET {field} = ?2 WHERE id = ?1"), params![theirs.id, value])?;
                        taken.applied += 1;
                    }
                }
            }
        }
    }
    proposals.write(tx, &fresh)?;
    taken.proposals = proposals.made.len();
    taken.both = proposals.made.iter().filter(|made| made.proposal == BOTH).count();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::Me;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-roundtrip-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn person(store: &mut Store, member: &str, name: &str) {
        store.act_as(&Me { member: member.into(), name: name.into(), color: changes::color_for(member).into(), device: format!("D-{member}") }).unwrap();
        store.set_agent("").unwrap();
    }

    fn paper(title: &str, doi: &str) -> Paper {
        Paper { title: title.into(), doi: doi.into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() }
    }

    /// Ann's library with a manuscript citing one paper, and Ben's library holding nothing.
    fn two() -> (Store, Store, String, String, std::path::PathBuf) {
        let (a, b) = (folder("ann"), folder("ben"));
        let mut ann = Store::open(&a).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let mut ben = Store::open(&b).unwrap();
        person(&mut ben, "U-ben", "Ben");
        let cited = ann.add_paper(paper("Roots and water", "10.1000/roots.2021")).unwrap();
        ann.keep_cite_key(&cited.id, "Zhang2021").unwrap();
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching.\n\nThe question is open.").unwrap();
        let file = folder("files").join("roots.wispms");
        (ann, ben, manuscript.id, intro, file)
    }

    fn body(store: &Store, section: &str) -> String {
        store.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).unwrap()
    }

    /// Take a proposal as the window does: the quote replaced by the suggestion, credited to its member.
    fn take(store: &mut Store, comment: &Comment) {
        let text = body(store, &comment.section_id);
        let range = comment::locate(&text, &comment.quote, None).unwrap_or(text.len()..text.len());
        let mut now = text.clone();
        now.replace_range(range, &comment.suggestion);
        store.credit_proposal(comment).unwrap();
        store.save_section_body(&comment.section_id, &now).unwrap();
        store.save_comment(&comment.taken()).unwrap();
    }

    /// Take a proposal back as the window does: the comment waits again, then the words it replaced are put back.
    fn take_back(store: &mut Store, taken: &Comment) {
        let text = body(store, &taken.section_id);
        let range = comment::locate(&text, &taken.quote, None).unwrap();
        let mut now = text.clone();
        now.replace_range(range, &taken.replaced);
        store.save_comment(&taken.taken_back()).unwrap();
        store.save_section_body(&taken.section_id, &now).unwrap();
    }

    #[test]
    fn a_proposal_counts_for_its_author_only_while_it_is_taken() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        // Ben adds a paragraph after the first and rewrites the second; meanwhile Ann rewrote her second too.
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nBen's new paragraph about roots.\n\nDrought changes branching, as Ben found in rice.\n\nThe question is open.").unwrap();
        let back = folder("states").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, as Ann wrote.\n\nThe question is open.").unwrap();
        ann.take_manuscript_package(&back).unwrap();
        let signs = |store: &Store| store.block_signs(&intro).unwrap().into_iter().map(|s| s.member).collect::<Vec<_>>();
        let ben_of = |store: &Store| store.contributions(&id).unwrap().shares.into_iter().find(|s| s.member == "U-ben" && s.agent.is_empty()).unwrap_or_default();
        let names_ben = |store: &Store| changes::credit_statement(&store.contributions(&id).unwrap(), "en").contains("Ben");
        let proposals = |store: &Store| store.comments(&id).unwrap().into_iter().filter(|c| c.origin == comment::MEMBER).collect::<Vec<_>>();
        let nothing_of_ben = |store: &Store, state: &str| {
            assert_eq!(signs(store), vec!["U-ann"; 3], "{state}: Ann's text is Ann's");
            let share = ben_of(store);
            assert_eq!((share.standing, share.blocks, share.wrote, share.edited), (0, 0, 0, 0), "{state}: {share:?}");
            assert!(!names_ben(store), "{state}: {}", changes::credit_statement(&store.contributions(&id).unwrap(), "en"));
            assert_eq!(store.manuscript_people(&id).unwrap(), vec!["U-ann".to_string()], "{state}");
            // The records of what Ben proposed, and that they are his, stay.
            assert!(store.manuscript_changes(&id).unwrap().iter().any(|c| c.member == "U-ben" && c.entity == BLOCK), "{state}");
        };
        let all_of_ben = |store: &Store, state: &str| {
            assert_eq!(signs(store), vec!["U-ann", "U-ben", "U-ben", "U-ann"], "{state}");
            let share = ben_of(store);
            assert_eq!((share.blocks, share.wrote, share.edited), (2, 1, 1), "{state}: {share:?}");
            assert!(share.standing > 0 && names_ben(store), "{state}");
        };
        // Waiting: nothing of Ben's stands in the text, and nothing counts as his.
        assert_eq!(proposals(&ann).len(), 2);
        nothing_of_ben(&ann, "waiting");
        // Taken: his from that moment.
        for proposal in proposals(&ann) { take(&mut ann, &proposal) }
        all_of_ben(&ann, "taken");
        // Taken back: no longer his.
        for taken in proposals(&ann) { take_back(&mut ann, &taken) }
        assert_eq!(body(&ann, &intro), "Roots sense water [@Zhang2021].\n\nDrought changes branching, as Ann wrote.\n\nThe question is open.");
        nothing_of_ben(&ann, "taken back");
        // Taken again: his once, not twice.
        for proposal in proposals(&ann) { take(&mut ann, &proposal) }
        all_of_ben(&ann, "taken again");
        for taken in proposals(&ann) { take_back(&mut ann, &taken) }
        // Dismissed: never his.
        for proposal in proposals(&ann) { ann.keep_mine(&proposal).unwrap() }
        assert!(proposals(&ann).is_empty());
        nothing_of_ben(&ann, "dismissed");
    }

    #[test]
    fn a_manuscript_goes_out_and_comes_back_signed() {
        let (mut ann, mut ben, id, intro, file) = two();
        let manifest = ann.export_manuscript_package(&id, &file, false).unwrap();
        assert_eq!((manifest.papers, manifest.from.name.as_str()), (1, "Ann"));
        assert!(peek(&file).unwrap().changes > 0);
        assert!(ann.export_manuscript_package(&id, &file, false).is_err(), "never over a file");
        // Ben opens it: the manuscript as it stands, the cited paper with its key, Ann's records.
        let opened = ben.take_manuscript_package(&file).unwrap();
        assert!(opened.opened);
        assert_eq!(opened.papers_added, 1);
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        assert_eq!(ben.cite_keys().unwrap().keys().cloned().collect::<Vec<_>>(), vec!["Zhang2021".to_string()]);
        assert!(ben.block_signs(&intro).unwrap().iter().all(|s| s.member == "U-ann"));
        // Ben changes one paragraph, adds one and comments.
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, as Ben found.\n\nThe question is open.\n\nBen's new paragraph.").unwrap();
        ben.add_comment(&id, &intro, "question", "Which question?", "Ben", comment::PERSON).unwrap();
        let back = folder("back").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        // Ann takes it back: nothing changed in her text, two proposals of Ben's, his comment.
        let taken = ann.take_manuscript_package(&back).unwrap();
        assert!(!taken.opened);
        assert_eq!((taken.proposals, taken.both, taken.from.as_str()), (2, 0, "Ben"));
        assert_eq!(taken.papers_joined, 1);
        assert!(body(&ann, &intro).contains("Drought changes branching.\n\n"));
        let comments = ann.comments(&id).unwrap();
        assert!(comments.iter().any(|c| c.origin == comment::PERSON && c.body == "Which question?"));
        let proposals: Vec<Comment> = comments.into_iter().filter(|c| c.origin == comment::MEMBER).collect();
        assert!(proposals.iter().all(|c| c.member == "U-ben" && c.author == "Ben" && c.proposes()));
        // Taking them: the words are Ben's, signed his.
        for proposal in &proposals { take(&mut ann, proposal) }
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        let signs = ann.block_signs(&intro).unwrap();
        assert_eq!(signs.iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann", "U-ben", "U-ann", "U-ben"]);
        assert_eq!(ann.manuscript_people(&id).unwrap().len(), 2);
        // Ben began one paragraph and changed one of Ann's: taking his new one does not make it two begun.
        let ben_share = ann.contributions(&id).unwrap().shares.into_iter().find(|s| s.member == "U-ben" && s.agent.is_empty()).unwrap();
        assert_eq!((ben_share.wrote, ben_share.edited), (1, 1));
        // Taking the same package again changes nothing.
        let again = ann.take_manuscript_package(&back).unwrap();
        assert_eq!((again.changes, again.proposals), (0, 0));
        // Sent back to Ben: his own words come home as his blocks, nothing to propose.
        let home = folder("home").join("roots.wispms");
        ann.export_manuscript_package(&id, &home, false).unwrap();
        let returned = ben.take_manuscript_package(&home).unwrap();
        assert_eq!(returned.proposals, 0, "{:#?}", ben.comments(&id).unwrap());
        assert_eq!(ann.block_signs(&intro).unwrap().iter().map(|s| s.block.clone()).collect::<Vec<_>>(), ben.block_signs(&intro).unwrap().iter().map(|s| s.block.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_block_both_changed_keeps_both() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, says Ben.\n\nThe question is open.").unwrap();
        let back = folder("both").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        // Meanwhile Ann changed the same paragraph.
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, says Ann.\n\nThe question is open.").unwrap();
        let taken = ann.take_manuscript_package(&back).unwrap();
        assert_eq!((taken.proposals, taken.both), (1, 1));
        assert!(body(&ann, &intro).contains("says Ann"), "hers stays in the text");
        let proposal = ann.comments(&id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
        assert_eq!((proposal.proposal.as_str(), proposal.suggestion.as_str()), (BOTH, "Drought changes branching, says Ben."));
        assert_eq!(proposal.quote, "Drought changes branching, says Ann.");
        // Taken while her own change of the block is a fresh record: his words are his, hers stay hers in the records.
        take(&mut ann, &proposal);
        assert_eq!(ann.block_signs(&intro).unwrap()[1].member, "U-ben");
        assert!(ann.manuscript_changes(&id).unwrap().iter().any(|c| c.member == "U-ann" && c.after.as_deref().is_some_and(|after| after.contains("says Ann"))));
    }

    #[test]
    fn an_addition_after_a_changed_block_comes_with_that_change() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching a lot.\n\nBen adds this.\n\nThe question is open.").unwrap();
        let back = folder("grow").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, Ann says.\n\nThe question is open.").unwrap();
        let taken = ann.take_manuscript_package(&back).unwrap();
        assert_eq!((taken.proposals, taken.both), (1, 1));
        let proposal = ann.comments(&id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
        assert_eq!(proposal.suggestion, "Drought changes branching a lot.\n\nBen adds this.");
        take(&mut ann, &proposal);
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        assert_eq!(ann.block_signs(&intro).unwrap().iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann", "U-ben", "U-ben", "U-ann"]);
    }

    #[test]
    fn an_edit_left_as_it_was_is_asked_of_the_other_in_turn() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, says Ben.\n\nThe question is open.").unwrap();
        let back = folder("keep").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        ann.take_manuscript_package(&back).unwrap();
        let proposal = ann.comments(&id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
        ann.keep_mine(&proposal).unwrap();
        assert!(ann.comments(&id).unwrap().iter().all(|c| c.origin != comment::MEMBER));
        // Sent to Ben again: Ann's words come to him as her proposal; his text is his until he takes it.
        let again = folder("keep2").join("roots.wispms");
        ann.export_manuscript_package(&id, &again, false).unwrap();
        let taken = ben.take_manuscript_package(&again).unwrap();
        assert_eq!(taken.proposals, 1);
        let hers = ben.comments(&id).unwrap().into_iter().find(|c| c.origin == comment::MEMBER).unwrap();
        assert_eq!((hers.member.as_str(), hers.suggestion.as_str()), ("U-ann", "Drought changes branching."));
        assert!(body(&ben, &intro).contains("says Ben"));
    }

    #[test]
    fn a_removal_and_a_new_section_come_as_they_should() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nThe question is open.").unwrap();
        let added = ben.add_section(&id, "Outlook", "other").unwrap();
        ben.save_section_body(&added.id, "Ben looks ahead.").unwrap();
        let back = folder("rm").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        let taken = ann.take_manuscript_package(&back).unwrap();
        // The section is made (it loses nothing), with a remark; the removal waits.
        let manuscript = ann.manuscript(&id).unwrap().unwrap();
        let outlook = manuscript.sections.iter().find(|s| s.name == "Outlook").unwrap();
        assert_eq!(outlook.body, "Ben looks ahead.");
        assert_eq!(ann.block_signs(&outlook.id).unwrap()[0].member, "U-ben");
        let comments = ann.comments(&id).unwrap();
        assert!(comments.iter().any(|c| c.proposal == SECTION_ADDED && c.section_id == outlook.id));
        let removal = comments.iter().find(|c| c.proposal == REMOVE).unwrap();
        assert!(body(&ann, &intro).contains("Drought changes branching."));
        take(&mut ann, removal);
        assert_eq!(body(&ann, &intro), "Roots sense water [@Zhang2021].\n\nThe question is open.");
        assert!(taken.applied >= 1);
    }

    #[test]
    fn a_manuscript_taken_in_puts_the_blank_one_away() {
        let (ann, mut ben, id, _, file) = two();
        // Ben opened 写作 before: the empty manuscript it makes, never written in.
        let blank = ben.create_manuscript("", "en").unwrap();
        assert!(ben.manuscript_blank(&blank.id).unwrap());
        ann.export_manuscript_package(&id, &file, false).unwrap();
        assert!(ben.take_manuscript_package(&file).unwrap().opened);
        assert_eq!(ben.manuscripts().unwrap().iter().map(|m| m.id.clone()).collect::<Vec<_>>(), vec![id.clone()]);
        // One he wrote in stays.
        let (ann, mut ben, id, _, file) = two();
        let own = ben.create_manuscript("", "en").unwrap();
        ben.save_section_body(&own.sections[0].id, "Ben's own start.").unwrap();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        assert_eq!(ben.manuscripts().unwrap().len(), 2);
    }

    #[test]
    fn a_key_held_by_another_paper_is_written_anew() {
        let (ann, mut ben, id, intro, file) = two();
        // Ben's library names another paper Zhang2021.
        let other = ben.add_paper(paper("Leaves", "10.1000/leaves.2020")).unwrap();
        ben.keep_cite_key(&other.id, "Zhang2021").unwrap();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        let taken = ben.take_manuscript_package(&file).unwrap();
        assert_eq!(taken.rekeyed, vec![("Zhang2021".to_string(), "Zhang2021b".to_string())]);
        assert!(body(&ben, &intro).starts_with("Roots sense water [@Zhang2021b]."));
    }

    #[test]
    fn pdfs_go_with_it_when_asked() {
        let (ann, mut ben, id, _, file) = two();
        let mut ann = ann;
        let cited = ann.list_papers().unwrap()[0].id.clone();
        let pdf = folder("pdf").join("roots.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 roots").unwrap();
        ann.import_file(&cited, &pdf, "fulltext").unwrap();
        let manifest = ann.export_manuscript_package(&id, &file, true).unwrap();
        assert_eq!(manifest.files, 1);
        let taken = ben.take_manuscript_package(&file).unwrap();
        assert_eq!(taken.files, 1);
        assert_eq!(ben.list_files().unwrap().len(), 1);
    }

    #[test]
    fn a_newer_package_is_refused() {
        let (ann, mut ben, id, _, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        // The same package said to be of a newer form.
        let mut tar = archive::open(&file).unwrap();
        let mut manifest = read_manifest(&mut tar).unwrap();
        let mut rest = vec![];
        while let Some((name, _)) = tar.next().unwrap() {
            let mut bytes = vec![];
            tar.read_into(&mut bytes).unwrap();
            rest.push((name, bytes));
        }
        manifest.format = FORMAT + 1;
        let newer = folder("newer").join("roots.wispms");
        let mut out = TarWriter { out: GzEncoder::new(std::fs::File::create(&newer).unwrap(), Compression::fast()) };
        out.add_bytes(MANIFEST, &serde_json::to_vec(&manifest).unwrap()).unwrap();
        for (name, bytes) in rest { out.add_bytes(&name, &bytes).unwrap() }
        out.finish().unwrap().finish().unwrap();
        assert!(ben.take_manuscript_package(&newer).unwrap_err().to_string().contains("更新版本"));
        assert!(ben.manuscripts().unwrap().iter().all(|m| m.id != id));
    }

    #[test]
    fn a_word_file_with_tracked_changes_is_signed_by_their_author() {
        let draft = crate::manuscript::Draft {
            title: "Roots".into(),
            language: "en".into(),
            sections: vec![crate::manuscript::DraftSection { name: "Introduction".into(), kind: "introduction".into(), paragraphs: vec!["Mine.".into(), "Carol inserted this.".into()], ..Default::default() }],
            inserted: vec![(0, "Carol inserted this.".into(), "Carol Li".into())],
            ..Default::default()
        };
        let mut store = Store::open(&folder("word")).unwrap();
        person(&mut store, "U-ann", "Ann");
        let manuscript = store.import_manuscript(&draft, "docx", "roots.docx", None).unwrap();
        let signs = store.block_signs(&manuscript.sections[0].id).unwrap();
        assert_eq!(signs[0].member, "U-ann");
        assert_eq!(signs[1].member, changes::named_member("Carol Li"));
        assert!(store.members().unwrap().iter().any(|m| m.name == "Carol Li"));
    }
}
