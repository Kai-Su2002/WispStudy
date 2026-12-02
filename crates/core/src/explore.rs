//! 探索: from a keyword to ideas, from each idea to the papers that bear on it, and from what a paper says to
//! the next idea, kept as a record of what came from what. A model proposes ideas (`seed_prompt`); each is
//! looked for in the literature databases by the database's own ranking (`sources::search_ranked`), the hits'
//! abstracts are read for what they mean for the idea (`judge_prompt`), the open full text of one is read for
//! what its authors left open (`read_prompt`), and a paper's sentence may open a new idea, which waits its turn.
//!
//! The record (`Exploration`) is a queue the person steers while it runs: `next_job` hands out the idea to look for,
//! `finish` puts what was found into the record, `cut` ends a branch and `star` puts an idea first. Nothing here
//! reaches outside: `work` is given the fetching, the model and the full texts as functions (`Outside`), so the
//! window runs several ideas at once on its own threads and the tests pass closures.
//!
//! Two things were measured before this was written (`explore_probe`, three runs of twenty ideas with
//! `codex/gpt-6.1-sol`) and shaped it. A model keeps nearly every idea: 58 of 59 were judged worth doing, one of
//! them against a full text that did not support its premise. So what an idea is worth is the person's to say
//! (`cut`), and what the model is asked for is evidence: the papers nearest to the idea and a sentence of each,
//! kept as found only when it stands in the text (`ai::locate_quote`). And an idea may leave the direction it
//! came from: the model says so (`Idea::far`) and is not told to stay.
//!
//! What the person's libraries hold takes part (`explore_shelf`): their papers are looked through for an idea beside
//! the databases, a full text that is there is read before an open one is looked for, and an exploration may begin
//! from papers of a library. What was judged from an abstract alone can be read again in full once the text is there,
//! and each judgement resting on it held against it (`explore_check`).

use crate::ai;
use crate::model::{Paper, title_key};
use crate::sources::{self, Fetch};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;

/// What the model is told when it is asked for ideas and for what papers mean for them.
pub const SYSTEM: &str = "你是一位有经验的研究者，正在和同行一起为一个方向找值得做的研究思路。思路要具体到可以动手：用什么材料或数据、什么方法、比较什么、预期看到什么；一个领域的名称、或「进一步研究 X」不算思路。你只依据给你的文献说话，没有给你的文献不要凭印象引用。按要求只输出一个 JSON 对象，不要任何其他文字。";
/// What it is told when it writes the summary of a record.
pub const WRITER: &str = "你是一位有经验的研究者，正在为同行写一份探索记录的汇总。只依据给你的记录，不引用记录以外的文献，不把没有查过的事说成查过。用 Markdown 写。";
/// What an idea is told when its searches brought nothing to read.
pub const NOTHING_READ: &str = "检索没有命中带摘要的文献：没有读到任何东西，不等于没有人做过。";

/// Records asked of a database for one query, and hits of an idea handed to the model.
const PER_QUERY: usize = 8;
const MOST_HITS: usize = 12;
/// Papers of the person's own handed over besides, for an idea: they take no database's place.
const OF_SHELF: usize = 4;
/// What a search among the person's own papers is called where a database's key stands.
pub const SHELF: &str = "library";
/// Characters of an abstract and of a full text handed over.
const ABSTRACT: usize = 1800;
const TEXT: usize = 60_000;
/// Papers whose full text is asked for before an idea goes without one.
const TEXTS_TRIED: usize = 3;

/// How far an exploration goes, set before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    /// Ideas asked for before anything is read.
    pub seeds: usize,
    /// Ideas that are asked what new idea their papers open. The others are only looked for.
    pub expand: usize,
    /// Ideas looked for at once: each is a search and a model's reading, so more at once is sooner and asks the
    /// databases and the model service more at a time.
    pub at_once: usize,
    /// Papers the model may tie to one idea.
    pub papers: usize,
    /// The databases searched, keys of `sources::KINDS`.
    pub sources: Vec<String>,
    /// Whether the open full text of one paper an idea is read.
    pub fulltext: bool,
    /// The language ideas and remarks are written in, as `ai::language_name` reads it.
    pub language: String,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { seeds: 4, expand: 8, at_once: 3, papers: 5, sources: vec!["europepmc".into()], fulltext: true, language: "zh".into() }
    }
}

/// What an idea was thought of over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// Before anything was read.
    #[default]
    Seed,
    Abstract,
    Fulltext,
    /// The person wrote it into the record.
    Own,
}

/// Where an idea stands in the queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Waiting,
    Working,
    /// Looked for, and something was read.
    Checked,
    /// Looked for, and nothing could be read: `Idea::verdict` says why.
    Unread,
}

/// What the model made of an idea after reading. It is a remark, not a decision: see the head of this file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Alive,
    Done,
    Refuted,
}

impl Status {
    /// The status in words, for what a model reads (the record, 复核's question): a key such as `alive` in a Chinese
    /// record is echoed into a Chinese answer.
    pub fn said(self) -> &'static str {
        match self { Status::Alive => "仍然值得做", Status::Done => "核心已有人做", Status::Refuted => "前提被否定" }
    }
}

/// What a paper means for an idea.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// It did the core of the idea.
    Done,
    /// It did a part, or did it in another material or system.
    #[default]
    Partial,
    /// It gives a method, a material or data that make the idea possible.
    Ground,
    /// Its result is against the idea's premise.
    Against,
    /// Its abstract names something unsolved.
    Gap,
    /// Its full text: what the authors say is open.
    Open,
    /// Its full text, read for whether it did the idea already.
    Covers,
}

/// The roles a model may give a paper from its abstract, as it writes them, with what each is called.
pub const ROLES: [(Role, &str, &str); 5] = [(Role::Done, "done", "已经做了"), (Role::Partial, "partial", "做了一部分"), (Role::Ground, "ground", "提供了基础"), (Role::Against, "against", "与前提相反"), (Role::Gap, "gap", "指出了空白")];

impl Role {
    /// Whether it was said of a paper's full text, not of its abstract.
    pub fn of_fulltext(self) -> bool {
        matches!(self, Role::Open | Role::Covers)
    }

    /// What a paper of this role is called beside an idea.
    pub fn label(self) -> &'static str {
        match self {
            Role::Open => "作者说还没解决",
            Role::Covers => "读全文核对",
            role => ROLES.iter().find(|(known, ..)| *known == role).map_or("", |(_, _, label)| label),
        }
    }
}

/// A query for one database.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    pub source: String,
    pub query: String,
}

/// A query as it was run: how many records the database has for it and how many came.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Searched {
    pub source: String,
    pub query: String,
    pub total: Option<u64>,
    pub got: usize,
    pub error: String,
}

/// A paper tied to an idea: what it means for it, and the sentence that says so.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    /// Its place in `Exploration::papers`.
    pub paper: usize,
    pub role: Role,
    pub quote: String,
    /// Whether the sentence stands in the text it was said to be from, and on which page of the full text.
    pub found: bool,
    pub page: Option<usize>,
    pub note: String,
}

/// One idea, with where it came from and what was read for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Idea {
    /// Its number, from 1: its place in `Exploration::ideas` and what `I3` means.
    pub id: usize,
    /// The idea it came from and the paper that opened it (a place in `Exploration::papers`).
    pub parent: Option<usize>,
    pub paper: Option<usize>,
    pub basis: Basis,
    /// The model said it left the direction of its parent for another.
    pub far: bool,
    pub title: String,
    pub statement: String,
    /// The sentence of `paper` that opened it, and whether it stands there.
    pub spark: String,
    pub spark_found: bool,
    pub spark_page: Option<usize>,
    pub queries: Vec<Query>,
    pub searched: Vec<Searched>,
    pub state: State,
    /// New ideas were asked of it, or are being.
    pub asked: bool,
    pub status: Status,
    pub verdict: String,
    pub links: Vec<Link>,
    /// What the full texts read afterwards said of what was judged from their abstracts (`explore_check`).
    pub corrections: Vec<crate::explore_check::Correction>,
    /// The person ended this branch. What comes from a cut idea is cut with it (`Exploration::is_cut`).
    pub cut: bool,
    /// The person put it first.
    pub starred: bool,
    /// The person asked for it, or for what else it opens (`Exploration::again`, `take_another`): it is looked for
    /// first and asked for a new idea whatever the plan has left, until a round of it came.
    pub wanted: bool,
    /// How far the person moved it on the canvas from where it is placed (`Exploration::layout`), in the canvas's
    /// own points at its own size. What came from it moves with it (`Exploration::moved`).
    pub moved: (f32, f32),
}

impl Idea {
    /// What is known of it: an idea that was read for and waits for another round (`Exploration::again`, a star)
    /// still says what the last round read, so it stands as looked for wherever the record is told.
    pub fn known(&self) -> State {
        if matches!(self.state, State::Waiting | State::Working) && !self.links.is_empty() { State::Checked } else { self.state }
    }
}

/// A paper of the record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Held {
    pub paper: Paper,
    /// Its full text was read.
    pub fulltext: bool,
    /// Whether its full text is to be held against what was judged from its abstract (`explore_check`), and why that did not come.
    pub check: crate::explore_check::Check,
    pub trouble: String,
}

/// What an exploration cost so far, in requests to the model and in characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub requests: usize,
    pub sent: usize,
    pub received: usize,
}

impl Spent {
    pub(crate) fn add(&mut self, more: Spent) {
        (self.requests, self.sent, self.received) = (self.requests + more.requests, self.sent + more.sent, self.received + more.received);
    }
}

/// An exploration: the keyword, the ideas in the order they were thought of, and the papers they are tied to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Exploration {
    pub id: String,
    pub keyword: String,
    pub created_at: String,
    pub plan: Plan,
    /// The papers of the library the person began it from, by their ids there. Empty: from the keyword.
    pub from: Vec<String>,
    pub ideas: Vec<Idea>,
    pub papers: Vec<Held>,
    /// The summary written at the end, when one was.
    pub summary: String,
    pub spent: Spent,
}

/// Where an idea stands when the record is drawn (`Exploration::layout`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub id: usize,
    pub depth: usize,
    pub row: f32,
}

/// One idea to look for, with all that looking for it needs: it is handed to another thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub idea: usize,
    /// Whether the papers are asked for a new idea.
    pub expand: bool,
    pub keyword: String,
    pub title: String,
    pub statement: String,
    /// Where it came from, in a sentence; empty for a seed.
    pub lineage: String,
    /// The titles of the ideas there are, so that a new one repeats none.
    pub others: Vec<String>,
    pub queries: Vec<Query>,
    /// The papers whose full text was read for it in an earlier round: another is read this time, when one can be had.
    pub read: Vec<Paper>,
    pub plan: Plan,
}

/// What `work` reaches outside with.
pub struct Outside<'a> {
    pub fetch: Fetch<'a>,
    /// The model: instructions and a question in, its answer out.
    pub ask: &'a dyn Fn(&str, &str) -> Result<String, String>,
    /// The pages of a paper's full text, when it can be had (a library's own, or `open_pages`).
    pub pages: &'a dyn Fn(&Paper) -> Option<Vec<String>>,
    /// The person's own papers that say what a query asks, at most so many, and how many there are
    /// (`explore_shelf::Shelf::search`). None when there are no papers to look through.
    pub shelf: &'a dyn Fn(&str, usize) -> Option<(usize, Vec<Paper>)>,
}

/// Where the work on an idea stands, for whoever shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    Searching(Query),
    Searched(Searched),
    /// The abstracts of this many hits are with the model.
    Judging(usize),
    /// A full text is being looked for, then read: the paper's title.
    Opening(String),
    Reading(String),
}

/// A hit tied to the idea, before it has a place in the record.
#[derive(Clone, Debug, PartialEq)]
pub struct Tie {
    pub hit: usize,
    pub role: Role,
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
    pub note: String,
}

/// A new idea a hit opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprout {
    pub hit: usize,
    pub title: String,
    pub statement: String,
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
    pub far: bool,
    pub queries: Vec<Query>,
}

/// What the model made of an idea's hits from their abstracts.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    pub ties: Vec<Tie>,
    pub status: Status,
    pub verdict: String,
    pub child: Option<Sprout>,
}

/// What it made of one hit's full text.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub hit: usize,
    pub ties: Vec<Tie>,
    /// When the text was read for whether it did the idea already: what became of the idea.
    pub verdict: Option<(Status, String)>,
    pub child: Option<Sprout>,
}

/// What looking for one idea brought.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The queries composed for an idea that came with none (the person's own).
    pub queries: Vec<Query>,
    pub searched: Vec<Searched>,
    pub hits: Vec<Paper>,
    pub judged: Result<Judged, String>,
    pub reading: Option<Reading>,
    pub spent: Spent,
}

impl Outcome {
    /// Why nothing came, when that is of the moment (`sources::not_now`: the network, a busy service) and says
    /// nothing of the idea: the caller has it wait and tries again (`Exploration::put_back`) in place of writing it down.
    pub fn unreached(&self) -> Option<&str> {
        self.judged.as_ref().err().map(String::as_str).filter(|error| sources::not_now(error))
    }
}

impl Exploration {
    pub fn new(keyword: &str, plan: Plan) -> Exploration {
        Exploration { id: crate::model::new_id("X"), keyword: keyword.trim().to_string(), created_at: crate::time::now_iso(), plan, ..Default::default() }
    }

    /// The question that asks for the first ideas.
    pub fn seed_prompt(&self) -> String {
        format!(
            "方向：{}\n\n就这个方向提出 {} 个研究思路，彼此取向明显不同（不同的问题，不是同一个问题的几种说法）。这是查文献之前的想法，之后会逐个去查有没有人做过，所以不必求稳。title 和 statement 用{}写。\n\n{}\n\n输出：\n{{\"ideas\": [{{\"title\": \"不超过 20 个字的名称\", \"statement\": \"两三句：做什么、怎么做、预期看到什么\", \"queries\": [{{\"source\": \"数据库的键\", \"query\": \"检索式\"}}]}}]}}",
            self.keyword, self.plan.seeds, ai::language_name(&self.plan.language), queries_note(&self.plan.sources)
        )
    }

    /// `seed_prompt` in a library: the model is shown papers of it (`papers`, numbered), and an idea may be opened by a
    /// sentence of one. `chosen`: the person began from these papers, and every idea is to come of one.
    pub fn seed_prompt_from(&self, papers: &[Paper], chosen: bool) -> String {
        if papers.is_empty() { return self.seed_prompt() }
        let mut shown = String::new();
        for (n, paper) in papers.iter().enumerate() {
            shown.push_str(&format!("[{}] {}（{}，{}，{}）\n", n + 1, paper.title, first_author(paper), paper.year.map_or("年份不详".into(), |year| year.to_string()), paper.journal));
            if !paper.abstract_text.trim().is_empty() { shown.push_str(&format!("{}\n", paper.abstract_text.trim().chars().take(ABSTRACT).collect::<String>())) }
        }
        let rule = if chosen { "用户要从这些文献出发：每个思路都由其中一篇里的一句话引出" } else { "这些是用户的文献库里已有的文献，用户熟悉它们。思路可以由其中一篇里的一句话引出，与方向无关的不必理会；也可以不从它们来，但不要提出它们已经做过的事" };
        format!(
            "方向：{}\n\n用户文献库里的文献：\n\n{shown}\n就这个方向提出 {} 个研究思路，彼此取向明显不同（不同的问题，不是同一个问题的几种说法）。{rule}。由一篇文献引出的，from 写它的编号，quote 是引出它的那句原文，逐字摘自上面那一篇的题目或摘要（不翻译、不改写、不拼接）；不是从它们来的，from 写 0，quote 留空。之后会逐个去查有没有人做过，所以不必求稳。title 和 statement 用{}写。\n\n{}\n\n输出：\n{{\"ideas\": [{{\"title\": \"不超过 20 个字的名称\", \"statement\": \"两三句：做什么、怎么做、预期看到什么\", \"from\": 0, \"quote\": \"\", \"queries\": [{{\"source\": \"数据库的键\", \"query\": \"检索式\"}}]}}]}}",
            self.keyword, self.plan.seeds, ai::language_name(&self.plan.language), queries_note(&self.plan.sources)
        )
    }

    /// Take the first ideas from the model's answer. The ids of those taken.
    pub fn take_seeds(&mut self, reply: &str) -> Result<Vec<usize>, String> {
        self.take_seeds_from(reply, &[])
    }

    /// `take_seeds` of the answer to `seed_prompt_from`: an idea one of `papers` opened has that paper and its sentence.
    pub fn take_seeds_from(&mut self, reply: &str, papers: &[Paper]) -> Result<Vec<usize>, String> {
        let reply = object(reply)?;
        let mut taken = vec![];
        for item in reply["ideas"].as_array().into_iter().flatten().take(self.plan.seeds) {
            let (title, statement, queries) = (text(item, "title"), text(item, "statement"), queries_of(item, &self.plan.sources));
            if title.is_empty() || statement.is_empty() || queries.is_empty() { continue }
            let id = self.ideas.len() + 1;
            let mut idea = Idea { id, title, statement, queries, ..Default::default() };
            if let Some(hit) = item["from"].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|hit| *hit < papers.len()) {
                let spark = text(item, "quote");
                (idea.basis, idea.spark_found) = (Basis::Abstract, ai::locate_quote(&spark, &papers[hit], None).is_some());
                (idea.paper, idea.spark) = (place(&mut self.papers, papers, hit), spark);
            }
            self.ideas.push(idea);
            taken.push(id);
        }
        if taken.is_empty() { return Err("模型没有给出可以去查的思路。".into()) }
        Ok(taken)
    }

    /// The question that asks for one more idea beside those there are, when the person wants another to start
    /// from: it is told what each came to, and which the person put down, so the new one is neither of them again.
    pub fn another_prompt(&self) -> String {
        let mut have = String::new();
        for idea in &self.ideas {
            let came = match (self.is_cut(idea.id), idea.known(), idea.status) {
                (true, ..) => "（用户放下了）",
                (_, State::Checked, Status::Done) => "（查过：已有人做）",
                (_, State::Checked, Status::Refuted) => "（查过：前提被文献否定）",
                _ => "",
            };
            have.push_str(&format!("- {}{came}\n", idea.title));
        }
        if have.is_empty() { have.push_str("（还没有）\n") }
        format!(
            "方向：{}\n\n这个方向已经有下面这些思路：\n{have}\n再提出 1 个研究思路，取向与已有的每一个都明显不同（另一个问题，不是其中某一个换个说法，也不是用户放下的那些换个样子）。这是查文献之前的想法，之后会去查有没有人做过，所以不必求稳。title 和 statement 用{}写。\n\n{}\n\n输出：\n{{\"ideas\": [{{\"title\": \"不超过 20 个字的名称\", \"statement\": \"两三句：做什么、怎么做、预期看到什么\", \"queries\": [{{\"source\": \"数据库的键\", \"query\": \"检索式\"}}]}}]}}",
            self.keyword, ai::language_name(&self.plan.language), queries_note(&self.plan.sources)
        )
    }

    /// Take the one more idea from the model's answer to `another_prompt`: the first it gives that can be looked
    /// for and is none of those there are. It stands beside the seeds and is the person's ask (`Idea::wanted`).
    pub fn take_another(&mut self, reply: &str) -> Result<usize, String> {
        let reply = object(reply)?;
        let fresh = reply["ideas"].as_array().into_iter().flatten().find_map(|item| {
            let (title, statement, queries) = (text(item, "title"), text(item, "statement"), queries_of(item, &self.plan.sources));
            (!title.is_empty() && !statement.is_empty() && !queries.is_empty() && !self.ideas.iter().any(|idea| title_key(&idea.title) == title_key(&title))).then_some((title, statement, queries))
        });
        let Some((title, statement, queries)) = fresh else { return Err("模型没有给出一个新的、可以去查的思路。".into()) };
        let id = self.ideas.len() + 1;
        self.ideas.push(Idea { id, title, statement, queries, wanted: true, ..Default::default() });
        Ok(id)
    }

    pub fn idea(&self, id: usize) -> Option<&Idea> {
        self.ideas.get(id.checked_sub(1)?)
    }

    /// Whether an idea's branch was ended: the idea itself or one it came from.
    pub fn is_cut(&self, id: usize) -> bool {
        let mut at = self.idea(id);
        while let Some(idea) = at {
            if idea.cut { return true }
            at = idea.parent.and_then(|parent| self.idea(parent));
        }
        false
    }

    /// How many ideas stand between this one and a seed.
    pub fn depth(&self, id: usize) -> usize {
        let (mut depth, mut at) = (0, self.idea(id).and_then(|idea| idea.parent));
        while let Some(parent) = at {
            depth += 1;
            at = self.idea(parent).and_then(|idea| idea.parent);
        }
        depth
    }

    /// End a branch, or take one up again. A cut idea that is being looked for is still written into the record
    /// when it comes back, with what it opened: taking the branch up again finds them there.
    pub fn cut(&mut self, id: usize, cut: bool) {
        if let Some(idea) = id.checked_sub(1).and_then(|at| self.ideas.get_mut(at)) { idea.cut = cut }
    }

    /// Put an idea first, or no longer. A starred idea is asked for a new idea whatever is left of the plan, and
    /// one that was only looked for goes back into the queue for it: this is how the person goes on from an idea.
    pub fn star(&mut self, id: usize, starred: bool) {
        let Some(idea) = id.checked_sub(1).and_then(|at| self.ideas.get_mut(at)) else { return };
        idea.starred = starred;
        if starred && !idea.asked && matches!(idea.state, State::Checked | State::Unread) { idea.state = State::Waiting }
    }

    /// Another round from an idea that was looked for: it goes back into the queue, first, and is asked what else
    /// its papers open whatever the plan has left, even when it was asked before. What the last round read stays
    /// with it until the new one comes. Whether it took: not an idea that waits or is being looked for already.
    pub fn again(&mut self, id: usize) -> bool {
        let Some(idea) = id.checked_sub(1).and_then(|at| self.ideas.get_mut(at)).filter(|idea| matches!(idea.state, State::Checked | State::Unread)) else { return false };
        (idea.state, idea.wanted) = (State::Waiting, true);
        true
    }

    /// An idea of the person's own, under the idea it goes on from (or beside the seeds). It is starred: what the
    /// person wrote is looked for first, and asked for a new idea. Its queries are composed when it is looked for
    /// (`work`). None when it says nothing or its parent is not there.
    pub fn add_own(&mut self, parent: Option<usize>, title: &str, statement: &str) -> Option<usize> {
        let (title, statement) = (title.trim(), statement.trim());
        if title.is_empty() && statement.is_empty() || parent.is_some_and(|parent| self.idea(parent).is_none()) { return None }
        let id = self.ideas.len() + 1;
        // One line is both: a name to show and what to look for.
        let (title, statement) = (if title.is_empty() { statement.chars().take(24).collect() } else { title.to_string() }, if statement.is_empty() { title.to_string() } else { statement.to_string() });
        self.ideas.push(Idea { id, parent, basis: Basis::Own, title, statement, starred: true, ..Default::default() });
        Some(id)
    }

    /// How the record's papers are called in a text: by its own labels (`P3`), or `named`, for a conversation that
    /// numbers its papers itself and would take `P3` for one of its own, by author and year (〔Li 2025〕, a letter
    /// added where two would read the same).
    fn labels(&self, named: bool) -> Vec<String> {
        if !named { return (1..=self.papers.len()).map(|n| format!("P{n}")).collect() }
        let plain: Vec<String> = self.papers.iter().map(|held| format!("{} {}", first_author(&held.paper), held.paper.year.map_or("n.d.".into(), |year| year.to_string())).trim().to_string()).collect();
        plain.iter().enumerate().map(|(n, name)| {
            let twin = plain.iter().filter(|other| *other == name).count() > 1;
            let letter = if twin { ((b'a' + (plain[..n].iter().filter(|other| *other == name).count() % 26) as u8) as char).to_string() } else { String::new() };
            format!("〔{name}{letter}〕")
        }).collect()
    }

    /// One idea as it is handed to a conversation: what it says, where it came from, what was read for it and
    /// what the model made of it, with the papers it names. Empty when there is no such idea.
    pub fn about(&self, id: usize) -> String {
        self.about_as(id, false)
    }

    /// `about` for a conversation: the papers by author and year (`labels`).
    pub fn about_named(&self, id: usize) -> String {
        self.about_as(id, true)
    }

    fn about_as(&self, id: usize, named: bool) -> String {
        let Some(idea) = self.idea(id) else { return String::new() };
        let labels = self.labels(named);
        let mut out = format!("探索「{}」里的思路 I{}：{}\n{}\n", self.keyword, idea.id, idea.title, idea.statement);
        if let Some(parent) = idea.parent.and_then(|parent| self.idea(parent)) {
            match idea.paper.and_then(|paper| self.papers.get(paper).map(|held| (paper, held))) {
                Some((paper, held)) => out.push_str(&format!("来历：由 I{}「{}」读 {}《{}》的{}想到{}，那句话是：“{}”{}\n", parent.id, parent.title, labels[paper], held.paper.title, if idea.basis == Basis::Fulltext { "全文" } else { "摘要" }, if idea.far { "（离开了原来的方向）" } else { "" }, idea.spark, if idea.spark_found { "" } else { "（这句话在原文里没有找到）" })),
                None => out.push_str(&format!("来历：用户在 I{}「{}」之下自己写的。\n", parent.id, parent.title)),
            }
        } else if let Some((paper, held)) = idea.paper.and_then(|paper| self.papers.get(paper).map(|held| (paper, held))) {
            out.push_str(&format!("来历：起点，由用户文献库里的 {}《{}》的摘要想到，那句话是：“{}”{}\n", labels[paper], held.paper.title, idea.spark, if idea.spark_found { "" } else { "（这句话在原文里没有找到）" }));
        } else {
            out.push_str(if idea.basis == Basis::Own { "来历：用户自己写的。\n" } else { "来历：起点，查文献之前由模型提出。\n" });
        }
        match idea.known() {
            State::Waiting | State::Working => out.push_str("还没有查文献。\n"),
            State::Unread => out.push_str(&format!("没有读到文献：{}\n", idea.verdict)),
            State::Checked => out.push_str(&format!("读过文献之后（模型的看法，不是定论）：{}\n", in_words(&idea.verdict, &labels))),
        }
        if self.is_cut(idea.id) { out.push_str("用户剪掉了这一支。\n") }
        let mut named_papers: Vec<usize> = idea.paper.into_iter().chain(idea.links.iter().map(|link| link.paper)).collect();
        for link in &idea.links {
            out.push_str(&format!("- {} {}（依据{}{}{}）：{} “{}”\n", labels[link.paper], link.role.label(), if link.role.of_fulltext() { "全文" } else { "摘要" }, link.page.map_or(String::new(), |page| format!(" p.{page}")), if link.found { "" } else { "，引文没有找到" }, in_words(&link.note, &labels), link.quote));
        }
        for said in &idea.corrections {
            named_papers.push(said.paper);
            out.push_str(&format!("- {}\n", said.told(&labels)));
        }
        named_papers.sort_unstable();
        named_papers.dedup();
        for n in named_papers.into_iter().filter(|n| *n < self.papers.len()) {
            out.push_str(&reference(&labels[n], &self.papers[n].paper));
        }
        out
    }

    /// How far an idea stands from where it is placed: what the person moved it by, and each idea it came from,
    /// so a branch is moved by its root.
    pub fn moved(&self, id: usize) -> (f32, f32) {
        let (mut by, mut at) = ((0., 0.), self.idea(id));
        while let Some(idea) = at {
            by = (by.0 + idea.moved.0, by.1 + idea.moved.1);
            at = idea.parent.filter(|parent| *parent < idea.id).and_then(|parent| self.idea(parent));
        }
        by
    }

    /// The person moved an idea: `by` is how far it now stands from its place, itself alone.
    pub fn move_to(&mut self, id: usize, by: (f32, f32)) {
        if let Some(idea) = id.checked_sub(1).and_then(|at| self.ideas.get_mut(at)).filter(|_| by.0.is_finite() && by.1.is_finite()) { idea.moved = by }
    }

    /// Put every idea back where it is placed. Whether any had been moved.
    pub fn tidy(&mut self) -> bool {
        let moved = self.ideas.iter().any(|idea| idea.moved != (0., 0.));
        for idea in &mut self.ideas { idea.moved = (0., 0.) }
        moved
    }

    /// Ask more of the plan once it is used up: `more` further ideas may be asked what their papers open, and as
    /// many of those that were only looked for go back into the queue for it (the starred first, then those
    /// nearest the seeds). How many went back.
    pub fn extend(&mut self, more: usize) -> usize {
        // Stars are asked past the plan: what is added is counted from what was asked, so `more` are really left.
        self.plan.expand = self.plan.expand.max(self.ideas.iter().filter(|idea| idea.asked).count()) + more;
        let mut again: Vec<usize> = self.ideas.iter().filter(|idea| idea.state == State::Checked && !idea.asked && !self.is_cut(idea.id)).map(|idea| idea.id).collect();
        again.sort_by_key(|&id| (!self.ideas[id - 1].starred, self.depth(id), id));
        again.truncate(more);
        for id in &again { self.ideas[id - 1].state = State::Waiting }
        again.len()
    }

    /// Where each idea stands when the record is drawn as a tree growing to the right, in the order of their
    /// numbers: its column is how far it is from a seed, its row one idea high. An idea nothing came from takes
    /// the next row; one that opened others stands in the middle of theirs.
    pub fn layout(&self) -> Vec<Placed> {
        let mut placed: Vec<Placed> = self.ideas.iter().map(|idea| Placed { id: idea.id, depth: 0, row: 0. }).collect();
        let mut children: Vec<Vec<usize>> = vec![vec![]; self.ideas.len() + 1];
        for idea in &self.ideas { children[idea.parent.filter(|parent| *parent < idea.id).unwrap_or(0)].push(idea.id) }
        // An idea's parent has a smaller number, so a stack that takes the last child first walks every branch.
        fn place(id: usize, depth: usize, children: &[Vec<usize>], next: &mut f32, placed: &mut [Placed]) -> f32 {
            let rows: Vec<f32> = children[id].iter().map(|child| place(*child, depth + 1, children, next, placed)).collect();
            let row = match (rows.first(), rows.last()) {
                (Some(first), Some(last)) => (first + last) / 2.,
                _ => {
                    *next += 1.;
                    *next - 1.
                }
            };
            placed[id - 1] = Placed { id, depth, row };
            row
        }
        let mut next = 0.;
        for seed in &children[0] { place(*seed, 0, &children, &mut next, &mut placed); }
        placed
    }

    /// The ideas that wait and whose branch was not ended, in the order they will be looked for: the starred and
    /// those the person asked for, then those nearest the seeds, of those the ones whose opening sentence was found, one of each parent before
    /// a second of any.
    pub fn queue(&self) -> Vec<usize> {
        let mut waiting: Vec<&Idea> = self.ideas.iter().filter(|idea| idea.state == State::Waiting && !self.is_cut(idea.id)).collect();
        waiting.sort_by_key(|idea| (!(idea.starred || idea.wanted), self.depth(idea.id), idea.parent.is_some() && !idea.spark_found, self.ideas[..idea.id - 1].iter().filter(|other| other.parent == idea.parent).count(), idea.id));
        waiting.iter().map(|idea| idea.id).collect()
    }

    /// How many ideas are still to be asked for a new one.
    pub fn left(&self) -> usize {
        self.plan.expand.saturating_sub(self.ideas.iter().filter(|idea| idea.asked).count())
    }

    /// The next idea to look for, marked as being worked on. None when nothing waits.
    pub fn next_job(&mut self) -> Option<Job> {
        let id = *self.queue().first()?;
        let expand = self.ideas[id - 1].starred || self.ideas[id - 1].wanted || self.left() > 0;
        let (lineage, others) = (self.lineage(id), self.ideas.iter().map(|idea| idea.title.clone()).collect());
        let before = &self.ideas[id - 1];
        let read = before.links.iter().filter(|link| link.role.of_fulltext()).map(|link| link.paper).chain(before.corrections.iter().map(|said| said.paper)).filter_map(|paper| self.papers.get(paper)).map(|held| held.paper.clone()).collect();
        let idea = &mut self.ideas[id - 1];
        (idea.state, idea.asked) = (State::Working, expand);
        Some(Job { idea: id, expand, keyword: self.keyword.clone(), title: idea.title.clone(), statement: idea.statement.clone(), lineage, others, queries: idea.queries.clone(), read, plan: self.plan.clone() })
    }

    /// Whether nothing waits and nothing is being looked for, nor a full text to be held against an idea.
    pub fn done(&self) -> bool {
        self.queue().is_empty() && !self.ideas.iter().any(|idea| idea.state == State::Working) && self.checking() == 0
    }

    /// A record read back after the program was closed while it worked: what was being looked for waits again.
    pub fn resumed(mut self) -> Exploration {
        for idea in self.ideas.iter_mut().filter(|idea| idea.state == State::Working) {
            (idea.state, idea.asked) = (State::Waiting, false);
        }
        for held in self.papers.iter_mut().filter(|held| held.check == crate::explore_check::Check::Working) { held.check = crate::explore_check::Check::Waiting }
        self
    }

    /// An idea that was handed out and could not be looked for (`Outcome::unreached`) waits again, as if it had
    /// not been handed out: nothing is written of it but the queries composed for it, which need not be asked for twice.
    pub fn put_back(&mut self, id: usize, outcome: Outcome) {
        self.spent.add(outcome.spent);
        let Some(idea) = id.checked_sub(1).and_then(|at| self.ideas.get_mut(at)).filter(|idea| idea.state == State::Working) else { return };
        (idea.state, idea.asked) = (State::Waiting, false);
        if idea.queries.is_empty() { idea.queries = outcome.queries }
    }

    /// The ideas whose branch stands and that were looked for without it coming to anything to read for a reason
    /// other than an empty shelf: a search that failed, an answer that could not be read.
    pub fn failed(&self) -> Vec<usize> {
        self.ideas.iter().filter(|idea| idea.state == State::Unread && idea.verdict != NOTHING_READ && !self.is_cut(idea.id)).map(|idea| idea.id).collect()
    }

    /// Have every idea that did not come (`failed`) wait again. Whether there was one.
    pub fn retry(&mut self) -> bool {
        let failed = self.failed();
        for id in &failed {
            let idea = &mut self.ideas[id - 1];
            (idea.state, idea.asked) = (State::Waiting, false);
            idea.verdict.clear();
            idea.searched.clear();
        }
        !failed.is_empty()
    }

    /// Where an idea came from, for the model that is asked about it.
    fn lineage(&self, id: usize) -> String {
        let Some(idea) = self.idea(id) else { return String::new() };
        match (idea.parent.and_then(|parent| self.idea(parent)), idea.paper.and_then(|paper| self.papers.get(paper))) {
            (Some(parent), Some(held)) => format!("它是从思路「{}」来的，读《{}》里这句话时想到：“{}”", parent.title, held.paper.title, idea.spark),
            (Some(parent), None) => format!("它是用户在思路「{}」之下自己写的。", parent.title),
            (None, Some(held)) => format!("它是读用户文献库里的《{}》这句话时想到的：“{}”", held.paper.title, idea.spark),
            _ => String::new(),
        }
    }

    /// Put what looking for an idea brought into the record. The ids of the ideas it opened.
    pub fn finish(&mut self, id: usize, outcome: Outcome) -> Vec<usize> {
        if self.idea(id).is_none() { return vec![] }
        self.spent.add(outcome.spent);
        let hits = &outcome.hits;
        let mut born: Vec<Idea> = vec![];
        let mut links = vec![];
        let (mut state, mut status) = (State::Checked, Status::Alive);
        let mut verdict;
        let sprout = |papers: &mut Vec<Held>, child: Sprout, basis: Basis| -> Option<Idea> {
            let paper = place(papers, hits, child.hit)?;
            Some(Idea { parent: Some(id), paper: Some(paper), basis, far: child.far, title: child.title, statement: child.statement, spark: child.quote, spark_found: child.found, spark_page: child.page, queries: child.queries, ..Default::default() })
        };
        match outcome.judged {
            Err(error) => (state, verdict) = (State::Unread, error),
            Ok(judged) => {
                for tie in judged.ties {
                    let Some(paper) = place(&mut self.papers, hits, tie.hit) else { continue };
                    let note = relabel(&tie.note, &mut self.papers, hits);
                    links.push(Link { paper, role: tie.role, quote: tie.quote, found: tie.found, page: tie.page, note });
                }
                (status, verdict) = (judged.status, relabel(&judged.verdict, &mut self.papers, hits));
                born.extend(judged.child.and_then(|child| sprout(&mut self.papers, child, Basis::Abstract)));
            }
        }
        if let Some(reading) = outcome.reading && let Some(paper) = place(&mut self.papers, hits, reading.hit) {
            self.papers[paper].fulltext = true;
            links.extend(reading.ties.into_iter().map(|tie| Link { paper, role: tie.role, quote: tie.quote, found: tie.found, page: tie.page, note: tie.note }));
            // The full text has the last word on what became of the idea.
            if let Some((after, words)) = reading.verdict { (status, verdict) = (after, format!("{verdict}\n\n读了 [P{}] 的全文之后：{words}", paper + 1)) }
            born.extend(reading.child.and_then(|child| sprout(&mut self.papers, child, Basis::Fulltext)));
        }
        let idea = &mut self.ideas[id - 1];
        if idea.queries.is_empty() { idea.queries = outcome.queries }
        if state == State::Checked {
            // A further round reads another full text: what the earlier ones said of theirs stays with the idea.
            let earlier: Vec<Link> = idea.links.iter().filter(|link| link.role.of_fulltext() && !links.iter().any(|now| now.role.of_fulltext() && now.paper == link.paper)).cloned().collect();
            links.extend(earlier);
            // The round the person asked for came.
            idea.wanted = false;
        } else {
            // A round that did not come takes nothing from what an earlier one read.
            links = std::mem::take(&mut idea.links);
        }
        (idea.state, idea.status, idea.verdict, idea.links, idea.searched) = (state, status, verdict.trim().to_string(), links, outcome.searched);
        // What a full text said before this round still has the last word on its own paper.
        if idea.state == State::Checked { crate::explore_check::hold_to(idea) }
        let mut ids = vec![];
        for mut child in born {
            child.id = self.ideas.len() + 1;
            ids.push(child.id);
            self.ideas.push(child);
        }
        ids
    }

    /// The whole record as text: what the summary is written from, and what is copied out.
    pub fn record(&self) -> String {
        self.record_as(false)
    }

    /// `record` for a conversation: the papers by author and year (`labels`).
    pub fn record_named(&self) -> String {
        self.record_as(true)
    }

    fn record_as(&self, named: bool) -> String {
        let labels = self.labels(named);
        let mut record = format!("方向：{}\n\n思路（按提出的先后）：\n", self.keyword);
        for idea in &self.ideas {
            let origin = match (idea.parent, idea.paper.filter(|paper| *paper < labels.len())) {
                (Some(parent), Some(paper)) => format!("由 I{parent} 读 {} 的{}引出{}{}：“{}”", labels[paper], if idea.basis == Basis::Fulltext { "全文" } else { "摘要" }, if idea.far { "，离开了原来的方向" } else { "" }, if idea.spark_found { "" } else { "（这句话在原文里没有找到）" }, idea.spark),
                (Some(parent), None) => format!("用户在 I{parent} 之下自己写的"),
                (None, Some(paper)) => format!("起点，由用户文献库里的 {} 的摘要引出{}：“{}”", labels[paper], if idea.spark_found { "" } else { "（这句话在原文里没有找到）" }, idea.spark),
                _ if idea.basis == Basis::Own => "用户自己写的".into(),
                _ => "起点，查文献之前提出".into(),
            };
            let standing = match (self.is_cut(idea.id), idea.known()) {
                (true, _) => "用户剪掉了这一支".to_string(),
                (_, State::Waiting | State::Working) => "还没有查文献".to_string(),
                (_, State::Unread) => format!("没有读到文献。{}", idea.verdict),
                (_, State::Checked) => format!("{}。{}", idea.status.said(), in_words(&idea.verdict, &labels)),
            };
            record.push_str(&format!("\nI{} {}{}（{origin}）\n  {}\n  状态：{standing}\n", idea.id, idea.title, if idea.starred { "（用户标了星）" } else { "" }, idea.statement));
            for searched in &idea.searched {
                let came = if searched.error.is_empty() { format!("共 {} 条，读了前 {} 条", searched.total.map_or("?".into(), |n| n.to_string()), searched.got) } else { format!("失败：{}", searched.error) };
                record.push_str(&format!("  检索 {}：{} → {came}\n", searched.source, searched.query));
            }
            for link in &idea.links {
                record.push_str(&format!("  {} {}（依据{}{}）：{} “{}”\n", labels[link.paper], link.role.label(), if link.role.of_fulltext() { "全文" } else { "摘要" }, if link.found { "" } else { "，引文没有找到" }, in_words(&link.note, &labels), link.quote));
            }
            for said in &idea.corrections { record.push_str(&format!("  {}\n", said.told(&labels))) }
        }
        record.push_str("\n文献：\n");
        for (n, held) in self.papers.iter().enumerate() { record.push_str(&reference(&labels[n], &held.paper)) }
        record
    }

    /// The question that asks for the summary (its instructions are `WRITER`).
    pub fn summary_prompt(&self) -> String {
        format!(
            "{}\n\n依据这份记录用{}写汇总：\n1. 「最值得做的思路」：最多 3 个，按你的把握排序，只从状态是 alive 的思路里选，用户标了星的优先。每个写：一句话说清做什么；读过的文献做到了哪里、没做什么（用 [P3] 这样的标签引用记录里的文献，写明依据的是摘要还是全文）；第一步做什么实验或分析；最可能失败在哪里。\n2. 「放下的思路」：每个一行，写为什么放下，引用让它放下的文献；用户剪掉的只说是用户剪掉的。\n3. 「没有查到的」：哪些思路的检索没有命中、没有读到文献或还没有查，这些不能说成没人做过。",
            self.record(), ai::language_name(&self.plan.language)
        )
    }
}

/// Papers of the library a model is shown when it is asked for the first ideas: with their abstracts when they are
/// near the keyword or the person began from them, by their titles alone when none is.
const STARTS: usize = 8;
const TITLES: usize = 40;
/// The papers an exploration may be begun from.
pub const MOST_FROM: usize = 12;

/// What the first ideas are asked for beside (`seed_prompt_from`): the papers the person began from, those of the
/// library nearest the keyword, or the titles of what it holds where the words say nothing to it (a Chinese keyword
/// over English abstracts).
pub fn starts(shelf: &crate::explore_shelf::Shelf, run: &Exploration) -> Vec<Paper> {
    if !run.from.is_empty() { return shelf.these(&run.from).into_iter().take(MOST_FROM).collect() }
    let near = shelf.near(&run.keyword, STARTS);
    if !near.is_empty() { return near }
    shelf.some(TITLES).into_iter().map(|paper| Paper { abstract_text: String::new(), ..paper }).collect()
}

/// Look for one idea: run its searches, hand the hits' abstracts to the model, and read the full text of one.
pub fn work(job: &Job, outside: &Outside, report: &dyn Fn(Progress)) -> Outcome {
    let spent = Cell::new(Spent::default());
    let ask = |prompt: &str| -> Result<String, String> {
        let answer = (outside.ask)(SYSTEM, prompt);
        let mut now = spent.get();
        now.add(Spent { requests: 1, sent: SYSTEM.chars().count() + prompt.chars().count(), received: answer.as_ref().map_or(0, |answer| answer.chars().count()) });
        spent.set(now);
        answer
    };
    // An idea the person wrote has no queries yet.
    let composed = if job.queries.is_empty() { twice(|| ask(&queries_prompt(job)), |reply| object(reply).map(|reply| queries_of(&reply, &job.plan.sources)).and_then(|queries| if queries.is_empty() { Err("模型没有给出可以运行的检索式。".into()) } else { Ok(queries) })) } else { Ok(vec![]) };
    let composed = match composed {
        Ok(queries) => queries,
        Err(error) => return Outcome { queries: vec![], searched: vec![], hits: vec![], judged: Err(error), reading: None, spent: spent.get() },
    };
    let (mut searched, mut lists): (Vec<Searched>, Vec<Vec<Paper>>) = (vec![], vec![]);
    for query in job.queries.iter().chain(&composed) {
        report(Progress::Searching(query.clone()));
        let found = sources::search_ranked(&query.source, &query.query, PER_QUERY, outside.fetch);
        let ran = Searched { source: query.source.clone(), query: query.query.clone(), total: found.as_ref().ok().and_then(|found| found.total), got: found.as_ref().map_or(0, |found| found.papers.len()), error: found.as_ref().err().cloned().unwrap_or_default() };
        report(Progress::Searched(ran.clone()));
        searched.push(ran);
        lists.push(found.map(|found| found.papers).unwrap_or_default());
    }
    // Searches that all failed are a failure whatever the person's own papers say: nothing was seen of what others did.
    let failed = !searched.is_empty() && searched.iter().all(|ran| !ran.error.is_empty());
    // The person's own papers first, then the first of each query before the second of any; a record without an abstract says nothing to read.
    let mut hits: Vec<Paper> = vec![];
    if !failed {
        for query in job.queries.iter().chain(&composed) {
            let Some((total, found)) = (outside.shelf)(&query.query, OF_SHELF) else { break };
            searched.push(Searched { source: SHELF.into(), query: query.query.clone(), total: Some(total as u64), got: found.len(), error: String::new() });
            for paper in found {
                if hits.len() < OF_SHELF && !hits.iter().any(|held| same(held, &paper)) { hits.push(paper) }
            }
        }
    }
    let most = hits.len() + MOST_HITS;
    for rank in 0..PER_QUERY {
        for paper in lists.iter().filter_map(|list| list.get(rank)) {
            if !paper.abstract_text.trim().is_empty() && hits.len() < most && !hits.iter().any(|held| same(held, paper)) { hits.push(paper.clone()) }
        }
    }
    if hits.is_empty() {
        let why = if failed { format!("检索没有成功：{}", searched[0].error) } else { NOTHING_READ.to_string() };
        return Outcome { queries: composed, searched, hits, judged: Err(why), reading: None, spent: spent.get() };
    }
    report(Progress::Judging(hits.len()));
    let judged = twice(|| ask(&judge_prompt(job, &hits)), |reply| read_judged(reply, &hits, job));
    let mut reading = None;
    if job.plan.fulltext && let Ok(judged) = &judged {
        // While a new idea is wanted, the paper that says something is open first; otherwise the one nearest to having done it.
        let order = if job.expand { [Role::Gap, Role::Against, Role::Partial, Role::Done, Role::Ground] } else { [Role::Done, Role::Partial, Role::Against, Role::Gap, Role::Ground] };
        let mut picked: Vec<&Tie> = judged.ties.iter().collect();
        // A paper whose full text an earlier round read comes after those not read yet.
        picked.sort_by_key(|tie| (job.read.iter().any(|read| same(read, &hits[tie.hit])), order.iter().position(|role| *role == tie.role)));
        for tie in picked.iter().take(TEXTS_TRIED) {
            let paper = &hits[tie.hit];
            report(Progress::Opening(paper.title.clone()));
            let Some(pages) = (outside.pages)(paper) else { continue };
            report(Progress::Reading(paper.title.clone()));
            let prompt = if job.expand { read_prompt(job, paper, &pages) } else { check_prompt(job, paper, &pages) };
            match twice(|| ask(&prompt), |reply| read_reading(reply, tie.hit, paper, &pages, job)) {
                // The model was not reached for the text that has the last word: the idea did not come, and is not
                // written down as judged by the abstracts alone.
                Err(error) if sources::not_now(&error) => return Outcome { queries: composed, searched, hits, judged: Err(error), reading: None, spent: spent.get() },
                read => reading = read.ok(),
            }
            break;
        }
    }
    Outcome { queries: composed, searched, hits, judged, reading, spent: spent.get() }
}

/// The pages of a paper's open full text, when one is found and can be read: what `Outside::pages` is for a
/// paper no library holds.
pub fn open_pages(paper: &Paper, fetch: Fetch, download: sources::Download) -> Option<Vec<String>> {
    let (candidates, _) = crate::openaccess::candidates(paper, fetch);
    candidates.iter().take(TEXTS_TRIED).find_map(|candidate| download(&candidate.url).ok().filter(|bytes| crate::openaccess::is_pdf(bytes)).and_then(|bytes| crate::pdftext::pages(bytes).ok()).filter(|pages| pages.iter().map(String::len).sum::<usize>() > 8000))
}

pub(crate) fn queries_note(kinds: &[String]) -> String {
    let syntax = kinds.iter().map(|kind| format!("- {kind}：{}", sources::syntax(kind))).collect::<Vec<_>>().join("\n");
    format!("每个思路配 2 条检索式（queries），用英文的专业术语：第一条查「有没有人已经做过这件事」，第二条查「相邻的工作：能用的方法、材料或数据」。检索式宁宽勿窄：2 到 3 个概念用 AND 连接，每个概念的同义词和缩写用 OR 放在括号里；不要加年份，不要限定字段，否则很容易一篇都查不到。可用的数据库和语法：\n{syntax}")
}

/// The question that asks for the queries of an idea that has none.
pub fn queries_prompt(job: &Job) -> String {
    format!("研究方向：{}\n\n思路「{}」：{}\n{}\n为这个思路写检索式，好去查有没有人做过。\n\n{}\n\n输出：\n{{\"queries\": [{{\"source\": \"数据库的键\", \"query\": \"检索式\"}}]}}", job.keyword, job.title, job.statement, job.lineage, queries_note(&job.plan.sources))
}

const REACH: &str = "reach 照实写：near 是仍在上面的研究方向之内，far 是借这篇文献跳到了相邻的或别的方向。跳得远是允许的，远的联想常常是新发现的来源，但不要为了远而远。";

fn others_note(job: &Job) -> String {
    job.others.iter().map(|title| format!("- {title}")).collect::<Vec<_>>().join("\n")
}

/// The question about an idea's hits: which bear on it, what became of it, and (when wanted) the idea one opens.
pub fn judge_prompt(job: &Job, hits: &[Paper]) -> String {
    let language = ai::language_name(&job.plan.language);
    let mut prompt = format!("研究方向：{}\n\n思路「{}」：{}\n{}\n为了看这个思路有没有人做过、做到了哪一步，检索到下面 {} 篇文献（只有题目和摘要）：\n\n", job.keyword, job.title, job.statement, if job.lineage.is_empty() { String::new() } else { format!("{}\n", job.lineage) }, hits.len());
    for (n, paper) in hits.iter().enumerate() {
        prompt.push_str(&format!("[{}] {}（{}，{}，{}）\n{}\n\n", n + 1, paper.title, first_author(paper), paper.year.map_or("年份不详".into(), |year| year.to_string()), paper.journal, paper.abstract_text.chars().take(ABSTRACT).collect::<String>()));
    }
    prompt.push_str(&format!(
        "做这几件事（note 和 verdict 用{language}写，quote 保持原文的语言）：\n1. papers：从这些文献里挑出与这个思路真正有关的，最多 {} 篇，无关的不列。每篇的 role 取其一：done（已经做了这个思路的核心）、partial（做了一部分，或者在别的材料、体系里做了）、ground（提供了让这个思路可行的方法、材料或数据）、against（结果与这个思路的前提相反）、gap（文中指出了一个没有解决的问题）。quote 是支持这个判断的一句原文，必须逐字摘自那一篇的摘要，不翻译、不改写、不把几处拼在一起；note 用一句话说它对这个思路意味着什么。\n\
2. status 和 verdict：status 取 done（核心已有人做，不值得再做）、refuted（前提被文献否定）或 alive（仍然值得做）；verdict 用两三句话说读完这些文献之后这个思路还剩下什么、该怎么改，提到某一篇文献时写它的编号，如 [3]。只凭摘要下不了的结论，照实说。\n",
        job.plan.papers
    ));
    if job.expand {
        prompt.push_str(&format!(
            "3. children：这些文献有没有让你想到原先没有的新思路？有就给出 1 个，你认为最有意思的那个：它必须由某一篇文献里的一句话引出（from 是文献编号，quote 是那句原文，逐字），比原来的思路更具体或者转了方向，不是把原来的思路换个说法，也不与下面已有的思路重复。title 和 statement 用{language}写。{REACH}没有就给空数组，不要勉强。\n\n已有的思路：\n{}\n\n{}\n\n输出：\n{{\"papers\": [{{\"n\": 1, \"role\": \"…\", \"quote\": \"…\", \"note\": \"…\"}}], \"status\": \"…\", \"verdict\": \"…\", \"children\": [{{\"title\": \"…\", \"statement\": \"…\", \"from\": 1, \"quote\": \"…\", \"reach\": \"near\", \"queries\": [{{\"source\": \"…\", \"query\": \"…\"}}]}}]}}",
            others_note(job), queries_note(&job.plan.sources)
        ));
    } else {
        prompt.push_str("\n输出：\n{\"papers\": [{\"n\": 1, \"role\": \"…\", \"quote\": \"…\", \"note\": \"…\"}], \"status\": \"…\", \"verdict\": \"…\"}");
    }
    prompt
}

/// The question over a full text, while a new idea is wanted: what its authors left open, and the idea that opens.
pub fn read_prompt(job: &Job, paper: &Paper, pages: &[String]) -> String {
    let language = ai::language_name(&job.plan.language);
    format!(
        "研究方向：{}\n\n思路「{}」：{}\n\n下面是与它有关的一篇文献的全文（按页，参考文献表已去掉，太长时中间略去）：《{}》\n\n{}\n\n读完它，做两件事（note、title 和 statement 用{language}写，quote 保持原文的语言）：\n1. open：作者自己说的局限、没有解决的问题、下一步的打算，最多 4 条，只要与这个思路有关的。quote 逐字摘自全文的一句话（不翻译、不改写、不拼接，不要跨页），page 是它所在的页码，note 用一句话说它对这个思路意味着什么。\n\
2. children：读了全文之后，有没有只看摘要想不到的新思路？有就给出 1 个，你认为最有意思的那个：由全文里的一句话引出（quote 逐字，page 是页码），比原来的思路更具体或者转了方向，不与下面已有的思路重复。{REACH}没有就给空数组。\n\n已有的思路：\n{}\n\n{}\n\n输出：\n{{\"open\": [{{\"quote\": \"…\", \"page\": 3, \"note\": \"…\"}}], \"children\": [{{\"title\": \"…\", \"statement\": \"…\", \"quote\": \"…\", \"page\": 3, \"reach\": \"near\", \"queries\": [{{\"source\": \"…\", \"query\": \"…\"}}]}}]}}",
        job.keyword, job.title, job.statement, paper.title, text_of(pages), others_note(job), queries_note(&job.plan.sources)
    )
}

/// The question over the full text of the paper nearest an idea: did it do the idea already?
pub fn check_prompt(job: &Job, paper: &Paper, pages: &[String]) -> String {
    let language = ai::language_name(&job.plan.language);
    format!(
        "研究方向：{}\n\n思路「{}」：{}\n\n只看摘要时，下面这篇文献是与它最接近的。这是它的全文（按页，参考文献表已去掉，太长时中间略去）：《{}》\n\n{}\n\n读完它，回答这篇文献是不是已经做了这个思路（note 和 verdict 用{language}写，quote 保持原文的语言）：\n1. evidence：最多 3 条，说明它做了什么、没做什么。quote 逐字摘自全文的一句话（不翻译、不改写、不拼接，不要跨页），page 是它所在的页码，note 用一句话说明。\n\
2. status 和 verdict：status 取 done（核心已经做了，不值得再做）、refuted（前提被它否定）或 alive（仍然值得做）；verdict 用两三句话说读了全文之后这个思路还剩下什么。\n\n输出：\n{{\"evidence\": [{{\"quote\": \"…\", \"page\": 3, \"note\": \"…\"}}], \"status\": \"…\", \"verdict\": \"…\"}}",
        job.keyword, job.title, job.statement, paper.title, text_of(pages)
    )
}

/// Read the answer to `judge_prompt`. A paper outside the list or with a role nobody named is left out, and a
/// quotation is marked as found only when it stands in that paper's abstract or title.
pub fn read_judged(reply: &str, hits: &[Paper], job: &Job) -> Result<Judged, String> {
    let reply = object(reply)?;
    let nth = |item: &Value, name: &str| item[name].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|hit| *hit < hits.len());
    let mut ties: Vec<Tie> = vec![];
    for item in reply["papers"].as_array().into_iter().flatten() {
        let (Some(hit), Some((role, ..))) = (nth(item, "n"), ROLES.iter().find(|(_, key, _)| *key == text(item, "role").to_lowercase())) else { continue };
        if ties.len() >= job.plan.papers || ties.iter().any(|tie| tie.hit == hit) { continue }
        let quote = text(item, "quote");
        ties.push(Tie { hit, role: *role, found: ai::locate_quote(&quote, &hits[hit], None).is_some(), page: None, quote, note: text(item, "note") });
    }
    let child = reply["children"].as_array().into_iter().flatten().filter(|_| job.expand).find_map(|item| {
        let hit = nth(item, "from")?;
        sprout_of(item, hit, &hits[hit], None, job)
    });
    Ok(Judged { ties, status: status_of(&reply), verdict: text(&reply, "verdict"), child })
}

/// Read the answer to `read_prompt` or `check_prompt` (by whether the job wants a new idea).
pub fn read_reading(reply: &str, hit: usize, paper: &Paper, pages: &[String], job: &Job) -> Result<Reading, String> {
    let reply = object(reply)?;
    let (list, role) = if job.expand { ("open", Role::Open) } else { ("evidence", Role::Covers) };
    let ties = reply[list].as_array().into_iter().flatten().take(4).map(|item| {
        let quote = text(item, "quote");
        let page = ai::locate_quote(&quote, paper, Some(pages));
        Tie { hit, role, found: page.is_some(), page: page.flatten(), quote, note: text(item, "note") }
    });
    let ties: Vec<Tie> = ties.filter(|tie| !tie.quote.is_empty() || !tie.note.is_empty()).collect();
    let child = reply["children"].as_array().into_iter().flatten().filter(|_| job.expand).find_map(|item| sprout_of(item, hit, paper, Some(pages), job));
    Ok(Reading { hit, ties, verdict: (!job.expand).then(|| (status_of(&reply), text(&reply, "verdict"))), child })
}

pub(crate) fn status_of(reply: &Value) -> Status {
    match text(reply, "status").to_lowercase().as_str() {
        "done" => Status::Done,
        "refuted" => Status::Refuted,
        _ => Status::Alive,
    }
}

fn sprout_of(item: &Value, hit: usize, paper: &Paper, pages: Option<&[String]>, job: &Job) -> Option<Sprout> {
    let (title, statement, quote, queries) = (text(item, "title"), text(item, "statement"), text(item, "quote"), queries_of(item, &job.plan.sources));
    if title.is_empty() || statement.is_empty() || queries.is_empty() || job.others.iter().any(|other| title_key(other) == title_key(&title)) { return None }
    let page = ai::locate_quote(&quote, paper, pages);
    Some(Sprout { hit, title, statement, found: page.is_some(), page: page.flatten(), quote, far: text(item, "reach").to_lowercase() == "far", queries })
}

fn queries_of(item: &Value, kinds: &[String]) -> Vec<Query> {
    item["queries"].as_array().into_iter().flatten().map(|query| Query { source: text(query, "source").to_lowercase(), query: text(query, "query") }).filter(|query| kinds.contains(&query.source) && !query.query.is_empty()).take(2).collect()
}

/// The JSON object in a model's answer, whatever stands around it.
pub(crate) fn object(reply: &str) -> Result<Value, String> {
    reply.find('{').zip(reply.rfind('}')).filter(|(start, end)| start < end).and_then(|(start, end)| serde_json::from_str::<Value>(&reply[start..=end]).ok()).filter(Value::is_object).ok_or_else(|| "模型的回答不是要求的格式。".to_string())
}

pub(crate) fn text(item: &Value, name: &str) -> String {
    item[name].as_str().unwrap_or("").trim().to_string()
}

/// Ask and read; an answer that cannot be read is asked for once more.
pub(crate) fn twice<T>(ask: impl Fn() -> Result<String, String>, read: impl Fn(&str) -> Result<T, String>) -> Result<T, String> {
    ask().and_then(|reply| read(&reply)).or_else(|_| ask().and_then(|reply| read(&reply)))
}

pub(crate) fn same(a: &Paper, b: &Paper) -> bool {
    if !a.doi.is_empty() && !b.doi.is_empty() { return a.doi.eq_ignore_ascii_case(&b.doi) }
    if !a.pmid.is_empty() && !b.pmid.is_empty() { return a.pmid == b.pmid }
    title_key(&a.title) == title_key(&b.title)
}

/// A text with the record's `[P3]` written as that paper is called (`Exploration::labels`).
pub(crate) fn in_words(text: &str, labels: &[String]) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(open) = rest.find("[P") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        match after.find(']').and_then(|close| after[..close].parse::<usize>().ok().and_then(|n| labels.get(n.wrapping_sub(1))).map(|label| (close, label))) {
            Some((close, label)) => {
                out.push_str(&if label.starts_with('P') { format!("[{label}]") } else { label.clone() });
                rest = &after[close + 1..];
            }
            None => {
                out.push_str("[P");
                rest = after;
            }
        }
    }
    out + rest
}

/// A paper as a line of a record's list.
fn reference(label: &str, paper: &Paper) -> String {
    format!("{label} {} ({}) {}. {}. {}\n", first_author(paper), paper.year.map_or("n.d.".into(), |year| year.to_string()), paper.title, paper.journal, if paper.doi.is_empty() { format!("PMID {}", paper.pmid) } else { format!("doi:{}", paper.doi) })
}

/// A paper in a few words, for where a title has no room: its first author and year.
pub fn paper_name(paper: &Paper) -> String {
    format!("{} {}", first_author(paper), paper.year.map_or(String::new(), |year| year.to_string())).trim().to_string()
}

pub(crate) fn first_author(paper: &Paper) -> String {
    crate::model::author_names(&paper.authors).into_iter().next().map_or(String::new(), |(family, given)| if family.is_empty() { given } else { family })
}

/// The place in the record of a hit, which is given one when it has none.
fn place(papers: &mut Vec<Held>, hits: &[Paper], hit: usize) -> Option<usize> {
    let paper = hits.get(hit)?;
    Some(papers.iter().position(|held| same(&held.paper, paper)).unwrap_or_else(|| {
        // A database may write a title with markup in it (`<i>ZmEXPB7</i>`), which is for a page and not for here.
        papers.push(Held { paper: Paper { title: crate::model::strip_markup(&paper.title), ..paper.clone() }, ..Default::default() });
        papers.len() - 1
    }))
}

/// A model's `[3]`, the third paper it was shown, as that paper's label in the record.
fn relabel(words: &str, papers: &mut Vec<Held>, hits: &[Paper]) -> String {
    let (mut out, mut rest) = (String::new(), words);
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find(']').and_then(|close| after[..close].trim().parse::<usize>().ok().and_then(|n| place(papers, hits, n.wrapping_sub(1))).map(|at| (close, at))) {
            Some((close, at)) => {
                out.push_str(&format!("[P{}]", at + 1));
                rest = &after[close + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out + rest
}

/// A full text as it is handed over: page by page, without its reference list, the middle left out when it is too long.
pub(crate) fn text_of(pages: &[String]) -> String {
    let end = pages.iter().rposition(|page| page.lines().any(|line| matches!(line.trim().to_lowercase().as_str(), "references" | "reference" | "literature cited" | "参考文献"))).filter(|at| *at > pages.len() / 2).map_or(pages.len(), |at| at + 1);
    let marked: Vec<String> = pages[..end].iter().enumerate().map(|(n, page)| format!("[p.{}]\n{}\n", n + 1, page.trim())).collect();
    let size = |page: &String| page.chars().count();
    if marked.iter().map(size).sum::<usize>() <= TEXT { return marked.concat() }
    let (mut head, mut room) = (0, TEXT / 3);
    while head < marked.len() && size(&marked[head]) <= room {
        room -= size(&marked[head]);
        head += 1;
    }
    let (mut tail, mut room) = (marked.len(), TEXT - TEXT / 3);
    while tail > head && size(&marked[tail - 1]) <= room {
        room -= size(&marked[tail - 1]);
        tail -= 1;
    }
    format!("{}\n（中间 {} 页略去）\n\n{}", marked[..head].concat(), tail - head, marked[tail..].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What Europe PMC answers a search with: one record to read and one without an abstract.
    const EPMC: &str = r#"{"hitCount":31,"resultList":{"result":[{"title":"Walls of root cells.","pubYear":"2025","doi":"10.1000/walls","authorString":"Li N, Wang B.","abstractText":"Cell walls remain unexplored in this system."},{"title":"No abstract.","pubYear":"2024","doi":"10.1000/none"}]}}"#;

    fn paper(n: usize, sentence: &str) -> Paper {
        Paper { title: format!("Paper {n}"), doi: format!("10.1000/p{n}"), authors: "Li, Na; Wang, Bo".into(), year: Some(2025), journal: "Plant Cell".into(), abstract_text: format!("We studied roots. {sentence}"), ..Default::default() }
    }

    fn seeded(expand: usize) -> Exploration {
        let mut run = Exploration::new(" root cells ", Plan { seeds: 2, expand, ..Default::default() });
        let seeds = r#"好的：{"ideas": [{"title": "甲", "statement": "做甲。", "queries": [{"source": "europepmc", "query": "a AND b"}, {"source": "scholar", "query": "x"}]}, {"title": "乙", "statement": "做乙。", "queries": [{"source": "EuropePMC", "query": "c"}]}, {"title": "丙", "statement": "", "queries": []}, {"title": "丁", "statement": "做丁。", "queries": [{"source": "europepmc", "query": "d"}]}]}"#;
        assert_eq!(run.take_seeds(seeds).unwrap(), vec![1, 2]);
        run
    }

    /// What looking for an idea brings when one paper is tied to it and (when asked) opens a new idea.
    fn outcome(n: usize, child: Option<(&str, bool)>) -> Outcome {
        let hits = vec![paper(n, "Cell walls remain unexplored in this system."), paper(n + 100, "Nothing else.")];
        let ties = vec![Tie { hit: 0, role: Role::Gap, quote: "Cell walls remain unexplored".into(), found: true, page: None, note: "见 [1]，不是 [9]。".into() }];
        let child = child.map(|(title, found)| Sprout { hit: 0, title: title.into(), statement: "做它。".into(), quote: "Cell walls remain unexplored".into(), found, page: None, far: false, queries: vec![Query { source: "europepmc".into(), query: "walls".into() }] });
        Outcome { queries: vec![], searched: vec![], hits, judged: Ok(Judged { ties, status: Status::Alive, verdict: "[1] 做了一部分，[2] 无关。".into(), child }), reading: None, spent: Spent { requests: 1, sent: 10, received: 5 } }
    }

    #[test]
    fn seeds_are_taken_with_the_queries_that_can_be_run() {
        let run = seeded(8);
        assert_eq!((run.keyword.as_str(), run.ideas.len(), run.ideas[0].queries.len(), run.ideas[1].queries[0].source.as_str()), ("root cells", 2, 1, "europepmc"));
        assert!(run.seed_prompt().contains("提出 2 个研究思路") && run.seed_prompt().contains("europepmc：") && run.seed_prompt().contains("用中文写"));
        assert!(Exploration::new("x", Plan::default()).take_seeds("不知道").is_err());
        assert!(Exploration::new("x", Plan::default()).take_seeds(r#"{"ideas": []}"#).is_err());
    }

    #[test]
    fn the_queue_goes_by_generation_and_the_plan_says_how_many_are_asked_for_more() {
        let mut run = seeded(3);
        let (first, second) = (run.next_job().unwrap(), run.next_job().unwrap());
        assert_eq!((first.idea, first.expand, second.idea, second.expand, run.next_job(), run.done()), (1, true, 2, true, None, false));
        // Each opens two; the one whose sentence was not found waits behind those of its generation.
        assert_eq!(run.finish(1, outcome(1, Some(("甲一", false)))), vec![3]);
        let mut both = outcome(2, Some(("乙一", true)));
        both.reading = Some(Reading { hit: 1, ties: vec![], verdict: None, child: Some(Sprout { hit: 1, title: "乙二".into(), statement: "做它。".into(), quote: "Nothing else.".into(), found: true, page: Some(4), far: true, queries: vec![Query { source: "europepmc".into(), query: "q".into() }] }) });
        assert_eq!(run.finish(2, both), vec![4, 5]);
        assert_eq!((run.queue(), run.left(), run.depth(5)), (vec![4, 5, 3], 1, 1));
        assert_eq!((run.ideas[4].basis, run.ideas[4].far, run.ideas[4].spark_page, run.ideas[4].paper, run.papers[3].fulltext), (Basis::Fulltext, true, Some(4), Some(3), true));
        // One more is asked for a new idea; the rest are only looked for.
        let jobs: Vec<Job> = std::iter::from_fn(|| run.next_job()).collect();
        assert_eq!(jobs.iter().map(|job| (job.idea, job.expand)).collect::<Vec<_>>(), vec![(4, true), (5, false), (3, false)]);
        assert!(jobs[0].lineage.contains("思路「乙」") && jobs[0].lineage.contains("《Paper 2》") && jobs[0].others.len() == 5);
        for job in jobs { run.finish(job.idea, outcome(job.idea + 10, None)); }
        assert!(run.done() && run.ideas.iter().all(|idea| idea.state == State::Checked));
        assert_eq!(run.spent, Spent { requests: 5, sent: 50, received: 25 });
    }

    #[test]
    fn what_comes_back_is_put_into_the_record_under_its_own_labels() {
        let mut run = seeded(8);
        run.next_job();
        run.finish(1, outcome(1, None));
        let idea = &run.ideas[0];
        // The second hit was named in the verdict and so has a place; a number outside the list stays as written.
        assert_eq!((idea.verdict.as_str(), idea.links[0].note.as_str(), run.papers.len()), ("[P1] 做了一部分，[P2] 无关。", "见 [P1]，不是 [9]。", 2));
        // The same paper found for another idea keeps its place.
        run.next_job();
        run.finish(2, outcome(1, None));
        assert_eq!((run.papers.len(), run.ideas[1].links[0].paper), (2, 0));
        let record = run.record();
        assert!(record.contains("I1 甲（起点，查文献之前提出）") && record.contains("P1 指出了空白（依据摘要）") && record.contains("P1 Li (2025) Paper 1. Plant Cell. doi:10.1000/p1"), "{record}");
        assert!(run.summary_prompt().starts_with("方向：root cells") && run.summary_prompt().contains("用中文写汇总"));
        // Nothing to read is said, and is not an idea nobody did.
        let mut empty = seeded(8);
        empty.next_job();
        empty.finish(1, Outcome { queries: vec![], searched: vec![], hits: vec![], judged: Err(NOTHING_READ.into()), reading: None, spent: Spent::default() });
        assert_eq!((empty.ideas[0].state, empty.ideas[0].verdict.as_str()), (State::Unread, NOTHING_READ));
        assert!(empty.record().contains("状态：没有读到文献。"));
    }

    #[test]
    fn a_branch_is_cut_and_an_idea_is_put_first() {
        let mut run = seeded(2);
        for id in [1, 2] {
            run.next_job();
            run.finish(id, outcome(id, Some((if id == 1 { "甲一" } else { "乙一" }, true))));
        }
        assert_eq!((run.queue(), run.left()), (vec![3, 4], 0));
        // A star goes first and is asked for a new idea although the plan has none left.
        run.star(4, true);
        let job = run.next_job().unwrap();
        assert_eq!((job.idea, job.expand), (4, true));
        assert_eq!(run.finish(4, outcome(4, Some(("乙一一", true)))), vec![5]);
        // Cutting an idea cuts what came from it; taking it up again brings both back.
        run.cut(2, true);
        assert_eq!((run.is_cut(5), run.is_cut(3), run.queue()), (true, false, vec![3]));
        assert!(run.record().contains("I5 乙一一（由 I4 读 P5 的摘要引出") && run.record().matches("用户剪掉了这一支").count() == 3);
        run.cut(2, false);
        assert_eq!(run.queue(), vec![3, 5]);
        // An idea that was only looked for is looked for again when it is starred, this time for a new idea.
        let job = run.next_job().unwrap();
        assert_eq!((job.idea, job.expand), (3, false));
        run.finish(3, outcome(3, None));
        run.star(3, true);
        assert_eq!((run.queue(), run.next_job().map(|job| (job.idea, job.expand))), (vec![3, 5], Some((3, true))));
        // Closed while it worked: what was being looked for waits again, and was not asked.
        let back = run.clone().resumed();
        assert_eq!((back.ideas[2].state, back.ideas[2].asked, back.queue()), (State::Waiting, false, vec![3, 5]));
    }

    #[test]
    fn the_person_writes_an_idea_of_their_own_and_takes_one_to_a_conversation() {
        let mut run = seeded(0);
        assert_eq!((run.add_own(Some(9), "x", "y"), run.add_own(None, " ", ""), run.add_own(Some(2), "", "在水稻里做乙")), (None, None, Some(3)));
        // It goes first and is asked for a new idea although the plan gives none; its queries are composed when it is looked for.
        let job = run.next_job().unwrap();
        assert_eq!((job.idea, job.expand, job.queries.len(), job.title.as_str()), (3, true, 0, "在水稻里做乙"));
        assert!(job.lineage.contains("用户在思路「乙」之下自己写的"));
        let ask = |_: &str, prompt: &str| -> Result<String, String> {
            Ok(if prompt.contains("为这个思路写检索式") { r#"{"queries": [{"source": "europepmc", "query": "rice AND b"}]}"#.into() } else { r#"{"papers": [{"n": 1, "role": "partial", "quote": "Cell walls remain unexplored", "note": "部分"}], "status": "alive", "verdict": "可做。", "children": []}"#.into() })
        };
        let fetch = |url: &str| -> Result<String, String> {
            assert!(url.ends_with("query=rice%20AND%20b"), "{url}");
            Ok(EPMC.into())
        };
        let done = work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &|_| None, shelf: &|_, _| None }, &|_| {});
        assert_eq!((done.queries.len(), done.spent.requests), (1, 2));
        run.finish(3, done);
        assert_eq!((run.ideas[2].queries[0].query.as_str(), run.ideas[2].state), ("rice AND b", State::Checked));
        let about = run.about(3);
        assert!(about.starts_with("探索「root cells」里的思路 I3：在水稻里做乙") && about.contains("来历：用户在 I2「乙」之下自己写的。") && about.contains("- P1 做了一部分（依据摘要）：部分") && about.contains("P1 Li (2025) Walls of root cells"), "{about}");
        assert!(run.record().contains("I3 在水稻里做乙（用户标了星）（用户在 I2 之下自己写的）"), "{}", run.record());
        assert_eq!(run.about(9), "");
        // Without an answer that names a query there is nothing to look for, and that is what the idea says.
        run.add_own(None, "另一个", "");
        let job = run.next_job().unwrap();
        let mute = |_: &str, _: &str| -> Result<String, String> { Ok(r#"{"queries": []}"#.into()) };
        let none = work(&job, &Outside { fetch: &fetch, ask: &mute, pages: &|_| None, shelf: &|_, _| None }, &|_| {});
        run.finish(4, none);
        assert_eq!((run.ideas[3].state, run.ideas[3].verdict.as_str()), (State::Unread, "模型没有给出可以运行的检索式。"));
    }

    #[test]
    fn one_more_idea_is_asked_for_and_an_idea_goes_another_round() {
        let mut run = seeded(2);
        for id in [1, 2] {
            run.next_job();
            let mut came = outcome(id, Some((if id == 1 { "甲一" } else { "乙一" }, true)));
            // The second hit's full text was read for it.
            came.reading = Some(Reading { hit: 1, ties: vec![Tie { hit: 1, role: Role::Open, quote: "Nothing else.".into(), found: true, page: Some(2), note: "没做别的".into() }], verdict: None, child: None });
            run.finish(id, came);
        }
        run.cut(2, true);
        assert_eq!((run.queue(), run.left()), (vec![3], 0));
        // One more is asked for with what there is, and what the person put down said so.
        let prompt = run.another_prompt();
        assert!(prompt.starts_with("方向：root cells") && prompt.contains("- 甲\n- 乙（用户放下了）\n- 甲一\n- 乙一（用户放下了）\n") && prompt.contains("再提出 1 个研究思路") && prompt.contains("europepmc："), "{prompt}");
        assert!(Exploration::new("x", Plan::default()).another_prompt().contains("（还没有）"));
        // The first that is new and can be looked for is taken; it goes first and is asked for a new idea past the plan.
        let reply = r#"{"ideas": [{"title": " 甲", "statement": "又是甲。", "queries": [{"source": "europepmc", "query": "a"}]}, {"title": "空", "statement": "没有检索式。", "queries": []}, {"title": "己", "statement": "做己。", "queries": [{"source": "europepmc", "query": "e"}]}]}"#;
        assert_eq!((run.take_another(reply), run.take_another(reply).is_err(), run.take_another("嗯").is_err()), (Ok(5), true, true));
        assert_eq!((run.ideas[4].parent, run.ideas[4].basis, run.ideas[4].wanted, run.queue()), (None, Basis::Seed, true, vec![5, 3]));
        assert_eq!(run.next_job().map(|job| (job.idea, job.expand)), Some((5, true)));
        run.finish(5, outcome(5, None));
        assert!(!run.ideas[4].wanted);

        // Another round from an idea that was asked before: not one that waits, nor one that is none.
        assert_eq!((run.again(3), run.again(9), run.again(1)), (false, false, true));
        assert_eq!((run.queue(), run.ideas[0].state, run.ideas[0].known()), (vec![1, 3], State::Waiting, State::Checked));
        // While it waits, the record tells what the last round read.
        assert!(run.record().contains("状态：仍然值得做。[P1] 做了一部分，[P2] 无关。") && run.about(1).contains("读过文献之后"), "{}", run.record());
        let job = run.next_job().unwrap();
        assert_eq!((job.idea, job.expand, job.read.iter().map(|paper| paper.title.as_str()).collect::<Vec<_>>()), (1, true, vec!["Paper 101"]));
        // A round that did not come takes nothing from the idea, and it is still wanted when it is tried again.
        run.finish(1, Outcome { queries: vec![], searched: vec![], hits: vec![], judged: Err("模型的回答不是要求的格式。".into()), reading: None, spent: Spent::default() });
        assert_eq!((run.ideas[0].state, run.ideas[0].links.len(), run.ideas[0].wanted, run.failed()), (State::Unread, 2, true, vec![1]));
        assert!(run.retry());
        assert_eq!(run.next_job().map(|job| (job.idea, job.expand)), Some((1, true)));
        // This round read the first hit's text: what the earlier one said of the second stays, and the idea it opens is new.
        let mut came = outcome(1, Some(("甲二", true)));
        came.reading = Some(Reading { hit: 0, ties: vec![Tie { hit: 0, role: Role::Open, quote: "Cell walls remain unexplored".into(), found: true, page: Some(1), note: "没看细胞壁".into() }], verdict: None, child: None });
        assert_eq!(run.finish(1, came), vec![6]);
        let idea = &run.ideas[0];
        assert_eq!((idea.state, idea.wanted, idea.links.iter().map(|link| (link.paper, link.role)).collect::<Vec<_>>()), (State::Checked, false, vec![(0, Role::Gap), (0, Role::Open), (1, Role::Open)]));
        assert_eq!((run.ideas[5].parent, run.left()), (Some(1), 0));
    }

    #[test]
    fn the_record_is_drawn_as_a_tree_and_told_to_a_conversation_by_names() {
        let mut run = seeded(2);
        for id in [1, 2] {
            run.next_job();
            run.finish(id, outcome(id, Some((if id == 1 { "甲一" } else { "乙一" }, true))));
        }
        run.add_own(Some(1), "甲二", "");
        run.add_own(None, "戊", "");
        // Seeds and what the person wrote beside them are the first column; an idea stands in the middle of what it opened.
        assert_eq!(run.layout().iter().map(|at| (at.id, at.depth, at.row)).collect::<Vec<_>>(), vec![(1, 0, 0.5), (2, 0, 2.), (3, 1, 0.), (4, 1, 2.), (5, 1, 1.), (6, 0, 3.)]);
        assert_eq!(Exploration::default().layout(), vec![]);
        // An idea moved by hand takes what came from it along; a number that is none moves nothing; tidying puts all back.
        run.move_to(1, (30., -8.));
        run.move_to(3, (5., 5.));
        run.move_to(2, (f32::NAN, 0.));
        assert_eq!((run.moved(1), run.moved(3), run.moved(5), run.moved(2), run.moved(9)), ((30., -8.), (35., -3.), (30., -8.), (0., 0.), (0., 0.)));
        let kept: Exploration = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        assert_eq!(kept.moved(3), (35., -3.));
        assert!(run.tidy() && !run.tidy() && run.moved(3) == (0., 0.));
        // Told to a conversation, a paper is called by its author and year, the two of one year apart; the record's own labels stay P1, P2.
        let (own, told) = (run.record(), run.record_named());
        assert!(own.contains("状态：仍然值得做。[P1] 做了一部分，[P2] 无关。") && own.contains("P1 Li (2025) Paper 1."), "{own}");
        assert!(told.contains("状态：仍然值得做。〔Li 2025a〕 做了一部分，〔Li 2025b〕 无关。") && told.contains("由 I1 读 〔Li 2025a〕 的摘要引出") && told.contains("〔Li 2025c〕 Li (2025) Paper 2.") && !told.contains("P1"), "{told}");
        let about = run.about_named(3);
        assert!(about.contains("读 〔Li 2025a〕《Paper 1》的摘要想到") && about.contains("〔Li 2025a〕 Li (2025) Paper 1. Plant Cell. doi:10.1000/p1"), "{about}");
        // The plan used up, more is asked of it: those only looked for go back into the queue, the starred first.
        while let Some(job) = run.next_job() { run.finish(job.idea, outcome(job.idea + 20, None)); }
        assert!(run.done() && run.left() == 0);
        run.ideas[3].starred = true;
        assert_eq!((run.extend(1), run.queue(), run.left()), (1, vec![4], 1));
        assert_eq!(run.next_job().map(|job| (job.idea, job.expand)), Some((4, true)));
    }

    #[test]
    fn answers_are_read_with_their_quotations_checked() {
        let run = seeded(8);
        let mut job = run.clone().next_job().unwrap();
        let hits = vec![paper(1, "Cell walls remain unexplored in this system."), paper(2, "Roots bend.")];
        let reply = r#"```json
{"papers": [{"n": 1, "role": "gap", "quote": "Cell walls remain  unexplored in this system.", "note": "空白"}, {"n": 2, "role": "PARTIAL", "quote": "Roots twist.", "note": "部分"}, {"n": 2, "role": "done", "quote": "again", "note": "重复"}, {"n": 7, "role": "done", "quote": "", "note": ""}, {"n": 1, "role": "nice", "quote": "", "note": ""}],
 "status": "Refuted", "verdict": "见 [1]。",
 "children": [{"title": "乙", "statement": "重复了已有的。", "from": 1, "quote": "We studied roots.", "queries": [{"source": "europepmc", "query": "q"}]}, {"title": "细胞壁", "statement": "看细胞壁。", "from": 1, "quote": "Cell walls remain unexplored", "reach": "far", "queries": [{"source": "europepmc", "query": "walls"}]}]}
```"#;
        let judged = read_judged(reply, &hits, &job).unwrap();
        assert_eq!(judged.ties.iter().map(|tie| (tie.hit, tie.role, tie.found)).collect::<Vec<_>>(), vec![(0, Role::Gap, true), (1, Role::Partial, false)]);
        let child = judged.child.unwrap();
        assert_eq!((judged.status, child.title.as_str(), child.found, child.far), (Status::Refuted, "细胞壁", true, true));
        job.expand = false;
        assert_eq!(read_judged(reply, &hits, &job).unwrap().child, None);
        assert!(read_judged("我不确定", &hits, &job).is_err());
        assert!(judge_prompt(&job, &hits).contains("[2] Paper 2（Li，2025，Plant Cell）") && !judge_prompt(&job, &hits).contains("children"));

        let pages = vec!["Intro text.".to_string(), "We did not test rice. Limits apply.".to_string()];
        let read = read_reading(r#"{"evidence": [{"quote": "We did not test rice.", "page": 9, "note": "没做水稻"}, {"quote": "It was all done.", "page": 1, "note": "编的"}], "status": "done", "verdict": "已经做了。", "children": [{"title": "新", "statement": "s", "quote": "Intro text.", "queries": [{"source": "europepmc", "query": "q"}]}]}"#, 1, &hits[1], &pages, &job).unwrap();
        assert_eq!(read.ties.iter().map(|tie| (tie.role, tie.found, tie.page)).collect::<Vec<_>>(), vec![(Role::Covers, true, Some(2)), (Role::Covers, false, None)]);
        assert_eq!((read.verdict, read.child), (Some((Status::Done, "已经做了。".to_string())), None));
        job.expand = true;
        let read = read_reading(r#"{"open": [{"quote": "Limits apply.", "page": 2, "note": "有局限"}], "children": [{"title": "新", "statement": "s", "quote": "Intro text.", "page": 1, "queries": [{"source": "europepmc", "query": "q"}]}]}"#, 1, &hits[1], &pages, &job).unwrap();
        assert_eq!((read.ties[0].role, read.verdict, read.child.map(|child| (child.found, child.page))), (Role::Open, None, Some((true, Some(1)))));
        assert!(check_prompt(&job, &hits[1], &pages).contains("[p.2]\nWe did not test rice."));
    }

    #[test]
    fn a_long_text_keeps_its_ends_and_drops_its_references() {
        let pages: Vec<String> = (0..40).map(|n| if n == 38 { "Discussion ends.\nReferences\n1. Someone 2020.".into() } else { format!("page {n} {}", "x".repeat(3000)) }).collect();
        let text = text_of(&pages);
        assert!(text.chars().count() <= TEXT + 40 && text.starts_with("[p.1]\npage 0") && text.contains("页略去）") && text.contains("[p.39]\nDiscussion ends.") && !text.contains("[p.40]"), "{}", text.chars().count());
        assert_eq!(text_of(&["one".into(), "two".into()]), "[p.1]\none\n[p.2]\ntwo\n");
    }

    #[test]
    fn an_idea_is_looked_for_with_what_it_is_given() {
        let mut run = seeded(8);
        let job = run.next_job().unwrap();
        let asked = RefCell::new(vec![]);
        let fetch = |url: &str| -> Result<String, String> {
            asked.borrow_mut().push(url.to_string());
            Ok(EPMC.to_string())
        };
        let prompts = RefCell::new(vec![]);
        let ask = |system: &str, prompt: &str| -> Result<String, String> {
            assert_eq!(system, SYSTEM);
            prompts.borrow_mut().push(prompt.to_string());
            // The first answer cannot be read, and is asked for again.
            if prompts.borrow().len() == 1 { return Ok("让我想想".into()) }
            Ok(if prompt.contains("下面是与它有关的一篇文献的全文") {
                r#"{"open": [{"quote": "Rice was not tested.", "page": 1, "note": "没做水稻"}], "children": [{"title": "水稻的细胞壁", "statement": "在水稻里做。", "quote": "Rice was not tested.", "page": 2, "reach": "near", "queries": [{"source": "europepmc", "query": "rice AND wall"}]}]}"#.into()
            } else {
                r#"{"papers": [{"n": 1, "role": "gap", "quote": "Cell walls remain unexplored in this system.", "note": "空白"}], "status": "alive", "verdict": "还值得做，见 [1]。", "children": []}"#.into()
            })
        };
        let pages = |paper: &Paper| (paper.doi == "10.1000/walls").then(|| vec!["Methods.".to_string(), "Rice was not tested.".to_string()]);
        let seen = RefCell::new(vec![]);
        let done = work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|progress| seen.borrow_mut().push(progress));
        assert!(asked.borrow()[0].contains("resultType=core&pageSize=8&") && asked.borrow()[0].ends_with("query=a%20AND%20b"), "{}", asked.borrow()[0]);
        assert_eq!((done.hits.len(), done.searched[0].total, done.searched[0].got, done.spent.requests), (1, Some(31), 2, 3));
        assert!(matches!(seen.borrow().as_slice(), [Progress::Searching(_), Progress::Searched(_), Progress::Judging(1), Progress::Opening(_), Progress::Reading(_)]));
        assert_eq!(run.finish(1, done), vec![3]);
        let (idea, child) = (&run.ideas[0], &run.ideas[2]);
        assert_eq!((idea.state, idea.verdict.as_str(), idea.links.iter().map(|link| (link.role, link.found, link.page)).collect::<Vec<_>>()), (State::Checked, "还值得做，见 [P1]。", vec![(Role::Gap, true, None), (Role::Open, true, Some(2))]));
        assert_eq!((child.parent, child.basis, child.spark_found, child.spark_page, run.papers[0].fulltext), (Some(1), Basis::Fulltext, true, Some(2), true));
        // Another round: the one text there is was read before, and is read again for want of another.
        assert!(run.again(1));
        let again = run.next_job().unwrap();
        assert_eq!((again.expand, again.read.len()), (true, 1));
        prompts.borrow_mut().clear();
        prompts.borrow_mut().push(String::new());
        let done = work(&again, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|_| {});
        assert!(done.reading.is_some() && prompts.borrow().iter().any(|prompt| prompt.contains("- 水稻的细胞壁")));
        // The child it gave is there already, so nothing new opens; what was read stays as it was.
        assert!(run.finish(1, done).is_empty());
        assert_eq!(run.ideas[0].links.len(), 2);

        // Searches that fail are said to have failed; searches that find nothing say nothing was read.
        let offline = |_: &str| -> Result<String, String> { Err("网络请求失败".into()) };
        let job = run.next_job().unwrap();
        let failed = work(&job, &Outside { fetch: &offline, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|_| {});
        assert_eq!(failed.judged, Err("检索没有成功：网络请求失败".to_string()));
        let empty = |_: &str| -> Result<String, String> { Ok(r#"{"hitCount":0,"resultList":{"result":[]}}"#.into()) };
        let nothing = work(&job, &Outside { fetch: &empty, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|_| {});
        assert_eq!(nothing.judged, Err(NOTHING_READ.to_string()));

        // The network gone is nothing said of the idea: it waits again as if it had not been handed out, where an
        // empty shelf is what looking for it came to.
        assert_eq!((failed.unreached(), nothing.unreached()), (Some("检索没有成功：网络请求失败"), None));
        let id = job.idea;
        run.put_back(id, failed.clone());
        assert_eq!((run.ideas[id - 1].state, run.ideas[id - 1].asked, run.next_job().map(|job| job.idea)), (State::Waiting, false, Some(id)));
        // A model that is not reached for the full text leaves the idea not looked for, not judged by half.
        let calls = RefCell::new(0);
        let cut_off = |_: &str, prompt: &str| -> Result<String, String> {
            *calls.borrow_mut() += 1;
            if prompt.contains("下面是与它有关的一篇文献的全文") { return Err("连接中断：unexpected end of file".into()) }
            ask(SYSTEM, prompt)
        };
        prompts.borrow_mut().push(String::new());
        assert_eq!(work(&job, &Outside { fetch: &fetch, ask: &cut_off, pages: &pages, shelf: &|_, _| None }, &|_| {}).unreached(), Some("连接中断：unexpected end of file"));
        // Written down all the same (the caller had tried long enough), it is taken up again by `retry`; the empty shelf is not.
        run.finish(id, failed);
        assert_eq!((run.ideas[id - 1].state, run.failed(), run.done()), (State::Unread, vec![id], false));
        let other = run.next_job().unwrap().idea;
        run.finish(other, nothing);
        assert_eq!((run.failed(), run.retry(), run.queue(), run.retry()), (vec![id], true, vec![id], false));
    }

    #[test]
    fn the_persons_own_papers_open_the_first_ideas_and_stand_beside_the_databases() {
        let mut run = Exploration::new("root cells", Plan { seeds: 3, ..Default::default() });
        let own = vec![paper(1, "Cell walls remain unexplored in this system."), paper(2, "Roots bend.")];
        let asked = run.seed_prompt_from(&own, true);
        assert!(asked.contains("[2] Paper 2（Li，2025，Plant Cell）\nWe studied roots. Roots bend.") && asked.contains("用户要从这些文献出发") && !run.seed_prompt_from(&own, false).contains("用户要从这些文献出发"));
        assert_eq!(run.seed_prompt_from(&[], true), run.seed_prompt());
        let reply = r#"{"ideas": [{"title": "甲", "statement": "做甲。", "from": 2, "quote": "Roots bend.", "queries": [{"source": "europepmc", "query": "a"}]}, {"title": "乙", "statement": "做乙。", "from": 0, "quote": "", "queries": [{"source": "europepmc", "query": "b"}]}, {"title": "丙", "statement": "做丙。", "from": 1, "quote": "Walls bend.", "queries": [{"source": "europepmc", "query": "c"}]}]}"#;
        assert_eq!(run.take_seeds_from(reply, &own), Ok(vec![1, 2, 3]));
        assert_eq!(run.ideas.iter().map(|idea| (idea.parent, idea.paper, idea.basis, idea.spark_found)).collect::<Vec<_>>(), vec![(None, Some(0), Basis::Abstract, true), (None, None, Basis::Seed, false), (None, Some(1), Basis::Abstract, false)]);
        assert!(run.about(1).contains("来历：起点，由用户文献库里的 P1《Paper 2》的摘要想到，那句话是：“Roots bend.”") && run.record().contains("I1 甲（起点，由用户文献库里的 P1 的摘要引出：“Roots bend.”）"), "{}", run.record());

        // Looked for, an idea is set beside what the library holds and what the database does, a paper both have once.
        let job = run.next_job().unwrap();
        assert!(job.lineage.contains("用户文献库里的《Paper 2》"));
        let held = Paper { title: "Walls of root cells".into(), doi: "10.1000/walls".into(), abstract_text: "Cell walls remain unexplored in this system.".into(), ..Default::default() };
        let shelf = |query: &str, limit: usize| Some((7, if query == "a" { vec![held.clone(), own[0].clone()].into_iter().take(limit).collect() } else { vec![] }));
        let ask = |_: &str, _: &str| -> Result<String, String> { Ok(r#"{"papers": [], "status": "alive", "verdict": "可做。", "children": []}"#.into()) };
        let fetch = |_: &str| -> Result<String, String> { Ok(EPMC.into()) };
        let done = work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &|_| None, shelf: &shelf }, &|_| {});
        assert_eq!(done.hits.iter().map(|paper| paper.title.as_str()).collect::<Vec<_>>(), ["Walls of root cells", "Paper 1"]);
        assert_eq!(done.searched.iter().map(|ran| (ran.source.as_str(), ran.total, ran.got)).collect::<Vec<_>>(), [("europepmc", Some(31), 2), (SHELF, Some(7), 2)]);
        // With no database reached, what the library holds does not stand for what others did.
        let offline = |_: &str| -> Result<String, String> { Err("连接中断：unexpected end of file".into()) };
        assert!(work(&job, &Outside { fetch: &offline, ask: &ask, pages: &|_| None, shelf: &shelf }, &|_| {}).unreached().is_some());
    }

    #[test]
    fn a_text_read_before_gives_way_to_one_that_was_not() {
        const TWO: &str = r#"{"hitCount":2,"resultList":{"result":[{"title":"Walls of root cells.","pubYear":"2025","doi":"10.1000/walls","authorString":"Li N.","abstractText":"Cell walls remain unexplored in this system."},{"title":"Walls of rice roots.","pubYear":"2024","doi":"10.1000/rice","authorString":"Wang B.","abstractText":"Rice walls remain unexplored as well."}]}}"#;
        let fetch = |_: &str| -> Result<String, String> { Ok(TWO.to_string()) };
        let ask = |_: &str, prompt: &str| -> Result<String, String> {
            Ok(if prompt.contains("下面是与它有关的一篇文献的全文") {
                r#"{"open": [{"quote": "Nothing was tested.", "page": 1, "note": "没做"}], "children": []}"#.into()
            } else {
                r#"{"papers": [{"n": 1, "role": "gap", "quote": "Cell walls remain unexplored in this system.", "note": "空白"}, {"n": 2, "role": "gap", "quote": "Rice walls remain unexplored as well.", "note": "空白"}], "status": "alive", "verdict": "还值得做。", "children": []}"#.into()
            })
        };
        let opened = RefCell::new(vec![]);
        let pages = |paper: &Paper| {
            opened.borrow_mut().push(paper.doi.clone());
            Some(vec!["Nothing was tested.".to_string()])
        };
        // Two papers stand alike beside the idea: the first is read, and in a round after that the other.
        let mut job = seeded(8).next_job().unwrap();
        let first = work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|_| {});
        job.read = vec![Paper { doi: "10.1000/WALLS".into(), ..Default::default() }];
        let second = work(&job, &Outside { fetch: &fetch, ask: &ask, pages: &pages, shelf: &|_, _| None }, &|_| {});
        assert_eq!(*opened.borrow(), ["10.1000/walls", "10.1000/rice"]);
        assert_eq!((first.hits.len(), first.reading.map(|reading| reading.hit), second.reading.map(|reading| reading.hit)), (2, Some(0), Some(1)));
    }
}
