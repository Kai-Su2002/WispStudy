//! What does the first question of a conversation about a real library weigh? The library under `--home` is read
//! as the window reads it: its papers and their full text (`ai::build_context_with`, with the room the model's
//! window leaves, `compact::budget`), the library's tool table, `ai::chat_request_with`. Each model is sent that
//! one request and says how many tokens it read (`usage::Usage`); nothing is written to the library.
//!
//!     cargo run -p wisp_net --example context_probe -- --home <data folder> --ask "…"
//!         --base http://127.0.0.1:3425/v1 --models a,b [--protocol openai|anthropic|responses] [--key …]
//!         [--effort low] [--context 200000] [--whole] [--parts] [--dry]
//!
//! `--home` is a data folder as `WISP_STUDY_HOME` names one, and its first library is asked: make one for the
//! purpose (`wisp create_library`, `save_search --max-results 1000`, `run_search`, and the papers taken out of
//! 筛选), not the person's own, since its records are sent to the service. `--context` is the window the settings
//! would say of the model (none: guessed by its name, `compact::window`); `--whole` gives every model the whole of
//! `ai::Budget::WHOLE` whatever its window, which is what builds before the budget followed the window sent.
//! `--dry` sends nothing and prints how the papers were shared out and the bytes of each part. `--parts` sends
//! the request four more times with one part less each time (no tools; no full-text pages; no title list either;
//! no documents), so that the difference of two lines is that part's tokens as the service counts them.
//!
//! The columns: `input`, `cached` and `output` are the service's counts, `est.all` this project's own estimate
//! of the whole request (`compact::tokens`), `limit` what `compact::limit` lets a request hold before the
//! conversation is compacted. A request the service refuses is a line saying why.

use std::path::PathBuf;
use wisp_core::ai::{self, Budget, ChatEvent, Context, Profile, Protocol, Scope};
use wisp_core::compact;
use wisp_core::libraries;
use wisp_core::store::Store;
use wisp_core::tools::{self, ToolDef};
use wisp_core::usage::Usage;

/// An error of the engine as a sentence, its causes with it.
fn said(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

/// The documents up to a heading, when it is there.
fn before<'a>(documents: &'a str, heading: &str) -> &'a str {
    documents.find(heading).map_or(documents, |at| &documents[..at])
}

/// The headings a library's documents are told apart by (`ai::build_context_with`).
const TITLES: &str = "## 仅列出题目的文献";
const PAGES: &str = "## 与问题相关的全文页面";

/// One request, and what the service said it used: with it this project's estimate of the request and how it ended.
fn ask_once(profile: &Profile, ctx: &Context, catalog: &[ToolDef], ask: &str) -> Result<(Usage, usize, String), String> {
    let wire = vec![ai::user_message_with(profile.protocol, ask, &[])];
    let request = ai::chat_request_with(profile, ctx, &wire, catalog, &[])?;
    let whole = compact::tokens(&request.body);
    let (events, heard) = async_channel::unbounded();
    wisp_net::stream_chat(request, profile.protocol, events);
    let (mut used, mut ended) = (None, String::new());
    while let Ok(event) = heard.try_recv() {
        match event {
            ChatEvent::Done(done) => ended = format!("{}, {} calls", done.stop, done.calls.len()),
            ChatEvent::Used(counted) => used = Some(counted),
            ChatEvent::Error(error) => return Err(error),
            ChatEvent::Text(_) | ChatEvent::Retrying(..) => {}
        }
    }
    Ok((used.ok_or("the service did not say what the request used")?, whole, ended))
}

fn probe() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let take = |name: &str| words.iter().position(|word| word == &format!("--{name}")).and_then(|at| words.get(at + 1)).cloned();
    let has = |name: &str| words.iter().any(|word| word == &format!("--{name}"));
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let context = take("context").map_or(Ok(0), |value| value.parse::<usize>().map_err(|_| format!("--context is a number of tokens: {value}")))?;
    let root = PathBuf::from(take("home").ok_or("--home is the data folder whose first library is asked")?);
    let ask = take("ask").ok_or("--ask is the question")?;
    let info = libraries::list(&root).into_iter().next().ok_or("no library under --home")?;
    let store = Store::open(&info.dir).map_err(said)?;
    let (papers, fulltext, fields, waiting) = (store.list_papers().map_err(said)?, store.all_fulltext().map_err(said)?, store.list_fields().map_err(said)?, store.inbox().map_err(said)?.len());
    let catalog = tools::library_catalog();
    println!("library: {} papers, {} with full text ({} pages), {} waiting in 筛选; {} tools", papers.len(), fulltext.len(), fulltext.values().map(|(_, pages)| pages.len()).sum::<usize>(), waiting, catalog.len());

    let base_url = if has("dry") { String::new() } else { take("base").ok_or("--base is the service's address, e.g. http://127.0.0.1:3425/v1")? };
    // A service on this machine is not reached through the proxy the environment names for the others, and asks for no key.
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let api_key = take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_else(|| if local { "local".into() } else { String::new() });
    // Words of this run's own at the head of the instructions: nothing an earlier run left in a cache is counted.
    let mark = format!("（探测 {}-{}）", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
    let models = take("models").unwrap_or_else(|| "model".into());
    for model in models.split(',') {
        let profile = Profile { protocol, base_url: base_url.clone(), model: model.into(), api_key: api_key.clone(), effort: take("effort").unwrap_or_default(), proxy: if local { "direct".into() } else { String::new() }, context, ..Default::default() };
        let room = if has("whole") { Budget::WHOLE } else { compact::budget(&profile) };
        let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &fields, &fulltext, &[], &Scope::Library, &ask, &[], waiting, &room);
        ctx.add_sources(&papers);
        let records = before(before(&ctx.documents, PAGES), TITLES).len();
        let titles = before(&ctx.documents, PAGES).len() - records;
        println!("\n{model}: window {}, limit {}, room for {} + {} + {} bytes", compact::window(&profile), compact::limit(&profile), room.records, room.titles, room.pages);
        println!("  given {} records ({records} bytes), {} titles ({titles} bytes), {} omitted, {} pages ({} bytes); instructions {} bytes", ctx.full, ctx.titles_only, ctx.omitted, ctx.pages, ctx.documents.len() - records - titles, ctx.instructions.len());
        if has("dry") { continue }
        // Each variant: its name, the documents it keeps, whether the tools go with it.
        let whole = ctx.documents.clone();
        let mut variants: Vec<(&str, String, bool)> = vec![("all", whole.clone(), true)];
        if has("parts") {
            variants.push(("no tools", whole.clone(), false));
            variants.push(("no pages", before(&whole, PAGES).to_string(), true));
            variants.push(("records only", before(before(&whole, PAGES), TITLES).to_string(), true));
            variants.push(("no documents", String::new(), true));
        }
        println!("  {:<13} {:>9} {:>9} {:>8} {:>9} {:>9}  ended", "", "input", "cached", "output", "est.all", "limit");
        for (name, documents, with_tools) in &variants {
            let mut ctx = ctx.clone();
            ctx.instructions = format!("{mark}{name}\n{}", ctx.instructions);
            ctx.documents = documents.clone();
            let table: &[ToolDef] = if *with_tools { &catalog } else { &[] };
            match ask_once(&profile, &ctx, table, &ask) {
                Ok((used, whole, ended)) => println!("  {name:<13} {:>9} {:>9} {:>8} {whole:>9} {:>9}  {ended}", used.input, used.cached.map_or("?".into(), |cached| cached.to_string()), used.output, compact::limit(&profile)),
                Err(error) => println!("  {name:<13} refused: {}", error.chars().take(240).collect::<String>().replace('\n', " ")),
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = probe() {
        eprintln!("{error}\n\ncontext_probe --home <data folder> --ask <question> --base <address> --models <a,b> [--protocol openai|anthropic|responses] [--key <key>] [--effort <level>] [--context <tokens>] [--whole] [--parts] [--dry]");
        std::process::exit(1);
    }
}
