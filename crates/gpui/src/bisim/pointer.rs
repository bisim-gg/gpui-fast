//! The pointer leaving a window, as the platforms other than Windows already
//! report it (`MouseExited`), and an app whose pointer is posted.
//!
//! `gpui_windows` heard `WM_MOUSELEAVE` and only marked the window not
//! hovered: no `MouseExited`, so the frame was still hit tested at the last
//! point the pointer was seen, and what was lit there under the pointer (a
//! row, a button, its tooltip) stayed lit after the pointer had gone. It now
//! sends one when the real cursor is off the window
//! (`gpui_windows::bisim::pointer`): a leave Windows sends as the pointer
//! moves between the window's client area and its own title bar (a
//! non-client area to Windows) is not one.
//!
//! A tooltip ends on it too ([`crate::bisim::tooltip::end_on_exit`]):
//! upstream ends one only on a mouse move off its element, and checks it at
//! paint against the last point the pointer was seen, which `MouseExited`
//! leaves as it was.
//!
//! A test driver works a window kept off the screen with posted messages,
//! the real cursor never over it. Windows then answers every posted move
//! with a leave of its own at once (it tracks the real cursor), so every
//! hover would end as it began. [`set_posted_input`] tells the platform
//! that the pointer is posted: it arms no tracking, and the only leave is
//! one the driver posts.

use std::sync::atomic::{AtomicBool, Ordering};

static POSTED: AtomicBool = AtomicBool::new(false);

/// Tells the platform that this process's pointer input is posted to its
/// windows (a test driver's, the windows kept off the screen), not the real
/// pointer's: Windows arms no tracking of the real cursor, which would
/// answer each posted move with a leave, and a posted `WM_MOUSELEAVE` is
/// the pointer leaving. Off by default; only Windows reads it.
pub fn set_posted_input(posted: bool) {
    POSTED.store(posted, Ordering::Relaxed);
}

/// Whether [`set_posted_input`] is on. For platform crates.
#[doc(hidden)]
pub fn posted_input() -> bool {
    POSTED.load(Ordering::Relaxed)
}
