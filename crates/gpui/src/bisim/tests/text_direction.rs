//! Tests of `bisim::text_direction` and `bisim::line_notes`: a base direction
//! an element forces on its text, and caret stops kept per line.

use crate::bisim::bidi::{CaretStops, forced_base, rows, wrap_logically_with};
use crate::bisim::line_notes::{line_stops, note_forced_line, noted_lines};
use crate::bisim::text_direction::{ShapingDirection, TextDirection, base};
use crate::{
    FontId, GlyphId, LayoutDirection, LineLayout, NoopTextSystem, ShapedGlyph, ShapedLine,
    ShapedRun, SharedString, TextRun, TextSystem, WindowTextSystem, WrapBoundary, WrappedLine,
    WrappedLineLayout, font, hsla, point, px,
};
use smallvec::SmallVec;
use std::{rc::Rc, sync::Arc};

fn glyph_at(x: f32, index: usize) -> ShapedGlyph {
    ShapedGlyph {
        id: GlyphId(0),
        position: point(px(x), px(0.)),
        index,
        is_emoji: false,
    }
}

fn layout(text: &str, width: f32, glyphs: Vec<ShapedGlyph>) -> LineLayout {
    LineLayout {
        font_size: px(16.),
        width: px(width),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs,
        }],
        len: text.len(),
    }
}

#[test]
fn a_forced_direction_only_counts_where_it_differs_from_the_texts_own() {
    assert_eq!(forced_base("سلام"), None, "nothing forced");
    {
        let _ltr = ShapingDirection::enter(TextDirection::Ltr);
        assert_eq!(forced_base("سلام!"), Some(LayoutDirection::Ltr));
        assert_eq!(forced_base("hello"), None, "left to right by itself");
        {
            let _rtl = ShapingDirection::enter(TextDirection::Rtl);
            assert_eq!(forced_base("hello!"), Some(LayoutDirection::Rtl));
            assert_eq!(forced_base("سلام"), None, "right to left by itself");
            assert_eq!(forced_base("+98 912"), Some(LayoutDirection::Rtl));
        }
        assert_eq!(
            forced_base("سلام!"),
            Some(LayoutDirection::Ltr),
            "the inner guard put the outer direction back"
        );
    }
    assert_eq!(forced_base("سلام!"), None);

    assert_eq!(base("سلام", TextDirection::Auto), Some(LayoutDirection::Rtl));
    assert_eq!(base("سلام", TextDirection::Ltr), Some(LayoutDirection::Ltr));
    assert_eq!(base("123", TextDirection::Auto), None);
    assert_eq!(base("123", TextDirection::Rtl), Some(LayoutDirection::Rtl));
}

#[test]
fn caret_stops_follow_a_forced_right_to_left_base() {
    // "ab!" with a right-to-left base: the "!" ends the paragraph on its
    // left, "ab" stays a left-to-right run on its right.
    let text = "ab!";
    let shaped = layout(
        text,
        30.,
        vec![glyph_at(0., 2), glyph_at(10., 0), glyph_at(20., 1)],
    );
    assert!(
        CaretStops::for_line(&shaped, text, None).is_none(),
        "left to right by itself, upstream's walk maps it"
    );
    let stops = CaretStops::for_line(&shaped, text, Some(LayoutDirection::Rtl)).unwrap();
    assert_eq!(stops.x_for_index(text.len()), Some(px(0.)));
    assert_eq!(stops.x_for_index(1), Some(px(20.)));
    assert_eq!(stops.index_for_x(px(5.), px(30.)), Some(2));

    // A line noted as forced maps through the same stops.
    let line = ShapedLine {
        layout: Arc::new(shaped),
        text: text.into(),
        decoration_runs: SmallVec::new(),
    };
    note_forced_line(&line.layout, LayoutDirection::Rtl);
    assert_eq!(line.x_for_index(text.len()), px(0.));
    assert_eq!(line.paragraph_direction(), Some(LayoutDirection::Rtl));
}

#[test]
fn a_repositioned_tab_keeps_the_base_and_refreshes_the_caret_stops() {
    let text = "ab\t";
    let make = |gap| {
        layout(
            text,
            gap + 20.,
            vec![glyph_at(0., 2), glyph_at(gap, 0), glyph_at(gap + 10., 1)],
        )
    };
    let mut line = ShapedLine {
        layout: Arc::new(make(10.)),
        text: text.into(),
        decoration_runs: SmallVec::new(),
    };
    note_forced_line(&line.layout, LayoutDirection::Rtl);
    assert_eq!(line.x_for_index(1), px(20.));
    line.reposition_glyphs(make(25.));
    assert_eq!(line.paragraph_direction(), Some(LayoutDirection::Rtl));
    assert_eq!(line.x_for_index(1), px(35.));
    assert_eq!(line.x_for_index(text.len()), px(0.));
}

#[test]
fn a_forced_right_to_left_paragraph_wraps_in_logical_order() {
    // "ab cd", each character 10px, laid out right to left on one line: "cd"
    // on the left, the space, "ab" on the right.
    let text = "ab cd";
    let unwrapped = Arc::new(layout(
        text,
        50.,
        vec![
            glyph_at(0., 3),
            glyph_at(10., 4),
            glyph_at(20., 2),
            glyph_at(30., 0),
            glyph_at(40., 1),
        ],
    ));
    let wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped,
        wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
            run_ix: 0,
            glyph_ix: 2,
        }]),
        wrap_width: Some(px(25.)),
    });
    let wrapped = wrap_logically_with(wrapped, text, None, Some(LayoutDirection::Rtl));
    let logical = rows(&wrapped)
        .iter()
        .map(|row| row.logical.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        logical,
        [0..3, 3..5],
        "\"ab \" on the top row, \"cd\" below"
    );
    let first_row = wrapped.unwrapped_layout.runs[0].glyphs[..3]
        .iter()
        .map(|glyph| glyph.index)
        .collect::<Vec<_>>();
    assert_eq!(first_row, [2, 0, 1], "its trailing space on its left");
}

#[test]
fn caret_stops_are_computed_once_per_line() {
    let text = "אבג";
    let line = ShapedLine {
        layout: Arc::new(layout(
            text,
            30.,
            vec![glyph_at(0., 4), glyph_at(10., 2), glyph_at(20., 0)],
        )),
        text: text.into(),
        decoration_runs: SmallVec::new(),
    };
    let first = line_stops(&line.layout, &line.text).unwrap();
    let second = line_stops(&line.layout, &line.text).unwrap();
    assert!(Rc::ptr_eq(&first, &second), "kept with the line");

    // The same layout shown with another text computes them again.
    let other = line_stops(&line.layout, "גבא").unwrap();
    assert!(!Rc::ptr_eq(&first, &other));
    let first = line_stops(&line.layout, &line.text).unwrap();

    // Notes on lines no longer alive are dropped as the table grows.
    for _ in 0..2000 {
        let transient = Arc::new(layout(
            text,
            30.,
            vec![glyph_at(0., 4), glyph_at(10., 2), glyph_at(20., 0)],
        ));
        line_stops(&transient, text);
    }
    assert!(noted_lines() < 1100, "{} notes kept", noted_lines());
    assert!(Rc::ptr_eq(
        &first,
        &line_stops(&line.layout, &line.text).unwrap()
    ));
}

#[test]
fn a_forced_direction_shapes_apart_from_the_line_layout_cache() {
    let text_system =
        WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(NoopTextSystem::new()))));
    let run = |text: &str| TextRun {
        len: text.len(),
        font: font("Helvetica"),
        color: hsla(0., 0., 0., 1.),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = "hello!";
    let shape = |text_system: &WindowTextSystem| {
        text_system.shape_line(SharedString::new_static(text), px(16.), &[run(text)], None)
    };
    let automatic = shape(&text_system);
    let again = shape(&text_system);
    assert!(Arc::ptr_eq(&automatic.layout, &again.layout), "cached");
    assert_eq!(automatic.paragraph_direction(), Some(LayoutDirection::Ltr));

    let forced = {
        let _rtl = ShapingDirection::enter(TextDirection::Rtl);
        shape(&text_system)
    };
    assert!(
        !Arc::ptr_eq(&automatic.layout, &forced.layout),
        "shaped apart"
    );
    assert_eq!(forced.paragraph_direction(), Some(LayoutDirection::Rtl));
    assert_eq!(forced.len(), text.len());
    assert!(
        forced
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .all(|glyph| glyph.index < text.len()),
        "the embedding's controls are taken out"
    );
    // The cache still answers automatic shaping with its own line.
    assert!(Arc::ptr_eq(&shape(&text_system).layout, &automatic.layout));

    let wrapped = {
        let _rtl = ShapingDirection::enter(TextDirection::Rtl);
        text_system
            .shape_text(
                SharedString::new_static(text),
                px(16.),
                &[run(text)],
                None,
                None,
            )
            .unwrap()
    };
    let line: &WrappedLine = &wrapped[0];
    assert_eq!(line.paragraph_direction(), Some(LayoutDirection::Rtl));
}
