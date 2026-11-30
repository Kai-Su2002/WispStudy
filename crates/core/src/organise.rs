//! What an agent may change about papers the library already holds: their
//! tags, the star, the reading status, and a paragraph added to the notes.
//!
//! It is the tool `organise_papers`. A call names any number of papers and
//! is written as a whole or not at all. The screening decision and the
//! custom fields are not among them: those have their own tools, which only
//! propose. In the window the assistant runs the tool after the person has
//! seen, paper by paper, what it would change (`preview`).
//!
//! The person's own tagging of several papers at once goes the same way
//! (`Store::tag_papers`): the papers a search and the filters left, or the
//! ones marked in the list, tagged as a whole or not at all, and kept with
//! what each held before so that it can be taken back (`Store::untag`).
//! A tag is written the way the library already spells it (`settle_tags`).
//!
//! So does an import begun while tags are chosen in the window's sidebar
//! (`Store::tag_imported`, #411): what it took in is put under those tags.

use crate::model::{Paper, READINGS, clean_strings, label, one_of, settle_tags, tag_key};
use crate::store::{ImportResult, Store};
use crate::time;
use anyhow::{Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// The most papers one call may change.
pub const MAX_CHANGES: usize = 200;

/// What is asked for one paper. Everything left out stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub id: String,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    pub starred: Option<bool>,
    /// A key of `READINGS`.
    pub reading: Option<String>,
    /// A paragraph for the end of the paper's notes.
    pub note: String,
}

/// A paper after a call, and what the call changed about it, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Organised {
    pub paper: Paper,
    pub changed: Vec<String>,
}

fn words(value: &Value) -> Vec<String> {
    let list: Vec<&str> = match value {
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
        // A model sometimes writes one tag, or several with commas, where a list is asked for.
        Value::String(text) => text.split([',', '，', '、', ';', '；']).collect(),
        _ => vec![],
    };
    let mut out: Vec<String> = vec![];
    for word in list.into_iter().map(str::trim).filter(|word| !word.is_empty()) {
        if !out.iter().any(|kept| kept.eq_ignore_ascii_case(word)) { out.push(word.to_string()) }
    }
    out
}

/// Read a call's `changes`: a list, or (from the command line) the same list written as JSON.
pub fn parse(args: &Value) -> Result<Vec<Change>, String> {
    let parsed;
    let list = match &args["changes"] {
        Value::Array(items) => items,
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).map_err(|_| "参数 changes 应为 JSON 数组。".to_string())?;
            parsed.as_array().ok_or("参数 changes 应为 JSON 数组。")?
        }
        Value::Null => return Err("organise_papers 需要参数 changes。".into()),
        _ => return Err("参数 changes 应为数组，每项是一篇文献的改动。".into()),
    };
    if list.is_empty() { return Err("changes 是空的：没有要改的文献。".into()) }
    if list.len() > MAX_CHANGES { return Err(format!("一次最多改 {MAX_CHANGES} 篇文献，这次是 {} 篇。分几次调用。", list.len())) }
    let mut changes = vec![];
    for item in list {
        let id = item["id"].as_str().or_else(|| item["paperId"].as_str()).map(str::trim).unwrap_or("");
        if id.is_empty() { return Err("changes 的每一项都要有 id（文献的 ID 或标签）。".into()) }
        if !item["screening"].is_null() { return Err("organise_papers 不能改收录判断：用 suggest_screening 提出建议，由用户确认。".into()) }
        let reading = match &item["reading"] {
            Value::Null => None,
            Value::String(key) if one_of(&READINGS, key) => Some(key.clone()),
            other => return Err(format!("不支持的阅读状态：{}。可用：{}。", other.as_str().unwrap_or("（不是文字）"), READINGS.map(|(key, _)| key).join("、"))),
        };
        let change = Change { id: id.to_string(), add_tags: words(&item["addTags"]), remove_tags: words(&item["removeTags"]), starred: item["starred"].as_bool(), reading, note: item["note"].as_str().unwrap_or("").trim().to_string() };
        if change == (Change { id: change.id.clone(), ..Default::default() }) { return Err(format!("文献 {id} 没有写要改什么：addTags、removeTags、starred、reading、note 至少给一项。")) }
        changes.push(change);
    }
    Ok(changes)
}

/// Make a change to a paper in memory and say what it changed. Nothing is
/// said, and nothing changed, where the paper already is as asked.
pub fn apply(paper: &mut Paper, change: &Change, date: &str) -> Vec<String> {
    let mut changed = vec![];
    // The tag as it is written, else the one that is it case and width aside (`tag_key`): a paper is not given one
    // tag in two spellings, and a tag a model names in another case is still the one taken off.
    let held = |tags: &[String], tag: &str| tags.iter().position(|kept| kept == tag).or_else(|| tags.iter().position(|kept| tag_key(kept) == tag_key(tag)));
    let added: Vec<&String> = change.add_tags.iter().filter(|tag| held(&paper.tags, tag).is_none()).collect();
    if !added.is_empty() {
        changed.push(format!("加标签{}", added.iter().map(|tag| format!("「{tag}」")).collect::<String>()));
        paper.tags.extend(added.into_iter().cloned());
    }
    let mut removed = vec![];
    for tag in &change.remove_tags {
        if let Some(at) = held(&paper.tags, tag) { removed.push(paper.tags.remove(at)) }
    }
    if !removed.is_empty() { changed.push(format!("去掉标签{}", removed.iter().map(|tag| format!("「{tag}」")).collect::<String>())) }
    if let Some(starred) = change.starred.filter(|starred| *starred != paper.starred) {
        paper.starred = starred;
        changed.push(if starred { "加星标" } else { "取消星标" }.to_string());
    }
    if let Some(reading) = change.reading.as_ref().filter(|reading| **reading != paper.reading) {
        paper.reading = reading.clone();
        changed.push(format!("阅读状态改为「{}」", label(&READINGS, reading)));
    }
    if !change.note.is_empty() {
        // The notes are the person's own: what an assistant adds is set apart and says whose it is.
        let note = format!("{}\n（{date} 助手所记，未核对原文）", change.note);
        paper.notes = if paper.notes.trim().is_empty() { note } else { format!("{}\n\n{note}", paper.notes.trim_end()) };
        let opening: String = change.note.chars().take(NOTE_SHOWN).collect();
        changed.push(format!("笔记末尾追加：{}{}", opening.replace('\n', " "), if change.note.chars().count() > NOTE_SHOWN { "…" } else { "" }));
    }
    changed
}

/// How much of a note the words about a change show.
const NOTE_SHOWN: usize = 48;

/// Tags put on several papers at once, or taken off them, by the person in the window: what was written, and
/// what each paper it changed held before, which is what takes it back (`Store::untag`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tagged {
    /// The tags put on, spelt as the library spells them.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// The papers it changed: the id, the tags it held before, and its tags since.
    pub papers: Vec<(String, Vec<String>, Vec<String>)>,
    /// How many of the papers named already were as asked.
    pub unchanged: usize,
}

impl Store {
    /// Every tag of the library with the number of papers holding it, the most used first.
    fn known_tags(&self) -> Result<Vec<(String, usize)>> {
        let mut statement = self.db.prepare("SELECT tags_json FROM papers WHERE tags_json != '[]'")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for row in rows {
            for tag in serde_json::from_str::<Vec<String>>(&row?).unwrap_or_default() { *counts.entry(tag).or_default() += 1 }
        }
        let mut known: Vec<(String, usize)> = counts.into_iter().collect();
        known.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(known)
    }

    /// Put tags on several papers and take others off them, all of it or none. A paper that already is as
    /// asked is counted and left alone, so asking twice changes nothing the second time.
    pub fn tag_papers(&mut self, ids: &[String], add: &[String], remove: &[String]) -> Result<Tagged> {
        let (ids, add, remove) = (clean_strings(ids), settle_tags(add, &self.known_tags()?), clean_strings(remove));
        let mut before = vec![];
        for id in &ids { before.push(self.get_paper(id).map_err(|_| anyhow!("没有找到这篇文献：{id}"))?.tags) }
        // The tags to go were chosen by name among those the papers hold: a paper loses the ones it holds under that very
        // name, not another spelling of them (`car-t` chosen leaves `CAR-T` where it is).
        let changes: Vec<Change> = ids.iter().zip(&before).map(|(id, held)| Change { id: id.clone(), add_tags: add.clone(), remove_tags: remove.iter().filter(|tag| held.contains(tag)).cloned().collect(), ..Default::default() }).collect();
        let papers: Vec<(String, Vec<String>, Vec<String>)> = self.organise(&changes)?.into_iter().zip(before).filter(|(done, _)| !done.changed.is_empty()).map(|(done, before)| (done.paper.id, before, done.paper.tags)).collect();
        Ok(Tagged { unchanged: ids.len() - papers.len(), added: add, removed: remove, papers })
    }

    /// The papers an import brought, and the ones it found here already, put under `tags` (#411: the tags chosen in
    /// the window's sidebar as the import began, so that what was put into a tag's list is in it): their ids. A
    /// paper in the trash was not taken in and is left as it is. Without tags nothing is done and none are named.
    pub fn tag_imported(&mut self, taken: &ImportResult, tags: &[String]) -> Result<Vec<String>> {
        if tags.is_empty() { return Ok(vec![]) }
        let ids = clean_strings(taken.added.iter().map(|paper| &paper.id).chain(taken.skipped.iter().filter(|held| !held.in_trash).map(|held| &held.existing_id)));
        if !ids.is_empty() { self.tag_papers(&ids, tags, &[])?; }
        Ok(ids)
    }

    /// A branch of tags (a tag and every tag under it, `filter::tag_under`) under another name on every paper that
    /// holds one of them, or with `None` taken off them: all of it or none, in one write, and how many papers that
    /// changed. A tag below the branch keeps its levels below the new name; renamed onto a tag the library has, the
    /// two are one, spelt that tag's way (`filter::retagged`). Papers in the trash are renamed with the rest.
    pub fn retag(&mut self, branch: &str, name: Option<&str>) -> Result<usize> {
        let known = self.known_tags()?;
        let now = time::now_iso();
        let tx = self.db.transaction()?;
        let held: Vec<(String, String)> = tx.prepare("SELECT id, tags_json FROM papers WHERE tags_json != '[]'")?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut changed = 0;
        for (id, kept) in held {
            let tags: Vec<String> = serde_json::from_str(&kept).unwrap_or_default();
            let renamed = crate::filter::retagged(&tags, branch, name, &known);
            if renamed == tags { continue }
            tx.execute("UPDATE papers SET tags_json = ?2, updated_at = ?3 WHERE id = ?1", params![id, serde_json::to_string(&renamed)?, now])?;
            changed += 1;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Take a tagging back, all of it or none, and say how many papers that changed. A paper still as the
    /// tagging left it has the tags it held before, in their order; one whose tags were changed since loses
    /// only what the tagging gave it and gets back what the tagging took.
    pub fn untag(&mut self, tagged: &Tagged) -> Result<usize> {
        let now = time::now_iso();
        let tx = self.db.transaction()?;
        let mut back = 0;
        for (id, before, after) in &tagged.papers {
            let Some(kept) = tx.query_row("SELECT tags_json FROM papers WHERE id = ?1", [id], |row| row.get::<_, String>(0)).optional()? else { continue };
            let held: Vec<String> = serde_json::from_str(&kept).unwrap_or_default();
            let tags = if held == *after {
                before.clone()
            } else {
                let mut tags: Vec<String> = held.iter().filter(|tag| before.contains(tag) || !after.contains(tag)).cloned().collect();
                for tag in before.iter().filter(|tag| !after.contains(tag)) { if !tags.contains(tag) { tags.push(tag.clone()) } }
                tags
            };
            if tags == held { continue }
            tx.execute("UPDATE papers SET tags_json = ?2, updated_at = ?3 WHERE id = ?1", params![id, serde_json::to_string(&tags)?, now])?;
            back += 1;
        }
        tx.commit()?;
        Ok(back)
    }

    /// What the changes would make of their papers, without writing
    /// anything. A paper named twice gets its changes one after another.
    pub fn organise_plan(&self, changes: &[Change]) -> Result<Vec<Organised>> {
        let date = time::date_text(&time::now_iso());
        let mut known = self.known_tags()?;
        let mut out: Vec<Organised> = vec![];
        for change in changes {
            let at = match out.iter().position(|done| done.paper.id == change.id) {
                Some(at) => at,
                None => {
                    let paper = self.get_paper(&change.id).map_err(|_| anyhow!("没有找到这篇文献：{}", change.id))?;
                    let trashed: Option<i64> = self.db.query_row("SELECT 1 FROM trashed_papers WHERE paper_id = ?1", [&paper.id], |row| row.get(0)).optional()?;
                    if trashed.is_some() { bail!("「{}」在回收站里，不能整理。", paper.title) }
                    out.push(Organised { paper, changed: vec![] });
                    out.len() - 1
                }
            };
            // One spelling of a tag across the library: a tag it has under another case or width is written its way,
            // and so is one an earlier change of this call brought.
            let change = Change { add_tags: settle_tags(&change.add_tags, &known), ..change.clone() };
            for tag in &change.add_tags { if !known.iter().any(|(kept, _)| kept == tag) { known.push((tag.clone(), 0)) } }
            let said = apply(&mut out[at].paper, &change, &date);
            out[at].changed.extend(said);
        }
        Ok(out)
    }

    /// Write the changes: all of them or none. The papers come back as
    /// they are now, each with what was changed about it.
    pub fn organise(&mut self, changes: &[Change]) -> Result<Vec<Organised>> {
        let plan = self.organise_plan(changes)?;
        let now = time::now_iso();
        let tx = self.db.transaction()?;
        for done in plan.iter().filter(|done| !done.changed.is_empty()) {
            let paper = &done.paper;
            tx.execute("UPDATE papers SET tags_json = ?2, starred = ?3, reading_status = ?4, notes = ?5, updated_at = ?6 WHERE id = ?1", params![paper.id, serde_json::to_string(&paper.tags)?, paper.starred, paper.reading, paper.notes, now])?;
        }
        tx.commit()?;
        Ok(plan)
    }
}

/// The tool's answer.
pub fn report(done: &[Organised]) -> Value {
    let changed = done.iter().filter(|done| !done.changed.is_empty()).count();
    json!({
        "changed": changed,
        "unchanged": done.len() - changed,
        "papers": done.iter().map(|done| json!({"id": done.paper.id, "title": done.paper.title, "changed": done.changed, "tags": done.paper.tags, "starred": done.paper.starred, "reading": done.paper.reading})).collect::<Vec<_>>(),
    })
}

/// How much of a title a line of the preview shows.
const TITLE_SHOWN: usize = 44;

/// What a call would do, a line per paper, for the person to read before
/// it runs; or why it cannot run as written, in which case there is
/// nothing to ask the person about.
pub fn preview(store: &Store, args: &Value) -> Result<Vec<String>, String> {
    let plan = parse(args).and_then(|changes| store.organise_plan(&changes).map_err(|e| format!("{e:#}")))?;
    Ok(plan.iter()
        .map(|done| {
            let title: String = done.paper.title.chars().take(TITLE_SHOWN).collect();
            let title = format!("《{title}{}》", if done.paper.title.chars().count() > TITLE_SHOWN { "…" } else { "" });
            if done.changed.is_empty() { format!("{title}：已经是这样，不改") } else { format!("{title}：{}", done.changed.join("；")) }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (Store, String, String) {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-organise-test")).unwrap();
        let a = store.add_paper(Paper { title: "Root atlas".into(), tags: vec!["scRNA".into()], notes: "我的想法。".into(), ..Default::default() }).unwrap();
        let b = store.add_paper(Paper { title: "Leaf atlas".into(), ..Default::default() }).unwrap();
        (store, a.id, b.id)
    }

    #[test]
    fn a_call_is_read_and_refused_for_what_it_lacks() {
        let changes = parse(&json!({"changes": [{"id": "a", "addTags": ["根", " 根 ", "叶"], "removeTags": "旧, 更旧", "starred": true, "reading": "read", "note": " 值得重读 "}]})).unwrap();
        assert_eq!(changes, vec![Change { id: "a".into(), add_tags: vec!["根".into(), "叶".into()], remove_tags: vec!["旧".into(), "更旧".into()], starred: Some(true), reading: Some("read".into()), note: "值得重读".into() }]);
        // The command line hands the list over as text.
        assert_eq!(parse(&json!({"changes": "[{\"id\":\"a\",\"starred\":false}]"})).unwrap()[0].starred, Some(false));
        assert!(parse(&json!({})).unwrap_err().contains("changes"));
        assert!(parse(&json!({"changes": []})).unwrap_err().contains("空"));
        assert!(parse(&json!({"changes": [{"id": "a"}]})).unwrap_err().contains("至少给一项"));
        assert!(parse(&json!({"changes": [{"addTags": ["x"]}]})).unwrap_err().contains("id"));
        assert!(parse(&json!({"changes": [{"id": "a", "reading": "done"}]})).unwrap_err().contains("阅读状态"));
        // The decision is the person's.
        assert!(parse(&json!({"changes": [{"id": "a", "screening": "included"}]})).unwrap_err().contains("suggest_screening"));
    }

    #[test]
    fn only_what_differs_is_changed_and_said() {
        let mut paper = Paper { title: "T".into(), tags: vec!["scRNA".into(), "根".into()], starred: true, reading: "unread".into(), notes: "我的想法。".into(), ..Default::default() };
        let change = Change { id: "a".into(), add_tags: vec!["scrna".into(), "综述".into()], remove_tags: vec!["根".into(), "没有的".into()], starred: Some(true), reading: Some("read".into()), note: "方法可借鉴".into() };
        let said = apply(&mut paper, &change, "2026-11-12");
        assert_eq!(said, ["加标签「综述」", "去掉标签「根」", "阅读状态改为「已精读」", "笔记末尾追加：方法可借鉴"]);
        assert_eq!(paper.tags, ["scRNA", "综述"]);
        assert_eq!(paper.notes, "我的想法。\n\n方法可借鉴\n（2026-11-12 助手所记，未核对原文）");
        // Asked again, there is nothing left to do but the note.
        let again = Change { note: String::new(), ..change };
        assert!(apply(&mut paper, &again, "2026-11-12").is_empty());
    }

    #[test]
    fn a_call_is_written_whole_or_not_at_all() {
        let (mut store, a, b) = library();
        let changes = vec![Change { id: a.clone(), add_tags: vec!["综述".into()], starred: Some(true), ..Default::default() }, Change { id: b.clone(), reading: Some("skimmed".into()), ..Default::default() }, Change { id: a.clone(), note: "再看图 3".into(), ..Default::default() }];
        let done = store.organise(&changes).unwrap();
        // The paper named twice is one row with both changes.
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].changed.len(), 3);
        let kept = store.get_paper(&a).unwrap();
        assert_eq!((kept.tags.clone(), kept.starred), (vec!["scRNA".to_string(), "综述".to_string()], true));
        assert!(kept.notes.starts_with("我的想法。\n\n再看图 3\n（"));
        assert_eq!(store.get_paper(&b).unwrap().reading, "skimmed");
        assert_eq!(report(&done)["changed"], 2);

        // One paper that is not there, and the other is left alone too.
        let bad = vec![Change { id: b.clone(), starred: Some(true), ..Default::default() }, Change { id: "nowhere".into(), starred: Some(true), ..Default::default() }];
        assert!(store.organise(&bad).unwrap_err().to_string().contains("没有找到"));
        assert!(!store.get_paper(&b).unwrap().starred);

        // A paper in the trash is not organised.
        store.trash_paper(&b).unwrap();
        assert!(store.organise(&[Change { id: b, starred: Some(true), ..Default::default() }]).unwrap_err().to_string().contains("回收站"));
    }

    #[test]
    fn a_tag_is_written_the_way_the_library_spells_it() {
        let (mut store, a, b) = library();
        // The other paper gets the tag as the first one has it, and a tag new to the library is spelt one way within the call.
        let done = store.organise(&[Change { id: b.clone(), add_tags: vec!["#scrna".into(), "Solid Tumor".into()], ..Default::default() }, Change { id: a.clone(), add_tags: vec!["solid tumor".into()], ..Default::default() }]).unwrap();
        assert_eq!(done[0].changed, ["加标签「scRNA」「Solid Tumor」"]);
        assert_eq!(store.get_paper(&b).unwrap().tags, ["scRNA", "Solid Tumor"]);
        assert_eq!(store.get_paper(&a).unwrap().tags, ["scRNA", "Solid Tumor"]);
    }

    #[test]
    fn what_an_import_took_in_is_put_under_the_tags_chosen() {
        let (mut store, a, b) = library();
        store.trash_paper(&b).unwrap();
        let paper = |title: &str| Paper { title: title.into(), ..Default::default() };
        // One new, one held here already, one in the trash.
        let taken = store.import_papers(vec![paper("Stem atlas"), paper("Root atlas"), paper("Leaf atlas")]).unwrap();
        assert_eq!((taken.added.len(), taken.skipped.len()), (1, 2));
        let new = taken.added[0].id.clone();
        // No tag chosen: nothing is written.
        assert_eq!(store.tag_imported(&taken, &[]).unwrap(), Vec::<String>::new());
        assert_eq!(store.get_paper(&new).unwrap().tags, Vec::<String>::new());
        // The new paper and the one held hold the tag, spelt the library's way; the one in the trash is left alone.
        assert_eq!(store.tag_imported(&taken, &["SCRNA".into()]).unwrap(), vec![new.clone(), a.clone()]);
        assert_eq!(store.get_paper(&new).unwrap().tags, vec!["scRNA"]);
        assert_eq!(store.get_paper(&a).unwrap().tags, vec!["scRNA"]);
        assert_eq!(store.get_paper(&b).unwrap().tags, Vec::<String>::new());
    }

    #[test]
    fn a_branch_of_tags_is_renamed_in_one_write() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-organise-test")).unwrap();
        let mut add = |title: &str, tags: &[&str]| store.add_paper(Paper { title: title.into(), tags: tags.iter().map(|tag| tag.to_string()).collect(), ..Default::default() }).unwrap().id;
        let (a, b, c, d) = (add("Root atlas", &["单细胞/植物", "综述"]), add("Tumour atlas", &["单细胞/肿瘤", "单细胞"]), add("Foundation models", &["AI/大模型"]), add("Virtual cell", &["ai/虚拟细胞", "单细胞图谱"]));
        store.trash_paper(&c).unwrap();
        let tags = |store: &Store, id: &str| store.get_paper(id).unwrap().tags;
        // The parent and every tag under it, and nothing that only begins with its name.
        assert_eq!(store.retag("单细胞", Some("scRNA")).unwrap(), 2);
        assert_eq!((tags(&store, &a), tags(&store, &b), tags(&store, &d)), (vec!["scRNA/植物".to_string(), "综述".into()], vec!["scRNA/肿瘤".to_string(), "scRNA".into()], vec!["ai/虚拟细胞".to_string(), "单细胞图谱".into()]));
        // Onto a branch the library has, case aside, it is merged and spelt that branch's way; a paper in the trash too.
        assert_eq!(store.retag("ai", Some("AI")).unwrap(), 1);
        assert_eq!(tags(&store, &d), ["AI/虚拟细胞", "单细胞图谱"]);
        assert_eq!(store.retag("scRNA/肿瘤", Some("ai/大模型")).unwrap(), 1);
        assert_eq!(tags(&store, &b), ["AI/大模型", "scRNA"]);
        // Asked again nothing changes; taken off, the whole branch goes from every paper.
        assert_eq!(store.retag("单细胞", Some("x")).unwrap(), 0);
        assert_eq!(store.retag("AI", None).unwrap(), 3);
        assert_eq!((tags(&store, &b), tags(&store, &d)), (vec!["scRNA".to_string()], vec!["单细胞图谱".to_string()]));
    }

    #[test]
    fn several_papers_are_tagged_at_once_and_it_is_taken_back() {
        let (mut store, a, b) = library();
        let c = store.add_paper(Paper { title: "Stem atlas".into(), tags: vec!["综述".into(), "根".into()], ..Default::default() }).unwrap().id;
        let ids = vec![a.clone(), b.clone(), c.clone()];

        // The one that has the tag is counted and left alone; the tag is spelt as the library has it.
        let tagged = store.tag_papers(&ids, &["# 综述".into(), "SCRNA".into()], &[]).unwrap();
        assert_eq!((tagged.added.clone(), tagged.papers.len(), tagged.unchanged), (vec!["综述".to_string(), "scRNA".to_string()], 3, 0));
        assert_eq!(store.get_paper(&a).unwrap().tags, ["scRNA", "综述"]);
        assert_eq!(store.get_paper(&c).unwrap().tags, ["综述", "根", "scRNA"]);
        // Asked again, nothing is left to do.
        let again = store.tag_papers(&ids, &["综述".into()], &[]).unwrap();
        assert_eq!((again.papers.len(), again.unchanged), (0, 3));

        // Taken back: each paper as it was, in the order its tags were in.
        assert_eq!(store.untag(&tagged).unwrap(), 3);
        assert_eq!(store.get_paper(&a).unwrap().tags, ["scRNA"]);
        assert!(store.get_paper(&b).unwrap().tags.is_empty());
        assert_eq!(store.get_paper(&c).unwrap().tags, ["综述", "根"]);
        assert_eq!(store.untag(&tagged).unwrap(), 0);

        // Tags taken off, and put back where they were.
        let off = store.tag_papers(&ids, &[], &["综述".into()]).unwrap();
        assert_eq!((off.papers.len(), off.unchanged), (1, 2));
        assert_eq!(store.get_paper(&c).unwrap().tags, ["根"]);
        store.untag(&off).unwrap();
        assert_eq!(store.get_paper(&c).unwrap().tags, ["综述", "根"]);

        // A paper changed since keeps the change: only what the tagging did is taken back.
        let tagged = store.tag_papers(&ids, &["耗竭".into()], &["根".into()]).unwrap();
        store.organise(&[Change { id: c.clone(), add_tags: vec!["精读".into()], ..Default::default() }]).unwrap();
        assert_eq!(store.get_paper(&c).unwrap().tags, ["综述", "耗竭", "精读"]);
        assert_eq!(store.untag(&tagged).unwrap(), 3);
        assert_eq!(store.get_paper(&c).unwrap().tags, ["综述", "精读", "根"]);
        assert_eq!(store.get_paper(&a).unwrap().tags, ["scRNA"]);

        // A tag taken off by its name leaves another spelling of it on the papers that have that one.
        let off = store.tag_papers(&ids, &[], &["SCRNA".into()]).unwrap();
        assert_eq!((off.papers.len(), off.unchanged, store.get_paper(&a).unwrap().tags), (0, 3, vec!["scRNA".to_string()]));

        // One paper that is not there, and none is tagged.
        assert!(store.tag_papers(&[b.clone(), "nowhere".into()], &["耗竭".into()], &[]).unwrap_err().to_string().contains("没有找到"));
        assert!(store.get_paper(&b).unwrap().tags.is_empty());
    }

    #[test]
    fn the_preview_says_what_would_happen_and_writes_nothing() {
        let (store, a, b) = library();
        let lines = preview(&store, &json!({"changes": [{"id": a, "addTags": ["综述"], "starred": true}, {"id": b, "reading": "unread"}]}));
        assert_eq!(lines.unwrap(), ["《Root atlas》：加标签「综述」；加星标", "《Leaf atlas》：已经是这样，不改"]);
        assert_eq!(store.get_paper(&a).unwrap().tags, ["scRNA"]);
        assert!(preview(&store, &json!({"changes": [{"id": "nowhere", "starred": true}]})).unwrap_err().contains("没有找到"));
    }
}
