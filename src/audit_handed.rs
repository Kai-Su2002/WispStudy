//! The column's check as one file for another person, and one of theirs taken in (`wisp_core::audit::handed`). What is
//! written is a `.wispstudy` file with nothing but the check in it, so it opens wherever such a file is taken in: dropped
//! on the column or picked there it is gone to at once (`audit_hand_in`), anywhere else the line that says it is there has
//! the button that opens it (`Workspace::import_library`). It comes as a conversation of its own, with the column beside it
//! at the step it was left at; what the column held before stays in its own.

use crate::app::{Cmd, Pick, Workspace};
use crate::audit::Do;
use crate::i18n::t;
use crate::menus::{MenuItem, MenuKind};
use crate::theme::Theme;
use crate::ui;
use gpui::*;
use std::path::PathBuf;
use wisp_core::{archive, audit::handed, libraries, store::Store};

impl Workspace {
    /// The record of the tables and that of the figures there is something to hand on of.
    fn audit_whole(&self) -> (Option<String>, Option<String>) {
        let Some(lib) = self.lib.as_ref() else { return (None, None) };
        let tables = lib.auditing.as_ref().filter(|ck| !ck.run.id.is_empty() && !ck.run.materials.is_empty()).map(|ck| ck.run.id.clone());
        (tables, lib.picturing.as_ref().filter(|lk| !lk.run.figures.is_empty()).map(|lk| lk.run.id.clone()))
    }

    /// The button at the column's head for what can be written of it: the check as a whole, or, where panels are framed, a
    /// menu of that and the frames.
    pub(crate) fn audit_export_button(&self, frames: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.audit_whole() == (None, None) { return None }
        Some(if frames {
            ui::icon_action("audit-export", "export", Theme::text_secondary(), t("导出")).on_click(self.on_menu(MenuKind::AuditExport, cx))
        } else {
            ui::icon_action("audit-export", "export", Theme::text_secondary(), t("导出整份检查（.wispstudy）：连同文件和每一步，别人导入就能看")).on_click(self.on(Cmd::Audit(Do::HandOut), cx))
        })
    }

    pub(crate) fn audit_export_menu(&self) -> Vec<MenuItem> {
        let item = |label: &str, cmd: Do| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd: Cmd::Audit(cmd) };
        vec![item(t("整份检查，给别人看（.wispstudy）…"), Do::HandOut), item(t("子图标注，用来训练（.zip）…"), Do::Picture(crate::audit_pictures::Act::Export))]
    }

    /// The whole check written where the person chooses, or to `to` without asking (a scripted run's). It is read from the
    /// library as it is kept there, which is as it was last changed.
    pub(crate) fn audit_hand_out(&mut self, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let (tables, figures) = self.audit_whole();
        let Some(lib) = self.lib.as_ref().filter(|_| tables.is_some() || figures.is_some()) else { return };
        let dir = lib.info.dir.clone();
        // Named by the paper: in a library the check is one thing among many.
        let name = lib.picturing.as_ref().map(|lk| lk.run.title.clone()).filter(|title| !title.is_empty()).or_else(|| lib.auditing.as_ref().map(|ck| ck.run.title.clone())).filter(|title| !title.is_empty()).unwrap_or_else(|| lib.info.name.clone());
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::LibraryFile, &directory, &archive::file_name(&name), cx));
        cx.spawn(async move |this, cx| {
            let path = match (picked, to) {
                (Some(picked), _) => match picked.await {
                    Ok(Ok(Some(path))) => path,
                    Ok(Ok(None)) | Err(_) => return,
                    Ok(Err(err)) => return drop(this.update(cx, |this, cx| this.fail(format!("{err:#}"), cx))),
                },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            let path = if archive::is_archive_name(&path) { path } else {
                let mut named = path.into_os_string();
                named.push(format!(".{}", archive::EXTENSION));
                PathBuf::from(named)
            };
            this.update(cx, |this, cx| this.say(tf!("正在导出「{name}」…", "Exporting “{name}”…"), cx)).ok();
            let (target, called) = (path.clone(), name.clone());
            let written = cx.background_executor().spawn(async move {
                let store = Store::open(&dir)?;
                let tables = match tables { Some(id) => store.auditings()?.into_iter().find(|run| run.id == id), None => None };
                let figures = match figures { Some(id) => store.picturings()?.into_iter().find(|run| run.id == id), None => None };
                handed::export(&store, tables.as_ref(), figures.as_ref(), &called, &target)
            }).await;
            this.update(cx, |this, cx| match written {
                Ok(handed) => {
                    let mut words = tf!("已导出到 {}。论文和数据文件也在里面", "Exported to {}, with the paper and data files in it", path.display());
                    if !handed.missing.is_empty() {
                        let named = handed.missing.join(if crate::i18n::is_english() { ", " } else { "、" });
                        words.push_str(&tf!("；没有带上（原文件不在了，或者改过）：{named}", "; left out, gone or changed since: {named}"));
                    }
                    this.say_with(words, ui::reveal_label(), Cmd::RevealPath(path), cx)
                }
                Err(err) => this.fail(tf!("没有导出：{}", "Not exported: {}", format!("{err:#}")), cx),
            }).ok();
        }).detach();
    }

    /// A `.wispstudy` file dropped on the column or picked there: a check is opened; a library is one more on the shelf.
    pub(crate) fn audit_hand_in(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let file = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        let on_show = self.lib.as_ref().map(|lib| lib.info.id.clone());
        self.say(tf!("正在导入 {file}…", "Importing {file}…"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let came = cx.background_executor().spawn(async move { archive::import(&root, &path) }).await;
            this.update_in(cx, |this, window, cx| {
                this.libraries = libraries::list(&this.root);
                // Gone elsewhere meanwhile, the person is not taken away from there.
                let stayed = this.lib.as_ref().map(|lib| lib.info.id.clone()) == on_show;
                match came {
                    Ok(info) if info.draft && stayed => {
                        this.open_library(&info.id, window, cx);
                        this.say(tf!("已导入「{}」", "Imported “{}”", info.name), cx)
                    }
                    came => this.library_came(&file, came, cx),
                }
            }).ok();
        }).detach();
    }
}
