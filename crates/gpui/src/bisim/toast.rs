//! How a system notification looks beyond its title, text and buttons: a
//! picture beside the text and whether it stays on screen. GPUI's
//! `SystemNotification` has neither, and GPUI Kit builds one with a whole
//! literal, so a field there would change upstream's type and every app
//! that builds one. The look travels beside it instead, as a key-down's
//! physical key does (`keys`): the app shows a notification inside
//! [`with_look`], and the platform reads [`current`] while it builds the
//! notification (on Windows, `gpui_windows::bisim::toast`). Other platforms
//! ignore it; GPUI's own `SystemNotification`, `show_system_notification`
//! and the test platform stay as they are.

use std::cell::RefCell;
use std::path::PathBuf;

/// What a notification shown inside [`with_look`] looks like.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastLook {
    /// A picture on this machine's disk, drawn beside the text (on Windows
    /// in the app logo's place).
    pub picture: Option<PathBuf>,
    /// The picture cut to a circle.
    pub round: bool,
    /// On screen until it is acted on or taken back (the web's
    /// `requireInteraction`), not for the system's short time.
    pub stays: bool,
}

thread_local! {
    static LOOK: RefCell<Option<ToastLook>> = const { RefCell::new(None) };
}

/// Runs `show`, which shows a system notification, with `look` for it; what
/// was there before is put back afterwards, also when `show` panics.
pub fn with_look<R>(look: ToastLook, show: impl FnOnce() -> R) -> R {
    struct Restore(Option<ToastLook>);
    impl Drop for Restore {
        fn drop(&mut self) {
            LOOK.set(self.0.take());
        }
    }
    let _restore = Restore(LOOK.replace(Some(look)));
    show()
}

/// The look of the notification being shown now, if one was given. For
/// platform crates.
#[doc(hidden)]
pub fn current() -> Option<ToastLook> {
    LOOK.with_borrow(Clone::clone)
}
