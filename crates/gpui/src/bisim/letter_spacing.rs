//! Letter spacing: a font whose characters stand `em` ems further apart, as
//! CSS draws text with `letter-spacing: <em>em` (Tailwind's `tracking-tight`
//! is -0.025em, `tracking-wide` 0.025em, `tracking-widest` 0.1em). Bisim's
//! native app draws the web's screens, whose headings and some inputs set
//! one, and GPUI has none.
//!
//! Like a run's size (`bisim::run_size`), the spacing travels in the font's
//! identity: [`Font::letter_spacing`] names a family that stands for another
//! with a spacing, in the registry run sizes keep, and that family resolves to
//! a font id of its own. Every cache keyed by fonts or font runs tells the
//! spacings apart unchanged, and an element sets it for its text with
//! `.font_family(..)`, inherited as CSS inherits `letter-spacing`.
//!
//! The platform never sees it. `SizedFonts::layout_line` lays the line out
//! with the ids without their spacing and then [`space`]s it: each
//! character's spacing is added after its glyphs, on their right, so the
//! glyphs right of it move and the line grows, its last character's spacing
//! included. That is what Chrome draws, measured: the gap stands on a
//! glyph's right in a right-to-left run too, so the first character of a
//! Persian or Hebrew line has its gap at the line's right end. Because the
//! glyphs only move, everything computed from where they stand follows
//! (wrapping, caret stops, hit testing, selections, decorations, the
//! reordering of right-to-left text), on every platform.
//!
//! Which characters get it is Chrome's too, as measured in Chrome 158:
//!
//! - one gap per grapheme cluster: a mark, a joiner or a variation selector
//!   adds none of its own;
//! - none for a character that takes no room (a bidi control, ZWNJ, ZWJ);
//! - none for a letter of a cursive script (Arabic, so Persian, and the
//!   others CSS Text lists), whose letters must stay joined, nor for a
//!   character with no script of its own (digits, punctuation) inside a run
//!   of one, except a space, which keeps its gap: in "سلام دنیا" only the
//!   space moves;
//! - and, while text is spaced, its ligatures and contextual alternates
//!   (`liga`, `clig`, `calt`) are off, unless the font sets them itself:
//!   Inter's "->" stays two glyphs, as in Chrome.

use crate::{Font, FontFeatures, FontRun, LineLayout, Pixels};
use collections::FxHashMap;
use smallvec::SmallVec;
use std::{cmp::Ordering, collections::BTreeMap, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

impl Font {
    /// This font with its characters `em` ems further apart (closer for a
    /// negative `em`), as CSS draws `letter-spacing: <em>em`: Tailwind's
    /// `tracking-tight` is `-0.025`, `tracking-wide` `0.025`,
    /// `tracking-widest` `0.1`. An em is the size of the text the font
    /// draws, a run's own size for a sized one ([`Font::size_adjust`]).
    ///
    /// Each character's spacing is added after it, on its right, as Chrome
    /// draws it, the line's last character included, so a line of `n`
    /// characters grows by `n` gaps; wrapping, caret positions, hit testing
    /// and selections follow the glyphs where they stand. A character takes
    /// no spacing where Chrome gives it none: the letters of a cursive script
    /// such as Persian, which stay joined, and the controls, marks and
    /// joiners. Ligatures (`liga`, `clig`, `calt`) are off in spaced text
    /// unless the font's features set them.
    ///
    /// The font's `family` becomes a name that stands for the family with
    /// the spacing (`"Inter ↔-0.025em"`), so an element spaces its text with
    /// `.font_family(font(family).letter_spacing(em).family)`; two fonts
    /// spaced alike are equal. Spacing a spaced font replaces its spacing, as
    /// CSS does, and `0` gives the font back without one; a size
    /// ([`Font::size_adjust`]) stays.
    pub fn letter_spacing(mut self, em: f32) -> Font {
        if !em.is_finite() {
            return self;
        }
        let look = crate::bisim::run_size::family_look(&self.family);
        let (family, scale, _) = crate::bisim::run_size::family_variant(&self.family).unwrap_or((
            self.family.clone(),
            1.0,
            0.0,
        ));
        self.family = crate::bisim::run_size::variant_family(family, scale, em, look);
        self
    }
}

/// The features on by default that CSS has a browser turn off in spaced
/// text, Chrome's own three among them.
const LIGATURES: [&str; 3] = ["liga", "clig", "calt"];

/// `features` with ligatures off for a spaced font, those the font sets
/// left as it sets them.
pub(crate) fn features(features: &FontFeatures) -> FontFeatures {
    let set = features.tag_value_list();
    let mut all = set.to_vec();
    all.extend(
        LIGATURES
            .iter()
            .filter(|tag| !set.iter().any(|(set, _)| set == *tag))
            .map(|tag| (tag.to_string(), 0)),
    );
    FontFeatures(Arc::new(all))
}

/// Adds the letter spacing of `runs` (whose ids may carry one) to `layout`,
/// a line of `text` laid out from the same runs without it: each spaced
/// grapheme's gap after the glyphs it is drawn with, the glyphs to their
/// right moved by it, and the line's width grown by every gap.
pub(crate) fn space(layout: &mut LineLayout, text: &str, font_size: Pixels, runs: &[FontRun]) {
    // Each run's gap in pixels, by where its text ends.
    let mut gaps = SmallVec::<[(usize, Pixels); 8]>::new();
    let mut end = 0;
    for run in runs {
        end += run.len;
        let em = crate::bisim::run_size::spacing(run.font_id)
            * crate::bisim::run_size::scale(run.font_id);
        gaps.push((end, font_size * em));
    }
    let gap_at = |index: usize| {
        gaps.iter()
            .find(|(end, _)| index < *end)
            .map_or(Pixels::ZERO, |(_, gap)| *gap)
    };

    // Each glyph cluster's spacing, by the byte its text starts at: the gaps
    // of the spaced graphemes it draws.
    let mut clusters = BTreeMap::<usize, Pixels>::new();
    for glyph in layout.runs.iter().flat_map(|run| &run.glyphs) {
        clusters.insert(glyph.index, Pixels::ZERO);
    }
    if clusters.is_empty() {
        return;
    }
    let cursive = CursiveRuns::of(text);
    for (start, grapheme) in text.grapheme_indices(true) {
        let gap = gap_at(start);
        if gap == Pixels::ZERO || !takes_spacing(grapheme, cursive.at(start)) {
            continue;
        }
        if let Some((_, spacing)) = clusters.range_mut(..=start).next_back() {
            *spacing += gap;
        }
    }

    // Left to right, each cluster moves by the spacing of the clusters left
    // of it: its own gap stands on its right.
    let mut order = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| (glyph.position.x, run_ix, glyph_ix))
        })
        .collect::<Vec<_>>();
    order.sort_by(|a, b| by_x(&a.0, &b.0));
    let mut shift = Pixels::ZERO;
    let mut moved = FxHashMap::<usize, Pixels>::default();
    for (_, run_ix, glyph_ix) in order {
        let glyph = &mut layout.runs[run_ix].glyphs[glyph_ix];
        let by = match moved.get(&glyph.index) {
            Some(by) => *by,
            None => {
                let by = shift;
                shift += clusters[&glyph.index];
                moved.insert(glyph.index, by);
                by
            }
        };
        glyph.position.x += by;
    }
    layout.width += shift;
}

fn by_x(a: &Pixels, b: &Pixels) -> Ordering {
    a.partial_cmp(b).unwrap_or(Ordering::Equal)
}

/// Whether a grapheme gets letter spacing, `cursive` saying whether it is in
/// a run of cursive script.
fn takes_spacing(grapheme: &str, cursive: bool) -> bool {
    let Some(first) = grapheme.chars().next() else {
        return false;
    };
    if crate::bisim::reorder::takes_no_room(first) {
        return false;
    }
    !cursive || matches!(first, ' ' | '\t' | '\u{a0}')
}

/// Whether each character of a text is in a run of cursive script: a letter
/// by its own script, a character with none of its own (digits,
/// punctuation, spaces, symbols, marks) by the script before it, or after
/// it at the text's start, as a shaper splits text into script runs.
struct CursiveRuns {
    /// By byte index; empty when the text has no cursive letter.
    chars: Vec<(usize, bool)>,
}

impl CursiveRuns {
    fn of(text: &str) -> Self {
        if text.is_ascii() || !text.chars().any(is_cursive) {
            return CursiveRuns { chars: Vec::new() };
        }
        let mut current = None;
        let resolved = text
            .char_indices()
            .map(|(index, character)| {
                if is_cursive(character) {
                    current = Some(true);
                } else if character.is_alphabetic() {
                    current = Some(false);
                }
                (index, current)
            })
            .collect::<Vec<_>>();
        let first = resolved
            .iter()
            .find_map(|(_, cursive)| *cursive)
            .unwrap_or(false);
        CursiveRuns {
            chars: resolved
                .into_iter()
                .map(|(index, cursive)| (index, cursive.unwrap_or(first)))
                .collect(),
        }
    }

    fn at(&self, index: usize) -> bool {
        self.chars
            .binary_search_by_key(&index, |(index, _)| *index)
            .is_ok_and(|ix| self.chars[ix].1)
    }
}

/// Whether `character` is a letter (or mark, or digit) of a cursive script,
/// the scripts CSS Text names: Arabic, Syriac, N'Ko, Mandaic, Mongolian,
/// Phags-pa and Hanifi Rohingya, by their blocks, less the punctuation in
/// Arabic's that has no script of its own.
fn is_cursive(character: char) -> bool {
    match character as u32 {
        0x060c | 0x061b | 0x061f | 0x0640 | 0x06dd => false,
        0x0600..=0x06ff
        | 0x0750..=0x077f
        | 0x0870..=0x08ff
        | 0xfb50..=0xfdff
        | 0xfe70..=0xfefe
        | 0x10e60..=0x10e7f
        | 0x10ec0..=0x10eff
        | 0x1ee00..=0x1eeff => true,
        0x0700..=0x074f | 0x0860..=0x086f => true,
        0x07c0..=0x07ff => true,
        0x0840..=0x085f => true,
        0x1800..=0x18af | 0x11660..=0x1167f => true,
        0xa840..=0xa87f => true,
        0x10d00..=0x10d3f => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{CursiveRuns, features, space, takes_spacing};
    use crate::bisim::run_size::{family_variant, spacing, variant_id};
    use crate::{
        Font, FontFeatures, FontId, FontRun, FontWeight, GlyphId, LineLayout, ShapedGlyph,
        ShapedRun, font, point, px,
    };
    use std::sync::Arc;

    #[test]
    fn a_spaced_font_is_a_family_of_its_own() {
        let tight = font("Inter").letter_spacing(-0.025);
        assert_eq!(tight.family.as_ref(), "Inter \u{2194}-0.025em");
        assert_eq!(tight, font("Inter").letter_spacing(-0.025));
        assert_ne!(tight, font("Inter").letter_spacing(0.1));
        assert_eq!(
            family_variant(&tight.family),
            Some(("Inter".into(), 1.0, -0.025))
        );
        // Weight and style stay on the font.
        let bold = font("Inter").bold().letter_spacing(-0.025);
        assert_eq!(bold.weight, FontWeight::BOLD);
        assert_eq!(bold.family, tight.family);
    }

    #[test]
    fn spacing_replaces_spacing_and_keeps_a_size_in_either_order() {
        let wide = font("Inter").letter_spacing(-0.025).letter_spacing(0.1);
        assert_eq!(
            family_variant(&wide.family),
            Some(("Inter".into(), 1.0, 0.1))
        );
        assert_eq!(wide.clone().letter_spacing(0.0), font("Inter"));
        assert_eq!(wide.clone().letter_spacing(-0.0), font("Inter"));
        assert_eq!(wide.clone().letter_spacing(f32::NAN), wide);
        let sized_then_spaced = font("Mono").size_adjust(0.85).letter_spacing(0.1);
        let spaced_then_sized = font("Mono").letter_spacing(0.1).size_adjust(0.85);
        assert_eq!(sized_then_spaced, spaced_then_sized);
        assert_eq!(
            family_variant(&sized_then_spaced.family),
            Some(("Mono".into(), 0.85, 0.1))
        );
        assert_eq!(
            sized_then_spaced.family.as_ref(),
            "Mono \u{d7}0.85 \u{2194}0.1em"
        );
        // Sizing back to 1 keeps the spacing alone.
        assert_eq!(
            font("Mono")
                .letter_spacing(0.1)
                .size_adjust(0.5)
                .size_adjust(2.0)
                .family,
            font("Mono").letter_spacing(0.1).family
        );
    }

    #[test]
    fn spaced_text_has_its_ligatures_off_unless_the_font_sets_them() {
        let off = features(&FontFeatures::default());
        assert_eq!(
            off.tag_value_list(),
            [("liga".into(), 0), ("clig".into(), 0), ("calt".into(), 0)]
        );
        let set = FontFeatures(Arc::new(vec![("liga".into(), 1), ("tnum".into(), 1)]));
        assert_eq!(
            features(&set).tag_value_list(),
            [
                ("liga".into(), 1),
                ("tnum".into(), 1),
                ("clig".into(), 0),
                ("calt".into(), 0)
            ]
        );
    }

    #[test]
    fn cursive_letters_and_what_sits_among_them_take_no_spacing_but_spaces_do() {
        // Chrome 158, letter-spacing 10px on each: which characters grew.
        let spaced = |text: &str| -> Vec<bool> {
            let cursive = CursiveRuns::of(text);
            text.char_indices()
                .map(|(ix, c)| takes_spacing(&text[ix..ix + c.len_utf8()], cursive.at(ix)))
                .collect()
        };
        let f = false;
        let t = true;
        assert_eq!(spaced("سلام دنیا"), [f, f, f, f, t, f, f, f, f]);
        assert_eq!(spaced("ب ب"), [f, t, f]);
        assert_eq!(spaced("ب.ب"), [f, f, f]);
        assert_eq!(spaced("ب1ب"), [f, f, f]);
        assert_eq!(spaced("بAب"), [f, t, f]);
        assert_eq!(spaced("ب\u{200c}ب"), [f, f, f]);
        assert_eq!(spaced("שלום"), [t, t, t, t]);
        assert_eq!(spaced("!("), [t, t]);
        assert_eq!(spaced("ab سلام cd"), [t, t, t, f, f, f, f, t, t, t]);
        // Neutrals before the first letter take its script.
        assert_eq!(spaced("«سلام»"), [f, f, f, f, f, f]);
        // Bidi controls take no room, so no spacing.
        assert_eq!(spaced("\u{202b}ab\u{200f}\u{202c}"), [f, t, t, f, f]);
    }

    fn glyph(index: usize, x: f32) -> ShapedGlyph {
        ShapedGlyph {
            id: GlyphId(index as u32),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        }
    }

    fn xs(layout: &LineLayout) -> Vec<(usize, f32)> {
        let mut xs = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.index, glyph.position.x.as_f32()))
            .collect::<Vec<_>>();
        xs.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        xs
    }

    #[test]
    fn each_character_moves_by_the_gaps_left_of_it_and_the_line_grows_by_all() {
        // "abc" at 20 px, 10 px a glyph, spaced 0.1em: 2 px a gap.
        let spaced = variant_id(FontId(7), 1.0, 0.1);
        assert_eq!(spacing(spaced), 0.1);
        let mut layout = LineLayout {
            font_size: px(20.),
            width: px(30.),
            runs: vec![ShapedRun {
                font_id: FontId(7),
                glyphs: vec![glyph(0, 0.), glyph(1, 10.), glyph(2, 20.)],
            }],
            len: 3,
            ..Default::default()
        };
        space(
            &mut layout,
            "abc",
            px(20.),
            &[FontRun {
                len: 3,
                font_id: spaced,
            }],
        );
        assert_eq!(xs(&layout), [(0, 0.), (1, 12.), (2, 24.)]);
        assert_eq!(layout.width, px(36.));
    }

    #[test]
    fn a_right_to_left_run_keeps_each_gap_on_its_glyphs_right() {
        // Hebrew "אבג" as a shaper hands a right-to-left run over: in logical
        // order, the first character rightmost.
        let spaced = variant_id(FontId(7), 1.0, 0.1);
        let mut layout = LineLayout {
            font_size: px(20.),
            width: px(30.),
            runs: vec![ShapedRun {
                font_id: FontId(7),
                glyphs: vec![glyph(0, 20.), glyph(2, 10.), glyph(4, 0.)],
            }],
            len: 6,
            ..Default::default()
        };
        space(
            &mut layout,
            "אבג",
            px(20.),
            &[FontRun {
                len: 6,
                font_id: spaced,
            }],
        );
        // As Chrome draws it: the leftmost glyph stays, the first
        // character's gap is at the line's right end.
        assert_eq!(xs(&layout), [(4, 0.), (2, 12.), (0, 24.)]);
        assert_eq!(layout.width, px(36.));
    }

    #[test]
    fn a_cluster_takes_one_gap_for_each_grapheme_and_unspaced_runs_none() {
        // "e\u{301}" is one grapheme in two glyphs, "fi" one glyph for two
        // graphemes (a ligature the font could not turn off); "xy" is in a
        // run with no spacing.
        let spaced = variant_id(FontId(7), 1.0, 0.1);
        let text = "e\u{301}fixy";
        let mut layout = LineLayout {
            font_size: px(20.),
            width: px(40.),
            runs: vec![ShapedRun {
                font_id: FontId(7),
                glyphs: vec![
                    glyph(0, 0.),
                    glyph(0, 6.),
                    glyph(3, 10.),
                    glyph(5, 20.),
                    glyph(6, 30.),
                ],
            }],
            len: text.len(),
            ..Default::default()
        };
        space(
            &mut layout,
            text,
            px(20.),
            &[
                FontRun {
                    len: 5,
                    font_id: spaced,
                },
                FontRun {
                    len: 2,
                    font_id: FontId(7),
                },
            ],
        );
        assert_eq!(
            xs(&layout),
            [(0, 0.), (0, 6.), (3, 12.), (5, 26.), (6, 36.)]
        );
        assert_eq!(layout.width, px(46.));
    }

    #[test]
    fn a_sized_run_is_spaced_in_its_own_ems() {
        let small = variant_id(FontId(7), 0.5, 0.1);
        let mut layout = LineLayout {
            font_size: px(20.),
            width: px(10.),
            runs: vec![ShapedRun {
                font_id: FontId(7),
                glyphs: vec![glyph(0, 0.), glyph(1, 5.)],
            }],
            len: 2,
            ..Default::default()
        };
        space(
            &mut layout,
            "ab",
            px(20.),
            &[FontRun {
                len: 2,
                font_id: small,
            }],
        );
        assert_eq!(xs(&layout), [(0, 0.), (1, 6.)]);
        assert_eq!(layout.width, px(12.));
    }

    #[test]
    fn the_platform_gets_the_face_with_ligatures_off_and_never_a_spaced_id() {
        let platform = Arc::new(Fixed::default());
        let text_system = crate::bisim::run_size::SizedFonts::wrap(platform.clone());
        let id = text_system
            .font_id(&font("Mono").letter_spacing(0.1))
            .unwrap();
        assert_eq!(spacing(id), 0.1);
        let asked = platform.fonts.lock().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].family.as_ref(), "Mono");
        assert_eq!(asked[0].features, features(&FontFeatures::default()));

        let layout = text_system.layout_line(
            "ab cd",
            px(20.),
            &[
                FontRun {
                    len: 3,
                    font_id: id,
                },
                FontRun {
                    len: 2,
                    font_id: FontId(1),
                },
            ],
        );
        assert!(
            platform
                .runs
                .lock()
                .iter()
                .all(|run| crate::bisim::run_size::sized_face(run.font_id).is_none())
        );
        // 10 px glyphs; "ab " spaced 2 px each, "cd" not.
        assert_eq!(
            xs(&layout),
            [(0, 0.), (1, 12.), (2, 24.), (3, 36.), (4, 46.)]
        );
        assert_eq!(layout.width, px(56.));
        assert!(layout.runs.iter().all(|run| run.font_id.0 < 1 << 30));

        // The advance of a spaced font's glyph has its gap: 0.1em of 1000
        // units.
        let glyph = text_system.glyph_for_char(id, 'a').unwrap();
        assert_eq!(text_system.advance(id, glyph).unwrap().width, 600.0);
    }

    /// A platform text system with 10 px glyphs, one a character, that
    /// records what it is asked.
    #[derive(Default)]
    struct Fixed {
        fonts: parking_lot::Mutex<Vec<Font>>,
        runs: parking_lot::Mutex<Vec<FontRun>>,
    }

    impl crate::PlatformTextSystem for Fixed {
        fn add_fonts(&self, _: Vec<std::borrow::Cow<'static, [u8]>>) -> anyhow::Result<()> {
            Ok(())
        }
        fn all_font_names(&self) -> Vec<String> {
            Vec::new()
        }
        fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
            self.fonts.lock().push(descriptor.clone());
            Ok(FontId(3))
        }
        fn font_metrics(&self, _: FontId) -> crate::FontMetrics {
            crate::FontMetrics {
                units_per_em: 1000,
                ascent: 800.,
                descent: -200.,
                line_gap: 0.,
                underline_position: -100.,
                underline_thickness: 50.,
                cap_height: 700.,
                x_height: 500.,
                bounding_box: Default::default(),
            }
        }
        fn typographic_bounds(&self, _: FontId, _: GlyphId) -> anyhow::Result<crate::Bounds<f32>> {
            Ok(Default::default())
        }
        fn advance(&self, _: FontId, _: GlyphId) -> anyhow::Result<crate::Size<f32>> {
            Ok(crate::size(500., 0.))
        }
        fn glyph_for_char(&self, _: FontId, character: char) -> Option<GlyphId> {
            Some(GlyphId(character as u32))
        }
        fn glyph_raster_bounds(
            &self,
            _: &crate::RenderGlyphParams,
        ) -> anyhow::Result<crate::Bounds<crate::DevicePixels>> {
            Ok(Default::default())
        }
        fn rasterize_glyph(
            &self,
            _: &crate::RenderGlyphParams,
            raster_bounds: crate::Bounds<crate::DevicePixels>,
        ) -> anyhow::Result<(crate::Size<crate::DevicePixels>, Vec<u8>)> {
            Ok((raster_bounds.size, Vec::new()))
        }
        fn layout_line(
            &self,
            text: &str,
            font_size: crate::Pixels,
            runs: &[FontRun],
        ) -> LineLayout {
            *self.runs.lock() = runs.to_vec();
            let glyphs = text
                .char_indices()
                .enumerate()
                .map(|(ix, (index, _))| glyph(index, ix as f32 * 10.))
                .collect::<Vec<_>>();
            LineLayout {
                font_size,
                width: px(text.chars().count() as f32 * 10.),
                runs: vec![ShapedRun {
                    font_id: FontId(3),
                    glyphs,
                }],
                len: text.len(),
                ..Default::default()
            }
        }
        fn recommended_rendering_mode(
            &self,
            _: FontId,
            _: crate::Pixels,
        ) -> crate::TextRenderingMode {
            crate::TextRenderingMode::default()
        }
    }
}
