//! Where a tooltip stands. By default where upstream puts it: its corner one
//! pixel below and right of the pointer. An app can ask for Discord's
//! placement instead (`TooltipPlacement::AbovePointer`, Bisim's): above the
//! pointer and centred on it, as Discord's tooltips stand above what they
//! name, or under the pointer when there is no room above; always inside the
//! window. Upstream's corner covers the control beside or under the one it
//! names (the next tile of a rail, the edge of a toolbar), and the pointer's
//! own arrow covers its first letters.

use crate::{App, Bounds, Global, Pixels, Point, Size, point, px};

/// Where tooltips stand in an app, set as a global:
/// `cx.set_global(TooltipPlacement::AbovePointer)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipPlacement {
    /// Upstream's: the tooltip's corner just below and right of the pointer.
    #[default]
    AtPointer,
    /// Discord's: above the pointer and centred on it, or under it when there
    /// is no room above.
    AbovePointer,
}

impl Global for TooltipPlacement {}

/// The gap between the pointer's tip and a tooltip above it.
const ABOVE: Pixels = px(10.);
/// How far below the pointer's tip a tooltip under it starts: past the
/// arrow, which is about 20 px tall at 100 %.
const BELOW: Pixels = px(24.);
/// The least room kept between a tooltip and the window's edge.
const MARGIN: Pixels = px(4.);

/// Where a tooltip of `size` stands, for the pointer at `mouse` in a window
/// of `viewport`: `upstream`, upstream's own bounds, unless the app asked for
/// another placement.
pub(crate) fn place(
    upstream: Bounds<Pixels>,
    mouse: Point<Pixels>,
    size: Size<Pixels>,
    viewport: Size<Pixels>,
    cx: &App,
) -> Bounds<Pixels> {
    match cx.try_global::<TooltipPlacement>().copied().unwrap_or_default() {
        TooltipPlacement::AtPointer => upstream,
        TooltipPlacement::AbovePointer => above(mouse, size, viewport),
    }
}

/// `TooltipPlacement::AbovePointer`.
pub(crate) fn above(mouse: Point<Pixels>, size: Size<Pixels>, viewport: Size<Pixels>) -> Bounds<Pixels> {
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
