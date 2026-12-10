use crate::bisim::tooltip::above as place;
use crate::{point, px, size};

#[test]
fn a_tooltip_stands_above_the_pointer_centred_on_it() {
    let bounds = place(point(px(400.), px(300.)), size(px(80.), px(24.)), size(px(1280.), px(800.)));
    assert_eq!(bounds.origin, point(px(360.), px(266.)));
}

#[test]
fn without_room_above_it_goes_under_the_pointer() {
    let bounds = place(point(px(400.), px(20.)), size(px(80.), px(24.)), size(px(1280.), px(800.)));
    assert_eq!(bounds.origin, point(px(360.), px(44.)));
}

#[test]
fn it_stays_inside_the_window() {
    let viewport = size(px(1280.), px(800.));
    let tooltip = size(px(120.), px(24.));
    // At the window's start and end edges.
    assert_eq!(place(point(px(10.), px(300.)), tooltip, viewport).origin.x, px(4.));
    assert_eq!(place(point(px(1275.), px(300.)), tooltip, viewport).origin.x, px(1156.));
    // Under the pointer at the very top of a window too short for it below.
    let short = size(px(1280.), px(40.));
    let bounds = place(point(px(400.), px(10.)), tooltip, short);
    assert_eq!(bounds.origin.y, px(12.));
}

#[test]
fn upstreams_placement_stays_unless_the_app_asks_for_another() {
    use crate::bisim::tooltip::{TooltipPlacement, place as placed};
    use crate::{Bounds, TestAppContext};
    let cx = TestAppContext::single();
    let upstream = Bounds::new(point(px(401.), px(301.)), size(px(80.), px(24.)));
    let (mouse, tooltip, viewport) = (point(px(400.), px(300.)), size(px(80.), px(24.)), size(px(1280.), px(800.)));
    cx.update(|cx| {
        assert_eq!(placed(upstream, mouse, tooltip, viewport, cx), upstream);
        cx.set_global(TooltipPlacement::AbovePointer);
        assert_eq!(placed(upstream, mouse, tooltip, viewport, cx).origin, point(px(360.), px(266.)));
    });
}

/// A tooltip and the hover under it end as the pointer leaves the window
/// (`MouseExited`), shown or still waiting to show (`bisim::pointer`).
mod leaving_the_window {
    use std::{cell::Cell, rc::Rc, time::Duration};

    use crate::{
        AnyWindowHandle, AppContext, Context, InputEvent, InteractiveElement, IntoElement,
        MouseExitEvent, MouseMoveEvent, ParentElement, Pixels, Point, Render,
        StatefulInteractiveElement, Styled, TestAppContext, Window, div, point, px,
    };

    /// Longer than the default show delay (500 ms).
    const PAST_DELAY: Duration = Duration::from_secs(1);

    struct Tip;

    impl Render for Tip {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child("tip")
        }
    }

    struct Button {
        hovered: Rc<Cell<bool>>,
    }

    impl Render for Button {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hovered = self.hovered.clone();
            div().size_full().child(
                div()
                    .id("button")
                    .size(px(50.))
                    .tooltip(|_, cx| cx.new(|_| Tip).into())
                    .on_hover(move |over, _, _| hovered.set(*over)),
            )
        }
    }

    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Rc<Cell<bool>>) {
        let hovered = Rc::new(Cell::new(false));
        let window = cx.add_window({
            let hovered = hovered.clone();
            |_, _| Button { hovered }
        });
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        (window.into(), hovered)
    }

    fn move_to(cx: &mut TestAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
        cx.update_window(window, |_, window, cx| {
            let event = MouseMoveEvent {
                position,
                ..Default::default()
            };
            window.dispatch_event(event.to_platform_input(), cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    /// The pointer leaving at the window's edge, as a platform reports it.
    fn leave(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| {
            let event = MouseExitEvent {
                position: point(px(-3.), px(10.)),
                pressed_button: None,
                modifiers: Default::default(),
            };
            window.dispatch_event(event.to_platform_input(), cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn wait(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.executor().advance_clock(PAST_DELAY);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
    }

    fn shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
        cx.update_window(window, |_, window, _| {
            window
                .rendered_frame
                .tooltip_requests
                .iter()
                .any(|request| request.is_some())
        })
        .unwrap()
    }

    #[crate::test]
    fn a_shown_tooltip_and_its_hover_end_and_come_back(cx: &mut TestAppContext) {
        let (window, hovered) = open(cx);
        move_to(cx, window, point(px(10.), px(10.)));
        wait(cx, window);
        assert!(shown(cx, window));
        assert!(hovered.get());

        leave(cx, window);
        assert!(!shown(cx, window));
        assert!(!hovered.get());
        wait(cx, window);
        assert!(!shown(cx, window));

        // Back in where it went out: hover and the tooltip come back.
        move_to(cx, window, point(px(10.), px(10.)));
        assert!(hovered.get());
        wait(cx, window);
        assert!(shown(cx, window));
    }

    #[crate::test]
    fn a_tooltip_waiting_to_show_never_shows_once_the_pointer_left(cx: &mut TestAppContext) {
        let (window, hovered) = open(cx);
        move_to(cx, window, point(px(10.), px(10.)));
        leave(cx, window);
        wait(cx, window);
        assert!(!shown(cx, window));
        assert!(!hovered.get());
    }
}
