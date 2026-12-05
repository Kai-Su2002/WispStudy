//! 文献库提问: what the model is given, the request for each protocol, and
//! reading the streamed answer. No HTTP here; the app sends the request.
//!
//! The library is put in front of the model first: every paper's record
//! (most relevant first) and the full-text pages that match the question,
//! each under a label like `[P3]` or `[P3 p.5]` the answer cites. What did
//! not fit is counted and shown, never dropped silently. Beyond that the
//! model has the library's tools (`tools`) and may search and read for
//! itself; a turn that ends in tool calls is answered with their results
//! and the conversation goes on.

use crate::fulltext::{bare, score, terms};
use crate::model::{FieldDef, PUBLICATION_STATUSES, Paper, PaperFile, READINGS, SCREENINGS, label};
use crate::reflist;
use crate::skill::{self, Skill};
use crate::tools::ToolDef;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// The Claude Messages API.
    #[default]
    Anthropic,
    /// Any service speaking OpenAI's chat completions.
    OpenAI,
    /// OpenAI's Responses API (`/responses`).
    Responses,
}

/// One model configuration from the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    /// What the task bindings in the settings point at. Given once, when the
    /// profile is added or first read from an older settings file.
    pub id: String,
    pub name: String,
    /// The name of the provider it belongs to, for where it is listed.
    pub provider: String,
    pub protocol: Protocol,
    pub base_url: String,
    /// Empty means the environment variable `key_env`, else ANTHROPIC_API_KEY / OPENAI_API_KEY.
    pub api_key: String,
    /// The environment variable the provider's key is read from when none is stored.
    pub key_env: String,
    pub model: String,
    /// How hard this model thinks, a key of `EFFORTS`: empty leaves it to the
    /// service, `off` asks for no thinking, the rest are levels.
    pub effort: String,
    /// A proxy for this service alone: empty uses the global one, `direct` none at all.
    pub proxy: String,
    /// For a model that draws: how it is asked for a picture, a key of `imagegen::INTERFACES`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub interface: String,
    /// What kind of model it is (`provider::Model::kind`): empty for one that answers in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// How many tokens the model takes in (`provider::Model::context`); 0 leaves it to `compact::window`.
    #[serde(skip_serializing_if = "is_zero")]
    pub context: usize,
    /// What the service said it takes in when it refused a request (`provider::Model::told`); 0 when it never did.
    #[serde(skip_serializing_if = "is_zero")]
    pub told: usize,
}

pub(crate) fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The thinking settings a profile may have, and what they are called.
pub const EFFORTS: [(&str, &str); 7] = [("", "默认"), ("off", "关闭"), ("low", "低"), ("medium", "中"), ("high", "高"), ("xhigh", "极高"), ("max", "最高")];

pub fn is_effort(key: &str) -> bool {
    EFFORTS.iter().any(|(known, _)| *known == key)
}

pub fn effort_label(key: &str) -> &'static str {
    EFFORTS.iter().find(|(known, _)| *known == key).map_or("默认", |(_, name)| *name)
}

pub const ANTHROPIC_BASE: &str = "https://api.anthropic.com";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

impl Default for Profile {
    fn default() -> Self {
        Profile { id: String::new(), name: "Claude".into(), provider: String::new(), protocol: Protocol::Anthropic, base_url: ANTHROPIC_BASE.into(), api_key: String::new(), key_env: String::new(), model: DEFAULT_MODEL.into(), effort: String::new(), proxy: String::new(), interface: String::new(), kind: String::new(), context: 0, told: 0 }
    }
}

impl Profile {
    /// What the profile is called where it is listed or credited: its name, else its model.
    pub fn title(&self) -> String {
        let name = if self.name.trim().is_empty() { self.model.trim() } else { self.name.trim() };
        if name.is_empty() { "未命名模型".into() } else { name.to_string() }
    }

    /// Whether it is a model that judges (`judge`): it decides among given answers and writes nothing.
    pub fn judges(&self) -> bool {
        self.kind == crate::judge::KIND
    }

    /// The model with its provider: `deepseek-v4-pro · DeepSeek`.
    pub fn labelled(&self) -> String {
        if self.provider.trim().is_empty() { self.title() } else { format!("{} · {}", self.title(), self.provider.trim()) }
    }

    /// What is still missing before a request can be made, if anything.
    pub fn missing(&self) -> Option<&'static str> {
        if self.key().is_empty() { Some("还缺 API Key") } else if self.model.trim().is_empty() { Some("还缺模型名称") } else { None }
    }

    /// The key to send: the stored one, else the protocol's environment variable.
    pub fn key(&self) -> String {
        if !self.api_key.trim().is_empty() { return self.api_key.trim().to_string() }
        if !self.key_env.trim().is_empty() { return key_from_env(self.key_env.trim()) }
        key_from_env(match self.protocol {
            Protocol::Anthropic => "ANTHROPIC_API_KEY",
            Protocol::OpenAI | Protocol::Responses => "OPENAI_API_KEY",
        })
    }
}

/// An API key from the environment. This crate's tests read none: which model a task
/// goes to must not depend on the keys set on the machine that runs them.
fn key_from_env(name: &str) -> String {
    if cfg!(test) { return String::new() }
    std::env::var(name).unwrap_or_default()
}

/// What a label in the answer points at.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// `P3`
    pub label: String,
    pub paper_id: String,
    pub title: String,
    /// The id of the library the paper is in, when that is not the conversation's own: a conversation of the
    /// home page read it on the shelf (`tools::ACROSS`). A paper's id says which paper only together with this,
    /// since a library copied or imported keeps its papers' ids.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub library: String,
    /// That library's name, as it was when the paper was read: for the chip under an answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub library_name: String,
}

/// What a conversation is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    /// The papers handed in (the whole library, or the current filter result).
    Library,
    /// One paper, read in full.
    Paper(String),
    /// Several papers read side by side, each in full, in the order they stand in: what is asked is mostly how they compare.
    Papers(Vec<String>),
    /// The works a sentence cites, each in full as those of `Papers` are: what is asked is whether they bear it out (`citecheck`).
    Cited(Vec<String>),
}

/// Everything the model is given for one conversation. Built once, with the
/// first question, and reused for the follow-ups so the prompt prefix stays
/// byte-identical and cacheable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub instructions: String,
    pub documents: String,
    pub sources: Vec<Source>,
    /// Papers given with their full record.
    pub full: usize,
    /// Papers given by title only, for lack of room.
    pub titles_only: usize,
    /// Papers left out entirely.
    pub omitted: usize,
    /// Full-text pages included.
    pub pages: usize,
    /// Full-text pages of the paper in scope that did not fit.
    pub pages_omitted: usize,
    /// What each paper in scope was given as, in the library's order.
    pub given: Vec<Given>,
    /// For one paper read in full: its files handed over, the main text first, then its attachments by label.
    pub files: Vec<GivenFile>,
}

/// One file of the paper in scope, as handed to the model.
#[derive(Clone, Debug, PartialEq)]
pub struct GivenFile {
    pub file_id: String,
    pub title: String,
    /// The attachment's number, `1` for `S1`; `None` for the main text.
    pub attachment: Option<usize>,
    /// Pages handed over, and pages that did not fit.
    pub pages: usize,
    pub pages_omitted: usize,
}

/// How much of a paper in scope the model was handed.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    pub paper_id: String,
    /// `full` (its record, with abstract and notes), `title` (for lack of room), or `omitted`.
    pub record: &'static str,
    /// Pages of its full text handed over with the question.
    pub pages: usize,
}

impl Context {
    /// 副表: the attachments of the paper being read that are tables, named with the ids `read_table` reads them
    /// by. Their rows are not among the documents: a table of twenty thousand genes is read for what is asked.
    /// Its Word files (a supplement's legends and methods, #567) are named by the path `read_text_file` reads them by.
    pub fn add_attachments(&mut self, paper_id: &str, files: &[PaperFile]) {
        let ours = || files.iter().filter(|file| file.paper_id == paper_id);
        let tables: Vec<&PaperFile> = ours().filter(|file| crate::table::is_table(&file.format)).collect();
        if !tables.is_empty() {
            self.documents.push_str("\n## 表格附件（副表）\n这篇文献还有下面的表格文件作附件，内容没有放在这里：问题涉及补充表格、附表里的数据时，用 read_table 按 resourceId 读取。\n");
            for file in tables {
                self.documents.push_str(&format!("- {}（resourceId: {}，{}）\n", file.title, file.id, crate::model::file_size(file.size_bytes)));
            }
        }
        let words: Vec<&PaperFile> = ours().filter(|file| file.format.eq_ignore_ascii_case("docx")).collect();
        if !words.is_empty() {
            self.documents.push_str("\n## Word 附件\n这篇文献还有下面的 Word 文件作附件（补充材料之类），内容没有放在这里：问题涉及其中的图注、补充方法、补充表格时，用 read_text_file 按 path 读取，或先用 search_text_file 找词。\n");
            for file in words {
                self.documents.push_str(&format!("- {}（path: {}，{}）\n", file.title, file.local_path, crate::model::file_size(file.size_bytes)));
            }
        }
    }

    /// Give the papers outside the documents a label too: the tools reach the
    /// whole library, and what they find must be citable. The new labels
    /// continue after the highest one in use.
    pub fn add_sources(&mut self, papers: &[Paper]) {
        let mut next = self.sources.iter().filter_map(|s| s.label.get(1..).and_then(|n| n.parse::<usize>().ok())).max().unwrap_or(0);
        for paper in papers {
            if self.sources.iter().any(|s| s.paper_id == paper.id && s.library.is_empty()) { continue }
            next += 1;
            self.sources.push(Source { label: format!("P{next}"), paper_id: paper.id.clone(), title: paper.title.clone(), ..Default::default() });
        }
    }
}

/// Room for a context's documents, in bytes: a library's conversation has its paper records, the bare title list and
/// the full-text pages that match the question; one paper read in full, or several side by side, has `paper`.
/// The documents go with every request of a conversation and are never compacted, so what they take the
/// conversation cannot have: how much a model is given follows its window (`compact::budget`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub records: usize,
    pub titles: usize,
    pub pages: usize,
    pub paper: usize,
}

impl Budget {
    /// The most any model is given, however wide its window. As measured on a library of 1,000 papers
    /// (2026-11-30), its three parts for a library filled (208 records, 792 titles, 40 pages) are 269,000 tokens
    /// as Claude Haiku 5.5 counts them and 166,000 as GPT-6.1 does.
    pub const WHOLE: Budget = Budget { records: 400_000, titles: 120_000, pages: 240_000, paper: 1_200_000 };

    /// The room of documents that may come to `tokens`, at the three bytes a token of `compact::text_tokens`: a
    /// library's records, titles and pages share it as they share `WHOLE`, and no part is more than there.
    pub fn of(tokens: usize) -> Budget {
        let (bytes, whole) = (tokens.saturating_mul(3), Budget::WHOLE);
        let all = (whole.records + whole.titles + whole.pages) as u64;
        let share = |part: usize| ((bytes as u64).saturating_mul(part as u64) / all).min(part as u64) as usize;
        Budget { records: share(whole.records), titles: share(whole.titles), pages: share(whole.pages), paper: bytes.min(whole.paper) }
    }
}

const MAX_LIBRARY_PAGES: usize = 40;

fn record(label_text: &str, p: &Paper, fields: &[FieldDef]) -> String {
    let mut out = format!("[{label_text}] {}\n", p.title);
    let mut line = |name: &str, value: &str| {
        if !value.trim().is_empty() { out.push_str(&format!("{name}：{}\n", value.trim())) }
    };
    line("作者", &p.authors);
    line("期刊", &p.journal);
    line("年份", &p.year.map(|y| y.to_string()).unwrap_or_default());
    line("DOI", &p.doi);
    line("PMID", &p.pmid);
    if p.publication_status != "unknown" { line("发表状态", label(&PUBLICATION_STATUSES, &p.publication_status)) }
    // Only what bears on relying on it, so a paper nothing is said of reads as before.
    if crate::retraction::grave(&p.notice) { line("撤稿与关注", label(&crate::retraction::STANDINGS, &p.notice)) }
    line("标签", &p.tags.join("、"));
    for field in fields {
        if let Some(values) = p.fields.get(&field.id) { line(&field.name, &values.join("、")) }
    }
    line("阅读状态", label(&READINGS, &p.reading));
    line("收录判断", label(&SCREENINGS, &p.screening));
    line("判断理由", &p.screening_reason);
    line("摘要", &p.abstract_text);
    line("我的笔记", &p.notes);
    out
}

/// How the assistant answers about a library's papers: what every conversation's instructions end with.
const RULES: &str = "回答时遵循：\n\
- 依据提供的文献材料作答。材料里没有的内容，明确说明文献库中没有相关信息，不要凭印象补充文献细节；需要用到常识性背景时，说明它不出自文献库。\n\
- 引用文献时使用材料中的标签，例如 [P3]。标签要紧跟在它支持的那句话后面。\n\
- 依据全文作答时（包括概括、总结和翻译），优先附上一句支持该论述的原文，写成 [P3 p.5 \"原文中的一句\"]，让读者点击后能定位并高亮原文。原文必须逐字出自已提供的材料，或用 read_fulltext、read_fulltext_section 读到的文字，页码照那里的写，一句即可，不翻译、不改写、不拼接。只有无法确定对应原句（例如仅依据图表）时才退回 [P3 p.5]；这种引用只能标出页面，不能高亮具体句子。没有全文依据时用 [P3]，不要编造页码或原文。\n\
- 「我的笔记」是用户自己写的，可以引用，但要与论文本身的结论区分开。\n\
- 只列出题目的文献没有摘要，对它们的内容不要下结论。\n\
- 有的文献存了 PDF 却没读出文字，工具会给出读取时得到的原因。照原因转述即可，不要自己推测它是扫描件、加了密或者损坏了；全文检索看不到这些文献的正文，没有命中不等于文中没有。\n\
- 上面的材料不够时使用工具：search_fulltext 在已保存的全文里找短语或关键词，read_fulltext_section 读一篇文献全文的一个部分（导言、方法、结果、讨论、图注），read_fulltext 按页读原文、核对某一页的上下文，list_papers 和 get_paper 查文献记录。只找一个具体的数值或说法时先用 search_fulltext 定位，再读那一页；要了解一篇文献做了什么、怎么做的，按部分读，只读回答用得上的部分，不要从头到尾逐页读。这次对话里已经给出或读过、还在上文的页面和段落直接用，不要再读一遍。给出的全文和 read_fulltext 读到的页面都略去了参考文献表，原处写着略去几条：问到一篇文献引了多少、引了哪些，或正文里的 [12] 是哪一篇时，用 list_references 查。工具查的是整个文献库，不限于上面列出的文献。\n\
- search_online 可以在 PubMed、Europe PMC、Crossref、arXiv 里试检索，不写入文献库。保存或删除检索式、运行导入、撤销导入会改动文献库：只在用户明确要求时使用，并说明做了什么。收录判断由用户本人做出：你可以用 suggest_screening 提出建议，它会出现在筛选页等用户确认。自定义词条也一样由用户写入：你可以用 suggest_field 为一篇文献的一个词条提出取值和原文依据，它会出现在提取页等用户确认。\n\
- 用户要求整理文献（打标签、加星标、改阅读状态、记一段笔记）时用 organise_papers，一次调用写全所有要改的文献；用户会先看到每一篇要改什么再决定是否允许。标签优先用文献库已有的。没有被要求时不要整理。\n\
- list_pdf_annotations 读取用户在 PDF 上的下划线、高亮、方框、便签、文本框和笔记；用户提到划线、标注、阅读重点时主动读取。quote 是用户选中的原文，note 是用户自己的理解，不能把笔记当作论文结论。用 resourceId 区分同一文献的不同附件，页码属于该附件；引用前核对原文上下文。\n\
- read_table 读文献的表格附件（副表、补充表格：.xlsx、.csv、.tsv），附件的 ID 见 get_paper 的 files。用户问到补充表格、附表里的数据（某个基因的表达量、引物序列、样本信息）时主动去读，不要只凭正文里对它的描述作答；表很大时用 find 只取含某个词的行。说到表里的数据时写明出自哪个附件的哪个表和第几行，后面照常跟文献标签；表里没有的数值不要编。Word 的 .docx 附件（补充材料的图注、方法、表格）用 read_text_file 读，path 见 get_paper 的 files；图片本身读不到，只读得到它在哪里和图注。\n\
- list_manuscripts 和 read_manuscript 读用户在写作页的稿件，只读：稿件由用户自己修改，你给出建议或可以直接采用的段落即可。用户要你审阅稿件时，用 comment_manuscript（在 more_tools 的 writing 一组里）把意见作为批注留在稿件里对应的原文上，用户逐条决定采纳与否。\n\
- 工具结果里每篇文献带有 label，就是引用它时用的标签；工具的 paperId、id 和 paper 参数可以直接填标签（如 P3）。没有保存全文的文献只有记录和摘要，回答依据的只是摘要时要说明。\n\
- 人物之间的合作、方法的步骤、时间先后、分类这类关系，画成图比文字清楚时，用 ```mermaid 代码块写一张图（flowchart、sequenceDiagram、mindmap、timeline、pie 等），窗口会把它画出来。图里只放材料里有的内容，节点不宜过多；节点文字含括号、引号或标点时用双引号包起来，例如 A[\"张伟 (2021)\"]。不要给图指定颜色（classDef、style 里的 fill、stroke、color）：窗口按浅色或深色主题上色，写死的颜色换了主题可能看不清；要突出某些节点，用不同的形状或粗线（==>、===）。图只是辅助：结论和引用标签仍写在文字里。\n\
- 公式用 LaTeX 写，窗口会把它排版：句子里的符号和短式子写在 $…$ 里（如 $E_b$、$\\Delta G = -RT\\ln K$）；分式、求和、积分、矩阵这类公式，和要推导的每一步，单独成行写在 $$…$$ 里。不要把公式写成纯文本（如 p = 1 / [1 + e^(Eb)]），也不要放进代码块。\n\
- 用用户提问的语言回答，直接回答问题，不必复述材料。";

/// What goes with a question so that the answer is in its language: the instructions, the tools, a skill's
/// wrapping and the libraries' names are in Chinese and draw an answer into Chinese, though the person asked in
/// English. `input` is what the person typed (a slash command's or a skill's name is not counted), `names` the
/// libraries' names, which say nothing of the language asked in, as words in quotation marks do not. A question
/// in Chinese, Japanese or Korean needs nothing (`RULES` says to answer in the question's language); one with
/// no words to tell by is answered in the interface's language (`english`).
pub fn reply_language(input: &str, names: &[&str], english: bool) -> Option<&'static str> {
    // A paper or library named with @ is a key, not the person's words (`mention`).
    let input = crate::mention::without(input);
    let input = input.trim();
    // `/name task`: the task is the person's words; `/name` alone has none.
    let words = match input.strip_prefix('/') { Some(rest) => rest.split_once(char::is_whitespace).map_or("", |(_, task)| task), None => input };
    let mut words = names.iter().filter(|name| !name.trim().is_empty()).fold(words.to_string(), |words, name| words.replace(name.trim(), " "));
    for (open, close) in [('「', '」'), ('『', '』'), ('“', '”'), ('"', '"')] {
        while let Some(start) = words.find(open) {
            let Some(len) = words[start + open.len_utf8()..].find(close) else { break };
            words.replace_range(start..start + open.len_utf8() + len + close.len_utf8(), " ");
        }
    }
    let cjk = words.chars().filter(|&c| crate::structure::is_cjk(c)).count();
    // Words of two letters or more: a label (P3) or a page (p.5) is no word.
    let latin: Vec<String> = words.split(|c: char| !c.is_alphabetic() || crate::structure::is_cjk(c)).filter(|word| word.chars().count() >= 2).map(str::to_lowercase).collect();
    if cjk > 0 && cjk >= latin.len() { return None }
    if latin.is_empty() { return english.then_some(REPLY_ENGLISH) }
    // English by its commonest words, or by plain letters with none of another language's.
    let count = |list: &[&str]| latin.iter().filter(|word| list.contains(&word.as_str())).count();
    let plain = latin.iter().filter(|word| word.is_ascii()).count() * 2 > latin.len();
    Some(if plain && count(&crate::structure::STOP_WORDS) >= count(&crate::structure::OTHER_STOP_WORDS) { REPLY_ENGLISH } else { REPLY_OWN })
}

const REPLY_ENGLISH: &str = "(Reply in English, though the instructions, the tools and the names of the libraries are in Chinese. Text written into a manuscript or a file keeps that document's language; a language asked for above comes first.)";
const REPLY_OWN: &str = "(Reply in the language this question is written in, not in Chinese, though the instructions, the tools and the names of the libraries are in Chinese. Text written into a manuscript or a file keeps that document's language; a language asked for above comes first.)";

/// What a conversation started from the home page is told (`LibraryInfo::draft`): there is no library yet, so
/// the person's idea or file is where it starts and the literature databases are where papers are found. Takes
/// the place of `Context::instructions` once the context is built; the rules on citing stay the same.
pub fn draft_instructions(ctx: &Context) -> String {
    let papers = ctx.full + ctx.titles_only;
    let have = if papers == 0 { "还没有收进任何文献".to_string() } else { format!("已经收进了 {papers} 篇文献，下面是它们的记录{}", if ctx.pages > 0 { format!("和 {} 页与问题相关的全文", ctx.pages) } else { String::new() }) };
    format!(
        "你是 Wisp Study 里的研究助手。用户还没有建文献库：这是从首页直接开始的一次对话，从用户的一个想法或交来的一份文件出发。这次对话{have}。\n\n{RULES}\n\n\
这次对话没有文献库，上面的规则按下面的理解：\n\
- 从用户的想法或文件本身出发作答。材料里没有文献时，不要只说「文献库里没有相关信息」就停下：需要文献时用 search_online 在 PubMed、Europe PMC、Crossref、arXiv 里检索（检索式写得具体些，先试一两个来源），依据检索结果里的题目和摘要回答，提到一篇文献时写出第一作者、年份和题目（有 DOI 时附上）；没有检索到的文献不要凭印象列出。\n\
- 值得留下的文献可以收进这次对话：用 save_search 保存一个只命中它们的窄检索式（例如按 DOI 或 PMID），再用 run_search 导入，导入前用户会在窗口里确认。收进来的文献之后可以用 [P1] 这样的标签引用，find_pdf 可以为它们找开放全文；用户把这次对话建成文献库时，它们就是文献库的文献。\n\
- 用户可以随时在窗口里把这次对话建成文献库（对话上方的「建成文献库」）；不要用工具替用户新建文献库。\n\
- 收进来的文献只在这次对话里，首页上还没有这个文献库，在用户点「建成文献库」之前也不会有。不要说文献库已经建成或已经新建；工具结果里的名称是这次对话的名称，不是文献库的。说到收进的文献在哪里时，提醒用户点「建成文献库」把它变成首页上的文献库。\n\
- 收进文献的一步做完后，用 offer_action 在回答下面放一张卡片，第一个按钮是 promote_library，需要时再加一两个 reply 作为可选的下一步；回答里就不必再问。"
    )
}

/// What a conversation started from the home page is told of the libraries on the shelf (跨库提问, #275): which
/// they are, and that the tools of `tools::ACROSS` read them with `library` and change nothing there. Follows
/// `draft_instructions`; nothing without a library on the shelf.
pub fn shelf_note(shelf: &[crate::libraries::LibraryInfo]) -> String {
    if shelf.is_empty() { return String::new() }
    let mut out = String::from("\n\n用户已有的文献库（在首页的书架上）：\n");
    for info in shelf {
        let topic: String = info.topic.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
        out.push_str(&format!("- 「{}」（ID {}）：{} 篇{}\n", info.name, info.id, info.paper_count, if topic.is_empty() { String::new() } else { format!("。主题：{topic}") }));
    }
    out.push_str(&format!(
        "这些文献库在这次对话里可以读，不能改：{} 带上 library（名称或 ID）就是读那个文献库，不带是这次对话自己收进的文献；list_libraries 给出最新的列表。\n\
- 用户问到「我的文献库」、点名某个库、要比较几个库，或者没有说去哪里找而书架上的库和问题相关时，先到这些库里找（list_papers 看有什么，search_fulltext 找原文，read_fulltext 核对上下文），库里没有再考虑 search_online。\n\
- 在别的文献库里读到的文献，结果里带有 label（如 P7），和这次对话自己的文献一样用 [P7 p.3 \"原文\"] 引用；窗口会标出它来自哪个文献库，用户点击就在那个库里打开。之后再读同一篇（read_fulltext、get_paper、find_passages）只写它的标签，不必再写 library。\n\
- 综合或比较几个文献库时，说清每条依据来自哪个库；两个库里有同一篇文献时说明这一点，不要算作两篇。\n\
- 要给某个库里的文献加标签、改状态或导入文献，请用户打开那个文献库再做：这里的写入只对这次对话自己收进的文献有效。",
        crate::tools::ACROSS.join("、")
    ));
    out
}

/// What each question of such a conversation says of the manuscripts the person handed in (a Word file taken
/// in as a manuscript, shown at the right of the conversation): which they are, and how a review is left on
/// them. `manuscripts` are each with the path of the Word file's copy, when it came from one. `None` without any.
pub fn manuscript_review_note(manuscripts: &[(&crate::manuscript::Manuscript, Option<String>)]) -> Option<String> {
    if manuscripts.is_empty() { return None }
    let mut out = String::from("【审稿】用户交来了要审阅的稿件，显示在对话右边：\n");
    for (manuscript, path) in manuscripts {
        let sections: Vec<String> = manuscript.sections.iter().filter(|s| !s.body.trim().is_empty()).map(|s| format!("{}（{}）", s.name, s.id)).collect();
        out.push_str(&format!("- 《{}》（ID {}），正文用{}写，有内容的节：{}", manuscript.shown_title(), manuscript.id, language_name(&manuscript.language), if sections.is_empty() { "无".to_string() } else { sections.join("、") }));
        if let Some(path) = path { out.push_str(&format!("；原 Word 文件的副本：{path}")) }
        out.push('\n');
    }
    out.push_str("做法：先用 read_manuscript 通读（长的稿件按节读），再用 comment_manuscript 把意见逐条留在稿件上：每条针对一处逐字摘出的原文，说明问题和理由，能直接改好的给出 replacement。批注只是建议，正文由用户自己决定改不改：审稿时不要用 edit_section、write_section 改稿件。对话里用几句话总结主要问题和留了几条批注，不要把批注再抄一遍。用户要带批注的 Word 文件时，告诉他点稿件上方的「导出」。用户要重排这份 Word 文件的引用格式时，对上面副本的路径用 read_docx_citations 和 restyle_docx；要把它参考文献表里的文献收进这次对话时，对副本的路径用 import_docx_references。");
    Some(out)
}

/// What each question says of the manuscript of a conversation that was begun as one (the home page's 稿件, in no
/// library yet: `LibraryInfo::writing`), shown at the right of the conversation: what it is, that it is written
/// through the tools, that it need not be a paper, and that a paper of a library on the shelf is cited only once
/// the manuscript is bound to that library.
pub fn manuscript_writing_note(manuscript: &crate::manuscript::Manuscript) -> String {
    let mut out = format!("【写作】用户在首页开始写一篇稿件，还没有绑定文献库，显示在对话右边：《{}》（ID {}），正文用{}写。\n各节（节 ID · 名称 · 现有字数）：\n", manuscript.shown_title(), manuscript.id, language_name(&manuscript.language));
    for (n, section) in manuscript.sections.iter().enumerate() {
        let length = section.body.chars().filter(|c| !c.is_whitespace()).count();
        out.push_str(&format!("{}. {} · {}{} · {}\n", n + 1, section.id, section.name, if section.bare { "（没有标题，稿件的正文就写在这里）" } else { "" }, if length == 0 { "未写".to_string() } else { format!("{length} 字") }));
    }
    out.push_str("做法：\n\
- 用户让你写、续写或修改时，稿件只通过工具改动：edit_section 逐处修改一节，write_section 写出一节的全文（只用于空的一节，或用户明确要整节重写的一节），set_outline 调整各节和题目；每次改动用户会在窗口里确认。稿件还没有题目时，写完用 set_outline 给它起一个，题目不要写进正文。动笔前先用 read_manuscript 读它现在的文字，用户可能刚亲手改过；edit_section 的 old 要从中逐字摘出。要写进稿件的正文不要贴在对话里：对话里用几句话说明做了什么，让用户去右边看稿。\n\
- 它不一定是论文：可以是一篇文章、一篇公众号推送、一份随笔或讲稿。按用户说的体裁和读者来写；用户没有要求时，不要套论文的结构，也不要硬配引用。正文是 Markdown。\n\
- 需要文献依据时，按上面的办法检索，把要用的文献收进这次对话，再用 [P1] 这样的标签引用；没有收进来的文献不要引用，更不要编造。书架上已有文献库里的文献在这里只能读，不能引用进稿件：要引用它们，请用户点对话上方的链环，把稿件绑定到那个文献库（绑定后在那个文献库的「写作」里接着写，库里的文献都可以引用）。\n\
- 用户只是提问、要意见或让你查东西时，在对话里回答，不要动稿件；明确要审稿意见时才用 comment_manuscript 留批注。");
    out
}

/// Assemble what the model reads. `papers` is the scope's list in display
/// order; `fulltext` holds the extracted pages by paper id. `known` is what
/// the labels of an earlier part of the conversation name (one reopened
/// from the history): those papers keep their labels, so what was cited
/// before still points at the same paper, and the others are numbered on.
///
/// `attachments` are the PDF attachments of the paper in `Scope::Paper`, in their order (`S1`, `S2`, …), each with
/// its pages (none when no text came of it); the library's scope reads only main texts.
pub fn build_context(library_name: &str, topic: &str, papers: &[&Paper], fields: &[FieldDef], fulltext: &BTreeMap<String, (PaperFile, Vec<String>)>, attachments: &[(PaperFile, Vec<String>)], scope: &Scope, question: &str, known: &[Source]) -> Context {
    build_context_with(library_name, topic, papers, fields, fulltext, attachments, scope, question, known, 0, &Budget::WHOLE)
}

/// As `build_context`, with how many papers wait in 筛选 (`Store::inbox`): brought in by a search or by sharing,
/// waiting for the person's decision, off the list and so never among `papers`. A conversation about the library
/// is told of them, so that a question about what a search just found is not answered from the list alone, and a
/// new library whose papers all wait there is not taken for an empty one. The count is the one of when the context
/// is built, and stays so through the conversation: a decision does not build it again.
///
/// `room` is how much of the documents the model asked has room for (`compact::budget`): a paper whose record does
/// not fit is given by its title, then left out, and a paper read in full stops at the page that does not fit. The
/// tools reach the rest.
pub fn build_context_with(library_name: &str, topic: &str, papers: &[&Paper], fields: &[FieldDef], fulltext: &BTreeMap<String, (PaperFile, Vec<String>)>, attachments: &[(PaperFile, Vec<String>)], scope: &Scope, question: &str, known: &[Source], waiting: usize, room: &Budget) -> Context {
    let mut ctx = Context::default();
    let words = terms(question);
    let mut next = known.iter().filter_map(|s| s.label.get(1..).and_then(|n| n.parse::<usize>().ok())).max().unwrap_or(0);
    let mut labels: BTreeMap<&str, String> = BTreeMap::new();
    for p in papers {
        let label = match known.iter().find(|s| s.paper_id == p.id && s.library.is_empty()) {
            Some(source) => source.label.clone(),
            None => {
                next += 1;
                format!("P{next}")
            }
        };
        ctx.sources.push(Source { label: label.clone(), paper_id: p.id.clone(), title: p.title.clone(), ..Default::default() });
        labels.insert(p.id.as_str(), label);
    }
    let mut documents = String::new();

    match scope {
        Scope::Paper(id) => {
            if let Some(p) = papers.iter().find(|p| &p.id == id) {
                let tag = &labels[p.id.as_str()];
                documents.push_str("## 文献记录\n\n");
                documents.push_str(&record(tag, p, fields));
                ctx.full = 1;
                // The main text first, then each attachment, from one budget: a page that does not fit ends its file.
                let mut used = 0;
                let mut give = |documents: &mut String, file: &PaperFile, attachment: Option<usize>, pages: &[String]| {
                    let mark = attachment.map(|n| format!(" S{n}")).unwrap_or_default();
                    let mut given = GivenFile { file_id: file.id.clone(), title: file.title.clone(), attachment, pages: 0, pages_omitted: 0 };
                    for (i, page) in pages.iter().enumerate() {
                        if used + page.len() > room.paper {
                            given.pages_omitted = pages.len() - i;
                            break;
                        }
                        used += page.len();
                        documents.push_str(&page_entry(&format!("{tag}{mark}"), i + 1, page));
                        given.pages += 1;
                    }
                    given
                };
                match fulltext.get(id) {
                    Some((file, pages)) => {
                        documents.push_str("\n## 全文（逐页）\n");
                        // Without its reference list, as `read_fulltext` gives it: `list_references` has that.
                        ctx.files.push(give(&mut documents, file, None, &reflist::body(pages).pages));
                    }
                    None => documents.push_str("\n（这篇文献没有可读取的全文，只有上面的记录。）\n"),
                }
                for (n, (file, pages)) in attachments.iter().enumerate() {
                    documents.push_str(&format!("\n## 附件 S{}：{}（逐页）\n", n + 1, file.title));
                    if pages.is_empty() { documents.push_str("（这个附件没有读出文字。）\n") }
                    ctx.files.push(give(&mut documents, file, Some(n + 1), pages));
                }
                (ctx.pages, ctx.pages_omitted) = ctx.files.iter().fold((0, 0), |(given, left), file| (given + file.pages, left + file.pages_omitted));
            }
            ctx.sources.retain(|s| &s.paper_id == id);
        }
        Scope::Papers(ids) | Scope::Cited(ids) => {
            // Each paper's record and its main text, page by page. One budget, shared out evenly: the last paper is
            // read as far as the first, whatever their lengths.
            let each = room.paper / ids.len().max(1);
            for id in ids {
                let Some(p) = papers.iter().find(|p| &p.id == id) else { continue };
                let tag = &labels[p.id.as_str()];
                documents.push_str(&format!("## 文献 {tag}\n\n"));
                documents.push_str(&record(tag, p, fields));
                ctx.full += 1;
                match fulltext.get(id) {
                    Some((file, pages)) => {
                        documents.push_str(&format!("\n### {tag} 的全文（逐页）\n"));
                        let mut given = GivenFile { file_id: file.id.clone(), title: file.title.clone(), attachment: None, pages: 0, pages_omitted: 0 };
                        let mut used = 0;
                        let pages = reflist::body(pages).pages;
                        for (i, page) in pages.iter().enumerate() {
                            if used + page.len() > each {
                                given.pages_omitted = pages.len() - i;
                                break;
                            }
                            used += page.len();
                            documents.push_str(&page_entry(tag, i + 1, page));
                            given.pages += 1;
                        }
                        ctx.files.push(given);
                    }
                    None => documents.push_str(&format!("\n（{tag} 没有可读取的全文，只有上面的记录。）\n")),
                }
                documents.push('\n');
            }
            (ctx.pages, ctx.pages_omitted) = ctx.files.iter().fold((0, 0), |(given, left), file| (given + file.pages, left + file.pages_omitted));
            ctx.sources.retain(|s| ids.contains(&s.paper_id));
        }
        Scope::Library => {
            // Most relevant first; without any match the list keeps its order.
            let mut order: Vec<(f32, usize)> = papers
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let hay = format!("{} {} {} {} {}", p.title, p.abstract_text, p.tags.join(" "), p.notes, p.fields.values().flatten().cloned().collect::<Vec<_>>().join(" ")).to_lowercase();
                    (score(&hay, &words), i)
                })
                .collect();
            order.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            let mut full: Vec<usize> = vec![];
            let mut titles: Vec<usize> = vec![];
            let (mut used, mut used_titles) = (0, 0);
            for (_, i) in order {
                let text = record(&labels[papers[i].id.as_str()], papers[i], fields);
                if used + text.len() <= room.records {
                    used += text.len();
                    full.push(i);
                } else if used_titles + papers[i].title.len() + 24 <= room.titles {
                    used_titles += papers[i].title.len() + 24;
                    titles.push(i);
                } else {
                    ctx.omitted += 1;
                }
            }
            ctx.given = papers.iter().enumerate().map(|(i, p)| Given { paper_id: p.id.clone(), record: if full.contains(&i) { "full" } else if titles.contains(&i) { "title" } else { "omitted" }, pages: 0 }).collect();
            ctx.full = full.len();
            ctx.titles_only = titles.len();
            // Listed in the library's own order, so labels read in sequence.
            full.sort();
            titles.sort();
            documents.push_str("## 文献记录\n\n");
            for i in full {
                documents.push_str(&record(&labels[papers[i].id.as_str()], papers[i], fields));
                documents.push('\n');
            }
            if !titles.is_empty() {
                documents.push_str("## 仅列出题目的文献（篇幅所限，未附摘要）\n\n");
                for i in titles {
                    let p = papers[i];
                    documents.push_str(&format!("[{}] {}{}\n", labels[p.id.as_str()], p.title, p.year.map(|y| format!("（{y}）")).unwrap_or_default()));
                }
                documents.push('\n');
            }
            // Full-text pages that match the question.
            let mut hits: Vec<(f32, &str, usize, &str)> = vec![];
            if !words.is_empty() {
                for p in papers {
                    let Some((_, pages)) = fulltext.get(&p.id) else { continue };
                    for (n, page) in pages.iter().enumerate() {
                        let s = score(&page.to_lowercase(), &words);
                        if s > 0. { hits.push((s, p.id.as_str(), n, page.as_str())) }
                    }
                }
            }
            hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let mut used = 0;
            let mut chosen: Vec<(&str, usize, Cow<str>)> = vec![];
            // A page of references names the question's words many times and says nothing of them: what matches is asked
            // of the page without its entries. Most pages hit have none, and only a page that has is read so.
            let mut bodies: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            let mut hits: Vec<(f32, &str, usize, Cow<str>)> = hits
                .into_iter()
                .take(MAX_LIBRARY_PAGES)
                .filter_map(|(s, id, n, page)| {
                    if reflist::entries(page).is_empty() { return Some((s, id, n, Cow::Borrowed(page))) }
                    let body = bodies.entry(id).or_insert_with(|| reflist::body(&fulltext[id].1).pages)[n].clone();
                    let s = score(&body.to_lowercase(), &words);
                    (s > 0.).then_some((s, id, n, Cow::Owned(body)))
                })
                .collect();
            hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            for (_, id, n, page) in hits {
                if used + page.len() > room.pages { continue }
                used += page.len();
                chosen.push((id, n, page));
            }
            chosen.sort_by(|a, b| labels[a.0].len().cmp(&labels[b.0].len()).then(labels[a.0].cmp(&labels[b.0])).then(a.1.cmp(&b.1)));
            if !chosen.is_empty() {
                documents.push_str("## 与问题相关的全文页面\n");
                for (id, n, page) in &chosen {
                    documents.push_str(&page_entry(&labels[id], n + 1, page));
                }
            }
            ctx.pages = chosen.len();
            for (id, ..) in &chosen {
                if let Some(given) = ctx.given.iter_mut().find(|given| given.paper_id == *id) { given.pages += 1 }
            }
        }
    }

    let about = if topic.trim().is_empty() { String::new() } else { format!("这个文献库的主题：{}\n", topic.trim()) };
    let scope_line = match scope {
        // The whole text is below: read through a tool, it would stand in the request twice.
        Scope::Paper(_) if attachments.is_empty() && ctx.pages > 0 && ctx.pages_omitted == 0 => "用户正在阅读其中一篇文献，下面是它的记录和全文。全文已经全部在下面，不要再用 read_fulltext 或 read_fulltext_section 读这一篇。".to_string(),
        Scope::Paper(_) if attachments.is_empty() => "用户正在阅读其中一篇文献，下面是它的记录和全文。".to_string(),
        // The attachments are part of the paper: a supplementary figure or method is cited from its own file.
        Scope::Paper(id) => {
            let tag = ctx.sources.iter().find(|s| &s.paper_id == id).map_or("P1", |s| s.label.as_str());
            format!("用户正在阅读其中一篇文献，下面是它的记录、正文和 {} 个附件（补充材料）。附件的页面标为 [{tag} S1 p.2]：S1 是第一个附件，页码是附件自己的页码；正文的页面不带 S。回答时把正文和附件一起考虑，引用附件时照这样写出附件编号，例如 [{tag} S1 p.2 \"附件中的一句原文\"]。", attachments.len())
        }
        // Several papers side by side: the question is mostly a comparison, and each claim is the claim of one of them.
        Scope::Papers(_) => {
            let tags: Vec<&str> = ctx.sources.iter().map(|s| s.label.as_str()).collect();
            format!("用户正在并排阅读其中 {} 篇文献（{}），下面是每一篇的记录和全文，页面标为带文献标签的页码，例如 [{} p.3]。问题多半是在这几篇之间比较：逐篇给出依据，说清每句话出自哪一篇，不要把一篇的方法或结论安到另一篇上；两篇说法不同或互相矛盾时直接指出来；只问到其中一篇时，就只答那一篇。", tags.len(), tags.join("、"), tags.first().copied().unwrap_or("P1"))
        }
        Scope::Cited(_) => {
            let tags: Vec<&str> = ctx.sources.iter().map(|s| s.label.as_str()).collect();
            format!("用户在核查一处引用，下面是被引用的 {} 篇文献（{}）每一篇的记录和全文，页面标为带文献标签的页码，例如 [{} p.3]。引用它们的那篇文献不在下面，要看它的上下文时用工具读。逐篇给出依据，不要把一篇的结论安到另一篇上。", tags.len(), tags.join("、"), tags.first().copied().unwrap_or("P1"))
        }
        // The window asks about an empty list only when the library itself has no paper yet (#192).
        Scope::Library if papers.is_empty() && waiting > 0 => format!("文献库的列表里还没有文献：检索或共享带来的 {waiting} 篇都还在「筛选」里等用户判断。"),
        Scope::Library if papers.is_empty() => "文献库里还没有文献。".to_string(),
        Scope::Library => {
            let mut line = format!("下面是文献库中 {} 篇文献的记录", ctx.full);
            if ctx.titles_only > 0 { line.push_str(&format!("，另有 {} 篇只列出题目", ctx.titles_only)) }
            if ctx.omitted > 0 { line.push_str(&format!("，还有 {} 篇因篇幅未提供", ctx.omitted)) }
            if ctx.pages > 0 { line.push_str(&format!("，以及 {} 页与问题相关的全文", ctx.pages)) }
            line.push('。');
            if waiting > 0 { line.push_str(&format!("另有 {waiting} 篇检索或共享新带来的文献在「筛选」里等用户判断，不在这些记录里：用户问到刚检索到的、新来的文献时，用 list_papers 并把 screening 设为 pending 查它们（inbox 为 true）。")) }
            line
        }
    };
    ctx.instructions = format!("你是 Wisp Study 里的文献助手，帮助用户理解和整理文献库「{library_name}」。\n{about}{scope_line}\n\n{RULES}");
    // An empty library is where a library starts: the databases are where its papers are found, and only the person brings them in.
    // A new library whose first search brought papers in: they are where its answers are, before the databases.
    if matches!(scope, Scope::Library) && papers.is_empty() && waiting > 0 {
        ctx.instructions.push_str("\n\n列表还是空的，上面的规则按下面的理解：\n\
- 问题与文献有关时，先用 list_papers 并把 screening 设为 pending 读在「筛选」里等判断的文献（inbox 为 true），依据它们的题目和摘要回答，提到一篇文献时写出第一作者、年份；它们回答不了的，再用 search_online 在 PubMed、Europe PMC、Crossref、arXiv 里检索\n\
- 收录判断由用户在「筛选」里做出，判断之后文献才进入列表；你可以用 suggest_screening 提出建议。");
    } else if matches!(scope, Scope::Library) && papers.is_empty() {
        ctx.instructions.push_str("\n\n文献库还是空的，上面的规则按下面的理解：\n\
- 不要只说「文献库里没有相关信息」就停下：需要文献时用 search_online 在 PubMed、Europe PMC、Crossref、arXiv 里检索（检索式写得具体些，先试一两个来源），依据检索结果里的题目和摘要回答，提到一篇文献时写出第一作者、年份和题目（有 DOI 时附上）；没有检索到的文献不要凭印象列出。\n\
- 用户要把文献收进文献库时，用 save_search 保存检索式，再用 run_search 导入，导入前用户会在窗口里确认；也可以提醒用户用「检索」或「添加文献」。");
    }
    ctx.documents = documents;
    // A paper cited earlier that is not among these keeps its label too, one read in another library among them.
    for source in known {
        if !ctx.sources.iter().any(|s| s.paper_id == source.paper_id && s.library == source.library) { ctx.sources.push(source.clone()) }
    }
    ctx
}

/// Something an answer cites: a paper by its label, perhaps a page of its
/// full text, perhaps a sentence quoted from that page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Citation {
    pub label: String,
    /// The paper's attachment the page is of (`S2` is 2); `None` for its main text.
    pub file: Option<usize>,
    pub page: Option<usize>,
    /// The quoted sentence; empty when the answer gave none.
    pub quote: String,
}

/// What an answer cites, in order of first appearance.
pub fn citations(answer: &str) -> Vec<Citation> {
    let mut found: Vec<Citation> = vec![];
    for (_, cited) in citation_spans(answer) {
        // The same thing cited again is listed once.
        for citation in cited {
            if !found.contains(&citation) { found.push(citation) }
        }
    }
    found
}

/// Where an answer cites: each pair of brackets that names a paper, as
/// the bytes it takes (brackets included) and what it cites.
pub fn citation_spans(answer: &str) -> Vec<(std::ops::Range<usize>, Vec<Citation>)> {
    let mut spans = vec![];
    for (range, head, quote) in bracketed(answer) {
        // "[P3]", "[P3 p.5]", "[P3, p.5]", "[P1, P2]"
        let mut found: Vec<Citation> = vec![];
        for part in head.split([',', '，', ';', '、']) {
            let part = part.trim();
            let mut words = part.split_whitespace();
            let Some(first) = words.next() else { continue };
            // "[@P3 p.5]": a label written after the manuscript's `[@Key]`, as a smaller model does when it writes a manuscript.
            let first = first.strip_prefix('@').unwrap_or(first);
            // "p.3–4", a passage over a page break: where it begins.
            let page = |word: &str| {
                let word = word.trim_start_matches("p.").trim_start_matches('p');
                let (first, rest) = word.split_at(word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len()));
                let ranged = rest.strip_prefix(['-', '–', '—']).is_some_and(|last| !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()));
                (rest.is_empty() || ranged).then(|| first.parse::<usize>().ok()).flatten()
            };
            if first.starts_with('P') && first.len() > 1 && first[1..].bytes().all(|b| b.is_ascii_digit()) {
                // "[P3 S2 p.4]": page 4 of the paper's second attachment.
                let mut next = words.next();
                let file = next.and_then(|word| word.strip_prefix('S')).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0);
                if file.is_some() { next = words.next() }
                found.push(Citation { label: first.to_string(), file, page: next.and_then(page), quote: String::new() });
            } else if first.starts_with("p.") && words.next().is_none() && let (Some(page), Some(last)) = (page(first), found.last_mut()) {
                // "[P3, p.5]": the page belongs to the label before the comma.
                if last.page.is_none() { last.page = Some(page) }
            }
        }
        // The quotation belongs to the last paper named in its brackets.
        if let Some(last) = found.last_mut() { last.quote = quote.to_string() }
        if !found.is_empty() { spans.push((range, found)) }
    }
    spans
}

/// The pairs of brackets of an answer, one after another: the bytes each
/// takes (brackets included), what it holds before the sentence it quotes
/// (all of it when it quotes none), and that sentence. Only a quotation
/// that runs to the closing bracket is one. What names a paper there is the
/// reader's to say: a label (`citation_spans`), or a manuscript's key
/// written with the sentence a label has (`cite::convert_ai_citations`).
///
/// A bracket that was opened and not closed is no pair, and takes nothing
/// with it: in `[P2 "One."。 words [P1 "Two."]` the pair is the second
/// citation's, and the first bracket, its sentence and the words after it
/// are the text they were written as.
pub fn bracketed(answer: &str) -> Vec<(std::ops::Range<usize>, &str, &str)> {
    let mut found = vec![];
    let mut rest = answer;
    while let Some(open) = rest.find('[') {
        let start = answer.len() - rest.len() + open;
        rest = &rest[open + 1..];
        // `[P3 p.5 "a sentence"]`: the quotation may hold brackets of its own, so the
        // label ends at the `]` right after the closing quotation mark.
        let quoted = rest.find(['"', '“', '「']).filter(|at| !rest[..*at].contains(['[', ']'])).and_then(|at| {
            let mark = rest[at..].chars().next()?;
            let closing = match mark {
                '“' => '”',
                '「' => '」',
                _ => '"',
            };
            let start = at + mark.len_utf8();
            // The sentence ends at the first closing mark the bracket closes after. A mark before that one is
            // the sentence's own (`"the "hypoxic" response"`), unless a bracket opens after it: then that mark
            // closed the sentence of a citation whose bracket was left open, and what follows is the text.
            let mut from = start;
            loop {
                let end = from + rest[from..].find(closing)?;
                if from > start && rest[from..end].contains('[') { return None }
                let tail = &rest[end + closing.len_utf8()..];
                if let Some(close) = tail.find(']').filter(|close| tail[..*close].trim().is_empty()) { return Some((&rest[..at], rest[start..end].trim(), end + closing.len_utf8() + close)) }
                from = end + closing.len_utf8();
            }
        });
        let (head, quote, close) = match quoted {
            Some(parts) => parts,
            None => {
                let Some(close) = rest.find(']') else { break };
                // Another bracket opens before this one closes: the pair is that one's, read next.
                if rest[..close].contains('[') { continue }
                (&rest[..close], "", close)
            }
        };
        rest = &rest[close + 1..];
        found.push((start..answer.len() - rest.len(), head, quote));
    }
    found
}

/// A passage of a paper as a question hands it to the model: written the
/// way answers cite, so that an answer can point back at it. The marks a
/// quotation is closed by are taken out of the passage. One that runs on
/// over a page break names the pages it stands on (`p.3–4`): `page` is the
/// 1-based page it begins on, `last` the one it ends on.
pub fn quoted_passage(label: &str, file: Option<usize>, page: usize, last: usize, text: &str) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().map(|c| if matches!(c, '"' | '“' | '”') { '\'' } else { c }).collect();
    let file = file.map(|n| format!(" S{n}")).unwrap_or_default();
    let pages = if last > page { format!("{page}–{last}") } else { page.to_string() };
    format!("[{label}{file} p.{pages} \"{text}\"]")
}

/// How a quotation in an answer stands against the text of the paper it names.
#[derive(Clone, Debug, PartialEq)]
pub enum Quoted {
    /// Word for word where the answer says: on the page named, or in the abstract.
    Found,
    /// Word for word, but on this page (1-based) and not the one named.
    Elsewhere(usize),
    /// Only its beginning is in the text: on this page, and this share of it (0 to 1).
    Begins(usize, f32),
    /// Nowhere in the text.
    Missing,
    /// The paper has no text to look in, and the quotation is not in its abstract.
    NoText,
}

/// The least of a quotation that counts as its beginning, in compared characters.
const BEGINNING: usize = 20;

/// Look a quotation up in the paper it is said to be from. Letters and
/// digits are compared and nothing else (`bare`), so line breaks and
/// hyphenation do not matter and a changed word or number does. This says
/// whether the words are there: whether they bear out the claim made with
/// them is for the reader.
pub fn check_quote(quote: &str, page: Option<usize>, paper: &Paper, pages: Option<&[String]>) -> Quoted {
    let wanted = bare(quote);
    if wanted.is_empty() { return Quoted::Missing }
    let in_record = bare(&paper.abstract_text).contains(&wanted) || bare(&paper.title).contains(&wanted);
    let Some(pages) = pages else { return if in_record { Quoted::Found } else { Quoted::NoText } };
    let pages: Vec<String> = pages.iter().map(|page| bare(page)).collect();
    let named = page.and_then(|page| page.checked_sub(1)).filter(|at| *at < pages.len());
    if named.is_some_and(|at| pages[at].contains(&wanted)) || (page.is_none() && in_record) { return Quoted::Found }
    if let Some(at) = pages.iter().position(|page| page.contains(&wanted)) { return if page.is_some() { Quoted::Elsewhere(at + 1) } else { Quoted::Found } }
    if in_record { return Quoted::Found }
    // How far each page goes along with the quotation from its first character on; the page named wins a tie.
    let letters: Vec<char> = wanted.chars().collect();
    let reach = |page: &String| {
        let (mut low, mut high) = (0, letters.len());
        while low < high {
            let middle = (low + high).div_ceil(2);
            if page.contains(&letters[..middle].iter().collect::<String>()) { low = middle } else { high = middle - 1 }
        }
        low
    };
    let best = pages.iter().enumerate().map(|(at, page)| (reach(page), named == Some(at), at)).max_by_key(|(reach, named, at)| (*reach, *named, std::cmp::Reverse(*at)));
    match best {
        Some((reach, _, at)) if reach >= BEGINNING.min(letters.len()) && reach < letters.len() => Quoted::Begins(at + 1, reach as f32 / letters.len() as f32),
        _ => Quoted::Missing,
    }
}

/// An answer about a paper as a passage for that paper's notes. A label
/// means something only in its conversation, so the paper's own goes
/// (`[P1 p.5 "…"]` becomes `[p.5 "…"]`) and another paper's gives way to
/// its title; pages and quotations stay. The last line says what this is:
/// a model's reading, which nobody has checked against the paper. The words
/// around the answer are those of the interface's language (`english`):
/// the note is the person's from here on, and nothing reads them back.
pub fn note_from_answer(question: &str, answer: &str, sources: &[Source], paper_id: &str, date: &str, english: bool) -> String {
    let mut body = String::with_capacity(answer.len());
    let mut rest = answer.trim();
    while let Some(open) = rest.find('[') {
        body.push_str(&rest[..open]);
        rest = &rest[open + 1..];
        // What stands before a quotation, or the whole of the brackets: the labels are here.
        let end = rest.find([']', '"', '“', '「']).unwrap_or(rest.len());
        let separates = |c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '、');
        let (mut head, mut word, mut dropped) = (String::new(), String::new(), false);
        for c in rest[..end].chars().chain([' ']) {
            if !separates(c) {
                word.push(c);
                continue;
            }
            if !word.is_empty() {
                match sources.iter().find(|source| source.label == word) {
                    Some(source) if source.paper_id == paper_id => dropped = true,
                    Some(source) => {
                        head.push_str(&format!("《{}》", source.title));
                        dropped = false;
                    }
                    None => {
                        head.push_str(&word);
                        dropped = false;
                    }
                }
                word.clear();
            }
            // What separated a label that went from the next word goes with it.
            if !dropped { head.push(c) }
        }
        head.pop();
        rest = &rest[end..];
        let closes = rest.starts_with(']');
        let head = if closes { head.trim_matches(separates) } else { head.trim_start_matches(separates) };
        if head.is_empty() && closes {
            // `[P1]` alone: nothing is left to say, and the space before it goes too.
            rest = &rest[1..];
            let kept = body.trim_end_matches(' ').len();
            body.truncate(kept);
        } else {
            body.push('[');
            body.push_str(head);
        }
    }
    body.push_str(rest);
    let question = question.split_whitespace().collect::<Vec<_>>().join(" ");
    if english {
        let asked = if question.is_empty() { String::new() } else { format!("Q: {question}\n") };
        return format!("{asked}{}\n({date}, from a question · the model's answer, not checked against the paper)", body.trim());
    }
    let asked = if question.is_empty() { String::new() } else { format!("问：{question}\n") };
    format!("{asked}{}\n（{date} 提问所得 · 模型的回答，未核对原文）", body.trim())
}

// ---- requests

#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
    /// The profile's own proxy setting, for whoever sends the request.
    pub proxy: String,
}

/// Models whose safety classifiers can decline a request, and for which the
/// API can then rerun it on another model inside the same call.
const FALLBACK_MODELS: [&str; 5] = ["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];

/// Claude models that cannot stop thinking: a request that tries is refused,
/// so "off" becomes the lowest effort for them.
const ALWAYS_THINKING: [&str; 3] = ["claude-fable", "claude-mythos", "claude-opus-5-5"];

/// Put the profile's thinking setting into a request body. Nothing is sent
/// for the default, so a service that knows none of these parameters still
/// answers. The three protocols, and the services behind the OpenAI one,
/// each spell it their own way.
fn apply_effort(profile: &Profile, base: &str, body: &mut Value) {
    let (effort, model) = (profile.effort.trim(), profile.model.trim());
    if effort.is_empty() || !EFFORTS.iter().any(|(key, _)| *key == effort) { return }
    // Chat completions and Responses know three levels; the two above them are the highest of those.
    let level = if matches!(effort, "xhigh" | "max") { "high" } else { effort };
    match (profile.protocol, effort) {
        (Protocol::Anthropic, "off") => {
            if ALWAYS_THINKING.iter().any(|name| model.contains(name)) {
                body["output_config"] = json!({"effort": "low"});
            } else if model.contains("claude-sonnet-5-5") {
                // Its way of not thinking; it takes no other field beside it.
                body["thinking"] = json!({"type": "between_tools"});
            } else {
                body["thinking"] = json!({"type": "disabled"});
            }
        }
        (Protocol::Anthropic, _) => {
            body["thinking"] = json!({"type": "adaptive"});
            body["output_config"] = json!({"effort": effort});
        }
        (Protocol::OpenAI, "off") => {
            if base.contains("api.openai.com") {
                body["reasoning_effort"] = json!("none");
            } else if base.contains("dashscope") || base.contains("siliconflow") {
                body["enable_thinking"] = json!(false);
            } else {
                // DeepSeek, 火山方舟, 智谱 and Kimi turn thinking off this way.
                body["thinking"] = json!({"type": "disabled"});
            }
        }
        (Protocol::OpenAI, _) => body["reasoning_effort"] = json!(level),
        (Protocol::Responses, _) => body["reasoning"] = json!({"effort": if effort == "off" { "none" } else { level }}),
    }
}

/// A question as it goes on the wire; the same for every protocol.
pub fn user_message(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

/// A picture that goes with a question.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageData {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`: what every protocol takes.
    pub media_type: String,
    /// The file's bytes in base64.
    pub data: String,
}

/// A question with pictures, as each protocol carries them. Without
/// pictures it is `user_message`; without text only the pictures go.
pub fn user_message_with(protocol: Protocol, text: &str, images: &[ImageData]) -> Value {
    if images.is_empty() { return user_message(text) }
    let url = |image: &ImageData| format!("data:{};base64,{}", image.media_type, image.data);
    let mut content: Vec<Value> = match protocol {
        // Claude reads a picture best when it comes before the question about it.
        Protocol::Anthropic => images.iter().map(|image| json!({"type": "image", "source": {"type": "base64", "media_type": image.media_type, "data": image.data}})).collect(),
        Protocol::OpenAI => images.iter().map(|image| json!({"type": "image_url", "image_url": {"url": url(image)}})).collect(),
        Protocol::Responses => images.iter().map(|image| json!({"type": "input_image", "image_url": url(image)})).collect(),
    };
    if !text.trim().is_empty() {
        match protocol {
            Protocol::Anthropic => content.push(json!({"type": "text", "text": text})),
            Protocol::OpenAI => content.insert(0, json!({"type": "text", "text": text})),
            Protocol::Responses => content.insert(0, json!({"type": "input_text", "text": text})),
        }
    }
    json!({"role": "user", "content": content})
}

/// Whether any message on the wire carries a picture (in any protocol's shape).
pub fn wire_has_images(wire: &[Value]) -> bool {
    wire.iter().any(|message| {
        message
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| blocks.iter().any(|block| matches!(block.get("type").and_then(Value::as_str), Some("image" | "image_url" | "input_image"))))
    })
}

/// Whether a service's refusal says the chosen model does not accept pictures.
/// Meaningful only when the request carried at least one image (`wire_has_images`).
pub fn image_unsupported(error: &str) -> bool {
    let lower = error.to_lowercase();
    const DIRECT: [&str; 38] = [
        "chatcompletionrequestcontent",
        "image_url is only supported",
        "image_url is not supported",
        "input_image is not supported",
        "input tag 'image'",
        "unknown variant `image_url`",
        "unknown variant `image`",
        "unknown variant 'image_url'",
        "unknown variant 'image'",
        "does not support image",
        "does not support vision",
        "does not support multimodal",
        "not support image",
        "not support vision",
        "not support multimodal",
        "image input is not supported",
        "image inputs are not supported",
        "image is not supported",
        "images are not supported",
        "vision is not supported",
        "vision not supported",
        "multimodal is not supported",
        "not a multimodal",
        "not a vision",
        "cannot read image",
        "cannot process image",
        "no image input",
        "only text input",
        "text-only model",
        "不支持图片",
        "不支持图像",
        "不支持视觉",
        "不支持多模态",
        "非视觉模型",
        "非多模态",
        "仅支持文本",
        "无法识别图片",
        "不能识别图片",
    ];
    if DIRECT.iter().any(|needle| lower.contains(needle)) { return true }
    (lower.contains("image_url") || lower.contains("input_image") || lower.contains("type 'image'") || lower.contains("type \"image\""))
        && (lower.contains("unsupported") || lower.contains("not supported") || lower.contains("invalid") || lower.contains("expected"))
}

/// Bytes as standard base64, padded: how a picture travels in a request.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { TABLE[(n >> shift & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// OpenCode Go wants every request to name a session (`x-opencode-session`) and refuses one without
/// (HTTP 400); the same name for as long as the app runs, so its requests are known as one client's.
fn opencode_session(base: &str, headers: &mut Vec<(String, String)>) {
    static SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if !crate::provider::is_opencode_go(base) { return }
    headers.push(("x-opencode-session".to_string(), SESSION.get_or_init(|| crate::model::new_id("wisp")).clone()));
    headers.push(("user-agent".to_string(), format!("wisp-study/{}", env!("CARGO_PKG_VERSION"))));
}

/// An answer already given, when a conversation is replayed to another protocol.
pub fn assistant_message(text: &str) -> Value {
    json!({"role": "assistant", "content": text})
}

/// The streaming request for one step of a conversation. `wire` is the
/// conversation so far in the profile's protocol: questions, the model's
/// turns exactly as it sent them, and tool results. It only ever grows, so
/// the prefix stays cacheable and the model's thinking blocks stay valid.
pub fn chat_request(profile: &Profile, ctx: &Context, wire: &[Value], tools: &[ToolDef]) -> Result<HttpRequest, String> {
    chat_request_with(profile, ctx, wire, tools, &[])
}

/// The same with tools from outside the catalog after the library's: the connectors' and the skills'.
pub fn chat_request_with(profile: &Profile, ctx: &Context, wire: &[Value], tools: &[ToolDef], more: &[crate::connector::Tool]) -> Result<HttpRequest, String> {
    let tools: Vec<(&str, &str, &Value)> = tools.iter().map(|t| (t.name, t.description, &t.input_schema)).chain(more.iter().map(|t| (t.name.as_str(), t.description.as_str(), &t.input_schema))).collect();
    let key = profile.key();
    if key.is_empty() { return Err("还没有配置 API Key。请在「设置 › AI」里填写，或设置对应的环境变量。".into()) }
    if profile.model.trim().is_empty() { return Err("请在「设置 › AI」里填写模型名称。".into()) }
    let base = profile.base_url.trim().trim_end_matches('/');
    if !base.starts_with("https://") && !base.starts_with("http://") { return Err("模型服务地址应以 https:// 或 http:// 开头。".into()) }
    match profile.protocol {
        Protocol::Anthropic => {
            let mut headers = vec![("x-api-key".to_string(), key), ("anthropic-version".to_string(), "2026-10-21".to_string()), ("content-type".to_string(), "application/json".to_string())];
            let mut body = json!({
                "model": profile.model.trim(),
                // Streaming, so a long answer has room; thinking is the model's default unless the profile says otherwise.
                "max_tokens": 64000,
                "stream": true,
                // The documents come last in the system prompt with a cache breakpoint: follow-up
                // questions in the same conversation read them from the cache.
                "system": [
                    {"type": "text", "text": ctx.instructions},
                    {"type": "text", "text": ctx.documents, "cache_control": {"type": "ephemeral"}},
                ],
                "messages": wire,
            });
            if !tools.is_empty() {
                body["tools"] = tools.iter().map(|(name, description, schema)| json!({"name": name, "description": description, "input_schema": schema})).collect();
            }
            apply_effort(profile, base, &mut body);
            // Only on Anthropic's own API: the other platforms and proxies reject these parameters.
            if base == ANTHROPIC_BASE {
                // The steps of a tool loop resend the conversation; cache it up to the last block.
                body["cache_control"] = json!({"type": "ephemeral"});
                if FALLBACK_MODELS.contains(&profile.model.trim()) {
                    headers.push(("anthropic-beta".to_string(), "server-side-fallback-2026-07-01".to_string()));
                    body["fallbacks"] = json!("default");
                }
            }
            opencode_session(base, &mut headers);
            Ok(HttpRequest { url: format!("{base}/v1/messages"), headers, body, proxy: profile.proxy.trim().to_string() })
        }
        Protocol::OpenAI => {
            let mut all = vec![json!({"role": "system", "content": format!("{}\n\n{}", ctx.instructions, ctx.documents)})];
            all.extend(wire.iter().cloned());
            let mut body = json!({"model": profile.model.trim(), "stream": true, "messages": all});
            if !tools.is_empty() {
                body["tools"] = tools.iter().map(|(name, description, schema)| json!({"type": "function", "function": {"name": name, "description": description, "parameters": schema}})).collect();
            }
            apply_effort(profile, base, &mut body);
            let mut headers = vec![("authorization".to_string(), format!("Bearer {key}")), ("content-type".to_string(), "application/json".to_string())];
            opencode_session(base, &mut headers);
            Ok(HttpRequest { url: format!("{base}/chat/completions"), headers, body, proxy: profile.proxy.trim().to_string() })
        }
        Protocol::Responses => {
            let mut body = json!({
                "model": profile.model.trim(),
                "stream": true,
                "instructions": format!("{}\n\n{}", ctx.instructions, ctx.documents),
                "input": wire,
                // Nothing is kept on the service: the conversation is sent whole each time, and the
                // model's reasoning comes back encrypted so that it can be handed in again with it.
                "store": false,
                "include": ["reasoning.encrypted_content"],
            });
            if !tools.is_empty() {
                body["tools"] = tools.iter().map(|(name, description, schema)| json!({"type": "function", "name": name, "description": description, "parameters": schema})).collect();
            }
            apply_effort(profile, base, &mut body);
            let mut headers = vec![("authorization".to_string(), format!("Bearer {key}")), ("content-type".to_string(), "application/json".to_string())];
            opencode_session(base, &mut headers);
            Ok(HttpRequest { url: format!("{base}/responses"), headers, body, proxy: profile.proxy.trim().to_string() })
        }
    }
}

/// The tools a conversation's requests carry, as they were sent. A service reads the table near the head of
/// every request and keeps what it read: with a tool taken out of the middle it reads everything after that anew
/// (some 16,000 tokens on DeepSeek and on Kimi, measured with the `cache_probe` example), with one added at the
/// end only the conversation. So a conversation's table only grows. What it was given stays as it was sent when
/// it is no longer on offer (a call of it then fails and says why); what comes on offer later is added after it,
/// and only when a question is asked (`offer`), never between the steps of an answer, but for a tool of a group
/// (`tools::table`) the answer has just named, which is added at the end (`add`): measured with `cache_probe --tools
/// shift`, the request after a tool came in at the end of 64 was read 98% from the cache on Claude Haiku 5.5.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    tools: Vec<crate::connector::Tool>,
}

impl Table {
    /// What is on offer when a question is asked: the library's tools, then those from outside it. One the table
    /// does not have goes to its end; one it has is given as it is now, in its place (the skills `use_skill` lists).
    pub fn offer(&mut self, library: &[ToolDef], outside: &[crate::connector::Tool]) {
        let library = library.iter().map(|tool| crate::connector::Tool { name: tool.name.into(), tool: tool.name.into(), description: tool.description.into(), input_schema: tool.input_schema.clone(), read_only: !tool.writes });
        for tool in library.chain(outside.iter().cloned()) {
            match self.tools.iter_mut().find(|known| known.name == tool.name) {
                Some(known) => *known = tool,
                None => self.tools.push(tool),
            }
        }
    }

    /// Between the steps of an answer: the tools of `library` the table does not have yet, at its end. One it has
    /// stays as it was sent.
    pub fn add(&mut self, library: &[ToolDef]) {
        for tool in library {
            if self.has(tool.name) { continue }
            self.tools.push(crate::connector::Tool { name: tool.name.into(), tool: tool.name.into(), description: tool.description.into(), input_schema: tool.input_schema.clone(), read_only: !tool.writes });
        }
    }

    /// The table as a request carries it (`chat_request_with`).
    pub fn tools(&self) -> &[crate::connector::Tool] {
        &self.tools
    }

    pub fn has(&self, name: &str) -> bool {
        self.tools.iter().any(|tool| tool.name == name)
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// The context is built anew, and with it what the model is given: the next question starts the table again.
    pub fn clear(&mut self) {
        self.tools.clear();
    }
}

// ---- the streamed turn

/// A tool the model asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The arguments; `Err` when what the model sent is not a JSON object.
    pub args: Result<Value, String>,
}

/// One turn of the model, read to its end.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// The turn as it goes back on the wire; `Null` when the model sent
    /// nothing. One message for Claude and chat completions; for the
    /// Responses API an array of output items (see `wire`).
    pub message: Value,
    pub calls: Vec<ToolCall>,
    /// The protocol's stop reason; "end" when the stream gave none.
    pub stop: String,
}

impl Turn {
    /// What the turn adds to the conversation on the wire.
    pub fn wire(&self) -> Vec<Value> {
        match &self.message {
            Value::Null => vec![],
            Value::Array(items) => items.clone(),
            message => vec![message.clone()],
        }
    }

    /// Whether the calls may run: not when the turn was cut off or declined,
    /// since a call's arguments may then be half written.
    pub fn runnable(&self) -> bool {
        !matches!(self.stop.as_str(), "max_tokens" | "length" | "refusal" | "content_filter" | "model_context_window_exceeded")
    }
}

/// What the app hears from a request in flight.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    /// More of the answer's text.
    Text(String),
    /// The service was busy or unreachable and is being asked again: which try this is, and why.
    Retrying(usize, String),
    /// The tokens the service counted for the request, when it says: what the app's own estimate is corrected by (`compact`),
    /// and what a question is said to have used (`usage`).
    Used(crate::usage::Usage),
    Done(Turn),
    Error(String),
}

fn push_text(value: &mut Value, more: &str) {
    match value {
        Value::String(text) => text.push_str(more),
        other => *other = json!(more),
    }
}

/// Reads the server-sent events of one turn. Every protocol puts a complete
/// JSON object on every `data:` line.
pub struct TurnReader {
    protocol: Protocol,
    /// Anthropic: the content blocks as they arrive, by index, with the
    /// pieces of each tool call's JSON beside them.
    blocks: Vec<Value>,
    inputs: Vec<String>,
    /// OpenAI: the text, and (id, name, arguments) of each tool call.
    text: String,
    /// OpenAI: the thinking a service sends beside the text (`reasoning_content`: DeepSeek, Kimi, GLM).
    reasoning: String,
    calls: Vec<(String, String, String)>,
    stop: String,
    /// The tokens of the request and of the answer, as the service counted them.
    used: Option<crate::usage::Usage>,
}

impl TurnReader {
    pub fn new(protocol: Protocol) -> TurnReader {
        TurnReader { protocol, blocks: vec![], inputs: vec![], text: String::new(), reasoning: String::new(), calls: vec![], stop: String::new(), used: None }
    }

    /// The tokens the service counted, once it has said: those of the request (what it read from its cache among
    /// them, and apart where it says) and those of the answer.
    pub fn used(&self) -> Option<crate::usage::Usage> {
        self.used
    }

    /// One line of the stream: the answer text it adds, if any. `Err` is an
    /// error the service reported inside the stream.
    pub fn line(&mut self, line: &str) -> Result<Option<String>, String> {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Ok(None) };
        if data.is_empty() || data == "[DONE]" { return Ok(None) }
        let Ok(value) = serde_json::from_str::<Value>(data) else { return Ok(None) };
        if let Some(message) = value["error"]["message"].as_str() { return Err(message.to_string()) }
        match self.protocol {
            Protocol::Anthropic => {
                let index = value["index"].as_u64().unwrap_or(0) as usize;
                match value["type"].as_str() {
                    Some("content_block_start") => {
                        while self.blocks.len() <= index {
                            self.blocks.push(Value::Null);
                            self.inputs.push(String::new());
                        }
                        self.blocks[index] = value["content_block"].clone();
                    }
                    Some("content_block_delta") if index < self.blocks.len() => {
                        let delta = &value["delta"];
                        match delta["type"].as_str() {
                            Some("text_delta") => {
                                let text = delta["text"].as_str().unwrap_or("");
                                push_text(&mut self.blocks[index]["text"], text);
                                if !text.is_empty() { return Ok(Some(text.to_string())) }
                            }
                            Some("input_json_delta") => self.inputs[index].push_str(delta["partial_json"].as_str().unwrap_or("")),
                            // Thinking goes back to the model unchanged with the next step, signature included.
                            Some("thinking_delta") => push_text(&mut self.blocks[index]["thinking"], delta["thinking"].as_str().unwrap_or("")),
                            Some("signature_delta") => self.blocks[index]["signature"] = delta["signature"].clone(),
                            _ => {}
                        }
                    }
                    Some("message_start") => {
                        let usage = &value["message"]["usage"];
                        let read: u64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().filter_map(|key| usage[*key].as_u64()).sum();
                        if read > 0 { self.used = Some(crate::usage::Usage { input: read as usize, cached: usage["cache_read_input_tokens"].as_u64().map(|n| n as usize), ..Default::default() }) }
                    }
                    Some("message_delta") => {
                        if let Some(reason) = value["delta"]["stop_reason"].as_str() { self.stop = reason.to_string() }
                        // The answer's tokens come with its end.
                        if let (Some(used), Some(written)) = (self.used.as_mut(), value["usage"]["output_tokens"].as_u64()) { used.output = written as usize }
                    }
                    _ => {}
                }
            }
            Protocol::Responses => match value["type"].as_str() {
                Some("response.output_text.delta") => {
                    if let Some(text) = value["delta"].as_str() && !text.is_empty() { return Ok(Some(text.to_string())) }
                }
                // Each finished item whole: a message, a function call with its arguments, a reasoning item.
                Some("response.output_item.done") => {
                    let index = value["output_index"].as_u64().unwrap_or(self.blocks.len() as u64) as usize;
                    while self.blocks.len() <= index { self.blocks.push(Value::Null) }
                    self.blocks[index] = value["item"].clone();
                }
                Some("response.completed") => {
                    self.stop = "stop".into();
                    let usage = &value["response"]["usage"];
                    if let Some(read) = usage["input_tokens"].as_u64() {
                        let count = |value: &Value| value.as_u64().unwrap_or(0) as usize;
                        self.used = Some(crate::usage::Usage { input: read as usize, cached: usage["input_tokens_details"]["cached_tokens"].as_u64().map(|n| n as usize), output: count(&usage["output_tokens"]), reasoning: count(&usage["output_tokens_details"]["reasoning_tokens"]) });
                    }
                }
                Some("response.incomplete") => {
                    self.stop = match value["response"]["incomplete_details"]["reason"].as_str() {
                        Some("content_filter") => "content_filter",
                        _ => "length",
                    }
                    .into();
                }
                Some("response.failed") => return Err(value["response"]["error"]["message"].as_str().unwrap_or("模型服务没有完成这次回答。").to_string()),
                Some("error") => return Err(value["message"].as_str().unwrap_or("模型服务返回了错误。").to_string()),
                _ => {}
            },
            Protocol::OpenAI => {
                let choice = &value["choices"][0];
                // A service that counts says so with the last chunk, beside the choices or inside one (Kimi).
                let usage = if value["usage"].is_object() { &value["usage"] } else { &choice["usage"] };
                if let Some(read) = usage["prompt_tokens"].as_u64() {
                    let count = |value: &Value| value.as_u64().unwrap_or(0) as usize;
                    // What was read from the service's cache: DeepSeek's own field, else OpenAI's.
                    let cached = usage["prompt_cache_hit_tokens"].as_u64().or(usage["prompt_tokens_details"]["cached_tokens"].as_u64()).map(|n| n as usize);
                    self.used = Some(crate::usage::Usage { input: read as usize, cached, output: count(&usage["completion_tokens"]), reasoning: count(&usage["completion_tokens_details"]["reasoning_tokens"]) });
                }
                if let Some(reason) = choice["finish_reason"].as_str() { self.stop = reason.to_string() }
                for call in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
                    let index = call["index"].as_u64().unwrap_or(self.calls.len().saturating_sub(1) as u64) as usize;
                    while self.calls.len() <= index { self.calls.push(Default::default()) }
                    let (id, name, arguments) = &mut self.calls[index];
                    if let Some(value) = call["id"].as_str() && !value.is_empty() { *id = value.to_string() }
                    name.push_str(call["function"]["name"].as_str().unwrap_or(""));
                    arguments.push_str(call["function"]["arguments"].as_str().unwrap_or(""));
                }
                // Kept to be sent back: DeepSeek refuses (400) a request with tools whose earlier turns lack it.
                if let Some(thinking) = choice["delta"]["reasoning_content"].as_str() { self.reasoning.push_str(thinking) }
                if let Some(text) = choice["delta"]["content"].as_str() && !text.is_empty() {
                    self.text.push_str(text);
                    return Ok(Some(text.to_string()));
                }
            }
        }
        Ok(None)
    }

    /// The turn, once the stream has ended.
    pub fn finish(self) -> Turn {
        let parse = |raw: &str| -> Result<Value, String> {
            if raw.trim().is_empty() { return Ok(json!({})) }
            match serde_json::from_str::<Value>(raw) {
                Ok(value) if value.is_object() => Ok(value),
                Ok(_) => Err("工具参数应为一个 JSON 对象。".into()),
                Err(err) => Err(format!("工具参数不是有效的 JSON：{err}")),
            }
        };
        let stop = if self.stop.is_empty() { "end".to_string() } else { self.stop };
        let mut calls = vec![];
        match self.protocol {
            Protocol::Anthropic => {
                // When another model took over mid-answer, what the first one thought and
                // called before the `fallback` block is not sent back, and its calls do not run.
                let boundary = self.blocks.iter().rposition(|b| b["type"] == "fallback").unwrap_or(0);
                let mut kept = vec![];
                for (index, mut block) in self.blocks.into_iter().enumerate() {
                    let kind = block["type"].as_str().unwrap_or("").to_string();
                    if index < boundary && matches!(kind.as_str(), "thinking" | "redacted_thinking" | "tool_use") { continue }
                    match kind.as_str() {
                        "tool_use" => {
                            let args = parse(&self.inputs[index]);
                            block["input"] = args.clone().unwrap_or_else(|_| json!({}));
                            calls.push(ToolCall { id: block["id"].as_str().unwrap_or("").to_string(), name: block["name"].as_str().unwrap_or("").to_string(), args });
                        }
                        // The API rejects an empty text block when it is sent back.
                        "text" if block["text"].as_str().unwrap_or("").is_empty() => continue,
                        "" => continue,
                        _ => {}
                    }
                    kept.push(block);
                }
                let message = if kept.is_empty() { Value::Null } else { json!({"role": "assistant", "content": kept}) };
                Turn { message, calls, stop }
            }
            Protocol::Responses => {
                // The output items go back as they came, reasoning included: the service
                // wants a function call handed in again together with the reasoning before it.
                let items: Vec<Value> = self.blocks.into_iter().filter(|item| !item.is_null()).collect();
                for item in items.iter().filter(|item| item["type"] == "function_call") {
                    calls.push(ToolCall { id: item["call_id"].as_str().unwrap_or("").to_string(), name: item["name"].as_str().unwrap_or("").to_string(), args: parse(item["arguments"].as_str().unwrap_or("")) });
                }
                // The stream names no reason for stopping to call tools; the calls themselves say it.
                let stop = if stop == "stop" && !calls.is_empty() { "tool_calls".to_string() } else { stop };
                Turn { message: if items.is_empty() { Value::Null } else { Value::Array(items) }, calls, stop }
            }
            Protocol::OpenAI => {
                let mut wire_calls = vec![];
                for (n, (id, name, arguments)) in self.calls.into_iter().enumerate() {
                    if name.is_empty() { continue }
                    // Some compatible servers leave the id out.
                    let id = if id.is_empty() { format!("call_{n}") } else { id };
                    let args = parse(&arguments);
                    wire_calls.push(json!({"id": id, "type": "function", "function": {"name": name, "arguments": if args.is_ok() && !arguments.trim().is_empty() { arguments } else { "{}".to_string() }}}));
                    calls.push(ToolCall { id, name, args });
                }
                let message = if self.text.is_empty() && wire_calls.is_empty() {
                    Value::Null
                } else {
                    let mut message = json!({"role": "assistant", "content": if self.text.is_empty() { Value::Null } else { json!(self.text) }});
                    if !wire_calls.is_empty() { message["tool_calls"] = json!(wire_calls) }
                    // The service's own thinking goes back with its turn, as it sent it; only a service that sent it gets it.
                    if !self.reasoning.is_empty() { message["reasoning_content"] = json!(self.reasoning) }
                    message
                };
                Turn { message, calls, stop }
            }
        }
    }
}

/// A page of a paper's full text as a context's documents hold it, under the mark it is cited by.
fn page_entry(mark: &str, page: usize, text: &str) -> String {
    format!("\n[{mark} p.{page}]\n{}\n", text.trim())
}

/// The tools that hand out a paper's full text: what they bring is not given a second time while the
/// conversation holds it (`without_held`).
pub const READS: [&str; 2] = ["read_fulltext", "read_fulltext_section"];

/// Numbers as a reader is told them: `1–4、7`.
fn ranges(numbers: &[u64]) -> String {
    let mut out: Vec<(u64, u64)> = vec![];
    for n in numbers {
        match out.last_mut() {
            Some((_, last)) if *last + 1 == *n => *last = *n,
            _ => out.push((*n, *n)),
        }
    }
    out.into_iter().map(|(from, to)| if from == to { from.to_string() } else { format!("{from}–{to}") }).collect::<Vec<_>>().join("、")
}

/// What a tool read of a paper's full text (`READS`), without what the conversation still holds whole: a page
/// that stands in the documents it began with (`Context::documents`) or in a result still on the wire
/// (`earlier`: `compact::results`) is told to be there and not given again, so that a paper read once is not
/// read into the window a second and a third time. Told by the words themselves, not by a record of what was
/// read: a result that was cut since (`compact::trim_results`) holds them no longer, and the page is given.
/// A part read paragraph by paragraph is taken out only whole, when every paragraph of the call is held.
/// `None` when the result stands as it is.
pub fn without_held(name: &str, output: &str, documents: &str, earlier: &[&str]) -> Option<String> {
    let mut value: Value = serde_json::from_str(output).ok()?;
    let label = value["label"].as_str().unwrap_or("").to_string();
    // As a result carries a text: a string of JSON, which a result on the wire holds letter for letter.
    let on_wire = |text: &str| {
        let written = Value::String(text.to_string()).to_string();
        earlier.iter().any(|result| result.contains(&written))
    };
    const THERE: &str = "的原文还在这次对话里（开头给出的材料，或此前的工具结果），这里不再重复给出：直接依据那里的文字作答和引用";
    match name {
        "read_fulltext" => {
            let pages = value["pages"].as_array()?;
            let held = |page: &Value| {
                let (Some(n), Some(text)) = (page["page"].as_u64(), page["text"].as_str()) else { return false };
                (!label.is_empty() && documents.contains(&page_entry(&label, n as usize, text))) || on_wire(text)
            };
            let (there, given): (Vec<&Value>, Vec<&Value>) = pages.iter().partition(|page| held(page));
            if there.is_empty() { return None }
            let numbers: Vec<u64> = there.iter().filter_map(|page| page["page"].as_u64()).collect();
            let given: Vec<Value> = given.into_iter().cloned().collect();
            value["held"] = json!(format!("第 {} 页{THERE}。", ranges(&numbers)));
            value["pages"] = json!(given);
        }
        "read_fulltext_section" => {
            let (paragraphs, count) = (value["paragraphs"].as_array()?, value["pageCount"].as_u64().unwrap_or(0));
            // A paragraph is on the page it starts on and may run onto the next: both are to be in the documents.
            let page_given = |n: u64| documents.contains(&format!("\n[{label} p.{n}]\n"));
            let held = |paragraph: &Value| {
                let (Some(page), Some(text)) = (paragraph["page"].as_u64(), paragraph["text"].as_str()) else { return false };
                on_wire(text) || (!label.is_empty() && page_given(page) && (page >= count || page_given(page + 1)))
            };
            if paragraphs.is_empty() || !paragraphs.iter().all(held) { return None }
            let from = value["from"].as_u64().unwrap_or(1);
            value["held"] = json!(format!("这一部分第 {} 段{THERE}。", ranges(&(from..from + paragraphs.len() as u64).collect::<Vec<_>>())));
            value["paragraphs"] = json!([]);
        }
        _ => return None,
    }
    Some(value.to_string())
}

/// The messages that answer a turn's tool calls: (call id, output, failed).
/// Anthropic takes every result of a turn in one user message.
pub fn tool_results(protocol: Protocol, results: &[(String, String, bool)]) -> Vec<Value> {
    match protocol {
        Protocol::Anthropic => vec![json!({"role": "user", "content": results.iter().map(|(id, output, failed)| json!({"type": "tool_result", "tool_use_id": id, "content": output, "is_error": failed})).collect::<Vec<_>>()})],
        Protocol::OpenAI => results.iter().map(|(id, output, _)| json!({"role": "tool", "tool_call_id": id, "content": output})).collect(),
        Protocol::Responses => results.iter().map(|(id, output, _)| json!({"type": "function_call_output", "call_id": id, "output": output})).collect(),
    }
}

/// Add a word from the app to the tool results that are about to go back,
/// without a turn of its own: for Claude a text block after the results in
/// the same message, for the other two a message after them.
pub fn with_note(protocol: Protocol, mut messages: Vec<Value>, note: &str) -> Vec<Value> {
    // `get_mut`, not an index: indexing would give a message without content (a Responses tool result) an empty one.
    match messages.last_mut().and_then(|last| last.get_mut("content")).and_then(Value::as_array_mut).filter(|_| protocol == Protocol::Anthropic) {
        Some(blocks) => blocks.push(json!({"type": "text", "text": note})),
        None => messages.push(user_message(note)),
    }
    messages
}

/// What the model is told with the results before the last step it gets for a question.
pub const LAST_STEP_NOTE: &str = "（系统提示）这次提问的步数快用完了：下一步请根据已经查到的内容直接回答，不要再调用工具。还没查完的部分在回答里说明，用户可以接着问。";

// ---- labels in tool calls

/// The paper a label or an id names: `P3` (any case) or the id itself.
fn source_of<'a>(sources: &'a [Source], value: &str) -> Option<&'a Source> {
    // A label names one paper; an id names the conversation's own paper before one of another library that has the same id.
    sources.iter().find(|s| s.label.eq_ignore_ascii_case(value.trim())).or_else(|| sources.iter().find(|s| s.paper_id == value && s.library.is_empty())).or_else(|| sources.iter().find(|s| s.paper_id == value))
}

/// Let the model name a paper by its label: `paperId`, `id` and `paper`
/// (`list_figures`) arguments holding one are replaced by the paper's id. A paper read in another library
/// (`Source::library`) brings that library along, so the model need not say again where a label is from.
pub fn resolve_labels(args: &mut Value, sources: &[Source]) {
    for key in ["paperId", "id", "paper"] {
        if let Some(found) = args[key].as_str().and_then(|value| source_of(sources, value)) {
            args[key] = json!(found.paper_id);
            if !found.library.is_empty() && args["library"].as_str().is_none_or(|library| library.trim().is_empty()) { args["library"] = json!(found.library) }
        }
    }
    // A list of things about papers (`organise_papers`' changes) names each of them the same way.
    for list in args.as_object_mut().into_iter().flat_map(|map| map.values_mut()).filter_map(Value::as_array_mut) {
        for item in list.iter_mut().filter(|item| item.is_object()) { resolve_labels(item, sources) }
    }
}

/// Put the label beside every paper id in a tool result, so the answer can cite it.
pub fn add_labels(value: &mut Value, sources: &[Source]) {
    add_labels_of(value, sources, "")
}

/// The same for what a tool read in the library `library` (its id; none is the conversation's own): only that
/// library's papers are named by its ids.
pub fn add_labels_of(value: &mut Value, sources: &[Source], library: &str) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| add_labels_of(item, sources, library)),
        Value::Object(map) => {
            let label = ["paperId", "id"].iter().find_map(|key| map.get(*key).and_then(Value::as_str).and_then(|id| sources.iter().find(|s| s.paper_id == id && s.library == library))).map(|s| s.label.clone());
            if let Some(label) = label { map.insert("label".into(), json!(label)); }
            map.values_mut().for_each(|item| add_labels_of(item, sources, library));
        }
        _ => {}
    }
}

/// Every string a tool result holds under `paperId` or `id`, once each, in the order they come: what may name
/// a paper. Whether it does is the store's to say.
pub fn ids_in(value: &Value) -> Vec<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| walk(item, found)),
            Value::Object(map) => {
                for key in ["paperId", "id"] {
                    if let Some(id) = map.get(key).and_then(Value::as_str) && !found.iter().any(|known| known == id) { found.push(id.to_string()) }
                }
                map.values().for_each(|item| walk(item, found));
            }
            _ => {}
        }
    }
    let mut found = vec![];
    walk(value, &mut found);
    found
}

/// Papers read in another library join what the conversation can cite, under labels that follow the highest
/// in use: `papers` are ids and titles in the library `library` (its id and its name). One already there keeps its label.
pub fn add_sources_of(sources: &mut Vec<Source>, library: &str, name: &str, papers: &[(String, String)]) {
    let mut next = sources.iter().filter_map(|s| s.label.get(1..).and_then(|n| n.parse::<usize>().ok())).max().unwrap_or(0);
    for (id, title) in papers {
        if sources.iter().any(|s| s.paper_id == *id && s.library == library) { continue }
        next += 1;
        sources.push(Source { label: format!("P{next}"), paper_id: id.clone(), title: title.clone(), library: library.to_string(), library_name: name.to_string() });
    }
}

// ---- slash commands

/// A command typed at the start of a message.
pub struct Slash {
    /// What follows the slash.
    pub name: &'static str,
    pub about: &'static str,
    /// What to write after the name; empty when the command stands alone.
    pub hint: &'static str,
    /// The request it stands for (`{}` is what follows the name); empty for
    /// a command the window carries out itself.
    pub template: &'static str,
    /// What the command works on when nothing follows its name; empty when something must.
    pub alone: &'static str,
}

pub const SLASH: [Slash; 10] = [
    Slash {
        name: "search",
        about: "在全文和记录里检索",
        hint: "关键词或短语",
        template: "在文献库里检索：{}\n\n先用 search_fulltext 查已保存的全文，再用 list_papers 查题目、摘要、标签和笔记。列出命中的文献；全文命中的给出页码和原句。有文献因为没有保存全文而只查了记录时，说明这一点。",
        alone: "",
    },
    Slash {
        name: "cite",
        about: "为一段文字逐句配引用",
        hint: "要配引用的文字",
        template: "为下面这段文字逐句找出文献库中可以引用的文献：\n\n{}\n\n先调用 find_citations 取得每句的候选和它依据的原句（这段文字和文献不是同一种语言时，用 queries 给每句配上文献那种语言的检索词），再用 read_fulltext 或文献记录核对候选是否真的支持这句话。逐句给出结果：可以引用的文献（标签和页码）和它依据的原句；没有合适文献的句子直接说明没有，不要勉强配引用。",
        alone: "",
    },
    Slash {
        name: "review",
        about: "确认要求、框架和大纲，分阶段撰写带引用的综述",
        hint: "主题",
        template: "围绕下面的主题，依据可核实的文献撰写综述：{}\n\n按以下步骤进行；用户只要求大纲或某一部分时，按其指定范围交付。\n\n1. 确认写作要求：整理用户已给出的核心问题、范围、读者、语言、综述类型、篇幅、文献时间范围与引用要求；其他影响任务的要求（如图表）也列出。未给出的每一项都提出你的建议并标明是建议，不要只留「待定」或只列问题，也不能当作用户已经确认；确实无法替用户决定的缺项集中问一次。以一份完整的要求清单收尾，让用户可以原样采用或逐项调整（界面上由用户点按钮采用，对话里说同意时给出定稿的清单），然后结束本轮，等待用户确认或调整。不要虚构约束。\n\n2. 初步框架（先读已有综述）：找出这个主题已经发表的综述，奠基性的和近年的都要：文献库里的用 list_papers 和 search_fulltext 找（题目、期刊或摘要表明是综述的），库外的用 search_online 试查（pubmed 可加 Review[Publication Type]，europepmc 可加 PUB_TYPE:\"review\"），并说明它返回的是候选记录，不等于已阅读全文。文献库里有全文的用 read_fulltext_section 读它的导言和讨论（结论），要看各主题章节时再读正文（综述的主题章节在 other）。先列一张比较表，每篇综述一行：它问的核心问题、实际的章节结构、用来组织内容的概念或比较、长处、盲点或已过时之处，以及读到的是全文、摘要还是仅有题录；只凭题目和摘要不能断定一篇综述的结构，没读到的写「未读到」，值得细读而不在库里的建议用户导入。再综合出初步框架：每章要回答的问题、与相邻章节的关系、目前的暂定答案，并说明这篇综述相对已有综述能多回答什么。不要照搬某一篇的目录，也不要把各篇的标题并在一起。初步框架只是从已有综述得来的工作框架，不是证据证实过的结构，也不要凭记忆补一份。找不到相关综述时照实说明，由用户决定是否跳过这一步。展示后结束本轮，等待用户确认或调整。\n\n3. 重建大纲（再读文献库里的研究）：用户确认初步框架后，按它的每一章去读文献库里的原始研究：用 list_papers 和 search_fulltext 定位，用 read_fulltext 读相关页，必要时用 get_paper 读取记录。对照初步框架逐章说明是保留、改写、合并、拆分、删去还是新增，以及是哪几篇文献的什么发现让你这样改；初步框架里文献库的证据撑不住的地方、文献库有证据而已有综述没有讲到的地方，各单独列出。然后给出大纲：全文主线、各节要回答的问题、代表文献、预计篇幅和证据缺口。列明每个来源实际读到全文、摘要还是仅有题录；需要补查的地方单独列出。用户跳过了初步框架时，直接按确认的范围检索文献库并给出这样的大纲。展示大纲后结束本轮，等待用户明确确认；用户提出调整时更新大纲并再次确认，再继续写正文。\n\n4. 确认大纲后补充证据：按章节针对缺口和分歧检索，必要时用 search_fulltext 定位并用 read_fulltext 阅读相关页及上下文，核对对象、方法、单位、统计口径和局限。关键数字、研究间比较和有争议的结论动笔前核对原文；不能取得或读懂原文时如实标记，不能把摘要、检索片段或题录当成全文。需要补充文献时说明缺口；取得开放全文或导入记录须按工具能力和用户意愿进行。\n\n5. 分节写作：按已确认的大纲和篇幅要求组织引言、主题章节及结论；不要逐篇罗列。每段围绕一个中心判断比较回答同一问题的研究，说明一致、分歧及可能的原因，不把推测当作事实。区分原文发现与综合判断、相关性与因果；叙述强度与证据相称。每个有依据的论断给引用标签，依据全文的写上实际页码；库外候选没有文献库标签时写明可核实的来源，不要编造标签；只有摘要可依据的明确标为摘要，不编造页码、来源或结论。证据不足时说明其影响，不用常识补齐。\n\n6. 核对与交付：逐项检查重要论断与引用是否相符、数字和适用条件是否一致，复核引言、正文与结论，说明未能核对的内容和剩余证据缺口。按实际完成情况报告篇幅和使用的独立文献数量，不确定时说明未统计。输出可供用户保存到写作页的完整内容；未实际保存时不得声称已经保存。",
        alone: "",
    },
    Slash {
        name: "compare",
        about: "比较几篇文献的方法和结论",
        hint: "文献标签或题目，如 P1 P3",
        template: "比较下面这几篇文献：{}\n\n先用 get_paper 读各篇的记录，再用 read_fulltext_section 读各篇里比较用得上的部分（方法、结果、讨论），不必逐页通读。用一张表列出各自的研究问题、材料与方法、主要结论和局限，表后用几句话说明它们一致、互补和矛盾的地方。依据全文的内容给出页码；只有摘要可依据的文献要说明。",
        alone: "",
    },
    Slash {
        name: "write",
        about: "参照文献库里同一部分的写法起草一段",
        hint: "哪一部分和要写的内容，如：导言 根系如何感知土壤紧实",
        template: "参照文献库里的文献，帮我起草论文的一段：{}\n\n先判断这段属于论文的哪个部分（摘要、导言、方法、结果、讨论），用 find_sentences 取这一部分的候选句：先不带 query 看各篇文献怎么开头，再用英文关键词查与要写的内容相近的句子。然后用英文写出这一段：借鉴候选句的结构和措辞，但句子要自己写，不要照抄；引述他人结论的地方给出引用标签和页码。写完后列出你参考的 3 到 5 个候选句（原句、标签、页码），说明各借鉴了什么。文献库里没有这一部分的句子可参考时直接说明。",
        alone: "",
    },
    Slash {
        name: "slides",
        about: "把一篇文献做成汇报用的幻灯片",
        hint: "文献标签或题目，如 P3；不写就是正在读的这篇",
        template: "把这篇文献做成一份汇报用的幻灯片（.pptx）：{}\n\n做法：\n1. 用 get_paper 读它的记录，再用 read_fulltext_section 依次读它的导言、方法、结果、讨论和图注（legends）；认不出分节时用 read_fulltext 按页读。没有保存全文、只有摘要可依据时，先告诉用户，再只按摘要做。\n2. 用 list_figures（paper 填这篇文献）看图片库里收藏了它的哪些图。\n3. 按「背景与问题 → 方法 → 主要结果 → 结论与局限」排 8 到 12 页：一个结果一页，有对应的图就放上；每页 3 到 5 条要点，每条一句话，数字和结论以原文为准，不补原文没有的内容；notes 写讲这一页时要说的话，source 写出处的页码。\n4. 调用 make_slides，paperId 填这篇文献。这次对话里用户给过参考的 PowerPoint 文件时，reference 填它的路径（还没读过就先用 read_slides 读它），页数、分节和每页的详略照它来，不再套上面的排法。\n\n完成后告诉用户文件在哪里、共几页、哪几页放了图；用了参考文件时说明新文件沿用了它的版式。图片库里没有这篇文献的图时，说明幻灯片里没有图：在 PDF 页上框选收藏图片后再做一次就有了。",
        alone: "这次对话正在读的这篇文献（对话不是针对某一篇文献时，先问用户要讲哪一篇）",
    },
    Slash {
        name: "verify",
        about: "逐条核对上一个回答的依据",
        hint: "要核对的论断；不写就核对上一个回答",
        template: "逐条核对下面这段内容的依据：{}\n\n写的是「上一个回答」时，核对的是你在这次对话里给出的上一个回答。做法：\n1. 把其中的论断一条条列出来，不合并、不遗漏。\n2. 对每一条，用 search_fulltext 找到出处，再用 read_fulltext 读那一页的上下文；只凭关键词命中不算核对。\n3. 每一条按这个顺序写：论断 → 原文摘录（写成 [P3 p.5 \"逐字的一句原文\"]）→ 这句原文支持到什么程度、有什么局限。\n\n要求：摘录必须逐字出自那一页，不翻译、不改写、不把几处拼成一句；界面会拿它和原文逐字比对，并标出比对的结果。只有摘要可依据的，说明依据是摘要，不写页码。没有读到全文、或者原文里找不到依据的，直接写「无法核对」并说明原因，不要用印象补上。原文和论断不一致的，照实指出。最后用一两句话说明哪几条有原文依据、哪几条没有。",
        alone: "上一个回答",
    },
    Slash {
        name: crate::citecheck::NAME,
        about: "核查一句话引用的文献有没有说过它",
        hint: "带引用的句子，和它出自哪篇文献",
        template: "核查下面这处引用是否合理：它引用的文献有没有说过这件事，能不能支持这句话。\n\n{}\n\n做法：\n1. 先看每条引用在这句话里各自要支持哪一点：编号紧跟着的是哪半句，它就该支持哪半句；几篇一起引时，各自支持其中一份就够，不要求每一篇都支持整句。只看这一句分不清时，用 read_fulltext 读它所在的那一页。上面列出了编号和文献的，只核查列出的这几条；没有写明对应哪篇文献时，才用 list_references 查。\n2. 逐篇核对。上面给出全文的直接读，只给出一部分或没有给出的用 search_fulltext 和 read_fulltext 读。找它自己的结果、图注和结论里与那一点最相关的原文，不是有相同的词就算。\n3. 不在文献库里的和参考文献表里没有认出的，直接说明没有核对，不要凭印象判断。\n\n按这个顺序写：\n- 开头用一两句话给出总的判断：这处引用合理、部分合理还是不合理，关键在哪里。\n- 然后每篇一段，标题写编号、文献和结论。结论只用这几种：支持、部分支持、转引（原文是在转述别人的结果，不是它自己的发现）、没有找到依据、与原文相反、无法判断。下面写：这句话要它支持什么；原文摘录，一到三处，每处写成 [P3 p.5 \"逐字的一句原文\"]；原文和这句话差在哪里，例如研究对象、实验条件、数字、相关还是因果、说得有多肯定，没有出入就说没有。\n- 最后，引用有问题时给出怎么改：句子怎么说才和原文相称，或应该改引哪一篇（转引的，写出原文引的是哪一篇）。没有问题就不写这一段。\n\n要求：摘录必须逐字出自那一页，不翻译、不改写、不把几处拼成一句；界面会拿它和原文逐字比对。「没有找到依据」要在读过全文之后才能说，并说明读了哪些部分。只有摘要的，摘录写成 [P3 \"摘要里的一句原文\"]，说明依据只是摘要；摘要里没有提到时写「无法判断」，不能写「没有找到依据」。",
        alone: "",
    },
    Slash { name: COMPACT, about: "把较早的对话压缩成摘要，腾出模型的上下文", hint: "", template: "", alone: "" },
    Slash { name: "new", about: "开始一次新对话", hint: "", template: "", alone: "" },
];

/// The command that compacts the conversation (`compact`); like `/new`, the window carries it out.
pub const COMPACT: &str = "compact";

/// The command that opens 核查's column. It is not in `SLASH`: it is never offered, listed or named in a
/// sentence, and is taken only when typed in full with nothing after it. A command or a skill of the person's
/// own by that name comes before it.
pub const AUDIT: &str = "ria";

/// A command the person wrote: a name and the request it stands for, kept
/// in `Settings::commands`. It is a prompt template and nothing more: it
/// runs nothing and reaches nothing a typed question could not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Command {
    /// What follows the slash: letters, digits, `-` and `_`, in lower case.
    pub name: String,
    pub about: String,
    /// The request. `{}` is where what follows the name goes, and then
    /// something must follow; without it, what follows is added at the end.
    pub template: String,
}

impl Command {
    /// The request this command stands for with `argument` after its name.
    fn expand(&self, argument: &str) -> Result<String, String> {
        let (name, template) = (&self.name, self.template.trim());
        if template.is_empty() { return Err(format!("/{name} 还没有写模板。在「设置 › 命令」里补上。")) }
        match (template.contains("{}"), argument.is_empty()) {
            (true, true) => Err(format!("/{name} 后面写上内容：模板里的 {{}} 会换成它。")),
            (true, false) => Ok(template.replace("{}", argument)),
            (false, true) => Ok(template.to_string()),
            (false, false) => Ok(format!("{template}\n\n{argument}")),
        }
    }
}

/// What is wrong with a name for a command of one's own, if anything.
/// `others` are the names of the person's other commands.
pub fn command_name_problem<'a>(name: &str, mut others: impl Iterator<Item = &'a str>) -> Option<String> {
    if name.is_empty() { return Some("命令要有名称。".into()) }
    if !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') { return Some("名称只能用字母、数字、汉字、- 和 _，不能有空格。".into()) }
    if name.chars().count() > 32 { return Some("名称最多 32 个字。".into()) }
    if name.chars().any(char::is_uppercase) { return Some("名称里的字母用小写。".into()) }
    if SLASH.iter().any(|command| command.name == name) { return Some(format!("/{name} 是内置命令，换一个名称。")) }
    if others.any(|other| other == name) { return Some(format!("已经有一个 /{name} 了。")) }
    None
}

/// What a typed message asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A request for the model: the message itself, or what a slash command stands for.
    Ask(String),
    /// `/new`: leave this conversation and start another.
    NewChat,
    /// `/compact`: have what was said so far summarised, and go on from the summary.
    Compact,
    /// `AUDIT`: 核查's column beside the conversation.
    Audit,
}

/// Read a typed message; `custom` are the person's own commands, which a
/// built-in one of the same name comes before, and `skills` the skills on,
/// each called by its name after both (`skill::called`). The error is a
/// sentence for the person: an unknown command, or one that is missing what
/// it works on.
pub fn read_input(input: &str, custom: &[Command], skills: &[Skill]) -> Result<Input, String> {
    let input = input.trim();
    let Some(rest) = input.strip_prefix('/') else { return Ok(Input::Ask(input.to_string())) };
    let (name, argument) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let Some(command) = SLASH.iter().find(|command| command.name == name) else {
        if let Some(command) = custom.iter().find(|command| command.name == name) { return command.expand(argument.trim()).map(Input::Ask) }
        if let Some(skill) = callable(custom, skills).find(|skill| skill.name.to_lowercase() == name.to_lowercase()) { return skill::request(skill, argument.trim()).map(Input::Ask) }
        if name == AUDIT && argument.trim().is_empty() { return Ok(Input::Audit) }
        let known = SLASH.iter().map(|command| (command.name, command.about)).chain(custom.iter().map(|command| (command.name.as_str(), command.about.as_str()))).chain(callable(custom, skills).map(|skill| (skill.name.as_str(), "")));
        return Err(format!("没有 /{name} 这个命令。可用：{}", known.map(|(name, about)| if about.is_empty() { format!("/{name}") } else { format!("/{name}（{about}）") }).collect::<Vec<_>>().join("、")));
    };
    if command.template.is_empty() { return Ok(if command.name == COMPACT { Input::Compact } else { Input::NewChat }) }
    let argument = if argument.trim().is_empty() { command.alone } else { argument.trim() };
    if argument.is_empty() { return Err(format!("/{name} 后面写上内容：{}。", command.about)) }
    Ok(Input::Ask(command.template.replace("{}", argument)))
}

/// The skills a slash calls: those whose name can be typed as one word and
/// that no command, built in or the person's own, has taken.
fn callable<'a>(custom: &'a [Command], skills: &'a [Skill]) -> impl Iterator<Item = &'a Skill> {
    skills.iter().filter(move |skill| skill::called(skill) && !SLASH.iter().any(|command| command.name == skill.name) && !custom.iter().any(|command| command.name == skill.name))
}

/// The request behind a question kept before conversations kept what they
/// sent (`Said::User::prompt`): a built-in command is expanded as it is
/// now. A command of the person's own is not, since its template then is
/// not known: the question goes as it was typed.
pub fn expand_slash(input: &str) -> String {
    match read_input(input, &[], &[]) {
        Ok(Input::Ask(prompt)) => prompt,
        _ => input.trim().to_string(),
    }
}

/// A command on offer over the box.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub name: String,
    pub about: String,
    /// What to write after the name.
    pub hint: String,
    /// One of the person's own: a command they wrote, or a skill.
    pub custom: bool,
    /// A skill, called by its name.
    pub skill: bool,
    /// Taking it carries it out at once (`/new`); the others are written out for the person to go on.
    pub runs: bool,
}

/// The commands to offer while a message is still the beginning of one: a
/// slash and perhaps part of a name, nothing after it. Those whose name
/// starts with what was typed come first, then those described by it
/// (`/引` finds 「配引用」); the built-in ones before the person's own, and
/// the skills on last.
pub fn slash_matches(input: &str, custom: &[Command], skills: &[Skill]) -> Vec<Offer> {
    let Some(typed) = input.strip_prefix('/') else { return vec![] };
    if typed.chars().any(char::is_whitespace) { return vec![] }
    let typed = typed.to_lowercase();
    let builtin = SLASH.iter().map(|command| Offer { name: command.name.into(), about: command.about.into(), hint: command.hint.into(), custom: false, skill: false, runs: command.template.is_empty() });
    // One that a built-in command hides, or that has no name yet, cannot be called.
    let own = custom.iter().filter(|command| command_name_problem(&command.name, std::iter::empty()).is_none()).map(|command| Offer {
        name: command.name.clone(),
        about: command.about.clone(),
        hint: if command.template.contains("{}") { "要处理的内容" } else { "可以接着补充" }.into(),
        custom: true,
        skill: false,
        runs: false,
    });
    let skills = callable(custom, skills).map(|skill| Offer { name: skill.name.clone(), about: skill.description.clone(), hint: "可以接着补充".into(), custom: true, skill: true, runs: false });
    let all: Vec<Offer> = builtin.chain(own).chain(skills).collect();
    // A skill's name may have capitals; a command's has none.
    let (mut found, rest): (Vec<Offer>, Vec<Offer>) = all.into_iter().partition(|offer| offer.name.to_lowercase().starts_with(&typed));
    // `AUDIT` typed in full is that command: one that only has the letters in its description (a skill about bacteria) does not take its Enter.
    if !typed.is_empty() && typed != AUDIT { found.extend(rest.into_iter().filter(|offer| offer.about.to_lowercase().contains(&typed))) }
    found
}

// ---- what a conversation leaves behind

/// One thing said in a conversation, as it is kept in the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Said {
    /// A question as typed, with the ids of the pictures that went with it.
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
        /// The files that went with it, by their paths: a Word file whose citations are to be restyled.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        /// What went to the model where that is not the text: what a slash
        /// command stood for when it was sent, so a template changed or
        /// removed since does not change what was asked. Empty in
        /// conversations from before this was kept.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        prompt: String,
    },
    Answer { text: String },
    /// A tool the assistant called, as the window described it, and what came back: with the ids of the pictures
    /// shown under it (a figure a plugin's run drew), kept as a question's are.
    Tool {
        call: String,
        #[serde(default)]
        result: String,
        #[serde(default)]
        failed: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
    },
}

/// A conversation as it is kept: what was said, and the papers its labels
/// name. What the model read is not kept: a conversation taken up again
/// reads the library as it is then, under the same labels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcript {
    pub items: Vec<Said>,
    pub sources: Vec<Source>,
    /// The summary the model is given in place of the first of the items, once the conversation was compacted.
    /// A build from before this was kept reads the rest and sends the conversation whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compacted: Option<crate::compact::Compaction>,
}

impl Transcript {
    /// What the conversation is listed as: the start of its first question, a thing named with @ by its key or name
    /// (`mention::readable`), not its token.
    pub fn title(&self) -> String {
        self.title_by(crate::mention::readable)
    }

    /// `title` with the first question's words as `shown` writes them: the window names a mention by its short name.
    /// A passage the question begins with (`quoting`) is what it was about, not what it asked: the title is the
    /// person's words after it, and the passage only where nothing was said.
    pub fn title_by(&self, shown: impl Fn(&str) -> String) -> String {
        let said = |text: &str| Some(crate::quoting::words(text)).filter(|words| !words.trim().is_empty()).map_or_else(|| shown(text), &shown);
        let first = self.items.iter().find_map(|item| match item {
            Said::User { text, images, files, .. } => Some((said(text).split_whitespace().collect::<Vec<_>>().join(" "), !images.is_empty(), files.as_slice())),
            _ => None,
        });
        match first {
            Some((text, _, _)) if !text.is_empty() => {
                if text.chars().count() > 48 { format!("{}…", text.chars().take(48).collect::<String>()) } else { text }
            }
            Some((_, _, files)) if files.iter().any(|f| crate::pasted::is_pasted_file(f)) => "（长文本）".into(),
            Some((_, true, _)) => "（图片）".into(),
            Some((_, _, files)) if !files.is_empty() => std::path::Path::new(&files[0]).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "未命名对话".into()),
            _ => "未命名对话".into(),
        }
    }

    pub fn questions(&self) -> usize {
        self.items.iter().filter(|item| matches!(item, Said::User { .. })).count()
    }

    /// What was said, with the papers of `sources` it still names: those an answer cites, those whose label
    /// stands bare in a question, an answer or a tool's line (a model writes 「P70 里」 as well as `[P70]`, a person
    /// asks about 「P24」), and every paper read in another library, which no later reading of this library
    /// names again under the same label. The rest is labelled anew when the conversation is taken up.
    pub fn of(items: Vec<Said>, sources: &[Source], compacted: Option<crate::compact::Compaction>) -> Transcript {
        let mut named: std::collections::HashSet<String> = std::collections::HashSet::new();
        for item in &items {
            let text = match item {
                Said::User { text, .. } => text,
                Said::Answer { text } => {
                    named.extend(citations(text).into_iter().map(|citation| citation.label.to_ascii_uppercase()));
                    text
                }
                Said::Tool { call, .. } => call,
            };
            named.extend(bare_labels(text));
        }
        // One source a label: a build before this one could list a paper of another library twice.
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let sources = sources.iter().filter(|source| (!source.library.is_empty() || named.contains(&source.label.to_ascii_uppercase())) && seen.insert(&source.label)).cloned().collect();
        Transcript { items, sources, compacted }
    }
}

/// Every label a text names a paper by, cited or bare, upper-cased.
pub(crate) fn labels_in(text: &str) -> Vec<String> {
    citations(text).into_iter().map(|citation| citation.label.to_ascii_uppercase()).chain(bare_labels(text)).collect()
}

/// The labels written without brackets in a text, upper-cased: `P` and digits standing as a word of their own
/// (「P70 里」, `**P32**`, 「P2（葡萄糖）」), not part of a longer one (`MP3`, `P2X7`).
fn bare_labels(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut found = vec![];
    for (at, &b) in bytes.iter().enumerate() {
        if !matches!(b, b'P' | b'p') || (at > 0 && word(bytes[at - 1])) { continue }
        let digits = bytes[at + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || bytes.get(at + 1 + digits).is_some_and(|&b| word(b)) { continue }
        found.push(format!("P{}", &text[at + 1..at + 1 + digits]));
    }
    found
}

// ---- one-off requests

/// A single question with its own instructions and no library in front of
/// the model: what the guide's query suggestions are asked with.
pub fn plain_request(profile: &Profile, system: &str, prompt: &str) -> Result<HttpRequest, String> {
    talk_request(profile, system, &[prompt])
}

/// A short talk with its own instructions and no library in front of the model: what was said so far, the
/// person's words and the model's by turns, the first and the last the person's (讨论本句, `discuss`).
pub fn talk_request(profile: &Profile, system: &str, turns: &[&str]) -> Result<HttpRequest, String> {
    let wire: Vec<Value> = turns.iter().enumerate().map(|(n, said)| if n % 2 == 0 { user_message(said) } else { assistant_message(said) }).collect();
    let mut request = chat_request(profile, &Context { instructions: system.into(), ..Default::default() }, &wire, &[])?;
    match profile.protocol {
        // No documents to cache, and an empty text block would be refused.
        Protocol::Anthropic => {
            request.body["system"] = json!(system);
            if let Some(body) = request.body.as_object_mut() { body.remove("cache_control"); }
        }
        Protocol::OpenAI => request.body["messages"][0]["content"] = json!(system),
        Protocol::Responses => request.body["instructions"] = json!(system),
    }
    Ok(request)
}

/// What 设置 › AI › 模型's 连接测试 asks a model that answers in words: a question whose answer is one word.
pub const TEST_QUESTION: &str = "Reply with the single word: ready";

/// The request of 连接测试 for a model that answers in words. It is made with the profile as a task would make
/// it, thinking and all, since a setting the service refuses is one of the things the test is there to find.
pub fn test_request(profile: &Profile) -> Result<HttpRequest, String> {
    plain_request(profile, "This is a connection test.", TEST_QUESTION)
}

/// What a model said to 连接测试, cut to its first line: enough to show that it answered.
pub fn test_reply(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    let mut reply: String = line.chars().take(80).collect();
    if reply.len() < line.len() { reply.push('…') }
    reply
}

/// What a model is told when it reads a page of a paper that gave no text.
pub const READ_PAGE_PROMPT: &str = "这是一篇学术论文的一页的图像。按阅读顺序逐字转写这一页的文字（双栏先左栏后右栏）。标题单独成行；段落之间空一行；同一段内不要换行，行末被连字符拆开的单词要接回去。\n\
不要转写页眉页脚和页码、图片里的文字、表格内容；图注和表注可以保留。保持原文的语言，不要翻译、不要总结、不要添加任何说明或 Markdown 标记。\n这一页没有正文文字时，只输出 EMPTY。";

/// A request for the text of one page, given as a picture.
pub fn read_page_request(profile: &Profile, image: ImageData) -> Result<HttpRequest, String> {
    picture_request(profile, "你是一个准确的文字转写工具。", READ_PAGE_PROMPT, image)
}

/// A one-off question about one picture, outside any conversation.
pub fn picture_request(profile: &Profile, system: &str, prompt: &str, image: ImageData) -> Result<HttpRequest, String> {
    let mut request = plain_request(profile, system, prompt)?;
    let message = user_message_with(profile.protocol, prompt, &[image]);
    match profile.protocol {
        Protocol::Anthropic => request.body["messages"] = json!([message]),
        Protocol::OpenAI => request.body["messages"][1] = message,
        Protocol::Responses => request.body["input"] = json!([message]),
    }
    Ok(request)
}

/// What a model made of a page: its text, empty when it said there is none.
pub fn page_reading(reply: &str) -> String {
    let text = reply.trim().trim_start_matches("```text").trim_start_matches("```").trim_end_matches("```").trim();
    if text == "EMPTY" { String::new() } else { text.to_string() }
}

// ---- translation

/// What a translation is made with unless the settings say otherwise.
pub const TRANSLATION_PROMPT: &str = "你是翻译助手。把用户给出的文本翻译成简体中文，保留术语、基因名、物种学名和数字原样。\n只输出译文，不加解释、不加引号、不加标题。";

/// The longest text one translation takes, in bytes: a title, an abstract
/// or a passage is far shorter, and anything longer is refused, not cut.
pub const TRANSLATE_LIMIT: usize = 60_000;

/// The instructions in force: the person's own, else `TRANSLATION_PROMPT`.
pub fn translation_prompt(custom: &str) -> &str {
    if custom.trim().is_empty() { TRANSLATION_PROMPT } else { custom.trim() }
}

/// The request that translates `text` under the person's instructions.
pub fn translate_request(profile: &Profile, prompt: &str, text: &str) -> Result<HttpRequest, String> {
    let text = text.trim();
    if text.is_empty() { return Err("没有要翻译的文字。".into()) }
    if text.len() > TRANSLATE_LIMIT { return Err("这段文字太长，无法一次翻译。".into()) }
    plain_request(profile, translation_prompt(prompt), text)
}

// ---- writing assistance

/// What the model is asked to do with a paragraph of the manuscript on the
/// writing page. The answer is shown beside the paragraph; only the person
/// puts it into the draft.
#[derive(Clone, Debug, PartialEq)]
pub enum Assist {
    /// Rewrite it after the candidate sentences beside it, citing where they are drawn on.
    Rewrite,
    /// Put it into another language (the request's): three versions (`versions`).
    Translate,
    /// Say it another way in its own language: three versions (`versions`).
    Reword,
    /// Tighten it, changing as little as needed.
    Polish,
    /// Find the papers of the library each sentence can cite (`citefind`): the answer is a list of papers, not a version of the paragraph.
    Cite,
    /// One of the person's own commands (`Settings::commands`), by name.
    Own(String),
}

impl Assist {
    /// What the action is called on its button and over its result.
    pub fn title(&self, language: &str) -> String {
        match self {
            Assist::Rewrite => "仿写".into(),
            Assist::Translate => format!("译成{}", language_name(language)),
            Assist::Reword => "换个说法".into(),
            Assist::Polish => "润色".into(),
            Assist::Cite => "配引用".into(),
            Assist::Own(name) => format!("/{name}"),
        }
    }
}

/// A manuscript language as it reads in a sentence: `English` is 英文, others as they are given.
pub fn language_name(language: &str) -> String {
    match language.trim().to_lowercase().as_str() {
        "" | "en" | "english" | "英文" | "英语" => "英文".into(),
        "zh" | "chinese" | "中文" | "汉语" | "简体中文" => "中文".into(),
        code => crate::manuscript::LANGUAGES.iter().find(|(known, _)| *known == code).map_or(code.to_string(), |(_, name)| name.to_string()),
    }
}

/// A candidate sentence a rewrite may draw on: its text and where it is from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Example {
    pub text: String,
    /// How the paper is cited in running text, `Smith et al., 2020`.
    pub cite: String,
    /// The key the manuscript cites the paper by (`Smith2020`); empty when it has none, and the rewrite then cites it as `cite`.
    pub key: String,
    pub page: Option<usize>,
    pub heading: String,
}

/// The most candidates a rewrite is shown: the closest come first, and more only blur the paragraph.
pub const ASSIST_EXAMPLES: usize = 12;

/// The longest paragraph an action takes, in bytes: the selection may be a whole section, not a book.
pub const ASSIST_LIMIT: usize = 20_000;

impl Assist {
    /// Whether its answer is several versions of the words (`versions::parse`), not one.
    pub fn versions(&self) -> bool {
        matches!(self, Assist::Translate | Assist::Reword)
    }
}

/// The last line of the instructions of every action that writes a passage anew (润色, 仿写, 换个说法, 译成…): a
/// formula stays as it is written. Without it a small model took the `$` off a formula in a translation and wrote
/// `\frac` out in words, or changed a notation while polishing (`docs/dev/core.md`, measured on 2026-11-30); the
/// translations beside a manuscript say the same in their own instructions (`bilingual`, `follow`, `discuss`). A
/// person's own command is said as they wrote it and does not carry this.
pub const KEEP_FORMULAS: &str = "公式（$…$ 和 $$…$$，连同两边的 $）原样保留：不改写、不改记法，也不去掉 $。";

/// What a writing request is made of: the instructions and the message. `language` is what the result is written
/// in: the manuscript's, or for a translation the one asked for. `ask` is what the request carries besides the
/// text: the terms of the glossary that occur in it, the manuscript's standing requirement, and for the actions
/// that give versions the paragraph around it and a requirement for this once (`versions::Ask`).
pub fn assist_prompt(assist: &Assist, language: &str, paragraph: &str, examples: &[Example], own: &[Command], ask: &crate::versions::Ask) -> Result<(String, String), String> {
    let paragraph = paragraph.trim();
    if paragraph.is_empty() { return Err("没有要处理的文字：先选中一段，或把光标放在要处理的段落里。".into()) }
    if paragraph.len() > ASSIST_LIMIT { return Err("选中的文字太长，一次处理一两段就好。".into()) }
    let language = language_name(language);
    let system = format!(
        "你是学术写作助手，帮用户修改他正在写的论文稿件。稿件语言是{language}。\n\
         只输出处理后的文字本身：不加解释、不加标题、不加引号，不用 Markdown。段落之间空一行。\n\
         段落里已有的引用（如 [@Smith2020]、(Smith et al., 2020)、[3]）保持原样，不删除、不改写；不要编造文献或数据。\n{KEEP_FORMULAS}"
    );
    let message = match assist {
        Assist::Rewrite => {
            if examples.is_empty() { return Err("文献库里没有找到与这段相近的句子可参照：可以换用「润色」，或先添加带全文的文献。".into()) }
            let listed: Vec<String> = examples.iter().take(ASSIST_EXAMPLES).enumerate().map(|(n, example)| {
                let mut from = vec![if example.key.trim().is_empty() { example.cite.trim().to_string() } else { format!("[@{}]", example.key.trim()) }];
                if let Some(page) = example.page { from.push(format!("p. {page}")) }
                if !example.heading.trim().is_empty() { from.push(example.heading.trim().to_string()) }
                from.retain(|part| !part.is_empty());
                format!("[{}] ({}) {}", n + 1, from.join(", "), example.text.trim())
            }).collect();
            format!(
                "参照下面这些候选句，用{language}改写我的段落。候选句出自文献库里的论文同一部分，括号里是它的出处。\n\n\
                 要求：\n\
                 1. 意思以我的段落为准：不增加我没有写的论断，也不删掉我写了的。\n\
                 2. 借鉴候选句的结构、衔接和措辞习惯，但每句话都要自己写，不要照抄候选句（连续相同的词不超过五六个）。\n\
                 3. 我的段落里已有的引用一个都不能删、不能改，留在它所支持的那句话上。\n\
                 4. 我的段落在陈述某篇候选论文的发现时，补上这篇论文的引用：照抄候选句前面括号里的出处，是 [@Key] 的就写成 [@Key]，放在句末的标点之前；否则写成 (作者, 年份) 的样子。候选句正文里引用的其他文献不是这篇论文本身，不要搬过来；也不要给我自己的论断配引用。\n\n\
                 候选句：\n{}\n\n要改写的段落：\n{paragraph}",
                listed.join("\n")
            )
        }
        Assist::Translate => {
            let source = if ask.source.trim().is_empty() { "原文".to_string() } else { language_name(&ask.source) };
            let system = if ask.single { crate::versions::single_system() } else { crate::versions::system(true) };
            return Ok((system, crate::versions::translate_message(&source, &language, paragraph, ask)));
        }
        Assist::Reword => return Ok((if ask.single { crate::versions::single_system() } else { crate::versions::system(false) }, crate::versions::reword_message(&language, paragraph, ask))),
        Assist::Polish => format!(
            "润色下面这段{language}文字：改得越少越好，只改语法错误、不准确或不地道的用词、冗余和不通顺的地方。\n\
             不改变意思，不增删论断，不调整段落的结构；本来就好的句子原样保留。\n\n{paragraph}"
        ),
        // Its answer is a list of papers found in the library, not a version of the paragraph.
        Assist::Cite => return Err("配引用不改写文字：它在文献库里查找，见 citefind。".into()),
        Assist::Own(name) => {
            // The person's own command is said as they wrote it: the glossary and the requirement are not put into it.
            let Some(command) = own.iter().find(|command| command.name == *name) else { return Err(format!("没有 /{name} 这个命令了，可能已在「设置 › 命令」里删掉。")) };
            return Ok((
                format!(
                    "你是学术写作助手，帮用户处理他正在写的论文稿件里的一段文字。稿件语言是{language}。\n\
                     要求是修改这段文字时，只输出修改后的文字，不加解释；要求是检查或评论时，直接给出意见。不用 Markdown。\n\
                     段落里已有的引用保持原样；不要编造文献或数据。"
                ),
                command.expand(paragraph)?,
            ));
        }
    };
    // 润色 and 仿写 keep the glossary's terms the paragraph has, and follow the manuscript's requirement.
    let message = crate::glossary::instructions(&message, &ask.terms, &ask.requirement);
    Ok((system, message))
}

/// The request for one action on a paragraph.
pub fn assist_request(profile: &Profile, assist: &Assist, language: &str, paragraph: &str, examples: &[Example], own: &[Command], ask: &crate::versions::Ask) -> Result<HttpRequest, String> {
    let (system, message) = assist_prompt(assist, language, paragraph, examples, own, ask)?;
    plain_request(profile, &system, &message)
}

/// The paragraph an action works on when nothing is selected: the line the
/// caret is in, without the spaces around it. A caret on an empty line
/// takes the paragraph before it, where one has just been finished.
pub fn paragraph_at(text: &str, caret: usize) -> std::ops::Range<usize> {
    let caret = text.floor_char_boundary(caret.min(text.len()));
    let line = |at: usize| (text[..at].rfind('\n').map_or(0, |i| i + 1), text[at..].find('\n').map_or(text.len(), |i| at + i));
    let (mut start, mut end) = line(caret);
    if text[start..end].trim().is_empty() {
        let before = text[..start].trim_end();
        if before.is_empty() { return caret..caret }
        (start, end) = line(before.len());
    }
    let trimmed = text[start..end].trim_start();
    let start = end - trimmed.len();
    start..start + trimmed.trim_end().len()
}

/// A piece of text in a comparison of two versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Same,
    /// Only in the first version.
    Removed,
    /// Only in the second.
    Added,
}

/// The words a comparison goes by: runs of letters and digits, every other
/// character (a Chinese character, a space, a mark) on its own.
pub(crate) fn diff_tokens(text: &str) -> Vec<&str> {
    let mut tokens = vec![];
    let mut start = None;
    for (at, c) in text.char_indices() {
        let wordish = c.is_alphanumeric() && (c as u32) < 0x2E80;
        match (wordish, start) {
            (true, None) => start = Some(at),
            (true, Some(_)) => {}
            (false, from) => {
                if let Some(from) = from { tokens.push(&text[from..at]) }
                start = None;
                tokens.push(&text[at..at + c.len_utf8()]);
            }
        }
    }
    if let Some(from) = start { tokens.push(&text[from..]) }
    tokens
}

/// The most words of each version a comparison is made for: beyond that the
/// table would be large, and the texts are shown as they are.
const DIFF_TOKENS: usize = 1500;

/// Where two versions of a paragraph differ, word by word, as pieces of the
/// first (`Same`, `Removed`) and of the second (`Same`, `Added`). `None`
/// when they share too little for marks to help (a translation), or are
/// too long to compare.
pub fn word_diff(before: &str, after: &str) -> Option<(Vec<(Change, String)>, Vec<(Change, String)>)> {
    let (a, b) = (diff_tokens(before), diff_tokens(after));
    if a.len() > DIFF_TOKENS || b.len() > DIFF_TOKENS || a.is_empty() || b.is_empty() { return None }
    // Longest common subsequence, from the end.
    let mut table = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] { table[i + 1][j + 1] + 1 } else { table[i + 1][j].max(table[i][j + 1]) };
        }
    }
    if (table[0][0] as usize) * 2 < a.len().min(b.len()) { return None }
    let (mut left, mut right): (Vec<(Change, String)>, Vec<(Change, String)>) = (vec![], vec![]);
    let push = |side: &mut Vec<(Change, String)>, change: Change, token: &str| match side.last_mut() {
        Some((last, text)) if *last == change => text.push_str(token),
        _ => side.push((change, token.to_string())),
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            push(&mut left, Change::Same, a[i]);
            push(&mut right, Change::Same, b[j]);
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || table[i][j + 1] >= table[i + 1][j]) {
            push(&mut right, Change::Added, b[j]);
            j += 1;
        } else {
            push(&mut left, Change::Removed, a[i]);
            i += 1;
        }
    }
    Some((left, right))
}

/// A search the model proposes for one literature database.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryIdea {
    /// A key of `sources::KINDS`.
    pub source: String,
    pub query: String,
    /// What this query aims at, in a sentence.
    pub why: String,
}

/// The instructions and the question that ask for search queries on a
/// topic, for the databases in `kinds`.
pub fn query_prompt(library_name: &str, topic: &str, keywords: &str, kinds: &[String]) -> (String, String) {
    let system = "你是文献检索专家，熟悉各文献数据库的检索语法。你的任务是把一个研究主题写成可以直接运行的检索式。".to_string();
    let mut prompt = format!("文献库：{library_name}\n");
    if !topic.trim().is_empty() { prompt.push_str(&format!("主题：{}\n", topic.trim())) }
    if !keywords.trim().is_empty() { prompt.push_str(&format!("用户给出的关键词或说明：{}\n", keywords.trim())) }
    prompt.push_str("\n要检索的数据库和它们的语法：\n");
    for kind in kinds {
        prompt.push_str(&format!("- {kind}：{}\n", crate::sources::syntax(kind)));
    }
    prompt.push_str(
        "\n为每个数据库写 2 到 3 条检索式，总数不超过 8 条。同一个数据库的几条要有明显不同的取向，让用户能比较哪条靠谱：\
例如一条宽（核心概念加同义词，宁多勿漏），一条聚焦（加上限定，命中少而准），一条换一个角度或术语体系。\n\
关键词是中文时，换成英文的专业术语，并补上常用的同义词、缩写和拼写变体。检索式必须符合该数据库的语法，可以直接粘贴运行。\n\n\
只输出一个 JSON 数组，不要任何其他文字：\n\
[{\"source\": \"数据库的键，如 pubmed\", \"query\": \"检索式\", \"why\": \"一句中文，说明这条检索式的取向和它可能漏掉或多带进来的东西\"}]",
    );
    (system, prompt)
}

/// The queries in a reply to `query_prompt`. The array may sit inside other
/// text or a code fence; entries for an unknown database or without a query
/// are dropped.
pub fn parse_queries(reply: &str) -> Result<Vec<QueryIdea>, String> {
    let ideas: Vec<QueryIdea> = reply
        .find('[')
        .zip(reply.rfind(']'))
        .filter(|(start, end)| start < end)
        .and_then(|(start, end)| serde_json::from_str::<Vec<Value>>(&reply[start..=end]).ok())
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            let field = |key: &str| item[key].as_str().unwrap_or("").trim().to_string();
            let idea = QueryIdea { source: field("source").to_lowercase(), query: field("query"), why: field("why") };
            (crate::sources::KINDS.iter().any(|(key, _)| *key == idea.source) && !idea.query.is_empty()).then_some(idea)
        })
        .collect();
    if ideas.is_empty() { return Err("模型没有给出可用的检索式。可以换个说法再试一次，或者自己新建检索式。".into()) }
    Ok(ideas)
}

// ---- screening suggestions

/// Room for a paper's full text in one screening or extraction request, in bytes.
const SCREEN_BUDGET: usize = 240_000;

const SCREEN_SYSTEM: &str = "你是文献筛选助手。用户正在为一个文献库逐篇筛选文献，会给出筛选标准和一篇文献的信息（题目、书目信息、摘要，可能还有全文）。\n\
按筛选标准判断这篇文献该不该纳入，结论只有三种：\n\
- include：可以确定符合筛选标准，应当纳入。\n\
- irrelevant：可以确定不符合筛选标准，不该纳入；与主题沾边但不是这个文献库要收的，也属于这一类。\n\
- uncertain：凭给出的内容定不了：信息不够，或者正好落在标准的边界上。拿不准时选这一类，留给用户下一轮再看，不要勉强归入前两类。\n\
要求：\n\
- 只依据给出的内容判断，不要补充文中没有的信息。\n\
- reason 用中文写 1 到 3 句，说出文中的具体依据。\n\
- excerpt 是支持判断的一段原文，必须逐字摘自给出的摘要或全文，不超过 300 字，不翻译、不改写、不把几处拼在一起；没有合适的就留空字符串。\n\
- confidence 是你对这个判断的把握，0 到 1 之间的小数。\n\
只输出一个 JSON 对象，不要其他文字：{\"verdict\": \"include\" | \"irrelevant\" | \"uncertain\", \"reason\": \"…\", \"excerpt\": \"…\", \"confidence\": 0.8}";

/// The instructions and the question that ask whether one paper belongs in
/// the library, and what the model gets to read: "fulltext", "abstract", or
/// "none" when there is neither and asking would be guessing.
pub fn screen_prompt(topic: &str, criteria: &str, paper: &Paper, pages: Option<&[String]>) -> (String, String, &'static str) {
    let mut prompt = String::new();
    if !criteria.trim().is_empty() { prompt.push_str(&format!("筛选标准：{}\n", criteria.trim())) }
    if !topic.trim().is_empty() { prompt.push_str(&format!("文献库的主题：{}\n", topic.trim())) }
    let (text, basis) = paper_to_read(paper, pages);
    prompt.push_str(&text);
    (SCREEN_SYSTEM.to_string(), prompt, basis)
}

/// A paper as a model reads it one at a time (筛选, 提取): its record, its
/// abstract and, when stored, its full text page by page; and what that
/// comes to: "fulltext", "abstract", or "none" when there is neither.
pub fn paper_to_read(paper: &Paper, pages: Option<&[String]>) -> (String, &'static str) {
    let mut prompt = format!("\n## 文献\n题目：{}\n", paper.title);
    for (name, value) in [("作者", paper.authors.clone()), ("期刊", paper.journal.clone()), ("年份", paper.year.map(|y| y.to_string()).unwrap_or_default())] {
        if !value.trim().is_empty() { prompt.push_str(&format!("{name}：{}\n", value.trim())) }
    }
    if !paper.abstract_text.trim().is_empty() { prompt.push_str(&format!("摘要：{}\n", paper.abstract_text.trim())) }
    let pages = pages.filter(|pages| pages.iter().any(|page| !page.trim().is_empty())).map(|pages| reflist::body(pages).pages);
    if let Some(pages) = &pages {
        prompt.push_str("\n## 全文（逐页）\n");
        let mut used = 0;
        for (n, page) in pages.iter().enumerate() {
            if used + page.len() > SCREEN_BUDGET {
                prompt.push_str(&format!("\n（后面的 {} 页因篇幅未提供。）\n", pages.len() - n));
                break;
            }
            used += page.len();
            prompt.push_str(&format!("\n[p.{}]\n{}\n", n + 1, page.trim()));
        }
    }
    let basis = if pages.is_some() { "fulltext" } else if paper.abstract_text.trim().is_empty() { "none" } else { "abstract" };
    (prompt, basis)
}

/// Where a quotation stands: `Some(None)` in the abstract or title,
/// `Some(Some(page))` on a full-text page, `None` when it is in neither.
/// Only letters and digits are compared, so the spacing, line breaks and
/// hyphenation of PDF text do not hide a quotation that is really there.
pub fn locate_quote(quote: &str, paper: &Paper, pages: Option<&[String]>) -> Option<Option<usize>> {
    let wanted = bare(quote);
    // A few characters would be found anywhere.
    if wanted.chars().count() < 8 { return None }
    if bare(&paper.abstract_text).contains(&wanted) || bare(&paper.title).contains(&wanted) { return Some(None) }
    pages.into_iter().flatten().position(|page| bare(page).contains(&wanted)).map(|n| Some(n + 1))
}

/// What the model said about one paper, with its quotation checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Judgement {
    /// A key of `SCREENINGS`: included, irrelevant or uncertain.
    pub verdict: String,
    pub reason: String,
    /// The quotation, when it really is in the abstract or the full text; empty otherwise.
    pub excerpt: String,
    pub page: Option<usize>,
    pub confidence: Option<f64>,
}

/// Read the reply to `screen_prompt`. A quotation that is not in the text
/// the model was given is dropped rather than shown as evidence.
pub fn parse_judgement(reply: &str, paper: &Paper, pages: Option<&[String]>) -> Result<Judgement, String> {
    let value: Value = reply.find('{').zip(reply.rfind('}')).filter(|(start, end)| start < end).and_then(|(start, end)| serde_json::from_str(&reply[start..=end]).ok()).ok_or("模型的回答不是要求的格式。")?;
    let verdict = match value["verdict"].as_str().unwrap_or("").trim().to_lowercase().as_str() {
        "include" | "included" => "included",
        // What an earlier prompt called `related` (on the topic, not what the library collects) is for the person to settle.
        "related" => "uncertain",
        "irrelevant" => "irrelevant",
        "uncertain" => "uncertain",
        other => return Err(format!("模型给出了不认识的结论：{other}")),
    };
    let quote = value["excerpt"].as_str().unwrap_or("").trim();
    let found = locate_quote(quote, paper, pages);
    Ok(Judgement {
        verdict: verdict.into(),
        reason: value["reason"].as_str().unwrap_or("").trim().to_string(),
        excerpt: if found.is_some() { quote.to_string() } else { String::new() },
        page: found.flatten(),
        confidence: value["confidence"].as_f64().map(|c| c.clamp(0., 1.)),
    })
}

/// What to tell the reader when a turn did not end normally.
pub fn stop_note(reason: &str) -> Option<&'static str> {
    match reason {
        "refusal" | "content_filter" => Some("模型拒绝回答这个问题。"),
        "max_tokens" | "length" => Some("回答达到长度上限，被截断了。"),
        "model_context_window_exceeded" => Some("对话超出了模型的上下文长度，回答可能不完整。用 /compact 压缩对话后再问，或缩小提问范围。"),
        _ => None,
    }
}

/// The message inside an error response body; the body itself when it is not JSON.
pub fn error_message(status: u16, body: &str) -> String {
    // `error.message` is what most services say; `detail` (a sentence, or a list of what is wrong with which field) is TypeSafe's.
    let detail = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).or(v["detail"].as_str()).or(v["detail"][0]["msg"].as_str()).map(String::from)).unwrap_or_else(|| body.chars().take(300).collect());
    let hint = match status {
        401 | 403 => "API Key 无效或没有权限",
        // DeepSeek's word for an account with nothing left on it.
        402 => "账户余额不足",
        404 => "地址或模型名称不存在",
        429 => "请求过于频繁或额度不足",
        500..=599 => "模型服务暂时不可用",
        _ => "请求被拒绝",
    };
    format!("{hint}（HTTP {status}）：{}", detail.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papers_read_in_another_library_are_cited_by_labels_of_their_own() {
        let mut sources = vec![Source { label: "P1".into(), paper_id: "a".into(), title: "Own".into(), ..Default::default() }];
        let mut value = json!({"papers": [{"id": "a", "title": "The same id in another library"}, {"id": "b", "title": "B"}], "hits": [{"paperId": "b", "page": 2}, {"id": "F-1"}]});
        // What may name a paper, once each; the store says which of them do.
        assert_eq!(ids_in(&value), ["a", "b", "F-1"]);
        add_sources_of(&mut sources, "L2", "根毛", &[("a".into(), "The same id in another library".into()), ("b".into(), "B".into())]);
        // Read again, a paper keeps its label.
        add_sources_of(&mut sources, "L2", "根毛", &[("b".into(), "B".into())]);
        assert_eq!(sources.iter().map(|s| (s.label.as_str(), s.paper_id.as_str(), s.library.as_str())).collect::<Vec<_>>(), [("P1", "a", ""), ("P2", "a", "L2"), ("P3", "b", "L2")]);
        // That library's results carry its papers' labels, and the conversation's own results its own.
        add_labels_of(&mut value, &sources, "L2");
        assert_eq!((&value["papers"][0]["label"], &value["papers"][1]["label"], &value["hits"][0]["label"], value["hits"][1].get("label")), (&json!("P2"), &json!("P3"), &json!("P3"), None));
        let mut own = json!({"id": "a"});
        add_labels(&mut own, &sources);
        assert_eq!(own["label"], "P1");
        // A label of a paper read elsewhere brings its library along; the conversation's own does not, nor does an id.
        let mut args = json!({"paperId": "P3", "page": 1});
        resolve_labels(&mut args, &sources);
        assert_eq!(args, json!({"paperId": "b", "page": 1, "library": "L2"}));
        let (mut by_label, mut by_id) = (json!({"paperId": "p1"}), json!({"paperId": "a"}));
        resolve_labels(&mut by_label, &sources);
        resolve_labels(&mut by_id, &sources);
        assert_eq!((by_label, by_id), (json!({"paperId": "a"}), json!({"paperId": "a"})));
        // The conversation's own sources are kept as they always were; the others say their library.
        assert_eq!(serde_json::to_value(&sources[0]).unwrap(), json!({"label": "P1", "paperId": "a", "title": "Own"}));
        assert_eq!(serde_json::from_value::<Source>(json!({"label": "P1", "paperId": "a", "title": "Own"})).unwrap(), sources[0]);
        assert_eq!(serde_json::to_value(&sources[2]).unwrap()["libraryName"], "根毛");
        // A context built again keeps a label for the conversation's own paper only.
        let paper = Paper { id: "a".into(), title: "Own".into(), ..Default::default() };
        let ctx = build_context("对话", "", &[&paper], &[], &BTreeMap::new(), &[], &Scope::Library, "", &sources[1..]);
        assert_eq!(ctx.sources[0].label, "P4");
    }

    #[test]
    fn the_home_assistant_is_told_what_is_on_the_shelf() {
        assert_eq!(shelf_note(&[]), "");
        let info = crate::libraries::LibraryInfo { id: "L-1".into(), name: "根毛发育".into(), topic: "RSL4\n和生长素".into(), paper_count: 8, ..Default::default() };
        let note = shelf_note(&[info]);
        assert!(note.contains("- 「根毛发育」（ID L-1）：8 篇。主题：RSL4 和生长素\n"), "{note}");
        for name in crate::tools::ACROSS { assert!(note.contains(name), "{name}") }
        assert!(note.contains("不能改"));
    }

    #[test]
    fn quotations_checked_against_the_text() {
        let paper = Paper { title: "Root atlas".into(), abstract_text: "WOX5 maintains the quiescent centre of the root.".into(), ..Default::default() };
        let pages = vec!["Introduction. The root tip of Arabidopsis.".to_string(), "Libraries were prepared with\n10x Genomics Chromium v3 and sequenced to 50,000 reads per cell.".to_string()];
        let check = |quote: &str, page: Option<usize>| check_quote(quote, page, &paper, Some(&pages));
        // Where it is said to be, whatever the line breaks and the case.
        assert_eq!(check("Libraries were prepared with 10X genomics chromium v3", Some(2)), Quoted::Found);
        // On another page than the one named; without a page, anywhere will do.
        assert_eq!((check("The root tip of Arabidopsis", Some(2)), check("The root tip of Arabidopsis", None)), (Quoted::Elsewhere(1), Quoted::Found));
        // The abstract counts, with or without a text.
        assert_eq!((check("WOX5 maintains the quiescent centre", Some(1)), check_quote("WOX5 maintains the quiescent centre", None, &paper, None)), (Quoted::Found, Quoted::Found));
        // A number changed in its second half: only the beginning is there, and it is said how much.
        let Quoted::Begins(page, share) = check("Libraries were prepared with 10x Genomics Chromium v3 and sequenced to 80,000 reads per cell.", Some(2)) else { panic!("not a beginning") };
        assert!(page == 2 && share > 0.6 && share < 0.9, "{share}");
        // Made up, and nothing to look in.
        assert_eq!((check("Protoplasts were sorted by flow cytometry before loading", Some(2)), check_quote("anything at all", Some(1), &paper, None)), (Quoted::Missing, Quoted::NoText));
        // A few shared first letters are no beginning.
        assert_eq!(check("Libraries of congress hold many books about roots", Some(2)), Quoted::Missing);
    }

    #[test]
    fn where_an_answer_cites() {
        let answer = "根尖 [P3] 用了 [P1 p.2 \"Libraries [12] were prepared.\"]，见 [1] 和 [P2, p.7]。";
        let spans = citation_spans(answer);
        assert_eq!(spans.iter().map(|(range, _)| &answer[range.clone()]).collect::<Vec<_>>(), ["[P3]", "[P1 p.2 \"Libraries [12] were prepared.\"]", "[P2, p.7]"]);
        assert_eq!(spans[1].1, [Citation { label: "P1".into(), file: None, page: Some(2), quote: "Libraries [12] were prepared.".into() }]);
        // A bracket left open cites nothing and takes nothing with it: the citation after it is read as it is written.
        let open = "驱动的是 HIF-2α [P2 \"One sentence; with a stop.\"。这一认识转化成了治疗 [P1 \"Another sentence.\"]，区间 [0, 1) 之后的 [P3, p.4] 也一样。";
        assert_eq!(citation_spans(open).iter().map(|(range, cited)| (&open[range.clone()], cited[0].label.as_str(), cited[0].quote.as_str())).collect::<Vec<_>>(), [("[P1 \"Another sentence.\"]", "P1", "Another sentence."), ("[P3, p.4]", "P3", "")]);
        // A sentence may hold quotation marks of the kind it is quoted in, until a bracket opens after one of them.
        let own = "见 [P1 p.2 \"The response [3] was \"hypoxic\".\"] 和 [P2 “所谓“缺氧”反应。”]。";
        assert_eq!(citation_spans(own).iter().map(|(_, cited)| cited[0].quote.as_str()).collect::<Vec<_>>(), ["The response [3] was \"hypoxic\".", "所谓“缺氧”反应。"]);
        assert_eq!(bracketed("[a \"b\" c \"d\"] [e \"f\" g [h \"i\"]").iter().map(|(range, head, quote)| (range.clone(), *head, *quote)).collect::<Vec<_>>(), [(0..13, "a ", "b\" c \"d"), (23..30, "h ", "i")]);
    }


    #[test]
    fn an_answer_becomes_a_note() {
        let sources = [Source { label: "P1".into(), paper_id: "a".into(), title: "Root atlas".into(), ..Default::default() }, Source { label: "P2".into(), paper_id: "b".into(), title: "Leaf atlas".into(), ..Default::default() }];
        let note = note_from_answer(" 方法 是什么？\n", "用了 10x 平台 [P1 p.2 \"Libraries were prepared [12] with Chromium.\"]，结论见 [P1]。\n\n与 [P2, P1 p.3] 一致，另见 [P1、P2] 和文献 [12]。", &sources, "a", "2026-11-11", false);
        assert_eq!(note, "问：方法 是什么？\n用了 10x 平台 [p.2 \"Libraries were prepared [12] with Chromium.\"]，结论见。\n\n与 [《Leaf atlas》, p.3] 一致，另见 [《Leaf atlas》] 和文献 [12]。\n（2026-11-11 提问所得 · 模型的回答，未核对原文）");
        // Without a question, and with nothing to rewrite.
        assert_eq!(note_from_answer("", "没有标签。", &sources, "a", "2026-11-11", false), "没有标签。\n（2026-11-11 提问所得 · 模型的回答，未核对原文）");
        // Under the English interface the words around the answer are English; the answer is the model's own.
        assert_eq!(note_from_answer("What  method?", "10x [P1 p.2].", &sources, "a", "2026-11-11", true), "Q: What method?\n10x [p.2].\n(2026-11-11, from a question · the model's answer, not checked against the paper)");
    }


    fn paper(id: &str, title: &str, abstract_text: &str) -> Paper {
        let mut p = Paper { id: id.into(), title: title.into(), abstract_text: abstract_text.into(), ..Default::default() };
        p.normalize();
        p
    }

    fn fulltext(id: &str, pages: &[&str]) -> BTreeMap<String, (PaperFile, Vec<String>)> {
        [(id.to_string(), (PaperFile::default(), pages.iter().map(|p| p.to_string()).collect()))].into()
    }

    #[test]
    fn an_empty_library_is_told_where_papers_are_found() {
        let empty = build_context("L", "", &[], &[], &BTreeMap::new(), &[], &Scope::Library, "根毛", &[]);
        assert!(empty.instructions.contains("文献库里还没有文献") && empty.instructions.contains("search_online") && empty.instructions.contains("run_search"));
        assert!(!empty.instructions.contains("0 篇文献的记录"));
        let a = paper("a", "Root hairs", "Ethylene.");
        let kept = build_context("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[]);
        assert!(!kept.instructions.contains("文献库还是空的") && kept.instructions.contains("1 篇文献的记录"));
    }

    #[test]
    fn papers_waiting_in_screening_are_told_of() {
        // A new library whose search brought papers in: not an empty one, and they are read before the databases.
        let first = build_context_with("L", "", &[], &[], &BTreeMap::new(), &[], &Scope::Library, "根毛", &[], 30, &Budget::WHOLE);
        assert!(first.instructions.contains("30 篇都还在「筛选」里") && first.instructions.contains("pending") && !first.instructions.contains("文献库还是空的") && !first.instructions.contains("文献库里还没有文献"));
        // Beside the list, one sentence says how many more wait and where.
        let a = paper("a", "Root hairs", "Ethylene.");
        let beside = build_context_with("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[], 3, &Budget::WHOLE);
        assert!(beside.instructions.contains("1 篇文献的记录。另有 3 篇") && beside.instructions.contains("pending"));
        // None waiting, the context is what it was: byte for byte.
        assert_eq!(build_context_with("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[], 0, &Budget::WHOLE), build_context("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[]));
        // A paper read alone is not told of them.
        assert!(!build_context_with("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Paper("a".into()), "q", &[], 3, &Budget::WHOLE).instructions.contains("另有 3 篇"));
    }

    #[test]
    fn a_conversation_without_a_library_is_told_so() {
        let empty = build_context("拟南芥根毛…", "", &[], &[], &BTreeMap::new(), &[], &Scope::Library, "根毛", &[]);
        let told = draft_instructions(&empty);
        assert!(told.contains("还没有建文献库") && told.contains("还没有收进任何文献") && told.contains("search_online") && told.contains("run_search"));
        assert!(!told.contains("文献库「") && told.contains("回答时遵循"));
        let a = paper("a", "Root hairs", "Ethylene.");
        let kept = build_context("x", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[]);
        assert!(draft_instructions(&kept).contains("已经收进了 1 篇文献"));
        // What was taken in is no library on the home page until the person makes it one.
        assert!(told.contains("首页上还没有这个文献库") && told.contains("不要说文献库已经建成") && told.contains("offer_action"));
        // The rest of the library's instructions are unchanged by being shared.
        assert!(kept.instructions.starts_with("你是 Wisp Study 里的文献助手，帮助用户理解和整理文献库「x」。") && kept.instructions.ends_with("不必复述材料。"));

        assert_eq!(manuscript_review_note(&[]), None);
        let mut store = crate::store::Store::in_memory(std::path::Path::new("/tmp/wisp-draft-note")).unwrap();
        let manuscript = store.create_manuscript("Review me", "en").unwrap();
        store.save_section_body(&manuscript.sections[1].id, "Roots grow.").unwrap();
        let manuscript = store.manuscripts().unwrap().remove(0);
        let note = manuscript_review_note(&[(&manuscript, Some("/data/L1/manuscripts/M1.docx".into()))]).unwrap();
        assert!(note.contains("《Review me》") && note.contains(&manuscript.sections[1].id) && note.contains("comment_manuscript") && note.contains("/data/L1/manuscripts/M1.docx") && note.contains("不要用 edit_section"));
        // One begun as a manuscript is written, not reviewed: the tools that write it, that it need not be a paper,
        // and that a library's papers are cited once it is bound to that library.
        let piece = store.create_piece("", "zh").unwrap();
        let note = manuscript_writing_note(&piece);
        assert!(note.contains("还没有绑定文献库") && note.contains(&piece.id) && note.contains(&format!("1. {} · 正文（没有标题", piece.sections[0].id)) && note.contains("未写") && note.contains("正文用中文写"), "{note}");
        assert!(note.contains("write_section") && note.contains("edit_section") && note.contains("set_outline") && note.contains("不要硬配引用") && note.contains("绑定到那个文献库") && !note.contains("不要用 edit_section"));
    }

    #[test]
    fn library_context() {
        let a = paper("a", "Root stem cell niche", "WOX5 maintains the quiescent centre.");
        let b = paper("b", "Leaf development", "Unrelated.");
        let fields = [FieldDef { id: "F1".into(), name: "物种".into(), ..Default::default() }];
        let mut a2 = a.clone();
        a2.fields.insert("F1".into(), vec!["Arabidopsis".into()]);
        let text = fulltext("a", &["Introduction about leaves.", "WOX5 expression in the root tip."]);
        let ctx = build_context("根", "根尖发育", &[&a2, &b], &fields, &text, &[], &Scope::Library, "What does WOX5 do in the root?", &[]);
        assert_eq!((ctx.full, ctx.titles_only, ctx.omitted, ctx.pages), (2, 0, 0, 1));
        assert!(ctx.instructions.contains("「根」") && ctx.instructions.contains("根尖发育") && ctx.instructions.contains("2 篇"));
        assert!(ctx.documents.contains("[P1] Root stem cell niche\n"));
        assert!(ctx.documents.contains("物种：Arabidopsis"));
        assert!(ctx.documents.contains("[P1 p.2]\nWOX5 expression"));
        assert!(!ctx.documents.contains("Introduction about leaves"));
        assert_eq!(ctx.sources[1], Source { label: "P2".into(), paper_id: "b".into(), title: "Leaf development".into(), ..Default::default() });
        // What each paper was handed over as, for the list on the question page.
        assert_eq!(ctx.given, [Given { paper_id: "a".into(), record: "full", pages: 1 }, Given { paper_id: "b".into(), record: "full", pages: 0 }]);
    }

    #[test]
    fn what_the_conversation_holds_is_not_given_again() {
        let b = paper("b", "Leaf", "Abs");
        let one = "Leaves grow.\nThey \"unfold\" by day. ".repeat(20);
        let ctx = build_context("L", "", &[&b], &[], &fulltext("b", &[&one, "two"]), &[], &Scope::Paper("b".into()), "q", &[]);
        let page = |n: usize, text: &str| json!({"page": n, "text": text});
        let read = |pages: Vec<Value>| json!({"paperId": "b", "label": "P1", "title": "Leaf", "pageCount": 4, "pages": pages}).to_string();
        // The pages the documents hold are told to be there; the others are given.
        let out: Value = serde_json::from_str(&without_held("read_fulltext", &read(vec![page(1, &one), page(2, "two"), page(3, "three")]), &ctx.documents, &[]).unwrap()).unwrap();
        assert_eq!(out["pages"], json!([page(3, "three")]));
        assert!(out["held"].as_str().unwrap().starts_with("第 1–2 页的原文还在这次对话里"), "{out}");
        // Under another paper's mark, or with other words on the page, nothing is held.
        assert_eq!(without_held("read_fulltext", &read(vec![page(1, "another text")]), &ctx.documents, &[]), None);
        assert_eq!(without_held("read_fulltext", &read(vec![page(1, &one)]).replace("P1", "P2"), &ctx.documents, &[]), None);
        // A result still on the wire holds its pages; one cut to its head and tail holds them no longer.
        let earlier = read(vec![page(3, &one), page(4, "four")]);
        let again: Value = serde_json::from_str(&without_held("read_fulltext", &read(vec![page(3, &one), page(4, "four")]), "", &[&earlier]).unwrap()).unwrap();
        assert_eq!((again["pages"].clone(), again["held"].as_str().unwrap().starts_with("第 3–4 页")), (json!([]), true));
        let mut wire = tool_results(Protocol::OpenAI, &[("c1".into(), read(vec![page(3, &one.repeat(4))]), false)]);
        assert!(without_held("read_fulltext", &read(vec![page(3, &one.repeat(4))]), "", &crate::compact::results(Protocol::OpenAI, &wire)).is_some());
        crate::compact::trim_results(Protocol::OpenAI, &mut wire);
        assert_eq!(without_held("read_fulltext", &read(vec![page(3, &one.repeat(4))]), "", &crate::compact::results(Protocol::OpenAI, &wire)), None);

        // A part is left out only whole: every paragraph on pages the documents hold, or read before as it is read now.
        let part = |paragraphs: Vec<Value>| json!({"paperId": "b", "label": "P1", "pageCount": 2, "section": "results", "paragraphCount": 9, "from": 4, "next": 6, "paragraphs": paragraphs}).to_string();
        let whole: Value = serde_json::from_str(&without_held("read_fulltext_section", &part(vec![page(1, "Leaves grow. They unfold."), page(2, "two")]), &ctx.documents, &[]).unwrap()).unwrap();
        assert_eq!((whole["paragraphs"].clone(), whole["next"].as_u64(), whole["held"].as_str().unwrap().starts_with("这一部分第 4–5 段的原文还在")), (json!([]), Some(6), true));
        let longer = part(vec![page(1, "a"), page(3, "on a page that was not given")]).replace("\"pageCount\":2", "\"pageCount\":4");
        assert_eq!(without_held("read_fulltext_section", &longer, &ctx.documents, &[]), None);
        assert!(without_held("read_fulltext_section", &longer, "", &[&longer]).is_some());
        assert_eq!(without_held("get_paper", &read(vec![page(1, &one)]), &ctx.documents, &[]), None);
        assert_eq!(ranges(&[1, 2, 3, 5, 8, 9]), "1–3、5、8–9");
    }

    #[test]
    fn a_paper_is_handed_over_without_its_reference_list() {
        let a = paper("a", "Root atlas", "");
        let list = "References\n\n1. Liu Q, Liang Z. Auxin in rice roots. Mol Plant. 2021;14(3):384–94.\n2. Denyer T, Ma X. Auxin in the Arabidopsis root. Dev Cell. 2019;48(6):840–52.\n3. Shaw R, Tian X. Auxin analysis in plants. Mol Plant. 2021;14(1):115–26.";
        let text = fulltext("a", &["Roots grow toward water [2].", "They branch there.", list]);
        for scope in [Scope::Paper("a".into()), Scope::Papers(vec!["a".into()])] {
            let ctx = build_context("L", "", &[&a], &[], &text, &[], &scope, "q", &[]);
            assert!(ctx.documents.contains("They branch there.") && ctx.documents.contains("（此处略去参考文献 3 条）") && !ctx.documents.contains("Denyer"), "{}", ctx.documents);
            assert_eq!((ctx.pages, ctx.pages_omitted), (3, 0));
        }
        assert!(!paper_to_read(&a, Some(&text["a"].1)).0.contains("Denyer"));
        // Asked about the library, a page that says the question's words only in its references is not one that matches.
        assert_eq!(build_context("L", "", &[&a], &[], &text, &[], &Scope::Library, "auxin", &[]).pages, 0);
        assert_eq!(build_context("L", "", &[&a], &[], &text, &[], &Scope::Library, "branch", &[]).pages, 1);
    }

    #[test]
    fn paper_context_reads_everything() {
        let a = paper("a", "Root", "Abs");
        let b = paper("b", "Leaf", "Abs");
        let text = fulltext("b", &["one", "two"]);
        let ctx = build_context("L", "", &[&a, &b], &[], &text, &[], &Scope::Paper("b".into()), "summarise", &[]);
        assert_eq!((ctx.full, ctx.pages, ctx.pages_omitted, ctx.sources.len()), (1, 2, 0, 1));
        assert!(ctx.documents.contains("[P2 p.1]\none") && ctx.documents.contains("[P2 p.2]\ntwo"));
        assert!(!ctx.documents.contains("Root"));
        let none = build_context("L", "", &[&a], &[], &BTreeMap::new(), &[], &Scope::Paper("a".into()), "q", &[]);
        assert!(none.documents.contains("没有可读取的全文"));
    }

    #[test]
    fn papers_side_by_side_are_each_read_and_told_apart() {
        let a = paper("a", "Root", "Abs");
        let b = paper("b", "Leaf", "Abs");
        let c = paper("c", "Stem", "Abs");
        let mut text = fulltext("b", &["leaf one", "leaf two"]);
        text.extend(fulltext("c", &["stem one"]));
        let ctx = build_context("L", "", &[&a, &b, &c], &[], &text, &[], &Scope::Papers(vec!["c".into(), "b".into()]), "compare", &[]);
        assert_eq!((ctx.full, ctx.pages, ctx.pages_omitted, ctx.sources.len(), ctx.files.len()), (2, 3, 0, 2, 2));
        // In the order they stand in, each page under its own paper's label; a paper not among them is not handed over.
        let (stem, leaf) = (ctx.documents.find("[P3 p.1]\nstem one").unwrap(), ctx.documents.find("[P2 p.1]\nleaf one").unwrap());
        assert!(stem < leaf && ctx.documents.contains("[P2 p.2]\nleaf two") && !ctx.documents.contains("Root"));
        // The model is told they are read side by side, and how their pages are cited.
        assert!(ctx.instructions.contains("并排阅读其中 2 篇文献（P2、P3）") && ctx.instructions.contains("[P2 p.3]"));
        // The works a sentence cites are handed over alike, and the model is told what they are and that the citing paper is not among them.
        let cited = build_context("L", "", &[&a, &b, &c], &[], &text, &[], &Scope::Cited(vec!["c".into(), "b".into()]), "check", &[]);
        assert_eq!(cited.documents, ctx.documents);
        assert!(cited.instructions.contains("被引用的 2 篇文献（P2、P3）") && cited.instructions.contains("[P2 p.3]") && !cited.instructions.contains("并排阅读"));
        // One without a full text is said so under its own label.
        let none = build_context("L", "", &[&a, &b], &[], &BTreeMap::new(), &[], &Scope::Papers(vec!["a".into(), "b".into()]), "q", &[]);
        assert!(none.documents.contains("P1 没有可读取的全文") && none.documents.contains("P2 没有可读取的全文"));
        // One budget shared out evenly: a long paper leaves the short one its share.
        let long = "x".repeat(Budget::WHOLE.paper / 3);
        let mut text = fulltext("a", &[&long, &long]);
        text.extend(fulltext("b", &["short"]));
        let ctx = build_context("L", "", &[&a, &b], &[], &text, &[], &Scope::Papers(vec!["a".into(), "b".into()]), "q", &[]);
        assert_eq!((ctx.files[0].pages, ctx.files[0].pages_omitted, ctx.files[1].pages, ctx.pages_omitted), (1, 1, 1, 1));
    }

    #[test]
    fn the_tables_kept_with_a_paper_are_named_for_the_tool_that_reads_them() {
        let (a, b) = (paper("a", "Root", "Abs"), paper("b", "Leaf", "Abs"));
        let file = |id: &str, paper: &str, title: &str, format: &str| PaperFile { id: id.into(), paper_id: paper.into(), title: title.into(), format: format.into(), kind: "supplement".into(), size_bytes: 2048, ..Default::default() };
        let mut files = vec![file("R-1", "b", "Table S1.xlsx", "xlsx"), file("R-2", "b", "Figures.pdf", "pdf"), file("R-3", "a", "other.csv", "csv"), file("R-4", "b", "counts.TSV", "tsv"), file("R-5", "b", "gut sup.docx", "docx"), file("R-6", "a", "theirs.docx", "docx")];
        files[4].local_path = "papers/b/gut sup.docx".into();
        let mut ctx = build_context("L", "", &[&a, &b], &[], &BTreeMap::new(), &[], &Scope::Paper("b".into()), "q", &[]);
        let before = ctx.documents.clone();
        ctx.add_attachments("b", &files);
        // The paper's own tables, by the id `read_table` takes; not its PDFs, not another paper's files.
        assert!(ctx.documents.contains("- Table S1.xlsx（resourceId: R-1，2 KB）") && ctx.documents.contains("resourceId: R-4") && ctx.documents.contains("read_table"));
        assert!(!ctx.documents.contains("R-2") && !ctx.documents.contains("R-3"));
        // Its Word files by the path `read_text_file` takes (#567); not another paper's.
        assert!(ctx.documents.contains("- gut sup.docx（path: papers/b/gut sup.docx，2 KB）") && ctx.documents.contains("read_text_file") && !ctx.documents.contains("theirs.docx"));
        // A paper without one is told nothing; every conversation knows the tool.
        ctx.documents = before.clone();
        ctx.add_attachments("b", &files[1..3]);
        assert_eq!(ctx.documents, before);
        assert!(ctx.instructions.contains("read_table") && ctx.instructions.contains(".docx"));
    }

    #[test]
    fn a_paper_is_read_with_its_attachments_and_cited_by_file() {
        let b = paper("b", "Leaf", "Abs");
        let mut text = fulltext("b", &["main one"]);
        text.get_mut("b").unwrap().0 = PaperFile { id: "F0".into(), title: "leaf.pdf".into(), ..Default::default() };
        let attachment = |id: &str, title: &str| PaperFile { id: id.into(), title: title.into(), kind: "supplement".into(), ..Default::default() };
        let attachments = [(attachment("F1", "figures.pdf"), vec!["Figure S1. Roots".to_string(), "Table S2".to_string()]), (attachment("F2", "scan.pdf"), vec![])];
        let ctx = build_context("L", "", &[&b], &[], &text, &attachments, &Scope::Paper("b".into()), "q", &[]);
        assert!(ctx.documents.contains("[P1 p.1]\nmain one") && ctx.documents.contains("附件 S1：figures.pdf") && ctx.documents.contains("[P1 S1 p.2]\nTable S2"));
        assert!(ctx.documents.contains("附件 S2：scan.pdf") && ctx.instructions.contains("[P1 S1 p.2"));
        let files: Vec<_> = ctx.files.iter().map(|f| (f.file_id.as_str(), f.attachment, f.pages)).collect();
        assert_eq!(files, [("F0", None, 1), ("F1", Some(1), 2), ("F2", Some(2), 0)]);
        assert_eq!(ctx.pages, 3);
        // Cited back: the attachment by its number, the main text without one.
        let cited = citations("见 [P1 S1 p.2 \"Table S2\"]，以及 [P1 p.1]。");
        assert_eq!(cited.iter().map(|c| (c.file, c.page)).collect::<Vec<_>>(), [(Some(1), Some(2)), (None, Some(1))]);
        assert_eq!(quoted_passage("P1", Some(1), 2, 2, "Table S2"), "[P1 S1 p.2 \"Table S2\"]");
        assert_eq!(citations(&quoted_passage("P1", None, 3, 3, "x")).first().map(|c| (c.file, c.page)), Some((None, Some(3))));
        // A passage over a page break names both pages, and is cited back by the first.
        assert_eq!(quoted_passage("P1", None, 3, 4, "x"), "[P1 p.3–4 \"x\"]");
        assert_eq!(citations("[P1 p.3–4 \"x\"] [P2 p.5-6] [P3 p.7x]").iter().map(|c| c.page).collect::<Vec<_>>(), [Some(3), Some(5), None]);
    }

    #[test]
    fn budget_is_counted_not_hidden() {
        let big = "x".repeat(150_000);
        let papers: Vec<Paper> = (0..4).map(|i| paper(&format!("p{i}"), &format!("Paper {i}"), &big)).collect();
        let refs: Vec<&Paper> = papers.iter().collect();
        let ctx = build_context("L", "", &refs, &[], &BTreeMap::new(), &[], &Scope::Library, "anything", &[]);
        assert_eq!((ctx.full, ctx.titles_only), (2, 2));
        assert!(ctx.documents.contains("仅列出题目"));
        assert!(ctx.instructions.contains("另有 2 篇只列出题目"));
    }

    #[test]
    fn a_narrow_window_is_given_less() {
        // A budget is shared as the whole one is, and no part of it is more than there.
        assert_eq!(Budget::of(1_000_000), Budget::WHOLE);
        assert_eq!(Budget::of(usize::MAX), Budget::WHOLE);
        assert_eq!(Budget::of(38_000), Budget { records: 60_000, titles: 18_000, pages: 36_000, paper: 114_000 });
        assert_eq!(Budget::of(0), Budget { records: 0, titles: 0, pages: 0, paper: 0 });
        // Sixty papers of 2,500 bytes each: all of them for a wide window; for a narrow one as many of the most
        // relevant as its 60,000 bytes hold, and the others by their titles.
        let about = "y".repeat(2_400);
        let papers: Vec<Paper> = (0..60).map(|i| paper(&format!("p{i}"), &if i >= 30 { format!("Auxin {i}") } else { format!("Paper {i}") }, &about)).collect();
        let refs: Vec<&Paper> = papers.iter().collect();
        let page = |n: usize| "auxin ".repeat(n);
        let text = fulltext("p40", &[&page(5_000), &page(5_000), &page(5_000)]);
        let wide = build_context("L", "", &refs, &[], &text, &[], &Scope::Library, "auxin", &[]);
        assert_eq!((wide.full, wide.titles_only, wide.omitted, wide.pages), (60, 0, 0, 3));
        let narrow = build_context_with("L", "", &refs, &[], &text, &[], &Scope::Library, "auxin", &[], 0, &Budget::of(38_000));
        assert!((20..30).contains(&narrow.full), "{}", narrow.full);
        assert_eq!((narrow.titles_only, narrow.omitted, narrow.pages), (60 - narrow.full, 0, 1));
        assert!(narrow.given.iter().zip(&papers).all(|(given, paper)| given.record != "full" || paper.title.starts_with("Auxin")));
        assert!(narrow.documents.len() < 114_000 && narrow.documents.len() * 2 < wide.documents.len());
        // One paper read in full stops at the page that does not fit, and says how many are left.
        let one = build_context_with("L", "", &refs, &[], &text, &[], &Scope::Paper("p40".into()), "q", &[], 0, &Budget::of(20_000));
        assert_eq!((one.pages, one.pages_omitted), (2, 1));
        // Side by side, each paper has its share of that.
        let both = build_context_with("L", "", &refs, &[], &text, &[], &Scope::Papers(vec!["p40".into(), "p1".into()]), "q", &[], 0, &Budget::of(20_000));
        assert_eq!((both.pages, both.pages_omitted), (1, 2));
    }

    #[test]
    fn cited_labels() {
        let cite = |label: &str, page: Option<usize>, quote: &str| Citation { label: label.into(), file: None, page, quote: quote.into() };
        assert_eq!(citations("根尖 [P3] 与 [P1 p.5]；另见 [P2, p.7] 和 [P4、P3]，[1] 不是标签。"), [cite("P3", None, ""), cite("P1", Some(5), ""), cite("P2", Some(7), ""), cite("P4", None, "")]);
        // A quoted sentence, with a comma and brackets of its own, in either kind of quotation mark.
        assert_eq!(
            citations("用了 10x 平台 [P1 p.2 \"Libraries were prepared, as described [12], with Chromium.\"]，另见 [P2 p.3 “第二句”] 和 [P1 p.2]。"),
            [cite("P1", Some(2), "Libraries were prepared, as described [12], with Chromium."), cite("P2", Some(3), "第二句"), cite("P1", Some(2), "")]
        );
        // The same quotation twice is one; an unclosed one is no quotation, and what follows is still read.
        assert_eq!(citations("[P1 p.2 \"a b c\"] [P1 p.2 \"a b c\"] [P5 p.1 \"open] [P6]"), [cite("P1", Some(2), "a b c"), cite("P5", Some(1), ""), cite("P6", None, "")]);
        assert_eq!(citations("说了 \"引号\" 的话 [P2]"), [cite("P2", None, "")]);
    }

    #[test]
    fn a_table_only_grows() {
        let ctx = Context { instructions: "I".into(), documents: "D".into(), ..Default::default() };
        let (wire, profile) = ([user_message("hi")], Profile { api_key: "k".into(), ..Default::default() });
        let outside = |name: &str, says: &str| crate::connector::Tool { name: name.into(), tool: name.into(), description: says.into(), input_schema: json!({"type": "object"}), read_only: true };
        let names = |table: &Table| table.tools().iter().map(|tool| tool.name.clone()).collect::<Vec<_>>();
        let sent = |table: &Table| chat_request_with(&profile, &ctx, &wire, &[], table.tools()).unwrap().body["tools"].clone();
        let all = crate::tools::library_catalog();
        let without: Vec<ToolDef> = crate::tools::library_catalog().into_iter().filter(|tool| tool.name != "web_search").collect();

        // A table of the library's tools and those from outside is what a request of both carried before there was a table.
        let mut table = Table::default();
        table.offer(&all, &[outside("notes__find", "找笔记")]);
        assert_eq!(sent(&table), chat_request_with(&profile, &ctx, &wire, &all, &[outside("notes__find", "找笔记")]).unwrap().body["tools"]);
        // The same on offer again: not a byte of it changes.
        let before = sent(&table);
        table.offer(&all, &[outside("notes__find", "找笔记")]);
        assert_eq!(sent(&table), before);

        // What is no longer on offer stays where it was, as it was sent.
        table.offer(&without, &[]);
        assert_eq!(sent(&table), before);
        assert!(table.has("web_search") && table.has("notes__find"));

        // What comes on offer later goes to the end, whatever its place in the catalog: nothing sent before it moves.
        let mut late = Table::default();
        late.offer(&without, &[outside("notes__find", "找笔记")]);
        let head = names(&late);
        late.offer(&all, &[outside("notes__find", "找笔记"), outside("use_skill", "技能：甲")]);
        assert_eq!(names(&late)[..head.len()], head[..]);
        assert_eq!(names(&late)[head.len()..], ["web_search", "use_skill"]);
        // One whose words changed is given as it is now, in its place.
        late.offer(&all, &[outside("use_skill", "技能：甲、乙")]);
        assert_eq!((names(&late).len(), late.tools().last().map(|tool| tool.description.as_str())), (head.len() + 2, Some("技能：甲、乙")));

        // A context built anew starts the table again.
        late.clear();
        assert!(late.is_empty() && !late.has("web_search"));
    }

    #[test]
    fn requests() {
        let ctx = Context { instructions: "I".into(), documents: "D".into(), ..Default::default() };
        let wire = [user_message("hi")];
        let tools = crate::tools::library_catalog();
        let claude = Profile { api_key: "k".into(), ..Default::default() };
        let r = chat_request(&claude, &ctx, &wire, &tools).unwrap();
        assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(r.body["model"], "claude-opus-5-5");
        assert_eq!(r.body["fallbacks"], "default");
        assert_eq!(r.body["system"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(r.body["cache_control"]["type"], "ephemeral");
        assert_eq!(r.body["messages"], json!([{"role": "user", "content": "hi"}]));
        assert!(r.body.get("thinking").is_none() && r.body.get("temperature").is_none() && r.body.get("tool_choice").is_none());
        assert!(r.headers.iter().any(|(k, v)| k == "anthropic-beta" && v == "server-side-fallback-2026-07-01"));
        let tool = r.body["tools"].as_array().unwrap().iter().find(|t| t["name"] == "search_fulltext").unwrap();
        assert!(tool["input_schema"]["properties"]["query"].is_object() && tool["input_schema"]["properties"].get("library").is_none());
        // A proxy does not get the parameters only Anthropic's own API takes.
        let proxied = chat_request(&Profile { base_url: "https://proxy.example/".into(), ..claude.clone() }, &ctx, &wire, &tools).unwrap();
        assert!(proxied.body.get("fallbacks").is_none() && proxied.body.get("cache_control").is_none());
        assert_eq!(proxied.url, "https://proxy.example/v1/messages");
        assert!(chat_request(&claude, &ctx, &wire, &[]).unwrap().body.get("tools").is_none());

        let other = Profile { protocol: Protocol::OpenAI, base_url: "http://localhost:11434/v1".into(), api_key: "k".into(), model: "qwen".into(), ..Default::default() };
        let r = chat_request(&other, &ctx, &wire, &tools).unwrap();
        assert_eq!(r.url, "http://localhost:11434/v1/chat/completions");
        assert_eq!(r.body["messages"][0]["content"], "I\n\nD");
        assert_eq!(r.body["messages"][1]["role"], "user");
        assert_eq!((r.body["tools"][0]["type"].as_str(), r.body["tools"][0]["function"]["parameters"]["type"].as_str()), (Some("function"), Some("object")));
        assert!(chat_request(&Profile { base_url: "ftp://x".into(), api_key: "k".into(), ..Default::default() }, &ctx, &wire, &tools).is_err());
        assert!(!r.headers.iter().any(|(k, _)| k == "x-opencode-session"));
        // OpenCode Go names its session on every interface, the same one each time.
        let session = |r: &HttpRequest| r.headers.iter().find(|(k, _)| k == "x-opencode-session").map(|(_, v)| v.clone());
        let go = Profile { base_url: "https://opencode.ai/inference/go/openai/v1".into(), model: "kimi-k3".into(), ..other.clone() };
        let first = chat_request(&go, &ctx, &wire, &tools).unwrap();
        assert_eq!(first.url, "https://opencode.ai/inference/go/openai/v1/chat/completions");
        let go_claude = Profile { protocol: Protocol::Anthropic, base_url: "https://opencode.ai/inference/go/anthropic".into(), ..go.clone() };
        let second = chat_request(&go_claude, &ctx, &wire, &tools).unwrap();
        assert_eq!(second.url, "https://opencode.ai/inference/go/anthropic/v1/messages");
        assert!(session(&first).is_some_and(|s| s.starts_with("wisp-")) && session(&first) == session(&second));
    }

    #[test]
    fn thinking_per_profile() {
        let body = |protocol: Protocol, base: &str, model: &str, effort: &str| plain_request(&Profile { protocol, base_url: base.into(), api_key: "k".into(), model: model.into(), effort: effort.into(), ..Default::default() }, "s", "p").unwrap().body;
        let claude = |model: &str, effort: &str| body(Protocol::Anthropic, ANTHROPIC_BASE, model, effort);
        // The default sends nothing, and neither does a value from a newer build.
        for effort in ["", "turbo"] {
            let b = claude("claude-opus-5-5", effort);
            assert!(b.get("thinking").is_none() && b.get("output_config").is_none(), "{effort}");
        }
        let b = claude("claude-opus-5-5", "xhigh");
        assert_eq!((&b["thinking"], &b["output_config"]), (&json!({"type": "adaptive"}), &json!({"effort": "xhigh"})));
        // Off, as each model takes it: disabled, between tools, or the lowest effort where thinking cannot stop.
        assert_eq!(claude("claude-haiku-5-5", "off")["thinking"], json!({"type": "disabled"}));
        let b = claude("claude-sonnet-5-5", "off");
        assert!(b["thinking"] == json!({"type": "between_tools"}) && b.get("output_config").is_none());
        for model in ["claude-opus-5-5", "claude-fable-5-2", "anthropic.claude-mythos-5-2"] {
            let b = claude(model, "off");
            assert!(b.get("thinking").is_none() && b["output_config"] == json!({"effort": "low"}), "{model}");
        }

        let chat = |base: &str, effort: &str| body(Protocol::OpenAI, base, "m", effort);
        assert!(chat("https://api.deepseek.com/v1", "").get("reasoning_effort").is_none());
        assert_eq!((&chat("https://api.openai.com/v1", "medium")["reasoning_effort"], &chat("https://api.openai.com/v1", "max")["reasoning_effort"]), (&json!("medium"), &json!("high")));
        assert_eq!(chat("https://api.openai.com/v1", "off")["reasoning_effort"], "none");
        assert_eq!(chat("https://api.deepseek.com/v1", "off")["thinking"], json!({"type": "disabled"}));
        assert_eq!(chat("https://dashscope.aliyuncs.com/compatible-mode/v1", "off")["enable_thinking"], false);
        let responses = |effort: &str| body(Protocol::Responses, "https://api.openai.com/v1", "m", effort);
        assert_eq!((&responses("off")["reasoning"], &responses("xhigh")["reasoning"]), (&json!({"effort": "none"}), &json!({"effort": "high"})));
        assert!(responses("").get("reasoning").is_none());
    }

    #[test]
    fn translation_request() {
        let profile = Profile { api_key: "k".into(), effort: "off".into(), model: "claude-haiku-5-5".into(), ..Default::default() };
        let r = translate_request(&profile, "  ", " Root stem cells. ").unwrap();
        assert_eq!((r.body["system"].as_str(), r.body["messages"][0]["content"].as_str()), (Some(TRANSLATION_PROMPT), Some("Root stem cells.")));
        assert_eq!(r.body["thinking"], json!({"type": "disabled"}));
        assert_eq!(translate_request(&profile, "译成日语。", "x").unwrap().body["system"], "译成日语。");
        // Nothing to translate, and a text that would have to be cut, are both refused.
        assert!(translate_request(&profile, "", "  ").is_err());
        assert!(translate_request(&profile, "", &"a".repeat(TRANSLATE_LIMIT + 1)).is_err());
    }

    #[test]
    fn writing_requests() {
        let profile = Profile { api_key: "k".into(), model: "claude-opus-5-5".into(), ..Default::default() };
        let none = crate::versions::Ask::default();
        let examples = vec![
            Example { text: "Root growth is limited by soil strength.".into(), cite: "Smith et al., 2020".into(), key: "Smith2020".into(), page: Some(3), heading: "Introduction".into() },
            Example { text: "Ethylene mediates the response.".into(), cite: "Lee, 2019".into(), key: String::new(), page: None, heading: String::new() },
        ];
        let paragraph = "  Compacted soil slows roots (Smith et al., 2020).  ";
        let r = assist_request(&profile, &Assist::Rewrite, "English", paragraph, &examples, &[], &none).unwrap();
        let (system, message) = (r.body["system"].as_str().unwrap(), r.body["messages"][0]["content"].as_str().unwrap());
        // The language, the rule that citations stay, and every candidate with where it is from.
        assert!(system.contains("稿件语言是英文") && system.contains("保持原样"));
        assert!(message.contains("[1] ([@Smith2020], p. 3, Introduction) Root growth is limited by soil strength."));
        assert!(message.contains("[2] (Lee, 2019) Ethylene mediates the response."));
        assert!(message.contains("已有的引用一个都不能删") && message.contains("候选句正文里引用的其他文献") && message.contains("不要照抄") && message.ends_with("要改写的段落：\nCompacted soil slows roots (Smith et al., 2020)."));
        // Without candidates there is nothing to rewrite after.
        assert!(assist_request(&profile, &Assist::Rewrite, "English", paragraph, &[], &[], &none).is_err());
        let many: Vec<Example> = (0..20).map(|n| Example { text: format!("Sentence {n}."), ..Default::default() }).collect();
        let message = assist_prompt(&Assist::Rewrite, "en", "x", &many, &[], &none).unwrap().1;
        assert!(message.contains("Sentence 11.") && !message.contains("Sentence 12."));

        // A translation and a rewording ask for three versions under headings.
        let ask = crate::versions::Ask { source: "zh".into(), terms: vec![("根系".into(), "root system".into())], requirement: "American spelling".into(), ..Default::default() };
        let (system, message) = assist_prompt(&Assist::Translate, "English", "根系在紧实土壤中生长变慢。", &[], &[], &ask).unwrap();
        assert!(system.contains("【贴近原文】") && message.contains("把下面的中文文字译成英文的学术论文文字") && message.contains("- 根系 → root system") && message.contains("American spelling") && message.ends_with("根系在紧实土壤中生长变慢。"));
        assert!(assist_prompt(&Assist::Reword, "zh", "根系变慢。", &[], &[], &none).unwrap().1.contains("仍用中文"));
        assert!(Assist::Reword.versions() && !Assist::Polish.versions());
        // 润色 keeps the glossary's terms and follows the requirement; without either it is asked as before.
        let kept = crate::versions::Ask { terms: vec![("niche".into(), "niche".into())], requirement: "American spelling".into(), ..Default::default() };
        assert!(assist_prompt(&Assist::Polish, "", "The niche grows slow.", &[], &[], &kept).unwrap().1.ends_with("不换成别的说法：\n- niche\n\n这份稿件的要求：American spelling"));
        assert_eq!(Assist::Translate.title("German"), "译成german");
        let message = assist_prompt(&Assist::Polish, "", "Roots grows slow.", &[], &[], &none).unwrap().1;
        assert!(message.contains("改得越少越好") && message.ends_with("Roots grows slow."));

        // The person's own command: the paragraph where {} stands, else at the end.
        let own = vec![Command { name: "style".into(), about: String::new(), template: "按本刊格式检查：{}。".into() }, Command { name: "short".into(), about: String::new(), template: "缩短到两句。".into() }];
        assert_eq!(assist_prompt(&Assist::Own("style".into()), "English", "Roots.", &[], &own, &none).unwrap().1, "按本刊格式检查：Roots.。");
        assert_eq!(assist_prompt(&Assist::Own("short".into()), "English", "Roots.", &[], &own, &none).unwrap().1, "缩短到两句。\n\nRoots.");
        // Whatever writes the passage anew is told to keep a formula as written, one version or three; a person's own
        // command is not.
        let (one, example) = (crate::versions::Ask { single: true, ..Default::default() }, [Example { text: "The rate rose.".into(), ..Default::default() }]);
        for (assist, ask, kept) in [(Assist::Polish, &none, true), (Assist::Rewrite, &none, true), (Assist::Reword, &none, true), (Assist::Translate, &none, true), (Assist::Reword, &one, true), (Assist::Translate, &one, true), (Assist::Own("short".into()), &none, false)] {
            assert_eq!(assist_prompt(&assist, "en", "The rate is $v = \\frac{V_{max}[S]}{K_m + [S]}$.", &example, &own, ask).unwrap().0.ends_with(KEEP_FORMULAS), kept, "{assist:?}");
        }
        assert!(assist_prompt(&Assist::Own("gone".into()), "English", "Roots.", &[], &own, &none).is_err());
        // Nothing to work on, and too much, are refused before anything is sent.
        assert!(assist_prompt(&Assist::Polish, "English", " \n ", &[], &[], &none).is_err());

        // 配引用 is not a version of the paragraph: it is `citefind`'s.
        assert!(assist_prompt(&Assist::Cite, "en", "x", &[], &[], &none).is_err());
        assert!(assist_prompt(&Assist::Polish, "English", &"a".repeat(ASSIST_LIMIT + 1), &[], &[], &none).is_err());
    }

    #[test]
    fn paragraph_under_the_caret() {
        let text = "First one.\n\n  Second one.  \nThird.";
        let at = |caret: usize| &text[paragraph_at(text, caret)];
        assert_eq!((at(0), at(5), at(15), at(text.len())), ("First one.", "First one.", "Second one.", "Third."));
        // On the empty line after a paragraph: that paragraph.
        assert_eq!(at(11), "First one.");
        assert!(paragraph_at("\n\n", 1).is_empty());
    }

    #[test]
    fn differences_word_by_word() {
        let (before, after) = word_diff("Roots grows slow in soil.", "Roots grow slowly in soil.").unwrap();
        assert_eq!(before, vec![(Change::Same, "Roots ".into()), (Change::Removed, "grows".into()), (Change::Same, " ".into()), (Change::Removed, "slow".into()), (Change::Same, " in soil.".into())]);
        assert_eq!(after, vec![(Change::Same, "Roots ".into()), (Change::Added, "grow".into()), (Change::Same, " ".into()), (Change::Added, "slowly".into()), (Change::Same, " in soil.".into())]);
        // Each side put together is its text again.
        let joined = |pieces: &[(Change, String)]| pieces.iter().map(|(_, text)| text.as_str()).collect::<String>();
        assert_eq!((joined(&before), joined(&after)), ("Roots grows slow in soil.".to_string(), "Roots grow slowly in soil.".to_string()));
        // A translation shares nothing worth marking.
        assert!(word_diff("根系在紧实土壤中生长变慢。", "Roots grow slowly in compacted soil.").is_none());
    }

    fn read(protocol: Protocol, lines: &[&str]) -> (String, Turn) {
        let mut reader = TurnReader::new(protocol);
        let mut text = String::new();
        for line in lines {
            if let Some(more) = reader.line(line).unwrap() { text.push_str(&more) }
        }
        (text, reader.finish())
    }

    #[test]
    fn anthropic_turn_with_tools() {
        let (text, turn) = read(
            Protocol::Anthropic,
            &[
                "event: content_block_start",
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig=="}}"#,
                r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"先查"}}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"全文。"}}"#,
                r#"data: {"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"search_fulltext","input":{}}}"#,
                r#"data: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"query\": \"chro"}}"#,
                r#"data: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"mium\"}"}}"#,
                r#"data: {"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"toolu_2","name":"library_status","input":{}}}"#,
                r#"data: {"type":"content_block_stop","index":3}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":30}}"#,
            ],
        );
        assert_eq!(text, "先查全文。");
        assert_eq!(turn.stop, "tool_use");
        assert!(turn.runnable());
        assert_eq!(turn.calls, [ToolCall { id: "toolu_1".into(), name: "search_fulltext".into(), args: Ok(json!({"query": "chromium"})) }, ToolCall { id: "toolu_2".into(), name: "library_status".into(), args: Ok(json!({})) }]);
        // The turn goes back as it came: thinking with its signature, text, and both calls with their input.
        assert_eq!(
            turn.message,
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "hm", "signature": "sig=="},
                {"type": "text", "text": "先查全文。"},
                {"type": "tool_use", "id": "toolu_1", "name": "search_fulltext", "input": {"query": "chromium"}},
                {"type": "tool_use", "id": "toolu_2", "name": "library_status", "input": {}},
            ]})
        );
        assert_eq!(
            tool_results(Protocol::Anthropic, &[("toolu_1".into(), "{}".into(), false), ("toolu_2".into(), "坏了".into(), true)]),
            [json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "{}", "is_error": false}, {"type": "tool_result", "tool_use_id": "toolu_2", "content": "坏了", "is_error": true}]})]
        );
    }

    #[test]
    fn anthropic_turn_edges() {
        // A plain answer; an empty text block is not sent back.
        let (text, turn) = read(
            Protocol::Anthropic,
            &[
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
                r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello [P1]"}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
            ],
        );
        assert_eq!((text.as_str(), turn.calls.len(), turn.stop.as_str()), ("Hello [P1]", 0, "end_turn"));
        assert_eq!(turn.message["content"], json!([{"type": "text", "text": "Hello [P1]"}]));

        // Cut off inside a call: the half-written arguments are an error, and nothing may run.
        let (_, cut) = read(
            Protocol::Anthropic,
            &[
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"get_paper","input":{}}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"id\": \"P"}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#,
            ],
        );
        assert!(!cut.runnable() && cut.calls[0].args.is_err());
        assert_eq!(cut.message["content"][0]["input"], json!({}));

        // Another model took over: thinking and calls before the fallback block are dropped, the block stays.
        let (_, fell) = read(
            Protocol::Anthropic,
            &[
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"a","signature":"s"}}"#,
                r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"old","name":"get_paper","input":{}}}"#,
                r#"data: {"type":"content_block_start","index":2,"content_block":{"type":"fallback","model":"claude-opus-4-8"}}"#,
                r#"data: {"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"new","name":"library_status","input":{}}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            ],
        );
        assert_eq!(fell.calls.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(fell.message["content"].as_array().unwrap().iter().map(|b| b["type"].as_str().unwrap()).collect::<Vec<_>>(), ["fallback", "tool_use"]);

        // Nothing at all, and an error inside the stream.
        let (_, nothing) = read(Protocol::Anthropic, &["event: ping", "data: {\"type\":\"ping\"}"]);
        assert_eq!((nothing.message.clone(), nothing.stop.as_str()), (Value::Null, "end"));
        assert_eq!(TurnReader::new(Protocol::Anthropic).line(r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#), Err("Overloaded".into()));
    }

    #[test]
    fn thinking_goes_back_with_its_turn() {
        // DeepSeek (and Kimi, GLM) stream their thinking as `reasoning_content`: not shown, but sent back with the turn,
        // or DeepSeek refuses the next step of a tool loop with HTTP 400.
        let (text, turn) = read(
            Protocol::OpenAI,
            &[
                r#"data: {"choices":[{"delta":{"role":"assistant","content":null,"reasoning_content":"先看"},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{"reasoning_content":"全文。"},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"library_status","arguments":"{}"}}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ],
        );
        assert_eq!(text, "");
        assert_eq!(turn.message, json!({"role": "assistant", "content": null, "reasoning_content": "先看全文。", "tool_calls": [{"id": "call_a", "type": "function", "function": {"name": "library_status", "arguments": "{}"}}]}));
        let profile = Profile { protocol: Protocol::OpenAI, base_url: "https://api.deepseek.com".into(), api_key: "k".into(), model: "deepseek-v4-pro".into(), ..Default::default() };
        let ctx = Context { instructions: "I".into(), documents: "D".into(), ..Default::default() };
        let mut wire = vec![user_message("Q")];
        wire.extend(turn.wire());
        wire.extend(tool_results(Protocol::OpenAI, &[("call_a".into(), "{}".into(), false)]));
        let next = chat_request(&profile, &ctx, &wire, &[]).unwrap();
        assert_eq!(next.body["messages"][2]["reasoning_content"], "先看全文。");
        // A service that sends no thinking gets none back.
        let (_, plain) = read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{"content":"Hi"},"finish_reason":"stop"}]}"#]);
        assert!(plain.message.get("reasoning_content").is_none());
    }

    #[test]
    fn openai_turn_with_tools() {
        let (text, turn) = read(
            Protocol::OpenAI,
            &[
                r#"data: {"choices":[{"delta":{"role":"assistant","content":"查一下"},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"read_fulltext","arguments":""}}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"paperId\":"}}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"P2\"}"}},{"index":1,"function":{"name":"library_status","arguments":"{}"}}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
                "data: [DONE]",
            ],
        );
        assert_eq!((text.as_str(), turn.stop.as_str()), ("查一下", "tool_calls"));
        // The second call came without an id.
        assert_eq!(turn.calls, [ToolCall { id: "call_a".into(), name: "read_fulltext".into(), args: Ok(json!({"paperId": "P2"})) }, ToolCall { id: "call_1".into(), name: "library_status".into(), args: Ok(json!({})) }]);
        assert_eq!(turn.message["content"], "查一下");
        assert_eq!(turn.message["tool_calls"][0], json!({"id": "call_a", "type": "function", "function": {"name": "read_fulltext", "arguments": "{\"paperId\":\"P2\"}"}}));
        assert_eq!(tool_results(Protocol::OpenAI, &[("call_a".into(), "{}".into(), false), ("call_1".into(), "x".into(), true)]), [json!({"role": "tool", "tool_call_id": "call_a", "content": "{}"}), json!({"role": "tool", "tool_call_id": "call_1", "content": "x"})]);

        let (text, plain) = read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{"content":"Hi"},"finish_reason":null}]}"#, r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#, "data: [DONE]"]);
        assert_eq!((text.as_str(), plain.stop.as_str(), plain.message), ("Hi", "stop", json!({"role": "assistant", "content": "Hi"})));
        let (_, bad) = read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"get_paper","arguments":"[1]"}}]},"finish_reason":"length"}]}"#]);
        assert!(bad.calls[0].args.is_err() && !bad.runnable());
        assert_eq!(bad.message["tool_calls"][0]["function"]["arguments"], "{}");
        assert!(stop_note("refusal").is_some() && stop_note("end_turn").is_none() && stop_note("tool_use").is_none());
        assert_eq!(error_message(401, r#"{"error":{"message":"bad key"}}"#), "API Key 无效或没有权限（HTTP 401）：bad key");
    }

    #[test]
    fn responses_turn_with_tools() {
        let profile = Profile { protocol: Protocol::Responses, base_url: "https://api.openai.com/v1/".into(), api_key: "k".into(), model: "gpt-x".into(), ..Default::default() };
        let ctx = Context { instructions: "I".into(), documents: "D".into(), ..Default::default() };
        let mut wire = vec![user_message("哪篇提到 Chromium？")];
        let r = chat_request(&profile, &ctx, &wire, &crate::tools::library_catalog()).unwrap();
        assert_eq!(r.url, "https://api.openai.com/v1/responses");
        assert!(r.headers.iter().any(|(k, v)| k == "authorization" && v == "Bearer k"));
        assert_eq!((r.body["instructions"].as_str(), r.body["store"].as_bool(), r.body["include"][0].as_str(), r.body["stream"].as_bool()), (Some("I\n\nD"), Some(false), Some("reasoning.encrypted_content"), Some(true)));
        assert_eq!(r.body["input"], json!([{"role": "user", "content": "哪篇提到 Chromium？"}]));
        // A function tool is flat here: no `function` wrapper as in chat completions.
        let tool = r.body["tools"].as_array().unwrap().iter().find(|t| t["name"] == "search_fulltext").unwrap();
        assert_eq!((tool["type"].as_str(), tool["parameters"]["type"].as_str(), tool.get("function")), (Some("function"), Some("object"), None));
        assert!(r.body.get("messages").is_none() && chat_request(&profile, &ctx, &wire, &[]).unwrap().body.get("tools").is_none());

        let (text, turn) = read(
            Protocol::Responses,
            &[
                "event: response.created",
                r#"data: {"type":"response.created","response":{"id":"resp_1","status":"in_progress"}}"#,
                r#"data: {"type":"response.output_item.done","output_index":0,"item":{"id":"rs_1","type":"reasoning","summary":[],"encrypted_content":"gAAA"}}"#,
                r#"data: {"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"先查"}"#,
                r#"data: {"type":"response.output_text.delta","output_index":1,"content_index":0,"delta":"全文。"}"#,
                r#"data: {"type":"response.output_item.done","output_index":1,"item":{"id":"msg_1","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"先查全文。","annotations":[]}]}}"#,
                r#"data: {"type":"response.function_call_arguments.delta","output_index":2,"delta":"{\"query\":"}"#,
                r#"data: {"type":"response.output_item.done","output_index":2,"item":{"id":"fc_1","type":"function_call","status":"completed","call_id":"call_1","name":"search_fulltext","arguments":"{\"query\":\"chromium\"}"}}"#,
                r#"data: {"type":"response.completed","response":{"id":"resp_1","status":"completed"}}"#,
            ],
        );
        assert_eq!((text.as_str(), turn.stop.as_str(), turn.runnable()), ("先查全文。", "tool_calls", true));
        assert_eq!(turn.calls, [ToolCall { id: "call_1".into(), name: "search_fulltext".into(), args: Ok(json!({"query": "chromium"})) }]);
        // Every item goes back as it came, the encrypted reasoning first, then the result by call id.
        let items = turn.wire();
        assert_eq!(items.iter().map(|item| item["type"].as_str().unwrap()).collect::<Vec<_>>(), ["reasoning", "message", "function_call"]);
        assert_eq!(items[0]["encrypted_content"], "gAAA");
        wire.extend(items);
        wire.extend(tool_results(Protocol::Responses, &[("call_1".into(), "{\"total\":1}".into(), false)]));
        let next = chat_request(&profile, &ctx, &wire, &[]).unwrap();
        assert_eq!(next.body["input"].as_array().unwrap().len(), 5);
        assert_eq!(next.body["input"][4], json!({"type": "function_call_output", "call_id": "call_1", "output": "{\"total\":1}"}));

        // A plain answer, a cut-off one, and the two ways a failure is reported.
        let (text, plain) = read(Protocol::Responses, &[r#"data: {"type":"response.output_text.delta","delta":"Hi"}"#, r#"data: {"type":"response.output_item.done","output_index":0,"item":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hi"}]}}"#, r#"data: {"type":"response.completed","response":{}}"#]);
        assert_eq!((text.as_str(), plain.stop.as_str(), plain.calls.len(), plain.wire().len()), ("Hi", "stop", 0, 1));
        let (_, cut) = read(Protocol::Responses, &[r#"data: {"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"c","name":"get_paper","arguments":"{\"id\":"}}"#, r#"data: {"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#]);
        assert!(!cut.runnable() && cut.calls[0].args.is_err() && stop_note(&cut.stop).is_some());
        assert_eq!(TurnReader::new(Protocol::Responses).line(r#"data: {"type":"response.failed","response":{"error":{"code":"server_error","message":"boom"}}}"#), Err("boom".into()));
        assert_eq!(TurnReader::new(Protocol::Responses).line(r#"data: {"type":"error","code":"rate_limit_exceeded","message":"slow down"}"#), Err("slow down".into()));
        let (_, nothing) = read(Protocol::Responses, &[]);
        assert_eq!((nothing.message.clone(), nothing.wire().len(), nothing.stop.as_str()), (Value::Null, 0, "end"));

        let plain = plain_request(&profile, "S", "Q").unwrap();
        assert_eq!((plain.body["instructions"].clone(), plain.body["input"].clone()), (json!("S"), json!([{"role": "user", "content": "Q"}])));
        // One turn of the other protocols is one message.
        assert_eq!(Turn { message: json!({"role": "assistant", "content": "x"}), calls: vec![], stop: "stop".into() }.wire().len(), 1);
    }

    #[test]
    fn labels_for_tools() {
        let a = paper("a", "Root", "");
        let b = paper("b", "Leaf", "");
        let c = paper("c", "Stem", "");
        // The list in view is a and b; the library also holds c.
        let mut ctx = build_context("L", "", &[&a, &b], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &[]);
        ctx.add_sources(&[a.clone(), c.clone()]);
        assert_eq!(ctx.sources.iter().map(|s| (s.label.as_str(), s.paper_id.as_str())).collect::<Vec<_>>(), [("P1", "a"), ("P2", "b"), ("P3", "c")]);
        // One paper keeps the label it has in the whole list; the others follow the highest.
        let mut one = build_context("L", "", &[&a, &b], &[], &BTreeMap::new(), &[], &Scope::Paper("b".into()), "q", &[]);
        one.add_sources(&[a.clone(), b.clone(), c.clone()]);
        assert_eq!(one.sources.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["P2", "P3", "P4"]);

        let mut args = json!({"paperId": "p3", "page": 2});
        resolve_labels(&mut args, &ctx.sources);
        assert_eq!(args, json!({"paperId": "c", "page": 2}));
        let mut unknown = json!({"id": "P9"});
        resolve_labels(&mut unknown, &ctx.sources);
        assert_eq!(unknown, json!({"id": "P9"}));
        // A list of changes names its papers the same way.
        let mut changes = json!({"changes": [{"id": "P1", "addTags": ["P2"]}, {"id": "zzz", "starred": true}]});
        resolve_labels(&mut changes, &ctx.sources);
        assert_eq!(changes, json!({"changes": [{"id": "a", "addTags": ["P2"]}, {"id": "zzz", "starred": true}]}));
        let mut result = json!({"total": 1, "hits": [{"paperId": "c", "page": 1}], "papers": [{"id": "a"}, {"id": "zzz"}]});
        add_labels(&mut result, &ctx.sources);
        assert_eq!(result, json!({"total": 1, "hits": [{"paperId": "c", "page": 1, "label": "P3"}], "papers": [{"id": "a", "label": "P1"}, {"id": "zzz"}]}));
        assert!(ctx.instructions.contains("search_fulltext") && ctx.instructions.contains("label"));
    }

    #[test]
    fn query_ideas() {
        let (system, prompt) = query_prompt("根", "根尖发育", "单细胞 干细胞微环境", &["pubmed".into(), "arxiv".into()]);
        assert!(system.contains("检索"));
        assert!(prompt.contains("主题：根尖发育") && prompt.contains("单细胞 干细胞微环境") && prompt.contains("- pubmed：PubMed 检索式") && prompt.contains("- arxiv：") && !prompt.contains("- crossref"));
        // No topic, no line for it.
        assert!(!query_prompt("根", " ", "x", &[]).1.contains("主题："));

        let reply = "好的：\n```json\n[{\"source\": \"PubMed\", \"query\": \" root[Title] AND \\\"single cell\\\" \", \"why\": \"聚焦\"},\n {\"source\": \"scholar\", \"query\": \"x\"}, {\"source\": \"arxiv\", \"query\": \"\"}, {\"source\": \"arxiv\", \"query\": \"abs:[root]\"}]\n```";
        assert_eq!(
            parse_queries(reply).unwrap(),
            [QueryIdea { source: "pubmed".into(), query: "root[Title] AND \"single cell\"".into(), why: "聚焦".into() }, QueryIdea { source: "arxiv".into(), query: "abs:[root]".into(), why: String::new() }]
        );
        for bad in ["我不知道", "[]", "] [", "[{\"source\": \"pubmed\"}]"] {
            assert!(parse_queries(bad).is_err(), "{bad}");
        }

        let claude = Profile { api_key: "k".into(), ..Default::default() };
        let r = plain_request(&claude, "S", "Q").unwrap();
        assert_eq!((r.body["system"].clone(), r.body["messages"].clone()), (json!("S"), json!([{"role": "user", "content": "Q"}])));
        assert!(r.body.get("cache_control").is_none() && r.body.get("tools").is_none() && r.body["fallbacks"] == "default");
        let other = plain_request(&Profile { protocol: Protocol::OpenAI, base_url: "http://x/v1".into(), api_key: "k".into(), model: "m".into(), ..Default::default() }, "S", "Q").unwrap();
        assert_eq!(other.body["messages"], json!([{"role": "system", "content": "S"}, {"role": "user", "content": "Q"}]));
        assert!(plain_request(&Profile::default(), "S", "Q").is_err());
        // A talk: the person's words and the model's by turns, under the same instructions.
        let talk = talk_request(&claude, "S", &["Q", "A", "Q2"]).unwrap();
        assert_eq!((talk.body["system"].clone(), talk.body["messages"].clone()), (json!("S"), json!([{"role": "user", "content": "Q"}, {"role": "assistant", "content": "A"}, {"role": "user", "content": "Q2"}])));
    }

    #[test]
    fn the_connection_test() {
        // Asked as a task would ask: the thinking the profile sets goes along.
        let asked = test_request(&Profile { protocol: Protocol::OpenAI, base_url: "https://api.deepseek.com".into(), api_key: "k".into(), model: "deepseek-v4-flash".into(), effort: "off".into(), ..Default::default() }).unwrap();
        assert_eq!((asked.url.as_str(), asked.body["messages"][1]["content"].as_str(), &asked.body["thinking"]), ("https://api.deepseek.com/chat/completions", Some(TEST_QUESTION), &json!({"type": "disabled"})));
        assert!(asked.body.get("tools").is_none());
        // What is missing is said before anything is sent.
        assert!(test_request(&Profile { protocol: Protocol::OpenAI, base_url: "https://x/v1".into(), api_key: "k".into(), model: " ".into(), ..Default::default() }).unwrap_err().contains("模型名称"));
        // The reply's first line is enough, and a long one is cut.
        assert_eq!((test_reply("\n  Ready.\nAnything else?"), test_reply("")), ("Ready.".to_string(), String::new()));
        assert_eq!(test_reply(&"很长".repeat(60)).chars().count(), 81);
    }

    #[test]
    fn screening_judgements() {
        let p = paper("a", "Root stem cell niche", "WOX5 maintains the quiescent centre of the Arabidopsis root.");
        let pages = vec!["Introduction.".to_string(), "Libraries were prepared with\n10x Genomics Chromium.".to_string()];
        let (system, prompt, basis) = screen_prompt("根尖发育", "只收拟南芥根的单细胞研究", &p, Some(&pages));
        assert!(system.contains("uncertain") && !system.contains("related") && system.contains("逐字"));
        assert!(prompt.starts_with("筛选标准：只收拟南芥根的单细胞研究\n文献库的主题：根尖发育\n") && prompt.contains("题目：Root stem cell niche") && prompt.contains("[p.2]\nLibraries were prepared"));
        assert_eq!(basis, "fulltext");
        assert_eq!(screen_prompt("t", "", &p, None).2, "abstract");
        assert_eq!(screen_prompt("t", "", &p, Some(&[" ".to_string()])).2, "abstract");
        assert_eq!(screen_prompt("t", "", &paper("b", "Only a title", ""), None).2, "none");

        // The quotation is found across the line break and case of the page, and its page kept.
        let judged = parse_judgement("```json\n{\"verdict\": \"Include\", \"reason\": \" 用了 10x 平台 \", \"excerpt\": \"prepared with 10X genomics chromium\", \"confidence\": 1.4}\n```", &p, Some(&pages)).unwrap();
        assert_eq!(judged, Judgement { verdict: "included".into(), reason: "用了 10x 平台".into(), excerpt: "prepared with 10X genomics chromium".into(), page: Some(2), confidence: Some(1.) });
        // `related`, a verdict of earlier prompts, is left to the person.
        let related = parse_judgement(r#"{"verdict": "related", "excerpt": "WOX5 maintains the quiescent centre"}"#, &p, None).unwrap();
        assert_eq!((related.verdict.as_str(), related.excerpt.as_str(), related.page, related.confidence), ("uncertain", "WOX5 maintains the quiescent centre", None, None));
        // A quotation that is not in the text is not evidence.
        let invented = parse_judgement(r#"{"verdict": "irrelevant", "reason": "r", "excerpt": "This paper studies leaves only."}"#, &p, Some(&pages)).unwrap();
        assert_eq!((invented.verdict.as_str(), invented.excerpt.as_str()), ("irrelevant", ""));
        assert_eq!(locate_quote("WOX5", &p, None), None);
        for bad in ["不知道", r#"{"verdict": "maybe"}"#, "} {"] {
            assert!(parse_judgement(bad, &p, None).is_err(), "{bad}");
        }
    }

    #[test]
    fn slash_commands() {
        assert_eq!(read_input("  WOX5 做什么？ ", &[], &[]).unwrap(), Input::Ask("WOX5 做什么？".into()));
        let search = expand_slash("/search 10x Genomics");
        assert!(search.starts_with("在文献库里检索：10x Genomics\n") && search.contains("search_fulltext"));
        let cite = expand_slash("/cite 根尖有干细胞。\n它们由 WOX5 维持。");
        assert!(cite.contains("根尖有干细胞。\n它们由 WOX5 维持。") && cite.contains("find_citations"));
        assert!(read_input("/search", &[], &[]).unwrap_err().contains("/search 后面写上内容"));
        assert!(read_input("/dance now", &[], &[]).unwrap_err().contains("/cite"));
        // The command that is not offered: taken when typed in full, and one's own of that name comes first.
        assert_eq!(read_input("/ria", &[], &[]).unwrap(), Input::Audit);
        assert!(read_input("/ria x", &[], &[]).unwrap_err().starts_with("没有 /ria 这个命令") && !read_input("/nope", &[], &[]).unwrap_err().contains("ria"));
        assert_eq!(read_input("/ria", &[Command { name: "ria".into(), about: String::new(), template: "mine".into() }], &[]).unwrap(), Input::Ask("mine".into()));
        assert!(slash_matches("/r", &[], &[]).iter().all(|offer| offer.name != AUDIT) && SLASH.iter().all(|command| command.name != AUDIT));
        // Letters of it in the description of a command or a skill do not put that one in the way of it.
        let bacteria = [Command { name: "strains".into(), about: "Compare bacteria".into(), template: "{}".into() }];
        assert!(slash_matches("/ria", &bacteria, &[]).is_empty() && slash_matches("/bacteria", &bacteria, &[]).len() == 1);
        assert_eq!(read_input("/new", &[], &[]).unwrap(), Input::NewChat);
        assert_eq!(read_input("/compact", &[], &[]).unwrap(), Input::Compact);
        // A message that cannot be expanded is replayed as it was typed.
        assert_eq!(expand_slash("/dance now"), "/dance now");
        // Every command that stands for a request says what to write after it.
        assert!(SLASH.iter().all(|command| command.template.is_empty() == command.hint.is_empty() && command.template.contains("{}") != command.template.is_empty()));
        // Expanding /review preserves the topic and asks for both decisions before drafting.
        let review = expand_slash("/review 根系如何感知土壤紧实");
        assert!(review.contains("根系如何感知土壤紧实") && review.contains("等待用户确认或调整") && review.contains("等待用户明确确认"));
        // The framework from the published reviews comes before the outline, which is built against it.
        let (framework, outline) = (review.find("2. 初步框架").unwrap(), review.find("3. 重建大纲").unwrap());
        assert!(framework < outline && review[framework..outline].contains("search_online") && review[outline..].contains("对照初步框架"));
    }

    #[test]
    fn own_commands() {
        let command = |name: &str, about: &str, template: &str| Command { name: name.into(), about: about.into(), template: template.into() };
        let own = [command("style-check", "找出空泛的表达", "指出下面文字里的套话：\n{}\n保留 {} 里的数值。"), command("润色", "", "把上一个回答改得更简洁。"), command("search", "mine", "x"), command("empty", "", "  ")];
        // The text after the name goes where the template says, as it is: braces in it are not read again.
        assert_eq!(read_input("/style-check a {} b\n第二行", &own, &[]).unwrap(), Input::Ask("指出下面文字里的套话：\na {} b\n第二行\n保留 a {} b\n第二行 里的数值。".into()));
        assert!(read_input("/style-check  ", &own, &[]).unwrap_err().contains("/style-check 后面写上内容"));
        // A template without a place for it stands alone, and takes what follows at its end.
        assert_eq!(read_input("/润色", &own, &[]).unwrap(), Input::Ask("把上一个回答改得更简洁。".into()));
        assert_eq!(read_input("/润色 用英文", &own, &[]).unwrap(), Input::Ask("把上一个回答改得更简洁。\n\n用英文".into()));
        assert!(read_input("/empty", &own, &[]).unwrap_err().contains("还没有写模板"));
        // A built-in command is never replaced by one of the same name.
        assert!(matches!(read_input("/search x", &own, &[]), Ok(Input::Ask(prompt)) if prompt.starts_with("在文献库里检索：x")));
        assert!(read_input("/dance", &own, &[]).unwrap_err().contains("/style-check（找出空泛的表达）、/润色"));
        // A conversation from before the request was kept does not guess at a template.
        assert_eq!(expand_slash("/style-check 一段话"), "/style-check 一段话");

        let names = |input: &str| slash_matches(input, &own, &[]).into_iter().map(|offer| offer.name).collect::<Vec<_>>();
        assert_eq!(names("/"), ["search", "cite", "review", "compare", "write", "slides", "verify", "citecheck", "compact", "new", "style-check", "润色", "empty"]);
        assert_eq!(names("/s"), ["search", "slides", "style-check"]);
        assert_eq!(names("/润"), ["润色"]);
        assert_eq!(names("/空泛"), ["style-check"]);
        let offers = slash_matches("/", &own, &[]);
        assert!(offers.iter().all(|offer| offer.custom == !SLASH.iter().any(|command| command.name == offer.name) && offer.runs == matches!(offer.name.as_str(), "new" | "compact")));

        let problem = |name: &str| command_name_problem(name, own.iter().map(|command| command.name.as_str()));
        for good in ["methods-check", "检查方法", "a_1"] { assert_eq!(problem(good), None, "{good}") }
        for bad in ["", "a b", "a/b", "{}", "Style", "new", "cite", "润色", "style-check", &"a".repeat(33)] { assert!(problem(bad).is_some(), "{bad}") }
    }

    #[test]
    fn the_answer_follows_the_language_of_the_question() {
        let english = |input: &str, names: &[&str], ui: bool| reply_language(input, names, ui) == Some(REPLY_ENGLISH);
        // English words ask for an English answer, whatever the interface; names of libraries and quoted words do not count.
        assert!(english("How do the two libraries differ on auxin transport?", &[], false));
        assert!(english("Compare 拟南芥根发育 and 水稻抗病 on WOX5", &["拟南芥根发育", "水稻抗病"], false));
        assert!(english("Explain the role of 生长素 in root development", &[], false));
        assert!(english("What does “生长素极性运输” mean in P3 p.5?", &[], false));
        // Chinese words need no note: the instructions already say to answer in the question's language.
        for chinese in ["比较 WOX5 和 PLT 的作用", "用 single-cell RNA-seq 做的研究有哪些？", "请用英文回答 what is auxin"] { assert_eq!(reply_language(chinese, &[], true), None, "{chinese}") }
        // Another language in Latin letters is its own; nothing to tell by is the interface's language.
        assert_eq!(reply_language("Quels sont les gènes étudiés dans ces articles ?", &[], true), Some(REPLY_OWN));
        assert_eq!(reply_language("Какие гены изучались?", &[], true), Some(REPLY_OWN));
        assert_eq!(reply_language("P3?", &[], true), Some(REPLY_ENGLISH));
        assert_eq!(reply_language("P3?", &[], false), None);
        assert_eq!(reply_language("水稻抗病", &["水稻抗病"], false), None);

        // A skill called by name: the task after the name is the person's words, its Chinese wrapping is not.
        let skill = Skill { name: "outline".into(), description: "Outline a review".into(), body: "Write a three-level outline of the topic.".into(), dir: Default::default() };
        let typed = "/outline root hair development in Arabidopsis";
        let Ok(Input::Ask(prompt)) = read_input(typed, &[], std::slice::from_ref(&skill)) else { panic!() };
        assert!(prompt.contains("要做的事：root hair development"));
        assert_eq!(reply_language(typed, &[], false), Some(REPLY_ENGLISH));
        assert_eq!(reply_language("/outline 根毛发育", &[], true), None);
        assert_eq!(reply_language("/outline", &[], true), Some(REPLY_ENGLISH));
        assert_eq!(reply_language("/outline", &[], false), None);
        // A paper named with @ is its key, not the person's words: the words around it tell.
        assert_eq!(reply_language("[@Zhang2024] [@Li2019b] 讲了什么", &[], true), None);
        assert_eq!(reply_language("/compare [@Zhang2024] [@Li2019b]", &[], false), None);
        assert_eq!(reply_language("what does [@Zhang2024] find", &[], false), Some(REPLY_ENGLISH));
        assert!(REPLY_ENGLISH.starts_with("(Reply in English"));
    }

    #[test]
    fn skills_are_called_by_name() {
        let skill = |name: &str, description: &str, body: &str| Skill { name: name.into(), description: description.into(), body: body.into(), dir: Default::default() };
        let own = [Command { name: "tidy".into(), about: "mine".into(), template: "整理一下。".into() }];
        let skills = [skill("Journal-Club", "准备组会上讲一篇文献", "1. 读全文。\n2. 列三个问题。"), skill("tidy", "hidden by a command", "x"), skill("search", "hidden by a built-in", "x"), skill("two words", "cannot be typed", "x"), skill("bare", "", "  ")];
        // The instructions go with the request, so the model need not read them first; what follows the name is what to do.
        let Ok(Input::Ask(prompt)) = read_input("/journal-club P3 这篇", &own, &skills) else { panic!() };
        assert!(prompt.contains("技能「Journal-Club」") && prompt.contains("1. 读全文。\n2. 列三个问题。") && prompt.ends_with("要做的事：P3 这篇"));
        let Ok(Input::Ask(alone)) = read_input("/Journal-Club", &own, &skills) else { panic!() };
        assert!(alone.contains("2. 列三个问题。") && !alone.contains("要做的事："));
        // A command of the same name comes first; a skill without instructions says so.
        assert_eq!(read_input("/tidy", &own, &skills).unwrap(), Input::Ask("整理一下。".into()));
        assert!(matches!(read_input("/search x", &own, &skills), Ok(Input::Ask(prompt)) if prompt.starts_with("在文献库里检索：x")));
        assert!(read_input("/bare", &own, &skills).unwrap_err().contains("没有写说明"));
        let unknown = read_input("/dance", &own, &skills).unwrap_err();
        assert!(unknown.contains("/tidy（mine）、/Journal-Club、/bare") && !unknown.contains("two words"));

        let offers = |input: &str| slash_matches(input, &own, &skills).into_iter().map(|offer| (offer.name, offer.skill)).collect::<Vec<_>>();
        assert_eq!(offers("/")[SLASH.len()..], [("tidy".to_string(), false), ("Journal-Club".to_string(), true), ("bare".to_string(), true)]);
        assert_eq!(offers("/j"), [("Journal-Club".to_string(), true)]);
        assert_eq!(offers("/组会"), [("Journal-Club".to_string(), true)]);
        assert!(slash_matches("/j", &own, &skills).iter().all(|offer| offer.custom && !offer.runs));
    }

    #[test]
    fn slash_popup() {
        let names = |input: &str| slash_matches(input, &[], &[]).into_iter().map(|command| command.name).collect::<Vec<_>>();
        assert_eq!(names("/"), ["search", "cite", "review", "compare", "write", "slides", "verify", "citecheck", "compact", "new"]);
        // A command that can stand alone works on what it says it does.
        assert!(matches!(read_input("/verify", &[], &[]), Ok(Input::Ask(prompt)) if prompt.contains("逐条核对下面这段内容的依据：上一个回答")));
        assert!(read_input("/cite", &[], &[]).is_err());
        assert_eq!(names("/c"), ["cite", "compare", "citecheck", "compact"]);
        assert_eq!(names("/RE"), ["review"]);
        // Found by what it does, after those found by name.
        assert_eq!(names("/配"), ["cite"]);
        assert_eq!(names("/引"), ["cite", "review", "citecheck"]);
        assert_eq!(names("/综述"), ["review"]);
        // Not a command being typed: no slash, something after the name, or no such command.
        assert!(names("search").is_empty() && names("/search ").is_empty() && names("/search x").is_empty() && names("/zz").is_empty() && names(" /s").is_empty());
    }

    #[test]
    fn pictures_in_a_question() {
        assert_eq!((base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo"), base64(b"foob")), (String::new(), "Zg==".into(), "Zm8=".into(), "Zm9v".into(), "Zm9vYg==".into()));
        let image = ImageData { media_type: "image/png".into(), data: "AAAA".into() };
        assert_eq!(user_message_with(Protocol::Anthropic, "这是什么？", &[]), user_message("这是什么？"));
        assert_eq!(
            user_message_with(Protocol::Anthropic, "这是什么？", std::slice::from_ref(&image)),
            json!({"role": "user", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}, {"type": "text", "text": "这是什么？"}]})
        );
        assert_eq!(
            user_message_with(Protocol::OpenAI, "这是什么？", std::slice::from_ref(&image)),
            json!({"role": "user", "content": [{"type": "text", "text": "这是什么？"}, {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}]})
        );
        // A picture alone: no empty text block, which Claude would refuse.
        assert_eq!(user_message_with(Protocol::Responses, " ", &[image]), json!({"role": "user", "content": [{"type": "input_image", "image_url": "data:image/png;base64,AAAA"}]}));

        // Detection of image blocks across protocols, and refusals from text-only models.
        let img = ImageData { media_type: "image/png".into(), data: "AAAA".into() };
        assert!(!wire_has_images(&[user_message("hello"), assistant_message("hi")]));
        for protocol in [Protocol::Anthropic, Protocol::OpenAI, Protocol::Responses] {
            assert!(wire_has_images(&[user_message_with(protocol, "look", std::slice::from_ref(&img))]));
        }
        for refused in [
            "请求被拒绝（HTTP 400）：Failed to deserialize the JSON body into the target type: messages[1]: data did not match any variant of untagged enum ChatCompletionRequestContent",
            "请求被拒绝（HTTP 400）：Invalid content type. image_url is only supported by certain models.",
            "请求被拒绝（HTTP 400）：This model does not support image inputs.",
            "请求被拒绝（HTTP 400）：messages.0.content.0: Input tag 'image' found using 'type' does not match any of the expected tags: 'text'",
            "请求被拒绝（HTTP 400）：当前模型不支持图片输入",
        ] {
            assert!(image_unsupported(refused), "{refused}");
        }
        for other in [
            "API Key 无效或没有权限（HTTP 401）：invalid x-api-key",
            "账户余额不足（HTTP 402）：Insufficient Balance",
            "请求被拒绝（HTTP 400）：image exceeds 5 MB maximum",
            "请求被拒绝（HTTP 400）：maximum context length is 128000 tokens",
        ] {
            assert!(!image_unsupported(other), "{other}");
        }
    }

    #[test]
    fn a_note_with_the_results() {
        let results = [("toolu_1".to_string(), "{}".to_string(), false)];
        let claude = with_note(Protocol::Anthropic, tool_results(Protocol::Anthropic, &results), "快到头了");
        assert_eq!(claude, [json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "{}", "is_error": false}, {"type": "text", "text": "快到头了"}]})]);
        let openai = with_note(Protocol::OpenAI, tool_results(Protocol::OpenAI, &results), "快到头了");
        assert_eq!(openai[1], json!({"role": "user", "content": "快到头了"}));
        // A Responses tool result has no content, and gets none.
        let responses = with_note(Protocol::Responses, tool_results(Protocol::Responses, &results), "快到头了");
        assert_eq!((responses.len(), &responses[0]), (2, &json!({"type": "function_call_output", "call_id": "toolu_1", "output": "{}"})));
    }

    #[test]
    fn labels_survive_a_reopened_conversation() {
        let (a, b, c) = (paper("a", "Alpha", ""), paper("b", "Beta", ""), paper("c", "Gamma", ""));
        // The earlier conversation knew b as P1 and a paper since removed from the list as P4.
        let known = [Source { label: "P1".into(), paper_id: "b".into(), title: "Beta".into(), ..Default::default() }, Source { label: "P4".into(), paper_id: "gone".into(), title: "Gone".into(), ..Default::default() }];
        let ctx = build_context("L", "", &[&a, &b, &c], &[], &BTreeMap::new(), &[], &Scope::Library, "q", &known);
        let label = |id: &str| ctx.sources.iter().find(|s| s.paper_id == id).map(|s| s.label.as_str());
        assert_eq!((label("a"), label("b"), label("c"), label("gone")), (Some("P5"), Some("P1"), Some("P6"), Some("P4")));
        assert!(ctx.documents.contains("[P1] Beta") && ctx.documents.contains("[P5] Alpha"));
        // A question about one paper keeps the others' labels as well.
        let one = build_context("L", "", &[&a, &b, &c], &[], &BTreeMap::new(), &[], &Scope::Paper("a".into()), "q", &known);
        assert_eq!(one.sources.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["P5", "P1", "P4"]);
    }

    #[test]
    fn the_service_counts_the_request() {
        let read = |protocol, lines: &[&str]| {
            let mut reader = TurnReader::new(protocol);
            for line in lines {
                reader.line(line).unwrap();
            }
            reader.used()
        };
        use crate::usage::Usage;
        // Claude says the request first, what it read from its cache apart, and the answer with its end.
        assert_eq!(
            read(Protocol::Anthropic, &[r#"data: {"type":"message_start","message":{"usage":{"input_tokens":12,"cache_creation_input_tokens":300,"cache_read_input_tokens":4000,"output_tokens":1}}}"#, r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":88}}"#]),
            Some(Usage { input: 4312, cached: Some(4000), output: 88, reasoning: 0 })
        );
        // Chat completions with the last chunk, where a service counts at all.
        assert_eq!(read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{"content":"好"}}]}"#]), None);
        assert_eq!(read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{"content":"好"}}],"usage":null}"#, r#"data: {"choices":[],"usage":{"prompt_tokens":812,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":700}}}"#]), Some(Usage { input: 812, cached: Some(700), output: 5, reasoning: 0 }));
        assert_eq!(read(Protocol::OpenAI, &[r#"data: {"choices":[{"delta":{},"finish_reason":"stop","usage":{"prompt_tokens":77}}]}"#]), Some(Usage { input: 77, ..Default::default() }));
        // DeepSeek: beside the choice that ends the answer, with its own names for the cache.
        assert_eq!(
            read(Protocol::OpenAI, &[r#"data: {"choices":[{"index":0,"delta":{"content":""},"finish_reason":"stop"}],"usage":{"prompt_tokens":7000,"completion_tokens":110,"total_tokens":7110,"prompt_tokens_details":{"cached_tokens":6400},"prompt_cache_hit_tokens":6400,"prompt_cache_miss_tokens":600,"completion_tokens_details":{"reasoning_tokens":40}}}"#]),
            Some(Usage { input: 7000, cached: Some(6400), output: 110, reasoning: 40 })
        );
        assert_eq!(read(Protocol::Responses, &[r#"data: {"type":"response.completed","response":{"usage":{"input_tokens":640,"input_tokens_details":{"cached_tokens":512},"output_tokens":9,"output_tokens_details":{"reasoning_tokens":3}}}}"#]), Some(Usage { input: 640, cached: Some(512), output: 9, reasoning: 3 }));
    }

    #[test]
    fn a_conversation_taken_up_again_keeps_its_labels() {
        // A conversation of the home page read 70 papers in two libraries; its answer names two of them without
        // brackets, as models do, and cites one of its own library.
        let mut sources = vec![Source { label: "P1".into(), paper_id: "own".into(), title: "Own".into(), ..Default::default() }, Source { label: "P2".into(), paper_id: "other".into(), title: "Other".into(), ..Default::default() }];
        let mut shelf: Vec<(String, String)> = (0..44).map(|n| (format!("cells-{n}"), format!("Cells {n}"))).collect();
        shelf.push(("ligule".into(), "Maize ligule atlas".into()));
        add_sources_of(&mut sources, "L-cells", "植物单细胞转录组", &shelf);
        add_sources_of(&mut sources, "L-hair", "根毛发育", &(0..25).map(|n| (format!("hair-{n}"), format!("Hair {n}"))).collect::<Vec<_>>());
        let ligule = sources.iter().find(|s| s.paper_id == "ligule").unwrap().label.clone();
        assert_eq!(ligule, "P47");
        let items = vec![
            Said::User { text: "两个库里关于根毛的研究".into(), images: vec![], files: vec![], prompt: String::new() },
            Said::Tool { call: "读取文献：P30 · 文献库「植物单细胞转录组」".into(), result: "完成".into(), failed: false, images: vec![] },
            Said::Answer { text: format!("只在 {ligule}（玉米叶舌区）里命中，**P72** 讲 SOMBRERO；本库见 [P1]。MP3 和 P2X7 不是标签。") },
        ];
        let kept = Transcript::of(items, &sources, None);
        // Every paper read in another library stays; of the conversation's own, the one cited.
        assert_eq!(kept.sources.len(), 1 + 70);
        assert!(kept.sources.iter().any(|s| s.label == "P1") && !kept.sources.iter().any(|s| s.label == "P2"));
        assert_eq!(bare_labels("P70 里，**P32**、p5。MP3 P2X7 P_1 [P3]"), vec!["P70", "P32", "P5", "P3"]);
        // Read back after a restart, the follow-up's tools find the same papers under the same labels.
        let mut known = serde_json::from_str::<Transcript>(&serde_json::to_string(&kept).unwrap()).unwrap().sources;
        let ligule_source = known.iter().find(|s| s.label == ligule).unwrap();
        assert_eq!((ligule_source.paper_id.as_str(), ligule_source.library.as_str(), ligule_source.library_name.as_str()), ("ligule", "L-cells", "植物单细胞转录组"));
        add_sources_of(&mut known, "L-cells", "植物单细胞转录组", &[("ligule".into(), "Maize ligule atlas".into()), ("new".into(), "New".into())]);
        let mut result = json!([{"id": "ligule"}, {"id": "new"}]);
        add_labels_of(&mut result, &known, "L-cells");
        assert_eq!((result[0]["label"].as_str(), result[1]["label"].as_str()), (Some(ligule.as_str()), Some("P73")));
        // Taken up again, the context holds each of them once, beside the conversation's own papers.
        let own = Paper { id: "own".into(), title: "Own".into(), ..Default::default() };
        let ctx = build_context("对话", "", &[&own], &[], &BTreeMap::new(), &[], &Scope::Library, "接着问", &known);
        assert_eq!(ctx.sources.len(), known.len());
        assert_eq!(ctx.sources.iter().find(|s| s.paper_id == "own").map(|s| s.label.as_str()), Some("P1"));
        let doubled = Transcript::of(vec![], &[known.clone(), known.clone()].concat(), None);
        assert_eq!(doubled.sources.len(), known.len() - 1);
        let mut args = json!({"paperId": "P72"});
        resolve_labels(&mut args, &known);
        assert_eq!((args["paperId"].as_str(), args["library"].as_str()), (Some("hair-24"), Some("L-hair")));
    }

    #[test]
    fn transcripts() {
        let transcript = Transcript {
            items: vec![
                Said::User { text: "这张图\n说明了什么？".into(), images: vec!["I-1".into()], files: vec![], prompt: String::new() },
                Said::Tool { call: "检索全文：WOX5".into(), result: "3 条结果".into(), failed: false, images: vec![] },
                Said::Answer { text: "见 [P1]。".into() },
            ],
            sources: vec![Source { label: "P1".into(), paper_id: "a".into(), title: "Alpha".into(), ..Default::default() }],
            compacted: None,
        };
        let text = serde_json::to_string(&transcript).unwrap();
        assert!(text.contains(r#""kind":"user""#) && text.contains(r#""paperId":"a""#) && !text.contains("compacted"));
        assert_eq!(serde_json::from_str::<Transcript>(&text).unwrap(), transcript);
        // A compacted conversation keeps its summary and where it stands.
        let compacted = Transcript { compacted: Some(crate::compact::Compaction { at: 3, summary: "1. 用户问了一张图。".into(), before: 9000, after: 400, dropped: 0 }), ..transcript.clone() };
        assert_eq!(serde_json::from_str::<Transcript>(&serde_json::to_string(&compacted).unwrap()).unwrap(), compacted);
        assert_eq!((transcript.title(), transcript.questions()), ("这张图 说明了什么？".to_string(), 1));
        // Kept by an older build, or damaged: what is missing is empty, not an error.
        assert_eq!(serde_json::from_str::<Transcript>("{}").unwrap(), Transcript::default());
        let pictures = Transcript { items: vec![Said::User { text: String::new(), images: vec!["I-1".into()], files: vec![], prompt: String::new() }], sources: vec![], compacted: None };
        assert_eq!((pictures.title(), Transcript::default().title()), ("（图片）".to_string(), "未命名对话".to_string()));
    }
}
