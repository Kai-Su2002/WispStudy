//! What the Word reader makes of a file, and what writing it again does:
//!
//!     cargo run -p wisp_core --example docx -- a.docx                  its paragraphs, headings and comments
//!     cargo run -p wisp_core --example docx -- a.docx same out.docx    written again with nothing changed
//!     cargo run -p wisp_core --example docx -- a.docx edit out.docx    every third paragraph changed, one taken out, one put in, comments added
//!     cargo run -p wisp_core --example docx -- a.docx track out.docx   the same, as tracked changes
//!     cargo run -p wisp_core --example docx -- a.docx before           its paragraphs as they read before its revisions (修订模式's baseline)
//!     cargo run -p wisp_core --example docx -- a.docx revised out.docx as 修订模式 writes it: the file's revisions left open, every
//!                                                                      third paragraph changed since, as tracked changes
//!     cargo run -p wisp_core --example docx -- a.docx guessed out.docx written again with the headings guessed in a file
//!                                                                      without heading styles as the sections' names, as an export does
//!     cargo run -p wisp_core --example docx -- a.docx lines            the lines `read_text_file` reads of it (`wordxml::lines`)
//!
//! In a file without heading styles the listing marks the headings guessed
//! by their look (`?h1` ticked beforehand, `?h2` offered) and why, and the
//! sections the import would make of the ticked ones.

use wisp_core::docx::{self, Note, Options, Role, Wanted};
use wisp_core::manuscript;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else { anyhow::bail!("which file?") };
    let bytes = std::fs::read(path)?;
    if args.get(1).map(String::as_str) == Some("lines") {
        for (n, line) in wisp_core::wordxml::lines(&bytes)?.iter().enumerate() { println!("{:>5}  {line}", n + 1) }
        return Ok(());
    }
    let read = docx::read(&bytes)?;
    let draft = manuscript::from_word(&read, path);
    let Some(mode) = args.get(1) else {
        for (n, para) in read.paragraphs.iter().enumerate() {
            let guess = draft.headings.iter().find(|guess| guess.paragraph == n);
            let what = match (para.title, para.level, guess) {
                (true, _, _) => "title".to_string(),
                (_, Some(level), _) => format!("h{level}"),
                (_, _, Some(guess)) => format!("?h{}", if guess.likely { 1 } else { guess.level.max(2) }),
                _ => String::new(),
            };
            let why = guess.map_or(String::new(), |guess| format!("  ({:?}{})", guess.sign, guess.kind.map_or(String::new(), |kind| format!(", {kind}"))));
            println!("{n:>4} {what:<6}{}{}{why}", if para.bold { "*" } else { "" }, para.text);
        }
        if !draft.headings.is_empty() {
            println!("no heading styles: {} headings guessed, {} ticked; the sections:", draft.headings.len(), draft.headings.iter().filter(|guess| guess.likely).count());
            for section in &draft.sections { println!("  {} [{}{}]: {} paragraphs", section.name, section.kind, if section.bare { ", bare" } else { "" }, section.paragraphs.len()) }
        }
        for comment in &read.comments {
            println!("comment by {} ({}) on paragraph {:?} 「{}」: {}", comment.author, comment.date, comment.paragraph, comment.quote, comment.body.replace('\n', " / "));
        }
        println!("{} paragraphs, {} comments, {} tables, {} pictures{}", read.paragraphs.len(), read.comments.len(), read.tables, read.pictures, if read.tracked { ", tracked changes" } else { "" });
        return Ok(());
    };
    if mode == "before" {
        let before = docx::read(&docx::rejected(&bytes)?)?;
        for (n, para) in before.paragraphs.iter().enumerate() { println!("{n:>4} {}{}", if para.level.is_some() { "# " } else { "" }, para.text) }
        println!("{} paragraphs before the revisions, {} after", before.paragraphs.len(), read.paragraphs.len());
        return Ok(());
    }
    let out = args.get(2).map(String::as_str).unwrap_or("out.docx");
    if mode == "revised" {
        // The baseline is the file before its revisions; the text, after them, with every third paragraph changed since.
        let role = |para: &docx::ReadPara| if para.title { Role::Title } else if para.level.is_some() { Role::Heading } else { Role::Body };
        let before: Vec<Wanted> = docx::read(&docx::rejected(&bytes)?)?.paragraphs.iter().map(|para| Wanted { text: para.text.clone(), role: role(para), ..Default::default() }).collect();
        let mut after: Vec<Wanted> = read.paragraphs.iter().map(|para| Wanted { text: para.text.clone(), role: role(para), ..Default::default() }).collect();
        let bodies: Vec<usize> = (0..after.len()).filter(|n| after[*n].role == Role::Body && after[*n].text.chars().count() > 30).collect();
        for &n in bodies.iter().step_by(3) {
            let text = after[n].text.clone();
            let cut = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(at, _)| at);
            after[n].text = format!("{}（修订模式里加的一句）{}", &text[..cut], &text[cut..]);
        }
        let done = docx::revised(&bytes, &before, &after, &Options { track: true, author: "审阅者".into(), date: "2026-11-29T08:00:00Z".into(), ..Default::default() })?;
        std::fs::write(out, &done.bytes)?;
        println!("{out}: kept {}, changed {}, added {}, removed {}", done.kept, done.changed, done.added, done.removed);
        let said = |bytes: &[u8]| -> anyhow::Result<Vec<String>> { Ok(docx::read(bytes)?.paragraphs.into_iter().map(|para| para.text).collect()) };
        let (accepted, rejected) = (said(&done.bytes)?, said(&docx::rejected(&done.bytes)?)?);
        let (want_after, want_before): (Vec<String>, Vec<String>) = (after.iter().map(|w| w.text.trim().to_string()).collect(), before.iter().map(|w| w.text.trim().to_string()).collect());
        println!("accepted: {}", if accepted == want_after { "the text".to_string() } else { format!("DIFFERS ({} paragraphs, wanted {})", accepted.len(), want_after.len()) });
        println!("rejected: {}", if rejected == want_before { "the baseline".to_string() } else { format!("DIFFERS ({} paragraphs, wanted {})", rejected.len(), want_before.len()) });
        return Ok(());
    }
    let guessed = |n: usize| mode == "guessed" && draft.headings.iter().any(|guess| guess.paragraph == n && guess.likely);
    let mut wanted: Vec<Wanted> = read.paragraphs.iter().enumerate().map(|(n, para)| Wanted { text: para.text.clone(), role: if para.title { Role::Title } else if para.level.is_some() || guessed(n) { Role::Heading } else { Role::Body }, ..Default::default() }).collect();
    if mode != "same" && mode != "guessed" {
        let author = std::env::var("DOCX_AUTHOR").unwrap_or_else(|_| "Wisp Study 助手".into());
        let note = |range: std::ops::Range<usize>, body: &str| Note { range, author: author.clone(), date: "2026-11-12T08:00:00Z".into(), body: body.into() };
        let bodies: Vec<usize> = (0..wanted.len()).filter(|n| wanted[*n].role == Role::Body && wanted[*n].text.chars().count() > 30).collect();
        for (k, &n) in bodies.iter().enumerate().filter(|(k, _)| k % 3 == 0) {
            let text = wanted[n].text.clone();
            let cut = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(at, _)| at);
            let end = text.char_indices().nth(text.chars().count() / 2 + 8).map_or(text.len(), |(at, _)| at);
            let put = if k % 2 == 0 { "（这里补充了一句说明）" } else { " [an added remark] " };
            wanted[n].text = format!("{}{put}{}", &text[..cut], &text[end..]);
            wanted[n].notes.push(note(cut..cut + put.len(), "补充"));
        }
        if let Some(&n) = bodies.get(1) {
            let end = wanted[n].text.char_indices().nth(12).map_or(0, |(at, _)| at);
            wanted[n].notes.push(note(0..end, "这一句没有改，只加了批注。\n第二行。"));
        }
        if let Some(&n) = bodies.get(2) { wanted.remove(n); }
        let at = bodies.first().map_or(wanted.len(), |n| n + 1).min(wanted.len());
        wanted.insert(at, Wanted { text: "这是新加的一段。A paragraph that was not in the file.".into(), notes: vec![note(0..0, "新增的一段")], ..Default::default() });
        wanted.push(Wanted { text: "新的一节".into(), role: Role::Heading, ..Default::default() });
    }
    let done = docx::rewrite(&bytes, &wanted, &Options { track: mode == "track", author: "审阅者".into(), date: "2026-11-12T08:00:00Z".into(), ..Default::default() })?;
    std::fs::write(out, &done.bytes)?;
    println!("{out}: kept {}, changed {}, added {}, removed {}, comments {}", done.kept, done.changed, done.added, done.removed, done.comments);
    // Read as if every change was accepted, the file says what was wanted.
    let again = docx::read(&done.bytes)?;
    let (got, want): (Vec<&str>, Vec<&str>) = (again.paragraphs.iter().map(|p| p.text.as_str()).collect(), wanted.iter().map(|w| w.text.trim()).collect());
    if got == want { println!("read again: the {} paragraphs wanted, {} comments", got.len(), again.comments.len()) } else {
        println!("READ AGAIN DIFFERS: {} paragraphs, wanted {}", got.len(), want.len());
        for (n, (a, b)) in got.iter().zip(&want).enumerate().filter(|(_, (a, b))| a != b).take(5) { println!("  {n}: got  {a}\n     want {b}") }
    }
    if mode == "guessed" {
        // A heading that was a plain paragraph stays one: no heading style is put on it.
        let styled = again.paragraphs.iter().zip(&read.paragraphs).filter(|(now, was)| now.level != was.level || now.title != was.title).count();
        println!("{} guessed headings written as sections' names; paragraphs whose style changed: {styled}", wanted.iter().enumerate().filter(|(n, _)| guessed(*n)).count());
    }
    Ok(())
}
