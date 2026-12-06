//! The performance monitor's renderer side (see `gpui::bisim_monitor`):
//! while the monitor is on, each frame a window's renderer draws is timed on
//! the GPU by kind of work, and the GPU memory it holds is counted, and both
//! are reported at each present.
//!
//! **Timing.** Each batch is of a kind ([`Kind`]): shapes, text, pictures,
//! scroll layers, or one of glass's three passes, which our glass code marks
//! itself ([`note`]), as the opaque pre-pass is marked shapes. The GPU's clock
//! is read (a timestamp query ended) only where the kind changes, so the time
//! between two readings is the kind's. A frame is one disjoint query around
//! its timestamps, from its first mark to its present ([`presenting`]), which
//! ends it with one more timestamp. Its timestamps are at most [`STAMPS`]: a
//! frame whose kind changes more often counts the rest of its work as other.
//! A frame is read three frames after it was drawn, at that present, through
//! `GetData` with `D3D11_ASYNC_GETDATA_DONOTFLUSH`, never waiting. One the
//! GPU has not finished then stays in its slot and is read again as the next
//! frame begins there, once that present has returned (with three frames
//! queued, the swap chain's present waits for the oldest to finish), so a
//! slow frame is not the one left out; one still not finished then, or whose
//! clock changed during it (disjoint), is dropped and counted, never read as
//! nothing. So [`GpuTimer`] keeps a ring of four frames ([`SLOTS`]), each
//! with its queries, made as first needed and kept, with their
//! `ID3D11Asynchronous` casts and the device that made them; on another
//! device (a lost one replaced) the ring is made again.
//!
//! **One frame at a time.** One disjoint query is open at a time, process
//! wide ([`OPEN`]): every window draws on the main thread and the same
//! device context. The open frame keeps its owner (the address of its
//! renderer's atlas) and what ends it, so a mark from another owner ends it
//! first, and its owner, finding its frame gone, drops it. A render that is
//! never presented (`render_to_image`) then leaves nothing open once another
//! window draws.
//!
//! **Memory.** At most once a second the renderer counts the textures it
//! holds, as created: the glyph and picture atlases, the scroll layers'
//! tiles and their pool, glass's textures, the swap chain's buffers and the
//! depth buffer.
//!
//! **The present call.** The swap chain's present is read on the clock and
//! in the main thread's cycles (`QueryThreadCycleTime`) right before and
//! right after it ([`Mark`]), and both go out raw with the report: the
//! cycles are the runtime's and the driver's work inside the call, the rest
//! of its time the main thread not running, most often waiting for the GPU,
//! which only an app that knows the time stamp counter's rate can tell
//! apart.
//!
//! **Off.** A mark costs one relaxed load and a present two; no query, ring
//! or clock read exists. The first present after the monitor turns off
//! drops the ring, every query with it, and ends the open frame.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::bisim_monitor::{GpuMemory, GpuPasses, GpuReport, PresentCall};
use gpui::{PrimitiveBatch, Scene};
use parking_lot::Mutex;
use windows::Win32::Foundation::{HANDLE, S_FALSE, S_OK};
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
        D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT,
        D3D11_TEXTURE2D_DESC, ID3D11Asynchronous, ID3D11Device, ID3D11DeviceContext, ID3D11Query,
        ID3D11ShaderResourceView,
    },
    Dxgi::{
        Common::{DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT},
        IDXGIAdapter1,
    },
};
use windows::Win32::System::Threading::GetCurrentThread;
use windows_core::{BOOL, Interface};

use crate::directx_renderer::DirectXResources;
use crate::fast::frame::{FrameState, Target};
use crate::fast::layers::TileCache;
use crate::{DirectXAtlas, DirectXAtlasTexture, DirectXRenderer};

#[cfg(test)]
mod tests;

/// Frames in flight: the one being drawn and the three before it, which
/// are read in turn as each new one is presented.
const SLOTS: usize = 4;

/// The timestamps a frame may take, its closing one included: with its
/// disjoint query, 33 queries a frame.
const STAMPS: usize = 32;

/// How often the renderer's GPU memory is counted.
const CENSUS_EVERY: Duration = Duration::from_secs(1);

/// The kind of work the GPU is doing, as the renderer notes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Quads, shadows, paths and the opaque pre-pass.
    Shapes,
    /// Monochrome and subpixel sprites (glyphs, monochrome icons) and
    /// underlines.
    Text,
    /// Other polychrome sprites.
    Pictures,
    /// Rasterizing scroll layers' tiles, and compositing them.
    ScrollLayers,
    /// Glass copying its backdrop out of the target.
    GlassCapture,
    /// Glass shrinking and blurring the copy.
    GlassBlur,
    /// Glass drawing its material.
    GlassComposite,
    /// What a frame does past its last timestamp but one.
    Other,
}

impl Kind {
    fn add_to(self, passes: &mut GpuPasses, time: Duration) {
        let pass = match self {
            Kind::Shapes => &mut passes.shapes,
            Kind::Text => &mut passes.text,
            Kind::Pictures => &mut passes.pictures,
            Kind::ScrollLayers => &mut passes.scroll_layers,
            Kind::GlassCapture => &mut passes.glass_capture,
            Kind::GlassBlur => &mut passes.glass_blur,
            Kind::GlassComposite => &mut passes.glass_composite,
            Kind::Other => &mut passes.other,
        };
        *pass += time;
    }

    /// The kind of `batch` of `scene` drawn with the depth buffer, or as a
    /// rounded clip group's content: `None` where the batch's own draw
    /// notes its kinds (glass) or draws batches of its own that do (a rounded
    /// clip group), and where nothing is drawn.
    fn of(scene: &Scene, batch: &PrimitiveBatch) -> Option<Kind> {
        match batch {
            PrimitiveBatch::Shadows(_) | PrimitiveBatch::Quads(_) | PrimitiveBatch::Paths(_) => {
                Some(Kind::Shapes)
            }
            PrimitiveBatch::Underlines(_)
            | PrimitiveBatch::MonochromeSprites { .. }
            | PrimitiveBatch::SubpixelSprites { .. } => Some(Kind::Text),
            PrimitiveBatch::PolychromeSprites { texture_id, .. } => {
                if gpui::is_glass_texture(*texture_id)
                    || crate::fast::rounded_clip::group(scene, *texture_id).is_some()
                {
                    None
                } else if crate::fast::layers::composite::is_layer_texture(*texture_id) {
                    Some(Kind::ScrollLayers)
                } else {
                    Some(Kind::Pictures)
                }
            }
            PrimitiveBatch::Surfaces(_) | PrimitiveBatch::NativeViews(_) => None,
        }
    }
}

/// Whether the monitor is on. A test forces it for its own thread instead,
/// so that other tests drawing at the same time on other threads are not
/// timed.
#[inline]
fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = tests::forced() {
        return on;
    }
    gpui::bisim_monitor::enabled()
}

/// The frame whose disjoint query is open, process wide.
struct OpenFrame {
    /// The frame's number, unique in the process.
    serial: u64,
    /// The address of its renderer's atlas.
    owner: usize,
    /// The device context that began its disjoint query.
    context: ID3D11DeviceContext,
    disjoint: ID3D11Asynchronous,
}

/// The one open frame. Only frames are opened, ended and taken here, on the
/// main thread in a window; a test opens frames on its own thread and holds
/// the tests' lock while it does.
static OPEN: Mutex<Option<OpenFrame>> = Mutex::new(None);

/// [`OPEN`]'s serial, 0 when none is open: what a frame's owner reads at
/// each mark to see whether its frame is still the open one.
static OPEN_SERIAL: AtomicU64 = AtomicU64::new(0);

/// The next frame's serial.
static SERIALS: AtomicU64 = AtomicU64::new(1);

/// Makes `frame` the open one, ending the frame open before it, whoever's
/// it is: one disjoint query open at a time.
fn open(frame: OpenFrame) {
    let mut open = OPEN.lock();
    if let Some(other) = open.take() {
        unsafe { other.context.End(&other.disjoint) };
        log::trace!(
            "performance monitor: the frame of the renderer at {:#x} was never presented, and is dropped",
            other.owner
        );
    }
    OPEN_SERIAL.store(frame.serial, Ordering::Relaxed);
    *open = Some(frame);
}

/// Forgets the open frame if it is `serial`'s, ending its disjoint query
/// when `end` says so; whether it was.
fn close(serial: u64, end: bool) -> bool {
    let mut open = OPEN.lock();
    if open.as_ref().is_none_or(|frame| frame.serial != serial) {
        return false;
    }
    let frame = open.take().expect("the open frame");
    OPEN_SERIAL.store(0, Ordering::Relaxed);
    if end {
        unsafe { frame.context.End(&frame.disjoint) };
    }
    true
}

/// Ends and forgets the open frame, whoever's it is.
fn end_open() {
    let mut open = OPEN.lock();
    OPEN_SERIAL.store(0, Ordering::Relaxed);
    if let Some(frame) = open.take() {
        unsafe { frame.context.End(&frame.disjoint) };
    }
}

/// The address of the renderer's atlas `atlas`, which the open frame is
/// known by, and which `gpui::bisim_monitor::atlas_key` gives for the
/// window's sprite atlas.
fn owner(atlas: &DirectXAtlas) -> usize {
    atlas as *const DirectXAtlas as usize
}

/// A renderer's GPU timer, in its `FrameState`: nothing while the monitor
/// is off.
#[derive(Default)]
pub(crate) struct GpuTimer {
    ring: Option<Box<Ring>>,
}

/// The frames in flight on one device.
struct Ring {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    slots: [Slot; SLOTS],
    /// The slot the frame being drawn, or the next, takes.
    next: usize,
    /// The serial of the frame being drawn, if one is.
    open: Option<u64>,
    /// Whether the last batch drawn was a scroll layer tile's.
    in_tiles: bool,
    /// A frame not ready when it was due, read as the frame that takes its
    /// slot began, for the next report.
    late: Option<GpuPasses>,
    /// Frames dropped since the last report.
    dropped: u64,
    /// When the memory was last counted.
    counted_at: Option<Instant>,
    /// The adapter's locally unique id and whether it draws in software.
    adapter: Option<(u64, bool)>,
    /// Queries made.
    #[cfg(test)]
    queries: usize,
}

/// One frame in flight.
struct Slot {
    disjoint: Option<ID3D11Asynchronous>,
    stamps: Vec<ID3D11Asynchronous>,
    /// The kind of each span: span `i` runs from timestamp `i` to `i + 1`.
    kinds: [Kind; STAMPS - 1],
    /// Timestamps ended so far (spans begun); with the closing one, all.
    used: usize,
    /// Whether the slot holds a presented frame waiting to be read.
    presented: bool,
}

impl Default for Slot {
    fn default() -> Self {
        Slot {
            disjoint: None,
            stamps: Vec::new(),
            kinds: [Kind::Other; STAMPS - 1],
            used: 0,
            presented: false,
        }
    }
}

/// A query's result as `GetData` gave it.
#[derive(Clone, Copy, Debug)]
enum Read<T> {
    Ready(T),
    NotReady,
    Failed,
}

/// Reads `query` without waiting and without flushing.
fn read<T: Default>(context: &ID3D11DeviceContext, query: &ID3D11Asynchronous) -> Read<T> {
    let mut value = T::default();
    // `GetData` through the vtable: the wrapper folds S_FALSE (not ready
    // yet) into success. SAFETY: `value` is a `T` of the size passed, which
    // is the size of the query's data, and both interfaces are alive.
    let result = unsafe {
        (Interface::vtable(context).GetData)(
            Interface::as_raw(context),
            Interface::as_raw(query),
            (&mut value as *mut T).cast(),
            size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    if result == S_OK {
        Read::Ready(value)
    } else if result == S_FALSE {
        Read::NotReady
    } else {
        Read::Failed
    }
}

/// A frame's passes from its readings: its clock's (the disjoint query's)
/// and its timestamps' (`stamp(i)`, one more than `kinds`). Not ready when a
/// reading is not ready yet (the GPU has not finished the frame); failed, the
/// frame dropped, when a reading failed, the clock changed during the frame
/// or gives no frequency, or a timestamp is earlier than the one before.
fn passes(
    clock: Read<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>,
    kinds: &[Kind],
    mut stamp: impl FnMut(usize) -> Read<u64>,
) -> Read<GpuPasses> {
    let clock = match clock {
        Read::Ready(clock) => clock,
        Read::NotReady => return Read::NotReady,
        Read::Failed => return Read::Failed,
    };
    if clock.Disjoint.as_bool() || clock.Frequency == 0 {
        return Read::Failed;
    }
    let mut last = match stamp(0) {
        Read::Ready(time) => time,
        Read::NotReady => return Read::NotReady,
        Read::Failed => return Read::Failed,
    };
    let mut passes = GpuPasses::default();
    for (index, kind) in kinds.iter().enumerate() {
        let time = match stamp(index + 1) {
            Read::Ready(time) => time,
            Read::NotReady => return Read::NotReady,
            Read::Failed => return Read::Failed,
        };
        let Some(ticks) = time.checked_sub(last) else {
            return Read::Failed;
        };
        let nanos = ticks as u128 * 1_000_000_000 / clock.Frequency as u128;
        kind.add_to(&mut passes, Duration::from_nanos(nanos as u64));
        last = time;
    }
    Read::Ready(passes)
}

impl GpuTimer {
    /// The ring on `device`, made (again) when there is none or it is
    /// another device's.
    fn ring(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext) -> &mut Ring {
        if self.ring.as_ref().is_none_or(|ring| ring.device != *device) {
            let dropped = self.ring.take().map_or(0, |old| old.in_flight());
            self.ring = Some(Box::new(Ring {
                device: device.clone(),
                context: context.clone(),
                slots: Default::default(),
                next: 0,
                open: None,
                in_tiles: false,
                late: None,
                dropped,
                counted_at: None,
                adapter: None,
                #[cfg(test)]
                queries: 0,
            }));
        }
        self.ring.as_mut().expect("the ring")
    }

    /// A batch about to be drawn into `target`, inside a rounded clip group
    /// when `masked`.
    fn batch(&mut self, target: &Target<'_>, scene: &Scene, batch: &PrimitiveBatch, masked: bool) {
        let ring = self.ring(target.device, target.device_context);
        // A scene drawn without the depth buffer is a scroll layer tile's,
        // unless it is a rounded clip group's content, drawn with a mask,
        // which is in whatever drew the group.
        let kind = if target.depth_scale.is_some() {
            ring.in_tiles = false;
            Kind::of(scene, batch)
        } else if !masked {
            ring.in_tiles = true;
            Some(Kind::ScrollLayers)
        } else if ring.in_tiles {
            Some(Kind::ScrollLayers)
        } else {
            Kind::of(scene, batch)
        };
        if let Some(kind) = kind {
            ring.switch(owner(target.atlas), kind);
        }
    }

    /// Ends the frame being drawn, reads the one three frames back, counts
    /// the memory when due (`census`), and says it all in a report, with a
    /// frame read late since the last one.
    fn present(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        adapter: Option<&IDXGIAdapter1>,
        census: impl FnOnce() -> GpuMemory,
    ) -> GpuReport {
        let ring = self.ring(device, context);
        let mut report = GpuReport::default();
        if ring.end_frame() {
            report.frame = ring.read_next();
        }
        report.late = ring.late.take();
        let now = Instant::now();
        if ring
            .counted_at
            .is_none_or(|at| now.duration_since(at) >= CENSUS_EVERY)
        {
            ring.counted_at = Some(now);
            report.memory = Some(census());
        }
        let (adapter_luid, software) = *ring.adapter.get_or_insert_with(|| adapter_of(adapter));
        report.adapter_luid = adapter_luid;
        report.software = software;
        report.dropped = std::mem::take(&mut ring.dropped);
        report
    }

    /// The monitor is off: drops the ring and every query with it, and ends
    /// the open frame. Two relaxed loads when there is neither.
    #[inline]
    fn off(&mut self) {
        if OPEN_SERIAL.load(Ordering::Relaxed) != 0 {
            end_open();
        }
        if self.ring.is_some() {
            self.ring = None;
        }
    }
}

impl Ring {
    /// Notes that the GPU's work is of `kind` from here, for the frame of
    /// `owner` (the address of its atlas), opening a frame if none is.
    fn switch(&mut self, owner: usize, kind: Kind) {
        // Another owner's frame ended ours.
        if let Some(serial) = self.open
            && OPEN_SERIAL.load(Ordering::Relaxed) != serial
        {
            self.open = None;
            self.slots[self.next].used = 0;
            self.dropped += 1;
        }
        if self.open.is_none() {
            self.begin(owner, kind);
            return;
        }
        let index = self.next;
        let used = self.slots[index].used;
        let current = self.slots[index].kinds[used - 1];
        // One timestamp is left for the frame's end: past the last but one,
        // the rest of the frame is other.
        if kind == current || used == STAMPS - 1 {
            return;
        }
        let kind = if used == STAMPS - 2 {
            Kind::Other
        } else {
            kind
        };
        let Some(stamp) = self.stamp(index, used) else {
            return;
        };
        unsafe { self.context.End(&stamp) };
        let slot = &mut self.slots[index];
        slot.kinds[used] = kind;
        slot.used = used + 1;
    }

    /// Opens a frame of `owner` whose work begins as `kind`, in the slot of a
    /// frame not ready when it was due, which is read first.
    fn begin(&mut self, owner: usize, kind: Kind) {
        let index = self.next;
        self.read_late(index);
        let (Some(disjoint), Some(stamp)) = (self.disjoint(index), self.stamp(index, 0)) else {
            return;
        };
        let serial = SERIALS.fetch_add(1, Ordering::Relaxed);
        open(OpenFrame {
            serial,
            owner,
            context: self.context.clone(),
            disjoint: disjoint.clone(),
        });
        unsafe {
            self.context.Begin(&disjoint);
            self.context.End(&stamp);
        }
        let slot = &mut self.slots[index];
        slot.kinds[0] = kind;
        slot.used = 1;
        slot.presented = false;
        self.open = Some(serial);
    }

    /// Ends the frame being drawn, if one is and no other owner ended it
    /// (which drops it), and moves on to the next slot; whether it did.
    fn end_frame(&mut self) -> bool {
        let Some(serial) = self.open.take() else {
            return false;
        };
        let index = self.next;
        let used = self.slots[index].used;
        if OPEN_SERIAL.load(Ordering::Relaxed) != serial {
            self.slots[index].used = 0;
            self.dropped += 1;
            return false;
        }
        let closing = self.stamp(index, used);
        if let Some(closing) = &closing {
            unsafe { self.context.End(closing) };
        }
        close(serial, true);
        if closing.is_none() {
            self.slots[index].used = 0;
            self.dropped += 1;
            return false;
        }
        self.slots[index].presented = true;
        self.next = (index + 1) % SLOTS;
        true
    }

    /// Reads the frame in the slot the next frame takes, presented three
    /// frames back, before the swap chain presents: `None` when there is
    /// none, it is dropped (freeing the slot), or the GPU has not finished it
    /// yet, when it stays in its slot until the next frame begins there
    /// (`read_late`), once this present has returned.
    fn read_next(&mut self) -> Option<GpuPasses> {
        match self.read_slot(self.next) {
            Read::Ready(frame) => Some(frame),
            Read::NotReady => None,
            Read::Failed => {
                self.dropped += 1;
                None
            }
        }
    }

    /// Reads the frame left in slot `index` because the GPU had not finished
    /// it when it was due, as the next frame begins there: the present it was
    /// due at has returned, and with three frames queued (DXGI's default) the
    /// swap chain's present waits for the oldest to finish. Kept for the next
    /// report (`late`), or dropped; either way the slot is free.
    fn read_late(&mut self, index: usize) {
        if !self.slots[index].presented {
            return;
        }
        match self.read_slot(index) {
            // One frame is late at most between two reports.
            Read::Ready(frame) => {
                if self.late.replace(frame).is_some() {
                    self.dropped += 1;
                }
            }
            Read::NotReady => {
                let slot = &mut self.slots[index];
                slot.presented = false;
                slot.used = 0;
                self.dropped += 1;
            }
            Read::Failed => self.dropped += 1,
        }
    }

    /// The frame presented in slot `index`: freed once read or failed, kept
    /// while not ready. A slot holding none reads as not ready, and stays
    /// free.
    fn read_slot(&mut self, index: usize) -> Read<GpuPasses> {
        let slot = &mut self.slots[index];
        if !slot.presented {
            return Read::NotReady;
        }
        let Some(disjoint) = slot.disjoint.as_ref() else {
            slot.presented = false;
            slot.used = 0;
            return Read::Failed;
        };
        let context = &self.context;
        let read = passes(read(context, disjoint), &slot.kinds[..slot.used], |index| {
            read(context, &slot.stamps[index])
        });
        if !matches!(read, Read::NotReady) {
            slot.presented = false;
            slot.used = 0;
        }
        read
    }

    /// The frames this ring has in flight, which go with it: the open one
    /// (ended), those not read yet and one read late not yet reported.
    fn in_flight(mut self: Box<Self>) -> u64 {
        let open = self.open.take().map_or(0, |serial| {
            close(serial, true);
            1
        });
        open + self.slots.iter().filter(|slot| slot.presented).count() as u64
            + u64::from(self.late.is_some())
            + self.dropped
    }

    fn disjoint(&mut self, index: usize) -> Option<ID3D11Asynchronous> {
        if self.slots[index].disjoint.is_none() {
            let query = self.query(D3D11_QUERY_TIMESTAMP_DISJOINT)?;
            self.slots[index].disjoint = Some(query);
        }
        self.slots[index].disjoint.clone()
    }

    /// Timestamp `stamp` of slot `index`, made if the slot has fewer.
    fn stamp(&mut self, index: usize, stamp: usize) -> Option<ID3D11Asynchronous> {
        while self.slots[index].stamps.len() <= stamp {
            let query = self.query(D3D11_QUERY_TIMESTAMP)?;
            let stamps = &mut self.slots[index].stamps;
            if stamps.capacity() == 0 {
                stamps.reserve_exact(STAMPS);
            }
            stamps.push(query);
        }
        Some(self.slots[index].stamps[stamp].clone())
    }

    fn query(&mut self, kind: D3D11_QUERY) -> Option<ID3D11Asynchronous> {
        let mut query: Option<ID3D11Query> = None;
        let desc = D3D11_QUERY_DESC {
            Query: kind,
            MiscFlags: 0,
        };
        unsafe { self.device.CreateQuery(&desc, Some(&mut query)) }.ok()?;
        #[cfg(test)]
        {
            self.queries += 1;
        }
        query?.cast::<ID3D11Asynchronous>().ok()
    }
}

impl Drop for Ring {
    /// A ring going with its renderer, or with the monitor, ends its open
    /// frame.
    fn drop(&mut self) {
        if let Some(serial) = self.open.take() {
            close(serial, true);
        }
    }
}

/// The adapter's locally unique id and whether it draws in software.
fn adapter_of(adapter: Option<&IDXGIAdapter1>) -> (u64, bool) {
    let Some(desc) = adapter.and_then(|adapter| unsafe { adapter.GetDesc1() }.ok()) else {
        return (0, false);
    };
    let luid = desc.AdapterLuid;
    let luid = (luid.HighPart as u32 as u64) << 32 | luid.LowPart as u64;
    (luid, crate::fast::occlusion::is_software_adapter(&desc))
}

/// `fast::frame::draw_scene_masked`'s hook, as each batch is drawn: notes
/// its kind. Off, one relaxed load.
#[inline]
pub(crate) fn mark(
    target: &Target<'_>,
    frame: &mut FrameState,
    scene: &Scene,
    batch: &PrimitiveBatch,
    mask: Option<&ID3D11ShaderResourceView>,
) {
    if !on() {
        return;
    }
    frame
        .bisim_monitor
        .batch(target, scene, batch, mask.is_some());
}

/// Our glass code's and the opaque pre-pass's hook: the GPU's work into
/// `target` is of `kind` from here. Off, one relaxed load.
#[inline]
pub(crate) fn note(target: &Target<'_>, timer: &mut GpuTimer, kind: Kind) {
    if !on() {
        return;
    }
    timer
        .ring(target.device, target.device_context)
        .switch(owner(target.atlas), kind);
}

/// `DirectXRenderer::present`'s hook, before the swap chain presents: ends
/// the frame, reads the one three frames back and counts the memory when
/// due, and reports it all once the present returns, with the swap chain's
/// present call, its time on the clock and the main thread's cycles in it
/// ([`Presenting`]), which the window's present timer takes. Off, two relaxed
/// loads, and the first present after the monitor turns off drops every
/// query.
#[inline]
pub(crate) fn presenting(renderer: &mut DirectXRenderer) -> Presenting {
    if !on() {
        renderer.fast_frame.bisim_monitor.off();
        return Presenting(None);
    }
    Presenting(presented(renderer))
}

fn presented(renderer: &mut DirectXRenderer) -> Option<(usize, GpuReport, Mark)> {
    let key = gpui::bisim_monitor::atlas_key(&renderer.atlas);
    let DirectXRenderer {
        devices,
        resources,
        atlas,
        fast_frame,
        ..
    } = renderer;
    let devices = devices.as_ref()?;
    let FrameState {
        bisim_monitor,
        layers,
        bisim_glass,
        ..
    } = fast_frame;
    let report = bisim_monitor.present(
        &devices.device,
        &devices.device_context,
        Some(&devices.adapter),
        || {
            census(
                atlas,
                layers,
                bisim_glass,
                surface_bytes(resources.as_ref()),
            )
        },
    );
    // Last, right before the swap chain presents.
    Some((key, report, Mark::before()))
}

/// The report of a present, made before it and published after it with
/// the swap chain's present call. See [`presenting`].
#[must_use]
pub(crate) struct Presenting(Option<(usize, GpuReport, Mark)>);

impl Drop for Presenting {
    fn drop(&mut self) {
        let Some((key, mut report, before)) = self.0.take() else {
            return;
        };
        report.present_call = call_between(before, Mark::after());
        gpui::bisim_monitor::publish_gpu(key, report);
    }
}

/// The clock and the main thread's cycles, read together on one side of the
/// swap chain's present call.
///
/// The present call blocks only while frames are queued (the swap chain is
/// flip sequential with no frame latency object): otherwise its time is the
/// runtime's and the driver's work on the main thread, flushing and
/// submitting the frame, the kernel's part included. Its time alone would
/// call that work waiting; the thread's cycles inside it are the work, and
/// the app, which knows the time stamp counter's rate, takes them out of the
/// time to leave the wait.
#[derive(Clone, Copy, Debug)]
struct Mark {
    at: Instant,
    cycles: Option<u64>,
}

impl Mark {
    /// Before the call: the clock, then the cycles.
    fn before() -> Mark {
        let at = Instant::now();
        Mark {
            at,
            cycles: thread_cycles(),
        }
    }

    /// After the call: the cycles, then the clock. With [`Mark::before`],
    /// the clock's stretch holds the cycles' whole, so the cycles never
    /// count more than the time does.
    fn after() -> Mark {
        let cycles = thread_cycles();
        Mark {
            at: Instant::now(),
            cycles,
        }
    }
}

/// The present call between two marks: its time on the clock and the
/// thread's cycles in it, raw; `None` when either reading of the cycles
/// failed, or they went back, so no call is reported as all waiting.
fn call_between(before: Mark, after: Mark) -> Option<PresentCall> {
    Some(PresentCall {
        time: after.at.saturating_duration_since(before.at),
        cycles: after.cycles?.checked_sub(before.cycles?)?,
    })
}

/// The calling thread's cycles so far (`QueryThreadCycleTime`): time stamp
/// counter ticks while it ran, the kernel's part included. Windows does not
/// charge a thread the interrupts and DPCs its processor serviced while it
/// ran, so they are left out and read as wait, as a pre-emption does.
/// `None` where Windows does not give them.
fn thread_cycles() -> Option<u64> {
    let mut cycles = 0;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) }
        .as_bool()
        .then_some(cycles)
}

// `QueryThreadCycleTime` is in the `windows` crate's
// `Win32_System_WindowsProgramming`, which this crate does not enable.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> BOOL;
}

/// The GPU memory a renderer holds, by owner, with its window's surfaces
/// counted already (`surfaces`).
fn census(
    atlas: &DirectXAtlas,
    layers: &TileCache,
    glass: &crate::bisim::glass::GlassFrame,
    surfaces: u64,
) -> GpuMemory {
    let (text, pictures) = atlas_bytes(atlas);
    GpuMemory {
        text,
        pictures,
        scroll_layers: tile_bytes(layers),
        glass: glass.bytes(),
        surfaces,
    }
}

/// The monochrome and subpixel atlas textures' bytes, and the polychrome
/// ones'.
fn atlas_bytes(atlas: &DirectXAtlas) -> (u64, u64) {
    let state = atlas.0.lock();
    let textures = &state.backend;
    let bytes = |list: &gpui::AtlasTextureList<DirectXAtlasTexture>| -> u64 {
        list.textures
            .iter()
            .flatten()
            .map(|texture| {
                let size = texture.allocator.size();
                size.width.max(0) as u64
                    * size.height.max(0) as u64
                    * texture.bytes_per_pixel as u64
            })
            .sum()
    };
    (
        bytes(&textures.monochrome_textures) + bytes(&textures.subpixel_textures),
        bytes(&textures.polychrome_textures),
    )
}

/// The scroll layers' tiles' bytes, and their pool's.
fn tile_bytes(layers: &TileCache) -> u64 {
    layers
        .tiles
        .values()
        .filter_map(|tile| tile.texture.as_ref())
        .chain(&layers.pool)
        .map(|texture| crate::fast::layers::tile_cache::tile_bytes(texture.size))
        .sum()
}

/// The swap chain's buffers' bytes and the depth buffer's.
fn surface_bytes(resources: Option<&DirectXResources>) -> u64 {
    let Some(resources) = resources else {
        return 0;
    };
    let buffers = unsafe { resources.swap_chain.GetDesc1() }.map_or(0, |desc| {
        desc.Width as u64 * desc.Height as u64 * texel_bytes(desc.Format) * desc.BufferCount as u64
    });
    let mut depth = D3D11_TEXTURE2D_DESC::default();
    unsafe { resources.depth_stencil_texture.GetDesc(&mut depth) };
    buffers + depth.Width as u64 * depth.Height as u64 * texel_bytes(depth.Format)
}

/// The bytes of a texel of the formats the renderer makes textures in.
pub(crate) fn texel_bytes(format: DXGI_FORMAT) -> u64 {
    match format {
        DXGI_FORMAT_R16G16B16A16_FLOAT => 8,
        DXGI_FORMAT_R8_UNORM => 1,
        _ => 4,
    }
}
