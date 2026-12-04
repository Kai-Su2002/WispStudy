//! 对照译文 (#178): the PDF beside itself, the original at the left and at
//! the right the same pages with each paragraph replaced by its translation.
//! The paragraphs are `translation::passages` of the file's glyphs, each with
//! the box it stands in; each is translated on its own through
//! `translate_text`, a few at a time, so it is kept in the library as soon
//! as it is back, a run stopped halfway goes on from there, and what is kept
//! is shown without a model. The viewer draws them (`PdfView::set_facing`)
//! and scrolls its two halves as one.

use crate::app::{Cmd, Pick, Tab, Translated, Workspace};
use crate::i18n::t;
use crate::menus::MenuKind;
use crate::pdf::FacingPiece;
use crate::theme::{Theme, text_px};
use crate::translate::{Run, TranslationRun};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::path::PathBuf;
use wisp_core::ai;
use wisp_core::settings::Task;
use wisp_core::store::translation_key;
use wisp_core::translation::{Batch, Passage};

/// The narrowest viewer that shows a page and its translation side by side; under it the translation stands below.
pub const FACING_MIN: f32 = 640.;

/// A run gives up after this many paragraphs failed with none translated: a missing key fails each the same way.
const GIVE_UP: usize = 3;

/// How the paragraphs of the file stand.
#[derive(PartialEq)]
pub enum Standing {
    Ready,
    /// The file's glyphs are being read in the background.
    Reading,
    /// No paragraphs came of the file.
    Failed,
}

/// The paragraphs of the file on show, with what their translations are kept under.
pub struct Facing {
    /// The file they are of: a resource id.
    pub file: String,
    pub standing: Standing,
    pub passages: Vec<Passage>,
    /// Each paragraph's `translation_key`, under the instructions in force (`Workspace::rekey_facing`).
    pub keys: Vec<String>,
}

impl Workspace {
    /// Keep the paragraphs of the file read while its translation is on show: read them when the switch
    /// is turned on or another file is shown, leave them alone otherwise.
    pub(crate) fn load_facing(&mut self, cx: &mut Context<Self>) {
        self.load_pinned_facing(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let file = if lib.facing_shown() { lib.selected.as_deref().and_then(|id| lib.pdf_file(id)).cloned() } else { None };
        let Some(file) = file else {
            // Put away, or a paper without a PDF: nothing more is asked for; what was asked is still kept.
            (lib.facing_text, lib.facing_run, lib.facing_start) = (None, None, false);
            return self.sync_facing(cx);
        };
        if lib.facing_text.as_ref().is_some_and(|facing| facing.file == file.id) { return self.sync_facing(cx) }
        // A run for the file left stops asking; one for a paper kept beside goes on.
        if lib.facing_text.as_ref().is_some_and(|facing| facing.file == lib.facing_for) { lib.facing_run = None }
        lib.facing_text = Some(Facing { file: file.id.clone(), standing: Standing::Reading, passages: vec![], keys: vec![] });
        let (library, path, id) = (lib.info.id.clone(), lib.store.file_path(&file), file.id);
        self.sync_facing(cx);
        cx.spawn(async move |this, cx| {
            let passages = cx.background_executor().spawn(async move { std::fs::read(&path).ok().and_then(wisp_core::pdftext::file_marks).map(|pages| wisp_core::translation::passages(&pages)) }).await;
            this.update(cx, |this, cx| {
                // Another file, another library, or the switch turned off since.
                let Some(facing) = this.lib.as_mut().filter(|lib| lib.info.id == library).and_then(|lib| lib.facing_text.as_mut()).filter(|facing| facing.file == id) else { return };
                facing.passages = passages.unwrap_or_default();
                facing.standing = if facing.passages.is_empty() { Standing::Failed } else { Standing::Ready };
                let failed = facing.standing == Standing::Failed;
                this.rekey_facing();
                let start = this.lib.as_mut().is_some_and(|lib| std::mem::take(&mut lib.facing_start));
                if failed { this.fail(t("没有从这个 PDF 里读出成段的文字，无法对照翻译。扫描件要先有文字层。"), cx) } else if start { this.run_facing(cx) }
                this.sync_facing(cx);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// The translations of the papers kept beside the one on show (#194), read as its own is: while the switch
    /// is on and the pages are on show, each pane's file once.
    fn load_pinned_facing(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let wanted = lib.facing_shown();
        let mut reads = vec![];
        for pin in lib.pins.iter_mut() {
            if !wanted {
                pin.facing = None;
                continue;
            }
            let file = pin.view.read(cx).resource_id().to_string();
            if pin.facing.as_ref().is_some_and(|facing| facing.file == file) { continue }
            pin.facing = Some(Facing { file: file.clone(), standing: Standing::Reading, passages: vec![], keys: vec![] });
            if let Some(paper_file) = lib.files.iter().find(|f| f.id == file) { reads.push((file, lib.store.file_path(paper_file))) }
        }
        for (id, path) in reads {
            let library = lib.info.id.clone();
            cx.spawn(async move |this, cx| {
                let passages = cx.background_executor().spawn(async move { std::fs::read(&path).ok().and_then(wisp_core::pdftext::file_marks).map(|pages| wisp_core::translation::passages(&pages)) }).await;
                this.update(cx, |this, cx| {
                    // Another library, the pane closed, or the switch turned off since.
                    let Some(facing) = this.lib.as_mut().filter(|lib| lib.info.id == library).and_then(|lib| lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut()).find(|facing| facing.file == id && facing.standing == Standing::Reading)) else { return };
                    facing.passages = passages.unwrap_or_default();
                    facing.standing = if facing.passages.is_empty() { Standing::Failed } else { Standing::Ready };
                    this.rekey_facing();
                    this.sync_facing(cx);
                    cx.notify();
                }).ok();
            }).detach();
        }
    }

    /// What each paragraph's translation is kept under, with the instructions now in force, and those
    /// an earlier session made: they are there at once, without a model. The paper on show's and those kept beside it.
    fn rekey_facing(&mut self) {
        let prompt = ai::translation_prompt(&self.settings.translation_prompt).to_string();
        let Some(lib) = self.lib.as_mut() else { return };
        for facing in lib.facing_text.iter_mut().chain(lib.pins.iter_mut().filter_map(|pin| pin.facing.as_mut())) {
            facing.keys = facing.passages.iter().map(|passage| translation_key(&passage.text, &prompt)).collect();
            for key in &facing.keys {
                if !lib.translations.contains_key(key) && let Ok(Some(text)) = lib.store.translation(key) {
                    lib.translations.insert(key.clone(), Translated::Done(text));
                }
            }
        }
    }

    /// Hand each viewer the paragraphs as they stand: translated, being asked for, or still the page's own.
    pub(crate) fn sync_facing(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let views = lib.pdf.iter().map(|view| (view, lib.facing_text.as_ref())).chain(lib.pins.iter().map(|pin| (&pin.view, pin.facing.as_ref())));
        let mut updates = vec![];
        for (view, facing) in views {
            let pieces = facing.filter(|facing| view.read(cx).resource_id() == facing.file).map(|facing| pieces(facing, &lib.translations));
            if pieces.is_none() && !view.read(cx).facing() { continue }
            updates.push((view.clone(), pieces));
        }
        // Beside the pages or on them, as the reader has it (`Settings::facing_in_place`).
        let (in_place, on) = (self.settings.facing_in_place, lib.facing);
        for (view, pieces) in updates {
            view.update(cx, |pdf, cx| {
                pdf.set_in_place(in_place, cx);
                // Only out of sight (another tab): the columns are the same again when the pages are back.
                if pieces.is_none() && on { pdf.rest_facing(cx) } else { pdf.set_facing(pieces, cx) }
            })
        }
    }

    /// Show the translation beside the pages and begin translating, or put it away. Put away, nothing more is asked for.
    pub(crate) fn toggle_facing(&mut self, cx: &mut Context<Self>) {
        // The translation is a column more beside the pages. A file split on itself in two viewers (分屏 自由) is one
        // viewer showing it twice again, so its second half stays as the third column, as it does under 固定; another
        // file of the paper in the other half is put away (two viewers have no third column yet).
        if self.lib.as_ref().is_some_and(|lib| !lib.facing) {
            if self.lib.as_ref().is_some_and(|lib| lib.beside_itself(cx)) { self.join_itself(cx) } else { self.close_beside(cx) }
        }
        let Some(lib) = self.lib.as_mut() else { return };
        lib.facing = !lib.facing;
        if !lib.facing && let Some(pdf) = lib.pdf.clone() { pdf.update(cx, |pdf, _| pdf.forget_wanted()) }
        // The click is the request: this paper is translated as soon as its paragraphs are read.
        lib.facing_start = lib.facing;
        if lib.facing && lib.selected.is_some() && !lib.pdf_on_show() { lib.tab = Tab::Pdf }
        let ready = lib.facing && lib.facing_text.as_ref().is_some_and(|facing| facing.standing == Standing::Ready);
        self.ensure_pdf(cx);
        if ready { self.run_facing(cx) }
        // Put away under 分屏 自由: the two halves left are two viewers again, each zoomed on its own.
        if self.settings.pdf_split_free && self.lib.as_ref().is_some_and(|lib| !lib.facing) { self.part_itself(cx) }
        cx.notify();
    }

    /// Translate the paragraphs that are not translated yet, a few at a time, from the page being read
    /// onwards and then from the start. Those kept already cost nothing: this is also how a run goes on.
    pub(crate) fn run_facing(&mut self, cx: &mut Context<Self>) {
        self.rekey_facing();
        let profile = self.settings.profile_for_or_default(Task::Translate);
        let prompt = self.settings.translation_prompt.clone();
        let workers = self.settings.translate_workers;
        let Some(lib) = self.lib.as_mut() else { return };
        lib.facing_start = false;
        let Some(facing) = lib.facing_text.as_ref().filter(|facing| facing.standing == Standing::Ready) else { return };
        if lib.facing_run.as_ref().is_some_and(|run| run.batch.running()) {
            if lib.facing_for != facing.file { self.say(t("旁边那篇的译文还在翻译：先停止它。"), cx) }
            return;
        }
        lib.facing_for = facing.file.clone();
        let page = lib.pdf.as_ref().map_or(1, |pdf| pdf.read(cx).current_page());
        let start = facing.passages.iter().position(|passage| passage.page >= page).unwrap_or(0);
        let order = (start..facing.passages.len()).chain(0..start);
        let batch = Batch::texts(order.map(|index| facing.passages[index].text.as_str()), &prompt);
        if batch.total == 0 { return }
        lib.facing_run = Some(TranslationRun { batch, model: profile.labelled(), profile, prompt, workers });
        self.translation_next(Run::Facing, cx);
        self.sync_facing(cx);
        cx.notify();
    }

    /// Translate a paper kept beside the one on show, as `run_facing` does that one: one run at a time.
    pub(crate) fn run_pinned_facing(&mut self, paper: &str, cx: &mut Context<Self>) {
        self.rekey_facing();
        let profile = self.settings.profile_for_or_default(Task::Translate);
        let prompt = self.settings.translation_prompt.clone();
        let workers = self.settings.translate_workers;
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(pin) = lib.pins.iter().find(|pin| pin.paper == paper) else { return };
        let Some(facing) = pin.facing.as_ref().filter(|facing| facing.standing == Standing::Ready) else { return };
        if lib.facing_run.as_ref().is_some_and(|run| run.batch.running()) {
            if lib.facing_for != facing.file { self.say(t("另一篇的译文还在翻译：先停止它。"), cx) }
            return;
        }
        let page = pin.view.read(cx).current_page();
        let start = facing.passages.iter().position(|passage| passage.page >= page).unwrap_or(0);
        let order = (start..facing.passages.len()).chain(0..start);
        let batch = Batch::texts(order.map(|index| facing.passages[index].text.as_str()), &prompt);
        if batch.total == 0 { return }
        lib.facing_for = facing.file.clone();
        lib.facing_run = Some(TranslationRun { batch, model: profile.labelled(), profile, prompt, workers });
        self.translation_next(Run::Facing, cx);
        self.sync_facing(cx);
        cx.notify();
    }

    pub(crate) fn stop_facing(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.lib.as_mut().and_then(|lib| lib.facing_run.as_mut()) { run.batch.stop() }
        cx.notify();
    }

    /// After every answer of the run: one that fails from its first paragraphs on sends nothing more.
    pub(crate) fn facing_gave_up(&mut self) {
        if let Some(run) = self.lib.as_mut().and_then(|lib| lib.facing_run.as_mut()) && run.batch.failed >= GIVE_UP && run.batch.translated == 0 { run.batch.stop() }
    }

    /// Beside the switch on the PDF's bar while it is on: how far the translation is, and the one thing to do next.
    /// `brief` leaves the count to the tooltip of what stands there. Each with the width it takes on the bar.
    pub(crate) fn facing_controls(&self, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.facing) else { return vec![] };
        let Some(facing) = lib.facing_text.as_ref() else { return vec![] };
        self.controls_of(facing, "facing", Cmd::FacingRun, brief, window, cx)
    }

    /// The same for a paper kept beside (its index among them), on the label over its pane.
    pub(crate) fn pinned_facing_controls(&self, n: usize, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.facing) else { return vec![] };
        let Some(pin) = lib.pins.get(n) else { return vec![] };
        let Some(facing) = pin.facing.as_ref() else { return vec![] };
        self.controls_of(facing, &format!("pin-facing-{}", pin.paper), Cmd::FacingRunPane(pin.paper.clone()), brief, window, cx)
    }

    /// How a file's translation stands: its paragraphs translated of all, whether it is being translated now
    /// (and being stopped), and why its run ended early.
    fn standing_of(&self, facing: &Facing) -> (usize, usize, bool, bool, Option<String>) {
        let Some(lib) = self.lib.as_ref() else { return (0, 0, false, false, None) };
        let total = facing.keys.len();
        let done = facing.keys.iter().filter(|key| matches!(lib.translations.get(*key), Some(Translated::Done(_)))).count();
        // The run is this file's only while it translates this file.
        let run = lib.facing_run.as_ref().filter(|_| lib.facing_for == facing.file);
        let running = run.is_some_and(|run| run.batch.running());
        let stopping = running && run.is_some_and(|run| run.batch.stopped);
        let error = run.filter(|run| !running && !run.batch.error.is_empty()).map(|run| run.batch.error.clone());
        (done, total, running, stopping, error)
    }

    /// The file on show whose translation has something to save and is not being made right now.
    pub(crate) fn facing_kept(&self) -> Option<String> {
        let facing = self.lib.as_ref().filter(|lib| lib.facing)?.facing_text.as_ref()?;
        let (done, _, running, ..) = self.standing_of(facing);
        (done > 0 && !running).then(|| facing.file.clone())
    }

    /// The translation of a file on show (the paper's, or one kept beside it) written where the person picks, as Word or
    /// Markdown, or at `to` (a scripted run). What is not translated yet stands in its own words, and is said to.
    pub(crate) fn save_facing(&mut self, file: &str, word: bool, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(facing) = lib.facing_text.iter().chain(lib.pins.iter().filter_map(|pin| pin.facing.as_ref())).find(|facing| facing.file == file) else { return };
        let Some(paper) = lib.files.iter().find(|f| f.id == file).and_then(|f| lib.paper(&f.paper_id)) else { return };
        let (written, left) = wisp_core::translation::written(&facing.passages, |at| match lib.translations.get(facing.keys.get(at)?) { Some(Translated::Done(text)) => Some(text.as_str()), _ => None });
        if left == facing.passages.len() { return self.say(t("这篇还没有译好的段落，没有可保存的译文。"), cx) }
        let source = [paper.authors.clone(), paper.journal.clone(), paper.year.map(|year| year.to_string()).unwrap_or_default(), if paper.doi.is_empty() { String::new() } else { format!("https://doi.org/{}", paper.doi) }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        let bytes = if word { wisp_core::translation::docx(&paper.title, &source, &written) } else { wisp_core::translation::markdown(&paper.title, &source, &written).into_bytes() };
        let extension = if word { "docx" } else { "md" };
        let stem = wisp_core::archive::file_stem(&paper.title.chars().take(80).collect::<String>(), "paper");
        let name = tf!("{stem}（译文）.{extension}", "{stem} (translation).{extension}");
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::Translation, &directory, &name, cx));
        cx.spawn(async move |this, cx| {
            let mut path = match (picked, to) {
                (Some(picked), _) => match picked.await { Ok(Ok(Some(path))) => path, _ => return },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
                let mut named = path.into_os_string();
                named.push(format!(".{extension}"));
                path = PathBuf::from(named);
            }
            let kept = std::fs::write(&path, bytes);
            this.update(cx, |this, cx| match kept {
                Ok(()) if left > 0 => this.say_with(tf!("已保存到 {}（{left} 段还没有译，保留了原文）", "Saved to {} ({left} untranslated paragraphs kept as they are)", path.display()), ui::reveal_label(), Cmd::RevealPath(path), cx),
                Ok(()) => this.say_with(tf!("已保存到 {}", "Saved to {}", path.display()), ui::reveal_label(), Cmd::RevealPath(path), cx),
                Err(error) => this.fail(tf!("无法写入 {}：{}", "Cannot write {}: {}", path.display(), error), cx),
            })
            .ok();
        })
        .detach();
    }

    /// The one thing to do next with the translation of the paper on show, as a row of the bar's ⋯ menu where the bar has no room for it.
    pub(crate) fn facing_next(&self) -> Option<(String, Cmd)> {
        let lib = self.lib.as_ref().filter(|lib| lib.facing)?;
        let facing = lib.facing_text.as_ref().filter(|facing| facing.standing != Standing::Reading)?;
        let (done, total, running, stopping, error) = self.standing_of(facing);
        if total == 0 || stopping { return None }
        if running { return Some((tf!("停止翻译（{done} / {total} 段）", "Stop translating ({done} / {total} paragraphs)"), Cmd::FacingStop)) }
        if done >= total { return None }
        let label = if error.is_some() { t("重试") } else if done == 0 { t("翻译全文") } else { t("继续翻译") };
        Some((tf!("{label}（{done} / {total} 段）", "{label} ({done} / {total} paragraphs)"), Cmd::FacingRun))
    }

    /// How far a file's translation is, and the one thing to do next: `run` goes on with it. `id` makes the ids of
    /// its elements. Each is a child of the bar, with its width.
    fn controls_of(&self, facing: &Facing, id: &str, run_it: Cmd, brief: bool, window: &Window, cx: &mut Context<Self>) -> Vec<(AnyElement, f32)> {
        let name = |part: &str| SharedString::from(format!("{id}-{part}"));
        let wide = |text: &str| ui::text_width(text, text_px(12.), window);
        let small = |part: &str, label: &str| ui::ghost_button(name(part), None, Some(label.to_string().into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.));
        let mut out: Vec<(AnyElement, f32)> = vec![];
        if facing.standing == Standing::Reading {
            out.push((div().id(name("reading-mark")).flex_none().child(ui::spinner(name("reading"), 13., Theme::text_tertiary())).when(brief, |d| d.tooltip(ui::tip(t("正在读取段落…")))).into_any_element(), 13.));
            if !brief {
                out.push((div().flex_none().child(t("正在读取段落…")).into_any_element(), wide(t("正在读取段落…"))));
            }
            return out;
        }
        let (done, total, running, stopping, error) = self.standing_of(facing);
        if total == 0 { return vec![] }
        let run = self.lib.as_ref().and_then(|lib| lib.facing_run.as_ref().filter(|_| lib.facing_for == facing.file));
        let with = tf!("{} · 同时 {} 段", "{} · {} paragraphs at a time", run.filter(|_| running).map_or_else(|| self.settings.profile_for_or_default(Task::Translate).labelled(), |run| run.model.clone()), self.settings.translate_workers);
        let count = tf!("{done} / {total} 段", "{done} / {total} paragraphs");
        if running {
            // Brief and being stopped, the mark is all there is: it says so itself.
            out.push((div().id(name("running-mark")).flex_none().child(ui::spinner(name("running"), 13., Theme::accent())).when(brief && stopping, |d| d.tooltip(ui::tip(format!("{count} · {}", t("正在停止…"))))).into_any_element(), 13.));
        }
        if !brief {
            out.push((div().id(name("count")).flex_none().child(count.clone()).tooltip(ui::tip(with)).into_any_element(), wide(&count)));
        }
        // Brief, the count is said by what stands in its place.
        let said = |what: Option<String>| if brief { Some(what.map_or(count.clone(), |what| format!("{count} · {what}"))) } else { what };
        if stopping {
            if !brief {
                out.push((div().flex_none().child(t("正在停止…")).into_any_element(), wide(t("正在停止…"))));
            }
        } else if running {
            out.push((small("stop", t("停止")).when_some(said(None), |d, tip| d.tooltip(ui::tip(tip))).on_click(self.on(Cmd::FacingStop, cx)).into_any_element(), wide(t("停止")) + 12.));
        } else if done < total {
            // What went wrong is said where the way on is: on the button that tries again.
            let label = if error.is_some() { t("重试") } else if done == 0 { t("翻译全文") } else { t("继续翻译") };
            out.push((small("run", label).text_color(if error.is_some() { Theme::danger() } else { Theme::accent() }).when_some(said(error), |d, tip| d.tooltip(ui::tip(tip))).on_click(self.on(run_it, cx)).into_any_element(), wide(label) + 12.));
        }
        // What there is of it can be kept as a file, once it is not being made.
        if done > 0 && !running {
            let save = ui::ghost_button(name("save"), Some("export"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("保存译文：存成 Word 或 Markdown 文件")));
            out.push((save.on_click(self.on_menu(MenuKind::FacingSave(facing.file.clone()), cx)).into_any_element(), 24.));
        }
        out
    }
}

/// What stands in place of what on each page (0-based) of a file's translation: each paragraph translated, being asked for, or still the page's own.
fn pieces(facing: &Facing, translations: &HashMap<String, Translated>) -> HashMap<usize, Vec<FacingPiece>> {
    let mut pages = HashMap::<usize, Vec<FacingPiece>>::new();
    for (passage, key) in facing.passages.iter().zip(&facing.keys) {
        let state = translations.get(key);
        let text = match state { Some(Translated::Done(text)) => Some(SharedString::from(text.clone())), _ => None };
        pages.entry(passage.page - 1).or_default().push(FacingPiece { rect: passage.rect, size: passage.size, text, busy: matches!(state, Some(Translated::Busy)) });
    }
    pages
}
