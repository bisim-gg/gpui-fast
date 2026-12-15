//! Whether the pointer is in the window, for hit testing.
//!
//! `MouseExited` carries the exit position, which lies on the window edge and
//! so is still inside hitboxes flush with that edge (such as maximized title
//! bar buttons on X11). Hit testing ignores the last position from the exit
//! until the next pointer event, so those hitboxes stop showing as hovered.

use crate::{DispatchPhase, FileDropEvent, Frame, HitTest, MouseExitEvent, PlatformInput, Window};

/// Records whether `event` moves the pointer out of the window or back in.
pub(crate) fn note_input(window: &mut Window, event: &PlatformInput) {
    match event {
        PlatformInput::MouseExited(_) => window.fast_pointer_outside = true,
        PlatformInput::KeyDown(_)
        | PlatformInput::KeyUp(_)
        | PlatformInput::ModifiersChanged(_)
        | PlatformInput::MousePressure(_)
        | PlatformInput::FileDrop(FileDropEvent::Exited | FileDropEvent::Ended) => {}
        _ => window.fast_pointer_outside = false,
    }
}

/// Hit tests `frame` at the pointer, or nothing while the pointer is outside.
pub(crate) fn hit_test(window: &Window, frame: &Frame) -> HitTest {
    if window.fast_pointer_outside {
        HitTest::default()
    } else {
        frame.hit_test(window.mouse_position)
    }
}

/// Records the hover state an element paints with, so the next mouse move compares against
/// what is on screen. An element can become hovered without a mouse move (an occluding overlay
/// closes under a still pointer); if the move that leaves it compared against a stale `false`,
/// nothing would be redrawn and the hover style would stay (gpui-kit#4072).
///
/// Layout read the state saved before this frame, and paint hit tests this frame's hitboxes, so
/// after a view changes under a still pointer the two can disagree: a row lit with its hover
/// fill (painted) kept the text colour of its rest look (laid out), or a tab left with its hover
/// text colour and no fill, until the pointer moved. When they disagree, one more frame is asked
/// for ([`settle`]), which lays the element out with the state it was painted with.
///
/// The pointer can also leave the window straight from a hovered element, with no mouse move
/// outside it first (macOS only sends `MouseExited`). Upstream only updates hover styles on
/// mouse moves, so `hover` and `group_hover` stayed on; clear them on the exit too
/// (gpui-kit#3552).
pub(crate) fn note_hover(
    element: &crate::Interactivity,
    state: &Option<std::rc::Rc<std::cell::RefCell<crate::ElementHoverState>>>,
    group: bool,
    hitbox: crate::HitboxId,
    window: &mut Window,
) {
    let Some(state) = state else {
        return;
    };
    let hovered = !window.last_input_was_touch() && hitbox.is_hovered(window);
    let laid_out = {
        let mut state = state.borrow_mut();
        let slot = if group {
            &mut state.group
        } else {
            &mut state.element
        };
        std::mem::replace(slot, hovered)
    };

    let state = state.clone();
    let current_view = window.current_view();
    let subtrees = crate::fast::retained::enclosing_retained_subtrees(window);
    if laid_out != hovered {
        // A resize or another update can draw before the next-frame callback.
        // Paint recorded the new hover, but the text still has the old colour.
        // Keep neither this record nor a parent that could replay it whole.
        // A fill already painted correctly needs no rebuild. Geometry still
        // waits for the bounded correction below, as a hover can move itself.
        let style = if group {
            element.group_hover_style.as_ref().map(|s| s.style.as_ref())
        } else {
            element.hover_style.as_deref()
        };
        if style.is_some_and(|style| style.text.is_some()) {
            window
                .retained_state
                .subtrees_dirty_next_frame
                .extend(subtrees.iter().cloned());
        }
        settle(window, current_view, &subtrees);
    }
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let was_hovered = {
            let mut state = state.borrow_mut();
            let hovered = if group {
                &mut state.group
            } else {
                &mut state.element
            };
            std::mem::replace(hovered, false)
        };
        if was_hovered {
            crate::fast::retained::invalidate_retained_subtrees(window, &subtrees);
            cx.notify(current_view);
        }
    });
}

thread_local! {
    /// The frame (`fast_layers.frame`) of each window that last asked [`settle`] for one more.
    static SETTLED_IN: std::cell::RefCell<collections::FxHashMap<crate::WindowId, u64>> =
        Default::default();
}

/// Asks for one more frame, in which the element painted with a hover state other than the
/// one it was laid out with is laid out again (its retained subtree built again, its view
/// notified). `window.refresh()` is ignored while drawing, so it goes through
/// `Window::on_next_frame`.
///
/// One correction a frame, and never in the frame right after one: a hover style that moves
/// its element off the pointer (or onto it) would otherwise flip it and draw at the display's
/// rate for as long as the pointer rests. Such an element settles as it painted, and the next
/// input or frame takes it on as before.
fn settle(window: &mut Window, view: crate::EntityId, subtrees: &[crate::GlobalElementId]) {
    let id = window.handle.window_id();
    let frame = window.fast_layers.frame;
    let allowed = SETTLED_IN.with(|settled| {
        let mut settled = settled.borrow_mut();
        match settled.get(&id) {
            Some(&last) if last + 1 == frame => false,
            _ => {
                settled.insert(id, frame);
                true
            }
        }
    });
    if !allowed {
        return;
    }
    let subtrees: smallvec::SmallVec<[crate::GlobalElementId; 2]> =
        subtrees.iter().cloned().collect();
    window.on_next_frame(move |window, cx| {
        crate::fast::retained::invalidate_retained_subtrees(window, &subtrees);
        cx.notify(view);
    });
}
