//! `wisp serve`'s listener and a member's way to it (`wisp_core::serve`). The listener is the standard library's
//! `TcpListener` with one thread a connection and a request a connection: what a group of a few people sends is
//! small and seldom, and a server library would be the one dependency here that only this needs. A request's
//! token is read from its `Authorization` header and handed to the engine, never written anywhere.
//!
//! A request is read by its head first, each line and all of them bounded, and the engine says from the head alone
//! whether its body is read and how long it may be (`Server::admit`): nobody without a token makes the server read
//! or hold a byte of a body. How many connections are answered at once, and how long each may take, are `Bounds`.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use wisp_core::serve::{self, Carrier, PROTOCOL, PROTOCOL_HEADER, Request, Response, Server};

/// The most an answer may carry as a client reads it: a full text of a paper is the largest thing sent.
const MOST: usize = serve::FILE_BODY;
/// The longest request line or header line, and the header lines together.
const LINE_MOST: usize = 8 << 10;
const HEAD_MOST: usize = 64 << 10;
/// How long, and how much, the rest of a request refused unread is let go of before its connection closes.
const LINGER: Duration = Duration::from_secs(2);
const LINGER_MOST: usize = 1 << 20;

/// What one connection may take of the server.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Connections answered at once; one more is told the server is busy (503).
    pub connections: usize,
    /// The longest any one read or write waits.
    pub idle: Duration,
    /// By when, after a connection began, its request line and headers have come.
    pub head: Duration,
    /// By when, after a connection began, its body has come; the answer has as long from when it starts.
    pub whole: Duration,
}

impl Default for Bounds {
    fn default() -> Bounds {
        Bounds { connections: 32, idle: Duration::from_secs(30), head: Duration::from_secs(10), whole: Duration::from_secs(600) }
    }
}

/// Answer requests on `listener` until the process ends; `heard` is told of each one (method, path, status), the
/// token left out.
pub fn listen(listener: TcpListener, server: Arc<Server>, heard: Arc<dyn Fn(&str, &str, u16) + Send + Sync>) {
    listen_within(listener, server, heard, Bounds::default())
}

/// `listen`, each connection within `bounds`.
pub fn listen_within(listener: TcpListener, server: Arc<Server>, heard: Arc<dyn Fn(&str, &str, u16) + Send + Sync>, bounds: Bounds) {
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        if open.load(Ordering::SeqCst) >= bounds.connections {
            busy(stream);
            continue;
        }
        let place = Place::taken(&open);
        let (server, heard) = (server.clone(), heard.clone());
        // A thread that cannot be made drops its connection, and gives its place back with it.
        let _ = std::thread::Builder::new().name("wisp-serve".into()).spawn(move || {
            let _place = place;
            answer(stream, &server, &*heard, bounds);
        });
    }
}

/// Bind `address` (`127.0.0.1:4877`, `0.0.0.0:4877`) and say where it listens.
pub fn bind(address: &str) -> Result<(TcpListener, SocketAddr), String> {
    let listener = TcpListener::bind(address).map_err(|e| format!("无法在 {address} 上监听：{e}"))?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    Ok((listener, at))
}

/// A connection's place among those answered at once, given back when it ends.
struct Place(Arc<AtomicUsize>);

impl Place {
    fn taken(open: &Arc<AtomicUsize>) -> Place {
        open.fetch_add(1, Ordering::SeqCst);
        Place(open.clone())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A connection past the bound, answered on the listening thread: what it sent at once let go of, a sentence, closed.
fn busy(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = stream.read(&mut [0; 4 << 10]);
    let _ = write_response(&mut stream, &said(503, "服务器正忙：同时连着的人太多，请稍后再试。"));
    let _ = stream.shutdown(Shutdown::Write);
}

/// A connection whose every read and write waits at most `idle`, and none goes on past `until`.
struct Timed {
    stream: TcpStream,
    idle: Duration,
    until: Instant,
}

impl Timed {
    fn wait(&self) -> std::io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(std::io::Error::new(ErrorKind::TimedOut, "连接用时太久。")) }
        Ok(left.min(self.idle))
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.set_read_timeout(Some(self.wait()?))?;
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.set_write_timeout(Some(self.wait()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// One connection: its head, its body if the engine lets it in, the answer, and the connection closed.
fn answer(stream: TcpStream, server: &Server, heard: &dyn Fn(&str, &str, u16), bounds: Bounds) {
    let began = Instant::now();
    let mut reader = BufReader::new(Timed { stream, idle: bounds.idle, until: began + bounds.head });
    // Whether everything the request said it sends was read: if not, the rest is let go of before closing.
    let mut whole = false;
    let response = match read_head(&mut reader) {
        Err(refused) => refused,
        Ok(Head { mut request, length, asks }) => {
            let response = match server.admit(&request, length) {
                Err(refused) => refused,
                Ok(()) => {
                    reader.get_mut().until = began + bounds.whole;
                    match read_body(&mut reader, length, asks) {
                        Ok(body) => {
                            (whole, request.body) = (true, body);
                            server.handle(&request)
                        }
                        Err(refused) => refused,
                    }
                }
            };
            heard(&request.method, &request.path, response.status);
            response
        }
    };
    let mut timed = reader.into_inner();
    timed.until = Instant::now() + bounds.whole;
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
fn line(reader: &mut impl BufRead, most: usize) -> std::io::Result<Option<String>> {
    let mut bytes = vec![];
    reader.by_ref().take(most as u64).read_until(b'\n', &mut bytes)?;
    if !bytes.ends_with(b"\n") && bytes.len() >= most { return Ok(None) }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

fn read_head(reader: &mut BufReader<Timed>) -> Result<Head, Response> {
    let first = line(reader, LINE_MOST).map_err(unread)?.ok_or_else(|| said(414, "请求的地址太长。"))?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    if method.is_empty() || !target.starts_with('/') { return Err(said(400, "请求读不出来。")) }
    let (path, query) = target.split_once('?').map_or((target.clone(), String::new()), |(p, q)| (p.to_string(), q.to_string()));
    let (mut length, mut token, mut protocol, mut asks) = (0usize, String::new(), None, false);
    let mut seen = 0;
    loop {
        let Some(header) = line(reader, LINE_MOST.min(HEAD_MOST - seen)).map_err(unread)? else { return Err(said(431, "请求头太长。")) };
        seen += header.len();
        if header.trim().is_empty() { break }
        let Some((name, value)) = header.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "content-length" => length = value.parse().map_err(|_| said(400, "请求的长度读不出来。"))?,
            "authorization" => token = value.strip_prefix("Bearer ").unwrap_or(value).trim().to_string(),
            "expect" => asks = value.eq_ignore_ascii_case("100-continue"),
            name if name == PROTOCOL_HEADER.to_ascii_lowercase() => protocol = value.parse().ok(),
            _ => {}
        }
    }
    Ok(Head { request: Request { method, path, query, token, protocol, body: vec![] }, length, asks })
}

fn read_body(reader: &mut BufReader<Timed>, length: usize, asks: bool) -> Result<Vec<u8>, Response> {
    // A client that asked first sends its body only once told it may.
    if asks && length > 0 { reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(unread)? }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(unread)?;
    Ok(body)
}

/// Let go of what the client still sends, for a moment and keeping none of it, before the connection closes: one
/// closed with bytes unread is reset, and a reset can lose the answer on its way to the client.
fn linger(timed: &mut Timed) {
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
    let reason = match response.status { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 408 => "Request Timeout", 413 => "Content Too Large", 414 => "URI Too Long", 426 => "Upgrade Required", 431 => "Request Header Fields Too Large", 500 => "Internal Server Error", 503 => "Service Unavailable", _ => "Error", };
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

    #[test]
    fn connections_past_the_bound_are_told_the_server_is_busy() {
        let (at, ..) = listening(Bounds { connections: 2, idle: Duration::from_millis(500), head: Duration::from_secs(1), ..Bounds::default() });
        // Two that connect and say nothing take both places; a third is told, in a sentence.
        let holders: Vec<TcpStream> = (0..2).map(|_| TcpStream::connect(&at).unwrap()).collect();
        let busy = exchange(&at, b"", Duration::from_secs(5));
        assert!(busy.starts_with("HTTP/1.1 503") && busy.contains("正忙"), "{busy}");
        // Their heads never come, so their places come back.
        let started = std::time::Instant::now();
        let freed = std::iter::repeat_with(|| exchange(&at, b"GET /v1/hello HTTP/1.1\r\n\r\n", Duration::from_secs(5))).take(100).find(|answer| { std::thread::sleep(Duration::from_millis(50)); !answer.starts_with("HTTP/1.1 503") });
        assert!(freed.as_deref().is_some_and(|answer| answer.starts_with("HTTP/1.1 401")), "{freed:?}");
        assert!(started.elapsed() < Duration::from_secs(6));
        drop(holders);
    }

    #[test]
    fn a_client_that_does_not_read_its_answer_gives_its_place_back() {
        let (at, central, writer, _) = listening(Bounds { connections: 1, idle: Duration::from_millis(500), head: Duration::from_secs(2), whole: Duration::from_secs(3) });
        let name = format!("{}.pdf", "a".repeat(64));
        let files = serve::files_dir(&central).join("files");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join(&name), vec![0u8; 32 << 20]).unwrap();
        // A client asks for a large file and never reads it: while the answer waits on it, the one place is taken.
        let mut stuck = TcpStream::connect(&at).unwrap();
        stuck.write_all(format!("GET /v1/files/{name} HTTP/1.1\r\nAuthorization: Bearer {writer}\r\n\r\n").as_bytes()).unwrap();
        let busy = exchange(&at, b"", Duration::from_secs(5));
        assert!(busy.starts_with("HTTP/1.1 503"), "{busy}");
        // The answer gives up on it, and the place is free again.
        let started = std::time::Instant::now();
        let freed = std::iter::repeat_with(|| exchange(&at, b"GET /v1/hello HTTP/1.1\r\n\r\n", Duration::from_secs(5))).take(100).find(|answer| { std::thread::sleep(Duration::from_millis(50)); !answer.starts_with("HTTP/1.1 503") });
        assert!(freed.as_deref().is_some_and(|answer| answer.starts_with("HTTP/1.1 401")), "{freed:?}");
        assert!(started.elapsed() < Duration::from_secs(6));
        drop(stuck);
    }
}
