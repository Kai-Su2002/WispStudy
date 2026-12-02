//! 核查's column: what stands beside the conversation, and how it comes to stand there. It has no entrance to be
//! seen: no start on the home page, no button, no line in a menu or a list of commands. It is opened by a command
//! typed in full into an assistant's box (`wisp_core::ai::AUDIT`), on the home page (a conversation is made for
//! it, `audit_anew`) or in a library's 助手 (`audit_open`); once a library holds a check, the conversation's
//! header has the button that brings the column back.
//!
//! The column has two modules (`Module`), chosen in its head: 图片分析, the figures of a paper compared
//! (`audit_pictures.rs`), and 数据分析, its data tables screened (`audit.rs`). Each takes its files here: picked in
//! the system's panel (`Do::Files`) or dropped on the window while the column stands open (`audit_files`). And each
//! goes by steps the person takes: the files are read first, what was found in them is shown to choose from, and
//! nothing is screened or compared before the person says so. For the tables that choice is this file's
//! (`audit_choosing`): the files and the tables found in each, a look at the first rows of the one pointed at, a
//! tick on each that is to be screened, and the one button that screens them.

//!
//! Hidden means out of the documents too: the user's and the developer notes (`docs/dev/`, `CLAUDE.md`) say
//! nothing of this mode, by the owner's wish, so what a maintainer needs is in these comments. The steps that
//! script it in a debug window are listed where they are made (`dev.rs`, at `"ria"`). Checked that way: the
//! command typed on the home page and in a library, tables chosen and screened, a paper's figures framed, one
//! frame drawn with the pointer, compared. Not pressed: the system's panel, a real drop, a handle dragged, the
//! search over the tables. Left out: keys in the two lists, a table's range changed by hand, the figures' run
//! said by the bell.

use crate::app::{Choose, Cmd, Pick, Workspace};
use crate::audit::{grid_cell, Do};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use wisp_core::audit::Auditing;
use wisp_net::pictured;

/// How wide the list of files and tables is beside the look at one, and the column under which the look goes under it.
const LIST_W: f32 = 250.;
const STACK_UNDER: f32 = 600.;
/// A cell of the look at a table.
const CELL_W: f32 = 104.;

/// Words of this file a label table would hold: said in English too (`audit::tests`).
#[cfg(test)]
pub(crate) const LABELS: [&str; 12] = ["核查", "图片分析", "数据分析", "读入", "选表", "筛查", "线索", "规则 + 模型", "只用规则", "全选本文件", "清空本文件", "选择文件…"];

/// The column's two modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Pictures,
    Tables,
}

/// What the column holds beside the two records.
pub(crate) struct Desk {
    /// The column stands beside the conversation.
    pub open: bool,
    /// The module on show; none before one was chosen.
    pub module: Option<Module>,
    /// Whether a model reads the leads the rules find in the tables.
    pub review: bool,
    /// The table found whose first rows are on show, by its place in `Auditing::found`.
    pub look: usize,
    /// The search over the tables found.
    find: Option<Entity<TextInput>>,
    _heard: Option<Subscription>,
    list: ScrollHandle,
}

impl Default for Desk {
    fn default() -> Self {
        Desk { open: false, module: None, review: true, look: 0, find: None, _heard: None, list: ScrollHandle::new() }
    }
}

impl Desk {
    /// What the search holds, in lower case.
    pub(crate) fn finding(&self, cx: &App) -> String {
        self.find.as_ref().map_or(String::new(), |find| find.read(cx).text().trim().to_lowercase())
    }
}

/// The tables found that a search shows, by their places: every word of it stands in the file's name, the
/// worksheet's or the table's. All of them for no search.
pub(crate) fn shown_tables(run: &Auditing, finding: &str) -> Vec<usize> {
    let words: Vec<&str> = finding.split_whitespace().collect();
    (0..run.found.len()).filter(|at| {
        let table = &run.found[*at];
        let named = format!("{} {} {}", run.file_name(table.file), table.worksheet, table.name).to_lowercase();
        words.iter().all(|word| named.contains(word))
    }).collect()
}

/// A flow's steps as one quiet line: those done ticked, the one being done in the text's colour, those to come faint.
pub(crate) fn steps_line(steps: &[&'static str], at: usize) -> Div {
    div().flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).children(steps.iter().enumerate().flat_map(|(n, step)| {
        let colour = if n == at { Theme::text() } else if n < at { Theme::text_secondary() } else { Theme::text_tertiary() };
        let step = div().flex().flex_none().items_center().gap(px(3.)).text_color(colour).when(n == at, |d| d.font_weight(FontWeight::MEDIUM)).children((n < at).then(|| ui::icon("check", 11., Theme::success()))).child(t(step));
        let arrow = (n + 1 < steps.len()).then(|| div().flex_none().text_color(Theme::text_tertiary()).child("›").into_any_element());
        [Some(step.into_any_element()), arrow].into_iter().flatten()
    }))
}

/// A tick box.
pub(crate) fn tick(on: bool) -> Div {
    div().flex_none().size(text_px(15.)).flex().items_center().justify_center().rounded(px(4.)).border_1().border_color(if on { Theme::accent() } else { Theme::line_strong() }).bg(if on { Theme::accent() } else { Theme::bg_body() }).children(on.then(|| ui::icon("check", 11., Theme::on_accent())))
}

/// Why a table was not ticked at first, in the window's language: one of the engine's few reasons.
fn why_words(why: &str) -> &'static str {
    WHYS.into_iter().find(|known| *known == why).map_or("", t)
}

/// The reasons `wisp_core::audit` gives for not ticking a table at first.
pub(crate) const WHYS: [&str; 2] = ["没有成列的数字", "不到 3 行"];

fn is_pdf(path: &std::path::Path) -> bool {
    path.is_file() && pictured::is_pdf(path)
}

impl Workspace {
    /// The column stands beside the library's conversation: what the command does in a library's 助手.
    pub(crate) fn audit_open(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        // The column has the page before the report of a review.
        if let Some(rv) = lib.refereeing.as_mut() { rv.away = true }
        let desk = &mut lib.audit_desk;
        desk.open = true;
        if desk.module.is_none() { desk.module = match (lib.auditing.is_some(), lib.picturing.is_some()) { (true, false) => Some(Module::Tables), (false, true) => Some(Module::Pictures), _ => None } }
        if desk.find.is_none() {
            let find = cx.new(|cx| TextInput::new("搜索文件名、工作表或表名", cx));
            desk._heard = Some(cx.subscribe(&find, |_, _, event: &InputEvent, cx| if *event == InputEvent::Changed { cx.notify() }));
            desk.find = Some(find);
        }
        cx.notify();
    }

    /// What the command does on the home page: a conversation is made for the check and opened with the column,
    /// and the files the box held are the check's.
    pub(crate) fn audit_anew(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let info = match wisp_core::libraries::create_draft(&self.root, t("核查")) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = wisp_core::libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != info.id) { return }
        self.audit_open(cx);
        if !files.is_empty() { self.audit_files(files, cx); }
    }

    /// Files handed to the column: tables are the tables' (with a PDF that came with them as their paper),
    /// pictures the figures', and a PDF without tables the figures' too. What is none of those comes back.
    pub(crate) fn audit_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let (tables, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| crate::audit::is_table(path));
        let (pictures, rest): (Vec<PathBuf>, Vec<PathBuf>) = rest.into_iter().partition(|path| path.is_file() && pictured::is_picture(path));
        let (pdfs, rest): (Vec<PathBuf>, Vec<PathBuf>) = rest.into_iter().partition(|path| is_pdf(path));
        let figures: Vec<PathBuf> = if tables.is_empty() { pdfs.iter().cloned().chain(pictures).collect() } else { pictures };
        if !figures.is_empty() { self.picture_begin(figures, cx) }
        if !tables.is_empty() { self.audit_tables_begin(tables, pdfs.into_iter().next(), cx) }
        rest
    }

    /// The system's panel for a module's files.
    fn audit_pick(&mut self, module: Module, cx: &mut Context<Self>) {
        let (prompt, formats): (&str, Vec<SharedString>) = match module {
            Module::Tables => ("选择数据表（Excel、CSV），论文的 PDF 可以一起选", wisp_core::table::FORMATS.iter().map(|format| SharedString::from(*format)).chain(["pdf".into()]).collect()),
            Module::Pictures => ("选择论文的 PDF，或者图片文件（PNG、JPEG、TIFF）", pictured::PICTURES.iter().map(|format| SharedString::from(*format)).chain(["pdf".into()]).collect()),
        };
        let picked = self.pick_paths(Pick::ChatFile, Choose::Files, t(prompt), Some(formats), cx);
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                match module {
                    Module::Tables => {
                        let (tables, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| crate::audit::is_table(path));
                        if tables.is_empty() { return this.fail(t("先选要核查的数据表：Excel 或 CSV 文件。"), cx) }
                        this.audit_tables_begin(tables, rest.into_iter().find(|path| is_pdf(path)), cx);
                    }
                    Module::Pictures => {
                        let figures: Vec<PathBuf> = paths.into_iter().filter(|path| is_pdf(path) || pictured::is_picture(path)).collect();
                        if !figures.is_empty() { this.picture_begin(figures, cx) }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// What of a command is the column's own, or the figures': done here. What is the tables' record's comes back.
    pub(crate) fn run_audit_desk(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) -> Option<Do> {
        match what {
            Do::Beside(show) => {
                if show { self.audit_open(cx) } else if let Some(lib) = self.lib.as_mut() { lib.audit_desk.open = false }
                if !show && let Some(lib) = self.lib.as_ref() { lib.library_chat.input.read(cx).focus(window) }
            }
            Do::Module(module) => if let Some(lib) = self.lib.as_mut() { lib.audit_desk.module = Some(module) },
            Do::Files(module) => self.audit_pick(module, cx),
            Do::Review(review) => if let Some(lib) = self.lib.as_mut() { lib.audit_desk.review = review },
            Do::Picture(act) => self.run_picture(act, window, cx),
            what => return Some(what),
        }
        cx.notify();
        None
    }

    /// The column: its head with the two modules, and the module on show.
    pub(crate) fn render_audit(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let module = lib.audit_desk.module;
        let (title, (state, acts)) = match module {
            Some(Module::Tables) => (lib.auditing.as_ref().map(|ck| ck.run.title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| t("数据分析").into()), self.audit_tables_head(cx)),
            Some(Module::Pictures) => (lib.picturing.as_ref().map(|lk| lk.run.title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| t("图片分析").into()), self.picture_head(cx)),
            None => (t("核查").to_string(), (t("选一种材料开始").to_string(), vec![])),
        };
        let Some(lib) = self.lib.as_ref() else { return div() };
        let has = match module {
            Some(Module::Tables) => lib.auditing.is_some(),
            Some(Module::Pictures) => lib.picturing.is_some(),
            None => false,
        };
        let pick = |id: &'static str, icon: &'static str, tip: &'static str, of: Module, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, if module == Some(of) { Theme::accent() } else { Theme::text_secondary() }, t(tip)).when(module == Some(of), |d| d.bg(Theme::accent_soft())).on_click(this.on(Cmd::Audit(Do::Module(of)), cx));
        let head = ui::column_head()
            .child(ui::icon("search-check", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().flex().flex_col().pl(px(4.))
                .child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(ui::one_line(&title))))
                .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(state)))
            .child(pick("audit-module-pictures", "images", "图片分析：比对论文里的图", Module::Pictures, self, cx))
            .child(pick("audit-module-tables", "layout-grid", "数据分析：筛查数据表", Module::Tables, self, cx))
            .child(div().flex_none().w(px(1.)).h(text_px(16.)).mx(px(4.)).bg(Theme::line()))
            .children(acts)
            .children(module.filter(|_| has).map(|module| ui::icon_action("audit-files", "folder-open", Theme::text_secondary(), t("换一批文件…")).on_click(self.on(Cmd::Audit(Do::Files(module)), cx))))
            .child(ui::icon_action("audit-close", "x", Theme::text_secondary(), t("收起核查，只留对话")).on_click(self.on(Cmd::Audit(Do::Beside(false)), cx)));
        let choosing = lib.auditing.as_ref().is_some_and(|ck| ck.pending.is_none() && ck.error.is_empty() && ck.run.choosing());
        let body = match module {
            None => self.audit_start_page(width, cx),
            Some(Module::Tables) if !has => self.audit_start_page(width, cx),
            Some(Module::Pictures) if !has => self.audit_start_page(width, cx),
            Some(Module::Tables) if choosing => self.audit_choosing(width, cx),
            Some(Module::Tables) => self.audit_record(width, cx),
            Some(Module::Pictures) => self.picture_body(width, cx),
        };
        div().flex().flex_col().size_full().bg(Theme::bg_body()).child(head).child(body)
    }

    /// Before a module has files: what each module takes and does, and the way to hand it files. With a module
    /// chosen, that module's alone.
    fn audit_start_page(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let module = self.lib.as_ref().and_then(|lib| lib.audit_desk.module);
        let read = (width - 40.).clamp(120., 640.);
        let row = |id: &'static str, icon: &'static str, name: &'static str, says: &'static str, of: Module, this: &Self, cx: &mut Context<Self>| {
            div().flex().items_start().gap(px(12.)).py(px(14.)).border_b_1().border_color(Theme::line())
                .child(div().flex_none().pt(px(2.)).child(ui::icon(icon, 18., Theme::text_secondary())))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.))
                    .child(div().text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t(name)))
                    .child(div().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(t(says))))
                .child(ui::secondary_button(id, t("选择文件…")).flex_none().on_click(this.on(Cmd::Audit(Do::Files(of)), cx)))
        };
        let rows = [
            (Module::Pictures, row("audit-start-pictures", "images", "图片分析", "论文的 PDF 或图片文件。先找出每张图和图里的子图，由你确认哪些参与比对，再查重复使用、局部相同和单图痕迹。", Module::Pictures, self, cx)),
            (Module::Tables, row("audit-start-tables", "layout-grid", "数据分析", "数据表（Excel、CSV），论文的 PDF 可以一起给。先找出文件里的每张表，由你勾选要查哪些，再按规则筛查。", Module::Tables, self, cx)),
        ];
        div().flex().flex_col().flex_1().min_h_0().child(div().id("audit-start").flex_1().min_h_0().overflow_y_scroll().px(px(20.)).py(px(10.)).flex().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col()
                .children(rows.into_iter().filter(|(of, _)| module.is_none_or(|module| module == *of)).map(|(_, row)| row))
                .child(div().pt(px(12.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(format!("{}{}", t("文件也可以直接拖到这一栏上。"), t(wisp_core::audit::DISCLAIMER))))))
    }

    /// The tables found, to choose from: the files and their tables at the left, the first rows of the one pointed
    /// at beside them, and at the foot whether a model reads the leads and the button that screens what is ticked.
    fn audit_choosing(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(ck) = lib.auditing.as_ref() else { return div() };
        let (run, desk) = (&ck.run, &lib.audit_desk);
        let finding = desk.finding(cx);
        let shown = shown_tables(run, &finding);
        let look = if shown.contains(&desk.look) { Some(desk.look) } else { shown.first().copied() };
        let (picked, all) = run.picked(None);
        let file = look.and_then(|at| run.found.get(at)).map(|table| table.file);
        let searching = shown.len() != run.found.len();
        // The files with their tables, as one list.
        let mut rows: Vec<AnyElement> = vec![];
        let mut last = None;
        for at in &shown {
            let table = &run.found[*at];
            if last != Some(table.file) {
                last = Some(table.file);
                let (of_file, in_file) = run.picked(Some(table.file));
                rows.push(div().flex().items_center().gap(px(6.)).px(px(10.)).pt(px(if rows.is_empty() { 6. } else { 12. })).pb(px(4.))
                    .child(ui::icon("file-text", 12., Theme::text_tertiary()))
                    .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(SharedString::from(ui::one_line(run.file_name(table.file)))))
                    .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(format!("{of_file} / {in_file}")))
                    .into_any_element());
            }
            let chosen = look == Some(*at);
            rows.push(div().id(("audit-found", *at)).flex().items_start().gap(px(8.)).mx(px(4.)).px(px(6.)).py(px(5.)).rounded(px(6.)).cursor_pointer().when(chosen, |d| d.bg(Theme::accent_soft())).hover(|s| s.bg(Theme::hover()))
                .child(div().id(("audit-found-tick", *at)).flex_none().pt(px(2.)).child(tick(table.picked)).on_click(self.on(Cmd::Audit(Do::Pick(*at, !table.picked)), cx)))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(div().truncate().text_size(text_px(13.)).line_height(text_px(19.)).text_color(if table.picked { Theme::text() } else { Theme::text_secondary() }).child(SharedString::from(ui::one_line(&table.name))))
                    .child(div().truncate().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_tertiary()).child(tf!("{} · {} 行 × {} 列", "{} · {} rows × {} columns", table.range, table.rows, table.width))))
                .on_click(self.on(Cmd::Audit(Do::Look(*at)), cx))
                .into_any_element());
        }
        if rows.is_empty() { rows.push(div().px(px(10.)).py(px(12.)).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(t("没有名字对得上的表。")).into_any_element()) }
        let wide = width >= STACK_UNDER;
        let list = div().id("audit-found-list").flex().flex_col().overflow_y_scroll().track_scroll(&desk.list).pb(px(8.)).children(rows);
        let list = if wide { list.flex_none().w(px(LIST_W)).h_full().border_r_1().border_color(Theme::line()) } else { list.flex_none().w_full().max_h(px(220.)).border_b_1().border_color(Theme::line()) };
        // The table pointed at: its first rows as the file has them.
        let room = if wide { width - LIST_W } else { width } - 40.;
        let preview = match look.and_then(|at| run.found.get(at).map(|table| (at, table))) {
            None => div().flex_1().min_w_0(),
            Some((at, table)) => {
                let head = div().flex().border_b_1().border_color(Theme::line()).children(table.columns.iter().map(|name| grid_cell(name, CELL_W, Theme::text_secondary(), None).font_weight(FontWeight::MEDIUM)));
                let lines = table.head.iter().map(|row| div().flex().children(row.iter().map(|cell| grid_cell(cell, CELL_W, Theme::text(), None))));
                let more = [(table.rows > table.head.len()).then(|| tf!("前 {} 行", "the first {} rows", table.head.len())), (table.width > table.columns.len()).then(|| tf!("前 {} 列", "the first {} columns", table.columns.len()))].into_iter().flatten().collect::<Vec<_>>();
                div().flex().flex_col().flex_1().min_w_0().min_h_0().child(div().id("audit-found-look").flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(20.)).py(px(12.)).flex().flex_col().gap(px(8.))
                    .child(div().id("audit-look-pick").flex().items_center().gap(px(8.)).cursor_pointer()
                        .child(tick(table.picked))
                        .child(self.selectable("audit-look-name", table.name.clone(), cx).flex_1().min_w_0().text_size(text_px(14.)).line_height(text_px(21.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
                        .on_click(self.on(Cmd::Audit(Do::Pick(at, !table.picked)), cx)))
                    .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{} · {}", run.file_name(table.file), tf!("{} · {} 行 × {} 列，其中 {} 列是数字", "{} · {} rows × {} columns, {} of them numbers", table.range, table.rows, table.width, table.numeric))))
                    .when(!table.why.is_empty(), |d| d.child(div().flex().items_center().gap(px(5.)).text_size(text_px(12.)).text_color(Theme::warning()).child(ui::icon("info", 12., Theme::warning())).child(tf!("没有预先勾上：{}", "Not ticked at first: {}", why_words(&table.why)))))
                    .child(div().id("audit-look-grid").flex_none().max_w(px(room.max(120.))).overflow_x_scroll().rounded(px(6.)).border_1().border_color(Theme::line()).text_size(text_px(11.5)).line_height(text_px(17.)).child(div().flex().flex_col().child(head).children(lines)))
                    .when(!more.is_empty(), |d| d.child(div().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(tf!("这里只显示{}。", "Shown here: {}.", more.join(if crate::i18n::is_english() { ", " } else { "、" }))))))
            }
        };
        let panes = if wide { div().flex().flex_1().min_h_0().child(list).child(preview) } else { div().flex().flex_col().flex_1().min_h_0().child(list).child(preview) };
        let all_words = if searching { ("全选筛选结果", "清空筛选结果") } else { ("全选本文件", "清空本文件") };
        let in_file = file.map(|file| run.picked(Some(file)));
        let counted = match in_file.filter(|_| run.materials.len() > 1 && !searching) {
            Some((of_file, in_file)) => tf!("已选 {} / {} 张 · 本文件 {} / {}", "{} of {} chosen · this file {} of {}", picked, all, of_file, in_file),
            None => tf!("已选 {} / {} 张", "{} of {} chosen", picked, all),
        };
        div().flex().flex_col().flex_1().min_h_0()
            .child(div().flex().flex_none().flex_col().gap(px(8.)).px(px(20.)).pt(px(10.)).pb(px(9.)).border_b_1().border_color(Theme::line())
                .child(steps_line(&["读入", "选表", "筛查", "线索"], 1))
                .child(div().flex().flex_wrap().items_center().gap(px(8.))
                    .children(desk.find.as_ref().filter(|_| run.found.len() > 6).map(|find| div().flex().flex_none().w(px(220.)).items_center().gap(px(6.)).h(text_px(28.)).px(px(8.)).rounded(px(7.)).border_1().border_color(Theme::line()).child(ui::icon("search", 12., Theme::text_tertiary())).child(div().flex_1().min_w_0().child(find.clone()))))
                    .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(counted))
                    .child(ui::ghost_button("audit-pick-all", None, Some(t(all_words.0).into())).on_click(self.on(Cmd::Audit(Do::PickAll(true)), cx)))
                    .child(ui::ghost_button("audit-pick-none", None, Some(t(all_words.1).into())).on_click(self.on(Cmd::Audit(Do::PickAll(false)), cx)))))
            .child(panes)
            .child(div().flex().flex_none().flex_wrap().items_center().gap(px(10.)).px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line())
                .child(div().id("audit-review").flex().flex_none().tooltip(ui::tip(t("规则 + 模型：规则筛出线索后，模型对照论文对数据的交代逐条复核。只用规则：不向模型服务发任何内容"))).child(crate::draft::switch("audit-by", vec![(t("规则 + 模型"), Cmd::Audit(Do::Review(true))), (t("只用规则"), Cmd::Audit(Do::Review(false)))], usize::from(!desk.review), self, cx)))
                .child(div().flex_1())
                .child(if picked == 0 { div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("勾上要筛查的表")).into_any_element() } else { ui::primary_button("audit-confirm", tn!("筛查选中的 {n} 张表", "Screen the {n} chosen", picked, "table")).on_click(self.on(Cmd::Audit(Do::Confirm), cx)).into_any_element() }))
    }
}

#[cfg(test)]
mod tests {
    use super::shown_tables;
    use wisp_core::audit::{Auditing, Candidate, Material};

    #[test]
    fn a_search_shows_the_tables_every_word_of_it_names() {
        let table = |file: usize, name: &str, sheet: &str| Candidate { file, name: name.into(), worksheet: sheet.into(), ..Default::default() };
        let run = Auditing { materials: vec![Material { name: "Table S1.xlsx".into(), ..Default::default() }, Material { name: "growth.csv".into(), ..Default::default() }], found: vec![table(0, "Readme", "Readme"), table(0, "Sheet 2 · Fig. 3", "Sheet 2"), table(1, "growth", "growth")], ..Default::default() };
        assert_eq!(shown_tables(&run, ""), vec![0, 1, 2]);
        assert_eq!(shown_tables(&run, "s1"), vec![0, 1]);
        assert_eq!(shown_tables(&run, "s1 fig"), vec![1]);
        assert_eq!(shown_tables(&run, "growth"), vec![2]);
        assert_eq!(shown_tables(&run, "nothing"), Vec::<usize>::new());
    }
}
