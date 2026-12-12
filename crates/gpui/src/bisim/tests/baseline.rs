//! Text rows against Chrome's own (`bisim::baseline`).
//!
//! `baseline_chrome.txt` holds the rows Chrome 158 drew a capital H's foot
//! on (the first device pixel row under its ink), measured on 2026-12-12 in
//! headless Chrome on Windows at device scales 1, 1.25 and 1.5: absolutely
//! placed blocks of three lines, in the web's Inter Variable and Vazirmatn
//! Variable files, at 18 sizes and line heights from 10 px on 15 to 24 on
//! 32, each block's top at 10, 10.25, 10.5 and 10.75 px past a whole
//! offset. A line: scale, font, size, line height, the block's top (CSS
//! pixels) and its three rows (device pixels).

use crate::bisim::baseline::{LineBaseline, RowGrid};
use crate::px;

/// A font's ascent and descent in ems, from its OS/2 typo metrics (both
/// fonts set USE_TYPO_METRICS, which DirectWrite and Chrome honour).
fn metrics(font: &str) -> (f32, f32) {
    match font {
        "inter" => (1984. / 2048., 494. / 2048.),
        "vazirmatn" => (2100. / 2048., 1100. / 2048.),
        other => panic!("no metrics for {other}"),
    }
}

#[test]
fn every_row_lands_where_chrome_draws_it() {
    let mut lines = 0;
    for line in include_str!("baseline_chrome.txt").lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [scale, font, size, height, top, rows @ ..] = f.as_slice() else {
            panic!("bad line {line:?}");
        };
        let (scale, size, height, top): (f32, f32, f32, f32) = (
            scale.parse().unwrap(),
            size.parse().unwrap(),
            height.parse().unwrap(),
            top.parse().unwrap(),
        );
        let (ascent, descent) = metrics(font);
        let grid = RowGrid {
            scale,
            residual: px(0.),
        };
        let baseline = LineBaseline::new(
            px(height),
            px(size),
            px(ascent * size),
            px(descent * size),
            grid,
        );
        for (row, chrome) in rows.iter().enumerate() {
            let chrome: f32 = chrome.parse().unwrap();
            let ours = baseline.at(px(top + row as f32 * height)).0 * scale;
            assert!(
                (ours - chrome).abs() < 1e-3,
                "{line}: row {row} at {ours}, Chrome's at {chrome}"
            );
        }
        lines += 1;
    }
    assert_eq!(lines, 432);
}

/// Upstream's rule (the glyphs centred on the exact metrics, the row
/// rounded half down) misses many of the same rows: the test above is not
/// one any rule passes.
#[test]
fn upstream_centring_misses_chrome_rows() {
    let mut missed = 0;
    for line in include_str!("baseline_chrome.txt").lines() {
        let f: Vec<f32> = line
            .split_whitespace()
            .enumerate()
            .filter(|(ix, _)| *ix != 1)
            .map(|(_, v)| v.parse().unwrap())
            .collect();
        let font = line.split_whitespace().nth(1).unwrap();
        let [scale, size, height, top, rows @ ..] = f.as_slice() else {
            unreachable!()
        };
        let (ascent, descent) = metrics(font);
        let (ascent, descent) = (ascent * size, descent * size);
        let origin = crate::bisim::snap::round(top * scale);
        for (row, chrome) in rows.iter().enumerate() {
            let y =
                origin + (row as f32 * height + (height - ascent - descent) / 2. + ascent) * scale;
            let ours = y.floor() + if y - y.floor() > 0.5 { 1. } else { 0. };
            if ours != *chrome {
                missed += 1;
            }
        }
    }
    assert_eq!(missed, 433);
}

/// A text system whose lines stand on Inter's or Vazirmatn's metrics (by
/// the family asked for) and whose every glyph rasterizes to a box whose
/// foot is the glyph's baseline: a sprite 8 device pixels tall standing on
/// it, so where `paint_line` put a row is read off the scene.
struct ChromeFonts(crate::NoopTextSystem);

impl crate::PlatformTextSystem for ChromeFonts {
    fn add_fonts(&self, fonts: Vec<std::borrow::Cow<'static, [u8]>>) -> anyhow::Result<()> {
        self.0.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }
    fn font_id(&self, descriptor: &crate::Font) -> anyhow::Result<crate::FontId> {
        Ok(crate::FontId(
            if descriptor.family.as_ref() == "Vazirmatn" {
                2
            } else {
                1
            },
        ))
    }
    fn font_metrics(&self, font_id: crate::FontId) -> crate::FontMetrics {
        self.0.font_metrics(font_id)
    }
    fn typographic_bounds(
        &self,
        font_id: crate::FontId,
        glyph_id: crate::GlyphId,
    ) -> anyhow::Result<crate::Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }
    fn advance(
        &self,
        font_id: crate::FontId,
        glyph_id: crate::GlyphId,
    ) -> anyhow::Result<crate::Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: crate::FontId, ch: char) -> Option<crate::GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        _params: &crate::RenderGlyphParams,
    ) -> anyhow::Result<crate::Bounds<crate::DevicePixels>> {
        use crate::{DevicePixels, point, size};
        Ok(crate::Bounds {
            origin: point(DevicePixels(0), DevicePixels(-8)),
            size: size(DevicePixels(2), DevicePixels(8)),
        })
    }
    fn rasterize_glyph(
        &self,
        _params: &crate::RenderGlyphParams,
        raster_bounds: crate::Bounds<crate::DevicePixels>,
    ) -> anyhow::Result<(crate::Size<crate::DevicePixels>, Vec<u8>)> {
        let area = raster_bounds.size.width.0 * raster_bounds.size.height.0;
        Ok((raster_bounds.size, vec![u8::MAX; area as usize]))
    }
    fn layout_line(
        &self,
        text: &str,
        font_size: crate::Pixels,
        runs: &[crate::FontRun],
    ) -> crate::LineLayout {
        let mut line = self.0.layout_line(text, font_size, runs);
        let font = if runs
            .first()
            .is_some_and(|run| run.font_id == crate::FontId(2))
        {
            "vazirmatn"
        } else {
            "inter"
        };
        let (ascent, descent) = metrics(font);
        line.ascent = font_size * ascent;
        line.descent = font_size * descent;
        line
    }
    fn recommended_rendering_mode(
        &self,
        font_id: crate::FontId,
        font_size: crate::Pixels,
    ) -> crate::TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

/// Three lines of a capital H, `top` pixels down, as the measured page set
/// them.
struct Block {
    family: &'static str,
    size: f32,
    height: f32,
    top: f32,
}

impl crate::Render for Block {
    fn render(
        &mut self,
        _: &mut crate::Window,
        _: &mut crate::Context<Self>,
    ) -> impl crate::IntoElement {
        use crate::{ParentElement as _, Styled as _, div};
        div().size_full().child(
            div()
                .absolute()
                .left(px(10.))
                .top(px(self.top))
                .font_family(self.family)
                .text_size(px(self.size))
                .line_height(px(self.height))
                .child("HHH\nHHH\nHHH"),
        )
    }
}

/// The rows of a block's glyphs in a window: the measured page's blocks
/// drawn in a window at each scale, each row of glyphs standing on the row
/// Chrome drew its H on. The page's tops run past 1900 px; each is drawn
/// within the window's first 14 px, moved up by a multiple of 4 px, a whole
/// number of device pixels at all three scales.
#[test]
fn a_window_paints_every_row_where_chrome_draws_it() {
    use crate::{AnyWindowHandle, AppContext as _, TestAppContext};
    use std::sync::Arc;
    let mut cx = TestAppContext::with_text_system(Arc::new(ChromeFonts(crate::NoopTextSystem)));
    let mut windows: Vec<(f32, crate::WindowHandle<Block>)> = Vec::new();
    for line in include_str!("baseline_chrome.txt").lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let scale: f32 = f[0].parse().unwrap();
        let (size, height, top): (f32, f32, f32) = (
            f[2].parse().unwrap(),
            f[3].parse().unwrap(),
            f[4].parse().unwrap(),
        );
        let chrome: Vec<f32> = f[5..].iter().map(|row| row.parse().unwrap()).collect();
        let lift = ((top - 10.) / 4.).floor() * 4.;
        let family = if f[1] == "vazirmatn" {
            "Vazirmatn"
        } else {
            "Inter"
        };
        let window = match windows.iter().find(|(s, _)| *s == scale) {
            Some((_, window)) => *window,
            None => {
                let window = cx.add_window(|_, _| Block {
                    family,
                    size,
                    height,
                    top: 10.,
                });
                cx.simulate_window_scale_factor_change(window.into(), scale);
                windows.push((scale, window));
                window
            }
        };
        let rows = cx
            .update_window(AnyWindowHandle::from(window), |root, window, cx| {
                let block = root.downcast::<Block>().unwrap();
                block.update(cx, |block, cx| {
                    *block = Block {
                        family,
                        size,
                        height,
                        top: top - lift,
                    };
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                let mut rows: Vec<f32> = window
                    .rendered_frame
                    .scene
                    .monochrome_sprites
                    .iter()
                    .map(|sprite| sprite.bounds.origin.y.0 + 8.)
                    .chain(
                        window
                            .rendered_frame
                            .scene
                            .subpixel_sprites
                            .iter()
                            .map(|sprite| sprite.bounds.origin.y.0 + 8.),
                    )
                    .collect();
                rows.sort_by(f32::total_cmp);
                rows.dedup();
                rows
            })
            .unwrap();
        let expected: Vec<f32> = chrome.iter().map(|row| row - lift * scale).collect();
        assert_eq!(rows, expected, "{line}");
    }
}
