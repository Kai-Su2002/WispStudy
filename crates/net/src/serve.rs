//! `wisp serve`'s listener and a member's way to it (`wisp_core::serve`). The listener is the standard library's
//! `TcpListener` with one thread a connection and a request a connection: what a group of a few people sends is
//! small and seldom, and a server library would be the one dependency here that only this needs. A request's
//! token is read from its `Authorization` header and handed to the engine, never written anywhere.
//!
//! A request is read by its head first, each line and all of them bounded, and the engine says from the head alone
//! whether its body is read and how long it may be (`Server::admit`): nobody without a token makes the server read
//! or hold a byte of a body. A connection waits for its head among a bounded few, the oldest let go when another
//! comes, and only one let in by its token takes one of the places requests are answered in (`Bounds`): those who
//! hold no token can crowd each other out, never a member.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use wisp_core::serve::{self, Carrier, PROTOCOL, PROTOCOL_HEADER, Request, Response, Server};

/// The most an answer may carry as a client reads it: a full text of a paper is the largest thing sent.
const MOST: usize = serve::FILE_BODY;
/// The longest request line or header line, and the header lines together.
pub(crate) const LINE_MOST: usize = 8 << 10;
const HEAD_MOST: usize = 64 << 10;
/// How long, and how much, the rest of a request refused unread is let go of before its connection closes.
const LINGER: Duration = Duration::from_secs(2);
const LINGER_MOST: usize = 1 << 20;
/// How often a connection that waits at its socket looks whether it was let go.
const TICK: Duration = Duration::from_millis(250);
/// A body or an answer may take 30 s, and a second more for every this many bytes (`allowance`).
const SLOWEST: usize = 64 << 10;

/// What one connection may take of the server.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Connections whose head has not been let in yet; one more lets the oldest of them go.
    pub waiting: usize,
    /// Connections let in by their token (`Server::admit`) and answered at once; one more is told the server is
    /// busy (503). No connection without a valid token takes one.
    pub admitted: usize,
    /// The longest any one read or write waits.
    pub idle: Duration,
    /// By when, after a connection began, its request line and headers have come.
    pub head: Duration,
    /// The longest a body, or an answer, may take to go across (`allowance`).
    pub whole: Duration,
}

impl Default for Bounds {
    fn default() -> Bounds {
        Bounds { waiting: 64, admitted: 32, idle: Duration::from_secs(30), head: Duration::from_secs(5), whole: Duration::from_secs(600) }
    }
}

/// How long a body or an answer of `length` bytes may take: 30 s, a second more for every `SLOWEST` bytes, at most
/// `bounds.whole`.
pub(crate) fn allowance(bounds: Bounds, length: usize) -> Duration {
    (Duration::from_secs(30) + Duration::from_secs((length / SLOWEST) as u64)).min(bounds.whole)
}

/// Answer requests on `listener` until the process ends; `heard` is told of each one (method, path, status), the
/// token left out.
pub fn listen(listener: TcpListener, server: Arc<Server>, heard: Arc<dyn Fn(&str, &str, u16) + Send + Sync>) {
    listen_within(listener, server, heard, Bounds::default())
}

/// `listen`, each connection within `bounds`.
pub fn listen_within(listener: TcpListener, server: Arc<Server>, heard: Arc<dyn Fn(&str, &str, u16) + Send + Sync>, bounds: Bounds) {
    let gate = Arc::new(Gate { places: Mutex::default(), freed: Condvar::new(), bounds });
    for (id, stream) in (1u64..).zip(listener.incoming().flatten()) {
        let gone = Arc::new(AtomicBool::new(false));
        {
            let mut places = gate.places();
            // Past this many threads a new connection is closed unread. Those of connections just let go end within
            // a tick, sooner where shutting a socket wakes the read at it (not everywhere: Windows), so one that
            // comes in a burst waits that long for a thread to end before it is turned away.
            let most = 2 * (bounds.waiting + bounds.admitted);
            if places.alive >= most {
                places = gate.freed.wait_timeout_while(places, 2 * TICK, |places| places.alive >= most).map_or_else(|poisoned| poisoned.into_inner().0, |(places, _)| places);
                if places.alive >= most { continue }
            }
            if places.waiting.len() >= bounds.waiting.max(1) && let Some(oldest) = places.waiting.pop_front() { oldest.let_go() }
            places.waiting.push_back(Waiter { id, gone: gone.clone(), stream: stream.try_clone().ok() });
            places.alive += 1;
        }
        let place = Place { gate: gate.clone(), id, admitted: false };
        let (server, heard) = (server.clone(), heard.clone());
        // A thread that cannot be made drops its connection, and gives its place back with it.
        let _ = std::thread::Builder::new().name("wisp-serve".into()).spawn(move || answer(stream, gone, place, &server, &*heard));
    }
}

/// Bind `address` (`127.0.0.1:4877`, `0.0.0.0:4877`) and say where it listens.
pub fn bind(address: &str) -> Result<(TcpListener, SocketAddr), String> {
    let listener = TcpListener::bind(address).map_err(|e| format!("无法在 {address} 上监听：{e}"))?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    Ok((listener, at))
}

/// Who holds a place on the server.
struct Gate {
    places: Mutex<Places>,
    /// Told whenever a connection's thread ends (`Place::drop`).
    freed: Condvar,
    bounds: Bounds,
}

#[derive(Default)]
struct Places {
    /// The connections not let in yet, oldest first.
    waiting: VecDeque<Waiter>,
    /// How many are let in.
    admitted: usize,
    /// How many connections have a thread.
    alive: usize,
}

/// A connection not let in yet, and how to let it go: its thread told, its socket shut so a wait at it ends now.
struct Waiter {
    id: u64,
    gone: Arc<AtomicBool>,
    stream: Option<TcpStream>,
}

impl Waiter {
    fn let_go(self) {
        self.gone.store(true, Ordering::SeqCst);
        if let Some(stream) = self.stream { let _ = stream.shutdown(Shutdown::Both); }
    }
}

impl Gate {
    fn places(&self) -> MutexGuard<'_, Places> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One connection's hold on the server, given back when its thread ends.
struct Place {
    gate: Arc<Gate>,
    id: u64,
    admitted: bool,
}

/// Why a connection its token lets in is not answered after all.
enum Unplaced {
    /// Every place for an answer is taken.
    Full,
    /// It waited too long and was let go for another.
    Gone,
}

impl Place {
    /// From waiting to let in.
    fn admit(&mut self) -> Result<(), Unplaced> {
        let mut places = self.gate.places();
        let Some(at) = places.waiting.iter().position(|w| w.id == self.id) else { return Err(Unplaced::Gone) };
        if places.admitted >= self.gate.bounds.admitted { return Err(Unplaced::Full) }
        places.waiting.remove(at);
        places.admitted += 1;
        self.admitted = true;
        Ok(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut places = self.gate.places();
        places.alive -= 1;
        if self.admitted { places.admitted -= 1 } else { places.waiting.retain(|w| w.id != self.id) }
        self.gate.freed.notify_all();
    }
}

/// A connection whose waits at its socket end at `until`, after `idle` without a byte, or when it is let go.
pub(crate) struct Timed {
    pub(crate) stream: TcpStream,
    pub(crate) idle: Duration,
    pub(crate) until: Instant,
    pub(crate) gone: Arc<AtomicBool>,
}

impl Timed {
    /// How long the next wait at the socket may be, for a read or a write that began at `began`.
    fn wait(&self, began: Instant) -> std::io::Result<Duration> {
        if self.gone.load(Ordering::SeqCst) { return Err(std::io::Error::new(ErrorKind::ConnectionAborted, "连接让给了别人。")) }
        let now = Instant::now();
        let left = self.until.saturating_duration_since(now).min(self.idle.saturating_sub(now - began));
        if left.is_zero() { return Err(std::io::Error::new(ErrorKind::TimedOut, "连接用时太久。")) }
        Ok(left.min(TICK))
    }
}

/// A wait at a socket that ended without a byte; nothing was read or written.
fn waited(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let began = Instant::now();
        loop {
            self.stream.set_read_timeout(Some(self.wait(began)?))?;
            match self.stream.read(buf) {
                Err(error) if waited(&error) => continue,
                done => return done,
            }
        }
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let began = Instant::now();
        loop {
            self.stream.set_write_timeout(Some(self.wait(began)?))?;
            match self.stream.write(buf) {
                Err(error) if waited(&error) => continue,
                done => return done,
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// One connection: its head, its body if its token and a place let it in, the answer, and the connection closed.
fn answer(stream: TcpStream, gone: Arc<AtomicBool>, mut place: Place, server: &Server, heard: &dyn Fn(&str, &str, u16)) {
    let bounds = place.gate.bounds;
    let mut reader = BufReader::new(Timed { stream, idle: bounds.idle.min(bounds.head), until: Instant::now() + bounds.head, gone });
    // Whether everything the request said it sends was read: if not, the rest is let go of before closing.
    let mut whole = false;
    let response = match read_head(&mut reader) {
        Err(refused) => refused,
        Ok(Head { mut request, length, asks }) => {
            let response = match server.admit(&request, length) {
                Err(refused) => refused,
                Ok(()) => match place.admit() {
                    Err(Unplaced::Gone) => return,
                    Err(Unplaced::Full) => said(503, "服务器正忙：同时在同步的人太多，请稍后再试。"),
                    Ok(()) => {
                        let timed = reader.get_mut();
                        (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, length));
                        match read_body(&mut reader, length, asks) {
                            Ok(body) => {
                                (whole, request.body) = (true, body);
                                server.handle(&request)
                            }
                            Err(refused) => refused,
                        }
                    }
                },
            };
            heard(&request.method, &request.path, response.status);
            response
        }
    };
    let mut timed = reader.into_inner();
    (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, response.body.len()));
    let _ = write_response(&mut timed, &response);
    if !whole { linger(&mut timed) }
}

/// A request's head as read: the request without its body, how long its body says it is, and whether its client
/// waits to hear it may send that body (`Expect: 100-continue`).
struct Head {
    request: Request,
    length: usize,
    asks: bool,
}

/// One line of the head, read no further than `most` bytes: `None` when it goes on past them.
pub(crate) fn line(reader: &mut impl BufRead, most: usize) -> std::io::Result<Option<String>> {
    let mut bytes = vec![];
    reader.by_ref().take(most as u64).read_until(b'\n', &mut bytes)?;
    if !bytes.ends_with(b"\n") && bytes.len() >= most { return Ok(None) }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// A letter a header's name may have (RFC 9110's `tchar`).
fn name_letter(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// The next header, its name in small letters, or `None` at the end of the head; `seen` is how much of it was read.
pub(crate) fn header(reader: &mut impl BufRead, seen: &mut usize) -> Result<Option<(String, String)>, Response> {
    let Some(header) = line(reader, LINE_MOST.min(HEAD_MOST - *seen)).map_err(unread)? else { return Err(said(431, "请求头太长。")) };
    *seen += header.len();
    if header.trim().is_empty() { return Ok(None) }
    // A name is letters right up to its colon: no space before it, no line folded onto the one above.
    let (name, value) = header.split_once(':').filter(|(name, _)| !name.is_empty() && name.bytes().all(name_letter)).ok_or_else(|| said(400, "请求头读不出来。"))?;
    Ok(Some((name.to_ascii_lowercase(), value.trim().to_string())))
}

fn read_head(reader: &mut BufReader<Timed>) -> Result<Head, Response> {
    let first = line(reader, LINE_MOST).map_err(unread)?.ok_or_else(|| said(414, "请求的地址太长。"))?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    if method.is_empty() || !target.starts_with('/') { return Err(said(400, "请求读不出来。")) }
    let (path, query) = target.split_once('?').map_or((target.clone(), String::new()), |(p, q)| (p.to_string(), q.to_string()));
    let (mut length, mut token, mut protocol, mut asks) = (0usize, String::new(), None, false);
    let protocol_header = PROTOCOL_HEADER.to_ascii_lowercase();
    // What a request says once: said twice, which of the two holds would be a guess.
    let mut given: Vec<String> = vec![];
    let mut seen = 0;
    while let Some((name, value)) = header(reader, &mut seen)? {
        let value = value.as_str();
        if ["content-length", "authorization", "transfer-encoding", protocol_header.as_str()].contains(&name.as_str()) {
            if given.contains(&name) { return Err(said(400, &format!("请求里的 {name} 给了两次。"))) }
            given.push(name.clone());
        }
        match name.as_str() {
            "content-length" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => length = value.parse().map_err(|_| said(413, "请求太大。"))?,
            "content-length" => return Err(said(400, "请求的长度读不出来。")),
            "transfer-encoding" => return Err(said(501, "这个服务器不收分块传送（Transfer-Encoding）的请求：请给出 Content-Length。")),
            "authorization" => token = value.split_once(' ').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map_or(value, |(_, rest)| rest).trim().to_string(),
            "expect" => asks = value.eq_ignore_ascii_case("100-continue"),
            name if name == protocol_header => protocol = Some(value.parse().map_err(|_| said(426, &format!("这个服务器用的是 Wisp Study 同步协议第 {PROTOCOL} 版，读不出请求说的版本「{value}」：请先把两边升级到同一个版本。")))?),
            _ => {}
        }
    }
    Ok(Head { request: Request { method, path, query, token, protocol, body: vec![] }, length, asks })
}

pub(crate) fn read_body(reader: &mut BufReader<Timed>, length: usize, asks: bool) -> Result<Vec<u8>, Response> {
    // A client that asked first sends its body only once told it may.
    if asks && length > 0 { reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(unread)? }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(unread)?;
    Ok(body)
}

/// Let go of what the client still sends, for a moment and keeping none of it, before the connection closes: one
/// closed with bytes unread is reset, and a reset can lose the answer on its way to the client.
pub(crate) fn linger(timed: &mut Timed) {
    let _ = timed.stream.shutdown(Shutdown::Write);
    timed.until = Instant::now() + LINGER.min(timed.idle);
    let mut scratch = [0; 8 << 10];
    let mut left = LINGER_MOST;
    while left > 0 {
        match timed.read(&mut scratch[..left.min(8 << 10)]) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

/// A head or a body that did not come whole: too slowly, or not as a request.
fn unread(error: std::io::Error) -> Response {
    match error.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => said(408, "请求来得太慢，没有收下。"),
        _ => said(400, &format!("请求读不出来：{error}")),
    }
}

fn said(status: u16, sentence: &str) -> Response {
    Response { status, content_type: "application/json; charset=utf-8", body: serde_json::json!({ "error": sentence }).to_string().into_bytes() }
}

fn write_response(stream: &mut impl Write, response: &Response) -> std::io::Result<()> {
    let reason = match response.status { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 408 => "Request Timeout", 413 => "Content Too Large", 414 => "URI Too Long", 426 => "Upgrade Required", 431 => "Request Header Fields Too Large", 500 => "Internal Server Error", 501 => "Not Implemented", 503 => "Service Unavailable", _ => "Error" };
    write!(stream, "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{PROTOCOL_HEADER}: {PROTOCOL}\r\nConnection: close\r\n\r\n", response.status, response.content_type, response.body.len())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

/// A member's way to their server: its address and their token.
pub struct Client {
    pub url: String,
    pub token: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(url: &str, token: &str) -> Client {
        // A server of the group is reached directly, not through the proxy the literature databases are reached by.
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(10))).timeout_global(Some(Duration::from_secs(300))).proxy(None).build().into();
        Client { url: url.trim().trim_end_matches('/').to_string(), token: token.trim().to_string(), agent }
    }

    fn fail(&self, error: ureq::Error) -> anyhow::Error {
        anyhow::anyhow!("连不上服务器 {}：{error}", self.url)
    }
}

impl Carrier for Client {
    fn get(&self, path: &str) -> anyhow::Result<serde_json::Value> {
        let mut response = self.agent.get(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).call().map_err(|e| self.fail(e))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MOST as u64).read_to_vec().map_err(|e| self.fail(e))?;
        serve::answered(status, &body)
    }

    fn post(&self, path: &str, body: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
        let mut response = self.agent.post(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).header("Content-Type", "application/json").header("Expect", "100-continue").send(body.to_string()).map_err(|e| self.fail(e))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MOST as u64).read_to_vec().map_err(|e| self.fail(e))?;
        serve::answered(status, &body)
    }

    fn get_bytes(&self, path: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let mut response = self.agent.get(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).call().map_err(|e| self.fail(e))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MOST as u64).read_to_vec().map_err(|e| self.fail(e))?;
        if status == 404 { return Ok(None) }
        serve::answered(status, if status == 200 { b"{}" } else { &body })?;
        Ok(Some(body))
    }

    fn put_bytes(&self, path: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let mut response = self.agent.put(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).header("Expect", "100-continue").send(bytes).map_err(|e| self.fail(e))?;
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_vec().map_err(|e| self.fail(e))?;
        serve::answered(status, &body).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::changes::Me;
    use wisp_core::model::new_id;
    use wisp_core::store::Store;

    #[test]
    fn a_member_reaches_the_server_over_http() {
        let dir = |name: &str| { let d = std::env::temp_dir().join(format!("wisp-net-serve-{name}-{}", new_id("T"))); std::fs::create_dir_all(&d).unwrap(); d };
        let (central, tokens) = (dir("central"), dir("tokens").join(serve::TOKENS_FILE));
        let mut owner = Store::open(&central).unwrap();
        owner.act_as(&Me { member: "U-own".into(), name: "Owner".into(), color: "blue".into(), device: "D-own".into() }).unwrap();
        let manuscript = owner.create_manuscript("Roots", "en").unwrap();
        owner.save_section_body(&manuscript.sections[0].id, "Roots sense water.").unwrap();
        drop(owner);
        let token = serve::make_token(&tokens, "Ann", serve::WRITER).unwrap();
        let (listener, at) = bind("127.0.0.1:0").unwrap();
        let heard: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let log = heard.clone();
        let server = Arc::new(Server::new(&central, &tokens));
        std::thread::spawn(move || listen(listener, server, Arc::new(move |method: &str, path: &str, status: u16| log.lock().unwrap().push(format!("{method} {path} {status}")))));
        let url = format!("http://{at}");
        let mut ann = Store::open(&dir("ann")).unwrap();
        ann.act_as(&Me { member: "U-ann".into(), name: "Ann".into(), color: "rose".into(), device: "D-ann".into() }).unwrap();
        ann.set_agent("").unwrap();
        let client = Client::new(&url, &token);
        let (hello, round) = ann.connect_server(&url, &client).unwrap();
        assert_eq!(hello["role"], serve::WRITER);
        assert!(round.synced.received > 0);
        let section = &ann.manuscripts().unwrap()[0].sections[0].id.clone();
        ann.save_section_body(section, "Roots sense water, Ann says.").unwrap();
        assert!(ann.sync_server(&client, None).unwrap().synced.sent > 0);
        assert!(Client::new(&url, "wisp_wrong").get("/v1/hello").unwrap_err().to_string().contains("令牌"));
        // What the server heard names no token.
        let heard = heard.lock().unwrap().join("\n");
        assert!(heard.contains("POST /v1/push 200") && !heard.contains(&token));
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("wisp-net-serve-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A central library with a writer's token (Ann) and a reader's (Cy), its server listening within `bounds`; its
    /// address and folder.
    fn listening(bounds: Bounds) -> (String, std::path::PathBuf, String, String) {
        let (central, tokens) = (folder("central"), folder("tokens").join(serve::TOKENS_FILE));
        drop(Store::open(&central).unwrap());
        let (writer, reader) = (serve::make_token(&tokens, "Ann", serve::WRITER).unwrap(), serve::make_token(&tokens, "Cy", serve::READER).unwrap());
        let (listener, at) = bind("127.0.0.1:0").unwrap();
        let server = Arc::new(Server::new(&central, &tokens));
        std::thread::spawn(move || listen_within(listener, server, Arc::new(|_: &str, _: &str, _: u16| {}), bounds));
        (at.to_string(), central, writer, reader)
    }

    /// Send `bytes` as they are and read what comes back, until the server closes or `wait` passes.
    fn exchange(at: &str, bytes: &[u8], wait: Duration) -> String {
        let mut stream = TcpStream::connect(at).unwrap();
        stream.set_read_timeout(Some(wait)).unwrap();
        let _ = stream.write_all(bytes);
        let mut got = vec![];
        let _ = stream.read_to_end(&mut got);
        String::from_utf8_lossy(&got).into_owned()
    }

    #[test]
    fn a_body_is_read_only_for_a_token_that_may_send_it() {
        let (at, _, writer, reader) = listening(Bounds::default());
        let wait = Duration::from_secs(10);
        // No token, or a wrong one: a body said to be 100 MB, a little of it sent, is answered at once, never waited for.
        for token in ["", "Authorization: Bearer wisp_nope\r\n"] {
            let started = std::time::Instant::now();
            let head = format!("POST /v1/push HTTP/1.1\r\nHost: x\r\n{token}Content-Length: {}\r\n\r\n", 100 << 20);
            let answer = exchange(&at, &[head.as_bytes(), &[b'x'; 16 << 10]].concat(), wait);
            assert!(answer.starts_with("HTTP/1.1 401") && answer.contains("令牌"), "{answer}");
            assert!(started.elapsed() < Duration::from_secs(5));
        }
        // A reader says where they write and nothing larger; a writer's push has its own bound.
        let answer = exchange(&at, format!("POST /v1/presence HTTP/1.1\r\nAuthorization: Bearer {reader}\r\nContent-Length: {}\r\n\r\n", 1 << 20).as_bytes(), wait);
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
        let answer = exchange(&at, format!("POST /v1/push HTTP/1.1\r\nAuthorization: Bearer {writer}\r\nContent-Length: {}\r\n\r\n", 1 << 30).as_bytes(), wait);
        assert!(answer.starts_with("HTTP/1.1 413") && answer.contains("MB"), "{answer}");
        // A client that asks first (`Expect: 100-continue`, as `Client` does) hears the server's sentence, its body never sent.
        let file = format!("/v1/files/{}.pdf", "0".repeat(64));
        let refused = Client::new(&format!("http://{at}"), &reader).put_bytes(&file, &vec![7; 4 << 20]).unwrap_err().to_string();
        assert!(refused.contains("只能读"), "{refused}");
        let refused = Client::new(&format!("http://{at}"), "wisp_nope").put_bytes(&file, &vec![7; 4 << 20]).unwrap_err().to_string();
        assert!(refused.contains("令牌"), "{refused}");
        // A writer's file goes up through the same question and comes back whole.
        let bytes = vec![9u8; 3 << 20];
        let file = format!("/v1/files/{}.pdf", wisp_core::update::sha256(&bytes));
        let ann = Client::new(&format!("http://{at}"), &writer);
        ann.put_bytes(&file, &bytes).unwrap();
        assert_eq!(ann.get_bytes(&file).unwrap(), Some(bytes));
    }

    #[test]
    fn a_head_too_long_is_refused_as_it_comes() {
        let (at, ..) = listening(Bounds::default());
        let wait = Duration::from_secs(10);
        // A request line, then one header line, that never end: refused once too long, their end not waited for.
        let answer = exchange(&at, format!("GET /{} HTTP/1.1\r\n", "a".repeat(64 << 10)).as_bytes(), wait);
        assert!(answer.starts_with("HTTP/1.1 414"), "{answer}");
        let answer = exchange(&at, format!("GET /v1/hello HTTP/1.1\r\nX-Long: {}", "a".repeat(256 << 10)).as_bytes(), wait);
        assert!(answer.starts_with("HTTP/1.1 431"), "{answer}");
        // Short lines, too many together.
        let many: String = (0..10_000).map(|n| format!("X-{n}: a\r\n")).collect();
        let answer = exchange(&at, format!("GET /v1/hello HTTP/1.1\r\n{many}\r\n").as_bytes(), wait);
        assert!(answer.starts_with("HTTP/1.1 431"), "{answer}");
    }
    #[test]
    fn a_slow_head_is_let_go() {
        let (at, ..) = listening(Bounds { idle: Duration::from_secs(2), head: Duration::from_millis(600), ..Bounds::default() });
        let mut stream = TcpStream::connect(&at).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        // A byte now and then, each well within the wait for one read, the head never ending.
        let mut dribble = stream.try_clone().unwrap();
        std::thread::spawn(move || {
            let _ = dribble.write_all(b"GET /v1/hello HTTP/1.1\r\n");
            for _ in 0..50 {
                if dribble.write_all(b"x").is_err() { break }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let started = std::time::Instant::now();
        let mut answer = vec![];
        let _ = stream.read_to_end(&mut answer);
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 408"), "{answer}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    /// Ask `bytes` again and again until the answer begins with `status`, for at most `within`; the last answer.
    fn until_answered(at: &str, bytes: &[u8], status: &str, within: Duration) -> String {
        let started = std::time::Instant::now();
        loop {
            let answer = exchange(at, bytes, Duration::from_secs(5));
            if answer.starts_with(status) || started.elapsed() > within { return answer }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn outsiders_never_crowd_a_member_out() {
        let (at, _, writer, _) = listening(Bounds { waiting: 2, admitted: 1, idle: Duration::from_secs(5), ..Bounds::default() });
        let hello = format!("GET /v1/hello HTTP/1.1\r\nAuthorization: Bearer {writer}\r\n\r\n");
        // A member is let in and takes their time over the body: the one place for an answer is theirs.
        let body = br#"{"member": {"id": "U-ann"}, "manuscript": "m", "section": ""}"#;
        let mut slow = TcpStream::connect(&at).unwrap();
        slow.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        slow.write_all(format!("POST /v1/presence HTTP/1.1\r\nAuthorization: Bearer {writer}\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
        // Told to go on, the place is theirs: asked at the same moment, another could have taken it first and left
        // this one the 503.
        let go_on = b"HTTP/1.1 100 Continue\r\n\r\n";
        let mut told = [0; 25];
        slow.read_exact(&mut told).unwrap();
        assert_eq!(&told, go_on);
        let busy = until_answered(&at, hello.as_bytes(), "HTTP/1.1 503", Duration::from_secs(5));
        assert!(busy.starts_with("HTTP/1.1 503") && busy.contains("正忙"), "{busy}");
        // Many come after and say nothing; each lets the oldest of those waiting go, so another member still gets in to be heard.
        let silent: Vec<TcpStream> = (0..10).map(|_| TcpStream::connect(&at).unwrap()).collect();
        let busy = exchange(&at, hello.as_bytes(), Duration::from_secs(5));
        assert!(busy.starts_with("HTTP/1.1 503"), "{busy}");
        let first = &silent[0];
        first.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let read = { let mut first = first; first.read(&mut [0; 64]) };
        assert!(matches!(read, Ok(0)) || read.as_ref().is_err_and(|e| !waited(e)), "the first who said nothing was let go: {read:?}");
        // The member let in is answered once their body comes, and their place is free again for the next.
        slow.write_all(body).unwrap();
        let mut answer = vec![];
        let _ = slow.read_to_end(&mut answer);
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let next = until_answered(&at, hello.as_bytes(), "HTTP/1.1 200", Duration::from_secs(5));
        assert!(next.starts_with("HTTP/1.1 200"), "{next}");
        drop(silent);
    }

    #[test]
    fn a_client_that_does_not_read_its_answer_gives_its_place_back() {
        let (at, central, writer, _) = listening(Bounds { admitted: 1, idle: Duration::from_millis(500), whole: Duration::from_secs(3), ..Bounds::default() });
        let name = format!("{}.pdf", "a".repeat(64));
        let files = serve::files_dir(&central).join("files");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join(&name), vec![0u8; 32 << 20]).unwrap();
        let hello = format!("GET /v1/hello HTTP/1.1\r\nAuthorization: Bearer {writer}\r\n\r\n");
        // A client asks for a large file and never reads it: while the answer waits on it, the one place is taken.
        let mut stuck = TcpStream::connect(&at).unwrap();
        stuck.write_all(format!("GET /v1/files/{name} HTTP/1.1\r\nAuthorization: Bearer {writer}\r\n\r\n").as_bytes()).unwrap();
        // Its answer has begun, so the place is its: asked at the same moment, another could have taken the place
        // first and left this one the 503. The few bytes read free no room for the rest.
        stuck.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut begun = [0; 12];
        stuck.read_exact(&mut begun).unwrap();
        assert_eq!(&begun, b"HTTP/1.1 200");
        let busy = until_answered(&at, hello.as_bytes(), "HTTP/1.1 503", Duration::from_secs(5));
        assert!(busy.starts_with("HTTP/1.1 503"), "{busy}");
        // The answer gives up on it, and the place is free again.
        let started = std::time::Instant::now();
        let next = until_answered(&at, hello.as_bytes(), "HTTP/1.1 200", Duration::from_secs(8));
        assert!(next.starts_with("HTTP/1.1 200") && started.elapsed() < Duration::from_secs(8), "{next}");
        drop(stuck);
    }

    #[test]
    fn a_head_is_read_strictly() {
        let (at, _, writer, _) = listening(Bounds::default());
        let ask = |head: String| exchange(&at, head.as_bytes(), Duration::from_secs(10));
        let hello = |headers: String| ask(format!("GET /v1/hello HTTP/1.1\r\n{headers}\r\n"));
        // A bearer's token, whatever the case of the word.
        for scheme in ["bearer", "BEARER", "Bearer"] {
            let answer = hello(format!("authorization: {scheme} {writer}\r\n"));
            assert!(answer.starts_with("HTTP/1.1 200"), "{scheme}: {answer}");
        }
        // Chunks, two lengths, a space before a colon, a folded line, a line with no colon, a length not in digits: refused, never guessed at.
        let chunked = ask(format!("POST /v1/presence HTTP/1.1\r\nAuthorization: Bearer {writer}\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{{}}\r\n0\r\n\r\n"));
        assert!(chunked.starts_with("HTTP/1.1 501"), "{chunked}");
        let twice = ask(format!("POST /v1/presence HTTP/1.1\r\nAuthorization: Bearer {writer}\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{{}}"));
        assert!(twice.starts_with("HTTP/1.1 400"), "{twice}");
        for headers in [format!("Authorization : Bearer {writer}\r\n"), format!("Authorization: Bearer\r\n {writer}\r\n"), "Content-Length 0\r\n".into(), "Content-Length: +0\r\n".into()] {
            let answer = hello(headers.clone());
            assert!(answer.starts_with("HTTP/1.1 400"), "{headers:?}: {answer}");
        }
        // A protocol that cannot be read is another protocol, not none.
        let other = hello(format!("Authorization: Bearer {writer}\r\nWisp-Protocol: one\r\n"));
        assert!(other.starts_with("HTTP/1.1 426") && other.contains("升级"), "{other}");
        let same = hello(format!("Authorization: Bearer {writer}\r\nWisp-Protocol: {PROTOCOL}\r\n"));
        assert!(same.starts_with("HTTP/1.1 200"), "{same}");
    }
}
