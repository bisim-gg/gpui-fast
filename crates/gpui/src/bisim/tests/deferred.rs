//! Tests that a direction set around an element reaches it where it is drawn
//! apart from what is around it: inside a `deferred` element (popovers,
//! menus, tooltips) and in a nested view built again on its own.

use crate::bisim::text_direction::{in_effect, shaping};
use crate::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, LayoutDirection,
    ParentElement as _, Render, Styled as _, TestAppContext, TextDirection, Window, canvas,
    deferred, div, px,
};
use std::{cell::RefCell, rc::Rc};

/// What an element sees of the direction around it: the layout direction,
/// the text direction in effect and the one lines are shaped with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    layout: LayoutDirection,
    text: TextDirection,
    shaping: TextDirection,
}

type Log = Rc<RefCell<Vec<(&'static str, Seen)>>>;

fn seen(window: &Window) -> Seen {
    Seen {
        layout: window.layout_direction(),
        text: in_effect(window),
        shaping: shaping(),
    }
}

/// A canvas noting what it sees as it is prepainted and painted.
fn probe(log: &Log) -> impl IntoElement {
    let (prepainted, painted) = (log.clone(), log.clone());
    canvas(
        move |_, window, _| prepainted.borrow_mut().push(("prepaint", seen(window))),
        move |_, _, window, _| painted.borrow_mut().push(("paint", seen(window))),
    )
    .w(px(10.))
    .h(px(10.))
}

/// `child` under an element that sets `direction` as both its layout and
/// its text direction.
fn set_around(direction: LayoutDirection, child: impl IntoElement) -> AnyElement {
    let text = match direction {
        LayoutDirection::Ltr => TextDirection::Ltr,
        LayoutDirection::Rtl => TextDirection::Rtl,
    };
    let around = div().size_full().text_direction(text);
    match direction {
        LayoutDirection::Ltr => around.ltr(),
        LayoutDirection::Rtl => around.rtl(),
    }
    .child(div().child(child))
    .into_any_element()
}

struct Around {
    log: Log,
    direction: LayoutDirection,
    deferred: bool,
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let probe = probe(&self.log);
        let child = if self.deferred {
            deferred(probe).into_any_element()
        } else {
            probe.into_any_element()
        };
        set_around(self.direction, child)
    }
}

fn expected(direction: LayoutDirection) -> Seen {
    let text = match direction {
        LayoutDirection::Ltr => TextDirection::Ltr,
        LayoutDirection::Rtl => TextDirection::Rtl,
    };
    Seen {
        layout: direction,
        text,
        shaping: text,
    }
}

fn draw(cx: &mut TestAppContext, window: crate::AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
}

/// In a window of the other direction, the element inside a `deferred`
/// sees the direction set around the `deferred` element when it is
/// prepainted and when it is painted, as one drawn in place does.
#[test]
fn a_direction_set_around_a_deferred_draw_reaches_inside_it() {
    for (window_direction, around) in [
        (LayoutDirection::Ltr, LayoutDirection::Rtl),
        (LayoutDirection::Rtl, LayoutDirection::Ltr),
    ] {
        for deferred in [false, true] {
            let mut cx = TestAppContext::single();
            let log = Log::default();
            let window = cx.add_window({
                let log = log.clone();
                move |window, _| {
                    window.set_layout_direction(window_direction);
                    Around {
                        log,
                        direction: around,
                        deferred,
                    }
                }
            });
            draw(&mut cx, window.into());
            let log = log.borrow();
            assert_eq!(
                log.iter().map(|(phase, _)| *phase).collect::<Vec<_>>(),
                ["prepaint", "paint"],
                "deferred: {deferred}"
            );
            for (phase, seen) in log.iter() {
                assert_eq!(
                    *seen,
                    expected(around),
                    "{phase}, deferred: {deferred}, window {window_direction:?}"
                );
            }
        }
    }
}

struct Nested {
    log: Log,
}

impl Render for Nested {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        probe(&self.log)
    }
}

struct AroundNested {
    child: Entity<Nested>,
}

impl Render for AroundNested {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        set_around(LayoutDirection::Rtl, self.child.clone())
    }
}

/// A nested view notified on its own is built again where it was, apart
/// from the view around it, and still sees the direction set around it.
#[test]
fn a_nested_view_built_again_on_its_own_keeps_the_direction_around_it() {
    let mut cx = TestAppContext::single();
    let log = Log::default();
    let window = cx.add_window({
        let log = log.clone();
        move |_, cx| AroundNested {
            child: cx.new(|_| Nested { log }),
        }
    });
    draw(&mut cx, window.into());
    let child = window.read_with(&cx, |view, _| view.child.clone()).unwrap();
    log.borrow_mut().clear();

    // The window draws as the update is flushed.
    child.update(&mut cx, |_, cx| cx.notify());
    let log = log.borrow();
    assert_eq!(
        log.iter().map(|(phase, _)| *phase).collect::<Vec<_>>(),
        ["prepaint", "paint"]
    );
    for (phase, seen) in log.iter() {
        assert_eq!(*seen, expected(LayoutDirection::Rtl), "{phase}");
    }
}
