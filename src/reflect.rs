//! What the researcher on the box of a conversation says when nothing is asked of it (`chat.rs`, `mascot::idler`):
//! a line that looks back at what was done and names what could be done next. The answer just given (how much was
//! looked up for it), what waits in 筛选, what was added and is still unread, what has no PDF or no tag; for a paper
//! and a manuscript, where that one stands.
//!
//! The lines are made from what the window already holds of the library and the conversation. No model is asked:
//! a line costs nothing, is there without a key, and says only what can be counted. A click on a line that offers
//! something asks for it, the way a click on a start of the empty page does.

use crate::app::{ChatItem, Page, Talk};
use crate::i18n::{count, t};
use crate::mascot::Activity;
use std::cell::Cell;
use std::rc::Rc;
use wisp_core::model::Paper;

/// What a click on a line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// Ask it of the conversation the line was said in.
    Ask(String),
    Go(Page),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub text: String,
    pub then: Option<Then>,
}

impl Line {
    fn said(text: String) -> Line {
        Line { text, then: None }
    }

    fn asking(text: String, question: impl Into<String>) -> Line {
        Line { text, then: Some(Then::Ask(question.into())) }
    }
}

/// How many lines it has for one stretch of idling: more would be talk.
const MOST: usize = 4;

/// What the answer just given took: the calls between the last question and the end, by what they were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Just {
    pub searches: usize,
    pub reads: usize,
    /// Calls that wrote: a section, a note, tags, an import.
    pub changes: usize,
    pub others: usize,
    pub failed: usize,
}

impl Just {
    /// Of a conversation whose last question was answered; `None` while there is no answer to look back at.
    pub(crate) fn of(messages: &[ChatItem]) -> Option<Just> {
        let asked = messages.iter().rposition(|item| matches!(item, ChatItem::User { .. }))?;
        let mut just = Just::default();
        let mut answered = false;
        for item in &messages[asked + 1..] {
            match item {
                ChatItem::Answer(text) => answered |= !text.trim().is_empty(),
                ChatItem::Tool { call, result, .. } => {
                    match Activity::from_tool_call(call) {
                        Activity::Searching => just.searches += 1,
                        Activity::Reading => just.reads += 1,
                        Activity::Writing | Activity::Importing | Activity::Drawing => just.changes += 1,
                        _ => just.others += 1,
                    }
                    if result.as_ref().is_some_and(|(_, failed)| *failed) { just.failed += 1 }
                }
                ChatItem::User { .. } => {}
            }
        }
        answered.then_some(just)
    }

    fn calls(&self) -> usize {
        self.searches + self.reads + self.changes + self.others
    }

    /// What it did for the answer, in the words of a sentence: 「检索了 2 次、读了 3 次」.
    fn told(&self) -> String {
        let english = crate::i18n::is_english();
        let kinds = [(self.searches, "检索了", "search", "searches"), (self.reads, "读了", "read", "reads"), (self.changes, "改了", "change", "changes"), (self.others, "另外查了", "other step", "other steps")];
        let parts: Vec<String> = kinds.into_iter().filter(|kind| kind.0 > 0).map(|(n, zh, one, many)| if english { format!("{n} {}", if n == 1 { one } else { many }) } else { format!("{zh} {n} 次") }).collect();
        parts.join(if english { ", " } else { "、" })
    }

    fn line(&self, talk: Talk) -> Line {
        if self.calls() == 0 {
            return Line::asking(
                tf!("刚才那一问我没有翻文献，是直接答的。要出处的话，我可以回全文里核对。", "I answered that one without opening a paper. If you want sources, I can check it against the full texts."),
                tf!("请到文献的全文里核对你刚才的回答，给每条结论标上出处。", "Please check your last answer against the full texts and give a source for every claim."),
            );
        }
        let (told, failed) = (self.told(), self.failed);
        let missed = if failed == 0 { String::new() } else { tf!("，有 {failed} 步没成", ", {failed} of them failed") };
        if talk == Talk::Write && self.changes > 0 {
            return Line::said(tf!("刚才我{told}{missed}。读一遍改过的地方，不合适的可以在稿件下面那一行撤回。", "That took {told}{missed}. Read over what changed: the line under the manuscript takes any of it back."));
        }
        Line::asking(
            tf!("刚才那一问我{told}{missed}才答的。哪一条不放心，可以让我再核对出处。", "That answer took {told}{missed}. If a claim looks shaky, I can check its sources again."),
            tf!("请再核对一遍你刚才回答里每条结论的出处，指出把握不大的地方。", "Please check the sources of every claim in your last answer once more, and say where you are less sure."),
        )
    }
}

/// What a library holds, as far as a line is made of it: counted with every `Library::reload`. The papers judged
/// irrelevant are left out, as the sidebar leaves them out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub papers: usize,
    pub unread: usize,
    /// 已精读.
    pub read: usize,
    /// Added within the last week, and those of them still unread.
    pub week: usize,
    pub week_unread: usize,
    /// Waiting in 筛选 for a decision: the number beside it in the sidebar.
    pub waiting: usize,
    pub no_pdf: usize,
    pub untagged: usize,
}

impl Facts {
    pub(crate) fn of(papers: &[Paper], waiting: usize, now_ms: i64) -> Facts {
        use wisp_core::filter::{View, in_view};
        let mut facts = Facts { waiting, ..Facts::default() };
        for paper in papers.iter().filter(|paper| paper.screening != "irrelevant") {
            facts.papers += 1;
            let unread = in_view(paper, View::Unread, now_ms);
            facts.unread += usize::from(unread);
            facts.read += usize::from(paper.reading == "read");
            if in_view(paper, View::Recent, now_ms) {
                facts.week += 1;
                facts.week_unread += usize::from(unread);
            }
            facts.no_pdf += usize::from(in_view(paper, View::NoPdf, now_ms));
            facts.untagged += usize::from(paper.tags.is_empty());
        }
        facts
    }
}

/// The lines for the conversation with a library. `draft` is a conversation not yet made a library: it has no papers
/// to speak of.
pub(crate) fn of_library(facts: &Facts, just: Option<Just>, draft: bool) -> Vec<Line> {
    let mut lines: Vec<Line> = just.iter().map(|just| just.line(Talk::Library)).collect();
    if draft { return lines }
    let Facts { papers, unread, read, week, week_unread, waiting, no_pdf, untagged } = *facts;
    if waiting > 0 {
        lines.push(Line { text: tn!("筛选里还有 {n} 篇等你判断。点这里去看一轮。", "{n} still wait in Screening for your decision. Click to go through them.", waiting, "paper"), then: Some(Then::Go(Page::Screen)) });
    }
    if papers == 0 {
        if waiting == 0 { lines.push(Line { text: tf!("这个文献库还是空的。把 PDF 拖进来，或者点这里从检索开始。", "This library is still empty. Drop PDFs in, or click to start with a search."), then: Some(Then::Go(Page::Sources)) }) }
        return lines;
    }
    let first = t("我还没读的文献里，哪几篇最值得先读？为什么？");
    if week_unread > 0 {
        let added = count(week, "paper");
        lines.push(Line::asking(tf!("这周新加了 {week} 篇，{week_unread} 篇还没读。要我挑出最值得先读的吗？", "You added {added} this week; {week_unread} still unread. Shall I pick the ones to read first?"), first));
    } else if unread > 0 {
        lines.push(Line::asking(tf!("你精读了 {read} 篇，还有 {unread} 篇没读。要我挑出最值得先读的吗？", "You have read {read} closely and {unread} are still unread. Shall I pick the ones to read first?"), first));
    }
    if no_pdf > 0 {
        lines.push(Line::asking(tn!("有 {n} 篇还没有 PDF。要我去找开放全文吗？", "{n} have no PDF yet. Shall I look for open full texts?", no_pdf, "paper"), t("给还没有 PDF 的文献查找开放全文。")));
    }
    // A few without a tag are a library in use; most of it without one is a library not yet sorted.
    if untagged >= 5 && untagged * 2 > papers {
        lines.push(Line::asking(tn!("有 {n} 篇还没有标签。要我按主题打上吗？", "{n} have no tag yet. Shall I tag them by topic?", untagged, "paper"), t("给这些文献按主题打上标签，优先用已有的标签。")));
    }
    // Nothing waits and nothing was just done: it says so once, and what it is there for.
    if lines.is_empty() {
        lines.push(Line::asking(tn!("这 {n} 篇都读过、理好了。想看看它们的结论哪里互相支持、哪里有出入吗？", "All {n} are read and sorted. Want to see where their conclusions agree and where they do not?", papers, "paper"), t("哪些文献的结论相互支持或矛盾？")));
    }
    lines.truncate(MOST);
    lines
}

/// The lines for the conversation about a paper, or about `several` side by side.
pub(crate) fn of_paper(paper: &Paper, several: usize, just: Option<Just>) -> Vec<Line> {
    let mut lines: Vec<Line> = just.iter().map(|just| just.line(Talk::Paper)).collect();
    if several > 1 {
        lines.push(Line::asking(tf!("这 {several} 篇并排着。要我用一张表对比它们吗？", "These {several} papers are side by side. Shall I compare them in a table?"), t("用一张表对比这几篇的对象、方法、数据和主要发现。")));
        return lines;
    }
    if !matches!(paper.fulltext.as_str(), "stored" | "textless") {
        lines.push(Line::said(tf!("这篇还没有全文，我能看到的只有题录和摘要。", "This paper has no full text yet: its record and abstract are all I can see.")));
    }
    if paper.reading == "unread" {
        lines.push(Line::asking(tf!("这篇还标着未读。要不要先听我用三句话讲讲？", "This one is still marked unread. Shall I tell you about it in three sentences first?"), t("用三句话向同行介绍这篇文章。")));
    } else if paper.notes.trim().is_empty() {
        lines.push(Line::asking(tf!("这篇你读过了，还没有笔记。要我把问题、方法和结论理一遍吗？", "You have read this one and kept no notes. Shall I go over its question, methods and conclusions?"), t("这篇文献的研究问题、方法和主要结论是什么？")));
    } else {
        lines.push(Line::asking(tf!("这篇你记过笔记了。想看看作者的结论站不站得住吗？", "You have notes on this one. Want to see how well its conclusions hold up?"), t("作者的结论有哪些证据支持？有什么局限？")));
    }
    lines.truncate(MOST);
    lines
}

/// The lines for the conversation that writes a manuscript: `empty` of its `sections` hold no words yet.
pub(crate) fn of_manuscript(title: &str, sections: usize, empty: usize, just: Option<Just>) -> Vec<Line> {
    let mut lines: Vec<Line> = just.iter().map(|just| just.line(Talk::Write)).collect();
    if sections == 0 { return lines }
    if empty > 0 {
        lines.push(Line::said(tf!("《{title}》还有 {empty} 节空着。先写哪一节？", "\"{title}\": {empty} of {sections} sections are still empty. Which one first?")));
    } else {
        lines.push(Line::asking(
            tf!("《{title}》每一节都有字了。要我通读一遍，找出前后不一致的地方吗？", "Every section of \"{title}\" has words now. Shall I read it through for what does not agree?"),
            tf!("请通读整篇稿件，指出前后说法不一致、缺少出处或重复的地方，先不要改。", "Please read the whole manuscript through and point out what contradicts itself, lacks a source or is said twice. Do not change anything yet."),
        ));
    }
    lines
}

/// Who made it, under the last answer of a window whose 关于 (`about`, the lines it draws) does not say so. It is drawn
/// there and is no part of the conversation: not kept with it, not copied, not sent to a model.
pub(crate) fn of_itself(about: &[String]) -> Option<String> {
    let [one, two, family] = crate::mascot::blinked();
    let (whole, name) = (format!("{one}-{two} {family}"), format!("{family}{one}{two}"));
    if about.iter().map(|line| line.to_lowercase()).any(|line| line.contains(&whole) || line.contains(&name)) { return None }
    Some(tf!("开发者：{name}，这是开源免费软件哦", "Developer: {name}. This is free, open-source software"))
}

/// The researcher of one conversation, as far as it speaks: what it has to look back at and how much of what it has
/// to say was said. The two counters are written while the window is drawn (`mascot::idler` asks for the line of a
/// tick), which is why they are cells: a line counts as said once it was on show and went.
#[derive(Clone, Default)]
pub(crate) struct Pet {
    /// The answer last given in the conversation, until another question is asked.
    pub just: Option<Just>,
    /// How many of its lines were said since it last began.
    said: Rc<Cell<usize>>,
    /// A line is on show.
    saying: Rc<Cell<bool>>,
    /// Counts its new beginnings: part of its element's id, so each begins a round of its own.
    pub turn: usize,
}

impl Pet {
    /// It begins anew: after an answer, which is the first thing it then speaks of.
    pub(crate) fn begin(&mut self, just: Option<Just>) {
        self.just = just;
        self.said.set(0);
        self.saying.set(false);
        self.turn += 1;
    }

    /// A click on it: the next line now, and from the first again once all were said.
    pub(crate) fn poke(&mut self, lines: usize) {
        if self.saying.replace(false) { self.said.set(self.said.get() + 1) }
        if self.said.get() >= lines { self.said.set(0) }
        self.turn += 1;
    }

    /// Whether it has a line of `lines` left to say.
    pub(crate) fn calls(&self, lines: usize) -> bool {
        self.said.get() < lines
    }

    /// Which line is on show in a drawing, told whether one is due in it (`on`): the next not yet said, and it counts
    /// as said in the first drawing after it.
    pub(crate) fn speaks(&self) -> impl Fn(bool, usize) -> Option<usize> + 'static {
        let (said, saying) = (self.said.clone(), self.saying.clone());
        move |on, lines| {
            if on {
                saying.set(said.get() < lines);
                return saying.get().then(|| said.get());
            }
            if saying.replace(false) { said.set(said.get() + 1) }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Facts, Just, Line, Pet, Then, of_itself, of_library, of_manuscript, of_paper};
    use crate::app::{ChatItem, Page, Talk};
    use wisp_core::model::Paper;

    fn asked(text: &str) -> ChatItem {
        ChatItem::User { text: text.into(), images: vec![], prompt: String::new(), files: vec![] }
    }

    fn tool(call: &str, failed: bool) -> ChatItem {
        ChatItem::Tool { call: call.into(), result: Some((String::new(), failed)), images: vec![] }
    }

    #[test]
    fn it_looks_back_at_the_answer_just_given() {
        // Nothing to look back at before a question was answered.
        assert_eq!(Just::of(&[]), None);
        assert_eq!(Just::of(&[asked("问")]), None);
        assert_eq!(Just::of(&[asked("问"), ChatItem::Answer(" ".into())]), None);
        // Only the calls of the last question count, by what they were.
        let talk = [
            asked("一"), tool("检索全文：root hair", false), ChatItem::Answer("答".into()),
            asked("二"), tool("检索全文：auxin", false), tool("搜索网页：auxin", true), tool("读取文献：P1", false), ChatItem::Answer(String::new()), tool("改写段落：Methods", false), ChatItem::Answer("答".into()),
        ];
        let just = Just::of(&talk).unwrap();
        assert_eq!(just, Just { searches: 2, reads: 1, changes: 1, others: 0, failed: 1 });
        assert_eq!(just.told(), "检索了 2 次、读了 1 次、改了 1 次");
        let line = just.line(Talk::Library);
        assert!(line.text.contains("检索了 2 次") && line.text.contains("有 1 步没成"), "{}", line.text);
        assert!(matches!(line.then, Some(Then::Ask(_))));
        // Where the manuscript was written, it points at what changed and offers nothing to ask.
        assert_eq!(just.line(Talk::Write).then, None);
        // An answer without a call says so, and offers to check it.
        let plain = Just::of(&[asked("问"), ChatItem::Answer("答".into())]).unwrap();
        assert_eq!(plain, Just::default());
        assert!(plain.line(Talk::Paper).text.contains("没有翻文献"));
    }

    fn paper(reading: &str, fulltext: &str, tags: &[&str], added_at: &str) -> Paper {
        Paper { reading: reading.into(), fulltext: fulltext.into(), tags: tags.iter().map(|tag| tag.to_string()).collect(), added_at: added_at.into(), ..Paper::default() }
    }

    #[test]
    fn a_library_is_counted_as_the_sidebar_counts_it() {
        let now = wisp_core::time::millis("2026-12-01T00:00:00Z");
        let mut papers = vec![
            paper("unread", "stored", &["a"], "2026-11-28T00:00:00Z"),
            paper("read", "missing", &[], "2026-11-29T00:00:00Z"),
            paper("skimmed", "linked", &[], "2026-01-01T00:00:00Z"),
            paper("unread", "textless", &[], "2026-01-01T00:00:00Z"),
        ];
        // One judged irrelevant is out of sight, and out of the count.
        papers.push(Paper { screening: "irrelevant".into(), ..paper("unread", "missing", &[], "2026-11-30T00:00:00Z") });
        assert_eq!(Facts::of(&papers, 3, now), Facts { papers: 4, unread: 2, read: 1, week: 2, week_unread: 1, waiting: 3, no_pdf: 2, untagged: 3 });
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn what_it_says_of_a_library_is_what_waits_there() {
        let facts = Facts { papers: 40, unread: 9, read: 12, week: 5, week_unread: 4, waiting: 7, no_pdf: 3, untagged: 30 };
        // What was just done first, then what waits; never more than four.
        let lines = of_library(&facts, Some(Just::default()), false);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].text.contains("刚才"));
        assert_eq!((lines[1].text.as_str(), &lines[1].then), ("筛选里还有 7 篇等你判断。点这里去看一轮。", &Some(Then::Go(Page::Screen))));
        assert_eq!(lines[2].text, "这周新加了 5 篇，4 篇还没读。要我挑出最值得先读的吗？");
        assert_eq!(lines[3].text, "有 3 篇还没有 PDF。要我去找开放全文吗？");
        // Without news of the week it is the unread ones; a few papers without a tag are not worth a line.
        let lines = of_library(&Facts { week: 0, week_unread: 0, waiting: 0, no_pdf: 0, untagged: 4, ..facts }, None, false);
        assert_eq!(texts(&lines), ["你精读了 12 篇，还有 9 篇没读。要我挑出最值得先读的吗？"]);
        assert_eq!(lines[0].then, Some(Then::Ask("我还没读的文献里，哪几篇最值得先读？为什么？".into())));
        let lines = of_library(&Facts { papers: 40, untagged: 30, ..Facts::default() }, None, false);
        assert_eq!(texts(&lines), ["有 30 篇还没有标签。要我按主题打上吗？"]);
        // With nothing waiting it says that, once; an empty library is told where to begin.
        assert_eq!(texts(&of_library(&Facts { papers: 12, read: 12, ..Facts::default() }, None, false)), ["这 12 篇都读过、理好了。想看看它们的结论哪里互相支持、哪里有出入吗？"]);
        assert_eq!(of_library(&Facts::default(), None, false)[0].then, Some(Then::Go(Page::Sources)));
        assert_eq!(of_library(&Facts { waiting: 2, ..Facts::default() }, None, false).len(), 1);
        // A conversation that is no library yet has only its own answers to look back at.
        assert!(of_library(&facts, None, true).is_empty());
        assert_eq!(of_library(&facts, Some(Just::default()), true).len(), 1);
    }

    #[test]
    fn what_it_says_of_a_paper_and_of_a_manuscript() {
        let unread = paper("unread", "missing", &[], "");
        assert_eq!(texts(&of_paper(&unread, 1, None)), ["这篇还没有全文，我能看到的只有题录和摘要。", "这篇还标着未读。要不要先听我用三句话讲讲？"]);
        let read = Paper { notes: String::new(), ..paper("read", "stored", &[], "") };
        assert_eq!(of_paper(&read, 1, None)[0].then, Some(Then::Ask("这篇文献的研究问题、方法和主要结论是什么？".into())));
        let noted = Paper { notes: "要点".into(), ..read.clone() };
        assert_eq!(texts(&of_paper(&noted, 1, None)), ["这篇你记过笔记了。想看看作者的结论站不站得住吗？"]);
        assert_eq!(texts(&of_paper(&noted, 3, None)), ["这 3 篇并排着。要我用一张表对比它们吗？"]);
        assert_eq!(texts(&of_manuscript("综述", 6, 2, None)), ["《综述》还有 2 节空着。先写哪一节？"]);
        assert!(matches!(of_manuscript("综述", 6, 0, None)[0].then, Some(Then::Ask(_))));
        assert!(of_manuscript("综述", 0, 0, None).is_empty());
    }

    #[test]
    fn it_says_who_made_it_where_nothing_else_does() {
        let [one, two, family] = crate::mascot::blinked();
        // Named either way round, in whatever case, it has nothing to add.
        for named in [format!("{one}-{two} {family}").to_uppercase(), format!("{family}{one}{two}")] { assert_eq!(of_itself(&["版本 1".into(), format!("开发者：{named}")]), None) }
        for about in [vec![], vec!["版本 1".to_string()], vec!["版本 1".to_string(), "开发者：".to_string()]] { assert!(of_itself(&about).unwrap().contains(&format!("{family}{one}{two}"))) }
    }

    #[test]
    fn a_line_is_said_once() {
        let mut pet = Pet::default();
        let speaks = pet.speaks();
        // A line on show stays the same line in every drawing, and counts as said in the first drawing after it.
        assert!(pet.calls(2));
        assert_eq!([speaks(false, 2), speaks(true, 2), speaks(true, 2), speaks(false, 2), speaks(false, 2)], [None, Some(0), Some(0), None, None]);
        assert_eq!([speaks(true, 2), speaks(false, 2)], [Some(1), None]);
        // Then it has said what it had, round after round.
        assert!(!pet.calls(2));
        assert_eq!([speaks(true, 2), speaks(false, 2), speaks(true, 2)], [None, None, None]);
        // A click has it begin again from the first; a click while a line is on show is the next one.
        let turn = pet.turn;
        pet.poke(2);
        assert_eq!((pet.turn, pet.calls(2), speaks(true, 2)), (turn + 1, true, Some(0)));
        pet.poke(2);
        assert_eq!(speaks(true, 2), Some(1));
        pet.poke(2);
        assert_eq!(speaks(true, 2), Some(0));
        // An answer is news: it begins with it.
        pet.begin(Some(Just::default()));
        assert_eq!((pet.just, speaks(true, 3)), (Some(Just::default()), Some(0)));
    }
}
