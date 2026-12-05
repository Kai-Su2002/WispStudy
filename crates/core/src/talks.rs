//! The conversations of every library on the shelf as one list, for the assistant's page of the home side: each
//! library's latest, and those that say the words looked for. A conversation found by what was said in it comes
//! with the place (`SaidAt`): the thing asked or answered that holds the words, and the words about them on one
//! line, so the list can show them and the conversation can be opened there. A library is read from its folder on
//! a connection of its own; nothing is written.
//!
//! And one conversation as it was said (`read`, the tool `read_conversation`), for an agent outside the window that is
//! to go on from it: it reads the papers and their texts through the other tools, and only what was said about them is
//! nowhere else.

use crate::ai::{self, Said, Source};
use crate::libraries::LibraryInfo;
use crate::mention::{self, Named};
use crate::store::{ConversationInfo, Store};
use anyhow::{Result, bail};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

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

/// How much of a conversation `read` gives when not told, and the least and most it can be told: characters of what was
/// said (questions, answers, the lines of the tools), which is what a caller's model then has to read.
pub const READ_CHARS: usize = 20_000;
pub const READ_MIN: usize = 1_000;
pub const READ_MAX: usize = 100_000;

fn length(said: &Said) -> usize {
    match said {
        Said::User { text, .. } | Said::Answer { text } => text.chars().count(),
        Said::Tool { call, result, .. } => call.chars().count() + result.chars().count(),
    }
}

/// What a library knows of the things a conversation names, looked up once for all it says.
struct Names<'a> {
    store: &'a Store,
    dir: &'a Path,
    sources: &'a [Source],
    /// The paper of every citation key, made when the first mention is met.
    keys: Option<mention::Keys>,
    /// The attachments `S1`, `S2`, … of the papers cited so far, by their ids.
    attachments: HashMap<String, Vec<String>>,
}

impl Names<'_> {
    /// What `text` cites: the paper, the page and the sentence, each only where the citation says it.
    fn cited(&mut self, text: &str) -> Result<Vec<Value>> {
        let mut out = vec![];
        for citation in ai::citations(text) {
            let mut row = json!({"label": citation.label});
            let source = self.sources.iter().find(|source| source.label.eq_ignore_ascii_case(&citation.label));
            if let Some(source) = source {
                row["paperId"] = json!(source.paper_id);
                if !source.library.is_empty() { row["library"] = json!(source.library) }
            }
            if let Some(n) = citation.file {
                row["file"] = json!(format!("S{n}"));
                if let Some(id) = source.filter(|source| source.library.is_empty()).map(|source| source.paper_id.clone()) && let Some(file) = self.attachment(&id, n)? { row["resourceId"] = json!(file) }
            }
            // No page is no page: never 0.
            if let Some(page) = citation.page.filter(|page| *page > 0) { row["page"] = json!(page) }
            if !citation.quote.is_empty() { row["quote"] = json!(citation.quote) }
            out.push(row);
        }
        Ok(out)
    }

    /// The attachment a paper's `S<n>` is, as the window counts them now.
    fn attachment(&mut self, paper: &str, n: usize) -> Result<Option<String>> {
        if !self.attachments.contains_key(paper) {
            let files = self.store.paper_files(paper)?.into_iter().filter(|f| f.kind != "fulltext" && f.format == "pdf").map(|f| f.id).collect();
            self.attachments.insert(paper.to_string(), files);
        }
        Ok(self.attachments[paper].get(n.wrapping_sub(1)).cloned())
    }

    /// What `text` names with @, each as `mention::readable` writes it there, with the ids it stands for.
    fn mentioned(&mut self, text: &str) -> Result<Vec<Value>> {
        let tokens = mention::tokens(text);
        if tokens.is_empty() { return Ok(vec![]) }
        if self.keys.is_none() {
            let (papers, trash) = (self.store.list_papers()?, self.store.list_trash()?);
            let index = crate::cite::Index::new(&papers, trash.iter().map(|entry| &entry.paper), &self.store.cite_keys()?);
            self.keys = Some(mention::Keys::new(&index, &papers));
        }
        let mut out: Vec<Value> = vec![];
        for token in tokens {
            let mut row = json!({"text": mention::readable(&text[token.range.clone()])});
            match token.named {
                Named::Other { kind: mention::FIGURE, value } => {
                    let Some(figure) = mention::figure_named(&mention::decode(value)) else { continue };
                    row["kind"] = json!("figure");
                    row["paperId"] = json!(figure.paper);
                    row["resourceId"] = json!(figure.file);
                }
                Named::Other { kind, value } if mention::KINDS.contains(&kind) => {
                    row["kind"] = json!(kind);
                    row["id"] = json!(mention::decode(value));
                }
                named => {
                    row["kind"] = json!("paper");
                    if let Some(id) = self.keys.as_ref().and_then(|keys| keys.paper(&named)) { row["paperId"] = json!(id) }
                }
            }
            if !out.contains(&row) { out.push(row) }
        }
        Ok(out)
    }

    /// A file that went with a question: by its path in the library's folder when it is there (a long text pasted,
    /// which `read_text_file` reads by it), else by the path it was handed in from.
    fn file(&self, entry: &str) -> Value {
        let path = crate::pasted::resolve(self.dir, entry);
        let inside = path.strip_prefix(self.dir).ok().map(|rest| rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/"));
        let mut row = json!({"path": inside.clone().unwrap_or_else(|| entry.to_string()), "inLibrary": inside.is_some()});
        if !path.is_file() { row["missing"] = json!(true) }
        row
    }

    /// The thing said as a row, with at most `room` characters of its text.
    fn row(&mut self, conversation: &str, question: usize, said: &Said, room: usize) -> Result<Value> {
        let cut = |text: &str| -> (String, usize) {
            let count = text.chars().count();
            if count <= room { (text.to_string(), 0) } else { (text.chars().take(room).collect(), count - room) }
        };
        let mut row = match said {
            Said::User { text, images, files, .. } => {
                let (kept, left) = cut(text);
                let mut row = json!({"role": "user", "text": mention::readable(&kept)});
                if left > 0 { row["cutChars"] = json!(left) }
                let (cited, named) = (self.cited(&kept)?, self.mentioned(&kept)?);
                if !cited.is_empty() { row["citations"] = json!(cited) }
                if !named.is_empty() { row["mentions"] = json!(named) }
                if !images.is_empty() {
                    row["images"] = images.iter().map(|id| Ok(match self.store.conversation_image_info(conversation, id)? {
                        Some((media_type, bytes)) => json!({"id": id, "mediaType": media_type, "bytes": bytes}),
                        None => json!({"id": id, "missing": true}),
                    })).collect::<Result<Vec<Value>>>()?.into();
                }
                if !files.is_empty() { row["files"] = files.iter().map(|entry| self.file(entry)).collect::<Vec<_>>().into() }
                row
            }
            Said::Answer { text } => {
                let (kept, left) = cut(text);
                let mut row = json!({"role": "assistant", "text": kept});
                if left > 0 { row["cutChars"] = json!(left) }
                let cited = self.cited(&kept)?;
                if !cited.is_empty() { row["citations"] = json!(cited) }
                row
            }
            // What the window wrote of it: which tool, on what, and a line of what came back. One stopped has no result.
            Said::Tool { call, result, failed, .. } => {
                let mut row = json!({"role": "tool", "call": call});
                if !result.is_empty() { row["result"] = json!(result) }
                if *failed { row["failed"] = json!(true) }
                row
            }
        };
        row["question"] = json!(question);
        Ok(row)
    }
}

/// What a conversation is about, as it is kept under: nothing is the library, a manuscript's id that manuscript, else the
/// paper, or several read side by side (their ids with `+` between).
fn about(store: &Store, kept: &str) -> Result<Value> {
    if kept.is_empty() { return Ok(json!({"kind": "library"})) }
    if let Some((title, removed)) = store.db.query_row("SELECT title, removed_at <> '' FROM manuscripts WHERE id = ?1", [kept], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).optional()? {
        let mut row = json!({"kind": "manuscript", "manuscriptId": kept, "title": title});
        if removed { row["missing"] = json!(true) }
        return Ok(row);
    }
    let papers: Vec<Value> = kept.split('+').map(|id| match store.get_paper(id) {
        Ok(paper) => json!({"paperId": paper.id, "title": paper.title}),
        Err(_) => json!({"paperId": id, "missing": true}),
    }).collect();
    Ok(json!({"kind": "paper", "papers": papers}))
}

/// The conversation `id` of the library `info` as it was said: the questions `wanted` (one-based, as
/// `notes::sources` counts them; none is all of them) with their answers, at most `most` characters of them. What does
/// not fit is named in `omitted`, never left out in silence: of a conversation asked for whole the latest questions are
/// kept, since going on from it begins there, and of questions asked for by number the first. A question is given with
/// the whole of its answer; one longer than `most` by itself loses the lines of its tools, then the end of its text.
pub fn read(store: &Store, info: &LibraryInfo, id: &str, wanted: &[usize], most: usize) -> Result<Value> {
    let (Some(listed), Some(conversation)) = (store.conversation_info(id)?, store.conversation(id)?) else {
        bail!("文献库「{}」里没有这次对话：{id}。对话只在它所在的文献库里，换一个文献库时用 library 指定；list_note_sources 列出一个文献库或一篇文献的对话 ID。", info.name)
    };
    let transcript = &conversation.transcript;
    if transcript.items.is_empty() && listed.questions > 0 { bail!("这次对话的内容读不出来，可能是更新版本的 Wisp Study 保存的。") }
    // A question and what came after it, until the next.
    let mut turns: Vec<Vec<&Said>> = vec![];
    for item in &transcript.items {
        // Counted by the questions, as `notes::sources` does: something said before the first is the first's.
        let begun = turns.last().is_some_and(|turn| turn.iter().any(|said| matches!(said, Said::User { .. })));
        if turns.is_empty() || (begun && matches!(item, Said::User { .. })) { turns.push(vec![]) }
        if let Some(turn) = turns.last_mut() { turn.push(item) }
    }
    let count = turns.len();
    if let Some(out) = wanted.iter().find(|n| **n == 0 || **n > count) { bail!("这次对话有 {count} 个问题，没有第 {out} 个。") }
    let asked: Vec<usize> = (1..=count).filter(|n| wanted.is_empty() || wanted.contains(n)).collect();
    let (mut given, mut used): (Vec<usize>, usize) = (vec![], 0);
    let order: Vec<usize> = if wanted.is_empty() { asked.iter().rev().copied().collect() } else { asked.clone() };
    for n in order {
        let long: usize = turns[n - 1].iter().map(|said| length(said)).sum();
        if !given.is_empty() && used + long > most { break }
        used += long;
        given.push(n);
    }
    given.sort_unstable();
    let omitted: Vec<usize> = asked.iter().copied().filter(|n| !given.contains(n)).collect();

    let mut names = Names { store, dir: &info.dir, sources: &transcript.sources, keys: None, attachments: HashMap::new() };
    let (mut messages, mut left, mut tools_omitted) = (vec![], if used > most { most } else { usize::MAX }, 0);
    let mut labels: HashSet<String> = HashSet::new();
    for &n in &given {
        for said in &turns[n - 1] {
            // Only a question too long by itself is cut, and it is then the only one given.
            if used > most && matches!(said, Said::Tool { .. }) {
                tools_omitted += 1;
                continue;
            }
            let row = names.row(&conversation.id, n, said, left)?;
            if left != usize::MAX { left = left.saturating_sub(length(said)) }
            for key in ["text", "call"] { labels.extend(row[key].as_str().map(ai::labels_in).unwrap_or_default()) }
            messages.push(row);
        }
    }
    let cut: usize = messages.iter().filter_map(|row| row["cutChars"].as_u64()).sum::<u64>() as usize;
    // The papers the labels of these messages stand for, and no others.
    let sources: Vec<&Source> = transcript.sources.iter().filter(|source| labels.contains(&source.label.to_ascii_uppercase())).collect();
    let mut out = json!({
        "id": conversation.id, "title": listed.title, "library": {"id": info.id, "name": info.name}, "about": about(store, &conversation.paper_id)?,
        "createdAt": conversation.created_at, "updatedAt": conversation.updated_at,
        "questions": count, "messages": messages, "sources": sources, "omitted": omitted,
    });
    let mut notes = vec![];
    if !omitted.is_empty() { notes.push(format!("篇幅所限，没有返回 omitted 里的 {} 个问题和它们的回答；要读时把序号填进 questions，或调大 maxChars。", omitted.len())) }
    if tools_omitted > 0 { notes.push(format!("这个问题的问答超过了 maxChars，省去了 {tools_omitted} 条工具调用记录。")) }
    if cut > 0 { notes.push(format!("文字截去了末尾共 {cut} 字（见各条的 cutChars）；调大 maxChars（最大 {READ_MAX}）可以读全。")) }
    if !notes.is_empty() { out["note"] = json!(notes.concat()) }
    Ok(out)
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

    fn asked(text: &str) -> Said {
        Said::User { text: text.into(), images: vec![], files: vec![], prompt: String::new() }
    }

    fn kept(store: &mut Store, about: &str, items: Vec<Said>, sources: Vec<Source>) -> String {
        let mut conversation = Conversation { paper_id: about.into(), transcript: Transcript { items, sources, compacted: None }, ..Default::default() };
        store.save_conversation(&mut conversation).unwrap();
        conversation.id
    }

    #[test]
    fn a_conversation_is_read_as_it_was_said() {
        let info = library("read", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let paper = store.add_paper(Paper { title: "Root hairs".into(), authors: "Zhang, Wei".into(), year: Some(2024), ..Default::default() }).unwrap();
        let supplement = info.dir.join("s1.pdf");
        std::fs::write(&supplement, "%PDF-1.4").unwrap();
        let supplement = store.import_file(&paper.id, &supplement, "supplement").unwrap();
        let pasted = crate::pasted::save(&info.dir, "a long log").unwrap();
        let sources = vec![
            Source { label: "P1".into(), paper_id: paper.id.clone(), title: "Root hairs".into(), ..Default::default() },
            Source { label: "P2".into(), paper_id: "P-there".into(), title: "Leaves".into(), library: "L-other".into(), library_name: "叶".into() },
            Source { label: "P3".into(), paper_id: "P-unnamed".into(), title: "Not named".into(), library: "L-other".into(), library_name: "叶".into() },
        ];
        let id = kept(&mut store, &paper.id, vec![
            Said::User { text: "[P1 p.2 \"Hairs grow.\"]\n[@Zhang2024] 的这句怎么看？".into(), images: vec!["I1".into(), "I2".into()], files: vec![pasted.relative.clone(), "/elsewhere/draft.docx".into()], prompt: "发给模型的话".into() },
            Said::Tool { call: "检索全文：root hair".into(), result: "3 条结果".into(), failed: false, images: vec![] },
            Said::Tool { call: "阅读全文：P2".into(), result: "没有保存全文".into(), failed: true, images: vec![] },
            Said::Answer { text: "它们会长 [P1 p.5 \"They elongate.\"]，补充材料也说 [P1 S1 p.4]，另见 [P2] 和 [P1 p.0]、[P9]。".into() },
            asked("那叶子呢？"),
            Said::Answer { text: "没有提到。".into() },
        ], sources);
        store.save_conversation_image(&id, "I1", "image/png", &[1, 2, 3]).unwrap();
        let got = read(&store, &info, &id, &[], READ_CHARS).unwrap();
        assert_eq!((got["id"].as_str(), got["library"]["id"].as_str(), got["questions"].as_u64()), (Some(id.as_str()), Some("L-read"), Some(2)));
        assert_eq!(got["about"], json!({"kind": "paper", "papers": [{"paperId": paper.id, "title": "Root hairs"}]}));
        assert!(got["title"].as_str().unwrap().contains("怎么看"));
        let messages = got["messages"].as_array().unwrap();
        assert_eq!(messages.iter().map(|m| (m["role"].as_str().unwrap(), m["question"].as_u64().unwrap())).collect::<Vec<_>>(), [("user", 1), ("tool", 1), ("tool", 1), ("assistant", 1), ("user", 2), ("assistant", 2)]);
        // The question: as it reads, the passage it was about, the paper it names, and what went with it, by where it is.
        let question = &messages[0];
        assert!(question["text"].as_str().unwrap().ends_with("@Zhang2024 的这句怎么看？"), "{question}");
        assert_eq!(question["citations"], json!([{"label": "P1", "paperId": paper.id, "page": 2, "quote": "Hairs grow."}]));
        assert_eq!(question["mentions"], json!([{"text": "@Zhang2024", "kind": "paper", "paperId": paper.id}]));
        assert_eq!(question["images"], json!([{"id": "I1", "mediaType": "image/png", "bytes": 3}, {"id": "I2", "missing": true}]));
        assert_eq!(question["files"], json!([{"path": pasted.relative, "inLibrary": true}, {"path": "/elsewhere/draft.docx", "inLibrary": false, "missing": true}]));
        assert!(!got.to_string().contains("发给模型的话"));
        // What the tools did is a record.
        assert_eq!(messages[1], json!({"role": "tool", "question": 1, "call": "检索全文：root hair", "result": "3 条结果"}));
        assert_eq!(messages[2]["failed"], true);
        // The answer's citations, each with what it says and nothing it does not.
        assert_eq!(messages[3]["citations"], json!([
            {"label": "P1", "paperId": paper.id, "page": 5, "quote": "They elongate."},
            {"label": "P1", "paperId": paper.id, "file": "S1", "resourceId": supplement.id, "page": 4},
            {"label": "P2", "paperId": "P-there", "library": "L-other"},
            {"label": "P1", "paperId": paper.id},
            {"label": "P9"},
        ]));
        assert!(messages[5].get("citations").is_none() && messages[4].get("images").is_none());
        // The papers it names, not every one the conversation knew.
        assert_eq!(got["sources"].as_array().unwrap().iter().map(|s| (s["label"].as_str().unwrap(), s["libraryName"].as_str())).collect::<Vec<_>>(), [("P1", None), ("P2", Some("叶"))]);
        assert!(got["omitted"] == json!([]) && got.get("note").is_none());
        // What went with it was not copied anywhere, and the conversation is as it was.
        assert_eq!(std::fs::read_dir(info.dir.join(crate::pasted::FOLDER)).unwrap().count(), 1);
        assert_eq!(store.conversation(&id).unwrap().unwrap().transcript.items.len(), 6);
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn a_long_conversation_is_given_in_part_and_says_so() {
        let info = library("long", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let long = |c: &str| c.repeat(600);
        let items = (1..=4).flat_map(|n| [asked(&format!("第 {n} 问")), Said::Answer { text: long("答") }]).collect();
        let id = kept(&mut store, "", items, vec![]);
        let numbers = |got: &Value| got["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").map(|m| m["question"].as_u64().unwrap()).collect::<Vec<_>>();
        // Whole, it is the latest questions that stay, in the order they were asked, and the rest are named.
        let got = read(&store, &info, &id, &[], 1300).unwrap();
        assert_eq!((numbers(&got), got["omitted"].clone(), got["questions"].as_u64(), got["about"]["kind"].as_str()), (vec![3, 4], json!([1, 2]), Some(4), Some("library")));
        assert!(got["note"].as_str().unwrap().contains("omitted"));
        // The numbers of `omitted`, as they are, read the rest; of those asked for, the first stay.
        let rest = read(&store, &info, &id, &[1, 2], 1300).unwrap();
        assert!(numbers(&rest) == [1, 2] && rest["omitted"] == json!([]) && rest.get("note").is_none());
        assert_eq!((numbers(&read(&store, &info, &id, &[4, 1, 3], 1300).unwrap()), read(&store, &info, &id, &[4, 1, 3], 1300).unwrap()["omitted"].clone()), (vec![1, 3], json!([4])));
        // One question longer than that by itself: its tools' lines go, then the end of its text, and both are counted.
        let one = kept(&mut store, "", vec![asked("问"), Said::Tool { call: "检索全文".into(), result: String::new(), failed: false, images: vec![] }, Said::Answer { text: long("甲") }, Said::Answer { text: long("乙") }], vec![]);
        let cut = read(&store, &info, &one, &[], 1000).unwrap();
        let messages = cut["messages"].as_array().unwrap();
        assert_eq!(messages.iter().map(|m| m["text"].as_str().unwrap().chars().count()).collect::<Vec<_>>(), [1, 600, 399]);
        assert_eq!((messages[1].get("cutChars"), messages[2]["cutChars"].as_u64()), (None, Some(201)));
        assert!(cut["note"].as_str().unwrap().contains("1 条工具调用") && cut["note"].as_str().unwrap().contains("201"));
        assert_eq!(read(&store, &info, &one, &[], 2000).unwrap()["messages"].as_array().unwrap().len(), 4);
        // A number the conversation does not have.
        for out in [0, 5] { assert!(read(&store, &info, &id, &[out], 1300).unwrap_err().to_string().contains("4 个问题")) }
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn what_a_conversation_is_about_and_one_that_cannot_be_read() {
        let info = library("about", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let first = store.add_paper(Paper { title: "One".into(), ..Default::default() }).unwrap();
        // Several papers side by side, one of them gone since.
        let beside = kept(&mut store, &format!("{}+P-gone", first.id), vec![asked("比较这两篇")], vec![]);
        assert_eq!(read(&store, &info, &beside, &[], READ_CHARS).unwrap()["about"], json!({"kind": "paper", "papers": [{"paperId": first.id, "title": "One"}, {"paperId": "P-gone", "missing": true}]}));
        let manuscript = store.create_manuscript("稿件", "zh").unwrap();
        let writing = kept(&mut store, &manuscript.id, vec![asked("写引言")], vec![]);
        assert_eq!(read(&store, &info, &writing, &[], READ_CHARS).unwrap()["about"], json!({"kind": "manuscript", "manuscriptId": manuscript.id, "title": "稿件"}));
        // One no build here can read is said, not given as empty.
        store.db.execute("UPDATE conversations SET body = '{\"items\":[{\"kind\":\"later\"}]}' WHERE id = ?1", [&writing]).unwrap();
        assert!(read(&store, &info, &writing, &[], READ_CHARS).unwrap_err().to_string().contains("读不出来"));
        assert!(read(&store, &info, "C-none", &[], READ_CHARS).unwrap_err().to_string().contains("没有这次对话"));
        std::fs::remove_dir_all(info.dir).ok();
    }
}
