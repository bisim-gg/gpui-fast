//! What a glide does to its window (`bisim::smooth_scroll`): hover held
//! still under a still pointer for as long as the glide runs
//! (`holds_hover`, read by `fast::layers::hover_freeze`), drawn again once
//! after it settles, as after a notch, and given back at once to a pointer
//! that moves; and nothing left behind once the last glide settles, ends
//! with its area, or goes with its window: no frame asked for, no list
//! glide known.
//!
//! `fast::layers::hover_freeze` times the freeze after a wheel event on the
//! real clock, and the glides and its timer run on the test's. So these
//! tests let real time pass where a freeze must have run out: after the
//! last notch, for what holds hover to be the glide alone, and after the
//! glide settles, for the freeze it arms to run out.

use crate::bisim::smooth_scroll::{WheelScrolling, live_lists};
use crate::fast::layers::hover_freeze::{HOVER_FREEZE, frozen};
use crate::{
    AnyWindowHandle, AppContext as _, Context, InteractiveElement as _, IntoElement, ListAlignment,
    ListState, Modifiers, MouseMoveEvent, ParentElement as _, PlatformInput, Point, Render,
    ScrollDelta, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, TouchPhase, Window, WindowHandle, div, list, point, px, rgb,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

const AT_60_HZ: Duration = Duration::from_micros(16_667);
const ROWS: usize = 60;
/// A row's height.
const ROW: f64 = 20.;
/// The height of the div's area and of the list.
const HEIGHT: f32 = 200.;

/// The two kinds of scroll area a glide moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A div that scrolls, on the left.
    Div,
    /// A `list`, on the right.
    List,
}

impl Kind {
    /// Where the pointer stands over the area: over its second row.
    fn pointer(self) -> Point<crate::Pixels> {
        match self {
            Kind::Div => point(px(20.), px(30.)),
            Kind::List => point(px(220.), px(30.)),
        }
    }
}

type Hovers = Rc<RefCell<Vec<(Kind, usize, bool)>>>;

/// A div's scroll area and a `list` side by side, each of 60 rows 20 px
/// high in 200 px, every row telling `hovers` when its hover changes.
struct Rows {
    handle: ScrollHandle,
    list: ListState,
    hovers: Hovers,
    /// Whether the list is drawn: without it its state goes with the view's.
    list_shown: bool,
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = |kind: Kind, index: usize, hovers: &Hovers| {
            let hovers = hovers.clone();
            div()
                .id((if kind == Kind::Div { "row" } else { "item" }, index))
                .w(px(180.))
                .h(px(ROW as f32))
                .bg(rgb(0x100000 + index as u32 * 0x10))
                .on_hover(move |hovered, _, _| hovers.borrow_mut().push((kind, index, *hovered)))
        };
        let area = div()
            .id("area")
            .overflow_y_scroll()
            .track_scroll(&self.handle)
            .w(px(200.))
            .h(px(HEIGHT))
            .children((0..ROWS).map(|index| row(Kind::Div, index, &self.hovers)));
        let hovers = self.hovers.clone();
        let items = list(self.list.clone(), move |index, _, _| {
            row(Kind::List, index, &hovers).into_any_element()
        })
        .w(px(200.))
        .h(px(HEIGHT));
        let page = div().flex().size_full().bg(rgb(0xffffff)).child(area);
        if self.list_shown {
            page.child(items)
        } else {
            page
        }
    }
}

/// A window of [`Rows`], with hover held still under a still pointer as the
/// app has it, and the wheel, the clock and the frames it is driven by.
struct Pane {
    window: AnyWindowHandle,
    view: WindowHandle<Rows>,
    handle: ScrollHandle,
    list: ListState,
    hovers: Hovers,
}

impl Pane {
    fn open(cx: &mut TestAppContext) -> Self {
        cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
        let handle = ScrollHandle::new();
        let list = ListState::new(ROWS, ListAlignment::Top, px(100.)).measure_all();
        let hovers = Hovers::default();
        let view = cx.add_window({
            let (handle, list, hovers) = (handle.clone(), list.clone(), hovers.clone());
            move |_, _| Rows {
                handle,
                list,
                hovers,
                list_shown: true,
            }
        });
        let pane = Self {
            window: view.into(),
            view,
            handle,
            list,
            hovers,
        };
        cx.update_window(pane.window, |_, window, cx| {
            window.set_rem_size(px(15.));
            window.set_hover_freeze(true);
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        pane
    }

    /// Moves the pointer to `position`.
    fn point_at(&self, cx: &mut TestAppContext, position: Point<crate::Pixels>) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// The last row that heard it is hovered.
    fn last_hovered(&self) -> Option<(Kind, usize, bool)> {
        self.hovers.borrow().iter().rfind(|(_, _, on)| *on).copied()
    }

    /// A notch of `lines` over the area of `kind`, under the pointer.
    fn notch(&self, cx: &mut TestAppContext, kind: Kind, lines: f32) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: kind.pointer(),
                    delta: ScrollDelta::Lines(point(0., lines)),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
    }

    /// Lets 1/60 s pass and delivers the next frame.
    fn frame(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(AT_60_HZ);
        cx.update_window(self.window, |_, window, cx| {
            window.simulate_next_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Delivers frames until no glide is left. Returns how many it took.
    fn settle(&self, cx: &mut TestAppContext) -> usize {
        let mut frames = 0;
        while self.glides(cx) > 0 {
            self.frame(cx);
            frames += 1;
            assert!(frames < 200, "the glide never settled");
        }
        frames
    }

    fn glides(&self, cx: &mut TestAppContext) -> usize {
        cx.update_window(self.window, |_, window, _| window.bisim_wheel.glides())
            .unwrap()
    }

    /// How many callbacks wait for the next frame, and whether a tick does.
    fn queued(&self, cx: &mut TestAppContext) -> (usize, bool) {
        cx.update_window(self.window, |_, window, _| {
            (
                window.next_frame_callbacks.borrow().len(),
                window.bisim_wheel.tick_scheduled(),
            )
        })
        .unwrap()
    }

    fn frozen(&self, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.window, |_, window, _| frozen(window))
            .unwrap()
    }

    /// How many frames the window has drawn.
    fn draws(&self, cx: &mut TestAppContext) -> u64 {
        cx.update_window(self.window, |_, window, _| window.fast_layers.frame)
            .unwrap()
    }

    /// How far the area of `kind` is scrolled.
    fn scrolled(&self, kind: Kind) -> f64 {
        match kind {
            Kind::Div => -self.handle.offset().y.to_f64(),
            Kind::List => {
                let top = self.list.logical_scroll_top();
                top.item_ix as f64 * ROW + top.offset_in_item.to_f64()
            }
        }
    }

    /// The row of `kind` under the pointer at `y`, where the area stands.
    fn row_at(&self, kind: Kind, y: f64) -> usize {
        ((y + self.scrolled(kind)) / ROW).floor() as usize
    }

    /// Points at the second row of `kind`, checks that it heard it, and
    /// forgets what the rows heard so far.
    fn hover_second_row(&self, cx: &mut TestAppContext, kind: Kind) {
        self.point_at(cx, kind.pointer());
        assert_eq!(
            self.last_hovered(),
            Some((kind, 1, true)),
            "{kind:?}: the row under the pointer hears it"
        );
        self.hovers.borrow_mut().clear();
    }

    /// Three notches of three lines over `kind`, 50 ms apart: a glide of
    /// 300 px over about 330 ms. Then real time runs out the freeze the last
    /// notch began, so that only the glide holds hover from there.
    fn three_notches(&self, cx: &mut TestAppContext, kind: Kind) {
        for _ in 0..3 {
            self.notch(cx, kind, -3.);
            for _ in 0..3 {
                self.frame(cx);
            }
        }
        std::thread::sleep(HOVER_FREEZE + Duration::from_millis(10));
    }
}

/// While a glide of several notches runs under a still pointer, hover is
/// held still: no row it moves under the pointer, or out from under it,
/// hears of it, after the freeze of the last notch has run out too.
#[test]
fn a_glide_holds_hover_still_under_a_still_pointer() {
    for kind in [Kind::Div, Kind::List] {
        let mut cx = TestAppContext::single();
        let pane = Pane::open(&mut cx);
        pane.hover_second_row(&mut cx, kind);
        pane.three_notches(&mut cx, kind);
        assert!(pane.frozen(&mut cx), "{kind:?}: held while it glides");
        let from = pane.scrolled(kind);
        pane.settle(&mut cx);
        assert!(
            pane.scrolled(kind) - from > 3. * ROW,
            "{kind:?}: rows went on passing under the pointer: {from} to {}",
            pane.scrolled(kind)
        );
        assert!((pane.scrolled(kind) - 300.).abs() < 1e-3, "{kind:?}");
        assert_eq!(*pane.hovers.borrow(), vec![], "{kind:?}: no row heard");
    }
}

/// Once the glide settles, hover is held as after a notch: the frame it
/// lands in keeps it, and the window is drawn again once, 110 ms later
/// (`HOVER_FREEZE` and the timer's 10 ms), where hover follows the pointer
/// again: the row now under it hears it, the row it left hears that.
#[test]
fn hover_is_drawn_again_once_after_the_glide_settles() {
    for kind in [Kind::Div, Kind::List] {
        let mut cx = TestAppContext::single();
        let pane = Pane::open(&mut cx);
        pane.hover_second_row(&mut cx, kind);
        pane.three_notches(&mut cx, kind);
        pane.settle(&mut cx);
        assert_eq!(
            *pane.hovers.borrow(),
            vec![],
            "{kind:?}: held in the frame the glide lands in"
        );
        let drawn = pane.draws(&mut cx);

        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(pane.draws(&mut cx), drawn, "{kind:?}: not before 110 ms");
        assert_eq!(*pane.hovers.borrow(), vec![], "{kind:?}");

        std::thread::sleep(HOVER_FREEZE + Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        assert_eq!(pane.draws(&mut cx), drawn + 1, "{kind:?}: drawn once");
        assert!(!pane.frozen(&mut cx), "{kind:?}");
        let under = pane.row_at(kind, f64::from(kind.pointer().y.as_f32()));
        assert_eq!(under, 16, "{kind:?}");
        let heard = pane.hovers.borrow().clone();
        assert!(
            heard.contains(&(kind, under, true)) && heard.contains(&(kind, 1, false)),
            "{kind:?}: {heard:?}"
        );

        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(pane.draws(&mut cx), drawn + 1, "{kind:?}: and only once");
    }
}

/// A glide that ends while the freeze of its notch still holds (code set
/// the offset two frames in) leaves the redraw to that notch's own timer:
/// the window is drawn again once, and hover follows the pointer again.
#[test]
fn a_glide_ended_within_its_notchs_freeze_is_drawn_again_once() {
    let mut cx = TestAppContext::single();
    let pane = Pane::open(&mut cx);
    pane.hover_second_row(&mut cx, Kind::Div);
    let notched = std::time::Instant::now();
    pane.notch(&mut cx, Kind::Div, -3.);
    pane.frame(&mut cx);
    pane.frame(&mut cx);
    pane.handle.set_offset(point(px(0.), px(-50.)));
    pane.frame(&mut cx);
    assert_eq!(pane.glides(&mut cx), 0, "the offset set ended it");
    if notched.elapsed() >= HOVER_FREEZE {
        // The machine stalled past the notch's freeze on the real clock
        // while the test's clock stood still: not the case this tests.
        eprintln!("skipped: {:?} passed since the notch", notched.elapsed());
        return;
    }
    let drawn = pane.draws(&mut cx);

    std::thread::sleep(HOVER_FREEZE + Duration::from_millis(10));
    // Past the notch's timer, and past the one a glide settling later
    // would have armed.
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(pane.draws(&mut cx), drawn + 1, "drawn once");
    assert!(!pane.frozen(&mut cx));
    assert_eq!(pane.last_hovered(), Some((Kind::Div, 4, true)));

    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(pane.draws(&mut cx), drawn + 1, "and only once");
    assert_eq!(pane.queued(&mut cx), (0, false));
}

/// A pointer that moves while a glide runs hovers what is under it at once,
/// and hover follows the rows the glide moves under it from then on. The
/// glide goes on.
#[test]
fn a_pointer_that_moves_during_a_glide_hovers_at_once() {
    for kind in [Kind::Div, Kind::List] {
        let mut cx = TestAppContext::single();
        let pane = Pane::open(&mut cx);
        pane.hover_second_row(&mut cx, kind);
        pane.notch(&mut cx, kind, -3.);
        for _ in 0..4 {
            pane.frame(&mut cx);
        }
        assert!(pane.frozen(&mut cx));
        let moved = kind.pointer() + point(px(0.), px(60.));
        pane.point_at(&mut cx, moved);
        assert!(!pane.frozen(&mut cx), "{kind:?}: released at once");
        let under = pane.row_at(kind, f64::from(moved.y.as_f32()));
        assert_eq!(
            pane.last_hovered(),
            Some((kind, under, true)),
            "{kind:?}: the row under the moved pointer hears it"
        );
        assert_eq!(pane.glides(&mut cx), 1, "{kind:?}: the glide goes on");

        pane.settle(&mut cx);
        assert!((pane.scrolled(kind) - 100.).abs() < 1e-3, "{kind:?}");
        let now_under = pane.row_at(kind, f64::from(moved.y.as_f32()));
        assert!(now_under > under, "{kind:?}");
        assert_eq!(
            pane.last_hovered(),
            Some((kind, now_under, true)),
            "{kind:?}: hover followed the rows the glide moved"
        );
    }
}

/// When the last glide of a window settles, nothing is left: no frame asked
/// for, no tick waiting, no list glide known to `list_jumped`. Two areas of
/// one window glide at once, and two windows glide on their own.
#[test]
fn the_last_glide_to_settle_leaves_nothing_behind() {
    let mut cx = TestAppContext::single();
    let pane = Pane::open(&mut cx);
    pane.point_at(&mut cx, Kind::Div.pointer());
    pane.notch(&mut cx, Kind::Div, -3.);
    pane.frame(&mut cx);
    pane.notch(&mut cx, Kind::List, -5.);
    assert_eq!(pane.glides(&mut cx), 2);
    assert_eq!(live_lists(), 1);
    pane.settle(&mut cx);
    assert!((pane.scrolled(Kind::Div) - 100.).abs() < 1e-3);
    assert!((pane.scrolled(Kind::List) - 500. / 3.).abs() < 1e-3);
    assert_eq!(pane.queued(&mut cx), (0, false));
    assert_eq!(live_lists(), 0);
    // The timer hover was held with asks for no frame either.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(pane.queued(&mut cx), (0, false));

    let other = Pane::open(&mut cx);
    pane.notch(&mut cx, Kind::List, -3.);
    other.notch(&mut cx, Kind::List, 3.);
    other.notch(&mut cx, Kind::Div, -5.);
    assert_eq!(live_lists(), 1, "the other list stands at its top");
    while pane.glides(&mut cx) + other.glides(&mut cx) > 0 {
        cx.executor().advance_clock(AT_60_HZ);
        for pane in [&pane, &other] {
            cx.update_window(pane.window, |_, window, cx| {
                window.simulate_next_frame(cx);
            })
            .unwrap();
        }
        cx.run_until_parked();
    }
    for pane in [&pane, &other] {
        assert_eq!(pane.queued(&mut cx), (0, false));
    }
    assert!((pane.scrolled(Kind::List) - 500. / 3. - 100.).abs() < 1e-3);
    assert!((other.scrolled(Kind::Div) - 500. / 3.).abs() < 1e-3);
    assert_eq!(live_lists(), 0);
}

/// A list dropped during its glide (another channel opened) ends the glide
/// on the next frame, and a window closed during glides takes them with it:
/// either way no list glide stays known, and nothing waits for a frame.
#[test]
fn a_glide_that_ends_with_its_list_or_window_leaves_nothing_behind() {
    let mut cx = TestAppContext::single();
    let pane = Pane::open(&mut cx);
    pane.point_at(&mut cx, Kind::List.pointer());
    pane.notch(&mut cx, Kind::List, -3.);
    pane.frame(&mut cx);
    assert_eq!(live_lists(), 1);
    pane.view
        .update(&mut cx, |rows, _, cx| {
            rows.list_shown = false;
            rows.list = ListState::new(ROWS, ListAlignment::Top, px(0.));
            cx.notify();
        })
        .unwrap();
    let window = pane.window;
    drop(pane);
    cx.run_until_parked();
    cx.executor().advance_clock(AT_60_HZ);
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (glides, queued) = cx
        .update_window(window, |_, window, _| {
            (
                window.bisim_wheel.glides(),
                window.next_frame_callbacks.borrow().len(),
            )
        })
        .unwrap();
    assert_eq!((glides, queued), (0, 0));
    assert_eq!(live_lists(), 0);

    let pane = Pane::open(&mut cx);
    pane.notch(&mut cx, Kind::Div, -3.);
    pane.notch(&mut cx, Kind::List, -3.);
    pane.frame(&mut cx);
    assert_eq!(pane.glides(&mut cx), 2);
    assert_eq!(live_lists(), 1);
    cx.update_window(pane.window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(AT_60_HZ);
    cx.run_until_parked();
    assert!(cx.update_window(pane.window, |_, _, _| ()).is_err());
    assert_eq!(live_lists(), 0);
    // Its list moves as code says, with no glide to end.
    pane.list.scroll_by(px(10.));
}
