//! An `anchored` element lands where it is placed in a right-to-left window
//! too, whether its child is in flow (a menu) or a host positioned
//! absolutely, the size of the window (GPUI Kit's dialog and sheet hosts).

use crate::{
    AppContext as _, Bounds, Context, IntoElement, LayoutDirection, ParentElement as _, Pixels,
    Render, Styled as _, TestAppContext, Window, anchored, canvas, deferred, div, point, px, size,
};
use std::{cell::RefCell, rc::Rc};

type Seen = Rc<RefCell<Option<Bounds<Pixels>>>>;

#[derive(Clone, Copy, Debug)]
enum Child {
    /// A host the size of the window at `absolute().top_0().left_0()`, at
    /// the window's corner.
    AbsoluteHost,
    /// The same host in flow.
    Host,
    /// A 40 by 20 box in flow at (100, 50), as a menu at the pointer.
    Menu,
}

struct Placed {
    seen: Seen,
    child: Child,
}

impl Render for Placed {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let seen = self.seen.clone();
        let probe = canvas(
            move |bounds, _, _| *seen.borrow_mut() = Some(bounds),
            |_, _, _, _| {},
        )
        .size_full();
        let (position, child) = match self.child {
            Child::AbsoluteHost => (
                point(px(0.), px(0.)),
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(viewport.width)
                    .h(viewport.height),
            ),
            Child::Host => (
                point(px(0.), px(0.)),
                div().w(viewport.width).h(viewport.height),
            ),
            Child::Menu => (point(px(100.), px(50.)), div().w(px(40.)).h(px(20.))),
        };
        div().size_full().child(deferred(
            anchored().position(position).child(child.child(probe)),
        ))
    }
}

fn placed(direction: LayoutDirection, child: Child) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let mut cx = TestAppContext::single();
    let seen = Seen::default();
    let window = cx.add_window({
        let seen = seen.clone();
        move |window, _| {
            window.set_layout_direction(direction);
            Placed { seen, child }
        }
    });
    let viewport = cx
        .update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.viewport_size()
        })
        .unwrap();
    let bounds = seen.borrow().expect("the probe was prepainted");
    (bounds, Bounds::new(point(px(0.), px(0.)), viewport))
}

#[test]
fn a_host_the_size_of_the_window_covers_it_in_both_directions() {
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        for child in [Child::AbsoluteHost, Child::Host] {
            let (bounds, window) = placed(direction, child);
            assert_eq!(bounds, window, "{direction:?}, {child:?}");
        }
    }
}

#[test]
fn a_menu_at_a_point_grows_toward_the_start_side() {
    let (bounds, _) = placed(LayoutDirection::Ltr, Child::Menu);
    assert_eq!(
        bounds,
        Bounds::new(point(px(100.), px(50.)), size(px(40.), px(20.)))
    );
    let (bounds, _) = placed(LayoutDirection::Rtl, Child::Menu);
    assert_eq!(
        bounds,
        Bounds::new(point(px(60.), px(50.)), size(px(40.), px(20.)))
    );
}
