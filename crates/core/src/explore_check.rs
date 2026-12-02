//! 复核: the full text of a paper held against what 探索 judged from its abstract. An exploration reads one full text
//! for an idea and the abstracts of the rest, so most of what it says of a paper rests on its abstract alone. Once
//! the person's library has the text (it had it already, or 补全文 brought it), one request hands it over with every
//! idea that rests on that abstract (`Exploration::next_check`, `check`), and what comes back for each idea is
//! whether what was said of the paper stands, what the text means for the idea, and, when the text leaves the idea
//! no longer true as it is written, how it would read (`Correction`).
//!
//! The model's remarks follow what it read (`Exploration::checked`): a paper's role, and the idea's status where that
//! rests on this paper. An idea's own words are the person's to change: a new wording waits to be taken (`adopt`) or
//! left (`leave`), and one that is taken goes back into the queue, since nothing was looked for in those words.

use crate::ai;
use crate::explore::{self, Basis, Exploration, Idea, Role, Spent, State, Status, ROLES};
use crate::model::Paper;
use crate::sources;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;

/// Ideas handed over with one text: more than these wait for another reading of it.
const PER_TEXT: usize = 6;

/// Where a paper of the record stands with 复核.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    /// Not asked for, or done.
    #[default]
    Rest,
    Waiting,
    Working,
}

/// What became of a new wording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// The person has not said.
    #[default]
    Open,
    Taken,
    Left,
}

/// What a paper's full text said of an idea that rested on its abstract.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Correction {
    /// Its place in `Exploration::papers`.
    pub paper: usize,
    /// What the paper was for the idea by its abstract (none when it only opened the idea), and what it is by its
    /// full text (none when it turned out not to bear on it).
    pub was: Option<Role>,
    pub now: Option<Role>,
    /// What became of the idea with it.
    pub before: Status,
    pub after: Status,
    /// What the text says that the abstract did not, with a sentence of it.
    pub note: String,
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
    /// How the idea would read: empty when it stands as it is written.
    pub title: String,
    pub statement: String,
    pub answer: Answer,
    /// How the idea read before this wording was taken.
    pub old_title: String,
    pub old_statement: String,
    /// The idea was given other words since: this was said of the old ones, and binds nothing any more.
    pub past: bool,
}

impl Correction {
    /// Whether the text gives what was said from the abstract another turn.
    pub fn changes(&self) -> bool {
        (self.was.is_some() && self.was != self.now) || self.before != self.after
    }

    pub fn proposes(&self) -> bool {
        !self.statement.is_empty()
    }

    /// A new wording that waits for the person.
    pub fn open(&self) -> bool {
        self.proposes() && self.answer == Answer::Open && !self.past
    }

    /// It as the record tells it.
    pub(crate) fn told(&self, labels: &[String]) -> String {
        let label = labels.get(self.paper).map_or("", String::as_str);
        let role = |role: Option<Role>| role.map_or("与它无关", Role::label);
        let turn = match (self.was, self.now) {
            (Some(was), now) if Some(was) != now => format!("看摘要时说「{}」，读全文后改为「{}」", was.label(), role(now)),
            (Some(was), _) => format!("看摘要时说「{}」，读全文后仍然如此", was.label()),
            (None, now) => format!("读全文后：{}", role(now)),
        };
        let page = self.page.map_or(String::new(), |page| format!("，p.{page}"));
        let wording = match self.answer {
            _ if !self.proposes() => String::new(),
            Answer::Open => format!("；建议把思路改成「{}」：{}（用户还没有决定）", self.title, self.statement),
            Answer::Taken => format!("；用户采用了改后的说法，原来是「{}」：{}", self.old_title, self.old_statement),
            Answer::Left => format!("；建议过改成「{}」，用户没有采用", self.title),
        };
        format!("{label} 全文复核{}：{turn}{page}{}。{} “{}”{wording}", if self.past { "（针对改之前的说法）" } else { "" }, if self.found { "" } else { "，引文没有找到" }, self.note, self.quote)
    }
}

/// One idea as it is handed over with a text: what was said of it and of the paper, from the abstract.
#[derive(Clone, Debug, PartialEq)]
pub struct Rests {
    pub idea: usize,
    pub title: String,
    pub statement: String,
    pub status: Status,
    pub verdict: String,
    /// What the paper was said to be for it, the note and the sentence.
    pub tie: Option<(Role, String, String)>,
    /// The sentence of the abstract that opened it.
    pub spark: String,
}

/// One text to hold against the ideas that rest on its abstract.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// Its place in `Exploration::papers`.
    pub at: usize,
    pub paper: Paper,
    pub keyword: String,
    pub language: String,
    pub ideas: Vec<Rests>,
}

/// What the text said of one idea.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub idea: usize,
    pub role: Option<Role>,
    pub status: Status,
    pub note: String,
    pub quote: String,
    pub found: bool,
    pub page: Option<usize>,
    pub wording: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub said: Result<Vec<Said>, String>,
    pub spent: Spent,
}

impl Outcome {
    /// Why nothing came, when that is of the moment, as `explore::Outcome::unreached` says it.
    pub fn unreached(&self) -> Option<&str> {
        self.said.as_ref().err().map(String::as_str).filter(|error| sources::not_now(error))
    }
}

/// How much hangs on what was said of a paper: what speaks against the idea first, then what it would fill.
fn weight(role: Option<Role>) -> usize {
    match role {
        Some(Role::Done) => 0,
        Some(Role::Against) => 1,
        Some(Role::Partial) => 2,
        None | Some(Role::Gap) => 3,
        _ => 4,
    }
}

/// Whether the idea's judgement of a paper has had its full text.
fn read(idea: &Idea, paper: usize) -> bool {
    idea.links.iter().any(|link| link.paper == paper && link.role.of_fulltext()) || idea.corrections.iter().any(|said| said.paper == paper && (!said.past || said.answer == Answer::Taken))
}

/// What the full texts said holds over what a further round made of the same papers' abstracts.
pub(crate) fn hold_to(idea: &mut Idea) {
    for said in idea.corrections.iter().filter(|said| !said.past) {
        match said.now {
            Some(now) => for link in idea.links.iter_mut().filter(|link| link.paper == said.paper && !link.role.of_fulltext()) { link.role = now },
            None => idea.links.retain(|link| link.paper != said.paper || link.role.of_fulltext()),
        }
    }
    if idea.status == Status::Alive && let Some(said) = idea.corrections.iter().rev().find(|said| !said.past && said.after != Status::Alive && matches!(said.now, Some(Role::Done | Role::Against))) { idea.status = said.after }
}

impl Exploration {
    /// The papers whose abstract alone an idea still standing rests on, each with those ideas: the ones most hangs on
    /// first (a starred idea's, then what was said to have done an idea or to speak against it).
    pub fn by_abstract(&self) -> Vec<(usize, Vec<usize>)> {
        let mut found: Vec<(usize, Vec<usize>, (bool, usize))> = vec![];
        for idea in self.ideas.iter().filter(|idea| idea.known() == State::Checked && !self.is_cut(idea.id)) {
            let tied = idea.links.iter().filter(|link| !link.role.of_fulltext()).map(|link| (link.paper, Some(link.role)));
            let opened = idea.paper.filter(|_| idea.basis == Basis::Abstract).map(|paper| (paper, None));
            for (paper, role) in tied.chain(opened).filter(|(paper, _)| *paper < self.papers.len() && !read(idea, *paper)) {
                let much = (!idea.starred, weight(role));
                match found.iter_mut().find(|(known, ..)| *known == paper) {
                    Some((_, ideas, most)) => {
                        if !ideas.contains(&idea.id) { ideas.push(idea.id) }
                        *most = (*most).min(much);
                    }
                    None => found.push((paper, vec![idea.id], much)),
                }
            }
        }
        found.sort_by_key(|(paper, _, much)| (*much, *paper));
        found.into_iter().map(|(paper, ideas, _)| (paper, ideas)).collect()
    }

    /// Have the full texts of these papers held against what rests on their abstracts. How many wait for it now that did not.
    pub fn ask_check(&mut self, papers: &[usize]) -> usize {
        let wanted: Vec<usize> = self.by_abstract().into_iter().map(|(paper, _)| paper).filter(|paper| papers.contains(paper) && self.papers[*paper].check == Check::Rest).collect();
        for paper in &wanted {
            self.papers[*paper].check = Check::Waiting;
            self.papers[*paper].trouble.clear();
        }
        wanted.len()
    }

    /// How many texts wait to be held against the ideas, or are being.
    pub fn checking(&self) -> usize {
        self.papers.iter().filter(|held| held.check != Check::Rest).count()
    }

    /// The person stopped it: what waits waits no longer. The texts being read come back.
    pub fn unask_checks(&mut self) {
        for held in self.papers.iter_mut().filter(|held| held.check == Check::Waiting) { held.check = Check::Rest }
    }

    /// The next text to hold against the ideas, marked as being worked on. None when none waits.
    pub fn next_check(&mut self) -> Option<Job> {
        let standing = self.by_abstract();
        // One asked for whose ideas were cut or given other words since has nothing to be held against.
        for (at, held) in self.papers.iter_mut().enumerate() {
            if held.check == Check::Waiting && !standing.iter().any(|(paper, _)| *paper == at) { held.check = Check::Rest }
        }
        let (at, ideas) = standing.into_iter().find(|(paper, _)| self.papers[*paper].check == Check::Waiting)?;
        let labels: Vec<String> = self.papers.iter().map(|held| format!("《{}》", held.paper.title)).collect();
        let ideas = ideas.into_iter().take(PER_TEXT).filter_map(|id| self.idea(id)).map(|idea| Rests {
            idea: idea.id, title: idea.title.clone(), statement: idea.statement.clone(), status: idea.status,
            // What other texts corrected since is what is thought of it now.
            verdict: idea.corrections.iter().filter(|said| !said.past && said.changes()).fold(explore::in_words(&idea.verdict, &labels), |words, said| format!("{words} 后来读了{}的全文：{}", labels.get(said.paper).map_or("", String::as_str), said.note)),
            tie: idea.links.iter().find(|link| link.paper == at && !link.role.of_fulltext()).map(|link| (link.role, explore::in_words(&link.note, &labels), link.quote.clone())),
            spark: if idea.paper == Some(at) && idea.basis == Basis::Abstract { idea.spark.clone() } else { String::new() },
        }).collect();
        self.papers[at].check = Check::Working;
        Some(Job { at, paper: self.papers[at].paper.clone(), keyword: self.keyword.clone(), language: self.plan.language.clone(), ideas })
    }

    /// A text that could not be held against the ideas for a reason of the moment waits again.
    pub fn put_check_back(&mut self, at: usize, outcome: Outcome) {
        self.spent.add(outcome.spent);
        if let Some(held) = self.papers.get_mut(at).filter(|held| held.check == Check::Working) { held.check = Check::Waiting }
    }

    /// Put what a full text said into the record. How many ideas it gave another turn or another wording.
    pub fn checked(&mut self, at: usize, outcome: Outcome) -> usize {
        self.spent.add(outcome.spent);
        let Some(held) = self.papers.get_mut(at) else { return 0 };
        held.check = Check::Rest;
        let said = match outcome.said {
            Ok(said) => said,
            Err(error) => {
                held.trouble = error;
                return 0;
            }
        };
        (held.fulltext, held.trouble) = (true, String::new());
        let mut turned = 0;
        for said in said {
            let Some(idea) = said.idea.checked_sub(1).and_then(|n| self.ideas.get_mut(n)) else { continue };
            let was = idea.links.iter().find(|link| link.paper == at && !link.role.of_fulltext()).map(|link| link.role);
            let before = idea.status;
            // This text speaks for itself alone. That an idea was done or refuted is taken back by it only when that
            // was said of this paper and of no other.
            let elsewhere = idea.links.iter().any(|link| link.paper != at && matches!(link.role, Role::Done | Role::Against)) || idea.corrections.iter().any(|other| other.paper != at && !other.past && other.after != Status::Alive);
            let after = match said.status {
                Status::Alive if before != Status::Alive && (elsewhere || !matches!(was, Some(Role::Done | Role::Against))) => before,
                status => status,
            };
            let (title, statement) = said.wording.filter(|(_, statement)| *statement != idea.statement).unwrap_or_default();
            let one = Correction { paper: at, was, now: said.role, before, after, note: said.note, quote: said.quote, found: said.found, page: said.page, title, statement, ..Default::default() };
            if one.changes() || one.proposes() { turned += 1 }
            idea.corrections.push(one);
            idea.status = after;
            hold_to(idea);
        }
        turned
    }

    /// The person takes a new wording: the idea reads so, what was said of the old words is past, and it is looked
    /// for again in the new ones, its queries composed anew. Whether there was one to take.
    pub fn adopt(&mut self, id: usize, at: usize) -> bool {
        let Some(idea) = id.checked_sub(1).and_then(|n| self.ideas.get_mut(n)).filter(|idea| idea.state != State::Working) else { return false };
        let Some(said) = idea.corrections.get_mut(at).filter(|said| said.open()) else { return false };
        said.answer = Answer::Taken;
        (said.old_title, said.old_statement) = (std::mem::replace(&mut idea.title, said.title.clone()), std::mem::replace(&mut idea.statement, said.statement.clone()));
        for said in &mut idea.corrections { said.past = true }
        idea.queries.clear();
        (idea.state, idea.status) = (State::Waiting, Status::Alive);
        true
    }

    /// The person leaves the idea as it is written.
    pub fn leave(&mut self, id: usize, at: usize) -> bool {
        let Some(said) = id.checked_sub(1).and_then(|n| self.ideas.get_mut(n)).and_then(|idea| idea.corrections.get_mut(at)).filter(|said| said.open()) else { return false };
        said.answer = Answer::Left;
        true
    }
}

/// Hold a paper's full text against the ideas that rest on its abstract.
pub fn check(job: &Job, pages: &[String], model: &dyn Fn(&str, &str) -> Result<String, String>) -> Outcome {
    let spent = Cell::new(Spent::default());
    let question = prompt(job, pages);
    let ask = || {
        let answer = model(explore::SYSTEM, &question);
        let mut now = spent.get();
        now.add(Spent { requests: 1, sent: explore::SYSTEM.chars().count() + question.chars().count(), received: answer.as_ref().map_or(0, |answer| answer.chars().count()) });
        spent.set(now);
        answer
    };
    let said = explore::twice(ask, |reply| answer(reply, job, pages));
    Outcome { said, spent: spent.get() }
}

/// The question over a full text: does what was said from its abstract stand, and do the ideas?
pub fn prompt(job: &Job, pages: &[String]) -> String {
    let language = ai::language_name(&job.language);
    let mut ideas = String::new();
    for rests in &job.ideas {
        ideas.push_str(&format!("思路 {}「{}」：{}\n", rests.idea, rests.title, rests.statement));
        let status = match rests.status { Status::Alive => "仍然值得做", Status::Done => "核心已有人做", Status::Refuted => "前提被否定" };
        ideas.push_str(&format!("  现在的看法：{status}。{}\n", rests.verdict.replace('\n', " ")));
        if let Some((role, note, quote)) = &rests.tie {
            let key = ROLES.iter().find(|(known, ..)| known == role).map_or("", |(_, key, _)| key);
            ideas.push_str(&format!("  当时只看摘要，说这篇文献对它是 {key}（{}）：{note} 依据的是摘要里这句：“{quote}”\n", role.label()));
        }
        if !rests.spark.is_empty() { ideas.push_str(&format!("  它是由这篇摘要里的这句话想到的：“{}”\n", rests.spark)) }
        ideas.push('\n');
    }
    format!(
        "研究方向：{}\n\n下面是一篇文献的全文（按页，参考文献表已去掉，太长时中间略去）：《{}》\n\n{}\n\n之前只读过它的摘要，就拿它对下面这些思路下了判断。现在读了全文，逐个复核：当时的说法站不站得住，思路本身要不要修正。\n\n{ideas}每个思路给一条（note、title 和 statement 用{language}写，quote 保持原文的语言）：\n\
- id：思路的编号。\n\
- role：读完全文，这篇文献对这个思路是什么：done（已经做了这个思路的核心）、partial（做了一部分，或者在别的材料、体系里做了）、ground（提供了让这个思路可行的方法、材料或数据）、against（结果与这个思路的前提相反）、gap（指出了一个没有解决的问题）、none（其实与它无关）。当时说得对就照原来的写，不必为了显得有发现而改。\n\
- quote 和 page：支持这个判断的一句原文，逐字摘自全文（不翻译、不改写、不拼接，不要跨页），和它所在的页码。优先用摘要里没有的内容：方法、结果、讨论里的具体说法。\n\
- note：一两句话，全文里有什么是摘要没说的，对这个思路意味着什么；当时的说法不对，就说清哪里不对。它是给用户看的：用平常的话，不写 done、gap 这样的键。\n\
- status：只凭这篇全文，这个思路是 done（核心已经做了，不值得再做）、refuted（前提被它否定）还是 alive（仍然值得做）。\n\
- revise：思路的说法需不需要改。只有全文里有具体内容使原来的说法不再成立、或者其中一部分已经被它做掉时才改：写出改好的 title（不超过 20 个字）和 statement（两三句，保留原来的意图，避开已经做过或不成立的部分，说清改成做什么）。可做可不做的润色、补充细节都不算，写 null。\n\n\
输出：\n{{\"ideas\": [{{\"id\": 1, \"role\": \"…\", \"quote\": \"…\", \"page\": 3, \"note\": \"…\", \"status\": \"…\", \"revise\": null}}]}}\n要改时 revise 写成 {{\"title\": \"…\", \"statement\": \"…\"}}。",
        job.keyword, job.paper.title, explore::text_of(pages)
    )
}

/// Read the answer to `prompt`: one entry for each idea handed over, a sentence marked as found only when it stands in the text.
fn answer(reply: &str, job: &Job, pages: &[String]) -> Result<Vec<Said>, String> {
    let reply = explore::object(reply)?;
    let mut said: Vec<Said> = vec![];
    for item in reply["ideas"].as_array().into_iter().flatten() {
        // `3`, or `"I3"` as a model may write what it was called.
        let id = item["id"].as_u64().map(|id| id as usize).or_else(|| item["id"].as_str().and_then(|id| id.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().ok()));
        let Some(id) = id.filter(|id| job.ideas.iter().any(|rests| rests.idea == *id) && !said.iter().any(|one| one.idea == *id)) else { continue };
        let key = explore::text(item, "role").to_lowercase();
        let role = ROLES.iter().find(|(_, known, _)| *known == key).map(|(role, ..)| *role);
        // A role nobody named is an answer that cannot be read, not a paper that does not bear on the idea.
        if role.is_none() && key != "none" { continue }
        let quote = explore::text(item, "quote");
        let page = ai::locate_quote(&quote, &job.paper, Some(pages));
        let wording = Some(&item["revise"]).filter(|revise| revise.is_object()).map(|revise: &Value| (explore::text(revise, "title"), explore::text(revise, "statement"))).filter(|(title, statement)| !title.is_empty() && !statement.is_empty());
        said.push(Said { idea: id, role, status: explore::status_of(item), note: explore::text(item, "note"), found: page.is_some(), page: page.flatten(), quote, wording });
    }
    if said.is_empty() { return Err("模型的回答不是要求的格式。".into()) }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::{Held, Link, Plan};

    fn link(paper: usize, role: Role) -> Link {
        Link { paper, role, note: format!("见 [P{}]", paper + 1), quote: "Walls matter.".into(), found: true, ..Default::default() }
    }

    /// Three ideas looked for: the first rests on two abstracts, the second on one of them, the third was opened by the other.
    fn record() -> Exploration {
        let mut run = Exploration::new("root cells", Plan::default());
        run.papers = (1..=3).map(|n| Held { paper: Paper { title: format!("Paper {n}"), doi: format!("10.1/{n}"), authors: "Li, Na".into(), year: Some(2020 + n), abstract_text: "Walls matter.".into(), ..Default::default() }, ..Default::default() }).collect();
        let idea = |id: usize, links: Vec<Link>| Idea { id, title: format!("思路{id}"), statement: format!("做{id}。"), state: State::Checked, verdict: "可做。".into(), links, queries: vec![explore::Query { source: "europepmc".into(), query: "q".into() }], ..Default::default() };
        run.ideas = vec![idea(1, vec![link(0, Role::Partial), link(1, Role::Done)]), idea(2, vec![link(0, Role::Against), link(2, Role::Covers)]), Idea { parent: Some(1), paper: Some(0), basis: Basis::Abstract, spark: "Walls matter.".into(), ..idea(3, vec![]) }];
        run.ideas[0].status = Status::Done;
        run
    }

    const TEXT: &str = "We cut the walls of rice roots and they grew as before.";

    fn pages() -> Vec<String> {
        vec!["Walls matter.".into(), TEXT.into()]
    }

    #[test]
    fn what_rests_on_an_abstract_is_handed_over_with_its_text() {
        let mut run = record();
        // What was said to have done an idea first; the paper read in full for an idea is not asked about for it.
        assert_eq!(run.by_abstract(), vec![(1, vec![1]), (0, vec![1, 2, 3])]);
        run.ideas[1].starred = true;
        assert_eq!(run.by_abstract()[0].0, 0);
        assert_eq!((run.ask_check(&[0, 2, 9]), run.ask_check(&[0]), run.checking(), run.done()), (1, 0, 1, false));
        let job = run.next_check().unwrap();
        assert_eq!((job.at, job.ideas.iter().map(|rests| rests.idea).collect::<Vec<_>>(), run.next_check()), (0, vec![1, 2, 3], None));
        let asked = prompt(&job, &pages());
        assert!(asked.contains("思路 2「思路2」：做2。") && asked.contains("对它是 against（与前提相反）：见 《Paper 1》") && asked.contains("它是由这篇摘要里的这句话想到的：“Walls matter.”") && asked.contains("[p.2]\nWe cut"), "{asked}");
        // Read back after the program was closed, it waits again; stopped, it does not.
        let mut back = run.clone().resumed();
        assert_eq!(back.papers[0].check, Check::Waiting);
        back.unask_checks();
        assert!(back.done());
        // An idea cut meanwhile is not held against it, and with none left the text is not asked about.
        let mut cut = run.clone().resumed();
        cut.cut(1, true);
        assert_eq!(cut.next_check().unwrap().ideas.iter().map(|rests| rests.idea).collect::<Vec<_>>(), vec![2]);
        let mut gone = run.resumed();
        for id in 1..=3 { gone.cut(id, true) }
        assert!(gone.next_check().is_none() && gone.done());
    }

    #[test]
    fn a_full_text_corrects_what_was_said_and_the_person_takes_the_new_words() {
        let mut run = record();
        run.ask_check(&[0, 1]);
        // The first asked for is the paper said to have done the idea: by its text it did a part, and the idea stands again.
        let job = run.next_check().unwrap();
        let model = |_: &str, _: &str| -> Result<String, String> {
            Ok(format!(r#"{{"ideas": [{{"id": "I1", "role": "partial", "quote": "{TEXT}", "page": 1, "note": "只在水稻里做了", "status": "alive", "revise": {{"title": "拟南芥", "statement": "在拟南芥里做。"}}}}, {{"id": 7, "role": "done", "quote": "", "note": "", "status": "done"}}]}}"#))
        };
        let outcome = check(&job, &pages(), &model);
        assert_eq!((outcome.spent.requests, outcome.said.as_ref().unwrap().len()), (1, 1));
        assert_eq!(run.checked(job.at, outcome), 1);
        let idea = &run.ideas[0];
        let said = &idea.corrections[0];
        assert_eq!((said.was, said.now, said.before, said.after, said.found, said.page), (Some(Role::Done), Some(Role::Partial), Status::Done, Status::Alive, true, Some(2)));
        assert_eq!((idea.status, idea.links[1].role, run.papers[1].fulltext, said.open()), (Status::Alive, Role::Partial, true, true));
        assert!(run.record().contains("P2 全文复核：看摘要时说「已经做了」，读全文后改为「做了一部分」，p.2。只在水稻里做了") && run.about(1).contains("建议把思路改成「拟南芥」"), "{}", run.record());
        assert!(!run.by_abstract().iter().any(|(paper, _)| *paper == 1));

        // Another round finds the same paper by its abstract: what its text said still holds.
        run.ideas[0].links[1].role = Role::Done;
        hold_to(&mut run.ideas[0]);
        assert_eq!(run.ideas[0].links[1].role, Role::Partial);

        // The next text: one idea refuted, one left alone, one the paper does not bear on.
        let job = run.next_check().unwrap();
        // It is told what the text before it corrected.
        assert_eq!(job.ideas[0].verdict, "可做。 后来读了《Paper 2》的全文：只在水稻里做了");
        let model = |_: &str, _: &str| -> Result<String, String> {
            Ok(r#"{"ideas": [{"id": 1, "role": "none", "quote": "Not there.", "note": "说的是别的", "status": "alive", "revise": null}, {"id": 2, "role": "against", "quote": "Walls matter.", "note": "确实相反", "status": "refuted", "revise": null}, {"id": 3, "role": "gap", "quote": "Walls matter.", "note": "还是空白", "status": "alive", "revise": null}]}"#.into())
        };
        assert_eq!(run.checked(job.at, check(&job, &pages(), &model)), 2);
        assert_eq!((run.ideas[0].links.len(), run.ideas[1].status, run.ideas[2].corrections[0].was, run.ideas[2].corrections[0].changes()), (1, Status::Refuted, None, false));
        assert!(!run.ideas[0].corrections[1].found && run.by_abstract().is_empty() && run.done());
        // A text that finds nothing against an idea does not take back what another paper's did.
        run.papers.push(Held { paper: Paper { title: "Paper 4".into(), ..Default::default() }, ..Default::default() });
        run.ideas[1].links.push(link(3, Role::Done));
        run.ask_check(&[3]);
        let job = run.next_check().unwrap();
        run.checked(job.at, Outcome { said: Ok(vec![Said { idea: 2, role: Some(Role::Partial), status: Status::Alive, note: String::new(), quote: String::new(), found: false, page: None, wording: None }]), spent: Spent::default() });
        assert_eq!(run.ideas[1].status, Status::Refuted);

        // Left, it stays as it is written; taken, it reads so and is looked for in the new words.
        let mut left = run.clone();
        assert!(left.leave(1, 0) && !left.leave(1, 0) && !left.adopt(1, 0) && left.queue().is_empty());
        assert!(run.adopt(1, 0) && !run.adopt(1, 0) && !run.adopt(9, 0));
        let idea = &run.ideas[0];
        assert_eq!((idea.title.as_str(), idea.corrections[0].old_title.as_str(), idea.state, idea.queries.len()), ("拟南芥", "思路1", State::Waiting, 0));
        assert!(run.record().contains("用户采用了改后的说法，原来是「思路1」：做1。"));
        assert_eq!(run.queue(), vec![1]);
        let job = run.next_job().unwrap();
        assert_eq!((job.statement.as_str(), job.queries.len(), job.read.len()), ("在拟南芥里做。", 0, 2));
        // It is kept as any record is, and one of an earlier build reads.
        let kept: Exploration = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        assert_eq!(kept, run);
        let old: Held = serde_json::from_str(r#"{"fulltext": true}"#).unwrap();
        assert_eq!((old.check, old.trouble.as_str()), (Check::Rest, ""));
    }

    #[test]
    fn a_text_that_could_not_be_asked_about_says_why_or_waits() {
        let mut run = record();
        run.ask_check(&[0]);
        let job = run.next_check().unwrap();
        let offline = check(&job, &pages(), &|_, _| Err("连接中断：unexpected end of file".into()));
        assert!(offline.unreached().is_some());
        run.put_check_back(job.at, offline);
        let job = run.next_check().unwrap();
        let odd = check(&job, &pages(), &|_, _| Ok(r#"{"ideas": [{"id": 1, "role": "maybe"}]}"#.into()));
        assert!(odd.unreached().is_none() && odd.spent.requests == 2);
        assert_eq!(run.checked(job.at, odd), 0);
        assert_eq!((run.papers[0].trouble.as_str(), run.papers[0].fulltext, run.papers[0].check), ("模型的回答不是要求的格式。", false, Check::Rest));
        // It can be asked again.
        assert_eq!((run.ask_check(&[0]), run.papers[0].trouble.as_str()), (1, ""));
    }
}
