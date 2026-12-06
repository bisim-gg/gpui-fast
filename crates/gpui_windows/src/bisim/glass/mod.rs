//! Bisim's glass material (`gpui::bisim::glass`) on Direct3D 11.
//!
//! A glass element paints a capture sprite and, after its drop shadows, a
//! composite sprite (see `gpui::bisim::glass`). The frame draws them where
//! their batches come in drawing order:
//!
//! - A **capture** copies the region it covers out of the render target
//!   bound at that moment (the window's buffer, a partial redraw's canvas,
//!   a scroll layer tile or a composition surface: whatever is being drawn
//!   into), through an sRGB view so it is filtered in linear light, shrinks
//!   it by halves (dual Kawase) to where a Gaussian of a few texels finishes
//!   the blur, blurs that level along each axis, and keeps the result for
//!   its composite. The region is aligned to the shrink factor in the
//!   target's pixels, so content that moves under a still glass, or a glass
//!   that moves over still content, is filtered the same way on every frame.
//! - A **composite** draws the material from the latest capture of its
//!   scene that covers it, and replaces what is under its rounded bounds by
//!   it, scaled by its coverage (dual source blending), so the element's own
//!   drop shadow, painted between the two, does not show through it.
//!
//! The intermediate textures are half floats and kept from frame to frame,
//! pooled, and dropped with the device. Nothing is cached across frames: the
//! backdrop is read again whenever the frame is drawn.
//!
//! What the rest of the renderer must do for glass to be read correctly, and
//! where it falls back, is listed in `docs/bisim.md` ("Glass").

use std::ops::Range;
use std::slice;
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use gpui::{Bounds, GlassComposite, GlassPass, PolychromeSprite, Quad, ScaledPixels, Scene};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D::D3D_SRV_DIMENSION_TEXTURE2D,
        Direct3D::{
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
            ID3DBlob,
        },
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
            D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC1_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
            D3D11_BLEND_ZERO, D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL,
            D3D11_COMPARISON_ALWAYS, D3D11_COMPARISON_GREATER, D3D11_CPU_ACCESS_WRITE,
            D3D11_CULL_NONE, D3D11_DEFAULT_STENCIL_READ_MASK, D3D11_DEFAULT_STENCIL_WRITE_MASK,
            D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_STENCILOP_DESC, D3D11_DEPTH_WRITE_MASK_ZERO,
            D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX,
            D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
            D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_SAMPLER_DESC,
            D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0,
            D3D11_STENCIL_OP_KEEP, D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
            ID3D11BlendState, ID3D11Buffer, ID3D11DepthStencilState, ID3D11DepthStencilView,
            ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState,
            ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
            ID3D11VertexShader,
        },
        Dxgi::Common::{
            DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS,
            DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
        },
        Dxgi::{IDXGIAdapter1, IDXGIDevice},
    },
};
use windows_core::{Interface, PCSTR};

use crate::bisim::monitor::{GpuTimer, Kind, note};
use crate::fast::frame::{FrameState, Target};

#[cfg(test)]
mod tests;

/// The format the blur works in.
const WORKING_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
/// Intermediate textures grow in steps of this many texels, so a glass that
/// changes size by a pixel does not make new ones.
const SIZE_STEP: u32 = 64;
/// The most a blur is shrunk by before its Gaussian.
const MAX_SHRINK: u32 = 32;
/// The most bilinear taps on each side of a Gaussian's centre.
const MAX_TAPS: usize = 16;
/// Captures kept for composites that never came (their composite clipped
/// away), dropped oldest first beyond this many.
const MAX_PENDING: usize = 16;
/// Blurred results kept for the next captures to reuse.
const POOL_LIMIT: usize = 6;
/// The light comes from the top and the start side, 30 degrees from straight up.
const LIGHT: [f32; 2] = [-0.5, -0.866_025_4];

/// A window's glass, kept in its `FrameState`.
pub(crate) struct GlassFrame {
    device: Option<ID3D11Device>,
    objects: Option<Objects>,
    /// The shaders did not compile: glass draws nothing (the tint alone).
    unavailable: bool,
    /// The device is a software adapter (WARP), where every pixel shaded is
    /// the CPU's: the composite magnifies bilinearly and does not split red
    /// from blue.
    software: bool,
    /// The copy of the backdrop, in the target's format family.
    copy: Option<Texture>,
    /// The halves of the backdrop, smallest last.
    levels: Vec<Option<Texture>>,
    /// The first axis of the Gaussian.
    across: Option<Texture>,
    /// Blurred results free to reuse.
    pool: Vec<Texture>,
    /// Captures waiting for their composite.
    pending: Vec<Captured>,
    /// Whether the scene being drawn holds glass: its quad pass then draws
    /// the opaque rectangles the opaque pre-pass leaves to it.
    draws_opaque: bool,
}

impl Default for GlassFrame {
    /// A renderer's glass: nothing made yet, but the shaders start compiling
    /// on a thread of their own (once per process), which takes about a
    /// tenth of a second, so the first frame with glass does not wait for it.
    fn default() -> Self {
        static PREWARM: std::sync::Once = std::sync::Once::new();
        PREWARM.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("glass shaders".into())
                .spawn(|| {
                    let _ = bytecode();
                });
        });
        GlassFrame {
            device: None,
            objects: None,
            unavailable: false,
            software: false,
            copy: None,
            levels: Vec::new(),
            across: None,
            pool: Vec::new(),
            pending: Vec::new(),
            draws_opaque: false,
        }
    }
}

struct Objects {
    pass_vertex: ID3D11VertexShader,
    downsample: ID3D11PixelShader,
    blur: ID3D11PixelShader,
    composite_vertex: ID3D11VertexShader,
    composite: ID3D11PixelShader,
    params: Option<ID3D11Buffer>,
    sampler: Option<ID3D11SamplerState>,
    /// No blending: the passes write their texels.
    replace: ID3D11BlendState,
    /// `dst * (1 - coverage) + material * coverage`.
    lerp: ID3D11BlendState,
    /// The composite's depth test: as every primitive past the quads'.
    depth: ID3D11DepthStencilState,
    /// The passes' rasterizer state: no scissor, whatever the frame's is.
    plain: ID3D11RasterizerState,
}

#[derive(Clone)]
struct Texture {
    texture: ID3D11Texture2D,
    view: Option<ID3D11ShaderResourceView>,
    target: Option<ID3D11RenderTargetView>,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
}

/// A blurred backdrop waiting for its composite.
struct Captured {
    /// The scene the capture is in: a composite only takes its own scene's.
    scene: usize,
    /// The region read, in the target's pixels: x0, y0, x1, y1.
    region: [u32; 4],
    sigma: f32,
    saturation: f32,
    brightness: f32,
    max_lightness: f32,
    shrink: u32,
    result: Texture,
    /// The valid part of `result`.
    size: (u32, u32),
}

/// The constant buffer `glass.hlsl` reads at b4.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Params {
    source: [f32; 4],
    taps: [[f32; 4]; MAX_TAPS / 2],
    blur: [f32; 4],
    rect: [f32; 4],
    radii: [f32; 4],
    clip: [f32; 4],
    region: [f32; 4],
    material: [f32; 4],
    light: [f32; 4],
    viewport: [f32; 4],
    quality: [f32; 4],
}

/// `fast::frame::draw_scene_masked`'s hook for a batch of glass sprites:
/// `true` when the batch was glass, drawn here.
pub(crate) fn draw_batch(
    target: &Target<'_>,
    frame: &mut FrameState,
    scene: &Scene,
    batch: &gpui::PrimitiveBatch,
    mask: Option<&ID3D11ShaderResourceView>,
) -> Result<bool> {
    let gpui::PrimitiveBatch::PolychromeSprites { texture_id, range } = batch else {
        return Ok(false);
    };
    if !gpui::is_glass_texture(*texture_id) {
        return Ok(false);
    }
    draw(target, frame, scene, range.clone(), mask)?;
    Ok(true)
}

fn draw(
    target: &Target<'_>,
    frame: &mut FrameState,
    scene: &Scene,
    range: Range<usize>,
    mask: Option<&ID3D11ShaderResourceView>,
) -> Result<()> {
    crate::fast::rounded_clip::bind(target, &mut frame.rounded_masks, mask)?;
    let glass = &mut frame.bisim_glass;
    let timer = &mut frame.bisim_monitor;
    let result = (|| -> Result<()> {
        if !glass.ready(target.device)? {
            return Ok(());
        }
        for sprite in &scene.polychrome_sprites[range] {
            match gpui::glass_pass(sprite) {
                Some(GlassPass::Capture {
                    region,
                    sigma,
                    saturation,
                    brightness,
                    max_lightness,
                }) => glass.capture(
                    target,
                    timer,
                    scene,
                    region,
                    sigma,
                    [saturation, brightness, max_lightness],
                )?,
                Some(GlassPass::Composite(composite)) => {
                    glass.composite(target, timer, scene, &composite)?
                }
                None => {}
            }
        }
        Ok(())
    })();
    frame.state.forget();
    result
}

/// `fast::frame::draw_scene_masked`'s hook for the opaque pre-pass of a
/// scene drawn with the depth buffer: how many of its quads, from the
/// first, the pre-pass draws.
///
/// The pre-pass draws every opaque rectangle before anything else, so an
/// opaque rectangle painted over a glass would already be in the target
/// when the glass reads it, and would be blurred into it. With glass in the
/// scene, the pre-pass draws only the quads below the first glass, and the
/// globals tell the quad pass to draw the opaque rectangles past them (as
/// rounded clip content and layer tiles do).
///
/// The pre-pass draws as soon as this returns: its work on the GPU is
/// shapes, for the performance monitor.
pub(crate) fn opaque_quads(
    target: &Target<'_>,
    frame: &mut FrameState,
    scene: &Scene,
    viewport: &D3D11_VIEWPORT,
) -> Result<u32> {
    note(target, &mut frame.bisim_monitor, Kind::Shapes);
    let glass = &mut frame.bisim_glass;
    // A frame of its own: what the last one left waiting is gone.
    glass.drop_pending();
    let Some(order) = first_glass_order(scene) else {
        glass.draws_opaque = false;
        return Ok(scene.quads.len() as u32);
    };
    glass.draws_opaque = true;
    let buffer = target
        .globals
        .global_params_buffer
        .as_ref()
        .context("global params buffer missing")?;
    let mut params = crate::fast::frame::scene_globals(viewport, true);
    params.depth_scale = target.depth_scale.unwrap_or(0.0);
    crate::fast::globals::write_globals(frame, target.device_context, buffer, &[params])?;
    Ok(below(&scene.quads, order, |quad| quad.order).len() as u32)
}

/// Whether the scene the frame is drawing holds glass, for the globals a
/// rounded clip group puts back after its content (`draws_opaque`).
pub(crate) fn draws_opaque(frame: &FrameState) -> bool {
    frame.bisim_glass.draws_opaque
}

/// The quads and images of `scene` that may hide what is under them
/// (`fast::occlusion`): those below its first glass. An opaque rectangle
/// over a glass must not cull what the glass reads under it.
pub(crate) fn occluders(scene: &Scene) -> (&[Quad], &[PolychromeSprite]) {
    match first_glass_order(scene) {
        None => (&scene.quads, &scene.polychrome_sprites),
        Some(order) => (
            below(&scene.quads, order, |quad| quad.order),
            below(&scene.polychrome_sprites, order, |sprite| sprite.order),
        ),
    }
}

/// The first of `items` (sorted by draw order) at or past `order`.
fn below<T>(items: &[T], order: u32, item_order: impl Fn(&T) -> u32) -> &[T] {
    &items[..items.partition_point(|item| item_order(item) < order)]
}

/// The draw order of the first glass capture in `scene`, or of the first
/// rounded clip group holding one.
pub(crate) fn first_glass_order(scene: &Scene) -> Option<u32> {
    scene
        .polychrome_sprites
        .iter()
        .find(|sprite| holds_glass(scene, sprite))
        .map(|sprite| sprite.order)
}

fn holds_glass(scene: &Scene, sprite: &PolychromeSprite) -> bool {
    if matches!(gpui::glass_pass(sprite), Some(GlassPass::Capture { .. })) {
        return true;
    }
    crate::fast::rounded_clip::group(scene, sprite.tile.texture_id)
        .and_then(|group| group.content.scene())
        .is_some_and(|child| first_glass_order(child).is_some())
}

/// The regions glass reads in `scene`, its rounded clip groups' included,
/// in its pixels (`fast::partial`).
pub(crate) fn regions(scene: &Scene) -> Vec<Bounds<ScaledPixels>> {
    let mut regions = Vec::new();
    collect_regions(scene, &mut regions);
    regions
}

fn collect_regions(scene: &Scene, regions: &mut Vec<Bounds<ScaledPixels>>) {
    for sprite in &scene.polychrome_sprites {
        if let Some(GlassPass::Capture { region, .. }) = gpui::glass_pass(sprite) {
            regions.push(region);
        } else if let Some(child) = crate::fast::rounded_clip::group(scene, sprite.tile.texture_id)
            .and_then(|group| group.content.scene())
        {
            collect_regions(child, regions);
        }
    }
}

/// `fast::partial`'s hook on the plan for making a frame from the last one.
///
/// Partial redraw keeps every pixel outside its damage, which is right for a
/// pixel made of the primitives over it alone. A glass pixel is made of
/// everything painted before the glass across its region: when anything
/// there changed (damage), or moved under it (the scroll copy), the whole
/// region is damage, so it is drawn again in paint order before the glass
/// reads it. Damage that grows reaches other glass, until none is left to
/// add. Too much damage draws the frame whole, as for any other change.
pub(crate) fn widen(
    plan: Option<crate::fast::partial::Plan>,
    scene: &Scene,
    view: crate::fast::partial::Area,
) -> Option<crate::fast::partial::Plan> {
    use crate::fast::partial::Area;
    let mut plan = plan?;
    let regions: Vec<Area> = regions(scene)
        .into_iter()
        .map(|region| Area {
            x0: region.origin.x.0.floor().max(view.x0),
            y0: region.origin.y.0.floor().max(view.y0),
            x1: region.right().0.ceil().min(view.x1),
            y1: region.bottom().0.ceil().min(view.y1),
        })
        .filter(|area| area.x1 > area.x0 && area.y1 > area.y0)
        .collect();
    if regions.is_empty() {
        return Some(plan);
    }
    let touches = |a: &Area, b: &Area| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    let mut changed: Vec<Area> = plan.damage.clone();
    changed.extend(plan.shift.as_ref().map(|(_, to)| *to));
    let mut taken = vec![false; regions.len()];
    let mut grown = false;
    loop {
        let mut more = false;
        for (index, region) in regions.iter().enumerate() {
            if !taken[index] && changed.iter().any(|area| touches(area, region)) {
                taken[index] = true;
                changed.push(*region);
                plan.damage.push(*region);
                more = true;
            }
        }
        grown |= more;
        if !more {
            break;
        }
    }
    if !grown {
        return Some(plan);
    }
    plan.damage = crate::fast::partial::tidy(std::mem::take(&mut plan.damage), &view);
    let area = |a: &Area| (a.x1 - a.x0).max(0.0) * (a.y1 - a.y0).max(0.0);
    let total: f32 = plan.damage.iter().map(area).sum();
    (total <= crate::fast::partial::MAX_DAMAGE * area(&view)).then_some(plan)
}

/// How much a blur of `sigma` is shrunk before its Gaussian: by halves, to
/// where the Gaussian left is two to four texels wide.
fn shrink_for(sigma: f32) -> u32 {
    if sigma < 3.0 {
        return 1;
    }
    let halvings = (sigma / 2.0).log2().floor().max(0.0) as u32;
    (1u32 << halvings.min(MAX_SHRINK.trailing_zeros())).max(1)
}

/// The Gaussian left to do after shrinking by `shrink`, in texels of the
/// shrunk level. Each halving blurs too: its five taps spread 0.75 texels²
/// of the level it reads, `(shrink² - 1) / 4` pixels² in all.
fn remaining_sigma(sigma: f32, shrink: u32) -> f32 {
    let shrink = shrink as f32;
    let done = 0.25 * (shrink * shrink - 1.0);
    ((sigma * sigma - done).max(0.0).sqrt() / shrink).max(0.6)
}

/// A Gaussian of `sigma` texels as bilinear taps: the centre's weight, and
/// (offset, weight) for each tap on one side, each standing for two texels.
fn gaussian(sigma: f32) -> (f32, Vec<[f32; 2]>) {
    let radius = ((3.0 * sigma).ceil() as usize).clamp(1, 2 * MAX_TAPS);
    let weights: Vec<f32> = (0..=radius + 1)
        .map(|i| {
            if i > radius {
                0.0
            } else {
                (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()
            }
        })
        .collect();
    let total = weights[0] + 2.0 * weights[1..=radius].iter().sum::<f32>();
    let taps = (1..=radius)
        .step_by(2)
        .map(|i| {
            let (a, b) = (weights[i], weights[i + 1]);
            let weight = a + b;
            [(i as f32 * a + (i + 1) as f32 * b) / weight, weight / total]
        })
        .collect();
    (weights[0] / total, taps)
}

/// The typeless format a copy of a `format` target takes, and the sRGB
/// view it is read through; `None` for a target glass cannot read.
fn srgb_family(format: DXGI_FORMAT) -> Option<(DXGI_FORMAT, DXGI_FORMAT)> {
    match format {
        DXGI_FORMAT_B8G8R8A8_UNORM
        | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        | DXGI_FORMAT_B8G8R8A8_TYPELESS => Some((
            DXGI_FORMAT_B8G8R8A8_TYPELESS,
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
        )),
        DXGI_FORMAT_R8G8B8A8_UNORM
        | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        | DXGI_FORMAT_R8G8B8A8_TYPELESS => Some((
            DXGI_FORMAT_R8G8B8A8_TYPELESS,
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        )),
        _ => None,
    }
}

/// Whether `device` runs on a software adapter (WARP).
fn is_software(device: &ID3D11Device) -> bool {
    let adapter = device
        .cast::<IDXGIDevice>()
        .and_then(|device| unsafe { device.GetAdapter() })
        .and_then(|adapter| adapter.cast::<IDXGIAdapter1>());
    adapter
        .and_then(|adapter| unsafe { adapter.GetDesc1() })
        .is_ok_and(|desc| crate::fast::occlusion::is_software_adapter(&desc))
}

fn round_up(value: u32) -> u32 {
    value.div_ceil(SIZE_STEP).max(1) * SIZE_STEP
}

impl GlassFrame {
    /// Whether glass can be drawn on `device`, making what it needs the first
    /// time (and again for a new device, after a lost one).
    fn ready(&mut self, device: &ID3D11Device) -> Result<bool> {
        if self.device.as_ref() != Some(device) {
            *self = GlassFrame {
                device: Some(device.clone()),
                software: is_software(device),
                ..Default::default()
            };
        }
        if self.unavailable {
            return Ok(false);
        }
        if self.objects.is_none() {
            match bytecode() {
                Ok(bytecode) => self.objects = Some(Objects::new(device, bytecode)?),
                Err(error) => {
                    log::error!("Glass is drawn as its tint alone: {error}");
                    self.unavailable = true;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn drop_pending(&mut self) {
        for captured in std::mem::take(&mut self.pending) {
            self.release(captured.result);
        }
    }

    /// The bytes of every texture glass holds, as created: the copy of the
    /// backdrop in the target's 8-bit format, the rest in half floats.
    pub(crate) fn bytes(&self) -> u64 {
        self.copy
            .iter()
            .chain(self.levels.iter().flatten())
            .chain(&self.across)
            .chain(&self.pool)
            .chain(self.pending.iter().map(|captured| &captured.result))
            .map(|texture| {
                texture.width as u64
                    * texture.height as u64
                    * crate::bisim::monitor::texel_bytes(texture.format)
            })
            .sum()
    }

    fn release(&mut self, texture: Texture) {
        if self.pool.len() < POOL_LIMIT {
            self.pool.push(texture);
        }
    }

    fn capture(
        &mut self,
        target: &Target<'_>,
        timer: &mut GpuTimer,
        scene: &Scene,
        region: Bounds<ScaledPixels>,
        sigma: f32,
        [saturation, brightness, max_lightness]: [f32; 3],
    ) -> Result<()> {
        let (device, context) = (target.device, target.device_context);
        let saved = Saved::take(context);
        let Some(source) = saved.target_texture()? else {
            return Ok(());
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut desc) };
        let Some((copy_format, view_format)) = srgb_family(desc.Format) else {
            return Ok(());
        };
        let shrink = shrink_for(sigma);
        let step = shrink as f32;
        let (left, top) = (saved.viewport.TopLeftX, saved.viewport.TopLeftY);
        let x0 = (((region.origin.x.0 + left).floor() / step).floor() * step).max(0.0) as u32;
        let y0 = (((region.origin.y.0 + top).floor() / step).floor() * step).max(0.0) as u32;
        let x1 = (region.right().0 + left)
            .ceil()
            .clamp(0.0, desc.Width as f32) as u32;
        let y1 = (region.bottom().0 + top)
            .ceil()
            .clamp(0.0, desc.Height as f32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        // A partial redraw's damage rectangle that misses the region: the
        // glass is not drawn again there.
        if let Some(scissor) = saved.scissor(context)
            && !(scissor.left < x1 as i32
                && x0 < scissor.right.max(0) as u32
                && scissor.top < y1 as i32
                && y0 < scissor.bottom.max(0) as u32)
        {
            return Ok(());
        }
        let objects = self.objects.as_ref().context("glass objects")?;
        let (width, height) = (x1 - x0, y1 - y0);
        let copy = ensure(
            &mut self.copy,
            device,
            width,
            height,
            copy_format,
            view_format,
            false,
        )?;
        note(target, timer, Kind::GlassCapture);
        unsafe {
            context.CopySubresourceRegion(
                &copy.texture,
                0,
                0,
                0,
                0,
                &source,
                0,
                Some(&D3D11_BOX {
                    left: x0,
                    top: y0,
                    front: 0,
                    right: x1,
                    bottom: y1,
                    back: 1,
                }),
            );
        }

        note(target, timer, Kind::GlassBlur);
        let passes = (|| -> Result<(Texture, (u32, u32))> {
            unsafe {
                context.RSSetState(&objects.plain);
                context.OMSetBlendState(&objects.replace, None, 0xFFFF_FFFF);
                context.OMSetDepthStencilState(None, 0);
                context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                context.VSSetShader(&objects.pass_vertex, None);
                context.VSSetConstantBuffers(4, Some(slice::from_ref(&objects.params)));
                context.PSSetConstantBuffers(4, Some(slice::from_ref(&objects.params)));
                context.PSSetSamplers(1, Some(slice::from_ref(&objects.sampler)));
            }
            let mut source = copy.clone();
            let mut size = (width, height);
            for level in 0..shrink.trailing_zeros() as usize {
                let next = (size.0.div_ceil(2), size.1.div_ceil(2));
                if self.levels.len() <= level {
                    self.levels.resize(level + 1, None);
                }
                let dest = ensure(
                    &mut self.levels[level],
                    device,
                    next.0,
                    next.1,
                    WORKING_FORMAT,
                    WORKING_FORMAT,
                    true,
                )?;
                pass(
                    context,
                    objects,
                    &objects.downsample,
                    &Params::default(),
                    (&source, size),
                    (&dest, next),
                )?;
                source = dest;
                size = next;
            }
            let (centre, taps) = gaussian(remaining_sigma(sigma, shrink));
            let across = ensure(
                &mut self.across,
                device,
                size.0,
                size.1,
                WORKING_FORMAT,
                WORKING_FORMAT,
                true,
            )?;
            let result = match self
                .pool
                .iter()
                .position(|texture| texture.width >= size.0 && texture.height >= size.1)
            {
                Some(index) => self.pool.swap_remove(index),
                None => create_texture(
                    device,
                    round_up(size.0),
                    round_up(size.1),
                    WORKING_FORMAT,
                    WORKING_FORMAT,
                    true,
                )?,
            };
            let mut params = Params::default();
            for (index, pair) in taps.chunks(2).enumerate() {
                params.taps[index] = [
                    pair[0][0],
                    pair[0][1],
                    pair.get(1).map_or(0.0, |tap| tap[0]),
                    pair.get(1).map_or(0.0, |tap| tap[1]),
                ];
            }
            let vectors = taps.len().div_ceil(2) as f32;
            params.blur = [1.0, 0.0, centre, vectors];
            params.material[0] = 1.0;
            params.material[1] = 1.0;
            params.material[2] = 1.0;
            pass(
                context,
                objects,
                &objects.blur,
                &params,
                (&source, size),
                (&across, size),
            )?;
            // The second axis saturates what it blurred: a few texels of the
            // shrunk level for each one the composite draws.
            params.blur = [0.0, 1.0, centre, vectors];
            params.material[0] = saturation;
            params.material[1] = brightness;
            params.material[2] = max_lightness;
            pass(
                context,
                objects,
                &objects.blur,
                &params,
                (&across, size),
                (&result, size),
            )?;
            Ok((result, size))
        })();
        unsafe { context.PSSetShaderResources(5, Some(&[None])) };
        saved.restore(context);
        let (result, size) = passes?;
        if self.pending.len() >= MAX_PENDING {
            let oldest = self.pending.remove(0);
            self.release(oldest.result);
        }
        self.pending.push(Captured {
            scene: scene as *const Scene as usize,
            region: [x0, y0, x1, y1],
            sigma,
            saturation,
            brightness,
            max_lightness,
            shrink,
            result,
            size,
        });
        Ok(())
    }

    fn composite(
        &mut self,
        target: &Target<'_>,
        timer: &mut GpuTimer,
        scene: &Scene,
        glass: &GlassComposite,
    ) -> Result<()> {
        let context = target.device_context;
        let viewport = bound_viewport(context);
        let (left, top) = (viewport.TopLeftX, viewport.TopLeftY);
        let clip = glass.bounds.intersect(&glass.content_mask.bounds);
        if clip.size.width.0 <= 0.0 || clip.size.height.0 <= 0.0 {
            return Ok(());
        }
        let key = scene as *const Scene as usize;
        let (cx0, cy0) = (clip.origin.x.0 + left, clip.origin.y.0 + top);
        let (cx1, cy1) = (clip.right().0 + left, clip.bottom().0 + top);
        let Some(index) = self.pending.iter().rposition(|captured| {
            let [x0, y0, x1, y1] = captured.region.map(|v| v as f32);
            captured.scene == key
                && (captured.sigma - glass.sigma).abs() < 0.01
                && (captured.saturation - glass.saturation).abs() < 0.01
                && (captured.brightness - glass.brightness).abs() < 0.01
                && (captured.max_lightness - glass.max_lightness).abs() < 0.01
                && cx0 >= x0 - 1.0
                && cy0 >= y0 - 1.0
                && cx1 <= x1 + 1.0
                && cy1 <= y1 + 1.0
        }) else {
            return Ok(());
        };
        let captured = self.pending.remove(index);
        let objects = self.objects.as_ref().context("glass objects")?;
        let shrink = captured.shrink as f32;
        let r = &glass.corner_radii;
        let light_x = if glass.rtl { -LIGHT[0] } else { LIGHT[0] };
        let params = Params {
            source: [
                1.0 / captured.result.width as f32,
                1.0 / captured.result.height as f32,
                captured.size.0 as f32,
                captured.size.1 as f32,
            ],
            rect: [
                glass.bounds.origin.x.0,
                glass.bounds.origin.y.0,
                glass.bounds.right().0,
                glass.bounds.bottom().0,
            ],
            radii: [
                r.top_left.0,
                r.top_right.0,
                r.bottom_right.0,
                r.bottom_left.0,
            ],
            clip: [
                clip.origin.x.0,
                clip.origin.y.0,
                clip.right().0,
                clip.bottom().0,
            ],
            region: [
                captured.region[0] as f32 - left,
                captured.region[1] as f32 - top,
                shrink,
                1.0 / shrink,
            ],
            material: [
                glass.saturation,
                glass.opacity.clamp(0.0, 1.0),
                glass.refraction * glass.refraction_width,
                glass.refraction_width,
            ],
            light: [glass.rim, glass.rim_width, light_x, LIGHT[1]],
            viewport: [viewport.Width, viewport.Height, left, top],
            quality: [
                (!self.software && captured.shrink >= 4) as u32 as f32,
                !self.software as u32 as f32,
                0.0,
                0.0,
            ],
            ..Params::default()
        };
        note(target, timer, Kind::GlassComposite);
        write_params(context, objects, &params)?;
        unsafe {
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&objects.composite_vertex, None);
            context.PSSetShader(&objects.composite, None);
            context.VSSetConstantBuffers(4, Some(slice::from_ref(&objects.params)));
            context.PSSetConstantBuffers(4, Some(slice::from_ref(&objects.params)));
            context.PSSetSamplers(1, Some(slice::from_ref(&objects.sampler)));
            context.PSSetShaderResources(5, Some(slice::from_ref(&captured.result.view)));
            context.OMSetBlendState(&objects.lerp, None, 0xFFFF_FFFF);
            context.OMSetDepthStencilState(&objects.depth, 0);
            context.Draw(4, 0);
            context.PSSetShaderResources(5, Some(&[None]));
        }
        self.release(captured.result);
        Ok(())
    }
}

/// Draws one pass of `shader` from `source` (its valid size) into `dest`.
fn pass(
    context: &ID3D11DeviceContext,
    objects: &Objects,
    shader: &ID3D11PixelShader,
    params: &Params,
    (source, source_size): (&Texture, (u32, u32)),
    (dest, dest_size): (&Texture, (u32, u32)),
) -> Result<()> {
    let params = Params {
        source: [
            1.0 / source.width as f32,
            1.0 / source.height as f32,
            source_size.0 as f32,
            source_size.1 as f32,
        ],
        ..*params
    };
    write_params(context, objects, &params)?;
    unsafe {
        context.PSSetShaderResources(5, Some(&[None]));
        context.OMSetRenderTargets(Some(slice::from_ref(&dest.target)), None);
        context.RSSetViewports(Some(&[D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: dest_size.0 as f32,
            Height: dest_size.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]));
        context.PSSetShaderResources(5, Some(slice::from_ref(&source.view)));
        context.PSSetShader(shader, None);
        context.Draw(3, 0);
    }
    Ok(())
}

fn write_params(context: &ID3D11DeviceContext, objects: &Objects, params: &Params) -> Result<()> {
    let buffer = objects.params.as_ref().context("glass parameters")?;
    unsafe {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        std::ptr::copy_nonoverlapping(params as *const Params, mapped.pData as *mut Params, 1);
        context.Unmap(buffer, 0);
    }
    Ok(())
}

fn bound_viewport(context: &ID3D11DeviceContext) -> D3D11_VIEWPORT {
    let mut count = 1;
    let mut viewport = D3D11_VIEWPORT::default();
    unsafe { context.RSGetViewports(&mut count, Some(&mut viewport)) };
    viewport
}

/// What the passes change on the device context and the frame needs back.
struct Saved {
    target: Option<ID3D11RenderTargetView>,
    depth: Option<ID3D11DepthStencilView>,
    viewport: D3D11_VIEWPORT,
    rasterizer: Option<ID3D11RasterizerState>,
}

impl Saved {
    fn take(context: &ID3D11DeviceContext) -> Saved {
        let mut targets = [None];
        let mut depth = None;
        unsafe { context.OMGetRenderTargets(Some(&mut targets), Some(&mut depth)) };
        let [target] = targets;
        Saved {
            target,
            depth,
            viewport: bound_viewport(context),
            rasterizer: unsafe { context.RSGetState() }.ok(),
        }
    }

    /// The texture the bound render target view draws into.
    fn target_texture(&self) -> Result<Option<ID3D11Texture2D>> {
        let Some(view) = &self.target else {
            return Ok(None);
        };
        let resource = unsafe { view.GetResource() }?;
        Ok(resource.cast::<ID3D11Texture2D>().ok())
    }

    /// The scissor rectangle, when the bound rasterizer state scissors.
    fn scissor(&self, context: &ID3D11DeviceContext) -> Option<RECT> {
        let state = self.rasterizer.as_ref()?;
        let mut desc = D3D11_RASTERIZER_DESC::default();
        unsafe { state.GetDesc(&mut desc) };
        if !desc.ScissorEnable.as_bool() {
            return None;
        }
        let mut count = 1;
        let mut rect = RECT::default();
        unsafe { context.RSGetScissorRects(&mut count, Some(&mut rect)) };
        (count > 0).then_some(rect)
    }

    fn restore(&self, context: &ID3D11DeviceContext) {
        unsafe {
            context.OMSetRenderTargets(Some(slice::from_ref(&self.target)), self.depth.as_ref());
            context.RSSetViewports(Some(slice::from_ref(&self.viewport)));
            context.RSSetState(self.rasterizer.as_ref());
        }
    }
}

/// The texture in `slot` when it holds `width` by `height` texels of
/// `format`, or a new one in its place.
fn ensure(
    slot: &mut Option<Texture>,
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    view_format: DXGI_FORMAT,
    render_target: bool,
) -> Result<Texture> {
    if let Some(texture) = slot
        && texture.width >= width
        && texture.height >= height
        && texture.format == format
    {
        return Ok(texture.clone());
    }
    let (old_width, old_height) = slot
        .as_ref()
        .filter(|texture| texture.format == format)
        .map_or((0, 0), |texture| (texture.width, texture.height));
    let texture = create_texture(
        device,
        round_up(width).max(old_width),
        round_up(height).max(old_height),
        format,
        view_format,
        render_target,
    )?;
    *slot = Some(texture.clone());
    Ok(texture)
}

fn create_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    view_format: DXGI_FORMAT,
    render_target: bool,
) -> Result<Texture> {
    let mut bind = D3D11_BIND_SHADER_RESOURCE.0 as u32;
    if render_target {
        bind |= D3D11_BIND_RENDER_TARGET.0 as u32;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    let mut view = None;
    let mut target = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture = texture.as_ref().context("glass texture")?;
        let view_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: view_format,
            ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                },
            },
        };
        device.CreateShaderResourceView(texture, Some(&view_desc), Some(&mut view))?;
        if render_target {
            let target_desc = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: format,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            device.CreateRenderTargetView(texture, Some(&target_desc), Some(&mut target))?;
        }
    }
    Ok(Texture {
        texture: texture.context("glass texture")?,
        view,
        target,
        width,
        height,
        format,
    })
}

impl Objects {
    fn new(device: &ID3D11Device, bytecode: &Bytecode) -> Result<Objects> {
        unsafe {
            let mut pass_vertex = None;
            device.CreateVertexShader(&bytecode.pass_vertex, None, Some(&mut pass_vertex))?;
            let mut downsample = None;
            device.CreatePixelShader(&bytecode.downsample, None, Some(&mut downsample))?;
            let mut blur = None;
            device.CreatePixelShader(&bytecode.blur, None, Some(&mut blur))?;
            let mut composite_vertex = None;
            device.CreateVertexShader(
                &bytecode.composite_vertex,
                None,
                Some(&mut composite_vertex),
            )?;
            let mut composite = None;
            device.CreatePixelShader(&bytecode.composite, None, Some(&mut composite))?;

            let mut params = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Params>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: 0,
                    StructureByteStride: 0,
                },
                None,
                Some(&mut params),
            )?;

            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MipLODBias: 0.0,
                    MaxAnisotropy: 1,
                    ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                    BorderColor: [0.0; 4],
                    MinLOD: 0.0,
                    MaxLOD: D3D11_FLOAT32_MAX,
                },
                Some(&mut sampler),
            )?;

            let mut replace_desc = D3D11_BLEND_DESC::default();
            replace_desc.RenderTarget[0].BlendEnable = false.into();
            replace_desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
            replace_desc.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
            replace_desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
            replace_desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
            replace_desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
            replace_desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
            replace_desc.RenderTarget[0].RenderTargetWriteMask =
                D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut replace = None;
            device.CreateBlendState(&replace_desc, Some(&mut replace))?;

            let mut lerp_desc = replace_desc;
            lerp_desc.RenderTarget[0].BlendEnable = true.into();
            lerp_desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC1_ALPHA;
            lerp_desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC1_ALPHA;
            let mut lerp = None;
            device.CreateBlendState(&lerp_desc, Some(&mut lerp))?;

            let keep = D3D11_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D11_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
                StencilPassOp: D3D11_STENCIL_OP_KEEP,
                StencilFunc: D3D11_COMPARISON_ALWAYS,
            };
            let mut depth = None;
            device.CreateDepthStencilState(
                &D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
                    DepthFunc: D3D11_COMPARISON_GREATER,
                    StencilEnable: false.into(),
                    StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8,
                    StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8,
                    FrontFace: keep,
                    BackFace: keep,
                },
                Some(&mut depth),
            )?;

            let mut plain = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    FrontCounterClockwise: false.into(),
                    DepthBias: 0,
                    DepthBiasClamp: 0.0,
                    SlopeScaledDepthBias: 0.0,
                    DepthClipEnable: true.into(),
                    ScissorEnable: false.into(),
                    MultisampleEnable: false.into(),
                    AntialiasedLineEnable: false.into(),
                },
                Some(&mut plain),
            )?;

            Ok(Objects {
                pass_vertex: pass_vertex.context("glass pass vertex shader")?,
                downsample: downsample.context("glass downsample shader")?,
                blur: blur.context("glass blur shader")?,
                composite_vertex: composite_vertex.context("glass composite vertex shader")?,
                composite: composite.context("glass composite shader")?,
                params,
                sampler,
                replace: replace.context("glass blend state")?,
                lerp: lerp.context("glass blend state")?,
                depth: depth.context("glass depth state")?,
                plain: plain.context("glass rasterizer state")?,
            })
        }
    }
}

/// The glass shaders, compiled once per process.
struct Bytecode {
    pass_vertex: Vec<u8>,
    downsample: Vec<u8>,
    blur: Vec<u8>,
    composite_vertex: Vec<u8>,
    composite: Vec<u8>,
}

/// Glass's shader source: `glass.hlsl` after the rounded clip coverage the
/// renderer's own fragments evaluate, taken from the head of the source
/// `fast::rounded_clip_shader_build` generates (the whole of it when its
/// shape changed), so that the composite is clipped as they are. The
/// generated source is long, and compiling glass's five entry points from
/// all of it took about 150 ms on the first frame with glass.
fn source() -> String {
    let generated = include_str!(concat!(env!("OUT_DIR"), "/rounded_clip_shaders.hlsl"));
    let prelude = generated
        .find("float4 fast_clip_color(")
        .and_then(|start| {
            let end = generated[start..].find(
                "
}
",
            )?;
            Some(&generated[..start + end + 3])
        })
        .unwrap_or(generated);
    format!(
        "{prelude}
{}",
        include_str!("glass.hlsl")
    )
}

fn bytecode() -> std::result::Result<&'static Bytecode, String> {
    static BYTECODE: OnceLock<std::result::Result<Bytecode, String>> = OnceLock::new();
    BYTECODE
        .get_or_init(|| {
            let source = source();
            let compile = |entry: &str, target: &str| {
                compile(&source, entry, target).map_err(|error| format!("{error:#}"))
            };
            Ok(Bytecode {
                pass_vertex: compile("glass_pass_vertex", "vs_4_1")?,
                downsample: compile("glass_downsample_fragment", "ps_4_1")?,
                blur: compile("glass_blur_fragment", "ps_4_1")?,
                composite_vertex: compile("glass_composite_vertex", "vs_4_1")?,
                composite: compile("glass_composite_fragment", "ps_4_1")?,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn compile(source: &str, entry: &str, target: &str) -> Result<Vec<u8>> {
    let entry = format!("{entry}\0");
    let target = format!("{target}\0");
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR(c"bisim_glass.hlsl".as_ptr().cast()),
            None,
            None,
            PCSTR(entry.as_ptr()),
            PCSTR(target.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    let blob_bytes = |blob: &ID3DBlob| unsafe {
        slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec()
    };
    if let Err(error) = result {
        let message = errors
            .as_ref()
            .map(|blob| String::from_utf8_lossy(&blob_bytes(blob)).into_owned())
            .unwrap_or_default();
        anyhow::bail!(
            "compiling {}: {error}: {message}",
            entry.trim_end_matches('\0')
        );
    }
    Ok(blob_bytes(code.as_ref().context("compiled glass shader")?))
}
