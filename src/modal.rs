//! The dialogs: each is a `Modal` variant, built here with its text fields and submitted here
//! (`Workspace::submit_modal`). Drawing them is `dialogs.rs`.

use crate::app::{Cmd, FilterKey, Pick, ReviewText, Talk, Workspace};
use crate::importing::IMPORT_WORKERS;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme;
use gpui::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::lookup::{self, Identifier};
use wisp_core::model::*;
use wisp_core::store::SavedSearch;
use wisp_core::manuscript::Snapshot;
use wisp_core::{complete, pdftext, sources, zotero};

/// 按题目补全: what is asked, the records found, and the one being
/// looked at with the fields to take from it. Nothing is written before
/// the person has picked a record and said which fields. 按 DOI / PMID
/// 补全 (`by_id`) is the same with the one record its number names.
pub struct CompleteForm {
    pub paper_id: String,
    /// Looked up by the paper's DOI or PMID: no title to type, one record, no list to go back to.
    pub by_id: bool,
    /// When the paper was last changed as the dialog opened: a change made meanwhile stops the writing.
    seen: String,
    pub title: Entity<TextInput>,
    pub author: Entity<TextInput>,
    pub year: Entity<TextInput>,
    /// The paper's title is the name of its file: not something to look for.
    pub placeholder: bool,
    /// The title in the box was read off the first page of the PDF.
    pub guessed: bool,
    pub busy: bool,
    pub found: Option<complete::Found>,
    /// For each record found, the other paper of the library that it is, if any: (id, title).
    pub held: Vec<Option<(String, String)>>,
    pub chosen: Option<usize>,
    pub fields: Vec<&'static str>,
    /// Opened from 批量补全's table (细看): closing it goes back to the table.
    pub back: bool,
}

pub struct PaperForm {
    /// The paper being edited; `None` adds a new one.
    pub id: Option<String>,
    pub title: Entity<TextInput>,
    pub authors: Entity<TextInput>,
    pub year: Entity<TextInput>,
    pub journal: Entity<TextInput>,
    pub volume: Entity<TextInput>,
    pub issue: Entity<TextInput>,
    pub pages: Entity<TextInput>,
    pub doi: Entity<TextInput>,
    pub pmid: Entity<TextInput>,
    pub url: Entity<TextInput>,
    pub tags: Entity<TextInput>,
    pub abstract_text: Entity<TextInput>,
    /// Text and Tags fields, by field id.
    pub fields: Vec<(String, Entity<TextInput>)>,
    /// The chosen option of each Select field.
    pub selects: BTreeMap<String, String>,
}

/// 通过 DOI / PMID 添加 at work on what was typed: how far it is, and what came of each identifier.
#[derive(Default)]
pub struct IdRun {
    pub total: usize,
    pub done: usize,
    /// Ids of the papers added.
    added: Vec<String>,
    /// A sentence for each paper the library (or its trash) already held.
    skipped: Vec<String>,
    /// The identifiers nothing came of, each with the reason.
    failed: Vec<(String, String)>,
    /// The tags chosen in the sidebar as it began (`Library::import_tags`), and the papers held already that were put
    /// under them with the ones added (those in the trash are not): their ids, kept only when there are tags.
    tags: Vec<String>,
    held: Vec<String>,
}

pub enum Modal {
    /// 引用样式 of the manuscript being written (cite_styles.rs): the list, and the key of the style it is on;
    /// none is to follow the one the settings keep.
    CiteStyle { browser: crate::cite_styles::StyleBrowser, chosen: String },
    ExportNote(Box<crate::notes::Form>),
    /// A library new or edited; one that is a conversation not yet made a library is made one (建成文献库).
    /// `proposing` while the model proposes its name and topic (the sparkle).
    /// `hex` is where a colour of one's own is typed (`#RRGGBB`): one that reads becomes `color` as it is typed. It is in
    /// the palette the + after the swatches opens, `picking` while that is open (`own_colors.rs`).
    Library { editing: Option<String>, name: Entity<TextInput>, topic: Entity<TextInput>, color: String, hex: Entity<TextInput>, proposing: bool, picking: bool },
    /// Another name for a conversation of the home page.
    Rename { id: String, name: Entity<TextInput> },
    /// Another name for a conversation of a library's 历史, in that place's list.
    RenameChat { talk: Talk, id: String, name: Entity<TextInput> },
    /// `run` while the identifiers are looked up.
    AddById { input: Entity<TextInput>, run: Option<IdRun> },
    Paper(Box<PaperForm>),
    Complete(Box<CompleteForm>),
    /// 批量补全's table; what it shows is the library's (`Library::completing`).
    CompleteMany,
    Fields { editing: Option<String>, name: Entity<TextInput>, options: Entity<TextInput>, hint: Entity<TextInput>, kind: FieldKind, in_table: bool },
    /// `all`: the search takes every hit (its database's `sources::ceiling`), and `max` is put aside meanwhile.
    Search { editing: Option<String>, kind: String, name: Entity<TextInput>, query: Entity<TextInput>, max: Entity<TextInput>, all: bool },
    Confirm { title: String, message: String, action: String, cmd: Cmd },
    /// Another name for a tag, on every paper that has it.
    Tag { tag: String, name: Entity<TextInput> },
    /// The two ends of a filter by year or by impact factor (`FilterKey::Year`, `FilterKey::Impact`); either may be left empty.
    Range { key: FilterKey, low: Entity<TextInput>, high: Entity<TextInput> },
    /// 跳到第几页: the page of the PDF on show to go to, of `count`.
    PdfPage { page: Entity<TextInput>, count: usize },
    /// 自定义缩放: the percentage the PDF on show is drawn at.
    PdfZoom(Entity<TextInput>),
    /// 每 N 页拆成一个文件… of PDF 模式: the number (`pdf_mode.rs`).
    PdfEvery(Entity<TextInput>),
    /// 保存当前版面: the window as it stood when asked, and the name it is kept under (`layouts.rs`).
    KeepLayout { now: Box<wisp_core::layouts::Layout>, name: Entity<TextInput> },
    /// 管理我的版面: those left, by id, each with its name.
    Layouts(Vec<(String, Entity<TextInput>)>),
    /// 管理标签: the tags of one paper, of the ones marked in the list, or of all that a search and the filters left (`tag_form.rs`).
    TagPapers(Box<crate::tag_form::TagForm>),
    /// 清空回收站: the papers in the trash deleted from disk, once the phrase is typed.
    EmptyTrash { phrase: Entity<TextInput> },
    /// What came of each PDF of the last import (`Library::import`).
    ImportReport,
    /// `known`: a database that can be imported without looking for it, and whether it is the one chosen last time
    /// (else the one found where Zotero keeps it). `open`: Zotero holds that database right now.
    Zotero { open: bool, known: Option<(PathBuf, bool)> },
    /// The database picked holds more than one library with items, or collections: which library to import (`None`: all),
    /// and which of its collections (`picked`, `zotero::Collection::id`; none: the whole library).
    ZoteroLibraries { path: PathBuf, libraries: Vec<zotero::Library>, chosen: Option<i64>, collections: Vec<zotero::Collection>, picked: Vec<i64> },
    ZoteroReport,
    /// What came of looking for each paper's open full text (`Library::fetching`).
    FetchReport,
    /// An answer about a paper, to be looked over before it joins that paper's notes.
    Note { paper_id: String, text: Entity<TextInput> },
    /// What the person notes about a file of a paper (备注, #359): the file's id and the note.
    FileNote { file: String, text: Entity<TextInput> },
    /// 写作: a section's name and kind (`editing` its id, `None` for a new one).
    /// A section's name and kind: of the one `editing`, or of a new one, a subsection of `under` when that is given.
    Section { editing: Option<String>, under: Option<String>, name: Entity<TextInput>, kind: String },
    /// 写作: a section's earlier versions, newest first.
    History { section: String, snapshots: Vec<Snapshot>, chosen: usize },
    /// A claim of a review and the source it rests on.
    ReviewEvidence(Box<crate::chat::EvidenceForm>),
    /// A text of a review's record, to change by hand.
    ReviewText { what: ReviewText, input: Entity<TextInput> },
    /// A figure of the figure library, or a piece of a PDF page about to become one.
    Figure(Box<crate::figures::FigureForm>),
    /// A method of 方法库 or an introduction of 导言库, or a passage of a PDF about to become one (`excerpts.rs`).
    Excerpt(Box<crate::excerpts::ExcerptForm>),
    /// 提取: which fields to ask the assistant about, for which papers.
    Extract(Box<crate::extract::Form>),
    /// 写作: which paragraphs of a Word file without heading styles start a section.
    Headings(Box<crate::comments::HeadingsForm>),
    /// 写作's 资料库: the figures to bring in and to put into the manuscript. Its state is `Library::write_figures`.
    WriteFigures,
    /// 署名与贡献 (`signing.rs`).
    Credits(Box<crate::signing::Credits>),
    /// 连接小组的服务器 (`sharing.rs`): its address and this person's token.
    Server { url: Entity<TextInput>, token: Entity<TextInput> },
    /// 移到文献库: the papers, and the library chosen for them (`transfer.rs`); 复制到文献库 when `copy`. `held`: those
    /// of the papers the library chosen holds already, read when it was chosen.
    MoveTo { papers: Vec<String>, to: Option<String>, copy: bool, held: Vec<String> },
    /// 绑定到文献库: the conversation of the home page whose manuscripts are bound, and the library chosen (`written.rs`).
    Bind { from: String, to: Option<String> },
    /// 新建稿件: which template it starts from (`templates.rs`), by the key of the one looked at, and whether that is the
    /// default from now on, not asked again.
    Template { chosen: String, remember: bool },
    /// 归入已有文献: the papers whose files go under another, what narrows the papers offered, and the one chosen (`filing.rs`).
    FileInto { papers: Vec<String>, query: Entity<TextInput>, to: Option<String> },
    /// Full-size preview of a picture attached to or sent in a conversation.
    ImagePreview { image: std::sync::Arc<Image>, width: u32, height: u32 },
    /// 小游戏: one of the games the researcher offers, being played (`play.rs`).
    Play(Box<crate::play::Playing>),
}

impl Workspace {
    pub fn modal_input(&mut self, placeholder: &'static str, text: &str, multiline: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let input = cx.new(|cx| {
            let input = TextInput::new(placeholder, cx);
            if multiline { input.multiline(3).with_text(text) } else { input.with_text(text) }
        });
        if !multiline {
            let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if *event == InputEvent::Submit { this.run(Cmd::SubmitModal, window, cx) }
            });
            self.modal_subscriptions.push(subscription);
        }
        input
    }

    /// Open 按题目补全 for a paper. Its title goes into the box unless it is
    /// only the name of its file; then the first page of its PDF is read
    /// for one, which the person looks over before anything is asked.
    pub(crate) fn complete_dialog(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let Some(lib) = &self.lib else { return };
        let Some(paper) = lib.paper(&id).cloned() else { return };
        let files: Vec<PaperFile> = lib.paper_files(&id).into_iter().cloned().collect();
        let placeholder = complete::placeholder_title(&paper, &files);
        let pdfs: Vec<PathBuf> = files.iter().filter(|file| file.format == "pdf").map(|file| lib.store.file_path(file)).collect();
        let library = lib.info.id.clone();
        let title = self.modal_input("文献的题目", if placeholder { "" } else { &paper.title }, true, window, cx);
        title.update(cx, |input, _| input.min_lines = 2);
        // The family name alone, as a batch asks (`complete::query`): Europe PMC finds nothing for 「Love, Michael I」.
        let first_author = complete::query(&paper).author;
        let author = self.modal_input("一位作者的姓名，可不填", &first_author, false, window, cx);
        let year = self.modal_input("例如 2019，可不填", &paper.year.map(|y| y.to_string()).unwrap_or_default(), false, window, cx);
        title.read(cx).focus(window);
        self.modal = Some(Modal::Complete(Box::new(CompleteForm { paper_id: id.clone(), seen: paper.updated_at.clone(), title, author, year, placeholder, by_id: false, guessed: false, busy: false, found: None, held: vec![], chosen: None, fields: vec![], back: false })));
        cx.notify();
        if !placeholder || pdfs.is_empty() { return }
        cx.spawn(async move |this, cx| {
            let shown = cx.background_executor().spawn(async move { pdfs.into_iter().find_map(|path| pdftext::title_guess(std::fs::read(path).ok()?)) }).await;
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_none_or(|l| l.info.id != library) { return }
                let (Some(Modal::Complete(form)), Some(shown)) = (this.modal.as_mut(), shown) else { return };
                // Only into a box the person has not written in meanwhile.
                if form.paper_id != id || !form.title.read(cx).text().trim().is_empty() { return }
                form.title.update(cx, |input, cx| input.set_text(&shown, cx));
                form.guessed = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Open 按 DOI / PMID 补全 for a paper and ask at once: there is nothing to type.
    pub(crate) fn complete_by_id_dialog(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.complete_by_id_form(id, window, cx) { self.complete_lookup(cx) }
    }

    /// The dialog of 按 DOI / PMID 补全, not yet asking; false for a paper without a number.
    fn complete_by_id_form(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let Some(lib) = &self.lib else { return false };
        let Some(paper) = lib.paper(&id).cloned() else { return false };
        if complete::identifier(&paper).is_none() { return false }
        let files: Vec<PaperFile> = lib.paper_files(&id).into_iter().cloned().collect();
        let placeholder = complete::placeholder_title(&paper, &files);
        // The title search's boxes stay unused; the form is shared with it.
        let (title, author, year) = (self.modal_input("", "", false, window, cx), self.modal_input("", "", false, window, cx), self.modal_input("", "", false, window, cx));
        self.modal = Some(Modal::Complete(Box::new(CompleteForm { paper_id: id, by_id: true, seen: paper.updated_at.clone(), title, author, year, placeholder, guessed: false, busy: false, found: None, held: vec![], chosen: None, fields: vec![], back: false })));
        window.focus(&self.focus);
        true
    }

    /// 细看 in 批量补全's table: the paper's own dialog with what the table found (`found`, the records and the papers
    /// they are already), so nothing is asked again unless the person asks; it goes back to the table when closed.
    /// A paper asked about by its number opens on the record, one asked about by its title on the list of records.
    pub(crate) fn complete_looked(&mut self, id: String, found: Option<(complete::Found, Vec<Option<(String, String)>>)>, window: &mut Window, cx: &mut Context<Self>) {
        let by_id = self.lib.as_ref().and_then(|lib| lib.paper(&id)).is_some_and(|paper| complete::identifier(paper).is_some());
        let found = found.filter(|(found, _)| !found.candidates.is_empty());
        match found {
            Some((found, held)) if by_id => {
                if !self.complete_by_id_form(id.clone(), window, cx) { return }
                let paper = self.lib.as_ref().and_then(|lib| lib.paper(&id)).cloned();
                let Some(Modal::Complete(form)) = self.modal.as_mut() else { return };
                form.fields = match (paper, found.candidates.first()) {
                    (Some(paper), Some(candidate)) if candidate.similarity >= complete::ALIKE_ENOUGH => complete::suggested(&paper, &candidate.paper, form.placeholder),
                    _ => vec![],
                };
                (form.found, form.held, form.chosen) = (Some(found), held, Some(0));
            }
            None if by_id => self.complete_by_id_dialog(id, window, cx),
            found => {
                self.complete_dialog(id, window, cx);
                if let (Some(Modal::Complete(form)), Some((found, held))) = (self.modal.as_mut(), found) { (form.found, form.held) = (Some(found), held) }
            }
        }
        if let Some(Modal::Complete(form)) = self.modal.as_mut() { form.back = true }
        cx.notify();
    }

    /// 按 DOI / PMID 补全: ask for the record the paper's number names, and open it field by field.
    fn complete_lookup(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Complete(form)) = self.modal.as_mut() else { return };
        if form.busy { return }
        let Some(paper) = self.lib.as_ref().and_then(|lib| lib.paper(&form.paper_id)).cloned() else { return };
        self.modal_error.clear();
        form.busy = true;
        let (paper_id, placeholder) = (form.paper_id.clone(), form.placeholder);
        let library = self.lib.as_ref().map(|l| l.info.id.clone()).unwrap_or_default();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { complete::by_identifier(&paper, placeholder, &wisp_net::get_text) }).await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_ref().filter(|l| l.info.id == library) else { return };
                let Some(Modal::Complete(form)) = this.modal.as_mut().filter(|modal| matches!(modal, Modal::Complete(form) if form.paper_id == paper_id && form.by_id)) else { return };
                form.busy = false;
                match found {
                    Ok(candidate) => {
                        let held = lib.held_as(&candidate.paper, &paper_id);
                        form.fields = match lib.paper(&paper_id) {
                            Some(paper) if candidate.similarity >= complete::ALIKE_ENOUGH => complete::suggested(paper, &candidate.paper, placeholder),
                            _ => vec![],
                        };
                        form.held = vec![held];
                        form.found = Some(complete::Found { candidates: vec![candidate], asked: vec![] });
                        form.chosen = Some(0);
                    }
                    Err(error) => this.modal_error = error,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 按题目补全, the first step: ask the sources about the title in the box.
    fn complete_find(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Complete(form)) = self.modal.as_mut() else { return };
        if form.busy { return }
        let text = |input: &Entity<TextInput>| input.read(cx).text().trim().to_string();
        let title = text(&form.title);
        if title.is_empty() {
            self.modal_error = t("写上题目再查找。").into();
            return;
        }
        let year = match text(&form.year) {
            year if year.is_empty() => None,
            year => match year.parse::<i32>().ok().filter(|y| (1800..=2200).contains(y)) {
                Some(year) => Some(year),
                None => {
                    self.modal_error = t("年份应为数字，例如 2019；不确定可以留空。").into();
                    return;
                }
            },
        };
        let query = complete::Query { title, author: text(&form.author), year };
        form.busy = true;
        let paper_id = form.paper_id.clone();
        let library = self.lib.as_ref().map(|l| l.info.id.clone()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { complete::find(&query, &wisp_net::get_text) }).await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_ref().filter(|l| l.info.id == library) else { return };
                let Some(Modal::Complete(form)) = this.modal.as_mut().filter(|modal| matches!(modal, Modal::Complete(form) if form.paper_id == paper_id)) else { return };
                form.busy = false;
                // A record the library holds as another paper cannot be written into this one.
                form.held = found.candidates.iter().map(|candidate| lib.held_as(&candidate.paper, &paper_id)).collect();
                if found.asked.iter().all(|asked| !asked.error.is_empty()) { this.modal_error = t("几个来源都没有查成，见下面的原因。检查网络或「设置 › 网络」里的代理后再试。").into() }
                form.chosen = None;
                form.found = Some(found);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 按题目补全, the last step: write the fields taken from the record
    /// looked at into the paper.
    fn complete_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Complete(form)) = self.modal.as_ref() else { return };
        let (Some(at), Some(found)) = (form.chosen, form.found.as_ref()) else { return };
        let (id, candidate, fields) = (form.paper_id.clone(), found.candidates[at].clone(), form.fields.clone());
        let problem = if form.held.get(at).is_some_and(Option::is_some) {
            Some(t("文献库里已经有这条记录了，不能再写进这一篇。"))
        } else if fields.is_empty() {
            Some(t("没有勾选要写入的字段。"))
        } else if self.lib.as_ref().and_then(|lib| lib.paper(&id)).is_none_or(|paper| paper.updated_at != form.seen) {
            Some(t("这篇文献在查找期间被改过。关掉这个窗口重新打开，按它现在的内容再核对。"))
        } else {
            None
        };
        if let Some(problem) = problem {
            self.modal_error = problem.into();
            return;
        }
        if !self.edit_paper(&id, cx, |paper| complete::apply(paper, &candidate, &fields)) { return }
        if form_back(&self.modal) { self.complete_many_looked(&id, &fields) }
        self.run(Cmd::CloseModal, window, cx);
        self.say(tf!("已补全：{}", "Completed: {}", self.lib.as_ref().and_then(|lib| lib.paper(&id)).map(|paper| paper.title.clone()).unwrap_or_default()), cx);
    }

    pub(crate) fn library_dialog(&mut self, editing: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let current = editing.as_ref().and_then(|id| self.libraries.iter().find(|l| &l.id == id).or(self.lib.as_ref().map(|l| &l.info)).cloned());
        // A new library, or a conversation about to be made one, takes the next colour of the shelf.
        let next = libraries::COLORS[self.libraries.iter().filter(|l| !l.draft).count() % libraries::COLORS.len()].to_string();
        let (name, topic, color) = match current {
            // A library made for a PDF read holds more than that one: it is not called after it.
            Some(l) if l.draft && self.shelvable().is_some() => (String::new(), l.topic, next),
            Some(l) if l.draft => (l.name, l.topic, next),
            Some(l) => (l.name, l.topic, l.color),
            None => (String::new(), String::new(), next),
        };
        let name = self.modal_input("例如：植物根尖单细胞", &name, false, window, cx);
        let topic = self.modal_input("这个文献库收集什么？关注哪些问题？（会作为 AI 提问的背景）", &topic, true, window, cx);
        let hex = self.modal_input("#RRGGBB", if libraries::hex_value(&color).is_some() { &color } else { "" }, false, window, cx);
        let typed = cx.subscribe_in(&hex, window, |this, input, event: &InputEvent, _, cx| {
            if *event != InputEvent::Changed { return }
            let Some(typed) = libraries::hex_color(input.read(cx).text()) else { return };
            if let Some(Modal::Library { color, .. }) = this.modal.as_mut() { *color = typed; cx.notify() }
        });
        self.modal_subscriptions.push(typed);
        name.read(cx).focus(window);
        self.modal = Some(Modal::Library { editing, name, topic, color, hex, proposing: false, picking: false });
    }

    pub(crate) fn paper_dialog(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let Some(lib) = &self.lib else { return };
        let mut paper = id.as_ref().and_then(|id| lib.paper(id)).cloned().unwrap_or_default();
        // A paper written in by hand under the sidebar's chosen tags starts with them (#411): in the field, to be seen and changed.
        if id.is_none() { paper.tags = lib.import_tags() }
        let fields = lib.fields.clone();
        let title = self.modal_input("文献题目", &paper.title, true, window, cx);
        title.update(cx, |input, _| input.min_lines = 2);
        let abstract_text = self.modal_input("摘要", &paper.abstract_text, true, window, cx);
        abstract_text.update(cx, |input, _| input.min_lines = 4);
        let mut form = PaperForm {
            id,
            title,
            authors: self.modal_input("作者，用分号分隔：Zhang, Wei; Li, Na", &paper.authors, false, window, cx),
            year: self.modal_input("例如 2024", &paper.year.map(|y| y.to_string()).unwrap_or_default(), false, window, cx),
            journal: self.modal_input("期刊或会议", &paper.journal, false, window, cx),
            volume: self.modal_input("", &paper.volume, false, window, cx),
            issue: self.modal_input("", &paper.issue, false, window, cx),
            pages: self.modal_input("例如 357-362", &paper.pages, false, window, cx),
            doi: self.modal_input("10.xxxx/…", &paper.doi, false, window, cx),
            pmid: self.modal_input("PubMed 编号", &paper.pmid, false, window, cx),
            url: self.modal_input("https://…", &paper.url, false, window, cx),
            tags: self.modal_input("标签，用逗号分隔", &paper.tags.join(", "), false, window, cx),
            abstract_text,
            fields: vec![],
            selects: BTreeMap::new(),
        };
        for field in fields {
            let values = paper.fields.get(&field.id).cloned().unwrap_or_default();
            match field.kind {
                FieldKind::Select => {
                    if let Some(value) = values.first() { form.selects.insert(field.id.clone(), value.clone()); }
                }
                FieldKind::Text => form.fields.push((field.id.clone(), self.modal_input("", &values.join(" "), false, window, cx))),
                FieldKind::Tags => form.fields.push((field.id.clone(), self.modal_input("多个值用逗号分隔", &values.join(", "), false, window, cx))),
            }
        }
        form.title.read(cx).focus(window);
        self.modal = Some(Modal::Paper(Box::new(form)));
    }

    pub(crate) fn fields_dialog(&mut self, editing: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let field = editing.as_ref().and_then(|id| self.lib.as_ref()?.fields.iter().find(|f| &f.id == id).cloned()).unwrap_or(FieldDef { in_table: true, kind: FieldKind::Tags, ..Default::default() });
        let name = self.modal_input("词条名称，例如：物种、研究方法、所属课题", &field.name, false, window, cx);
        let options = self.modal_input("可选值，用逗号分隔（单选必填）", &field.options.join(", "), false, window, cx);
        let hint = self.modal_input("说明（可留空）：让助手提取时找什么，例如“研究用的物种，写学名”", &field.hint, false, window, cx);
        self.modal = Some(Modal::Fields { editing, name, options, hint, kind: field.kind, in_table: field.in_table });
    }

    pub(crate) fn search_dialog(&mut self, editing: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let search = editing.as_ref().and_then(|id| self.lib.as_ref()?.searches.iter().find(|s| &s.id == id).cloned()).unwrap_or(SavedSearch { kind: "pubmed".into(), max_results: 50, enabled: true, ..Default::default() });
        let name = self.modal_input("名称，例如：根尖单细胞（可以留空）", &search.name, false, window, cx);
        let query = self.modal_input("检索式", &search.query, true, window, cx);
        // A search that takes all keeps a number to go back to.
        let all = sources::takes_all(&search.kind, search.max_results);
        let number = if all { sources::BROAD } else { search.max_results };
        let max = self.modal_input("50", &number.to_string(), false, window, cx);
        self.modal = Some(Modal::Search { editing, kind: search.kind, name, query, max, all });
    }

    /// One identifier of 通过 DOI / PMID 添加 looked up: its paper joins the library unless it is held already. With
    /// the last one the dialog closes and says what came of them; those nothing came of stay in it with the reasons,
    /// to be mended and tried again. `false` when the dialog that asked is no longer open on this library.
    fn added_by_id(&mut self, asked: EntityId, library: &str, id: Identifier, found: Result<Paper, String>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(&self.modal, Some(Modal::AddById { input, run: Some(_) }) if input.entity_id() == asked) { return false }
        let Some(lib) = self.lib.as_mut().filter(|l| l.info.id == library) else { return false };
        let tags = match &self.modal { Some(Modal::AddById { run: Some(going), .. }) => going.tags.clone(), _ => vec![] };
        let stored = found.and_then(|paper| lib.take_in(paper, &tags).map_err(|e| format!("{e:#}")));
        let Some(Modal::AddById { input, run }) = self.modal.as_mut() else { return false };
        let Some(going) = run.as_mut() else { return false };
        let (Identifier::Doi(name) | Identifier::Pmid(name)) = id;
        going.done += 1;
        match stored.map(|result| (result.added.into_iter().next(), result.skipped.into_iter().next())) {
            Ok((Some(paper), _)) => going.added.push(paper.id),
            Ok((None, Some(held))) => {
                if !held.in_trash && !going.tags.is_empty() { going.held.push(held.existing_id.clone()) }
                going.skipped.push(if held.in_trash { tf!("「{}」在回收站中。", "“{}” is in the trash.", held.title) } else { tf!("「{}」已在文献库中。", "“{}” is already in this library.", held.title) });
            }
            Ok((None, None)) => {}
            Err(err) => going.failed.push((name, err)),
        }
        cx.notify();
        if going.done < going.total { return true }
        let (input, run) = (input.clone(), run.take().unwrap_or_default());
        let single = run.total == 1;
        // One paper says its title, a list how many: 「导入 5 篇，跳过 2 篇已有的。」 Taken in under the sidebar's chosen
        // tags, the sentence ends with them: the papers added and the ones held already hold them now.
        let under = crate::importing::under_tags(&run.tags, run.added.len() + run.held.len());
        let summary = match (run.added.as_slice(), run.skipped.as_slice()) {
            ([], []) => String::new(),
            ([only], []) if single => {
                let title = self.lib.as_ref().and_then(|l| l.paper(only)).map(|p| p.title.clone()).unwrap_or_default();
                if under.is_empty() { tf!("已添加：{title}", "Added: {title}") } else { tf!("已添加「{title}」。{under}", "Added “{title}”.{under}") }
            }
            ([], [only]) => format!("{only}{under}"),
            (added, skipped) => tn!("导入 {n} 篇{}。{under}", "Imported {n}{}.{under}", added.len(), "paper", if skipped.is_empty() { String::new() } else { tf!("，跳过 {} 篇已有的", ", skipped {} existing", skipped.len()) }),
        };
        // The one paper asked for and already held is said in the dialog, where the identifier still is: nothing was
        // done. Put under the sidebar's tags it is in the list now, which is what was asked: said as the rest is.
        if run.failed.is_empty() && !(single && run.added.is_empty() && run.held.is_empty()) {
            self.run(Cmd::CloseModal, window, cx);
            if let ([only], []) | ([], [only]) = (run.added.as_slice(), run.held.as_slice()) { self.select(Some(only.clone()), window, cx) }
            self.say(summary, cx);
            return false;
        }
        let mut lines = vec![];
        if !single {
            input.update(cx, |input, cx| input.set_text(&run.failed.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join("\n"), cx));
            if !summary.is_empty() { lines.push(summary.clone()) }
            lines.push(tf!("{} 个没有添加，留在了上面，可以改好再试：", "{} not added. They are left above to fix and try again:", run.failed.len()));
        } else if run.failed.is_empty() {
            lines.push(summary);
        }
        lines.extend(run.failed.iter().map(|(name, err)| if single { err.clone() } else { format!("{name}：{err}") }));
        self.modal_error = lines.join("\n");
        false
    }

    pub(crate) fn submit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = |input: &Entity<TextInput>, cx: &App| input.read(cx).text().trim().to_string();
        self.modal_error.clear();
        let Some(modal) = self.modal.as_mut() else { return };
        match modal {
            Modal::ExportNote(_) => {}
            Modal::CiteStyle { .. } => self.submit_cite_style(cx),
            Modal::Template { .. } => self.submit_template(window, cx),
            Modal::Confirm { cmd, .. } => {
                let cmd = cmd.clone();
                self.run(cmd, window, cx);
            }
            Modal::ImportReport | Modal::ImagePreview { .. } => self.run(Cmd::CloseModal, window, cx),
            Modal::MoveTo { papers, to, copy, held } => match (to.clone(), papers.clone(), *copy, held.is_empty()) {
                // With papers held there already, the dialog's first button (and Enter) is 覆盖; a PDF read from outside, which may
                // be known by its file's name alone, is added to what is held.
                (Some(to), papers, copy, free) => {
                    let way = if free || self.shelving(&papers, copy) { wisp_core::transfer::Held::Append } else { wisp_core::transfer::Held::Overwrite };
                    let cmd = if copy { Cmd::CopyPapers(papers, to, way) } else { Cmd::MovePapers(papers, to, way) };
                    self.run(cmd, window, cx)
                }
                (None, ..) => self.choose_only_move_target(cx),
            },
            Modal::Bind { from, to } => match to.clone() {
                Some(to) => {
                    let from = from.clone();
                    self.run(Cmd::Written(crate::written::Do::Bind(from, to)), window, cx)
                }
                None => self.modal_error = t("选一个文献库。").into(),
            },
            Modal::FileInto { papers, to, .. } => match to.clone() {
                Some(to) => {
                    let papers = papers.clone();
                    self.run(Cmd::FileInto(papers, to), window, cx)
                }
                None => self.choose_only_file_target(cx),
            },
            Modal::Section { .. } | Modal::History { .. } => self.submit_manuscript_modal(window, cx),
            Modal::Headings(_) => {
                self.headings_done(true, cx);
                if self.modal.is_none() { window.focus(&self.focus) }
            }
            Modal::ReviewEvidence(_) => self.submit_review_evidence(window, cx),
            Modal::ReviewText { .. } => self.submit_review_text(window, cx),
            Modal::Figure(_) => self.submit_figure(window, cx),
            Modal::Excerpt(_) => self.submit_excerpt(window, cx),
            Modal::WriteFigures => {}
            Modal::Credits(_) => self.run(Cmd::CloseModal, window, cx),
            Modal::Play(_) => self.play_enter(window, cx),
            Modal::Server { url, token } => {
                let (url, token) = (text(url, cx), text(token, cx));
                if url.trim().is_empty() || token.trim().is_empty() { self.modal_error = t("请填上服务器的地址和你的令牌。").to_string(); return cx.notify() }
                self.server_connect(url, token, cx);
            }
            Modal::Complete(form) => {
                if form.chosen.is_some() { self.complete_apply(window, cx) } else if form.by_id { self.complete_lookup(cx) } else { self.complete_find(cx) }
            }
            // The database on offer is the one imported; with none, the button looks for one.
            Modal::Zotero { known, .. } => match known.clone() {
                Some((path, _)) => {
                    self.remember_place(Pick::Zotero, &path, cx);
                    self.zotero_picked(path, cx);
                }
                None => self.run(Cmd::PickZotero, window, cx),
            },
            Modal::ZoteroLibraries { path, chosen, picked, .. } => {
                let (path, chosen, picked) = (path.clone(), *chosen, picked.clone());
                self.import_zotero(path, chosen, picked, cx);
            }
            Modal::ZoteroReport => self.run(Cmd::CloseModal, window, cx),
            Modal::FetchReport => self.run(Cmd::CloseModal, window, cx),
            // What is written is the button's alone: Enter does not write rows the person has not looked over.
            Modal::CompleteMany => {}
            Modal::Library { editing, name, topic, color, hex, .. } => {
                let (name, topic, color) = (text(name, cx), text(topic, cx), color.clone());
                // Something typed in the colour's field that is no colour is said, not passed over for the swatch chosen before.
                let typed = text(hex, cx);
                if !typed.is_empty() && libraries::hex_color(&typed).is_none() {
                    self.modal_error = t("颜色要写成 #RRGGBB，例如 #2F6BDE。").into();
                    return;
                }
                let mut created = None;
                let shelving = self.lib.as_ref().is_some_and(|lib| editing.as_ref() == Some(&lib.info.id) && crate::shelve::read_alone(lib).is_some());
                let result = match editing.clone() {
                    None => libraries::create(&self.root, &name, &topic, &color).map(|info| created = Some(info.id)),
                    Some(id) => {
                        // The open library's own record is the newer one: its screening goal is typed on 筛选 and kept there, not in the home page's list.
                        let Some(mut info) = self.lib.as_ref().filter(|l| l.info.id == id).map(|l| l.info.clone()).or_else(|| self.libraries.iter().find(|l| l.id == id).cloned()) else { return };
                        // 建成文献库: the conversation is the library from now on, in place (`draft.rs`).
                        let made = if info.draft { libraries::promote(&mut info, &name, &topic, &color) } else {
                            (info.name, info.topic, info.color) = (name, topic, color.clone());
                            libraries::save(&info)
                        };
                        made.map(|_| {
                            if let Some(lib) = self.lib.as_mut().filter(|l| l.info.id == info.id) {
                                theme::set_accent(&info.color);
                                window.set_window_title(&format!("{} — Wisp Study", info.name));
                                // A changed topic changes what the assistant is told.
                                lib.library_chat.forget_context();
                                lib.paper_chat.forget_context();
                                lib.info = LibraryInfo { paper_count: lib.info.paper_count, opened_at: lib.info.opened_at.clone(), ..info };
                            }
                        })
                    }
                };
                match result {
                    Ok(()) => {
                        // A colour of one's own that a library took stays in the palette, to be chosen again.
                        if libraries::hex_value(&color).is_some() { self.remember_color(&color, cx) }
                        self.libraries = libraries::list(&self.root);
                        self.run(Cmd::CloseModal, window, cx);
                        if shelving { self.shelved_new(cx) }
                        // A new library opens on its guide: where to start filling it.
                        if let Some(id) = created {
                            self.run(Cmd::OpenLibrary(id), window, cx);
                            self.run(Cmd::OpenGuide(true), window, cx);
                        }
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
            Modal::Rename { id, name } => {
                let (id, name) = (id.clone(), text(name, cx));
                let Some(mut info) = self.lib.as_ref().filter(|l| l.info.id == id).map(|l| l.info.clone()).or_else(|| self.libraries.iter().find(|l| l.id == id).cloned()) else { return };
                info.name = name;
                match libraries::save(&info) {
                    Ok(()) => {
                        if let Some(lib) = self.lib.as_mut().filter(|l| l.info.id == id) {
                            lib.info.name = info.name.clone();
                            window.set_window_title(&format!("{} — Wisp Study", info.name));
                        }
                        self.libraries = libraries::list(&self.root);
                        self.run(Cmd::CloseModal, window, cx);
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
            Modal::RenameChat { talk, id, name } => {
                let (talk, id, name) = (*talk, id.clone(), text(name, cx));
                let Some(lib) = self.lib.as_mut() else { return };
                match lib.store.rename_conversation(&id, &name).and_then(|()| lib.list_history(talk)) {
                    Ok(list) => {
                        if lib.chat(talk).history.is_some() { lib.chat_mut(talk).history = Some(list) }
                        self.run(Cmd::CloseModal, window, cx);
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
            Modal::Tag { tag, name } => {
                let (tag, name) = (tag.clone(), wisp_core::model::clean_tag(&text(name, cx)));
                if name.is_empty() {
                    self.modal_error = t("标签不能没有名字。要去掉它，在标签上点右键选「去掉这个标签」。").into();
                    return;
                }
                // The name of another tag, case and width aside, is that tag: the two become one, spelt its way.
                let into = self.tag_merged(&tag, &name).map(|(kept, _)| kept);
                let name = into.clone().unwrap_or(name);
                if name == tag || self.retag(&tag, Some(&name), cx) {
                    self.run(Cmd::CloseModal, window, cx);
                    if into.is_some() { self.say(tf!("「{tag}」已并入「{name}」。", "“{tag}” is merged into “{name}”."), cx) }
                }
            }
            Modal::PdfPage { page, count } => {
                let (typed, count) = (text(page, cx), *count);
                match crate::library::page_typed(&typed, count) {
                    Ok(page) => {
                        self.run(Cmd::CloseModal, window, cx);
                        if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.go_to(page, cx)) }
                    }
                    Err(why) => self.modal_error = why,
                }
            }
            Modal::PdfZoom(percent) => match crate::pdf::zoom_typed(&text(percent, cx)) {
                Ok(percent) => {
                    self.run(Cmd::CloseModal, window, cx);
                    self.run(Cmd::PdfZoom(crate::pdf::ZoomTo::Set(crate::pdf::Zoom::Percent(percent))), window, cx);
                }
                Err(why) => self.modal_error = why,
            },
            Modal::PdfEvery(every) => {
                let typed = text(every, cx);
                match self.pdf_every_words(&typed) {
                    Ok((every, _)) => self.run(Cmd::PdfMode(crate::pdf_mode::Do::Export(crate::pdf_mode::Way::Every(every))), window, cx),
                    Err(why) => self.modal_error = why,
                }
            }
            Modal::Range { key, low, high } => {
                let (key, low, high) = (key.clone(), text(low, cx), text(high, cx));
                match crate::library::range_value(&key, &low, &high) {
                    Ok(value) => {
                        self.run(Cmd::CloseModal, window, cx);
                        self.run(Cmd::SetFilter(key, value), window, cx);
                    }
                    Err(why) => self.modal_error = why,
                }
            }
            Modal::EmptyTrash { phrase } => {
                if crate::dialogs::phrase_typed(&text(phrase, cx)) { self.run(Cmd::EmptyTrash, window, cx) }
            }
            Modal::TagPapers(_) => self.submit_tag_form(window, cx),
            Modal::KeepLayout { .. } | Modal::Layouts(_) => self.submit_layouts(window, cx),
            Modal::FileNote { file, text: input } => {
                let (file, note) = (file.clone(), text(input, cx));
                if self.change(cx, |lib| lib.store.set_file_note(&file, &note)) { self.run(Cmd::CloseModal, window, cx) }
            }
            Modal::Note { paper_id, text: input } => {
                let (paper_id, note) = (paper_id.clone(), text(input, cx));
                if note.is_empty() {
                    self.modal_error = t("没有内容可以记下。").into();
                    return;
                }
                // Added after what is there: the reader's own notes are never written over.
                let mut joined = String::new();
                let saved = self.edit_paper(&paper_id, cx, |paper| {
                    let before = paper.notes.trim_end();
                    paper.notes = if before.is_empty() { note.clone() } else { format!("{before}\n\n{note}") };
                    joined = paper.notes.clone();
                });
                if !saved { return }
                // What was kept is at the end of the notes: they stay open for the paper, not folded over it (#413).
                if let Some(lib) = self.lib.as_mut() { lib.keep_open(&paper_id, crate::app::Fold::Notes) }
                if let Some(lib) = self.lib.as_ref().filter(|lib| lib.selected.as_deref() == Some(paper_id.as_str())) { lib.notes.update(cx, |input, cx| input.set_text(&joined, cx)) }
                self.run(Cmd::CloseModal, window, cx);
                self.say(t("已记到这篇文献的「我的笔记」里。"), cx);
            }
            Modal::AddById { input, run } => {
                if run.is_some() { return }
                // The text of a reference file pasted here is taken in as the file would be: nothing is looked up.
                // Where they came from is said as a file's is (`import_paths`), the text standing for the file's name.
                let name = t("粘贴的文字").to_string();
                if let Ok(papers) = wisp_core::import::parse_references(&text(input, cx), &tf!("导入 · {name}", "Import · {name}")) {
                    let chosen = self.lib.as_ref().map(|lib| lib.import_tags()).unwrap_or_default();
                    self.run(Cmd::CloseModal, window, cx);
                    return self.take_references(vec![(name, Ok(papers))], &chosen, cx);
                }
                let (ids, words) = lookup::parse_identifiers(&text(input, cx));
                // The web addresses among the other words: an article's page at its publisher, or its PDF.
                let (urls, unknown): (Vec<String>, Vec<String>) = words.into_iter().partition(|word| wisp_core::webpage::is_address(word));
                if ids.is_empty() && urls.is_empty() {
                    self.modal_error = t("没有认出 DOI、PMID 或网址。DOI 形如 10.1038/s41586-020-2649-2，PMID 是一串数字，网址以 https:// 开头。").into();
                    return;
                }
                // Several, or any address, are an import of their own, in the background; what is neither is left out.
                if ids.len() > 1 || !unknown.is_empty() || !urls.is_empty() {
                    self.run(Cmd::CloseModal, window, cx);
                    // The addresses first: the identifiers then join their run, and the words left out are said in it.
                    self.import_urls(urls, cx);
                    self.import_ids(ids, unknown, cx);
                    return;
                }
                *run = Some(IdRun { total: ids.len(), tags: self.lib.as_ref().map(|lib| lib.import_tags()).unwrap_or_default(), ..Default::default() });
                // The dialog that asked, told by its field: closed meanwhile, its answers are dropped, and it is not
                // taken for a dialog opened after it (which it would close, adding papers nobody is waiting for).
                let asked = input.entity_id();
                let library = self.lib.as_ref().map(|l| l.info.id.clone()).unwrap_or_default();
                // The wait is the two services asked about each identifier: a few are asked side by side.
                let queue = std::rc::Rc::new(std::cell::RefCell::new(ids.into_iter().rev().collect::<Vec<_>>()));
                for _ in 0..IMPORT_WORKERS.min(queue.borrow().len()) {
                    let (queue, library) = (queue.clone(), library.clone());
                    cx.spawn_in(window, async move |this, cx| {
                        loop {
                            let Some(id) = queue.borrow_mut().pop() else { break };
                            let looked = id.clone();
                            let found = cx.background_executor().spawn(async move { wisp_net::lookup_paper(&looked) }).await;
                            let open = this.update_in(cx, |this, window, cx| this.added_by_id(asked, &library, id, found, window, cx));
                            if !matches!(open, Ok(true)) { break }
                        }
                    })
                    .detach();
                }
            }
            Modal::Paper(form) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let mut paper = form.id.as_ref().and_then(|id| lib.paper(id)).cloned().unwrap_or_default();
                // The library's tags without the ones only this paper holds: here is where such a tag can be spelt anew.
                let own: &[String] = if paper.screening == "irrelevant" { &[] } else { &paper.tags };
                let known: Vec<(String, usize)> = lib.tags.iter().filter(|(tag, count)| *count > own.contains(tag) as usize).cloned().collect();
                let year = text(&form.year, cx);
                paper.year = match year.parse::<i32>() {
                    Ok(year) => Some(year),
                    Err(_) if year.is_empty() => None,
                    Err(_) => {
                        self.modal_error = t("年份应为数字，例如 2024；不确定可以留空。").into();
                        return;
                    }
                };
                paper.title = text(&form.title, cx);
                paper.authors = text(&form.authors, cx);
                paper.journal = text(&form.journal, cx);
                paper.volume = text(&form.volume, cx);
                paper.issue = text(&form.issue, cx);
                paper.pages = text(&form.pages, cx);
                paper.doi = text(&form.doi, cx);
                paper.pmid = text(&form.pmid, cx);
                paper.url = text(&form.url, cx);
                paper.tags = wisp_core::model::settle_tags(&split_list(&text(&form.tags, cx)), &known);
                paper.abstract_text = text(&form.abstract_text, cx);
                paper.fields.clear();
                for (id, input) in &form.fields {
                    let value = text(input, cx);
                    let kind = lib.fields.iter().find(|f| &f.id == id).map(|f| f.kind);
                    let values = if kind == Some(FieldKind::Tags) { split_list(&value) } else { clean_strings([value]) };
                    if !values.is_empty() { paper.fields.insert(id.clone(), values); }
                }
                for (id, value) in &form.selects {
                    paper.fields.insert(id.clone(), vec![value.clone()]);
                }
                let editing = form.id.is_some();
                let result = if editing { lib.store.save_paper(&mut paper).map(|_| paper.id.clone()) } else { lib.store.add_paper(paper).map(|p| p.id) };
                match result {
                    Ok(id) => {
                        self.change(cx, |_| Ok(()));
                        self.run(Cmd::CloseModal, window, cx);
                        if !editing { self.select(Some(id), window, cx) }
                        // An edited title or abstract is a new text to translate.
                        self.translate_selected(false, cx);
                        self.say(if editing { t("修改已保存。") } else { t("已添加。") }, cx);
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
            Modal::Extract(_) => self.submit_extract(window, cx),
            Modal::Fields { editing, name, options, hint, kind, in_table } => {
                let mut field = FieldDef { id: editing.clone().unwrap_or_default(), name: text(name, cx), kind: *kind, options: split_list(&text(options, cx)), in_table: *in_table, hint: text(hint, cx) };
                let Some(lib) = self.lib.as_mut() else { return };
                match lib.store.save_field(&mut field) {
                    Ok(()) => {
                        self.change(cx, |_| Ok(()));
                        self.fields_dialog(None, window, cx);
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
            Modal::Search { editing, kind, name, query, max, all } => {
                let max_results = if *all && kind != "crossref" {
                    sources::ceiling(kind)
                } else {
                    let Ok(number) = text(max, cx).parse::<usize>() else {
                        self.modal_error = t("每次取回的篇数应为数字，例如 50。").into();
                        return;
                    };
                    number
                };
                let Some(lib) = self.lib.as_mut() else { return };
                // An edited search keeps whether it is enabled.
                let enabled = editing.as_ref().and_then(|id| lib.searches.iter().find(|s| &s.id == id)).is_none_or(|s| s.enabled);
                let mut search = SavedSearch { id: editing.clone().unwrap_or_default(), kind: kind.clone(), name: text(name, cx), query: text(query, cx), max_results, enabled, ..Default::default() };
                match lib.store.save_search(&mut search) {
                    Ok(()) => {
                        // What the old query found says nothing about the new one.
                        (lib.trial, lib.trial_check) = (None, None);
                        self.change(cx, |_| Ok(()));
                        self.run(Cmd::CloseModal, window, cx);
                    }
                    Err(err) => self.modal_error = format!("{err:#}"),
                }
            }
        }
        cx.notify();
    }
}

/// The dialog on show is 按题目补全 opened from 批量补全's table.
fn form_back(modal: &Option<Modal>) -> bool {
    matches!(modal, Some(Modal::Complete(form)) if form.back)
}
