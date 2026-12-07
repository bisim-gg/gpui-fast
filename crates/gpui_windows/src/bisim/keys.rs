//! The physical key of a key-down, for `gpui::bisim_keys`. Windows hands the
//! number pad's keys over as the characters they type (`8`, `*`) or, with
//! Num Lock off, as the keys they stand for (`up`, `home`), so the
//! keystroke's `key` cannot tell them from the digits and symbols above the
//! letters, or from the arrows and the six keys above them. Each is told
//! apart by its virtual key, and where it shares one with another key, by
//! the extended-key flag (bit 24 of the message's `lParam`): the arrows,
//! Insert, Delete, Home, End, Page Up and Page Down beside the number pad,
//! and the number pad's Enter, are extended keys; the number pad's own keys
//! with Num Lock off are not. Caps Lock, Print Screen and Pause are named
//! too, for a key-down that is dispatched for them at all.
//!
//! Only the name is added: the keystroke and the events dispatched stay as
//! they were, unless the app asked for key-downs for Caps Lock, Print Screen
//! and Pause (`gpui::bisim_keys::set_lock_key_downs`), which the platform
//! otherwise dispatches none of: then `lock_key_down` dispatches one, after
//! Caps Lock's change of the modifiers. Whether Windows sends a window Print
//! Screen's key-down at all was not seen (its screenshot shortcut may take
//! it, leaving the window its key-up); no key-down is made of a key-up.

use gpui::{KeyDownEvent, Keystroke, PlatformInput};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_CAPITAL, VK_CLEAR, VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END,
    VK_HOME, VK_INSERT, VK_LEFT, VK_MULTIPLY, VK_NEXT, VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD2,
    VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7, VK_NUMPAD8, VK_NUMPAD9, VK_PAUSE,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SUBTRACT, VK_UP,
};

/// The physical key of a key-down of `vkey` with `lparam`, where the
/// keystroke's `key` does not tell it apart.
pub(crate) fn physical_key(vkey: VIRTUAL_KEY, lparam: LPARAM) -> Option<&'static str> {
    let extended = lparam.0 & (1 << 24) != 0;
    Some(match vkey {
        VK_NUMPAD0 => "numpad0",
        VK_NUMPAD1 => "numpad1",
        VK_NUMPAD2 => "numpad2",
        VK_NUMPAD3 => "numpad3",
        VK_NUMPAD4 => "numpad4",
        VK_NUMPAD5 => "numpad5",
        VK_NUMPAD6 => "numpad6",
        VK_NUMPAD7 => "numpad7",
        VK_NUMPAD8 => "numpad8",
        VK_NUMPAD9 => "numpad9",
        VK_DECIMAL => "numpaddecimal",
        VK_ADD => "numpadadd",
        VK_SUBTRACT => "numpadsubtract",
        VK_MULTIPLY => "numpadmultiply",
        VK_DIVIDE => "numpaddivide",
        VK_RETURN if extended => "numpadenter",
        // The number pad with Num Lock off. Shift with the pad's keys and
        // Num Lock on is said to come the same way (not seen).
        VK_INSERT if !extended => "numpad0",
        VK_END if !extended => "numpad1",
        VK_DOWN if !extended => "numpad2",
        VK_NEXT if !extended => "numpad3",
        VK_LEFT if !extended => "numpad4",
        VK_CLEAR if !extended => "numpad5",
        VK_RIGHT if !extended => "numpad6",
        VK_HOME if !extended => "numpad7",
        VK_UP if !extended => "numpad8",
        VK_PRIOR if !extended => "numpad9",
        VK_DELETE if !extended => "numpaddecimal",
        VK_CAPITAL => "capslock",
        VK_SNAPSHOT => "printscreen",
        VK_PAUSE => "pause",
        _ => return None,
    })
}

/// The name of a key the platform dispatches no key-down for: Caps Lock,
/// Print Screen and Pause.
pub(crate) fn lock_key(vkey: VIRTUAL_KEY) -> Option<&'static str> {
    Some(match vkey {
        VK_CAPITAL => "capslock",
        VK_SNAPSHOT => "printscreen",
        VK_PAUSE => "pause",
        _ => return None,
    })
}

/// Dispatches a key-down for Caps Lock, Print Screen or Pause when the app
/// asked for them (`gpui::bisim_keys::set_lock_key_downs`): the key's name
/// as its keystroke's `key` and as its physical key, the modifiers held, no
/// character. `Some(0)` when a handler took it; `Some(1)` when none did, and
/// for any other key or while not asked, so Windows' default runs as before.
pub(crate) fn lock_key_down(
    window: &crate::WindowsWindowInner,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<isize> {
    let Some(name) = lock_key(VIRTUAL_KEY(wparam.0 as u16)) else {
        return Some(1);
    };
    if !gpui::bisim_keys::lock_key_downs() {
        return Some(1);
    }
    let Some(mut func) = window.state.callbacks.input.take() else {
        return Some(1);
    };
    let input = PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: crate::events::current_modifiers(),
            key: name.into(),
            key_char: None,
        },
        is_held: lparam.0 & (1 << 30) != 0,
        prefer_character_input: false,
    });
    let handled = !gpui::bisim_keys::with_physical_key(Some(name), input, &mut *func).propagate;
    window.state.callbacks.input.set(Some(func));
    Some(if handled { 0 } else { 1 })
}

/// After Caps Lock's change of the modifiers is dispatched, its key-down,
/// when the app asked for it (`lock_key_down`). Whether a handler took it;
/// false for any other key, whose key-down was dispatched already.
pub(crate) fn caps_lock_down(
    window: &crate::WindowsWindowInner,
    wparam: WPARAM,
    lparam: LPARAM,
) -> bool {
    VIRTUAL_KEY(wparam.0 as u16) == VK_CAPITAL && lock_key_down(window, wparam, lparam) == Some(0)
}

#[cfg(test)]
mod tests {
    use super::{lock_key, physical_key};
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VIRTUAL_KEY, VK_8, VK_A, VK_ADD, VK_CAPITAL, VK_CLEAR, VK_DECIMAL, VK_DELETE, VK_DIVIDE,
        VK_DOWN, VK_END, VK_F5, VK_HOME, VK_INSERT, VK_LEFT, VK_MULTIPLY, VK_NEXT, VK_NUMPAD0,
        VK_NUMPAD8, VK_OEM_2, VK_PAUSE, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SUBTRACT,
        VK_UP,
    };

    fn press(vkey: VIRTUAL_KEY, extended: bool) -> Option<&'static str> {
        // A first press of one repeat, with its scan code's bits set as a
        // real message's are, so only bit 24 decides.
        let lparam = 1 | (0x48 << 16) | if extended { 1 << 24 } else { 0 };
        physical_key(vkey, LPARAM(lparam))
    }

    #[test]
    fn the_number_pad_is_named_with_num_lock_on() {
        assert_eq!(press(VK_NUMPAD8, false), Some("numpad8"));
        assert_eq!(press(VK_NUMPAD0, false), Some("numpad0"));
        assert_eq!(press(VK_MULTIPLY, false), Some("numpadmultiply"));
        assert_eq!(press(VK_ADD, false), Some("numpadadd"));
        assert_eq!(press(VK_SUBTRACT, false), Some("numpadsubtract"));
        assert_eq!(press(VK_DIVIDE, true), Some("numpaddivide"));
        assert_eq!(press(VK_DECIMAL, false), Some("numpaddecimal"));
        assert_eq!(press(VK_RETURN, true), Some("numpadenter"));
    }

    #[test]
    fn the_number_pad_is_named_with_num_lock_off() {
        assert_eq!(press(VK_UP, false), Some("numpad8"));
        assert_eq!(press(VK_HOME, false), Some("numpad7"));
        assert_eq!(press(VK_PRIOR, false), Some("numpad9"));
        assert_eq!(press(VK_INSERT, false), Some("numpad0"));
        assert_eq!(press(VK_DELETE, false), Some("numpaddecimal"));
        assert_eq!(press(VK_CLEAR, false), Some("numpad5"));
    }

    #[test]
    fn the_keys_beside_the_number_pad_and_the_rest_are_not() {
        for vkey in [
            VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT,
            VK_DELETE,
        ] {
            assert_eq!(press(vkey, true), None, "{vkey:?}");
        }
        assert_eq!(press(VK_RETURN, false), None);
        assert_eq!(press(VK_8, false), None);
        assert_eq!(press(VK_A, false), None);
        assert_eq!(press(VK_OEM_2, false), None);
        assert_eq!(press(VK_F5, false), None);
    }

    #[test]
    fn the_lock_keys_are_named() {
        assert_eq!(press(VK_CAPITAL, false), Some("capslock"));
        assert_eq!(press(VK_SNAPSHOT, true), Some("printscreen"));
        assert_eq!(press(VK_PAUSE, false), Some("pause"));
        // The keys a key-down is made for when the app asks, by the same
        // names; no other.
        for vkey in [VK_CAPITAL, VK_SNAPSHOT, VK_PAUSE] {
            assert_eq!(lock_key(vkey), press(vkey, false), "{vkey:?}");
        }
        for vkey in [VK_NUMPAD8, VK_RETURN, VK_A, VK_F5, VK_UP] {
            assert_eq!(lock_key(vkey), None, "{vkey:?}");
        }
    }
}
