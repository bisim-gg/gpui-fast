//! What Bisim keeps about a shaped line beside it, without a field on
//! upstream's types: the base direction an element forced it to be shaped
//! with (`bisim::text_direction`), and its caret stops, computed once per
//! line rather than on every caret query.
//!
//! GPUI Kit builds `LineLayout` with exhaustive struct literals, so a field
//! there would break it. Lines are shared as `Arc`s (the line layout cache
//! hands the same one to every frame that shows the line), so what is noted
//! is kept per `Arc`, keyed by its address with a `Weak` to it: while the
//! note holds the `Weak`, the allocation stays and no other line can take its
//! address, and a note whose line is gone is dropped the next time the table
//! grows. Notes are per thread, as shaping is.

use crate::bisim::bidi::{CaretStops, WrappedStops};
use crate::{LayoutDirection, LineLayout, WrappedLineLayout};
use collections::FxHashMap;
use std::{
    cell::RefCell,
    hash::{Hash, Hasher},
    rc::Rc,
    sync::{Arc, Weak},
};

/// What is noted about one line.
struct Note<T, S> {
    line: Weak<T>,
    /// The base direction an element forced the line to be shaped with.
    forced: Option<LayoutDirection>,
    /// Caret stops, with a fingerprint of the text and layout they were
    /// computed for: a line handed out with another text (`with_len`) or
    /// changed in place computes them again.
    stops: Option<(u64, Rc<S>)>,
}

/// The notes on one type of line.
struct Notes<T, S> {
    notes: FxHashMap<usize, Note<T, S>>,
    /// The size past which lines no longer alive are dropped.
    limit: usize,
}

impl<T, S> Default for Notes<T, S> {
    fn default() -> Self {
        Self {
            notes: FxHashMap::default(),
            limit: MIN_LIMIT,
        }
    }
}

const MIN_LIMIT: usize = 512;

impl<T, S> Notes<T, S> {
    fn get(&self, line: &Arc<T>) -> Option<&Note<T, S>> {
        let key = Arc::as_ptr(line) as usize;
        self.notes
            .get(&key)
            .filter(|note| std::ptr::eq(note.line.as_ptr(), Arc::as_ptr(line)))
    }

    fn entry(&mut self, line: &Arc<T>) -> &mut Note<T, S> {
        if self.notes.len() >= self.limit {
            self.notes.retain(|_, note| note.line.strong_count() > 0);
            self.limit = (self.notes.len() * 2).max(MIN_LIMIT);
        }
        let key = Arc::as_ptr(line) as usize;
        self.notes.entry(key).or_insert_with(|| Note {
            line: Arc::downgrade(line),
            forced: None,
            stops: None,
        })
    }
}

thread_local! {
    static LINES: RefCell<Notes<LineLayout, CaretStops>> = RefCell::default();
    static WRAPPED: RefCell<Notes<WrappedLineLayout, WrappedStops>> = RefCell::default();
}

/// Notes that `line` was shaped with base `base`, forced by an element.
pub(crate) fn note_forced_line(line: &Arc<LineLayout>, base: LayoutDirection) {
    LINES.with(|notes| notes.borrow_mut().entry(line).forced = Some(base));
}

/// Notes that `line` was shaped and wrapped with base `base`, forced by an
/// element.
pub(crate) fn note_forced_wrapped(line: &Arc<WrappedLineLayout>, base: LayoutDirection) {
    WRAPPED.with(|notes| notes.borrow_mut().entry(line).forced = Some(base));
}

/// The base direction an element forced `line` to be shaped with.
pub(crate) fn forced_line(line: &Arc<LineLayout>) -> Option<LayoutDirection> {
    LINES.with(|notes| notes.borrow().get(line).and_then(|note| note.forced))
}

/// The base direction an element forced `line` to be shaped with.
pub(crate) fn forced_wrapped(line: &Arc<WrappedLineLayout>) -> Option<LayoutDirection> {
    WRAPPED.with(|notes| notes.borrow().get(line).and_then(|note| note.forced))
}

fn fingerprint(text: &str, layout: &LineLayout, rows: usize) -> u64 {
    let mut hasher = collections::FxHasher::default();
    text.hash(&mut hasher);
    layout.len.hash(&mut hasher);
    layout.width.0.to_bits().hash(&mut hasher);
    layout
        .runs
        .iter()
        .map(|run| run.glyphs.len())
        .sum::<usize>()
        .hash(&mut hasher);
    rows.hash(&mut hasher);
    hasher.finish()
}

/// The caret stops of `line` showing `text`, computed the first time they are
/// asked for and kept with the line, or `None` when the line can't be
/// reordered and upstream's glyph walk maps it.
pub(crate) fn line_stops(line: &Arc<LineLayout>, text: &str) -> Option<Rc<CaretStops>> {
    let noted = forced_line(line);
    if noted.is_none()
        && !crate::bisim::bidi::reorders(text, None)
        && crate::bisim::reorder::in_logical_order(line)
    {
        return None;
    }
    let key = fingerprint(text, line, 0);
    let kept = LINES.with(|notes| {
        notes
            .borrow()
            .get(line)
            .and_then(|note| note.stops.as_ref())
            .filter(|(kept, _)| *kept == key)
            .map(|(_, stops)| stops.clone())
    });
    if kept.is_some() {
        return kept;
    }
    // A copy of a forced line carries no note: its glyphs tell its base.
    let forced = noted.or_else(|| {
        let base = crate::bisim::reorder::base_from_glyphs(line, text)?;
        note_forced_line(line, base);
        Some(base)
    });
    if !crate::bisim::bidi::reorders(text, forced) {
        return None;
    }
    let stops = Rc::new(CaretStops::for_line(line, text, forced)?);
    LINES.with(|notes| notes.borrow_mut().entry(line).stops = Some((key, stops.clone())));
    Some(stops)
}

/// The rows and caret stops of `line` showing `text`, kept as
/// [`line_stops`] keeps a line's, or `None` when the line can't be
/// reordered: its rows are upstream's.
pub(crate) fn wrapped_stops(line: &Arc<WrappedLineLayout>, text: &str) -> Option<Rc<WrappedStops>> {
    let forced = forced_wrapped(line);
    if !crate::bisim::bidi::reorders(text, forced) {
        return None;
    }
    let key = fingerprint(text, &line.unwrapped_layout, line.wrap_boundaries.len() + 1);
    let kept = WRAPPED.with(|notes| {
        notes
            .borrow()
            .get(line)
            .and_then(|note| note.stops.as_ref())
            .filter(|(kept, _)| *kept == key)
            .map(|(_, stops)| stops.clone())
    });
    if kept.is_some() {
        return kept;
    }
    let stops = Rc::new(WrappedStops::for_line(line, text, forced)?);
    WRAPPED.with(|notes| notes.borrow_mut().entry(line).stops = Some((key, stops.clone())));
    Some(stops)
}

/// How many lines have notes on this thread, alive or not yet dropped.
#[cfg(test)]
pub(crate) fn noted_lines() -> usize {
    LINES.with(|notes| notes.borrow().notes.len())
}
