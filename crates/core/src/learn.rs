//! 归纳: what the decisions made so far tell about the papers still waiting, and how a search does against
//! them. Screening a few thousand hits one by one is the dull way through; once a part is decided, the decisions
//! say who writes the papers taken in, which of them write together, what words their titles and abstracts
//! share and where they appear, each counted against the papers not taken in. A `Signal` is one such finding
//! with its evidence (how many included, how many not) and the waiting papers it fits, so the person can look at
//! those together. `check` is the other half: a query's hits set beside the decisions, so a new search is judged
//! by how many of the included papers it finds and how many of the others it brings along.
//!
//! Nothing here decides a paper or writes a library. The counting is plain arithmetic; a model is only asked to
//! put what was counted into words (`refine_prompt`: the goal written anew and groups of words) and into queries
//! (`queries_prompt`), and what it proposes is measured the same way before the person sees it.

use crate::model::{Paper, author_names, title_key};
use crate::sources::{Hits, Probe};
use crate::store::Store;
use crate::structure::{OTHER_STOP_WORDS, STOP_WORDS, is_cjk, stem};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Which way a decision tells: `Some(true)` for a paper taken in (已纳入), `Some(false)` for one that was not
/// (不相关), `None` for one that says nothing: 待判断, and 不确定, which is the person saying that it cannot be told yet.
pub fn side(status: &str) -> Option<bool> {
    match status {
        "included" => Some(true),
        "irrelevant" => Some(false),
        _ => None,
    }
}

/// Fewer decisions than this on either side tell nothing worth showing.
pub const LEAST: usize = 3;

/// How strongly a feature must tell the two sides apart to be a signal: its log odds ratio over its standard
/// error. Two included papers by an author none of eighty others has reach it; a word in a tenth of each side does not.
const TELLS: f64 = 1.6;

/// Signals kept of one kind and one direction.
const MOST: usize = 30;

/// Two phrases that share a word and are found on nearly the same decided papers are one finding.
const SAME: f64 = 0.7;

/// Words that say nothing of what a paper is about, beyond the commonest that `structure::words` leaves out too:
/// alone they are no term, though a phrase may run through them.
const EMPTY_WORDS: [&str; 56] = [
    "each", "other", "within", "across", "during", "after", "before", "under", "over", "while", "where", "when", "via", "per", "one", "two", "three", "new", "well", "further", "thus", "therefore", "will", "would", "should", "might", "must", "among",
    "against", "without", "through", "upon", "whether", "either", "neither", "only", "very", "much", "many", "some", "few", "several", "same", "different", "various", "based", "including", "found", "identified", "revealed", "provide", "results", "suggest", "type", "these", "those",
];

/// A library's papers as the decisions sort them.
#[derive(Clone, Debug, Default)]
pub struct Pool {
    pub included: Vec<Paper>,
    /// Decided and not taken in, those since moved to the trash too: they are evidence all the same.
    pub rejected: Vec<Paper>,
    /// Waiting for a decision, in the list or in the inbox.
    pub waiting: Vec<Paper>,
    /// The rest (不确定, the other papers of the trash): held by the library, and no evidence.
    pub other: Vec<Paper>,
}

impl Pool {
    /// From the papers outside the trash (the inbox's too) and those in it.
    pub fn of(papers: impl IntoIterator<Item = Paper>, trashed: impl IntoIterator<Item = Paper>) -> Pool {
        let mut pool = Pool::default();
        for paper in papers {
            match side(&paper.screening) {
                Some(true) => pool.included.push(paper),
                Some(false) => pool.rejected.push(paper),
                None if paper.screening == "pending" => pool.waiting.push(paper),
                None => pool.other.push(paper),
            }
        }
        for paper in trashed {
            if side(&paper.screening) == Some(false) { pool.rejected.push(paper) } else { pool.other.push(paper) }
        }
        pool
    }

    pub fn read(store: &Store) -> anyhow::Result<Pool> {
        Ok(Pool::of(store.papers_with_inbox()?, store.list_trash()?.into_iter().map(|entry| entry.paper)))
    }

    /// Whether there are decisions enough on both sides to learn from.
    pub fn enough(&self) -> bool {
        self.included.len() >= LEAST && self.rejected.len() >= LEAST
    }
}

// ---- a paper as the rules read it

/// One word of a text: what it is matched by, and where it stands.
struct Word {
    key: String,
    from: usize,
    to: usize,
}

/// The words of a text in runs. A run ends at a mark of punctuation, so a phrase is words of one clause; a space,
/// a hyphen or an apostrophe keeps it going (`single-cell` and `single cell` are the same two words). Words are
/// lowercase and reduced to their stem (`cells` is `cell`); the commonest words and bare numbers are left out
/// without ending the run, so `regulation of growth` is found as it is written. Chinese, Japanese and Korean
/// are read by each pair of letters side by side, as `structure::words` reads them.
fn runs(text: &str) -> Vec<Vec<Word>> {
    let mut runs: Vec<Vec<Word>> = vec![vec![]];
    let push = |runs: &mut Vec<Vec<Word>>, from: usize, to: usize| {
        let piece = &text[from..to];
        let run = runs.last_mut().expect("there is always a run");
        if piece.chars().next().is_some_and(is_cjk) {
            let at: Vec<(usize, char)> = piece.char_indices().collect();
            run.extend(at.windows(2).map(|pair| Word { key: format!("{}{}", pair[0].1, pair[1].1), from: from + pair[0].0, to: from + pair[1].0 + pair[1].1.len_utf8() }));
            return;
        }
        let lower = piece.to_lowercase();
        if lower.chars().count() < 2 || lower.chars().all(|c| c.is_numeric()) || STOP_WORDS.contains(&lower.as_str()) || OTHER_STOP_WORDS.contains(&lower.as_str()) { return }
        run.push(Word { key: stem(&lower), from, to });
    };
    let mut start: Option<usize> = None;
    for (at, c) in text.char_indices() {
        if c.is_alphanumeric() {
            match start {
                // Where the script changes, one word ends and the next begins.
                Some(from) if text[from..].chars().next().is_some_and(is_cjk) != is_cjk(c) => {
                    push(&mut runs, from, at);
                    start = Some(at);
                }
                Some(_) => {}
                None => start = Some(at),
            }
            continue;
        }
        if let Some(from) = start.take() { push(&mut runs, from, at) }
        if !(c.is_whitespace() || matches!(c, '-' | '\u{2010}' | '\u{2011}' | '\'' | '\u{2019}')) && runs.last().is_some_and(|run| !run.is_empty()) { runs.push(vec![]) }
    }
    if let Some(from) = start { push(&mut runs, from, text.len()) }
    runs.retain(|run| !run.is_empty());
    runs
}

/// The single words and the pairs of neighbours a text is counted by: the key, and where it stands.
fn grams(text: &str) -> Vec<(String, (usize, usize))> {
    let mut out = vec![];
    for run in runs(text) {
        // A word that says nothing is no term, and no end of one.
        let empty = |word: &Word| EMPTY_WORDS.contains(&text[word.from..word.to].to_lowercase().as_str());
        for word in &run {
            if !empty(word) { out.push((word.key.clone(), (word.from, word.to))) }
        }
        for pair in run.windows(2) {
            if pair.iter().any(|word| empty(word) || word.key.chars().next().is_some_and(is_cjk)) { continue }
            out.push((format!("{} {}", pair[0].key, pair[1].key), (pair[0].from, pair[1].to)));
        }
    }
    out
}

/// A term as it is shown: the words as they were written, in lowercase unless one of them is written with a
/// capital or a digit inside it (`scRNA-seq`, `WOX5`).
fn surface(text: &str, (from, to): (usize, usize)) -> String {
    let written = text[from..to].split_whitespace().collect::<Vec<_>>().join(" ");
    if written.split([' ', '-']).any(|word| word.chars().skip(1).any(|c| c.is_uppercase() || c.is_numeric())) { written } else { written.to_lowercase() }
}

/// The title and the abstract, as one text to count words in.
fn text_of(paper: &Paper) -> String {
    format!("{}. {}", paper.title, paper.abstract_text)
}

/// The authors of a paper, each as the key one person is counted under and as shown. Where a given name is
/// written out it is the key with the family name (`Zhang, Tian-Qi` and `Tianqi Zhang` are `zhang tianqi`;
/// a middle initial is left out, so `Cichy, Karen A` is `Karen Cichy`); where only initials are, they are
/// (`Benfey PN`). A family name with one initial would be many people at once, `Li X` above all, and an author
/// who is several people tells nothing; the price is that one person written both ways is counted as two.
fn authors(paper: &Paper) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    author_names(&paper.authors)
        .into_iter()
        .map(|(family, given)| {
            let parts: Vec<&str> = given.split(|c: char| c.is_whitespace() || c == '.').filter(|part| !part.is_empty()).collect();
            // `PN` is two initials; `Philip`, `Tian-Qi` and `Yiwen` are names.
            let names: Vec<String> = parts.iter().filter(|part| part.chars().count() > 1 && part.chars().any(|c| c.is_lowercase())).map(|part| part.replace(['-', '\u{2010}', '\''], "")).collect();
            if names.is_empty() {
                let initials: String = parts.iter().flat_map(|part| part.chars()).filter(|c| c.is_alphabetic()).flat_map(char::to_uppercase).collect();
                return (format!("{} {}", family.to_lowercase(), initials.to_lowercase()).trim().to_string(), format!("{family} {initials}").trim().to_string());
            }
            (format!("{} {}", family.to_lowercase(), names.concat().to_lowercase()), format!("{} {family}", parts.iter().filter(|part| part.chars().count() > 1).copied().collect::<Vec<_>>().join(" ")))
        })
        .filter(|(key, _)| seen.insert(key.clone()))
        .collect()
}

/// A journal's name as it is compared: its letters and digits, without a leading `The`.
fn journal_key(name: &str) -> String {
    let words: Vec<String> = name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect();
    words[usize::from(words.first().is_some_and(|word| word == "the") && words.len() > 1)..].join(" ")
}

/// What narrows the waiting papers: 筛选词 in the widest sense.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// This author is on the paper (a key of `authors`).
    Author(String),
    /// All of these authors are on the paper together.
    Team(Vec<String>),
    /// The paper appeared in this journal (`journal_key`).
    Journal(String),
    /// The title or the abstract says one of these phrases, each a row of word keys.
    Words(Vec<Vec<String>>),
}

impl Rule {
    /// The rule for phrases as a person or a model writes them: the paper says any one of them. None when no
    /// phrase holds a word.
    pub fn words(phrases: &[String]) -> Option<Rule> {
        let phrases: Vec<Vec<String>> = phrases.iter().map(|phrase| runs(phrase).into_iter().flatten().map(|word| word.key).collect::<Vec<_>>()).filter(|phrase| !phrase.is_empty()).collect();
        (!phrases.is_empty()).then_some(Rule::Words(phrases))
    }

    /// Whether a paper fits.
    pub fn fits(&self, paper: &Paper) -> bool {
        match self {
            Rule::Author(key) => authors(paper).iter().any(|(author, _)| author == key),
            Rule::Team(keys) => {
                let on: HashSet<String> = authors(paper).into_iter().map(|(key, _)| key).collect();
                keys.iter().all(|key| on.contains(key))
            }
            Rule::Journal(key) => !key.is_empty() && journal_key(&paper.journal) == *key,
            Rule::Words(phrases) => {
                let runs: Vec<Vec<String>> = runs(&text_of(paper)).into_iter().map(|run| run.into_iter().map(|word| word.key).collect()).collect();
                phrases.iter().any(|phrase| runs.iter().any(|run| run.windows(phrase.len()).any(|window| window == phrase.as_slice())))
            }
        }
    }
}

/// One thing the decisions tell: a rule, the evidence for it, and the waiting papers it fits.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub rule: Rule,
    /// The rule as it is shown: a name, the names of a team, a journal, a phrase.
    pub label: String,
    /// Of the decided papers that fit: how many were taken in, and how many were not.
    pub included: usize,
    pub rejected: usize,
    /// How strongly it tells the sides apart, and which way: above zero for taking in.
    pub weight: f64,
    /// The ids of the waiting papers that fit.
    pub waiting: Vec<String>,
}

impl Signal {
    /// Whether papers that fit tend to be taken in.
    pub fn keeps(&self) -> bool {
        self.weight > 0.
    }

    fn json(&self) -> Value {
        json!({"label": self.label, "included": self.included, "irrelevant": self.rejected, "waiting": self.waiting.len(), "leans": if self.keeps() { "include" } else { "exclude" }})
    }
}

/// The kinds of signal, in the order they are shown.
pub const KINDS: [(&str, &str); 4] = [("authors", "作者"), ("teams", "合作"), ("terms", "主题词"), ("journals", "期刊")];

/// What the decisions tell, by kind; within one, the strongest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learned {
    pub included: usize,
    pub rejected: usize,
    pub waiting: usize,
    pub authors: Vec<Signal>,
    /// Authors who write together: all of a team on one paper.
    pub teams: Vec<Signal>,
    pub terms: Vec<Signal>,
    pub journals: Vec<Signal>,
}

impl Learned {
    /// The signals of a kind of `KINDS`.
    pub fn kind(&self, key: &str) -> &[Signal] {
        match key {
            "authors" => &self.authors,
            "teams" => &self.teams,
            "terms" => &self.terms,
            _ => &self.journals,
        }
    }

    pub fn json(&self) -> Value {
        let mut out = json!({"included": self.included, "irrelevant": self.rejected, "waiting": self.waiting});
        for (key, _) in KINDS { out[key] = self.kind(key).iter().map(Signal::json).collect() }
        out
    }
}

/// How strongly a feature on `a` of `yes` included papers and `b` of `no` others tells the sides apart: the log
/// odds ratio over its standard error, each count with half a paper added so none is zero.
fn weight(a: usize, b: usize, yes: usize, no: usize) -> f64 {
    let (a, b, c, d) = (a as f64 + 0.5, b as f64 + 0.5, (yes - a) as f64 + 0.5, (no - b) as f64 + 0.5);
    (a * d / (b * c)).ln() / (1. / a + 1. / b + 1. / c + 1. / d).sqrt()
}

/// A feature while it is counted: how it is shown, and the decided papers that have it (the included ones come first).
struct Seen {
    label: String,
    papers: Vec<u32>,
}

/// How much of two rows of paper numbers, each in order, is the same.
fn alike(a: &[u32], b: &[u32]) -> f64 {
    let b: HashSet<u32> = b.iter().copied().collect();
    let both = a.iter().filter(|n| b.contains(n)).count();
    both as f64 / (a.len() + b.len() - both).max(1) as f64
}

/// The features that tell the sides apart, as signals without their waiting papers yet: the strongest first in
/// each direction. With `nested` (terms), of two that share a word and are found on nearly the same papers one is
/// kept, a longer phrase before a shorter one as strong: `single cell` stands for `single` and for `cell`.
fn pick(seen: HashMap<String, Seen>, yes: usize, no: usize, nested: bool, rule: impl Fn(&str) -> Rule) -> Vec<Signal> {
    let mut found: Vec<(String, Seen, usize, f64)> = seen
        .into_iter()
        .filter(|(_, seen)| seen.papers.len() >= 2)
        .filter_map(|(key, seen)| {
            let a = seen.papers.iter().filter(|n| (**n as usize) < yes).count();
            let b = seen.papers.len() - a;
            let weight = weight(a, b, yes, no);
            ((weight >= TELLS && a >= 2) || (weight <= -TELLS && b >= LEAST)).then_some((key, seen, a, weight))
        })
        .collect();
    found.sort_by(|x, y| y.3.abs().total_cmp(&x.3.abs()).then(y.0.split(' ').count().cmp(&x.0.split(' ').count())).then(x.0.cmp(&y.0)));
    let mut kept: Vec<(String, Seen, usize, f64)> = vec![];
    for one in found {
        let same_way = |other: &(String, Seen, usize, f64)| (other.3 > 0.) == (one.3 > 0.);
        let shares = |other: &(String, Seen, usize, f64)| nested && other.0.split(' ').any(|word| one.0.split(' ').any(|mine| mine == word));
        if kept.iter().filter(|other| same_way(other)).count() >= MOST || kept.iter().any(|other| same_way(other) && shares(other) && alike(&other.1.papers, &one.1.papers) >= SAME) { continue }
        kept.push(one);
    }
    kept.into_iter().map(|(key, seen, a, weight)| Signal { rule: rule(&key), included: a, rejected: seen.papers.len() - a, label: seen.label, weight, waiting: vec![] }).collect()
}

/// The names of a team as one label: all of three, the first three of more.
fn team_label(names: &[&str]) -> String {
    if names.len() <= 3 { names.join("、") } else { format!("{} 等 {} 人", names[..3].join("、"), names.len()) }
}

/// What the decisions of `pool` tell about its waiting papers. Empty of signals when there are too few
/// decisions on either side (`Pool::enough`).
pub fn learn(pool: &Pool) -> Learned {
    let (yes, no) = (pool.included.len(), pool.rejected.len());
    let mut learned = Learned { included: yes, rejected: no, waiting: pool.waiting.len(), ..Default::default() };
    if !pool.enough() { return learned }
    let (mut by_author, mut by_journal, mut by_term): (HashMap<String, Seen>, HashMap<String, Seen>, HashMap<String, Seen>) = Default::default();
    let mut names_on: Vec<Vec<String>> = vec![];
    for (n, paper) in pool.included.iter().chain(&pool.rejected).enumerate() {
        let n = n as u32;
        let names = authors(paper);
        for (key, label) in &names { by_author.entry(key.clone()).or_insert_with(|| Seen { label: label.clone(), papers: vec![] }).papers.push(n) }
        names_on.push(names.into_iter().map(|(key, _)| key).collect());
        let journal = journal_key(&paper.journal);
        if !journal.is_empty() { by_journal.entry(journal).or_insert_with(|| Seen { label: paper.journal.trim().to_string(), papers: vec![] }).papers.push(n) }
        let text = text_of(paper);
        let mut had = HashSet::new();
        for (key, span) in grams(&text) {
            if had.insert(key.clone()) { by_term.entry(key).or_insert_with(|| Seen { label: surface(&text, span), papers: vec![] }).papers.push(n) }
        }
    }
    // Teams: the pairs of authors found on two papers or more; pairs on the very same papers are one team.
    let mut by_pair: HashMap<(&str, &str), Vec<u32>> = HashMap::new();
    for (n, names) in names_on.iter().enumerate() {
        // A consortium paper would make a pair of everyone on it.
        let mut often: Vec<&str> = names.iter().map(String::as_str).filter(|key| by_author[*key].papers.len() >= 2).take(40).collect();
        often.sort_unstable();
        for (i, a) in often.iter().enumerate() {
            for b in &often[i + 1..] { by_pair.entry((a, b)).or_default().push(n as u32) }
        }
    }
    let mut by_papers: HashMap<Vec<u32>, BTreeSet<&str>> = HashMap::new();
    for ((a, b), papers) in by_pair {
        if papers.len() >= 2 { by_papers.entry(papers).or_default().extend([a, b]) }
    }
    let by_team: HashMap<String, Seen> = by_papers.into_iter().map(|(papers, members)| {
        let names: Vec<&str> = members.iter().map(|key| by_author[*key].label.as_str()).collect();
        (members.iter().copied().collect::<Vec<_>>().join("\n"), Seen { label: team_label(&names), papers })
    }).collect();
    learned.teams = pick(by_team, yes, no, false, |key| Rule::Team(key.split('\n').map(str::to_string).collect()));
    learned.authors = pick(by_author, yes, no, false, |key| Rule::Author(key.to_string()));
    // An author found on no decided paper without the rest of a team is said once, by the team.
    let teams = &learned.teams;
    learned.authors.retain(|author| !teams.iter().any(|team| matches!((&team.rule, &author.rule), (Rule::Team(members), Rule::Author(key)) if members.contains(key)) && (team.included, team.rejected) == (author.included, author.rejected)));
    learned.journals = pick(by_journal, yes, no, false, |key| Rule::Journal(key.to_string()));
    learned.terms = pick(by_term, yes, no, true, |key| Rule::Words(vec![key.split(' ').map(str::to_string).collect()]));

    // The waiting papers each signal fits, in one walk through them.
    let index = |signals: &[Signal], key: fn(&Rule) -> String| -> HashMap<String, Vec<usize>> {
        let mut map: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, signal) in signals.iter().enumerate() { map.entry(key(&signal.rule)).or_default().push(at) }
        map
    };
    let inside = |rule: &Rule| match rule {
        Rule::Author(key) | Rule::Journal(key) => key.clone(),
        Rule::Team(keys) => keys[0].clone(),
        Rule::Words(phrases) => phrases[0].join(" "),
    };
    let (author_at, team_at, journal_at, term_at) = (index(&learned.authors, inside), index(&learned.teams, inside), index(&learned.journals, inside), index(&learned.terms, inside));
    for paper in &pool.waiting {
        let names: HashSet<String> = authors(paper).into_iter().map(|(key, _)| key).collect();
        for name in &names {
            for at in author_at.get(name).into_iter().flatten() { learned.authors[*at].waiting.push(paper.id.clone()) }
            // A team is looked up by its first member, then asked for the rest.
            for at in team_at.get(name).into_iter().flatten() {
                if matches!(&learned.teams[*at].rule, Rule::Team(keys) if keys.iter().all(|key| names.contains(key))) { learned.teams[*at].waiting.push(paper.id.clone()) }
            }
        }
        for at in journal_at.get(&journal_key(&paper.journal)).into_iter().flatten() { learned.journals[*at].waiting.push(paper.id.clone()) }
        if term_at.is_empty() { continue }
        let mut had = HashSet::new();
        for (key, _) in grams(&text_of(paper)) {
            let Some(found) = term_at.get(&key) else { continue };
            if had.insert(key) { for at in found { learned.terms[*at].waiting.push(paper.id.clone()) } }
        }
    }
    learned
}

/// A rule from elsewhere (a model's group of words) measured as the counted ones are: its evidence among the
/// decided papers and the waiting papers it fits.
pub fn measure(rules: &[(Rule, String)], pool: &Pool) -> Vec<Signal> {
    let (yes, no) = (pool.included.len(), pool.rejected.len());
    let count = |papers: &[Paper], rule: &Rule| papers.iter().filter(|paper| rule.fits(paper)).count();
    rules.iter().map(|(rule, label)| {
        let (a, b) = (count(&pool.included, rule), count(&pool.rejected, rule));
        Signal { rule: rule.clone(), label: label.clone(), included: a, rejected: b, weight: weight(a, b, yes, no), waiting: pool.waiting.iter().filter(|paper| rule.fits(paper)).map(|paper| paper.id.clone()).collect() }
    }).collect()
}

// ---- in words, for a model

/// Signals and papers named to a model at most, of each kind and side.
const TOLD: usize = 8;
const TITLES: usize = 30;

/// What was counted, as a model reads it: the tally, the strongest signals of each kind in both directions with
/// their three counts, and titles of both sides spread over each list (with the reason kept with a decision).
pub fn digest(learned: &Learned, pool: &Pool) -> String {
    let mut out = format!("已判断的文献：已纳入 {} 篇，不相关 {} 篇；还有 {} 篇待判断。\n", learned.included, learned.rejected, learned.waiting);
    for (keeps, head) in [(true, "多见于已纳入文献的特征"), (false, "多见于不相关文献的特征")] {
        let lines: Vec<String> = KINDS.iter().filter_map(|(key, name)| {
            let told: Vec<String> = learned.kind(key).iter().filter(|signal| signal.keeps() == keeps).take(TOLD).map(|signal| format!("{}（{} / {} / {}）", signal.label, signal.included, signal.rejected, signal.waiting.len())).collect();
            (!told.is_empty()).then(|| format!("- {name}：{}", told.join("；")))
        }).collect();
        if !lines.is_empty() { out.push_str(&format!("\n{head}（括号里依次是：已纳入、不相关、待判断的文献中各有几篇）：\n{}\n", lines.join("\n"))) }
    }
    for (papers, head) in [(&pool.included, "已纳入的文献"), (&pool.rejected, "不相关的文献")] {
        if papers.is_empty() { continue }
        out.push_str(&format!("\n{head}{}：\n", if papers.len() > TITLES { format!("（{} 篇中的 {TITLES} 篇）", papers.len()) } else { String::new() }));
        let step = papers.len().div_ceil(TITLES).max(1);
        for paper in papers.iter().step_by(step).take(TITLES) {
            let mut about: Vec<String> = vec![author_names(&paper.authors).first().map(|(family, _)| family.clone()).unwrap_or_default(), paper.year.map(|year| year.to_string()).unwrap_or_default()];
            about.retain(|part| !part.is_empty());
            let reason: String = paper.screening_reason.trim().chars().take(80).collect();
            out.push_str(&format!("- {}{}{}\n", paper.title.trim(), if about.is_empty() { String::new() } else { format!("（{}）", about.join(" ")) }, if reason.is_empty() { String::new() } else { format!(" 判断理由：{reason}") }));
        }
    }
    out
}

/// The instructions and the question that ask a model to put the decisions into words: the screening goal
/// written anew, and groups of words that part the waiting papers.
pub fn refine_prompt(topic: &str, criteria: &str, digest: &str) -> (String, String) {
    let system = "你是文献筛选方法的顾问。用户正在为一个文献库筛选检索结果，已经亲自判断了一部分。你的任务是从这些判断里看出用户实际在按什么取舍，把它写清楚，并给出能把剩下的文献分开的词。只依据给出的统计和题目，不要补充其中看不出来的限制。".to_string();
    let mut prompt = String::new();
    if !topic.trim().is_empty() { prompt.push_str(&format!("文献库的主题：{}\n", topic.trim())) }
    prompt.push_str(&format!("现在的筛选目标：{}\n\n", if criteria.trim().is_empty() { "（没有写，按主题判断）" } else { criteria.trim() }));
    prompt.push_str(digest);
    prompt.push_str(
        "\n请做两件事：\n\
1. criteria：把筛选目标重写成一段可以照着逐篇判断的中文，不超过 200 字。写明收什么、不收什么，把从上面看得出来的界线（研究对象、方法、文献类型等）说具体。\n\
2. rules：3 到 8 组筛选词。每组是几个意思相同或相近的词或短语（同义词、缩写、拼写变体），用文献题目和摘要所用的语言写；程序会在待判断文献的题目和摘要里按词查找（不分大小写和单复数），含其中任何一个就算符合。keeps 为 true 表示符合的文献多半该纳入，false 表示多半不该纳入。优先给统计里已经显出来、但散成几个词的主题；不要给几乎每篇都有的词。作者和期刊不用给，程序已经统计了。\n\n\
只输出一个 JSON 对象，不要其他文字：\n\
{\"criteria\": \"…\", \"why\": \"一两句中文，说这样写的依据\", \"rules\": [{\"words\": [\"…\", \"…\"], \"keeps\": true, \"why\": \"一句中文\"}]}",
    );
    (system, prompt)
}

/// A group of words a model proposed.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub words: Vec<String>,
    /// Whether the model expects papers that say them to be taken in.
    pub keeps: bool,
    pub why: String,
}

/// What a model made of the decisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refined {
    /// The screening goal written anew; empty when it gave none.
    pub criteria: String,
    pub why: String,
    pub rules: Vec<Proposal>,
}

/// Read the reply to `refine_prompt`. The object may sit inside other text or a code fence; a group without a
/// word is dropped.
pub fn parse_refined(reply: &str) -> Result<Refined, String> {
    let value: Value = reply.find('{').zip(reply.rfind('}')).filter(|(start, end)| start < end).and_then(|(start, end)| serde_json::from_str(&reply[start..=end]).ok()).ok_or("模型的回答不是要求的格式。可以再试一次。")?;
    let text = |value: &Value| value.as_str().unwrap_or("").trim().to_string();
    let rules: Vec<Proposal> = value["rules"].as_array().into_iter().flatten().filter_map(|rule| {
        let words: Vec<String> = rule["words"].as_array().into_iter().flatten().map(text).filter(|word| !word.is_empty()).collect();
        (!words.is_empty()).then(|| Proposal { words, keeps: rule["keeps"].as_bool().unwrap_or(true), why: text(&rule["why"]) })
    }).collect();
    let refined = Refined { criteria: text(&value["criteria"]), why: text(&value["why"]), rules };
    if refined.criteria.is_empty() && refined.rules.is_empty() { return Err("模型没有给出筛选目标，也没有给出筛选词。可以再试一次。".into()) }
    Ok(refined)
}

/// The instructions and the question that ask for searches written from the decisions: queries that find the
/// included papers and bring fewer of the others. `searches` are the saved ones, each with what it brought
/// (`yield_line`). The reply is read by `ai::parse_queries`.
pub fn queries_prompt(library_name: &str, topic: &str, keywords: &str, kinds: &[String], digest: &str, searches: &[String]) -> (String, String) {
    let system = "你是文献检索专家，熟悉各文献数据库的检索语法。用户已经运行过一些检索式，并亲自判断了带回来的一部分文献。你的任务是根据这些判断重新写检索式：尽量把已纳入的那一类文献都检出来，同时少带进不相关的那一类。".to_string();
    let mut prompt = format!("文献库：{library_name}\n");
    if !topic.trim().is_empty() { prompt.push_str(&format!("主题：{}\n", topic.trim())) }
    if !keywords.trim().is_empty() { prompt.push_str(&format!("用户给出的关键词或说明：{}\n", keywords.trim())) }
    if !searches.is_empty() { prompt.push_str(&format!("\n已经运行过的检索式：\n{}\n", searches.iter().map(|search| format!("- {search}")).collect::<Vec<_>>().join("\n"))) }
    prompt.push('\n');
    prompt.push_str(digest);
    prompt.push_str("\n要检索的数据库和它们的语法：\n");
    for kind in kinds { prompt.push_str(&format!("- {kind}：{}\n", crate::sources::syntax(kind))) }
    prompt.push_str(
        "\n为每个数据库写 2 到 3 条检索式，总数不超过 8 条，几条要有明显不同的取向，让用户能比较：\
例如一条贴着已纳入文献共有的主题词收紧；一条换一套术语或受控词表，补上现有检索式可能漏掉的；已纳入的文献集中在少数几个课题组时，可以有一条按作者检索。\
不要把只见于不相关文献的词写进检索条件，必要时用 NOT 排除它们。检索式必须符合该数据库的语法，可以直接粘贴运行。\n\
每条检索式写好后，程序会拿它的命中结果和用户的判断对照：已纳入的文献检出多少、不相关的带进多少。\n\n\
只输出一个 JSON 数组，不要任何其他文字：\n\
[{\"source\": \"数据库的键，如 pubmed\", \"query\": \"检索式\", \"why\": \"一句中文，说明这条相对已有的检索式收紧或放宽了什么\"}]",
    );
    (system, prompt)
}

/// A saved search and what its runs brought, as a line for `queries_prompt`: the tally is in the order of
/// `SCREENINGS` (`Store::search_yields`).
pub fn yield_line(kind: &str, query: &str, tally: Option<&[usize; 4]>) -> String {
    let brought = tally.map(|tally| (tally.iter().sum::<usize>(), tally[1], tally[3], tally[0] + tally[2])).filter(|(all, ..)| *all > 0);
    match brought {
        Some((all, yes, no, waiting)) => format!("{kind}：{query}（新带来 {all} 篇：纳入 {yes} 篇，不相关 {no} 篇，还没定的 {waiting} 篇）"),
        None => format!("{kind}：{query}"),
    }
}

// ---- a search against the decisions

/// How many papers of one sort a search found, of how many it could have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub hit: usize,
    pub of: usize,
}

/// A query's hits set beside a library's decisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    /// How many records the database holds for the query, when it said.
    pub total: Option<u64>,
    /// How many of them were looked at: all of them, or the first so many.
    pub looked: usize,
    /// Every hit was looked at, so a paper not found is one the query misses.
    pub whole: bool,
    /// The hits were known by PMID alone: a paper of the library without one could not be told (`blind`).
    pub by_pmid: bool,
    pub included: Share,
    pub rejected: Share,
    pub waiting: Share,
    /// Hits the library does not hold: what running the search would bring in.
    pub fresh: usize,
    /// The included papers it did not find.
    pub missed: Vec<String>,
    /// The waiting papers it found.
    pub waiting_ids: Vec<String>,
    /// Included papers that could not be told for want of a PMID.
    pub blind: usize,
    /// Why not every hit came, when so.
    pub stopped: Option<String>,
}

/// Set a query's hits beside the decisions of `pool`. Records are told as an import tells them: by DOI, by PMID,
/// then by title where one side has no DOI.
pub fn check(pool: &Pool, probe: &Probe) -> Checked {
    let groups: [&[Paper]; 4] = [&pool.included, &pool.rejected, &pool.waiting, &pool.other];
    let by_pmid = matches!(probe.hits, Hits::Pmids(_));
    let (mut dois, mut pmids, mut titles): (HashMap<&str, (usize, &Paper)>, HashMap<&str, (usize, &Paper)>, HashMap<String, (usize, &Paper)>) = Default::default();
    for (group, papers) in groups.iter().enumerate() {
        for paper in papers.iter() {
            if !paper.doi.is_empty() { dois.entry(paper.doi.as_str()).or_insert((group, paper)); }
            if !paper.pmid.is_empty() { pmids.entry(paper.pmid.as_str()).or_insert((group, paper)); }
            if !by_pmid { titles.entry(title_key(&paper.title)).or_insert((group, paper)); }
        }
    }
    let mut found: [HashSet<&str>; 4] = Default::default();
    let mut fresh = 0;
    let looked = match &probe.hits {
        Hits::Pmids(ids) => {
            for id in ids {
                match pmids.get(id.as_str()) {
                    Some((group, paper)) => { found[*group].insert(paper.id.as_str()); }
                    None => fresh += 1,
                }
            }
            ids.len()
        }
        Hits::Records(records) => {
            for record in records {
                let mut record = record.clone();
                record.normalize();
                let held = dois.get(record.doi.as_str()).filter(|_| !record.doi.is_empty()).or(pmids.get(record.pmid.as_str()).filter(|_| !record.pmid.is_empty())).or(titles.get(&title_key(&record.title)).filter(|(_, paper)| !record.title.is_empty() && (record.doi.is_empty() || paper.doi.is_empty())));
                match held {
                    Some((group, paper)) => { found[*group].insert(paper.id.as_str()); }
                    None => fresh += 1,
                }
            }
            records.len()
        }
    };
    // By PMID, only a paper that has one can be told.
    let share = |group: usize| Share { hit: found[group].len(), of: groups[group].iter().filter(|paper| !by_pmid || !paper.pmid.is_empty()).count() };
    Checked {
        total: probe.total,
        looked,
        whole: probe.stopped.is_none() && probe.total.is_none_or(|total| looked as u64 >= total),
        by_pmid,
        included: share(0),
        rejected: share(1),
        waiting: share(2),
        fresh,
        missed: pool.included.iter().filter(|paper| (!by_pmid || !paper.pmid.is_empty()) && !found[0].contains(paper.id.as_str())).map(|paper| paper.id.clone()).collect(),
        waiting_ids: pool.waiting.iter().filter(|paper| found[2].contains(paper.id.as_str())).map(|paper| paper.id.clone()).collect(),
        blind: if by_pmid { pool.included.iter().filter(|paper| paper.pmid.is_empty()).count() } else { 0 },
        stopped: probe.stopped.clone(),
    }
}

impl Checked {
    /// For a caller of the tool: the counts, the included papers missed (the first `TOLD_MISSED`), and what the numbers mean.
    pub fn json(&self, pool: &Pool) -> Value {
        const TOLD_MISSED: usize = 20;
        let share = |share: Share| json!({"found": share.hit, "of": share.of});
        let missed: Vec<Value> = self.missed.iter().take(TOLD_MISSED).filter_map(|id| pool.included.iter().find(|paper| paper.id == *id)).map(|paper| json!({"id": paper.id, "title": paper.title, "year": paper.year})).collect();
        let mut note = if self.whole { "检索式的全部命中都对照过了：missed 是它检不出的已纳入文献。".to_string() } else { format!("只对照了命中里的前 {} 条，found 是下限，missed 里的文献不一定检不出。", self.looked) };
        if self.blind > 0 { note.push_str(&format!("按 PMID 对照：已纳入的文献里有 {} 篇没有 PMID，没有算在内。", self.blind)) }
        json!({"total": self.total, "looked": self.looked, "whole": self.whole, "included": share(self.included), "irrelevant": share(self.rejected), "waiting": share(self.waiting), "new": self.fresh, "missed": missed, "missedCount": self.missed.len(), "stopped": self.stopped, "note": note})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, title: &str, authors: &str, journal: &str, screening: &str) -> Paper {
        Paper { id: id.into(), title: title.into(), authors: authors.into(), journal: journal.into(), screening: screening.into(), ..Default::default() }
    }

    /// Ten included papers on single cells of the root (an atlas or maps, by turns) by one group, twenty reviews of others not taken in, and
    /// six waiting: two of the group's, two reviews, two of neither.
    fn pool() -> Pool {
        let mut papers = vec![];
        for n in 0..10 {
            let title = if n % 2 == 0 { format!("Single-cell atlas of the Arabidopsis root, part {n}") } else { format!("Single-cell RNA-seq maps of maize root tips, part {n}") };
            papers.push(paper(&format!("in{n}"), &title, &format!("Benfey PN; Shahan R; Writer{n} A"), "Developmental Cell", "included"));
        }
        for n in 0..20 {
            let title = if n % 2 == 0 { format!("A review of root hair signalling, volume {n}") } else { format!("Reviews on leaf senescence, issue {n}") };
            papers.push(paper(&format!("out{n}"), &title, &format!("Someone{n} B; Other{n} C"), "Trends in Plant Science", "irrelevant"));
        }
        papers.push(paper("w0", "Single cell RNA-seq of root stem cells", "Benfey, P. N.; Shahan, R.", "Science", "pending"));
        papers.push(paper("w1", "Lateral root single-cell maps", "Benfey PN; New A", "Developmental cell", "pending"));
        papers.push(paper("w2", "Reviews of hormone transport", "Nobody Z", "The Trends in Plant Science", "pending"));
        papers.push(paper("w3", "A review: cell walls", "Nobody Y", "Plant Journal", "pending"));
        papers.push(paper("w4", "Leaf development", "Nobody X", "Plant Journal", "pending"));
        papers.push(paper("u0", "Something unclear", "Nobody W", "Plant Journal", "uncertain"));
        Pool::of(papers, [paper("t0", "A review of roots, binned", "Someone0 B", "Trends in Plant Science", "irrelevant"), paper("t1", "Binned before a decision", "Nobody V", "", "pending")])
    }

    #[test]
    fn decisions_sort_the_papers() {
        let pool = pool();
        assert_eq!((pool.included.len(), pool.rejected.len(), pool.waiting.len(), pool.other.len()), (10, 21, 5, 2));
        assert!(pool.enough());
        assert!(!Pool::of([paper("a", "t", "", "", "included")], []).enough());
        assert_eq!(learn(&Pool::of([paper("a", "t", "", "", "included")], [])).terms, vec![]);
    }

    #[test]
    fn words_are_read_in_runs() {
        let keys = |text: &str| runs(text).into_iter().map(|run| run.into_iter().map(|word| word.key).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
        assert_eq!(keys("Single-cell RNA-seq of the root: 2 atlases (in 2020)."), ["singl cell rna seq root", "atlas"]);
        assert_eq!(keys("根尖干细胞 niche"), ["根尖 尖干 干细 细胞 nich"]);
        let text = "Regulation of growth by WOX5 in Roots";
        let found: Vec<String> = grams(text).into_iter().map(|(_, span)| surface(text, span)).collect();
        assert!(found.contains(&"regulation of growth".to_string()), "{found:?}");
        assert!(found.contains(&"WOX5".to_string()) && found.contains(&"roots".to_string()), "{found:?}");
    }

    #[test]
    fn a_person_is_known_by_the_name_written_out() {
        let key = |names: &str| authors(&Paper { authors: names.into(), ..Default::default() });
        // A given name written out is the key, however it is hyphenated and whatever initial follows it.
        assert_eq!(key("Zhang, Tian-Qi; Cichy, Karen A"), [("zhang tianqi".to_string(), "Tian-Qi Zhang".to_string()), ("cichy karen".to_string(), "Karen Cichy".to_string())]);
        assert_eq!(key("Tianqi Zhang; Philip N. Benfey; Buell, C Robin").iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["zhang tianqi", "benfey philip", "buell robin"]);
        assert_eq!(key("Benfey, Philip; Benfey, Philip N.").len(), 1);
        // Initials alone stay initials, all of them: `Li X` and `Li XM` are not one person.
        assert_eq!(key("Benfey PN; Li X; Li XM"), [("benfey pn".to_string(), "Benfey PN".to_string()), ("li x".to_string(), "Li X".to_string()), ("li xm".to_string(), "Li XM".to_string())]);
        assert_eq!(key("Benfey, P. N.")[0], ("benfey pn".to_string(), "Benfey PN".to_string()));
        assert_eq!(key("张三")[0].0, "张三");
        assert_eq!(journal_key("The Plant Cell."), "plant cell");
        assert_eq!(journal_key("The"), "the");
    }

    #[test]
    fn decisions_tell_who_what_and_where() {
        let learned = learn(&pool());
        assert_eq!((learned.included, learned.rejected, learned.waiting), (10, 21, 5));
        // The two who are on every included paper together are one team, said once: neither is listed alone, though
        // one of them is on a waiting paper without the other. An author of one paper is no signal.
        assert_eq!(learned.teams.len(), 1);
        assert!(learned.teams[0].keeps());
        assert_eq!((learned.teams[0].label.as_str(), learned.teams[0].included, learned.teams[0].rejected, learned.teams[0].waiting.clone()), ("Benfey PN、Shahan R", 10, 0, vec!["w0".to_string()]));
        assert_eq!(learned.authors, vec![]);
        // A phrase stands for its words when they are on the same papers.
        let terms: Vec<(&str, bool)> = learned.terms.iter().map(|signal| (signal.label.as_str(), signal.keeps())).collect();
        assert!(terms.contains(&("single-cell", true)) && terms.contains(&("arabidopsis root", true)), "{terms:?}");
        assert!(terms.iter().all(|(label, _)| !["single", "cell"].contains(label)), "{terms:?}");
        assert_eq!(learned.terms.iter().find(|signal| signal.label == "single-cell").unwrap().waiting, ["w0", "w1"]);
        let review = learned.terms.iter().find(|signal| signal.label == "review").expect("what the others share is a signal too");
        assert!(!review.keeps());
        assert_eq!((review.included, review.rejected, review.waiting.clone()), (0, 21, vec!["w2".to_string(), "w3".to_string()]));
        // A journal is known whatever its capitals or its article.
        let home = learned.journals.iter().find(|signal| signal.label == "Developmental Cell").unwrap();
        assert_eq!(home.waiting, ["w1"]);
        let trends = learned.journals.iter().find(|signal| signal.label == "Trends in Plant Science").unwrap();
        assert!(!trends.keeps());
        assert_eq!(trends.waiting, ["w2"]);
        let told = learned.json();
        assert_eq!(told["included"], 10);
        assert_eq!(told["teams"][0], json!({"label": "Benfey PN、Shahan R", "included": 10, "irrelevant": 0, "waiting": 1, "leans": "include"}));
    }

    #[test]
    fn a_signal_fits_what_it_counted() {
        let pool = pool();
        let learned = learn(&pool);
        for signal in learned.authors.iter().chain(&learned.teams).chain(&learned.terms).chain(&learned.journals) {
            let fits: Vec<String> = pool.waiting.iter().filter(|paper| signal.rule.fits(paper)).map(|paper| paper.id.clone()).collect();
            assert_eq!(fits, signal.waiting, "{}", signal.label);
            assert_eq!(pool.included.iter().filter(|paper| signal.rule.fits(paper)).count(), signal.included, "{}", signal.label);
        }
    }

    #[test]
    fn words_from_a_model_are_measured() {
        let pool = pool();
        let rule = Rule::words(&["single cell".into(), "scRNA-seq".into(), " ".into()]).unwrap();
        assert_eq!(rule, Rule::Words(vec![vec!["singl".into(), "cell".into()], vec!["scrna".into(), "seq".into()]]));
        assert_eq!(Rule::words(&["of the".into()]), None);
        let measured = measure(&[(rule, "single cell / scRNA-seq".into()), (Rule::words(&["reviews".into()]).unwrap(), "review".into())], &pool);
        assert_eq!((measured[0].included, measured[0].rejected, measured[0].waiting.clone()), (10, 0, vec!["w0".to_string(), "w1".to_string()]));
        assert!(measured[0].keeps() && !measured[1].keeps());
        assert_eq!((measured[1].included, measured[1].rejected, measured[1].waiting.len()), (0, 21, 2));
    }

    #[test]
    fn a_model_is_told_and_read() {
        let pool = pool();
        let told = digest(&learn(&pool), &pool);
        assert!(told.starts_with("已判断的文献：已纳入 10 篇，不相关 21 篇；还有 5 篇待判断。"), "{told}");
        assert!(told.contains("- 合作：Benfey PN、Shahan R（10 / 0 / 1）") && !told.contains("- 作者："), "{told}");
        assert!(told.contains("多见于不相关文献的特征") && told.contains("review（0 / 21 / 2）"), "{told}");
        assert!(told.contains("- Single-cell atlas of the Arabidopsis root, part 0（Benfey）"), "{told}");
        let (_, prompt) = refine_prompt("根", "", &told);
        assert!(prompt.contains("现在的筛选目标：（没有写，按主题判断）") && prompt.contains(&told));
        let refined = parse_refined("好的：\n```json\n{\"criteria\": \"只收根的单细胞原始研究。\", \"why\": \"综述都没有纳入\", \"rules\": [{\"words\": [\"single cell\", \"\"], \"keeps\": true, \"why\": \"核心方法\"}, {\"words\": []}, {\"words\": [\"review\"], \"keeps\": false}]}\n```").unwrap();
        assert_eq!(refined.criteria, "只收根的单细胞原始研究。");
        assert_eq!(refined.rules, [Proposal { words: vec!["single cell".into()], keeps: true, why: "核心方法".into() }, Proposal { words: vec!["review".into()], keeps: false, why: String::new() }]);
        assert!(parse_refined("我不知道").is_err());
        assert!(parse_refined("{\"criteria\": \"\", \"rules\": []}").is_err());
        let (_, prompt) = queries_prompt("根", "根的单细胞", "", &["pubmed".into()], &told, &[yield_line("pubmed", "root", Some(&[5, 10, 1, 21])), yield_line("arxiv", "all:root", None)]);
        assert!(prompt.contains("- pubmed：root（新带来 37 篇：纳入 10 篇，不相关 21 篇，还没定的 6 篇）\n- arxiv：all:root\n"), "{prompt}");
        assert!(prompt.contains("- pubmed：PubMed 检索式"));
    }

    #[test]
    fn a_search_is_set_beside_the_decisions() {
        let mut pool = pool();
        for (n, paper) in pool.included.iter_mut().enumerate() { if n < 8 { paper.pmid = format!("10{n}") } }
        pool.rejected[0].pmid = "200".into();
        pool.waiting[0].pmid = "300".into();
        pool.waiting[1].doi = "10.1/w1".into();
        pool.other[0].pmid = "400".into();
        // PubMed names its hits by PMID: six of the eight included papers that have one, one of the others, one waiting, two the library lacks.
        let probe = Probe { total: Some(11), hits: Hits::Pmids(["100", "101", "102", "103", "104", "105", "200", "300", "400", "901", "902"].map(String::from).to_vec()), stopped: None };
        let checked = check(&pool, &probe);
        assert_eq!((checked.included, checked.rejected, checked.waiting), (Share { hit: 6, of: 8 }, Share { hit: 1, of: 1 }, Share { hit: 1, of: 1 }));
        assert_eq!((checked.looked, checked.whole, checked.fresh, checked.blind), (11, true, 2, 2));
        assert_eq!(checked.missed, ["in6", "in7"]);
        assert_eq!(checked.waiting_ids, ["w0"]);
        let told = checked.json(&pool);
        assert_eq!(told["included"], json!({"found": 6, "of": 8}));
        assert_eq!(told["missed"][0]["id"], "in6");
        assert!(told["note"].as_str().unwrap().contains("有 2 篇没有 PMID"));
        // Records are told by DOI, PMID or title; fewer looked at than the database holds is not the whole of it.
        let record = |title: &str, doi: &str, pmid: &str| Paper { title: title.into(), doi: doi.into(), pmid: pmid.into(), ..Default::default() };
        let probe = Probe { total: Some(500), hits: Hits::Records(vec![record("Something else", "10.1/W1", ""), record("single cell atlas of the arabidopsis root part 8", "", ""), record("x", "", "100"), record("Leaf development", "10.9/other", ""), record("New to the library", "", "")]), stopped: None };
        let checked = check(&pool, &probe);
        assert_eq!((checked.included, checked.waiting, checked.fresh, checked.whole, checked.blind), (Share { hit: 2, of: 10 }, Share { hit: 2, of: 5 }, 1, false, 0));
        assert_eq!(checked.waiting_ids, ["w1", "w4"]);
        assert!(checked.json(&pool)["note"].as_str().unwrap().contains("前 5 条"));
        // The same title under another DOI is another paper.
        pool.waiting[4].doi = "10.9/leaf".into();
        assert_eq!(check(&pool, &probe).waiting_ids, ["w1"]);
    }
}
