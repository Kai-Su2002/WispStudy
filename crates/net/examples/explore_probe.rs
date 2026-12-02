//! What does 探索 make of a keyword with a real model and the real databases? The engine's own loop
//! (`wisp_core::explore`) is run as the window will run it: the model proposes ideas, each is looked for by the
//! database's own ranking, the hits' abstracts and the open full text of one are read, a paper's sentence may open
//! a new idea, and what came of it is printed as it comes and written as the record the library would keep
//! (`explore.json`, an `Exploration`) and a report to read (`explore.md`: what it cost, the summary, the lineage
//! as a Mermaid diagram, the record as text).
//!
//!     cargo run -p wisp_net --example explore_probe -- --base http://127.0.0.1:3425/v1 --key … --model m --keyword "…"
//!         [--seeds 4] [--expand 8] [--papers 5] [--abstracts] [--sources europepmc] [--language zh]
//!         [--parallel 4] [--cut 2,5] [--star 3] [--another 2] [--again 1,3] [--out dir]
//!         [--library name] [--from P-1,P-2] [--check 4] [--load explore.json]
//!         [--protocol openai|anthropic|responses] [--effort low]
//!
//! `--abstracts` reads no full text (about a fifth of the characters sent). `--cut` and `--star` do to the seeds
//! of those numbers what the person would in the window, before anything is looked for. Once the queue is
//! through, `--another` asks for that many more ideas beside those there are, one at a time (the canvas's 让模型再
//! 提一个思路), and `--again` has the ideas of those numbers go another round (再展开一轮); each is looked for
//! before the summary is written.
//!
//! `--library` runs it as 探索 does in that library of the data folder (`WISP_STUDY_HOME`): the first ideas are asked
//! for beside its papers (`--from` begins from these, by their ids), its papers are looked through for each idea and
//! a text a library holds is read first. Nothing of a library is written. `--check` then holds the full texts of so
//! many papers against what was judged from their abstracts (复核): a library's text, or an open one. `--load` takes
//! up a record written before in place of a keyword, for `--check` alone.

use wisp_core::ai::{self, Profile};
use wisp_core::explore::{self, Basis, Exploration, Idea, Job, Outcome, Outside, Plan, Progress, State, Status};
use wisp_core::explore_check;
use wisp_core::explore_shelf::Shelf;
use wisp_core::model::Paper;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let number = |name: &str, or: usize| value(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let numbers = |name: &str| -> Vec<usize> { value(name).unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).collect() };
    let loaded: Option<Exploration> = value("--load").map(|path| serde_json::from_str(&std::fs::read_to_string(&path).expect("--load")).expect("--load"));
    let (Some(base), Some(model), Some(keyword)) = (value("--base"), value("--model"), value("--keyword").or_else(|| loaded.as_ref().map(|run| run.keyword.clone()))) else {
        eprintln!("usage: explore_probe --base <url> --model <m> --keyword <words> [--key …] [--seeds 4] [--expand 8] [--papers 5] [--abstracts] [--sources europepmc] [--language zh] [--parallel 4] [--cut 2,5] [--star 3] [--another 2] [--again 1,3] [--out dir] [--library name] [--from P-1,P-2] [--check 4] [--load explore.json] [--protocol openai|anthropic|responses] [--effort low]");
        std::process::exit(2);
    };
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => ai::Protocol::Anthropic,
        Some("responses") => ai::Protocol::Responses,
        _ => ai::Protocol::OpenAI,
    };
    let profile = Profile { protocol, base_url: base, api_key: value("--key").unwrap_or_default(), model: model.clone(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
    let first = Plan::default();
    let plan = Plan {
        seeds: number("--seeds", first.seeds),
        expand: number("--expand", first.expand),
        at_once: number("--parallel", 4).max(1),
        papers: number("--papers", first.papers),
        sources: value("--sources").map_or(first.sources, |kinds| kinds.split(',').map(|kind| kind.trim().to_string()).filter(|kind| !kind.is_empty()).collect()),
        fulltext: !args.iter().any(|arg| arg == "--abstracts"),
        language: value("--language").unwrap_or(first.language),
    };
    let (parallel, out) = (plan.at_once, value("--out").unwrap_or_else(|| ".".into()));
    let started = std::time::Instant::now();
    let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));

    let libraries = wisp_core::libraries::list(&wisp_core::settings::default_root());
    let here = value("--library").map(|name| libraries.iter().find(|info| info.name == name || info.id == name).expect("--library").clone());
    let shelf = || here.as_ref().map(|info| Shelf::new(&libraries, info));
    let fresh = loaded.is_none();
    let mut run = loaded.unwrap_or_else(|| Exploration::new(&keyword, plan));
    run.from = value("--from").map(|ids| ids.split(',').map(String::from).collect()).unwrap_or_default();
    println!("=== {model} · {keyword} · {} 个起点，{} 个思路问新思路，{}", run.plan.seeds, run.plan.expand, if run.plan.fulltext { "读全文" } else { "只读摘要" });
    if fresh {
        let shown = shelf().map(|shelf| explore::starts(&shelf, &run)).unwrap_or_default();
        for (n, paper) in shown.iter().enumerate() { println!("  库里 [{}] {}", n + 1, paper.title) }
        let seeds = run.seed_prompt_from(&shown, !run.from.is_empty());
        if let Err(error) = ask(explore::SYSTEM, &seeds).and_then(|reply| run.take_seeds_from(&reply, &shown)) {
            eprintln!("!!! 起点：{error}");
            std::process::exit(1);
        }
    }
    for idea in &run.ideas { println!("I{} {}\n    {}{}", idea.id, idea.title, idea.statement, if idea.spark.is_empty() { String::new() } else { format!("\n    由 P{} {} “{}”", idea.paper.map_or(0, |n| n + 1), mark(idea.spark_found), idea.spark) }) }
    for id in numbers("--cut") { run.cut(id, true) }
    for id in numbers("--star") { run.star(id, true) }

    // Look for all that waits.
    let look = |run: &mut Exploration| loop {
        // As many at once as the window would run, taken in the queue's order.
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).take(parallel).collect();
        if jobs.is_empty() { break }
        println!("\n--- {}", jobs.iter().map(|job| format!("I{}{}", job.idea, if job.expand { "" } else { "（只核对）" })).collect::<Vec<_>>().join("、"));
        let outcomes: Vec<Option<Outcome>> = std::thread::scope(|scope| {
            let handles: Vec<_> = jobs.iter().map(|job| scope.spawn(|| {
                let fetch = |url: &str| wisp_net::get_text(url);
                let download = |url: &str| wisp_net::download(url);
                let shelf = shelf();
                let pages = |paper: &Paper| match shelf.as_ref().and_then(|shelf| shelf.text(paper)) {
                    Some(pages) => {
                        eprintln!("    I{} 库里有全文：{}", job.idea, paper.title);
                        Some(pages)
                    }
                    None => explore::open_pages(paper, &fetch, &download),
                };
                let own = |query: &str, limit: usize| shelf.as_ref().filter(|shelf| !shelf.is_empty()).map(|shelf| shelf.search(query, limit));
                let said = |progress: Progress| match progress {
                    Progress::Searched(ran) if !ran.error.is_empty() => eprintln!("    I{} 检索失败：{}", job.idea, ran.error),
                    Progress::Reading(title) => eprintln!("    I{} 读全文：{title}", job.idea),
                    _ => {}
                };
                explore::work(job, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &own }, &said)
            })).collect();
            handles.into_iter().map(|handle| handle.join().ok()).collect()
        });
        for (job, outcome) in jobs.iter().zip(outcomes) {
            let Some(outcome) = outcome else { continue };
            let born = run.finish(job.idea, outcome);
            said(run, &run.ideas[job.idea - 1]);
            for id in born {
                let child = &run.ideas[id - 1];
                println!("    ⇒ I{} [{}{}，P{} {}{}] {}\n        {}\n        “{}”", child.id, if child.basis == Basis::Fulltext { "全文" } else { "摘要" }, if child.far { "，远" } else { "" }, child.paper.map_or(0, |n| n + 1), mark(child.spark_found), child.spark_page.map_or(String::new(), |page| format!(" p.{page}")), child.title, child.statement, child.spark);
            }
        }
    };
    look(&mut run);
    // What the person asks for on the canvas once it stands: one more idea beside those there are, and another round from one.
    for _ in 0..number("--another", 0) {
        match ask(explore::SYSTEM, &run.another_prompt()).and_then(|reply| run.take_another(&reply)) {
            Ok(id) => println!("\n+++ 再提一个：I{id} {}\n    {}", run.ideas[id - 1].title, run.ideas[id - 1].statement),
            Err(error) => eprintln!("!!! 再提一个：{error}"),
        }
        look(&mut run);
    }
    for id in numbers("--again") {
        if run.again(id) { println!("\n+++ 再展开一轮：I{id}") } else { eprintln!("!!! 再展开一轮：I{id} 还没有查过") }
        look(&mut run);
    }

    // 复核: the texts that can be had, of the papers most hangs on.
    let most = number("--check", 0);
    let (mut held, mut had) = (vec![], std::collections::HashMap::new());
    for (paper, _) in if most > 0 { run.by_abstract() } else { vec![] } {
        if held.len() >= most { break }
        let record = &run.papers[paper].paper;
        let pages = shelf().and_then(|shelf| shelf.text(record)).or_else(|| explore::open_pages(record, &|url| wisp_net::get_text(url), &|url| wisp_net::download(url)));
        println!("{} P{} {}", if pages.is_some() { "\n+++ 复核" } else { "\n--- 没有全文" }, paper + 1, record.title);
        if let Some(pages) = pages {
            had.insert(paper, pages);
            held.push(paper);
        }
    }
    run.ask_check(&held);
    let before = run.spent;
    while let Some(job) = run.next_check() {
        let outcome = explore_check::check(&job, &had[&job.at], &ask);
        println!("\nP{} {}", job.at + 1, job.paper.title);
        match &outcome.said {
            Ok(said) => for one in said {
                let idea = &run.ideas[one.idea - 1];
                println!("  I{} {}（现在 {:?}，当时 {}）→ {} {:?} {}{}\n     {}\n     “{}”", one.idea, idea.title, idea.status, idea.links.iter().find(|link| link.paper == job.at).map_or("只引出它", |link| link.role.label()), one.role.map_or("无关", |role| role.label()), one.status, mark(one.found), one.page.map_or(String::new(), |page| format!(" p.{page}")), one.note, one.quote);
                if let Some((title, statement)) = &one.wording { println!("     ✎ {}\n       原：{}\n       改：{title}：{statement}", idea.title, idea.statement) }
            },
            Err(error) => println!("  !!! {error}"),
        }
        run.checked(job.at, outcome);
    }
    if most > 0 {
        let all: Vec<_> = run.ideas.iter().flat_map(|idea| &idea.corrections).collect();
        println!("\n··· 复核 {} 篇、{} 处：改了角色或看法 {}，建议改说法 {}，引文找到 {}；请求 {} 次，发出约 {} 字。", held.len(), all.len(), all.iter().filter(|one| one.changes()).count(), all.iter().filter(|one| one.proposes()).count(), all.iter().filter(|one| one.found).count(), run.spent.requests - before.requests, run.spent.sent - before.sent);
    }

    let prompt = run.summary_prompt();
    run.summary = if args.iter().any(|arg| arg == "--no-summary") { String::new() } else { ask(explore::WRITER, &prompt).unwrap_or_else(|error| format!("!!! 汇总：{error}")) };
    println!("\n=== 汇总\n{}", run.summary);

    let quotes: Vec<bool> = run.ideas.iter().flat_map(|idea| idea.links.iter().map(|link| link.found)).collect();
    let sparks: Vec<&Idea> = run.ideas.iter().filter(|idea| idea.parent.is_some()).collect();
    let count = |of: &dyn Fn(&Idea) -> bool| run.ideas.iter().filter(|idea| of(idea)).count();
    let checked = |status: Status| count(&|idea| idea.state == State::Checked && idea.status == status);
    let stats = format!(
        "{} 个思路（起点 {}，摘要引出 {}，全文引出 {}，其中标为跳远的 {}）：alive {}，done {}，refuted {}，没读到文献 {}，没查 {}（剪掉的 {}）。文献 {} 篇，读了全文 {} 篇。引文 {} 句，原文里找到 {}；引出新思路的 {} 句，找到 {}。请求 {} 次（另有起点和汇总各 1 次），发出约 {} 字，收到约 {} 字，用时 {:.0} 秒。",
        run.ideas.len(), count(&|idea| idea.basis == Basis::Seed), count(&|idea| idea.basis == Basis::Abstract), count(&|idea| idea.basis == Basis::Fulltext), count(&|idea| idea.far),
        checked(Status::Alive), checked(Status::Done), checked(Status::Refuted), count(&|idea| idea.state == State::Unread), count(&|idea| idea.state == State::Waiting), count(&|idea| run.is_cut(idea.id)),
        run.papers.len(), run.papers.iter().filter(|held| held.fulltext).count(),
        quotes.len(), quotes.iter().filter(|found| **found).count(), sparks.len(), sparks.iter().filter(|idea| idea.spark_found).count(),
        run.spent.requests, run.spent.sent, run.spent.received, started.elapsed().as_secs_f32()
    );
    println!("\n··· {stats}");

    let _ = std::fs::create_dir_all(&out);
    let report = format!("# {keyword}\n\n{model}。{stats}\n\n{}\n\n## 思路的来历\n\n```mermaid\n{}```\n\n## 记录\n\n{}\n", run.summary, diagram(&run), run.record());
    for (name, body) in [("explore.md", report), ("explore.json", serde_json::to_string_pretty(&run).unwrap_or_default())] {
        let path = std::path::Path::new(&out).join(name);
        match std::fs::write(&path, body) {
            Ok(()) => println!("written: {}", path.display()),
            Err(error) => eprintln!("!!! {}: {error}", path.display()),
        }
    }
}

/// What became of an idea, as it came back.
fn said(run: &Exploration, idea: &Idea) {
    let standing = match (idea.state, idea.status) {
        (State::Unread, _) => "没读到文献",
        (_, Status::Alive) => "alive",
        (_, Status::Done) => "done",
        (_, Status::Refuted) => "refuted",
    };
    println!("\nI{} {} → {standing}{}\n    {}", idea.id, idea.title, if run.is_cut(idea.id) { "（已剪掉）" } else { "" }, idea.verdict.replace('\n', "\n    "));
    for ran in &idea.searched { println!("    查 {}：{} → {}", ran.source, ran.query, if ran.error.is_empty() { format!("共 {}，取 {}", ran.total.map_or("?".into(), |n| n.to_string()), ran.got) } else { format!("!!! {}", ran.error) }) }
    for link in &idea.links { println!("    {} P{} {}{} {}\n        “{}”", link.role.label(), link.paper + 1, mark(link.found), link.page.map_or(String::new(), |page| format!(" p.{page}")), link.note, link.quote) }
}

/// The lineage as a Mermaid flowchart: the keyword, the ideas by what became of them, and the papers that opened one.
fn diagram(run: &Exploration) -> String {
    let clean = |words: &str| words.replace(['"', '[', ']', '(', ')', '{', '}'], " ");
    let mut lines = format!("flowchart LR\n  K([\"{}\"])\n", clean(&run.keyword));
    for idea in &run.ideas {
        let class = match (run.is_cut(idea.id), idea.state, idea.status) {
            (true, ..) => "cut",
            (_, State::Checked, Status::Alive) => "alive",
            (_, State::Checked, _) => "done",
            _ => "unread",
        };
        lines.push_str(&format!("  I{}[\"I{} {}\"]:::{class}\n", idea.id, idea.id, clean(&idea.title)));
        match (idea.parent, idea.paper) {
            (Some(parent), Some(paper)) => lines.push_str(&format!("  I{parent} --> I{parent}P{}((\"P{}\")) -->|{}{}| I{}\n", paper + 1, paper + 1, if idea.basis == Basis::Fulltext { "全文" } else { "摘要" }, if idea.far { " · 远" } else { "" }, idea.id)),
            _ => lines.push_str(&format!("  K --> I{}\n", idea.id)),
        }
    }
    lines.push_str("  classDef done stroke-dasharray: 4 3\n  classDef unread stroke-dasharray: 1 4\n  classDef cut stroke-dasharray: 1 4,opacity: 0.5\n");
    lines
}

fn mark(found: bool) -> &'static str {
    if found { "✓" } else { "✗" }
}
