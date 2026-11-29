//! 讨论本句: a sentence of a version talked over with a model before anything is changed. 重译本句 and 换个说法
//! give versions without hearing what the person thinks of the sentence; here the person says it (a word they
//! doubt, what the sentence should stress, why it reads long) and the model answers that: an explanation, and only
//! where a change is asked for or called for, the sentence written anew between `<rewrite>` tags, which the
//! window offers to take (`parse`). An answer writes nothing by itself.
//!
//! The instructions (`system`) are the same for every turn about one paragraph, so a service reads them from its
//! cache; what a turn is about (`About`) goes in front of the person's words (`message`), whole with the first
//! turn and after that only what has changed since the last: a sentence taken, another sentence gone to.

use crate::{glossary, manuscript, model};

/// What a turn is about: the paragraph in both languages, the sentence talked over and the sentence of the
/// primary it stands for, and the words of it the person selected, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub source_block: String,
    pub target_block: String,
    pub source_sent: String,
    pub target_sent: String,
    pub picked: String,
}

/// The tags a sentence written anew stands between.
const OPEN: &str = "<rewrite>";
const CLOSE: &str = "</rewrite>";

/// The instructions of a talk about the sentences of one paragraph, translated into `target_code`, with the terms of
/// the glossary the paragraph holds and the manuscript's requirement.
pub fn system(target_code: &str, terms: &[(String, String)], requirement: &str) -> String {
    let language = if target_code == "zh" { "简体中文" } else { model::label(&manuscript::LANGUAGES, target_code) };
    let base = format!(
        "你是学术论文翻译的审校搭档。写稿的人正在逐句审改一篇论文的{language}译稿，停在其中一句上，想和你商量这一句怎么译。每次他会给出要商量的译句、它对应的原句和所在段落，然后说他的想法。\n\
         - 先回答他问的。他问对不对、为什么这样译、两种说法差在哪，就直接讲清楚，不要一上来就改写。\n\
         - 他要改，或者你判断确实该改，才给出改好的这一句，写在 {OPEN} 和 {CLOSE} 之间：里面是完整的这一句{language}译文，从句首写到句末（他只选中了其中几个字、你只动了几个字，也写出整句），不写整段，不加引号，不加说明。要给两种改法，就写两个 {OPEN}…{CLOSE}，各在前面用半句话说它的取向。\n\
         - 译得没问题就说不用改和理由，不要为了改而改；他的想法不妥，也直说。\n\
         - 只改他提到的地方，这一句里他没提的措辞保持原样。\n\
         - 回答要短，通常两三句话，不用标题和列表。他用什么语言说，你就用什么语言答；{OPEN} 里的译句始终是{language}。\n\
         - 译句里保留原有的 Markdown 记号、公式、数字、基因名、物种学名，以及形如 [@Key] 的引用标记，放在对应的位置。\n\
         - 意思以原句为准。拿不准的术语或事实，说明拿不准，不要编。"
    );
    glossary::instructions(&base, terms, requirement)
}

/// The person's `words` as a turn is sent: with what the turn is about in front of them where the model has not
/// been told it yet, and the words they quoted for it (from an answer, from the page). `last` is what the turn
/// before was about, `None` for the first. Words in English or another language in Latin letters end with a line
/// asking for the answer in their language: everything around them is Chinese and draws the answer into it.
pub fn message(about: &About, last: Option<&About>, quotes: &[String], words: &str) -> String {
    let mut told: Vec<String> = vec![];
    let changed = |get: fn(&About) -> &String| last.is_none_or(|last| get(last).trim() != get(about).trim());
    if last.is_none() { told.push(format!("【所在段落原文】\n{}", about.source_block.trim())) }
    if changed(|a| &a.target_block) {
        told.push(format!("【所在段落{}译文】\n{}", if last.is_none() { "当前" } else { "现在的" }, about.target_block.trim()));
    }
    let moved = changed(|a| &a.target_sent) || changed(|a| &a.source_sent);
    if moved {
        told.push(format!("【对应原句】\n{}", about.source_sent.trim()));
        told.push(format!("【{}的译句】\n{}", if last.is_none() { "要商量" } else { "现在要商量" }, about.target_sent.trim()));
    }
    let picked = about.picked.trim();
    if !picked.is_empty() && (moved || changed(|a| &a.picked)) { told.push(format!("【我在这一句里选中的字】\n{picked}")) }
    let quoted: Vec<String> = quotes.iter().map(|quote| quote.trim()).filter(|quote| !quote.is_empty()).map(|quote| quote.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n")).collect();
    if !quoted.is_empty() { told.push(format!("【我引用的字】\n{}", quoted.join("\n\n"))) }
    told.push(words.trim().to_string());
    if crate::ai::reply_language(words, &[], false).is_some() { told.push(REPLY_OWN.to_string()) }
    told.join("\n\n")
}

/// What goes after words that are not Chinese, Japanese or Korean (`ai::reply_language`).
const REPLY_OWN: &str = "(Reply in the language of the line above, not in Chinese, though everything else here is in Chinese. A sentence inside <rewrite> stays in the language of the translation.)";

/// A stretch of an answer: what the model says, or a sentence it wrote anew for the person to take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Said(String),
    Rewrite(String),
}

/// An answer in the order it was written: its words and the sentences written anew between the tags. An answer
/// still arriving reads the same: a tag half written is not shown, and a sentence whose closing tag has not come
/// runs to the end of what came. In a finished answer whose closing tag never came, the sentence is the paragraph
/// after the opening tag.
pub fn parse(answer: &str) -> Vec<Piece> {
    // ASCII letters only are folded, so places in `folded` are places in `answer`.
    let folded = answer.to_ascii_lowercase();
    let mut pieces = vec![];
    let mut at = 0;
    let said = |text: &str, pieces: &mut Vec<Piece>| {
        let text = text.trim();
        if !text.is_empty() { pieces.push(Piece::Said(text.to_string())) }
    };
    while let Some(open) = folded[at..].find(OPEN).map(|found| at + found) {
        said(&answer[at..open], &mut pieces);
        let begin = open + OPEN.len();
        let (end, next) = match folded[begin..].find(CLOSE) {
            Some(close) => (begin + close, begin + close + CLOSE.len()),
            None => {
                // Not closed: up to the next sentence written anew, else the paragraph that begins here.
                let limit = folded[begin..].find(OPEN).map_or(answer.len(), |found| begin + found);
                let body = &answer[begin..limit];
                let lead = body.len() - body.trim_start().len();
                let stop = body[lead..].find("\n\n").map_or(limit, |blank| begin + lead + blank);
                (stop, stop)
            }
        };
        let sentence = clean(without_partial(&answer[begin..end], CLOSE));
        if !sentence.is_empty() { pieces.push(Piece::Rewrite(sentence)) }
        at = next;
    }
    said(without_partial(&answer[at..], OPEN), &mut pieces);
    pieces
}

/// `text` without the beginning of `tag` it ends with: a tag still being written.
fn without_partial<'a>(text: &'a str, tag: &str) -> &'a str {
    let trimmed = text.trim_end();
    let folded = trimmed.to_ascii_lowercase();
    for cut in (1..tag.len()).rev() {
        if folded.ends_with(&tag[..cut]) { return &trimmed[..trimmed.len() - cut] }
    }
    text
}

/// A sentence as a model wrote it between the tags: on one line, without the marks some put around it.
fn clean(text: &str) -> String {
    let mut line = String::new();
    for part in text.lines().map(str::trim).filter(|part| !part.is_empty()) {
        // Words that space themselves are joined with a space; Chinese and Japanese lines run on.
        let wide = |c: Option<char>| c.is_some_and(|c| !c.is_ascii() && crate::structure::width(&c.to_string()) > 1);
        if !line.is_empty() && !(wide(line.chars().last()) && wide(part.chars().next())) { line.push(' ') }
        line.push_str(part);
    }
    let mut kept = line.as_str();
    loop {
        let inner = kept.trim();
        let stripped = [("**", "**"), ("`", "`"), ("\"", "\""), ("“", "”"), ("「", "」")].iter().find_map(|(open, close)| inner.strip_prefix(open).and_then(|rest| rest.strip_suffix(close)).filter(|rest| !rest.contains(open) && !rest.contains(close)));
        match stripped {
            Some(inner) if !inner.trim().is_empty() => kept = inner,
            _ => return inner.to_string(),
        }
    }
}

/// The sentences an answer wrote anew, in order.
pub fn rewrites(answer: &str) -> Vec<String> {
    parse(answer).into_iter().filter_map(|piece| match piece { Piece::Rewrite(sentence) => Some(sentence), Piece::Said(_) => None }).collect()
}

/// An answer as it is replayed to the model in a later turn: as it was written, or a note in its place when
/// nothing came (a turn that failed is not sent as an empty one, which a service refuses).
pub fn replayed(answer: &str) -> String {
    if answer.trim().is_empty() { "（这一问没有答上来。）".to_string() } else { answer.trim().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about() -> About {
        About {
            source_block: "我们分别构建了候选基因集。富集基因定义为 log₂FC > 1 的基因。".into(),
            target_block: "We separately constructed candidate gene sets. Enriched genes were defined as those with log₂FC > 1.".into(),
            source_sent: "我们分别构建了候选基因集。".into(),
            target_sent: "We separately constructed candidate gene sets.".into(),
            picked: String::new(),
        }
    }

    #[test]
    fn the_instructions_name_the_language_and_carry_the_glossary() {
        let plain = system("en", &[], "");
        assert!(plain.contains("英文译稿") && plain.contains("<rewrite>") && plain.contains("</rewrite>"));
        assert!(system("zh", &[], "").contains("简体中文译稿"));
        let terms = vec![("底层基因".to_string(), "foundational gene".to_string())];
        let ruled = system("en", &terms, "美式拼写");
        assert!(ruled.starts_with(&plain) && ruled.contains("- 底层基因 → foundational gene") && ruled.ends_with("这份稿件的要求：美式拼写"));
    }

    #[test]
    fn a_turn_tells_only_what_the_model_has_not_been_told() {
        let first = about();
        let sent = message(&first, None, &[], "  separately 是不是多余？ ");
        assert_eq!(sent, "【所在段落原文】\n我们分别构建了候选基因集。富集基因定义为 log₂FC > 1 的基因。\n\n【所在段落当前译文】\nWe separately constructed candidate gene sets. Enriched genes were defined as those with log₂FC > 1.\n\n【对应原句】\n我们分别构建了候选基因集。\n\n【要商量的译句】\nWe separately constructed candidate gene sets.\n\nseparately 是不是多余？");
        // Nothing changed since: the words alone.
        assert_eq!(message(&first, Some(&first), &[], "那 independently 呢？"), "那 independently 呢？");
        // A version was taken: the paragraph and the sentence as they stand now, not the source paragraph again.
        let taken = About { target_block: "We constructed candidate gene sets independently. Enriched genes were defined as those with log₂FC > 1.".into(), target_sent: "We constructed candidate gene sets independently.".into(), ..about() };
        let sent = message(&taken, Some(&first), &[], "更短一点");
        assert!(!sent.contains("所在段落原文") && sent.contains("【所在段落现在的译文】\nWe constructed") && sent.contains("【现在要商量的译句】\nWe constructed candidate gene sets independently.") && sent.ends_with("\n\n更短一点"));
        // Another sentence of the same paragraph: the pair, the paragraph not again.
        let next = About { source_sent: "富集基因定义为 log₂FC > 1 的基因。".into(), target_sent: "Enriched genes were defined as those with log₂FC > 1.".into(), ..about() };
        let sent = message(&next, Some(&first), &[], "这句呢");
        assert!(!sent.contains("所在段落") && sent.starts_with("【对应原句】\n富集基因") && sent.contains("【现在要商量的译句】\nEnriched genes"));
        // Words selected are said with their sentence, and again when they change.
        let picked = About { picked: "separately".into(), ..about() };
        assert!(message(&picked, None, &[], "换个词").contains("【我在这一句里选中的字】\nseparately\n\n换个词"));
        assert_eq!(message(&picked, Some(&picked), &[], "再换"), "再换");
        assert_eq!(message(&picked, Some(&first), &[], "换个词"), "【我在这一句里选中的字】\nseparately\n\n换个词");
    }

    #[test]
    fn a_turn_carries_what_was_quoted_and_asks_for_its_own_language() {
        let first = about();
        // Words quoted from an answer or the page stand before the person's own, each as a quotation.
        let quotes = vec!["independently".to_string(), "  ".to_string(), "two\nlines".to_string()];
        assert_eq!(message(&first, Some(&first), &quotes, "这个词更好吗"), "【我引用的字】\n> independently\n\n> two\n> lines\n\n这个词更好吗");
        // Asked in English, or in another language in Latin letters: answered in it. A quotation does not count.
        let english = message(&first, Some(&first), &[], "Is this too vague here?");
        assert!(english.starts_with("Is this too vague here?\n\n(Reply in the language of the line above"));
        assert!(message(&first, Some(&first), &[], "Ist das zu vage?").ends_with("the language of the translation.)"));
        assert_eq!(message(&first, Some(&first), &["Is this vague?".to_string()], "这句对吗"), "【我引用的字】\n> Is this vague?\n\n这句对吗");
        // A word of the sentence named in a Chinese question is still a Chinese question.
        assert_eq!(message(&first, Some(&first), &[], "separately 是不是多余？"), "separately 是不是多余？");
    }

    #[test]
    fn an_answer_is_read_as_words_and_sentences_to_take() {
        use Piece::*;
        assert_eq!(parse("不用改：separately 对应「分别」，三种方法各做各的。"), vec![Said("不用改：separately 对应「分别」，三种方法各做各的。".into())]);
        let answer = "「分别」更像 independently。\n\n<rewrite>We constructed candidate gene sets independently.</rewrite>\n\n这样也更顺。";
        assert_eq!(parse(answer), vec![Said("「分别」更像 independently。".into()), Rewrite("We constructed candidate gene sets independently.".into()), Said("这样也更顺。".into())]);
        // Two ways, each said before its sentence; tags in capitals, a sentence over two lines, marks around it.
        let two = "贴近原文：\n<REWRITE>\n\"We built candidate gene sets\nseparately.\"\n</REWRITE>\n更简洁：<rewrite>**We built candidate gene sets.**</rewrite>";
        assert_eq!(parse(two), vec![Said("贴近原文：".into()), Rewrite("We built candidate gene sets separately.".into()), Said("更简洁：".into()), Rewrite("We built candidate gene sets.".into())]);
        assert_eq!(rewrites(two), vec!["We built candidate gene sets separately.", "We built candidate gene sets."]);
        // Chinese lines run on without a space; quotation marks inside a sentence stay.
        assert_eq!(rewrites("<rewrite>我们分别构建了\n候选基因集。</rewrite>"), vec!["我们分别构建了候选基因集。"]);
        assert_eq!(rewrites("<rewrite>\"A\" and \"B\" differ.</rewrite>"), vec!["\"A\" and \"B\" differ."]);
        assert_eq!(rewrites("<rewrite>  </rewrite>"), Vec::<String>::new());
    }

    #[test]
    fn an_answer_still_arriving_shows_no_half_tag() {
        use Piece::*;
        assert_eq!(parse("可以改成：<rew"), vec![Said("可以改成：".into())]);
        assert_eq!(parse("可以改成：<rewrite>We built"), vec![Said("可以改成：".into()), Rewrite("We built".into())]);
        assert_eq!(parse("可以改成：<rewrite>We built candidate gene sets.</rewr"), vec![Said("可以改成：".into()), Rewrite("We built candidate gene sets.".into())]);
        // A closing tag that never came: the sentence is the paragraph after the opening one.
        assert_eq!(parse("改成：\n<rewrite>\nWe built candidate gene sets.\n\n这样更短。"), vec![Said("改成：".into()), Rewrite("We built candidate gene sets.".into()), Said("这样更短。".into())]);
        assert_eq!(parse("a < b 时成立"), vec![Said("a < b 时成立".into())]);
    }

    #[test]
    fn a_turn_that_failed_is_replayed_as_a_note() {
        assert_eq!(replayed(" 不用改。 "), "不用改。");
        assert_eq!(replayed("  "), "（这一问没有答上来。）");
    }
}
