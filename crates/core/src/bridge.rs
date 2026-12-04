//! Wisp Bridge (https://github.com/jarxunlai/wisp-bridge), the extension that sends what a browser is signed in to
//! into a library: a script in the browser, and a small program on this computer that takes the files (the receiver).
//! It is somebody else's program. What is here is what 设置 › 自定义 › 插件 needs to help set it up: its addresses,
//! the commands that start it, and how it answers when asked whether it runs. How it writes is `docs/EXTENSIONS.md`.

use serde_json::Value;

pub const HOMEPAGE: &str = "https://github.com/jarxunlai/wisp-bridge";
pub const RELEASES: &str = "https://github.com/jarxunlai/wisp-bridge/releases/latest";
pub const TAMPERMONKEY: &str = "https://www.tampermonkey.net/";

/// Where the receiver listens unless it is told otherwise; the script in the browser asks there too.
pub const RECEIVER: &str = "http://127.0.0.1:19421";
/// The script, served by the receiver itself: the browser's Tampermonkey offers to install what is opened there.
pub const SCRIPT: &str = "http://127.0.0.1:19421/wisp-study-bridge.user.js";
/// What the receiver wants to see on a request, so that a web page cannot ask it.
pub const HEADER: (&str, &str) = ("X-Wisp-Bridge", "wisp-local-v1");

/// What sets the receiver up, as typed into a terminal. Its releases hold a program for Windows alone, with a script
/// that has it start with the system; elsewhere it is built, and started again by hand after the computer was off.
pub const fn commands(windows: bool) -> &'static str {
    if windows {
        "powershell -ExecutionPolicy Bypass -File .\\install-autostart.ps1"
    } else {
        "git clone https://github.com/jarxunlai/wisp-bridge.git ~/.wisp-bridge\ncd ~/.wisp-bridge && cargo build --release --locked\nnohup ~/.wisp-bridge/target/release/wisp_bridge --quiet >/dev/null 2>&1 &"
    }
}

/// How the receiver stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receiver {
    /// Nothing answers at its address.
    Absent,
    /// It runs and reaches the libraries, through the `wisp` of this version of the app (empty when it does not say).
    Ready { version: String, wisp: String },
    /// It runs, but does not reach the libraries: why, in its words.
    Cut { version: String, why: String },
    /// Something else answers at its address.
    Stranger,
}

impl Receiver {
    /// Whether it is there to hand out the script.
    pub fn runs(&self) -> bool {
        matches!(self, Receiver::Ready { .. } | Receiver::Cut { .. })
    }
}

/// What the answer to `GET /status` says. The receiver names its version in every answer, the failed ones too.
pub fn read_status(body: &str) -> Receiver {
    let said: Value = serde_json::from_str(body).unwrap_or_default();
    let text = |key: &str| said[key].as_str().unwrap_or_default().trim().to_string();
    let version = text("bridgeVersion");
    if version.is_empty() { return Receiver::Stranger }
    if said["ok"] == true { Receiver::Ready { version, wisp: text("wispVersion") } } else { Receiver::Cut { version, why: text("error") } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_receiver_says_how_it_stands() {
        // As Wisp Bridge 0.4.1 answers.
        let ready = read_status(r#"{"ok": true, "bridgeVersion": "0.4.1", "wispVersion": "0.27.0", "contract": 1, "libraries": []}"#);
        assert_eq!(ready, Receiver::Ready { version: "0.4.1".into(), wisp: "0.27.0".into() });
        let cut = read_status(r#"{"ok": false, "bridgeOnline": true, "bridgeVersion": "0.4.1", "error": "没有找到 wisp"}"#);
        assert_eq!(cut, Receiver::Cut { version: "0.4.1".into(), why: "没有找到 wisp".into() });
        assert!(ready.runs() && cut.runs());
        // A `wisp` that names no version is still reached.
        assert_eq!(read_status(r#"{"ok": true, "bridgeVersion": "0.4.1", "wispVersion": null}"#), Receiver::Ready { version: "0.4.1".into(), wisp: String::new() });
    }

    #[test]
    fn another_program_at_its_address_is_not_taken_for_it() {
        for body in ["", "<html>Welcome</html>", "{\"ok\": true}", "[]"] { assert_eq!(read_status(body), Receiver::Stranger, "{body}") }
        assert!(!Receiver::Stranger.runs() && !Receiver::Absent.runs());
    }

    #[test]
    fn the_script_is_the_receivers() {
        assert!(SCRIPT.starts_with(RECEIVER));
        assert_eq!(commands(true).lines().count(), 1);
    }
}
