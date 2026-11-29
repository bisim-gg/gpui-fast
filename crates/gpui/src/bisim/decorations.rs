//! Text decorations that follow logical runs in visual order (Zed PR #57240,
//! which upstream closed without merging).
//!
//! `paint_line` walks a line's glyphs in visual order. Upstream advanced
//! through the decoration runs as it went, which assumed the glyphs came in
//! logical order too: in right-to-left text a run's color, underline,
//! strikethrough and background went to the wrong glyphs. Each glyph now
//! looks its run up by its byte index instead.

use crate::{DecorationRun, StrikethroughStyle, UnderlineStyle};
use smallvec::SmallVec;
use std::ops::Range;

/// Finds the decoration run a byte index falls in.
pub(crate) struct DecorationRunLookup<'a> {
    runs: &'a [DecorationRun],
    run_ends: SmallVec<[usize; 32]>,
}

impl<'a> DecorationRunLookup<'a> {
    pub(crate) fn new(runs: &'a [DecorationRun]) -> Self {
        let mut offset = 0;
        let mut run_ends = SmallVec::with_capacity(runs.len());
        for run in runs {
            offset += run.len as usize;
            run_ends.push(offset);
        }
        Self { runs, run_ends }
    }

    /// The run `index` falls in, and the byte range it covers.
    pub(crate) fn run_for_index(&self, index: usize) -> Option<(Range<usize>, &'a DecorationRun)> {
        let run_ix = self.run_ends.partition_point(|end| *end <= index);
        let run = self.runs.get(run_ix)?;
        let end = self.run_ends[run_ix];
        Some((end - run.len as usize..end, run))
    }
}

/// A run's underline, its color defaulting to the run's text color.
pub(crate) fn resolved_underline(run: &DecorationRun) -> Option<UnderlineStyle> {
    run.underline.map(|underline| UnderlineStyle {
        color: Some(underline.color.unwrap_or(run.color)),
        thickness: underline.thickness,
        wavy: underline.wavy,
    })
}

/// A run's strikethrough, its color defaulting to the run's text color.
pub(crate) fn resolved_strikethrough(run: &DecorationRun) -> Option<StrikethroughStyle> {
    run.strikethrough.map(|strikethrough| StrikethroughStyle {
        color: Some(strikethrough.color.unwrap_or(run.color)),
        thickness: strikethrough.thickness,
    })
}

/// The hull of two byte ranges: an underline drawn across glyphs of several
/// runs reports the logical range from the first of them to the last.
pub(crate) fn hull(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    a.start.min(b.start)..a.end.max(b.end)
}

#[cfg(test)]
mod tests {
    use super::{DecorationRunLookup, resolved_strikethrough, resolved_underline};
    use crate::{DecorationRun, Hsla, StrikethroughStyle, UnderlineStyle, px};

    #[test]
    fn test_decoration_lookup_handles_visual_rtl_glyph_order() {
        let red = Hsla {
            h: 0.0,
            s: 1.0,
            l: 0.5,
            a: 1.0,
        };
        let green = Hsla {
            h: 0.3,
            s: 1.0,
            l: 0.5,
            a: 1.0,
        };
        let blue = Hsla {
            h: 0.6,
            s: 1.0,
            l: 0.5,
            a: 1.0,
        };
        let inherited_underline = UnderlineStyle {
            color: None,
            thickness: px(1.0),
            wavy: false,
        };
        let blue_strikethrough = StrikethroughStyle {
            color: Some(blue),
            thickness: px(2.0),
        };
        let runs = [
            DecorationRun {
                len: "א".len() as u32,
                color: red,
                background_color: Some(red),
                underline: Some(inherited_underline),
                strikethrough: None,
            },
            DecorationRun {
                len: "ב".len() as u32,
                color: green,
                background_color: Some(green),
                underline: None,
                strikethrough: None,
            },
            DecorationRun {
                len: "ג".len() as u32,
                color: blue,
                background_color: Some(blue),
                underline: None,
                strikethrough: Some(blue_strikethrough),
            },
        ];
        let lookup = DecorationRunLookup::new(&runs);

        let colors_in_visual_order =
            [4, 2, 0].map(|index| lookup.run_for_index(index).unwrap().1.color);
        assert_eq!(colors_in_visual_order, [blue, green, red]);
        assert!(lookup.run_for_index("אבג".len()).is_none());
        assert_eq!(lookup.run_for_index(2).unwrap().0, 2..4);

        let alef_decoration = lookup.run_for_index(0).unwrap().1;
        assert_eq!(
            resolved_underline(alef_decoration).unwrap().color,
            Some(red)
        );
        assert_eq!(
            resolved_strikethrough(lookup.run_for_index(4).unwrap().1),
            Some(blue_strikethrough)
        );
    }
}
