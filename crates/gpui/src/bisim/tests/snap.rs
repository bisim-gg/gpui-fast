//! Pixel snapping (`bisim::snap`) in a window: a scroll container its
//! content fits does not scroll, wherever it stands and at any scale.

use crate::{
    AnyWindowHandle, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, Window, div, prelude::FluentBuilder as _, px,
};

/// A scroll container `above` pixels below the window's top, as tall as its
/// padding and its content, or `height` tall.
struct Fitting {
    scroll_handle: ScrollHandle,
    above: f32,
    padding: f32,
    content: f32,
    height: Option<f32>,
}

impl Render for Fitting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().w_full().h(px(self.above)))
            .child(
                div()
                    .id("container")
                    .flex_none()
                    .w(px(100.))
                    .when_some(self.height, |this, height| this.h(px(height)))
                    .py(px(self.padding))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(div().w_full().h(px(self.content))),
            )
    }
}

const SCALES: [f32; 5] = [1., 1.25, 1.5, 1.75, 2.];
const PADDINGS_AND_CONTENTS: [(f32, f32); 5] =
    [(4.25, 42.), (2., 49.5), (6., 33.), (1.5, 16.5), (0.5, 19.5)];
const PLACES: [f32; 8] = [0., 0.25, 0.4, 0.5, 0.6, 0.75, 16.5, 33.3];

/// How far `fitting`'s container scrolls, drawn at `scale`, with the bottom
/// of the container and of its content (not scrolled).
fn scroll_max(cx: &mut TestAppContext, scale: f32, fitting: Fitting) -> (f32, f32, f32) {
    let scroll_handle = fitting.scroll_handle.clone();
    let window: AnyWindowHandle = cx.add_window(move |_, _| fitting).into();
    cx.simulate_window_scale_factor_change(window, scale);
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let content = scroll_handle.bounds_for_item(0).unwrap();
    (
        scroll_handle.max_offset().y.0,
        scroll_handle.bounds().bottom().0,
        content.bottom().0,
    )
}

#[test]
fn a_container_its_content_fits_does_not_scroll_wherever_it_stands() {
    let mut cx = TestAppContext::single();
    for scale in SCALES {
        for (padding, content) in PADDINGS_AND_CONTENTS {
            for above in PLACES {
                let fitting = Fitting {
                    scroll_handle: ScrollHandle::new(),
                    above,
                    padding,
                    content,
                    height: None,
                };
                assert_eq!(
                    scroll_max(&mut cx, scale, fitting).0,
                    0.,
                    "scale {scale}, padding {padding}, content {content}, {above} px down"
                );
            }
        }
    }
}

#[test]
fn a_container_two_pixels_too_short_for_its_content_scrolls_it_into_view() {
    let mut cx = TestAppContext::single();
    for scale in SCALES {
        for (padding, content) in PADDINGS_AND_CONTENTS {
            // Under a device pixel of padding the range may stop a device
            // pixel short of the content's end (`bisim::snap::scroll_padding`).
            if padding * scale < 1. {
                continue;
            }
            for above in PLACES {
                let fitting = Fitting {
                    scroll_handle: ScrollHandle::new(),
                    above,
                    padding,
                    content,
                    // The content, not only its bottom padding, is cut.
                    height: Some(padding + content - 2.),
                };
                let (max, bottom, content_bottom) = scroll_max(&mut cx, scale, fitting);
                let place = format!("scale {scale}, padding {padding}, {above} px down");
                assert!(max > 0., "{place}: does not scroll");
                assert!(
                    content_bottom - max <= bottom + 0.001,
                    "{place}: scrolled {max}, the content ends at {content_bottom} in {bottom}"
                );
            }
        }
    }
}
