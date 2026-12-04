//! 引文核查: a sentence of a paper held against what the works it cites say. The person selects the sentence in the PDF
//! (`citeref::Cited::selected` reads what it cites); each work is taken into the library unless it is there, and its full
//! text looked for. Where none is to be had the check waits for the person to bring the PDF, for days if need be, so it
//! is kept in the library. Once the texts are there the assistant is asked (`Check::question`, the command `NAME`), with
//! the works cited handed over whole (`ai::Scope::Cited`).
//!
//! What stands here is the record and where each work stands; the looking up is `tools::add_reference`'s, the waiting and
//! the asking the window's (`cite_check.rs` there).

use crate::model::{Paper, new_id};
use crate::reflist::{self, Entry};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// The command the assistant is asked with (`ai::SLASH`).
pub const NAME: &str = "citecheck";
/// The most works one check takes in: a selection that cites more is of more than a sentence.
pub const MOST: usize = 20;

pub(crate) const SCHEMA: &str = r#"
-- 引文核查 under way (`citecheck`): those whose question is not asked yet. `body` is the record as JSON.
CREATE TABLE IF NOT EXISTS cite_checks (
    id TEXT PRIMARY KEY NOT NULL,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL
);
"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    pub id: String,
    /// The paper the sentence stands in, and the 1-based page it begins on.
    pub paper: String,
    pub page: usize,
    /// As it reads, its numbers in square brackets.
    pub sentence: String,
    pub refs: Vec<Ref>,
}

/// A work the sentence cites.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ref {
    /// The number it is cited by; none where the paper cites by author and year.
    pub number: Option<u32>,
    /// Its entry as the paper's list writes it; empty when it could not be cut out of the list.
    pub entry: String,
    /// The paper of the library it was found to be; empty until it was looked up.
    pub paper: String,
    /// It was looked up, and an open full text looked for: not done again by itself.
    pub looked: bool,
    /// Why nothing came of that.
    pub reason: String,
}

/// Where a work stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its entry could not be cut out of the paper's list: there is nothing to look it up by.
    Unlisted,
    /// To be looked up.
    Due,
    Working,
    /// Looked up, and not in the library: no record of it, or it is in the trash.
    Missing,
    /// In the library without a full text: the person's to bring.
    NoText,
    /// Its file gave no text.
    Unreadable,
    /// Its file is being read.
    Reading,
    Ready,
}

impl State {
    /// It goes on by itself.
    pub fn moving(self) -> bool {
        matches!(self, State::Due | State::Working | State::Reading)
    }

    /// The person can do something about it.
    pub fn wants(self) -> bool {
        matches!(self, State::Missing | State::NoText | State::Unreadable)
    }
}

/// The paper of `papers` each work is: the one it was found to be, else the one its entry names.
pub fn held<'a>(refs: &[Ref], papers: &'a [Paper]) -> Vec<Option<&'a Paper>> {
    let entries: Vec<Entry> = refs.iter().map(|cited| Entry { text: cited.entry.clone(), doi: crate::lookup::find_doi(&cited.entry).unwrap_or_default(), ..Default::default() }).collect();
    let of = |id: &str| papers.iter().find(|paper| !id.is_empty() && paper.id == id);
    refs.iter().zip(reflist::holding(&entries, papers)).map(|(cited, named)| of(&cited.paper).or_else(|| of(&named?))).collect()
}

impl Ref {
    /// `working`: it is being looked up; `reading`: the text of its file is being read.
    pub fn state(&self, held: Option<&Paper>, working: bool, reading: bool) -> State {
        match held {
            _ if working => State::Working,
            Some(_) if reading => State::Reading,
            Some(paper) if paper.fulltext == "stored" => State::Ready,
            Some(paper) if paper.fulltext == "textless" => State::Unreadable,
            _ if !self.looked && !self.entry.is_empty() => State::Due,
            Some(_) => State::NoText,
            None if self.entry.is_empty() => State::Unlisted,
            None => State::Missing,
        }
    }
}

/// Whether nothing is to be waited for: every work that can be had has its text. One that cannot be looked up is no
/// reason to wait, unless there is no other.
pub fn ready(states: &[State]) -> bool {
    states.contains(&State::Ready) && states.iter().all(|state| matches!(state, State::Ready | State::Unlisted))
}

impl Check {
    /// The question as the person's box would have it: where the sentence stands, the sentence, and each work by its
    /// number. `citing` names the paper it stands in and `works` each of `refs` that is in the library, as `@` names them.
    pub fn question(&self, citing: &str, works: &[Option<String>], english: bool) -> String {
        let ask = if english { format!("Check the citations of this sentence from {citing}, page {}:", self.page) } else { format!("核查 {citing} 第 {} 页这句话的引用：", self.page) };
        let quoted = |text: &str| if english { format!("“{}”", text.replace(['“', '”'], "\"")) } else { format!("“{}”", text.replace(['“', '”'], "'")) };
        let refs = self.refs.iter().enumerate().map(|(at, cited)| {
            let number = cited.number.map_or(String::new(), |number| format!("[{number}] "));
            match works.get(at).and_then(Option::as_ref) {
                Some(named) => format!("{number}{named}"),
                None if cited.entry.is_empty() => format!("{number}{}", if english { "(not read off the reference list)" } else { "（参考文献表里没有认出这一条）" }),
                None => format!("{number}{}{}", quoted(&cited.entry), if english { " (not in the library)" } else { "（不在文献库里）" }),
            }
        });
        format!("/{NAME} {ask}\n\n{}\n\n{}", quoted(&self.sentence), refs.collect::<Vec<_>>().join("\n"))
    }
}

impl Store {
    /// The checks that wait, the newest first.
    pub fn cite_checks(&self) -> Result<Vec<Check>> {
        let mut stmt = self.db.prepare("SELECT body FROM cite_checks WHERE paper_id NOT IN (SELECT paper_id FROM trashed_papers) ORDER BY created_at DESC, rowid DESC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    /// Keep a check, under an id of its own when it has none. Those of the same sentence before it go.
    pub fn save_cite_check(&mut self, check: &mut Check) -> Result<()> {
        if check.id.is_empty() {
            for had in self.cite_checks()?.iter().filter(|had| had.paper == check.paper && had.page == check.page && had.sentence == check.sentence) { self.drop_cite_check(&had.id)? }
            check.id = new_id("CK");
        }
        self.db.execute(
            "INSERT INTO cite_checks(id, paper_id, body, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
            params![check.id, check.paper, serde_json::to_string(check)?, now_iso()],
        )?;
        Ok(())
    }

    pub fn drop_cite_check(&mut self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM cite_checks WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, title: &str, fulltext: &str) -> Paper {
        Paper { id: id.into(), title: title.into(), fulltext: fulltext.into(), ..Default::default() }
    }

    fn of<'a>(cited: &Ref, papers: &'a [Paper]) -> Option<&'a Paper> {
        held(std::slice::from_ref(cited), papers).pop().flatten()
    }

    #[test]
    fn a_work_goes_from_its_entry_to_its_text() {
        let mut cited = Ref { number: Some(6), entry: "Shaw, R. A root atlas of rice and maize. Mol. Plant 14, 384–394 (2021).".into(), ..Default::default() };
        assert_eq!(cited.state(of(&cited, &[]), false, false), State::Due);
        assert_eq!(cited.state(None, true, false), State::Working);
        // In the library already, by its title: looked for an open text once, then the person's.
        let held = [paper("a", "A root atlas of rice and maize", "linked")];
        assert_eq!(of(&cited, &held).unwrap().id, "a");
        assert_eq!(cited.state(of(&cited, &held), false, false), State::Due);
        cited.looked = true;
        assert_eq!(cited.state(of(&cited, &held), false, false), State::NoText);
        assert_eq!(cited.state(None, false, false), State::Missing);
        let held = [paper("a", "A root atlas of rice and maize", "stored")];
        assert_eq!((cited.state(of(&cited, &held), false, true), cited.state(of(&cited, &held), false, false)), (State::Reading, State::Ready));
        // Found under a title the entry does not say.
        cited.paper = "b".into();
        assert_eq!(cited.state(of(&cited, &[held[0].clone(), paper("b", "Another title", "textless")]), false, false), State::Unreadable);
        let unlisted = Ref { number: Some(7), ..Default::default() };
        assert_eq!(unlisted.state(of(&unlisted, &held), false, false), State::Unlisted);
        assert!(ready(&[State::Ready, State::Unlisted]) && !ready(&[State::Unlisted]) && !ready(&[State::Ready, State::NoText]) && !ready(&[]));
    }

    #[test]
    fn the_question_names_the_sentence_and_each_work() {
        let check = Check { page: 2, sentence: "Roots “grow” toward water [6,7,8].".into(), refs: vec![Ref { number: Some(6), entry: "Shaw".into(), ..Default::default() }, Ref { number: Some(7), entry: "Li, W. Roots.".into(), ..Default::default() }, Ref { number: Some(8), ..Default::default() }], ..Default::default() };
        let asked = check.question("[@Wu2025]", &[Some("[@Shaw2021]".into()), None, None], false);
        assert_eq!(asked, "/citecheck 核查 [@Wu2025] 第 2 页这句话的引用：\n\n“Roots 'grow' toward water [6,7,8].”\n\n[6] [@Shaw2021]\n[7] “Li, W. Roots.”（不在文献库里）\n[8] （参考文献表里没有认出这一条）");
        // The command takes it, and the answer is in the person's language, whatever the sentence's is.
        assert!(matches!(crate::ai::read_input(&asked, &[], &[]), Ok(crate::ai::Input::Ask(prompt)) if prompt.contains("toward water") && !prompt.contains("{}")));
        assert_eq!(crate::ai::reply_language(&asked, &[], false), None);
        let asked = check.question("[@Wu2025]", &[Some("[@Shaw2021]".into()), None, None], true);
        assert!(crate::ai::reply_language(&asked, &[], true).is_some_and(|said| said.contains("English")));
    }

    #[test]
    fn checks_are_kept_until_they_are_asked() {
        let mut store = Store::in_memory(std::path::Path::new("")).unwrap();
        let id = store.import_papers(vec![paper("", "The paper that cites", "")]).unwrap().added[0].id.clone();
        let mut one = Check { paper: id.clone(), page: 1, sentence: "One [1].".into(), refs: vec![Ref { number: Some(1), ..Default::default() }], ..Default::default() };
        let mut two = Check { sentence: "Two [2].".into(), ..one.clone() };
        store.save_cite_check(&mut one).unwrap();
        store.save_cite_check(&mut two).unwrap();
        two.refs[0].looked = true;
        store.save_cite_check(&mut two).unwrap();
        assert_eq!(store.cite_checks().unwrap(), [two.clone(), one.clone()]);
        // The same sentence again takes the place of the one that waits.
        let mut again = Check { id: String::new(), ..one.clone() };
        store.save_cite_check(&mut again).unwrap();
        assert_eq!(store.cite_checks().unwrap(), [again.clone(), two.clone()]);
        store.drop_cite_check(&again.id).unwrap();
        store.trash_paper(&id).unwrap();
        assert!(store.cite_checks().unwrap().is_empty());
    }
}
