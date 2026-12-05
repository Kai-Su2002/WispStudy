//! 设置 › 自定义 › 插件, which lists two kinds of thing a person adds beside the app.
//!
//! Tools that are programs on this computer (`wisp_core::plugin`, `docs/PLUGINS.md`): a folder under `plugins/` beside
//! the settings with a `plugin.json`, whose tools the assistant may call once the plugin is switched on. `execute_code`
//! comes with the app and runs code the assistant wrote; it is also what a new plugin is made from. A plugin is off
//! until its switch is turned, and the turning asks first, saying what it means: a program run as the person, with no
//! sandbox. Its page shows its tools, each with the command behind it and a run of the example its manifest gives.
//!
//! Programs beside Wisp Study that work with its libraries through `wisp` (`docs/EXTENSIONS.md` calls them
//! extensions). They are other people's: nothing is downloaded or run from here. Each is a row of the list, and a page
//! of its own with the steps that set it up in their order, each with the place it leads to. A new one is a variant of
//! `Program`, what its row says, and its page.
//!
//! Wisp Bridge (`wisp_core::bridge`) sends what a browser is signed in to into a library. Its receiver is asked whether
//! it runs when 插件 is opened and when the window comes back to it (the person was in a terminal or a browser), so a
//! step done shows by itself.

use crate::app::{Cmd, Modal, Workspace};
use crate::custom::{Do, Tab};
use crate::i18n::t;
use crate::settings::{SettingsPage, button, group, note, row, switch};
use crate::settings_find::marked;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use wisp_core::bridge::{self, Receiver};
use wisp_core::plugin::{self, Plugin, PluginTool, Run};
use wisp_core::update;

/// The programs beside the app the list has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Bridge,
}

impl Program {
    const ALL: [Program; 1] = [Program::Bridge];

    fn name(self) -> &'static str {
        match self { Program::Bridge => "Wisp Bridge" }
    }

    /// What it is for, on one line.
    fn about(self) -> &'static str {
        match self { Program::Bridge => t("在期刊页面上点一下，把正文 PDF、补充表格和同行评议文件送进文献库") }
    }

    fn icon(self) -> Div {
        let name = match self { Program::Bridge => "globe" };
        div().flex().flex_none().items_center().justify_center().size(px(38.)).rounded(px(10.)).bg(Theme::accent_soft()).child(ui::icon(name, 20., Theme::accent()))
    }
}

/// The page 插件 shows in place of its list: a program's, or that of a plugin, by its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Program(Program),
    Tool(String),
    /// Python 与 R: the interpreters and mirrors plugins run with (`plugin_runtime.rs`).
    Runtime,
}

/// A tool tried from its plugin's page: which one, and what it answered once it has.
pub(crate) struct Trial {
    folder: String,
    tool: String,
    said: Option<Result<String, String>>,
    /// Which run this is: an answer to an earlier one is nobody's.
    run: u64,
}

fn tool_icon() -> Div {
    div().flex().flex_none().items_center().justify_center().size(px(38.)).rounded(px(10.)).bg(Theme::bg_sunken()).border_1().border_color(Theme::line()).child(ui::icon("code", 20., Theme::text_secondary()))
}

/// What switching a plugin on means, for the question asked before it and for its page.
fn caution(plugin: &Plugin) -> &'static str {
    if plugin.builtin {
        t("启用后，助手可以写代码并在这台电脑上运行。代码以你的身份运行，没有沙箱：能读写你的文件、访问网络。每次运行前，对话里会显示完整的代码，等你点「允许」才运行。")
    } else {
        t("这个插件在这台电脑上以你的身份运行它文件夹里的程序，没有沙箱：能读写你的文件、访问网络。只启用你自己写的，或来源可信的插件。")
    }
}

/// What the page knows of the receiver.
#[derive(Default)]
pub(crate) struct Asked {
    /// How it stood when last asked; kept while it is asked again, so that the page does not flicker.
    receiver: Option<Receiver>,
    asking: bool,
}

/// What a button of the page copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Commands,
    Script,
}

impl Workspace {
    /// Ask the receiver how it stands, if 插件 is on show and it is not being asked already.
    pub(crate) fn ask_bridge(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut().filter(|view| view.page == SettingsPage::Customize && view.custom_tab == Tab::Plugins && !view.bridge.asking) else { return };
        view.bridge.asking = true;
        cx.notify();
        let work = cx.background_executor().spawn(async { wisp_net::bridge_receiver(bridge::RECEIVER) });
        cx.spawn(async move |this, cx| {
            let receiver = work.await;
            this.update(cx, |this, cx| {
                let Some(view) = this.settings_view.as_mut() else { return };
                view.bridge = Asked { receiver: Some(receiver), asking: false };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A plugin's page, or the list again.
    pub(crate) fn show_plugin(&mut self, plugin: Option<Page>, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else { return };
        let runtime = plugin == Some(Page::Runtime);
        (view.plugin, view.trial) = (plugin, None);
        view.reset_scroll();
        if runtime { self.open_runtime(cx) }
        cx.notify();
    }

    pub(crate) fn plugins_folder(&self) -> PathBuf {
        plugin::folder(&wisp_core::settings::settings_file())
    }

    /// Read the plugins' folder again. The one that comes with the app is written out as this build has it while it
    /// is switched on, so that a newer build runs its own.
    pub fn load_plugins(&mut self) {
        let dir = self.plugins_folder();
        if self.plugin_on(plugin::BUILTIN) && let Err(why) = plugin::install_builtin(&dir) { eprintln!("{why}") }
        self.plugins = plugin::list(&dir);
        // The page of a plugin goes with its folder.
        let Some(view) = self.settings_view.as_mut() else { return };
        if let Some(Page::Tool(folder)) = &view.plugin && !self.plugins.iter().any(|plugin| plugin.folder == *folder) { (view.plugin, view.trial) = (None, None) }
    }

    /// Read them again if 插件 is on show: the window came back from an editor, maybe with a manifest changed.
    pub(crate) fn reload_plugins(&mut self, cx: &mut Context<Self>) {
        if !self.settings_view.as_ref().is_some_and(|view| view.page == SettingsPage::Customize && view.custom_tab == Tab::Plugins) { return }
        self.load_plugins();
        cx.notify();
    }

    fn plugin_on(&self, folder: &str) -> bool {
        self.settings.plugins_on.iter().any(|on| on == folder)
    }

    /// The switch of a plugin: off at once; on only after the question that says what it means.
    pub(crate) fn toggle_plugin(&mut self, folder: String, cx: &mut Context<Self>) {
        if self.plugin_on(&folder) {
            self.settings.plugins_on.retain(|on| *on != folder);
            self.save_settings(cx);
            return cx.notify();
        }
        let Some(plugin) = self.plugins.iter().find(|plugin| plugin.folder == folder) else { return };
        self.modal_error.clear();
        self.modal = Some(Modal::Confirm { title: tf!("启用插件「{}」？", "Switch on the plugin \"{}\"?", plugin.name), message: caution(plugin).into(), action: t("启用").into(), cmd: Cmd::Custom(Do::EnablePlugin(folder)) });
        cx.notify();
    }

    pub(crate) fn enable_plugin(&mut self, folder: String, cx: &mut Context<Self>) {
        if !self.plugins.iter().any(|plugin| plugin.folder == folder) { return }
        if !self.plugin_on(&folder) { self.settings.plugins_on.push(folder) }
        self.save_settings(cx);
        // Its files are written now, when it is the one the app brings.
        self.load_plugins();
        cx.notify();
    }

    /// A new plugin from the template, and its page: what to change is said there.
    pub(crate) fn new_plugin(&mut self, cx: &mut Context<Self>) {
        match plugin::create(&self.plugins_folder()) {
            Err(why) => self.fail(why, cx),
            Ok(folder) => {
                self.load_plugins();
                self.show_plugin(Some(Page::Tool(folder)), cx);
            }
        }
        cx.notify();
    }

    /// Show a plugin's folder, or open the one it keeps its files in. The folder of the plugin the app brings is
    /// written first when it never was: there is something to look at before it is switched on.
    pub(crate) fn reveal_plugin(&mut self, folder: &str, work: bool, cx: &mut Context<Self>) {
        let Some(found) = self.plugins.iter().find(|plugin| plugin.folder == folder) else { return };
        let dir = found.dir.clone();
        if found.builtin && let Err(why) = plugin::install_builtin(&self.plugins_folder()) { return self.fail(why, cx) }
        if !work { return cx.reveal_path(&dir) }
        let work = dir.join("work");
        match std::fs::create_dir_all(&work) {
            Ok(()) => cx.open_with_system(&work),
            Err(err) => self.fail(tf!("无法打开工作文件夹：{err}", "The work folder could not be opened: {err}"), cx),
        }
    }

    /// Run a tool of a plugin with the example its manifest gives, off the main thread, and show what it answers on
    /// the plugin's page. The click is the yes: the page says what the tool runs.
    pub(crate) fn try_plugin(&mut self, folder: String, tool: String, cx: &mut Context<Self>) {
        let Some(found) = self.plugins.iter().find(|plugin| plugin.folder == folder) else { return };
        let Some((run, example)) = found.tools.iter().find(|known| known.name == tool).and_then(|known| Some((Run::of(found, known, &self.settings.plugin_runtime), known.example.clone()?))) else { return };
        if found.builtin && let Err(why) = plugin::install_builtin(&self.plugins_folder()) { return self.fail(why, cx) }
        let library = self.lib.as_ref().filter(|lib| !lib.info.draft).map(|lib| lib.info.id.clone());
        let Some(view) = self.settings_view.as_mut() else { return };
        if view.trial.as_ref().is_some_and(|trial| trial.said.is_none()) { return }
        let number = view.trial.as_ref().map_or(1, |trial| trial.run + 1);
        view.trial = Some(Trial { folder, tool, said: None, run: number });
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let wisp = std::env::current_exe().ok().and_then(|exe| wisp_core::extension::wisp_beside(&exe));
            wisp_net::plugin::run(&run, &example, &run.env(library.as_deref(), wisp.as_deref()), &format!("trial-{number}"))
        });
        cx.spawn(async move |this, cx| {
            let said = work.await;
            this.update(cx, |this, cx| {
                let Some(trial) = this.settings_view.as_mut().and_then(|view| view.trial.as_mut()).filter(|trial| trial.run == number) else { return };
                trial.said = Some(said);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Take a plugin out: its folder moves to `removed/`, its switch goes with it, and the toast that says so puts both back.
    pub(crate) fn remove_plugin(&mut self, folder: String, cx: &mut Context<Self>) {
        let Some(found) = self.plugins.iter().find(|plugin| plugin.folder == folder && !plugin.builtin) else { return };
        let (dir, name) = (found.dir.clone(), found.name.clone());
        match plugin::remove(&self.plugins_folder(), &dir) {
            Err(why) => self.fail(why, cx),
            Ok(removed) => {
                let on = self.plugin_on(&folder);
                if on {
                    self.settings.plugins_on.retain(|known| *known != folder);
                    self.save_settings(cx);
                }
                self.load_plugins();
                if let Some(view) = self.settings_view.as_mut() { view.reset_scroll() }
                self.say_undoable(tf!("已移除插件「{}」，它的文件夹在插件文件夹的 removed 里", "Removed the plugin \"{}\"; its folder is in removed, in the plugins folder", name), Cmd::Custom(Do::RestorePlugin { removed, folder, on }), cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn restore_plugin(&mut self, removed: PathBuf, folder: String, on: bool, cx: &mut Context<Self>) {
        match plugin::restore(&self.plugins_folder(), &removed, &folder) {
            Err(why) => self.fail(why, cx),
            Ok(()) => {
                if on && !self.plugin_on(&folder) {
                    self.settings.plugins_on.push(folder);
                    self.save_settings(cx);
                }
                self.load_plugins();
            }
        }
        cx.notify();
    }

    pub(crate) fn copy_of_bridge(&mut self, what: Copied, cx: &mut Context<Self>) {
        let (text, said) = match what {
            Copied::Commands => (bridge::commands(cfg!(target_os = "windows")), t("已复制命令")),
            Copied::Script => (bridge::SCRIPT, t("已复制脚本地址")),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        self.say(said, cx);
    }

    /// How a plugin stands, in a word or two for its row and its page.
    fn tool_standing(&self, plugin: &Plugin) -> (&'static str, Hsla) {
        if plugin.tools.is_empty() { (t("有问题"), Theme::danger()) } else if self.plugin_on(&plugin.folder) { (t("已启用"), Theme::success()) } else { (t("未启用"), Theme::text_tertiary()) }
    }

    /// How a program stands, in a word or two for its row.
    fn plugin_standing(&self, program: Program) -> (&'static str, Hsla) {
        let Program::Bridge = program;
        match self.settings_view.as_ref().and_then(|view| view.bridge.receiver.as_ref()) {
            None => ("", Theme::text_tertiary()),
            // Not installed, or installed and not started: from here they look the same.
            Some(Receiver::Absent) => (t("未运行"), Theme::text_tertiary()),
            Some(Receiver::Ready { .. }) => (t("正在运行"), Theme::success()),
            Some(Receiver::Cut { .. } | Receiver::Stranger) => (t("有问题"), Theme::danger()),
        }
    }

    pub(crate) fn plugins_tab(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match self.settings_view.as_ref().and_then(|view| view.plugin.as_ref()) {
            Some(Page::Program(Program::Bridge)) => return self.bridge_page(cx),
            Some(Page::Tool(folder)) => if let Some(plugin) = self.plugins.iter().find(|plugin| plugin.folder == *folder) { return self.tool_page(plugin, window, cx) },
            Some(Page::Runtime) => return self.runtime_page(window, cx),
            None => {}
        }
        // The plugins that are tools: each with its switch, off until it is turned.
        let tools: Vec<AnyElement> = self.plugins.iter().enumerate().map(|(i, plugin)| {
            let (standing, color) = self.tool_standing(plugin);
            let about: SharedString = if plugin.description.is_empty() { plugin.problems.first().cloned().unwrap_or_default().into() } else { ui::one_line(&plugin.description).into() };
            marked(div(), &plugin.name).flex().flex_none().items_center().w_full().gap(px(16.)).pr(px(20.))
                .child(div().id(("tool-plugin", i)).flex().items_center().flex_1().min_w_0().gap(px(14.)).p(px(18.))
                    .cursor_pointer().hover(|s| s.bg(Theme::hover()))
                    .on_click(self.on(Cmd::Custom(Do::SelectPlugin(Page::Tool(plugin.folder.clone()))), cx))
                    .child(tool_icon())
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(3.))
                        .child(div().flex().items_center().gap(px(8.)).font_weight(FontWeight::MEDIUM).child(div().min_w_0().truncate().child(plugin.name.clone()))
                            .when(plugin.builtin, |d| d.child(ui::chip(t("自带"), Theme::text_tertiary(), Theme::bg_sunken()))))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).truncate().child(about)))
                    .child(div().flex_none().text_size(text_px(12.)).text_color(color).child(standing))
                    .child(ui::icon("chevron-right", 16., Theme::text_tertiary())))
                .child(switch(("tool-plugin-on", i), self.plugin_on(&plugin.folder)).on_click(self.on(Cmd::Custom(Do::TogglePlugin(plugin.folder.clone())), cx)))
                .into_any_element()
        }).collect();
        let programs = Program::ALL.into_iter().map(|program| {
            let (standing, color) = self.plugin_standing(program);
            marked(div(), program.name()).flex().w_full()
                .child(div().id(("plugin", program as usize)).flex().items_center().w_full().gap(px(14.)).p(px(18.))
                    .cursor_pointer().hover(|s| s.bg(Theme::hover()))
                    .on_click(self.on(Cmd::Custom(Do::SelectPlugin(Page::Program(program))), cx))
                    .child(program.icon())
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(3.))
                        .child(div().font_weight(FontWeight::MEDIUM).child(program.name()))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).truncate().child(program.about())))
                    .child(div().flex_none().text_size(text_px(12.)).text_color(color).child(standing))
                    .child(ui::icon("chevron-right", 16., Theme::text_tertiary())))
                .into_any_element()
        }).collect();
        let docs = |page: &str| Cmd::OpenUrl(format!("{}/blob/main/docs/{page}", update::PROJECT_URL));
        div().flex().flex_col().flex_none().w_full().gap(px(18.))
            .child(div().flex().flex_wrap().items_center().gap(px(8.))
                .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(tf!("插件 ({})", "Plugins ({})", self.plugins.len() + Program::ALL.len())))
                .child(ui::secondary_button("plugin-write", t("插件怎么写")).on_click(self.on(docs("PLUGINS.md"), cx)))
                .child(ui::secondary_button("plugin-open", t("打开插件文件夹")).on_click(self.on(Cmd::Custom(Do::OpenPlugins), cx)))
                .child(ui::primary_button("plugin-new", t("从模板新建插件")).on_click(self.on(Cmd::Custom(Do::NewPlugin), cx))))
            .child(group(Some(t("助手的工具")), tools))
            .child(note(t("这类插件是这台电脑上的程序：启用后，助手可以把它当工具调用。它们以你的身份运行，没有沙箱，所以默认关闭，要用哪个就打开哪个。execute_code 是自带的一个，让助手运行自己写的代码；它也是模板，「从模板新建插件」得到它的一份副本，改成你自己的工具。")))
            .child(group(Some(t("运行环境")), vec![self.runtime_row(cx)]))
            .child(group(Some(t("配合使用的程序")), programs))
            .child(div().flex().flex_wrap().items_center().gap(px(8.))
                .child(note(t("这类插件是 Wisp Study 之外的独立程序，由各自的作者编写和维护，通过 wisp 命令读写文献库。点击查看怎么安装。")).flex_1().min_w(px(240.)))
                .child(ui::secondary_button("program-write", t("写一个这样的程序")).on_click(self.on(docs("EXTENSIONS.md"), cx))))
            .into_any_element()
    }

    /// The page of a plugin that is a tool: what it is and how it stands, what switching it on means, its tools with
    /// the command behind each and a run of its example, and where its files are.
    fn tool_page(&self, plugin: &Plugin, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let column = self.column_width(window).max(0.);
        let folder = &plugin.folder;
        let on = self.plugin_on(folder);
        let (standing, color) = self.tool_standing(plugin);
        let trial = self.settings_view.as_ref().and_then(|view| view.trial.as_ref()).filter(|trial| trial.folder == *folder);
        let header = div().flex().flex_none().items_center().gap(px(14.)).child(tool_icon())
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.))
                .child(div().flex().items_center().gap(px(10.)).child(div().min_w_0().truncate().text_size(text_px(22.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).child(plugin.name.clone()))
                    .when(plugin.builtin, |d| d.child(ui::chip(t("自带"), Theme::text_tertiary(), Theme::bg_sunken()))))
                .child(div().text_size(text_px(12.)).text_color(color).child(standing)))
            .child(switch("tool-plugin-detail-on", on).on_click(self.on(Cmd::Custom(Do::TogglePlugin(folder.clone())), cx)));
        // The column in pixels: wrapped text under widths that are shares is measured wider than it is drawn.
        let said = |id: &'static str, text: String, cx: &mut Context<Self>| self.selectable(id, text, cx).flex_none().w(px(column)).line_height(text_px(21.));
        let warned = div().flex().flex_none().items_start().w(px(column)).gap(px(10.)).p(px(14.)).rounded(px(12.)).bg(Theme::bg_sunken())
            .child(div().flex_none().mt(px(2.)).child(ui::icon("triangle-alert", 16., Theme::warning())))
            .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(caution(plugin)));
        let tools: Vec<AnyElement> = plugin.tools.iter().enumerate().map(|(i, tool)| self.tool_row(plugin, tool, i, trial, column, cx)).collect();
        let reveal = ui::reveal_label();
        let mut files = vec![];
        // The interpreters and mirrors its runs use are set on a page of their own.
        if plugin.builtin { files.push(row(t("Python 与 R"), Some(t("运行代码和安装包用哪个 Python、哪个 R，从哪个镜像下载。").into()), button("tool-plugin-runtime", t("设置")).on_click(self.on(Cmd::Custom(Do::SelectPlugin(Page::Runtime)), cx))).into_any_element()) }
        files.extend([
            row(t("插件文件夹"), Some(plugin.dir.display().to_string().into()), button("tool-plugin-reveal", reveal).on_click(self.on(Cmd::Custom(Do::RevealPlugin(folder.clone())), cx))).into_any_element(),
            row(t("工作文件夹"), Some(t("工具运行时存放文件的地方，助手让代码写下的文件也在这里；运行时写进这里的图片会显示在对话里。").into()), button("tool-plugin-work", t("打开")).on_click(self.on(Cmd::Custom(Do::OpenPluginWork(folder.clone())), cx))).into_any_element(),
        ]);
        if !plugin.builtin {
            files.push(row(t("移除插件"), Some(t("文件夹移到插件文件夹的 removed 里，不会删除。").into()), button("tool-plugin-remove", t("移除")).text_color(Theme::danger()).on_click(self.on(Cmd::Custom(Do::RemovePlugin(folder.clone())), cx))).into_any_element());
        }
        div().flex().flex_col().flex_none().w_full().gap(px(18.))
            .child(div().flex().flex_none().child(ui::ghost_button("plugin-back", Some("arrow-left"), Some(t("插件").into())).on_click(self.on(Cmd::Custom(Do::BackToPlugins), cx))))
            .child(header)
            .when(!plugin.description.is_empty(), |d| d.child(said("tool-plugin-about", plugin.description.clone(), cx).text_color(Theme::text_secondary())))
            .child(warned)
            .children(plugin.problems.iter().map(|problem| div().flex_none().w(px(column)).line_height(text_px(21.)).text_color(Theme::danger()).child(if crate::i18n::is_english() { crate::i18n::phrase(problem) } else { problem.clone() })))
            .when(!tools.is_empty(), |d| d.child(group(Some(t("工具")), tools)))
            .child(group(Some(t("文件")), files))
            .child(note(if plugin.builtin {
                t("execute_code 由 Wisp Study 维护：启用时它的文件会写回原样。要改它，先「从模板新建插件」，得到一份自己的副本。")
            } else {
                t("改 plugin.json 可以改工具的名称、说明、参数和命令；命令运行的程序想用什么语言写都行。改完回到这个窗口就会重新读取。")
            }))
            .into_any_element()
    }

    /// One tool of a plugin: its name and whether it asks, what it is for, the command behind it, and what its
    /// example answered when it was tried.
    fn tool_row(&self, plugin: &Plugin, tool: &PluginTool, i: usize, trial: Option<&Trial>, column: f32, cx: &mut Context<Self>) -> AnyElement {
        let trial = trial.filter(|trial| trial.tool == tool.name);
        let running = trial.is_some_and(|trial| trial.said.is_none());
        let asks = if tool.confirm { t("每次运行前询问") } else { t("不询问，直接运行") };
        let try_it = tool.example.as_ref().map(|_| {
            button(("tool-plugin-try", i), if running { t("正在运行…") } else { t("试运行") })
                .when(running, |d| d.opacity(0.45).cursor_default())
                .when(!running, |d| d.on_click(self.on(Cmd::Custom(Do::TryPlugin { folder: plugin.folder.clone(), tool: tool.name.clone() }), cx)))
        });
        // The text's column in pixels, inside the group's own edges.
        let width = (column - 32.).max(120.);
        let mono = || div().flex().flex_col().flex_none().w(px(width)).rounded(px(8.)).bg(Theme::bg_sunken()).px(px(12.)).py(px(8.)).font_family(theme::MONO_FONT).text_size(text_px(12.)).line_height(text_px(18.));
        let command = mono().child(self.selectable(format!("tool-plugin-command-{i}"), tool.command.clone(), cx));
        let example = tool.example.as_ref().map(|example| serde_json::to_string(example).unwrap_or_default());
        let answered = trial.and_then(|trial| trial.said.as_ref()).map(|said| {
            let (label, color, text) = match said {
                Ok(text) => (t("试运行的结果"), Theme::success(), text),
                Err(text) => (t("试运行没有成功"), Theme::danger(), text),
            };
            div().flex().flex_col().flex_none().gap(px(6.))
                .child(div().text_size(text_px(12.)).text_color(color).child(label))
                .child(mono().id(("tool-plugin-answer", i)).max_h(px(240.)).overflow_y_scroll().child(self.selectable(format!("tool-plugin-answer-text-{i}"), text.clone(), cx)))
        });
        div().flex().flex_col().flex_none().w_full().gap(px(8.)).px(px(16.)).py(px(14.))
            .child(div().flex().items_center().w_full().gap(px(10.))
                .child(div().min_w_0().truncate().font_family(theme::MONO_FONT).font_weight(FontWeight::MEDIUM).child(tool.name.clone()))
                .child(ui::chip(asks, Theme::text_secondary(), Theme::bg_sunken()))
                .child(div().flex_1())
                .children(try_it))
            .when(!tool.description.is_empty(), |d| d.child(self.selectable(format!("tool-plugin-says-{i}"), tool.description.clone(), cx).flex_none().w(px(width)).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary())))
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("运行它的命令（在插件文件夹里启动，最长 {} 秒）", "The command that runs it (started in the plugin's folder, {} seconds at most)", tool.timeout)))
            .child(command)
            .children(example.map(|example| div().flex_none().w(px(width)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(tf!("试运行用的参数：{example}", "Tried with: {example}"))))
            .children(answered)
            .into_any_element()
    }

    fn bridge_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = &self.settings_view else { return div().into_any_element() };
        let windows = cfg!(target_os = "windows");
        let receiver = view.bridge.receiver.as_ref();
        let runs = receiver.is_some_and(Receiver::runs);
        let (status, color): (SharedString, Hsla) = match receiver {
            None => (t("正在检测接收端…").into(), Theme::text_tertiary()),
            Some(Receiver::Absent) => (t("接收端没有在运行").into(), Theme::text_tertiary()),
            Some(Receiver::Ready { version, wisp }) if wisp.is_empty() => (tf!("接收端 {version} 正在运行，已连上文献库", "Receiver {version} is running and reaches your libraries").into(), Theme::success()),
            Some(Receiver::Ready { version, wisp }) => (tf!("接收端 {version} 正在运行，已连上 Wisp Study {wisp}", "Receiver {version} is running, connected to Wisp Study {wisp}").into(), Theme::success()),
            Some(Receiver::Cut { version, why }) => (tf!("接收端 {version} 在运行，但没有连上文献库：{why}", "Receiver {version} is running but cannot reach your libraries: {why}").into(), Theme::danger()),
            Some(Receiver::Stranger) => (t("端口 19421 上有程序，但它没有像 Wisp Bridge 那样应答").into(), Theme::danger()),
        };
        let asking = view.bridge.asking;
        let header = div().flex().flex_col().gap(px(18.))
            .child(div().flex().child(ui::ghost_button("plugin-back", Some("arrow-left"), Some(t("插件").into())).on_click(self.on(Cmd::Custom(Do::BackToPlugins), cx))))
            .child(div().flex().items_center().gap(px(14.)).child(Program::Bridge.icon())
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.))
                    .child(div().text_size(text_px(22.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).child(Program::Bridge.name()))
                    .child(div().text_size(text_px(12.)).text_color(color).child(status)))
                .child(button("bridge-ask", t("重新检测")).when(asking, |d| d.opacity(0.45).cursor_default()).when(!asking, |d| d.on_click(self.on(Cmd::Custom(Do::AskBridge), cx))))
                .child(button("bridge-home", t("项目主页")).on_click(self.on(Cmd::OpenUrl(bridge::HOMEPAGE.into()), cx))));

        let commands = bridge::commands(windows);
        let typed = div().flex().items_start().w_full().gap(px(8.)).mt(px(6.)).rounded(px(8.)).bg(Theme::bg_sunken()).pl(px(12.)).pr(px(6.)).py(px(6.))
            .child(div().flex().flex_col().flex_1().min_w_0().py(px(3.)).font_family(theme::MONO_FONT).text_size(text_px(12.)).line_height(text_px(18.)).child(self.selectable("bridge-commands", commands, cx)))
            .child(ui::icon_action("bridge-copy", "copy", Theme::text_secondary(), t("复制命令")).on_click(self.on(Cmd::Custom(Do::CopyOfBridge(Copied::Commands)), cx)));
        let receiver_step = if windows {
            t("从发布页下载 wisp-bridge-windows-x64.zip，解压到一个固定的文件夹，在那里打开 PowerShell 运行下面这条命令。它在后台运行，以后开机自动启动。")
        } else {
            t("发布页只有 Windows 版，这里要从源码编译：装好 git 和 Rust，在终端里运行下面的命令。重启电脑后再运行一次最后一条。")
        };
        let (receiver_at, receiver_name) = if windows { (bridge::RELEASES, t("打开发布页")) } else { ("https://rustup.rs/", t("安装 Rust")) };
        let script_step = if runs { t("在装了 Tampermonkey 的浏览器里打开脚本地址，点「安装」。按钮用的是默认浏览器，别的浏览器可以复制地址过去。") } else { t("接收端运行起来之后，脚本从它那里安装。") };
        let script = div().flex().items_center().gap(px(4.))
            .when(runs, |d| d.child(ui::icon_action("bridge-script-copy", "copy", Theme::text_secondary(), t("复制脚本地址")).size(px(28.)).on_click(self.on(Cmd::Custom(Do::CopyOfBridge(Copied::Script)), cx))))
            .child(button("bridge-script", t("安装脚本")).when(!runs, |d| d.opacity(0.45).cursor_default()).when(runs, |d| d.on_click(self.on(Cmd::OpenUrl(bridge::SCRIPT.into()), cx))));

        let steps = vec![
            step(1, runs, t("运行接收端"), receiver_step, Some(button("bridge-receiver", receiver_name).on_click(self.on(Cmd::OpenUrl(receiver_at.into()), cx)).into_any_element()), Some(typed.into_any_element())),
            step(2, false, t("给浏览器装上 Tampermonkey"), t("Edge 和 Chrome 还要在它的扩展详情里打开「允许用户脚本」。"), Some(button("bridge-tampermonkey", t("打开官网")).on_click(self.on(Cmd::OpenUrl(bridge::TAMPERMONKEY.into()), cx)).into_any_element()), None),
            step(3, false, t("装上浏览器里的脚本"), script_step, Some(script.into_any_element()), None),
            step(4, false, t("在期刊页面上送入"), t("打开一篇文章，点页面右下角的 W，选好文献库和文件再送入。回到这个窗口，文献就在文献库里了。"), None, None),
        ];
        div().flex().flex_col().flex_none().w_full().gap(px(22.))
            .child(header)
            .child(note(t("在期刊页面上点一下，就把正文 PDF、补充表格和同行评议文件送进文献库。下载用的是浏览器里已经登录的机构账号，要登录才能下载的全文也可以送。")))
            .child(group(Some(t("安装步骤")), steps))
            .child(note(t("Wisp Bridge 由 jarxunlai 编写，不是 Wisp Study 的一部分；用法和问题请到它的项目主页。")))
            .into_any_element()
    }
}

/// One step: its number (a tick once it is seen to be done), what to do, and where that is done.
fn step(number: usize, done: bool, title: &'static str, body: &'static str, control: Option<AnyElement>, under: Option<AnyElement>) -> AnyElement {
    let mark = div().flex().flex_none().items_center().justify_center().mt(px(1.)).size(text_px(20.)).rounded_full().text_size(text_px(12.)).font_weight(FontWeight::SEMIBOLD);
    let mark = if done { mark.bg(Theme::success()).child(ui::icon("check", 12., Theme::on_accent())) } else { mark.bg(Theme::accent_soft()).text_color(Theme::accent()).child(number.to_string()) };
    div().flex().items_start().w_full().gap(px(12.)).px(px(16.)).py(px(12.))
        .child(mark)
        .child(div().flex().flex_col().flex_1().min_w_0()
            .child(div().flex().items_center().w_full().gap(px(24.))
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(2.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .child(div().text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(body)))
                .children(control.map(|control| div().flex().flex_none().child(control))))
            .children(under))
        .into_any_element()
}
