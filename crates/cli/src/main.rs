//! `wisp`: the libraries without the window. Every tool in
//! `wisp_core::tools` is a subcommand that prints JSON, and `wisp mcp` serves
//! the same tools to an AI client over stdin and stdout. It reads the same
//! data folder as the app and can run while the app is open.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use wisp_core::settings::{Settings, default_root, settings_file};
use wisp_core::{mcp, tools};

fn overview() -> String {
    let mut out = String::from(
        "wisp：在命令行里使用 Wisp Study 的文献库，输出为 JSON。\n\n\
用法：wisp [--data-dir 文件夹] <命令> [参数]\n\n\
命令：\n  version              应用版本和对外约定的版本（JSON）\n  tools                列出全部工具及其参数\n  mcp                  在标准输入输出上提供 MCP 服务，供 AI 客户端连接\n  serve                把一个文献库作为小组的服务器：--library 文献库 --bind 0.0.0.0:4877\n  serve-token          给成员发令牌：--name 名字 --role owner|writer|reader；--revoke 名字 收回\n  connect              把这里的一个文献库连到小组的服务器：--url 地址 --token 令牌 [--library 文献库]\n  sync-server          和服务器同步一次 [--library 文献库]\n  <工具> --help        查看一个工具的参数\n\n工具：\n",
    );
    for tool in tools::catalog() {
        out.push_str(&format!("  {:<20} {}\n", tool.name, tool.description.split('。').next().unwrap_or("")));
    }
    out.push_str("\n不指定 --data-dir 时使用应用设置中的数据文件夹。\n");
    out
}

/// The data folder: the one given, else the one the app uses.
fn data_root(given: Option<PathBuf>) -> Result<PathBuf, String> {
    match given {
        Some(dir) => Ok(dir),
        None => Ok(Settings::load(&settings_file()).map_err(|e| format!("{e:#}"))?.data_root(&default_root())),
    }
}

/// Take `--data-dir DIR` (or `--data-dir=DIR`) out of the words, wherever it stands.
fn take_data_dir(words: &mut Vec<String>) -> Result<Option<PathBuf>, String> {
    let Some(at) = words.iter().position(|w| w == "--data-dir" || w.starts_with("--data-dir=")) else { return Ok(None) };
    let word = words.remove(at);
    if let Some((_, dir)) = word.split_once('=') { return Ok(Some(PathBuf::from(dir))) }
    if at >= words.len() { return Err("--data-dir 后面需要一个文件夹。".into()) }
    Ok(Some(PathBuf::from(words.remove(at))))
}

/// The value after `--name` among the words, or after `--name=`.
fn flag(words: &[String], name: &str) -> Option<String> {
    let at = words.iter().position(|w| w == name || w.starts_with(&format!("{name}=")))?;
    match words[at].split_once('=') { Some((_, value)) => Some(value.to_string()), None => words.get(at + 1).cloned() }
}

/// The library a server command is about: the one named, else the only one.
fn library_of(root: &Path, words: &[String]) -> Result<wisp_core::libraries::LibraryInfo, String> {
    tools::find_library(root, &flag(words, "--library").or_else(|| flag(words, "-l")).unwrap_or_default())
}

/// `wisp serve-token`, `connect`, `sync-server`: what they print. `serve` is not handled here: it does not end.
fn server_command(root: &Path, words: &[String]) -> Result<String, String> {
    let tokens = settings_file().with_file_name(wisp_core::serve::TOKENS_FILE);
    match words[0].as_str() {
        "serve-token" => {
            if let Some(name) = flag(words, "--revoke") {
                let taken = wisp_core::serve::revoke(&tokens, &name).map_err(|e| format!("{e:#}"))?;
                return Ok(format!("收回了 {taken} 个令牌。\n"));
            }
            let name = flag(words, "--name").ok_or("请用 --name 写上令牌给谁。")?;
            let role = flag(words, "--role").unwrap_or_else(|| wisp_core::serve::WRITER.into());
            let token = wisp_core::serve::make_token(&tokens, &name, &role).map_err(|e| format!("{e:#}"))?;
            Ok(format!("{token}\n（给 {name} 的令牌，角色 {role}。只显示这一次：服务器只记着它的散列，丢了就用 --revoke 收回再发一个。）\n"))
        }
        "connect" => {
            let info = library_of(root, words)?;
            let url = flag(words, "--url").ok_or("请用 --url 给出服务器的地址，例如 http://192.168.1.20:4877。")?;
            let token = flag(words, "--token").or_else(|| std::env::var("WISP_SERVER_TOKEN").ok()).ok_or("请用 --token 或 WISP_SERVER_TOKEN 给出令牌。")?;
            let client = wisp_net::serve::Client::new(&url, &token);
            let mut store = wisp_core::store::Store::open(&info.dir).map_err(|e| format!("{e:#}"))?;
            let (hello, round) = store.connect_server(&client.url, &client).map_err(|e| format!("{e:#}"))?;
            let mut settings = Settings::load(&settings_file()).map_err(|e| format!("{e:#}"))?;
            settings.keep_server(&info.id, &client.url, &token);
            settings.save(&settings_file()).map_err(|e| format!("{e:#}"))?;
            Ok(pretty(&kept_note(serde_json::json!({ "server": hello, "round": round }), &round.synced)))
        }
        _ => {
            let info = library_of(root, words)?;
            let settings = Settings::load(&settings_file()).map_err(|e| format!("{e:#}"))?;
            let server = settings.server_of(&info.id).ok_or("这个文献库没有连服务器：先用 wisp connect。")?;
            let client = wisp_net::serve::Client::new(&server.url, &server.token);
            let mut store = wisp_core::store::Store::open(&info.dir).map_err(|e| format!("{e:#}"))?;
            store.sync_server(&client, None).map(|round| pretty(&kept_note(serde_json::json!(round), &round.synced))).map_err(|e| format!("{e:#}"))
        }
    }
}

/// A reader is told in words that what they change stays on this computer: `sent: 0` alone reads as nothing to send.
fn kept_note(mut answer: serde_json::Value, synced: &wisp_core::share::Synced) -> serde_json::Value {
    if synced.role == wisp_core::serve::READER {
        let held = if synced.kept > 0 { format!("（这次有 {} 处）", synced.kept) } else { String::new() };
        answer["note"] = serde_json::json!(format!("你在这个服务器上是只读成员：在这里做的改动{held}只留在这台电脑上，不会发给小组。"));
    }
    answer
}

/// `wisp serve`: answer the group until the process is stopped.
fn serve_group(root: &Path, words: &[String]) -> Result<String, String> {
    let info = library_of(root, words)?;
    let tokens = settings_file().with_file_name(wisp_core::serve::TOKENS_FILE);
    let address = flag(words, "--bind").unwrap_or_else(|| "127.0.0.1:4877".into());
    let (listener, at) = wisp_net::serve::bind(&address)?;
    let grants = wisp_core::serve::read_grants(&tokens).map_err(|e| format!("{e:#}"))?;
    eprintln!("「{}」的服务器在 http://{at} 上（同步协议第 {} 版），{} 个令牌。用 wisp serve-token 给成员发令牌；Ctrl+C 停止。", info.name, wisp_core::serve::PROTOCOL, grants.len());
    let server = std::sync::Arc::new(wisp_core::serve::Server::new(&info.dir, &tokens));
    // Each request in a line, without its token.
    wisp_net::serve::listen(listener, server, std::sync::Arc::new(|method: &str, path: &str, status: u16| eprintln!("{} {method} {path} {status}", wisp_core::time::now_iso())));
    Ok(String::new())
}

/// What one invocation prints. `mcp` is not handled here: it does not end.
fn run(root: &Path, words: &[String]) -> Result<String, String> {
    let Some(command) = words.first() else { return Ok(overview()) };
    let catalog = tools::catalog();
    match command.as_str() {
        "help" | "--help" | "-h" => Ok(overview()),
        // What an extension checks before it relies on the tools (`docs/EXTENSIONS.md`).
        "version" | "--version" | "-V" => Ok(pretty(&wisp_core::extension::version(env!("CARGO_PKG_VERSION")))),
        "serve" => serve_group(root, words),
        "serve-token" | "connect" | "sync-server" => server_command(root, words),
        "tools" => Ok(pretty(&serde_json::json!(catalog.iter().map(|t| serde_json::json!({"name": t.name, "description": t.description, "inputSchema": t.input_schema})).collect::<Vec<_>>()))),
        name => {
            // `list-papers` is `list_papers`.
            let name = name.replace('-', "_");
            let Some(tool) = catalog.iter().find(|t| t.name == name) else { return Err(format!("没有这个命令：{command}。运行 wisp help 查看可用的命令。")) };
            if words[1..].iter().any(|w| w == "--help" || w == "-h") { return Ok(tools::usage(tool)) }
            let args = tools::cli_args(&tool.input_schema, &words[1..])?;
            tools::call_with(root, tool.name, &args, &wisp_net::get_text, &wisp_net::download, wisp_net::reach()).map(|value| pretty(&value))
        }
    }
}

fn pretty(value: &serde_json::Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

/// MCP over a pair of streams: one JSON-RPC message per line, each way.
fn serve(root: &Path, server: &mcp::Server, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() { continue }
        let reply = match serde_json::from_str::<serde_json::Value>(&line) {
            Ok(message) => {
                if let Some(agent) = mcp::agent(&message) { wisp_core::changes::set_process_agent(&agent) }
                mcp::handle(root, &message, server)
            }
            Err(err) => Some(mcp::parse_error(&err.to_string())),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn main() {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    // The proxy chosen in the app's settings holds here too; a settings file that cannot be read is reported by `data_root`.
    if let Ok(mut settings) = Settings::load(&settings_file()) {
        wisp_net::set_proxy(&settings.global_proxy());
        wisp_net::set_contact(settings.contact());
        // What is written here is this person's, from this installation, as in the window (`changes`).
        settings.device = wisp_core::settings::this_device(&wisp_core::settings::device_file(), &settings.device);
        if settings.ensure_member() { let _ = settings.save(&settings_file()); }
        wisp_core::changes::set_me(settings.me());
    }
    let result = take_data_dir(&mut words).and_then(data_root).and_then(|root| {
        if words.first().map(String::as_str) == Some("mcp") {
            // `wisp mcp --read-only` leaves out the tools that change a library.
            let server = mcp::Server { fetch: &wisp_net::get_text, download: &wisp_net::download, reach: wisp_net::reach(), read_only: words.iter().any(|w| w == "--read-only") };
            serve(&root, &server, std::io::stdin().lock(), std::io::stdout().lock()).map(|()| String::new()).map_err(|e| format!("MCP 连接中断：{e}"))
        } else {
            run(&root, &words)
        }
    });
    match result {
        Ok(text) => print!("{text}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use wisp_core::libraries;
    use wisp_core::model::{Paper, new_id};
    use wisp_core::store::Store;

    fn sample() -> (PathBuf, String) {
        let root = std::env::temp_dir().join(format!("wisp-cli-{}", new_id("T")));
        let info = libraries::create(&root, "根", "", "green").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let paper = store.add_paper(Paper { title: "Root stem cell niche".into(), ..Default::default() }).unwrap();
        let text = root.join("root.txt");
        std::fs::write(&text, "WOX5 marks the quiescent centre.").unwrap();
        store.import_file(&paper.id, &text, "fulltext").unwrap();
        (root, paper.id)
    }

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn commands() {
        let (root, id) = sample();
        let json = |line: &str| serde_json::from_str::<Value>(&run(&root, &words(line)).unwrap()).unwrap();
        assert_eq!(json("list_libraries")["libraries"][0]["name"], "根");
        assert_eq!(json("list-papers --query niche -l 根")["papers"][0]["id"], id.as_str());
        assert_eq!(json(&format!("get_paper {id}"))["title"], "Root stem cell niche");
        assert_eq!(json("search_fulltext wox5")["hits"][0]["page"], 1);
        assert!(json("tools").as_array().unwrap().iter().any(|t| t["name"] == "read_fulltext"));
        assert_eq!(json("version"), json!({"appVersion": env!("CARGO_PKG_VERSION"), "contract": wisp_core::extension::CONTRACT}));

        assert!(run(&root, &[]).unwrap().contains("search_fulltext"));
        assert!(run(&root, &words("get_paper --help")).unwrap().starts_with("wisp get_paper <id>"));
        assert!(run(&root, &words("get_paper P-none")).unwrap_err().contains("文献不存在"));
        assert!(run(&root, &words("frobnicate")).unwrap_err().contains("wisp help"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn creates_and_imports_from_paths_with_spaces() {
        let root = std::env::temp_dir().join(format!("wisp-cli-local-{}", new_id("T")));
        let invoke = |args: &[&str]| serde_json::from_str::<Value>(&run(&root, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()).unwrap();
        let created = invoke(&["create-library", "--name", "根 单细胞", "--topic", "Root cell atlas", "--color", "green"]);
        let id = created["id"].as_str().unwrap();
        assert_eq!(invoke(&["library_status", "-l", id])["topic"], "Root cell atlas");
        let source = root.join("引用 文献.bib");
        std::fs::write(&source, "@article{root, title={Root cell atlas}, doi={10.1234/root}}").unwrap();
        let args = ["import-references", "-l", id, "--path", source.to_str().unwrap()];
        assert_eq!(invoke(&args)["added"], 1);
        assert_eq!(invoke(&args)["skipped"], 1);
        assert_eq!(invoke(&["list_papers", "-l", id])["total"], 1);
        for name in ["create_library", "import_pdf", "import_references", "import_zotero"] {
            assert!(run(&root, &words(&format!("{name} --help"))).unwrap().starts_with(&format!("wisp {name}")));
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn data_dir_flag() {
        let mut line = words("list_papers --data-dir /x --limit 1");
        assert_eq!((take_data_dir(&mut line).unwrap(), line), (Some(PathBuf::from("/x")), words("list_papers --limit 1")));
        let mut line = words("--data-dir=/y tools");
        assert_eq!((take_data_dir(&mut line).unwrap(), line), (Some(PathBuf::from("/y")), words("tools")));
        assert!(take_data_dir(&mut words("tools --data-dir")).is_err());
        assert_eq!(take_data_dir(&mut words("tools")).unwrap(), None);
        assert_eq!(data_root(Some(PathBuf::from("/z"))).unwrap(), PathBuf::from("/z"));
    }

    #[test]
    fn mcp_over_streams() {
        let (root, id) = sample();
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}).to_string(),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            String::new(),
            "{not json".to_string(),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "read_fulltext", "arguments": {"paperId": id}}}).to_string(),
        ]
        .join("\n");
        let mut output = vec![];
        serve(&root, &mcp::Server { fetch: &wisp_net::get_text, download: &wisp_net::download, reach: wisp_net::reach(), read_only: false }, input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        // One line per reply; the notification and the blank line get none.
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "wisp-study");
        assert_eq!(replies[0]["result"]["serverInfo"]["contract"], wisp_core::extension::CONTRACT);
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert_eq!(replies[2]["result"]["structuredContent"]["pages"][0]["text"], "WOX5 marks the quiescent centre.");
        std::fs::remove_dir_all(root).ok();
    }
}
