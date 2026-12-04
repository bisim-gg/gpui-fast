//! A pointer moving over a list's rows while a glide moves it
//! (`bisim::smooth_scroll`). Before a move over a scroll layer's content is
//! dispatched, `fast::layers::input` paints the layer again if it was shown
//! scrolled since it was painted, which each step of a glide does: the rows
//! are painted again for the moves once a glide, not on every frame of it.

use crate::bisim::smooth_scroll::WheelScrolling;
use crate::fast::layers::policy::{Decision, last_decision};
use crate::{
    AnyWindowHandle, AppContext as _, Context, InteractiveElement as _, IntoElement, ListAlignment,
    ListState, Modifiers, MouseMoveEvent, ParentElement as _, PlatformInput, Render, ScrollDelta,
    ScrollEvent, StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase, Window,
    div, list, point, px, rgb,
};
use std::time::Duration;

const AT_60_HZ: Duration = Duration::from_micros(16_667);
/// Rows 20 px high, each with a hitbox, in a list 200 px high.
const ROWS: usize = 60;

struct Rows(ListState);

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = list(self.0.clone(), |index, _, _| {
            div()
                .id(("row", index))
                .w(px(180.))
                .h(px(20.))
                .bg(rgb(0x100000 + index as u32 * 0x10))
                .on_click(|_, _, _| {})
                .into_any_element()
        })
        .w(px(200.))
        .h(px(200.));
        div().size_full().bg(rgb(0xffffff)).child(rows)
    }
}

/// A window holding a gliding list, and the pointer over it.
struct Pointed {
    window: AnyWindowHandle,
    list: ListState,
}

/// How often the window's scroll layers were painted again for input, and
/// how often one was demoted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counts {
    rebuilds: u64,
    demoted: u64,
}

impl Pointed {
    fn open(cx: &mut TestAppContext) -> Self {
        cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
        let list = ListState::new(ROWS, ListAlignment::Top, px(100.)).measure_all();
        let view = cx.add_window({
            let list = list.clone();
            move |_, _| Rows(list)
        });
        let window: AnyWindowHandle = view.into();
        cx.update_window(window, |_, window, cx| {
            window.set_hover_freeze(true);
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        Self { window, list }
    }

    /// Moves the pointer over the rows, `x` px from the list's start.
    fn move_to(&self, cx: &mut TestAppContext, x: f32) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x), px(30.)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// A notch of three lines down, where the pointer is.
    fn notch(&self, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            let position = window.mouse_position();
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(point(0., -3.)),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
    }

    fn frame(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(AT_60_HZ);
        cx.update_window(self.window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn glides(&self, cx: &mut TestAppContext) -> usize {
        cx.update_window(self.window, |_, window, _| window.bisim_wheel.glides())
            .unwrap()
    }

    /// How far the list is scrolled.
    fn y(&self) -> f64 {
        let top = self.list.logical_scroll_top();
        top.item_ix as f64 * 20. + top.offset_in_item.to_f64()
    }

    fn counts(&self, cx: &mut TestAppContext) -> Counts {
        cx.update_window(self.window, |_, window, _| {
            let stats = window.layout_stats();
            Counts {
                rebuilds: stats.layer_rebuilds_for_input,
                demoted: stats.layers_demoted,
            }
        })
        .unwrap()
    }

    /// What the list's scroll layer did in the last frame.
    fn decision(&self, cx: &mut TestAppContext) -> Option<Decision> {
        cx.update_window(self.window, |_, window, _| {
            let id = window
                .fast_layers
                .layers
                .keys()
                .find(|id| crate::fast::layers::invalidate::is_list(window, id))?;
            last_decision(window, id)
        })
        .unwrap()
    }

    /// Rolls `notches` notches 3 frames apart and draws frames until the
    /// glide settles, moving the pointer over the rows after each frame when
    /// `moving`. Returns what the layer did in each frame.
    fn glide(&self, cx: &mut TestAppContext, notches: usize, moving: bool) -> Vec<Decision> {
        let mut decisions = Vec::new();
        for f in 0..400 {
            if f % 3 == 0 && f / 3 < notches {
                self.notch(cx);
            } else if self.glides(cx) == 0 {
                break;
            }
            self.frame(cx);
            decisions.extend(self.decision(cx));
            if moving {
                self.move_to(cx, 20. + (f % 30) as f32 * 5.);
            }
        }
        decisions
    }
}

#[test]
fn a_pointer_moving_over_a_gliding_list_paints_it_again_once() {
    let mut cx = TestAppContext::single();
    let pointed = Pointed::open(&mut cx);
    pointed.move_to(&mut cx, 20.);
    // A still pointer: the glide composites the layer, which is painted
    // again for no input.
    let start = pointed.counts(&mut cx);
    let decisions = pointed.glide(&mut cx, 2, false);
    assert_eq!(pointed.y(), 200.);
    assert_eq!(pointed.counts(&mut cx), start);
    assert_eq!(
        decisions.last(),
        Some(&Decision::Composite),
        "{decisions:?}"
    );

    // The pointer moving over the rows all through a glide of 4 notches:
    // the rows are painted again for it once, and the layer is not demoted.
    let start = pointed.counts(&mut cx);
    let decisions = pointed.glide(&mut cx, 4, true);
    assert_eq!(pointed.y(), 600.);
    let counts = pointed.counts(&mut cx);
    assert!(
        counts.rebuilds - start.rebuilds <= 1,
        "{} rebuilds: {decisions:?}",
        counts.rebuilds - start.rebuilds
    );
    assert_eq!(counts.demoted, start.demoted);

    // The next glide, with the pointer still, composites the layer again.
    let decisions = pointed.glide(&mut cx, 2, false);
    assert_eq!(pointed.y(), 800.);
    assert_eq!(
        decisions.last(),
        Some(&Decision::Composite),
        "{decisions:?}"
    );
}
