//! settings.json: where the libraries live, the model services, and the
//! choices made on the settings pages.

use crate::ai::{Command, Profile};
use crate::connector::Connector;
use crate::provider::{self, Model, Provider};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The desktop interface language. Unknown values fall back to Chinese,
/// as do settings files written before language switching was available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    En,
    #[default]
    #[serde(rename = "zh", other)]
    Zh,
}

/// Reading presets are independent of interface size and never change exported text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Spacing {
    Compact,
    Relaxed,
    #[default]
    #[serde(other)]
    Standard,
}

impl Spacing {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Relaxed];
    pub fn label(self) -> &'static str { match self { Self::Compact => "紧凑", Self::Standard => "标准", Self::Relaxed => "宽松" } }
    pub fn line_factor(self) -> f32 { match self { Self::Compact => 0.9, Self::Standard => 1., Self::Relaxed => 1.25 } }
    pub fn paragraph_factor(self) -> f32 { match self { Self::Compact => 0.5, Self::Standard => 1., Self::Relaxed => 1.5 } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextWidth {
    Narrow,
    Wide,
    /// As wide as the place it is in: the lines fill the window, whatever its width.
    Fill,
    #[default]
    #[serde(other)]
    Standard,
}

impl TextWidth {
    pub const ALL: [Self; 4] = [Self::Narrow, Self::Standard, Self::Wide, Self::Fill];
    pub fn label(self) -> &'static str { match self { Self::Narrow => "窄", Self::Standard => "标准", Self::Wide => "宽", Self::Fill => "铺满" } }
    /// The most a line of long text is wide. `Fill` has no measure of its own: the place it is in decides.
    pub fn pixels(self) -> f32 { match self { Self::Narrow => 560., Self::Standard => 720., Self::Wide => 960., Self::Fill => 100_000. } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReadingAppearance {
    pub line_spacing: Spacing,
    pub paragraph_spacing: Spacing,
    pub width: TextWidth,
}

/// The most models a comparison of versions asks at once: past a few, the versions are a page to read, not a choice.
pub const COMPARE_MOST: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// The folder holding every library; empty means the default.
    pub data_dir: String,
    /// The model services this person can reach, each with its models.
    pub providers: Vec<Provider>,
    /// What settings files before providers held: one service and one model each.
    /// Read only to become `providers` (`Settings::load`), never written.
    #[serde(rename = "profiles", skip_serializing)]
    legacy_profiles: Vec<Profile>,
    /// Which model (`provider::Model::id`) each task uses.
    pub tasks: Tasks,
    /// Default thinking effort for chat conversations, a key of `ai::EFFORTS`; empty means "默认".
    pub chat_effort: String,
    /// How many papers the screening assistant reads at the same time, 1 to `MAX_SCREEN_WORKERS`.
    pub screen_workers: usize,
    /// How many texts a batch translation asks for at the same time, 1 to `MAX_SCREEN_WORKERS`.
    pub translate_workers: usize,
    /// The instructions translations are made with; empty means `ai::TRANSLATION_PROMPT`.
    pub translation_prompt: String,
    /// The voice papers are read aloud in, a key of `speech::VOICES`; empty is the service's default.
    pub speech_voice: String,
    /// How fast 朗读 and 播客 play, one of `playback::SPEEDS`; 0 (an older file) is 1×.
    pub play_speed: f32,
    /// The slash commands the person wrote: prompt templates under a name (`ai::read_input`).
    pub commands: Vec<Command>,
    /// The MCP servers whose tools the assistant may call (设置 › 自定义 › 连接器).
    pub connectors: Vec<Connector>,
    /// The skills switched off, by name; the skills themselves are folders (`skill::folder`).
    pub skills_off: Vec<String>,
    /// The plugins switched on, by folder (`plugin::folder`): a plugin runs a program, so one not named here is off.
    pub plugins_on: Vec<String>,
    /// The Python, the `Rscript`, the folder for R's packages and the mirrors plugins run with, and whether an
    /// install of packages is asked about (设置 › 自定义 › 插件 › Python 与 R).
    pub plugin_runtime: crate::plugin::Runtime,
    /// Look for a newer release after launch and twice a day.
    pub auto_update: bool,
    /// Fetch a newer release in the background once it is found, and ask to restart when it is ready.
    pub auto_download: bool,
    /// Start where the window was left: the library, its page and the paper on show (`Session`).
    pub restore_session: bool,
    /// "light" or "dark"; empty follows the system.
    pub appearance: String,
    /// Stronger text and separators in both light and dark themes.
    pub high_contrast: bool,
    /// Show the pixel researcher animation while the assistant works.
    pub work_animation: bool,
    /// While nothing is asked of it, the researcher on the box of a conversation says a line now and then: what was
    /// done and what could be done next. It needs the animation.
    pub pet_talk: bool,
    /// The best of each small game the researcher offers (`play::Kind::key`): the most papers or piles, the fewest turns.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub play_best: BTreeMap<String, u32>,
    /// A long abstract and long notes in a paper's 信息 start folded to their first lines (#413); false shows them whole.
    pub fold_long: bool,
    /// The interface language; independent of manuscript and translation languages.
    pub language: Language,
    /// "compact" or "comfortable" changes the paper rows; empty is standard.
    pub density: String,
    /// Interface font family for Latin letters, digits and symbols; empty uses the platform default.
    pub font_family: String,
    /// Font family for Chinese characters, a fallback of `font_family` (only what that font cannot
    /// draw is drawn in it); empty leaves Chinese to the platform's fallback.
    pub cjk_font_family: String,
    /// Base interface size in logical pixels; other text sizes follow its ratio.
    pub font_size: f32,
    pub reading_appearance: ReadingAppearance,
    /// The proxy every request goes through, as a URL (`http://127.0.0.1:7890`,
    /// `socks5://…`); empty leaves it to the environment (`HTTPS_PROXY` and the like).
    pub proxy: String,
    /// The proxy above is kept and not used (设置 › 网络's switch): requests go as if none were set.
    pub proxy_off: bool,
    /// The address the literature databases may write to (设置 › 网络 › 文献数据库): sent to NCBI, Crossref and
    /// Europe PMC with every request (`Settings::contact`), and to nobody else. Empty asks without one.
    pub contact_email: String,
    /// The API key of the person's NCBI account, for PubMed; empty reads `NCBI_API_KEY`.
    pub ncbi_api_key: String,
    /// The line that offers the two fields above where a search starts was closed: it does not come back.
    pub contact_hint_dismissed: bool,
    /// Which engine the tool `web_search` asks and the keys of the engines (设置 › AI › 任务 › 网页搜索).
    pub web_search: crate::websearch::WebSearchSettings,
    /// Which engine reads the pages of a file that gives no text, and the keys of the engines (设置 › AI › 任务 › 文字识别).
    pub ocr: crate::ocr::OcrSettings,
    /// Which engine turns speech into text, and the keys of the engines (设置 › AI › 任务 › 语音输入).
    pub asr: crate::asr::AsrSettings,
    /// The colours of their own a person keeps for libraries and tags, beside those that come with the app
    /// (`libraries::COLORS`): each `#RRGGBB`, the newest last, at most `libraries::PALETTE_MAX`. Not written while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<String>,
    /// Changed shortcuts by id; an empty key means the shortcut is removed.
    pub shortcuts: BTreeMap<String, String>,
    /// How wide the reader made the detail panel, in logical pixels; 0 is the width it comes with.
    pub detail_width: f32,
    /// How wide the reader made a library's sidebar; 0 is the width it comes with.
    pub sidebar_width: f32,
    /// The sidebar is put away: the list and the paper have the whole window.
    pub sidebar_hidden: bool,
    /// The branches of the sidebar's tree of tags the reader unfolded, by library id: each as `filter::branch_key`
    /// knows it. A library not here has every branch folded, as it comes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tags_open: BTreeMap<String, Vec<String>>,
    /// How tall the reader made the sidebar's tags, over the rows above them, which then scroll; 0 is what those leave.
    pub tags_height: f32,
    /// The sidebar's tags are folded to their caption.
    pub tags_folded: bool,
    /// How wide the reader made a paper's conversation beside its PDF; 0 is the width it comes with.
    pub chat_width: f32,
    /// How wide the reader made the list of papers beside a paper that is asked about; 0 is the width it comes with.
    pub ask_list_width: f32,
    /// That list is put away: the conversation and the PDF have the whole window. Apart from `sidebar_hidden`, which is the library's.
    pub ask_list_hidden: bool,
    /// The widths the reader gave the columns of the paper table, by column (`journal`, `year`, `field:<id>`, …); one not here has the width it comes with.
    pub column_widths: BTreeMap<String, f32>,
    /// The columns of the paper table the reader put away (a custom field's column is its own `in_table`).
    pub columns_hidden: Vec<String>,
    /// Which partition the paper table's 分区 column shows: `xr` 新锐, `jcr` JCR's quartile; empty is 中科院 (`journals::ZONES`).
    pub journal_zone: String,
    /// A paper's PDF at the left of its conversation and the conversation at the right; false is the order it comes with.
    pub pdf_first: bool,
    /// The PDF's tools (分屏, 截图, 方框, 便签, 用系统应用打开) float in a column at the page's right edge instead of standing in its toolbar.
    pub pdf_tools_floating: bool,
    /// Where the reader dragged that column: its distance from the PDF's right edge and from its top (`floating::tools_at`); None is under 标注.
    pub pdf_tools_at: Option<(f32, f32)>,
    /// What reading mode shows at the left: `pages` (small pages) or `headings`; empty is headings where the file has any.
    pub reading_nav: String,
    /// 分屏 自由 (#245): the band between the halves is dragged, and the same file split is two viewers, each zoomed
    /// on its own; false (固定) is two halves of one size that zoom together.
    pub pdf_split_free: bool,
    /// 译文 replaces the paragraphs on the pages themselves (原地替换) instead of standing beside them as a second copy of the pages (对照).
    pub facing_in_place: bool,
    /// 版面: the person's own, in the order they were kept.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<crate::layouts::Layout>,
    /// The paper's conversation over its PDF instead of beside it, and where its window was left.
    pub floating: crate::floating::Floating,
    /// Closing the window keeps the app running in the background (macOS: the Dock, Windows: the tray) instead of quitting.
    pub keep_running: bool,
    /// The window serves its libraries over MCP on this computer from its start on (设置 › 通用 › MCP 服务, `mcp::answer`).
    pub mcp_autostart: bool,
    /// The port it does so on, and the token that lets a program in: made the first time it is started.
    pub mcp_port: u16,
    pub mcp_token: String,
    /// 写作 is in its other mode: the assistant writes, the person talks with it beside the manuscript (`compose`).
    pub agent_writing: bool,
    /// How wide the reader made the manuscript beside that conversation; 0 is the width it comes with.
    pub agent_manuscript_width: f32,
    /// How wide the reader made the conversation beside a canvas of 探索; 0 is the width it comes with.
    pub explore_chat_width: f32,
    /// The conversation beside a canvas of 探索 is folded away, so the canvas has its width (a habit, kept).
    pub explore_chat_folded: bool,
    /// The keys that walk the tables to choose from were used once: they are not said under the list any more.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub table_keys_known: bool,
    /// How wide the reader made the column of what is pointed at on that canvas; 0 is the width it comes with.
    pub explore_detail_width: f32,
    /// Whose comments and tracked changes a manuscript exported to Word carries; empty is the name this computer knows the person by.
    pub author: String,
    /// This person as a member of the libraries they write in (`changes::Me`): an id made once and kept, the same
    /// on every machine they copy it to, and the colour (a key of `libraries::COLORS`) their part of a manuscript is
    /// marked in; empty until the first start makes them (`Settings::ensure_member`).
    pub member: String,
    pub member_color: String,
    /// This installation's own id: the change records it writes are numbered per device. Never written into
    /// `settings.json`, so that the settings copied to another computer make the same member there, not the same
    /// device: kept beside them and read at the start (`this_device`). One a file of an earlier build holds is read,
    /// to be carried over there.
    #[serde(skip_serializing)]
    pub device: String,
    /// The group servers (`wisp serve`) libraries here keep in step with, each with this person's token: a secret,
    /// kept here like the API keys and nowhere else (not in the library, a record or an exported file).
    pub servers: Vec<ServerToken>,
    /// How a manuscript that chose no style of its own cites (`Manuscript::cite_style`), by the style's key
    /// (`csl::style`): `numeric`, `csl:nature`, …; empty is author-year.
    pub cite_style: String,
    /// 写作 shows no card under the citation the pointer is on; ⌘/Ctrl and a click still open the paper.
    pub citation_cards_hidden: bool,
    /// 写作: the language a new manuscript starts in, a code of `manuscript::LANGUAGES`; empty uses `manuscript::DEFAULT_LANGUAGE`.
    pub write_language: String,
    /// 写作模板 of the person's own, in the order they were made (`template::Template`).
    pub write_templates: Vec<crate::template::Template>,
    /// The template a new manuscript starts from, the one 新建稿件 offers first: a key of `template::BUILT_IN` or the
    /// id of one of `write_templates`; empty is IMRaD (`template::chosen`).
    pub write_template: String,
    /// 新建稿件 makes a manuscript from `write_template` at once instead of asking which template (「以后都用它，不再询问」).
    pub write_template_remembered: bool,
    /// 译文对照: the language a manuscript is read beside, a code of `manuscript::LANGUAGES`; empty leaves it to
    /// `bilingual::language` (the interface's, or the other of Chinese and English).
    pub write_facing_language: String,
    /// 译文对照 and 翻译: each translation under its paragraph, the page one reading width (逐段交替), instead of
    /// beside it in a half of its own (左右对照). A column too narrow for two halves has it under its paragraph either way.
    pub write_facing_interleaved: bool,
    /// 译成… and 换个说法 asked of several models at once, by their ids (`Model::id`), in the order chosen: with two or
    /// more that can be asked, each gives one version and the card compares them (`compare_profiles`); with fewer,
    /// the one model gives three versions of a stated difference. Nothing else is asked of them.
    pub compare_models: Vec<String>,
    /// The libraries of the home page in the order the person dragged them to, by id (`libraries::shelf`); one not
    /// here comes after them in the order it was made.
    pub library_order: Vec<String>,
    /// The library a PDF read from outside was last taken into (收进文献库): offered first for the next.
    pub shelved_to: String,
    /// On how many local calendar days the window has been opened (`note_use`), until the invitation to star the project is answered.
    pub days_used: u32,
    /// The last of those days, `2026-11-22` (`time::today`).
    pub last_used_day: String,
    /// The invitation to star the project on GitHub was answered, either way: it is not made again.
    pub star_answered: bool,
    /// The home page lists the libraries as rows, one to a line, instead of as cards.
    pub home_list: bool,
    /// 导出时压缩图片, on PDF 模式's page: kept from one export to the next.
    pub pdf_pack: bool,
    /// 新手引导: the step it has got to, from 1; 0 before it ever began (`tour::reached`).
    pub tour_step: usize,
    /// It was finished or closed: it begins again only when asked for in 设置 › 新手引导 (`tour::due`).
    pub tour_done: bool,
    /// The version in which the note in the window's corner that 新手引导 is in 设置 was put away, or the guide
    /// was found or walked: the note comes again with the next version installed (`guide_hint_due`).
    pub guide_hint_seen: String,
    /// 不再提示 on that note: it does not come again, whatever version is installed.
    pub guide_hint_off: bool,
    /// The file or folder last chosen in the system's panel, by what it was chosen for (`zotero`, `export`, …: the
    /// window's `Pick::key`), as a whole path: a panel of that kind opens in the folder it lies in (`place_folder`),
    /// and 从 Zotero 导入 offers the database again (`place`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        let providers = provider::DEFAULT_PRESETS.iter().filter_map(|key| provider::preset(key)).map(Provider::from_preset).collect();
        let mut settings = Settings { data_dir: String::new(), providers, legacy_profiles: vec![], tasks: Tasks::default(), chat_effort: String::new(), screen_workers: 3, translate_workers: 4, translation_prompt: String::new(), speech_voice: String::new(), play_speed: 1., commands: vec![], connectors: vec![], skills_off: vec![], plugins_on: vec![], auto_update: true, auto_download: true, restore_session: true, appearance: String::new(), high_contrast: false, work_animation: true, pet_talk: true, play_best: BTreeMap::new(), plugin_runtime: Default::default(), fold_long: true, language: Language::default(), density: String::new(), font_family: String::new(), cjk_font_family: String::new(), font_size: DEFAULT_FONT_SIZE, reading_appearance: ReadingAppearance::default(), proxy: String::new(), proxy_off: false, contact_email: String::new(), ncbi_api_key: String::new(), contact_hint_dismissed: false, web_search: Default::default(), ocr: Default::default(), asr: Default::default(), palette: vec![], shortcuts: BTreeMap::new(), detail_width: 0., sidebar_width: 0., sidebar_hidden: false, tags_open: BTreeMap::new(), tags_height: 0., tags_folded: false, chat_width: 0., ask_list_width: 0., ask_list_hidden: false, pdf_first: false, pdf_tools_floating: false, pdf_tools_at: None, reading_nav: String::new(), pdf_split_free: false, facing_in_place: false, layouts: vec![], column_widths: BTreeMap::new(), columns_hidden: vec![], journal_zone: String::new(), floating: Default::default(), keep_running: true, mcp_autostart: false, mcp_port: crate::mcp::PORT, mcp_token: String::new(), agent_writing: false, agent_manuscript_width: 0., explore_chat_width: 0., explore_chat_folded: false, table_keys_known: false, explore_detail_width: 0., author: String::new(), member: String::new(), member_color: String::new(), device: String::new(), servers: vec![], cite_style: String::new(), citation_cards_hidden: false, write_language: String::new(), write_templates: vec![], write_template: String::new(), write_template_remembered: false, write_facing_language: String::new(), write_facing_interleaved: false, compare_models: vec![], library_order: vec![], shelved_to: String::new(), days_used: 0, last_used_day: String::new(), star_answered: false, home_list: false, pdf_pack: false, tour_step: 0, tour_done: false, guide_hint_seen: String::new(), guide_hint_off: false, places: BTreeMap::new() };
        settings.tidy();
        settings
    }
}

impl Settings {
    /// The language a new manuscript starts in: `write_language` when chosen, else `manuscript::DEFAULT_LANGUAGE`.
    pub fn default_write_language(&self) -> &'static str {
        crate::manuscript::LANGUAGES.iter().map(|(code, _)| *code).find(|code| *code == self.write_language).unwrap_or(crate::manuscript::DEFAULT_LANGUAGE)
    }

    /// The template a new manuscript starts from (`write_template`).
    pub fn default_template(&self) -> crate::template::Chosen<'_> {
        crate::template::chosen(&self.write_template, &self.write_templates)
    }
}

pub const MAX_SCREEN_WORKERS: usize = 8;
pub const DEFAULT_FONT_SIZE: f32 = 13.;
pub const MIN_FONT_SIZE: f32 = 11.;
pub const MAX_FONT_SIZE: f32 = 20.;

/// Keep a hand-edited settings file from making the interface unusable.
pub fn font_size(value: f32) -> f32 {
    if value.is_finite() { value.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) } else { DEFAULT_FONT_SIZE }
}

/// What a model is used for. Each task can have a model of its own, so a
/// cheap one that does not think can translate while a stronger one answers
/// questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Questions to the library or a paper, and the guide's search queries.
    Chat,
    /// The assistant that reads the papers waiting for a decision, several at a time.
    Screen,
    Translate,
    /// 写作's groundwork: sorting a full text into the parts of a paper, reading the pages of a scan.
    Structure,
    /// 生图: pictures made from a description (`imagegen`). Done only by a model that draws, which does nothing else.
    Image,
}

impl Task {
    pub const ALL: [Task; 5] = [Task::Chat, Task::Screen, Task::Translate, Task::Structure, Task::Image];
    /// The tasks a model that answers in words does.
    pub const WORDS: [Task; 4] = [Task::Chat, Task::Screen, Task::Translate, Task::Structure];

    /// Whether the task is done by a model that draws.
    pub fn draws(self) -> bool {
        self == Task::Image
    }

    /// Whether a model can do the task: drawing takes a model that draws, every other task one that
    /// answers in words, and screening, which wants one of a few verdicts, one that judges as well.
    pub fn takes(self, model: &Model) -> bool {
        match self {
            Task::Image => model.draws(),
            Task::Screen => model.speaks() || model.judges(),
            _ => model.speaks(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Task::Chat => "助手",
            Task::Screen => "批量筛选",
            Task::Translate => "翻译",
            Task::Structure => "整理全文",
            Task::Image => "生图",
        }
    }
}

/// The model id each task is bound to. An empty one follows the model
/// for questions, and that one the first profile, so a single model works
/// everywhere until the person decides otherwise.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tasks {
    pub chat: String,
    pub screen: String,
    pub translate: String,
    pub structure: String,
    /// The model that draws; empty is the first one that can.
    pub image: String,
}

impl Tasks {
    pub fn get(&self, task: Task) -> &str {
        match task {
            Task::Chat => &self.chat,
            Task::Screen => &self.screen,
            Task::Translate => &self.translate,
            Task::Structure => &self.structure,
            Task::Image => &self.image,
        }
    }

    pub fn set(&mut self, task: Task, id: &str) {
        *match task {
            Task::Chat => &mut self.chat,
            Task::Screen => &mut self.screen,
            Task::Translate => &mut self.translate,
            Task::Structure => &mut self.structure,
            Task::Image => &mut self.image,
        } = id.to_string();
    }
}

/// The environment variable `WISP_STUDY_<name>`, or, while that one is unset,
/// `WISP_PAPER_<name>`: the name it had before the app was renamed (Wisp Paper).
pub fn env(name: &str) -> Option<String> {
    std::env::var(format!("WISP_STUDY_{name}")).or_else(|_| std::env::var(format!("WISP_PAPER_{name}"))).ok()
}

/// `WISP_STUDY_HOME` keeps the data and the settings of tests and
/// side-by-side builds in one folder of their own.
fn home_override() -> Option<PathBuf> {
    env("HOME").filter(|home| !home.trim().is_empty()).map(PathBuf::from)
}

/// The app's folder in the documents and in the configuration folder.
const FOLDER: &str = "WispStudy";
/// What builds from before the rename (Wisp Paper) called it.
const FORMER_FOLDER: &str = "WispPaper";

/// The app's folder in `base`. A build from before the rename left its own
/// there: while it is the only one, it stays in use where it is, nothing moved.
fn app_folder(base: &Path) -> PathBuf {
    let (folder, former) = (base.join(FOLDER), base.join(FORMER_FOLDER));
    if !folder.exists() && former.is_dir() { former } else { folder }
}

/// Where the libraries live unless the settings name another folder.
pub fn default_root() -> PathBuf {
    home_override().unwrap_or_else(|| app_folder(&dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."))))
}

/// Where what can be fetched again is kept (the screenshots of the tutorials): the system's cache folder, or
/// `cache/` under `WISP_STUDY_HOME`, so a run kept apart leaves nothing behind elsewhere.
pub fn cache_folder() -> PathBuf {
    match home_override() {
        Some(home) => home.join("cache"),
        None => dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join(FOLDER),
    }
}

pub fn settings_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("settings.json"),
        None => app_folder(&dirs::config_dir().unwrap_or_else(|| PathBuf::from("."))).join("settings.json"),
    }
}

/// Where the window was when it was last seen, kept beside the settings as
/// `session.json` and written whenever it changes, so that the next start
/// (after quitting, an update or a crash) can be the same place. Empty words
/// are "none": no library is the home page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The open library's id.
    pub library: String,
    /// Its page, by the app's word for it (`Page::key`).
    pub page: String,
    /// The paper on show, and which tab of it.
    pub paper: String,
    pub tab: String,
    /// The paper takes most of the window, or all of it (reading mode).
    pub wide: bool,
    pub reading: bool,
    /// The conversation on show, once it is kept (`Library::talk_on_show`): for an agent outside the window that is to
    /// go on from it (`tools::list_libraries`). The next start does not go back to it.
    pub conversation: String,
}

pub fn session_file() -> PathBuf {
    settings_file().with_file_name("session.json")
}

/// The file beside `settings.json` that holds this installation's device id (`this_device`).
pub fn device_file() -> PathBuf {
    settings_file().with_file_name("this-device.json")
}

/// This installation's device id (`Settings::device`), kept in `path` (`device_file`) and never in the settings:
/// copying them to another computer, to be the same member there, does not make the two computers one device.
/// `carried` is the id settings written before it moved out held (`settings.json`'s `device`), kept so that an
/// installation goes on under the id its records are under; else one is made. The file is made only where there
/// is none, whole or not at all, so that two processes starting at once (the window and `wisp mcp`) end with the
/// same. When it cannot be written: `carried`, or one worked out from where the file would be, the same every start.
pub fn this_device(path: &Path, carried: &str) -> String {
    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Kept {
        device: String,
    }
    let read = |path: &Path| std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok()).map(|kept| kept.device.trim().to_string()).filter(|device| !device.is_empty());
    if let Some(device) = read(path) { return device }
    let carried = carried.trim();
    let device = if carried.is_empty() { crate::model::new_id("D") } else { carried.to_string() };
    // Where nothing can be kept: the same every start.
    let stable = || -> String {
        if !carried.is_empty() { return carried.to_string() }
        use sha2::{Digest, Sha256};
        let hash: String = Sha256::digest(path.display().to_string().as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        format!("D-{hash}")
    };
    let Ok(bytes) = serde_json::to_vec_pretty(&Kept { device: device.clone() }) else { return stable() };
    match make_new(path, &bytes) {
        Ok(()) => read(path).unwrap_or(device),
        // Another process made it first: its id, once it is whole (a moment at most). A file there that never
        // reads as one is damaged, and this one takes its place.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            for _ in 0..50 {
                if let Some(theirs) = read(path) { return theirs }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let partial = path.with_extension(format!("{}.tmp", crate::model::new_id("T")));
            let _ = std::fs::write(&partial, &bytes).and_then(|()| std::fs::rename(&partial, path));
            read(path).unwrap_or_else(stable)
        }
        Err(_) => stable(),
    }
}

/// Write `bytes` to `path` only where nothing is there yet, whole: beside it first, then linked to its name, which
/// fails (`AlreadyExists`) when another got there first. A file system without links has it made in place.
fn make_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A folder that cannot be made is no file another made first, whatever the system calls it.
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|error| std::io::Error::other(error.to_string()))? }
    let partial = path.with_extension(format!("{}.tmp", crate::model::new_id("T")));
    std::fs::write(&partial, bytes)?;
    let linked = std::fs::hard_link(&partial, path);
    let _ = std::fs::remove_file(&partial);
    match linked {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
            file.write_all(bytes)
        }
        linked => linked,
    }
}

impl Session {
    /// What was kept; nothing, or something unreadable, is the home page.
    pub fn load(path: &Path) -> Session {
        std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
        std::fs::write(path, serde_json::to_string(self)?)
    }
}

/// The schemes a proxy address may have.
pub const PROXY_SCHEMES: [&str; 6] = ["http", "https", "socks4", "socks4a", "socks5", "socks5h"];

/// A proxy address as it is kept and used: one written without its scheme (`127.0.0.1:7890`, the way proxy
/// tools show it) is an HTTP proxy. Anything else, `direct` included, is left as typed.
pub fn proxy_address(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("direct") || value.contains(":/") { return value.to_string() }
    format!("http://{value}")
}

/// What is wrong with a proxy address, if anything. Empty is fine: it means
/// "not set". `direct` (no proxy at all) is only meaningful for one model
/// service, so it is accepted only where `allow_direct` says so. An address without a scheme is read as
/// `proxy_address` reads it.
pub fn proxy_problem(value: &str, allow_direct: bool) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || (allow_direct && value.eq_ignore_ascii_case("direct")) { return None }
    let address = proxy_address(value);
    let Some((scheme, rest)) = address.split_once("://") else { return Some("代理地址不完整，例如 http://127.0.0.1:7890。".into()) };
    if !PROXY_SCHEMES.contains(&scheme.to_lowercase().as_str()) { return Some(format!("不支持 {scheme}:// 代理。可用：{}。", PROXY_SCHEMES.join("、"))) }
    // What stands after any `user:password@`, up to the port or a path.
    let host = rest.rsplit('@').next().unwrap_or("").split(['/', ':']).next().unwrap_or("");
    if host.is_empty() || value.contains(char::is_whitespace) { return Some("代理地址里缺少主机名，或者含有空格。".into()) }
    // A scheme's name alone is an address half typed (`socks5` on the way to `socks5://…`), not a host.
    if address.len() != value.len() && PROXY_SCHEMES.contains(&host.to_lowercase().as_str()) { return Some("代理地址不完整，例如 http://127.0.0.1:7890。".into()) }
    None
}

/// The variables a proxy is read from when the settings name none, in the order they are tried (`ureq`'s).
pub const PROXY_VARIABLES: [&str; 6] = ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];

/// The variable whose proxy requests take while the settings name none: the first that holds an address.
pub fn env_proxy() -> Option<&'static str> {
    env_proxy_from(&|name| std::env::var(name).ok())
}

fn env_proxy_from(env: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    PROXY_VARIABLES.into_iter().find(|name| env(name).is_some_and(|value| !value.trim().is_empty() && proxy_problem(&value, false).is_none()))
}

/// What is wrong with a contact address, if anything. Empty is fine: it means "not given". No more is asked
/// than that it could be an address (`name@host.tld`, no spaces): the databases do not check it either, they
/// write to it.
pub fn email_problem(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() { return None }
    let sound = value.split_once('@').is_some_and(|(name, host)| !name.is_empty() && !host.contains('@') && host.split('.').count() >= 2 && host.split('.').all(|part| !part.is_empty())) && !value.contains(|c: char| c.is_whitespace() || c.is_control());
    if sound { None } else { Some("邮箱地址要写完整，例如 name@university.edu。".into()) }
}

/// On how many days of use the app asks, once, to be starred on GitHub: by then the person has plainly taken to it.
pub const STAR_AFTER_DAYS: u32 = 5;

/// Counts `today` (a local date, `time::today`) as a day of use when it is a new one; true when the settings
/// changed and are to be saved. Nothing is counted once the invitation was answered.
pub fn note_use(settings: &mut Settings, today: &str) -> bool {
    if settings.star_answered || today.is_empty() || settings.last_used_day == today { return false }
    settings.days_used = settings.days_used.saturating_add(1);
    settings.last_used_day = today.to_string();
    true
}

/// The invitation to star the project is due: used on enough days, and not answered yet.
pub fn star_due(settings: &Settings) -> bool {
    !settings.star_answered && settings.days_used >= STAR_AFTER_DAYS
}

/// The note that 新手引导 is in 设置 is due in this version: neither put away in it nor turned off for good.
pub fn guide_hint_due(settings: &Settings, version: &str) -> bool {
    !settings.guide_hint_off && settings.guide_hint_seen != version
}

/// A library's group server and this person's token for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerToken {
    pub library: String,
    pub url: String,
    pub token: String,
}

impl Settings {
    /// This person's token for a library's server, and the server's address.
    pub fn server_of(&self, library: &str) -> Option<&ServerToken> {
        self.servers.iter().find(|server| server.library == library)
    }

    /// Keep (or replace) the token of a library's server.
    pub fn keep_server(&mut self, library: &str, url: &str, token: &str) {
        self.servers.retain(|server| server.library != library);
        self.servers.push(ServerToken { library: library.into(), url: url.trim().trim_end_matches('/').into(), token: token.trim().into() });
    }

    /// Give this person a member id and a colour where they have none yet; true when something was made, so the
    /// file is to be saved. A device id none was read for (`this_device`) is one for this run.
    pub fn ensure_member(&mut self) -> bool {
        let mut made = false;
        if self.member.trim().is_empty() { self.member = crate::model::new_id("U"); made = true }
        if self.device.trim().is_empty() { self.device = crate::model::new_id("D") }
        if !crate::libraries::COLORS.contains(&self.member_color.as_str()) { self.member_color = crate::changes::color_for(&self.member).to_string(); made = true }
        made
    }

    /// Who this installation writes as (`changes::set_me`).
    pub fn me(&self) -> crate::changes::Me {
        crate::changes::Me { member: self.member.clone(), name: self.author_name(), color: self.member_color.clone(), device: self.device.clone() }
    }

    /// Whose name the person's comments and tracked changes carry: the one set, else the one this computer knows them by.
    pub fn author_name(&self) -> String {
        let named = self.author.trim();
        if !named.is_empty() { return named.to_string() }
        ["USER", "USERNAME"].iter().find_map(|key| std::env::var(key).ok()).map(|name| name.trim().to_string()).filter(|name| !name.is_empty()).unwrap_or_else(|| "作者".to_string())
    }

    /// The proxy every request goes through (`wisp_net::set_proxy`): the one set, unless it is switched off or
    /// cannot be an address; empty leaves it to the environment.
    pub fn global_proxy(&self) -> String {
        if self.proxy_off || proxy_problem(&self.proxy, false).is_some() { String::new() } else { proxy_address(&self.proxy) }
    }

    /// Who the literature databases are told is asking: the address when it could be one (a half-typed one
    /// is not sent), and the NCBI key set here, else the one in `NCBI_API_KEY`.
    pub fn contact(&self) -> crate::sources::Contact {
        self.contact_from(&|name| std::env::var(name).ok())
    }

    fn contact_from(&self, env: &dyn Fn(&str) -> Option<String>) -> crate::sources::Contact {
        let email = if email_problem(&self.contact_email).is_none() { self.contact_email.trim().to_string() } else { String::new() };
        let stored = self.ncbi_api_key.trim();
        let ncbi_key = if stored.is_empty() { env("NCBI_API_KEY").map(|key| key.trim().to_string()).unwrap_or_default() } else { stored.to_string() };
        crate::sources::Contact { email, ncbi_key }
    }

    /// A missing file is the defaults; a broken one is an error, so it is
    /// never silently overwritten with defaults.
    pub fn load(path: &Path) -> Result<Settings> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let value: serde_json::Value = serde_json::from_str(&text).with_context(|| format!("设置文件格式不正确：{}", path.display()))?;
                // Before tasks had models of their own, one index said which profile questions go to.
                let active = value["activeProfile"].as_u64().map(|index| index as usize);
                let had_providers = value.get("providers").is_some();
                let mut settings: Settings = serde_json::from_value(value).with_context(|| format!("设置文件格式不正确：{}", path.display()))?;
                if !had_providers && !settings.legacy_profiles.is_empty() {
                    let legacy = std::mem::take(&mut settings.legacy_profiles);
                    let mut chat = active.and_then(|index| legacy.get(index)).map(|profile| profile.id.clone());
                    // A profile of an old file without an id is given one here, so that the binding above can find it.
                    let mut used: Vec<String> = legacy.iter().map(|profile| profile.id.trim().to_string()).filter(|id| !id.is_empty()).collect();
                    let legacy: Vec<Profile> = legacy.into_iter().enumerate().map(|(i, mut profile)| {
                        if profile.id.trim().is_empty() {
                            profile.id = (1..).map(|n| format!("m{n}")).find(|id| !used.contains(id)).unwrap_or_default();
                            used.push(profile.id.clone());
                            if active == Some(i) { chat = Some(profile.id.clone()) }
                        }
                        profile
                    }).collect();
                    settings.providers = migrate(legacy, std::mem::take(&mut settings.providers));
                    if let Some(id) = chat.filter(|_| settings.tasks.chat.is_empty()) { settings.tasks.chat = id }
                }
                settings.legacy_profiles.clear();
                // Here and not in `tidy`: an address being typed is nobody's to put right.
                for provider in &mut settings.providers { provider.mend_address(); }
                settings.tidy();
                Ok(settings)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(err) => Err(err).with_context(|| format!("无法读取设置文件 {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&temporary, path).with_context(|| format!("无法写入设置文件 {}", path.display()))?;
        Ok(())
    }

    /// What was last chosen for `kind`, while it is still there: a file moved away or a drive taken out is not offered.
    pub fn place(&self, kind: &str) -> Option<PathBuf> {
        self.places.get(kind).map(PathBuf::from).filter(|path| path.exists())
    }

    /// The folder a panel for `kind` opens in: the one its last choice lies in, while that is still a folder. The
    /// choice itself may be gone (a file exported and since moved): the folder is what is come back to.
    pub fn place_folder(&self, kind: &str) -> Option<PathBuf> {
        let chosen = self.places.get(kind).map(PathBuf::from)?;
        chosen.parent().filter(|folder| folder.is_dir()).map(Path::to_path_buf)
    }

    /// `path` was chosen for `kind`. Whether that is news: the settings are written only then. A path that is not
    /// a whole one (a scripted run's) says nothing of where a panel should open.
    pub fn remember_place(&mut self, kind: &str, path: &Path) -> bool {
        if !path.is_absolute() { return false }
        let path = path.to_string_lossy().to_string();
        if self.places.get(kind) == Some(&path) { return false }
        self.places.insert(kind.to_string(), path);
        true
    }

    /// The first MCP is the built-in Notion template; it can be disabled, not removed.
    pub fn connector_is_template(&self, index: usize) -> bool {
        index == 0 && self.connectors.first().is_some_and(|connector| connector.target.trim() == crate::connector::NOTION_MCP)
    }

    pub fn remove_connector(&mut self, index: usize) -> Option<Connector> {
        if self.connector_is_template(index) || index >= self.connectors.len() { return None }
        Some(self.connectors.remove(index))
    }

    /// Restore visual preferences without touching layout widths, library colours or model settings.
    pub fn reset_appearance(&mut self) {
        self.appearance.clear();
        self.high_contrast = false;
        self.work_animation = true;
        self.pet_talk = true;
        self.fold_long = true;
        self.density.clear();
        self.font_family.clear();
        self.cjk_font_family.clear();
        self.font_size = DEFAULT_FONT_SIZE;
        self.reading_appearance = ReadingAppearance::default();
    }

    /// Make what was read usable: every provider and model gets an id of its
    /// own, a task bound to a model that is gone follows the default again,
    /// and the number of screening workers stays in range.
    fn tidy(&mut self) {
        // Reuse an existing Notion configuration, including its enabled state,
        // manual token and exact OAuth storage key, as the fixed first template.
        if let Some(index) = self.connectors.iter().position(|connector| connector.target.trim() == crate::connector::NOTION_MCP) {
            let notion = self.connectors.remove(index);
            self.connectors.insert(0, notion);
        } else {
            self.connectors.insert(0, Connector { name: "Notion".into(), target: crate::connector::NOTION_MCP.into(), off: true, ..Default::default() });
        }
        self.font_size = font_size(self.font_size);
        self.font_family = self.font_family.trim().to_string();
        self.cjk_font_family = self.cjk_font_family.trim().to_string();
        self.chat_effort = self.chat_effort.trim().to_string();
        if !crate::ai::is_effort(&self.chat_effort) { self.chat_effort.clear() }
        // DeepSeek used to be set up with its larger model first, and a task without a model of its own takes the first
        // (`profile_for`): the smaller, cheaper one is the default now. A list still as it was set up is put in the new
        // order; one the person changed is theirs, and so is every task bound to a model, which goes by the model's id.
        for provider in self.providers.iter_mut().filter(|provider| provider.preset == "deepseek") {
            if let [first, second] = provider.models.as_slice() && first.model == "deepseek-v4-pro" && matches!(second.model.as_str(), "deepseek-flash" | "deepseek-v4-flash") { provider.models.swap(0, 1) }
        }
        let mut seen = std::collections::HashSet::new();
        for p in 0..self.providers.len() {
            let id = self.providers[p].id.trim().to_string();
            if id.is_empty() || !seen.insert(id) {
                let free = (1..).map(|n| format!("p{n}")).find(|id| !self.providers.iter().any(|other| other.id == *id)).unwrap_or_default();
                seen.insert(free.clone());
                self.providers[p].id = free;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for p in 0..self.providers.len() {
            for m in 0..self.providers[p].models.len() {
                let id = self.providers[p].models[m].id.trim().to_string();
                if id.is_empty() || !seen.insert(id) {
                    let free = self.free_id();
                    seen.insert(free.clone());
                    self.providers[p].models[m].id = free;
                }
            }
        }
        // A task keeps only a model that can do it: one that draws or judges answers no question.
        for task in Task::ALL {
            if !self.model(self.tasks.get(task)).is_some_and(|(_, model)| task.takes(model)) { self.tasks.set(task, "") }
        }
        // A comparison, likewise: a model gone is not compared, and its id handed out again does not bring another in.
        let compared = std::mem::take(&mut self.compare_models);
        for id in compared {
            if self.model(&id).is_some_and(|(_, model)| Task::Translate.takes(model)) && !self.compare_models.contains(&id) { self.compare_models.push(id) }
        }
        self.screen_workers = self.screen_workers.clamp(1, MAX_SCREEN_WORKERS);
        self.translate_workers = self.translate_workers.clamp(1, MAX_SCREEN_WORKERS);
        if !self.detail_width.is_finite() || self.detail_width < 0. { self.detail_width = 0. }
        if !self.sidebar_width.is_finite() || self.sidebar_width < 0. { self.sidebar_width = 0. }
        if !self.tags_height.is_finite() || self.tags_height < 0. { self.tags_height = 0. }
        if !self.chat_width.is_finite() || self.chat_width < 0. { self.chat_width = 0. }
        if !self.ask_list_width.is_finite() || self.ask_list_width < 0. { self.ask_list_width = 0. }
        self.column_widths.retain(|_, width| width.is_finite() && *width > 0.);
        crate::layouts::tidy(&mut self.layouts);
    }

    /// The first of `m1`, `m2`, … no model has yet.
    fn free_id(&self) -> String {
        (1..).map(|n| format!("m{n}")).find(|id| self.model(id).is_none()).unwrap_or_default()
    }

    /// A model by its id, with the provider that offers it.
    pub fn model(&self, id: &str) -> Option<(&Provider, &Model)> {
        if id.is_empty() { return None }
        self.providers.iter().find_map(|provider| provider.models.iter().find(|model| model.id == id).map(|model| (provider, model)))
    }

    /// What a request with that model is made with.
    pub fn profile(&self, id: &str) -> Option<Profile> {
        self.model(id).map(|(provider, model)| provider.profile(model))
    }

    /// Every model that answers in words, of every provider, in the order they are listed.
    pub fn profiles(&self) -> Vec<Profile> {
        self.providers.iter().flat_map(|provider| provider.models.iter().filter(|model| model.speaks()).map(|model| provider.profile(model))).collect()
    }

    /// Every model that draws, in the order they are listed.
    pub fn image_profiles(&self) -> Vec<Profile> {
        self.providers.iter().flat_map(|provider| provider.models.iter().filter(|model| model.draws()).map(|model| provider.profile(model))).collect()
    }

    /// The model a task uses: its own, else the one for questions, else the
    /// first that can answer (a key and a model name), else the first. 生图
    /// has no part in that: it uses its own model, else the first that draws
    /// and can be asked, else the first that draws, and none when no model draws.
    /// A model that judges serves only the task it was chosen for, never by default.
    pub fn profile_for(&self, task: Task) -> Option<Profile> {
        if let Some((provider, model)) = self.model(self.tasks.get(task)).filter(|(_, model)| task.takes(model)) { return Some(provider.profile(model)) }
        let all = if task.draws() { self.image_profiles() } else { self.profiles() };
        if let Some(profile) = all.iter().find(|profile| !task.draws() && !self.tasks.chat.is_empty() && profile.id == self.tasks.chat) { return Some(profile.clone()) }
        all.iter().find(|profile| profile.missing().is_none()).or(all.first()).cloned()
    }

    /// The service papers are read aloud with (朗读): DeepSeek's, the first set up with a key, else
    /// the first set up at all; `None` while there is none.
    pub fn speech_provider(&self) -> Option<&Provider> {
        let deepseek = || self.providers.iter().filter(|p| p.preset == "deepseek" || crate::speech::is_service(&p.base_url));
        deepseek().find(|p| !p.key().is_empty()).or_else(|| deepseek().next())
    }

    /// The model a task's writing is done with: the task's own when it answers in words, else the
    /// one for questions. 提取 shares screening's model, and cannot be done by one that only judges.
    pub fn speaking_profile_for(&self, task: Task) -> Profile {
        self.profile_for(task).filter(|profile| !profile.judges()).or_else(|| self.profile_for(Task::Chat)).unwrap_or_default()
    }

    /// The models chosen to write versions (`compare_models`): those that answer in words and can be asked (a key
    /// and a model name), at most `COMPARE_MOST`. Who that makes write them is `versions_by`'s.
    pub fn compare_profiles(&self) -> Vec<Profile> {
        let all = self.profiles();
        self.compare_models.iter().filter_map(|id| all.iter().find(|profile| profile.id == *id && profile.missing().is_none())).take(COMPARE_MOST).cloned().collect()
    }

    /// Who writes the versions a task asks for (译成…, 换个说法, 重译本句), and whether each writes one of them:
    /// two or more models chosen are compared, a version each (`true`); one chosen writes the three kinds in the
    /// task's model's place; with none, the task's own model writes them.
    pub fn versions_by(&self, task: Task) -> (bool, Vec<Profile>) {
        let chosen = self.compare_profiles();
        match chosen.len() {
            0 => (false, vec![self.profile_for_or_default(task)]),
            1 => (false, chosen),
            _ => (true, chosen),
        }
    }

    /// The model a task uses; without any model at all, the built-in
    /// default, which works as soon as its API key is in the environment.
    pub fn profile_for_or_default(&self, task: Task) -> Profile {
        self.profile_for(task).unwrap_or_default()
    }

    /// Default thinking effort for chat conversations: `chat_effort` when set, else the chat model's own `effort`.
    pub fn default_chat_effort(&self) -> String {
        if !self.chat_effort.is_empty() { self.chat_effort.clone() } else { self.profile_for_or_default(Task::Chat).effort }
    }

    /// The chat profile with an optional per-conversation thinking effort override (`Some("")` explicitly picks "默认").
    pub fn chat_profile(&self, override_effort: Option<&str>) -> Profile {
        let mut profile = self.profile_for_or_default(Task::Chat);
        profile.effort = match override_effort {
            Some(effort) if crate::ai::is_effort(effort) => effort.to_string(),
            _ => self.default_chat_effort(),
        };
        profile
    }

    /// Add a provider, its models given ids, and return its place in `providers`.
    pub fn add_provider(&mut self, provider: Provider) -> usize {
        self.providers.push(Provider { id: String::new(), ..provider });
        for model in &mut self.providers.last_mut().into_iter().flat_map(|p| p.models.iter_mut()) { model.id.clear() }
        self.tidy();
        self.providers.len() - 1
    }

    /// Take a provider away with its models; the tasks they served follow the default again.
    pub fn remove_provider(&mut self, index: usize) {
        if index >= self.providers.len() { return }
        self.providers.remove(index);
        self.tidy();
    }

    /// One more model of a provider, and its id. A name that says it draws
    /// (`imagegen::looks_like`) or judges (`judge::looks_like`) makes it that
    /// kind of model; `set_model_kind` says otherwise.
    pub fn add_model(&mut self, provider: usize, model: &str) -> Option<String> {
        self.add_model_with_kind(provider, model, None)
    }

    /// One more model of a provider, given an explicit `kind` (`""`, `imagegen::KIND`, `judge::KIND`) or `None` to
    /// guess from its name (`provider::guessed_kind`).
    pub fn add_model_with_kind(&mut self, provider: usize, model: &str, kind: Option<&str>) -> Option<String> {
        let id = self.free_id();
        let kind = kind.unwrap_or_else(|| provider::guessed_kind(model));
        self.providers.get_mut(provider)?.models.push(Model { id: id.clone(), model: model.trim().to_string(), kind: kind.into(), ..Default::default() });
        Some(id)
    }

    /// Say what kind a provider's model is: empty for one that answers in words, `imagegen::KIND`,
    /// or `judge::KIND`. The tasks it served and can no longer do follow the default again.
    pub fn set_model_kind(&mut self, provider: usize, index: usize, kind: &str) {
        let Some(model) = self.providers.get_mut(provider).and_then(|provider| provider.models.get_mut(index)) else { return };
        model.kind = kind.to_string();
        // What only another kind has is let go of: thinking is for words, the interface for pictures.
        if !model.speaks() { model.effort.clear() }
        if !model.draws() { model.interface.clear() }
        self.tidy();
    }

    /// How many tokens a model takes in, as the person says: one of `provider::CONTEXTS`, or 0 to leave it to
    /// `compact::window`. What its service said of it is let go of either way: it may have changed, and says so again. True
    /// when that changed anything.
    pub fn set_context(&mut self, id: &str, tokens: usize) -> bool {
        let Some(model) = self.providers.iter_mut().flat_map(|provider| provider.models.iter_mut()).find(|model| model.id == id) else { return false };
        if (model.context, model.told) == (tokens, 0) { return false }
        (model.context, model.told) = (tokens, 0);
        true
    }

    /// Keep what a service's refusal says of a model's window (`compact::learned`), so that the next question fits from the
    /// start. True when it said something new.
    pub fn learn_context(&mut self, id: &str, error: &str, sent: usize) -> bool {
        let Some(told) = self.model(id).and_then(|(provider, model)| crate::compact::learned(&provider.profile(model), error, sent)) else { return false };
        for model in self.providers.iter_mut().flat_map(|provider| provider.models.iter_mut()).filter(|model| model.id == id) { model.told = told }
        true
    }

    pub fn remove_model(&mut self, provider: usize, index: usize) {
        let Some(provider) = self.providers.get_mut(provider) else { return };
        if index >= provider.models.len() { return }
        provider.models.remove(index);
        self.tidy();
    }

    /// One more command of the person's own, under a name nothing has yet, and its place in `commands`.
    pub fn add_command(&mut self) -> usize {
        let name = (1..).map(|n| format!("command-{n}")).find(|name| !self.commands.iter().any(|command| command.name == *name)).unwrap_or_default();
        self.commands.push(Command { name, ..Default::default() });
        self.commands.len() - 1
    }

    /// The folder holding the libraries: the configured one, else `default`.
    pub fn data_root(&self, default: &Path) -> PathBuf {
        if self.data_dir.trim().is_empty() { default.to_path_buf() } else { PathBuf::from(self.data_dir.trim()) }
    }
}

/// The profiles of a settings file from before providers: those sharing an
/// address, a key and a proxy become one provider with their models (keeping
/// their ids, which the tasks are bound to), and the default providers come
/// after them unless one of them is already that service.
fn migrate(legacy: Vec<Profile>, defaults: Vec<Provider>) -> Vec<Provider> {
    let mut providers: Vec<Provider> = vec![];
    for profile in legacy {
        let base = profile.base_url.trim().trim_end_matches('/').to_string();
        let model = Model { id: profile.id.clone(), model: profile.model.trim().to_string(), effort: profile.effort.clone(), ..Default::default() };
        let same = providers.iter_mut().find(|p| p.protocol == profile.protocol && p.base_url.trim_end_matches('/') == base && p.api_key == profile.api_key.trim() && p.proxy == profile.proxy.trim());
        match same {
            Some(provider) => provider.models.push(model),
            None => {
                let preset = provider::preset_of_address(&base);
                // A name given by hand stays the provider's; the preset's, 模型 N and the old
                // default name (a profile's name was "Claude" until changed) do not.
                let name = profile.name.trim();
                let generic = name.is_empty() || preset.is_some_and(|p| p.name == name) || name.starts_with("模型 ") || name.starts_with("Model ") || (name == "Claude" && profile.protocol != crate::ai::Protocol::Anthropic);
                providers.push(Provider { id: String::new(), name: if generic { String::new() } else { name.to_string() }, preset: preset.map(|p| p.key.to_string()).unwrap_or_default(), protocol: profile.protocol, base_url: profile.base_url.trim().to_string(), api_key: profile.api_key.trim().to_string(), proxy: profile.proxy.trim().to_string(), models: vec![model] });
            }
        }
    }
    for default in defaults {
        if !providers.iter().any(|p| p.preset == default.preset) { providers.push(Provider { models: default.models.into_iter().map(|m| Model { id: String::new(), ..m }).collect(), ..default }) }
    }
    providers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_remembered_by_what_it_was_chosen_for() {
        let dir = std::env::temp_dir().join(format!("wisp-places-{}", crate::model::new_id("T")));
        let zotero = dir.join("Zotero");
        std::fs::create_dir_all(&zotero).unwrap();
        let database = zotero.join("zotero.sqlite");
        std::fs::write(&database, b"").unwrap();
        let mut settings = Settings::default();
        assert_eq!(settings.place("zotero"), None);
        assert_eq!(settings.place_folder("zotero"), None);
        assert!(settings.remember_place("zotero", &database));
        // The same choice again is no news: nothing to write.
        assert!(!settings.remember_place("zotero", &database));
        // A path that is not whole says nothing of where a panel should open.
        assert!(!settings.remember_place("export", Path::new("papers.bib")));
        assert_eq!(settings.place("zotero"), Some(database.clone()));
        assert_eq!(settings.place_folder("zotero"), Some(zotero.clone()));
        // Each kind has its own place.
        assert_eq!(settings.place_folder("export"), None);
        // Kept in the file, and nothing of it in the file of someone who chose nothing.
        let path = dir.join("settings.json");
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().places, settings.places);
        assert!(!serde_json::to_string(&Settings::default()).unwrap().contains("places"));
        // The file gone, its folder is still where the panel opens; the folder gone, nothing is.
        std::fs::remove_file(&database).unwrap();
        assert_eq!(settings.place("zotero"), None);
        assert_eq!(settings.place_folder("zotero"), Some(zotero.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(settings.place_folder("zotero"), None);
    }

    #[test]
    fn the_device_id_stays_with_the_installation_not_the_settings() {
        let dir = std::env::temp_dir().join(format!("wisp-device-{}", crate::model::new_id("T")));
        let (path, kept) = (dir.join("settings.json"), dir.join("this-device.json"));
        let device = this_device(&kept, "");
        assert!(device.starts_with('D') && this_device(&kept, "") == device);
        let mut settings = Settings { device: device.clone(), ..Settings::default() };
        settings.ensure_member();
        settings.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&device));
        // Her settings copied to her laptop: the same member, another device.
        let laptop = std::env::temp_dir().join(format!("wisp-device-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&laptop).unwrap();
        std::fs::copy(&path, laptop.join("settings.json")).unwrap();
        let mut there = Settings::load(&laptop.join("settings.json")).unwrap();
        there.device = this_device(&laptop.join("this-device.json"), &there.device);
        assert!(!there.ensure_member());
        assert_eq!(there.me().member, settings.me().member);
        assert_ne!(there.me().device, settings.me().device);
    }

    #[test]
    fn a_device_id_the_settings_held_is_carried_over() {
        let dir = std::env::temp_dir().join(format!("wisp-device-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, kept) = (dir.join("settings.json"), dir.join("this-device.json"));
        // Settings an earlier build wrote, with the device id in them.
        std::fs::write(&path, r#"{"member": "U-ann", "memberColor": "blue", "device": "D-1700000000000-0123456789abcdef"}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        settings.device = this_device(&kept, &settings.device);
        assert_eq!(settings.device, "D-1700000000000-0123456789abcdef");
        // Saved, the settings no longer hold it; the next start reads it from beside them.
        settings.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("D-1700000000000"));
        let next = Settings::load(&path).unwrap();
        assert_eq!(this_device(&kept, &next.device), "D-1700000000000-0123456789abcdef");
        // The installation's file stands over an id copied in with older settings.
        assert_eq!(this_device(&kept, "D-copied"), "D-1700000000000-0123456789abcdef");
    }

    #[test]
    fn processes_starting_at_once_get_one_device_id() {
        let kept = std::env::temp_dir().join(format!("wisp-device-{}", crate::model::new_id("T"))).join("this-device.json");
        let ids: Vec<String> = (0..8).map(|_| { let kept = kept.clone(); std::thread::spawn(move || this_device(&kept, "")) }).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect();
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
        assert_eq!(this_device(&kept, ""), ids[0]);
        // Where the file cannot be written: the same id every start, the one carried when there is one.
        for blocked in [kept.join("under-a-file").join("this-device.json"), kept.join("this-device.json")] {
            assert_eq!(this_device(&blocked, ""), this_device(&blocked, ""));
            assert_eq!(this_device(&blocked, "D-carried"), "D-carried");
        }
        // A damaged file is replaced, once.
        std::fs::write(&kept, "{broken").unwrap();
        let mended = this_device(&kept, "");
        assert!(mended.starts_with('D') && this_device(&kept, "") == mended);
    }

    #[test]
    fn a_folder_from_before_the_rename_stays_in_use() {
        let base = std::env::temp_dir().join(format!("wisp-folder-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&base).unwrap();
        // A first start: the new name.
        assert_eq!(app_folder(&base), base.join("WispStudy"));
        // Only the old folder (a file of that name is not one).
        std::fs::write(base.join("WispPaper"), "").unwrap();
        assert_eq!(app_folder(&base), base.join("WispStudy"));
        std::fs::remove_file(base.join("WispPaper")).unwrap();
        std::fs::create_dir(base.join("WispPaper")).unwrap();
        assert_eq!(app_folder(&base), base.join("WispPaper"));
        // Once the new one is there, it is the one.
        std::fs::create_dir(base.join("WispStudy")).unwrap();
        assert_eq!(app_folder(&base), base.join("WispStudy"));
        // Nothing was moved or copied.
        assert!(base.join("WispPaper").is_dir());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn reading_preferences_persist_and_visual_reset_keeps_other_settings() {
        let dir = std::env::temp_dir().join(format!("wisp-appearance-{}", crate::model::new_id("T")));
        let path = dir.join("settings.json");
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.reading_appearance, ReadingAppearance::default());
        assert!(!settings.high_contrast);
        settings.reading_appearance = ReadingAppearance { line_spacing: Spacing::Relaxed, paragraph_spacing: Spacing::Compact, width: TextWidth::Wide };
        settings.high_contrast = true;
        settings.appearance = "dark".into();
        settings.density = "comfortable".into();
        settings.font_family = "Example Sans".into();
        settings.cjk_font_family = "Example Song".into();
        settings.font_size = 18.;
        settings.language = Language::En;
        settings.sidebar_width = 280.;
        settings.author = "A Reader".into();
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        let mut reset = settings.clone();
        reset.reset_appearance();
        assert_eq!(reset.reading_appearance, ReadingAppearance::default());
        assert!(!reset.high_contrast);
        assert!(reset.appearance.is_empty() && reset.density.is_empty() && reset.font_family.is_empty() && reset.cjk_font_family.is_empty());
        assert_eq!(reset.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(reset.providers, settings.providers);
        assert_eq!(reset.tasks, settings.tasks);
        assert_eq!(reset.language, Language::En);
        assert_eq!(reset.sidebar_width, 280.);
        assert_eq!(reset.author, "A Reader");
        // Partial files and future presets do not prevent the rest of a library's settings from loading.
        std::fs::write(&path, r#"{"readingAppearance":{"lineSpacing":"relaxed","paragraphSpacing":"future","width":"future"}}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap().reading_appearance, ReadingAppearance { line_spacing: Spacing::Relaxed, ..Default::default() });
        std::fs::write(&path, r#"{"readingAppearance":{"width":"narrow"}}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap().reading_appearance, ReadingAppearance { width: TextWidth::Narrow, ..Default::default() });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn typography_survives_restart_and_old_settings_keep_the_default() {
        let dir = std::env::temp_dir().join(format!("wisp-fonts-{}", crate::model::new_id("T")));
        let path = dir.join("settings.json");
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.font_family.is_empty() && settings.cjk_font_family.is_empty());
        assert_eq!(settings.font_size, DEFAULT_FONT_SIZE);
        settings.font_family = "Example Sans".into();
        settings.cjk_font_family = "Example Song".into();
        settings.font_size = 17.;
        settings.save(&path).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.font_family, "Example Sans");
        assert_eq!(loaded.cjk_font_family, "Example Song");
        assert_eq!(loaded.font_size, 17.);
        for (size, expected) in [(-10., MIN_FONT_SIZE), (1000., MAX_FONT_SIZE), (14.5, 14.5)] {
            std::fs::write(&path, format!(r#"{{"fontSize":{size},"fontFamily":"  Example Sans  ","cjkFontFamily":" Example Song "}}"#)).unwrap();
            let loaded = Settings::load(&path).unwrap();
            assert_eq!(loaded.font_size, expected);
            assert_eq!(loaded.font_family, "Example Sans");
            assert_eq!(loaded.cjk_font_family, "Example Song");
        }
        assert_eq!(font_size(f32::NAN), DEFAULT_FONT_SIZE);
        assert_eq!(font_size(f32::INFINITY), DEFAULT_FONT_SIZE);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pane_order_is_remembered_and_old_settings_keep_the_conversation_first() {
        let old: Settings = serde_json::from_str(r#"{"chatWidth":420}"#).unwrap();
        assert!(!old.pdf_first);
        assert!(!old.pdf_tools_floating);
        let swapped = Settings { pdf_first: true, pdf_tools_floating: true, pdf_tools_at: Some((40., 200.)), ..old };
        let saved = serde_json::to_string(&swapped).unwrap();
        assert!(saved.contains(r#""pdfFirst":true"#));
        let loaded: Settings = serde_json::from_str(&saved).unwrap();
        assert!(loaded.pdf_first);
        assert!(saved.contains(r#""pdfToolsFloating":true"#) && loaded.pdf_tools_floating);
        // 分屏 is 固定 in old settings; 自由 is kept once chosen.
        assert!(!loaded.pdf_split_free);
        let free: Settings = serde_json::from_str(&serde_json::to_string(&Settings { pdf_split_free: true, ..loaded.clone() }).unwrap()).unwrap();
        assert!(free.pdf_split_free);
        // 译文 beside the pages is what old settings mean; in place is kept once chosen.
        assert!(!loaded.facing_in_place);
        let in_place: Settings = serde_json::from_str(&serde_json::to_string(&Settings { facing_in_place: true, ..loaded.clone() }).unwrap()).unwrap();
        assert!(in_place.facing_in_place);
        // 版面 of the person's own are kept; one no window could show is made good or left out.
        assert!(loaded.layouts.is_empty());
        let mut kept = loaded.clone();
        crate::layouts::keep(&mut kept.layouts, "精读", crate::layouts::Layout { chat: crate::layouts::Chat::Beside, ..Default::default() }).unwrap();
        let mut back: Settings = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        back.tidy();
        assert_eq!(back.layouts, kept.layouts);
        // 写作's translation beside its paragraph is what old settings mean; under it is kept once chosen.
        assert!(!loaded.write_facing_interleaved);
        let interleaved: Settings = serde_json::from_str(&serde_json::to_string(&Settings { write_facing_interleaved: true, ..loaded.clone() }).unwrap()).unwrap();
        assert!(interleaved.write_facing_interleaved);
        assert_eq!(loaded.default_write_language(), "en");
        let zh_write: Settings = serde_json::from_str(&serde_json::to_string(&Settings { write_language: "zh".into(), ..loaded.clone() }).unwrap()).unwrap();
        assert_eq!(zh_write.default_write_language(), "zh");
        assert_eq!(loaded.pdf_tools_at, Some((40., 200.)));
        assert_eq!(old.pdf_tools_at, None);
        assert_eq!(loaded.chat_width, 420.);
    }

    #[test]
    fn interface_language_is_backward_compatible_and_persisted() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.language, Language::Zh);
        let english: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(english.language, Language::En);
        let saved = serde_json::to_string(&english).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap().language, Language::En);
        let unsupported: Settings = serde_json::from_str(r#"{"language":"fr"}"#).unwrap();
        assert_eq!(unsupported.language, Language::Zh);
        assert!(serde_json::from_str::<Settings>(r#"{"language":42}"#).is_err());
    }

    #[test]
    fn load_save() {
        let dir = std::env::temp_dir().join(format!("wisp-settings-{}", crate::model::new_id("T")));
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        let mut s = Settings::default();
        s.add_provider(Provider::from_preset(provider::preset("claude").unwrap()));
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        std::fs::write(&path, "{broken").unwrap();
        assert!(Settings::load(&path).is_err());
        // Where the window was is kept beside it; a file that cannot be read is the home page.
        let session = Session { library: "L1".into(), page: "write".into(), paper: "P1".into(), tab: "pdf".into(), wide: true, reading: false, conversation: "C1".into() };
        session.save(&dir.join("session.json")).unwrap();
        assert_eq!(Session::load(&dir.join("session.json")), session);
        assert_eq!((Session::load(&path), Session::load(&dir.join("none.json"))), (Session::default(), Session::default()));
        // One written by a build that kept no conversation.
        std::fs::write(dir.join("old.json"), r#"{"library":"L1","page":"papers","paper":"P1","tab":"ask","wide":false,"reading":false}"#).unwrap();
        assert_eq!((Session::load(&dir.join("old.json")).paper.as_str(), Session::load(&dir.join("old.json")).conversation.as_str()), ("P1", ""));
        // A file from before a setting existed takes that setting's default.
        std::fs::write(&path, r#"{"dataDir":"/x","shortcuts":{"search":""}}"#).unwrap();
        let old = Settings::load(&path).unwrap();
        assert!(old.auto_update && old.auto_download && old.restore_session && old.appearance.is_empty() && old.keep_running);
        assert_eq!((old.mcp_autostart, old.mcp_port, old.mcp_token.as_str()), (false, crate::mcp::PORT, ""));
        assert_eq!((old.data_dir.as_str(), old.shortcuts.get("search").map(String::as_str)), ("/x", Some("")));
        assert_eq!(s.data_root(Path::new("/d")), PathBuf::from("/d"));
        assert!(old.proxy.is_empty() && old.commands.is_empty());
        // Commands of one's own are kept as written, each new one under a free name.
        let mut with = Settings::default();
        assert_eq!((with.add_command(), with.add_command()), (0, 1));
        with.commands[0].template = "检查方法：{}".into();
        with.commands.remove(0);
        assert_eq!(with.add_command(), 1);
        assert_eq!(with.commands.iter().map(|command| command.name.as_str()).collect::<Vec<_>>(), ["command-2", "command-1"]);
        with.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), with);
        // A profile saved before proxies existed has none of its own.
        std::fs::write(&path, r#"{"proxy":"socks5://127.0.0.1:1080","profiles":[{"name":"x","protocol":"openai","baseUrl":"http://h/v1","apiKey":"k","model":"m"}]}"#).unwrap();
        let with = Settings::load(&path).unwrap();
        assert_eq!((with.proxy.as_str(), with.providers[0].proxy.as_str(), with.providers[0].title().as_str()), ("socks5://127.0.0.1:1080", "", "x"));
        // Nor an id, a thinking setting or a task: it is given an id and serves everything.
        let model = &with.providers[0].models[0];
        assert_eq!((model.id.as_str(), model.effort.as_str(), with.screen_workers, with.translate_workers), ("m1", "", 3, 4));
        assert_eq!(with.profile_for(Task::Translate).map(|p| p.model), Some("m".into()));
        // The providers every file starts with come after it, and nothing of the old list is written again.
        assert_eq!(with.providers.iter().map(|p| p.title()).collect::<Vec<_>>(), ["x", "DeepSeek", "Kimi", "GLM"]);
        with.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("\"profiles\""));
        assert_eq!(Settings::load(&path).unwrap(), with);
        // A file that has providers keeps exactly those, none at all included.
        let mut none = Settings::default();
        none.remove_provider(0);
        none.remove_provider(0);
        none.remove_provider(0);
        none.save(&path).unwrap();
        assert!(Settings::load(&path).unwrap().providers.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn notion_template_is_first_persistent_and_not_removable() {
        let mut defaults = Settings::default();
        assert_eq!(defaults.connectors.len(), 1);
        assert_eq!(defaults.connectors[0].target, crate::connector::NOTION_MCP);
        assert!(defaults.connectors[0].off, "A new template must not connect before it is enabled");
        assert!(defaults.remove_connector(0).is_none());
        let dir = std::env::temp_dir().join(format!("wisp-mcp-template-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let other = Connector { name: "Local".into(), target: "my-mcp".into(), ..Default::default() };
        let notion = Connector { name: "My Notion".into(), target: format!(" {} ", crate::connector::NOTION_MCP), token: "existing-token".into(), off: false };
        std::fs::write(&path, serde_json::json!({"connectors": [other, notion]}).to_string()).unwrap();
        let mut loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.connectors, vec![notion.clone(), other.clone()]);
        assert!(loaded.connector_is_template(0));
        assert!(loaded.remove_connector(0).is_none());
        loaded.save(&path).unwrap();
        let again = Settings::load(&path).unwrap();
        assert_eq!(again.connectors, loaded.connectors, "Reload must reuse the existing OAuth target without adding another Notion");
        assert_eq!(loaded.remove_connector(1), Some(other));
        assert!(loaded.remove_connector(10).is_none());
        assert_eq!(loaded.connectors, vec![notion]);
        std::fs::write(&path, r#"{"connectors":[]}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap().connectors, defaults.connectors);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn papers_are_read_aloud_by_deepseek() {
        let mut s = Settings::default();
        assert_eq!(s.speech_provider().map(|p| p.preset.as_str()), Some("deepseek"));
        // One set up by hand at DeepSeek's address counts, and one with a key comes first.
        s.providers.push(Provider { name: "mine".into(), base_url: "https://api.deepseek.com/v1".into(), api_key: "k".into(), ..Default::default() });
        s.providers[0].api_key.clear();
        s.providers[0].preset = "deepseek".into();
        assert_eq!(s.speech_provider().map(|p| p.title()), Some("mine".into()));
        s.providers.retain(|p| p.preset != "deepseek" && !crate::speech::is_service(&p.base_url));
        assert!(s.speech_provider().is_none());
    }

    #[test]
    fn a_models_window_is_learned_and_set() {
        let mut settings = Settings { providers: vec![Provider { base_url: "https://relay.example/v1".into(), ..Default::default() }], ..Default::default() };
        let id = settings.add_model_with_kind(0, "gpt-6.2-sol", None).unwrap();
        let refused = "This model's maximum context length is 131072 tokens.";
        assert!(settings.learn_context(&id, refused, 150_000) && !settings.learn_context(&id, refused, 150_000) && !settings.learn_context("none", refused, 150_000));
        assert_eq!(settings.providers[0].models[0].told, 131_072);
        // What the person says goes before it, the choice of 自动 too: the service is asked anew.
        assert!(settings.set_context(&id, 0) && !settings.set_context(&id, 0) && settings.set_context(&id, 1_000_000));
        assert_eq!((settings.providers[0].models[0].context, settings.providers[0].models[0].told), (1_000_000, 0));
    }

    #[test]
    fn models_per_task() {
        let mut s = Settings::default();
        // A new file has DeepSeek, Kimi and GLM, none with a key: the first model is used until one can answer.
        assert_eq!(s.providers.iter().map(|p| p.preset.as_str()).collect::<Vec<_>>(), provider::DEFAULT_PRESETS);
        let ids: Vec<String> = s.profiles().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["m1", "m2", "m3", "m4", "m5"]);
        let uses = |s: &Settings, task: Task| s.profile_for(task).unwrap().model.clone();
        assert_eq!(uses(&s, Task::Chat), "deepseek-flash");
        s.providers[1].api_key = "k".into();
        assert_eq!(uses(&s, Task::Screen), "kimi-k2.6");
        s.providers[1].api_key.clear();
        // Unbound, everything is the first; screening and translation follow the one for questions.
        s.tasks.set(Task::Chat, "m4");
        assert_eq!(Task::WORDS.map(|task| uses(&s, task)), ["glm-5.3", "glm-5.3", "glm-5.3", "glm-5.3"]);
        s.tasks.set(Task::Translate, "m2");
        assert_eq!(Task::WORDS.map(|task| uses(&s, task)), ["glm-5.3", "glm-5.3", "deepseek-v4-pro", "glm-5.3"]);
        // A removed model or provider takes its bindings along; an id is not handed out twice while in use.
        s.remove_provider(2);
        assert_eq!((s.tasks.chat.as_str(), s.tasks.translate.as_str(), uses(&s, Task::Chat).as_str()), ("", "m2", "deepseek-flash"));
        assert_eq!(s.add_model(1, " kimi-k3 "), Some("m4".into()));
        assert_eq!(s.profile("m4").map(|p| (p.model, p.provider)), Some(("kimi-k3".into(), "Kimi".into())));
        // A comparison asks the models chosen that can be asked, none twice and none removed.
        s.compare_models = vec!["m1".into(), "m2".into(), "m2".into(), "m9".into()];
        assert!(s.compare_profiles().is_empty());
        s.providers[0].api_key = "k".into();
        assert_eq!(s.compare_profiles().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["m1", "m2", "m2"]);
        // Two or more chosen write a version each; one alone writes the three kinds in the task's model's place; none, the task's own.
        let by = |s: &Settings| { let (single, profiles) = s.versions_by(Task::Translate); (single, profiles.into_iter().map(|p| p.model).collect::<Vec<_>>()) };
        assert!(by(&s).0);
        let chosen = std::mem::replace(&mut s.compare_models, vec!["m1".into()]);
        assert_eq!(by(&s), (false, vec![s.profile("m1").unwrap().model]));
        s.compare_models.clear();
        assert_eq!(by(&s), (false, vec![uses(&s, Task::Translate)]));
        s.compare_models = chosen;
        s.remove_model(0, 1);
        assert_eq!((s.tasks.translate.as_str(), uses(&s, Task::Translate).as_str()), ("", "deepseek-flash"));
        assert_eq!(s.compare_models, ["m1"]);
        s.providers[0].api_key.clear();
        // A provider added from a preset gets ids of its own, whatever it came with.
        let claude = s.add_provider(Provider::from_preset(provider::preset("claude").unwrap()));
        assert_eq!(s.providers[claude].models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m2", "m5", "m6"]);
        s.remove_provider(0);
        s.remove_provider(0);
        s.remove_provider(0);
        assert_eq!(s.profile_for(Task::Chat), None);
        assert_eq!(s.profile_for_or_default(Task::Screen), Profile::default());

        // An older file's `activeProfile` becomes the model for questions; a binding to nothing is dropped.
        // Profiles with one address and key are one provider.
        let dir = std::env::temp_dir().join(format!("wisp-settings-{}", crate::model::new_id("T")));
        let path = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{"activeProfile":1,"screenWorkers":40,"translateWorkers":0,"tasks":{"screen":"gone"},"profiles":[{"name":"Claude"},{"name":"b","effort":"off","model":"claude-haiku-5-5"},{"protocol":"openai","baseUrl":"https://api.deepseek.com/","model":"deepseek-flash","id":"m1"}]}"#).unwrap();
        let old = Settings::load(&path).unwrap();
        assert_eq!((old.tasks.chat.as_str(), old.tasks.screen.as_str(), old.screen_workers, old.translate_workers), ("m3", "", MAX_SCREEN_WORKERS, 1));
        assert_eq!(old.profile_for(Task::Screen).map(|p| (p.model, p.effort, p.provider)), Some(("claude-haiku-5-5".into(), "off".into(), "Claude".into())));
        assert_eq!(old.providers.iter().map(|p| (p.title(), p.models.len())).collect::<Vec<_>>(), [("Claude".to_string(), 2), ("DeepSeek".to_string(), 1), ("Kimi".to_string(), 1), ("GLM".to_string(), 2)]);
        assert_eq!(old.providers.iter().map(|p| p.preset.as_str()).collect::<Vec<_>>(), ["claude", "deepseek", "kimi", "glm"]);
        old.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), old);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn models_that_draw() {
        let mut s = Settings::default();
        // No model draws yet: 生图 has none, and never borrows one that answers in words.
        assert_eq!((s.profile_for(Task::Image), s.image_profiles().len(), s.profiles().len()), (None, 0, 5));
        // A name that says so makes a drawing model; it is no candidate for questions.
        let seedream = s.add_model(0, "doubao-seedream-4-0-250828").unwrap();
        assert!(s.model(&seedream).unwrap().1.draws());
        assert_eq!((s.profiles().len(), s.profile_for(Task::Image).map(|p| p.model)), (5, Some("doubao-seedream-4-0-250828".into())));
        // A service added from a preset brings its own; the first that can be asked is used until one is chosen.
        let openai = s.add_provider(Provider::from_preset(provider::preset("openai").unwrap()));
        s.providers[openai].api_key = "k".into();
        assert_eq!(s.profile_for(Task::Image).map(|p| (p.model, p.provider)), Some(("gpt-image-2".into(), "OpenAI".into())));
        s.tasks.set(Task::Image, &seedream);
        assert_eq!(s.profile_for(Task::Image).map(|p| p.model), Some("doubao-seedream-4-0-250828".into()));
        // Its model that answers in words is the first with a key, so questions go to it; never to its drawing one.
        assert_eq!(s.profile_for(Task::Chat).map(|p| (p.model, p.provider)), Some(("gpt-6.2-sol".into(), "OpenAI".into())));
        s.providers[openai].api_key.clear();
        assert_eq!(s.profile_for(Task::Chat).map(|p| p.model), Some("deepseek-flash".into()));
        // A task bound to a model of the other kind lets go of it, on reading and when a model changes its kind.
        s.tasks.set(Task::Chat, &seedream);
        s.tidy();
        assert_eq!((s.tasks.chat.as_str(), s.tasks.image.as_str()), ("", seedream.as_str()));
        s.providers[0].models[2].interface = "chat".into();
        s.set_model_kind(0, 2, "");
        assert_eq!((s.tasks.image.as_str(), s.providers[0].models[2].interface.as_str(), s.profiles().len()), ("", "", 7));
        s.set_model_kind(0, 0, crate::imagegen::KIND);
        assert_eq!((s.providers[0].models[0].draws(), s.profile_for(Task::Chat).map(|p| p.model)), (true, Some("deepseek-v4-pro".into())));
        // Kept in the file, and read back as it was.
        let dir = std::env::temp_dir().join(format!("wisp-settings-{}", crate::model::new_id("T")));
        let path = dir.join("settings.json");
        s.tasks.set(Task::Image, &s.providers[openai].models[1].id.clone());
        s.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"kind\": \"image\""));
        assert_eq!(Settings::load(&path).unwrap(), s);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn deepseek_starts_with_its_smaller_model() {
        // A settings file from before the order changed: the list as it was set up, a task bound to the larger model.
        let mut s = Settings::default();
        assert_eq!(s.providers[0].models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["deepseek-flash", "deepseek-v4-pro"]);
        s.providers[0].models.swap(0, 1);
        let pro = s.providers[0].models[0].id.clone();
        s.tasks.set(Task::Translate, &pro);
        s.tidy();
        // The smaller one is first, so what has no model of its own falls to it; ids and bindings are as they were.
        assert_eq!(s.providers[0].models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["deepseek-flash", "deepseek-v4-pro"]);
        assert_eq!((s.profile_for(Task::Chat).unwrap().model.as_str(), s.profile_for(Task::Translate).unwrap().model.as_str(), s.providers[0].models[1].id.as_str()), ("deepseek-flash", "deepseek-v4-pro", pro.as_str()));
        // A list the person changed stays in their order.
        s.providers[0].models.swap(0, 1);
        s.add_model(0, "deepseek-next");
        s.tidy();
        assert_eq!(s.providers[0].models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["deepseek-v4-pro", "deepseek-flash", "deepseek-next"]);
    }

    #[test]
    fn models_that_judge() {
        let mut s = Settings::default();
        let typesafe = s.add_provider(Provider::from_preset(provider::preset("typesafe").unwrap()));
        s.providers[typesafe].api_key = "k".into();
        let jev = s.providers[typesafe].models[0].id.clone();
        // It is the only model with a key, and still no task falls to it by itself.
        assert_eq!(Task::WORDS.map(|task| s.profile_for(task).unwrap().model), ["deepseek-flash"; 4]);
        assert!(s.profiles().iter().all(|p| !p.judges()) && s.profile_for(Task::Image).is_none());
        // Screening can be given to it; nothing else can, and what shares screening's model keeps to words.
        for task in Task::ALL { s.tasks.set(task, &jev) }
        s.tidy();
        assert_eq!((s.tasks.screen.as_str(), s.tasks.chat.as_str(), s.tasks.translate.as_str(), s.tasks.image.as_str()), (jev.as_str(), "", "", ""));
        assert_eq!(s.profile_for(Task::Screen).map(|p| (p.model.clone(), p.judges())), Some(("jev-latest".into(), true)));
        assert_eq!(s.speaking_profile_for(Task::Screen).model, "deepseek-flash");
        assert_eq!(s.speaking_profile_for(Task::Translate).model, "deepseek-flash");
        // A name that says so makes a judging model; an explicit kind overrides what the name looks like.
        assert!(s.add_model(0, "jev-1.13.0").and_then(|id| s.model(&id).map(|(_, m)| m.judges())).unwrap());
        let ep_draw = s.add_model_with_kind(0, "ep-20260101-custom", Some(crate::imagegen::KIND)).unwrap();
        assert!(s.model(&ep_draw).unwrap().1.draws());
        let ep_chat = s.add_model_with_kind(0, "gpt-image-like-chat", Some("")).unwrap();
        assert!(s.model(&ep_chat).unwrap().1.speaks());
        s.set_model_kind(typesafe, 0, "");
        assert_eq!((s.tasks.screen.as_str(), s.profile_for(Task::Screen).map(|p| p.judges())), (jev.as_str(), Some(false)));
        s.set_model_kind(typesafe, 0, crate::imagegen::KIND);
        assert_eq!((s.tasks.screen.as_str(), s.profile_for(Task::Screen).map(|p| p.model)), ("", Some("deepseek-flash".into())));
    }

    #[test]
    fn who_the_databases_are_told() {
        for good in ["", "  ", "me@uni.example", " first.last+lab@mail.sub.ac.cn "] { assert_eq!(email_problem(good), None, "{good}") }
        for bad in ["me", "me@", "@uni.example", "me@uni", "me@uni.", "me@@uni.example", "me @uni.example", "me@uni..example"] { assert!(email_problem(bad).is_some(), "{bad}") }
        let none = |_: &str| None;
        let from_env = |name: &str| (name == "NCBI_API_KEY").then(|| " envkey ".to_string());
        // Old settings files have neither field; an address half typed is not sent.
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.contact_from(&none), crate::sources::Contact::default());
        settings.contact_email = "me@uni".into();
        assert_eq!(settings.contact_from(&from_env), crate::sources::Contact { email: String::new(), ncbi_key: "envkey".into() });
        // The key set here goes before the environment's.
        (settings.contact_email, settings.ncbi_api_key) = (" me@uni.example ".into(), " mine ".into());
        assert_eq!(settings.contact_from(&from_env), crate::sources::Contact { email: "me@uni.example".into(), ncbi_key: "mine".into() });
        let kept: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(serde_json::to_string(&settings).unwrap().contains(r#""contactEmail":" me@uni.example ""#) && kept == settings);
    }

    #[test]
    fn proxy_addresses() {
        for good in ["", "  ", "http://127.0.0.1:7890", "HTTPS://proxy.example", "socks5://user:pass@10.0.0.1:1080", "socks5h://localhost:1080/", "127.0.0.1:7890", "user:pass@proxy.example:8080", "proxy"] {
            assert_eq!(proxy_problem(good, false), None, "{good}");
        }
        // A scheme's name alone, or half of `://`, is an address still being typed.
        for bad in ["ftp://x", "http://", "http://:8080", "http://a b:1", "a b:1", "direct", "socks5", "socks5:", "http:/", "HTTP"] {
            assert!(proxy_problem(bad, false).is_some(), "{bad}");
        }
        assert_eq!(proxy_problem(" Direct ", true), None);
        // Written the way proxy tools show it, it is an HTTP proxy.
        assert_eq!(proxy_address(" 127.0.0.1:7890 "), "http://127.0.0.1:7890");
        for kept in ["", "direct", "socks5://127.0.0.1:1080", "http://h:1", "http:/"] { assert_eq!(proxy_address(kept), kept) }
    }

    #[test]
    fn the_proxy_in_force() {
        let mut settings = Settings { proxy: " 127.0.0.1:7890 ".into(), ..Default::default() };
        assert_eq!(settings.global_proxy(), "http://127.0.0.1:7890");
        // Switched off, the address stays and is not used; an old file has no switch and uses it.
        settings.proxy_off = true;
        assert_eq!(settings.global_proxy(), "");
        let kept: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(kept.proxy_off && kept.proxy == settings.proxy);
        let old: Settings = serde_json::from_str(r#"{"proxy":"socks5://127.0.0.1:1080"}"#).unwrap();
        assert_eq!((old.proxy_off, old.global_proxy().as_str()), (false, "socks5://127.0.0.1:1080"));
        // One that cannot be an address is not handed on.
        assert_eq!(Settings { proxy: "ftp://x".into(), ..Default::default() }.global_proxy(), "");
        // The environment's: the first variable that holds an address, in the order they are tried.
        let env = |name: &str| match name { "ALL_PROXY" => Some(" ".to_string()), "https_proxy" => Some("http://127.0.0.1:1082".to_string()), "HTTP_PROXY" => Some("http://other:1".to_string()), _ => None };
        assert_eq!(env_proxy_from(&env), Some("https_proxy"));
        assert_eq!(env_proxy_from(&|_| None), None);
    }

    #[test]
    fn days_of_use_are_counted_once_each_until_the_star_is_answered() {
        let mut settings = Settings::default();
        assert!(note_use(&mut settings, "2026-11-18"));
        // The same day again is not a second day.
        assert!(!note_use(&mut settings, "2026-11-18"));
        assert_eq!((settings.days_used, settings.last_used_day.as_str()), (1, "2026-11-18"));
        for day in ["2026-11-19", "2026-11-20", "2026-11-21"] {
            assert!(note_use(&mut settings, day));
            assert!(!star_due(&settings));
        }
        assert!(note_use(&mut settings, "2026-11-22"));
        assert_eq!(settings.days_used, STAR_AFTER_DAYS);
        assert!(star_due(&settings));
        // Answered either way, it is never due again and the days are no longer counted.
        settings.star_answered = true;
        assert!(!star_due(&settings));
        assert!(!note_use(&mut settings, "2026-11-23"));
        settings.days_used = 50;
        assert!(!star_due(&settings));
    }

    #[test]
    fn the_note_of_the_guide_comes_once_a_version_until_turned_off() {
        let mut settings = Settings::default();
        // A first start, and an old settings file, have never put it away.
        assert!(guide_hint_due(&settings, "0.9.0"));
        settings.guide_hint_seen = "0.9.0".into();
        assert!(!guide_hint_due(&settings, "0.9.0"));
        // The next version installed brings it again.
        assert!(guide_hint_due(&settings, "0.9.1"));
        // 不再提示 holds for every version after.
        settings.guide_hint_off = true;
        assert!(!guide_hint_due(&settings, "0.9.1"));
        assert!(!guide_hint_due(&settings, "1.0.0"));
    }

    #[test]
    fn an_old_settings_file_reads_without_the_days_of_use() {
        let dir = std::env::temp_dir().join(format!("wisp-star-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"dataDir": "", "fontSize": 14, "keepRunning": false}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!((settings.days_used, settings.last_used_day.as_str(), settings.star_answered, settings.keep_running), (0, "", false, false));
        assert!(!star_due(&settings));
        // What is written is read back.
        settings.days_used = 7;
        settings.last_used_day = "2026-11-22".into();
        settings.star_answered = true;
        settings.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""daysUsed": 7"#) && text.contains(r#""lastUsedDay": "2026-11-22""#) && text.contains(r#""starAnswered": true"#), "{text}");
        let again = Settings::load(&path).unwrap();
        assert_eq!((again.days_used, again.last_used_day.as_str(), again.star_answered), (7, "2026-11-22", true));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn work_animation_defaults_round_trips_and_resets() {
        let dir = std::env::temp_dir().join(format!("wisp-anim-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"dataDir": ""}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert!(settings.work_animation && settings.pet_talk);
        settings.work_animation = false;
        settings.pet_talk = false;
        settings.save(&path).unwrap();
        let reloaded = Settings::load(&path).unwrap();
        assert!(!reloaded.work_animation && !reloaded.pet_talk);
        settings.reset_appearance();
        assert!(settings.work_animation && settings.pet_talk);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn long_text_folds_by_default_round_trips_and_resets() {
        let dir = std::env::temp_dir().join(format!("wisp-fold-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        // A settings file of a build before the setting: folded, as a new install is.
        std::fs::write(&path, r#"{"dataDir": ""}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert!(settings.fold_long);
        settings.fold_long = false;
        settings.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(r#""foldLong": false"#));
        assert!(!Settings::load(&path).unwrap().fold_long);
        settings.reset_appearance();
        assert!(settings.fold_long);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn chat_effort_defaults_persists_and_overrides_in_order() {
        let mut settings = Settings::default();
        assert_eq!((settings.chat_effort.as_str(), settings.default_chat_effort().as_str()), ("", ""));
        assert_eq!(settings.chat_profile(None).effort, "");

        // An older settings file without `chatEffort` keeps the default; an unknown value is tidied away.
        let dir = std::env::temp_dir().join(format!("wisp-effort-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"dataDir": "", "chatEffort": "turbo"}"#).unwrap();
        let mut loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.chat_effort, "");

        // Valid `chatEffort` persists across save/load.
        loaded.chat_effort = "medium".into();
        loaded.save(&path).unwrap();
        let reloaded = Settings::load(&path).unwrap();
        assert_eq!(reloaded.chat_effort, "medium");

        // Precedence: per-conversation override > settings.chat_effort > model.effort.
        settings.providers[0].models[0].effort = "low".into();
        assert_eq!(settings.default_chat_effort(), "low");
        assert_eq!(settings.chat_profile(None).effort, "low");
        assert_eq!(settings.chat_profile(Some("high")).effort, "high");
        assert_eq!(settings.chat_profile(Some("")).effort, "");
        assert_eq!(settings.chat_profile(Some("turbo")).effort, "low");

        settings.chat_effort = "medium".into();
        assert_eq!(settings.default_chat_effort(), "medium");
        assert_eq!(settings.chat_profile(None).effort, "medium");
        assert_eq!(settings.chat_profile(Some("off")).effort, "off");
        assert_eq!(settings.chat_profile(Some("")).effort, "");
        assert_eq!(settings.chat_profile(Some("turbo")).effort, "medium");
        std::fs::remove_dir_all(&dir).ok();
    }
}
