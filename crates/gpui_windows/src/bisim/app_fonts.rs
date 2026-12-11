//! The fonts an app loads, tried for a character the chosen font lacks
//! before the system's are.
//!
//! DirectWrite draws a character the chosen font has no glyph for in a
//! fallback font, and upstream looks `Font::fallbacks` up among the system's
//! fonts only, so a family the app embedded could never be one. Bisim draws
//! Latin text in Inter, whose vertical metrics put a capital letter in the
//! middle of its line, and Persian in Vazirmatn, whose deep descent pushes
//! Latin text above the middle; with Inter asked for, Persian came out in
//! Segoe UI although the app had loaded Vazirmatn.
//!
//! So a font's fallback is: the families in `Font::fallbacks` (looked up
//! among the app's fonts first, then the system's), then every other family
//! the app loaded, in the order it loaded them, then the system's own
//! fallback. While the app has loaded no font, upstream's stays.
//!
//! A line's height follows the fonts its glyphs come from, so a line of
//! Latin text is as tall as Inter makes it and a line with Persian in it as
//! tall as Vazirmatn makes it.

use anyhow::{Context as _, Result};
use gpui::Font;
use gpui_util::ResultExt as _;
use windows::{
    Win32::Graphics::DirectWrite::{
        DWRITE_UNICODE_RANGE, IDWriteFactory5, IDWriteFontCollection1, IDWriteFontFace1,
        IDWriteFontFallback,
    },
    core::{BOOL, HSTRING, Interface as _},
};

use crate::direct_write::{DirectWriteComponents, DirectWriteState, FontInfo};

/// `info` with the fallback described above, or as it came when the app
/// has loaded no font or the fallback cannot be built.
pub(crate) fn with_app_fallbacks(
    mut info: FontInfo,
    font: &Font,
    state: &DirectWriteState,
    components: &DirectWriteComponents,
) -> FontInfo {
    if let Some(fallback) = fallback(font, state, &components.factory)
        .with_context(|| format!("the fallback of font family {:?}", font.family))
        .log_err()
        .flatten()
    {
        info.fallbacks = Some(fallback);
    }
    info
}

struct Family {
    name: HSTRING,
    ranges: Vec<DWRITE_UNICODE_RANGE>,
    collection: IDWriteFontCollection1,
}

/// The family the fallback above draws `character` in for `font`, and its
/// collection: the first of its families whose characters include it
/// (`neutrals`). `None` while the app has loaded no font, or when none does.
pub(crate) fn family_for(
    font: &Font,
    state: &DirectWriteState,
    character: char,
) -> Result<Option<(HSTRING, IDWriteFontCollection1)>> {
    let code = character as u32;
    Ok(families(font, state)?
        .into_iter()
        .find(|family| {
            family
                .ranges
                .iter()
                .any(|range| range.first <= code && code <= range.last)
        })
        .map(|family| (family.name, family.collection)))
}

fn fallback(
    font: &Font,
    state: &DirectWriteState,
    factory: &IDWriteFactory5,
) -> Result<Option<IDWriteFontFallback>> {
    let families = families(font, state)?;
    if families.is_empty() {
        return Ok(None);
    }

    unsafe {
        let builder = factory
            .CreateFontFallbackBuilder()
            .context("CreateFontFallbackBuilder")?;
        for family in &families {
            builder
                .AddMapping(
                    &family.ranges,
                    &[family.name.as_ptr()],
                    &family.collection,
                    None,
                    None,
                    1.0,
                )
                .with_context(|| format!("AddMapping for {}", family.name))?;
        }
        let system_fallback = factory
            .GetSystemFontFallback()
            .context("GetSystemFontFallback")?;
        builder
            .AddMappings(&system_fallback)
            .context("AddMappings")?;
        Ok(Some(
            builder.CreateFontFallback().context("CreateFontFallback")?,
        ))
    }
}

/// The families of `font`'s fallback, in its order, before the system's;
/// none while the app has loaded no font.
fn families(font: &Font, state: &DirectWriteState) -> Result<Vec<Family>> {
    let app = &state.custom_font_collection;
    let system = &state.system_font_collection;
    let app_names = family_names(app)?;
    if app_names.is_empty() {
        return Ok(Vec::new());
    }

    let mut families: Vec<Family> = Vec::new();
    let mut push = |family: Family| {
        if !families
            .iter()
            .any(|chosen| same_name(&chosen.name, &family.name))
        {
            families.push(family);
        }
    };
    for name in font
        .fallbacks
        .iter()
        .flat_map(|fallbacks| fallbacks.fallback_list())
    {
        if let Some(family) = family(app, name)?.or(family(system, name)?) {
            push(family);
        }
    }
    for name in &app_names {
        if same_name(
            &HSTRING::from(name.as_str()),
            &HSTRING::from(font.family.as_ref()),
        ) {
            continue;
        }
        if let Some(family) = family(app, name)? {
            push(family);
        }
    }
    Ok(families)
}

fn same_name(a: &HSTRING, b: &HSTRING) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The families of `collection`, by their English name (or their first).
fn family_names(collection: &IDWriteFontCollection1) -> Result<Vec<String>> {
    let english = HSTRING::from("en-us");
    let mut names = Vec::new();
    unsafe {
        for index in 0..collection.GetFontFamilyCount() {
            let names_of_family = collection
                .GetFontFamily(index)
                .context("GetFontFamily")?
                .GetFamilyNames()
                .context("GetFamilyNames")?;
            let mut name_index = 0;
            let mut exists = BOOL(0);
            names_of_family
                .FindLocaleName(&english, &mut name_index, &mut exists)
                .context("FindLocaleName")?;
            if !exists.as_bool() {
                name_index = 0;
            }
            let length = names_of_family
                .GetStringLength(name_index)
                .context("GetStringLength")?;
            let mut buffer = vec![0u16; length as usize + 1];
            names_of_family
                .GetString(name_index, &mut buffer)
                .context("GetString")?;
            buffer.truncate(length as usize);
            names.push(String::from_utf16_lossy(&buffer));
        }
    }
    Ok(names)
}

/// `name` in `collection` with the characters it covers, or `None` when
/// the collection has no such family.
fn family(collection: &IDWriteFontCollection1, name: &str) -> Result<Option<Family>> {
    let name = HSTRING::from(name);
    unsafe {
        let mut index = 0;
        let mut exists = BOOL(0);
        collection
            .FindFamilyName(&name, &mut index, &mut exists)
            .context("FindFamilyName")?;
        if !exists.as_bool() {
            return Ok(None);
        }
        let face = collection
            .GetFontFamily(index)
            .context("GetFontFamily")?
            .GetFont(0)
            .context("GetFont")?
            .CreateFontFace()
            .context("CreateFontFace")?
            .cast::<IDWriteFontFace1>()
            .context("cast to IDWriteFontFace1")?;
        let mut count = 0;
        // Asked with no buffer, it answers with the count and an error.
        face.GetUnicodeRanges(None, &mut count).ok();
        if count == 0 {
            return Ok(None);
        }
        let mut ranges = vec![DWRITE_UNICODE_RANGE::default(); count as usize];
        face.GetUnicodeRanges(Some(&mut ranges), &mut count)
            .context("GetUnicodeRanges")?;
        ranges.truncate(count as usize);
        Ok(Some(Family {
            name,
            ranges,
            collection: collection.clone(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::direct_write::DirectWriteTextSystem;
    use anyhow::Result;
    use gpui::{Font, FontFallbacks, FontId, FontRun, PlatformTextSystem, px};
    use std::borrow::Cow;

    fn family(name: &str) -> Font {
        Font {
            family: name.to_string().into(),
            ..Default::default()
        }
    }

    fn plex() -> Result<Cow<'static, [u8]>> {
        Ok(Cow::Owned(std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
        ))?))
    }

    /// Each run of `text` laid out in `font`, as (its first byte, its font).
    fn runs(
        platform: &DirectWriteTextSystem,
        font: &Font,
        text: &str,
    ) -> Result<Vec<(usize, FontId)>> {
        let font_id = platform.font_id(font)?;
        let layout = platform.layout_line(
            text,
            px(16.),
            &[FontRun {
                len: text.len(),
                font_id,
            }],
        );
        Ok(layout
            .runs
            .iter()
            .map(|run| {
                let first = run.glyphs.iter().map(|glyph| glyph.index).min().unwrap();
                (first, run.font_id)
            })
            .collect())
    }

    /// Plex has no Persian; Tahoma, loaded by the app, does. Without the app
    /// fonts in the fallback DirectWrite picks Segoe UI.
    #[test]
    fn a_character_the_font_lacks_comes_from_the_apps_fonts() -> Result<()> {
        let platform = DirectWriteTextSystem::new()?;
        let tahoma = std::fs::read(r"C:\Windows\Fonts\tahoma.ttf")?;
        platform.add_fonts(vec![plex()?, Cow::Owned(tahoma)])?;

        let text = "Bisim سلام";
        let persian = text.find('س').unwrap();
        let plex_id = platform.font_id(&family("IBM Plex Sans"))?;
        let tahoma_id = platform.font_id(&family("Tahoma"))?;
        let runs = runs(&platform, &family("IBM Plex Sans"), text)?;
        assert!(runs.len() >= 2, "{runs:?}");
        for (first, font_id) in runs {
            let expected = if first >= persian { tahoma_id } else { plex_id };
            assert_eq!(font_id, expected, "the run from byte {first}");
        }
        Ok(())
    }

    /// A family named in `Font::fallbacks` comes before the app's fonts,
    /// and may be one of the system's.
    #[test]
    fn named_fallbacks_come_first_and_may_be_the_systems() -> Result<()> {
        let platform = DirectWriteTextSystem::new()?;
        let tahoma = std::fs::read(r"C:\Windows\Fonts\tahoma.ttf")?;
        platform.add_fonts(vec![plex()?, Cow::Owned(tahoma)])?;

        let font = Font {
            fallbacks: Some(FontFallbacks::from_fonts(vec!["Arial".into()])),
            ..family("IBM Plex Sans")
        };
        let text = "سلام";
        let arial_id = platform.font_id(&family("Arial"))?;
        let runs = runs(&platform, &font, text)?;
        assert_eq!(runs.iter().map(|run| run.1).collect::<Vec<_>>(), [arial_id]);
        Ok(())
    }
}
