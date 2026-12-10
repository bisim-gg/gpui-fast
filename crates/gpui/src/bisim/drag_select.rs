//! Selecting text by dragging over it, as a browser selects it.
//!
//! What a drag selects is the logical range between the carets its two ends
//! fall on. A caret is found from the glyph cluster under the point: its
//! leading half gives the caret before the cluster and its trailing half the
//! one after it, the halves read in the cluster's own direction, as
//! DirectWrite's `HitTestPoint` reads them; beside a row, from the row's
//! paragraph direction (left of a Persian row is its end). In a line that
//! mixes directions the place where two visual runs meet stands for two
//! carets, the end of one run and the start of the other, at the same x.
//! A browser picks between them so that what it highlights runs between the
//! two ends on screen, and picks the anchor's again as the drag goes on:
//! pressing between "RP" and the space before it in «سرور RedLine RP» and
//! dragging left over "Line" selects "Line RP", dragging right over «ر»
//! selects «ر ». The same is done here: of the carets standing where each
//! end shows, the pair whose highlight strays least from the span between
//! the ends is taken. An end whose drag goes on into another row or text is
//! matched to the span from it to the row's edge the selection goes on
//! from. The spaces a soft wrap leaves at a row's end are not under its end
//! caret: a drag to the end of the row stops before them, as a browser's
//! does.
//!
//! The highlight is the characters whose cluster starts in the range, as
//! `paint_line_background` paints a run background, so what is chosen here is
//! what shows. Checked against a browser's own drags (`tests/drag_select.rs`)
//! and in the Bisim app on its own fonts.

use crate::bisim::bidi::cell_order;
use crate::{LayoutDirection, Pixels, Point, ShapedGlyph, TextLayout, WrappedLine, px};
use smallvec::SmallVec;
use std::ops::Range;
use unicode_bidi::BidiInfo;

/// A glyph cluster of a row: the x span it shows in, the characters it
/// draws, and whether it reads right to left.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell {
    pub(crate) x: Range<Pixels>,
    pub(crate) logical: Range<usize>,
    pub(crate) rtl: bool,
}

/// A row of a line as a drag reads it, in the line's own x (its rows laid
/// end to end, as `bisim::bidi::rows` has them).
#[derive(Clone, Debug)]
pub(crate) struct DragRow {
    /// Left to right.
    pub(crate) cells: Vec<Cell>,
    pub(crate) x: Range<Pixels>,
    pub(crate) logical: Range<usize>,
    /// The caret at the row's paragraph end: before the spaces a soft wrap
    /// leaves hanging at the end of the row, as a browser puts it (they are
    /// selected only with the row after them), else the row's end.
    pub(crate) end: usize,
    /// The paragraph's direction.
    pub(crate) rtl: bool,
}

/// Where a drag's end stands on a row: the caret its point falls on, the x
/// that caret shows at, and every caret standing at that x.
#[derive(Clone, Debug)]
struct End {
    caret: usize,
    x: Pixels,
    carets: SmallVec<[usize; 4]>,
}

/// How close two x positions must be to be the same place: the edges of
/// cells come from the same glyph positions, so only rounding parts them.
const SAME_X: f32 = 0.01;

/// The most carets one x stands for. Where runs meet a few stand at one x;
/// a text of nothing but marks that draw nothing could stack thousands
/// there, and a drag weighs every pair of its ends' carets against every
/// cell.
const MAX_CARETS: usize = 8;

/// The rows of `line` as a drag reads them.
pub(crate) fn drag_rows(line: &WrappedLine) -> Vec<DragRow> {
    let text = line.text.as_ref();
    let layout = &line.layout.unwrapped_layout;
    let base = line.paragraph_direction();
    let bidi = BidiInfo::new(text, crate::bisim::bidi::level(base));
    let glyphs = layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .collect::<Vec<&ShapedGlyph>>();
    let rows = crate::bisim::bidi::rows(&line.layout);
    let last_row = rows.len().saturating_sub(1);
    rows.into_iter()
        .enumerate()
        .map(|(row_ix, row)| {
            let mut row_glyphs = glyphs.get(row.glyphs.clone()).unwrap_or_default().to_vec();
            // A glyph drawing nothing (an isolate's mark) shares its x with
            // the glyph beside it; it goes first, so the glyph that shows
            // takes the cell up to the next x.
            let lefts = cell_order(text, &mut row_glyphs);
            // The row's end: before the spaces hanging at a soft wrap, and
            // a mark opening an isolate after them (the isolate begins on
            // the next row).
            let end = if row_ix < last_row {
                let shown = text.get(row.logical.clone()).map_or(0, |shown| {
                    shown
                        .trim_end_matches(|c: char| c.is_whitespace() || opens_isolate(c))
                        .len()
                });
                row.logical.start + shown
            } else {
                row.logical.end
            };
            // Each character's level once the row is a line of its own (UAX
            // #9 L1, as the row was reordered): a tab or the spaces at its
            // end take the paragraph's.
            let mut levels = bidi.levels.clone();
            for paragraph in &bidi.paragraphs {
                let start = paragraph.range.start.max(row.logical.start);
                let end = paragraph.range.end.min(row.logical.end);
                if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
                    let line = bidi.reordered_levels(paragraph, start..end);
                    levels[start..end].copy_from_slice(&line[start..end]);
                }
            }
            let mut glyph_starts = row_glyphs
                .iter()
                .map(|glyph| glyph.index)
                .collect::<Vec<_>>();
            glyph_starts.sort_unstable();
            glyph_starts.dedup();
            // A cluster ends where the next one in the row begins: the
            // characters without a glyph of their own (a ZWNJ, a mark that
            // opens an isolate) go with the cluster before them, but the
            // mark that closes an isolate goes with the cluster after it, as
            // a browser puts a caret at an isolate's visual edge inside it:
            // dragging to the edge of "Banana Tester" in «پیام Banana
            // Tester را» (the name isolated) stops before the closing mark.
            let start_of = |index: usize| {
                let mut start = index;
                while let Some(closing) = text.get(..start).and_then(|before| {
                    before
                        .char_indices()
                        .next_back()
                        .filter(|(at, c)| closes_isolate(*c) && !glyph_starts.contains(at))
                }) {
                    start = closing.0;
                }
                start.max(row.logical.start)
            };
            let mut starts = glyph_starts
                .iter()
                .map(|index| start_of(*index))
                .collect::<Vec<_>>();
            starts.sort_unstable();
            starts.dedup();
            let end_of = |start: usize| {
                starts
                    .get(starts.partition_point(|other| *other <= start))
                    .copied()
                    .unwrap_or(row.logical.end)
                    .max(start)
            };
            let mut cells = Vec::<Cell>::with_capacity(row_glyphs.len());
            let mut last_index = None;
            for (ix, glyph) in row_glyphs.iter().enumerate() {
                let left = lefts[ix];
                let right = lefts.get(ix + 1).copied().unwrap_or(row.x.end).max(left);
                if last_index == Some(glyph.index)
                    && let Some(last) = cells.last_mut()
                {
                    last.x.end = right;
                    continue;
                }
                last_index = Some(glyph.index);
                let rtl = levels.get(glyph.index).is_some_and(|level| level.is_rtl());
                // A space hanging at a soft wrap stands for the row's end
                // caret on both halves.
                let logical = if glyph.index >= end {
                    end..end
                } else {
                    let start = start_of(glyph.index);
                    start..end_of(start)
                };
                cells.push(Cell {
                    x: left..right,
                    logical,
                    rtl,
                });
            }
            DragRow {
                cells,
                x: row.x,
                logical: row.logical,
                end,
                rtl: base == Some(LayoutDirection::Rtl),
            }
        })
        .collect()
}

impl DragRow {
    /// The caret on the row's left edge: its end in a right-to-left
    /// paragraph, its start otherwise.
    fn left_caret(&self) -> usize {
        if self.rtl {
            self.end
        } else {
            self.logical.start
        }
    }

    /// The caret on the row's right edge.
    fn right_caret(&self) -> usize {
        if self.rtl {
            self.logical.start
        } else {
            self.end
        }
    }

    /// The caret a point at `x` falls on, and the x it shows at.
    pub(crate) fn hit(&self, x: Pixels) -> (usize, Pixels) {
        if self.cells.is_empty() || x < self.x.start {
            return (self.left_caret(), self.x.start);
        }
        if x >= self.x.end {
            return (self.right_caret(), self.x.end);
        }
        let at = self
            .cells
            .partition_point(|cell| cell.x.start <= x)
            .saturating_sub(1);
        let cell = &self.cells[at];
        let middle = (cell.x.start + cell.x.end) / 2.;
        let trailing = if cell.rtl { x <= middle } else { x >= middle };
        let caret = if trailing {
            cell.logical.end
        } else {
            cell.logical.start
        };
        // Leading is the left edge in a left-to-right cluster, the right
        // edge in a right-to-left one.
        let shows = if cell.rtl != trailing {
            cell.x.end
        } else {
            cell.x.start
        };
        (caret, shows)
    }

    /// Every caret standing at `x`: a cluster's start on its leading edge,
    /// its end on its trailing edge, and the row's own ends on its edges.
    pub(crate) fn carets_at(&self, x: Pixels) -> SmallVec<[usize; 4]> {
        let mut carets = SmallVec::<[usize; 4]>::new();
        let near = |edge: Pixels| (f32::from(edge) - f32::from(x)).abs() < SAME_X;
        let mut push = |caret: usize| {
            if carets.len() < MAX_CARETS && !carets.contains(&caret) {
                carets.push(caret);
            }
        };
        for cell in &self.cells {
            let (leading, trailing) = if cell.rtl {
                (cell.x.end, cell.x.start)
            } else {
                (cell.x.start, cell.x.end)
            };
            if near(leading) {
                push(cell.logical.start);
            }
            if near(trailing) {
                push(cell.logical.end);
            }
        }
        if near(self.x.start) {
            push(self.left_caret());
        }
        if near(self.x.end) {
            push(self.right_caret());
        }
        carets
    }

    /// Where a point at `x` stands as a drag's end.
    fn end(&self, x: Pixels) -> End {
        let (caret, shows) = self.hit(x);
        let mut carets = self.carets_at(shows);
        if !carets.contains(&caret) {
            carets.insert(0, caret);
        }
        End {
            caret,
            x: shows,
            carets,
        }
    }

    /// How far the highlight of `range` on this row strays from `span`: the
    /// width it paints outside the span and the width of the span it leaves
    /// bare.
    fn mismatch(&self, range: Range<usize>, span: Range<Pixels>) -> f32 {
        let (mut inside, mut outside) = (0f32, 0f32);
        for cell in &self.cells {
            if !range.contains(&cell.logical.start) {
                continue;
            }
            let width = f32::from(cell.x.end - cell.x.start);
            let overlap =
                f32::from((cell.x.end.min(span.end) - cell.x.start.max(span.start)).max(px(0.)));
            inside += overlap;
            outside += width - overlap;
        }
        outside + (f32::from(span.end - span.start) - inside).max(0.)
    }

    /// The span a drag's end at `x` highlights toward when the drag goes on
    /// past this row: to the row's logical end when the rest of the
    /// selection comes after it, else from the row's logical start.
    fn span_toward(&self, x: Pixels, rest_after: bool) -> Range<Pixels> {
        // The logical end is on the left in a right-to-left paragraph.
        if rest_after == self.rtl {
            self.x.start..x
        } else {
            x..self.x.end
        }
    }

    /// The caret a drag's end at `x` stands for when the drag goes on past
    /// this row, after it (`rest_after`) or before it.
    pub(crate) fn edge_caret(&self, x: Pixels, rest_after: bool) -> usize {
        let end = self.end(x);
        let span = self.span_toward(end.x, rest_after);
        best(&end.carets, end.caret, |caret| {
            let range = if rest_after {
                caret..self.logical.end
            } else {
                self.logical.start..caret
            };
            self.mismatch(range, span.clone())
        })
    }

    /// The range a drag from `anchor_x` to `focus_x`, both on this row,
    /// selects.
    pub(crate) fn range_between(&self, anchor_x: Pixels, focus_x: Pixels) -> Range<usize> {
        let (anchor, focus) = (self.end(anchor_x), self.end(focus_x));
        let span = anchor.x.min(focus.x)..anchor.x.max(focus.x);
        let mut chosen = (anchor.caret, focus.caret);
        let mut least = f32::INFINITY;
        for &a in &anchor.carets {
            for &f in &focus.carets {
                let range = a.min(f)..a.max(f);
                // Of two pairs that fit alike, the one nearer what each end
                // falls on by itself.
                let moved = (a != anchor.caret) as u8 + (f != focus.caret) as u8;
                let score = self.mismatch(range, span.clone()) + f32::from(moved) * 1e-3;
                if score < least {
                    least = score;
                    chosen = (a, f);
                }
            }
        }
        chosen.0.min(chosen.1)..chosen.0.max(chosen.1)
    }
}

/// Whether `c` opens an isolate or an embedding (LRI, RLI, FSI, LRE, RLE,
/// LRO, RLO).
fn opens_isolate(c: char) -> bool {
    matches!(
        c,
        '\u{2066}'..='\u{2068}' | '\u{202a}' | '\u{202b}' | '\u{202d}' | '\u{202e}'
    )
}

/// Whether `c` closes an isolate or an embedding (PDI, PDF).
fn closes_isolate(c: char) -> bool {
    matches!(c, '\u{2069}' | '\u{202c}')
}

/// Of `carets`, the one `cost` finds least, `own` on a tie.
fn best(carets: &[usize], own: usize, cost: impl Fn(usize) -> f32) -> usize {
    let mut chosen = own;
    let mut least = cost(own);
    for &caret in carets {
        let score = cost(caret);
        if score < least - 1e-3 {
            least = score;
            chosen = caret;
        }
    }
    chosen
}

/// Where a window point stands in a text.
enum Spot {
    /// Above the text: before its first character.
    Before,
    /// Below it: after its last.
    After,
    /// Over row `row` of line `line`, which starts at byte `start` of the
    /// text, at `x` in the line's own x.
    On {
        line: usize,
        start: usize,
        row: usize,
        x: Pixels,
    },
}

impl TextLayout {
    /// The bytes a drag from `anchor` to `focus`, both window positions over
    /// this text, selects, as a browser selects them: the range between the
    /// carets the two ends fall on, each end in mixed text taking the caret
    /// that keeps the highlight between the two ends on screen. Read once
    /// the text is painted.
    pub fn selection_for_drag(&self, anchor: Point<Pixels>, focus: Point<Pixels>) -> Range<usize> {
        let inner = self.0.borrow();
        let Some(inner) = inner.as_ref() else {
            return 0..0;
        };
        let (a, f) = (self.spot(anchor), self.spot(focus));
        if let (
            Spot::On {
                line,
                start,
                row,
                x: anchor_x,
            },
            Spot::On {
                line: focus_line,
                row: focus_row,
                x: focus_x,
                ..
            },
        ) = (&a, &f)
            && line == focus_line
            && row == focus_row
        {
            let rows = drag_rows(&inner.lines[*line]);
            let range = rows[*row].range_between(*anchor_x, *focus_x);
            return start + range.start..start + range.end;
        }
        let order = |spot: &Spot| match spot {
            Spot::Before => (0, 0, 0),
            Spot::On { line, row, .. } => (1, *line, *row),
            Spot::After => (2, 0, 0),
        };
        let (first, second) = if order(&a) <= order(&f) {
            (a, f)
        } else {
            (f, a)
        };
        let start = self.edge(&inner.lines, &first, true, inner.len);
        let end = self.edge(&inner.lines, &second, false, inner.len);
        start.min(end)..start.max(end)
    }

    /// Where a drag with one end at `position` over this text selects to in
    /// it when its other end is in another text: from here to this text's
    /// end when that end comes after this text (`rest_after`), else from its
    /// start to here. The byte returned is that end's place.
    pub fn selection_edge_for_drag(&self, position: Point<Pixels>, rest_after: bool) -> usize {
        let inner = self.0.borrow();
        let Some(inner) = inner.as_ref() else {
            return 0;
        };
        let spot = self.spot(position);
        self.edge(&inner.lines, &spot, rest_after, inner.len)
    }

    fn edge(&self, lines: &[WrappedLine], spot: &Spot, rest_after: bool, len: usize) -> usize {
        match *spot {
            Spot::Before => 0,
            Spot::After => len,
            Spot::On {
                line,
                start,
                row,
                x,
            } => start + drag_rows(&lines[line])[row].edge_caret(x, rest_after),
        }
    }

    /// Where `position` stands: the line and row under it (a point on a
    /// row's bottom edge still on that row), its x in the line's own x with
    /// the row's alignment taken off.
    fn spot(&self, position: Point<Pixels>) -> Spot {
        let inner = self.0.borrow();
        let Some(inner) = inner.as_ref() else {
            return Spot::Before;
        };
        let Some(bounds) = inner.bounds else {
            return Spot::Before;
        };
        if position.y < bounds.top() {
            return Spot::Before;
        }
        let alignment = crate::bisim::text_hit::alignment(self);
        let line_height = inner.line_height;
        let mut top = bounds.top();
        let mut start = 0;
        for (line_ix, line) in inner.lines.iter().enumerate() {
            let height = line.size(line_height).height;
            if position.y > top + height {
                top += height;
                start += line.len() + 1;
                continue;
            }
            let rows = crate::bisim::bidi::rows(&line.layout);
            let row = (((position.y - top) / line_height).max(0.) as usize)
                .min(rows.len().saturating_sub(1));
            let offset =
                crate::bisim::text_hit::row_offset(alignment, line, row, bounds.size.width);
            let row_start = rows.get(row).map_or(Pixels::ZERO, |row| row.x.start);
            return Spot::On {
                line: line_ix,
                start,
                row,
                x: position.x - bounds.left() - offset + row_start,
            };
        }
        Spot::After
    }
}
