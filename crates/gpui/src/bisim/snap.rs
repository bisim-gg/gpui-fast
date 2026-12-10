//! Pixel snapping as a browser snaps (2026-12-10): fractions are kept through
//! layout, and only where a box's edge, a text's row or a scroll offset is
//! drawn is it put on a whole device pixel, the nearest one, half up.
//!
//! Upstream rounds every length to a device pixel before layout and rounds
//! half toward zero, so a line of text 16.5 px tall (11 px at a line height
//! of 1.5) was laid out 16 px tall and a page of such lines ended several
//! pixels higher than the web draws it. Chrome lays out in `LayoutUnit`s,
//! 1/64 of a pixel, so 16.5 stays 16.5 and four such lines are 66 tall, and
//! it snaps a box's edges when it paints them with `LayoutUnit::Round`,
//! which is `floor(x + 0.5)`: 16.5 lands on 17, -16.5 on -16, and a shift by
//! a whole pixel moves the result by exactly that pixel.
//!
//! What stays as upstream has it: border and stroke widths, which Chrome
//! also snaps before layout (to whole device pixels, never under one), the
//! width of measured text (rounded up, so text laid out at its own width
//! never wraps), the floor and ceiling of content masks and glyphs'
//! subpixel variants.

use crate::{Pixels, Size, Window, px};

/// How finely layout keeps a length: Chrome's `LayoutUnit` is 1/64 px.
const LAYOUT_UNIT: f32 = 64.;
/// Past this many device pixels a value is snapped without going through
/// the 1/64 grid first, which an `f32` no longer holds exactly there.
const GRID_LIMIT: f32 = 200_000.;

/// `value`, in device pixels, on Chrome's 1/64 grid.
pub(crate) fn layout_unit(value: f32) -> f32 {
    if value.abs() > GRID_LIMIT {
        return value;
    }
    (value * LAYOUT_UNIT).round() / LAYOUT_UNIT
}

/// The whole device pixel `value` (device pixels) is drawn at: the nearest,
/// half up, after taking it to the 1/64 grid so that float noise (16.499998
/// for 16.5) does not decide a tie.
pub(crate) fn round(value: f32) -> f32 {
    (layout_unit(value) + 0.5).floor()
}

/// The whole device pixel a logical coordinate is drawn at, at `scale`.
pub(crate) fn device(logical: f32, scale: f32) -> f32 {
    round(logical * scale)
}

/// A length given to layout, in device pixels: on the 1/64 grid, not yet
/// snapped (its edges are, once laid out).
pub(crate) fn length(logical: f32, scale: f32) -> f32 {
    layout_unit(logical * scale)
}

/// A measured leaf's size given to layout, in device pixels: its width
/// rounded up to a whole device pixel as upstream does (text laid out at its
/// own width never wraps), its height on the 1/64 grid (a line 16.5 px tall
/// stays 16.5, as Chrome stacks its line boxes).
pub(crate) fn measured(size: Size<Pixels>, scale: f32) -> Size<f32> {
    Size {
        width: (size.width.0.max(0.) * scale).ceil(),
        height: layout_unit(size.height.0.max(0.) * scale),
    }
}

/// A length as layout holds it, in logical pixels: on the 1/64 grid, not
/// snapped. A text's line height, so rows 16.5 px tall stack as the web's.
pub(crate) fn unsnapped(value: Pixels, window: &Window) -> Pixels {
    let scale = window.scale_factor();
    px(layout_unit(value.0 * scale) / scale)
}

/// A scroll container's padding where its scroll range is worked out, in
/// logical pixels: on the 1/64 grid, then down to a whole device pixel. The
/// range adds it to its content's extent and takes the box's size away, and
/// both of those are snapped edges; a padding with a fraction in device
/// pixels (4.25 px, or 2 px at 125 %) added whole left a box its content
/// fits scrollable by a device pixel where the box stood at a fraction (half
/// a pixel down). Taken down, it never does; a box whose content overflows
/// it by more than its paddings' fractions still scrolls. A whole padding
/// is taken as it is.
pub(crate) fn scroll_padding(value: Pixels, window: &Window) -> Pixels {
    let scale = window.scale_factor();
    px(layout_unit(value.0.max(0.) * scale).floor() / scale)
}

#[cfg(test)]
mod tests {
    use super::{device, length, measured, round};
    use crate::{Size, px};

    #[test]
    fn halves_round_up_as_chrome_snaps_them() {
        assert_eq!(round(16.5), 17.);
        assert_eq!(round(19.5), 20.);
        assert_eq!(round(664.5), 665.);
        assert_eq!(round(16.49), 16.);
        assert_eq!(round(-16.5), -16.);
        assert_eq!(round(-0.5), 0.);
        assert_eq!(round(0.), 0.);
        // Float noise on the far side of a tie still ties.
        assert_eq!(round(16.499_998), 17.);
        assert_eq!(device(11., 1.5), 17.);
        // A whole pixel's shift moves the result by that pixel everywhere.
        for whole in -40..40 {
            for eighth in 0..8 {
                let value = eighth as f32 / 8. - 0.3;
                assert_eq!(round(value + whole as f32), round(value) + whole as f32);
            }
        }
    }

    #[test]
    fn layout_keeps_fractions_on_the_64th_grid() {
        assert_eq!(length(16.5, 1.), 16.5);
        assert_eq!(length(16.5, 1.25), 20.625);
        assert_eq!(length(1. / 3., 1.), 21. / 64.);
        let size = measured(
            Size {
                width: px(40.2),
                height: px(33.),
            },
            1.,
        );
        assert_eq!((size.width, size.height), (41., 33.));
        let size = measured(
            Size {
                width: px(40.),
                height: px(16.5),
            },
            1.,
        );
        assert_eq!((size.width, size.height), (40., 16.5));
    }

    #[test]
    fn four_short_captions_and_three_hints_end_where_chrome_ends_them() {
        // Privacy's card, as the web lays it out: four 16.5 px captions and
        // three 19.5 px hint lines among whole lengths, from 104.
        let steps = [
            17., 16.5, 8., 38., 8., 19.5, 20., 41.5, 20., 1., 20., 16.5, 8., 38.,
        ];
        let mut y = 104.;
        for step in steps {
            y += length(step, 1.);
        }
        // Fractions kept: the edge lands on the pixel Chrome paints it at.
        assert_eq!(round(y), round(104. + steps.iter().sum::<f32>()));
        // Each step snapped first, as upstream laid it out, ends short.
        let upstream = 104. + steps.iter().map(|s| (s - 0.5f32).ceil()).sum::<f32>();
        assert!(upstream < round(y));
    }
}
