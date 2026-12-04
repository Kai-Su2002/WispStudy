//! App Nap, held off while the app is at something. macOS puts an app to rest some twenty seconds after the last of
//! its windows is covered or hidden: every thread goes to the lowest priority, so on a busy Mac it hardly runs, and its
//! timers come late. That is right for a window left open with nothing going on, and wrong for one put behind others
//! while its run goes through a library. So while something does go on (`Library::under_way`, in the library on show and
//! in those left at work) the app tells the system that it is at work for the person, and stops saying so when nothing is.
//!
//! The Mac still goes to sleep when it is left alone: what is asked for is `UserInitiatedAllowingIdleSystemSleep`.
//! `LatencyCritical` on top of it would have the threads at the priority of a window in front: not asked for, since
//! what the person does in that window goes first.
//! On other systems there is no such rest, and nothing is done.

use crate::app::{Library, Workspace};
use gpui::Context;

/// What is said to the system while something goes on; nothing while this is empty. Dropped, it is no longer said.
#[derive(Default)]
pub(crate) struct Nap(Option<imp::Activity>);

impl Nap {
    fn hold_off(&mut self, at_work: bool) {
        if at_work != self.0.is_some() { self.0 = at_work.then(imp::Activity::begin) }
    }
}

/// Do `work` with App Nap held off: what a thread of its own does for another program (`mcp_server.rs`), which no
/// `notify` tells of.
pub(crate) fn awake(work: &mut dyn FnMut()) {
    let _at_work = imp::Activity::begin();
    work()
}

impl Library {
    /// Whether something goes on by itself here that the person may be waiting for with another window in front: a run
    /// (`works.rs`), a conversation that answers (one that waits for a yes does not) or, in the library on show, files
    /// being taken in, which end with the library being left.
    fn under_way(&self, on_show: bool) -> bool {
        self.talks().any(|(_, chat)| chat.busy && chat.pending.is_none())
            || self.picturing.as_ref().is_some_and(|lk| lk.working())
            || (on_show && (self.import.as_ref().is_some_and(|run| run.running()) || self.zotero.as_ref().is_some_and(|run| run.running)))
            || self.works().iter().any(|work| work.running)
    }
}

impl Workspace {
    /// From now on App Nap is held off while something goes on. Looked at with every `notify` and not while drawing:
    /// a covered window is not drawn, and that is when it matters. A run that began, went on or ended has notified.
    pub(crate) fn watch_nap(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "macos") { return }
        cx.observe_self(|this, _| {
            let at_work = this.lib.as_ref().is_some_and(|lib| lib.under_way(true)) || this.parked.iter().any(|lib| lib.under_way(false));
            this.nap.hold_off(at_work);
        })
        .detach();
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

    pub struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

    impl Activity {
        pub fn begin() -> Activity {
            // The reason is read in the system's diagnostics, never by the person.
            Activity(NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &NSString::from_str("Work the person started is going on")))
        }
    }

    impl Drop for Activity {
        fn drop(&mut self) {
            // SAFETY: the token is the one `beginActivityWithOptions:reason:` gave, ended this once.
            unsafe { NSProcessInfo::processInfo().endActivity(&self.0) }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub struct Activity;

    impl Activity {
        pub fn begin() -> Activity {
            Activity
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::Nap;

    #[test]
    fn it_is_said_once_and_taken_back() {
        let mut nap = Nap::default();
        for at_work in [false, true, true, false, false, true] {
            nap.hold_off(at_work);
            assert_eq!(nap.0.is_some(), at_work);
        }
    }
}
