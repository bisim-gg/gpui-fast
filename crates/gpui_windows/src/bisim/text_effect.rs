//! DirectWrite in a test window. Exercise the actual label, shaping,
//! rasterization and scene together without a display or a GPU.

use crate::direct_write::DirectWriteTextSystem;
use gpui::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    TestDispatcher, TextEffect, Window, div, px, rgb, text_effect,
};
use std::sync::Arc;

struct Names;

impl Render for Names {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family("Segoe UI")
            .text_size(px(18.))
            .text_color(rgb(0xff4080))
            .child(text_effect(
                TextEffect::Gradient { end: 0x0099ff },
                "\u{633}\u{644}\u{627}\u{645}!", // Persian with the last character on the left
            ))
            .child(text_effect(
                TextEffect::Glow {
                    shadow: 0xffaa44,
                    dark: true,
                },
                "Alice",
            ))
            .child("X")
    }
}

#[test]
fn directwrite_paints_one_image_per_label_and_the_next_glyph_normally() -> anyhow::Result<()> {
    let text = Arc::new(DirectWriteTextSystem::new()?);
    let mut cx = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text);
    let window = cx.add_window(|_, _| Names);
    for _ in 0..2 {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let sprites = window.painted_sprites();
            assert_eq!(
                sprites
                    .iter()
                    .filter(|s| s.starts_with("polychrome "))
                    .count(),
                2,
                "{sprites:?}"
            );
            assert_eq!(sprites.len(), 3, "{sprites:?}");
        })?;
    }
    Ok(())
}
