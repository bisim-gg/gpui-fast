//! How a mouse wheel notch moves a scroll area. By default as upstream does:
//! at once, by the platform's lines times the area's line height. An app can
//! ask for Bisim's smooth wheel instead (`WheelScrolling::Smooth`): 100 px
//! per notch at Windows' default of three lines, glided on Bisim Glide
//! (`bisim::glide`), a notch during a glide carrying it on with no step in
//! its speed. A precise scroll (a touchpad), a scrollbar drag and every
//! scroll set by code stay as they are.
//!
//! A glide belongs to one scroll container for its whole life: a notch is
//! hit tested as upstream does, and the container's wheel listener hands it
//! here ([`div_wheel`] for a div or a `uniform_list`, [`list_wheel`] for a
//! `list`), which starts a glide or gives the running one its next notch
//! ([`WindowWheel`], one per window). Each frame, before the window is
//! drawn, the glides step their containers to where the glide is when that
//! frame will be on screen (`bisim::frame_clock`), through the container's
//! own offset (a list's own `StateInner::scroll`) and the same notes and
//! notification its listener sends for a wheel, so a frame of a glide is a
//! frame that only scrolled. A step is taken only when it changes the device
//! pixel the content is drawn at. Frames come from `Window::on_next_frame`,
//! never `request_animation_frame` (which keeps a scroll layer from
//! compositing) or `refresh` (which draws everything again). A glide ends
//! where it was going, or when something else moves its container: a
//! scrollbar, a `ScrollHandle`, code scrolling to an item ([`list_jumped`],
//! called by every `ListState` method that moves a list). A glide that
//! settles leaves its cadence for the next glide of its container, for the
//! pause of a slow roll not to start it over. While glides run under a still
//! pointer, hover is held still as after a wheel event ([`holds_hover`]);
//! when the last settles, hover is held once more as after a notch, and
//! follows the pointer again 110 ms later.
//!
//! `BISIM_SCROLL_TRACE=1` logs each notch, each step and each glide's end
//! (target `bisim::wheel`, level info), with the frame times and what the
//! container's scroll layer did.

use crate::bisim::{
    frame_clock::{FrameClock, Pace},
    glide::{Glide, Kind, Memory, Notch, WheelRate, lead_bound},
};
use crate::{
    App, Count, ElementId, EntityId, Global, GlobalElementId, Hitbox, Interactivity, ListItem,
    ListItemSummary, ListOffset, ListState, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource,
    Size, StateInner, Style, Window, point, px,
};
use scheduler::Instant;
use smallvec::SmallVec;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use sum_tree::{Bias, SumTree};

/// How a wheel notch scrolls in an app, set as a global:
/// `cx.set_global(WheelScrolling::Smooth)`. It can change at any time; a
/// glide in flight then lands where it was going.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelScrolling {
    /// Upstream's: a notch moves at once, by lines times the line height.
    #[default]
    Instant,
    /// Bisim's: 100/3 px per line, glided on Bisim Glide.
    Smooth,
}

impl Global for WheelScrolling {}

/// Whether a fast spin of the wheel moves farther per notch under
/// [`WheelScrolling::Smooth`], set as a global:
/// `cx.set_global(WheelAcceleration::On)`. Off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelAcceleration {
    /// Every notch moves its own distance.
    #[default]
    Off,
    /// From 28 notches a second, a notch moves up to 2.5 times its
    /// distance, but no farther than its own while the glide is already
    /// 1.5 times the area's length ahead of the content.
    On,
}

impl Global for WheelAcceleration {}

/// Pixels per wheel line, whatever the area's own line height: a notch of
/// Windows' default three lines moves 100 px.
const LINE: f64 = 100. / 3.;
/// The share of the area's length a notch moves when Windows is set to
/// scroll "one screen at a time": most of it, so the lines read last stay in
/// view.
const PAGE: f64 = 0.875;
/// Lines at or past which a notch means a page: Windows sends "one screen at
/// a time" as about 4.29e9 lines.
const PAGE_LINES: f64 = 1e6;
/// The lines Windows sends for one whole detent when it scrolls "one screen
/// at a time": the largest u32 as the f32 it arrives in, 2^32. A wheel with
/// finer steps sends a share of it per event, and moves that share of a
/// page.
const PAGE_NOTCH: f64 = 4_294_967_296.;
/// The lines a notch scrolls where the system's setting is not read (other
/// platforms, tests): Windows' default.
const LINES_PER_NOTCH: f64 = 3.;
/// Distances shorter than this, in pixels, are no distance: a notch that
/// would move a new glide less starts none.
const SAME: f64 = 0.01;
/// How far from the edge it leaves a step must put a list before it is
/// taken: a list's tail rules re-follow its end within a pixel, which would
/// take a smaller step back. A div leaves an edge on its first step.
const LEAVE_EDGE_HOLD: f64 = 1.5;
/// How much further the end of a list must move, in pixels, for a glide
/// bound for it to follow.
const END_MOVED: f64 = 0.5;
/// How much short of its step a container may move before an edge is taken
/// to have stopped it: more than the rounding of a sum of steps.
const CUT: f64 = 1e-6;

// The glides: one per scroll container, run by the window it is in.

/// Whether the app asked for the smooth wheel.
fn smooth(cx: &App) -> bool {
    cx.try_global::<WheelScrolling>() == Some(&WheelScrolling::Smooth)
}

/// Whether the app asked for wheel acceleration.
fn accelerated(cx: &App) -> bool {
    cx.try_global::<WheelAcceleration>() == Some(&WheelAcceleration::On)
}

/// What names a glide: the address of the offset it moves.
fn key_of<T>(offset: &Rc<T>) -> usize {
    Rc::as_ptr(offset) as *const () as usize
}

/// The glides running in a window, a field of `Window`, with what the
/// glides that settled left for the next ones and the window's frame clock.
#[derive(Default)]
pub(crate) struct WindowWheel {
    tracks: SmallVec<[Track; 2]>,
    /// What each settled glide left, by its container's key.
    kept: SmallVec<[Kept; 2]>,
    clock: FrameClock,
    /// Whether a tick waits for the next frame.
    tick_scheduled: bool,
    /// Draws the window again when the app changes `WheelScrolling`, once a
    /// scroll container was painted while the app did not glide (see
    /// [`DivWheel::paint`]).
    watch: Option<crate::Subscription>,
}

/// The frame clock of `window` (see `bisim::frame_clock`).
pub(crate) fn frame_clock(window: &Window) -> &FrameClock {
    &window.bisim_wheel.clock
}

/// What a glide that settled leaves for the next glide of its container,
/// while the container stands where it left it.
struct Kept {
    key: usize,
    memory: Memory,
    stood: Stood,
}

/// Where a container stood when its glide settled: a div's offset as it
/// was written, a list's top row and how far into it.
#[derive(Clone, Copy, PartialEq)]
enum Stood {
    Div(Point<Pixels>),
    List(ListOffset),
}

impl WindowWheel {
    /// Keeps what a glide of `key` left, the container standing at `stood`.
    fn keep(&mut self, key: usize, memory: Memory, stood: Stood, now: Instant) {
        self.kept
            .retain(|kept| kept.key != key && !kept.memory.expired(now));
        self.kept.push(Kept { key, memory, stood });
    }

    /// Forgets what a glide of `key` left.
    fn forget(&mut self, key: usize) {
        self.kept.retain(|kept| kept.key != key);
    }

    /// What a new glide of `key` starts from at `now`, its container
    /// standing at `stood`: what the last left, if it is not too old and
    /// nothing moved the container since.
    fn recall(&mut self, key: usize, stood: Stood, now: Instant) -> Option<Memory> {
        let ix = self.kept.iter().position(|kept| kept.key == key)?;
        let kept = self.kept.swap_remove(ix);
        (kept.stood == stood && !kept.memory.expired(now)).then_some(kept.memory)
    }
}

/// Why a glide ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// It reached its target.
    Settled,
    /// An edge stopped it short.
    Stopped,
    /// It went to its target at once: motion reduced, or the app went back
    /// to upstream's wheel.
    Landed,
    /// Something else wrote the offset.
    Written,
    /// Code moved the list.
    Jumped,
    /// Its container is gone.
    Gone,
    /// Its list was never laid out.
    Unlaid,
    /// A precise scroll (a touchpad, a touchscreen) came.
    Precise,
    /// A wheel with Ctrl, Alt or the platform key came.
    Modifier,
    /// A wheel came once the app went back to upstream's wheel.
    Instant,
}

impl End {
    fn name(self) -> &'static str {
        match self {
            End::Settled => "settled",
            End::Stopped => "stopped",
            End::Landed => "landed",
            End::Written => "written",
            End::Jumped => "jumped",
            End::Gone => "gone",
            End::Unlaid => "unlaid",
            End::Precise => "precise",
            End::Modifier => "modifier",
            End::Instant => "instant",
        }
    }

    /// Whether the glide's cadence stays for the next glide: only when it
    /// ended on its own, where nothing else moved its container.
    fn keeps(self) -> bool {
        matches!(self, End::Settled | End::Stopped)
    }
}

/// One scroll container's glide.
struct Track {
    key: usize,
    sink: Sink,
    /// The glide, in the container's own delta from where it began: a
    /// positive y moves the content down, as a wheel turned up does.
    glide: Glide,
    /// How fast the wheel turns over this container, for acceleration.
    rate: WheelRate,
    /// How far along the glide the container has been moved.
    sent: Point<f64>,
    /// The axes an edge stopped short of their step: they move no more.
    ended: Point<bool>,
    trace: Option<Box<Trace>>,
}

/// What a glide moves.
enum Sink {
    /// The offset of a div's scroll container (a `uniform_list`'s too), the
    /// cell its wheel listener writes.
    Div(DivSink),
    /// A `list`'s state, moved by its own `StateInner::scroll`.
    List(ListSink),
}

impl Track {
    /// A glide of the container `key`, moving `sink`, whose first notch was
    /// dispatched `now`, from what the last glide of the container left.
    fn new(key: usize, sink: Sink, memory: Option<Memory>, now: Instant) -> Self {
        Self {
            key,
            sink,
            glide: Glide::new(now, memory.as_ref()),
            rate: memory.map(|memory| memory.rate).unwrap_or_default(),
            sent: Point::default(),
            ended: Point::default(),
            trace: tracing().then(|| Box::new(Trace::new(now))),
        }
    }

    fn is_div(&self) -> bool {
        matches!(self.sink, Sink::Div(_))
    }

    fn is_list(&self) -> bool {
        matches!(self.sink, Sink::List(_))
    }

    /// Where its container stands, if it can be read.
    fn stood(&self) -> Option<Stood> {
        match &self.sink {
            Sink::Div(div) => Some(Stood::Div(div.written)),
            Sink::List(list) => {
                let state = list.state.upgrade()?;
                let state = state.try_borrow().ok()?;
                Some(Stood::List(state.logical_scroll_top()))
            }
        }
    }

    /// The distance of a notch of `distance` on each axis, `detents` notches
    /// of the wheel (given only under [`WheelAcceleration::On`]), over an
    /// area `viewport` long on each axis: times the wheel's rate multiplier,
    /// but adding no distance while the target leads by 1.5 viewports.
    /// Returns it and the multiplier taken on its longer axis.
    fn accelerate(
        &mut self,
        distance: Point<f64>,
        detents: f64,
        viewport: Point<f64>,
        now: Instant,
    ) -> (Point<f64>, f64) {
        if detents == 0. {
            return (distance, 1.);
        }
        let multiplier = self.rate.multiplier(now, detents);
        let ahead = self.glide.ahead_at(self.glide.time_of(now));
        let axis = |distance: f64, ahead: f64, viewport: f64| {
            if distance == 0. {
                (0., 1.)
            } else {
                let multiplier = lead_bound(multiplier, distance, ahead, viewport);
                (distance * multiplier, multiplier)
            }
        };
        let (x, x_multiplier) = axis(distance.x, ahead.x, viewport.x);
        let (y, y_multiplier) = axis(distance.y, ahead.y, viewport.y);
        let longer = if distance.x.abs() > distance.y.abs() {
            x_multiplier
        } else {
            y_multiplier
        };
        (point(x, y), longer)
    }
}

/// A notch's wheel detents, signed by the way it scrolls: its lines over the
/// lines a notch scrolls, so a notch is one detent whatever that setting is.
/// None while the app has not turned acceleration on (the setting is then
/// not read), and for a notch that means a page, which is not accelerated.
fn detents(lines: Point<f64>, cx: &App) -> Option<f64> {
    if !accelerated(cx) {
        return None;
    }
    let lines = if lines.x.abs() > lines.y.abs() {
        lines.x
    } else {
        lines.y
    };
    (lines.abs() < PAGE_LINES).then(|| lines / lines_per_notch(cx))
}

/// The lines a wheel notch scrolls: the system's setting on Windows,
/// Windows' default elsewhere and in tests.
fn lines_per_notch(cx: &App) -> f64 {
    #[cfg(target_os = "windows")]
    if !cx.is_test() {
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        let mut lines = 0_u32;
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                Some(&mut lines as *mut u32 as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if read.is_ok() && lines > 0 && f64::from(lines) < PAGE_LINES {
            return f64::from(lines);
        }
    }
    let _ = cx;
    LINES_PER_NOTCH
}

struct DivSink {
    offset: Weak<RefCell<Point<Pixels>>>,
    /// How far the content scrolls, as of its last paint.
    max: Point<Pixels>,
    /// The offset the glide last wrote. The cell holds it until something
    /// else writes it (a scrollbar, a `ScrollHandle`, the clamp after the
    /// content shrank), which ends the glide where that put it.
    written: Point<Pixels>,
    /// Where the glide has the content, unrounded: where it began plus what
    /// it sent. Nothing else writes the offset while it glides, so this is
    /// what is written, and the glide lands exactly on its target.
    exact: Point<f64>,
    context: DivContext,
}

/// What a div's wheel listener does once it has moved the offset, which a
/// glide does on each step for the frame to be one that only scrolled.
#[derive(Clone)]
struct DivContext {
    subtrees: SmallVec<[GlobalElementId; 2]>,
    container: crate::fast::layers::invalidate::ScrollContainer,
    view: EntityId,
    /// The container's id, for the trace to read what its layer did.
    layer: Option<GlobalElementId>,
}

/// What a scroll container's wheel listener needs to glide, taken as it is
/// painted: nothing while the app does not glide and no glide is landing
/// in the window.
pub(crate) struct DivWheel(Option<Box<DivPainted>>);

struct DivPainted {
    offset: Weak<RefCell<Point<Pixels>>>,
    key: usize,
    line_height: Pixels,
    max: Point<Pixels>,
    viewport: Size<Pixels>,
    allow_concurrent_scroll: bool,
    context: DivContext,
}

impl DivWheel {
    /// Called as the wheel listener of `interactivity`'s scroll container,
    /// whose offset is `offset`, is painted at `hitbox`. A glide of that
    /// offset learns how far the content now scrolls. The offset is not
    /// borrowed. While the app does not glide the listener takes nothing,
    /// and so cannot glide until it is painted again: the window is then
    /// drawn again as soon as the app changes `WheelScrolling`.
    pub(crate) fn paint(
        interactivity: &Interactivity,
        hitbox: &Hitbox,
        style: &Style,
        offset: &Rc<RefCell<Point<Pixels>>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        if !smooth(cx) && window.bisim_wheel.tracks.is_empty() {
            if window.bisim_wheel.watch.is_none() {
                let handle = window.handle;
                window.bisim_wheel.watch = Some(cx.observe_global::<WheelScrolling>(move |cx| {
                    handle.update(cx, |_, window, _| window.refresh()).ok();
                }));
            }
            return Self(None);
        }
        let key = key_of(offset);
        let max =
            crate::fast::layers::wheel::scroll_max(interactivity, hitbox.bounds, style, window);
        for track in &mut window.bisim_wheel.tracks {
            if track.key == key
                && let Sink::Div(div) = &mut track.sink
            {
                div.max = max;
            }
        }
        let context = DivContext {
            subtrees: crate::fast::retained::enclosing_retained_subtrees(window),
            container: crate::fast::layers::invalidate::painted_container(window, interactivity),
            view: window.current_view(),
            layer: tracing().then(|| crate::fast::global_id::current(window)),
        };
        Self(Some(Box::new(DivPainted {
            offset: Rc::downgrade(offset),
            key,
            line_height: window.line_height(),
            max,
            viewport: hitbox.bounds.size,
            allow_concurrent_scroll: style.allow_concurrent_scroll,
            context,
        })))
    }
}

impl DivPainted {
    /// The wheel lines behind each axis of `mapped`, the event's delta as
    /// the listener mapped it onto the container's axes: the event's own
    /// where the mapping took an axis whole, so three lines stay three.
    fn lines(&self, event: &ScrollEvent, mapped: Point<Pixels>) -> Point<f64> {
        let pixels = event.delta.pixel_delta(self.line_height);
        let lines = match event.delta {
            crate::ScrollDelta::Lines(lines) => lines,
            crate::ScrollDelta::Pixels(_) => Point::default(),
        };
        let axis = |mapped: Pixels| {
            if mapped == Pixels::ZERO {
                0.
            } else if mapped == pixels.x {
                f64::from(lines.x)
            } else if mapped == pixels.y {
                f64::from(lines.y)
            } else {
                mapped.to_f64() / self.line_height.to_f64()
            }
        };
        point(axis(mapped.x), axis(mapped.y))
    }

    /// Where the offset may go: within [-max, 0] on each axis.
    fn clamp(&self, offset: Point<f64>) -> Point<f64> {
        clamp_offset(offset, self.max)
    }
}

fn clamp_offset(offset: Point<f64>, max: Point<Pixels>) -> Point<f64> {
    point(
        offset.x.clamp(-max.x.to_f64(), 0.),
        offset.y.clamp(-max.y.to_f64(), 0.),
    )
}

fn to_f64(offset: Point<Pixels>) -> Point<f64> {
    point(offset.x.to_f64(), offset.y.to_f64())
}

/// How far `lines` of a wheel move an area `length` long: 100/3 px a line,
/// or, for a notch that means a page, 0.875 of the area per whole detent.
fn notch_distance(lines: f64, length: Pixels) -> f64 {
    if lines.abs() >= PAGE_LINES {
        lines / PAGE_NOTCH * PAGE * length.to_f64()
    } else {
        lines * LINE
    }
}

/// The device pixel an offset of `logical` pixels is drawn at, at `scale`:
/// rounded half toward zero, as scroll layers snap a scroll offset.
fn device_pixel(logical: f32, scale: f32) -> f32 {
    crate::util::round_half_toward_zero(logical * scale)
}

/// A wheel event over a div's scroll container, its delta mapped onto the
/// container's axes (`delta`), while its offset is `offset`. Returns whether
/// a glide took it. Otherwise the listener moves the offset by `delta` at
/// once, as upstream does: unchanged, or the smooth wheel's distance under
/// reduced motion, or with what a glide still had to go once the app stopped
/// gliding. It runs while the listener holds the offset, so it never
/// borrows it.
pub(crate) fn div_wheel(
    wheel: &DivWheel,
    event: &ScrollEvent,
    delta: (&mut Pixels, &mut Pixels),
    offset: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(painted) = wheel.0.as_deref() else {
        return false;
    };
    let (delta_x, delta_y) = delta;
    let modifiers = event.modifiers;
    // A precise scroll (a touchpad, a touchscreen) or a wheel with a modifier
    // moves as upstream has it. A glide under it stops where it stands.
    if event.delta.precise()
        || event.source == ScrollSource::Touch
        || modifiers.control
        || modifiers.alt
        || modifiers.platform
    {
        let why = if event.delta.precise() {
            End::Precise
        } else {
            End::Modifier
        };
        cancel(window, painted.key, why, cx);
        return false;
    }
    let mapped = point(*delta_x, *delta_y);
    if mapped == Point::default() {
        return false;
    }
    let lines = painted.lines(event, mapped);
    let mut distance = point(
        notch_distance(lines.x, painted.viewport.width),
        notch_distance(lines.y, painted.viewport.height),
    );
    if !painted.allow_concurrent_scroll && distance.x != 0. && distance.y != 0. {
        if delta_x.abs() > delta_y.abs() {
            distance.y = 0.;
        } else {
            distance.x = 0.;
        }
    }

    let gliding = smooth(cx);
    if !gliding || cx.reduce_motion() {
        // At once. A glide still under way lands first.
        let rest = land(window, painted.key, offset, cx);
        if gliding {
            let rest = rest.unwrap_or_default();
            *delta_x = px((distance.x + rest.x) as f32);
            *delta_y = px((distance.y + rest.y) as f32);
        } else if let Some(rest) = rest {
            *delta_x += px(rest.x as f32);
            *delta_y += px(rest.y as f32);
        }
        return false;
    }

    let now = cx.background_executor().now();
    let mut index = window
        .bisim_wheel
        .tracks
        .iter()
        .position(|track| track.key == painted.key && track.is_div());
    if let Some(ix) = index {
        // Something else moved the offset since the glide's last step, or
        // an edge stopped the glide: a notch starts again from here.
        let track = &window.bisim_wheel.tracks[ix];
        let written = match &track.sink {
            Sink::Div(div) => div.written,
            Sink::List(_) => offset,
        };
        if written != offset || track.ended.x || track.ended.y {
            let track = window.bisim_wheel.tracks.remove(ix);
            let why = if written != offset {
                End::Written
            } else {
                End::Stopped
            };
            end(window, track, why, now);
            index = None;
        }
    }
    let ix = match index {
        Some(ix) => {
            let track = &mut window.bisim_wheel.tracks[ix];
            if let Sink::Div(div) = &mut track.sink {
                div.max = painted.max;
                div.context = painted.context.clone();
            }
            ix
        }
        None => {
            // The offset can stand past the end until the area is laid out
            // again (a wheel moves it unclamped): the glide starts where
            // that will put it. At the edge the notch turns toward there is
            // nothing to glide.
            let origin = painted.clamp(to_f64(offset));
            let reach = painted.clamp(origin + distance) - origin;
            if reach.x.abs() < SAME && reach.y.abs() < SAME {
                return true;
            }
            let wheel = &mut window.bisim_wheel;
            let memory = wheel.recall(painted.key, Stood::Div(offset), now);
            let sink = Sink::Div(DivSink {
                offset: painted.offset.clone(),
                max: painted.max,
                written: offset,
                exact: origin,
                context: painted.context.clone(),
            });
            wheel
                .tracks
                .push(Track::new(painted.key, sink, memory, now));
            wheel.tracks.len() - 1
        }
    };
    let track = &mut window.bisim_wheel.tracks[ix];
    let viewport = point(
        painted.viewport.width.to_f64(),
        painted.viewport.height.to_f64(),
    );
    let (delta, multiplier) = match detents(lines, cx) {
        Some(detents) => track.accelerate(distance, detents, viewport, now),
        None => (distance, 1.),
    };
    let Sink::Div(div) = &track.sink else {
        return true;
    };
    // The range in the glide's coordinates: from where it began, the
    // offset may go down to -max and up to 0.
    let origin = div.exact - track.sent;
    let max = to_f64(div.max);
    let kinds = track.glide.notch(&Notch {
        dispatched: now,
        delta,
        lo: point(-max.x, -max.y) - origin,
        hi: -origin,
    });
    track.trace_notch(lines, delta, kinds, multiplier);
    schedule(window);
    true
}

/// Ends the glide of the offset `key`, if any, where it stands, and forgets
/// what an earlier glide of it left.
fn cancel(window: &mut Window, key: usize, why: End, cx: &App) {
    let tracks = &mut window.bisim_wheel.tracks;
    if let Some(ix) = tracks.iter().position(|track| track.key == key) {
        let now = cx.background_executor().now();
        let track = tracks.remove(ix);
        end(window, track, why, now);
    }
    window.bisim_wheel.forget(key);
}

/// Ends the glide of the offset `key`, if any, and returns how far it still
/// had to go from `offset`, for the offset to be moved there at once.
fn land(window: &mut Window, key: usize, offset: Point<Pixels>, cx: &App) -> Option<Point<f64>> {
    window.bisim_wheel.forget(key);
    let tracks = &mut window.bisim_wheel.tracks;
    let ix = tracks
        .iter()
        .position(|track| track.key == key && track.is_div())?;
    let track = tracks.remove(ix);
    let now = cx.background_executor().now();
    let rest = match &track.sink {
        Sink::Div(div) => (div.written == offset).then(|| {
            let end = clamp_offset(div.exact + (track.glide.target() - track.sent), div.max);
            end - to_f64(offset)
        }),
        Sink::List(_) => None,
    };
    let why = if rest.is_some() {
        End::Landed
    } else {
        End::Written
    };
    end(window, track, why, now);
    rest
}

/// Logs a glide's end, `why`, and keeps its cadence for the next glide of
/// its container, or forgets the last one's.
fn end(window: &mut Window, track: Track, why: End, now: Instant) {
    let stood = if why.keeps() { track.stood() } else { None };
    end_standing(window, track, why, now, stood);
}

/// [`end`], its container standing at `stood`, read by the caller where the
/// track cannot read it (a list whose state the caller borrows).
fn end_standing(window: &mut Window, track: Track, why: End, now: Instant, stood: Option<Stood>) {
    track.finish(why, now);
    let wheel = &mut window.bisim_wheel;
    match stood.filter(|_| why.keeps()) {
        Some(stood) => wheel.keep(track.key, track.glide.memory(track.rate), stood, now),
        None => wheel.forget(track.key),
    }
}

fn schedule(window: &mut Window) {
    if !window.bisim_wheel.tick_scheduled {
        window.bisim_wheel.tick_scheduled = true;
        window.on_next_frame(tick);
    }
}

/// Moves every glide of the window to where it is when the frame about to
/// be drawn is on screen. Runs before the frame is drawn, so each step is
/// drawn in it.
fn tick(window: &mut Window, cx: &mut App) {
    window.bisim_wheel.tick_scheduled = false;
    // Whether hover is held still as the tick begins, for a glide (see
    // `holds_hover`): read before the glides are taken out to step.
    let held =
        !window.bisim_wheel.tracks.is_empty() && crate::fast::layers::hover_freeze::frozen(window);
    let now = cx.background_executor().now();
    let pace = crate::bisim::frame_clock::pace(window, cx);
    // When the app stops gliding, or motion is to be reduced, a glide under
    // way lands where it was going.
    let landing = !smooth(cx) || cx.reduce_motion();
    let scale = window.scale_factor();
    let tracks = std::mem::take(&mut window.bisim_wheel.tracks);
    let mut going = SmallVec::<[Track; 2]>::new();
    for mut track in tracks {
        match track.step(now, pace, landing, scale, window, cx) {
            None => going.push(track),
            Some(why) => end(window, track, why, now),
        }
    }
    let wheel = &mut window.bisim_wheel;
    going.extend(wheel.tracks.drain(..));
    wheel.tracks = going;
    if !wheel.tracks.is_empty() {
        schedule(window);
    } else if held {
        rearm_hover(window, cx);
    }
}

/// Whether a glide holds hover still in `window`: one runs. Hover is then
/// held while the pointer stays where the last wheel event found it, as
/// `fast::layers::hover_freeze` holds it for [`HOVER_FREEZE`] after a wheel
/// event: a glide moves rows under a still pointer for a few hundred
/// milliseconds after its last notch, and every row it moved under the
/// pointer would be rendered again for its hover, and could start an
/// animation that keeps the area off its scroll layer. A pointer that moves
/// hovers what is under it at once.
///
/// [`HOVER_FREEZE`]: crate::fast::layers::hover_freeze::HOVER_FREEZE
pub(crate) fn holds_hover(window: &Window) -> bool {
    !window.bisim_wheel.tracks.is_empty()
}

/// The window's last glide just settled with hover held still for it: holds
/// hover as a wheel event that moved nothing would, so that it follows the
/// pointer again, the window drawn once, [`HOVER_FREEZE`] after the glide as
/// after a notch. Nothing to do when something else holds it (a wheel event
/// within [`HOVER_FREEZE`], a swipe's fingers down), which draws the window
/// again itself as it ends.
///
/// [`HOVER_FREEZE`]: crate::fast::layers::hover_freeze::HOVER_FREEZE
fn rearm_hover(window: &mut Window, cx: &mut App) {
    if crate::fast::layers::hover_freeze::frozen(window) {
        return;
    }
    let settled = ScrollEvent {
        position: window.mouse_position(),
        delta: ScrollDelta::Lines(Point::default()),
        ..Default::default()
    };
    crate::fast::layers::hover_freeze::note_wheel(window, cx, &settled);
}

impl Track {
    /// Moves the container to where the glide is at `pace`'s present, or to
    /// the target when `land`. Returns why the glide ended, or None while it
    /// goes on.
    fn step(
        &mut self,
        now: Instant,
        pace: Pace,
        land: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<End> {
        match self.sink {
            Sink::Div(_) => self.step_div(now, pace, land, scale, window, cx),
            Sink::List(_) => self.step_list(now, pace, land, scale, window, cx),
        }
    }

    /// Where the glide is for the frame of `pace`, the target when `land`,
    /// and whether that is its last step.
    fn sample(&mut self, pace: Pace, land: bool) -> (Point<f64>, bool) {
        if land {
            (self.glide.target(), true)
        } else {
            let value = self.glide.sample(pace.present, pace.period);
            (value, self.glide.is_done())
        }
    }

    /// [`Track::step`] for a div's offset. An axis steps when its step
    /// changes the device pixel the content is drawn at; the last step goes
    /// whatever its size.
    fn step_div(
        &mut self,
        now: Instant,
        pace: Pace,
        land: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<End> {
        let Sink::Div(div) = &self.sink else {
            return Some(End::Gone);
        };
        let Some(offset) = div.offset.upgrade() else {
            return Some(End::Gone);
        };
        let Ok(current) = offset.try_borrow().map(|offset| *offset) else {
            return None;
        };
        if current != div.written {
            return Some(End::Written);
        }

        let (value, done) = self.sample(pace, land);
        let Sink::Div(div) = &mut self.sink else {
            return Some(End::Gone);
        };
        let ahead = value - self.sent;
        let to = clamp_offset(div.exact + ahead, div.max);
        let axis = |ahead: f64, ended: bool, from: Pixels, to: f64| {
            let moves = device_pixel(to as f32, scale) != device_pixel(from.as_f32(), scale);
            if !ended && ahead != 0. && (done || moves) {
                ahead
            } else {
                0.
            }
        };
        let step = point(
            axis(ahead.x, self.ended.x, div.written.x, to.x),
            axis(ahead.y, self.ended.y, div.written.y, to.y),
        );
        let mut moved = Point::default();
        if step != Point::default() {
            let cut;
            (moved, cut) = div.apply(step, &offset, window, cx);
            self.sent = self.sent + step;
            self.ended.x |= cut.x;
            self.ended.y |= cut.y;
        }
        if let Some(trace) = &mut self.trace {
            let decision = div
                .context
                .layer
                .as_ref()
                .and_then(|id| crate::fast::layers::policy::last_decision(window, id));
            trace.tick(
                self.key,
                (now, pace),
                value,
                step,
                moved,
                div.written,
                decision,
            );
        }

        let left = self.glide.target() - self.sent;
        let stopped = (self.ended.x || left.x == 0.) && (self.ended.y || left.y == 0.);
        if done {
            Some(if land { End::Landed } else { End::Settled })
        } else if stopped {
            Some(End::Stopped)
        } else {
            None
        }
    }

    /// Logs the glide's end, `why`, when traced.
    fn finish(&self, why: End, now: Instant) {
        if let Some(trace) = &self.trace {
            trace.finish(self.key, why, self.glide.target(), now);
        }
    }

    /// Logs a notch that moved the glide's target by `delta`, `lines` of the
    /// wheel, its distance multiplied by `multiplier`, and the plan it made
    /// on each axis.
    fn trace_notch(
        &self,
        lines: Point<f64>,
        delta: Point<f64>,
        kinds: Point<Option<Kind>>,
        multiplier: f64,
    ) {
        if self.trace.is_some() {
            let target = self.glide.target();
            log::info!(
                target: "bisim::wheel",
                "notch {:x} lines ({:.3}, {:.3}) distance ({:.2}, {:.2}) x{multiplier:.3} \
                 target ({:.2}, {:.2}) plan ({}, {})",
                self.key,
                lines.x,
                lines.y,
                delta.x,
                delta.y,
                target.x,
                target.y,
                plan_name(kinds.x, delta.x),
                plan_name(kinds.y, delta.y),
            );
        }
    }
}

/// What a notch made of an axis's glide, for the trace: the plan's kind,
/// "held" when the target did not move, "-" with no notch on the axis.
fn plan_name(kind: Option<Kind>, delta: f64) -> &'static str {
    match kind {
        Some(Kind::Push) => "push",
        Some(Kind::Carry) => "carry",
        Some(Kind::Catch) => "catch",
        Some(Kind::Brake) => "brake",
        Some(Kind::Stop) => "stop",
        None if delta != 0. => "held",
        None => "-",
    }
}

impl DivSink {
    /// Moves the offset by `step`, within where it can go, as the div's
    /// wheel listener does. Returns how far it moved, and on which axes an
    /// edge stopped it short.
    fn apply(
        &mut self,
        step: Point<f64>,
        offset: &RefCell<Point<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) -> (Point<f64>, Point<bool>) {
        let before = self.written;
        let wanted = self.exact + step;
        let exact = clamp_offset(wanted, self.max);
        let cut = point(
            step.x != 0. && (exact.x - wanted.x).abs() > CUT,
            step.y != 0. && (exact.y - wanted.y).abs() > CUT,
        );
        self.exact = exact;
        let written = point(px(exact.x as f32), px(exact.y as f32));
        *offset.borrow_mut() = written;
        self.written = written;
        if written != before {
            crate::fast::retained::invalidate_retained_subtrees(window, &self.context.subtrees);
            crate::fast::layers::invalidate::note_scrolled(window, &self.context.container);
            cx.notify(self.context.view);
        }
        (to_f64(written) - to_f64(before), cut)
    }
}

// Lists. A `list`'s offset lives in its state as a row and a distance into
// it, which splices and measurements carry along with the content, so a
// glide steps it from wherever it is at each frame: a prepend or a row
// measured again during a glide keeps the row it shows still. Its range is
// only as long as its rows are measured.

/// A list within this many pixels of its end is at it: its tail rules
/// re-follow the end from there.
const AT_END: f64 = 1.;

/// What a `list`'s wheel listener needs to glide: its state, and the view
/// that painted it, which each step notifies as the listener does.
pub(crate) struct ListWheel {
    state: ListState,
    view: EntityId,
}

impl ListWheel {
    /// Called as the list of `state`, painted by `view`, registers its wheel
    /// listener. The state is not borrowed.
    pub(crate) fn paint(state: &ListState, view: EntityId) -> Self {
        Self {
            state: state.clone(),
            view,
        }
    }
}

/// A `list`'s glide.
struct ListSink {
    state: Weak<RefCell<StateInner>>,
    view: EntityId,
    /// Set by [`list_jumped`] when code moves the list: the glide ends
    /// before its next step.
    jumped: Rc<Cell<bool>>,
    /// Whether the glide is bound for the list's end, where its target was
    /// clamped: it follows the end when content is appended during it.
    to_end: bool,
    /// The list's scroll layer, found for the trace.
    layer: Option<GlobalElementId>,
    /// What tells the list's state apart, which names its scroll layer.
    version: usize,
    /// Whether the list's scroll layer is drawn without its record for the
    /// rest of the glide (see [`glide_bypasses`]).
    bypass: Cell<bool>,
}

impl Drop for ListSink {
    fn drop(&mut self) {
        let _ = LIVE_LISTS.try_with(|lists| {
            if let Ok(mut lists) = lists.try_borrow_mut() {
                lists.retain(|(_, jumped)| !Rc::ptr_eq(jumped, &self.jumped));
            }
        });
    }
}

thread_local! {
    /// The lists gliding on this thread, by the address of their state,
    /// with their glide's `jumped` flag: what [`list_jumped`], which has no
    /// window, looks through.
    static LIVE_LISTS: RefCell<SmallVec<[(usize, Rc<Cell<bool>>); 2]>> = RefCell::default();
}

/// Called first by every `ListState` method that moves the list, and by
/// `List::prepaint` before it reveals a focused row: a glide of the list
/// ends where it stands, before its next step, and the code's position
/// wins. Splices and measurements do not call it: a glide goes on through
/// them. Compares addresses only, without borrowing the state.
pub(crate) fn list_jumped(state: &ListState) {
    let key = key_of(&state.0);
    let _ = LIVE_LISTS.try_with(|lists| {
        if let Ok(lists) = lists.try_borrow() {
            for (live, jumped) in lists.iter() {
                if *live == key {
                    jumped.set(true);
                }
            }
        }
    });
}

/// Where a list stands and how far it can go each way, as far as its rows
/// are measured.
struct ListRoom {
    /// The list's own height.
    height: Pixels,
    /// How far its content is scrolled, within [0, `max`]: its state can
    /// stand past that (at its last row, or nowhere at a bottom-aligned
    /// list's end), which `StateInner::scroll` would take for the end.
    top: Pixels,
    max: Pixels,
    /// Whether every row above the one at the top, and from it to the end,
    /// is measured: the room that way is then exact.
    exact_up: bool,
    exact_down: bool,
}

impl ListRoom {
    fn of(state: &StateInner) -> Option<Self> {
        let height = state.last_layout_bounds?.size.height;
        let max = list_max(state, height);
        let top = list_top(state, max);
        let first = offset_at(&state.items, top).item_ix;
        let mut cursor = state.items.cursor::<Count>(());
        let above: ListItemSummary = cursor.summary(&Count(first), Bias::Right);
        let below: ListItemSummary =
            cursor.summary(&Count(state.items.summary().count), Bias::Right);
        Some(Self {
            height,
            top,
            max,
            exact_up: !above.has_unknown_height,
            exact_down: !below.has_unknown_height,
        })
    }

    /// The room toward the start, in a glide's delta (positive).
    fn up(&self) -> f64 {
        self.top.to_f64()
    }

    /// The room toward the end, as a length.
    fn down(&self) -> f64 {
        (self.max - self.top).to_f64()
    }
}

/// How far a list of `height` scrolls, as `StateInner::scroll` has it.
fn list_max(state: &StateInner, height: Pixels) -> Pixels {
    let padding = state.last_padding.unwrap_or_default();
    (state.items.summary().height + padding.top + padding.bottom - height).max(px(0.))
}

/// How far a list's content is scrolled, within [0, `max`].
fn list_top(state: &StateInner, max: Pixels) -> Pixels {
    state
        .scroll_top(&state.logical_scroll_top())
        .max(px(0.))
        .min(max)
}

/// The row `top` pixels down a list's rows, and how far into it.
fn offset_at(items: &SumTree<ListItem>, top: Pixels) -> ListOffset {
    let (start, ..) = items.find::<ListItemSummary, _>((), &Down(top), Bias::Right);
    ListOffset {
        item_ix: start.count,
        offset_in_item: top - start.height,
    }
}

/// Seeks a list's rows by height, as `list.rs`'s own `Height` does.
struct Down(Pixels);

impl sum_tree::SeekTarget<'_, ListItemSummary, ListItemSummary> for Down {
    fn cmp(&self, other: &ListItemSummary, _: ()) -> std::cmp::Ordering {
        self.0
            .partial_cmp(&other.height)
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

/// How far short of a step a list may move for rounding alone, `at` pixels
/// down its content (its positions are f32): a few units in the last place.
fn slack(at: Pixels) -> f64 {
    let at = f32::from(at).abs().max(1.);
    f64::from(f32::from_bits(at.to_bits() + 1) - at) * 4.
}

/// Where a list's glide may end, in its delta from where it began: within
/// the room measured each way, on the sides where every row is measured;
/// both sides for a notch that turns the glide around (not the wheel's
/// chatter, which is added), whose old target may lie past what is
/// measured.
struct ListBounds {
    lo: f64,
    hi: f64,
}

impl ListBounds {
    fn new(room: &ListRoom, sent: f64, reverses: bool) -> Self {
        Self {
            lo: if room.exact_down || reverses {
                sent - room.down()
            } else {
                f64::NEG_INFINITY
            },
            hi: if room.exact_up || reverses {
                sent + room.up()
            } else {
                f64::INFINITY
            },
        }
    }

    fn clamp(&self, end: f64) -> f64 {
        end.clamp(self.lo, self.hi)
    }

    /// Whether a glide ending at `end` is bound for the list's end.
    fn reaches_end(&self, end: f64) -> bool {
        end - self.lo < AT_END
    }
}

/// A wheel event over a `list` (`wheel`, taken as it was painted), in the
/// bubble phase once its hitbox handles it. Returns whether it took the
/// event: a notch it glides, or under reduced motion moves the smooth
/// wheel's distance at once, with what a glide under way still had to go.
/// Otherwise the list's own listener moves it as upstream does, from where
/// it was painted, so nothing is moved here then: a precise scroll or a
/// wheel with a modifier first stops the list's glide where it stands, and
/// so does a notch once the app no longer glides.
pub(crate) fn list_wheel(
    wheel: &ListWheel,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let gliding = smooth(cx);
    if !gliding && window.bisim_wheel.tracks.is_empty() {
        return false;
    }
    let key = key_of(&wheel.state.0);
    let now = cx.background_executor().now();
    drop_jumped(window, now);
    let modifiers = event.modifiers;
    let lines = match event.delta {
        ScrollDelta::Lines(lines)
            if gliding
                && event.source != ScrollSource::Touch
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.platform =>
        {
            f64::from(lines.y)
        }
        _ => {
            let why = if !gliding {
                End::Instant
            } else if event.delta.precise() {
                End::Precise
            } else {
                End::Modifier
            };
            cancel(window, key, why, cx);
            return false;
        }
    };
    // A list scrolls only down and up.
    if lines == 0. {
        return false;
    }
    let Ok(mut state) = wheel.state.0.try_borrow_mut() else {
        return false;
    };
    let Some(room) = ListRoom::of(&state) else {
        return false;
    };
    let distance = notch_distance(lines, room.height);

    let mut index = window
        .bisim_wheel
        .tracks
        .iter()
        .position(|track| track.key == key && track.is_list());
    if cx.reduce_motion() {
        let rest = match index {
            Some(ix) => {
                let track = window.bisim_wheel.tracks.remove(ix);
                let rest = track.glide.target().y - track.sent.y;
                end(window, track, End::Landed, now);
                rest
            }
            None => 0.,
        };
        window.bisim_wheel.forget(key);
        apply_list(&mut state, &room, distance + rest, wheel.view, window, cx);
        return true;
    }
    // An edge stopped the glide: a notch starts again from here.
    if let Some(ix) = index
        && window.bisim_wheel.tracks[ix].ended.y
    {
        let track = window.bisim_wheel.tracks.remove(ix);
        let stood = Stood::List(state.logical_scroll_top());
        end_standing(window, track, End::Stopped, now, Some(stood));
        index = None;
    }
    let ix = match index {
        Some(ix) => ix,
        None => {
            // At the edge it is turned toward: nothing to glide. Upstream's
            // listener takes the notch, which moves nothing but runs the
            // scroll handler and notifies, as such a notch does upstream.
            if ListBounds::new(&room, 0., false).clamp(distance).abs() < SAME {
                return false;
            }
            let jumped = Rc::new(Cell::new(false));
            LIVE_LISTS.with_borrow_mut(|lists| lists.push((key, jumped.clone())));
            let wheel_state = &mut window.bisim_wheel;
            let memory = wheel_state.recall(key, Stood::List(state.logical_scroll_top()), now);
            let sink = Sink::List(ListSink {
                state: Rc::downgrade(&wheel.state.0),
                view: wheel.view,
                jumped,
                to_end: false,
                layer: None,
                version: state.version.id(),
                bypass: Cell::new(false),
            });
            wheel_state.tracks.push(Track::new(key, sink, memory, now));
            wheel_state.tracks.len() - 1
        }
    };
    let track = &mut window.bisim_wheel.tracks[ix];
    let (delta, multiplier) = match detents(point(0., lines), cx) {
        Some(detents) => track.accelerate(
            point(0., distance),
            detents,
            point(0., room.height.to_f64()),
            now,
        ),
        None => (point(0., distance), 1.),
    };
    let sent = track.sent.y;
    let old = track.glide.target().y;
    // The wheel's chatter is added to the target, not a turn.
    let reverses = delta.y * (old - sent) < 0. && !track.glide.chatters(now, delta).y;
    let bounds = ListBounds::new(&room, sent, reverses);
    // A notch back over rows not measured yet: the old target, which may
    // lie past them, is first brought within what is measured, for the
    // notch to count from there.
    if reverses && bounds.clamp(old) != old {
        track
            .glide
            .retarget(now, point(track.glide.target().x, bounds.clamp(old)));
    }
    let kinds = track.glide.notch(&Notch {
        dispatched: now,
        delta,
        lo: point(f64::NEG_INFINITY, bounds.lo),
        hi: point(f64::INFINITY, bounds.hi),
    });
    let target = track.glide.target().y;
    if let Sink::List(list) = &mut track.sink {
        list.view = wheel.view;
        list.to_end = room.exact_down && bounds.reaches_end(target);
    }
    track.trace_notch(point(0., lines), delta, kinds, multiplier);
    drop(state);
    schedule(window);
    true
}

/// Ends the glides of lists that code moved, or that are gone.
fn drop_jumped(window: &mut Window, now: Instant) {
    let tracks = std::mem::take(&mut window.bisim_wheel.tracks);
    for track in tracks {
        let why = match &track.sink {
            Sink::List(list) if list.jumped.get() => End::Jumped,
            Sink::List(list) if list.state.strong_count() == 0 => End::Gone,
            _ => {
                window.bisim_wheel.tracks.push(track);
                continue;
            }
        };
        end(window, track, why, now);
    }
}

/// Moves a list by `step` (positive toward its start) from where it stands
/// (`room`, read in the same borrow), through its own `StateInner::scroll`
/// as its wheel listener does: the clamp, the anchor, the end of tail
/// following, its scroll handler, the scroll noted for scroll layers and
/// `view` notified. Returns how far it moved.
fn apply_list(
    state: &mut StateInner,
    room: &ListRoom,
    step: f64,
    view: EntityId,
    window: &mut Window,
    cx: &mut App,
) -> f64 {
    let top = offset_at(&state.items, room.top);
    state.scroll(
        &top,
        room.height,
        point(px(0.), px(step as f32)),
        view,
        window,
        cx,
    );
    let after = list_top(state, list_max(state, room.height));
    (room.top - after).to_f64()
}

/// The scroll layer of the list whose state's version is `version`, if it
/// has one: `fast::layers` names it after the version's address.
fn list_layer(window: &Window, version: usize) -> Option<GlobalElementId> {
    window
        .fast_layers
        .layers
        .keys()
        .find(|id| names_list(id, version))
        .cloned()
}

/// Whether `id` is the scroll layer of the list whose state's version is
/// `version`.
fn names_list(id: &GlobalElementId, version: usize) -> bool {
    matches!(id.last(), Some(ElementId::NamedInteger(_, address)) if *address == version as u64)
}

/// Whether `fast::layers::policy` draws the scroll layer `id` without its
/// record, as after a jump: from the frame in which `fast::layers::input`
/// painted it again before input (a pointer moving over its rows) while a
/// glide moves its list, to the end of the glide. Each step of a glide shows
/// the layer scrolled since it was painted, so it would be painted again
/// before every move, on every frame of the glide; drawn without its record,
/// the rows are drawn where they are shown, and nothing is painted again
/// for input. The next glide starts on the layer.
pub(crate) fn glide_bypasses(window: &Window, id: &GlobalElementId) -> bool {
    let Some(list) = window
        .bisim_wheel
        .tracks
        .iter()
        .find_map(|track| match &track.sink {
            Sink::List(list) if names_list(id, list.version) => Some(list),
            _ => None,
        })
    else {
        return false;
    };
    if window
        .fast_layers
        .layers
        .get(id)
        .is_some_and(|layer| layer.input.rebuild)
    {
        list.bypass.set(true);
    }
    list.bypass.get()
}

impl Track {
    /// [`Track::step`] for a list. A step waits until it changes the device
    /// pixel the list is drawn at, and so does one that would leave the list
    /// within [`LEAVE_EDGE_HOLD`] of the edge it leaves; the last goes
    /// whatever its size. Where every row ahead is measured, a step an edge
    /// cuts short ends the glide; otherwise the rest waits for the next
    /// frame's layout to measure more rows, until there is no room ahead.
    fn step_list(
        &mut self,
        now: Instant,
        pace: Pace,
        land: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<End> {
        let Sink::List(list) = &self.sink else {
            return Some(End::Gone);
        };
        let (jumped, state, view, to_end) = (
            list.jumped.get(),
            list.state.upgrade(),
            list.view,
            list.to_end,
        );
        if jumped {
            return Some(End::Jumped);
        }
        let Some(state) = state else {
            return Some(End::Gone);
        };
        let Ok(mut inner) = state.try_borrow_mut() else {
            return None;
        };
        let Some(room) = ListRoom::of(&inner) else {
            return Some(End::Unlaid);
        };

        // Bound for the end, the glide follows it when content is appended.
        if to_end && !land && room.exact_down {
            let end = self.sent.y - room.down();
            let target = self.glide.target();
            if end < target.y - END_MOVED {
                self.glide.retarget(now, point(target.x, end));
            }
        }
        let (value, done) = self.sample(pace, land);
        let ahead = value.y - self.sent.y;
        let (behind, room_ahead, exact) = if ahead > 0. {
            (room.down(), room.up(), room.exact_up)
        } else {
            (room.up(), room.down(), room.exact_down)
        };
        let target = self.glide.target().y;
        // An edge ends the glide when its target lies past it. A glide
        // turned around can first go on the old way, past an edge, and
        // come back: it waits there.
        let past = |sent: f64| (target - sent) * ahead > 0.;
        let (mut step, mut moved) = (0., 0.);
        if !self.ended.y && ahead != 0. {
            let to = (room.top.to_f64() - ahead).clamp(0., room.max.to_f64());
            let moves = device_pixel(to as f32, scale) != device_pixel(room.top.as_f32(), scale);
            if room_ahead < slack(room.top) {
                self.ended.y = past(self.sent.y);
            } else if done || (moves && behind + ahead.abs() > LEAVE_EDGE_HOLD) {
                step = ahead;
                moved = apply_list(&mut inner, &room, step, view, window, cx);
                self.sent.y += moved;
                // Rounded at the farther of where it stood and where it went.
                let rounding = slack(room.top + px(step.abs() as f32));
                if exact && (step - moved).abs() > rounding {
                    self.ended.y = past(self.sent.y);
                }
            }
        }
        let top = list_top(&inner, list_max(&inner, room.height));
        let version = inner.version.id();
        drop(inner);

        if self.trace.is_some() {
            let layer = match &mut self.sink {
                Sink::List(list) => {
                    if list.layer.is_none() {
                        list.layer = list_layer(window, version);
                    }
                    list.layer.clone()
                }
                Sink::Div(_) => None,
            };
            let decision =
                layer.and_then(|id| crate::fast::layers::policy::last_decision(window, &id));
            if let Some(trace) = &mut self.trace {
                trace.tick(
                    self.key,
                    (now, pace),
                    value,
                    point(0., step),
                    point(0., moved),
                    point(px(0.), -top),
                    decision,
                );
            }
        }

        let left = target - self.sent.y;
        if self.ended.y {
            Some(End::Stopped)
        } else if done && left.abs() <= slack(top) {
            Some(if land { End::Landed } else { End::Settled })
        } else {
            None
        }
    }
}

/// Whether to trace the glides: `BISIM_SCROLL_TRACE=1`, read once.
fn tracing() -> bool {
    static TRACING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    #[cfg(test)]
    if FORCE_TRACE.get() {
        return true;
    }
    *TRACING.get_or_init(|| std::env::var("BISIM_SCROLL_TRACE").is_ok_and(|value| value == "1"))
}

#[cfg(test)]
thread_local! {
    static FORCE_TRACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Traces the glides started on this thread from now on, whatever
/// `BISIM_SCROLL_TRACE` says.
#[cfg(test)]
pub(crate) fn force_trace(on: bool) {
    FORCE_TRACE.set(on);
}

/// What the trace keeps of a glide, to sum it up when it ends.
struct Trace {
    /// When the glide's first notch came.
    start: Instant,
    last_tick: Instant,
    /// The time from each tick to the next (the first from the notch), in
    /// milliseconds.
    intervals: Vec<f64>,
    /// What the container's layer did in the frame before each tick:
    /// composited, painted again, drawn without it, or not looked at.
    decisions: [u32; 4],
    moved: Point<f64>,
}

impl Trace {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            last_tick: now,
            intervals: Vec::new(),
            decisions: [0; 4],
            moved: Point::default(),
        }
    }

    /// Milliseconds from the glide's first notch to `at`, negative before.
    fn since_start(&self, at: Instant) -> f64 {
        if at >= self.start {
            at.duration_since(self.start).as_secs_f64() * 1000.
        } else {
            -self.start.duration_since(at).as_secs_f64() * 1000.
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick(
        &mut self,
        key: usize,
        (now, pace): (Instant, Pace),
        value: Point<f64>,
        step: Point<f64>,
        moved: Point<f64>,
        offset: Point<Pixels>,
        decision: Option<crate::fast::layers::policy::Decision>,
    ) {
        use crate::fast::layers::policy::Decision;
        let interval = now.saturating_duration_since(self.last_tick).as_secs_f64() * 1000.;
        self.last_tick = now;
        self.intervals.push(interval);
        self.moved = self.moved + moved;
        self.decisions[match decision {
            Some(Decision::Composite) => 0,
            Some(Decision::Repaint) => 1,
            Some(Decision::Bypass) => 2,
            None => 3,
        }] += 1;
        log::info!(
            target: "bisim::wheel",
            "tick {key:x} at {:.1} ms dt {interval:.1} ms present {:.2} ms period {:.2} ms \
             value ({:.2}, {:.2}) step ({:.2}, {:.2}) moved ({:.2}, {:.2}) offset ({:.2}, \
             {:.2}) layer {decision:?}",
            self.since_start(now),
            self.since_start(pace.present),
            pace.period.as_secs_f64() * 1000.,
            value.x,
            value.y,
            step.x,
            step.y,
            moved.x,
            moved.y,
            offset.x.to_f64(),
            offset.y.to_f64(),
        );
    }

    fn finish(&self, key: usize, why: End, target: Point<f64>, now: Instant) {
        let frames = self.intervals.len();
        let mean = self.intervals.iter().sum::<f64>() / frames.max(1) as f64;
        let longest = self.intervals.iter().copied().fold(0., f64::max);
        let mut sorted = self.intervals.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted.get(frames / 2).copied().unwrap_or(0.);
        let slow = self
            .intervals
            .iter()
            .filter(|interval| **interval > 1.5 * median)
            .count();
        let [composite, repaint, bypass, unseen] = self.decisions;
        log::info!(
            target: "bisim::wheel",
            "{} {key:x} after {:.1} ms, {frames} frames, dt mean {mean:.1} max {longest:.1} \
             ms, {slow} over 1.5x the median, moved ({:.2}, {:.2}) of ({:.2}, {:.2}), layer \
             composite {composite} repaint {repaint} bypass {bypass} unseen {unseen}",
            why.name(),
            self.since_start(now),
            self.moved.x,
            self.moved.y,
            target.x,
            target.y,
        );
    }
}

#[cfg(test)]
impl WindowWheel {
    /// How many glides run.
    pub(crate) fn glides(&self) -> usize {
        self.tracks.len()
    }

    /// Where each glide ends, from where it began, in its container's delta.
    pub(crate) fn targets(&self) -> Vec<Point<f64>> {
        self.tracks
            .iter()
            .map(|track| track.glide.target())
            .collect()
    }

    /// The kind of each glide's running plan on each axis, and how long it
    /// lasts, in seconds.
    pub(crate) fn plans(&self) -> Vec<(Point<Kind>, Point<f64>)> {
        self.tracks
            .iter()
            .map(|track| (track.glide.kinds(), track.glide.durations()))
            .collect()
    }

    /// How many settled glides left something for the next.
    pub(crate) fn kept(&self) -> usize {
        self.kept.len()
    }

    /// Whether a tick waits for the next frame.
    pub(crate) fn tick_scheduled(&self) -> bool {
        self.tick_scheduled
    }
}

/// How many list glides [`list_jumped`] knows of on this thread.
#[cfg(test)]
pub(crate) fn live_lists() -> usize {
    LIVE_LISTS.with_borrow(|lists| lists.len())
}
