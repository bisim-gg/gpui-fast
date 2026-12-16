//! Bisim's changes to the Windows platform: the fonts an app loads come
//! before the system's for a character a font lacks (`app_fonts`), the glass
//! material is drawn on Direct3D 11 (`glass`), right-to-left runs are placed
//! as HarfBuzz places them (`shape`), and the right-to-left text of
//! `gpui::bisim::bidi` is checked against DirectWrite itself, the shaping and
//! wrapping run on the real shaper. A change of the lines a wheel notch
//! scrolls is read when Windows announces it (`wheel_settings`). While the
//! performance monitor is on, each frame is timed on the GPU by kind of work
//! and the renderer's GPU memory counted (`monitor`). A key-down names its
//! physical key where its keystroke does not tell it apart, the number
//! pad's keys among them (`keys`, for `gpui::bisim_keys`). The pointer
//! leaving a window is sent as `MouseExited` (`pointer`, for
//! `gpui::bisim_pointer`). Letter spacing is checked against DirectWrite
//! (`letter_spacing`, tests only). A toast takes the picture and the staying
//! an app gave it (`toast`, for `gpui::bisim_toast`). A family marked
//! ` +rtl-neutrals` draws the spaces and punctuation of its right-to-left
//! text in that text's font (`neutrals`). A picture's tile in the atlas has
//! a gutter repeating its edge (`atlas_gutter`). A line stands on its runs'
//! own fonts' ascent and descent, never a fallback's, a marked family's on
//! its Persian fallback's, as Chrome's on its inline boxes' (`strut`).
//! Kerning (`kerning`) and the underline's place (`underline`) are checked
//! against Chrome's (tests only).
//! Everything Bisim changes in gpui-fast is listed in `docs/bisim.md`.

pub(crate) mod app_fonts;
pub(crate) mod clipboard;
pub(crate) mod atlas_gutter;
#[cfg(test)]
mod chips;
#[cfg(test)]
mod text_effect;
pub(crate) mod glass;
#[cfg(test)]
mod kerning;
pub(crate) mod keys;
#[cfg(test)]
mod letter_spacing;
pub(crate) mod monitor;
pub(crate) mod neutrals;
pub(crate) mod pointer;
pub(crate) mod run_size;
pub(crate) mod shape;
pub(crate) mod strut;
pub(crate) mod toast;
#[cfg(test)]
mod underline;
pub(crate) mod wheel_settings;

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

    /// The characters of `text` in the order a line shows them, left to
    /// right: one per cluster, in the order of its first glyph.
    fn shown(line: &ShapedLine, text: &str) -> String {
        let mut indices = visual(line)
            .into_iter()
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        indices.dedup();
        indices
            .into_iter()
            .map(|index| text[index..].chars().next().unwrap())
            .collect()
    }

    /// Bisim's web app isolates a name or a channel in a Persian sentence
    /// (FSI ... PDI), which DirectWrite does not implement: `#general` came
    /// out as `general#`.
    #[test]
    fn an_isolated_name_keeps_its_mark_in_front_in_a_persian_paragraph() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "پیام به \u{2068}#general\u{2069}";
        let line = shape(&text_system, text);
        let order = shown(&line, text);
        assert!(order.starts_with("#general"), "{order:?}");
        assert!(
            order.ends_with('پ'),
            "the paragraph reads from the right: {order:?}"
        );
        let hash = text.find('#').unwrap();
        // The caret after "#" is on its right, and at the end of the text,
        // past the PDI, on the left where the paragraph ends.
        assert!(px(0.) < line.x_for_index(hash + 1));
        assert!(line.x_for_index(hash + 1) < line.x_for_index(hash + 2));
        assert_eq!(line.x_for_index(text.len()), px(0.), "it ends on the left");
        assert_eq!(line.index_for_x(px(1.)), Some(hash), "a click on the \"#\"");

        let text = "سلام \u{2068}@Banana Tester\u{2069}!";
        let order = shown(&shape(&text_system, text), text);
        assert!(order.starts_with("!@Banana Tester"), "{order:?}");

        // Each isolate initiator, and one isolating Persian in English.
        for (text, expected) in [
            ("پیام به \u{2066}#general\u{2069}", "#general"),
            ("پیام به \u{2067}#general\u{2069}", "general#"),
            // A Persian name reads from its right, its "@" first.
            ("Hi \u{2068}@سارا\u{2069}!", "Hi اراس@!"),
        ] {
            let order = shown(&shape(&text_system, text), text);
            assert!(order.starts_with(expected), "{text:?}: {order:?}");
        }
        Ok(())
    }

    /// Two isolated names in one Persian sentence: each keeps its mark in
    /// front, and the caret walks each name left to right.
    #[test]
    fn two_isolated_names_map_the_caret_inside_each() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "پیام به \u{2068}#general\u{2069} از \u{2068}@Banana Tester\u{2069} رسید";
        let line = shape(&text_system, text);
        let order = shown(&line, text);
        assert!(order.contains("#general"), "{order:?}");
        assert!(order.contains("@Banana Tester"), "{order:?}");
        assert!(
            order.find("@Banana Tester") < order.find("#general"),
            "the later name is further left: {order:?}"
        );
        for name in ["#general", "@Banana Tester"] {
            let start = text.find(name).unwrap();
            let xs = (start..=start + name.len())
                .map(|index| line.x_for_index(index))
                .collect::<Vec<_>>();
            assert!(
                xs.windows(2).skip(1).all(|pair| pair[0] < pair[1]),
                "{name}: {xs:?}"
            );
            assert_eq!(
                line.index_for_x(line.x_for_index(start + 1) - px(1.)),
                Some(start),
                "a click on the mark of {name}"
            );
        }
        Ok(())
    }

    /// A word put back in order keeps its glyphs where the shaper spaced
    /// them, a ZWNJ included: DirectWrite places the ZWNJ of "تب‌ها" inside
    /// the "ب", and taking that offset for the ZWNJ's own width opened a gap
    /// after the "ب" and closed the space before it.
    #[test]
    fn a_word_moved_by_a_tab_keeps_its_spacing() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let word = "و تب\u{200c}ها";
        let spacing = |text: &str| {
            let line = shape(&text_system, text);
            let start = text.find(word).unwrap();
            let mut glyphs = line
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .filter(|glyph| {
                    glyph.index >= start && !text[glyph.index..].starts_with('\u{200c}')
                })
                .map(|glyph| (glyph.position.x, glyph.id))
                .collect::<Vec<_>>();
            glyphs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let left = glyphs[0].0;
            glyphs
                .into_iter()
                .map(|(x, id)| ((x - left).as_f32().round() as i32, id))
                .collect::<Vec<_>>()
        };
        assert_eq!(spacing(&format!("سلام\t{word}")), spacing(word));
        Ok(())
    }

    /// A Persian paragraph with an isolated name, wrapped at every width
    /// from one that breaks inside the name to one that fits it whole: the
    /// rows read from the top down, and wherever the "@" and the "B" share a
    /// row, the "@" is in front of the name.
    #[test]
    fn a_wrapped_paragraph_keeps_an_isolated_name_in_order() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "این پیام از \u{2068}@Banana Tester\u{2069} برای شما آمد";
        let at = text.find('@').unwrap();
        let tester = text.find("Tester").unwrap();
        let mut broke_inside_the_name = false;
        for width in (40..=260).step_by(10) {
            let lines = text_system.shape_text(
                SharedString::new(text),
                px(16.),
                &[run(text)],
                Some(px(width as f32)),
                None,
            )?;
            let line = &lines[0];
            let layout = &line.unwrapped_layout;
            let mut rows: Vec<Vec<(f32, usize)>> = vec![Vec::new()];
            let mut boundaries = line.wrap_boundaries.iter().peekable();
            for (run_ix, run) in layout.runs.iter().enumerate() {
                for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                    if boundaries.peek().is_some_and(|boundary| {
                        boundary.run_ix == run_ix && boundary.glyph_ix == glyph_ix
                    }) {
                        boundaries.next();
                        rows.push(Vec::new());
                    }
                    rows.last_mut()
                        .unwrap()
                        .push((glyph.position.x.as_f32(), glyph.index));
                }
            }
            for pair in rows.windows(2) {
                let above = pair[0].iter().map(|(_, index)| *index).max().unwrap();
                let below = pair[1].iter().map(|(_, index)| *index).min().unwrap();
                assert!(above < below, "width {width}: rows out of order");
            }
            for row in &mut rows {
                row.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let shown = row.iter().map(|(_, index)| *index).collect::<Vec<_>>();
                if let Some(ix) = shown.iter().position(|index| *index == at) {
                    assert_eq!(
                        shown.get(ix + 1),
                        Some(&(at + 1)),
                        "width {width}: {shown:?}"
                    );
                    broke_inside_the_name |= !shown.contains(&tester);
                }
            }
        }
        assert!(broke_inside_the_name, "no width broke the name in two");
        Ok(())
    }

    /// What an isolate does that an embedding does not: from outside it is a
    /// neutral, so a number after it stays in the sentence around it rather
    /// than joining the name.
    #[test]
    fn a_number_after_an_isolated_name_stays_out_of_it() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "پیام \u{2068}Bisim\u{2069} 2";
        let order = shown(&shape(&text_system, text), text);
        assert!(order.starts_with("2 Bisim"), "{order:?}");
        Ok(())
    }

    /// A tab is reset to the paragraph's level (UAX #9 L1): in a Persian
    /// line it stays part of the right-to-left flow instead of splitting the
    /// line into pieces read left to right.
    #[test]
    fn a_tab_keeps_a_persian_line_right_to_left() -> Result<()> {
        let (_, text_system) = text_systems()?;
        for (text, expected) in [("سلام\tدنیا", "ایند\tمالس"), ("یک\tدو\tسه", "هس\tود\tکی")]
        {
            let line = shape(&text_system, text);
            assert_eq!(shown(&line, text), expected, "{text:?}");
            assert_eq!(line.x_for_index(0), line.width(), "{text:?}");
        }
        Ok(())
    }

    /// A background changes no glyph (`bisim::decorations::splits_font_run`):
    /// text with a background behind part of it, as a selection paints it,
    /// is shaped exactly as the same text without one, its Persian letters
    /// joined across the background's edges. Shaping the two sides apart
    /// gave «س» its isolated form in «سرور» and moved every glyph after it.
    #[test]
    fn a_background_does_not_reshape_the_text_under_it() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let shaped = |text: &str, background: Option<std::ops::Range<usize>>| {
            let mut runs = Vec::new();
            let mut at = 0;
            if let Some(range) = background {
                for (end, color) in [
                    (range.start, None),
                    (range.end, Some(gpui::red())),
                    (text.len(), None),
                ] {
                    if end > at {
                        runs.push(TextRun {
                            len: end - at,
                            background_color: color,
                            ..run(text)
                        });
                    }
                    at = end;
                }
            } else {
                runs.push(run(text));
            }
            let lines = text_system
                .shape_text(SharedString::new(text), px(16.), &runs, Some(px(600.)), None)
                .unwrap();
            let line = lines.into_iter().next().unwrap();
            let glyphs = line
                .unwrapped_layout
                .runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .map(|glyph| (glyph.index, glyph.id.0, glyph.position.x))
                .collect::<Vec<_>>();
            glyphs
        };
        let text = "سرور RedLine RP";
        let plain = shaped(text, None);
        for range in [2..6, 0..2, 4..19, 2..12, 9..11, 8..10] {
            let cut = shaped(text, Some(range.clone()));
            assert_eq!(cut, plain, "a background behind {:?}", &text[range]);
        }
        Ok(())
    }

    /// The character under a point is the one whose glyph covers it, and a
    /// character's range is its glyph's width, on real glyphs: the zero
    /// width non-joiner in «کانال‌های» has a glyph at the x of the «ل» beside
    /// it, and both digits of a number in Persian text have the same two run
    /// boundaries on their outer edges (the "5" of «25» was taken for the
    /// "2", and highlighting the "5" painted nothing).
    #[test]
    fn the_character_under_a_point_is_the_glyph_that_covers_it() -> Result<()> {
        let (_, text_system) = text_systems()?;
        let text = "کانال\u{200c}های 25 تا";
        let line = shape(&text_system, text);
        let glyphs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .collect::<Vec<_>>();
        // A glyph's span: from its x to the next x on its right.
        let span = |index: usize| {
            let x = glyphs
                .iter()
                .find(|glyph| glyph.index == index)
                .unwrap()
                .position
                .x;
            let right = glyphs
                .iter()
                .map(|glyph| glyph.position.x)
                .filter(|other| *other > x)
                .fold(line.width, |a, b| a.min(b));
            x..right
        };
        let lam = text.find('ل').unwrap();
        let (two, five) = (text.find('2').unwrap(), text.find('5').unwrap());
        for (index, len) in [(lam, 2), (two, 1), (five, 1)] {
            let shown = &text[index..index + len];
            let x = span(index);
            assert_eq!(
                line.index_for_x((x.start + x.end) / 2.),
                Some(index),
                "under the middle of {shown:?}"
            );
            assert_eq!(
                line.x_ranges_for_range(index..index + len).as_slice(),
                [x.clone()],
                "the range of {shown:?}"
            );
        }
        Ok(())
    }
}
