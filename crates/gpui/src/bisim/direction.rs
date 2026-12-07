//! Layout direction: a window, or an element subtree, laid out right to left.
//!
//! A UI written once in left-to-right terms mirrors when its window or
//! subtree is right-to-left, the way rtlcss mirrors a stylesheet:
//!
//! - flex rows and grid columns run right to left, through Taffy's
//!   `direction`;
//! - the left and right sides of padding, margin, inset and border widths
//!   swap, as do the corner radii (top left with top right, bottom left with
//!   bottom right) and the horizontal offset of box shadows;
//! - text aligns to the layout's start edge (or, when the app sets
//!   [`TextStart::Paragraph`], to its paragraph's), and `text_right` to the
//!   left;
//! - `anchored` elements anchor to the mirrored corner.
//!
//! Text glyphs and images are never mirrored. Direction is inherited like
//! CSS `direction`: it rides in the text style (`TextStyle::direction`), so
//! everything that saves and restores the text style stack (deferred draws,
//! retained views, splices) carries it too. Upstream puts a deferred draw's
//! stack back for its prepaint only; [`enter_deferred_paint`] does for its
//! paint too, where styles are computed and mirrored again. `None` there
//! means the window's direction, [`Window::set_layout_direction`].

use crate::bisim::text_direction::TextDirection;
use crate::{
    Anchor, Anchored, App, Corners, Edges, Global, Style, Styled, TextAlign, Window, point,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, mem};

/// The direction an element and its children are laid out in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum LayoutDirection {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left: rows, columns and sides mirror.
    Rtl,
}

impl LayoutDirection {
    /// Whether this is right to left.
    pub fn is_rtl(self) -> bool {
        self == LayoutDirection::Rtl
    }
}

/// A window's direction, as `Window::bisim_direction` holds it.
#[derive(Default)]
pub(crate) struct WindowDirection {
    pub(crate) direction: LayoutDirection,
    /// Whether an element has set a direction of its own with [`Styled::rtl`],
    /// [`Styled::ltr`] or [`Styled::text_direction`]. Until one does, the
    /// layout direction in effect anywhere is the window's and the text
    /// direction automatic, read without resolving the text style, so a window
    /// that never mirrors pays nothing for it.
    pub(crate) set_by_an_element: Cell<bool>,
}

impl Window {
    /// Sets the direction this window's elements are laid out in when no
    /// ancestor sets one with [`Styled::rtl`] or [`Styled::ltr`]. Changing it
    /// draws the whole window again.
    pub fn set_layout_direction(&mut self, direction: LayoutDirection) {
        if self.bisim_direction.direction != direction {
            self.bisim_direction.direction = direction;
            self.refresh();
        }
    }

    /// The direction in effect: while an element draws, the one its
    /// ancestors set or the window's; outside drawing, the window's.
    pub fn layout_direction(&self) -> LayoutDirection {
        current(self)
    }
}

/// The direction in effect where the window is drawing.
pub(crate) fn current(window: &Window) -> LayoutDirection {
    let window_direction = window.bisim_direction.direction;
    if !window.bisim_direction.set_by_an_element.get() {
        return window_direction;
    }
    crate::fast::text_style::text_style(window)
        .direction
        .unwrap_or(window_direction)
}

/// Puts back the text style stack a deferred draw was deferred under, as its
/// prepaint does, for its paint: an element computes its style again as it
/// paints, mirrored by the direction then in effect, and text aligns by it.
/// Lines shaped while painting take that stack's text direction until the
/// guard is dropped.
pub(crate) fn enter_deferred_paint(
    window: &mut Window,
    stack: &crate::fast::text_style::TextStyleStack,
) -> crate::bisim::text_direction::ShapingDirection {
    window.text_style_stack.clone_from(stack);
    crate::bisim::text_direction::ShapingDirection::follow(window)
}

/// Empties the text style stack once the deferred draws are painted, as
/// their prepaint does.
pub(crate) fn leave_deferred_paint(window: &mut Window) {
    window.text_style_stack.clear();
}

/// Sets the direction of an element and its children, for [`Styled::rtl`]
/// and [`Styled::ltr`].
pub(crate) fn set<S: Styled>(mut element: S, direction: LayoutDirection) -> S {
    element.text_style().direction = Some(direction);
    element
}

/// Resolves an element's direction into its computed style, mirroring the
/// style when the element is right to left. Called on every style an
/// element computes, which is fresh each time, so it is mirrored once.
pub(crate) fn mirror_style(style: &mut Style, window: &Window) {
    if style.text.text_direction.is_some() {
        window.bisim_direction.set_by_an_element.set(true);
    }
    let direction = match style.text.direction {
        Some(direction) => {
            // Set before its children compute their styles, which inherit it.
            window.bisim_direction.set_by_an_element.set(true);
            direction
        }
        None => current(window),
    };
    style.direction = direction;
    if direction.is_rtl() {
        mirror(style);
    }
}

/// `style` resolved and mirrored as [`mirror_style`] does, for an element
/// that builds its style itself (`anchored`'s own node).
pub(crate) fn mirrored(mut style: Style, window: &Window) -> Style {
    mirror_style(&mut style, window);
    style
}

/// Swaps the left and right sides of everything in `style` that has them.
pub(crate) fn mirror(style: &mut Style) {
    swap_edges(&mut style.padding);
    swap_edges(&mut style.margin);
    swap_edges(&mut style.inset);
    swap_edges(&mut style.border_widths);
    swap_corners(&mut style.corner_radii);
    for shadow in &mut style.box_shadow {
        shadow.offset = point(-shadow.offset.x, shadow.offset.y);
    }
}

fn swap_edges<T: Clone + std::fmt::Debug + Default + PartialEq>(edges: &mut Edges<T>) {
    mem::swap(&mut edges.left, &mut edges.right);
}

fn swap_corners<T: Clone + std::fmt::Debug + Default + PartialEq>(corners: &mut Corners<T>) {
    mem::swap(&mut corners.top_left, &mut corners.top_right);
    mem::swap(&mut corners.bottom_left, &mut corners.bottom_right);
}

/// Feeds the direction a node is laid out in to the layout fingerprint
/// `fast::layout` keeps retained nodes by, which has to see every field the
/// conversion to a Taffy style reads.
pub(crate) fn hash_direction(style: &Style, hasher: &mut impl std::hash::Hasher) {
    std::hash::Hash::hash(&style.direction, hasher);
}

/// The direction Taffy lays a node with `style` out in.
pub(crate) fn taffy_direction(style: &Style) -> taffy::style::Direction {
    match style.direction {
        LayoutDirection::Ltr => taffy::style::Direction::Ltr,
        LayoutDirection::Rtl => taffy::style::Direction::Rtl,
    }
}

/// Where `TextAlign::Left` starts a paragraph in an app, set as a global:
/// `cx.set_global(TextStart::Paragraph)`. It is read as text is painted and
/// as a text notes how it aligns for hit testing, so an app sets it once,
/// before it opens a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextStart {
    /// Upstream's: the start of the layout, the left in a left-to-right
    /// window or subtree and the right in a right-to-left one. A text
    /// direction set with [`Styled::text_direction`] decides it instead, as
    /// HTML's `dir` does.
    #[default]
    Layout,
    /// Each paragraph's own start: the side its first strong character reads
    /// from, like HTML's `dir="auto"` with `text-align: start`, so a Persian
    /// paragraph aligns right even in a left-to-right window and an English
    /// one left even in a right-to-left window. A paragraph without a strong
    /// character (digits, punctuation) starts where the layout does.
    Paragraph,
}

impl Global for TextStart {}

/// The start `TextAlign::Left` means in this app.
pub(crate) fn text_start(cx: &App) -> TextStart {
    cx.try_global::<TextStart>().copied().unwrap_or_default()
}

/// The edge a line of `text` aligns to where the window is drawing, given
/// the alignment `align` asked for in left-to-right terms: [`align_text`]
/// with the directions in effect and the app's [`TextStart`].
pub(crate) fn line_align(align: TextAlign, text: &str, window: &Window, cx: &App) -> TextAlign {
    align_text(
        align,
        text,
        current(window),
        crate::bisim::text_direction::in_effect(window),
        text_start(cx),
    )
}

/// The edge a line of `text` aligns to, given the alignment `align` asked
/// for in left-to-right terms, the layout direction and text direction in
/// effect, and where the app starts a paragraph. Painting
/// ([`line_align`]) and hit testing (`bisim::text_hit::row_offset`) both
/// decide it here, so a click maps by the offset the line was painted at.
///
/// `TextAlign::Left`, the default, is the start: the layout's under
/// [`TextStart::Layout`], the paragraph's own under
/// [`TextStart::Paragraph`] (its first strong character's side, or the
/// layout's without one), and under either the side a text direction set
/// with [`Styled::text_direction`] reads from. `TextAlign::Right` is the end
/// of the layout direction, mirrored to the left in a right-to-left subtree.
pub(crate) fn align_text(
    align: TextAlign,
    text: &str,
    layout: LayoutDirection,
    text_direction: TextDirection,
    start: TextStart,
) -> TextAlign {
    let reads_paragraph = align == TextAlign::Left
        && (start == TextStart::Paragraph || text_direction != TextDirection::Auto);
    let paragraph = if reads_paragraph {
        crate::bisim::text_direction::base(text, text_direction)
    } else {
        None
    };
    resolve_align(align, layout, paragraph)
}

/// [`align_text`], given the layout direction and the direction the
/// paragraph starts from (`None` for the layout's).
pub(crate) fn resolve_align(
    align: TextAlign,
    layout: LayoutDirection,
    paragraph: Option<LayoutDirection>,
) -> TextAlign {
    match align {
        TextAlign::Center => TextAlign::Center,
        TextAlign::Right => match layout {
            LayoutDirection::Ltr => TextAlign::Right,
            LayoutDirection::Rtl => TextAlign::Left,
        },
        TextAlign::Left => match paragraph.unwrap_or(layout) {
            LayoutDirection::Ltr => TextAlign::Left,
            LayoutDirection::Rtl => TextAlign::Right,
        },
    }
}

/// Mirrors where an `anchored` element goes in a right-to-left subtree: the
/// corner of the target it attaches to, its anchor corner and its offset flip
/// horizontally. A position given in window coordinates stays where it is,
/// and the element grows from it the other way. An element placed where it
/// is laid out keeps its anchor: its layout is mirrored already. Called once,
/// as the element requests its layout.
pub(crate) fn mirror_anchored(anchored: &mut Anchored, window: &Window) {
    if !current(window).is_rtl() {
        return;
    }
    match &mut anchored.placement {
        crate::elements::Placement::InPlace => {}
        crate::elements::Placement::At(_) => anchored.anchor = mirror_anchor(anchored.anchor),
        crate::elements::Placement::Attached { corner, .. } => {
            *corner = mirror_anchor(*corner);
            anchored.anchor = mirror_anchor(anchored.anchor);
        }
    }
    if let Some(offset) = &mut anchored.offset {
        offset.x = -offset.x;
    }
}

/// Where an `anchored` element moves its children: `offset` is upstream's,
/// from the element's own origin. Upstream takes the children to be laid out
/// from the element's left edge, where a child at `left_0()` is; in a
/// right-to-left subtree they are laid out from its right edge, their insets
/// mirrored. The element's own node is as wide as its children in flow, so
/// that is the same place for them, but a child positioned absolutely, wider
/// than the node, is not: GPUI Kit's dialog and sheet hosts, the size of the
/// window in a node of no width, landed their own width left of the window.
/// Measured from the right edge, a child lands where the placement says.
pub(crate) fn anchored_offset(
    offset: crate::Point<crate::Pixels>,
    node: crate::Bounds<crate::Pixels>,
    children: crate::Bounds<crate::Pixels>,
    window: &Window,
) -> crate::Point<crate::Pixels> {
    if !current(window).is_rtl() {
        return offset;
    }
    point(offset.x + children.size.width - node.size.width, offset.y)
}

/// The corner across the vertical axis from `anchor`.
pub(crate) fn mirror_anchor(anchor: Anchor) -> Anchor {
    match anchor {
        Anchor::TopLeft => Anchor::TopRight,
        Anchor::TopRight => Anchor::TopLeft,
        Anchor::BottomLeft => Anchor::BottomRight,
        Anchor::BottomRight => Anchor::BottomLeft,
        Anchor::LeftCenter => Anchor::RightCenter,
        Anchor::RightCenter => Anchor::LeftCenter,
        Anchor::TopCenter => Anchor::TopCenter,
        Anchor::BottomCenter => Anchor::BottomCenter,
    }
}
