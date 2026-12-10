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
//! A leave with the cursor still on the window ends Windows' tracking, and
//! upstream armed it again only at the next move: a pointer whose next
//! report was already off the window (a quick exit through the title bar
//! or the top edge) never sent another leave, and what it lit stayed lit.
//! So such a leave arms the tracking again at once for the side the cursor
//! crossed to ([`rearm`]): a client leave means it is on the title bar
//! now, a non-client leave in the client area.
//!
//! Under `gpui::bisim_pointer::set_posted_input` the pointer is a test
//! driver's posted messages to a window kept off the screen: no tracking is
//! armed (Windows would answer each posted move with a leave of its own,
//! the real cursor being elsewhere), and a leave is the driver's own, so it
//! ends in a `MouseExited` as it is.

use std::cell::Cell;

use gpui::{MouseButton, MouseExitEvent, NavigationDirection, PlatformInput, point, px};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, TME_LEAVE, TME_NONCLIENT, TME_QUERY, TRACKMOUSEEVENT_FLAGS,
            VIRTUAL_KEY, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
        },
        Controls::WM_MOUSELEAVE,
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

/// The tracking to arm again after a leave (`msg`) that found the real
/// cursor still on the window: the side it crossed to (a client leave
/// means the title bar now, a non-client one the client area). None while
/// the pointer is posted (no tracking then), while the window holds the
/// capture (a drag: its moves arm it), and with the cursor on a child
/// window or where it cannot be read (`exactly_on` is the window itself
/// under the cursor): Windows answers tracking there with a leave at once.
fn rearm(
    msg: u32,
    posted: bool,
    captured: bool,
    exactly_on: Option<bool>,
) -> Option<TRACKMOUSEEVENT_FLAGS> {
    if posted || captured || exactly_on != Some(true) {
        return None;
    }
    Some(if msg == WM_MOUSELEAVE {
        TME_LEAVE | TME_NONCLIENT
    } else {
        TME_LEAVE
    })
}

/// The re-arms made with the cursor at one point: one of each kind at
/// most, so a leave Windows answers a re-arm with at once (the cursor
/// already elsewhere by its count) never loops ahead of the input waiting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rearms {
    at: Option<(isize, i32, i32)>,
    client: bool,
    nonclient: bool,
}

impl Rearms {
    fn allow(&mut self, hwnd: isize, at: POINT, flags: TRACKMOUSEEVENT_FLAGS) -> bool {
        let here = Some((hwnd, at.x, at.y));
        if self.at != here {
            *self = Self {
                at: here,
                ..Self::default()
            };
        }
        let made = if flags.contains(TME_NONCLIENT) {
            &mut self.nonclient
        } else {
            &mut self.client
        };
        !std::mem::replace(made, true)
    }
}

thread_local! {
    static REARMS: Cell<Rearms> = Cell::new(Rearms::default());
}

/// After upstream's handling of a leave (`msg`, and `handled`, its
/// answer), sends `MouseExited` to the window when the pointer left it, or
/// tracks it again at once when it is still on it ([`rearm`]).
pub(crate) fn leave(
    msg: u32,
    handled: Option<isize>,
    inner: &WindowsWindowInner,
    hwnd: HWND,
) -> Option<isize> {
    let captured = unsafe { GetCapture() } == hwnd;
    let posted = gpui::bisim_pointer::posted_input();
    if !left(posted, cursor_on(hwnd), captured) {
        let mut at = POINT::default();
        let read = unsafe { GetCursorPos(&mut at) }.is_ok();
        let exactly_on = read.then(|| unsafe { WindowFromPoint(at) } == hwnd);
        if let Some(flags) = rearm(msg, posted, captured, exactly_on)
            && REARMS.with(|rearms| {
                let mut now = rearms.get();
                let allowed = now.allow(hwnd.0 as isize, at, flags);
                rearms.set(now);
                allowed
            })
        {
            inner.start_tracking_mouse(hwnd, flags);
        }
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
    use super::{Rearms, left, rearm, tracking_for};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TME_QUERY};
    use windows::Win32::UI::WindowsAndMessaging::WM_NCMOUSELEAVE;

    #[test]
    fn a_leave_with_the_cursor_still_on_the_window_tracks_the_side_it_crossed_to() {
        // Out of the client area onto the title bar: the title bar's leave.
        assert_eq!(
            rearm(WM_MOUSELEAVE, false, false, Some(true)),
            Some(TME_LEAVE | TME_NONCLIENT)
        );
        // Off the title bar into the client area: the client area's.
        assert_eq!(
            rearm(WM_NCMOUSELEAVE, false, false, Some(true)),
            Some(TME_LEAVE)
        );
        // On a child window, or where the cursor cannot be read: none, as
        // Windows would answer with a leave at once.
        assert_eq!(rearm(WM_MOUSELEAVE, false, false, Some(false)), None);
        assert_eq!(rearm(WM_NCMOUSELEAVE, false, false, None), None);
        // A drag holding the capture arms on its own moves; a posted
        // pointer arms nothing.
        assert_eq!(rearm(WM_MOUSELEAVE, false, true, Some(true)), None);
        assert_eq!(rearm(WM_MOUSELEAVE, true, false, Some(true)), None);
    }

    #[test]
    fn a_rearm_is_made_once_of_each_kind_with_the_cursor_at_one_point() {
        let mut rearms = Rearms::default();
        let at = POINT { x: 10, y: 3 };
        assert!(rearms.allow(1, at, TME_LEAVE | TME_NONCLIENT));
        // Windows answered at once: not again at the same point.
        assert!(!rearms.allow(1, at, TME_LEAVE | TME_NONCLIENT));
        // The other side once, as a wrong side's leave says.
        assert!(rearms.allow(1, at, TME_LEAVE));
        assert!(!rearms.allow(1, at, TME_LEAVE));
        // The cursor moved, or another window: again.
        assert!(rearms.allow(1, POINT { x: 10, y: 2 }, TME_LEAVE | TME_NONCLIENT));
        assert!(rearms.allow(2, POINT { x: 10, y: 2 }, TME_LEAVE | TME_NONCLIENT));
    }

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
