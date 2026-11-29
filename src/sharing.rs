//! 共享文件夹 in the window: a library kept in step with a folder a sync service shares (`wisp_core::share`).
//! The library's export menu shares it or, once shared, syncs it now or stops; the home page joins a share as a new
//! library. While a shared library is open a round runs every `ROUND_SECS` on a connection of its own; what came is
//! read in, and a block both changed is said, its other words waiting in 批注.

use crate::app::{Cmd, MenuItem, Modal, Workspace};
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
    /// The group server the open library keeps in step with (`wisp serve`), and this person's token for it.
    pub server: Option<(String, String)>,
    /// Who else is writing in which section, as the server said in the last round.
    pub present: Vec<wisp_core::serve::Presence>,
    /// This person's role on that server, as it said in the last round (`serve::OWNER`, `WRITER`, `READER`).
    pub role: String,
    /// A reader was told their changes stay here: said once while the library is open, and whenever they sync by hand.
    kept_said: bool,
}

/// A role on a group server, as the window names it.
fn role_said(role: &str) -> String {
    match role {
        wisp_core::serve::OWNER => t("主人").to_string(),
        // 「只读」 elsewhere is a label of its own ("Read only"); a role is said in the middle of a sentence.
        wisp_core::serve::READER => tf!("只读", "read only"),
        _ => t("可写").to_string(),
    }
}

impl Workspace {
    /// The export menu's lines for the share: to share it, or (shared) to sync now and to stop.
    pub(crate) fn share_items(&self) -> Vec<MenuItem> {
        let item = |label: String, cmd: Cmd| MenuItem { label: label.into(), checked: false, note: None, cmd };
        match (&self.sharing.name, &self.sharing.server) {
            (Some(name), _) => vec![item(tf!("立即同步共享文件夹「{name}」", "Sync the shared folder “{name}” now"), Cmd::ShareSync), item(t("停止共享…").to_string(), Cmd::ShareLeave)],
            (None, Some((url, _))) => {
                // Where the connection is shown, so is what it lets this person do.
                let mut sync = item(tf!("立即和服务器 {url} 同步", "Sync with the server {url} now"), Cmd::ShareSync);
                sync.note = match self.sharing.role.as_str() {
                    "" => None,
                    wisp_core::serve::READER => Some(t("只读：改动不发出").into()),
                    role => Some(role_said(role).into()),
                };
                vec![sync, item(t("断开服务器").to_string(), Cmd::ServerLeave)]
            }
            (None, None) => vec![item(t("共享到文件夹（和别人合用）…").to_string(), Cmd::ShareTo), item(t("连接小组的服务器…").to_string(), Cmd::ServerAsk)],
        }
    }

    /// The library opened: when it is shared, rounds with its folder run while it stays open.
    pub(crate) fn share_watch(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let id = lib.info.id.clone();
        self.sharing.name = lib.store.share().ok().flatten().map(|(info, _)| info.name);
        self.sharing.server = lib.store.server().ok().flatten().and_then(|url| self.settings.server_of(&id).filter(|held| held.url == url).map(|held| (held.url.clone(), held.token.clone())));
        self.sharing.present.clear();
        if self.sharing.watching.as_deref() != Some(id.as_str()) { (self.sharing.role, self.sharing.kept_said) = (String::new(), false) }
        if (self.sharing.name.is_none() && self.sharing.server.is_none()) || self.sharing.watching.as_deref() == Some(id.as_str()) { return }
        self.sharing.watching = Some(id.clone());
        self.share_round(true, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(ROUND_SECS)).await;
                let going = this.update(cx, |this, cx| {
                    let open = this.lib.as_ref().is_some_and(|lib| lib.info.id == id) && this.sharing.watching.as_deref() == Some(id.as_str()) && (this.sharing.name.is_some() || this.sharing.server.is_some());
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
        // The section being written, said to the server: who writes where, never where a cursor is.
        let writing = (lib.page == crate::app::Page::Write && !lib.writing.section_id.is_empty()).then(|| (lib.writing.manuscript.clone(), lib.writing.section_id.clone()));
        let server = self.sharing.server.clone();
        self.sharing.busy = true;
        let work = cx.background_executor().spawn(async move {
            let mut store = Store::open(&dir).map_err(|e| format!("{e:#}"))?;
            match server {
                Some((url, token)) => {
                    let client = wisp_net::serve::Client::new(&url, &token);
                    store.sync_server(&client, writing.as_ref().map(|(m, s)| (m.as_str(), s.as_str()))).map(|round| (round.synced, Some(round.present))).map_err(|e| format!("{e:#}"))
                }
                None => store.sync_share().map(|synced| (synced, None)).map_err(|e| format!("{e:#}")),
            }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.sharing.busy = false;
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                match done {
                    Ok((synced, present)) => {
                        if let Some(present) = present { this.sharing.present = present }
                        this.share_synced(synced, quiet, cx);
                        cx.notify();
                    }
                    Err(error) if !quiet => this.fail(tf!("没有同步：{error}", "Not synced: {error}"), cx),
                    Err(_) => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn share_synced(&mut self, synced: Synced, quiet: bool, cx: &mut Context<Self>) {
        if let Some(said) = self.share_took(&synced, quiet, cx) { self.say(said, cx) }
    }

    /// What a round brought read in, and what is to be said of it: only others' changes are news (your own words,
    /// applied by another, come back too); a reader whose changes stay here is told so.
    fn share_took(&mut self, synced: &Synced, quiet: bool, cx: &mut Context<Self>) -> Option<String> {
        if synced.received > 0 {
            if let Some(lib) = self.lib.as_mut() && let Err(error) = lib.reload() { self.fail(format!("{error:#}"), cx); return None }
            self.share_into_writing(cx);
            self.comments_load();
            if let Some(lib) = self.lib.as_mut() { lib.writing.signing.stale = true }
        }
        if !synced.role.is_empty() { self.sharing.role = synced.role.clone() }
        let who = synced.from.join(if crate::i18n::is_english() { ", " } else { "、" });
        let came = if let Some(refused) = synced.refused.clone() {
            Some(refused)
        } else if who.is_empty() && synced.theirs > 0 {
            // Only what the library held before it kept records came: nobody's to name.
            Some(if synced.proposals > 0 {
                tf!("已同步 {} 处改动；其中 {} 段你们都改过，你的还在原处，对方的在批注里等你决定。", "Synced {} changes; you both changed {} paragraphs: yours stay, theirs wait in Comments.", synced.theirs, synced.proposals)
            } else {
                tf!("已同步 {} 处改动。", "Synced {} changes.", synced.theirs)
            })
        } else if synced.proposals > 0 && synced.theirs > 0 {
            Some(tf!("已同步 {who} 的 {} 处改动；其中 {} 段你们都改过，你的还在原处，对方的在批注里等你决定。", "Synced {} changes from {who}; you both changed {} paragraphs: yours stay, theirs wait in Comments.", synced.theirs, synced.proposals))
        } else if synced.theirs > 0 {
            Some(tf!("已同步 {who} 的 {} 处改动。", "Synced {} changes from {who}.", synced.theirs))
        } else if !quiet && synced.waiting > 0 {
            Some(tf!("已同步。还有 {} 处改动要等别的文件同步到这台电脑。", "Synced. {} more changes wait for files still on their way to this computer.", synced.waiting))
        } else if !quiet && synced.kept == 0 {
            Some(tf!("已同步：发出 {} 处改动，没有新的改动进来。", "Synced: {} changes sent, nothing new came in.", synced.sent))
        } else {
            None
        };
        let kept = (synced.kept > 0 && (!quiet || !self.sharing.kept_said)).then(|| {
            self.sharing.kept_said = true;
            tn!("你在这个服务器上是只读成员：这里的 {n} 处改动只留在这台电脑上，没有发给小组。", "You can only read on this server: {n} made here stayed on this computer; nothing is sent to the group.", synced.kept, "change")
        });
        match (came, kept) {
            (Some(came), Some(kept)) => Some(format!("{came}{}{kept}", if crate::i18n::is_english() { " " } else { "" })),
            (came, kept) => came.or(kept),
        }
    }

    /// What a round brought, in 写作: the manuscripts are read again (the outline, the other sections, a title), and
    /// the section being written takes only what came into it (`write_keep`). One that nothing came into stays as it
    /// is, and one that changed keeps its caret, selection, Undo and view; a comment being written and the
    /// assistant's work on it stay either way. What reads the manuscript is read again (出处, the versions to step
    /// through, the candidates). Only when another took the section or its manuscript away is what stands shown, as
    /// after any change of shape.
    fn share_into_writing(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let list = match lib.store.manuscripts() {
            Ok(list) => list,
            Err(error) => return self.fail(format!("{error:#}"), cx),
        };
        if let Ok(mark) = lib.store.others_mark() { lib.writing.others_seen = mark }
        let writing = &mut lib.writing;
        let (manuscript, section) = (writing.manuscript.clone(), writing.section_id.clone());
        let titled = writing.current().map(|m| m.title.clone());
        let there = list.iter().find(|m| m.id == manuscript).is_some_and(|m| m.section(&section).is_some());
        writing.manuscripts = list;
        if !there { return self.write_show(manuscript, section, cx) }
        // A title another changed comes in as a section's words do, the caret in the field staying with its words.
        if let Some(title) = writing.current().map(|m| m.title.clone()).filter(|now| Some(now) != titled.as_ref()) { writing.title.update(cx, |input, cx| input.absorb(&title, cx)) }
        // 出处 another kept come with the manuscript; a lookup under way goes on.
        lib.citing.sources.kept = lib.store.passages(&manuscript).unwrap_or_default();
        let text = lib.writing.editor.read(cx).text().to_string();
        self.write_keep(&text, cx);
        self.agent_versions(cx);
        self.write_texts_changed(cx);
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
                        this.share_watch(cx);
                        // One sentence with what came in too: a second toast would replace this one before it is read.
                        let mut said = tf!("已和共享文件夹「{}」同步：发出 {} 处改动、{} 个文件。合写的人在他们的 Wisp Study 首页「加入共享文件夹」选同一个文件夹。", "Shared through “{}”: {} changes and {} files sent. Co-authors choose the same folder with Join a shared folder on their home page.", info.name, synced.sent, synced.files_sent);
                        if let Some(came) = this.share_took(&synced, true, cx) { said.push_str(if crate::i18n::is_english() { " " } else { "" }); said.push_str(&came) }
                        this.say(said, cx);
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

    /// 连接小组的服务器…: the dialog asking for the address and the token.
    pub(crate) fn server_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let url = self.modal_input("http://192.168.1.20:4877", "", false, window, cx);
        let token = self.modal_input("wisp_…", "", false, window, cx);
        url.read(cx).focus(window);
        self.modal = Some(Modal::Server { url, token });
        cx.notify();
    }

    /// The dialog's 连接: the server answered, the token is kept in the settings, the rounds begin.
    pub(crate) fn server_connect(&mut self, url: String, token: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (dir, library) = (lib.info.dir.clone(), lib.info.id.clone());
        let client_url = url.trim().trim_end_matches('/').to_string();
        let (asked, key) = (client_url.clone(), token.trim().to_string());
        let work = cx.background_executor().spawn(async move {
            let client = wisp_net::serve::Client::new(&asked, &key);
            Store::open(&dir).and_then(|mut store| store.connect_server(&client.url, &client)).map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| match done {
                Ok((hello, round)) => {
                    this.modal = None;
                    this.settings.keep_server(&library, &client_url, &token);
                    this.save_settings(cx);
                    this.sharing.watching = None;
                    this.share_watch(cx);
                    // Who you are there and what came, in one message: a second toast would replace the role before it is read.
                    let (name, role) = (hello["name"].as_str().unwrap_or_default().to_string(), hello["role"].as_str().unwrap_or_default().to_string());
                    let mut said = tf!("已连上服务器：你是 {name}（{}）。", "Connected: you are {name} ({}).", role_said(&role));
                    if role == wisp_core::serve::READER {
                        said.push_str(&tf!("你在这里做的改动只留在这台电脑上，不会发给小组。", " What you change here stays on this computer and is not sent to the group."));
                        this.sharing.kept_said = true;
                    }
                    this.sharing.role = role;
                    if let Some(came) = this.share_took(&round.synced, true, cx) { said.push_str(if crate::i18n::is_english() { " " } else { "" }); said.push_str(&came) }
                    this.say(said, cx);
                }
                Err(error) => { this.modal_error = error; cx.notify() }
            })
            .ok();
        })
        .detach();
    }

    /// 断开服务器: the link and the token go; the library stays as it is.
    pub(crate) fn server_leave(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if let Err(error) = lib.store.leave_server() { return self.fail(format!("{error:#}"), cx) }
        let id = lib.info.id.clone();
        self.settings.servers.retain(|server| server.library != id);
        self.save_settings(cx);
        (self.sharing.server, self.sharing.watching) = (None, None);
        self.sharing.present.clear();
        self.say(t("已断开服务器。文献库留着，之后可以再连上接着同步。"), cx);
    }

    /// Who else is writing in a section, as the server said: (name, colour).
    pub(crate) fn writing_in(&self, section: &str) -> Vec<(String, String)> {
        self.sharing.present.iter().filter(|p| p.section == section).map(|p| (p.name.clone(), p.color.clone())).collect()
    }
}
