//! A text's base direction, like HTML's `dir` attribute: `Auto` (the default)
//! takes each paragraph's from its first strong character (UAX #9 P2, P3);
//! `Ltr` and `Rtl` force it, for text that must read one way whatever it
//! starts with: code, phone numbers, URLs.
//!
//! It rides in the text style (`TextStyle::text_direction`), inherited like
//! CSS `direction`. Shaping happens away from the element that asked for it
//! (in a measurement, or through `WindowTextSystem` with no style at hand), so
//! the direction reaches the shaper through a thread-local set around the
//! work: `fast::text`'s measurement sets it from the style it measures in,
//! and `Window::with_text_style` from each refinement that sets one, so an
//! element calling `shape_line` itself in prepaint or paint gets the
//! direction of the elements around it. Where the window puts back a stack
//! it saved instead (a deferred draw, a nested view built again on its own),
//! [`ShapingDirection::follow`] sets it from that stack. A line shaped with a direction other
//! than its own is kept out of the line layout cache, whose key is the text
//! alone, and noted beside it (`bisim::line_notes`) so caret mapping later
//! uses the same base.

use crate::{LayoutDirection, Styled, TextStyle, TextStyleRefinement, Window};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

/// The base direction of a text's paragraphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum TextDirection {
    /// Each paragraph's own, from its first strong character, like HTML's
    /// `dir="auto"`; left to right when it has none.
    #[default]
    Auto,
    /// Left to right, whatever the text starts with.
    Ltr,
    /// Right to left, whatever the text starts with.
    Rtl,
}

/// The base direction a paragraph of `text` gets under `direction`, or
/// `None` for an automatic one without a strong character.
pub(crate) fn base(text: &str, direction: TextDirection) -> Option<LayoutDirection> {
    match direction {
        TextDirection::Auto => crate::bisim::bidi::paragraph_direction(text),
        TextDirection::Ltr => Some(LayoutDirection::Ltr),
        TextDirection::Rtl => Some(LayoutDirection::Rtl),
    }
}

/// Whether text measured in `style` shapes as in `other`, as far as its base
/// direction goes: for `fast::text`, which reuses a measurement only then.
pub(crate) fn shapes_alike(style: &TextStyle, other: &TextStyle) -> bool {
    style.text_direction == other.text_direction
}

/// Sets the base direction of an element's text, for
/// [`Styled::text_direction`].
pub(crate) fn set<S: Styled>(mut element: S, direction: TextDirection) -> S {
    element.text_style().text_direction = Some(direction);
    element
}

/// The base direction in effect where the window is drawing.
pub(crate) fn in_effect(window: &Window) -> TextDirection {
    if !window.bisim_direction.set_by_an_element.get() {
        return TextDirection::Auto;
    }
    crate::fast::text_style::text_style(window).text_direction
}

thread_local! {
    static SHAPING: Cell<TextDirection> = const { Cell::new(TextDirection::Auto) };
}

/// The base direction lines are shaped with on this thread right now.
pub(crate) fn shaping() -> TextDirection {
    SHAPING.with(Cell::get)
}

/// Sets the base direction lines are shaped with until it is dropped.
#[must_use]
pub(crate) struct ShapingDirection {
    previous: TextDirection,
}

impl ShapingDirection {
    /// Shapes with `direction` until the guard is dropped.
    pub(crate) fn enter(direction: TextDirection) -> Self {
        Self {
            previous: SHAPING.with(|shaping| shaping.replace(direction)),
        }
    }

    /// Shapes with the direction `refinement` sets, if it sets one, until the
    /// guard is dropped: for `Window::with_text_style`.
    pub(crate) fn enter_refined(refinement: &TextStyleRefinement) -> Option<Self> {
        refinement.text_direction.map(Self::enter)
    }

    /// Shapes with the direction in effect in `window` until the guard is
    /// dropped: for where the window puts back a text style stack it saved
    /// (a deferred draw, a nested view built again on its own) instead of
    /// pushing it refinement by refinement through `Window::with_text_style`.
    pub(crate) fn follow(window: &Window) -> Self {
        Self::enter(in_effect(window))
    }
}

impl Drop for ShapingDirection {
    fn drop(&mut self) {
        SHAPING.with(|shaping| shaping.set(self.previous));
    }
}
