//! Retractions: what was published about a paper after it, as Crossref tells it (`updated-by`: the publisher's own
//! notices and those Retraction Watch keeps). A paper is asked about by its DOI alone, many to a request, and what came
//! is kept beside the record (`paper_notices`) with the DOI it was asked by, so it says nothing of a paper whose DOI
//! was changed since. `Paper::notice` is worked out from it whenever papers are read, as `Paper::fulltext` is.
//!
//! Three things are told apart (`STANDINGS`): retracted (a withdrawal and a removal are the same to whoever cites it),
//! an expression of concern, a correction. Only the first two are said where papers are listed: corrections are many,
//! and one seldom changes what the paper may be cited for.
//!
//! Who asks: the person (the list's menu, the tool `check_retractions`), and `sync_searches` for a library that
//! updates on its own, each paper anew every `DAYS`. Nothing else sends a library's DOIs anywhere.

use crate::lookup;
use crate::model::{Paper, normalize_doi, valid_doi};
use crate::sources::Fetch;
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use regex::Regex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

pub(crate) const SCHEMA: &str = r#"
-- What was published about a paper after it (`retraction`), as it was last asked under `doi`. `asked_at` is empty
-- when it came with the paper's record and the paper itself was not asked about yet.
CREATE TABLE IF NOT EXISTS paper_notices (
    paper_id TEXT PRIMARY KEY NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    doi TEXT NOT NULL,
    notices_json TEXT NOT NULL DEFAULT '[]',
    asked_at TEXT NOT NULL DEFAULT ''
);
"#;

/// What `Paper::notice` holds, from the gravest, with what each is called.
pub const STANDINGS: [(&str, &str); 3] = [("retracted", "已撤稿"), ("concern", "关注声明"), ("corrected", "有更正")];

/// The DOIs of one request. Crossref takes many more, but the address it is asked at is to stay a few thousand characters.
const TOGETHER: usize = 40;
/// How long what was asked stands before a library that updates on its own asks again.
const DAYS: i64 = 30;
/// The papers such a library asks about in one look: a large one is through after several, and its searches are not held up.
const ONE_LOOK: usize = 10 * TOGETHER;
const HOUR_MS: i64 = 3_600_000;

/// One notice about a paper.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    /// Crossref's own word: `retraction`, `expression_of_concern`, `erratum`, …
    pub kind: String,
    /// The day it was published, as far as that is known (`2010-02-06`, `2010`).
    pub date: String,
    pub doi: String,
}

impl Notice {
    /// What it makes of the paper, a key of `STANDINGS`; empty for what says nothing against it (a new edition, a comment).
    pub fn standing(&self) -> &'static str {
        match self.kind.as_str() {
            "retraction" | "withdrawal" | "removal" => "retracted",
            "expression_of_concern" | "partial_retraction" => "concern",
            "correction" | "corrected" | "corrigendum" | "erratum" => "corrected",
            _ => "",
        }
    }

    /// What it is called, a key of the interface's catalog.
    pub fn label(&self) -> &'static str {
        match self.kind.as_str() {
            "retraction" => "撤稿声明",
            "withdrawal" => "撤回声明",
            "removal" => "移除声明",
            "expression_of_concern" => "关注声明",
            "partial_retraction" => "部分撤稿",
            "reinstatement" => "恢复声明",
            _ => "更正",
        }
    }
}

/// The gravest thing said of a paper. A retraction taken back (`reinstatement`) after the last one no longer counts.
pub fn standing(notices: &[Notice]) -> &'static str {
    let last = |is: &dyn Fn(&Notice) -> bool| notices.iter().filter(|n| is(n)).map(|n| n.date.as_str()).max();
    let (retracted, restored) = (last(&|n| n.standing() == "retracted"), last(&|n| n.kind == "reinstatement"));
    if retracted.is_some() && restored < retracted { return "retracted" }
    ["concern", "corrected"].into_iter().find(|key| notices.iter().any(|n| n.standing() == *key)).unwrap_or("")
}

/// Whether a standing is one a list of papers says: what changes whether the paper may be relied on.
pub fn grave(standing: &str) -> bool {
    matches!(standing, "retracted" | "concern")
}

/// What publishers write before the title of a paper that was retracted.
static MARKED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:[\[(]\s*(?:retracted|withdrawn)(?:\s+\w+)?\s*[\])]\s*[:：]?|(?:retracted|withdrawn|removed)(?:\s+(?:article|chapter|paper))?\s*[:：])\s*").unwrap());

/// A title without the mark of a retraction before it: what a reference list written earlier says.
pub fn bare_title(title: &str) -> &str {
    &title[MARKED.find(title).map_or(0, |mark| mark.end())..]
}

/// Whether the title itself says that the paper was retracted.
pub fn marked(title: &str) -> bool {
    MARKED.is_match(title)
}

/// The notices in a Crossref record, the gravest first and of those the latest. One is told of several times: by the
/// publisher and by Retraction Watch, and as an erratum as well as the retraction it is. It is kept as the gravest.
pub fn read(work: &Value) -> Vec<Notice> {
    let mut notices: Vec<Notice> = vec![];
    for update in work["updated-by"].as_array().into_iter().flatten() {
        let kind = update["type"].as_str().unwrap_or_default().trim().to_lowercase().replace([' ', '-'], "_");
        let date = update["updated"]["date-parts"][0].as_array().into_iter().flatten().filter_map(Value::as_i64).enumerate().map(|(n, part)| if n == 0 { format!("{part:04}") } else { format!("{part:02}") }).collect::<Vec<_>>().join("-");
        let notice = Notice { kind, date, doi: normalize_doi(update["DOI"].as_str().unwrap_or_default()) };
        if notice.standing().is_empty() && notice.kind != "reinstatement" { continue }
        notices.push(notice);
    }
    let weight = |n: &Notice| STANDINGS.iter().position(|(key, _)| *key == n.standing()).unwrap_or(STANDINGS.len());
    notices.sort_by(|a, b| weight(a).cmp(&weight(b)).then_with(|| b.date.cmp(&a.date)));
    let mut told = HashSet::new();
    notices.retain(|n| told.insert(if n.doi.is_empty() { n.kind.clone() } else { n.doi.clone() }));
    notices
}

/// What a Crossref record says of its work, its title counted.
pub fn of_work(work: &Value) -> &'static str {
    let said = standing(&read(work));
    if said.is_empty() && marked(work["title"][0].as_str().unwrap_or_default()) { "retracted" } else { said }
}

/// Whether Crossref can be asked about a DOI with others: one it does not take for a DOI fails the whole request, and
/// a comma is where the next begins.
fn joins_others(doi: &str) -> bool {
    !doi.is_empty() && valid_doi(doi) && !doi.contains(',')
}

pub fn url(dois: &[&str]) -> String {
    format!("https://api.crossref.org/works?rows={}&select=DOI,title,updated-by&filter={}", dois.len(), dois.iter().map(|doi| format!("doi:{}", lookup::encode(doi))).collect::<Vec<_>>().join(","))
}

/// What one request about papers came to.
#[derive(Debug, Default)]
pub struct Asked {
    /// Each paper Crossref knows: its id, the DOI asked by, the notices.
    pub known: Vec<(String, String, Vec<Notice>)>,
    /// Those it does not: a preprint server's DOI or a data set's is registered elsewhere.
    pub unknown: Vec<(String, String)>,
    /// Why the rest was not asked.
    pub stopped: Option<String>,
}

/// Ask about papers by their DOIs (`(id, doi)`), handing `each` what every request came to. The first that fails ends
/// it; what came before stands.
pub fn ask(papers: &[(String, String)], fetch: Fetch, each: &mut dyn FnMut(&Asked) -> Result<()>) -> Result<()> {
    let (together, mut singles): (Vec<_>, Vec<_>) = papers.iter().cloned().partition(|(_, doi)| joins_others(doi));
    let get = |url: &str| fetch(url).and_then(|body| serde_json::from_str::<Value>(&body).map_err(|err| format!("无法解析 Crossref 的返回内容：{err}")));
    for chunk in together.chunks(TOGETHER) {
        let mut asked = Asked::default();
        match get(&url(&chunk.iter().map(|(_, doi)| doi.as_str()).collect::<Vec<_>>())) {
            Ok(body) => {
                let found: HashMap<String, &Value> = body["message"]["items"].as_array().into_iter().flatten().map(|work| (normalize_doi(work["DOI"].as_str().unwrap_or_default()), work)).collect();
                for (id, doi) in chunk {
                    match found.get(&normalize_doi(doi)) {
                        Some(work) => asked.known.push((id.clone(), doi.clone(), read(work))),
                        None => asked.unknown.push((id.clone(), doi.clone())),
                    }
                }
            }
            // One of them is no DOI to Crossref after all: each is asked about by itself.
            Err(error) if error.contains("HTTP 400") => {
                singles.extend(chunk.iter().cloned());
                continue;
            }
            Err(error) => asked.stopped = Some(error),
        }
        each(&asked)?;
        if asked.stopped.is_some() { return Ok(()) }
    }
    for (id, doi) in singles {
        let mut asked = Asked::default();
        match get(&lookup::crossref_url(&doi)) {
            Ok(body) => asked.known.push((id, doi, read(&body["message"]))),
            Err(error) if error.contains("HTTP 404") || error.contains("HTTP 400") => asked.unknown.push((id, doi)),
            Err(error) => asked.stopped = Some(error),
        }
        each(&asked)?;
        if asked.stopped.is_some() { return Ok(()) }
    }
    Ok(())
}

/// What a check of a library's papers came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub known: usize,
    pub unknown: usize,
    /// Papers without a DOI: nothing to ask by.
    pub no_doi: usize,
    pub stopped: Option<String>,
    /// The papers retracted or under an expression of concern, as they stand now, among those asked about.
    pub grave: Vec<Paper>,
    pub corrected: usize,
    /// Those of `grave` that did not stand so before.
    pub fresh: Vec<String>,
}

/// When a library that updates on its own last could not ask, by its folder: not again within the hour.
static FAILED: LazyLock<Mutex<BTreeMap<PathBuf, i64>>> = LazyLock::new(Default::default);

impl Store {
    pub fn notices(&self, paper_id: &str) -> Result<Vec<Notice>> {
        Ok(self.all_notices()?.remove(paper_id).unwrap_or_default())
    }

    /// The notices of every paper that has any, by its id; those asked for under a DOI it no longer has are left out.
    pub fn all_notices(&self) -> Result<HashMap<String, Vec<Notice>>> {
        let mut statement = self.db.prepare("SELECT n.paper_id, n.notices_json FROM paper_notices n JOIN paper_identifiers i ON i.paper_id = n.paper_id AND i.namespace = 'doi' AND i.value = n.doi WHERE n.notices_json <> '[]'")?;
        let rows = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(|(id, json)| (id, serde_json::from_str(&json).unwrap_or_default())).collect())
    }

    fn keep_notices(&self, asked: &Asked) -> Result<()> {
        let now = now_iso();
        let known = asked.known.iter().map(|(id, doi, notices)| (id, doi, serde_json::to_string(notices).unwrap_or_else(|_| "[]".into())));
        for (id, doi, notices) in known.chain(asked.unknown.iter().map(|(id, doi)| (id, doi, "[]".to_string()))) {
            // Only for a paper still here: one can be gone by the time Crossref answers.
            self.db.execute("INSERT INTO paper_notices(paper_id, doi, notices_json, asked_at) SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM papers WHERE id = ?1) ON CONFLICT(paper_id) DO UPDATE SET doi = excluded.doi, notices_json = excluded.notices_json, asked_at = excluded.asked_at", params![id, doi, notices, now])?;
        }
        Ok(())
    }

    /// Ask Crossref about these papers (every paper of the library, its inbox too, when `only` is empty) and keep what it says.
    pub fn check_retractions(&mut self, only: &[String], fetch: Fetch) -> Result<Checked> {
        let papers = if only.is_empty() { self.papers_with_inbox()? } else { only.iter().map(|id| self.get_paper(id)).collect::<Result<_>>()? };
        self.check_papers(papers, fetch)
    }

    fn check_papers(&mut self, papers: Vec<Paper>, fetch: Fetch) -> Result<Checked> {
        let mut checked = Checked::default();
        let asking: Vec<(String, String)> = papers.iter().filter(|p| !p.doi.is_empty()).map(|p| (p.id.clone(), p.doi.clone())).collect();
        checked.no_doi = papers.len() - asking.len();
        ask(&asking, fetch, &mut |asked| {
            self.keep_notices(asked)?;
            checked.known += asked.known.len();
            checked.unknown += asked.unknown.len();
            checked.stopped = asked.stopped.clone();
            Ok(())
        })?;
        let before: HashMap<&str, &str> = papers.iter().map(|p| (p.id.as_str(), p.notice.as_str())).collect();
        for paper in self.papers_with_inbox()?.into_iter().filter(|p| before.contains_key(p.id.as_str())) {
            if paper.notice == "corrected" { checked.corrected += 1 }
            if !grave(&paper.notice) { continue }
            if before[paper.id.as_str()] != paper.notice { checked.fresh.push(paper.id.clone()) }
            checked.grave.push(paper);
        }
        Ok(checked)
    }

    /// The same for a library that updates on its own: the papers never asked about, and those last asked `DAYS` ago.
    /// None when there are none, or when asking failed within the hour.
    pub(crate) fn recheck_retractions(&mut self, now_ms: i64, fetch: Fetch) -> Result<Option<Checked>> {
        let root = self.root().to_path_buf();
        if FAILED.lock().unwrap().get(&root).is_some_and(|at| now_ms - at < HOUR_MS) { return Ok(None) }
        let asked: HashMap<String, (String, String)> = {
            let mut statement = self.db.prepare("SELECT paper_id, doi, asked_at FROM paper_notices WHERE asked_at <> ''")?;
            let rows = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get::<_, String>(2)?))))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let due = |p: &Paper| !p.doi.is_empty() && asked.get(&p.id).is_none_or(|(doi, at)| *doi != p.doi || now_ms - crate::time::millis(at) >= DAYS * 24 * HOUR_MS);
        let papers: Vec<Paper> = self.papers_with_inbox()?.into_iter().filter(due).take(ONE_LOOK).collect();
        if papers.is_empty() { return Ok(None) }
        let checked = self.check_papers(papers, fetch)?;
        if checked.stopped.is_some() { FAILED.lock().unwrap().insert(root, now_ms); }
        Ok(Some(checked))
    }
}

/// What came with a paper's record as it is taken in: kept, so that a retracted paper says so from the start.
pub(crate) fn keep_with_record(db: &rusqlite::Connection, paper: &Paper) -> Result<()> {
    let kind = match paper.notice.as_str() {
        "retracted" => "retraction",
        "concern" => "expression_of_concern",
        "corrected" => "correction",
        _ => return Ok(()),
    };
    if paper.doi.is_empty() { return Ok(()) }
    let notices = serde_json::to_string(&[Notice { kind: kind.into(), ..Default::default() }])?;
    db.execute("INSERT OR IGNORE INTO paper_notices(paper_id, doi, notices_json) VALUES (?1, ?2, ?3)", params![paper.id, paper.doi, notices])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn update(kind: &str, doi: &str, date: &[i64], source: &str) -> Value {
        json!({"DOI": doi, "type": kind, "source": source, "updated": {"date-parts": [date]}})
    }

    #[test]
    fn the_gravest_notice_is_what_a_paper_stands_as() {
        // Retraction Watch and the publisher both name the retraction.
        let work = json!({"updated-by": [update("retraction", "10.1126/SCIENCE.b", &[2025, 7, 24], "retraction-watch"), update("expression_of_concern", "10.1126/science.a", &[2011, 6, 3], "retraction-watch"), update("retraction", "10.1126/science.b", &[2025, 7, 24], "publisher"), update("erratum", "10.1126/science.b", &[2025, 8, 1], "publisher"), update("new_version", "10.1000/v2", &[2012], "publisher")]});
        let notices = read(&work);
        assert_eq!(notices.iter().map(|n| (n.kind.as_str(), n.date.as_str(), n.label())).collect::<Vec<_>>(), [("retraction", "2025-07-24", "撤稿声明"), ("expression_of_concern", "2011-06-03", "关注声明")]);
        assert_eq!(standing(&notices), "retracted");
        assert_eq!(standing(&notices[1..]), "concern");
        assert_eq!(standing(&read(&json!({"updated-by": [update("erratum", "10.1000/e", &[2012], "publisher")]}))), "corrected");
        assert_eq!(standing(&read(&json!({}))), "");
        // Taken back since: what is left is what else was said.
        let restored = json!({"updated-by": [update("retraction", "10.1000/r", &[2020, 1, 2], "publisher"), update("reinstatement", "10.1000/b", &[2021, 3, 4], "publisher")]});
        assert_eq!(standing(&read(&restored)), "");
    }

    #[test]
    fn the_mark_before_a_title_is_told_from_a_title_about_retractions() {
        for title in ["RETRACTED: Roots grow", "RETRACTED ARTICLE: Roots grow", "[Retracted] Roots grow", "Retracted: Roots grow", "WITHDRAWN: Roots grow", "(Retracted Article) Roots grow"] {
            assert_eq!((bare_title(title), marked(title)), ("Roots grow", true), "{title}");
        }
        for title in ["Retracted papers in plant biology", "Retraction notice to: Roots grow", "Removed leaves regrow", "撤稿"] { assert_eq!((bare_title(title), marked(title)), (title, false)) }
    }

    fn library(papers: &[(&str, &str)]) -> (PathBuf, Store) {
        let root = std::env::temp_dir().join(format!("wisp-retractions-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        let mut store = Store::in_memory(&root).unwrap();
        for (title, doi) in papers { store.add_paper(Paper { title: title.to_string(), doi: doi.to_string(), ..Default::default() }).unwrap(); }
        (root, store)
    }

    fn notice_of(store: &Store, title: &str) -> String {
        store.papers_with_inbox().unwrap().into_iter().find(|p| p.title == title).unwrap().notice
    }

    #[test]
    fn a_library_is_asked_about_by_its_dois_and_keeps_the_answer_for_them() {
        let (root, mut store) = library(&[("Bad roots", "10.1000/bad"), ("Good roots", "10.1000/good"), ("A preprint", "10.48550/arxiv.1"), ("Comma", "10.1000/a,b"), ("No number", ""), ("RETRACTED: Old roots", "")]);
        // A title that says so needs nobody asked.
        assert_eq!((notice_of(&store, "RETRACTED: Old roots").as_str(), notice_of(&store, "Bad roots").as_str()), ("retracted", ""));
        let asked = RefCell::new(vec![]);
        let fetch = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            if url.contains("a%2Cb") { return Ok(json!({"message": {"DOI": "10.1000/a,b", "updated-by": [update("erratum", "10.1000/e", &[2020], "publisher")]}}).to_string()) }
            Ok(json!({"message": {"items": [{"DOI": "10.1000/BAD", "updated-by": [update("retraction", "10.1000/r", &[2020, 5, 1], "publisher")]}, {"DOI": "10.1000/good"}]}}).to_string())
        };
        let checked = store.check_retractions(&[], &fetch).unwrap();
        assert_eq!((checked.known, checked.unknown, checked.no_doi, checked.corrected, checked.stopped.is_none()), (3, 1, 2, 1, true));
        assert_eq!(checked.grave.iter().map(|p| p.title.as_str()).collect::<std::collections::BTreeSet<_>>(), ["Bad roots", "RETRACTED: Old roots"].into());
        assert_eq!(checked.fresh.len(), 1);
        assert_eq!(asked.borrow().len(), 2);
        assert!(asked.borrow()[0].contains("doi:10.1000/bad") && !asked.borrow()[0].contains("a%2Cb"), "{}", asked.borrow()[0]);
        let mut bad = store.papers_with_inbox().unwrap().into_iter().find(|p| p.title == "Bad roots").unwrap();
        assert_eq!((bad.notice.as_str(), store.notices(&bad.id).unwrap()[0].date.as_str()), ("retracted", "2020-05-01"));
        // Asked again, nothing of it is new.
        assert!(store.check_retractions(std::slice::from_ref(&bad.id), &fetch).unwrap().fresh.is_empty());
        // What was said of one DOI is not said of another.
        bad.doi = "10.1000/other".into();
        store.save_paper(&mut bad).unwrap();
        assert_eq!((notice_of(&store, "Bad roots").as_str(), store.notices(&bad.id).unwrap().len()), ("", 0));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn one_doi_crossref_does_not_take_does_not_lose_the_others() {
        let (root, mut store) = library(&[("Bad roots", "10.1000/bad"), ("Odd", "10.1000/odd")]);
        let fetch = |url: &str| match url {
            url if url.contains("filter=") => Err("api.crossref.org 返回 HTTP 400。".to_string()),
            url if url.ends_with("odd") => Err("api.crossref.org 返回 HTTP 404。".to_string()),
            _ => Ok(json!({"message": {"DOI": "10.1000/bad", "updated-by": [update("withdrawal", "", &[], "publisher")]}}).to_string()),
        };
        let checked = store.check_retractions(&[], &fetch).unwrap();
        assert_eq!((checked.known, checked.unknown, checked.grave.len()), (1, 1, 1));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_library_that_updates_on_its_own_asks_each_paper_once_a_month() {
        let (root, mut store) = library(&[("Bad roots", "10.1000/bad")]);
        let now = crate::time::now_millis();
        let offline = |_: &str| Err("网络请求失败：没有连上".to_string());
        assert!(store.recheck_retractions(now, &offline).unwrap().unwrap().stopped.is_some());
        let online = |_: &str| Ok(json!({"message": {"items": [{"DOI": "10.1000/bad", "updated-by": [update("retraction", "10.1000/r", &[2020], "publisher")]}]}}).to_string());
        // Not again within the hour, then once, then not for a month.
        assert!(store.recheck_retractions(now + HOUR_MS / 2, &online).unwrap().is_none());
        assert_eq!(store.recheck_retractions(now + 2 * HOUR_MS, &online).unwrap().unwrap().fresh.len(), 1);
        assert!(store.recheck_retractions(now + 3 * HOUR_MS, &online).unwrap().is_none());
        assert_eq!(store.recheck_retractions(now + (DAYS + 1) * 24 * HOUR_MS, &online).unwrap().unwrap().known, 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn what_came_with_a_record_stands_until_the_paper_is_asked_about() {
        let (root, mut store) = library(&[]);
        let record = lookup::crossref_work(&json!({"title": ["Bad roots"], "DOI": "10.1000/bad", "updated-by": [update("retraction", "10.1000/r", &[2020], "publisher")]})).unwrap();
        assert_eq!(record.notice, "retracted");
        store.add_paper(record).unwrap();
        assert_eq!(notice_of(&store, "Bad roots"), "retracted");
        let fetch = |_: &str| Ok(json!({"message": {"items": [{"DOI": "10.1000/bad"}]}}).to_string());
        assert_eq!(store.recheck_retractions(crate::time::now_millis(), &fetch).unwrap().unwrap().known, 1);
        assert_eq!(notice_of(&store, "Bad roots"), "");
        std::fs::remove_dir_all(root).ok();
    }
}
