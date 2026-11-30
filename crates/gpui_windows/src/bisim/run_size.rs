//! A text run in a size of its own on DirectWrite: `gpui::bisim::run_size`
//! hands `layout_line` font runs whose ids may stand for a face at a scale
//! (`gpui::bisim_sized_face`), and DirectWrite lays each out at its scaled
//! size, as one `IDWriteTextLayout` can size ranges of its text.
//!
//! The line's ascent and descent stay those of its text at the line's own
//! size, so a smaller run sits on the baseline of the text around it and
//! the line does not move when a run shrinks, even the first run: upstream
//! reads the line's metrics from the first run's format before the other
//! runs are set, and the format keeps the line's size. A run larger than the
//! line raises them to what the text needs once every run is set.

use anyhow::Result;
use gpui::{FontId, FontRun, Pixels, px};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_LINE_METRICS, DWRITE_TEXT_RANGE, IDWriteTextLayout,
};

/// The face a run's font id names: itself, or the face a sized id stands for.
pub(crate) fn face(font_id: FontId) -> FontId {
    gpui::bisim_sized_face(font_id).map_or(font_id, |(face, _)| face)
}

/// The size a run's text is laid out at in a line of `font_size`.
pub(crate) fn size(font_id: FontId, font_size: Pixels) -> Pixels {
    gpui::bisim_sized_face(font_id).map_or(font_size, |(_, scale)| font_size * scale)
}

/// Sizes the first run, the `utf16_len` code units the layout's format
/// covers at the line's size, once the line's metrics have been read.
pub(crate) fn size_first_run(
    layout: &IDWriteTextLayout,
    run: &FontRun,
    font_size: Pixels,
    utf16_len: u32,
) -> Result<()> {
    if gpui::bisim_sized_face(run.font_id).is_some() {
        let range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: utf16_len,
        };
        unsafe { layout.SetFontSize(size(run.font_id, font_size).as_f32(), range)? };
    }
    Ok(())
}

/// The line's ascent and descent, raised to what its text needs when a run
/// is larger than the line.
pub(crate) fn grown_metrics(
    layout: &IDWriteTextLayout,
    runs: &[FontRun],
    ascent: Pixels,
    descent: Pixels,
) -> Result<(Pixels, Pixels)> {
    let grows = runs
        .iter()
        .any(|run| gpui::bisim_sized_face(run.font_id).is_some_and(|(_, scale)| scale > 1.0));
    if !grows {
        return Ok((ascent, descent));
    }
    let mut metrics = [DWRITE_LINE_METRICS::default(); 4];
    let mut count = 0u32;
    unsafe { layout.GetLineMetrics(Some(&mut metrics), &mut count)? };
    let line = metrics[0];
    Ok((
        ascent.max(px(line.baseline)),
        descent.max(px(line.height - line.baseline)),
    ))
}

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, ShapedLine, SharedString, TextRun, TextSystem, WindowTextSystem, black, font, px,
    };
    use std::sync::Arc;

    fn text_system() -> Result<WindowTextSystem> {
        let platform = Arc::new(DirectWriteTextSystem::new()?);
        Ok(WindowTextSystem::new(Arc::new(TextSystem::new(platform))))
    }

    fn run(len: usize, font: Font) -> TextRun {
        TextRun {
            len,
            font,
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }

    /// `pieces` shaped as one line: each its text and font.
    fn shape(text_system: &WindowTextSystem, pieces: &[(&str, Font)]) -> ShapedLine {
        let text: String = pieces.iter().map(|(text, _)| *text).collect();
        let runs = pieces
            .iter()
            .map(|(text, font)| run(text.len(), font.clone()))
            .collect::<Vec<_>>();
        text_system.shape_line(SharedString::from(text), px(20.), &runs, None)
    }

    /// The left and right x of the glyphs drawn for `range` of the line.
    fn span(line: &ShapedLine, range: std::ops::Range<usize>) -> (f32, f32) {
        let ranges = line.x_ranges_for_range(range);
        (
            ranges[0].start.as_f32(),
            ranges.last().unwrap().end.as_f32(),
        )
    }

    /// How wide the glyphs of `range` are where they stand together: from
    /// the leftmost of them to the glyph on the right of the rightmost.
    fn glyph_width(line: &ShapedLine, range: std::ops::Range<usize>) -> f32 {
        let mut xs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.position.x.as_f32(), range.contains(&glyph.index)))
            .collect::<Vec<_>>();
        xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let first = xs.iter().position(|(_, inside)| *inside).unwrap();
        let after = xs[first..]
            .iter()
            .position(|(_, inside)| !inside)
            .map_or(line.width.as_f32(), |ix| xs[first + ix].0);
        after - xs[first].0
    }

    /// The size each glyph is drawn at, by byte index: the scale its run's
    /// font id stands for, times the line's size.
    fn sizes(line: &ShapedLine) -> Vec<(usize, f32)> {
        let mut sizes = line
            .runs
            .iter()
            .flat_map(|run| {
                let scale = gpui::bisim_sized_face(run.font_id).map_or(1.0, |(_, scale)| scale);
                run.glyphs
                    .iter()
                    .map(move |glyph| (glyph.index, line.font_size.as_f32() * scale))
            })
            .collect::<Vec<_>>();
        sizes.sort_by_key(|(index, _)| *index);
        sizes
    }

    fn segoe() -> Font {
        font("Segoe UI")
    }

    #[test]
    fn a_sized_run_is_laid_out_at_its_size() -> Result<()> {
        let text_system = text_system()?;
        let plain = shape(
            &text_system,
            &[("ab ", segoe()), ("code", font("Consolas"))],
        );
        let small = shape(
            &text_system,
            &[
                ("ab ", segoe()),
                ("code", font("Consolas").size_adjust(0.85)),
            ],
        );
        assert_eq!(
            span(&plain, 3..7).0,
            span(&small, 3..7).0,
            "the run starts where it did"
        );
        let ratio = glyph_width(&small, 3..7) / glyph_width(&plain, 3..7);
        assert!((ratio - 0.85).abs() < 0.01, "a run 0.85 as wide: {ratio}");
        assert!(sizes(&small).iter().all(|&(index, size)| if index < 3 {
            size == 20.
        } else {
            (size - 17.).abs() < 1e-4
        }));
        // The line keeps the metrics of its text at its own size.
        assert_eq!((small.ascent, small.descent), (plain.ascent, plain.descent));
        Ok(())
    }

    #[test]
    fn a_small_first_or_last_run_keeps_the_line_s_metrics() -> Result<()> {
        let text_system = text_system()?;
        let plain = shape(&text_system, &[("Bisim app", segoe())]);
        for pieces in [
            [("Bisim", segoe().size_adjust(0.67)), (" app", segoe())],
            [("Bisim ", segoe()), ("app", segoe().size_adjust(0.67))],
        ] {
            let line = shape(&text_system, &pieces);
            assert_eq!((line.ascent, line.descent), (plain.ascent, plain.descent));
            assert!(line.width < plain.width);
        }
        // A larger run raises them.
        let large = shape(
            &text_system,
            &[("Bisim ", segoe()), ("app", segoe().size_adjust(1.5))],
        );
        assert!(large.ascent > plain.ascent && large.descent > plain.descent);
        Ok(())
    }

    #[test]
    fn persian_in_a_sized_latin_run_falls_back_at_its_size() -> Result<()> {
        // Consolas has no Persian letters: DirectWrite draws them in a
        // fallback face, which must take the run's size as well.
        let text_system = text_system()?;
        let line = shape(
            &text_system,
            &[
                ("x ", font("Consolas")),
                ("ویرایش", font("Consolas").size_adjust(0.67)),
            ],
        );
        let faces = line
            .runs
            .iter()
            .filter(|run| run.glyphs.iter().any(|glyph| glyph.index >= 2))
            .map(|run| gpui::bisim_sized_face(run.font_id))
            .collect::<Vec<_>>();
        assert!(!faces.is_empty());
        assert!(
            faces
                .iter()
                .all(|face| face.is_some_and(|(_, scale)| scale == 0.67))
        );
        let consolas = text_system.resolve_font(&font("Consolas"));
        assert!(
            faces.iter().any(|face| face.unwrap().0 != consolas),
            "the Persian letters come from another face"
        );
        Ok(())
    }

    #[test]
    fn a_small_latin_run_in_a_persian_paragraph() -> Result<()> {
        let text_system = text_system()?;
        let pieces = [
            ("پیام ", segoe()),
            ("code", font("Consolas").size_adjust(0.85)),
            (" اینجا", segoe()),
        ];
        let line = shape(&text_system, &pieces);
        let plain = shape(
            &text_system,
            &[
                ("پیام ", segoe()),
                ("code", font("Consolas")),
                (" اینجا", segoe()),
            ],
        );
        // Right to left: the first word on the right, the code to its left.
        let code = "پیام ".len();
        let (code_left, code_right) = span(&line, code..code + 4);
        let (first_left, _) = span(&line, 0..code - 1);
        assert!(code_right <= first_left, "{code_right} {first_left}");
        let ratio = glyph_width(&line, code..code + 4) / glyph_width(&plain, code..code + 4);
        assert!((ratio - 0.85).abs() < 0.01, "{ratio}");
        // Caret stops inside the code are its letters' edges, left to right
        // (the code's start, where two runs meet, shows on the right of the
        // run, as everywhere in the fork).
        let stops = (code + 1..=code + 4)
            .map(|ix| line.x_for_index(ix).as_f32())
            .collect::<Vec<_>>();
        assert!(stops.windows(2).all(|pair| pair[0] < pair[1]), "{stops:?}");
        assert!(stops[0] > code_left);
        assert_eq!(stops[3], code_right);
        // A click on a letter of the code finds it.
        let first = (code_left + stops[0]) / 2.;
        assert_eq!(line.index_for_x(px(first)), Some(code));
        let second = (stops[0] + stops[1]) / 2.;
        assert_eq!(line.index_for_x(px(second)), Some(code + 1));
        // A selection of the code is drawn over it alone.
        assert_eq!(
            line.x_ranges_for_range(code..code + 4).as_slice(),
            [px(code_left)..px(code_right)]
        );
        assert_eq!((line.ascent, line.descent), (plain.ascent, plain.descent));
        Ok(())
    }

    #[test]
    fn a_sized_run_wraps_where_it_is_laid_out() -> Result<()> {
        let text_system = text_system()?;
        let text = "سلام این یک پیام است با code و edited در آن که چند ردیف می‌شود";
        let code = text.find("code").unwrap();
        let edited = text.find("edited").unwrap();
        let runs = vec![
            run(code, segoe()),
            run(4, font("Consolas").size_adjust(0.85)),
            run(edited - code - 4, segoe()),
            run(6, segoe().size_adjust(0.67)),
            run(text.len() - edited - 6, segoe()),
        ];
        let plain_runs = vec![run(text.len(), segoe())];
        let wrap = px(160.);
        let lines =
            text_system.shape_text(SharedString::new(text), px(20.), &runs, Some(wrap), None)?;
        let plain = text_system.shape_text(
            SharedString::new(text),
            px(20.),
            &plain_runs,
            Some(wrap),
            None,
        )?;
        let line = &lines[0];
        assert!(!line.wrap_boundaries.is_empty());
        assert!(line.wrap_boundaries.len() <= plain[0].wrap_boundaries.len());
        // A row is no wider than the wrap width, but for a space hanging at
        // its end, as `bisim::bidi::wrap_logically` lets it.
        let segoe_id = text_system.resolve_font(&segoe());
        let space = text_system.advance(segoe_id, px(20.), ' ')?.width;
        for (ix, row_width) in row_widths(line).iter().enumerate() {
            assert!(*row_width <= wrap + space, "row {ix} is {row_width:?}");
        }
        // Every caret position maps back to an index shown at the same place.
        let line_height = px(28.);
        for ix in text.char_indices().map(|(ix, _)| ix).chain([text.len()]) {
            let position = line.position_for_index(ix, line_height).unwrap();
            assert!(
                position.x >= px(0.) && position.x <= wrap + px(0.5),
                "{ix} {position:?}"
            );
            let back = match line.closest_index_for_position(position, line_height) {
                Ok(back) | Err(back) => back,
            };
            assert_eq!(
                line.position_for_index(back, line_height),
                Some(position),
                "{ix} came back as {back}"
            );
        }
        assert_eq!(
            (line.ascent(), line.descent()),
            (plain[0].ascent(), plain[0].descent())
        );
        Ok(())
    }

    /// The width each row of a wrapped line takes: the right end of the
    /// text it shows, as a selection of all of it covers it.
    fn row_widths(line: &gpui::WrappedLine) -> Vec<gpui::Pixels> {
        let mut widths = vec![px(0.); line.wrap_boundaries().len() + 1];
        for (row, range) in line.x_ranges_for_range(0..line.text.len()) {
            widths[row] = widths[row].max(range.end);
        }
        widths
    }

    #[test]
    fn a_sized_font_s_metrics_are_its_face_s_scaled() -> Result<()> {
        let text_system = text_system()?;
        let full = text_system.resolve_font(&segoe());
        let small = text_system.resolve_font(&segoe().size_adjust(0.5));
        assert_ne!(full, small);
        assert_eq!(gpui::bisim_sized_face(small), Some((full, 0.5)));
        let close = |a: gpui::Pixels, b: gpui::Pixels| (a - b).abs() < px(0.01);
        assert!(close(
            text_system.ascent(small, px(40.)),
            text_system.ascent(full, px(20.))
        ));
        assert!(close(
            text_system.descent(small, px(40.)),
            text_system.descent(full, px(20.))
        ));
        assert!(close(
            text_system.advance(small, px(40.), 'M')?.width,
            text_system.advance(full, px(20.), 'M')?.width
        ));
        assert!(close(
            text_system.bounding_box(small, px(40.)).size.height,
            text_system.bounding_box(full, px(20.)).size.height
        ));
        Ok(())
    }
}
