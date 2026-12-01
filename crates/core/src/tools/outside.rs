//! The tools a program outside the window brings papers and their files in with (an extension such as a browser's
//! bridge to the publishers' pages, `docs/EXTENSIONS.md`): `find_paper`, `add_paper`, `add_files`. They are for
//! `wisp` and MCP only (`tools::OUTSIDE`): the window's assistant has `import_url` and `import_pdf`.
//!
//! What a person clicked in a browser is theirs: a paper added here goes into the list, not into 筛选, as a
//! dropped PDF does. Nothing here changes what a paper already has: a paper held is given back as it is, one in
//! the trash is said and left there, a file held is not taken twice, and a paper waiting in 筛选 stays there.

use super::text;
use crate::lookup::{self, Identifier};
use crate::model::{Paper, PaperFile, normalize_doi, normalize_pmid, screening_now, valid_doi};
use crate::sources::Fetch;
use crate::store::{NewFile, Store};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::Read;

/// What a caller is told of a paper: enough to show it, and where in the library it is.
fn brief(store: &Store, paper: &Paper) -> Result<Value> {
    Ok(json!({
        "id": paper.id, "title": paper.title, "authors": paper.authors, "year": paper.year, "journal": paper.journal,
        "doi": paper.doi, "pmid": paper.pmid, "url": paper.url, "screening": screening_now(&paper.screening), "fulltext": paper.fulltext,
        "inInbox": store.in_inbox(&paper.id)?, "inTrash": store.in_trash(&paper.id)?,
    }))
}

fn file_brief(file: &PaperFile) -> Value {
    json!({"id": file.id, "kind": file.kind, "title": file.title, "format": file.format, "note": file.note, "sizeBytes": file.size_bytes})
}

/// The DOI and PMID of a call, as the library keeps them; a malformed one is said.
fn identifiers(args: &Value) -> Result<(String, String)> {
    let (doi, pmid) = (normalize_doi(text(args, "doi")?), normalize_pmid(text(args, "pmid")?));
    if !valid_doi(&doi) { bail!("DOI 格式不正确：{doi}") }
    if !pmid.bytes().all(|b| b.is_ascii_digit()) { bail!("PMID 应为数字：{pmid}") }
    Ok((doi, pmid))
}

/// The paper the library holds under these identifiers or this title, in the trash too: the one an import of the
/// same record would take for it (`Store::existing_paper`), and what it was known by.
fn held(store: &Store, doi: &str, pmid: &str, title: &str) -> Result<Option<(Paper, &'static str)>> {
    let probe = Paper { doi: doi.into(), pmid: pmid.into(), title: title.into(), ..Default::default() };
    let Some(id) = store.existing_paper(&probe)? else { return Ok(None) };
    let paper = store.get_paper(&id)?;
    let by = if !doi.is_empty() && paper.doi == doi { "doi" } else if !pmid.is_empty() && paper.pmid == pmid { "pmid" } else { "title" };
    Ok(Some((paper, by)))
}

pub(super) fn find_paper(store: &mut Store, args: &Value) -> Result<Value> {
    let (doi, pmid) = identifiers(args)?;
    let title = text(args, "title")?;
    if doi.is_empty() && pmid.is_empty() && title.is_empty() { bail!("请给出 doi、pmid 或 title 中的至少一个。") }
    let Some((paper, by)) = held(store, &doi, &pmid, title)? else { return Ok(json!({"paper": null, "files": []})) };
    let files: Vec<Value> = store.paper_files(&paper.id)?.iter().map(file_brief).collect();
    Ok(json!({"paper": brief(store, &paper)?, "matchedBy": by, "files": files}))
}

pub(super) fn add_paper(store: &mut Store, args: &Value, fetch: Fetch) -> Result<Value> {
    let (doi, pmid) = identifiers(args)?;
    let year = match &args["year"] {
        Value::Null => None,
        value => Some(value.as_i64().and_then(|y| i32::try_from(y).ok()).filter(|y| (1800..=2200).contains(y)).ok_or_else(|| anyhow!("参数 year 应为 1800–2200 之间的整数。"))?),
    };
    // What the page said: it fills only what the databases leave blank, and is the record when they are not reached.
    let page = Paper {
        title: text(args, "title")?.into(), authors: text(args, "authors")?.into(), journal: text(args, "journal")?.into(), year,
        abstract_text: text(args, "abstract")?.into(), url: text(args, "url")?.into(), doi: doi.clone(), pmid: pmid.clone(), source: "网页".into(),
        ..Default::default()
    };
    if doi.is_empty() && pmid.is_empty() && page.title.is_empty() { bail!("请给出 doi、pmid 或 title 中的至少一个。") }
    if let Some((paper, _)) = held(store, &doi, &pmid, &page.title)? { return held_answer(store, &paper) }
    let asked = args["lookup"].as_bool().unwrap_or(true);
    let id = if !doi.is_empty() { Some(Identifier::Doi(doi)) } else if !pmid.is_empty() { Some(Identifier::Pmid(pmid)) } else { None };
    let (paper, from, missed) = match id.filter(|_| asked).map(|id| lookup::find(&id, fetch)) {
        Some(Ok(found)) => (lookup::merge_lookup(found, page), "lookup", None),
        Some(Err(why)) if page.title.is_empty() => bail!("没有查到这篇文献，页面也没有给出题目：{why}"),
        Some(Err(why)) => (page, "page", Some(why)),
        None if page.title.is_empty() => bail!("没有题目：请给出 title，或让 lookup 按 DOI / PMID 联网查询题录。"),
        None => (page, "page", None),
    };
    // The databases may know it by a number the library holds it under (a PMID that turned out a DOI held): that paper
    // as it is, left where it is (`import_papers` would take one waiting in 筛选 into the list).
    if let Some((held, _)) = held(store, &normalize_doi(&paper.doi), &normalize_pmid(&paper.pmid), &paper.title)? { return held_answer(store, &held) }
    let mut result = store.import_papers(vec![paper])?;
    let paper = match (result.added.pop(), result.skipped.pop()) {
        (Some(added), _) => store.get_paper(&added.id)?,
        (None, Some(skipped)) => return held_answer(store, &store.get_paper(&skipped.existing_id)?),
        (None, None) => bail!("没能建立这篇文献的条目。"),
    };
    let mut out = json!({"outcome": "added", "paper": brief(store, &paper)?, "metadata": from});
    if let Some(why) = missed { out["lookupError"] = json!(why) }
    Ok(out)
}

/// A paper the library already holds, as it is: in the list, waiting in 筛选, or in the trash, where it stays.
fn held_answer(store: &Store, paper: &Paper) -> Result<Value> {
    let outcome = if store.in_trash(&paper.id)? { "in_trash" } else { "held" };
    Ok(json!({"outcome": outcome, "paper": brief(store, paper)?}))
}

pub(super) fn add_files(store: &mut Store, args: &Value) -> Result<Value> {
    let paper_id = text(args, "paperId")?;
    if paper_id.is_empty() { bail!("请用 paperId 指定文献（find_paper 或 add_paper 返回的 id）。") }
    let paper = store.get_paper(paper_id)?;
    if store.in_trash(&paper.id)? { bail!("「{}」在回收站里，没有挂上文件。请先在 Wisp Study 的回收站里恢复它。", paper.title) }
    let Some(items) = args["files"].as_array().filter(|items| !items.is_empty()) else { bail!("参数 files 应是一组文件，至少一个。") };
    // Every file is read before anything is written: one that is not there, or not what it says, keeps the others out too.
    let mut files = vec![];
    for (n, item) in items.iter().enumerate() {
        let n = n + 1;
        if !item.is_object() { bail!("files 的第 {n} 项应是一个对象。") }
        let given = text(item, "path")?;
        if given.is_empty() { bail!("files 的第 {n} 项缺少 path。") }
        let path = std::fs::canonicalize(given).with_context(|| format!("files 的第 {n} 项：无法打开 {given}"))?;
        if !path.is_file() { bail!("files 的第 {n} 项不是文件：{given}") }
        let kind = text(item, "kind")?;
        if !["fulltext", "supplement", "other"].contains(&kind) { bail!("files 的第 {n} 项：kind 应为 fulltext、supplement 或 other。") }
        let name = text(item, "name")?;
        let mut head = vec![];
        std::fs::File::open(&path)?.take(1024).read_to_end(&mut head)?;
        let pdf = crate::openaccess::is_pdf(&head);
        let named_pdf = [name, given].iter().any(|n| std::path::Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")));
        if named_pdf && !pdf { bail!("files 的第 {n} 项名为 PDF，内容却不是（多半是登录页或验证页）：{given}") }
        // Every PDF has its pages read, an attachment's as the main text's: what is asked of the library finds them.
        let pages = pdf.then(|| std::fs::read(&path).map_err(|e| format!("无法读取文件：{e}")).and_then(|bytes| crate::fulltext::pdf_pages(&bytes)));
        files.push(NewFile { path, kind: kind.into(), name: name.into(), note: text(item, "note")?.into(), url: text(item, "url")?.into(), source: text(item, "source")?.into(), pages });
    }
    let pages: Vec<Option<Result<usize, String>>> = files.iter().map(|f| f.pages.as_ref().map(|p| p.as_ref().map(Vec::len).map_err(String::clone))).collect();
    let given: Vec<String> = items.iter().map(|item| item["path"].as_str().unwrap_or_default().to_string()).collect();
    let kept = store.add_files(&paper.id, files)?;
    let rows: Vec<Value> = kept.iter().zip(pages).zip(given).map(|(((file, new), pages), path)| {
        let mut row = file_brief(file);
        row["path"] = json!(path);
        row["status"] = json!(if *new { "added" } else { "existing" });
        match pages.filter(|_| *new) {
            Some(Ok(count)) => row["pages"] = json!(count),
            Some(Err(why)) => row["textError"] = json!(why),
            None => {}
        }
        row
    }).collect();
    let added = kept.iter().filter(|(_, new)| *new).count();
    Ok(json!({"paperId": paper.id, "added": added, "existing": kept.len() - added, "files": rows}))
}
