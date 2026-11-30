//! Tests of `bisim::reorder`: isolates and tabs put in UAX #9's order, and
//! the base of a copied line read from its glyphs. DirectWrite itself is
//! tested in `gpui_windows`'s `bisim` tests.

use crate::bisim::reorder::{
    base_from_glyphs, in_logical_order, in_uax9_order, isolates_as_embeddings, needs_uax9_order,
};
use crate::{
    FontId, GlyphId, LayoutDirection, LineLayout, ShapedGlyph, ShapedLine, ShapedRun, point, px,
};
use smallvec::SmallVec;
use std::sync::Arc;

fn glyph_at(x: f32, index: usize) -> ShapedGlyph {
    ShapedGlyph {
        id: GlyphId(index as u32),
        position: point(px(x), px(0.)),
        index,
        is_emoji: false,
    }
}

/// A line of `text` whose glyphs, each 10px wide, are drawn left to right
/// in the order of `indices`.
fn drawn(text: &str, indices: &[usize]) -> LineLayout {
    LineLayout {
        font_size: px(16.),
        width: px(10. * indices.len() as f32),
        ascent: px(12.),
        descent: px(4.),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: indices
                .iter()
                .enumerate()
                .map(|(ix, index)| glyph_at(10. * ix as f32, *index))
                .collect(),
        }],
        len: text.len(),
    }
}

fn order(layout: &LineLayout) -> Vec<usize> {
    layout
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|glyph| glyph.index)
        .collect()
}

#[test]
fn isolates_become_embeddings_of_the_same_length() {
    assert_eq!(isolates_as_embeddings("plain"), None);
    assert_eq!(isolates_as_embeddings("سلام"), None);

    let text = "پیام به \u{2068}#general\u{2069}";
    let embedded = isolates_as_embeddings(text).unwrap();
    assert_eq!(embedded, "پیام به \u{202A}#general\u{202C}");
    assert_eq!(embedded.len(), text.len());

    // LRI and RLI keep their direction; an FSI takes its first strong
    // character's, skipping an isolate nested in it.
    assert_eq!(
        isolates_as_embeddings("\u{2066}a\u{2069}\u{2067}b\u{2069}").unwrap(),
        "\u{202A}a\u{202C}\u{202B}b\u{202C}"
    );
    assert_eq!(
        isolates_as_embeddings("x \u{2068}\u{2066}a\u{2069} سارا\u{2069}").unwrap(),
        "x \u{202B}\u{202A}a\u{202C} سارا\u{202C}"
    );
    assert_eq!(
        isolates_as_embeddings("\u{2068}123\u{2069}").unwrap(),
        "\u{202A}123\u{202C}",
        "no strong character: left to right"
    );

    // A PDI that closes no isolate stays, so it cannot close an embedding
    // of the line's own.
    assert_eq!(
        isolates_as_embeddings("سلام\u{2069} \u{2068}a").unwrap(),
        "سلام\u{2069} \u{202A}a"
    );
}

#[test]
fn isolates_and_tabs_in_right_to_left_lines_take_uax9s_order() {
    assert!(needs_uax9_order("a \u{2068}b\u{2069}", LayoutDirection::Ltr));
    assert!(needs_uax9_order("א\tב", LayoutDirection::Rtl));
    assert!(!needs_uax9_order("a\tb", LayoutDirection::Ltr));
    assert!(!needs_uax9_order("סלאם", LayoutDirection::Rtl));
}

#[test]
fn a_tab_in_a_right_to_left_line_does_not_split_it() {
    // "אב\tגד" as a shaper with a left-to-right paragraph level draws it:
    // the tab at that level splits it into two pieces read left to right.
    let text = "אב\tגד";
    let shaped = drawn(text, &[2, 0, 4, 7, 5]);
    let line = in_uax9_order(shaped, text, LayoutDirection::Rtl);
    assert_eq!(order(&line), [7, 5, 4, 2, 0], "one right-to-left line");
    let xs = line.runs[0]
        .glyphs
        .iter()
        .map(|glyph| glyph.position.x)
        .collect::<Vec<_>>();
    assert_eq!(xs, [px(0.), px(10.), px(20.), px(30.), px(40.)]);
    assert_eq!(line.width, px(50.));
}

#[test]
fn an_isolated_name_keeps_its_characters_together() {
    // "אב FSI #x PDI", each control without a glyph, drawn as a shaper
    // without isolates draws it: "x#" on the left, the Hebrew on the right.
    let text = "אב \u{2068}#x\u{2069}";
    let hash = text.find('#').unwrap();
    let shaped = drawn(text, &[hash + 1, hash, 4, 2, 0]);
    let line = in_uax9_order(shaped, text, LayoutDirection::Rtl);
    assert_eq!(order(&line), [hash, hash + 1, 4, 2, 0]);
}

#[test]
fn a_copy_of_a_forced_line_keeps_its_base() {
    // "ab!" shaped with a right-to-left base: "!" on the left. A copy of
    // its layout (GPUI Kit's tab expansion makes one) has no note.
    let text = "ab!";
    let layout = drawn(text, &[2, 0, 1]);
    assert!(!in_logical_order(&layout));
    assert_eq!(base_from_glyphs(&layout, text), Some(LayoutDirection::Rtl));
    assert_eq!(base_from_glyphs(&drawn(text, &[0, 1, 2]), text), None);

    let line = ShapedLine {
        layout: Arc::new(layout),
        text: text.into(),
        decoration_runs: SmallVec::new(),
    };
    assert_eq!(line.x_for_index(text.len()), px(0.), "it ends on the left");
    assert_eq!(line.x_for_index(0), px(10.));
    assert_eq!(line.paragraph_direction(), Some(LayoutDirection::Rtl));

    // A Persian line in its own order is its own.
    let text = "אב";
    assert_eq!(base_from_glyphs(&drawn(text, &[2, 0]), text), None);
}
