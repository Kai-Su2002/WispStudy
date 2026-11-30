//! Completing a record that came without its metadata (a PDF with no DOI
//! on its first pages, most of the time): ask Crossref, Europe PMC and
//! arXiv for records by title, say how each one found compares with what is known,
//! and write the fields the person takes into the paper. No HTTP here (the
//! caller hands in `Fetch`), no browser, and nothing is written without a
//! person choosing the record and the fields: the first hit of a title
//! search is not the paper. A paper that has its DOI or PMID is completed
//! the same way from the one record that number names (`by_identifier`).

use crate::lookup::{Identifier, crossref_work, encode, europepmc_hit, merge_lookup};
use crate::model::{PUBLICATION_STATUSES, Paper, PaperFile, label, title_key};
use crate::sources::{Fetch, arxiv_found};
use serde_json::Value;

/// How many records each source is asked for.
pub const PER_SOURCE: usize = 5;

/// A record less like the title than this is left out.
const LEAST_ALIKE: f32 = 0.5;

/// What to look for: the title, and what else is known to tell records apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub title: String,
    /// A name of one of the authors; may be empty.
    pub author: String,
    pub year: Option<i32>,
}

/// A record a source holds that may be the paper.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub paper: Paper,
    /// The sources that hold it; more than one when they name the same DOI.
    pub sources: Vec<&'static str>,
    /// How alike its title and the title asked for are, 0 to 1. For the order only.
    pub similarity: f32,
    /// Where it agrees with what was asked for, and where it does not.
    pub same: Vec<String>,
    pub differs: Vec<String>,
    /// The source gave only some of the authors.
    pub partial_authors: bool,
    /// What it was found by: 题目, DOI or PMID; said in the paper's 来源 once written.
    pub by: &'static str,
}

/// What came of asking one source.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub source: &'static str,
    /// How many records it answered with; 0 with an empty `error` is "nothing found".
    pub found: usize,
    /// Why it could not be asked; empty when it answered.
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub candidates: Vec<Candidate>,
    pub asked: Vec<Asked>,
}

/// A title as it is asked for: one line, without the quotation marks a query would read.
fn plain(title: &str) -> String {
    title.replace(['"', '“', '”'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn crossref_url(query: &Query) -> String {
    let wanted = [plain(&query.title), query.year.map(|y| y.to_string()).unwrap_or_default()].join(" ");
    let author = if query.author.trim().is_empty() { String::new() } else { format!("&query.author={}", encode(query.author.trim())) };
    format!("https://api.crossref.org/works?rows={PER_SOURCE}&select={}&query.bibliographic={}{author}", encode("DOI,title,author,published,published-print,published-online,issued,container-title,volume,issue,page,article-number,abstract,type,URL,publisher"), encode(wanted.trim()))
}

/// `exact` asks for the title as a phrase; without it the words may stand anywhere in the title.
pub fn europepmc_url(query: &Query, exact: bool) -> String {
    let title = plain(&query.title);
    let mut wanted = if exact { format!("TITLE:\"{title}\"") } else { format!("TITLE:({})", title.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")) };
    if !query.author.trim().is_empty() { wanted.push_str(&format!(" AND AUTH:\"{}\"", plain(&query.author))) }
    format!("https://www.ebi.ac.uk/europepmc/webservices/rest/search?format=json&resultType=core&pageSize={PER_SOURCE}&query={}", encode(&wanted))
}

/// arXiv, where a preprint the other two do not list is found.
pub fn arxiv_url(query: &Query) -> String {
    let mut wanted = format!("ti:\"{}\"", plain(&query.title));
    if !query.author.trim().is_empty() { wanted.push_str(&format!(" AND au:\"{}\"", plain(&query.author))) }
    format!("https://export.arxiv.org/api/query?max_results={PER_SOURCE}&search_query={}", encode(&wanted))
}

/// The words of a title, for comparing two of them.
fn words(title: &str) -> Vec<String> {
    title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// How alike two titles are: 1 when they differ in punctuation and case
/// only, else the share of their words that stand in the same order in
/// both, so that "Is attention all you need?" is not "Attention is all
/// you need".
pub fn similarity(a: &str, b: &str) -> f32 {
    if !title_key(a).is_empty() && title_key(a) == title_key(b) { return 1. }
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() { return 0. }
    // The longest run of words, gaps allowed, that both have in this order.
    let mut row = vec![0usize; b.len() + 1];
    for word in &a {
        let mut diagonal = 0;
        for (at, other) in b.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if word == other { diagonal + 1 } else { above.max(row[at]) };
            diagonal = above;
        }
    }
    // Never quite 1: only the same title is the same title.
    (2. * row[b.len()] as f32 / (a.len() + b.len()) as f32).min(0.99)
}

fn candidate(mut paper: Paper, source: &'static str, query: &Query) -> Candidate {
    paper.normalize();
    paper.source = source.into();
    let similarity = similarity(&query.title, &paper.title);
    let (mut same, mut differs) = (vec![], vec![]);
    if similarity >= 1. { same.push("题目一致".to_string()) } else { differs.push(format!("题目有 {}% 的词相同", (similarity * 100.).round() as u32)) }
    if let Some(wanted) = query.year {
        match paper.year {
            Some(year) if year == wanted => same.push(format!("年份 {year}")),
            Some(year) => differs.push(format!("年份是 {year}，不是 {wanted}")),
            None => {}
        }
    }
    let wanted: Vec<String> = words(&query.author).into_iter().filter(|word| word.chars().count() >= 2).collect();
    if !wanted.is_empty() && !paper.authors.is_empty() {
        let authors = paper.authors.to_lowercase();
        // A Chinese name is written whole (付永硕) where a record parts it (付, 永硕): each name read without the gap too.
        let whole: String = authors.split(';').map(|name| name.replace([',', ' '], "")).collect::<Vec<_>>().join(";");
        if wanted.iter().any(|word| authors.contains(word) || whole.contains(word)) { same.push(format!("作者里有 {}", query.author.trim())) } else { differs.push(format!("作者里没有 {}", query.author.trim())) }
    }
    let lower = paper.authors.to_lowercase();
    let partial_authors = lower.contains("et al") || lower.trim_end().ends_with("...") || lower.trim_end().ends_with('…');
    Candidate { paper, sources: vec![source], similarity, same, differs, partial_authors, by: "题目" }
}

/// Ask the sources about a title. One that fails or finds nothing takes
/// nothing from what the other found: each is reported on its own. Records
/// of the same DOI are one candidate; a preprint and the article it became
/// have two DOIs and stay two.
pub fn find(query: &Query, fetch: Fetch) -> Found {
    let json = |url: &str| -> Result<Value, String> { serde_json::from_str(&fetch(url)?).map_err(|e| format!("无法解析返回内容：{e}")) };
    let crossref = || -> Result<Vec<Paper>, String> { Ok(json(&crossref_url(query))?["message"]["items"].as_array().into_iter().flatten().filter_map(crossref_work).collect()) };
    let europepmc = || -> Result<Vec<Paper>, String> {
        let hits = |exact: bool| -> Result<Vec<Paper>, String> { Ok(json(&europepmc_url(query, exact))?["resultList"]["result"].as_array().into_iter().flatten().filter_map(europepmc_hit).collect()) };
        // A title typed a little differently from the record is no phrase of it.
        match hits(true)? {
            exact if !exact.is_empty() => Ok(exact),
            _ => hits(false),
        }
    };
    let mut found = Found::default();
    let arxiv = || -> Result<Vec<Paper>, String> { Ok(arxiv_found(&fetch(&arxiv_url(query))?).papers) };
    for (source, answer) in [("Crossref", crossref()), ("Europe PMC", europepmc()), ("arXiv", arxiv())] {
        match answer {
            Ok(papers) => {
                found.asked.push(Asked { source, found: papers.len(), error: String::new() });
                for paper in papers.into_iter().take(PER_SOURCE) {
                    let new = candidate(paper, source, query);
                    match found.candidates.iter_mut().find(|held| !new.paper.doi.is_empty() && held.paper.doi == new.paper.doi) {
                        Some(held) => {
                            held.paper = merge_lookup(held.paper.clone(), new.paper);
                            held.sources.push(source);
                        }
                        None => found.candidates.push(new),
                    }
                }
            }
            Err(error) => found.asked.push(Asked { source, found: 0, error }),
        }
    }
    found.candidates.retain(|candidate| candidate.similarity >= LEAST_ALIKE);
    found.candidates.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    found
}

/// What a paper is looked for by, as the record holds it: its title, its first author's family name and its year.
pub fn query(paper: &Paper) -> Query {
    Query { title: paper.title.clone(), author: crate::model::author_names(&paper.authors).into_iter().next().map(|(family, _)| family).unwrap_or_default(), year: paper.year }
}

/// The number a paper is looked up by: its DOI, else its PMID.
pub fn identifier(paper: &Paper) -> Option<Identifier> {
    if !paper.doi.is_empty() { return Some(Identifier::Doi(paper.doi.clone())) }
    (!paper.pmid.is_empty()).then(|| Identifier::Pmid(paper.pmid.clone()))
}

/// 按 DOI / PMID 补全: the record the paper's own number names, compared
/// with the paper as a title search's record is. A DOI read off a PDF's
/// first page may be that of a paper it cites: a record whose title is not
/// the paper's is no more taken without the person than a title search's.
/// `placeholder`: the paper's title is only the name of its file, so not compared.
pub fn by_identifier(paper: &Paper, placeholder: bool, fetch: Fetch) -> Result<Candidate, String> {
    let Some(id) = identifier(paper) else { return Err("这篇文献没有 DOI 或 PMID，无从按编号查起。".into()) };
    let record = crate::lookup::find(&id, fetch)?;
    let (by, sources): (&'static str, Vec<&'static str>) = match id {
        Identifier::Doi(_) => ("DOI", vec!["Crossref", "Europe PMC"]),
        Identifier::Pmid(_) => ("PMID", vec!["Europe PMC"]),
    };
    let mut found = candidate(record, sources[0], &query(paper));
    (found.sources, found.by) = (sources, by);
    // The first note is the title's.
    if placeholder || paper.title.trim().is_empty() {
        found.similarity = 1.;
        found.same.retain(|note| !note.starts_with("题目"));
        found.differs.retain(|note| !note.starts_with("题目"));
    }
    found.same.insert(0, format!("{by} 一致"));
    Ok(found)
}

// ---- the fields of a record

/// The fields a candidate can give: (key, name shown).
pub const FIELDS: [(&str, &str); 11] = [("title", "题目"), ("authors", "作者"), ("year", "年份"), ("journal", "期刊"), ("volume", "卷"), ("issue", "期"), ("pages", "起止页码"), ("status", "发表状态"), ("doi", "DOI"), ("pmid", "PMID"), ("abstract", "摘要")];

/// A field of a paper as text; empty when the paper does not say.
pub fn value(paper: &Paper, key: &str) -> String {
    match key {
        "title" => paper.title.clone(),
        "authors" => paper.authors.clone(),
        "year" => paper.year.map(|y| y.to_string()).unwrap_or_default(),
        "journal" => paper.journal.clone(),
        "volume" => paper.volume.clone(),
        "issue" => paper.issue.clone(),
        "pages" => paper.pages.clone(),
        "status" if paper.publication_status != "unknown" => paper.publication_status.clone(),
        "doi" => paper.doi.clone(),
        "pmid" => paper.pmid.clone(),
        "abstract" => paper.abstract_text.clone(),
        _ => String::new(),
    }
}

/// The same for showing: a status by its label.
pub fn shown(paper: &Paper, key: &str) -> String {
    let value = value(paper, key);
    if key == "status" { label(&PUBLICATION_STATUSES, &value).to_string() } else { value }
}

/// The paper's title is still the name of its file, as an import without a DOI leaves it.
pub fn placeholder_title(paper: &Paper, files: &[PaperFile]) -> bool {
    let stem = |name: &str| name.rsplit_once('.').map_or(name, |(stem, _)| stem).trim().to_string();
    files.iter().any(|file| file.paper_id == paper.id && (file.title.trim() == paper.title.trim() || stem(&file.title) == paper.title.trim()))
}

/// From here on a record's title counts as the title asked for, give or
/// take a subtitle or a misread letter. Under it no field is taken unless
/// the person picks it: a title that is only alike is another paper more
/// often than not.
pub const ALIKE_ENOUGH: f32 = 0.9;

/// Of the records found for a paper, the one sure enough to be ticked before the person looks (批量补全): its
/// title is the one asked for give or take (`ALIKE_ENOUGH`), the year or an author agrees too, nothing it
/// says differs, it has all its authors, and no record of another DOI is as sure: a preprint and the article it
/// became, posted and published in one year, are two records alike in all of that, and which one the paper is
/// the person says. None leaves the choice to the person, which is never wrong.
pub fn sure(candidates: &[Candidate]) -> Option<usize> {
    let at = candidates.iter().position(alike)?;
    let first = &candidates[at].paper.doi;
    if candidates.iter().any(|other| alike(other) && other.paper.doi != *first) { return None }
    Some(at)
}

/// A record that would be sure but for the others (`sure`): when two of other DOIs are, which one the paper is the person says.
pub fn alike(candidate: &Candidate) -> bool {
    candidate.similarity >= ALIKE_ENOUGH && candidate.differs.is_empty() && !candidate.partial_authors && candidate.same.iter().any(|note| !note.starts_with("题目"))
}

/// The fields in which the candidate says something the paper does not.
pub fn offered(paper: &Paper, candidate: &Paper) -> Vec<&'static str> {
    FIELDS.iter().map(|(key, _)| *key).filter(|key| !value(candidate, key).is_empty() && value(candidate, key) != value(paper, key)).collect()
}

/// Of those, the ones taken unless the person says otherwise: what the
/// paper leaves blank, and a title that is only a file name. A value the
/// paper has is replaced only when the person picks the field.
pub fn suggested(paper: &Paper, candidate: &Paper, placeholder: bool) -> Vec<&'static str> {
    offered(paper, candidate).into_iter().filter(|key| value(paper, key).is_empty() || (*key == "title" && placeholder)).collect()
}

/// Write the picked fields of a candidate into the paper, and say where they are from.
pub fn apply(paper: &mut Paper, candidate: &Candidate, keys: &[&str]) {
    let from = &candidate.paper;
    for key in keys {
        if !value(from, key).is_empty() { copy(paper, from, key) }
    }
    if keys.is_empty() { return }
    // "按题目从", "按 DOI 从": a Latin word stands apart from the Chinese ones.
    let by = if candidate.by.is_ascii() { format!(" {} ", candidate.by) } else { candidate.by.to_string() };
    let note = format!("按{by}从 {} 补全", candidate.sources.join("、"));
    let before = paper.source.split('；').next().unwrap_or("").trim().to_string();
    paper.source = if before.is_empty() { note } else { format!("{before}；{note}") };
}

/// One field of `from` put into the paper as it is there, an empty one too.
fn copy(paper: &mut Paper, from: &Paper, key: &str) {
    match key {
        "title" => paper.title = from.title.clone(),
        "authors" => paper.authors = from.authors.clone(),
        "year" => paper.year = from.year,
        "journal" => paper.journal = from.journal.clone(),
        "volume" => paper.volume = from.volume.clone(),
        "issue" => paper.issue = from.issue.clone(),
        "pages" => paper.pages = from.pages.clone(),
        "status" => paper.publication_status = from.publication_status.clone(),
        "doi" => paper.doi = from.doi.clone(),
        "pmid" => paper.pmid = from.pmid.clone(),
        "abstract" => paper.abstract_text = from.abstract_text.clone(),
        _ => {}
    }
}

/// Take back what `apply` wrote into a paper that was `before` and became `after`: each field of `keys`
/// that still holds what was written gets back what it held, and so does 来源. A field changed since
/// keeps the change: it is the person's.
pub fn undo(paper: &mut Paper, before: &Paper, after: &Paper, keys: &[&str]) {
    for key in keys {
        if value(paper, key) == value(after, key) { copy(paper, before, key) }
    }
    if paper.source == after.source { paper.source = before.source.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CROSSREF: &str = r#"{"message":{"items":[
        {"DOI":"10.1104/pp.18.01482","title":["A Single-Cell RNA Sequencing Profiles the Developmental Landscape of Arabidopsis Root"],"author":[{"family":"Zhang","given":"Tian-Qi"},{"family":"Wang","given":"Jia-Wei"}],"published-print":{"date-parts":[[2019,5]]},"container-title":["Molecular Plant"],"type":"journal-article","URL":"https://doi.org/10.1104/pp.18.01482"},
        {"DOI":"10.1101/448514","title":["A single cell RNA sequencing profiles the developmental landscape of Arabidopsis root"],"author":[{"family":"Zhang","given":"Tian-Qi"}],"posted":{"date-parts":[[2018,10]]},"type":"posted-content","publisher":"bioRxiv"},
        {"DOI":"10.1/other","title":["Leaf development in maize"],"type":"journal-article"}]}}"#;
    const EUROPEPMC: &str = r#"{"resultList":{"result":[
        {"title":"A Single-Cell RNA Sequencing Profiles the Developmental Landscape of Arabidopsis Root.","authorString":"Zhang TQ, Xu ZG, et al.","pubYear":"2019","doi":"10.1104/PP.18.01482","pmid":"31004836","journalTitle":"Mol Plant","abstractText":"Cells of the root.","source":"MED"}]}}"#;

    const ARXIV: &str = "<feed><entry><id>http://arxiv.org/abs/1810.00001v2</id><published>2018-10-01T00:00:00Z</published><title>A single cell RNA sequencing profiles the developmental\n landscape of Arabidopsis root</title><summary>Cells.</summary><author><name>Tian-Qi Zhang</name></author></entry></feed>";

    fn query() -> Query {
        Query { title: "A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root".into(), author: "Wang".into(), year: Some(2019) }
    }

    #[test]
    fn what_is_asked() {
        let crossref = crossref_url(&query());
        assert!(crossref.contains("rows=5") && crossref.contains("query.bibliographic=A%20single-cell%20RNA") && crossref.ends_with("Arabidopsis%20root%202019&query.author=Wang"));
        // Where in its journal the paper is comes with the record: a reference list wants it.
        assert!(crossref.contains(&encode("container-title,volume,issue,page,article-number,")));
        let quoted = Query { title: " The “root”  cap\n\"atlas\" ".into(), ..Default::default() };
        assert!(europepmc_url(&quoted, true).ends_with(&format!("query={}", encode("TITLE:\"The root cap atlas\""))));
        assert!(europepmc_url(&query(), false).ends_with(&encode("TITLE:(A single cell RNA sequencing profiles the developmental landscape of Arabidopsis root) AND AUTH:\"Wang\"")));
        assert!(!crossref_url(&quoted).contains("query.author"));
        assert!(arxiv_url(&quoted).ends_with(&format!("max_results=5&search_query={}", encode("ti:\"The root cap atlas\""))) && arxiv_url(&query()).ends_with(&encode(" AND au:\"Wang\"")));
    }

    #[test]
    fn titles_compared() {
        assert_eq!(similarity("Single-cell atlas: the Root", "single cell atlas the root."), 1.);
        assert_eq!(similarity("root cap atlas", "leaf vein map"), 0.);
        assert_eq!(similarity("", ""), 0.);
        // The same words in another order are another title.
        assert_eq!(similarity("Attention is all you need", "Is attention all you need?"), 0.8);
        let close = similarity("A single-cell atlas of the root", "A single-cell atlas of the leaf");
        assert!(close > 0.8 && close < 1., "{close}");
    }

    #[test]
    fn candidates_from_two_sources() {
        let fetch = |url: &str| -> Result<String, String> { Ok(if url.contains("crossref") { CROSSREF } else if url.contains("arxiv") { ARXIV } else { EUROPEPMC }.into()) };
        let found = find(&query(), &fetch);
        assert_eq!(found.asked, [Asked { source: "Crossref", found: 3, error: String::new() }, Asked { source: "Europe PMC", found: 1, error: String::new() }, Asked { source: "arXiv", found: 1, error: String::new() }]);
        // The same DOI from both is one record with what each knows; the preprints stay their own; the unlike one is left out.
        assert_eq!(found.candidates.len(), 3);
        assert_eq!((found.candidates[2].sources.as_slice(), found.candidates[2].paper.doi.as_str(), found.candidates[2].similarity), (["arXiv"].as_slice(), "10.48550/arxiv.1810.00001", 1.));
        let (article, preprint) = (&found.candidates[0], &found.candidates[1]);
        assert_eq!((article.sources.as_slice(), article.paper.pmid.as_str(), article.paper.abstract_text.as_str(), article.paper.authors.as_str()), (["Crossref", "Europe PMC"].as_slice(), "31004836", "Cells of the root.", "Zhang, Tian-Qi; Wang, Jia-Wei"));
        assert_eq!((article.same.as_slice(), article.differs.is_empty(), article.partial_authors), (["题目一致".to_string(), "年份 2019".into(), "作者里有 Wang".into()].as_slice(), true, false));
        assert_eq!((preprint.paper.publication_status.as_str(), preprint.paper.journal.as_str(), preprint.sources.as_slice()), ("preprint", "bioRxiv", ["Crossref"].as_slice()));
        assert_eq!(preprint.differs, ["年份是 2018，不是 2019", "作者里没有 Wang"]);

        // One source down: said for that source, and the other's records stand.
        let half = |url: &str| -> Result<String, String> { if url.contains("crossref") { Err("连接超时".into()) } else if url.contains("arxiv") { Ok("<feed></feed>".into()) } else { Ok(EUROPEPMC.into()) } };
        let found = find(&query(), &half);
        assert_eq!((found.asked[0].error.as_str(), found.asked[1].found, found.candidates.len()), ("连接超时", 1, 1));
        assert!(found.candidates[0].partial_authors);
        // Nothing as a phrase: Europe PMC is asked again by the words. Nothing found is not a failure.
        let asked = std::cell::RefCell::new(vec![]);
        let none = |url: &str| -> Result<String, String> {
            asked.borrow_mut().push(url.to_string());
            Ok(if url.contains("crossref") { r#"{"message":{"items":[]}}"#.into() } else if url.contains("arxiv") { "<feed></feed>".into() } else { r#"{"resultList":{"result":[]}}"#.into() })
        };
        let found = find(&query(), &none);
        assert!(found.candidates.is_empty() && found.asked.iter().all(|asked| asked.found == 0 && asked.error.is_empty()));
        assert_eq!((asked.borrow().len(), asked.borrow()[2].contains("TITLE%3A%28")), (4, true));
    }

    #[test]
    fn sure_without_looking() {
        let fetch = |url: &str| -> Result<String, String> { Ok(if url.contains("crossref") { CROSSREF } else if url.contains("arxiv") { ARXIV } else { EUROPEPMC }.into()) };
        let found = find(&query(), &fetch);
        // The article agrees in title, year and author; the preprints differ in the year: it is the one.
        assert_eq!(sure(&found.candidates), Some(0));
        // A preprint posted the year the article came out is as sure as the article: the person says which.
        let mut twins = found.candidates.clone();
        (twins[1].same, twins[1].differs) = (vec!["题目一致".into(), "年份 2019".into()], vec![]);
        assert_eq!((sure(&twins), alike(&twins[0]), alike(&twins[1]), alike(&twins[2])), (None, true, true, false));
        // The same record from two sources is not a rival.
        twins[1].paper.doi = twins[0].paper.doi.clone();
        assert_eq!(sure(&twins), Some(0));
        // Nothing but the title known, a part of the authors, or a title only alike: not sure.
        let bare = find(&Query { title: query().title, ..Default::default() }, &fetch);
        assert_eq!(sure(&bare.candidates), None);
        let mut partial = found.candidates.clone();
        partial[0].partial_authors = true;
        assert_eq!(sure(&partial), None);
        let mut alike = found.candidates.clone();
        alike[0].similarity = 0.85;
        assert_eq!(sure(&alike), None);
        assert_eq!(sure(&[]), None);
        // The record a paper's own DOI names is sure by its DOI when the title agrees.
        let paper = Paper { title: query().title, authors: "Wang, Jia-Wei".into(), year: Some(2019), doi: "10.1104/pp.18.01482".into(), ..Default::default() };
        let work = r#"{"message":{"DOI":"10.1104/pp.18.01482","title":["A Single-Cell RNA Sequencing Profiles the Developmental Landscape of Arabidopsis Root"],"author":[{"family":"Wang","given":"Jia-Wei"}],"published-print":{"date-parts":[[2019,5]]},"type":"journal-article"}}"#;
        let by_doi = by_identifier(&paper, false, &|url: &str| Ok(if url.contains("crossref") { work.to_string() } else { r#"{"resultList":{"result":[]}}"#.to_string() })).unwrap();
        assert_eq!(sure(&[by_doi]), Some(0));
    }

    #[test]
    fn chinese_names_whole_and_parted() {
        // Google Scholar writes 付永硕 where Crossref parts the name as 付, 永硕.
        let record = Paper { title: "全球变化背景下的植物物候模型研究进展与展望".into(), authors: "付, 永硕; 张, 雅茹".into(), year: Some(2020), ..Default::default() };
        let paper = Paper { title: record.title.clone(), authors: "付永硕; 张雅茹; 耿晓君".into(), year: Some(2020), ..Default::default() };
        // The test's own `query` stands in this module's way.
        let asked = super::query(&paper);
        assert_eq!((asked.author.as_str(), asked.year), ("付永硕", Some(2020)));
        let found = candidate(record, "Crossref", &asked);
        assert_eq!((found.same.as_slice(), found.differs.is_empty()), (["题目一致".to_string(), "年份 2020".into(), "作者里有 付永硕".into()].as_slice(), true));
        // Another name is still another name.
        let other = candidate(Paper { authors: "黄, 健".into(), ..found.paper.clone() }, "Crossref", &asked);
        assert_eq!(other.differs, ["作者里没有 付永硕"]);
    }

    #[test]
    fn fields_taken() {
        let fetch = |url: &str| -> Result<String, String> { Ok(if url.contains("crossref") { CROSSREF } else if url.contains("arxiv") { ARXIV } else { EUROPEPMC }.into()) };
        let found = find(&query(), &fetch);
        let candidate = &found.candidates[0];
        let mut paper = Paper { id: "P-1".into(), title: "zhang2019".into(), year: Some(2018), source: "PDF 导入".into(), publication_status: "unknown".into(), ..Default::default() };
        let files = [PaperFile { paper_id: "P-1".into(), title: "zhang2019.pdf".into(), ..Default::default() }];
        assert!(placeholder_title(&paper, &files) && !placeholder_title(&Paper { title: "A real title".into(), ..paper.clone() }, &files));
        assert_eq!(offered(&paper, &candidate.paper), ["title", "authors", "year", "journal", "status", "doi", "pmid", "abstract"]);
        // The year the paper has is not replaced unasked; a title that is one, neither.
        assert_eq!(suggested(&paper, &candidate.paper, true), ["title", "authors", "journal", "status", "doi", "pmid", "abstract"]);
        assert_eq!(suggested(&paper, &candidate.paper, false), ["authors", "journal", "status", "doi", "pmid", "abstract"]);
        apply(&mut paper, candidate, &["title", "authors", "doi"]);
        assert_eq!((paper.title.as_str(), paper.authors.as_str(), paper.doi.as_str(), paper.year, paper.journal.as_str()), (candidate.paper.title.as_str(), "Zhang, Tian-Qi; Wang, Jia-Wei", "10.1104/pp.18.01482", Some(2018), ""));
        assert_eq!(paper.source, "PDF 导入；按题目从 Crossref、Europe PMC 补全");
        // Where in the journal the paper is, is offered like any field, and taken unasked only where the paper says nothing.
        let placed = Candidate { paper: Paper { volume: "12".into(), issue: "5".into(), pages: "648-660".into(), ..candidate.paper.clone() }, ..candidate.clone() };
        let mut held = Paper { volume: "11".into(), ..placed.paper.clone() };
        (held.issue, held.pages) = (String::new(), String::new());
        assert_eq!((offered(&held, &placed.paper), suggested(&held, &placed.paper, false)), (vec!["volume", "issue", "pages"], vec!["issue", "pages"]));
        apply(&mut held, &placed, &["issue", "pages"]);
        assert_eq!((held.volume.as_str(), held.issue.as_str(), held.pages.as_str()), ("11", "5", "648-660"));
        // Taken back: what still holds what was written gets its old value, a field changed since stays as the person left it.
        let before = Paper { abstract_text: String::new(), ..held.clone() };
        let mut after = before.clone();
        apply(&mut after, &placed, &["abstract", "doi"]);
        let mut now = Paper { doi: "10.1/typed".into(), tags: vec!["kept".into()], ..after.clone() };
        undo(&mut now, &before, &after, &["abstract", "doi"]);
        assert_eq!((now.abstract_text.as_str(), now.doi.as_str(), now.source.as_str(), now.tags.as_slice()), ("", "10.1/typed", before.source.as_str(), ["kept".to_string()].as_slice()));
        let mut year = Paper { year: Some(2018), ..paper.clone() };
        let was = year.clone();
        apply(&mut year, &found.candidates[1], &["year"]);
        let written = year.clone();
        undo(&mut year, &was, &written, &["year"]);
        assert_eq!(year, was);
        // Completed again, the note is said once.
        apply(&mut paper, &found.candidates[1], &["year"]);
        assert_eq!((paper.year, paper.source.as_str()), (Some(2018), "PDF 导入；按题目从 Crossref 补全"));
        assert_eq!((shown(&paper, "status"), shown(&candidate.paper, "status")), (String::new(), "正式发表".to_string()));
    }

    #[test]
    fn by_its_number() {
        let work = r#"{"message":{"DOI":"10.1104/pp.18.01482","title":["A Single-Cell RNA Sequencing Profiles the Developmental Landscape of Arabidopsis Root"],"author":[{"family":"Zhang","given":"Tian-Qi"}],"published-print":{"date-parts":[[2019,5]]},"container-title":["Plant Physiology"],"type":"journal-article"}}"#;
        let fetch = |url: &str| -> Result<String, String> { Ok(if url.contains("crossref") { work } else { EUROPEPMC }.into()) };
        // A paper with its DOI and title but no journal: the journal, PMID and abstract are offered, ticked as blanks.
        let paper = Paper { id: "P-1".into(), title: "A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root".into(), authors: "Zhang TQ".into(), year: Some(2019), doi: "10.1104/pp.18.01482".into(), source: "PubMed 导入".into(), publication_status: "unknown".into(), ..Default::default() };
        let found = by_identifier(&paper, false, &fetch).unwrap();
        assert_eq!((found.similarity, found.by, found.sources.as_slice()), (1., "DOI", ["Crossref", "Europe PMC"].as_slice()));
        assert_eq!(found.same, ["DOI 一致", "题目一致", "年份 2019", "作者里有 Zhang"]);
        assert_eq!(suggested(&paper, &found.paper, false), ["journal", "status", "pmid", "abstract"]);
        let mut written = paper.clone();
        apply(&mut written, &found, &["journal", "pmid"]);
        assert_eq!((written.journal.as_str(), written.pmid.as_str(), written.source.as_str()), ("Plant Physiology", "31004836", "PubMed 导入；按 DOI 从 Crossref、Europe PMC 补全"));
        // A PMID alone asks Europe PMC.
        let by_pmid = by_identifier(&Paper { doi: String::new(), pmid: "31004836".into(), ..paper.clone() }, false, &fetch).unwrap();
        assert_eq!((by_pmid.by, by_pmid.sources.as_slice(), by_pmid.paper.journal.as_str()), ("PMID", ["Europe PMC"].as_slice(), "Mol Plant"));
        // The DOI names another paper: said, and nothing is ticked unasked.
        let other = by_identifier(&Paper { title: "Leaf development in maize".into(), ..paper.clone() }, false, &fetch).unwrap();
        assert!(other.similarity < ALIKE_ENOUGH && other.differs[0].starts_with("题目有"));
        // A title that is the file's name is not compared.
        let named = by_identifier(&Paper { title: "zhang2019".into(), ..paper.clone() }, true, &fetch).unwrap();
        assert_eq!((named.similarity, named.differs.is_empty()), (1., true));
        assert!(by_identifier(&Paper { doi: String::new(), ..paper }, false, &fetch).is_err());
    }
}
