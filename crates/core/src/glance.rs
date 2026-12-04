//! A PDF only looked at (#514). A file handed over from outside that no library holds is read in a conversation made
//! for it, with a copy of the file in it (`create_draft`): marks, questions and the place read at need somewhere to be.
//! As the system's PDF reader the app would fill 最近对话 and the disk with invoices and forms that way. So the
//! conversation says of itself what it was made from (`Glance`, in its `library.json`), and once it is left with
//! nothing done in it, it goes, folder and copy.
//!
//! This is taken away for good, not into `removed/`, so `untouched` says yes only to what it knows: one paper, as the app
//! made it; the file it came from still there with the same bytes; and in the database rows only of what the app writes
//! by itself (`OURS`). A row in any other table, one added by a later build among them, is something done, and the
//! conversation stays like any other. `remove` deletes the files it names one by one and nothing else.

use crate::libraries::{self, LibraryInfo};
use crate::store::{DB_FILE, Store};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// What a conversation was when it was made of a file to be read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Glance {
    /// The file handed over: the copy is let go only while this one is there, the same.
    pub source: PathBuf,
    /// The name the conversation was given: another one is the person's.
    pub name: String,
    /// Its paper as the app wrote it (`print`).
    pub paper: String,
}

/// The tables the app writes as it opens and reads a file: the paper and its file (looked at one by one), the text
/// read off it and sorted, where it was read to, and the change records of those rows (which name what they are of).
/// Everything else is written because the person did something.
const OURS: [&str; 13] = ["papers", "paper_identifiers", "resources", "fulltext_text", "sentences", "structures", "reading_places", "members", "changes", "change_queue", "paper_views", "sqlite_sequence", "sqlite_stat1"];

/// A paper's record as a word, without what moves by itself: the state of its text and when it was last written.
fn print(store: &Store) -> Option<String> {
    let papers = store.papers_with_inbox().ok()?;
    let [paper] = papers.as_slice() else { return None };
    let paper = crate::model::Paper { fulltext: String::new(), updated_at: String::new(), ..paper.clone() };
    Some(Sha256::digest(serde_json::to_string(&paper).ok()?).iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A conversation just made of `source` says so, and what it is like with nothing done in it. Said again after the app
/// itself filled the record (the DOI's lookup), by whoever found it `untouched` before that.
pub fn mark(info: &mut LibraryInfo, store: &Store, source: &Path) -> Result<()> {
    let paper = print(store).context("这次对话里不是正好一篇文献。")?;
    info.glance = Some(Glance { source: source.to_path_buf(), name: info.name.clone(), paper });
    libraries::save(info)
}

/// It is to stay, whatever else: something was done that leaves no row (its file shown in the folder, opened elsewhere).
pub fn keep(info: &mut LibraryInfo) -> Result<()> {
    if info.glance.take().is_none() { return Ok(()) }
    libraries::save(info)
}

/// Whether nothing was done in a conversation made of a file to be read, and the file is still the person's. Anything that
/// cannot be told is a no.
pub fn untouched(info: &LibraryInfo, store: &Store) -> bool {
    still(info, store).unwrap_or(false)
}

fn still(info: &LibraryInfo, store: &Store) -> Result<bool> {
    let Some(glance) = info.glance.as_ref().filter(|_| info.draft) else { return Ok(false) };
    // Its description as it was made: no other name, no topic, no goal, no colour of a tag.
    let made = LibraryInfo { id: info.id.clone(), name: glance.name.clone(), color: "blue".into(), created_at: info.created_at.clone(), opened_at: info.opened_at.clone(), draft: true, glance: info.glance.clone(), dir: info.dir.clone(), paper_count: info.paper_count, ..Default::default() };
    if *info != made || print(store).as_ref() != Some(&glance.paper) { return Ok(false) }
    let mut tables = store.db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let tables = tables.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    for table in tables.iter().filter(|table| !OURS.contains(&table.as_str())) {
        if store.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM \"{table}\")"), [], |row| row.get::<_, bool>(0))? { return Ok(false) }
    }
    // Something written and taken away again leaves no row of its own, and the record of it.
    for table in ["changes", "change_queue"] {
        if store.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE entity NOT IN ('paper', 'file'))"), [], |row| row.get::<_, bool>(0))? { return Ok(false) }
    }
    // One file, as it was handed over, and that one still where it was.
    let files = store.list_files()?;
    let [file] = files.as_slice() else { return Ok(false) };
    let (copy, source) = (store.file_path(file), &glance.source);
    if !file.note.is_empty() || source.canonicalize()?.starts_with(info.dir.canonicalize()?) { return Ok(false) }
    Ok(std::fs::metadata(&copy)?.len() == std::fs::metadata(source)?.len() && crate::store::file_hash(&copy)? == crate::store::file_hash(source)?)
}

/// Whether the paper was worked on, not only looked at: something asked, marked, cut out, kept or noted, a tag or a star.
/// What the app did by itself, or a file only moved since, says nothing of that.
pub fn worked(store: &Store) -> bool {
    let holds = |sql: &str| store.db.query_row(&format!("SELECT EXISTS({sql})"), [], |row| row.get::<_, bool>(0)).unwrap_or(false);
    holds("SELECT 1 FROM conversations WHERE questions > 0")
        || ["pdf_annotations", "pdf_shapes", "pdf_cuts", "pdf_texts", "figures", "excerpts"].iter().any(|table| holds(&format!("SELECT 1 FROM {table}")))
        || store.papers_with_inbox().is_ok_and(|papers| papers.iter().any(|paper| !paper.notes.trim().is_empty() || !paper.tags.is_empty() || paper.starred))
}

/// The conversation's folder goes: its description, its database, the copy of the file and the folders they were in, each by
/// name. Called with what `untouched` said yes to, its store closed. A folder that holds anything else is left whole.
pub fn remove(root: &Path, info: &LibraryInfo) -> Result<()> {
    if !info.draft || (info.glance.is_none() && !info.blank) || info.dir.parent() != Some(root) || std::fs::symlink_metadata(&info.dir)?.file_type().is_symlink() { bail!("这不是为读一个文件建的对话。") }
    let ours = |name: &str| name == libraries::INFO_FILE || name == ".DS_Store" || name.strip_prefix(DB_FILE).is_some_and(|tail| ["", "-wal", "-shm", "-journal"].contains(&tail));
    let mut files = vec![];
    for entry in std::fs::read_dir(&info.dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.file_type()?.is_file() && ours(&name) { files.push(entry.path()); continue }
        if name != "papers" || !entry.file_type()?.is_dir() { bail!("{} 里有别的文件，没有动它。", info.dir.display()) }
        let inside = std::fs::read_dir(entry.path())?.collect::<std::io::Result<Vec<_>>>()?;
        if inside.iter().filter(|one| one.file_name() != ".DS_Store").count() > 1 || inside.iter().any(|one| !one.file_type().is_ok_and(|kind| kind.is_file())) { bail!("{} 里有别的文件，没有动它。", info.dir.display()) }
        files.extend(inside.into_iter().map(|one| one.path()));
    }
    // Out of sight first, in one step: where a file of it is still open (Windows) that fails and all of it stays.
    let aside = root.join(format!(".{}", info.id));
    std::fs::rename(&info.dir, &aside).with_context(|| format!("无法移动 {}", info.dir.display()))?;
    // The description first: what is left if a file will not go is no library any more.
    files.sort_by_key(|path| path.file_name().is_none_or(|name| name != libraries::INFO_FILE));
    for file in files {
        if let Ok(inside) = file.strip_prefix(&info.dir) { std::fs::remove_file(aside.join(inside))? }
    }
    let _ = std::fs::remove_dir(aside.join("papers"));
    std::fs::remove_dir(&aside)?;
    Ok(())
}

/// Whether a conversation made before anything was put in it (`LibraryInfo::blank`) still holds nothing: no row in any
/// table but the app's own. Anything that cannot be told is a no. It then goes as one only looked at does (`remove`).
pub fn blank(info: &LibraryInfo, store: &Store) -> bool {
    let empty = || -> Result<bool> {
        let mut tables = store.db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let tables = tables.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        for table in tables.iter().filter(|table| !["members", "sqlite_sequence", "sqlite_stat1"].contains(&table.as_str())) {
            if store.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM \"{table}\")"), [], |row| row.get::<_, bool>(0))? { return Ok(false) }
        }
        Ok(true)
    };
    info.draft && info.blank && empty().unwrap_or(false)
}

/// At a start: the conversations a file was read in when the app ended, and nothing done, and those nothing was ever
/// put in. Whatever cannot be told or taken away stays. How many went.
pub fn sweep(root: &Path) -> usize {
    libraries::list(root).into_iter().filter(|info| info.draft && (info.glance.is_some() || info.blank)).filter(|info| {
        let untouched = Store::open(&info.dir).is_ok_and(|store| untouched(info, &store) || blank(info, &store));
        untouched && remove(root, info).is_ok()
    }).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paper;

    struct Desk {
        root: PathBuf,
        source: PathBuf,
    }

    impl Desk {
        fn new(name: &str) -> Desk {
            let base = std::env::temp_dir().join(format!("wisp-glance-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let root = base.join("WispStudy");
            std::fs::create_dir_all(&root).unwrap();
            let source = base.join("发票.pdf");
            std::fs::write(&source, crate::shrink::tests::paper(60, 40, false, false)).unwrap();
            Desk { root, source }
        }

        /// A file opened to be read, as the window does it: the conversation, its paper, the file, the text read off it
        /// and the place it was read to.
        fn read(&self) -> (LibraryInfo, Store, Paper) {
            let mut info = libraries::create_draft(&self.root, "发票").unwrap();
            let mut store = Store::open(&info.dir).unwrap();
            let mut paper = Paper { title: "发票".into(), source: "PDF 导入".into(), ..Default::default() };
            store.save_paper(&mut paper).unwrap();
            let file = store.import_file(&paper.id, &self.source, "fulltext").unwrap();
            store.save_fulltext_pages(&file.id, &Ok(vec!["Roots grow toward water.".into()])).unwrap();
            store.save_reading_places(&[(file.id.clone(), (0, 120.))]).unwrap();
            mark(&mut info, &store, &self.source).unwrap();
            (info, store, paper)
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.root.parent().unwrap());
        }
    }

    #[test]
    fn one_only_looked_at_goes_and_its_file_stays() {
        let desk = Desk::new("goes");
        let (info, store, _) = desk.read();
        // As it is read from the disk again, too.
        assert!(untouched(&info, &store));
        let again = libraries::list(&desk.root).remove(0);
        assert!(untouched(&again, &store));
        drop(store);
        assert_eq!(sweep(&desk.root), 1);
        assert!(libraries::list(&desk.root).is_empty() && std::fs::read_dir(&desk.root).unwrap().count() == 0);
        assert!(desk.source.exists());
    }

    #[test]
    fn what_a_lookup_filled_in_is_not_something_done() {
        let desk = Desk::new("lookup");
        let (mut info, mut store, mut paper) = desk.read();
        (paper.title, paper.doi, paper.year) = ("Roots and water".into(), "10.1234/x".into(), Some(2020));
        store.save_paper(&mut paper).unwrap();
        // The app's own writing looks like a person's until it is said to be the app's.
        assert!(!untouched(&info, &store));
        info.name = "Roots and water".into();
        mark(&mut info, &store, &desk.source).unwrap();
        assert!(untouched(&info, &store));
    }

    /// Each of these is something done, and the conversation stays.
    #[test]
    fn anything_done_keeps_it() {
        type Deed = (&'static str, fn(&mut LibraryInfo, &mut Store, &mut Paper));
        let deeds: [Deed; 13] = [
            ("a note", |_, store, paper| { paper.notes = "看过".into(); store.save_paper(paper).unwrap() }),
            ("a tag", |_, store, paper| { paper.tags = vec!["发票".into()]; store.save_paper(paper).unwrap() }),
            ("a star", |_, store, paper| { paper.starred = true; store.save_paper(paper).unwrap() }),
            ("a reading state", |_, store, paper| { paper.reading = "read".into(); store.save_paper(paper).unwrap() }),
            ("another title", |_, store, paper| { paper.title = "十一月的发票".into(); store.save_paper(paper).unwrap() }),
            ("a field", |_, store, _| { store.db.execute("INSERT INTO field_defs(id, name) VALUES ('F-1', '金额')", []).unwrap(); }),
            ("a question", |_, store, _| { store.db.execute("INSERT INTO conversations(id, created_at, updated_at) VALUES ('C-1', '', '')", []).unwrap(); }),
            ("a mark", |_, store, paper| { let file = store.list_files().unwrap().remove(0); store.add_pdf_shape(&paper.id, &file.id, 1, crate::annotation::Kind::Box, [10., 10., 90., 90.], "").unwrap(); }),
            ("a manuscript", |_, store, _| { store.create_piece("", "zh").unwrap(); }),
            ("a translation", |_, store, _| { store.db.execute("INSERT INTO translations(cache_key, translated_text, created_at) VALUES ('k', '根', '')", []).unwrap(); }),
            ("the trash", |_, store, paper| store.trash_paper(&paper.id).unwrap()),
            ("a name", |info, _, _| info.name = "报销".into()),
            ("a library made of it", |info, _, _| { let name = info.name.clone(); libraries::promote(info, &name, "", "blue").unwrap() }),
        ];
        for (n, (what, deed)) in deeds.into_iter().enumerate() {
            let desk = Desk::new(&format!("deed{n}"));
            let (mut info, mut store, mut paper) = desk.read();
            deed(&mut info, &mut store, &mut paper);
            assert!(!untouched(&info, &store), "{what}");
            libraries::save(&info).unwrap();
            drop(store);
            assert_eq!(sweep(&desk.root), 0, "{what}");
            assert!(info.dir.is_dir(), "{what}");
        }
    }

    /// What 收进文献库 is offered for once the PDF is left.
    #[test]
    fn asked_marked_or_noted_is_worked_on() {
        let desk = Desk::new("worked");
        let (_, mut store, mut paper) = desk.read();
        assert!(!worked(&store));
        // A conversation opened and nothing asked in it, and a title put right, are not.
        store.db.execute("INSERT INTO conversations(id, created_at, updated_at) VALUES ('C-1', '', '')", []).unwrap();
        paper.title = "十一月的发票".into();
        store.save_paper(&mut paper).unwrap();
        assert!(!worked(&store));
        store.db.execute("UPDATE conversations SET questions = 1", []).unwrap();
        assert!(worked(&store));
        store.db.execute("DELETE FROM conversations", []).unwrap();
        let file = store.list_files().unwrap().remove(0);
        store.add_pdf_shape(&paper.id, &file.id, 1, crate::annotation::Kind::Box, [10., 10., 90., 90.], "").unwrap();
        assert!(worked(&store));
        store.db.execute("DELETE FROM pdf_shapes", []).unwrap();
        paper.notes = "看过".into();
        store.save_paper(&mut paper).unwrap();
        assert!(worked(&store));
    }

    /// A table a later build adds is something done as soon as it holds a row.
    #[test]
    fn a_row_nobody_here_knows_keeps_it() {
        let desk = Desk::new("later");
        let (info, store, _) = desk.read();
        store.db.execute_batch("CREATE TABLE later (id TEXT)").unwrap();
        assert!(untouched(&info, &store));
        store.db.execute("INSERT INTO later VALUES ('x')", []).unwrap();
        assert!(!untouched(&info, &store));
    }

    #[test]
    fn the_copy_stays_when_it_is_the_only_one() {
        let desk = Desk::new("only");
        let (info, store, _) = desk.read();
        let kept = std::fs::read(&desk.source).unwrap();
        // Written over since, moved, and the copy itself named as its source.
        std::fs::write(&desk.source, b"another").unwrap();
        assert!(!untouched(&info, &store));
        std::fs::remove_file(&desk.source).unwrap();
        assert!(!untouched(&info, &store));
        std::fs::write(&desk.source, kept).unwrap();
        assert!(untouched(&info, &store));
        let mut own = info.clone();
        let copy = store.file_path(&store.list_files().unwrap()[0]);
        if let Some(glance) = own.glance.as_mut() { glance.source = copy }
        assert!(!untouched(&own, &store));
        // Said to stay.
        let mut said = info.clone();
        keep(&mut said).unwrap();
        assert!(!untouched(&said, &store));
    }

    #[test]
    fn a_folder_with_something_else_in_it_is_left_whole() {
        let desk = Desk::new("else");
        for (n, other) in ["notes.txt", "papers/second.pdf"].into_iter().enumerate() {
            let (info, store, _) = desk.read();
            drop(store);
            let before = std::fs::read_dir(&info.dir).unwrap().count();
            std::fs::write(info.dir.join(other), b"x").unwrap();
            assert!(remove(&desk.root, &info).is_err(), "{other}");
            assert_eq!(std::fs::read_dir(&info.dir).unwrap().count(), before + usize::from(n == 0));
            assert!(info.dir.join(libraries::INFO_FILE).is_file());
        }
        // Nor one that is no such conversation, or not under this root.
        let library = libraries::create(&desk.root, "根", "", "blue").unwrap();
        assert!(remove(&desk.root, &library).is_err() && library.dir.is_dir());
        let (info, store, _) = desk.read();
        drop(store);
        assert!(remove(desk.root.parent().unwrap(), &info).is_err() && info.dir.is_dir());
    }

    #[test]
    fn a_conversation_nothing_was_put_in_goes_and_any_other_stays() {
        let desk = Desk::new("blank");
        let make = |mark: bool| {
            let mut info = libraries::create_draft(&desk.root, "").unwrap();
            info.blank = mark;
            libraries::save(&info).unwrap();
            info
        };
        let (empty, used, other) = (make(true), make(true), make(false));
        Store::open(&used.dir).unwrap().save_paper(&mut Paper { title: "T".into(), ..Default::default() }).unwrap();
        let open = |info: &LibraryInfo| Store::open(&info.dir).unwrap();
        assert_eq!((blank(&empty, &open(&empty)), blank(&used, &open(&used)), blank(&other, &open(&other))), (true, false, false));
        assert_eq!(sweep(&desk.root), 1);
        assert!(!empty.dir.exists() && used.dir.exists() && other.dir.exists() && remove(&desk.root, &other).is_err());
        let _ = std::fs::remove_dir_all(desk.root.parent().unwrap());
    }
}
