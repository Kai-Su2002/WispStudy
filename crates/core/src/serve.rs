//! `wisp serve`: a group's own server. One machine holds the central library and answers members, each with a
//! token of their own; every member keeps their own copy and works offline. The server puts the change records
//! in one order (`serve_log`) and hands each member what they lack: the record and the replay of `share.rs`
//! over another carrier.
//!
//! The protocol is JSON over HTTP, `PROTOCOL` in a `Wisp-Protocol` header both ways; a client or server of another
//! protocol is answered plainly (426 and a sentence), never half understood. A record of a newer form is refused.
//!
//! - `GET  /v1/hello`: the protocol, the library's name, and who the token is (name, role).
//! - `POST /v1/push` `{member, device, records}` (writers): records are put in the central library as a folder's
//!   are, in order per device; a device is the first member's who sends its records, and no other member's after.
//!   The answer says how far each device (`device` too) is held, and which records clash: held here otherwise
//!   under the same number, or of a device not the sender's to write under. A device that clashes is not put in.
//! - `GET  /v1/pull?after=n`: the records after number `n` in the server's order, with the members.
//! - `GET` / `PUT /v1/files/<sha256>.<ext>`: a file or a picture by its bytes (a `PUT` whose bytes are not that
//!   hash is refused).
//! - `POST /v1/presence` `{manuscript, section}` and `GET /v1/presence`: who is writing in which section
//!   now (`PRESENT_SECS`), never where a cursor is.
//!
//! Roles: the owner (makes tokens, writes), writers, readers (pull, files, presence). Tokens live in a file beside
//! the settings (`TOKENS_FILE`) as their SHA-256 only: never in the library, a record, a log or an exported file.

use crate::changes::{self, Change, FIGURE, FILE, Member};
use crate::share::{self, Synced};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The protocol a client and a server speak; one of another number is refused, not guessed at.
pub const PROTOCOL: u32 = 1;
pub const PROTOCOL_HEADER: &str = "Wisp-Protocol";
/// The file beside `settings.json` that holds the server's tokens, as hashes.
pub const TOKENS_FILE: &str = "serve-tokens.json";
/// How long a member stays shown in a section after they last said they were writing there, in seconds.
pub const PRESENT_SECS: i64 = 90;
/// How many records one pull hands over at the most.
const PAGE: i64 = 2000;
/// How many bytes of the operating system's randomness a token carries: 192 bits.
const TOKEN_BYTES: usize = 24;
const _: () = assert!(TOKEN_BYTES * 8 >= 128, "a token carries at least 128 bits");
/// The most a request's body carries (`Server::body_limit`): any request but the two below, a reader's included,
/// says little more than where its sender writes.
pub const SMALL_BODY: usize = 64 << 10;
/// A writer's file: a paper's full text is the largest thing sent.
pub const FILE_BODY: usize = 512 << 20;
/// A writer's push: the first round of a large library sends every record of it at once, so until a push is paged
/// it may be as large as anything sent was before there were bounds.
pub const PUSH_BODY: usize = FILE_BODY;

pub const OWNER: &str = "owner";
pub const WRITER: &str = "writer";
pub const READER: &str = "reader";

pub(crate) const SCHEMA: &str = r#"
-- The server's one order of the records it holds (`wisp serve`).
CREATE TABLE IF NOT EXISTS serve_log (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    device TEXT NOT NULL,
    seq INTEGER NOT NULL,
    UNIQUE (device, seq)
);
-- Whose each device is on the server: the member who first sent its records.
CREATE TABLE IF NOT EXISTS serve_devices (
    device TEXT PRIMARY KEY NOT NULL,
    member TEXT NOT NULL
);
-- The server this library keeps in step with, as a client: its address and how far its order was taken.
CREATE TABLE IF NOT EXISTS serve_link (
    url TEXT PRIMARY KEY NOT NULL,
    pulled INTEGER NOT NULL DEFAULT 0,
    joined_at TEXT NOT NULL
);
"#;

/// One token, as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Grant {
    /// SHA-256 of the token.
    pub hash: String,
    pub name: String,
    pub role: String,
    /// The member id the token's holder writes as, once they wrote.
    pub member: String,
    pub made_at: String,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hashed(token: &str) -> String {
    hex(&Sha256::digest(token.trim().as_bytes()))
}

pub fn read_grants(path: &Path) -> Result<Vec<Grant>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} 读不出来", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(err) => Err(err.into()),
    }
}

fn write_grants(path: &Path, grants: &[Grant]) -> Result<()> {
    share::write_whole(path, &serde_json::to_vec_pretty(grants)?)
}

/// A token nobody has yet.
pub(crate) fn new_token() -> Result<String> {
    // The operating system's own source of randomness: nothing made before a token, ids included, says what it is.
    let mut random = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut random).map_err(|e| anyhow!("无法生成随机数：{e}"))?;
    Ok(format!("wisp_{}", hex(&random)))
}

/// A new token for `name` with `role`, kept as its hash; the token itself is shown once, here, and never again.
pub fn make_token(path: &Path, name: &str, role: &str) -> Result<String> {
    if ![OWNER, WRITER, READER].contains(&role) { bail!("角色只能是 owner、writer 或 reader。") }
    if name.trim().is_empty() { bail!("请写上令牌给谁用。") }
    let token = new_token()?;
    let mut grants = read_grants(path)?;
    grants.push(Grant { hash: hashed(&token), name: name.trim().to_string(), role: role.into(), member: String::new(), made_at: now_iso() });
    write_grants(path, &grants)?;
    Ok(token)
}

/// Take a token back: its holder is answered as nobody from now on.
pub fn revoke(path: &Path, name: &str) -> Result<usize> {
    let mut grants = read_grants(path)?;
    let before = grants.len();
    grants.retain(|grant| grant.name != name.trim());
    write_grants(path, &grants)?;
    Ok(before - grants.len())
}

/// A request as the listener hands it over.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// The bearer token; never written anywhere.
    pub token: String,
    pub protocol: Option<u32>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: Value) -> Response {
        Response { status, content_type: "application/json; charset=utf-8", body: value.to_string().into_bytes() }
    }

    fn said(status: u16, sentence: &str) -> Response {
        Response::json(status, json!({ "error": sentence }))
    }
}

/// Who is writing where, as the server last heard.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Presence {
    pub member: String,
    pub name: String,
    pub color: String,
    pub manuscript: String,
    pub section: String,
    pub at: String,
    /// The hash of the token that said it: the one token that may replace or clear it. Never sent.
    #[serde(skip)]
    said_by: String,
}

/// The server: the central library, where its tokens are, and who is writing where.
pub struct Server {
    pub library: PathBuf,
    pub tokens: PathBuf,
    presence: Mutex<Vec<Presence>>,
    /// One request writes the library at a time.
    writing: Mutex<()>,
}

fn seconds_since(at: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(at).map(|at| (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_seconds()).unwrap_or(i64::MAX)
}

/// The directory of a library whose `files/` holds what a server or a client was handed by bytes.
pub fn files_dir(library: &Path) -> PathBuf {
    library.join(".serve-files")
}

impl Server {
    pub fn new(library: &Path, tokens: &Path) -> Server {
        Server { library: library.to_path_buf(), tokens: tokens.to_path_buf(), presence: Mutex::new(vec![]), writing: Mutex::new(()) }
    }

    /// The most a body may carry for `grant` at `method path`: a writer's push and file are the large ones.
    pub fn body_limit(grant: &Grant, method: &str, path: &str) -> usize {
        let writes = grant.role == OWNER || grant.role == WRITER;
        match (method, path) {
            ("POST", "/v1/push") if writes => PUSH_BODY,
            ("PUT", path) if writes && path.starts_with("/v1/files/") => FILE_BODY,
            _ => SMALL_BODY,
        }
    }

    /// Whether the body of a request is read, from its head alone (`head`, its body not read; `length` as its
    /// `Content-Length` says): the protocol and the token checked as `handle` checks them, then the length against
    /// `body_limit`. An `Err` is the answer to give at once, the body unread: nobody without a valid token makes the
    /// server read or hold a byte of a body.
    pub fn admit(&self, head: &Request, length: usize) -> Result<(), Response> {
        let grant = self.granted(head)?;
        let most = Server::body_limit(&grant, &head.method, &head.path);
        if length <= most { return Ok(()) }
        let writing = (head.method == "POST" && head.path == "/v1/push") || (head.method == "PUT" && head.path.starts_with("/v1/files/"));
        if writing && grant.role != OWNER && grant.role != WRITER { return Err(Response::said(403, "这个令牌只能读，不能写：请向服务器的主人要一个能写的令牌。")) }
        let bound = if most >= 1 << 20 { format!("{} MB", most >> 20) } else { format!("{} KB", most >> 10) };
        Err(Response::said(413, &format!("请求太大：这个服务器一次最多收 {bound}，这是服务器定的上限。")))
    }

    /// The grant of a request's token, or the answer that refuses it: another protocol first, then no token or a
    /// wrong one.
    fn granted(&self, request: &Request) -> Result<Grant, Response> {
        if request.protocol.is_some_and(|p| p != PROTOCOL) {
            return Err(Response::said(426, &format!("这个服务器用的是 Wisp Study 同步协议第 {PROTOCOL} 版，和你的 Wisp Study（第 {} 版）不同：请先把两边升级到同一个版本。", request.protocol.unwrap_or(0))));
        }
        let grants = read_grants(&self.tokens).map_err(|error| Response::said(500, &format!("{error:#}")))?;
        grants.into_iter().find(|grant| !request.token.is_empty() && grant.hash == hashed(&request.token)).ok_or_else(|| Response::said(401, "这个令牌不对，或已被收回：请向服务器的主人要一个。"))
    }

    /// The name and colour the central library knows `member` by (`bind` keeps them as the member last pushed),
    /// read on a connection of its own without the writing lock (a read in WAL does not wait for a push), and
    /// never making a database where there is none.
    fn known_as(&self, member: &str) -> Option<(String, String)> {
        let db = rusqlite::Connection::open_with_flags(self.library.join(crate::store::DB_FILE), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
        db.busy_timeout(std::time::Duration::from_secs(5)).ok()?;
        db.query_row("SELECT name, color FROM members WHERE id = ?1", [member], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok()?
    }

    pub fn handle(&self, request: &Request) -> Response {
        let grant = match self.granted(request) {
            Ok(grant) => grant,
            Err(refused) => return refused,
        };
        match self.answer(request, &grant) {
            Ok(response) => response,
            Err(error) => Response::said(400, &format!("{error:#}")),
        }
    }

    fn answer(&self, request: &Request, grant: &Grant) -> Result<Response> {
        let writes = grant.role == OWNER || grant.role == WRITER;
        // Only what is posted is JSON: a file put is its own bytes (a PDF, a picture).
        let body: Value = if request.method != "POST" || request.body.is_empty() { Value::Null } else { serde_json::from_slice(&request.body).map_err(|_| anyhow!("请求的内容不是 JSON。"))? };
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/v1/hello") => {
                let name = std::fs::read(self.library.join(crate::libraries::INFO_FILE)).ok().and_then(|bytes| serde_json::from_slice::<crate::libraries::LibraryInfo>(&bytes).ok()).map(|info| info.name).unwrap_or_default();
                Ok(Response::json(200, json!({ "protocol": PROTOCOL, "app": env!("CARGO_PKG_VERSION"), "library": name, "name": grant.name, "role": grant.role, "format": changes::FORMAT })))
            }
            ("POST", "/v1/push") => {
                if !writes { return Ok(Response::said(403, "这个令牌只能读，不能写：请向服务器的主人要一个能写的令牌。")) }
                let member: Member = serde_json::from_value(body["member"].clone()).unwrap_or_default();
                let records: Vec<Change> = serde_json::from_value(body["records"].clone()).map_err(|_| anyhow!("记录读不出来。"))?;
                if records.iter().any(|change| !changes::readable(change)) { bail!("有记录由更新版本的 Wisp Study 写成，这个服务器读不了：请先升级服务器。") }
                let named = body["device"].as_str().unwrap_or_default().to_string();
                let _held = self.writing.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                let mut store = Store::open(&self.library)?;
                // Another copy of a member's computer writes under the same device id (its settings or library
                // copied, a backup restored): none of that device's records go in, and the sender takes its own.
                let clashed = clashing(&store, &member, &records)?;
                let records: Vec<Change> = records.into_iter().filter(|c| !clashed.contains_key(&c.device)).collect();
                self.bind(&mut store, grant, &member, &records)?;
                let mut devices: BTreeSet<String> = records.iter().map(|c| c.device.clone()).collect();
                let names: HashMap<String, String> = store.members()?.into_iter().map(|m| (m.id, m.name)).collect();
                let replayed = store.replay(records, &devices, &files_dir(&self.library), &names)?;
                store.log_records()?;
                // How far each device's records are on the server now: the client sends again what is past that, and
                // finds out when the server holds more under its own id than it does. One that waits here
                // (`share_waiting`) or was refused for what it names (`share_refused`) is held too: sent again every
                // round, it would wait or be refused again.
                devices.extend(clashed.keys().cloned());
                if !named.is_empty() { devices.insert(named); }
                let mut held = serde_json::Map::new();
                for device in &devices {
                    let upto: i64 = store.db.query_row("SELECT COALESCE(MAX(seq), 0) FROM (SELECT seq FROM changes WHERE device = ?1 UNION ALL SELECT seq FROM share_waiting WHERE device = ?1 UNION ALL SELECT seq FROM share_refused WHERE device = ?1)", [device], |r| r.get(0))?;
                    held.insert(device.clone(), json!(upto));
                }
                Ok(Response::json(200, json!({ "accepted": replayed.received, "waiting": replayed.waiting, "proposals": replayed.proposals, "held": held, "clashed": clashed })))
            }
            ("GET", "/v1/pull") => {
                let after: i64 = request.query.split('&').find_map(|pair| pair.strip_prefix("after=")).and_then(|n| n.parse().ok()).unwrap_or(0);
                let _held = self.writing.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                let store = Store::open(&self.library)?;
                store.log_records()?;
                self.keep_files(&store)?;
                let mut stmt = store.db.prepare(&format!("SELECT l.n, {} FROM serve_log l JOIN changes c ON c.device = l.device AND c.seq = l.seq WHERE l.n > ?1 ORDER BY l.n LIMIT ?2", changes::CHANGE_COLUMNS.split(", ").map(|c| format!("c.{c}")).collect::<Vec<_>>().join(", ")))?;
                let rows: Vec<(i64, Change)> = stmt.query_map(params![after, PAGE], |r| Ok((r.get(0)?, Change { device: r.get(1)?, seq: r.get(2)?, member: r.get(3)?, agent: r.get(4)?, at: r.get(5)?, format: r.get(6)?, entity: r.get(7)?, entity_id: r.get(8)?, op: r.get(9)?, field: r.get(10)?, parent: r.get(11)?, manuscript: r.get(12)?, place: r.get(13)?, before: r.get(14)?, after: r.get(15)?, clock: r.get(16)?, keys: changes::keys_read(&r.get::<_, String>(17)?) })))?.collect::<rusqlite::Result<_>>()?;
                let next = rows.last().map_or(after, |(n, _)| *n);
                let more: bool = store.db.query_row("SELECT EXISTS(SELECT 1 FROM serve_log WHERE n > ?1)", [next], |r| r.get(0))?;
                Ok(Response::json(200, json!({ "records": rows.into_iter().map(|(_, c)| c).collect::<Vec<_>>(), "next": next, "more": more, "members": store.members()? })))
            }
            ("POST", "/v1/presence") => {
                let said: Member = serde_json::from_value(body["member"].clone()).unwrap_or_default();
                // A token says where its own holder is, never who that is: once it wrote, it is that member's, shown
                // as the central library knows them; before (a reader never writes), as the owner named the token,
                // and as no member another token is. A name or colour in the request is not taken.
                let me = if !grant.member.is_empty() {
                    if !said.id.is_empty() && said.id != grant.member { return Ok(Response::said(403, "这个令牌属于另一位成员，不能用来说别人在写哪一节。")) }
                    let (name, color) = self.known_as(&grant.member).unwrap_or_default();
                    Member { id: grant.member.clone(), name: if name.trim().is_empty() { grant.name.clone() } else { name }, color: if color.is_empty() { changes::color_for(&grant.member).into() } else { color } }
                } else {
                    let taken = !said.id.is_empty() && read_grants(&self.tokens)?.iter().any(|g| g.hash != grant.hash && g.member == said.id);
                    Member { id: if taken { String::new() } else { said.id }, name: grant.name.clone(), color: changes::color_for(&grant.hash).into() }
                };
                let mut presence = self.presence.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                // Each token's word replaces its own last one, never another token's.
                presence.retain(|p| p.said_by != grant.hash && seconds_since(&p.at) < PRESENT_SECS);
                let section = body["section"].as_str().unwrap_or_default().to_string();
                if !section.is_empty() {
                    presence.push(Presence { member: me.id, name: me.name, color: me.color, manuscript: body["manuscript"].as_str().unwrap_or_default().into(), section, at: now_iso(), said_by: grant.hash.clone() });
                }
                let others: Vec<&Presence> = presence.iter().filter(|p| p.said_by != grant.hash).collect();
                Ok(Response::json(200, json!({ "present": others })))
            }
            ("GET", "/v1/presence") => {
                let presence = self.presence.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                let now: Vec<&Presence> = presence.iter().filter(|p| seconds_since(&p.at) < PRESENT_SECS).collect();
                Ok(Response::json(200, json!({ "present": now })))
            }
            (method, path) if path.starts_with("/v1/files/") => {
                let name = &path["/v1/files/".len()..];
                let sha = name.split('.').next().unwrap_or_default();
                if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) || name.contains('/') || name.contains("..") { bail!("文件名不对。") }
                let place = files_dir(&self.library).join(share::FILES).join(name);
                match method {
                    "GET" => Ok(match std::fs::read(&place) {
                        Ok(bytes) => Response { status: 200, content_type: "application/octet-stream", body: bytes },
                        Err(_) => Response::said(404, "服务器上还没有这个文件。"),
                    }),
                    "PUT" if writes => {
                        let got: String = Sha256::digest(&request.body).iter().map(|b| format!("{b:02x}")).collect();
                        if got != sha { bail!("文件的内容和它的名字对不上，没有收下。") }
                        if !place.exists() { share::write_whole(&place, &request.body)? }
                        Ok(Response::json(200, json!({ "kept": true })))
                    }
                    "PUT" => Ok(Response::said(403, "这个令牌只能读，不能写。")),
                    _ => Ok(Response::said(405, "不支持这种请求。")),
                }
            }
            _ => Ok(Response::said(404, "没有这个地址。")),
        }
    }

    /// The devices of the records sent are the sender's: one already another member's refuses the whole push.
    fn bind(&self, store: &mut Store, grant: &Grant, member: &Member, records: &[Change]) -> Result<()> {
        if member.id.is_empty() { bail!("请求里没有说是谁。") }
        // A token writes as one member: the first it wrote as.
        if !grant.member.is_empty() && grant.member != member.id { bail!("这个令牌属于另一位成员，不能用来以「{}」的身份写。", member.name) }
        if grant.member.is_empty() {
            let mut grants = read_grants(&self.tokens)?;
            if let Some(held) = grants.iter_mut().find(|g| g.hash == grant.hash) { held.member = member.id.clone() }
            write_grants(&self.tokens, &grants)?;
        }
        for device in records.iter().map(|c| c.device.as_str()).collect::<BTreeSet<_>>() {
            let owner: Option<String> = store.db.query_row("SELECT member FROM serve_devices WHERE device = ?1", [device], |r| r.get(0)).optional()?;
            match owner {
                Some(owner) if owner != member.id => bail!("设备 {device} 的记录属于另一位成员，不能由「{}」发来。", member.name),
                Some(_) => {}
                None => { store.db.execute("INSERT INTO serve_devices(device, member) VALUES (?1, ?2)", params![device, member.id])?; }
            }
        }
        store.db.execute("INSERT INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color", params![member.id, member.name, member.color, now_iso()])?;
        Ok(())
    }

    /// The files and pictures the records name, kept by their bytes where members fetch them.
    fn keep_files(&self, store: &Store) -> Result<()> {
        let mut stmt = store.db.prepare("SELECT entity, entity_id, after FROM changes WHERE entity IN ('file', 'figure') AND op = 'add'")?;
        let rows: Vec<(String, String, Option<String>)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        for (entity, id, after) in rows {
            let row: Value = after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
            let sha = row["sha256"].as_str().unwrap_or_default();
            let ext = if entity == FILE { row["format"].as_str() } else { row["ext"].as_str() }.unwrap_or_default();
            let Some(name) = share::file_name(sha, ext) else { continue };
            let place = files_dir(&self.library).join(share::FILES).join(name);
            if place.exists() { continue }
            let table = if entity == FIGURE { "figures" } else { "resources" };
            let local: Option<String> = store.db.query_row(&format!("SELECT local_path FROM {table} WHERE id = ?1"), [&id], |r| r.get(0)).optional()?;
            if let Some(local) = local && let Ok(bytes) = std::fs::read(store.root().join(local.replace('/', std::path::MAIN_SEPARATOR_STR))) { share::write_whole(&place, &bytes)? }
        }
        Ok(())
    }
}

/// The records sent whose device is not the sender's to write under, by device: the numbers the server holds other
/// records under (another copy writes under that id), or all of them when the device is another member's or the
/// server's own (its owner writes in the central library directly, never through a push).
fn clashing(store: &Store, member: &Member, records: &[Change]) -> Result<BTreeMap<String, Vec<i64>>> {
    let mut clashed: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for change in records {
        let owner: Option<String> = store.db.query_row("SELECT member FROM serve_devices WHERE device = ?1", [&change.device], |r| r.get(0)).optional()?;
        let not_theirs = (!store.me().device.is_empty() && change.device == store.me().device) || owner.is_some_and(|owner| owner != member.id);
        let held: Option<Change> = store.db.query_row(&format!("SELECT {} FROM changes WHERE device = ?1 AND seq = ?2", changes::CHANGE_COLUMNS), params![change.device, change.seq], share::read_change).optional()?;
        if not_theirs || held.is_some_and(|held| held != *change) { clashed.entry(change.device.clone()).or_default().push(change.seq) }
    }
    Ok(clashed)
}

impl Store {
    /// Every record held that the server's order has not got yet, put at its end, and sealed with it in one
    /// IMMEDIATE transaction (which every settling waits for): a member may take it from now on, so nothing more is
    /// folded into it, and what the owner writes next in the same paragraph is a record of its own.
    pub(crate) fn log_records(&self) -> Result<()> {
        self.settle_changes()?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        tx.execute("INSERT OR IGNORE INTO serve_log(device, seq) SELECT device, seq FROM changes WHERE (device, seq) NOT IN (SELECT device, seq FROM serve_log) ORDER BY rowid", [])?;
        tx.execute("UPDATE changes SET sealed = 1 WHERE sealed = 0", [])?;
        tx.commit()?;
        Ok(())
    }
}

/// How a client reaches its server: HTTP in `wisp_net`, the server itself in a test.
pub trait Carrier {
    /// `GET` of a path, the JSON answer; an answer with an `error` is an error with its sentence.
    fn get(&self, path: &str) -> Result<Value>;
    fn post(&self, path: &str, body: &Value) -> Result<Value>;
    fn get_bytes(&self, path: &str) -> Result<Option<Vec<u8>>>;
    fn put_bytes(&self, path: &str, bytes: &[u8]) -> Result<()>;
}

/// The answer of a server as a client reads it: its own sentence when it refused.
pub fn answered(status: u16, body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let said = value["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("服务器回答 HTTP {status}。"));
        bail!(said)
    }
    Ok(value)
}

/// What a round with the server did, and who is writing where.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub synced: Synced,
    pub present: Vec<Presence>,
}

impl Store {
    /// The server this library keeps in step with, as a client.
    pub fn server(&self) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT url FROM serve_link LIMIT 1", [], |r| r.get(0)).optional()?)
    }

    /// Keep this library in step with the server at `url` (reached through `carrier`): its protocol is checked,
    /// everything the library held before it kept records is recorded once as nobody's, and one round is run.
    pub fn connect_server(&mut self, url: &str, carrier: &dyn Carrier) -> Result<(Value, Round)> {
        let hello = carrier.get("/v1/hello")?;
        if hello["protocol"].as_u64() != Some(PROTOCOL as u64) { bail!("服务器用的同步协议（第 {} 版）和这里（第 {PROTOCOL} 版）不同：请先把两边升级到同一个版本。", hello["protocol"]) }
        if self.share()?.is_some() { bail!("这个文献库已经和一个共享文件夹同步；先停止那个共享，再连服务器。") }
        self.db.execute("DELETE FROM serve_link", [])?;
        self.db.execute("INSERT INTO serve_link(url, pulled, joined_at) VALUES (?1, 0, ?2)", params![url.trim_end_matches('/'), now_iso()])?;
        self.own_device()?;
        self.record_everything()?;
        let device = self.me().device.clone();
        let mut round = self.sync_server(carrier, None)?;
        // The round that joins says when this library took a device id of its own in it.
        if self.me().device != device && !round.synced.refused.as_deref().is_some_and(|said| said.contains(share::RENEWED)) { round.synced.refused = share::told(Some(share::RENEWED.into()), round.synced.refused.take()) }
        Ok((hello, round))
    }

    pub fn leave_server(&mut self) -> Result<()> {
        self.db.execute("DELETE FROM serve_link", [])?;
        Ok(())
    }

    /// What a push's answer says of this copy's device id: `None` when the server holds under it nothing but what
    /// this copy holds. Else another copy writes under it (records of this push held otherwise there, or more
    /// held there than here), and these are the numbers of this copy's records the server holds as they are here:
    /// those it took before (up to `upto`) and those of this push it held already, not otherwise.
    fn server_clash(&self, answer: &Value, upto: i64, going: &[Change]) -> Result<Option<BTreeSet<i64>>> {
        let device = &self.me().device;
        let clashed: BTreeSet<i64> = answer["clashed"][device].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        let held = answer["held"][device].as_i64().unwrap_or(0);
        let ours: i64 = self.db.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE device = ?1", [device], |r| r.get(0))?;
        if clashed.is_empty() && held <= ours { return Ok(None) }
        Ok(Some((1..=upto.min(held)).chain(going.iter().map(|c| c.seq).filter(|seq| *seq <= held && !clashed.contains(seq))).collect()))
    }

    /// One round with the server: the files the records name sent, then the records the server lacks, then the
    /// server's order taken from where it was left, its files fetched. `writing` is the section this person writes
    /// in now (manuscript, section), said to the others; the answer says who else is writing where.
    pub fn sync_server(&mut self, carrier: &dyn Carrier, writing: Option<(&str, &str)>) -> Result<Round> {
        let url = self.server()?.ok_or_else(|| anyhow!("这个文献库没有连服务器。"))?;
        let sent_key = format!("server:{url}");
        let mut synced = Synced::default();
        self.settle_changes()?;
        self.own_device()?;
        let readers = carrier.get("/v1/hello")?;
        let writes = readers["role"].as_str().is_some_and(|role| role == OWNER || role == WRITER);
        synced.role = readers["role"].as_str().unwrap_or_default().to_string();
        // A reader's own changes stay on this computer: said, so nobody takes them for sent.
        if !writes {
            let device = self.me().device.clone();
            let pushed: i64 = self.db.query_row("SELECT COALESCE(MAX(upto), 0) FROM share_sent WHERE share_id = ?1 AND device = ?2", params![sent_key, device], |r| r.get(0))?;
            synced.kept = self.db.query_row("SELECT count(*) FROM changes WHERE device = ?1 AND seq > ?2", params![device, pushed], |r| r.get::<_, i64>(0))? as usize;
        }
        // A writer pushes every round, nothing new or not, so that it hears how far the server holds its device.
        // Twice at the most: a push that finds another copy writing under this one's device id has this copy take
        // an id of its own (`renew_device`) and push again.
        for _ in 0..2 {
            if !writes { break }
            let me = self.me().clone();
            let member = Member { id: me.member.clone(), name: me.name.clone(), color: me.color.clone() };
            // Read and sealed at once, before anything goes: what goes is what stays here.
            let (pushed, going) = self.outgoing(&sent_key, &BTreeMap::new(), Some(&me.device))?;
            for change in going.iter() {
                // The name every copy knows the file by (`share::named_file`): none for a record that adds no file.
                let Some(name) = share::named_file(change) else { continue };
                let table = if change.entity == FIGURE { "figures" } else { "resources" };
                let local: Option<String> = self.db.query_row(&format!("SELECT local_path FROM {table} WHERE id = ?1"), [&change.entity_id], |r| r.get(0)).optional()?;
                let Some(local) = local else { continue };
                let Ok(bytes) = std::fs::read(self.root().join(local.replace('/', std::path::MAIN_SEPARATOR_STR))) else { continue };
                carrier.put_bytes(&format!("/v1/files/{name}"), &bytes)?;
                synced.files_sent += 1;
            }
            let answer = carrier.post("/v1/push", &json!({ "member": member, "device": me.device, "records": going }))?;
            if let Some(agreed) = self.server_clash(&answer, pushed.get(&me.device).copied().unwrap_or(0), &going)? {
                self.renew_device(&agreed)?;
                synced.refused = Some(share::RENEWED.into());
                continue;
            }
            synced.sent = answer["accepted"].as_u64().unwrap_or(0) as usize;
            if let Some(held) = answer["held"].as_object() {
                for (device, upto) in held {
                    self.db.execute("INSERT INTO share_sent(share_id, device, upto) VALUES (?1, ?2, ?3) ON CONFLICT(share_id, device) DO UPDATE SET upto = MAX(upto, excluded.upto)", params![sent_key, device, upto.as_i64().unwrap_or(0)])?;
                }
            }
            break;
        }
        let me = self.me().clone();
        let member = Member { id: me.member.clone(), name: me.name.clone(), color: me.color.clone() };
        // The server's order, page by page.
        let mut pulled: i64 = self.db.query_row("SELECT pulled FROM serve_link WHERE url = ?1", [&url], |r| r.get(0))?;
        let mut records: Vec<Change> = vec![];
        let mut names: HashMap<String, String> = self.members()?.into_iter().map(|m| (m.id, m.name)).collect();
        loop {
            let page = carrier.get(&format!("/v1/pull?after={pulled}"))?;
            for theirs in page["members"].as_array().into_iter().flatten() {
                let theirs: Member = serde_json::from_value(theirs.clone()).unwrap_or_default();
                if theirs.id.is_empty() || theirs.id == me.member { continue }
                self.db.execute("INSERT INTO members(id, name, color, seen_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color", params![theirs.id, theirs.name, theirs.color, now_iso()])?;
                names.insert(theirs.id, theirs.name);
            }
            records.extend(serde_json::from_value::<Vec<Change>>(page["records"].clone()).unwrap_or_default());
            pulled = page["next"].as_i64().unwrap_or(pulled);
            if !page["more"].as_bool().unwrap_or(false) { break }
        }
        // The files the records name, fetched before they are put in, and those that had not come before.
        let cache = files_dir(self.root());
        let due: BTreeSet<String> = self.due_files()?.into_iter().collect();
        let wanted: BTreeSet<String> = records.iter().filter_map(share::named_file).chain(due.iter().cloned()).collect();
        for name in wanted {
            let place = cache.join(share::FILES).join(&name);
            if place.exists() { continue }
            match carrier.get_bytes(&format!("/v1/files/{name}"))? {
                Some(bytes) => share::write_whole(&place, &bytes)?,
                // Not on the server (gone from its sender's disk): asked for again ever more rarely.
                None if due.contains(&name) => self.not_fetched(&name)?,
                None => {}
            }
        }
        // A record this build cannot read is refused, not guessed at: the order is taken again from before it.
        let readable = records.iter().all(changes::readable);
        // The server's order already has each device's records as it could put them in: none waits here for a gap.
        let devices: BTreeSet<String> = BTreeSet::new();
        let replayed = self.replay(records, &devices, &cache, &names)?;
        // What waits is kept and tried again (`share_waiting`): the order goes on past it.
        if readable { self.db.execute("UPDATE serve_link SET pulled = ?2 WHERE url = ?1", params![url, pulled])?; }
        synced.refused = synced.refused.take().or(replayed.refused);
        (synced.received, synced.theirs, synced.waiting, synced.proposals, synced.from) = (replayed.received, replayed.theirs, replayed.waiting, replayed.proposals, replayed.from);
        let (manuscript, section) = writing.unwrap_or_default();
        let present = carrier.post("/v1/presence", &json!({ "member": member, "manuscript": manuscript, "section": section }))?;
        let present: Vec<Presence> = serde_json::from_value(present["present"].clone()).unwrap_or_default();
        Ok(Round { synced, present })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::Me;
    use crate::model::{Paper, new_id};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-serve-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn person(dir: &Path, member: &str, name: &str) -> Store {
        let mut store = Store::open(dir).unwrap();
        store.act_as(&Me { member: member.into(), name: name.into(), color: changes::color_for(member).into(), device: format!("D-{member}") }).unwrap();
        store.set_agent("").unwrap();
        store
    }

    /// The server itself, as a client reaches it with a token.
    struct Local<'a> {
        server: &'a Server,
        token: String,
        protocol: u32,
    }

    impl Local<'_> {
        fn ask(&self, method: &str, path: &str, body: Vec<u8>) -> Response {
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            self.server.handle(&Request { method: method.into(), path: path.into(), query: query.into(), token: self.token.clone(), protocol: Some(self.protocol), body })
        }
    }

    impl Carrier for Local<'_> {
        fn get(&self, path: &str) -> Result<Value> { let r = self.ask("GET", path, vec![]); answered(r.status, &r.body) }
        fn post(&self, path: &str, body: &Value) -> Result<Value> { let r = self.ask("POST", path, body.to_string().into_bytes()); answered(r.status, &r.body) }
        fn get_bytes(&self, path: &str) -> Result<Option<Vec<u8>>> { let r = self.ask("GET", path, vec![]); Ok((r.status == 200).then_some(r.body)) }
        fn put_bytes(&self, path: &str, bytes: &[u8]) -> Result<()> { let r = self.ask("PUT", path, bytes.to_vec()); answered(r.status, &r.body).map(|_| ()) }
    }

    fn body(store: &Store, section: &str) -> String {
        store.db.query_row("SELECT body FROM manuscript_sections WHERE id = ?1", [section], |r| r.get(0)).unwrap()
    }

    /// The owner's central library with a manuscript and a paper with its PDF; Ann (writer), Ben (writer), Cy (reader).
    fn group() -> (Server, Store, Store, String, String, String, String) {
        let central = folder("central");
        let tokens = folder("tokens").join(TOKENS_FILE);
        let mut owner = person(&central, "U-own", "Owner");
        let paper = owner.add_paper(Paper { title: "Hydrotropism in roots".into(), doi: "10.1105/tpc.21.00001".into(), ..Default::default() }).unwrap();
        let pdf = folder("pdf").join("roots.pdf");
        std::fs::write(&pdf, b"%PDF-1.4 roots").unwrap();
        owner.import_file(&paper.id, &pdf, "fulltext").unwrap();
        let manuscript = owner.create_manuscript("Roots", "en").unwrap();
        let intro = manuscript.sections[0].id.clone();
        owner.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching.").unwrap();
        owner.record_everything().unwrap();
        drop(owner);
        let (ann, ben, cy) = (make_token(&tokens, "Ann", WRITER).unwrap(), make_token(&tokens, "Ben", WRITER).unwrap(), make_token(&tokens, "Cy", READER).unwrap());
        // The tokens are kept as hashes only.
        let kept = std::fs::read_to_string(&tokens).unwrap();
        assert!(!kept.contains(&ann[5..]) && kept.contains(&hashed(&ann)));
        let server = Server::new(&central, &tokens);
        let a = person(&folder("ann"), "U-ann", "Ann");
        let b = person(&folder("ben"), "U-ben", "Ben");
        (server, a, b, ann, ben, cy, intro)
    }

    #[test]
    fn two_members_write_through_the_server() {
        let (server, mut ann, mut ben, ann_token, ben_token, _, intro) = group();
        let (to_ann, to_ben) = (Local { server: &server, token: ann_token, protocol: PROTOCOL }, Local { server: &server, token: ben_token, protocol: PROTOCOL });
        let (hello, round) = ann.connect_server("http://central", &to_ann).unwrap();
        assert_eq!((hello["name"].as_str(), hello["role"].as_str()), (Some("Ann"), Some(WRITER)));
        assert!(round.synced.received > 0 && round.synced.waiting == 0, "{round:?}");
        assert_eq!(body(&ann, &intro), "Roots sense water.\n\nDrought changes branching.");
        assert_eq!(ann.list_files().unwrap().len(), 1);
        ben.connect_server("http://central", &to_ben).unwrap();
        // Ann writes offline, then syncs; Ben, writing in Methods, gets it and sees where Ann is.
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, Ann says.").unwrap();
        ann.sync_server(&to_ann, Some(("m", &intro))).unwrap();
        let round = ben.sync_server(&to_ben, Some(("m", "methods"))).unwrap();
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
        assert_eq!(ben.block_signs(&intro).unwrap()[1].member, "U-ann");
        assert_eq!(round.present.iter().map(|p| (p.name.as_str(), p.section.as_str())).collect::<Vec<_>>(), vec![("Ann", intro.as_str())]);
        // Ben writes back; a second round brings nothing twice.
        ben.save_section_body(&intro, "Roots sense water, Ben adds.\n\nDrought changes branching, Ann says.").unwrap();
        ben.sync_server(&to_ben, None).unwrap();
        ann.sync_server(&to_ann, None).unwrap();
        assert_eq!(body(&ann, &intro), body(&ben, &intro));
        assert_eq!(ann.sync_server(&to_ann, None).unwrap().synced.received, 0);
        // The central library holds what both wrote, in one order.
        let central = Store::open(&server.library).unwrap();
        assert_eq!(body(&central, &intro), body(&ann, &intro));
        let order: i64 = central.db.query_row("SELECT count(*) FROM serve_log", [], |r| r.get(0)).unwrap();
        let held: i64 = central.db.query_row("SELECT count(*) FROM changes", [], |r| r.get(0)).unwrap();
        assert_eq!(order, held);
    }

    #[test]
    fn the_owners_own_words_reach_members_whole() {
        let (server, mut ann, _, ann_token, _, _, intro) = group();
        let to_ann = Local { server: &server, token: ann_token, protocol: PROTOCOL };
        // The owner's window has the central library open and types into it.
        let mut owner = person(&server.library, "U-own", "Owner");
        owner.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, the owner begins").unwrap();
        owner.settle_changes().unwrap();
        ann.connect_server("http://central", &to_ann).unwrap();
        assert_eq!(body(&ann, &intro), "Roots sense water.\n\nDrought changes branching, the owner begins");
        // A minute later the owner finishes the sentence: no record a member took is folded into.
        owner.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, the owner begins and finishes the sentence.").unwrap();
        owner.settle_changes().unwrap();
        ann.sync_server(&to_ann, None).unwrap();
        assert_eq!(body(&ann, &intro), body(&owner, &intro));
        let sealed: i64 = owner.db.query_row("SELECT count(*) FROM changes c JOIN serve_log l ON l.device = c.device AND l.seq = c.seq WHERE c.sealed = 0", [], |r| r.get(0)).unwrap();
        assert_eq!(sealed, 0);
    }

    /// A carrier whose pushes fail while `down` is set, as a network that went away halfway through a round.
    struct Flaky<'a> {
        to: Local<'a>,
        down: std::cell::Cell<bool>,
    }

    impl Carrier for Flaky<'_> {
        fn get(&self, path: &str) -> Result<Value> { self.to.get(path) }
        fn post(&self, path: &str, body: &Value) -> Result<Value> { if self.down.get() && path == "/v1/push" { bail!("网络断了。") } self.to.post(path, body) }
        fn get_bytes(&self, path: &str) -> Result<Option<Vec<u8>>> { self.to.get_bytes(path) }
        fn put_bytes(&self, path: &str, bytes: &[u8]) -> Result<()> { self.to.put_bytes(path, bytes) }
    }

    #[test]
    fn a_push_that_failed_sends_the_same_records_again() {
        let (server, mut ann, mut ben, ann_token, ben_token, _, intro) = group();
        let to_ann = Flaky { to: Local { server: &server, token: ann_token, protocol: PROTOCOL }, down: std::cell::Cell::new(false) };
        let to_ben = Local { server: &server, token: ben_token, protocol: PROTOCOL };
        ann.connect_server("http://central", &to_ann).unwrap();
        ben.connect_server("http://central", &to_ben).unwrap();
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and").unwrap();
        to_ann.down.set(true);
        assert!(ann.sync_server(&to_ann, None).is_err());
        // What the round read was sealed before it was pushed: what she types on is a record of its own.
        let record = |store: &Store, text: &str| -> (Change, bool) { store.db.query_row(&format!("SELECT {}, sealed FROM changes WHERE entity = 'block' AND after = ?1", changes::CHANGE_COLUMNS), [text], |r| Ok((share::read_change(r)?, r.get::<_, i64>(17)? == 1))).unwrap() };
        let (read, sealed) = record(&ann, "Drought changes branching, and");
        assert!(sealed);
        ann.save_section_body(&intro, "Roots sense water.\n\nDrought changes branching, and so does the angle of the roots.").unwrap();
        assert_eq!(record(&ann, "Drought changes branching, and").0, read);
        // The next round pushes it again, as it was read; the central library and Ben have every word.
        to_ann.down.set(false);
        ann.sync_server(&to_ann, None).unwrap();
        assert_eq!(record(&Store::open(&server.library).unwrap(), "Drought changes branching, and").0, read);
        ben.sync_server(&to_ben, None).unwrap();
        assert_eq!(body(&ben, &intro), body(&ann, &intro));
    }

    #[test]
    fn one_persons_two_computers_with_one_device_id_write_through_the_server() {
        let (server, mut desktop, _, ann_token, _, _, intro) = group();
        let to_ann = Local { server: &server, token: ann_token, protocol: PROTOCOL };
        desktop.connect_server("http://central", &to_ann).unwrap();
        desktop.save_section_body(&intro, "Roots sense water, the desktop says.\n\nDrought changes branching.").unwrap();
        desktop.sync_server(&to_ann, None).unwrap();
        // Her laptop has her settings, her token, and the same device id; it holds a paper of its own.
        let mut laptop = person(&folder("laptop"), "U-ann", "Ann");
        laptop.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let (_, joined) = laptop.connect_server("http://central", &to_ann).unwrap();
        assert_ne!(laptop.me().device, "D-U-ann");
        assert!(joined.synced.refused.as_deref().is_some_and(|said| said.contains("新编号")), "{joined:?}");
        assert_eq!(body(&laptop, &intro), body(&desktop, &intro));
        laptop.save_section_body(&intro, "Roots sense water, the desktop says.\n\nDrought changes branching, the laptop adds.").unwrap();
        assert!(laptop.sync_server(&to_ann, None).unwrap().synced.sent > 0);
        desktop.sync_server(&to_ann, None).unwrap();
        assert_eq!(body(&desktop, &intro), body(&laptop, &intro));
        // Its paper comes too (to the inbox: the desktop had joined before it came).
        assert!(desktop.papers_with_inbox().unwrap().iter().any(|p| p.title == "Lateral roots under drought"));
        // The desktop keeps its id, and the server holds under it only the desktop's records.
        desktop.save_section_body(&intro, "Roots sense water, the desktop says again.\n\nDrought changes branching, the laptop adds.").unwrap();
        desktop.sync_server(&to_ann, None).unwrap();
        laptop.sync_server(&to_ann, None).unwrap();
        assert_eq!(body(&laptop, &intro), body(&desktop, &intro));
        assert_eq!(desktop.me().device, "D-U-ann");
        let central = Store::open(&server.library).unwrap();
        let count = |store: &Store| -> i64 { store.db.query_row("SELECT count(*) FROM changes WHERE device = 'D-U-ann'", [], |r| r.get(0)).unwrap() };
        assert_eq!(count(&central), count(&desktop));
    }

    #[test]
    fn a_members_pdf_goes_up_and_comes_to_the_others() {
        let (server, mut ann, mut ben, ann_token, ben_token, _, _) = group();
        let (to_ann, to_ben) = (Local { server: &server, token: ann_token, protocol: PROTOCOL }, Local { server: &server, token: ben_token, protocol: PROTOCOL });
        // Ann's own library holds a paper with its PDF before she connects: its bytes are not JSON.
        let paper = ann.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let pdf = folder("ann-pdf").join("drought.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 \x00\xff lateral roots").unwrap();
        ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        ann.connect_server("http://central", &to_ann).unwrap();
        ben.connect_server("http://central", &to_ben).unwrap();
        let theirs = ben.list_files().unwrap();
        let file = theirs.iter().find(|f| f.paper_id == ben.list_papers().unwrap().iter().find(|p| p.title == "Lateral roots under drought").unwrap().id).expect("Ann's PDF came to Ben");
        assert_eq!(std::fs::read(ben.root().join(&file.local_path)).unwrap(), std::fs::read(&pdf).unwrap());
    }

    #[test]
    fn a_file_gone_from_a_disk_or_a_record_that_climbs_out_holds_nothing_back() {
        let (server, mut ann, mut ben, ann_token, ben_token, _, _) = group();
        let (to_ann, to_ben) = (Local { server: &server, token: ann_token, protocol: PROTOCOL }, Local { server: &server, token: ben_token, protocol: PROTOCOL });
        // Ann's PDF went from her disk before she connects: it can never go up.
        let paper = ann.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let pdf = folder("ann-gone").join("drought.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 lateral roots").unwrap();
        let file = ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        std::fs::remove_file(ann.root().join(&file.local_path)).unwrap();
        let notes = ann.create_manuscript("Drought", "en").unwrap();
        ann.save_section_body(&notes.sections[0].id, "Ann writes on.").unwrap();
        let (_, round) = ann.connect_server("http://central", &to_ann).unwrap();
        assert_eq!(round.synced.waiting, 0, "{round:?}");
        // Ben gets all else, and his place in the server's order goes on past it.
        let (_, round) = ben.connect_server("http://central", &to_ben).unwrap();
        assert_eq!(round.synced.waiting, 0, "{round:?}");
        assert_eq!(body(&ben, &notes.sections[0].id), "Ann writes on.");
        let theirs = ben.papers_with_inbox().unwrap().into_iter().find(|p| p.title == "Lateral roots under drought").unwrap();
        assert!(ben.paper_files(&theirs.id).unwrap().is_empty());
        let last: i64 = Store::open(&server.library).unwrap().db.query_row("SELECT MAX(n) FROM serve_log", [], |r| r.get(0)).unwrap();
        let pulled: i64 = ben.db.query_row("SELECT pulled FROM serve_link", [], |r| r.get(0)).unwrap();
        assert_eq!(pulled, last);
        // From a device of Ann's that sent nothing before (nothing of it waits on the server), a record whose picture
        // would be written outside the central library: refused there, and what follows it goes in.
        let bytes = b"written by a record";
        let sha: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        to_ann.put_bytes(&format!("/v1/files/{sha}.txt"), bytes).unwrap();
        let outside = format!("wisp-serve-outside-{}", new_id("X"));
        let bad = Change { device: "D-ann-phone".into(), seq: 1, member: "U-ann".into(), at: now_iso(), format: changes::FORMAT, entity: FIGURE.into(), entity_id: format!("../../{outside}/dropped"), op: changes::ADD.into(), after: Some(json!({"paper_id": "", "sha256": sha, "ext": "txt"}).to_string()), clock: 999, ..Default::default() };
        let term = Change { seq: 2, entity: changes::TERM.into(), entity_id: "根|en".into(), after: Some(json!({"zh": "根", "other": "root", "language": "en"}).to_string()), ..bad.clone() };
        let alone = Change { device: "D-ann-pad".into(), ..bad.clone() };
        to_ann.post("/v1/push", &json!({ "member": {"id": "U-ann", "name": "Ann"}, "records": [bad, term] })).unwrap();
        // One refused is held all the same, and the answer says so: its device does not send it again every round.
        let answer = to_ann.post("/v1/push", &json!({ "member": {"id": "U-ann", "name": "Ann"}, "records": [alone] })).unwrap();
        assert_eq!(answer["held"]["D-ann-pad"], 1, "{answer}");
        let land = server.library.parent().unwrap().join(&outside);
        assert!(!land.exists(), "a file was written outside the central library: {land:?}");
        assert!(Store::open(&server.library).unwrap().glossary().unwrap().iter().any(|t| t.zh == "根"));
        // A member is not held up by the one the server refused: what followed it comes.
        let round = ben.sync_server(&to_ben, None).unwrap();
        assert_eq!(round.synced.waiting, 0, "{round:?}");
        assert!(ben.glossary().unwrap().iter().any(|t| t.zh == "根"));
    }

    /// The server as `Local` reaches it, counting the files asked for.
    struct Counting<'a> {
        inner: Local<'a>,
        files: std::cell::Cell<usize>,
    }

    impl Carrier for Counting<'_> {
        fn get(&self, path: &str) -> Result<Value> { self.inner.get(path) }
        fn post(&self, path: &str, body: &Value) -> Result<Value> { self.inner.post(path, body) }
        fn get_bytes(&self, path: &str) -> Result<Option<Vec<u8>>> { self.files.set(self.files.get() + 1); self.inner.get_bytes(path) }
        fn put_bytes(&self, path: &str, bytes: &[u8]) -> Result<()> { self.inner.put_bytes(path, bytes) }
    }

    #[test]
    fn a_file_the_server_lacks_is_asked_for_ever_more_rarely_and_an_unreadable_record_is_not_passed() {
        let (server, mut ann, mut ben, ann_token, ben_token, _, _) = group();
        let to_ann = Local { server: &server, token: ann_token, protocol: PROTOCOL };
        let to_ben = Counting { inner: Local { server: &server, token: ben_token, protocol: PROTOCOL }, files: std::cell::Cell::new(0) };
        let paper = ann.add_paper(Paper { title: "Lateral roots under drought".into(), doi: "10.1105/tpc.22.00002".into(), ..Default::default() }).unwrap();
        let pdf = folder("ann-gone").join("drought.pdf");
        std::fs::write(&pdf, b"%PDF-1.7 lateral roots").unwrap();
        let file = ann.import_file(&paper.id, &pdf, "fulltext").unwrap();
        std::fs::remove_file(ann.root().join(&file.local_path)).unwrap();
        ann.connect_server("http://central", &to_ann).unwrap();
        ben.connect_server("http://central", &to_ben).unwrap();
        // Asked for once more, then not again before its time.
        let asked = to_ben.files.get();
        ben.sync_server(&to_ben, None).unwrap();
        assert_eq!(to_ben.files.get(), asked + 1);
        ben.sync_server(&to_ben, None).unwrap();
        assert_eq!(to_ben.files.get(), asked + 1);
        // A server newer than Ben has a record of a newer form in its order: refused, not kept, and taken again next time.
        let central = Store::open(&server.library).unwrap();
        central.db.execute(&format!("INSERT INTO changes({}) VALUES ('D-newer', 1, 'U-new', '', ?1, ?2, 'term', 'x|en', 'add', '', '', '', '', NULL, '{{}}', 99999, '')", changes::CHANGE_COLUMNS), params![now_iso(), changes::FORMAT + 1]).unwrap();
        let before: i64 = ben.db.query_row("SELECT pulled FROM serve_link", [], |r| r.get(0)).unwrap();
        let round = ben.sync_server(&to_ben, None).unwrap();
        assert!(round.synced.refused.is_some(), "{round:?}");
        let (after, kept): (i64, i64) = (ben.db.query_row("SELECT pulled FROM serve_link", [], |r| r.get(0)).unwrap(), ben.db.query_row("SELECT count(*) FROM share_waiting WHERE device = 'D-newer'", [], |r| r.get(0)).unwrap());
        assert_eq!((after, kept), (before, 0));
    }

    #[test]
    fn roles_tokens_and_versions_are_kept() {
        let (server, mut ann, _, ann_token, ben_token, cy_token, intro) = group();
        let reader = Local { server: &server, token: cy_token, protocol: PROTOCOL };
        let mut cy = person(&folder("cy"), "U-cy", "Cy");
        cy.connect_server("http://central", &reader).unwrap();
        assert_eq!(body(&cy, &intro), "Roots sense water.\n\nDrought changes branching.");
        // A reader's change stays on their copy: the server takes nothing from them.
        cy.save_section_body(&intro, "Cy changed it.").unwrap();
        // And the round says so: who Cy is there, and what stayed.
        let round = cy.sync_server(&reader, None).unwrap();
        assert_eq!((round.synced.role.as_str(), round.synced.sent), (READER, 0));
        assert!(round.synced.kept > 0, "{round:?}");
        assert!(reader.post("/v1/push", &json!({"member": {"id": "U-cy"}, "records": []})).unwrap_err().to_string().contains("只能读"));
        assert_eq!(body(&Store::open(&server.library).unwrap(), &intro), "Roots sense water.\n\nDrought changes branching.");
        // No token, a wrong one, one taken back.
        assert!(Local { server: &server, token: String::new(), protocol: PROTOCOL }.get("/v1/hello").unwrap_err().to_string().contains("令牌"));
        assert!(Local { server: &server, token: "wisp_nope".into(), protocol: PROTOCOL }.get("/v1/hello").is_err());
        assert_eq!(revoke(&server.tokens, "Ben").unwrap(), 1);
        assert!(Local { server: &server, token: ben_token, protocol: PROTOCOL }.get("/v1/hello").is_err());
        // Another protocol is answered plainly.
        let older = Local { server: &server, token: ann_token.clone(), protocol: PROTOCOL + 1 };
        let refused = older.ask("GET", "/v1/hello", vec![]);
        assert_eq!(refused.status, 426);
        assert!(String::from_utf8(refused.body).unwrap().contains("升级"));
        // A token writes as one member, and a device is one member's.
        let to_ann = Local { server: &server, token: ann_token, protocol: PROTOCOL };
        ann.connect_server("http://central", &to_ann).unwrap();
        ann.save_section_body(&intro, "Ann.").unwrap();
        ann.sync_server(&to_ann, None).unwrap();
        let wrong = to_ann.post("/v1/push", &json!({"member": {"id": "U-ben", "name": "Ben"}, "records": []}));
        assert!(wrong.as_ref().is_err_and(|e| e.to_string().contains("另一位成员")), "{wrong:?} {:?}", read_grants(&server.tokens));
        // A record of a newer form is refused.
        let mut newer = ann.manuscript_changes(&ann.manuscripts().unwrap()[0].id).unwrap().pop().unwrap();
        (newer.seq, newer.format) = (99_999, changes::FORMAT + 1);
        assert!(to_ann.post("/v1/push", &json!({"member": {"id": "U-ann", "name": "Ann"}, "records": [newer]})).unwrap_err().to_string().contains("更新版本"));
        // A file whose bytes are not its name is not kept.
        assert!(to_ann.put_bytes(&format!("/v1/files/{}.pdf", "0".repeat(64)), b"other").is_err());
    }

    #[test]
    fn presence_is_said_by_its_token_alone() {
        let (server, mut ann, _, ann_token, ben_token, cy_token, intro) = group();
        let with = |token: &str| Local { server: &server, token: token.into(), protocol: PROTOCOL };
        let say = |token: &str, id: &str, name: &str, section: &str| with(token).post("/v1/presence", &json!({ "member": { "id": id, "name": name, "color": "rose" }, "manuscript": "m", "section": section }));
        let shown = || {
            let present: Vec<Presence> = serde_json::from_value(with(&ann_token).get("/v1/presence").unwrap()["present"].clone()).unwrap();
            present.into_iter().map(|p| (p.name, p.section)).collect::<BTreeSet<_>>()
        };
        // Ann writes, so her token is hers from then on; she says she is in the introduction.
        let to_ann = with(&ann_token);
        ann.connect_server("http://central", &to_ann).unwrap();
        ann.save_section_body(&intro, "Roots sense water, Ann says.").unwrap();
        ann.sync_server(&to_ann, Some(("m", &intro))).unwrap();
        assert_eq!(read_grants(&server.tokens).unwrap().iter().find(|g| g.name == "Ann").unwrap().member, "U-ann");
        // Her token speaks for her alone.
        let wrong = say(&ann_token, "U-ben", "Ben", "methods");
        assert!(wrong.as_ref().is_err_and(|e| e.to_string().contains("另一位成员")), "{wrong:?}");
        // Cy, a reader whose token never wrote, can neither move Ann elsewhere nor clear her away.
        say(&cy_token, "U-ann", "Ann", "methods").unwrap();
        say(&cy_token, "U-ann", "Ann", "").unwrap();
        // Cy's own word is shown by the name the owner gave the token; Ben's token, which never wrote either, cannot clear it.
        let others = say(&cy_token, "U-cy", "Ann", "discussion").unwrap();
        assert_eq!(others["present"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), vec!["Ann"]);
        say(&ben_token, "U-cy", "Cy", "").unwrap();
        assert_eq!(shown(), BTreeSet::from([("Ann".to_string(), intro.clone()), ("Cy".to_string(), "discussion".to_string())]));
        // Nor does Ann's token make her shown as Ben: no id, Ben's name, and she is still Ann.
        say(&ann_token, "", "Ben", intro.as_str()).unwrap();
        assert_eq!(shown(), BTreeSet::from([("Ann".to_string(), intro.clone()), ("Cy".to_string(), "discussion".to_string())]));
        // A member is shown as the central library knows them, whatever the request calls them: before their first
        // push by the name the owner gave the token, after it as their records name them.
        let dee_token = make_token(&server.tokens, "D.", WRITER).unwrap();
        let to_dee = with(&dee_token);
        say(&dee_token, "U-dee", "Ben", "methods").unwrap();
        assert!(shown().contains(&("D.".to_string(), "methods".to_string())), "{:?}", shown());
        let mut dee = Store::open(&folder("dee")).unwrap();
        dee.act_as(&Me { member: "U-dee".into(), name: "Dee".into(), color: "violet".into(), device: "D-dee".into() }).unwrap();
        dee.set_agent("").unwrap();
        dee.connect_server("http://central", &to_dee).unwrap();
        dee.save_section_body(&intro, "Roots sense water, Dee says.").unwrap();
        dee.sync_server(&to_dee, None).unwrap();
        say(&dee_token, "", "Ben", "methods").unwrap();
        let present: Vec<Presence> = serde_json::from_value(with(&cy_token).get("/v1/presence").unwrap()["present"].clone()).unwrap();
        let shown_dee = present.iter().find(|p| p.member == "U-dee").unwrap();
        assert_eq!((shown_dee.name.as_str(), shown_dee.color.as_str(), shown_dee.section.as_str()), ("Dee", "violet", "methods"));
        // Whose each word is stays on the server.
        let raw = String::from_utf8(with(&cy_token).ask("GET", "/v1/presence", vec![]).body).unwrap();
        assert!(!raw.contains(&hashed(&ann_token)) && !raw.contains(&hashed(&cy_token)) && !raw.contains("token"), "{raw}");
    }

    #[test]
    fn a_body_is_let_in_by_its_head() {
        let (server, _, _, ann_token, _, cy_token, _) = group();
        let head = |token: &str, method: &str, path: &str| Request { method: method.into(), path: path.into(), token: token.into(), protocol: Some(PROTOCOL), ..Default::default() };
        let refused = |token: &str, method: &str, path: &str, length: usize| server.admit(&head(token, method, path), length).err().map(|r| r.status);
        // No token or a wrong one is refused before a byte of the body, however short it says it is; another protocol too.
        assert_eq!((refused("", "POST", "/v1/push", 1), refused("wisp_nope", "POST", "/v1/presence", 0)), (Some(401), Some(401)));
        assert_eq!(server.admit(&Request { protocol: Some(PROTOCOL + 1), ..head(&ann_token, "GET", "/v1/hello") }, 0).unwrap_err().status, 426);
        // A reader says where they write, and nothing larger; their push or file is refused as theirs.
        let file = format!("/v1/files/{}.pdf", "0".repeat(64));
        assert_eq!(refused(&cy_token, "POST", "/v1/presence", 200), None);
        assert_eq!(refused(&cy_token, "POST", "/v1/presence", SMALL_BODY + 1), Some(413));
        assert_eq!((refused(&cy_token, "POST", "/v1/push", 1 << 20), refused(&cy_token, "PUT", &file, 1 << 20)), (Some(403), Some(403)));
        // A writer's push and file are the large ones, each to its own bound; anything else of theirs is small.
        assert_eq!((refused(&ann_token, "POST", "/v1/push", PUSH_BODY), refused(&ann_token, "PUT", &file, FILE_BODY)), (None, None));
        assert_eq!((refused(&ann_token, "POST", "/v1/push", PUSH_BODY + 1), refused(&ann_token, "PUT", &file, FILE_BODY + 1)), (Some(413), Some(413)));
        assert_eq!(refused(&ann_token, "POST", "/v1/presence", SMALL_BODY + 1), Some(413));
        // A push may be as large as anything sent was before there were bounds, and the refusal says the bound is the server's.
        let said = String::from_utf8(server.admit(&head(&ann_token, "POST", "/v1/push"), PUSH_BODY + 1).unwrap_err().body).unwrap();
        assert!(said.contains("512 MB") && said.contains("服务器"), "{said}");
        // What is admitted is still answered by `handle`, as it was.
        assert_eq!(Local { server: &server, token: cy_token, protocol: PROTOCOL }.ask("POST", "/v1/push", b"{}".to_vec()).status, 403);
    }

    #[test]
    fn tokens_keep_their_spelling_are_each_new_and_old_ones_stay_good() {
        let tokens = folder("random").join(TOKENS_FILE);
        let made: Vec<String> = (0..200).map(|n| make_token(&tokens, &format!("M{n}"), READER).unwrap()).collect();
        // Spelled as before, `wisp_` and lowercase hex, each digit the system's randomness (at least 128 bits of it, held at compile time).
        for token in &made {
            let spelled = token.strip_prefix("wisp_").unwrap();
            assert!(spelled.len() == TOKEN_BYTES * 2 && spelled.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{token}");
        }
        assert_eq!(made.iter().collect::<BTreeSet<_>>().len(), made.len());
        // Every hex digit turns up in every place across them: none is fixed.
        for place in 0..TOKEN_BYTES * 2 {
            assert!(made.iter().map(|t| t.as_bytes()[5 + place]).collect::<BTreeSet<_>>().len() > 8, "place {place}");
        }
        // A token made before (only its hash was ever kept) is let in as it was.
        let earlier = "wisp_4f1c0a9e8d7b6c5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d9c";
        let mut grants = read_grants(&tokens).unwrap();
        grants.push(Grant { hash: hashed(earlier), name: "Old".into(), role: READER.into(), ..Default::default() });
        write_grants(&tokens, &grants).unwrap();
        let server = Server::new(&folder("random-library"), &tokens);
        assert_eq!(Local { server: &server, token: earlier.into(), protocol: PROTOCOL }.get("/v1/hello").unwrap()["name"], "Old");
    }
}
