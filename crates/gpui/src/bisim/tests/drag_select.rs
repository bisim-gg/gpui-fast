//! Tests of `bisim::drag_select`: drags over mixed Persian and English lines,
//! against what a browser selects for the same drags.
//!
//! The glyphs are where DirectWrite put them for the Bisim app's fonts at
//! 15px (Vazirmatn and Inter), right-aligned in a 600px box as the app
//! paints a Persian message; the pointer positions and what each drag
//! selected are a browser's, measured with the same fonts, text and box
//! (a headless browser driven by real mouse events). The two layouts agree
//! to within 0.25px, so the browser's pointer x positions fall on the same
//! halves of the same glyphs here.

use crate::bisim::drag_select::{DragRow, drag_rows};
use crate::{
    FontId, GlyphId, LineLayout, Pixels, ShapedGlyph, ShapedRun, SharedString, WrapBoundary,
    WrappedLine, WrappedLineLayout, point, px,
};
use smallvec::SmallVec;
use std::ops::Range;
use std::sync::Arc;

/// A one-row line showing `text`, its glyphs at the window x positions
/// `glyphs` gives by byte, the row ending at x 600.
struct Laid {
    text: &'static str,
    left: f32,
    row: DragRow,
}

fn laid(text: &'static str, glyphs: &[(usize, f32)]) -> Laid {
    let left = glyphs.iter().map(|(_, x)| *x).fold(f32::INFINITY, f32::min);
    let mut sorted = glyphs.to_vec();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let layout = LineLayout {
        font_size: px(15.),
        width: px(600. - left),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: sorted
                .iter()
                .map(|(index, x)| ShapedGlyph {
                    id: GlyphId(0),
                    position: point(px(x - left), px(0.)),
                    index: *index,
                    is_emoji: false,
                })
                .collect(),
        }],
        len: text.len(),
    };
    let line = WrappedLine {
        layout: Arc::new(WrappedLineLayout {
            unwrapped_layout: Arc::new(layout),
            wrap_boundaries: SmallVec::new(),
            wrap_width: None,
        }),
        text: SharedString::new_static(text),
        decoration_runs: Vec::new(),
    };
    let row = drag_rows(&line).remove(0);
    Laid { text, left, row }
}

impl Laid {
    fn x(&self, window_x: f32) -> Pixels {
        px(window_x - self.left)
    }

    /// What a drag pressed at `press` selects as it moves to each of
    /// `moves`, as text.
    fn drag(&self, press: f32, moves: &[f32]) -> Vec<&'static str> {
        moves
            .iter()
            .map(|to| {
                let range: Range<usize> = self.row.range_between(self.x(press), self.x(*to));
                &self.text[range]
            })
            .collect()
    }
}

/// «سرور RedLine RP» as the app lays it out.
fn server_line() -> Laid {
    laid(
        "سرور RedLine RP",
        &[
            (9, 485.823),
            (10, 495.476),
            (11, 504.221),
            (12, 513.406),
            (13, 521.887),
            (14, 525.520),
            (15, 534.382),
            (16, 543.127),
            (17, 547.346),
            (18, 557.000),
            (8, 566.580),
            (6, 570.798),
            (4, 575.933),
            (2, 582.378),
            (0, 588.171),
        ],
    )
}

/// «زمان خرید هم 25 آبان ساعت 14:14 دقیقه» as the app lays it out.
fn time_line() -> Laid {
    laid(
        "زمان خرید هم 25 آبان ساعت 14:14 دقیقه",
        &[
            (58, 347.849),
            (56, 355.627),
            (54, 363.091),
            (52, 368.533),
            (50, 375.388),
            (49, 382.566),
            (44, 386.785),
            (45, 392.886),
            (46, 402.576),
            (47, 406.897),
            (48, 412.998),
            (43, 422.688),
            (41, 426.907),
            (39, 440.845),
            (37, 448.667),
            (35, 452.593),
            (34, 464.421),
            (32, 468.640),
            (30, 478.792),
            (28, 482.717),
            (26, 487.141),
            (25, 490.620),
            (23, 494.839),
            (24, 503.987),
            (22, 512.886),
            (20, 517.104),
            (18, 526.611),
            (17, 537.034),
            (15, 541.252),
            (13, 549.229),
            (11, 553.901),
            (9, 559.695),
            (8, 569.744),
            (6, 573.962),
            (4, 584.114),
            (2, 588.040),
            (0, 594.866),
        ],
    )
}

// The browser's x positions on «سرور RedLine RP»: 597 is three quarters of the
// «س», 579 the middle of «و», 569 the middle of the space before "RedLine",
// 567 and 568 just right of where that space meets "RP", 566 just left of
// it, 562 the middle of "P", 509 the middle of "d", 493 and 488 three and one
// quarters of the first "R", 466 and 598 beside the row.

#[test]
fn from_persian_into_english_the_highlight_stays_between_the_ends() {
    let line = server_line();
    assert_eq!(
        line.drag(579., &[569., 567., 562., 509.]),
        ["ر", "ر ", "ر ", "ر Red"]
    );
    assert_eq!(
        line.drag(597., &[579., 569., 562., 488., 466.]),
        ["سرو", "سرور", "سرور ", "سرور RedLine RP", "سرور RedLine RP"]
    );
}

#[test]
fn from_english_into_persian_the_highlight_stays_between_the_ends() {
    let line = server_line();
    assert_eq!(
        line.drag(509., &[562., 567., 569., 579.]),
        ["Line RP", "Line RP", " Red", "ر Red"]
    );
    assert_eq!(
        line.drag(509., &[566., 568., 579.]),
        ["Line RP", "Line RP", "ر Red"]
    );
}

#[test]
fn a_press_where_the_runs_meet_takes_the_side_the_drag_goes_to() {
    let line = server_line();
    // Pressed where the space meets "RP": to the right the space and «ر»,
    // to the left the end of the English run, though both start at one x.
    assert_eq!(line.drag(567., &[569., 579.]), [" ", "ر "]);
    assert_eq!(line.drag(567., &[562., 509.]), ["", "Line RP"]);
    assert_eq!(line.drag(566., &[562., 509.]), ["", "Line RP"]);
    assert_eq!(line.drag(568., &[579.]), ["ر "]);
}

#[test]
fn the_left_edge_of_a_persian_row_is_its_end_and_its_english_run_start() {
    let line = server_line();
    // Pressed on the first quarter of "R", on the row's left edge, which is
    // both where the English run starts and where the paragraph ends.
    assert_eq!(line.drag(488., &[493., 509.]), ["R", "Red"]);
    assert_eq!(line.drag(598., &[466.]), ["سرور RedLine RP"]);
}

#[test]
fn digits_inside_persian_select_as_the_browser_selects_them() {
    let line = time_line();
    // 445 is the middle of «ع», 398 of the first "4", 405 of ":", 418 of
    // the last "4" (its right half), 366 of «ی».
    assert_eq!(
        line.drag(445., &[398., 405., 418.]),
        ["عت 14", "عت 14:", "عت "]
    );
    assert_eq!(line.drag(405., &[418., 366.]), ["14", "14 دق"]);
    assert_eq!(line.drag(398., &[445.]), ["عت 14"]);
    // 499 is the middle of "2", 508 of "5" (its left half), 485 of «ب».
    assert_eq!(line.drag(499., &[508., 485.]), ["2", " آ"]);
}

#[test]
fn a_caret_falls_on_the_half_of_the_glyph_under_the_point_read_in_its_direction() {
    let line = server_line();
    let hit = |x: f32| line.row.hit(line.x(x)).0;
    // "R" reads left to right: its left half before it, its right half after.
    assert_eq!(hit(488.), 9);
    assert_eq!(hit(493.), 10);
    // «و» reads right to left: its right half before it, its left half after.
    assert_eq!(hit(581.), 4);
    assert_eq!(hit(577.), 6);
    // Beside a Persian row: its start on the right, its end on the left.
    assert_eq!(hit(605.), 0);
    assert_eq!(hit(470.), line.text.len());
}

#[test]
fn where_runs_meet_both_carets_stand_at_one_x() {
    let line = server_line();
    let mut at_junction = line.row.carets_at(line.x(566.58)).to_vec();
    at_junction.sort();
    assert_eq!(at_junction, [9, 19], "\"RP\" meets the space");
    let mut at_left = line.row.carets_at(line.x(485.823)).to_vec();
    at_left.sort();
    assert_eq!(at_left, [9, 19], "the row's left edge");
}

#[test]
fn a_drag_going_on_past_the_row_takes_the_caret_toward_its_rest() {
    let line = server_line();
    let edge = |x: f32, rest_after: bool| line.row.edge_caret(line.x(x), rest_after);
    // On "P", the rest of the selection in a later row or text: from here
    // to the paragraph's end, which lies to the left, so "RedLine RP" goes.
    assert_eq!(edge(562., true), 9);
    // The rest before: from the paragraph's start (the right) to here.
    assert_eq!(edge(562., false), 9);
    // On the left edge with the rest after: nothing of this row is left.
    assert_eq!(edge(466., true), line.text.len());
    assert_eq!(edge(466., false), line.text.len());
}

/// `text` laid out `width` wide with a glyph per entry of `glyphs` (its
/// byte, its x), cut into rows before each glyph number in `breaks`.
fn line_of(
    text: &'static str,
    width: f32,
    glyphs: &[(usize, f32)],
    breaks: &[usize],
) -> WrappedLine {
    WrappedLine {
        layout: Arc::new(WrappedLineLayout {
            unwrapped_layout: Arc::new(LineLayout {
                font_size: px(15.),
                width: px(width),
                ascent: px(12.),
                descent: px(4.),
                runs: vec![ShapedRun {
                    font_id: FontId(0),
                    glyphs: glyphs
                        .iter()
                        .map(|(index, x)| ShapedGlyph {
                            id: GlyphId(0),
                            position: point(px(*x), px(0.)),
                            index: *index,
                            is_emoji: false,
                        })
                        .collect(),
                }],
                len: text.len(),
            }),
            wrap_boundaries: breaks
                .iter()
                .map(|glyph_ix| WrapBoundary {
                    run_ix: 0,
                    glyph_ix: *glyph_ix,
                })
                .collect(),
            wrap_width: None,
        }),
        text: SharedString::new_static(text),
        decoration_runs: Vec::new(),
    }
}

#[test]
fn a_drag_to_the_edge_of_an_isolated_name_stops_before_its_closing_mark() {
    // «سل» then "Hi" isolated, then «را», right to left; the isolate's
    // marks have no glyph. Left to right: ا ر, a space, H i, a space, ل س.
    let text = "\u{633}\u{644} \u{2068}Hi\u{2069} \u{631}\u{627}";
    let (h, pdi) = (text.find('H').unwrap(), text.find('\u{2069}').unwrap());
    let glyphs = [
        (text.find('\u{627}').unwrap(), 0.),
        (text.find('\u{631}').unwrap(), 10.),
        (pdi + 3, 20.),
        (h, 30.),
        (h + 1, 40.),
        (4, 50.),
        (2, 60.),
        (0, 70.),
    ];
    let row = drag_rows(&line_of(text, 80., &glyphs, &[])).remove(0);
    let drag = |from: f32, to: f32| &text[row.range_between(px(from), px(to))];
    // From «س» to the left edge of "H": the name, not its closing mark.
    assert_eq!(drag(77., 30.5), "\u{633}\u{644} \u{2068}Hi");
    // To the right edge of "i": the opening mark, which sits there.
    assert_eq!(drag(77., 49.5), "\u{633}\u{644} \u{2068}");
    // From the right half of the space after the name leftward over «ر»:
    // the closing mark goes with that space.
    assert_eq!(drag(28., 15.), "\u{2069} \u{631}");
}

#[test]
fn the_end_of_a_soft_wrapped_row_is_before_the_spaces_hanging_there() {
    // "ab cd" left to right, cut after the space: "ab " and "cd".
    let text = "ab cd";
    let line = line_of(
        text,
        50.,
        &[(0, 0.), (1, 10.), (2, 20.), (3, 30.), (4, 40.)],
        &[3],
    );
    let rows = drag_rows(&line);
    let first = &rows[0];
    let drag = |from: f32, to: f32| &text[first.range_between(px(from), px(to))];
    assert_eq!(drag(2., 35.), "ab", "past the row's right edge");
    assert_eq!(drag(2., 25.), "ab", "on the hanging space");
    assert_eq!(drag(2., 15.), "ab", "on the right half of \"b\"");
    // Into the next row the space is taken along.
    assert_eq!(first.edge_caret(px(2.), true), 0);
    assert_eq!(rows[1].edge_caret(px(32.), false), 3);
    // A row of right-to-left text ends on its left: «اب » then «ت», the
    // space at the left of the first row.
    let text = "\u{627}\u{628} \u{62a}";
    let line = line_of(text, 40., &[(4, 0.), (2, 10.), (0, 20.), (5, 30.)], &[3]);
    let rows = drag_rows(&line);
    assert_eq!(rows[0].range_between(px(28.), px(-5.)), 0..4);
    assert_eq!(rows[0].range_between(px(28.), px(5.)), 0..4);
}

/// Where a drag's end is put, as the browser's run put it: on the glyph
/// cluster holding a byte on a row, at a fraction of its width from its left
/// edge, or 10px beside a row.
#[derive(Clone, Copy, Debug)]
enum End {
    On(usize, usize, f32),
    Left(usize),
    Right(usize),
}
use End::{Left, On, Right};

impl End {
    fn place(self, rows: &[DragRow]) -> (usize, Pixels) {
        match self {
            On(row, byte, fraction) => {
                let cell = rows[row]
                    .cells
                    .iter()
                    .find(|cell| cell.logical.contains(&byte) || cell.logical.start == byte)
                    .unwrap();
                (row, cell.x.start + (cell.x.end - cell.x.start) * fraction)
            }
            Left(row) => (row, rows[row].x.start - px(10.)),
            Right(row) => (row, rows[row].x.end + px(10.)),
        }
    }
}

/// What a drag over a line's rows from `anchor` to `focus` selects, as
/// `TextLayout::selection_for_drag` puts a line's rows together.
fn select(rows: &[DragRow], anchor: End, focus: End) -> Range<usize> {
    let (anchor, focus) = (anchor.place(rows), focus.place(rows));
    if anchor.0 == focus.0 {
        return rows[anchor.0].range_between(anchor.1, focus.1);
    }
    let (first, second) = if anchor.0 < focus.0 {
        (anchor, focus)
    } else {
        (focus, anchor)
    };
    let start = rows[first.0].edge_caret(first.1, true);
    let end = rows[second.0].edge_caret(second.1, false);
    start.min(end)..start.max(end)
}

/// A drag pressed at `press` and moved to each of `moves` selects the range
/// beside it.
fn check(rows: &[DragRow], press: End, moves: &[(End, Range<usize>)]) {
    for (to, want) in moves {
        assert_eq!(&select(rows, press, *to), want, "from {press:?} to {to:?}");
    }
}

// The app's own layouts (DirectWrite, Vazirmatn and Inter at 15px), as the
// app's selectable text in a window laid them out: the glyphs of each line
// (byte, x) in the order shaped, its width and its wrap points.

fn isolated() -> Vec<DragRow> {
    drag_rows(&line_of(
        "\u{67e}\u{6cc}\u{627}\u{645} \u{2068}Banana Tester\u{2069} \u{631}\u{627} \u{641}\u{631}\u{633}\u{62a}\u{627}\u{62f}",
        186.541,
        &[
            (44, 0.000),
            (42, 7.178),
            (40, 11.104),
            (38, 16.846),
            (36, 27.502),
            (34, 33.296),
            (33, 40.151),
            (31, 44.370),
            (29, 46.824),
            (28, 51.958),
            (12, 56.177),
            (13, 65.991),
            (14, 74.414),
            (15, 83.276),
            (16, 91.699),
            (17, 100.562),
            (18, 108.984),
            (19, 113.203),
            (20, 122.886),
            (21, 131.631),
            (22, 139.548),
            (23, 144.456),
            (24, 153.201),
            (8, 158.848),
            (6, 163.066),
            (4, 171.987),
            (2, 175.913),
            (0, 181.355),
        ],
        &[],
    ))
}

fn time_wrapped() -> Vec<DragRow> {
    drag_rows(&line_of(
        "\u{632}\u{645}\u{627}\u{646} \u{62e}\u{631}\u{6cc}\u{62f} \u{647}\u{645} 25 \u{622}\u{628}\u{627}\u{646} \u{633}\u{627}\u{639}\u{62a} 14:14 \u{62f}\u{642}\u{6cc}\u{642}\u{647}",
        252.151,
        &[
            (34, 0.000),
            (32, 4.219),
            (30, 14.370),
            (28, 18.296),
            (26, 22.720),
            (25, 26.199),
            (23, 30.417),
            (24, 39.565),
            (22, 48.464),
            (20, 52.683),
            (18, 62.190),
            (17, 72.612),
            (15, 76.831),
            (13, 84.807),
            (11, 89.480),
            (9, 95.273),
            (8, 105.322),
            (6, 109.541),
            (4, 119.692),
            (2, 123.618),
            (0, 130.444),
            (58, 135.579),
            (56, 143.357),
            (54, 150.820),
            (52, 156.262),
            (50, 163.118),
            (49, 170.295),
            (44, 174.514),
            (45, 180.615),
            (46, 190.305),
            (47, 194.626),
            (48, 200.728),
            (43, 210.417),
            (41, 214.636),
            (39, 228.574),
            (37, 236.396),
            (35, 240.322),
        ],
        &[21],
    ))
}

fn server_wrapped() -> Vec<DragRow> {
    drag_rows(&line_of(
        "\u{633}\u{631}\u{648}\u{631} RedLine RP \u{648} \u{6a9}\u{627}\u{646}\u{627}\u{644}\u{200c}\u{647}\u{627}\u{6cc} \u{62f}\u{6cc}\u{6af}\u{631} \u{647}\u{645} \u{647}\u{633}\u{62a}",
        277.507,
        &[
            (19, 0.000),
            (9, 4.219),
            (10, 13.872),
            (11, 22.617),
            (12, 31.802),
            (13, 40.283),
            (14, 43.916),
            (15, 52.778),
            (16, 61.523),
            (17, 65.742),
            (18, 75.396),
            (8, 84.976),
            (6, 89.194),
            (4, 94.329),
            (2, 100.774),
            (0, 106.567),
            (56, 118.396),
            (54, 122.615),
            (52, 132.122),
            (51, 142.544),
            (49, 146.763),
            (47, 152.556),
            (45, 160.217),
            (43, 164.890),
            (42, 172.068),
            (40, 176.287),
            (38, 186.870),
            (36, 190.796),
            (33, 201.218),
            (31, 201.218),
            (29, 210.813),
            (27, 214.739),
            (25, 219.016),
            (23, 222.942),
            (22, 229.600),
            (20, 233.818),
            (61, 240.483),
            (59, 254.421),
            (57, 267.085),
        ],
        &[16, 36],
    ))
}

fn english_wrapped() -> Vec<DragRow> {
    drag_rows(&line_of(
        "Hello there, this is a test message for selection",
        331.201,
        &[
            (0, 0.000),
            (1, 11.147),
            (2, 19.893),
            (3, 23.525),
            (4, 27.158),
            (5, 36.152),
            (6, 40.371),
            (7, 45.278),
            (8, 54.148),
            (9, 62.893),
            (10, 68.540),
            (11, 77.285),
            (12, 81.606),
            (13, 85.825),
            (14, 90.732),
            (15, 99.602),
            (16, 103.235),
            (17, 111.152),
            (18, 115.371),
            (19, 119.004),
            (20, 126.921),
            (21, 131.140),
            (22, 139.563),
            (23, 143.782),
            (24, 148.689),
            (25, 157.434),
            (26, 165.352),
            (27, 170.259),
            (28, 174.478),
            (29, 187.617),
            (30, 196.362),
            (31, 204.280),
            (32, 212.197),
            (33, 220.620),
            (34, 229.819),
            (35, 238.564),
            (36, 242.783),
            (37, 248.335),
            (38, 257.329),
            (39, 262.976),
            (40, 267.195),
            (41, 275.112),
            (42, 283.857),
            (43, 287.490),
            (44, 296.235),
            (45, 304.805),
            (46, 309.712),
            (47, 313.345),
            (48, 322.339),
        ],
        &[28],
    ))
}

/// Drags the browser ran on the same texts, fonts and widths, each end at
/// the same fraction of the same glyph: a name isolated in a Persian
/// sentence, a Persian sentence with numbers in two rows, a Persian and
/// English one in three, and an English one in two. What each selects is
/// the browser's. (Its drags ending inside the «لا» of «سلام» are not here:
/// that ligature is one cluster here, see `docs/bisim.md`.)
#[test]
fn drags_on_the_apps_layouts_select_what_the_browser_selects() {
    // 1a: press 0.5 of 67e, drag left over the isolate, then 631 of 631627
    check(
        &isolated(),
        On(0, 0, 0.423),
        &[
            (On(0, 24, 0.948), 2..12),
            (On(0, 24, 0.064), 2..24),
            (On(0, 12, 0.515), 2..13),
            (On(0, 12, 0.006), 2..25),
            (On(0, 29, 0.473), 2..31),
            (Left(0), 2..46),
        ],
    );
    // 1b: press 0.02 of B, drag right onto 645 of 67e6cc627645, then beside_
    check(
        &isolated(),
        On(0, 12, 0.006),
        &[(On(0, 6, 0.503), 6..25), (Right(0), 0..25)],
    );
    // 1a c1
    check(
        &time_wrapped(),
        On(0, 0, 0.806),
        &[
            (On(0, 18, 0.518), 0..18),
            (Left(0), 0..34),
            (On(1, 35, 0.493), 0..37),
            (Left(1), 0..60),
        ],
    );
    // 1b c1
    check(
        &time_wrapped(),
        On(1, 58, 0.46),
        &[
            (Right(0), 0..60),
            (On(0, 24, 0.228), 24..60),
            (On(0, 24, 0.789), 23..60),
        ],
    );
    // 1b-junctions c1
    check(
        &time_wrapped(),
        On(1, 58, 0.46),
        &[
            (On(0, 22, 0.978), 22..60),
            (On(0, 22, 0.03), 23..60),
            (On(0, 24, 0.902), 23..60),
            (On(0, 24, 0.004), 24..60),
            (On(0, 23, 0.892), 24..60),
            (On(0, 23, 0.019), 25..60),
            (On(0, 25, 0.804), 25..60),
            (On(0, 25, 0.096), 26..60),
        ],
    );
    // 2a c2
    check(
        &server_wrapped(),
        On(1, 20, 0.55),
        &[
            (On(0, 18, 0.94), 9..20),
            (On(0, 9, 0.103), 19..20),
            (Left(0), 19..20),
        ],
    );
    // 2b c2
    check(
        &server_wrapped(),
        On(0, 18, 0.94),
        &[(On(1, 40, 0.491), 9..42), (Left(1), 9..56)],
    );
    // 3 c3
    check(
        &english_wrapped(),
        On(0, 7, 0.533),
        &[
            (Right(0), 8..27),
            (On(0, 26, 0.822), 8..27),
            (On(0, 27, 0.5), 8..27),
            (On(1, 28, 0.0), 8..28),
        ],
    );
}

#[test]
fn a_mark_opening_an_isolate_on_the_next_row_is_not_the_row_end() {
    // "ab ", then "cd" isolated on the next row; the marks have no glyph
    // (DirectWrite with Segoe UI at 16px, its x positions).
    let text = "ab \u{2068}cd\u{2069}";
    let line = line_of(
        text,
        38.742_188,
        &[
            (0, 0.),
            (1, 8.140_625),
            (2, 17.546_875),
            (6, 21.929_688),
            (7, 29.320_313),
        ],
        &[3],
    );
    let rows = drag_rows(&line);
    assert_eq!(&text[rows[0].range_between(px(2.), px(35.))], "ab");
    // Into the next row the space and the mark are taken along.
    assert_eq!(rows[0].edge_caret(px(2.), true), 0);
    assert_eq!(rows[1].edge_caret(px(23.), false), 6);
}

#[test]
fn a_tab_between_latin_words_in_a_persian_row_reads_right_to_left() {
    // «سلام a<tab>b»: the tab takes the paragraph's level (UAX #9 L1), so
    // left to right: b, the tab, a, a space, «سلام» (DirectWrite with Segoe
    // UI at 16px, its x positions).
    let text = "\u{633}\u{644}\u{627}\u{645} a\tb";
    let line = line_of(
        text,
        73.406_25,
        &[
            (11, 0.),
            (10, 9.406_25),
            (9, 28.820_313),
            (8, 36.960_938),
            (6, 41.343_75),
            (4, 50.695_313),
            (2, 56.039_063),
            (0, 60.046_875),
        ],
        &[],
    );
    let row = drag_rows(&line).remove(0);
    // Its right half, beside "a", is before it; its left half, beside "b",
    // after it.
    assert_eq!(row.hit(px(27.)).0, 10);
    assert_eq!(row.hit(px(12.)).0, 11);
}

#[test]
fn a_mark_a_hair_right_of_its_letter_leaves_the_letter_its_halves() {
    // א ב, a zero width non-joiner, ג, right to left; the mark's x is the
    // letter's to within a float's last bit.
    let text = "\u{5d0}\u{5d1}\u{200c}\u{5d2}";
    let line = line_of(
        text,
        30.,
        &[(7, 0.), (2, 10.), (4, 10.000_001), (0, 20.)],
        &[],
    );
    let row = drag_rows(&line).remove(0);
    // ב's right half is before it, its left half after it.
    assert_eq!(row.hit(px(18.)).0, 2);
    assert_eq!(row.hit(px(12.)).0, 4);
}

#[test]
fn a_pile_of_marks_at_one_x_keeps_a_drag_cheap() {
    // "a", 2000 zero width spaces, "b": every space's glyph at one x.
    let text: &'static str = Box::leak(format!("a{}b", "\u{200b}".repeat(2000)).into_boxed_str());
    let mut glyphs = vec![(0, 0.)];
    glyphs.extend((0..2000).map(|i| (1 + 3 * i, 10.)));
    glyphs.push((text.len() - 1, 10.));
    let line = line_of(text, 20., &glyphs, &[]);
    let row = drag_rows(&line).remove(0);
    let started = std::time::Instant::now();
    let range = row.range_between(px(7.), px(11.));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(range, 1..text.len() - 1);
}
