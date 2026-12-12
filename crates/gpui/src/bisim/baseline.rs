//! Where a line of text stands in its line box, as Chrome puts it
//! (2026-12-12).
//!
//! Upstream centres a line's glyphs in its line box with the font's exact
//! ascent and descent, `(line_height - ascent - descent) / 2 + ascent` below
//! the box's top, and the glyph's row is that, rounded half down. Chrome
//! works in whole device pixels instead (LayoutNG, at the page's device
//! scale): the font's ascent and descent are each rounded to a whole pixel
//! first (`FontMetrics::AscentDescentWithHacks`, `floor(x + 0.5)`), the
//! leading above the text is half the rest of the line, floored
//! (`CalculateLeadingSpace`), and the baseline lands on the whole device
//! pixel nearest the box's top plus those, half up (the box's top keeps its
//! fraction through layout; Skia rounds a horizontal run's baseline as it
//! draws it). The two disagree by a pixel on many sizes, always with the
//! app's text lower: Vazirmatn at 16 px on a 24 px line, Inter at 18 on 28,
//! and most sizes at 125 and 150 %.
//!
//! [`LineBaseline`] is Chrome's rule. `paint_line` (`text_system/line.rs`)
//! puts each row's glyphs, underline and strikethrough on it, and the chips
//! (`bisim::chips`) put their boxes round it. Which font's ascent and
//! descent a line stands on is the platform's to say (`LineLayout::ascent`):
//! on Windows its runs' own fonts, never a fallback's, the run whose
//! baseline goes lowest setting it, as Chrome's inline boxes do
//! (`gpui_windows::bisim::strut`).
//!
//! A text's rows start where layout put its box, fraction and all: layout
//! keeps lengths on a 1/64 grid and a box's edges are snapped only when they
//! are drawn (`bisim::snap`), so a text element gets a snapped origin. The
//! fraction the snap took off is noted as the element is laid out
//! ([`note_laid_out`]), kept with the text's measurement at prepaint
//! ([`laid_out_residual`]) and handed to its rows while they are painted
//! ([`TextRows`]), so a wrapped text's second row, 16.5 px under a first
//! one at 12.5, stands on Chrome's pixel (41), not the snapped top's (42).
//!
//! GPUI's own default line, 1.618 of the font's size (`phi`), has no
//! counterpart on a page: a browser's default is 1.5 and Tailwind's sizes
//! set their own. An app's text on it sits in a box tuned round its glyphs'
//! centre on upstream's snapped boxes (a row's label, a tile's initials, a
//! message's time beside its author), so its baseline goes where Chrome's
//! rule puts it on an even line box centred where the snapped box is, not
//! floored down inside the taller box (which put Bisim's English title bar,
//! Friends and server initials a pixel above the web's) nor moved by the
//! fraction its box's snap took off (which put a message's time a pixel
//! above its author). A line height an app sets is always taken as a
//! page's.
//!
//! Measured in Chrome 158 at 100, 125 and 150 % (`tests/baseline.rs`, its
//! rows in `tests/baseline_chrome.txt`): Inter and Vazirmatn, 18 sizes from
//! 10 px on 15 to 24 on 32, each at four fractions of a pixel, three rows a
//! line; this rule lands all 1296 rows, where upstream's misses 433.

use crate::bisim::snap::{layout_unit, round};
use crate::{Pixels, Point, Window, px};
use std::cell::Cell;

/// GPUI's default line height, a multiple of the font's size (`crate::phi`).
const PHI: f32 = 1.618_034;

/// Where a text's rows lie on the device pixel grid: the window's scale,
/// and how far below its snapped top the text's line boxes really start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowGrid {
    pub(crate) scale: f32,
    /// What the snap of the text's box took off its top (logical pixels).
    pub(crate) residual: Pixels,
}

impl RowGrid {
    /// A scale of 1 with nothing taken off: a whole-pixel layout.
    #[cfg(test)]
    pub(crate) const PLAIN: Self = Self {
        scale: 1.,
        residual: px(0.),
    };

    /// The grid of the text being painted in `window`.
    pub(crate) fn of(window: &Window) -> Self {
        Self {
            scale: window.scale_factor(),
            residual: ROW_RESIDUAL.get(),
        }
    }
}

/// A line box's baseline as Chrome places it, for a line of a given height
/// and font metrics on a given grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineBaseline {
    /// From a line box's true top to its baseline, in device pixels: a
    /// whole number, but for GPUI's default line (a half, at most).
    below_top: f32,
    grid: RowGrid,
}

impl LineBaseline {
    /// The baseline of rows `line_height` tall of text `font_size` big whose
    /// font has `ascent` and `descent` (logical pixels, at the line's size).
    pub(crate) fn new(
        line_height: Pixels,
        font_size: Pixels,
        ascent: Pixels,
        descent: Pixels,
        grid: RowGrid,
    ) -> Self {
        let scale = grid.scale;
        let line = layout_unit(line_height.0 * scale);
        let ascent = round(ascent.0 * scale);
        let descent = round(descent.0.abs() * scale);
        if is_default_line(line, font_size, scale) {
            // An even line box centred where this one's snapped box is.
            let below_top = line / 2. + ascent - ((ascent + descent) / 2.).ceil();
            let residual = px(0.);
            return Self {
                below_top,
                grid: RowGrid { residual, ..grid },
            };
        }
        let below_top = ((line - ascent - descent) / 2.).floor() + ascent;
        Self { below_top, grid }
    }

    /// The baseline of a row whose snapped top is at `top` (logical
    /// pixels): on the whole device pixel Chrome draws it on.
    pub(crate) fn at(self, top: Pixels) -> Pixels {
        let scale = self.grid.scale;
        let true_top = layout_unit((top + self.grid.residual).0 * scale);
        px(round(true_top + self.below_top) / scale)
    }

    /// How far below `top` [`Self::at`] puts the baseline.
    pub(crate) fn below(self, top: Pixels) -> Pixels {
        self.at(top) - top
    }

    /// How far below the snapped top `row_top` a row's baseline and its
    /// underline stand, where `paint_line` draws each row's glyphs and
    /// lines. An underline runs 1 px under the baseline
    /// (`gpui::underline_y_offset`).
    pub(crate) fn row(self, row_top: Pixels) -> (Pixels, Pixels) {
        let baseline = self.below(row_top);
        (baseline, underline_below(baseline))
    }
}

/// Whether a line `line` device pixels tall is GPUI's default line for
/// text `font_size` big at `scale` (both on layout's 1/64 grid).
fn is_default_line(line: f32, font_size: Pixels, scale: f32) -> bool {
    (line - layout_unit(font_size.0 * PHI * scale)).abs() < 0.5 / 64.
}

/// The first row's baseline and underline below its top `origin_y`, for
/// rows `line_height` tall of `layout`, painted in `window`.
pub(crate) fn first_row(
    line_height: Pixels,
    layout: &crate::LineLayout,
    origin_y: Pixels,
    window: &Window,
) -> (LineBaseline, Point<Pixels>, Pixels) {
    let grid = RowGrid::of(window);
    let line = LineBaseline::new(
        line_height,
        layout.font_size,
        layout.ascent,
        layout.descent,
        grid,
    );
    let (baseline, underline) = line.row(origin_y);
    (line, crate::point(px(0.), baseline), underline)
}

/// Where `paint_line` draws the first row's underline of `layout` on rows
/// `line_height` tall from `top`: upstream's tests ask it in place of
/// `gpui::underline_y_offset`, which knows neither the top nor the scale.
#[cfg(test)]
pub(crate) fn underline_y(
    line_height: Pixels,
    layout: &crate::LineLayout,
    top: Pixels,
    window: &Window,
) -> Pixels {
    top + first_row(line_height, layout, top, window).2
}

/// An underline's offset below a row's top, given its baseline's: 1 px
/// under the baseline, as Chrome draws an underline up to 2 px thick.
pub(crate) fn underline_below(baseline: Pixels) -> Pixels {
    baseline + px(1.)
}

thread_local! {
    /// What the snap took off the top of the text whose rows are being
    /// painted ([`TextRows`]).
    static ROW_RESIDUAL: Cell<Pixels> = const { Cell::new(px(0.)) };
    /// The snapped origin of the element last laid out, and what its snap
    /// took off its top ([`note_laid_out`]).
    static LAID_OUT: Cell<Option<(Point<Pixels>, Pixels)>> = const { Cell::new(None) };
}

/// Notes what the snap took off the top of the element `layout_id`, whose
/// snapped bounds start at `origin` (`Window::layout_bounds`). Its prepaint
/// follows at once, and a text keeps it there ([`laid_out_residual`]).
pub(crate) fn note_laid_out(window: &Window, layout_id: crate::LayoutId, origin: Point<Pixels>) {
    let scale = window.scale_factor();
    let residual = window
        .layout_engine
        .as_ref()
        .and_then(|engine| engine.absolute_outer_origins.get(&layout_id))
        .map_or(px(0.), |unsnapped| {
            px((layout_unit(unsnapped.y) - round(unsnapped.y)) / scale)
        });
    LAID_OUT.set(Some((origin, residual)));
}

/// What the snap took off the top of the text prepainted at `origin`: the
/// residual [`note_laid_out`] noted when it is that element's, else none.
pub(crate) fn laid_out_residual(origin: Point<Pixels>) -> Pixels {
    match LAID_OUT.get() {
        Some((laid_out, residual)) if laid_out == origin => residual,
        _ => px(0.),
    }
}

/// While it lives, the rows painted are a text's whose box's snap took
/// `residual` off its top; the one before it comes back when it goes.
pub(crate) struct TextRows(Pixels);

impl TextRows {
    pub(crate) fn enter(residual: Pixels) -> Self {
        Self(ROW_RESIDUAL.replace(residual))
    }
}

impl Drop for TextRows {
    fn drop(&mut self) {
        ROW_RESIDUAL.set(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{LineBaseline, RowGrid, TextRows};
    use crate::px;

    fn grid(scale: f32) -> RowGrid {
        RowGrid {
            scale,
            residual: px(0.),
        }
    }

    #[test]
    fn whole_rows_round_the_font_metrics_and_floor_the_leading() {
        // Inter at 14 px on 20: ascent 13.56 and descent 3.38 round to 14
        // and 3, the 3 px left over put 1 above: 15 below the top, where
        // upstream's centring gave 15.09.
        let line = LineBaseline::new(px(20.), px(14.), px(13.5625), px(3.377), RowGrid::PLAIN);
        assert_eq!(line.below(px(0.)), px(15.));
        // Vazirmatn at 16 px on 24: 16.41 and 8.59 round to 16 and 9, a line
        // a pixel short of them: half of -1 floored is -1, so 15 (upstream
        // 15.91, drawn on 16).
        let line = LineBaseline::new(px(24.), px(16.), px(16.406), px(8.594), RowGrid::PLAIN);
        assert_eq!(line.below(px(0.)), px(15.));
        // A top at a fraction: the baseline is the nearest whole pixel to
        // it plus those, half up.
        assert_eq!(line.at(px(10.5)), px(26.));
        assert_eq!(line.at(px(10.49)), px(25.));
        // Inter at 18 px on 28: 17.44 and 4.34 round to 17 and 4, 7 px
        // left, 3 above: 20 (upstream 20.55, drawn on 21).
        let line = LineBaseline::new(px(28.), px(18.), px(17.4375), px(4.342), RowGrid::PLAIN);
        assert_eq!(line.below(px(0.)), px(20.));
    }

    #[test]
    fn at_a_scale_the_rule_works_in_device_pixels() {
        // Inter at 16 px on 22 at 125 %: a 27.5 px line, ascent 19.38 and
        // descent 4.82 round to 19 and 5, half of 3.5 floored is 1: 20
        // device pixels below a whole top; a top at 12.4 px (15.5 device
        // pixels) puts it on 36.
        let line = LineBaseline::new(px(22.), px(16.), px(15.5), px(3.859), grid(1.25));
        assert_eq!(line.at(px(0.)) * 1.25, px(20.));
        assert_eq!(line.at(px(12.4)) * 1.25, px(36.));
        // A row a fraction of a device pixel down stays on whole pixels.
        let row = (line.at(px(22.)) * 1.25).0;
        assert!((row - 48.).abs() < 1e-3, "{row}");
    }

    #[test]
    fn rows_start_from_the_top_layout_kept_not_the_snapped_one() {
        // Inter at 11 px on 16.5 in a box layout put at 12.5, snapped to 13:
        // Chrome's rows stand on 25 and 41 (12.5 + 12, 29 + 12). From the
        // snapped top the second would be 29.5 + 12, drawn on 42.
        let line = |residual| {
            LineBaseline::new(
                px(16.5),
                px(11.),
                px(10.656),
                px(2.653),
                RowGrid {
                    scale: 1.,
                    residual: px(residual),
                },
            )
        };
        assert_eq!(line(-0.5).at(px(13.)), px(25.));
        assert_eq!(line(-0.5).at(px(13. + 16.5)), px(41.));
        assert_eq!(line(0.).at(px(13. + 16.5)), px(42.));
    }

    #[test]
    fn gpuis_default_line_centres_an_even_line_box() {
        // Inter at 16 px on GPUI's default 25.89 px line (Friends in Bisim's
        // sidebar): the web's 24 px line centred at 12.95 puts the baseline
        // 18.95 below the top, drawn on 116 for a top at 97, where the floor
        // inside the taller box would draw it on 115.
        let line = LineBaseline::new(px(25.890625), px(16.), px(15.5), px(3.859), RowGrid::PLAIN);
        assert_eq!(line.at(px(97.)), px(116.));
        // Vazirmatn at 16 (Persian's 16 and 9): 3 under the centre, 113,
        // where upstream's centring drew it on 114.
        let line = LineBaseline::new(
            px(25.890625),
            px(16.),
            px(16.406),
            px(8.594),
            RowGrid::PLAIN,
        );
        assert_eq!(line.at(px(97.)), px(113.));
        // Inter at 11 on its default 17.8 px line (the English title bar):
        // 20 for a top at 7, as the web's 16.5 px line at 7.75.
        let line = LineBaseline::new(
            px(17.796875),
            px(11.),
            px(10.656),
            px(2.653),
            RowGrid::PLAIN,
        );
        assert_eq!(line.at(px(7.)), px(20.));
        // A line height an app set, even one close to it, is a page's.
        let line = LineBaseline::new(px(25.), px(16.), px(15.5), px(3.859), RowGrid::PLAIN);
        assert_eq!(line.at(px(97.)), px(115.));
        // A message's time, 10.95 px on its default 17.72 px line, centred
        // beside its author in a box layout put at 296.61 and snapped to 297:
        // on 310 from the snapped box, as its author's, not 309.
        let grid = RowGrid {
            scale: 1.,
            residual: px(-0.390625),
        };
        let line = LineBaseline::new(px(17.71875), px(10.95), px(10.6078), px(2.6413), grid);
        assert_eq!(line.at(px(297.)), px(310.));
    }

    #[test]
    fn a_texts_rows_take_its_residual_while_they_are_painted() {
        assert_eq!(super::ROW_RESIDUAL.get(), px(0.));
        {
            let _outer = TextRows::enter(px(0.25));
            assert_eq!(super::ROW_RESIDUAL.get(), px(0.25));
            {
                let _inner = TextRows::enter(px(-0.5));
                assert_eq!(super::ROW_RESIDUAL.get(), px(-0.5));
            }
            assert_eq!(super::ROW_RESIDUAL.get(), px(0.25));
        }
        assert_eq!(super::ROW_RESIDUAL.get(), px(0.));
    }

    #[test]
    fn a_residual_is_kept_only_for_the_element_it_was_noted_for() {
        use crate::point;
        super::LAID_OUT.set(Some((point(px(10.), px(13.)), px(-0.5))));
        assert_eq!(super::laid_out_residual(point(px(10.), px(13.))), px(-0.5));
        assert_eq!(super::laid_out_residual(point(px(10.), px(14.))), px(0.));
        super::LAID_OUT.set(None);
    }
}
