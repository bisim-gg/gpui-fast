//! Tests of `bisim::bidi`, most of them ported from Zed PR #57239 and
//! adapted to where the caret mapping lives here (`ShapedLine`,
//! `WrappedLine` and `CaretStops`, which know the text).

use crate::bisim::bidi::{
    CaretStops, has_bidi, paragraph_direction, split_layout, unembed, wrap_logically,
};
use crate::{
    FontId, GlyphId, LayoutDirection, LineLayout, Pixels, ShapedGlyph, ShapedLine, ShapedRun,
    SharedString, WrapBoundary, WrappedLine, WrappedLineLayout, point, px,
};
use smallvec::SmallVec;
use std::sync::Arc;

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

fn shaped_line(text: &str, width: f32, glyphs: Vec<ShapedGlyph>) -> ShapedLine {
    ShapedLine {
        layout: Arc::new(layout(text, width, glyphs)),
        text: SharedString::new(text),
        decoration_runs: SmallVec::new(),
    }
}

/// A line whose characters are each one 10px glyph, right to left.
fn rtl_line(text: &str) -> ShapedLine {
    let glyphs = text
        .char_indices()
        .rev()
        .enumerate()
        .map(|(position, (index, _))| glyph_at(position as f32 * 10., index))
        .collect::<Vec<_>>();
    let width = glyphs.len() as f32 * 10.;
    shaped_line(text, width, glyphs)
}

fn assert_glyph_indices_within_text(line: &ShapedLine) {
    for run in &line.runs {
        for glyph in &run.glyphs {
            assert!(
                glyph.index < line.text.len(),
                "{} in {:?}",
                glyph.index,
                line.text
            );
            assert!(
                line.text.is_char_boundary(glyph.index),
                "{} in {:?}",
                glyph.index,
                line.text
            );
        }
    }
}

#[test]
fn paragraph_direction_is_the_first_strong_character() {
    assert_eq!(paragraph_direction("سلام world"), Some(LayoutDirection::Rtl));
    assert_eq!(paragraph_direction("hello سلام"), Some(LayoutDirection::Ltr));
    assert_eq!(paragraph_direction("۱۲۳ سلام"), Some(LayoutDirection::Rtl));
    assert_eq!(paragraph_direction("123 ! "), None);
    assert_eq!(paragraph_direction(""), None);
    assert_eq!(
        paragraph_direction("\u{2066}abc\u{2069} سلام"),
        Some(LayoutDirection::Rtl),
        "an isolate's content does not count"
    );
    assert!(has_bidi("می\u{200c}خواهم"));
    assert!(!has_bidi("hello é"));
}

#[test]
fn unembed_drops_the_controls_and_rebases_indices() {
    // "\u{202B}אב\u{200F}\u{202C}": controls at 0, 7 and 10.
    let shaped = layout(
        "\u{202B}אב\u{200F}\u{202C}",
        20.,
        vec![
            glyph_at(0., 10),
            glyph_at(0., 7),
            glyph_at(0., 5),
            glyph_at(10., 3),
            glyph_at(20., 0),
        ],
    );
    let unembedded = unembed(shaped, 3, "אב".len());
    let indices = unembedded.runs[0]
        .glyphs
        .iter()
        .map(|glyph| glyph.index)
        .collect::<Vec<_>>();
    assert_eq!(indices, [2, 0]);
    assert_eq!(unembedded.len, 4);
}

#[test]
fn test_bidi_index_positions_for_hebrew_line() {
    let text = "אבג";
    let line = shaped_line(
        text,
        30.,
        vec![glyph_at(0., 4), glyph_at(10., 2), glyph_at(20., 0)],
    );
    assert_eq!(line.x_for_index(0), px(30.));
    assert_eq!(line.x_for_index("א".len()), px(20.));
    assert_eq!(line.x_for_index("אב".len()), px(10.));
    assert_eq!(line.x_for_index(text.len()), px(0.));
    assert_eq!(line.closest_index_for_x(px(29.)), 0);
    assert_eq!(line.closest_index_for_x(px(1.)), text.len());
    assert_eq!(line.index_for_x(px(29.)), Some(0));
    assert_eq!(line.index_for_x(px(19.)), Some("א".len()));
    assert_eq!(line.index_for_x(px(9.)), Some("אב".len()));
    assert_eq!(
        line.x_ranges_for_range(0.."א".len()).as_slice(),
        [px(20.)..px(30.)]
    );
    assert_eq!(
        line.x_ranges_for_range(0..text.len()).as_slice(),
        [px(0.)..px(30.)]
    );
}

#[test]
fn test_bidi_index_positions_for_multiple_paragraphs() {
    let text = "abc\nאבג";
    let alef = text.find('א').unwrap();
    let bet = text.find('ב').unwrap();
    let gimel = text.find('ג').unwrap();
    let after_gimel = gimel + 'ג'.len_utf8();
    let line = shaped_line(
        text,
        60.,
        vec![
            glyph_at(0., 0),
            glyph_at(10., 1),
            glyph_at(20., 2),
            glyph_at(30., gimel),
            glyph_at(40., bet),
            glyph_at(50., alef),
        ],
    );
    assert_eq!(line.x_for_index(alef), px(60.));
    assert_eq!(line.x_for_index(bet), px(50.));
    assert_eq!(line.x_for_index(gimel), px(40.));
    assert_eq!(line.x_for_index(after_gimel), px(30.));
    assert_eq!(line.index_for_x(px(59.)), Some(alef));
    assert_eq!(line.index_for_x(px(39.)), Some(gimel));
}

#[test]
fn test_bidi_index_positions_for_arabic_and_persian_zwnj_lines() {
    for text in ["مرحبا", "می\u{200c}روم", "می\u{200c}خواهم"] {
        let line = rtl_line(text);
        let width = line.width.as_f32();
        assert_eq!(line.x_for_index(0), px(width));
        assert_eq!(line.x_for_index(text.len()), px(0.));
        assert_eq!(line.closest_index_for_x(px(width - 1.)), 0);
        assert_eq!(line.closest_index_for_x(px(1.)), text.len());
        assert_eq!(line.index_for_x(px(width - 1.)), Some(0));
        let last = text.char_indices().last().map(|(index, _)| index).unwrap();
        assert_eq!(line.index_for_x(px(1.)), Some(last));
    }
}

/// A glyph that draws nothing (a zero width non-joiner) at the x of the
/// letter beside it, stored after that letter: the letter still takes its
/// span.
#[test]
fn test_a_glyph_drawing_nothing_does_not_take_the_letter_beside_it() {
    // "אב", a zero width non-joiner, "ג"; right to left: ג, then the
    // non-joiner and ב at one x, then א.
    let text = "\u{5d0}\u{5d1}\u{200c}\u{5d2}";
    let (bet, zwnj, gimel) = (2, 4, 7);
    let line = shaped_line(
        text,
        30.,
        vec![
            glyph_at(0., gimel),
            glyph_at(10., bet),
            glyph_at(10., zwnj),
            glyph_at(20., 0),
        ],
    );
    assert_eq!(line.index_for_x(px(15.)), Some(bet));
    assert_eq!(
        line.x_ranges_for_range(bet..zwnj).as_slice(),
        [px(10.)..px(20.)]
    );
}

/// The marks around an isolated name have no glyph: they are in no
/// cluster's range, so a range from the closing mark on does not paint the
/// name's last letter, and the opening mark alone paints nothing.
#[test]
fn test_an_isolate_mark_without_a_glyph_paints_no_cluster_beside_it() {
    // «سل» then "Hi" isolated, then «را», right to left: ا ر, a space, H i,
    // a space, ل س, 10px each.
    let text = "\u{633}\u{644} \u{2068}Hi\u{2069} \u{631}\u{627}";
    let (fsi, h) = (text.find('\u{2068}').unwrap(), text.find('H').unwrap());
    let pdi = text.find('\u{2069}').unwrap();
    let line = shaped_line(
        text,
        80.,
        vec![
            glyph_at(0., text.find('\u{627}').unwrap()),
            glyph_at(10., text.find('\u{631}').unwrap()),
            glyph_at(20., pdi + 3),
            glyph_at(30., h),
            glyph_at(40., h + 1),
            glyph_at(50., fsi - 1),
            glyph_at(60., 2),
            glyph_at(70., 0),
        ],
    );
    assert_eq!(
        line.x_ranges_for_range(pdi..text.len()).as_slice(),
        [px(0.)..px(30.)]
    );
    assert!(line.x_ranges_for_range(fsi..h).is_empty());
    assert_eq!(
        line.x_ranges_for_range(fsi..pdi).as_slice(),
        [px(30.)..px(50.)]
    );
}

/// In a right-to-left run DirectWrite can leave a zero width non-joiner a
/// hair to the right of the letter it follows: the letter still takes its
/// whole span.
#[test]
fn test_a_mark_a_hair_right_of_its_letter_does_not_take_the_letter() {
    // א ב, a zero width non-joiner, ג, right to left.
    let text = "\u{5d0}\u{5d1}\u{200c}\u{5d2}";
    let line = shaped_line(
        text,
        30.,
        vec![
            glyph_at(0., 7),
            glyph_at(10., 2),
            glyph_at(10.000_001, 4),
            glyph_at(20., 0),
        ],
    );
    assert_eq!(line.index_for_x(px(15.)), Some(2));
    let painted = line.x_ranges_for_range(2..4);
    assert_eq!(painted.len(), 1);
    assert!(painted[0].end - painted[0].start > px(9.9));
}

/// A two-digit number inside right-to-left text: its digits' outer edges
/// each hold two boundaries (the number's start and end), and the digit
/// under a point is the one whose glyph covers it, not the pair of
/// boundaries one character apart, which named the "2" under the "5".
#[test]
fn test_two_digits_inside_right_to_left_text_are_told_apart() {
    // "אב 25 גד", right to left: ד ג, a space, 2 5, a space, ב א.
    let text = "\u{5d0}\u{5d1} 25 \u{5d2}\u{5d3}";
    let (two, five) = (text.find('2').unwrap(), text.find('5').unwrap());
    let line = shaped_line(
        text,
        80.,
        vec![
            glyph_at(0., text.find('\u{5d3}').unwrap()),
            glyph_at(10., text.find('\u{5d2}').unwrap()),
            glyph_at(20., five + 1),
            glyph_at(30., two),
            glyph_at(40., five),
            glyph_at(50., two - 1),
            glyph_at(60., text.find('\u{5d1}').unwrap()),
            glyph_at(70., 0),
        ],
    );
    assert_eq!(line.index_for_x(px(35.)), Some(two));
    assert_eq!(line.index_for_x(px(45.)), Some(five));
    assert_eq!(line.index_for_x(px(49.)), Some(five));
    assert_eq!(
        line.x_ranges_for_range(five..five + 1).as_slice(),
        [px(40.)..px(50.)]
    );
    assert_eq!(
        line.x_ranges_for_range(two..two + 1).as_slice(),
        [px(30.)..px(40.)]
    );
    assert_eq!(
        line.x_ranges_for_range(two..five + 1).as_slice(),
        [px(30.)..px(50.)]
    );
}

#[test]
fn test_bidi_index_positions_for_mixed_ltr_and_hebrew_line() {
    let text = "abc אבג def";
    let alef = text.find('א').unwrap();
    let bet = text.find('ב').unwrap();
    let gimel = text.find('ג').unwrap();
    let after_gimel = gimel + 'ג'.len_utf8();
    let shaped = layout(
        text,
        110.,
        vec![
            glyph_at(0., 0),
            glyph_at(10., 1),
            glyph_at(20., 2),
            glyph_at(30., 3),
            glyph_at(40., gimel),
            glyph_at(50., bet),
            glyph_at(60., alef),
            glyph_at(70., after_gimel),
            glyph_at(80., after_gimel + 1),
            glyph_at(90., after_gimel + 2),
            glyph_at(100., after_gimel + 3),
        ],
    );
    let stops = CaretStops::for_line(&shaped, text, None).unwrap();
    let line = ShapedLine {
        layout: Arc::new(shaped),
        text: text.into(),
        decoration_runs: SmallVec::new(),
    };

    assert_eq!(line.x_for_index(bet), px(60.));
    assert_eq!(line.x_for_index(gimel), px(50.));
    assert_eq!(line.index_for_x(px(40.)), Some(alef));
    assert_eq!(line.index_for_x(px(70.)), Some(after_gimel));
    assert_eq!(line.closest_index_for_x(px(40.)), alef);
    assert_eq!(line.closest_index_for_x(px(70.)), after_gimel);
    assert_eq!(stops.index_before_visual_boundary(px(40.)), alef);
    assert_eq!(stops.index_after_visual_boundary(px(40.)), after_gimel);
    assert_eq!(stops.index_before_visual_boundary(px(70.)), alef);
    assert_eq!(stops.index_after_visual_boundary(px(70.)), after_gimel);
    assert_eq!(line.closest_index_for_x(px(59.)), bet);
    assert_eq!(line.closest_index_for_x(px(51.)), gimel);
    assert_eq!(line.index_for_x(px(55.)), Some(bet));
    assert_eq!(line.index_for_x(px(45.)), Some(gimel));
    assert_eq!(
        line.x_ranges_for_range(0..bet).as_slice(),
        [px(0.)..px(40.), px(60.)..px(70.)]
    );
    assert_eq!(
        line.x_ranges_for_range(alef..after_gimel).as_slice(),
        [px(40.)..px(70.)]
    );
    assert_eq!(
        line.x_ranges_for_range(bet..gimel).as_slice(),
        [px(50.)..px(60.)]
    );
}

#[test]
fn test_index_for_x_for_mixed_english_and_arabic_punctuation() {
    let text = "x (مرحبا) y";
    let arabic_start = text.find('م').unwrap();
    let arabic_second = text.find('ر').unwrap();
    let arabic_end = text.find('ا').unwrap();
    let after_arabic = arabic_end + 'ا'.len_utf8();
    let arabic_indices = text[arabic_start..after_arabic]
        .char_indices()
        .map(|(offset, _)| arabic_start + offset)
        .collect::<Vec<_>>();
    let mut glyphs = vec![glyph_at(0., 0), glyph_at(10., 1), glyph_at(20., 2)];
    glyphs.push(glyph_at(30., after_arabic));
    glyphs.extend(
        arabic_indices
            .iter()
            .rev()
            .enumerate()
            .map(|(position, index)| glyph_at(40. + position as f32 * 10., *index)),
    );
    glyphs.extend([
        glyph_at(90., after_arabic + 1),
        glyph_at(100., after_arabic + 2),
    ]);
    let line = shaped_line(text, 110., glyphs);

    assert_eq!(line.index_for_x(px(89.)), Some(arabic_start));
    assert_eq!(line.index_for_x(px(79.)), Some(arabic_second));
    assert_eq!(line.index_for_x(px(49.)), Some(arabic_end));
}

#[test]
fn a_left_to_right_line_maps_as_upstream_does() {
    let text = "abc";
    let line = shaped_line(
        text,
        30.,
        vec![glyph_at(0., 0), glyph_at(10., 1), glyph_at(20., 2)],
    );
    for index in 0..=3 {
        assert_eq!(line.x_for_index(index), line.layout.x_for_index(index));
    }
    for x in [0., 5., 15., 29., 31.] {
        assert_eq!(line.index_for_x(px(x)), line.layout.index_for_x(px(x)));
        assert_eq!(
            line.closest_index_for_x(px(x)),
            line.layout.closest_index_for_x(px(x))
        );
    }
    assert_eq!(line.x_ranges_for_range(1..3).as_slice(), [px(10.)..px(30.)]);
}

#[test]
fn test_split_at_pure_hebrew_after_first_character() {
    let line = shaped_line(
        "אבג",
        30.,
        vec![glyph_at(0., 4), glyph_at(10., 2), glyph_at(20., 0)],
    );
    let (left, right) = line.split_at("א".len());

    assert_eq!(left.text.as_ref(), "א");
    assert_eq!(right.text.as_ref(), "בג");
    assert_eq!(left.width(), px(10.0));
    assert_eq!(right.width(), px(20.0));
    assert_eq!(left.x_for_index(0), px(10.0));
    assert_eq!(left.x_for_index(left.len()), px(0.0));
    assert_eq!(right.x_for_index(0), px(20.0));
    assert_eq!(right.x_for_index(right.len()), px(0.0));
    assert_glyph_indices_within_text(&left);
    assert_glyph_indices_within_text(&right);
}

#[test]
fn test_split_at_persian_with_zwnj() {
    let text = "می\u{200c}روم";
    let line = rtl_line(text);
    let (left, right) = line.split_at("می\u{200c}".len());

    assert_eq!(left.text.as_ref(), "می\u{200c}");
    assert_eq!(right.text.as_ref(), "روم");
    assert_eq!(left.len() + right.len(), text.len());
    assert_glyph_indices_within_text(&left);
    assert_glyph_indices_within_text(&right);
}

#[test]
fn test_split_at_mixed_text_inside_rtl_run() {
    let text = "abc אבג def";
    let bet_index = text.find('ב').unwrap();
    let line = shaped_line(
        text,
        110.,
        [
            (0, 0.0),
            (1, 10.0),
            (2, 20.0),
            (3, 30.0),
            (8, 40.0),
            (6, 50.0),
            (4, 60.0),
            (10, 70.0),
            (11, 80.0),
            (12, 90.0),
            (13, 100.0),
        ]
        .into_iter()
        .map(|(index, x)| glyph_at(x, index))
        .collect(),
    );

    let (left, right) = line.split_at(bet_index);
    assert_eq!(left.text.as_ref(), "abc א");
    assert_eq!(right.text.as_ref(), "בג def");
    assert_eq!(left.width(), px(50.0));
    assert_eq!(right.width(), px(60.0));
    let xs = |line: &ShapedLine| {
        line.runs[0]
            .glyphs
            .iter()
            .map(|glyph| glyph.position.x)
            .collect::<Vec<_>>()
    };
    assert_eq!(xs(&left), [px(0.), px(10.), px(20.), px(30.), px(40.)]);
    assert_eq!(
        xs(&right),
        [px(0.), px(10.), px(20.), px(30.), px(40.), px(50.)]
    );
    assert_glyph_indices_within_text(&left);
    assert_glyph_indices_within_text(&right);
}

#[test]
fn split_layout_of_a_left_to_right_line_matches_upstream() {
    let shaped = layout(
        "abcdef",
        60.,
        (0..6).map(|ix| glyph_at(ix as f32 * 10., ix)).collect(),
    );
    for split in 0..=6 {
        let (left, right) = split_layout(&shaped, split);
        let (upstream_left, upstream_right) = shaped.split_at(split);
        assert_eq!(left.width, upstream_left.width);
        assert_eq!(right.width, upstream_right.width);
        let positions = |layout: &LineLayout| {
            layout
                .runs
                .iter()
                .flat_map(|run| {
                    run.glyphs
                        .iter()
                        .map(|glyph| (glyph.index, glyph.position.x))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&left), positions(&upstream_left));
        assert_eq!(positions(&right), positions(&upstream_right));
    }
}

/// "אב גד הו", each character one 10px glyph, shaped right to left on one
/// line, wrapped to rows of at most 35px.
fn wrapped_hebrew() -> (WrappedLine, &'static str) {
    let text = "אב גד הו";
    let unwrapped = rtl_line(text);
    let wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped.layout,
        // Where upstream's left-to-right walk put its one boundary.
        wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
            run_ix: 0,
            glyph_ix: 3,
        }]),
        wrap_width: Some(px(35.)),
    });
    let wrapped = wrap_logically(wrapped, text, None);
    (
        WrappedLine {
            layout: wrapped,
            text: text.into(),
            decoration_runs: Vec::new(),
        },
        text,
    )
}

#[test]
fn a_wrapped_rtl_paragraph_reads_from_its_top_row_down() {
    let (line, text) = wrapped_hebrew();
    let rows = crate::bisim::bidi::rows(&line.layout);
    let logical = rows
        .iter()
        .map(|row| row.logical.clone())
        .collect::<Vec<_>>();
    assert_eq!(logical, [0..5, 5..10, 10..text.len()]);

    // Each row in visual order: right to left, its trailing space on the left.
    let glyphs = line
        .layout
        .unwrapped_layout
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|glyph| (glyph.index, glyph.position.x))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        glyphs,
        [
            (4, px(0.)),
            (2, px(10.)),
            (0, px(20.)),
            (9, px(30.)),
            (7, px(40.)),
            (5, px(50.)),
            (12, px(60.)),
            (10, px(70.)),
        ]
    );
    assert_eq!(line.layout.wrap_boundaries.len(), 2);
    assert_eq!(line.layout.unwrapped_layout.width, px(80.));
}

#[test]
fn a_wrapped_rtl_paragraph_maps_positions_row_by_row() {
    let (line, text) = wrapped_hebrew();
    let line_height = px(20.);

    assert_eq!(
        line.position_for_index(0, line_height),
        Some(point(px(30.), px(0.)))
    );
    assert_eq!(
        line.position_for_index("אב".len(), line_height),
        Some(point(px(10.), px(0.)))
    );
    // The first character of the second row.
    assert_eq!(
        line.position_for_index(text.find('ד').unwrap(), line_height),
        Some(point(px(20.), line_height))
    );
    assert_eq!(
        line.position_for_index(text.len(), line_height),
        Some(point(px(0.), line_height * 2.))
    );

    assert_eq!(
        line.index_for_position(point(px(25.), px(5.)), line_height),
        Ok(0)
    );
    assert_eq!(
        line.index_for_position(point(px(25.), px(25.)), line_height),
        Ok(text.find('ג').unwrap())
    );
    assert_eq!(
        line.index_for_position(point(px(5.), px(45.)), line_height),
        Ok(text.find('ו').unwrap())
    );
    assert_eq!(
        line.closest_index_for_position(point(px(19.), px(45.)), line_height),
        Ok(text.find('ה').unwrap())
    );

    let ranges = line.x_ranges_for_range(0..text.find('ד').unwrap());
    assert_eq!(ranges, [(0, px(0.)..px(30.)), (1, px(20.)..px(30.))]);
}

#[test]
fn a_wrapped_rtl_paragraphs_rows_start_at_their_first_character() {
    let (line, _) = wrapped_hebrew();
    let starts = line
        .layout
        .wrap_boundaries
        .iter()
        .map(|boundary| crate::bisim::bidi::wrap_boundary_index(&line.layout, &line.text, boundary))
        .collect::<Vec<_>>();
    assert_eq!(starts, [5, 10]);
}

#[test]
fn logical_rows_put_a_word_wider_than_a_row_on_rows_of_its_own() {
    // One word of six 10px characters in a 25px row.
    let text = "אבגדהו";
    let unwrapped = rtl_line(text);
    let wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped.layout,
        wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
            run_ix: 0,
            glyph_ix: 2,
        }]),
        wrap_width: Some(px(25.)),
    });
    let wrapped = wrap_logically(wrapped, text, None);
    let line = WrappedLine {
        layout: wrapped,
        text: text.into(),
        decoration_runs: Vec::new(),
    };
    let rows = crate::bisim::bidi::rows(&line.layout);
    let logical = rows
        .iter()
        .map(|row| row.logical.clone())
        .collect::<Vec<_>>();
    assert_eq!(logical, [0..4, 4..8, 8..12]);
    assert!(
        rows.iter()
            .all(|row| row.x.end - row.x.start <= px(25.) && row.x.end > row.x.start)
    );
}

#[test]
fn logical_rows_respect_a_line_clamp() {
    let text = "אב גד הו";
    let unwrapped = rtl_line(text);
    let wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped.layout,
        wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
            run_ix: 0,
            glyph_ix: 3,
        }]),
        wrap_width: Some(px(35.)),
    });
    let wrapped = wrap_logically(wrapped, text, Some(2));
    assert_eq!(wrapped.wrap_boundaries.len(), 1);
}

#[test]
fn a_left_to_right_paragraph_keeps_upstreams_wrapping() {
    let text = "ab cd";
    let unwrapped = shaped_line(
        text,
        50.,
        (0..5).map(|ix| glyph_at(ix as f32 * 10., ix)).collect(),
    );
    let wrapped = Arc::new(WrappedLineLayout {
        unwrapped_layout: unwrapped.layout,
        wrap_boundaries: SmallVec::from_slice(&[WrapBoundary {
            run_ix: 0,
            glyph_ix: 3,
        }]),
        wrap_width: Some(px(35.)),
    });
    let same = wrap_logically(wrapped.clone(), text, None);
    assert!(Arc::ptr_eq(&same, &wrapped));
}

#[test]
fn widths_add_up_after_logical_wrapping() {
    let (line, _) = wrapped_hebrew();
    let total: Pixels = crate::bisim::bidi::rows(&line.layout)
        .iter()
        .map(|row| row.x.end - row.x.start)
        .fold(Pixels::ZERO, |a, b| a + b);
    assert_eq!(total, line.layout.unwrapped_layout.width);
}
