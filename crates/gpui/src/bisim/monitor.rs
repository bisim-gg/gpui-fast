//! The performance monitor's core: what each window's frames cost, and what
//! each part of an app costs in them, for an app's own monitor window to show.
//!
//! Off, nothing is kept, nothing is timed and nothing allocates: each hook
//! costs one or two relaxed loads of [`ON`] and [`PENDING_OFF`], and [`part`]
//! one load as it builds and one as it is erased, where it is its element
//! erased and nothing more (one per phase instead when a delegate draws it
//! as an `Element`). [`set_enabled`] creates a recorder on the thread that
//! calls it (the main thread, where every window draws) and drops it again;
//! everything the monitor keeps lives in it:
//! - for each window, its last [`FRAMES`] frames ([`frames`]), diffed from the
//!   counters the window keeps anyway ([`counters`]) as each frame ends
//!   (`frame_drawn`, a hook at the end of `Window::draw`), and the time each
//!   present took (`present_timer`, a guard around the window's present),
//!   with the swap chain's present call inside it, its time on the clock and
//!   the main thread's cycles in it, which the window's renderer reports
//!   inside it ([`Presents::call`], [`PresentCall`]), and how many of the
//!   presents its display can show, at most one a refresh
//!   ([`Presents::shown`]);
//! - for each window, the time each part of the app took ([`parts`]): its own
//!   time, the time of the parts inside it and of the layout solve taken
//!   out (see [`part`]), from the window's first frame that times its
//!   layout solve;
//! - for each window, what its renderer reported about the GPU at each present
//!   ([`publish_gpu`]): totals since the monitor turned on with the memory it
//!   holds ([`gpu`]), and its last [`FRAMES`] frames timed on the GPU
//!   ([`gpu_frames`]), which with their counts start again when it moves to
//!   another adapter.
//!
//! What a window's frames hold in memory ([`frame_memory`]: the element
//! arena and the window's two scenes) is read from the window itself when
//! asked, the monitor on or off, and kept nowhere.
//!
//! The layout solve and text shaping are timed only in a window whose
//! timing switches are on (`LayoutRetention::timed`, `LineShaping::shape_timed`).
//! A window being updated cannot be reached from another window's update,
//! and windows opened later must follow, so the switches are set lazily: on,
//! each window turns its own on as its frame ends, and notes that the monitor
//! did. Off, [`PENDING_OFF`] has each window it turned on turn them off at
//! its next frame, and nothing else: a window whose switches were on already
//! (a test's `Window::reset_layout_stats` turns them on for good) keeps them.
//! [`PENDING_OFF`] clears once every window noted has turned them off or has
//! closed. Nothing tells the monitor a window closed, so a window's entries go
//! at the next frame any window draws once it is gone.

use crate::element::ElementObject;
use crate::{
    A11ySubtreeBuilder, AnyElement, App, ArenaBox, AvailableSpace, Bounds, Element, ElementId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Size, Window, WindowId,
};
use scheduler::Instant;
use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whether the monitor is on.
static ON: AtomicBool = AtomicBool::new(false);

/// Whether a window the monitor turned the timing switches on in has yet to
/// turn them off.
static PENDING_OFF: AtomicBool = AtomicBool::new(false);

/// How many frames the monitor keeps for each window.
pub const FRAMES: usize = 240;

thread_local! {
    /// What the monitor keeps while it is on.
    static RECORDER: RefCell<Option<Box<Recorder>>> = const { RefCell::new(None) };
    /// The windows the monitor turned the timing switches on in, and which.
    /// Kept apart from the recorder, which goes as soon as the monitor is
    /// off, while the switches go back at each window's next frame.
    static SWITCHED: RefCell<Vec<Switched>> = const { RefCell::new(Vec::new()) };
}

/// Turns the monitor on or off. Call it on the main thread: what the monitor
/// keeps lives on the thread that turned it on, and windows draw on the main
/// thread.
///
/// On, each window starts keeping its frames at its next frame, and times
/// its layout, its text shaping and its parts from the frame after (from its
/// next frame if it timed them already). Off, everything kept is dropped at
/// once, and each window the monitor turned timing on in turns it off at its
/// next frame.
pub fn set_enabled(on: bool) {
    if on {
        RECORDER.with_borrow_mut(|recorder| {
            if recorder.is_none() {
                *recorder = Some(Box::default());
            }
        });
        PENDING_OFF.store(false, Ordering::Relaxed);
        ON.store(true, Ordering::Relaxed);
    } else {
        ON.store(false, Ordering::Relaxed);
        let recorder = RECORDER.with_borrow_mut(Option::take);
        drop(recorder);
        if SWITCHED.with_borrow(|switched| !switched.is_empty()) {
            PENDING_OFF.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether the monitor is on.
#[inline]
pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The counters a window keeps whether the monitor is on or not, each
/// counting since the window opened (or since a test reset them). The times
/// of the layout solve, of measurements and of shaping count only while the
/// window times them (`timed`), which the monitor turns on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Frames drawn.
    pub frames: u64,
    /// Time spent building the element tree: rendering views and requesting
    /// their layout.
    pub build: Duration,
    /// Time spent in prepaint, the layout solve included.
    pub prepaint: Duration,
    /// Time spent in paint.
    pub paint: Duration,
    /// Time spent in the layout solve, measurements included.
    pub layout: Duration,
    /// Time spent in measurements (text, mostly), which `layout` includes.
    pub measure: Duration,
    /// Time spent shaping lines of text the caches did not have, wherever
    /// that happened (in a measurement, or while painting).
    pub shaping: Duration,
    /// Views built, rather than drawn from last frame.
    pub views_built: u64,
    /// Views drawn again from what they drew last frame.
    pub views_reused: u64,
    /// Layout nodes created.
    pub nodes_created: u64,
    /// Layout nodes carried over from an earlier frame.
    pub nodes_reused: u64,
    /// Measurements taken.
    pub measure_calls: u64,
    /// Lines of text shaped.
    pub lines_shaped: u64,
    /// Layout nodes the window holds now.
    pub layout_nodes: usize,
    /// Whether the layout solve, measurements and shaping are timed.
    pub timed: bool,
}

/// A window's counters. See [`Counters`].
pub fn counters(window: &Window) -> Counters {
    let phases = &window.fast_layout.phase_times;
    let shaping = &window.text_system.line_layout_cache.shaping;
    let mut counters = Counters {
        build: phases.build,
        prepaint: phases.prepaint,
        paint: phases.paint,
        shaping: Duration::from_nanos(shaping.shape_nanos.load(Ordering::Relaxed)),
        lines_shaped: shaping.lines_shaped.load(Ordering::Relaxed),
        timed: shaping.shape_timed.load(Ordering::Relaxed),
        ..Counters::default()
    };
    if let Some(engine) = window.layout_engine.as_ref() {
        let stats = &engine.retention.stats;
        counters.frames = stats.frames;
        counters.layout = stats.compute_layout_time;
        counters.measure = stats.measure_time;
        counters.views_built = stats.views_built;
        counters.views_reused = stats.views_reused;
        counters.nodes_created = stats.nodes_created;
        counters.nodes_reused = stats.nodes_reused;
        counters.measure_calls = stats.measure_calls;
        counters.layout_nodes = engine.taffy.total_node_count();
        counters.timed &= engine.retention.timed;
    } else {
        counters.timed = false;
    }
    counters
}

/// The time a window has spent in the layout solve, measurements included,
/// while it timed it. See [`Counters::layout`].
pub fn layout_clock(window: &Window) -> Duration {
    window
        .layout_engine
        .as_ref()
        .map_or(Duration::ZERO, |engine| {
            engine.retention.stats.compute_layout_time
        })
}

/// Whether a window times its layout solve, so that [`layout_clock`] runs.
/// The engine is away only during a solve, inside which no element is drawn,
/// and reads then as not timed.
fn layout_timed(window: &Window) -> bool {
    window
        .layout_engine
        .as_ref()
        .is_some_and(|engine| engine.retention.timed)
}

/// One frame of a window, as the monitor kept it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// When the frame ended.
    pub drawn_at: Instant,
    /// Building the element tree. See [`Counters::build`].
    pub build: Duration,
    /// Prepaint, the layout solve included.
    pub prepaint: Duration,
    /// Paint.
    pub paint: Duration,
    /// The layout solve, measurements included, inside `prepaint`.
    pub layout: Duration,
    /// Shaping text, inside the phase that shaped it.
    pub shaping: Duration,
    /// The present that followed the frame, if one did yet: encoding the
    /// scene and handing it to the GPU, the swap chain's present call
    /// included (`present_call`), on the clock.
    pub present: Option<Duration>,
    /// The swap chain's present call inside `present`, as the window's
    /// renderer reported it ([`publish_gpu`]): its time on the clock and the
    /// main thread's cycles in it. `None` with no present yet, or no report
    /// from the renderer in it, or one that could not read the cycles.
    pub present_call: Option<PresentCall>,
    /// Views built.
    pub views_built: u64,
    /// Views drawn again from last frame.
    pub views_reused: u64,
    /// Layout nodes created.
    pub nodes_created: u64,
    /// Layout nodes carried over.
    pub nodes_reused: u64,
    /// Measurements taken.
    pub measure_calls: u64,
    /// Lines of text shaped.
    pub lines_shaped: u64,
}

impl Frame {
    /// The frame's work on the main thread: build, prepaint and paint.
    pub fn work(&self) -> Duration {
        self.build + self.prepaint + self.paint
    }

    fn between(before: &Counters, after: &Counters, drawn_at: Instant) -> Self {
        Frame {
            drawn_at,
            build: since(after.build, before.build),
            prepaint: since(after.prepaint, before.prepaint),
            paint: since(after.paint, before.paint),
            layout: since(after.layout, before.layout),
            shaping: since(after.shaping, before.shaping),
            present: None,
            present_call: None,
            views_built: since(after.views_built, before.views_built),
            views_reused: since(after.views_reused, before.views_reused),
            nodes_created: since(after.nodes_created, before.nodes_created),
            nodes_reused: since(after.nodes_reused, before.nodes_reused),
            measure_calls: since(after.measure_calls, before.measure_calls),
            lines_shaped: since(after.lines_shaped, before.lines_shaped),
        }
    }
}

/// How much a counter grew; a counter smaller than before was reset (a
/// test's `Window::reset_layout_stats`) and grew from zero.
fn since<T: PartialOrd + std::ops::Sub<Output = T> + Copy>(after: T, before: T) -> T {
    if after >= before {
        after - before
    } else {
        after
    }
}

/// The last frames of a window, oldest first, at most [`FRAMES`]. Empty
/// while the monitor is off; a window's first frame after the monitor turned
/// on only starts the count.
pub fn frames(window: WindowId) -> Vec<Frame> {
    RECORDER.with_borrow(|recorder| {
        recorder
            .as_ref()
            .and_then(|recorder| recorder.find(window))
            .map_or_else(Vec::new, |record| record.frames.iter().copied().collect())
    })
}

/// The swap chain's present call of a present, or of several summed, as the
/// window's renderer reported it ([`publish_gpu`]), raw: its time on the
/// clock and the main thread's cycles in it.
///
/// The call is the runtime's and the driver's work on the main thread
/// (flushing and submitting the frame, the kernel's part included) and,
/// only while frames are queued, the main thread waiting for the GPU. The
/// cycles count that work and none of the wait, at the time stamp counter's
/// rate, which the monitor does not know: an app that measures the rate
/// turns them into time, and the call's time less that is the wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentCall {
    /// On the clock.
    pub time: Duration,
    /// The main thread's cycles inside it (`QueryThreadCycleTime` on
    /// Windows), time stamp counter ticks.
    pub cycles: u64,
}

impl PresentCall {
    /// Both summed.
    pub fn add(&mut self, other: PresentCall) {
        self.time += other.time;
        self.cycles = self.cycles.saturating_add(other.cycles);
    }
}

/// A window's presents since the monitor turned on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presents {
    /// Presents, with a frame drawn before them or not (an animation).
    pub count: u64,
    /// Of `count`, the frames the window's display can show: a display
    /// shows at most one new frame a refresh, and a swap chain that presents
    /// faster (Windows' presents do not wait for one) has the frames between
    /// replaced unseen. Each present counts for the share of a refresh that
    /// passed since the one before, whole once a refresh did, at the refresh
    /// interval of the window's display as its last frame read it
    /// ([`ShownFrames`]); with none read, each counts whole. Whole frames, the
    /// part of one carried to the next present. What a display could show:
    /// a window covered, or on no display, counts as one shown.
    pub shown: u64,
    /// Their time on the clock, summed: the CPU's work, the swap chain's
    /// present calls included (`call`).
    pub time: Duration,
    /// The swap chain's present calls inside `time`, summed, as the window's
    /// renderer reported them ([`publish_gpu`]), each held within its
    /// present's time: over the presents whose renderer read the main
    /// thread's cycles in the call. A present with no such report is in
    /// `time` alone.
    pub call: PresentCall,
}

/// A window's presents since the monitor turned on.
pub fn presents(window: WindowId) -> Presents {
    RECORDER.with_borrow(|recorder| {
        recorder
            .as_ref()
            .and_then(|recorder| recorder.find(window))
            .map_or_else(Presents::default, |record| record.presents)
    })
}

/// How far a present may come early after a late one and still count whole,
/// in refreshes: one. A window presenting once a refresh, early and late in
/// turn, shows every frame: none is taken for one replaced unseen. Half a
/// refresh lost frames of a 144 Hz window jittering 2 ms either way.
const SHOWN_SLACK: f64 = 1.0;

/// Counts the frames a display can show of a window's presents
/// ([`Presents::shown`]): at most one a refresh. A display shows a new frame
/// at each refresh, and of the presents between two refreshes only the last;
/// where its refreshes fall is not known (the compositor's clock can be
/// another display's), so the count does not depend on it. Presents spend
/// refreshes: each refresh that passes gives one, up to 1 + [`SHOWN_SLACK`]
/// kept, and a present counts for what it finds, a whole frame at most. So
/// presents once a refresh, early or late by up to half of one, count one
/// each; presents faster count the refreshes that passed (109 a second on a
/// 60 Hz display count 60); presents further apart count one each; and over
/// any stretch the count is never more than its refreshes and 2 (two
/// presents at once after a pause count two).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ShownFrames {
    /// The refreshes the next present can spend.
    room: f64,
    /// When the last present was.
    last: Option<Instant>,
    /// The frames counted, a part of one included.
    total: f64,
}

impl ShownFrames {
    /// A present at `at`, on a display that refreshes every `interval`
    /// (`None`, or zero, where it is not known: the present counts whole).
    /// Returns its share of a frame, 0 to 1. A present that comes before the
    /// last (a clock read late) finds no refresh passed.
    pub(crate) fn present(&mut self, at: Instant, interval: Option<Duration>) -> f64 {
        let full = 1.0 + SHOWN_SLACK;
        let share = match interval.filter(|interval| !interval.is_zero()) {
            None => {
                self.room = full;
                1.0
            }
            Some(interval) => {
                let passed = self.last.map_or(full, |last| {
                    at.saturating_duration_since(last).as_secs_f64() / interval.as_secs_f64()
                });
                let room = (self.room + passed).min(full);
                let share = room.min(1.0);
                self.room = room - share;
                share
            }
        };
        self.last = Some(self.last.map_or(at, |last| last.max(at)));
        self.total += share;
        share
    }

    /// The whole frames counted so far.
    pub(crate) fn whole(&self) -> u64 {
        self.total as u64
    }
}

/// The time a part of the app has taken in a window since the monitor turned
/// on. See [`part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartTime {
    /// The part's name, as given to [`part`].
    pub key: &'static str,
    /// Its own time, summed.
    pub time: Duration,
}

/// The time each part has taken in a window since the monitor turned on, in
/// the order the parts were first timed. See [`part`].
pub fn parts(window: WindowId) -> Vec<PartTime> {
    RECORDER.with_borrow(|recorder| {
        recorder
            .as_ref()
            .and_then(|recorder| recorder.find(window))
            .map_or_else(Vec::new, |record| record.parts.clone())
    })
}

/// The GPU time of a window's frames, by kind of work: one frame's
/// ([`gpu_frames`]) or the frames' summed ([`GpuSample::passes`]).
///
/// The renderer notes the kind of each batch as it draws it and reads the
/// GPU's clock only where the kind changes, so the time between two readings
/// is the kind's: an estimate, as the GPU overlaps one draw with the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuPasses {
    /// Quads, shadows, paths and the opaque pre-pass.
    pub shapes: Duration,
    /// Monochrome and subpixel glyphs, underlines, and the monochrome icons
    /// (SVGs) that share the glyphs' atlas.
    pub text: Duration,
    /// Other polychrome sprites: pictures, colour emoji.
    pub pictures: Duration,
    /// Rasterizing scroll layers' tiles and compositing them.
    pub scroll_layers: Duration,
    /// Glass copying the backdrop it reads out of the target.
    pub glass_capture: Duration,
    /// Glass shrinking and blurring the backdrop it read.
    pub glass_blur: Duration,
    /// Glass drawing its material over the backdrop.
    pub glass_composite: Duration,
    /// What the renderer could not split by kind: a frame whose kind changed
    /// more often than it has clock readings for counts the rest of its work
    /// here.
    pub other: Duration,
}

impl GpuPasses {
    /// The glass passes together.
    pub fn glass(&self) -> Duration {
        self.glass_capture + self.glass_blur + self.glass_composite
    }

    /// Every pass: the frame's time on the GPU, from its first batch to its
    /// present.
    pub fn total(&self) -> Duration {
        self.shapes + self.text + self.pictures + self.scroll_layers + self.glass() + self.other
    }

    fn add(&mut self, other: &GpuPasses) {
        self.shapes += other.shapes;
        self.text += other.text;
        self.pictures += other.pictures;
        self.scroll_layers += other.scroll_layers;
        self.glass_capture += other.glass_capture;
        self.glass_blur += other.glass_blur;
        self.glass_composite += other.glass_composite;
        self.other += other.other;
    }
}

/// The GPU memory a window's renderer holds, in bytes, by owner: the size of
/// each texture as created, without the driver's padding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemory {
    /// The monochrome and subpixel atlas textures (glyphs and icons).
    pub text: u64,
    /// The polychrome atlas textures.
    pub pictures: u64,
    /// Scroll layers' tiles and their pool.
    pub scroll_layers: u64,
    /// Glass textures.
    pub glass: u64,
    /// The swap chain's buffers and the depth buffer.
    pub surfaces: u64,
}

impl GpuMemory {
    /// Every owner.
    pub fn total(&self) -> u64 {
        self.text + self.pictures + self.scroll_layers + self.glass + self.surfaces
    }
}

/// What a window's renderer has reported about the GPU since the monitor
/// turned on: totals, for the app to diff, and the latest memory and
/// adapter. Its presents' calls to the swap chain are the window's
/// [`Presents::call`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuSample {
    /// Frames timed on the GPU, on this adapter: since the monitor turned
    /// on, or since the renderer last moved to another adapter (a lost
    /// device replaced on another), which starts the frames and the counts
    /// again.
    pub frames: u64,
    /// Frames whose times could not be read, and were dropped rather than
    /// read as nothing, counted as `frames` is: the GPU had not finished them
    /// by the frame after the present three frames later, their clock
    /// changed during them, or another window drew before they were
    /// presented.
    pub dropped: u64,
    /// The GPU time of the frames timed, by kind, summed since the monitor
    /// turned on, whatever the adapter.
    pub passes: GpuPasses,
    /// The memory the renderer holds as it last counted it, at most once a
    /// second; `None` until it has counted it since the monitor turned on.
    pub memory: Option<GpuMemory>,
    /// The adapter's locally unique id (its `LUID`: the high part in the
    /// upper 32 bits, the low part in the lower).
    pub adapter_luid: u64,
    /// Whether the adapter draws in software (WARP): its GPU times are the
    /// processor's, and its memory is RAM.
    pub software: bool,
}

/// What a renderer reports at a present. See [`publish_gpu`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuReport {
    /// A frame timed on the GPU, read now, three frames after it was drawn.
    pub frame: Option<GpuPasses>,
    /// A frame the GPU had not finished when it was due (`frame`), read as
    /// the next frame began, once the present it was due at had returned:
    /// older than `frame`.
    pub late: Option<GpuPasses>,
    /// Frames dropped since the last report.
    pub dropped: u64,
    /// This present's call to the swap chain, its time on the clock and the
    /// main thread's cycles in it, which the window's present timer takes
    /// ([`Presents::call`]); `None` where the cycles could not be read.
    pub present_call: Option<PresentCall>,
    /// The memory the renderer holds, when it counted it.
    pub memory: Option<GpuMemory>,
    /// See [`GpuSample::adapter_luid`].
    pub adapter_luid: u64,
    /// See [`GpuSample::software`].
    pub software: bool,
}

/// What `atlas`, a window's sprite atlas, is known by to [`publish_gpu`]: its
/// address.
#[doc(hidden)]
pub fn atlas_key<T: ?Sized>(atlas: &Arc<T>) -> usize {
    Arc::as_ptr(atlas) as *const () as usize
}

/// Adds `report` to what is kept for the window whose sprite atlas is known
/// by `atlas_key` (see [`atlas_key`]). For renderers: call it on the main
/// thread at each present while the monitor is on, inside the window's
/// present, once the swap chain's present has returned; off, it does
/// nothing. The present's call to the swap chain goes to the window's
/// present timer, which takes it as the window's present ends.
#[doc(hidden)]
pub fn publish_gpu(atlas_key: usize, report: GpuReport) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    RECORDER.with_borrow_mut(|recorder| {
        let Some(recorder) = recorder.as_mut() else {
            return;
        };
        recorder.call = report.present_call;
        let ix = match recorder
            .gpu
            .iter()
            .position(|record| record.key == atlas_key)
        {
            Some(ix) => ix,
            None => {
                recorder.gpu.push(GpuRecord {
                    key: atlas_key,
                    sample: GpuSample::default(),
                    frames: VecDeque::new(),
                    reported: false,
                });
                recorder.gpu.len() - 1
            }
        };
        recorder.gpu[ix].add(report);
    });
}

/// What a window's renderer has reported about the GPU, if it has since the
/// monitor turned on.
pub fn gpu(window: &Window) -> Option<GpuSample> {
    let key = atlas_key(&window.sprite_atlas);
    RECORDER.with_borrow(|recorder| {
        let recorder = recorder.as_ref()?;
        recorder
            .gpu
            .iter()
            .find(|record| record.key == key)
            .map(|record| record.sample)
    })
}

/// The last frames of a window timed on the GPU, oldest first, at most
/// [`FRAMES`], on the adapter it draws on now (see [`GpuSample::frames`]).
/// Each is read a few frames after it was drawn; a frame dropped
/// ([`GpuSample::dropped`]) is not among them.
pub fn gpu_frames(window: &Window) -> Vec<GpuPasses> {
    let key = atlas_key(&window.sprite_atlas);
    RECORDER.with_borrow(|recorder| {
        recorder
            .as_ref()
            .and_then(|recorder| recorder.gpu.iter().find(|record| record.key == key))
            .map_or_else(Vec::new, |record| record.frames.iter().copied().collect())
    })
}

/// What a window's frames hold in memory, in bytes: an estimate, from the
/// room their lists have, not counted byte by byte. See [`frame_memory`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameMemory {
    /// The element arena every window of the app builds its frames in, its
    /// chunks whole: the same figure from each window, so count it once.
    pub arena: usize,
    /// The window's two scenes, the one on screen and the one built next:
    /// the room of their lists of paint operations and primitives. What a
    /// primitive holds elsewhere (a path's points) and the scene's own
    /// bookkeeping are left out.
    pub scenes: usize,
}

impl FrameMemory {
    /// The arena and the scenes.
    pub fn total(&self) -> usize {
        self.arena + self.scenes
    }
}

/// What `window`'s frames hold in memory now (see [`FrameMemory`]), the
/// monitor on or off: read outside the window's draw, where the arena is
/// not in use (a draw holding it reads as no arena).
pub fn frame_memory(window: &Window, cx: &App) -> FrameMemory {
    let arena = cx
        .element_arena
        .try_borrow()
        .map_or(0, |arena| arena.capacity());
    FrameMemory {
        arena,
        scenes: scene_bytes(&window.rendered_frame.scene) + scene_bytes(&window.next_frame.scene),
    }
}

/// The room of a scene's lists, in bytes.
fn scene_bytes(scene: &crate::Scene) -> usize {
    fn room<T>(list: &Vec<T>) -> usize {
        list.capacity() * std::mem::size_of::<T>()
    }
    room(&scene.paint_operations)
        + room(&scene.shadows)
        + room(&scene.quads)
        + room(&scene.paths)
        + room(&scene.underlines)
        + room(&scene.monochrome_sprites)
        + room(&scene.subpixel_sprites)
        + room(&scene.polychrome_sprites)
        + room(&scene.surfaces)
        + room(&scene.native_views)
}

/// What a window's renderer has reported, by the key of its atlas.
struct GpuRecord {
    key: usize,
    sample: GpuSample,
    frames: VecDeque<GpuPasses>,
    /// Whether a report came yet, and with it the adapter.
    reported: bool,
}

impl GpuRecord {
    fn add(&mut self, report: GpuReport) {
        let sample = &mut self.sample;
        // Another adapter (a lost device replaced on another): the frames
        // read on the one before, and its counts, are not this one's. The
        // report's drops are the old device's frames in flight.
        let moved = self.reported && report.adapter_luid != sample.adapter_luid;
        self.reported = true;
        if moved {
            self.frames.clear();
            sample.frames = 0;
            sample.dropped = 0;
        } else {
            sample.dropped += report.dropped;
        }
        if let Some(memory) = report.memory {
            sample.memory = Some(memory);
        }
        sample.adapter_luid = report.adapter_luid;
        sample.software = report.software;
        for frame in [report.late, report.frame].into_iter().flatten() {
            sample.frames += 1;
            sample.passes.add(&frame);
            if self.frames.capacity() == 0 {
                self.frames.reserve_exact(FRAMES);
            }
            if self.frames.len() == FRAMES {
                self.frames.pop_front();
            }
            self.frames.push_back(frame);
        }
    }
}

/// Everything the monitor keeps while it is on.
#[derive(Default)]
struct Recorder {
    windows: Vec<WindowRecord>,
    /// What each window's renderer reported, by the key of its atlas.
    gpu: Vec<GpuRecord>,
    /// The parts being timed, innermost last. See [`part`].
    open: Vec<Open>,
    /// The swap chain's present call of the present being timed, as its
    /// renderer reported it, for the window's present timer to take.
    call: Option<PresentCall>,
}

impl Recorder {
    fn find(&self, window: WindowId) -> Option<&WindowRecord> {
        self.windows.iter().find(|record| record.window == window)
    }

    fn window(&mut self, window: WindowId) -> &mut WindowRecord {
        let ix = match self
            .windows
            .iter()
            .position(|record| record.window == window)
        {
            Some(ix) => ix,
            None => {
                self.windows.push(WindowRecord::new(window));
                self.windows.len() - 1
            }
        };
        &mut self.windows[ix]
    }

    /// Drops what it keeps of windows that are gone.
    fn forget_closed(&mut self, window: &Window, cx: &App) {
        self.windows
            .retain(|record| cx.windows.contains_key(record.window));
        if self.gpu.len() > cx.windows.len() {
            let current = atlas_key(&window.sprite_atlas);
            self.gpu.retain(|record| {
                record.key == current
                    || cx
                        .windows
                        .values()
                        .flatten()
                        .any(|other| atlas_key(&other.sprite_atlas) == record.key)
            });
        }
    }
}

struct WindowRecord {
    window: WindowId,
    /// The window's counters as its last frame ended.
    last: Option<Counters>,
    frames: VecDeque<Frame>,
    /// Whether the last frame kept has had its present.
    awaiting_present: bool,
    presents: Presents,
    /// The refresh interval of the window's display as its last frame read
    /// it, which its presents are counted against ([`Presents::shown`]).
    refresh: Option<Duration>,
    shown: ShownFrames,
    parts: Vec<PartTime>,
}

impl WindowRecord {
    fn new(window: WindowId) -> Self {
        WindowRecord {
            window,
            last: None,
            frames: VecDeque::new(),
            awaiting_present: false,
            presents: Presents::default(),
            refresh: None,
            shown: ShownFrames::default(),
            parts: Vec::new(),
        }
    }

    fn add_part(&mut self, key: &'static str, time: Duration) {
        match self.parts.iter_mut().find(|part| part.key == key) {
            Some(part) => part.time += time,
            None => self.parts.push(PartTime { key, time }),
        }
    }
}

/// A window the monitor turned the timing switches on in.
struct Switched {
    window: WindowId,
    layout: bool,
    shaping: bool,
}

/// The end of a window's frame: the hook at the end of `Window::draw`. Off,
/// two relaxed loads.
#[inline]
pub(crate) fn frame_drawn(window: &mut Window, cx: &mut App) {
    if ON.load(Ordering::Relaxed) {
        keep_frame(window, cx);
    } else if PENDING_OFF.load(Ordering::Relaxed) {
        switch_off(window, cx);
    }
}

fn keep_frame(window: &mut Window, cx: &App) {
    let id = window.handle.window_id();
    let now = counters(window);
    let refresh = window.refresh_interval(cx);
    let kept = RECORDER.with_borrow_mut(|recorder| {
        let Some(recorder) = recorder.as_mut() else {
            return false;
        };
        recorder.forget_closed(window, cx);
        let record = recorder.window(id);
        record.refresh = refresh;
        if let Some(last) = record.last.replace(now) {
            if record.frames.capacity() == 0 {
                record.frames.reserve_exact(FRAMES);
            }
            if record.frames.len() == FRAMES {
                record.frames.pop_front();
            }
            record
                .frames
                .push_back(Frame::between(&last, &now, Instant::now()));
            record.awaiting_present = true;
        }
        true
    });
    if kept {
        switch_on(window, cx);
    }
}

/// Turns on the timing switches the window has off, noting that the monitor
/// did.
fn switch_on(window: &mut Window, cx: &App) {
    let layout = match window.layout_engine.as_mut() {
        Some(engine) if !engine.retention.timed => {
            engine.retention.timed = true;
            true
        }
        _ => false,
    };
    let shape_timed = &window.text_system.line_layout_cache.shaping.shape_timed;
    let shaping = !shape_timed.swap(true, Ordering::Relaxed);
    if !layout && !shaping {
        return;
    }
    let id = window.handle.window_id();
    SWITCHED.with_borrow_mut(|switched| {
        switched.retain(|noted| cx.windows.contains_key(noted.window));
        match switched.iter_mut().find(|noted| noted.window == id) {
            Some(noted) => {
                noted.layout |= layout;
                noted.shaping |= shaping;
            }
            None => switched.push(Switched {
                window: id,
                layout,
                shaping,
            }),
        }
    });
}

/// Turns off the timing switches the monitor turned on in the window, once
/// it is off.
fn switch_off(window: &mut Window, cx: &App) {
    let id = window.handle.window_id();
    SWITCHED.with_borrow_mut(|switched| {
        // Another thread's monitor went off: nothing here is ours.
        if switched.is_empty() {
            return;
        }
        if let Some(ix) = switched.iter().position(|noted| noted.window == id) {
            let noted = switched.swap_remove(ix);
            if noted.layout
                && let Some(engine) = window.layout_engine.as_mut()
            {
                engine.retention.timed = false;
            }
            if noted.shaping {
                window
                    .text_system
                    .line_layout_cache
                    .shaping
                    .shape_timed
                    .store(false, Ordering::Relaxed);
            }
        }
        switched.retain(|noted| cx.windows.contains_key(noted.window));
        if switched.is_empty() {
            *switched = Vec::new();
            PENDING_OFF.store(false, Ordering::Relaxed);
        }
    });
}

/// Times a window's present while the monitor is on: the guard held around
/// it, which takes the swap chain's present call (its time and the main
/// thread's cycles in it) from the report the window's renderer publishes
/// inside it ([`publish_gpu`]). Off, one relaxed load.
#[inline]
pub(crate) fn present_timer(window: WindowId) -> PresentTimer {
    if !ON.load(Ordering::Relaxed) {
        return PresentTimer(None);
    }
    // A report published outside a window's present is no present's.
    RECORDER.with_borrow_mut(|recorder| {
        if let Some(recorder) = recorder.as_mut() {
            recorder.call = None;
        }
    });
    PresentTimer(Some((window, Instant::now())))
}

/// See [`present_timer`].
#[must_use]
pub(crate) struct PresentTimer(Option<(WindowId, Instant)>);

impl Drop for PresentTimer {
    fn drop(&mut self) {
        let Some((window, started_at)) = self.0.take() else {
            return;
        };
        let ended_at = Instant::now();
        let time = ended_at.saturating_duration_since(started_at);
        RECORDER.with_borrow_mut(|recorder| {
            let Some(recorder) = recorder.as_mut() else {
                return;
            };
            // Inside the present, so never longer than it; the cycles are
            // kept raw, for the app to turn into time.
            let call = recorder.call.take().map(|call| PresentCall {
                time: call.time.min(time),
                cycles: call.cycles,
            });
            let record = recorder.window(window);
            record.presents.count += 1;
            record.presents.time += time;
            record.shown.present(ended_at, record.refresh);
            record.presents.shown = record.shown.whole();
            if let Some(call) = call {
                record.presents.call.add(call);
            }
            if std::mem::take(&mut record.awaiting_present)
                && let Some(frame) = record.frames.back_mut()
            {
                frame.present = Some(time);
                frame.present_call = call;
            }
        });
    }
}

/// A part being timed. See [`part`].
struct Open {
    started_at: Instant,
    /// The time of the parts inside it, their layout solves left out.
    nested: Duration,
    /// The window's layout clock when it began, if it began in a window.
    layout_at: Option<Duration>,
}

/// Begins timing a part, if the monitor is on, returning where it stands
/// among the parts being timed.
fn open(layout_at: Option<Duration>) -> Option<usize> {
    RECORDER.with_borrow_mut(|recorder| {
        let recorder = recorder.as_mut()?;
        recorder.open.push(Open {
            started_at: Instant::now(),
            nested: Duration::ZERO,
            layout_at,
        });
        Some(recorder.open.len() - 1)
    })
}

/// Ends timing the part `open` began, returning its own time: its time less
/// the parts inside it and the layout solves it saw.
fn close(depth: usize, layout_now: Option<Duration>) -> Option<Duration> {
    let ended_at = Instant::now();
    RECORDER.with_borrow_mut(|recorder| {
        let recorder = recorder.as_mut()?;
        // A part inside it that never ended (a panic) is dropped with it;
        // a recorder made since does not know it.
        if recorder.open.len() <= depth {
            return None;
        }
        recorder.open.truncate(depth + 1);
        let open = recorder.open.pop()?;
        let time = ended_at.saturating_duration_since(open.started_at);
        let layout = match (open.layout_at, layout_now) {
            (Some(before), Some(after)) => after.saturating_sub(before),
            _ => Duration::ZERO,
        };
        // The part around it takes out this part's time and leaves in the
        // layout solves, which it takes out itself from its own clock.
        let without_layout = time.saturating_sub(layout);
        if let Some(around) = recorder.open.last_mut() {
            around.nested += without_layout;
        }
        Some(without_layout.saturating_sub(open.nested))
    })
}

/// Runs `f`, the phase of a part named `key` in `window`, timing it while
/// the monitor is on and the window times its layout solve, and counting its
/// time, with the time its element took to build (`built`), to the part.
///
/// A window whose layout solve is not timed yet (its first frame after the
/// monitor turned on) times no part: the layout solve inside a part could not
/// be taken out of it.
#[inline]
fn timed_phase<R>(
    key: &'static str,
    built: &mut Duration,
    window: &mut Window,
    f: impl FnOnce(&mut Window) -> R,
) -> R {
    if !ON.load(Ordering::Relaxed) || !layout_timed(window) {
        return f(window);
    }
    let Some(depth) = open(Some(layout_clock(window))) else {
        return f(window);
    };
    let result = f(window);
    if let Some(time) = close(depth, Some(layout_clock(window))) {
        let time = time + std::mem::take(built);
        let id = window.handle.window_id();
        RECORDER.with_borrow_mut(|recorder| {
            if let Some(recorder) = recorder.as_mut() {
                recorder.window(id).add_part(key, time);
            }
        });
    }
    result
}

/// `build`'s element, as a part of the app named `key`, which the monitor
/// times while it is on: building it here, and its layout request, prepaint
/// and paint wherever they run. Its own time is counted to `key` in the
/// window it is drawn in ([`parts`]): the parts inside it and the layout solve
/// are taken out, and counted to themselves and to the layout. A window times
/// its parts only while it times its layout solve, which the monitor turns on
/// as the window's first frame after it ends: that frame counts to no part.
///
/// The element is drawn exactly as it would be alone, the monitor on or off:
/// the same layout nodes and keys, element ids, dispatch nodes, accessibility
/// nodes and scene, and the same views drawn from last frame. Erased, a part
/// is its element erased as it would be alone, timed inside the element's
/// own draw (so a parent that looks a child up by its type still finds the
/// element), and erased while the monitor is off, the element erased and
/// nothing more; held by a delegate that draws it as an `Element`, it
/// forwards every method of `Element` to its element.
///
/// What it does not see: a view inside it built again on its own (a view
/// notified alone is drawn again without the view around it), which counts
/// to no part; and the prepaint and paint of a `deferred` element's child,
/// which the window draws after everything else. Put a part inside the
/// `deferred` element rather than around it.
pub fn part<E: IntoElement>(key: &'static str, build: impl FnOnce() -> E) -> Part<E::Element> {
    let mut built = Duration::ZERO;
    let inner = if ON.load(Ordering::Relaxed) {
        match open(None) {
            Some(depth) => {
                let inner = build().into_element();
                built = close(depth, None).unwrap_or_default();
                inner
            }
            None => build().into_element(),
        }
    } else {
        build().into_element()
    };
    Part { key, built, inner }
}

/// An element timed as a part of the app. See [`part`].
pub struct Part<E> {
    key: &'static str,
    /// The time the element took to build, not yet counted to a window.
    built: Duration,
    inner: E,
}

impl<E: Element> Element for Part<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.request_layout(id, inspector, window, cx)
        })
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.prepaint(id, inspector, bounds, layout, window, cx)
        })
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.paint(id, inspector, bounds, layout, prepaint, window, cx)
        })
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }

    /// The element erased as it would be alone, timed inside its own draw
    /// ([`Timed`]). Boxed as any other element, a part would be drawn in a
    /// draw of its own, and the element inside it in a second one wherever
    /// the element is erased already (an `AnyElement`, or a part around
    /// one), with a layout key and a dispatch node of its own.
    ///
    /// Off, and built while off, it is the element erased and nothing more:
    /// it takes no slot in the frame's element arena, and goes untimed if the
    /// monitor turns on before it is drawn.
    fn into_any(self) -> AnyElement {
        if !ON.load(Ordering::Relaxed) && self.built.is_zero() {
            return self.inner.into_any();
        }
        timed(self.key, self.built, self.inner.into_any())
    }
}

/// An erased element timed as a part, inside its own draw. See [`part`].
struct Timed {
    key: &'static str,
    built: Duration,
    inner: ArenaBox<dyn ElementObject>,
}

fn timed(key: &'static str, built: Duration, any: AnyElement) -> AnyElement {
    let inner = any.0;
    let element =
        crate::window::with_element_arena(|arena| arena.alloc(|| Timed { key, built, inner }))
            .map(|element| element as &mut dyn ElementObject);
    AnyElement(element)
}

impl ElementObject for Timed {
    fn inner_element(&mut self) -> &mut dyn Any {
        self.inner.inner_element()
    }

    fn fast_element_id(&self) -> Option<ElementId> {
        self.inner.fast_element_id()
    }

    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.request_layout(window, cx)
        })
    }

    fn prepaint(&mut self, window: &mut Window, cx: &mut App) {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.prepaint(window, cx)
        });
    }

    fn paint(&mut self, window: &mut Window, cx: &mut App) {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.paint(window, cx)
        });
    }

    fn layout_as_root(
        &mut self,
        available_space: Size<AvailableSpace>,
        window: &mut Window,
        cx: &mut App,
    ) -> Size<Pixels> {
        let inner = &mut self.inner;
        timed_phase(self.key, &mut self.built, window, |window| {
            inner.layout_as_root(available_space, window, cx)
        })
    }
}

/// Whether the monitor keeps anything on this thread.
#[cfg(test)]
pub(crate) fn recording() -> bool {
    RECORDER.with_borrow(Option::is_some)
}

/// How many windows' GPU samples the monitor keeps.
#[cfg(test)]
pub(crate) fn gpu_samples_kept() -> usize {
    RECORDER.with_borrow(|recorder| recorder.as_ref().map_or(0, |recorder| recorder.gpu.len()))
}

/// Whether a window the monitor turned timing on in has yet to turn it off.
#[cfg(test)]
pub(crate) fn pending_off() -> bool {
    PENDING_OFF.load(Ordering::Relaxed)
}

/// Turns the monitor off and forgets everything, the windows it turned
/// timing on in included.
#[cfg(test)]
pub(crate) fn forget_for_tests() {
    ON.store(false, Ordering::Relaxed);
    PENDING_OFF.store(false, Ordering::Relaxed);
    RECORDER.with_borrow_mut(|recorder| *recorder = None);
    SWITCHED.with_borrow_mut(|switched| *switched = Vec::new());
}
