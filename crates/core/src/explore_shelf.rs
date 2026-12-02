//! What 探索 finds on the person's own shelf: the papers of their libraries that bear on an idea, and the full texts
//! those libraries hold. An exploration reads a text that is here before it looks for an open one, and sets an idea
//! beside the library's papers as it does beside the databases'. Everything here only reads; a library that cannot
//! be opened is passed over.
//!
//! An idea's queries are written for a database (`root* AND (wall OR "cell wall")`), so `search` reads them as one
//! does: a paper is found when its title and abstract say every concept, each in one of the words offered for it.

use crate::libraries::LibraryInfo;
use crate::model::Paper;
use crate::store::Store;
use crate::structure;
use std::cell::OnceCell;
use std::collections::HashSet;

/// The libraries an exploration reads: the one it is in first, then those on the shelf. Each is opened when it is first asked.
pub struct Shelf {
    places: Vec<Place>,
}

struct Place {
    info: LibraryInfo,
    /// Its papers are looked through for an idea. The others are only asked for a text.
    searched: bool,
    store: OnceCell<Option<Store>>,
    papers: OnceCell<Vec<Paper>>,
}

impl Place {
    fn store(&self) -> Option<&Store> {
        self.store.get_or_init(|| Store::open(&self.info.dir).ok()).as_ref()
    }

    /// Its papers but those the person put out of sight.
    fn papers(&self) -> &[Paper] {
        self.papers.get_or_init(|| self.store().and_then(|store| store.papers_with_inbox().ok()).unwrap_or_default().into_iter().filter(|paper| paper.screening != "irrelevant").collect())
    }
}

/// A paper of an exploration as a library holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnShelf {
    pub library: String,
    pub library_name: String,
    pub paper: String,
    /// Its full text is there and could be read.
    pub text: bool,
}

impl Shelf {
    /// The shelf as an exploration in the library `here` reads it. In a library of the person's own the papers looked
    /// through are its own; a conversation begun on the home page has none yet, so there they are the whole shelf's.
    pub fn new(libraries: &[LibraryInfo], here: &LibraryInfo) -> Shelf {
        let place = |info: &LibraryInfo, searched: bool| Place { info: info.clone(), searched, store: OnceCell::new(), papers: OnceCell::new() };
        let mut places = vec![place(here, true)];
        places.extend(libraries.iter().filter(|info| info.id != here.id && !info.draft).map(|info| place(info, here.draft)));
        Shelf { places }
    }

    /// Where a paper is held: the library the exploration is in when it has the text or no other has, else the first that has the text.
    pub fn find(&self, paper: &Paper) -> Option<OnShelf> {
        let mut found: Option<OnShelf> = None;
        for place in &self.places {
            let Some(store) = place.store() else { continue };
            let Some(id) = store.holds(paper).ok().flatten() else { continue };
            let text = store.paper_pages(&id).ok().flatten().is_some_and(|pages| readable(&pages));
            let here = OnShelf { library: place.info.id.clone(), library_name: place.info.name.clone(), paper: id, text };
            if text { return Some(here) }
            found = found.or(Some(here));
        }
        found
    }

    /// The pages of a paper's full text, when a library holds it.
    pub fn text(&self, paper: &Paper) -> Option<Vec<String>> {
        self.places.iter().filter_map(Place::store).find_map(|store| store.holds(paper).ok().flatten().and_then(|id| store.paper_pages(&id).ok().flatten()).filter(|pages| readable(pages)))
    }

    /// Whether there is a paper to look through.
    pub fn is_empty(&self) -> bool {
        self.looked_through().next().is_none()
    }

    fn looked_through(&self) -> impl Iterator<Item = &Paper> {
        self.places.iter().filter(|place| place.searched).flat_map(|place| place.papers())
    }

    /// The papers that say what a database's query asks, the ones that say most of it first, at most `limit`; and how
    /// many there are. Only those with an abstract: the others say nothing to read.
    pub fn search(&self, query: &str, limit: usize) -> (usize, Vec<Paper>) {
        let concepts = concepts(query);
        if concepts.is_empty() { return (0, vec![]) }
        let met: Vec<&Paper> = self.looked_through().filter(|paper| !paper.abstract_text.trim().is_empty()).filter(|paper| {
            let bag: HashSet<String> = structure::words(&said(paper)).into_iter().collect();
            concepts.iter().all(|concept| concept.iter().any(|words| words.iter().all(|word| bag.contains(word))))
        }).collect();
        let words: Vec<&str> = concepts.iter().flatten().flatten().map(String::as_str).collect();
        (met.len(), ranked(&met, &words.join(" "), limit))
    }

    /// The papers nearest to a few words of the person's, for what an exploration begins from: those that say more
    /// than half of them.
    pub fn near(&self, words: &str, limit: usize) -> Vec<Paper> {
        let wanted: HashSet<String> = structure::words(words).into_iter().collect();
        if wanted.is_empty() { return vec![] }
        let met: Vec<&Paper> = self.looked_through().filter(|paper| !paper.abstract_text.trim().is_empty()).filter(|paper| {
            let bag: HashSet<String> = structure::words(&said(paper)).into_iter().collect();
            wanted.iter().filter(|word| bag.contains(*word)).count() * 2 > wanted.len()
        }).collect();
        ranked(&met, words, limit)
    }

    /// What the library the exploration is in holds, for a model to know what is at hand: the papers the person starred,
    /// took in or read first.
    pub fn some(&self, limit: usize) -> Vec<Paper> {
        let mut papers: Vec<&Paper> = self.places[0].papers().iter().collect();
        papers.sort_by_key(|paper| (!paper.starred, paper.screening != "included", paper.reading == "unread"));
        papers.into_iter().take(limit).map(record).collect()
    }

    /// The papers of these ids of the library the exploration is in.
    pub fn these(&self, ids: &[String]) -> Vec<Paper> {
        ids.iter().filter_map(|id| self.places[0].papers().iter().find(|paper| paper.id == *id)).map(record).collect()
    }
}

/// Whether pages hold enough to be a paper's text: a cover page or an abstract alone is not one.
fn readable(pages: &[String]) -> bool {
    pages.iter().map(String::len).sum::<usize>() > 2000
}

fn said(paper: &Paper) -> String {
    format!("{} {}", paper.title, paper.abstract_text)
}

/// The record of a paper without what is the person's own in its library: it goes into an exploration, and from
/// there perhaps into another library.
fn record(paper: &Paper) -> Paper {
    Paper {
        title: paper.title.clone(), doi: paper.doi.clone(), pmid: paper.pmid.clone(), authors: paper.authors.clone(), year: paper.year, journal: paper.journal.clone(),
        volume: paper.volume.clone(), issue: paper.issue.clone(), pages: paper.pages.clone(), publication_status: paper.publication_status.clone(), url: paper.url.clone(), abstract_text: paper.abstract_text.clone(),
        source: paper.source.clone(), ..Default::default()
    }
}

/// The best of `papers` for `words`, one of each paper where two libraries hold it.
fn ranked(papers: &[&Paper], words: &str, limit: usize) -> Vec<Paper> {
    let texts: Vec<String> = papers.iter().map(|paper| said(paper)).collect();
    let (texts, owners): (Vec<&str>, Vec<&str>) = (texts.iter().map(String::as_str).collect(), papers.iter().map(|paper| paper.id.as_str()).collect());
    let mut out: Vec<Paper> = vec![];
    for (at, _) in structure::rank(&texts, &owners, words, usize::MAX) {
        if out.len() >= limit { break }
        if !out.iter().any(|taken| crate::explore::same(taken, papers[at])) { out.push(record(papers[at])) }
    }
    out
}

/// A database's query as what it asks for: each concept, the words offered for it, each of those as the words it is
/// made of. What is excluded and the names of fields are passed over.
fn concepts(query: &str) -> Vec<Vec<Vec<String>>> {
    let mut out = vec![];
    for part in split(query, "AND") {
        // `a NOT b`: what is wanted is before it.
        let wanted = split(&part, "NOT").into_iter().next().unwrap_or_default();
        let inside = wanted.trim().strip_prefix('(').and_then(|rest| rest.strip_suffix(')')).unwrap_or(wanted.trim()).to_string();
        // A group of groups is concepts of its own.
        if split(&inside, "AND").len() > 1 {
            out.extend(concepts(&inside));
            continue;
        }
        let offered: Vec<Vec<String>> = split(&inside, "OR").iter().map(|words| structure::words(&plain(words))).filter(|words| !words.is_empty()).collect();
        if !offered.is_empty() { out.push(offered) }
    }
    out
}

/// A query cut at an operator that stands in no parentheses and no quotation.
fn split(query: &str, at: &str) -> Vec<String> {
    let (mut out, mut now, mut depth, mut quoted) = (vec![], String::new(), 0i32, false);
    for word in query.split_inclusive(char::is_whitespace) {
        if depth == 0 && !quoted && word.trim() == at {
            out.push(std::mem::take(&mut now));
            continue;
        }
        for c in word.chars() {
            match c {
                '"' | '“' | '”' => quoted = !quoted,
                '(' if !quoted => depth += 1,
                ')' if !quoted => depth -= 1,
                _ => {}
            }
        }
        now.push_str(word);
    }
    out.push(now);
    out.into_iter().filter(|part| !part.trim().is_empty()).collect()
}

/// The words of a term without the field it is looked for in: `TITLE:root`, `root[Title/Abstract]`, `all:root`.
fn plain(term: &str) -> String {
    let term = term.split('[').next().unwrap_or("");
    match term.split_once(':') {
        Some((field, rest)) if field.trim().chars().all(|c| c.is_ascii_alphabetic() || c == '_') => rest.to_string(),
        _ => term.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries;
    use crate::model::new_id;

    fn paper(title: &str, doi: &str, abstract_text: &str) -> Paper {
        Paper { title: title.into(), doi: doi.into(), year: Some(2024), abstract_text: abstract_text.into(), ..Default::default() }
    }

    /// `paper` in `store`, with a full text of `words`.
    fn with_text(store: &mut Store, root: &std::path::Path, paper: Paper, words: &str) -> String {
        let path = root.join("main.pdf");
        std::fs::write(&path, format!("%PDF {}", paper.title)).unwrap();
        let id = store.add_paper(paper).unwrap().id;
        let file = store.import_file(&id, &path, "fulltext").unwrap();
        store.save_fulltext_pages(&file.id, &Ok(vec![words.repeat(200)])).unwrap();
        id
    }

    #[test]
    fn a_query_is_read_as_a_database_reads_it() {
        let words = |query: &str| concepts(query).iter().map(|concept| concept.iter().map(|words| words.join(" ")).collect::<Vec<_>>().join("|")).collect::<Vec<_>>();
        assert_eq!(words("root AND (wall OR \"cell wall\") AND rice"), ["root", "wall|cell wall", "rice"]);
        assert_eq!(words("TITLE:root AND (wall[Title/Abstract] OR pectin) NOT review"), ["root", "wall|pectin"]);
        assert_eq!(words("((root) AND (auxin OR IAA))"), ["root", "auxin|iaa"]);
        assert_eq!(words("\"salt AND pepper\""), ["salt pepper"]);
        assert!(words(" ").is_empty());
    }

    #[test]
    fn the_library_is_looked_through_and_its_texts_are_read() {
        let root = std::env::temp_dir().join(format!("wisp-explore-shelf-{}", new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        let (ours, other) = (libraries::create(&root, "根毛", "", "blue").unwrap(), libraries::create(&root, "细胞壁", "", "green").unwrap());
        let draft = libraries::create_draft(&root, "根").unwrap();
        let mut store = Store::open(&ours.dir).unwrap();
        let hairs = with_text(&mut store, &root, Paper { notes: "我的笔记".into(), tags: vec!["重要".into()], ..paper("Root hairs of rice", "10.1000/hairs", "Rice root hairs grow under low phosphate.") }, "Hairs were measured in rice. ");
        store.add_paper(paper("Auxin in roots", "10.1000/auxin", "Auxin moves through roots.")).unwrap();
        let out = store.add_paper(paper("Rice root hair atlas", "10.1000/out", "Root hairs of rice, again.")).unwrap().id;
        crate::screening_record::set_screening(&store.db, &out, "irrelevant", "", "").unwrap();
        let mut theirs = Store::open(&other.dir).unwrap();
        with_text(&mut theirs, &root, paper("Walls of roots", "10.1000/walls", "Cell walls of rice roots."), "Walls were measured. ");
        let shelf = libraries::list(&root);

        // In a library, its own papers are looked through, and a text another library holds is read all the same.
        let here = Shelf::new(&shelf, &ours);
        let (total, found) = here.search("rice AND (\"root hair\" OR rhizoid)", 4);
        assert_eq!((total, found.iter().map(|paper| paper.title.as_str()).collect::<Vec<_>>()), (1, vec!["Root hairs of rice"]));
        // What is the person's own stays in the library.
        assert_eq!((found[0].notes.as_str(), found[0].tags.len(), found[0].id.as_str()), ("", 0, ""));
        assert_eq!(here.search("rice AND \"cell wall\"", 4).0, 0);
        assert!(here.text(&paper("Walls of roots.", "10.1000/WALLS", "")).is_some_and(|pages| pages[0].starts_with("Walls were measured.")));
        assert_eq!(here.find(&found[0]), Some(OnShelf { library: ours.id.clone(), library_name: "根毛".into(), paper: hairs.clone(), text: true }));
        assert_eq!(here.find(&paper("Auxin in roots", "10.1000/auxin", "")).map(|held| held.text), Some(false));
        assert_eq!(here.find(&paper("Nowhere", "10.1000/no", "")), None);
        // The same title years apart is another paper.
        assert_eq!(here.find(&Paper { year: Some(2001), ..paper("Root hairs of rice", "", "") }), None);
        assert_eq!(here.near("root hairs", 4).iter().map(|paper| paper.title.as_str()).collect::<Vec<_>>(), ["Root hairs of rice"]);
        assert_eq!((here.these(std::slice::from_ref(&hairs)).len(), here.some(9).len(), here.is_empty()), (1, 2, false));

        // A conversation of the home page has no papers of its own: the whole shelf is looked through.
        let home = Shelf::new(&shelf, &draft);
        assert_eq!(home.search("rice AND root", 4).0, 2);
        assert!(Shelf::new(&[], &draft).is_empty());
        store.trash_paper(&hairs).unwrap();
        assert_eq!(Shelf::new(&shelf, &ours).text(&found[0]), None);
        // Windows removes no folder with a database still open in it, and a shelf keeps open what it read.
        drop((here, home, store, theirs));
        std::fs::remove_dir_all(root).unwrap();
    }
}
