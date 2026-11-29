//! Bisim's right-to-left text checked against DirectWrite itself: the
//! shaping and wrapping in `gpui::bisim::bidi`, run on the real shaper.
//! Everything Bisim changes in gpui-fast is listed in `docs/bisim.md`.

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, FontRun, PlatformTextSystem, ShapedLine, SharedString, TextRun, TextSystem,
        WindowTextSystem, black, px,
    };
    use std::sync::Arc;

    fn text_systems() -> Result<(Arc<DirectWriteTextSystem>, WindowTextSystem)> {
        let platform = Arc::new(DirectWriteTextSystem::new()?);
        let window = WindowTextSystem::new(Arc::new(TextSystem::new(platform.clone())));
        Ok((platform, window))
    }

    fn segoe() -> Font {
        Font {
            family: "Segoe UI".into(),
            ..Default::default()
        }
    }

    fn run(text: &str) -> TextRun {
        TextRun {
            len: text.len(),
            font: segoe(),
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }

    fn shape(text_system: &WindowTextSystem, text: &str) -> ShapedLine {
        text_system.shape_line(SharedString::new(text), px(16.), &[run(text)], None)
    }

    /// The glyphs of a line, left to right, as (byte index, glyph id).
    fn visual(line: &ShapedLine) -> Vec<(usize, u32)> {
        let mut glyphs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.position.x, glyph.index, glyph.id.0))
            .collect::<Vec<_>>();
        glyphs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        glyphs
            .into_iter()
            .map(|(_, index, id)| (index, id))
            .collect()
    }

    #[test]
    fn a_persian_paragraph_gets_a_right_to_left_base_direction() -> Result<()> {
        let (_, text_system) = text_systems()?;
        // Persian first: the "!" ends the paragraph on its left.
        let text = "سلام!";
        let line = shape(&text_system, text);
        assert_eq!(visual(&line)[0].0, text.find('!').unwrap(), "{text:?}");
        assert_eq!(
            line.x_for_index(0),
            line.width(),
            "the caret starts on the right"
        );
        assert_eq!(line.x_for_index(text.len()), px(0.));

        // English first: the paragraph runs left to right, the Persian word
        // inside it right to left.
        let text = "Hi سلام!";
        let line = shape(&text_system, text);
        let glyphs = visual(&line);
        assert_eq!(glyphs[0].0, 0);
        assert_eq!(glyphs.last().unwrap().0, text.find('!').unwrap());
        Ok(())
    }

    /// What `gpui::bisim::bidi::shape_line` relies on to force a base
    /// direction (`Styled::text_direction`): DirectWrite honours explicit
    /// embeddings either way.
    #[test]
    fn explicit_embeddings_set_the_base_direction() -> Result<()> {
        let (platform, _) = text_systems()?;
        let font_id = platform.font_id(&segoe())?;
        let glyphs = |text: &str| {
            let layout = platform.layout_line(
                text,
                px(16.),
                &[FontRun {
                    len: text.len(),
                    font_id,
                }],
            );
            let mut glyphs = layout
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .map(|glyph| (glyph.position.x, glyph.index))
                .collect::<Vec<_>>();
            glyphs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            glyphs
                .into_iter()
                .map(|(_, index)| index)
                .collect::<Vec<_>>()
        };
        // Persian forced left to right: the "!" stays on its right.
        let text = "\u{202A}سلام!\u{200E}\u{202C}";
        let bang = text.find('!').unwrap();
        assert_eq!(
            glyphs(text).into_iter().rfind(|&index| index <= bang),
            Some(bang)
        );
        // English forced right to left: the "!" goes to its left.
        let text = "\u{202B}hello!\u{200F}\u{202C}";
        let bang = text.find('!').unwrap();
        assert_eq!(
            glyphs(text)
                .into_iter()
                .find(|&index| (3..text.len() - 6).contains(&index)),
            Some(bang)
        );
        Ok(())
    }

    #[test]
    fn the_embedding_takes_no_room_and_leaves_no_glyphs() -> Result<()> {
        let (platform, text_system) = text_systems()?;
        let font_id = platform.font_id(&segoe())?;
        for text in ["سلام", "می\u{200c}خواهم بروم", "سلام 123 world"] {
            let line = shape(&text_system, text);
            let plain = platform.layout_line(
                text,
                px(16.),
                &[FontRun {
                    len: text.len(),
                    font_id,
                }],
            );
            assert!(
                (line.width() - plain.width).abs() < px(0.01),
                "{text:?}: {:?} != {:?}",
                line.width(),
                plain.width
            );
            assert!(
                line.runs
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .all(|glyph| glyph.index < text.len() && text.is_char_boundary(glyph.index)),
                "{text:?}"
            );
            assert_eq!(line.len(), text.len());
        }
        Ok(())
    }

    #[test]
    fn parentheses_around_persian_mirror() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let open_paren = visual(&shape(&text_system, "(a)"))[0].1;
        // Laid out right to left, the ")" that ends the text is on the left,
        // drawn as an opening parenthesis.
        let text = "(سلام)";
        let glyphs = visual(&shape(&text_system, text));
        assert_eq!(glyphs[0], (text.len() - 1, open_paren));
        Ok(())
    }

    #[test]
    fn a_wrapped_persian_paragraph_reads_from_its_top_row_down() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "این یک پیام طولانی فارسی است که باید در چند خط شکسته شود";
        let lines = text_system.shape_text(
            SharedString::new(text),
            px(16.),
            &[run(text)],
            Some(px(120.)),
            None,
        )?;
        let line = &lines[0];
        assert!(
            line.wrap_boundaries.len() >= 2,
            "{:?}",
            line.wrap_boundaries
        );

        // Row by row, from the top: each row holds the text after the row
        // above it, and starts on its right.
        let layout = &line.unwrapped_layout;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut boundaries = line.wrap_boundaries.iter().peekable();
        for (run_ix, run) in layout.runs.iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                if boundaries.peek().is_some_and(|boundary| {
                    boundary.run_ix == run_ix && boundary.glyph_ix == glyph_ix
                }) {
                    boundaries.next();
                    rows.push(Vec::new());
                }
                rows.last_mut().unwrap().push(glyph.index);
            }
        }
        for pair in rows.windows(2) {
            let above = pair[0].iter().max().unwrap();
            let below = pair[1].iter().min().unwrap();
            assert!(above < below, "rows out of order: {rows:?}");
        }
        assert_eq!(
            line.position_for_index(0, px(20.)).map(|point| point.y),
            Some(px(0.))
        );
        assert_eq!(
            line.position_for_index(text.len(), px(20.))
                .map(|point| point.y),
            Some(px(20.) * line.wrap_boundaries.len() as f32)
        );
        Ok(())
    }
}
