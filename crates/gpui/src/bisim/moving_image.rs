//! Pictures of more than one frame (a GIF, an animated WebP) drawn by `img`,
//! woken at their own pace.
//!
//! Upstream's `img` asks for an animation frame on every layout while its
//! picture has more than one frame, so the view holding it is notified on
//! every frame the display shows (60 to 280 times a second) only to find,
//! most of those times, that the frame's delay has not run out. That view
//! renders everything it holds again each time (a chat's whole visible
//! transcript, when its rows are not views of their own), and a scroll
//! container around the picture asked for an animation frame from inside is
//! kept off its layer (`fast::layers::policy::eligible`), so a glide over it
//! draws every row on every frame.
//!
//! Here the picture's element state keeps one task instead, which sleeps
//! until the frame shown is due to change and then notifies the view once.
//! It is spawned when a layout finds the frame changed (or the picture
//! starting), kept by every layout before that time, and dropped with the
//! element state, when the picture stops moving (the window inactive, motion
//! reduced, one frame), or when the next frame's wake replaces it. A view
//! notified so renders the picture's frame on time; one whose layer keeps
//! the row draws it again alone when the row is a view of its own.
//!
//! The frames are timed on the executor's clock ([`now`]), the wall clock
//! outside tests, so a test moves pictures by advancing its clock.

use crate::{App, Task, Window};
use scheduler::Instant;
use std::time::Duration;

/// When the picture's next frame is due, and the task that wakes the view
/// holding it then. Kept in `img`'s element state.
#[derive(Default)]
pub(crate) struct FrameWake {
    due: Option<(Instant, Task<()>)>,
}

/// The soonest a view is woken after the frame it shows began: a frame of no
/// delay (a GIF saved with 0, which upstream's `img` moves on from at every
/// layout) still waits for the clock to move, so waking for it is never a
/// loop of its own. On a display that is about once a frame, as upstream.
const SOONEST: Duration = Duration::from_millis(1);

/// The time `img` reads to tell whether its frame's delay ran out.
pub(crate) fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// What `wake` does about a picture shown since `shown` (`img`'s
/// `last_frame_time`, `None` while it stands still) whose frame stays `delay`,
/// at `now`: when to wake its view, and since when the frame counts as
/// shown.
///
/// A frame that is already due past its time when laid out, which happens
/// when its row was kept from a layer, the thread was busy or the window
/// came back from the background, is shown from `now`: upstream's `img`
/// moves on one frame a layout, and waking at once for each frame it is
/// behind would play them all as fast as frames are drawn.
pub(crate) fn plan(
    shown: Option<Instant>,
    delay: Duration,
    now: Instant,
) -> Option<(Instant, Instant)> {
    let shown = shown?;
    let due = shown + delay;
    if due > now {
        Some((due, shown))
    } else {
        Some((now + delay, now))
    }
}

/// Called by `img` once it picked the frame to show, whose delay is `delay`,
/// in place of asking for an animation frame: keeps a wake for the view
/// being laid out at the time that frame is due to change, while the picture
/// moves (`last_frame_time` is set), and none while it stands still.
pub(crate) fn wake(
    wake: &mut FrameWake,
    last_frame_time: &mut Option<Instant>,
    delay: image::Delay,
    window: &mut Window,
    cx: &mut App,
) {
    let delay = Duration::from(delay).max(SOONEST);
    let Some((due, shown)) = plan(*last_frame_time, delay, now(cx)) else {
        wake.due = None;
        return;
    };
    *last_frame_time = Some(shown);
    if wake.due.as_ref().is_some_and(|(at, _)| *at == due) {
        return;
    }
    let view = window.current_view();
    let task = window.spawn(cx, async move |cx| {
        // A timer may end a little before the time it was set for: the view
        // is woken only once the frame is due, or the layout it renders
        // would keep the frame and wake nothing.
        loop {
            let left = due.saturating_duration_since(cx.background_executor().now());
            if left.is_zero() {
                break;
            }
            cx.background_executor().timer(left).await;
        }
        cx.update(move |window, cx| {
            if window.is_window_active() && !cx.reduce_motion() {
                cx.notify(view);
            }
        })
        .ok();
    });
    wake.due = Some((due, task));
}
