//! Right-to-left text placed as HarfBuzz places it (harfrust, its Rust
//! port), the shaper of every browser, so Persian and Arabic come out as on
//! the web.
//!
//! DirectWrite lays the line out as before (runs, fallback fonts, bidi levels,
//! the line's metrics), and its glyphs stay where it put them in left-to-right
//! runs. A right-to-left run is shaped again: DirectWrite counted some of
//! Vazirmatn's kerning twice there, once in a glyph's advance and once more as
//! its offset, so a letter after ر, ز or ژ moved 1.5 px toward it and away from
//! the letter it joins (the join showed a cut). HarfBuzz gives the same
//! advances without the second shift.
//!
//! DirectWrite hands a right-to-left word over in pieces, down to one glyph a
//! run, and a piece shaped alone would take its isolated form. So every
//! right-to-left run is noted while the line is drawn (`note`), and after it
//! the runs that continue one another (the same face, size and level, the text
//! and the place of one following the other) are shaped together, with the
//! text around them as context (`reshape`). A group takes the place of its
//! runs, right-aligned where DirectWrite put them.
//!
//! DirectWrite's glyphs stay whenever HarfBuzz could disagree on more than
//! the placing: the face cannot be read, is simulated bold or oblique, is a
//! variable or colour font, HarfBuzz finds no glyph for a character, or its
//! glyphs take another width than DirectWrite's (the neighbouring runs were
//! placed by that width).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun, point, px};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_SIMULATIONS_NONE, DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION, IDWriteFontFace3,
    IDWriteFontFace5, IDWriteFontFile,
};
use windows::core::Interface as _;

/// How far apart, in pixels, two widths or places may be and still be one.
const SAME: f32 = 0.02;

/// A right-to-left run as DirectWrite drew it.
pub(crate) struct NotedRun {
    /// Its place in the line's runs.
    slot: usize,
    face: IDWriteFontFace3,
    font_id: FontId,
    em_size: f32,
    level: u32,
    /// Its text, in UTF-16 units of the line.
    start: usize,
    end: usize,
    /// Where it starts on the right, and its width.
    right: f32,
    advance: f32,
}

/// The right-to-left runs of the line being drawn.
#[derive(Default)]
pub(crate) struct NotedRuns(Vec<NotedRun>);

/// Notes a run DirectWrite just drew into `slot`, if it is right to left and
/// HarfBuzz can place it.
pub(crate) fn note(
    noted: &mut NotedRuns,
    slot: usize,
    face: &IDWriteFontFace3,
    font_id: FontId,
    glyph_run: &DWRITE_GLYPH_RUN,
    description: &DWRITE_GLYPH_RUN_DESCRIPTION,
    right: f32,
) {
    if glyph_run.bidiLevel.is_multiple_of(2) || glyph_run.glyphCount == 0 || !shapeable(face) {
        return;
    }
    let advances = if glyph_run.glyphAdvances.is_null() {
        return;
    } else {
        unsafe { std::slice::from_raw_parts(glyph_run.glyphAdvances, glyph_run.glyphCount as usize) }
    };
    noted.0.push(NotedRun {
        slot,
        face: face.clone(),
        font_id,
        em_size: glyph_run.fontEmSize,
        level: glyph_run.bidiLevel,
        start: description.textPosition as usize,
        end: description.textPosition as usize + description.stringLength as usize,
        right,
        advance: advances.iter().sum(),
    });
}

/// Shapes the noted runs again with HarfBuzz, in groups that continue one
/// another, and puts each group's glyphs in the place of its runs. `text` is
/// the line, and `utf8` turns a UTF-16 offset of it into a UTF-8 one.
pub(crate) fn reshape(
    noted: NotedRuns,
    runs: &mut Vec<ShapedRun>,
    text: &str,
    utf8: impl Fn(usize) -> usize,
) {
    if noted.0.is_empty() {
        return;
    }
    let mut noted = noted.0;
    noted.sort_by_key(|run| run.start);
    let mut changed = false;
    let mut group: Vec<NotedRun> = Vec::new();
    for run in noted {
        let continues = group.last().is_some_and(|last| {
            run.start == last.end
                && run.font_id == last.font_id
                && run.em_size == last.em_size
                && run.level == last.level
                && (run.right - (last.right - last.advance)).abs() < SAME
        });
        if !continues && !group.is_empty() {
            changed |= place(&std::mem::take(&mut group), runs, text, &utf8);
        }
        group.push(run);
    }
    if !group.is_empty() {
        changed |= place(&group, runs, text, &utf8);
    }
    if changed {
        runs.retain(|run| !run.glyphs.is_empty());
    }
}

/// One group shaped and placed; `false` when DirectWrite's glyphs stay.
fn place(group: &[NotedRun], runs: &mut [ShapedRun], text: &str, utf8: &impl Fn(usize) -> usize) -> bool {
    let first = &group[0];
    let last = &group[group.len() - 1];
    let (Some(start), Some(end)) = (
        Some(utf8(first.start)).filter(|ix| text.is_char_boundary(*ix)),
        Some(utf8(last.end)).filter(|ix| *ix <= text.len() && text.is_char_boundary(*ix)),
    ) else {
        return false;
    };
    if start >= end {
        return false;
    }
    let Some(font) = font_of(&first.face) else {
        return false;
    };
    let Some(glyphs) = shape(&font, text, start..end, first) else {
        return false;
    };
    let width: f32 = group.iter().map(|run| run.advance).sum();
    if (glyphs.width - width).abs() > SAME {
        log::debug!(
            "right-to-left run kept as DirectWrite placed it: {:.3} px wide, HarfBuzz {:.3}",
            width,
            glyphs.width
        );
        return false;
    }
    if group.iter().any(|run| run.slot >= runs.len() || runs[run.slot].font_id != first.font_id) {
        return false;
    }
    runs[first.slot].glyphs = glyphs.glyphs;
    for run in &group[1..] {
        runs[run.slot].glyphs.clear();
    }
    true
}

struct Shaped {
    glyphs: Vec<ShapedGlyph>,
    width: f32,
}

/// `text[range]` shaped right to left, the rest of the line as context,
/// placed from `first.right` leftwards.
fn shape(font: &Font, text: &str, range: std::ops::Range<usize>, first: &NotedRun) -> Option<Shaped> {
    let font_ref = harfrust::FontRef::from_index(&font.data, font.index).ok()?;
    let shaper = font.shaper_data.shaper(&font_ref).build();
    let mut buffer = harfrust::UnicodeBuffer::new();
    buffer.push_str(&text[range.clone()]);
    buffer.set_pre_context(&text[..range.start]);
    buffer.set_post_context(&text[range.end..]);
    buffer.guess_segment_properties();
    buffer.set_direction(harfrust::Direction::RightToLeft);
    let shaped = shaper.shape(buffer, &[]);
    let scale = first.em_size / shaper.units_per_em() as f32;
    let infos = shaped.glyph_infos();
    let positions = shaped.glyph_positions();
    // A glyph HarfBuzz could not find, for a character that shows.
    let segment = &text[range.clone()];
    for info in infos {
        if info.glyph_id == 0 {
            let character = segment[info.cluster as usize..].chars().next()?;
            if !is_invisible(character) {
                return None;
            }
        }
    }
    let width: f32 = positions.iter().map(|p| p.x_advance as f32 * scale).sum();
    // HarfBuzz gives a right-to-left run in visual order, left to right.
    let mut pen = first.right - width;
    let mut glyphs = Vec::with_capacity(infos.len());
    for (info, position) in infos.iter().zip(positions) {
        glyphs.push(ShapedGlyph {
            id: GlyphId(info.glyph_id),
            position: point(px(pen + position.x_offset as f32 * scale), px(-(position.y_offset as f32 * scale))),
            index: range.start + info.cluster as usize,
            is_emoji: false,
        });
        pen += position.x_advance as f32 * scale;
    }
    glyphs.sort_by(|a, b| {
        a.position
            .x
            .partial_cmp(&b.position.x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Some(Shaped { glyphs, width })
}

/// A character that takes no room and has no picture: a joiner, a mark of
/// direction, an embedding or isolate, a byte order mark.
fn is_invisible(character: char) -> bool {
    matches!(character, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
        || character.is_control()
}

/// Whether HarfBuzz places this face as DirectWrite draws it: a face of its
/// own, not simulated, not variable and not a colour font.
fn shapeable(face: &IDWriteFontFace3) -> bool {
    unsafe {
        if face.GetSimulations() != DWRITE_FONT_SIMULATIONS_NONE || face.IsColorFont().as_bool() {
            return false;
        }
        if let Ok(face5) = face.cast::<IDWriteFontFace5>()
            && face5.HasVariations().as_bool()
        {
            return false;
        }
    }
    true
}

/// A face's bytes and HarfBuzz's tables for it, read once.
struct Font {
    data: Rc<[u8]>,
    index: u32,
    shaper_data: harfrust::ShaperData,
}

thread_local! {
    /// Each face HarfBuzz was asked for, held, so its COM object's address
    /// names it and no other while it is here (a key made of a file's loader
    /// and its key named another app's font after a text system was gone).
    /// Per thread: a COM object is not shared across threads here.
    static FONTS: RefCell<Vec<(IDWriteFontFace3, Option<Rc<Font>>)>> = const { RefCell::new(Vec::new()) };
}

fn font_of(face: &IDWriteFontFace3) -> Option<Rc<Font>> {
    let found = FONTS.with_borrow(|fonts| {
        fonts
            .iter()
            .find(|(held, _)| held.as_raw() == face.as_raw())
            .map(|(_, font)| font.clone())
    });
    if let Some(font) = found {
        return font;
    }
    let font = unsafe { file_of(face) }.and_then(|(file, index)| {
        let data: Rc<[u8]> = unsafe { read(&file) }?.into();
        let shaper_data = {
            let font_ref = harfrust::FontRef::from_index(&data, index).ok()?;
            harfrust::ShaperData::new(&font_ref)
        };
        Some(Rc::new(Font {
            data,
            index,
            shaper_data,
        }))
    });
    if font.is_none() {
        log::debug!("a font face HarfBuzz cannot read: DirectWrite places its right-to-left runs");
    }
    FONTS.with_borrow_mut(|fonts| fonts.push((face.clone(), font.clone())));
    font
}

/// The one file a face comes from, and the face's index in it.
unsafe fn file_of(face: &IDWriteFontFace3) -> Option<(IDWriteFontFile, u32)> {
    unsafe {
        let mut count = 0u32;
        face.GetFiles(&mut count, None).ok()?;
        if count != 1 {
            return None;
        }
        let mut files = [None];
        face.GetFiles(&mut count, Some(files.as_mut_ptr())).ok()?;
        Some((files[0].take()?, face.GetIndex()))
    }
}

/// A font file's bytes, through its loader (an app's fonts in memory, the
/// system's on disk).
unsafe fn read(file: &IDWriteFontFile) -> Option<Vec<u8>> {
    unsafe {
        let mut key = std::ptr::null_mut();
        let mut key_size = 0u32;
        file.GetReferenceKey(&mut key, &mut key_size).ok()?;
        let stream = file.GetLoader().ok()?.CreateStreamFromKey(key, key_size).ok()?;
        let size = stream.GetFileSize().ok()?;
        let mut fragment = std::ptr::null_mut();
        let mut context = std::ptr::null_mut();
        stream.ReadFileFragment(&mut fragment, 0, size, &mut context).ok()?;
        let bytes = std::slice::from_raw_parts(fragment.cast::<u8>(), size as usize).to_vec();
        stream.ReleaseFileFragment(context);
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::path::PathBuf;

    use anyhow::Result;
    use gpui::{Font, FontRun, FontWeight, PlatformTextSystem as _, px};

    use crate::direct_write::DirectWriteTextSystem;

    /// Vazirmatn from Bisim's app, beside this repository (or
    /// `BISIM_FONTS_DIR`): the font whose kerning DirectWrite counted twice.
    fn vazirmatn(weight: &str) -> Option<Vec<u8>> {
        let dir = std::env::var_os("BISIM_FONTS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("../../../desktop-native/crates/app/assets/fonts"));
        std::fs::read(dir.join(format!("vazirmatn/Vazirmatn-{weight}.ttf"))).ok()
    }

    /// The glyphs of `text` as the line lays them out, left to right, and as
    /// HarfBuzz places them, each as (glyph, x from the line's leftmost glyph, y).
    fn both(bytes: &[u8], weight: FontWeight, text: &str, size: f32) -> Result<(Vec<(u32, f32, f32)>, Vec<(u32, f32, f32)>)> {
        let system = DirectWriteTextSystem::new()?;
        system.add_fonts(vec![Cow::Owned(bytes.to_vec())])?;
        let font_id = system.font_id(&Font {
            family: "Vazirmatn".into(),
            weight,
            ..Default::default()
        })?;
        let layout = system.layout_line(text, px(size), &[FontRun { len: text.len(), font_id }]);
        let mut laid: Vec<(u32, f32, f32)> = layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| (glyph.id.0, glyph.position.x.as_f32(), glyph.position.y.as_f32()))
            .collect();
        laid.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());

        let font = harfrust::FontRef::new(bytes)?;
        let data = harfrust::ShaperData::new(&font);
        let shaper = data.shaper(&font).build();
        let mut buffer = harfrust::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = shaper.shape(buffer, &[]);
        let scale = size / shaper.units_per_em() as f32;
        let mut pen = 0.0;
        let mut expected = Vec::new();
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            expected.push((
                info.glyph_id,
                pen + position.x_offset as f32 * scale,
                -(position.y_offset as f32 * scale),
            ));
            pen += position.x_advance as f32 * scale;
        }
        expected.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        let from_left = |glyphs: &mut Vec<(u32, f32, f32)>| {
            let left = glyphs.first().map_or(0.0, |glyph| glyph.1);
            for glyph in glyphs.iter_mut() {
                glyph.1 -= left;
            }
        };
        from_left(&mut laid);
        from_left(&mut expected);
        Ok((laid, expected))
    }

    fn assert_same(laid: &[(u32, f32, f32)], expected: &[(u32, f32, f32)], text: &str) {
        assert_eq!(laid.len(), expected.len(), "{text:?}: {laid:?} against {expected:?}");
        for (a, b) in laid.iter().zip(expected) {
            assert_eq!(a.0, b.0, "{text:?}: {laid:?} against {expected:?}");
            assert!(
                (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01,
                "{text:?}: {laid:?} against {expected:?}"
            );
        }
    }

    /// "رمز" in Vazirmatn Bold at 20 px: DirectWrite gave م its kerned advance
    /// and the kerning again as an offset, so it sat 1.56 px toward ر and away
    /// from ز. Now every glyph is where HarfBuzz puts it.
    #[test]
    fn a_kerned_persian_word_is_placed_as_harfbuzz_places_it() -> Result<()> {
        for (weight, font_weight) in [
            ("Regular", FontWeight::NORMAL),
            ("Medium", FontWeight::MEDIUM),
            ("SemiBold", FontWeight::SEMIBOLD),
            ("Bold", FontWeight::BOLD),
        ] {
            let Some(bytes) = vazirmatn(weight) else {
                eprintln!("Vazirmatn is not beside this repository: skipped");
                return Ok(());
            };
            for text in ["رمز", "رمز عبور", "ژاله زرد روز", "رمز ژاله زرد روز و امنیت"] {
                for size in [14.0, 15.0, 20.0] {
                    let (laid, expected) = both(&bytes, font_weight, text, size)?;
                    assert_same(&laid, &expected, text);
                }
            }
        }
        Ok(())
    }

    /// Marks keep the place HarfBuzz gives them, above and below.
    #[test]
    fn marks_are_placed_as_harfbuzz_places_them() -> Result<()> {
        let Some(bytes) = vazirmatn("Regular") else {
            eprintln!("Vazirmatn is not beside this repository: skipped");
            return Ok(());
        };
        for text in ["مُحَمَّد", "خانهٔ ما", "بِسمِ اللّه"] {
            let (laid, expected) = both(&bytes, FontWeight::NORMAL, text, 20.0)?;
            assert_same(&laid, &expected, text);
        }
        Ok(())
    }
}
