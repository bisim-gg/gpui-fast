//! Paint a short label in a gradient or with a glow. The child is measured,
//! shaped, selected and hit tested by the ordinary text path. Only replace
//! its monochrome ink, after alignment, visual ordering and truncation.
//! Colour emoji and decorations keep their own painters.

use crate::{
    AnyElement, App, Bounds, Corners, DecorationRun, DevicePixels, Element, ElementId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, LineLayout, Pixels, PlatformAtlas,
    Point, RenderGlyphParams, RenderImage, RenderImageParams, Rgba, Size, Window, point, px,
};
use image::{Frame, GrayImage, RgbaImage, imageops::fast_blur};
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Paint to apply to a single-colour label, using its normal foreground.
/// Colours are 24-bit RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextEffect {
    /// From the foreground on the physical left to this colour on the right.
    Gradient {
        /// Colour of the right stop.
        end: u32,
    },
    /// Behind the solid foreground, two shadows on dark backgrounds, one
    /// fainter shadow on light backgrounds.
    Glow {
        /// Colour of the shadows.
        shadow: u32,
        /// Whether the ground is dark.
        dark: bool,
    },
}

/// Paint the text of a short label with an effect. Wrapped lines, mixed
/// colours, highlighted text and labels too large for the mask keep their
/// usual paint. Wrap the text itself, leaving menus and other children out.
pub fn text_effect(effect: TextEffect, child: impl IntoElement) -> AnyElement {
    Label {
        effect,
        child: child.into_any_element(),
    }
    .into_any()
}

struct Label {
    effect: TextEffect,
    child: AnyElement,
}

thread_local! {
    static ACTIVE: Cell<Option<TextEffect>> = const { Cell::new(None) };
    static LIVE: Cell<usize> = const { Cell::new(0) };
}

struct Restore(Option<TextEffect>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

impl Element for Label {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let _restore = Restore(ACTIVE.replace(Some(self.effect)));
        self.child.paint(window, cx);
    }
}

// Bound both the work on a cache miss (including overlapping marks) and
// live storage across all labels on the UI thread. One byte per pixel for
// the temporary masks. Four bytes in each of the image and the atlas.
const MAX_PIXELS: usize = 128 * 1024;
const MAX_GLYPHS: usize = 128;
const MAX_BYTES: usize = 12 * 1024 * 1024;

struct Reservation(usize);

impl Reservation {
    fn acquire(bytes: usize) -> Option<Self> {
        let used = LIVE.get().checked_add(bytes)?;
        if used > MAX_BYTES {
            return None;
        }
        LIVE.set(used);
        Some(Self(bytes))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        LIVE.set(LIVE.get() - self.0);
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Glyph {
    params: RenderGlyphParams,
    origin: Point<i32>,
}

#[derive(PartialEq, Eq, Hash)]
struct Ink {
    effect: TextEffect,
    foreground: [u8; 3],
    width: i32,
    glyphs: Vec<Glyph>,
}

impl Ink {
    fn placed(
        effect: TextEffect,
        layout: &LineLayout,
        baseline: Point<Pixels>,
        runs: &[DecorationRun],
        scale: f32,
        dilation: u8,
    ) -> Option<(Self, Point<i32>)> {
        let color = runs.first()?.color;
        let width = layout.width.0 * scale;
        let em = layout.font_size.0 * scale;
        if color.a != 1.
            || runs
                .iter()
                .any(|run| run.color != color || run.background_color.is_some())
            || !(1.0..=4096.).contains(&width)
            || !(1.0..=96.).contains(&em)
            || crate::bisim::chips::in_layout(layout)
        {
            return None;
        }
        let count = layout
            .runs
            .iter()
            .map(|run| run.glyphs.len())
            .sum::<usize>();
        if count > MAX_GLYPHS {
            return None;
        }
        let rgba = Rgba::from(color);
        let foreground = [rgba.b, rgba.g, rgba.r].map(|v| (v * 255.).round() as u8);
        let anchor = baseline.scale(scale).map(|n| n.0.floor() as i32);
        let mut glyphs = Vec::with_capacity(count);
        for run in &layout.runs {
            for glyph in &run.glyphs {
                if glyph.is_emoji {
                    continue;
                }
                let (origin, subpixel_variant) =
                    crate::fast::glyphs::quantize_origin((baseline + glyph.position).scale(scale));
                glyphs.push(Glyph {
                    params: RenderGlyphParams {
                        font_id: run.font_id,
                        glyph_id: glyph.id,
                        font_size: layout.font_size,
                        subpixel_variant,
                        scale_factor: scale,
                        is_emoji: false,
                        subpixel_rendering: false,
                        dilation,
                    },
                    origin: point(
                        (origin.x.0 as i32).checked_sub(anchor.x)?,
                        (origin.y.0 as i32).checked_sub(anchor.y)?,
                    ),
                });
            }
        }
        if glyphs.is_empty() {
            return None;
        }
        Some((
            Self {
                effect,
                foreground,
                width: width.round() as i32,
                glyphs,
            },
            anchor,
        ))
    }

    fn em(&self) -> f32 {
        let params = &self.glyphs[0].params;
        params.font_size.0 * params.scale_factor
    }

    // Measure first so even a bad platform result cannot cause an enormous
    // mask allocation. The same glyph can have a negative bearing or stand
    // above or below the baseline, including marks on an RTL run.
    fn raster(
        &self,
        mut measure: impl FnMut(&RenderGlyphParams) -> Option<Bounds<DevicePixels>>,
        mut draw: impl FnMut(&RenderGlyphParams) -> Option<(Size<DevicePixels>, Vec<u8>)>,
    ) -> Option<Raster> {
        let mut pieces = Vec::with_capacity(self.glyphs.len());
        let mut remaining = MAX_PIXELS;
        let (mut left, mut top) = (i32::MAX, i32::MAX);
        let (mut right, mut bottom) = (i32::MIN, i32::MIN);
        for glyph in &self.glyphs {
            let bounds = measure(&glyph.params)?;
            let (w, h) = (bounds.size.width.0, bounds.size.height.0);
            if w == 0 || h == 0 {
                continue;
            }
            remaining = remaining.checked_sub(area(w, h)?)?;
            let x = glyph.origin.x.checked_add(bounds.origin.x.0)?;
            let y = glyph.origin.y.checked_add(bounds.origin.y.0)?;
            left = left.min(x);
            top = top.min(y);
            right = right.max(x.checked_add(w)?);
            bottom = bottom.max(y.checked_add(h)?);
            pieces.push((&glyph.params, x, y, bounds.size));
        }
        if pieces.is_empty() {
            return None;
        }
        // CSS text-shadow blur radius is twice sigma. Leave three sigma
        // of zero coverage around the ink for the wider blur.
        let pad = match self.effect {
            TextEffect::Gradient { .. } => 0,
            TextEffect::Glow { dark, .. } => (3. * wide_sigma(self.em(), dark)).ceil() as i32 + 1,
        };
        left = left.checked_sub(pad)?;
        top = top.checked_sub(pad)?;
        let width = right.checked_add(pad)?.checked_sub(left)?;
        let height = bottom.checked_add(pad)?.checked_sub(top)?;
        let pixels = area(width, height)?;
        let storage = Reservation::acquire(
            pixels * 8 + self.glyphs.capacity() * size_of::<Glyph>() + size_of::<Stamp>(),
        )?;
        let mut mask = GrayImage::new(width as u32, height as u32);
        let rows: &mut [u8] = mask.as_mut();
        for (params, x, y, expected) in pieces {
            let (actual, coverage) = draw(params)?;
            let w = expected.width.0 as usize;
            if actual != expected || coverage.len() != w * expected.height.0 as usize {
                return None;
            }
            let mut start = ((y - top) * width + (x - left)) as usize;
            for row in coverage.chunks_exact(w) {
                for (dst, src) in rows[start..start + w].iter_mut().zip(row) {
                    *dst = over(*src, *dst);
                }
                start += width as usize;
            }
        }
        let bgra = self.tint(mask, left);
        Some(Raster {
            offset: point(left, top),
            image: Arc::new(RenderImage::new([Frame::new(bgra)])),
            _storage: storage,
        })
    }

    fn tint(&self, mask: GrayImage, left: i32) -> RgbaImage {
        let (width, height) = mask.dimensions();
        // RenderImage takes straight BGRA in image's four-channel buffer.
        let mut result = RgbaImage::new(width, height);
        let bytes: &mut [u8] = result.as_mut();
        match self.effect {
            TextEffect::Gradient { end } => {
                let end = bgr(end);
                for (i, (out, &alpha)) in bytes.chunks_exact_mut(4).zip(mask.as_raw()).enumerate() {
                    let x = left + (i as u32 % width) as i32;
                    let t = ((x as f32 + 0.5) / self.width as f32).clamp(0., 1.);
                    out.copy_from_slice(&mix(self.foreground, end, t, alpha));
                }
            }
            TextEffect::Glow { shadow, dark } => {
                let shadow = bgr(shadow);
                let wide = fast_blur(&mask, wide_sigma(self.em(), dark));
                let narrow = dark.then(|| fast_blur(&mask, self.em() * 0.12 / 2.));
                for (i, (out, &ink)) in bytes.chunks_exact_mut(4).zip(mask.as_raw()).enumerate() {
                    let halo = match &narrow {
                        Some(narrow) => over(narrow.as_raw()[i], wide.as_raw()[i]),
                        None => ((wide.as_raw()[i] as u16 * 2 + 2) / 5) as u8,
                    };
                    let alpha = over(ink, halo);
                    let t = ink as f32 / alpha.max(1) as f32;
                    out.copy_from_slice(&mix(shadow, self.foreground, t, alpha));
                }
            }
        }
        result
    }
}

fn area(width: i32, height: i32) -> Option<usize> {
    if !(1..=4096).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let pixels = (width * height) as usize;
    (pixels <= MAX_PIXELS).then_some(pixels)
}

fn wide_sigma(em: f32, dark: bool) -> f32 {
    em * if dark { 0.45 } else { 0.35 } / 2.
}

fn over(front: u8, back: u8) -> u8 {
    front + (((255 - front as u16) * back as u16 + 127) / 255) as u8
}

fn bgr(rgb: u32) -> [u8; 3] {
    [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8]
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32, alpha: u8) -> [u8; 4] {
    let channel = |i: usize| (a[i] as f32 * (1. - t) + b[i] as f32 * t).round() as u8;
    [channel(0), channel(1), channel(2), alpha]
}

struct Raster {
    offset: Point<i32>,
    image: Arc<RenderImage>,
    _storage: Reservation,
}

// Element state lives exactly as long as the label is drawn, including
// retained frames. The atlas otherwise outlives our last reference.
struct Stamp {
    ink: Ink,
    raster: Raster,
    atlas: Arc<dyn PlatformAtlas>,
}

impl Drop for Stamp {
    fn drop(&mut self) {
        self.atlas.remove(
            &RenderImageParams {
                image_id: self.raster.image.id,
                frame_index: 0,
            }
            .into(),
        );
    }
}

impl Stamp {
    fn paint(&self, anchor: Point<i32>, window: &mut Window) -> bool {
        let scale = window.scale_factor();
        let offset = self.raster.offset;
        let origin = point(
            px((anchor.x as f32 + offset.x as f32) / scale),
            px((anchor.y as f32 + offset.y as f32) / scale),
        );
        let image = &self.raster.image;
        let dimensions = image.size(0).map(|n| px(n.0 as f32 / scale));
        let bounds = Bounds::new(origin, dimensions);
        window
            .paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false)
            .is_ok()
    }
}

/// What is left to paint for the line's monochrome glyphs.
pub(crate) enum Paint {
    Glyphs,
    AlreadyPainted,
}

#[inline]
pub(crate) fn paint(
    layout: &LineLayout,
    baseline: Point<Pixels>,
    runs: &[DecorationRun],
    wrapped: bool,
    window: &mut Window,
) -> Paint {
    let Some(effect) = ACTIVE.get() else {
        return Paint::Glyphs;
    };
    if wrapped || runs.is_empty() {
        return Paint::Glyphs;
    }
    let dilation = window.text_system().glyph_dilation_for_color(runs[0].color);
    let Some((ink, anchor)) = Ink::placed(
        effect,
        layout,
        baseline,
        runs,
        window.scale_factor(),
        dilation,
    ) else {
        return Paint::Glyphs;
    };
    let mut hasher = DefaultHasher::new();
    ink.hash(&mut hasher);
    let key = ElementId::NamedInteger("bisim-label-ink".into(), hasher.finish());
    window.with_global_id(key, |id, window| {
        window.with_element_state(id, |cached: Option<Option<Stamp>>, window| {
            let stamp = if let Some(stamp) = cached.flatten() {
                // On a hash collision keep the first label intact.
                if stamp.ink != ink {
                    return (Paint::Glyphs, Some(stamp));
                }
                stamp
            } else {
                let text = window.text_system();
                let Some(raster) = ink.raster(
                    |params| text.raster_bounds(params).ok(),
                    |params| text.rasterize_glyph(params).ok(),
                ) else {
                    return (Paint::Glyphs, None);
                };
                Stamp {
                    ink,
                    raster,
                    atlas: window.sprite_atlas.clone(),
                }
            };
            let paint = if stamp.paint(anchor, window) {
                Paint::AlreadyPainted
            } else {
                Paint::Glyphs
            };
            (paint, Some(stamp))
        })
    })
}

#[cfg(test)]
#[path = "tests/text_effect.rs"]
mod tests;
