//! The tools over MCP's Streamable HTTP, on this computer only: what 设置 › 通用 › MCP 服务 starts and stops. `wisp mcp`
//! is the same over stdin and stdout, run by the client; this one the window runs, so a client needs an address and
//! a token and no path to a program.
//!
//! One thread a connection and a request a connection, as `serve` has it and with its way of reading a request.
//! Who is let in and what is answered is the engine's (`wisp_core::mcp`). A call is answered in one piece when its
//! tool is done; there is no stream.

use crate::serve::{Bounds, Timed, allowance, header, line, linger, read_body, LINE_MOST};
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use wisp_core::mcp::{self, Answer, Asked};

/// The most connections at once; one more is closed unread.
const MOST: usize = 64;

/// Run around the answering of each request, on its thread: the window keeps the system from putting the app to rest.
pub type Around = Arc<dyn Fn(&mut dyn FnMut()) + Send + Sync>;

struct Shared {
    root: RwLock<PathBuf>,
    token: String,
    around: Around,
    stopped: AtomicBool,
    alive: AtomicUsize,
}

/// The server while it runs; dropped, it stops, and its port is free again.
pub struct Running {
    at: SocketAddr,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Answer whoever holds `token` on `port` of this computer (0: any free one) about the libraries in `root`.
pub fn start(port: u16, token: &str, root: &Path, around: Around) -> std::io::Result<Running> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let at = listener.local_addr()?;
    let shared = Arc::new(Shared { root: RwLock::new(root.to_path_buf()), token: token.to_string(), around, stopped: AtomicBool::new(false), alive: AtomicUsize::new(0) });
    let thread = std::thread::Builder::new().name("wisp-mcp".into()).spawn({
        let shared = shared.clone();
        move || listen(listener, shared)
    })?;
    Ok(Running { at, shared, thread: Some(thread) })
}

impl Running {
    pub fn port(&self) -> u16 {
        self.at.port()
    }

    pub fn url(&self) -> String {
        format!("http://{}{}", self.at, mcp::PATH)
    }

    /// Answer about the libraries of another data folder from the next request on.
    pub fn set_root(&self, root: &Path) {
        *self.shared.root.write().unwrap_or_else(PoisonError::into_inner) = root.to_path_buf();
    }
}

impl Drop for Running {
    /// No more is taken; a call being answered is answered to its end.
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        // The thread waits for a connection: it is given one, and then closes the port.
        let woken = TcpStream::connect_timeout(&self.at, Duration::from_secs(1)).is_ok();
        if woken && let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

fn listen(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopped.load(Ordering::SeqCst) { return }
        let Ok(stream) = stream else {
            // Out of files, most likely: not asked again at once, over and over.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let place = Place(shared.clone());
        if shared.alive.fetch_add(1, Ordering::SeqCst) >= MOST { continue }
        let _ = std::thread::Builder::new().name("wisp-mcp-call".into()).spawn(move || one(stream, &place.0));
    }
}

/// A connection's place among `MOST`, given back when its thread ends, however it does.
struct Place(Arc<Shared>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.alive.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One connection: its head, its body if it is let in, the answer, and the connection closed.
fn one(stream: TcpStream, shared: &Shared) {
    let bounds = Bounds::default();
    let mut reader = BufReader::new(Timed { stream, idle: bounds.head, until: Instant::now() + bounds.head, gone: Arc::default() });
    let mut whole = false;
    let answer = read_head(&mut reader).and_then(|(asked, asks)| {
        mcp::admit(&asked, &shared.token)?;
        let timed = reader.get_mut();
        (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, asked.length));
        let body = read_body(&mut reader, asked.length, asks).map_err(refused)?;
        whole = true;
        let root = shared.root.read().unwrap_or_else(PoisonError::into_inner).clone();
        let server = mcp::Server { fetch: &crate::get_text, download: &crate::download, reach: crate::reach(), read_only: false };
        let mut answer = None;
        (shared.around)(&mut || answer = Some(mcp::answer(&root, &asked.session, &body, &server)));
        answer.ok_or_else(|| Answer::refused(500, "没有回答。"))
    });
    let answer = answer.unwrap_or_else(|refused| refused);
    let body = answer.body.as_ref().map(|body| body.to_string()).unwrap_or_default();
    let mut timed = reader.into_inner();
    (timed.idle, timed.until) = (bounds.idle, Instant::now() + allowance(bounds, body.len()));
    let _ = write(&mut timed, &answer, &body);
    if !whole { linger(&mut timed) }
}

/// A request that could not be read, in the words `serve` has for it.
fn refused(response: wisp_core::serve::Response) -> Answer {
    let said = serde_json::from_slice::<serde_json::Value>(&response.body).ok().and_then(|body| body["error"].as_str().map(str::to_string));
    Answer::refused(response.status, &said.unwrap_or_default())
}

/// The head, and whether the client waits to hear it may send its body.
fn read_head(reader: &mut BufReader<Timed>) -> Result<(Asked, bool), Answer> {
    let first = line(reader, LINE_MOST).ok().flatten().ok_or_else(|| Answer::refused(400, "请求读不出来。"))?;
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let mut asked = Asked { method: method.into(), path: target.split('?').next().unwrap_or_default().into(), ..Default::default() };
    let (mut seen, mut asks) = (0, false);
    while let Some((name, value)) = header(reader, &mut seen).map_err(refused)? {
        match name.as_str() {
            "content-length" => asked.length = value.parse().map_err(|_| Answer::refused(400, "请求的长度读不出来。"))?,
            "transfer-encoding" => return Err(Answer::refused(411, "不收分块传送（Transfer-Encoding）的请求：请给出 Content-Length。")),
            "authorization" => asked.token = value.split_once(' ').filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map_or("", |(_, token)| token).trim().into(),
            "origin" => asked.origin = Some(value),
            "mcp-session-id" => asked.session = value,
            "expect" => asks = value.eq_ignore_ascii_case("100-continue"),
            _ => {}
        }
    }
    Ok((asked, asks))
}

fn write(stream: &mut impl Write, answer: &Answer, body: &str) -> std::io::Result<()> {
    let reason = match answer.status { 200 => "OK", 202 => "Accepted", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 411 => "Length Required", 413 => "Content Too Large", _ => "Error" };
    let mut head = format!("HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n", answer.status, body.len());
    if !body.is_empty() { head += "Content-Type: application/json\r\n" }
    if answer.status == 401 { head += "WWW-Authenticate: Bearer\r\n" }
    if answer.status == 405 { head += "Allow: POST\r\n" }
    if let Some(session) = &answer.session { head += &format!("Mcp-Session-Id: {session}\r\n") }
    stream.write_all(format!("{head}\r\n{body}").as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn folder() -> PathBuf {
        let root = std::env::temp_dir().join(format!("wisp-mcp-serve-{}", wisp_core::model::new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }

    /// The status, the session and the JSON of one message sent to `url`.
    fn post(url: &str, token: &str, session: &str, message: &Value) -> (u16, String, Value) {
        let mut response = agent().post(url).header("Authorization", format!("Bearer {token}")).header("Mcp-Session-Id", session).header("Accept", "application/json, text/event-stream").send_json(message).unwrap();
        let session = response.headers().get("mcp-session-id").map(|id| id.to_str().unwrap().to_string()).unwrap_or_default();
        let body = response.body_mut().read_to_string().unwrap();
        (response.status().as_u16(), session, serde_json::from_str(&body).unwrap_or_default())
    }

    #[test]
    fn a_client_reaches_the_tools_until_the_server_is_stopped() {
        let (root, other) = (folder(), folder());
        let around: Around = Arc::new(|work| work());
        let server = start(0, "wisp_1", &root, around.clone()).unwrap();
        let (url, port) = (server.url(), server.port());
        assert_eq!(url, format!("http://127.0.0.1:{port}/mcp"));
        // The port is taken while it runs.
        assert!(start(port, "wisp_1", &root, around.clone()).is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse));

        let (status, session, hello) = post(&url, "wisp_1", "", &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "t"}}}));
        assert_eq!((status, hello["result"]["serverInfo"]["name"].as_str()), (200, Some("wisp-study")));
        assert!(!session.is_empty());
        assert_eq!(post(&url, "wisp_1", &session, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).0, 202);
        let call = |name: &str, args: Value| post(&url, "wisp_1", &session, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": args}})).2["result"]["structuredContent"].clone();
        assert_eq!(call("create_library", json!({"name": "根"}))["name"], "根");
        assert_eq!(call("list_libraries", json!({}))["libraries"].as_array().map(Vec::len), Some(1));
        // Another data folder is answered about without a new start.
        server.set_root(&other);
        assert_eq!(call("list_libraries", json!({}))["libraries"].as_array().map(Vec::len), Some(0));

        assert_eq!(post(&url, "wrong", &session, &json!({"id": 3, "method": "ping"})).0, 401);
        assert_eq!(agent().get(&url).header("Authorization", "Bearer wisp_1").call().unwrap().status().as_u16(), 405);
        assert_eq!(agent().post(&url).header("Authorization", "Bearer wisp_1").header("Origin", "https://evil.example").send("{}").unwrap().status().as_u16(), 403);

        drop(server);
        assert!(agent().get(&url).call().is_err());
        // And the port can be had again at once.
        drop(start(port, "wisp_1", &root, around).unwrap());
        for dir in [root, other] { std::fs::remove_dir_all(dir).ok(); }
    }
}
