//! Two tiny coverage masks in visual order. The left glyph is logically
//! last, as in a Persian name. Test colours in the atlas's BGRA order.

use super::{Ink, LIVE, MAX_BYTES, MAX_GLYPHS, Reservation, Stamp, TextEffect};
use crate::{
    Bounds, DecorationRun, DevicePixels, FontId, GlyphId, HeadlessAtlas, LineLayout,
    PlatformAtlas as _, RenderImageParams, ShapedGlyph, ShapedRun, point, px, rgb, size,
};
use std::{borrow::Cow, sync::Arc};

const GRADIENT: TextEffect = TextEffect::Gradient { end: 0x0000ff };

fn label() -> (LineLayout, DecorationRun) {
    let glyph = |index, x| ShapedGlyph {
        id: GlyphId(index as u32),
        position: point(px(x), px(0.)),
        index,
        is_emoji: false,
    };
    let layout = LineLayout {
        width: px(8.),
        font_size: px(16.),
        runs: vec![ShapedRun {
            font_id: FontId(1),
            glyphs: vec![glyph(2, 0.), glyph(0, 6.)],
        }],
        len: 4,
        ..Default::default()
    };
    let run = DecorationRun {
        len: 4,
        color: rgb(0xff0000).into(),
        background_color: None,
        strikethrough: None,
        underline: None,
    };
    (layout, run)
}

fn ink(effect: TextEffect) -> Ink {
    let (layout, run) = label();
    Ink::placed(effect, &layout, point(px(0.), px(0.)), &[run], 1., 0)
        .unwrap()
        .0
}

fn bounds(w: i32, h: i32) -> Bounds<DevicePixels> {
    Bounds::new(
        point(DevicePixels(-1), DevicePixels(-2)),
        size(DevicePixels(w), DevicePixels(h)),
    )
}

fn raster(ink: &Ink) -> super::Raster {
    ink.raster(
        |_| Some(bounds(4, 4)),
        |_| Some((bounds(4, 4).size, vec![255; 16])),
    )
    .unwrap()
}

#[test]
fn rtl_is_tinted_at_physical_pixels_including_the_negative_bearing() {
    let paint = raster(&ink(GRADIENT));
    assert_eq!(paint.offset, point(-1, -2));
    let data = paint.image.as_bytes(0).unwrap();
    let pixel = |x: usize| &data[x * 4..x * 4 + 4];
    assert_eq!(pixel(0), [0, 0, 255, 255]);
    assert_eq!(pixel(1), [16, 0, 239, 255]);
    assert_eq!(pixel(4)[3], 0);
    assert_eq!(pixel(8), [239, 0, 16, 255]);
    assert_eq!(pixel(9), [255, 0, 0, 255]);
}

#[test]
fn a_mark_over_the_same_pixel_keeps_the_combined_coverage() {
    let mut ink = ink(GRADIENT);
    ink.glyphs[1].origin = ink.glyphs[0].origin;
    let paint = ink
        .raster(
            |_| Some(bounds(1, 1)),
            |_| Some((bounds(1, 1).size, vec![128])),
        )
        .unwrap();
    assert_eq!(paint.image.as_bytes(0).unwrap(), &[0, 0, 255, 192]);
}

#[test]
fn dark_glow_has_a_stronger_halo_but_both_keep_solid_ink_and_transparent_edges() {
    let halo = |dark| {
        let paint = raster(&ink(TextEffect::Glow {
            shadow: 0x0000ff,
            dark,
        }));
        let w = paint.image.size(0).width.0;
        let data = paint.image.as_bytes(0).unwrap();
        let pixel = |x: i32, y: i32| {
            let i = ((y - paint.offset.y) * w + x - paint.offset.x) as usize * 4;
            &data[i..i + 4]
        };
        assert_eq!(data[3], 0);
        assert_eq!(pixel(0, 0), [0, 0, 255, 255]);
        let outside = pixel(-2, 0);
        assert_eq!(&outside[..3], &[255, 0, 0]);
        outside[3]
    };
    let (light, dark) = (halo(false), halo(true));
    assert!(
        light > 0 && light <= 102 && dark > light,
        "light={light}, dark={dark}"
    );
}

#[test]
fn whole_pixel_scroll_reuses_ink_but_scale_and_theme_are_part_of_it() {
    let (layout, run) = label();
    let placed = |x, scale| {
        Ink::placed(
            GRADIENT,
            &layout,
            point(px(x), px(0.)),
            std::slice::from_ref(&run),
            scale,
            0,
        )
        .unwrap()
    };
    let (first, a) = placed(4.25, 1.);
    let (second, b) = placed(-8.75, 1.);
    assert_eq!(b.x - a.x, -13);
    assert!(first == second);
    assert!(first != placed(4.25, 2.).0);
    let glow = |dark| {
        ink(TextEffect::Glow {
            shadow: 0x321456,
            dark,
        })
    };
    assert!(glow(false) != glow(true));
}

#[test]
fn selection_mixed_colours_and_excess_glyphs_keep_normal_paint_emoji_keep_their_own() {
    let (mut layout, run) = label();
    let selected = DecorationRun {
        background_color: Some(crate::black()),
        ..run.clone()
    };
    let mixed = DecorationRun {
        color: crate::black(),
        ..run.clone()
    };
    let placed = |layout: &LineLayout, runs: &[DecorationRun]| {
        Ink::placed(GRADIENT, layout, point(px(0.), px(0.)), runs, 1., 0)
    };
    assert!(placed(&layout, &[selected]).is_none());
    assert!(placed(&layout, &[run.clone(), mixed]).is_none());
    layout.runs[0].glyphs[1].is_emoji = true;
    assert_eq!(placed(&layout, &[run.clone()]).unwrap().0.glyphs.len(), 1);
    let glyph = layout.runs[0].glyphs[0].clone();
    layout.runs[0].glyphs = vec![glyph; MAX_GLYPHS + 1];
    assert!(placed(&layout, &[run]).is_none());
}

#[test]
fn refuse_huge_or_broken_rasters_and_recover_the_budget_on_every_exit() {
    let ink = ink(GRADIENT);
    let before = LIVE.get();
    let reject = |w, h| {
        assert!(
            ink.raster(|_| Some(bounds(w, h)), |_| panic!("over budget"))
                .is_none()
        )
    };
    reject(i32::MAX, 1);
    reject(2048, 64); // the second glyph exhausts the total raster area
    let full = Reservation::acquire(MAX_BYTES - before).unwrap();
    assert!(Reservation::acquire(1).is_none());
    reject(1, 1);
    drop(full);
    assert!(
        ink.raster(
            |_| Some(bounds(4, 4)),
            |_| Some((bounds(4, 4).size, vec![0; 15]))
        )
        .is_none()
    );
    assert_eq!(LIVE.get(), before);
    let paint = raster(&ink);
    assert!(LIVE.get() > before);
    drop(paint);
    assert_eq!(LIVE.get(), before);
}

#[test]
fn dropping_the_stamp_also_releases_its_atlas_tile() {
    let ink = ink(GRADIENT);
    let raster = raster(&ink);
    let atlas = Arc::new(HeadlessAtlas::default());
    let key: crate::AtlasKey = RenderImageParams {
        image_id: raster.image.id,
        frame_index: 0,
    }
    .into();
    atlas
        .get_or_insert_with(key.clone(), &mut || {
            Ok(Some((
                raster.image.size(0),
                Cow::Borrowed(raster.image.as_bytes(0).unwrap()),
            )))
        })
        .unwrap();
    assert!(atlas.contains(&key));
    let stamp = Stamp {
        ink,
        raster,
        atlas: atlas.clone(),
    };
    drop(stamp);
    assert!(!atlas.contains(&key));
}
