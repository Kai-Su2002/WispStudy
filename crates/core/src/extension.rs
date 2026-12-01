//! What a program outside the window (an extension, `docs/EXTENSIONS.md`) may count on: the version of the contract
//! `wisp` keeps with it, and the file beside the settings that says where `wisp` is. The contract is what that page
//! lists: this file, `wisp version`, `list_libraries` and the tools of `tools::OUTSIDE`, as `wisp` and `wisp mcp`
//! serve them. Within one version their parameters and their results only grow: nothing in them changes its meaning
//! or goes away. A change that would break a caller is the next version. The other tools are usable, not promised.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The version of the contract: what `wisp version` says, and MCP's `initialize` in `serverInfo.contract`.
pub const CONTRACT: u32 = 1;

/// The file the app writes beside `settings.json` when it starts.
pub const DISCOVERY_FILE: &str = "cli.json";

pub fn discovery_file() -> PathBuf {
    crate::settings::settings_file().with_file_name(DISCOVERY_FILE)
}

/// What the discovery file says: where `wisp` is (none when the app found none beside itself), and the versions of
/// the app that wrote it and of its contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub wisp: Option<PathBuf>,
    pub app_version: String,
    pub contract: u32,
}

/// `wisp version`'s answer, for the build whose version is `app`.
pub fn version(app: &str) -> Value {
    json!({"appVersion": app, "contract": CONTRACT})
}

/// The `wisp` command beside the app's own program (`exe`), where every package puts it: `Contents/MacOS/` in the
/// macOS bundle, the folder of `WispStudy.exe` on Windows (the installer's and the zip's alike), the unpacked folder
/// on Linux, `target/<profile>/` in a build. None when it is not there: a path that leads nowhere is not handed on.
pub fn wisp_beside(exe: &Path) -> Option<PathBuf> {
    let path = exe.parent()?.join(format!("wisp{}", std::env::consts::EXE_SUFFIX));
    path.is_file().then_some(path)
}

/// Write `discovery` to `path`, whole, unless it already says the same; whether it was written.
pub fn announce(path: &Path, discovery: &Discovery) -> std::io::Result<bool> {
    let kept = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Discovery>(&bytes).ok());
    if kept.as_ref() == Some(discovery) { return Ok(false) }
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)? }
    let mut text = serde_json::to_string_pretty(discovery)?;
    text.push('\n');
    // Beside it first, so that a reader never sees half of it.
    let partial = path.with_extension(format!("{}.tmp", crate::model::new_id("T")));
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path).inspect_err(|_| { let _ = std::fs::remove_file(&partial); })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discovery_file_names_only_a_wisp_that_is_there() {
        let dir = std::env::temp_dir().join(format!("wisp-extension-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("wisp_study{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(wisp_beside(&exe), None);
        let wisp = dir.join(format!("wisp{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&wisp, b"").unwrap();
        assert_eq!(wisp_beside(&exe), Some(wisp.clone()));
        // Written once; the same again is left alone; another version is written over it.
        let file = dir.join("settings").join(DISCOVERY_FILE);
        let found = Discovery { wisp: wisp_beside(&exe), app_version: "1.2.3".into(), contract: CONTRACT };
        assert!(announce(&file, &found).unwrap());
        assert!(!announce(&file, &found).unwrap());
        let read: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(read, json!({"wisp": wisp, "appVersion": "1.2.3", "contract": CONTRACT}));
        let missing = Discovery { wisp: None, ..found };
        assert!(announce(&file, &missing).unwrap());
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["wisp"], Value::Null);
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        assert_eq!(version("0.26.0"), json!({"appVersion": "0.26.0", "contract": 1}));
        std::fs::remove_dir_all(dir).ok();
    }
}
