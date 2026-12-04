//! The reference list of a PDF as 全库查找 reads it: `cargo run -p wisp_net --example references -- FILE.pdf`
//! prints every entry `reflist::entries` cuts out of each page, on one line. With `--find` each entry is looked
//! up as the window's 「加入文献库」 would (Crossref, one entry a second) and the record taken is printed under
//! it, or that none was; `--find 10` stops after ten. For a list that is cut in the wrong places, and for
//! counting how many of a paper's references are found. With `--list` it prints the whole list as the window's
//! 参考文献 shows it (`reflist::list`, entries that run over a page's end in one piece), each with its number and
//! page, and the numbers that could not be cut; `--deposited` beside it asks Crossref, by the DOI on the paper's
//! first pages, how long the list its publisher handed in is.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.iter().find(|arg| !arg.starts_with("--") && arg.parse::<usize>().is_err()) else {
        eprintln!("usage: references FILE.pdf [--find [N]]");
        std::process::exit(2);
    };
    let find = args.iter().position(|arg| arg == "--find");
    let most = find.and_then(|at| args.get(at + 1)).and_then(|n| n.parse::<usize>().ok()).unwrap_or(usize::MAX);
    let pages = wisp_core::fulltext::file_pages(std::path::Path::new(path)).unwrap_or_else(|err| {
        eprintln!("{path}: {err}");
        std::process::exit(1);
    });
    if args.iter().any(|arg| arg == "--list") {
        let list = wisp_core::reflist::list(&pages);
        for entry in &list { println!("{} p{} {}", entry.number.map_or("-".to_string(), |number| number.to_string()), entry.page, entry.text) }
        let missing = wisp_core::reflist::missing(&list);
        let deposited = args.iter().any(|arg| arg == "--deposited").then(|| {
            let doi = wisp_core::lookup::find_doi(&pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default();
            match wisp_core::reflist::deposited(&doi, &wisp_net::get_text) {
                Ok(entries) => format!("; Crossref has {} of {doi}, {} with a DOI", entries.len(), entries.iter().filter(|entry| !entry.doi.is_empty()).count()),
                Err(err) => format!("; Crossref on {doi}: {err}"),
            }
        });
        return eprintln!("{} entries, {} not cut {missing:?}{}", list.len(), missing.len(), deposited.unwrap_or_default());
    }
    let (mut entries, mut asked, mut found) = (0, 0, 0);
    for (number, page) in pages.iter().enumerate() {
        let cut = wisp_core::reflist::entries(page);
        if cut.is_empty() { continue }
        println!("===== page {} ({} entries)", number + 1, cut.len());
        for (_, entry) in cut {
            entries += 1;
            println!("{entry}");
            if find.is_none() || asked >= most { continue }
            asked += 1;
            match wisp_core::reflist::find(&entry, &wisp_net::get_text) {
                Ok(Some(paper)) => {
                    found += 1;
                    println!("    -> {} | {} {} | {}", paper.doi, paper.journal, paper.year.map_or(String::new(), |year| year.to_string()), paper.title);
                }
                Ok(None) => println!("    -> no record whose title the entry says"),
                Err(err) => println!("    -> {err}"),
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    eprintln!("{entries} entries on {} pages{}", pages.len(), if find.is_some() { format!("; {found} of {asked} found") } else { String::new() });
}
