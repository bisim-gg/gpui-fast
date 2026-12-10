//! Glass: an element's background shows what is painted behind it, blurred,
//! the way iOS draws its controls ("Liquid Glass") and CSS
//! `backdrop-filter: blur() saturate()` draws on the web.
//!
//! The material is the backdrop, blurred ([`Glass::blur`], a standard
//! deviation as CSS takes it), saturated ([`Glass::saturation`]) and
//! lightened or deepened ([`Glass::brightness`]), kept below a lightness
//! where it must stay dark under light text ([`Glass::max_lightness`]), bent
//! outward along the element's rounded edge ([`Glass::refraction`]) and lit
//! by a thin rim brighter where the edge faces the light, which comes from
//! the top and the start side ([`Glass::rim`]). The element's own background
//! is the tint, painted over the material as it always is; the material
//! fades with the element's opacity.
//!
//! What "behind" means is paint order: everything painted before the
//! element, within its reach (its bounds grown by what the blur and the
//! bending read, inside its content mask), and nothing painted after it. The
//! element's own drop shadows are painted after the backdrop is read and
//! before the material, so a shadowed glass is not greyed by its own shadow
//! and its shadow still shows around it, as CSS draws `box-shadow` with
//! `backdrop-filter`.
//!
//! An element with glass paints two polychrome sprites whose texture ids lie
//! in a range no atlas allocates ([`GLASS_TEXTURE_BASE`]), the way scroll
//! layer tiles and rounded clips travel through the scene:
//!
//! - the *capture*, before the drop shadows, whose bounds are the region the
//!   glass reads. Its place in the drawing order is past everything painted
//!   before it over that region, and before everything painted after it
//!   there, so the renderer reads the region when it reaches the sprite.
//!   It draws nothing.
//! - the *composite*, after the drop shadows: the element's bounds, content
//!   mask and corner radii, with the material's parameters in the sprite's
//!   tile, which nothing else reads for these ids. The renderer draws the
//!   material there from what the capture read.
//!
//! An element marked as a backdrop area ([`GlassStyled::glass_backdrop_area`],
//! an app's content under its own title bar) bounds what a glass painted
//! wholly inside it reads: its reach stops at the area's edge, where the
//! blur mirrors, so a header under a title bar picks up nothing of the title
//! bar's colours, as CSS reads only inside a `backdrop-filter`'s own box.
//! A glass reaching out of the area (a menu over the title bar) reads as
//! before.
//!
//! Both are plain sprites, so they survive what the scene does to primitives
//! (retained views replayed, scroll layers translating and clipping them,
//! rounded clips moving them into a scene of their own) as any sprite does.
//! Only Direct3D 11 (`gpui_windows`) draws them; other platforms get neither
//! sprite and show the tint alone.

use crate::{
    AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, ContentMask, Corners, DevicePixels,
    Pixels, PolychromeSprite, ScaledPixels, Style, Styled, TileId, Window, WindowId, point, px,
    size,
};
use collections::FxHashMap;
use refineable::Refineable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

/// The texture id of a glass capture sprite; a composite's is one past it.
/// Above the dynamic textures' range (`0xE000_0000`), the scroll layer
/// tiles' (`0xF000_0000`) and the rounded clips' (`0xF100_0000` and up).
pub const GLASS_TEXTURE_BASE: u32 = 0xF800_0000;
const CAPTURE_INDEX: u32 = GLASS_TEXTURE_BASE;
const COMPOSITE_INDEX: u32 = GLASS_TEXTURE_BASE + 1;

/// Fixed point of the lengths and factors carried in a sprite's tile.
const LENGTH_SCALE: f32 = 256.0;
const FACTOR_SCALE: f32 = 1000.0;
/// The widest blur, in device pixels, the renderer is asked for.
const MAX_SIGMA: f32 = 256.0;
/// The widest band of bending, in device pixels.
const MAX_REFRACTION_WIDTH: f32 = 128.0;
/// A pixel more of backdrop read past what the blur and the bending reach,
/// for the last bilinear tap.
const REACH_MARGIN: f32 = 2.0;
/// A composite's tile id: the rim's strength in its low bits, then whether
/// the light comes from the right, then the brightness, then the ceiling.
const RIM_BITS: u32 = 0x3FF;
const RTL_FLAG: u32 = 1 << 10;
const BRIGHTNESS_SHIFT: u32 = 11;
const BRIGHTNESS_BITS: u32 = 0x7FF;
const CEILING_SHIFT: u32 = 22;
/// How wide the rim is, in pixels.
const RIM_WIDTH: f32 = 1.0;

/// The glass material of an element: see the module documentation. Set it
/// through [`GlassStyled`]; each field refines on its own, so a hover style
/// that changes the blur keeps the saturation.
#[derive(Refineable, Clone, Copy, Debug, PartialEq)]
#[refineable(Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Glass {
    /// How much the backdrop is blurred: the standard deviation of the
    /// Gaussian, as CSS `backdrop-filter: blur()` takes it. Zero: none.
    pub blur: Pixels,
    /// How saturated the blurred backdrop is made: 1 leaves it, 1.8 is the
    /// iOS look, 0 is grey. Chroma is scaled in Oklab, so hues hold.
    pub saturation: f32,
    /// How light the blurred backdrop is made: its Oklab lightness is
    /// scaled by this and its chroma kept (as far as sRGB holds it), so 0.7
    /// deepens colours for dark glass where a dark tint, or CSS
    /// `brightness()`, would grey them (orange to amber, not to brown), and
    /// 1.1 lifts them for light glass. 1 leaves it.
    pub brightness: f32,
    /// The lightest the material gets, in Oklab lightness (0 black, 1
    /// white): lighter parts of the backdrop are brought down to it softly,
    /// darker ones are left alone, and colours keep their chroma. Dark glass
    /// under light text sets it so a white picture behind it still reads as
    /// dark, which iOS does by adapting its material. 1 leaves it.
    pub max_lightness: f32,
    /// How strongly the backdrop bends outward near the rounded edge, from 0
    /// (flat, frosted) to 1 (the backdrop at the edge comes from a band
    /// width beyond it). This is what reads as glass rather than plastic.
    pub refraction: f32,
    /// How wide the bending band along the edge is; zero picks one from the
    /// element's size.
    pub refraction_width: Pixels,
    /// How bright the one pixel rim along the edge is, from 0 to 1. It is
    /// brightest where the edge faces the light, which comes from the top
    /// and the start side (the right in a right-to-left layout).
    pub rim: f32,
    /// Not a material: this element is a backdrop area, so a glass painted
    /// wholly inside its bounds reads nothing past them. Set it through
    /// [`GlassStyled::glass_backdrop_area`]; [`GlassStyled::glass`] leaves
    /// it as it is.
    pub backdrop_area: bool,
}

impl Default for Glass {
    fn default() -> Self {
        Glass {
            blur: px(0.),
            saturation: 1.,
            brightness: 1.,
            max_lightness: 1.,
            refraction: 0.,
            refraction_width: px(0.),
            rim: 0.,
            backdrop_area: false,
        }
    }
}

impl Glass {
    /// Glass for bars and panels (a header, a message box, menus, dialogs):
    /// a soft blur, iOS's saturation, a little bending and a faint rim.
    pub fn regular() -> Glass {
        Glass {
            blur: px(14.),
            saturation: 1.8,
            brightness: 1.,
            max_lightness: 1.,
            refraction: 0.35,
            refraction_width: px(0.),
            rim: 0.55,
            backdrop_area: false,
        }
    }

    /// Clearer glass for small controls over busy content (a toolbar, a
    /// floating button): less blur, more bending, a brighter rim.
    pub fn clear() -> Glass {
        Glass {
            blur: px(5.),
            saturation: 1.6,
            brightness: 1.,
            max_lightness: 1.,
            refraction: 0.6,
            refraction_width: px(0.),
            rim: 0.8,
            backdrop_area: false,
        }
    }

    /// Whether the material shows anything at all.
    pub fn is_visible(&self) -> bool {
        self.blur > px(0.)
            || self.refraction > 0.
            || self.rim > 0.
            || (self.saturation - 1.).abs() > f32::EPSILON
            || (self.brightness - 1.).abs() > f32::EPSILON
            || self.max_lightness < 1.
    }
}

/// Glass on any styled element: `div().backdrop_blur(px(24.)).backdrop_saturation(1.8)`.
pub trait GlassStyled: Styled + Sized {
    /// Blurs what is painted behind this element, as CSS `backdrop-filter:
    /// blur()`: `blur` is the Gaussian's standard deviation.
    fn backdrop_blur(mut self, blur: impl Into<Pixels>) -> Self {
        self.style().glass.blur = Some(blur.into());
        self
    }

    /// Saturates the blurred backdrop: 1 leaves it as it is, 1.8 is iOS's.
    fn backdrop_saturation(mut self, saturation: f32) -> Self {
        self.style().glass.saturation = Some(saturation);
        self
    }

    /// Lightens (above 1) or deepens (below 1) the blurred backdrop, keeping
    /// its chroma: see [`Glass::brightness`].
    fn backdrop_brightness(mut self, brightness: f32) -> Self {
        self.style().glass.brightness = Some(brightness);
        self
    }

    /// Keeps the blurred backdrop at or below this Oklab lightness, softly:
    /// see [`Glass::max_lightness`].
    fn backdrop_max_lightness(mut self, lightness: f32) -> Self {
        self.style().glass.max_lightness = Some(lightness);
        self
    }

    /// Bends the backdrop outward near the rounded edge, from 0 to 1.
    fn glass_refraction(mut self, strength: f32) -> Self {
        self.style().glass.refraction = Some(strength);
        self
    }

    /// How wide the band along the edge that bends the backdrop is.
    fn glass_refraction_width(mut self, width: impl Into<Pixels>) -> Self {
        self.style().glass.refraction_width = Some(width.into());
        self
    }

    /// Lights a one pixel rim along the edge, from 0 to 1.
    fn glass_rim(mut self, strength: f32) -> Self {
        self.style().glass.rim = Some(strength);
        self
    }

    /// Makes this element a backdrop area: a glass painted wholly inside it
    /// reads what is behind it only within this element's bounds, its blur
    /// mirrored at their edge, so nothing painted around the area (a title
    /// bar above an app's content) shows in it. A glass reaching out of the
    /// area reads as any other. The area is the last one painted in the
    /// window: mark one element, painted on every frame (an app's content
    /// under its title bar).
    fn glass_backdrop_area(mut self) -> Self {
        self.style().glass.backdrop_area = Some(true);
        self
    }

    /// Sets every part of the material at once ([`Glass::regular`], [`Glass::clear`]).
    fn glass(mut self, glass: Glass) -> Self {
        let refinement = &mut self.style().glass;
        refinement.blur = Some(glass.blur);
        refinement.saturation = Some(glass.saturation);
        refinement.brightness = Some(glass.brightness);
        refinement.max_lightness = Some(glass.max_lightness);
        refinement.refraction = Some(glass.refraction);
        refinement.refraction_width = Some(glass.refraction_width);
        refinement.rim = Some(glass.rim);
        self
    }
}

impl<T: Styled + Sized> GlassStyled for T {}

/// A glass element being painted, in device pixels.
struct Painted {
    /// The element's bounds, snapped as its background quad is.
    bounds: Bounds<ScaledPixels>,
    content_mask: ContentMask<ScaledPixels>,
    /// The region the glass reads: its bounds grown by what the blur and the
    /// bending reach, within its content mask.
    region: Bounds<ScaledPixels>,
    sigma: f32,
    saturation: f32,
    brightness: f32,
    max_lightness: f32,
    refraction: f32,
    refraction_width: f32,
    rim: f32,
    rim_width: f32,
    rtl: bool,
    opacity: f32,
}

impl Painted {
    fn new(style: &Style, bounds: Bounds<Pixels>, window: &Window) -> Option<Painted> {
        if !cfg!(target_os = "windows") {
            return None;
        }
        Painted::of(
            &style.glass,
            window.snap_bounds(bounds),
            window.snapped_content_mask(),
            backdrop_area(window),
            window.scale_factor(),
            style.direction.is_rtl(),
            window.element_opacity(),
        )
    }

    /// The glass of `bounds` within `content_mask`, both snapped to device
    /// pixels, at `scale` device pixels a pixel, in the window's backdrop
    /// area `backdrop` if it has one.
    fn of(
        glass: &Glass,
        bounds: Bounds<ScaledPixels>,
        content_mask: ContentMask<ScaledPixels>,
        backdrop: Option<Bounds<ScaledPixels>>,
        scale: f32,
        rtl: bool,
        opacity: f32,
    ) -> Option<Painted> {
        if !glass.is_visible() || opacity <= 0. {
            return None;
        }
        let visible = bounds.intersect(&content_mask.bounds);
        if visible.size.width.0 <= 0. || visible.size.height.0 <= 0. {
            return None;
        }
        let sigma = (glass.blur.0 * scale).clamp(0., MAX_SIGMA);
        let refraction = glass.refraction.clamp(0., 1.);
        let refraction_width = if glass.refraction_width > px(0.) {
            glass.refraction_width.0 * scale
        } else {
            let side = bounds.size.width.0.min(bounds.size.height.0);
            (0.35 * side).clamp(4. * scale, 20. * scale)
        };
        let refraction_width = refraction_width.clamp(0., MAX_REFRACTION_WIDTH);
        let reach = (3. * sigma).ceil() + (refraction * refraction_width).ceil() + REACH_MARGIN;
        let region = Bounds::from_corners(
            point(
                ScaledPixels(visible.left().0 - reach),
                ScaledPixels(visible.top().0 - reach),
            ),
            point(
                ScaledPixels(visible.right().0 + reach),
                ScaledPixels(visible.bottom().0 + reach),
            ),
        )
        .intersect(&content_mask.bounds);
        let region = within_backdrop(region, visible, backdrop);
        Some(Painted {
            bounds,
            content_mask,
            region,
            sigma,
            saturation: glass.saturation.clamp(0., 8.),
            brightness: glass.brightness.clamp(0., 2.),
            max_lightness: glass.max_lightness.clamp(0., 1.),
            refraction,
            refraction_width,
            rim: glass.rim.clamp(0., 1.),
            rim_width: RIM_WIDTH * scale,
            rtl,
            opacity: opacity.min(1.),
        })
    }

    fn capture(&self) -> PolychromeSprite {
        PolychromeSprite {
            order: 0,
            pad: 0,
            grayscale: false.into(),
            // Never an occluder, never drawn.
            opacity: 0.,
            bounds: self.region,
            content_mask: ContentMask {
                bounds: self.region,
            },
            corner_radii: Corners::default(),
            tile: tile(
                CAPTURE_INDEX,
                0,
                0,
                [
                    fixed(self.sigma, LENGTH_SCALE),
                    fixed(self.saturation, FACTOR_SCALE),
                    fixed(self.brightness, FACTOR_SCALE),
                    fixed(self.max_lightness, FACTOR_SCALE),
                ],
            ),
        }
    }

    fn composite(&self, corner_radii: Corners<ScaledPixels>) -> PolychromeSprite {
        let rim = fixed(self.rim, FACTOR_SCALE) as u32 & RIM_BITS;
        let brightness =
            (fixed(self.brightness, FACTOR_SCALE) as u32 & BRIGHTNESS_BITS) << BRIGHTNESS_SHIFT;
        let ceiling = (fixed(self.max_lightness, FACTOR_SCALE) as u32) << CEILING_SHIFT;
        PolychromeSprite {
            order: 0,
            pad: 0,
            grayscale: false.into(),
            opacity: self.opacity,
            bounds: self.bounds,
            content_mask: self.content_mask,
            corner_radii,
            tile: tile(
                COMPOSITE_INDEX,
                rim | brightness | ceiling | if self.rtl { RTL_FLAG } else { 0 },
                fixed(self.rim_width, LENGTH_SCALE) as u32,
                [
                    fixed(self.sigma, LENGTH_SCALE),
                    fixed(self.saturation, FACTOR_SCALE),
                    fixed(self.refraction, FACTOR_SCALE),
                    fixed(self.refraction_width, LENGTH_SCALE),
                ],
            ),
        }
    }
}

fn fixed(value: f32, scale: f32) -> i32 {
    (value * scale).round() as i32
}

fn tile(index: u32, tile_id: u32, padding: u32, [a, b, c, d]: [i32; 4]) -> AtlasTile {
    AtlasTile {
        texture_id: AtlasTextureId {
            index,
            kind: AtlasTextureKind::Polychrome,
        },
        tile_id: TileId(tile_id),
        padding,
        bounds: Bounds {
            origin: point(DevicePixels(a), DevicePixels(b)),
            size: size(DevicePixels(c), DevicePixels(d)),
        },
    }
}

/// The region a glass whose visible part is `visible` reads, `region`, kept
/// inside the backdrop area `backdrop` when the glass lies wholly in it.
fn within_backdrop(
    region: Bounds<ScaledPixels>,
    visible: Bounds<ScaledPixels>,
    backdrop: Option<Bounds<ScaledPixels>>,
) -> Bounds<ScaledPixels> {
    match backdrop {
        Some(area)
            if area.left() <= visible.left()
                && area.top() <= visible.top()
                && visible.right() <= area.right()
                && visible.bottom() <= area.bottom() =>
        {
            region.intersect(&area)
        }
        _ => region,
    }
}

thread_local! {
    /// Each window's backdrop area, in device pixels, as last painted.
    static BACKDROP_AREAS: RefCell<FxHashMap<WindowId, Bounds<ScaledPixels>>> =
        RefCell::new(FxHashMap::default());
}

/// The backdrop area last painted in `window`.
fn backdrop_area(window: &Window) -> Option<Bounds<ScaledPixels>> {
    let id = window.handle.window_id();
    BACKDROP_AREAS.with(|areas| areas.borrow().get(&id).copied())
}

/// `Style::paint`'s hook before the element's drop shadows: where the glass
/// reads what is behind it. An element marked as a backdrop area notes its
/// bounds here, before its children paint.
pub(crate) fn capture(style: &Style, bounds: Bounds<Pixels>, window: &mut Window) {
    if style.glass.backdrop_area {
        let id = window.handle.window_id();
        let area = window.snap_bounds(bounds);
        BACKDROP_AREAS.with(|areas| areas.borrow_mut().insert(id, area));
    }
    let Some(painted) = Painted::new(style, bounds, window) else {
        return;
    };
    // Inside a scroll layer's content, the glass would be drawn into the
    // layer's tiles, which hold that content alone: the container is kept
    // off its layer from the next frame on, as for an anchored element.
    crate::fast::layers::invalidate::note_uncarried(window);
    window.next_frame.scene.insert_primitive(painted.capture());
}

/// `Style::paint`'s hook after the element's drop shadows: the material,
/// under the element's background.
pub(crate) fn composite(
    style: &Style,
    bounds: Bounds<Pixels>,
    corner_radii: Corners<Pixels>,
    window: &mut Window,
) {
    let Some(painted) = Painted::new(style, bounds, window) else {
        return;
    };
    let corner_radii = corner_radii.scale(window.scale_factor());
    window
        .next_frame
        .scene
        .insert_primitive(painted.composite(corner_radii));
}

/// The capture and composite sprites an element with `glass` paints over
/// `bounds` within `content_mask` (device pixels, snapped), for renderers'
/// tests; `None` when the glass shows nothing.
#[doc(hidden)]
pub fn glass_sprites(
    glass: &Glass,
    bounds: Bounds<ScaledPixels>,
    content_mask: ContentMask<ScaledPixels>,
    corner_radii: Corners<ScaledPixels>,
    scale: f32,
    rtl: bool,
) -> Option<[PolychromeSprite; 2]> {
    glass_sprites_in(glass, bounds, content_mask, None, corner_radii, scale, rtl)
}

/// [`glass_sprites`] in a window whose backdrop area is `backdrop`.
#[doc(hidden)]
pub fn glass_sprites_in(
    glass: &Glass,
    bounds: Bounds<ScaledPixels>,
    content_mask: ContentMask<ScaledPixels>,
    backdrop: Option<Bounds<ScaledPixels>>,
    corner_radii: Corners<ScaledPixels>,
    scale: f32,
    rtl: bool,
) -> Option<[PolychromeSprite; 2]> {
    let painted = Painted::of(glass, bounds, content_mask, backdrop, scale, rtl, 1.)?;
    Some([painted.capture(), painted.composite(corner_radii)])
}

/// What a glass sprite asks the renderer for: see the module documentation.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub enum GlassPass {
    /// Read the backdrop over `region`, blur it, saturate it and change its
    /// lightness.
    Capture {
        /// The region to read, in the target's device pixels.
        region: Bounds<ScaledPixels>,
        /// The blur's standard deviation, in device pixels.
        sigma: f32,
        /// See [`Glass::saturation`].
        saturation: f32,
        /// See [`Glass::brightness`].
        brightness: f32,
        /// See [`Glass::max_lightness`].
        max_lightness: f32,
    },
    /// Draw the material.
    Composite(GlassComposite),
}

/// The material a composite sprite draws, in device pixels.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct GlassComposite {
    /// The element's bounds.
    pub bounds: Bounds<ScaledPixels>,
    /// The clip the material is drawn within.
    pub content_mask: ContentMask<ScaledPixels>,
    /// The element's corner radii.
    pub corner_radii: Corners<ScaledPixels>,
    /// The element's opacity: how much the material replaces what is under it.
    pub opacity: f32,
    /// The blur and saturation of the capture it is drawn from.
    pub sigma: f32,
    /// See [`Glass::saturation`].
    pub saturation: f32,
    /// See [`Glass::brightness`].
    pub brightness: f32,
    /// See [`Glass::max_lightness`].
    pub max_lightness: f32,
    /// See [`Glass::refraction`].
    pub refraction: f32,
    /// The bending band's width.
    pub refraction_width: f32,
    /// See [`Glass::rim`].
    pub rim: f32,
    /// How wide the rim is.
    pub rim_width: f32,
    /// Whether the light comes from the top right rather than the top left.
    pub rtl: bool,
}

/// Whether sprites of `texture` are glass sprites.
#[doc(hidden)]
pub fn is_glass_texture(texture: AtlasTextureId) -> bool {
    texture.kind == AtlasTextureKind::Polychrome
        && (texture.index == CAPTURE_INDEX || texture.index == COMPOSITE_INDEX)
}

/// What a glass sprite asks for, or `None` for any other sprite.
#[doc(hidden)]
pub fn glass_pass(sprite: &PolychromeSprite) -> Option<GlassPass> {
    let tile = &sprite.tile;
    if !is_glass_texture(tile.texture_id) {
        return None;
    }
    let length = |value: DevicePixels| value.0 as f32 / LENGTH_SCALE;
    let factor = |value: DevicePixels| value.0 as f32 / FACTOR_SCALE;
    let sigma = length(tile.bounds.origin.x);
    if tile.texture_id.index == CAPTURE_INDEX {
        return Some(GlassPass::Capture {
            region: sprite.bounds.intersect(&sprite.content_mask.bounds),
            sigma,
            saturation: factor(tile.bounds.origin.y),
            brightness: factor(tile.bounds.size.width),
            max_lightness: factor(tile.bounds.size.height),
        });
    }
    Some(GlassPass::Composite(GlassComposite {
        bounds: sprite.bounds,
        content_mask: sprite.content_mask,
        corner_radii: sprite.corner_radii,
        opacity: sprite.opacity,
        sigma,
        saturation: factor(tile.bounds.origin.y),
        refraction: factor(tile.bounds.size.width),
        refraction_width: length(tile.bounds.size.height),
        brightness: ((tile.tile_id.0 >> BRIGHTNESS_SHIFT) & BRIGHTNESS_BITS) as f32 / FACTOR_SCALE,
        max_lightness: (tile.tile_id.0 >> CEILING_SHIFT) as f32 / FACTOR_SCALE,
        rim: (tile.tile_id.0 & RIM_BITS) as f32 / FACTOR_SCALE,
        rim_width: tile.padding as f32 / LENGTH_SCALE,
        rtl: tile.tile_id.0 & RTL_FLAG != 0,
    }))
}
