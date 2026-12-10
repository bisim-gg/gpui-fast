//! Tests of the performance monitor's renderer side on Direct3D 11, drawing
//! offscreen on WARP and on each hardware adapter of the machine (where none
//! can be made, a test says so and checks what it can without a device).
//!
//! [`Harness`] draws a scene as `DirectXRenderer::render` draws a window's
//! (the scroll layer tiles, then the frame with the depth buffer and the
//! opaque pre-pass) and stands in for its present: the GPU timer's present,
//! then a flush, as the swap chain's present flushes.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::slice;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui::bisim_monitor::{GpuPasses, GpuReport, PresentCall};
use gpui::{
    AtlasKey, AtlasTile, Bounds, ContentMask, Corners, DevicePixels, FontId, Glass, GlyphId, Hsla,
    ImageId, LayerFrame, LayerKey, MonochromeSprite, PlatformAtlas, PolychromeSprite, Quad,
    RenderGlyphParams, RenderImageParams, ScaledPixels, Scene, TileCoord, TransformationMatrix,
    layer_tile_id, layer_tile_texture_id, point, px, rgba, size,
};
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_CLEAR_DEPTH, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
            D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_RASTERIZER_DESC, D3D11_SDK_VERSION,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, D3D11CreateDevice,
            ID3D11Asynchronous, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext,
            ID3D11Query, ID3D11RenderTargetView, ID3D11Texture2D,
        },
        Dxgi::{
            Common::DXGI_SAMPLE_DESC, CreateDXGIFactory1, DXGI_ADAPTER_FLAG,
            DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
        },
    },
};
use windows_core::{BOOL, Interface};

use super::{
    GpuTimer, Kind, Mark, OPEN, OPEN_SERIAL, Read, STAMPS, call_between, passes, thread_cycles,
};
use crate::DirectXAtlas;
use crate::directx_renderer::{
    DirectXGlobalElements, DirectXRenderPipelines, GlobalParams, RENDER_TARGET_FORMAT,
    create_depth_stencil_texture_and_view,
};
use crate::fast::frame::{FrameState, Target, draw_scene, upload};

thread_local! {
    /// Whether the monitor is on for this thread, in place of gpui's switch.
    static FORCED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// See [`super::on`].
pub(super) fn forced() -> Option<bool> {
    FORCED.get()
}

/// One frame is open at a time, process wide, and tests run side by side:
/// the tests that turn the monitor on hold this.
static SERIAL: Mutex<()> = Mutex::new(());

/// The monitor for this thread, off until [`Monitor::set`] turns it on, and
/// off again with nothing left open once dropped.
struct Monitor(#[allow(dead_code)] MutexGuard<'static, ()>);

fn monitor() -> Monitor {
    let guard = SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    super::end_open();
    FORCED.set(Some(false));
    Monitor(guard)
}

impl Monitor {
    fn set(&self, on: bool) {
        FORCED.set(Some(on));
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        FORCED.set(None);
        super::end_open();
    }
}

/// Whether no frame is open, process wide.
fn nothing_open() -> bool {
    OPEN.lock().is_none() && OPEN_SERIAL.load(std::sync::atomic::Ordering::Relaxed) == 0
}

/// The owner of the open frame, if one is.
fn open_owner() -> Option<usize> {
    OPEN.lock().as_ref().map(|frame| frame.owner)
}

const WIDTH: u32 = 256;
const HEIGHT: u32 = 256;

struct Harness {
    name: String,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: Option<IDXGIAdapter1>,
    atlas: Arc<DirectXAtlas>,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    frame: FrameState,
    view: Option<ID3D11RenderTargetView>,
    depth: Option<ID3D11DepthStencilView>,
    _textures: (ID3D11Texture2D, ID3D11Texture2D),
}

impl Harness {
    fn with(name: &str, device: ID3D11Device, context: ID3D11DeviceContext) -> Option<Harness> {
        let pipelines = DirectXRenderPipelines::new(&device).ok()?;
        let globals = DirectXGlobalElements::new(&device).ok()?;
        set_rasterizer_state(&device, &context)?;
        let atlas = Arc::new(DirectXAtlas::new(&device, &context));
        let target = create_target_texture(&device)?;
        let mut view = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut view)) }.ok()?;
        let (depth_texture, depth) =
            create_depth_stencil_texture_and_view(&device, WIDTH, HEIGHT).ok()?;
        let adapter = device
            .cast::<IDXGIDevice>()
            .and_then(|device| unsafe { device.GetAdapter() })
            .and_then(|adapter| adapter.cast::<IDXGIAdapter1>())
            .ok();
        Some(Harness {
            name: name.into(),
            device,
            context,
            adapter,
            atlas,
            globals,
            pipelines,
            frame: FrameState::default(),
            view,
            depth,
            _textures: (target, depth_texture),
        })
    }

    /// Another window on the same device and context.
    fn beside(&self) -> Option<Harness> {
        Harness::with(
            &format!("{} (a second window)", self.name),
            self.device.clone(),
            self.context.clone(),
        )
    }

    fn timer(&self) -> &GpuTimer {
        &self.frame.bisim_monitor
    }

    /// Draws `scene` as `DirectXRenderer::render` draws a window's frame.
    fn draw(&mut self, scene: &Scene) {
        let tiles = Target {
            device: &self.device,
            device_context: &self.context,
            atlas: &self.atlas,
            globals: &self.globals,
            depth_scale: None,
        };
        crate::fast::layers::raster::rasterize(&tiles, &mut self.pipelines, &mut self.frame, scene)
            .expect("tiles");
        self.begin(scene);
        let target = Target {
            device: &self.device,
            device_context: &self.context,
            atlas: &self.atlas,
            globals: &self.globals,
            depth_scale: Some(gpui::quad_depth_scale(scene.quads.len())),
        };
        upload(&target, &mut self.pipelines, scene).expect("uploaded");
        draw_scene(&target, &mut self.pipelines, &mut self.frame, scene).expect("drawn");
    }

    /// What `DirectXRenderer::pre_draw` binds.
    fn begin(&mut self, scene: &Scene) {
        let font = crate::DirectXRenderer::get_font_info();
        let params = GlobalParams {
            gamma_ratios: font.gamma_ratios,
            viewport_size: [WIDTH as f32, HEIGHT as f32],
            grayscale_enhanced_contrast: font.grayscale_enhanced_contrast,
            subpixel_enhanced_contrast: font.subpixel_enhanced_contrast,
            is_bgr: font.is_bgr as u32,
            depth_scale: gpui::quad_depth_scale(scene.quads.len()),
            _pad: [0; 2],
        };
        let buffer = self.globals.global_params_buffer.clone();
        crate::fast::globals::write_globals(
            &self.frame,
            &self.context,
            buffer.as_ref().expect("globals"),
            &[params],
        )
        .expect("globals written");
        let context = &self.context;
        unsafe {
            context.ClearRenderTargetView(self.view.as_ref().expect("view"), &[0., 0., 0., 1.]);
            context.ClearDepthStencilView(
                self.depth.as_ref().expect("depth"),
                D3D11_CLEAR_DEPTH.0,
                0.0,
                0,
            );
            context.OMSetRenderTargets(Some(slice::from_ref(&self.view)), self.depth.as_ref());
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.,
                TopLeftY: 0.,
                Width: WIDTH as f32,
                Height: HEIGHT as f32,
                MinDepth: 0.,
                MaxDepth: 1.,
            }]));
            context.VSSetConstantBuffers(0, Some(slice::from_ref(&buffer)));
            context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params_buffer)));
            context.PSSetConstantBuffers(0, Some(slice::from_ref(&buffer)));
        }
    }

    /// The window's present: the timer's, then a flush, as the swap chain's
    /// present flushes.
    fn present(&mut self) -> GpuReport {
        let report = self.present_unflushed();
        unsafe { self.context.Flush() };
        report
    }

    fn present_unflushed(&mut self) -> GpuReport {
        let Harness {
            device,
            context,
            adapter,
            atlas,
            frame,
            ..
        } = self;
        let FrameState {
            bisim_monitor,
            layers,
            bisim_glass,
            ..
        } = frame;
        bisim_monitor.present(device, context, adapter.as_ref(), || {
            super::census(atlas, layers, bisim_glass, 0)
        })
    }

    /// Waits until the GPU has done everything handed to it.
    fn finish(&self) {
        let mut query: Option<ID3D11Query> = None;
        let desc = D3D11_QUERY_DESC {
            Query: D3D11_QUERY_EVENT,
            MiscFlags: 0,
        };
        unsafe { self.device.CreateQuery(&desc, Some(&mut query)) }.expect("event query");
        let query: ID3D11Asynchronous = query.expect("event query").cast().expect("asynchronous");
        unsafe {
            self.context.End(&query);
            self.context.Flush();
        }
        let start = Instant::now();
        while !matches!(super::read::<BOOL>(&self.context, &query), Read::Ready(_)) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{}: the GPU did not finish",
                self.name
            );
            std::thread::yield_now();
        }
    }

    /// The kinds of the frame being drawn, in order.
    fn open_kinds(&self) -> Vec<Kind> {
        let ring = self.timer().ring.as_ref().expect("a ring");
        let slot = &ring.slots[ring.next];
        slot.kinds[..slot.used].to_vec()
    }

    /// The queries the timer has made since its ring was made.
    fn queries(&self) -> usize {
        self.timer().ring.as_ref().map_or(0, |ring| ring.queries)
    }

    /// Presents frames of `scene`, waiting for the GPU after each, until one
    /// is read; the reports before it, and its passes.
    fn present_until_read(&mut self, scene: &Scene) -> (Vec<GpuReport>, GpuPasses) {
        let mut before = Vec::new();
        for _ in 0..8 {
            self.draw(scene);
            let report = self.present();
            self.finish();
            if let Some(frame) = report.frame {
                return (before, frame);
            }
            before.push(report);
        }
        panic!("{}: no frame read after 8 presents: {before:?}", self.name);
    }
}

/// A harness on WARP and on each hardware adapter of the machine.
fn harnesses() -> Vec<Harness> {
    let mut harnesses = Vec::new();
    if let Some((device, context)) = create_device(None, D3D_DRIVER_TYPE_WARP)
        && let Some(harness) = Harness::with("WARP", device, context)
    {
        harnesses.push(harness);
    }
    for (name, adapter) in hardware_adapters() {
        if let Some((device, context)) = create_device(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN)
            && let Some(harness) = Harness::with(&name, device, context)
        {
            harnesses.push(harness);
        }
    }
    if harnesses.is_empty() {
        eprintln!("skipped: no Direct3D 11 device");
    }
    harnesses
}

fn create_device(
    adapter: Option<&IDXGIAdapter>,
    driver: D3D_DRIVER_TYPE,
) -> Option<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
            ]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .ok()?;
    Some((device?, context?))
}

/// The machine's hardware adapters, by their names.
fn hardware_adapters() -> Vec<(String, IDXGIAdapter)> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut adapters = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if DXGI_ADAPTER_FLAG(desc.Flags as i32).contains(DXGI_ADAPTER_FLAG_SOFTWARE) {
            continue;
        }
        let length = desc.Description.iter().position(|&c| c == 0).unwrap_or(128);
        let name = String::from_utf16_lossy(&desc.Description[..length]);
        if let Ok(adapter) = adapter.cast::<IDXGIAdapter>() {
            adapters.push((name, adapter));
        }
    }
    adapters
}

fn set_rasterizer_state(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Option<()> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        MultisampleEnable: true.into(),
        ..Default::default()
    };
    let mut state = None;
    unsafe {
        device.CreateRasterizerState(&desc, Some(&mut state)).ok()?;
        context.RSSetState(state.as_ref());
    }
    Some(())
}

fn create_target_texture(device: &ID3D11Device) -> Option<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: WIDTH,
        Height: HEIGHT,
        MipLevels: 1,
        ArraySize: 1,
        Format: RENDER_TARGET_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.ok()?;
    texture
}

/// The references to `query` there are.
fn references(query: &ID3D11Asynchronous) -> u32 {
    // SAFETY: `query` is alive; one AddRef and one Release leave the count
    // as it was, and Release returns it.
    unsafe {
        let raw = Interface::as_raw(query);
        let vtable = Interface::vtable(query);
        (vtable.base__.base__.AddRef)(raw);
        (vtable.base__.base__.Release)(raw)
    }
}

// --- Scenes --- //

fn sp(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
    Bounds {
        origin: point(ScaledPixels(x), ScaledPixels(y)),
        size: size(ScaledPixels(w), ScaledPixels(h)),
    }
}

fn everywhere() -> ContentMask<ScaledPixels> {
    ContentMask {
        bounds: sp(-10_000., -10_000., 20_000., 20_000.),
    }
}

fn quad(bounds: Bounds<ScaledPixels>, color: u32) -> Quad {
    Quad {
        bounds,
        content_mask: everywhere(),
        background: Hsla::from(rgba(color)).into(),
        ..Default::default()
    }
}

/// A 16 by 16 glyph in the atlas's monochrome texture.
fn glyph_tile(atlas: &DirectXAtlas) -> AtlasTile {
    let key = AtlasKey::Glyph(RenderGlyphParams {
        font_id: FontId(9_999),
        glyph_id: GlyphId(1),
        font_size: px(12.),
        subpixel_variant: point(0, 0),
        scale_factor: 1.,
        is_emoji: false,
        subpixel_rendering: false,
        dilation: 0,
    });
    let bytes: Vec<u8> = (0..16 * 16).map(|i| ((i * 37) % 256) as u8).collect();
    atlas
        .get_or_insert_with(key, &mut || {
            Ok(Some((
                size(DevicePixels(16), DevicePixels(16)),
                Cow::Owned(bytes.clone()),
            )))
        })
        .expect("glyph uploaded")
        .expect("glyph tile")
}

/// A 20 by 20 picture in the atlas's polychrome texture.
fn image_tile(atlas: &DirectXAtlas) -> AtlasTile {
    let key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(9_999),
        frame_index: 0,
    });
    let bytes: Vec<u8> = (0..20 * 20)
        .flat_map(|i: u32| [(i * 7 % 256) as u8, (i * 13 % 256) as u8, 90, 255])
        .collect();
    atlas
        .get_or_insert_with(key, &mut || {
            Ok(Some((
                size(DevicePixels(20), DevicePixels(20)),
                Cow::Owned(bytes.clone()),
            )))
        })
        .expect("picture uploaded")
        .expect("picture tile")
}

fn glyph(bounds: Bounds<ScaledPixels>, tile: AtlasTile) -> MonochromeSprite {
    MonochromeSprite {
        order: 0,
        animation: Default::default(),
        tile,
        bounds,
        content_mask: everywhere(),
        color: Hsla::from(rgba(0xffffffff)),
        transformation: TransformationMatrix::unit(),
    }
}

fn picture(bounds: Bounds<ScaledPixels>, tile: AtlasTile) -> PolychromeSprite {
    PolychromeSprite {
        order: 0,
        pad: 0,
        tile,
        grayscale: false.into(),
        opacity: 1.,
        bounds,
        content_mask: everywhere(),
        corner_radii: Corners::default(),
    }
}

/// A window's frame: a background (shapes), a large glyph (text) and a
/// large picture (pictures) over it, each big enough to take the GPU a
/// while, even WARP.
fn mixed(atlas: &DirectXAtlas) -> Scene {
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., WIDTH as f32, HEIGHT as f32), 0x202833ff));
    scene.insert_primitive(glyph(sp(8., 8., 240., 240.), glyph_tile(atlas)));
    scene.insert_primitive(picture(sp(16., 16., 224., 224.), image_tile(atlas)));
    scene.finish();
    scene
}

/// Glass over stripes, as an element with glass paints it.
fn with_glass() -> Scene {
    let mut scene = Scene::default();
    for index in 0..16 {
        let colors = [0xe11d48ff, 0x2563ebff, 0x16a34aff, 0xf59e0bff];
        scene.insert_primitive(quad(
            sp(index as f32 * 16., 0., 16., HEIGHT as f32),
            colors[index % 4],
        ));
    }
    let glass = Glass {
        blur: px(8.),
        saturation: 1.,
        brightness: 1.,
        max_lightness: 1.,
        refraction: 0.,
        refraction_width: px(0.),
        rim: 0.,
        backdrop_area: false,
    };
    let [capture, composite] = gpui::glass_sprites(
        &glass,
        sp(32., 64., 192., 96.),
        everywhere(),
        Corners::all(ScaledPixels(16.)),
        1.,
        false,
    )
    .expect("visible glass");
    scene.insert_primitive(capture);
    scene.insert_primitive(composite);
    scene.finish();
    scene
}

/// Quads and glyphs taking turns, each over the last, `turns` times.
fn alternating(atlas: &DirectXAtlas, turns: usize) -> Scene {
    let tile = glyph_tile(atlas);
    let mut scene = Scene::default();
    for turn in 0..turns {
        let at = turn as f32;
        scene.insert_primitive(quad(sp(at, at, 128., 128.), 0x334455ff));
        scene.insert_primitive(glyph(sp(at, at, 128., 128.), tile));
    }
    scene.finish();
    scene
}

// --- Without a device --- //

fn clock(frequency: u64, disjoint: bool) -> Read<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT> {
    Read::Ready(D3D11_QUERY_DATA_TIMESTAMP_DISJOINT {
        Frequency: frequency,
        Disjoint: disjoint.into(),
    })
}

/// A frame read whole is its spans, each counted to its kind at the clock's
/// frequency.
#[test]
fn a_frame_read_is_its_spans_by_kind() {
    let stamps = [100u64, 1_100, 1_600, 4_600, 4_700];
    let kinds = [Kind::Shapes, Kind::Text, Kind::Shapes, Kind::Other];
    let Read::Ready(read) = passes(clock(1_000_000, false), &kinds, |index| {
        Read::Ready(stamps[index])
    }) else {
        panic!("read");
    };
    assert_eq!(read.shapes, Duration::from_micros(4_000));
    assert_eq!(read.text, Duration::from_micros(500));
    assert_eq!(read.other, Duration::from_micros(100));
    assert_eq!(read.total(), Duration::from_micros(4_600));
}

/// A frame the GPU has not finished (its clock or any of its timestamps not
/// ready) reads as not ready, to be read again, and one whose reading failed
/// as failed, to be dropped: never as nothing.
#[test]
fn a_frame_not_ready_is_never_read_as_nothing() {
    let kinds = [Kind::Shapes, Kind::Text];
    let ready = |index: usize| Read::Ready(100 * index as u64);
    assert!(matches!(
        passes(Read::NotReady, &kinds, ready),
        Read::NotReady
    ));
    assert!(matches!(passes(Read::Failed, &kinds, ready), Read::Failed));
    for missing in 0..=kinds.len() {
        for reading in [Read::NotReady, Read::Failed] {
            let read = passes(clock(1_000, false), &kinds, |index| {
                if index == missing {
                    reading
                } else {
                    ready(index)
                }
            });
            let same = matches!(
                (read, reading),
                (Read::NotReady, Read::NotReady) | (Read::Failed, Read::Failed)
            );
            assert!(same, "timestamp {missing} {reading:?}: {read:?}");
        }
    }
    assert!(matches!(
        passes(clock(1_000, false), &kinds, ready),
        Read::Ready(_)
    ));
}

/// A frame whose clock changed during it (disjoint), whose clock gives no
/// frequency, or whose timestamps go back fails, and is dropped.
#[test]
fn a_disjoint_frame_is_dropped() {
    let kinds = [Kind::Pictures];
    let ready = |index: usize| Read::Ready(10 + 10 * index as u64);
    assert!(matches!(
        passes(clock(1_000, true), &kinds, ready),
        Read::Failed
    ));
    assert!(matches!(
        passes(clock(0, false), &kinds, ready),
        Read::Failed
    ));
    let back = |index: usize| Read::Ready(100 - 10 * index as u64);
    assert!(matches!(
        passes(clock(1_000, false), &kinds, back),
        Read::Failed
    ));
}

/// The present guard's call is its two marks' difference, raw: the time on
/// the clock and the thread's cycles between them. A call whose cycles
/// could not be read on either side, or went back, is no call (never one
/// all waiting); a clock that went back reads as no time.
#[test]
fn a_present_call_is_the_clock_and_the_cycles_between_its_marks() {
    let start = Instant::now();
    let mark = |micros: u64, cycles: Option<u64>| Mark {
        at: start + Duration::from_micros(micros),
        cycles,
    };
    let call = |micros: u64, cycles: u64| PresentCall {
        time: Duration::from_micros(micros),
        cycles,
    };
    // 2 ms, of which the thread ran 6 000 cycles.
    assert_eq!(
        call_between(mark(100, Some(1_000)), mark(2_100, Some(7_000))),
        Some(call(2_000, 6_000))
    );
    // A call that ran all the way through, or not at all: as read.
    assert_eq!(
        call_between(mark(0, Some(5)), mark(10, Some(5))),
        Some(call(10, 0))
    );
    assert_eq!(call_between(mark(0, None), mark(10, Some(5))), None);
    assert_eq!(call_between(mark(0, Some(5)), mark(10, None)), None);
    assert_eq!(call_between(mark(0, Some(9)), mark(10, Some(5))), None);
    assert_eq!(
        call_between(mark(10, Some(5)), mark(0, Some(9))),
        Some(call(0, 4))
    );
}

/// The guard's marks read the thread's cycles as it runs: a thread spinning
/// between them until it has run a million cycles of its own reads at least
/// those, and never more than the time stamp counter moved around them,
/// since the clock's stretch holds the cycles'. The spin is bounded by the
/// thread's own cycles, not by the clock: tests and builds run side by
/// side, and the thread may wait for a processor any time in it, which
/// holds back the cycles and not the clock, so no bound here is a share of
/// the time.
#[test]
fn the_present_guards_marks_count_the_threads_cycles_while_it_runs() {
    const RUN: u64 = 1_000_000;
    #[cfg(target_arch = "x86_64")]
    let tsc_before = unsafe { core::arch::x86_64::_rdtsc() };
    let before = Mark::before();
    let started_at = Instant::now();
    let from = before.cycles.expect("the thread's cycles");
    loop {
        let ran = thread_cycles()
            .expect("the thread's cycles")
            .saturating_sub(from);
        if ran >= RUN {
            break;
        }
        // A reading that never moves fails here, not by hanging the run.
        assert!(
            started_at.elapsed() < Duration::from_secs(30),
            "the thread's cycles stopped at {ran}"
        );
        std::hint::spin_loop();
    }
    let after = Mark::after();
    #[cfg(target_arch = "x86_64")]
    let tsc_after = unsafe { core::arch::x86_64::_rdtsc() };
    let call = call_between(before, after).expect("the thread's cycles");
    assert!(call.cycles >= RUN, "{call:?}");
    assert!(call.time > Duration::ZERO, "{call:?}");
    #[cfg(target_arch = "x86_64")]
    {
        let ticks = tsc_after - tsc_before;
        assert!(call.cycles <= ticks, "{call:?} in {ticks} ticks");
    }
}

/// The open frame is known by the address of its renderer's atlas, which is
/// the key gpui finds a window's GPU numbers by.
#[test]
fn a_frame_is_known_by_its_windows_atlas_key() {
    let Some((device, context)) = create_device(None, D3D_DRIVER_TYPE_WARP) else {
        eprintln!("skipped: no WARP device");
        return;
    };
    let atlas = Arc::new(DirectXAtlas::new(&device, &context));
    let window: Arc<dyn PlatformAtlas> = atlas.clone();
    assert_eq!(super::owner(&atlas), gpui::bisim_monitor::atlas_key(&atlas));
    assert_eq!(
        super::owner(&atlas),
        gpui::bisim_monitor::atlas_key(&window)
    );
}

// --- On devices --- //

/// A frame is read three frames after its present, with the time of its
/// shapes, its text and its pictures; nothing is read before, nothing is
/// dropped, and the opaque pre-pass opens the frame as shapes.
#[test]
fn a_frame_is_read_three_frames_after_its_present() {
    let monitor = monitor();
    monitor.set(true);
    for mut harness in harnesses() {
        let name = harness.name.clone();
        let scene = mixed(&harness.atlas);
        harness.draw(&scene);
        let kinds = harness.open_kinds();
        assert_eq!(kinds, [Kind::Shapes, Kind::Text, Kind::Pictures], "{name}");
        assert_eq!(open_owner(), Some(super::owner(&harness.atlas)), "{name}");
        let first = harness.present();
        harness.finish();
        assert!(nothing_open(), "{name}");
        assert_eq!(first.frame, None, "{name}");
        let (before, frame) = harness.present_until_read(&scene);
        assert_eq!(before.len(), 2, "{name}: read after three more presents");
        for report in [&first].into_iter().chain(&before) {
            assert_eq!(report.dropped, 0, "{name}");
        }
        eprintln!("{name}: {frame:?}");
        assert!(frame.shapes > Duration::ZERO, "{name}: {frame:?}");
        assert!(frame.text > Duration::ZERO, "{name}: {frame:?}");
        assert!(frame.pictures > Duration::ZERO, "{name}: {frame:?}");
        assert_eq!(frame.scroll_layers, Duration::ZERO, "{name}");
        assert_eq!(frame.glass(), Duration::ZERO, "{name}");
        assert_eq!(frame.other, Duration::ZERO, "{name}");
        // Every frame after is read in turn.
        for _ in 0..3 {
            harness.draw(&scene);
            let report = harness.present();
            harness.finish();
            assert!(
                report
                    .frame
                    .is_some_and(|frame| frame.total() > Duration::ZERO)
            );
            assert_eq!(report.dropped, 0, "{name}");
        }
        assert!(nothing_open(), "{name}");
    }
}

/// A frame the GPU has not finished when it is due (here, read before it was
/// even handed to the GPU) is not dropped, never read as nothing: it stays in
/// its slot and is read as the next frame begins there, once the present it
/// was due at has returned (here, a flush and a wait for the GPU, as the swap
/// chain's present waits for the oldest of three frames queued), and is
/// reported at that frame's present. So the frames left out are not the
/// slowest. A driver that hands work over by itself (Intel's) may have
/// finished it already: then it is read when due. At least one device
/// (WARP, NVIDIA's) shows the frame not ready.
#[test]
fn a_frame_the_gpu_has_not_finished_when_due_is_read_as_the_next_frame_begins() {
    let monitor = monitor();
    monitor.set(true);
    let mut not_ready = Vec::new();
    let harnesses = harnesses();
    let any = !harnesses.is_empty();
    for mut harness in harnesses {
        let name = harness.name.clone();
        let scene = mixed(&harness.atlas);
        harness.draw(&scene);
        let presented = harness.timer().ring.as_ref().expect("a ring").next;
        let report = harness.present_unflushed();
        assert_eq!(report.frame, None, "{name}");
        let ring = harness.frame.bisim_monitor.ring.as_mut().expect("a ring");
        // Due now, as if three frames had passed: the next frame takes its
        // slot.
        ring.next = presented;
        let due = ring.read_next();
        let pending = ring.slots[presented].presented;
        if pending {
            assert_eq!(due, None, "{name}");
            assert_eq!(ring.dropped, 0, "{name}: not dropped");
            not_ready.push(name.clone());
        } else {
            eprintln!("{name}: the frame was finished at once");
            match due {
                Some(frame) => assert!(frame.total() > Duration::ZERO, "{name}: {frame:?}"),
                None => assert_eq!(ring.dropped, 1, "{name}"),
            }
        }
        let dropped = ring.dropped;
        // The present returns.
        unsafe { harness.context.Flush() };
        harness.finish();
        harness.draw(&scene);
        let ring = harness.timer().ring.as_ref().expect("a ring");
        assert_eq!(ring.late.is_some(), pending, "{name}");
        assert!(!ring.slots[presented].presented, "{name}: the slot is free");
        let report = harness.present();
        harness.finish();
        assert_eq!(report.dropped, dropped, "{name}");
        if pending {
            let late = report.late.expect("read late, reported");
            assert!(late.total() > Duration::ZERO, "{name}: {late:?}");
            assert!(late.shapes > Duration::ZERO, "{name}: {late:?}");
        } else {
            assert_eq!(report.late, None, "{name}");
        }

        // Due again and still not finished as the next frame begins (no
        // flush between): dropped then, unless the driver handed it over.
        harness.draw(&scene);
        let presented = harness.timer().ring.as_ref().expect("a ring").next;
        harness.present_unflushed();
        let ring = harness.frame.bisim_monitor.ring.as_mut().expect("a ring");
        ring.next = presented;
        let due = ring.read_next();
        if ring.slots[presented].presented {
            harness.draw(&scene);
            let ring = harness.timer().ring.as_ref().expect("a ring");
            assert_ne!(ring.late.is_some(), ring.dropped == 1, "{name}");
        } else {
            assert!(due.is_some() || ring.dropped == 1, "{name}");
        }
        unsafe { harness.context.Flush() };
        harness.present();
        harness.finish();
    }
    eprintln!("not ready when due on: {not_ready:?}");
    assert!(!any || !not_ready.is_empty());
}

/// A frame takes at most 33 queries, its disjoint query and 32 timestamps:
/// past its last timestamp but one, the rest of the frame is other, and the
/// ring of four frames makes no more than four times as many.
#[test]
fn a_frame_takes_at_most_33_queries() {
    let monitor = monitor();
    monitor.set(true);
    for mut harness in harnesses() {
        let name = harness.name.clone();
        let scene = alternating(&harness.atlas, 40);
        harness.draw(&scene);
        assert_eq!(harness.queries(), 1 + STAMPS - 1, "{name}");
        let kinds = harness.open_kinds();
        assert_eq!(kinds.len(), STAMPS - 1, "{name}");
        assert_eq!(kinds[STAMPS - 2], Kind::Other, "{name}");
        assert!(!kinds[..STAMPS - 2].contains(&Kind::Other), "{name}");
        harness.present();
        assert_eq!(
            harness.queries(),
            1 + STAMPS,
            "{name}: with its closing timestamp"
        );
        let (_, frame) = harness.present_until_read(&scene);
        assert!(frame.other > Duration::ZERO, "{name}: {frame:?}");
        for _ in 0..4 {
            harness.draw(&scene);
            harness.present();
            harness.finish();
        }
        assert_eq!(harness.queries(), 4 * (1 + STAMPS), "{name}");
    }
}

/// Off, drawing and presenting make no ring and no query; turned off, the
/// next present drops every query, and ends a frame left open.
#[test]
fn off_makes_no_queries_and_turning_off_frees_them() {
    let monitor = monitor();
    for mut harness in harnesses() {
        let name = harness.name.clone();
        let scene = mixed(&harness.atlas);
        for _ in 0..3 {
            harness.draw(&scene);
            harness.frame.bisim_monitor.off();
            harness.finish();
        }
        assert!(harness.timer().ring.is_none(), "{name}");
        assert!(nothing_open(), "{name}");

        monitor.set(true);
        for _ in 0..3 {
            harness.draw(&scene);
            harness.present();
            harness.finish();
        }
        let ring = harness.timer().ring.as_ref().expect("a ring");
        let held = ring.slots[0].stamps[0].clone();
        assert!(references(&held) >= 2, "{name}");
        harness.draw(&scene);
        assert!(!nothing_open(), "{name}");

        // Off, the frame open is ended and every query dropped at the next
        // present; drawing meanwhile notes nothing.
        let queries = harness.queries();
        monitor.set(false);
        harness.draw(&scene);
        assert_eq!(harness.queries(), queries, "{name}");
        harness.frame.bisim_monitor.off();
        assert!(harness.timer().ring.is_none(), "{name}");
        assert!(nothing_open(), "{name}");
        assert_eq!(references(&held), 1, "{name}: only the test holds it");
        harness.finish();
    }
}

/// The same renderer on another device (a lost one replaced) makes its ring
/// again there, ends its open frame and counts its frames in flight dropped,
/// and its frames are read on the new device as before.
#[test]
fn a_new_device_makes_the_ring_again() {
    let monitor = monitor();
    monitor.set(true);
    let warp = || {
        let (device, context) = create_device(None, D3D_DRIVER_TYPE_WARP)?;
        Harness::with("WARP", device, context)
    };
    let (Some(mut first), Some(mut second)) = (warp(), warp()) else {
        eprintln!("skipped: no WARP device");
        return;
    };
    assert!(first.device != second.device);
    let name = "two WARP devices";
    let scene = mixed(&first.atlas);
    for _ in 0..2 {
        first.draw(&scene);
        first.present();
        first.finish();
    }
    first.draw(&scene);
    assert!(!nothing_open(), "{name}");
    // The timer goes to the other device, as the renderer's does when its
    // device is replaced.
    second.frame.bisim_monitor = std::mem::take(&mut first.frame.bisim_monitor);
    let scene = mixed(&second.atlas);
    second.draw(&scene);
    let ring = second.timer().ring.as_ref().expect("a ring");
    assert!(ring.device == second.device, "{name}");
    assert_eq!(
        ring.queries,
        1 + second.open_kinds().len(),
        "{name}: a new ring"
    );
    assert_eq!(open_owner(), Some(super::owner(&second.atlas)), "{name}");
    let report = second.present();
    second.finish();
    assert_eq!(report.dropped, 3, "{name}: two presented, one open");
    assert_eq!(report.frame, None, "{name}");
    let (before, frame) = second.present_until_read(&scene);
    assert_eq!(before.len(), 2, "{name}");
    assert!(frame.total() > Duration::ZERO, "{name}");
    assert!(nothing_open(), "{name}");
}

/// A frame drawn and never presented (as `render_to_image` draws) is ended
/// by the next frame another window draws on the same device, and its owner
/// drops it; nothing is left open.
#[test]
fn a_frame_never_presented_is_ended_by_another_windows_frame() {
    let monitor = monitor();
    monitor.set(true);
    for mut first in harnesses() {
        let name = first.name.clone();
        let Some(mut second) = first.beside() else {
            continue;
        };
        let first_scene = mixed(&first.atlas);
        let second_scene = mixed(&second.atlas);
        first.draw(&first_scene);
        assert_eq!(open_owner(), Some(super::owner(&first.atlas)), "{name}");
        second.draw(&second_scene);
        assert_eq!(open_owner(), Some(super::owner(&second.atlas)), "{name}");
        let report = second.present();
        assert!(nothing_open(), "{name}");
        assert_eq!(report.dropped, 0, "{name}");
        let report = first.present();
        assert!(nothing_open(), "{name}");
        assert_eq!(report.dropped, 1, "{name}: its frame was ended");
        assert_eq!(report.frame, None, "{name}");
        first.finish();
        // Both go on as before.
        let (before, _) = first.present_until_read(&first_scene);
        assert_eq!(before.len(), 3, "{name}: the dropped frame took no slot");
        let (_, frame) = second.present_until_read(&second_scene);
        assert!(frame.total() > Duration::ZERO, "{name}");
        assert!(nothing_open(), "{name}");
    }
}

/// Glass is timed in its three passes, which our glass code marks.
#[test]
fn glass_is_timed_in_its_three_passes() {
    let monitor = monitor();
    monitor.set(true);
    for mut harness in harnesses() {
        let name = harness.name.clone();
        let scene = with_glass();
        harness.draw(&scene);
        let kinds = harness.open_kinds();
        assert_eq!(
            kinds,
            [
                Kind::Shapes,
                Kind::GlassCapture,
                Kind::GlassBlur,
                Kind::GlassComposite
            ],
            "{name}"
        );
        harness.present();
        harness.finish();
        let (_, frame) = harness.present_until_read(&scene);
        eprintln!("{name}: {frame:?}");
        assert!(frame.glass() > Duration::ZERO, "{name}: {frame:?}");
    }
}

/// The memory is counted at the first present, and at most once a second
/// after: a glyph and a picture drawn give the atlas's textures their
/// bytes, glass its textures', and an offscreen frame has no surfaces.
#[test]
fn the_census_counts_the_atlas_and_glass_after_they_draw() {
    let monitor = monitor();
    monitor.set(true);
    for mut harness in harnesses() {
        let name = harness.name.clone();
        harness.draw(&mixed(&harness.atlas));
        harness.draw(&with_glass());
        let report = harness.present();
        harness.finish();
        let memory = report.memory.expect("counted at the first present");
        eprintln!("{name}: {memory:?}");
        // The atlas's first textures: 1024 by 1024, 1 byte a texel for
        // glyphs and 4 for pictures.
        assert_eq!(memory.text, 1024 * 1024, "{name}");
        assert_eq!(memory.pictures, 4 * 1024 * 1024, "{name}");
        assert!(memory.glass > 0, "{name}");
        assert_eq!(memory.scroll_layers, 0, "{name}");
        assert_eq!(memory.surfaces, 0, "{name}");
        assert_eq!(memory.total(), memory.text + memory.pictures + memory.glass);
        let report = harness.present();
        assert_eq!(report.memory, None, "{name}: not again within a second");
        let (luid, software) = super::adapter_of(harness.adapter.as_ref());
        assert_eq!(report.adapter_luid, luid, "{name}");
        assert_eq!(report.software, software, "{name}");
        assert_eq!(software, name == "WARP", "{name}");
    }
}

/// A window whose content is one scroll layer of one tile the whole
/// window's size, composited over a background, as a list scrolled by the
/// wheel draws.
fn layered() -> Scene {
    let key = LayerKey(7);
    let tile = TileCoord { x: 0, y: 0 };
    let mut content = Scene::default();
    for row in 0..8 {
        let colors = [0xf472b6ff, 0x60a5faff, 0xfbbf24ff, 0x34d399ff];
        content.insert_primitive(quad(
            sp(8., 8. + row as f32 * 30., 240., 24.),
            colors[row % 4],
        ));
    }
    content.finish();
    let layer = LayerFrame {
        key,
        generation: 1,
        background: rgba(0x336699ff),
        tile_size: WIDTH,
        content: Rc::new(content).into(),
        dirty_tiles: vec![tile],
    };
    let viewport = sp(0., 0., WIDTH as f32, HEIGHT as f32);
    let mut scene = Scene::default();
    scene.insert_primitive(quad(viewport, 0x336699ff));
    scene.push_layer(viewport);
    let bounds = layer.tile_bounds(tile);
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        pad: 0,
        grayscale: false.into(),
        opacity: 1.,
        bounds: sp(
            bounds.origin.x.0,
            bounds.origin.y.0,
            WIDTH as f32,
            HEIGHT as f32,
        ),
        content_mask: ContentMask { bounds: viewport },
        corner_radii: Corners::default(),
        tile: AtlasTile {
            texture_id: layer_tile_texture_id(key),
            tile_id: layer_tile_id(tile),
            padding: 0,
            bounds: Bounds {
                origin: point(DevicePixels(0), DevicePixels(0)),
                size: size(DevicePixels(WIDTH as i32), DevicePixels(HEIGHT as i32)),
            },
        },
    });
    scene.pop_layer();
    scene.layers.frames.push(layer);
    scene.finish();
    scene
}

/// A scroll layer is timed as its tile is rasterized and as it is
/// composited, the window's own shapes between, and its tile's bytes are
/// counted.
#[test]
fn scroll_layers_are_timed_and_their_tiles_counted() {
    let monitor = monitor();
    monitor.set(true);
    for mut harness in harnesses() {
        let name = harness.name.clone();
        let scene = layered();
        harness.draw(&scene);
        let kinds = harness.open_kinds();
        assert_eq!(
            kinds,
            [Kind::ScrollLayers, Kind::Shapes, Kind::ScrollLayers],
            "{name}"
        );
        let report = harness.present();
        harness.finish();
        let memory = report.memory.expect("counted at the first present");
        assert_eq!(
            memory.scroll_layers,
            crate::fast::layers::tile_cache::tile_bytes(WIDTH),
            "{name}"
        );
        // The next frame composites the tile it holds, rasterizing nothing.
        let (_, frame) = harness.present_until_read(&scene);
        eprintln!("{name}: {frame:?}");
        assert!(frame.scroll_layers > Duration::ZERO, "{name}: {frame:?}");
        assert!(frame.shapes > Duration::ZERO, "{name}: {frame:?}");
    }
}

/// A rounded clip group's content, drawn without the depth buffer, is not
/// a scroll layer's: its batches are timed by their own kinds.
#[gpui::test]
fn a_rounded_groups_content_is_not_a_scroll_layer(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext as _, IntoElement, ParentElement as _, Styled as _};

    struct View;
    impl gpui::Render for View {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            gpui::div().size_full().bg(gpui::white()).child(
                gpui::div()
                    .absolute()
                    .left(px(10.))
                    .top(px(10.))
                    .w(px(200.))
                    .h(px(120.))
                    .rounded(px(30.))
                    .overflow_hidden()
                    .bg(gpui::rgb(0x2563eb))
                    .child(gpui::div().w(px(100.)).h(px(60.)).bg(gpui::rgb(0xe11d48))),
            )
        }
    }
    let monitor = monitor();
    let mut harnesses = harnesses();
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| cx.new(|_| View))
            .unwrap()
    });
    window
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            let scene = window.painted_scene();
            let groups = scene
                .polychrome_sprites
                .iter()
                .filter(|sprite| {
                    crate::fast::rounded_clip::group(scene, sprite.tile.texture_id).is_some()
                })
                .count();
            assert_eq!(groups, 1, "the rounded container is a group");
            monitor.set(true);
            for harness in &mut harnesses {
                let name = harness.name.clone();
                harness.draw(scene);
                let kinds = harness.open_kinds();
                assert!(!kinds.contains(&Kind::ScrollLayers), "{name}: {kinds:?}");
                assert_eq!(kinds, [Kind::Shapes], "{name}");
                harness.present();
                harness.finish();
            }
        })
        .unwrap();
}
