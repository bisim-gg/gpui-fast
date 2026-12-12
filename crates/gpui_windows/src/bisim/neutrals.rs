//! Spaces and punctuation in right-to-left text drawn in the font its letters
//! come from, for a family that asks (opt-in).
//!
//! DirectWrite draws a character in the chosen font whenever that font has a
//! glyph for it, and only the rest in a fallback font. An app that names a
//! Latin font for its interface and gets Persian from a fallback
//! (`app_fonts`) has the letters of a Persian sentence in the fallback and
//! its spaces, full stops, guillemets and ellipses in the Latin font. A
//! browser does the same, but a Persian page names its Persian font first,
//! so there everything in the sentence is the Persian font's. Bisim's web
//! draws its Persian interface in Vazirmatn; the native app keeps Latin
//! letters in Inter and Persian in Vazirmatn, and Inter's space and
//! punctuation are wider than Vazirmatn's (a space 3.94 px against 3.77 at
//! 14 px), so a Persian line ran 0.5 to 1 % wider than the web's and wrapped
//! a word earlier.
//!
//! A family named with [`MARK`] after it (`"Inter +rtl-neutrals"`) is that
//! family, and in a line laid out in it each run of spaces and punctuation
//! with right-to-left letters on either side (Arabic script: Persian, Arabic,
//! Urdu) is drawn in the family the font's fallback draws those letters in.
//! Latin text, digits, and spaces between Latin words keep the font. The mark
//! is part of the font's identity, so the line layout cache tells the two
//! apart, and an app turns it on and off per element with `.font_family(..)`
//! as it sets any family: Bisim's app names it for its Persian interface and
//! for What's New's Persian entries.

use anyhow::Result;
use collections::FxHashMap;
use gpui::{Font, FontId, FontRun};
use windows::{
    Win32::Graphics::DirectWrite::{DWRITE_TEXT_RANGE, IDWriteFontCollection1, IDWriteTextLayout},
    core::HSTRING,
};

use crate::direct_write::DirectWriteState;

/// What follows a family's name to ask for its right-to-left text's spaces
/// and punctuation in that text's font.
pub(crate) const MARK: &str = " +rtl-neutrals";

/// The family a marked font's spaces and punctuation are drawn in, by the
/// font's id, and the ascent and descent its lines stand on, that family's
/// (`bisim::strut`).
#[derive(Default)]
pub(crate) struct NeutralFonts(
    FxHashMap<FontId, (HSTRING, IDWriteFontCollection1)>,
    FxHashMap<FontId, crate::bisim::strut::Ems>,
);

impl NeutralFonts {
    /// The family a marked font's neutrals are drawn in.
    pub(crate) fn family(&self, font_id: FontId) -> Option<(HSTRING, IDWriteFontCollection1)> {
        self.0.get(&font_id).cloned()
    }

    /// What a marked font's lines stand on, when it is marked.
    pub(crate) fn strut(&self, font_id: FontId) -> Option<crate::bisim::strut::Ems> {
        self.1.get(&font_id).copied()
    }

    pub(crate) fn set_strut(&mut self, font_id: FontId, ems: crate::bisim::strut::Ems) {
        self.1.insert(font_id, ems);
    }
}

/// `font` without the mark, when its family carries it.
pub(crate) fn unmarked(font: &Font) -> Option<Font> {
    let family = font.family.strip_suffix(MARK)?;
    Some(Font {
        family: family.to_string().into(),
        ..font.clone()
    })
}

/// Notes the family a marked font's spaces and punctuation are drawn in:
/// the one its fallback draws an Arabic letter in, unless the font has
/// Arabic letters itself (its spaces are theirs already).
pub(crate) fn note(state: &mut DirectWriteState, font_id: FontId, unmarked: &Font) {
    if state
        .glyph_for_char(font_id, ALEF)
        .is_some_and(|glyph| glyph.0 != 0)
    {
        return;
    }
    match crate::bisim::app_fonts::family_for(unmarked, state, ALEF) {
        Ok(Some(family)) => {
            state.bisim_neutrals.0.insert(font_id, family);
            crate::bisim::strut::note(state, font_id);
        }
        Ok(None) => {}
        Err(error) => log::warn!(
            "the family of {:?}'s spaces in Persian: {error:#}",
            unmarked.family
        ),
    }
}

const ALEF: char = '\u{627}';

/// Draws each run of spaces and punctuation next to right-to-left letters in
/// a marked run's family for them. `runs` are the line's, `face` turns a
/// run's id into its face's (`run_size::face`).
pub(crate) fn apply(
    fonts: &NeutralFonts,
    layout: &IDWriteTextLayout,
    text: &str,
    runs: &[FontRun],
    face: impl Fn(FontId) -> FontId,
) -> Result<()> {
    if fonts.0.is_empty() || !text.chars().any(is_arabic) {
        return Ok(());
    }
    // Each marked run's family, by the run's byte range.
    let mut marked = Vec::new();
    let mut start = 0;
    for run in runs {
        if let Some(family) = fonts.0.get(&face(run.font_id)) {
            marked.push((start..start + run.len, family));
        }
        start += run.len;
    }
    if marked.is_empty() {
        return Ok(());
    }
    for range in ranges(text) {
        for (run, (name, collection)) in &marked {
            let start = range.start.max(run.start);
            let end = range.end.min(run.end);
            if start >= end {
                continue;
            }
            let range = DWRITE_TEXT_RANGE {
                startPosition: utf16_len(&text[..start]),
                length: utf16_len(&text[start..end]),
            };
            unsafe {
                layout.SetFontCollection(collection, range)?;
                layout.SetFontFamilyName(name, range)?;
            }
        }
    }
    Ok(())
}

fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    /// A space or punctuation: drawn in the letters' font beside them.
    Neutral,
    /// Takes no room and is neither (a bidi control): looked through.
    Through,
    /// A letter of Arabic script.
    Arabic,
    /// Anything else: Latin letters, digits, symbols, pictures.
    Other,
}

fn class(character: char) -> Class {
    match character {
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {
            Class::Through
        }
        ' ' | '\u{A0}' | '\u{202F}' | '\u{200C}' | '\u{200D}' => Class::Neutral,
        '!'..='/' | ':'..='@' | '['..='`' | '{'..='~' => Class::Neutral,
        '\u{AB}' | '\u{BB}' | '\u{A1}' | '\u{BF}' | '\u{B7}' => Class::Neutral,
        '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' => Class::Neutral,
        character if is_arabic(character) => Class::Arabic,
        _ => Class::Other,
    }
}

/// Whether `character` is of Arabic script (its letters, marks and digits).
fn is_arabic(character: char) -> bool {
    matches!(
        character,
        '\u{600}'..='\u{6FF}'
            | '\u{750}'..='\u{77F}'
            | '\u{870}'..='\u{8FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

/// The byte ranges of `text`'s runs of spaces and punctuation with an Arabic
/// letter on either side (bidi controls looked through), each without the
/// controls at its ends.
fn ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<(usize, char, Class)> = text
        .char_indices()
        .map(|(index, character)| (index, character, class(character)))
        .collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].2 != Class::Neutral {
            i += 1;
            continue;
        }
        // A run of neutrals, the controls among them included.
        let mut j = i;
        while j < chars.len() && matches!(chars[j].2, Class::Neutral | Class::Through) {
            j += 1;
        }
        let left = chars[..i]
            .iter()
            .rev()
            .find(|c| c.2 != Class::Through)
            .map(|c| c.2);
        let right = chars[j..]
            .iter()
            .find(|c| c.2 != Class::Through)
            .map(|c| c.2);
        if left == Some(Class::Arabic) || right == Some(Class::Arabic) {
            // Each stretch of neutrals between the controls.
            let mut k = i;
            while k < j {
                if chars[k].2 != Class::Neutral {
                    k += 1;
                    continue;
                }
                let start = chars[k].0;
                while k < j && chars[k].2 == Class::Neutral {
                    k += 1;
                }
                let end = chars.get(k).map_or(text.len(), |c| c.0);
                found.push(start..end);
            }
        }
        i = j;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::ranges;
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{
        Font, ShapedLine, SharedString, TextRun, TextSystem, WindowTextSystem, black, font, px,
    };
    use std::{borrow::Cow, path::PathBuf, sync::Arc};

    fn fonts_dir() -> PathBuf {
        std::env::var_os("BISIM_FONTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../../../desktop-native/crates/app/assets/fonts"))
    }

    /// The app's Vazirmatn and Inter, loaded as the app loads them (Vazirmatn
    /// first); `None` without the app beside this repository.
    fn app_text_system() -> Result<Option<WindowTextSystem>> {
        let files = ["vazirmatn/Vazirmatn-Regular.ttf", "inter/Inter-Regular.ttf"];
        let Some(fonts) = files
            .iter()
            .map(|path| std::fs::read(fonts_dir().join(path)).ok().map(Cow::Owned))
            .collect::<Option<Vec<_>>>()
        else {
            eprintln!("skipped: Bisim's app fonts not found");
            return Ok(None);
        };
        let text_system = TextSystem::new(Arc::new(DirectWriteTextSystem::new()?));
        text_system.add_fonts(fonts)?;
        Ok(Some(WindowTextSystem::new(Arc::new(text_system))))
    }

    fn marked() -> Font {
        font(format!("Inter{}", super::MARK))
    }

    fn shape(text_system: &WindowTextSystem, text: &str, size: f32, font: Font) -> ShapedLine {
        let run = TextRun {
            len: text.len(),
            font,
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        text_system.shape_line(SharedString::from(text.to_string()), px(size), &[run], None)
    }

    /// What's New's line at 14 px, as Chrome 158 lays it out in the web's
    /// Vazirmatn: 279.88 px (and 281.36 px with Inter named first, as the
    /// app did). Its six spaces and its full stop in Inter made it 1.5 px
    /// wider.
    const WHATS_NEW: &str = "حالا می\u{200C}توانید عکس خودتان را پس\u{200C}زمینهٔ ویدیو کنید.";

    #[test]
    fn a_persian_line_is_as_wide_as_chromes() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let plain = shape(&text_system, WHATS_NEW, 14., font("Inter"))
            .width()
            .as_f32();
        let neutral = shape(&text_system, WHATS_NEW, 14., marked())
            .width()
            .as_f32();
        assert!((neutral - 279.88).abs() < 0.1, "{neutral}");
        assert!((plain - 281.36).abs() < 0.1, "{plain}");
        for (text, chrome) in [("در حال اتصال…", 82.58), ("در حال اتصال مجدد…", 117.48)]
        {
            let width = shape(&text_system, text, 14., marked()).width().as_f32();
            assert!(
                (width - chrome).abs() < 0.1,
                "{text}: {width}, Chrome {chrome}"
            );
        }
        Ok(())
    }

    /// The sentence's glyphs, spaces and full stop now from Vazirmatn, are
    /// placed by HarfBuzz as one run (`shape`): each where HarfBuzz puts it
    /// shaping the whole sentence right to left.
    #[test]
    fn the_marked_line_is_still_placed_by_harfbuzz() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        let bytes = std::fs::read(fonts_dir().join("vazirmatn/Vazirmatn-Regular.ttf"))?;
        let size = 14.;
        let line = shape(&text_system, WHATS_NEW, size, marked());
        let mut laid: Vec<(u32, f32)> = line
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| (glyph.id.0, glyph.position.x.as_f32()))
            .collect();
        laid.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.0.cmp(&b.0)));

        let font = harfrust::FontRef::new(&bytes)?;
        let data = harfrust::ShaperData::new(&font);
        let shaper = data.shaper(&font).build();
        let mut buffer = harfrust::UnicodeBuffer::new();
        buffer.push_str(WHATS_NEW);
        buffer.guess_segment_properties();
        buffer.set_direction(harfrust::Direction::RightToLeft);
        let shaped = shaper.shape(buffer, &[]);
        let scale = size / shaper.units_per_em() as f32;
        let mut pen = 0.0;
        let mut expected = Vec::new();
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            expected.push((info.glyph_id, pen + position.x_offset as f32 * scale));
            pen += position.x_advance as f32 * scale;
        }
        expected.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.0.cmp(&b.0)));
        let left = |glyphs: &mut Vec<(u32, f32)>| {
            let start = glyphs[0].1;
            glyphs.iter_mut().for_each(|glyph| glyph.1 -= start);
        };
        left(&mut laid);
        left(&mut expected);
        assert_eq!(laid.len(), expected.len(), "{laid:?} against {expected:?}");
        for (a, b) in laid.iter().zip(&expected) {
            assert!(
                a.0 == b.0 && (a.1 - b.1).abs() < 0.01,
                "{laid:?} against {expected:?}"
            );
        }
        Ok(())
    }

    /// The marked family spaced (`Font::letter_spacing`, as the app tracks
    /// its captions) or sized (`Font::size_adjust`) is still the marked
    /// family: Latin as wide as plain Inter's in the same variant, a Persian
    /// line narrower. Plain Inter shaped after it keeps Inter's spaces.
    #[test]
    fn a_spaced_or_sized_marked_family_is_still_marked() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        for (plain, marked) in [
            (
                font("Inter").letter_spacing(0.05),
                marked().letter_spacing(0.05),
            ),
            (font("Inter").size_adjust(0.8), marked().size_adjust(0.8)),
        ] {
            let latin = |font: Font| shape(&text_system, "Banana Tester, hi.", 14., font).width();
            assert_eq!(
                latin(plain.clone()),
                latin(marked.clone()),
                "{:?}",
                marked.family
            );
            let persian = |font: Font| shape(&text_system, WHATS_NEW, 14., font).width().as_f32();
            let (plain, marked) = (persian(plain), persian(marked));
            assert!(plain - marked > 0.8, "{plain} against {marked}");
        }
        let plain = shape(&text_system, WHATS_NEW, 14., font("Inter"))
            .width()
            .as_f32();
        assert!((plain - 281.36).abs() < 0.1, "{plain}");
        Ok(())
    }

    /// Latin text, and the spaces between Latin words, keep the font.
    #[test]
    fn latin_text_is_left_as_it_is() -> Result<()> {
        let Some(text_system) = app_text_system()? else {
            return Ok(());
        };
        for text in ["Banana Tester, hi.", "Tell us more about your server"] {
            let plain = shape(&text_system, text, 15., font("Inter")).width();
            let neutral = shape(&text_system, text, 15., marked()).width();
            assert_eq!(plain, neutral, "{text}");
        }
        Ok(())
    }

    fn pieces(text: &str) -> Vec<&str> {
        ranges(text).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn spaces_and_punctuation_beside_persian_are_found() {
        assert_eq!(pieces("سلام دنیا."), [" ", "."]);
        assert_eq!(pieces("«سلام»"), ["«", "»"]);
        assert_eq!(pieces("در حال اتصال…"), [" ", " ", "…"]);
        assert_eq!(pieces("می\u{200C}شوند"), ["\u{200C}"]);
        // Between a Latin word and a Persian one: the Persian side decides.
        assert_eq!(pieces("Alt و کلیک"), [" ", " "]);
        // Between Latin words, or digits, nothing.
        assert_eq!(pieces("Banana Tester, hi."), Vec::<&str>::new());
        assert_eq!(pieces("12 34"), Vec::<&str>::new());
        // A control is looked through and left alone.
        assert_eq!(pieces("پیام \u{2068}Bisim\u{2069} ۲"), [" ", " "]);
        assert_eq!(pieces("\u{202B}سلام!\u{200F}\u{202C}"), ["!"]);
    }
}
