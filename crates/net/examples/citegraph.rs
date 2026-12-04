//! 引文图 of a folder of PDFs: `cargo run --release -p wisp_net --example citegraph -- FOLDER…` takes every PDF as a paper of
//! one library, reads its reference list as the window does, and prints how many papers, edges and works cited together
//! come of it, the papers whose list is not known, and how long each step took. `--all` prints the graph as the assistant
//! is handed it, `--why N` the sentences the N-th edge rests on, `--whys` how many were found for a few entries of each list.
//!
//! With `--check DIR` the graph is held against what the publishers handed to Crossref with the same papers: each entry
//! whose DOI Crossref knows is found in the printed list, and the edges and the works put together are counted right or
//! wrong by those DOIs. It sends the DOIs of the PDFs to Crossref, and keeps the answers in DIR so a second run asks nothing.
//! `--miss` prints the entries that were not known as papers of the library.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use wisp_core::citegraph::{self, Kind, List, Listed};
use wisp_core::lookup;
use wisp_core::model::{Paper, title_key};
use wisp_core::reflist::{self, Entry};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let (check, why) = (value("--check").map(PathBuf::from), value("--why").and_then(|n| n.parse::<usize>().ok()));
    let given: Vec<&String> = args.iter().enumerate().filter(|(at, arg)| !arg.starts_with("--") && (*at == 0 || !matches!(args[at - 1].as_str(), "--check" | "--why"))).map(|(_, arg)| arg).collect();
    let mut files: Vec<PathBuf> = vec![];
    for path in given {
        if Path::new(path).is_dir() { files.extend(std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("pdf")))) } else { files.push(path.into()) }
    }
    files.sort();
    if files.is_empty() { return eprintln!("usage: citegraph FOLDER|FILE.pdf… [--all] [--why N] [--whys] [--check DIR [--miss]]") }
    let fetch = |url: &str| -> Result<String, String> {
        let Some(dir) = &check else { return wisp_net::get_text(url) };
        let _ = std::fs::create_dir_all(dir);
        let mut hash = 0xcbf29ce484222325u64;
        for byte in url.bytes() { hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3) }
        let kept = dir.join(format!("{hash:016x}.json"));
        if let Ok(text) = std::fs::read_to_string(&kept) { return Ok(text) }
        let text = wisp_net::get_text(url)?;
        let _ = std::fs::write(&kept, &text);
        std::thread::sleep(std::time::Duration::from_millis(120));
        Ok(text)
    };

    let (mut papers, mut lists, mut pdfs): (Vec<Paper>, BTreeMap<String, List>, HashMap<String, PathBuf>) = Default::default();
    let mut reading = 0;
    for path in &files {
        let Ok(pages) = wisp_core::fulltext::file_pages(path) else { println!("{}: not read", path.display()); continue };
        let doi = lookup::find_doi(&pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default();
        let mut paper = check.as_ref().filter(|_| !doi.is_empty()).and_then(|_| lookup::crossref_work(&serde_json::from_str::<serde_json::Value>(&fetch(&lookup::crossref_url(&doi)).ok()?).ok()?["message"])).unwrap_or_default();
        if papers.iter().any(|had| !doi.is_empty() && had.doi.eq_ignore_ascii_case(&paper.doi) && !paper.doi.is_empty()) { continue }
        paper.id = format!("p{}", papers.len());
        if paper.title.is_empty() { paper.title = std::fs::read(path).ok().and_then(wisp_core::pdftext::title_guess).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().to_string()) }
        if paper.doi.is_empty() { paper.doi = doi }
        let started = Instant::now();
        let entries = reflist::list(&pages);
        reading += started.elapsed().as_millis();
        lists.insert(paper.id.clone(), List { listed: if entries.is_empty() { Listed::Unknown } else { Listed::Pdf }, entries, asked: false });
        pdfs.insert(paper.id.clone(), path.clone());
        papers.push(paper);
    }
    let here: Vec<String> = papers.iter().map(|paper| paper.id.clone()).collect();
    let started = Instant::now();
    let graph = citegraph::build(&here, &papers, &lists, true);
    let built = started.elapsed();
    let started = Instant::now();
    let chosen = graph.chosen(80, true);
    let layout = graph.place(&chosen);
    let placed = started.elapsed();
    let started = Instant::now();
    let bridges = graph.bridges();
    let joined = started.elapsed();
    let name = |at: usize| format!("{} — {}", graph.nodes[at].name, graph.nodes[at].title.chars().take(90).collect::<String>());
    println!("{} papers, {} entries; {} edges among them, {} works cited by {} or more that are not here ({} edges)", papers.len(), lists.values().map(|list| list.entries.len()).sum::<usize>(), graph.edges.iter().filter(|edge| graph.nodes[edge.to].kind != Kind::Outside).count(), graph.missing().len(), citegraph::SHARED, graph.edges.iter().filter(|edge| graph.nodes[edge.to].kind == Kind::Outside).count());
    println!("lists cut in {reading} ms, graph {built:?}, {} nodes placed on {:.0} x {:.0} in {placed:?}, bridges {joined:?}", chosen.len(), layout.width, layout.height);
    println!("unknown: {:?}; alone: {}", graph.unknown().iter().map(|at| pdfs[&graph.nodes[*at].paper].file_name().unwrap_or_default().to_string_lossy().to_string()).collect::<Vec<_>>(), graph.alone().len());
    for at in graph.core().iter().take(8) { println!("core {}: {}", graph.nodes[*at].cited, name(*at)) }
    for at in &bridges { println!("bridge: {}", name(*at)) }
    for at in graph.missing().iter().take(30) { println!("missing {}: {}", graph.nodes[*at].cited, name(*at)) }
    if args.iter().any(|arg| arg == "--all") { println!("\n{}", graph.record(|node| format!("[{}]", node.name))) }
    if let Some(edge) = why.and_then(|n| graph.edges.get(n)) {
        println!("\n{} cites {}\n  {}", name(edge.from), name(edge.to), edge.entry.text);
        let started = Instant::now();
        let found = std::fs::read(&pdfs[&graph.nodes[edge.from].paper]).ok().and_then(|data| citegraph::passages(data, &edge.entry));
        for passage in found.map(|(passages, _)| passages).unwrap_or_default() { println!("  p{}: {}", passage.page, passage.selected.text) }
        println!("  in {:?}", started.elapsed());
    }
    if args.iter().any(|arg| arg == "--whys") {
        // Every paper's first works with how many sentences each is cited in: none is a place that was not found.
        for paper in &papers {
            let Ok(data) = std::fs::read(&pdfs[&paper.id]) else { continue };
            let entries = &lists[&paper.id].entries;
            let took: Vec<(usize, String)> = entries.iter().step_by((entries.len() / 4).max(1)).take(4).map(|entry| citegraph::passages(data.clone(), entry).map_or((0, String::new()), |(found, _)| (found.len(), found.first().map(|passage| format!("p{} {}", passage.page, passage.selected.text)).unwrap_or_default()))).collect();
            println!("{}: {:?}", pdfs[&paper.id].file_name().unwrap_or_default().to_string_lossy(), took.iter().map(|(n, _)| n).collect::<Vec<_>>());
            for (_, text) in took { println!("    {}", text.chars().take(420).collect::<String>()) }
        }
    }
    if check.is_none() { return }

    // What Crossref says each printed entry is, by the entry's own words: the first author, the year and the title or the page.
    let mut truth: HashMap<(String, String), String> = HashMap::new();
    for paper in papers.iter().filter(|paper| !paper.doi.is_empty()) {
        let Some(body) = fetch(&lookup::crossref_url(&paper.doi)).ok().and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok()) else { continue };
        let printed: Vec<(&Entry, String)> = lists[&paper.id].entries.iter().map(|entry| (entry, title_key(&entry.text))).collect();
        for reference in body["message"]["reference"].as_array().into_iter().flatten() {
            let part = |key: &str| title_key(reference[key].as_str().unwrap_or(""));
            let (doi, author, year, title, page, volume) = (wisp_core::model::normalize_doi(reference["DOI"].as_str().unwrap_or("")), part("author"), part("year"), part("article-title"), part("first-page"), part("volume"));
            if doi.is_empty() { continue }
            let whole = title_key(reference["unstructured"].as_str().unwrap_or(""));
            let names = |key: &String| (title.len() >= 16 && key.contains(&title)) || (!whole.is_empty() && (key.contains(&whole) || whole.contains(key.as_str()))) || (author.len() >= 3 && !page.is_empty() && !volume.is_empty() && key.contains(&year) && key.contains(&format!("{volume}{page}")) && key.contains(&author));
            let found: Vec<&Entry> = printed.iter().filter(|(entry, key)| entry.doi == doi || names(key)).map(|(entry, _)| *entry).collect();
            if let [one] = found[..] { truth.insert((paper.id.clone(), one.text.clone()), doi); }
        }
    }
    let mut citing: HashMap<&String, HashSet<&String>> = HashMap::new();
    for ((paper, _), doi) in &truth { citing.entry(doi).or_default().insert(paper); }
    let here: HashMap<String, usize> = graph.nodes.iter().enumerate().filter(|(_, node)| node.kind == Kind::Here).filter_map(|(at, node)| Some((wisp_core::model::normalize_doi(&papers.iter().find(|paper| paper.id == node.paper)?.doi), at))).filter(|(doi, _)| !doi.is_empty()).collect();
    println!("\nCrossref names {} printed entries", truth.len());
    // Edges among the papers.
    let said: HashSet<(usize, usize)> = truth.iter().filter_map(|((paper, _), doi)| Some((graph.nodes.iter().position(|node| node.paper == *paper)?, *here.get(doi)?))).filter(|(a, b)| a != b).collect();
    let drawn: HashSet<(usize, usize)> = graph.edges.iter().filter(|edge| graph.nodes[edge.to].kind == Kind::Here).map(|edge| (edge.from, edge.to)).collect();
    println!("edges among them: Crossref {}, drawn of those {}, drawn beside them {}", said.len(), said.intersection(&drawn).count(), drawn.difference(&said).count());
    for (a, b) in said.difference(&drawn) { println!("  lost: {} -> {}", name(*a), name(*b)) }
    for (a, b) in drawn.difference(&said) { println!("  beside: {} -> {} by {}", name(*a), name(*b), graph.edges.iter().find(|edge| (edge.from, edge.to) == (*a, *b)).map_or("", |edge| edge.entry.text.as_str())) }
    // Works cited together.
    let (mut whole, mut parted, mut lost) = (0, 0, 0);
    for (doi, by) in citing.iter().filter(|(doi, by)| by.len() >= citegraph::SHARED && !here.contains_key(**doi)) {
        let nodes: Vec<usize> = graph.edges.iter().filter(|edge| graph.nodes[edge.to].kind == Kind::Outside && truth.get(&(graph.nodes[edge.from].paper.clone(), edge.entry.text.clone())) == Some(doi)).map(|edge| edge.to).collect();
        let apart: HashSet<usize> = nodes.iter().copied().collect();
        if apart.len() == 1 && nodes.len() >= by.len() { whole += 1; continue }
        if apart.is_empty() { lost += 1 } else { parted += 1 }
        println!("  parted ({} of {}): {doi}", nodes.len(), by.len());
        for ((_, text), _) in truth.iter().filter(|(_, other)| other == doi) { println!("      {:?} | {text}", { let work = citegraph::Work::of(&Entry { text: text.clone(), ..Default::default() }); (work.family.clone(), work.year, work.title.clone()) }) }
    }
    let mut mixed = 0;
    for at in graph.missing() {
        let dois: HashSet<&String> = graph.edges.iter().filter(|edge| edge.to == at).filter_map(|edge| truth.get(&(graph.nodes[edge.from].paper.clone(), edge.entry.text.clone()))).collect();
        if dois.len() > 1 { mixed += 1; println!("  mixed: {} is {dois:?}", name(at)); for edge in graph.edges.iter().filter(|edge| edge.to == at) { println!("      {:?} | {}", truth.get(&(graph.nodes[edge.from].paper.clone(), edge.entry.text.clone())), edge.entry.text) } }
    }
    println!("works cited by {} or more: {whole} whole, {parted} in parts, {lost} not seen; {mixed} of {} nodes hold two works", citegraph::SHARED, graph.missing().len());
    // Entries known by a title: each work Crossref names, as if the library had it.
    let dois: Vec<&String> = { let mut all: Vec<&String> = citing.keys().copied().collect(); all.sort(); all };
    let mut shelf: Vec<Paper> = vec![];
    for some in dois.chunks(40) {
        let filter = some.iter().filter(|doi| !doi.contains(',')).map(|doi| format!("doi:{doi}")).collect::<Vec<_>>().join(",");
        let Ok(body) = fetch(&format!("https://api.crossref.org/works?rows=40&filter={}", filter.replace('<', "%3C").replace('>', "%3E").replace('#', "%23").replace('+', "%2B").replace(';', "%3B"))) else { continue };
        let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        for work in body["message"]["items"].as_array().into_iter().flatten() { if let Some(paper) = lookup::crossref_work(work) { shelf.push(Paper { id: wisp_core::model::normalize_doi(&paper.doi), ..paper }) } }
    }
    let known: HashSet<String> = shelf.iter().map(|paper| paper.id.clone()).collect();
    let started = Instant::now();
    let on = reflist::Shelf::of(&shelf);
    let (mut right, mut wrong, mut none) = (0, 0, 0);
    for ((_, text), doi) in truth.iter().filter(|(_, doi)| known.contains(*doi)) {
        // By its words alone: the DOI a list prints is left out.
        match on.holds(&Entry { text: text.clone(), ..Default::default() }) {
            Some(id) if id == *doi => right += 1,
            Some(id) => { wrong += 1; println!("  taken for {id}, is {doi}: {text}") }
            None => { none += 1; if args.iter().any(|arg| arg == "--miss") { println!("  not known {doi} ({}): {text}", shelf.iter().find(|paper| paper.id == *doi).map_or("", |paper| paper.title.as_str())) } }
        }
    }
    println!("of a library of {}: {right} entries known, {wrong} taken for another, {none} not known, in {:?}", shelf.len(), started.elapsed());
}
