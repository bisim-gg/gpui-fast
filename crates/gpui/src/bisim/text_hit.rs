//! Hit testing of the `Text` element where its lines are aligned and
//! reordered: `TextLayout::index_for_position` and `position_for_index`, and
//! the hitboxes `fast::interactive_text` lays over clickable ranges.
//!
//! A line is painted at an offset its alignment gives each row (right for a
//! Persian paragraph, by `bisim::direction::line_align`), which upstream's
//! hit testing never took off; and a wrapped right-to-left line has its rows
//! in logical order, each in visual order (`bisim::bidi::wrap_logically`),
//! which the glyph walk `fast::interactive_text` follows does not know. The
//! alignment is only known while the element draws, from the text style in
//! effect, and a click comes later, so what decides it is noted per
//! `TextLayout` as the text prepaints, keyed as `bisim::line_notes` keys
//! lines.

use crate::bisim::text_direction::TextDirection;
use crate::{
    Bounds, LayoutDirection, Pixels, Point, TextAlign, TextLayout, TextLayoutInner, Window,
    WrappedLine, point, size,
};
use collections::FxHashMap;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

/// What decides how a text's lines are aligned, as it prepainted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Alignment {
    /// The alignment asked for, in left-to-right terms.
    pub(crate) align: TextAlign,
    /// The layout direction in effect.
    pub(crate) layout: LayoutDirection,
    /// The text direction in effect.
    pub(crate) text: TextDirection,
}

impl Default for Alignment {
    fn default() -> Self {
        Self {
            align: TextAlign::Left,
            layout: LayoutDirection::Ltr,
            text: TextDirection::Auto,
        }
    }
}

type Inner = RefCell<Option<TextLayoutInner>>;

thread_local! {
    static ALIGNMENTS: RefCell<FxHashMap<usize, (Weak<Inner>, Alignment)>> =
        RefCell::default();
}

/// Notes how `layout`'s lines are aligned where the window is drawing: for
/// `fast::text::prepaint_text`.
pub(crate) fn note_alignment(layout: &TextLayout, window: &Window) {
    let alignment = Alignment {
        align: crate::fast::text_style::text_paint_style(window).text_align,
        layout: crate::bisim::direction::current(window),
        text: crate::bisim::text_direction::in_effect(window),
    };
    ALIGNMENTS.with(|alignments| {
        let mut alignments = alignments.borrow_mut();
        let key = Rc::as_ptr(&layout.0) as usize;
        if alignments.len() >= 512 && !alignments.contains_key(&key) {
            alignments.retain(|_, (inner, _)| inner.strong_count() > 0);
        }
        if alignment == Alignment::default() {
            alignments.remove(&key);
        } else {
            alignments.insert(key, (Rc::downgrade(&layout.0), alignment));
        }
    });
}

/// Notes `alignment` for `layout` as if it had prepainted with it.
#[cfg(test)]
pub(crate) fn set_alignment(layout: &TextLayout, alignment: Alignment) {
    ALIGNMENTS.with(|alignments| {
        alignments.borrow_mut().insert(
            Rc::as_ptr(&layout.0) as usize,
            (Rc::downgrade(&layout.0), alignment),
        );
    });
}

/// How `layout`'s lines were aligned as it last prepainted.
pub(crate) fn alignment(layout: &TextLayout) -> Alignment {
    ALIGNMENTS.with(|alignments| {
        alignments
            .borrow()
            .get(&(Rc::as_ptr(&layout.0) as usize))
            .filter(|(inner, _)| std::ptr::eq(inner.as_ptr(), Rc::as_ptr(&layout.0)))
            .map_or_else(Alignment::default, |(_, alignment)| *alignment)
    })
}

/// How far right row `row` of `line` is painted from the line's origin, in a
/// box `width` wide, as `paint_line` aligns it.
pub(crate) fn row_offset(
    alignment: Alignment,
    line: &WrappedLine,
    row: usize,
    width: Pixels,
) -> Pixels {
    let align = crate::bisim::direction::resolve_align(
        alignment.align,
        alignment.layout,
        crate::bisim::text_direction::base(&line.text, alignment.text),
    );
    if align == TextAlign::Left {
        return Pixels::ZERO;
    }
    let rows = crate::bisim::bidi::rows(&line.layout);
    let Some(row) = rows.get(row) else {
        return Pixels::ZERO;
    };
    let row_width = row.x.end - row.x.start;
    match align {
        TextAlign::Left => Pixels::ZERO,
        TextAlign::Center => (width - row_width) / 2.,
        TextAlign::Right => width - row_width,
    }
}

fn row_of(y: Pixels, line_height: Pixels) -> usize {
    (y / line_height).max(0.) as usize
}

/// The row height and box width `layout` was prepainted with.
fn metrics(layout: &TextLayout) -> (Pixels, Pixels) {
    layout
        .0
        .borrow()
        .as_ref()
        .map_or((Pixels::ZERO, Pixels::ZERO), |inner| {
            (
                inner.line_height,
                inner
                    .bounds
                    .map_or(Pixels::ZERO, |bounds| bounds.size.width),
            )
        })
}

/// `position`, in `line`'s own space, with its row's alignment offset taken
/// off: what `WrappedLine::index_for_position` expects. For
/// `TextLayout::index_for_position`.
pub(crate) fn unaligned(
    layout: &TextLayout,
    line: &WrappedLine,
    position: Point<Pixels>,
) -> Point<Pixels> {
    let (line_height, width) = metrics(layout);
    let offset = row_offset(
        alignment(layout),
        line,
        row_of(position.y, line_height),
        width,
    );
    point(position.x - offset, position.y)
}

/// Where index `ix` of `line`, whose first row's top left is at
/// `line_origin`, shows: `WrappedLine::position_for_index` with its row's
/// alignment offset added. For `TextLayout::position_for_index`.
pub(crate) fn position(
    layout: &TextLayout,
    line: &WrappedLine,
    line_origin: Point<Pixels>,
    ix: usize,
) -> Option<Point<Pixels>> {
    let (line_height, width) = metrics(layout);
    let position = line.position_for_index(ix, line_height)?;
    let offset = row_offset(
        alignment(layout),
        line,
        row_of(position.y, line_height),
        width,
    );
    Some(line_origin + point(position.x + offset, position.y))
}

/// `fast::interactive_text::clickable_stretches` for a line of a text that
/// can be aligned and reordered: each row's stretches shifted by its
/// alignment offset, and, in a line that reorders, found from the caret
/// stops `WrappedLine::index_for_position` maps by, rather than from
/// upstream's glyph walk.
pub(crate) fn clickable_stretches(
    layout: &TextLayout,
    line: &WrappedLine,
    line_height: Pixels,
    width: Pixels,
    clickable: impl Fn(usize) -> bool,
    mut stretch: impl FnMut(Bounds<Pixels>),
) {
    let alignment = alignment(layout);
    let Some(wrapped) = crate::bisim::line_notes::wrapped_stops(&line.layout, &line.text) else {
        crate::fast::interactive_text::clickable_stretches(
            &line.layout,
            line_height,
            clickable,
            |bounds| {
                let offset =
                    row_offset(alignment, line, row_of(bounds.origin.y, line_height), width);
                stretch(Bounds::new(
                    point(bounds.origin.x + offset, bounds.origin.y),
                    bounds.size,
                ))
            },
        );
        return;
    };
    for (row_ix, (row, stops)) in wrapped.rows.iter().zip(&wrapped.stops).enumerate() {
        let offset = row_offset(alignment, line, row_ix, width);
        let top = line_height * row_ix as f32;
        let mut emit = |from: Pixels, to: Pixels| {
            stretch(Bounds::new(
                point(from - row.x.start + offset, top),
                size(to - from, line_height),
            ))
        };
        let mut open: Option<Pixels> = None;
        let mut edges = stops
            .by_x
            .iter()
            .map(|position| position.x)
            .filter(|x| *x >= row.x.start && *x <= row.x.end)
            .collect::<Vec<_>>();
        edges.push(row.x.start);
        edges.push(row.x.end);
        edges.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        edges.dedup();
        for pair in edges.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let index = stops.index_for_x((from + to) / 2., row.x.end);
            if index.is_some_and(&clickable) {
                open.get_or_insert(from);
            } else if let Some(start) = open.take() {
                emit(start, from);
            }
        }
        if let Some(start) = open {
            emit(start, row.x.end);
        }
    }
}
