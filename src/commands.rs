//! Every click is a `Cmd`: an element sends one (`Workspace::on`), a key ends in one (`shortcut`), and
//! `Workspace::run` is the one place that says what each does. A new feature usually means a variant here,
//! its arm in `run`, and the element that emits it.

use crate::app::{Choose, Library, Page, Pick, Side, Tab, Talk, Workspace};
use crate::chat_state::{ChatItem, Consent, Picture};
use crate::listening::podcast_files;
use crate::manuscripts::ManuscriptExport;
use crate::modal::Modal;
use crate::screen_run::ScreenMode;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::pdf::{PdfView, Split, Zoom, ZoomTo};
use crate::settings::{AiTab, SettingsPage, UpdateState};
use crate::shortcuts::Dismiss;
use crate::theme;
use gpui::*;
use std::path::PathBuf;
use wisp_core::ai::{self, Protocol};
use wisp_core::filter::{self, Filters, View};
use wisp_core::libraries;
use wisp_core::model::*;
use wisp_core::settings::{Language, Session, Task, session_file};
use wisp_core::store::SavedSearch;
use wisp_core::{complete, time, zotero};

#[derive(Clone, Debug, PartialEq)]
pub enum FilterKey {
    Tag,
    Year,
    /// The journal's impact factor, a span (`Filters::impact`).
    Impact,
    /// The journal's zone in the partition the 分区 column shows (`Filters::zone`).
    Zone,
    Reading,
    Screening,
    Fulltext,
    Source,
    Preprint,
    /// Retracted, or under an expression of concern (`Filters::notice`).
    Notice,
    Field(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExportKind {
    Bibtex,
    /// EndNote XML, which EndNote imports: its own `.enl` is a database only EndNote writes (`export::endnote_xml`).
    EndNote,
    Csv,
}

impl ExportKind {
    pub fn extension(self) -> &'static str {
        match self { ExportKind::Bibtex => "bib", ExportKind::EndNote => "xml", ExportKind::Csv => "csv" }
    }
}

/// What a person does to a review's record from the conversation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReviewDo {
    Requirements,
    ConfirmRequirements,
    /// The framework drawn from the reviews already published, which the outline is built against.
    Framework,
    ConfirmFramework,
    /// On to the outline without one.
    SkipFramework,
    Outline,
    ConfirmOutline,
    /// Keep a text as a section; its citations become rows of evidence.
    Section,
    Checks,
    Complete,
}

/// A text of a review's record that can be changed by hand.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewText {
    Requirements,
    Framework,
    Outline,
    /// The free notes on the evidence.
    Notes,
    Checks,
    /// A section, by its name.
    Section(String),
}

/// The scope of the library's next conversation, as the panel over it changes it: a paper kept to
/// (dragged into the conversation, or its plus clicked), let go again, all let go, the panel's search emptied.
#[derive(Clone, Debug, PartialEq)]
pub enum ScopeDo {
    Pin(String),
    Unpin(String),
    UnpinAll,
    ClearFind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    // Home
    OpenLibrary(String),
    /// A library's card was dragged onto another's (moved, onto): it takes that place on the home page.
    MoveLibrary(String, String),
    /// The home page's libraries as rows (true) or as cards: the switch over them, kept in the settings.
    HomeList(bool),
    NewLibrary,
    EditLibrary(String),
    AskRemoveLibrary(String),
    RemoveLibrary(String),
    /// The whole library as a `.wispstudy` file, with its PDFs and other attachments or without.
    ExportLibrary(String, bool),
    /// A `.wispstudy` file from another Wisp Study, taken in as a new library.
    ImportLibrary,
    GoHome,
    /// The home page's assistant and the conversations not yet made libraries (`draft.rs`).
    Draft(crate::draft::Do),
    /// 探索: the canvas beside the conversation (`explore.rs`).
    Explore(crate::explore::Do),
    /// 审稿: the review beside the conversation (`referee.rs`).
    Referee(crate::referee::Do),
    /// 核查: the check of a paper's data beside the conversation (`audit.rs`).
    Audit(crate::audit::Do),
    RevealFolder,
    OpenUrl(String),
    /// The home page's invitation to star the project, answered: true opens the project's page first; either way it is not made again.
    AnswerStar(bool),
    /// 新手引导: begun, moved on, or closed, and the note in the corner that says where it is (`tour.rs`).
    Tour(crate::tour::Do),
    /// A setting found by 设置's search, taken: its page opens and its row is marked (`settings_find.rs`).
    SeekSetting(crate::settings_find::Entry),
    /// 设置's search emptied by its ×: the pages come back.
    ClearSettingsFind,
    /// 铃铛 on the home page: its list, and a row of it (`bell.rs`).
    Bell(crate::bell::Do),
    /// 教程: the book beside the bell, and the tutorials it opens (`tutorial.rs`).
    Tutorial(crate::tutorial::Do),
    /// 收藏 of every library: the star beside the book, and the page it opens (`collected.rs`).
    Collected(crate::collected::Do),
    /// 写作 from the home page: the pen beside the star, the manuscripts it lists, and binding one to a library (`written.rs`).
    Written(crate::written::Do),
    /// PDF 模式 from the home page: files put together, their pages taken out of, turned, moved and saved (`pdf_mode.rs`).
    PdfMode(crate::pdf_mode::Do),
    /// 默认 PDF 阅读器's button in 设置 › 通用 (`default_reader.rs`).
    BecomeDefaultReader,
    /// 所有对话: every conversation of the home side and of the libraries, on a page of its own (`talks.rs`).
    Talks(crate::talks::Do),
    /// 写作模板: 设置 › 写作's list and 新建稿件's dialog (`templates.rs`).
    Template(crate::templates::Do),
    /// The line that offers a contact email where a search starts (`Workspace::contact_hint`), closed for good.
    DismissContactHint,
    NoteOpen(Option<Talk>, bool),
    NotePick(usize),
    NoteDestination(bool),
    NotePreview,
    NoteSave(bool),
    NoteResolve(bool),
    // Settings
    OpenSettings(SettingsPage),
    CloseSettings,
    PickDataDir,
    ResetDataDir,
    RevealDataDir,
    /// Open a folder in the system's file manager (存储空间).
    RevealDir(PathBuf),
    /// A file shown in its folder by the system's file manager: one just exported, a long paste kept as a file.
    RevealPath(PathBuf),
    /// Measure the data folder again on 设置 › 存储空间.
    MeasureStorage,
    /// Show or fold one library's parts on 存储空间, by id (`drafts` for the conversations not made libraries).
    StorageLibrary(String),
    /// Put a removed library from `removed/` back under the data folder (存储空间).
    RestoreRemovedLibrary(String),
    /// Ask before permanently deleting a removed library from `removed/` (存储空间).
    AskPurgeRemovedLibrary(String),
    /// Permanently delete a removed library from `removed/` (存储空间).
    PurgeRemovedLibrary(String),
    ToggleAutoUpdate,
    ToggleAutoDownload,
    ToggleRestoreSession,
    ToggleKeepRunning,
    CheckUpdate,
    DownloadUpdate,
    InstallUpdate,
    SetAppearance(String),
    SetLanguage(Language),
    SetDensity(String),
    /// Which partition the 分区 column shows (`journals::ZONES`).
    SetJournalZone(String),
    /// 设置 › 网络's switch: the proxy kept is used, or left aside.
    ToggleProxy,
    /// 设置 › 网络's 测试: one request the way requests now go.
    TestReach,
    /// 设置 › AI › 任务 › 网页搜索: an engine's key, `websearch::AUTO` or `websearch::OFF`.
    SetWebSearchEngine(String),
    /// 设置 › AI › 任务 › 文字识别: an engine's key, `ocr::AUTO` or `ocr::OFF`.
    SetOcrEngine(String),
    /// 设置 › AI › 任务 › 语音输入: an engine's key, `asr::AUTO` or `asr::OFF`.
    SetAsrEngine(String),
    /// Start or stop recording speech for a chat input box, or cancel active recording.
    VoiceToggle(crate::app::Place),
    VoiceCancel,
    /// The voice 朗读 reads in, a key of `speech::VOICES`.
    SetSpeechVoice(String),
    /// The Latin or the Chinese interface font; empty is the platform's own.
    SetFontFamily(crate::settings::FontSlot, String),
    SetFontSize(f32),
    ResetTypography,
    SetLineSpacing(wisp_core::settings::Spacing),
    SetParagraphSpacing(wisp_core::settings::Spacing),
    SetTextWidth(wisp_core::settings::TextWidth),
    ResetReadingAppearance,
    ToggleHighContrast,
    ToggleWorkAnimation,
    /// 设置 › 外观 › 小人说话: whether the researcher on a conversation's box says a line while nothing is asked.
    TogglePetTalk,
    /// A click on the researcher on a conversation's box: its next line now (`reflect::Pet::poke`).
    Pet(Talk),
    /// 小游戏, from a double click on the researcher (`play.rs`).
    Play(crate::play::Do),
    /// 设置 › 外观: long abstracts and notes in 信息 start folded, or whole (`Settings::fold_long`).
    ToggleFoldLong,
    ResetAppearance,
    RecordShortcut(String),
    ClearShortcut(String),
    ResetShortcut(String),
    ResetShortcuts,
    /// 设置 › AI on one of its tabs.
    AiTab(AiTab),
    PickProtocol(Protocol),
    /// Show another provider's settings on 设置 › AI › 模型.
    SelectProvider(usize),
    /// Ask again what the account of the provider on show holds.
    ReadBalance,
    /// 设置 › AI › 模型: ask the n-th model of the provider on show one short question (`wisp_net::test_model`).
    TestModel(usize),
    /// 设置 › AI › 模型: ask the candidate model typed in `new_model` one short question before adding it.
    TestNewModel,
    /// One more provider, from a `provider::Preset` key; empty is a service set up by hand.
    AddProvider(String),
    AskRemoveProvider(usize),
    RemoveProvider(usize),
    /// One more model of the provider on show, from what its field holds (once tested, or directly when it draws).
    AddModel,
    /// Choose the kind of the candidate model to add (`None` guesses from its name).
    SetNewModelKind(Option<String>),
    RemoveModel(usize),
    /// How hard the n-th model of the provider on show thinks, a key of `ai::EFFORTS`.
    SetEffort(usize, String),
    /// Default thinking effort for chat conversations (设置 › AI › 任务 › 助手), a key of `ai::EFFORTS`.
    SetDefaultChatEffort(String),
    /// Per-conversation thinking effort for a chat box, a key of `ai::EFFORTS`.
    SetChatEffort(crate::app::Place, String),
    /// How many tokens the n-th model of the provider on show takes in; 0 leaves it to its name.
    SetModelContext(usize, usize),
    /// The same for the model with this id, from a conversation's ring.
    SetContextOf(String, usize),
    /// What kind the n-th model of the provider on show is: one that answers in words (empty), draws, or judges.
    SetModelKind(usize, String),
    /// How the n-th model of the provider on show is asked for a picture, a key of `imagegen::INTERFACES`.
    SetModelInterface(usize, String),
    /// Bind a task to a profile id; an empty id follows the default.
    SetTaskModel(Task, String),
    SetScreenWorkers(usize),
    SetTranslateWorkers(usize),
    ResetTranslationPrompt,
    /// One more slash command of the person's own, on 设置 › 命令.
    AddCommand,
    /// Show or fold up the fields of the n-th.
    SelectCommand(usize),
    AskRemoveCommand(usize),
    /// 设置 › 自定义: the connectors and the skills (`custom.rs`).
    Custom(crate::custom::Do),
    /// 设置 › 通用 › MCP 服务 (`mcp_server.rs`).
    Mcp(crate::mcp_server::Do),
    RemoveCommand(usize),
    // Collect
    AddById,
    AddManual,
    ImportReferences,
    ImportZotero,
    PickZotero,
    /// One library of the Zotero database chosen to import (`zotero::Library::id`), or `None`: all of them.
    ChooseZoteroLibrary(Option<i64>),
    /// A collection of the Zotero database ticked or unticked (`zotero::Collection::id`).
    ChooseZoteroCollection(i64),
    ShowZotero,
    ImportPdfs,
    ImportFolder,
    /// Show what came of each file of the last import.
    ShowImport,
    /// Put the report of the last import away.
    CloseImport,
    /// List the papers whose PDF gave no text.
    ShowTextless,
    /// Open a paper named in the import's report.
    OpenImported(String),
    /// Look for the open full text of one paper, or of every paper of the current list that has no PDF.
    FindPdfs(Option<String>),
    /// The PDFs other libraries hold of papers without one here (`elsewhere.rs`).
    Elsewhere(crate::elsewhere::Do),
    StopFetch,
    ShowFetch,
    CloseFetch,
    // The list
    SetView(View),
    SetPage(Page),
    /// `FilterKey::Tag` with a tag is a plain click on it (`Filters::click_tag`); empty lets every tag choice go.
    SetFilter(FilterKey, String),
    /// 自定义区间…: the two ends of a filter by year or by impact factor, typed (`Modal::Range`).
    FilterRange(FilterKey),
    /// A click on a tag in the sidebar; true with ⌘ / Ctrl held, to add it to the chosen tags or take it out.
    ClickTag(String, bool),
    /// Exclude a tag, or let an excluded one go (⌥ / Alt-click, the tag's menu).
    ExcludeTag(String),
    /// A click on the arrow of a parent in the sidebar's tree of tags: the branch (by its `filter::branch_key`) unfolded or folded.
    FoldTag(String),
    /// The × of the sidebar's tag search: it is emptied and has the keyboard.
    FindTag,
    /// The order and look of the sidebar's tags, and their fold (`tag_list.rs`).
    TagList(crate::tag_list::Do),
    ClearFilters,
    SetSort(String),
    Select(String),
    /// What is done with several papers marked in the list (`src/context.rs`): a new conversation about
    /// them alone, starred or not, a reading status, 管理标签 (the dialog), their open full texts
    /// looked for, moved to the trash (after asking).
    AskPapers(Vec<String>),
    StarPapers(Vec<String>, bool),
    ReadPapers(Vec<String>, String),
    TagPapers(Vec<String>),
    /// 给这 N 篇加标签: that dialog for every paper the search and the filters left in the list (`tagging.rs`).
    TagShown,
    /// A tag the library has, clicked under a box of tags (管理标签's, a paper's own 标签 field): it joins what is written there.
    OfferTag(String),
    /// A tag taken off the one paper that holds it, from its menu in the detail panel: the paper, the tag.
    DropTag(String, String),
    /// What is done in 管理标签 (`tag_form.rs`).
    TagForm(crate::tag_form::Do),
    /// The toast's 撤销 after tags were put on several papers or taken off them.
    UndoTagging(wisp_core::organise::Tagged),
    FindPdfsOf(Vec<String>),
    AskTrashPapers(Vec<String>),
    /// 移到文献库 and 复制到文献库: the dialog for one paper or several marked ones, a library chosen in it, and the
    /// move or the copy, a paper that library holds already appended to or overwritten (`transfer.rs`).
    AskMovePapers(Vec<String>),
    AskCopyPapers(Vec<String>),
    ChooseMoveTarget(String),
    MovePapers(Vec<String>, String, wisp_core::transfer::Held),
    CopyPapers(Vec<String>, String, wisp_core::transfer::Held),
    /// 打开 on the toast of one paper moved: the library it went to, opened on it at the tab it was shown at, read
    /// when it was being read.
    OpenMoved(String, String, Tab, bool),
    /// 归入已有文献: the dialog for the papers whose files are to go under another, the paper chosen in it, the
    /// filing, and the way back while its toast is up (`filing.rs`).
    AskFileInto(Vec<String>),
    ChooseFileTarget(String),
    FileInto(Vec<String>, String),
    UndoFiling(Vec<String>),
    /// The files of a paper shown under its row of the list, or put away again.
    UnfoldFiles(String),
    TrashPapers(Vec<String>),
    /// Open a paper on one page of the detail panel.
    OpenPaper(String, Tab),
    CloseDetail,
    ToggleStar(String),
    Export(ExportKind),
    // One paper
    SetReading(String, String),
    SetScreening(String, String),
    EditPaper(String),
    TrashPaper(String),
    RestorePaper(String),
    AskDeletePaper(String),
    DeletePaper(String),
    /// Every paper in the trash back in the library.
    RestoreAll,
    /// 回收站多选: every paper of the trash chosen or none (全选 / 取消全选); the chosen ones restored,
    /// or deleted for good after asking.
    ChooseAllTrash(bool),
    RestorePapers(Vec<String>),
    AskDeletePapers(Vec<String>),
    DeletePapers(Vec<String>),
    /// 清空回收站: the dialog that asks for the phrase, and the deletion it leads to.
    AskEmptyTrash,
    EmptyTrash,
    OpenLink(String),
    AttachPdf(String),
    OpenFile(String),
    /// Show a stored file in the file manager.
    RevealFile(String),
    RemoveFile(String),
    /// 换成另一个文件…: a file picked to take this one's place (#359, `Workspace::pick_swap`).
    SwapFile(String),
    /// 添加备注… / 编辑备注…: the dialog of what the person notes about a file (#359).
    EditFileNote(String),
    /// Try once more to get the text of a stored file.
    RereadFile(String),
    /// Make a stored PDF smaller: its pictures written anew (#242).
    CompressFile(String),
    /// Save a copy of a stored PDF with its reading marks written in as PDF annotations (#273), where the person picks.
    ExportMarkedPdf(String),
    /// Have a model that sees pictures read the pages of a file that gave no text.
    ReadPages(String),
    SetTab(Tab),
    ToggleWide,
    /// Reading mode: the selected paper has the whole window, or the library is back around it.
    ToggleReading,
    /// Reading mode at the PDF: a panel at an edge called or put away, the way through the paper (`immersed.rs`).
    Immersed(crate::immersed::Do),
    /// 收进文献库, of a PDF read from outside (shelve.rs).
    Shelve(crate::shelve::Do),
    /// 核对撤稿 and what comes of it (`retractions.rs`).
    Retractions(crate::retractions::Do),
    /// Put the library's sidebar away, or bring it back.
    ToggleSidebar,
    /// Draw the pages of the PDF on show larger, smaller, or at a given size.
    PdfZoom(ZoomTo),
    /// The page read in the PDF on show a quarter turn clockwise (旋转, #460).
    PdfTurn,
    /// The page count on the PDF's bar: a page typed is gone to (`Modal::PdfPage`).
    AskPdfPage,
    /// 自定义缩放… of the zoom's menu: a percentage typed is drawn at (`Modal::PdfZoom`).
    AskPdfZoom,
    /// 页面总览 of the PDF on show, on or off: all its pages small, to go to one.
    PdfOverview,
    /// The find bar of the PDF on show: opened with the keyboard in it, or put away.
    PdfFind(bool),
    /// 下一页 beside the pages of the PDF on show, on or off: a column more, a page on (两页并排).
    PdfNext,
    /// Show the PDF on show twice, each half scrolled on its own, or once again.
    PdfSplit(Split),
    /// Show a file of the paper (its id) in the other half of the viewer; the file worked in is the viewer split on itself.
    PdfBeside(String),
    /// Keep this paper in a pane of its own beside the paper on show (#194), / let it go again.
    PanePaper(String),
    ClosePane(String),
    /// 留在旁边: the paper on show stays in a pane beside when another is chosen, / it does not after all.
    KeepPane,
    /// A paper kept beside becomes the paper on show, in the pane where it is (`Workspace::work_in_pane`).
    WorkInPane(String),
    /// Read this paper in a window of its own (#194).
    PaperWindow(String),
    /// 版面: one chosen, the window kept as one, those kept looked over (`layouts.rs`).
    Layout(crate::layouts::Do),
    /// Cut a piece out of a page as a picture for a question, or stop doing so.
    PdfCut,
    /// 图片 on the PDF's bar: the column of the file's figures beside the pages, or away again (`pdf_figures.rs`).
    PdfFigures,
    /// Read the file on show aloud from the page in view; while it is read, pause or go on.
    ReadAloud,
    /// 播客: the podcast of the paper on show. While it plays, pause or go on; else the one kept (from
    /// where it was left), and only when there is none two hosts talk the paper over anew.
    Podcast,
    /// Make the podcast of the paper on show (or of the one heard) anew, after `AskNewPodcast` asked.
    NewPodcast,
    AskNewPodcast,
    /// Pause what is read aloud or talked over, or go on.
    PauseReading,
    /// Play 朗读 and 播客 at the speed of `playback::SPEEDS` at this index, from now on.
    PlaySpeed(usize),
    /// Stop what is read aloud or talked over, wherever it is of.
    StopReading,
    /// Save a copy of the podcast kept for a paper (its id): its sound (true) or its script.
    SavePodcast(String, bool),
    /// Play a kept podcast again, by its sound's attachment, from where it was left (while it plays, pause or go on).
    PlayPodcast(String),
    /// 朗读 and 播客 have no voice yet: 设置 › AI on the DeepSeek service, added when there is none, for its key.
    SetUpSpeech,
    /// Draw boxes or place sticky notes on the pages, or go back to selecting text.
    PdfTool(crate::pdf::Tool),
    /// Show this file of the selected paper in the viewer (its main text or an attachment).
    ReadFile(String),
    /// Add files to a paper as its main text (`fulltext`) or as attachments (`supplement`).
    AttachAs(String, &'static str),
    /// Show the paper's PDF to the right of its conversation, or put it away.
    BesidePdf(bool),
    /// The paper's PDF and its conversation change places (`Settings::pdf_first`).
    SwapPanes,
    /// The PDF's tools float at the page's right edge, or stand in its toolbar (`Settings::pdf_tools_floating`).
    FloatPdfTools(bool),
    /// 分屏 自由 or 固定 (`Settings::pdf_split_free`, #245): halves of any width, each zoomed on its own, or of one size zoomed together.
    PdfSplitFree(bool),
    /// 导图 on the PDF's bar: the paper's mind map as a column of the reader, or that column put away.
    PdfMap,
    /// Out of the layout for asking about a paper: the tab it was come to from, with the library around it.
    LeaveAsk,
    /// The paper's conversation floats over its PDF, or stands beside it (`Settings::floating`).
    FloatChat(bool),
    /// Fold the floating conversation into its button, or open it again.
    FoldChat(bool),
    /// A long section of the paper on show's 信息 opened or folded, for that paper (`folds.rs`).
    ToggleFold(crate::app::Fold),
    /// Show the selected paper's title and abstract translated, or stop showing it.
    ToggleTranslation,
    RetryTranslation,
    TranslatePapers(Vec<String>, wisp_core::translation::Field),
    StopBatchTranslation,
    DismissBatchTranslation,
    /// 译文 on the pages themselves (原地替换), or on a second copy of them beside or under the pages (对照): `Settings::facing_in_place`.
    FacingPlace(bool),
    /// Show the pages again beside themselves with their paragraphs translated in place, or put that away (`src/facing.rs`).
    ToggleFacing,
    /// Translate the paragraphs not translated yet; this is also how a run stopped halfway goes on.
    FacingRun,
    /// Translate the paper kept beside (its id), as 翻译全文 does the paper on show.
    FacingRunPane(String),
    FacingStop,
    /// The translation of a file (its resource id) kept as a file of its own: Word, else Markdown.
    SaveFacing(String, bool),
    // Custom fields
    ManageFields,
    EditField(String),
    DeleteField(String),
    MoveField(String, i32),
    ToggleFieldInTable(String),
    /// Show or put away a column of the paper table that is not a custom field's.
    ToggleColumn(String),
    /// The columns of the paper table get back the widths they come with.
    ResetColumnWidths,
    AddPreset,
    // Questions
    Ask(Talk),
    /// Ask one of the suggested questions.
    Suggest(Talk, String),
    /// The assistant's card under its answer (`Chat::offer`): press its n-th button, or put it away (`None`).
    Offer(Talk, Option<usize>),
    /// Leave a slash command in the assistant's box, for its words to follow.
    StartCommand(&'static str),
    NewChat(Talk),
    /// Stop the answer being given.
    StopChat(Talk),
    /// 立刻发送 on a question that waits over the box (`Chat::queued`, by its id): the answer under way is stopped and it is asked at once.
    SendNow(Talk, u64),
    /// 撤回 on a question that waits: it leaves the queue and is in the box again.
    Unqueue(Talk, u64),
    /// Show the past conversations, or go back to the one in hand.
    ToggleHistory(Talk),
    /// Take up a past conversation again.
    OpenChat(Talk, String),
    /// The same, standing at the thing said (by its place among the conversation's items) a search found the words in.
    OpenChatAt(Talk, String, usize),
    AskRemoveChat(Talk, String),
    RemoveChat(Talk, String),
    /// 历史 lists every conversation of the library (true) or only those of this place: the library's, the paper's.
    HistoryAll(Talk, bool),
    /// Empty the search over 历史.
    ClearHistoryFind(Talk),
    /// The dialog that gives a conversation of 历史 a name of the person's.
    AskRenameChat(Talk, String),
    /// Take the n-th of the slash commands on offer.
    PickSlash(crate::mention::Place, usize),
    /// Take the n-th of what the `@` being typed in a box is offered (`mention.rs`).
    PickMention(crate::mention::Place, usize),
    /// A paper of the panel over the library's conversation dropped on it, or taken with its plus, after the first
    /// question: its mention at the box's caret (`Workspace::mention_paper`).
    MentionPaper(Talk, String),
    /// A tag's mention clicked in a sent question: the list of its papers.
    MentionTag(String),
    /// A section's mention clicked in a sent question: 写作 there (manuscript id, section id).
    MentionSection(String, String),
    /// A figure's mention clicked in a sent question (its token's value): the figure in the paper's PDF.
    MentionFigure(String),
    /// Choose pictures to go with the next question.
    AttachImages(Talk),
    RemoveAttachment(Talk, usize),
    /// Let go of a Word file that was to go with the next question.
    RemoveDocument(Talk, usize),
    /// Convert a very-long pasted file chip back to full inline text inside the composer box.
    PasteToText(crate::mention::Place, String),
    /// Remove a very-long pasted file chip from the composer box.
    RemovePaste(crate::mention::Place, String),
    /// Expand or collapse the inline preview of a pending pasted text over the composer box.
    TogglePastePreview(crate::mention::Place, String),
    /// Expand or collapse a moderately long user message bubble in the conversation.
    ToggleMessage(Talk, usize),
    /// Expand or collapse a pasted local text file card in a sent message (message index, file index).
    TogglePastedFile(Talk, usize, usize),
    /// Take a passage quoted for the next question away again.
    RemoveQuote(Talk, usize),
    /// A passage of the manuscript quoted for the next question is taken back.
    RemovePassage(Talk, usize),
    /// The person's answer to the assistant wanting to change the library.
    AnswerTools(Talk, Consent),
    /// Unfold or fold the tool calls that start at this place in the conversation.
    ToggleTools(Talk, usize),
    /// Show or put away the summary a compacted conversation goes on from.
    ToggleCompacted(Talk),
    CopyText(String),
    /// The diagram of this Mermaid source, to the clipboard as a picture on white.
    CopyDiagram(String),
    /// Open a conversation picture at full size in a preview modal.
    PreviewImage(std::sync::Arc<Image>),
    /// Copy a conversation picture to the clipboard.
    CopyImage(std::sync::Arc<Image>),
    /// 撤回: the question at this place in the conversation and all after it are taken back; its words and pictures return to the box.
    Retract(Talk, usize),
    /// 重新回答: the answer that ends at this place is asked for again, from the question before it.
    Regenerate(Talk, usize),
    /// 从这里分支: a new conversation of what was said up to the end of the answer at this place; the one it came from stays in the history.
    Fork(Talk, usize),
    /// Put back what the last 撤回 took away.
    Unretract(Talk),
    /// Save an answer and its source labels to a new manuscript, at the person's request.
    AnswerToManuscript(String, String),
    /// Add this text (an answer, or what is selected in one) at the end of a section of the manuscript.
    InsertInto(String, String),
    /// Start the review record of the conversation with the library (`src/chat.rs`; `/review` does it by itself).
    StartReview,
    ReviewToManuscript,
    /// The review's record in place of the conversation, or the conversation again.
    ToggleReview,
    /// A step of the review with the text it takes (an answer, or what is selected in one; empty for a confirmation).
    Review(ReviewDo, String),
    /// The dialog that changes a text of the review's record.
    EditReviewText(ReviewText),
    AskRemoveReviewSection(String),
    RemoveReviewSection(String),
    /// The dialog for a claim and its source: a row of the record (its id), or a new one for this claim.
    EditReviewEvidence(Option<String>, String),
    PickEvidencePaper(String),
    PickEvidenceSource(String),
    PickEvidenceSection(String),
    /// The person's judgment of a row of evidence; the one it has already takes it back.
    JudgeReviewEvidence(String, wisp_core::review::EvidenceJudgment),
    AskRemoveReviewEvidence(String),
    RemoveReviewEvidence(String),
    /// Copy what is selected in a text of the window that is not an answer (`src/select.rs`).
    CopySelected,
    /// A tag of the library under another name (the dialog), or taken off every paper (after asking).
    RenameTag(String),
    AskRemoveTag(String),
    RemoveTag(String),
    /// The pointer over the text of an answer (by its place in the conversation): selecting it.
    PickText(Talk, usize, crate::markdown::Pointer, crate::markdown::Place),
    /// Copy what is selected in an answer; or put it into the question box as a quotation.
    CopyPicked(Talk),
    QuotePicked(Talk),
    /// Make a note of the selected paper out of an answer about it: the question, and the answer.
    AnswerToNote(String, String),
    /// Show or put away the panel of the papers the library's questions are put to.
    ToggleMaterials,
    /// What that panel does to the scope of the next conversation (`ScopeDo`).
    Scope(ScopeDo),
    /// Show every source of an answer (by its place in the conversation), or the first few again.
    ToggleSources(Talk, usize),
    /// Open a paper; with a page, its PDF there; with a quoted sentence too, that sentence highlighted.
    GotoSource(String, Option<usize>, String),
    /// The same in one file of the paper: an attachment by its id, or (`None`) the main text.
    GotoFile(String, Option<String>, Option<usize>, String),
    /// The same for a citation as an answer writes it: the label of a conversation, an attachment's number, a page, a quotation.
    GotoCited(Talk, String, Option<usize>, Option<usize>, String),
    // Searches and imports
    NewSearch,
    EditSearch(String),
    AskRemoveSearch(String),
    RemoveSearch(String),
    /// Run a saved search without importing, to see what it finds.
    TrySearch(String),
    CloseTrial,
    RunSearch(String),
    /// Set a saved search to take every hit (its database's `sources::ceiling`) and run it: 取回全部 on its card.
    TakeAllHits(String),
    RunAllSearches,
    AskUndoImport(String),
    UndoImport(String),
    PickSource(String),
    /// The search dialog's 每次取回: every hit, or the latest so many.
    SearchTakesAll(bool),
    // The guide
    /// Show the guide; true starts at the choice a new library gets.
    OpenGuide(bool),
    GuideSearch,
    GuideToggleSource(String),
    GuideGenerate,
    GuideToggleIdea(usize),
    GuideImport,
    // Screening
    /// Ask the assistant about the pending papers it has not judged yet.
    ScreenStart,
    /// The assistant asked again about the papers already decided, against the goal as it is now;
    /// with `true`, only about the included ones (继续筛: the next, tighter round of the funnel).
    ScreenRecheck(bool),
    /// Move the papers judged irrelevant to the trash, after asking.
    AskTrashUnincluded,
    /// 下一轮: the papers left as 不确定 wait for a decision again.
    ScreenNextRound,
    /// 归纳: what the decisions tell about the waiting papers (`screen_learn.rs`).
    Learn(crate::screen_learn::Do),
    ScreenStop,
    /// The person's decision on a paper, made on the screening page.
    ScreenDecide(String, String),
    /// Show only the queue's papers with this suggestion (a key of `SCREENINGS`), those without one (`none`), or all (empty).
    ScreenFilter(String),
    /// Have the queue in this order (a key of `screening::ORDERS`), kept with the library.
    ScreenOrder(String),
    /// How the queue is worked through: with the assistant's run over it (批量), one paper at a time (逐篇), or its suggestions confirmed together (确认).
    ScreenMode(ScreenMode),
    /// 逐篇: show the paper at this place of the round; one past the last is the round's summary.
    ScreenGo(usize),
    /// Take the last step of this visit to 筛选 back: a decision, or a confirmation whole (Z, ⌘Z / Ctrl+Z).
    ScreenUndo,
    /// Take a write of 筛选记录 back, after asking; and without.
    AskUndoScreening(i64),
    UndoScreening(i64),
    /// Ask the assistant about this one paper.
    ScreenAskOne(String),
    /// The paper being screened beside the page: its PDF when it has one, else its record.
    ScreenBeside,
    /// 确认: count a paper in or leave it out; give it another status; the suggested verdict on show; all of
    /// those on show in or out; the least sure first; the paper the keys act on.
    ConfirmTick(String),
    ConfirmChoose(String, String),
    ConfirmPart(String),
    ConfirmTickAll(bool),
    ConfirmSort,
    /// A click on a row: the keys act on it, and it is shown in full under the list again.
    ConfirmCursor(String),
    /// The × of the row shown in full under the list: it is put away until a row is clicked. Esc here leaves for the queue, as the page's foot says.
    ConfirmClose,
    /// Write what is ticked; take that back.
    ConfirmApply,
    ConfirmUndo,
    /// 过标题 (`screen_titles.rs`).
    Titles(crate::screen_titles::Do),
    /// How often the open library runs its searches on its own, in hours; 0 turns it off.
    SetAutoSync(u32),
    ToggleSearch(String),
    // Writing
    /// Write another section of the manuscript: its id, or a key of `structure::SECTIONS` for the first section of that kind.
    WriteSection(String),
    /// A section chosen in the manuscript's pills or the outline: written, or while 译文对照 is on, read beside its
    /// translation there (`Writing::facing_section`).
    PickSection(String),
    /// A heading written in a section's text, chosen in the outline or the palette: the section, and the byte its
    /// line starts at (`manuscript::Head::line`).
    PickHeading(String, usize),
    /// Write another of the library's manuscripts.
    WriteManuscript(String),
    NewManuscript,
    AskRemoveManuscript(String),
    RemoveManuscript(String),
    /// What the manuscript is written in: a code of `manuscript::LANGUAGES`.
    WriteLanguage(String),
    /// Add a section (`None`) or change one's name and kind: the dialog.
    EditSection(Option<String>),
    /// Add a subsection under this section: the same dialog.
    AddSubsection(String),
    PickSectionKind(String),
    /// Move a section with its subsections among those beside it.
    MoveSection(String, i64),
    /// A section one level deeper, a subsection of the one before it (true), or one less deep, with its subsections.
    IndentSection(String, bool),
    AskRemoveSection(String),
    RemoveSection(String),
    /// Cut the section being written at the caret's paragraph: that paragraph the heading of a section or of a subsection, or the first of a new section.
    SplitSection(wisp_core::manuscript::Cut),
    /// Put a section back into the one before it.
    MergeSection(String),
    /// Take back a merge, the sections that went in there again (the toast's 撤销).
    Unmerge(wisp_core::manuscript::Unmerge),
    /// The whole manuscript to read (true), or one section to write.
    WriteReading(bool),
    /// 译文对照: what is on show read with each paragraph's translation beside it (true): the section being written, or
    /// from 预览 the whole manuscript; put away (false), the section is written again, the whole manuscript stays in 预览.
    WriteFacing(bool),
    /// The language that translation is in: a code of `manuscript::LANGUAGES` (`Settings::write_facing_language`).
    WriteFacingLanguage(String),
    /// Each translation under its paragraph (true, 逐段交替) or beside it (左右对照): `Settings::write_facing_interleaved`.
    WriteFacingInterleave(bool),
    /// Ask again for the paragraphs whose translation failed.
    WriteFacingRetry,
    /// 翻译: a version of the manuscript in another language, kept and following it (`write_translate.rs`).
    Translate(crate::write_translate::Do),
    /// The top-left arrow of a manuscript: out of 写作, back to the page it was opened from.
    LeaveWrite,
    ExportManuscript(ManuscriptExport),
    /// 设置 › 写作: default writing language and default target translation language (`manuscript::LANGUAGES`).
    SetDefaultWriteLanguage(String),
    SetDefaultFacingLanguage(String),
    /// 设置 › 写作: the style manuscripts cite in that chose none of their own, by its key (`csl::style`).
    DefaultCiteStyle(String),
    /// 「导出」 › 引用样式: the dialog of the manuscript's own style; a click in it looks at a style.
    OpenCiteStyles,
    LookCiteStyle(String),
    /// 添加 .csl 文件, in either place the styles are listed.
    AddCiteStyle,
    /// A style the person added: shown where its file is, taken out of the list, and put back by the toast's 撤销.
    RevealCiteStyle(String),
    RemoveCiteStyle(String),
    RestoreCiteStyle { file: String, xml: String, default: bool },
    /// 调整 on the list of styles: the sliders by a style's name show what of it can be changed here, or put it
    /// away; a detail is set (none: 还原, the style's own again); what is set is kept as a style of the person's
    /// own; and the sparkle takes the style to the assistant.
    AdjustCiteStyles,
    TuneCiteStyle(Option<crate::cite_styles::Knob>),
    KeepCiteStyle,
    AskCiteStyle(String),
    /// The section's earlier versions.
    WriteHistory,
    /// 署名与贡献: who wrote what of the manuscript, and the statements written from it (`signing.rs`).
    Credits,
    /// 稿件往返包 (`roundtrip.rs`): the manuscript on show written out for a co-author, with the cited PDFs or without;
    /// a package of theirs taken back.
    PackageOut(bool),
    PackageIn,
    /// 共享文件夹 (`sharing.rs`): share the open library through a folder, one round now, stop; join a share as a new library.
    ShareTo,
    ShareSync,
    ShareLeave,
    ShareJoin,
    /// `wisp serve` (`sharing.rs`): the dialog that connects the open library to its group's server; disconnecting.
    ServerAsk,
    ServerLeave,
    /// The colour this person's part of a manuscript is marked in, by a key of `libraries::COLORS`.
    MemberColor(String),
    HistoryPick(usize),
    /// Cite a paper (by id) at the caret: its key, `[@Zhang2024]` (`src/cite.rs`).
    WriteCite(String),
    /// 引用 on a sentence of a paper: cite the paper and keep the sentence as what the citation rests on.
    WriteCiteFrom(String, wisp_core::passage::Candidate),
    /// The passages citations rest on (write_source.rs).
    Source(crate::write_source::Do),
    /// The reference list of the whole manuscript (true) or of the part being written.
    WriteCiteScope(bool),
    /// Put citations in the part being written right: (start, end, what is there, what replaces it), last first.
    WriteCiteFix(Vec<(usize, usize, String, String)>),
    WriteCopyReferences,
    /// The page of the panel beside the manuscript: the candidates, the comments, or the reference list.
    WriteSide(Side),
    /// The reference list of the whole manuscript: beside it, or, while it is read through, at its end.
    WriteReferences,
    /// The cited papers as BibTeX or EndNote XML: the whole manuscript's (true: 导出's menu), or those of the list
    /// 参考文献 shows (false: the section's or the manuscript's, as it is switched).
    WriteExportCited(ExportKind, bool),
    /// Have the model sort the full texts into parts (false), or read the pages of the files that gave no text (true).
    WriteRun(bool),
    WriteStop,
    /// Look for candidates: the selected text, or the paragraph at the caret.
    WriteFind,
    /// 后退 (false) / 前进 (true) through the papers read (#194).
    StepHistory(bool),
    /// Show (true) or hide the card under the citation the pointer is on (`Settings::citation_cards_hidden`).
    CitationCards(bool),
    /// Only the papers with this tag (empty: any), and only the starred ones.
    WriteOnly(String, bool),
    /// Show or hide the sentences around a candidate, by its card's id.
    WriteUnfold(String),
    /// 批注, and manuscripts that start from a file (`comments.rs`).
    Comment(crate::comments::Do),
    /// The colours of what is selected in the manuscript (`tint`): open or put away the swatches of one; give it one
    /// (`None` takes it off).
    WritePalette(wisp_core::tint::Paint),
    WritePaint(wisp_core::tint::Paint, Option<&'static str>),
    /// Have the model work on the selected text or the caret's paragraph; stop it; use what it gave.
    WriteAssist(ai::Assist),
    WriteAssistStop,
    WriteAssistUse(crate::write_assist::Use),
    /// 译成…: ask again into another language, a code of `manuscript::LANGUAGES`.
    WriteAssistTarget(String),
    /// Put the term a one-off requirement of the card names into the glossary.
    WriteAssistRecord,
    /// Choose a model for comparisons of versions, or no longer (`Settings::compare_models`).
    CompareModel(Task, String),
    /// 术语: the glossary and the manuscript's requirement (`glossary.rs`).
    Glossary(crate::glossary::Do),
    /// 配引用's card: tick a paper, show more, write the ticked citations (write_cite.rs).
    WriteCited(crate::write_cite::Do),
    /// The list of what the assistant changed in the section on show (`revise.rs`).
    Revise(crate::revise::Do),
    /// 修订模式: turning it on and off, and the changes of the section on show (`tracking.rs`).
    Track(crate::tracking::Do),
    /// 写作's other mode, where the assistant writes (`write_agent.rs`).
    Agent(crate::write_agent::Do),
    /// 写作's 资料库: the pictures a manuscript can show, brought in and put into it (`write_figures.rs`).
    WriteFigures(crate::write_figures::Do),
    /// Looking for words in the manuscript (`write_seek.rs`).
    Seek(crate::write_seek::Do),
    /// The manuscript read through: selecting its words, copying them, commenting on them, writing them (`write_read.rs`).
    Read(crate::write_read::Do),
    /// Looking for words through the whole library: full texts, marks, notes (`library_find.rs`).
    LibraryFind(crate::library_find::Do),
    /// 引文核查: the checks over the box of 助手 (cite_check.rs).
    CiteCheck(crate::cite_check::Do),
    /// 引文图.
    CiteGraph(crate::cite_graph::Do),
    /// 参考文献 of the paper on show (references.rs).
    References(crate::references::Do),
    // The figure library (`src/figures.rs`)
    /// Only the figures with this tag; the tag chosen already, or none, shows all of them.
    FigureTag(String),
    /// Look at a figure and change what is written about it: the dialog.
    OpenFigure(String),
    /// Open the PDF a figure was cut from, at its place.
    FigureSource(String),
    /// Ask about a figure's paper with the figure as a picture.
    AskFigure(String),
    CopyFigure(String),
    /// Save a figure's picture somewhere else.
    SaveFigure(String),
    AskRemoveFigure(String),
    RemoveFigure(String),
    /// Add one of the tags on offer to the dialog's tags.
    FigureAddTag(String),
    /// Have a model that sees pictures write a field of the dialog: the legend, tags, or a reading for the notes.
    FigureInfer(wisp_core::figure::Ask),
    /// 生图: the dialog a picture is drawn in from a description, to keep as a figure.
    DrawFigure,
    /// Have the model that draws make the dialog's picture from its description; while it draws, stop it.
    FigureDraw,
    /// The shape of the picture the dialog asks for.
    FigureShape(wisp_core::imagegen::Shape),
    /// 提取: everything the page, its dialog and the sparkles by a paper's fields do (`src/extract.rs`).
    Extract(crate::extract::Do),
    /// 方法库 and 导言库: everything their pages and a passage's dialog do (`src/excerpts.rs`).
    Excerpt(crate::excerpts::Do),
    /// 收藏's dialogs (`src/leafing.rs`): go on to the one after the figure or passage looked at, or back to the one before.
    Leaf(bool),
    /// Put what such a dialog shows back to the size it opened at.
    ZoomDialog,
    // Dialogs
    CloseModal,
    SubmitModal,
    /// 按题目补全: look for the records a paper without its metadata may be.
    CompletePaper(String),
    /// 按 DOI / PMID 补全: the record the paper's own number names, to take its missing fields from.
    CompleteById(String),
    /// Look at one of the records found, or (`None`) go back to all of them.
    CompleteChoose(Option<usize>),
    /// Take or leave one field of the record looked at.
    CompleteField(&'static str),
    /// 批量补全: the run over the papers chosen, and its table (`complete_many.rs`).
    CompleteMany(crate::complete_many::Do),
    PickColor(String),
    /// 加入调色板: the colour typed in 新建 / 编辑文献库 kept in the palette (`own_colors.rs`).
    KeepColor,
    /// The palette behind 新建 / 编辑文献库's + opened, closed, or (`None`) turned over.
    ColorPicker(Option<bool>),
    /// A colour of one's own taken out of the palette.
    ForgetColor(String),
    PickKind(FieldKind),
    PickOption(String, String),
    ToggleInTable,
}

impl Workspace {
    pub fn on(&self, cmd: Cmd, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| this.run(cmd.clone(), window, cx))
    }

    pub fn run(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        // Anything else than a key ends the wait for a shortcut's new key.
        if !matches!(cmd, Cmd::RecordShortcut(_)) { self.stop_recording(cx) }
        cx.notify();
        match cmd {
            Cmd::OpenLibrary(id) => self.open_library(&id, window, cx),
            Cmd::MoveLibrary(moved, onto) => {
                if moved == onto { return }
                self.settings.library_order = libraries::reorder(&self.libraries, &self.settings.library_order, &moved, &onto);
                self.save_settings(cx);
                cx.notify();
            }
            Cmd::GoHome => {
                self.voice.cancel();
                self.write_snapshot("leave");
                // A manuscript begun on the home page and left with nothing in it is not kept.
                let blank = self.retire_blank_writing();
                self.close_library(cx);
                if let Some(blank) = blank && let Err(err) = libraries::remove(&self.root, &blank) { self.fail(format!("{err:#}"), cx) }
                // One level up: from a conversation, or the assistant's page, to the home page.
                (self.home.open, self.home.listing) = (false, false);
                self.settings_view = None;
                self.modal = None;
                theme::set_accent("blue");
                self.libraries = libraries::list(&self.root);
                // Back on 收藏 of every library, when the library was gone to from it: what it holds may have changed there.
                self.collected_read(cx);
                // And on 写作's list of every manuscript: what was written there is said by its row.
                self.written_read(cx);
                // And on 所有对话: a conversation gone to from it may have been spoken in since.
                if self.home.talks.every.is_some() { self.talks_read(cx) }
                window.set_window_title("Wisp Study");
                window.focus(&self.focus);
            }
            Cmd::Draft(what) => self.run_draft(what, window, cx),
            Cmd::Shelve(what) => self.shelve_do(what, window, cx),
            Cmd::Retractions(what) => self.run_retractions(what, window, cx),
            Cmd::Explore(what) => self.run_explore(what, window, cx),
            Cmd::Referee(what) => self.run_referee(what, window, cx),
            Cmd::Audit(what) => self.run_audit(what, window, cx),
            Cmd::AskMovePapers(papers) => self.ask_move_papers(papers, false, cx),
            Cmd::AskCopyPapers(papers) => self.ask_move_papers(papers, true, cx),
            Cmd::ChooseMoveTarget(id) => self.choose_move_target(id),
            Cmd::MovePapers(papers, to, held) => self.move_papers(papers, to, held, window, cx),
            Cmd::CopyPapers(papers, to, held) => self.copy_papers(papers, to, held, window, cx),
            Cmd::OpenMoved(library, paper, tab, reading) => self.open_moved(&library, &paper, tab, reading, window, cx),
            Cmd::AskFileInto(papers) => self.ask_file_into(papers, window, cx),
            Cmd::ChooseFileTarget(id) => {
                if let Some(Modal::FileInto { to, .. }) = self.modal.as_mut() { *to = Some(id) }
                self.modal_error.clear();
            }
            Cmd::FileInto(papers, to) => self.file_into(papers, to, window, cx),
            Cmd::UndoFiling(papers) => self.undo_filing(papers, window, cx),
            Cmd::UnfoldFiles(id) => {
                if let Some(lib) = self.lib.as_mut() {
                    if !lib.unfolded.remove(&id) { lib.unfolded.insert(id); }
                    lib.lay_rows();
                }
            }
            Cmd::NewLibrary => self.library_dialog(None, window, cx),
            Cmd::EditLibrary(id) => self.library_dialog(Some(id), window, cx),
            Cmd::AskRemoveLibrary(id) => {
                let Some(info) = self.libraries.iter().find(|l| l.id == id).or(self.lib.as_ref().map(|l| &l.info)) else { return };
                self.modal_error.clear();
                // A conversation goes the way a library goes: its folder to removed/, nothing deleted.
                if info.draft {
                    self.modal = Some(Modal::Confirm {
                        title: tf!("删除对话「{}」？", "Delete conversation “{}”?", info.name),
                        message: tf!("对话会从「最近对话」里消失。它的文件夹（对话、{} 篇收进的文献和交来的稿件）会移到数据目录下的 removed 文件夹，不会被删除，可以在「设置 › 存储空间」里恢复或彻底删除。", "The conversation will disappear from Recent conversations. Its folder (the conversation, {} papers kept and any manuscript) moves to removed in the data directory. You can restore or delete it permanently under Settings › Storage.", info.paper_count),
                        action: t("删除").into(),
                        cmd: Cmd::RemoveLibrary(id),
                    });
                    return;
                }
                self.modal = Some(Modal::Confirm {
                    title: tf!("移除文献库「{}」？", "Remove library “{}”?", info.name),
                    message: tf!("文献库会从首页消失。它的文件夹（{} 篇文献、PDF 和笔记）会移到数据目录下的 removed 文件夹，不会被删除，可以在「设置 › 存储空间」里恢复或彻底删除。", "The library will disappear from home. Its folder ({} papers, PDFs and notes) moves to removed in the data directory. You can restore or delete it permanently under Settings › Storage.", info.paper_count),
                    action: t("移除").into(),
                    cmd: Cmd::RemoveLibrary(id),
                });
            }
            Cmd::RemoveLibrary(id) => {
                self.modal = None;
                // The database must be closed before its folder can move; one answering off screen goes with it.
                if self.lib.as_ref().is_some_and(|l| l.info.id == id) { self.lib = None }
                self.parked.retain(|lib| lib.info.id != id);
                self.bell.forget(Some(&id));
                let Some(info) = self.libraries.iter().find(|l| l.id == id).cloned() else { return };
                match libraries::remove(&self.root, &info) {
                    Ok(target) => self.say(tf!("已移到 {}", "Moved to {}", target.display()), cx),
                    Err(err) => self.fail(format!("{err:#}"), cx),
                }
                self.libraries = libraries::list(&self.root);
            }
            Cmd::ExportLibrary(id, attachments) => {
                self.keep_glance();
                self.export_library(&id, attachments, cx)
            }
            Cmd::ImportLibrary => self.pick_library_file(cx),
            Cmd::RevealFolder => {
                self.keep_glance();
                let path = self.lib.as_ref().map_or(self.root.clone(), |l| l.info.dir.clone());
                cx.open_with_system(&path);
            }
            Cmd::OpenUrl(url) => cx.open_url(&url),
            Cmd::AnswerStar(star) => {
                if star { cx.open_url(wisp_core::update::PROJECT_URL) }
                self.star_ask = false;
                self.settings.star_answered = true;
                self.save_settings(cx);
            }
            Cmd::Tour(what) => self.tour_do(what, window, cx),
            Cmd::Bell(what) => self.bell_do(what, window, cx),
            Cmd::Tutorial(what) => self.tutorial_do(what, window, cx),
            Cmd::Collected(what) => self.collected_do(what, window, cx),
            Cmd::Written(what) => self.written_do(what, window, cx),
            Cmd::PdfMode(what) => self.pdf_mode_do(what, window, cx),
            Cmd::BecomeDefaultReader => self.become_default_reader(cx),
            Cmd::Talks(what) => self.talks_do(what, window, cx),
            Cmd::Template(what) => self.template_do(what, window, cx),
            Cmd::DismissContactHint => {
                self.settings.contact_hint_dismissed = true;
                self.save_settings(cx);
            }
            Cmd::NoteOpen(talk, notion) => self.open_note(talk, notion, window, cx),
            Cmd::NotePick(at) => self.pick_note(at, cx),
            Cmd::NoteDestination(notion) => self.note_destination(notion, cx),
            Cmd::NotePreview => self.preview_note(cx),
            Cmd::NoteSave(notion) => self.save_note(notion, cx),
            Cmd::NoteResolve(saved) => self.resolve_note(saved, cx),

            Cmd::OpenSettings(page) => self.open_settings(page, window, cx),
            Cmd::SeekSetting(entry) => self.seek_setting(entry, window, cx),
            Cmd::ClearSettingsFind => self.clear_find(cx),
            Cmd::CloseSettings => self.close_settings(window, cx),
            Cmd::PickDataDir => self.pick_data_dir(cx),
            Cmd::ResetDataDir => self.set_data_dir(None, cx),
            Cmd::RevealDataDir => cx.open_with_system(&self.root),
            Cmd::RevealDir(dir) => cx.open_with_system(&dir),
            Cmd::RevealPath(path) => cx.reveal_path(&path),
            Cmd::MeasureStorage => self.measure_storage(cx),
            Cmd::StorageLibrary(id) => self.toggle_storage_library(id, cx),
            Cmd::RestoreRemovedLibrary(folder) => self.restore_removed_library(folder, cx),
            Cmd::AskPurgeRemovedLibrary(folder) => self.ask_purge_removed_library(folder, cx),
            Cmd::PurgeRemovedLibrary(folder) => self.purge_removed_library(folder, cx),
            Cmd::ToggleAutoUpdate => {
                self.settings.auto_update = !self.settings.auto_update;
                self.save_settings(cx);
                if self.settings.auto_update { self.check_update(false, cx) }
            }
            Cmd::ToggleAutoDownload => {
                self.settings.auto_download = !self.settings.auto_download;
                self.save_settings(cx);
                // A release already found is fetched now rather than at the next check.
                if self.settings.auto_download && let UpdateState::Available(release, Some(target)) = self.update.clone() { self.download_update(release, target, false, cx) }
            }
            Cmd::ToggleRestoreSession => {
                self.settings.restore_session = !self.settings.restore_session;
                self.save_settings(cx);
                // Off: nothing is kept. On: `keep_session` writes where the window is now.
                let _ = std::fs::remove_file(session_file());
                self.session = Session::default();
            }
            Cmd::ToggleKeepRunning => {
                self.settings.keep_running = !self.settings.keep_running;
                self.save_settings(cx);
            }
            Cmd::CheckUpdate => self.check_update(true, cx),
            Cmd::DownloadUpdate => {
                if let UpdateState::Available(release, Some(target)) = self.update.clone() { self.download_update(release, target, true, cx) }
            }
            Cmd::InstallUpdate => self.install_update(cx),
            Cmd::SetAppearance(value) => {
                self.settings.appearance = value;
                self.save_settings(cx);
                self.apply_appearance(window);
            }
            Cmd::SetFontFamily(slot, value) => self.set_font_family(slot, value, window, cx),
            Cmd::SetFontSize(value) => {
                self.settings.font_size = wisp_core::settings::font_size(value);
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::ResetTypography => {
                self.settings.font_family.clear();
                self.settings.cjk_font_family.clear();
                self.settings.font_size = wisp_core::settings::DEFAULT_FONT_SIZE;
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::SetLineSpacing(value) => {
                self.settings.reading_appearance.line_spacing = value;
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::SetParagraphSpacing(value) => {
                self.settings.reading_appearance.paragraph_spacing = value;
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::SetTextWidth(value) => {
                self.settings.reading_appearance.width = value;
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::ResetReadingAppearance => {
                self.settings.reading_appearance = Default::default();
                self.save_settings(cx);
                self.apply_typography(window, cx);
            }
            Cmd::ToggleHighContrast => {
                self.settings.high_contrast = !self.settings.high_contrast;
                self.save_settings(cx);
                self.apply_appearance(window);
            }
            Cmd::ToggleWorkAnimation => {
                self.settings.work_animation = !self.settings.work_animation;
                self.save_settings(cx);
                self.apply_appearance(window);
            }
            Cmd::TogglePetTalk => {
                self.settings.pet_talk = !self.settings.pet_talk;
                self.save_settings(cx);
            }
            Cmd::Pet(talk) => self.poke_pet(talk),
            Cmd::Play(what) => self.play(what, window, cx),
            Cmd::ToggleFoldLong => self.toggle_fold_long(cx),
            Cmd::ResetAppearance => {
                self.settings.reset_appearance();
                self.dismiss_font_picker(window, cx);
                self.save_settings(cx);
                self.apply_typography(window, cx);
                self.apply_appearance(window);
            }
            Cmd::SetDensity(value) => {
                self.settings.density = value;
                self.save_settings(cx);
                window.refresh();
            }
            Cmd::ToggleProxy => self.toggle_proxy(cx),
            Cmd::TestReach => self.test_reach(cx),
            Cmd::SetWebSearchEngine(engine) => {
                self.settings.web_search.engine = engine;
                self.save_settings(cx);
                cx.notify();
            }
            Cmd::SetOcrEngine(engine) => {
                self.settings.ocr.engine = engine;
                self.save_settings(cx);
                cx.notify();
            }
            Cmd::SetAsrEngine(engine) => {
                self.settings.asr.engine = engine;
                self.save_settings(cx);
                cx.notify();
            }
            Cmd::VoiceToggle(place) => self.voice_toggle(place, cx),
            Cmd::VoiceCancel => self.voice_cancel(cx),
            Cmd::SetJournalZone(value) => {
                self.settings.journal_zone = value;
                self.save_settings(cx);
                // A list sorted by the other partition is sorted by this one, and the library keeps that sort: the
                // 分区 header has the arrow whenever the list is in its order.
                let mut failed = None;
                if let Some(lib) = self.lib.as_mut() {
                    // So is a list filtered by zone: the same zones, of the partition now on show.
                    let (sort, zone) = (crate::library::sort_in_zone(&lib.filters.sort, &self.settings), filter::zone_in(&lib.filters.zone, crate::library::zone_sort(&self.settings)));
                    if sort != lib.filters.sort || zone != lib.filters.zone {
                        (lib.filters.sort, lib.filters.zone) = (sort, zone);
                        lib.refilter();
                    }
                    let kept = crate::library::sort_in_zone(&lib.info.sort, &self.settings);
                    if kept != lib.info.sort {
                        lib.info.sort = kept;
                        failed = libraries::save(&lib.info).err();
                    }
                }
                if let Some(err) = failed { self.fail(format!("{err:#}"), cx) }
                window.refresh();
            }
            Cmd::SetLanguage(language) => {
                self.settings.language = language;
                crate::i18n::set_language(language);
                crate::background::set_menus(cx);
                self.save_settings(cx);
                cx.refresh_windows();
            }
            Cmd::RecordShortcut(id) => self.start_recording(id, window, cx),
            Cmd::ClearShortcut(id) => self.set_shortcut(&id, Some(String::new()), cx),
            Cmd::ResetShortcut(id) => self.set_shortcut(&id, None, cx),
            Cmd::ResetShortcuts => self.reset_shortcuts(cx),
            Cmd::PickProtocol(value) => self.pick_protocol(value, cx),
            Cmd::AiTab(tab) => self.open_ai_tab(tab, window, cx),
            Cmd::SelectProvider(index) => self.select_provider(index, cx),
            Cmd::ReadBalance => self.read_balance_shown(cx),
            Cmd::TestModel(index) => self.test_model(index, cx),
            Cmd::TestNewModel => self.test_new_model(cx),
            Cmd::AddProvider(preset) => self.add_provider(&preset, cx),
            Cmd::AskRemoveProvider(index) => {
                let Some(provider) = self.settings.providers.get(index) else { return };
                let serves: Vec<&str> = Task::ALL.into_iter().filter(|task| provider.models.iter().any(|m| m.id == self.settings.tasks.get(*task))).map(|task| t(task.label())).collect();
                let after = if serves.is_empty() { String::new() } else { tf!("它的模型现在用于{}，删除后这些任务改用默认的模型。", "Its models currently serve {}. These tasks will use the default model after removal.", serves.join("、")) };
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tf!("删除服务「{}」？", "Delete provider “{}”?", provider.title()), message: tf!("它的地址、API Key 和 {} 个模型会从 settings.json 里删除。{after}", "Its URL, API key and {} models will be removed from settings.json. {after}", provider.models.len()), action: t("删除").into(), cmd: Cmd::RemoveProvider(index) });
            }
            Cmd::RemoveProvider(index) => {
                self.run(Cmd::CloseModal, window, cx);
                self.remove_provider(index, cx);
            }
            Cmd::AddModel => self.add_model(cx),
            Cmd::SetNewModelKind(kind) => self.set_new_model_kind(kind, cx),
            Cmd::RemoveModel(index) => self.remove_model(index, cx),
            Cmd::SetEffort(index, value) => self.set_effort(index, value, cx),
            Cmd::SetDefaultChatEffort(value) => self.set_default_chat_effort(value, cx),
            Cmd::SetChatEffort(place, value) => self.set_chat_effort(place, value, cx),
            Cmd::SetModelContext(index, tokens) => self.set_model_context(index, tokens, cx),
            Cmd::SetContextOf(id, tokens) => self.set_context_of(&id, tokens, cx),
            Cmd::SetModelKind(index, kind) => {
                let Some(provider) = self.settings_view.as_ref().map(|view| view.provider()) else { return };
                self.settings.set_model_kind(provider, index, &kind);
                self.save_settings(cx);
            }
            Cmd::SetModelInterface(index, value) => {
                let Some(provider) = self.settings_view.as_ref().map(|view| view.provider()) else { return };
                let Some(model) = self.settings.providers.get_mut(provider).and_then(|p| p.models.get_mut(index)) else { return };
                model.interface = value;
                self.save_settings(cx);
            }
            Cmd::SetTaskModel(task, id) => {
                self.settings.tasks.set(task, &id);
                self.save_settings(cx);
            }
            Cmd::SetScreenWorkers(count) => {
                self.settings.screen_workers = count.clamp(1, wisp_core::settings::MAX_SCREEN_WORKERS);
                self.save_settings(cx);
            }
            Cmd::SetTranslateWorkers(count) => {
                self.settings.translate_workers = count.clamp(1, wisp_core::settings::MAX_SCREEN_WORKERS);
                self.save_settings(cx);
            }
            Cmd::ResetTranslationPrompt => self.reset_translation_prompt(cx),
            Cmd::SetSpeechVoice(voice) => {
                self.settings.speech_voice = voice;
                self.save_settings(cx);
            }
            Cmd::AddCommand => self.add_command(cx),
            Cmd::Custom(what) => self.run_custom(what, window, cx),
            Cmd::Mcp(what) => self.run_mcp(what, cx),
            Cmd::SelectCommand(index) => self.select_command(index, cx),
            Cmd::AskRemoveCommand(index) => {
                let Some(command) = self.settings.commands.get(index) else { return };
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tf!("删除命令 /{}？", "Delete command /{}?", command.name), message: t("它的模板会从 settings.json 里删除。用过它的对话不受影响：对话里保存着当时发出的内容。").into(), action: t("删除").into(), cmd: Cmd::RemoveCommand(index) });
            }
            Cmd::RemoveCommand(index) => {
                self.run(Cmd::CloseModal, window, cx);
                self.remove_command(index, cx);
            }

            Cmd::AddById => {
                let input = self.modal_input("DOI、PMID 或它们的链接；多个时一行一个，或用空格分开", "", true, window, cx);
                // Enter looks them up, as when the field held one line; a pasted list brings its own line breaks.
                // The field scrolls in itself once the text is long (`ui::field_up_to`), the caret kept in sight.
                input.update(cx, |input, _| (input.submit_on_enter, input.follow) = (true, Some(ScrollHandle::new())));
                let submit = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| if *event == InputEvent::Submit { this.run(Cmd::SubmitModal, window, cx) });
                self.modal_subscriptions.push(submit);
                input.read(cx).focus(window);
                self.modal_error.clear();
                self.modal = Some(Modal::AddById { input, run: None });
            }
            Cmd::AddManual => self.paper_dialog(None, window, cx),
            Cmd::EditPaper(id) => self.paper_dialog(Some(id), window, cx),
            Cmd::ImportReferences => self.pick_files(t("导入"), false, cx),
            Cmd::ImportZotero => {
                if self.lib.is_none() { return self.fail(t("请先打开一个文献库。"), cx) }
                self.modal_error.clear();
                self.modal = Some(if self.lib.as_ref().and_then(|l| l.zotero.as_ref()).is_some_and(|r| r.running) { Modal::ZoteroReport } else { self.zotero_dialog() });
            }
            Cmd::PickZotero => self.pick_zotero(cx),
            Cmd::ChooseZoteroLibrary(id) => {
                if let Some(Modal::ZoteroLibraries { chosen, collections, picked, .. }) = self.modal.as_mut() {
                    *chosen = id;
                    // Ticks in another library than the one now chosen would import nothing of it.
                    picked.retain(|p| id.is_none_or(|l| collections.iter().any(|c| c.id == *p && c.library == l)));
                }
            }
            Cmd::ChooseZoteroCollection(id) => {
                if let Some(Modal::ZoteroLibraries { collections, picked, .. }) = self.modal.as_mut() {
                    if let Some(at) = picked.iter().position(|p| *p == id) { picked.remove(at); }
                    else if !zotero::under_picked(collections, picked, id) {
                        // A collection takes in what is under it: ticks there are now part of this one.
                        picked.retain(|p| !zotero::under_picked(collections, &[id], *p));
                        picked.push(id);
                    }
                }
            }
            Cmd::ShowZotero => {
                self.modal_error.clear();
                self.modal = Some(Modal::ZoteroReport);
            }
            Cmd::ImportPdfs => self.pick_files(t("导入"), true, cx),
            Cmd::ImportFolder => self.pick_folders(cx),
            Cmd::ShowImport => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                self.modal = Some(Modal::ImportReport);
            }
            Cmd::CloseImport => {
                if let Some(lib) = self.lib.as_mut() && lib.import.as_ref().is_some_and(|run| !run.running()) { lib.import = None }
                if matches!(self.modal, Some(Modal::ImportReport)) { self.run(Cmd::CloseModal, window, cx) }
            }
            Cmd::OpenImported(id) => {
                self.run(Cmd::CloseModal, window, cx);
                // A page without the detail panel shows the paper in the list.
                if self.lib.as_ref().is_some_and(|lib| matches!(lib.page, Page::Trash | Page::Sources | Page::Guide)) { self.turn_page(Page::Papers, Some(id.clone()), window, cx) }
                self.select(Some(id), window, cx);
            }
            Cmd::FindPdfs(only) => self.fetch_start(only, cx),
            Cmd::Elsewhere(what) => self.run_elsewhere(what, window, cx),
            Cmd::StopFetch => {
                if let Some(run) = self.lib.as_mut().and_then(|lib| lib.fetching.as_mut()) {
                    run.stop();
                }
            }
            Cmd::ShowFetch => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                self.modal = Some(Modal::FetchReport);
            }
            Cmd::CloseFetch => {
                if let Some(lib) = self.lib.as_mut() && lib.fetching.as_ref().is_some_and(|run| !run.running()) { lib.fetching = None }
                if matches!(self.modal, Some(Modal::FetchReport)) { self.run(Cmd::CloseModal, window, cx) }
            }
            Cmd::ShowTextless => {
                if matches!(self.modal, Some(Modal::ImportReport)) { self.run(Cmd::CloseModal, window, cx) }
                self.turn_page(Page::Papers, None, window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    lib.filters = Filters { fulltext: "textless".into(), sort: crate::library::sort_in_zone(&lib.info.sort, &self.settings), ..Default::default() };
                    lib.search.update(cx, |input, cx| input.set_text("", cx));
                    lib.refilter();
                }
            }

            Cmd::SetView(view) => {
                if self.lib.as_ref().is_some_and(|lib| lib.finding.open) { self.run_find(crate::library_find::Do::Close, window, cx) }
                self.turn_page(Page::Papers, None, window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    lib.filters.view = view;
                    lib.refilter();
                }
            }
            Cmd::SetPage(page) => {
                if self.lib.as_ref().is_some_and(|l| l.page == Page::Write && page != Page::Write) { self.write_snapshot("leave") }
                // What 提取 last wrote is on show, with the way back, until the page is left.
                if let Some(lib) = self.lib.as_mut().filter(|l| l.page == Page::Extract && page != Page::Extract) { lib.extract.last = None }
                // The same for what 确认 last wrote, and for what Z and ⌘Z take back: an earlier screening is taken back from 筛选记录.
                if let Some(lib) = self.lib.as_mut().filter(|l| l.page == Page::Screen && page != Page::Screen) { (lib.screen.confirmed, lib.screen.open, lib.screen.steps) = (None, None, vec![]) }
                if page == Page::Write {
                    self.write_ensure(cx);
                    self.agent_attend(cx);
                    self.agent_versions(cx);
                }
                if let Some(lib) = self.lib.as_mut() {
                    // What was chosen in the trash is for that visit: none chosen on coming back, nor after leaving.
                    if lib.page == Page::Trash || page == Page::Trash { (lib.trash_chosen, lib.trash_anchor) = (vec![], None) }
                    lib.reading = false;
                }
                // The paper open here stays with this page, and the one the page had open comes back with it.
                self.turn_page(page, None, window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    if page == Page::Ask { lib.library_chat.input.read(cx).focus(window) }
                    if page == Page::Write {
                        lib.writing.editor.read(cx).focus(window);
                        lib.writing.structures = lib.store.structures().unwrap_or_default();
                        self.write_texts_changed(cx);
                    }
                }
                if page == Page::Screen { self.round_arrived(window, cx) }
            }
            Cmd::WriteSection(_) | Cmd::PickSection(_) | Cmd::PickHeading(..) | Cmd::WriteManuscript(_) | Cmd::NewManuscript | Cmd::AskRemoveManuscript(_) | Cmd::RemoveManuscript(_) | Cmd::WriteLanguage(_) | Cmd::EditSection(_) | Cmd::AddSubsection(_) | Cmd::PickSectionKind(_) | Cmd::MoveSection(..) | Cmd::IndentSection(..) | Cmd::AskRemoveSection(_) | Cmd::RemoveSection(_) | Cmd::SplitSection(_) | Cmd::MergeSection(_) | Cmd::Unmerge(_) | Cmd::WriteReading(_) | Cmd::LeaveWrite | Cmd::ExportManuscript(_) | Cmd::WriteHistory | Cmd::HistoryPick(_) => self.run_manuscript(cmd, window, cx),
            Cmd::FigureTag(_) | Cmd::OpenFigure(_) | Cmd::FigureSource(_) | Cmd::AskFigure(_) | Cmd::CopyFigure(_) | Cmd::SaveFigure(_) | Cmd::AskRemoveFigure(_) | Cmd::RemoveFigure(_) | Cmd::FigureAddTag(_) | Cmd::FigureInfer(_) | Cmd::DrawFigure | Cmd::FigureDraw | Cmd::FigureShape(_) => self.run_figures(cmd, window, cx),
            Cmd::WriteCiteFrom(id, from) => {
                self.cite_paper(&id, Some(from), cx);
                if let Some(lib) = self.lib.as_ref() { lib.writing.editor.read(cx).focus(window) }
            }
            Cmd::Source(what) => self.run_source(what, cx),
            Cmd::WriteCite(id) => {
                self.cite_paper(&id, None, cx);
                if let Some(lib) = self.lib.as_ref() { lib.writing.editor.read(cx).focus(window) }
            }
            Cmd::WriteCiteScope(whole) => {
                if let Some(lib) = self.lib.as_mut() { lib.citing.whole = whole }
            }
            Cmd::WriteCiteFix(pieces) => self.cite_fix(pieces, cx),
            Cmd::SetDefaultWriteLanguage(code) => {
                self.settings.write_language = code;
                self.save_settings(cx);
                let target = self.settings.default_write_language().to_string();
                let blank_id = self.lib.as_ref().and_then(|lib| {
                    let id = lib.writing.manuscript.clone();
                    (!id.is_empty() && lib.store.manuscript_blank(&id).unwrap_or(false)).then_some(id)
                });
                if let Some(id) = blank_id {
                    if let Some(lib) = self.lib.as_mut() { let _ = lib.store.set_manuscript_language(&id, &target); }
                    self.write_reload(None, cx);
                }
            }
            Cmd::SetDefaultFacingLanguage(code) => {
                self.settings.write_facing_language = code;
                self.save_settings(cx);
            }
            Cmd::DefaultCiteStyle(style) => self.set_default_cite_style(style, cx),
            Cmd::OpenCiteStyles => self.open_cite_styles(window, cx),
            Cmd::LookCiteStyle(style) => {
                if let Some(Modal::CiteStyle { chosen, .. }) = self.modal.as_mut() { *chosen = style }
            }
            Cmd::AddCiteStyle => self.add_cite_style(cx),
            Cmd::RevealCiteStyle(style) => self.reveal_cite_style(&style, cx),
            Cmd::RemoveCiteStyle(style) => self.remove_cite_style(style, cx),
            Cmd::RestoreCiteStyle { file, xml, default } => self.restore_cite_style(&file, &xml, default, cx),
            Cmd::AdjustCiteStyles => self.adjust_cite_styles(cx),
            Cmd::TuneCiteStyle(knob) => self.tune_cite_style(knob, cx),
            Cmd::KeepCiteStyle => {
                self.keep_cite_style(cx);
            }
            Cmd::AskCiteStyle(style) => self.ask_cite_style(&style, window, cx),
            Cmd::WriteCopyReferences => self.copy_references(cx),
            Cmd::WriteSide(side) => {
                // The page on show asked for again folds the panel under a narrow manuscript, or opens it; another page opens it.
                if let Some(lib) = self.lib.as_mut() {
                    lib.writing.side_open = lib.writing.side != side || !lib.writing.side_open;
                    lib.writing.side = side;
                }
            }
            Cmd::WriteReferences => {
                // Beside the conversation the list is a column of its own: the row opens and closes it.
                let agent = self.settings.agent_writing;
                if let Some(lib) = self.lib.as_mut() && agent && !lib.writing.reading && lib.writing.side == Side::References && lib.citing.whole {
                    lib.writing.side = Side::Candidates;
                } else if let Some(lib) = self.lib.as_mut() {
                    (lib.writing.side, lib.writing.side_open, lib.citing.whole) = (Side::References, true, true);
                    // Read through, the manuscript ends in its references: there is no panel beside it.
                    if lib.writing.reading { lib.citing.read_scroll.scroll_to_bottom() }
                }
            }
            Cmd::WriteExportCited(kind, manuscript) => {
                let whole = manuscript || self.lib.as_ref().is_some_and(|lib| lib.citing.whole);
                self.export_cited(kind, whole, None, cx)
            }
            Cmd::WriteRun(reading) => self.write_run_start(reading, None, cx),
            Cmd::WriteFind => self.write_find(false, cx),
            Cmd::StepHistory(forward) => self.step_history(forward, window, cx),
            Cmd::WriteFacing(on) => {
                self.run_write_facing(cmd, cx);
                // A manuscript that keeps versions is read beside one of them.
                if on { self.translate_entered(cx) }
                // Put away over a section: it is written again, the caret where it was.
                else if let Some(lib) = self.lib.as_ref() && !lib.writing.reading { lib.writing.editor.read(cx).focus(window) }
            }
            Cmd::WriteFacingLanguage(_) | Cmd::WriteFacingInterleave(_) | Cmd::WriteFacingRetry => self.run_write_facing(cmd, cx),
            Cmd::Translate(what) => self.run_translate(what, window, cx),
            Cmd::CitationCards(on) => {
                self.settings.citation_cards_hidden = !on;
                self.save_settings(cx);
            }
            Cmd::WriteOnly(tag, starred) => self.write_narrow(tag, starred, cx),
            Cmd::WriteUnfold(card) => {
                if let Some(unfolded) = self.lib.as_mut().map(|lib| &mut lib.writing.search.unfolded) && !unfolded.remove(&card) { unfolded.insert(card); }
            }
            Cmd::Comment(what) => self.run_comment(what, window, cx),
            Cmd::Read(what) => self.run_read(what, window, cx),
            Cmd::WritePalette(paint) => self.write_palette(paint, cx),
            Cmd::WritePaint(paint, value) => self.write_paint(paint, value, cx),
            Cmd::WriteAssist(assist) => self.assist_start(assist, cx),
            Cmd::WriteAssistStop => self.assist_stop(cx),
            Cmd::WriteAssistUse(how) => self.assist_use(how, window, cx),
            Cmd::WriteAssistTarget(code) => self.assist_retarget(code, cx),
            Cmd::WriteAssistRecord => self.assist_record(cx),
            Cmd::CompareModel(task, id) => self.compare_toggle(task, id, cx),
            Cmd::Glossary(what) => self.run_glossary(what, window, cx),
            Cmd::WriteCited(what) => self.cite_do(what, window, cx),
            Cmd::Revise(what) => self.run_revise(what, cx),
            Cmd::Track(what) => self.run_track(what, cx),
            Cmd::Seek(what) => self.run_seek(what, window, cx),
            Cmd::LibraryFind(what) => self.run_find(what, window, cx),
            Cmd::CiteCheck(what) => self.run_cite_check(what, window, cx),
            Cmd::CiteGraph(what) => self.run_cite_graph(what, window, cx),
            Cmd::References(what) => self.run_references(what, window, cx),
            Cmd::Agent(what) => self.run_agent(what, window, cx),
            Cmd::WriteFigures(what) => self.run_write_figures(what, window, cx),
            Cmd::WriteStop => {
                if let Some(lib) = self.lib.as_mut() {
                    let sorting = &mut lib.writing.sorting;
                    sorting.run += 1;
                    sorting.todo.clear();
                    sorting.working.clear();
                }
            }
            Cmd::SetFilter(key, value) => {
                if let Some(lib) = self.lib.as_mut() {
                    let f = &mut lib.filters;
                    match key {
                        FilterKey::Tag if value.is_empty() => (f.tags, f.not_tags) = (vec![], vec![]),
                        FilterKey::Tag => f.click_tag(&value, false),
                        FilterKey::Year => f.year = value,
                        FilterKey::Impact => f.impact = value,
                        FilterKey::Zone => f.zone = value,
                        FilterKey::Reading => f.reading = value,
                        FilterKey::Screening => f.screening = value,
                        FilterKey::Fulltext => f.fulltext = value,
                        FilterKey::Source => f.source = value,
                        FilterKey::Preprint => f.preprint = value,
                        FilterKey::Notice => f.notice = value,
                        FilterKey::Field(id) => {
                            if value.is_empty() { f.fields.remove(&id); } else { f.fields.insert(id, value); }
                        }
                    }
                    lib.refilter();
                }
                self.turn_page(Page::Papers, None, window, cx);
            }
            Cmd::FilterRange(key) => {
                let Some(current) = self.lib.as_ref().map(|lib| if key == FilterKey::Impact { lib.filters.impact.clone() } else { lib.filters.year.clone() }) else { return };
                // A span set comes back into the two boxes; a year alone and 近 N 年 start them empty.
                let (from, to) = current.split_once('-').filter(|_| !current.starts_with("last:")).unwrap_or_default();
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let (low, high) = if key == FilterKey::Impact { (self.modal_input("最低，例如 5", from, false, window, cx), self.modal_input("最高，可留空", to, false, window, cx)) } else { (self.modal_input("最早，例如 2000", from, false, window, cx), self.modal_input("最晚，可留空", to, false, window, cx)) };
                low.read(cx).focus(window);
                self.modal = Some(Modal::Range { key, low, high });
            }
            Cmd::ClickTag(tag, add) => {
                if let Some(lib) = self.lib.as_mut() {
                    // Chosen from elsewhere (a paper's row, a mention), a tag is seen in the tree: what it stands under unfolds.
                    lib.show_tag(&tag, cx);
                    // Away from the list the tags are not lit, so a plain click chooses just this one.
                    if lib.page == Page::Papers || add { lib.filters.click_tag(&tag, add) } else { lib.filters.only_tag(tag) }
                    lib.refilter();
                }
                self.keep_tags_open(cx);
                self.turn_page(Page::Papers, None, window, cx);
            }
            Cmd::ExcludeTag(tag) => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.show_tag(&tag, cx);
                    if lib.page == Page::Papers || !lib.filters.excluded(&tag) { lib.filters.exclude_tag(&tag) }
                    lib.refilter();
                }
                self.keep_tags_open(cx);
                self.turn_page(Page::Papers, None, window, cx);
            }
            Cmd::FoldTag(branch) => {
                if let Some(lib) = self.lib.as_mut() && !lib.tags_open.remove(&branch) { lib.tags_open.insert(branch); }
                self.keep_tags_open(cx);
            }
            Cmd::TagList(what) => self.run_tag_list(what, cx),
            Cmd::FindTag => {
                if let Some(lib) = self.lib.as_ref() {
                    lib.tag_find.update(cx, |input, cx| input.set_text("", cx));
                    lib.tag_find.read(cx).focus(window);
                }
            }
            Cmd::ClearFilters => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.filters.clear();
                    lib.search.update(cx, |input, cx| input.set_text("", cx));
                    lib.refilter();
                }
            }
            Cmd::SetSort(sort) => {
                let Some(lib) = self.lib.as_mut() else { return };
                lib.filters.sort = sort.clone();
                lib.refilter();
                lib.info.sort = sort;
                if let Err(err) = libraries::save(&lib.info) { self.fail(format!("{err:#}"), cx) }
            }
            Cmd::Select(id) => self.select(Some(id), window, cx),
            Cmd::TagForm(what) => self.run_tag_form(what, window, cx),
            Cmd::AskPapers(_) | Cmd::StarPapers(..) | Cmd::ReadPapers(..) | Cmd::FindPdfsOf(_) | Cmd::AskTrashPapers(_) | Cmd::TrashPapers(_) => self.run_batch(cmd, window, cx),
            Cmd::TagPapers(_) | Cmd::TagShown | Cmd::OfferTag(_) | Cmd::DropTag(..) | Cmd::UndoTagging(_) => self.run_tagging(cmd, window, cx),
            Cmd::OpenPaper(id, tab) => {
                self.select(Some(id), window, cx);
                self.run(Cmd::SetTab(tab), window, cx);
            }
            Cmd::CloseDetail => self.select(None, window, cx),
            Cmd::ToggleStar(id) => {
                self.edit_paper(&id, cx, |p| p.starred = !p.starred);
            }
            Cmd::Export(kind) => self.export(kind, None, cx),

            Cmd::SetReading(id, value) => {
                self.edit_paper(&id, cx, |p| p.reading = value);
            }
            Cmd::SetScreening(id, value) => {
                self.edit_paper(&id, cx, |p| p.decide(&value, ""));
            }
            Cmd::TrashPaper(id) => {
                // The paper on show goes: the one that takes its row is shown next, so a list can be gone through.
                let row = self.lib.as_ref().filter(|lib| lib.selected.as_deref() == Some(id.as_str())).and_then(|lib| lib.shown.iter().position(|&i| lib.papers[i].id == id));
                if self.change(cx, |lib| lib.store.trash_paper(&id)) {
                    let next = row.and_then(|row| self.lib.as_ref().and_then(|lib| lib.shown.get(row).or(lib.shown.last()).map(|&i| lib.papers[i].id.clone())));
                    if next.is_some() { self.select(next, window, cx) }
                    self.say(t("已移到回收站。"), cx)
                }
            }
            Cmd::RestorePaper(id) => {
                if self.change(cx, |lib| lib.store.restore_paper(&id)) { self.say(t("已恢复。"), cx) }
            }
            Cmd::AskDeletePaper(id) => {
                let title = self.lib.as_ref().and_then(|l| l.trash.iter().find(|t| t.paper.id == id)).map(|t| t.paper.title.clone()).unwrap_or_default();
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: t("彻底删除这篇文献？").into(), message: tf!("「{title}」连同它的笔记、词条、标注、PDF 和图片，会从磁盘上完全删除，无法恢复。删除之后它不再阻止重复导入。", "“{title}”, with its notes, fields, annotations, PDFs and pictures, will be deleted from disk completely and cannot be recovered. It will no longer block re-import."), action: t("彻底删除").into(), cmd: Cmd::DeletePaper(id) });
            }
            Cmd::DeletePaper(id) => {
                self.modal = None;
                self.change(cx, |lib| lib.store.purge_trashed(&id));
            }
            Cmd::RestoreAll => {
                let ids: Vec<String> = self.lib.as_ref().map(|lib| lib.trash.iter().map(|entry| entry.paper.id.clone()).collect()).unwrap_or_default();
                self.run(Cmd::RestorePapers(ids), window, cx);
            }
            Cmd::ChooseAllTrash(all) => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.trash_chosen = if all { lib.trash.iter().map(|entry| entry.paper.id.clone()).collect() } else { vec![] };
                    lib.trash_anchor = None;
                }
                window.focus(&self.focus);
            }
            Cmd::RestorePapers(ids) => {
                let done = self.change(cx, |lib| {
                    for id in &ids { lib.store.restore_paper(id)? }
                    Ok(())
                });
                if done { self.say(if ids.len() == 1 { t("已恢复。").to_string() } else { tf!("已恢复 {} 篇。", "Restored {} papers.", ids.len()) }, cx) }
            }
            Cmd::AskDeletePapers(ids) => {
                let total = self.lib.as_ref().map_or(0, |lib| lib.trash.len());
                // One is that paper's own question; all of them is emptying the trash, which asks for the phrase.
                if let [id] = ids.as_slice() { return self.run(Cmd::AskDeletePaper(id.clone()), window, cx) }
                if ids.is_empty() { return }
                if ids.len() == total { return self.run(Cmd::AskEmptyTrash, window, cx) }
                self.modal_error.clear();
                let count = ids.len();
                self.modal = Some(Modal::Confirm { title: tf!("彻底删除这 {count} 篇文献？", "Delete these {count} papers permanently?"), message: t("它们连同各自的笔记、词条、标注、PDF 和图片，会从磁盘上完全删除，无法恢复。删除之后它们不再阻止重复导入。").into(), action: t("彻底删除").into(), cmd: Cmd::DeletePapers(ids) });
            }
            Cmd::DeletePapers(ids) => {
                self.modal = None;
                let mut count = 0;
                if self.change(cx, |lib| lib.store.purge_trashed_papers(&ids).map(|n| count = n)) { self.say(tf!("已彻底删除 {count} 篇。", "Deleted {count} papers permanently."), cx) }
                window.focus(&self.focus);
            }
            Cmd::AskEmptyTrash => {
                if self.lib.as_ref().is_none_or(|lib| lib.trash.is_empty()) { return }
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let phrase = self.modal_input("", "", false, window, cx);
                // The confirm button lights up as the phrase is typed.
                let typed = cx.subscribe_in(&phrase, window, |_, _, event: &InputEvent, _, cx| if *event == InputEvent::Changed { cx.notify() });
                self.modal_subscriptions.push(typed);
                phrase.read(cx).focus(window);
                self.modal = Some(Modal::EmptyTrash { phrase });
            }
            Cmd::EmptyTrash => {
                self.modal = None;
                self.modal_subscriptions.clear();
                let mut count = 0;
                if self.change(cx, |lib| lib.store.empty_trash().map(|n| count = n)) { self.say(tf!("已彻底删除 {count} 篇。", "Deleted {count} papers permanently."), cx) }
                window.focus(&self.focus);
            }
            Cmd::OpenLink(id) => {
                if let Some(link) = self.lib.as_ref().and_then(|l| l.paper(&id)).map(|p| p.link()).filter(|l| !l.is_empty()) {
                    cx.open_url(&link);
                }
            }
            Cmd::AttachPdf(id) => self.pick_attachment(id, None, cx),
            Cmd::OpenFile(id) => {
                self.keep_glance();
                if let Some(lib) = &self.lib && let Some(file) = lib.files.iter().find(|f| f.id == id) { self.open_elsewhere(&lib.store.file_path(file), cx) }
            }
            Cmd::RevealFile(id) => {
                self.keep_glance();
                if let Some(lib) = &self.lib && let Some(file) = lib.files.iter().find(|f| f.id == id) {
                    cx.reveal_path(&lib.store.file_path(file));
                }
            }
            Cmd::RemoveFile(id) => self.remove_file(id, cx),
            Cmd::SwapFile(id) => self.pick_swap(id, cx),
            Cmd::EditFileNote(id) => self.file_note_dialog(id, window, cx),
            Cmd::RereadFile(id) => self.reread_file(id, cx),
            Cmd::CompressFile(id) => self.compress_file(id, cx),
            Cmd::ExportMarkedPdf(id) => self.export_marked_pdf(id, None, cx),
            Cmd::ReadPages(id) => self.write_run_start(true, Some(id), cx),
            Cmd::SetTab(tab) => {
                // Without a model the question box is not drawn: the keyboard stays with the window, so Esc is still heard.
                let asking = !self.settings.profile_for_or_default(Task::Chat).key().is_empty();
                // 提问 asked for shows the conversation: one folded into its button over the PDF opens, also when
                // the tab is 提问 already. The fold is kept from paper to paper, so without this the tab showed
                // the PDF alone and a second click on it did nothing (#446).
                if tab == Tab::Ask { self.unfold_chat(cx) }
                if let Some(lib) = self.lib.as_mut() {
                    if tab == Tab::Ask && lib.tab != Tab::Ask { lib.ask_from = lib.tab }
                    lib.tab = tab;
                    if tab == Tab::Ask && asking { lib.paper_chat.input.read(cx).focus(window) } else if tab == Tab::Ask { window.focus(&self.focus) }
                }
                self.ensure_pdf(cx);
            }
            Cmd::ToggleWide => {
                if let Some(lib) = self.lib.as_mut() { lib.wide = !lib.wide }
            }
            Cmd::ToggleReading => {
                if let Some(lib) = self.lib.as_mut().filter(|lib| lib.selected.is_some()) {
                    (lib.reading, lib.bars) = (!lib.reading, false);
                    // Reading starts at the paper itself: the PDF, when there is one and the record was on show.
                    if lib.reading && lib.tab == Tab::Info && lib.selected.clone().is_some_and(|id| lib.pdf_file(&id).is_some()) { lib.tab = Tab::Pdf }
                }
                self.ensure_pdf(cx);
            }
            Cmd::Immersed(what) => self.immersed_do(what, window, cx),
            Cmd::HomeList(rows) => {
                if self.settings.home_list != rows {
                    self.settings.home_list = rows;
                    self.save_settings(cx);
                }
            }
            Cmd::ToggleSidebar => {
                // Beside a paper that is asked about, the column at the left is the list of papers: that is put away or brought back.
                if self.toggle_ask_list(window, cx) { return }
                // Asked about where there is no such list (a narrow window, another page), the sidebar is away for the while: wanting it back is leaving that.
                if self.asking(window) {
                    self.run(Cmd::LeaveAsk, window, cx);
                    if !self.settings.sidebar_hidden { return }
                }
                self.settings.sidebar_hidden = !self.settings.sidebar_hidden;
                self.save_settings(cx);
            }
            Cmd::LeaveAsk => {
                if let Some(lib) = self.lib.as_mut().filter(|lib| lib.tab == Tab::Ask) { lib.tab = lib.ask_from }
                self.ensure_pdf(cx);
                window.focus(&self.focus);
            }
            Cmd::PdfCut => {
                if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.toggle_cutting(cx)) }
            }
            Cmd::PdfFigures => self.toggle_pdf_figures(cx),
            Cmd::StopReading => {
                if let Some(lib) = self.lib.as_mut() { lib.stop_reading(cx) }
                cx.notify();
            }
            Cmd::SavePodcast(paper, audio) => self.save_podcast(&paper, audio, cx),
            Cmd::SetUpSpeech => {
                self.modal = None;
                let known = self.settings.providers.iter().position(|p| p.preset == "deepseek" || wisp_core::speech::is_service(&p.base_url));
                self.open_ai_tab(crate::settings::AiTab::Models, window, cx);
                match known {
                    Some(index) => self.select_provider(index, cx),
                    None => self.add_provider("deepseek", cx),
                }
            }
            Cmd::PlayPodcast(sound) => {
                let again = self.lib.as_ref().and_then(|lib| lib.aloud.as_ref()).is_some_and(|r| r.sound.as_deref() == Some(sound.as_str()));
                if again { return self.run(Cmd::PauseReading, window, cx) }
                self.play_podcast(&sound, cx);
            }
            Cmd::PauseReading => {
                let Some(lib) = self.lib.as_mut() else { return };
                if let Some(reading) = lib.aloud.as_ref() {
                    let paused = reading.status().paused;
                    reading.pause(!paused);
                    lib.aloud_shown = Some(reading.status());
                }
                cx.notify();
            }
            Cmd::PlaySpeed(index) => {
                let speed = wisp_core::playback::SPEEDS.get(index).copied().unwrap_or(1.);
                self.settings.play_speed = speed;
                self.save_settings(cx);
                if let Some(reading) = self.lib.as_ref().and_then(|lib| lib.aloud.as_ref()) { reading.set_speed(speed) }
                cx.notify();
            }
            Cmd::AskNewPodcast => {
                self.modal = Some(Modal::Confirm { title: t("重新生成播客？").into(), message: t("会请模型重写对话稿，再用 DeepSeek 的语音服务读出来，按字数计费。已存的那一版仍留在附件里。").into(), action: t("重新生成").into(), cmd: Cmd::NewPodcast });
                cx.notify();
            }
            Cmd::NewPodcast => {
                self.modal = None;
                // Of the paper on show; from the bar at the window's foot, of the one heard.
                let Some(lib) = self.lib.as_ref() else { return };
                let on_show = lib.pdf.as_ref().map(|pdf| pdf.read(cx).resource_id().to_string());
                let heard = lib.aloud.as_ref().filter(|r| r.kind == crate::read_aloud::Kind::Podcast).map(|r| r.resource.clone());
                let away = heard.is_some() && lib.podcast_away(cx).is_some();
                let Some(resource) = (if away { heard } else { on_show.or(heard) }) else { return };
                self.podcast(&resource, cx);
            }
            Cmd::ReadAloud | Cmd::Podcast => {
                let kind = if matches!(cmd, Cmd::Podcast) { crate::read_aloud::Kind::Podcast } else { crate::read_aloud::Kind::Aloud };
                // While its button's reading is here, the button pauses it and goes on: the place is kept.
                // The other one, or 播客 of another paper, stops it and starts its own.
                let Some(lib) = self.lib.as_ref() else { return };
                let Some(on_show) = lib.pdf.as_ref().map(|pdf| pdf.read(cx).resource_id().to_string()) else { return };
                if lib.playing_here(&on_show) == Some(kind) { return self.run(Cmd::PauseReading, window, cx) }
                if kind == crate::read_aloud::Kind::Aloud { return self.read_aloud(None, cx) }
                // A podcast of the paper was kept: it plays from where it was left. Making one anew is asked for apart (`AskNewPodcast`).
                let paper = lib.files.iter().find(|f| f.id == on_show).map(|f| f.paper_id.clone()).unwrap_or_default();
                match podcast_files(lib, &paper).0.map(|f| f.id.clone()) {
                    Some(sound) => self.play_podcast(&sound, cx),
                    None => self.podcast(&on_show, cx),
                }
            }
            Cmd::PdfTool(tool) => {
                if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.set_tool(tool, cx)) }
            }
            Cmd::ReadFile(file) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let Some(paper) = lib.files.iter().find(|f| f.id == file).map(|f| f.paper_id.clone()) else { return };
                if lib.selected.as_deref() != Some(paper.as_str()) { self.select(Some(paper.clone()), window, cx) }
                let Some(lib) = self.lib.as_mut() else { return };
                // Read where there is room: beside the paper's conversation when it is open, else on the PDF tab.
                if !(lib.tab == Tab::Ask && lib.split) { lib.tab = Tab::Pdf }
                let main = lib.main_pdf(&paper).map(|f| f.id.clone());
                self.show_file(&paper, (main.as_deref() != Some(file.as_str())).then_some(file), cx);
                cx.notify();
            }
            Cmd::AttachAs(paper, kind) => self.pick_attachment(paper, Some(kind), cx),
            // With the translation in the second half, one page again is putting the translation away.
            Cmd::PdfSplit(Split::Off) if self.lib.as_ref().is_some_and(|lib| lib.facing_shown()) => self.toggle_facing(cx),
            Cmd::FacingPlace(in_place) => {
                // A habit: it stays from paper to paper, and every paper on show follows it.
                self.settings.facing_in_place = in_place;
                self.save_settings(cx);
                self.sync_facing(cx);
                if let Some(lib) = self.lib.as_ref() {
                    let views: Vec<Entity<PdfView>> = lib.pdf.iter().chain(lib.pins.iter().map(|pin| &pin.view)).cloned().collect();
                    for view in views { view.update(cx, |pdf, cx| pdf.set_in_place(in_place, cx)) }
                }
            }
            Cmd::PdfSplit(split) => {
                // Beside or under the pages is where a translation stands that is not on them.
                if split != Split::Off && self.settings.facing_in_place && self.lib.as_ref().is_some_and(|lib| lib.facing_shown()) { self.run(Cmd::FacingPlace(false), window, cx) }
                // Two files: one again is the one worked in, else the two halves change how they stand.
                if self.lib.as_ref().is_some_and(|lib| lib.beside.is_some()) {
                    if split == Split::Off { self.close_beside(cx) } else if let Some(beside) = self.lib.as_mut().and_then(|lib| lib.beside.as_mut()) { beside.split = split }
                    return cx.notify();
                }
                // 自由: the file again in a viewer of its own beside it (with 译文 on, the split says where the translation stands).
                // (A viewer that shows the map beside its pages stays one viewer: its second half comes inside it.)
                if split != Split::Off && self.settings.pdf_split_free && self.lib.as_ref().is_some_and(|lib| !lib.facing_shown() && !lib.pdf.as_ref().is_some_and(|pdf| pdf.read(cx).sheet_shown())) {
                    self.split_itself(split, None, false, cx);
                    return;
                }
                // It is for this paper: the next one opens whole.
                if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.choose_split(split, cx)) }
            }
            Cmd::PdfBeside(file) => self.show_beside(file, cx),
            Cmd::PanePaper(paper) => {
                self.pin(paper, cx);
                self.room_for_panes(window, cx);
            }
            Cmd::KeepPane => self.keep_pane(window, cx),
            Cmd::PaperWindow(paper) => self.open_paper_window(paper, window, cx),
            Cmd::ClosePane(paper) => {
                // The pane of the paper on show: the one after it is worked in from here on (the one before, when it is the last).
                if self.lib.as_ref().is_some_and(|lib| lib.selected.as_deref() == Some(paper.as_str())) {
                    let Some(next) = self.lib.as_ref().and_then(|lib| lib.pins.get(lib.main_at).or(lib.pins.last()).map(|pin| pin.paper.clone())) else { return };
                    self.work_in_pane(&next, cx);
                }
                self.unpin(&paper, cx);
            }
            Cmd::WorkInPane(paper) => self.work_in_pane(&paper, cx),
            Cmd::Layout(what) => self.layouts_do(what, window, cx),
            Cmd::BesidePdf(show) => {
                // Beside the conversation the window is laid out for the two (`asking`); put away, the library is back around it.
                if let Some(lib) = self.lib.as_mut() { lib.split = show }
                self.ensure_pdf(cx);
            }
            Cmd::SwapPanes => {
                // Only the order is drawn anew: the PDF, the conversation and the question being typed stay as they are.
                self.settings.pdf_first = !self.settings.pdf_first;
                self.save_settings(cx);
            }
            Cmd::PdfSplitFree(free) => self.set_split_free(free, cx),
            Cmd::FloatPdfTools(on) => {
                // Only where the tools are drawn changes; a tool in use stays in use.
                self.settings.pdf_tools_floating = on;
                self.save_settings(cx);
            }
            Cmd::FloatChat(on) => self.float_chat(on, window, cx),
            Cmd::FoldChat(fold) => self.fold_chat(fold, window, cx),
            Cmd::PdfNext => {
                let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
                // Three columns already, none of them the next page: nothing can come, and the way that is left is said.
                let nowhere = { let view = pdf.read(cx); view.full() && !view.next_shown() };
                if nowhere { return self.say(t("已经有三栏了。点一栏左上角的标签，可以让它改为显示下一页。"), cx) }
                pdf.update(cx, |pdf, cx| pdf.toggle_next(cx));
            }
            Cmd::PdfTurn => {
                if let Some(pdf) = self.lib.as_ref().filter(|lib| lib.tab == Tab::Pdf || lib.split).and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.turn_page(None, cx)) }
            }
            Cmd::PdfOverview => {
                if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.toggle_overview(cx)) }
            }
            Cmd::PdfFind(on) => {
                if let Some(pdf) = self.lib.as_ref().filter(|lib| lib.selected.is_some() && lib.pdf_on_show()).and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.show_finder(on, window, cx)) }
            }
            Cmd::AskPdfPage => {
                let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
                let (page, count) = { let view = pdf.read(cx); (view.current_page(), view.page_count()) };
                if count == 0 { return }
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                // The page read at, selected: a number typed takes its place.
                let at = page.to_string();
                let page = self.modal_input("页码", &at, false, window, cx);
                page.update(cx, |input, cx| input.select_range(0..at.len(), cx));
                page.read(cx).focus(window);
                self.modal = Some(Modal::PdfPage { page, count });
            }
            Cmd::AskPdfZoom => {
                let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
                if pdf.read(cx).page_count() == 0 { return }
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                // The size in force, selected: a number typed takes its place.
                let at = format!("{}", pdf.read(cx).percent().round());
                let percent = self.modal_input("缩放比例", &at, false, window, cx);
                percent.update(cx, |input, cx| input.select_range(0..at.len(), cx));
                percent.read(cx).focus(window);
                self.modal = Some(Modal::PdfZoom(percent));
            }
            Cmd::PdfZoom(to) => {
                if let Some(lib) = self.lib.as_mut().filter(|lib| lib.tab == Tab::Pdf || lib.split) && let Some(pdf) = lib.pdf.clone() {
                    // A fit chosen is the one the next paper opens at; a percentage stays with this paper.
                    lib.zoom = pdf.update(cx, |pdf, cx| {
                        pdf.zoom_to(to, cx);
                        pdf.zoom()
                    })
                    .carried(lib.zoom);
                }
            }
            Cmd::ToggleFold(fold) => self.toggle_fold(fold, window, cx),
            Cmd::ToggleTranslation => {
                if let Some(lib) = self.lib.as_mut() { lib.show_translation = !lib.show_translation }
                self.load_title_translations();
                self.translate_selected(true, cx);
            }
            Cmd::RetryTranslation => self.translate_selected(true, cx),
            Cmd::TranslatePapers(ids, field) => self.translate_batch(ids, field, cx),
            Cmd::StopBatchTranslation => {
                if let Some(run) = self.lib.as_mut().and_then(|lib| lib.translation_run.as_mut()) { run.batch.stop() }
            }
            Cmd::ToggleFacing => {
                // A translation beside the pages is a column more: with three there, say so instead of turning 译文 on to no effect.
                let full = !self.settings.facing_in_place && self.lib.as_ref().is_some_and(|lib| !lib.facing && lib.pdf.as_ref().is_some_and(|pdf| pdf.read(cx).full()));
                if full { return self.say(t("已经有三栏了：先关掉一栏，或在某一栏的标签里选「显示译文」。"), cx) }
                self.toggle_facing(cx)
            }
            Cmd::PdfMap => {
                let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
                if self.ensure_map(&pdf, cx).is_none() { return }
                self.join_for_map(&pdf, cx);
                if !pdf.update(cx, |pdf, cx| pdf.toggle_map(cx)) { self.say(t("已经有三栏了：先关掉一栏，或在某一栏的标签里选「显示导图」。"), cx) }
            }
            Cmd::FacingRun => self.run_facing(cx),
            Cmd::FacingRunPane(paper) => self.run_pinned_facing(&paper, cx),
            Cmd::FacingStop => self.stop_facing(cx),
            Cmd::SaveFacing(file, word) => self.save_facing(&file, word, None, cx),
            Cmd::DismissBatchTranslation => {
                if let Some(lib) = self.lib.as_mut().filter(|lib| lib.translation_run.as_ref().is_some_and(|run| !run.batch.running())) { lib.translation_run = None }
            }

            Cmd::Extract(what) => self.run_extract(what, window, cx),
            Cmd::Titles(what) => self.run_titles(what, window, cx),
            Cmd::Learn(what) => self.run_learn(what, window, cx),
            Cmd::Excerpt(what) => self.run_excerpts(what, window, cx),
            Cmd::Leaf(forward) => self.leaf(forward, window, cx),
            Cmd::ZoomDialog => {
                self.zoom_dialog(None, None, window, cx);
            }
            Cmd::ManageFields => self.fields_dialog(None, window, cx),
            Cmd::EditField(id) => self.fields_dialog(Some(id), window, cx),
            Cmd::DeleteField(id) => {
                self.change(cx, |lib| lib.store.delete_field(&id));
                self.fields_dialog(None, window, cx);
            }
            Cmd::MoveField(id, step) => {
                self.change(cx, |lib| lib.store.move_field(&id, step));
            }
            Cmd::ToggleFieldInTable(id) => {
                self.change(cx, |lib| {
                    let Some(mut field) = lib.fields.iter().find(|f| f.id == id).cloned() else { return Ok(()) };
                    field.in_table = !field.in_table;
                    lib.store.save_field(&mut field)
                });
            }
            Cmd::ToggleColumn(key) => {
                let hidden = &mut self.settings.columns_hidden;
                match hidden.iter().position(|k| *k == key) {
                    Some(i) => drop(hidden.remove(i)),
                    None => hidden.push(key),
                }
                self.save_settings(cx);
            }
            Cmd::ResetColumnWidths => {
                self.settings.column_widths.clear();
                self.save_settings(cx);
            }
            Cmd::AddPreset => {
                self.change(cx, |lib| {
                    // BiblioCell's single-cell fields, as a starting point. A field's name and options are the person's from here on: they are made in the interface's language.
                    for (name, kind, options) in [("物种", FieldKind::Tags, vec![]), ("组织", FieldKind::Tags, vec![]), ("测序类型", FieldKind::Tags, vec!["scRNA-seq", "snRNA-seq", "scATAC-seq", "Multiome", "空间转录组"]), ("测序平台", FieldKind::Tags, vec!["10x Genomics Chromium", "BD Rhapsody", "Smart-seq2"])] {
                        if lib.fields.iter().any(|f| f.name == name || f.name == t(name)) { continue }
                        lib.store.save_field(&mut FieldDef { name: t(name).into(), kind, options: options.into_iter().map(|option| t(option).to_string()).collect(), in_table: name == "物种", ..Default::default() })?;
                    }
                    Ok(())
                });
            }

            Cmd::Ask(paper) => self.ask(paper, cx),
            Cmd::Offer(talk, pressed) => {
                let Some((_, offer)) = self.lib.as_mut().and_then(|lib| lib.chat_mut(talk).offer.take()) else { return };
                // Put away in a conversation not yet a library, it does not give way to the window's own card of 建成文献库: that is 稍后 as well.
                if pressed.is_none() && self.in_draft() { return self.run(Cmd::Draft(crate::draft::Do::Later), window, cx) }
                let Some(action) = pressed.and_then(|n| offer.actions.get(n)).filter(|action| self.offer_fits(action)) else { return cx.notify() };
                let draft = self.lib.as_ref().map(|lib| lib.info.id.clone()).filter(|_| self.in_draft());
                let cmd = match action.kind.as_str() {
                    "reply" => Cmd::Suggest(talk, action.arg.clone()),
                    "promote_library" => match draft { Some(id) => Cmd::Draft(crate::draft::Do::Promote(id)), None => return },
                    "find_pdfs" => Cmd::FindPdfs(None),
                    _ => Cmd::SetPage(Page::from_key(&action.arg)),
                };
                self.run(cmd, window, cx);
            }
            Cmd::Suggest(paper, question) => {
                if let Some(lib) = self.lib.as_ref() {
                    lib.chat(paper).input.update(cx, |input, cx| input.set_text(&question, cx));
                }
                self.ask(paper, cx);
            }
            Cmd::StartCommand(name) => {
                if let Some(lib) = self.lib.as_ref() {
                    lib.library_chat.input.update(cx, |input, cx| input.set_text(&format!("/{name} "), cx));
                    lib.library_chat.input.read(cx).focus(window);
                }
                self.chat_input(Talk::Library, InputEvent::Changed, cx);
            }
            Cmd::NewChat(paper) => {
                // The library's or a paper's conversation, answering, goes on off screen (历史 takes it up again); the
                // manuscript's answer still arriving is stopped first, so that what there is of it is kept.
                let aside = paper != Talk::Write && self.lib.as_ref().is_some_and(|lib| lib.chat(paper).busy);
                if aside { self.chat_aside(paper, cx) } else { self.stop_chat(paper, cx) }
                // Coming back to this paper is coming back to the new conversation.
                if paper == Talk::Paper { self.forget_paper_talk() }
                // A conversation whose last save failed is tried once more; if that fails too, it says so itself.
                if self.lib.as_ref().is_some_and(|lib| !lib.chat(paper).kept) { self.save_chat(paper, cx) }
                let mut kept = false;
                if let Some(lib) = self.lib.as_mut() {
                    let chat = chat_of!(lib, paper);
                    kept = chat.kept;
                    chat.reset(cx);
                    chat.input.read(cx).focus(window);
                    // A new conversation with the library is about the list on show again.
                    if paper == Talk::Library { lib.scope_reset(cx) }
                }
                if aside { self.say(t("上一段对话还在后台回答，在「历史」里可以找到。"), cx) } else if kept { self.say(t("上一段对话已保存，在「历史」里可以找到。"), cx) }
            }
            Cmd::StopChat(paper) => self.stop_chat(paper, cx),
            Cmd::SendNow(talk, id) => self.send_now(talk, id, cx),
            Cmd::Unqueue(talk, id) => self.unqueue(talk, id, window, cx),
            Cmd::ToggleHistory(paper) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let listed = if lib.chat(paper).history.is_none() { lib.list_history(paper).map(Some) } else { Ok(None) };
                let list = match listed {
                    Ok(list) => list,
                    Err(err) => return self.fail(format!("{err:#}"), cx),
                };
                // The list opens unsearched, with the keyboard in its search; closed, the keyboard is the box's again.
                let chat = lib.chat_mut(paper);
                chat.history = list;
                chat.history_find.update(cx, |input, cx| input.set_text("", cx));
                chat.history_hits = None;
                if chat.history.is_some() { chat.history_find.read(cx).focus(window) } else { chat.input.read(cx).focus(window) }
            }
            Cmd::HistoryAll(paper, all) => {
                let Some(lib) = self.lib.as_mut().filter(|lib| lib.history_spans(paper) && lib.chat(paper).history.is_some()) else { return };
                lib.history_all = all;
                match lib.list_history(paper) {
                    Ok(list) => lib.chat_mut(paper).history = Some(list),
                    Err(err) => return self.fail(format!("{err:#}"), cx),
                }
                lib.chat(paper).history_find.read(cx).focus(window);
            }
            Cmd::ClearHistoryFind(paper) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    chat.history_find.update(cx, |input, cx| input.set_text("", cx));
                    chat.history_hits = None;
                    chat.history_find.read(cx).focus(window);
                }
            }
            Cmd::AskRenameChat(paper, id) => {
                let Some(title) = self.lib.as_ref().and_then(|l| l.chat(paper).history.as_ref()?.iter().find(|c| c.id == id).map(|c| c.title.clone())) else { return };
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let name = self.modal_input("对话的名称", &title, false, window, cx);
                name.read(cx).focus(window);
                self.modal = Some(Modal::RenameChat { talk: paper, id, name });
            }
            // A row of 全部对话 that is another's is taken up in its own place: the paper selected with its conversation, or the library's page.
            Cmd::OpenChat(paper, id) if self.lib.as_ref().is_some_and(|lib| lib.chat(paper).history.as_ref().and_then(|list| list.iter().find(|c| c.id == id)).is_some_and(|c| lib.talk_about(paper).is_none_or(|about| about != c.paper_id))) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let owner = lib.chat(paper).history.as_ref().and_then(|list| list.iter().find(|c| c.id == id)).map(|c| c.paper_id.clone()).unwrap_or_default();
                lib.chat_mut(paper).history = None;
                if owner.is_empty() {
                    // Asked about, the paper has the window: out of that first, so the library's page is on show.
                    if self.asking(window) { self.run(Cmd::LeaveAsk, window, cx) }
                    self.run(Cmd::SetPage(Page::Ask), window, cx);
                    self.run(Cmd::OpenChat(Talk::Library, id), window, cx);
                } else {
                    // As a click in the list: the paper selected, its PDF or record following; then its conversation, beside the list.
                    if self.lib.as_ref().is_some_and(|lib| lib.page == Page::Ask) { self.run(Cmd::SetPage(Page::Papers), window, cx) }
                    // It was a conversation with that paper alone, and papers side by side have one of their own (#194): those kept
                    // beside are let go, the paper itself staying where it is read when it is one of them.
                    self.work_in_pane(&owner, cx);
                    let beside: Vec<String> = self.lib.as_ref().map(|lib| lib.pins.iter().map(|pin| pin.paper.clone()).collect()).unwrap_or_default();
                    for paper in beside { self.unpin(&paper, cx) }
                    if let Some(lib) = self.lib.as_mut() { lib.keep = false }
                    self.select(Some(owner), window, cx);
                    self.run(Cmd::SetTab(Tab::Ask), window, cx);
                    self.run(Cmd::OpenChat(Talk::Paper, id), window, cx);
                }
            }
            Cmd::OpenChat(paper, id) => {
                // The conversation on show (answering, or come back to with its papers as it stood): 历史 only closes over it.
                let here = self.lib.as_ref().is_some_and(|lib| !id.is_empty() && lib.chat(paper).id == id);
                if here {
                    if let Some(lib) = self.lib.as_mut() { lib.chat_mut(paper).history = None }
                } else {
                    // The library's or a paper's conversation, answering, goes on off screen as another is taken up; one off screen is taken up as it stands.
                    if paper != Talk::Write && self.lib.as_ref().is_some_and(|lib| lib.chat(paper).busy) { self.chat_aside(paper, cx) } else { self.stop_chat(paper, cx) }
                    if paper == Talk::Write || !self.take_aside(paper, &id) { self.open_chat(paper, &id, cx) }
                }
                if let Some(lib) = self.lib.as_ref() { lib.chat(paper).input.read(cx).focus(window) }
            }
            // Taken up as any other (in its own place when it is another's), then put at the thing said.
            Cmd::OpenChatAt(paper, id, at) => {
                self.run(Cmd::OpenChat(paper, id.clone()), window, cx);
                self.chat_goto(&id, at, cx);
            }
            Cmd::AskRemoveChat(paper, id) => {
                let Some(title) = self.lib.as_ref().and_then(|l| l.chat(paper).history.as_ref()?.iter().find(|c| c.id == id).map(|c| c.title.clone())) else { return };
                // A review is reached through its conversation alone, so it goes with it: say so first.
                let reviewed = self.lib.as_ref().is_some_and(|l| l.store.review_for_conversation(&id).is_ok_and(|review| review.is_some()));
                self.modal_error.clear();
                let warning = if reviewed { t("\n\n这次对话的综述记录（写作要求、大纲、正文和证据）会一起删除；已经存为稿件的内容不受影响。") } else { "" };
                self.modal = Some(Modal::Confirm { title: t("删除这次对话？").into(), message: tf!("「{title}」连同其中的图片会从这个文献库的历史对话里删除，不能恢复。文献库里的文献不受影响。{warning}", "“{title}” and its images will be permanently removed from this library's chat history. Papers are kept.{warning}"), action: t("删除").into(), cmd: Cmd::RemoveChat(paper, id) });
            }
            Cmd::RemoveChat(paper, id) => {
                if let Some(lib) = self.lib.as_mut() {
                    let result = lib.store.remove_conversation(&id).and_then(|()| lib.list_history(paper));
                    // The conversation in hand, once removed, would only be saved again with the next answer;
                    // the papers it was kept to go with it, as for any new conversation.
                    // Removed from 全部对话, it may be in the other place's hands.
                    for place in [Talk::Library, Talk::Paper, Talk::Write] {
                        if lib.chat(place).id != id { continue }
                        if place == Talk::Library { lib.scope_reset(cx) }
                        let chat = lib.chat_mut(place);
                        let listed = chat.history.take();
                        chat.reset(cx);
                        chat.history = listed;
                    }
                    // One answering off screen goes with it: what still arrives for it finds nothing. Its papers come back to an empty one.
                    lib.aside.retain(|(_, chat)| chat.id != id);
                    lib.paper_talks.retain(|_, kept| *kept != id);
                    lib.left_talks.retain(|left| left.id != id);
                    let chat = lib.chat_mut(paper);
                    match result {
                        Ok(list) => chat.history = Some(list),
                        Err(err) => self.fail(format!("{err:#}"), cx),
                    }
                }
                self.run(Cmd::CloseModal, window, cx);
            }
            Cmd::PickMention(place, at) => {
                self.pick_mention(place, at, cx);
                if let Some(input) = self.mention_box(place) { input.read(cx).focus(window) }
            }
            Cmd::MentionPaper(talk, id) => self.mention_paper(talk, &id, window, cx),
            Cmd::MentionTag(tag) => self.mention_tag(tag, window, cx),
            Cmd::MentionSection(manuscript, section) => self.mention_section(manuscript, section, window, cx),
            Cmd::MentionFigure(value) => self.mention_figure(value, window, cx),
            Cmd::PickSlash(place, at) => {
                self.pick_slash(place, at, cx);
                if let Some(input) = self.mention_box(place) { input.read(cx).focus(window) }
            }
            Cmd::AttachImages(paper) => {
                // The assistant of the library also takes a Word file, to restyle its citations, and a PowerPoint file, as the
                // reference slides are made after; in a conversation not yet made a library a Word file is a manuscript to
                // review and a PDF a paper, taken in as a drop takes them.
                let documents = paper == Talk::Library;
                let draft = documents && self.in_draft();
                let extensions: Vec<SharedString> = crate::picture::KINDS.into_iter().chain(if documents { ["docx", "pptx", "potx"].as_slice() } else { [].as_slice() }.iter().copied()).chain(draft.then_some("pdf")).map(SharedString::from).collect();
                let picked = self.pick_paths(Pick::ChatFile, Choose::Files, if draft { t("添加图片、Word、PowerPoint 文件或 PDF") } else if documents { t("添加图片、Word 或 PowerPoint 文件") } else { t("添加图片") }, Some(extensions), cx);
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picked.await {
                        this.update(cx, |this, cx| {
                            let (files, pictures): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| documents && (crate::comments::is_word(path) || crate::comments::is_deck(path) || (draft && crate::draft::starts_one(path))));
                            if draft && !files.is_empty() { this.import_paths(files, cx) } else if !files.is_empty() { this.attach_documents(paper, files, cx) }
                            if !pictures.is_empty() { this.attach_images(paper, pictures.into_iter().map(Picture::File).collect(), cx) }
                        })
                        .ok();
                    }
                })
                .detach();
            }
            Cmd::RemoveDocument(paper, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    if at < chat.documents.len() { chat.documents.remove(at); }
                }
            }
            Cmd::PasteToText(place, id) => self.paste_to_text(place, &id, window, cx),
            Cmd::RemovePaste(place, id) => self.remove_paste(place, &id, cx),
            Cmd::TogglePastePreview(place, id) => self.toggle_paste_preview(place, &id, cx),
            Cmd::ToggleMessage(talk, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(talk);
                    if !chat.expanded_messages.remove(&at) { chat.expanded_messages.insert(at); }
                }
            }
            Cmd::TogglePastedFile(talk, at, file_at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(talk);
                    if !chat.pasted_open.remove(&(at, file_at)) { chat.pasted_open.insert((at, file_at)); }
                }
            }
            Cmd::RemoveAttachment(paper, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    if at < chat.attachments.len() { chat.attachments.remove(at); }
                }
            }
            Cmd::RemoveQuote(paper, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    if at < chat.quotes.len() { chat.quotes.remove(at); }
                }
            }
            Cmd::RemovePassage(talk, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(talk);
                    if at < chat.passages.len() { chat.passages.remove(at); }
                    // The question goes on being typed.
                    chat.input.read(cx).focus(window);
                }
            }
            Cmd::AnswerTools(paper, consent) => {
                let Some(pending) = self.lib.as_mut().and_then(|lib| {
                    // Answered: what the conversation that writes had put in a section's place for the answer goes.
                    if paper == Talk::Write { lib.writing.agent.proposal = None }
                    let chat = lib.chat_mut(paper);
                    if consent == Consent::Always { chat.allow_changes = true }
                    chat.pending.take()
                }) else {
                    return;
                };
                if consent == Consent::Deny { self.execute_tools(paper, pending.calls, pending.first, false, cx) } else { self.place_outputs(paper, pending.calls, pending.first, 0, cx) }
            }
            Cmd::ToggleTools(paper, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    if !chat.tools_open.remove(&at) { chat.tools_open.insert(at); }
                }
            }
            Cmd::ToggleCompacted(talk) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(talk);
                    chat.compacted_open = !chat.compacted_open;
                    // A summary under all that was said unfolds below the fold.
                    if chat.compacted_open && chat.compacted.as_ref().is_some_and(|compacted| compacted.at >= chat.messages.len()) { chat.scroll.scroll_to_bottom() }
                }
            }
            Cmd::AnswerToManuscript(question, answer) => self.answer_to_manuscript(question, answer, window, cx),
            Cmd::InsertInto(section, text) => self.insert_into_section(section, text, cx),
            Cmd::StartReview => self.start_review(cx),
            Cmd::ReviewToManuscript => self.review_to_manuscript(window, cx),
            Cmd::ToggleReview => {
                if let Some(lib) = self.lib.as_mut() { lib.library_chat.review_open = !lib.library_chat.review_open && lib.library_chat.review.is_some() }
            }
            Cmd::Review(what, text) => self.review_do(what, text, cx),
            Cmd::EditReviewText(what) => self.edit_review_text(what, window, cx),
            Cmd::AskRemoveReviewSection(name) => {
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tf!("删除综述记录中的「{name}」？", "Delete “{name}” from the review record?"), message: t("这一节会从综述记录中移除，它的引用带来的、你还没有判断过的证据也一起移除。已创建的稿件不受影响。").into(), action: t("删除").into(), cmd: Cmd::RemoveReviewSection(name) });
            }
            Cmd::RemoveReviewSection(name) => {
                self.review_apply(wisp_core::review::ReviewAction::RemoveSection { name }, t("这一节已从综述记录中移除"), cx);
                self.run(Cmd::CloseModal, window, cx);
            }
            Cmd::EditReviewEvidence(id, claim) => self.edit_review_evidence(id, claim, window, cx),
            Cmd::PickEvidencePaper(id) => {
                if let Some(Modal::ReviewEvidence(form)) = self.modal.as_mut() { form.paper_id = id }
            }
            Cmd::PickEvidenceSource(source) => {
                if let Some(Modal::ReviewEvidence(form)) = self.modal.as_mut() { form.source = source }
            }
            Cmd::PickEvidenceSection(section) => {
                if let Some(Modal::ReviewEvidence(form)) = self.modal.as_mut() { form.section = section }
            }
            Cmd::JudgeReviewEvidence(id, judgment) => {
                use wisp_core::review::{EvidenceJudgment, ReviewAction};
                // The judgment a row already has, clicked again, is taken back.
                let has = self.lib.as_ref().and_then(|lib| lib.library_chat.review.as_ref()?.evidence_rows.iter().find(|row| row.id == id).map(|row| row.judgment == judgment && row.source_current));
                let judgment = if has == Some(true) { EvidenceJudgment::Unreviewed } else { judgment };
                self.review_apply(ReviewAction::JudgeEvidence { id, judgment }, "", cx);
            }
            Cmd::AskRemoveReviewEvidence(id) => {
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: t("删除这条证据记录？").into(), message: t("这条论断与来源的关联会从综述记录中移除，文献和正文不受影响。").into(), action: t("删除").into(), cmd: Cmd::RemoveReviewEvidence(id) });
            }
            Cmd::RemoveReviewEvidence(id) => {
                self.review_apply(wisp_core::review::ReviewAction::RemoveEvidence { id }, t("证据记录已删除"), cx);
                self.run(Cmd::CloseModal, window, cx);
            }
            Cmd::Credits => self.open_credits(cx),
            Cmd::PackageOut(pdfs) => self.package_out(pdfs, cx),
            Cmd::PackageIn => self.package_in(cx),
            Cmd::ShareTo => self.share_to(cx),
            Cmd::ShareSync => self.share_round(false, cx),
            Cmd::ShareLeave => self.share_leave(cx),
            Cmd::ShareJoin => self.share_join(window, cx),
            Cmd::ServerAsk => self.server_ask(window, cx),
            Cmd::ServerLeave => self.server_leave(cx),
            Cmd::MemberColor(color) => {
                self.settings.member_color = color;
                self.save_settings(cx);
                self.me_changed();
            }
            Cmd::CopyText(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.say(t("已复制"), cx);
            }
            Cmd::CopyDiagram(source) => {
                // Drawn anew for a white page and three times as fine: not on the thread that draws the window.
                cx.spawn(async move |this, cx| {
                    let png = cx.background_executor().spawn(async move { crate::diagram::png(&source) }).await;
                    this.update(cx, |this, cx| match png {
                        Ok(bytes) => {
                            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes)));
                            this.say(t("图片已复制"), cx);
                        }
                        Err(err) => this.fail(tf!("这张图画不出来：{err}", "This diagram cannot be drawn: {err}"), cx),
                    })
                    .ok();
                })
                .detach();
            }
            Cmd::PreviewImage(image) => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let (width, height) = crate::picture::dimensions(&image.bytes).unwrap_or((0, 0));
                self.modal = Some(Modal::ImagePreview { image, width, height });
            }
            Cmd::CopyImage(image) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&image));
                self.say(t("图片已复制"), cx);
            }
            Cmd::Retract(talk, at) => self.retract(talk, at, window, cx),
            Cmd::Regenerate(talk, at) => self.regenerate(talk, at, cx),
            Cmd::Fork(talk, at) => self.fork_chat(talk, at, cx),
            Cmd::Unretract(talk) => self.unretract(talk, cx),
            Cmd::CopySelected => {
                if let Some(text) = self.picked.as_ref().map(|picked| picked.chosen().to_string()).filter(|text| !text.is_empty()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.say(t("已复制"), cx);
                }
            }
            Cmd::RenameTag(tag) => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let name = self.modal_input("标签的新名字", &tag, false, window, cx);
                name.read(cx).focus(window);
                self.modal = Some(Modal::Tag { tag, name });
            }
            Cmd::AskRemoveTag(tag) => {
                // A parent goes with its branch: how many tags that is and how many papers hold one is said before anything is done.
                let (tags, count) = self.lib.as_ref().map_or((0, 0), |lib| filter::branch_use(&lib.papers, &tag));
                self.modal_error.clear();
                let (title, message) = if tags > 1 {
                    (tf!("去掉「{tag}」和它下面的标签？", "Remove “{tag}” and the tags under it?"), tf!("「{tag}」这一支一共 {tags} 个标签，会从 {count} 篇文献上去掉。文献本身不动。", "The branch “{tag}” is {tags} tags. They will be removed from {count} papers. The papers are kept."))
                } else {
                    (tf!("去掉标签「{tag}」？", "Remove tag “{tag}”?"), tf!("它会从 {count} 篇文献上去掉。文献本身不动。", "It will be removed from {count} papers. The papers are kept."))
                };
                self.modal = Some(Modal::Confirm { title, message, action: t("去掉标签").into(), cmd: Cmd::RemoveTag(tag) });
            }
            Cmd::RemoveTag(tag) => {
                self.modal = None;
                let tags = self.lib.as_ref().map_or(0, |lib| filter::branch_use(&lib.papers, &tag).0);
                if self.retag(&tag, None, cx) { self.say(if tags > 1 { tf!("{tags} 个标签已去掉。", "{tags} tags removed.") } else { t("标签已去掉。").to_string() }, cx) }
            }
            Cmd::AnswerToNote(question, answer) => {
                let Some(lib) = self.lib.as_ref() else { return };
                let Some(paper_id) = lib.selected.clone() else { return };
                let note = ai::note_from_answer(&question, &answer, lib.paper_chat.sources(), &paper_id, &time::date_text(&time::now_iso()), crate::i18n::is_english());
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let text = cx.new(|cx| TextInput::new("要记下的内容", cx).multiline(8).with_text(&note));
                text.read(cx).focus(window);
                self.modal = Some(Modal::Note { paper_id, text });
            }
            Cmd::PickText(paper, at, pointer, place) => {
                use crate::markdown::Pointer;
                let Some(lib) = self.lib.as_mut() else { return };
                // The keyboard goes to the window, so that copying finds the selection and not a text box.
                if matches!(pointer, Pointer::Down | Pointer::Word) {
                    window.focus(&self.focus);
                    self.picked = None;
                }
                // One selection at a time: starting one in a conversation ends the other's.
                if matches!(pointer, Pointer::Down | Pointer::Word) {
                    for other in [Talk::Library, Talk::Paper, Talk::Write].into_iter().filter(|other| *other != paper) { lib.chat_mut(other).picked = None }
                }
                let chat = lib.chat_mut(paper);
                match (pointer, chat.picked.as_mut()) {
                    (Pointer::Down, _) => (chat.picked, chat.spot) = (Some((at, place, place, true)), None),
                    // By the rule of every text read (`select::word_at`). Done at once and not held: the hand's slip
                    // between the press and the release would else be a drag that cuts the word short.
                    (Pointer::Word, _) => {
                        let Some(ChatItem::Answer(answer)) = chat.messages.get(at) else { return };
                        let word = crate::markdown::texts(answer).get(place.0).map(|piece| crate::select::word_at(piece, place.1)).filter(|word| !word.is_empty() && crate::markdown::text_between(answer, (place.0, word.start), (place.0, word.end)).trim() != "");
                        (chat.picked, chat.spot) = (word.map(|word| (at, (place.0, word.start), (place.0, word.end), false)), None);
                    }
                    (Pointer::Drag, Some((answer, _, to, true))) if *answer == at => *to = place,
                    (Pointer::Up, Some((_, from, to, held))) if *held => {
                        *held = false;
                        // A click selects nothing.
                        if from == to { chat.picked = None }
                    }
                    _ => {}
                }
            }
            Cmd::CopyPicked(paper) => {
                if let Some(text) = self.lib.as_ref().and_then(|lib| lib.chat(paper).picked_text()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.say(t("已复制"), cx);
                }
            }
            Cmd::QuotePicked(paper) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let chat = lib.chat_mut(paper);
                let Some(text) = chat.picked_text() else { return };
                chat.picked = None;
                // What the assistant said, as a quotation in the box: its words, marked as such, before the reader's own.
                let quoted: String = text.lines().map(|line| format!("> {line}\n")).collect();
                // Put after the draft as one step of its Undo, the caret at the end for the question.
                chat.input.update(cx, |input, cx| {
                    let (kept, end) = (input.text().trim_end().len(), input.text().len());
                    input.replace_range(kept..end, &if kept == 0 { format!("{quoted}\n") } else { format!("\n\n{quoted}\n") }, cx);
                    let end = input.text().len();
                    input.select_range(end..end, cx);
                });
                chat.input.read(cx).focus(window);
            }
            Cmd::ToggleMaterials => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.library_chat.materials_open = !lib.library_chat.materials_open;
                    // The panel is a place to search: its box has the keyboard while it is open, the question's after.
                    if lib.library_chat.materials_open { lib.scope_find.read(cx).focus(window) } else { lib.library_chat.input.read(cx).focus(window) }
                }
            }
            Cmd::Scope(what) => self.scope(what, cx),
            Cmd::ToggleSources(paper, at) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(paper);
                    if !chat.sources_open.remove(&at) { chat.sources_open.insert(at); }
                }
            }
            Cmd::GotoCited(paper, label, file, page, quote) => {
                let Some(lib) = self.lib.as_ref() else { return };
                let chat = lib.chat(paper);
                let Some(source) = chat.sources().iter().find(|source| source.label == label).cloned() else { return self.fail(tf!("这次对话里没有 {label} 这篇文献。", "Paper {label} is not in this conversation."), cx) };
                // Read in another library: that library is opened at the paper and the page cited. The conversation is kept
                // as it is and found again from the home page (最近对话); one still answering goes on off screen.
                if !source.library.is_empty() {
                    if !self.libraries.iter().any(|info| info.id == source.library && !info.draft) { return self.fail(tf!("文献库「{}」已经不在了。", "The library “{}” is no longer there.", source.library_name), cx) }
                    self.open_library(&source.library, window, cx);
                    if self.lib.as_ref().is_none_or(|lib| lib.info.id != source.library) { return }
                    if self.lib.as_ref().is_some_and(|lib| lib.paper(&source.paper_id).is_none()) { return self.fail(tf!("这篇文献已经不在文献库「{}」里了。", "This paper is no longer in the library “{}”.", source.library_name), cx) }
                    return self.run(Cmd::GotoFile(source.paper_id, None, page, quote), window, cx);
                }
                let id = source.paper_id;
                // Where the sentence was found, when it is not where the answer says.
                let page = match chat.checks.get(&(label, file, page, quote.clone())) {
                    Some(ai::Quoted::Elsewhere(at) | ai::Quoted::Begins(at, _)) => Some(*at),
                    _ => page,
                };
                let file = file.and_then(|n| lib.attachments(&id).get(n - 1).map(|f| f.id.clone()));
                self.run(Cmd::GotoFile(id, file, page, quote), window, cx);
            }
            Cmd::GotoSource(id, page, quote) => self.run(Cmd::GotoFile(id, None, page, quote), window, cx),
            Cmd::GotoFile(id, file, page, quote) => {
                // The file cited is the one shown: the main text, unless an attachment is named.
                if page.is_some() { self.show_file(&id, file, cx) }
                // Cited from the paper's own conversation: the PDF opens to its right, where the window has room.
                // (Among several papers side by side, the one cited is worked in where it is.)
                let mut beside = self.lib.as_ref().is_some_and(|lib| lib.tab == Tab::Ask && lib.talk_papers().contains(&id) && lib.pdf_file(&id).is_some()) && page.is_some();
                self.select(Some(id), window, cx);
                if beside {
                    self.run(Cmd::BesidePdf(true), window, cx);
                    // A window too small for the two side by side shows the PDF in the conversation's place.
                    beside = self.detail_width(window) >= crate::detail::SPLIT_MIN;
                }
                if let Some(page) = page && let Some(lib) = self.lib.as_mut() {
                    if !beside { lib.tab = Tab::Pdf }
                    self.ensure_pdf(cx);
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) {
                        pdf.update(cx, |pdf, cx| pdf.find(page, &quote, cx));
                    }
                }
            }

            Cmd::NewSearch => self.search_dialog(None, window, cx),
            Cmd::EditSearch(id) => self.search_dialog(Some(id), window, cx),
            Cmd::AskRemoveSearch(id) => {
                let Some(search) = self.lib.as_ref().and_then(|l| l.searches.iter().find(|s| s.id == id)) else { return };
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tf!("删除检索式「{}」？", "Delete search “{}”?", search.name), message: t("它导入过的文献和运行记录都会保留，只是不再运行这个检索式。").into(), action: t("删除").into(), cmd: Cmd::RemoveSearch(id) });
            }
            Cmd::RemoveSearch(id) => {
                self.change(cx, |lib| lib.store.remove_search(&id));
                self.run(Cmd::CloseModal, window, cx);
            }
            Cmd::TrySearch(id) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let Some(search) = lib.searches.iter().find(|s| s.id == id) else { return };
                let args = serde_json::json!({"source": search.kind, "query": search.query, "limit": 20});
                (lib.trial, lib.trial_check) = (Some((id.clone(), None)), None);
                let (kind, query, again) = (search.kind.clone(), search.query.clone(), id.clone());
                self.library_tool("search_online", args, cx, move |this, result, _| {
                    // Only when this trial is still the one on show.
                    if let Some(lib) = this.lib.as_mut() && let Some((shown, found)) = lib.trial.as_mut() && *shown == id { *found = Some(result) }
                });
                // Beside the newest records, the whole of its hits against what was decided.
                self.check_search(kind, query, cx, move |this, checked, _| {
                    if let Some(lib) = this.lib.as_mut().filter(|lib| lib.trial.as_ref().is_some_and(|(shown, _)| *shown == again)) { lib.trial_check = Some(checked) }
                });
            }
            Cmd::CloseTrial => {
                if let Some(lib) = self.lib.as_mut() { (lib.trial, lib.trial_check) = (None, None) }
            }
            Cmd::RunSearch(id) => self.run_saved_search(id, cx),
            Cmd::RunAllSearches => {
                let ids: Vec<String> = self.lib.as_ref().map(|l| l.searches.iter().filter(|s| s.enabled).map(|s| s.id.clone()).collect()).unwrap_or_default();
                for id in ids {
                    self.run(Cmd::RunSearch(id), window, cx);
                }
            }
            Cmd::AskUndoImport(id) => {
                let Some(batch) = self.lib.as_ref().and_then(|l| l.batches.iter().find(|b| b.id == id)) else { return };
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm {
                    title: t("撤销这次导入？").into(),
                    message: tf!("{}\n\n这次导入新增的 {} 篇文献里，还没有处理过的会移出文献库，记录另存在文献库文件夹的 removed 里，可以再导入；已经做过收录判断、读过、收藏、写过笔记、加过标签或附件、提过问、被稿件引用的会保留。", "{}\n\nOf {} papers added by this import, untouched papers leave the library; their records are set aside in the library folder under removed and can be imported again. Papers already screened, read, starred, annotated, tagged, given attachments, asked about or cited in a manuscript are kept.", crate::i18n::import_label(&batch.label), batch.added),
                    action: t("撤销导入").into(),
                    cmd: Cmd::UndoImport(id),
                });
            }
            Cmd::UndoImport(id) => {
                let mut undone = None;
                if self.change(cx, |lib| lib.store.undo_batch(&id).map(|done| undone = Some(done)))
                    && let Some(done) = undone
                {
                    let aside = if done.set_aside.is_empty() { String::new() } else { tf!("，记录另存在 {}", "; records set aside in {}", done.set_aside) };
                    self.say(if done.kept.is_empty() { tf!("已撤销：移出了 {} 篇{aside}", "Undone: {} papers removed{aside}", done.removed) } else { tf!("已撤销：移出了 {} 篇{aside}；保留了处理过的 {} 篇", "Undone: {} removed{aside}; {} edited papers kept", done.removed, done.kept.len()) }, cx);
                }
                self.run(Cmd::CloseModal, window, cx);
            }
            Cmd::PickSource(value) => {
                // Crossref takes no "all": its hits are ranked by relevance.
                if let Some(Modal::Search { kind, all, .. }) = self.modal.as_mut() {
                    if value == "crossref" { *all = false }
                    *kind = value;
                }
            }
            Cmd::SearchTakesAll(value) => {
                if let Some(Modal::Search { all, .. }) = self.modal.as_mut() { *all = value }
            }
            Cmd::TakeAllHits(id) => self.take_all_hits(id, window, cx),

            Cmd::SetAutoSync(hours) => {
                let Some(lib) = self.lib.as_mut() else { return };
                lib.info.auto_sync_hours = hours;
                if let Err(err) = libraries::save(&lib.info) { self.fail(format!("{err:#}"), cx) }
                self.libraries = libraries::list(&self.root);
            }
            Cmd::ToggleSearch(id) => {
                self.change(cx, |lib| {
                    let Some(mut search) = lib.searches.iter().find(|s| s.id == id).cloned() else { return Ok(()) };
                    search.enabled = !search.enabled;
                    lib.store.save_search(&mut search)
                });
            }
            Cmd::ScreenStart => self.screen_start("pending", None, cx),
            Cmd::ScreenRecheck(included) => self.screen_start(if included { "included" } else { "decided" }, None, cx),
            Cmd::AskTrashUnincluded => {
                let Some(lib) = self.lib.as_ref() else { return };
                let ids = lib.unincluded();
                if ids.is_empty() { return }
                let counts = wisp_core::screening::tally(ids.iter().filter_map(|id| lib.paper(id)).map(|p| p.screening.as_str()));
                let each: Vec<String> = SCREENINGS.iter().zip(counts).filter(|(_, n)| *n > 0).map(|((key, _), n)| format!("{} {n}", crate::i18n::label(&SCREENINGS, key))).collect();
                self.modal_error.clear();
                self.modal = Some(Modal::Confirm { title: tn!("把排除的 {n} 篇移到回收站？", "Move {n} to trash?", ids.len(), "excluded paper"), message: tf!("其中{}。它们的笔记、词条和 PDF 都留着，可以在回收站里恢复。", "Of them: {}. Their notes, fields and PDFs are kept, and they can be restored from the trash.", each.join(" · ")), action: t("移到回收站").into(), cmd: Cmd::TrashPapers(ids) });
            }
            Cmd::ScreenNextRound => self.screen_next_round(cx),
            Cmd::ScreenStop => {
                if let Some(lib) = self.lib.as_mut() {
                    // Answers still on their way belong to a run that is over.
                    lib.screen.run += 1;
                    lib.screen.todo.clear();
                    lib.screen.reading.clear();
                }
            }
            Cmd::ScreenFilter(filter) => {
                if let Some(lib) = self.lib.as_mut() { lib.screen.filter = filter }
            }
            Cmd::ScreenOrder(order) => self.screen_order(order, cx),
            Cmd::ScreenDecide(..) | Cmd::ScreenMode(_) | Cmd::ScreenGo(_) | Cmd::ScreenUndo | Cmd::ScreenAskOne(_) | Cmd::ScreenBeside => self.run_screen(cmd, window, cx),
            Cmd::AskUndoScreening(id) => self.ask_undo_screening(id, cx),
            Cmd::UndoScreening(id) => {
                self.modal = None;
                self.undo_screening(id, cx);
            }
            Cmd::ConfirmTick(_) | Cmd::ConfirmChoose(..) | Cmd::ConfirmPart(_) | Cmd::ConfirmTickAll(_) | Cmd::ConfirmSort | Cmd::ConfirmCursor(_) | Cmd::ConfirmClose | Cmd::ConfirmApply | Cmd::ConfirmUndo => self.run_confirm(cmd, window, cx),

            Cmd::OpenGuide(choosing) => {
                self.turn_page(Page::Guide, None, window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    lib.guide.choosing = choosing;
                    if !choosing { lib.guide.keywords.read(cx).focus(window) }
                }
            }
            Cmd::GuideSearch => {
                if let Some(lib) = self.lib.as_mut() {
                    lib.guide.choosing = false;
                    lib.guide.keywords.read(cx).focus(window);
                }
            }
            Cmd::GuideToggleSource(kind) => {
                if let Some(lib) = self.lib.as_mut() {
                    let kinds = &mut lib.guide.kinds;
                    // At least one database stays chosen.
                    if let Some(at) = kinds.iter().position(|k| *k == kind) { if kinds.len() > 1 { kinds.remove(at); } } else { kinds.push(kind) }
                }
            }
            Cmd::GuideGenerate => self.guide_generate(cx),
            Cmd::GuideToggleIdea(index) => {
                if let Some(idea) = self.lib.as_mut().and_then(|l| l.guide.ideas.get_mut(index)) { idea.chosen = !idea.chosen }
            }
            Cmd::GuideImport => {
                let Some(lib) = self.lib.as_mut() else { return };
                let mut saved = vec![];
                let mut failure = None;
                for entry in lib.guide.ideas.iter().filter(|entry| entry.chosen) {
                    // Named after what the search aims at, as far as a name may go.
                    let mut search = SavedSearch { kind: entry.idea.source.clone(), name: entry.idea.why.chars().take(40).collect(), query: entry.idea.query.clone(), max_results: wisp_core::sources::broad_limit(&entry.idea.source), enabled: true, ..Default::default() };
                    match lib.store.save_search(&mut search) {
                        Ok(()) => saved.push(search.id),
                        Err(err) => failure = Some(format!("{err:#}")),
                    }
                }
                if saved.is_empty() && failure.is_none() { return }
                // What was saved is on the searches page from here on.
                lib.guide.ideas.retain(|entry| !entry.chosen);
                self.turn_page(Page::Sources, None, window, cx);
                self.change(cx, |_| Ok(()));
                if let Some(err) = failure { self.fail(err, cx) }
                for id in saved {
                    self.run(Cmd::RunSearch(id), window, cx);
                }
            }

            Cmd::CloseModal => {
                // A file not imported: the next one waiting is asked about.
                if matches!(self.modal, Some(Modal::Headings(_))) { self.headings_done(false, cx) }
                if matches!(self.modal, Some(Modal::Headings(_))) { return cx.notify() }
                // A figure looked at from 资料库 gives the place back to it.
                let back = matches!(&self.modal, Some(Modal::Figure(form)) if form.back) && self.lib.as_ref().is_some_and(|lib| lib.page == Page::Write);
                // A paper looked at from 批量补全's table gives the place back to the table.
                let table = matches!(&self.modal, Some(Modal::Complete(form)) if form.back) && self.lib.as_ref().is_some_and(|lib| lib.completing.is_some());
                self.modal = if back { Some(Modal::WriteFigures) } else { table.then_some(Modal::CompleteMany) };
                self.modal_subscriptions.clear();
                self.figure_drag = None;
                // The piece a figure dialog was for is no longer shown on its page.
                self.sync_figure_frames(cx);
                window.focus(&self.focus);
            }
            Cmd::SubmitModal => self.submit_modal(window, cx),
            Cmd::CompletePaper(id) => self.complete_dialog(id, window, cx),
            Cmd::CompleteById(id) => self.complete_by_id_dialog(id, window, cx),
            Cmd::CompleteMany(action) => self.run_complete_many(action, window, cx),
            Cmd::CompleteChoose(at) => {
                self.modal_error.clear();
                let Some(Modal::Complete(form)) = self.modal.as_mut().filter(|modal| !matches!(modal, Modal::Complete(form) if form.by_id && at.is_none())) else { return };
                form.chosen = at.filter(|at| form.found.as_ref().is_some_and(|found| *at < found.candidates.len()));
                form.fields = match (form.chosen, self.lib.as_ref().and_then(|lib| lib.paper(&form.paper_id))) {
                    (Some(at), Some(paper)) => match &form.found.as_ref().unwrap().candidates[at] {
                        candidate if candidate.similarity >= complete::ALIKE_ENOUGH => complete::suggested(paper, &candidate.paper, form.placeholder),
                        _ => vec![],
                    },
                    _ => vec![],
                };
            }
            Cmd::CompleteField(key) => {
                let Some(Modal::Complete(form)) = self.modal.as_mut() else { return };
                match form.fields.iter().position(|taken| *taken == key) {
                    Some(at) => { form.fields.remove(at); }
                    None => form.fields.push(key),
                }
            }
            Cmd::PickColor(value) => self.pick_library_color(value, cx),
            Cmd::KeepColor => self.keep_typed_color(cx),
            Cmd::ColorPicker(open) => self.color_picker(open, window, cx),
            Cmd::ForgetColor(value) => self.forget_color(&value, cx),
            Cmd::PickKind(value) => {
                if let Some(Modal::Fields { kind, .. }) = self.modal.as_mut() { *kind = value }
            }
            Cmd::ToggleInTable => {
                if let Some(Modal::Fields { in_table, .. }) = self.modal.as_mut() { *in_table = !*in_table }
            }
            Cmd::PickOption(field, option) => {
                if let Some(Modal::Paper(form)) = self.modal.as_mut() {
                    if form.selects.get(&field) == Some(&option) { form.selects.remove(&field); } else { form.selects.insert(field, option); }
                }
            }
        }
        // A conversation not yet made a library has one page, its conversation: whatever asked for another (a view,
        // a filter, a search, the import of a file) leaves it where it is (`draft.rs`).
        if let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.draft && lib.page != Page::Ask) { lib.page = Page::Ask }
    }

    pub fn dismiss(&mut self, action: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
        } else if self.bell.open {
            self.bell.open = false;
            cx.notify();
        } else if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.modal.as_ref().is_some_and(|modal| matches!(modal, Modal::Figure(form) if form.beside_page())) && !self.figure_dialog_focused(window, cx) {
            // The figure dialog standing beside the page: Esc on the page (a selection copied from) does not put away what was written.
        } else if let Some(Modal::Excerpt(form)) = self.modal.as_mut().filter(|modal| matches!(modal, Modal::Excerpt(form) if form.picking)) {
            // The list of figures to link, open inside the dialog: folded up before the dialog goes.
            form.picking = false;
            window.focus(&self.focus);
        } else if self.modal.is_some() {
            self.run(Cmd::CloseModal, window, cx);
        } else if self.dismiss_font_picker(window, cx) || self.settings_up(cx) {
        } else if self.settings_view.is_some() {
            self.close_settings(window, cx);
        } else if self.voice.is_recording() {
            self.voice_cancel(cx);
        } else if self.tutorials.is_some() && self.lib.is_none() {
            self.run(Cmd::Tutorial(crate::tutorial::Do::Close), window, cx);
        } else if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()).filter(|pdf| pdf.read(cx).overview_open()) {
            // 页面总览 was opened from the bar, so the viewer need not have the keyboard: it is put away before the paper is.
            pdf.update(cx, |pdf, cx| pdf.toggle_overview(cx));
        } else if self.home.open && self.home.pastes.iter().any(|p| p.preview_open) {
            for paste in &mut self.home.pastes { paste.preview_open = false }
        } else if (self.lib.is_none() && self.home.open || self.in_draft() && self.home.listing) && self.talks_searching(cx) {
            // 最近对话's search: what is typed goes first, then the page (or, in a conversation, the list).
            self.run(Cmd::Draft(crate::draft::Do::ClearFind), window, cx);
        } else if self.in_draft() && self.home.listing {
            self.run(Cmd::Draft(crate::draft::Do::History), window, cx);
        } else if self.lib.is_none() && self.home.open {
            // The assistant's page goes back to the home page; what is in its box stays.
            self.run(Cmd::GoHome, window, cx);
        } else if self.home.talks.every.is_some() && self.lib.is_none() {
            // 所有对话: its search first, then the page.
            self.talks_up(window, cx);
        } else if self.collected.is_some() && self.lib.is_none() {
            // 收藏 of every library: its search first, then the page.
            self.collected_up(window, cx);
        } else if self.written.is_some() && self.lib.is_none() {
            // 写作's list of every manuscript: its search first, then the page.
            self.written_up(window, cx);
        } else if self.pdf_mode_shown() {
            // PDF 模式: pages held, its field, the pages chosen, then the page.
            self.pdf_mode_up(window, cx);
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Write && l.writing.seek.open) {
            // The search over the manuscript, from its own field or the manuscript: before a paper beside it is closed.
            self.run(Cmd::Seek(crate::write_seek::Do::Close), window, cx);
        } else if let Some(talk) = self.lib.as_ref().and_then(|lib| [Talk::Library, Talk::Paper, Talk::Write].into_iter().find(|&talk| lib.chat(talk).history.is_some() && lib.chat(talk).history_find.focus_handle(cx).is_focused(window))) {
            // 历史's search: what is typed goes first, then the list.
            let typed = self.lib.as_ref().is_some_and(|lib| !lib.chat(talk).history_find.read(cx).text().is_empty());
            self.run(if typed { Cmd::ClearHistoryFind(talk) } else { Cmd::ToggleHistory(talk) }, window, cx);
        } else if self.picked.take().is_some() || self.read_letgo(cx) || self.lib.as_mut().is_some_and(Library::unpick) {
        } else if self.lib.as_ref().is_some_and(|l| [Talk::Library, Talk::Paper, Talk::Write].into_iter().any(|talk| l.chat(talk).pastes.iter().any(|p| p.preview_open))) {
            if let Some(lib) = self.lib.as_mut() {
                for talk in [Talk::Library, Talk::Paper, Talk::Write] {
                    for paste in &mut lib.chat_mut(talk).pastes { paste.preview_open = false }
                }
            }
        } else if self.lib.as_ref().is_some_and(|l| l.write_figures_shown()) {
            // The panel floating over the conversation is put away first; what it searched for stays.
            if let Some(lib) = self.lib.as_mut() {
                lib.library_chat.materials_open = false;
                lib.library_chat.input.read(cx).focus(window);
            }
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Extract && l.selected.is_none() && l.extract_detail_shown()) {
            // 提取's row in full under the list, once no paper stands beside it: the list gets its room back.
            self.run(Cmd::Extract(crate::extract::Do::Close), window, cx);
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Screen && l.screen.mode == ScreenMode::Titles && !l.screen.titles.ticked.is_empty()) {
            // 过标题's ticks go before the page is left for the queue.
            if let Some(lib) = self.lib.as_mut() { (lib.screen.titles.ticked, lib.screen.titles.anchor) = (Default::default(), None) }
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Trash && !l.trash_chosen.is_empty()) {
            if let Some(lib) = self.lib.as_mut() { (lib.trash_chosen, lib.trash_anchor) = (vec![], None) }
        } else if self.picture_escape() {
            // A panel picked in the column beside the conversation.
        } else if self.lib.as_ref().is_some_and(|l| !l.marked.is_empty()) {
            if let Some(lib) = self.lib.as_mut() { lib.marked.clear() }
        } else if self.immersed_away(window, cx) {
            // What came over the pages goes before reading mode does.
        } else if self.lib.as_ref().is_some_and(|l| l.reading && l.selected.is_some()) {
            // Out of reading mode first: the paper stays open where it was read.
            if let Some(lib) = self.lib.as_mut() { lib.reading = false }
        } else if self.asking(window) {
            // Out of asking first, back to the library with the paper still open.
            self.run(Cmd::LeaveAsk, window, cx);
        } else if self.lib.as_ref().is_some_and(|l| l.selected.is_some()) {
            self.select(None, window, cx);
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Papers && l.finding.open) {
            // The places found in the whole library give the list back.
            self.run(Cmd::LibraryFind(crate::library_find::Do::Close), window, cx);
        } else if self.graph_escape(window, cx) {
            // 引文图: what is picked on it is let go, then it gives the list back.
        } else if self.lib.as_ref().is_some_and(|l| l.page == Page::Screen && l.screen.mode != ScreenMode::Batch) {
            // Out of a round or the confirmation, back to the queue.
            self.run(Cmd::ScreenMode(ScreenMode::Batch), window, cx);
        } else if action.leave && self.lib.is_some() {
            self.leave_by_key(window, cx);
        }
        cx.notify();
    }

    /// Esc with nothing left to put away in the library: where the corner's ← goes (design.md rule 53), out of a
    /// manuscript to the library, else back to 所有文献库.
    /// Not in one press from where words are typed: a field with the keyboard gives it back to the page first (what is
    /// in it stays), words in the search box go next (the list in full), and a conversation's box holding words not
    /// yet sent keeps the library open, since leaving would lose them.
    fn leave_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.context_stack().iter().any(|context| context.contains("TextInput")) { return window.focus(&self.focus) }
        // The corner's arrow is the way out from here: out of a manuscript to the page 写作 was opened from.
        if self.outline_shown() && !self.in_draft() { return self.run(Cmd::LeaveWrite, window, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.page == Page::Papers && !lib.search.read(cx).text().is_empty() {
            // `set_text` says nothing to the box's subscription: the list is given back here.
            lib.search.update(cx, |input, cx| input.set_text("", cx));
            lib.filters.search.clear();
            return lib.refilter();
        }
        if [Talk::Library, Talk::Paper, Talk::Write].into_iter().any(|talk| !lib.chat(talk).input.read(cx).text().trim().is_empty() || !lib.chat(talk).pastes.is_empty()) {
            return self.say(t("助手的输入框里还有没发出的字：发出或删掉之后，Esc 才回到所有文献库"), cx);
        }
        self.run(Cmd::GoHome, window, cx);
    }

    /// A keyboard shortcut (shortcuts.rs) was pressed.
    pub fn shortcut(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A dialog keeps the keyboard to itself. A figure's or a passage's is sized by the keys that size a PDF.
        if self.modal.is_some() {
            if matches!(id, "zoom-in" | "zoom-out" | "zoom-fit") { self.zoom_dialog_key(id, window, cx); }
            return;
        }
        if id == "palette" { return self.toggle_palette(window, cx) }
        // So does the palette: its own key puts it away, the others wait.
        if self.palette.is_some() { return }
        let in_settings = self.settings_view.is_some();
        // ⌘+ / ⌘- / ⌘0 are the PDF's size while one is on show. Anywhere else, the home page and the settings
        // included, they are the size of the interface's text (设置 › 外观's 字号), as in a browser.
        let pdf_shown = !in_settings && self.lib.as_ref().is_some_and(|lib| lib.selected.is_some() && lib.pdf.is_some() && (lib.tab == Tab::Pdf || lib.split));
        let cmd = match id {
            "zoom-in" | "zoom-out" | "zoom-fit" if !pdf_shown && self.picture_zoom_key(id, window, cx) => return,
            "zoom-in" | "zoom-out" | "zoom-fit" if !pdf_shown => return self.step_text_size(match id { "zoom-in" => Some(1.), "zoom-out" => Some(-1.), _ => None }, window, cx),
            "settings" if !in_settings => Cmd::OpenSettings(SettingsPage::General),
            "home" => Cmd::GoHome,
            "new-library" if !in_settings && self.lib.is_none() => Cmd::NewLibrary,
            // On the home side, "ask the assistant" is its page.
            "ask" if !in_settings && self.lib.is_none() => Cmd::Draft(crate::draft::Do::Begin),
            // 收藏 of every library has a search of its own.
            "search" if !in_settings && self.lib.is_none() && self.collected.is_some() && self.tutorials.is_none() && !self.home.open => return self.collected_search(window, cx),
            "search" if !in_settings && self.lib.is_none() && self.written.is_some() && self.tutorials.is_none() && !self.home.open => return self.written_search(window, cx),
            // So has 所有对话.
            "search" if !in_settings && self.lib.is_none() && self.home.talks.every.is_some() && self.tutorials.is_none() && !self.home.open => {
                self.home.talks.find.read(cx).focus(window);
                return cx.notify();
            }
            // In 设置 the key goes to its search.
            "search" if in_settings => return self.focus_find(window, cx),
            // The assistant's page looks through 最近对话, and so does 历史 in a conversation not yet a library.
            "search" if self.tutorials.is_none() && (self.lib.is_none() && self.home.open && self.talks_any() || self.in_draft() && self.home.listing) => {
                self.home.talks.find.read(cx).focus(window);
                return cx.notify();
            }
            // ⌘V / Ctrl+V with a picture on the clipboard attaches it to whichever assistant box is on show, even when the box itself does not hold focus.
            "paste" if !in_settings && self.tutorials.is_none() && self.paste_chat_image(window, cx) => return,
            // The rest act on the open library, when it is the one in view.
            _ if in_settings || self.lib.is_none() => return,
            // The words are looked for in what is read (#328). A paper that has the window (reading mode, the one asked
            // about) or stands beside a page that is not the list of papers is that: its PDF is searched wherever the
            // keyboard is, not only once a page was clicked. Beside the full list the key stays the list's, and beside
            // a manuscript the manuscript's; a PDF with the keyboard looks in itself in any layout (pdf.rs).
            "search" if self.lib.as_ref().is_some_and(|l| l.selected.is_some() && l.pdf.is_some() && l.pdf_on_show() && (l.reading || !matches!(l.page, Page::Papers | Page::Write))) || (pdf_shown && self.asking(window)) => Cmd::PdfFind(true),
            // Over the pages of reading mode: the paper's conversation and the way through it, under the keys of the assistant and the sidebar.
            "ask" if self.immersed() => Cmd::Immersed(crate::immersed::Do::Toggle(crate::immersed::Panel::Talk)),
            "sidebar" if self.immersed() => Cmd::Immersed(crate::immersed::Do::Toggle(crate::immersed::Panel::Nav)),
            // A conversation not yet made a library has no list to search or add to, no sidebar and no manuscript to find for.
            "search" | "add" | "paste" | "import-pdf" | "ask" | "sidebar" | "write-find" | "write-figures" | "write-mode" if self.in_draft() => return,
            // On the writing page the words are looked for in the manuscript, not among the papers.
            "search" if self.lib.as_ref().is_some_and(|l| l.page == Page::Write && !l.reading) => return self.seek_open(window, cx),
            "search" => {
                if let Some(lib) = self.lib.as_mut() { lib.reading = false }
                self.turn_page(Page::Papers, None, window, cx);
                // The list beside a paper asked about, put away: its search box comes back with it.
                if self.ask_list_folded(window) { self.toggle_ask_list(window, cx); }
                // A window too narrow for the list beside a paper asked about: the search box is with the full list.
                if self.asking(window) && self.ask_list_width(window) <= 0. { self.run(Cmd::LeaveAsk, window, cx) }
                if let Some(lib) = self.lib.as_ref() {
                    lib.search.read(cx).focus(window);
                    cx.notify();
                }
                return;
            }
            "shelve" if self.shelvable().is_some() => Cmd::Shelve(crate::shelve::Do::Ask),
            "shelve" => return,
            "add" => Cmd::AddById,
            // Over the list of papers, what the clipboard holds goes to the dialog that adds papers, when it is of its kind.
            "paste" if self.lib.as_ref().is_some_and(|l| l.page == Page::Papers && !l.reading) => return self.paste_to_add(window, cx),
            "import-pdf" => Cmd::ImportPdfs,
            "ask" => Cmd::SetPage(Page::Ask),
            "detail" if self.lib.as_ref().is_some_and(|l| l.selected.is_some()) => Cmd::ToggleWide,
            "sidebar" => Cmd::ToggleSidebar,
            // On the writing page with no paper beside it, the manuscript's own reading view: 预览.
            "reading" if self.lib.as_ref().is_some_and(|l| l.page == Page::Write && !l.reading) && self.detail_width(window) <= 0. => Cmd::WriteReading(!self.lib.as_ref().is_some_and(|l| l.writing.reading)),
            "reading" if self.lib.as_ref().is_some_and(|l| l.selected.is_some()) => Cmd::ToggleReading,
            // The PDF's size, while a PDF is on show.
            "zoom-in" => Cmd::PdfZoom(ZoomTo::In),
            "zoom-out" => Cmd::PdfZoom(ZoomTo::Out),
            "zoom-fit" => Cmd::PdfZoom(ZoomTo::Set(Zoom::FitWidth)),
            // The candidates stand beside the manuscript the person writes; beside the conversation that writes there are none to show.
            "back" if self.lib.is_some() => Cmd::StepHistory(false),
            "forward" if self.lib.is_some() => Cmd::StepHistory(true),
            "write-find" if !self.settings.agent_writing && self.lib.as_ref().is_some_and(|l| l.page == Page::Write) => Cmd::WriteFind,
            // 资料库, as its row of the outline and its tool on the manuscript's bar open it: what is picked goes in at the caret.
            "write-figures" if self.lib.as_ref().is_some_and(|l| l.page == Page::Write) => Cmd::WriteFigures(crate::write_figures::Do::Open),
            // The two ways of writing, as the switch beside the outline's title has them: only where the manuscript is in view.
            "write-mode" if self.lib.as_ref().is_some_and(|l| l.page == Page::Write && !l.reading) => Cmd::Agent(crate::write_agent::Do::Mode(!self.settings.agent_writing)),
            // What is selected in an answer: the paper's conversation first, when both have something.
            "copy-picked" if self.picked.is_some() => Cmd::CopySelected,
            "copy-picked" if self.read_picked_text().is_some() => Cmd::Read(crate::write_read::Do::Copy),
            "copy-picked" => match self.lib.as_ref().and_then(|lib| [Talk::Paper, Talk::Library, Talk::Write].into_iter().find(|talk| lib.chat(*talk).picked.is_some())) {
                Some(talk) => Cmd::CopyPicked(talk),
                None => return,
            },
            _ => return,
        };
        self.run(cmd, window, cx);
    }

    /// One step of the interface's text size from the keyboard, or back to the default (`None`). The toast says
    /// the size it came to, and at either end that it goes no further.
    fn step_text_size(&mut self, step: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        use wisp_core::settings::{DEFAULT_FONT_SIZE, font_size};
        let (was, size) = (self.settings.font_size, step.map_or(DEFAULT_FONT_SIZE, |step| font_size(self.settings.font_size + step)));
        if size != was { self.run(Cmd::SetFontSize(size), window, cx) }
        self.say(if size == was && step.is_some() { tf!("文字大小 {size} px，已到头", "Text size {size} px, as far as it goes") } else { tf!("文字大小 {size} px", "Text size {size} px") }, cx);
    }
}
