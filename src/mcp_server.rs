//! MCP 服务 (设置 › 通用): the window serves its libraries to the AI clients on this computer, over HTTP on a port of its
//! own (`wisp_net::mcp_serve`), from when the person starts it, or from the app's start on, until it is stopped or the
//! app quits. The tools are those of `wisp mcp`, which a client runs by itself and which needs none of this; not to be
//! confused with 设置 › 自定义 › MCP, the servers of others this app's assistant calls.

use crate::app::{Cmd, Workspace};
use crate::i18n::{t, tc};
use crate::settings::{button, field_of, group, note, row, row_said, switch};
use crate::theme::Theme;
use gpui::*;
use std::path::Path;
use std::sync::Arc;
use wisp_core::mcp;
use wisp_net::mcp_serve::{self, Running};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Start,
    Stop,
    /// 随 Wisp Study 启动: from the next start of the app on; what runs or does not run now stays as it is.
    ToggleAutostart,
    /// What a client's settings are given, onto the clipboard.
    CopyConfig,
}

/// The server, if it runs, and why it did not start when last asked.
#[derive(Default)]
pub(crate) struct Served {
    running: Option<Running>,
    failed: Option<String>,
}

impl Served {
    /// The data folder is another one now.
    pub(crate) fn follow(&self, root: &Path) {
        if let Some(running) = &self.running { running.set_root(root) }
    }
}

/// The port typed, if it is one a program may take without being the system's.
fn port_of(typed: &str) -> Option<u16> {
    typed.trim().parse().ok().filter(|port| *port >= 1024)
}

impl Workspace {
    pub(crate) fn run_mcp(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Start => self.mcp_start(cx),
            Do::Stop => self.mcp.running = None,
            Do::ToggleAutostart => {
                self.settings.mcp_autostart = !self.settings.mcp_autostart;
                self.save_settings(cx);
            }
            Do::CopyConfig => {
                let Some(running) = &self.mcp.running else { return };
                cx.write_to_clipboard(ClipboardItem::new_string(mcp::client_config(&running.url(), &self.settings.mcp_token)));
                self.say(t("已复制。粘贴到 AI 客户端的 MCP 配置里；其中的令牌不要给别人。"), cx);
            }
        }
        cx.notify();
    }

    /// Start it, with a token made the first time. One that cannot start says so over the window too: at the app's
    /// start the page that says it is not on show.
    pub(crate) fn mcp_start(&mut self, cx: &mut Context<Self>) {
        if self.mcp.running.is_some() { return }
        if self.settings.mcp_token.is_empty() {
            match mcp::new_token() {
                Ok(token) => self.settings.mcp_token = token,
                Err(why) => return self.fail(why, cx),
            }
            self.save_settings(cx);
        }
        let port = self.settings.mcp_port;
        match mcp_serve::start(port, &self.settings.mcp_token, &self.root, Arc::new(crate::nap::awake)) {
            Ok(running) => (self.mcp.running, self.mcp.failed) = (Some(running), None),
            Err(err) => {
                let why = if err.kind() == std::io::ErrorKind::AddrInUse { tf!("端口 {port} 已被别的程序占用，请换一个端口。", "Port {port} is in use by another program; choose another port.") } else { tf!("无法使用端口 {port}：{err}", "Cannot use port {port}: {err}") };
                self.fail(tf!("MCP 服务没有启动：{why}", "The MCP server did not start: {why}"), cx);
                self.mcp.failed = Some(why);
            }
        }
        cx.notify();
    }

    /// A port that can be one is kept as it is typed; the server takes it at its next start.
    pub(crate) fn mcp_port_typed(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.settings_view else { return };
        cx.notify();
        let Some(port) = port_of(view.mcp_port.read(cx).text()).filter(|port| *port != self.settings.mcp_port) else { return };
        self.settings.mcp_port = port;
        // What was wrong was wrong with the other port.
        self.mcp.failed = None;
        self.save_settings(cx);
    }

    pub(crate) fn mcp_group(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.settings_view.as_ref()?;
        let (said, controls) = match &self.mcp.running {
            Some(running) => (
                (tf!("正在运行：{}", "Running: {}", running.url()), Theme::success()),
                vec![button("mcp-copy", t("复制配置")).on_click(self.on(Cmd::Mcp(Do::CopyConfig), cx)), button("mcp-stop", t("停止")).on_click(self.on(Cmd::Mcp(Do::Stop), cx))],
            ),
            None => (
                match &self.mcp.failed {
                    Some(why) => (why.clone(), Theme::danger()),
                    None => (t("没有运行。启动后，这台电脑上的 AI 客户端可以读写这里的文献库。").to_string(), Theme::text_tertiary()),
                },
                vec![button("mcp-start", tc("mcp.start", "启动")).on_click(self.on(Cmd::Mcp(Do::Start), cx))],
            ),
        };
        let wrong = port_of(view.mcp_port.read(cx).text()).is_none();
        let port = if wrong {
            Some((t("请填 1024 到 65535 之间的数字。").into(), Theme::danger()))
        } else if self.mcp.running.as_ref().is_some_and(|running| running.port() != self.settings.mcp_port) {
            Some((t("停止后再启动才会换到这个端口，客户端里的配置也要重新复制。").into(), Theme::text_tertiary()))
        } else {
            None
        };
        let rows = vec![
            row_said(t("本机 MCP 服务"), Some((said.0.into(), said.1)), div().flex().items_center().gap(px(8.)).children(controls)).into_any_element(),
            row(t("随 Wisp Study 启动"), Some(t("打开应用时自动启动这个服务。").into()), switch("mcp-autostart", self.settings.mcp_autostart).on_click(self.on(Cmd::Mcp(Do::ToggleAutostart), cx))).into_any_element(),
            row_said(t("端口"), port, field_of(&view.mcp_port, 96., wrong, window, cx)).into_any_element(),
        ];
        Some(group(Some(t("MCP 服务")), rows).child(note(t("只接受这台电脑上带着令牌的请求，令牌在复制的配置里。退出应用后服务随之停止。"))))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::port_of;

    #[test]
    fn a_port_is_one_a_program_may_take() {
        assert_eq!([" 4878 ", "1024", "65535"].map(port_of), [Some(4878), Some(1024), Some(65535)]);
        assert_eq!(["", "80", "65536", "48x", "-1"].map(port_of), [None; 5]);
    }
}
