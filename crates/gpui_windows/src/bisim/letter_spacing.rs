//! Letter spacing (`gpui::bisim::letter_spacing`, `Font::letter_spacing`)
//! checked against DirectWrite itself: the platform lays the line out
//! without it and GPUI spaces the glyphs it returns, so nothing here is
//! Windows code, only the tests that the real shaper, the real fallback to
//! the app's Persian font and the bidi path give what Chrome draws.

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, FontWeight, ShapedLine, SharedString, TextRun, TextSystem, WindowTextSystem, black,
        font, px,
    };
    use std::{borrow::Cow, ops::Range, path::PathBuf, sync::Arc};

    /// A font file of Bisim's app, beside this repository (or
    /// `BISIM_FONTS_DIR`).
    fn app_font(path: &str) -> Option<Vec<u8>> {
        let dir = std::env::var_os("BISIM_FONTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../../../desktop-native/crates/app/assets/fonts"));
        std::fs::read(dir.join(path)).ok()
    }

    /// A text system with the app's Inter Black, Regular and Vazirmatn, as
    /// the app loads them; `None` without the app beside this repository.
    fn app_text_system() -> Result<Option<WindowTextSystem>> {
        let files = [
            "inter/Inter-Black.ttf",
            "inter/Inter-Regular.ttf",
            "vazirmatn/Vazirmatn-Regular.ttf",
        ];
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

    fn system_text_system() -> Result<WindowTextSystem> {
        Ok(WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(
            DirectWriteTextSystem::new()?,
        )))))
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

    fn shape(text_system: &WindowTextSystem, text: &str, size: f32, font: Font) -> ShapedLine {
        text_system.shape_line(
            SharedString::from(text.to_string()),
            px(size),
            &[run(text.len(), font)],
            None,
        )
    }

    /// The width of what `range` shows: the sum of its selection's x ranges.
    fn shown_width(line: &ShapedLine, range: Range<usize>) -> f32 {
        line.x_ranges_for_range(range)
            .iter()
            .map(|range| (range.end - range.start).as_f32())
            .sum()
    }

    /// The glyphs of `range`, left to right, each as its x from the
    /// leftmost of them and its glyph id.
    fn shape_of(line: &ShapedLine, range: Range<usize>) -> Vec<(i32, u32)> {
        let mut glyphs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .filter(|glyph| range.contains(&glyph.index))
            .map(|glyph| (glyph.position.x.as_f32(), glyph.id.0))
            .collect::<Vec<_>>();
        glyphs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let left = glyphs[0].0;
        glyphs
            .into_iter()
            .map(|(x, id)| (((x - left) * 100.).round() as i32, id))
            .collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    /// The sign-in page's English heading, as the web draws it with
    /// `tracking-tight`: Inter Black at 42 px, -0.025em. Chrome 158 lays it
    /// out 340.81 px wide without the spacing and 322.95 px with it, its 17
    /// characters 1.05 px closer each.
    #[test]
    fn the_sign_in_heading_is_as_wide_as_chromes() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let text = "Log in or sign up";
        let inter = || Font {
            weight: FontWeight::BLACK,
            ..font("Inter")
        };
        let plain = shape(&text_system, text, 42., inter());
        let tight = shape(&text_system, text, 42., inter().letter_spacing(-0.025));
        let (plain, tight) = (plain.width().as_f32(), tight.width().as_f32());
        eprintln!("heading: {plain} px plain, {tight} px tight (Chrome: 340.81, 322.95)");
        assert!(close(plain - tight, 17. * 1.05), "{plain} - {tight}");
        assert!((plain - 340.81).abs() < 0.5, "{plain}");
        assert!((tight - 322.95).abs() < 0.5, "{tight}");
        Ok(())
    }

    /// A Persian paragraph with a Latin word, shaped right to left inside an
    /// embedding: the word and the spaces are spaced, the Persian letters
    /// (from Vazirmatn, the app's fallback) are not and stay joined as
    /// HarfBuzz placed them.
    #[test]
    fn a_latin_word_in_a_persian_paragraph_is_spaced_and_the_persian_is_not() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let text = "سلام Bisim دنیا";
        let plain = shape(&text_system, text, 20., font("Inter"));
        let spaced = shape(&text_system, text, 20., font("Inter").letter_spacing(0.1));
        // 2 px a gap: "Bisim" and the two spaces.
        assert!(
            close(spaced.width().as_f32() - plain.width().as_f32(), 14.),
            "{:?} {:?}",
            plain.width(),
            spaced.width()
        );
        let bisim = text.find("Bisim").unwrap();
        assert!(close(
            shown_width(&spaced, bisim..bisim + 5),
            shown_width(&plain, bisim..bisim + 5) + 10.
        ));
        // The caret walks the word left to right, each step 2 px longer. Only
        // its stops inside the word: which of a boundary's two stops the
        // caret takes where the word meets the Persian is not this test's.
        for index in bisim + 1..bisim + 4 {
            let step = |line: &ShapedLine| {
                (line.x_for_index(index + 1) - line.x_for_index(index)).as_f32()
            };
            assert!(close(step(&spaced), step(&plain) + 2.), "at {index}");
        }
        // The Persian words keep their shapes and their joins.
        let first = 0.."سلام".len();
        let last = text.find("دنیا").unwrap()..text.len();
        assert_eq!(shape_of(&spaced, first.clone()), shape_of(&plain, first));
        assert_eq!(shape_of(&spaced, last.clone()), shape_of(&plain, last));
        // The paragraph still starts on the right.
        assert_eq!(spaced.x_for_index(0), spaced.width());
        Ok(())
    }

    /// Hebrew is not cursive: every letter is spaced, in a right-to-left
    /// line whose caret stops still map back to their characters.
    #[test]
    fn a_hebrew_line_is_spaced_and_its_caret_stops_map_back() -> Result<()> {
        let text_system = system_text_system()?;
        let segoe = || font("Segoe UI");
        let text = "שלום עולם";
        let plain = shape(&text_system, text, 20., segoe());
        let spaced = shape(&text_system, text, 20., segoe().letter_spacing(0.1));
        assert!(close(
            spaced.width().as_f32() - plain.width().as_f32(),
            9. * 2.
        ));
        assert_eq!(spaced.x_for_index(0), spaced.width());
        let boundaries = text
            .char_indices()
            .map(|(index, _)| index)
            .chain([text.len()])
            .collect::<Vec<_>>();
        for pair in boundaries.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            assert!(
                close(
                    shown_width(&spaced, start..end),
                    shown_width(&plain, start..end) + 2.
                ),
                "character at {start}"
            );
            assert!(spaced.x_for_index(end) < spaced.x_for_index(start));
        }
        for index in boundaries {
            assert_eq!(spaced.closest_index_for_x(spaced.x_for_index(index)), index);
        }
        Ok(())
    }

    /// A right-to-left paragraph with a Latin word, spaced and wrapped: it is
    /// broken into rows in logical order and each row reordered
    /// (`bisim::bidi::wrap_logically`, `bisim::reorder`), from glyphs the
    /// spacing has moved. Rows stay within the width but for a space and its
    /// gap hanging at a row's end, and every caret position maps back.
    #[test]
    fn a_wrapped_spaced_right_to_left_paragraph_maps_every_caret_back() -> Result<()> {
        let text_system = system_text_system()?;
        let segoe = || font("Segoe UI");
        for text in [
            "שלום עולם זהו משפט ארוך עם Bisim בתוכו שנשבר לכמה שורות",
            "سلام این یک پیام است با code و edited در آن که چند ردیف می\u{200c}شود",
        ] {
            let wrap = px(160.);
            let lines = text_system.shape_text(
                SharedString::from(text),
                px(20.),
                &[run(text.len(), segoe().letter_spacing(0.1))],
                Some(wrap),
                None,
            )?;
            let line = &lines[0];
            assert!(!line.wrap_boundaries.is_empty(), "{text}");
            let space = text_system
                .advance(text_system.resolve_font(&segoe()), px(20.), ' ')?
                .width;
            let mut rows = vec![px(0.); line.wrap_boundaries().len() + 1];
            for (row, range) in line.x_ranges_for_range(0..text.len()) {
                rows[row] = rows[row].max(range.end);
            }
            for (ix, width) in rows.iter().enumerate() {
                assert!(
                    *width <= wrap + space + px(2.),
                    "{text}: row {ix} is {width:?}"
                );
            }
            let line_height = px(28.);
            for ix in text.char_indices().map(|(ix, _)| ix).chain([text.len()]) {
                let position = line.position_for_index(ix, line_height).unwrap();
                let back = match line.closest_index_for_position(position, line_height) {
                    Ok(back) | Err(back) => back,
                };
                assert_eq!(
                    line.position_for_index(back, line_height),
                    Some(position),
                    "{text}: {ix} came back as {back}"
                );
            }
        }
        Ok(())
    }

    /// A name isolated in a Persian sentence (FSI ... PDI), put in UAX #9's
    /// order by `bisim::reorder`: its letters and space and the sentence's 3
    /// spaces are spaced; the isolate's controls, the Persian letters and the
    /// "@" (no script of its own, after Persian) are not, as in Chrome 158,
    /// which spaces the same 16; the caret still walks the name left to right.
    #[test]
    fn an_isolated_name_in_a_persian_sentence_is_spaced() -> Result<()> {
        let text_system = system_text_system()?;
        let segoe = || font("Segoe UI");
        let text = "پیام به \u{2068}@Banana Tester\u{2069} رسید";
        let plain = shape(&text_system, text, 20., segoe());
        let spaced = shape(&text_system, text, 20., segoe().letter_spacing(0.1));
        assert!(
            close(spaced.width().as_f32() - plain.width().as_f32(), 16. * 2.),
            "{:?} {:?}",
            plain.width(),
            spaced.width()
        );
        let at = text.find('@').unwrap();
        let name = at..at + "@Banana Tester".len();
        assert!(close(
            shown_width(&spaced, name.clone()),
            shown_width(&plain, name.clone()) + 13. * 2.
        ));
        // Inside the name only, as above.
        let xs = (name.start + 1..name.end)
            .map(|index| spaced.x_for_index(index))
            .collect::<Vec<_>>();
        assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "{xs:?}");
        Ok(())
    }

    /// A line of digits goes through GPUI's own number shaping, which builds
    /// it from single glyphs and pairs: spaced, it gets every gap all the
    /// same, on the first line and on those after.
    #[test]
    fn a_spaced_line_of_digits_gets_its_gaps() -> Result<()> {
        let text_system = system_text_system()?;
        let segoe = || font("Segoe UI");
        for text in ["12:30", "1234", "12:30", "905-123-4567", "0", "12:30"] {
            let plain = shape(&text_system, text, 20., segoe());
            let spaced = shape(&text_system, text, 20., segoe().letter_spacing(0.1));
            assert!(
                close(
                    spaced.width().as_f32() - plain.width().as_f32(),
                    text.len() as f32 * 2.
                ),
                "{text}: {:?} {:?}",
                plain.width(),
                spaced.width()
            );
        }
        Ok(())
    }

    /// A paragraph that fits a width unspaced wraps there once spaced.
    #[test]
    fn spaced_text_wraps_where_its_gaps_take_it() -> Result<()> {
        let text_system = system_text_system()?;
        let segoe = || font("Segoe UI");
        let text = "aaaa bbbb cccc dddd";
        let width = shape(&text_system, text, 20., segoe()).width() + px(10.);
        let rows = |font: Font| -> Result<usize> {
            let lines = text_system.shape_text(
                SharedString::from(text),
                px(20.),
                &[run(text.len(), font)],
                Some(width),
                None,
            )?;
            Ok(lines[0].wrap_boundaries.len() + 1)
        };
        assert_eq!(rows(segoe())?, 1);
        assert!(rows(segoe().letter_spacing(0.25))? >= 2);
        Ok(())
    }

    /// A sized run is spaced in its own ems: inline code at half the size,
    /// 0.1em, is 1 px a character apart in a 20 px line.
    #[test]
    fn a_sized_run_is_spaced_in_its_own_ems() -> Result<()> {
        let text_system = system_text_system()?;
        let line = |code: Font| {
            text_system.shape_line(
                SharedString::from("ab code"),
                px(20.),
                &[run(3, font("Segoe UI")), run(4, code)],
                None,
            )
        };
        let sized = line(font("Consolas").size_adjust(0.5));
        let spaced = line(font("Consolas").size_adjust(0.5).letter_spacing(0.1));
        assert!(close(spaced.width().as_f32() - sized.width().as_f32(), 4.));
        assert!(close(shown_width(&spaced, 0..3), shown_width(&sized, 0..3)));
        Ok(())
    }

    /// Spaced text has its ligatures and contextual alternates off, as in
    /// Chrome: Inter's "->" stays a hyphen and a greater-than sign.
    #[test]
    fn spaced_text_draws_no_contextual_arrow() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let alone =
            |text: &str| shape_of(&shape(&text_system, text, 20., font("Inter")), 0..1)[0].1;
        let (hyphen, greater) = (alone("-"), alone(">"));
        let ids = |font: Font| {
            shape_of(&shape(&text_system, "a -> b", 20., font), 2..4)
                .into_iter()
                .map(|(_, id)| id)
                .collect::<Vec<_>>()
        };
        assert_ne!(ids(font("Inter")), [hyphen, greater], "Inter's calt is on");
        assert_eq!(ids(font("Inter").letter_spacing(0.1)), [hyphen, greater]);
        Ok(())
    }
}
