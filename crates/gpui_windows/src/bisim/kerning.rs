//! Kerning (`kern`) on by default, as in Chrome (`font-kerning: auto` kerns
//! every line on the desktop): `direct_write::apply_font_features` hands
//! DirectWrite the line's features explicitly, and a feature list without
//! `kern` laid Latin text out unkerned, every pair at its plain advances,
//! so an English line ran about 1 % wider than the web's (Create Server's
//! "Tell us more about your server" wrapped to two lines). A font's own
//! `kern` 0 (`FontFeatures`) still turns it off. Tests only: the switch is
//! one line beside `liga`, `clig` and `calt`.

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, FontFeatures, FontWeight, SharedString, TextRun, TextSystem, WindowTextSystem, black,
        font, px,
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

    /// A text system with the app's Inter Regular and Bold; `None` without
    /// the app beside this repository.
    fn app_text_system() -> Result<Option<WindowTextSystem>> {
        let files = ["inter/Inter-Regular.ttf", "inter/Inter-Bold.ttf"];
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

    fn width(text_system: &WindowTextSystem, text: &str, size: f32, font: Font) -> f32 {
        let run = TextRun {
            len: text.len(),
            font,
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        text_system
            .shape_line(SharedString::from(text.to_string()), px(size), &[run], None)
            .width()
            .as_f32()
    }

    fn bold() -> Font {
        Font {
            weight: FontWeight::BOLD,
            ..font("Inter")
        }
    }

    /// How much closer the pair `text` stands than its two letters alone.
    fn kern(text_system: &WindowTextSystem, text: &str, size: f32, font: Font) -> f32 {
        let mut chars = text.chars();
        let (first, second) = (chars.next().unwrap(), chars.next().unwrap());
        width(text_system, text, size, font.clone())
            - width(text_system, &first.to_string(), size, font.clone())
            - width(text_system, &second.to_string(), size, font)
    }

    /// Pairs as Chrome 158 lays them out in the web's Inter (measured over
    /// CDP: a pair's width less its two letters' widths), and Create
    /// Server's English title, 355.23 px wide in Chrome, which fits its
    /// 360 px line only kerned.
    #[test]
    fn latin_pairs_are_kerned_as_chromes() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let regular = || font("Inter");
        for (pair, font, chrome) in [
            ("Te", bold(), -1.875),
            ("Te", regular(), -1.891),
            ("Yo", regular(), -1.844),
            ("rv", regular(), 0.359),
        ] {
            let kerned = kern(&text_system, pair, 24., font);
            assert!(
                (kerned - chrome).abs() < 0.02,
                "{pair}: {kerned}, Chrome {chrome}"
            );
        }
        let title = width(&text_system, "Tell us more about your server", 24., bold());
        assert!((title - 355.23).abs() < 0.5, "the title: {title}");
        // The subtitle's first line in Chrome, 357.86 px in its 358 px box.
        let line = "Is your new server for just a few friends or a larger";
        let sub = width(&text_system, line, 15., regular());
        assert!(
            (sub - 357.86).abs() < 0.1,
            "the subtitle's first line: {sub}"
        );
        Ok(())
    }

    /// A font that turns `kern` off keeps the plain advances.
    #[test]
    fn kern_zero_turns_it_off() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let off = Font {
            features: FontFeatures(Arc::new(vec![("kern".into(), 0)])),
            ..bold()
        };
        let te = kern(&text_system, "Te", 24., off);
        assert!(te.abs() < 0.01, "Te: {te}");
        Ok(())
    }
}
