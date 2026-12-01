//! Giving papers out as a file for another program: the list on show as BibTeX, EndNote XML or CSV
//! (`export`), and the save step 写作's cited papers share (`save_export`): where the file goes, its name, and the
//! toast that says how EndNote takes its file in.

use crate::app::{Cmd, ExportKind, Pick, Workspace};
use crate::i18n::t;
use gpui::*;
use std::path::{Path, PathBuf};
use wisp_core::export;
use wisp_core::model::Paper;

impl Workspace {
    /// The list on show as a file of `kind`; `to` writes it there without asking where (a scripted run's export).
    pub(crate) fn export(&mut self, kind: ExportKind, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = &self.lib else { return };
        let papers: Vec<&Paper> = lib.shown.iter().map(|&i| &lib.papers[i]).collect();
        if papers.is_empty() { return self.fail(t("当前列表是空的，没有可导出的文献。"), cx) }
        let text = match kind {
            ExportKind::Bibtex => export::bibtex(&papers),
            ExportKind::EndNote => export::endnote_xml(&papers),
            ExportKind::Csv => export::papers_csv(&papers, &lib.fields),
        };
        let count = papers.len();
        let stem = lib.info.name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-");
        self.save_export(&stem, kind, text, move |path| tf!("已导出 {count} 篇到 {}", "Exported {count} papers to {}", path.display()), to, cx);
    }

    /// A file of papers written where the person picks (at `to` when given), `stem` and the kind's extension offered
    /// as its name; `said` is the toast once it is written. An EndNote file is no library yet: the toast says how
    /// EndNote takes it in.
    pub(crate) fn save_export(&mut self, stem: &str, kind: ExportKind, text: String, said: impl FnOnce(&Path) -> String + 'static, to: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(path) = to { return self.write_export(path, kind, &text, said, cx) }
        let extension = kind.extension();
        // An .xml named after the library says nothing of whose file it is.
        let name = if kind == ExportKind::EndNote { format!("{stem}-EndNote.{extension}") } else { format!("{stem}.{extension}") };
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = self.pick_new_path(Pick::Export, &directory, &name, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = picked.await {
                if path.extension().is_none() { path.set_extension(extension); }
                this.update(cx, |this, cx| this.write_export(path, kind, &text, said, cx)).ok();
            }
        })
        .detach();
    }

    fn write_export(&mut self, path: PathBuf, kind: ExportKind, text: &str, said: impl FnOnce(&Path) -> String, cx: &mut Context<Self>) {
        match std::fs::write(&path, text) {
            Ok(()) if kind == ExportKind::EndNote => {
                let said = tf!("{}。在 EndNote 里用 File › Import › File 导入，Import Option 选 EndNote generated XML", "{}. In EndNote: File › Import › File, with the import option EndNote generated XML", said(&path));
                self.say_with(said, crate::ui::reveal_label(), Cmd::RevealPath(path), cx)
            }
            Ok(()) => self.say(said(&path), cx),
            Err(err) => self.fail(tf!("无法写入 {}：{err}", "Cannot write {}: {err}", path.display()), cx),
        }
    }
}
