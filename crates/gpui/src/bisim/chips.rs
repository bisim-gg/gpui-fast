//! Chips: a text run drawn on a box of its own, as the web draws an inline
//! element with a background, rounded corners and padding. Bisim's messages
//! show a mention on one (`border-radius: 3px; padding: 0 2px`), inline code
//! on another (Tailwind's `rounded px-1 py-0.5`: 4 px corners, 4 px at the
//! sides, 2 px above and below), and a time on an inline block (`rounded
//! px-1 py-px`). GPUI paints a run's background square, from glyph to glyph
//! and over the whole line height, so a chip there was a square band tight
//! to its letters and the text after inline code stood 8 px closer than the
//! web's.
//!
//! [`Font::chip`] gives a run its [`TextChip`]. Like a run's size and letter
//! spacing (`bisim::run_size`), it travels in the font's identity: the
//! family names the chip's look, and the font id a chip, that look on the
//! run's face at its scale. Every cache keyed by fonts or font runs tells
//! chips apart unchanged, and the platform never sees one.
//!
//! - **Laid out** ([`lay_out`], at the end of `bisim::bidi::shape_line`, so
//!   after the line is in its final visual order): each chip is the stretch
//!   of text its runs cover, however many runs a selection or a search mark
//!   cut it into, and a new one begins where an isolate opens right after
//!   another closes (two mentions back to back). Its glyphs carry the chip's
//!   id. Its padding on the left is a blank glyph of its own (the face's
//!   space, which draws nothing), `padding_x` wide, with the byte index of
//!   the chip's leftmost glyph, and its padding on the right a gap after its
//!   rightmost glyph, whose id says so: each belongs to the cluster beside
//!   it, so it wraps with it (the row a chip starts begins with its padding,
//!   as CSS lays it out), and caret stops, hit testing, selections and
//!   wrapping, all computed from where glyphs stand, keep it with the chip. A
//!   click in either padding names the character beside it, and the caret
//!   before or after the chip stands outside its box. Everything after a
//!   padding moves, and the line grows.
//! - **Not broken** ([`keep_breaks`]): a chip that asks for it
//!   (`nowrap`, or `inline_block`) takes no row break inside it, as CSS
//!   `white-space: nowrap` and an inline block lay out.
//! - **Painted** ([`paint`], first in `paint_line_background`, so a selection
//!   or a mark painted as a run background shows over it): a box from the
//!   chip's first glyph to its last, paddings included, rounded at the ends
//!   its paddings stand at (a chip cut by a row break is square where it is
//!   cut, as CSS slices it); from the chip font's ascent to its descent and
//!   `padding_y` beyond (the content area of an inline box), or its line box
//!   (the line height at its scale) and `padding_y` beyond for an inline
//!   block, the chip font being the run's face at its scale, or the face
//!   `content_font` names. The line keeps its height.
//! - **Under a selection** ([`cuts`], [`paint_band`]): a run background
//!   over a chip (a selection, a search mark) covers its text and leaves its
//!   side paddings to the chip, as Chrome paints a selection inside an
//!   inline box with padding; over an inline block's text it is as tall as
//!   the block's own line box, as Chrome paints one inside an inline block.
//!   A chip with `backgrounds_cover_padding` (one inside a closed spoiler)
//!   is covered whole.

use crate::bisim::baseline::{LineBaseline, RowGrid};
use crate::bisim::run_size::{Variant, face_variant, has_chip, variant_id_of};
use crate::{
    App, Bounds, Corners, Font, FontId, FontRun, Hsla, LayoutDirection, LineLayout, PaintQuad,
    Pixels, PlatformTextSystem, Point, ShapedGlyph, ShapedRun, TextAlign, Window, WrapBoundary,
    fill, point, size,
};
use collections::FxHashMap;
use parking_lot::RwLock;
use smallvec::SmallVec;
use std::{ops::Range, sync::LazyLock};

/// The box a text run is drawn on (see the module's notes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextChip {
    /// The box's colour.
    pub background: Hsla,
    /// The radius of its corners.
    pub corner_radius: Pixels,
    /// How far it reaches past the text at each end. Laid out: the text after
    /// it moves, as CSS `padding-inline` moves it.
    pub padding_x: Pixels,
    /// Additional space at the paragraph's inline start only. The paragraph
    /// base determines the side even if the chip's own text reads the other way.
    pub padding_start: Pixels,
    /// How far it reaches above and below the text's content area (or line
    /// box). Painted only: the line keeps its height, as CSS paints the
    /// `padding-block` of an inline box.
    pub padding_y: Pixels,
    /// The box stands on the run's own line box (the line height at the run's
    /// scale) rather than its content area, and takes no row break inside
    /// it, as CSS draws an `inline-block`.
    pub inline_block: bool,
    /// No row break inside it, as CSS `white-space: nowrap`.
    pub nowrap: bool,
    /// The face whose ascent and descent give the box its height (its
    /// content area, or its line box's leading), as CSS takes them from an
    /// element's first font: the run's own face when `None`. An app that
    /// draws a run in another face than the web's first font names the
    /// web's: Bisim's draws Latin in Inter where its web app's Persian
    /// interface draws it in Vazirmatn, whose content area is taller.
    pub content_font: Option<FontId>,
    /// Run backgrounds over the chip (a closed spoiler around it) cover its
    /// side padding too, as an element around an inline box paints its own
    /// background under the box's padding. Without it they cover its text
    /// only and leave the padding to the chip, as a browser paints a
    /// selection or a mark inside an inline box.
    pub backgrounds_cover_padding: bool,
}

impl TextChip {
    fn key(&self) -> [u32; 12] {
        [
            self.background.h.to_bits(),
            self.background.s.to_bits(),
            self.background.l.to_bits(),
            self.background.a.to_bits(),
            self.corner_radius.0.to_bits(),
            self.padding_x.0.to_bits(),
            self.padding_start.0.to_bits(),
            self.padding_y.0.to_bits(),
            self.inline_block as u32,
            self.nowrap as u32,
            self.content_font.map_or(0, |font| font.0 as u32 + 1),
            self.backgrounds_cover_padding as u32,
        ]
    }

    fn side_padding(&self, rtl: bool) -> (Pixels, Pixels) {
        let both = self.padding_x.max(Pixels::ZERO);
        let start = both + self.padding_start.max(Pixels::ZERO);
        if rtl { (both, start) } else { (start, both) }
    }

    fn keeps_whole(&self) -> bool {
        self.nowrap || self.inline_block
    }
}

impl Font {
    /// This font drawn on a chip: a box of `chip.background` behind its text,
    /// with rounded corners, reaching `padding_x` past the text at each end
    /// (laid out: the text after it moves) and `padding_y` above and below
    /// it (painted only), as the web draws an inline element with a
    /// background and padding: a mention, inline code, a time.
    ///
    /// The chip is the whole stretch of text its runs cover: runs cut apart
    /// by a selection or a highlight inside it (their own backgrounds, which
    /// paint over the chip) stay one chip, and a new chip begins where an
    /// isolate opens right after another closes (two mentions back to back).
    /// Its padding wraps with its first and last characters; caret stops,
    /// hit testing, selections and wrapping follow it.
    ///
    /// The font's `family` becomes a name that stands for the family with
    /// the chip's look (`"Inter ▢2"`), as [`Font::size_adjust`] and
    /// [`Font::letter_spacing`] make theirs, and keeps them; give the chip
    /// last if a size or a spacing is given after it, either order works.
    /// Another chip replaces it.
    pub fn chip(mut self, chip: TextChip) -> Font {
        let (family, scale, spacing) = crate::bisim::run_size::family_variant(&self.family)
            .unwrap_or((self.family.clone(), 1.0, 0.0));
        self.family = crate::bisim::run_size::variant_family(family, scale, spacing, look_of(chip));
        self
    }
}

#[derive(Default)]
struct Registry {
    /// The looks [`Font::chip`] was given, by number less one.
    looks: Vec<TextChip>,
    looks_by_key: FxHashMap<[u32; 12], u32>,
    /// Each chip's look, and the face and scale of the font that asked for
    /// it (its content area), by number less one.
    chips: Vec<(u32, FontId, f32)>,
    chips_by_key: FxHashMap<(u32, FontId, u32), u32>,
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(RwLock::default);

/// The number of `chip`'s look, plus one, made the first time it is asked
/// for.
fn look_of(chip: TextChip) -> u32 {
    let key = chip.key();
    if let Some(look) = REGISTRY.read().looks_by_key.get(&key) {
        return *look;
    }
    let mut registry = REGISTRY.write();
    if let Some(look) = registry.looks_by_key.get(&key) {
        return *look;
    }
    registry.looks.push(chip);
    let look = registry.looks.len() as u32;
    registry.looks_by_key.insert(key, look);
    look
}

/// The chip a font with look `look` (0: none) on `face` at `scale` stands
/// for, plus one, or 0 without a look.
pub(crate) fn chip_of(look: u32, face: FontId, scale: f32) -> u32 {
    if look == 0 {
        return 0;
    }
    let key = (look, face, scale.to_bits());
    if let Some(chip) = REGISTRY.read().chips_by_key.get(&key) {
        return *chip;
    }
    let mut registry = REGISTRY.write();
    if let Some(chip) = registry.chips_by_key.get(&key) {
        return *chip;
    }
    registry.chips.push((look, face, scale));
    let chip = registry.chips.len() as u32;
    registry.chips_by_key.insert(key, chip);
    chip
}

/// A chip's look and the face and scale it was asked for in.
fn chip(chip: u32) -> Option<(TextChip, FontId, f32)> {
    let registry = REGISTRY.read();
    let (look, face, scale) = *registry.chips.get(chip.checked_sub(1)? as usize)?;
    let look = *registry.looks.get(look.checked_sub(1)? as usize)?;
    Some((look, face, scale))
}

/// Which of a chip's paddings a glyph has: none, the one on the chip's left
/// (a blank glyph that is the padding), or the one on its right (the chip's
/// rightmost glyph, the padding a gap after it).
const NOT_PADDING: u8 = 0;
const LEFT_PADDING: u8 = 1;
const RIGHT_PADDING: u8 = 2;
// A one-sided chip also marks its unpadded end so it is rounded only on
// the correct row. Keep the paragraph direction for selection after wrapping.
const LEFT_EDGE: u8 = 4;
const RIGHT_EDGE: u8 = 8;
const START_ON_RIGHT: u8 = 16;

/// Whether `layout` holds a chip, read from its runs' ids.
pub(crate) fn in_layout(layout: &LineLayout) -> bool {
    layout.runs.iter().any(|run| has_chip(run.font_id))
}

/// The chip of each of `runs` (0: none), by the byte range of text it covers:
/// the stretches the line's chips cover, in order.
fn stretches(text: &str, runs: &[FontRun]) -> SmallVec<[(Range<usize>, u32); 4]> {
    let mut stretches = SmallVec::<[(Range<usize>, u32); 4]>::new();
    let mut start = 0;
    for run in runs {
        let end = (start + run.len).min(text.len());
        let chip = if has_chip(run.font_id) {
            face_variant(run.font_id).1.chip
        } else {
            0
        };
        if chip != 0 && start < end {
            match stretches.last_mut() {
                Some((range, last)) if *last == chip && range.end == start => range.end = end,
                _ => stretches.push((start..end, chip)),
            }
        }
        start = end;
    }
    // An isolate that opens right after one closes begins a chip of its own:
    // two mentions back to back are two chips.
    let mut split = SmallVec::<[(Range<usize>, u32); 4]>::new();
    for (range, chip) in stretches {
        let mut from = range.start;
        let bytes = &text[range.clone()];
        for (offset, _) in bytes.match_indices('\u{2069}') {
            let after = range.start + offset + '\u{2069}'.len_utf8();
            if after < range.end && text[after..].starts_with(['\u{2066}', '\u{2067}', '\u{2068}'])
            {
                split.push((from..after, chip));
                from = after;
            }
        }
        split.push((from..range.end, chip));
    }
    split
}

/// The face and scale a shaped run's glyphs are drawn in.
fn face_and_scale(font_id: FontId) -> (FontId, f32) {
    let (face, variant) = face_variant(font_id);
    (face, variant.scale)
}

/// The id of a glyph of `chip` drawn in `font_id`'s face and scale, `pad`
/// saying which padding it is, if one.
fn chip_id(font_id: FontId, chip: u32, pad: u8) -> FontId {
    let (face, scale) = face_and_scale(font_id);
    variant_id_of(
        face,
        Variant {
            scale,
            chip,
            pad,
            ..Variant::PLAIN
        },
    )
}

/// Gives the chips `runs` ask for to `layout`, a line of `text` laid out from
/// them, in its final visual order (see the module's notes): their glyphs
/// carry the chip, a blank padding glyph stands at its left end and a gap
/// after its right end, and everything right of a padding moves by it.
pub(crate) fn lay_out(
    layout: &mut LineLayout,
    text: &str,
    runs: &[FontRun],
    platform: &dyn PlatformTextSystem,
    base: LayoutDirection,
) {
    if !runs.iter().any(|run| has_chip(run.font_id)) || layout.len != text.len() {
        return;
    }
    let stretches = stretches(text, runs);
    if stretches.is_empty() {
        return;
    }
    let stretch_at = |index: usize| -> Option<usize> {
        let at = stretches.partition_point(|(range, _)| range.end <= index);
        stretches
            .get(at)
            .filter(|(range, _)| range.contains(&index))
            .map(|_| at)
    };

    // Each glyph in the order the line holds them (left to right), with its
    // run's id and its chip's stretch.
    let glyphs = layout
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(move |glyph| (run.font_id, glyph.clone()))
        })
        .map(|(font_id, glyph)| {
            let stretch = stretch_at(glyph.index);
            (font_id, glyph, stretch)
        })
        .collect::<Vec<_>>();
    // Where each stretch's glyphs begin and end in that order.
    let mut ends = vec![None::<(usize, usize)>; stretches.len()];
    for (ix, (_, _, stretch)) in glyphs.iter().enumerate() {
        if let Some(stretch) = stretch {
            let entry = &mut ends[*stretch];
            *entry = Some(entry.map_or((ix, ix), |(first, _)| (first, ix)));
        }
    }
    // Each stretch's padding and the blank glyph it is drawn with (none for a
    // face without a space, or a chip without padding).
    let paddings = stretches
        .iter()
        .zip(&ends)
        .map(|((_, chip_number), ends)| {
            let (first, _) = (*ends)?;
            let (look, _, _) = chip(*chip_number)?;
            let rtl = look.padding_start > Pixels::ZERO && base == LayoutDirection::Rtl;
            let (left, right) = look.side_padding(rtl);
            if left == Pixels::ZERO && right == Pixels::ZERO {
                return None;
            }
            let blank = if left > Pixels::ZERO {
                let (face, _) = face_and_scale(glyphs[first].0);
                Some(platform.glyph_for_char(face, ' ')?)
            } else {
                None
            };
            Some((left, right, blank, rtl))
        })
        .collect::<SmallVec<[_; 4]>>();

    let mut placed: Vec<(FontId, ShapedGlyph)> = Vec::with_capacity(glyphs.len() + stretches.len());
    let mut shift = Pixels::ZERO;
    for (ix, (font_id, glyph, stretch)) in glyphs.iter().enumerate() {
        let Some(stretch) = *stretch else {
            let mut glyph = glyph.clone();
            glyph.position.x += shift;
            placed.push((*font_id, glyph));
            continue;
        };
        let chip_number = stretches[stretch].1;
        let (first, last) = ends[stretch].unwrap_or((ix, ix));
        let (left, right, blank, rtl) = paddings[stretch].unwrap_or_default();
        let mut pad = if rtl { START_ON_RIGHT } else { NOT_PADDING };
        if ix == first
            && let Some(blank) = blank
        {
            placed.push((
                chip_id(*font_id, chip_number, pad | LEFT_PADDING),
                ShapedGlyph {
                    id: blank,
                    position: point(glyph.position.x + shift, glyph.position.y),
                    index: glyph.index,
                    is_emoji: false,
                },
            ));
            shift += left;
        } else if ix == first && right > Pixels::ZERO {
            pad |= LEFT_EDGE;
        }
        let mut moved = glyph.clone();
        moved.position.x += shift;
        if ix == last {
            if right > Pixels::ZERO {
                pad |= RIGHT_PADDING;
            } else if left > Pixels::ZERO {
                pad |= RIGHT_EDGE;
            }
            shift += right;
        }
        placed.push((chip_id(*font_id, chip_number, pad), moved));
    }

    let mut runs: Vec<ShapedRun> = Vec::with_capacity(layout.runs.len() + 2);
    for (font_id, glyph) in placed {
        match runs.last_mut() {
            Some(run) if run.font_id == font_id => run.glyphs.push(glyph),
            _ => runs.push(ShapedRun {
                font_id,
                glyphs: vec![glyph],
            }),
        }
    }
    layout.runs = runs;
    layout.width += shift;
}

/// Keeps of `breaks`, a line's row break opportunities by byte index, those
/// not inside a chip that takes none (`nowrap`, `inline_block`), reading
/// where the chips are from `layout`'s glyphs.
pub(crate) fn keep_breaks(layout: &LineLayout, breaks: &mut Vec<usize>) {
    if !in_layout(layout) {
        return;
    }
    let whole = |font_id: FontId| -> u32 {
        if !has_chip(font_id) {
            return 0;
        }
        let number = face_variant(font_id).1.chip;
        match chip(number) {
            Some((look, _, _)) if look.keeps_whole() => number,
            _ => 0,
        }
    };
    let mut by_index = layout
        .runs
        .iter()
        .flat_map(|run| {
            let chip = whole(run.font_id);
            run.glyphs.iter().map(move |glyph| (glyph.index, chip))
        })
        .collect::<Vec<_>>();
    by_index.sort_unstable();
    breaks.retain(|&at| {
        let after = by_index.partition_point(|(index, _)| *index < at);
        let before = after.checked_sub(1).map(|ix| by_index[ix].1);
        let after = by_index.get(after).map(|(_, chip)| *chip);
        !matches!((before, after), (Some(a), Some(b)) if a != 0 && a == b)
    });
}

/// Paints the chips of `layout`, painted at `origin` with rows `line_height`
/// tall as `paint_line_background` paints it (its rows at `wraps`, aligned by
/// `align` in `align_width`), before its run backgrounds.
pub(crate) fn paint(
    (origin, line_height, align, align_width): (Point<Pixels>, Pixels, &TextAlign, Option<Pixels>),
    layout: &LineLayout,
    wraps: &[WrapBoundary],
    window: &mut Window,
    cx: &App,
) {
    if !in_layout(layout) {
        return;
    }
    let grid = RowGrid::of(window);
    for piece in pieces(origin, layout, line_height, align, align_width, wraps, grid) {
        let Some((look, face, scale)) = chip(piece.chip) else {
            continue;
        };
        let face = look.content_font.map_or(face, |font| face_variant(font).0);
        let content = variant_id_of(
            face,
            Variant {
                scale,
                ..Variant::PLAIN
            },
        );
        let text_system = cx.text_system();
        let ascent = text_system.ascent(content, layout.font_size);
        let descent = text_system.descent(content, layout.font_size).abs();
        let bounds = chip_bounds(
            &look,
            piece.x.clone(),
            piece.baseline,
            ascent,
            descent,
            line_height * scale,
        );
        let radius = look.corner_radius;
        let corners = Corners {
            top_left: if piece.left_end { radius } else { Pixels::ZERO },
            bottom_left: if piece.left_end { radius } else { Pixels::ZERO },
            top_right: if piece.right_end {
                radius
            } else {
                Pixels::ZERO
            },
            bottom_right: if piece.right_end {
                radius
            } else {
                Pixels::ZERO
            },
        };
        window.paint_quad(fill(bounds, look.background).corner_radii(corners));
    }
}

/// A chip's box on a row, its look `look`, from `x.start` to `x.end`, on a
/// row whose baseline is at `baseline`; `ascent` and `descent` are the chip
/// font's at its size, `line_box` the line height at its scale.
fn chip_bounds(
    look: &TextChip,
    x: Range<Pixels>,
    baseline: Pixels,
    ascent: Pixels,
    descent: Pixels,
    line_box: Pixels,
) -> Bounds<Pixels> {
    let (top, height) = if look.inline_block {
        let half_leading = (line_box - ascent - descent) / 2.;
        (baseline - ascent - half_leading, line_box)
    } else {
        (baseline - ascent, ascent + descent)
    };
    Bounds {
        origin: point(x.start, top - look.padding_y),
        size: size(x.end - x.start, height + look.padding_y * 2.),
    }
}

/// A chip's part on one row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    pub(crate) chip: u32,
    pub(crate) x: Range<Pixels>,
    /// The top of its row, where `paint_line_background` paints the row's
    /// run backgrounds from.
    pub(crate) top: Pixels,
    pub(crate) baseline: Pixels,
    /// Its left end is the chip's (a padding stands there), or the chip has
    /// no padding: rounded.
    pub(crate) left_end: bool,
    pub(crate) right_end: bool,
    start_on_right: bool,
}

/// The parts of `layout`'s chips on each of its rows, where
/// `paint_line_background` paints the line: each glyph placed as it places
/// it, a part running from the first glyph of a chip to where the glyph
/// after its last one stands (or its row's end).
pub(crate) fn pieces(
    origin: Point<Pixels>,
    layout: &LineLayout,
    line_height: Pixels,
    align: &TextAlign,
    align_width: Option<Pixels>,
    wraps: &[WrapBoundary],
    grid: RowGrid,
) -> Vec<Piece> {
    struct Open {
        chip: u32,
        start: Pixels,
        top: Pixels,
        baseline: Pixels,
        left_end: bool,
        padded: bool,
        start_on_right: bool,
        closing: bool,
    }
    let close = |open: Open, end: Pixels, pieces: &mut Vec<Piece>| {
        pieces.push(Piece {
            chip: open.chip,
            x: open.start..end,
            top: open.top,
            baseline: open.baseline,
            left_end: open.left_end || !open.padded,
            right_end: open.closing || !open.padded,
            start_on_right: open.start_on_right,
        });
    };
    // Each row's baseline where `paint_line` draws its glyphs.
    let baseline = LineBaseline::new(
        line_height,
        layout.font_size,
        layout.ascent,
        layout.descent,
        grid,
    );
    let align_width = align_width.unwrap_or(layout.width);
    let mut wraps = wraps.iter().peekable();
    let mut glyph_origin = point(
        row_start_x(
            origin,
            align_width,
            Pixels::ZERO,
            align,
            layout,
            wraps.peek(),
        ),
        origin.y,
    );
    let mut previous_x = Pixels::ZERO;
    let mut open: Option<Open> = None;
    let mut pieces = Vec::new();
    for (run_ix, run) in layout.runs.iter().enumerate() {
        let variant = face_variant(run.font_id).1;
        let chip_number = if has_chip(run.font_id) {
            variant.chip
        } else {
            0
        };
        let padded = chip_number != 0
            && chip(chip_number).is_some_and(|(look, _, _)| {
                look.padding_x > Pixels::ZERO || look.padding_start > Pixels::ZERO
            });
        let starts = variant.pad & (LEFT_PADDING | LEFT_EDGE) != 0;
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            glyph_origin.x += glyph.position.x - previous_x;
            if wraps.peek() == Some(&&WrapBoundary { run_ix, glyph_ix }) {
                wraps.next();
                if let Some(open) = open.take() {
                    close(open, glyph_origin.x, &mut pieces);
                }
                glyph_origin.x = row_start_x(
                    origin,
                    align_width,
                    glyph.position.x,
                    align,
                    layout,
                    wraps.peek(),
                );
                glyph_origin.y += line_height;
            }
            previous_x = glyph.position.x;

            if open.as_ref().is_some_and(|open| open.closing) {
                close(open.take().unwrap(), glyph_origin.x, &mut pieces);
            }
            let continues = open.as_ref().is_some_and(|open| open.chip == chip_number) && !starts;
            if !continues {
                if let Some(open) = open.take() {
                    close(open, glyph_origin.x, &mut pieces);
                }
                if chip_number != 0 {
                    open = Some(Open {
                        chip: chip_number,
                        start: glyph_origin.x,
                        top: glyph_origin.y,
                        baseline: baseline.at(glyph_origin.y),
                        left_end: starts,
                        start_on_right: variant.pad & START_ON_RIGHT != 0,
                        padded,
                        closing: false,
                    });
                }
            }
            if variant.pad & (RIGHT_PADDING | RIGHT_EDGE) != 0
                && let Some(open) = open.as_mut()
            {
                open.closing = true;
            }
        }
    }
    if let Some(open) = open.take() {
        let end =
            crate::bisim::decorations::last_row_end_x(glyph_origin.x, previous_x, layout.width);
        close(open, end, &mut pieces);
    }
    pieces
}

/// A stretch of a row where a run background (a selection, a search mark)
/// is not painted as elsewhere, as Chrome paints a selection over an inline
/// box: a chip's side padding, left out (`keep` is `None`), or the text of an
/// inline block chip, painted only within its own line box (`keep`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    /// The top of the row, where `paint_line_background` paints its run
    /// backgrounds from.
    pub(crate) top: Pixels,
    pub(crate) x: Range<Pixels>,
    pub(crate) keep: Option<Range<Pixels>>,
}

/// The cuts of `layout`'s chips, where `paint_line_background` paints the
/// line (see [`paint`]). Empty for a line without chips, so its backgrounds
/// are painted as upstream paints them.
pub(crate) fn cuts(
    at: (Point<Pixels>, Pixels, &TextAlign, Option<Pixels>),
    layout: &LineLayout,
    wraps: &[WrapBoundary],
    grid: RowGrid,
    cx: &App,
) -> SmallVec<[Cut; 4]> {
    if !in_layout(layout) {
        return SmallVec::new();
    }
    let text_system = cx.text_system();
    cuts_with(at, layout, wraps, grid, |content| {
        (
            text_system.ascent(content, layout.font_size),
            text_system.descent(content, layout.font_size).abs(),
        )
    })
}

/// [`cuts`] with `metrics` giving a chip font's ascent and descent at the
/// line's size.
pub(crate) fn cuts_with(
    (origin, line_height, align, align_width): (Point<Pixels>, Pixels, &TextAlign, Option<Pixels>),
    layout: &LineLayout,
    wraps: &[WrapBoundary],
    grid: RowGrid,
    metrics: impl Fn(FontId) -> (Pixels, Pixels),
) -> SmallVec<[Cut; 4]> {
    let mut cuts = SmallVec::new();
    if !in_layout(layout) {
        return cuts;
    }
    for piece in pieces(origin, layout, line_height, align, align_width, wraps, grid) {
        let Some((look, face, scale)) = chip(piece.chip) else {
            continue;
        };
        if look.backgrounds_cover_padding {
            continue;
        }
        let (left, right) = look.side_padding(piece.start_on_right);
        let text_start = if piece.left_end {
            (piece.x.start + left).min(piece.x.end)
        } else {
            piece.x.start
        };
        let text_end = if piece.right_end {
            (piece.x.end - right).max(text_start)
        } else {
            piece.x.end
        };
        if text_start > piece.x.start {
            cuts.push(Cut {
                top: piece.top,
                x: piece.x.start..text_start,
                keep: None,
            });
        }
        if look.inline_block && text_end > text_start {
            let face = look.content_font.map_or(face, |font| face_variant(font).0);
            let content = variant_id_of(
                face,
                Variant {
                    scale,
                    ..Variant::PLAIN
                },
            );
            let (ascent, descent) = metrics(content);
            let line_box = chip_bounds(
                &TextChip {
                    padding_y: Pixels::ZERO,
                    ..look
                },
                text_start..text_end,
                piece.baseline,
                ascent,
                descent,
                line_height * scale,
            );
            cuts.push(Cut {
                top: piece.top,
                x: text_start..text_end,
                keep: Some(line_box.top()..line_box.bottom()),
            });
        }
        if piece.x.end > text_end {
            cuts.push(Cut {
                top: piece.top,
                x: text_end..piece.x.end,
                keep: None,
            });
        }
    }
    cuts
}

/// Paints `quad`, a run's background on a row of a line, as `cuts` say on
/// its row (see [`cuts`]).
pub(crate) fn paint_band(cuts: &[Cut], window: &mut Window, quad: PaintQuad) {
    if cuts.is_empty() {
        window.paint_quad(quad);
        return;
    }
    let bounds = quad.bounds;
    let parts = band_parts(bounds.left()..bounds.right(), bounds.top(), cuts);
    for (x, y) in parts {
        let y = y.unwrap_or(bounds.top()..bounds.bottom());
        let mut piece = quad.clone();
        piece.bounds = Bounds {
            origin: point(x.start, y.start),
            size: size(x.end - x.start, y.end - y.start),
        };
        window.paint_quad(piece);
    }
}

/// The parts of the band `band` on the row whose top is `top` as `cuts`
/// leave it, left to right: each a stretch of the row and, where an inline
/// block chip's text stands, the height it is painted over.
pub(crate) fn band_parts(
    band: Range<Pixels>,
    top: Pixels,
    cuts: &[Cut],
) -> SmallVec<[(Range<Pixels>, Option<Range<Pixels>>); 4]> {
    let mut row = cuts
        .iter()
        .filter(|cut| (cut.top.0 - top.0).abs() < 0.01 && cut.x.start < cut.x.end)
        .collect::<SmallVec<[&Cut; 4]>>();
    row.sort_by(|a, b| a.x.start.0.total_cmp(&b.x.start.0));
    let mut parts = SmallVec::new();
    let mut start = band.start;
    for cut in row {
        if cut.x.end <= start || cut.x.start >= band.end {
            continue;
        }
        if cut.x.start > start {
            parts.push((start..cut.x.start, None));
        }
        let end = cut.x.end.min(band.end);
        if let Some(keep) = &cut.keep {
            parts.push((start.max(cut.x.start)..end, Some(keep.clone())));
        }
        start = start.max(end);
    }
    if start < band.end {
        parts.push((start..band.end, None));
    }
    parts
}

/// Where a row starting at the glyph at `first_x` of the line begins, as
/// `paint_line_background` places it (upstream's `aligned_origin_x`).
fn row_start_x(
    origin: Point<Pixels>,
    align_width: Pixels,
    first_x: Pixels,
    align: &TextAlign,
    layout: &LineLayout,
    next_wrap: Option<&&WrapBoundary>,
) -> Pixels {
    let end_of_row = match next_wrap {
        Some(WrapBoundary { run_ix, glyph_ix }) => {
            layout.runs[*run_ix].glyphs[*glyph_ix].position.x
        }
        None => layout.width,
    };
    let row_width = end_of_row - first_x;
    match align {
        TextAlign::Left => origin.x,
        TextAlign::Center => (origin.x * 2.0 + align_width - row_width) / 2.0,
        TextAlign::Right => origin.x + align_width - row_width,
    }
}

/// The chip a glyph run's id carries (0: none) and which padding it is.
#[cfg(test)]
pub(crate) fn chip_and_padding(font_id: FontId) -> (u32, u8) {
    let variant = face_variant(font_id).1;
    (variant.chip, variant.pad)
}

#[cfg(test)]
pub(crate) const LEFT: u8 = LEFT_PADDING;
#[cfg(test)]
pub(crate) const RIGHT: u8 = RIGHT_PADDING;

/// The id of a run in `face` at `scale` drawn on `chip`, as
/// `SizedFonts::font_id` gives it for a font with that chip.
#[cfg(test)]
pub(crate) fn chipped(face: FontId, scale: f32, chip: TextChip) -> FontId {
    variant_id_of(
        face,
        Variant {
            scale,
            chip: chip_of(look_of(chip), face, scale),
            ..Variant::PLAIN
        },
    )
}

#[cfg(test)]
pub(crate) fn chip_bounds_for_tests(
    look: &TextChip,
    x: Range<Pixels>,
    baseline: Pixels,
    ascent: Pixels,
    descent: Pixels,
    line_box: Pixels,
) -> Bounds<Pixels> {
    chip_bounds(look, x, baseline, ascent, descent, line_box)
}
