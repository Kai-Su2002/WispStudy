//! The window beside the programs that write to its libraries from outside: `wisp`, `wisp mcp`, and the extensions
//! that go through them (`docs/EXTENSIONS.md`). Coming back to the window takes up what they wrote to the library on
//! show, and the app says where its `wisp` is in a file beside the settings (`extension::discovery_file`).
//!
//! A library left at work (`Workspace::parked`) is not looked at: it is read anew when it is opened again.

use crate::app::Workspace;
use gpui::*;
use wisp_core::extension::{self, Discovery};

impl Workspace {
    pub(crate) fn watch_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        announce_wisp();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() { this.catch_up_outside(cx) }
            // Back from the system's own settings, maybe with another default there.
            if window.is_window_active() && this.settings_view.is_some() { this.read_default_reader(cx) }
            // Back from the terminal or the browser the steps of a plugin lead to.
            if window.is_window_active() { this.ask_bridge(cx) }
            // Or from the editor a plugin's manifest was changed in.
            if window.is_window_active() { this.reload_plugins(cx) }
        })
        .detach();
    }

    /// Read the library on show again if another process committed to it since it was last read. Asking costs a read of
    /// the database's header, once each time the window comes to the front; nothing written meanwhile, nothing is done.
    pub(crate) fn catch_up_outside(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        // A library that cannot be asked will say why at its next change.
        let Ok(now) = lib.store.data_version() else { return };
        if now != lib.seen_version { self.change(cx, |_| Ok(())); }
    }
}

/// Write the discovery file for extensions: the `wisp` beside this program (none named when there is none), and the
/// versions. Off the main thread: nothing waits for it, and a file that cannot be written only leaves extensions to
/// look for `wisp` themselves.
fn announce_wisp() {
    std::thread::spawn(|| {
        // As the system gives it: resolved on macOS and Linux, and on Windows without the `\\?\` a canonical path would have.
        let wisp = std::env::current_exe().ok().and_then(|exe| extension::wisp_beside(&exe));
        let found = Discovery { wisp, app_version: env!("CARGO_PKG_VERSION").into(), contract: extension::CONTRACT };
        if let Err(err) = extension::announce(&extension::discovery_file(), &found) { eprintln!("{}: {err}", extension::discovery_file().display()) }
    });
}
