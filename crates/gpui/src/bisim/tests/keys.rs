//! What a keystroke event tells of its key press (`bisim::keys`): a
//! key-down's held flag and its preference for character input, and the
//! physical key its platform named, reach every interceptor and observer;
//! a keystroke that is no key-down's carries none of them, and a named key
//! goes to the one key-down it was named for. Key-downs for the lock
//! keys stay off until an app asks.

use crate::bisim::keys::with_physical_key;
use crate::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke, Modifiers,
    ModifiersChangedEvent, ParentElement as _, PlatformInput, Render, SharedString, TestAppContext,
    VisualTestContext, Window, div,
};
use std::{cell::RefCell, rc::Rc};

struct Focused {
    focus: FocusHandle,
}

impl Render for Focused {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.focus).child("keys")
    }
}

/// What each interceptor and observer call saw: the key, whether it is
/// held, whether it prefers character input, and its physical key.
type Seen = Rc<RefCell<Vec<(String, bool, bool, Option<SharedString>)>>>;

fn window(cx: &mut TestAppContext) -> (&mut VisualTestContext, Seen, Seen) {
    let (view, cx) = cx.add_window_view(|_, cx| Focused {
        focus: cx.focus_handle(),
    });
    view.update_in(cx, |view, window, cx| {
        window.focus(&view.focus, cx);
        window.activate_window();
    });
    let (intercepted, observed): (Seen, Seen) = Default::default();
    cx.update(|_, cx| {
        let seen = intercepted.clone();
        cx.intercept_keystrokes(move |event, _, _| {
            seen.borrow_mut().push((
                event.keystroke.key.clone(),
                event.is_held,
                event.prefer_character_input,
                event.physical_key.clone(),
            ));
        })
        .detach();
        let seen = observed.clone();
        cx.observe_keystrokes(move |event, _, _| {
            seen.borrow_mut().push((
                event.keystroke.key.clone(),
                event.is_held,
                event.prefer_character_input,
                event.physical_key.clone(),
            ));
        })
        .detach();
    });
    (cx, intercepted, observed)
}

fn key_down(key: &'static str, is_held: bool, prefer_character_input: bool) -> PlatformInput {
    PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("a keystroke"),
        is_held,
        prefer_character_input,
    })
}

#[crate::test]
fn a_key_downs_facts_reach_interceptors_and_observers(cx: &mut TestAppContext) {
    let (cx, intercepted, observed) = window(cx);
    cx.update(|window, cx| {
        with_physical_key(Some("numpad8"), key_down("8", true, false), |input| {
            window.dispatch_event(input, cx)
        });
        window.dispatch_event(key_down("'", false, true), cx);
    });
    let expected = vec![
        (
            "8".to_string(),
            true,
            false,
            Some(SharedString::from("numpad8")),
        ),
        ("'".to_string(), false, true, None),
    ];
    assert_eq!(*intercepted.borrow(), expected);
    assert_eq!(*observed.borrow(), expected);
}

#[crate::test]
fn a_named_key_goes_to_the_key_down_it_was_named_for(cx: &mut TestAppContext) {
    let (cx, intercepted, _) = window(cx);
    cx.update(|window, cx| {
        with_physical_key(
            Some("numpadmultiply"),
            key_down("*", false, false),
            |input| {
                // A key-down queued while the app was busy, dispatched first.
                window.dispatch_event(key_down("a", false, false), cx);
                window.dispatch_event(input, cx);
                // Another one while the named key is handled (a simulated one).
                window.dispatch_event(key_down("*", false, false), cx);
            },
        );
        // Past the platform's dispatch, nothing is named.
        window.dispatch_event(key_down("b", false, false), cx);
    });
    let physical = intercepted
        .borrow()
        .iter()
        .map(|(key, _, _, physical)| (key.clone(), physical.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        physical,
        vec![
            ("a".to_string(), None),
            ("*".to_string(), Some(SharedString::from("numpadmultiply"))),
            ("*".to_string(), None),
            ("b".to_string(), None),
        ]
    );
}

#[crate::test]
fn a_keystroke_that_is_no_key_downs_carries_none(cx: &mut TestAppContext) {
    let (cx, intercepted, observed) = window(cx);
    // Shift pressed and released alone is a keystroke of its own.
    cx.update(|window, cx| {
        let shift = PlatformInput::ModifiersChanged(ModifiersChangedEvent {
            modifiers: Modifiers::shift(),
            ..Default::default()
        });
        with_physical_key(Some("capslock"), shift, |input| {
            window.dispatch_event(input, cx);
            window.dispatch_event(
                PlatformInput::ModifiersChanged(ModifiersChangedEvent::default()),
                cx,
            )
        });
    });
    let expected = vec![("shift".to_string(), false, false, None)];
    assert_eq!(*intercepted.borrow(), expected);
    assert_eq!(*observed.borrow(), expected);
}

#[test]
fn key_downs_for_the_lock_keys_are_off_until_an_app_asks() {
    use crate::bisim::keys::{lock_key_downs, set_lock_key_downs};
    assert!(!lock_key_downs());
    set_lock_key_downs(true);
    assert!(lock_key_downs());
    set_lock_key_downs(false);
    assert!(!lock_key_downs());
}
