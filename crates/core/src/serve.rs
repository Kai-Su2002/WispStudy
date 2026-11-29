//! `wisp serve`: a group's own server. One machine holds the central library and answers members, each with a
//! token of their own; every member keeps their own copy and works offline. The server puts the change records
//! in one order (`serve_log`) and hands each member what they lack: the record and the replay of `share.rs`
//! over another carrier.
//!
//! The protocol is JSON over HTTP, `PROTOCOL` in a `Wisp-Protocol` header both ways; a client or server of another
//! protocol is answered plainly (426 and a sentence), never half understood. A record of a newer form is refused.
//!
//! - `GET  /v1/hello`: the protocol, the library's name, and who the token is (name, role).
//! - `POST /v1/push` `{member, records}` (writers): records are put in the central library as a folder's are, in
//!   order per device; a device is the first member's who sends its records, and no other member's after.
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
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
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

fn hashed(token: &str) -> String {
    Sha256::digest(token.trim().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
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

/// A new token for `name` with `role`, kept as its hash; the token itself is shown once, here, and never again.
pub fn make_token(path: &Path, name: &str, role: &str) -> Result<String> {
    if ![OWNER, WRITER, READER].contains(&role) { bail!("角色只能是 owner、writer 或 reader。") }
    if name.trim().is_empty() { bail!("请写上令牌给谁用。") }
    let token: String = (0..4).map(|_| crate::model::new_id("")).map(|id| hashed(&id)).collect::<String>().chars().take(48).collect();
    let token = format!("wisp_{token}");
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

    pub fn handle(&self, request: &Request) -> Response {
        if request.protocol.is_some_and(|p| p != PROTOCOL) {
            return Response::said(426, &format!("这个服务器用的是 Wisp Study 同步协议第 {PROTOCOL} 版，和你的 Wisp Study（第 {} 版）不同：请先把两边升级到同一个版本。", request.protocol.unwrap_or(0)));
        }
        let grants = match read_grants(&self.tokens) {
            Ok(grants) => grants,
            Err(error) => return Response::said(500, &format!("{error:#}")),
        };
        let Some(grant) = grants.iter().find(|grant| !request.token.is_empty() && grant.hash == hashed(&request.token)).cloned() else {
            return Response::said(401, "这个令牌不对，或已被收回：请向服务器的主人要一个。");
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
                let _held = self.writing.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                let mut store = Store::open(&self.library)?;
                self.bind(&mut store, grant, &member, &records)?;
                let devices: BTreeSet<String> = records.iter().map(|c| c.device.clone()).collect();
                let names: HashMap<String, String> = store.members()?.into_iter().map(|m| (m.id, m.name)).collect();
                let replayed = store.replay(records, &devices, &files_dir(&self.library), &names)?;
                store.log_records()?;
                // How far each device's records are on the server now: the client sends again what is past that.
                let mut held = serde_json::Map::new();
                for device in &devices {
                    let upto: i64 = store.db.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes WHERE device = ?1", [device], |r| r.get(0))?;
                    held.insert(device.clone(), json!(upto));
                }
                Ok(Response::json(200, json!({ "accepted": replayed.received, "waiting": replayed.waiting, "proposals": replayed.proposals, "held": held })))
            }
            ("GET", "/v1/pull") => {
                let after: i64 = request.query.split('&').find_map(|pair| pair.strip_prefix("after=")).and_then(|n| n.parse().ok()).unwrap_or(0);
                let _held = self.writing.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                let store = Store::open(&self.library)?;
                store.log_records()?;
                self.keep_files(&store)?;
                let mut stmt = store.db.prepare(&format!("SELECT l.n, {} FROM serve_log l JOIN changes c ON c.device = l.device AND c.seq = l.seq WHERE l.n > ?1 ORDER BY l.n LIMIT ?2", changes::CHANGE_COLUMNS.split(", ").map(|c| format!("c.{c}")).collect::<Vec<_>>().join(", ")))?;
                let rows: Vec<(i64, Change)> = stmt.query_map(params![after, PAGE], |r| Ok((r.get(0)?, Change { device: r.get(1)?, seq: r.get(2)?, member: r.get(3)?, agent: r.get(4)?, at: r.get(5)?, format: r.get(6)?, entity: r.get(7)?, entity_id: r.get(8)?, op: r.get(9)?, field: r.get(10)?, parent: r.get(11)?, manuscript: r.get(12)?, place: r.get(13)?, before: r.get(14)?, after: r.get(15)?, clock: r.get(16)? })))?.collect::<rusqlite::Result<_>>()?;
                let next = rows.last().map_or(after, |(n, _)| *n);
                let more: bool = store.db.query_row("SELECT EXISTS(SELECT 1 FROM serve_log WHERE n > ?1)", [next], |r| r.get(0))?;
                Ok(Response::json(200, json!({ "records": rows.into_iter().map(|(_, c)| c).collect::<Vec<_>>(), "next": next, "more": more, "members": store.members()? })))
            }
            ("POST", "/v1/presence") => {
                let me: Member = serde_json::from_value(body["member"].clone()).unwrap_or_default();
                let mut presence = self.presence.lock().map_err(|_| anyhow!("服务器忙不过来，稍后再试。"))?;
                presence.retain(|p| p.member != me.id && seconds_since(&p.at) < PRESENT_SECS);
                let section = body["section"].as_str().unwrap_or_default().to_string();
                if !me.id.is_empty() && !section.is_empty() {
                    presence.push(Presence { member: me.id.clone(), name: me.name, color: me.color, manuscript: body["manuscript"].as_str().unwrap_or_default().into(), section, at: now_iso() });
                }
                let others: Vec<&Presence> = presence.iter().filter(|p| p.member != me.id).collect();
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

impl Store {
    /// Every record held that the server's order has not got yet, put at its end.
    pub(crate) fn log_records(&self) -> Result<()> {
        self.settle_changes()?;
        self.db.execute("INSERT OR IGNORE INTO serve_log(device, seq) SELECT device, seq FROM changes WHERE (device, seq) NOT IN (SELECT device, seq FROM serve_log) ORDER BY rowid", [])?;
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
        self.record_everything()?;
        let round = self.sync_server(carrier, None)?;
        Ok((hello, round))
    }

    pub fn leave_server(&mut self) -> Result<()> {
        self.db.execute("DELETE FROM serve_link", [])?;
        Ok(())
    }

    /// One round with the server: the files the records name sent, then the records the server lacks, then the
    /// server's order taken from where it was left, its files fetched. `writing` is the section this person writes
    /// in now (manuscript, section), said to the others; the answer says who else is writing where.
    pub fn sync_server(&mut self, carrier: &dyn Carrier, writing: Option<(&str, &str)>) -> Result<Round> {
        let url = self.server()?.ok_or_else(|| anyhow!("这个文献库没有连服务器。"))?;
        let sent_key = format!("server:{url}");
        let mut synced = Synced::default();
        self.settle_changes()?;
        let me = self.me().clone();
        let member = Member { id: me.member.clone(), name: me.name.clone(), color: me.color.clone() };
        let pushed: HashMap<String, i64> = {
            let mut stmt = self.db.prepare("SELECT device, upto FROM share_sent WHERE share_id = ?1")?;
            stmt.query_map([&sent_key], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let going: Vec<Change> = {
            let mut stmt = self.db.prepare(&format!("SELECT {} FROM changes ORDER BY device, seq", changes::CHANGE_COLUMNS))?;
            let all: Vec<Change> = stmt.query_map([], share::read_change)?.collect::<rusqlite::Result<_>>()?;
            all.into_iter().filter(|c| c.device == me.device && c.seq > pushed.get(&c.device).copied().unwrap_or(0)).collect()
        };
        let readers = carrier.get("/v1/hello")?;
        let writes = readers["role"].as_str().is_some_and(|role| role == OWNER || role == WRITER);
        synced.role = readers["role"].as_str().unwrap_or_default().to_string();
        // A reader's own changes stay on this computer: said, so nobody takes them for sent.
        if !writes { synced.kept = going.len() }
        if writes && !going.is_empty() {
            for change in going.iter().filter(|c| (c.entity == FILE || c.entity == FIGURE) && c.op == changes::ADD) {
                let row: Value = change.after.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
                let sha = row["sha256"].as_str().unwrap_or_default();
                let ext = if change.entity == FILE { row["format"].as_str() } else { row["ext"].as_str() }.unwrap_or_default();
                if sha.is_empty() { continue }
                let table = if change.entity == FIGURE { "figures" } else { "resources" };
                let local: Option<String> = self.db.query_row(&format!("SELECT local_path FROM {table} WHERE id = ?1"), [&change.entity_id], |r| r.get(0)).optional()?;
                let Some(local) = local else { continue };
                let Ok(bytes) = std::fs::read(self.root().join(local.replace('/', std::path::MAIN_SEPARATOR_STR))) else { continue };
                carrier.put_bytes(&format!("/v1/files/{}", if ext.is_empty() { sha.to_string() } else { format!("{sha}.{ext}") }), &bytes)?;
                synced.files_sent += 1;
            }
            let answer = carrier.post("/v1/push", &json!({ "member": member, "records": going }))?;
            synced.sent = answer["accepted"].as_u64().unwrap_or(0) as usize;
            if let Some(held) = answer["held"].as_object() {
                for (device, upto) in held {
                    self.db.execute("INSERT INTO share_sent(share_id, device, upto) VALUES (?1, ?2, ?3) ON CONFLICT(share_id, device) DO UPDATE SET upto = MAX(upto, excluded.upto)", params![sent_key, device, upto.as_i64().unwrap_or(0)])?;
                }
            }
            self.db.execute("UPDATE changes SET sealed = 1 WHERE sealed = 0 AND device = ?1", [&me.device])?;
        }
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
        to_ann.post("/v1/push", &json!({ "member": {"id": "U-ann", "name": "Ann"}, "records": [bad, term] })).unwrap();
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
        central.db.execute(&format!("INSERT INTO changes({}) VALUES ('D-newer', 1, 'U-new', '', ?1, ?2, 'term', 'x|en', 'add', '', '', '', '', NULL, '{{}}', 99999)", changes::CHANGE_COLUMNS), params![now_iso(), changes::FORMAT + 1]).unwrap();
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
}
