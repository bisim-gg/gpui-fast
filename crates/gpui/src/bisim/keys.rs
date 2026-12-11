//! What a keystroke observer or interceptor learns of the key press behind a
//! keystroke, beyond the keystroke itself: [`KeystrokeEvent`]'s `is_held`,
//! `prefer_character_input` and `physical_key`. An app that records shortcuts
//! as a browser does (`KeyboardEvent.repeat`, a dead key's `key`, and
//! `KeyboardEvent.code`) needs all three, and the keystroke carries none.
//!
//! - **`is_held`**: the key is held down and this is the platform's repeat of
//!   it, as [`KeyDownEvent::is_held`].
//! - **`prefer_character_input`**: the platform prefers character input for
//!   the key, as [`KeyDownEvent::prefer_character_input`]. On Windows that is
//!   a dead key (an accent waiting for the next key) or a key whose modifiers
//!   type a character (AltGr).
//! - **`physical_key`**: the physical key, where the keystroke's `key` does
//!   not tell it apart. Windows hands the number pad's keys over as the
//!   characters they type (`8`, `*`) or, with Num Lock off, as the keys they
//!   stand for (`up`, `home`), so it names them: `numpad0` to `numpad9`,
//!   `numpaddecimal`, `numpadadd`, `numpadsubtract`, `numpadmultiply`,
//!   `numpaddivide` and `numpadenter`. `intlbackslash` names the ISO key
//!   between Shift and Z, which the keystroke names by the layout's
//!   character there. `capslock`, `printscreen`, `pause`, `scrolllock`,
//!   `numlock`, `mediaplaypause`, `mediastop`, `mediatracknext`,
//!   `mediatrackprevious`, `audiovolumemute`, `audiovolumedown` and
//!   `audiovolumeup` name those keys when a key-down for them is dispatched
//!   at all. Only Windows names a physical key; elsewhere it is `None`.
//!
//! The Windows platform dispatches no key-down for Caps Lock (a change of
//! the modifiers' state only), Print Screen, Pause, Scroll Lock, Num Lock,
//! the media and volume keys, or the ISO key on a layout that types nothing
//! there (no key). An app that wants them, as a browser's `keydown` has
//! them, asks with [`set_lock_key_downs`]; nobody else gets them.
//!
//! The first two come from the [`KeyDownEvent`]. The physical key does not
//! travel on the event, whose fields every platform and many tests fill: a
//! platform names it for the key-down it dispatches through
//! [`with_physical_key`], and the window takes it as it starts dispatching
//! that key-down (the one with the same keystroke), so input the window
//! dispatches before it (queued while the app was busy) or while it is
//! handled (a simulated key-down) gets none. A keystroke that is not a
//! key-down's (a lone modifier pressed and released, a pending keystroke
//! replayed) has none of the three. Nothing else changes: the keystroke,
//! its dispatch and the events a platform sends stay as they were, unless
//! an app asks for the lock keys' key-downs.
//!
//! [`KeystrokeEvent`]: crate::KeystrokeEvent
//! [`KeyDownEvent`]: crate::KeyDownEvent
//! [`KeyDownEvent::is_held`]: crate::KeyDownEvent::is_held
//! [`KeyDownEvent::prefer_character_input`]: crate::KeyDownEvent::prefer_character_input

use std::any::Any;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{KeyDownEvent, Keystroke, PlatformInput, SharedString};

/// A physical key named for a key-down, with that key-down's keystroke.
type Named = Option<(&'static str, Keystroke)>;

thread_local! {
    /// The physical key of the key-down a platform is dispatching.
    static PHYSICAL_KEY: RefCell<Named> = const { RefCell::new(None) };
}

/// Hands `input` to `dispatch`, which dispatches it to a window, with `key`
/// named as its physical key if it is a key-down (see the module's notes for
/// the names). The name goes to that key-down alone. For platform crates; an
/// app has no need of it.
pub fn with_physical_key<R>(
    key: Option<&'static str>,
    input: PlatformInput,
    dispatch: impl FnOnce(PlatformInput) -> R,
) -> R {
    struct Restore(Named);
    impl Drop for Restore {
        fn drop(&mut self) {
            PHYSICAL_KEY.set(self.0.take());
        }
    }
    let named = match (&input, key) {
        (PlatformInput::KeyDown(key_down), Some(key)) => Some((key, key_down.keystroke.clone())),
        _ => None,
    };
    let _restore = Restore(PHYSICAL_KEY.replace(named));
    dispatch(input)
}

/// Whether an app asked for key-downs for Caps Lock, Print Screen, Pause and
/// the other keys the platform dispatches none of ([`set_lock_key_downs`]).
static LOCK_KEY_DOWNS: AtomicBool = AtomicBool::new(false);

/// Asks for a key-down for the keys the platform otherwise dispatches none
/// of (Windows: Caps Lock only changes the modifiers' state; Print Screen,
/// Pause, Scroll Lock, Num Lock, the media and volume keys, and the ISO key
/// on a layout that types nothing there have no key). Each has the key's
/// name (`capslock`, `printscreen`, `pause`, `scrolllock`, `numlock`,
/// `mediaplaypause`, `mediastop`, `mediatracknext`, `mediatrackprevious`,
/// `audiovolumemute`, `audiovolumedown`, `audiovolumeup`, `intlbackslash`)
/// as its keystroke's `key` and as its physical key, the modifiers held,
/// and no character; Caps Lock's change of the modifiers is still
/// dispatched, before it. One a handler takes keeps the platform's own
/// action from running (Windows plays, pauses or changes the volume for an
/// untaken media or volume key, as before). Off by default: such a
/// key-down reaches every handler and ends a pending multi-key binding,
/// which an app written for upstream does not expect. For the whole process.
pub fn set_lock_key_downs(on: bool) {
    LOCK_KEY_DOWNS.store(on, Ordering::Relaxed);
}

/// Whether an app asked for key-downs for Caps Lock, Print Screen, Pause and
/// the other keys the platform dispatches none of ([`set_lock_key_downs`]).
/// For platform crates.
pub fn lock_key_downs() -> bool {
    LOCK_KEY_DOWNS.load(Ordering::Relaxed)
}

/// What the key press behind a keystroke tells, beyond the keystroke.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyFacts {
    pub(crate) is_held: bool,
    pub(crate) prefer_character_input: bool,
    pub(crate) physical_key: Option<SharedString>,
}

impl KeyFacts {
    /// What `event` tells of its key, if it is a key-down. The physical key
    /// the platform named for a key-down of its keystroke is taken, so a
    /// key-down dispatched while this one is handled gets none.
    pub(crate) fn of(event: &dyn Any) -> Self {
        let Some(key_down) = event.downcast_ref::<KeyDownEvent>() else {
            return Self::default();
        };
        let physical_key = PHYSICAL_KEY.with_borrow_mut(|named| {
            named
                .take_if(|(_, keystroke)| *keystroke == key_down.keystroke)
                .map(|(key, _)| SharedString::new_static(key))
        });
        Self {
            is_held: key_down.is_held,
            prefer_character_input: key_down.prefer_character_input,
            physical_key,
        }
    }
}
