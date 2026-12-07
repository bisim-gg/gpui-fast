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
//! they were.

use windows::Win32::Foundation::LPARAM;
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

#[cfg(test)]
mod tests {
    use super::physical_key;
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
    }
}
