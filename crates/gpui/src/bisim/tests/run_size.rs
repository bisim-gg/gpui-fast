//! Tests of `bisim::run_size` in a window: a text element's line height and
//! hit testing with a run in a size of its own.

use crate::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _,
    StyledText, TestAppContext, TextLayout, TextRun, Window, black, div, font, px, relative,
};
use std::{cell::RefCell, rc::Rc};

struct Paragraph {
    runs: Vec<TextRun>,
    layout: Rc<RefCell<TextLayout>>,
}

impl Render for Paragraph {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = StyledText::new("ab").with_runs(self.runs.clone());
        *self.layout.borrow_mut() = text.layout().clone();
        div()
            .w(px(200.))
            .text_size(px(20.))
            .line_height(relative(1.5))
            .child(text)
    }
}

fn run(font: crate::Font) -> TextRun {
    TextRun {
        len: 1,
        font,
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The line height "ab" is laid out with, "b" in `second`.
fn line_height(second: crate::Font) -> crate::Pixels {
    let mut cx = TestAppContext::single();
    let layout = Rc::new(RefCell::new(TextLayout::default()));
    let window = cx.add_window({
        let layout = layout.clone();
        move |_, _| Paragraph {
            runs: vec![run(font("Inter")), run(second)],
            layout,
        }
    });
    cx.update_window(window.into(), |_, window, cx: &mut App| {
        window.draw(cx).clear(cx)
    })
    .unwrap();
    layout.borrow().line_height()
}

#[test]
fn a_run_sized_up_grows_a_relative_line_height_and_a_smaller_one_keeps_it() {
    assert_eq!(line_height(font("Inter")), px(30.));
    assert_eq!(line_height(font("Inter").size_adjust(0.67)), px(30.));
    // 1.5 of the larger run's 30px.
    assert_eq!(line_height(font("Inter").size_adjust(1.5)), px(45.));
}
