//! What does 审稿 make of a manuscript with a real model? The engine's own queue (`wisp_core::referee`) is run as
//! the window runs it: the editor's reading, then three referees each alone (快速), or one strict referee's
//! readings with the reference list looked up in Crossref, citing sentences set beside abstracts and earlier work
//! searched for (`--picky`). What came of each step is printed as it comes, and written as the record the library
//! would keep (`referee.json`, a `Refereeing`) and the text handed to a conversation (`referee.md`).
//!
//!     cargo run -p wisp_net --example referee_probe -- --base http://127.0.0.1:3425/v1 --key … --model m FILE.pdf
//!         [--picky] [--author] [--journal "Nature Genetics"] [--note "…"] [--referees 3] [--entries 80]
//!         [--claims 12] [--language zh]
//!         [--parallel 4] [--out dir] [--protocol openai|anthropic|responses] [--effort low]
//!
//! `--journal` names the journal the manuscript is sent to: what Europe PMC holds of it from the last three years
//! on the same matter is looked for, an editor of the journal sets the manuscript beside it, and the referees (or
//! the strict referee's verdict) are told to measure by it. A published paper standing in for a manuscript is
//! itself among the journal's articles and is left out by its title.
//!
//! `--list` asks nothing of a model: it prints how the reference list was cut and what the text cites of it;
//! `--grep "words"` shows where some words stand in the text as it was read. Nothing of a library is read or written.
//!
//! A `.md` file is read as a Word file's sections are: its first line the title, a section under each `# ` line.
//! `referee_probe.md` beside this file is a made-up manuscript with faults put into it, to see what a change to a
//! question or a rule still finds: the abstract says 332 accessions, a gain of 0.032 and "significantly better for
//! every trait" where the methods say 320 and the results 0.045, 28 traits and then 19 of 26; the deletions are
//! chosen over all accessions before the cross-validation (a leak); "proves", "causal" and "the first" rest on
//! nothing; of the list, [6] is written 2012 for 2017, [7] does not exist, [8] is never cited, and the text cites a
//! [9] the list has not; and the sentence that cites [3] says of it what its abstract does not.

use wisp_core::ai::{self, Profile};
use wisp_core::referee::{self, Angle, Came, Job, Kind, Looked, Mode, Outcome, Outside, Plan, Progress, Refereeing, Script, State};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let number = |name: &str, or: usize| value(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let file = args.iter().find(|arg| arg.to_lowercase().ends_with(".pdf") || arg.to_lowercase().ends_with(".md")).cloned();
    let (Some(file), true) = (file, flag("--list") || value("--grep").is_some() || (value("--base").is_some() && value("--model").is_some())) else {
        eprintln!("usage: referee_probe --base <url> --model <m> FILE.pdf|FILE.md [--key …] [--picky] [--author] [--journal …] [--note …] [--referees 3] [--entries 80] [--claims 12] [--language zh] [--parallel 4] [--out dir] [--protocol openai|anthropic|responses] [--effort low]\n       referee_probe --list FILE.pdf\n       referee_probe --grep <words> FILE.pdf");
        std::process::exit(2);
    };
    let fail = |err: String| -> ! {
        eprintln!("{file}: {err}");
        std::process::exit(1);
    };
    let script = if file.to_lowercase().ends_with(".md") {
        // The title, then a section under each `# ` line.
        let text = std::fs::read_to_string(&file).unwrap_or_else(|err| fail(err.to_string()));
        let mut lines = text.lines();
        let title = lines.next().unwrap_or("").trim().to_string();
        let mut sections: Vec<(String, String)> = vec![];
        for line in lines {
            match (line.strip_prefix("# "), sections.last_mut()) {
                (Some(name), _) => sections.push((name.trim().to_string(), String::new())),
                (None, Some((_, body))) => *body = format!("{body}{line}\n"),
                (None, None) => {}
            }
        }
        Script::sectioned(&title, sections)
    } else {
        let pages = wisp_core::fulltext::file_pages(std::path::Path::new(&file)).unwrap_or_else(|err| fail(err));
        Script::paged(&std::fs::read(&file).ok().and_then(wisp_core::pdftext::title_guess).unwrap_or_default(), &pages)
    };
    let pages = &script.pages;
    let first = Plan::default();
    let plan = Plan {
        angle: if flag("--author") { Angle::Author } else { Angle::Referee },
        mode: if flag("--picky") || flag("--list") { Mode::Picky } else { Mode::Quick },
        referees: number("--referees", first.referees),
        language: value("--language").unwrap_or(first.language),
        note: value("--note").unwrap_or_default(),
        entries: number("--entries", first.entries),
        claims: number("--claims", first.claims),
        sources: first.sources,
        journal: value("--journal").unwrap_or_default(),
    };
    let mut run = Refereeing::new(&script, plan);
    println!("=== {file}\n    《{}》 {} 页，{} 字", run.title, pages.len(), script.pages.iter().map(|page| page.chars().count()).sum::<usize>());
    if run.plan.mode == Mode::Picky {
        println!("    参考文献表 {} 条（另有 {} 条没有取），正文的引用方式：{:?}", run.refs.entries.len(), run.refs.more, run.refs.style);
        if !run.refs.unlisted.is_empty() { println!("    正文引了、表里没有：{}", run.refs.unlisted.join("、")) }
        let uncited = run.uncited();
        if !uncited.is_empty() { println!("    表里列了、正文没引：{}", uncited.iter().map(|entry| referee::entry_name(entry)).collect::<Vec<_>>().join("、")) }
    }
    if let Some(words) = value("--grep") {
        // Where some words stand in what was read, with what is around them.
        for (n, page) in script.pages.iter().enumerate() {
            let flat = page.split_whitespace().collect::<Vec<_>>().join(" ");
            for (at, _) in flat.match_indices(&words) {
                let (from, to) = (flat[..at].char_indices().rev().nth(90).map_or(0, |(i, _)| i), flat[at..].char_indices().nth(140).map_or(flat.len(), |(i, _)| at + i));
                println!("p.{} …{}…", n + 1, &flat[from..to]);
            }
        }
        return;
    }
    if flag("--list") {
        for entry in &run.refs.entries { println!("{} (p.{}, 引 {} 次) {}", referee::entry_name(entry), entry.page, entry.cited, entry.text) }
        return;
    }
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => ai::Protocol::Anthropic,
        Some("responses") => ai::Protocol::Responses,
        _ => ai::Protocol::OpenAI,
    };
    let model = value("--model").unwrap_or_default();
    let profile = Profile { protocol, base_url: value("--base").unwrap_or_default(), api_key: value("--key").unwrap_or_default(), model: model.clone(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
    let (parallel, out) = (number("--parallel", 4).max(1), value("--out").unwrap_or_else(|| ".".into()));
    let started = std::time::Instant::now();
    let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));

    loop {
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).take(parallel).collect();
        if jobs.is_empty() { break }
        let began = std::time::Instant::now();
        let outcomes: Vec<Option<Outcome>> = std::thread::scope(|scope| {
            let handles: Vec<_> = jobs.iter().map(|job| scope.spawn(|| {
                let fetch = |url: &str| wisp_net::get_text(url);
                let said = |progress: Progress| if let Progress::Searching(query) = progress { eprintln!("    检索 {}：{}", query.source, query.query) };
                referee::work(job, &script, &Outside { fetch: &fetch, ask: &ask }, &said)
            })).collect();
            handles.into_iter().map(|handle| handle.join().ok()).collect()
        });
        println!("\n--- {}（{:.0} 秒）", jobs.iter().map(|job| format!("{:?}:{}", job.kind, job.of)).collect::<Vec<_>>().join("、"), began.elapsed().as_secs_f32());
        for (job, outcome) in jobs.iter().zip(outcomes) {
            let Some(outcome) = outcome else { continue };
            said(job, &outcome);
            run.finish(job.step, outcome);
        }
    }

    for step in run.steps.iter().filter(|step| step.state == State::Failed) { println!("!!! {:?}:{} 没有做成：{}", step.kind, step.of, step.error) }
    let comments: Vec<&referee::Comment> = run.comments().collect();
    let (major, minor) = run.counts();
    let (looked, found, differs, missing, failed) = run.looked();
    let stats = format!(
        "{} 位审稿人，重要意见 {major} 条，次要 {minor} 条；引句 {} 句，原文里找到 {}。参考文献核对 {looked} 条：相符 {found}，不符 {differs}，没查到 {missing}，没查成 {failed}。引用对照 {} 句，相关工作 {} 篇，同刊同类文章 {} 篇。请求 {} 次，发出约 {} 字，收到约 {} 字，用时 {:.0} 秒。",
        run.referees.len(), comments.len(), comments.iter().filter(|comment| comment.found).count(), run.refs.claims.len(), run.novelty.related.len(), run.peers.articles.len(), run.spent.requests, run.spent.sent, run.spent.received, started.elapsed().as_secs_f32()
    );
    println!("\n··· {stats}");
    let _ = std::fs::create_dir_all(&out);
    for (name, body) in [("referee.md", format!("{model}。{stats}\n\n{}", run.record())), ("referee.json", serde_json::to_string_pretty(&run).unwrap_or_default())] {
        let path = std::path::Path::new(&out).join(name);
        match std::fs::write(&path, body) {
            Ok(()) => println!("written: {}", path.display()),
            Err(error) => eprintln!("!!! {}: {error}", path.display()),
        }
    }
}

/// What a step came to, as it came back.
fn said(job: &Job, outcome: &Outcome) {
    let mark = |found: bool| if found { "✓" } else { "✗" };
    let comment = |comment: &referee::Comment| println!("    [{}] {} {}{}\n        {}\n        “{}”\n        → {}", if comment.major { "重要" } else { "次要" }, comment.title, mark(comment.found), comment.page.map_or(String::new(), |page| format!(" p.{page}")), comment.body, comment.quote, comment.ask);
    match &outcome.came {
        Came::Read(Ok(read)) => {
            println!("概述（{}，{}）：{}", read.brief.field, read.brief.kind, read.brief.summary);
            for claim in &read.brief.claims { println!("    · {claim}") }
            for referee in &read.referees { println!("R{} {}｜{}｜{}", referee.id, referee.role, referee.field, referee.focus) }
        }
        Came::Review(Ok(report)) => {
            println!("R{} {} → {}：{}\n    {}", job.of, job.referee.role, report.verdict.label(), report.reason, report.summary);
            for strength in &report.strengths { println!("    + {strength}") }
            report.comments.iter().for_each(comment);
        }
        Came::Lens(Ok(comments)) => {
            println!("〔{}〕{} 条", referee::LENSES[job.of].1, comments.len());
            comments.iter().for_each(comment);
        }
        Came::References(entries) => {
            for entry in entries.iter().filter(|entry| entry.looked != Looked::Found) {
                println!("    {:?} {} {}{}", entry.looked, referee::entry_name(entry), entry.text, if entry.differs.is_empty() { String::new() } else { format!("\n        {:?} ← {}", entry.differs, entry.record.as_ref().map_or(String::new(), |record| format!("{} {} {}", record.authors.chars().take(40).collect::<String>(), record.year.unwrap_or(0), record.title))) });
            }
        }
        Came::Claims(Ok((claims, _))) => {
            for claim in claims { println!("    {:?} p.{} “{}”\n        {} {} “{}”", claim.support, claim.page, claim.sentence, claim.note, mark(claim.found), claim.quote) }
        }
        Came::Novelty(Ok(novelty)) => {
            for ran in &novelty.searched { println!("    查 {}：{} → {}", ran.source, ran.query, if ran.error.is_empty() { format!("共 {}，取 {}", ran.total.map_or("?".into(), |n| n.to_string()), ran.got) } else { format!("!!! {}", ran.error) }) }
            for related in &novelty.related { println!("    {} {}｜{} ({}) {}\n        {} {} “{}”", related.bearing.label(), if related.listed { "已引用" } else { "未引用" }, related.paper.authors.chars().take(30).collect::<String>(), related.paper.year.unwrap_or(0), related.paper.title, related.note, mark(related.found), related.quote) }
        }
        Came::Journal(Ok(peers)) => {
            println!("《{}》{} {}–{}：Europe PMC 里有 {} 篇", peers.journal, peers.metrics, peers.years.0, peers.years.1, peers.held.map_or("?".into(), |n| n.to_string()));
            for ran in &peers.searched { println!("    查 {}：{} → {}", ran.source, ran.query, if ran.error.is_empty() { format!("共 {}，取 {}", ran.total.map_or("?".into(), |n| n.to_string()), ran.got) } else { format!("!!! {}", ran.error) }) }
            for (n, peer) in peers.articles.iter().enumerate() { println!("    J{} {} ({}) {}\n        {} {} “{}”", n + 1, peer.paper.authors.chars().take(30).collect::<String>(), peer.paper.year.unwrap_or(0), peer.paper.title, peer.note, mark(peer.found), peer.quote) }
            println!("对照 → {}：{}", peers.standing.label(), peers.summary);
            for lack in &peers.lacks { println!("    - {lack}") }
            for add in &peers.adds { println!("    + {add}") }
        }
        Came::Verdict(Ok(verdict)) => println!("总评 → {}：{}\n    {}\n    去掉重复的：{:?}", verdict.verdict.label(), verdict.reason, verdict.summary, verdict.drop),
        Came::Read(Err(error)) | Came::Review(Err(error)) | Came::Lens(Err(error)) | Came::Claims(Err(error)) | Came::Novelty(Err(error)) | Came::Verdict(Err(error)) | Came::Journal(Err(error)) => println!("!!! {:?}:{} {error}", job.kind, job.of),
    }
    if job.kind == Kind::Read { println!() }
}
