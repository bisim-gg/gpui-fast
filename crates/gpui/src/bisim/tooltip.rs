//! Where a tooltip stands: above the pointer and centred on it, as Discord's
//! (and Bisim's web app's) tooltips stand above what they name, or under the
//! pointer when there is no room above; always inside the window.
//!
//! Upstream puts a tooltip's corner one pixel below and right of the pointer,
//! where it covers the control beside or under the one it names (the next
//! tile of a rail, the edge of a toolbar) and the pointer's own arrow covers
//! its first letters.

use crate::{Bounds, Pixels, Point, Size, point, px};

/// The gap between the pointer's tip and a tooltip above it.
const ABOVE: Pixels = px(10.);
/// How far below the pointer's tip a tooltip under it starts: past the
/// arrow, which is about 20 px tall at 100 %.
const BELOW: Pixels = px(24.);
/// The least room kept between a tooltip and the window's edge.
const MARGIN: Pixels = px(4.);

/// A tooltip of `size`, for the pointer at `mouse`, in a window of
/// `viewport`.
pub(crate) fn place(mouse: Point<Pixels>, size: Size<Pixels>, viewport: Size<Pixels>) -> Bounds<Pixels> {
    let widest = (viewport.width - size.width - MARGIN).max(MARGIN);
    let x = (mouse.x - size.width / 2.).clamp(MARGIN, widest);
    let above = mouse.y - ABOVE - size.height;
    let y = if above >= MARGIN {
        above
    } else {
        let lowest = (viewport.height - size.height - MARGIN).max(MARGIN);
        (mouse.y + BELOW).min(lowest)
    };
    Bounds::new(point(x, y), size)
}
