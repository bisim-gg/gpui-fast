use crate::bisim::tooltip::place;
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
