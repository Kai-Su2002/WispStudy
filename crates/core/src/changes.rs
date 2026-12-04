//! 署名: who changed what in a library, kept as change records, so that several people can write one manuscript
//! and every piece of it stays somebody's.
//!
//! A member is a person (`Me`: a stable id unique across machines, a name and a colour, kept in `settings.json`);
//! a device is one installation (its own id, kept beside the settings in `this-device.json` so that settings copied
//! to another computer make the same member there and another device; a library whose device id another copy wrote
//! under too writes under one of its own, `share::renewed_device`). A library keeps the members it has seen
//! (`members`). Every change to what will be shared is a `Change`: who (member, device, and the assistant when it
//! wrote at a member's asking), a sequence number of that device, when, what (`entity`, `entity_id`, `field`,
//! with the section and manuscript it is in), and the value before and after. One form for everything: a
//! manuscript's title, its outline, a block of a section's text, a comment; later a paper's record, a tag, a
//! figure or a term.
//!
//! The record is written in the same transaction as the write it describes, by triggers made on every connection
//! (`watch`: TEMP triggers, so the database file itself carries none and an older build opens it as before). A
//! trigger knows rows, not blocks: it puts the row before and after into `change_queue`, a run of typing in one
//! section folded into one entry. `Store::settle_changes` then cuts each entry into records at the grain of a block
//! of a section's text (`pieces`, the blocks of `bilingual::blocks`), gives every block an id that lasts
//! (`section_blocks`), and folds a run of edits of one block by one person into one record. Everything that reads
//! the records settles first, so nothing ever reads a half-cut entry; an entry left by a crash is cut on the next
//! read.
//!
//! Signing has three layers: each change is somebody's (`Change::member`, `Change::agent`); each block as it now
//! stands is somebody's (`Store::block_signs`: the last who wrote in it, and who first wrote it, by the records that
//! count: another's change counts once it is taken, not while it waits); and a manuscript's
//! contributions are summed per member (`Store::contributions`), from which an author-contribution statement
//! (`credit_statement`, CRediT) and a statement of the assistant's use (`ai_statement`) are written.

use crate::model::new_id;
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::RwLock;

/// The form of a change record. A build reads records of this form and older; one of a newer form is refused,
/// never guessed at (`readable`).
pub const FORMAT: i64 = 1;

/// How long after the last keystroke a run of edits of one block by one person is still the same change, in seconds.
pub const FOLD_SECS: i64 = 300;

/// What `entity` a record is about. A block is a piece of a section's text (`pieces`); `field` is `text` for it.
pub const MANUSCRIPT: &str = "manuscript";
pub const SECTION: &str = "section";
pub const BLOCK: &str = "block";
pub const COMMENT: &str = "comment";
pub const MEMBER: &str = "member";
pub const PAPER: &str = "paper";
pub const FILE: &str = "file";
pub const FIGURE: &str = "figure";
pub const TERM: &str = "term";

/// What a record does: `add`, `set` (one field), `remove`, `move` (a block to another place).
pub const ADD: &str = "add";
pub const SET: &str = "set";
pub const REMOVE: &str = "remove";
pub const MOVE: &str = "move";

/// The field of a manuscript record that is its outline: its sections in order with their levels.
pub const OUTLINE: &str = "outline";

/// The tables, made with the library's own (`store::SCHEMA`).
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS members (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    -- A key of `libraries::COLORS`.
    color TEXT NOT NULL DEFAULT '',
    seen_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS changes (
    device TEXT NOT NULL,
    seq INTEGER NOT NULL,
    member TEXT NOT NULL,
    -- Empty when the member wrote it; the assistant (its model) that wrote it at the member's asking otherwise.
    agent TEXT NOT NULL DEFAULT '',
    at TEXT NOT NULL,
    format INTEGER NOT NULL DEFAULT 1,
    entity TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op TEXT NOT NULL,
    field TEXT NOT NULL DEFAULT '',
    -- The section of a block; the manuscript of a section; the section of a comment.
    parent TEXT NOT NULL DEFAULT '',
    manuscript TEXT NOT NULL DEFAULT '',
    -- A block added or moved comes after this block of its section; empty is first.
    place TEXT NOT NULL DEFAULT '',
    before TEXT,
    after TEXT,
    -- It has left this device (sent, shared): never folded into again.
    sealed INTEGER NOT NULL DEFAULT 0,
    -- Its place among the records (`ORDER`): one more than the highest this library held when it was written,
    -- whoever wrote that. `at` is only when, by the writer's clock, which can be wrong.
    clock INTEGER NOT NULL DEFAULT 0,
    -- This copy's own matter, never sent: 1 when its words never stood here or stand no longer, so it counts for
    -- nobody (another's change waiting as a proposal, dismissed, or taken and then taken back). Kept all the same.
    aside INTEGER NOT NULL DEFAULT 0,
    -- The proposal (`manuscript_comments.id`) whose taking wrote it, so taking that back sets it aside.
    proposal TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (device, seq)
);
CREATE INDEX IF NOT EXISTS idx_changes_entity ON changes(entity, entity_id, clock);
CREATE INDEX IF NOT EXISTS idx_changes_manuscript ON changes(manuscript);
-- The records of a section's blocks: read whenever its blocks are put in order (`share::arrange`).
CREATE INDEX IF NOT EXISTS idx_changes_parent ON changes(entity, parent);
-- The blocks of each section's text as it now stands, in order, each with the id its records name.
CREATE TABLE IF NOT EXISTS section_blocks (
    section_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    block_id TEXT NOT NULL,
    -- Of the block's words (`key`), to find the blocks again after a build that kept no records changed the text.
    hash TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (section_id, position)
);
CREATE INDEX IF NOT EXISTS idx_section_blocks_block ON section_blocks(block_id);
-- Whose the next change of a section that brings or takes away these words is (`Store::credit`): kept in the
-- file, so the settling of whichever process comes first finds it.
CREATE TABLE IF NOT EXISTS change_credits (
    section TEXT NOT NULL,
    words TEXT NOT NULL,
    member TEXT NOT NULL,
    agent TEXT NOT NULL DEFAULT '',
    -- The id an added block is to have: the one it has in the copy it came from.
    block TEXT NOT NULL DEFAULT '',
    made_at TEXT NOT NULL,
    -- The proposal being taken, when it is one (`Store::credit_proposal`).
    proposal TEXT NOT NULL DEFAULT ''
);
-- What of each paper the records last said (`PAPER_FIELDS` as JSON): what a paper's next change is measured by.
CREATE TABLE IF NOT EXISTS paper_views (
    paper_id TEXT PRIMARY KEY NOT NULL,
    view TEXT NOT NULL
);
-- Rows as the triggers saw them change, not yet cut into records (`Store::settle_changes`).
CREATE TABLE IF NOT EXISTS change_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    member TEXT NOT NULL,
    device TEXT NOT NULL,
    agent TEXT NOT NULL DEFAULT '',
    entity TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    op TEXT NOT NULL,
    old TEXT,
    new TEXT
);
"#;

/// The tables a trigger watches: (table, entity, what names the row (`ROW` stands for `NEW` or `OLD`), the columns
/// a record is made of).
const WATCHED: [(&str, &str, &str, &[&str]); 6] = [
    ("manuscripts", MANUSCRIPT, "ROW.id", &["title", "language", "removed_at", "cite_style", "requirement"]),
    ("manuscript_sections", SECTION, "ROW.id", &["manuscript_id", "position", "name", "kind", "body", "level", "bare"]),
    ("manuscript_comments", COMMENT, "ROW.id", &["manuscript_id", "section_id", "quote", "body", "author", "origin", "suggestion", "replaced", "state", "created_at"]),
    // A paper's files: the file itself is known by its bytes (`sha256`); where it lies here is this copy's.
    ("resources", FILE, "ROW.id", &["paper_id", "resource_type", "title", "format", "size_bytes", "sha256", "added_at", "note", "local_path"]),
    ("figures", FIGURE, "ROW.id", &["paper_id", "resource_id", "page", "bbox", "label", "legend", "notes", "tags_json", "local_path", "width", "height", "origin", "file_name", "added_at"]),
    // A term is known by its words and language: its row number is this copy's.
    ("glossary_terms", TERM, "ROW.zh || '|' || ROW.language", &["zh", "other", "language", "created_at"]),
];

/// The tables whose writes make a paper's record change: its row, its identifiers, the trash, and the inbox (a paper
/// let out of it is recorded then, see `settle_changes`). A trigger only says which paper was touched; settling
/// compares what is shared of it with what was last recorded (`paper_views`).
const TOUCHING: [(&str, &str); 4] = [("papers", "ROW.id"), ("paper_identifiers", "ROW.paper_id"), ("trashed_papers", "ROW.paper_id"), ("inbox_papers", "ROW.paper_id")];

/// What of a paper is shared: its record, tags, notes and whether it is in the trash. Screening, reading and the
/// star are each person's own.
pub const PAPER_FIELDS: [&str; 16] = ["title", "abstract", "authors", "journal", "year", "publication_state", "url", "source", "tags", "notes", "volume", "issue", "pages", "doi", "pmid", "trashed"];

const FILE_FIELDS: [&str; 5] = ["paper_id", "resource_type", "title", "format", "note"];
const FIGURE_FIELDS: [&str; 7] = ["paper_id", "page", "bbox", "label", "legend", "notes", "tags_json"];

/// The fields of a section and a manuscript that are set one by one (the others are the outline or the text).
const SECTION_FIELDS: [&str; 3] = ["name", "kind", "bare"];
const MANUSCRIPT_FIELDS: [&str; 5] = ["title", "language", "removed_at", "cite_style", "requirement"];
const COMMENT_FIELDS: [&str; 7] = ["section_id", "quote", "body", "suggestion", "replaced", "state", "author"];

/// The person this installation writes as, and the installation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Me {
    pub member: String,
    pub name: String,
    pub color: String,
    pub device: String,
}

static ME: RwLock<Option<Me>> = RwLock::new(None);
static AGENT: RwLock<String> = RwLock::new(String::new());

/// Who every store opened from now on in this process writes as (the window and `wisp` set it from the settings).
pub fn set_me(me: Me) {
    if let Ok(mut held) = ME.write() { *held = Some(me) }
}

pub fn me() -> Me {
    ME.read().ok().and_then(|held| held.clone()).unwrap_or_default()
}

/// What every store opened from now on in this process writes is an agent's at the person's asking (`wisp mcp`:
/// the client that connected); empty is the person's own.
pub fn set_process_agent(agent: &str) {
    if let Ok(mut held) = AGENT.write() { *held = agent.trim().to_string() }
}

thread_local! {
    static ACTING: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Do `work` with every store it opens writing as `agent`, on this thread only: the window answers programs over MCP
/// (`mcp::answer`) while the person goes on writing in it as themself.
pub fn acting_as<T>(agent: &str, work: impl FnOnce() -> T) -> T {
    struct Back(Option<String>);
    impl Drop for Back {
        fn drop(&mut self) { ACTING.set(self.0.take()) }
    }
    let _back = Back(ACTING.replace(Some(agent.trim().to_string())));
    work()
}

fn process_agent() -> String {
    ACTING.with_borrow(Clone::clone).unwrap_or_else(|| AGENT.read().map(|held| held.clone()).unwrap_or_default())
}

/// A person of a library: whom its records name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub name: String,
    pub color: String,
}

/// One change record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Change {
    pub device: String,
    pub seq: i64,
    pub member: String,
    pub agent: String,
    pub at: String,
    pub format: i64,
    pub entity: String,
    pub entity_id: String,
    pub op: String,
    pub field: String,
    pub parent: String,
    pub manuscript: String,
    pub place: String,
    pub before: Option<String>,
    pub after: Option<String>,
    /// Where it stands among the records (`ORDER`): a logical clock, one more than the highest its writer held.
    pub clock: i64,
    /// What each citation key its words cite named where it was written: the key as written → the paper, by that
    /// copy's id (`citekeys`). A copy that reads it writes the keys as it cites those papers. None for a key that
    /// named no paper there, or a record with no words a citation stands in.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, String>,
}

impl Change {
    /// It changed nothing: a run of edits that ended where it began.
    pub fn empty(&self) -> bool {
        self.op == SET && self.before == self.after
    }
}

/// A record this build can read: of its form or older.
pub fn readable(change: &Change) -> bool {
    change.format >= 1 && change.format <= FORMAT
}

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

fn row_json(row: &str, columns: &[&str]) -> String {
    let pairs: Vec<String> = columns.iter().map(|column| format!("'{column}', {row}.{column}")).collect();
    format!("json_object({})", pairs.join(", "))
}

/// Make this connection record every write to what is shared, as `me`. TEMP objects: they live with the connection.
pub(crate) fn watch(db: &Connection, me: &Me) -> Result<()> {
    db.execute_batch("CREATE TEMP TABLE IF NOT EXISTS wisp_acting (member TEXT NOT NULL, device TEXT NOT NULL, agent TEXT NOT NULL, quiet INTEGER NOT NULL)")?;
    db.execute("DELETE FROM temp.wisp_acting", [])?;
    db.execute("INSERT INTO temp.wisp_acting(member, device, agent, quiet) VALUES (?1, ?2, ?3, 0)", params![me.member, me.device, process_agent()])?;
    watch_blocks(db)?;
    let mut sql = String::new();
    for (table, key) in TOUCHING {
        for (when, row) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
            let id = key.replace("ROW", row);
            sql.push_str(&format!(
                "CREATE TEMP TRIGGER IF NOT EXISTS wisp_{table}_{when} AFTER {when} ON main.{table} WHEN (SELECT quiet FROM wisp_acting) = 0 BEGIN
                    INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, old, new) SELECT {NOW}, a.member, a.device, a.agent, 'paper', {id}, 'touch', NULL, NULL FROM wisp_acting a
                        WHERE NOT EXISTS (SELECT 1 FROM change_queue q WHERE q.id = (SELECT MAX(id) FROM change_queue) AND q.entity = 'paper' AND q.entity_id = {id}
                            AND q.member = a.member AND q.device = a.device AND q.agent = a.agent);
                END;\n"
            ));
        }
    }
    for (table, entity, key, columns) in WATCHED {
        let (old, new) = (row_json("OLD", columns), row_json("NEW", columns));
        let (old_id, new_id) = (key.replace("ROW", "OLD"), key.replace("ROW", "NEW"));
        let queue = "INSERT INTO change_queue(at, member, device, agent, entity, entity_id, op, old, new)";
        let latest = "(SELECT MAX(id) FROM change_queue)";
        sql.push_str(&format!(
            "CREATE TEMP TRIGGER IF NOT EXISTS wisp_{table}_insert AFTER INSERT ON main.{table} WHEN (SELECT quiet FROM wisp_acting) = 0 BEGIN
                {queue} SELECT {NOW}, member, device, agent, '{entity}', {new_id}, 'insert', NULL, {new} FROM wisp_acting;
            END;
            CREATE TEMP TRIGGER IF NOT EXISTS wisp_{table}_update AFTER UPDATE ON main.{table} WHEN (SELECT quiet FROM wisp_acting) = 0 AND {old} IS NOT {new} BEGIN
                UPDATE change_queue SET new = {new}, at = {NOW} WHERE id = {latest} AND entity = '{entity}' AND entity_id = {new_id} AND op IN ('insert', 'update')
                    AND (member, device, agent) = (SELECT member, device, agent FROM wisp_acting);
                {queue} SELECT {NOW}, a.member, a.device, a.agent, '{entity}', {new_id}, 'update', {old}, {new} FROM wisp_acting a
                    WHERE NOT EXISTS (SELECT 1 FROM change_queue q WHERE q.id = {latest} AND q.entity = '{entity}' AND q.entity_id = {new_id}
                        AND q.member = a.member AND q.device = a.device AND q.agent = a.agent AND q.new IS {new});
            END;
            CREATE TEMP TRIGGER IF NOT EXISTS wisp_{table}_delete AFTER DELETE ON main.{table} WHEN (SELECT quiet FROM wisp_acting) = 0 BEGIN
                {queue} SELECT {NOW}, member, device, agent, '{entity}', {old_id}, 'delete', {old}, NULL FROM wisp_acting;
            END;\n"
        ));
    }
    db.execute_batch(&sql)?;
    Ok(())
}

/// The sections whose block ids are to be measured against their text at the next settling (`fill_blocks`): every
/// one when a connection opens, since a build that keeps no ids may have written since, and each written quietly
/// after (changes from elsewhere put in, which keep their ids themselves or not).
fn watch_blocks(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS wisp_unchecked (section TEXT PRIMARY KEY NOT NULL);
        INSERT OR IGNORE INTO temp.wisp_unchecked(section) SELECT id FROM main.manuscript_sections;
        CREATE TEMP TRIGGER IF NOT EXISTS wisp_quiet_section_insert AFTER INSERT ON main.manuscript_sections WHEN (SELECT quiet FROM wisp_acting) = 1 BEGIN
            INSERT OR IGNORE INTO wisp_unchecked(section) VALUES (NEW.id);
        END;
        CREATE TEMP TRIGGER IF NOT EXISTS wisp_quiet_section_body AFTER UPDATE OF body ON main.manuscript_sections WHEN (SELECT quiet FROM wisp_acting) = 1 BEGIN
            INSERT OR IGNORE INTO wisp_unchecked(section) VALUES (NEW.id);
        END;",
    )?;
    Ok(())
}

/// Sections with words and no block ids at all: written before records were kept, by a build that keeps none, and
/// not changed since (one changed with records has them). Blank space as SQL can say it; `pieces` decides the rest.
const UNBLOCKED: &str = "SELECT id, body FROM manuscript_sections s WHERE NOT EXISTS (SELECT 1 FROM section_blocks b WHERE b.section_id = s.id) AND trim(body, char(9, 10, 13, 32)) != ''";

/// Whether a section may have fewer or more block ids than blocks (`fill_blocks`): cheap, as every reader asks it.
fn blocks_wanted(db: &Connection) -> Result<bool> {
    if db.query_row("SELECT EXISTS(SELECT 1 FROM temp.wisp_unchecked)", [], |r| r.get(0))? { return Ok(true) }
    let mut stmt = db.prepare(UNBLOCKED)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if !pieces(&row.get::<_, String>(1)?).is_empty() { return Ok(true) }
    }
    Ok(false)
}

/// Give every section whose ids are not as many as its blocks the ids `Settling::blocks_of` would (`found_again`),
/// without a record: the text stays nobody's (`unsigned`), and from now on each block is known by the same id in
/// every reader, in the packages sent and in the copies that take them. Run inside settling's IMMEDIATE
/// transaction, which reads again what it decides on, so two processes never give one section two sets.
fn fill_blocks(tx: &Connection) -> Result<()> {
    let wanting: Vec<(String, String)> = {
        let mut stmt = tx.prepare(&format!("{UNBLOCKED} UNION SELECT id, body FROM manuscript_sections WHERE id IN (SELECT section FROM temp.wisp_unchecked)"))?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (section, body) in wanting {
        let texts: Vec<String> = pieces(&body).into_iter().map(|range| body[range].to_string()).collect();
        let stored: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT block_id, hash FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
            stmt.query_map([&section], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        if stored.len() == texts.len() { continue }
        tx.execute("DELETE FROM section_blocks WHERE section_id = ?1", [&section])?;
        for (position, (block, text)) in found_again(stored, texts).iter().enumerate() {
            tx.execute("INSERT INTO section_blocks(section_id, position, block_id, hash) VALUES (?1, ?2, ?3, ?4)", params![section, position as i64, block, hash(text)])?;
        }
    }
    tx.execute("DELETE FROM temp.wisp_unchecked", [])?;
    Ok(())
}

/// The blocks of a text (`texts`, its pieces) with the ids a section kept for it (`stored`: id and `hash`): all of
/// them in order when there are as many; else a build that kept no records changed the text, and the blocks whose
/// words are as they were keep their ids, the others get new ones.
fn found_again(stored: Vec<(String, String)>, texts: Vec<String>) -> Vec<(String, String)> {
    if stored.len() == texts.len() { return stored.into_iter().zip(texts).map(|((id, _), text)| (id, text)).collect() }
    let mut free = stored;
    texts.into_iter().map(|text| {
        let h = hash(&text);
        let id = free.iter().position(|(_, stored)| *stored == h).map(|at| free.remove(at).0).unwrap_or_else(|| new_id("B"));
        (id, text)
    }).collect()
}

/// A section's text cut into the pieces its records are about: one per block of `bilingual::blocks`, each running
/// to where the next begins (the first from the start), so the pieces put end to end are the text.
pub fn pieces(body: &str) -> Vec<Range<usize>> {
    let starts: Vec<usize> = crate::bilingual::blocks(body).iter().map(|block| block.range.start).collect();
    (0..starts.len()).map(|n| (if n == 0 { 0 } else { starts[n] })..starts.get(n + 1).copied().unwrap_or(body.len())).collect()
}

/// What a piece is compared by: its words without the space around them.
pub fn key(piece: &str) -> &str {
    piece.trim()
}

fn hash(piece: &str) -> String {
    Sha256::digest(key(piece).as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// A section's text made again of its pieces in order (a change from elsewhere put in): a piece followed by
/// another ends its line and leaves a blank one, unless it already does.
pub fn joined(pieces: &[String]) -> String {
    let mut text = String::new();
    for (n, piece) in pieces.iter().enumerate() {
        text.push_str(piece);
        if n + 1 < pieces.len() && !piece.ends_with('\n') { text.push_str("\n\n") }
    }
    text
}

/// How alike two texts are, 0 to 1: the share of pairs of letters they have in common (Dice).
pub fn alike(a: &str, b: &str) -> f64 {
    let pairs = |text: &str| -> Vec<(char, char)> {
        let letters: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        letters.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (mut left, right) = (pairs(a), pairs(b));
    if left.is_empty() || right.is_empty() { return if key(a) == key(b) { 1.0 } else { 0.0 } }
    let total = left.len() + right.len();
    let mut common = 0;
    for pair in right {
        if let Some(at) = left.iter().position(|p| *p == pair) {
            left.swap_remove(at);
            common += 1;
        }
    }
    2.0 * common as f64 / total as f64
}

/// What became of the blocks of a text when it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The block at this place of the old text stands unchanged.
    Keep(usize),
    /// The block at this place of the old text was changed into the new one at the second.
    Edit(usize, usize),
    /// The new block at this place came.
    Add(usize),
    /// The block at this place of the old text went.
    Remove(usize),
}

/// The steps from the old pieces to the new, in the new text's order (a removed block where it stood): blocks
/// whose words stand unchanged are kept (the longest such run in order); between two kept ones, an old block is
/// the one changed into a new block when it alone went and one alone came there, or when they are alike enough.
pub fn diff(old: &[&str], new: &[&str]) -> Vec<Step> {
    let (n, m) = (old.len(), new.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if key(old[i]) == key(new[j]) { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut steps, mut gap_old, mut gap_new) = (vec![], vec![], vec![]);
    let (mut i, mut j) = (0, 0);
    let close = |steps: &mut Vec<Step>, gap_old: &mut Vec<usize>, gap_new: &mut Vec<usize>| {
        if gap_old.len() == 1 && gap_new.len() == 1 {
            steps.push(Step::Edit(gap_old[0], gap_new[0]));
        } else {
            let mut from = 0;
            for &b in gap_new.iter() {
                let found = (from..gap_old.len()).find(|&k| alike(old[gap_old[k]], new[b]) >= 0.4);
                match found {
                    Some(k) => {
                        for &gone in &gap_old[from..k] { steps.push(Step::Remove(gone)) }
                        steps.push(Step::Edit(gap_old[k], b));
                        from = k + 1;
                    }
                    None => steps.push(Step::Add(b)),
                }
            }
            for &gone in &gap_old[from..] { steps.push(Step::Remove(gone)) }
        }
        gap_old.clear();
        gap_new.clear();
    };
    while i < n || j < m {
        if i < n && j < m && key(old[i]) == key(new[j]) {
            close(&mut steps, &mut gap_old, &mut gap_new);
            steps.push(Step::Keep(i));
            i += 1;
            j += 1;
        } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
            gap_new.push(j);
            j += 1;
        } else {
            gap_old.push(i);
            i += 1;
        }
    }
    close(&mut steps, &mut gap_old, &mut gap_new);
    steps
}

/// A block of a section as it now stands, with whose it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sign {
    pub block: String,
    /// In bytes of the section's text.
    pub range: Range<usize>,
    /// The last to write in it, and the assistant when that was the assistant at their asking; empty when no record says.
    pub member: String,
    pub agent: String,
    /// The first to write it; empty when it stood before records were kept.
    pub writer: String,
    pub writer_agent: String,
    pub at: String,
}

/// What one member gave a manuscript (`agent` empty), or what the assistant wrote at one member's asking.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub member: String,
    pub agent: String,
    /// How much of the text as it now stands they last wrote (`manuscript::text_length`), and in how many blocks.
    pub standing: usize,
    pub blocks: usize,
    /// Blocks they began; blocks begun by another that they changed; comments they wrote.
    pub wrote: usize,
    pub edited: usize,
    pub comments: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributions {
    pub members: Vec<Member>,
    /// The people first, by how much of the text stands as theirs; then the assistant's.
    pub shares: Vec<Share>,
    /// How long the text is, and how much of it stood before any record was kept.
    pub total: usize,
    pub unsigned: usize,
}

impl Contributions {
    pub fn name(&self, member: &str) -> String {
        self.members.iter().find(|m| m.id == member).map(|m| m.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| "?".into())
    }

    /// The people who took part, in the order of `shares`.
    pub fn people(&self) -> Vec<&Share> {
        self.shares.iter().filter(|share| share.agent.is_empty()).collect()
    }
}

/// An author-contribution statement in CRediT's words, for the people who wrote and the people who went over what
/// others wrote; the roles a record cannot know (the idea, the method, the money) are the person's to add.
/// `language` is the manuscript's: Chinese for `zh`, English otherwise.
pub fn credit_statement(contributions: &Contributions, language: &str) -> String {
    let zh = language == "zh";
    let parts: Vec<String> = contributions.people().into_iter().filter(|share| share.wrote + share.edited + share.comments > 0 || share.standing > 0).map(|share| {
        let mut roles = vec![];
        if share.wrote > 0 || share.standing > 0 { roles.push(if zh { "写作 – 初稿" } else { "Writing – original draft" }) }
        if share.edited > 0 || share.comments > 0 { roles.push(if zh { "写作 – 审阅与编辑" } else { "Writing – review & editing" }) }
        let name = contributions.name(&share.member);
        if zh { format!("{name}：{}", roles.join("、")) } else { format!("{name}: {}", roles.join(", ")) }
    }).collect();
    if parts.is_empty() { return String::new() }
    if zh { format!("作者贡献：{}。", parts.join("；")) } else { format!("Author contributions: {}.", parts.join("; ")) }
}

/// A statement of what the assistant wrote, from the same records: which models, at whose asking, and how much of
/// the text as it stands they last wrote. None when the assistant wrote nothing.
pub fn ai_statement(contributions: &Contributions, language: &str) -> Option<String> {
    let zh = language == "zh";
    let theirs: Vec<&Share> = contributions.shares.iter().filter(|share| !share.agent.is_empty()).collect();
    if theirs.is_empty() { return None }
    let mut models: Vec<&str> = theirs.iter().map(|share| share.agent.as_str()).collect();
    // Each model once, however many asked it and in whatever order their shares stand.
    models.sort();
    models.dedup();
    let mut askers: Vec<String> = theirs.iter().map(|share| contributions.name(&share.member)).collect();
    askers.sort();
    askers.dedup();
    let standing: usize = theirs.iter().map(|share| share.standing).sum();
    let blocks: usize = theirs.iter().map(|share| share.wrote + share.edited).sum();
    let percent = (standing * 100 + contributions.total / 2).checked_div(contributions.total).unwrap_or(0);
    Some(if zh {
        format!("写作过程中，{} 请 Wisp Study 的写作助手（{}）起草或修改了 {blocks} 段文字；现稿中约 {percent}% 的文字最后由助手写成。作者审阅并修改了这些内容，并对全文负责。", askers.join("、"), models.join("、"))
    } else {
        format!("During the preparation of this manuscript, {} asked the writing assistant of Wisp Study ({}) to draft or revise {blocks} {}; about {percent}% of the text as it now stands was last written by the assistant. The authors reviewed and edited this content and take full responsibility for it.", askers.join(", "), models.join(", "), if blocks == 1 { "passage" } else { "passages" })
    })
}

/// The member a name stands for when no installation of theirs ever wrote: the author of a Word file's tracked
/// changes. The same name is the same member in every library.
pub fn named_member(name: &str) -> String {
    let digest = Sha256::digest(name.trim().to_lowercase().as_bytes());
    format!("N-{}", digest.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
}

/// The colour a member is given before they choose one: one of the library colours, by their id.
pub fn color_for(member: &str) -> &'static str {
    let sum = member.bytes().fold(0u32, |sum, b| sum.wrapping_mul(31).wrapping_add(b as u32));
    crate::libraries::COLORS[sum as usize % crate::libraries::COLORS.len()]
}

pub(crate) fn read_change(r: &rusqlite::Row) -> rusqlite::Result<Change> {
    Ok(Change {
        device: r.get(0)?,
        seq: r.get(1)?,
        member: r.get(2)?,
        agent: r.get(3)?,
        at: r.get(4)?,
        format: r.get(5)?,
        entity: r.get(6)?,
        entity_id: r.get(7)?,
        op: r.get(8)?,
        field: r.get(9)?,
        parent: r.get(10)?,
        manuscript: r.get(11)?,
        place: r.get(12)?,
        before: r.get(13)?,
        after: r.get(14)?,
        clock: r.get(15)?,
        keys: keys_read(&r.get::<_, String>(16)?),
    })
}

pub(crate) const CHANGE_COLUMNS: &str = "device, seq, member, agent, at, format, entity, entity_id, op, field, parent, manuscript, place, before, after, clock, keys";

/// A record's `keys` as its column holds them: JSON, or empty for none.
pub(crate) fn keys_column(keys: &BTreeMap<String, String>) -> String {
    if keys.is_empty() { String::new() } else { serde_json::to_string(keys).unwrap_or_default() }
}

pub(crate) fn keys_read(column: &str) -> BTreeMap<String, String> {
    if column.is_empty() { BTreeMap::new() } else { serde_json::from_str(column).unwrap_or_default() }
}

/// The order of the records, wherever one is decided (whose a block is, the outline, the last writer of a field):
/// by their logical clock, then by device, then by number; never by `at`. A change made after seeing another's
/// has a higher clock than it, whatever either computer's clock said.
pub(crate) const ORDER: &str = "clock, device, seq";
pub(crate) const ORDER_LAST: &str = "clock DESC, device DESC, seq DESC";

/// The clock a record written now takes: after everything this library holds.
pub(crate) fn next_clock(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT COALESCE(MAX(clock), 0) + 1 FROM changes", [], |r| r.get(0))?)
}

/// Who did a queued write.
#[derive(Clone)]
struct Actor {
    member: String,
    device: String,
    agent: String,
    at: String,
}

fn seconds_between(earlier: &str, later: &str) -> Option<i64> {
    let parse = |value: &str| chrono::DateTime::parse_from_rfc3339(value.trim()).ok();
    Some((parse(later)? - parse(earlier)?).num_seconds())
}

fn text_of(value: &Value, field: &str) -> Option<String> {
    match value.get(field)? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

/// A record not yet written, as settling makes it.
struct Pending {
    actor: Actor,
    change: Change,
    /// A block removal that a block of the same words added elsewhere in the same writes may turn into a move;
    /// `silent` when the block went with its section, which says so itself.
    silent: bool,
    /// The proposal whose taking this is (`credited`).
    proposal: String,
}

/// What of a paper is shared, as it now stands (`PAPER_FIELDS`); none when the paper is gone for good.
pub(crate) fn paper_view(db: &Connection, id: &str) -> Result<Option<Value>> {
    let row = db.query_row("SELECT title, abstract, authors_json, journal, year, publication_state, url, source, tags_json, notes, volume, issue, pages FROM papers WHERE id = ?1", [id], |r| {
        let text = |n: usize| -> rusqlite::Result<Value> { Ok(Value::String(r.get::<_, String>(n)?)) };
        Ok(json!({
            "title": text(0)?, "abstract": text(1)?, "authors": text(2)?, "journal": text(3)?,
            "year": r.get::<_, Option<i64>>(4)?.map(|year| Value::String(year.to_string())).unwrap_or(Value::Null),
            "publication_state": text(5)?, "url": text(6)?, "source": text(7)?, "tags": text(8)?, "notes": text(9)?,
            "volume": text(10)?, "issue": text(11)?, "pages": text(12)?,
        }))
    }).optional()?;
    let Some(mut view) = row else { return Ok(None) };
    for namespace in ["doi", "pmid"] {
        let value: Option<String> = db.query_row("SELECT value FROM paper_identifiers WHERE paper_id = ?1 AND namespace = ?2", params![id, namespace], |r| r.get(0)).optional()?;
        view[namespace] = Value::String(value.unwrap_or_default());
    }
    let trashed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM trashed_papers WHERE paper_id = ?1)", [id], |r| r.get(0))?;
    view["trashed"] = Value::String(if trashed { "1" } else { "0" }.into());
    Ok(Some(view))
}

/// A row as a record carries it: without where its file lies in this copy, with what the file is by its bytes.
fn without_place(root: &std::path::Path, row: &Value) -> Value {
    let mut row = row.clone();
    if let Some(object) = row.as_object_mut() && let Some(Value::String(local)) = object.remove("local_path") && !object.contains_key("sha256") {
        let path = root.join(local.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Ok(bytes) = std::fs::read(&path) {
            object.insert("sha256".into(), Value::String(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect()));
            object.insert("ext".into(), Value::String(path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()));
        }
    }
    row
}

/// One settling: the records it makes and the blocks of the sections it touched.
struct Settling<'a> {
    tx: &'a Transaction<'a>,
    root: std::path::PathBuf,
    /// The papers touched, with who touched each last.
    touched: Vec<(String, Actor)>,
    out: Vec<Pending>,
    blocks: HashMap<String, Vec<(String, String)>>,
    gone: BTreeSet<String>,
    dirty: BTreeSet<String>,
}

impl Settling<'_> {
    fn push(&mut self, actor: &Actor, change: Change) {
        self.out.push(Pending { actor: actor.clone(), change, silent: false, proposal: String::new() });
    }

    /// The blocks of a section as the records last left them, found again in `body` (the text before this write).
    fn blocks_of(&mut self, section: &str, body: &str) -> Result<Vec<(String, String)>> {
        if let Some(list) = self.blocks.get(section) { return Ok(list.clone()) }
        let mut stmt = self.tx.prepare("SELECT block_id, hash FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
        let stored: Vec<(String, String)> = stmt.query_map([section], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let texts: Vec<String> = pieces(body).into_iter().map(|range| body[range].to_string()).collect();
        let list = found_again(stored, texts);
        self.blocks.insert(section.to_string(), list.clone());
        Ok(list)
    }

    fn section(&mut self, actor: &Actor, id: &str, op: &str, old: Option<&Value>, new: Option<&Value>) -> Result<()> {
        let manuscript = new.or(old).and_then(|row| text_of(row, "manuscript_id")).unwrap_or_default();
        let base = Change { entity: SECTION.into(), entity_id: id.into(), parent: manuscript.clone(), manuscript: manuscript.clone(), ..Default::default() };
        match (op, old, new) {
            ("insert", _, Some(new)) => {
                let shape = json!({ "name": text_of(new, "name"), "kind": text_of(new, "kind"), "level": new.get("level"), "bare": new.get("bare") });
                self.push(actor, Change { op: ADD.into(), after: Some(shape.to_string()), ..base });
                let body = text_of(new, "body").unwrap_or_default();
                // A section recorded afresh that has blocks already (a library shared after it was written in) keeps their ids.
                let stored: Vec<String> = {
                    let mut stmt = self.tx.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
                    stmt.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                };
                let ranges = pieces(&body);
                let keep = stored.len() == ranges.len();
                let mut list = vec![];
                let mut place = String::new();
                for (n, range) in ranges.into_iter().enumerate() {
                    let block = if keep { stored[n].clone() } else { new_id("B") };
                    let text = body[range].to_string();
                    self.push(actor, Change { entity: BLOCK.into(), entity_id: block.clone(), op: ADD.into(), field: "text".into(), parent: id.into(), manuscript: manuscript.clone(), place: place.clone(), after: Some(text.clone()), ..Default::default() });
                    place = block.clone();
                    list.push((block, text));
                }
                self.blocks.insert(id.to_string(), list);
                self.gone.remove(id);
                self.dirty.insert(manuscript);
            }
            ("update", Some(old), Some(new)) => {
                for field in SECTION_FIELDS {
                    let (before, after) = (text_of(old, field), text_of(new, field));
                    if before != after { self.push(actor, Change { op: SET.into(), field: field.into(), before, after, ..base.clone() }) }
                }
                let was = text_of(old, "manuscript_id").unwrap_or_default();
                if was != manuscript {
                    self.push(actor, Change { op: SET.into(), field: "manuscript_id".into(), before: Some(was.clone()), after: Some(manuscript.clone()), ..base.clone() });
                    self.dirty.insert(was);
                }
                if old.get("position") != new.get("position") || old.get("level") != new.get("level") || old.get("manuscript_id") != new.get("manuscript_id") { self.dirty.insert(manuscript.clone()); }
                let (before, after) = (text_of(old, "body").unwrap_or_default(), text_of(new, "body").unwrap_or_default());
                if before != after { self.text(actor, id, &manuscript, &before, &after)? }
            }
            ("delete", Some(old), _) => {
                let body = text_of(old, "body").unwrap_or_default();
                let list = self.blocks_of(id, &body)?;
                for (block, text) in list {
                    self.out.push(Pending { actor: actor.clone(), change: Change { entity: BLOCK.into(), entity_id: block, op: REMOVE.into(), field: "text".into(), parent: id.into(), manuscript: manuscript.clone(), before: Some(text), ..Default::default() }, silent: true, proposal: String::new() });
                }
                let shape = json!({ "name": text_of(old, "name"), "kind": text_of(old, "kind"), "level": old.get("level"), "bare": old.get("bare"), "body": body });
                self.push(actor, Change { op: REMOVE.into(), before: Some(shape.to_string()), ..base });
                self.blocks.insert(id.to_string(), vec![]);
                self.gone.insert(id.to_string());
                self.dirty.insert(manuscript);
            }
            _ => {}
        }
        Ok(())
    }

    /// A section's text changed from `before` to `after`: a record for each block that came, went or changed.
    fn text(&mut self, actor: &Actor, section: &str, manuscript: &str, before: &str, after: &str) -> Result<()> {
        let old = self.blocks_of(section, before)?;
        let new: Vec<String> = pieces(after).into_iter().map(|range| after[range].to_string()).collect();
        let old_texts: Vec<&str> = old.iter().map(|(_, text)| text.as_str()).collect();
        let new_texts: Vec<&str> = new.iter().map(String::as_str).collect();
        let mut list: Vec<(String, String)> = vec![];
        let block = |id: &str| Change { entity: BLOCK.into(), entity_id: id.into(), field: "text".into(), parent: section.into(), manuscript: manuscript.into(), ..Default::default() };
        for step in diff(&old_texts, &new_texts) {
            let place = list.last().map(|(id, _)| id.clone()).unwrap_or_default();
            match step {
                Step::Keep(i) => list.push(old[i].clone()),
                Step::Edit(i, j) => {
                    // Only the space around the words changed is no change to record; the piece keeps its new space.
                    if old[i].1 != new[j] && key(&old[i].1) != key(&new[j]) {
                        self.push(actor, Change { op: SET.into(), before: Some(old[i].1.clone()), after: Some(new[j].clone()), ..block(&old[i].0) });
                    }
                    list.push((old[i].0.clone(), new[j].clone()));
                }
                Step::Add(j) => {
                    let id = new_id("B");
                    self.push(actor, Change { op: ADD.into(), place, after: Some(new[j].clone()), ..block(&id) });
                    list.push((id, new[j].clone()));
                }
                Step::Remove(i) => self.push(actor, Change { op: REMOVE.into(), before: Some(old[i].1.clone()), ..block(&old[i].0) }),
            }
        }
        self.blocks.insert(section.to_string(), list);
        Ok(())
    }

    /// A block that went from one place and came, in the same words, to another in the same writes was moved:
    /// it keeps its id, so it stays the writer's.
    fn moves(&mut self) {
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut used = vec![false; self.out.len()];
        for add in 0..self.out.len() {
            let change = &self.out[add].change;
            if change.entity != BLOCK || change.op != ADD { continue }
            let words = key(change.after.as_deref().unwrap_or_default()).to_string();
            if words.is_empty() { continue }
            let found = (0..self.out.len()).find(|&n| !used[n] && self.out[n].change.entity == BLOCK && self.out[n].change.op == REMOVE && key(self.out[n].change.before.as_deref().unwrap_or_default()) == words);
            let Some(gone) = found else { continue };
            used[gone] = true;
            let (old_id, from, from_place) = (self.out[gone].change.entity_id.clone(), self.out[gone].change.parent.clone(), String::new());
            let new_id = self.out[add].change.entity_id.clone();
            renamed.insert(new_id, old_id.clone());
            let change = &mut self.out[add].change;
            change.op = MOVE.into();
            change.field = "place".into();
            change.entity_id = old_id;
            change.before = Some(json!({ "parent": from, "place": from_place }).to_string());
            change.after = Some(json!({ "parent": change.parent, "place": change.place }).to_string());
        }
        let mut n = 0;
        self.out.retain(|pending| {
            let keep = !used[n] && !pending.silent;
            n += 1;
            keep
        });
        if renamed.is_empty() { return }
        for pending in &mut self.out {
            if let Some(id) = renamed.get(&pending.change.place) { pending.change.place = id.clone() }
            if pending.change.op == MOVE && let Some(after) = pending.change.after.as_mut() {
                let place = pending.change.place.clone();
                *after = json!({ "parent": pending.change.parent, "place": place }).to_string();
            }
        }
        for list in self.blocks.values_mut() {
            for (id, _) in list.iter_mut() {
                if let Some(old) = renamed.get(id) { *id = old.clone() }
            }
        }
    }

    fn outline_now(&self, manuscript: &str) -> Result<String> {
        let mut stmt = self.tx.prepare("SELECT id, level FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
        let rows: Vec<(String, i64)> = stmt.query_map([manuscript], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(serde_json::to_string(&rows)?)
    }
}

/// Whose a block's change is when it was said beforehand (`Store::credit`): the words it brings, or takes away,
/// in that section.
/// The member, the agent, the block id it is to have, and the proposal being taken.
fn credited(tx: &Connection, change: &Change) -> Result<Option<(String, String, String, String)>> {
    if change.entity != BLOCK { return Ok(None) }
    let words = if change.op == REMOVE { change.before.as_deref() } else { change.after.as_deref() }.map(key).unwrap_or_default();
    if words.is_empty() { return Ok(None) }
    let found: Option<(i64, String, String, String, String)> = tx.query_row("SELECT rowid, member, agent, block, proposal FROM change_credits WHERE section = ?1 AND words = ?2 ORDER BY rowid LIMIT 1", params![change.parent, words], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?;
    let Some((row, member, agent, block, proposal)) = found else { return Ok(None) };
    tx.execute("DELETE FROM change_credits WHERE rowid = ?1", [row])?;
    Ok(Some((member, agent, block, proposal)))
}

/// The outline a manuscript's records last gave it.
fn recorded_outline(db: &Connection, manuscript: &str) -> Result<Option<String>> {
    Ok(db.query_row(&format!("SELECT after FROM changes WHERE entity = 'manuscript' AND entity_id = ?1 AND field = 'outline' ORDER BY {ORDER_LAST} LIMIT 1"), [manuscript], |r| r.get(0)).optional()?.flatten())
}

/// Write a record, or fold it into the last record of the same thing when that is the same person's on this
/// device, still on it, and not long ago. One that takes a proposal (`proposal`) stands alone, so taking that
/// back finds it whole.
fn write(tx: &Connection, actor: &Actor, change: &Change, proposal: &str) -> Result<()> {
    if change.op == SET && proposal.is_empty() {
        let last = tx.query_row(
            &format!("SELECT {CHANGE_COLUMNS}, sealed, aside, proposal FROM changes WHERE entity = ?1 AND entity_id = ?2 ORDER BY {ORDER_LAST} LIMIT 1"),
            params![change.entity, change.entity_id],
            |r| Ok((read_change(r)?, r.get::<_, i64>(17)?, r.get::<_, i64>(18)?, r.get::<_, String>(19)?)),
        ).optional()?;
        if let Some((last, sealed, aside, taking)) = last {
            let same = last.member == actor.member && last.device == actor.device && last.agent == actor.agent && sealed == 0 && aside == 0 && taking.is_empty() && last.field == change.field && (last.op == SET || last.op == ADD);
            if same && seconds_between(&last.at, &actor.at).is_some_and(|gap| gap < FOLD_SECS) {
                // Folded, it is as late as the write it now holds: after everything held. Not a block's `add`: its
                // clock is where the block stands among its neighbours on every copy (`share::arrange`), and a word
                // typed in the paragraph later does not move the paragraph.
                let clock = if last.op == ADD { last.clock } else { next_clock(tx)? };
                let keys = crate::citekeys::folded(&last, change);
                tx.execute("UPDATE changes SET after = ?3, at = ?4, clock = ?5, keys = ?6 WHERE device = ?1 AND seq = ?2", params![last.device, last.seq, change.after, actor.at, clock, keys_column(&keys)])?;
                return Ok(());
            }
        }
    }
    let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM changes WHERE device = ?1", [&actor.device], |r| r.get(0))?;
    tx.execute(
        &format!("INSERT INTO changes({CHANGE_COLUMNS}, proposal) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"),
        params![actor.device, seq, actor.member, actor.agent, actor.at, FORMAT, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, next_clock(tx)?, keys_column(&change.keys), proposal],
    )?;
    Ok(())
}

impl Store {
    /// Write as another person on this connection from now on (a test's second person; the window after the
    /// settings changed who this is). Settles what was written as the one before first.
    pub fn act_as(&mut self, me: &Me) -> Result<()> {
        self.settle_changes()?;
        self.db.execute("UPDATE temp.wisp_acting SET member = ?1, device = ?2", params![me.member, me.device])?;
        self.me = me.clone();
        self.keep_member()?;
        Ok(())
    }

    /// The person this store writes as.
    pub fn me(&self) -> &Me {
        &self.me
    }

    /// What is written from now on is the assistant's (`agent`: its model, or `assistant`) at the person's asking;
    /// empty, it is the person's own again.
    pub fn set_agent(&self, agent: &str) -> Result<()> {
        self.db.execute("UPDATE temp.wisp_acting SET agent = ?1", [agent.trim()])?;
        Ok(())
    }

    /// Whom this store's writes are recorded as, beside the person.
    #[cfg(test)]
    pub(crate) fn agent(&self) -> String {
        self.db.query_row("SELECT agent FROM temp.wisp_acting", [], |r| r.get(0)).unwrap()
    }

    /// Run writes that are not this person's to record (changes from elsewhere put in with their own records).
    pub fn quietly<T>(&mut self, run: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        self.settle_changes()?;
        self.db.execute("UPDATE temp.wisp_acting SET quiet = 1", [])?;
        let result = run(self);
        self.db.execute("UPDATE temp.wisp_acting SET quiet = 0", [])?;
        result
    }

    /// The next change of a section that brings these words as a block, or takes them away, is `member`'s (and
    /// `agent`'s), not this person's: another's proposal taken, a Word file's tracked insertion.
    pub fn credit(&self, section: &str, words: &str, member: &str, agent: &str) -> Result<()> {
        self.credit_block(section, words, member, agent, "")
    }

    /// The same, and a block these words add is to have the id `block` (the one it has where it came from).
    pub fn credit_block(&self, section: &str, words: &str, member: &str, agent: &str, block: &str) -> Result<()> {
        self.credit_for(section, words, member, agent, block, "")
    }

    fn credit_for(&self, section: &str, words: &str, member: &str, agent: &str, block: &str, proposal: &str) -> Result<()> {
        let words = key(words);
        if words.is_empty() || member.is_empty() { return Ok(()) }
        self.db.execute("INSERT INTO change_credits(section, words, member, agent, block, made_at, proposal) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![section, words, member, agent, block, now_iso(), proposal])?;
        Ok(())
    }

    /// What taking a proposal brings and takes away, each block credited to the member it came from. Their words
    /// count for them from now on, and no longer once the proposal is taken back (`Store::proposal_taken_back`).
    pub fn credit_proposal(&self, comment: &crate::comment::Comment) -> Result<()> {
        if comment.member.is_empty() { return Ok(()) }
        let blocks = |text: &str| -> Vec<String> { pieces(text).into_iter().map(|range| key(&text[range]).to_string()).filter(|words| !words.is_empty()).collect() };
        let (was, now) = (blocks(&comment.quote), blocks(&comment.suggestion));
        let ids: Vec<(String, String)> = serde_json::from_str(&comment.blocks).unwrap_or_default();
        for words in now.iter().filter(|words| !was.contains(words)) {
            let block = ids.iter().find(|(said, _)| key(said) == words.as_str()).map(|(_, id)| id.as_str()).unwrap_or_default();
            self.credit_for(&comment.section_id, words, &comment.member, "", block, &comment.id)?;
        }
        // Words a removal takes away are its; those an edit replaced are only changed, and the edit says so.
        if comment.proposal == crate::roundtrip::REMOVE {
            for words in was.iter().filter(|words| !now.contains(words)) { self.credit_for(&comment.section_id, words, &comment.member, "", "", &comment.id)? }
        }
        Ok(())
    }

    /// A member known only by name (`named_member`), kept among the library's members.
    pub fn keep_named(&self, name: &str) -> Result<String> {
        let id = named_member(name);
        self.db.execute("INSERT OR IGNORE INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4)", params![id, name.trim(), color_for(&id), now_iso()])?;
        Ok(id)
    }

    /// Keep this person among the library's members, with their name and colour as they now are.
    pub(crate) fn keep_member(&self) -> Result<()> {
        if self.me.member.is_empty() { return Ok(()) }
        let held: Option<(String, String)> = self.db.query_row("SELECT name, color FROM members WHERE id = ?1", [&self.me.member], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if held.as_ref().is_some_and(|(name, color)| *name == self.me.name && *color == self.me.color) { return Ok(()) }
        self.db.execute(
            "INSERT INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color, seen_at = excluded.seen_at",
            params![self.me.member, self.me.name, self.me.color, now_iso()],
        )?;
        Ok(())
    }

    /// Write one record as this person, in its own transaction: a decision that changes no row (another's change left as it was).
    pub fn record(&self, change: &Change) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let agent: String = tx.query_row("SELECT agent FROM temp.wisp_acting", [], |r| r.get(0))?;
        let actor = Actor { member: self.me.member.clone(), device: self.me.device.clone(), agent, at: now_iso() };
        // Its words are this copy's: what their keys name here goes with them, as with any record written here.
        let keys = {
            let mut here = crate::citekeys::Here::new(&tx);
            let keys = crate::citekeys::meant(&mut here, change)?;
            if !keys.is_empty() && crate::citekeys::shared(&tx)? { crate::citekeys::hold_meant(&mut here, &keys)? }
            keys
        };
        // Never folded into what was there: it answers another's change.
        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM changes WHERE device = ?1", [&actor.device], |r| r.get(0))?;
        tx.execute(
            &format!("INSERT INTO changes({CHANGE_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"),
            params![actor.device, seq, actor.member, actor.agent, actor.at, FORMAT, change.entity, change.entity_id, change.op, change.field, change.parent, change.manuscript, change.place, change.before, change.after, next_clock(&tx)?, keys_column(&keys)],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The members the library has seen.
    pub fn members(&self) -> Result<Vec<Member>> {
        let mut stmt = self.db.prepare("SELECT id, name, color FROM members ORDER BY seen_at, id")?;
        Ok(stmt.query_map([], |r| Ok(Member { id: r.get(0)?, name: r.get(1)?, color: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Cut what the triggers queued into change records (see the module's note). Safe to call at any time and
    /// from several processes: each entry is cut once, in one transaction with its removal from the queue.
    pub fn settle_changes(&self) -> Result<()> {
        let queued: i64 = self.db.query_row("SELECT count(*) FROM change_queue", [], |r| r.get(0))?;
        // Nothing queued: settled, unless a section's text has no ids for its blocks yet (`fill_blocks`).
        if queued == 0 && !blocks_wanted(&self.db)? { return Ok(()) }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, Actor, String, String, String, Option<String>, Option<String>)> = {
            let mut stmt = tx.prepare("SELECT id, at, member, device, agent, entity, entity_id, op, old, new FROM change_queue ORDER BY id")?;
            stmt.query_map([], |r| Ok((r.get(0)?, Actor { at: r.get(1)?, member: r.get(2)?, device: r.get(3)?, agent: r.get(4)? }, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut settling = Settling { tx: &tx, root: self.root().to_path_buf(), touched: vec![], out: vec![], blocks: HashMap::new(), gone: BTreeSet::new(), dirty: BTreeSet::new() };
        let mut last = 0;
        let mut outline_actor: HashMap<String, Actor> = HashMap::new();
        // Papers a text cites that wait unrecorded in this person's inbox: recorded all the same, the inbox left as it is.
        let mut cited: BTreeSet<String> = BTreeSet::new();
        for (id, actor, entity, entity_id, op, old, new) in &rows {
            last = *id;
            let old: Option<Value> = old.as_deref().and_then(|text| serde_json::from_str(text).ok());
            let new: Option<Value> = new.as_deref().and_then(|text| serde_json::from_str(text).ok());
            match entity.as_str() {
                SECTION => {
                    let before = settling.dirty.clone();
                    settling.section(actor, entity_id, op, old.as_ref(), new.as_ref())?;
                    for manuscript in settling.dirty.difference(&before) { outline_actor.insert(manuscript.clone(), actor.clone()); }
                    if let Some(manuscript) = new.as_ref().or(old.as_ref()).and_then(|row| text_of(row, "manuscript_id")) && settling.dirty.contains(&manuscript) { outline_actor.insert(manuscript, actor.clone()); }
                }
                MANUSCRIPT => {
                    let base = Change { entity: MANUSCRIPT.into(), entity_id: entity_id.clone(), manuscript: entity_id.clone(), ..Default::default() };
                    match (op.as_str(), &old, &new) {
                        ("insert", _, Some(new)) => settling.push(actor, Change { op: ADD.into(), after: Some(new.to_string()), ..base }),
                        ("update", Some(old), Some(new)) => {
                            for field in MANUSCRIPT_FIELDS {
                                let (before, after) = (text_of(old, field), text_of(new, field));
                                if before != after { settling.push(actor, Change { op: SET.into(), field: field.into(), before, after, ..base.clone() }) }
                            }
                        }
                        ("delete", Some(old), _) => settling.push(actor, Change { op: REMOVE.into(), before: Some(old.to_string()), ..base }),
                        _ => {}
                    }
                }
                COMMENT => {
                    let row = new.as_ref().or(old.as_ref());
                    // Another's change waiting here as a proposal is this copy's own matter, not a change to share.
                    if row.and_then(|row| text_of(row, "origin")).as_deref() == Some(crate::comment::MEMBER) { continue }
                    let manuscript = row.and_then(|row| text_of(row, "manuscript_id")).unwrap_or_default();
                    let section = row.and_then(|row| text_of(row, "section_id")).unwrap_or_default();
                    let base = Change { entity: COMMENT.into(), entity_id: entity_id.clone(), parent: section, manuscript, ..Default::default() };
                    match (op.as_str(), &old, &new) {
                        ("insert", _, Some(new)) => settling.push(actor, Change { op: ADD.into(), after: Some(new.to_string()), ..base }),
                        ("update", Some(old), Some(new)) => {
                            for field in COMMENT_FIELDS {
                                let (before, after) = (text_of(old, field), text_of(new, field));
                                if before != after { settling.push(actor, Change { op: SET.into(), field: field.into(), before, after, ..base.clone() }) }
                            }
                        }
                        ("delete", Some(old), _) => settling.push(actor, Change { op: REMOVE.into(), before: Some(old.to_string()), ..base }),
                        _ => {}
                    }
                }
                PAPER => {
                    settling.touched.retain(|(id, _)| id != entity_id);
                    settling.touched.push((entity_id.clone(), actor.clone()));
                    // Queued by a library being shared (`Store::record_everything`): a record written before cites it.
                    if op == "cited" { cited.insert(entity_id.clone()); }
                }
                FILE | FIGURE => {
                    let fields: &[&str] = if entity == FILE { &FILE_FIELDS } else { &FIGURE_FIELDS };
                    let row = new.as_ref().or(old.as_ref());
                    let base = Change { entity: entity.clone(), entity_id: entity_id.clone(), parent: row.and_then(|row| text_of(row, "paper_id")).unwrap_or_default(), ..Default::default() };
                    match (op.as_str(), &old, &new) {
                        ("insert", _, Some(new)) => { let after = without_place(&settling.root, new).to_string(); settling.push(actor, Change { op: ADD.into(), after: Some(after), ..base }) }
                        ("update", Some(old), Some(new)) => {
                            for field in fields {
                                let (before, after) = (text_of(old, field), text_of(new, field));
                                if before != after { settling.push(actor, Change { op: SET.into(), field: field.to_string(), before, after, ..base.clone() }) }
                            }
                        }
                        ("delete", Some(old), _) => { let before = without_place(&settling.root, old).to_string(); settling.push(actor, Change { op: REMOVE.into(), before: Some(before), ..base }) }
                        _ => {}
                    }
                }
                TERM => {
                    let term = |row: &Value| json!({ "zh": text_of(row, "zh"), "other": text_of(row, "other"), "language": text_of(row, "language") }).to_string();
                    let key_of = |row: &Value| format!("{}|{}", text_of(row, "zh").unwrap_or_default(), text_of(row, "language").unwrap_or_default());
                    let base = |id: String| Change { entity: TERM.into(), entity_id: id, ..Default::default() };
                    match (op.as_str(), &old, &new) {
                        ("insert", _, Some(new)) => settling.push(actor, Change { op: ADD.into(), after: Some(term(new)), ..base(key_of(new)) }),
                        ("update", Some(old), Some(new)) if key_of(old) == key_of(new) => settling.push(actor, Change { op: SET.into(), field: "other".into(), before: text_of(old, "other"), after: text_of(new, "other"), ..base(key_of(new)) }),
                        ("update", Some(old), Some(new)) => {
                            settling.push(actor, Change { op: REMOVE.into(), before: Some(term(old)), ..base(key_of(old)) });
                            settling.push(actor, Change { op: ADD.into(), after: Some(term(new)), ..base(key_of(new)) });
                        }
                        ("delete", Some(old), _) => settling.push(actor, Change { op: REMOVE.into(), before: Some(term(old)), ..base(key_of(old)) }),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // What the keys each record's words cite name here (`citekeys::meant`). A shared copy holds them so they go
        // on naming it, and sends a cited paper that waits unrecorded in this person's inbox with the words.
        {
            let shared = crate::citekeys::shared(&tx)?;
            let mut here = crate::citekeys::Here::new(&tx);
            for pending in &mut settling.out {
                pending.change.keys = crate::citekeys::meant(&mut here, &pending.change)?;
                if pending.change.keys.is_empty() || !shared { continue }
                crate::citekeys::hold_meant(&mut here, &pending.change.keys)?;
                for paper in crate::citekeys::waiting_cited(&tx, &pending.change.keys)? {
                    if cited.insert(paper.clone()) && !settling.touched.iter().any(|(id, _)| *id == paper) { settling.touched.push((paper, pending.actor.clone())) }
                }
            }
        }
        // Each paper touched: what of it is shared, against what was last recorded. Its records go first: a file
        // or a figure of a paper added in the same writes names it.
        let rest = std::mem::take(&mut settling.out);
        for (paper, actor) in std::mem::take(&mut settling.touched) {
            let now = paper_view(&tx, &paper)?;
            let stored: Option<Value> = tx.query_row("SELECT view FROM paper_views WHERE paper_id = ?1", [&paper], |r| r.get::<_, String>(0)).optional()?.and_then(|text| serde_json::from_str(&text).ok());
            // A paper never recorded that waits in this person's inbox (a search brought it, nobody has decided it)
            // is not the others' yet: it is recorded when it leaves the inbox, a decision or `let_in` touching it.
            // One a text cites goes with the text (`cited`), and stays in the inbox.
            if stored.is_none() && !cited.contains(&paper) && tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM papers WHERE id = ?1 AND {})", crate::store::INBOX), [&paper], |r| r.get::<_, bool>(0))? { continue }
            let base = Change { entity: PAPER.into(), entity_id: paper.clone(), ..Default::default() };
            match (&stored, &now) {
                (None, Some(now)) => settling.push(&actor, Change { op: ADD.into(), after: Some(now.to_string()), ..base }),
                (Some(stored), None) => settling.push(&actor, Change { op: REMOVE.into(), before: Some(stored.to_string()), ..base }),
                (Some(stored), Some(now)) => {
                    for field in PAPER_FIELDS {
                        let (before, after) = (text_of(stored, field), text_of(now, field));
                        if before != after { settling.push(&actor, Change { op: SET.into(), field: field.into(), before, after, ..base.clone() }) }
                    }
                }
                (None, None) => {}
            }
            match now {
                Some(now) => { tx.execute("INSERT INTO paper_views(paper_id, view) VALUES (?1, ?2) ON CONFLICT(paper_id) DO UPDATE SET view = excluded.view", params![paper, now.to_string()])?; }
                None => { tx.execute("DELETE FROM paper_views WHERE paper_id = ?1", [&paper])?; }
            }
        }
        settling.out.extend(rest);
        settling.moves();
        // A move says where a block went, not its words.
        for pending in &mut settling.out { if pending.change.op == MOVE { pending.change.keys.clear() } }
        let mut outlines = vec![];
        for manuscript in settling.dirty.iter().filter(|m| !m.is_empty()) {
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM manuscripts WHERE id = ?1)", [manuscript], |r| r.get(0))?;
            if !exists { continue }
            let now = settling.outline_now(manuscript)?;
            let before = recorded_outline(&tx, manuscript)?;
            if before.as_deref() != Some(now.as_str()) {
                let actor = outline_actor.get(manuscript).cloned().unwrap_or_else(|| rows.last().map(|row| row.1.clone()).expect("a row was queued"));
                outlines.push((actor, Change { entity: MANUSCRIPT.into(), entity_id: manuscript.clone(), manuscript: manuscript.clone(), op: SET.into(), field: OUTLINE.into(), before, after: Some(now), ..Default::default() }));
            }
        }
        let mut renamed: HashMap<String, String> = HashMap::new();
        for pending in &mut settling.out {
            let Some((member, agent, block, proposal)) = credited(&tx, &pending.change)? else { continue };
            (pending.actor.member, pending.actor.agent, pending.proposal) = (member, agent, proposal);
            // An added block of another's keeps the id it has in their copy, unless this section has that id already.
            let taken = settling.blocks.get(&pending.change.parent).is_some_and(|list| list.iter().any(|(id, _)| *id == block));
            if pending.change.op == ADD && !block.is_empty() && !taken {
                renamed.insert(pending.change.entity_id.clone(), block.clone());
                pending.change.entity_id = block;
            }
        }
        if !renamed.is_empty() {
            for pending in &mut settling.out {
                if let Some(id) = renamed.get(&pending.change.place) { pending.change.place = id.clone() }
            }
            for list in settling.blocks.values_mut() {
                for (id, _) in list.iter_mut() {
                    if let Some(now) = renamed.get(id) { *id = now.clone() }
                }
            }
        }
        for pending in &settling.out { write(&tx, &pending.actor, &pending.change, &pending.proposal)? }
        // A credit no change came for within a day was for words never written: it names nobody's.
        let day_ago = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        tx.execute("DELETE FROM change_credits WHERE made_at < ?1", [day_ago])?;
        for (actor, change) in &outlines { write(&tx, actor, change, "")? }
        for (section, list) in &settling.blocks {
            tx.execute("DELETE FROM section_blocks WHERE section_id = ?1", [section])?;
            if settling.gone.contains(section) { continue }
            for (position, (block, text)) in list.iter().enumerate() {
                tx.execute("INSERT INTO section_blocks(section_id, position, block_id, hash) VALUES (?1, ?2, ?3, ?4)", params![section, position as i64, block, hash(text)])?;
            }
        }
        // After the queue: a section it changed has its ids from that change (measured against the text before it);
        // the others are measured against their text as it stands.
        fill_blocks(&tx)?;
        tx.execute("DELETE FROM change_queue WHERE id <= ?1", [last])?;
        tx.commit()?;
        Ok(())
    }

    /// The records of a manuscript (its own, its sections', blocks' and comments'), oldest first, the empty ones left out.
    pub fn manuscript_changes(&self, manuscript: &str) -> Result<Vec<Change>> {
        self.changes_of(manuscript, true)
    }

    /// The records of a manuscript, the empty ones left out; without `aside_too`, also those set aside
    /// (`changes.aside`: another's change that waits, was dismissed or was taken back), which count for nobody.
    fn changes_of(&self, manuscript: &str, aside_too: bool) -> Result<Vec<Change>> {
        self.settle_changes()?;
        let only = if aside_too { "" } else { "AND aside = 0" };
        let mut stmt = self.db.prepare(&format!("SELECT {CHANGE_COLUMNS} FROM changes WHERE manuscript = ?1 {only} ORDER BY {ORDER}"))?;
        let list: Vec<Change> = stmt.query_map([manuscript], read_change)?.collect::<rusqlite::Result<_>>()?;
        Ok(list.into_iter().filter(|change| !change.empty()).collect())
    }

    /// A proposal of another's taken back (its comment waits again): what its taking wrote counts for nobody now,
    /// and what it had yet to write never will. The records stay.
    pub(crate) fn proposal_taken_back(&self, proposal: &str) -> Result<()> {
        self.settle_changes()?;
        self.db.execute("UPDATE changes SET aside = 1 WHERE proposal = ?1", [proposal])?;
        self.db.execute("DELETE FROM change_credits WHERE proposal = ?1", [proposal])?;
        Ok(())
    }

    /// The people whose words a manuscript holds, or held; the margin names whose each block is only when there are two or more.
    pub fn manuscript_people(&self, manuscript: &str) -> Result<Vec<String>> {
        self.settle_changes()?;
        let mut stmt = self.db.prepare("SELECT DISTINCT member FROM changes WHERE manuscript = ?1 AND member != '' AND aside = 0 AND NOT (op = 'set' AND before IS after) ORDER BY member")?;
        Ok(stmt.query_map([manuscript], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Whose each block of a section is, as its text now stands: by the records that count (not another's change
    /// waiting, dismissed or taken back), so a block is signed by whoever wrote the words that stand.
    pub fn block_signs(&self, section: &str) -> Result<Vec<Sign>> {
        self.settle_changes()?;
        let mut measured = false;
        let (ids, ranges) = loop {
            let body: Option<String> = self.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).optional()?;
            let Some(body) = body else { return Ok(vec![]) };
            let ranges = pieces(&body);
            let mut stmt = self.db.prepare("SELECT block_id FROM section_blocks WHERE section_id = ?1 ORDER BY position")?;
            let ids: Vec<String> = stmt.query_map([section], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            if ids.len() == ranges.len() { break (ids, ranges) }
            if measured { return Ok(vec![]) }
            // Its text changed where nothing kept its blocks (a build that keeps no ids, with this library open
            // here): they are found again now, as settling finds them.
            self.db.execute("INSERT OR IGNORE INTO temp.wisp_unchecked(section) VALUES (?1)", [section])?;
            self.settle_changes()?;
            measured = true;
        };
        let mut records = self.db.prepare(&format!("SELECT member, agent, at, op FROM changes WHERE entity = 'block' AND entity_id = ?1 AND op IN ('add', 'set') AND aside = 0 AND NOT (op = 'set' AND before IS after) ORDER BY {ORDER}"))?;
        let mut signs = vec![];
        for (block, range) in ids.into_iter().zip(ranges) {
            let rows: Vec<(String, String, String, String)> = records.query_map([&block], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
            let (member, agent, at) = rows.last().map(|(m, a, at, _)| (m.clone(), a.clone(), at.clone())).unwrap_or_default();
            let (writer, writer_agent) = rows.first().filter(|row| row.3 == ADD).map(|(m, a, _, _)| (m.clone(), a.clone())).unwrap_or_default();
            signs.push(Sign { block, range, member, agent, writer, writer_agent, at });
        }
        Ok(signs)
    }

    /// A manuscript's contributions summed per member, and the assistant's per member who asked.
    pub fn contributions(&self, manuscript: &str) -> Result<Contributions> {
        self.settle_changes()?;
        let mut shares: Vec<Share> = vec![];
        fn share<'a>(shares: &'a mut Vec<Share>, member: &str, agent: &str) -> &'a mut Share {
            if let Some(at) = shares.iter().position(|s| s.member == member && s.agent == agent) { return &mut shares[at] }
            shares.push(Share { member: member.into(), agent: agent.into(), ..Default::default() });
            shares.last_mut().unwrap()
        }
        let (mut total, mut unsigned) = (0, 0);
        let sections: Vec<String> = {
            let mut stmt = self.db.prepare("SELECT id FROM manuscript_sections WHERE manuscript_id = ?1 ORDER BY position, id")?;
            stmt.query_map([manuscript], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for section in sections {
            let body: String = self.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [&section], |r| r.get(0))?;
            // The whole text counts, whether or not its blocks are known: what no block names as someone's is nobody's.
            let (whole, _) = crate::manuscript::text_length(&body);
            let mut signed = 0;
            for sign in self.block_signs(&section)? {
                if sign.member.is_empty() { continue }
                let Some(piece) = body.get(sign.range.clone()) else { continue };
                let (length, _) = crate::manuscript::text_length(piece);
                signed += length;
                let held = share(&mut shares, &sign.member, &sign.agent);
                held.standing += length;
                held.blocks += 1;
            }
            total += whole;
            unsigned += whole.saturating_sub(signed);
        }
        // Who began each block, and who changed one another began.
        let mut writers: HashMap<String, (String, String)> = HashMap::new();
        let mut edits: BTreeSet<(String, (String, String))> = BTreeSet::new();
        for change in self.changes_of(manuscript, false)? {
            match (change.entity.as_str(), change.op.as_str()) {
                (BLOCK, ADD) => {
                    // A block is begun once: taking another's new paragraph records its add again, credited to them.
                    if writers.insert(change.entity_id.clone(), (change.member.clone(), change.agent.clone())).is_none() {
                        share(&mut shares, &change.member, &change.agent).wrote += 1;
                    }
                }
                (BLOCK, SET) => {
                    let by = (change.member.clone(), change.agent.clone());
                    // Each block another began counts once for each who changed it.
                    if writers.get(&change.entity_id) != Some(&by) && edits.insert((change.entity_id.clone(), by.clone())) {
                        share(&mut shares, &change.member, &change.agent).edited += 1;
                    }
                    writers.entry(change.entity_id.clone()).or_insert(by);
                }
                (COMMENT, ADD) if change.agent.is_empty() => share(&mut shares, &change.member, "").comments += 1,
                _ => {}
            }
        }
        shares.retain(|s| !s.member.is_empty());
        shares.sort_by(|a, b| a.agent.is_empty().cmp(&b.agent.is_empty()).reverse().then(b.standing.cmp(&a.standing)).then(a.member.cmp(&b.member)));
        Ok(Contributions { members: self.members()?, shares, total, unsigned })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(member: &str, name: &str, device: &str) -> Me {
        Me { member: member.into(), name: name.into(), color: color_for(member).into(), device: device.into() }
    }

    fn store(me: &Me) -> ((), Store) {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-changes-test")).unwrap();
        store.act_as(me).unwrap();
        // The MCP test sets the agent of the whole test process.
        store.set_agent("").unwrap();
        ((), store)
    }

    #[test]
    fn pieces_put_together_are_the_text() {
        for body in ["", "One.", "# Head\nFirst paragraph.\n\nSecond one.\n\n- a\n- b\n\n```\ncode\n```\nlast", "  lead\n\nx  \n"] {
            let joined: String = pieces(body).into_iter().map(|range| &body[range]).collect();
            assert_eq!(joined.trim_start(), body.trim_start(), "{body:?}");
        }
        assert_eq!(pieces("A.\n\nB.").len(), 2);
    }

    #[test]
    fn diff_keeps_edits_adds_and_removes() {
        let old = ["Alpha is first.\n\n", "Beta comes second.\n\n", "Gamma last."];
        assert_eq!(diff(&old, &["Alpha is first.\n\n", "Beta comes second, now longer.\n\n", "Gamma last."]), vec![Step::Keep(0), Step::Edit(1, 1), Step::Keep(2)]);
        assert_eq!(diff(&old, &["Alpha is first.\n\n", "New one.\n\n", "Beta comes second.\n\n", "Gamma last."]), vec![Step::Keep(0), Step::Add(1), Step::Keep(1), Step::Keep(2)]);
        assert_eq!(diff(&old, &["Alpha is first.\n\n", "Gamma last."]), vec![Step::Keep(0), Step::Remove(1), Step::Keep(2)]);
        // A paragraph split in two: the half most like it is it changed, the other is new.
        let split = diff(&["Beta comes second and then goes on for a while."], &["Beta comes second", "and then goes on for a while."]);
        assert_eq!(split.iter().filter(|s| matches!(s, Step::Edit(..))).count(), 1);
        assert_eq!(split.iter().filter(|s| matches!(s, Step::Add(..))).count(), 1);
    }

    #[test]
    fn ids_do_not_collide() {
        let ids: BTreeSet<String> = (0..20000).map(|_| new_id("B")).collect();
        assert_eq!(ids.len(), 20000);
        assert!(new_id("B").len() >= "B-1764300000000-0123456789abcdef".len());
    }

    #[test]
    fn every_write_to_a_manuscript_is_recorded_by_block() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        store.rename_manuscript(&manuscript.id, "Roots").unwrap();
        store.save_section_body(&section, "First paragraph.\n\nSecond paragraph.").unwrap();
        // Typing on in the same block folds into its record.
        store.save_section_body(&section, "First paragraph, longer.\n\nSecond paragraph.").unwrap();
        store.save_section_body(&section, "First paragraph, longer still.\n\nSecond paragraph.").unwrap();
        let changes = store.manuscript_changes(&manuscript.id).unwrap();
        assert!(changes.iter().any(|c| c.entity == MANUSCRIPT && c.op == ADD));
        assert!(changes.iter().any(|c| c.entity == MANUSCRIPT && c.field == "title" && c.after.as_deref() == Some("Roots")));
        assert!(changes.iter().any(|c| c.entity == MANUSCRIPT && c.field == OUTLINE));
        let blocks: Vec<&Change> = changes.iter().filter(|c| c.entity == BLOCK).collect();
        assert_eq!(blocks.len(), 2, "{blocks:#?}");
        assert!(blocks.iter().all(|c| c.op == ADD && c.member == "U-ann" && c.device == "D-1"));
        assert!(blocks.iter().any(|c| c.after.as_deref() == Some("First paragraph, longer still.\n\n")));
        let seqs: BTreeSet<i64> = store.manuscript_changes(&manuscript.id).unwrap().iter().map(|c| c.seq).collect();
        assert_eq!(seqs.len(), changes.len(), "each record has its own number");
        // A comment and its resolution.
        let mut comment = store.add_comment(&manuscript.id, &section, "Second", "Cite this?", "Ann", crate::comment::PERSON).unwrap();
        store.settle_changes().unwrap();
        comment.state = crate::comment::DONE.into();
        store.save_comment(&comment).unwrap();
        let changes = store.manuscript_changes(&manuscript.id).unwrap();
        assert!(changes.iter().any(|c| c.entity == COMMENT && c.op == ADD));
        assert!(changes.iter().any(|c| c.entity == COMMENT && c.field == "state" && c.after.as_deref() == Some(crate::comment::DONE)));
    }

    #[test]
    fn blocks_are_signed_by_who_last_wrote_them() {
        let (ann, ben) = (person("U-ann", "Ann", "D-1"), person("U-ben", "Ben", "D-2"));
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        store.save_section_body(&section, "Ann wrote this.\n\nAnn wrote that too.").unwrap();
        assert_eq!(store.manuscript_people(&manuscript.id).unwrap(), vec!["U-ann"]);
        store.act_as(&ben).unwrap();
        store.save_section_body(&section, "Ann wrote this.\n\nAnn wrote that too, and Ben added to it.\n\nBen's own.").unwrap();
        let signs = store.block_signs(&section).unwrap();
        assert_eq!(signs.iter().map(|s| (s.member.as_str(), s.writer.as_str())).collect::<Vec<_>>(), vec![("U-ann", "U-ann"), ("U-ben", "U-ann"), ("U-ben", "U-ben")]);
        assert_eq!(store.manuscript_people(&manuscript.id).unwrap(), vec!["U-ann", "U-ben"]);
        // The assistant at Ben's asking.
        store.set_agent("claude-sonnet-5-5").unwrap();
        store.save_section_body(&section, "Ann wrote this.\n\nAnn wrote that too, and Ben added to it.\n\nBen's own.\n\nThe assistant's paragraph about roots.").unwrap();
        store.set_agent("").unwrap();
        let last = store.block_signs(&section).unwrap().pop().unwrap();
        assert_eq!((last.member.as_str(), last.agent.as_str()), ("U-ben", "claude-sonnet-5-5"));
        let contributions = store.contributions(&manuscript.id).unwrap();
        let ann_share = contributions.shares.iter().find(|s| s.member == "U-ann" && s.agent.is_empty()).unwrap();
        let ben_share = contributions.shares.iter().find(|s| s.member == "U-ben" && s.agent.is_empty()).unwrap();
        assert_eq!((ann_share.wrote, ann_share.blocks), (2, 1));
        assert_eq!((ben_share.wrote, ben_share.edited, ben_share.blocks), (1, 1, 2));
        assert_eq!(contributions.unsigned, 0);
        let credit = credit_statement(&contributions, "en");
        assert!(credit.contains("Ben: Writing – original draft, Writing – review & editing"), "{credit}");
        assert!(credit.contains("Ann: Writing – original draft"), "{credit}");
        let ai = ai_statement(&contributions, "zh").unwrap();
        assert!(ai.contains("Ben") && ai.contains("claude-sonnet-5-5"), "{ai}");
        assert!(ai_statement(&Contributions::default(), "en").is_none());
    }

    #[test]
    fn the_order_is_the_records_not_the_computers_clocks() {
        let (ann, ben) = (person("U-ann", "Ann", "D-1"), person("U-ben", "Ben", "D-2"));
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        store.save_section_body(&section, "Ann wrote this.").unwrap();
        store.act_as(&ben).unwrap();
        store.save_section_body(&section, "Ann wrote this, and Ben changed it.").unwrap();
        store.settle_changes().unwrap();
        // Both in the same millisecond: Ben's first record on his device has a lower number than Ann's.
        store.db.execute("UPDATE changes SET at = '2026-01-01T00:00:00.000Z'", []).unwrap();
        let signs = store.block_signs(&section).unwrap();
        assert_eq!((signs[0].member.as_str(), signs[0].writer.as_str()), ("U-ben", "U-ann"));
        // Ben's clock an hour behind Ann's: his change, made after hers, still comes after it.
        store.db.execute("UPDATE changes SET at = '2026-01-01T00:00:00.000Z' WHERE device = 'D-1'", []).unwrap();
        store.db.execute("UPDATE changes SET at = '2025-12-31T23:00:00.000Z' WHERE device = 'D-2'", []).unwrap();
        let signs = store.block_signs(&section).unwrap();
        assert_eq!((signs[0].member.as_str(), signs[0].writer.as_str()), ("U-ben", "U-ann"));
        let last = store.manuscript_changes(&manuscript.id).unwrap().into_iter().rfind(|c| c.entity == BLOCK).unwrap();
        assert_eq!(last.member, "U-ben");
        let contributions = store.contributions(&manuscript.id).unwrap();
        assert_eq!(contributions.shares.iter().find(|s| s.member == "U-ben").unwrap().edited, 1);
        // The outline too: the last outline written is the one that stands, whatever its `at` says.
        store.add_section(&manuscript.id, "Outlook", "other").unwrap();
        store.settle_changes().unwrap();
        store.db.execute("UPDATE changes SET at = '2000-01-01T00:00:00.000Z' WHERE field = 'outline' AND clock = (SELECT MAX(clock) FROM changes WHERE field = 'outline')", []).unwrap();
        let outline = recorded_outline(&store.db, &manuscript.id).unwrap().unwrap();
        assert!(outline.contains(&store.manuscript(&manuscript.id).unwrap().unwrap().sections.last().unwrap().id));
    }

    #[test]
    fn a_record_says_what_the_keys_its_words_cite_name_and_a_fold_keeps_both_sides() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        let zhang = |title: &str, doi: &str| crate::model::Paper { title: title.into(), doi: doi.into(), authors: "Zhang, Wei".into(), year: Some(2021), ..Default::default() };
        let roots = store.add_paper(zhang("Roots and water", "10.1000/roots")).unwrap();
        let leaves = store.add_paper(zhang("Leaves and light", "10.1000/leaves")).unwrap();
        store.db.execute("UPDATE papers SET first_seen_at = CASE id WHEN ?1 THEN '2020-01-01T00:00:00.000Z' ELSE '2020-01-02T00:00:00.000Z' END", [&roots.id]).unwrap();
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        store.save_section_body(&section, "Roots [@Zhang2021].\n\nNot a key: @Here, [@Nobody1999].").unwrap();
        let last = |store: &Store| -> Change { store.manuscript_changes(&manuscript.id).unwrap().into_iter().rfind(|c| c.entity == BLOCK).unwrap() };
        let blocks: Vec<Change> = store.manuscript_changes(&manuscript.id).unwrap().into_iter().filter(|c| c.entity == BLOCK).collect();
        assert_eq!(blocks[0].keys, BTreeMap::from([("Zhang2021".to_string(), roots.id.clone())]));
        assert!(blocks[1].keys.is_empty(), "a key that names no paper is not said");
        // Sent, then changed twice in a run: one record, which says what its words before and after cite.
        store.db.execute("UPDATE changes SET sealed = 1", []).unwrap();
        store.save_section_body(&section, "Roots and more [@Zhang2021].\n\nNot a key: @Here, [@Nobody1999].").unwrap();
        store.settle_changes().unwrap();
        store.save_section_body(&section, "Leaves [@Zhang2021b].\n\nNot a key: @Here, [@Nobody1999].").unwrap();
        let folded = last(&store);
        assert_eq!((folded.before.as_deref(), folded.after.as_deref()), (Some("Roots [@Zhang2021].\n\n"), Some("Leaves [@Zhang2021b].\n\n")));
        assert_eq!(folded.keys, BTreeMap::from([("Zhang2021".to_string(), roots.id.clone()), ("Zhang2021b".to_string(), leaves.id.clone())]));
        // A key no longer in its words is no longer said.
        store.save_section_body(&section, "Leaves alone.\n\nNot a key: @Here, [@Nobody1999].").unwrap();
        assert_eq!(last(&store).keys, BTreeMap::from([("Zhang2021".to_string(), roots.id.clone())]));
        // Not shared: nothing kept or held for it.
        let rows: i64 = store.db.query_row("SELECT (SELECT COUNT(*) FROM cite_keys) + (SELECT COUNT(*) FROM cite_held)", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn a_moved_block_stays_its_writers() {
        let (ann, ben) = (person("U-ann", "Ann", "D-1"), person("U-ben", "Ben", "D-2"));
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let (first, second) = (manuscript.sections[0].id.clone(), manuscript.sections[1].id.clone());
        store.save_section_body(&first, "Stays here.\n\nAnn's paragraph that will move.").unwrap();
        store.act_as(&ben).unwrap();
        // Ben cuts it from one section and puts it in the next, in one change.
        let tx = store.db.unchecked_transaction().unwrap();
        tx.execute("UPDATE manuscript_sections SET body = 'Stays here.' WHERE id = ?1", [&first]).unwrap();
        tx.execute("UPDATE manuscript_sections SET body = 'Ann''s paragraph that will move.' WHERE id = ?1", [&second]).unwrap();
        tx.commit().unwrap();
        let signs = store.block_signs(&second).unwrap();
        assert_eq!(signs.len(), 1);
        assert_eq!((signs[0].member.as_str(), signs[0].writer.as_str()), ("U-ann", "U-ann"));
        let changes = store.manuscript_changes(&manuscript.id).unwrap();
        let moved = changes.iter().find(|c| c.op == MOVE).unwrap();
        assert_eq!((moved.member.as_str(), moved.parent.as_str()), ("U-ben", second.as_str()));
    }

    #[test]
    fn sections_split_merged_and_removed_keep_their_text_recorded() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[1].id.clone();
        store.save_section_body(&section, "One.\n\nTwo.\n\nThree.").unwrap();
        let at = "One.\n\n".len();
        let new = store.split_section(&section, at..at, crate::manuscript::Cut::Paragraph).unwrap();
        let signs = store.block_signs(&new.id).unwrap();
        assert!(signs.iter().all(|s| s.writer == "U-ann"), "{signs:#?}");
        store.remove_section(&new.id).unwrap();
        let changes = store.manuscript_changes(&manuscript.id).unwrap();
        let removed = changes.iter().find(|c| c.entity == SECTION && c.op == REMOVE).unwrap();
        assert!(removed.before.as_deref().unwrap().contains("Two."));
        assert!(changes.iter().any(|c| c.field == OUTLINE));
        assert!(store.block_signs(&new.id).unwrap().is_empty());
    }

    #[test]
    fn text_written_before_records_is_unsigned_and_found_again() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[0].id.clone();
        // An older build wrote this: no records.
        store.quietly(|store| { store.save_section_body(&section, "Old one.\n\nOld two.")?; Ok(()) }).unwrap();
        store.save_section_body(&section, "Old one.\n\nOld two, changed.\n\nNew three.").unwrap();
        let signs = store.block_signs(&section).unwrap();
        assert_eq!(signs.iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["", "U-ann", "U-ann"]);
        let contributions = store.contributions(&manuscript.id).unwrap();
        assert!(contributions.unsigned > 0 && contributions.total > contributions.unsigned);
    }

    #[test]
    fn a_member_is_kept_by_the_library() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        assert_eq!(store.members().unwrap(), vec![Member { id: "U-ann".into(), name: "Ann".into(), color: ann.color.clone() }]);
        store.act_as(&Me { name: "Ann Lee".into(), ..ann }).unwrap();
        assert_eq!(store.members().unwrap()[0].name, "Ann Lee");
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-changes-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn on_disk(dir: &std::path::Path, me: &Me) -> Store {
        let mut store = Store::open(dir).unwrap();
        store.act_as(me).unwrap();
        store.set_agent("").unwrap();
        store
    }

    fn block_ids(store: &Store, section: &str) -> Vec<String> {
        store.block_signs(section).unwrap().into_iter().map(|sign| sign.block).collect()
    }

    const OLD: &str = "Roots sense water.\n\nDrought changes branching.\n\nThe question is open.";

    #[test]
    fn a_section_written_before_records_comes_back_as_an_edit() {
        let (ann_me, ben_me) = (person("U-ann", "Ann", "D-1"), person("U-ben", "Ben", "D-2"));
        let (mut ann, mut ben) = (on_disk(&folder("ann"), &ann_me), on_disk(&folder("ben"), &ben_me));
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        // An older build wrote it, and nobody changed it since: no records, no block ids.
        ann.quietly(|store| { store.save_section_body(&intro, OLD)?; Ok(()) }).unwrap();
        let there = folder("files").join("roots.wispms");
        ann.export_manuscript_package(&manuscript.id, &there, false).unwrap();
        ben.take_manuscript_package(&there).unwrap();
        assert_eq!(block_ids(&ben, &intro), block_ids(&ann, &intro), "Ben's copy has Ann's blocks");
        ben.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, as Ben found in rice.\n\nThe question is open.").unwrap();
        let back = folder("files").join("back.wispms");
        ben.export_manuscript_package(&manuscript.id, &back, false).unwrap();
        let taken = ann.take_manuscript_package(&back).unwrap();
        let proposals: Vec<crate::comment::Comment> = ann.comments(&manuscript.id).unwrap().into_iter().filter(|c| c.origin == crate::comment::MEMBER).collect();
        assert_eq!((taken.proposals, proposals.len()), (1, 1), "{proposals:#?}");
        let edit = &proposals[0];
        assert_eq!((edit.proposal.as_str(), edit.quote.as_str(), edit.suggestion.as_str(), edit.member.as_str()), (crate::roundtrip::EDIT, "Drought changes branching.", "Drought changes branching, as Ben found in rice.", "U-ben"));
        // Taken as the window takes it: the block is Ben's, the rest stays nobody's.
        let body: String = ann.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [&intro], |r| r.get(0)).unwrap();
        let range = crate::comment::locate(&body, &edit.quote, None).expect("the quote stands in Ann's text");
        let mut now = body.clone();
        now.replace_range(range, &edit.suggestion);
        ann.credit_proposal(edit).unwrap();
        ann.save_section_body(&intro, &now).unwrap();
        ann.save_comment(&edit.taken()).unwrap();
        let signs = ann.block_signs(&intro).unwrap();
        assert_eq!(signs.iter().map(|s| s.member.as_str()).collect::<Vec<_>>(), vec!["", "U-ben", ""]);
    }

    #[test]
    fn block_ids_given_to_old_text_last() {
        let ann_me = person("U-ann", "Ann", "D-1");
        let dir = folder("stable");
        let mut ann = on_disk(&dir, &ann_me);
        let manuscript = ann.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        ann.quietly(|store| { store.save_section_body(&intro, OLD)?; Ok(()) }).unwrap();
        let first = block_ids(&ann, &intro);
        assert_eq!(first.len(), 3);
        assert_eq!(block_ids(&ann, &intro), first, "read twice, the same ids");
        // Given without a record: the text is nobody's.
        assert!(ann.manuscript_changes(&manuscript.id).unwrap().iter().all(|c| c.entity != BLOCK));
        assert!(ann.block_signs(&intro).unwrap().iter().all(|s| s.member.is_empty() && s.writer.is_empty()));
        drop(ann);
        let ann = on_disk(&dir, &ann_me);
        assert_eq!(block_ids(&ann, &intro), first, "the same ids when the library is opened again");
        drop(ann);
        // An older build adds a paragraph in the middle while this one is closed: the blocks whose words stand keep their ids.
        let raw = rusqlite::Connection::open(dir.join(crate::store::DB_FILE)).unwrap();
        raw.execute("UPDATE manuscript_sections SET body = ?2 WHERE id = ?1", params![intro, "Roots sense water.\n\nA new thought.\n\nDrought changes branching.\n\nThe question is open."]).unwrap();
        drop(raw);
        let mut ann = on_disk(&dir, &ann_me);
        let now = block_ids(&ann, &intro);
        assert_eq!((now.len(), &now[0], &now[2], &now[3]), (4, &first[0], &first[1], &first[2]), "{now:?}");
        assert!(!first.contains(&now[1]));
        // Written quietly while open (changes from elsewhere put in), the same.
        ann.quietly(|store| { store.save_section_body(&intro, "Roots sense water.\n\nThe question is open.")?; Ok(()) }).unwrap();
        assert_eq!(block_ids(&ann, &intro), vec![first[0].clone(), first[2].clone()]);
        // And by an older build while this one has the library open.
        let raw = rusqlite::Connection::open(dir.join(crate::store::DB_FILE)).unwrap();
        raw.execute("UPDATE manuscript_sections SET body = ?2 WHERE id = ?1", params![intro, OLD]).unwrap();
        let again = block_ids(&ann, &intro);
        assert_eq!((again.len(), &again[0], &again[2]), (3, &first[0], &first[2]), "{again:?}");
        assert_eq!(block_ids(&ann, &intro), again);
        assert!(ann.manuscript_changes(&manuscript.id).unwrap().iter().all(|c| c.entity != BLOCK));
    }

    #[test]
    fn two_processes_give_old_text_one_set_of_ids() {
        let ann_me = person("U-ann", "Ann", "D-1");
        let dir = folder("two");
        let (manuscript, sections) = {
            let mut ann = on_disk(&dir, &ann_me);
            let manuscript = ann.create_manuscript("Roots", "en").unwrap();
            let sections: Vec<String> = manuscript.sections.iter().map(|s| s.id.clone()).collect();
            ann.quietly(|store| { for section in &sections { store.save_section_body(section, OLD)?; } Ok(()) }).unwrap();
            (manuscript.id, sections)
        };
        // Two stores opened on the file before either gave the text ids, both reading at once.
        let stores: Vec<Store> = (0..2).map(|_| Store::open(&dir).unwrap()).collect();
        let barrier = std::sync::Barrier::new(stores.len());
        let seen: Vec<Vec<Vec<String>>> = std::thread::scope(|scope| {
            let running: Vec<_> = stores.into_iter().map(|store| {
                let (barrier, sections) = (&barrier, &sections);
                scope.spawn(move || {
                    barrier.wait();
                    sections.iter().map(|section| block_ids(&store, section)).collect::<Vec<_>>()
                })
            }).collect();
            running.into_iter().map(|one| one.join().unwrap()).collect()
        });
        assert_eq!(seen[0], seen[1]);
        assert!(seen[0].iter().all(|ids| ids.len() == 3), "{seen:?}");
        let ann = on_disk(&dir, &ann_me);
        let rows: i64 = ann.db.query_row("SELECT count(*) FROM section_blocks", [], |r| r.get(0)).unwrap();
        assert_eq!(rows as usize, 3 * sections.len());
        assert_eq!(sections.iter().map(|section| block_ids(&ann, section)).collect::<Vec<_>>(), seen[0]);
        assert!(ann.manuscript_changes(&manuscript).unwrap().iter().all(|c| c.entity != BLOCK));
    }

    #[test]
    fn the_assistants_share_is_of_the_whole_text() {
        let ann = person("U-ann", "Ann", "D-1");
        let (_dir, mut store) = store(&ann);
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let (first, second) = (manuscript.sections[0].id.clone(), manuscript.sections[1].id.clone());
        let old: String = (0..10).map(|n| format!("Old paragraph number {n} with quite a few words in it to make it long enough to count.")).collect::<Vec<_>>().join("\n\n");
        store.quietly(|store| { store.save_section_body(&first, &old)?; Ok(()) }).unwrap();
        store.set_agent("claude-sonnet-5-5").unwrap();
        let new = "One short paragraph by the assistant.";
        store.save_section_body(&second, new).unwrap();
        store.set_agent("").unwrap();
        let contributions = store.contributions(&manuscript.id).unwrap();
        let (old_length, new_length) = (crate::manuscript::text_length(&old).0, crate::manuscript::text_length(new).0);
        assert_eq!((contributions.total, contributions.unsigned), (old_length + new_length, old_length));
        let standing: usize = contributions.shares.iter().map(|share| share.standing).sum();
        assert_eq!(standing + contributions.unsigned, contributions.total);
        let ai = ai_statement(&contributions, "en").unwrap();
        let percent = (new_length * 100 + contributions.total / 2) / contributions.total;
        assert!(percent < 10 && ai.contains(&format!("about {percent}% of the text")), "{ai}");
        // A section whose ids no longer match its blocks (a row too many) still counts whole.
        store.db.execute("INSERT INTO section_blocks(section_id, position, block_id, hash) VALUES (?1, 99, 'B-stray', '')", [&first]).unwrap();
        let again = store.contributions(&manuscript.id).unwrap();
        assert_eq!((again.total, again.unsigned), (contributions.total, contributions.unsigned));
    }

    #[test]
    fn each_model_is_named_once() {
        let member = |id: &str, name: &str| Member { id: id.into(), name: name.into(), color: String::new() };
        let contributions = Contributions {
            members: vec![member("a", "Ann"), member("b", "Ben"), member("c", "Cy")],
            shares: vec![
                Share { member: "a".into(), agent: "claude-sonnet-5-5".into(), standing: 300, blocks: 3, wrote: 3, ..Default::default() },
                Share { member: "b".into(), agent: "gpt-6.1".into(), standing: 200, blocks: 2, wrote: 2, ..Default::default() },
                Share { member: "c".into(), agent: "claude-sonnet-5-5".into(), standing: 100, blocks: 1, wrote: 1, ..Default::default() },
            ],
            total: 1000,
            unsigned: 0,
        };
        let ai = ai_statement(&contributions, "en").unwrap();
        assert_eq!(ai.matches("claude-sonnet-5-5").count(), 1, "{ai}");
        assert!(ai.contains("(claude-sonnet-5-5, gpt-6.1)") && ai.contains("Ann, Ben, Cy") && ai.contains("about 60%"), "{ai}");
        let zh = ai_statement(&contributions, "zh").unwrap();
        assert!(zh.contains("（claude-sonnet-5-5、gpt-6.1）"), "{zh}");
    }
}
