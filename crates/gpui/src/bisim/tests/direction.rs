//! Tests of `bisim::direction`: mirroring a layout right to left.

use crate::bisim::direction::{
    TextStart, align_text, line_align, mirror, mirror_anchor, resolve_align,
};
use crate::bisim::text_direction::TextDirection;
use crate::{
    Anchor, AnyWindowHandle, AppContext as _, Bounds, Context, IntoElement, LayoutDirection,
    ParentElement as _, Pixels, Render, Style, Styled as _, TestAppContext, TextAlign, Window,
    WindowHandle, canvas, div, point, px,
};
use std::{cell::RefCell, rc::Rc};

type Probes = Rc<RefCell<Vec<Bounds<Pixels>>>>;

/// A 200px wide row of three boxes 10, 20 and 30px wide, the first with a
/// 7px left padding around a probe, then a box marked `.ltr()` holding two
/// more boxes.
struct Row {
    probes: Probes,
}

fn probe(probes: &Probes, ix: usize, width: f32) -> impl IntoElement {
    let probes = probes.clone();
    canvas(
        move |bounds, _, _| {
            let mut probes = probes.borrow_mut();
            if probes.len() <= ix {
                probes.resize(ix + 1, Bounds::default());
            }
            probes[ix] = bounds;
        },
        |_, _, _, _| {},
    )
    .w(px(width))
    .h(px(10.))
}

/// A probe as wide as what holds it.
fn full_width_probe(probes: &Probes, ix: usize) -> impl IntoElement {
    let probes = probes.clone();
    canvas(
        move |bounds, _, _| {
            let mut probes = probes.borrow_mut();
            if probes.len() <= ix {
                probes.resize(ix + 1, Bounds::default());
            }
            probes[ix] = bounds;
        },
        |_, _, _, _| {},
    )
    .w_full()
    .h(px(10.))
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let probes = &self.probes;
        div()
            .flex()
            .flex_col()
            .w(px(200.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .child(div().pl(px(7.)).child(probe(probes, 0, 10.)))
                    .child(probe(probes, 1, 20.))
                    .child(probe(probes, 2, 30.)),
            )
            .child(
                div()
                    .ltr()
                    .flex()
                    .flex_row()
                    .child(probe(probes, 3, 10.))
                    .child(probe(probes, 4, 20.)),
            )
    }
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
}

/// Each probe's left edge, from the column's: the `.ltr()` box's first probe
/// is on it. (A right-to-left window puts the 200px column on its right.)
fn lefts(probes: &Probes) -> Vec<f32> {
    let probes = probes.borrow();
    let column_left = probes[3].origin.x;
    probes
        .iter()
        .map(|bounds| (bounds.origin.x - column_left).as_f32())
        .collect()
}

fn set_direction(cx: &mut TestAppContext, window: WindowHandle<Row>, direction: LayoutDirection) {
    cx.update_window(window.into(), |_, window, _| {
        window.set_layout_direction(direction)
    })
    .unwrap();
    draw(cx, window.into());
}

#[test]
fn a_right_to_left_window_mirrors_rows_and_padding_and_switches_back() {
    let mut cx = TestAppContext::single();
    let probes = Probes::default();
    let window = cx.add_window({
        let probes = probes.clone();
        move |_, _| Row { probes }
    });
    draw(&mut cx, window.into());
    assert_eq!(lefts(&probes), [7., 17., 37., 0., 10.]);

    set_direction(&mut cx, window, LayoutDirection::Rtl);
    // The row runs from the right, the first box's padding is on its right,
    // and the `.ltr()` box keeps its own order (it fills the column's width).
    assert_eq!(lefts(&probes), [183., 163., 133., 0., 10.]);
    let column_left = probes.borrow()[3].origin.x;
    let window_width = cx
        .update_window(window.into(), |_, window, _| window.viewport_size().width)
        .unwrap();
    assert_eq!(column_left, window_width - px(200.));
    assert_eq!(
        cx.update_window(window.into(), |_, window, _| window.layout_direction())
            .unwrap(),
        LayoutDirection::Rtl
    );

    set_direction(&mut cx, window, LayoutDirection::Ltr);
    assert_eq!(lefts(&probes), [7., 17., 37., 0., 10.]);
}

#[test]
fn mirroring_swaps_sides_corners_and_shadow_offsets() {
    let mut style = Style::default();
    style.padding.left = px(1.).into();
    style.margin.right = px(2.).into();
    style.inset.left = px(3.).into();
    style.border_widths.right = px(4.).into();
    style.corner_radii.top_left = px(5.).into();
    style.corner_radii.bottom_right = px(6.).into();
    style.box_shadow = vec![crate::BoxShadow {
        color: crate::black(),
        offset: point(px(8.), px(9.)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: false,
    }];
    mirror(&mut style);
    assert_eq!(style.padding.right, px(1.).into());
    assert_eq!(style.padding.left, px(0.).into());
    assert_eq!(style.margin.left, px(2.).into());
    assert_eq!(style.inset.right, px(3.).into());
    assert_eq!(style.border_widths.left, px(4.).into());
    assert_eq!(style.corner_radii.top_right, px(5.).into());
    assert_eq!(style.corner_radii.bottom_left, px(6.).into());
    assert_eq!(style.box_shadow[0].offset, point(px(-8.), px(9.)));
}

#[test]
fn text_aligns_to_its_paragraphs_start() {
    use LayoutDirection::{Ltr, Rtl};
    // A Persian paragraph starts on the right, in either window.
    assert_eq!(
        resolve_align(TextAlign::Left, Ltr, Some(Rtl)),
        TextAlign::Right
    );
    assert_eq!(
        resolve_align(TextAlign::Left, Rtl, Some(Rtl)),
        TextAlign::Right
    );
    // An English one on the left, in either window.
    assert_eq!(
        resolve_align(TextAlign::Left, Rtl, Some(Ltr)),
        TextAlign::Left
    );
    assert_eq!(
        resolve_align(TextAlign::Left, Ltr, Some(Ltr)),
        TextAlign::Left
    );
    // Digits and punctuation start where the layout does.
    assert_eq!(resolve_align(TextAlign::Left, Rtl, None), TextAlign::Right);
    assert_eq!(resolve_align(TextAlign::Left, Ltr, None), TextAlign::Left);
    // The end of the layout mirrors; the center does not.
    assert_eq!(
        resolve_align(TextAlign::Right, Rtl, Some(Ltr)),
        TextAlign::Left
    );
    assert_eq!(
        resolve_align(TextAlign::Right, Ltr, Some(Rtl)),
        TextAlign::Right
    );
    assert_eq!(
        resolve_align(TextAlign::Center, Rtl, Some(Rtl)),
        TextAlign::Center
    );
}

/// A Persian sentence and an English one.
const PERSIAN: &str = "سلام دنیا";
const ENGLISH: &str = "Hello world";

#[test]
fn text_starts_where_the_layout_does_unless_the_app_starts_it_at_the_paragraph() {
    use LayoutDirection::{Ltr, Rtl};
    use TextDirection::Auto;
    use TextStart::{Layout, Paragraph};
    // Upstream's start, the default: the layout's, whatever the paragraph
    // reads.
    assert_eq!(
        align_text(TextAlign::Left, PERSIAN, Ltr, Auto, Layout),
        TextAlign::Left
    );
    assert_eq!(
        align_text(TextAlign::Left, ENGLISH, Rtl, Auto, Layout),
        TextAlign::Right
    );
    // A forced text direction decides the start under it too, as HTML's
    // `dir` does.
    assert_eq!(
        align_text(TextAlign::Left, ENGLISH, Ltr, TextDirection::Rtl, Layout),
        TextAlign::Right
    );
    assert_eq!(
        align_text(TextAlign::Left, PERSIAN, Rtl, TextDirection::Ltr, Layout),
        TextAlign::Left
    );
    // The paragraph's own start, once the app asks for it: a Persian
    // paragraph on the right in a left-to-right window, an English one on
    // the left in a right-to-left window, digits where the layout starts.
    assert_eq!(
        align_text(TextAlign::Left, PERSIAN, Ltr, Auto, Paragraph),
        TextAlign::Right
    );
    assert_eq!(
        align_text(TextAlign::Left, ENGLISH, Rtl, Auto, Paragraph),
        TextAlign::Left
    );
    assert_eq!(
        align_text(TextAlign::Left, "123", Rtl, Auto, Paragraph),
        TextAlign::Right
    );
    assert_eq!(
        align_text(TextAlign::Left, PERSIAN, Ltr, TextDirection::Ltr, Paragraph),
        TextAlign::Left
    );
    // The end and the center read no paragraph under either.
    for start in [Layout, Paragraph] {
        assert_eq!(
            align_text(TextAlign::Right, PERSIAN, Ltr, Auto, start),
            TextAlign::Right
        );
        assert_eq!(
            align_text(TextAlign::Right, ENGLISH, Rtl, Auto, start),
            TextAlign::Left
        );
        assert_eq!(
            align_text(TextAlign::Center, PERSIAN, Rtl, Auto, start),
            TextAlign::Center
        );
    }
}

#[test]
fn upstreams_text_start_stays_unless_the_app_asks_for_the_paragraphs() {
    let mut cx = TestAppContext::single();
    let probes = Probes::default();
    let window = cx.add_window(move |_, _| Row { probes });
    cx.update_window(window.into(), |_, window, cx| {
        // A Persian line starts on the left of a left-to-right window, as
        // upstream paints it, and an English one on the right of a
        // right-to-left window.
        assert_eq!(
            line_align(TextAlign::Left, PERSIAN, window, cx),
            TextAlign::Left
        );
        window.set_layout_direction(LayoutDirection::Rtl);
        assert_eq!(
            line_align(TextAlign::Left, ENGLISH, window, cx),
            TextAlign::Right
        );
        // Each starts on its own side once the app asks for it.
        cx.set_global(TextStart::Paragraph);
        assert_eq!(
            line_align(TextAlign::Left, ENGLISH, window, cx),
            TextAlign::Left
        );
        window.set_layout_direction(LayoutDirection::Ltr);
        assert_eq!(
            line_align(TextAlign::Left, PERSIAN, window, cx),
            TextAlign::Right
        );
    })
    .unwrap();
}

#[test]
fn anchors_mirror_across_the_vertical_axis() {
    assert_eq!(mirror_anchor(Anchor::TopLeft), Anchor::TopRight);
    assert_eq!(mirror_anchor(Anchor::BottomRight), Anchor::BottomLeft);
    assert_eq!(mirror_anchor(Anchor::LeftCenter), Anchor::RightCenter);
    assert_eq!(mirror_anchor(Anchor::TopCenter), Anchor::TopCenter);
}

/// A 200px wide column holding a `list` and a `uniform_list` of one row
/// each, both with a 10px left padding, each row a probe filling its width.
struct Lists {
    probes: Probes,
    state: crate::ListState,
}

impl Render for Lists {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let list_probes = self.probes.clone();
        let uniform_probes = self.probes.clone();
        div()
            .flex()
            .flex_col()
            .w(px(200.))
            .h(px(100.))
            .child(
                crate::list(self.state.clone(), move |_, _, _| {
                    div()
                        .w_full()
                        .child(full_width_probe(&list_probes, 0))
                        .into_any_element()
                })
                .pl(px(10.))
                .h(px(40.)),
            )
            .child(
                crate::uniform_list("uniform", 1, move |range, _, _| {
                    range
                        .map(|_| div().w_full().child(full_width_probe(&uniform_probes, 1)))
                        .collect()
                })
                .pl(px(10.))
                .h(px(40.)),
            )
    }
}

#[test]
fn lists_mirror_their_padding_in_a_right_to_left_window() {
    use crate::ListAlignment;
    let mut cx = TestAppContext::single();
    let probes = Probes::default();
    let window = cx.add_window({
        let probes = probes.clone();
        move |_, _| Lists {
            probes,
            state: crate::ListState::new(1, ListAlignment::Top, px(100.)),
        }
    });
    let spans = |probes: &Probes| {
        probes
            .borrow()
            .iter()
            .map(|bounds| (bounds.origin.x.as_f32(), bounds.size.width.as_f32()))
            .collect::<Vec<_>>()
    };
    draw(&mut cx, window.into());
    assert_eq!(spans(&probes), [(10., 190.), (10., 190.)]);

    cx.update_window(window.into(), |_, window, _| {
        window.set_layout_direction(LayoutDirection::Rtl)
    })
    .unwrap();
    draw(&mut cx, window.into());
    let window_width = cx
        .update_window(window.into(), |_, window, _| window.viewport_size().width)
        .unwrap()
        .as_f32();
    // The column sits on the window's right; the padding is now on the
    // right of each list.
    let column_left = window_width - 200.;
    assert_eq!(
        spans(&probes),
        [(column_left, 190.), (column_left, 190.)],
        "the list's and the uniform list's rows"
    );
}

struct ScrolledList(crate::ListState);

impl Render for ScrolledList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::list(self.0.clone(), |_, _, _| {
            div().h(px(10.)).w_full().into_any_element()
        })
        .pl(px(20.))
        .w_full()
        .h_full()
    }
}

/// The wheel scrolls a list laid out right to left as it does one laid out
/// left to right, over its rows and over its mirrored padding.
#[test]
fn a_mirrored_list_scrolls_with_the_wheel() {
    use crate::{ListAlignment, ListOffset, ScrollDelta, ScrollEvent};
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        // On a row, and in the 20px of padding, which is on the right of a
        // right-to-left list.
        for x in [50., 95.] {
            let mut cx = TestAppContext::single();
            let cx = cx.add_empty_window();
            cx.update(|window, _| window.set_layout_direction(direction));
            let state = crate::ListState::new(20, ListAlignment::Top, px(500.));
            state.scroll_to(ListOffset::default());
            let view = cx.update(|_, cx| cx.new(|_| ScrolledList(state.clone())));
            cx.draw(point(px(0.), px(0.)), crate::size(px(100.), px(50.)), |_, _| {
                view.clone().into_any_element()
            });
            cx.simulate_event(ScrollEvent {
                position: point(px(x), px(25.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
                ..Default::default()
            });
            assert_eq!(
                state.logical_scroll_top().item_ix,
                3,
                "{direction:?}, wheel at x {x}"
            );
        }
    }
}
