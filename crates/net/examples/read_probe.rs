//! How much of a model's window does reading papers take? A model is asked five things of a made-up library of
//! three long papers the way the window's assistant asks them in a library's conversation: the request is
//! `ai::chat_request_with` with the library's tool table and the context a window of this model's width is given
//! (`compact::budget`), the model's calls run on a library in a temporary folder (`tools::call_in_with`, without
//! the network), and what a call brings that the conversation still holds is not given again
//! (`ai::without_held`). Every request's tokens are printed as the service counted them, with what the
//! conversation had come to by then; nothing is compacted, so the last line says how far a conversation gets
//! before it would be (`compact::limit`).
//!
//!     cargo run -p wisp_net --example read_probe -- --base http://127.0.0.1:3425/v1 --model deepseek/deepseek-flash
//!         [--protocol openai|anthropic|responses] [--key …] [--effort off] [--steps 8] [--context 128000]
//!
//! Each paper says something in one part only that its abstract does not (how its seedlings were grown, how much
//! shorter the mutant's roots were, what it was sequenced on, what it could not show), so an answer is judged by
//! whether that is in it: the model had to read the part. The same line compares a change to the tools that read
//! a paper, or to what the model is told about them, with what was there before: build the example in a second
//! worktree and run both. Nothing of a real library is read or sent.

use std::collections::BTreeMap;
use std::path::Path;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Scope};
use wisp_core::compact;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::model::{Paper, PaperFile};
use wisp_core::store::Store;
use wisp_core::tools;

/// The papers: title, gene, what each part alone says (grown at, shorter by, sequenced on, the limitation).
const PAPERS: [(&str, &str, [&str; 4]); 3] = [
    ("Root elongation in compacted soil requires the receptor kinase RKS4", "RKS4", ["21.5 °C", "37%", "NovaSeq 6000", "Col-0"]),
    ("A cell wall sensor limits lateral root emergence under drought", "CWS2", ["19.5 °C", "52%", "DNBSEQ-T7", "Nipponbare"]),
    ("Ethylene trapped at the root tip signals soil hardness", "ETR9", ["23.5 °C", "44%", "HiSeq X Ten", "Kitaake"]),
];

/// What is asked, in one conversation, and what an answer that read the part holds.
const ASKS: [(&str, &[&str]); 5] = [
    ("讲 RKS4 的那一篇，幼苗是在多少度下培养的？", &["21.5"]),
    ("同一篇里，突变体的根比野生型短了百分之多少？", &["37"]),
    ("概括讲干旱的那一篇（CWS2）的实验方法和主要结果，要写出培养温度、测序平台和突变体的根短了多少。", &["19.5", "DNBSEQ", "52"]),
    ("比较这三篇文献各自的培养温度和测序平台，列一张表。", &["21.5", "19.5", "23.5", "NovaSeq", "DNBSEQ", "HiSeq"]),
    ("回到讲 RKS4 的那一篇：作者在讨论里说了什么局限？", &["Col-0"]),
];

/// About how many tokens of a wire are a model's thinking, kept to be sent back: `reasoning_content` beside an
/// answer (DeepSeek, Kimi, GLM), Claude's thinking blocks, the reasoning items of the Responses protocol.
fn thinking(wire: &[serde_json::Value]) -> usize {
    wire.iter()
        .map(|message| {
            let beside = message.get("reasoning_content").map_or(0, compact::tokens);
            let blocks: usize = message.get("content").and_then(|content| content.as_array()).into_iter().flatten().filter(|block| matches!(block["type"].as_str(), Some("thinking" | "redacted_thinking"))).map(compact::tokens).sum();
            let item = if message["type"] == "reasoning" { compact::tokens(message) } else { 0 };
            beside + blocks + item
        })
        .sum()
}

struct Options {
    profile: Profile,
    steps: usize,
}

fn options() -> Result<Options, String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let take = |name: &str| words.iter().position(|word| word == &format!("--{name}")).and_then(|at| words.get(at + 1)).cloned();
    let number = |name: &str, default: u64| take(name).map_or(Ok(default), |value| value.parse::<u64>().map_err(|_| format!("--{name} is a number: {value}")));
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let base_url = take("base").ok_or("--base is the service's address, e.g. http://127.0.0.1:3425/v1")?;
    let model = take("model").ok_or("--model is the model's name")?;
    // A service on this machine is not reached through the proxy the environment names for the others, and asks for no key.
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let api_key = take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_else(|| if local { "local".into() } else { String::new() });
    let profile = Profile { protocol, base_url, model, api_key, effort: take("effort").unwrap_or_default(), proxy: take("proxy").unwrap_or_else(|| if local { "direct".into() } else { String::new() }), context: number("context", compact::DEFAULT_WINDOW as u64)? as usize, ..Default::default() };
    Ok(Options { profile, steps: number("steps", 8)? as usize })
}

/// An error of the engine as a sentence, its causes with it.
fn said(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

/// Running text about a gene that says nothing to be asked about: `count` sentences, the same for the same `seed`.
fn filler(gene: &str, count: usize, seed: usize) -> String {
    const SUBJECTS: [&str; 6] = ["Cells of the outer cortex", "Transcripts of the downstream targets", "Epidermal files near the transition zone", "Seedlings carrying the reporter", "Sections through the elongation zone", "Lines complemented with the genomic fragment"];
    const VERBS: [&str; 6] = ["showed a consistent shift in", "were compared for", "did not differ in", "were scored for", "responded with a gradual change in", "retained the wild-type pattern of"];
    const OBJECTS: [&str; 6] = ["cell wall thickness across replicates", "the timing of the response", "expression along the longitudinal axis", "the distribution of the fluorescent signal", "growth after transfer to fresh medium", "the abundance of the modified pectins"];
    (0..count).map(|n| format!("{} {} {} in the {gene} background.", SUBJECTS[(seed + n) % 6], VERBS[(seed * 5 + n * 7) % 6], OBJECTS[(seed * 3 + n * 11) % 6])).collect::<Vec<_>>().join(" ")
}

/// A paper of some twenty pages as a PDF gives it: running headers, the parts under their names, the methods
/// after the discussion, legends, and a list of references.
fn pages(at: usize) -> Vec<String> {
    let (title, gene, [grown, shorter, platform, only]) = PAPERS[at];
    let mut blocks = vec![title.to_string(), "Ann Lee, Bo Chen and Carla Diaz".to_string(), "Introduction".to_string()];
    blocks.extend((0..6).map(|n| filler(gene, 9, at * 100 + n)));
    blocks.push("Results".into());
    for part in 0..5 {
        blocks.push(format!("{gene} acts in step {} of the response", part + 1));
        blocks.extend((0..5).map(|n| filler(gene, 9, at * 100 + 10 + part * 5 + n)));
        if part == 2 { blocks.push(format!("{} Roots of the mutant were {shorter} shorter than those of the wild type. {}", filler(gene, 3, 1), filler(gene, 3, 2))) }
        blocks.push(format!("Fig. {} | {}", part + 1, filler(gene, 6, at * 100 + 60 + part)));
    }
    blocks.push("Discussion".into());
    blocks.extend((0..5).map(|n| filler(gene, 9, at * 100 + 40 + n)));
    blocks.push(format!("{} A limitation of this study is that only the {only} accession was examined. {}", filler(gene, 2, 3), filler(gene, 2, 4)));
    blocks.push("Methods".into());
    blocks.push(format!("{} Seedlings were grown at {grown} under a 14-h photoperiod. {}", filler(gene, 2, 5), filler(gene, 3, 6)));
    blocks.extend((0..8).map(|n| filler(gene, 8, at * 100 + 70 + n)));
    blocks.push(format!("{} Libraries were sequenced on the {platform} platform. {}", filler(gene, 2, 7), filler(gene, 3, 8)));
    blocks.push("References".into());
    blocks.extend((1..=70).map(|n| format!("{n}. Author A{n}, Author B{n} & Author C{n}. A study of roots, soils and signals in plants, part {n}. Journal of Made-up Botany {n}, {}–{} (20{:02}).", n * 10, n * 10 + 9, n % 25)));
    let mut pages: Vec<String> = vec![];
    let mut page = String::new();
    for block in blocks {
        if page.len() + block.len() > 3_600 && !page.is_empty() { pages.push(std::mem::take(&mut page)) }
        if page.is_empty() { page = format!("Journal of Made-up Botany 12 (2026) {}", 100 + pages.len()) }
        page.push_str("\n\n");
        page.push_str(&block);
    }
    pages.push(page);
    pages
}

/// The library: three papers with an abstract that says none of what is asked, each with its full text.
fn seed(root: &Path) -> Result<(LibraryInfo, Store, BTreeMap<String, (PaperFile, Vec<String>)>), String> {
    let info = libraries::create(root, "根与土壤", "根系如何感知土壤", "green").map_err(said)?;
    let mut store = Store::open(&info.dir).map_err(said)?;
    let mut texts = BTreeMap::new();
    for (at, (title, gene, _)) in PAPERS.iter().enumerate() {
        let paper = store.add_paper(Paper { title: title.to_string(), authors: "Lee, Ann; Chen, Bo; Diaz, Carla".into(), year: Some(2024 + at as i32), journal: "Journal of Made-up Botany".into(), abstract_text: format!("How roots sense the soil around them is not well understood. Here we show that {gene} is required for the response of the root."), ..Default::default() }).map_err(said)?;
        let source = root.join(format!("{gene}.txt"));
        std::fs::write(&source, "placeholder").map_err(said)?;
        let file = store.import_file(&paper.id, &source, "fulltext").map_err(said)?;
        let pages = pages(at);
        store.save_fulltext_pages(&file.id, &Ok(pages.clone())).map_err(said)?;
        texts.insert(paper.id, (file, pages));
    }
    Ok((info, store, texts))
}

fn probe(options: &Options, root: &Path) -> Result<(), String> {
    let (info, mut store, texts) = seed(root)?;
    let papers = store.list_papers().map_err(said)?;
    let (profile, protocol) = (&options.profile, options.profile.protocol);
    // Built once, with the first question, as the window does.
    let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &texts, &[], &Scope::Library, ASKS[0].0, &[], 0, &compact::budget(profile));
    ctx.add_sources(&papers);
    let catalog = tools::library_catalog();
    let (offline, nothing) = (|_: &str| -> Result<String, String> { Err("这次探测不联网。".into()) }, |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不联网。".into()) });
    let pages: usize = texts.values().map(|(_, pages)| pages.len()).sum();
    println!("{} papers, {pages} pages, {} tokens of full text by this project's estimate; {} pages of it in the documents", papers.len(), texts.values().flat_map(|(_, pages)| pages).map(|page| compact::text_tokens(page)).sum::<usize>(), ctx.pages);
    println!("{:>3} {:>3} {:>8} {:>8} {:>7} {:>9} {:>9}  calls", "#", "ask", "input", "cached", "output", "est.wire", "est.think");
    let (mut wire, mut sent, mut input, mut right) = (vec![], 0, 0, 0);
    let (mut most, mut held) = (0, 0);
    // The window's table: the tools of no group, and those of a group once the conversation names them, added at the end (`tools::table`).
    let mut table = ai::Table::default();
    for (at, (ask, wants)) in ASKS.iter().enumerate() {
        wire.push(ai::user_message_with(protocol, ask, &[]));
        let mut answer = String::new();
        for step in 0..options.steps {
            sent += 1;
            let offered = tools::table(&catalog, &[], &serde_json::to_string(&wire).unwrap_or_default());
            if step == 0 { table.offer(&offered, &[]) } else { table.add(&offered) }
            let request = ai::chat_request_with(profile, &ctx, &wire, &[], table.tools())?;
            let (events, heard) = async_channel::unbounded();
            wisp_net::stream_chat(request, protocol, events);
            let (mut turn, mut used, mut text) = (None, None, String::new());
            while let Ok(event) = heard.try_recv() {
                match event {
                    ChatEvent::Done(done) => turn = Some(done),
                    ChatEvent::Used(counted) => used = Some(counted),
                    ChatEvent::Error(error) => return Err(error),
                    ChatEvent::Text(more) => text.push_str(&more),
                    ChatEvent::Retrying(..) => {}
                }
            }
            let turn = turn.ok_or("the stream ended without a turn")?;
            let used = used.ok_or("the service did not say what the request used")?;
            let calls: Vec<String> = turn.calls.iter().map(|call| format!("{}{}", call.name, call.args.as_ref().map_or(String::new(), |args| tools::describe_call(&call.name, args).split_once('：').map_or(String::new(), |(_, detail)| format!("({detail})"))))).collect();
            println!("{sent:>3} {:>3} {:>8} {:>8} {:>7} {:>9} {:>9}  {}", at + 1, used.input, used.cached.map_or("?".into(), |cached| cached.to_string()), used.output, compact::wire_tokens(&wire), thinking(&wire), calls.join(", "));
            input += used.input;
            most = most.max(used.input);
            wire.extend(turn.wire());
            answer = text;
            if turn.calls.is_empty() { break }
            if !turn.runnable() { return Err(format!("the answer was cut off: {}", turn.stop)) }
            let earlier: Vec<String> = compact::results(protocol, &wire).into_iter().map(str::to_string).collect();
            let earlier: Vec<&str> = earlier.iter().map(String::as_str).collect();
            let mut results = vec![];
            for call in turn.calls {
                let ended = call.args.clone().and_then(|mut args| {
                    // As the window does: a paper may be named by its label, and a result says each paper's.
                    ai::resolve_labels(&mut args, &ctx.sources);
                    if call.name == tools::MORE { return tools::bring(&catalog, &args) }
                    let mut value = tools::call_in_with(&mut store, &info, &call.name, &args, &offline, &nothing, tools::Reach::default())?;
                    ai::add_labels(&mut value, &ctx.sources);
                    Ok(value)
                });
                results.push(match ended {
                    Ok(value) => {
                        let output = tools::output_text(&value);
                        match ai::without_held(&call.name, &output, &ctx.documents, &earlier) {
                            Some(shorter) => {
                                held += 1;
                                (call.id, shorter, false)
                            }
                            None => (call.id, output, false),
                        }
                    }
                    Err(error) => (call.id, error, true),
                });
            }
            wire.extend(ai::tool_results(protocol, &results));
        }
        let found = wants.iter().all(|want| answer.contains(want));
        right += usize::from(found);
        println!("    {} {}", if found { "答对" } else { "没答出" }, answer.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(110).collect::<String>());
    }
    println!("tools sent at the end: {}", table.tools().len());
    println!("\n{right} of {} answered; {sent} requests read {input} tokens in all; the longest held {most}, of the {} a conversation may hold before it is compacted; the conversation came to {} by this project's estimate, {} of it the model's thinking; {held} results said what was held already", ASKS.len(), compact::limit(profile), compact::wire_tokens(&wire), thinking(&wire));
    Ok(())
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\nread_probe --base <address> --model <name> [--key <key>] [--protocol openai|anthropic|responses] [--effort <level>] [--steps 8] [--context 128000]");
            std::process::exit(2);
        }
    };
    let root = std::env::temp_dir().join(format!("wisp-read-probe-{}", std::process::id()));
    let ended = probe(&options, &root);
    std::fs::remove_dir_all(&root).ok();
    if let Err(error) = ended {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
