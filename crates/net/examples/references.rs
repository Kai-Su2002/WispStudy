//! The reference list of a PDF as 全库查找 reads it: `cargo run -p wisp_net --example references -- FILE.pdf`
//! prints every entry `reflist::entries` cuts out of each page, on one line. With `--find` each entry is looked
//! up as the window's 「加入文献库」 would (Crossref, one entry a second) and the record taken is printed under
//! it, or that none was; `--find 10` stops after ten. For a list that is cut in the wrong places, and for
//! counting how many of a paper's references are found. With `--list` it prints the whole list as the window's
//! 参考文献 shows it (`reflist::list`, entries that run over a page's end in one piece), each with its number and
//! page, and the numbers that could not be cut; `--deposited` beside it asks Crossref, by the DOI on the paper's
//! first pages, how long the list its publisher handed in is. With `--body` it prints the pages as a model is
//! handed them, without the list (`reflist::body`), what that comes to in tokens, and every stretch of the paper's
//! own paragraphs that went with it.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.iter().find(|arg| !arg.starts_with("--") && arg.parse::<usize>().is_err()) else {
        eprintln!("usage: references FILE.pdf [--find [N] | --list [--deposited] | --body]");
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
    if args.iter().any(|arg| arg == "--body") {
        let started = std::time::Instant::now();
        let body = wisp_core::reflist::body(&pages);
        let took = started.elapsed().as_millis();
        for (n, page) in body.pages.iter().enumerate() { println!("===== page {}\n{page}", n + 1) }
        // What the paper says and is no longer there, by eight words of its paragraphs at a time.
        let bare = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let (whole, read) = (bare(&pages.join("\n")), bare(&body.pages.join("\n")));
        let blocks = wisp_core::structure::blocks(&pages);
        let labels = wisp_core::structure::assign_sure(&blocks, "").0;
        let (mut said, mut lost) = (0, vec![]);
        for paragraph in wisp_core::structure::paragraphs(&blocks, &labels) {
            for words in paragraph.text.split_whitespace().collect::<Vec<_>>().chunks(8) {
                let wanted = bare(&words.join(" "));
                if wanted.chars().count() < 20 || !whole.contains(&wanted) { continue }
                said += 1;
                if !read.contains(&wanted) { lost.push(format!("p{} {}", paragraph.page, words.join(" "))) }
            }
        }
        for words in &lost { eprintln!("  lost: {words}") }
        let tokens = |pages: &[String]| pages.iter().map(|page| wisp_core::compact::text_tokens(page)).sum::<usize>();
        return eprintln!("{} left out; {} tokens of {}; {} of {said} stretches of the text lost; {took} ms", body.left_out, tokens(&body.pages), tokens(&pages), lost.len());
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
