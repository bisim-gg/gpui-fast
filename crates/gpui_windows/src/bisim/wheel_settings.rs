//! Which `WM_SETTINGCHANGE` changes the mouse wheel's settings.
//!
//! For a change made through `SystemParametersInfo`, Windows sends the action
//! that made it as the message's `wParam`: a SET action, such as
//! `SPI_SETWHEELSCROLLLINES` when the lines a notch scrolls change in the
//! Control Panel. Upstream matched the GET actions, which no change sends, so
//! a new setting was read only when the app started again. Under
//! `gpui::WheelScrolling::Smooth` a notch moves 100/3 px a line, so the
//! setting decides how far each notch glides.

use windows::Win32::UI::WindowsAndMessaging::{
    SPI_SETWHEELSCROLLCHARS, SPI_SETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_ACTION,
};

/// Whether a `WM_SETTINGCHANGE` whose `wParam` is `wparam` may have changed
/// the lines or characters a wheel notch scrolls: the SET actions Windows
/// sends for them.
pub(crate) fn changed(wparam: usize) -> bool {
    matches!(
        SYSTEM_PARAMETERS_INFO_ACTION(wparam as u32),
        SPI_SETWHEELSCROLLLINES | SPI_SETWHEELSCROLLCHARS
    )
}

#[cfg(test)]
mod tests {
    use super::changed;
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES, SPI_SETDOUBLECLICKTIME,
        SPI_SETMOUSESPEED, SPI_SETWHEELSCROLLCHARS, SPI_SETWHEELSCROLLLINES,
    };

    /// The actions Windows sends when the wheel's lines (0x69) or characters
    /// (0x6D) change, and not the ones of other settings.
    #[test]
    fn a_change_of_the_wheel_settings_is_seen() {
        assert_eq!(SPI_SETWHEELSCROLLLINES.0, 0x69);
        assert_eq!(SPI_SETWHEELSCROLLCHARS.0, 0x6D);
        assert!(changed(0x69));
        assert!(changed(0x6D));
        assert!(!changed(SPI_SETDOUBLECLICKTIME.0 as usize));
        assert!(!changed(SPI_SETMOUSESPEED.0 as usize));
    }

    /// The GET actions (0x68, 0x6C) are what an app asks with, never what a
    /// change announces: they read nothing again.
    #[test]
    fn a_get_action_does_nothing() {
        assert_eq!(SPI_GETWHEELSCROLLLINES.0, 0x68);
        assert_eq!(SPI_GETWHEELSCROLLCHARS.0, 0x6C);
        assert!(!changed(0x68));
        assert!(!changed(0x6C));
    }
}
