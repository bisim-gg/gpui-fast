//! Bidirectional text (Unicode UAX #9) on top of shaped lines.
//!
//! A platform shaper hands back a line's glyphs in visual order, left to
//! right, each with the byte index of the character cluster it draws (on
//! Windows since Zed PR #67281). Upstream GPUI then treats the line as if
//! visual and logical order were the same, which they are not for Persian,
//! Arabic or Hebrew. From the glyphs and the text, this module works out:
//!
//! - a paragraph's base direction, from its first strong character (UAX #9
//!   P2 and P3, as HTML's `dir="auto"` does), and shaping a right-to-left
//!   paragraph with that base direction on every platform;
//! - caret stops: where the caret goes for each character boundary, so that
//!   caret placement, hit testing and selection ranges work in right-to-left
//!   and mixed text (ported from Zed PR #57239, which upstream closed without
//!   merging);
//! - splitting a shaped line so that both halves keep their visual order;
//! - wrapping a paragraph with right-to-left text in logical order, each row
//!   put in visual order on its own (UAX #9 L1 and L2), so that a wrapped
//!   Persian paragraph reads from its top row down.
//!
//! None of it changes a line without right-to-left characters or bidi
//! controls: those keep upstream's code paths.

use crate::bisim::text_direction::TextDirection;
use crate::{
    FontRun, LayoutDirection, LineLayout, LineLayoutCache, LineWrapper, Pixels, Point, ShapedGlyph,
    ShapedLine, ShapedRun, WrapBoundary, WrappedLine, WrappedLineLayout, point,
};
use smallvec::SmallVec;
use std::{cmp::Ordering, ops::Range, sync::Arc};
use unicode_bidi::{BidiClass, BidiInfo, Level};

/// Opens an explicit right-to-left embedding (UAX #9 X2).
const RLE: char = '\u{202B}';
/// A strong right-to-left mark, so trailing spaces stay inside the paragraph.
const RLM: char = '\u{200F}';
/// Opens an explicit left-to-right embedding (UAX #9 X3).
const LRE: char = '\u{202A}';
/// A strong left-to-right mark, so trailing spaces stay inside the paragraph.
const LRM: char = '\u{200E}';
/// Closes the embedding [`RLE`] or [`LRE`] opened.
const PDF: char = '\u{202C}';

/// Whether `text` holds a right-to-left character or a bidi control, the only
/// characters that can make visual order differ from logical order.
pub(crate) fn has_bidi(text: &str) -> bool {
    !text.is_ascii()
        && text.chars().any(|character| {
            matches!(
                character,
                '\u{0590}'..='\u{08ff}'
                    | '\u{200e}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{fb1d}'..='\u{fdff}'
                    | '\u{fe70}'..='\u{fefc}'
                    | '\u{10800}'..='\u{10fff}'
                    | '\u{1e800}'..='\u{1efff}'
            )
        })
}

/// The direction of a paragraph's first strong character, skipping isolates
/// (UAX #9 P2 and P3), or `None` when it has none: digits, punctuation and
/// spaces only.
pub(crate) fn paragraph_direction(text: &str) -> Option<LayoutDirection> {
    if text.is_ascii() {
        return text
            .bytes()
            .any(|byte| byte.is_ascii_alphabetic())
            .then_some(LayoutDirection::Ltr);
    }
    let mut isolates = 0usize;
    for character in text.chars() {
        match unicode_bidi::bidi_class(character) {
            BidiClass::LRI | BidiClass::RLI | BidiClass::FSI => isolates += 1,
            BidiClass::PDI => isolates = isolates.saturating_sub(1),
            BidiClass::B => break,
            BidiClass::L if isolates == 0 => return Some(LayoutDirection::Ltr),
            BidiClass::R | BidiClass::AL if isolates == 0 => return Some(LayoutDirection::Rtl),
            _ => {}
        }
    }
    None
}

/// The base direction a paragraph of `text` is shaped with when nothing
/// forces one: right to left when its first strong character is.
pub(crate) fn automatic_base(text: &str) -> LayoutDirection {
    if has_bidi(text) && paragraph_direction(text) == Some(LayoutDirection::Rtl) {
        LayoutDirection::Rtl
    } else {
        LayoutDirection::Ltr
    }
}

/// The base direction `text` is shaped with on this thread right now, when
/// it differs from the one it would get by itself: an element forced it with
/// [`crate::Styled::text_direction`]. Such a line is shaped apart from the
/// line layout cache, whose key is the text alone.
pub(crate) fn forced_base(text: &str) -> Option<LayoutDirection> {
    let base = match crate::bisim::text_direction::shaping() {
        TextDirection::Auto => return None,
        TextDirection::Ltr => LayoutDirection::Ltr,
        TextDirection::Rtl => LayoutDirection::Rtl,
    };
    (base != automatic_base(text)).then_some(base)
}

/// The UAX #9 paragraph level of a base direction, `None` for automatic.
pub(crate) fn level(base: Option<LayoutDirection>) -> Option<Level> {
    base.map(|base| match base {
        LayoutDirection::Ltr => Level::ltr(),
        LayoutDirection::Rtl => Level::rtl(),
    })
}

/// Shapes `text` as the line layout cache would, with the paragraph's own
/// base direction, or the one [`forced_base`] gives it.
///
/// DirectWrite lays every line out with a left-to-right base direction, so a
/// Persian line ending in "!" got the "!" on its right and a parenthesis
/// around Persian text mirrored the wrong way. A paragraph whose first strong
/// character is right-to-left is shaped inside a right-to-left embedding
/// instead, which every platform's bidi algorithm honours, and the embedding's
/// controls are taken out of the result again. A forced direction embeds the
/// same way: a left-to-right one only where the text would otherwise read
/// right to left, a right-to-left one always.
pub(crate) fn shape_line(
    cache: &LineLayoutCache,
    text: &str,
    font_size: Pixels,
    runs: &[FontRun],
) -> LineLayout {
    let automatic = automatic_base(text);
    let base = forced_base(text).unwrap_or(automatic);
    let embedding = match (base, automatic) {
        (LayoutDirection::Rtl, _) => Some((RLE, RLM)),
        (LayoutDirection::Ltr, LayoutDirection::Rtl) => Some((LRE, LRM)),
        (LayoutDirection::Ltr, LayoutDirection::Ltr) => None,
    };
    // The platform's shaper may not implement isolates: they go to it as
    // embeddings of the same length (`bisim::reorder`).
    let isolated = crate::bisim::reorder::isolates_as_embeddings(text);
    let shaped_text = isolated.as_deref().unwrap_or(text);
    let mut layout = match (embedding, runs.is_empty()) {
        (Some((open, mark)), false) => {
            let mut embedded = String::with_capacity(text.len() + 9);
            embedded.push(open);
            embedded.push_str(shaped_text);
            embedded.push(mark);
            embedded.push(PDF);
            let mut embedded_runs = SmallVec::<[FontRun; 4]>::from(runs);
            embedded_runs[0].len += open.len_utf8();
            if let Some(last) = embedded_runs.last_mut() {
                last.len += mark.len_utf8() + PDF.len_utf8();
            }
            let layout = crate::fast::text::shape_line(cache, &embedded, font_size, &embedded_runs);
            unembed(layout, open.len_utf8(), text.len())
        }
        _ => crate::fast::text::shape_line(cache, shaped_text, font_size, runs),
    };
    if crate::bisim::reorder::needs_uax9_order(text, base) {
        layout = crate::bisim::reorder::in_uax9_order(layout, text, base);
    } else if embedding.is_some() || has_bidi(text) {
        in_visual_order(&mut layout);
    }
    // A run's chip, once the line is in its final order.
    crate::bisim::chips::lay_out(
        &mut layout,
        text,
        runs,
        cache.platform_text_system.as_ref(),
        base,
    );
    layout
}

/// `LineLayoutCache::layout_line` for a line whose base direction an element
/// forced ([`forced_base`]): shaped apart from the cache, and noted with the
/// direction for caret mapping. `None` for every other line, which the cache
/// lays out as upstream does.
pub(crate) fn forced_line(
    cache: &LineLayoutCache,
    text: &str,
    font_size: Pixels,
    runs: &[FontRun],
    force_width: Option<Pixels>,
) -> Option<Arc<LineLayout>> {
    let base = forced_base(text)?;
    let mut layout = shape_line(cache, text, font_size, runs);
    if let Some(force_width) = force_width {
        crate::text_system::apply_force_width_to_layout(&mut layout, force_width);
    }
    let layout = Arc::new(layout);
    crate::bisim::line_notes::note_forced_line(&layout, base);
    Some(layout)
}

/// `LineLayoutCache::layout_wrapped_line` for a line whose base direction an
/// element forced, as [`forced_line`].
pub(crate) fn forced_wrapped(
    cache: &LineLayoutCache,
    text: &impl AsRef<str>,
    font_size: Pixels,
    runs: &[FontRun],
    wrap_width: Option<Pixels>,
    max_lines: Option<usize>,
) -> Option<Arc<WrappedLineLayout>> {
    let text = text.as_ref();
    let base = forced_base(text)?;
    let unwrapped = cache.layout_line::<&str>(text, font_size, runs, None);
    let wrap_boundaries = match wrap_width {
        Some(wrap_width) => unwrapped.compute_wrap_boundaries(
            text,
            wrap_width,
            max_lines,
            &mut crate::text_system::WrapScratch::default(),
        ),
        None => SmallVec::new(),
    };
    let layout = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped,
        wrap_boundaries,
        wrap_width,
    });
    let layout = wrap_logically_with(layout, text, max_lines, Some(base));
    crate::bisim::line_notes::note_forced_line(&layout.unwrapped_layout, base);
    crate::bisim::line_notes::note_forced_wrapped(&layout, base);
    Some(layout)
}

/// Whether a line of `text` with base `base` (`None`: automatic) can show in
/// another order than its bytes: it has right-to-left text or controls, or is
/// forced right to left.
pub(crate) fn reorders(text: &str, base: Option<LayoutDirection>) -> bool {
    has_bidi(text) || base == Some(LayoutDirection::Rtl)
}

/// Puts a line's runs, and each run's glyphs, in visual order, left to right.
///
/// A shaper may hand a line's runs over in logical order (DirectWrite does,
/// for runs split by font or style in a right-to-left paragraph), while
/// painting draws decorations from one glyph to the next in the order the
/// runs hold them, and wrapping walks them the same way: an underline across
/// a Persian word was drawn from its first glyph back to the run before it.
pub(crate) fn in_visual_order(layout: &mut LineLayout) {
    for run in &mut layout.runs {
        run.glyphs
            .sort_by(|a, b| by_x(&a.position.x, &b.position.x));
    }
    layout.runs.sort_by(|a, b| {
        let left = |run: &ShapedRun| run.glyphs.first().map(|glyph| glyph.position.x);
        match (left(a), left(b)) {
            (Some(a), Some(b)) => by_x(&a, &b),
            _ => Ordering::Equal,
        }
    });
}

/// Takes the glyphs of the controls around `start..start + len` out of
/// `layout` and rebases the rest to `start`.
pub(crate) fn unembed(mut layout: LineLayout, start: usize, len: usize) -> LineLayout {
    for run in &mut layout.runs {
        run.glyphs
            .retain(|glyph| glyph.index >= start && glyph.index < start + len);
        for glyph in &mut run.glyphs {
            glyph.index -= start;
        }
    }
    layout.runs.retain(|run| !run.glyphs.is_empty());
    layout.len = len;
    layout
}

/// A place the caret can stand: a logical byte index and where it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IndexPosition {
    /// The logical UTF-8 byte index.
    pub(crate) index: usize,
    /// The visual x position for this logical boundary.
    pub(crate) x: Pixels,
}

/// The caret stops of one row of a line: every character boundary, in
/// logical order and in visual order. A boundary where two visual runs meet
/// has a stop on each side.
#[derive(Clone, Debug, Default)]
pub(crate) struct CaretStops {
    /// Sorted by logical UTF-8 byte index.
    pub(crate) by_index: Vec<IndexPosition>,
    /// Sorted by visual x position.
    pub(crate) by_x: Vec<IndexPosition>,
    /// The row's glyph clusters left to right: the x span each covers and
    /// the bytes it draws (from its first byte, up to the next cluster's
    /// less the marks that draw nothing before it).
    pub(crate) cells: Vec<(Range<Pixels>, Range<usize>)>,
}

/// Whether the character at byte `index` of `text` draws anything
/// (`draws_char`).
pub(crate) fn draws(text: &str, index: usize) -> bool {
    text.get(index..)
        .and_then(|rest| rest.chars().next())
        .is_none_or(draws_char)
}

/// Whether `c` draws anything: not a bidi mark (an isolate's, an
/// embedding's, the Arabic letter mark), a zero width joiner or space, a
/// soft hyphen or another character Unicode ignores by default. A glyph
/// DirectWrite gives one takes no room.
pub(crate) fn draws_char(c: char) -> bool {
    !matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// The glyph clusters of `glyphs`, a row of `text` ending at x `end` and
/// byte `last`, left to right: the x span each covers (to the next one's
/// left edge) and the bytes it draws, from the byte its glyphs draw from to
/// the next cluster's, less the characters that draw nothing just before
/// that (an isolate's mark without a glyph is in no cluster: selecting it
/// alone paints nothing, and selecting from it on does not paint the
/// cluster before it). A cluster drawn with several glyphs is one span. A
/// glyph that draws nothing (a zero width non-joiner) shares its x with the
/// glyph beside it and goes first, so the glyph that shows takes the span.
fn cells(
    text: &str,
    glyphs: &[&ShapedGlyph],
    end: Pixels,
    last: usize,
) -> Vec<(Range<Pixels>, Range<usize>)> {
    let mut sorted = glyphs.to_vec();
    let lefts = cell_order(text, &mut sorted);
    let mut cells = Vec::<(Range<Pixels>, usize)>::with_capacity(sorted.len());
    for (ix, glyph) in sorted.iter().enumerate() {
        let left = lefts[ix];
        let right = lefts.get(ix + 1).copied().unwrap_or(end).max(left);
        match cells.last_mut() {
            Some((x, index)) if *index == glyph.index => x.end = right,
            _ => cells.push((left..right, glyph.index)),
        }
    }
    let mut starts = cells.iter().map(|(_, index)| *index).collect::<Vec<_>>();
    starts.sort_unstable();
    starts.dedup();
    cells
        .into_iter()
        .map(|(x, index)| {
            let next = starts
                .get(starts.partition_point(|start| *start <= index))
                .copied()
                .unwrap_or(last)
                .max(index);
            let first = text
                .get(index..)
                .and_then(|rest| rest.chars().next())
                .map_or(0, char::len_utf8);
            let drawn = text.get(index..next).map_or(next, |bytes| {
                index + bytes.trim_end_matches(|c| !draws_char(c)).len()
            });
            (x, index..drawn.max(index + first))
        })
        .collect()
}

/// A row of a line: its glyphs in storage order (from `glyphs.start` to
/// `glyphs.end` of the line's glyphs, flattened), the x span it covers and
/// the text it shows.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) glyphs: Range<usize>,
    pub(crate) x: Range<Pixels>,
    pub(crate) logical: Range<usize>,
}

fn by_x(a: &Pixels, b: &Pixels) -> Ordering {
    a.partial_cmp(b).unwrap_or(Ordering::Equal)
}

/// Puts `glyphs` in the order their cells run left to right and gives the x
/// each cell begins at. Glyphs at the same x, to a 256th of a pixel, put a
/// glyph that draws nothing first, so the glyph that shows takes the cell:
/// in a right-to-left run DirectWrite sums a zero width non-joiner's x and
/// the letter's in different orders, which can leave the mark a hair to the
/// letter's right. A cell never begins left of the one before it.
pub(crate) fn cell_order(text: &str, glyphs: &mut [&ShapedGlyph]) -> Vec<Pixels> {
    let key = |x: Pixels| (x.0 * 256.).round() as i64;
    glyphs.sort_by(|a, b| {
        key(a.position.x)
            .cmp(&key(b.position.x))
            .then_with(|| draws(text, a.index).cmp(&draws(text, b.index)))
            .then_with(|| by_x(&a.position.x, &b.position.x))
    });
    let mut left = Pixels(f32::NEG_INFINITY);
    glyphs
        .iter()
        .map(|glyph| {
            left = left.max(glyph.position.x);
            left
        })
        .collect()
}

/// The caret stops of the glyphs `glyphs`, which show `logical` of `text`
/// between `x.start` and `x.end`, as Zed PR #57239 computes them for a whole
/// line: for each visual run of the row, a left-to-right run puts a boundary
/// on the left edge of the glyph that begins there, and a right-to-left run
/// on the left edge of the glyph just before it, its run start on the run's
/// right edge.
fn row_stops(
    bidi: &BidiInfo,
    text: &str,
    glyphs: &[&ShapedGlyph],
    logical: Range<usize>,
    x: Range<Pixels>,
    stops: &mut Vec<IndexPosition>,
) {
    let mut sorted = glyphs.to_vec();
    sorted.sort_by(|a, b| by_x(&a.position.x, &b.position.x));
    let edges = sorted
        .iter()
        .enumerate()
        .map(|(ix, glyph)| {
            let right = sorted.get(ix + 1).map_or(x.end, |next| next.position.x);
            (glyph.index, glyph.position.x, right)
        })
        .collect::<Vec<_>>();

    // Where the visual run before the current one ends: a run with no
    // glyphs (an isolate's PDI, a mark) sits there, and so do its stops.
    let mut pen = x.start;
    for paragraph in &bidi.paragraphs {
        let start = paragraph.range.start.max(logical.start);
        let end = paragraph.range.end.min(logical.end);
        if start >= end {
            continue;
        }
        let (levels, visual_runs) = bidi.visual_runs(paragraph, start..end);
        for visual_run in visual_runs {
            let Some(level) = levels.get(visual_run.start) else {
                continue;
            };
            let run_glyphs = edges
                .iter()
                .filter(|(index, _, _)| visual_run.contains(index))
                .copied()
                .collect::<Vec<_>>();
            let Some(&(_, run_left, _)) = run_glyphs.first() else {
                for (offset, _) in text[visual_run.clone()].char_indices() {
                    stops.push(IndexPosition {
                        index: visual_run.start + offset,
                        x: pen,
                    });
                }
                stops.push(IndexPosition {
                    index: visual_run.end,
                    x: pen,
                });
                continue;
            };
            let run_right = run_glyphs.last().map_or(x.end, |(_, _, right)| *right);
            pen = run_right;
            let mut by_index = run_glyphs.clone();
            by_index.sort_by_key(|(index, _, _)| *index);

            let mut boundaries = text[visual_run.clone()]
                .char_indices()
                .map(|(offset, _)| visual_run.start + offset)
                .chain([visual_run.end])
                .collect::<Vec<_>>();
            boundaries.sort_unstable();
            boundaries.dedup();

            let mut glyph_ix = 0;
            for boundary in boundaries {
                while glyph_ix < by_index.len() && by_index[glyph_ix].0 < boundary {
                    glyph_ix += 1;
                }
                let x = if level.is_rtl() {
                    if boundary == visual_run.start {
                        run_right
                    } else if glyph_ix > 0 {
                        // The left edge of the cluster before it: its
                        // leftmost glyph (a chip's padding, `bisim::chips`).
                        let cluster = by_index[glyph_ix - 1].0;
                        by_index[..glyph_ix]
                            .iter()
                            .rev()
                            .take_while(|(index, _, _)| *index == cluster)
                            .map(|(_, left, _)| *left)
                            .fold(by_index[glyph_ix - 1].1, |a, b| if b < a { b } else { a })
                    } else {
                        run_left
                    }
                } else if boundary == visual_run.end {
                    run_right
                } else {
                    by_index
                        .get(glyph_ix)
                        .map_or(run_left, |(_, left, _)| *left)
                };
                stops.push(IndexPosition { index: boundary, x });
            }
        }
    }
}

impl CaretStops {
    fn from_unsorted(
        mut by_index: Vec<IndexPosition>,
        cells: Vec<(Range<Pixels>, Range<usize>)>,
    ) -> Self {
        by_index.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| by_x(&a.x, &b.x)));
        by_index.dedup_by(|a, b| a.index == b.index && a.x == b.x);
        let mut by_x_positions = by_index.clone();
        by_x_positions.sort_by(|a, b| by_x(&a.x, &b.x).then_with(|| a.index.cmp(&b.index)));
        Self {
            by_index,
            by_x: by_x_positions,
            cells,
        }
    }

    /// The caret stops of a whole, unwrapped line showing `text` with base
    /// `base` (`None`: automatic), or `None` when the text can't be reordered
    /// and upstream's glyph walk is right.
    pub(crate) fn for_line(
        layout: &LineLayout,
        text: &str,
        base: Option<LayoutDirection>,
    ) -> Option<Self> {
        if text.is_empty() || layout.len != text.len() || !reorders(text, base) {
            return None;
        }
        let bidi = BidiInfo::new(text, level(base));
        if !bidi.has_rtl() && base != Some(LayoutDirection::Rtl) {
            return None;
        }
        let glyphs = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .collect::<Vec<_>>();
        let mut stops = Vec::new();
        row_stops(
            &bidi,
            text,
            &glyphs,
            0..text.len(),
            Pixels::ZERO..layout.width,
            &mut stops,
        );
        Some(Self::from_unsorted(
            stops,
            cells(text, &glyphs, layout.width, text.len()),
        ))
    }

    /// The caret stops of each row of `rows`, of a line with base `base`.
    pub(crate) fn for_rows(
        layout: &LineLayout,
        text: &str,
        rows: &[Row],
        base: Option<LayoutDirection>,
    ) -> Vec<Self> {
        let bidi = BidiInfo::new(text, level(base));
        let glyphs = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .collect::<Vec<_>>();
        rows.iter()
            .map(|row| {
                let mut stops = Vec::new();
                row_stops(
                    &bidi,
                    text,
                    &glyphs[row.glyphs.clone()],
                    row.logical.clone(),
                    row.x.clone(),
                    &mut stops,
                );
                Self::from_unsorted(
                    stops,
                    cells(
                        text,
                        &glyphs[row.glyphs.clone()],
                        row.x.end,
                        row.logical.end,
                    ),
                )
            })
            .collect()
    }

    /// The index of the character under `x`, as [`LineLayout::index_for_x`]
    /// finds it, `None` at or past `width`.
    pub(crate) fn index_for_x(&self, x: Pixels, width: Pixels) -> Option<usize> {
        if x >= width {
            return None;
        }
        let positions = &self.by_x;
        if let Some(group) = exact_visual_group(positions, x) {
            return Some(preferred_index_for_visual_group(positions, group));
        }
        // The character under `x` is the cluster whose glyphs cover it.
        // Pairing the boundaries on either side of `x` (as #57239 did, and
        // this after it, taking the pair one character apart) can name its
        // neighbour where runs meet: in a two-digit number inside Persian
        // text both digits' outer edges hold the same two boundaries, and
        // the "5" of "25" was taken for the "2".
        let Some((first, first_bytes)) = self.cells.first() else {
            return positions.first().map(|position| position.index);
        };
        if x < first.start {
            return Some(first_bytes.start);
        }
        let at = self
            .cells
            .partition_point(|(cell, _)| cell.start <= x)
            .saturating_sub(1);
        Some(self.cells[at].1.start)
    }

    /// The character boundary closest to `x`, as
    /// [`LineLayout::closest_index_for_x`] finds it.
    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        let positions = &self.by_x;
        if let Some(group) = exact_visual_group(positions, x) {
            return preferred_index_for_visual_group(positions, group);
        }
        let Some(mut left) = positions.first().copied() else {
            return 0;
        };
        if x < left.x {
            return left.index;
        }
        for right in positions.iter().copied().skip(1) {
            if right.x == left.x {
                left = right;
                continue;
            }
            if x < right.x {
                return if right.x - x < x - left.x {
                    right.index
                } else {
                    left.index
                };
            }
            left = right;
        }
        left.index
    }

    /// Where the caret shows for `index`: the rightmost of its stops, or the
    /// stop of the next boundary when `index` falls inside a cluster.
    pub(crate) fn x_for_index(&self, index: usize) -> Option<Pixels> {
        if let Some(position) = self
            .by_index
            .iter()
            .filter(|position| position.index == index)
            .max_by(|a, b| by_x(&a.x, &b.x))
        {
            return Some(position.x);
        }
        self.by_index
            .iter()
            .filter(|position| position.index > index)
            .min_by_key(|position| position.index)
            .map(|position| position.x)
    }

    /// The index on the left of the visual boundary at `x`.
    pub(crate) fn index_before_visual_boundary(&self, x: Pixels) -> usize {
        if let Some(group) = exact_visual_group(&self.by_x, x) {
            self.by_x[group.start].index
        } else {
            self.closest_index_for_x(x)
        }
    }

    /// The index on the right of the visual boundary at `x`.
    pub(crate) fn index_after_visual_boundary(&self, x: Pixels) -> usize {
        if let Some(group) = exact_visual_group(&self.by_x, x) {
            self.by_x[group.end - 1].index
        } else {
            self.closest_index_for_x(x)
        }
    }

    /// The visual x ranges a logical byte range covers, left to right.
    pub(crate) fn x_ranges_for_range(&self, range: Range<usize>) -> SmallVec<[Range<Pixels>; 2]> {
        let mut ranges = SmallVec::new();
        if range.start >= range.end {
            return ranges;
        }
        // Each cluster with a character in the range, where its glyphs show.
        // A space beside a word of the other direction is a cluster of its
        // own, so selecting the word leaves it out. Pairing the boundaries
        // at each x instead (as `index_for_x` did) left a two-digit number's
        // second digit out of a selection and painted its first twice.
        for (x, bytes) in &self.cells {
            if bytes.start < range.end && range.start < bytes.end {
                push_x_range(&mut ranges, x.start, x.end);
            }
        }
        ranges
    }
}

fn exact_visual_group(positions: &[IndexPosition], x: Pixels) -> Option<Range<usize>> {
    let start = positions.iter().position(|position| position.x == x)?;
    let end = positions[start..]
        .iter()
        .position(|position| position.x != x)
        .map_or(positions.len(), |offset| start + offset);
    Some(start..end)
}

fn preferred_index_for_visual_group(positions: &[IndexPosition], group: Range<usize>) -> usize {
    if group.len() == 1 {
        return positions[group.start].index;
    }
    let previous_interval = group
        .start
        .checked_sub(1)
        .map(|left_ix| (positions[left_ix], positions[group.start]));
    let next_interval = positions
        .get(group.end)
        .map(|right| (positions[group.end - 1], *right));
    if previous_interval.is_some_and(|(left, right)| left.index < right.index) {
        positions[group.start].index
    } else if next_interval.is_some_and(|(left, right)| left.index < right.index) {
        positions[group.end - 1].index
    } else {
        positions[group.start].index
    }
}

fn push_x_range(ranges: &mut SmallVec<[Range<Pixels>; 2]>, start_x: Pixels, end_x: Pixels) {
    let (start_x, end_x) = if start_x <= end_x {
        (start_x, end_x)
    } else {
        (end_x, start_x)
    };
    if start_x == end_x {
        return;
    }
    if let Some(last) = ranges.last_mut()
        && last.end == start_x
    {
        last.end = end_x;
        return;
    }
    ranges.push(start_x..end_x);
}

/// Caret mapping of a shaped line that knows its text, so that right-to-left
/// and mixed lines map their indices and positions in visual order. These
/// shadow [`LineLayout`]'s methods of the same names, which a `ShapedLine`
/// reaches through `Deref` and which walk glyphs as if they were in logical
/// order; a line without right-to-left text answers exactly as they do.
impl ShapedLine {
    /// Install a new layout of the same text after its glyphs have moved
    /// (for example to expand tabs). Keep an explicitly forced paragraph
    /// direction, and recompute the caret stops from their new positions.
    pub fn reposition_glyphs(&mut self, layout: LineLayout) {
        debug_assert_eq!(layout.len, self.text.len());
        let base = crate::bisim::line_notes::forced_line(&self.layout);
        self.layout = Arc::new(layout);
        if let Some(base) = base {
            crate::bisim::line_notes::note_forced_line(&self.layout, base);
        }
    }

    /// The index of the character at the given x coordinate.
    pub fn index_for_x(&self, x: Pixels) -> Option<usize> {
        match crate::bisim::line_notes::line_stops(&self.layout, &self.text) {
            Some(stops) => stops.index_for_x(x, self.layout.width),
            None => self.layout.index_for_x(x),
        }
    }

    /// The character boundary closest to the given x coordinate.
    pub fn closest_index_for_x(&self, x: Pixels) -> usize {
        match crate::bisim::line_notes::line_stops(&self.layout, &self.text) {
            Some(stops) => stops.closest_index_for_x(x),
            None => self.layout.closest_index_for_x(x),
        }
    }

    /// The x position of the caret at the given index.
    pub fn x_for_index(&self, index: usize) -> Pixels {
        crate::bisim::line_notes::line_stops(&self.layout, &self.text)
            .and_then(|stops| stops.x_for_index(index))
            .unwrap_or_else(|| self.layout.x_for_index(index))
    }

    /// The visual x ranges a logical byte range covers, left to right: one
    /// range for left-to-right text, and one per visual run it crosses in
    /// mixed text. Use it to paint a selection.
    pub fn x_ranges_for_range(&self, range: Range<usize>) -> SmallVec<[Range<Pixels>; 2]> {
        match crate::bisim::line_notes::line_stops(&self.layout, &self.text) {
            Some(stops) => stops.x_ranges_for_range(range),
            None => {
                let mut ranges = SmallVec::new();
                if range.start < range.end {
                    push_x_range(
                        &mut ranges,
                        self.layout.x_for_index(range.start),
                        self.layout.x_for_index(range.end),
                    );
                }
                ranges
            }
        }
    }

    /// The base direction this line was shaped with: the one an element
    /// forced, or its first strong character's, `None` when it has none.
    pub fn paragraph_direction(&self) -> Option<LayoutDirection> {
        crate::bisim::line_notes::forced_line(&self.layout)
            .or_else(|| paragraph_direction(&self.text))
    }
}

/// The rows of `line`: one per wrap boundary and one more.
pub(crate) fn rows(line: &WrappedLineLayout) -> Vec<Row> {
    let layout = &line.unwrapped_layout;
    let mut flat_starts = Vec::with_capacity(layout.runs.len());
    let mut total = 0;
    for run in &layout.runs {
        flat_starts.push(total);
        total += run.glyphs.len();
    }
    let glyph_at = |flat: usize| -> Option<&ShapedGlyph> {
        let run_ix = flat_starts
            .partition_point(|start| *start <= flat)
            .checked_sub(1)?;
        layout.runs[run_ix].glyphs.get(flat - flat_starts[run_ix])
    };
    let mut starts = vec![0];
    for boundary in &line.wrap_boundaries {
        if let Some(start) = flat_starts.get(boundary.run_ix) {
            starts.push(start + boundary.glyph_ix);
        }
    }
    let mut rows = Vec::with_capacity(starts.len());
    for (row_ix, &start) in starts.iter().enumerate() {
        let end = starts.get(row_ix + 1).copied().unwrap_or(total);
        let x_start = if row_ix == 0 {
            Pixels::ZERO
        } else {
            glyph_at(start).map_or(layout.width, |glyph| glyph.position.x)
        };
        let x_end = if end < total {
            glyph_at(end).map_or(layout.width, |glyph| glyph.position.x)
        } else {
            layout.width
        };
        let logical_start = if row_ix == 0 {
            0
        } else {
            (start..end)
                .filter_map(glyph_at)
                .map(|glyph| glyph.index)
                .min()
                .unwrap_or(layout.len)
        };
        rows.push(Row {
            glyphs: start..end,
            x: x_start..x_end,
            logical: logical_start..layout.len,
        });
    }
    for row_ix in 1..rows.len() {
        let next_start = rows[row_ix].logical.start;
        rows[row_ix - 1].logical.end = next_start;
    }
    rows
}

/// The byte index the row beginning at `boundary` of `line` starts at, for
/// `TextLayout::wrapped_text`. Upstream reads the boundary glyph's index,
/// which for a line with right-to-left text (rows in logical order, each in
/// visual order: see [`wrap_logically`]) is the row's leftmost glyph, not
/// its first character.
pub(crate) fn wrap_boundary_index(
    line: &Arc<WrappedLineLayout>,
    text: &str,
    boundary: &WrapBoundary,
) -> usize {
    let glyph_index = line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index;
    let Some(stops) = crate::bisim::line_notes::wrapped_stops(line, text) else {
        return glyph_index;
    };
    let row_ix = line
        .wrap_boundaries
        .iter()
        .position(|candidate| candidate == boundary)
        .map_or(0, |ix| ix + 1);
    stops
        .rows
        .get(row_ix)
        .map_or(glyph_index, |row| row.logical.start)
}

/// A wrapped line's rows and the caret stops of each.
pub(crate) struct WrappedStops {
    pub(crate) rows: Vec<Row>,
    pub(crate) stops: Vec<CaretStops>,
}

impl WrappedStops {
    /// The rows and caret stops of `line` showing `text` with base `base`
    /// (`None`: automatic), or `None` when the line can't be reordered: its
    /// rows are then upstream's, in visual and logical order alike.
    pub(crate) fn for_line(
        line: &WrappedLineLayout,
        text: &str,
        base: Option<LayoutDirection>,
    ) -> Option<Self> {
        if line.unwrapped_layout.len != text.len() || !reorders(text, base) {
            return None;
        }
        let rows = rows(line);
        let stops = CaretStops::for_rows(&line.unwrapped_layout, text, &rows, base);
        Some(Self { rows, stops })
    }
}

/// Caret mapping of a wrapped line that knows its text. A wrapped line with
/// right-to-left text has its rows in logical order, each in visual order
/// (see [`wrap_logically`]), and these find indices and positions row by
/// row. They shadow [`WrappedLineLayout`]'s methods of the same names, which
/// a `WrappedLine` reaches through `Deref`; a line without right-to-left
/// text answers exactly as they do.
impl WrappedLine {
    /// The index corresponding to a given position in this layout for the given line height.
    pub fn index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self.bisim_index_for_position(position, line_height, false)
    }

    /// The closest index to a given position in this layout for the given line height.
    pub fn closest_index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self.bisim_index_for_position(position, line_height, true)
    }

    fn bisim_index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
        closest: bool,
    ) -> Result<usize, usize> {
        let Some(wrapped) = crate::bisim::line_notes::wrapped_stops(&self.layout, &self.text)
        else {
            return if closest {
                self.layout
                    .closest_index_for_position(position, line_height)
            } else {
                self.layout.index_for_position(position, line_height)
            };
        };
        let row_ix = (position.y / line_height).max(0.) as usize;
        let (Some(row), Some(stops)) = (wrapped.rows.get(row_ix), wrapped.stops.get(row_ix)) else {
            return Err(0);
        };
        let x = position.x + row.x.start;
        if x < row.x.start {
            Err(stops.index_after_visual_boundary(row.x.start))
        } else if x >= row.x.end {
            Err(stops.index_before_visual_boundary(row.x.end))
        } else if closest {
            Ok(stops.closest_index_for_x(x))
        } else {
            stops
                .index_for_x(x, row.x.end)
                .ok_or_else(|| stops.index_before_visual_boundary(row.x.end))
        }
    }

    /// Returns the pixel position for the given byte index.
    pub fn position_for_index(&self, index: usize, line_height: Pixels) -> Option<Point<Pixels>> {
        let Some(wrapped) = crate::bisim::line_notes::wrapped_stops(&self.layout, &self.text)
        else {
            return self.layout.position_for_index(index, line_height);
        };
        for (row_ix, (row, stops)) in wrapped.rows.iter().zip(&wrapped.stops).enumerate() {
            if index >= row.logical.start && index <= row.logical.end {
                let x = stops.x_for_index(index)?;
                return Some(point(x - row.x.start, line_height * row_ix as f32));
            }
        }
        None
    }

    /// The visual ranges a logical byte range covers, one per row and visual
    /// run, each as the row it is on and its x span within that row.
    pub fn x_ranges_for_range(&self, range: Range<usize>) -> Vec<(usize, Range<Pixels>)> {
        let Some(wrapped) = crate::bisim::line_notes::wrapped_stops(&self.layout, &self.text)
        else {
            let line = ShapedLine {
                layout: self.layout.unwrapped_layout.clone(),
                text: self.text.clone(),
                decoration_runs: SmallVec::new(),
            };
            let rows = rows(&self.layout);
            let mut ranges = Vec::new();
            for (row_ix, row) in rows.iter().enumerate() {
                for x in line.x_ranges_for_range(range.clone()) {
                    let start = x.start.max(row.x.start);
                    let end = x.end.min(row.x.end);
                    if start < end {
                        ranges.push((row_ix, start - row.x.start..end - row.x.start));
                    }
                }
            }
            return ranges;
        };
        let mut ranges = Vec::new();
        for (row_ix, (row, stops)) in wrapped.rows.iter().zip(&wrapped.stops).enumerate() {
            for x in stops.x_ranges_for_range(range.clone()) {
                ranges.push((row_ix, x.start - row.x.start..x.end - row.x.start));
            }
        }
        ranges
    }

    /// The base direction this line was shaped with: the one an element
    /// forced, or its first strong character's, `None` when it has none.
    pub fn paragraph_direction(&self) -> Option<LayoutDirection> {
        crate::bisim::line_notes::forced_wrapped(&self.layout)
            .or_else(|| paragraph_direction(&self.text))
    }
}

/// Splits `layout` at `byte_index`, as Zed PR #57239 splits a shaped line:
/// glyphs go to the half their byte index falls in, and each half is packed
/// from its own left edge in the visual order it had. For a line in logical
/// order this is [`LineLayout::split_at`]; for one with right-to-left text it
/// keeps each half free of the other's gaps.
pub(crate) fn split_layout(layout: &LineLayout, byte_index: usize) -> (LineLayout, LineLayout) {
    if layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
        .is_sorted()
    {
        // In logical order: upstream's split, which also keeps the room
        // before the first glyph and after the last.
        return layout.split_at(byte_index);
    }
    let mut glyph_edges = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| (run_ix, glyph_ix, glyph))
        })
        .collect::<Vec<_>>();
    glyph_edges.sort_by(|a, b| by_x(&a.2.position.x, &b.2.position.x));

    let mut left_positions = layout
        .runs
        .iter()
        .map(|run| vec![None; run.glyphs.len()])
        .collect::<Vec<_>>();
    let mut right_positions = left_positions.clone();
    let mut left_right = Pixels::ZERO;
    let mut right_right = Pixels::ZERO;
    let mut ix = 0;
    while ix < glyph_edges.len() {
        let glyph_left = glyph_edges[ix].2.position.x;
        let mut next_ix = ix + 1;
        while next_ix < glyph_edges.len() && glyph_edges[next_ix].2.position.x == glyph_left {
            next_ix += 1;
        }
        let glyph_right = glyph_edges
            .get(next_ix)
            .map_or(layout.width, |(_, _, next)| next.position.x);
        let glyph_width = glyph_right - glyph_left;
        let group = &glyph_edges[ix..next_ix];

        if group.iter().any(|(_, _, glyph)| glyph.index < byte_index) {
            for (run_ix, glyph_ix, glyph) in group {
                if glyph.index < byte_index {
                    left_positions[*run_ix][*glyph_ix] =
                        Some(left_right + (glyph.position.x - glyph_left));
                }
            }
            left_right += glyph_width;
        }
        if group.iter().any(|(_, _, glyph)| glyph.index >= byte_index) {
            for (run_ix, glyph_ix, glyph) in group {
                if glyph.index >= byte_index {
                    right_positions[*run_ix][*glyph_ix] =
                        Some(right_right + (glyph.position.x - glyph_left));
                }
            }
            right_right += glyph_width;
        }
        ix = next_ix;
    }

    let mut left_runs = Vec::new();
    let mut right_runs = Vec::new();
    for (run_ix, run) in layout.runs.iter().enumerate() {
        let mut left_glyphs = Vec::new();
        let mut right_glyphs = Vec::new();
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            if let Some(x) = left_positions[run_ix][glyph_ix] {
                left_glyphs.push(ShapedGlyph {
                    id: glyph.id,
                    position: point(x, glyph.position.y),
                    index: glyph.index,
                    is_emoji: glyph.is_emoji,
                });
            } else if let Some(x) = right_positions[run_ix][glyph_ix] {
                right_glyphs.push(ShapedGlyph {
                    id: glyph.id,
                    position: point(x, glyph.position.y),
                    index: glyph.index - byte_index,
                    is_emoji: glyph.is_emoji,
                });
            }
        }
        if !left_glyphs.is_empty() {
            left_runs.push(ShapedRun {
                font_id: run.font_id,
                glyphs: left_glyphs,
            });
        }
        if !right_glyphs.is_empty() {
            right_runs.push(ShapedRun {
                font_id: run.font_id,
                glyphs: right_glyphs,
            });
        }
    }

    let left = LineLayout {
        font_size: layout.font_size,
        width: left_right,
        ascent: layout.ascent,
        descent: layout.descent,
        runs: left_runs,
        len: byte_index,
    };
    let right = LineLayout {
        font_size: layout.font_size,
        width: right_right,
        ascent: layout.ascent,
        descent: layout.descent,
        runs: right_runs,
        len: layout.len - byte_index,
    };
    (left, right)
}

/// Wraps a line with right-to-left text again, in logical order.
///
/// Upstream wraps a line by walking its glyphs left to right, which is
/// logical order only for left-to-right text: a Persian paragraph got its
/// last words on its first row. A line `layout` wrapped into more than one
/// row that holds right-to-left text is broken into rows in logical order
/// instead, at the same break opportunities, and each row is put in visual
/// order on its own by UAX #9 (L1, L2). The rows are laid end to end in a new
/// unwrapped layout, a wrap boundary at the first glyph of each, so that
/// everything that paints, measures or hit-tests a [`WrappedLineLayout`]
/// row by row works unchanged.
pub(crate) fn wrap_logically(
    layout: Arc<WrappedLineLayout>,
    text: &str,
    max_lines: Option<usize>,
) -> Arc<WrappedLineLayout> {
    wrap_logically_with(layout, text, max_lines, None)
}

/// [`wrap_logically`], for a line with base `base` (`None`: automatic).
pub(crate) fn wrap_logically_with(
    layout: Arc<WrappedLineLayout>,
    text: &str,
    max_lines: Option<usize>,
    base: Option<LayoutDirection>,
) -> Arc<WrappedLineLayout> {
    let Some(wrap_width) = layout.wrap_width else {
        return layout;
    };
    let unwrapped = &layout.unwrapped_layout;
    if layout.wrap_boundaries.is_empty() || unwrapped.len != text.len() || !reorders(text, base) {
        return layout;
    }
    let bidi = BidiInfo::new(text, level(base));
    if !bidi.has_rtl() && base != Some(LayoutDirection::Rtl) {
        return layout;
    }

    // The glyphs in visual order, each with its advance on the unwrapped line.
    let mut glyphs = unwrapped
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(move |glyph| (run.font_id, glyph)))
        .collect::<Vec<_>>();
    glyphs.sort_by(|a, b| by_x(&a.1.position.x, &b.1.position.x));
    let advances = (0..glyphs.len())
        .map(|ix| {
            glyphs
                .get(ix + 1)
                .map_or(unwrapped.width, |next| next.1.position.x)
                - glyphs[ix].1.position.x
        })
        .collect::<Vec<_>>();

    // How wide each cluster is, at the byte index it begins at.
    let mut cluster_width = vec![Pixels::ZERO; text.len() + 1];
    let mut is_cluster_start = vec![false; text.len() + 1];
    for ((_, glyph), advance) in glyphs.iter().zip(&advances) {
        if glyph.index < text.len() {
            cluster_width[glyph.index] += *advance;
            is_cluster_start[glyph.index] = true;
        }
    }
    let rows = logical_rows(
        text,
        &cluster_width,
        &is_cluster_start,
        wrap_width,
        max_lines,
        Some(unwrapped.as_ref()),
    );

    // Each row's visual runs, laid out end to end.
    let mut runs: Vec<ShapedRun> = Vec::new();
    let mut wrap_boundaries = SmallVec::new();
    let mut pen = Pixels::ZERO;
    for (row_ix, row) in rows.iter().enumerate() {
        let mut row_started = false;
        for paragraph in &bidi.paragraphs {
            let start = paragraph.range.start.max(row.start);
            let end = paragraph.range.end.min(row.end);
            if start >= end {
                continue;
            }
            let (_, visual_runs) = bidi.visual_runs(paragraph, start..end);
            for visual_run in visual_runs {
                for (ix, (font_id, glyph)) in glyphs.iter().enumerate() {
                    if !visual_run.contains(&glyph.index) {
                        continue;
                    }
                    let glyph = ShapedGlyph {
                        id: glyph.id,
                        position: point(pen, glyph.position.y),
                        index: glyph.index,
                        is_emoji: glyph.is_emoji,
                    };
                    pen += advances[ix];
                    match runs.last_mut() {
                        Some(run) if run.font_id == *font_id => run.glyphs.push(glyph),
                        _ => runs.push(ShapedRun {
                            font_id: *font_id,
                            glyphs: vec![glyph],
                        }),
                    }
                    if !row_started {
                        row_started = true;
                        if row_ix > 0 {
                            let run_ix = runs.len() - 1;
                            wrap_boundaries.push(WrapBoundary {
                                run_ix,
                                glyph_ix: runs[run_ix].glyphs.len() - 1,
                            });
                        }
                    }
                }
            }
        }
    }
    // Each glyph is placed at the sum of the advances before it in its run,
    // taken in the order the shaper put them: the run keeps its kerning and
    // the offsets of its marks.
    Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(LineLayout {
            font_size: unwrapped.font_size,
            width: pen,
            ascent: unwrapped.ascent,
            descent: unwrapped.descent,
            runs,
            len: unwrapped.len,
        }),
        wrap_boundaries,
        wrap_width: layout.wrap_width,
    })
}

/// A bidi formatting character: an isolate (U+2066 to U+2069), an embedding
/// or override (U+202A to U+202E), or a mark (U+200E, U+200F, U+061C).
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{2066}'..='\u{2069}' | '\u{202A}'..='\u{202E}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

/// Gives back to `breaks` (sorted) the row break opportunities of `text`
/// that stand before bidi formatting characters. A shaper gives those
/// characters no glyph, so a break before one, as before the isolate a
/// mention opens after a space (`with \u{2068}@Sara\u{2069}`), starts no
/// cluster: upstream's wrap dropped it, as it drops a break inside a
/// cluster, and the word before the isolate went to the next row with it,
/// where the web breaks between them. One is given back where every
/// character from it to the next character that `starts` a cluster is such
/// a control; any other break that starts none stays dropped.
pub(crate) fn breaks_before_controls(
    text: &str,
    starts: &dyn Fn(usize) -> bool,
    breaks: &mut Vec<usize>,
) {
    if !text.contains(is_bidi_control) {
        return;
    }
    let mut added = false;
    for at in LineWrapper::break_indices(text) {
        if at == 0 || at >= text.len() || starts(at) || breaks.contains(&at) {
            continue;
        }
        let rest = &text[at..];
        let controls = rest.find(|c| !is_bidi_control(c)).unwrap_or(rest.len());
        let next = at + controls;
        if controls > 0 && next < text.len() && starts(next) {
            breaks.push(at);
            added = true;
        }
    }
    if added {
        breaks.sort_unstable();
        breaks.dedup();
    }
}

/// Breaks `text` into rows no wider than `wrap_width` where it can, in
/// logical order: at the line break opportunities that begin a cluster,
/// spaces at a row's end hanging past it, and inside a word only when the
/// word alone is wider than a row.
fn logical_rows(
    text: &str,
    cluster_width: &[Pixels],
    is_cluster_start: &[bool],
    wrap_width: Pixels,
    max_lines: Option<usize>,
    chips: Option<&LineLayout>,
) -> Vec<Range<usize>> {
    let mut breaks = LineWrapper::break_indices(text)
        .filter(|index| *index > 0 && *index < text.len() && is_cluster_start[*index])
        .collect::<Vec<_>>();
    breaks_before_controls(text, &|index| is_cluster_start[index], &mut breaks);
    if let Some(layout) = chips {
        crate::bisim::chips::keep_breaks(layout, &mut breaks);
    }
    breaks.push(text.len());
    breaks.dedup();

    let width_of = |range: Range<usize>| -> Pixels {
        cluster_width[range]
            .iter()
            .copied()
            .fold(Pixels::ZERO, |a, b| a + b)
    };
    let visible_end = |range: Range<usize>| -> usize {
        let trimmed = text[range.clone()].trim_end_matches(char::is_whitespace);
        range.start + trimmed.len()
    };
    let max_rows = max_lines.unwrap_or(usize::MAX).max(1);

    let mut rows = Vec::new();
    let mut row_start = 0;
    let mut row_width = Pixels::ZERO;
    let mut segment_start = 0;
    for segment_end in breaks {
        let segment = segment_start..segment_end;
        let segment_width = width_of(segment.clone());
        let visible_width = width_of(segment.start..visible_end(segment.clone()));
        if rows.len() + 1 < max_rows {
            if row_start < segment.start && row_width + visible_width > wrap_width {
                rows.push(row_start..segment.start);
                row_start = segment.start;
                row_width = Pixels::ZERO;
            }
            if row_start == segment.start && visible_width > wrap_width {
                // A word wider than a row breaks between its clusters.
                let mut cluster_row_width = Pixels::ZERO;
                for index in segment.clone() {
                    if !is_cluster_start[index] {
                        continue;
                    }
                    let width = cluster_width[index];
                    if index > row_start
                        && cluster_row_width + width > wrap_width
                        && rows.len() + 1 < max_rows
                        && index < visible_end(segment.clone())
                    {
                        rows.push(row_start..index);
                        row_start = index;
                        cluster_row_width = Pixels::ZERO;
                    }
                    cluster_row_width += width;
                }
                row_width = width_of(row_start..segment.end);
                segment_start = segment_end;
                continue;
            }
        }
        row_width += segment_width;
        segment_start = segment_end;
    }
    rows.push(row_start..text.len());
    rows
}
