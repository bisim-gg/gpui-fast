//! The glass material as the scene carries it (`bisim::glass`): its style
//! refines part by part, an element paints its capture before its drop
//! shadows and its composite after them, the sprites carry the material to
//! the renderer, and glass inside a scroll layer's content keeps the
//! container off its layer.

use crate::bisim::glass::{
    Glass, GlassComposite, GlassPass, GlassStyled, glass_pass, glass_sprites,
};
use crate::fast::layers::policy::{Decision, last_decision};
use crate::{
    AnyWindowHandle, App, AppContext as _, BoxShadow, ContentMask, Context, Corners,
    InteractiveElement as _, IntoElement, ParentElement as _, PolychromeSprite, Render,
    ScaledPixels, Scene, ScrollDelta, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _,
    Style, StyleRefinement, Styled as _, TestAppContext, TouchPhase, Window, div, hsla, point, px,
    rgb,
};
use refineable::Refineable as _;

fn sprites_of(scene: &Scene) -> (Vec<PolychromeSprite>, Vec<PolychromeSprite>) {
    let captures = scene
        .polychrome_sprites
        .iter()
        .filter(|sprite| matches!(glass_pass(sprite), Some(GlassPass::Capture { .. })))
        .copied()
        .collect();
    let composites = scene
        .polychrome_sprites
        .iter()
        .filter(|sprite| matches!(glass_pass(sprite), Some(GlassPass::Composite(_))))
        .copied()
        .collect();
    (captures, composites)
}

fn composite(sprite: &PolychromeSprite) -> GlassComposite {
    match glass_pass(sprite) {
        Some(GlassPass::Composite(composite)) => composite,
        other => panic!("not a composite: {other:?}"),
    }
}

#[test]
fn a_hover_refinement_keeps_the_other_parts_of_the_glass() {
    let base = StyleRefinement::default()
        .backdrop_blur(px(20.))
        .backdrop_saturation(1.8)
        .glass_rim(0.5);
    let hover = StyleRefinement::default().backdrop_blur(px(32.));
    let mut style = Style::default();
    style.refine(&base);
    style.refine(&hover);
    assert_eq!(style.glass.blur, px(32.));
    assert_eq!(style.glass.saturation, 1.8);
    assert_eq!(style.glass.rim, 0.5);
    assert_eq!(style.glass.brightness, 1.);
    // `glass` sets every part.
    let mut style = Style::default();
    style.refine(
        &StyleRefinement::default()
            .backdrop_blur(px(9.))
            .glass(Glass::clear()),
    );
    assert_eq!(style.glass, Glass::clear());
    assert!(!Style::default().glass.is_visible());
}

#[test]
fn glass_sprites_carry_the_material_to_the_renderer() {
    let glass = Glass {
        blur: px(12.),
        saturation: 1.7,
        brightness: 0.8,
        max_lightness: 0.45,
        refraction: 0.4,
        refraction_width: px(10.),
        rim: 0.6,
        backdrop_area: false,
    };
    let bounds = crate::Bounds {
        origin: point(ScaledPixels(30.), ScaledPixels(40.)),
        size: crate::size(ScaledPixels(300.), ScaledPixels(80.)),
    };
    let mask = ContentMask {
        bounds: crate::Bounds {
            origin: point(ScaledPixels(0.), ScaledPixels(0.)),
            size: crate::size(ScaledPixels(800.), ScaledPixels(100.)),
        },
    };
    let radii = Corners::all(ScaledPixels(16.));
    let [capture, composite_sprite] =
        glass_sprites(&glass, bounds, mask, radii, 2., true).expect("visible");
    // The capture reads the bounds grown by three sigmas (24 px at 2x), the
    // bending at the edge (0.4 of 20 px) and 2 px, within the mask.
    let reach = 72. + 8. + 2.;
    match glass_pass(&capture) {
        Some(GlassPass::Capture {
            region,
            sigma,
            saturation,
            brightness,
            max_lightness,
        }) => {
            assert_eq!(sigma, 24.);
            assert_eq!(saturation, 1.7);
            assert_eq!(brightness, 0.8);
            assert_eq!(max_lightness, 0.45);
            assert_eq!(region.origin.x.0, 0.);
            assert_eq!(region.origin.y.0, 0.);
            assert_eq!(region.right().0, 330. + reach);
            assert_eq!(region.bottom().0, 100.);
        }
        other => panic!("not a capture: {other:?}"),
    }
    assert_eq!(capture.opacity, 0., "a capture is never an occluder");
    let composite = composite(&composite_sprite);
    assert_eq!(composite.bounds, bounds);
    assert_eq!(composite.content_mask, mask);
    assert_eq!(composite.corner_radii, radii);
    assert_eq!(composite.sigma, 24.);
    assert_eq!(composite.saturation, 1.7);
    assert_eq!(composite.brightness, 0.8);
    assert_eq!(composite.max_lightness, 0.45);
    assert_eq!(composite.refraction, 0.4);
    assert_eq!(composite.refraction_width, 20.);
    assert_eq!(composite.rim, 0.6);
    assert_eq!(composite.rim_width, 2.);
    assert!(composite.rtl);
    // Nothing to show: no sprites.
    assert!(glass_sprites(&Glass::default(), bounds, mask, radii, 1., false).is_none());
}

struct Panel {
    glass: bool,
    rtl: bool,
    opacity: f32,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div()
            .absolute()
            .left(px(20.))
            .top(px(30.))
            .w(px(200.))
            .h(px(60.))
            .rounded(px(12.))
            .opacity(self.opacity)
            .bg(hsla(0., 0., 1., 0.4))
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.3),
                offset: point(px(0.), px(4.)),
                blur_radius: px(10.),
                spread_radius: px(0.),
                inset: false,
            }]);
        if self.glass {
            panel = panel.backdrop_blur(px(10.)).backdrop_saturation(1.5);
        }
        if self.rtl {
            panel = panel.rtl();
        }
        div()
            .size_full()
            .bg(rgb(0x202020))
            .child(div().w(px(400.)).h(px(40.)).bg(rgb(0xff0000)))
            .child(panel)
    }
}

fn painted(panel: Panel) -> Scene {
    let mut cx = TestAppContext::single();
    let window = cx.add_window(move |_, _| panel);
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        let scene = &window.rendered_frame.scene;
        let mut copy = Scene::default();
        copy.quads = scene.quads.clone();
        copy.shadows = scene.shadows.clone();
        copy.polychrome_sprites = scene.polychrome_sprites.clone();
        copy
    })
    .unwrap()
}

#[test]
fn an_element_reads_its_backdrop_before_its_shadow_and_draws_it_under_its_background() {
    let scene = painted(Panel {
        glass: true,
        rtl: false,
        opacity: 1.,
    });
    let (captures, composites) = sprites_of(&scene);
    assert_eq!((captures.len(), composites.len()), (1, 1));
    let (capture, composite_sprite) = (captures[0], composites[0]);
    let shadow = scene.shadows.first().expect("the panel's shadow");
    let background = scene
        .quads
        .iter()
        .find(|quad| quad.bounds == composite_sprite.bounds)
        .expect("the panel's background");
    let red = scene
        .quads
        .iter()
        .find(|quad| quad.background.as_solid() == Some(rgb(0xff0000).into()))
        .expect("the red bar under the panel");
    assert!(red.order < capture.order, "what is under it comes first");
    assert!(
        capture.order < shadow.order,
        "the shadow is not in the backdrop"
    );
    assert!(
        shadow.order < composite_sprite.order,
        "the material covers the shadow"
    );
    assert!(
        composite_sprite.order < background.order,
        "the tint is over the material"
    );
    let composite = composite(&composite_sprite);
    assert!(!composite.rtl);
    assert_eq!(composite.opacity, 1.);
    // Rounded as the element is, in device pixels.
    let scale = composite.bounds.size.width.0 / 200.;
    assert_eq!(
        composite.corner_radii,
        Corners::all(ScaledPixels(12. * scale))
    );
}

#[test]
fn an_element_without_glass_paints_none() {
    let scene = painted(Panel {
        glass: false,
        rtl: false,
        opacity: 1.,
    });
    let (captures, composites) = sprites_of(&scene);
    assert!(captures.is_empty() && composites.is_empty());
}

#[test]
fn glass_in_a_right_to_left_element_is_lit_from_the_right() {
    let scene = painted(Panel {
        glass: true,
        rtl: true,
        opacity: 1.,
    });
    let (_, composites) = sprites_of(&scene);
    assert!(composite(&composites[0]).rtl);
}

#[test]
fn glass_fades_with_its_element() {
    let scene = painted(Panel {
        glass: true,
        rtl: false,
        opacity: 0.5,
    });
    let (_, composites) = sprites_of(&scene);
    assert_eq!(composite(&composites[0]).opacity, 0.5);
    let scene = painted(Panel {
        glass: true,
        rtl: false,
        opacity: 0.,
    });
    let (captures, composites) = sprites_of(&scene);
    assert!(captures.is_empty() && composites.is_empty());
}

/// A scroll container of rows, one of which holds a glass element (a hover
/// toolbar) when `glass` is set.
struct Scroller {
    handle: ScrollHandle,
    glass: bool,
}

impl Render for Scroller {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let glass = self.glass;
        div().size_full().bg(rgb(0xffffff)).child(
            div()
                .id("scroller")
                .overflow_y_scroll()
                .track_scroll(&self.handle)
                .w(px(200.))
                .h(px(100.))
                .children((0..40).map(move |index| {
                    let row = div().h(px(20.)).bg(rgb(0x100000 + index * 0x10));
                    if glass && index == 1 {
                        row.child(
                            div()
                                .w(px(60.))
                                .h(px(16.))
                                .backdrop_blur(px(4.))
                                .bg(hsla(0., 0., 1., 0.4)),
                        )
                    } else {
                        row
                    }
                })),
        )
    }
}

fn scroll(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<Decision> {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            crate::PlatformInput::Scroll(ScrollEvent {
                position: point(px(20.), px(20.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
                modifiers: Default::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }),
            cx,
        );
        window.draw(cx).clear(cx);
        let id = window
            .fast_layers
            .scrolls
            .containers()
            .find(|id| id.last() == Some(&"scroller".into()))
            .cloned()?;
        last_decision(window, &id)
    })
    .unwrap()
}

#[test]
fn glass_inside_a_scroll_layer_keeps_the_container_off_its_layer() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    let decisions = |glass: bool| {
        let mut cx = TestAppContext::single();
        let window: AnyWindowHandle = cx
            .add_window(move |_, _: &mut Context<Scroller>| Scroller {
                handle: ScrollHandle::new(),
                glass,
            })
            .into();
        cx.update_window(window, |_, window, cx: &mut App| window.draw(cx).clear(cx))
            .unwrap();
        (0..6).map(|_| scroll(&mut cx, window)).collect::<Vec<_>>()
    };
    // Without glass the container is promoted on its second scrolled frame
    // and composited from then on.
    let plain = decisions(false);
    assert_eq!(plain[1], Some(Decision::Repaint), "{plain:?}");
    assert!(
        plain[2..].iter().all(|d| *d == Some(Decision::Composite)),
        "{plain:?}"
    );
    // With glass it is painted into its layer once, which finds the glass,
    // and kept on today's path after.
    let glass = decisions(true);
    assert_eq!(glass[1], Some(Decision::Repaint), "{glass:?}");
    assert!(
        glass[2..].iter().all(|d| *d == Some(Decision::Bypass)),
        "{glass:?}"
    );
}

/// An app's window: a lime title bar 32 tall, its content under it marked
/// as the glass's backdrop area, a glass header at the content's top, and a
/// popup of glass reaching over the title bar.
struct Framed;

impl Render for Framed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x202020))
            .child(div().flex_none().h(px(32.)).bg(rgb(0xc6f432)))
            .child(
                div().flex_1().relative().glass_backdrop_area().child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(300.))
                        .h(px(48.))
                        .backdrop_blur(px(18.)),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(320.))
                    .w(px(100.))
                    .h(px(60.))
                    .backdrop_blur(px(18.)),
            )
    }
}

#[test]
fn a_glass_inside_the_backdrop_area_reads_nothing_past_it() {
    let mut cx = TestAppContext::single();
    let window = cx.add_window(|_, _| Framed);
    let (captures, scale) = cx
        .update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            let (captures, _) = sprites_of(&window.rendered_frame.scene);
            (captures, window.scale_factor())
        })
        .unwrap();
    let regions = captures
        .iter()
        .map(|sprite| match glass_pass(sprite) {
            Some(GlassPass::Capture { region, .. }) => region,
            other => panic!("not a capture: {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(regions.len(), 2);
    let content_top = 32. * scale;
    // The header's reach (three sigmas, 54 px) stops at the content's top:
    // nothing of the title bar is read.
    assert_eq!(regions[0].origin.y.0, content_top);
    assert!(regions[0].bottom().0 > (32. + 48.) * scale);
    // The popup over the title bar reads it, and above it, as before.
    assert!(regions[1].origin.y.0 < 10. * scale);
}
