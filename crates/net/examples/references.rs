//! The reference list of a PDF as 全库查找 reads it: `cargo run -p wisp_net --example references -- FILE.pdf`
//! prints every entry `reflist::entries` cuts out of each page, on one line. With `--find` each entry is looked
//! up as the window's 「加入文献库」 would (Crossref, one entry a second) and the record taken is printed under
//! it, or that none was; `--find 10` stops after ten. For a list that is cut in the wrong places, and for
//! counting how many of a paper's references are found.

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
