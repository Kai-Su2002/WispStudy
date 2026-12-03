//! 核查's column: what stands beside the conversation, and how it comes to stand there. It has no entrance to be
//! seen: no start on the home page, no button, no line in a menu or a list of commands. It is opened by a command
//! typed in full into an assistant's box (`wisp_core::ai::AUDIT`), on the home page (a conversation is made for
//! it, `audit_anew`) or in a library's 助手 (`audit_open`); once a library holds a check, the conversation's
//! header has the button that brings the column back. The conversation made on the home page is called after the
//! first file handed in, never after the mode, and is gone again when it is left before anything was put in it
//! (`LibraryInfo::blank`, `wisp_core::glance::blank`).
//!
//! The column has two modules (`Module`): the figures of a paper compared (`audit_pictures.rs`), and its data tables
//! screened (`audit.rs`). Four layers stand at the same places in both and at every step (`render_audit`):
//!
//! - the head: the switch between the modules, each with the leads not looked at yet (or a turning mark while it
//!   works), one line of where the module is, what is done with the whole record, and the close button;
//! - a row with the files handed in, as chips, and the steps at its right end; on a page of leads the way back to
//!   what was chosen stands where the chips are;
//! - the page of the step;
//! - the foot (`Foot`): the step's state at the left, its one button at the right.
//!
//! The files are the column's, not a module's (`Stuff`): they are dropped on it or picked in the system's panel
//! (`audit_take`), and part themselves by kind. Tables are the tables', pictures the figures', and a PDF is both's:
//! figures are looked for in it, and it is the paper the tables are held against. A file is added to those there, or
//! taken away (its chip's ×), and only the module it concerns is at its choice again; what is there of the other files
//! stays as the person left it. Where leads would go with that, the person is asked first.
//!
//! A chip is also the way to its file (`Do::File`): a PDF's figures and pages alone, a picture's figure, a table file's
//! tables.
//!
//! Each module goes by steps the person takes: the files are read first, what was found in them is shown to choose
//! from, and nothing is screened or compared before the person says so. For the tables that choice is this file's
//! (`audit_choosing`): the files and the tables found in each, a tick on each that is to be screened and one on a
//! file for all of its, and the first rows of the one pointed at.
//!
//! While the column stands open the conversation is folded to a rail at its left (`render_with_audit`), and comes back
//! when something is handed to it. That is the column's own (`Desk::folded`) and no habit of the person's: the
//! conversation is as it was once the column is closed. A page too narrow for both has them one over the other.
//!
//! The keys (`audit_nav`, `audit_key`) are the column's only while it has the page (`audit_has_page`) and no field has
//! the keyboard. They are actions the workspace binds (`shortcuts.rs`), so they never come to an `on_key_down`.
//!
//! Hidden means out of the documents too: the user's and the developer notes (`docs/dev/`, `CLAUDE.md`) say
//! nothing of this mode, by the owner's wish, so what a maintainer needs is in these comments. The steps that
//! script it in a debug window are listed where they are made (`dev.rs`, at `"ria"`). Checked that way in December
//! 2026: every step of both modules in Chinese light, most in English dark, the keys, the pointer on the figure and in
//! the tray, files dragged and dropped, a comparing stopped, gone on with and left for the home page, the conversation
//! folded, handed a record and dragged wider, a page too narrow for both. Not pressed: the system's panel, a frame's
//! handle dragged, the search over the tables, a model's reading of the leads (only its failing and its stopping).

use crate::app::{Choose, Cmd, Pick, Talk, Workspace};
use crate::audit::{excerpt_grid, Do};
use crate::context::Nav;
use crate::explore::STACK_UNDER as PAGE_STACK_UNDER;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::modal::Modal;
use crate::theme::{self, text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use wisp_core::audit::Auditing;
use wisp_core::libraries;
use wisp_core::settings::Task;
use wisp_net::pictured;

/// How wide the list of files and tables is beside the look at one, and the column under which the look goes under it.
const LIST_W: f32 = 270.;
const STACK_UNDER: f32 = 600.;
/// The rail the conversation is folded to.
pub(crate) const RAIL_W: f32 = 44.;
/// The row of files and steps, and the foot, at the type's size.
const ROW_H: f32 = 44.;
pub(crate) const FOOT_H: f32 = 52.;
/// A column narrower than this says the step it is at alone.
const STEPS_FROM: f32 = 640.;

/// Words of this file a label table would hold: said in English too (`audit::tests`).
#[cfg(test)]
pub(crate) const LABELS: [&str; 12] = ["图片", "数据", "读入", "选表", "筛查", "线索", "规则 + 模型", "只用规则", "选择文件…", "添加文件", "回到子图", "重新选表"];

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
    /// The conversation is folded to its rail while the column stands open.
    pub folded: bool,
    pub module: Module,
    /// The module on show was chosen by the files handed in, not by the person: it may change with what they bring.
    placed: bool,
    /// Whether a model reads the leads the rules find in the tables.
    pub review: bool,
    /// The table found whose first rows are on show, by its place in `Auditing::found`.
    pub look: usize,
    /// The files whose tables are folded away, by their places.
    pub folded_files: HashSet<usize>,
    /// Files that wait for the person's yes: leads go with them.
    held: Vec<PathBuf>,
    /// The search over the tables found.
    find: Option<Entity<TextInput>>,
    _heard: Option<Subscription>,
    list: ScrollHandle,
}

impl Default for Desk {
    fn default() -> Self {
        Desk { open: false, folded: true, module: Module::Pictures, placed: true, review: true, look: 0, folded_files: HashSet::new(), held: vec![], find: None, _heard: None, list: ScrollHandle::new() }
    }
}

impl Desk {
    /// What the search holds, in lower case.
    pub(crate) fn finding(&self, cx: &App) -> String {
        self.find.as_ref().map_or(String::new(), |find| find.read(cx).text().trim().to_lowercase())
    }
}

/// A file handed in, with where each module has it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Stuff {
    name: String,
    from: String,
    /// Why nothing came of it.
    error: String,
    /// Its place among the figures' sources and among the tables' files; and whether it is the paper the tables are held against.
    source: Option<usize>,
    material: Option<usize>,
    paper: bool,
}

/// The foot of a step: its state at the left, and at the right its one button, or why there is none.
pub(crate) struct Foot {
    pub state: AnyElement,
    pub act: AnyElement,
}

impl Foot {
    pub(crate) fn words(state: String, act: AnyElement) -> Foot {
        Foot { state: div().flex_1().min_w_0().truncate().child(state).into_any_element(), act }
    }

    /// In place of a button: why there is nothing to press.
    pub(crate) fn none(why: &'static str) -> AnyElement {
        div().flex_none().text_color(Theme::text_tertiary()).child(t(why)).into_any_element()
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

/// Where an arrow goes among the tables on show (`places`, in order), from `at`, which need not be among them: its
/// file may be folded. None where there is nowhere to go.
fn walked(places: &[usize], at: usize, nav: Nav) -> Option<usize> {
    const SCREENFUL: usize = 10;
    let before = places.iter().rposition(|place| *place < at);
    let after = places.iter().position(|place| *place > at);
    let here = places.iter().position(|place| *place == at);
    let last = places.len().checked_sub(1)?;
    let to = match nav {
        Nav::Up => before?,
        Nav::Down => after?,
        Nav::First => 0,
        Nav::Last => last,
        Nav::PageUp => here.or(after).unwrap_or(last).saturating_sub(SCREENFUL),
        Nav::PageDown => (here.or(before).unwrap_or(0) + SCREENFUL).min(last),
        _ => return None,
    };
    Some(places[to]).filter(|to| *to != at)
}

/// A flow's steps as one quiet line: those done ticked, the one being done in the text's colour, those to come
/// faint. A column too narrow for it says the one being done, and which of how many it is.
fn steps_line(steps: &[&'static str], at: usize, narrow: bool) -> Div {
    let line = div().flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.));
    if narrow { return line.child(div().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t(steps[at.min(steps.len() - 1)]))).child(div().text_color(Theme::text_tertiary()).child(format!("{} / {}", at + 1, steps.len()))) }
    line.children(steps.iter().enumerate().flat_map(|(n, step)| {
        let colour = if n == at { Theme::text() } else if n < at { Theme::text_secondary() } else { Theme::text_tertiary() };
        let step = div().flex().flex_none().items_center().gap(px(3.)).text_color(colour).when(n == at, |d| d.font_weight(FontWeight::MEDIUM)).children((n < at).then(|| ui::icon("check", 11., Theme::success()))).child(t(step));
        let arrow = (n + 1 < steps.len()).then(|| div().flex_none().text_color(Theme::text_tertiary()).child("›").into_any_element());
        [Some(step.into_any_element()), arrow].into_iter().flatten()
    }))
}

/// A tick box: ticked, empty, or (none given) a bar for some of several.
pub(crate) fn tick(on: Option<bool>) -> Div {
    let filled = on != Some(false);
    div().flex_none().size(text_px(15.)).flex().items_center().justify_center().rounded(px(4.)).border_1().border_color(if filled { Theme::accent() } else { Theme::line_strong() }).bg(if filled { Theme::accent() } else { Theme::bg_body() }).children(filled.then(|| ui::icon(if on.is_some() { "check" } else { "minus" }, 11., Theme::on_accent())))
}

/// A line that folds and unfolds what is under it.
pub(crate) fn fold_line(key: impl Into<ElementId>, words: String, open: bool) -> Stateful<Div> {
    div().id(key).flex().flex_none().items_center().gap(px(4.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).cursor_pointer().hover(|s| s.text_color(Theme::text()))
        .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 11., Theme::text_tertiary()))
        .child(words)
}

/// Why a table was not ticked at first, in the window's language: one of the engine's few reasons.
fn why_words(why: &str) -> &'static str {
    WHYS.into_iter().find(|known| *known == why).map_or("", t)
}

/// The reasons `wisp_core::audit` gives for not ticking a table at first.
pub(crate) const WHYS: [&str; 2] = ["没有成列的数字", "不到 3 行"];

fn is_pdf(path: &Path) -> bool {
    path.is_file() && pictured::is_pdf(path)
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()
}

impl Workspace {
    /// The column stands beside the library's conversation: what the command does in a library's 助手.
    pub(crate) fn audit_open(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        // The column has the page before the report of a review.
        if let Some(rv) = lib.refereeing.as_mut() { rv.away = true }
        let desk = &mut lib.audit_desk;
        if !desk.open { desk.folded = true }
        desk.open = true;
        if desk.find.is_none() {
            let find = cx.new(|cx| TextInput::new("搜索文件名、工作表或表名", cx));
            desk._heard = Some(cx.subscribe(&find, |_, _, event: &InputEvent, cx| if *event == InputEvent::Changed { cx.notify() }));
            desk.find = Some(find);
        }
        cx.notify();
    }

    /// What the command does on the home page: a conversation is made for the check and opened with the column,
    /// and the files the box held are the check's. It is called after the first file handed in (`audit_name`).
    pub(crate) fn audit_anew(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let made = libraries::create_draft(&self.root, t("新对话")).and_then(|mut info| {
            info.blank = true;
            libraries::save(&info).map(|()| info)
        });
        let info = match made {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != info.id) { return }
        self.audit_open(cx);
        if !files.is_empty() { self.audit_take(files, window, cx) }
    }

    /// Whether the column has the page, and with it the keys and the files dropped on it: it stands open, and the
    /// page on show is the one it stands on.
    pub(crate) fn audit_has_page(&self) -> bool {
        self.audit_on_show() && self.settings_view.is_none() && !self.home.listing && !self.referee_on_show() && self.lib.as_ref().is_some_and(|lib| lib.info.draft || lib.page == crate::app::Page::Ask)
    }

    // ---- the files

    /// The files handed in, each once, whichever module has it.
    fn audit_stuff(&self) -> Vec<Stuff> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let mut stuff: Vec<Stuff> = lib.picturing.iter().flat_map(|lk| lk.run.sources.iter().enumerate()).map(|(at, source)| Stuff { name: source.name.clone(), from: source.from.clone(), error: source.error.clone(), source: Some(at), ..Default::default() }).collect();
        let Some(ck) = lib.auditing.as_ref() else { return stuff };
        let run = &ck.run;
        // The paper of a record an earlier build made is known by its file in the library.
        let pdf = if !run.pdf.is_empty() { run.pdf.clone() } else if run.pages > 0 { lib.pdf_file(run.text_of()).map(|file| file.title.clone()).filter(|title| !title.is_empty()).unwrap_or_else(|| run.title.clone()) } else { String::new() };
        let mut paper = |name: String, from: String| match stuff.iter_mut().find(|one| if from.is_empty() || one.from.is_empty() { one.name == name } else { one.from == from }) {
            Some(one) => {
                one.paper = true;
                // A PDF without a figure is the tables' paper all the same.
                if one.error == pictured::NO_FIGURE { one.error.clear() }
            }
            None => stuff.push(Stuff { name, from, paper: true, ..Default::default() }),
        };
        if !pdf.is_empty() { paper(pdf, run.pdf_from.clone()) }
        if let Some(pending) = &ck.pending {
            if let Some(path) = &pending.pdf { paper(file_name(path), path.display().to_string()) }
            stuff.extend(pending.tables.iter().map(|path| Stuff { name: file_name(path), from: path.display().to_string(), ..Default::default() }));
        }
        stuff.extend(run.materials.iter().enumerate().map(|(at, material)| Stuff { name: material.name.clone(), from: material.from.clone(), error: material.error.clone(), material: Some(at), ..Default::default() }));
        stuff
    }

    /// Whether the figures' leads would go with a change of their files, and the tables'.
    fn audit_would_lose(&self, pictures: bool, tables: bool) -> usize {
        let Some(lib) = self.lib.as_ref() else { return 0 };
        let figures = lib.picturing.as_ref().filter(|_| pictures).map_or(0, |lk| lk.run.leads.len());
        figures + lib.auditing.as_ref().filter(|_| tables).map_or(0, |ck| ck.run.leads.len())
    }

    /// Files handed to the column, dropped on it or picked. What is none of the column's kinds is said and left; a check
    /// another person handed on is opened by itself (`audit_handed.rs`).
    pub(crate) fn audit_take(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let (packed, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| path.is_file() && wisp_core::archive::is_archive_name(path));
        for path in packed { self.audit_hand_in(path, window, cx) }
        if paths.is_empty() { return }
        let (paths, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| crate::audit::is_table(path) || is_pdf(path) || path.is_file() && pictured::is_picture(path));
        if !rest.is_empty() {
            let named = rest.iter().take(3).map(|path| file_name(path)).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
            self.fail(tf!("没有收：{named}。这里收 PDF、图片（PNG、JPEG、TIFF）和数据表（Excel、CSV）。", "Not taken: {named}. PDFs, pictures (PNG, JPEG, TIFF) and tables (Excel, CSV) are taken here."), cx);
        }
        if paths.is_empty() { return }
        let (busy_pictures, busy_tables) = self.audit_busy();
        let tables = paths.iter().any(|path| crate::audit::is_table(path));
        let figures = paths.iter().any(|path| !crate::audit::is_table(path));
        let paper = figures && paths.iter().any(|path| is_pdf(path)) && self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()).is_some_and(|ck| ck.run.pages == 0 && ck.run.pdf.is_empty());
        if figures && busy_pictures { return self.fail(t("图片这边还在做：等它做完，或者停下它，再添加文件。"), cx) }
        if tables && busy_tables { return self.fail(t("数据这边还在做：等它做完，或者停下它，再添加文件。"), cx) }
        let lost = self.audit_would_lose(figures, tables || paper);
        if lost > 0 {
            if let Some(lib) = self.lib.as_mut() { lib.audit_desk.held = paths }
            self.modal_error.clear();
            self.modal = Some(Modal::Confirm {
                title: t("添加这些文件？").into(),
                message: tn!("要从确认那一步重新来：现在的 {n} 条线索会清掉，已经划掉的再找到时仍是划掉的。", "It goes back to the step before: {n} will be cleared. Those struck out stay so when they are found again.", lost, "lead"),
                action: t("添加").into(),
                cmd: Cmd::Audit(Do::Add),
            });
            return cx.notify();
        }
        self.audit_put(paths, window, cx);
    }

    /// The files go to the modules that read them.
    fn audit_put(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // One handed in a second time is there already; one nothing came of is read again.
        let mut paths = paths;
        let mut again = vec![];
        for one in self.audit_stuff() {
            let Some(at) = paths.iter().position(|path| path.display().to_string() == one.from) else { continue };
            // So is a picture whose figure was removed: handed in again, it is wanted again.
            let empty = one.source.is_some_and(|at| !is_pdf(Path::new(&one.from)) && self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).is_some_and(|lk| lk.run.figures.iter().all(|figure| figure.source != at)));
            if one.error.is_empty() && !empty { paths.remove(at); } else { again.push(one) }
        }
        for one in again.iter().rev() { self.audit_drop_now(one, cx) }
        if paths.is_empty() { return cx.notify() }
        self.audit_name(&paths, window);
        let (tables, figures): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| crate::audit::is_table(path));
        let Some(lib) = self.lib.as_mut() else { return };
        let checked = lib.auditing.as_ref().map(|ck| ck.run.pages > 0 || !ck.run.pdf.is_empty());
        // The paper the tables are held against: a PDF that came now, else one that was there for its figures.
        let known = || lib.picturing.iter().flat_map(|lk| lk.run.sources.iter()).map(|source| PathBuf::from(&source.from)).find(|path| is_pdf(path));
        let paper = figures.iter().find(|path| is_pdf(path)).cloned().or_else(known).filter(|_| checked != Some(true));
        lib.audit_desk.module = if figures.is_empty() { Module::Tables } else { Module::Pictures };
        lib.audit_desk.placed = true;
        if !figures.is_empty() { self.picture_add(figures, cx) }
        if !tables.is_empty() || (checked == Some(false) && paper.is_some()) { self.audit_tables_add(tables, paper, cx) }
        cx.notify();
    }

    /// The conversation made for the check is called after the first file handed in: the paper's when there is one.
    fn audit_name(&mut self, paths: &[PathBuf], window: &mut Window) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.blank) else { return };
        let Some(stem) = paths.iter().find(|path| is_pdf(path)).or(paths.first()).and_then(|path| path.file_stem()) else { return };
        let name = libraries::draft_title(&stem.to_string_lossy());
        if !name.is_empty() { lib.info.name = name }
        lib.info.blank = false;
        let _ = libraries::save(&lib.info);
        window.set_window_title(&format!("{} — Wisp Study", lib.info.name));
        self.libraries = libraries::list(&self.root);
    }

    /// What a module's reading of the files came to is here: the column shows the module that has something to
    /// choose from, when the person did not choose one.
    pub(crate) fn audit_place(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        let bare = lib.picturing.as_ref().is_none_or(|lk| lk.run.figures.is_empty() && !lk.working());
        if lib.audit_desk.placed && bare && lib.auditing.is_some() { lib.audit_desk.module = Module::Tables }
    }

    /// Whether the figures' module is at work, and the tables'.
    fn audit_busy(&self) -> (bool, bool) {
        self.lib.as_ref().map_or((false, false), |lib| (lib.picturing.as_ref().is_some_and(|lk| lk.working()), lib.auditing.as_ref().is_some_and(|ck| ck.busy())))
    }

    /// A chip's ×: the file goes from both modules, once the person agreed to what goes with it.
    fn audit_drop(&mut self, at: usize, cx: &mut Context<Self>) {
        let stuff = self.audit_stuff();
        let Some(one) = stuff.get(at) else { return };
        let lost = self.audit_would_lose(one.source.is_some(), one.material.is_some() || one.paper);
        if lost == 0 { return self.audit_drop_now(one, cx) }
        self.modal_error.clear();
        self.modal = Some(Modal::Confirm {
            title: tf!("去掉「{}」？", "Take “{}” away?", one.name),
            message: tn!("要从确认那一步重新来：现在的 {n} 条线索会清掉。文件本身不受影响。", "It goes back to the step before: {n} will be cleared. The file itself is not touched.", lost, "lead"),
            action: t("去掉").into(),
            cmd: Cmd::Audit(Do::Drop(at, true)),
        });
        cx.notify();
    }

    fn audit_drop_now(&mut self, one: &Stuff, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let (Some(at), Some(lk)) = (one.source, lib.picturing.as_mut()) { lk.drop_source(at) }
        let mut read = false;
        if let Some(ck) = lib.auditing.as_mut() {
            if let Some(at) = one.material { read |= ck.run.drop_material(at) }
            if one.paper { read |= ck.run.set_paper("", "", "", None) }
            if read { ck.chosen_anew() }
        }
        self.picture_keep(cx);
        self.audit_keep(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        // A record without a file is none.
        if lib.picturing.as_ref().is_some_and(|lk| lk.run.sources.is_empty()) { lib.picturing = None }
        if lib.auditing.as_ref().is_some_and(|ck| ck.pending.is_none() && ck.run.materials.is_empty()) { lib.auditing = None }
        cx.notify();
    }

    /// The system's panel for files.
    fn audit_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let formats = wisp_core::table::FORMATS.iter().chain(pictured::PICTURES.iter()).map(|format| SharedString::from(*format)).chain(["pdf".into(), wisp_core::archive::EXTENSION.into()]).collect();
        let picked = self.pick_paths(Pick::ChatFile, Choose::Files, t("选择论文的 PDF、图片和数据表，可以一起选"), Some(formats), cx);
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            this.update_in(cx, |this, window, cx| if this.lib.as_ref().is_some_and(|lib| lib.info.id == library) { this.audit_take(paths, window, cx) }).ok();
        })
        .detach();
    }

    // ---- commands and keys

    /// What of a command is the column's own, or the figures': done here. What is the tables' record's comes back.
    pub(crate) fn run_audit_desk(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) -> Option<Do> {
        // What is clicked here is what the keys are for next: a field that had the keyboard lets go of it.
        if matches!(what, Do::Pick(..) | Do::PickFile(..) | Do::Look(_) | Do::Cut(..)) || matches!(&what, Do::Picture(act) if !matches!(act, crate::audit_pictures::Act::Hand(_) | crate::audit_pictures::Act::Hover(..))) { window.focus(&self.focus) }
        match what {
            Do::Beside(show) => {
                if show { self.audit_open(cx) } else if let Some(lib) = self.lib.as_mut() { lib.audit_desk.open = false }
                if !show && let Some(lib) = self.lib.as_ref() { lib.library_chat.input.read(cx).focus(window) }
            }
            Do::Module(module) => {
                if let Some(lib) = self.lib.as_mut() { (lib.audit_desk.module, lib.audit_desk.placed) = (module, false) }
                window.focus(&self.focus);
            }
            Do::Chat(show) => {
                let lib = self.lib.as_mut()?;
                lib.audit_desk.folded = !show;
                if show { lib.library_chat.input.read(cx).focus(window) } else { window.focus(&self.focus) }
            }
            Do::Files => self.audit_pick(window, cx),
            Do::File(at) => {
                let stuff = self.audit_stuff();
                let one = stuff.get(at)?;
                let lib = self.lib.as_mut()?;
                window.focus(&self.focus);
                if let Some(source) = one.source {
                    (lib.audit_desk.module, lib.audit_desk.placed) = (Module::Pictures, false);
                    self.run_picture(crate::audit_pictures::Act::File(source), window, cx);
                } else if let Some(file) = one.material {
                    (lib.audit_desk.module, lib.audit_desk.placed) = (Module::Tables, false);
                    lib.audit_desk.folded_files.remove(&file);
                    if let Some(first) = lib.auditing.as_ref().and_then(|ck| ck.run.found.iter().position(|table| table.file == file)) { lib.audit_desk.look = first }
                }
            }
            Do::Add => {
                self.modal = None;
                let held = self.lib.as_mut().map(|lib| std::mem::take(&mut lib.audit_desk.held)).unwrap_or_default();
                if !held.is_empty() { self.audit_put(held, window, cx) }
            }
            Do::Drop(at, false) => self.audit_drop(at, cx),
            Do::Drop(at, true) => {
                self.modal = None;
                if let Some(one) = self.audit_stuff().get(at) { self.audit_drop_now(one, cx) }
            }
            Do::Review(review) => if let Some(lib) = self.lib.as_mut() { lib.audit_desk.review = review },
            Do::Look(at) => if let Some(lib) = self.lib.as_mut() { lib.audit_desk.look = at },
            Do::FoldFile(file) => if let Some(lib) = self.lib.as_mut() && !lib.audit_desk.folded_files.remove(&file) { lib.audit_desk.folded_files.insert(file); },
            Do::HandOut => self.audit_hand_out(None, cx),
            Do::Picture(act) => self.run_picture(act, window, cx),
            what => return Some(what),
        }
        cx.notify();
        None
    }

    /// The conversation comes back beside the column: what is handed to it is seen arriving there.
    pub(crate) fn audit_chat_back(&mut self) {
        if let Some(lib) = self.lib.as_mut() { lib.audit_desk.folded = false }
    }

    /// Whether the tables are being chosen: found and not screened, or looked at again from their leads.
    pub(crate) fn audit_choosing_tables(&self) -> bool {
        self.lib.as_ref().and_then(|lib| lib.auditing.as_ref()).is_some_and(|ck| ck.pending.is_none() && ck.error.is_empty() && (ck.run.choosing() || ck.before.is_some()))
    }

    /// J and K: to the next of the list, whatever the arrows do there.
    pub(crate) fn audit_next(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_none() && self.modal.is_none() { self.picture_unpick(); }
        self.nav(nav, window, cx);
    }

    /// An arrow, Home, End or a screenful, while the column has the page: among the tables to choose from it goes
    /// from one to the next whatever file it is of, and ← and → fold and unfold the file; among the leads it goes
    /// to the next and opens it; among the figures to the next figure, or with a panel picked it moves that.
    pub(crate) fn audit_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        if lib.audit_desk.module == Module::Pictures { return self.picture_nav(nav, cx) }
        if !self.audit_choosing_tables() { return self.audit_walk(nav, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let (Some(ck), desk) = (lib.auditing.as_ref(), &mut lib.audit_desk) else { return };
        let shown = shown_tables(&ck.run, &desk.finding(cx));
        let at = if shown.contains(&desk.look) { desk.look } else { shown.first().copied().unwrap_or(0) };
        let Some(file) = ck.run.found.get(at).map(|table| table.file) else { return };
        match nav {
            Nav::Left => { desk.folded_files.insert(file); }
            Nav::Right => { desk.folded_files.remove(&file); }
            _ => {
                let places: Vec<usize> = shown.into_iter().filter(|at| !desk.folded_files.contains(&ck.run.found[*at].file)).collect();
                let Some(to) = walked(&places, at, nav) else { return };
                desk.look = to;
                // Into view with it: the row, and its file's row when it is the file's first.
                let row = self.audit_table_rows_list(cx).iter().position(|row| *row == Row::Table(to));
                let Some(lib) = self.lib.as_ref() else { return };
                if let Some(row) = row {
                    if row == 1 { lib.audit_desk.list.scroll_to_item(0) } else { lib.audit_desk.list.scroll_to_item(row) }
                }
                self.table_keys_used(cx);
            }
        }
        cx.notify();
    }

    /// A letter or the space bar, while the column has the page: the space ticks the table pointed at, X strikes
    /// out the lead gone to and goes on.
    pub(crate) fn audit_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let module = lib.audit_desk.module;
        match key {
            "space" if module == Module::Tables && self.audit_choosing_tables() => {
                let Some(ck) = lib.auditing.as_ref() else { return };
                let shown = shown_tables(&ck.run, &lib.audit_desk.finding(cx));
                let at = if shown.contains(&lib.audit_desk.look) { Some(lib.audit_desk.look) } else { shown.first().copied() };
                let Some((at, picked)) = at.and_then(|at| ck.run.found.get(at).map(|table| (at, table.picked))) else { return };
                self.table_keys_used(cx);
                self.run_audit(Do::Pick(at, !picked), window, cx);
            }
            "x" if module == Module::Tables && !self.audit_choosing_tables() => self.audit_strike(cx),
            "x" if module == Module::Pictures => self.picture_strike(cx),
            "backspace" if module == Module::Pictures => self.run_picture(crate::audit_pictures::Act::Untick, window, cx),
            "delete" if module == Module::Pictures => self.run_picture(crate::audit_pictures::Act::Delete, window, cx),
            "undo" | "redo" => match module {
                Module::Pictures => self.run_picture(if key == "undo" { crate::audit_pictures::Act::Undo } else { crate::audit_pictures::Act::Redo }, window, cx),
                Module::Tables => self.audit_undo(key == "undo", cx),
            },
            _ => {}
        }
    }

    /// The keys of the tables' list were used: they are not said at its foot any more.
    fn table_keys_used(&mut self, cx: &mut Context<Self>) {
        if self.settings.table_keys_known { return }
        self.settings.table_keys_known = true;
        self.save_settings(cx);
    }

    // ---- what it looks like

    /// The assistant's page with the column beside the conversation: the conversation folded to a rail at the left
    /// or, brought back, between the rail and the column; under the column where the page is too narrow for both.
    pub(crate) fn render_with_audit(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let height = f32::from(window.viewport_size().height) - ui::strip_h();
        if width < PAGE_STACK_UNDER {
            let column = self.render_audit(width, height * 0.6, cx);
            return div().id("audit-page").flex().flex_col().size_full()
                .child(div().flex().flex_none().w(px(width)).h(relative(0.6)).overflow_hidden().border_b_1().border_color(Theme::line()).child(column))
                .child(div().flex_1().min_h_0().w(px(width)).overflow_hidden().child(self.render_chat(Talk::Library, window, cx)))
                .into_any_element();
        }
        let room = width - RAIL_W;
        let folded = self.lib.as_ref().is_none_or(|lib| lib.audit_desk.folded);
        let chat_width = if folded { 0. } else { self.explore_chat_width(room) };
        let chat = (!folded).then(|| self.render_chat(Talk::Library, window, cx));
        let column = self.render_audit(room - chat_width, height, cx);
        let held = self.resizing == Some(crate::app::Edge::Canvas);
        div().id("audit-page").relative().flex().size_full()
            .child(self.audit_rail(folded, cx))
            // Widths in pixels for both: a conversation that shares the row is measured wider than it is drawn.
            .children(chat.map(|chat| div().flex_none().w(px(chat_width)).h_full().overflow_hidden().border_l_1().border_color(Theme::line()).child(chat)))
            .child(div().relative().flex().flex_none().w(px(room - chat_width)).h_full().border_l_1().border_color(Theme::line()).when(!folded, |d| d.child(ui::strip_cap(Theme::bg_body()))).child(column))
            .when(!folded, |d| d.child(crate::explore_detail::edge("audit-edge", RAIL_W + chat_width, crate::app::Edge::Canvas, held, cx)))
            .into_any_element()
    }

    /// The rail the conversation is folded to: its icon, which brings it back and folds it again from the same place,
    /// with how many things were handed over and wait in its box.
    fn audit_rail(&self, folded: bool, cx: &mut Context<Self>) -> Div {
        let waiting = self.lib.as_ref().map_or(0, |lib| lib.library_chat.pastes.len());
        let answering = self.lib.as_ref().is_some_and(|lib| lib.library_chat.busy);
        let tip = if folded { t("展开对话") } else { t("收起对话") };
        let icon = div().id("audit-chat").relative().flex().flex_none().items_center().justify_center().size(px(30.)).rounded(px(7.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).active(|s| s.bg(Theme::pressed())).when(!folded, |d| d.bg(Theme::accent_soft())).tooltip(ui::tip(tip))
            .child(if answering { ui::spinner("audit-chat-answering", 15., Theme::accent()).into_any_element() } else { ui::icon("message-square", 16., if folded { Theme::text_secondary() } else { Theme::accent() }).into_any_element() })
            .when(waiting > 0, |d| d.child(div().absolute().top(px(-2.)).right(px(-3.)).flex().items_center().justify_center().min_w(px(14.)).h(px(14.)).px(px(3.)).rounded_full().bg(Theme::accent()).text_color(Theme::on_accent()).text_size(px(9.5)).line_height(px(14.)).child(waiting.to_string())))
            .on_click(self.on(Cmd::Audit(Do::Chat(folded)), cx));
        div().flex().flex_col().flex_none().w(px(RAIL_W)).h_full().bg(Theme::bg_sunken())
            .child(div().flex().flex_none().items_center().justify_center().h(ui::head_h()).border_b_1().border_color(Theme::line()).child(icon))
    }

    /// The column: its head, the row of files and steps, the page of the step, and its foot.
    pub(crate) fn render_audit(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let module = lib.audit_desk.module;
        let (pictures, tables) = (lib.picturing.is_some(), lib.auditing.is_some());
        let stuff = self.audit_stuff();
        let body_height = height - f32::from(ui::head_h()) - f32::from(text_px(ROW_H)) - f32::from(text_px(FOOT_H));
        // The module's own: what it says of itself, where its steps are, whether the way back stands in the row, the page and the foot.
        let (state, steps, at, back, (body, foot)): (String, [&'static str; 4], usize, Option<(&'static str, &'static str, Cmd)>, (Div, Option<Foot>)) = match module {
            Module::Pictures => {
                let steps = ["找图", "定子图", "比对", "线索"];
                let (leads, done) = (lib.picturing.as_ref().is_some_and(|lk| lk.on_leads()), self.picture_step() == 3);
                let back = || Some(("回到子图", if done { "回去看或改参与比对的子图。没有改动的话，线索都还在" } else { "回去看参与比对的子图，已经找到的还在" }, Cmd::Audit(Do::Picture(crate::audit_pictures::Act::Back))));
                if pictures { (self.picture_state(), steps, self.picture_step(), leads.then(back).flatten(), self.picture_page(width, body_height, cx)) } else { (t("还没有材料").into(), steps, 0, None, (self.audit_start_page(module, &stuff, width, cx), None)) }
            }
            Module::Tables => {
                let steps = ["读入", "选表", "筛查", "线索"];
                let back = || Some(("重新选表", "回去看或改选中的表。没有改动的话，线索都还在", Cmd::Audit(Do::Back)));
                if tables { (self.audit_state(), steps, self.audit_step(), (self.audit_step() == 3).then(back).flatten(), if self.audit_choosing_tables() { self.audit_choosing(width, cx) } else { self.audit_record(width, cx) }) } else { (t("还没有材料").into(), steps, 0, None, (self.audit_start_page(module, &stuff, width, cx), None)) }
            }
        };
        let state = if !pictures && !tables { t("还没有材料").to_string() } else { state };
        let head = self.audit_head(module, state, cx);
        let narrow = width < STEPS_FROM;
        let began = !stuff.is_empty();
        let row = div().flex().flex_none().items_center().gap(px(10.)).h(text_px(ROW_H)).px(px(16.)).border_b_1().border_color(Theme::line())
            .child(match back {
                Some((words, tip, cmd)) => div().flex().flex_1().min_w_0().child(ui::secondary_button("audit-back", format!("← {}", t(words))).h(text_px(28.)).px(px(10.)).text_size(text_px(12.5)).tooltip(ui::tip(t(tip))).on_click(self.on(cmd, cx))),
                None => self.audit_chips(&stuff, cx),
            })
            .child(steps_line(&steps, at, narrow));
        div().group("audit-column").relative().flex().flex_col().size_full().bg(Theme::bg_body())
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                this.audit_take(paths.paths().to_vec(), window, cx)
            }))
            .child(head)
            .when(began, |d| d.child(row))
            .child(body)
            .children(foot.map(|foot| div().flex().flex_none().items_center().gap(px(12.)).h(text_px(FOOT_H)).px(px(16.)).border_t_1().border_color(Theme::line()).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(foot.state).child(foot.act)))
            // While files are dragged over it, the column says it takes them (a group of its own, or it hears of no drag).
            .child(div().group("audit-dropping").absolute().top_0().left_0().size_full().invisible().group_drag_over::<ExternalPaths>("audit-column", |style| style.visible())
                .child(div().absolute().top(px(6.)).left(px(6.)).right(px(6.)).bottom(px(6.)).flex().items_center().justify_center().rounded(px(12.)).border_2().border_dashed().border_color(Theme::accent())
                    .child(div().flex().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).rounded(px(10.)).bg(Theme::bg_body()).shadow(theme::shadow_panel()).text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(ui::icon("files", 16., Theme::accent())).child(t("松开，放进这一栏")))))
    }

    /// The head: the two modules as a switch, where the one on show is, and what is done with its whole record.
    fn audit_head(&self, module: Module, state: String, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let (busy_pictures, busy_tables) = self.audit_busy();
        let segment = |id: &'static str, name: &'static str, of: Module, busy: bool, unseen: usize, this: &Self, cx: &mut Context<Self>| {
            let on = module == of;
            div().id(id).flex().flex_none().items_center().justify_center().gap(px(6.)).h(text_px(24.)).px(px(12.)).rounded(px(7.)).cursor_pointer()
                .when(on, |d| d.bg(Theme::segment()).shadow(theme::shadow_card()).font_weight(FontWeight::MEDIUM))
                .when(!on, |d| d.text_color(Theme::text_secondary()).hover(|s| s.text_color(Theme::text())))
                .child(t(name))
                .children(busy.then(|| ui::spinner(SharedString::from(format!("{id}-busy")), 11., Theme::accent())))
                .when(!busy && unseen > 0, |d| d.child(div().flex().items_center().justify_center().min_w(text_px(16.)).h(text_px(16.)).px(px(4.)).rounded_full().bg(Theme::note()).text_color(Theme::warning()).text_size(text_px(10.5)).font_weight(FontWeight::MEDIUM).child(unseen.to_string())))
                .on_click(this.on(Cmd::Audit(Do::Module(of)), cx))
        };
        let unseen = (lib.picturing.as_ref().map_or(0, |lk| lk.unseen(module == Module::Pictures)), lib.auditing.as_ref().map_or(0, |ck| ck.unseen(module == Module::Tables)));
        let switch = div().flex().flex_none().gap(px(2.)).p(px(2.)).rounded(px(9.)).bg(Theme::groove()).text_size(text_px(12.5))
            .child(segment("audit-module-pictures", "图片", Module::Pictures, busy_pictures, unseen.0, self, cx))
            .child(segment("audit-module-tables", "数据", Module::Tables, busy_tables, unseen.1, self, cx));
        let (hand, copy, some) = match module {
            Module::Pictures => (Do::Picture(crate::audit_pictures::Act::Hand(None)), Do::Picture(crate::audit_pictures::Act::Copy), lib.picturing.as_ref().is_some_and(|lk| !lk.run.leads.is_empty())),
            Module::Tables => (Do::Hand(None), Do::Copy, lib.auditing.as_ref().is_some_and(|ck| !ck.run.leads.is_empty())),
        };
        let frames = module == Module::Pictures && lib.picturing.as_ref().is_some_and(|lk| !lk.run.panels.is_empty());
        ui::column_head()
            .child(switch)
            .child(div().flex_1().min_w_0().pl(px(8.)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&state))))
            .when(some, |d| d
                .child(ui::icon_action("audit-hand", "quote", Theme::text_secondary(), t("把整份核查记录交给对话")).on_click(self.on(Cmd::Audit(hand), cx)))
                .child(ui::icon_action("audit-copy", "copy", Theme::text_secondary(), t("复制核查记录")).on_click(self.on(Cmd::Audit(copy), cx))))
            .children(self.audit_export_button(frames, cx))
            .child(ui::icon_action("audit-close", "x", Theme::text_secondary(), t("收起这一栏，只留对话")).on_click(self.on(Cmd::Audit(Do::Beside(false)), cx)))
    }

    /// The files handed in as chips, each with the way to take it away, and the one that adds more: on one row
    /// whatever their number, which is moved sideways where they are too many.
    fn audit_chips(&self, stuff: &[Stuff], cx: &mut Context<Self>) -> Div {
        let (busy_pictures, busy_tables) = self.audit_busy();
        let chips: Vec<Stateful<Div>> = stuff.iter().enumerate().map(|(n, one)| {
            let busy = (one.source.is_some() && busy_pictures) || ((one.material.is_some() || one.paper || one.source.is_none()) && busy_tables);
            let bad = !one.error.is_empty();
            let pages = one.source.is_some() && is_pdf(Path::new(&one.from));
            let says = [bad.then(|| crate::i18n::reasons(&one.error)), pages.then(|| t("点开只看这个文件：它的图，和没取的每一页").to_string())];
            let tip = std::iter::once(one.name.clone()).chain(says.into_iter().flatten()).collect::<Vec<_>>().join("\n");
            let on = one.source.is_some() && self.lib.as_ref().is_some_and(|lib| lib.audit_desk.module == Module::Pictures && lib.picturing.as_ref().is_some_and(|lk| lk.file() == one.source));
            let goes = one.source.is_some() || one.material.is_some();
            div().id(("audit-file", n)).flex().flex_none().items_center().gap(px(4.)).max_w(px(220.)).h(text_px(26.)).pl(px(9.)).pr(px(if busy { 9. } else { 3. })).rounded(px(7.)).border_1().border_color(if on { Theme::accent() } else if bad { Theme::warning() } else { Theme::line() }).when(on, |d| d.bg(Theme::accent_soft())).text_size(text_px(12.)).text_color(if on { Theme::accent() } else if bad { Theme::warning() } else { Theme::text_secondary() }).tooltip(ui::tip(tip))
                .when(goes, |d| d.cursor_pointer().when(!on, |d| d.hover(|s| s.bg(Theme::hover()))).on_click(self.on(Cmd::Audit(Do::File(n)), cx)))
                .children(bad.then(|| ui::icon("triangle-alert", 11., Theme::warning())))
                .child(div().min_w_0().truncate().child(SharedString::from(ui::one_line(&one.name))))
                .when(!busy, |d| d.child(div().id(("audit-file-drop", n)).flex().flex_none().items_center().justify_center().size(px(18.)).rounded(px(5.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t("去掉这个文件"))).child(ui::icon("x", 11., Theme::text_tertiary())).on_click(self.on_alone(Cmd::Audit(Do::Drop(n, false)), cx))))
        }).collect();
        let more = div().id("audit-add").flex().flex_none().items_center().gap(px(4.)).h(text_px(26.)).px(px(9.)).rounded(px(7.)).border_1().border_dashed().border_color(Theme::line_strong()).text_size(text_px(12.)).text_color(Theme::accent()).cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t("加进来，不换掉已有的；也可以直接拖到这一栏"))).child(ui::icon("plus", 12., Theme::accent())).child(t("添加文件")).on_click(self.on(Cmd::Audit(Do::Files), cx));
        div().flex().flex_1().min_w_0().items_center().gap(px(6.))
            .child(div().id("audit-files").flex().min_w_0().items_center().gap(px(6.)).overflow_x_scroll().children(chips))
            .child(more)
    }

    /// Before a module has files: the one place for them, with the one button, and what each module takes and does.
    /// A module without files of its own while the other has some says what it wants.
    fn audit_start_page(&self, module: Module, stuff: &[Stuff], width: f32, cx: &mut Context<Self>) -> Div {
        let read = (width - 40.).clamp(120., 860.);
        let (title, takes) = match (stuff.is_empty(), module) {
            (true, _) => (t("把论文的 PDF、图片、数据表拖到这里"), t("PDF · PNG / JPEG / TIFF · Excel / CSV，可以一起给")),
            (false, Module::Pictures) => (t("还没有图片：把论文的 PDF 或图片拖到这里"), "PDF · PNG / JPEG / TIFF"),
            (false, Module::Tables) => (t("还没有数据表：把数据表拖到这里"), "Excel / CSV"),
        };
        let says = |name: &'static str, says: &'static str| div().flex_1().min_w(px(240.)).flex().items_start().gap(px(10.)).text_size(text_px(12.5)).line_height(text_px(20.))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t(name)))
            .child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(t(says)));
        div().flex().flex_col().flex_1().min_h_0().child(div().id("audit-start").flex_1().min_h_0().overflow_y_scroll().px(px(20.)).py(px(24.)).flex().justify_center()
            .child(div().flex_none().w(px(read)).flex().flex_col().gap(px(20.))
                .child(div().flex().flex_col().items_center().gap(px(8.)).px(px(20.)).py(px(36.)).rounded(px(12.)).border_1().border_dashed().border_color(Theme::line_strong())
                    .child(div().text_center().text_size(text_px(15.)).line_height(text_px(23.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(title))
                    .child(div().text_center().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(takes))
                    .child(div().pt(px(6.)).child(ui::secondary_button("audit-start-files", t("选择文件…")).on_click(self.on(Cmd::Audit(Do::Files), cx)))))
                .child(div().flex().flex_wrap().gap_x(px(28.)).gap_y(px(10.))
                    .child(says("图片", "从 PDF 和图片里找出每张图和图里的照片，你确认哪些参与，再查重复使用和修改痕迹。"))
                    .child(says("数据", "找出文件里的每张表，你勾选要查哪些，再按规则筛查数字。PDF 用来对照论文怎么交代数据。")))
                .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t(wisp_core::audit::DISCLAIMER)))))
    }

    /// The rows of the tables' list: each file, with its tables under it while it is not folded.
    fn audit_table_rows_list(&self, cx: &App) -> Vec<Row> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let Some(ck) = lib.auditing.as_ref() else { return vec![] };
        rows_of(&ck.run, &lib.audit_desk.finding(cx), &lib.audit_desk.folded_files)
    }

    /// The tables found, to choose from: the files and their tables at the left, the first rows of the one pointed
    /// at beside them; and at the foot whether a model reads the leads, and the button that screens what is ticked.
    fn audit_choosing(&self, width: f32, cx: &mut Context<Self>) -> (Div, Option<Foot>) {
        let Some(lib) = self.lib.as_ref() else { return (div(), None) };
        let Some(ck) = lib.auditing.as_ref() else { return (div(), None) };
        let (run, desk) = (&ck.run, &lib.audit_desk);
        let finding = desk.finding(cx);
        let shown = shown_tables(run, &finding);
        let look = if shown.contains(&desk.look) { Some(desk.look) } else { shown.first().copied() };
        let picked = run.picked(None).0;
        let rows: Vec<AnyElement> = rows_of(run, &finding, &desk.folded_files).into_iter().enumerate().map(|(n, row)| match row {
            Row::File(file) => {
                // Of the file, or of what the search shows of it.
                let own: Vec<usize> = shown.iter().copied().filter(|at| run.found[*at].file == file).collect();
                let on = own.iter().filter(|at| run.found[**at].picked).count();
                let folded = desk.folded_files.contains(&file);
                let error = run.materials.get(file).map_or("", |material| material.error.as_str());
                let holds_look = folded && look.is_some_and(|at| run.found[at].file == file);
                div().flex().flex_none().flex_col().pt(px(if n == 0 { 0. } else { 8. }))
                    .child(div().id(("audit-found-file", file)).flex().items_center().gap(px(6.)).mx(px(4.)).px(px(6.)).h(text_px(28.)).rounded(px(6.)).when(holds_look, |d| d.bg(Theme::accent_soft()))
                        .when(!own.is_empty(), |d| d
                            .child(div().id(("audit-file-tick", file)).flex_none().cursor_pointer().tooltip(ui::tip(if on == own.len() { t("这个文件的表都不查") } else { t("这个文件的表都查") })).child(tick(if on == 0 { Some(false) } else if on == own.len() { Some(true) } else { None })).on_click(self.on_alone(Cmd::Audit(Do::PickFile(file, on < own.len())), cx)))
                            .child(ui::icon(if folded { "chevron-right" } else { "chevron-down" }, 12., Theme::text_tertiary())).cursor_pointer().hover(|s| s.bg(Theme::hover())).on_click(self.on(Cmd::Audit(Do::FoldFile(file)), cx)))
                        .child(div().id(("audit-file-name", file)).flex_1().min_w_0().truncate().text_size(text_px(12.5)).font_weight(FontWeight::MEDIUM).text_color(if error.is_empty() { Theme::text() } else { Theme::text_secondary() }).tooltip(ui::tip(run.file_name(file).to_string())).child(SharedString::from(ui::one_line(run.file_name(file)))))
                        .when(!own.is_empty(), |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(format!("{on} / {}", own.len())))))
                    .when(!error.is_empty(), |d| d.child(div().px(px(10.)).pb(px(4.)).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(crate::i18n::reasons(error))))
                    .into_any_element()
            }
            Row::Table(at) => {
                let table = &run.found[at];
                // Why it was not ticked at first, for as long as it is not.
                let why = if table.picked { "" } else { why_words(&table.why) };
                div().id(("audit-found", at)).flex().flex_none().items_start().gap(px(8.)).mx(px(4.)).pl(px(6.)).pr(px(6.)).py(px(4.)).rounded(px(6.)).cursor_pointer().when(look == Some(at), |d| d.bg(Theme::accent_soft())).hover(|s| s.bg(Theme::hover()))
                    .child(div().id(("audit-found-tick", at)).flex_none().pt(px(2.)).child(tick(Some(table.picked))).on_click(self.on(Cmd::Audit(Do::Pick(at, !table.picked)), cx)))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().flex().items_center().gap(px(6.))
                            .child(div().min_w_0().truncate().text_size(text_px(13.)).line_height(text_px(19.)).text_color(if table.picked { Theme::text() } else { Theme::text_secondary() }).child(SharedString::from(ui::one_line(&table.name))))
                            .when(!why.is_empty(), |d| d.child(div().flex_none().px(px(5.)).rounded(px(4.)).bg(Theme::note()).text_size(text_px(10.5)).line_height(text_px(16.)).text_color(Theme::warning()).child(why))))
                        .child(div().truncate().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_tertiary()).child(format!("{} · {} × {}", table.range, table.rows, table.width))))
                    .on_click(self.on(Cmd::Audit(Do::Look(at)), cx))
                    .into_any_element()
            }
        }).collect();
        let none = shown.is_empty();
        let wide = width >= STACK_UNDER;
        let find = desk.find.as_ref().filter(|_| run.found.len() > 6).map(|find| div().flex().flex_none().mx(px(10.)).mt(px(10.)).items_center().gap(px(6.)).h(text_px(28.)).px(px(8.)).rounded(px(7.)).border_1().border_color(Theme::line()).child(ui::icon("search", 12., Theme::text_tertiary())).child(div().flex_1().min_w_0().child(find.clone())));
        let list = div().flex().flex_col().children(find)
            .child(div().id("audit-found-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&desk.list).py(px(8.)).children(rows)
                .when(none, |d| d.child(div().px(px(12.)).py(px(8.)).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(if run.found.is_empty() { t("这些文件里没有读到带数字的表格。") } else { t("没有名字对得上的表。") }))));
        let list = if wide { list.flex_none().w(px(LIST_W)).h_full().border_r_1().border_color(Theme::line()) } else { list.flex_none().w_full().h(px(220.)).border_b_1().border_color(Theme::line()) };
        // The table pointed at: its first rows as the file has them, in the grid a lead's cells are shown in.
        let room = if wide { width - LIST_W } else { width } - 40.;
        let preview = match look.and_then(|at| run.found.get(at).map(|table| (at, table))) {
            None => div().flex_1().min_w_0(),
            Some((at, table)) => {
                let opening = table.opening();
                let of = |shown: usize, all: usize, zh: &str, en: &str| if crate::i18n::is_english() { format!("first {shown} of {all} {en}") } else { format!("前 {shown} {zh}，共 {all} {zh}") };
                let more = [(table.rows > opening.rows.len()).then(|| of(opening.rows.len(), table.rows, "行", "rows")), (table.width > opening.columns.len()).then(|| of(opening.columns.len(), table.width, "列", "columns"))].into_iter().flatten().collect::<Vec<_>>();
                div().flex().flex_col().flex_1().min_w_0().min_h_0().child(div().id("audit-found-look").flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(20.)).py(px(12.)).flex().flex_col().gap(px(8.))
                    .child(div().id("audit-look-pick").flex().items_center().gap(px(8.)).cursor_pointer()
                        .child(tick(Some(table.picked)))
                        .child(self.selectable("audit-look-name", table.name.clone(), cx).flex_1().min_w_0().text_size(text_px(14.)).line_height(text_px(21.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
                        .on_click(self.on(Cmd::Audit(Do::Pick(at, !table.picked)), cx)))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(format!("{} · {}", run.file_name(table.file), tf!("{} · {} 行 × {} 列，其中 {} 列是数字", "{} · {} rows × {} columns, {} of them numbers", table.range, table.rows, table.width, table.numeric))))
                    .child(div().flex().flex_none().child(excerpt_grid("audit-look-grid".into(), &opening).max_w(px(room.max(120.)))))
                    .when(!more.is_empty(), |d| d.child(div().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(more.join(if crate::i18n::is_english() { "; " } else { "；" })))))
            }
        };
        let panes = if wide { div().flex().flex_1().min_h_0().child(list).child(preview) } else { div().flex().flex_col().flex_1().min_h_0().child(list).child(preview) };
        // Whether a model reads the leads, with a mark when there is none to ask.
        let missing = desk.review.then(|| self.settings.profile_for_or_default(Task::Chat).missing()).flatten();
        let by = div().id("audit-review").flex().flex_none().items_center().gap(px(6.)).tooltip(ui::tip(t("规则 + 模型：规则筛出线索后，模型对照论文对数据的交代逐条复核。只用规则：不向模型服务发任何内容")))
            .child(crate::draft::switch("audit-by", vec![(t("规则 + 模型"), Cmd::Audit(Do::Review(true))), (t("只用规则"), Cmd::Audit(Do::Review(false)))], usize::from(!desk.review), self, cx));
        let warn = missing.map(|missing| div().id("audit-review-missing").flex().flex_none().tooltip(ui::tip(tf!("还没有可用的模型服务（{}）：在设置 › AI 里配置，或者改成「只用规则」", "No model service is ready ({}): set one up in Settings › AI, or choose “Rules only”", t(missing)))).child(ui::icon("triangle-alert", 13., Theme::warning())));
        let changed = ck.before.as_ref().is_some_and(|before| run.found.iter().map(|table| table.picked).ne(before.iter().copied()));
        let words = if changed { t("重新筛查之后，现在的线索会清掉") } else if !self.settings.table_keys_known && !run.found.is_empty() { t("↑↓ 换一张 · 空格 勾选") } else { "" };
        let state = div().flex().flex_1().min_w_0().items_center().gap(px(10.)).child(by).children(warn).child(div().flex_1().min_w_0().truncate().text_color(Theme::text_tertiary()).child(words)).when(changed, |d| d.child(ui::ghost_button("audit-leads-kept", None, Some(t("不改了，回到线索").into())).text_size(text_px(12.)).on_click(self.on(Cmd::Audit(Do::Leads), cx))));
        let act = if ck.before.is_some() && !changed {
            ui::primary_button("audit-leads", t("回到线索")).on_click(self.on(Cmd::Audit(Do::Leads), cx)).into_any_element()
        } else if run.found.is_empty() {
            ui::primary_button("audit-more", t("添加文件")).on_click(self.on(Cmd::Audit(Do::Files), cx)).into_any_element()
        } else if picked == 0 {
            Foot::none("勾上要筛查的表")
        } else {
            ui::primary_button("audit-confirm", tn!("筛查选中的 {n} 张表", "Screen the {n} chosen", picked, "table")).on_click(self.on(Cmd::Audit(Do::Confirm), cx)).into_any_element()
        };
        (panes, Some(Foot { state: state.into_any_element(), act }))
    }
}

/// A row of the tables' list: a file, by its place, or a table found, by its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    File(usize),
    Table(usize),
}

/// The rows of the tables' list: every file, those nothing came of too, with the tables a search shows under it
/// while it is not folded. Under a search, only the files it finds something in.
fn rows_of(run: &Auditing, finding: &str, folded: &HashSet<usize>) -> Vec<Row> {
    let shown = shown_tables(run, finding);
    let mut rows = vec![];
    for file in 0..run.materials.len() {
        let own = shown.iter().copied().filter(|at| run.found[*at].file == file);
        if !finding.is_empty() && own.clone().next().is_none() { continue }
        rows.push(Row::File(file));
        if !folded.contains(&file) { rows.extend(own.map(Row::Table)) }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{rows_of, shown_tables, walked, Row};
    use crate::context::Nav;
    use std::collections::HashSet;
    use wisp_core::audit::{Auditing, Candidate, Material};

    fn run() -> Auditing {
        let table = |file: usize, name: &str, sheet: &str| Candidate { file, name: name.into(), worksheet: sheet.into(), ..Default::default() };
        Auditing { materials: ["Table S1.xlsx", "scan.xls", "growth.csv"].map(|name| Material { name: name.into(), ..Default::default() }).to_vec(), found: vec![table(0, "Readme", "Readme"), table(0, "Sheet 2 · Fig. 3", "Sheet 2"), table(2, "growth", "growth")], ..Default::default() }
    }

    #[test]
    fn a_search_shows_the_tables_every_word_of_it_names() {
        let run = run();
        assert_eq!(shown_tables(&run, ""), vec![0, 1, 2]);
        assert_eq!(shown_tables(&run, "s1"), vec![0, 1]);
        assert_eq!(shown_tables(&run, "s1 fig"), vec![1]);
        assert_eq!(shown_tables(&run, "growth"), vec![2]);
        assert_eq!(shown_tables(&run, "nothing"), Vec::<usize>::new());
    }

    #[test]
    fn the_list_has_every_file_with_its_tables_while_it_is_not_folded() {
        let run = run();
        assert_eq!(rows_of(&run, "", &HashSet::new()), vec![Row::File(0), Row::Table(0), Row::Table(1), Row::File(1), Row::File(2), Row::Table(2)]);
        assert_eq!(rows_of(&run, "", &HashSet::from([0])), vec![Row::File(0), Row::File(1), Row::File(2), Row::Table(2)]);
        assert_eq!(rows_of(&run, "growth", &HashSet::new()), vec![Row::File(2), Row::Table(2)]);
    }

    #[test]
    fn the_arrows_go_from_table_to_table_whatever_file_they_are_of() {
        let all = [0, 1, 2, 3, 4];
        assert_eq!((walked(&all, 1, Nav::Down), walked(&all, 1, Nav::Up), walked(&all, 4, Nav::Down), walked(&all, 0, Nav::Up)), (Some(2), Some(0), None, None));
        assert_eq!((walked(&all, 1, Nav::Last), walked(&all, 1, Nav::First), walked(&all, 1, Nav::PageDown), walked(&all, 4, Nav::PageUp)), (Some(4), Some(0), Some(4), Some(0)));
        // The file of the one pointed at was folded: on from where it stands.
        assert_eq!((walked(&[0, 4], 2, Nav::Down), walked(&[0, 4], 2, Nav::Up), walked(&[], 2, Nav::Down), walked(&all, 2, Nav::Open)), (Some(4), Some(0), None, None));
    }
}
