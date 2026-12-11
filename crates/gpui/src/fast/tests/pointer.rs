//! `fast::pointer`: hover clears when the pointer leaves through the window edge.

use crate::{AppContext, InputEvent, InteractiveElement};
use crate::{
    Context, IntoElement, MouseMoveEvent, ParentElement, Render, Styled, TestAppContext, Window,
    div, point, px,
};

#[crate::test]
fn test_mouse_exited_on_window_edge_clears_hover(cx: &mut TestAppContext) {
    // A control flush with the window edge: the exit position (on the edge) is
    // still inside its bounds, so hit testing must ignore it after MouseExited.
    struct Controls;

    impl Render for Controls {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .id("close")
                    .size(px(40.))
                    .bg(crate::black())
                    .hover(|style| style.bg(crate::red())),
            )
        }
    }

    let window = cx.add_window(|_, _| Controls);
    let edge = point(px(10.), px(0.));
    let background = |window: &Window| {
        window
            .rendered_frame
            .scene
            .quads
            .first()
            .expect("close quad")
            .background
            .solid
    };

    cx.update_window(window.into(), |_, window, cx| {
        window.hovered.set(true);
        window.draw(cx).clear(cx);
        window.dispatch_event(
            MouseMoveEvent {
                position: edge,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.draw(cx).clear(cx);
        assert_eq!(background(window), crate::red());

        window.dispatch_event(
            crate::MouseExitEvent {
                position: edge,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.hovered.set(false);
        window.refresh();
        window.draw(cx).clear(cx);
        assert_eq!(background(window), crate::black());

        // Re-entering hovers again.
        window.hovered.set(true);
        window.dispatch_event(
            MouseMoveEvent {
                position: edge,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.draw(cx).clear(cx);
        assert_eq!(background(window), crate::red());
    })
    .expect("update window");
}

// gpui-kit#4072: the hover style clears when an overlay closes under a still pointer.
mod hover_style_after_overlay {
    use crate::prelude::FluentBuilder as _;
    use crate::{
        AnyWindowHandle, AppContext, Context, InteractiveElement, IntoElement, ParentElement,
        Pixels, Render, Styled, TestAppContext, Window, canvas, div, point, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct HoverStyleOverlayTestView {
        overlay_open: bool,
        width: Rc<Cell<Pixels>>,
    }

    impl Render for HoverStyleOverlayTestView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let width = self.width.clone();
            div()
                .relative()
                .size_full()
                .child(
                    div()
                        .id("hover-style-row")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(10.))
                        .hover(|style| style.size(px(20.)))
                        .child(canvas(
                            move |bounds, _, _| width.set(bounds.size.width),
                            |_, _, _, _| {},
                        )),
                )
                .when(self.overlay_open, |root| {
                    root.child(div().absolute().top_0().left_0().size_full().occlude())
                })
        }
    }

    #[crate::test]
    fn hover_style_clears_after_overlay_closes_under_stationary_mouse(cx: &mut TestAppContext) {
        let width = Rc::new(Cell::new(px(0.)));
        let window = cx.add_window({
            let width = width.clone();
            move |_, _| HoverStyleOverlayTestView {
                overlay_open: true,
                width,
            }
        });
        let any_window = AnyWindowHandle::from(window);

        cx.update_window(any_window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_mouse_move(point(px(5.), px(5.)), cx);
        })
        .unwrap();
        assert_eq!(width.get(), px(10.));

        // The overlay closes with the pointer resting over the row: painted hovered, no mouse move.
        window
            .update(cx, |view, _, cx| {
                view.overlay_open = false;
                cx.notify();
            })
            .unwrap();
        cx.update_window(any_window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        // Layout ran against the previous hit test, and paint found the row hovered: the frame
        // asked for one more, which lays it out hovered.
        assert_eq!(width.get(), px(10.));
        cx.update_window(any_window, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 1, "one more frame");
            window.draw(cx).clear(cx);
        })
        .unwrap();
        assert_eq!(width.get(), px(20.));

        // The first move already lands outside the row.
        cx.update_window(any_window, |_, window, cx| {
            window.simulate_mouse_move(point(px(50.), px(50.)), cx);
        })
        .unwrap();
        assert_eq!(width.get(), px(10.));

        // Entering and leaving again still works.
        cx.update_window(any_window, |_, window, cx| {
            window.simulate_mouse_move(point(px(5.), px(5.)), cx);
        })
        .unwrap();
        assert_eq!(width.get(), px(20.));
        cx.update_window(any_window, |_, window, cx| {
            window.simulate_mouse_move(point(px(50.), px(50.)), cx);
        })
        .unwrap();
        assert_eq!(width.get(), px(10.));
    }
}

// gpui-kit#3552: `group_hover` and `hover` styles clear when the pointer leaves
// the window straight from inside the group, with no mouse move outside it.
mod hover_style_after_window_exit {
    use crate::{
        AnyWindowHandle, AppContext, Context, InputEvent, InteractiveElement, IntoElement,
        MouseExitEvent, ParentElement, Pixels, Render, Styled, TestAppContext, Window, canvas, div,
        point, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct GroupHoverView {
        group_width: Rc<Cell<Pixels>>,
        hover_width: Rc<Cell<Pixels>>,
    }

    impl Render for GroupHoverView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let group_width = self.group_width.clone();
            let hover_width = self.hover_width.clone();
            div().size_full().child(
                div()
                    .id("viewport")
                    .group("viewport")
                    .relative()
                    .size(px(50.))
                    .child(
                        div()
                            .id("group-target")
                            .absolute()
                            .size(px(10.))
                            .group_hover("viewport", |style| style.size(px(20.)))
                            .child(canvas(
                                move |bounds, _, _| group_width.set(bounds.size.width),
                                |_, _, _, _| {},
                            )),
                    )
                    .child(
                        div()
                            .id("hover-target")
                            .absolute()
                            .top(px(30.))
                            .size(px(10.))
                            .hover(|style| style.size(px(20.)))
                            .child(canvas(
                                move |bounds, _, _| hover_width.set(bounds.size.width),
                                |_, _, _, _| {},
                            )),
                    ),
            )
        }
    }

    #[crate::test]
    fn mouse_exit_clears_group_hover_and_hover(cx: &mut TestAppContext) {
        let group_width = Rc::new(Cell::new(px(0.)));
        let hover_width = Rc::new(Cell::new(px(0.)));
        let window = cx.add_window({
            let group_width = group_width.clone();
            let hover_width = hover_width.clone();
            move |_, _| GroupHoverView {
                group_width,
                hover_width,
            }
        });
        let window = AnyWindowHandle::from(window);
        let inside = point(px(5.), px(35.));

        // Each update ends with an effect flush, which redraws the window only when a view was
        // notified, like a platform frame would.
        cx.update_window(window, |_, window, cx| {
            window.hovered.set(true);
            window.draw(cx).clear(cx);
        })
        .unwrap();
        assert_eq!(group_width.get(), px(10.));
        assert_eq!(hover_width.get(), px(10.));

        cx.update_window(window, |_, window, cx| {
            window.simulate_mouse_move(inside, cx);
        })
        .unwrap();
        assert_eq!(group_width.get(), px(20.));
        assert_eq!(hover_width.get(), px(20.));

        // No refresh: the exit itself has to redraw the styles.
        cx.update_window(window, |_, window, cx| {
            window.hovered.set(false);
            window.dispatch_event(
                MouseExitEvent {
                    position: inside,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
        assert_eq!(group_width.get(), px(10.));
        assert_eq!(hover_width.get(), px(10.));
    }
}

// A view changed under a still pointer: the hover style an element is laid out with (its text
// colour) follows the hover it is painted with (its fill) one frame later, not at the next move.
mod hover_after_a_view_change {
    use crate::prelude::FluentBuilder as _;
    use crate::{
        AnyWindowHandle, AppContext, Context, Hsla, InteractiveElement, IntoElement, ParentElement,
        Pixels, Render, Styled, TestAppContext, Window, canvas, div, point, px,
    };
    use std::{cell::Cell, rc::Rc};

    fn white() -> Hsla {
        crate::white()
    }

    fn black() -> Hsla {
        crate::black()
    }

    fn grey() -> Hsla {
        crate::hsla(0., 0., 0.5, 1.)
    }

    /// The text colour a child is laid out with, and where its row stands.
    #[derive(Clone, Default)]
    struct Seen {
        color: Rc<Cell<Option<Hsla>>>,
        top: Rc<Cell<Pixels>>,
    }

    fn probe(seen: &Seen) -> impl IntoElement {
        let seen = seen.clone();
        canvas(
            move |bounds, window, _| {
                seen.color.set(Some(window.text_style().color));
                seen.top.set(bounds.origin.y);
            },
            |_, _, _, _| {},
        )
        .size_full()
    }

    /// A menu row that shows up under the pointer (My menu after Back): lit, its text dark.
    struct Swap {
        shown: bool,
        seen: Seen,
    }

    impl Render for Swap {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().when(self.shown, |root| {
                root.child(
                    div()
                        .id("row")
                        .size(px(20.))
                        .text_color(white())
                        .hover(|style| style.bg(crate::red()).text_color(black()))
                        .child(probe(&self.seen)),
                )
            })
        }
    }

    // An update that notifies a view ends with the window drawn, as a platform frame would
    // draw it; `simulate_next_frame` runs what was asked for the next one.

    #[crate::test]
    fn a_row_that_shows_up_under_the_pointer_takes_its_hover_text_colour(cx: &mut TestAppContext) {
        let seen = Seen::default();
        let window = cx.add_window({
            let seen = seen.clone();
            move |_, _| Swap { shown: false, seen }
        });
        let any = AnyWindowHandle::from(window);
        cx.update_window(any, |_, window, cx| {
            window.hovered.set(true);
            window.draw(cx).clear(cx);
            window.simulate_mouse_move(point(px(5.), px(5.)), cx);
        })
        .unwrap();

        window
            .update(cx, |view, _, cx| {
                view.shown = true;
                cx.notify();
            })
            .unwrap();
        // Laid out with the state saved before it was on screen, painted hovered.
        assert_eq!(seen.color.get(), Some(white()));
        cx.update_window(any, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 1, "one more frame");
        })
        .unwrap();
        assert_eq!(
            seen.color.get(),
            Some(black()),
            "the hover text colour, with no move"
        );

        // Settled: nothing more is asked for.
        cx.update_window(any, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0);
        })
        .unwrap();
    }

    /// A tab that drops its hover style while it is the chosen one (Friends' header tabs): the
    /// state it was clicked with is not kept meanwhile.
    struct Tabs {
        chosen: bool,
        seen: Seen,
    }

    impl Render for Tabs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tab = div().id("tab").size(px(20.)).child(probe(&self.seen));
            div().size_full().child(if self.chosen {
                tab.text_color(white())
            } else {
                tab.text_color(grey())
                    .hover(|style| style.text_color(white()))
            })
        }
    }

    #[crate::test]
    fn a_tab_left_goes_back_to_its_rest_colour_at_once(cx: &mut TestAppContext) {
        let seen = Seen::default();
        let window = cx.add_window({
            let seen = seen.clone();
            move |_, _| Tabs {
                chosen: false,
                seen,
            }
        });
        let any = AnyWindowHandle::from(window);
        // The pointer starts away from the tab (the first frame is drawn with it at the
        // window's corner, over the tab, and settles), then moves onto it.
        cx.update_window(any, |_, window, cx| {
            window.hovered.set(true);
            window.draw(cx).clear(cx);
            window.simulate_mouse_move(point(px(80.), px(80.)), cx);
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.update_window(any, |_, window, cx| {
            window.simulate_mouse_move(point(px(5.), px(5.)), cx);
        })
        .unwrap();
        assert_eq!(seen.color.get(), Some(white()), "hovered");

        // Chosen (no hover style), then the pointer goes elsewhere, then another tab is chosen.
        window
            .update(cx, |view, _, cx| {
                view.chosen = true;
                cx.notify();
            })
            .unwrap();
        cx.update_window(any, |_, window, cx| {
            window.simulate_mouse_move(point(px(80.), px(80.)), cx);
        })
        .unwrap();
        window
            .update(cx, |view, _, cx| {
                view.chosen = false;
                cx.notify();
            })
            .unwrap();
        assert_eq!(
            seen.color.get(),
            Some(white()),
            "laid out with the state it was clicked with"
        );
        cx.update_window(any, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 1, "one more frame");
        })
        .unwrap();
        assert_eq!(seen.color.get(), Some(grey()), "muted, with no move");
    }

    /// A hover style that moves its element off the pointer: one correction, then rest.
    struct Runaway {
        shown: bool,
        seen: Seen,
    }

    impl Render for Runaway {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().when(self.shown, |root| {
                root.child(
                    div()
                        .id("runaway")
                        .size(px(20.))
                        .hover(|style| style.mt(px(50.)))
                        .child(probe(&self.seen)),
                )
            })
        }
    }

    #[crate::test]
    fn a_hover_that_runs_away_is_corrected_once(cx: &mut TestAppContext) {
        let seen = Seen::default();
        let window = cx.add_window({
            let seen = seen.clone();
            move |_, _| Runaway { shown: false, seen }
        });
        let any = AnyWindowHandle::from(window);
        cx.update_window(any, |_, window, cx| {
            window.hovered.set(true);
            window.draw(cx).clear(cx);
            window.simulate_mouse_move(point(px(5.), px(5.)), cx);
        })
        .unwrap();
        window
            .update(cx, |view, _, cx| {
                view.shown = true;
                cx.notify();
            })
            .unwrap();
        assert_eq!(seen.top.get(), px(0.));
        cx.update_window(any, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 1, "one more frame");
        })
        .unwrap();
        // Laid out hovered, off the pointer, painted not hovered: no second correction.
        assert_eq!(seen.top.get(), px(50.));
        cx.update_window(any, |_, window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0, "at rest");
        })
        .unwrap();
    }
}
