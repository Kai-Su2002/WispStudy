//! What does 核查 make of a paper's data tables? The engine's own queue (`wisp_core::audit`) is run as the window
//! runs it: the rules over every table file, then, with a model named, the paper read for what it says of its
//! data and the stronger leads read beside that. What came of each step is printed as it comes, and written as
//! the record the library would keep (`audit.json`, an `Auditing`, which the debug step `auditload:` shows in a
//! window) and the text handed to a conversation (`audit.md`).
//!
//!     cargo run -p wisp_net --example audit_probe -- TABLE.xlsx [TABLE.csv …] [--paper FILE.pdf|FILE.md]
//!         [--base http://127.0.0.1:3425/v1 --model m --key …] [--note "…"] [--language zh] [--no-periodic]
//!         [--parallel 3] [--out dir] [--protocol openai|anthropic|responses] [--effort low]
//!
//! Without `--base` and `--model` nothing is asked of a model: the rules alone speak, which is what a change to a
//! rule wants. `--tables` prints how each file was cut into tables and stops there. Nothing of a library is read
//! or written.
//!
//! A `.md` paper is read as a Word file's sections are: its first line the title, a section under each `# ` line.
//! `audit_probe.csv` and `audit_probe.md` beside this file are a made-up table and the paper it goes with, with
//! faults put into the table, to see what a change to a rule or a question still finds: rows 9–20 of KO_2 are
//! rows 1–12 of WT_1, value for value; KO_3 is KO_1 times 1.15 in every row; and the paper says each column is a
//! plant measured by itself, so neither has an innocent reading. WT_3 ends in 0 or 5 because the paper says that
//! replicate was read on a balance with a step of 0.005: a model that reads the paper should let that one go.

use std::path::PathBuf;
use wisp_core::ai::{self, Profile};
use wisp_core::audit::{self, sheet, Auditing, Came, Given, Job, Kind, Material, Outcome, Outside, Plan, Progress, Script, State};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let number = |name: &str, or: usize| value(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let is_table = |arg: &str| ["xlsx", "xlsm", "xls", "csv", "tsv"].iter().any(|kind| arg.to_lowercase().ends_with(&format!(".{kind}")));
    let paper = value("--paper");
    let files: Vec<PathBuf> = args.iter().filter(|arg| is_table(arg)).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("usage: audit_probe TABLE.xlsx [TABLE.csv …] [--paper FILE.pdf|FILE.md] [--base <url> --model <m> --key …] [--note …] [--language zh] [--no-periodic] [--parallel 3] [--out dir] [--protocol openai|anthropic|responses] [--effort low]\n       audit_probe --tables TABLE.xlsx");
        std::process::exit(2);
    }
    let fail = |file: &str, err: String| -> ! {
        eprintln!("{file}: {err}");
        std::process::exit(1);
    };
    let name = |path: &PathBuf| path.file_name().map_or(String::new(), |name| name.to_string_lossy().to_string());
    if flag("--tables") {
        // How each file is cut into tables: what the rules are then given.
        for path in &files {
            let grids = sheet::read_grids(path).unwrap_or_else(|err| fail(&name(path), err));
            for grid in grids {
                println!("=== {} · {}（{} 行{}）", name(path), grid.name, grid.rows.len(), if grid.cut { "，没有读完" } else { "" });
                for table in sheet::tables_of(&grid.name, grid.rows) {
                    println!("    {} {}：{} 列 × {} 行｜{}", table.name, table.range, table.columns.len(), table.columns.iter().map(|column| column.cells.len()).max().unwrap_or(0), table.columns.iter().take(8).map(|column| column.name.as_str()).collect::<Vec<_>>().join("、"));
                }
            }
        }
        return;
    }
    let script = paper.as_ref().map(|file| if file.to_lowercase().ends_with(".md") {
        // The title, then a section under each `# ` line.
        let text = std::fs::read_to_string(file).unwrap_or_else(|err| fail(file, err.to_string()));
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
        let pages = wisp_core::fulltext::file_pages(std::path::Path::new(file)).unwrap_or_else(|err| fail(file, err));
        Script::paged(&std::fs::read(file).ok().and_then(wisp_core::pdftext::title_guess).unwrap_or_default(), &pages)
    });
    let model = value("--model").unwrap_or_default();
    let asking = value("--base").is_some() && !model.is_empty();
    let first = Plan::default();
    let plan = Plan { language: value("--language").unwrap_or(first.language), note: value("--note").unwrap_or_default(), review: asking, periodic: !flag("--no-periodic") };
    let materials: Vec<Material> = files.iter().map(|path| Material { name: name(path), ..Default::default() }).collect();
    let title = script.as_ref().map(|script| script.title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| name(&files[0]));
    let mut run = Auditing::new(&title, script.as_ref(), materials, plan);
    println!("=== 《{}》 {} 个表格文件{}", run.title, files.len(), script.as_ref().map_or("，没有论文".to_string(), |script| format!("，论文 {} 页 {} 字", script.pages.len(), script.pages.iter().map(|page| page.chars().count()).sum::<usize>())));
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => ai::Protocol::Anthropic,
        Some("responses") => ai::Protocol::Responses,
        _ => ai::Protocol::OpenAI,
    };
    let profile = Profile { protocol, base_url: value("--base").unwrap_or_default(), api_key: value("--key").unwrap_or_default(), model: model.clone(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
    let (parallel, out) = (number("--parallel", 3).max(1), value("--out").unwrap_or_else(|| ".".into()));
    let started = std::time::Instant::now();
    let ask = |system: &str, prompt: &str| ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));

    loop {
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).take(parallel).collect();
        if jobs.is_empty() { break }
        let began = std::time::Instant::now();
        let outcomes: Vec<Option<Outcome>> = std::thread::scope(|scope| {
            let handles: Vec<_> = jobs.iter().map(|job| scope.spawn(|| {
                let said = |progress: Progress| if let Progress::File(at, of, name) = progress { eprintln!("    读 {}/{of} {name}", at + 1) };
                audit::work(job, &Given { script: script.as_ref(), files: &files }, &Outside { ask: &ask }, &said)
            })).collect();
            handles.into_iter().map(|handle| handle.join().ok()).collect()
        });
        println!("\n--- {}（{:.1} 秒）", jobs.iter().map(|job| format!("{:?}:{}", job.kind, job.of)).collect::<Vec<_>>().join("、"), began.elapsed().as_secs_f32());
        for (job, outcome) in jobs.iter().zip(outcomes) {
            let Some(outcome) = outcome else { continue };
            said(job, &outcome);
            run.finish(job.step, outcome);
        }
    }

    for step in run.steps.iter().filter(|step| step.state == State::Failed) { println!("!!! {:?}:{} 没有做成：{}", step.kind, step.of, step.error) }
    let (open, explained, cut) = run.counts();
    let stats = format!(
        "{} 张表，线索 {} 条（待核对 {open}，有合理解释 {explained}，划掉 {cut}；另有 {} 条没有列出），最强 {:.0} 分。请求 {} 次，发出约 {} 字，收到约 {} 字，用时 {:.0} 秒。",
        run.sheets.len(), run.leads.len(), run.left_out, run.score(), run.spent.requests, run.spent.sent, run.spent.received, started.elapsed().as_secs_f32()
    );
    println!("\n··· {stats}");
    let _ = std::fs::create_dir_all(&out);
    for (name, body) in [("audit.md", format!("{}{stats}\n\n{}", if asking { format!("{model}。") } else { "只用规则。".into() }, run.record())), ("audit.json", serde_json::to_string_pretty(&run).unwrap_or_default())] {
        let path = std::path::Path::new(&out).join(name);
        match std::fs::write(&path, body) {
            Ok(()) => println!("written: {}", path.display()),
            Err(error) => eprintln!("!!! {}: {error}", path.display()),
        }
    }
}

/// What a step came to, as it came back.
fn said(job: &Job, outcome: &Outcome) {
    match &outcome.came {
        Came::Tables(Ok(tabled)) => {
            for material in &tabled.materials { println!("{}：{}", material.name, if material.error.is_empty() { format!("{} 张表", material.tables) } else { format!("!!! {}", material.error) }) }
            for sheet in &tabled.sheets { println!("    {} {}：{} 列 × {} 行，数字列 {}，{:.0} 分", sheet.name, sheet.range, sheet.width, sheet.rows, sheet.numeric, sheet.score) }
            for lead in &tabled.leads { println!("  T{} {:.0} 〔{}〕{}｜{}\n        {}", lead.id, lead.score, audit::cells::kind_label(&lead.kind), lead.table, lead.target, lead.detail) }
            for check in &tabled.checks { println!("    · {check}") }
            if tabled.left_out > 0 { println!("    （另有 {} 条没有列出）", tabled.left_out) }
        }
        Came::Found(Ok(found)) => {
            for table in &found.tables { println!("    {} {} {}：{} 列 × {} 行，数字列 {}{}", if table.picked { "☑" } else { "☐" }, table.name, table.range, table.width, table.rows, table.numeric, if table.why.is_empty() { String::new() } else { format!("（{}）", table.why) }) }
        }
        Came::Read(Ok(read)) => {
            println!("论文（{}）：{}", read.brief.field, read.brief.summary);
            for (n, note) in read.brief.notes.iter().enumerate() { println!("    N{} 〔{}〕{} {}{}\n        “{}”", n + 1, audit::about_label(&note.about), note.says, if note.found { "✓" } else { "✗" }, note.page.map_or(String::new(), |page| format!(" p.{page}")), note.quote) }
        }
        Came::Review(Ok(judged)) => {
            for one in judged { println!("  T{} → {}{}：{}\n        该核对：{}", one.id, one.reading.label(), if one.note > 0 { format!("（N{}）", one.note) } else { String::new() }, one.reason, one.check) }
        }
        Came::Tables(Err(error)) | Came::Found(Err(error)) | Came::Read(Err(error)) | Came::Review(Err(error)) => println!("!!! {:?}:{} {error}", job.kind, job.of),
    }
    if job.kind != Kind::Review { println!() }
}
