//! 稿件往返包 in 写作: the manuscript on show written out for a co-author, and a package of theirs taken back
//! (`wisp_core::roundtrip`). Both run off the main thread on a connection of their own; what came back is in the
//! manuscript as proposals in 批注, each signed by whose it is.

use crate::app::{Side, Workspace};
use crate::i18n::t;
use gpui::*;
use std::path::PathBuf;
use wisp_core::roundtrip::{self, EXTENSION};
use wisp_core::store::Store;

impl Workspace {
    /// 导出稿件往返包…: where to write it, then written there.
    pub(crate) fn package_out(&mut self, pdfs: bool, cx: &mut Context<Self>) {
        let Some(manuscript) = self.lib.as_ref().and_then(|lib| lib.writing.current()) else { return };
        let name = format!("{}.{EXTENSION}", crate::manuscripts::file_name(crate::i18n::manuscript_title(manuscript)));
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = picked.await {
                if path.extension().is_none() { path.set_extension(EXTENSION); }
                // The dialog asked before writing over a file there: that is the person's yes.
                if path.exists() { let _ = std::fs::remove_file(&path); }
                this.update(cx, |this, cx| this.package_out_to(path, pdfs, cx)).ok();
            }
        })
        .detach();
    }

    /// The manuscript on show written as a package at `path`.
    pub(crate) fn package_out_to(&mut self, path: PathBuf, pdfs: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (dir, manuscript) = (lib.info.dir.clone(), lib.writing.manuscript.clone());
        let writing = path.clone();
        let work = cx.background_executor().spawn(async move { Store::open(&dir).and_then(|store| store.export_manuscript_package(&manuscript, &writing, pdfs)).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| match done {
                Ok(manifest) => this.say(tf!("已导出稿件往返包到 {}：所引文献 {} 篇，改动记录 {} 条。对方收回后接着写，再导出发回来。", "Package written to {}: {} cited papers, {} change records. They take it in, write on, and send it back.", path.display(), manifest.papers, manifest.changes), cx),
                Err(error) => this.fail(tf!("稿件往返包没有导出：{error}", "Package not written: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// 收回稿件往返包…: which file, then taken in.
    pub(crate) fn package_in(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(t("收回").into()), extensions: Some(vec![EXTENSION.into()]) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await && let Some(path) = paths.into_iter().next() {
                this.update(cx, |this, cx| this.package_in_from(path, cx)).ok();
            }
        })
        .detach();
    }

    /// A package taken into the open library: a manuscript new here is opened; one held shows the first section
    /// with the proposals that came.
    pub(crate) fn package_in_from(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (dir, library) = (lib.info.dir.clone(), lib.info.id.clone());
        let work = cx.background_executor().spawn(async move { Store::open(&dir).and_then(|mut store| store.take_manuscript_package(&path)).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                match done {
                    Ok(taken) => this.package_taken(taken, cx),
                    Err(error) => this.fail(tf!("稿件往返包没有收回：{error}", "Package not taken in: {error}"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn package_taken(&mut self, taken: roundtrip::TakenBack, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let Err(error) = lib.reload() { return self.fail(format!("{error:#}"), cx) }
        lib.writing.manuscript = taken.manuscript.clone();
        self.write_reload(None, cx);
        self.write_show(taken.manuscript.clone(), String::new(), cx);
        self.comments_arrived(cx);
        let from = if taken.from.is_empty() { t("对方").to_string() } else { taken.from.clone() };
        let said = if taken.opened {
            tf!("已收回 {from} 发来的「{}」：所引文献新增 {}、合并 {}。接着写，写完从「导出」里的「稿件往返包」发回去。", "Took in “{}” from {from}: {} cited papers added, {} joined. Write on, then send it back with Export › Manuscript package.", taken.title, taken.papers_added, taken.papers_joined)
        } else if taken.proposals == 0 && taken.applied == 0 {
            tf!("{from} 发来的稿件没有新的改动。", "Nothing new from {from}.")
        } else if taken.both > 0 {
            tf!("已收回 {from} 的改动：{} 处修改建议在右边的批注里，其中 {} 处两边都改过，你的文字还在原处，采纳哪一份由你定。", "Took in {from}'s changes: {} proposals are in Comments, {} of them on paragraphs you both changed; your words are still in place, you choose.", taken.proposals, taken.both)
        } else {
            tf!("已收回 {from} 的改动：{} 处修改建议在右边的批注里，逐条采纳或忽略；另有 {} 处直接并入（新加的节、无人改过的名称）。", "Took in {from}'s changes: {} proposals are in Comments to take or leave; {} more went straight in (new sections, names nobody here changed).", taken.proposals, taken.applied)
        };
        if let Some(lib) = self.lib.as_mut() && taken.proposals > 0 {
            lib.writing.side = Side::Comments;
            lib.writing.side_open = true;
            lib.writing.signing.stale = true;
        }
        self.say(said, cx);
    }
}

/// What another's proposal is, as its card says it (`Comment::proposal`); `body` is their new name for a rename.
pub(crate) fn proposal_said(kind: &str, body: &str) -> String {
    match kind {
        roundtrip::EDIT => t("改了这一段").to_string(),
        roundtrip::BOTH => t("你们都改了这一段：你的还在稿件里，采纳就换成对方的").to_string(),
        roundtrip::ADD => t("加了文字").to_string(),
        roundtrip::REMOVE => t("删了这一段").to_string(),
        roundtrip::REMOVE_CHANGED => t("删了这一段，但你后来改过它：它还留着，要删请自己删").to_string(),
        roundtrip::CHANGED_REMOVED => t("改了你删掉的这一段：采纳就按对方改过的放回来").to_string(),
        roundtrip::SECTION_ADDED => t("加了这一节").to_string(),
        roundtrip::SECTION_REMOVED => t("删了这一节：它还留着，要删请在大纲里删").to_string(),
        roundtrip::RENAMED => tf!("把这一节改名为「{body}」，你也改过名，留着你的", "Renamed this section “{body}”; you renamed it too, so yours stays"),
        roundtrip::TITLE => tf!("把稿件题目改为「{body}」，你也改过题目，留着你的", "Retitled the manuscript “{body}”; you changed the title too, so yours stays"),
        roundtrip::OUTLINE => t("调整了大纲，你也调整过，留着你的").to_string(),
        _ => String::new(),
    }
}
