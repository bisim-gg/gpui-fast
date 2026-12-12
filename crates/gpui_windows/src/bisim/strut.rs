//! Which font's ascent and descent a line stands on (2026-12-12): its runs'
//! own fonts', as Chrome's, never a fallback's.
//!
//! A line's baseline is placed by an ascent and a descent
//! (`gpui::LineLayout`, `bisim::baseline` in gpui). Upstream took them from
//! DirectWrite's line metrics, which follow the fonts the line's glyphs come
//! from: a Latin line stood on Inter's, a Persian one on its fallback
//! Vazirmatn's, deeper, so in one interface a Persian label stood about
//! 2 px higher than a Latin one beside it. Chrome places every line of a
//! block with a set line height on the block's first available font
//! (LayoutNG's strut: `InlineBoxState::ComputeTextMetrics` reads the primary
//! font; fonts reached by fallback count only under `line-height: normal`,
//! which GPUI has no counterpart of), so a line's own letters never move
//! it. Measured in Chrome 158 (`gpui::bisim::baseline`'s rows): "H سلام H"
//! in a block naming Inter first stands exactly where "HHH" does, at 100,
//! 125 and 150 %.
//!
//! [`metrics`] takes each run's own font (its face, for a sized or chip
//! variant) at the run's size, never a fallback, and the line stands on the
//! one whose ascent less its descent is the most: in Chrome every inline box
//! of a line puts its glyphs half its leading below the line's top, and the
//! box that puts its baseline lowest sets the line's baseline. In a line of
//! one family that is that family; a run in a font with a deeper ascent (an
//! Inter word in a Vazirmatn line) moves it as Chrome's span would, and a
//! smaller or shallower one (code in Consolas, a run sized down) does not. A
//! run holding only U+FFFC or U+FFFD, the places Bisim's app keeps for its
//! pictures (in its Bisim Inline font), and invisible controls is not text
//! and counts only on a line of nothing else. A font marked `+rtl-neutrals` (`bisim::neutrals`) stands
//! for the interface of a right-to-left page, whose web counterpart names its
//! Persian font first: its runs stand on the family its Arabic letters fall
//! back to (Vazirmatn for Bisim's Inter), so a Latin label in the Persian
//! interface stands where the web's does, not on Inter's metrics 2 to 3 px
//! lower. A run larger than the line still raises it
//! (`bisim::run_size::grown_metrics`).

use gpui::{FontId, FontRun, Pixels};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_METRICS, DWRITE_FONT_METRICS1, DWRITE_FONT_STRETCH_NORMAL, IDWriteFontCollection1,
    IDWriteFontFace3,
};
use windows::core::{BOOL, HSTRING};

use crate::direct_write::DirectWriteState;

/// A font's ascent and descent in ems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ems {
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
}

/// The ascent and descent a line of `text` in `runs` stands on, at
/// `font_size`.
pub(crate) fn metrics(
    state: &DirectWriteState,
    text: &str,
    runs: &[FontRun],
    font_size: Pixels,
) -> (Pixels, Pixels) {
    // The deepest of the runs holding text, and of all of them.
    let mut deepest_text: Option<(Pixels, Pixels)> = None;
    let mut deepest: Option<(Pixels, Pixels)> = None;
    let deeper = |than: Option<(Pixels, Pixels)>, (ascent, descent): (Pixels, Pixels)| {
        than.is_none_or(|(a, d)| ascent - descent > a - d)
    };
    let mut start = 0;
    for run in runs {
        let end = (start + run.len).min(text.len());
        let holds_text = text
            .get(start..end)
            .is_some_and(|run_text| run_text.chars().any(|c| !is_not_text(c)));
        start = end;
        let face = crate::bisim::run_size::face(run.font_id);
        let ems = state
            .bisim_neutrals
            .strut(face)
            .unwrap_or_else(|| face_ems(&state.fonts[face.0].font_face));
        let size = crate::bisim::run_size::size(run.font_id, font_size);
        let metrics = (size * ems.ascent, size * ems.descent);
        if deeper(deepest, metrics) {
            deepest = Some(metrics);
        }
        if holds_text && deeper(deepest_text, metrics) {
            deepest_text = Some(metrics);
        }
    }
    deepest_text.or(deepest).unwrap_or_default()
}

/// A character that is not text for the line's metrics: U+FFFC, and U+FFFD,
/// which Bisim's app shapes as a larger place for a picture, and the
/// invisible controls a line is shaped with (the embedding the fork wraps a
/// right-to-left paragraph in, `gpui::bisim::bidi`, joiners and marks).
fn is_not_text(c: char) -> bool {
    matches!(
        c,
        '\u{FFFC}'
            | '\u{FFFD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// A face's ascent and descent as DirectWrite reports them (the OS/2 typo
/// metrics for a font that sets USE_TYPO_METRICS, as Chrome reads them).
pub(crate) fn face_ems(face: &IDWriteFontFace3) -> Ems {
    let mut metrics = DWRITE_FONT_METRICS1::default();
    unsafe { face.GetMetrics(&mut metrics) };
    let units = metrics.Base.designUnitsPerEm.max(1) as f32;
    Ems {
        ascent: metrics.Base.ascent as f32 / units,
        descent: metrics.Base.descent as f32 / units,
    }
}

/// The ascent and descent of `family` in `collection`, in the weight and
/// style of the font `like`: what a marked font's lines stand on.
pub(crate) fn family_ems(
    collection: &IDWriteFontCollection1,
    family: &HSTRING,
    like: &IDWriteFontFace3,
) -> Option<Ems> {
    unsafe {
        let mut index = 0u32;
        let mut exists = BOOL(0);
        collection
            .FindFamilyName(family, &mut index, &mut exists)
            .ok()?;
        if !exists.as_bool() {
            return None;
        }
        let font = collection
            .GetFontFamily(index)
            .ok()?
            .GetFirstMatchingFont(
                like.GetWeight(),
                DWRITE_FONT_STRETCH_NORMAL,
                like.GetStyle(),
            )
            .ok()?;
        let mut metrics = DWRITE_FONT_METRICS::default();
        font.GetMetrics(&mut metrics);
        let units = metrics.designUnitsPerEm.max(1) as f32;
        Some(Ems {
            ascent: metrics.ascent as f32 / units,
            descent: metrics.descent as f32 / units,
        })
    }
}

/// Notes what a marked font's lines stand on, once its neutrals' family is
/// known (`neutrals::note`).
pub(crate) fn note(state: &mut DirectWriteState, font_id: FontId) {
    let Some((family, collection)) = state.bisim_neutrals.family(font_id) else {
        return;
    };
    if let Some(ems) = family_ems(&collection, &family, &state.fonts[font_id.0].font_face) {
        state.bisim_neutrals.set_strut(font_id, ems);
    }
}

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{SharedString, TextRun, TextSystem, WindowTextSystem, black, font, px};
    use std::{borrow::Cow, path::PathBuf, sync::Arc};

    /// A font file of Bisim's app, beside this repository (or
    /// `BISIM_FONTS_DIR`).
    fn app_font(path: &str) -> Option<Vec<u8>> {
        let dir = std::env::var_os("BISIM_FONTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../../../desktop-native/crates/app/assets/fonts"));
        std::fs::read(dir.join(path)).ok()
    }

    /// The app's Vazirmatn and Inter, loaded in the app's order.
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

    fn metrics(text_system: &WindowTextSystem, family: &str, text: &str) -> (f32, f32) {
        metrics_of_runs(text_system, &[(text, family)])
    }

    /// The ascent and descent in ems of a 16 px line of `pieces`, each its
    /// text and family.
    fn metrics_of_runs(text_system: &WindowTextSystem, pieces: &[(&str, &str)]) -> (f32, f32) {
        let runs: Vec<TextRun> = pieces
            .iter()
            .map(|(text, family)| TextRun {
                len: text.len(),
                font: font(family.to_string()),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
        let text: String = pieces.iter().map(|(text, _)| *text).collect();
        let line = text_system.shape_line(SharedString::from(text), px(16.), &runs, None);
        (line.ascent.as_f32() / 16., line.descent.as_f32() / 16.)
    }

    /// DirectWrite reports the app's fonts' typo metrics, the ones Chrome
    /// placed the measured rows with: Inter 1984 and 494, Vazirmatn 2100
    /// and 1100 (of 2048; its win metrics, 2200 and 1300, are not used).
    #[test]
    fn directwrite_reports_the_typo_metrics_chrome_uses() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        assert_eq!(
            metrics(&text_system, "Inter", "HHH"),
            (1984. / 2048., 494. / 2048.)
        );
        assert_eq!(
            metrics(&text_system, "Vazirmatn", "HHH"),
            (2100. / 2048., 1100. / 2048.)
        );
        Ok(())
    }

    /// A line stands on its own font, whatever its glyphs fall back to:
    /// Persian in Inter's line keeps Inter's metrics (upstream took the
    /// fallback Vazirmatn's), and a marked Inter line stands on Vazirmatn's
    /// even with no Persian letter in it, as the web's Persian page does.
    #[test]
    fn a_line_stands_on_its_own_font() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let inter = (1984. / 2048., 494. / 2048.);
        let vazirmatn = (2100. / 2048., 1100. / 2048.);
        assert_eq!(metrics(&text_system, "Inter", "H سلام H"), inter);
        assert_eq!(metrics(&text_system, "Inter", "سلام"), inter);
        assert_eq!(
            metrics(&text_system, "Inter +rtl-neutrals", "HHH"),
            vazirmatn
        );
        assert_eq!(
            metrics(&text_system, "Inter +rtl-neutrals", "سلام دنیا"),
            vazirmatn
        );
        assert_eq!(
            metrics(&text_system, "Inter +rtl-neutrals", "12:30"),
            vazirmatn
        );
        Ok(())
    }

    /// A line of several runs stands on the run that puts its baseline
    /// lowest, as Chrome's inline boxes: an Inter word in a Persian line
    /// moves it to Inter's, and a picture's place (U+FFFC) does not count
    /// beside text, only on a line of nothing else.
    #[test]
    fn a_line_of_runs_stands_on_its_deepest_text_run() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let inter = (1984. / 2048., 494. / 2048.);
        let vazirmatn = (2100. / 2048., 1100. / 2048.);
        let marked = "Inter +rtl-neutrals";
        let runs = [("سلام ", marked), ("Inter", "Inter")];
        assert_eq!(metrics_of_runs(&text_system, &runs), inter);
        let runs = [("\u{FFFC}", "Inter"), (" سلام", marked)];
        assert_eq!(metrics_of_runs(&text_system, &runs), vazirmatn);
        let runs = [("\u{FFFC}", "Vazirmatn"), (" hello", "Inter")];
        assert_eq!(metrics_of_runs(&text_system, &runs), inter);
        let runs = [("\u{FFFC}\u{FFFD}", "Vazirmatn")];
        assert_eq!(metrics_of_runs(&text_system, &runs), vazirmatn);
        Ok(())
    }
}
