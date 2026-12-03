//! A check as a whole in one file, for another person to look through: what was read, what was framed and how it came
//! to be, what was compared, every lead with what was said of it, and the files it was made of. It opens at the step it
//! was left at, and each step before can be gone back to.
//!
//! The file is a library archive (`archive`): a check begun on the home page is a conversation with a library of its
//! own, so one is made here with nothing but the check in it, and packed. Whoever takes it in gets that conversation,
//! with the column open beside it, by the way any `.wispstudy` file is taken in; there is no reader of its own to keep.
//!
//! What goes along is named here and nothing else does, since the check may stand in a library full of other work: of a
//! paper its bibliography, not its notes, tags, marks or conversations; of its files the tables that were read and the
//! text they are held against. Where the files lay on this computer does not go (`from` is a place in the library that
//! is packed, and is one on the other computer when the record is read there: `placed`).

use super::pictures::Picturing;
use super::Auditing;
use crate::archive::{self, Manifest};
use crate::libraries::{self, LibraryInfo};
use crate::model::{new_id, Paper};
use crate::store::{copy_shared, write_paper, Store};
use crate::time::now_iso;
use crate::transfer::{put, rows, text};
use crate::update::sha256;
use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What was compared so far, beside the pictures of a check (`pictures::Kept`).
const KEPT: &str = "compared.json";
/// The files of a check that no paper of it holds, in its folder.
const FILES: &str = "files";

/// What came of packing a check.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handed {
    pub manifest: Manifest,
    /// Files that are gone or were written to since the check read them: what was found in them went along, they did not.
    pub missing: Vec<String>,
}

/// Pack a check of `store` into `target`: its tables' record, its figures', or both, as a conversation called `name`.
pub fn export(store: &Store, tables: Option<&Auditing>, figures: Option<&Picturing>, name: &str, target: &Path) -> Result<Handed> {
    let now = now_iso();
    let info = LibraryInfo {
        id: new_id("L"),
        name: libraries::draft_title(name),
        color: "blue".into(),
        created_at: now.clone(),
        opened_at: now,
        draft: true,
        dir: std::env::temp_dir().join(new_id("wisp-check-")),
        ..Default::default()
    };
    let packed = gather(store, tables, figures, &info.dir).and_then(|missing| Ok(Handed { manifest: archive::export(&info, target, true)?, missing }));
    let _ = std::fs::remove_dir_all(&info.dir);
    packed
}

/// The library that is packed: made at `dir`, with the check in it. The files that could not go along, by name.
fn gather(store: &Store, tables: Option<&Auditing>, figures: Option<&Picturing>, dir: &Path) -> Result<Vec<String>> {
    let (mut made, mut missing) = (Store::open(dir)?, vec![]);
    // The papers first: a file of the figures' that one of them holds is not packed twice.
    if let Some(run) = tables {
        let mut run = run.clone();
        let paper = bring(store, &mut made, &run.paper, |file, _| run.materials.iter().any(|material| material.file == file))?;
        let read = bring(store, &mut made, run.text_of(), |_, kind| kind == "fulltext")?;
        if !paper { run.paper.clear() }
        if !read { run.text.clear() }
        for material in run.materials.iter_mut() {
            material.from = place_of(&made, "id", &material.file)?;
            if material.from.is_empty() { missing.push(material.name.clone()) }
        }
        run.pdf_from = if run.pdf.is_empty() { String::new() } else { text_place(&made, run.text_of())? };
        if !run.pdf.is_empty() && run.pdf_from.is_empty() { missing.push(run.pdf.clone()) }
        made.save_auditing(&run)?;
    }
    if let Some(run) = figures {
        let mut run = run.clone();
        run.paper.clear();
        let (from, to) = (store.check_folder(&run.id), made.check_folder(&run.id));
        std::fs::create_dir_all(&to)?;
        // Only what the record names: the folder also has what is drawn for looking.
        for name in run.figures.iter().map(|figure| &figure.picture).filter(|name| plain(name)).collect::<BTreeSet<_>>() {
            copy_shared(&from.join(name), &to.join(name)).with_context(|| format!("无法复制图片 {name}"))?;
        }
        // A lead without its picture is one still.
        for lead in run.leads.iter_mut().filter(|lead| !lead.evidence.is_empty()) {
            let there = to.join(&lead.evidence);
            if !plain(&lead.evidence) || !there.exists() && copy_shared(&from.join(&lead.evidence), &there).is_err() { lead.evidence.clear() }
        }
        // Without it the other person compares anew; it is read while a comparing may be writing it, so not shared.
        let _ = std::fs::copy(from.join(KEPT), to.join(KEPT));
        for (at, source) in run.sources.iter_mut().enumerate() {
            let held = if source.sum.is_empty() { String::new() } else { place_of(&made, "sha256", &source.sum)? };
            source.from = if !held.is_empty() { held } else {
                match file_of(store, &source.from, &source.sum)? {
                    Some(file) => {
                        let place = format!("checks/{}/{FILES}/{at}-{}", run.id, archive::file_stem(&source.name, "file"));
                        let there = made.root().join(&place);
                        if let Some(folder) = there.parent() { std::fs::create_dir_all(folder)? }
                        std::fs::copy(&file, &there).with_context(|| format!("无法复制文件 {}", source.name))?;
                        place
                    }
                    None => {
                        missing.push(source.name.clone());
                        String::new()
                    }
                }
            };
        }
        made.save_picturing(&run)?;
    }
    missing.sort();
    missing.dedup();
    Ok(missing)
}

/// A paper of `store` put into `made` under its own id, by its bibliography alone, with the files `wanted` (by id and
/// kind) and their text; whether there is such a paper. One brought already gets the files it has not.
fn bring(store: &Store, made: &mut Store, id: &str, wanted: impl Fn(&str, &str) -> bool) -> Result<bool> {
    let Ok(paper) = store.get_paper(id) else { return Ok(false) };
    let (names, files) = rows(&store.db, "resources", "paper_id", id)?;
    let mut taken = vec![];
    for file in files.into_iter().filter(|file| wanted(&text(&names, file, "id"), &text(&names, file, "resource_type"))) {
        let (key, place) = (text(&names, &file, "id"), text(&names, &file, "local_path"));
        if !place_of(made, "id", &key)?.is_empty() { continue }
        let Some(inside) = archive::inside(&place) else { continue };
        let there = made.root().join(&inside);
        if let Some(folder) = there.parent() { std::fs::create_dir_all(folder)? }
        // Gone from the folder: the record stands without it.
        if copy_shared(&store.root().join(&inside), &there).is_ok() { taken.push((key, file)) }
    }
    let tx = made.db.transaction()?;
    if tx.query_row("SELECT 1 FROM papers WHERE id = ?1", [id], |_| Ok(())).optional()?.is_none() {
        let mut plain = Paper {
            id: paper.id, title: paper.title, doi: paper.doi, pmid: paper.pmid, authors: paper.authors, year: paper.year, journal: paper.journal,
            volume: paper.volume, issue: paper.issue, pages: paper.pages, publication_status: paper.publication_status, url: paper.url,
            abstract_text: paper.abstract_text, added_at: paper.added_at, updated_at: paper.updated_at, ..Default::default()
        };
        plain.normalize();
        write_paper(&tx, &plain)?;
    }
    for (key, file) in taken {
        put(&tx, "resources", &names, vec![file], false, |_, _| {})?;
        let (columns, read) = rows(&store.db, "fulltext_text", "resource_id", &key)?;
        put(&tx, "fulltext_text", &columns, read, false, |_, _| {})?;
    }
    tx.commit()?;
    Ok(true)
}

/// Where a library has the file whose `column` is `value`, in its folder; empty when it has none.
fn place_of(store: &Store, column: &str, value: &str) -> Result<String> {
    Ok(store.db.query_row(&format!("SELECT local_path FROM resources WHERE {column} = ?1 ORDER BY added_at, id LIMIT 1"), [value], |row| row.get(0)).optional()?.unwrap_or_default())
}

/// Where a library has a paper's full text.
fn text_place(store: &Store, paper: &str) -> Result<String> {
    Ok(store.db.query_row("SELECT local_path FROM resources WHERE paper_id = ?1 AND resource_type = 'fulltext' ORDER BY added_at, id LIMIT 1", params![paper], |row| row.get(0)).optional()?.unwrap_or_default())
}

/// The file a check was made of, where it was handed in from or among the library's: the same bytes. A record of an
/// earlier build has not written them down, and there it is whatever lies at its place.
fn file_of(store: &Store, from: &str, sum: &str) -> Result<Option<PathBuf>> {
    let same = |path: &Path| std::fs::read(path).is_ok_and(|bytes| sum.is_empty() || sha256(&bytes) == sum);
    if !from.is_empty() && same(Path::new(from)) { return Ok(Some(from.into())) }
    if sum.is_empty() { return Ok(None) }
    let held = archive::inside(&place_of(store, "sha256", sum)?).map(|place| store.root().join(place));
    Ok(held.filter(|path| same(path)))
}

/// Whether a name is a file's in the folder it is looked for in: a record may come from anybody.
fn plain(name: &str) -> bool {
    !name.contains('/') && archive::inside(name).is_some_and(|inside| inside == name)
}

/// Where a file of a check lies, of a record read from the library at `root`: one that was packed has a place in the
/// library's folder, which is wherever that is now.
pub(crate) fn placed(from: &mut String, root: &Path) {
    if !["papers/", "checks/"].iter().any(|folder| from.starts_with(folder)) { return }
    if let Some(inside) = archive::inside(from) { *from = root.join(inside.replace('/', std::path::MAIN_SEPARATOR_STR)).display().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::pictures::{Figure, Kept, Lead, Panel, Source, Stage};
    use crate::audit::Material;

    /// Whether `words` stand in any file under a folder.
    fn says(folder: &Path, words: &str) -> bool {
        std::fs::read_dir(folder).unwrap().flatten().any(|entry| if entry.path().is_dir() { says(&entry.path(), words) } else { std::fs::read(entry.path()).unwrap().windows(words.len()).any(|part| part == words.as_bytes()) })
    }

    #[test]
    fn a_check_is_whole_on_another_computer_and_nothing_else_goes_along() {
        let root = std::env::temp_dir().join(new_id("wisp-handed-"));
        let (desk, theirs) = (root.join("my-own-desk"), root.join("theirs"));
        std::fs::create_dir_all(&desk).unwrap();
        let file = |name: &str, body: &str| {
            let path = desk.join(name);
            std::fs::write(&path, body).unwrap();
            path
        };
        let (pdf, table, photo, gone) = (file("paper.pdf", "%PDF the paper"), file("S1.csv", "a,b\n1,2\n"), file("blot.png", "a blot"), file("later.png", "as it was"));
        // A library with other work in it.
        let mut store = Store::open(&root.join("mine")).unwrap();
        let paper = store.add_paper(Paper { title: "A paper".into(), doi: "10.1000/a".into(), notes: "my-secret-note".into(), tags: vec!["my-secret-tag".into()], ..Default::default() }).unwrap();
        store.add_paper(Paper { title: "my-secret-paper".into(), ..Default::default() }).unwrap();
        let held = store.import_file(&paper.id, &pdf, "fulltext").unwrap();
        let read = store.import_file(&paper.id, &table, "supplement").unwrap();
        store.import_file(&paper.id, &file("other.csv", "my-secret-table"), "supplement").unwrap();
        let from = |path: &Path| path.display().to_string();
        let tables = Auditing { id: "K1".into(), title: "A paper".into(), paper: paper.id.clone(), pdf: "paper.pdf".into(), pdf_from: from(&pdf), pages: 3, materials: vec![Material { file: read.id.clone(), name: "S1.csv".into(), from: from(&table), tables: 1, ..Default::default() }], leads: vec![Default::default()], ..Default::default() };
        let source = |name: &str, path: &Path| Source { name: name.into(), from: from(path), sum: sha256(&std::fs::read(path).unwrap()), ..Default::default() };
        let figures = Picturing {
            id: "G1".into(), title: "paper".into(), stage: Stage::Done, next: 9,
            sources: vec![source("paper.pdf", &pdf), source("blot.png", &photo), source("later.png", &gone)],
            figures: vec![Figure { id: 1, picture: "p1.png".into(), w: 10, h: 10, ..Default::default() }],
            panels: vec![Panel { id: 2, figure: 1, rect: [0, 0, 9, 9], ..Default::default() }],
            leads: vec![Lead { id: 1, kind: "within".into(), first: 2, second: 2, evidence: "lead-1.png".into(), cut: true, seen: true, ..Default::default() }, Lead { id: 2, evidence: "../../mine/library.json".into(), ..Default::default() }],
            operations: vec![crate::audit::marks::Operation { what: "draw".into(), figure: 1, panel: 2, ..Default::default() }],
            ..Default::default()
        };
        let folder = store.check_folder("G1");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, body) in [("p1.png", "a figure"), ("lead-1.png", "a lead"), ("leaf-3.png", "my-secret-page"), (KEPT, r#"{"done":[[2,2]]}"#)] { std::fs::write(folder.join(name), body).unwrap() }
        std::fs::write(&gone, "written to since").unwrap();

        let target = root.join("check.wispstudy");
        let handed = export(&store, Some(&tables), Some(&figures), "A paper", &target).unwrap();
        assert_eq!((handed.missing, handed.manifest.papers), (vec!["later.png".to_string()], 1));
        // This computer's files may be gone: what was packed stands by itself.
        std::fs::remove_dir_all(&desk).unwrap();
        let info = archive::import(&theirs, &target).unwrap();
        assert!(info.draft && info.name == "A paper");
        for words in ["my-secret", "my-own-desk"] { assert!(!says(&info.dir, words), "{words}") }

        let there = Store::open(&info.dir).unwrap();
        let (got, seen) = (there.auditings().unwrap().remove(0), there.picturings().unwrap().remove(0));
        let body = |path: &str| { assert!(Path::new(path).starts_with(&info.dir), "{path}"); std::fs::read_to_string(path).unwrap() };
        assert_eq!((body(&got.pdf_from), body(&got.materials[0].from)), ("%PDF the paper".into(), "a,b\n1,2\n".into()));
        assert_eq!((got.materials[0].file.as_str(), got.paper.as_str(), got.leads.len(), got.pages), (read.id.as_str(), paper.id.as_str(), 1, 3));
        assert_eq!(there.paper_files(&paper.id).unwrap().iter().map(|file| file.id.clone()).collect::<Vec<_>>(), vec![held.id, read.id]);
        // The PDF both modules read is there once, and is one file to both.
        assert_eq!((seen.sources[0].from.as_str(), body(&seen.sources[1].from), seen.sources[2].from.as_str()), (got.pdf_from.as_str(), "a blot".into(), ""));
        assert!(seen.sources[1].from.ends_with("blot.png"));
        assert_eq!((seen.stage, &seen.panels, &seen.operations, seen.leads[0].cut), (Stage::Done, &figures.panels, &figures.operations, true));
        assert_eq!((seen.leads[0].evidence.as_str(), seen.leads[1].evidence.as_str()), ("lead-1.png", ""));
        let place = there.check_folder("G1");
        assert_eq!((std::fs::read_to_string(place.join("p1.png")).unwrap(), std::fs::read_to_string(place.join("lead-1.png")).unwrap()), ("a figure".into(), "a lead".into()));
        assert_eq!(serde_json::from_slice::<Kept>(&std::fs::read(place.join(KEPT)).unwrap()).unwrap().done.len(), 1);

        // Handed on from there it is as whole; a check of figures alone needs no paper.
        let again = root.join("again.wispstudy");
        assert_eq!(export(&there, None, Some(&seen), "Again", &again).unwrap().manifest.papers, 0);
        let last = archive::import(&root.join("third"), &again).unwrap();
        let last = Store::open(&last.dir).unwrap().picturings().unwrap().remove(0);
        assert_eq!((std::fs::read_to_string(&last.sources[0].from).unwrap(), std::fs::read_to_string(&last.sources[1].from).unwrap()), ("%PDF the paper".into(), "a blot".into()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
