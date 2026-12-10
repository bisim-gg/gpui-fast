//! A text run in a size of its own: a font drawn at a fraction of the size the
//! text around it is laid out at, as CSS draws a span with `font-size: 0.85em`
//! (or a face with `size-adjust`). Bisim's messages draw inline code at 0.85
//! of the text and the "(edited)" mark at 0.67, inside wrapped paragraphs that
//! mix Persian and Latin.
//!
//! GPUI lays a line out at one size, and nothing on a run can carry another:
//! GPUI Kit and apps build `TextRun`, `Font`, `LineLayout`, `ShapedRun` and
//! `ShapedGlyph` with exhaustive struct literals, so a new field on any of
//! them would break them. The size therefore travels in the font's identity.
//! [`Font::size_adjust`] names a family that stands for another at a scale (an
//! alias, kept here), and that family resolves to a font id of its own, a
//! *sized* id, which stands for the face at the scale. Every cache key that
//! holds a font run or a font (the line layout cache, recent shapes, numbers,
//! a text measurement's `shapes_as`) tells the sizes apart with no change, and
//! a shaped run carries its sized id through every copy and reordering of a
//! line.
//!
//! The platform never sees a sized id outside `layout_line`: the text system
//! talks to it through [`SizedFonts`], which answers for a sized id as for its
//! face scaled (metrics, advances, bounds, rasterizing at the scaled size), so
//! painting `paint_glyph(run.font_id, layout.font_size)` draws the glyph at
//! its own size with no hook in painting. A platform that can size a range of
//! a line ([`PlatformTextSystem::bisim_sizes_runs`], DirectWrite) gets the
//! sized ids in `layout_line` and resolves them itself
//! ([`sized_face`]); the runs it returns, fallback faces included, are given
//! the sized id of their face at the scale of the text they show. Any other
//! platform gets the faces alone, and the text is laid out and drawn at the
//! element's size, as upstream.
//!
//! The same registry carries a font's letter spacing
//! ([`Font::letter_spacing`], `bisim::letter_spacing`): a family and an id
//! stand for a face at a scale *and* a spacing, so the two compose in either
//! order. The platform never sees the spacing: `layout_line` hands it the ids
//! without it and spaces the glyphs it returns, and every other method
//! answers for the face (at its scale) alone, except `advance`, which adds
//! the spacing to each glyph's advance as CSS does.
//!
//! It carries a run's chip too ([`Font::chip`], `bisim::chips`): a family
//! names a chip's look, and an id a chip (that look on a face at a scale,
//! the chip's own font) and, on a shaped line, which glyphs it holds and
//! which are its padding. Ids with a chip have [`CHIP_BIT`] set, so a line is
//! seen to hold chips without the registry. The platform never sees a chip
//! either: every method answers for the face at its scale.

use crate::{
    Bounds, DefiniteLength, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, Hsla,
    LineLayout, MissingGlyphSink, Pixels, PlatformTextSystem, RenderGlyphParams, Result,
    ShapedGlyph, ShapedRun, SharedString, Size, TextRenderingMode, TextRun, TextStyle, Window,
};
use collections::FxHashMap;
use parking_lot::RwLock;
use smallvec::SmallVec;
use std::{
    borrow::Cow,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU32, Ordering},
    },
};

/// Sized font ids start here. Platform font ids are indices into a table of
/// the fonts a text system loaded, far below it, and a sized id stays below
/// 2^32: `fast::glyphs` packs a font id into the upper half of a `u64`.
const SIZED: usize = 1 << 30;

/// The smallest and largest scale a run may take.
const SCALES: std::ops::RangeInclusive<f32> = 0.05..=20.0;

/// Set in the id of a variant with a chip (`bisim::chips`): its index into
/// the registry is below it.
pub(crate) const CHIP_BIT: usize = 1 << 29;

/// What a sized id stands for besides its face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Variant {
    pub(crate) scale: f32,
    /// Letter spacing in ems.
    pub(crate) spacing: f32,
    /// The chip (`bisim::chips::Chip`, its number plus one), or 0.
    pub(crate) chip: u32,
    /// Which of a chip's paddings a glyph is (`bisim::chips`).
    pub(crate) pad: u8,
}

impl Variant {
    pub(crate) const PLAIN: Variant = Variant {
        scale: 1.0,
        spacing: 0.0,
        chip: 0,
        pad: 0,
    };

    fn key(&self) -> (u32, u32, u32, u8) {
        (
            self.scale.to_bits(),
            self.spacing.to_bits(),
            self.chip,
            self.pad,
        )
    }
}

#[derive(Default)]
struct Registry {
    /// Each sized id's face and variant, by its index (`index`).
    sized: Vec<(FontId, Variant)>,
    /// The sized id of a face in a variant (its `key`).
    ids: FxHashMap<(FontId, (u32, u32, u32, u8)), FontId>,
    /// The families [`Font::size_adjust`], [`Font::letter_spacing`] and
    /// [`Font::chip`] made: each names a family at a scale and a spacing,
    /// with a chip's look (`bisim::chips`, its number plus one, or 0).
    families: FxHashMap<SharedString, (SharedString, f32, f32, u32)>,
    /// The family made for a family at a scale, a spacing and a look, so an
    /// app sizing, spacing or chipping its runs on every frame finds it
    /// without making its name again.
    aliases: FxHashMap<(SharedString, u32, u32, u32), SharedString>,
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(RwLock::default);

/// The largest scale any family was made with, as `f32` bits: text grows its
/// line height only past 1 ([`line_height`]), and an app that never sizes a
/// run up pays nothing for it.
static LARGEST: AtomicU32 = AtomicU32::new(0);

impl Font {
    /// This font drawn at `scale` times the size of the text it is in, as CSS
    /// draws a span with `font-size: <scale>em`: inline code at `0.85`, a
    /// small mark at `0.67`. Give it to a [`TextRun`] for a run in a size of
    /// its own inside a line or a wrapped paragraph.
    ///
    /// The run's glyphs, and the glyphs of any fallback font its text is drawn
    /// in, take the scaled size; they sit on the line's baseline, and the line
    /// keeps the ascent and descent the text at its own size has (a larger run
    /// raises them, and a text element whose line height is relative grows
    /// it). Wrapping, caret positions, hit testing and selections follow the
    /// glyphs where they are laid out.
    ///
    /// The font's `family` becomes a name that stands for the family at the
    /// scale (`"Consolas ×0.85"`); two fonts sized alike are equal. A scale of
    /// 1 gives the font back as it is, and sizing a sized font multiplies the
    /// scales; a letter spacing ([`Font::letter_spacing`]) stays. Only
    /// Windows (DirectWrite) lays a run out in its own size so far; elsewhere
    /// the run takes the size of the text around it.
    pub fn size_adjust(mut self, scale: f32) -> Font {
        if !scale.is_finite() {
            return self;
        }
        let look = family_look(&self.family);
        let (family, own, spacing) =
            family_variant(&self.family).unwrap_or((self.family.clone(), 1.0, 0.0));
        let scale = (own * scale).clamp(*SCALES.start(), *SCALES.end());
        self.family = variant_family(family, scale, spacing, look);
        self
    }
}

/// The family that stands for `family` at `scale`, a letter spacing of
/// `spacing` ems and a chip's look `look` (`bisim::chips`, its number plus
/// one, or 0), made the first time it is asked for: `family` itself at a
/// scale of 1 with no spacing and no look.
pub(crate) fn variant_family(
    family: SharedString,
    scale: f32,
    spacing: f32,
    look: u32,
) -> SharedString {
    // -0.0 is no spacing too, and must not make a family of its own.
    let spacing = if spacing == 0.0 { 0.0 } else { spacing };
    if scale == 1.0 && spacing == 0.0 && look == 0 {
        return family;
    }
    let key = (family, scale.to_bits(), spacing.to_bits(), look);
    if let Some(alias) = REGISTRY.read().aliases.get(&key) {
        return alias.clone();
    }
    let mut name = key.0.to_string();
    if scale != 1.0 {
        name.push_str(&format!(" \u{d7}{scale}"));
    }
    if spacing != 0.0 {
        name.push_str(&format!(" \u{2194}{spacing}em"));
    }
    if look != 0 {
        name.push_str(&format!(" \u{25a2}{look}"));
    }
    let alias = SharedString::from(name);
    let mut registry = REGISTRY.write();
    registry
        .families
        .insert(alias.clone(), (key.0.clone(), scale, spacing, look));
    registry.aliases.insert(key, alias.clone());
    LARGEST.fetch_max(scale.to_bits(), Ordering::Relaxed);
    alias
}

/// The family a sized, spaced or chipped family stands for, its scale and
/// its letter spacing in ems.
pub(crate) fn family_variant(family: &SharedString) -> Option<(SharedString, f32, f32)> {
    REGISTRY
        .read()
        .families
        .get(family)
        .map(|(family, scale, spacing, _)| (family.clone(), *scale, *spacing))
}

/// The chip's look a family carries (`bisim::chips`, its number plus one),
/// or 0.
pub(crate) fn family_look(family: &SharedString) -> u32 {
    REGISTRY
        .read()
        .families
        .get(family)
        .map_or(0, |(_, _, _, look)| *look)
}

/// The family a sized family stands for, and its scale.
fn family_scale(family: &SharedString) -> Option<(SharedString, f32)> {
    family_variant(family).map(|(family, scale, _)| (family, scale))
}

/// The sized id of `face` at `scale`, made the first time it is asked for.
fn sized_id(face: FontId, scale: f32) -> FontId {
    variant_id(face, scale, 0.0)
}

/// The sized id of `face` at `scale` with a letter spacing of `spacing` ems,
/// made the first time it is asked for.
pub(crate) fn variant_id(face: FontId, scale: f32, spacing: f32) -> FontId {
    variant_id_of(
        face,
        Variant {
            scale,
            spacing,
            ..Variant::PLAIN
        },
    )
}

/// The sized id of `face` in `variant`, made the first time it is asked
/// for; `face` itself for a plain variant.
pub(crate) fn variant_id_of(face: FontId, variant: Variant) -> FontId {
    if variant == Variant::PLAIN {
        return face;
    }
    let key = (face, variant.key());
    if let Some(id) = REGISTRY.read().ids.get(&key) {
        return *id;
    }
    let mut registry = REGISTRY.write();
    if let Some(id) = registry.ids.get(&key) {
        return *id;
    }
    let chip = if variant.chip != 0 { CHIP_BIT } else { 0 };
    let id = FontId(SIZED + chip + registry.sized.len());
    registry.sized.push((face, variant));
    registry.ids.insert(key, id);
    id
}

/// Where a sized id's face and variant are kept.
fn index(font_id: FontId) -> Option<usize> {
    (font_id.0 >= SIZED).then(|| (font_id.0 - SIZED) & (CHIP_BIT - 1))
}

/// The face and variant a sized id stands for: the face itself, plain, for
/// any other id.
pub(crate) fn face_variant(font_id: FontId) -> (FontId, Variant) {
    index(font_id)
        .and_then(|index| REGISTRY.read().sized.get(index).copied())
        .unwrap_or((font_id, Variant::PLAIN))
}

/// Whether `font_id` stands for a face with a chip (`bisim::chips`),
/// read without the registry.
pub(crate) fn has_chip(font_id: FontId) -> bool {
    font_id.0 >= SIZED && (font_id.0 - SIZED) & CHIP_BIT != 0
}

/// The face and scale a sized font id stands for, or `None` for any other id.
/// For platform text systems whose `layout_line` sizes runs
/// ([`PlatformTextSystem::bisim_sizes_runs`]).
pub fn sized_face(font_id: FontId) -> Option<(FontId, f32)> {
    let index = index(font_id)?;
    REGISTRY
        .read()
        .sized
        .get(index)
        .map(|(face, variant)| (*face, variant.scale))
}

/// `font_id`'s face: itself, or the face a sized id stands for.
fn face(font_id: FontId) -> FontId {
    sized_face(font_id).map_or(font_id, |(face, _)| face)
}

/// `font_id`'s scale: 1, or the scale of a sized id.
pub(crate) fn scale(font_id: FontId) -> f32 {
    sized_face(font_id).map_or(1.0, |(_, scale)| scale)
}

/// `font_id`'s letter spacing in ems: 0, or the spacing of a sized id.
pub(crate) fn spacing(font_id: FontId) -> f32 {
    face_variant(font_id).1.spacing
}

/// `font_id` as the platform lays it out: without its letter spacing or its
/// chip, its face or its face at its scale.
fn unspaced(font_id: FontId) -> FontId {
    let (face, variant) = face_variant(font_id);
    if variant.spacing == 0.0 && variant.chip == 0 {
        return font_id;
    }
    variant_id_of(
        face,
        Variant {
            scale: variant.scale,
            ..Variant::PLAIN
        },
    )
}

/// A text element's line height, grown for a run sized up: a relative line
/// height (`relative(1.4)`) is taken at the largest run's size, as CSS takes a
/// unitless `line-height` for each inline box, so the line keeps the height
/// its largest run needs. An absolute line height stays.
pub(crate) fn line_height(
    line_height: Pixels,
    style: &TextStyle,
    font_size: Pixels,
    runs: &[TextRun],
    window: &Window,
) -> Pixels {
    if f32::from_bits(LARGEST.load(Ordering::Relaxed)) <= 1.0 {
        return line_height;
    }
    let DefiniteLength::Fraction(_) = style.line_height else {
        return line_height;
    };
    let largest = if runs.is_empty() {
        family_scale(&style.font_family).map_or(1.0, |(_, scale)| scale)
    } else {
        runs.iter()
            .filter_map(|run| family_scale(&run.font.family))
            .map(|(_, scale)| scale)
            .fold(1.0, f32::max)
    };
    if largest <= 1.0 {
        return line_height;
    }
    crate::bisim::snap::unsnapped(
        style
            .line_height
            .to_pixels((font_size * largest).into(), window.rem_size()),
        window,
    )
}

/// The platform's text system, answering for sized font ids. See the module
/// documentation. Every method of [`PlatformTextSystem`] is forwarded here,
/// those with a default body included: one left out would answer with the
/// default rather than the platform.
pub(crate) struct SizedFonts {
    platform: Arc<dyn PlatformTextSystem>,
}

impl SizedFonts {
    /// `platform`, answering for sized font ids.
    pub(crate) fn wrap(platform: Arc<dyn PlatformTextSystem>) -> Arc<dyn PlatformTextSystem> {
        Arc::new(SizedFonts { platform })
    }

    fn face_params(params: &RenderGlyphParams) -> Cow<'_, RenderGlyphParams> {
        match sized_face(params.font_id) {
            Some((face, scale)) => Cow::Owned(RenderGlyphParams {
                font_id: face,
                font_size: params.font_size * scale,
                ..params.clone()
            }),
            None => Cow::Borrowed(params),
        }
    }

    /// `layout_line` for runs with no letter spacing, sized or not.
    fn layout_sized(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        if runs.iter().all(|run| run.font_id.0 < SIZED) {
            return self.platform.layout_line(text, font_size, runs);
        }
        if !self.platform.bisim_sizes_runs() {
            // The platform can't size a range of a line: the line in one
            // size, the element's, as upstream.
            let faces = runs
                .iter()
                .map(|run| FontRun {
                    len: run.len,
                    font_id: face(run.font_id),
                })
                .collect::<SmallVec<[FontRun; 8]>>();
            return self.platform.layout_line(text, font_size, &faces);
        }
        let mut layout = self.platform.layout_line(text, font_size, runs);
        mark_sized_runs(&mut layout, runs);
        layout
    }
}

impl PlatformTextSystem for SizedFonts {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.platform.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.platform.set_missing_glyph_sink(sink)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.platform.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        match family_variant(&descriptor.family) {
            Some((family, scale, spacing)) => {
                let features = if spacing == 0.0 {
                    descriptor.features.clone()
                } else {
                    crate::bisim::letter_spacing::features(&descriptor.features)
                };
                let face = self.platform.font_id(&Font {
                    family,
                    features,
                    ..descriptor.clone()
                })?;
                let look = family_look(&descriptor.family);
                let chip = crate::bisim::chips::chip_of(look, face, scale);
                Ok(variant_id_of(
                    face,
                    Variant {
                        scale,
                        spacing,
                        chip,
                        pad: 0,
                    },
                ))
            }
            None => self.platform.font_id(descriptor),
        }
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        let mut faces = SmallVec::<[FontId; 8]>::new();
        for font_id in font_ids {
            let face = face(*font_id);
            if !faces.contains(&face) {
                faces.push(face);
            }
        }
        self.platform.prewarm_fonts(&faces)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        let Some((face, scale)) = sized_face(font_id) else {
            return self.platform.font_metrics(font_id);
        };
        // Destructured, so that a field upstream adds can't be missed here.
        let FontMetrics {
            units_per_em,
            ascent,
            descent,
            line_gap,
            underline_position,
            underline_thickness,
            cap_height,
            x_height,
            bounding_box,
        } = self.platform.font_metrics(face);
        FontMetrics {
            units_per_em,
            ascent: ascent * scale,
            descent: descent * scale,
            line_gap: line_gap * scale,
            underline_position: underline_position * scale,
            underline_thickness: underline_thickness * scale,
            cap_height: cap_height * scale,
            x_height: x_height * scale,
            bounding_box: scaled_bounds(bounding_box, scale),
        }
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        let bounds = self.platform.typographic_bounds(face(font_id), glyph_id)?;
        Ok(scaled_bounds(bounds, scale(font_id)))
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        let advance = self.platform.advance(face(font_id), glyph_id)?;
        let scale = scale(font_id);
        let spacing = match spacing(font_id) {
            0.0 => 0.0,
            spacing => {
                spacing * scale * self.platform.font_metrics(face(font_id)).units_per_em as f32
            }
        };
        Ok(Size {
            width: advance.width * scale + spacing,
            height: advance.height * scale,
        })
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.platform.glyph_for_char(face(font_id), ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.platform
            .glyph_raster_bounds(&SizedFonts::face_params(params))
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.platform
            .rasterize_glyph(&SizedFonts::face_params(params), raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        if runs.iter().all(|run| {
            let variant = face_variant(run.font_id).1;
            variant.spacing == 0.0 && variant.chip == 0
        }) {
            return self.layout_sized(text, font_size, runs);
        }
        let unspaced = runs
            .iter()
            .map(|run| FontRun {
                len: run.len,
                font_id: unspaced(run.font_id),
            })
            .collect::<SmallVec<[FontRun; 8]>>();
        let mut layout = self.layout_sized(text, font_size, &unspaced);
        if runs.iter().any(|run| spacing(run.font_id) != 0.0) {
            crate::bisim::letter_spacing::space(&mut layout, text, font_size, runs);
        }
        layout
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.platform
            .recommended_rendering_mode(face(font_id), font_size * scale(font_id))
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.platform.glyph_dilation_for_color(color)
    }

    fn bisim_sizes_runs(&self) -> bool {
        self.platform.bisim_sizes_runs()
    }
}

fn scaled_bounds(bounds: Bounds<f32>, scale: f32) -> Bounds<f32> {
    Bounds {
        origin: crate::point(bounds.origin.x * scale, bounds.origin.y * scale),
        size: Size {
            width: bounds.size.width * scale,
            height: bounds.size.height * scale,
        },
    }
}

/// Gives each glyph of `layout`, laid out from `runs` by a platform that sized
/// them, the sized id of its face at the scale of the run its text is in, so
/// the glyphs of a fallback face in a sized run are drawn in its size too. A
/// shaped run whose glyphs come from runs of different scales is split where
/// the scale changes.
fn mark_sized_runs(layout: &mut LineLayout, runs: &[FontRun]) {
    let mut scales = SmallVec::<[(usize, f32); 8]>::new();
    let mut end = 0;
    for run in runs {
        end += run.len;
        scales.push((end, scale(run.font_id)));
    }
    let scale_at = |index: usize| {
        scales
            .iter()
            .find(|(end, _)| index < *end)
            .map_or(1.0, |(_, scale)| *scale)
    };
    let mut marked: Vec<ShapedRun> = Vec::with_capacity(layout.runs.len());
    for run in std::mem::take(&mut layout.runs) {
        let face = face(run.font_id);
        let mut piece: Option<(f32, Vec<ShapedGlyph>)> = None;
        for glyph in run.glyphs {
            let scale = scale_at(glyph.index);
            match &mut piece {
                Some((current, glyphs)) if *current == scale => glyphs.push(glyph),
                _ => {
                    if let Some((scale, glyphs)) = piece.take() {
                        marked.push(sized_run(face, scale, glyphs));
                    }
                    piece = Some((scale, vec![glyph]));
                }
            }
        }
        match piece {
            Some((scale, glyphs)) => marked.push(sized_run(face, scale, glyphs)),
            None => marked.push(ShapedRun {
                font_id: run.font_id,
                glyphs: Vec::new(),
            }),
        }
    }
    layout.runs = marked;
}

fn sized_run(face: FontId, scale: f32, glyphs: Vec<ShapedGlyph>) -> ShapedRun {
    ShapedRun {
        font_id: if scale == 1.0 {
            face
        } else {
            sized_id(face, scale)
        },
        glyphs,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SIZED, SizedFonts, face, family_scale, mark_sized_runs, scale, sized_face, sized_id,
    };
    use crate::{
        Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontWeight, GlyphId, LineLayout,
        Pixels, PlatformTextSystem, RenderGlyphParams, Result, ShapedGlyph, ShapedRun, Size,
        TextRenderingMode, font, px,
    };
    use std::{borrow::Cow, sync::Arc};

    #[test]
    fn a_sized_font_is_a_family_of_its_own() {
        let code = font("Consolas").size_adjust(0.85);
        assert_eq!(code.family.as_ref(), "Consolas \u{d7}0.85");
        assert_eq!(code, font("Consolas").size_adjust(0.85));
        assert_ne!(code, font("Consolas").size_adjust(0.67));
        assert_eq!(family_scale(&code.family), Some(("Consolas".into(), 0.85)));
        // Weight and style stay on the font.
        let bold = font("Consolas").bold().size_adjust(0.85);
        assert_eq!(bold.weight, FontWeight::BOLD);
        assert_eq!(bold.family, code.family);
    }

    #[test]
    fn sizing_a_sized_font_multiplies_the_scales() {
        let half = font("Inter").size_adjust(0.5);
        let quarter = half.clone().size_adjust(0.5);
        assert_eq!(family_scale(&quarter.family), Some(("Inter".into(), 0.25)));
        assert_eq!(half.size_adjust(2.0), font("Inter"));
        assert_eq!(font("Inter").size_adjust(1.0), font("Inter"));
        assert_eq!(font("Inter").size_adjust(f32::NAN), font("Inter"));
    }

    #[test]
    fn sized_ids_stand_for_their_face_and_scale() {
        let a = sized_id(FontId(3), 0.85);
        assert!(a.0 >= SIZED && a.0 < 1 << 32);
        assert_eq!(sized_id(FontId(3), 0.85), a);
        assert_ne!(sized_id(FontId(4), 0.85), a);
        assert_eq!(sized_face(a), Some((FontId(3), 0.85)));
        assert_eq!(sized_face(FontId(3)), None);
        assert_eq!(face(a), FontId(3));
        assert_eq!(scale(FontId(3)), 1.0);
    }

    fn glyph(index: usize, x: f32) -> ShapedGlyph {
        ShapedGlyph {
            id: GlyphId(index as u32),
            position: crate::point(px(x), px(0.)),
            index,
            is_emoji: false,
        }
    }

    #[test]
    fn a_fallback_face_in_a_sized_run_takes_its_size() {
        let code = sized_id(FontId(1), 0.85);
        // "ab" in face 0, then "cd" sized: "c" in face 1, "d" in fallback
        // face 2; face 2 also draws "e" after it, at the line's size.
        let runs = [
            FontRun {
                len: 2,
                font_id: FontId(0),
            },
            FontRun {
                len: 2,
                font_id: code,
            },
            FontRun {
                len: 1,
                font_id: FontId(0),
            },
        ];
        let mut layout = LineLayout {
            font_size: px(16.),
            runs: vec![
                ShapedRun {
                    font_id: FontId(0),
                    glyphs: vec![glyph(0, 0.), glyph(1, 8.)],
                },
                ShapedRun {
                    font_id: FontId(1),
                    glyphs: vec![glyph(2, 16.)],
                },
                ShapedRun {
                    font_id: FontId(2),
                    glyphs: vec![glyph(3, 23.), glyph(4, 30.)],
                },
            ],
            len: 5,
            ..Default::default()
        };
        mark_sized_runs(&mut layout, &runs);
        let marked = layout
            .runs
            .iter()
            .map(|run| {
                (
                    sized_face(run.font_id).unwrap_or((run.font_id, 1.0)),
                    run.glyphs.iter().map(|g| g.index).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            marked,
            [
                ((FontId(0), 1.0), vec![0, 1]),
                ((FontId(1), 0.85), vec![2]),
                ((FontId(2), 0.85), vec![3]),
                ((FontId(2), 1.0), vec![4]),
            ]
        );
    }

    /// A platform text system that records what it is asked, sizing runs or
    /// not as told.
    struct Recording {
        noop: crate::NoopTextSystem,
        sizes_runs: bool,
        runs: parking_lot::Mutex<Vec<FontRun>>,
        params: parking_lot::Mutex<Option<RenderGlyphParams>>,
    }

    impl Recording {
        fn new(sizes_runs: bool) -> Arc<Self> {
            Arc::new(Recording {
                noop: crate::NoopTextSystem::new(),
                sizes_runs,
                runs: Default::default(),
                params: Default::default(),
            })
        }
    }

    impl PlatformTextSystem for Recording {
        fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
            self.noop.add_fonts(fonts)
        }
        fn all_font_names(&self) -> Vec<String> {
            self.noop.all_font_names()
        }
        fn font_id(&self, descriptor: &Font) -> Result<FontId> {
            Ok(FontId(if descriptor.family.as_ref() == "Mono" {
                2
            } else {
                1
            }))
        }
        fn font_metrics(&self, font_id: FontId) -> FontMetrics {
            assert!(font_id.0 < SIZED, "a sized id reached the platform");
            self.noop.font_metrics(font_id)
        }
        fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
            assert!(font_id.0 < SIZED, "a sized id reached the platform");
            self.noop.typographic_bounds(font_id, glyph_id)
        }
        fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
            assert!(font_id.0 < SIZED, "a sized id reached the platform");
            self.noop.advance(font_id, glyph_id)
        }
        fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
            assert!(font_id.0 < SIZED, "a sized id reached the platform");
            self.noop.glyph_for_char(font_id, ch)
        }
        fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
            *self.params.lock() = Some(params.clone());
            self.noop.glyph_raster_bounds(params)
        }
        fn rasterize_glyph(
            &self,
            params: &RenderGlyphParams,
            raster_bounds: Bounds<DevicePixels>,
        ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
            *self.params.lock() = Some(params.clone());
            self.noop.rasterize_glyph(params, raster_bounds)
        }
        fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
            *self.runs.lock() = runs.to_vec();
            let mut layout = self.noop.layout_line(text, font_size, runs);
            // A shaped run for each run, in its face, as a shaper returns them.
            let glyphs = layout
                .runs
                .drain(..)
                .flat_map(|run| run.glyphs)
                .collect::<Vec<_>>();
            let mut start = 0;
            for run in runs {
                let end = start + run.len;
                layout.runs.push(ShapedRun {
                    font_id: face(run.font_id),
                    glyphs: glyphs
                        .iter()
                        .filter(|glyph| (start..end).contains(&glyph.index))
                        .cloned()
                        .collect(),
                });
                start = end;
            }
            layout
        }
        fn recommended_rendering_mode(
            &self,
            font_id: FontId,
            font_size: Pixels,
        ) -> TextRenderingMode {
            self.noop.recommended_rendering_mode(font_id, font_size)
        }
        fn bisim_sizes_runs(&self) -> bool {
            self.sizes_runs
        }
    }

    #[test]
    fn the_platform_answers_for_a_sized_id_as_its_face_scaled() {
        let platform = Recording::new(true);
        let sized = SizedFonts::wrap(platform.clone());
        let mono = font("Mono").size_adjust(0.5);
        let id = sized.font_id(&mono).unwrap();
        assert_eq!(sized_face(id), Some((FontId(2), 0.5)));
        let (face_metrics, metrics) = (platform.font_metrics(FontId(2)), sized.font_metrics(id));
        assert_eq!(metrics.units_per_em, face_metrics.units_per_em);
        assert_eq!(metrics.ascent, face_metrics.ascent * 0.5);
        assert_eq!(metrics.descent, face_metrics.descent * 0.5);
        assert_eq!(
            metrics.bounding_box.size.height,
            face_metrics.bounding_box.size.height * 0.5
        );
        let glyph = sized.glyph_for_char(id, 'm').unwrap();
        assert_eq!(
            sized.advance(id, glyph).unwrap().width,
            platform.advance(FontId(2), glyph).unwrap().width * 0.5
        );
        // A glyph is rasterized in its face at the scaled size.
        let params = RenderGlyphParams {
            font_id: id,
            glyph_id: glyph,
            font_size: px(20.),
            subpixel_variant: Default::default(),
            scale_factor: 2.,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        };
        sized.glyph_raster_bounds(&params).unwrap();
        let asked = platform.params.lock().clone().unwrap();
        assert_eq!((asked.font_id, asked.font_size), (FontId(2), px(10.)));
        assert_eq!(asked.scale_factor, 2.);
        sized.rasterize_glyph(&params, Bounds::default()).unwrap();
        let asked = platform.params.lock().clone().unwrap();
        assert_eq!((asked.font_id, asked.font_size), (FontId(2), px(10.)));
    }

    #[test]
    fn a_platform_that_sizes_runs_gets_sized_ids_and_its_runs_are_marked() {
        let platform = Recording::new(true);
        let sized = SizedFonts::wrap(platform.clone());
        let code = sized.font_id(&font("Mono").size_adjust(0.85)).unwrap();
        let runs = [
            FontRun {
                len: 3,
                font_id: FontId(1),
            },
            FontRun {
                len: 4,
                font_id: code,
            },
        ];
        let layout = sized.layout_line("ab code", px(16.), &runs);
        assert_eq!(platform.runs.lock().as_slice(), runs);
        let marked = layout
            .runs
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .map(move |glyph| (glyph.index, run.font_id))
            })
            .collect::<Vec<_>>();
        assert!(
            marked
                .iter()
                .all(|(index, font_id)| *font_id == if *index < 3 { FontId(1) } else { code })
        );
    }

    #[test]
    fn any_other_platform_lays_the_line_out_in_one_size() {
        let platform = Recording::new(false);
        let sized = SizedFonts::wrap(platform.clone());
        let code = sized.font_id(&font("Mono").size_adjust(0.85)).unwrap();
        let runs = [
            FontRun {
                len: 3,
                font_id: FontId(1),
            },
            FontRun {
                len: 4,
                font_id: code,
            },
        ];
        let layout = sized.layout_line("ab code", px(16.), &runs);
        assert_eq!(
            platform
                .runs
                .lock()
                .iter()
                .map(|run| run.font_id)
                .collect::<Vec<_>>(),
            [FontId(1), FontId(2)]
        );
        assert!(layout.runs.iter().all(|run| run.font_id.0 < SIZED));
    }
}
