//! 默认 PDF 阅读器 (设置 › 通用, #514): which app the system opens PDFs with, and this one in its place when the person
//! asks. Installing never does it: the package says the app can read PDFs, no more (`LSHandlerRank` `Alternate` in
//! `scripts/package-macos.sh`, the ProgID in `scripts/wisp-study.iss`).
//!
//! macOS lets an app ask for it (`NSWorkspace` since 12, LaunchServices before), and may ask the person in turn; the
//! app asked for is a bundle, so a binary run by itself cannot. Windows lets only the person choose, in its own settings:
//! the button opens them, at this app where the system knows it (`RegisteredApplications`, which the setup writes).

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::settings::{button, row};
use gpui::*;
use std::path::{Path, PathBuf};

/// Whether the settings have a row for it.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// What the system opens PDFs with, as far as it says, and whether that can be changed from here.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Reader {
    Ours,
    /// Another app, by name; empty where the system does not say which.
    Other(String),
    /// This is no installed app: a binary run by itself, or on Windows a copy no setup made known to the system.
    NotInstalled,
    /// It is run from its disk image: the system would be told of a place that goes away.
    OnImage,
}

impl Workspace {
    /// Ask the system what it opens PDFs with, off the main thread: when the settings are opened, and when the window comes
    /// back while they are (the person was in the system's own).
    pub(crate) fn read_default_reader(&mut self, cx: &mut Context<Self>) {
        if !SUPPORTED { return }
        let work = cx.background_executor().spawn(async { imp::current() });
        cx.spawn(async move |this, cx| {
            let reader = work.await;
            this.update(cx, |this, cx| {
                this.default_reader = Some(reader);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 设为默认 (macOS), 打开系统设置… (Windows).
    pub(crate) fn become_default_reader(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            let (done, answer) = async_channel::bounded(1);
            // The system asks the person where it sees fit, and answers after that.
            imp::become_default(imp::PDF, move |result| { done.try_send(result).ok(); });
            cx.spawn(async move |this, cx| {
                let Ok(result) = answer.recv().await else { return };
                this.update(cx, |this, cx| {
                    if let Err(why) = result { this.fail(tf!("没有设成默认：{why}", "The default was not changed: {why}"), cx) }
                    this.read_default_reader(cx);
                })
                .ok();
            })
            .detach();
        }
        #[cfg(target_os = "windows")]
        cx.open_url(imp::SETTINGS);
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = cx;
    }

    /// The debug step `defaultfor:<content type>` (`dev.rs`): what 设为默认 asks of the system, for a kind of file nobody
    /// has, from a throwaway bundle that declares it. The person's own default for PDFs is not for a test to change.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    pub(crate) fn default_for_step(kind: &str) {
        eprintln!("defaultfor: {:?}", imp::current());
        if !kind.is_empty() && kind != imp::PDF { imp::become_default(kind, |result| eprintln!("defaultfor: {result:?}")) }
    }

    /// 用系统应用打开, of a PDF while this app is the system's: the file would come straight back here.
    pub(crate) fn open_elsewhere(&self, path: &Path, cx: &mut Context<Self>) {
        if !SUPPORTED || !crate::open_file::is_pdf(path) { return cx.open_with_system(path) }
        let path = path.to_path_buf();
        let asked = path.clone();
        let work = cx.background_executor().spawn(async move { imp::current() == Reader::Ours && imp::open_with_another(&asked) });
        cx.spawn(async move |this, cx| {
            if !work.await { this.update(cx, |_, cx| cx.open_with_system(&path)).ok(); }
        })
        .detach();
    }

    /// The row of 设置 › 通用: what the system opens PDFs with now, and the button that changes it.
    pub(crate) fn default_reader_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let windows = cfg!(target_os = "windows");
        let said: SharedString = match &self.default_reader {
            None => "".into(),
            Some(Reader::Ours) => if windows { t("现在是 Wisp Study。要换回别的，在系统的「默认应用」里改。").into() } else { t("现在是 Wisp Study。要换回别的，在访达里用 PDF 的「显示简介 › 打开方式 › 全部更改」。").into() },
            Some(Reader::Other(_)) if windows => t("Windows 只让你自己来选：点开系统的「默认应用」，把 .pdf 换成 Wisp Study。").into(),
            Some(Reader::Other(name)) if name.is_empty() => t("设为默认后，双击 PDF 就在 Wisp Study 里打开。").into(),
            Some(Reader::Other(name)) => tf!("现在是「{name}」。设为默认后，双击 PDF 就在 Wisp Study 里打开。", "Now “{name}”. Once it is the default, a double click on a PDF opens it in Wisp Study.").into(),
            Some(Reader::NotInstalled) => if windows { t("系统还不认识这一份 Wisp Study：用安装程序（setup）装一次，这里就能设。").into() } else { t("这次是直接运行的程序，不是安装好的应用，设不了。").into() },
            Some(Reader::OnImage) => t("先把 Wisp Study 拖进「应用程序」，从那里打开再设。").into(),
        };
        let control = match &self.default_reader {
            Some(Reader::Other(_)) => button("default-reader", if windows { t("打开系统设置…") } else { t("设为默认") }).on_click(self.on(Cmd::BecomeDefaultReader, cx)).into_any_element(),
            // Nothing to press: what stands in the way, or that there is nothing to do, is said.
            _ => div().into_any_element(),
        };
        row(t("默认 PDF 阅读器"), Some(said), control).into_any_element()
    }
}

/// The `.app` a binary at `exe` runs in, and whether it is where it stays: not on its disk image, nor where the system
/// puts an app it does not trust yet (App Translocation).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bundle_of(exe: &Path) -> Option<(PathBuf, bool)> {
    let bundle = exe.parent()?.parent()?.parent()?;
    if bundle.extension()? != "app" || !exe.parent()?.ends_with("Contents/MacOS") { return None }
    let stays = !bundle.starts_with("/Volumes") && !bundle.components().any(|part| part.as_os_str() == "AppTranslocation");
    Some((bundle.to_path_buf(), stays))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Reader, bundle_of};
    use crate::i18n::t;
    use block2::RcBlock;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSBundle, NSError, NSFileManager, NSString, NSURL};
    use std::path::Path;

    pub const PDF: &str = "com.adobe.pdf";
    /// Whatever it does with the file: what a double click goes by. (Asked for viewers alone, the system names 图书 where
    /// 预览 opens the file.)
    const ALL_ROLES: u32 = u32::MAX;

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        /// The URL is the caller's; null when no app opens the kind. A `CFURLRef` is an `NSURL`, a `CFStringRef` an `NSString`.
        fn LSCopyDefaultApplicationURLForContentType(kind: *const NSString, roles: u32, error: *mut *mut NSError) -> *mut NSURL;
        fn LSSetDefaultRoleHandlerForContentType(kind: *const NSString, roles: u32, bundle: *const NSString) -> i32;
    }

    pub fn current() -> Reader {
        autoreleasepool(|_| {
            let Some(own) = NSBundle::mainBundle().bundleIdentifier() else { return Reader::NotInstalled };
            match std::env::current_exe().ok().as_deref().and_then(bundle_of) {
                None => return Reader::NotInstalled,
                Some((_, false)) => return Reader::OnImage,
                Some((_, true)) => {}
            }
            // SAFETY: both arguments are what the function takes, and the URL it gives is owned by this call.
            let found = unsafe { Retained::from_raw(LSCopyDefaultApplicationURLForContentType(&*NSString::from_str(PDF), ALL_ROLES, std::ptr::null_mut())) };
            let Some(path) = found.and_then(|url| url.path()) else { return Reader::Other(String::new()) };
            if NSBundle::bundleWithPath(&path).and_then(|bundle| bundle.bundleIdentifier()).is_some_and(|id| id == own) { return Reader::Ours }
            // As Finder calls it, in the system's language (预览).
            let name = NSFileManager::defaultManager().displayNameAtPath(&path).to_string();
            Reader::Other(name.strip_suffix(".app").unwrap_or(&name).to_string())
        })
    }

    /// Make this bundle what files of `kind` open with. `done` hears how it went, on any thread: where the system asks the
    /// person first, after they answered.
    pub fn become_default(kind: &str, done: impl Fn(Result<(), String>) + Send + 'static) {
        let Some((bundle, true)) = std::env::current_exe().ok().as_deref().and_then(bundle_of) else { return done(Err(t("这次是直接运行的程序，不是安装好的应用，设不了。").into())) };
        autoreleasepool(|_| {
            let kind = NSString::from_str(kind);
            let workspace: Option<Retained<AnyObject>> = AnyClass::get(c"NSWorkspace").and_then(|class| unsafe { msg_send![class, sharedWorkspace] });
            let content: Option<Retained<AnyObject>> = AnyClass::get(c"UTType").and_then(|class| unsafe { msg_send![class, typeWithIdentifier: &*kind] });
            let set = sel!(setDefaultApplicationAtURL:toOpenContentType:completionHandler:);
            if let (Some(workspace), Some(content)) = (&workspace, &content) && unsafe { msg_send![&**workspace, respondsToSelector: set] } {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&bundle.to_string_lossy()));
                let heard = RcBlock::new(move |error: *mut NSError| {
                    // SAFETY: null, or an error that lives as long as the call.
                    done(match unsafe { error.as_ref() } { None => Ok(()), Some(error) => Err(error.localizedDescription().to_string()) })
                });
                // SAFETY: the method takes an app's URL, a UTType and a block of one error (macOS 12 and later, asked for above).
                let () = unsafe { msg_send![&**workspace, setDefaultApplicationAtURL: &*url, toOpenContentType: &**content, completionHandler: &*heard] };
                return;
            }
            // macOS 11.
            let Some(own) = NSBundle::mainBundle().bundleIdentifier() else { return done(Err(String::new())) };
            // SAFETY: two strings and a mask, as the function takes them.
            let status = unsafe { LSSetDefaultRoleHandlerForContentType(&*kind, ALL_ROLES, &*own) };
            done(if status == 0 { Ok(()) } else { Err(format!("LaunchServices {status}")) })
        })
    }

    /// The system's own viewer, which is always there.
    pub fn open_with_another(path: &Path) -> bool {
        std::process::Command::new("open").args(["-b", "com.apple.Preview"]).arg(path).status().is_ok_and(|status| status.success())
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::Reader;
    use std::os::windows::process::CommandExt;
    use std::path::Path;

    /// 默认应用 of the system's settings, at this app where Windows 11 knows the parameter; the name is the one the
    /// setup writes under `HKCU\Software\RegisteredApplications`.
    pub const SETTINGS: &str = "ms-settings:defaultapps?registeredAppUser=Wisp%20Study";

    /// `reg` is a console program: CREATE_NO_WINDOW keeps its window away.
    fn value(key: &str, name: &str) -> Option<String> {
        let output = std::process::Command::new("reg").args(["query", key, "/v", name]).creation_flags(0x0800_0000).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub fn current() -> Reader {
        let chosen = value(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice", "ProgId").unwrap_or_default();
        // The setup's own kind, or the app picked by itself under 打开方式.
        if ["WispStudy.pdf", r"Applications\WispStudy.exe"].iter().any(|ours| chosen.contains(ours)) { return Reader::Ours }
        if value(r"HKCU\Software\RegisteredApplications", "Wisp Study").is_none() { return Reader::NotInstalled }
        Reader::Other(String::new())
    }

    /// The system's 打开方式 for the file: which other app reads PDFs here is not known.
    pub fn open_with_another(path: &Path) -> bool {
        std::process::Command::new("rundll32").arg("shell32.dll,OpenAs_RunDLL").arg(path).spawn().is_ok()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::Reader;
    use std::path::Path;

    pub fn current() -> Reader {
        Reader::NotInstalled
    }

    pub fn open_with_another(_: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::bundle_of;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_app_a_binary_runs_in() {
        let of = |exe: &str| bundle_of(Path::new(exe));
        assert_eq!(of("/Applications/Wisp Study.app/Contents/MacOS/wisp_study"), Some((PathBuf::from("/Applications/Wisp Study.app"), true)));
        assert_eq!(of("/Volumes/Wisp Study/Wisp Study.app/Contents/MacOS/wisp_study").map(|(_, stays)| stays), Some(false));
        assert_eq!(of("/private/var/folders/x/T/AppTranslocation/Y/d/Wisp Study.app/Contents/MacOS/wisp_study").map(|(_, stays)| stays), Some(false));
        assert_eq!(of("/Users/a/wisp/target/debug/wisp_study"), None);
    }
}
