//! Pictures of more than one frame drawn by `img` (`bisim::moving_image`):
//! the view holding one is woken once a frame, when the frame's own delay
//! runs out, never by a request for the next animation frame; not while the
//! window is inactive or motion is reduced; a frame laid out late does not
//! play the frames it missed at once; a view kept from the last frame keeps
//! its picture's wake; and a list holding one keeps its layer while it moves.
//!
//! A test window is drawn as soon as anything in it is notified (the test
//! app's `flush_effects`), so a wake shows here as a render of the view
//! holding the picture and the picture's next frame painted.

use crate::bisim::moving_image::plan;
use crate::fast::layers::policy::{Decision, last_decision};
use crate::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, ParentElement as _, Render, RenderImage, ScrollDelta, ScrollEvent,
    Styled as _, TestAppContext, TileId, TouchPhase, Window, WindowHandle, div, img, list, point,
    px, rgb,
};
use image::{Delay, Frame, RgbaImage};
use scheduler::Instant;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

const MS: Duration = Duration::from_millis(1);

/// A picture of one frame for each of `delays` (in ms), each frame its own
/// colour.
fn moving(delays: &[u32]) -> Arc<RenderImage> {
    let frames: Vec<Frame> = delays
        .iter()
        .enumerate()
        .map(|(ix, delay)| {
            let shade = 40 + ix as u8 * 50;
            let buffer = RgbaImage::from_pixel(4, 4, image::Rgba([shade, 255 - shade, 90, 255]));
            Frame::from_parts(buffer, 0, 0, Delay::from_numer_denom_ms(*delay, 1))
        })
        .collect();
    Arc::new(RenderImage::new(frames))
}

fn with_window<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .unwrap()
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    with_window(cx, window, |window, cx| window.draw(cx).clear(cx));
}

/// Lets `by` pass on the test's clock and runs what is due (a window
/// notified meanwhile is drawn).
fn wait(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

/// Moves the test's clock on by `by` without running anything: what was
/// due meanwhile runs at the next `wait`, late, as on a busy thread.
fn jump(cx: &mut TestAppContext, by: Duration) {
    cx.executor()
        .scheduler_executor()
        .scheduler()
        .as_test()
        .expect("a test scheduler")
        .clock()
        .advance(by);
}

/// Whether anything asked for the window's next animation frame.
fn asked_for_a_frame(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    with_window(cx, window, |window, _| {
        !window.next_frame_callbacks.borrow().is_empty()
    })
}

/// The atlas tiles of the pictures painted in the window's last frame: a
/// picture's frames are tiles of their own.
fn tiles(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<TileId> {
    with_window(cx, window, |window, _| {
        window
            .rendered_frame
            .scene
            .polychrome_sprites
            .iter()
            .map(|sprite| sprite.tile.tile_id)
            .collect()
    })
}

fn set_active(cx: &mut TestAppContext, window: AnyWindowHandle, active: bool) {
    cx.test_window(window).simulate_active_status_change(active);
    cx.run_until_parked();
    assert_eq!(
        with_window(cx, window, |window, _| window.is_window_active()),
        active
    );
}

/// A view showing `image` alone, counting its renders.
struct Picture {
    image: Arc<RenderImage>,
    renders: Rc<Cell<usize>>,
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .child(img(self.image.clone()).id("picture").size(px(30.)))
    }
}

/// A window showing `image`, active and drawn once, and its renders.
fn picture_window(
    cx: &mut TestAppContext,
    image: Arc<RenderImage>,
) -> (AnyWindowHandle, Rc<Cell<usize>>) {
    let renders = Rc::new(Cell::new(0));
    let handle: WindowHandle<Picture> = cx.add_window({
        let renders = renders.clone();
        move |_, _| Picture { image, renders }
    });
    let window: AnyWindowHandle = handle.into();
    set_active(cx, window, true);
    draw(cx, window);
    (window, renders)
}

/// The one picture painted in the window.
fn shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> TileId {
    let now = tiles(cx, window);
    assert_eq!(now.len(), 1, "one picture painted");
    now[0]
}

#[test]
fn a_frame_is_due_its_delay_after_it_showed_and_one_shown_late_counts_from_now() {
    let start = Instant::now();
    let delay = 100 * MS;
    assert_eq!(plan(None, delay, start), None, "a picture standing still");
    assert_eq!(
        plan(Some(start), delay, start + 30 * MS),
        Some((start + delay, start))
    );
    assert_eq!(
        plan(Some(start), delay, start + 99 * MS),
        Some((start + delay, start))
    );
    // Due already as it is laid out: shown from now, its whole delay ahead.
    let now = start + delay;
    assert_eq!(plan(Some(start), delay, now), Some((now + delay, now)));
    let now = start + 1000 * MS;
    assert_eq!(plan(Some(start), delay, now), Some((now + delay, now)));
}

#[crate::test]
fn a_moving_picture_wakes_its_view_once_a_frame_at_each_frames_own_delay(cx: &mut TestAppContext) {
    let (window, renders) = picture_window(cx, moving(&[100, 50, 200]));
    assert!(
        !asked_for_a_frame(cx, window),
        "no animation frame is asked for"
    );
    let mut seen = vec![shown(cx, window)];

    // Each frame stays its own delay: 100, 50 and 200 ms, then the first
    // again.
    for (step, delay) in [100u32, 50, 200, 100].into_iter().enumerate() {
        let rendered = renders.get();
        wait(cx, MS * (delay - 1));
        assert_eq!(
            renders.get(),
            rendered,
            "step {step}: not woken before the frame is due"
        );
        assert_eq!(
            Some(&shown(cx, window)),
            seen.last(),
            "step {step}: the frame stays"
        );
        wait(cx, MS);
        assert_eq!(
            renders.get(),
            rendered + 1,
            "step {step}: woken once as the frame is due"
        );
        assert!(
            !asked_for_a_frame(cx, window),
            "step {step}: no animation frame"
        );
        let now = shown(cx, window);
        assert_ne!(Some(&now), seen.last(), "step {step}: the next frame shows");
        seen.push(now);
    }
    assert_eq!(seen[3], seen[0], "three frames, then the first again");
    assert_eq!(seen.iter().collect::<BTreeSet<_>>().len(), 3);

    // Drawn again for something else before its frame (the second, of
    // 50 ms) is due, the picture keeps its wake and its frame.
    wait(cx, 20 * MS);
    with_window(cx, window, |window, _| window.refresh());
    draw(cx, window);
    let rendered = renders.get();
    assert_eq!(shown(cx, window), seen[4]);
    wait(cx, 29 * MS);
    assert_eq!(renders.get(), rendered, "not woken again early");
    wait(cx, MS);
    assert_eq!(
        renders.get(),
        rendered + 1,
        "woken 50 ms after the frame showed"
    );
    assert_ne!(shown(cx, window), seen[4]);
}

#[crate::test]
fn a_picture_in_an_inactive_window_stands_still_and_moves_again_when_it_is_active(
    cx: &mut TestAppContext,
) {
    let (window, renders) = picture_window(cx, moving(&[100, 100]));
    let first = shown(cx, window);
    set_active(cx, window, false);
    let rendered = renders.get();
    for _ in 0..5 {
        wait(cx, 100 * MS);
    }
    assert_eq!(renders.get(), rendered, "nothing wakes an inactive window");
    assert_eq!(shown(cx, window), first, "the picture stands still");
    assert!(!asked_for_a_frame(cx, window));

    // Its wake, pending as the window went inactive, wakes nothing either.
    set_active(cx, window, true);
    wait(cx, 60 * MS);
    set_active(cx, window, false);
    let rendered = renders.get();
    wait(cx, 100 * MS);
    assert_eq!(
        renders.get(),
        rendered,
        "a wake due while inactive wakes nothing"
    );
    assert_eq!(shown(cx, window), first);

    set_active(cx, window, true);
    let rendered = renders.get();
    wait(cx, 100 * MS);
    assert_eq!(renders.get(), rendered + 1, "active again, it moves on");
    assert_ne!(shown(cx, window), first);
}

#[crate::test]
fn a_picture_stands_still_while_motion_is_reduced(cx: &mut TestAppContext) {
    let (window, renders) = picture_window(cx, moving(&[100, 100]));
    let first = shown(cx, window);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    let rendered = renders.get();
    for _ in 0..5 {
        wait(cx, 100 * MS);
    }
    assert_eq!(renders.get(), rendered, "nothing wakes the view");
    assert_eq!(shown(cx, window), first);
    assert!(!asked_for_a_frame(cx, window));

    // A wake already pending as motion is reduced wakes nothing.
    cx.update(|cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    wait(cx, 60 * MS);
    let before = renders.get();
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    let rendered = renders.get();
    assert!(rendered > before, "reducing motion draws the window again");
    wait(cx, 100 * MS);
    assert_eq!(renders.get(), rendered);
    assert_eq!(shown(cx, window), first);

    cx.update(|cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    let rendered = renders.get();
    wait(cx, 100 * MS);
    assert_eq!(renders.get(), rendered + 1, "it moves again");
    assert_ne!(shown(cx, window), first);
}

#[crate::test]
fn a_picture_laid_out_late_moves_on_one_frame_and_waits_its_delay(cx: &mut TestAppContext) {
    let (window, renders) = picture_window(cx, moving(&[100, 100, 100, 100]));
    let first = shown(cx, window);
    let rendered = renders.get();
    // A second passes before anything runs: the wake set for 100 ms runs
    // then, and the picture is laid out 900 ms late.
    jump(cx, 1000 * MS);
    cx.run_until_parked();
    assert_eq!(renders.get(), rendered + 1, "woken once");
    let second = shown(cx, window);
    assert_ne!(second, first, "one frame on");
    // Not the nine frames it missed, one each time it is drawn: the next
    // waits its whole delay.
    let rendered = renders.get();
    wait(cx, 99 * MS);
    assert_eq!(
        renders.get(),
        rendered,
        "its next frame waits its whole delay"
    );
    assert_eq!(shown(cx, window), second);
    wait(cx, MS);
    assert_eq!(renders.get(), rendered + 1);
    assert_ne!(shown(cx, window), second);
}

/// A picture whose frames have no delay moves on each time the clock does,
/// one frame a wake, and never wakes its view in a loop of its own.
#[crate::test]
fn a_picture_of_frames_without_delay_moves_on_with_the_clock(cx: &mut TestAppContext) {
    let (window, renders) = picture_window(cx, moving(&[0, 0, 0]));
    let mut seen = shown(cx, window);
    cx.run_until_parked();
    let rendered = renders.get();
    for step in 0..3 {
        wait(cx, MS);
        assert_eq!(
            renders.get(),
            rendered + step + 1,
            "step {step}: one wake a ms"
        );
        let now = shown(cx, window);
        assert_ne!(now, seen, "step {step}: the next frame");
        seen = now;
    }
}

/// A view beside the picture's, notified on its own.
struct Other {
    renders: Rc<Cell<usize>>,
}

impl Render for Other {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().size(px(20.)).bg(rgb(0x336699))
    }
}

/// The picture's view and another, side by side.
struct Pair {
    picture: Entity<Picture>,
    other: Entity<Other>,
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .child(div().w(px(40.)).h(px(40.)).child(self.picture.clone()))
            .child(self.other.clone())
    }
}

/// A frame drawn while the picture's view is kept as it was (another view
/// changed) keeps the picture's wake: it moves on at its time.
#[crate::test]
fn a_picture_in_a_view_kept_from_the_last_frame_keeps_its_wake(cx: &mut TestAppContext) {
    let (renders, other_renders) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let image = moving(&[100, 100, 100]);
    let handle: WindowHandle<Pair> = cx.add_window({
        let (renders, other_renders) = (renders.clone(), other_renders.clone());
        move |_, cx| Pair {
            picture: cx.new(|_| Picture { image, renders }),
            other: cx.new(|_| Other {
                renders: other_renders,
            }),
        }
    });
    let window: AnyWindowHandle = handle.into();
    set_active(cx, window, true);
    draw(cx, window);
    let first = shown(cx, window);
    let other = handle.update(cx, |pair, _, _| pair.other.clone()).unwrap();
    let rendered = renders.get();
    for step in 0..3 {
        wait(cx, 30 * MS);
        let others = other_renders.get();
        other.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(
            other_renders.get(),
            others + 1,
            "step {step}: the other view renders"
        );
        assert_eq!(
            renders.get(),
            rendered,
            "step {step}: the picture's view is kept"
        );
        assert_eq!(shown(cx, window), first, "step {step}: and its frame");
    }
    wait(cx, 10 * MS);
    assert_eq!(renders.get(), rendered + 1, "woken at 100 ms");
    assert_ne!(shown(cx, window), first);
}

/// A list of 300 rows 20 px tall, 100 px of it shown, one of them a moving
/// picture: drawn by the row renderer itself or, with `row_view`, in a view
/// of its own. Every row the list renders is logged.
struct PictureList {
    state: ListState,
    image: Arc<RenderImage>,
    picture_row: usize,
    row_view: Option<Entity<PictureRow>>,
    rendered: Rc<RefCell<Vec<usize>>>,
}

/// A row that is a view of its own, showing a moving picture.
struct PictureRow {
    image: Arc<RenderImage>,
    rendered: Rc<RefCell<Vec<usize>>>,
    row: usize,
}

impl Render for PictureRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.rendered.borrow_mut().push(self.row);
        picture_row(&self.image)
    }
}

fn picture_row(image: &Arc<RenderImage>) -> crate::Div {
    div()
        .w(px(200.))
        .h(px(20.))
        .bg(rgb(0xeeeeee))
        .child(img(image.clone()).id("row-picture").size(px(20.)))
}

impl Render for PictureList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let image = self.image.clone();
        let rendered = self.rendered.clone();
        let picture = self.picture_row;
        let row_view = self.row_view.clone();
        div().size_full().bg(rgb(0xffffff)).child(
            list(self.state.clone(), move |row, _, _| {
                if row == picture {
                    if let Some(view) = &row_view {
                        return view.clone().into_any_element();
                    }
                    rendered.borrow_mut().push(row);
                    return picture_row(&image).into_any_element();
                }
                rendered.borrow_mut().push(row);
                div()
                    .w(px(200.))
                    .h(px(20.))
                    .bg(rgb(0x200000 + row as u32 * 0x30))
                    .into_any_element()
            })
            .w(px(200.))
            .h(px(100.)),
        )
    }
}

/// Opens a [`PictureList`] whose picture is in row `picture_row`, active,
/// and scrolls it until its list has a layer.
fn picture_list(
    cx: &mut TestAppContext,
    picture_row: usize,
    row_view: bool,
) -> (AnyWindowHandle, Rc<RefCell<Vec<usize>>>) {
    let image = moving(&[100, 100, 100]);
    let rendered = Rc::new(RefCell::new(Vec::new()));
    let handle: WindowHandle<PictureList> = cx.add_window({
        let (image, rendered) = (image.clone(), rendered.clone());
        move |_, cx| PictureList {
            state: ListState::new(300, ListAlignment::Top, px(0.)).measure_all(),
            row_view: row_view.then(|| {
                cx.new(|_| PictureRow {
                    image: image.clone(),
                    rendered: rendered.clone(),
                    row: picture_row,
                })
            }),
            image,
            picture_row,
            rendered,
        }
    });
    let window: AnyWindowHandle = handle.into();
    set_active(cx, window, true);
    draw(cx, window);
    draw(cx, window);
    wheel(cx, window, -1.);
    wheel(cx, window, -1.);
    (window, rendered)
}

/// Scrolls by `dy` with the wheel over the list, and draws the frame that
/// follows, unless the scroll drew it.
fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, dy: f32) {
    let frame = with_window(cx, window, |window, _| window.fast_layers.frame);
    with_window(cx, window, |window, cx| {
        window.dispatch_event(
            crate::PlatformInput::Scroll(ScrollEvent {
                position: point(px(20.), px(20.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                modifiers: Default::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }),
            cx,
        );
    });
    if with_window(cx, window, |window, _| window.fast_layers.frame) == frame {
        draw(cx, window);
    }
}

/// What the window's only scroll container decided in the last frame.
fn decision(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<Decision> {
    with_window(cx, window, |window, _| {
        assert_eq!(window.fast_layers.layers.len(), 1, "one layer");
        let id = window.fast_layers.layers.keys().next().unwrap().clone();
        last_decision(window, &id)
    })
}

fn drain(log: &Rc<RefCell<Vec<usize>>>) -> BTreeSet<usize> {
    log.borrow_mut().drain(..).collect()
}

/// A list whose row shows a moving picture is composited from its layer
/// while it scrolls and while the picture moves: the picture's wake renders
/// the rows the list shows again, as any notification of the view holding
/// the list does, and the picture shows its next frame. Upstream's request
/// for an animation frame kept the list off its layer for as long as the
/// picture was on screen.
#[crate::test]
fn a_list_showing_a_moving_picture_keeps_its_layer(cx: &mut TestAppContext) {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let (window, log) = picture_list(cx, 2, false);
    assert_eq!(decision(cx, window), Some(Decision::Repaint), "promoted");
    for step in 0..4 {
        wheel(cx, window, -1.);
        assert_eq!(
            decision(cx, window),
            Some(Decision::Composite),
            "scroll {step}"
        );
    }
    let mut shown = tiles(cx, window);
    drain(&log);
    for step in 0..3 {
        wait(cx, 100 * MS);
        assert!(
            drain(&log).contains(&2),
            "step {step}: woken, the picture's row renders"
        );
        assert!(!asked_for_a_frame(cx, window));
        assert_eq!(
            decision(cx, window),
            Some(Decision::Composite),
            "step {step}"
        );
        let now = tiles(cx, window);
        assert_ne!(now, shown, "step {step}: the next frame shows");
        shown = now;
        wheel(cx, window, -1.);
        assert_eq!(
            decision(cx, window),
            Some(Decision::Composite),
            "step {step}: scroll"
        );
        drain(&log);
    }
}

/// A moving picture in a row that is a view of its own wakes that view
/// alone: only its row renders again, the layer keeping the others.
#[crate::test]
fn a_moving_picture_in_a_row_view_renders_its_row_alone(cx: &mut TestAppContext) {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let (window, log) = picture_list(cx, 2, true);
    wheel(cx, window, -1.);
    assert_eq!(decision(cx, window), Some(Decision::Composite));
    let mut shown = tiles(cx, window);
    drain(&log);
    for step in 0..3 {
        wait(cx, 100 * MS);
        assert_eq!(
            drain(&log),
            BTreeSet::from([2]),
            "step {step}: its row alone"
        );
        assert_eq!(
            decision(cx, window),
            Some(Decision::Composite),
            "step {step}"
        );
        let now = tiles(cx, window);
        assert_ne!(now, shown, "step {step}: the next frame shows");
        shown = now;
    }
}

/// A moving picture held in a list's layer past the rows it shows is moving
/// when a scroll brings it into view: not the frame it had when the layer
/// rendered it, however long ago that was.
#[crate::test]
fn a_moving_picture_scrolled_into_view_from_the_layer_is_moving(cx: &mut TestAppContext) {
    if !crate::fast::layers::COMPILED {
        return;
    }
    for row_view in [false, true] {
        let (window, _) = picture_list(cx, 9, row_view);
        wheel(cx, window, -1.);
        assert_eq!(decision(cx, window), Some(Decision::Composite));
        assert!(tiles(cx, window).is_empty(), "row 9 is not shown yet");
        let painted_first = with_window(cx, window, |window, _| {
            let layer = window.fast_layers.layers.values().next().unwrap();
            layer.rows.held().any(|row| row == 9)
        });
        assert!(painted_first, "row_view {row_view}: the layer holds row 9");
        let mut seen = BTreeSet::new();
        for _ in 0..3 {
            wait(cx, 100 * MS);
            draw(cx, window);
        }
        // Into view, 20 px a frame.
        for _ in 0..12 {
            wheel(cx, window, -20.);
            seen.extend(tiles(cx, window));
            if !seen.is_empty() {
                break;
            }
        }
        assert_eq!(seen.len(), 1, "row_view {row_view}: the picture shows");
        let arrived = seen.clone();
        for _ in 0..3 {
            wait(cx, 100 * MS);
            seen.extend(tiles(cx, window));
        }
        assert!(
            seen.len() > arrived.len(),
            "row_view {row_view}: it moves on once in view ({seen:?})"
        );
        cx.update(|cx| cx.update_window(window, |_, window, _| window.remove_window()))
            .unwrap();
    }
}
