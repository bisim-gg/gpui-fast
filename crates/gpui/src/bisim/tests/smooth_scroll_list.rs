//! Wheel glides in a `list` (`bisim::smooth_scroll::list_wheel`), frame by
//! frame: the smooth wheel's distance and Bisim Glide's motion, steps taken
//! from wherever the list stands (a prepend or a measurement during a
//! glide), a range only as long as the rows are measured, every `ListState`
//! method that moves the list ending a glide, the end of a list that follows
//! its tail, and wheel acceleration.

use crate::bisim::glide::{Glide, Notch};
use crate::bisim::smooth_scroll::{WheelAcceleration, WheelScrolling};
use crate::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Element as _, FollowMode,
    InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, PlatformInput, Point, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, Window, WindowHandle,
    canvas, div, list, point, px, rgb,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const AT_60_HZ: Duration = Duration::from_micros(16_667);
const AT_144_HZ: Duration = Duration::from_micros(6_944);
/// The period a frame is taken to be shown after its tick in tests: 1/60 s.
const PERIOD: Duration = Duration::from_nanos(16_666_667);
/// A pause longer than a spin's (400 ms): a glide after it starts afresh.
const PAUSE: Duration = Duration::from_millis(500);
/// The list's height, unless a test says otherwise.
const HEIGHT: f64 = 200.;
/// A row's height, unless a test says otherwise.
const ROW: f32 = 20.;
/// How far a list may stand from where a test expects it, its positions
/// being f32 sums of steps.
const NEAR: f64 = 1e-3;

/// A view with a list `height` px high whose rows are as tall as `heights`
/// says.
struct Chat {
    state: ListState,
    height: f64,
    heights: Rc<RefCell<Vec<f32>>>,
    /// When set, the first row prepainted asks the list, once, to show the
    /// 30 px above it, as a focused row's autoscroll does.
    autoscroll: Rc<Cell<bool>>,
    /// Whether each row has a hitbox, and tells `clicked` when the mouse
    /// goes down on it.
    clickable: bool,
    clicked: Rc<RefCell<Vec<usize>>>,
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let heights = self.heights.clone();
        let autoscroll = self.autoscroll.clone();
        let (clickable, clicked) = (self.clickable, self.clicked.clone());
        let height = self.height;
        div().size_full().bg(rgb(0xffffff)).child(
            list(self.state.clone(), move |index, _, _| {
                let height = heights.borrow().get(index).copied().unwrap_or(ROW);
                let autoscroll = autoscroll.clone();
                let row = div()
                    .w(px(180.))
                    .h(px(height))
                    .bg(rgb(0x100000 + (index as u32 % 256) * 0x10))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if autoscroll.replace(false) {
                                    window.request_autoscroll(Bounds::from_corners(
                                        point(bounds.left(), bounds.top() - px(30.)),
                                        point(bounds.right(), bounds.top()),
                                    ));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .size_full(),
                    );
                if clickable {
                    let clicked = clicked.clone();
                    row.id(("row", index))
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            clicked.borrow_mut().push(index)
                        })
                        .into_any()
                } else {
                    row.into_any()
                }
            })
            .w(px(200.))
            .h(px(height as f32)),
        )
    }
}

#[derive(Clone, Copy)]
struct Setup {
    rows: usize,
    alignment: ListAlignment,
    overdraw: f32,
    smooth: bool,
    /// The row the list starts at, before it is first drawn: the rows
    /// above it are then not measured.
    start: usize,
    /// Whether the rows have hitboxes, and tell when the mouse goes down.
    clickable: bool,
    /// The list's height.
    height: f64,
}

/// 200 rows of 20 px under the smooth wheel in a list 200 px high, 100 px
/// drawn beyond each edge.
const SETUP: Setup = Setup {
    rows: 200,
    alignment: ListAlignment::Top,
    overdraw: 100.,
    smooth: true,
    start: 0,
    clickable: false,
    height: HEIGHT,
};

/// A window with a list, and the wheel, the clock and the frames it is
/// driven by.
struct Scroller {
    window: AnyWindowHandle,
    view: WindowHandle<Chat>,
    state: ListState,
    height: f64,
    heights: Rc<RefCell<Vec<f32>>>,
    autoscroll: Rc<Cell<bool>>,
    /// How many times the list's scroll handler ran.
    handled: Rc<Cell<usize>>,
    /// The rows the mouse went down on, when they are clickable.
    clicked: Rc<RefCell<Vec<usize>>>,
}

impl Scroller {
    fn open(cx: &mut TestAppContext, setup: Setup) -> Self {
        if setup.smooth {
            cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
        }
        let state = ListState::new(setup.rows, setup.alignment, px(setup.overdraw));
        if setup.start > 0 {
            state.scroll_to(ListOffset {
                item_ix: setup.start,
                offset_in_item: px(0.),
            });
        }
        let handled = Rc::new(Cell::new(0));
        state.set_scroll_handler({
            let handled = handled.clone();
            move |_, _, _| handled.set(handled.get() + 1)
        });
        let heights = Rc::new(RefCell::new(vec![ROW; setup.rows]));
        let autoscroll = Rc::new(Cell::new(false));
        let clicked = Rc::<RefCell<Vec<usize>>>::default();
        let view = cx.add_window({
            let (state, heights, autoscroll, clicked) = (
                state.clone(),
                heights.clone(),
                autoscroll.clone(),
                clicked.clone(),
            );
            move |_, _| Chat {
                state,
                height: setup.height,
                heights,
                autoscroll,
                clickable: setup.clickable,
                clicked,
            }
        });
        let scroller = Self {
            window: view.into(),
            view,
            state,
            height: setup.height,
            heights,
            autoscroll,
            handled,
            clicked,
        };
        scroller.draw(cx);
        scroller
    }

    /// Builds and draws the whole window again, as any change does.
    fn draw(&self, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            window.set_rem_size(px(15.));
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn total(&self) -> f64 {
        self.heights.borrow().iter().map(|h| f64::from(*h)).sum()
    }

    /// Where the list's end stands.
    fn end(&self) -> f64 {
        (self.total() - self.height).max(0.)
    }

    /// How far the content is scrolled, from the top of the first row, by
    /// the row the list shows at its top and the heights the test gave its
    /// rows, whether the list measured them or not.
    fn y(&self) -> f64 {
        let top = self.state.logical_scroll_top();
        let heights = self.heights.borrow();
        let above: f64 = heights[..top.item_ix.min(heights.len())]
            .iter()
            .map(|h| f64::from(*h))
            .sum();
        (above + top.offset_in_item.to_f64()).min(self.end())
    }

    /// Puts the content `y` down from its top, as code would, and draws.
    fn scroll_to(&self, cx: &mut TestAppContext, y: f64) {
        let mut offset = ListOffset::default();
        let mut above = 0.;
        for height in self.heights.borrow().iter() {
            let height = f64::from(*height);
            if above + height > y {
                break;
            }
            above += height;
            offset.item_ix += 1;
        }
        offset.offset_in_item = px((y - above) as f32);
        self.state.scroll_to(offset);
        self.draw(cx);
    }

    fn wheel(&self, cx: &mut TestAppContext, delta: ScrollDelta, modifiers: Modifiers) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(20.), px(20.)),
                    delta,
                    modifiers,
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
    }

    /// A click of the left button at `position`.
    fn click(&self, cx: &mut TestAppContext, position: Point<crate::Pixels>) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// How many frames the window has drawn.
    fn draws(&self, cx: &mut TestAppContext) -> u64 {
        cx.update_window(self.window, |_, window, _| window.fast_layers.frame)
            .unwrap()
    }

    /// A notch of `lines` down (negative) or up (positive).
    fn notch(&self, cx: &mut TestAppContext, lines: f32) {
        self.wheel(
            cx,
            ScrollDelta::Lines(point(0., lines)),
            Modifiers::default(),
        );
    }

    /// Lets `interval` pass and delivers the next frame: what waits for it
    /// runs, then the window is drawn. Returns how many callbacks ran.
    fn frame(&self, cx: &mut TestAppContext, interval: Duration) -> usize {
        cx.executor().advance_clock(interval);
        let ran = cx
            .update_window(self.window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
        cx.run_until_parked();
        ran
    }

    /// Delivers frames until no glide is left. Returns how many it took.
    fn settle(&self, cx: &mut TestAppContext, interval: Duration) -> usize {
        let mut frames = 0;
        while self.glides(cx) > 0 {
            self.frame(cx, interval);
            frames += 1;
            assert!(frames < 400, "the glide never settled");
        }
        frames
    }

    fn glides(&self, cx: &mut TestAppContext) -> usize {
        cx.update_window(self.window, |_, window, _| window.bisim_wheel.glides())
            .unwrap()
    }

    fn targets(&self, cx: &mut TestAppContext) -> Vec<Point<f64>> {
        cx.update_window(self.window, |_, window, _| window.bisim_wheel.targets())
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
}

fn assert_near(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < NEAR,
        "{what}: {actual} where {expected} was expected"
    );
}

/// One notch glides a list 100 px on Bisim Glide: nothing moves as it is
/// dispatched, each frame stands where the glide is when the frame is shown
/// (less than a device pixel behind it, the step held until it is one), and
/// it lands on its target, in 10 frames at 60 Hz and 23 at 144 Hz, where a
/// step near the end is under a device pixel and held. Upstream's list
/// moves 60 px at once.
#[test]
fn a_notch_glides_a_list_frame_by_frame() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            smooth: false,
            ..SETUP
        },
    );
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    assert_near(scroller.y(), 1060., "upstream's notch");
    assert_eq!(scroller.queued(&mut cx), (0, false));

    for interval in [AT_60_HZ, AT_144_HZ] {
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(&mut cx, SETUP);
        scroller.scroll_to(&mut cx, 1000.);
        let start = cx.executor().now();
        scroller.notch(&mut cx, -3.);
        assert_eq!(scroller.y(), 1000., "nothing moves while it is dispatched");
        assert_eq!(scroller.queued(&mut cx), (1, true));

        let mut glide = Glide::new(start, None);
        glide.notch(&Notch {
            dispatched: start,
            delta: point(0., -100.),
            lo: point(f64::NEG_INFINITY, f64::NEG_INFINITY),
            hi: point(f64::INFINITY, f64::INFINITY),
        });
        let device_pixel = 0.5;
        let mut previous = 1000.;
        let mut frames = 0;
        let mut held = 0;
        loop {
            assert_eq!(scroller.frame(&mut cx, interval), 1, "one tick a frame");
            frames += 1;
            let on_glide = 1000. - glide.sample(cx.executor().now() + PERIOD, PERIOD).y;
            if glide.is_done() {
                assert_near(scroller.y(), 1100., "lands");
                break;
            }
            let y = scroller.y();
            assert!(y >= previous, "{interval:?}: moves one way");
            assert!(
                on_glide - y > -NEAR && on_glide - y < device_pixel,
                "{interval:?} at frame {frames}: {y} against the glide's {on_glide}"
            );
            if on_glide - y > NEAR {
                held += 1;
            }
            previous = y;
        }
        assert_eq!(frames, if interval == AT_60_HZ { 10 } else { 23 });
        if interval == AT_144_HZ {
            assert!(held > 0, "a step under a device pixel is held");
        }
        assert_eq!(scroller.glides(&mut cx), 0);
        assert_eq!(
            scroller.queued(&mut cx),
            (0, false),
            "no frame is asked for"
        );
        assert_eq!(scroller.frame(&mut cx, interval), 0);
        assert_near(scroller.y(), 1100., "stays");
    }
}

/// The smooth wheel's distance in a list too: five lines 166.67 px, a notch
/// that means a page 0.875 of the list's height, and four quarters of such
/// a notch, from a wheel with finer steps, the same.
#[test]
fn a_notch_moves_100_px_for_three_lines_in_a_list() {
    for (lines, notches, distance) in [
        (-5., 1, 500. / 3.),
        (-4_294_967_296., 1, 175.),
        (-1_073_741_824., 4, 175.),
    ] {
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(&mut cx, SETUP);
        scroller.scroll_to(&mut cx, 1000.);
        for _ in 0..notches {
            scroller.notch(&mut cx, lines);
            scroller.frame(&mut cx, AT_60_HZ);
        }
        scroller.settle(&mut cx, AT_60_HZ);
        assert_near(
            scroller.y(),
            1000. + distance,
            &format!("{notches} x {lines} lines"),
        );
    }
}

/// The list's scroll handler runs once for each frame that moved it, as it
/// runs once for each wheel event upstream.
#[test]
fn the_scroll_handler_runs_for_each_frame_that_moves() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    let handled = scroller.handled.get();
    scroller.notch(&mut cx, -3.);
    assert_eq!(scroller.handled.get(), handled, "not as it is dispatched");
    let mut moved = 0;
    while scroller.glides(&mut cx) > 0 {
        let before = scroller.y();
        scroller.frame(&mut cx, AT_144_HZ);
        if scroller.y() != before {
            moved += 1;
        }
    }
    assert!(moved > 20, "{moved} frames moved");
    assert_eq!(scroller.handled.get() - handled, moved);
}

/// A notch toward the edge a list stands at, with every row that way
/// measured, starts no glide: upstream's listener takes it, which moves
/// nothing but runs the scroll handler once, as it does upstream.
#[test]
fn a_notch_into_the_edge_a_list_stands_at_is_upstreams() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            rows: 60,
            overdraw: 2000.,
            ..SETUP
        },
    );
    let end = scroller.end();
    for (at, lines) in [(0., 3.), (end, -3.)] {
        scroller.scroll_to(&mut cx, at);
        let handled = scroller.handled.get();
        scroller.notch(&mut cx, lines);
        assert_eq!(scroller.glides(&mut cx), 0, "at {at}");
        assert_eq!(scroller.handled.get() - handled, 1, "at {at}");
        scroller.frame(&mut cx, AT_60_HZ);
        assert_near(scroller.y(), at, "stays");
    }
}

/// Notches during a glide add up, and a notch back turns it around in one
/// smooth turn.
#[test]
fn notches_add_up_and_a_notch_back_turns_a_list_around() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    for _ in 0..5 {
        scroller.notch(&mut cx, -3.);
        for _ in 0..3 {
            scroller.frame(&mut cx, AT_60_HZ);
        }
    }
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), 1500., "five notches");

    scroller.notch(&mut cx, -3.);
    for _ in 0..6 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    scroller.notch(&mut cx, 3.);
    let mut previous = scroller.y();
    let mut largest_step: f64 = 0.;
    while scroller.glides(&mut cx) > 0 {
        scroller.frame(&mut cx, AT_60_HZ);
        largest_step = largest_step.max((scroller.y() - previous).abs());
        previous = scroller.y();
    }
    assert_near(scroller.y(), 1500., "back where it began");
    assert!(largest_step < 16., "no jump: {largest_step}");
}

/// Rows prepended during a glide (older history loaded) keep the row the
/// list shows in place, with no jump, and the glide goes the rest of its
/// way through them.
#[test]
fn a_prepend_during_a_glide_keeps_the_shown_row_still() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    for _ in 0..4 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    let stood = scroller.y();
    assert!(stood > 1001. && stood < 1099., "{stood}");
    let row = scroller.state.logical_scroll_top().item_ix + 1;
    let top = scroller.state.bounds_for_item(row).unwrap().top();

    // 50 rows of 30 px, which the list has not measured.
    scroller.heights.borrow_mut().splice(0..0, [30.; 50]);
    scroller.state.splice(0..0, 50);
    scroller.draw(&mut cx);
    let prepended = 1500.;
    assert_near(scroller.y() - prepended, stood, "the row shown stays");
    assert_eq!(
        scroller.state.bounds_for_item(row + 50).unwrap().top(),
        top,
        "where it was drawn"
    );

    assert_eq!(scroller.glides(&mut cx), 1, "a splice does not end it");
    let mut previous = scroller.y();
    while scroller.glides(&mut cx) > 0 {
        scroller.frame(&mut cx, AT_60_HZ);
        assert!(scroller.y() >= previous && scroller.y() - previous < 16.);
        previous = scroller.y();
    }
    assert_near(scroller.y() - prepended, 1100., "the rest of its way");
}

/// Rows measured again during a glide (`remeasure`, `remeasure_items`) do
/// not end it.
#[test]
fn measuring_rows_again_does_not_end_a_glide() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    for _ in 0..3 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    scroller.state.remeasure();
    scroller.frame(&mut cx, AT_60_HZ);
    scroller.state.remeasure_items(40..60);
    scroller.frame(&mut cx, AT_60_HZ);
    assert_eq!(scroller.glides(&mut cx), 1);
    scroller.settle(&mut cx, AT_60_HZ);
    assert!(
        (scroller.y() - 1100.).abs() < 0.01,
        "lands: {}",
        scroller.y()
    );
}

/// Opened far down a list that measures only what it draws, with 30 px
/// drawn beyond its edges, the rows above are unmeasured but two: the list
/// knows of 40 px of room up. A notch up still glides its whole 100 px, its
/// target not clamped to what is measured, the rows coming in measured as
/// it goes.
#[test]
fn a_glide_up_into_unmeasured_rows_is_not_cut_short() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            overdraw: 30.,
            start: 100,
            ..SETUP
        },
    );
    assert_near(scroller.y(), 2000., "where it opened");
    let known = scroller.state.scroll_px_offset_for_scrollbar().y.to_f64();
    assert!(-known < 100., "{} px of room up is measured", -known);
    scroller.notch(&mut cx, 3.);
    assert_eq!(scroller.targets(&mut cx), vec![point(0., 100.)]);
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), 1900., "the whole notch");
}

/// In that list, two notches up (past the 40 px measured) and a notch back
/// during their glide: the notch back turns the glide around. The old
/// target is first brought within the room measured, so the notch back is
/// not eaten by a target the measured rows do not reach: the glide ends
/// below where it stood, not 100 px short of 200 px up.
#[test]
fn a_notch_back_over_unmeasured_rows_is_clamped_not_eaten() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            overdraw: 30.,
            start: 100,
            ..SETUP
        },
    );
    for _ in 0..2 {
        scroller.notch(&mut cx, 3.);
    }
    assert_eq!(scroller.targets(&mut cx), vec![point(0., 200.)]);
    for _ in 0..2 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    let stood = scroller.y();
    assert!(stood < 1999. && stood > 1950., "{stood}");
    scroller.notch(&mut cx, -3.);
    scroller.settle(&mut cx, AT_60_HZ);
    let y = scroller.y();
    assert!(
        y > stood && y < stood + 100.,
        "turned around: {y} after standing at {stood}"
    );
}

/// A fast spin up into rows not measured yet, a notch every frame, whose
/// target runs far ahead of the rows measured, then the wheel's chatter (a
/// notch back 8 ms after the last): the chatter is added, as everywhere,
/// and the list rests at the notches' sum, as one whose rows are all
/// measured does. It does not count as a turn, which would first bring the
/// old target back within the rows measured.
#[test]
fn the_wheels_chatter_over_unmeasured_rows_is_added() {
    for overdraw in [30., 4000.] {
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(
            &mut cx,
            Setup {
                overdraw,
                start: 100,
                ..SETUP
            },
        );
        assert_near(scroller.y(), 2000., "where it opened");
        for notch in 0..10 {
            if notch > 0 {
                scroller.frame(&mut cx, AT_60_HZ);
            }
            scroller.notch(&mut cx, 3.);
        }
        cx.executor().advance_clock(Duration::from_millis(8));
        scroller.notch(&mut cx, -3.);
        scroller.settle(&mut cx, AT_60_HZ);
        assert_near(scroller.y(), 1100., &format!("overdraw {overdraw}"));
    }
}

/// The glide's end is clamped to the list's range when every row that way
/// is measured: a fling into the end eases into it. A small notch back
/// right after (a twentieth of a line, 1.67 px) waits while its step would
/// leave the list within 1.5 px of the end it leaves, two frames, and lands
/// on its third.
#[test]
fn a_fling_eases_into_the_end_of_a_measured_list() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            rows: 60,
            overdraw: 2000.,
            ..SETUP
        },
    );
    let end = scroller.end();
    scroller.scroll_to(&mut cx, end - 50.);
    for _ in 0..5 {
        scroller.notch(&mut cx, -3.);
        scroller.frame(&mut cx, AT_60_HZ);
    }
    assert_eq!(scroller.targets(&mut cx), vec![point(0., -50.)]);
    let mut previous = scroller.y();
    while scroller.glides(&mut cx) > 0 {
        scroller.frame(&mut cx, AT_60_HZ);
        assert!(scroller.y() >= previous && scroller.y() <= end);
        previous = scroller.y();
    }
    assert_near(scroller.y(), end, "eased into the end");
    scroller.notch(&mut cx, 0.05);
    for frame in 1..=2 {
        scroller.frame(&mut cx, AT_60_HZ);
        assert_eq!(scroller.y(), end, "held on frame {frame}");
    }
    scroller.frame(&mut cx, AT_60_HZ);
    assert_eq!(scroller.glides(&mut cx), 0);
    assert_near(scroller.y(), end - 5. / 3., "a small notch back");
    scroller.notch(&mut cx, 3.);
    scroller.frame(&mut cx, AT_60_HZ);
    assert!(scroller.y() < end - 10., "a notch back moves at once");
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), end - 5. / 3. - 100., "a notch back");
}

/// A notch back a few pixels before a fling settles into an edge turns it
/// around, to where the notch points from the edge: the glide is not ended
/// by the edge with its notch eaten.
#[test]
fn a_notch_back_as_a_fling_reaches_an_edge_is_not_eaten() {
    for up in [false, true] {
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(
            &mut cx,
            Setup {
                rows: 60,
                overdraw: 2000.,
                ..SETUP
            },
        );
        let end = scroller.end();
        let (start, edge, lines) = if up {
            (150., 0., 3.)
        } else {
            (end - 150., end, -3.)
        };
        scroller.scroll_to(&mut cx, start);
        for _ in 0..2 {
            scroller.notch(&mut cx, lines);
        }
        for _ in 0..10 {
            scroller.frame(&mut cx, AT_60_HZ);
        }
        let gap = (scroller.y() - edge).abs();
        assert!(gap > 1. && gap < 10., "up {up}: {gap} px from the edge");
        scroller.notch(&mut cx, -lines);
        scroller.settle(&mut cx, AT_60_HZ);
        let back = if up { 100. } else { end - 100. };
        assert_near(scroller.y(), back, &format!("up {up}: turned around"));
    }
}

/// Every `ListState` method that moves the list, called during a glide,
/// ends it before its next step, and the position it set stays; so does a
/// focused row revealed as the list is prepainted. A notch that comes after
/// code that set the list's position at once, before the next frame, glides
/// one notch from where the code put the list: it starts a new glide, and is
/// not lost with the old one. (The others leave the position to the next
/// layout: `reset`, `scroll_to_end`, `set_follow_mode`, the deferred
/// `scroll_to_reveal_item` and `set_offset_from_scrollbar` past what is
/// measured.)
#[test]
fn code_that_moves_a_list_ends_its_glide() {
    type Jump = fn(&Scroller, &mut TestAppContext);
    let jumps: [(&str, Jump, Option<f64>); 9] = [
        ("reset", |s, _| s.state.reset(200), Some(0.)),
        ("scroll_by", |s, _| s.state.scroll_by(px(30.)), None),
        ("scroll_to_end", |s, _| s.state.scroll_to_end(), Some(3800.)),
        (
            "set_follow_mode",
            |s, _| s.state.set_follow_mode(FollowMode::Tail),
            Some(3800.),
        ),
        (
            "scroll_to",
            |s, _| {
                s.state.scroll_to(ListOffset {
                    item_ix: 10,
                    offset_in_item: px(5.),
                })
            },
            Some(205.),
        ),
        (
            "scroll_to_reveal_item",
            |s, _| s.state.scroll_to_reveal_item(80),
            None,
        ),
        (
            "scrollbar_drag_started",
            |s, _| s.state.scrollbar_drag_started(),
            None,
        ),
        (
            "set_offset_from_scrollbar",
            |s, _| s.state.set_offset_from_scrollbar(point(px(0.), px(-700.))),
            None,
        ),
        (
            "autoscroll",
            |s, cx| {
                s.autoscroll.set(true);
                s.draw(cx);
            },
            None,
        ),
    ];
    let mut sets = Vec::new();
    for (name, jump, expected) in jumps {
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(&mut cx, SETUP);
        scroller.scroll_to(&mut cx, 1000.);
        scroller.notch(&mut cx, -3.);
        for _ in 0..4 {
            scroller.frame(&mut cx, AT_60_HZ);
        }
        let stood = scroller.y();
        assert!(stood > 1001. && stood < 1099., "{name}: {stood}");
        jump(&scroller, &mut cx);
        scroller.frame(&mut cx, AT_60_HZ);
        assert_eq!(scroller.glides(&mut cx), 0, "{name} ended the glide");
        scroller.draw(&mut cx);
        let set = scroller.y();
        let expected = expected.unwrap_or(match name {
            "scroll_by" => stood + 30.,
            "scrollbar_drag_started" => stood,
            _ => set,
        });
        assert_near(set, expected, name);
        if name != "scrollbar_drag_started" {
            assert!((set - stood).abs() > 1., "{name} moved the list: {set}");
        }
        if name == "autoscroll" {
            assert!(set < stood - 29., "{name}: {set} after {stood}");
        }
        for _ in 0..15 {
            scroller.frame(&mut cx, AT_60_HZ);
        }
        assert_near(scroller.y(), set, name);
        assert_eq!(scroller.queued(&mut cx), (0, false), "{name}");
        sets.push(set);
    }

    // The same, with a notch down dispatched after the code and before the
    // next frame, for the code that sets the position at once.
    let at_once = [
        "scroll_by",
        "scroll_to",
        "scrollbar_drag_started",
        "autoscroll",
    ];
    for ((name, jump, _), set) in jumps.into_iter().zip(sets) {
        if !at_once.contains(&name) {
            continue;
        }
        let mut cx = TestAppContext::single();
        let scroller = Scroller::open(&mut cx, SETUP);
        scroller.scroll_to(&mut cx, 1000.);
        scroller.notch(&mut cx, -3.);
        for _ in 0..4 {
            scroller.frame(&mut cx, AT_60_HZ);
        }
        jump(&scroller, &mut cx);
        scroller.notch(&mut cx, -3.);
        assert_eq!(scroller.targets(&mut cx), vec![point(0., -100.)], "{name}");
        scroller.settle(&mut cx, AT_60_HZ);
        assert_near(scroller.y(), set + 100., &format!("{name}, then a notch"));
    }
}

/// A list that follows its tail, at its end, at 144 frames a second and a
/// scale of 1.5. A notch up glides exactly 100 px, its first step held
/// until it takes the list more than 1.5 px from the end (the list's tail
/// rule re-follows the end within a pixel), and ends following on that
/// first step. A notch down glides back and follows again. A row appended
/// during a glide down is followed: the glide ends on the new end, still
/// following.
#[test]
fn a_list_that_follows_its_tail_glides_away_and_back() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            rows: 60,
            overdraw: 2000.,
            ..SETUP
        },
    );
    cx.test_window(scroller.window)
        .simulate_scale_factor_change(1.5);
    scroller.state.set_follow_mode(FollowMode::Tail);
    scroller.draw(&mut cx);
    assert!(scroller.state.is_following_tail());
    let end = scroller.end();
    assert_near(scroller.y(), end, "at the end");

    scroller.notch(&mut cx, 3.);
    let mut first_step = None;
    while scroller.glides(&mut cx) > 0 {
        scroller.frame(&mut cx, AT_144_HZ);
        if first_step.is_none() && scroller.y() < end {
            first_step = Some(end - scroller.y());
            assert!(!scroller.state.is_following_tail(), "stops following");
        }
    }
    let first_step = first_step.unwrap();
    assert!(first_step > 1.5, "first step {first_step}");
    assert_near(scroller.y(), end - 100., "no step lost to the tail rule");

    scroller.notch(&mut cx, -3.);
    scroller.settle(&mut cx, AT_144_HZ);
    scroller.draw(&mut cx);
    assert_near(scroller.y(), end, "back at the end");
    assert!(scroller.state.is_following_tail(), "following again");

    scroller.notch(&mut cx, 3.);
    scroller.settle(&mut cx, AT_144_HZ);
    scroller.notch(&mut cx, -3.);
    for _ in 0..8 {
        scroller.frame(&mut cx, AT_144_HZ);
    }
    scroller.heights.borrow_mut().push(40.);
    scroller.state.splice(60..60, 1);
    scroller.settle(&mut cx, AT_144_HZ);
    scroller.draw(&mut cx);
    assert_near(scroller.y(), end + 40., "on the new end");
    assert!(scroller.state.is_following_tail(), "still following");
}

/// At the end of a list that follows its tail, at 144 frames a second and a
/// scale of 1.5, a small notch up (1.67 px) waits five frames, while its
/// step would leave the list within 1.5 px of the end (where the tail rule
/// would take it back), and lands whole on the sixth, no longer following.
#[test]
fn a_small_notch_waits_to_leave_the_end_a_list_follows() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            rows: 60,
            overdraw: 2000.,
            ..SETUP
        },
    );
    cx.test_window(scroller.window)
        .simulate_scale_factor_change(1.5);
    scroller.state.set_follow_mode(FollowMode::Tail);
    scroller.draw(&mut cx);
    let end = scroller.end();
    scroller.notch(&mut cx, 0.05);
    for frame in 1..=5 {
        scroller.frame(&mut cx, AT_144_HZ);
        assert_eq!(scroller.y(), end, "held on frame {frame}");
        assert!(scroller.state.is_following_tail());
    }
    scroller.frame(&mut cx, AT_144_HZ);
    assert_eq!(scroller.glides(&mut cx), 0);
    scroller.draw(&mut cx);
    assert_near(scroller.y(), end - 5. / 3., "the whole notch");
    assert!(!scroller.state.is_following_tail());
}

/// A bottom-aligned list at its end keeps no anchor (its state stands past
/// its last row): a notch up still glides 100 px.
#[test]
fn a_bottom_aligned_list_glides_up_from_its_end() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(
        &mut cx,
        Setup {
            rows: 60,
            alignment: ListAlignment::Bottom,
            ..SETUP
        },
    );
    let end = scroller.end();
    assert_near(scroller.y(), end, "at the end");
    scroller.notch(&mut cx, 3.);
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), end - 100., "a notch up");
    scroller.notch(&mut cx, -3.);
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), end, "back");
}

/// With motion reduced a notch moves 100 px at once; set during a glide, the
/// glide lands on the next frame.
#[test]
fn reduced_motion_moves_a_list_at_once() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    cx.update(|cx| cx.set_reduce_motion(true));
    scroller.notch(&mut cx, -3.);
    assert_near(scroller.y(), 1100., "at once");
    assert_eq!(scroller.queued(&mut cx), (0, false));

    cx.update(|cx| cx.set_reduce_motion(false));
    scroller.notch(&mut cx, -3.);
    for _ in 0..3 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    assert!(scroller.y() < 1150.);
    cx.update(|cx| cx.set_reduce_motion(true));
    scroller.frame(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), 1200., "landed");
    assert_eq!(scroller.glides(&mut cx), 0);
}

/// A precise scroll over a gliding list stops the glide where it stands
/// and moves the list by its own pixels at once; a wheel with Ctrl moves
/// upstream's distance at once.
#[test]
fn precise_scrolls_and_ctrl_wheel_move_a_list_at_once() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    for _ in 0..4 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    let stood = scroller.y();
    scroller.wheel(
        &mut cx,
        ScrollDelta::Pixels(point(px(0.), px(-10.))),
        Modifiers::default(),
    );
    assert_eq!(scroller.glides(&mut cx), 0);
    assert_near(scroller.y(), stood + 10., "one to one");
    for _ in 0..15 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    assert_near(scroller.y(), stood + 10., "stays");

    let control = Modifiers {
        control: true,
        ..Default::default()
    };
    scroller.draw(&mut cx);
    let y = scroller.y();
    scroller.wheel(&mut cx, ScrollDelta::Lines(point(0., -3.)), control);
    assert_near(scroller.y(), y + 60., "upstream's");
    assert_eq!(scroller.queued(&mut cx), (0, false));
}

/// When the app goes back to upstream's wheel during a glide, it lands on
/// the next frame; a notch before that frame stops it where it stands and
/// moves upstream's distance from there.
#[test]
fn switching_to_instant_lands_or_stops_a_list_glide() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    for _ in 0..4 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    cx.update(|cx| cx.set_global(WheelScrolling::Instant));
    scroller.frame(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), 1100., "landed");
    assert_eq!(scroller.glides(&mut cx), 0);

    cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
    scroller.notch(&mut cx, -3.);
    for _ in 0..4 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    let stood = scroller.y();
    cx.update(|cx| cx.set_global(WheelScrolling::Instant));
    scroller.notch(&mut cx, -3.);
    assert_eq!(scroller.glides(&mut cx), 0);
    assert_near(scroller.y(), stood + 60., "upstream's from where it stood");
}

/// A list dropped during its glide (another channel opened) ends the glide
/// on the next frame, and a closed window takes its glides with it.
#[test]
fn a_list_glide_ends_with_its_list_or_window() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    scroller.frame(&mut cx, AT_60_HZ);
    let (window, view) = (scroller.window, scroller.view);
    drop(scroller);
    view.update(&mut cx, |chat, _, cx| {
        chat.state = ListState::new(10, ListAlignment::Top, px(0.));
        cx.notify();
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(AT_60_HZ);
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    let left = cx
        .update_window(window, |_, window, _| window.bisim_wheel.glides())
        .unwrap();
    assert_eq!(left, 0);

    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.notch(&mut cx, -3.);
    scroller.frame(&mut cx, AT_60_HZ);
    cx.update_window(scroller.window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(AT_60_HZ);
    cx.run_until_parked();
    assert!(cx.update_window(scroller.window, |_, _, _| ()).is_err());
    // Its list moves as code says, with no glide to end.
    scroller.state.scroll_to(ListOffset::default());
}

/// The trace logs a list's notches, steps and ends without failing.
#[test]
fn a_traced_list_glide_runs_as_one_that_is_not() {
    crate::bisim::smooth_scroll::force_trace(true);
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    scroller.scroll_to(&mut cx, 1000.);
    scroller.notch(&mut cx, -3.);
    scroller.frame(&mut cx, AT_60_HZ);
    scroller.notch(&mut cx, -3.);
    scroller.settle(&mut cx, AT_60_HZ);
    scroller.notch(&mut cx, 3.);
    scroller.frame(&mut cx, AT_60_HZ);
    scroller.state.scroll_by(px(1.));
    scroller.frame(&mut cx, AT_60_HZ);
    crate::bisim::smooth_scroll::force_trace(false);
    assert_eq!(scroller.glides(&mut cx), 0);
}

/// Glides a list (of `setup`, hover held still as the app has it when
/// `freeze`) in a window with scroll layers and in one without through the
/// same frames, at `scale`: `glides` glides from 1000 px down, each of a
/// notch of `lines` half a frame before its first frame. Checks that every
/// frame draws and hit tests the same in both and that each glide lands
/// exactly. Returns whether each frame of the last glide composited the list
/// on its layer.
fn list_glide_on_layers(
    setup: Setup,
    scale: f32,
    glides: usize,
    lines: f32,
    freeze: bool,
) -> Vec<bool> {
    let mut cx = TestAppContext::single();
    let (layered, plain) = (
        Scroller::open(&mut cx, setup),
        Scroller::open(&mut cx, setup),
    );
    for (scroller, layers) in [(&layered, true), (&plain, false)] {
        cx.test_window(scroller.window)
            .simulate_scale_factor_change(scale);
        cx.update_window(scroller.window, |_, window, _| {
            window.set_scroll_layers(layers);
            if freeze {
                window.set_hover_freeze(true);
            }
        })
        .unwrap();
        scroller.scroll_to(&mut cx, 1000.);
    }
    let mut composited = Vec::new();
    for _ in 0..glides {
        let lands = layered.y() - f64::from(lines) * 100. / 3.;
        // The windows share the clock: each glide comes after a pause, for
        // both to glide afresh, on the same frames.
        let [layered_frames, plain_frames] = [&layered, &plain].map(|scroller| {
            cx.executor().advance_clock(PAUSE);
            list_glide_frames(&mut cx, scroller, lines)
        });
        assert_eq!(layered_frames.len(), plain_frames.len(), "scale {scale}");
        for (frame, (layered, plain)) in layered_frames.iter().zip(&plain_frames).enumerate() {
            assert_eq!(layered.0, plain.0, "scale {scale}, frame {}", frame + 1);
        }
        composited = layered_frames.iter().map(|frame| frame.1).collect();
        assert_near(layered.y(), lands, "lands with layers");
        assert_near(plain.y(), lands, "lands without");
    }
    composited
}

/// Runs frames at 60 Hz over `scroller` until its glide settles, with a
/// notch of `lines` half a frame before the first, in its update, as a
/// window draws them. Checks that each frame runs the glide's tick and
/// nothing else that waits for a frame (an animation frame asked for would),
/// that nothing asks for the window to be drawn again whole (`refresh`), and
/// that the window is drawn once in a frame that moves the list to another
/// device pixel or lands it, and not at all in one whose step waits. Returns
/// what each frame drawn painted and hit tested, and whether it composited
/// the list on its scroll layer.
fn list_glide_frames(
    cx: &mut TestAppContext,
    scroller: &Scroller,
    lines: f32,
) -> Vec<(Vec<String>, bool)> {
    let pixel = |cx: &mut TestAppContext| {
        let scale = cx
            .update_window(scroller.window, |_, window, _| window.scale_factor())
            .unwrap();
        crate::util::round_half_toward_zero(scroller.y() as f32 * scale)
    };
    let mut frames = Vec::new();
    let mut ticks = 0;
    while ticks == 0 || scroller.glides(cx) > 0 {
        let notch = ticks == 0;
        ticks += 1;
        let drawn_before = scroller.draws(cx);
        let (pixel_before, y_before) = (pixel(cx), scroller.y());
        cx.executor()
            .advance_clock(if notch { AT_60_HZ / 2 } else { AT_60_HZ });
        let (ran, refreshing) = cx
            .update_window(scroller.window, |_, window, cx| {
                if notch {
                    window.dispatch_event(
                        PlatformInput::Scroll(ScrollEvent {
                            position: point(px(20.), px(20.)),
                            delta: ScrollDelta::Lines(point(0., lines)),
                            touch_phase: TouchPhase::Moved,
                            ..Default::default()
                        }),
                        cx,
                    );
                    cx.background_executor().advance_clock(AT_60_HZ / 2);
                }
                let ran = window.simulate_next_frame(cx);
                (ran, window.refreshing)
            })
            .unwrap();
        assert_eq!(ran, 1, "frame {ticks}: the tick alone");
        assert!(!refreshing, "frame {ticks}: not drawn whole");
        cx.run_until_parked();
        let drawn = scroller.draws(cx) - drawn_before;
        let landed = scroller.glides(cx) == 0 && scroller.y() != y_before;
        let expected = u64::from(pixel(cx) != pixel_before || landed);
        assert_eq!(drawn, expected, "frame {ticks}: drawn {drawn} times");
        assert!(ticks < 100, "the glide never settled");
        if drawn == 0 {
            continue;
        }
        let frame = cx
            .update_window(scroller.window, |_, window, _| {
                let on_layer = window
                    .fast_layers
                    .scrolls
                    .containers()
                    .find(|id| crate::fast::layers::invalidate::is_list(window, id))
                    .cloned()
                    .is_some_and(|id| {
                        crate::fast::layers::policy::last_decision(window, &id)
                            == Some(crate::fast::layers::policy::Decision::Composite)
                    });
                let mut drawn = window.painted_primitives();
                drawn.extend(super::smooth_scroll_div::hits(
                    window,
                    [(20., 10.), (100., 105.), (20., 195.), (190., 50.)],
                ));
                (drawn, on_layer)
            })
            .unwrap();
        frames.push(frame);
    }
    frames
}

/// A list's glide frames are frames that only scrolled: after the two that
/// promote it to a scroll layer, each composites the layer, and each draws
/// what a window without layers draws, at scales of 2 and 1.5.
#[test]
fn a_list_glide_composites_on_its_layer() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    for scale in [2., 1.5] {
        let composited = list_glide_on_layers(SETUP, scale, 2, -5., false);
        let frames = composited.len();
        let composited = composited.iter().filter(|c| **c).count();
        assert!(
            frames >= 10 && composited >= frames - 2,
            "scale {scale}: {composited} of {frames} frames composited"
        );
    }
}

/// One notch of three lines glides a list 100 px in 10 frames drawn at
/// 60 Hz, with hover held still as the app has it, over rows with
/// hitboxes. Each frame runs the glide's tick and nothing else, none is
/// drawn whole, and each draws and hit tests what a window without layers
/// does. Every frame after the two that promote the list to a scroll layer
/// composites it, from rest and on the next notch.
#[test]
fn a_notch_composites_a_list_after_promotion() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let clickable = Setup {
        clickable: true,
        ..SETUP
    };
    for scale in [2., 1.5] {
        for glides in [1, 2] {
            let composited = list_glide_on_layers(clickable, scale, glides, -3., true);
            assert_eq!(composited.len(), 10, "scale {scale}, glide {glides}");
            let promoting = if glides == 1 { 2 } else { 0 };
            assert!(
                composited[..promoting].iter().all(|c| !*c)
                    && composited[promoting..].iter().all(|c| *c),
                "scale {scale}, glide {glides}: {composited:?}"
            );
        }
    }
}

/// What listeners see: after each frame of a list's glide, a click reaches
/// the row drawn under it, the same row with scroll layers as without, at
/// scales of 2 and 1.5.
#[test]
fn a_click_during_a_list_glide_reaches_the_row_drawn_under_it() {
    let clickable = Setup {
        clickable: true,
        ..SETUP
    };
    let points = [(20., 10.), (100., 105.), (20., 195.)];
    for scale in [2., 1.5] {
        let mut cx = TestAppContext::single();
        let scrollers = [true, false].map(|layers| {
            let scroller = Scroller::open(&mut cx, clickable);
            cx.test_window(scroller.window)
                .simulate_scale_factor_change(scale);
            cx.update_window(scroller.window, |_, window, _| {
                window.set_scroll_layers(layers)
            })
            .unwrap();
            scroller.scroll_to(&mut cx, 1000.);
            scroller.notch(&mut cx, -3.);
            scroller
        });
        let mut frames = 0;
        while scrollers
            .iter()
            .any(|scroller| scroller.glides(&mut cx) > 0)
        {
            cx.executor().advance_clock(AT_60_HZ);
            for scroller in &scrollers {
                cx.update_window(scroller.window, |_, window, cx| {
                    window.simulate_next_frame(cx);
                })
                .unwrap();
            }
            cx.run_until_parked();
            let [layered, plain] = scrollers.each_ref().map(|scroller| {
                scroller.clicked.borrow_mut().clear();
                for (x, y) in points {
                    scroller.click(&mut cx, point(px(x), px(y)));
                }
                scroller.clicked.borrow().clone()
            });
            assert_eq!(layered.len(), points.len(), "scale {scale}, frame {frames}");
            assert_eq!(layered, plain, "scale {scale}, frame {frames}");
            frames += 1;
            assert!(frames < 100, "the glide never settled");
        }
        for scroller in &scrollers {
            assert_near(scroller.y(), 1100., "lands");
            scroller.clicked.borrow_mut().clear();
            for (x, y) in points {
                scroller.click(&mut cx, point(px(x), px(y)));
            }
            assert_eq!(
                *scroller.clicked.borrow(),
                vec![55, 60, 64],
                "scale {scale}"
            );
        }
    }
}

/// How long each glide's running plan lasts, in seconds, on its y axis.
fn plan_seconds(scroller: &Scroller, cx: &mut TestAppContext) -> Vec<f64> {
    cx.update_window(scroller.window, |_, window, _| {
        window
            .bisim_wheel
            .plans()
            .iter()
            .map(|(_, seconds)| seconds.y)
            .collect()
    })
    .unwrap()
}

/// A glide that settles leaves the pace of its notches for the next glide
/// of its list while the list stands where it left it: a notch 167 ms after
/// the last pushes for 267 ms, not 200. Code that moves the list, or a
/// pause longer than a spin's, leaves none.
#[test]
fn a_settled_list_glide_leaves_its_pace_for_the_next() {
    let mut cx = TestAppContext::single();
    let scroller = Scroller::open(&mut cx, SETUP);
    let kept = |cx: &mut TestAppContext| {
        cx.update_window(scroller.window, |_, window, _| window.bisim_wheel.kept())
            .unwrap()
    };
    scroller.scroll_to(&mut cx, 1000.);
    let pushes_for = |cx: &mut TestAppContext, expected: f64, what: &str| {
        let seconds = plan_seconds(&scroller, cx);
        assert!(
            seconds.len() == 1 && (seconds[0] - expected).abs() < 1e-4,
            "{what}: {seconds:?}"
        );
    };
    scroller.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.2, "from rest");
    assert_eq!(scroller.settle(&mut cx, AT_60_HZ), 10);
    assert_eq!(kept(&mut cx), 1);
    scroller.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.266_67, "at the pace of the last");
    scroller.settle(&mut cx, AT_60_HZ);
    assert_near(scroller.y(), 1200., "two notches");

    cx.executor().advance_clock(PAUSE);
    scroller.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.2, "after a pause");
    scroller.settle(&mut cx, AT_60_HZ);

    scroller.state.scroll_by(px(10.));
    scroller.draw(&mut cx);
    scroller.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.2, "moved by code");
    for _ in 0..3 {
        scroller.frame(&mut cx, AT_60_HZ);
    }
    scroller.state.scroll_by(px(10.));
    scroller.frame(&mut cx, AT_60_HZ);
    assert_eq!(scroller.glides(&mut cx), 0);
    assert_eq!(kept(&mut cx), 0, "ended by code");
}

/// Ten notches a frame apart at 60 Hz over a list 400 px high. Without
/// wheel acceleration, which is off unless the app sets it, they glide
/// exactly 1000 px. With it, the notches from the fifth on move farther, up
/// to 1.38 times, until the target leads by 1.5 times the list's height:
/// 1095.5 px.
#[test]
fn wheel_acceleration_is_off_unless_the_app_sets_it() {
    let tall = Setup {
        height: 400.,
        ..SETUP
    };
    for (acceleration, travel) in [
        (None, 1000.),
        (Some(WheelAcceleration::Off), 1000.),
        (Some(WheelAcceleration::On), 1095.5084),
    ] {
        let mut cx = TestAppContext::single();
        if let Some(acceleration) = acceleration {
            cx.update(|cx| cx.set_global(acceleration));
        }
        let scroller = Scroller::open(&mut cx, tall);
        scroller.scroll_to(&mut cx, 1000.);
        for _ in 0..10 {
            scroller.notch(&mut cx, -3.);
            scroller.frame(&mut cx, AT_60_HZ);
        }
        let target = scroller.targets(&mut cx)[0].y;
        assert!(
            (target + travel).abs() < 1e-3,
            "{acceleration:?}: {target}, not {travel}"
        );
        scroller.settle(&mut cx, AT_60_HZ);
        assert_near(scroller.y(), 1000. + travel, &format!("{acceleration:?}"));
    }
}
