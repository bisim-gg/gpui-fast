//! Tests of `bisim::decorations` that paint: a run's background as the scene
//! carries it, in rows aligned away from the line's origin.

use crate::{
    App, AppContext as _, Bounds, Context, DecorationRun, FontId, GlyphId, Hsla, IntoElement,
    LineLayout, Render, ShapedGlyph, ShapedLine, ShapedRun, SharedString, Styled as _,
    TestAppContext, TextAlign, Window, WrapBoundary, WrappedLine, WrappedLineLayout, black, canvas,
    point, px, red,
};
use smallvec::SmallVec;
use std::{cell::RefCell, rc::Rc, sync::Arc};

struct Painter(Rc<dyn Fn(&mut Window, &mut App)>);

impl Render for Painter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let paint = self.0.clone();
        canvas(|_, _, _| {}, move |_, _, window, cx| paint(window, cx)).size_full()
    }
}

/// The background quads `paint` leaves in the scene, as (x, y, width) in
/// logical pixels, in the order painted.
fn quads(paint: impl Fn(&mut Window, &mut App) + 'static) -> Vec<(f32, f32, f32)> {
    let painted = Rc::new(RefCell::new(Vec::new()));
    let mut cx = TestAppContext::single();
    let window = cx.add_window({
        let painted = painted.clone();
        move |_, _| {
            Painter(Rc::new(move |window: &mut Window, cx: &mut App| {
                let before = window.next_frame.scene.quads.len();
                paint(window, cx);
                let scale = window.scale_factor();
                *painted.borrow_mut() = window.next_frame.scene.quads[before..]
                    .iter()
                    .map(|quad| {
                        let bounds = quad.bounds;
                        (
                            bounds.origin.x.0 / scale,
                            bounds.origin.y.0 / scale,
                            bounds.size.width.0 / scale,
                        )
                    })
                    .collect();
            }))
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    painted.take()
}

/// "abcdef" left to right, each character one 10px glyph.
fn layout() -> LineLayout {
    LineLayout {
        font_size: px(16.),
        width: px(60.),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: (0..6)
                .map(|ix| ShapedGlyph {
                    id: GlyphId(0),
                    position: point(px(ix as f32 * 10.), px(0.)),
                    index: ix,
                    is_emoji: false,
                })
                .collect(),
        }],
        len: 6,
    }
}

/// Decoration runs for "abcdef": `background` behind bytes `from..to`.
fn runs(from: usize, to: usize, background: Hsla) -> Vec<DecorationRun> {
    let run = |len: usize, background_color| DecorationRun {
        len: len as u32,
        color: black(),
        background_color,
        underline: None,
        strikethrough: None,
    };
    [
        run(from, None),
        run(to - from, Some(background)),
        run(6 - to, None),
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
}

fn line(from: usize, to: usize) -> ShapedLine {
    ShapedLine {
        layout: Arc::new(layout()),
        text: SharedString::new_static("abcdef"),
        decoration_runs: SmallVec::from_vec(runs(from, to, red())),
    }
}

#[test]
fn a_background_reaching_the_end_of_a_row_aligned_right_is_painted_there() {
    // A row 60px wide, aligned right in 200px: painted from x 140.
    for (from, to, expected) in [
        (3, 6, (170., 30.)),
        (0, 6, (140., 60.)),
        (5, 6, (190., 10.)),
        (1, 4, (150., 30.)),
    ] {
        let painted = quads(move |window, cx| {
            line(from, to)
                .paint_background(
                    point(px(0.), px(0.)),
                    px(20.),
                    TextAlign::Right,
                    Some(px(200.)),
                    window,
                    cx,
                )
                .unwrap();
        });
        assert_eq!(
            painted,
            vec![(expected.0, 0., expected.1)],
            "background behind bytes {from}..{to}"
        );
    }
}

#[test]
fn a_background_reaching_the_end_of_a_centered_row_is_painted_there() {
    let painted = quads(|window, cx| {
        line(4, 6)
            .paint_background(
                point(px(5.), px(0.)),
                px(20.),
                TextAlign::Center,
                Some(px(100.)),
                window,
                cx,
            )
            .unwrap();
    });
    // Centered in 100px from x 5: the row runs from 25 to 85.
    assert_eq!(painted, vec![(65., 0., 20.)]);
}

#[test]
fn a_background_reaching_the_end_of_the_last_wrapped_row_is_painted_there() {
    // "abc" and "def" on two rows, each 30px wide, aligned right in 100px.
    let wrapped = |from: usize, to: usize| WrappedLine {
        layout: Arc::new(WrappedLineLayout {
            unwrapped_layout: Arc::new(layout()),
            wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
                run_ix: 0,
                glyph_ix: 3,
            }]),
            wrap_width: Some(px(100.)),
        }),
        text: SharedString::new_static("abcdef"),
        decoration_runs: runs(from, to, red()),
    };
    for (from, to, expected) in [
        (4, 6, vec![(80., 20., 20.)]),
        (2, 6, vec![(90., 0., 10.), (70., 20., 30.)]),
        (0, 3, vec![(70., 0., 30.)]),
    ] {
        let painted = quads(move |window, cx| {
            wrapped(from, to)
                .paint_background(
                    point(px(0.), px(0.)),
                    px(20.),
                    TextAlign::Right,
                    Some(Bounds::new(
                        point(px(0.), px(0.)),
                        crate::size(px(100.), px(40.)),
                    )),
                    window,
                    cx,
                )
                .unwrap();
        });
        assert_eq!(painted, expected, "background behind bytes {from}..{to}");
    }
}

#[test]
fn a_background_alone_does_not_start_a_font_run() {
    use crate::bisim::decorations::splits_font_run;
    let plain = runs(0, 0, red());
    let with = |background: Option<Hsla>, color: Hsla| DecorationRun {
        len: 1,
        color,
        background_color: background,
        underline: None,
        strikethrough: None,
    };
    let previous = with(None, black());
    // Only the background changed: shaped on with the run before.
    assert!(!splits_font_run(
        true,
        &[previous.clone(), with(Some(red()), black())]
    ));
    // A new color still splits, as upstream has it.
    assert!(splits_font_run(
        true,
        &[previous.clone(), with(Some(red()), red())]
    ));
    assert!(splits_font_run(true, &[previous, with(None, red())]));
    // Nothing pushed: nothing to split.
    assert!(!splits_font_run(false, &plain));
    // The first run of a line.
    assert!(splits_font_run(true, &[with(None, black())]));
}
