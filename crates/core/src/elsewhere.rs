//! The PDFs other libraries hold of papers this one has without: a library just begun from a search or a
//! reference list names papers whose files are on the disk already, in the libraries made before it. `pdfs` finds
//! them, `Store::take_pdf` brings one here: the full text's file and what was read of it, not the paper's record,
//! marks or notes there (that is 复制到文献库, `transfer`). The bytes are not written a second time where the disk
//! can share them (`store::copy_shared`). Nothing is taken until the person says so, and nothing is asked of the network.

use crate::libraries::LibraryInfo;
use crate::model::*;
use crate::store::{Store, copy_shared, existing_paper};
use crate::transfer::{put, put_by_file, rows, text};
use anyhow::{Result, anyhow, bail};
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params};
use std::path::{MAIN_SEPARATOR_STR, PathBuf};

/// A PDF another library holds of a paper of this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    /// The paper here.
    pub paper: String,
    /// The library holding its PDF, and the file there.
    pub library: String,
    pub file: String,
}

/// Whether a paper of the list has no full text stored.
pub fn lacking(paper: &Paper) -> bool {
    !matches!(paper.fulltext.as_str(), "stored" | "textless")
}

/// For each of `wanted` (papers of the library `here` without a PDF), the first library of `shelf` that holds one. A
/// library that cannot be opened is passed over. Each is read on a connection of its own.
pub fn pdfs(shelf: &[LibraryInfo], here: &str, wanted: &[Paper]) -> Vec<Elsewhere> {
    let mut found = vec![];
    let mut left: Vec<&Paper> = wanted.iter().collect();
    for info in shelf.iter().filter(|info| info.id != here) {
        if left.is_empty() { break }
        let Ok(store) = Store::open(&info.dir) else { continue };
        left.retain(|paper| match store.pdf_of(paper) {
            Ok(Some(file)) => {
                found.push(Elsewhere { paper: paper.id.clone(), library: info.id.clone(), file });
                false
            }
            _ => true,
        });
    }
    found
}

impl Store {
    /// The paper here that `paper`, a record of another library or of a database, is. It is known as an import knows
    /// one held already (DOI, PMID, then title), except that a title alone does not join two papers years apart: an
    /// editorial or a yearly report is called the same every time, and another paper's text would be worse than none.
    /// One in the trash here is not held.
    pub(crate) fn holds(&self, paper: &Paper) -> Result<Option<String>> {
        let mut paper = paper.clone();
        // A database writes a DOI as it likes; here it is written one way.
        paper.normalize();
        let Some(held) = existing_paper(&self.db, &paper)? else { return Ok(None) };
        if self.in_trash(&held)? { return Ok(None) }
        let theirs = self.get_paper(&held)?;
        let numbered = (!paper.doi.is_empty() && paper.doi == theirs.doi) || (!paper.pmid.is_empty() && paper.pmid == theirs.pmid);
        // A year apart is an article online first and in its issue.
        Ok((numbered || !matches!((paper.year, theirs.year), (Some(a), Some(b)) if a.abs_diff(b) > 1)).then_some(held))
    }

    /// The PDF this library holds of `paper`, a paper of another library: the first of its full texts whose file is there.
    fn pdf_of(&self, paper: &Paper) -> Result<Option<String>> {
        let Some(held) = self.holds(paper)? else { return Ok(None) };
        Ok(self.paper_files(&held)?.into_iter().find(|file| file.kind == "fulltext" && file.format == "pdf" && self.file_path(file).is_file()).map(|file| file.id))
    }

    /// Give the paper `id` of this library the PDF `file` of `from`, with its text, parts, recognised pages and where
    /// it was fetched from: nothing has to be read again. The place it was read to stays there, as do the marks on it.
    /// False when the paper got a full text of its own meanwhile, which stays the only one.
    pub fn take_pdf(&mut self, id: &str, from: &Store, file: &str) -> Result<bool> {
        self.db.query_row("SELECT 1 FROM papers WHERE id = ?1", [id], |_| Ok(())).optional()?.ok_or_else(|| anyhow!("文献不存在：{id}"))?;
        let stored = "SELECT 1 FROM resources WHERE paper_id = ?1 AND resource_type = 'fulltext'";
        if self.db.query_row(stored, [id], |_| Ok(())).optional()?.is_some() { return Ok(false) }
        let (names, mut found) = rows(&from.db, "resources", "id", file)?;
        let Some(mut row) = found.pop() else { bail!("那个文献库里已经没有这个文件。") };
        let new = new_id("R");
        let relative = format!("papers/{new}.pdf");
        let source: PathBuf = from.root().join(text(&names, &row, "local_path").replace('/', MAIN_SEPARATOR_STR));
        let target = self.root().join(&relative);
        std::fs::create_dir_all(self.root().join("papers"))?;
        copy_shared(&source, &target).map_err(|err| anyhow!("无法复制文件「{}」：{err}", text(&names, &row, "title")))?;
        for (name, value) in names.iter().zip(row.iter_mut()) {
            match name.as_str() {
                "id" => *value = Value::Text(new.clone()),
                "paper_id" => *value = Value::Text(id.into()),
                "local_path" => *value = Value::Text(relative.clone()),
                "added_at" => *value = Value::Text(crate::time::now_iso()),
                // What was written about the file there is that library's.
                "note" => *value = Value::Text(String::new()),
                _ => {}
            }
        }
        let written = (|| -> Result<bool> {
            let tx = self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            // Asked again where nobody else can write: a search for open full texts may have brought one.
            if tx.query_row(stored, params![id], |_| Ok(())).optional()?.is_some() { return Ok(false) }
            put(&tx, "resources", &names, vec![row], false, |_, _| {})?;
            put_by_file(&from.db, &tx, file, &new)?;
            tx.execute("DELETE FROM reading_places WHERE resource_id = ?1", [&new])?;
            tx.commit()?;
            Ok(true)
        })();
        if !matches!(written, Ok(true)) { let _ = std::fs::remove_file(&target); }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries;

    fn library(root: &std::path::Path, name: &str) -> (LibraryInfo, Store) {
        let info = libraries::create(root, name, "", "blue").unwrap();
        let store = Store::open(&info.dir).unwrap();
        (info, store)
    }

    fn paper(title: &str, doi: &str, year: i32) -> Paper {
        Paper { title: title.into(), doi: doi.into(), year: Some(year), ..Default::default() }
    }

    /// `paper` in `store` with a PDF of its own, read.
    fn with_pdf(store: &mut Store, root: &std::path::Path, paper: Paper) -> (String, PaperFile) {
        let path = root.join("main.pdf");
        std::fs::write(&path, format!("%PDF {}", paper.title)).unwrap();
        let id = store.add_paper(paper).unwrap().id;
        let file = store.import_file(&id, &path, "fulltext").unwrap();
        store.save_fulltext_pages(&file.id, &Ok(vec!["Root hairs grow.".into()])).unwrap();
        (id, file)
    }

    fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wisp-elsewhere-{name}-{}", new_id("T")));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_new_library_is_told_which_pdfs_the_others_hold() {
        let root = temp("found");
        let (old, mut theirs) = library(&root, "根毛");
        let (_, hairs) = with_pdf(&mut theirs, &root, paper("Root hairs", "10.1234/hairs", 2020));
        let (_, untitled) = with_pdf(&mut theirs, &root, paper("Auxin in the root tip", "", 2021));
        with_pdf(&mut theirs, &root, paper("Editorial", "", 2012));
        let (binned, _) = with_pdf(&mut theirs, &root, paper("Binned", "10.1234/binned", 2020));
        theirs.trash_paper(&binned).unwrap();
        let (_, lost) = with_pdf(&mut theirs, &root, paper("Lost", "10.1234/lost", 2020));
        std::fs::remove_file(theirs.file_path(&lost)).unwrap();
        theirs.add_paper(paper("Only a record", "10.1234/record", 2020)).unwrap();
        let (new, mut ours) = library(&root, "新课题");
        let mut ids = vec![];
        for one in [paper("Root hairs, as the preprint was called", "10.1234/hairs", 2019), paper("Auxin in the root tip.", "10.1234/auxin", 2022), paper("Editorial", "", 2024), paper("Binned", "10.1234/binned", 2020), paper("Lost", "10.1234/lost", 2020), paper("Only a record", "10.1234/record", 2020), paper("Nowhere", "10.1234/nowhere", 2020)] {
            ids.push(ours.add_paper(one).unwrap().id);
        }
        let wanted: Vec<Paper> = ours.list_papers().unwrap().into_iter().filter(lacking).collect();
        assert_eq!(wanted.len(), 7);
        let shelf = libraries::shelved(&root);
        let mut found = pdfs(&shelf, &new.id, &wanted);
        found.sort_by_key(|one| ids.iter().position(|id| *id == one.paper));
        let at = |paper: &String, file: &PaperFile| Elsewhere { paper: paper.clone(), library: old.id.clone(), file: file.id.clone() };
        // By its DOI whatever it is called, by its title where one side has no DOI. Not the editorial of another year,
        // the one in the trash, the one whose file is gone, nor one without a PDF there either.
        assert_eq!(found, [at(&ids[0], &hairs), at(&ids[1], &untitled)]);
        // The library asking is not asked.
        assert!(pdfs(&shelf, &old.id, &wanted).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_pdf_taken_comes_with_its_text_and_stays_where_it_was() {
        let root = temp("taken");
        let (_, mut theirs) = library(&root, "根毛");
        let (_, file) = with_pdf(&mut theirs, &root, paper("Root hairs", "10.1234/hairs", 2020));
        theirs.set_file_note(&file.id, "their own").unwrap();
        theirs.save_reading_places(&[(file.id.clone(), (3, 0.5))]).unwrap();
        let (_, mut ours) = library(&root, "新课题");
        let id = ours.add_paper(Paper { tags: vec!["ours".into()], ..paper("Root hairs", "10.1234/hairs", 2020) }).unwrap().id;
        assert!(ours.take_pdf(&id, &theirs, &file.id).unwrap());
        let files = ours.paper_files(&id).unwrap();
        assert_eq!((files.len(), files[0].kind.as_str(), files[0].title.as_str(), files[0].note.as_str()), (1, "fulltext", "main.pdf", ""));
        assert_ne!(files[0].id, file.id);
        assert_eq!(std::fs::read(ours.file_path(&files[0])).unwrap(), std::fs::read(theirs.file_path(&file)).unwrap());
        assert_eq!(ours.paper_pages(&id).unwrap(), Some(vec!["Root hairs grow.".to_string()]));
        assert!(!ours.needs_structure(&files[0].id).unwrap());
        assert!(ours.reading_places().unwrap().is_empty() && !theirs.reading_places().unwrap().is_empty());
        let paper = ours.get_paper(&id).unwrap();
        assert_eq!((paper.fulltext.as_str(), paper.tags.as_slice()), ("stored", ["ours".to_string()].as_slice()));
        // A second time, or after another PDF came in meanwhile: the one there stays alone, and no file is left over.
        assert!(!ours.take_pdf(&id, &theirs, &file.id).unwrap());
        assert_eq!(std::fs::read_dir(ours.root().join("papers")).unwrap().count(), 1);
        // The other library may go, once it is closed (Windows removes no folder with a database open in it): the file here is this one's.
        let their_folder = theirs.root().to_path_buf();
        drop(theirs);
        std::fs::remove_dir_all(their_folder).unwrap();
        assert!(ours.file_path(&files[0]).is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_gone_meanwhile_leaves_the_paper_as_it_was() {
        let root = temp("gone");
        let (_, mut theirs) = library(&root, "根毛");
        let (_, file) = with_pdf(&mut theirs, &root, paper("Root hairs", "10.1234/hairs", 2020));
        let (_, mut ours) = library(&root, "新课题");
        let id = ours.add_paper(paper("Root hairs", "10.1234/hairs", 2020)).unwrap().id;
        std::fs::remove_file(theirs.file_path(&file)).unwrap();
        assert!(ours.take_pdf(&id, &theirs, &file.id).unwrap_err().to_string().contains("无法复制文件「main.pdf」"));
        assert!(ours.take_pdf(&id, &theirs, "R-none").is_err());
        assert!(ours.paper_files(&id).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}
