//! Where a platform's own bidi falls short of UAX #9, and the order a line
//! is put in instead.
//!
//! DirectWrite implements explicit embeddings but not isolates (X5a to X5c):
//! `پیام به #general` with the channel between FSI and PDI, as Bisim's web
//! app writes it, came out as `general#`, and an isolated `@Banana Tester`
//! as `Banana Tester@`. It also lays every line out with a left-to-right
//! paragraph level under the right-to-left embedding `bisim::bidi` gives a
//! Persian paragraph, so a tab (a segment separator, reset to the paragraph
//! level by L1) split a Persian line into pieces read left to right.
//!
//! Such a line is shaped with its isolates held as embeddings of the same
//! direction, which gets the text inside an isolate the right direction
//! (its brackets mirrored the right way), and then put in the order UAX #9
//! itself gives it (`unicode_bidi`, which implements isolates and L1): each
//! visual run in turn, its clusters by their byte index (backwards in a
//! right-to-left run), each cluster's glyphs as the shaper drew them. That
//! is also the order caret stops are computed in, so the caret goes where
//! the text is drawn.

use crate::bisim::bidi::{automatic_base, level};
use crate::{LayoutDirection, LineLayout, Pixels, ShapedGlyph, ShapedRun, point};
use std::{cmp::Ordering, collections::BTreeMap};
use unicode_bidi::{BidiClass, BidiInfo};

const LRI: char = '\u{2066}';
const RLI: char = '\u{2067}';
const FSI: char = '\u{2068}';
const PDI: char = '\u{2069}';
const LRE: char = '\u{202A}';
const RLE: char = '\u{202B}';
const PDF: char = '\u{202C}';

fn is_isolate_control(character: char) -> bool {
    matches!(character, LRI..=PDI)
}

/// `text` with each isolate (LRI, RLI or FSI ... PDI) held as an explicit
/// embedding of its direction (LRE or RLE ... PDF), for a shaper that does
/// not implement isolates; `None` when `text` has none.
///
/// Each of these characters is three bytes in UTF-8 and one unit in UTF-16,
/// so every index into the text stays where it was. An FSI takes the
/// direction of the first strong character before its PDI, skipping nested
/// isolates, or left to right when there is none (X5c). A PDI that closes no
/// isolate is kept (X6a ignores it), so it cannot close an embedding of the
/// line's own.
pub(crate) fn isolates_as_embeddings(text: &str) -> Option<String> {
    if text.is_ascii() || !text.chars().any(is_isolate_control) {
        return None;
    }
    let mut open = 0usize;
    let mut embedded = String::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        embedded.push(match character {
            LRI => {
                open += 1;
                LRE
            }
            RLI => {
                open += 1;
                RLE
            }
            FSI => {
                open += 1;
                match first_strong_in_isolate(&text[index + character.len_utf8()..]) {
                    Some(LayoutDirection::Rtl) => RLE,
                    _ => LRE,
                }
            }
            PDI if open > 0 => {
                open -= 1;
                PDF
            }
            character => character,
        });
    }
    debug_assert_eq!(embedded.len(), text.len());
    Some(embedded)
}

/// The direction of the first strong character of an isolate whose text
/// starts `rest`, before the PDI that closes it, skipping isolates nested in
/// it (P2 applied to the isolate, as X5c says).
fn first_strong_in_isolate(rest: &str) -> Option<LayoutDirection> {
    let mut nested = 0usize;
    for character in rest.chars() {
        match unicode_bidi::bidi_class(character) {
            BidiClass::LRI | BidiClass::RLI | BidiClass::FSI => nested += 1,
            BidiClass::PDI if nested == 0 => return None,
            BidiClass::PDI => nested -= 1,
            BidiClass::B => return None,
            BidiClass::L if nested == 0 => return Some(LayoutDirection::Ltr),
            BidiClass::R | BidiClass::AL if nested == 0 => return Some(LayoutDirection::Rtl),
            _ => {}
        }
    }
    None
}

/// Whether a line of `text` with base `base` must be put in UAX #9's order
/// rather than the shaper's: it has isolates, or it reads right to left and
/// has a segment separator (a tab), which L1 resets to the paragraph level.
pub(crate) fn needs_uax9_order(text: &str, base: LayoutDirection) -> bool {
    !text.is_ascii() && text.chars().any(is_isolate_control)
        || base == LayoutDirection::Rtl
            && text
                .bytes()
                .any(|byte| matches!(byte, b'\t' | b'\x0b' | b'\x1f'))
}

/// Whether `character` is drawn with no advance: joiners, marks and other
/// default ignorables (UAX #9 class BN), and the bidi controls.
pub(crate) fn takes_no_room(character: char) -> bool {
    matches!(
        unicode_bidi::bidi_class(character),
        BidiClass::BN
            | BidiClass::LRE
            | BidiClass::RLE
            | BidiClass::LRO
            | BidiClass::RLO
            | BidiClass::PDF
            | BidiClass::LRI
            | BidiClass::RLI
            | BidiClass::FSI
            | BidiClass::PDI
    ) || matches!(character, '\u{200e}' | '\u{200f}' | '\u{061c}')
}

fn by_x(a: &Pixels, b: &Pixels) -> Ordering {
    a.partial_cmp(b).unwrap_or(Ordering::Equal)
}

/// The byte indices of the clusters of `text` that `starts` holds, in the
/// visual order UAX #9 gives a line of `text` with base `base`, left to
/// right.
fn cluster_order(
    text: &str,
    base: LayoutDirection,
    starts: &BTreeMap<usize, Vec<usize>>,
) -> Vec<usize> {
    let bidi = BidiInfo::new(text, level(Some(base)));
    let mut order = Vec::with_capacity(starts.len());
    for paragraph in &bidi.paragraphs {
        let (levels, visual_runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
        for visual_run in visual_runs {
            let clusters = starts.range(visual_run.clone()).map(|(index, _)| *index);
            if levels[visual_run.start].is_rtl() {
                order.extend(clusters.rev());
            } else {
                order.extend(clusters);
            }
        }
    }
    order
}

/// A line's glyphs left to right, each with its font and advance, and the
/// positions in that list of each cluster's glyphs, by byte index.
type Clusters<'a> = (
    Vec<(crate::FontId, &'a ShapedGlyph, Pixels)>,
    BTreeMap<usize, Vec<usize>>,
);

/// The [`Clusters`] of `text`'s line `layout`.
///
/// An advance is the distance to the next glyph, except for the glyph of a
/// character that takes no room (a ZWNJ, a mark, a bidi control):
/// DirectWrite can place one inside the glyph before it (in "تب‌" the ZWNJ
/// sits 4px into the "ب"), so it gets none, and the glyph before it the
/// room up to the next glyph.
fn clusters<'a>(layout: &'a LineLayout, text: &str) -> Clusters<'a> {
    let mut glyphs = layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(move |glyph| (run.font_id, glyph)))
        .collect::<Vec<_>>();
    glyphs.sort_by(|a, b| by_x(&a.1.position.x, &b.1.position.x));
    let mut glyphs = (0..glyphs.len())
        .map(|ix| {
            let next = glyphs.get(ix + 1).map_or(layout.width, |next| next.1.position.x);
            (glyphs[ix].0, glyphs[ix].1, next - glyphs[ix].1.position.x)
        })
        .collect::<Vec<_>>();
    let mut last_with_room: Option<usize> = None;
    for ix in 0..glyphs.len() {
        let takes_no_room = text
            .get(glyphs[ix].1.index..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(takes_no_room);
        match (takes_no_room, last_with_room) {
            (true, Some(before)) => {
                let advance = std::mem::replace(&mut glyphs[ix].2, Pixels::ZERO);
                glyphs[before].2 += advance;
            }
            (true, None) => {}
            (false, _) => last_with_room = Some(ix),
        }
    }
    let mut starts = BTreeMap::<usize, Vec<usize>>::new();
    for (ix, (_, glyph, _)) in glyphs.iter().enumerate() {
        starts.entry(glyph.index).or_default().push(ix);
    }
    (glyphs, starts)
}

/// `layout`, a line of `text` shaped with base `base`, put in the visual
/// order UAX #9 gives it: its glyphs moved, not shaped again.
pub(crate) fn in_uax9_order(layout: LineLayout, text: &str, base: LayoutDirection) -> LineLayout {
    let (glyphs, starts) = clusters(&layout, text);
    let mut placed = vec![false; glyphs.len()];
    let mut order = cluster_order(text, base, &starts)
        .into_iter()
        .flat_map(|index| starts[&index].iter().copied())
        .collect::<Vec<_>>();
    for ix in &order {
        placed[*ix] = true;
    }
    // Anything the text's runs did not reach keeps its place at the end.
    order.extend((0..glyphs.len()).filter(|ix| !placed[*ix]));

    let mut runs: Vec<ShapedRun> = Vec::new();
    let mut pen = Pixels::ZERO;
    for ix in order {
        let (font_id, glyph, advance) = glyphs[ix];
        let glyph = ShapedGlyph {
            id: glyph.id,
            position: point(pen, glyph.position.y),
            index: glyph.index,
            is_emoji: glyph.is_emoji,
        };
        pen += advance;
        match runs.last_mut() {
            Some(run) if run.font_id == font_id => run.glyphs.push(glyph),
            _ => runs.push(ShapedRun {
                font_id,
                glyphs: vec![glyph],
            }),
        }
    }
    LineLayout {
        font_size: layout.font_size,
        width: layout.width,
        ascent: layout.ascent,
        descent: layout.descent,
        runs,
        len: layout.len,
    }
}

/// The base direction a line of `text` was shaped with, read from where its
/// glyphs are, when it is not its own: `Some` only when the line's own base
/// (its first strong character) does not give its glyphs' order and the
/// other base does.
///
/// For a line whose note (`bisim::line_notes`) did not travel with it: a
/// copy of a line shaped with a forced base, as GPUI Kit makes when it
/// expands the tabs of a textarea row it shaped with its paragraph's
/// direction.
pub(crate) fn base_from_glyphs(layout: &LineLayout, text: &str) -> Option<LayoutDirection> {
    if layout.len != text.len() || layout.runs.iter().all(|run| run.glyphs.is_empty()) {
        return None;
    }
    let (glyphs, starts) = clusters(layout, text);
    let mut drawn = glyphs.iter().map(|(_, glyph, _)| glyph.index).collect::<Vec<_>>();
    drawn.dedup();
    if drawn.windows(2).all(|pair| pair[0] < pair[1]) && !crate::bisim::bidi::has_bidi(text) {
        return None;
    }
    let own = automatic_base(text);
    if cluster_order(text, own, &starts) == drawn {
        return None;
    }
    let other = match own {
        LayoutDirection::Ltr => LayoutDirection::Rtl,
        LayoutDirection::Rtl => LayoutDirection::Ltr,
    };
    (cluster_order(text, other, &starts) == drawn).then_some(other)
}

/// Whether `layout`'s glyphs, in the order its runs hold them, go left to
/// right with their byte indices: a line nothing reordered. Checked before
/// [`base_from_glyphs`] without sorting anything.
pub(crate) fn in_logical_order(layout: &LineLayout) -> bool {
    let mut last: Option<(usize, Pixels)> = None;
    for glyph in layout.runs.iter().flat_map(|run| &run.glyphs) {
        if let Some((index, x)) = last
            && (glyph.index < index || glyph.position.x < x)
        {
            return false;
        }
        last = Some((glyph.index, glyph.position.x));
    }
    true
}
