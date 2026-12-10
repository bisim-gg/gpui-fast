//! The pointer leaving a window, as `MouseExited` (`gpui::bisim_pointer`).
//!
//! Windows says the pointer left with `WM_MOUSELEAVE` (the client area) or
//! `WM_NCMOUSELEAVE` (the non-client area, the title bar among it), once
//! `TrackMouseEvent` armed it. Upstream only marked the window not hovered,
//! so the frame was still hit tested where the pointer was last seen. A leave
//! now ends in a `MouseExited` when the real cursor is off the window: not
//! when it moved between the client area and the title bar (each sends the
//! other's leave while the cursor stays on the window), nor onto a child of
//! the window, nor while the window holds the mouse capture (a button
//! pressed in it and still down): a drag that goes past the window's edge
//! keeps going, as GPUI Kit ends a text selection, an input's drag and a
//! resize on `MouseExited`.
//!
//! Under `gpui::bisim_pointer::set_posted_input` the pointer is a test
//! driver's posted messages to a window kept off the screen: no tracking is
//! armed (Windows would answer each posted move with a leave of its own,
//! the real cursor being elsewhere), and a leave is the driver's own, so it
//! ends in a `MouseExited` as it is.

use gpui::{MouseButton, MouseExitEvent, NavigationDirection, PlatformInput, point, px};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, TME_QUERY, TRACKMOUSEEVENT_FLAGS, VIRTUAL_KEY, VK_LBUTTON,
            VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
        },
        WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, WindowFromPoint},
    },
};

use crate::WindowsWindowInner;

/// The flags `TrackMouseEvent` is called with, `flags` asked for: a query
/// alone, which arms nothing, while the pointer is posted.
pub(crate) fn tracking(flags: TRACKMOUSEEVENT_FLAGS) -> TRACKMOUSEEVENT_FLAGS {
    tracking_for(gpui::bisim_pointer::posted_input(), flags)
}

fn tracking_for(posted: bool, flags: TRACKMOUSEEVENT_FLAGS) -> TRACKMOUSEEVENT_FLAGS {
    if posted { TME_QUERY } else { flags }
}

/// Whether a leave Windows sent means the pointer left the window, the real
/// cursor being on the window (`Some(true)`), off it, or where it is not
/// known (`None`: the leave is taken at its word). Never while the window
/// holds the mouse capture (`captured`): a drag past its edge goes on, and
/// GPUI Kit ends a drag on `MouseExited`.
fn left(posted: bool, cursor_on_window: Option<bool>, captured: bool) -> bool {
    posted || (!captured && cursor_on_window != Some(true))
}

/// After upstream's handling of a leave (`handled`, its answer), sends
/// `MouseExited` to the window when the pointer left it.
pub(crate) fn leave(
    handled: Option<isize>,
    inner: &WindowsWindowInner,
    hwnd: HWND,
) -> Option<isize> {
    let captured = unsafe { GetCapture() } == hwnd;
    if !left(
        gpui::bisim_pointer::posted_input(),
        cursor_on(hwnd),
        captured,
    ) {
        return handled;
    }
    let scale = inner.state.scale_factor.get();
    let position = cursor_in(hwnd)
        .map(|at| point(px(at.x as f32 / scale), px(at.y as f32 / scale)))
        .unwrap_or_else(|| inner.state.mouse_position.get());
    // A move to the point the last one named is dropped as a repaint's
    // (`handle_mouse_move_msg`), so the pointer coming back in where it
    // went out must not be taken for one.
    inner.state.mouse_position.set(position);
    let Some(mut input) = inner.state.callbacks.input.take() else {
        return handled;
    };
    input(PlatformInput::MouseExited(MouseExitEvent {
        position,
        pressed_button: pressed_button(),
        modifiers: crate::events::current_modifiers(),
    }));
    inner.state.callbacks.input.set(Some(input));
    handled
}

/// Whether the real cursor is over `hwnd` or a window inside it.
fn cursor_on(hwnd: HWND) -> Option<bool> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok()?;
    let under = unsafe { WindowFromPoint(at) };
    Some(!under.is_invalid() && unsafe { GetAncestor(under, GA_ROOT) } == hwnd)
}

/// The real cursor in `hwnd`'s client pixels.
fn cursor_in(hwnd: HWND) -> Option<POINT> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok()?;
    unsafe { ScreenToClient(hwnd, &mut at) }
        .as_bool()
        .then_some(at)
}

/// The mouse button held as the pointer leaves, as a move reports it.
fn pressed_button() -> Option<MouseButton> {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
    if down(VK_LBUTTON) {
        Some(MouseButton::Left)
    } else if down(VK_RBUTTON) {
        Some(MouseButton::Right)
    } else if down(VK_MBUTTON) {
        Some(MouseButton::Middle)
    } else if down(VK_XBUTTON1) {
        Some(MouseButton::Navigate(NavigationDirection::Back))
    } else if down(VK_XBUTTON2) {
        Some(MouseButton::Navigate(NavigationDirection::Forward))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{left, tracking_for};
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TME_QUERY};

    #[test]
    fn a_leave_is_the_pointer_leaving_only_with_the_cursor_off_the_window() {
        // Off the window: left.
        assert!(left(false, Some(false), false));
        // Still on it: a move between the client area and the title bar,
        // or onto a child window.
        assert!(!left(false, Some(true), false));
        // Where the cursor is cannot be read: the leave is taken at its word.
        assert!(left(false, None, false));
        // A posted pointer's leave is the driver's own.
        assert!(left(true, Some(true), false));
        assert!(left(true, Some(false), false));
    }

    #[test]
    fn a_drag_past_the_windows_edge_is_not_the_pointer_leaving() {
        // The window holds the capture (a button pressed in it is down): a
        // selection, an input's drag or a resize goes on past the edge.
        assert!(!left(false, Some(false), true));
        assert!(!left(false, None, true));
        assert!(!left(false, Some(true), true));
        // A posted pointer's leave is still the driver's own.
        assert!(left(true, Some(false), true));
    }

    #[test]
    fn a_posted_pointer_arms_no_tracking() {
        assert_eq!(tracking_for(false, TME_LEAVE), TME_LEAVE);
        assert_eq!(
            tracking_for(false, TME_LEAVE | TME_NONCLIENT),
            TME_LEAVE | TME_NONCLIENT
        );
        assert_eq!(tracking_for(true, TME_LEAVE), TME_QUERY);
        assert_eq!(tracking_for(true, TME_LEAVE | TME_NONCLIENT), TME_QUERY);
    }
}
