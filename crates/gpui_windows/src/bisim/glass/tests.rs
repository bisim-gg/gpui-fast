//! Pixel tests of the glass material on Direct3D 11.
//!
//! [`Harness`] draws a scene as `DirectXRenderer::render` does a window's,
//! with the depth buffer and the opaque pre-pass (the path where glass can go
//! wrong that layer tiles and rounded clip content never take), into a
//! texture it reads back. It runs on a hardware device, or on WARP where
//! there is none; where neither can be created the tests skip. A picture's
//! edge in the atlas (`bisim::atlas_gutter`) is checked on it too.

use std::rc::Rc;
use std::slice;

use anyhow::{Context as _, Result};
use gpui::{
    AtlasTile, Bounds, BoxShadow, ContentMask, Corners, DevicePixels, Glass, Hsla, LayerFrame,
    LayerKey, PolychromeSprite, Quad, Rgba, ScaledPixels, Scene, Shadow, TileCoord, hsla,
    layer_tile_id, layer_tile_texture_id, point, px, rgba, size,
};
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN,
            D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_READ,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_MAP_READ,
            D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC,
            D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, D3D11_RASTERIZER_DESC,
            D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
            D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Asynchronous, ID3D11DepthStencilView,
            ID3D11Device, ID3D11DeviceContext, ID3D11Query, ID3D11RenderTargetView,
            ID3D11Texture2D,
        },
        Dxgi::{
            Common::DXGI_SAMPLE_DESC, CreateDXGIFactory1, DXGI_ADAPTER_FLAG,
            DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIFactory1,
        },
    },
};
use windows_core::Interface;

use crate::DirectXAtlas;
use crate::directx_renderer::{
    DirectXGlobalElements, DirectXRenderPipelines, GlobalParams, RENDER_TARGET_FORMAT,
    create_depth_stencil_texture_and_view,
};
use crate::fast::frame::{FrameState, Target, draw_scene, upload};

const TILE: u32 = 512;

struct Harness {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    atlas: DirectXAtlas,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    frame: FrameState,
}

impl Harness {
    /// A harness on a hardware device, or on WARP where there is none.
    fn new() -> Option<Harness> {
        [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP]
            .into_iter()
            .find_map(Harness::on)
    }

    fn on(driver: D3D_DRIVER_TYPE) -> Option<Harness> {
        let (device, context) = create_device(None, driver)?;
        Harness::with(device, context)
    }

    /// A harness on one adapter of the machine.
    fn on_adapter(adapter: &IDXGIAdapter) -> Option<Harness> {
        let (device, context) = create_device(Some(adapter), D3D_DRIVER_TYPE_UNKNOWN)?;
        Harness::with(device, context)
    }

    fn with(device: ID3D11Device, context: ID3D11DeviceContext) -> Option<Harness> {
        let pipelines = DirectXRenderPipelines::new(&device).ok()?;
        let globals = DirectXGlobalElements::new(&device).ok()?;
        set_rasterizer_state(&device, &context).ok()?;
        let atlas = DirectXAtlas::new(&device, &context);
        Some(Harness {
            device,
            context,
            atlas,
            globals,
            pipelines,
            frame: FrameState::default(),
        })
    }

    /// Draws `scene` into a `width` by `height` texture cleared to `clear`,
    /// as the renderer draws a window, and returns its pixels as RGBA bytes.
    fn render(&mut self, scene: &Scene, (width, height): (u32, u32), clear: Rgba) -> Vec<u8> {
        let texture = create_target_texture(&self.device, width, height).expect("target");
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(&texture, None, Some(&mut view))
                .expect("target view")
        };
        let (_depth, depth_view) =
            create_depth_stencil_texture_and_view(&self.device, width, height).expect("depth");
        self.rasterize_tiles(scene).expect("tiles");
        self.begin(&view, depth_view.as_ref(), scene, (width, height), clear)
            .expect("begin");
        self.draw(scene).expect("frame drawn");
        unsafe { self.context.OMSetRenderTargets(None, None) };
        read_back(&self.device, &self.context, &texture).expect("read back")
    }

    fn rasterize_tiles(&mut self, scene: &Scene) -> Result<()> {
        let target = Target {
            device: &self.device,
            device_context: &self.context,
            atlas: &self.atlas,
            globals: &self.globals,
            depth_scale: None,
        };
        crate::fast::layers::raster::rasterize(&target, &mut self.pipelines, &mut self.frame, scene)
    }

    /// What `DirectXRenderer::pre_draw` binds.
    fn begin(
        &mut self,
        view: &Option<ID3D11RenderTargetView>,
        depth: Option<&ID3D11DepthStencilView>,
        scene: &Scene,
        (width, height): (u32, u32),
        clear: Rgba,
    ) -> Result<()> {
        let font = crate::DirectXRenderer::get_font_info();
        let params = GlobalParams {
            gamma_ratios: font.gamma_ratios,
            viewport_size: [width as f32, height as f32],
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
            buffer.as_ref().context("globals")?,
            &[params],
        )?;
        let context = &self.context;
        unsafe {
            context.ClearRenderTargetView(
                view.as_ref().context("view")?,
                &[clear.r, clear.g, clear.b, clear.a],
            );
            if let Some(depth) = depth {
                context.ClearDepthStencilView(depth, D3D11_CLEAR_DEPTH.0, 0.0, 0);
            }
            context.OMSetRenderTargets(Some(slice::from_ref(view)), depth);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.,
                TopLeftY: 0.,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.,
                MaxDepth: 1.,
            }]));
            context.VSSetConstantBuffers(0, Some(slice::from_ref(&buffer)));
            context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params_buffer)));
            context.PSSetConstantBuffers(0, Some(slice::from_ref(&buffer)));
        }
        Ok(())
    }

    fn draw(&mut self, scene: &Scene) -> Result<()> {
        let target = Target {
            device: &self.device,
            device_context: &self.context,
            atlas: &self.atlas,
            globals: &self.globals,
            depth_scale: Some(gpui::quad_depth_scale(scene.quads.len())),
        };
        upload(&target, &mut self.pipelines, scene)?;
        draw_scene(&target, &mut self.pipelines, &mut self.frame, scene)
    }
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

fn set_rasterizer_state(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<()> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        MultisampleEnable: true.into(),
        ..Default::default()
    };
    let mut state = None;
    unsafe {
        device.CreateRasterizerState(&desc, Some(&mut state))?;
        context.RSSetState(state.as_ref());
    }
    Ok(())
}

fn create_target_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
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
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    texture.context("target texture")
}

fn read_back(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
) -> Result<Vec<u8>> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    let (width, height) = (desc.Width as usize, desc.Height as usize);
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        ..desc
    };
    let mut staging = None;
    unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
    let staging: ID3D11Texture2D = staging.context("staging")?;
    let mut pixels = vec![0u8; width * height * 4];
    unsafe {
        context.CopyResource(&staging, texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let source = mapped.pData as *const u8;
        for row in 0..height {
            std::ptr::copy_nonoverlapping(
                source.add(row * mapped.RowPitch as usize),
                pixels.as_mut_ptr().add(row * width * 4),
                width * 4,
            );
        }
        context.Unmap(&staging, 0);
    }
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(pixels)
}

// --- Scene helpers --- //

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

/// Plain glass: a blur only, so that its pixels are what is under it, blurred.
fn plain(blur: f32) -> Glass {
    Glass {
        blur: px(blur),
        saturation: 1.,
        brightness: 1.,
        max_lightness: 1.,
        refraction: 0.,
        refraction_width: px(0.),
        rim: 0.,
        backdrop_area: false,
    }
}

/// Paints glass over `bounds` into `scene`, as an element with `glass` does.
fn add_glass(scene: &mut Scene, glass: &Glass, bounds: Bounds<ScaledPixels>, radius: f32) {
    let [capture, composite] = gpui::glass_sprites(
        glass,
        bounds,
        everywhere(),
        Corners::all(ScaledPixels(radius)),
        1.,
        false,
    )
    .expect("visible glass");
    scene.insert_primitive(capture);
    scene.insert_primitive(composite);
}

/// Vertical stripes of four colours, `width` pixels each, over `bounds`.
fn add_stripes(scene: &mut Scene, bounds: Bounds<ScaledPixels>, width: f32) {
    let colors = [0xe11d48ff, 0x2563ebff, 0x16a34aff, 0xf59e0bff];
    let mut x = bounds.origin.x.0;
    let mut index = 0;
    while x < bounds.right().0 {
        let w = width.min(bounds.right().0 - x);
        scene.insert_primitive(quad(
            sp(x, bounds.origin.y.0, w, bounds.size.height.0),
            colors[index % 4],
        ));
        x += width;
        index += 1;
    }
}

fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

fn close(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

macro_rules! harness {
    () => {
        match Harness::new() {
            Some(harness) => harness,
            None => {
                eprintln!("skipped: no Direct3D 11 device");
                return;
            }
        }
    };
}

// --- The material --- //

/// Glass over one colour shows that colour, wherever its region is cut by
/// the target's edge (the backdrop is mirrored there, not read as black).
#[test]
fn glass_over_one_colour_is_that_colour() {
    let mut harness = harness!();
    let (width, height) = (257, 131);
    let color = 0x3a7bd5ff;
    for (bounds, radius) in [
        (sp(40., 30., 150., 60.), 12.),
        (sp(0., 0., 257., 48.), 0.),
        (sp(180., 70., 77., 61.), 30.),
    ] {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 257., 131.), color));
        add_glass(&mut scene, &plain(16.), bounds, radius);
        scene.finish();
        let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
        let expected = [0x3a, 0x7b, 0xd5, 0xff];
        for y in 0..height {
            for x in 0..width {
                let found = pixel(&pixels, width, x, y);
                assert!(
                    close(found, expected, 2),
                    "{bounds:?}: ({x}, {y}) is {found:?}, not {expected:?}"
                );
            }
        }
    }
}

/// A glass header just under a lime title bar, in a window whose content
/// under the bar is its backdrop area: no lime reaches it. Without the area
/// its blur, three sigmas tall, reads the bar.
#[test]
fn glass_under_a_title_bar_reads_nothing_of_it() {
    let mut harness = harness!();
    let (width, height) = (240, 160);
    let lime = 0xc6f432ff;
    let ground = 0x202024ff;
    let header = sp(0., 32., 240., 48.);
    let content = sp(0., 32., 240., 128.);
    let render = |harness: &mut Harness, backdrop: Option<Bounds<ScaledPixels>>| {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 240., 32.), lime));
        scene.insert_primitive(quad(content, ground));
        let [capture, composite] = gpui::glass_sprites_in(
            &plain(18.),
            header,
            everywhere(),
            backdrop,
            Corners::default(),
            1.,
            false,
        )
        .expect("visible glass");
        scene.insert_primitive(capture);
        scene.insert_primitive(composite);
        scene.finish();
        harness.render(&scene, (width, height), rgba(0x000000ff))
    };
    // The greenest the header's top rows get: green over the mean of red
    // and blue.
    let glow = |pixels: &[u8]| {
        (32..40)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let [r, g, b, _] = pixel(pixels, width, x, y);
                g as i32 - (r as i32 + b as i32) / 2
            })
            .max()
            .unwrap()
    };
    let unbounded = render(&mut harness, None);
    assert!(
        glow(&unbounded) > 20,
        "the bar shows without the area: {}",
        glow(&unbounded)
    );
    let bounded = render(&mut harness, Some(content));
    assert!(
        glow(&bounded) <= 4,
        "lime in the header: {}",
        glow(&bounded)
    );
    let expected = [0x20, 0x20, 0x24, 0xff];
    for (x, y) in [(10, 32), (120, 33), (230, 40), (120, 79)] {
        let found = pixel(&bounded, width, x, y);
        assert!(close(found, expected, 2), "({x}, {y}) is {found:?}");
    }
}

/// The Oklab lightness of an sRGB pixel.
fn oklab_lightness([r, g, b, _]: [u8; 4]) -> f32 {
    let linear = |v: u8| {
        let v = v as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(r), linear(g), linear(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s
}

/// A ceiling brings white down to it, and leaves a colour darker than its
/// knee as it was: dark glass stays dark over a white picture without
/// greying what is already dark.
#[test]
fn a_lightness_ceiling_darkens_white_and_leaves_dark_alone() {
    let mut harness = harness!();
    let (width, height) = (160, 80);
    let glass = Glass {
        max_lightness: 0.4,
        ..plain(6.)
    };
    for (color, low, high) in [
        (0xffffffff_u32, 0.36, 0.405),
        // Oklab lightness 0.22, under the knee (0.24): left alone.
        (0x1a1a1aff, 0.205, 0.23),
    ] {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 160., 80.), color));
        add_glass(&mut scene, &glass, sp(20., 10., 120., 60.), 8.);
        scene.finish();
        let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
        let inside = oklab_lightness(pixel(&pixels, width, 80, 40));
        assert!(
            (low..=high).contains(&inside),
            "{color:08x}: lightness {inside} under the ceiling, not in {low}..{high}"
        );
        let outside = pixel(&pixels, width, 5, 5);
        let [r, g, b, a] = color.to_be_bytes();
        assert!(
            close(outside, [r, g, b, a], 1),
            "outside the glass: {outside:?}"
        );
    }
}

/// A sharp edge under glass comes out a smooth ramp (blurred in linear
/// light), and stays sharp outside the glass.
#[test]
fn glass_blurs_an_edge_into_a_smooth_ramp() {
    let mut harness = harness!();
    let (width, height) = (320, 120);
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 160., 120.), 0x000000ff));
    scene.insert_primitive(quad(sp(160., 0., 160., 120.), 0xffffffff));
    add_glass(&mut scene, &plain(12.), sp(40., 40., 240., 40.), 0.);
    scene.finish();
    let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
    let row: Vec<u8> = (40..280).map(|x| pixel(&pixels, width, x, 60)[1]).collect();
    for pair in row.windows(2) {
        assert!(
            pair[1] as u16 + 1 >= pair[0] as u16,
            "the ramp only rises: {row:?}"
        );
    }
    let at = |x: u32| pixel(&pixels, width, x, 60)[1];
    assert!(at(160 - 40) < 8 && at(160 + 40) > 247, "{row:?}");
    // Half the light at the edge is 0.5 in linear light: 188 in sRGB.
    assert!((175..=200).contains(&at(160)), "edge {}", at(160));
    // Outside the glass the edge is as it was.
    assert_eq!(pixel(&pixels, width, 159, 20)[1], 0);
    assert_eq!(pixel(&pixels, width, 160, 20)[1], 255);
}

/// An opaque rectangle painted after the glass, over it (a menu's divider,
/// a button), is drawn after the glass reads its backdrop: the glass around
/// it is the same as without it. The opaque pre-pass would draw it before.
#[test]
fn an_opaque_rectangle_painted_after_glass_stays_out_of_it() {
    let mut harness = harness!();
    let (width, height) = (300, 200);
    let glass_bounds = sp(30., 30., 240., 140.);
    let scene = |over: bool| {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 300., 200.), 0x202020ff));
        add_stripes(&mut scene, sp(0., 0., 300., 200.), 12.);
        add_glass(&mut scene, &plain(10.), glass_bounds, 16.);
        if over {
            scene.insert_primitive(quad(sp(120., 80., 60., 40.), 0xffffffff));
        }
        scene.finish();
        scene
    };
    let without = harness.render(&scene(false), (width, height), rgba(0x000000ff));
    let with = harness.render(&scene(true), (width, height), rgba(0x000000ff));
    for y in 0..height {
        for x in 0..width {
            let inside_quad = (120..180).contains(&x) && (80..120).contains(&y);
            if !inside_quad {
                assert_eq!(
                    pixel(&with, width, x, y),
                    pixel(&without, width, x, y),
                    "({x}, {y}) changed"
                );
            } else {
                assert_eq!(pixel(&with, width, x, y), [255, 255, 255, 255]);
            }
        }
    }
}

/// Overdraw culling (on by default in the harness's frame state) does not
/// cull what a glass reads: a quad hidden by an opaque rectangle painted
/// over the glass still shows in the glass around that rectangle.
#[test]
fn overdraw_culling_keeps_what_glass_reads() {
    let mut harness = harness!();
    let (width, height) = (300, 220);
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 300., 220.), 0x101010ff));
    scene.insert_primitive(quad(sp(110., 70., 80., 80.), 0xff2020ff));
    add_glass(&mut scene, &plain(10.), sp(20., 20., 260., 180.), 16.);
    scene.insert_primitive(quad(sp(100., 60., 100., 100.), 0x2050ffff));
    scene.finish();
    harness.frame.skip_occlusion = false;
    let culled = harness.render(&scene, (width, height), rgba(0x000000ff));
    harness.frame.skip_occlusion = true;
    let whole = harness.render(&scene, (width, height), rgba(0x000000ff));
    assert_eq!(culled, whole);
    // The red quad shows in the glass beside the blue one.
    let beside = pixel(&culled, width, 96, 110);
    assert!(beside[0] > beside[2] / 2, "{beside:?}");
}

/// Glass over a scroll layer's composited tiles reads them as it reads the
/// same content drawn directly.
#[test]
fn glass_over_layer_tiles_equals_glass_over_direct_drawing() {
    let mut harness = harness!();
    let (width, height) = (700, 500);
    let viewport = sp(0., 0., 700., 500.);
    let translation = (0., -173.);
    let content = |offset: (f32, f32)| {
        let mut scene = Scene::default();
        for row in 0..12 {
            let y = 20. + row as f32 * 90. + offset.1;
            let colors = [0xf472b6ff, 0x60a5faff, 0xfbbf24ff, 0x34d399ff];
            scene.insert_primitive(quad(sp(20. + offset.0, y, 40., 40.), colors[row % 4]));
            add_stripes(&mut scene, sp(80. + offset.0, y, 420., 60.), 14.);
        }
        scene
    };
    let glass = Glass {
        refraction: 0.4,
        rim: 0.6,
        saturation: 1.8,
        ..plain(14.)
    };
    let header = sp(0., 0., 700., 64.);
    let composer = sp(16., 420., 668., 56.);

    let mut direct = Scene::default();
    direct.insert_primitive(quad(viewport, 0x336699ff));
    let moved = content(translation);
    for quad in &moved.quads {
        direct.insert_primitive(*quad);
    }
    add_glass(&mut direct, &glass, header, 0.);
    add_glass(&mut direct, &glass, composer, 28.);
    direct.finish();
    let expected = harness.render(&direct, (width, height), rgba(0x000000ff));

    let key = LayerKey(7);
    let tiles: Vec<TileCoord> = (0..2)
        .flat_map(|x| (0..3).map(move |y| TileCoord { x, y }))
        .collect();
    let mut layer_content = content((0., 0.));
    layer_content.finish();
    let layer = LayerFrame {
        key,
        generation: 1,
        background: rgba(0x336699ff),
        tile_size: TILE,
        content: Rc::new(layer_content).into(),
        dirty_tiles: tiles.clone(),
    };
    let mut composited = Scene::default();
    composited.insert_primitive(quad(viewport, 0x336699ff));
    composited.push_layer(viewport);
    for &tile in &tiles {
        let bounds = layer.tile_bounds(tile);
        composited.insert_primitive(PolychromeSprite {
            order: 0,
            pad: 0,
            grayscale: false.into(),
            opacity: 1.,
            bounds: sp(
                bounds.origin.x.0 + translation.0,
                bounds.origin.y.0 + translation.1,
                TILE as f32,
                TILE as f32,
            ),
            content_mask: ContentMask { bounds: viewport },
            corner_radii: Corners::default(),
            tile: AtlasTile {
                texture_id: layer_tile_texture_id(key),
                tile_id: layer_tile_id(tile),
                padding: 0,
                bounds: Bounds {
                    origin: point(DevicePixels(0), DevicePixels(0)),
                    size: size(DevicePixels(TILE as i32), DevicePixels(TILE as i32)),
                },
            },
        });
    }
    composited.pop_layer();
    add_glass(&mut composited, &glass, header, 0.);
    add_glass(&mut composited, &glass, composer, 28.);
    composited.layers.frames.push(layer);
    composited.finish();
    let actual = harness.render(&composited, (width, height), rgba(0x000000ff));
    let differ = actual
        .chunks_exact(4)
        .zip(expected.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differ, 0, "{differ} pixels differ");
}

/// A glass element's own drop shadow is not under its glass: painted after
/// the glass reads its backdrop, and replaced inside its bounds by the
/// material. Glass over white with a dark shadow stays white.
#[test]
fn a_glass_element_is_not_greyed_by_its_own_shadow() {
    let mut harness = harness!();
    let (width, height) = (240, 200);
    let bounds = sp(40., 40., 160., 100.);
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 240., 200.), 0xffffffff));
    let [capture, composite] = gpui::glass_sprites(
        &plain(12.),
        bounds,
        everywhere(),
        Corners::all(ScaledPixels(16.)),
        1.,
        false,
    )
    .unwrap();
    scene.insert_primitive(capture);
    // As `Window::paint_drop_shadows` paints a BoxShadow of the element.
    let shadow = BoxShadow {
        color: hsla(0., 0., 0., 0.5),
        offset: point(px(0.), px(8.)),
        blur_radius: px(16.),
        spread_radius: px(0.),
        inset: false,
    };
    let blur = shadow.blur_radius.scale(1.);
    let shape = sp(40., 48., 160., 100.);
    scene.insert_primitive(Shadow {
        order: 0,
        blur_radius: blur,
        bounds: shape.dilate(blur * 3.),
        corner_radii: Corners::default(),
        content_mask: everywhere(),
        color: shadow.color,
        shape_bounds: shape,
        shape_corner_radii: Corners::all(ScaledPixels(16.)),
        inset: false.into(),
        pad: 0,
    });
    scene.insert_primitive(composite);
    scene.finish();
    let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
    for (x, y) in [(120, 90), (60, 60), (190, 130), (120, 135)] {
        let found = pixel(&pixels, width, x, y);
        assert!(
            close(found, [255, 255, 255, 255], 2),
            "({x}, {y}) {found:?}"
        );
    }
    // The shadow still shows below the element.
    assert!(pixel(&pixels, width, 120, 150)[0] < 230);
}

/// Bending, saturation and the rim change the material where they should:
/// the rim lights the top left edge more than the bottom right, and a light
/// from the top right (right to left) the other way round.
#[test]
fn the_rim_is_brightest_where_the_edge_faces_the_light() {
    let mut harness = harness!();
    let (width, height) = (200, 140);
    let glass = Glass {
        rim: 1.,
        ..plain(4.)
    };
    let mut lit = [0u8; 4];
    for rtl in [false, true] {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 200., 140.), 0x404040ff));
        let [capture, composite] = gpui::glass_sprites(
            &glass,
            sp(20., 20., 160., 100.),
            everywhere(),
            Corners::all(ScaledPixels(30.)),
            1.,
            rtl,
        )
        .unwrap();
        scene.insert_primitive(capture);
        scene.insert_primitive(composite);
        scene.finish();
        let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
        // The light on each top corner's arc, which are alike but for it.
        let corner = |x0: u32| -> u32 {
            (20..40)
                .flat_map(|y| (x0..x0 + 20).map(move |x| (x, y)))
                .map(|(x, y)| pixel(&pixels, width, x, y)[0] as u32)
                .sum()
        };
        let (top_left, top_right) = (corner(20), corner(160));
        let middle = pixel(&pixels, width, 100, 70)[0];
        assert!(middle <= 0x42, "the middle has no rim: {middle}");
        if rtl {
            assert!(
                top_right > top_left * 21 / 20,
                "rtl: {top_right} vs {top_left}"
            );
        } else {
            assert!(
                top_left > top_right * 21 / 20,
                "ltr: {top_left} vs {top_right}"
            );
            lit = pixel(&pixels, width, 100, 20);
        }
    }
    assert!(lit[0] > 0x60, "the rim shows: {lit:?}");
}

/// A frame state that moved to another device (after a lost one) makes its
/// glass objects again and draws as before.
#[test]
fn glass_follows_a_new_device() {
    let mut first = harness!();
    let Some(mut second) = Harness::on(D3D_DRIVER_TYPE_WARP) else {
        eprintln!("skipped: no WARP device");
        return;
    };
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 64., 64.), 0x22c55eff));
    add_glass(&mut scene, &plain(6.), sp(8., 8., 48., 48.), 8.);
    scene.finish();
    let a = first.render(&scene, (64, 64), rgba(0x000000ff));
    second.frame = std::mem::take(&mut first.frame);
    let b = second.render(&scene, (64, 64), rgba(0x000000ff));
    assert!(close(pixel(&a, 64, 32, 32), pixel(&b, 64, 32, 32), 2));
    assert!(close(pixel(&b, 64, 32, 32), [0x22, 0xc5, 0x5e, 0xff], 2));
}

// --- Partial redraw (`fast::partial`) --- //

use crate::fast::partial::{Area, Plan};

fn area(x0: f32, y0: f32, x1: f32, y1: f32) -> Area {
    Area { x0, y0, x1, y1 }
}

fn glass_scene(regions: &[Bounds<ScaledPixels>]) -> Scene {
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 1000., 800.), 0x101010ff));
    for bounds in regions {
        add_glass(&mut scene, &plain(8.), *bounds, 8.);
    }
    scene.finish();
    scene
}

const VIEW: Area = Area {
    x0: 0.,
    y0: 0.,
    x1: 1000.,
    y1: 800.,
};

#[test]
fn damage_under_a_glass_redraws_its_whole_region() {
    // A glass at the top: its region is its bounds and 3 sigmas (24 px), 2 more.
    let scene = glass_scene(&[sp(0., 0., 1000., 60.)]);
    let plan = Plan {
        shift: None,
        damage: vec![area(100., 70., 140., 80.)],
    };
    let widened = super::widen(Some(plan), &scene, VIEW).expect("a plan");
    assert!(
        widened
            .damage
            .iter()
            .any(|a| a.x0 <= 0. && a.y0 <= 0. && a.x1 >= 1000. && a.y1 >= 86.),
        "{:?}",
        widened.damage
    );
}

#[test]
fn damage_away_from_glass_is_left_as_it_is() {
    let scene = glass_scene(&[sp(0., 0., 1000., 60.)]);
    let plan = Plan {
        shift: None,
        damage: vec![area(100., 300., 140., 340.)],
    };
    let widened = super::widen(Some(plan), &scene, VIEW).expect("a plan");
    assert_eq!(widened.damage, vec![area(100., 300., 140., 340.)]);
}

#[test]
fn a_scroll_under_glass_redraws_its_region() {
    let scene = glass_scene(&[sp(16., 700., 968., 56.)]);
    let plan = Plan {
        shift: Some((area(0., 40., 1000., 800.), area(0., 0., 1000., 760.))),
        damage: vec![area(0., 760., 1000., 800.)],
    };
    let widened = super::widen(Some(plan), &scene, VIEW).expect("a plan");
    assert!(
        widened
            .damage
            .iter()
            .any(|a| a.y0 <= 674. && a.x0 <= 0. && a.x1 >= 1000.),
        "{:?}",
        widened.damage
    );
}

#[test]
fn damage_reaches_glass_through_glass() {
    // The second glass's region touches only the first's.
    let scene = glass_scene(&[sp(0., 0., 1000., 60.), sp(300., 100., 200., 40.)]);
    let plan = Plan {
        shift: None,
        damage: vec![area(320., 160., 340., 165.)],
    };
    let widened = super::widen(Some(plan), &scene, VIEW).expect("a plan");
    assert!(
        widened.damage.iter().any(|a| a.y0 <= 0. && a.x1 >= 1000.),
        "{:?}",
        widened.damage
    );
}

#[test]
fn too_much_glass_damage_draws_the_frame_whole() {
    let scene = glass_scene(&[sp(0., 0., 1000., 600.)]);
    let plan = Plan {
        shift: None,
        damage: vec![area(10., 10., 20., 20.)],
    };
    assert_eq!(super::widen(Some(plan), &scene, VIEW), None);
}

/// Draws scenes for `fast::partial::Partial` as the renderer draws a window
/// (depth buffer and opaque pre-pass), into the canvas it is given.
struct PartialDrawer<'a> {
    harness: &'a mut Harness,
    scene: &'a Scene,
    size: (u32, u32),
    depth: Option<ID3D11DepthStencilView>,
}

impl crate::fast::partial::Drawer for PartialDrawer<'_> {
    fn clear(&self) -> [f32; 4] {
        [0., 0., 0., 1.]
    }

    fn prepare(&mut self) -> Result<()> {
        self.harness.rasterize_tiles(self.scene)
    }

    fn begin(&mut self, target: &Option<ID3D11RenderTargetView>) -> Result<()> {
        self.harness.begin(
            target,
            self.depth.as_ref(),
            self.scene,
            self.size,
            rgba(0x000000ff),
        )
    }

    fn upload(&mut self) -> Result<()> {
        Ok(())
    }

    fn draw(&mut self) -> Result<bool> {
        self.harness.draw(self.scene)?;
        Ok(true)
    }
}

/// A frame made from the last one by partial redraw equals the frame drawn
/// whole, with glass over content that changes under it, near it and moves
/// under it.
#[test]
fn partial_redraw_with_glass_equals_whole_drawing() {
    let mut harness = harness!();
    let (width, height) = (480, 360);
    let frame = |offset: f32, marker: Option<(f32, u32)>| {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 480., 360.), 0x181818ff));
        for row in 0..12 {
            let y = 10. + row as f32 * 40. + offset;
            let colors = [0xf472b6ff, 0x60a5faff, 0xfbbf24ff, 0x34d399ff];
            let mut item = quad(sp(20., y, 200., 30.), colors[row % 4]);
            item.content_mask = ContentMask {
                bounds: sp(0., 0., 480., 360.),
            };
            scene.insert_primitive(item);
        }
        if let Some((x, color)) = marker {
            scene.insert_primitive(quad(sp(x, 70., 30., 12.), color));
        }
        let glass = Glass {
            refraction: 0.3,
            rim: 0.5,
            ..plain(8.)
        };
        add_glass(&mut scene, &glass, sp(0., 0., 480., 56.), 0.);
        add_glass(&mut scene, &glass, sp(24., 300., 432., 44.), 22.);
        scene.finish();
        scene
    };
    let (_depth, depth) =
        create_depth_stencil_texture_and_view(&harness.device, width, height).expect("depth");
    let mut partial = crate::fast::partial::Partial::enabled();
    let mut whole = Harness::new().expect("a second device");
    let mut made_from_last = 0;
    for (step, (offset, marker)) in [
        (0., None),
        // Something appears just below the header, inside its region.
        (0., Some((300., 0xffffffff))),
        // It changes colour.
        (0., Some((300., 0xff0000ff))),
        // It goes.
        (0., None),
        // The content scrolls under both glasses.
        (-40., None),
        (-80., None),
        (-80., None),
    ]
    .into_iter()
    .enumerate()
    {
        let scene = frame(offset, marker);
        let mut drawer = PartialDrawer {
            harness: &mut harness,
            scene: &scene,
            size: (width, height),
            depth: depth.clone(),
        };
        let canvas = partial
            .frame(
                &drawer.harness.device.clone(),
                &drawer.harness.context.clone(),
                (width, height),
                &scene,
                &Default::default(),
                &mut drawer,
            )
            .expect("partial frame")
            .expect("partial redraw is on");
        if partial.last_plan.is_some() {
            made_from_last += 1;
        }
        let actual = read_back(&harness.device, &harness.context, &canvas).expect("read back");
        let expected = whole.render(&scene, (width, height), rgba(0x000000ff));
        let differ = actual
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            differ, 0,
            "step {step}: {differ} pixels differ ({:?})",
            partial.last_plan
        );
    }
    assert!(
        made_from_last >= 3,
        "frames made from the last one: {made_from_last}"
    );
}

// --- Cost --- //

/// What glass costs a frame: a 1440 by 900 frame of content under a header
/// and a message box of glass, drawn with and without them. GPU time is
/// measured with timestamp queries on the hardware device and on each
/// hardware adapter of the machine (a laptop's integrated GPU among them),
/// and wall time on WARP (where the CPU draws). Run with
/// `cargo test -p gpui_windows --lib glass_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn glass_cost() {
    let (width, height) = (1440, 900);
    let scene = |glass: Option<Glass>| {
        let mut scene = Scene::default();
        scene.insert_primitive(quad(sp(0., 0., 1440., 900.), 0x111214ff));
        for row in 0..20 {
            let y = row as f32 * 46.;
            add_stripes(&mut scene, sp(80., y, 900., 36.), 18.);
        }
        match glass {
            Some(glass) => {
                add_glass(&mut scene, &glass, sp(0., 0., 1440., 56.), 0.);
                add_glass(&mut scene, &glass, sp(16., 828., 1408., 56.), 28.);
            }
            None => {
                scene.insert_primitive(quad(sp(0., 0., 1440., 56.), 0x1a1b1e80));
                scene.insert_primitive(quad(sp(16., 828., 1408., 56.), 0x1a1b1e80));
            }
        }
        scene.finish();
        scene
    };
    let cases = [
        ("tint only", None),
        ("blur 14", Some(plain(14.))),
        (
            "blur 14, saturation 1.8",
            Some(Glass {
                saturation: 1.8,
                ..plain(14.)
            }),
        ),
        ("regular", Some(Glass::regular())),
        (
            "regular, ceiling 0.4",
            Some(Glass {
                max_lightness: 0.4,
                ..Glass::regular()
            }),
        ),
    ];
    let mut harnesses: Vec<(String, Option<Harness>)> = vec![
        ("hardware".into(), Harness::on(D3D_DRIVER_TYPE_HARDWARE)),
        ("WARP".into(), Harness::on(D3D_DRIVER_TYPE_WARP)),
    ];
    harnesses.extend(hardware_adapters().into_iter().map(|(name, adapter)| {
        let harness = Harness::on_adapter(&adapter);
        (name, harness)
    }));
    for (name, harness) in harnesses {
        let Some(mut harness) = harness else {
            eprintln!("{name}: no device");
            continue;
        };
        for (case, glass) in &cases {
            let scene = scene(*glass);
            let (gpu, wall) = harness.time(&scene, (width, height), 40);
            eprintln!("{name}: {case}: {gpu:.3} ms GPU, {wall:.3} ms wall a frame (1440x900)");
        }
    }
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

impl Harness {
    /// The average GPU time (timestamps) and wall time (to the GPU's end) of
    /// drawing `scene` `frames` times.
    fn time(&mut self, scene: &Scene, (width, height): (u32, u32), frames: u32) -> (f64, f64) {
        let texture = create_target_texture(&self.device, width, height).unwrap();
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(&texture, None, Some(&mut view))
                .unwrap()
        };
        let (_depth, depth) =
            create_depth_stencil_texture_and_view(&self.device, width, height).unwrap();
        let device = self.device.clone();
        let query = |kind| {
            let mut query: Option<ID3D11Query> = None;
            unsafe {
                device
                    .CreateQuery(
                        &D3D11_QUERY_DESC {
                            Query: kind,
                            MiscFlags: 0,
                        },
                        Some(&mut query),
                    )
                    .unwrap()
            };
            query.unwrap()
        };
        // Warm: shaders, textures.
        for _ in 0..3 {
            self.begin(
                &view,
                depth.as_ref(),
                scene,
                (width, height),
                rgba(0x000000ff),
            )
            .unwrap();
            self.draw(scene).unwrap();
        }
        let disjoint = query(D3D11_QUERY_TIMESTAMP_DISJOINT);
        let start = query(D3D11_QUERY_TIMESTAMP);
        let end = query(D3D11_QUERY_TIMESTAMP);
        let wall = std::time::Instant::now();
        unsafe {
            self.context
                .Begin(&disjoint.cast::<ID3D11Asynchronous>().unwrap());
            self.context
                .End(&start.cast::<ID3D11Asynchronous>().unwrap());
        }
        for _ in 0..frames {
            self.begin(
                &view,
                depth.as_ref(),
                scene,
                (width, height),
                rgba(0x000000ff),
            )
            .unwrap();
            self.draw(scene).unwrap();
        }
        unsafe {
            self.context.End(&end.cast::<ID3D11Asynchronous>().unwrap());
            self.context
                .End(&disjoint.cast::<ID3D11Asynchronous>().unwrap());
        }
        // `GetData` through the vtable: the wrapper folds S_FALSE (not ready
        // yet) into success.
        let context = self.context.clone();
        let get = |query: &ID3D11Query, size: u32, out: *mut std::ffi::c_void| loop {
            let asynchronous = query.cast::<ID3D11Asynchronous>().unwrap();
            let result = unsafe {
                (Interface::vtable(&context).GetData)(
                    Interface::as_raw(&context),
                    Interface::as_raw(&asynchronous),
                    out,
                    size,
                    0,
                )
            };
            if result == windows::Win32::Foundation::S_OK {
                break;
            }
            assert!(result.is_ok(), "GetData failed: {result:?}");
            std::thread::yield_now();
        };
        let mut timing = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        get(
            &disjoint,
            size_of_val(&timing) as u32,
            &mut timing as *mut _ as *mut _,
        );
        let wall = wall.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let (mut t0, mut t1) = (0u64, 0u64);
        get(&start, 8, &mut t0 as *mut _ as *mut _);
        get(&end, 8, &mut t1 as *mut _ as *mut _);
        let gpu = if timing.Disjoint.as_bool() || timing.Frequency == 0 {
            f64::NAN
        } else {
            (t1 - t0) as f64 * 1000.0 / timing.Frequency as f64 / frames as f64
        };
        (gpu, wall)
    }
}

#[test]
#[ignore]
fn glass_compile_time() {
    let source = super::source();
    let start = std::time::Instant::now();
    super::compile(&source, "glass_composite_fragment", "ps_4_1").unwrap();
    eprintln!(
        "composite: {:?} ({} bytes of source)",
        start.elapsed(),
        source.len()
    );
    let start = std::time::Instant::now();
    super::compile(&source, "glass_blur_fragment", "ps_4_1").unwrap();
    eprintln!("blur: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    super::compile(&source, "glass_pass_vertex", "vs_4_1").unwrap();
    eprintln!("pass vertex: {:?}", start.elapsed());
}

/// Bending moves the backdrop along the edge's band and leaves the middle
/// as it is: stripes under a pill with and without refraction differ near
/// its rounded ends and not in its middle.
#[test]
fn refraction_bends_the_backdrop_near_the_edge_only() {
    let mut harness = harness!();
    let (width, height) = (360, 120);
    let pill = sp(30., 30., 300., 60.);
    let render = |harness: &mut Harness, refraction: f32| {
        let mut scene = Scene::default();
        add_stripes(&mut scene, sp(0., 0., 360., 120.), 9.);
        let glass = Glass {
            refraction,
            refraction_width: px(18.),
            ..plain(2.)
        };
        add_glass(&mut scene, &glass, pill, 30.);
        scene.finish();
        harness.render(&scene, (width, height), rgba(0x000000ff))
    };
    let flat = render(&mut harness, 0.);
    let bent = render(&mut harness, 0.8);
    let differs = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| !close(pixel(&flat, width, x, y), pixel(&bent, width, x, y), 6))
            .count()
    };
    // The middle, more than a band in from every edge.
    assert_eq!(differs(110, 250, 52, 68), 0);
    // The rounded ends, inside the band.
    let ends = differs(32, 46, 40, 80) + differs(314, 328, 40, 80);
    assert!(ends > 200, "only {ends} pixels bent at the ends");
}

/// Glass painted by a real element tree, inside a rounded container that
/// clips its children, at the window's scale factor: clipped by the
/// container's rounded corners, blurred inside, and nothing changed outside
/// the glass element.
#[gpui::test]
fn glass_inside_a_rounded_clip_is_clipped_by_it(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext as _, GlassStyled as _, IntoElement, ParentElement as _, Styled as _};

    struct View(bool);
    impl gpui::Render for View {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let stripes = (0..24).map(|index| {
                let colors = [0xe11d48, 0x2563eb, 0x16a34a, 0xf59e0b];
                gpui::div()
                    .w(px(10.))
                    .h_full()
                    .bg(gpui::rgb(colors[index % 4]))
            });
            let mut glass = gpui::div()
                .absolute()
                .left_0()
                .bottom_0()
                .w(px(240.))
                .h(px(60.));
            if self.0 {
                glass = glass.backdrop_blur(px(6.));
            }
            gpui::div().size_full().bg(gpui::white()).child(
                gpui::div()
                    .absolute()
                    .left(px(10.))
                    .top(px(10.))
                    .w(px(240.))
                    .h(px(120.))
                    .rounded(px(30.))
                    .overflow_hidden()
                    .flex()
                    .children(stripes)
                    .child(glass),
            )
        }
    }
    let Some(mut harness) = Harness::new() else {
        eprintln!("skipped: no Direct3D 11 device");
        return;
    };
    let mut render = |with: bool| {
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(|_| View(with)))
                .unwrap()
        });
        window
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let scale = window.scale_factor();
                let side = (260. * scale) as u32;
                let scene = window.painted_scene();
                let has_glass = scene
                    .polychrome_sprites
                    .iter()
                    .any(|sprite| gpui::glass_pass(sprite).is_some())
                    || scene.layers.frames.iter().any(|frame| {
                        frame.content.scene().is_some_and(|child| {
                            child
                                .polychrome_sprites
                                .iter()
                                .any(|sprite| gpui::glass_pass(sprite).is_some())
                        })
                    });
                assert_eq!(has_glass, with);
                (
                    harness.render(scene, (side, side), rgba(0xffffffff)),
                    side,
                    scale,
                )
            })
            .unwrap()
    };
    let (without, side, scale) = render(false);
    let (with, _, _) = render(true);
    let at = |x: f32, y: f32| ((x * scale) as u32, (y * scale) as u32);
    // The container's bottom left corner, cut by its radius: the page.
    let (x, y) = at(12., 128.);
    assert_eq!(pixel(&with, side, x, y), [255, 255, 255, 255]);
    // Inside the glass the stripes are blurred: no pure stripe colour.
    let (x, y) = at(130., 100.);
    let found = pixel(&with, side, x, y);
    assert_ne!(found, pixel(&without, side, x, y), "not blurred");
    // Above the glass, nothing changed.
    for (x, y) in [at(60., 30.), at(200., 50.), at(130., 65.)] {
        assert_eq!(pixel(&with, side, x, y), pixel(&without, side, x, y));
    }
}

// --- A picture's edge in the atlas (`bisim::atlas_gutter`) --- //

/// A `side`-pixel square picture of one BGRA colour, uploaded to the
/// harness's atlas under `id`.
fn picture_tile(harness: &Harness, id: usize, side: i32, bgra: [u8; 4]) -> AtlasTile {
    use gpui::PlatformAtlas as _;
    let key = gpui::AtlasKey::Image(gpui::RenderImageParams {
        image_id: gpui::ImageId(id),
        frame_index: 0,
    });
    let bytes: Vec<u8> = bgra.repeat((side * side) as usize);
    let size = size(DevicePixels(side), DevicePixels(side));
    harness
        .atlas
        .get_or_insert_with(key, &mut || {
            Ok(Some((size, std::borrow::Cow::Owned(bytes.clone()))))
        })
        .expect("picture uploaded")
        .expect("picture tile")
}

fn picture(tile: AtlasTile, bounds: Bounds<ScaledPixels>) -> PolychromeSprite {
    PolychromeSprite {
        order: 0,
        pad: 0,
        grayscale: false.into(),
        opacity: 1.,
        bounds,
        content_mask: everywhere(),
        corner_radii: Corners::default(),
        tile,
    }
}

/// Two pictures packed side by side in the atlas, a clear one and an opaque
/// one, each drawn larger than its pixels at a position that is not a whole
/// pixel: the clear one shows nothing of the opaque one at its edges (Add
/// Emoji's stage in Persian had a 1 px line there), and the opaque one is
/// opaque to its edges, not faded by the clear one.
#[test]
fn a_picture_drawn_larger_takes_nothing_from_its_atlas_neighbours() {
    let mut harness = harness!();
    let (width, height) = (200, 100);
    let side = 8;
    let red = picture_tile(&harness, 1, side, [0, 0, 255, 255]);
    let clear = picture_tile(&harness, 2, side, [0, 0, 0, 0]);
    let red_again = picture_tile(&harness, 3, side, [0, 0, 255, 255]);
    assert_eq!(red.texture_id, clear.texture_id);
    let mut scene = Scene::default();
    scene.insert_primitive(quad(sp(0., 0., 200., 100.), 0x000000ff));
    scene.insert_primitive(picture(clear, sp(10.2, 10.2, 60., 60.)));
    scene.insert_primitive(picture(red_again, sp(100.2, 10.2, 60., 60.)));
    scene.finish();
    let pixels = harness.render(&scene, (width, height), rgba(0x000000ff));
    for y in 0..height {
        for x in 0..width {
            let found = pixel(&pixels, width, x, y);
            // Wholly inside the opaque picture: red; anywhere else black,
            // but for the opaque picture's partly covered edge pixels.
            let inside = (101..160).contains(&x) && (11..70).contains(&y);
            let edge = (100..=160).contains(&x) && (10..=70).contains(&y);
            if inside {
                assert_eq!(found, [255, 0, 0, 255], "({x}, {y}) of the opaque picture");
            } else if !edge {
                assert_eq!(
                    found,
                    [0, 0, 0, 255],
                    "({x}, {y}), outside the opaque picture"
                );
            }
        }
    }
}
