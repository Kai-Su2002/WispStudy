//! 设置 › 自定义 › 插件: programs beside Wisp Study that work with its libraries through `wisp` (`docs/EXTENSIONS.md`
//! calls them extensions). They are other people's: nothing is downloaded or run from here. A plugin is a row of the
//! list, and a page of its own with the steps that set it up in their order, each with the place it leads to.
//!
//! A new one is a variant of `Plugin`, what its row says, and its page.
//!
//! Wisp Bridge (`wisp_core::bridge`) sends what a browser is signed in to into a library. Its receiver is asked whether
//! it runs when 插件 is opened and when the window comes back to it (the person was in a terminal or a browser), so a
//! step done shows by itself.

use crate::app::{Cmd, Workspace};
use crate::custom::{Do, Tab};
use crate::i18n::t;
use crate::settings::{SettingsPage, button, group, note};
use crate::settings_find::marked;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::bridge::{self, Receiver};
use wisp_core::update;

/// The plugins the list has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plugin {
    Bridge,
}

impl Plugin {
    const ALL: [Plugin; 1] = [Plugin::Bridge];

    fn name(self) -> &'static str {
        match self { Plugin::Bridge => "Wisp Bridge" }
    }

    /// What it is for, on one line.
    fn about(self) -> &'static str {
        match self { Plugin::Bridge => t("在期刊页面上点一下，把正文 PDF、补充表格和同行评议文件送进文献库") }
    }

    fn icon(self) -> Div {
        let name = match self { Plugin::Bridge => "globe" };
        div().flex().flex_none().items_center().justify_center().size(px(38.)).rounded(px(10.)).bg(Theme::accent_soft()).child(ui::icon(name, 20., Theme::accent()))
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
    pub(crate) fn show_plugin(&mut self, plugin: Option<Plugin>, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else { return };
        view.plugin = plugin;
        view.reset_scroll();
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

    /// How a plugin stands, in a word or two for its row.
    fn plugin_standing(&self, plugin: Plugin) -> (&'static str, Hsla) {
        let Plugin::Bridge = plugin;
        match self.settings_view.as_ref().and_then(|view| view.bridge.receiver.as_ref()) {
            None => ("", Theme::text_tertiary()),
            // Not installed, or installed and not started: from here they look the same.
            Some(Receiver::Absent) => (t("未运行"), Theme::text_tertiary()),
            Some(Receiver::Ready { .. }) => (t("正在运行"), Theme::success()),
            Some(Receiver::Cut { .. } | Receiver::Stranger) => (t("有问题"), Theme::danger()),
        }
    }

    pub(crate) fn plugins_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.settings_view.as_ref().and_then(|view| view.plugin) {
            Some(Plugin::Bridge) => return self.bridge_page(cx),
            None => {}
        }
        let plugins = Plugin::ALL.into_iter().map(|plugin| {
            let (standing, color) = self.plugin_standing(plugin);
            marked(div(), plugin.name()).flex().w_full()
                .child(div().id(("plugin", plugin as usize)).flex().items_center().w_full().gap(px(14.)).p(px(18.))
                    .cursor_pointer().hover(|s| s.bg(Theme::hover()))
                    .on_click(self.on(Cmd::Custom(Do::SelectPlugin(plugin)), cx))
                    .child(plugin.icon())
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(3.))
                        .child(div().font_weight(FontWeight::MEDIUM).child(plugin.name()))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).truncate().child(plugin.about())))
                    .child(div().flex_none().text_size(text_px(12.)).text_color(color).child(standing))
                    .child(ui::icon("chevron-right", 16., Theme::text_tertiary())))
                .into_any_element()
        }).collect();
        div().flex().flex_col().flex_none().w_full().gap(px(18.))
            .child(div().flex().flex_wrap().items_center().gap(px(8.))
                .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(tf!("插件 ({})", "Plugins ({})", Plugin::ALL.len())))
                .child(ui::secondary_button("plugin-write", t("写一个插件")).on_click(self.on(Cmd::OpenUrl(format!("{}/blob/main/docs/EXTENSIONS.md", update::PROJECT_URL)), cx))))
            .child(group(None, plugins))
            .child(note(t("插件是 Wisp Study 之外的独立程序，由各自的作者编写和维护，通过 wisp 命令读写文献库。点击插件查看怎么安装。")))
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
            .child(div().flex().items_center().gap(px(14.)).child(Plugin::Bridge.icon())
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.))
                    .child(div().text_size(text_px(22.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).child(Plugin::Bridge.name()))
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
