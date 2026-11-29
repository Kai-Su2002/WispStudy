//! Passages that go with a question, as the question's text keeps them: each
//! stands before the person's own words, its lines after `> ` (what 引用追问
//! writes into the box for words of an answer), under a line that says where
//! it is from when that is known. The text is the truth: a question taken
//! back (撤回) or asked again carries its passages with it, a conversation
//! taken up from the history has them, and the window draws them apart from
//! the words (`read`).

/// A passage a question begins with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passage {
    /// Where it is from, as the line over it says; empty when nothing says.
    pub from: String,
    pub text: String,
}

/// What a question's text begins with, and where the person's own words begin in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quoted {
    pub passages: Vec<Passage>,
    pub rest: usize,
}

/// `question` with `passages` before it. A passage that says nothing is left out.
pub fn write(passages: &[Passage], question: &str) -> String {
    let mut out = String::new();
    for passage in passages.iter().filter(|passage| !passage.text.trim().is_empty()) {
        let from = passage.from.trim();
        // The colon of the language the line is said in, which its first letter tells (a name it quotes may be in another).
        let wide = from.chars().find(|c| c.is_alphabetic()).is_some_and(crate::structure::is_cjk);
        if !from.is_empty() { out.push_str(&format!("{from}{}\n", if wide { "：" } else { ":" })) }
        for line in passage.text.trim().lines() {
            out.push_str(if line.trim().is_empty() { ">" } else { "> " });
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(question.trim());
    out.trim_end().to_string()
}

/// The passages `text` begins with. A text that begins with none is all the person's words (`rest` is 0).
pub fn read(text: &str) -> Quoted {
    let mut quoted = Quoted::default();
    let mut at = 0;
    loop {
        let mut lines = text[at..].split_inclusive('\n').peekable();
        let quotes = |line: &str| line.trim_start().starts_with('>');
        // The line over a passage: it ends in a colon and the passage follows at once.
        let from = lines.next_if(|line| !quotes(line) && line.trim_end().ends_with(['：', ':'])).filter(|_| lines.peek().is_some_and(|next| quotes(next)));
        let mut used = from.map_or(0, str::len);
        let mut said: Vec<&str> = vec![];
        while let Some(line) = lines.next_if(|line| quotes(line)) {
            used += line.len();
            let line = line.trim().strip_prefix('>').unwrap_or_default();
            said.push(line.strip_prefix(' ').unwrap_or(line).trim_end());
        }
        if said.is_empty() { break }
        // The blank lines between it and what follows are no part of either.
        while let Some(line) = lines.next_if(|line| line.trim().is_empty()) { used += line.len() }
        quoted.passages.push(Passage { from: from.map_or(String::new(), |line| line.trim().trim_end_matches(['：', ':']).trim_end().to_string()), text: said.join("\n") });
        at += used;
    }
    quoted.rest = at;
    quoted
}

/// The person's own words in a question's text.
pub fn words(text: &str) -> &str {
    &text[read(text).rest..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(from: &str, text: &str) -> Passage {
        Passage { from: from.into(), text: text.into() }
    }

    #[test]
    fn a_passage_is_read_back_from_the_question() {
        let passages = vec![passage("选自稿件「方法」", "第一段，有两行。\n\n第二段。")];
        let text = write(&passages, " 润色这段 ");
        assert_eq!(text, "选自稿件「方法」：\n> 第一段，有两行。\n>\n> 第二段。\n\n润色这段");
        let quoted = read(&text);
        assert_eq!(quoted.passages, passages);
        assert_eq!(&text[quoted.rest..], "润色这段");
        assert_eq!(words(&text), "润色这段");
        // Two of them, one in English: each under its own line.
        let two = vec![passage("From “方法” of the manuscript", "One line."), passage("选自英文译稿「Methods」第 2 段", "root hairs")];
        let text = write(&two, "改短");
        assert!(text.starts_with("From “方法” of the manuscript:\n> One line.\n\n选自英文译稿「Methods」第 2 段：\n> root hairs\n\n"));
        assert_eq!(read(&text).passages, two);
        assert_eq!(words(&text), "改短");
        // Nothing said after them, and nothing selected.
        assert_eq!(write(&passages[..0], "只有话"), "只有话");
        let alone = write(&[passage("", "只有引文")], "");
        assert_eq!(alone, "> 只有引文");
        assert_eq!((read(&alone).passages, words(&alone)), (vec![passage("", "只有引文")], ""));
        assert_eq!(write(&[passage("选自稿件「方法」", "  ")], "空的不算"), "空的不算");
    }

    #[test]
    fn what_the_person_typed_is_left_alone() {
        // 引用追问 of an answer's words: quoted, with no line over it.
        let asked = "> 模型说的一句。\n> 又一句。\n\n这里为什么？";
        let quoted = read(asked);
        assert_eq!(quoted.passages, vec![passage("", "模型说的一句。\n又一句。")]);
        assert_eq!(&asked[quoted.rest..], "这里为什么？");
        // No passage at the head: all of it is the person's, a colon or a quotation further down included.
        for plain in ["润色第二段", "改成这样：把它删掉", "先说一句\n> 再引一句", "注意:\n没有引文", "", "a > b 吗"] {
            assert_eq!(read(plain), Quoted::default(), "{plain}");
            assert_eq!(words(plain), plain);
        }
    }
}
