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
/// The largest `package.json` read, and the most bytes of full texts one package unpacks.
const MOST_PACKAGE: u64 = 256 << 20;
const MOST_FILES: u64 = 4 << 30;

/// A full text's name in a package: `files/<sha256>.pdf`, the hash in lowercase hex, nothing else.
fn package_file(name: &str) -> bool {
    name.strip_prefix(FILES).and_then(|rest| rest.strip_prefix('/')).and_then(|rest| rest.strip_suffix(".pdf")).is_some_and(|sha| sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// What kind of change of the other's a proposal stands for (`Comment::proposal`).
pub const EDIT: &str = "edit";
/// They changed a block this side changed too: theirs is the proposal, this side's stays in the text.
pub const BOTH: &str = "both";
pub const ADD: &str = "add";
pub const REMOVE: &str = "remove";
/// They took out a block this side changed: a remark, the block stays.
pub const REMOVE_CHANGED: &str = "remove-changed";
/// They changed a block this side took out: taken, it comes back in their words.
pub const CHANGED_REMOVED: &str = "changed-removed";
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
    /// The ids of a section's blocks in order, as its text was last settled (`settle_changes`; one more read is not
    /// made here, so the window can ask before a frame): what `roundtrip::standing` places proposals by.
    pub fn section_blocks(&self, section: &str) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
        Ok(stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The manuscript as it stands, its comments and its records, read in one transaction that also seals the
    /// records: what another connection writes after (the window's typing) goes into records of its own, never
    /// into one a package holds. Read only with nothing waiting to be settled, under the write lock: words typed
    /// after the last settling would be in the text and in no record, so the lock is let go, they are settled,
    /// and it is taken again.
    fn sealed_state(&self, manuscript_id: &str) -> Result<(crate::manuscript::Manuscript, ManuscriptState, Vec<CommentState>, Vec<Change>)> {
        // Settled once whatever the queue holds: settling is also what gives a section written before records were
        // kept the ids of its blocks (`changes::fill_blocks`), which the package must carry for the other's changes to
        // come back as changes of these blocks.
        self.settle_changes()?;
        let mut tries = 0;
        let tx = loop {
            let tx = rusqlite::Transaction::new_unchecked(&self.db, rusqlite::TransactionBehavior::Immediate)?;
            let queued: i64 = tx.query_row("SELECT count(*) FROM change_queue", [], |r| r.get(0))?;
            if queued == 0 { break tx }
            drop(tx);
            tries += 1;
            if tries == 20 { bail!("这份稿件一直在改动，等写完一段再导出。") }
            self.settle_changes()?;
        };
        let manuscript = self.manuscript(manuscript_id)?.ok_or_else(|| anyhow!("没有这份稿件：{manuscript_id}"))?;
        let mut sections = vec![];
        for section in &manuscript.sections {
            sections.push(SectionState { id: section.id.clone(), name: section.name.clone(), kind: section.kind.clone(), level: section.level, bare: section.bare, body: section.body.clone(), blocks: self.section_blocks(&section.id)? });
        }
        let state = ManuscriptState { id: manuscript.id.clone(), title: manuscript.title.clone(), language: manuscript.language.clone(), cite_style: manuscript.cite_style.clone(), requirement: manuscript.requirement.clone(), created_at: manuscript.created_at.clone(), sections };
        let comments: Vec<CommentState> = self.comments(manuscript_id)?.into_iter().filter(|c| c.origin != comment::MEMBER).map(|c| CommentState { id: c.id, section_id: c.section_id, quote: c.quote, body: c.body, author: c.author, origin: c.origin, suggestion: c.suggestion, replaced: c.replaced, state: c.state, created_at: c.created_at }).collect();
        let records: Vec<Change> = {
            let mut stmt = tx.prepare(&format!("SELECT {} FROM changes WHERE manuscript = ?1 ORDER BY device, seq", changes::CHANGE_COLUMNS))?;
            stmt.query_map([manuscript_id], changes::read_change)?.collect::<rusqlite::Result<_>>()?
        };
        tx.execute("UPDATE changes SET sealed = 1 WHERE manuscript = ?1", [manuscript_id])?;
        tx.commit()?;
        Ok((manuscript, state, comments, records))
    }

    /// Write a manuscript as a 稿件往返包 at `target` (never over a file there), with the PDFs of the papers it
    /// cites when `with_files`. Its records are sealed before the file is written (`sealed_state`): they have left
    /// this device, and are never folded into again, even when the writing fails.
    pub fn export_manuscript_package(&self, manuscript_id: &str, target: &Path, with_files: bool) -> Result<Manifest> {
        if target.exists() { bail!("{} 已经存在，换个文件名再导出。", target.display()) }
        let (manuscript, state, comments, records) = self.sealed_state(manuscript_id)?;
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
        // The full texts unpacked, by their names in the package: only these are ever read from `staging`.
        let mut unpacked: HashSet<String> = HashSet::new();
        let read = (|| -> Result<Package> {
            let mut package: Option<Package> = None;
            let mut written: u64 = 0;
            while let Some((name, size)) = tar.next()? {
                if archive::apple_fork(&name) { tar.read_into(&mut std::io::sink())?; continue }
                let Some(name) = archive::inside(&name) else { tar.read_into(&mut std::io::sink())?; continue };
                if name == PACKAGE {
                    if size > MOST_PACKAGE || package.is_some() { bail!(NOT_PACKAGE) }
                    let mut bytes = Vec::with_capacity(size as usize);
                    tar.read_into(&mut bytes)?;
                    package = Some(serde_json::from_slice(&bytes).map_err(|_| anyhow!(NOT_PACKAGE))?);
                } else if package_file(&name) && !unpacked.contains(&name) && package.as_ref().is_some_and(|package| package.papers.iter().any(|cited| cited.files.contains(&name))) {
                    // A full text the package names, once; the package itself comes before them. A size is the
                    // header's word for it, any number: each is held to the bound, and so is their sum.
                    written = written.checked_add(size).filter(|all| size <= MOST_FILES && *all <= MOST_FILES).ok_or_else(|| anyhow!("这个稿件往返包里的全文加起来超过 {} GB，没有收回。", MOST_FILES >> 30))?;
                    std::fs::create_dir_all(&staging)?;
                    let mut out = std::fs::File::create(staging.join(&name[FILES.len() + 1..]))?;
                    tar.read_into(&mut out)?;
                    unpacked.insert(name);
                } else {
                    tar.read_into(&mut std::io::sink())?;
                }
            }
            package.ok_or_else(|| anyhow!(NOT_PACKAGE))
        })();
        let taken = read.and_then(|package| {
            if package.manuscript.id != manifest.manuscript { bail!(NOT_PACKAGE) }
            self.take_package(&manifest, package, &staging, &unpacked)
        });
        let _ = std::fs::remove_dir_all(&staging);
        // A manuscript taken in is the first real one: the empty one 写作 opened the library with gives way to it.
        if let Ok(taken) = &taken && taken.opened { self.retire_blank_manuscripts(&taken.manuscript)?; }
        taken
    }

    fn take_package(&mut self, manifest: &Manifest, mut package: Package, staging: &Path, unpacked: &HashSet<String>) -> Result<TakenBack> {
        // What refuses the package is asked before anything is written into the library.
        if package.changes.iter().any(|change| !changes::readable(change)) { bail!("这个稿件往返包里有更新版本的 Wisp Study 才认识的改动记录，请升级后再收回。") }
        self.settle_changes()?;
        let held_here: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1)", [&package.manuscript.id], |r| r.get(0))?;
        let removed: bool = self.db.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1 AND removed_at != '')", [&package.manuscript.id], |r| r.get(0))?;
        if removed { bail!("这份稿件在这个文献库里已经移除了，收回前先在别的文献库里打开它，或请对方另存一份。") }
        let mut taken = TakenBack { manuscript: package.manuscript.id.clone(), title: package.manuscript.title.clone(), from: manifest.from.name.clone(), ..Default::default() };
        // A cited paper's full texts: those of its files that came in this package, never a path it names elsewhere.
        let files_of = |cited: &CitedPaper| -> Vec<std::path::PathBuf> { cited.files.iter().filter(|file| unpacked.contains(file.as_str())).map(|file| staging.join(&file[FILES.len() + 1..])).collect() };
        // The papers first: each is the same paper here, joined or added.
        let theirs: Vec<Paper> = package.papers.iter().map(|cited| cited.paper.clone()).collect();
        let their_keys: BTreeMap<String, String> = package.papers.iter().map(|cited| (cited.key.clone(), cited.paper.id.clone())).collect();
        let mut here: HashMap<String, String> = HashMap::new();
        for cited in &package.papers {
            let mut held = self.existing_paper(&cited.paper)?;
            if held.is_none() {
                for file in files_of(cited) {
                    let Ok(bytes) = std::fs::read(&file) else { continue };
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
            for source in files_of(cited) {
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
        // What this library knew of the manuscript before: the records its decisions are measured against.
        let known: HashSet<(String, i64)> = {
            let mut stmt = self.db.prepare("SELECT device, seq FROM changes WHERE manuscript = ?1")?;
            stmt.query_map([&package.manuscript.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        // Their records name the papers their keys meant by the ids of the copy they come from: kept with this
        // library's ids, so that sent on through a share (`Change::keys`) they name papers the others know.
        let fresh: Vec<Change> = package.changes.iter().filter(|change| !known.contains(&(change.device.clone(), change.seq))).cloned().map(|mut change| {
            for paper in change.keys.values_mut() { if let Some(ours) = here.get(paper.as_str()) { *paper = ours.clone() } }
            change
        }).collect();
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
                    &format!("INSERT OR IGNORE INTO changes({}, sealed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 1)", changes::CHANGE_COLUMNS),
                    params![change.device, change.seq, change.member, change.agent, change.at, change.format, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, change.clock, changes::keys_column(&change.keys)],
                )?;
            }
            if held_here {
                // Measured against this library's words in its keys, as the package's text was (`rekeyed`).
                let read: Vec<Change> = fresh.iter().map(|change| crate::citekeys::read_here(&tx, change)).collect::<Result<_>>()?;
                merge(&tx, &package, &read, &mut taken)?;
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
                let ids = self.section_blocks(&proposal.section_id)?;
                let ranges = changes::pieces(&body);
                // The blocks it changes, by their ids here, with their words for each (`Comment::blocks`, which also
                // names the blocks its quote stands on, in this side's words); else (a proposal of a shared folder's,
                // of one block) the block its quote is.
                let brought: Vec<(String, String)> = serde_json::from_str(&proposal.blocks).unwrap_or_default();
                let said = block_keys(&proposal.quote);
                let mut left: Vec<(usize, String)> = brought.into_iter().filter(|(words, _)| !said.contains(words)).filter_map(|(words, id)| ids.iter().position(|held| *held == id).map(|at| (at, words))).collect();
                if left.is_empty() && let Some(at) = ranges.iter().position(|range| changes::key(&body[range.clone()]) == changes::key(&proposal.quote)) { left.push((at, proposal.suggestion.clone())) }
                if ids.len() == ranges.len() {
                    let manuscript: String = self.db.query_row("SELECT manuscript_id FROM manuscript_sections WHERE id = ?1", [&proposal.section_id], |r| r.get(0))?;
                    for (at, theirs) in left {
                        if changes::key(&body[ranges[at].clone()]) == changes::key(&theirs) { continue }
                        let change = Change { entity: BLOCK.into(), entity_id: ids[at].clone(), op: changes::SET.into(), field: "text".into(), parent: proposal.section_id.clone(), manuscript: manuscript.clone(), before: Some(theirs), after: Some(body[ranges[at].clone()].to_string()), ..Default::default() };
                        self.record(&change)?;
                    }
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

/// Changes of theirs to wait here, signed with their member and name; written once all are known.
struct Proposals {
    manuscript: String,
    names: HashMap<String, String>,
    made: Vec<Comment>,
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
    let mut proposals = Proposals { manuscript: m.id.clone(), names: package.members.iter().map(|member| (member.id.clone(), member.name.clone())).collect(), made: vec![], waiting: HashSet::new() };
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
    // Every block the manuscript has here, and their records of blocks that wait in a proposal, or were left.
    let mut held: HashSet<String> = HashSet::new();
    for (id, ..) in &local { held.extend(ids_of(id)?) }
    let aside: Vec<Change> = {
        let mut stmt = tx.prepare(&format!("SELECT {} FROM changes WHERE manuscript = ?1 AND entity = 'block' AND aside = 1", changes::CHANGE_COLUMNS))?;
        stmt.query_map([&m.id], changes::read_change)?.collect::<rusqlite::Result<_>>()?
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
        let came = held_blocks(&theirs.body, &theirs.blocks);
        if ours.iter().all(|block| changes::key(&block.text).is_empty()) && !came.is_empty() && fresh.iter().any(|c| c.entity == BLOCK && c.parent == *id) {
            // Nothing written here: theirs goes in as it is.
            tx.execute("UPDATE manuscript_sections SET body = ?2 WHERE id = ?1", params![id, theirs.body])?;
            put_blocks(tx, id, &theirs.body, &theirs.blocks)?;
            taken.applied += 1;
            continue;
        }
        // Their proposals that still wait here from an earlier package: one whose blocks this package changes again,
        // by the same member, gives way to the proposal made now, which is measured with its records too (what both
        // had, not what the earlier package brought).
        let mut pending: Vec<&Change> = fresh.clone();
        let mut gone: Vec<&str> = vec![];
        let waiting = waiting_in(tx, id)?;
        loop {
            let before = gone.len();
            for (comment, member, own) in &waiting {
                if gone.contains(&comment.as_str()) || !pending.iter().any(|c| c.entity == BLOCK && c.member == *member && own.contains(&c.entity_id)) { continue }
                gone.push(comment);
                let more: Vec<&Change> = aside.iter().filter(|c| c.member == *member && own.contains(&c.entity_id) && !pending.iter().any(|p| p.device == c.device && p.seq == c.seq)).collect();
                pending.extend(more);
            }
            if gone.len() == before { break }
        }
        pending.sort_by(|a, b| (a.clock, &a.device, a.seq).cmp(&(b.clock, &b.device, b.seq)));
        for comment in gone { tx.execute("DELETE FROM manuscript_comments WHERE id = ?1", [comment])?; }
        text_proposals(&mut proposals, id, body, &ours, &came, &pending, &held);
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

/// A text's blocks by their words.
fn block_keys(text: &str) -> Vec<String> {
    changes::pieces(text).into_iter().map(|range| changes::key(&text[range]).to_string()).filter(|words| !words.is_empty()).collect()
}

/// The blocks a proposal of `merge` changes, brings or takes out (`Comment::blocks`), without those its quote only
/// stands on, which it keeps.
fn own_blocks(quote: &str, suggestion: &str, blocks: &str) -> HashSet<String> {
    let (said, put) = (block_keys(quote), block_keys(suggestion));
    serde_json::from_str::<Vec<(String, String)>>(blocks).unwrap_or_default().into_iter().filter(|(words, _)| !(said.contains(words) && put.contains(words))).map(|(_, id)| id).collect()
}

/// The proposals of a section's text still waiting for the person: each one's id, member, and own blocks.
fn waiting_in(tx: &rusqlite::Transaction, section: &str) -> Result<Vec<(String, String, HashSet<String>)>> {
    let mut stmt = tx.prepare("SELECT id, member, quote, suggestion, blocks FROM manuscript_comments WHERE section_id = ?1 AND origin = ?2 AND state = ?3 AND proposal IN (?4, ?5, ?6, ?7, ?8) ORDER BY created_at, rowid")?;
    let rows = stmt.query_map(params![section, comment::MEMBER, comment::OPEN, EDIT, BOTH, ADD, REMOVE, CHANGED_REMOVED], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?;
    let mut out = vec![];
    for row in rows {
        let (id, member, quote, suggestion, blocks) = row?;
        out.push((id, member, own_blocks(&quote, &suggestion, &blocks)));
    }
    Ok(out)
}

/// What became of a block of this side's in their copy.
#[derive(Clone, Debug, PartialEq)]
enum Fate {
    /// As it was, or nothing of theirs to ask about.
    Kept,
    /// Their words for it; `both` when this side changed it too.
    Changed { words: String, both: bool },
    Removed,
}

/// A step through a section as both copies have it: a block of this side's, or one of theirs not here, where it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    Ours(usize),
    Came(usize),
}

/// Their changes of one section's text as proposals. Read through both copies, the text is cut where a block
/// stands as both had it; between two such, a block they changed is a proposal with what they added before or after
/// it, a run of blocks they removed is one, standing on the kept block beside it, and what they only added is one
/// standing on the kept block before it (or after it, at the start). No two proposals change the same words, and none
/// stands on words another changes: so each can be taken whatever was taken before it, and all of them taken leave
/// the section as theirs. A removal with no kept block beside it goes with the change next to it; one of every block
/// of the section, with nothing of theirs to keep, is a remark.
fn text_proposals(proposals: &mut Proposals, section: &str, body: &str, ours: &[Held], came: &[Held], fresh: &[&Change], held: &HashSet<String>) {
    let records = |block: &str| -> Vec<&Change> { if block.is_empty() { return vec![] } fresh.iter().copied().filter(|c| c.entity == BLOCK && c.entity_id == block && !c.empty()).collect() };
    let here_at = |block: &str| -> Option<usize> { if block.is_empty() { None } else { ours.iter().position(|o| o.id == block) } };
    // What became of each block here.
    let mut fates: Vec<Fate> = vec![];
    for here in ours {
        let list = records(&here.id);
        let fate = match came.iter().find(|b| !here.id.is_empty() && b.id == here.id) {
            Some(there) if changes::key(&there.text) != changes::key(&here.text) => {
                // A change of their words, measured against what both had: a block they only moved, or changed and
                // changed back, is as it was, whatever this side did to it.
                let base = list.iter().find(|c| c.op == changes::SET).and_then(|c| c.before.as_deref()).map(changes::key);
                let wrote = list.iter().any(|c| c.op == changes::SET || c.op == changes::ADD);
                if !wrote || base == Some(changes::key(&there.text)) { Fate::Kept } else { Fate::Changed { words: changes::key(&there.text).to_string(), both: base != Some(changes::key(&here.text)) } }
            }
            Some(_) => Fate::Kept,
            None => {
                let removed: Vec<&Change> = list.into_iter().filter(|c| c.op == changes::REMOVE || c.op == changes::MOVE).collect();
                match removed.last() {
                    None => Fate::Kept,
                    Some(last) => {
                        proposals.waiting.insert(here.id.clone());
                        // Moved into another section of theirs: there it comes as an addition, here it goes as a removal.
                        let unchanged = removed.iter().find(|c| c.op == changes::REMOVE).and_then(|c| c.before.as_deref()).map(changes::key) == Some(changes::key(&here.text));
                        if !unchanged && last.op == changes::REMOVE {
                            proposals.put(&last.member, section, REMOVE_CHANGED, &here.text, "", "");
                            Fate::Kept
                        } else {
                            Fate::Removed
                        }
                    }
                }
            }
        };
        fates.push(fate);
    }
    // Blocks of theirs not here, each after the block here that it follows in their copy (or before the one it
    // comes before; with neither, at the end).
    let mut gaps: Vec<Vec<usize>> = vec![vec![]; ours.len() + 1];
    for (j, block) in came.iter().enumerate() {
        if block.id.is_empty() || here_at(&block.id).is_some() || records(&block.id).is_empty() { continue }
        let before = came[..j].iter().rev().find_map(|b| here_at(&b.id));
        let after = came[j + 1..].iter().find_map(|b| here_at(&b.id));
        gaps[match (before, after) { (Some(at), _) => at + 1, (None, Some(at)) => at, (None, None) => ours.len() }].push(j);
        proposals.waiting.insert(block.id.clone());
    }
    let mut slots: Vec<Slot> = vec![];
    for (g, gap) in gaps.iter().enumerate() {
        if g > 0 { slots.push(Slot::Ours(g - 1)) }
        slots.extend(gap.iter().map(|&j| Slot::Came(j)));
    }
    let kept = |slot: Slot| matches!(slot, Slot::Ours(i) if fates[i] == Fate::Kept);
    let changed = |slot: Slot| matches!(slot, Slot::Ours(i) if matches!(fates[i], Fate::Changed { .. }));
    let ranges = changes::pieces(body);
    let word_start = |i: usize| ranges[i].start + (body[ranges[i].clone()].len() - body[ranges[i].clone()].trim_start().len());
    let word_end = |i: usize| ranges[i].start + body[ranges[i].clone()].trim_end().len();
    let mut s = 0;
    while s < slots.len() {
        if kept(slots[s]) { s += 1; continue }
        // A run of changes, with the kept blocks either side of it.
        let start = s;
        while s < slots.len() && !kept(slots[s]) { s += 1 }
        let ours_of = |slot: Slot| match slot { Slot::Ours(i) => Some(i), Slot::Came(_) => None };
        let left = start.checked_sub(1).and_then(|n| ours_of(slots[n]));
        let right = slots.get(s).and_then(|slot| ours_of(*slot));
        // Cut before each block they changed, and before a removal after one; blocks added before the first block
        // they changed stand on the kept block before them.
        let mut cuts = vec![start];
        let (mut any, mut edit) = (false, false);
        for (n, slot) in slots.iter().enumerate().take(s).skip(start) {
            let Slot::Ours(i) = *slot else { continue };
            let is_edit = matches!(fates[i], Fate::Changed { .. });
            let leading = !any && n > start && left.is_some();
            if (is_edit && (any || leading)) || (!is_edit && edit) { cuts.push(n); edit = false }
            any = true;
            edit |= is_edit;
        }
        cuts.push(s);
        // Each part: its slots, and the kept block it stands on before or after it.
        let mut parts: Vec<(std::ops::Range<usize>, Option<usize>, Option<usize>)> = cuts.windows(2).map(|w| (w[0]..w[1], None, None)).collect();
        let only_removed = |range: &std::ops::Range<usize>| range.clone().all(|n| matches!(slots[n], Slot::Ours(i) if fates[i] == Fate::Removed));
        let only_added = |range: &std::ops::Range<usize>| range.clone().all(|n| matches!(slots[n], Slot::Came(_)));
        let mut k = 0;
        while k < parts.len() {
            let (range, ..) = &parts[k];
            if !only_removed(range) && !only_added(range) { k += 1; continue }
            let last = k + 1 == parts.len();
            if k == 0 && left.is_some() { parts[k].1 = left; k += 1; continue }
            if last && right.is_some() { parts[k].2 = right; k += 1; continue }
            // A removal with no kept block beside it goes with the change before (or after) it.
            if k > 0 { let range = parts.remove(k).0; parts[k - 1].0.end = range.end; continue }
            if parts.len() > 1 { let range = parts.remove(0).0; parts[0].0.start = range.start; continue }
            k += 1;
        }
        for (range, before, after) in parts {
            let blocks: Vec<usize> = before.into_iter().chain(range.clone().filter_map(|n| ours_of(slots[n]))).chain(after).collect();
            let quote = match (blocks.first(), blocks.last()) { (Some(&first), Some(&last)) => &body[word_start(first)..word_end(last)], _ => "" };
            let (mut words, mut brought): (Vec<&str>, Vec<(String, String)>) = (vec![], vec![]);
            words.extend(before.map(|at| changes::key(&ours[at].text)));
            for n in range.clone() {
                match slots[n] {
                    Slot::Came(j) => {
                        words.push(changes::key(&came[j].text));
                        brought.push((changes::key(&came[j].text).to_string(), came[j].id.clone()));
                    }
                    Slot::Ours(i) => {
                        if let Fate::Changed { words: theirs, .. } = &fates[i] {
                            words.push(theirs);
                            brought.push((theirs.clone(), ours[i].id.clone()));
                            proposals.waiting.insert(ours[i].id.clone());
                        }
                    }
                }
            }
            words.extend(after.map(|at| changes::key(&ours[at].text)));
            // The blocks its quote stands on, by their ids here, so it is found on them (`standing`).
            for &i in &blocks {
                if !ours[i].id.is_empty() && !matches!(fates[i], Fate::Changed { .. }) { brought.push((changes::key(&ours[i].text).to_string(), ours[i].id.clone())) }
            }
            // A block of theirs not here that both had, and they changed: this side took it out.
            let taken_out = |j: usize| { let list = records(&came[j].id); !held.contains(&came[j].id) && list.iter().any(|c| c.op == changes::SET) && !list.iter().any(|c| c.op == changes::ADD) };
            let kind = if range.clone().any(|n| matches!(slots[n], Slot::Ours(i) if matches!(fates[i], Fate::Changed { both: true, .. }))) {
                BOTH
            } else if range.clone().any(|n| changed(slots[n])) {
                EDIT
            } else if range.clone().any(|n| matches!(slots[n], Slot::Ours(_))) {
                REMOVE
            } else if range.clone().any(|n| matches!(slots[n], Slot::Came(j) if taken_out(j))) {
                CHANGED_REMOVED
            } else {
                ADD
            };
            // Whose: the latest of their records in it.
            let member = range.clone().filter_map(|n| records(match slots[n] { Slot::Came(j) => &came[j].id, Slot::Ours(i) => &ours[i].id }).last().copied()).max_by(|a, b| (a.clock, &a.device, a.seq).cmp(&(b.clock, &b.device, b.seq))).map(|c| c.member.clone()).unwrap_or_default();
            let at = proposals.put(&member, section, kind, quote, &words.join("\n\n"), "");
            if !brought.is_empty() { proposals.bring(at, brought) }
        }
    }
}

/// The block ids a proposal of `merge` names (`Comment::blocks`): those it brings or changes, and those its quote
/// stands on.
fn named_blocks(comment: &Comment) -> HashSet<String> {
    serde_json::from_str::<Vec<(String, String)>>(&comment.blocks).unwrap_or_default().into_iter().map(|(_, id)| id).collect()
}

/// Where a comment's words stand in `text`, a section whose blocks have the ids `ids` (`Store::section_blocks`;
/// not used unless there is one for each block of `text`). The window marks, orders, shows, takes and takes back
/// comments by this, and the tests take proposals by it. Another member's proposal is about whole blocks: of the
/// places its words stand as whole blocks, the one on the blocks it names (`Comment::blocks`), so a paragraph the
/// section has twice is told apart; else the first; else as `comment::locate` finds words. One that proposes
/// words standing on none goes at the end of the text.
pub fn standing(text: &str, comment: &Comment, ids: &[String]) -> Option<std::ops::Range<usize>> {
    let quote = comment.quote.trim();
    if comment.origin != comment::MEMBER { return comment::locate(text, quote, None) }
    if quote.is_empty() {
        let end = text.trim_end().len();
        return comment.proposes().then_some(end..end);
    }
    let pieces = changes::pieces(text);
    let start_of = |n: usize| pieces[n].start + (text[pieces[n].clone()].len() - text[pieces[n].clone()].trim_start().len());
    let end_of = |n: usize| pieces[n].start + text[pieces[n].clone()].trim_end().len();
    let ends: HashMap<usize, usize> = (0..pieces.len()).map(|n| (end_of(n), n)).collect();
    // Each place its words stand as whole blocks: from the n-th block to the m-th.
    let places: Vec<(usize, usize)> = (0..pieces.len()).filter_map(|n| { let at = start_of(n); text[at..].starts_with(quote).then(|| ends.get(&(at + quote.len())).copied()).flatten().map(|m| (n, m)) }).collect();
    let aligned = ids.len() == pieces.len();
    let named = if aligned { named_blocks(comment) } else { HashSet::new() };
    let on_named = |(n, m): (usize, usize)| if aligned { (n..=m).filter(|k| named.contains(&ids[*k])).count() } else { 0 };
    let best = places.iter().copied().max_by_key(|place| (on_named(*place), std::cmp::Reverse(place.0)));
    match best {
        Some((n, m)) => Some(start_of(n)..end_of(m)),
        None => comment::locate(text, quote, None),
    }
}

/// Where taking a proposal changes `text` (with the ids of its blocks, as `standing` takes them), and the words put
/// there: its quote replaced by its suggestion; one of another member's that stands on no words goes at the end.
pub fn taking(text: &str, proposal: &Comment, ids: &[String]) -> Option<(std::ops::Range<usize>, String)> {
    if !proposal.proposes() { return None }
    let range = standing(text, proposal, ids)?;
    if proposal.origin == comment::MEMBER && proposal.quote.trim().is_empty() {
        return Some((range.start..text.len(), format!("{}{}", if range.start == 0 { "" } else { "\n\n" }, proposal.suggestion)));
    }
    Some((range, proposal.suggestion.clone()))
}

/// Where taking a proposal back changes `text`, and the words put back: the words it put in replaced by those it
/// replaced; words put in on no words go with the space before them.
pub fn taking_back(text: &str, taken: &Comment, ids: &[String]) -> Option<(std::ops::Range<usize>, String)> {
    if taken.state != comment::APPLIED { return None }
    let mut range = standing(text, taken, ids)?;
    if taken.replaced.trim().is_empty() { range.start = text[..range.start].trim_end().len() }
    Some((range, taken.replaced.clone()))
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

    /// A section's block ids as its text now stands, as the window has them for `standing`.
    fn ids_of(store: &Store, section: &str) -> Vec<String> {
        store.settle_changes().unwrap();
        store.section_blocks(section).unwrap()
    }

    /// Take a proposal as the window does (`taking`, which the window's 采纳修改 goes through too): where it is not
    /// found, it cannot be taken. Credited to its member.
    fn take(store: &mut Store, comment: &Comment) {
        assert!(try_take(store, comment), "cannot be taken: {comment:#?}\nin {:?}", body(store, &comment.section_id));
    }

    fn try_take(store: &mut Store, comment: &Comment) -> bool {
        let text = body(store, &comment.section_id);
        let Some((range, words)) = taking(&text, comment, &ids_of(store, &comment.section_id)) else { return false };
        let mut now = text.clone();
        now.replace_range(range, &words);
        store.credit_proposal(comment).unwrap();
        store.save_section_body(&comment.section_id, &now).unwrap();
        store.save_comment(&comment.taken()).unwrap();
        true
    }

    /// Take a proposal back as the window does: the comment waits again, then the words it replaced are put back.
    fn take_back(store: &mut Store, taken: &Comment) {
        let text = body(store, &taken.section_id);
        let (range, words) = taking_back(&text, taken, &ids_of(store, &taken.section_id)).unwrap_or_else(|| panic!("cannot be taken back: {taken:#?}\nin {text:?}"));
        let mut now = text.clone();
        now.replace_range(range, &words);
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

    fn proposals_of(store: &Store, manuscript: &str) -> Vec<Comment> {
        store.comments(manuscript).unwrap().into_iter().filter(|c| c.origin == comment::MEMBER).collect()
    }

    /// A section's blocks by their words, as `changes::key` compares them.
    fn keys(text: &str) -> Vec<String> {
        changes::pieces(text).into_iter().map(|range| changes::key(&text[range]).to_string()).filter(|words| !words.is_empty()).collect()
    }

    /// Every order of `n` things.
    fn orders(n: usize) -> Vec<Vec<usize>> {
        if n == 0 { return vec![vec![]] }
        let mut all = vec![];
        for rest in orders(n - 1) {
            for at in 0..=rest.len() {
                let mut one = rest.clone();
                one.insert(at, n - 1);
                all.push(one);
            }
        }
        all
    }

    /// Ann sends a section of `base` to Ben and writes it as `hers` meanwhile; Ben writes it as `his` and sends it
    /// back. Ann, having taken it in: (Ann, manuscript, section).
    fn sent_back(base: &[&str], hers: &[&str], his: &[&str]) -> (Store, String, String) {
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let mut ben = Store::open(&folder("ben")).unwrap();
        person(&mut ben, "U-ben", "Ben");
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.save_section_body(&intro, &base.join("\n\n")).unwrap();
        let out = folder("out").join("roots.wispms");
        ann.export_manuscript_package(&manuscript.id, &out, false).unwrap();
        ben.take_manuscript_package(&out).unwrap();
        ben.save_section_body(&intro, &his.join("\n\n")).unwrap();
        let back = folder("back").join("roots.wispms");
        ben.export_manuscript_package(&manuscript.id, &back, false).unwrap();
        if hers != base { ann.save_section_body(&intro, &hers.join("\n\n")).unwrap() }
        ann.take_manuscript_package(&back).unwrap();
        (ann, manuscript.id, intro)
    }

    #[test]
    fn proposals_side_by_side_are_taken_in_any_order() {
        let base = ["Roots sense water in dry soil.", "Drought changes how roots branch.", "Hormones carry the signal upward.", "Leaves close their pores at noon.", "The question remains open."];
        let [a, b, c, d, e] = base;
        // Ben's words for a paragraph, Ann's, and paragraphs nobody had.
        let (a2, b2, c2, d2) = ("Roots sense water in dry soil, says Ben.", "Drought changes how roots branch, says Ben.", "Hormones carry the signal upward, says Ben.", "Leaves close their pores at noon, says Ben.");
        let (b_ann, d_ann) = ("Drought changes how roots branch, Ann thinks.", "Leaves close their pores at noon, Ann found.");
        let (x, y) = ("Xylem vessels narrow under stress.", "Yield falls when it lasts long.");
        let mine = base.to_vec();
        // What, Ann's text when it came back, Ben's, and the text once every proposal is taken.
        let cases: Vec<(&str, Vec<&str>, Vec<&str>, Vec<&str>)> = vec![
            ("a change, then two removals", mine.clone(), vec![a, b2, e], vec![a, b2, e]),
            ("a change and the removal after it", mine.clone(), vec![a, b2, d, e], vec![a, b2, d, e]),
            ("two removals in a row", mine.clone(), vec![a, d, e], vec![a, d, e]),
            ("the first removed, the second changed", mine.clone(), vec![b2, c, d, e], vec![b2, c, d, e]),
            ("the fourth changed, the last removed", mine.clone(), vec![a, b, c, d2], vec![a, b, c, d2]),
            ("the last two removed", mine.clone(), vec![a, b, c], vec![a, b, c]),
            ("the first replaced by two", mine.clone(), vec![x, y, b, c, d, e], vec![x, y, b, c, d, e]),
            ("one replaced by two", mine.clone(), vec![a, x, y, c, d, e], vec![a, x, y, c, d, e]),
            ("the last replaced by two", mine.clone(), vec![a, b, c, d, x, y], vec![a, b, c, d, x, y]),
            ("an addition at the start", mine.clone(), vec![x, a, b, c, d, e], vec![x, a, b, c, d, e]),
            ("removals with a kept paragraph between", mine.clone(), vec![a, c, e], vec![a, c, e]),
            ("a change, a removal, a change", mine.clone(), vec![a2, c2, d, e], vec![a2, c2, d, e]),
            ("all but the last removed", mine.clone(), vec![e], vec![e]),
            ("all but the first removed", mine.clone(), vec![a], vec![a]),
            ("an addition before a change", mine.clone(), vec![a, x, b2, c, d, e], vec![a, x, b2, c, d, e]),
            ("a change with an addition after it, then a removal", mine.clone(), vec![a, b2, x, d, e], vec![a, b2, x, d, e]),
            ("removed, kept, removed", mine.clone(), vec![b, d, e], vec![b, d, e]),
            ("additions after two kept paragraphs", mine.clone(), vec![a, x, b, y, c, d, e], vec![a, x, b, y, c, d, e]),
            ("the first removed, an addition after the second", mine.clone(), vec![b, x, c, d, e], vec![b, x, c, d, e]),
            ("an addition at the start, the second removed", mine.clone(), vec![x, a, c, d, e], vec![x, a, c, d, e]),
            ("everything replaced", mine.clone(), vec![x, y], vec![x, y]),
            ("Ann changed another paragraph", vec![a, b, c, d_ann, e], vec![a, b2, d, e], vec![a, b2, d_ann, e]),
            ("Ann removed one Ben kept", vec![a, b, d, e], vec![a, b2, c, d, e], vec![a, b2, d, e]),
            ("both changed one, Ben removed the next", vec![a, b_ann, c, d, e], vec![a, b2, d, e], vec![a, b2, d, e]),
            ("Ann removed one Ben changed", vec![a, c, d, e], vec![a, b2, c, d, e], vec![a, b2, c, d, e]),
            ("Ann changed one Ben removed with the next", vec![a, b_ann, c, d, e], vec![a, d, e], vec![a, b_ann, d, e]),
            ("Ann added one where Ben removed the next", vec![a, b, y, c, d, e], vec![a, b, d, e], vec![a, b, y, d, e]),
            // A move is not taken in: what Ben added after the paragraph he moved comes after it where it stands here.
            ("Ben moved the last first and added after it", mine.clone(), vec![e, x, a, b, c, d], vec![a, b, c, d, e, x]),
        ];
        for (what, hers, his, expected) in cases { taken_in_every_order(what, &base, &hers, &his, &expected) }
    }

    /// Ann's proposals once Ben sent `his` back: each can be taken in every order, all taken give `expected`, and
    /// taken back (the last first) leave Ann's text as it was.
    fn taken_in_every_order(what: &str, base: &[&str], hers: &[&str], his: &[&str], expected: &[&str]) {
        let (mut ann, id, intro) = sent_back(base, hers, his);
        let original = body(&ann, &intro);
        let proposing = |ann: &Store| proposals_of(ann, &id).into_iter().filter(Comment::proposes).collect::<Vec<_>>();
        let first = proposing(&ann);
        assert!(!first.is_empty() && first.iter().all(|c| !c.quote.is_empty()), "{what}: {:#?}", proposals_of(&ann, &id));
        for order in orders(first.len()) {
            assert_eq!(proposing(&ann), first, "{what}: each waits again as it came");
            for &n in &order { assert!(try_take(&mut ann, &first[n]), "{what}, taken in the order {order:?}: {:#?}\nin {:?}", first[n], body(&ann, &intro)) }
            assert_eq!(keys(&body(&ann, &intro)), expected, "{what}, taken in the order {order:?}: {first:#?}");
            // Taken back, the last first: Ann's text as it was.
            let taken = proposals_of(&ann, &id);
            for &n in order.iter().rev() { take_back(&mut ann, taken.iter().find(|c| c.id == first[n].id).unwrap()) }
            assert_eq!(body(&ann, &intro), original, "{what}, taken back from the order {order:?}");
        }
    }

    #[test]
    fn a_paragraph_the_section_has_twice_is_told_apart() {
        let base = ["Same words.", "Alpha one.", "Same words.", "Omega last."];
        let [k, a, _, o] = base;
        let (k2, a2, x, y) = ("Same words, edited by Ben.", "Alpha one, says Ben.", "Xylem vessels narrow under stress.", "Yield falls when it lasts long.");
        let mine = base.to_vec();
        let cases: Vec<(&str, Vec<&str>, Vec<&str>, Vec<&str>)> = vec![
            ("an addition after the second", mine.clone(), vec![k, a, k, x, o], vec![k, a, k, x, o]),
            ("an addition after the first", mine.clone(), vec![k, x, a, k, o], vec![k, x, a, k, o]),
            ("the second changed", mine.clone(), vec![k, a, k2, o], vec![k, a, k2, o]),
            ("the first changed", mine.clone(), vec![k2, a, k, o], vec![k2, a, k, o]),
            ("the second removed", mine.clone(), vec![k, a, o], vec![k, a, o]),
            ("the first removed, the second changed", mine.clone(), vec![a, k2, o], vec![a, k2, o]),
            ("an addition after the first, the second changed", mine.clone(), vec![k, x, a, k2, o], vec![k, x, a, k2, o]),
            ("the one between changed, additions after both", mine.clone(), vec![k, x, a2, k, y, o], vec![k, x, a2, k, y, o]),
            ("the last removed, one added at the end", mine.clone(), vec![k, a, k, x], vec![k, a, k, x]),
            ("a third one added", mine.clone(), vec![k, a, k, o, k], vec![k, a, k, o, k]),
        ];
        for (what, hers, his, expected) in cases { taken_in_every_order(what, &base, &hers, &his, &expected) }
        // At the end of the section: the second of two, then what Ben added after it.
        let base = ["Same words.", "Alpha one.", "Same words."];
        taken_in_every_order("an addition after the last, which the first is too", &base, &base, &["Same words.", "Alpha one.", "Same words.", "Added after."], &["Same words.", "Alpha one.", "Same words.", "Added after."]);
    }

    #[test]
    fn a_change_and_the_removals_beside_it_all_come_in() {
        let sent = ["First stays.", "Second will be edited by Ben.", "Third will be removed by Ben.", "Fourth will be removed too.", "Fifth stays."];
        let (mut ann, id, intro) = sent_back(&sent, &sent, &["First stays.", "Second was edited by Ben indeed.", "Fifth stays."]);
        let list = proposals_of(&ann, &id);
        assert_eq!(list.iter().map(|c| (c.proposal.as_str(), c.quote.as_str(), c.suggestion.as_str())).collect::<Vec<_>>(), vec![
            (EDIT, "Second will be edited by Ben.", "Second was edited by Ben indeed."),
            (REMOVE, "Third will be removed by Ben.\n\nFourth will be removed too.\n\nFifth stays.", "Fifth stays."),
        ]);
        for proposal in &list { take(&mut ann, proposal) }
        assert_eq!(body(&ann, &intro), "First stays.\n\nSecond was edited by Ben indeed.\n\nFifth stays.");
        // Each is Ben's: the paragraph he changed is signed his.
        assert_eq!(ann.block_signs(&intro).unwrap().iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann", "U-ben", "U-ann"]);
    }

    #[test]
    fn a_change_with_a_removal_left_as_it_was_is_asked_of_the_other_in_turn() {
        // Ben changes the first paragraph, removes the second and changes the third: the removal has no kept
        // paragraph beside it, so it goes with the first change.
        let sent = ["Roots sense water in dry soil.", "Drought changes how roots branch.", "Hormones carry the signal upward.", "The question remains open."];
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let mut ben = Store::open(&folder("ben")).unwrap();
        person(&mut ben, "U-ben", "Ben");
        let m = ann.create_manuscript("Roots", "en").unwrap();
        let intro = m.sections[0].id.clone();
        ann.save_section_body(&intro, &sent.join("\n\n")).unwrap();
        let out = folder("out").join("roots.wispms");
        ann.export_manuscript_package(&m.id, &out, false).unwrap();
        ben.take_manuscript_package(&out).unwrap();
        ben.save_section_body(&intro, "Roots sense water in dry soil, says Ben.\n\nHormones carry the signal upward, says Ben.\n\nThe question remains open.").unwrap();
        let back = folder("back").join("roots.wispms");
        ben.export_manuscript_package(&m.id, &back, false).unwrap();
        ann.take_manuscript_package(&back).unwrap();
        let list = proposals_of(&ann, &m.id);
        assert_eq!(list.iter().map(|c| (c.proposal.as_str(), c.quote.as_str())).collect::<Vec<_>>(), vec![(EDIT, "Roots sense water in dry soil.\n\nDrought changes how roots branch."), (EDIT, "Hormones carry the signal upward.")]);
        // Ann leaves the first as it was: Ben is asked about her words for the paragraph he changed.
        ann.keep_mine(&list[0]).unwrap();
        let again = folder("again").join("roots.wispms");
        ann.export_manuscript_package(&m.id, &again, false).unwrap();
        let taken = ben.take_manuscript_package(&again).unwrap();
        assert_eq!(taken.proposals, 1, "{:#?}", proposals_of(&ben, &m.id));
        let hers = &proposals_of(&ben, &m.id)[0];
        assert_eq!((hers.member.as_str(), hers.proposal.as_str(), hers.quote.as_str(), hers.suggestion.as_str()), ("U-ann", EDIT, "Roots sense water in dry soil, says Ben.", "Roots sense water in dry soil."));
    }

    #[test]
    fn a_section_written_anew_comes_as_one_proposal_standing_on_words() {
        // Ben replaces the two paragraphs of the methods by three new ones: nothing of his stands where Ann's do.
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let mut ben = Store::open(&folder("ben")).unwrap();
        person(&mut ben, "U-ben", "Ben");
        let m = ann.create_manuscript("Roots", "en").unwrap();
        let (intro, methods) = (m.sections[0].id.clone(), m.sections[1].id.clone());
        ann.save_section_body(&intro, "Only paragraph of the introduction.").unwrap();
        ann.save_section_body(&methods, "Old method one.\n\nOld method two.").unwrap();
        let file = folder("anew").join("a.wispms");
        ann.export_manuscript_package(&m.id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        let his = "Ben's new method A, nothing like before at all.\n\nBen's new method B, also wholly different.\n\nBen's new method C.";
        ben.save_section_body(&methods, his).unwrap();
        let back = folder("anew").join("b.wispms");
        ben.export_manuscript_package(&m.id, &back, false).unwrap();
        ann.take_manuscript_package(&back).unwrap();
        let list = proposals_of(&ann, &m.id);
        assert!(!list.is_empty() && list.iter().all(|c| c.proposes() && !c.quote.is_empty() && taking(&body(&ann, &methods), c, &ids_of(&ann, &methods)).is_some()), "{list:#?}");
        for proposal in &list { take(&mut ann, proposal) }
        assert_eq!(body(&ann, &methods), his);
        assert_eq!(body(&ann, &intro), "Only paragraph of the introduction.");
    }

    #[test]
    fn a_block_they_only_moved_is_not_their_change() {
        // Ben only puts the last paragraph first; Ann rewrote that paragraph meanwhile.
        let (ann, id, intro) = sent_back(&["Alpha paragraph one.", "Beta paragraph two.", "Gamma paragraph three."], &["Alpha paragraph one.", "Beta paragraph two.", "Gamma paragraph three, rewritten by Ann."], &["Gamma paragraph three.", "Alpha paragraph one.", "Beta paragraph two."]);
        assert!(proposals_of(&ann, &id).is_empty(), "{:#?}", proposals_of(&ann, &id));
        assert_eq!(body(&ann, &intro), "Alpha paragraph one.\n\nBeta paragraph two.\n\nGamma paragraph three, rewritten by Ann.");
        // Nor is one he changed and changed back, sent to someone in between.
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, Ben thought.\n\nThe question is open.").unwrap();
        ben.export_manuscript_package(&id, &folder("between").join("roots.wispms"), false).unwrap();
        ben.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching.\n\nThe question is open.").unwrap();
        let back = folder("back").join("roots.wispms");
        ben.export_manuscript_package(&id, &back, false).unwrap();
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, Ann wrote.\n\nThe question is open.").unwrap();
        let taken = ann.take_manuscript_package(&back).unwrap();
        assert_eq!((taken.proposals, taken.both), (0, 0), "{:#?}", proposals_of(&ann, &id));
        assert!(body(&ann, &intro).contains("Ann wrote"));
    }

    #[test]
    fn a_proposal_with_no_words_to_stand_on_goes_at_the_end() {
        let (mut ann, _, id, intro, _) = two();
        let proposal = Comment { id: "C-end".into(), manuscript_id: id.clone(), section_id: intro.clone(), origin: comment::MEMBER.into(), suggestion: "Ben's closing paragraph.".into(), state: comment::OPEN.into(), created_at: now_iso(), member: "U-ben".into(), author: "Ben".into(), proposal: ADD.into(), ..Default::default() };
        // As the window places it: after the last paragraph, and taken back, gone with the space before it.
        let text = "One.\n\nTwo.\n";
        let (range, words) = taking(text, &proposal, &[]).unwrap();
        let mut now = text.to_string();
        now.replace_range(range, &words);
        assert_eq!(now, "One.\n\nTwo.\n\nBen's closing paragraph.");
        let (range, words) = taking_back(&now, &proposal.taken(), &[]).unwrap();
        now.replace_range(range, &words);
        assert_eq!(now, "One.\n\nTwo.");
        assert_eq!(taking("", &proposal, &[]), Some((0..0, "Ben's closing paragraph.".to_string())));
        // A remark proposes nothing to take; another's comment is found as `comment::locate` finds it.
        assert_eq!(taking(text, &Comment { suggestion: String::new(), ..proposal.clone() }, &[]), None);
        assert_eq!(taking("Roots grow.", &Comment { origin: comment::ASSISTANT.into(), quote: "grow".into(), suggestion: "grow deep".into(), ..proposal.clone() }, &[]), Some((6..10, "grow deep".to_string())));
        // In the library: taken as the window takes it, the paragraph is Ben's.
        comment::insert_comment(&ann.db, &proposal).unwrap();
        take(&mut ann, &proposal);
        assert_eq!(body(&ann, &intro), "Roots sense water [@Zhang2021].\n\nDrought changes branching.\n\nThe question is open.\n\nBen's closing paragraph.");
        assert_eq!(ann.block_signs(&intro).unwrap().last().unwrap().member, "U-ben");
    }

    #[test]
    fn a_proposal_is_found_where_its_words_stand_whole() {
        // The paragraph a proposal stands on is also the end of another: it is the paragraph that is changed.
        let proposal = Comment { origin: comment::MEMBER.into(), quote: "It is open.".into(), suggestion: "It is open.\n\nBen adds this.".into(), state: comment::OPEN.into(), ..Default::default() };
        let text = "Some say It is open.\n\nIt is open.";
        let (range, _) = taking(text, &proposal, &[]).unwrap();
        assert_eq!(range, 22..33);
    }

    #[test]
    fn what_a_package_holds_is_sealed_before_it_is_written() {
        let (ann, _, id, intro, _) = two();
        let held = |store: &Store| -> Vec<Change> {
            let mut stmt = store.db.prepare(&format!("SELECT {} FROM changes WHERE manuscript = ?1 ORDER BY device, seq", changes::CHANGE_COLUMNS)).unwrap();
            stmt.query_map([&id], changes::read_change).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        // A package that cannot be written: what it would have held is sealed all the same.
        let nowhere = folder("nowhere").join("gone").join("roots.wispms");
        assert!(ann.export_manuscript_package(&id, &nowhere, false).is_err());
        let unsealed: i64 = ann.db.query_row("SELECT count(*) FROM changes WHERE manuscript = ?1 AND sealed = 0", [&id], |r| r.get(0)).unwrap();
        assert_eq!(unsealed, 0);
        // So words typed right after, on the window's own connection, are a record of their own: what was read stays.
        let read = held(&ann);
        let mut window = Store::open(ann.root()).unwrap();
        person(&mut window, "U-ann", "Ann");
        window.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching.\n\nThe question is open, still.").unwrap();
        window.settle_changes().unwrap();
        let now = held(&ann);
        assert_eq!(now[..read.len()], read[..]);
        assert!(now.len() > read.len());
    }

    /// A package as another build, or someone, might write it: these entries in this order.
    fn handmade(entries: &[(&str, Vec<u8>)]) -> std::path::PathBuf {
        let path = folder("handmade").join("sent.wispms");
        let mut tar = TarWriter { out: GzEncoder::new(std::fs::File::create(&path).unwrap(), Compression::fast()) };
        for (name, bytes) in entries { tar.add_bytes(name, bytes).unwrap() }
        tar.finish().unwrap().finish().unwrap();
        path
    }

    fn manifest_of(manuscript: &str) -> Vec<u8> {
        serde_json::to_vec(&Manifest { format: FORMAT, app_version: "0.23.0".into(), manuscript: manuscript.into(), title: "Sent".into(), ..Default::default() }).unwrap()
    }

    #[test]
    fn a_package_brings_only_the_files_inside_it() {
        assert!(package_file(&format!("files/{}.pdf", "a".repeat(64))));
        for wrong in ["files/../x.pdf", "/etc/x.pdf", &format!("files/{}.pdf", "A".repeat(64)), &format!("files/{}.txt", "a".repeat(64)), &format!("files/x/{}.pdf", "a".repeat(64)), "files/abc.pdf"] { assert!(!package_file(wrong), "{wrong}") }
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        // A file of the person's outside the package, one beside the library, and one the package does hold.
        let private = folder("private").join("private-notes.pdf");
        std::fs::write(&private, b"%PDF-1.4 never in the package").unwrap();
        std::fs::write(ann.root().join("escape.pdf"), b"%PDF-1.4 beside the library").unwrap();
        let inside = b"%PDF-1.4 the full text it brings".to_vec();
        let sha: String = { use sha2::{Digest, Sha256}; Sha256::digest(&inside).iter().map(|b| format!("{b:02x}")).collect() };
        let named = format!("files/{sha}.pdf");
        let paper = |id: &str, key: &str, title: &str, files: Vec<String>| CitedPaper { key: key.into(), paper: Paper { id: id.into(), title: title.into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() }, files };
        let package = Package {
            manuscript: ManuscriptState { id: "M-sent".into(), title: "Sent".into(), language: "en".into(), sections: vec![SectionState { id: "S-sent".into(), name: "Introduction".into(), kind: "introduction".into(), level: 1, body: "Text [@Zhang2021] [@Li2022].".into(), ..Default::default() }], ..Default::default() },
            papers: vec![paper("P-a", "Zhang2021", "Outside", vec![private.display().to_string(), "files/../escape.pdf".into()]), paper("P-b", "Li2022", "Inside", vec![named.clone()])],
            ..Default::default()
        };
        // The file it holds once before its package.json, and once after: only the second is read.
        let path = handmade(&[(MANIFEST, manifest_of("M-sent")), (&named, b"%PDF-1.4 before the package".to_vec()), (PACKAGE, serde_json::to_vec(&package).unwrap()), (&named, inside.clone())]);
        let taken = ann.take_manuscript_package(&path).unwrap();
        assert_eq!((taken.papers_added, taken.files), (2, 1));
        let files = ann.list_files().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(std::fs::read(ann.root().join(&files[0].local_path)).unwrap(), inside);
    }

    #[test]
    fn a_package_too_large_to_be_one_is_refused() {
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        // A package.json said to be larger than any package's: refused before it is read.
        let path = folder("large").join("sent.wispms");
        let mut tar = TarWriter { out: GzEncoder::new(std::fs::File::create(&path).unwrap(), Compression::fast()) };
        tar.add_bytes(MANIFEST, &manifest_of("M-sent")).unwrap();
        let mut block = [0u8; 512];
        block[..PACKAGE.len()].copy_from_slice(PACKAGE.as_bytes());
        block[124..135].copy_from_slice(format!("{:011o}", MOST_PACKAGE + 1).as_bytes());
        block[156] = b'0';
        block[257..263].copy_from_slice(b"ustar\0");
        block[148..156].fill(b' ');
        let sum: u64 = block.iter().map(|&b| u64::from(b)).sum();
        block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        tar.out.write_all(&block).unwrap();
        tar.out.write_all(&[b'{'; 4096]).unwrap();
        tar.out.finish().unwrap();
        assert_eq!(ann.take_manuscript_package(&path).unwrap_err().to_string(), NOT_PACKAGE);
    }

    #[test]
    fn a_package_refused_changes_nothing_in_the_library() {
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        ben.remove_manuscript(&id).unwrap();
        // Ann cites another paper and sends it again: Ben's library takes in nothing of it, the paper neither.
        let other = ann.add_paper(paper("Leaves and light", "10.1000/leaves.2022")).unwrap();
        ann.keep_cite_key(&other.id, "Li2022").unwrap();
        ann.save_section_body(&intro, "Roots sense water [@Zhang2021] [@Li2022].\n\nDrought changes branching.\n\nThe question is open.").unwrap();
        let again = folder("again").join("roots.wispms");
        ann.export_manuscript_package(&id, &again, false).unwrap();
        let papers = ben.list_papers().unwrap().len();
        let keys = ben.cite_keys().unwrap();
        assert!(ben.take_manuscript_package(&again).unwrap_err().to_string().contains("已经移除"));
        assert_eq!(ben.list_papers().unwrap().len(), papers);
        assert_eq!(ben.cite_keys().unwrap(), keys);
    }

    #[test]
    fn a_second_package_takes_the_place_of_what_the_first_still_proposes() {
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let mut ben = Store::open(&folder("ben")).unwrap();
        person(&mut ben, "U-ben", "Ben");
        let m = ann.create_manuscript("Roots", "en").unwrap();
        let intro = m.sections[0].id.clone();
        ann.save_section_body(&intro, "Alpha one.\n\nBeta two.\n\nGamma three.").unwrap();
        let out = folder("out").join("r.wispms");
        ann.export_manuscript_package(&m.id, &out, false).unwrap();
        ben.take_manuscript_package(&out).unwrap();
        // Ben sends twice, changing the same paragraph again in between; Ann takes both in before taking any.
        ben.save_section_body(&intro, "Alpha one.\n\nBeta two, Ben.\n\nGamma three.\n\nDelta added.").unwrap();
        let first = folder("first").join("r.wispms");
        ben.export_manuscript_package(&m.id, &first, false).unwrap();
        ben.save_section_body(&intro, "Alpha one.\n\nBeta two, Ben again.\n\nGamma three.\n\nDelta added.").unwrap();
        let second = folder("second").join("r.wispms");
        ben.export_manuscript_package(&m.id, &second, false).unwrap();
        ann.take_manuscript_package(&first).unwrap();
        let taken = ann.take_manuscript_package(&second).unwrap();
        // One proposal for the paragraph, Ben's latest, measured against what both had: Ann never changed it.
        assert_eq!(taken.both, 0);
        let list = proposals_of(&ann, &m.id);
        assert_eq!(list.iter().map(|c| (c.proposal.as_str(), c.quote.as_str(), c.suggestion.as_str())).collect::<Vec<_>>(), vec![
            (ADD, "Gamma three.", "Gamma three.\n\nDelta added."),
            (EDIT, "Beta two.", "Beta two, Ben again."),
        ]);
        for proposal in &list { take(&mut ann, proposal) }
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        assert_eq!(ann.block_signs(&intro).unwrap().iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["U-ann", "U-ben", "U-ann", "U-ben"]);
        // Left as it was, Ben is asked about Ann's words in turn, as for one package.
        let (mut ann, mut ben, id, intro, file) = two();
        ann.export_manuscript_package(&id, &file, false).unwrap();
        ben.take_manuscript_package(&file).unwrap();
        for (n, words) in ["Drought changes branching, Ben.", "Drought changes branching, Ben again."].into_iter().enumerate() {
            ben.save_section_body(&intro, &format!("Roots sense water [@Zhang2021].\n\n{words}\n\nThe question is open.")).unwrap();
            let sent = folder(&format!("sent{n}")).join("roots.wispms");
            ben.export_manuscript_package(&id, &sent, false).unwrap();
            ann.take_manuscript_package(&sent).unwrap();
        }
        let list = proposals_of(&ann, &id);
        assert_eq!(list.len(), 1, "{list:#?}");
        ann.keep_mine(&list[0]).unwrap();
        let back = folder("back").join("roots.wispms");
        ann.export_manuscript_package(&id, &back, false).unwrap();
        ben.take_manuscript_package(&back).unwrap();
        let hers = proposals_of(&ben, &id);
        assert_eq!(hers.iter().map(|c| (c.proposal.as_str(), c.suggestion.as_str())).collect::<Vec<_>>(), vec![(EDIT, "Drought changes branching.")]);
    }

    #[test]
    fn a_paragraph_they_changed_and_this_side_removed_says_so() {
        let base = ["Roots sense water in dry soil.", "Drought changes how roots branch.", "The question remains open."];
        let (ann, id, _) = sent_back(&base, &[base[0], base[2]], &[base[0], "Drought changes how roots branch, says Ben.", base[2]]);
        let list = proposals_of(&ann, &id);
        assert_eq!(list.iter().map(|c| c.proposal.as_str()).collect::<Vec<_>>(), vec![CHANGED_REMOVED]);
        // One they added is an addition.
        let (ann, id, _) = sent_back(&base, &base, &[base[0], "Ben's new paragraph.", base[1], base[2]]);
        assert_eq!(proposals_of(&ann, &id).iter().map(|c| c.proposal.as_str()).collect::<Vec<_>>(), vec![ADD]);
    }

    #[test]
    fn a_section_emptied_there_is_a_remark_here() {
        let base = ["Roots sense water in dry soil.", "Drought changes how roots branch."];
        let (ann, id, intro) = sent_back(&base, &base, &[]);
        let list = proposals_of(&ann, &id);
        assert_eq!(list.iter().map(|c| (c.proposal.as_str(), c.proposes())).collect::<Vec<_>>(), vec![(REMOVE, false)]);
        assert_eq!(body(&ann, &intro), base.join("\n\n"));
    }

    #[test]
    fn words_typed_and_not_yet_settled_go_with_their_records() {
        let (ann, _, id, intro, file) = two();
        // The window's connection writes; nothing has settled it when the package is written.
        let mut window = Store::open(ann.root()).unwrap();
        person(&mut window, "U-ann", "Ann");
        window.save_section_body(&intro, "Roots sense water [@Zhang2021].\n\nDrought changes branching, typed just now.\n\nThe question is open.").unwrap();
        let queued: i64 = ann.db.query_row("SELECT count(*) FROM change_queue", [], |r| r.get(0)).unwrap();
        assert!(queued > 0);
        ann.export_manuscript_package(&id, &file, false).unwrap();
        let mut tar = archive::open(&file).unwrap();
        read_manifest(&mut tar).unwrap();
        let (name, _) = tar.next().unwrap().unwrap();
        assert_eq!(name, PACKAGE);
        let mut bytes = vec![];
        tar.read_into(&mut bytes).unwrap();
        let package: Package = serde_json::from_slice(&bytes).unwrap();
        assert!(package.manuscript.sections[0].body.contains("typed just now"));
        assert!(package.changes.iter().any(|c| c.after.as_deref().is_some_and(|after| after.contains("typed just now"))));
        let unsealed: i64 = ann.db.query_row("SELECT count(*) FROM changes WHERE manuscript = ?1 AND sealed = 0", [&id], |r| r.get(0)).unwrap();
        assert_eq!(unsealed, 0);
    }

    #[test]
    fn a_file_said_to_be_endless_is_refused() {
        let mut ann = Store::open(&folder("ann")).unwrap();
        person(&mut ann, "U-ann", "Ann");
        let (one, two) = (format!("files/{}.pdf", "a".repeat(64)), format!("files/{}.pdf", "b".repeat(64)));
        let package = Package { manuscript: ManuscriptState { id: "M-x".into(), title: "x".into(), language: "en".into(), ..Default::default() }, papers: vec![CitedPaper { key: "Zhang2021".into(), paper: Paper { id: "P-a".into(), title: "T".into(), ..Default::default() }, files: vec![one.clone(), two.clone()] }], ..Default::default() };
        let path = folder("endless").join("x.wispms");
        let mut tar = TarWriter { out: GzEncoder::new(std::fs::File::create(&path).unwrap(), Compression::fast()) };
        tar.add_bytes(MANIFEST, &manifest_of("M-x")).unwrap();
        tar.add_bytes(PACKAGE, &serde_json::to_vec(&package).unwrap()).unwrap();
        tar.add_bytes(&one, &[1u8; 1024]).unwrap();
        // A PAX header that says the next file is all but the largest size there is, so that the sum would wrap.
        let record = { let rest = format!(" size={}\n", u64::MAX - 100); let mut length = rest.len(); loop { let total = rest.len() + length.to_string().len(); if total == length { break format!("{length}{rest}") } length = total } };
        let header = |name: &str, size: u64, kind: u8| { let mut block = [0u8; 512]; block[..name.len()].copy_from_slice(name.as_bytes()); block[124..135].copy_from_slice(format!("{size:011o}").as_bytes()); block[156] = kind; block[257..263].copy_from_slice(b"ustar\0"); block[148..156].fill(b' '); let sum: u64 = block.iter().map(|&b| u64::from(b)).sum(); block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes()); block };
        tar.out.write_all(&header("pax", record.len() as u64, b'x')).unwrap();
        let mut padded = record.into_bytes();
        padded.resize(512, 0);
        tar.out.write_all(&padded).unwrap();
        tar.out.write_all(&header(&two, 0, b'0')).unwrap();
        tar.out.write_all(&vec![0u8; 1 << 20]).unwrap();
        tar.out.finish().unwrap();
        assert!(ann.take_manuscript_package(&path).unwrap_err().to_string().contains("GB"));
        // Nothing unpacked is left beside the library, and nothing came in.
        assert!(std::fs::read_dir(ann.root()).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with(".taking-")));
        assert!(ann.list_papers().unwrap().is_empty());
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
