//! 共享文件夹 in the window: a library kept in step with a folder a sync service shares (`wisp_core::share`).
//! The library's export menu shares it or, once shared, syncs it now or stops; the home page joins a share as a new
//! library. While a shared library is open a round runs every `ROUND_SECS` on a connection of its own; what came is
//! read in, and a block both changed is said, its other words waiting in 批注.

use crate::app::{Cmd, MenuItem, Workspace};
use crate::i18n::t;
use gpui::*;
use std::path::PathBuf;
use wisp_core::libraries;
use wisp_core::share::{self, Synced};
use wisp_core::store::Store;

/// How long between two rounds with the folder while a shared library is open, in seconds.
pub const ROUND_SECS: u64 = 30;

/// Which library the rounds run for, and whether one is under way.
#[derive(Default)]
pub struct Sharing {
    watching: Option<String>,
    busy: bool,
    /// The share's name, for the menu: read when the library opened or was shared.
    pub name: Option<String>,
}

impl Workspace {
    /// The export menu's lines for the share: to share it, or (shared) to sync now and to stop.
    pub(crate) fn share_items(&self) -> Vec<MenuItem> {
        let item = |label: String, cmd: Cmd| MenuItem { label: label.into(), checked: false, note: None, cmd };
        match &self.sharing.name {
            Some(name) => vec![item(tf!("立即同步共享文件夹「{name}」", "Sync the shared folder “{name}” now"), Cmd::ShareSync), item(t("停止共享…").to_string(), Cmd::ShareLeave)],
            None => vec![item(t("共享到文件夹（和别人合用）…").to_string(), Cmd::ShareTo)],
        }
    }

    /// The library opened: when it is shared, rounds with its folder run while it stays open.
    pub(crate) fn share_watch(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let id = lib.info.id.clone();
        self.sharing.name = lib.store.share().ok().flatten().map(|(info, _)| info.name);
        if self.sharing.name.is_none() || self.sharing.watching.as_deref() == Some(id.as_str()) { return }
        self.sharing.watching = Some(id.clone());
        self.share_round(true, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(ROUND_SECS)).await;
                let going = this.update(cx, |this, cx| {
                    let open = this.lib.as_ref().is_some_and(|lib| lib.info.id == id) && this.sharing.watching.as_deref() == Some(id.as_str()) && this.sharing.name.is_some();
                    if open { this.share_round(true, cx) } else if this.sharing.watching.as_deref() == Some(id.as_str()) { this.sharing.watching = None }
                    open
                });
                if !matches!(going, Ok(true)) { break }
            }
        })
        .detach();
    }

    /// One round with the folder, off the main thread. `quiet`: nothing is said unless something came.
    pub(crate) fn share_round(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.sharing.busy { return }
        let Some(lib) = self.lib.as_ref() else { return };
        let (dir, library) = (lib.info.dir.clone(), lib.info.id.clone());
        self.sharing.busy = true;
        let work = cx.background_executor().spawn(async move { Store::open(&dir).and_then(|mut store| store.sync_share()).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.sharing.busy = false;
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                match done {
                    Ok(synced) => this.share_synced(synced, quiet, cx),
                    Err(error) if !quiet => this.fail(tf!("没有同步：{error}", "Not synced: {error}"), cx),
                    Err(_) => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn share_synced(&mut self, synced: Synced, quiet: bool, cx: &mut Context<Self>) {
        if synced.received > 0 {
            if let Some(lib) = self.lib.as_mut() && let Err(error) = lib.reload() { return self.fail(format!("{error:#}"), cx) }
            self.write_reload(None, cx);
            self.comments_load();
            if let Some(lib) = self.lib.as_mut() { lib.writing.signing.stale = true }
        }
        let who = synced.from.join(if crate::i18n::is_english() { ", " } else { "、" });
        let said = if let Some(refused) = synced.refused.clone() {
            Some(refused)
        } else if synced.proposals > 0 {
            Some(tf!("已同步 {who} 的 {} 处改动；其中 {} 段你们都改过，你的还在原处，对方的在批注里等你决定。", "Synced {} changes from {who}; you both changed {} paragraphs: yours stay, theirs wait in Comments.", synced.received, synced.proposals))
        } else if synced.received > 0 {
            Some(tf!("已同步 {who} 的 {} 处改动。", "Synced {} changes from {who}.", synced.received))
        } else if !quiet && synced.waiting > 0 {
            Some(tf!("已同步。还有 {} 处改动要等别的文件同步到这台电脑。", "Synced. {} more changes wait for files still on their way to this computer.", synced.waiting))
        } else if !quiet {
            Some(tf!("已同步：发出 {} 处改动，没有新的改动进来。", "Synced: {} changes sent, nothing new came in.", synced.sent))
        } else {
            None
        };
        if let Some(said) = said { self.say(said, cx) }
    }

    /// 共享到文件夹…: an empty folder becomes a share of this library, one already shared is joined.
    pub(crate) fn share_to(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(t("共享到这里").into()), extensions: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await && let Some(folder) = paths.into_iter().next() {
                this.update(cx, |this, cx| this.share_to_folder(folder, cx)).ok();
            }
        })
        .detach();
    }

    pub(crate) fn share_to_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (dir, library, name) = (lib.info.dir.clone(), lib.info.id.clone(), lib.info.name.clone());
        let work = cx.background_executor().spawn(async move { Store::open(&dir).and_then(|mut store| store.share_to(&folder, &name)).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                match done {
                    Ok((info, synced)) => {
                        this.say(tf!("已和共享文件夹「{}」同步：发出 {} 处改动、{} 个文件。合写的人在他们的 Wisp Study 首页「加入共享文件夹」选同一个文件夹。", "Shared through “{}”: {} changes and {} files sent. Co-authors choose the same folder with Join a shared folder on their home page.", info.name, synced.sent, synced.files_sent), cx);
                        this.share_watch(cx);
                        if synced.received > 0 { this.share_synced(synced, true, cx) }
                    }
                    Err(error) => this.fail(tf!("没有共享：{error}", "Not shared: {error}"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// 停止共享: the link goes; the folder and the library stay as they are.
    pub(crate) fn share_leave(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let Err(error) = lib.store.leave_share() { return self.fail(format!("{error:#}"), cx) }
        (self.sharing.name, self.sharing.watching) = (None, None);
        self.say(t("已停止共享。文献库和共享文件夹都还在，之后可以再选同一个文件夹接着同步。"), cx);
    }

    /// 加入共享文件夹 (the home page): a new library made of what the share holds, opened.
    pub(crate) fn share_join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(t("加入").into()), extensions: None });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await && let Some(folder) = paths.into_iter().next() {
                this.update_in(cx, |this, window, cx| this.share_join_folder(folder, window, cx)).ok();
            }
        })
        .detach();
    }

    pub(crate) fn share_join_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let named = match share::info(&folder) {
            Ok(Some(info)) => info.name,
            Ok(None) => return self.fail(t("这个文件夹不是 Wisp Study 的共享文件夹：请选别人共享出来的那个文件夹。"), cx),
            Err(error) => return self.fail(format!("{error:#}"), cx),
        };
        let root = self.root.clone();
        let work = cx.background_executor().spawn(async move {
            let info = libraries::create(&root, if named.trim().is_empty() { "共享文献库" } else { &named }, "", "blue")?;
            Store::open(&info.dir)?.share_to(&folder, "")?;
            Ok::<_, anyhow::Error>(info)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            this.update_in(cx, |this, window, cx| match done {
                Ok(info) => {
                    this.libraries = libraries::list(&this.root);
                    this.open_library(&info.id, window, cx);
                    this.say(tf!("已加入共享文件夹，建成文献库「{}」。", "Joined the shared folder as the library “{}”.", info.name), cx);
                }
                Err(error) => this.fail(tf!("没有加入：{error:#}", "Not joined: {error:#}"), cx),
            })
            .ok();
        })
        .detach();
    }
}
