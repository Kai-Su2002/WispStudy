//! How right is 按题目补全 on records that came without a DOI? Every record of a BibTeX file (by default
//! `complete_probe.bib` beside this file: Google Scholar's export cut down to title, authors, journal and year)
//! is read as an import reads it (`import::parse_references`), asked for the way 批量补全 asks
//! (`complete::find` with the title, the first author's family name and the year), one after the other with no
//! pause between, and what came back is held against the DOI the record's `annote` names.
//!
//!     cargo run -p wisp_net --example complete_probe -- [--file records.bib] [--gap 0] [--by-doi]
//!
//! A line a record: the first candidate and whether it is the paper, whether it is `sure` (`complete::sure`: what 批量补全 ticks
//! before the person looks), where the right
//! DOI stands among the candidates, which source failed and how long the record took. `--gap` waits that many
//! milliseconds between records. `--by-doi` asks for each record's right DOI instead (`complete::by_identifier`):
//! what 批量补全 does with a paper that has its DOI, and a check that the `annote`s are right.
//! Nothing of a real library is read or written, and no address of the settings is sent.

use std::time::Instant;
use wisp_core::complete::{self, Candidate};
use wisp_core::import;
use wisp_core::model::Paper;

/// The DOIs a record counts as right, from its `annote`: `-` is none, `|` parts others of the same work.
fn right(paper: &Paper) -> (Vec<String>, bool) {
    let parts: Vec<String> = paper.notes.split('|').map(|part| part.trim().to_lowercase()).filter(|part| !part.is_empty()).collect();
    let none = parts.first().is_some_and(|first| first == "-");
    (parts.into_iter().filter(|part| part != "-").collect(), none)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let file = value("--file").unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/examples/complete_probe.bib").to_string());
    let gap = value("--gap").and_then(|gap| gap.parse::<u64>().ok()).unwrap_or(0);
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
    let papers = import::parse_references(&text, "probe").unwrap_or_else(|e| panic!("{e}"));
    println!("{} records from {file}\n", papers.len());
    if args.iter().any(|arg| arg == "--by-doi") { return by_doi(&papers, gap) }

    let (mut top_right, mut top_wrong, mut nothing, mut sure_right, mut sure_wrong, mut anywhere, mut failures, mut abstracts) = (0, 0, 0, 0, 0, 0, 0, 0);
    let mut seconds = vec![];
    for (at, paper) in papers.iter().enumerate() {
        if at > 0 && gap > 0 { std::thread::sleep(std::time::Duration::from_millis(gap)) }
        let (dois, none) = right(paper);
        let is_right = |candidate: &Candidate| dois.contains(&candidate.paper.doi.to_lowercase());
        let started = Instant::now();
        let found = complete::find(&complete::query(paper), &wisp_net::get_text);
        let took = started.elapsed().as_secs_f32();
        seconds.push(took);
        let failed: Vec<String> = found.asked.iter().filter(|asked| !asked.error.is_empty()).map(|asked| format!("{}: {}", asked.source, asked.error)).collect();
        failures += failed.len();
        let rank = found.candidates.iter().position(is_right);
        if rank.is_some() { anywhere += 1 }
        let top = match found.candidates.first() {
            None => {
                nothing += 1;
                "nothing".to_string()
            }
            Some(first) if is_right(first) => {
                top_right += 1;
                format!("right   {:.2} {}", first.similarity, first.paper.doi)
            }
            Some(first) => {
                top_wrong += 1;
                format!("WRONG   {:.2} {} «{}»", first.similarity, first.paper.doi, first.paper.title.chars().take(50).collect::<String>())
            }
        };
        let surely = match complete::sure(&found.candidates).map(|at| &found.candidates[at]) {
            Some(candidate) if is_right(candidate) => {
                sure_right += 1;
                if !candidate.paper.abstract_text.is_empty() { abstracts += 1 }
                "sure:right".to_string()
            }
            Some(candidate) => {
                sure_wrong += 1;
                format!("SURE:WRONG {} «{}» same {:?}", candidate.paper.doi, candidate.paper.title.chars().take(40).collect::<String>(), candidate.same)
            }
            None => {
                let reasons: Vec<String> = found.candidates.first().map(|first| first.differs.clone()).unwrap_or_default();
                format!("not sure {reasons:?}")
            }
        };
        let wanted = if none { "(no DOI)".to_string() } else { dois.first().cloned().unwrap_or_default() };
        println!("{:>2} {:5.1}s  {top}\n          {surely}; right one {} of {}; wanted {wanted}{}", at + 1, took, rank.map_or("-".to_string(), |rank| (rank + 1).to_string()), found.candidates.len(), if failed.is_empty() { String::new() } else { format!("\n          failed: {}", failed.join("; ")) });
    }
    seconds.sort_by(f32::total_cmp);
    let total: f32 = seconds.iter().sum();
    println!("\n{} records: first candidate right {top_right}, wrong {top_wrong}, nothing found {nothing}; the right one among the candidates {anywhere}", papers.len());
    println!("sure: {} (right {sure_right}, wrong {sure_wrong}); of the right ones {abstracts} with an abstract", sure_right + sure_wrong);
    println!("sources failed {failures} times; seconds a record: median {:.1}, slowest {:.1}, all {total:.0}", seconds[seconds.len() / 2], seconds.last().copied().unwrap_or(0.));
}

/// Each record asked for by its right DOI, as 批量补全 asks for a paper that has one.
fn by_doi(papers: &[Paper], gap: u64) {
    let (mut sure, mut unsure, mut failed) = (0, 0, 0);
    for (at, paper) in papers.iter().enumerate() {
        let (dois, _) = right(paper);
        let Some(doi) = dois.first() else { continue };
        if at > 0 && gap > 0 { std::thread::sleep(std::time::Duration::from_millis(gap)) }
        let held = Paper { doi: doi.clone(), ..paper.clone() };
        let started = Instant::now();
        let found = complete::by_identifier(&held, false, &wisp_net::get_text);
        let took = started.elapsed().as_secs_f32();
        match found {
            Ok(candidate) if complete::sure(std::slice::from_ref(&candidate)).is_some() => {
                sure += 1;
                println!("{:>2} {took:4.1}s sure   {doi} fields {:?}", at + 1, complete::suggested(&held, &candidate.paper, false));
            }
            Ok(candidate) => {
                unsure += 1;
                println!("{:>2} {took:4.1}s UNSURE {doi} {:.2} {:?} «{}»", at + 1, candidate.similarity, candidate.differs, candidate.paper.title);
            }
            Err(error) => {
                failed += 1;
                println!("{:>2} {took:4.1}s FAILED {doi}: {error}", at + 1);
            }
        }
    }
    println!("\nby DOI: sure {sure}, not sure {unsure}, failed {failed}");
}
