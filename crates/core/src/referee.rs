//! 审稿: a manuscript read as its referees would read it, kept as a record of who was asked and what each said.
//! An editor's reading comes first (`read_prompt`): what the manuscript does and claims, and who should referee it.
//! Then one of two ways, set before it starts (`Mode`). 快速: three referees of different fields, each reading the
//! text alone and writing a report of their own (`review_prompt`). 挑刺: one referee known for being strict, who
//! reads it several times, each time for one thing (`LENSES`), and has things looked up that reading alone does not
//! tell: every entry of the reference list in Crossref (`reflist::find`), what the text cites against what the list
//! holds, the cited paper's abstract against the sentence that cites it (`claims_prompt`), and the databases for
//! work that did the same before (`related_prompt`), before the verdict is written (`verdict_prompt`).
//!
//! With a journal named (`Plan::journal`), either way has one step more (`Kind::Journal`): what that journal
//! published of late on the same matter is looked for (`beside`), an editor of the journal sets the manuscript
//! beside it (`peers_prompt`), and a verdict is given by that measure and not by a referee's own idea of a journal.
//!
//! The record (`Refereeing`) is a queue of steps: `next_job` hands out the next step that can be done, `finish`
//! writes what came of it. Nothing here reaches outside: `work` is given the fetching and the model as functions
//! (`Outside`), so the window runs several steps at once and the tests pass closures. The manuscript's text is
//! handed to `work` each time (`Script`); the record keeps none of it.
//!
//! What a referee says is a remark the person weighs, not a decision. Every comment names the sentence of the
//! manuscript it is about, which is looked for in the text (`ai::locate_quote`) and kept with whether it stands
//! there and on which page; none is dropped for it. The person strikes a comment out (`cut`), and what is handed
//! on (`record`) leaves those out. The side the person is on (`Angle`) changes what a comment asks for, not how
//! hard the manuscript is read.

use crate::ai;
use crate::explore::{first_author, object, queries_note, same, text, twice};
pub use crate::explore::{Query, Searched, Spent};
use crate::model::{Paper, author_names, title_key};
use crate::reflist;
use crate::sources::{self, Fetch};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;
use std::sync::LazyLock;

/// What the model is told when it reads a manuscript as the editor who assigns it.
pub const EDITOR: &str = "你是一位学术期刊的编辑，刚收到一份投稿：先通读它，再决定请什么样的同行来审。你只依据给你的稿件正文说话。按要求只输出一个 JSON 对象，不要任何其他文字。";
/// What it is told when it writes a report from a record for the person.
pub const WRITER: &str = "你在帮一位研究者整理一份审稿记录。只依据给你的记录，不添加记录里没有的意见，不把没有核对过的事说成核对过。用 Markdown 写。";
/// What it is told when it sets a manuscript beside what the journal it is sent to published of late.
pub fn desk(journal: &str) -> String {
    format!("你是学术期刊《{journal}》的编辑，熟悉本刊近年发表的文章。收到一份投稿，你把它和本刊近年发表的同类文章放在一起看：它够不够得上本刊现在的水平。你只依据给你的稿件正文和这些文章的摘要说话，摘要里没有写的不替它补。按要求只输出一个 JSON 对象，不要任何其他文字。")
}
/// What the search for earlier work says when it brought nothing to read.
pub const NOTHING_READ: &str = "检索没有命中带摘要的文献：没有读到任何东西，不等于没有人做过。";

/// Characters of a manuscript handed to a model: what is past them is left out and said.
const TEXT: usize = 150_000;
/// Comments of each severity a referee of a quick review may make, and comments of one reading of a strict one.
const MOST: usize = 5;
const PER_LENS: usize = 6;
/// Entries of a reference list looked up by one step.
pub const CHUNK: usize = 10;
/// Characters of an abstract handed over.
const ABSTRACT: usize = 1500;
/// Records asked of a database for one query, and hits handed to the model, when earlier work is looked for.
const PER_QUERY: usize = 8;
const MOST_HITS: usize = 12;
/// Earlier works the model may name.
const MOST_RELATED: usize = 6;
/// The years of a journal that count as of late: this one and those before it, so many in all.
pub const RECENT: i32 = 3;
/// Articles of the journal the editor may name as of the manuscript's kind, and characters of each one's abstract a
/// referee is handed.
const MOST_PEERS: usize = 6;
const PEER_ABSTRACT: usize = 1200;
/// The database a journal's articles are looked for in: the one that takes a journal and years in a query and gives
/// abstracts with its hits.
const JOURNALS: &str = "europepmc";
/// A sentence shorter or longer than this, in characters, is not set beside what it cites.
const SENTENCE: (usize, usize) = (50, 480);

/// What a strict referee reads the manuscript for, one reading each: the key kept with a comment, what the
/// reading is called, and what it is told to look at.
pub const LENSES: [(&str, &str, &str); 4] = [
    ("argument", "论证与结论", "逐条核对稿件的主要结论（摘要、引言末段和讨论里的）：每条结论的证据在正文哪里，够不够得出它；有没有把相关说成因果、把趋势说成显著、把个例说成普遍、把推测写成结论；有没有对结论不利而没有讨论的结果，有没有别的解释没有排除。"),
    ("methods", "方法与统计", "实验或分析的设计：对照和基线是否公平，重复数和样本量，随机化与盲法，训练与测试数据的划分和信息泄漏，统计检验用得对不对，多重比较有没有校正，有没有报告效应量和不确定度；以及能不能复现：参数、软件版本、数据和代码是否交代。"),
    ("numbers", "数字与前后一致", "把同一个量在摘要、正文、图注和表格里出现的地方逐个对一遍：数值、单位、样本量、百分比与它的分子分母是否一致，加总是否对得上；正文引用的图表是否存在、编号是否对应；缩写是否在首次出现时定义、前后是否一致；方法里说做了而结果里没有报的，结果里出现而方法里没有交代怎么做的。只报你能在原文里指出互相对不上的两处的问题，两处都写明。"),
    ("writing", "写作与表述", "妨碍理解或显得夸大的表述：没有统计或比较支持的 novel、first、significantly、robust 一类用词，逻辑上的跳跃，图注不能独立读懂，术语前后不统一，明显的语法或拼写错误（举出原文）。这一遍的意见一般是次要的。"),
];

/// Which side of the review the person is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Angle {
    /// They were asked to referee the manuscript: a comment says what the authors must answer.
    #[default]
    Referee,
    /// The manuscript is theirs and not yet sent: a comment says what to change before it is.
    Author,
}

/// How the manuscript is refereed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Several referees of different fields, each from the text alone.
    #[default]
    Quick,
    /// One strict referee, several readings, and what can be looked up is looked up.
    Picky,
}

/// How a review goes, set before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    pub angle: Angle,
    pub mode: Mode,
    /// Referees of a quick review.
    pub referees: usize,
    /// The language the referees write in, as `ai::language_name` reads it.
    pub language: String,
    /// What the person asked for beside the review itself: the journal aimed at, a worry of their own.
    pub note: String,
    /// Entries of the reference list looked up, and citing sentences set beside what they cite (a strict review).
    pub entries: usize,
    pub claims: usize,
    /// The databases searched for earlier work, keys of `sources::KINDS`.
    pub sources: Vec<String>,
    /// The journal the manuscript is sent to, as the person wrote it; empty when none was named. With one, the
    /// manuscript is set beside what that journal published of late on the same matter (`Kind::Journal`).
    pub journal: String,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { angle: Angle::Referee, mode: Mode::Quick, referees: 3, language: "zh".into(), note: String::new(), entries: 80, claims: 12, sources: vec!["europepmc".into()], journal: String::new() }
    }
}

/// Where a step stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Waiting,
    Working,
    Done,
    /// It did not come: `Step::error` says why, and `Refereeing::retry` has it wait again.
    Failed,
}

/// What a step of a review is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The editor's reading: the brief and the referees.
    #[default]
    Read,
    /// One referee's report (`Step::of` is the referee's number).
    Review,
    /// One reading of the strict referee (`Step::of` is a place in `LENSES`).
    Lens,
    /// A part of the reference list looked up (`Step::of` is the part, `CHUNK` entries each).
    References,
    /// Citing sentences set beside the abstracts of what they cite.
    Claims,
    /// Earlier work looked for in the databases.
    Novelty,
    /// The strict referee's verdict over all that was noted.
    Verdict,
    /// What the journal published of late on the same matter, and the manuscript set beside it.
    Journal,
}

/// One step of a review.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub kind: Kind,
    pub of: usize,
    pub state: State,
    pub error: String,
}

/// What a referee recommends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    #[default]
    Unsaid,
    Accept,
    Minor,
    Major,
    Reject,
}

impl Verdict {
    /// What it is called.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Unsaid => "",
            Verdict::Accept => "接受",
            Verdict::Minor => "小修",
            Verdict::Major => "大修",
            Verdict::Reject => "拒稿",
        }
    }
}

/// One comment of a referee.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    /// Its number in the record, from 1: what `C3` means.
    pub id: usize,
    /// Unanswered, the conclusions do not stand; otherwise it should be changed and they stand all the same.
    pub major: bool,
    /// The reading it came of (a key of `LENSES`), empty in a quick review.
    pub lens: String,
    pub title: String,
    pub body: String,
    /// The sentence of the manuscript it is about, whether it stands there, and its page (or section) from 1:
    /// where it was found, else where the referee said it was.
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
    /// What would answer it.
    pub ask: String,
    /// The person struck it out: it is not handed on.
    pub cut: bool,
}

/// What one referee wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub summary: String,
    pub strengths: Vec<String>,
    pub comments: Vec<Comment>,
    pub verdict: Verdict,
    pub reason: String,
}

/// A referee: who they are, and what they wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Referee {
    /// Their number, from 1: what `R2` means.
    pub id: usize,
    pub role: String,
    pub field: String,
    pub focus: String,
    /// The person asked for them.
    pub own: bool,
    pub report: Report,
}

/// What the editor's reading made of the manuscript.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brief {
    pub field: String,
    pub kind: String,
    pub summary: String,
    pub claims: Vec<String>,
}

/// What looking an entry of the reference list up came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Looked {
    #[default]
    Waiting,
    /// A record whose title the entry says, and nothing of it differs.
    Found,
    /// A record whose title the entry says, written differently in the entry (`Entry::differs`).
    Differs,
    /// No record says the entry's title.
    Missing,
    /// It could not be asked (`Entry::error`).
    Failed,
    /// Its words name no title to ask by (`titled`): cut short where a page or a column ended in it, or a piece of
    /// software or a data set named without one.
    Short,
}

/// What an entry writes differently from the record found for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Differ {
    /// The year the entry writes, and the record's.
    Year(i32, i32),
    /// The record's first author, whose family name the entry does not say.
    Author(String),
}

/// One entry of the manuscript's reference list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Its place in the list, from 0, and the number it stands under in a numbered list.
    pub n: usize,
    pub number: Option<u32>,
    pub page: usize,
    pub text: String,
    pub looked: Looked,
    pub differs: Vec<Differ>,
    pub record: Option<Paper>,
    pub error: String,
    /// How often the text cites it, when the way the text cites can be read (`Refs::style`).
    pub cited: usize,
    /// It was cut where its authors were already under way (the line before it ends in a comma or an `&`): its
    /// first words are not its first author, so nothing is said of who that is or of whether the text cites it.
    pub partial: bool,
}

/// How the text cites, as far as it can be read from a page's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Raised numbers, or nothing recognisable: what is cited where is not told.
    #[default]
    Unknown,
    /// Numbers in square brackets.
    Numbered,
    /// A name and a year.
    AuthorYear,
}

/// Whether a cited paper's abstract bears out the sentence that cites it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Support {
    /// The abstract alone does not tell.
    #[default]
    Unclear,
    Supports,
    /// A part of it, or the manuscript says more than the paper does.
    Partial,
    Unsupported,
}

/// A sentence of the manuscript set beside the abstract of what it cites.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Claim {
    pub sentence: String,
    pub page: usize,
    /// The entry cited (`Entry::n`).
    pub entry: usize,
    pub support: Support,
    /// The sentence of the abstract the model went by, and whether it stands there.
    pub quote: String,
    pub found: bool,
    pub note: String,
}

/// The reference list and what was looked up of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refs {
    pub entries: Vec<Entry>,
    /// Entries of the list past `Plan::entries`, not looked up.
    pub more: usize,
    pub style: Style,
    /// Cited in the text with no entry in the list, as the text writes it.
    pub unlisted: Vec<String>,
    pub claims: Vec<Claim>,
}

/// What an earlier work means for what the manuscript claims as new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bearing {
    /// It did the core of what the manuscript claims.
    Done,
    /// A part, or in another material or system.
    #[default]
    Partial,
    /// Close enough that the manuscript should discuss it.
    Related,
}

/// The bearings a model may give, as it writes them, with what each is called.
pub const BEARINGS: [(Bearing, &str, &str); 3] = [(Bearing::Done, "done", "已经做了"), (Bearing::Partial, "partial", "做了一部分"), (Bearing::Related, "related", "应该讨论")];

impl Bearing {
    pub fn label(self) -> &'static str {
        BEARINGS.iter().find(|(known, ..)| *known == self).map_or("", |(_, _, label)| label)
    }
}

/// An earlier work found in the databases.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Related {
    pub paper: Paper,
    pub bearing: Bearing,
    /// The sentence of its abstract that says so, and whether it stands there.
    pub quote: String,
    pub found: bool,
    pub note: String,
    /// The manuscript's reference list has it.
    pub listed: bool,
}

/// The search for earlier work.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Novelty {
    pub searched: Vec<Searched>,
    pub related: Vec<Related>,
}

/// How a manuscript stands beside what the journal published.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    /// Too few articles of its kind, or abstracts alone do not tell.
    #[default]
    Unclear,
    Above,
    Level,
    Below,
}

/// The standings a model may give, as it writes them, with what each is called.
pub const STANDINGS: [(Standing, &str, &str); 4] = [(Standing::Above, "above", "高于同刊同类文章"), (Standing::Level, "level", "与同刊同类文章相当"), (Standing::Below, "below", "不及同刊同类文章"), (Standing::Unclear, "unclear", "只凭摘要比不出高下")];

impl Standing {
    pub fn label(self) -> &'static str {
        STANDINGS.iter().find(|(known, ..)| *known == self).map_or("", |(_, _, label)| label)
    }
}

/// An article the journal published of late that is of the manuscript's kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Peer {
    pub paper: Paper,
    /// What it brought, as its abstract tells: its material, its evidence, how far it went.
    pub note: String,
    /// The sentence of its abstract that says so, and whether it stands there.
    pub quote: String,
    pub found: bool,
}

/// The journal a manuscript is sent to, by what it published of late on the same matter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Peers {
    /// The journal as it was asked for (`Venue::name`), its metrics in a line, and the years looked at.
    pub journal: String,
    pub metrics: String,
    pub years: (i32, i32),
    /// How many articles of those years the database holds of it; none when it does not know the journal.
    pub held: Option<u64>,
    pub searched: Vec<Searched>,
    /// The articles of the manuscript's kind: `J2` is the second.
    pub articles: Vec<Peer>,
    pub standing: Standing,
    pub summary: String,
    /// What those articles did that the manuscript does not, and what it does that they do not.
    pub lacks: Vec<String>,
    pub adds: Vec<String>,
}

/// A journal as the table of journals knows it by a name the person wrote.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Venue {
    /// The table's name for it, or the name as written when the table has none.
    pub name: String,
    /// `IF 18.1 · JCR Q1 · 中科院 1区 Top`; empty when the table does not know the journal.
    pub metrics: String,
    pub issns: Vec<String>,
    pub known: bool,
}

/// The journal a name means. None without a name.
pub fn venue(name: &str) -> Option<Venue> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { return None }
    let Some(journal) = crate::journals::find(&name) else { return Some(Venue { name, ..Default::default() }) };
    let mut issns: Vec<String> = vec![];
    for issn in [&journal.issn, &journal.eissn] {
        if !issn.is_empty() && !issns.contains(issn) { issns.push(issn.clone()) }
    }
    // The name as the person wrote it when it is one of the journal's (the table writes many in capitals); the
    // table's when they wrote an abbreviation.
    let written = journal.names.iter().any(|known| crate::journals::key(known) == crate::journals::key(&name));
    Some(Venue { name: if written { name } else { journal.name().to_string() }, metrics: journal.summary(), issns, known: true })
}

impl Venue {
    /// The journal as a reader is told of it: its name, and its metrics when the table has them.
    pub fn named(&self) -> String {
        if self.metrics.is_empty() { format!("《{}》", self.name) } else { format!("《{}》（{}）", self.name, self.metrics) }
    }

    /// What limits a Europe PMC query to the journal's articles of `years`: by its ISSNs when the table knows
    /// them (a name fits more than one journal there), else by the name as written.
    pub fn within(&self, years: (i32, i32)) -> String {
        let journal = if self.issns.is_empty() { format!("JOURNAL:\"{}\"", self.name.replace('"', " ")) } else { format!("({})", self.issns.iter().map(|issn| format!("ISSN:\"{issn}\"")).collect::<Vec<_>>().join(" OR ")) };
        format!("{journal} AND PUB_YEAR:[{} TO {}]", years.0, years.1)
    }
}

/// A review: the manuscript by its title, who refereed it, and what they said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Refereeing {
    pub id: String,
    pub created_at: String,
    pub title: String,
    /// The library's paper the manuscript is (a PDF taken in), or its manuscript (a Word file).
    pub paper: String,
    pub manuscript: String,
    pub plan: Plan,
    /// How many pages (or sections) the manuscript has, the last one handed to a model when not all were, and
    /// whether they are sections.
    pub pages: usize,
    pub read_to: usize,
    pub sections: bool,
    pub brief: Option<Brief>,
    pub referees: Vec<Referee>,
    pub steps: Vec<Step>,
    pub refs: Refs,
    pub novelty: Novelty,
    /// What the journal named published of late on the same matter (`Plan::journal`).
    pub peers: Peers,
    pub spent: Spent,
}

/// The manuscript as it is read: its text by page, or by section under each section's name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub title: String,
    pub pages: Vec<String>,
    /// The names of the sections, when `pages` are sections; empty for pages.
    pub names: Vec<String>,
}

impl Script {
    /// A PDF's pages, the line numbers a manuscript is often printed with taken off.
    pub fn paged(title: &str, pages: &[String]) -> Script {
        Script { title: title.trim().to_string(), pages: pages.iter().map(|page| unnumbered(page)).collect(), names: vec![] }
    }

    /// The sections of a Word file, each under its name.
    pub fn sectioned(title: &str, sections: Vec<(String, String)>) -> Script {
        let (names, pages) = sections.into_iter().unzip();
        Script { title: title.trim().to_string(), pages, names }
    }

    /// What a place in it is called to a model.
    fn unit(&self) -> &'static str {
        if self.names.is_empty() { "页" } else { "部分" }
    }
}

/// One step to do, with all that doing it needs but the manuscript's text: it is handed to another thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// The step's place in `Refereeing::steps`.
    pub step: usize,
    pub kind: Kind,
    pub of: usize,
    pub title: String,
    pub plan: Plan,
    pub brief: Brief,
    /// Who writes: the referee of a report, the strict referee of a reading.
    pub referee: Referee,
    /// The entries to look up, or all of them for the steps that read what was found.
    pub entries: Vec<Entry>,
    pub style: Style,
    /// For the verdict: the comments noted, and what was looked up, in words.
    pub comments: Vec<Comment>,
    pub checks: String,
    /// For a referee's report: the journal's articles of the manuscript's kind, as far as they were found.
    pub peers: Peers,
}

/// What `work` reaches outside with.
pub struct Outside<'a> {
    pub fetch: Fetch<'a>,
    /// The model: instructions and a question in, its answer out.
    pub ask: &'a dyn Fn(&str, &str) -> Result<String, String>,
}

/// Where the work on a step stands, for whoever shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// The manuscript is with the model.
    Asking,
    /// Entries of the reference list looked up so far, of how many.
    Entry(usize, usize),
    /// The abstracts of what the citing sentences cite are being read: how many so far, of how many.
    Abstract(usize, usize),
    /// Citing sentences are with the model.
    Claims(usize),
    Searching(Query),
    Judging(usize),
}

/// What the editor's reading brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub title: String,
    pub brief: Brief,
    pub referees: Vec<Referee>,
    pub read_to: usize,
}

/// What the verdict brought: the report's head, and the comments that say what another says better.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdicted {
    pub summary: String,
    pub strengths: Vec<String>,
    pub verdict: Verdict,
    pub reason: String,
    pub drop: Vec<usize>,
}

/// What a step came to, by its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    Read(Result<Read, String>),
    Review(Result<Report, String>),
    Lens(Result<Vec<Comment>, String>),
    References(Vec<Entry>),
    /// The sentences judged, and the entries with the abstracts that were read for them.
    Claims(Result<(Vec<Claim>, Vec<Entry>), String>),
    Novelty(Result<Novelty, String>),
    Verdict(Result<Verdicted, String>),
    Journal(Result<Peers, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub came: Came,
    pub spent: Spent,
}

impl Outcome {
    /// Why the step did not come, when that is of the moment (`sources::not_now`: the network, a busy service) and
    /// says nothing of the manuscript: the caller has the step wait and tries again (`Refereeing::put_back`) in
    /// place of writing it down as failed.
    pub fn unreached(&self) -> Option<&str> {
        match &self.came {
            Came::Read(Err(error)) | Came::Review(Err(error)) | Came::Lens(Err(error)) | Came::Claims(Err(error)) | Came::Novelty(Err(error)) | Came::Verdict(Err(error)) => Some(error.as_str()),
            Came::References(looked) => looked.iter().find(|entry| entry.looked == Looked::Failed).map(|entry| entry.error.as_str()),
            _ => None,
        }.filter(|error| sources::not_now(error))
    }
}

impl Refereeing {
    /// A review of `script` not yet begun. For a strict one the reference list is cut here and what the text cites
    /// is set against it, which asks nothing of anybody.
    pub fn new(script: &Script, plan: Plan) -> Refereeing {
        let refs = if plan.mode == Mode::Picky { listed(script, plan.entries) } else { Refs::default() };
        Refereeing { id: crate::model::new_id("V"), created_at: crate::time::now_iso(), title: script.title.clone(), pages: script.pages.len(), read_to: script.pages.len(), sections: !script.names.is_empty(), plan, steps: vec![Step::default()], refs, ..Default::default() }
    }

    pub fn referee(&self, id: usize) -> Option<&Referee> {
        self.referees.iter().find(|referee| referee.id == id)
    }

    /// Every comment of the record, in the order of the referees.
    pub fn comments(&self) -> impl Iterator<Item = &Comment> {
        self.referees.iter().flat_map(|referee| referee.report.comments.iter())
    }

    /// The comments that stand (not struck out): the important ones, and the others.
    pub fn counts(&self) -> (usize, usize) {
        let standing: Vec<&Comment> = self.comments().filter(|comment| !comment.cut).collect();
        (standing.iter().filter(|comment| comment.major).count(), standing.iter().filter(|comment| !comment.major).count())
    }

    /// Strike a comment out, or take it up again.
    pub fn cut(&mut self, id: usize, cut: bool) {
        for comment in self.referees.iter_mut().flat_map(|referee| referee.report.comments.iter_mut()).filter(|comment| comment.id == id) { comment.cut = cut }
    }

    /// The step of a kind (and of a referee, a reading or a part).
    pub fn step(&self, kind: Kind, of: usize) -> Option<&Step> {
        self.steps.iter().find(|step| step.kind == kind && step.of == of)
    }

    /// Where the steps of a kind stand together: failed when one did and none waits, done when all are.
    pub fn state_of(&self, kind: Kind) -> Option<State> {
        let states: Vec<State> = self.steps.iter().filter(|step| step.kind == kind).map(|step| step.state).collect();
        if states.is_empty() { return None }
        Some(if states.contains(&State::Working) { State::Working } else if states.contains(&State::Waiting) { State::Waiting } else if states.contains(&State::Failed) { State::Failed } else { State::Done })
    }

    /// A referee the person asks for by what they are: they write a report of their own from the text, in either
    /// way of reviewing. None before the manuscript was read, or without words.
    pub fn add_referee(&mut self, role: &str) -> Option<usize> {
        let role = role.split_whitespace().collect::<Vec<_>>().join(" ");
        if role.is_empty() || self.brief.is_none() { return None }
        let id = self.referees.iter().map(|referee| referee.id).max().unwrap_or(0) + 1;
        self.referees.push(Referee { id, role, own: true, ..Default::default() });
        // Before the verdict, which waits for everything else.
        let at = self.steps.iter().position(|step| step.kind == Kind::Verdict).unwrap_or(self.steps.len());
        self.steps.insert(at, Step { kind: Kind::Review, of: id, ..Default::default() });
        Some(id)
    }

    fn settled(&self, kind: Kind) -> bool {
        self.steps.iter().filter(|step| step.kind == kind).all(|step| matches!(step.state, State::Done | State::Failed))
    }

    /// Whether a step can be done now: the reading first, a report once the journal was looked at, the sentences
    /// once the list was looked up, the verdict last.
    fn ready(&self, at: usize) -> bool {
        let step = &self.steps[at];
        if step.state != State::Waiting { return false }
        match step.kind {
            Kind::Read => true,
            Kind::Claims => self.brief.is_some() && self.settled(Kind::References),
            // A referee is handed what the journal published, so a report waits for that to be found or to fail.
            Kind::Review => self.brief.is_some() && self.settled(Kind::Journal),
            Kind::Verdict => self.brief.is_some() && self.steps.iter().filter(|other| other.kind != Kind::Verdict && !(other.kind == Kind::Review && self.referee(other.of).is_some_and(|referee| referee.own))).all(|other| matches!(other.state, State::Done | State::Failed)),
            _ => self.brief.is_some(),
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
        let referee = match step.kind {
            Kind::Read => None,
            Kind::Review => self.referee(step.of).cloned(),
            _ => self.referees.first().cloned(),
        };
        let entries = match step.kind {
            Kind::References => self.refs.entries.iter().skip(step.of * CHUNK).take(CHUNK).cloned().collect(),
            Kind::Claims | Kind::Novelty => self.refs.entries.clone(),
            _ => vec![],
        };
        let verdict = step.kind == Kind::Verdict;
        Some(Job {
            step: at,
            kind: step.kind,
            of: step.of,
            title: self.title.clone(),
            plan: self.plan.clone(),
            brief: self.brief.clone().unwrap_or_default(),
            referee: referee.unwrap_or_default(),
            entries,
            style: self.refs.style,
            comments: if verdict { self.referees.first().map_or(vec![], |referee| referee.report.comments.iter().filter(|comment| !comment.cut).cloned().collect()) } else { vec![] },
            checks: if verdict { self.checks_in_words() } else { String::new() },
            peers: if step.kind == Kind::Review { self.peers.clone() } else { Peers::default() },
        })
    }

    /// Whether nothing waits that could be done and nothing is being done.
    pub fn done(&self) -> bool {
        self.queue().is_empty() && !self.steps.iter().any(|step| step.state == State::Working)
    }

    /// The steps that did not come.
    pub fn failed(&self) -> Vec<&Step> {
        self.steps.iter().filter(|step| step.state == State::Failed).collect()
    }

    /// Whether `retry` would have something wait again: a step that did not come, or an entry of the list that could not be asked.
    pub fn retriable(&self) -> bool {
        !self.failed().is_empty() || self.refs.entries.iter().any(|entry| entry.looked == Looked::Failed)
    }

    /// Have every step that did not come wait again. Whether there was one.
    pub fn retry(&mut self) -> bool {
        let mut any = false;
        // A part of the list counts as done when some of it was asked: its entries that were not are asked again too.
        let unasked: Vec<usize> = self.refs.entries.iter().filter(|entry| entry.looked == Looked::Failed).map(|entry| entry.n / CHUNK).collect();
        for step in self.steps.iter_mut().filter(|step| step.state == State::Failed || (step.kind == Kind::References && step.state == State::Done && unasked.contains(&step.of))) {
            (step.state, any) = (State::Waiting, true);
            step.error.clear();
        }
        // A verdict written without what failed is written anew once that came.
        if any && let Some(verdict) = self.steps.iter_mut().find(|step| step.kind == Kind::Verdict && step.state == State::Done) { verdict.state = State::Waiting }
        any
    }

    /// A step that was handed out and did not come for a reason of the moment (`Outcome::unreached`) waits again,
    /// and what waits for it goes on waiting. Of a part of the reference list, the entries that were looked up are kept.
    pub fn put_back(&mut self, at: usize, outcome: Outcome) {
        self.spent.add(outcome.spent);
        if let Came::References(looked) = outcome.came { self.keep_looked(looked.into_iter().filter(|entry| entry.looked != Looked::Failed).collect()) }
        if let Some(step) = self.steps.get_mut(at).filter(|step| step.state == State::Working) { step.state = State::Waiting }
    }

    fn keep_looked(&mut self, looked: Vec<Entry>) {
        for entry in looked {
            if let Some(kept) = self.refs.entries.get_mut(entry.n) { (kept.looked, kept.differs, kept.record, kept.error) = (entry.looked, entry.differs, entry.record, entry.error) }
        }
    }

    /// A record read back after the program was closed while it worked: what was being done waits again.
    pub fn resumed(mut self) -> Refereeing {
        for step in self.steps.iter_mut().filter(|step| step.state == State::Working) { step.state = State::Waiting }
        self
    }

    /// How many steps there are once the manuscript was read, and how many of them are through.
    pub fn progress(&self) -> (usize, usize) {
        (self.steps.iter().filter(|step| matches!(step.state, State::Done | State::Failed)).count(), self.steps.len())
    }

    fn next_comment(&self) -> usize {
        self.comments().map(|comment| comment.id).max().unwrap_or(0) + 1
    }

    /// The steps that follow the editor's reading.
    fn plan_steps(&mut self) {
        // The journal first: the reports wait for it, and it asks a database before it asks the model.
        if venue(&self.plan.journal).is_some() { self.steps.push(Step { kind: Kind::Journal, ..Default::default() }) }
        match self.plan.mode {
            Mode::Quick => self.steps.extend(self.referees.iter().map(|referee| Step { kind: Kind::Review, of: referee.id, ..Default::default() })),
            Mode::Picky => {
                self.steps.extend((0..LENSES.len()).map(|of| Step { kind: Kind::Lens, of, ..Default::default() }));
                self.steps.extend((0..self.refs.entries.len().div_ceil(CHUNK)).map(|of| Step { kind: Kind::References, of, ..Default::default() }));
                // The search for earlier work before the sentences, which wait for the list: it can start at once.
                self.steps.push(Step { kind: Kind::Novelty, ..Default::default() });
                if !self.refs.entries.is_empty() && self.refs.style != Style::Unknown { self.steps.push(Step { kind: Kind::Claims, ..Default::default() }) }
                self.steps.push(Step { kind: Kind::Verdict, ..Default::default() });
            }
        }
    }

    /// Put what a step came to into the record.
    pub fn finish(&mut self, at: usize, outcome: Outcome) {
        let Some(step) = self.steps.get(at).cloned() else { return };
        self.spent.add(outcome.spent);
        let mut next = self.next_comment();
        let mut numbered = |comments: &mut Vec<Comment>| {
            for comment in comments.iter_mut() {
                comment.id = next;
                next += 1;
            }
        };
        let failed = match outcome.came {
            Came::Read(Ok(read)) => {
                if !read.title.is_empty() { self.title = read.title }
                (self.brief, self.read_to) = (Some(read.brief), read.read_to);
                // Read anew after a failure further on, the referees there are stay.
                if self.referees.is_empty() {
                    self.referees = read.referees;
                    self.plan_steps();
                }
                None
            }
            Came::Review(Ok(mut report)) => {
                numbered(&mut report.comments);
                if let Some(referee) = self.referees.iter_mut().find(|referee| referee.id == step.of) { referee.report = report }
                None
            }
            Came::Lens(Ok(mut comments)) => {
                let key = LENSES.get(step.of).map_or("", |lens| lens.0);
                numbered(&mut comments);
                if let Some(referee) = self.referees.first_mut() {
                    // A reading done again replaces what it noted before.
                    referee.report.comments.retain(|comment| comment.lens != key);
                    referee.report.comments.extend(comments.into_iter().map(|comment| Comment { lens: key.into(), ..comment }));
                }
                None
            }
            Came::References(looked) => {
                let failed = looked.iter().find(|entry| entry.looked == Looked::Failed).map(|entry| entry.error.clone());
                self.keep_looked(looked);
                // A part none of which could be asked did not come; one entry that could not is said on its own line.
                failed.filter(|_| self.refs.entries.iter().skip(step.of * CHUNK).take(CHUNK).all(|entry| entry.looked == Looked::Failed))
            }
            Came::Claims(Ok((claims, entries))) => {
                self.refs.claims = claims;
                for entry in entries.into_iter().filter(|entry| entry.record.is_some()) {
                    if let Some(kept) = self.refs.entries.get_mut(entry.n) { kept.record = entry.record }
                }
                None
            }
            Came::Novelty(Ok(novelty)) => {
                self.novelty = novelty;
                None
            }
            Came::Verdict(Ok(verdict)) => {
                if let Some(referee) = self.referees.first_mut() {
                    referee.report.comments.retain(|comment| !verdict.drop.contains(&comment.id));
                    (referee.report.summary, referee.report.strengths, referee.report.verdict, referee.report.reason) = (verdict.summary, verdict.strengths, verdict.verdict, verdict.reason);
                }
                None
            }
            Came::Journal(Ok(peers)) => {
                self.peers = peers;
                None
            }
            Came::Read(Err(error)) | Came::Review(Err(error)) | Came::Lens(Err(error)) | Came::Claims(Err(error)) | Came::Novelty(Err(error)) | Came::Verdict(Err(error)) | Came::Journal(Err(error)) => Some(error),
        };
        let step = &mut self.steps[at];
        (step.state, step.error) = match failed {
            Some(error) => (State::Failed, error),
            None => (State::Done, String::new()),
        };
    }

    /// Where a comment stands, in the words of a record.
    fn place(&self, page: Option<usize>, found: bool) -> String {
        match (page, found) {
            (Some(page), true) => format!("（第 {page} {}）", if self.sections { "部分" } else { "页" }),
            (Some(page), false) => format!("（审稿人说在第 {page} {}，原文里没有找到这句话）", if self.sections { "部分" } else { "页" }),
            (None, _) => "（原文里没有找到这句话）".into(),
        }
    }

    /// How the reference list was looked up, as counts: looked up, found, differing, missing, not asked.
    pub fn looked(&self) -> (usize, usize, usize, usize, usize) {
        let count = |looked: Looked| self.refs.entries.iter().filter(|entry| entry.looked == looked).count();
        let (found, differs, missing, failed) = (count(Looked::Found), count(Looked::Differs), count(Looked::Missing), count(Looked::Failed));
        (found + differs + missing, found, differs, missing, failed)
    }

    /// The entries that were cut short and so not looked up.
    pub fn short(&self) -> usize {
        self.refs.entries.iter().filter(|entry| entry.looked == Looked::Short).count()
    }

    /// The entries whose work was retracted or stands under an expression of concern, with the record that says so.
    pub fn retracted(&self) -> Vec<(&Entry, &Paper)> {
        self.refs.entries.iter().filter_map(|entry| Some((entry, entry.record.as_ref().filter(|record| crate::retraction::grave(&record.notice))?))).collect()
    }

    /// The entries the text never cites, when the way it cites can be read and the list was cut whole.
    pub fn uncited(&self) -> Vec<&Entry> {
        if self.refs.style == Style::Unknown { return vec![] }
        self.refs.entries.iter().filter(|entry| entry.cited == 0 && !entry.partial).collect()
    }

    /// The journal's articles of the manuscript's kind and how the manuscript stands beside them, in words. Nothing
    /// before the journal was looked at, or without one.
    pub fn peers_in_words(&self) -> String {
        let peers = &self.peers;
        if peers.journal.is_empty() { return String::new() }
        let journal = if peers.metrics.is_empty() { format!("《{}》", peers.journal) } else { format!("《{}》（{}）", peers.journal, peers.metrics) };
        let years = format!("{}–{}", peers.years.0, peers.years.1);
        if peers.held == Some(0) { return format!("期刊对照：稿件投的是{journal}。Europe PMC 里没有这本期刊 {years} 年的文章（它主要收生命科学和医学的期刊），没有对照。\n") }
        if peers.articles.is_empty() { return format!("期刊对照：稿件投的是{journal}。在 Europe PMC 里检索了本刊 {years} 年发表的文章，没有读到与稿件同类的，没有对照。\n") }
        let mut words = format!("期刊对照：稿件投的是{journal}。在 Europe PMC 里检索了本刊 {years} 年发表的文章，有 {} 篇与稿件同类（只读了它们的摘要）：\n", peers.articles.len());
        for (n, peer) in peers.articles.iter().enumerate() {
            words.push_str(&format!("- J{} {} ({}) {}.{} {}{}\n", n + 1, first_author(&peer.paper), peer.paper.year.map_or("n.d.".into(), |year| year.to_string()), peer.paper.title.trim_end_matches('.'), if peer.paper.doi.is_empty() { String::new() } else { format!(" doi:{}", peer.paper.doi) }, peer.note, if peer.quote.is_empty() { String::new() } else { format!(" 摘要原文：“{}”{}", peer.quote, if peer.found { "" } else { "（摘要里没有找到这句话）" }) }));
        }
        words.push_str(&format!("编辑的对照：{}。{}\n", peers.standing.label(), peers.summary));
        if !peers.lacks.is_empty() { words.push_str(&format!("同刊同类文章做到了、稿件没有做到的：\n{}\n", peers.lacks.iter().map(|lack| format!("- {lack}")).collect::<Vec<_>>().join("\n"))) }
        if !peers.adds.is_empty() { words.push_str(&format!("稿件做到了、这些文章没有的：\n{}\n", peers.adds.iter().map(|add| format!("- {add}")).collect::<Vec<_>>().join("\n"))) }
        words
    }

    /// What was looked up, in words: for the verdict, and a part of `record`.
    pub fn checks_in_words(&self) -> String {
        let mut words = self.peers_in_words();
        if self.plan.mode == Mode::Quick { return words }
        let (looked, found, differs, missing, failed) = self.looked();
        if self.refs.entries.is_empty() {
            words.push_str("参考文献表：没有在稿件里认出参考文献表，未核对。\n");
        } else if looked + failed > 0 {
            words.push_str(&format!("参考文献表：核对了 {looked} 条（按题目在 Crossref 里查），{found} 条查到且相符，{differs} 条查到但与记录不符，{missing} 条没有查到{}{}。\n", if failed > 0 { format!("，{failed} 条因为网络没有查成") } else { String::new() }, if self.refs.more + self.short() > 0 { format!("；另有 {} 条没有核对", self.refs.more + self.short()) } else { String::new() }));
            for (entry, record) in self.retracted() {
                let about = if record.doi.is_empty() { String::new() } else { format!("（doi:{}）", record.doi) };
                words.push_str(&format!("- {} {}{about}：{}\n", if record.notice == "retracted" { "已被撤稿" } else { "有关注声明" }, entry_name(entry), entry.text));
            }
            for entry in self.refs.entries.iter().filter(|entry| entry.looked == Looked::Differs) {
                words.push_str(&format!("- 与记录不符 {}：{}。稿件写的是：{}\n", entry_name(entry), entry.differs.iter().map(differ_words).collect::<Vec<_>>().join("；"), entry.text));
            }
            for entry in self.refs.entries.iter().filter(|entry| entry.looked == Looked::Missing) {
                words.push_str(&format!("- 没有查到 {}：{}\n", entry_name(entry), entry.text));
            }
            if missing > 0 { words.push_str("（没有查到不等于写错：书、学位论文、软件、网页和一些预印本在 Crossref 里查不到；期刊论文查不到，才可能是题目写错或文献不存在。）\n") }
        }
        if !self.refs.unlisted.is_empty() { words.push_str(&format!("正文引用了、参考文献表里没有的：{}。\n", self.refs.unlisted.join("、"))) }
        let uncited = self.uncited();
        if !uncited.is_empty() { words.push_str(&format!("参考文献表里列了、正文没有引用的：{}。\n", uncited.iter().map(|entry| entry_name(entry)).collect::<Vec<_>>().join("、"))) }
        let doubted: Vec<&Claim> = self.refs.claims.iter().filter(|claim| matches!(claim.support, Support::Partial | Support::Unsupported)).collect();
        if !self.refs.claims.is_empty() {
            words.push_str(&format!("引用是否支持所述：抽了 {} 句带引用的话，对照被引文献的摘要（只对照了摘要），{} 句有出入。\n", self.refs.claims.len(), doubted.len()));
            for claim in doubted {
                let entry = self.refs.entries.get(claim.entry);
                words.push_str(&format!("- {}（第 {} {}）“{}” 引用 {}：{}{}\n", if claim.support == Support::Unsupported { "不支持" } else { "只支持一部分" }, claim.page, if self.sections { "部分" } else { "页" }, claim.sentence, entry.map_or(String::new(), entry_name), claim.note, if claim.quote.is_empty() { String::new() } else { format!(" 摘要原文：“{}”{}", claim.quote, if claim.found { "" } else { "（摘要里没有找到这句话）" }) }));
            }
        }
        if !self.novelty.searched.is_empty() {
            words.push_str(&format!("已有工作：在文献数据库里检索了 {} 次", self.novelty.searched.len()));
            if self.novelty.related.is_empty() {
                words.push_str("，没有读到与稿件新意直接有关的文献（没有读到不等于没有人做过）。\n");
            } else {
                words.push_str(&format!("，有 {} 篇与稿件的新意有关：\n", self.novelty.related.len()));
                for related in &self.novelty.related {
                    words.push_str(&format!("- {}，{}：{} ({}) {}. {}{} {}{}\n", related.bearing.label(), if related.listed { "稿件已引用" } else { "稿件没有引用" }, first_author(&related.paper), related.paper.year.map_or("n.d.".into(), |year| year.to_string()), related.paper.title, related.paper.journal, if related.paper.doi.is_empty() { String::new() } else { format!(" doi:{}", related.paper.doi) }, related.note, if related.quote.is_empty() { String::new() } else { format!(" 摘要原文：“{}”{}", related.quote, if related.found { "" } else { "（摘要里没有找到这句话）" }) }));
                }
            }
        }
        words
    }

    /// The whole record as text, the comments the person struck out left off: what is handed to a conversation and
    /// what is copied out.
    pub fn record(&self) -> String {
        let mut record = format!("# 审稿记录：《{}》\n\n", self.title);
        record.push_str(&match self.plan.mode {
            Mode::Quick => format!("方式：快速（{} 位不同专长的审稿人各自独立审，只依据正文）。", self.referees.len()),
            Mode::Picky => "方式：挑刺（一位严格的审稿人分几遍细读，并核对了参考文献和已有工作）。".to_string(),
        });
        record.push_str(match self.plan.angle {
            Angle::Referee => "角度：用户受邀审这份稿件。\n",
            Angle::Author => "角度：稿件是用户自己的，还没有投出去。\n",
        });
        if self.read_to < self.pages { record.push_str(&format!("稿件太长：只读了前 {} {}（共 {}）。\n", self.read_to, if self.sections { "部分" } else { "页" }, self.pages)) }
        if let Some(venue) = venue(&self.plan.journal) { record.push_str(&format!("投稿的期刊：{}。\n", venue.named())) }
        if !self.plan.note.is_empty() { record.push_str(&format!("用户的要求：{}\n", self.plan.note)) }
        if let Some(brief) = &self.brief {
            record.push_str(&format!("\n## 稿件概述\n\n{}（{}，{}）\n", brief.summary, brief.field, brief.kind));
            if !brief.claims.is_empty() { record.push_str(&format!("\n主要结论：\n{}\n", brief.claims.iter().map(|claim| format!("- {claim}")).collect::<Vec<_>>().join("\n"))) }
        }
        for referee in &self.referees {
            let report = &referee.report;
            record.push_str(&format!("\n## 审稿人 R{}：{}{}\n\n", referee.id, referee.role, if referee.field.is_empty() { String::new() } else { format!("（{}）", referee.field) }));
            if report.verdict != Verdict::Unsaid { record.push_str(&format!("结论：{}。{}\n\n", report.verdict.label(), report.reason)) }
            if !report.summary.is_empty() { record.push_str(&format!("{}\n", report.summary)) }
            if !report.strengths.is_empty() { record.push_str(&format!("\n优点：\n{}\n", report.strengths.iter().map(|strength| format!("- {strength}")).collect::<Vec<_>>().join("\n"))) }
            for (major, name) in [(true, "重要意见"), (false, "次要意见")] {
                let comments: Vec<&Comment> = ordered(&report.comments).into_iter().filter(|comment| comment.major == major && !comment.cut).collect();
                if comments.is_empty() { continue }
                record.push_str(&format!("\n{name}：\n"));
                for comment in comments {
                    let lens = LENSES.iter().find(|lens| lens.0 == comment.lens).map_or(String::new(), |lens| format!("〔{}〕", lens.1));
                    record.push_str(&format!("- C{} {lens}**{}**：{}", comment.id, comment.title, comment.body));
                    if !comment.quote.is_empty() { record.push_str(&format!(" 针对的原文{}：“{}”", self.place(comment.page, comment.found), comment.quote)) }
                    if !comment.ask.is_empty() { record.push_str(&format!(" {}：{}", if self.plan.angle == Angle::Author { "可以这样改" } else { "需要作者回应" }, comment.ask)) }
                    record.push('\n');
                }
            }
        }
        let checks = self.checks_in_words();
        if !checks.is_empty() { record.push_str(&format!("\n## 核对\n\n{checks}")) }
        record
    }

    /// What the conversation beside the record is asked to write from it, by the side the person is on.
    pub fn digest_request(&self) -> &'static str {
        match self.plan.angle {
            Angle::Referee => "依据这份审稿记录，替我起草一份可以交给编辑的审稿报告：先用一段概括稿件做了什么和我的总体评价，再分「主要问题」和「次要问题」逐条列出（合并几位审稿人重复的意见，每条写明针对稿件的哪一处、需要作者做什么），最后给出建议（接受、小修、大修或拒稿）和理由。只用记录里有的意见；原文里没有找到引句的意见要标出来，提醒我先核对。",
            Angle::Author => "依据这份审稿记录，替我排一份投稿前的修改计划：把几位审稿人重复的意见合并，按「不改就过不了审」「应该改」「可以不理会（说明理由）」分三组，每条写明针对稿件的哪一处、具体怎么改、大约要补什么数据或分析；最后列出审稿人最可能追问的三个问题和我可以怎么回答。只用记录里有的意见；原文里没有找到引句的意见要标出来，提醒我先核对。",
        }
    }
}

/// An entry as a line of words names it: its number, or its first author and year.
pub fn entry_name(entry: &Entry) -> String {
    match entry.number {
        Some(number) => format!("[{number}]"),
        None => {
            let year = YEAR.captures(&entry.text).map_or(String::new(), |found| format!(" {}", &found[1]));
            format!("{}{year}", family(&entry.text))
        }
    }
}

fn differ_words(differ: &Differ) -> String {
    match differ {
        Differ::Year(written, record) => format!("年份写的是 {written}，查到的记录是 {record}"),
        Differ::Author(family) => format!("查到的记录第一作者是 {family}，这一条里没有这个姓"),
    }
}

/// A report's comments as they are read: the important ones first, and within a strict review by reading.
pub fn ordered(comments: &[Comment]) -> Vec<&Comment> {
    let lens = |comment: &Comment| LENSES.iter().position(|lens| lens.0 == comment.lens).unwrap_or(LENSES.len());
    let mut ordered: Vec<&Comment> = comments.iter().collect();
    ordered.sort_by_key(|comment| (!comment.major, lens(comment), comment.id));
    ordered
}

// ---- the manuscript's text

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b((?:1[89]|20)\d\d)[a-z]?\b").unwrap());
/// Numbers in square brackets as a text cites by them: `[12]`, `[3–5]`, `[1, 2]`.
static BRACKETED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d{1,3}(?:\s*[,;–—\-]\s*\d{1,3})*)\]").unwrap());
/// A name and a year as a text cites by them: "Hao et al., 2024", "Grün and van Oudenaarden (2015)", "Li (2020)", "(Li, 2020".
static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{Lu}['’]?\p{Ll}[\p{L}'’\-]*)(?:\s+et\s+al\.?|\s+(?:and|&)\s+(?:(?:van|von|de|der|den|di|du|da|la|le)\s+)*\p{Lu}[\p{L}'’\-]+),?\s+\(?((?:1[89]|20)\d\d)|(\p{Lu}['’]?\p{Ll}[\p{L}'’\-]*)\s+\(((?:1[89]|20)\d\d)|[(;]\s*(\p{Lu}['’]?\p{Ll}[\p{L}'’\-]*),\s+((?:1[89]|20)\d\d)").unwrap());

/// The names and years a text cites by (`NAMED`). A year that runs on is none: a grant's number ("China
/// (2016YFD0102000)"), the years of a project ("ProCoGen, 2012–2015").
fn named_in(text: &str) -> Vec<(String, i32)> {
    NAMED.captures_iter(text).filter_map(|found| {
        let (name, year) = (1..=5).step_by(2).find_map(|n| found.get(n).zip(found.get(n + 1)))?;
        let after = text[year.end()..].chars().next();
        if after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '–' | '—' | '-' | '/')) || NO_NAMES.contains(&name.as_str()) { return None }
        Some((name.as_str().to_string(), year.as_str().parse().ok()?))
    }).collect()
}
/// Words that stand where a name would and are none.
const NO_NAMES: [&str; 22] = ["Figure", "Fig", "Figs", "Table", "Tables", "Supplementary", "Since", "In", "During", "From", "Until", "After", "Before", "Between", "Version", "Release", "January", "June", "July", "March", "April", "December"];

/// A page without the line numbers a manuscript is printed with for its referees: a number at the start of most
/// lines, each one more than the last. A page whose lines are not numbered so is given back as it is.
pub fn unnumbered(page: &str) -> String {
    let lines: Vec<&str> = page.split('\n').collect();
    let number = |line: &str| -> Option<(u32, usize)> {
        let line = line.trim_start();
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 4 { return None }
        let rest = &line[digits..];
        (rest.is_empty() || rest.starts_with(' ')).then(|| (line[..digits].parse().unwrap_or(0), digits))
    };
    let numbered: Vec<(usize, u32)> = lines.iter().enumerate().filter_map(|(at, line)| number(line).map(|(n, _)| (at, n))).collect();
    let written = lines.iter().filter(|line| !line.trim().is_empty()).count();
    let follows = numbered.windows(2).filter(|pair| pair[1].1 == pair[0].1 + 1).count();
    if numbered.len() < 8 || follows * 10 < (numbered.len() - 1) * 7 || numbered.len() * 2 < written { return page.to_string() }
    // Only the numbers that count on from their neighbour: a line of the text may begin with a number of its own.
    let counts: Vec<usize> = numbered.iter().enumerate().filter(|(k, (_, n))| (*k > 0 && numbered[k - 1].1 + 1 == *n) || numbered.get(k + 1).is_some_and(|next| next.1 == n + 1)).map(|(_, (at, _))| *at).collect();
    let mut out: Vec<String> = vec![];
    for (at, line) in lines.iter().enumerate() {
        if !counts.contains(&at) {
            out.push(line.to_string());
            continue;
        }
        let trimmed = line.trim_start();
        let rest = trimmed[number(line).map_or(0, |(_, digits)| digits)..].trim_start();
        // A number alone on its line stood in the margin of the line after it.
        if !rest.is_empty() { out.push(rest.to_string()) }
    }
    out.join("\n")
}

/// The manuscript with its reference list set apart: the pages as they are read (the list's part of a page blank,
/// so a page keeps its number), the list's entries as far as they could be cut, and everything from the list's
/// heading on as it stands (`tail`). The cutter leaves an entry out rather than cut one wrong, so whether a work
/// is in the list is asked of `tail`, never of the entries.
struct Parted {
    body: Vec<String>,
    entries: Vec<Cut>,
    tail: String,
}

/// An entry as it was cut: its number, its page from 1, its words, and whether it was cut in the middle of its authors.
struct Cut {
    number: Option<u32>,
    page: usize,
    text: String,
    partial: bool,
}

/// The entries cut from `text` (a page, or what of it follows the list's heading), with where each ends.
fn cut(text: &str, page: usize) -> Vec<(usize, Cut)> {
    reflist::numbered_entries(text).into_iter().map(|(number, range, words)| {
        // What stands before it says whether an entry ended there: authors run on over a comma, an `&`, an "and".
        let before = text[..range.start].trim_end();
        let partial = number.is_none() && (before.ends_with([',', '&', ';']) || before.ends_with(" and"));
        (range.end, Cut { number, page, text: words, partial })
    }).collect()
}

fn is_references_heading(line: &str) -> bool {
    let line = line.trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ' ' | '#')).trim_end_matches([':', '：', '.']).trim().to_lowercase();
    matches!(line.as_str(), "references" | "reference" | "literature cited" | "bibliography" | "references and notes" | "works cited" | "references cited" | "参考文献" | "引用文献")
}

fn parted(script: &Script) -> Parted {
    let pages = &script.pages;
    let mut body: Vec<String> = pages.clone();
    let mut entries = vec![];
    if !script.names.is_empty() {
        // Sections: the one named as the list is the list, each of its paragraphs an entry.
        let Some(at) = script.names.iter().rposition(|name| is_references_heading(name)) else { return Parted { body, entries, tail: String::new() } };
        let found = cut(&pages[at], at + 1);
        if found.len() >= 2 {
            entries.extend(found.into_iter().map(|(_, entry)| entry));
        } else {
            entries.extend(pages[at].lines().map(str::trim).filter(|line| reflist::reads_as_entry(line)).map(|line| Cut { number: None, page: at + 1, text: line.to_string(), partial: false }));
        }
        body[at].clear();
        return Parted { body, entries, tail: pages[at].clone() };
    }
    // Pages: a heading of the list is one after which entries are cut, on its page or the next. The last such, past the
    // manuscript's first pages: a supplement after the list may have a list of its own, the main text's is the first of them.
    let mut headings: Vec<(usize, usize)> = vec![];
    for (at, page) in pages.iter().enumerate().skip(pages.len() / 5) {
        let mut offset = 0;
        for line in page.split('\n') {
            if is_references_heading(line) { headings.push((at, offset)) }
            offset += line.len() + 1;
        }
    }
    let lists = |&(at, offset): &(usize, usize)| reflist::numbered_entries(&pages[at][offset.min(pages[at].len())..]).len() + pages.get(at + 1).map_or(0, |next| reflist::numbered_entries(next).len()) >= 3;
    // A list under no heading the page's text has (one set as a picture, or in spaced capitals): from the first
    // entry of the first page that is mostly entries.
    let unheaded = || (pages.len() / 5..pages.len()).find_map(|at| {
        let found = reflist::numbered_entries(&pages[at]);
        (found.len() >= 5).then(|| (at, found[0].1.start))
    });
    let Some((first, offset)) = headings.into_iter().find(lists).or_else(unheaded) else { return Parted { body, entries, tail: String::new() } };
    let offset = offset.min(pages[first].len());
    let tail = format!("{}\n{}", &pages[first][offset..], pages[first + 1..].join("\n"));
    let (mut last, mut end) = (first, offset);
    for (at, page) in pages.iter().enumerate().skip(first) {
        let from = if at == first { offset } else { 0 };
        let found = cut(&page[from..], at + 1);
        if found.is_empty() {
            // The heading at a page's foot, its list on the next.
            if at == first { continue }
            break;
        }
        (last, end) = (at, from + found.last().map_or(0, |(end, _)| *end));
        entries.extend(found.into_iter().map(|(_, entry)| entry));
    }
    // What stands after the list (methods, legends, a supplement) is read; a page of the list between its first and
    // its last is the list's whole, whatever of it was cut.
    for at in first..=last {
        let from = if at == first { offset } else { 0 };
        let to = if at < last { pages[at].len() } else { end.max(from).min(pages[at].len()) };
        body[at] = format!("{}{}", &pages[at][..from], &pages[at][to..]);
    }
    Parted { body, entries, tail }
}

/// The body as it is handed to a model: each page under its mark, pages past `TEXT` characters left out. The text,
/// and the last page given.
fn text_of(script: &Script, body: &[String]) -> (String, usize) {
    let (mut out, mut read_to, mut size) = (String::new(), 0, 0);
    for (n, page) in body.iter().enumerate() {
        let page = page.trim();
        let length = page.chars().count();
        if size + length > TEXT && n > 0 { break }
        if !page.is_empty() {
            let name = script.names.get(n).map_or(String::new(), |name| format!(" {name}"));
            out.push_str(&format!("[p.{}{name}]\n{page}\n\n", n + 1));
        }
        (size, read_to) = (size + length, n + 1);
    }
    (out, read_to)
}

/// A manuscript's body as a model is handed it, its reference list taken off: for whoever else reads one (核查).
pub(crate) fn body_text(script: &Script) -> (String, usize) {
    text_of(script, &parted(script).body)
}

/// A text's sentences, its lines made one.
fn sentences(text: &str) -> Vec<String> {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    let (mut out, mut start) = (vec![], 0);
    for at in 0..chars.len() {
        let c = chars[at];
        let ends = match c {
            '。' | '！' | '？' => true,
            '.' | '!' | '?' => {
                let next = chars.get(at + 1) == Some(&' ') && chars.get(at + 2).is_some_and(|after| after.is_uppercase() || (!after.is_ascii() && after.is_alphabetic()) || matches!(after, '[' | '(' | '“' | '"'));
                // The word the stop ends: an abbreviation or an initial ends no sentence.
                let word: String = chars[start..at].iter().rev().take_while(|c| !c.is_whitespace()).collect::<Vec<_>>().into_iter().rev().collect();
                let short = matches!(word.trim_start_matches('(').to_lowercase().as_str(), "al" | "fig" | "figs" | "e.g" | "i.e" | "vs" | "cf" | "dr" | "no" | "spp" | "sp" | "approx" | "eq" | "ref" | "refs" | "et" | "ca") || (word.chars().count() == 1 && word.chars().all(char::is_uppercase));
                next && !(c == '.' && short)
            }
            _ => false,
        };
        if ends {
            out.push(chars[start..=at].iter().collect::<String>().trim().to_string());
            start = at + 1;
        }
    }
    if start < chars.len() { out.push(chars[start..].iter().collect::<String>().trim().to_string()) }
    out.into_iter().filter(|sentence| !sentence.is_empty()).collect()
}

/// The numbers a bracket cites: `3–5` is 3, 4 and 5.
fn cited_numbers(inside: &str) -> Vec<u32> {
    let mut numbers = vec![];
    for part in inside.split([',', ';']) {
        let ends: Vec<u32> = part.split(['–', '—', '-']).filter_map(|n| n.trim().parse().ok()).collect();
        match ends[..] {
            [one] => numbers.push(one),
            [from, to] if from < to && to - from <= 40 => numbers.extend(from..=to),
            _ => {}
        }
    }
    numbers
}

/// The family name an entry of a list by author opens with: "Hao" of "Hao, Y., Stuart, T.", "van Oudenaarden" of
/// "van Oudenaarden, A.", "Shaw" of "Shaw R, Tian X".
fn family(entry: &str) -> String {
    let head: String = entry.split([',', '.', '(']).next().unwrap_or("").chars().take(48).collect();
    let mut words: Vec<&str> = head.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|word| word.chars().count() <= 3 && word.chars().all(char::is_uppercase)) { words.pop(); }
    if words.len() > 4 { words.truncate(1) }
    words.join(" ")
}

/// Letters and digits of plain ASCII, lowercase: what a name is compared by, however its accents were written.
fn fold(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn years(text: &str) -> Vec<i32> {
    YEAR.captures_iter(text).filter_map(|found| found[1].parse().ok()).collect()
}

/// Whether a name the text cites by is an entry's: its family name, or the last word of one with particles.
fn names(entry: &Entry, name: &str) -> bool {
    let (own, name) = (family(&entry.text), fold(name));
    !name.is_empty() && (fold(&own) == name || own.split_whitespace().last().is_some_and(|last| fold(last) == name))
}

/// Whether an entry's words hold a title to ask by: two words or more written small, as a title's are and the names,
/// initials and journal abbreviations around it are not. One the cutter ended at the foot of a column ("Li, H.,
/// Handsaker, B., et al. (2009).") has none, nor has a package named by its capitals ("vcd: Visualizing Categorical
/// Data. R Package Version 1.4–9"), which Crossref does not hold either.
fn titled(entry: &str) -> bool {
    entry.chars().filter(|c| crate::structure::is_cjk(*c)).count() >= 8 || entry.split(|c: char| !c.is_alphabetic()).filter(|word| word.chars().count() >= 4 && word.chars().all(char::is_lowercase)).count() >= 2
}

/// The numbers a list's lines open with, as the list stands in the manuscript.
static LABELS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*(?:\[(\d{1,3})\]|\((\d{1,3})\)|(\d{1,3})[.)]|(\d{1,3})\s+\p{Lu})").unwrap());
/// How far after a name its year stands, in characters: in the text that cites, and in an entry of the list.
const NEAR: (usize, usize) = (80, 420);

/// Whether `name` stands in `text` with `year` within `within` characters after it.
fn named_with(text: &str, name: &str, year: i32, within: usize) -> usize {
    if name.is_empty() { return 0 }
    let year = year.to_string();
    text.match_indices(name).filter(|(at, _)| {
        // A whole word: "Li" is not the Li of "Liang".
        let before = text[..*at].chars().next_back().is_none_or(|c| !c.is_alphabetic());
        let rest = &text[at + name.len()..];
        let after = rest.chars().next().is_none_or(|c| !c.is_alphabetic());
        before && after && rest.chars().take(within).collect::<String>().contains(&year)
    }).count()
}

/// The reference list of a manuscript, cut into its entries, with how the text cites and what of the two does not
/// meet: asked of nobody. Both ways round the doubt goes to the manuscript: a work counts as listed when the list's
/// own words name it, cut or not, and as cited when its name and year stand near each other anywhere in the text.
fn listed(script: &Script, most: usize) -> Refs {
    let parted = parted(script);
    let total = parted.entries.len();
    let mut entries: Vec<Entry> = parted.entries.into_iter().take(most).enumerate().map(|(n, cut)| Entry { n, number: cut.number, page: cut.page, looked: if titled(&cut.text) { Looked::Waiting } else { Looked::Short }, text: cut.text, partial: cut.partial, ..Default::default() }).collect();
    let mut refs = Refs { more: total.saturating_sub(most), ..Default::default() };
    if entries.is_empty() { return refs }
    let body = parted.body.join("\n");
    let by_number = entries.iter().filter(|entry| entry.number.is_some()).count() * 10 >= entries.len() * 6;
    let brackets: Vec<u32> = BRACKETED.captures_iter(&body).flat_map(|found| cited_numbers(&found[1])).collect();
    if by_number && brackets.len() >= 3 {
        refs.style = Style::Numbered;
        for entry in entries.iter_mut() { entry.cited = entry.number.map_or(0, |number| brackets.iter().filter(|cited| **cited == number).count()) }
        let labels: Vec<u32> = LABELS.captures_iter(&parted.tail).filter_map(|found| (1..=4).find_map(|n| found.get(n)).and_then(|number| number.as_str().parse().ok())).collect();
        // Said only of a list whose numbers can be read off it: most of 1 to its last stand at the start of a line.
        let last = labels.iter().copied().max().unwrap_or(0);
        if last > 0 && (1..=last).filter(|number| labels.contains(number)).count() as u32 * 10 >= last * 8 {
            let mut unlisted: Vec<u32> = brackets.iter().copied().filter(|number| !labels.contains(number)).collect();
            unlisted.sort_unstable();
            unlisted.dedup();
            refs.unlisted = unlisted.into_iter().map(|number| format!("[{number}]")).collect();
        }
    } else if !by_number {
        let named = named_in(&body);
        if named.len() >= 3 {
            refs.style = Style::AuthorYear;
            for entry in entries.iter_mut() {
                let own = family(&entry.text);
                // By its family name, or the last word of one with particles, as the text may write either.
                let last = own.split_whitespace().last().unwrap_or("").to_string();
                entry.cited = years(&entry.text).into_iter().map(|year| named_with(&body, &own, year, NEAR.0).max(named_with(&body, &last, year, NEAR.0))).max().unwrap_or(0);
            }
            let mut unlisted: Vec<String> = named.iter().filter(|(name, year)| named_with(&parted.tail, name, *year, NEAR.1) == 0).map(|(name, year)| format!("{name} {year}")).collect();
            unlisted.sort();
            unlisted.dedup();
            refs.unlisted = unlisted;
        }
    }
    refs.entries = entries;
    refs
}

/// The sentences that could be set beside what they cite: those that cite one work whose record was found, each
/// with its page and the entry cited, one sentence an entry, in the order of the text.
fn citing(script: &Script, entries: &[Entry], style: Style) -> Vec<(String, usize, usize)> {
    let body = parted(script).body;
    let mut all: Vec<(String, usize, usize)> = vec![];
    for (page, text) in body.iter().enumerate() {
        for sentence in sentences(text) {
            let length = sentence.chars().count();
            if length < SENTENCE.0 || length > SENTENCE.1 { continue }
            let cited: Vec<usize> = match style {
                Style::Numbered => {
                    let numbers: Vec<u32> = BRACKETED.captures_iter(&sentence).flat_map(|found| cited_numbers(&found[1])).collect();
                    numbers.iter().filter_map(|number| entries.iter().find(|entry| entry.number == Some(*number)).map(|entry| entry.n)).collect()
                }
                Style::AuthorYear => named_in(&sentence).into_iter().filter_map(|(name, year)| entries.iter().find(|entry| !entry.partial && years(&entry.text).contains(&year) && names(entry, &name)).map(|entry| entry.n)).collect(),
                Style::Unknown => vec![],
            };
            // One work cited: what the sentence says is said of that work.
            if let [entry] = cited[..] && entries.get(entry).is_some_and(|entry| entry.record.is_some()) && !all.iter().any(|(_, _, other)| *other == entry) { all.push((sentence, page + 1, entry)) }
        }
    }
    all
}

/// `most` of the candidates, spread over the text.
fn spread<T: Clone>(all: &[T], most: usize) -> Vec<T> {
    if all.len() <= most || most == 0 { return all.iter().take(most).cloned().collect() }
    (0..most).map(|k| all[k * all.len() / most].clone()).collect()
}

/// An abstract long enough to judge a sentence by.
fn readable(record: &Paper) -> bool {
    record.abstract_text.chars().count() >= 200
}

/// What an entry writes differently from the record found by its title.
fn differing(entry: &str, partial: bool, record: &Paper) -> Vec<Differ> {
    let mut differs = vec![];
    let written = years(entry);
    if let Some(year) = record.year && !written.is_empty() && !written.iter().any(|written| (written - year).abs() <= 1) {
        // Online first and in print a year apart are one work's two years; further apart, the entry's is not the record's.
        differs.push(Differ::Year(*written.iter().min_by_key(|written| (*written - year).abs()).unwrap_or(&year), year));
    }
    if !partial && let Some((family, given)) = author_names(&record.authors).into_iter().next() {
        let name = if family.is_empty() { given } else { family };
        let key = fold(&name);
        // A name not written in ASCII folds to little: nothing is said of it.
        if key.len() >= 3 && key.len() * 10 >= name.chars().filter(|c| c.is_alphanumeric()).count() * 9 && !fold(entry).contains(&key) { differs.push(Differ::Author(name)) }
    }
    differs
}

// ---- the questions

fn language_note(plan: &Plan) -> String {
    ai::language_name(&plan.language)
}

/// What the manuscript is, said before its text: the editor's brief, and what the person asked for.
fn head(job: &Job) -> String {
    let mut head = format!("稿件《{}》（{}，{}）。编辑的概述：{}\n", job.title, job.brief.field, job.brief.kind, job.brief.summary);
    if !job.brief.claims.is_empty() { head.push_str(&format!("它的主要结论：\n{}\n", job.brief.claims.iter().map(|claim| format!("- {claim}")).collect::<Vec<_>>().join("\n"))) }
    if let Some(venue) = venue(&job.plan.journal) { head.push_str(&format!("它投的期刊：{}。\n", venue.named())) }
    if !job.plan.note.is_empty() { head.push_str(&format!("请你来的人特别交代：{}\n", job.plan.note)) }
    head
}

fn given(script: &Script, read_to: usize) -> String {
    format!("按{}，每{}开头是 [p.N]；参考文献表已去掉{}", script.unit(), script.unit(), if read_to < script.pages.len() { format!("；稿件太长，第 {read_to} {}之后没有给出", script.unit()) } else { String::new() })
}

/// Who a referee is, as the model is told to be them.
pub fn persona(referee: &Referee, plan: &Plan) -> String {
    let who = if referee.field.is_empty() { format!("你是{}。", referee.role) } else { format!("你是{}，专长：{}。", referee.role, referee.field) };
    let strict = if plan.mode == Mode::Picky && !referee.own { "你以严格著称：别的审稿人放过的地方你不放过，含糊的措辞、对不上的数字、没有对照的比较、撑不起结论的证据，你都会指出来。" } else { "" };
    let side = match plan.angle {
        Angle::Referee => "请你来帮忙的人也受邀审这份稿件，你的意见供他写自己的审稿报告时参考。",
        Angle::Author => "请你来的是稿件的作者，稿件还没有投出去：照正式审稿的标准审，一点不放水，他才能在投稿前把问题改掉。",
    };
    let journal = venue(&plan.journal).map_or("一家期刊".to_string(), |venue| format!("期刊《{}》", venue.name));
    format!("{who}{journal}请你审一份稿件，你独立写意见，不知道别的审稿人会说什么。你按真实审稿的习惯读：先看结论站不站得住，再看方法和数据撑不撑得起结论；证据不足的地方直说，不客套，但也不为挑而挑，每条意见都指向稿件里具体的一处。你只依据给你的稿件正文：图和补充材料你看不到，不要断言它们的内容，可以要求作者说明。{strict}{side}按要求只输出一个 JSON 对象，不要任何其他文字。")
}

/// How a comment is written, said in every question that asks for some.
fn comment_note(script: &Script, plan: &Plan) -> String {
    let ask = match plan.angle {
        Angle::Referee => "作者要补什么分析、实验或说明才算回应了这条意见",
        Angle::Author => "投稿前可以怎么改",
    };
    format!("每条意见：severity 取 major（不解决，结论就站不住或稿件无法发表）或 minor（应该改，但不影响主要结论）；title 不超过 20 个字；body 两到四句，说清问题是什么、为什么是问题，里面不要写页码；quote 是稿件里这条意见针对的那一句原文，逐字摘录（不翻译、不改写、不省略、不把几处拼在一起、不跨{unit}），page 是它所在的{unit}的编号；ask 用一句话写{ask}。title、body 和 ask 用{language}写，quote 保持稿件原文的语言。", unit = script.unit(), language = language_note(plan))
}

/// The question of the editor's reading.
pub fn read_prompt(script: &Script, plan: &Plan) -> (String, usize) {
    let (text, read_to) = text_of(script, &parted(script).body);
    let referees = match plan.mode {
        Mode::Quick => format!("请 {} 位审稿人。他们的专长彼此明显不同，合起来覆盖这份稿件最需要内行把关的几个方面（例如它研究的问题本身、它用的方法或统计、它想用到的方向），都是真实审稿里会请到的那类同行；不要「写作专家」「综合评审」这类泛泛的角色。", plan.referees),
        Mode::Picky => "只请 1 位审稿人：在这份稿件的核心方法上最内行、以严格著称的那一类同行。".to_string(),
    };
    let mut note = if plan.note.is_empty() { String::new() } else { format!("\n请你安排审稿的人特别交代：{}（安排审稿人时照顾到）\n", plan.note) };
    if let Some(venue) = venue(&plan.journal) { note.push_str(&format!("\n稿件投的是{}：请的是这本期刊会请到的审稿人。\n", venue.named())) }
    let prompt = format!(
        "下面是一份稿件的正文（{}）：\n\n{text}\n读完它，做两件事（都用{}写）：\n1. 概述这份稿件：title 是它的题目，照稿件原样；field 是它所属的领域，一句话；kind 是稿件的类型（研究论文、方法、综述、短讯……）；summary 用三到五句客观转述它做了什么、用什么材料和方法、得出什么结论，不评价；claims 是它最主要的结论或贡献，一条一句，最多 5 条。\n2. referees：{referees}每位：role 是他的身份（如「数量遗传学家」，不超过 12 个字）；field 是他的专长，一句话；focus 是他会重点盯这份稿件的什么，一句话，要具体到这份稿件。\n{note}\n输出：\n{{\"title\": \"…\", \"field\": \"…\", \"kind\": \"…\", \"summary\": \"…\", \"claims\": [\"…\"], \"referees\": [{{\"role\": \"…\", \"field\": \"…\", \"focus\": \"…\"}}]}}",
        given(script, read_to), language_note(plan)
    );
    (prompt, read_to)
}

/// What a referee is handed of the journal the manuscript is sent to: its articles of the manuscript's kind with
/// their abstracts, before the questions, and by what the verdict is to be measured, in the question of the verdict.
/// Both empty without a journal.
fn measure_note(job: &Job) -> (String, String) {
    let Some(venue) = venue(&job.plan.journal) else { return (String::new(), String::new()) };
    let peers = &job.peers;
    if peers.articles.is_empty() { return (format!("稿件投的是{}；没有检索到本刊近年发表的同类文章。\n\n", venue.named()), format!("verdict 按你对《{}》现在水平的了解来定。", venue.name)) }
    let mut note = format!("稿件投的是{}。下面是本刊 {}–{} 年发表的 {} 篇同类文章（编辑检索的，只有题目和摘要）：本刊近年发表的同类文章就是这个水平。\n\n", venue.named(), peers.years.0, peers.years.1, peers.articles.len());
    for (n, peer) in peers.articles.iter().enumerate() {
        note.push_str(&format!("[J{}] {}（{}，{}）\n{}\n\n", n + 1, peer.paper.title, first_author(&peer.paper), peer.paper.year.map_or("年份不详".into(), |year| year.to_string()), peer.paper.abstract_text.chars().take(PEER_ABSTRACT).collect::<String>()));
    }
    (note, format!("verdict 按《{}》的水平定：把稿件和上面 [J1] 到 [J{}] 这些本刊近年发表的同类文章比。它们你只看到摘要，稿件你看到了全文，所以只比摘要层面比得了的（问题的分量、材料和数据的规模、证据的层次、验证做到哪一步），不要因为正文里才看得到的细节毛病就判稿件不及它们；reason 里再用一句话说稿件与这些文章相比处在什么位置，点到具体的 [Jn]。", venue.name, peers.articles.len()))
}

/// The question a referee of a quick review is asked: a whole report from the text.
pub fn review_prompt(job: &Job, script: &Script) -> String {
    let (text, read_to) = text_of(script, &parted(script).body);
    let focus = if job.referee.focus.is_empty() { String::new() } else { format!("编辑请你重点看：{}\n", job.referee.focus) };
    let (peers, measure) = measure_note(job);
    format!(
        "{}{focus}\n正文（{}）：\n\n{text}\n{peers}从你的专长出发审这份稿件：\n1. summary：两三句，这份稿件在你看来价值在哪里、最大的问题是什么。\n2. strengths：真实的优点，最多 3 条，各一句；没有就给空数组。\n3. comments：你的意见，重要的在前；major 最多 {MOST} 条，minor 最多 {MOST} 条，宁少勿滥，别的专长的审稿人更该提的问题留给他们。{}\n4. verdict：accept（可以接受）、minor（小修）、major（大修）、reject（拒稿）之一；reason 用一句话说为什么。{measure}summary、strengths 和 reason 用{}写。\n\n输出：\n{{\"summary\": \"…\", \"strengths\": [\"…\"], \"comments\": [{{\"severity\": \"major\", \"title\": \"…\", \"body\": \"…\", \"quote\": \"…\", \"page\": 3, \"ask\": \"…\"}}], \"verdict\": \"major\", \"reason\": \"…\"}}",
        head(job), given(script, read_to), comment_note(script, &job.plan), language_note(&job.plan)
    )
}

/// The question of one reading of the strict referee.
pub fn lens_prompt(job: &Job, script: &Script) -> String {
    let (text, read_to) = text_of(script, &parted(script).body);
    let (_, name, brief) = LENSES.get(job.of).copied().unwrap_or(LENSES[0]);
    format!(
        "{}\n正文（{}）：\n\n{text}\n你要把这份稿件细读几遍，每遍只看一件事。这一遍看「{name}」：{brief}\n\ncomments：这一遍发现的问题，最多 {PER_LENS} 条，重要的在前；只报这一遍该看的，别的留给别的几遍；确实没有问题就给空数组，不要凑数。{}\n\n输出：\n{{\"comments\": [{{\"severity\": \"major\", \"title\": \"…\", \"body\": \"…\", \"quote\": \"…\", \"page\": 3, \"ask\": \"…\"}}]}}",
        head(job), given(script, read_to), comment_note(script, &job.plan)
    )
}

/// The question that sets citing sentences beside the abstracts of what they cite.
pub fn claims_prompt(job: &Job, picked: &[(String, usize, usize)], script: &Script) -> String {
    let mut prompt = format!("稿件《{}》里有下面这些引用了文献的句子。逐条核对：被引文献的摘要支不支持稿件里这句话对它的说法。只凭摘要判断，摘要没有提到的事不算不支持。\n\n", job.title);
    for (n, (sentence, page, entry)) in picked.iter().enumerate() {
        let Some(entry) = job.entries.get(*entry) else { continue };
        let Some(record) = entry.record.as_ref() else { continue };
        prompt.push_str(&format!("[{}] 稿件（第 {page} {}）：“{sentence}”\n    引用的文献 {}：{} ({}) {}. {}\n    它的摘要：{}\n\n", n + 1, script.unit(), entry_name(entry), first_author(record), record.year.map_or("n.d.".into(), |year| year.to_string()), record.title, record.journal, record.abstract_text.chars().take(ABSTRACT).collect::<String>()));
    }
    prompt.push_str(&format!("每条给出：verdict 取 supports（摘要支持这句话）、partial（只支持一部分，或者稿件说得比文献强）、unsupported（摘要说的与这句话不符或相反）、unclear（只看摘要判断不了）；quote 是摘要里据以判断的一句原文，逐字摘录，unclear 时可以为空；note 用一句话说明，用{}写。\n\n输出：\n{{\"claims\": [{{\"n\": 1, \"verdict\": \"…\", \"quote\": \"…\", \"note\": \"…\"}}]}}", language_note(&job.plan)));
    prompt
}

/// The question that asks for the queries earlier work is looked for with.
pub fn queries_prompt(job: &Job) -> String {
    format!("{}\n为了查有没有人已经做过同样的或非常接近的工作，写 3 条检索式：前两条各针对它最核心的一个结论或方法，第三条针对它整体的做法。\n\n{}\n\n输出：\n{{\"queries\": [{{\"source\": \"数据库的键\", \"query\": \"检索式\"}}]}}", head(job), queries_note(&job.plan.sources).replace("每个思路配 2 条检索式（queries），用英文的专业术语：第一条查「有没有人已经做过这件事」，第二条查「相邻的工作：能用的方法、材料或数据」。", "检索式用英文的专业术语。"))
}

/// The question over what the searches brought: which works bear on what the manuscript claims as new.
pub fn related_prompt(job: &Job, hits: &[Paper], listed: &[bool]) -> String {
    let mut prompt = format!("{}\n为了看它的新意，在文献数据库里检索到下面 {} 篇文献（只有题目和摘要；「已引用」是稿件的参考文献表里有它）：\n\n", head(job), hits.len());
    for (n, paper) in hits.iter().enumerate() {
        prompt.push_str(&format!("[{}] {}（{}，{}，{}；{}）\n{}\n\n", n + 1, paper.title, first_author(paper), paper.year.map_or("年份不详".into(), |year| year.to_string()), paper.journal, if listed.get(n) == Some(&true) { "已引用" } else { "未引用" }, paper.abstract_text.chars().take(ABSTRACT).collect::<String>()));
    }
    prompt.push_str(&format!("papers：挑出与这份稿件的新意真正有关的，最多 {MOST_RELATED} 篇，无关的不列。每篇的 role 取其一：done（已经做了这份稿件声称的核心工作）、partial（做了一部分，或者在别的材料、体系里做了）、related（密切相关，稿件应该讨论或与之比较）。quote 是支持这个判断的一句原文，必须逐字摘自那一篇的摘要，不翻译、不改写、不拼接；note 用一句话说它对这份稿件的新意意味着什么，稿件没有引用它时说该不该引，用{}写。只凭摘要下不了的结论，照实说。\n\n输出：\n{{\"papers\": [{{\"n\": 1, \"role\": \"…\", \"quote\": \"…\", \"note\": \"…\"}}]}}", language_note(&job.plan)));
    prompt
}

/// The question of the strict referee's verdict: all that was noted and looked up, read once more as a whole.
pub fn verdict_prompt(job: &Job) -> String {
    let mut noted = String::new();
    for comment in ordered(&job.comments) {
        let lens = LENSES.iter().find(|lens| lens.0 == comment.lens).map_or("", |lens| lens.1);
        noted.push_str(&format!("C{} [{}][{lens}] {}：{}\n", comment.id, if comment.major { "major" } else { "minor" }, comment.title, comment.body));
    }
    if noted.is_empty() { noted.push_str("（几遍读下来没有记下意见。）\n") }
    // With the journal's articles found, the verdict is given by them too.
    let measure = match venue(&job.plan.journal) {
        Some(venue) if job.checks.contains("编辑的对照：") => format!("稿件投的是《{}》：verdict 按这本期刊的水平定，把你记下的问题有多重和核对结果里「期刊对照」说的稿件与同刊同类文章相比处在什么位置放在一起权衡，reason 里两样都说到。", venue.name),
        _ => String::new(),
    };
    format!(
        "{}\n你已经把这份稿件细读了几遍，下面是你记下的全部意见，和替你核对出来的结果。\n\n你的意见：\n{noted}\n核对的结果：\n{}\n现在写总评（用{}写）：\n1. summary：三到五句，你对这份稿件的总体判断：哪些结论站得住、哪些站不住，最要紧的问题是什么；核对的结果里有要紧的也说到。\n2. strengths：真实的优点，最多 3 条，各一句；没有就给空数组。\n3. drop：上面的意见里说的是同一件事的，只留说得最清楚的一条，其余的编号列在这里；没有重复就给空数组。\n4. verdict：accept（可以接受）、minor（小修）、major（大修）、reject（拒稿）之一；reason 用一句话说为什么。{measure}\n\n输出：\n{{\"summary\": \"…\", \"strengths\": [\"…\"], \"drop\": [\"C4\"], \"verdict\": \"major\", \"reason\": \"…\"}}",
        head(job), if job.checks.is_empty() { "（没有可核对的。）\n" } else { &job.checks }, language_note(&job.plan)
    )
}

/// The question that asks for the queries the journal's articles of the manuscript's kind are looked for with.
pub fn similar_prompt(job: &Job, venue: &Venue, years: (i32, i32)) -> String {
    format!(
        "{}\n为了看这份稿件够不够得上{}现在的水平，要找出本刊 {}–{} 年发表的同类文章。写 3 条 Europe PMC 检索式，只写题材：期刊和年份会替你限定，不要写进去。一本期刊几年里只有几百到几千篇文章，检索式宁宽勿窄：\n- 第一条最宽：稿件研究的对象或问题，一到两个概念；\n- 第二条：它用的方法或材料，加上研究的对象；\n- 第三条：它最核心的结论说的那件事。\n概念之间用 AND，每个概念的同义词和缩写用 OR 放在括号里；用英文的专业术语，不要限定字段。{}\n\n输出：\n{{\"queries\": [\"…\", \"…\", \"…\"]}}",
        head(job), venue.named(), years.0, years.1, sources::syntax(JOURNALS)
    )
}

/// The question that sets the manuscript beside the journal's articles the searches brought.
pub fn peers_prompt(job: &Job, script: &Script, venue: &Venue, years: (i32, i32), hits: &[Paper]) -> String {
    let (text, read_to) = text_of(script, &parted(script).body);
    let mut prompt = format!("{}\n正文（{}）：\n\n{text}\n这份稿件投的是{}。下面是在 Europe PMC 里检索到的本刊 {}–{} 年发表的 {} 篇文章（只有题目和摘要）：\n\n", head(job), given(script, read_to), venue.named(), years.0, years.1, hits.len());
    for (n, paper) in hits.iter().enumerate() {
        prompt.push_str(&format!("[{}] {}（{}，{}）\n{}\n\n", n + 1, paper.title, first_author(paper), paper.year.map_or("年份不详".into(), |year| year.to_string()), paper.abstract_text.chars().take(ABSTRACT).collect::<String>()));
    }
    prompt.push_str(&format!(
        "把稿件和它们放在一起看（用{}写）：\n1. papers：挑出与这份稿件真正同类的，即研究的问题或用的方法相近、文章类型也相同的（稿件是研究论文，综述就不算），最多 {MOST_PEERS} 篇，不同类的不列；一篇都没有就给空数组。每篇：note 用一两句说它凭什么发在本刊，即材料和数据的规模、证据的种类和层次、验证做到哪一步、结论的分量；quote 是它摘要里最能说明这一点的一句原文，逐字摘录，不翻译、不改写、不拼接。\n2. standing：稿件与这些同类文章相比，取 above（明显高出）、level（相当）、below（明显不及）、unclear（同类文章太少，或者只凭摘要比不出来）之一。这些文章你只看到摘要，稿件你看到了全文：只比摘要层面比得了的（问题的分量、材料和数据的规模、证据的层次、验证做到哪一步、结论有多普遍），不要拿稿件正文里才看得到的细节毛病去和别人的摘要比。\n3. summary：三到四句，说清这个判断的依据，点到具体的文章（写成 [n]）。\n4. lacks：这些同类文章普遍做到了、这份稿件没有做到的，一条一句，最多 4 条，要具体到哪几篇做了什么（如「[2][5] 都在独立群体里验证了预测，稿件只有交叉验证」）；没有就给空数组。\n5. adds：稿件做到了、这些文章没有的，一条一句，最多 3 条；没有就给空数组。\n\n输出：\n{{\"papers\": [{{\"n\": 1, \"note\": \"…\", \"quote\": \"…\"}}], \"standing\": \"level\", \"summary\": \"…\", \"lacks\": [\"…\"], \"adds\": [\"…\"]}}",
        language_note(&job.plan)
    ));
    prompt
}

// ---- the answers

fn strings(item: &Value, name: &str, most: usize) -> Vec<String> {
    item[name].as_array().into_iter().flatten().filter_map(|value| value.as_str()).map(|value| value.trim().to_string()).filter(|value| !value.is_empty()).take(most).collect()
}

fn verdict_of(reply: &Value) -> Verdict {
    match text(reply, "verdict").to_lowercase().as_str() {
        "accept" => Verdict::Accept,
        "minor" => Verdict::Minor,
        "major" => Verdict::Major,
        "reject" => Verdict::Reject,
        _ => Verdict::Unsaid,
    }
}

/// Read the editor's answer: a brief with a summary, and the referees asked for.
pub fn read_brief(reply: &str, plan: &Plan) -> Result<Read, String> {
    let reply = object(reply)?;
    let brief = Brief { field: text(&reply, "field"), kind: text(&reply, "kind"), summary: text(&reply, "summary"), claims: strings(&reply, "claims", 5) };
    if brief.summary.is_empty() { return Err("模型没有给出稿件的概述。".into()) }
    let wanted = if plan.mode == Mode::Picky { 1 } else { plan.referees };
    let mut referees: Vec<Referee> = vec![];
    for item in reply["referees"].as_array().into_iter().flatten() {
        let role = text(item, "role");
        if role.is_empty() || referees.len() >= wanted || referees.iter().any(|referee| referee.role == role) { continue }
        referees.push(Referee { id: referees.len() + 1, role, field: text(item, "field"), focus: text(item, "focus"), ..Default::default() });
    }
    if referees.is_empty() { return Err("模型没有给出审稿人。".into()) }
    Ok(Read { title: text(&reply, "title"), brief, referees, read_to: 0 })
}

/// The comments of an answer, each with the sentence it names looked for in the manuscript. One without a title
/// and without a body says nothing and is left out.
fn comments_of(reply: &Value, script: &Script, most: (usize, usize)) -> Vec<Comment> {
    let (mut major, mut minor) = (0, 0);
    let mut comments = vec![];
    for item in reply["comments"].as_array().into_iter().flatten() {
        let (title, body, quote) = (text(item, "title"), text(item, "body"), text(item, "quote"));
        if title.is_empty() && body.is_empty() { continue }
        let is_major = text(item, "severity").to_lowercase() == "major";
        let count = if is_major { &mut major } else { &mut minor };
        if *count >= if is_major { most.0 } else { most.1 } { continue }
        *count += 1;
        let said = item["page"].as_u64().map(|page| page as usize).filter(|page| (1..=script.pages.len()).contains(page));
        let located = ai::locate_quote(&quote, &Paper::default(), Some(&script.pages)).flatten();
        comments.push(Comment { major: is_major, title: if title.is_empty() { body.chars().take(20).collect() } else { title }, body, found: located.is_some(), page: located.or(said), quote, ask: text(item, "ask"), ..Default::default() });
    }
    comments
}

/// Read a referee's report.
pub fn read_report(reply: &str, script: &Script) -> Result<Report, String> {
    let reply = object(reply)?;
    let report = Report { summary: text(&reply, "summary"), strengths: strings(&reply, "strengths", 3), comments: comments_of(&reply, script, (MOST, MOST)), verdict: verdict_of(&reply), reason: text(&reply, "reason") };
    if report.summary.is_empty() && report.comments.is_empty() { return Err("模型没有给出审稿意见。".into()) }
    Ok(report)
}

/// Read one reading's comments. None at all is an answer too.
pub fn read_lens(reply: &str, script: &Script) -> Result<Vec<Comment>, String> {
    let reply = object(reply)?;
    if !reply["comments"].is_array() { return Err("模型的回答不是要求的格式。".into()) }
    Ok(comments_of(&reply, script, (PER_LENS, PER_LENS)))
}

/// Read what the model made of the citing sentences.
pub fn read_claims(reply: &str, picked: &[(String, usize, usize)], entries: &[Entry]) -> Result<Vec<Claim>, String> {
    let reply = object(reply)?;
    let mut claims: Vec<Claim> = vec![];
    for item in reply["claims"].as_array().into_iter().flatten() {
        let Some((sentence, page, entry)) = item["n"].as_u64().and_then(|n| (n as usize).checked_sub(1)).and_then(|n| picked.get(n)) else { continue };
        if claims.iter().any(|claim| claim.entry == *entry) { continue }
        let support = match text(item, "verdict").to_lowercase().as_str() {
            "supports" => Support::Supports,
            "partial" => Support::Partial,
            "unsupported" => Support::Unsupported,
            _ => Support::Unclear,
        };
        let quote = text(item, "quote");
        let found = entries.get(*entry).and_then(|entry| entry.record.as_ref()).is_some_and(|record| ai::locate_quote(&quote, record, None).is_some());
        claims.push(Claim { sentence: sentence.clone(), page: *page, entry: *entry, support, found, quote, note: text(item, "note") });
    }
    if claims.is_empty() { return Err("模型没有给出核对的结果。".into()) }
    Ok(claims)
}

/// Read which of the hits bear on what the manuscript claims as new.
pub fn read_related(reply: &str, hits: &[Paper], listed: &[bool]) -> Result<Vec<Related>, String> {
    let reply = object(reply)?;
    if !reply["papers"].is_array() { return Err("模型的回答不是要求的格式。".into()) }
    let mut related: Vec<Related> = vec![];
    for item in reply["papers"].as_array().into_iter().flatten() {
        let (Some(hit), Some((bearing, ..))) = (item["n"].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|hit| *hit < hits.len()), BEARINGS.iter().find(|(_, key, _)| *key == text(item, "role").to_lowercase())) else { continue };
        if related.len() >= MOST_RELATED || related.iter().any(|known| same(&known.paper, &hits[hit])) { continue }
        let quote = text(item, "quote");
        related.push(Related { paper: hits[hit].clone(), bearing: *bearing, found: ai::locate_quote(&quote, &hits[hit], None).is_some(), quote, note: text(item, "note"), listed: listed.get(hit).copied().unwrap_or(false) });
    }
    // What did the manuscript's work already comes first.
    related.sort_by_key(|related| BEARINGS.iter().position(|(bearing, ..)| *bearing == related.bearing));
    Ok(related)
}

/// Read the verdict.
pub fn read_verdict(reply: &str) -> Result<Verdicted, String> {
    let reply = object(reply)?;
    let verdict = Verdicted {
        summary: text(&reply, "summary"),
        strengths: strings(&reply, "strengths", 3),
        verdict: verdict_of(&reply),
        reason: text(&reply, "reason"),
        drop: reply["drop"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(|id| id.trim().trim_start_matches(['C', 'c']).to_string()).or_else(|| id.as_u64().map(|id| id.to_string())).and_then(|id| id.parse().ok())).collect(),
    };
    if verdict.summary.is_empty() { return Err("模型没有给出总评。".into()) }
    Ok(verdict)
}

/// The numbers a model names the hits by in its words: `[2]`, `[2, 5]`.
static HIT_MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d{1,2}(?:\s*[,，、]\s*\d{1,2})*)\]").unwrap());

/// Words that name the hits by their numbers, naming the articles kept by theirs instead: `[5]` is `[J2]` when the
/// fifth hit is the second article kept. A hit that was not kept is named no more.
fn by_article(words: &str, kept: &[usize]) -> String {
    let named = HIT_MARKS.replace_all(words, |found: &regex::Captures| {
        let articles: Vec<String> = found[1].split([',', '，', '、']).filter_map(|n| n.trim().parse::<usize>().ok()).filter_map(|n| kept.iter().position(|hit| hit + 1 == n)).map(|at| format!("J{}", at + 1)).collect();
        if articles.is_empty() { String::new() } else { format!("[{}]", articles.join(", ")) }
    });
    named.trim().to_string()
}

/// Read how the manuscript stands beside the journal's articles: those of its kind, each with the sentence of its
/// abstract looked for there, and what the editor makes of them together. None of its kind is an answer too.
pub fn read_peers(reply: &str, hits: &[Paper]) -> Result<Peers, String> {
    let reply = object(reply)?;
    if !reply["papers"].is_array() { return Err("模型的回答不是要求的格式。".into()) }
    let (mut kept, mut articles): (Vec<usize>, Vec<Peer>) = (vec![], vec![]);
    for item in reply["papers"].as_array().into_iter().flatten() {
        let Some(hit) = item["n"].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|hit| *hit < hits.len()) else { continue };
        if articles.len() >= MOST_PEERS || kept.contains(&hit) { continue }
        let quote = text(item, "quote");
        articles.push(Peer { paper: hits[hit].clone(), note: text(item, "note"), found: ai::locate_quote(&quote, &hits[hit], None).is_some(), quote });
        kept.push(hit);
    }
    // Beside nothing, a manuscript stands nowhere.
    if articles.is_empty() { return Ok(Peers::default()) }
    for peer in articles.iter_mut() { peer.note = by_article(&peer.note, &kept) }
    let standing = STANDINGS.iter().find(|(_, key, _)| *key == text(&reply, "standing").to_lowercase()).map_or(Standing::Unclear, |(standing, ..)| *standing);
    let listed = |name: &str, most: usize| strings(&reply, name, most).iter().map(|words| by_article(words, &kept)).filter(|words| !words.is_empty()).collect::<Vec<_>>();
    let summary = by_article(&text(&reply, "summary"), &kept);
    if summary.is_empty() { return Err("模型没有给出对照的结果。".into()) }
    Ok(Peers { articles, standing, summary, lacks: listed("lacks", 4), adds: listed("adds", 3), ..Default::default() })
}

// ---- the work

/// Do one step: ask the model, or look up what the step looks up.
pub fn work(job: &Job, script: &Script, outside: &Outside, report: &dyn Fn(Progress)) -> Outcome {
    let spent = Cell::new(Spent::default());
    let ask_as = |system: &str, prompt: &str| -> Result<String, String> {
        let answer = (outside.ask)(system, prompt);
        let mut now = spent.get();
        now.add(Spent { requests: 1, sent: system.chars().count() + prompt.chars().count(), received: answer.as_ref().map_or(0, |answer| answer.chars().count()) });
        spent.set(now);
        answer
    };
    let system = persona(&job.referee, &job.plan);
    let ask = |prompt: &str| ask_as(&system, prompt);
    let came = match job.kind {
        Kind::Read => {
            report(Progress::Asking);
            let (prompt, read_to) = read_prompt(script, &job.plan);
            // The title as the manuscript writes it, in place of a file's name: taken only when it stands on the first
            // pages and what the file was called does not.
            let head = crate::fulltext::bare(&script.pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n"));
            let stands = |title: &str| {
                let title = crate::fulltext::bare(title);
                title.chars().count() >= 8 && head.contains(&title)
            };
            Came::Read(twice(|| ask_as(EDITOR, &prompt), |reply| read_brief(reply, &job.plan)).map(|read| Read { read_to, title: if stands(&read.title) && !stands(&script.title) { read.title } else { String::new() }, ..read }))
        }
        Kind::Review => {
            report(Progress::Asking);
            let prompt = review_prompt(job, script);
            Came::Review(twice(|| ask(&prompt), |reply| read_report(reply, script)))
        }
        Kind::Lens => {
            report(Progress::Asking);
            let prompt = lens_prompt(job, script);
            Came::Lens(twice(|| ask(&prompt), |reply| read_lens(reply, script)))
        }
        Kind::References => {
            let mut looked = vec![];
            for (n, entry) in job.entries.iter().enumerate() {
                report(Progress::Entry(n, job.entries.len()));
                let mut entry = entry.clone();
                // A part done again asks only what was not asked; and once the network is gone the rest is not
                // waited for one entry after another.
                if matches!(entry.looked, Looked::Short | Looked::Found | Looked::Differs | Looked::Missing) {
                    looked.push(entry);
                    continue;
                }
                if let Some(gone) = looked.iter().find(|before: &&Entry| before.looked == Looked::Failed && sources::not_now(&before.error)) {
                    (entry.looked, entry.error) = (Looked::Failed, gone.error.clone());
                    looked.push(entry);
                    continue;
                }
                entry.error.clear();
                match reflist::known(&entry.text, outside.fetch) {
                    Ok(Some(record)) => {
                        entry.differs = differing(&entry.text, entry.partial, &record);
                        (entry.looked, entry.record) = (if entry.differs.is_empty() { Looked::Found } else { Looked::Differs }, Some(record));
                    }
                    Ok(None) => entry.looked = Looked::Missing,
                    Err(error) => (entry.looked, entry.error) = (Looked::Failed, error),
                }
                looked.push(entry);
            }
            Came::References(looked)
        }
        Kind::Claims => {
            // Twice as many as wanted are tried: a record's abstract is read only now (the list was looked up by
            // Crossref's search alone, which seldom gives one), and not every record has one.
            let candidates = spread(&citing(script, &job.entries, job.style), job.plan.claims * 2);
            let mut entries = job.entries.clone();
            let mut picked = vec![];
            for (n, candidate) in candidates.iter().enumerate() {
                if picked.len() >= job.plan.claims { break }
                report(Progress::Abstract(n, candidates.len()));
                let Some(record) = entries.get_mut(candidate.2).and_then(|entry| entry.record.as_mut()) else { continue };
                // Europe PMC alone is asked for it, by the DOI: one quick request, where reading the record whole asks Crossref again.
                if !readable(record) && !record.doi.is_empty() {
                    let asked = (outside.fetch)(&crate::lookup::europepmc_url(&crate::lookup::Identifier::Doi(record.doi.clone()))).ok().and_then(|body| serde_json::from_str::<Value>(&body).ok()).and_then(|body| crate::lookup::europepmc_paper(&body));
                    if let Some(found) = asked.filter(readable) { record.abstract_text = found.abstract_text }
                }
                if readable(record) { picked.push(candidate.clone()) }
            }
            if picked.is_empty() {
                Came::Claims(Ok((vec![], entries)))
            } else {
                report(Progress::Claims(picked.len()));
                let job = Job { entries, ..job.clone() };
                let prompt = claims_prompt(&job, &picked, script);
                Came::Claims(twice(|| ask(&prompt), |reply| read_claims(reply, &picked, &job.entries)).map(|claims| (claims, job.entries)))
            }
        }
        Kind::Novelty => Came::Novelty(earlier(job, script, outside, &ask, report)),
        Kind::Journal => Came::Journal(beside(job, script, outside, &ask_as, report)),
        Kind::Verdict => {
            report(Progress::Asking);
            let prompt = verdict_prompt(job);
            Came::Verdict(twice(|| ask(&prompt), read_verdict))
        }
    };
    Outcome { came, spent: spent.get() }
}

/// Run the queries by the database's own ranking: what each came to, and its hits.
fn ran(queries: &[Query], outside: &Outside, report: &dyn Fn(Progress)) -> (Vec<Searched>, Vec<Vec<Paper>>) {
    let (mut searched, mut lists): (Vec<Searched>, Vec<Vec<Paper>>) = (vec![], vec![]);
    for query in queries {
        report(Progress::Searching(query.clone()));
        let found = sources::search_ranked(&query.source, &query.query, PER_QUERY, outside.fetch);
        searched.push(Searched { source: query.source.clone(), query: query.query.clone(), total: found.as_ref().ok().and_then(|found| found.total), got: found.as_ref().map_or(0, |found| found.papers.len()), error: found.as_ref().err().cloned().unwrap_or_default() });
        lists.push(found.map(|found| found.papers).unwrap_or_default());
    }
    (searched, lists)
}

/// The hits of several searches as one list to read: the first of each before the second of any, those with an
/// abstract, each once, `MOST_HITS` at most. The manuscript's own record, when it is out already, is left out.
fn gathered(lists: &[Vec<Paper>], title: &str) -> Vec<Paper> {
    let own = title_key(title);
    let mut hits: Vec<Paper> = vec![];
    for rank in 0..PER_QUERY {
        for paper in lists.iter().filter_map(|list| list.get(rank)) {
            let key = title_key(&paper.title);
            let itself = !own.is_empty() && (key == own || (key.len() > 40 && (own.contains(&key) || key.contains(&own))));
            if !itself && !paper.abstract_text.trim().is_empty() && hits.len() < MOST_HITS && !hits.iter().any(|held| same(held, paper)) { hits.push(paper.clone()) }
        }
    }
    hits
}

/// Why, when every search failed: nothing was read because nothing could be asked.
fn none_ran(searched: &[Searched]) -> Option<String> {
    let failed: Vec<&str> = searched.iter().filter(|ran| !ran.error.is_empty()).map(|ran| ran.error.as_str()).collect();
    (!failed.is_empty() && failed.len() == searched.len()).then(|| format!("检索没有成功：{}", failed[0]))
}

/// Look at what the journal the manuscript is sent to published of late on the same matter, and set the manuscript
/// beside it. The database is asked first whether it holds the journal's articles of those years at all: one that
/// it does not know is said so, with no model asked. Then an editor of the journal writes the queries (the journal
/// and the years are put around each), reads the hits' abstracts with the manuscript, names those of its kind and
/// says how it stands beside them.
fn beside(job: &Job, script: &Script, outside: &Outside, ask_as: &dyn Fn(&str, &str) -> Result<String, String>, report: &dyn Fn(Progress)) -> Result<Peers, String> {
    let Some(venue) = venue(&job.plan.journal) else { return Ok(Peers::default()) };
    let this = crate::time::year_of(crate::time::now_millis());
    let years = (this - RECENT + 1, this);
    let within = venue.within(years);
    let peers = Peers { journal: venue.name.clone(), metrics: venue.metrics.clone(), years, ..Default::default() };
    report(Progress::Searching(Query { source: JOURNALS.into(), query: within.clone() }));
    let held = sources::europepmc_count(&within, outside.fetch).map_err(|error| format!("检索没有成功：{error}"))?;
    let peers = Peers { held: Some(held), ..peers };
    if peers.held == Some(0) { return Ok(peers) }
    let desk = desk(&venue.name);
    let queries = twice(|| ask_as(&desk, &similar_prompt(job, &venue, years)), |reply| {
        let reply = object(reply)?;
        // A query as a string, or as the object the search for earlier work is given.
        let queries: Vec<Query> = reply["queries"].as_array().into_iter().flatten().map(|query| query.as_str().map_or_else(|| text(query, "query"), |query| query.trim().to_string())).filter(|query| !query.is_empty()).take(3).map(|query| Query { source: JOURNALS.into(), query: format!("{within} AND ({query})") }).collect();
        if queries.is_empty() { Err("模型没有给出可以运行的检索式。".to_string()) } else { Ok(queries) }
    })?;
    let (searched, lists) = ran(&queries, outside, report);
    let hits = gathered(&lists, if job.title.is_empty() { &script.title } else { &job.title });
    if hits.is_empty() {
        if let Some(error) = none_ran(&searched) { return Err(error) }
        return Ok(Peers { searched, ..peers });
    }
    report(Progress::Judging(hits.len()));
    let prompt = peers_prompt(job, script, &venue, years, &hits);
    let read = twice(|| ask_as(&desk, &prompt), |reply| read_peers(reply, &hits))?;
    Ok(Peers { journal: peers.journal, metrics: peers.metrics, years, held: peers.held, searched, ..read })
}

/// Look for earlier work: the model's queries run by the database's own ranking, and the hits' abstracts read for
/// what they mean for what the manuscript claims as new. The manuscript's own record, when it is out already, is no
/// earlier work.
fn earlier(job: &Job, script: &Script, outside: &Outside, ask: &dyn Fn(&str) -> Result<String, String>, report: &dyn Fn(Progress)) -> Result<Novelty, String> {
    let queries = twice(|| ask(&queries_prompt(job)), |reply| {
        let reply = object(reply)?;
        let queries: Vec<Query> = reply["queries"].as_array().into_iter().flatten().map(|query| Query { source: text(query, "source").to_lowercase(), query: text(query, "query") }).filter(|query| job.plan.sources.contains(&query.source) && !query.query.is_empty()).take(3).collect();
        if queries.is_empty() { Err("模型没有给出可以运行的检索式。".to_string()) } else { Ok(queries) }
    })?;
    let (searched, lists) = ran(&queries, outside, report);
    let hits = gathered(&lists, if job.title.is_empty() { &script.title } else { &job.title });
    if hits.is_empty() {
        if let Some(error) = none_ran(&searched) { return Err(error) }
        return Ok(Novelty { searched, related: vec![] });
    }
    // Whether the manuscript's list has a hit: by its title standing in an entry.
    let keys: Vec<String> = job.entries.iter().map(|entry| title_key(&entry.text)).collect();
    let listed: Vec<bool> = hits.iter().map(|paper| {
        let title = title_key(crate::retraction::bare_title(&paper.title));
        title.chars().count() >= 16 && keys.iter().any(|key| key.contains(&title))
    }).collect();
    report(Progress::Judging(hits.len()));
    let prompt = related_prompt(job, &hits, &listed);
    let related = twice(|| ask(&prompt), |reply| read_related(reply, &hits, &listed))?;
    Ok(Novelty { searched, related })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn script() -> Script {
        let first = "Deep kernels for structural variation\n\nAbstract\nWe present a framework that raises prediction accuracy by 0.032 across 332 tomato accessions [1].\n\nIntroduction\nStructural variations are major contributors to crop diversity [1, 2]. Earlier work showed that deletions reshape quantitative traits in maize populations sampled worldwide [3]. Nobody has combined both ideas [9].";
        let second = "Results\nThe hybrid kernel raised correlation by 0.045 in 320 accessions, a significant gain over the baseline model in every trait measured.\n\nReferences\n1. Alonge M, Wang X, Benoit M. Major impacts of widespread structural variation on gene expression and crop improvement in tomato. Cell. 2020;182(1):145–161.\n2. Liu Q, Liang Z, Feng D. Transcriptional landscape of rice roots at the single-cell resolution. Mol Plant. 2021;14(3):384–94.\n3. Yang N, Liu J, Gao Q. Genome assembly of a tropical maize inbred line provides insights into structural variation and crop improvement. Nat Genet. 2019;51(6):1052–1059.\n4. Zhou Y, Zhang Z, Bao Z. Graph pangenome captures missing heritability and empowers tomato breeding. Nature. 2022;606(7914):527–534.\n";
        Script::paged("Deep kernels for structural variation", &[first.to_string(), second.to_string()])
    }

    fn brief_reply(referees: usize) -> String {
        let all = [json!({"role": "数量遗传学家", "field": "基因组预测", "focus": "核的设定"}), json!({"role": "深度学习研究者", "field": "注意力模型", "focus": "信息泄漏"}), json!({"role": "番茄代谢组学家", "field": "果实代谢", "focus": "候选位点"})];
        json!({"title": "Deep kernels", "field": "作物基因组学", "kind": "研究论文", "summary": "稿件提出了一个框架。", "claims": ["预测更准"], "referees": all[..referees]}).to_string()
    }

    fn report_reply() -> String {
        json!({"summary": "有价值，但对照不足。", "strengths": ["设计清楚"], "comments": [
            {"severity": "minor", "title": "用词", "body": "significant 没有检验。", "quote": "a significant gain over the baseline model", "page": 2, "ask": "给出检验。"},
            {"severity": "major", "title": "样本量对不上", "body": "摘要与结果的数字不同。", "quote": "raises prediction accuracy by 0.032 across 332 tomato accessions", "page": 2, "ask": "说明差异。"},
            {"severity": "major", "title": "引句不在原文", "body": "这句话是模型编的。", "quote": "this sentence does not stand anywhere in the text", "page": 1, "ask": "补充。"},
        ], "verdict": "major", "reason": "对照不足"}).to_string()
    }

    #[test]
    fn a_quick_review_reads_then_asks_three_referees_who_each_write_alone() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan::default());
        assert!(run.refs.entries.is_empty(), "a quick review looks nothing up");
        let read = run.next_job().unwrap();
        assert_eq!((read.kind, run.next_job()), (Kind::Read, None), "nothing else before the manuscript was read");
        let asked = std::cell::RefCell::new(vec![]);
        let ask = |system: &str, prompt: &str| {
            asked.borrow_mut().push((system.to_string(), prompt.to_string()));
            Ok(if system == EDITOR { brief_reply(3) } else { report_reply() })
        };
        let fetch = |_: &str| Err("no network".to_string());
        let outside = Outside { fetch: &fetch, ask: &ask };
        run.finish(read.step, work(&read, &script, &outside, &|_| {}));
        assert_eq!(run.referees.iter().map(|referee| referee.role.as_str()).collect::<Vec<_>>(), vec!["数量遗传学家", "深度学习研究者", "番茄代谢组学家"]);
        assert_eq!(run.title, "Deep kernels for structural variation", "a title that stands in the text stays");
        // The three are handed out together, and each is asked as who they are, with the text and without the list.
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
        assert_eq!(jobs.iter().map(|job| (job.kind, job.of)).collect::<Vec<_>>(), vec![(Kind::Review, 1), (Kind::Review, 2), (Kind::Review, 3)]);
        for job in &jobs { run.finish(job.step, work(job, &script, &outside, &|_| {})) }
        let asked = asked.borrow();
        assert!(asked[2].0.contains("你是深度学习研究者") && asked[2].0.contains("不知道别的审稿人会说什么") && asked[2].1.contains("[p.2]") && !asked[2].1.contains("Alonge M"));
        assert!(run.done() && run.failed().is_empty());
        // A comment's sentence is looked for: found where it stands (not where the referee said), kept when it is not there.
        let comments = &run.referees[0].report.comments;
        assert_eq!(comments.iter().map(|comment| (comment.id, comment.major, comment.found, comment.page)).collect::<Vec<_>>(), vec![(1, false, true, Some(2)), (2, true, true, Some(1)), (3, true, false, Some(1))]);
        assert_eq!(run.referees[2].report.comments[0].id, 7, "numbered through the record");
        assert_eq!(run.counts(), (6, 3));
        assert_eq!(ordered(comments).iter().map(|comment| comment.id).collect::<Vec<_>>(), vec![2, 3, 1]);
        // Struck out, a comment is not handed on.
        run.cut(2, true);
        let record = run.record();
        assert_eq!(run.counts(), (5, 3));
        assert!(record.contains("## 审稿人 R1：数量遗传学家") && record.contains("结论：大修。") && !record.contains("- C2 ") && record.contains("- C8 ") && record.contains("审稿人说在第 1 页，原文里没有找到这句话"));
    }

    #[test]
    fn a_files_name_gives_way_to_the_title_the_manuscript_writes() {
        let mut script = script();
        script.title = "manuscript_v3_final".into();
        let mut run = Refereeing::new(&script, Plan::default());
        let read = run.next_job().unwrap();
        let fetch = |_: &str| Err("no network".to_string());
        // A title the model made up stands nowhere: the file's name stays.
        let made_up = |_: &str, _: &str| Ok(brief_reply(3).replace("Deep kernels", "A study of kernels in crops"));
        assert_eq!(match work(&read, &script, &Outside { fetch: &fetch, ask: &made_up }, &|_| {}).came { Came::Read(Ok(read)) => read.title, _ => "?".into() }, "");
        let ask = |_: &str, _: &str| Ok(brief_reply(3).replace("Deep kernels", "Deep kernels for structural variation"));
        run.finish(read.step, work(&read, &script, &Outside { fetch: &fetch, ask: &ask }, &|_| {}));
        assert_eq!(run.title, "Deep kernels for structural variation");
    }

    #[test]
    fn a_referee_of_ones_own_writes_a_report_too() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan::default());
        assert_eq!(run.add_referee("统计学家"), None, "nobody before the manuscript was read");
        let read = run.next_job().unwrap();
        run.finish(read.step, Outcome { came: Came::Read(read_brief(&brief_reply(3), &run.plan)), spent: Spent::default() });
        assert_eq!((run.add_referee("  统计学家 "), run.add_referee(" ")), (Some(4), None));
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
        assert_eq!(jobs.last().map(|job| (job.kind, job.of, job.referee.role.clone(), job.referee.own)), Some((Kind::Review, 4, "统计学家".to_string(), true)));
    }

    #[test]
    fn what_fails_is_said_and_waits_again() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan::default());
        let read = run.next_job().unwrap();
        let ask = |_: &str, _: &str| Ok("我不能输出 JSON".to_string());
        let fetch = |_: &str| Err("no network".to_string());
        run.finish(read.step, work(&read, &script, &Outside { fetch: &fetch, ask: &ask }, &|_| {}));
        assert_eq!((run.steps[0].state, run.steps[0].error.as_str(), run.done()), (State::Failed, "模型的回答不是要求的格式。", true));
        assert!(run.retry() && !run.done() && run.next_job().is_some());
        // Read back while a step was at work, it waits again.
        assert_eq!(run.resumed().steps[0].state, State::Waiting);
    }

    #[test]
    fn a_step_the_network_kept_from_coming_waits_and_nothing_goes_on_without_it() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        let down = "网络请求失败：没有连上服务器（连接超时），请检查网络和代理设置";
        let offline = |_: &str, _: &str| Err(down.to_string());
        let nowhere = |_: &str| Err(down.to_string());
        // The editor's reading is not reached: it waits again, where an answer that cannot be read is a failure.
        let read = run.next_job().unwrap();
        let outcome = work(&read, &script, &Outside { fetch: &nowhere, ask: &offline }, &|_| {});
        assert_eq!(outcome.unreached(), Some(down));
        run.put_back(read.step, outcome);
        assert_eq!((run.steps[0].state, run.failed().len(), run.queue()), (State::Waiting, 0, vec![0]));
        let unread = |_: &str, _: &str| Ok("我不能输出 JSON".to_string());
        assert_eq!(work(&read, &script, &Outside { fetch: &nowhere, ask: &unread }, &|_| {}).unreached(), None);
        let read = run.next_job().unwrap();
        run.finish(read.step, Outcome { came: Came::Read(read_brief(&brief_reply(1), &run.plan)), spent: Spent::default() });

        // The list: Crossref answers for the first entry asked and is gone from the second. What was looked up is
        // kept, the rest is not waited for one by one, and the part waits.
        let part = std::iter::from_fn(|| run.next_job()).find(|job| job.kind == Kind::References).unwrap();
        let asked = std::cell::RefCell::new(0);
        let dropping = |_: &str| -> Result<String, String> {
            *asked.borrow_mut() += 1;
            if *asked.borrow() == 1 { Ok(json!({"message": {"items": []}}).to_string()) } else { Err(down.to_string()) }
        };
        let outcome = work(&part, &script, &Outside { fetch: &dropping, ask: &offline }, &|_| {});
        assert_eq!((*asked.borrow(), outcome.unreached().is_some()), (2, true));
        run.put_back(part.step, outcome.clone());
        assert_eq!(run.refs.entries.iter().map(|entry| entry.looked).collect::<Vec<_>>(), vec![Looked::Missing, Looked::Waiting, Looked::Waiting, Looked::Waiting]);
        assert_eq!(run.steps[part.step].state, State::Waiting);
        // The sentences and the verdict wait for the list, so neither is written without it.
        for step in run.steps.iter_mut().filter(|step| matches!(step.kind, Kind::Lens | Kind::Novelty)) { step.state = State::Done }
        assert_eq!(run.queue(), vec![part.step]);
        // Done again, only what was not asked is asked.
        let part = run.next_job().unwrap();
        *asked.borrow_mut() = 0;
        let found = |_: &str| -> Result<String, String> {
            *asked.borrow_mut() += 1;
            Ok(json!({"message": {"items": []}}).to_string())
        };
        assert_eq!((work(&part, &script, &Outside { fetch: &found, ask: &offline }, &|_| {}).unreached(), *asked.borrow()), (None, 3));
        // Written down after trying long enough, the part counts as done with entries not asked: `retry` takes those up too.
        run.finish(part.step, outcome);
        assert_eq!((run.steps[part.step].state, run.failed().len(), run.looked().4, run.retriable()), (State::Done, 0, 3, true));
        assert!(run.retry() && run.steps[part.step].state == State::Waiting && !run.retry());
    }

    #[test]
    fn a_strict_review_cuts_the_list_and_sets_the_text_against_it() {
        let script = script();
        let run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        assert_eq!(run.refs.entries.iter().map(|entry| (entry.number, entry.page, entry.cited)).collect::<Vec<_>>(), vec![(Some(1), 2, 2), (Some(2), 2, 1), (Some(3), 2, 1), (Some(4), 2, 0)]);
        assert_eq!((run.refs.style, run.refs.unlisted.clone()), (Style::Numbered, vec!["[9]".to_string()]));
        assert_eq!(run.uncited().iter().map(|entry| entry_name(entry)).collect::<Vec<_>>(), vec!["[4]"]);
        // The text is read without the list; what stands before the list on its page stays.
        let (text, read_to) = text_of(&script, &parted(&script).body);
        assert!(text.contains("The hybrid kernel raised correlation") && !text.contains("Alonge M") && !text.contains("References") && read_to == 2);
    }

    #[test]
    fn a_strict_review_runs_its_readings_the_lookups_and_then_the_verdict() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        let record = |title: &str, family: &str, year: i32| json!({"message": {"items": [{"DOI": format!("10.1/{}", year), "type": "journal-article", "title": [title], "author": [{"family": family, "given": "A"}], "issued": {"date-parts": [[year]]}, "container-title": ["Cell"]}]}}).to_string();
        let fetch = |url: &str| -> Result<String, String> {
            // Europe PMC is asked twice over: for earlier work by the query, and for a found record by its DOI.
            if url.contains("europepmc") && !url.contains("pangenome") { return Err("not asked".into()) }
            if url.contains("europepmc") { return Ok(json!({"hitCount": 1, "resultList": {"result": [{"id": "1", "source": "MED", "pmid": "1", "title": "Graph pangenome captures missing heritability and empowers tomato breeding", "authorString": "Zhou Y", "pubYear": "2022", "journalTitle": "Nature", "abstractText": "A graph pangenome of tomato captures missing heritability and improves genomic prediction of fruit traits."}]}}).to_string()) }
            if !url.contains("query.bibliographic") { return Err("not asked".into()) }
            // The first entry is found under another year and another first author; the second is found, retracted since; the rest are unknown.
            Ok(if url.contains("Alonge") { record("Major impacts of widespread structural variation on gene expression and crop improvement in tomato", "Smith", 2014) } else if url.contains("Liu") { record("RETRACTED: Transcriptional landscape of rice roots at the single-cell resolution", "Liu", 2021) } else { json!({"message": {"items": []}}).to_string() })
        };
        let ask = |system: &str, prompt: &str| -> Result<String, String> {
            Ok(if system == EDITOR {
                brief_reply(3)
            } else if prompt.contains("写 3 条检索式") {
                json!({"queries": [{"source": "europepmc", "query": "tomato AND pangenome"}]}).to_string()
            } else if prompt.contains("为了看它的新意") {
                assert!(prompt.contains("已引用"), "the hit stands in the manuscript's list");
                json!({"papers": [{"n": 1, "role": "partial", "quote": "A graph pangenome of tomato captures missing heritability", "note": "做了相近的预测。"}]}).to_string()
            } else if prompt.contains("写总评") {
                assert!(prompt.contains("C1 [major][论证与结论]") && prompt.contains("没有查到 [3]") && prompt.contains("- 已被撤稿 [2]（doi:10.1/2021）：") && prompt.contains("年份写的是 2020，查到的记录是 2014") && prompt.contains("正文引用了、参考文献表里没有的：[9]"));
                json!({"summary": "结论站不住。", "strengths": [], "drop": ["C2", 4], "verdict": "reject", "reason": "证据不足"}).to_string()
            } else {
                json!({"comments": [{"severity": "major", "title": "证据不足", "body": "没有对照。", "quote": "The hybrid kernel raised correlation by 0.045 in 320 accessions", "page": 2, "ask": "补对照。"}]}).to_string()
            })
        };
        let outside = Outside { fetch: &fetch, ask: &ask };
        loop {
            let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
            if jobs.is_empty() { break }
            // The verdict is handed out alone, after everything else.
            if jobs.iter().any(|job| job.kind == Kind::Verdict) { assert!(jobs.len() == 1 && run.steps.iter().filter(|step| step.kind != Kind::Verdict).all(|step| step.state == State::Done)) }
            for job in &jobs { run.finish(job.step, work(job, &script, &outside, &|_| {})) }
        }
        assert_eq!(run.referees.len(), 1, "one strict referee");
        assert!(persona(&run.referees[0], &run.plan).contains("以严格著称"));
        assert_eq!(run.steps.iter().map(|step| step.kind).collect::<Vec<_>>(), vec![Kind::Read, Kind::Lens, Kind::Lens, Kind::Lens, Kind::Lens, Kind::References, Kind::Novelty, Kind::Claims, Kind::Verdict]);
        assert!(run.refs.claims.is_empty(), "no sentence is set beside an abstract: no record found has one");
        assert_eq!(run.refs.entries.iter().map(|entry| entry.looked).collect::<Vec<_>>(), vec![Looked::Differs, Looked::Found, Looked::Missing, Looked::Missing]);
        assert_eq!(run.refs.entries[0].differs, vec![Differ::Year(2020, 2014), Differ::Author("Smith".into())]);
        assert_eq!(run.looked(), (4, 1, 1, 2, 0));
        assert_eq!(run.retracted().iter().map(|(entry, record)| (entry.number, record.notice.as_str())).collect::<Vec<_>>(), [(Some(2), "retracted")]);
        // Four readings noted one comment each; the verdict dropped two that said the same.
        let report = &run.referees[0].report;
        assert_eq!((report.comments.iter().map(|comment| (comment.id, comment.lens.as_str())).collect::<Vec<_>>(), report.verdict), (vec![(1, "argument"), (3, "numbers")], Verdict::Reject));
        assert_eq!(run.novelty.related.iter().map(|related| (related.bearing, related.found, related.listed)).collect::<Vec<_>>(), vec![(Bearing::Partial, true, true)]);
        assert!(run.record().contains("## 核对") && run.record().contains("有 1 篇与稿件的新意有关"));
    }

    #[test]
    fn a_sentence_that_cites_one_work_is_set_beside_its_abstract() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        let long = "Deletions near metabolic gene clusters were catalogued across maize lines. ".repeat(4);
        run.refs.entries[2].record = Some(Paper { title: "Genome assembly of a tropical maize inbred line".into(), abstract_text: long.clone(), authors: "Yang, N".into(), year: Some(2019), ..Default::default() });
        run.refs.entries[0].record = Some(Paper { abstract_text: long.clone(), ..Default::default() });
        // Each entry once, by the first sentence that cites it alone.
        let picked = citing(&script, &run.refs.entries, run.refs.style);
        assert_eq!((spread(&[1, 2, 3, 4, 5, 6], 3), spread(&[1, 2], 3)), (vec![1, 3, 5], vec![1, 2]));
        assert_eq!(picked.iter().map(|(sentence, page, entry)| (sentence.starts_with("Earlier work showed"), *page, *entry)).collect::<Vec<_>>(), vec![(false, 1, 0), (true, 1, 2)]);
        let job = Job { step: 0, kind: Kind::Claims, of: 0, title: "T".into(), plan: run.plan.clone(), brief: Brief::default(), referee: Referee::default(), entries: run.refs.entries.clone(), style: run.refs.style, comments: vec![], checks: String::new(), peers: Peers::default() };
        let prompt = claims_prompt(&job, &picked, &script);
        assert!(prompt.contains("引用的文献 [3]：Yang (2019) Genome assembly") && prompt.contains("它的摘要：Deletions near"));
        let claims = read_claims(&json!({"claims": [{"n": 2, "verdict": "partial", "quote": "Deletions near metabolic gene clusters were catalogued", "note": "只是列出，没有说重塑性状。"}, {"n": 9, "verdict": "supports"}]}).to_string(), &picked, &run.refs.entries).unwrap();
        assert_eq!(claims.iter().map(|claim| (claim.entry, claim.support, claim.found)).collect::<Vec<_>>(), vec![(2, Support::Partial, true)]);
        run.refs.claims = claims;
        assert!(run.checks_in_words().contains("只支持一部分（第 1 页）“Earlier work showed") && run.checks_in_words().contains("引用 [3]"));
    }

    #[test]
    fn a_list_by_author_is_set_against_names_and_years() {
        let body = "Introduction\nSingle-cell atlases changed the field (Hao et al., 2024). As Grün and van Oudenaarden (2015) argued, design matters. Batch effects were handled as in Hie et al. (2024), and noise as in (Smith, 2019). Since 2019 many groups followed. Figure 2 (2020) is not a citation.";
        let list = "References\n\nGrün, D., and van Oudenaarden, A. (2015). Design and analysis of single-cell\nsequencing experiments. Cell 163, 799–810. doi: 10.1016/j.cell.2015.10.039\n\nHao, Y., Stuart, T., Kowalski, M. H., Choudhary, S., Hoffman, P., Hartman, A., et al.\n(2024). Dictionary learning for integrative, multimodal and scalable single-cell\nanalysis. Nat. Biotechnol. 42, 293–304. doi: 10.1038/s41587-023-01767-y\n\nHe, J., and Pryhuber, G. S. (2025). Merfish 2.0 chemistry for FFPE for multiple tissues.\ndoi: 10.17504/protocols.io.kqdg31287l25/v1\n\nHie, B. L., Kim, S., Rando, T. A., Bryson, B., and Berger, B. (2024). Scanorama:\nintegrating large and diverse single-cell transcriptomic datasets. Nat. Protoc. 19, 2283–\n2297. doi: 10.1038/s41596-024-00991-3\n";
        let run = Refereeing::new(&Script::paged("T", &[body.to_string(), "Results\nNothing.".to_string(), list.to_string()]), Plan { mode: Mode::Picky, ..Default::default() });
        assert_eq!(run.refs.style, Style::AuthorYear);
        assert_eq!(run.refs.entries.iter().map(|entry| (entry_name(entry), entry.cited)).collect::<Vec<_>>(), vec![("Grün 2015".to_string(), 1), ("Hao 2024".to_string(), 1), ("He 2025".to_string(), 0), ("Hie 2024".to_string(), 1)]);
        assert_eq!(run.refs.unlisted, vec!["Smith 2019".to_string()]);
    }

    #[test]
    fn line_numbers_are_taken_off_a_page_and_nothing_else() {
        let numbered = (1..=12).map(|n| format!("{n} line {n} of the text, which may hold a number like 42 inside")).collect::<Vec<_>>().join("\n");
        assert!(unnumbered(&numbered).starts_with("line 1 of the text") && unnumbered(&numbered).contains("\nline 12 of the text"));
        // Numbers alone on their lines stood in the margin.
        let margin = (20..=31).map(|n| format!("{n}\nwords of line {n}")).collect::<Vec<_>>().join("\n");
        assert_eq!(unnumbered(&margin).lines().next(), Some("words of line 20"));
        assert!(!unnumbered(&margin).contains("\n25\n"));
        // A page that only holds some lines beginning with numbers is left as it is: a reference list numbered with stops, a table.
        let list = "References\n1. Alonge M. Title. Cell. 2020.\n2. Liu Q. Title. Mol Plant. 2021.\n3. Yang N. Title. Nat Genet. 2019.";
        assert_eq!(unnumbered(list), list);
        let table = "Trait n r\n12 lines were measured\n40 accessions\nand the rest of the page is text without any number at its start\nmore text\nmore text";
        assert_eq!(unnumbered(table), table);
    }

    #[test]
    fn an_entry_cut_short_is_not_looked_up() {
        assert!(titled("Altschul, S. F., Gish, W., Miller, W., Myers, E. W., and Lipman, D. J. (1990). Basic local alignment search tool. J. Mol. Biol. 215, 403–410."));
        assert!(titled("李明, 王华. 结构变异对番茄果实代谢的影响研究. 园艺学报, 2020, 47(3): 1–10."));
        assert!(titled("Moore, R. (1984). Graft formation in Solanum pennellii (Solanaceae). Plant Cell Rep. 3, 172–175."), "a short title is one");
        assert!(!titled("Li, H., Handsaker, B., Wysoker, A., Fennell, T., Ruan, J., Homer, N., et al. (2009)."));
        assert!(!titled("Meyer, D., Zeileis, A., and Hornik, H. (2021). vcd: Visualizing Categorical Data. R Package Version 1.4–9."));
        let list = "References\n\nLi, H., Handsaker, B., Wysoker, A., Fennell, T., Ruan, J., Homer, N., et al. (2009).\n\nLiu, Q., and Liang, Z. (2021). Transcriptional landscape of rice roots at the single-cell\nresolution. Mol. Plant 14, 384–394.\n\nYang, N., and Gao, Q. (2019). Genome assembly of a tropical maize inbred line provides\ninsights into structural variation. Nat. Genet. 51, 1052–1059.\n";
        let script = Script::paged("T", &["Text (Liu and Liang, 2021) and (Yang and Gao, 2019) and Li et al. (2009).".to_string(), "More.".to_string(), list.to_string()]);
        let mut run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        assert_eq!(run.refs.entries.iter().map(|entry| entry.looked).collect::<Vec<_>>(), vec![Looked::Short, Looked::Waiting, Looked::Waiting]);
        run.brief = Some(Brief::default());
        run.referees.push(Referee { id: 1, ..Default::default() });
        run.steps = vec![Step { kind: Kind::References, ..Default::default() }];
        let job = run.next_job().unwrap();
        let asked = Cell::new(0);
        let fetch = |_: &str| {
            asked.set(asked.get() + 1);
            Ok(json!({"message": {"items": []}}).to_string())
        };
        let ask = |_: &str, _: &str| Err("not asked".to_string());
        run.finish(job.step, work(&job, &script, &Outside { fetch: &fetch, ask: &ask }, &|_| {}));
        // One request an entry (an entry that writes its DOI is asked by that first), none for the one cut short.
        assert_eq!((asked.get(), run.looked(), run.short()), (2, (2, 0, 0, 2, 0), 1));
        assert!(run.checks_in_words().contains("另有 1 条没有核对"));
    }

    #[test]
    fn sentences_end_at_a_stop_and_not_at_an_abbreviation() {
        assert_eq!(sentences("Deletions matter (Li et al. 2020). As shown in Fig. 2, yield rose.\nJ. Smith disagreed [3]. 结论成立。下一句"), vec!["Deletions matter (Li et al. 2020).", "As shown in Fig. 2, yield rose.", "J. Smith disagreed [3].", "结论成立。", "下一句"]);
        assert_eq!(cited_numbers("3–5, 9; 12-11"), vec![3, 4, 5, 9]);
    }

    #[test]
    fn a_word_file_is_read_by_its_sections() {
        let script = Script::sectioned("T", vec![("Introduction".into(), "Deletions reshape traits [1]. They do so in maize [2] and in rice [1].".into()), ("References".into(), "1. Alonge M, Wang X. Major impacts of structural variation on tomato. Cell. 2020;182(1):145–161.\n2. Liu Q, Liang Z. Transcriptional landscape of rice roots. Mol Plant. 2021;14(3):384–94.".into())]);
        let run = Refereeing::new(&script, Plan { mode: Mode::Picky, ..Default::default() });
        assert_eq!((run.sections, run.refs.entries.len(), run.refs.style), (true, 2, Style::Numbered));
        let (text, _) = text_of(&script, &parted(&script).body);
        assert!(text.starts_with("[p.1 Introduction]\n") && !text.contains("Alonge"));
        assert!(read_prompt(&script, &run.plan).0.contains("按部分，每部分开头是 [p.N]"));
    }

    /// Europe PMC as the journal's articles are asked of it: how many it holds of the journal, and two hits for a query.
    fn journal_fetch(held: u64) -> impl Fn(&str) -> Result<String, String> {
        move |url: &str| {
            assert!(url.contains("europepmc") && url.contains("ISSN%3A%221061-4036%22%20OR%20ISSN%3A%221546-1718%22") && url.contains("PUB_YEAR"), "{url}");
            if !url.contains("pangenome") { return Ok(json!({"hitCount": held, "resultList": {"result": []}}).to_string()) }
            let hit = |id: &str, title: &str, sentence: &str| json!({"id": id, "source": "MED", "pmid": id, "title": title, "authorString": "Zhou Y", "pubYear": "2025", "journalTitle": "Nature genetics", "abstractText": sentence.repeat(3)});
            Ok(json!({"hitCount": 3, "resultList": {"result": [
                hit("1", "Deep kernels for structural variation", "The manuscript itself, out already. "),
                hit("2", "A pangenome of 1,000 tomato accessions", "Predictions were validated in an independent panel of 400 lines. "),
                hit("3", "Pangenomes of crops: a review", "We review a decade of crop pangenomes. "),
            ]}}).to_string())
        }
    }

    fn peers_reply() -> String {
        json!({"papers": [{"n": 1, "note": "一千份材料，并在独立群体里验证。", "quote": "Predictions were validated in an independent panel of 400 lines."}, {"n": 9, "note": "没有这一篇"}], "standing": "below", "summary": "稿件的材料只有 [1] 的三分之一，[2] 是综述。", "lacks": ["[1] 在独立群体里验证了预测，稿件只有交叉验证"], "adds": []}).to_string()
    }

    #[test]
    fn a_journal_is_known_by_its_name_or_its_abbreviation() {
        let years = (2024, 2026);
        let known = venue(" Nature  Genetics ").unwrap();
        assert_eq!((known.name.as_str(), known.known, known.within(years).as_str()), ("Nature Genetics", true, "(ISSN:\"1061-4036\" OR ISSN:\"1546-1718\") AND PUB_YEAR:[2024 TO 2026]"));
        assert!(known.named().starts_with("《Nature Genetics》（IF "), "{}", known.named());
        assert_eq!(venue("Nat Genet").map(|venue| venue.issns), Some(vec!["1061-4036".to_string(), "1546-1718".to_string()]));
        // One the table does not hold is asked for by its name as written.
        let unknown = venue("Journal of Made Up \"Results\"").unwrap();
        assert_eq!((unknown.known, unknown.named().as_str(), unknown.within(years).as_str()), (false, "《Journal of Made Up \"Results\"》", "JOURNAL:\"Journal of Made Up  Results \" AND PUB_YEAR:[2024 TO 2026]"));
        assert_eq!(venue("  "), None);
    }

    #[test]
    fn with_a_journal_named_the_referees_wait_for_what_it_published() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan { journal: "Nature Genetics".into(), ..Default::default() });
        let asked = std::cell::RefCell::new(vec![]);
        let ask = |system: &str, prompt: &str| {
            asked.borrow_mut().push((system.to_string(), prompt.to_string()));
            Ok(if system == EDITOR { brief_reply(3) } else if prompt.contains("写 3 条 Europe PMC 检索式") { json!({"queries": ["tomato AND pangenome", {"query": "pangenome AND \"genomic prediction\""}]}).to_string() } else if prompt.contains("把稿件和它们放在一起看") { peers_reply() } else { report_reply() })
        };
        let fetch = journal_fetch(1224);
        let outside = Outside { fetch: &fetch, ask: &ask };
        let read = run.next_job().unwrap();
        run.finish(read.step, work(&read, &script, &outside, &|_| {}));
        assert!(asked.borrow()[0].1.contains("稿件投的是《Nature Genetics》（IF "), "the editor chooses referees for the journal");
        assert_eq!(run.steps.iter().map(|step| step.kind).collect::<Vec<_>>(), vec![Kind::Read, Kind::Journal, Kind::Review, Kind::Review, Kind::Review]);
        // The journal alone: a report is measured by what it brings.
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
        assert_eq!(jobs.iter().map(|job| job.kind).collect::<Vec<_>>(), vec![Kind::Journal]);
        run.finish(jobs[0].step, work(&jobs[0], &script, &outside, &|_| {}));
        let this = crate::time::year_of(crate::time::now_millis());
        let peers = &run.peers;
        assert_eq!((peers.journal.as_str(), peers.years, peers.held, peers.searched.len()), ("Nature Genetics", (this - 2, this), Some(1224), 2));
        assert!(peers.searched[1].query.ends_with(&format!("PUB_YEAR:[{} TO {this}] AND (pangenome AND \"genomic prediction\")", this - 2)), "{}", peers.searched[1].query);
        // The manuscript's own record is no article to stand beside; of the two others the editor kept one, and its
        // words name it by its place among those kept.
        assert_eq!(peers.articles.iter().map(|peer| (peer.paper.title.as_str(), peer.found)).collect::<Vec<_>>(), vec![("A pangenome of 1,000 tomato accessions", true)]);
        assert_eq!((peers.standing, peers.summary.as_str(), peers.lacks.clone()), (Standing::Below, "稿件的材料只有 [J1] 的三分之一， 是综述。", vec!["[J1] 在独立群体里验证了预测，稿件只有交叉验证".to_string()]));
        {
            let asked = asked.borrow();
            assert!(asked[1].0.contains("你是学术期刊《Nature Genetics》的编辑") && asked[2].0 == asked[1].0);
            assert!(asked[2].1.contains("[p.2]") && asked[2].1.contains("[1] A pangenome of 1,000 tomato accessions（Zhou，2025）") && asked[2].1.contains("[2] Pangenomes of crops: a review") && !asked[2].1.contains("The manuscript itself"));
        }
        // Now the three write, each handed the journal's articles and told what the verdict is measured by.
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
        assert_eq!(jobs.iter().map(|job| (job.kind, job.of)).collect::<Vec<_>>(), vec![(Kind::Review, 1), (Kind::Review, 2), (Kind::Review, 3)]);
        for job in &jobs { run.finish(job.step, work(job, &script, &outside, &|_| {})) }
        let asked = asked.borrow();
        assert!(asked[3].0.contains("期刊《Nature Genetics》请你审一份稿件"));
        assert!(asked[3].1.contains("它投的期刊：《Nature Genetics》（IF ") && asked[3].1.contains("[J1] A pangenome of 1,000 tomato accessions（Zhou，2025）\nPredictions were validated") && asked[3].1.contains("verdict 按《Nature Genetics》的水平定"));
        let record = run.record();
        assert!(record.contains("投稿的期刊：《Nature Genetics》（IF ") && record.contains("## 核对\n\n期刊对照：") && record.contains("有 1 篇与稿件同类（只读了它们的摘要）") && record.contains("- J1 Zhou (2025) A pangenome of 1,000 tomato accessions. 一千份材料") && record.contains("编辑的对照：不及同刊同类文章。") && !record.contains("参考文献表"), "{record}");
        assert!(run.done() && run.failed().is_empty());
    }

    #[test]
    fn a_journal_the_database_does_not_hold_is_said_and_nobody_is_asked() {
        let script = script();
        let mut run = Refereeing::new(&script, Plan { journal: "Nat Genet".into(), mode: Mode::Picky, ..Default::default() });
        run.brief = Some(Brief::default());
        run.referees.push(Referee { id: 1, ..Default::default() });
        run.steps = vec![Step { state: State::Done, ..Default::default() }, Step { kind: Kind::Journal, ..Default::default() }, Step { kind: Kind::Verdict, ..Default::default() }];
        let job = run.next_job().unwrap();
        assert_eq!((job.kind, run.next_job()), (Kind::Journal, None), "the verdict waits for it");
        let ask = |_: &str, _: &str| Err("not asked".to_string());
        let fetch = journal_fetch(0);
        run.finish(job.step, work(&job, &script, &Outside { fetch: &fetch, ask: &ask }, &|_| {}));
        assert_eq!((run.steps[1].state, run.peers.held, run.peers.articles.len()), (State::Done, Some(0), 0));
        assert!(run.peers_in_words().contains("稿件投的是《NATURE GENETICS》") && run.peers_in_words().contains("Europe PMC 里没有这本期刊"));
        // The verdict is told what the journal's articles say only when some were found.
        let verdict = run.next_job().unwrap();
        assert!(verdict.checks.starts_with("期刊对照：") && !verdict_prompt(&verdict).contains("verdict 按这本期刊的水平定"));
        run.peers = Peers { held: Some(9), ..read_peers(&peers_reply(), &[Paper { title: "A pangenome".into(), abstract_text: "Predictions were validated in an independent panel of 400 lines.".into(), ..Default::default() }]).unwrap() };
        run.peers.journal = "Nature Genetics".into();
        let verdict = Job { checks: run.checks_in_words(), ..verdict };
        assert!(verdict_prompt(&verdict).contains("编辑的对照：不及同刊同类文章。") && verdict_prompt(&verdict).contains("稿件投的是《NATURE GENETICS》：verdict 按这本期刊的水平定"));
        // No article of the manuscript's kind among the hits is an answer too; an answer without the list is none.
        assert_eq!(read_peers(&json!({"papers": [], "standing": "level", "summary": "没有同类的。"}).to_string(), &[]), Ok(Peers::default()));
        assert!(read_peers(&json!({"standing": "level"}).to_string(), &[]).is_err());
    }

    #[test]
    fn the_side_the_person_is_on_changes_what_a_comment_asks_for() {
        let script = script();
        let referee = Referee { id: 1, role: "统计学家".into(), ..Default::default() };
        let job = |angle: Angle| Job { step: 1, kind: Kind::Review, of: 1, title: "T".into(), plan: Plan { angle, note: "目标期刊是 Nature Genetics".into(), ..Default::default() }, brief: Brief::default(), referee: referee.clone(), entries: vec![], style: Style::Unknown, comments: vec![], checks: String::new(), peers: Peers::default() };
        let (as_referee, as_author) = (review_prompt(&job(Angle::Referee), &script), review_prompt(&job(Angle::Author), &script));
        assert!(as_referee.contains("作者要补什么分析") && as_author.contains("投稿前可以怎么改") && as_author.contains("特别交代：目标期刊是 Nature Genetics"));
        assert!(persona(&referee, &job(Angle::Author).plan).contains("一点不放水") && !persona(&referee, &job(Angle::Author).plan).contains("以严格著称"));
        assert!(Refereeing { plan: job(Angle::Author).plan, ..Default::default() }.digest_request().contains("修改计划"));
    }
}
