//! Where an underline runs (`gpui::underline_y_offset`): 1 px under the
//! baseline, where Chrome draws `text-underline-position: auto` for an
//! underline up to 2 px thick (the baseline and half the stroke, at least
//! 1 px; measured in Chrome 158 for Inter and Vazirmatn at 14, 24 and 32 px,
//! the source of the constant, not compared here). Upstream put it 0.618 of
//! the line's descent under the baseline, and Vazirmatn's descent is deep
//! (1100 of 2048 units): a Persian link's underline ran about 4 px under the
//! baseline, below its descenders, where the web's runs through them.
//!
//! What the test asserts: on lines DirectWrite shapes in the app's fonts, the
//! offset is 1 px more than the baseline worked out from the line's ascent
//! and descent as `underline_y_offset` works it out, so upstream's share of
//! the descent cannot come back with a merge; and the Persian line's descent
//! (in the Persian interface's family, which stands on Vazirmatn's metrics,
//! `bisim::strut`) is over 5 px, the depth that made upstream's wrong.
//! `paint_line` draws the underline 1 px under each row's baseline as
//! `gpui::bisim::baseline` places it (2026-12-12), tested there. It reads
//! neither where `paint_line` puts the glyphs nor Chrome's pixels. Tests
//! only.

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        SharedString, TextRun, TextSystem, WindowTextSystem, black, font, px, underline_y_offset,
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

    /// The app's Vazirmatn and Inter, loaded as the app loads them.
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

    /// The sign-in page's "Forgot your password?" in Persian and in English,
    /// 14 px text on a 20 px line: the underline 1 px under the baseline
    /// worked out from the line's ascent and descent (not one of upstream's
    /// shares of the descent), and the Persian line's descent deep enough
    /// that such a share would have put it under its descenders.
    #[test]
    fn an_underline_runs_one_pixel_under_the_baseline() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let line_height = px(20.);
        for (text, family) in [
            ("رمز عبور را فراموش کرده‌اید؟", "Inter +rtl-neutrals"),
            ("Forgot your password?", "Inter"),
        ] {
            let run = TextRun {
                len: text.len(),
                font: font(family),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = text_system.shape_line(SharedString::from(text), px(14.), &[run], None);
            let (ascent, descent) = (line.ascent, line.descent);
            let baseline = (line_height - ascent - descent) / 2. + ascent;
            let underline = underline_y_offset(line_height, ascent, descent);
            assert_eq!(underline - baseline, px(1.), "{text}");
            if text.starts_with('ر') {
                assert!(descent > px(5.), "Vazirmatn's descent: {descent:?}");
            }
        }
        Ok(())
    }
}
