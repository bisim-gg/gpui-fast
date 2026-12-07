//! Wheel glides in a div's scroll container and a `uniform_list`, frame by
//! frame (`bisim::smooth_scroll`): the smooth wheel's distance and Bisim
//! Glide's motion, what ends a glide and what does not, what a settled glide
//! leaves for the next, and that nothing changes while the app has not asked
//! for it.

use crate::bisim::glide::{Glide, Notch};
use crate::bisim::smooth_scroll::{WheelAcceleration, WheelScrolling};
use crate::{
    AnyWindowHandle, AppContext as _, Context, DispatchPhase, InteractiveElement as _, IntoElement,
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels,
    PlatformInput, Point, Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollStrategy,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase,
    UniformListScrollHandle, Window, WindowHandle, canvas, div, point, px, rgb, uniform_list,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const ROWS: usize = 40;
const AT_60_HZ: Duration = Duration::from_micros(16_667);
const AT_144_HZ: Duration = Duration::from_micros(6_944);
/// The period a frame is taken to be shown after its tick in tests: 1/60 s.
const PERIOD: Duration = Duration::from_nanos(16_666_667);
/// A pause longer than a spin's (400 ms): a glide after it starts afresh.
const PAUSE: Duration = Duration::from_millis(500);
/// The line height in these windows: rem 15, as Bisim's app has it, times
/// the golden ratio, rounded as GPUI rounds it. A notch of three lines
/// moves 72 px upstream.
const LINE_HEIGHT: f64 = 24.;

/// A page with a scroll container of 40 rows of 20 px, 100 px high, so its
/// content scrolls 700 px (or 40 columns 20 px wide in 200).
struct Page {
    handle: ScrollHandle,
    /// Whether the container tracks `handle`; without it its offset lives
    /// in its own element state.
    tracked: bool,
    horizontal: bool,
    shown: bool,
    /// How many wheel events a listener in the capture phase heard.
    heard: Rc<Cell<usize>>,
    /// A wheel listener beside the area that notifies the view when the
    /// offset moved since it last looked, as GPUI Kit's scrollbar's does.
    scrollbar: bool,
    /// Whether that listener also looks each time it is prepainted, as
    /// GPUI Kit's scrollbar does (`last_scroll_offset`), and not only as a
    /// wheel event is dispatched.
    resync: bool,
    seen: Rc<Cell<Point<Pixels>>>,
    /// Whether each row has a hitbox, and tells `clicked` when the mouse
    /// goes down on it.
    clickable: bool,
    clicked: Rc<RefCell<Vec<usize>>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let heard = self.heard.clone();
        let scrollbar = self
            .scrollbar
            .then(|| (self.handle.clone(), self.seen.clone()));
        let resync =
            (self.scrollbar && self.resync).then(|| (self.handle.clone(), self.seen.clone()));
        let listener = canvas(
            move |_, _, _| {
                if let Some((handle, seen)) = resync {
                    seen.set(handle.offset());
                }
            },
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        heard.set(heard.get() + 1);
                    }
                });
                if let Some((handle, seen)) = scrollbar {
                    let view = window.current_view();
                    window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && handle.offset() != seen.get() {
                            seen.set(handle.offset());
                            cx.notify(view);
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full();
        let mut area = div().id("area").w(px(200.)).h(px(100.));
        if self.tracked {
            area = area.track_scroll(&self.handle);
        }
        let area = if self.horizontal {
            area.overflow_x_scroll()
                .flex()
                .children((0..ROWS).map(|index| {
                    div()
                        .flex_none()
                        .w(px(20.))
                        .h(px(100.))
                        .bg(rgb(0x100000 + index as u32 * 0x10))
                }))
        } else {
            let (clickable, clicked) = (self.clickable, self.clicked.clone());
            area.overflow_y_scroll()
                .children((0..ROWS).map(move |index| {
                    let row = div()
                        .w(px(180.))
                        .h(px(20.))
                        .bg(rgb(0x100000 + index as u32 * 0x10));
                    if clickable {
                        let clicked = clicked.clone();
                        row.id(("row", index))
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                clicked.borrow_mut().push(index)
                            })
                            .into_any_element()
                    } else {
                        row.into_any_element()
                    }
                }))
        };
        let page = div()
            .relative()
            .size_full()
            .bg(rgb(0xffffff))
            .child(listener);
        if self.shown { page.child(area) } else { page }
    }
}

/// A `uniform_list` of 40 rows of 20 px, 100 px high.
struct Items {
    handle: UniformListScrollHandle,
}

impl Render for Items {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xffffff)).child(
            uniform_list("items", ROWS, |range, _, _| {
                range
                    .map(|index| {
                        div()
                            .w(px(180.))
                            .h(px(20.))
                            .bg(rgb(0x100000 + index as u32 * 0x10))
                    })
                    .collect()
            })
            .track_scroll(&self.handle)
            .w(px(200.))
            .h(px(100.)),
        )
    }
}

#[derive(Clone, Copy, Default)]
struct Options {
    smooth: bool,
    untracked: bool,
    horizontal: bool,
    scrollbar: bool,
    resync: bool,
    clickable: bool,
}

const SMOOTH: Options = Options {
    smooth: true,
    untracked: false,
    horizontal: false,
    scrollbar: false,
    resync: false,
    clickable: false,
};

/// A window with a scroll container, and the wheel, the clock and the frames
/// it is driven by.
struct Area {
    window: AnyWindowHandle,
    handle: ScrollHandle,
    heard: Rc<Cell<usize>>,
    /// The rows the mouse went down on, when they are clickable.
    clicked: Rc<RefCell<Vec<usize>>>,
}

impl Area {
    fn open(cx: &mut TestAppContext, options: Options) -> (Self, WindowHandle<Page>) {
        if options.smooth {
            cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
        }
        let handle = ScrollHandle::new();
        let heard = Rc::new(Cell::new(0));
        let clicked = Rc::<RefCell<Vec<usize>>>::default();
        let window = cx.add_window({
            let (handle, heard, clicked) = (handle.clone(), heard.clone(), clicked.clone());
            move |_, _| Page {
                handle,
                tracked: !options.untracked,
                horizontal: options.horizontal,
                shown: true,
                heard,
                scrollbar: options.scrollbar,
                resync: options.resync,
                seen: Rc::default(),
                clickable: options.clickable,
                clicked,
            }
        });
        let area = Self {
            window: window.into(),
            handle,
            heard,
            clicked,
        };
        area.draw(cx);
        (area, window)
    }

    fn items(cx: &mut TestAppContext) -> (Self, UniformListScrollHandle) {
        cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
        let items = UniformListScrollHandle::new();
        let window = cx.add_window({
            let items = items.clone();
            move |_, _| Items { handle: items }
        });
        let area = Self {
            window: window.into(),
            handle: items.0.borrow().base_handle.clone(),
            heard: Rc::default(),
            clicked: Rc::default(),
        };
        area.draw(cx);
        (area, items)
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

    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    fn y(&self) -> f64 {
        self.offset().y.to_f64()
    }

    /// Puts the content `y` down from its top, as code would.
    fn scroll_to(&self, cx: &mut TestAppContext, y: f32) {
        self.handle.set_offset(point(px(0.), px(-y)));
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
    fn click(&self, cx: &mut TestAppContext, position: Point<Pixels>) {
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
            assert!(frames < 200, "the glide never settled");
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

    /// How long each glide's running plan lasts, in seconds, on its y axis.
    fn plan_seconds(&self, cx: &mut TestAppContext) -> Vec<f64> {
        cx.update_window(self.window, |_, window, _| {
            window
                .bisim_wheel
                .plans()
                .iter()
                .map(|(_, seconds)| seconds.y)
                .collect()
        })
        .unwrap()
    }

    /// How many settled glides left their pace for the next.
    fn kept(&self, cx: &mut TestAppContext) -> usize {
        cx.update_window(self.window, |_, window, _| window.bisim_wheel.kept())
            .unwrap()
    }

    /// How many frames the window has drawn.
    fn draws(&self, cx: &mut TestAppContext) -> u64 {
        cx.update_window(self.window, |_, window, _| window.fast_layers.frame)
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

/// How far upstream's wheel moves for a notch of three lines.
fn upstream_notch() -> f64 {
    3. * LINE_HEIGHT
}

/// That one glide runs, to `y` from where it began.
fn assert_targets(targets: &[Point<f64>], y: f64) {
    assert!(
        targets.len() == 1 && targets[0].x == 0. && (targets[0].y - y).abs() < 1e-9,
        "{targets:?}"
    );
}

/// One notch glides 100 px on Bisim Glide: nothing moves as it is
/// dispatched, each frame stands where the glide is when the frame is shown
/// (less than a device pixel behind it, the step held until it is one), and
/// it lands exactly on its target, in 10 frames at 60 Hz and 23 at 144 Hz (a
/// test's frame is taken to be shown 1/60 s after its tick). At 144 Hz a
/// step near the end is under a device pixel: that frame stands behind the
/// glide, held.
#[test]
fn a_notch_glides_frame_by_frame() {
    for interval in [AT_60_HZ, AT_144_HZ] {
        let mut cx = TestAppContext::single();
        let (area, _) = Area::open(&mut cx, SMOOTH);
        area.scroll_to(&mut cx, 300.);
        let start = cx.executor().now();
        area.notch(&mut cx, -3.);
        assert_eq!(
            area.y(),
            -300.,
            "nothing moves while the notch is dispatched"
        );
        assert_eq!(area.queued(&mut cx), (1, true));

        let mut glide = Glide::new(start, None);
        glide.notch(&Notch {
            dispatched: start,
            delta: point(0., -100.),
            lo: point(f64::NEG_INFINITY, f64::NEG_INFINITY),
            hi: point(f64::INFINITY, f64::INFINITY),
        });
        let device_pixel = 0.5;
        let mut previous = -300.;
        let mut frames = 0;
        let mut held = 0;
        loop {
            assert_eq!(area.frame(&mut cx, interval), 1, "one tick a frame");
            frames += 1;
            let on_glide = -300. + glide.sample(cx.executor().now() + PERIOD, PERIOD).y;
            if frames == 1 {
                assert!((on_glide + 314.6836).abs() < 1e-3, "{on_glide}");
            }
            if glide.is_done() {
                assert_eq!(area.offset().y, px(-400.), "lands exactly");
                break;
            }
            let y = area.y();
            assert!(y <= previous, "{interval:?}: moves one way");
            assert!(
                y - on_glide > -1e-3 && y - on_glide < device_pixel,
                "{interval:?} at frame {frames}: {y} against the glide's {on_glide}"
            );
            if y - on_glide > 1e-3 {
                held += 1;
            }
            previous = y;
        }
        assert_eq!(frames, if interval == AT_60_HZ { 10 } else { 23 });
        if interval == AT_144_HZ {
            assert!(held > 0, "a step under a device pixel is held");
        }
        assert_eq!(area.glides(&mut cx), 0);
        assert_eq!(
            area.queued(&mut cx),
            (0, false),
            "no frame is asked for after it"
        );
        assert_eq!(area.frame(&mut cx, interval), 0);
        assert_eq!(area.offset().y, px(-400.));
    }
}

/// Two notches 40 ms apart before a glide's first frame, as when the main
/// thread is busy as it starts: every frame moves the area, none stands
/// still, and the glide lands on both notches.
#[test]
fn two_notches_before_a_late_first_frame_never_stand_still() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.notch(&mut cx, -3.);
    cx.executor().advance_clock(Duration::from_millis(40));
    area.notch(&mut cx, -3.);
    let mut previous = area.y();
    let mut frames = 0;
    while area.glides(&mut cx) > 0 {
        area.frame(&mut cx, AT_60_HZ);
        frames += 1;
        assert!(area.y() < previous, "frame {frames}: stands at {previous}");
        previous = area.y();
        assert!(frames < 60, "the glide never settled");
    }
    assert_eq!(area.offset().y, px(-200.));
}

/// A notch moves 100/3 px a line whatever the area's line height
/// (upstream's 72 px here): three lines 100 px, five 166.67 px. From the
/// top, the first frame already moves: a div holds no step at an edge.
#[test]
fn a_notch_moves_100_px_for_three_lines() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, Options::default());
    area.notch(&mut cx, -3.);
    assert_eq!(area.y(), -upstream_notch(), "upstream's");

    for (lines, distance) in [(-3., -100.), (-5., -166.666_67)] {
        let mut cx = TestAppContext::single();
        let (area, _) = Area::open(&mut cx, SMOOTH);
        area.notch(&mut cx, lines);
        area.frame(&mut cx, AT_60_HZ);
        assert!(area.y() < -1., "the first frame moves: {}", area.y());
        area.settle(&mut cx, AT_60_HZ);
        assert_eq!(area.offset().y, px(distance), "{lines} lines");
    }
}

/// With Windows set to scroll a screen at a time, a whole detent arrives as
/// 2^32 lines: it glides 0.875 of the area, not to the end. A wheel with
/// finer steps sends a share of that per event: four quarter detents glide
/// what one whole detent does, not four pages.
#[test]
fn a_notch_that_means_a_page_moves_seven_eighths_of_the_area() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.notch(&mut cx, -4_294_967_296.);
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-87.5));

    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    for _ in 0..4 {
        area.notch(&mut cx, -1_073_741_824.);
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_targets(&area.targets(&mut cx), -87.5);
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-87.5));

    // Under reduced motion, at once, by the same share.
    cx.update(|cx| cx.set_reduce_motion(true));
    area.notch(&mut cx, -1_073_741_824.);
    assert_eq!(area.offset().y, px(-109.375));
}

/// A horizontal wheel, or Shift with a vertical one mapped onto the only axis
/// the area scrolls, glides that axis.
#[test]
fn a_horizontal_area_glides() {
    for (delta, shift) in [(point(-3., 0.), true), (point(0., -3.), false)] {
        let mut cx = TestAppContext::single();
        let options = Options {
            horizontal: true,
            ..SMOOTH
        };
        let (area, _) = Area::open(&mut cx, options);
        let modifiers = Modifiers {
            shift,
            ..Default::default()
        };
        area.wheel(&mut cx, ScrollDelta::Lines(delta), modifiers);
        assert_eq!(area.offset().x, px(0.));
        area.frame(&mut cx, AT_60_HZ);
        assert!(area.offset().x < px(0.));
        area.settle(&mut cx, AT_60_HZ);
        assert_eq!(area.offset(), point(px(-100.), px(0.)));
    }
}

/// Notches during a glide add up, carried on with no change of speed: five
/// 50 ms apart travel exactly 500 px and settle 339.7 ms after the first,
/// which the 21st frame shows.
#[test]
fn notches_during_a_glide_add_up() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    let mut frames = 0;
    for _ in 0..5 {
        area.notch(&mut cx, -3.);
        for _ in 0..3 {
            area.frame(&mut cx, AT_60_HZ);
            frames += 1;
        }
    }
    assert_targets(&area.targets(&mut cx), -500.);
    frames += area.settle(&mut cx, AT_60_HZ);
    assert_eq!(frames, 21);
    assert_eq!(area.offset().y, px(-500.));
}

/// A fling toward the end clamps its target to where the content can go,
/// so it eases into the end: five notches 50 px above the end glide 50 px,
/// not 500. A notch back up right after moves at once.
#[test]
fn a_fling_eases_into_the_end() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 650.);
    let mut previous = -650.;
    for _ in 0..5 {
        area.notch(&mut cx, -3.);
        area.frame(&mut cx, AT_60_HZ);
        assert!(area.y() <= previous && area.y() >= -700.);
        previous = area.y();
    }
    assert_targets(&area.targets(&mut cx), -50.);
    while area.glides(&mut cx) > 0 {
        area.frame(&mut cx, AT_60_HZ);
        assert!(area.y() <= previous && area.y() >= -700.);
        previous = area.y();
    }
    assert_eq!(area.offset().y, px(-700.));

    area.notch(&mut cx, 3.);
    area.frame(&mut cx, AT_60_HZ);
    assert!(area.y() > -700., "the notch back moved at once");
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-600.));
}

/// A reverse notch mid-glide turns the glide around in one smooth turn: it
/// goes no farther the old way, and no frame steps farther than one of the
/// push's own (15.5 px at 60 Hz).
#[test]
fn a_reverse_notch_turns_the_glide_around() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..6 {
        area.frame(&mut cx, AT_60_HZ);
    }
    area.notch(&mut cx, 3.);
    let turned = area.y();
    let mut previous = turned;
    let mut largest_step: f64 = 0.;
    while area.glides(&mut cx) > 0 {
        area.frame(&mut cx, AT_60_HZ);
        assert!(area.y() >= turned, "{} past {turned}", area.y());
        largest_step = largest_step.max((area.y() - previous).abs());
        previous = area.y();
    }
    assert_eq!(area.offset().y, px(-300.));
    assert!(largest_step < 16., "no jump: {largest_step}");
}

/// Code that sets the offset mid-glide wins: the glide ends where it put
/// the content.
#[test]
fn setting_the_offset_ends_the_glide() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    area.handle.set_offset(point(px(0.), px(-250.)));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.glides(&mut cx), 0);
    for _ in 0..15 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_eq!(area.offset().y, px(-250.));
    assert_eq!(area.queued(&mut cx), (0, false));
}

/// A notch that comes after code set the offset mid-glide, before the next
/// frame, glides one notch from the offset set: the glide the code ended
/// does not take it.
#[test]
fn a_notch_after_the_offset_is_set_glides_from_there() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..3 {
        area.frame(&mut cx, AT_60_HZ);
    }
    area.handle.set_offset(point(px(0.), px(-100.)));
    area.notch(&mut cx, -3.);
    assert_targets(&area.targets(&mut cx), -100.);
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-200.));
}

/// So does `ScrollHandle::scroll_to_bottom`, applied as the area is laid
/// out.
#[test]
fn scrolling_to_the_bottom_ends_the_glide() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, 3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    area.handle.scroll_to_bottom();
    area.draw(&mut cx);
    assert_eq!(area.offset().y, px(-700.));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.glides(&mut cx), 0);
    for _ in 0..15 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_eq!(area.offset().y, px(-700.));
}

/// A `uniform_list` glides through the div's listener; its deferred
/// `scroll_to_item`, applied as it is prepainted, ends the glide. A fling
/// into its end settles exactly there.
#[test]
fn a_uniform_list_glides_and_scrolling_to_an_item_ends_it() {
    let mut cx = TestAppContext::single();
    let (area, items) = Area::items(&mut cx);
    area.notch(&mut cx, -3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert!(area.y() < -1. && area.y() > -100.);
    items.scroll_to_item(30, ScrollStrategy::Top);
    area.draw(&mut cx);
    assert_eq!(area.offset().y, px(-600.));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.glides(&mut cx), 0);
    for _ in 0..15 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_eq!(area.offset().y, px(-600.));

    for _ in 0..5 {
        area.notch(&mut cx, -3.);
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_targets(&area.targets(&mut cx), -100.);
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-700.));
}

/// A precise scroll (a touchpad) over a glide stops it where it stands and
/// moves the content by its own pixels, at once.
#[test]
fn a_precise_scroll_stops_the_glide_and_moves_one_to_one() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    let stood = area.offset().y;
    area.wheel(
        &mut cx,
        ScrollDelta::Pixels(point(px(0.), px(-10.))),
        Modifiers::default(),
    );
    assert_eq!(area.offset().y, stood - px(10.));
    assert_eq!(area.glides(&mut cx), 0);
    for _ in 0..15 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert_eq!(area.offset().y, stood - px(10.));
}

/// A frame that builds and paints the window again (the area clamps its
/// offset, which is within range, and scroll layers snap what they draw
/// without writing it back) does not end a glide, at a scale of 1.5 too.
#[test]
fn drawing_the_window_again_does_not_end_a_glide() {
    for layers in [false, true] {
        let mut cx = TestAppContext::single();
        let (area, _) = Area::open(&mut cx, SMOOTH);
        cx.test_window(area.window)
            .simulate_scale_factor_change(1.5);
        cx.update_window(area.window, |_, window, _| window.set_scroll_layers(layers))
            .unwrap();
        area.scroll_to(&mut cx, 300.);
        area.notch(&mut cx, -3.);
        while area.glides(&mut cx) > 0 {
            area.frame(&mut cx, AT_144_HZ);
            area.draw(&mut cx);
        }
        assert_eq!(area.offset().y, px(-400.), "layers {layers}");
    }
}

/// Glides a window with scroll layers and one without through the same
/// frames, at `scale`: `glides` glides, each left to settle, of a notch of
/// `lines` at each of the frames in `burst` (counted from 0). Checks that
/// every frame draws the same and hit tests the same in both, and that
/// each glide lands exactly. Returns the frames of the last glide and
/// whether each composited the area (the element `id`) on its layer.
fn glide_on_layers(
    cx: &mut TestAppContext,
    open: impl Fn(&mut TestAppContext) -> Area,
    id: &'static str,
    scale: f32,
    glides: usize,
    burst: &[usize],
    lines: f32,
) -> Vec<bool> {
    let (layered, plain) = (open(cx), open(cx));
    for (area, layers) in [(&layered, true), (&plain, false)] {
        cx.test_window(area.window)
            .simulate_scale_factor_change(scale);
        cx.update_window(area.window, |_, window, _| window.set_scroll_layers(layers))
            .unwrap();
    }
    let mut composited = Vec::new();
    for _ in 0..glides {
        let lands = px((layered.y() + burst.len() as f64 * f64::from(lines) * 100. / 3.) as f32);
        // The windows share the clock: each glide comes after a pause, for
        // both to glide afresh, on the same frames.
        let [layered_frames, plain_frames] = [&layered, &plain].map(|area| {
            cx.executor().advance_clock(PAUSE);
            glide_frames(cx, area, id, burst, lines)
        });
        assert_eq!(layered_frames.len(), plain_frames.len(), "scale {scale}");
        for (frame, (layered, plain)) in layered_frames.iter().zip(&plain_frames).enumerate() {
            assert_eq!(layered.0, plain.0, "scale {scale}, frame {}", frame + 1);
        }
        composited = layered_frames.iter().map(|frame| frame.1).collect();
        assert_eq!(layered.offset().y, lands, "scale {scale}: lands exactly");
        assert_eq!(plain.offset().y, lands, "scale {scale}: lands exactly");
    }
    composited
}

/// Points the glide tests hit test in each frame: over rows near the top,
/// the middle and the bottom of the area, and beside the rows.
const PROBES: [(f32, f32); 4] = [(20., 10.), (100., 55.), (20., 95.), (190., 50.)];

/// What a frame hit tests at `points`: each hitbox hit, where it lies
/// within its mask (to a thousandth of a pixel, as `fast::tests::layers_oracle`
/// compares them: a layer moves the hitboxes it keeps), and its behavior.
pub(super) fn hits(window: &Window, points: impl IntoIterator<Item = (f32, f32)>) -> Vec<String> {
    let frame = &window.rendered_frame;
    points
        .into_iter()
        .map(|(x, y)| {
            let position = point(px(x), px(y));
            let hit = frame.hit_test(position);
            let hitboxes: Vec<String> = hit
                .ids
                .iter()
                .map(|id| {
                    let hitbox = frame
                        .hitboxes
                        .iter()
                        .find(|hitbox| hitbox.id == *id)
                        .expect("a hitbox hit is in the frame");
                    let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
                    format!(
                        "({:.3}, {:.3}) {:.3} x {:.3} {:?}",
                        bounds.origin.x.as_f32(),
                        bounds.origin.y.as_f32(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                        hitbox.behavior
                    )
                })
                .collect();
            format!(
                "hit at ({x}, {y}): {hitboxes:?}, hover {}",
                hit.hover_hitbox_count
            )
        })
        .collect()
}

/// Runs frames at 60 Hz over `area` until its glide settles, with a notch of
/// `lines` half a frame before each of the frames in `burst` (counted from
/// 0) and in the same update, so that frame draws what the notch changed
/// with the glide's step, as a window draws them. Checks that each frame
/// runs the glide's tick and nothing else that waits for a frame (an
/// animation frame asked for would), that nothing asks for the window to be
/// drawn again whole (`refresh`), and that the window is drawn once in a
/// frame that moves the area to another device pixel or lands it, and not at
/// all in one whose step waits for a device pixel. Returns what each frame
/// drawn painted and hit tested, and whether it composited the element `id`
/// on its scroll layer.
fn glide_frames(
    cx: &mut TestAppContext,
    area: &Area,
    id: &'static str,
    burst: &[usize],
    lines: f32,
) -> Vec<(Vec<String>, bool)> {
    let pixel = |cx: &mut TestAppContext| {
        let scale = cx
            .update_window(area.window, |_, window, _| window.scale_factor())
            .unwrap();
        crate::util::round_half_toward_zero(area.offset().y.as_f32() * scale)
    };
    let mut frames = Vec::new();
    let mut ticks = 0;
    while ticks <= burst.iter().copied().max().unwrap_or(0) || area.glides(cx) > 0 {
        let notch = burst.contains(&ticks);
        ticks += 1;
        let drawn_before = area.draws(cx);
        let (pixel_before, offset_before) = (pixel(cx), area.offset());
        cx.executor()
            .advance_clock(if notch { AT_60_HZ / 2 } else { AT_60_HZ });
        let (ran, refreshing) = cx
            .update_window(area.window, |_, window, cx| {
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
        let drawn = area.draws(cx) - drawn_before;
        let landed = area.glides(cx) == 0 && area.offset() != offset_before;
        let expected = u64::from(pixel(cx) != pixel_before || landed);
        assert_eq!(drawn, expected, "frame {ticks}: drawn {drawn} times");
        if drawn == 0 {
            continue;
        }
        let frame = cx
            .update_window(area.window, |_, window, _| {
                let on_layer = window
                    .fast_layers
                    .scrolls
                    .containers()
                    .find(|found| found.last() == Some(&id.into()))
                    .cloned()
                    .is_some_and(|id| {
                        crate::fast::layers::policy::last_decision(window, &id)
                            == Some(crate::fast::layers::policy::Decision::Composite)
                    });
                let mut drawn = window.painted_primitives();
                drawn.extend(hits(window, PROBES));
                (drawn, on_layer)
            })
            .unwrap();
        frames.push(frame);
        assert!(ticks < 100, "the glide never settled");
    }
    frames
}

/// How many frames there were, and how many of them composited.
fn count(composited: &[bool]) -> (usize, usize) {
    (
        composited.len(),
        composited.iter().filter(|composited| **composited).count(),
    )
}

/// A glide's frames are frames that only scrolled: after the two that
/// promote the area to a scroll layer, each composites the layer, and each
/// draws what a window without layers draws. At a scale of 1.5 too, where
/// layers snap what they draw to device pixels and the glide must not take
/// that for something else moving the offset; and for a `uniform_list`.
#[test]
fn a_glide_composites_the_area_on_its_layer() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    for scale in [2., 1.5] {
        let mut cx = TestAppContext::single();
        let composited = glide_on_layers(
            &mut cx,
            |cx| Area::open(cx, SMOOTH).0,
            "area",
            scale,
            2,
            &[0],
            -5.,
        );
        let (frames, composited) = count(&composited);
        assert!(
            frames >= 10 && composited >= frames - 2,
            "scale {scale}: {composited} of {frames} frames composited"
        );
        let mut cx = TestAppContext::single();
        let composited = glide_on_layers(
            &mut cx,
            |cx| Area::items(cx).0,
            "items",
            scale,
            2,
            &[0],
            -5.,
        );
        let (frames, composited) = count(&composited);
        assert!(
            frames >= 10 && composited >= frames - 2,
            "scale {scale}: {composited} of {frames} frames of a uniform_list composited"
        );
    }
}

/// One notch of three lines glides 100 px in 10 frames drawn at 60 Hz,
/// with hover held still as the app has it, over rows with hitboxes. Each frame runs the glide's
/// tick and nothing else, none is drawn whole, and each draws and hit tests
/// what a window without layers does. Over the area's opaque background,
/// every frame after the two that promote it to a scroll layer composites
/// it. Once promoted, the next notch's glide composites every frame but at
/// most one repaint (by the policy's code, the scroll showing what the layer
/// had not painted of this small area).
#[test]
fn a_notch_composites_the_area_after_promotion() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let clickable = Options {
        clickable: true,
        ..SMOOTH
    };
    for scale in [2., 1.5] {
        for glides in [1, 2] {
            let mut cx = TestAppContext::single();
            let composited = glide_on_layers(
                &mut cx,
                |cx| {
                    let area = Area::open(cx, clickable).0;
                    cx.update_window(area.window, |_, window, _| window.set_hover_freeze(true))
                        .unwrap();
                    area
                },
                "area",
                scale,
                glides,
                &[0],
                -3.,
            );
            assert_eq!(composited.len(), 10, "scale {scale}, glide {glides}");
            if glides == 1 {
                assert!(
                    !composited[0] && !composited[1] && composited[2..].iter().all(|c| *c),
                    "scale {scale}, from rest: {composited:?}"
                );
            } else {
                assert!(
                    composited.iter().filter(|c| !**c).count() <= 1,
                    "scale {scale}, promoted: {composited:?}"
                );
            }
        }
    }
}

/// What listeners see: after each frame of a glide, a click reaches the
/// row drawn under it, the same row with scroll layers as without, at
/// scales of 2 and 1.5.
#[test]
fn a_click_during_a_glide_reaches_the_row_drawn_under_it() {
    let clickable = Options {
        clickable: true,
        ..SMOOTH
    };
    let points = [(20., 10.), (100., 55.), (20., 95.)];
    for scale in [2., 1.5] {
        let mut cx = TestAppContext::single();
        let areas = [true, false].map(|layers| {
            let (area, _) = Area::open(&mut cx, clickable);
            cx.test_window(area.window)
                .simulate_scale_factor_change(scale);
            cx.update_window(area.window, |_, window, _| window.set_scroll_layers(layers))
                .unwrap();
            area.scroll_to(&mut cx, 200.);
            area.notch(&mut cx, -3.);
            area
        });
        let mut frames = 0;
        while areas.iter().any(|area| area.glides(&mut cx) > 0) {
            cx.executor().advance_clock(AT_60_HZ);
            for area in &areas {
                cx.update_window(area.window, |_, window, cx| {
                    window.simulate_next_frame(cx);
                })
                .unwrap();
            }
            cx.run_until_parked();
            let [layered, plain] = areas.each_ref().map(|area| {
                area.clicked.borrow_mut().clear();
                for (x, y) in points {
                    area.click(&mut cx, point(px(x), px(y)));
                }
                area.clicked.borrow().clone()
            });
            assert_eq!(layered.len(), points.len(), "scale {scale}, frame {frames}");
            assert_eq!(layered, plain, "scale {scale}, frame {frames}");
            frames += 1;
            assert!(frames < 100, "the glide never settled");
        }
        for area in &areas {
            assert_eq!(area.offset().y, px(-300.));
            area.clicked.borrow_mut().clear();
            for (x, y) in points {
                area.click(&mut cx, point(px(x), px(y)));
            }
            assert_eq!(*area.clicked.borrow(), vec![15, 17, 19], "scale {scale}");
        }
    }
}

/// A wheel listener beside the area that notifies its view when the offset
/// moved since it last looked, looking only as a wheel event is dispatched.
/// A notch a glide takes does not move the offset as it is dispatched, but
/// the glide's steps since the last notch did, so scroll layers do not
/// credit that notify to the scroll and the frame repaints the layer. One
/// notch costs that one frame; in a burst the repaints demote the layer
/// (when written, 3 of 18 frames composited for four notches, against 14
/// without the listener). A listener that also looks each time it is
/// prepainted, as GPUI Kit's scrollbar does, finds no change at the next
/// notch (each step writes the offset before its frame is drawn), and
/// composites as many frames as no listener. Prints the counts; checks that
/// every frame draws what a window without layers draws and that each glide
/// lands exactly.
#[test]
fn a_scrollbar_listening_to_the_wheel_during_a_glide() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let scrollbar = Options {
        scrollbar: true,
        ..SMOOTH
    };
    let resyncing = Options {
        resync: true,
        ..scrollbar
    };
    let mut counts = Vec::new();
    for (options, glides, burst) in [
        (SMOOTH, 2, &[0][..]),
        (scrollbar, 2, &[0][..]),
        (resyncing, 2, &[0][..]),
        (SMOOTH, 1, &[0, 3, 6, 9][..]),
        (scrollbar, 1, &[0, 3, 6, 9][..]),
        (resyncing, 1, &[0, 3, 6, 9][..]),
    ] {
        let mut cx = TestAppContext::single();
        let composited = glide_on_layers(
            &mut cx,
            |cx| Area::open(cx, options).0,
            "area",
            2.,
            glides,
            burst,
            -5.,
        );
        let (frames, composited) = count(&composited);
        eprintln!(
            "scrollbar {}, resync {}, notches at frames {burst:?}: {composited} of {frames} frames composited",
            options.scrollbar, options.resync
        );
        assert!(frames >= 10);
        counts.push((frames, composited));
    }
    // The listener that looks as it is prepainted costs nothing.
    assert_eq!(counts[2], counts[0]);
    assert_eq!(counts[5], counts[3]);
}

/// With motion reduced, a notch moves the smooth wheel's distance at once,
/// and a glide under way when it is set lands on its target on the next
/// frame.
#[test]
fn reduced_motion_moves_at_once() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    cx.update(|cx| cx.set_reduce_motion(true));
    area.notch(&mut cx, -3.);
    assert_eq!(area.offset().y, px(-400.));
    assert_eq!(area.queued(&mut cx), (0, false));

    cx.update(|cx| cx.set_reduce_motion(false));
    area.notch(&mut cx, -3.);
    for _ in 0..3 {
        area.frame(&mut cx, AT_60_HZ);
    }
    assert!(area.y() > -450.);
    cx.update(|cx| cx.set_reduce_motion(true));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-500.));
    assert_eq!(area.glides(&mut cx), 0);
}

/// When the app goes back to upstream's wheel mid-glide, the glide lands on
/// its target on the next frame, or as the next notch is dispatched, which
/// then moves upstream's distance.
#[test]
fn switching_to_instant_lands_the_glide() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    cx.update(|cx| cx.set_global(WheelScrolling::Instant));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-400.));
    assert_eq!(area.glides(&mut cx), 0);
    area.notch(&mut cx, -3.);
    assert!((area.y() + 400. + upstream_notch()).abs() < 0.01);

    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    for _ in 0..4 {
        area.frame(&mut cx, AT_60_HZ);
    }
    cx.update(|cx| cx.set_global(WheelScrolling::Instant));
    area.notch(&mut cx, -3.);
    assert!(
        (area.y() + 400. + upstream_notch()).abs() < 0.01,
        "{}",
        area.y()
    );
    assert_eq!(area.glides(&mut cx), 0);
}

/// A wheel with Ctrl (zoom, in most apps) and a precise scroll move as
/// upstream has them, at once.
#[test]
fn ctrl_wheel_and_precise_scrolls_move_at_once() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.scroll_to(&mut cx, 300.);
    let control = Modifiers {
        control: true,
        ..Default::default()
    };
    area.wheel(&mut cx, ScrollDelta::Lines(point(0., -3.)), control);
    assert!((area.y() + 300. + upstream_notch()).abs() < 0.01);
    assert_eq!(area.glides(&mut cx), 0);

    area.scroll_to(&mut cx, 300.);
    area.wheel(
        &mut cx,
        ScrollDelta::Pixels(point(px(0.), px(-30.))),
        Modifiers::default(),
    );
    assert_eq!(area.offset().y, px(-330.));
    assert_eq!(area.queued(&mut cx), (0, false));
}

/// Until the app asks for the smooth wheel, a notch moves upstream's
/// distance at once and asks for no frame.
#[test]
fn without_the_global_a_notch_moves_as_upstream() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, Options::default());
    area.scroll_to(&mut cx, 300.);
    area.notch(&mut cx, -3.);
    assert!((area.y() + 300. + upstream_notch()).abs() < 0.01);
    assert_eq!(area.queued(&mut cx), (0, false));
    assert_eq!(area.glides(&mut cx), 0);
}

/// An area painted before the app turns the smooth wheel on, with nothing
/// else drawing the window: turning it on asks for the window to be drawn
/// again, and in the next frame the area is painted again, so the next
/// notch glides rather than moving at once.
#[test]
fn turning_the_smooth_wheel_on_draws_the_window_again() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, Options::default());
    let drawn = area.draws(&mut cx);
    cx.update(|cx| cx.set_global(WheelScrolling::Smooth));
    cx.run_until_parked();
    assert!(area.draws(&mut cx) > drawn, "the window is drawn again");
    area.frame(&mut cx, AT_60_HZ);
    area.notch(&mut cx, -3.);
    assert_eq!(area.y(), 0., "nothing moves as the notch is dispatched");
    assert_eq!(area.glides(&mut cx), 1);
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-100.));
}

/// A glide sends no wheel events of its own: a listener in the capture
/// phase hears each notch once, however many frames it glides.
#[test]
fn a_capture_listener_hears_each_notch_once() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    for _ in 0..3 {
        area.notch(&mut cx, -3.);
        for _ in 0..3 {
            area.frame(&mut cx, AT_60_HZ);
        }
    }
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.heard.get(), 3);
    assert_eq!(area.offset().y, px(-300.));
}

/// Two windows glide on their own.
#[test]
fn two_windows_glide_on_their_own() {
    let mut cx = TestAppContext::single();
    let (first, _) = Area::open(&mut cx, SMOOTH);
    let (second, _) = Area::open(&mut cx, SMOOTH);
    first.notch(&mut cx, -3.);
    for _ in 0..6 {
        first.frame(&mut cx, AT_60_HZ);
    }
    second.notch(&mut cx, -5.);
    while first.glides(&mut cx) + second.glides(&mut cx) > 0 {
        cx.executor().advance_clock(AT_60_HZ);
        for area in [&first, &second] {
            cx.update_window(area.window, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap();
        }
        cx.run_until_parked();
    }
    assert_eq!(first.offset().y, px(-100.));
    assert_eq!(second.offset().y, px(-166.666_67));
}

/// A glide whose area is gone (another channel opened) ends on the next
/// frame, and one in a closed window goes with it.
#[test]
fn a_glide_ends_with_its_area_or_window() {
    let mut cx = TestAppContext::single();
    let options = Options {
        untracked: true,
        ..SMOOTH
    };
    let (area, page) = Area::open(&mut cx, options);
    area.notch(&mut cx, -3.);
    for _ in 0..3 {
        area.frame(&mut cx, AT_60_HZ);
    }
    page.update(&mut cx, |page, _, cx| {
        page.shown = false;
        cx.notify();
    })
    .unwrap();
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.glides(&mut cx), 0);
    assert_eq!(area.queued(&mut cx), (0, false));

    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.notch(&mut cx, -3.);
    area.frame(&mut cx, AT_60_HZ);
    cx.update_window(area.window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(AT_60_HZ);
    cx.run_until_parked();
    assert!(cx.update_window(area.window, |_, _, _| ()).is_err());
}

/// The trace logs notches, steps, cancels and ends without failing.
#[test]
fn a_traced_glide_runs_as_one_that_is_not() {
    crate::bisim::smooth_scroll::force_trace(true);
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    area.notch(&mut cx, -3.);
    area.frame(&mut cx, AT_60_HZ);
    area.notch(&mut cx, -3.);
    area.frame(&mut cx, AT_60_HZ);
    area.wheel(
        &mut cx,
        ScrollDelta::Pixels(point(px(0.), px(-1.))),
        Modifiers::default(),
    );
    area.notch(&mut cx, -3.);
    area.settle(&mut cx, AT_60_HZ);
    crate::bisim::smooth_scroll::force_trace(false);
    assert_eq!(area.glides(&mut cx), 0);
}

/// A glide that settles leaves the pace of its notches for the next glide
/// of its area while the area stands where it left it: a notch 167 ms after
/// the last pushes for 267 ms, not 200. A precise scroll leaves none, nor
/// does a glide that code or reduced motion ended.
#[test]
fn a_settled_glide_leaves_its_pace_for_the_next() {
    let mut cx = TestAppContext::single();
    let (area, _) = Area::open(&mut cx, SMOOTH);
    let pushes_for = |cx: &mut TestAppContext, expected: f64, what: &str| {
        let seconds = area.plan_seconds(cx);
        assert!(
            seconds.len() == 1 && (seconds[0] - expected).abs() < 1e-4,
            "{what}: {seconds:?}"
        );
    };
    area.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.2, "from rest");
    assert_eq!(area.settle(&mut cx, AT_60_HZ), 10);
    assert_eq!(area.kept(&mut cx), 1);
    area.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.266_67, "at the pace of the last");
    area.settle(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-200.));
    assert_eq!(area.kept(&mut cx), 1);

    area.wheel(
        &mut cx,
        ScrollDelta::Pixels(point(px(0.), px(-1.))),
        Modifiers::default(),
    );
    assert_eq!(area.kept(&mut cx), 0, "a precise scroll");

    area.notch(&mut cx, -3.);
    pushes_for(&mut cx, 0.2, "after a precise scroll");
    area.frame(&mut cx, AT_60_HZ);
    area.handle.set_offset(point(px(0.), px(-150.)));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.glides(&mut cx), 0);
    assert_eq!(area.kept(&mut cx), 0, "written by code");

    area.notch(&mut cx, -3.);
    area.frame(&mut cx, AT_60_HZ);
    cx.update(|cx| cx.set_reduce_motion(true));
    area.frame(&mut cx, AT_60_HZ);
    assert_eq!(area.offset().y, px(-250.));
    assert_eq!(area.kept(&mut cx), 0, "landed for reduced motion");
}

/// Wheel acceleration is off unless the app sets it: a fast spin, a notch a
/// frame at 144 Hz, moves exactly its notches. (How far it moves when on
/// is in `smooth_scroll_list`: an area 100 px high leads by 150 px after
/// two notches, past which acceleration adds nothing.)
#[test]
fn a_fast_spin_moves_its_notches_without_acceleration() {
    for acceleration in [
        None,
        Some(WheelAcceleration::Off),
        Some(WheelAcceleration::On),
    ] {
        let mut cx = TestAppContext::single();
        if let Some(acceleration) = acceleration {
            cx.update(|cx| cx.set_global(acceleration));
        }
        let (area, _) = Area::open(&mut cx, SMOOTH);
        for _ in 0..6 {
            area.notch(&mut cx, -3.);
            area.frame(&mut cx, AT_144_HZ);
        }
        assert_targets(&area.targets(&mut cx), -600.);
        area.settle(&mut cx, AT_144_HZ);
        assert_eq!(area.offset().y, px(-600.), "{acceleration:?}");
    }
}
