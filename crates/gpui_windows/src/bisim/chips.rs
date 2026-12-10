//! Chips (`gpui::bisim::chips`, `Font::chip`) checked against DirectWrite
//! itself: GPUI pads the line the platform lays out, so nothing here is
//! Windows code, only the tests that the real shaper, the app's Persian font
//! and the bidi path keep a chip's padding outside its text.

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, ShapedLine, SharedString, TextChip, TextRun, TextSystem, WindowTextSystem, black,
        font, px, red,
    };
    use std::{borrow::Cow, path::PathBuf, sync::Arc};

    /// A font file of Bisim's app, beside this repository (or
    /// `BISIM_FONTS_DIR`).
    fn app_font(path: &str) -> Option<Vec<u8>> {
        let dir = std::env::var_os("BISIM_FONTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../../../desktop-native/crates/app/assets/fonts"));
        std::fs::read(dir.join(path)).ok()
    }

    /// A text system with the app's Inter and Vazirmatn, as the app loads
    /// them; `None` without the app beside this repository.
    fn app_text_system() -> Result<Option<WindowTextSystem>> {
        let files = ["vazirmatn/Vazirmatn-Regular.ttf", "inter/Inter-Regular.ttf"];
        let Some(fonts) = files
            .iter()
            .map(|path| app_font(path).map(Cow::Owned))
            .collect::<Option<Vec<_>>>()
        else {
            eprintln!("skipped: Bisim's app fonts not found");
            return Ok(None);
        };
        let text_system = TextSystem::new(Arc::new(DirectWriteTextSystem::new()?));
        text_system.add_fonts(fonts)?;
        Ok(Some(WindowTextSystem::new(Arc::new(text_system))))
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

    /// `text` in Inter at 15 px, the bytes of `chip` in `chip_font`.
    fn shape(
        text_system: &WindowTextSystem,
        text: &str,
        chip: std::ops::Range<usize>,
        chip_font: Font,
    ) -> ShapedLine {
        text_system.shape_line(
            SharedString::from(text.to_string()),
            px(15.),
            &[
                run(chip.start, font("Inter")),
                run(chip.len(), chip_font),
                run(text.len() - chip.end, font("Inter")),
            ],
            None,
        )
    }

    fn mention() -> TextChip {
        TextChip {
            background: red(),
            corner_radius: px(3.),
            padding_x: px(2.),
            nowrap: true,
            ..TextChip::default()
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    /// Inline code in Consolas at 0.85 of an English line, on the web's
    /// chip: 4 px at each side, the text after it 8 px further on.
    #[test]
    fn inline_code_is_padded_at_both_ends() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let text = "Run cargo test now";
        let chip = 4..14;
        let code = || font("Consolas").size_adjust(0.85);
        let plain = shape(&text_system, text, chip.clone(), code());
        let padded = shape(
            &text_system,
            text,
            chip.clone(),
            code().chip(TextChip {
                background: red(),
                corner_radius: px(4.),
                padding_x: px(4.),
                padding_y: px(2.),
                ..TextChip::default()
            }),
        );
        let (a, b) = (plain.width().as_f32(), padded.width().as_f32());
        assert!(close(b - a, 8.), "{a} {b}");
        // The caret before the chip stays where it was, outside its box; the
        // one after it moves by both paddings; its first letter by one.
        assert!(close(
            padded.x_for_index(4).as_f32(),
            plain.x_for_index(4).as_f32()
        ));
        assert!(close(
            padded.x_for_index(5).as_f32(),
            plain.x_for_index(5).as_f32() + 4.
        ));
        assert!(close(
            padded.x_for_index(14).as_f32(),
            plain.x_for_index(14).as_f32() + 8.
        ));
        // A click in the padding on the left names the chip's first letter.
        let left = plain.x_for_index(4).as_f32();
        assert_eq!(padded.index_for_x(px(left + 1.)), Some(4));
        Ok(())
    }

    /// A channel mention in a Persian line, in an isolate of its own as
    /// Bisim's app writes it: its padding stands outside its ends, the
    /// Persian before it (on its right) moved by both, the text after it (on
    /// its left) where it was.
    #[test]
    fn a_mention_in_persian_text_is_padded_outside_its_ends() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let before = "سلام ";
        let mention_text = "\u{2068}#general\u{2069}";
        let text = format!("{before}{mention_text} دنیا");
        let chip = before.len()..before.len() + mention_text.len();
        let plain = shape(&text_system, &text, chip.clone(), font("Inter"));
        let padded = shape(
            &text_system,
            &text,
            chip.clone(),
            font("Inter").chip(mention()),
        );
        let (a, b) = (plain.width().as_f32(), padded.width().as_f32());
        assert!(close(b - a, 4.), "{a} {b}");
        // Right to left: the caret before the mention is at its right edge,
        // after both paddings; the one after it at its left edge, where it
        // was.
        let start = chip.start + '\u{2068}'.len_utf8();
        let end = chip.end - '\u{2069}'.len_utf8();
        let ranges = |line: &ShapedLine| {
            line.x_ranges_for_range(start..end)
                .iter()
                .map(|range| (range.start.as_f32(), range.end.as_f32()))
                .collect::<Vec<_>>()
        };
        let (plain_ranges, padded_ranges) = (ranges(&plain), ranges(&padded));
        assert_eq!(plain_ranges.len(), 1, "{plain_ranges:?}");
        assert_eq!(padded_ranges.len(), 1, "{padded_ranges:?}");
        // The selection of its text covers its box: 4 px wider, from where
        // the plain one began.
        assert!(
            close(padded_ranges[0].0, plain_ranges[0].0),
            "{plain_ranges:?} {padded_ranges:?}"
        );
        assert!(
            close(padded_ranges[0].1, plain_ranges[0].1 + 4.),
            "{plain_ranges:?} {padded_ranges:?}"
        );
        // "سلام", on its right, moved by both paddings.
        assert!(close(
            padded.x_for_index(0).as_f32(),
            plain.x_for_index(0).as_f32() + 4.
        ));
        Ok(())
    }

    /// A mention isolated after a space, as Bisim's app writes it, wrapped
    /// on DirectWrite: the isolate's marks get no glyph, and the row still
    /// breaks between "with" and the mention, as the web breaks it, with or
    /// without its chip (`bisim::bidi::breaks_before_controls`).
    #[test]
    fn a_row_breaks_before_an_isolated_mention() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let text = "aaa with \u{2068}@Designers\u{2069} at";
        let start = text.find('\u{2068}').unwrap();
        let end = text.find('\u{2069}').unwrap() + '\u{2069}'.len_utf8();
        let at = start + '\u{2068}'.len_utf8();
        for chip in [None, Some(mention())] {
            let chip_font = || match chip {
                Some(chip) => font("Inter").chip(chip),
                None => font("Inter"),
            };
            let line = shape(&text_system, text, start..end, chip_font());
            // No glyph stands for the isolate's marks.
            let glyphs = line
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
                .collect::<Vec<_>>();
            assert!(!glyphs.contains(&start), "{glyphs:?}");
            let runs = [
                run(start, font("Inter")),
                run(end - start, chip_font()),
                run(text.len() - end, font("Inter")),
            ];
            // Too narrow for "aaa with @Designers", wide enough for "aaa with ".
            let width = line.x_for_index(at).as_f32() + 20.;
            let wrapped = text_system.shape_text(
                SharedString::from(text.to_string()),
                px(15.),
                &runs,
                Some(px(width)),
                None,
            )?;
            let line = &wrapped[0];
            let first = line
                .wrap_boundaries()
                .first()
                .map(|wrap| line.unwrapped_layout.runs[wrap.run_ix].glyphs[wrap.glyph_ix].index);
            assert_eq!(first, Some(at), "{chip:?}");
        }
        Ok(())
    }
}
