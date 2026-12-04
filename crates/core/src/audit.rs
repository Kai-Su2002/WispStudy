//! 核查: a paper's data tables read for what wants a second look, kept as a record of what was read, what was
//! found and how each finding reads beside what the paper says of its data.
//!
//! The tables are screened first, by rules and by nobody else (`Kind::Tables`): every table file handed in is
//! cut into its tables (`sheet`), each is screened (`screen`: values that stand twice, rows that are another's
//! multiple, a rounding that breaks, a mean no whole numbers give, a statistics table that its own raw data does
//! not give, how a column's digits are spread), and the tables are set against each other (`across`). What comes
//! of it is a list of leads (`Lead`), strongest first, each with the cells it is about as the file has them.
//! That step asks nothing of anybody: the same files give the same leads.
//!
//! Only then, and only when there are leads worth asking about, is a model asked (`Plan::review`): it reads the
//! paper for what the paper itself says of its data (`read_prompt`: what was measured, how often, what was
//! converted or normalised, what is shared between experiments), and then the stronger leads a few at a time
//! (`review_prompt`), saying of each whether something in the table or in the paper explains it (`Reading`). A
//! reading is a remark beside the lead; it removes none, and the person strikes a lead out (`cut`) or keeps it.
//!
//! The record (`Auditing`) is a queue of steps as 审稿's is: `next_job` hands out the next step that can be done,
//! `finish` writes what came of it, and `work` is given the files, the paper's text (`Given`) and the model
//! (`Outside`) as arguments, so the window runs steps on other threads and the tests pass closures. The record
//! keeps no table and none of the paper's text: a lead holds the part of a table it is about.
//!
//! A lead is something to check against the original records, never a finding of misconduct (`DISCLAIMER`):
//! every text that leaves here says so, and a score is what leads are sorted by, not a chance of anything.
//!
//! The window's check goes by stages (`Auditing::staged`): the files are read and cut into tables first
//! (`Kind::Find`), the person chooses among what was found (`Candidate`, `pick`), and only what is chosen is
//! screened (`confirm`). `Auditing::new` screens every table, which the probe and the tests use. The figures of
//! a paper are `pictures`.
//!
//! This mode has no entrance to be seen: it is opened by a command typed in full (`ai::AUDIT`) that is offered,
//! listed and named nowhere, and the owner wants it kept out of every document, the developer notes under
//! `docs/dev/` and `CLAUDE.md` included. So these comments, those of `src/audit_desk.rs` and the heads of the
//! two probes (`audit_probe`, `ria_probe`) are all there is: put what a maintainer needs here, not there. The
//! rules are a port of the owner's Python tool; a rule changed here no longer agrees with it, which the change
//! should say, and is measured with `audit_probe` on both sides first.

pub mod across;
pub mod cells;
pub mod copies;
pub mod dataset;
pub mod digits;
pub mod drawn;
pub mod gray;
pub mod handed;
pub mod marks;
pub mod panels;
pub mod pictures;
pub mod reuse;
pub mod runs;
pub mod screen;
pub mod sheet;
pub mod sift;
pub mod stats;
pub mod strips;
pub mod traces;

use crate::ai;
use crate::explore::{object, text, twice};
pub use crate::explore::Spent;
use crate::model::Paper;
pub use crate::referee::{Script, State};
use crate::sources;
use cells::{BlockView, Finding, WEAK, kind_label};
use screen::Excerpt;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::path::PathBuf;

/// What the model is told when it reads the paper for what it says of its data.
pub const READER: &str = "你在帮一位研究者核对一篇论文的数据表。先读论文，记下它自己对数据是怎么交代的。你只依据给你的论文正文说话，论文没有写的不猜。按要求只输出一个 JSON 对象，不要任何其他文字。";
/// What the model is told when it reads leads.
pub const CHECKER: &str = "你在帮一位研究者复核一篇论文数据表里的线索。这些线索是规则筛出来的（数值重复、固定关系、统计量对不上之类），只是需要对照原始记录核对的地方，不是不端行为的结论，你也不下这样的结论、不猜测动机。你只依据给你的表格内容和论文自己的交代说话。按要求只输出一个 JSON 对象，不要任何其他文字。";
/// Said wherever leads are shown or handed on.
pub const DISCLAIMER: &str = "这里列出的是需要对照原始记录核对的线索，不是不端行为的结论。";
/// What was not looked at, said in the record.
pub const NOT_DONE: &str = "没有做：PDF 和 Word 文件里的表格。图片在「图片」里另查。";

/// Leads kept of one table, and in all.
const PER_TABLE: usize = 40;
const MOST_LEADS: usize = 300;
/// Marked cells a lead keeps, and how many of them a model is shown.
const EVIDENCE: usize = 400;
const SHOWN_CELLS: usize = 120;
/// Leads a model is asked about: from this score, so many in all, so many in one request.
const REVIEW_FROM: f64 = 25.0;
const MOST_REVIEWED: usize = 40;
pub const PER_REQUEST: usize = 8;
/// Column names of a table that are kept, and notes of the paper.
const COLUMNS_NAMED: usize = 60;
const MOST_NOTES: usize = 12;

/// What a note of the paper is about, with what each is called.
pub const ABOUTS: [(&str, &str); 6] = [("measure", "测量"), ("replicate", "重复"), ("transform", "换算"), ("shared", "共用"), ("statistics", "统计"), ("source", "来源")];

pub fn about_label(about: &str) -> &'static str {
    ABOUTS.iter().find(|(key, _)| *key == about).map_or("", |(_, label)| label)
}

/// How strong a lead is, in a word, by its score's band.
pub fn band_label(score: f64) -> &'static str {
    match cells::band(score) {
        "critical" => "很强",
        "high" => "较强",
        "medium" => "中等",
        _ => "较弱",
    }
}

/// How a check goes, set before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    /// The language the model writes in, as `ai::language_name` reads it.
    pub language: String,
    /// What the person asked for beside the check itself.
    pub note: String,
    /// Whether a model reads the paper and the stronger leads. Without it the rules alone speak.
    pub review: bool,
    /// Whether long columns are tested for one block of noise laid end to end (slow on very long tables).
    pub periodic: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { language: "zh".into(), note: String::new(), review: true, periodic: true }
    }
}

/// What a step of a check is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Every table file read and screened by the rules, and the tables set against each other.
    #[default]
    Tables,
    /// The paper read for what it says of its data.
    Read,
    /// Some leads read by a model (`Step::of` is the part, `PER_REQUEST` leads each).
    Review,
    /// Every table file read and cut into its tables, none screened yet: what the person chooses from
    /// (`Auditing::staged`). The tables are screened once the choice is made (`Auditing::confirm`).
    Find,
}

/// One step of a check.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub kind: Kind,
    pub of: usize,
    pub state: State,
    pub error: String,
}

/// A table file handed in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    /// The file among the paper's attachments.
    pub file: String,
    pub name: String,
    /// Where it was handed in from.
    pub from: String,
    /// How many tables were read of it, and why none when it could not be read.
    pub tables: usize,
    pub error: String,
}

/// A table that was screened, as a line of the record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheeted {
    /// The file's place in `Auditing::materials`.
    pub file: usize,
    pub name: String,
    pub worksheet: String,
    pub range: String,
    pub rows: usize,
    /// The names of its columns, the first `COLUMNS_NAMED`, and how many there are.
    pub columns: Vec<String>,
    pub width: usize,
    /// How many of its columns the digit tests read.
    pub numeric: usize,
    pub score: f64,
}

/// A table found in a file, before anything is screened: what the person is shown to choose from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    /// The file's place in `Auditing::materials`.
    pub file: usize,
    pub name: String,
    pub worksheet: String,
    pub range: String,
    pub rows: usize,
    pub width: usize,
    /// How many of its columns are mostly numbers.
    pub numeric: usize,
    /// Its first rows as a lead's part of a table is kept, each column under its letters and each row under its
    /// number, for a look before choosing.
    pub look: Excerpt,
    /// The same without its places, in a record of an earlier build.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub head: Vec<Vec<String>>,
    /// Whether it is to be screened: set by `likely` at first, then the person's.
    pub picked: bool,
    /// Why it was not picked at first, in a few words; empty when it was.
    pub why: String,
}

impl Candidate {
    /// What it is told by when its files are read again: its file, its name, and where it stands.
    fn key(&self, materials: &[Material]) -> (String, String, String) {
        (materials.get(self.file).map_or(String::new(), |material| material.file.clone()), self.name.clone(), self.range.clone())
    }

    /// Its first rows: a record of an earlier build has them without their places.
    pub fn opening(&self) -> Excerpt {
        if !self.look.columns.is_empty() { return self.look.clone() }
        Excerpt { columns: self.columns.iter().map(|name| screen::Headed { name: name.clone(), flagged: true, ..Default::default() }).collect(), rows: self.head.iter().map(|row| screen::Lined { cells: row.iter().map(|cell| (cell.clone(), 1)).collect(), ..Default::default() }).collect(), ..Default::default() }
    }
}

/// How a model reads a lead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reading {
    /// No model read it.
    #[default]
    Unread,
    /// Something in the table or in the paper explains all of it.
    Explained,
    /// Nothing at hand explains it: to be checked against the original records.
    Stands,
    Unclear,
}

pub const READINGS: [(Reading, &str, &str); 3] = [(Reading::Explained, "explained", "有合理解释"), (Reading::Stands, "stands", "需要核对"), (Reading::Unclear, "unclear", "说不准")];

impl Reading {
    pub fn label(self) -> &'static str {
        READINGS.iter().find(|(reading, _, _)| *reading == self).map_or("", |(_, _, label)| label)
    }
}

/// One table's part of a lead that sets two tables side by side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sided {
    pub file: usize,
    pub table: String,
    pub excerpt: Excerpt,
}

/// A lead: what a rule found in a table, with the cells it is about, and how it was read since.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lead {
    /// Its number in the record (T3), by strength.
    pub id: usize,
    /// A key of `cells::KINDS`.
    pub kind: String,
    pub file: usize,
    /// The table it is in: a name of `Auditing::sheets`.
    pub table: String,
    pub target: String,
    pub score: f64,
    pub detail: String,
    /// The part of the table it is about, as the file has it.
    pub excerpt: Option<Excerpt>,
    /// For a lead about a statistics table: that table.
    pub block: Option<BlockView>,
    /// For a lead across tables: each table's part.
    pub sides: Vec<Sided>,
    /// The cells it marks, each under its address, the first `EVIDENCE`; and how many it marks in all.
    pub evidence: Vec<(String, String)>,
    pub marked: usize,
    pub reading: Reading,
    pub reason: String,
    /// The note of the paper the reading goes by, counted from 1; 0 for none.
    pub note: usize,
    /// What to check against the original records, as the model put it.
    pub check: String,
    /// The person struck it out, and went to it once.
    pub cut: bool,
    pub seen: bool,
}

impl Lead {
    /// Whether it still counts: not struck out and not explained.
    pub fn open(&self) -> bool {
        !self.cut && self.reading != Reading::Explained
    }

    /// What it is told by when the tables are screened again.
    fn key(&self, materials: &[Material]) -> String {
        [self.kind.as_str(), materials.get(self.file).map_or("", |material| material.file.as_str()), &self.table, &self.target, &self.detail].join("\u{1f}")
    }
}

/// Something the paper says of its data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// A key of `ABOUTS`.
    pub about: String,
    pub says: String,
    /// The sentence of the paper, whether it stands there, and on which page.
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
}

/// What the paper is and what it says of its data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brief {
    pub field: String,
    pub summary: String,
    pub notes: Vec<Note>,
}

/// A check: the paper by its title, the files read, the leads and how they were read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Auditing {
    pub id: String,
    pub created_at: String,
    pub title: String,
    /// The library's paper the files hang on.
    pub paper: String,
    /// The library's paper whose text the tables are held against, when it is another than that one: a PDF handed
    /// in after the tables. The file's name, and where it was handed in from.
    pub text: String,
    pub pdf: String,
    pub pdf_from: String,
    pub plan: Plan,
    /// How many pages the paper's text has (0 when only tables were handed in), and the last one a model was given.
    pub pages: usize,
    pub read_to: usize,
    pub materials: Vec<Material>,
    /// The tables found in the files, for a check whose tables the person chooses (`staged`); empty for one
    /// that screens whatever the files hold.
    pub found: Vec<Candidate>,
    pub sheets: Vec<Sheeted>,
    pub leads: Vec<Lead>,
    /// What the rules looked at and explained, and what they did not do.
    pub checks: Vec<String>,
    /// Leads past `PER_TABLE` or `MOST_LEADS` that are not kept.
    pub left_out: usize,
    pub brief: Option<Brief>,
    /// The leads struck out of a screening that was put away (`choose_again`), each as `Lead::key` tells it: found
    /// again, they are struck out still.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub struck: Vec<String>,
    pub steps: Vec<Step>,
    pub spent: Spent,
}

/// What `work` is handed of the library: the paper's text when there is one, and each material's file.
pub struct Given<'a> {
    pub script: Option<&'a Script>,
    pub files: &'a [PathBuf],
}

/// What `work` reaches outside with: the model, instructions and a question in, its answer out.
pub struct Outside<'a> {
    pub ask: &'a dyn Fn(&str, &str) -> Result<String, String>,
}

/// One step to do, with all that doing it needs but the files and the paper's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub step: usize,
    pub kind: Kind,
    pub of: usize,
    pub title: String,
    pub plan: Plan,
    pub materials: Vec<Material>,
    pub sheets: Vec<Sheeted>,
    pub brief: Option<Brief>,
    /// The leads of this part, for a step that reads some.
    pub leads: Vec<Lead>,
    /// The tables the person chose, each by its file and its name; none when every table is screened.
    pub picked: Option<Vec<(usize, String)>>,
}

/// Where the work on a step stands, for whoever shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// A file is being read: which, of how many.
    File(usize, usize, String),
    /// A table is being screened: which, of how many.
    Table(usize, usize),
    /// The tables are set against each other.
    Across,
    Asking,
}

/// What the rules brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabled {
    pub materials: Vec<Material>,
    pub sheets: Vec<Sheeted>,
    pub leads: Vec<Lead>,
    pub checks: Vec<String>,
    pub left_out: usize,
}

/// What reading the files brought, before anything is screened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub materials: Vec<Material>,
    pub tables: Vec<Candidate>,
    pub checks: Vec<String>,
}

/// What reading the paper brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub title: String,
    pub brief: Brief,
    pub read_to: usize,
}

/// How a model read one lead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Judged {
    pub id: usize,
    pub reading: Reading,
    pub reason: String,
    pub note: usize,
    pub check: String,
}

/// What a step came to, by its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    Tables(Result<Tabled, String>),
    Found(Result<Found, String>),
    Read(Result<Read, String>),
    Review(Result<Vec<Judged>, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub came: Came,
    pub spent: Spent,
}

impl Outcome {
    /// Why the step did not come, when that is of the moment (`sources::not_now`) and says nothing of the paper:
    /// the caller has the step wait and tries again (`Auditing::put_back`).
    pub fn unreached(&self) -> Option<&str> {
        match &self.came {
            Came::Read(Err(error)) | Came::Review(Err(error)) => Some(error.as_str()),
            _ => None,
        }.filter(|error| sources::not_now(error))
    }
}

impl Auditing {
    /// A check not yet begun: of the files named, on the paper whose text `script` is when there is one.
    pub fn new(title: &str, script: Option<&Script>, materials: Vec<Material>, plan: Plan) -> Auditing {
        let pages = script.map_or(0, |script| script.pages.len());
        Auditing { id: crate::model::new_id("K"), created_at: crate::time::now_iso(), title: title.trim().to_string(), plan, pages, read_to: pages, materials, steps: vec![Step::default()], ..Default::default() }
    }

    /// A check whose tables the person chooses: the files are read and cut into tables first (`Kind::Find`),
    /// and nothing is screened until the choice is made (`confirm`).
    pub fn staged(title: &str, script: Option<&Script>, materials: Vec<Material>, plan: Plan) -> Auditing {
        Auditing { steps: vec![Step { kind: Kind::Find, ..Default::default() }], ..Auditing::new(title, script, materials, plan) }
    }

    /// Whether the tables are found and wait for the person's choice.
    pub fn choosing(&self) -> bool {
        self.step(Kind::Find, 0).is_some_and(|step| step.state == State::Done) && self.step(Kind::Tables, 0).is_none()
    }

    /// Choose a table found, or leave it out.
    pub fn pick(&mut self, at: usize, on: bool) {
        if let Some(table) = self.found.get_mut(at) { table.picked = on }
    }

    /// Choose every table of a file, or of every file, or none of them.
    pub fn pick_all(&mut self, file: Option<usize>, on: bool) {
        for table in self.found.iter_mut().filter(|table| file.is_none_or(|file| table.file == file)) { table.picked = on }
    }

    /// How many tables are chosen, of how many: of one file, or of all.
    pub fn picked(&self, file: Option<usize>) -> (usize, usize) {
        let of = self.found.iter().filter(|table| file.is_none_or(|file| table.file == file));
        (of.clone().filter(|table| table.picked).count(), of.count())
    }

    /// The choice is made: the chosen tables are screened next. Whether there was something to screen.
    pub fn confirm(&mut self) -> bool {
        if !self.choosing() || !self.found.iter().any(|table| table.picked) { return false }
        self.steps.push(Step::default());
        true
    }

    /// Back to the choice: what was screened and read is put away, and the tables wait to be chosen again.
    pub fn choose_again(&mut self) -> bool {
        if self.found.is_empty() || self.steps.iter().any(|step| step.state == State::Working) { return false }
        self.put_away();
        true
    }

    /// What was screened and read goes; what was struck out of it is remembered.
    fn put_away(&mut self) {
        for lead in self.leads.iter().filter(|lead| lead.cut) {
            let key = lead.key(&self.materials);
            if !self.struck.contains(&key) { self.struck.push(key) }
        }
        self.steps.retain(|step| step.kind == Kind::Find);
        (self.sheets, self.leads, self.left_out, self.brief) = (vec![], vec![], 0, None);
        self.checks.retain(|check| check.contains("只读了前面这些"));
    }

    /// More table files are handed in: every file is read again for its tables, and what was chosen of those there
    /// already stays chosen. Not while a step is being done.
    pub fn add(&mut self, materials: Vec<Material>) -> bool {
        if self.steps.iter().any(|step| step.state == State::Working) { return false }
        self.put_away();
        self.materials.extend(materials);
        self.steps = vec![Step { kind: Kind::Find, ..Default::default() }];
        true
    }

    /// A table file is taken away, with its tables; the others wait to be chosen as they were. Not while a step is
    /// being done.
    pub fn drop_material(&mut self, at: usize) -> bool {
        if at >= self.materials.len() || self.steps.iter().any(|step| step.state == State::Working) { return false }
        self.put_away();
        self.materials.remove(at);
        self.found.retain(|table| table.file != at);
        for table in self.found.iter_mut().filter(|table| table.file > at) { table.file -= 1 }
        true
    }

    /// The paper the tables are held against: its text has so many pages, none when nothing could be read of it.
    /// What was screened and read without it waits to be done again. Not while a step is being done.
    pub fn set_paper(&mut self, paper: &str, name: &str, from: &str, script: Option<&Script>) -> bool {
        if self.steps.iter().any(|step| step.state == State::Working) { return false }
        self.put_away();
        (self.text, self.pdf, self.pdf_from) = (paper.to_string(), name.to_string(), from.to_string());
        self.pages = script.map_or(0, |script| script.pages.len());
        self.read_to = self.pages;
        true
    }

    /// The library's paper whose text the tables are held against.
    pub fn text_of(&self) -> &str {
        if self.text.is_empty() { &self.paper } else { &self.text }
    }

    /// The person went to a lead.
    pub fn see(&mut self, id: usize) {
        if let Some(lead) = self.leads.iter_mut().find(|lead| lead.id == id) { lead.seen = true }
    }

    /// The leads that still count and that the person did not go to.
    pub fn unseen(&self) -> usize {
        self.leads.iter().filter(|lead| lead.open() && !lead.seen).count()
    }

    pub fn lead(&self, id: usize) -> Option<&Lead> {
        self.leads.iter().find(|lead| lead.id == id)
    }

    pub fn sheet(&self, file: usize, name: &str) -> Option<&Sheeted> {
        self.sheets.iter().find(|sheet| sheet.file == file && sheet.name == name)
    }

    /// A file's name, as a lead's table is said with it when several files were read.
    pub fn file_name(&self, file: usize) -> &str {
        self.materials.get(file).map_or("", |material| material.name.as_str())
    }

    /// A table as a line names it: with its file when there are several.
    pub fn table_name(&self, file: usize, table: &str) -> String {
        if self.materials.len() > 1 { format!("{} · {table}", self.file_name(file)) } else { table.to_string() }
    }

    /// Strike a lead out, or put it back.
    pub fn cut(&mut self, id: usize, cut: bool) {
        if let Some(lead) = self.leads.iter_mut().find(|lead| lead.id == id) { lead.cut = cut }
    }

    /// The leads that still count, those a model found explained, and those the person struck out.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.leads.iter().filter(|lead| lead.open()).count(), self.leads.iter().filter(|lead| !lead.cut && lead.reading == Reading::Explained).count(), self.leads.iter().filter(|lead| lead.cut).count())
    }

    /// The strongest lead that still counts: what the whole check is headed by. An explained lead and one struck
    /// out stop counting; many weak ones never add up to a strong one.
    pub fn score(&self) -> f64 {
        self.leads.iter().filter(|lead| lead.open()).map(|lead| lead.score).fold(0.0, f64::max)
    }

    pub fn step(&self, kind: Kind, of: usize) -> Option<&Step> {
        self.steps.iter().find(|step| step.kind == kind && step.of == of)
    }

    /// Where the steps of a kind stand taken together: working while one is, failed when one did not come.
    pub fn state_of(&self, kind: Kind) -> Option<State> {
        let states: Vec<State> = self.steps.iter().filter(|step| step.kind == kind).map(|step| step.state).collect();
        if states.is_empty() { return None }
        Some([State::Working, State::Waiting, State::Failed].into_iter().find(|state| states.contains(state)).unwrap_or(State::Done))
    }

    /// The leads a model is asked about, in the parts they are asked in: not the ones that only describe how a
    /// column's digits are spread, the strongest first, and those of one table together.
    pub fn parts(&self) -> Vec<Vec<usize>> {
        let mut asked: Vec<&Lead> = self.leads.iter().filter(|lead| !WEAK.contains(&lead.kind.as_str()) && lead.score >= REVIEW_FROM).collect();
        asked.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        asked.truncate(MOST_REVIEWED);
        // A table's leads in one request as far as they fit: its columns are said once, and one explanation
        // (a derived table) often holds for all of them.
        let mut tables: Vec<(usize, &str)> = vec![];
        for lead in &asked {
            if !tables.contains(&(lead.file, lead.table.as_str())) { tables.push((lead.file, lead.table.as_str())) }
        }
        asked.sort_by_key(|lead| tables.iter().position(|table| *table == (lead.file, lead.table.as_str())));
        asked.chunks(PER_REQUEST).map(|part| part.iter().map(|lead| lead.id).collect()).collect()
    }

    fn settled(&self, kind: Kind) -> bool {
        self.steps.iter().filter(|step| step.kind == kind).all(|step| matches!(step.state, State::Done | State::Failed))
    }

    /// Whether a step can be done now: the tables first, the leads once the paper was read or could not be.
    fn ready(&self, at: usize) -> bool {
        let step = &self.steps[at];
        if step.state != State::Waiting { return false }
        match step.kind {
            Kind::Tables | Kind::Find => true,
            Kind::Read => self.step(Kind::Tables, 0).is_some_and(|tables| tables.state == State::Done),
            Kind::Review => self.step(Kind::Tables, 0).is_some_and(|tables| tables.state == State::Done) && self.settled(Kind::Read),
        }
    }

    /// The steps that wait and can be done now.
    pub fn queue(&self) -> Vec<usize> {
        (0..self.steps.len()).filter(|at| self.ready(*at)).collect()
    }

    /// The next step to do, marked as being worked on. None when nothing can be done now.
    pub fn next_job(&mut self) -> Option<Job> {
        let at = *self.queue().first()?;
        self.steps[at].state = State::Working;
        self.steps[at].error.clear();
        let step = self.steps[at].clone();
        let leads = if step.kind == Kind::Review { self.parts().get(step.of).map_or(vec![], |part| part.iter().filter_map(|id| self.lead(*id).cloned()).collect()) } else { vec![] };
        Some(Job { step: at, kind: step.kind, of: step.of, title: self.title.clone(), plan: self.plan.clone(), materials: self.materials.clone(), sheets: if step.kind == Kind::Tables { vec![] } else { self.sheets.clone() }, brief: self.brief.clone(), leads, picked: (step.kind == Kind::Tables && !self.found.is_empty()).then(|| self.found.iter().filter(|table| table.picked).map(|table| (table.file, table.name.clone())).collect()) })
    }

    /// Whether nothing waits that could be done and nothing is being done.
    pub fn done(&self) -> bool {
        self.queue().is_empty() && !self.steps.iter().any(|step| step.state == State::Working)
    }

    /// The steps that did not come.
    pub fn failed(&self) -> Vec<&Step> {
        self.steps.iter().filter(|step| step.state == State::Failed).collect()
    }

    /// Have every step that did not come wait again. Whether there was one.
    pub fn retry(&mut self) -> bool {
        let mut any = false;
        for step in self.steps.iter_mut().filter(|step| step.state == State::Failed) {
            (step.state, any) = (State::Waiting, true);
            step.error.clear();
        }
        any
    }

    /// A step that was handed out and did not come for a reason of the moment (`Outcome::unreached`) waits again.
    pub fn put_back(&mut self, at: usize, outcome: Outcome) {
        self.spent.add(outcome.spent);
        if let Some(step) = self.steps.get_mut(at).filter(|step| step.state == State::Working) { step.state = State::Waiting }
    }

    /// A record read back after the program was closed while it worked: what was being done waits again.
    pub fn resumed(mut self) -> Auditing {
        for step in self.steps.iter_mut().filter(|step| step.state == State::Working) { step.state = State::Waiting }
        self
    }

    /// How many steps are through, of how many.
    pub fn progress(&self) -> (usize, usize) {
        (self.steps.iter().filter(|step| matches!(step.state, State::Done | State::Failed)).count(), self.steps.len())
    }

    /// The steps that follow the rules: nothing when no model is to read, or when there is nothing to ask about.
    fn plan_steps(&mut self) {
        if !self.plan.review || self.steps.iter().any(|step| matches!(step.kind, Kind::Read | Kind::Review)) { return }
        let parts = self.parts().len();
        if parts == 0 { return }
        if self.pages > 0 { self.steps.push(Step { kind: Kind::Read, ..Default::default() }) }
        self.steps.extend((0..parts).map(|of| Step { kind: Kind::Review, of, ..Default::default() }));
    }

    /// Put what a step came to into the record.
    pub fn finish(&mut self, at: usize, outcome: Outcome) {
        if at >= self.steps.len() { return }
        self.spent.add(outcome.spent);
        let failed = match outcome.came {
            Came::Tables(Ok(tabled)) => {
                (self.materials, self.sheets, self.leads, self.checks, self.left_out) = (tabled.materials, tabled.sheets, tabled.leads, tabled.checks, tabled.left_out);
                for lead in self.leads.iter_mut() { lead.cut = self.struck.contains(&lead.key(&self.materials)) }
                self.struck.clear();
                self.steps[at].state = State::Done;
                self.plan_steps();
                None
            }
            Came::Found(Ok(found)) => {
                // What the person chose of files read before stays as they left it.
                let before: Vec<((String, String, String), bool)> = self.found.iter().map(|table| (table.key(&self.materials), table.picked)).collect();
                (self.materials, self.found, self.checks) = (found.materials, found.tables, found.checks);
                for table in self.found.iter_mut() {
                    let key = table.key(&self.materials);
                    if let Some((_, picked)) = before.iter().find(|(known, _)| *known == key) { table.picked = *picked }
                }
                None
            }
            Came::Read(Ok(read)) => {
                if !read.title.is_empty() { self.title = read.title }
                (self.brief, self.read_to) = (Some(read.brief), read.read_to);
                None
            }
            Came::Review(Ok(judged)) => {
                for said in judged {
                    if let Some(lead) = self.leads.iter_mut().find(|lead| lead.id == said.id) { (lead.reading, lead.reason, lead.note, lead.check) = (said.reading, said.reason, said.note, said.check) }
                }
                None
            }
            Came::Tables(Err(error)) | Came::Found(Err(error)) | Came::Read(Err(error)) | Came::Review(Err(error)) => Some(error),
        };
        let step = &mut self.steps[at];
        (step.state, step.error) = match failed {
            Some(error) => (State::Failed, error),
            None => (State::Done, String::new()),
        };
    }

    /// The files in words: what was read of each, and what could not be read.
    pub fn files_in_words(&self) -> String {
        self.materials.iter().map(|material| if material.error.is_empty() { format!("{}（{} 张表）", material.name, material.tables) } else { format!("{} 没有读成：{}", material.name, material.error) }).collect::<Vec<_>>().join("；")
    }

    /// One lead as lines of a record: what it is, where, the cells it marks, and how it was read.
    pub fn lead_in_words(&self, lead: &Lead) -> String {
        let mut words = format!("- T{} 〔{} · {}〕{}：{}", lead.id, kind_label(&lead.kind), band_label(lead.score), lead.target, lead.detail);
        if !lead.evidence.is_empty() {
            const SAID: usize = 16;
            words.push_str(&format!(" 标出的单元格{}：{}。", if lead.marked > SAID { format!("（共 {} 个，前 {SAID} 个）", lead.marked) } else { String::new() }, lead.evidence.iter().take(SAID).map(|(at, value)| format!("{at}={value}")).collect::<Vec<_>>().join("、")));
        }
        if lead.reading != Reading::Unread {
            words.push_str(&format!(" 模型的看法：{}。{}", lead.reading.label(), lead.reason));
            if let Some(note) = lead.note.checked_sub(1).and_then(|at| self.brief.as_ref()?.notes.get(at)) { words.push_str(&format!("（依据论文的交代 N{}：{}）", lead.note, note.says)) }
            if !lead.check.is_empty() { words.push_str(&format!(" 该核对：{}", lead.check)) }
        }
        words
    }

    /// The whole record as text, the leads the person struck out left off: what is handed to a conversation and
    /// what is copied out.
    pub fn record(&self) -> String {
        let mut record = format!("# 数据核查记录：《{}》\n\n{DISCLAIMER}\n\n核查的文件：{}。\n", self.title, self.files_in_words());
        let asked = self.leads.iter().filter(|lead| lead.reading != Reading::Unread).count();
        record.push_str(&format!("方式：规则筛查表格（数值重复、跨表重复、固定关系、取整断层、GRIM、统计表复算、数字分布）{}。{NOT_DONE}\n", if asked > 0 { format!("；模型读了论文对数据的交代，复核了较强的 {asked} 条线索") } else { "；没有请模型复核".to_string() }));
        if self.read_to < self.pages { record.push_str(&format!("论文太长：模型只读了前 {} 页（共 {}）。\n", self.read_to, self.pages)) }
        if !self.plan.note.is_empty() { record.push_str(&format!("用户的要求：{}\n", self.plan.note)) }
        if let Some(brief) = &self.brief {
            record.push_str(&format!("\n## 论文\n\n{}（{}）\n", brief.summary, brief.field));
            if !brief.notes.is_empty() { record.push_str("\n论文对数据的交代：\n") }
            for (n, note) in brief.notes.iter().enumerate() {
                let place = match (note.page, note.found) {
                    (Some(page), true) => format!("，第 {page} 页"),
                    (Some(page), false) => format!("，模型说在第 {page} 页，原文里没有找到这句话"),
                    (None, _) => "，原文里没有找到这句话".to_string(),
                };
                record.push_str(&format!("- N{}（{}{place}）{}{}\n", n + 1, about_label(&note.about), note.says, if note.quote.is_empty() { String::new() } else { format!(" 原文：“{}”", note.quote) }));
            }
        }
        let kept: Vec<&Lead> = self.leads.iter().filter(|lead| !lead.cut).collect();
        let (open, explained, _) = self.counts();
        record.push_str(&format!("\n## 线索\n\n{}\n", if kept.is_empty() { "规则没有筛出线索。通过筛查不等于数据真实。".to_string() } else { format!("共 {} 条：{open} 条待核对，{explained} 条模型认为有合理解释。{}", kept.len(), screen::conclusion(self.score())) }));
        let mut tables: Vec<(usize, &str)> = vec![];
        for lead in &kept {
            if !tables.contains(&(lead.file, lead.table.as_str())) { tables.push((lead.file, lead.table.as_str())) }
        }
        for (file, table) in tables {
            let place = self.sheet(file, table).map_or(String::new(), |sheet| format!("（工作表 {}，{}）", sheet.worksheet, sheet.range));
            record.push_str(&format!("\n### {}{place}\n\n", self.table_name(file, table)));
            for lead in kept.iter().filter(|lead| lead.file == file && lead.table == table) {
                record.push_str(&self.lead_in_words(lead));
                record.push('\n');
            }
        }
        if self.left_out > 0 { record.push_str(&format!("\n另有 {} 条较弱的线索没有列出。\n", self.left_out)) }
        if !self.checks.is_empty() { record.push_str(&format!("\n## 检查的说明\n\n{}\n", self.checks.iter().map(|check| format!("- {check}")).collect::<Vec<_>>().join("\n"))) }
        record
    }

    /// What the conversation beside the record is asked to write from it.
    pub fn digest_request(&self) -> &'static str {
        "依据这份核查记录，替我写一份数据核查说明：先用一段说明核查了哪些文件、做了哪些检查、哪些没有做；再把待核对的线索按表逐条列出（每条写明在哪个文件哪张表的哪些单元格、看到的现象是什么、该拿什么原始记录来核对），模型认为有合理解释的单列一组并写明解释；最后列一份要向作者或数据提供者要的原始材料清单。全文保持「线索，不是结论」的措辞：只描述看到了什么、还需要核对什么，不出现「造假」「篡改」这类定性的话。只用记录里有的线索，不要添加。"
    }
}

// ---- the rules

/// The marked cells of a finding in one table, for a lead.
fn lead_of(finding: Finding, file: usize, table: &sheet::Table, labels: &[usize]) -> Lead {
    let (evidence, marked) = screen::evidence(&table.columns, &table.place, &finding.cells, &finding.whole, EVIDENCE);
    let excerpt = (finding.block.is_none() && !(finding.cells.is_empty() && finding.whole.is_empty())).then(|| screen::excerpt(&table.columns, &table.place, &finding.cells, &finding.whole, labels));
    Lead { kind: finding.kind, file, table: table.name.clone(), target: finding.target, score: finding.score, detail: finding.detail, excerpt, block: finding.block, evidence, marked, ..Default::default() }
}

/// Screen tables that are read already: each by itself, then against each other. `tables` are each with the
/// place of its file in `materials`.
pub fn tabled(materials: Vec<Material>, tables: &[(usize, sheet::Table)], mut checks: Vec<String>, plan: &Plan, report: &dyn Fn(Progress)) -> Tabled {
    let skip: Vec<&str> = if plan.periodic { vec![] } else { vec!["periodic"] };
    let several = materials.len() > 1;
    let named = |file: usize, table: &sheet::Table| if several { format!("{} · {}", materials.get(file).map_or("", |material| material.name.as_str()), table.name) } else { table.name.clone() };
    let (mut sheets, mut leads, mut left_out) = (vec![], vec![], 0);
    for (n, (file, table)) in tables.iter().enumerate() {
        report(Progress::Table(n, tables.len()));
        let screened = screen::screen(table, &skip);
        checks.extend(screened.checks.iter().map(|check| if several { format!("{} · {check}", materials.get(*file).map_or("", |material| material.name.as_str())) } else { check.clone() }));
        sheets.push(Sheeted { file: *file, name: table.name.clone(), worksheet: table.worksheet.clone(), range: table.range.clone(), rows: screened.rows, columns: table.columns.iter().take(COLUMNS_NAMED).map(|column| column.name.clone()).collect(), width: table.columns.len(), numeric: screened.numeric, score: screened.score });
        let labels = screen::label_columns(&table.columns);
        left_out += screened.findings.len().saturating_sub(PER_TABLE);
        leads.extend(screened.findings.into_iter().take(PER_TABLE).map(|finding| lead_of(finding, *file, table, &labels)));
    }
    if tables.len() > 1 {
        report(Progress::Across);
        let names: Vec<String> = tables.iter().map(|(file, table)| named(*file, table)).collect();
        let read: Vec<across::Sheet> = tables.iter().zip(&names).map(|((_, table), label)| across::Sheet { label, columns: &table.columns, place: &table.place }).collect();
        for finding in across::cross_sheet_test(&read) {
            let mut lead = Lead { kind: finding.kind, target: finding.target, score: finding.score, detail: finding.detail, ..Default::default() };
            for side in &finding.sides {
                let Some((file, table)) = tables.get(side.table) else { continue };
                let (cells, marked) = screen::evidence(&table.columns, &table.place, &side.cells, &side.whole, EVIDENCE / 2);
                lead.evidence.extend(cells.into_iter().map(|(at, value)| (format!("{}!{at}", names[side.table]), value)));
                lead.marked += marked;
                lead.sides.push(Sided { file: *file, table: table.name.clone(), excerpt: screen::excerpt(&table.columns, &table.place, &side.cells, &side.whole, &screen::label_columns(&table.columns)) });
            }
            // It is listed under the first table it names.
            if let Some(first) = lead.sides.first() { (lead.file, lead.table) = (first.file, first.table.clone()) }
            leads.push(lead);
        }
    }
    leads.sort_by(|a, b| b.score.total_cmp(&a.score));
    left_out += leads.len().saturating_sub(MOST_LEADS);
    leads.truncate(MOST_LEADS);
    for (n, lead) in leads.iter_mut().enumerate() { lead.id = n + 1 }
    Tabled { materials, sheets, leads, checks, left_out }
}

/// Every file read and cut into its tables, each with the place of its file. A file that cannot be read is said
/// on its own line.
fn read_files(job: &Job, files: &[PathBuf], report: &dyn Fn(Progress)) -> (Vec<Material>, Vec<(usize, sheet::Table)>, Vec<String>) {
    let mut materials = job.materials.clone();
    let (mut tables, mut checks): (Vec<(usize, sheet::Table)>, Vec<String>) = (vec![], vec![]);
    for (at, material) in materials.iter_mut().enumerate() {
        report(Progress::File(at, job.materials.len(), material.name.clone()));
        (material.tables, material.error) = (0, String::new());
        let grids = match files.get(at).ok_or_else(|| "找不到这个文件。".to_string()).and_then(|path| sheet::read_grids(path)) {
            Ok(grids) => grids,
            Err(error) => {
                material.error = error;
                continue;
            }
        };
        // A file of one sheet (a CSV) names that sheet after itself: after the name it was handed in under, not the
        // one the library keeps it by.
        let (kept, own) = (files.get(at).and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().to_string()), std::path::Path::new(&material.name).file_stem().map(|stem| stem.to_string_lossy().to_string()));
        for mut grid in grids {
            if let (Some(kept), Some(own)) = (&kept, &own) && grid.name == *kept { grid.name = own.clone() }
            if grid.cut { checks.push(format!("{} 的工作表 {} 超过 {} 行，只读了前面这些。", material.name, grid.name, sheet::MAX_ROWS)) }
            let found = sheet::tables_of(&grid.name, grid.rows);
            material.tables += found.len();
            tables.extend(found.into_iter().map(|table| (at, table)));
        }
        if material.tables == 0 { material.error = "没有读到带数字的表格。".into() }
    }
    (materials, tables, checks)
}

fn none_read(materials: &[Material]) -> String {
    materials.iter().find(|material| !material.error.is_empty()).map_or("没有可以核查的表格文件。".to_string(), |material| format!("{}：{}", material.name, material.error))
}

/// Read every file and screen what it holds, or of what it holds the tables the person chose. With no file read
/// there is nothing to go on.
fn read_tables(job: &Job, files: &[PathBuf], report: &dyn Fn(Progress)) -> Result<Tabled, String> {
    let (materials, mut tables, checks) = read_files(job, files, report);
    if tables.is_empty() { return Err(none_read(&materials)) }
    if let Some(picked) = &job.picked {
        tables.retain(|(file, table)| picked.iter().any(|(of, name)| of == file && *name == table.name));
        if tables.is_empty() { return Err("选中的表格在文件里没有找到：文件可能改过，请重新选择。".into()) }
    }
    Ok(tabled(materials, &tables, checks, &job.plan, report))
}

/// How many rows and columns of a table are shown before it is chosen, and how long a cell.
const HEAD_ROWS: usize = 6;
const HEAD_COLUMNS: usize = 8;
const HEAD_CELL: usize = 40;

/// A table as it is shown to choose from, picked at first when it has numbers to screen.
fn candidate(file: usize, table: &sheet::Table) -> Candidate {
    let rows = table.columns.iter().map(|column| column.cells.len()).max().unwrap_or(0);
    let numeric = table.columns.iter().filter(|column| {
        let filled = column.cells.iter().filter(|cell| !cell.is_empty()).count();
        filled > 0 && column.cells.iter().filter(|cell| sheet::is_number(cell)).count() * 2 >= filled
    }).count();
    let short = |cell: &str| if cell.chars().count() > HEAD_CELL { format!("{}…", cell.chars().take(HEAD_CELL).collect::<String>()) } else { cell.to_string() };
    let mut look = screen::opening(&table.columns, &table.place, HEAD_ROWS, HEAD_COLUMNS);
    for column in look.columns.iter_mut() { column.name = short(&column.name) }
    for (cell, _) in look.rows.iter_mut().flat_map(|row| row.cells.iter_mut()) { *cell = short(cell) }
    let why = if numeric == 0 { "没有成列的数字" } else if rows < 3 { "不到 3 行" } else { "" };
    Candidate { file, name: table.name.clone(), worksheet: table.worksheet.clone(), range: table.range.clone(), rows, width: table.columns.len(), numeric, look, picked: why.is_empty(), why: why.into(), ..Default::default() }
}

/// Read every file and say what tables it holds, screening none. A file that gives none says why on its own line.
fn find_tables(job: &Job, files: &[PathBuf], report: &dyn Fn(Progress)) -> Result<Found, String> {
    let (materials, tables, checks) = read_files(job, files, report);
    Ok(Found { materials, tables: tables.iter().map(|(file, table)| candidate(*file, table)).collect(), checks })
}

// ---- the questions

/// The tables in a few lines, as the model reading the paper is told what came with it.
fn tables_note(job: &Job) -> String {
    const TABLES: usize = 30;
    const NAMES: usize = 12;
    let several = job.materials.len() > 1;
    let mut note: String = job.sheets.iter().take(TABLES).map(|sheet| {
        let file = if several { format!("{} · ", job.materials.get(sheet.file).map_or("", |material| material.name.as_str())) } else { String::new() };
        format!("- {file}{}（{} 行；列：{}{}）\n", sheet.name, sheet.rows, sheet.columns.iter().take(NAMES).cloned().collect::<Vec<_>>().join("、"), if sheet.width > NAMES { format!(" 等 {} 列", sheet.width) } else { String::new() })
    }).collect();
    if job.sheets.len() > TABLES { note.push_str(&format!("（共 {} 张表，其余从略）\n", job.sheets.len())) }
    note
}

/// The question of the reading: what the paper is, and what it says of its data. With it, the last page given.
pub fn read_prompt(job: &Job, script: &Script) -> (String, usize) {
    let (text, read_to) = crate::referee::body_text(script);
    let abouts = "measure（测了什么、单位、仪器或方法能读到几位）、replicate（重复数、样本量、技术重复还是生物学重复）、transform（归一化、单位换算、取对数、扣本底、相对于对照的比值）、shared（几个实验共用同一组对照或同一批样本，同一组数据在几张图表里出现）、statistics（用了什么检验，误差是 SD 还是 SEM）、source（数据由软件导出、来自富集分析或数据库、或由别的量计算得到）";
    let note = if job.plan.note.is_empty() { String::new() } else { format!("\n请你读论文的人特别交代：{}\n", job.plan.note) };
    let prompt = format!(
        "下面是一篇论文的正文（按页，每页开头是 [p.N]；参考文献表已去掉{}）：\n\n{text}\n随论文交来核对的数据表：\n{}\n读完论文，做两件事（都用{}写）：\n1. 概述：title 是论文的题目，照原样；field 是它所属的领域，一句话；summary 用两三句客观转述它测了什么、用什么材料和方法、得出什么结论，不评价。\n2. notes：论文自己对数据的交代里，核对这些数据表时用得上的，最多 {MOST_NOTES} 条，与上面这些表有关的优先。每条：about 说它交代的是哪一类事，取 {abouts} 之一；says 用一句话转述；quote 是论文里交代这件事的那一句原文，逐字摘录（不翻译、不改写、不省略、不把几处拼在一起、不跨页）；page 是它所在页的编号。论文没有交代的不要猜，一条也没有就给空数组。\n{note}\n输出：\n{{\"title\": \"…\", \"field\": \"…\", \"summary\": \"…\", \"notes\": [{{\"about\": \"replicate\", \"says\": \"…\", \"quote\": \"…\", \"page\": 4}}]}}",
        if read_to < script.pages.len() { format!("；论文太长，第 {read_to} 页之后没有给出") } else { String::new() }, tables_note(job), ai::language_name(&job.plan.language)
    );
    (prompt, read_to)
}

/// An excerpt as lines of text: the columns under their addresses, the cells a lead names in brackets.
fn excerpt_text(excerpt: &Excerpt) -> String {
    const ROWS: usize = 16;
    let unit = if excerpt.sideways { "列" } else { "行" };
    let mut out = format!("{unit} | {}\n", excerpt.columns.iter().map(|column| format!("{}{}{}", if column.flagged { "*" } else { "" }, column.name, if column.at.is_empty() { String::new() } else { format!("（{}）", column.at) })).collect::<Vec<_>>().join(" | "));
    for row in excerpt.rows.iter().take(ROWS) {
        if row.gap { out.push_str("…\n") }
        out.push_str(&format!("{} | {}\n", row.at, row.cells.iter().map(|(value, mark)| if *mark == 2 { format!("[{value}]") } else { value.clone() }).collect::<Vec<_>>().join(" | ")));
    }
    if excerpt.rows.len() > ROWS || excerpt.more_rows > 0 { out.push_str("（其余的行从略）\n") }
    out
}

fn block_text(block: &BlockView) -> String {
    let mut out = format!("（统计表，起于 {}）\n{}\n", block.at, block.header.join(" | "));
    for (n, row) in block.rows.iter().enumerate() { out.push_str(&format!("{}{}\n", if block.hits.contains(&n) { "→ " } else { "" }, row.join(" | "))) }
    out
}

/// The question about some leads: each with its table, what the rule says and the cells it marks.
pub fn review_prompt(job: &Job) -> String {
    let several = job.materials.len() > 1;
    let file = |file: usize| job.materials.get(file).map_or("", |material| material.name.as_str());
    let table_line = |at: usize, name: &str| {
        let label = if several { format!("{} · {name}", file(at)) } else { name.to_string() };
        match job.sheets.iter().find(|sheet| sheet.file == at && sheet.name == name) {
            Some(sheet) => format!("{label}（工作表 {}，区域 {}，{} 行；列：{}{}）", sheet.worksheet, sheet.range, sheet.rows, sheet.columns.join("、"), if sheet.width > sheet.columns.len() { format!(" 等 {} 列", sheet.width) } else { String::new() }),
            None => label,
        }
    };
    let mut prompt = match &job.brief {
        Some(brief) => {
            let mut head = format!("论文《{}》（{}）。概述：{}\n", job.title, brief.field, brief.summary);
            if brief.notes.is_empty() {
                head.push_str("论文里没有读到对数据的交代。\n");
            } else {
                head.push_str("论文自己对数据的交代（读论文时摘出的，原文里核对过的才标了页码）：\n");
                for (n, note) in brief.notes.iter().enumerate() {
                    head.push_str(&format!("[N{}]（{}{}）{}\n", n + 1, about_label(&note.about), note.page.filter(|_| note.found).map_or(String::new(), |page| format!("，第 {page} 页")), note.says));
                }
            }
            head
        }
        None => format!("数据表来自《{}》。没有论文正文可以对照：只有数据表。\n", job.title),
    };
    if !job.plan.note.is_empty() { prompt.push_str(&format!("请你复核的人特别交代：{}\n", job.plan.note)) }
    prompt.push_str(&format!("\n下面是规则在数据表里筛出的 {} 条线索。每条给出它在哪张表、规则怎么说、它标出的单元格（地址=值）和表里的那一段（* 是线索说的列，方括号里是它点名的单元格）。\n", job.leads.len()));
    let mut said: Vec<(usize, &str)> = vec![];
    for lead in &job.leads {
        prompt.push_str(&format!("\n## T{} {} · {}\n", lead.id, kind_label(&lead.kind), band_label(lead.score)));
        let sides: Vec<(usize, &str)> = if lead.sides.is_empty() { vec![(lead.file, lead.table.as_str())] } else { lead.sides.iter().map(|side| (side.file, side.table.as_str())).collect() };
        for (at, name) in &sides {
            // A table's columns are said where it is first met.
            if said.contains(&(*at, *name)) {
                prompt.push_str(&format!("表：{}\n", if several { format!("{} · {name}", file(*at)) } else { name.to_string() }));
            } else {
                prompt.push_str(&format!("表：{}\n", table_line(*at, name)));
                said.push((*at, *name));
            }
        }
        prompt.push_str(&format!("对象：{}\n规则的说明：{}\n", lead.target, lead.detail));
        if let Some((name, means)) = screen::likeness(&lead.kind, &lead.target, &lead.detail) { prompt.push_str(&format!("标记的含义：{name}。{means}\n")) }
        if !lead.evidence.is_empty() {
            prompt.push_str(&format!("标出的单元格{}：{}\n", if lead.marked > SHOWN_CELLS { format!("（共 {} 个，给出前 {SHOWN_CELLS} 个）", lead.marked) } else { String::new() }, lead.evidence.iter().take(SHOWN_CELLS).map(|(at, value)| format!("{at}={value}")).collect::<Vec<_>>().join("，")));
        }
        if let Some(excerpt) = &lead.excerpt { prompt.push_str(&format!("表里的这一段：\n{}", excerpt_text(excerpt))) }
        if let Some(block) = &lead.block { prompt.push_str(&block_text(block)) }
        for side in &lead.sides { prompt.push_str(&format!("{} 里的这一段：\n{}", side.table, excerpt_text(&side.excerpt))) }
    }
    prompt.push_str(&format!(
        "\n逐条判断每条线索该怎么看：\n- reading：explained（表里或论文里有不必看原始记录就能确认的解释，而且能解释标出的全部单元格：这张表是派生的统计表，例如富集分析的导出里相同的计数必然给出相同的统计量；一列是另一列的换算或归一化；论文交代了共用对照，或同一组数据本来就列了两次；整数计数、量表得分这类取值很少的量天然会重复）、stands（手头的信息解释不了，要对照原始记录核对：例如独立样本的带小数测量值成段相同，尾数相同而前面不同，逐格差分按同一段模板循环）或 unclear（信息不够，说不准）。\n- reason：两三句，说你依据的是表里的什么、论文的哪条交代；不要复述规则的说明。\n- note：你依据的那条论文交代的编号（[N3] 写 3），没有就写 0。\n- check：一句话，对照原始记录时该核对什么（哪份原始文件、哪些样本、哪一步计算）；explained 的可以留空。\n判断时记住：独立测量的噪声不会周期重复，周期噪声模板不能用「派生表」来解释；只有三个点的行间固定差值是弱线索；只能解释一部分单元格的不算 explained；不因为数据看起来合理就判 explained，也不因为规则给的强度高就判 stands。reason 和 check 用{}写。\n\n输出（每条线索一项，id 照上面的写）：\n{{\"leads\": [{{\"id\": \"T3\", \"reading\": \"stands\", \"reason\": \"…\", \"note\": 0, \"check\": \"…\"}}]}}",
        ai::language_name(&job.plan.language)
    ));
    prompt
}

// ---- the answers

/// Read what the model made of the paper: a summary, and its notes with each one's sentence looked for in the text.
pub fn read_brief(reply: &str, script: &Script) -> Result<Read, String> {
    let reply = object(reply)?;
    let mut brief = Brief { field: text(&reply, "field"), summary: text(&reply, "summary"), notes: vec![] };
    if brief.summary.is_empty() { return Err("模型没有给出论文的概述。".into()) }
    for item in reply["notes"].as_array().into_iter().flatten().take(MOST_NOTES) {
        let (says, quote) = (text(item, "says"), text(item, "quote"));
        if says.is_empty() { continue }
        let about = text(item, "about").to_lowercase();
        let said = item["page"].as_u64().map(|page| page as usize).filter(|page| (1..=script.pages.len()).contains(page));
        let located = ai::locate_quote(&quote, &Paper::default(), Some(&script.pages)).flatten();
        brief.notes.push(Note { about: if ABOUTS.iter().any(|(key, _)| *key == about) { about } else { "measure".into() }, says, found: located.is_some(), page: located.or(said), quote });
    }
    Ok(Read { title: text(&reply, "title"), brief, read_to: 0 })
}

/// Read how the leads of one request were read. An answer about a lead that was not asked about is left out; one
/// that names none of them is no answer.
pub fn read_review(reply: &str, asked: &[usize], notes: usize) -> Result<Vec<Judged>, String> {
    let reply = object(reply)?;
    let mut judged: Vec<Judged> = vec![];
    for item in reply["leads"].as_array().into_iter().flatten() {
        let id = match &item["id"] {
            serde_json::Value::String(id) => id.trim().trim_start_matches(['T', 't']).parse::<usize>().ok(),
            other => other.as_u64().map(|id| id as usize),
        };
        let Some(id) = id.filter(|id| asked.contains(id) && !judged.iter().any(|known| known.id == *id)) else { continue };
        let said = text(item, "reading").to_lowercase();
        let Some((reading, _, _)) = READINGS.iter().find(|(_, key, _)| *key == said) else { continue };
        judged.push(Judged { id, reading: *reading, reason: text(item, "reason"), note: item["note"].as_u64().map(|note| note as usize).filter(|note| (1..=notes).contains(note)).unwrap_or(0), check: text(item, "check") });
    }
    if judged.is_empty() { return Err("模型没有给出对线索的判断。".into()) }
    Ok(judged)
}

/// Do one step. Nothing is written here: the caller puts the outcome into the record (`Auditing::finish`).
pub fn work(job: &Job, given: &Given, outside: &Outside, report: &dyn Fn(Progress)) -> Outcome {
    let spent = Cell::new(Spent::default());
    let ask = |system: &str, prompt: &str| -> Result<String, String> {
        let answer = (outside.ask)(system, prompt);
        let mut now = spent.get();
        now.add(Spent { requests: 1, sent: system.chars().count() + prompt.chars().count(), received: answer.as_ref().map_or(0, |answer| answer.chars().count()) });
        spent.set(now);
        answer
    };
    let came = match job.kind {
        Kind::Tables => Came::Tables(read_tables(job, given.files, report)),
        Kind::Find => Came::Found(find_tables(job, given.files, report)),
        Kind::Read => match given.script {
            Some(script) => {
                report(Progress::Asking);
                let (prompt, read_to) = read_prompt(job, script);
                // The title as the paper writes it, in place of a file's name: taken only when it stands on the
                // first pages and what the file was called does not.
                let head = crate::fulltext::bare(&script.pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n"));
                let stands = |title: &str| {
                    let title = crate::fulltext::bare(title);
                    title.chars().count() >= 8 && head.contains(&title)
                };
                Came::Read(twice(|| ask(READER, &prompt), |reply| read_brief(reply, script)).map(|read| Read { read_to, title: if stands(&read.title) && !stands(&script.title) { read.title } else { String::new() }, ..read }))
            }
            None => Came::Read(Err("没有论文的正文。".into())),
        },
        Kind::Review => {
            report(Progress::Asking);
            let prompt = review_prompt(job);
            let asked: Vec<usize> = job.leads.iter().map(|lead| lead.id).collect();
            let notes = job.brief.as_ref().map_or(0, |brief| brief.notes.len());
            Came::Review(twice(|| ask(CHECKER, &prompt), |reply| read_review(reply, &asked, notes)))
        }
    };
    Outcome { came, spent: spent.get() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cells::Column;

    #[test]
    fn the_tables_are_found_first_and_only_the_chosen_are_screened() {
        let folder = std::env::temp_dir().join(format!("wisp-audit-staged-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (data, notes) = (folder.join("data.csv"), folder.join("notes.csv"));
        let rows: String = (0..14).map(|n| format!("s{n},{}.{:03},{}.{:02}\n", 3 + n % 4, 137 * (n + 3) % 1000, 20 + n, 61 * (n + 1) % 100)).collect();
        std::fs::write(&data, format!("sample,height,weight\n{rows}")).unwrap();
        std::fs::write(&notes, "item,what\nheight,measured in cm\nweight,measured in g\nplace,a greenhouse\n").unwrap();
        let files = vec![data, notes];
        let materials = vec![Material { name: "data.csv".into(), ..Default::default() }, Material { name: "notes.csv".into(), ..Default::default() }];
        let mut run = Auditing::staged("data", None, materials, Plan { review: false, ..Default::default() });
        let (given, outside) = (Given { script: None, files: &files }, Outside { ask: &|_, _| Err("no model".into()) });
        // The first step reads the files and screens nothing.
        let job = run.next_job().unwrap();
        assert_eq!((job.kind, job.picked.clone()), (Kind::Find, None));
        assert!(!run.choosing());
        run.finish(job.step, work(&job, &given, &outside, &|_| {}));
        assert!(run.choosing() && run.done() && run.sheets.is_empty() && run.leads.is_empty());
        // A table with numbers is picked at first; one without is not, and says why.
        assert_eq!(run.found.iter().map(|table| (table.file, table.picked, table.why.as_str(), table.numeric)).collect::<Vec<_>>(), vec![(0, true, "", 2), (1, false, "没有成列的数字", 0)]);
        assert_eq!((run.found[0].rows, run.found[0].width), (14, 3));
        let look = run.found[0].opening();
        assert_eq!((look.columns.iter().map(|column| (column.name.as_str(), column.at.as_str())).collect::<Vec<_>>(), look.rows.len(), look.rows[0].at.as_str(), look.rows[0].cells[0].0.as_str()), (vec![("sample", "A"), ("height", "B"), ("weight", "C")], 6, "2", "s0"));
        // A record of an earlier build has the same rows without their places.
        let old = Candidate { columns: vec!["x".into()], head: vec![vec!["1".into()]], ..Default::default() }.opening();
        assert_eq!((old.columns[0].name.as_str(), old.rows[0].at.as_str(), old.rows[0].cells[0].0.as_str()), ("x", "", "1"));
        assert_eq!((run.picked(None), run.picked(Some(1))), ((1, 2), (0, 1)));
        // A file the library keeps under another name is still called what it was handed in as.
        let kept = folder.join("R-1.csv");
        std::fs::copy(&files[0], &kept).unwrap();
        let mut renamed = Auditing::staged("data", None, vec![Material { name: "growth curves.csv".into(), ..Default::default() }], Plan::default());
        let job = renamed.next_job().unwrap();
        renamed.finish(job.step, work(&job, &Given { script: None, files: &[kept] }, &outside, &|_| {}));
        assert_eq!(renamed.found[0].name, "growth curves");
        // Nothing chosen: nothing to screen.
        run.pick(0, false);
        assert!(!run.confirm() && run.choosing());
        run.pick_all(None, true);
        run.pick(1, false);
        assert!(run.confirm() && !run.choosing() && !run.confirm());
        let job = run.next_job().unwrap();
        assert_eq!((job.kind, job.picked.clone()), (Kind::Tables, Some(vec![(0, run.found[0].name.clone())])));
        run.finish(job.step, work(&job, &given, &outside, &|_| {}));
        assert_eq!((run.sheets.len(), run.sheets[0].file, run.done(), run.progress()), (1, 0, true, (2, 2)));
        // Back to the choice: what was screened is put away.
        assert!(run.choose_again() && run.choosing() && run.sheets.is_empty() && run.steps.len() == 1);
        // A file added has them all read again, and what was chosen stays chosen.
        run.pick(0, false);
        assert!(run.add(vec![Material { name: "more.csv".into(), file: "F3".into(), ..Default::default() }]) && !run.choosing());
        let job = run.next_job().unwrap();
        assert!(!run.add(vec![]) && !run.drop_material(0));
        let more = folder.join("more.csv");
        std::fs::write(&more, "a,b\n1.5,2\n2.5,3\n3.5,4\n").unwrap();
        run.finish(job.step, work(&job, &Given { script: None, files: &[files[0].clone(), files[1].clone(), more] }, &outside, &|_| {}));
        assert_eq!(run.found.iter().map(|table| (table.file, table.picked)).collect::<Vec<_>>(), vec![(0, false), (1, false), (2, true)]);
        // One taken away takes its tables; nothing is read for it.
        assert!(run.drop_material(0) && run.choosing());
        assert_eq!((run.materials.len(), run.found.iter().map(|table| (table.file, table.name.as_str())).collect::<Vec<_>>()), (2, vec![(0, "notes"), (1, "more")]));
        // A paper handed in later is what the tables are held against.
        let paper = Script::paged("Paper", &["a page".to_string(), "another".into()]);
        assert!(run.set_paper("P9", "paper.pdf", "/in/paper.pdf", Some(&paper)));
        assert_eq!((run.text_of(), run.pages, run.read_to), ("P9", 2, 2));
        assert!(run.set_paper("", "", "", None) && run.pages == 0 && run.text_of() == run.paper);
        // A record read back while the files were being read reads them again.
        let mut fresh = Auditing::staged("data", None, vec![], Plan::default());
        fresh.next_job();
        assert_eq!(fresh.resumed().queue(), vec![0]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn lead(id: usize, kind: &str, table: &str, score: f64) -> Lead {
        Lead { id, kind: kind.into(), table: table.into(), target: "WT".into(), score, detail: "第 3–6 行与第 9–12 行完全相同。".into(), evidence: vec![("B3".into(), "1.234".into())], marked: 1, ..Default::default() }
    }

    fn found() -> Tabled {
        Tabled {
            materials: vec![Material { file: "F1".into(), name: "data.xlsx".into(), tables: 2, ..Default::default() }],
            sheets: vec![Sheeted { name: "S1".into(), worksheet: "S1".into(), range: "A1:C13".into(), rows: 12, columns: vec!["Sample".into(), "WT".into()], width: 2, ..Default::default() }],
            leads: vec![lead(1, "copied_values", "S1", 90.0), lead(2, "fixed_relation", "S2", 60.0), lead(3, "copied_values", "S1", 55.0), lead(4, "benford", "S1", 40.0), lead(5, "rounding", "S2", 20.0)],
            ..Default::default()
        }
    }

    fn script() -> Script {
        Script::paged("data.xlsx", &["A study of growth\nEach treatment had three biological replicates and values were normalised to the wild type.".to_string(), "Results follow.".to_string()])
    }

    /// Run the queue to its end with a model that answers by what it is asked.
    fn run(auditing: &mut Auditing, script: Option<&Script>, answer: &dyn Fn(&str, &str) -> Result<String, String>, tables: Option<Tabled>) {
        while let Some(job) = auditing.next_job() {
            let outcome = match (job.kind, &tables) {
                (Kind::Tables, Some(tabled)) => Outcome { came: Came::Tables(Ok(tabled.clone())), spent: Spent::default() },
                _ => work(&job, &Given { script, files: &[] }, &Outside { ask: answer }, &|_| {}),
            };
            auditing.finish(job.step, outcome);
        }
    }

    #[test]
    fn the_leads_worth_asking_about_are_asked_in_parts_by_table() {
        let mut auditing = Auditing::new("data.xlsx", None, vec![], Plan::default());
        auditing.leads = found().leads;
        // Not the spread of digits, not the weak one; a table's leads together, the strongest table first.
        assert_eq!(auditing.parts(), vec![vec![1, 3, 2]]);
        auditing.leads = (1..=60).map(|id| lead(id, "copied_values", if id % 2 == 0 { "S2" } else { "S1" }, 100.0 - id as f64)).collect();
        let parts = auditing.parts();
        assert_eq!((parts.len(), parts.iter().map(Vec::len).sum::<usize>(), parts[0][..3].to_vec()), (5, 40, vec![1, 3, 5]));
    }

    #[test]
    fn a_check_reads_the_paper_and_then_the_leads() {
        let script = script();
        let mut auditing = Auditing::new("data.xlsx", Some(&script), found().materials, Plan::default());
        let asked = std::cell::RefCell::new(vec![]);
        let answer = |system: &str, prompt: &str| -> Result<String, String> {
            asked.borrow_mut().push(system == READER);
            if system == READER {
                assert!(prompt.contains("[p.1]") && prompt.contains("S1（12 行；列：Sample、WT）"), "{prompt}");
                return Ok(r#"{"title": "A study of growth", "field": "植物生理", "summary": "测了生长。", "notes": [{"about": "replicate", "says": "每个处理三个生物学重复。", "quote": "Each treatment had three biological replicates", "page": 2}, {"about": "nothing", "says": "数据另存。", "quote": "not in the paper at all", "page": 9}]}"#.into());
            }
            assert!(prompt.contains("[N1]（重复，第 1 页）每个处理三个生物学重复。") && prompt.contains("## T1 数值重复 · 很强") && prompt.contains("B3=1.234"), "{prompt}");
            Ok(r#"好的：{"leads": [{"id": "T1", "reading": "stands", "reason": "独立样本的测量值成段相同。", "note": 1, "check": "核对原始读数。"}, {"id": 2, "reading": "explained", "reason": "一列是另一列的换算。", "note": 7}, {"id": "T9", "reading": "stands"}, {"id": "T3", "reading": "maybe"}]}"#.into())
        };
        run(&mut auditing, Some(&script), &answer, Some(found()));
        assert_eq!(*asked.borrow(), vec![true, false]);
        assert!(auditing.done() && auditing.failed().is_empty());
        assert_eq!(auditing.steps.iter().map(|step| step.kind).collect::<Vec<_>>(), vec![Kind::Tables, Kind::Read, Kind::Review]);
        // The title the paper writes replaces the file's name; a sentence is looked for where it stands.
        let brief = auditing.brief.clone().unwrap();
        assert_eq!((auditing.title.as_str(), brief.notes.len()), ("A study of growth", 2));
        assert_eq!((brief.notes[0].found, brief.notes[0].page, brief.notes[1].found, brief.notes[1].page, brief.notes[1].about.as_str()), (true, Some(1), false, None, "measure"));
        // What was said of each lead; an answer about a lead not asked about, or in no known word, is left out.
        let read: Vec<(Reading, usize)> = auditing.leads.iter().map(|lead| (lead.reading, lead.note)).collect();
        assert_eq!(read, vec![(Reading::Stands, 1), (Reading::Explained, 0), (Reading::Unread, 0), (Reading::Unread, 0), (Reading::Unread, 0)]);
        assert_eq!((auditing.counts(), auditing.score(), auditing.spent.requests), ((4, 1, 0), 90.0, 2));
        // Struck out, the strongest stops counting; the record leaves it off and says what a lead is.
        auditing.cut(1, true);
        assert_eq!((auditing.score(), auditing.counts()), (55.0, (3, 1, 1)));
        let record = auditing.record();
        assert!(record.contains(DISCLAIMER) && record.contains(NOT_DONE) && !record.contains("- T1 ") && record.contains("- T2 〔固定关系 · 较强〕") && record.contains("模型的看法：有合理解释。一列是另一列的换算。"), "{record}");
        assert!(record.contains("- N1（重复，第 1 页）每个处理三个生物学重复。") && record.contains("N2（测量，原文里没有找到这句话）"), "{record}");
    }

    #[test]
    fn nothing_is_asked_without_leads_or_without_leave() {
        let none = |_: &str, _: &str| -> Result<String, String> { panic!("no model is asked") };
        let script = script();
        // No lead worth asking about.
        let mut auditing = Auditing::new("data.xlsx", Some(&script), vec![], Plan::default());
        let weak = Tabled { leads: vec![lead(1, "benford", "S1", 40.0)], ..found() };
        run(&mut auditing, Some(&script), &none, Some(weak));
        assert!(auditing.done() && auditing.steps.len() == 1 && auditing.record().contains("没有请模型复核"));
        // The rules alone.
        let mut auditing = Auditing::new("data.xlsx", Some(&script), vec![], Plan { review: false, ..Default::default() });
        run(&mut auditing, Some(&script), &none, Some(found()));
        assert!(auditing.done() && auditing.steps.len() == 1 && auditing.leads.len() == 5);
    }

    #[test]
    fn tables_alone_are_read_without_a_paper_and_a_failure_waits_again() {
        let mut auditing = Auditing::new("data.xlsx", None, found().materials, Plan::default());
        let times = Cell::new(0);
        let answer = |_: &str, prompt: &str| -> Result<String, String> {
            assert!(prompt.contains("没有论文正文可以对照"), "{prompt}");
            times.set(times.get() + 1);
            if times.get() <= 2 { return Ok("想不出来".into()) }
            Ok(r#"{"leads": [{"id": "T1", "reading": "unclear", "reason": "信息不够。"}]}"#.into())
        };
        run(&mut auditing, None, &answer, Some(found()));
        // Asked twice, read neither time: the step did not come, and waits again when told to.
        assert_eq!((auditing.steps.iter().map(|step| step.kind).collect::<Vec<_>>(), auditing.failed().len(), times.get()), (vec![Kind::Tables, Kind::Review], 1, 2));
        assert!(auditing.retry());
        run(&mut auditing, None, &answer, None);
        assert_eq!((auditing.failed().len(), auditing.leads[0].reading, auditing.progress()), (0, Reading::Unclear, (2, 2)));
        // Closed while a step was being done, it waits again.
        let mut auditing = Auditing::new("data.xlsx", None, vec![], Plan::default());
        assert!(auditing.next_job().is_some() && auditing.queue().is_empty());
        assert_eq!(auditing.resumed().queue(), vec![0]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_said_and_none_read_fails() {
        let dir = std::env::temp_dir().join(format!("wisp-audit-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("growth.csv");
        std::fs::write(&good, "Sample,WT,KO\na,1.5,2.5\nb,1.6,2.6\nc,1.7,2.7\n").unwrap();
        let materials = vec![Material { file: "F1".into(), name: "growth.csv".into(), ..Default::default() }, Material { file: "F2".into(), name: "gone.csv".into(), ..Default::default() }];
        let none = |_: &str, _: &str| -> Result<String, String> { panic!("no model is asked") };
        let mut auditing = Auditing::new("growth.csv", None, materials.clone(), Plan::default());
        let job = auditing.next_job().unwrap();
        auditing.finish(job.step, work(&job, &Given { script: None, files: &[good.clone(), dir.join("gone.csv")] }, &Outside { ask: &none }, &|_| {}));
        assert_eq!((auditing.materials[0].tables, auditing.materials[0].error.as_str(), auditing.materials[1].error.is_empty(), auditing.sheets.len()), (1, "", false, 1));
        assert_eq!((auditing.sheets[0].rows, auditing.sheets[0].columns.clone(), auditing.steps[0].state), (3, vec!["Sample".to_string(), "WT".into(), "KO".into()], State::Done));
        assert!(auditing.checks.iter().any(|check| check.contains("每列最多 3 个数")) && auditing.files_in_words().contains("gone.csv 没有读成"), "{:?}", auditing.checks);
        let mut auditing = Auditing::new("gone.csv", None, materials[1..].to_vec(), Plan::default());
        let job = auditing.next_job().unwrap();
        auditing.finish(job.step, work(&job, &Given { script: None, files: &[dir.join("gone.csv")] }, &Outside { ask: &none }, &|_| {}));
        assert!(auditing.steps[0].state == State::Failed && auditing.steps[0].error.starts_with("gone.csv："), "{:?}", auditing.steps[0]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Readings no two of which agree by chance: four decimals drawn by a rule that is the same from run to run.
    fn readings(seed: u64, n: usize) -> Vec<String> {
        let mut state = seed;
        (0..n).map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            format!("{:.4}", 8.0 + ((state >> 33) % 60_000) as f64 / 10_000.0)
        }).collect()
    }

    #[test]
    fn the_rules_find_what_was_put_into_two_files_and_a_model_reads_it() {
        let dir = std::env::temp_dir().join(format!("wisp-audit-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        // The first file: KO is WT times 1.15 in every row. The second: its B column is the first file's WT.
        let (wt, other, apart) = (readings(7, 24), readings(11, 24), readings(13, 24));
        let scaled: Vec<String> = wt.iter().map(|value| format!("{:.4}", value.parse::<f64>().unwrap() * 1.15)).collect();
        let lines = |head: &str, columns: [&Vec<String>; 3]| (0..24).fold(format!("{head}\n"), |text, i| format!("{text}L{:02},{},{},{}\n", i + 1, columns[0][i], columns[1][i], columns[2][i]));
        let (first, second) = (dir.join("fig2.csv"), dir.join("fig5.csv"));
        std::fs::write(&first, lines("line,WT,KO,Ctrl", [&wt, &scaled, &other])).unwrap();
        std::fs::write(&second, lines("line,A,B,C", [&apart, &wt, &readings(17, 24)])).unwrap();
        let materials = vec![Material { file: "F1".into(), name: "fig2.csv".into(), ..Default::default() }, Material { file: "F2".into(), name: "fig5.csv".into(), ..Default::default() }];
        let asked = std::cell::RefCell::new(vec![]);
        let answer = |_: &str, prompt: &str| -> Result<String, String> {
            asked.borrow_mut().push(prompt.to_string());
            Ok(r#"{"leads": [{"id": 1, "reading": "stands", "reason": "两个文件里是同一列数。", "check": "核对两张图的原始记录。"}, {"id": 2, "reading": "explained", "reason": "KO 是换算出来的。", "check": ""}]}"#.into())
        };
        let mut auditing = Auditing::new("fig2.csv", None, materials, Plan::default());
        let files = [first, second];
        while let Some(job) = auditing.next_job() {
            let outcome = work(&job, &Given { script: None, files: &files }, &Outside { ask: &answer }, &|_| {});
            auditing.finish(job.step, outcome);
        }
        std::fs::remove_dir_all(&dir).ok();
        assert!(auditing.failed().is_empty() && auditing.done(), "{:?}", auditing.steps);
        let kinds: Vec<&str> = auditing.leads.iter().map(|lead| lead.kind.as_str()).collect();
        assert!(kinds.contains(&"copied_across_sheets") && kinds.contains(&"fixed_relation"), "{kinds:?}");
        // The strongest first, numbered as they stand.
        assert!(auditing.leads.windows(2).all(|pair| pair[0].score >= pair[1].score) && auditing.leads.iter().enumerate().all(|(n, lead)| lead.id == n + 1));
        // What stands in two files shows both, each cell where its file has it.
        let across = auditing.leads.iter().find(|lead| lead.kind == "copied_across_sheets").unwrap();
        assert_eq!(across.sides.iter().map(|side| (side.file, side.table.as_str())).collect::<Vec<_>>(), vec![(0, "fig2"), (1, "fig5")]);
        assert!(across.evidence.iter().any(|(at, value)| at == "fig2.csv · fig2!B2" && *value == wt[0]) && across.evidence.iter().any(|(at, value)| at == "fig5.csv · fig5!C2" && *value == wt[0]), "{:?}", &across.evidence[..4.min(across.evidence.len())]);
        let relation = auditing.leads.iter().find(|lead| lead.kind == "fixed_relation").unwrap();
        assert!(relation.target.contains("WT") && relation.target.contains("KO") && relation.detail.contains("1.15"), "{relation:?}");
        // A model was asked about them with the cells before it, and what it said is on the leads.
        assert!(asked.borrow().iter().any(|prompt| prompt.contains(&wt[0]) && prompt.contains("fig5")));
        assert_eq!((auditing.leads[0].reading, auditing.leads[1].reading), (Reading::Stands, Reading::Explained));
        let record = auditing.record();
        assert!(record.contains(DISCLAIMER) && record.contains("fig2.csv（1 张表）") && record.contains("核对两张图的原始记录。"), "{record}");
    }

    #[test]
    fn an_excerpt_is_said_as_lines_a_model_reads() {
        let columns = vec![Column::new("Sample", &["a", "b", "c", "d", "e", "f", "g"]), Column::new("WT", &["1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7"])];
        let place = cells::Place { sideways: false, along: (3..10).map(|n| n.to_string()).collect(), across: vec!["A".into(), "B".into()] };
        let text = excerpt_text(&screen::excerpt(&columns, &place, &[(1, 0), (1, 6)], &[], &[0]));
        assert_eq!(text, "行 | Sample（A） | *WT（B）\n3 | a | [1.1]\n4 | b | 1.2\n5 | c | 1.3\n…\n7 | e | 1.5\n8 | f | 1.6\n9 | g | [1.7]\n");
    }
}
