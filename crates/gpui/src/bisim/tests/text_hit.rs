//! Tests of `bisim::text_hit`: hit testing a `Text` element whose lines are
//! aligned and reordered.

use crate::bisim::bidi::wrap_logically;
use crate::bisim::text_direction::TextDirection;
use crate::bisim::text_hit::{Alignment, clickable_stretches, row_offset, set_alignment};
use crate::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, CursorStyle, FontId, GlyphId,
    InteractiveText, IntoElement, LineLayout, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, PlatformInput, Point, Render,
    ShapedGlyph, ShapedRun, Styled as _, StyledText, TestAppContext, TextAlign, TextLayout,
    TextLayoutInner, Window, WindowHandle, WrapBoundary, WrappedLine, WrappedLineLayout, bounds,
    div, point, px, size,
};
use smallvec::SmallVec;
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// A line whose characters are each one 10px glyph, right to left.
fn rtl_layout(text: &str) -> LineLayout {
    let glyphs = text
        .char_indices()
        .rev()
        .enumerate()
        .map(|(position, (index, _))| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(position as f32 * 10.), px(0.)),
            index,
            is_emoji: false,
        })
        .collect::<Vec<_>>();
    LineLayout {
        font_size: px(16.),
        width: px(glyphs.len() as f32 * 10.),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs,
        }],
        len: text.len(),
    }
}

/// `text`, right to left, wrapped at `wrap_width` (one boundary given where
/// upstream's left-to-right walk would put it, which logical wrapping
/// replaces), or unwrapped.
fn rtl_line(text: &str, wrap_width: Option<f32>) -> WrappedLine {
    let unwrapped = Arc::new(rtl_layout(text));
    let layout = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped,
        wrap_boundaries: match wrap_width {
            Some(_) => SmallVec::from_slice(&[WrapBoundary {
                run_ix: 0,
                glyph_ix: 3,
            }]),
            None => SmallVec::new(),
        },
        wrap_width: wrap_width.map(px),
    });
    WrappedLine {
        layout: wrap_logically(layout, text, None),
        text: text.into(),
        decoration_runs: Vec::new(),
    }
}

/// A text laid out as `line`, prepainted in `bounds` with rows `row` tall.
fn text_layout(line: WrappedLine, bounds: Bounds<Pixels>, row: Pixels) -> TextLayout {
    let len = line.len();
    TextLayout(Rc::new(RefCell::new(Some(TextLayoutInner {
        len,
        lines: SmallVec::from_vec(vec![line]),
        line_height: row,
        wrap_width: None,
        truncate_width: None,
        size: Some(bounds.size),
        bounds: Some(bounds),
    }))))
}

/// "אב גד הו": rows "אב ", "גד ", "הו" (30, 30 and 20px), in logical order.
const HEBREW: &str = "אב גד הו";

#[test]
fn a_persian_paragraph_aligns_its_rows_right_in_a_left_to_right_window() {
    let line = rtl_line(HEBREW, Some(35.));
    let alignment = Alignment::default();
    assert_eq!(row_offset(alignment, &line, 0, px(200.)), px(170.));
    assert_eq!(row_offset(alignment, &line, 2, px(200.)), px(180.));
    // Forced left to right, it starts on the left.
    let ltr = Alignment {
        text: TextDirection::Ltr,
        ..alignment
    };
    assert_eq!(row_offset(ltr, &line, 0, px(200.)), px(0.));
    // Centered, each row by its own width.
    let center = Alignment {
        align: TextAlign::Center,
        ..alignment
    };
    assert_eq!(row_offset(center, &line, 2, px(200.)), px(90.));
}

#[test]
fn a_click_in_a_wrapped_right_aligned_persian_paragraph_lands_on_its_character() {
    let origin = point(px(100.), px(50.));
    let row = px(20.);
    let layout = text_layout(
        rtl_line(HEBREW, Some(35.)),
        Bounds::new(origin, size(px(200.), px(60.))),
        row,
    );
    let gimel = HEBREW.find('ג').unwrap();
    let dalet = HEBREW.find('ד').unwrap();
    // The second row, "גד ", sits at the right of the 200px box: ג on its
    // right (290 to 300 in the window), ד left of it (280 to 290).
    assert_eq!(
        layout.index_for_position(point(px(295.), px(80.))),
        Ok(gimel)
    );
    assert_eq!(
        layout.index_for_position(point(px(285.), px(80.))),
        Ok(dalet)
    );
    assert_eq!(
        layout.position_for_index(dalet),
        Some(point(px(290.), px(70.)))
    );
    // Upstream's place for it, at the box's left, is empty now.
    assert!(layout.index_for_position(point(px(105.), px(80.))).is_err());
}

#[test]
fn a_click_in_a_wide_right_aligned_persian_line_lands_on_its_character() {
    let text = "אב גד";
    let origin = point(px(0.), px(0.));
    let layout = text_layout(
        rtl_line(text, None),
        Bounds::new(origin, size(px(300.), px(20.))),
        px(20.),
    );
    // 50px of text at the right of a 300px box: א is its rightmost glyph.
    assert_eq!(layout.index_for_position(point(px(295.), px(10.))), Ok(0));
    assert_eq!(
        layout.index_for_position(point(px(255.), px(10.))),
        Ok(text.find('ד').unwrap())
    );
    assert_eq!(layout.position_for_index(0), Some(point(px(300.), px(0.))));
}

#[test]
fn link_stretches_cover_a_persian_link_where_it_is_painted() {
    let line = rtl_line(HEBREW, Some(35.));
    let layout = text_layout(
        rtl_line(HEBREW, Some(35.)),
        Bounds::new(point(px(0.), px(0.)), size(px(200.), px(60.))),
        px(20.),
    );
    // The link is "גד", alone on the second row.
    let link = HEBREW.find('ג').unwrap()..HEBREW.find('ד').unwrap() + 'ד'.len_utf8();
    let mut stretches = Vec::new();
    clickable_stretches(
        &layout,
        &line,
        px(20.),
        px(200.),
        |ix| link.contains(&ix),
        |stretch| stretches.push(stretch),
    );
    assert_eq!(
        stretches,
        [bounds(point(px(180.), px(20.)), size(px(20.), px(20.)))]
    );

    // Forced left to right the same rows start on the left.
    set_alignment(
        &layout,
        Alignment {
            text: TextDirection::Ltr,
            ..Alignment::default()
        },
    );
    let mut stretches = Vec::new();
    clickable_stretches(
        &layout,
        &line,
        px(20.),
        px(200.),
        |ix| link.contains(&ix),
        |stretch| stretches.push(stretch),
    );
    assert_eq!(
        stretches,
        [bounds(point(px(10.), px(20.)), size(px(20.), px(20.)))]
    );
}

/// A right-aligned text with a link, in a 100px column whose left edge is
/// 30px into the window, 40px down; glyphs are 6px wide (the test shaper's
/// 0.6 of 10px), rows 20px tall.
struct RightAligned {
    clicks: Rc<RefCell<Vec<usize>>>,
    layout: Rc<RefCell<TextLayout>>,
}

impl Render for RightAligned {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let styled = StyledText::new("ab cd");
        *self.layout.borrow_mut() = styled.layout().clone();
        let clicks = self.clicks.clone();
        let text = InteractiveText::new("text", styled).on_click(vec![3..5], move |range, _, _| {
            clicks.borrow_mut().push(range)
        });
        div().size_full().pl(px(30.)).pt(px(40.)).child(
            div()
                .w(px(100.))
                .text_size(px(10.))
                .line_height(px(20.))
                .text_right()
                .child(text),
        )
    }
}

fn with_window<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .unwrap()
}

fn click(cx: &mut TestAppContext, window: WindowHandle<RightAligned>, position: Point<Pixels>) {
    with_window(cx, window.into(), |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
    });
    with_window(cx, window.into(), |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    });
}

#[test]
fn a_click_on_a_link_in_right_aligned_text_lands_on_the_link() {
    let mut cx = TestAppContext::single();
    let clicks = Rc::new(RefCell::new(Vec::new()));
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let window = cx.add_window({
        let clicks = clicks.clone();
        let layout = layout.clone();
        move |_, _| RightAligned { clicks, layout }
    });
    with_window(&mut cx, window.into(), |window, _| {
        window.set_owns_pointer(true)
    });
    with_window(&mut cx, window.into(), |window, cx| {
        window.draw(cx).clear(cx)
    });

    // "ab cd" is 30px wide, so it starts 70px into the column, at 100; "cd"
    // runs from 118 to 130.
    let layout = layout.borrow().clone();
    assert_eq!(layout.position_for_index(3), Some(point(px(118.), px(40.))));
    let on_the_link = point(px(124.), px(50.));
    assert_eq!(layout.index_for_position(on_the_link), Ok(4));

    // The hand shows over the link, and not where upstream looked for it.
    with_window(&mut cx, window.into(), |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: on_the_link,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        cx.test_platform().active_cursor_style(),
        CursorStyle::PointingHand
    );

    click(&mut cx, window, on_the_link);
    assert_eq!(*clicks.borrow(), vec![0]);
    // Where upstream put "cd", at the column's left, is not the link.
    click(&mut cx, window, point(px(52.), px(50.)));
    assert_eq!(*clicks.borrow(), vec![0]);
}
