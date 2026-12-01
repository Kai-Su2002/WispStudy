//! The conversations of every library on the shelf as one list, for the assistant's page of the home side: each
//! library's latest, and those that say the words looked for. A conversation found by what was said in it comes
//! with the place (`SaidAt`): the thing asked or answered that holds the words, and the words about them on one
//! line, so the list can show them and the conversation can be opened there. A library is read from its folder on
//! a connection of its own; nothing is written.

use crate::libraries::LibraryInfo;
use crate::store::{ConversationInfo, Store};
use anyhow::Result;
use std::ops::Range;

/// How far before the first word found an excerpt begins, and how long it is at most, in columns (a Chinese
/// letter is two): a line of a list, which cuts what its width does not hold.
const BEFORE: usize = 24;
const EXCERPT: usize = 240;

/// Where a conversation says the words looked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaidAt {
    /// Its place among the conversation's items (`ai::Transcript::items`).
    pub item: usize,
    /// It was answered, not asked.
    pub answer: bool,
    /// The words about the first one found, on one line, `…` where it was cut.
    pub excerpt: String,
    /// The words found, as ranges of `excerpt`, in its order and apart.
    pub marks: Vec<Range<usize>>,
}

/// The words of a search: apart by spaces, Latin letters in lower case (they are found in any case).
pub fn words(typed: &str) -> Vec<String> {
    typed.split_whitespace().map(str::to_ascii_lowercase).collect()
}

/// How many of `words` (as `words` gives them) `text` holds.
pub fn holds(text: &str, words: &[String]) -> usize {
    let text = text.to_ascii_lowercase();
    words.iter().filter(|word| text.contains(word.as_str())).count()
}

fn columns(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

/// One line of `text` about the first of `words` in it: from a little before that word (at the start of a word,
/// where one begins near), `…` where the text was cut, and where the words stand in the line. A text that holds
/// none of them gives its beginning.
pub fn excerpt(text: &str, words: &[String]) -> (String, Vec<Range<usize>>) {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Lower case of Latin letters alone keeps every byte where it was.
    let lower = line.to_ascii_lowercase();
    let first = words.iter().filter(|word| !word.is_empty()).filter_map(|word| lower.find(word.as_str())).min();
    let mut start = first.unwrap_or(0);
    let mut room = BEFORE;
    while start > 0 {
        let Some(c) = line[..start].chars().next_back() else { break };
        if columns(c) > room { break }
        room -= columns(c);
        start -= c.len_utf8();
    }
    if start > 0 && let Some(space) = line[start..first.unwrap_or(start)].find(' ') { start += space + 1 }
    let (mut end, mut room) = (start, EXCERPT);
    for c in line[start..].chars() {
        if columns(c) > room { break }
        room -= columns(c);
        end += c.len_utf8();
    }
    let lead = if start > 0 { "…" } else { "" };
    let shown = format!("{lead}{}{}", &line[start..end], if end < line.len() { "…" } else { "" });
    let mut marks: Vec<Range<usize>> = vec![];
    for word in words.iter().filter(|word| !word.is_empty()) {
        let mut from = start;
        while let Some(at) = lower[from..end].find(word.as_str()) {
            let found = from + at..from + at + word.len();
            from = found.end;
            marks.push(found.start - start + lead.len()..found.end - start + lead.len());
        }
    }
    marks.sort_by_key(|mark| (mark.start, mark.end));
    // Two words found over one another are one mark.
    let mut apart: Vec<Range<usize>> = vec![];
    for mark in marks {
        match apart.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => apart.push(mark),
        }
    }
    (shown, apart)
}

/// The place a thing said is: `text` as it was kept, read as it is shown (an answer without its Markdown, a
/// question with the things it names by their names and its quoted passages without their marks).
pub fn said_at(item: usize, answer: bool, text: &str, words: &[String]) -> SaidAt {
    let shown = if answer { crate::markdown::plain(text) } else { crate::mention::readable(text).lines().map(|line| line.strip_prefix("> ").unwrap_or(line)).collect::<Vec<_>>().join("\n") };
    let (excerpt, marks) = excerpt(&shown, words);
    SaidAt { item, answer, excerpt, marks }
}

/// A conversation of a library on the shelf, as the list across them shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    /// The library it is in (or the conversation not yet made one): its id and name.
    pub library: String,
    pub library_name: String,
    pub info: ConversationInfo,
    /// Where it says the words looked for: none in a list of the latest, and for one found by its name or its
    /// paper's title alone.
    pub said: Option<SaidAt>,
}

impl Talk {
    fn of(info: &LibraryInfo, conversation: ConversationInfo, said: Option<SaidAt>) -> Talk {
        Talk { library: info.id.clone(), library_name: info.name.clone(), info: conversation, said }
    }
}

/// The latest conversations of the library `info`, at most `most`: the library's own and those with a paper still
/// in it (`Store::list_all_conversations`, what its 历史 lists under 全部对话).
pub fn latest(info: &LibraryInfo, most: usize) -> Result<Vec<Talk>> {
    let store = Store::open(&info.dir)?;
    Ok(store.list_all_conversations()?.into_iter().take(most).map(|conversation| Talk::of(info, conversation, None)).collect())
}

/// The conversations of `info` that say every word of `typed`, the latest first, each with where it says them
/// (`Store::conversations_saying`). Of a library, those `latest` would list; a conversation not yet made a library
/// is one thing to the person, so it gives one at most, the latest that says the words, whatever it is with (its
/// manuscript too).
pub fn saying(info: &LibraryInfo, typed: &str) -> Result<Vec<Talk>> {
    let store = Store::open(&info.dir)?;
    let mut found = store.conversations_saying(typed)?;
    if found.is_empty() { return Ok(vec![]) }
    let listed = if info.draft { store.list_every_conversation()? } else { store.list_all_conversations()? };
    let talks = listed.into_iter().filter_map(|conversation| found.remove(&conversation.id).map(|said| Talk::of(info, conversation, said)));
    Ok(if info.draft { talks.take(1).collect() } else { talks.collect() })
}

/// One list of several libraries', the latest first, at most `most`; of two spoken in at the same moment, the one
/// of the library earlier in `lists` goes first.
pub fn merged(lists: Vec<Vec<Talk>>, most: usize) -> Vec<Talk> {
    let mut all: Vec<Talk> = lists.into_iter().flatten().collect();
    all.sort_by(|a, b| b.info.updated_at.cmp(&a.info.updated_at));
    all.truncate(most);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{Said, Transcript};
    use crate::model::Paper;
    use crate::store::Conversation;

    fn looked(typed: &str) -> Vec<String> {
        words(typed)
    }

    #[test]
    fn an_excerpt_is_one_line_about_the_first_word_found() {
        // Short enough: all of it, the lines joined, every word marked in any case.
        let (line, marks) = excerpt("Auxin moves\n\ndown the root.\nAUXIN again", &looked("auxin root"));
        assert_eq!(line, "Auxin moves down the root. AUXIN again");
        assert_eq!(marks.iter().map(|mark| &line[mark.clone()]).collect::<Vec<_>>(), ["Auxin", "root", "AUXIN"]);
        // Far into a long text: cut before it at the start of a word, and after it.
        let long = format!("{} the PIN1 carrier matters {}", "word ".repeat(40), "tail ".repeat(80));
        let (line, marks) = excerpt(&long, &looked("pin1"));
        assert!(line.starts_with("…word ") && line.ends_with('…'), "{line}");
        assert_eq!(&line[marks[0].clone()], "PIN1");
        assert!(line.find("PIN1").unwrap() < 40 && line.chars().count() <= EXCERPT + 2, "{line}");
        // Chinese: a letter is two columns, and a cut is never inside one.
        let chinese = format!("{}生长素在根毛里的运输{}", "前文".repeat(30), "后文".repeat(90));
        let (line, marks) = excerpt(&chinese, &looked("生长素 运输"));
        assert!(line.starts_with('…') && line.ends_with('…'));
        assert_eq!(marks.iter().map(|mark| &line[mark.clone()]).collect::<Vec<_>>(), ["生长素", "运输"]);
        assert!(line.chars().count() <= EXCERPT / 2 + 2);
        // Words over one another are one mark; a text without them gives its beginning.
        let (line, marks) = excerpt("root hairs", &looked("root roo oot"));
        assert_eq!((marks.len(), marks[0].clone()), (1, 0..4), "{line}");
        let (line, marks) = excerpt("nothing of it here", &looked("auxin"));
        assert_eq!((line.as_str(), marks.len()), ("nothing of it here", 0));
        assert_eq!(excerpt("", &looked("auxin")).0, "");
    }

    #[test]
    fn what_was_said_is_read_as_it_is_shown() {
        // An answer without its Markdown.
        let said = said_at(2, true, "## Findings\n\n- **Auxin** is carried by `PIN1`.", &looked("auxin pin1"));
        assert_eq!((said.item, said.answer), (2, true));
        assert_eq!(said.marks.iter().map(|mark| &said.excerpt[mark.clone()]).collect::<Vec<_>>(), ["Auxin", "PIN1"]);
        assert!(!said.excerpt.contains('*') && !said.excerpt.contains('`') && !said.excerpt.contains('#'), "{}", said.excerpt);
        // A question's quoted passage without its marks.
        let said = said_at(0, false, "> the root hair grows\n\nwhy does it grow?", &looked("grows"));
        assert_eq!(said.excerpt, "the root hair grows why does it grow?");
        assert!(!said.answer);
        assert_eq!(holds("The Root HAIR", &looked("root hair leaf")), 2);
    }

    fn library(name: &str, draft: bool) -> LibraryInfo {
        let dir = std::env::temp_dir().join(format!("wisp-test-talks-{name}-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        LibraryInfo { id: format!("L-{name}"), name: name.into(), draft, dir, ..Default::default() }
    }

    fn save(store: &mut Store, about: &str, question: &str, answer: &str, at: &str) -> String {
        let transcript = Transcript { items: vec![Said::User { text: question.into(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: answer.into() }], ..Default::default() };
        let mut conversation = Conversation { paper_id: about.into(), transcript, ..Default::default() };
        store.save_conversation(&mut conversation).unwrap();
        store.set_conversation_time(&conversation.id, at).unwrap();
        conversation.id
    }

    #[test]
    fn the_conversations_of_several_libraries_are_one_list() {
        let (roots, leaves, draft) = (library("roots", false), library("leaves", false), library("draft", true));
        let (first, second, third, beside) = {
            let mut store = Store::open(&roots.dir).unwrap();
            let paper = store.add_paper(Paper { title: "Root hairs".into(), ..Default::default() }).unwrap();
            let first = save(&mut store, "", "what carries auxin?", "PIN1 carries auxin out of the cell", "2026-11-01T08:00:00Z");
            let second = save(&mut store, &paper.id, "how were the hairs measured?", "under a microscope", "2026-11-03T08:00:00Z");
            let mut leaves_store = Store::open(&leaves.dir).unwrap();
            let third = save(&mut leaves_store, "", "stomata and auxin", "they open with light", "2026-11-02T08:00:00Z");
            // A conversation not yet a library: with the library, and beside a manuscript of its own.
            let mut draft_store = Store::open(&draft.dir).unwrap();
            save(&mut draft_store, "", "an idea about cytokinin", "worth a look", "2026-11-04T08:00:00Z");
            let beside = save(&mut draft_store, "M-1", "tighten the abstract on auxin", "done", "2026-11-05T08:00:00Z");
            (first, second, third, beside)
        };
        let shelf = [&roots, &leaves];
        let all = merged(shelf.iter().map(|info| latest(info, 10).unwrap()).collect(), 10);
        assert_eq!(all.iter().map(|talk| (talk.library_name.as_str(), talk.info.id.as_str())).collect::<Vec<_>>(), [("roots", second.as_str()), ("leaves", third.as_str()), ("roots", first.as_str())]);
        assert_eq!(all[0].info.about, "Root hairs");
        assert!(all.iter().all(|talk| talk.said.is_none()));
        // The latest of each, and of them all.
        assert_eq!(latest(&roots, 1).unwrap().len(), 1);
        assert_eq!(merged(shelf.iter().map(|info| latest(info, 10).unwrap()).collect(), 2).len(), 2);
        // Found by what was said, with the place: the answer of the first, the question of the third.
        let found = merged([&roots, &leaves, &draft].iter().map(|info| saying(info, "AUXIN").unwrap()).collect(), 10);
        assert_eq!(found.iter().map(|talk| talk.info.id.as_str()).collect::<Vec<_>>(), [beside.as_str(), third.as_str(), first.as_str()]);
        let said = found[2].said.as_ref().unwrap();
        assert_eq!((said.item, said.answer), (0, false));
        assert_eq!(&said.excerpt[said.marks[0].clone()], "auxin");
        // The one that holds more of the words, where two things said hold some.
        let both = saying(&roots, "pin1 auxin").unwrap();
        assert_eq!((both.len(), both[0].said.as_ref().map(|said| (said.item, said.answer))), (1, Some((1, true))));
        // By the paper's title alone: found, with no place in it; a word of the search that was said has one.
        let titled = saying(&roots, "root").unwrap();
        assert_eq!((titled.len(), titled[0].info.id.as_str(), titled[0].said.is_none()), (1, second.as_str(), true));
        assert_eq!(saying(&roots, "root hairs").unwrap()[0].said.as_ref().map(|said| said.item), Some(0));
        // A conversation not yet a library is one row, the latest that says the words.
        assert_eq!(saying(&draft, "cytokinin").unwrap().len(), 1);
        assert!(saying(&draft, "stomata").unwrap().is_empty() && saying(&roots, "  ").unwrap().is_empty());
        for info in [roots, leaves, draft] { std::fs::remove_dir_all(info.dir).ok(); }
    }
}
