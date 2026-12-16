//! Tests of `bisim::chips`: a run drawn on a box of its own, its padding laid
//! out with its text, hit tested, wrapped and painted.

use crate::bisim::baseline::RowGrid;
use crate::bisim::bidi::{CaretStops, wrap_logically};
use crate::bisim::chips::{
    Cut, LEFT, Piece, RIGHT, TextChip, band_parts, chip_and_padding, chipped, cuts_with,
    keep_breaks, pieces,
};
use crate::{
    App, AppContext as _, Context, FontId, FontRun, GlyphId, IntoElement, LineLayout,
    NoopTextSystem, ParentElement as _, Pixels, Render, ShapedGlyph, ShapedLine, ShapedRun,
    SharedString, Styled as _, TestAppContext, TextAlign, Window, WrapBoundary, WrappedLineLayout,
    canvas, point, px, red,
};
use smallvec::SmallVec;
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Inline code as the web draws it: 4px corners, 4px at the sides, 2px above
/// and below.
fn code() -> TextChip {
    TextChip {
        background: red(),
        corner_radius: px(4.),
        padding_x: px(4.),
        padding_start: px(0.),
        padding_y: px(2.),
        inline_block: false,
        nowrap: false,
        content_font: None,
        backgrounds_cover_padding: false,
    }
}

/// A mention as the web draws it: 3px corners, 2px at the sides, kept whole.
fn mention() -> TextChip {
    TextChip {
        background: red(),
        corner_radius: px(3.),
        padding_x: px(2.),
        padding_start: px(0.),
        padding_y: px(0.),
        inline_block: false,
        nowrap: true,
        content_font: None,
        backgrounds_cover_padding: false,
    }
}

/// A line of `text` whose glyphs stand at `glyphs` (byte index, x) in visual
/// order, each 10px wide, in face 0.
fn layout(text: &str, glyphs: &[(usize, f32)]) -> LineLayout {
    LineLayout {
        font_size: px(16.),
        width: px(glyphs.len() as f32 * 10.),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: glyphs
                .iter()
                .map(|&(index, x)| ShapedGlyph {
                    id: GlyphId(7),
                    position: point(px(x), px(0.)),
                    index,
                    is_emoji: false,
                })
                .collect(),
        }],
        len: text.len(),
    }
}

/// Each glyph of `layout` as (byte index, x, chip padding: 0 none, `LEFT`,
/// `RIGHT`; or `u8::MAX` outside a chip), left to right.
fn glyphs(layout: &LineLayout) -> Vec<(usize, f32, u8)> {
    layout
        .runs
        .iter()
        .flat_map(|run| {
            let (chip, pad) = chip_and_padding(run.font_id);
            run.glyphs.iter().map(move |glyph| {
                (
                    glyph.index,
                    glyph.position.x.0,
                    if chip == 0 { u8::MAX } else { pad },
                )
            })
        })
        .collect()
}

fn lay_out(line: &mut LineLayout, text: &str, runs: &[FontRun], platform: &NoopTextSystem) {
    crate::bisim::chips::lay_out(
        line,
        text,
        runs,
        platform,
        crate::bisim::bidi::automatic_base(text),
    );
}

fn runs(runs: &[(usize, FontId)]) -> Vec<FontRun> {
    runs.iter()
        .map(|&(len, font_id)| FontRun { len, font_id })
        .collect()
}

/// "a code b" left to right, "code" on a chip of `chip`.
fn left_to_right(chip: TextChip) -> (LineLayout, &'static str) {
    let text = "a code b";
    let mut line = layout(
        text,
        &(0..8).map(|ix| (ix, ix as f32 * 10.)).collect::<Vec<_>>(),
    );
    let runs = runs(&[
        (2, FontId(0)),
        (4, chipped(FontId(0), 1.0, chip)),
        (2, FontId(0)),
    ]);
    lay_out(&mut line, text, &runs, &NoopTextSystem::new());
    (line, text)
}

/// "אב גד הו" right to left, "גד" on a chip of `chip`.
fn right_to_left(chip: TextChip) -> (LineLayout, &'static str) {
    let text = "אב גד הו";
    // Visually: ו ה ' ' ד ג ' ' ב א.
    let visual = [12, 10, 9, 7, 5, 4, 2, 0];
    let mut line = layout(
        text,
        &visual
            .iter()
            .enumerate()
            .map(|(ix, &index)| (index, ix as f32 * 10.))
            .collect::<Vec<_>>(),
    );
    let runs = runs(&[
        (5, FontId(0)),
        (4, chipped(FontId(0), 1.0, chip)),
        (5, FontId(0)),
    ]);
    lay_out(&mut line, text, &runs, &NoopTextSystem::new());
    (line, text)
}

fn shaped(layout: LineLayout, text: &'static str) -> ShapedLine {
    ShapedLine {
        layout: Arc::new(layout),
        text: SharedString::new_static(text),
        decoration_runs: SmallVec::new(),
    }
}

#[test]
fn a_chip_is_padded_at_both_ends_and_moves_the_text_after_it() {
    let (line, _) = left_to_right(code());
    const NONE: u8 = u8::MAX;
    assert_eq!(
        glyphs(&line),
        vec![
            (0, 0., NONE),
            (1, 10., NONE),
            // The padding on the left, a blank glyph of the chip's first
            // character; the one on the right a gap after its last.
            (2, 20., LEFT),
            (2, 24., 0),
            (3, 34., 0),
            (4, 44., 0),
            (5, 54., RIGHT),
            (6, 68., NONE),
            (7, 78., NONE),
        ]
    );
    assert_eq!(line.width, px(88.));
    // The padding glyph is the face's space, which draws nothing.
    let pad = line
        .runs
        .iter()
        .find(|run| chip_and_padding(run.font_id).1 == LEFT)
        .unwrap();
    assert_eq!(pad.glyphs[0].id, GlyphId(1));
}

#[test]
fn a_chip_without_side_padding_moves_nothing() {
    let (line, _) = left_to_right(TextChip {
        padding_x: px(0.),
        ..code()
    });
    assert_eq!(line.width, px(80.));
    let xs = glyphs(&line)
        .into_iter()
        .map(|(index, x, _)| (index, x))
        .collect::<Vec<_>>();
    assert_eq!(
        xs,
        (0..8).map(|ix| (ix, ix as f32 * 10.)).collect::<Vec<_>>()
    );
}

#[test]
fn a_click_in_a_chips_padding_names_the_character_beside_it() {
    let (line, text) = left_to_right(code());
    let line = shaped(line, text);
    // The caret before the chip and after it stands outside its box.
    assert_eq!(line.x_for_index(2), px(20.));
    assert_eq!(line.x_for_index(5), px(54.));
    assert_eq!(line.x_for_index(6), px(68.));
    // In the padding on the left: "c"; on the right: "e".
    assert_eq!(line.index_for_x(px(21.)), Some(2));
    assert_eq!(line.index_for_x(px(66.)), Some(5));
    assert_eq!(line.index_for_x(px(69.)), Some(6));
    // The boundary nearest a point in the padding is the chip's edge.
    assert_eq!(line.closest_index_for_x(px(22.)), 2);
    assert_eq!(line.closest_index_for_x(px(66.)), 6);
    // A selection of the chip's text covers its box.
    assert_eq!(
        line.x_ranges_for_range(2..6).into_vec(),
        vec![px(20.)..px(68.)]
    );
}

#[test]
fn a_chip_in_right_to_left_text_is_padded_outside_its_ends() {
    let (line, text) = right_to_left(code());
    const NONE: u8 = u8::MAX;
    // The padding on the left belongs to "ד", the chip's last character,
    // which stands leftmost; the gap on the right to "ג", its first.
    assert_eq!(
        glyphs(&line),
        vec![
            (12, 0., NONE),
            (10, 10., NONE),
            (9, 20., NONE),
            (7, 30., LEFT),
            (7, 34., 0),
            (5, 44., RIGHT),
            (4, 58., NONE),
            (2, 68., NONE),
            (0, 78., NONE),
        ]
    );
    let stops = CaretStops::for_line(&line, text, None).unwrap();
    // Before the chip (right to left: at its right) and after it (at its
    // left), outside its box.
    assert_eq!(stops.x_for_index(5), Some(px(58.)));
    assert_eq!(stops.x_for_index(9), Some(px(30.)));
    assert_eq!(stops.index_for_x(px(31.), line.width), Some(7));
    assert_eq!(stops.index_for_x(px(56.), line.width), Some(5));
    assert_eq!(
        stops.x_ranges_for_range(5..9).into_vec(),
        vec![px(30.)..px(58.)]
    );
    // A selection ending inside the chip leaves its glyphs where they are.
    assert_eq!(
        stops.x_ranges_for_range(7..9).into_vec(),
        vec![px(30.)..px(44.)]
    );
}

#[test]
fn two_mentions_back_to_back_are_two_chips() {
    // Each mention in an isolate of its own, the marks drawing no glyph.
    let text = "\u{2068}@a\u{2069}\u{2068}@b\u{2069}";
    let mut line = layout(text, &[(3, 0.), (4, 10.), (11, 20.), (12, 30.)]);
    let runs = runs(&[(text.len(), chipped(FontId(0), 1.0, mention()))]);
    lay_out(&mut line, text, &runs, &NoopTextSystem::new());
    assert_eq!(
        glyphs(&line),
        vec![
            (3, 0., LEFT),
            (3, 2., 0),
            (4, 12., RIGHT),
            (11, 24., LEFT),
            (11, 26., 0),
            (12, 36., RIGHT),
        ]
    );
    let pieces = pieces(
        point(px(0.), px(0.)),
        &line,
        px(20.),
        &TextAlign::Left,
        None,
        &[],
        RowGrid::PLAIN,
    );
    assert_eq!(
        pieces
            .iter()
            .map(|piece| (piece.x.clone(), piece.left_end, piece.right_end))
            .collect::<Vec<_>>(),
        vec![
            (px(0.)..px(24.), true, true),
            (px(24.)..px(48.), true, true)
        ]
    );
}

/// Where glyph `index` begins a row of `line`: its first glyph with it.
fn boundary_at(line: &LineLayout, index: usize) -> WrapBoundary {
    for (run_ix, run) in line.runs.iter().enumerate() {
        if let Some(glyph_ix) = run.glyphs.iter().position(|glyph| glyph.index == index) {
            return WrapBoundary { run_ix, glyph_ix };
        }
    }
    panic!("no glyph of {index}");
}

fn spans(pieces: &[Piece]) -> Vec<(Range, bool, bool)> {
    pieces
        .iter()
        .map(|piece| {
            (
                (piece.x.start.0, piece.x.end.0, piece.baseline.0),
                piece.left_end,
                piece.right_end,
            )
        })
        .collect()
}

type Range = (f32, f32, f32);

#[test]
fn a_chip_cut_by_a_row_break_is_square_where_it_is_cut() {
    let (line, _) = left_to_right(code());
    // Rows "a co" and "de b", 20px tall.
    let wraps = [boundary_at(&line, 4)];
    let pieces = pieces(
        point(px(0.), px(0.)),
        &line,
        px(20.),
        &TextAlign::Left,
        None,
        &wraps,
        RowGrid::PLAIN,
    );
    // Baselines: (20 - 12 - 4) / 2 + 12 = 14, then 34.
    assert_eq!(
        spans(&pieces),
        vec![
            ((20., 44., 14.), true, false),
            ((0., 24., 34.), false, true)
        ]
    );
}

#[test]
fn a_chip_beginning_a_row_begins_it_with_its_padding() {
    let (line, text) = left_to_right(code());
    // Too narrow for "a code ": the row breaks before the chip, at its
    // padding, so the box's edge is the row's.
    let wraps = line.compute_wrap_boundaries(text, px(68.5), None, &mut Default::default());
    assert_eq!(wraps.as_slice(), &[boundary_at(&line, 2)]);
    let first = &line.runs[wraps[0].run_ix].glyphs[wraps[0].glyph_ix];
    assert_eq!(first.position.x, px(20.));
    let pieces = pieces(
        point(px(0.), px(0.)),
        &line,
        px(20.),
        &TextAlign::Left,
        None,
        &wraps,
        RowGrid::PLAIN,
    );
    assert_eq!(spans(&pieces), vec![((0., 48., 34.), true, true)]);
}

#[test]
fn a_chip_ending_a_row_keeps_its_padding_on_it() {
    let (line, text) = left_to_right(code());
    // "a code " fits in 79: the row breaks before "b", after the chip's gap.
    let wraps = line.compute_wrap_boundaries(text, px(79.), None, &mut Default::default());
    assert_eq!(wraps.as_slice(), &[boundary_at(&line, 7)]);
    let pieces = pieces(
        point(px(0.), px(0.)),
        &line,
        px(20.),
        &TextAlign::Left,
        None,
        &wraps,
        RowGrid::PLAIN,
    );
    assert_eq!(spans(&pieces), vec![((20., 68., 14.), true, true)]);
}

#[test]
fn a_chip_beginning_a_right_to_left_row_ends_at_its_right_edge() {
    let (line, text) = right_to_left(code());
    let unwrapped = Arc::new(line);
    let wraps = unwrapped.compute_wrap_boundaries(text, px(40.), None, &mut Default::default());
    let wrapped = wrap_logically(
        Arc::new(WrappedLineLayout {
            unwrapped_layout: unwrapped,
            wrap_boundaries: wraps,
            wrap_width: Some(px(40.)),
        }),
        text,
        None,
    );
    let line = &wrapped.unwrapped_layout;
    // Rows "אב ", "גד " and "הו", each aligned right in 60px.
    let rows = std::iter::once(0)
        .chain(
            wrapped
                .wrap_boundaries
                .iter()
                .map(|wrap| line.runs[wrap.run_ix].glyphs[wrap.glyph_ix].index),
        )
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 3, "{rows:?}");
    let pieces = pieces(
        point(px(0.), px(0.)),
        line,
        px(20.),
        &TextAlign::Right,
        Some(px(60.)),
        &wrapped.wrap_boundaries,
        RowGrid::PLAIN,
    );
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    // The chip is the second row's logical start: its right end, rounded,
    // is the row's, and its padding stands inside the row.
    assert_eq!(pieces[0].x.end, px(60.));
    assert_eq!(pieces[0].x.end - pieces[0].x.start, px(28.));
    assert!(pieces[0].left_end && pieces[0].right_end);
    assert_eq!(pieces[0].baseline, px(34.));
}

#[test]
fn a_chip_kept_whole_takes_no_row_break_inside_it() {
    let text = "a bc de f";
    let mut line = layout(
        text,
        &(0..9).map(|ix| (ix, ix as f32 * 10.)).collect::<Vec<_>>(),
    );
    let chip = chipped(FontId(0), 1.0, mention());
    lay_out(
        &mut line,
        text,
        &runs(&[(2, FontId(0)), (5, chip), (2, FontId(0))]),
        &NoopTextSystem::new(),
    );
    let mut breaks = vec![2, 5, 8];
    keep_breaks(&line, &mut breaks);
    assert_eq!(breaks, vec![2, 8]);
    // Wrapped narrower than "a bc de", the row breaks before it, not inside
    // it after "bc ".
    let first_break = |line: &LineLayout| {
        let wraps = line.compute_wrap_boundaries(text, px(60.), None, &mut Default::default());
        line.runs[wraps[0].run_ix].glyphs[wraps[0].glyph_ix].index
    };
    assert_eq!(first_break(&line), 2);
    // Code may break inside.
    let mut line = layout(
        text,
        &(0..9).map(|ix| (ix, ix as f32 * 10.)).collect::<Vec<_>>(),
    );
    lay_out(
        &mut line,
        text,
        &runs(&[
            (2, FontId(0)),
            (5, chipped(FontId(0), 1.0, code())),
            (2, FontId(0)),
        ]),
        &NoopTextSystem::new(),
    );
    let mut breaks = vec![2, 5, 8];
    keep_breaks(&line, &mut breaks);
    assert_eq!(breaks, vec![2, 5, 8]);
    assert_eq!(first_break(&line), 5);
}

#[test]
fn a_chips_box_reaches_its_padding_past_the_content_area_or_the_line_box() {
    use crate::bisim::chips::chip_bounds_for_tests as bounds;
    // Content area: 16 above the baseline at 20, 4 below; 2px beyond.
    let inline = bounds(&code(), px(10.)..px(40.), px(20.), px(16.), px(4.), px(24.));
    assert_eq!(inline.origin, point(px(10.), px(2.)));
    assert_eq!(inline.size, crate::size(px(30.), px(24.)));
    // An inline block stands on its line box (24 tall, its half leading 2
    // above the ascent), 1px beyond.
    let block = TextChip {
        inline_block: true,
        padding_y: px(1.),
        ..code()
    };
    let block = bounds(&block, px(10.)..px(40.), px(20.), px(16.), px(4.), px(24.));
    assert_eq!(block.origin, point(px(10.), px(1.)));
    assert_eq!(block.size, crate::size(px(30.), px(26.)));
}

struct Painter(Rc<dyn Fn(&mut Window, &mut App)>);

impl Render for Painter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let paint = self.0.clone();
        canvas(|_, _, _| {}, move |_, _, window, cx| paint(window, cx)).size_full()
    }
}

/// The quads `paint` leaves in the scene, as (x, width, top left radius, top
/// right radius), in logical pixels.
fn quads(paint: impl Fn(&mut Window, &mut App) + 'static) -> Vec<(f32, f32, f32, f32)> {
    let painted = Rc::new(RefCell::new(Vec::new()));
    let mut cx = TestAppContext::single();
    let window = cx.add_window({
        let painted = painted.clone();
        move |_, _| {
            Painter(Rc::new(move |window: &mut Window, cx: &mut App| {
                let before = window.next_frame.scene.quads.len();
                paint(window, cx);
                let scale = window.scale_factor();
                // A rounded quad goes to the scene in pieces of the same
                // bounds (its inside square, its edges rounded): one each.
                let mut quads: Vec<(f32, f32, f32, f32)> = Vec::new();
                for quad in &window.next_frame.scene.quads[before..] {
                    let quad = (
                        quad.bounds.origin.x.0 / scale,
                        quad.bounds.size.width.0 / scale,
                        quad.corner_radii.top_left.0 / scale,
                        quad.corner_radii.top_right.0 / scale,
                    );
                    match quads.last_mut() {
                        Some(last) if (last.0, last.1) == (quad.0, quad.1) => {
                            last.2 = last.2.max(quad.2);
                            last.3 = last.3.max(quad.3);
                        }
                        _ => quads.push(quad),
                    }
                }
                *painted.borrow_mut() = quads;
            }))
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    painted.take()
}

#[test]
fn a_line_with_a_chip_and_no_background_paints_the_chip() {
    let painted = quads(|window, cx| {
        let (line, text) = left_to_right(code());
        shaped(line, text)
            .paint_background(
                point(px(0.), px(0.)),
                px(24.),
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .unwrap();
    });
    assert_eq!(painted, vec![(20., 48., 4., 4.)]);
}

#[test]
fn a_chip_is_painted_under_a_selection_over_it() {
    use crate::{DecorationRun, black, blue};
    let painted = quads(|window, cx| {
        let (line, text) = left_to_right(code());
        let run = |len: u32, background_color| DecorationRun {
            len,
            color: black(),
            background_color,
            underline: None,
            strikethrough: None,
        };
        let mut line = shaped(line, text);
        // "od" selected.
        line.decoration_runs =
            SmallVec::from_vec(vec![run(3, None), run(2, Some(blue())), run(3, None)]);
        line.paint_background(
            point(px(0.), px(0.)),
            px(24.),
            TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();
    });
    // The chip first, whole, then the selection from "o" to "e".
    assert_eq!(painted, vec![(20., 48., 4., 4.), (34., 20., 0., 0.)]);
}

struct Paragraph {
    runs: Vec<crate::TextRun>,
    layout: Rc<RefCell<crate::TextLayout>>,
}

impl Render for Paragraph {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = crate::StyledText::new("a code b").with_runs(self.runs.clone());
        *self.layout.borrow_mut() = text.layout().clone();
        crate::div().w(px(400.)).text_size(px(16.)).child(text)
    }
}

/// How wide "a code b" is laid out in a text element, "code" in `font`.
fn width_with(font: crate::Font) -> Pixels {
    let run = |len: usize, font: crate::Font| crate::TextRun {
        len,
        font,
        color: crate::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut cx = TestAppContext::single();
    let layout = Rc::new(RefCell::new(crate::TextLayout::default()));
    let window = cx.add_window({
        let layout = layout.clone();
        move |_, _| Paragraph {
            runs: vec![
                run(2, crate::font("Inter")),
                run(4, font),
                run(2, crate::font("Inter")),
            ],
            layout,
        }
    });
    cx.update_window(window.into(), |_, window, cx: &mut App| {
        window.draw(cx).clear(cx)
    })
    .unwrap();
    let layout = layout.borrow();
    let line = layout.line_layout_for_index(0).unwrap();
    line.unwrapped_layout.width
}

#[test]
fn a_font_on_a_chip_lays_its_text_out_padded_in_a_text_element() {
    let plain = width_with(crate::font("Inter"));
    assert_eq!(
        width_with(crate::font("Inter").chip(code())),
        plain + px(8.)
    );
    assert_eq!(
        width_with(crate::font("Inter").chip(mention())),
        plain + px(4.)
    );
}

#[test]
fn a_chip_keeps_a_size_and_a_spacing_given_before_or_after_it() {
    let sized_first = crate::font("Inter").size_adjust(0.95).chip(code());
    let chip_first = crate::font("Inter").chip(code()).size_adjust(0.95);
    assert_eq!(sized_first.family, chip_first.family);
    let spaced_first = crate::font("Inter").letter_spacing(0.02).chip(code());
    let chip_first = crate::font("Inter").chip(code()).letter_spacing(0.02);
    assert_eq!(spaced_first.family, chip_first.family);
    // Another chip replaces it; none of these is the plain family.
    let other = crate::font("Inter").chip(code()).chip(mention());
    assert_eq!(other.family, crate::font("Inter").chip(mention()).family);
    assert_ne!(other.family, crate::font("Inter").family);
}

/// The glyphs of `layout` as `(byte index, x)`, left to right, in face 0,
/// skipping the bytes of `skip` (characters a shaper gives no glyph).
fn glyphs_skipping(text: &str, skip: &[usize]) -> Vec<(usize, f32)> {
    text.char_indices()
        .map(|(index, _)| index)
        .filter(|index| !skip.contains(index))
        .enumerate()
        .map(|(ix, index)| (index, ix as f32 * 10.))
        .collect()
}

/// A time as the web draws it: an inline block, kept whole.
fn time() -> TextChip {
    TextChip {
        padding_x: px(4.),
        padding_y: px(1.),
        inline_block: true,
        nowrap: false,
        ..code()
    }
}

#[test]
fn a_row_breaks_before_the_isolate_a_mention_opens_after_a_space() {
    // "ab with @cd e", the mention isolated: the isolate's marks (bytes 8 and 14) have no
    // glyph, as DirectWrite shapes them, so the break before the mention
    // starts no cluster. Upstream's wrap dropped it, and "with" went to the
    // next row with the mention; the web breaks between them.
    let text = "ab with \u{2068}@cd\u{2069} e";
    let (open, close) = (8, 14);
    for chip in [None, Some(mention()), Some(time())] {
        let mut line = layout(text, &glyphs_skipping(text, &[open, close]));
        if let Some(chip) = chip {
            let chip = chipped(FontId(0), 1.0, chip);
            lay_out(
                &mut line,
                text,
                &runs(&[
                    (open, FontId(0)),
                    (close + 3 - open, chip),
                    (text.len() - close - 3, FontId(0)),
                ]),
                &NoopTextSystem::new(),
            );
        }
        // Narrower than "ab with @cd", wider than "ab with ".
        let wraps = line.compute_wrap_boundaries(text, px(90.), None, &mut Default::default());
        let first = wraps
            .first()
            .map(|wrap| line.runs[wrap.run_ix].glyphs[wrap.glyph_ix].index);
        assert_eq!(first, Some(11), "{chip:?}");
        if chip.is_some() {
            // The row begins with the chip's padding.
            let wrap = wraps[0];
            let (_, pad) = chip_and_padding(line.runs[wrap.run_ix].font_id);
            assert_eq!(pad, LEFT, "{chip:?}");
        }
    }
    // Only a break before such marks comes back: one before a character the
    // shaper merged into the cluster before it stays dropped.
    use crate::bisim::bidi::breaks_before_controls;
    let text = "ab \u{2068}cd\u{2069} e";
    let mut breaks = vec![12];
    breaks_before_controls(text, &|index| ![3, 8].contains(&index), &mut breaks);
    assert_eq!(breaks, vec![3, 12]);
    let mut breaks = vec![];
    breaks_before_controls("ab cd \u{2068}e", &|index| index != 3, &mut breaks);
    assert_eq!(breaks, Vec::<usize>::new());
}

#[test]
fn a_right_to_left_row_breaks_before_the_isolate_a_mention_opens() {
    // "אב גד @cd הו", the mention isolated, right to left, the mention on a chip: wrapped in
    // logical order, the second row begins with the mention, not "גד".
    let text = "אב גד \u{2068}@cd\u{2069} הו";
    let (open, close) = (10, 16);
    // Visually: ו ה ' ' @ c d ' ' ד ג ' ' ב א, the isolate's marks unshaped.
    let visual = [22, 20, 19, 13, 14, 15, 9, 7, 5, 4, 2, 0];
    let mut line = layout(
        text,
        &visual
            .iter()
            .enumerate()
            .map(|(ix, &index)| (index, ix as f32 * 10.))
            .collect::<Vec<_>>(),
    );
    lay_out(
        &mut line,
        text,
        &runs(&[
            (open, FontId(0)),
            (close + 3 - open, chipped(FontId(0), 1.0, mention())),
            (text.len() - close - 3, FontId(0)),
        ]),
        &NoopTextSystem::new(),
    );
    let unwrapped = Arc::new(line);
    let wraps = unwrapped.compute_wrap_boundaries(text, px(70.), None, &mut Default::default());
    let wrapped = wrap_logically(
        Arc::new(WrappedLineLayout {
            unwrapped_layout: unwrapped,
            wrap_boundaries: wraps,
            wrap_width: Some(px(70.)),
        }),
        text,
        None,
    );
    let line = &wrapped.unwrapped_layout;
    let mut rows = vec![Vec::new()];
    let mut wraps = wrapped.wrap_boundaries.iter().peekable();
    for (run_ix, run) in line.runs.iter().enumerate() {
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            if wraps.peek() == Some(&&WrapBoundary { run_ix, glyph_ix }) {
                wraps.next();
                rows.push(Vec::new());
            }
            rows.last_mut().unwrap().push(glyph.index);
        }
    }
    for row in &mut rows {
        row.sort_unstable();
    }
    // Every glyph placed once, the chip's padding (on '@', 13) with it.
    assert_eq!(
        rows,
        vec![vec![0, 2, 4, 5, 7, 9], vec![13, 13, 14, 15, 19, 20, 22]],
        "{rows:?}"
    );
}

/// The cuts of `line` painted at the origin with rows 20px tall, its chip
/// fonts 12px above the baseline and 4px below.
fn cuts(line: &LineLayout, wraps: &[WrapBoundary]) -> Vec<Cut> {
    let at = (point(px(0.), px(0.)), px(20.), &TextAlign::Left, None);
    cuts_with(at, line, wraps, RowGrid::PLAIN, |_| (px(12.), px(4.))).into_vec()
}

/// A band over `band` on the row at `row_top` as the cuts leave it: each
/// part's x range, and its height where an inline block's text stands.
fn band(
    line: &LineLayout,
    wraps: &[WrapBoundary],
    band: (f32, f32),
    row_top: f32,
) -> Vec<(f32, f32, Option<(f32, f32)>)> {
    band_parts(px(band.0)..px(band.1), px(row_top), &cuts(line, wraps))
        .into_iter()
        .map(|(x, y)| (x.start.0, x.end.0, y.map(|y| (y.start.0, y.end.0))))
        .collect()
}

#[test]
fn start_only_padding_follows_the_paragraph_and_wraps_once_with_the_chip() {
    let mark = TextChip {
        padding_start: px(6.),
        ..TextChip::default()
    };
    let (ltr, _) = left_to_right(mark);
    assert_eq!(ltr.width, px(86.));
    assert_eq!(glyphs(&ltr)[3].1, 26.);
    let wraps = [boundary_at(&ltr, 2)];
    assert_eq!(band(&ltr, &wraps, (0., 66.), 20.), vec![(6., 66., None)]);
    let (rtl, _) = right_to_left(mark);
    assert_eq!(rtl.width, px(86.));
    assert_eq!(
        band(&rtl, &[], (0., 86.), 0.),
        vec![(0., 50., None), (56., 86., None)]
    );
    let (both, _) = right_to_left(TextChip {
        padding_x: px(2.),
        ..mark
    });
    assert_eq!(
        band(&both, &[], (0., 90.), 0.),
        vec![(0., 30., None), (32., 52., None), (60., 90., None)]
    );
}

#[test]
fn start_padding_for_an_opposite_direction_chip_uses_the_base_even_when_forced() {
    let text = "rt اب";
    let mark = TextChip {
        padding_start: px(6.),
        ..TextChip::default()
    };
    let runs = runs(&[(3, FontId(0)), (4, chipped(FontId(0), 1., mark))]);
    let mut ltr = layout(text, &[(0, 0.), (1, 10.), (2, 20.), (5, 30.), (3, 40.)]);
    lay_out(&mut ltr, text, &runs, &NoopTextSystem::new());
    assert_eq!(glyphs(&ltr)[4].1, 36.);
    assert_eq!(ltr.width, px(56.));
    let mut rtl = layout(text, &[(5, 0.), (3, 10.), (2, 20.), (0, 30.), (1, 40.)]);
    crate::bisim::chips::lay_out(
        &mut rtl,
        text,
        &runs,
        &NoopTextSystem::new(),
        crate::LayoutDirection::Rtl,
    );
    assert_eq!(
        band(&rtl, &[], (0., 56.), 0.),
        vec![(0., 20., None), (26., 56., None)]
    );
}

#[test]
fn a_selection_over_a_chip_leaves_its_side_paddings_unpainted() {
    let (line, _) = left_to_right(code());
    // "a " 0..20, the left padding 20..24, "code" 24..64, the gap 64..68,
    // " b" 68..88: a selection of all of it, as Chrome paints one over an
    // inline box with padding.
    assert_eq!(
        band(&line, &[], (0., 88.), 0.),
        vec![(0., 20., None), (24., 64., None), (68., 88., None)]
    );
    // One starting inside the chip and running past it keeps its text and
    // skips the gap on its right.
    assert_eq!(
        band(&line, &[], (34., 78.), 0.),
        vec![(34., 64., None), (68., 78., None)]
    );
    // One inside the chip's text alone is unchanged.
    assert_eq!(band(&line, &[], (34., 54.), 0.), vec![(34., 54., None)]);
}

#[test]
fn a_selection_over_a_right_to_left_chip_leaves_its_paddings_unpainted() {
    let (line, _) = right_to_left(code());
    let xs = glyphs(&line);
    let left = xs.iter().find(|glyph| glyph.2 == LEFT).unwrap().1;
    let right = xs.iter().find(|glyph| glyph.2 == RIGHT).unwrap().1;
    // The padding on the left is the blank glyph's 4px; the one on the
    // right the gap after the rightmost glyph (10px wide).
    assert_eq!(
        band(&line, &[], (0., line.width.0), 0.),
        vec![
            (0., left, None),
            (left + 4., right + 10., None),
            (right + 14., line.width.0, None)
        ]
    );
}

#[test]
fn a_selection_over_a_chip_cut_by_a_row_break_skips_each_rows_padding_only() {
    let (line, _) = left_to_right(code());
    // Rows "a co" (top 0) and "de b" (top 20): the padding on the left is on
    // the first row, the gap on the right on the second; the cut ends are
    // painted.
    let wraps = [boundary_at(&line, 4)];
    assert_eq!(
        band(&line, &wraps, (0., 44.), 0.),
        vec![(0., 20., None), (24., 44., None)]
    );
    assert_eq!(
        band(&line, &wraps, (0., 44.), 20.),
        vec![(0., 20., None), (24., 44., None)]
    );
}

#[test]
fn a_selection_over_an_inline_block_stays_in_its_line_box() {
    // A time: its text's selection is as tall as the block's own line box
    // (here the row's: 20 tall from the row's top), not its padding.
    let (line, _) = left_to_right(TextChip {
        padding_y: px(1.),
        ..time()
    });
    assert_eq!(
        band(&line, &[], (0., 88.), 0.),
        vec![
            (0., 20., None),
            (24., 64., Some((0., 20.))),
            (68., 88., None)
        ]
    );
}

#[test]
fn a_chip_covered_by_its_backgrounds_leaves_no_padding_out() {
    // A chip inside a closed spoiler: the spoiler's band covers it whole.
    let (line, _) = left_to_right(TextChip {
        backgrounds_cover_padding: true,
        ..code()
    });
    assert_eq!(band(&line, &[], (0., 88.), 0.), vec![(0., 88., None)]);
    // A line without chips leaves nothing out.
    let plain = layout("ab", &[(0, 0.), (1, 10.)]);
    assert!(cuts(&plain, &[]).is_empty());
}
