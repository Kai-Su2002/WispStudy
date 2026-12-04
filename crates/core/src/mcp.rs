//! The Model Context Protocol face of `tools`: what to answer to one
//! JSON-RPC message. The transports are elsewhere, nothing here reads or
//! writes a stream: lines on stdin and stdout are the `wisp` binary's, and
//! Streamable HTTP, which the window serves on this computer, is
//! `wisp_net::mcp_serve`; what one of its requests is answered is `admit` and
//! `answer` here.

use crate::sources::{Download, Fetch};
use crate::tools;
use serde_json::{Value, json};
use std::path::Path;

/// Protocol revisions this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Wisp Study 的本地文献库。先用 list_libraries 看有哪些文献库，再用 library 参数指定其中一个；需要建库时用 create_library，使用返回的 id。\
import_pdf 导入本机 PDF 或文件夹，import_references 导入题录文件（BibTeX、RIS、EndNote、PubMed 等），import_zotero 读取本机 Zotero 数据库（zoteroLibrary 只导入其中一个文献库，zoteroCollections 只导入其中几个分类，list_zotero_libraries 列出有哪些）；这些操作不联网，PDF 和 Zotero 导入后必须检查 failed 及 results 中的 problems。\
查出处时先 search_fulltext，再用 read_fulltext 读命中的页面核对上下文；没有保存全文的文献只有书目信息和摘要。\
用户提到划线、高亮、方框、便签、标注或阅读重点时用 list_pdf_annotations；quote 是选中原文，note 是用户笔记，不代表论文结论，页码属于 resourceId 指定的附件。\
用户要接着 Wisp Study 里的讨论往下做（「接着 Study 里刚才那段讨论」）时：list_libraries 的 openLibrary、openPaper、openConversation 是窗口正开着的文献库、文献和对话，用 read_conversation 读那次对话，再按其中的出处去读原文；openConversation 为 null（用户已经从对话切到了 PDF 或别的页面），或者用户指的不是正开着的那次时，用 list_note_sources（paperId 填 openPaper，留空是文献库的对话）找对话 ID，最近的在最前。\
收录判断（screening）由用户本人决定，只有三种：included（已纳入，进入文献列表）、irrelevant（排除，只用来挡住重复导入）、uncertain（不确定，留在「筛选」里等下一轮）；界面上的名称见 library_status 的 labels。\nsearch_online 只是试检索，不写入；save_search、run_search、undo_import 会改动文献库，新导入的文献都是「待判断」。\n筛选文献时，逐篇读记录和全文后用 suggest_screening 提出建议（附理由和逐字引文）；建议不会改变收录判断，用户在窗口里确认。";

/// How this server runs: how its tools reach the network, and whether the
/// tools that change a library are offered at all.
pub struct Server<'a> {
    pub fetch: Fetch<'a>,
    pub download: Download<'a>,
    /// Notion and web search, where the front end has them.
    pub reach: tools::Reach<'a>,
    pub read_only: bool,
}

/// The reply to a message, or `None` when it asks for none (a notification,
/// or a response to something this server never sent).
pub fn handle(root: &Path, message: &Value, server: &Server) -> Option<Value> {
    let method = message["method"].as_str()?;
    let id = message.get("id").filter(|id| !id.is_null())?.clone();
    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            Ok(json!({
                "protocolVersion": VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]),
                "capabilities": {"tools": {}},
                // `contract`: the version of what an extension may count on (`extension::CONTRACT`), as `wisp version` says it.
                "serverInfo": {"name": "wisp-study", "title": "Wisp Study", "version": env!("CARGO_PKG_VERSION"), "contract": crate::extension::CONTRACT},
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools::catalog().iter().filter(|t| !(server.read_only && t.writes)).map(|t| json!({"name": t.name, "title": t.title, "description": t.description, "inputSchema": t.input_schema, "annotations": {"readOnlyHint": !t.writes}})).collect::<Vec<_>>()})),
        "tools/call" => match params["name"].as_str() {
            None => Err((-32602, "tools/call needs the name of a tool".to_string())),
            Some(name) => {
                let empty = json!({});
                let args = if params["arguments"].is_null() { &empty } else { &params["arguments"] };
                // A failed tool is a result the model reads and recovers from, not a protocol error.
                let refused = server.read_only && tools::catalog().iter().any(|t| t.name == name && t.writes);
                let outcome = if refused { Err(format!("这个 MCP 服务以只读方式启动，不能使用 {name}。")) } else { tools::call_with(root, name, args, server.fetch, server.download, server.reach) };
                Ok(match outcome {
                    Ok(value) => json!({"content": [{"type": "text", "text": value.to_string()}], "structuredContent": value, "isError": false}),
                    Err(error) => json!({"content": [{"type": "text", "text": error}], "isError": true}),
                })
            }
        },
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, text)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}),
    })
}

/// Whom a client that says hello with `message` writes as, at the asking of the person whose installation this is
/// (`changes`); `None` for any other message. The transport keeps it: `wisp mcp` for its process, HTTP in the session.
pub fn agent(message: &Value) -> Option<String> {
    (message["method"] == "initialize").then(|| named(message["params"]["clientInfo"]["name"].as_str().unwrap_or("")))
}

fn named(client: &str) -> String {
    let client: String = client.trim().chars().take(CLIENT_MOST).collect();
    format!("MCP · {}", if client.is_empty() { "MCP" } else { &client })
}

/// The longest name of a client that is kept, in characters.
const CLIENT_MOST: usize = 80;

// ---- Streamable HTTP, as the window serves it

/// The one path it is served at, and the port unless the person chose another.
pub const PATH: &str = "/mcp";
pub const PORT: u16 = 4878;
/// The longest message taken.
pub const BODY_MOST: usize = 16 << 20;

/// A request's head, as far as it matters here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub method: String,
    pub path: String,
    /// The page of a browser it came from, if it did.
    pub origin: Option<String>,
    /// What `Authorization: Bearer` carried.
    pub token: String,
    /// `Mcp-Session-Id`, as `answer` gave it.
    pub session: String,
    /// How long its body says it is.
    pub length: usize,
}

/// What a request is answered: a status, the session a client that said hello is in from now on, and JSON or nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub session: Option<String>,
    pub body: Option<Value>,
}

impl Answer {
    /// Turned away, and why.
    pub fn refused(status: u16, why: &str) -> Answer {
        Answer { status, session: None, body: Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32000, "message": why}})) }
    }
}

/// A token for the programs of this computer, made once and kept in the settings.
pub fn new_token() -> Result<String, String> {
    crate::serve::new_token().map_err(|e| format!("{e:#}"))
}

/// Whether a request is answered at all, said from its head: nothing of a body is read before. The tools write to the
/// libraries and read files, so being on this computer is not enough: a page in a browser is too, and so is whoever
/// else is signed in. What lets a program in is the token the person gave it.
pub fn admit(asked: &Asked, token: &str) -> Result<(), Answer> {
    if asked.path.trim_end_matches('/') != PATH { return Err(Answer::refused(404, &format!("MCP 服务在 {PATH}。"))) }
    if asked.origin.as_deref().is_some_and(|origin| !of_this_computer(origin)) { return Err(Answer::refused(403, "不接受网页发来的请求。")) }
    if token.is_empty() || crate::serve::hashed(&asked.token) != crate::serve::hashed(token) { return Err(Answer::refused(401, "令牌不对：请在 Wisp Study 的「设置 › 通用」里重新复制 MCP 配置。")) }
    // There is nothing this server says unasked, so no stream to open (GET), and it holds no session to end (DELETE).
    if asked.method != "POST" { return Err(Answer::refused(405, "只接受 POST。")) }
    if asked.length > BODY_MOST { return Err(Answer::refused(413, "请求太大。")) }
    Ok(())
}

fn of_this_computer(origin: &str) -> bool {
    let Some((_, host)) = origin.split_once("://") else { return false };
    let host = host.split('/').next().unwrap_or_default();
    let host = if host.starts_with('[') { host.split_inclusive(']').next().unwrap_or_default() } else { host.split(':').next().unwrap_or_default() };
    ["localhost", "127.0.0.1", "[::1]"].contains(&host)
}

/// What an admitted request is answered. The session is the client's name and nothing else, so it holds over a
/// restart of the app and there is nothing to keep; whoever holds the token may call themself anything anyway.
pub fn answer(root: &Path, session: &str, body: &[u8], server: &Server) -> Answer {
    let message: Value = match serde_json::from_slice(body) {
        Ok(message) => message,
        Err(err) => return Answer { status: 400, session: None, body: Some(parse_error(&err.to_string())) },
    };
    let hello = agent(&message);
    let acting = hello.clone().unwrap_or_else(|| whose(session));
    let reply = crate::changes::acting_as(&acting, || match &message {
        // Several in one request, as the revision of 2025-03-26 allows.
        Value::Array(messages) => Some(messages.iter().filter_map(|message| handle(root, message, server)).collect::<Vec<_>>()).filter(|replies| !replies.is_empty()).map(Value::Array),
        message => handle(root, message, server),
    });
    Answer { status: if reply.is_some() { 200 } else { 202 }, session: hello.map(|agent| crate::serve::hex(agent.as_bytes())), body: reply }
}

/// Whom a session is of (`answer` made it); one that cannot be read is of a client without a name.
fn whose(session: &str) -> String {
    let bytes: Option<Vec<u8>> = (0..session.len()).step_by(2).map(|at| u8::from_str_radix(session.get(at..at + 2)?, 16).ok()).collect();
    bytes.and_then(|bytes| String::from_utf8(bytes).ok()).and_then(|agent| agent.strip_prefix("MCP · ").map(named)).unwrap_or_else(|| named(""))
}

/// What an AI client's MCP settings are given to reach this server.
pub fn client_config(url: &str, token: &str) -> String {
    serde_json::to_string_pretty(&json!({"mcpServers": {"wisp-study": {"type": "http", "url": url, "headers": {"Authorization": format!("Bearer {token}")}}}})).unwrap_or_default()
}

/// The reply to a line that is not JSON.
pub fn parse_error(detail: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {detail}")}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_let_in_over_http() {
        let token = new_token().unwrap();
        assert!(token.len() > 40 && token != new_token().unwrap());
        let good = Asked { method: "POST".into(), path: PATH.into(), token: token.clone(), ..Default::default() };
        let status = |asked: &Asked, token: &str| admit(asked, token).map_or_else(|refused| refused.status, |()| 200);
        assert_eq!(status(&good, &token), 200);
        assert_eq!(status(&Asked { path: "/mcp/".into(), ..good.clone() }, &token), 200);
        assert_eq!(status(&Asked { path: "/.well-known/oauth-protected-resource".into(), ..good.clone() }, &token), 404);
        for wrong in ["", "wisp_00"] { assert_eq!(status(&Asked { token: wrong.into(), ..good.clone() }, &token), 401) }
        // A server without a token lets nobody in, those without one included.
        assert_eq!(status(&Asked { token: String::new(), ..good.clone() }, ""), 401);
        assert_eq!(status(&Asked { method: "GET".into(), ..good.clone() }, &token), 405);
        assert_eq!(status(&Asked { length: BODY_MOST + 1, ..good.clone() }, &token), 413);
        for (origin, expected) in [("http://localhost:6274", 200), ("http://127.0.0.1", 200), ("http://[::1]:80", 200), ("https://evil.example", 403), ("http://localhost.evil.example", 403), ("null", 403)] {
            assert_eq!(status(&Asked { origin: Some(origin.into()), ..good.clone() }, &token), expected, "{origin}");
        }
    }

    #[test]
    fn a_session_over_http_writes_as_its_client_and_nobody_else_does() {
        let (root, _) = tools::tests::sample();
        let server = Server { fetch: &tools::tests::offline, download: &tools::tests::no_download, reach: tools::Reach::default(), read_only: false };
        let post = |session: &str, message: Value| answer(&root, session, message.to_string().as_bytes(), &server);
        let hello = post("", json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "克劳德 Code"}}}));
        let session = hello.session.unwrap();
        assert_eq!((hello.status, hello.body.unwrap()["result"]["serverInfo"]["name"].as_str()), (200, Some("wisp-study")));
        assert!(session.bytes().all(|b| b.is_ascii_graphic()));
        assert_eq!((whose(&session).as_str(), whose("").as_str(), whose("é1").as_str(), whose("abc").as_str()), ("MCP · 克劳德 Code", "MCP · MCP", "MCP · MCP", "MCP · MCP"));
        // A notification asks for no reply.
        assert_eq!(post(&session, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), Answer { status: 202, session: None, body: None });
        let both = post(&session, json!([{"id": 2, "method": "ping"}, {"method": "notifications/initialized"}, {"id": 3, "method": "ping"}]));
        assert_eq!(both.body.unwrap().as_array().map(Vec::len), Some(2));
        assert_eq!(answer(&root, &session, b"{not json", &server).status, 400);

        // Who a store opened meanwhile writes as: the client on the thread that answers it, the person everywhere else.
        let writes_as = || crate::store::Store::in_memory(&root).unwrap().agent();
        assert_eq!(writes_as(), "");
        crate::changes::acting_as(&whose(&session), || {
            assert_eq!(writes_as(), "MCP · 克劳德 Code");
            assert_eq!(std::thread::scope(|s| s.spawn(writes_as).join().unwrap()), "");
        });
        assert_eq!(writes_as(), "");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn what_a_client_is_given() {
        let config: Value = serde_json::from_str(&client_config("http://127.0.0.1:4878/mcp", "wisp_1")).unwrap();
        let ours = &config["mcpServers"]["wisp-study"];
        assert_eq!((ours["url"].as_str(), ours["headers"]["Authorization"].as_str()), (Some("http://127.0.0.1:4878/mcp"), Some("Bearer wisp_1")));
    }

    #[test]
    fn a_session() {
        let (root, id) = tools::tests::sample();
        let server = Server { fetch: &tools::tests::offline, download: &tools::tests::no_download, reach: tools::Reach::default(), read_only: false };
        let ask = |message: Value| handle(&root, &message, &server);
        let hello = ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}})).unwrap();
        assert_eq!((hello["id"].as_i64(), hello["result"]["protocolVersion"].as_str()), (Some(1), Some("2025-03-26")));
        assert!(hello["result"]["capabilities"]["tools"].is_object());
        assert_eq!(hello["result"]["serverInfo"]["contract"], crate::extension::CONTRACT);
        // An unknown revision gets the newest one this server speaks.
        assert_eq!(ask(json!({"id": "a", "method": "initialize", "params": {"protocolVersion": "1999-01-01"}})).unwrap()["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(ask(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), None);
        assert_eq!(ask(json!({"jsonrpc": "2.0", "id": 9, "result": {}})), None);
        assert_eq!(ask(json!({"id": 2, "method": "ping"})).unwrap()["result"], json!({}));

        let listed = ask(json!({"id": 3, "method": "tools/list"})).unwrap();
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"search_fulltext") && listed["result"]["tools"][0]["inputSchema"]["type"] == "object");
        assert!(tools::OUTSIDE.iter().all(|name| names.contains(name)));

        let called = ask(json!({"id": 4, "method": "tools/call", "params": {"name": "get_paper", "arguments": {"id": id}}})).unwrap();
        assert_eq!((called["result"]["isError"].as_bool(), called["result"]["structuredContent"]["title"].as_str()), (Some(false), Some("Root stem cell niche")));
        assert!(called["result"]["content"][0]["text"].as_str().unwrap().contains("Root stem cell niche"));
        // No arguments at all is an empty object.
        assert_eq!(ask(json!({"id": 5, "method": "tools/call", "params": {"name": "list_libraries"}})).unwrap()["result"]["structuredContent"]["libraries"][0]["name"], "根");
        let failed = ask(json!({"id": 6, "method": "tools/call", "params": {"name": "get_paper", "arguments": {"id": "P-none"}}})).unwrap();
        assert_eq!(failed["result"]["isError"], true);
        assert!(failed["result"]["content"][0]["text"].as_str().unwrap().contains("文献不存在"));

        assert_eq!(ask(json!({"id": 7, "method": "tools/call", "params": {}})).unwrap()["error"]["code"], -32602);
        assert_eq!(ask(json!({"id": 8, "method": "resources/list"})).unwrap()["error"]["code"], -32601);
        assert_eq!(parse_error("x")["error"]["code"], -32700);

        // Read-only: the tools that change a library are neither listed nor callable.
        let annotated = listed["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "run_search").unwrap();
        assert_eq!(annotated["annotations"]["readOnlyHint"], false);
        let reader = Server { fetch: &tools::tests::offline, download: &tools::tests::no_download, reach: tools::Reach::default(), read_only: true };
        let listed = handle(&root, &json!({"id": 9, "method": "tools/list"}), &reader).unwrap();
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"search_online") && !names.contains(&"run_search") && !names.contains(&"save_search"));
        // An extension that only looks finds; adding is left out.
        assert!(names.contains(&"find_paper") && !names.contains(&"add_paper") && !names.contains(&"add_files"));
        let refused = handle(&root, &json!({"id": 10, "method": "tools/call", "params": {"name": "save_search", "arguments": {"source": "pubmed", "query": "x"}}}), &reader).unwrap();
        assert_eq!(refused["result"]["isError"], true);
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("只读"));
        for name in ["create_library", "import_pdf", "import_references", "import_zotero"] {
            assert!(!names.contains(&name));
            let refused = handle(&root, &json!({"id": 11, "method": "tools/call", "params": {"name": name, "arguments": {"name": "Blocked", "path": "unused"}}}), &reader).unwrap();
            assert_eq!(refused["result"]["isError"], true);
            assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("只读"));
        }
        assert_eq!(crate::libraries::list(&root).len(), 1);
        std::fs::remove_dir_all(root).ok();
    }
}
