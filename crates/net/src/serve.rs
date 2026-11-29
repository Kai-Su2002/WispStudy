//! `wisp serve`'s listener and a member's way to it (`wisp_core::serve`). The listener is the standard library's
//! `TcpListener` with one thread a connection and a request a connection: what a group of a few people sends is
//! small and seldom, and a server library would be the one dependency here that only this needs. A request's
//! token is read from its `Authorization` header and handed to the engine, never written anywhere.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use wisp_core::serve::{self, Carrier, PROTOCOL, PROTOCOL_HEADER, Request, Response, Server};

/// The most a request may carry: a full text of a paper is the largest thing sent.
const MOST: usize = 512 << 20;

/// Answer requests on `listener` until the process ends; `heard` is told of each one (method, path, status), the
/// token left out.
pub fn listen(listener: TcpListener, server: Arc<Server>, heard: Arc<dyn Fn(&str, &str, u16) + Send + Sync>) {
    for stream in listener.incoming().flatten() {
        let (server, heard) = (server.clone(), heard.clone());
        std::thread::spawn(move || {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
            let mut stream = stream;
            let response = match read_request(&mut stream) {
                Ok(request) => {
                    let response = server.handle(&request);
                    heard(&request.method, &request.path, response.status);
                    response
                }
                Err(error) => Response { status: 400, content_type: "application/json; charset=utf-8", body: serde_json::json!({ "error": error }).to_string().into_bytes() },
            };
            let _ = write_response(&mut stream, &response);
        });
    }
}

/// Bind `address` (`127.0.0.1:4877`, `0.0.0.0:4877`) and say where it listens.
pub fn bind(address: &str) -> Result<(TcpListener, SocketAddr), String> {
    let listener = TcpListener::bind(address).map_err(|e| format!("无法在 {address} 上监听：{e}"))?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    Ok((listener, at))
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    if method.is_empty() || !target.starts_with('/') { return Err("请求读不出来。".into()) }
    let (path, query) = target.split_once('?').map_or((target.clone(), String::new()), |(p, q)| (p.to_string(), q.to_string()));
    let (mut length, mut token, mut protocol) = (0usize, String::new(), None);
    let mut seen = 0;
    loop {
        let mut header = String::new();
        let read = reader.read_line(&mut header).map_err(|e| e.to_string())?;
        seen += read;
        if read == 0 || header.trim().is_empty() { break }
        if seen > 64 << 10 { return Err("请求头太长。".into()) }
        let Some((name, value)) = header.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "content-length" => length = value.parse().map_err(|_| "请求的长度读不出来。".to_string())?,
            "authorization" => token = value.strip_prefix("Bearer ").unwrap_or(value).trim().to_string(),
            name if name == PROTOCOL_HEADER.to_ascii_lowercase() => protocol = value.parse().ok(),
            _ => {}
        }
    }
    if length > MOST { return Err("请求太大。".into()) }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(Request { method, path, query, token, protocol, body })
}

fn write_response(stream: &mut TcpStream, response: &Response) -> std::io::Result<()> {
    let reason = match response.status { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 426 => "Upgrade Required", _ => "Error" };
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
        let mut response = self.agent.post(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).header("Content-Type", "application/json").send(body.to_string()).map_err(|e| self.fail(e))?;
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
        let mut response = self.agent.put(format!("{}{path}", self.url)).header("Authorization", format!("Bearer {}", self.token)).header(PROTOCOL_HEADER, PROTOCOL.to_string()).send(bytes).map_err(|e| self.fail(e))?;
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
}
