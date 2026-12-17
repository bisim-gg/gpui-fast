# Bisim's changes: right-to-left text, layout and fonts, run sizes, letter spacing, chips, glass, the smooth wheel, the performance monitor, keystroke details, the pointer leaving a window, and pixel snapping as a browser snaps

Bisim (بی‌سیم) is a chat app whose first language is Persian. Its fork of
gpui-fast adds what GPUI lacks for that: bidirectional text (Unicode UAX #9)
and right-to-left layout. This page lists every file of gpui-fast that the
fork changes and why, so that merging gpui-fast (and through it Zed) knows
where the conflicts will be. It also adds a glass material, an element's
background showing what is painted behind it blurred, as iOS draws its
controls ("Liquid Glass"); see [Glass](#glass); a text run in a size of
its own, smaller inline code inside a line; see [Run sizes](#run-sizes);
letter spacing, as the web's `tracking-*` draws a heading; see
[Letter spacing](#letter-spacing); a text run drawn on a rounded, padded
box, as the web draws a mention or inline code; see [Chips](#chips);
a mouse wheel that glides, on Bisim's own motion model, Bisim Glide;
see [Smooth wheel scrolling](#smooth-wheel-scrolling); and the core of a
performance monitor an app shows in a window of its own, what each
window's frames and each part of the app cost; see
[Performance monitor](#performance-monitor); and what a keystroke event
tells of the key press behind it, for an app that records shortcuts as a
browser does; see [Keystroke details](#keystroke-details); and the pointer
leaving a window on Windows, which ends hover and tooltips there as it does
on the other platforms; see
[The pointer leaving a window](#the-pointer-leaving-a-window); and pixel
snapping as a browser snaps, fractions kept through layout and a half
pixel rounded up where it is drawn, as Chrome rounds it; see
[Pixel snapping](#pixel-snapping). It follows
gpui-fast's own rule for `fast/` (`docs/upstream-sync.md`): Bisim's code
lives in `crates/<crate>/src/bisim/`, one file per topic, and files we
share with upstream only call into it, naming it by its full path
(`crate::bisim::bidi::...`).

Where it differs from gpui-fast's rules: porting Zed's pull requests changes
upstream code in place (`direct_write.rs`, `line.rs`, `line_layout.rs`), and
there is a little new public API, listed below.

`script/check-upstream` knows Bisim's code: it treats `src/bisim/` as it
treats `src/fast/` (never compared, held to the same `use` and glob rules),
takes `examples/bisim_*.rs` as ours, and takes a hunk that names `bisim` as a
hook, as one naming `fast`, held to the same size, its lines counted in a
`bisim` column apart from gpui-fast's allow-listed budgets. What it still
reports are the ported pull requests, which are not hooks: `direct_write.rs`
(#67281), `line_layout.rs` (#67281's `LineLayout::split_at`) and `line.rs`
(#57240's decoration walk and #67281's test). Run it as
`PYTHONIOENCODING=utf-8 python script/check-upstream` on Windows: its report
prints Persian test strings, which the console's code page cannot.

## What it does

- **DirectWrite right-to-left runs** (Zed PR #67281, open upstream, which
  supersedes #57237): each glyph is placed from the run's baseline origin and
  bidi level and mapped to its cluster's byte index in any order, so Persian
  and Arabic runs are no longer drawn reversed.
- **Paragraph direction** (`bisim::bidi`): a paragraph whose first strong
  character is right to left (UAX #9 P2 and P3, HTML's `dir="auto"`) is shaped
  with a right-to-left base direction on every platform, by shaping it inside a
  right-to-left embedding (U+202B ... U+200F U+202C) whose control characters
  are then taken out of the result. Neutral characters ("!", brackets, spaces)
  land where a right-to-left reader expects, and brackets mirror. A line's
  runs, and each run's glyphs, are then put in visual order: DirectWrite hands
  a right-to-left paragraph's runs over in logical order.
- **Forced base direction** (`bisim::text_direction`): `.text_direction(...)`
  (`TextDirection::{Auto, Ltr, Rtl}`, like HTML's `dir`, inherited) forces the
  base direction of an element's text: code, phone numbers, URLs. A forced
  left-to-right line that would read right to left by itself is shaped in a
  left-to-right embedding (U+202A ... U+200E U+202C), a forced right-to-left one
  in a right-to-left embedding. Shaping happens away from the element (in a
  measurement, or through `WindowTextSystem`), so the direction reaches the
  shaper through a thread-local: `fast::text`'s measurement sets it from the
  style it measures in, and `Window::with_text_style` from each refinement that
  sets one, so an element shaping in its own prepaint or paint gets the
  direction of the elements around it. A line whose forced direction differs
  from its own skips the line layout cache, whose key is the text alone (fast's
  recent-shapes cache still answers it, keyed by the embedded text), and is
  noted beside the line for caret mapping. A copy of such a line (GPUI Kit
  makes one to widen a row's tabs) carries no note, so a line with no note
  whose glyphs are out of text order has its base read from them
  (`bisim::reorder::base_from_glyphs`): the other base when its own does not
  give their order and the other does.
- **Isolates and tabs** (`bisim::reorder`): DirectWrite implements explicit
  embeddings but not isolates (UAX #9 X5a to X5c), which Bisim's web strings
  put around every name and channel in a Persian sentence (FSI ... PDI): a
  channel came out as `general#`, a name as `Banana Tester@`. Under the
  right-to-left embedding a Persian paragraph is shaped in, a tab also went
  back to DirectWrite's left-to-right paragraph level (L1) and split the
  line into pieces read left to right. A line with isolates is shaped with
  them held as embeddings of the same direction (FSI by its first strong
  character) and length, which gives the text inside an isolate its
  direction and its brackets their mirroring; a line with isolates, or a
  right-to-left line with a tab, is then put in the order UAX #9 itself
  gives it (`unicode_bidi`, which implements isolates and L1): each visual
  run in turn, its clusters by byte index (backwards in a right-to-left
  run), each cluster's glyphs as the shaper spaced them. So from outside an
  isolate is a neutral, as on the web: in `پیام \u{2068}Bisim\u{2069} 2` the 2 stays in the
  Persian sentence instead of joining the name. A character that takes no
  room (a ZWNJ, which DirectWrite places inside the glyph before it) keeps
  none when moved. Caret stops follow the same order, and a visual run with
  no glyphs (a PDI) has its stops where it sits.
- **Caret mapping** (Zed PR #57239, closed unmerged upstream): caret stops for
  every character boundary, computed from the glyphs and the text, back
  `ShapedLine::{index_for_x, closest_index_for_x, x_for_index}`, the new
  `ShapedLine::x_ranges_for_range` (one x range per visual run, to paint a
  selection, so selecting a Latin word in a Persian line no longer takes in
  the spaces on either side) and `WrappedLine::{index_for_position,
  closest_index_for_position, position_for_index, x_ranges_for_range}`.
  They shadow the `LineLayout` and `WrappedLineLayout` methods of the same
  names, which a `ShapedLine` or `WrappedLine` reaches through `Deref`, so
  upstream's call sites get them without a change. A bare `LineLayout` has
  no text and keeps upstream's glyph walk. Text without right-to-left
  characters answers exactly as upstream does. The character under an x,
  and the x a character covers, are its glyph cluster's: from its glyph's x
  to the next glyph's on its right (`bisim::bidi::cells`), a glyph that
  draws nothing (a zero width non-joiner) giving way to the glyph beside it
  at the same x, to a 256th of a pixel (DirectWrite's sums can leave such a
  mark a hair right of its letter in a right to left run); a mark that draws nothing and has no glyph (an isolate's)
  is in no cluster's range, so painting a range from it does not paint the
  letter before it. A link's pointer stretches end at cell starts too, so
  the hand shows where a click finds the link. #57239 took the character between two boundaries' x
  positions instead (and this branch after it the pair of boundaries one
  character apart), which goes wrong where runs meet: both digits of «25»
  in a Persian sentence have the number's start and end on their outer
  edges, so a click on the "5" took the "2", and the "5" alone painted no
  highlight.
- **Caret stops kept per line** (`bisim::line_notes`): computed the first time
  a line is asked, and kept beside the line's `Arc` (keyed by its address with
  a `Weak` to it, so no other line can take the address while the note lives),
  with a fingerprint of the text and layout they were computed for. Lines from
  the line layout cache are shared across frames, so an input asking for
  caret positions in a loop computes them once. Notes on lines no longer alive
  are dropped as the table grows.
- **Splitting** (#57239): `ShapedLine::split_at` keeps both halves in visual
  order when the line holds right-to-left text; a line in logical order still
  splits as upstream does.
- **Wrapping** (`bisim::bidi::wrap_logically`, ours): upstream wraps a line by
  walking its glyphs left to right, which put a Persian paragraph's last words
  on its first row. A wrapped line with right-to-left text is broken into rows
  in logical order instead, at the same break opportunities, and each row is
  reordered on its own (UAX #9 L1, L2). The rows are laid end to end in a new
  unwrapped layout with a wrap boundary at each row's first glyph, so
  painting, measuring and hit-testing row by row work unchanged. (#57239 kept
  upstream's visual wrapping; its test put byte 0 on the second row.)
- **A break before an isolate** (`bisim::bidi::breaks_before_controls`,
  ours, 2026-12-10): a shaper gives bidi formatting characters (isolates,
  embeddings, marks) no glyph, and upstream's wrap keeps only the break
  opportunities a glyph starts at, as a break inside a cluster must not
  split it. The break before the isolate a name opens after a space
  (`with \u{2068}@Sara\u{2069}`, as Bisim's app writes a mention or a time)
  was dropped with them, so the word before the name went to the next row
  with it, where the web breaks between them. Both wraps (upstream's
  `compute_wrap_boundaries`, a hook, and the logical rows above) now keep a
  break from which only such characters lead to the next glyph; any other
  break a glyph does not start stays dropped. A text without one is not
  looked at again.
- **Decorations** (Zed PR #57240, closed unmerged upstream): underline,
  strikethrough, background and text color are looked up by each glyph's byte
  index instead of walking the decoration runs in glyph order. Bisim kept the
  underline handler's byte range (newer than #57240) and gpui-fast's glyph
  painting hooks.
- **A background is painted, never shaped** (`bisim::decorations`, ours):
  upstream's `shape_text` began a new font run wherever a run's decoration
  changed, a background included, and DirectWrite shapes font runs apart. An
  app that paints a selection as run backgrounds (Bisim's messages do, as
  the web paints `::selection`) cut the text at the selection's edges: a
  Persian word lost its joining there («س» of «سرور» drawn on its own),
  every glyph after it moved by up to 6px, and the carets the selection's
  own ends are found by moved with them, so a pointer held still selected
  one character more and one less on alternate frames. A new background
  alone no longer begins a font run (`splits_font_run`), as upstream's own
  `TextSystem::font_runs` already has it; a new color, underline or
  strikethrough still does. And the background still open after a line's
  last glyph now ends where that row is painted (`last_row_end_x`):
  upstream ended it at the line's origin plus its width, leaving out the
  offset an aligned row is painted at, so in a row aligned right a
  background reaching the row's right end (the first words of a Persian
  paragraph) had a negative width and was not painted. `paint_line`'s own
  end for an underline or strikethrough still reads upstream's first-row
  offset (Known gaps).
- **Selecting by dragging, as a browser does** (`bisim::drag_select`, ours):
  `TextLayout::selection_for_drag(anchor, focus)` gives the bytes a drag
  between two window points selects, and
  `TextLayout::selection_edge_for_drag(point, rest_after)` the end of the
  part one text holds when the drag goes on into another text. Each end
  falls on the half of the glyph cluster under it, read in that cluster's
  own direction (DirectWrite's `HitTestPoint` reads it so); beside a row,
  on the row's paragraph start or end (left of a Persian row is its end).
  Where a Persian run meets an English one two carets stand at one x, the
  end of one run and the start of the other: of the carets where each end
  shows, the pair whose highlight strays least from the span between the
  two ends on screen is taken, and an end whose drag goes on into another
  row or text is matched to the span from it to the row's edge the
  selection goes on from. Pressing between "RP" and the space before it in
  «سرور RedLine RP» and dragging left over "Line" selects "Line RP";
  dragging right over «ر» selects «ر ». A soft-wrapped row ends before the
  spaces hanging at its end (they are selected only with the row after
  them), and a mark closing an isolate (PDI) goes with the cluster after it,
  so a drag to the edge of an isolated name stops before the mark, both as
  the browser does. A cluster's direction is its level once its row is a
  line of its own (UAX #9 L1, as the row is reordered): a tab between two
  Latin words in a Persian row reads right to left. Upstream's
  `index_for_position` gives a character, not
  a caret, and GPUI Kit's own selection projects it left to right; the
  rules were checked against the browser's own drags on the same texts,
  fonts and widths, each end on the same fraction of the same glyph: 59 of
  65 alike, in a window with the app's own selectable text; the other six
  end inside the «لا» of «سلام» (Known gaps).
- **Hit testing aligned text** (`bisim::text_hit`): a line is painted at an
  offset its alignment gives each row, which upstream's hit testing never took
  off; with Persian aligned right (in a right-to-left window, or in an app
  that starts a paragraph on its own side, see Alignment below), a click on
  a link in a wide or wrapped Persian message missed. What decides the
  alignment (the alignment asked for, the directions in effect and the app's
  `TextStart`) is noted per `TextLayout` as the text prepaints, and
  resolved as painting resolves it; `TextLayout::index_for_position` and
  `position_for_index` take each row's offset off and add it back. The
  hitboxes `fast::interactive_text` lays over clickable ranges (the hand
  cursor) are shifted the same way, and in a line that reorders are found
  from the caret stops a click maps by.
- **Layout direction** (`bisim::direction`, ours): a window
  (`Window::set_layout_direction`) or an element subtree (`.rtl()`, `.ltr()`)
  lays out right to left, mirrored the way rtlcss mirrors a stylesheet. Flex
  rows and grid columns run right to left through Taffy's `direction`; the
  left and right sides of padding, margin, inset and border widths swap, as do
  the corner radii and box shadow offsets. This reaches `div`, `img`, `svg` and
  `uniform_list` (their style goes through `Interactivity::compute_style`),
  `list` (whose own style, padding included, is mirrored where it is computed)
  and `anchored`'s own node. An `anchored` element attached to a target or
  placed at a point anchors to the mirrored corner, and one placed where it is
  laid out keeps its anchor, since its layout is mirrored already. Its
  children are moved into place from its right edge
  (`bisim::direction::anchored_offset`), where a right-to-left layout put
  them: upstream measures from the left edge, which is the same place for
  children in flow but not for one positioned absolutely, so GPUI Kit's
  dialog and sheet hosts (the size of the window, at
  `absolute().top_0().left_0()`) landed their own width left of the window,
  with no backdrop and no click outside to close. Direction is
  inherited like CSS `direction`: it rides in the text style, so deferred
  draws, retained views and splices carry it, and changing the window's
  direction redraws the window. Upstream puts a deferred draw's text style
  stack back for its prepaint only; this branch does for its paint too
  (`bisim::direction::enter_deferred_paint`), where an element computes and
  mirrors its style again and text aligns. Wherever the window puts back a
  stack it saved (a deferred draw, a nested view built again on its own),
  lines are shaped with that stack's text direction
  (`ShapingDirection::follow`), so a Persian menu or popover lays out right
  to left whether its direction was set on the window or on an element
  around the `deferred` one. `.ltr()` keeps a subtree
  (media controls, a waveform) left to right in a right-to-left window. Glyphs
  and images are never mirrored.
- **Alignment** (`bisim::direction::line_align`; the paragraph's start is
  opt-in): `TextAlign::Left`, the default, is the start. By default that is
  the layout's start, as upstream has it: the left in a left-to-right window
  or subtree, the right in a right-to-left one. An app that sets the
  `TextStart` global to `Paragraph` (Bisim's app does) gets each
  paragraph's own start instead: the side its first strong character reads
  from (`dir="auto"` with `text-align: start`, as Bisim's web app styles
  messages; decided with the lead), so a Persian paragraph aligns right even
  in a left-to-right window and an English one left even in a right-to-left
  window, and text with no strong character (digits, punctuation) starts
  where the layout does. Under either, a forced `text_direction` decides the
  start, as HTML's `dir` does. `TextAlign::Right` is the end of the layout
  direction and mirrors to the left in a right-to-left subtree. Painting
  (`line_align`) and hit testing (`bisim::text_hit`) both decide it in
  `bisim::direction::align_text`, so a click maps by the offset a line was
  painted at. The global is read as text paints and as it notes its
  alignment for hit testing, so an app sets it once at start, before it
  opens a window. Where a paragraph starts is a matter of taste, not of
  right-to-left text, so an app gets the layout's start unless it asks.
- **Right-to-left runs placed by HarfBuzz** (`gpui_windows::bisim::shape`,
  Windows only; harfrust 0.5, MIT, already in the tree through cosmic-text):
  DirectWrite counted some of a font's kerning twice in a right-to-left run,
  once in a glyph's advance and once more as its offset. In Vazirmatn the
  letter after ر, ز or ژ sat about 1.5 px toward it and as far from the
  letter it joins, so the join showed a cut (seen in "رمز" against Chrome,
  which shapes with HarfBuzz; the advances agreed and only the offset was
  extra). DirectWrite still lays the line out (runs, fallback fonts, levels,
  metrics) and keeps its glyphs in left-to-right runs. Each right-to-left run
  it draws is noted, and after `Draw` the runs that continue one another
  (same face and size and level, the text and the place of one following the
  other: DirectWrite hands a word over in pieces, down to one glyph a run, and
  a piece shaped alone takes its isolated form) are shaped together by
  HarfBuzz with the line around them as context, right-aligned where
  DirectWrite put them, in the place of their runs. DirectWrite's glyphs stay
  when the face cannot be read, is simulated, variable or a colour font,
  HarfBuzz finds no glyph for a visible character, or the widths differ (the
  neighbouring runs were placed by DirectWrite's). Faces are read through
  their file loader and kept per thread with the face held, so a face's
  address names it alone. Test: `a_kerned_persian_word_is_placed_as_harfbuzz_places_it`
  and `marks_are_placed_as_harfbuzz_places_them`, which read Vazirmatn from
  Bisim's app beside this repository (or `BISIM_FONTS_DIR`) and skip without it.
- **The hover a frame lays out is the hover it paints** (`fast::pointer`,
  2026-12-10): an element's hover style reaches its layout (a text colour,
  which its text is shaped with, a size) through the state saved before the
  frame, and its paint (a fill) through this frame's hit test. A view that
  changed under a still pointer was painted hovered and laid out not, or the
  other way round, until the pointer moved: a menu row that came back under
  the pointer took its brand fill and kept its light text; a tab left after
  it was the chosen one (no hover style while chosen, so its state was not
  kept) kept its hover text with no fill; a row after a scroll, and a title
  right after a view opened, lit only at the next move. `note_hover`
  now compares what it paints with what layout read, and when they differ
  asks for one more frame through `Window::on_next_frame` (`window.refresh()`
  is ignored while drawing), which builds the element's retained subtree
  again and notifies its view. One correction a frame, and none in the frame
  right after one, so a hover style that moves its element off the pointer
  settles as it painted instead of drawing at the display's rate.
  A resize can draw again before the callback runs. Since 2026-12-15 the
  mismatch on a text style marks the enclosing retained subtrees dirty for the
  next draw, even if the callback is still pending or throttled. Otherwise
  the hitbox already matches the painted state and the cached text keeps
  the old colour (frame oracle, seed 1 step 37).
- **A picture's edge sampled from the picture alone**
  (`gpui_windows::bisim::atlas_gutter`, Windows only; 2026-12-10): the
  atlas packs tiles side by side and a picture is sampled linearly, so a
  picture drawn larger than its pixels, or at a position that is not a whole
  pixel, took part of the texel beyond its edge into its edge column: the
  neighbouring tile's (another picture, a mask) or, at the atlas's edge, the
  opposite edge's (the sampler wraps). A clear edge showed a faint 1 px line
  of whatever lay beside it (most likely the line Add Emoji's stage once
  showed in the Persian interface, down the dim at the picture's clear side;
  it was not caught again, as it needs a neighbour beside the tile), and an
  opaque edge faded (Bisim's stage drawn larger: the picture's top and bottom
  rows 98,80,11 where they are 125,102,10). Each
  picture's tile (`Polychrome`) is now allocated with a 1 px gutter that
  repeats its edge pixels, its bounds the picture's inside it, so sampling
  past the edge reads the edge again, as a browser clamps a picture to its
  own edge. Colour emoji glyphs are polychrome tiles and get the gutter too;
  the other glyph tiles keep upstream's packing (drawn on whole pixels at
  their own size). Pictures are still uploaded and blended with straight
  alpha: a clear pixel's own colour still bleeds into a picture drawn at
  another size, unless the app gives clear pixels their neighbours' colour.
- **Spaces and punctuation in Persian text in its letters' font**
  (`gpui_windows::bisim::neutrals`, Windows only, opt-in; 2026-12-10):
  DirectWrite draws a character in the chosen font whenever that font has
  it, so an app that names a Latin font and gets Persian from a fallback
  (`app_fonts`) had a Persian sentence's spaces, full stops, guillemets and
  ellipses in the Latin font. A browser does the same, but a Persian page
  names its Persian font first. Inter's space is 3.94 px at 14 px where
  Vazirmatn's is 3.77, so Bisim's Persian lines ran 0.5 to 1 % wider than
  the web's and wrapped a word earlier. A family named with ` +rtl-neutrals`
  after it (`"Inter +rtl-neutrals"`) is that family, and in its runs each
  stretch of spaces and punctuation with an Arabic-script letter on either
  side (bidi controls looked through) is set, before the line is drawn, to
  the family the font's fallback draws an Arabic letter in (the first of
  `app_fonts`' families covering it; nothing when the font has Arabic letters
  itself, or the app loaded no font). Latin letters, digits and the spaces
  between Latin words keep the font, and the line's height does not change
  (the letters beside are that family already). The mark is part of the
  font's identity, so every cache tells the two apart and an element turns
  it on with `.font_family(..)`; the sentence, a stretch of one family now,
  is still placed by HarfBuzz as one run.
- **An underline 1 px under the baseline** (`underline_y_offset`,
  2026-12-10; `paint_line` draws it 1 px under each row's baseline as
  `bisim::baseline` places it since 2026-12-12, which upstream's underline
  tests in `line.rs` read through `bisim::baseline::underline_y`;
  `gpui_windows::bisim::underline` still asserts the function's 1 px against
  the baseline worked out from a shaped line's ascent and descent, so
  upstream's share of the descent cannot return): Chrome draws
  `text-underline-position: auto` the baseline and half the stroke under,
  at least 1 px (measured in Chrome 158: 1 px for Inter and Vazirmatn at
  14 px, 2 px at 24 and 32 px, under a stroke of a tenth of the size), not
  where the font's metrics say. Upstream drew it 0.618 of the line's descent
  under the baseline, which with Vazirmatn's deep descent put a Persian
  link's underline about 4 px under the baseline, below the descenders the
  web's runs through. The function keeps its arguments, so its gap is the
  one for a stroke up to 2 px, the only ones Bisim draws.
- **A line's baseline where Chrome puts it** (`bisim::baseline`,
  2026-12-12): upstream centred a line's glyphs on the exact ascent and
  descent and rounded the row half down; Chrome rounds the ascent and the
  descent to whole pixels first, floors the leading above the text and puts
  the baseline on the whole device pixel nearest the line's top plus those,
  half up, the top keeping the fraction layout gave it. They disagree by a
  pixel on many sizes, the app's text always lower: Vazirmatn at 16 px on a
  24 px line, Inter at 18 on 28, most sizes at 125 and 150 %. Measured in
  Chrome 158 at 100, 125 and 150 % on the web's own Inter and Vazirmatn
  files, 18 sizes from 10 px on 15 to 24 on 32, each at four fractions of a
  pixel, three rows a line (`bisim::tests::baseline`, its rows in
  `baseline_chrome.txt`): the rule lands all 1296 rows, upstream's misses
  433, and a window paints every one of them on Chrome's row at each scale.
  `paint_line` puts each row's glyphs, underline (1 px under the baseline)
  and strikethrough on it, and the chips their boxes round it. A text's rows
  start from the top layout kept, not its snapped box's: `Window::layout_bounds`
  notes what the snap took off an element's top (`note_laid_out`), the text
  keeps it at prepaint (`TextLayoutInner::bisim_row_residual`) and hands it
  to its rows as they are painted (`TextRows`), so a wrapped text's second
  row under a first one at 12.5 px stands on Chrome's 41, not 42. GPUI's own
  default line, 1.618 of the size, has no counterpart on a page (a browser's
  default is 1.5 and Tailwind's sizes set theirs): an app's text on it sits
  in a box tuned round its glyphs' centre on upstream's snapped boxes, so its
  baseline goes where Chrome puts it on an even line box centred where the
  snapped box is (`LineBaseline::new`), rather than floored inside the taller
  box, which put Bisim's English title bar, Friends and its server initials a
  pixel above the web's, or moved by what the snap took off, which put a
  message's time a pixel above its author. Which
  font's ascent and descent a line stands on is the platform's: on Windows
  each run's own font, never a fallback, the deepest text run setting it as
  Chrome's inline boxes do, and a family marked ` +rtl-neutrals` stands on
  the family its Arabic letters fall back to (`gpui_windows::bisim::strut`).
  Upstream took DirectWrite's line metrics, which follow the fallback fonts
  too, so a Persian label in Inter stood on Vazirmatn's deep descent about
  2 px higher than a Latin one beside it, and Latin in the Persian
  interface stood 2 to 3 px under the web's, whose Persian page names
  Vazirmatn first. Seen in Bisim's app at 100 % beside the web, dark, at
  1264 by 792 (each text line's rows lined up with the web's): in Persian a
  DM page went from 34 of 96 lines on the web's row to 70 and Friends from
  31 of 69 to 55, the title bar, the sidebar's rows and headings, server
  initials, a DM's heading, my panel's name and Latin names in Persian rows
  among them, and Privacy's 16.5 px captions and 19.5 px lines (11 lines a
  pixel low, none left); in English a DM page from 50 of 83 to 71 and
  Friends from 49 of 62 to 57 (Persian names in English rows, server tiles,
  a DM's heading and its first line, message lines, Privacy's title), the
  title bar and Privacy's captions kept. Still off, outside the fork:
  rows near the top of a long chat (the list's whole-pixel stacking,
  [Pixel snapping](#pixel-snapping)), in Persian the server tiles' "X" and a
  conversation's initials, which Bisim draws at 15.2 and 12.16 px where the
  web draws 15 and 12 (Vazirmatn's ascent or descent then rounds a pixel
  deeper), my panel's status line in both languages, 1 px low in both
  builds, whose box is laid out at 757.5 where the web's stands at 757, and
  Friends' heading in Persian, 1 px above the web's, which Bisim draws on
  GPUI's default line where the web has 20 px (kept from the fraction its
  box's snap took off, it would land, but a message's time would stand a
  pixel above its author). Not seen running at 125 or 150 % (every display
  of the machine it was built on is at 100 %); those scales rest on the
  measured rows and the window test. GPUI Kit's inputs paint their rows on
  Kit's 1.25 rem line, 19 px in an app whose rem is 15 px, where the web's
  fields have 20 (`text-sm`) or 24 (`text-base`): on 19 px Vazirmatn's 14 px
  text has a leading of -3, floored to -2 above, so a Persian placeholder
  stands a pixel above where upstream's centring put it, on the web's row
  by chance (seen at the review: Bisim's header search field and the emoji
  picker's search). An app gives such an input the web's line; Bisim's
  search field and its emoji picker's search do since (app `n11/fbase`),
  both on the web's rows again; its other 14 px Kit inputs were not
  looked at.
- **Kerning on, as in Chrome** (`gpui_windows::bisim::kerning`, tests only;
  2026-12-10): upstream hands DirectWrite the line's features as a list
  (`liga`, `clig` and `calt` on, and a font's own), and a list without
  `kern` laid Latin text out unkerned, every pair at its plain advances:
  "Te", "Yo" and "rv" stood 1.9, 1.8 and -0.4 px off Chrome's at 24 px, and
  an English line ran about 1 % wider than the web's (Bisim's Create Server
  title, 355 px in Chrome, wrapped in its 360 px line). `kern` is now on with
  the other three (one line in `apply_font_features`), and a font's
  `FontFeatures` with `kern` 0 turns it off. Right-to-left runs are still
  placed by HarfBuzz, which kerns by default too: the widths they are checked
  against agree, so none falls back to DirectWrite's glyphs. Text clamped to
  lines with an ellipsis (`line_clamp` with `text_ellipsis`) is shaped and
  wrapped whole first and kept whole when it fits (`fast::truncation::fits`,
  2026-12-11), as one-line truncation already was: `LineWrapper` sums
  characters shaped one at a time, unkerned, so text whose kerned rows just
  filled its lines lost its last word to an ellipsis (test:
  `fast::tests::truncation::clamped_text_that_fits_once_kerned_is_not_truncated`).
  Where the text does overflow, the cut still starts from that sum and is
  only moved shorter, so it can keep about a word less than Chrome's. Still unlike a
  browser: a wrapped line counts the space after its last word
  (`LineLayout::compute_wrap_boundaries`), where CSS lets that space hang, so
  a line whose words fit only without it breaks a word earlier (the Create
  Server subtitle's "...or a larger", 357.85 px in a 358 px box, here and in
  Chrome).
- **The app's fonts as fallbacks** (`gpui_windows::bisim::app_fonts`, Windows
  only): DirectWrite draws a character the chosen font lacks in a fallback
  font, and upstream looks `Font::fallbacks` up among the system's fonts
  only, so a family the app embedded could never be one. Now a font's
  fallback is the families in `Font::fallbacks` (the app's fonts first, then
  the system's), then every other family the app loaded, in the order it
  loaded them, then the system's. Bisim asks for Inter and gets Persian from
  its embedded Vazirmatn instead of Segoe UI. It matters for more than the
  letters' shapes: GPUI centred a line's glyphs on its ascent and descent,
  which DirectWrite took from the fonts the line's glyphs come from.
  Vazirmatn's descent is deep (1100 of 2048 units, for Persian letters), so
  Latin text drawn in Vazirmatn sat about 0.15 em above the middle of its
  line; Inter's ascent less its descent is its capital height, so a
  capital-letter label is centred exactly. Since 2026-12-12 a line stands on
  its runs' own fonts, never a fallback (`gpui_windows::bisim::strut`, "A
  line's baseline where Chrome puts it" above). While the app has loaded no
  font, upstream's fallback stays.
- **Where a tooltip stands** (`bisim::tooltip`, ours, opt-in): upstream's
  placement unless an app sets the `TooltipPlacement` global to
  `AbovePointer` (Bisim's app does): then above the pointer and centred on
  it, 10 px above its tip, or 24 px under it (past the arrow) when there is
  no room above, always 4 px inside the window. Upstream puts its corner a
  pixel below and right of the pointer, where it covered the control beside
  the one it names (the next tile of Bisim's server rail, the edge of a
  toolbar) and the arrow covered its first letters. Discord's tooltips stand
  above what they name; the pointer stands in for the element, whose bounds
  a tooltip request does not carry. It is a matter of taste, not of
  right-to-left text, so an app gets upstream's unless it asks.
- **Smooth wheel scrolling** (`bisim::smooth_scroll`, ours, opt-in):
  upstream's wheel unless an app sets the `WheelScrolling` global to
  `Smooth` (Bisim's app does): then a mouse wheel notch moves 100/3 px a
  line (100 px at Windows' three lines), glided on Bisim Glide, Bisim's own
  motion model, each frame showing where the glide is when the frame is on
  screen. Wheel acceleration is a second global, off by default. See
  [Smooth wheel scrolling](#smooth-wheel-scrolling).
- **Keystroke details** (`bisim::keys`, ours, exported as
  `gpui::bisim_keys`): `KeystrokeEvent`, what keystroke interceptors and
  observers get, gains `is_held`, `prefer_character_input` and
  `physical_key`. Key-downs for Caps Lock, Print Screen, Pause, Scroll
  Lock, Num Lock, the media and volume keys and the ISO key on a layout
  that types nothing there, which Windows' platform dispatches none of,
  only for an app that asks (opt-in, Bisim's app does). See
  [Keystroke details](#keystroke-details).
- **Moving pictures at their own pace** (`bisim::moving_image`, ours,
  2026-12-10): `img` showing a picture of more than one frame (a GIF, an
  animated WebP) wakes the view holding it once a frame, when the frame's
  own delay runs out, instead of asking for an animation frame on every
  layout. The view is rendered about ten times a second for a GIF of
  100 ms frames, not at the display's rate, and a list or a scrolling div
  showing one keeps its scroll layer. See [Moving pictures](#moving-pictures).
- **A notification's picture, and one that stays** (`bisim::toast`, ours,
  exported as `gpui::bisim_toast`, 2026-12-10): an app shows a system
  notification inside `with_look` with a picture from the disk (drawn
  beside the text, cut to a circle if asked) and whether it stays on screen
  until acted on (the web's `requireInteraction`); on Windows the toast gets
  the picture as its app logo and a reminder's scenario with Windows' own
  Dismiss. Upstream's `SystemNotification` is untouched. See
  [Toast pictures and staying toasts](#toast-pictures-and-staying-toasts).

## New public API

All of it exported from `gpui.rs` or defined in `bisim/`:

- Glass (`bisim::glass`): `gpui::Glass` (`blur`, `saturation`,
  `brightness`, `refraction`, `refraction_width`, `rim`; `Glass::regular`,
  `Glass::clear`, `Glass::is_visible`) and its `GlassRefinement`,
  `Style::glass` and `StyleRefinement::glass`, and the `gpui::GlassStyled`
  trait, implemented for every `Styled`: `backdrop_blur`,
  `backdrop_saturation`, `backdrop_brightness`, `glass_refraction`,
  `glass_refraction_width`, `glass_rim` and `glass`; and (2026-12-10)
  `Glass::backdrop_area` with `GlassStyled::glass_backdrop_area`, an element
  that bounds what a glass inside it reads ([Glass](#glass)). Hidden from
  the docs, for renderer crates: `GLASS_TEXTURE_BASE`, `GlassPass`,
  `GlassComposite`, `glass_pass`, `glass_sprites`, `glass_sprites_in` (in a
  window with a backdrop area, 2026-12-10) and `is_glass_texture`.

- `gpui::LayoutDirection { Ltr, Rtl }`, `gpui::TextDirection { Auto, Ltr, Rtl }`.
- `Window::set_layout_direction`, `Window::layout_direction`.
- `Styled::rtl`, `Styled::ltr`, `Styled::text_direction`.
- `TextStyle::direction: Option<LayoutDirection>` (inherited; `None` is the
  window's) and `TextStyle::text_direction: TextDirection` (inherited,
  `Auto` by default), and through `Refineable` the same two on
  `TextStyleRefinement`.
- `Style::direction: LayoutDirection` (the direction an element lays its
  children out in, resolved from the text style when its style is computed),
  and `StyleRefinement::direction`.
- `gpui::TextStart { Layout, Paragraph }`, a global
  (`cx.set_global(TextStart::Paragraph)`); `Layout`, upstream's, is the
  default. Set it before opening a window.
- `gpui::TooltipPlacement { AtPointer, AbovePointer }`, a global
  (`cx.set_global(TooltipPlacement::AbovePointer)`); `AtPointer`,
  upstream's, is the default.
- `gpui::WheelScrolling { Instant, Smooth }`, a global
  (`cx.set_global(WheelScrolling::Smooth)`); `Instant`, upstream's, is the
  default. It may change at any time: a glide under way then lands where it
  was going (a list's stops where it stands if a notch over it comes
  first).
- `gpui::WheelAcceleration { Off, On }`, a global
  (`cx.set_global(WheelAcceleration::On)`); `Off` is the default. Under
  `WheelScrolling::Smooth`, `On` lets a fast spin move farther per notch
  (see [Bisim Glide](#bisim-glide)).
- `Font::size_adjust(scale)`: the font drawn at `scale` times the size of the
  text it is in, for a run in a size of its own ([Run sizes](#run-sizes)).
  Hidden from the docs, for platform crates: `gpui::bisim_sized_face` and
  `PlatformTextSystem::bisim_sizes_runs` (a method with a default body).
- `Font::letter_spacing(em)`: the font with its characters `em` ems further
  apart, as CSS draws `letter-spacing: <em>em`
  ([Letter spacing](#letter-spacing)).
- `gpui::text_effect(effect, child)` and `gpui::TextEffect` (2026-12-16).
  Wrap a short label to paint a horizontal gradient or a glow from its
  normal foreground and a second RGB colour. `bisim::text_effect` uses
  shaped positions at device scale, preserving RTL ordering, truncation,
  hit tests and colour emoji. The gradient always runs from physical left
  to right. Glow approximates CSS shadows by blurring the coverage mask
  at half the shadow radius. Dark uses 0.45em and 0.12em, light 0.35em
  with 40% opacity. Normal painting stays in place for wrapped lines,
  selections, chips, mixed colours, unsupported raster data or a full budget.
  The label owns one image in element state and removes its atlas entry on
  drop. Keys include glyphs, relative positions, colour, effect and scale.
  The limit is 128 glyphs, 128 Ki pixels each for the stamp and summed
  glyph areas, and a 12 MiB budget per UI thread for the stamps, glyph
  keys and live pixel data in CPU images and atlas tiles. There is no
  cache or mask allocation for plain labels. `bisim::text_effect::tests`
  checks pixels, placement, storage and eviction. The Windows test
  `bisim::text_effect` runs real DirectWrite in a headless test window.
- `gpui::TextChip` and `Font::chip(chip)` (2026-12-10): the font's text
  drawn on a box with rounded corners and padding, the padding at its sides
  laid out ([Chips](#chips)); `TextChip::backgrounds_cover_padding`, for a
  chip inside a closed spoiler (2026-12-10).
- `ShapedLine::x_ranges_for_range`, `ShapedLine::paragraph_direction`,
  `WrappedLine::x_ranges_for_range`, `WrappedLine::paragraph_direction` (the
  base a line was shaped with, forced or its own), and the bidi-aware shadows
  listed above. `ShapedLine::reposition_glyphs` retains that base and recomputes
  caret stops after GPUI Kit expands tabs.
- `TextLayout::selection_for_drag(anchor, focus) -> Range<usize>` and
  `TextLayout::selection_edge_for_drag(position, rest_after) -> usize`
  (`bisim::drag_select`): what a drag selects of a painted text, as a
  browser selects it.
- The performance monitor's core (`bisim::monitor`), exported as the module
  `gpui::bisim_monitor`: `set_enabled`, `enabled`, `counters` (`Counters`),
  `layout_clock`, `frames` (`Frame`, with `present_call`, `FRAMES`),
  `presents` (`Presents`, with `call` and `shown`, 2026-12-10), `PresentCall` (the swap chain's
  present call raw: `time` on the clock and the main thread's `cycles` in
  it, with `add`), `part` (`Part`), `parts`
  (`PartTime`), `gpu` (`GpuSample`, its `memory` an `Option` until counted;
  `GpuMemory` with `total`), `gpu_frames` (`GpuPasses`, with `glass` and
  `total`) and
  `frame_memory` (`FrameMemory`, with `total`). Hidden from the docs, for renderer crates: `publish_gpu`, `GpuReport` and
  `atlas_key`. See [Performance monitor](#performance-monitor).
- `KeystrokeEvent::is_held: bool`, `KeystrokeEvent::prefer_character_input:
  bool` and `KeystrokeEvent::physical_key: Option<SharedString>`, and the
  module `gpui::bisim_keys` (`bisim::keys`), whose notes name the physical
  keys, with `with_physical_key` for platform crates, and
  `set_lock_key_downs` (off by default) with `lock_key_downs`, for platform
  crates. See [Keystroke details](#keystroke-details).
- The module `gpui::bisim_pointer` (`bisim::pointer`, 2026-12-10):
  `set_posted_input` (off by default) and, hidden from the docs, for
  platform crates, `posted_input`. See
  [The pointer leaving a window](#the-pointer-leaving-a-window).
- The module `gpui::bisim_toast` (`bisim::toast`, 2026-12-10): `ToastLook`
  (`picture`, `round`, `stays`) and `with_look` and, hidden from the docs,
  for platform crates, `current`. See
  [Toast pictures and staying toasts](#toast-pictures-and-staying-toasts).

- A family name ending in ` +rtl-neutrals` (2026-12-10, Windows): the
  family, with the spaces and punctuation of its right-to-left text drawn
  in that text's font ([What it does](#what-it-does)). A string, not a
  type: an element sets it with `.font_family(..)` and inherits it as any
  family, and letter spacing and run sizes take it as any family.

`LineLayout`, `ShapedRun` and `ShapedGlyph` keep upstream's fields: GPUI Kit
builds them with exhaustive struct literals (`tab_stops.rs`, `inline.rs`), so
a new field there would break it; what Bisim keeps about a line lives beside
it (`bisim::line_notes`). `KeyDownEvent` and `Keystroke` keep upstream's
fields for the same reason (GPUI Kit's tests build key-downs with
exhaustive literals); `KeystrokeEvent` gained three, and neither GPUI Kit
nor Bisim's app builds one. `TextStyle` and `Style` gained fields; GPUI Kit
builds those with `..Default::default()` only. GPUI Kit 0.11.0 compiles
against this branch with its `gpui-fast` feature.

## Upstream files changed, and why

From gpui-fast's point of view each of these is upstream, `fast/` included.

| File | Change | Why |
|---|---|---|
| `crates/gpui_windows/src/direct_write.rs` | Zed PR #67281 verbatim: `DrawGlyphRun`, `StringIndexConverter`, `glyph_utf16_start_indices`, tests; `ClusterAnalyzer` removed | RTL runs were drawn reversed. Expect conflicts until upstream merges #67281, then take upstream's. |
| `crates/gpui/src/text_system/line_layout.rs` | #67281's `LineLayout::split_at` partition; hooks: `layout_line` shapes through `bisim::bidi::shape_line`, `layout_wrapped_line` passes the result through `bisim::bidi::wrap_logically`, and both first hand a line with a forced direction to `bisim::bidi::forced_line` / `forced_wrapped`; `apply_force_width_to_layout` is `pub(crate)` | base direction, logical wrapping, forced direction |
| `crates/gpui/src/gpui.rs`, text effects | re-exports `TextEffect` and `text_effect` | public API |
| `crates/gpui/src/text_system/line.rs`, text effects | `paint_line` calls `bisim::text_effect::paint` after alignment and skips monochrome glyphs only if it succeeded | styled label text |
| `crates/gpui/src/text_system/line.rs`, chips | the three `has_background` early returns and `paint_line_background`'s also go on for a line holding a chip (`bisim::chips::in_layout`), and `paint_line_background` paints its chips first (`bisim::chips::paint`, two lines) | a chip's box, under a selection's background ([Chips](#chips)) |
| `crates/gpui/src/text_system/line_layout.rs`, chips | `compute_wrap_boundaries` drops the break opportunities inside a chip kept whole (`bisim::chips::keep_breaks`, one line) | a mention and a time never cut ([Chips](#chips)) |
| `crates/gpui/src/text_system/line_layout.rs`, a break before an isolate | `compute_wrap_boundaries` gives back the break opportunities before bidi formatting characters, which have no glyph (`bisim::bidi::breaks_before_controls`, two lines) | the word before a mention stays on its row, as the web breaks it |
| `crates/gpui/src/text_system/line.rs` | #67281's test; `paint_line` and `paint_line_background` decorate by glyph index (#57240, an in-place rewrite of their decoration code); `ShapedLine::split_at` splits through `bisim::bidi::split_layout`; four one-line hooks resolve the alignment through `bisim::direction::line_align`, handing it the `App` for the `TextStart` global; `paint_line_background` ends the background still open after the last glyph at `bisim::decorations::last_row_end_x` (one call in place of upstream's six lines) | decorations and alignment; a background at the end of an aligned row is painted |
| `crates/gpui/src/text_system.rs`, backgrounds | `shape_text` asks `bisim::decorations::splits_font_run` whether a new decoration run begins a font run, in place of `!decoration_changed` | a background alone does not split shaping |
| `crates/gpui/src/style.rs` | `Style::direction`, `TextStyle::direction` and `TextStyle::text_direction`, with their defaults | direction, inherited through the text style |
| `crates/gpui/src/styled.rs` | `Styled::rtl`, `Styled::ltr`, `Styled::text_direction`, forwarding to `bisim::direction::set` and `bisim::text_direction::set` (allow-listed, one hunk of 15 lines) | public API |
| `crates/gpui/src/elements/div.rs` | `compute_style_internal` ends with `bisim::direction::mirror_style` | mirrors every element style once, for layout and paint alike |
| `crates/gpui/src/elements/list.rs` | `bisim::direction::mirror_style` after each of the three places `List` computes its style | the list's padding and node mirror |
| `crates/gpui/src/elements/anchored.rs` | `pub(crate)` on `anchor`, `placement`, `offset` and `Placement`; `request_layout` calls `bisim::direction::mirror_anchored` and mirrors its own node's style (`bisim::direction::mirrored`); `prepaint` passes the children's offset through `bisim::direction::anchored_offset` | anchored corners flip; children placed from the right edge |
| `crates/gpui/src/elements/text.rs` | `TextLayout::wrapped_text` takes each row's first byte from `bisim::bidi::wrap_boundary_index`; `index_for_position` and `position_for_index` go through `bisim::text_hit::unaligned` and `position` | logical rows; alignment in hit testing |
| `crates/gpui/src/taffy.rs` | the Taffy style's `direction` from `bisim::direction::taffy_direction` | flex rows and grid columns run right to left |
| `crates/gpui/src/fast/layout.rs` | `layout_fingerprint` hashes the direction (`bisim::direction::hash_direction`) | retained layout nodes see a direction change |
| `crates/gpui/src/fast/text.rs` | `measure_text` shapes under the measured style's `text_direction` (`bisim::text_direction::ShapingDirection`); `shapes_as` compares it (`shapes_alike`); `prepaint_text` notes the alignment, with the app's `TextStart` (`bisim::text_hit::note_alignment`) | forced direction; hit testing |
| `crates/gpui/src/fast/interactive_text.rs` | `insert_clickable_hitboxes` lays its stretches through `bisim::text_hit::clickable_stretches` | the hand shows over a link where it is painted |
| `crates/gpui/src/window.rs` | `Window::bisim_direction` field (`bisim::direction::WindowDirection`) and its initial value; `with_text_style` shapes under the refinement's `text_direction` while it is pushed; a deferred draw's prepaint shapes under its stack's (`ShapingDirection::follow`), and its paint puts its stack back (`bisim::direction::enter_deferred_paint`, emptied after by `leave_deferred_paint`) | the window's direction, and whether any element set one (until one does, the direction is read without resolving the text style, so a window that never mirrors pays nothing); forced direction for elements that shape themselves; direction inside popovers and menus |
| `crates/gpui/src/fast/splice.rs` | `Inherited` holds a `ShapingDirection` set in `enter_gap` from the gap's stack and dropped in `leave_gap` | a nested view built again on its own shapes with the direction around it |
| `crates/gpui/src/gpui.rs` | `mod bisim;` and `pub use` of `LayoutDirection`, `TextStart` and `TextDirection` | module and public types |
| `crates/gpui/src/text_system.rs`, run sizes | `TextSystem::new` keeps the platform's text system behind `bisim::run_size::SizedFonts::wrap` | every call with a sized font id answers for its face scaled |
| `crates/gpui/src/platform.rs` | `PlatformTextSystem::bisim_sizes_runs`, `false` by default, `#[doc(hidden)]` | a platform says it lays a run out in its own size |
| `crates/gpui/src/fast/text.rs`, run sizes | `measure_inputs` passes the line height through `bisim::run_size::line_height` | a run sized up grows a relative line height |
| `crates/gpui/src/gpui.rs`, run sizes | `#[doc(hidden)] pub use` of `bisim::run_size::sized_face` as `bisim_sized_face` | for platform crates |
| `crates/gpui_windows/src/direct_write.rs`, run sizes | `layout_line_without_separators` takes each run's face from `bisim::run_size::face`, its size from `bisim::run_size::size`, sizes the first run once the line's metrics are read (`size_first_run`) and raises them for a larger run (`grown_metrics`); `bisim_sizes_runs` is `true` | DirectWrite lays a run out in its own size |
| `crates/gpui/Cargo.toml` | `unicode-bidi` dependency (already a workspace dependency of `gpui_wgpu`) | UAX #9 |
| `crates/gpui/src/text_system.rs`, underlines | `underline_y_offset` is the baseline and 1 px, in place of 0.618 of the descent (one line, and its comment); `UNDERLINE_DESCENT_OFFSET_FACTOR` goes | an underline where Chrome draws it |
| `crates/gpui/src/fast/pointer.rs` | `note_hover` keeps the state layout read and, when the hover it paints differs, calls `settle` (new, with its per-window record of the frame that last asked) | an element laid out with the hover it is painted with, one frame after a view changes under a still pointer |
| `crates/gpui/src/fast/tests/pointer.rs` | the gpui-kit#4072 test takes the frame asked for in place of its own `window.refresh()`; `hover_after_a_view_change` | the same |
| `crates/gpui_windows/src/direct_write.rs`, spaces in Persian text | `DirectWriteState::bisim_neutrals` (`bisim::neutrals::NeutralFonts`) and its initial value; `select_and_cache_font` selects a family marked ` +rtl-neutrals` as the family without the mark (`bisim::neutrals::unmarked`), notes it (`bisim::neutrals::note`, which notes the family's ascent and descent for `bisim::strut` too) and keeps the id under the marked font; `layout_line_without_separators` calls `bisim::neutrals::apply` once the runs are set (one line); `glyph_for_char` is `pub(crate)` | a right-to-left sentence's spaces and punctuation in its letters' font, for a family that asks |
| `crates/gpui_windows/src/direct_write.rs`, kerning | `apply_font_features` adds `kern` 1 beside `liga`, `clig` and `calt`, and takes a font's `kern` 0 as theirs (five lines) | Latin pairs kerned as Chrome kerns them ([What it does](#what-it-does)) |
| `crates/gpui_windows/src/direct_write.rs`, `select_and_cache_font` | one line after the font is found: `bisim::app_fonts::with_app_fallbacks` | the app's fonts as fallbacks |
| `crates/gpui_windows/src/direct_write.rs`, `RendererContext`, `DrawGlyphRun`, `layout_line_without_separators` | a field `rtl: bisim::shape::NotedRuns`; one line after a run's glyphs are pushed: `bisim::shape::note`; one line after `Draw`: `bisim::shape::reshape` | right-to-left runs placed by HarfBuzz |
| `crates/gpui_windows/Cargo.toml` | `harfrust = "0.5"` | right-to-left runs placed by HarfBuzz |
| `crates/gpui_windows/src/gpui_windows.rs` | `mod bisim;` | the app's fonts as fallbacks; tests against DirectWrite |
| `crates/gpui/src/style.rs`, glass | `Style::glass` (`#[refineable]`, a `bisim::glass::Glass`) and its default; `GlassRefinement` in the import list (the `Refineable` derive names a field's refinement by the last segment of its type's path, so it has to be in scope); `Style::paint` calls `bisim::glass::capture` before `paint_drop_shadows` and `bisim::glass::composite` after it | glass, read before the element's own shadow and drawn under its background |
| `crates/gpui/src/gpui.rs`, glass | `pub use` of `bisim::glass`'s public types and, `#[doc(hidden)]`, of what renderers read | public API |
| `crates/gpui_windows/src/fast/frame.rs` | `FrameState::bisim_glass` (`bisim::glass::GlassFrame`); the opaque pre-pass draws as many quads as `bisim::glass::opaque_quads` says; `draw_scene_masked` hands each batch to `bisim::glass::draw_batch` first | glass drawn in paint order; no opaque rectangle above a glass in its backdrop |
| `crates/gpui_windows/src/fast/rounded_clip.rs` | `restore_globals` puts back whether the quad pass draws opaque rectangles from `bisim::glass::draws_opaque` instead of `false` | a rounded clip group in a scene with glass |
| `crates/gpui_windows/src/fast/occlusion.rs` | `Occlusion::of` takes its occluders from `bisim::glass::occluders` | overdraw culling keeps what glass reads |
| `crates/gpui_windows/src/fast/partial.rs` | `Partial::frame` passes the plan through `bisim::glass::widen`; `tidy` and `MAX_DAMAGE` are `pub(crate)` for it | partial redraw draws a glass again when anything under it changes |
| `script/check-upstream`, `script/upstream-allowlist` | `bisim/` treated as `fast/`, `bisim` hooks counted apart; an allow-list entry for `styled.rs` | the check reports only the ported pull requests |
| `crates/gpui/src/window.rs`, tooltips | `prepaint_tooltip` hands upstream's bounds to `bisim::tooltip::place`, which keeps them or, with `TooltipPlacement::AbovePointer`, puts the tooltip above the pointer | an app can have a tooltip stand above the pointer, centred, or under it without room above (Discord's), not on the control beside |
| `crates/gpui/src/gpui.rs`, smooth wheel | `pub use` of `bisim::smooth_scroll::WheelScrolling` and `WheelAcceleration` | public API |
| `crates/gpui/src/window.rs`, smooth wheel | `Window::bisim_wheel` field (`bisim::smooth_scroll::WindowWheel`) and its initial value | the glides running in a window |
| `crates/gpui/src/elements/div.rs`, smooth wheel | `Interactivity::paint_scroll_listener` takes a `bisim::smooth_scroll::DivWheel::paint` between upstream's `hitbox` and `current_view` lines, and its wheel listener hands the delta it mapped onto the container's axes to `bisim::smooth_scroll::div_wheel` before the concurrent-scroll rule, returning when a glide took the notch | a div's wheel, and a `uniform_list`'s (it scrolls through the div's listener), glides |
| `crates/gpui/src/elements/list.rs`, smooth wheel | `List::paint` takes a `bisim::smooth_scroll::ListWheel::paint` after upstream's `hitbox_id` line, and its wheel listener hands the event to `bisim::smooth_scroll::list_wheel` before upstream's accumulator, returning when a glide took the notch; `StateInner::scroll` is `pub(crate)`; `bisim::smooth_scroll::list_jumped` is the first line of `ListState::reset`, `scroll_by`, `scroll_to_end`, `set_follow_mode`, `scroll_to`, `scroll_to_reveal_item`, `scrollbar_drag_started` and `set_offset_from_scrollbar`, and runs as `List::prepaint` applies an autoscroll request | a list's wheel glides, through upstream's own scroll; code that moves a list ends its glide |
| `crates/gpui/src/fast/layers/policy.rs` | `last_decision` is no longer `#[cfg(test)]`; `decide` takes `bisim::smooth_scroll::glide_bypasses` as one more operand of `jumped` (one line after it) | the wheel trace logs what a container's scroll layer did in each frame of a glide; a list a glide moves under a moving pointer is not painted again before every move |
| `crates/gpui_windows/src/clipboard.rs` | With both `BISIM_TEST_OFFSCREEN` and `BISIM_TEST_CLIPBOARD=memory`, route GPUI reads and writes through `bisim::clipboard`. This process starts with an empty clipboard, keeps the last whole item in memory and never opens the Windows clipboard. |
| `crates/gpui_windows/src/system_settings.rs` | `WindowsSystemSettings::update` reads the wheel settings again when `bisim::wheel_settings::changed` says so (a guard in place of upstream's arm), which matches the SET actions only | `WM_SETTINGCHANGE` carries the SET action of a change (`SPI_SETWHEELSCROLLLINES`, `SPI_SETWHEELSCROLLCHARS`), not the GET ones upstream matched, so a new number of lines a notch scrolls was read only when the app started again |
| `crates/gpui/src/fast/layers/hover_freeze.rs` | `frozen` also holds while `bisim::smooth_scroll::holds_hover` says a glide runs in the window (one more operand in its condition) | hover held still under a still pointer for as long as a glide moves rows under it, not 100 ms after its last notch |
| `crates/gpui/src/gpui.rs`, performance monitor | `pub use bisim::monitor as bisim_monitor;` | public API |
| `crates/gpui/src/window.rs`, performance monitor | `Window::draw` calls `bisim::monitor::frame_drawn` after `self.needs_present.set(true)`; `Window::present` holds the guard `bisim::monitor::present_timer` from just before `fast::composition::present` | the monitor keeps each frame as it ends, and times each present with the swap chain's present call its renderer reports inside it |
| `crates/gpui/src/fast/stats.rs` | `FramePhaseTimes`' `build`, `prepaint` and `paint` are `pub(crate)` | the monitor reads a frame's phases without `test-support`, where `Window::layout_stats` is not compiled |
| `crates/gpui/src/fast/text.rs`, performance monitor | `LineShaping`'s `lines_shaped`, `shape_nanos` and `shape_timed` are `pub(crate)` | the monitor reads the lines shaped and their time, and turns that timing on and off |
| `crates/gpui_windows/src/fast/frame.rs`, performance monitor | `FrameState::bisim_monitor` (`bisim::monitor::GpuTimer`, empty until the monitor is on); the first line of `draw_scene_masked`'s batch loop is `bisim::monitor::mark` | each batch's kind of work, timed on the GPU while the monitor is on |
| `crates/gpui_windows/src/directx_renderer.rs` | `present` holds the guard `bisim::monitor::presenting` from its first line | ends the frame's GPU timing, reads the frame three back (one not finished then is read as the next frame begins), counts the GPU memory when due, and reports it after the swap chain's present with that call's time and the main thread's cycles in it |
| `crates/gpui_windows/src/directx_atlas.rs` | `DirectXAtlasTextures`' three texture lists, `DirectXAtlasTexture`, and its `bytes_per_pixel` and `allocator` are `pub(crate)` | the monitor counts the atlas's texture bytes |
| `crates/gpui_windows/src/directx_atlas.rs`, picture edges | `DirectXAtlasTexture::allocate` allocates `bisim::atlas_gutter::outer` and returns `bisim::atlas_gutter::inset(tile)`; `DirectXAtlasTextures::allocate` pushes a texture of the outer size; `DirectXAtlasTexture::upload` uploads `bisim::atlas_gutter::padded`'s bounds and pixels when there are some (two lines) | a picture's edge sampled from the picture alone |
| `crates/gpui_windows/src/fast/layers/tile_cache.rs` | `TileCache`'s `tiles` and `pool`, `Tile` and its `texture`, `TileTexture::size` and `tile_bytes` are `pub(crate)` | the monitor counts the scroll layers' tile bytes |
| `crates/gpui/src/app.rs`, keystroke details | `KeystrokeEvent::is_held`, `prefer_character_input` and `physical_key`, each documented by a link to `crate::bisim_keys` | what a keystroke tells of its key press |
| `crates/gpui/src/window.rs`, keystroke details | `dispatch_key_event` reads the key press's details once (`bisim::keys::KeyFacts::of`, a `bisim_key` local) and hands them on: a `bisim_key` parameter of `dispatch_keystroke_interceptors`, `dispatch_keystroke_observers` and `finish_dispatch_key_event`, and three field lines in each `KeystrokeEvent` literal; `replay_pending_input` hands on `KeyFacts::default()` | interceptors and observers get the key-down's held flag and preference, and the physical key its platform named |
| `crates/gpui/src/gpui.rs`, keystroke details | `pub use bisim::keys as bisim_keys;` | public API |
| `crates/gpui_windows/src/events.rs`, keystroke details | `handle_keydown_msg` dispatches inside `gpui::bisim_keys::with_physical_key`, the key named by `bisim::keys::physical_key` (two lines in place of one); a key with no key-down returns `bisim::keys::lock_key_down` in place of `Some(1)`, and one line after the dispatch takes `bisim::keys::caps_lock_down` | the number pad's keys and the ISO key (`intlbackslash`) named on Windows; key-downs for Caps Lock, Print Screen, Pause, Scroll Lock, Num Lock, the media and volume keys and the ISO key on a layout that types nothing there, for an app that asks |
| `crates/gpui/src/elements/div.rs`, the pointer leaving | `register_tooltip_mouse_handlers` registers `bisim::tooltip::end_on_exit` (one line) | a tooltip, shown or waiting to show, ends as the pointer leaves the window |
| `crates/gpui/src/gpui.rs`, the pointer leaving | `pub use bisim::pointer as bisim_pointer;` | public API |
| `crates/gpui_windows/src/events.rs`, the pointer leaving | `WM_MOUSELEAVE` and `WM_NCMOUSELEAVE` hand the message and upstream's answer to `bisim::pointer::leave`; `start_tracking_mouse` asks `bisim::pointer::tracking` for its flags, and is `pub(crate)` so `leave` can arm the tracking again | `MouseExited` when the real cursor is off the window; the tracking armed again at once when it is still on it; no tracking of the real cursor while the pointer is posted |
| `crates/gpui/src/taffy.rs`, pixel snapping | `layout_bounds` snaps the absolute edges through `bisim::snap::round`; `AbsoluteLength::to_taffy` hands layout `bisim::snap::length`; `snap_measured_size_to_device_pixels` is `bisim::snap::measured` (three one-line hooks; three `util` imports dropped) | fractions kept through layout, edges snapped half up, as Chrome ([Pixel snapping](#pixel-snapping)) |
| `crates/gpui/src/window.rs`, pixel snapping | `pixel_snap` and `snap_bounds` round through `bisim::snap::device` (one-line hooks) | the same |
| `crates/gpui/src/text_system/line.rs`, the baseline | `paint_line` takes the first row's baseline and underline from `bisim::baseline::first_row` (two lines in place of three) and each wrapped row's from `LineBaseline::row` (one line); `paint_line_background` hands the chips' cuts the text's `bisim::baseline::RowGrid` (one line); upstream's three underline tests read the underline's place through `bisim::baseline::underline_y` (and the wrapped one its second row's) | a line's baseline where Chrome puts it ([What it does](#what-it-does)) |
| `crates/gpui/src/elements/text.rs`, `fast/text.rs`, `window.rs`, the baseline | `TextLayoutInner::bisim_row_residual` (one field, zero where a measurement is made, set at prepaint from `bisim::baseline::laid_out_residual`); `paint_lines` holds `bisim::baseline::TextRows` while it paints (one line); `Window::layout_bounds` calls `bisim::baseline::note_laid_out` (one line) | a text's rows from the top layout kept, not its snapped box's |
| `crates/gpui_windows/src/direct_write.rs`, the line's metrics | `layout_line_without_separators` takes the line's ascent and descent from `bisim::strut::metrics` (one line in place of nine reading DirectWrite's line metrics); `DirectWriteState::fonts` is `pub(crate)` | a line stands on its runs' own fonts, never a fallback's |
| `crates/gpui/src/elements/div.rs`, `fast/layers/wheel.rs`, pixel snapping | a scroll container's padding, where its scroll range is worked out, is `bisim::snap::scroll_padding` (one line each); a test's box is 50.5 px (`bisim` note) | a box its content fits in layout does not scroll, wherever it stands |
| `crates/gpui/src/fast/layout.rs`, `fast/text.rs`, `fast/layers/paint.rs`, pixel snapping | the root's stretched size is `bisim::snap::length`; a text's line height is `bisim::snap::unsnapped`; `snap_offset` rounds through `bisim::snap::device` | the same, and scroll layers snap a scroll offset as `pixel_snap` does |
| `crates/gpui/src/text_system/line.rs`, a selection over a chip | `paint_line_background` takes the line's `bisim::chips::cuts` and paints each band through `bisim::chips::paint_band` (one line, and three in place of `window.paint_quad`) | a selection leaves a chip's padding out ([Chips](#chips)) |
| `crates/gpui/src/elements/img.rs`, moving pictures | `ImgState::bisim_wake` (`bisim::moving_image::FrameWake`) and its initial value; the frame's time read from `bisim::moving_image::now` (the executor's clock) in place of `Instant::now()`; upstream's `request_animation_frame` while the picture has more than one frame replaced by `bisim::moving_image::wake` (five lines in place of six) | the view holding a moving picture is woken once a frame at the frame's delay, not on every frame the display shows, and a scroll container around it keeps its layer ([Moving pictures](#moving-pictures)) |
| `crates/gpui/src/gpui.rs`, toasts | `pub use bisim::toast as bisim_toast;`, with a comment line, in a group of its own after upstream's exports (the `bisim` export group is at the file's 16-line hunk budget) | public API |
| `crates/gpui_windows/src/system_notifications.rs` | `toast_document` calls `bisim::toast::dress` once, after the actions and before the `<audio>` (one line) | a toast takes the picture and the staying its app gave it ([Toast pictures and staying toasts](#toast-pictures-and-staying-toasts)) |
| `Cargo.lock` | `unicode-bidi` for `gpui` | build |

New files: `crates/gpui/src/bisim/` (`mod.rs`, `bidi.rs`, `chips.rs`, `decorations.rs`,
`direction.rs`, `frame_clock.rs`, `glass.rs`, `glide.rs`, `keys.rs`, `letter_spacing.rs`,
`line_notes.rs`, `monitor.rs`, `moving_image.rs`, `pointer.rs`, `reorder.rs`, `run_size.rs`, `smooth_scroll.rs`, `snap.rs`,
`text_direction.rs`, `text_hit.rs`, `toast.rs`, `tooltip.rs`, `tests/`),
`crates/gpui_windows/src/bisim/` (`mod.rs`, `app_fonts.rs`, `atlas_gutter.rs`, `chips.rs` (tests only), `glass/mod.rs`,
`glass/glass.hlsl`, `glass/tests.rs`, `kerning.rs` (tests only), `keys.rs`, `letter_spacing.rs` (tests only),
`monitor.rs`, `monitor/tests.rs`, `neutrals.rs`, `pointer.rs`, `run_size.rs`, `shape.rs`,
`toast.rs`, `underline.rs` (tests only), `wheel_settings.rs`, `clipboard.rs`),
`crates/gpui/examples/bisim_rtl.rs`, `crates/gpui/examples/bisim_glass.rs`,
`crates/gpui/examples/bisim_run_size.rs` and this page. No crate was added
for glass, run sizes or letter spacing, nor for the frame clock: gpui's `windows`
dependency takes the workspace's features, which already include
`Win32_Graphics_Dwm` and `Win32_System_Performance`.

## When merging gpui-fast or Zed

- `direct_write.rs`: if upstream merged #67281, keep upstream's version. If
  it changed `DrawGlyphRun` otherwise, port the change onto #67281's loop.
- `line.rs`, `paint_line` and `paint_line_background`: upstream's decoration
  walk was replaced by a per-glyph lookup. Port any change upstream makes to
  how runs are decorated onto the lookup (`bisim::decorations`).
- `line_layout.rs`, `layout_line` and `layout_wrapped_line`: keep the
  `crate::bisim::bidi` hooks at their start and around upstream's shaping and
  wrapping.
- `line.rs` and `line_layout.rs`, chips: keep `bisim::chips::paint` first in
  `paint_line_background`'s layer, the early returns going on for a line
  with a chip, and `breaks_before_controls` then `keep_breaks` right after
  `compute_wrap_boundaries` collects its break opportunities.
- `window.rs`, `paint_deferred_draws`: this branch puts a deferred draw's
  text style stack back for its paint (`bisim::direction::enter_deferred_paint`),
  as upstream does for its prepaint only. So whatever a deferred element reads
  of the text style while painting (alignment, `Window::text_style`) now
  comes from around the `deferred` element, in a left-to-right window too.
  If upstream starts putting it back itself, drop the hook and keep
  `ShapingDirection::follow` beside upstream's.
- gpui-fast's `docs/upstream-sync.md` step 5 (`fast/interactive_text.rs`
  follows `LineLayout::index_for_x`): for text that reorders, the stretches
  now come from `bisim::text_hit` and follow the caret stops; text that does
  not still goes through fast's own stretches, shifted by the row's
  alignment, so port upstream's changes there as before.

- `style.rs`, `Style::paint`: the glass hooks sit on either side of
  `paint_drop_shadows`. If upstream moves the shadows, keep the capture
  before them and the composite between them and the background.
- `fast/frame.rs`, `draw_scene_masked`: if gpui-fast changes the opaque
  pre-pass, or adds a pass that draws before the batches, it must not draw
  anything over a glass before the glass reads its backdrop
  (`bisim::glass::opaque_quads` stops the pre-pass at the first glass). A new
  batch kind needs nothing, nor does a new render target: glass reads
  whichever target is bound.
- `platform.rs`, `PlatformTextSystem`: `bisim::run_size::SizedFonts` stands
  between the text system and the platform and forwards every method,
  answering for sized and spaced font ids (letter spacing travels in the
  same ids). A
  method upstream adds must be forwarded there too, one with a default body
  included, or that call is answered by the default instead of the platform
  (a required method fails to compile, a default one does not).
- `direct_write.rs`, `layout_line_without_separators`: the run size hooks
  sit where it looks a run's font up and sets its size. If upstream reads the
  line's metrics elsewhere, keep the first run's size set after them, so a
  small first run does not shrink the line.
- If upstream ever adds a backdrop filter of its own (Zed's closed drafts
  #63773 to #63780 tried, as offscreen effect layers), compare it with
  `bisim::glass` before keeping both.
- `div.rs`, `paint_scroll_listener`: the two smooth wheel hooks stand
  between upstream lines, never next to gpui-fast's (`fast_scroll_max`,
  `subtrees`, `fast_container`, the `moves` check), so check-upstream counts
  them as Bisim's: gpui-fast's allow-listed budget for `div.rs` is spent.
  `div_wheel` must stay after the listener maps the delta onto the
  container's axes and before anything moves the offset. If upstream
  changes how the wheel listener maps or applies a delta, port it into
  `div_wheel`, which applies the concurrent-scroll rule itself to a notch
  it glides.
- `list.rs`, `ListState`: a list's glide ends only when code that moves the
  list calls `bisim::smooth_scroll::list_jumped`. Any `ListState` method
  upstream adds that moves the list (sets the anchor, the follow state or
  the offset) needs that line first, or a glide under way carries on from
  where the code put the list. A method that only adds, removes or measures
  rows must not have it. If upstream changes `StateInner::scroll` (what a
  wheel delta does to a list), the glide follows, since each step goes
  through it; if upstream's list wheel listener stops calling it, port the
  change into `list_wheel`.
- `fast/layers/hover_freeze.rs`, `frozen`: keep `holds_hover` among the
  reasons hover is held, beside the pointer check. If gpui-fast changes
  what a wheel event does to the freeze (`note_wheel`), check that a zero
  `Lines` event still holds hover and draws the window again once, as
  `smooth_scroll`'s tick relies on when the last glide settles.
- `window.rs`, `Window::draw`: `bisim::monitor::frame_drawn` must stay
  after the frame is finished (the layout engine cleared, the frames
  swapped, the focus listeners run), so the counters it diffs hold the whole
  frame; `Window::present`: `present_timer`'s guard must be taken before
  `fast::composition::present`. If gpui-fast moves or renames
  `FramePhaseTimes`, `LineShaping`'s counters or `LayoutRetention`'s
  `stats` and `timed`, follow it in `bisim::monitor::counters`, `switch_on`
  and `switch_off`; `the_frames_kept_add_up_to_the_window_counters` compares
  the monitor's frames with `Window::layout_stats`.
- `element.rs`, `Element` and `ElementObject`: `bisim::monitor::Part`
  forwards every method of `Element`, and `bisim::monitor::Timed` every
  method of `ElementObject`. A method upstream adds to either must be
  forwarded there too (one with a default body included, which compiles
  without it), or a part is no longer drawn as its element alone. The gate
  in `tests/monitor.rs` (`a_part_draws_as_its_element_alone_*`) is what
  shows it.
- `fast/frame.rs`, `draw_scene_masked`: `bisim::monitor::mark` must stay the
  first line of the batch loop, before the batch draws, and keep being
  handed the loop's `mask` (a rounded clip group's content is drawn with
  one, and is told apart from a scroll layer tile's by it). A new batch kind
  needs a kind in `bisim::monitor::Kind::of`; a new pass that draws outside
  the loop (as the opaque pre-pass does) needs a `bisim::monitor::note`
  before it, or its time counts to the kind before. If gpui-fast renames
  the atlas's texture lists or the tile cache's maps, follow it in
  `bisim::monitor::atlas_bytes` and `tile_bytes`.
- `directx_renderer.rs`, `present`: `bisim::monitor::presenting`'s guard
  must be taken before the swap chain presents (it ends the frame's
  timestamps, which the present then hands to the GPU) and held across it,
  inside `Window::present` (its report hands the present call to
  `present_timer`'s guard). If upstream presents from somewhere else, the
  frame must be ended there, and the guard's marks must stay right before
  and right after the swap chain's present.
- `elements/img.rs`, `Img::request_layout`: `bisim::moving_image::wake`
  stands where upstream asked for an animation frame, after the frame to
  show is picked, and is handed that frame's delay, `ImgState`'s
  `last_frame_time` (which it may set to now) and `bisim_wake`. If upstream
  changes how a frame is picked (`frame_index`, `last_frame_time`), `plan`
  must follow it; if it asks for an animation frame anywhere again, a list
  showing a moving picture loses its layer, which
  `a_list_showing_a_moving_picture_keeps_its_layer` shows.

## GPUI Kit

GPUI Kit 0.11.0 has a right-to-left model of its own: one application-wide
direction (`gpui_base::LayoutDirection::global`, from the system's language
unless the application sets it), logical style helpers (`ps`/`pe`,
`ms`/`me`, `border_s`, `flex_row_dir`, ...) that resolve to physical sides by
it, and components that read it (arrow keys, which side a submenu or sheet
opens on, chevron icons). This branch mirrors physical styles instead, the
way rtlcss does. The two must not both be on: a component written with
GPUI Kit's logical helpers, under GPUI Kit's right-to-left direction and this
branch's, mirrors twice and ends up left to right. Until that is settled,
an application keeps GPUI Kit's direction left to right and sets this
branch's (`Window::set_layout_direction`), and GPUI Kit's own direction-aware
behaviour (arrow keys, chevrons) is then left to right; or the reverse. The
two `LayoutDirection` types do not clash by name (GPUI Kit's is in
`gpui_base`).

GPUI Kit's direction is not off by default: `gpui_base::init` takes it from
the system's preferred language, so on a Persian Windows it is right to left
with no code at all (on the English machine these checks ran on it came up
left to right, printed after `gpui_kit::init`). Observed with a scratch
application on `gpui-kit` 0.11.0 with its `gpui-fast` feature, every GPUI
crate patched by path to this branch's `compat/` (as `desktop-native` does),
showing a `MessageScroller`, a `Button`, and a box with GPUI Kit's
`border_s` and `ps`:

- This branch right to left, GPUI Kit left to right: everything mirrors as
  this page describes. `MessageScroller` is a `list` whose rows carry the
  list's horizontal padding (`pl`, `pr`); its rows, their insets and their
  text mirror, and an English message keeps reading left to right. The
  logical box has its border and padding on the right.
- Both right to left: mirrored twice. The logical box's border is back on
  the left, and Persian messages align left: GPUI Kit's root sets
  `TextAlign::Right` on the window in a right-to-left interface, which this
  branch reads as the end of the layout, the left.
- This branch left to right, GPUI Kit right to left: GPUI Kit's model alone.
  Its logical parts flip, the rows (physical `px`, `pl`) do not, and every
  paragraph, English too, aligns right.

So an application on GPUI Kit sets GPUI Kit's direction left to right
(`gpui_base::LayoutDirection::Ltr.set_global(cx)`) and this branch's right
to left, or the reverse. Bisim's app does the first (decided 2026-11-30):
this branch owns direction, so app code is written left to right and
mirrors as a whole, paragraphs keep their own direction and start on their
own side as on the web (`TextStart::Paragraph`), and
GPUI Kit's direction is forced left to right after `gpui_kit::init` on every
machine, a Persian Windows included. The cost is GPUI Kit's own
direction-aware parts: its positioner, arrow keys and chevrons stay left to
right and are handled in the app where they show.

### GPUI Kit's parts under this branch's direction

What follows is GPUI Kit 0.11.0 as published. Bisim's app now uses Bisim's
GPUI Kit fork (`../gpui-kit`, branch `bisim`, its `BISIM.md`), which
patches the textarea (each row shaped with its paragraph's direction, a
selection in pieces, arrow keys by paragraph, tabs widened on screen) and
the scrollbar's side.

Observed on 2026-11-30 in the scratch application above (a right-to-left
window, GPUI Kit left to right), with real mouse and keyboard input sent
through Win32 `SendInput`:

- **Textarea** (the composer). GPUI Kit does not use `WrappedLine`: it wraps
  a paragraph itself (`input/editor/display_map/text_wrapper.rs`), shapes
  each visual row with `shape_line` as a line of its own
  (`input/base/element.rs`, `layout_lines`) and places the rows itself, each
  aligned by its paragraph's first strong character
  (`LineLayout::start_align`). The caret, a click, a drag, Up and Down go
  through the row's `ShapedLine` (`x_for_index`, `closest_index_for_x`,
  `index_for_x`), which this branch's shadows make bidi-aware, so within a
  row they are right. Home and End go to the paragraph's start and end
  (GPUI Kit's choice for a textarea), on the right and the left of a
  Persian paragraph. All of this was seen both with the textarea's text
  direction automatic, as the app has it, and forced right to left; typing
  inserts where the caret is drawn. Three things are not right:
  - A row's base direction is its own. Each row is shaped alone and
    `TextDirection::Auto` takes the row's first strong character, so a
    continuation row of a Persian paragraph that starts with a Latin word
    ("Bisim desktop ...") is laid out left to right, its words in the wrong
    order. The shaper sees only the row, so this branch cannot give it its
    paragraph's base. A `.text_direction(..)` around the textarea reaches
    every row (through `Window::with_text_style`) and puts them right, but it
    is one base for the whole textarea: an English paragraph in a composer
    forced right to left gets its end punctuation on the left.
  - A selection is painted as one rectangle per row, from the caret position
    of its start to that of its end. In a row that mixes directions the
    selected characters can lie apart, and other characters are highlighted.
  - Left and Right follow GPUI Kit's direction (`arrows_mirrored`), now
    always left to right: in a Persian paragraph Left moves the caret right.
- **Context menu** (`ContextMenu`, GPUI's `anchored` at the pointer): opens
  to the left of the pointer, its items mirrored. A **submenu** opens on the
  left either way: GPUI Kit opens it on the right when there is room (an
  `anchored` element whose child is placed with `left(..)`, which mirrors to
  the left) and on the left when there is not. Its chevron still points
  right, and the key that enters it is the one for the side GPUI Kit chose:
  Right for a submenu the mirroring drew on the left (a dropdown's, seen),
  Left for one GPUI Kit put there itself (a context menu by the window's
  right edge, seen).
- **Popover and dropdown menu** (GPUI Kit's `Popup` and `Positioner`, not
  `anchored`): their content mirrors, but they open from the trigger's left
  edge, growing right, since GPUI Kit places them by its own direction.
  Given the corner by this branch's direction
  (`Popover::anchor(Anchor::TopRight)`,
  `dropdown_menu_with_anchor(Anchor::TopRight, ..)` in a right-to-left
  window) they open from the trigger's right edge, growing left.
- **Scrolling.** The wheel scrolls a mirrored `list` and `MessageScroller`
  as it does a left-to-right one. The scrollbar stays on the right: GPUI
  Kit's `Scrollbar` places itself by its `ScrollbarPlacement` (right unless
  told otherwise), not by a direction, and `MessageScroller` takes no
  placement from its caller.

Not opened: tooltips, `Select`, date pickers, sheets and notifications.

## Glass

An element's background can show what is painted behind it, blurred,
saturated, brightened or darkened, kept below a lightness, bent outward near its rounded edge, and
lit by a one pixel rim brighter where the edge faces the light (from the
top and the start side: the right in a right-to-left layout). The element's
own background is the tint over it, and the material fades with the
element's opacity. As with CSS `backdrop-filter`, "behind" means paint
order: everything painted before the element, and nothing after it.

```rust
use gpui::{Glass, GlassStyled as _};

div()
    .rounded(px(12.))
    .backdrop_blur(px(18.))        // the Gaussian's standard deviation, as CSS takes it
    .backdrop_saturation(1.8)      // chroma scaled in Oklab, hues kept
    .backdrop_brightness(0.8)      // Oklab lightness, chroma kept: deepens, never greys
    .backdrop_max_lightness(0.4)   // nothing lighter than this: white reads as dark
    .glass_refraction(0.3)         // 0 flat (frosted), 1 strong bending at the edge
    .glass_rim(0.5)                // the lit rim
    .bg(hsla(0., 0., 0.1, 0.3))    // the tint, over the material
    .hover(|s| s.backdrop_blur(px(24.))); // each part refines on its own

div().glass(Glass::regular());     // or Glass::clear() for small controls
```

GPUI Kit's `popover_style` (`gpui-kit/crates/component/src/styled.rs`), the
surface every Kit popup shares, can take it the same way: `GlassStyled` is
implemented for every `Styled`, so `self.bg(..).backdrop_blur(..)` works
there once `gpui::GlassStyled` is in scope.

Zed has no backdrop filter. Its closest work, the closed drafts #63773 to
#63780 (effect layers: an element drawn into its own texture with filters,
including `backdrop_blur`), adds batch kinds to every renderer, was never
run on Windows, and depends on unrelated stacked work, so it was not
ported. gpui-fast has none either (only Windows 11's acrylic behind a
whole window, `fast::backdrop`).

### The backdrop area

(2026-12-10.) A glass reads past its own bounds by three standard
deviations, so a header just under an app's own title bar picked up the
bar's colours: in Bisim's Persian layout the chat's glass header showed a
lime glow under the title bar's mark and its New pill. CSS's
`backdrop-filter` reads only inside the element's own box. An element
marked with `glass_backdrop_area()` (Bisim's app marks its content under
the title bar) bounds what a glass painted wholly inside it reads: the
capture's region is cut at the area's edge, and the blur mirrors there as
it does at the window's edge. A glass that reaches out of the area, a menu
over the title bar, reads as any other.

```rust
v_flex()
    .child(title_bar)
    .child(div().flex_1().glass_backdrop_area().child(content))
```

The marked element notes its bounds, snapped as its background is, as it
paints (in `bisim::glass::capture`, `Style::paint`'s hook, before its
children paint), one area a window, kept until the next one is painted:
a view replayed without painting keeps it, and a glass painted after it in
the same frame (its children, a popup) reads it. It costs a comparison of
rectangles a glass. Test: `bisim::tests::glass`'s
`a_glass_inside_the_backdrop_area_reads_nothing_past_it` and the
renderer's `glass_under_a_title_bar_reads_nothing_of_it`. Gaps: the
renderer aligns a capture's origin down to its shrink factor (8 device
pixels at the app's blurs), so an area whose top or start is not on that
grid lets up to 7 pixels past it in (Bisim's 32 px title bar is on it at
100, 125, 150 and 175 %); a window has one area, the last painted.

### How it is drawn

`Style::paint` paints two polychrome sprites whose texture ids lie in a
range no atlas allocates (`GLASS_TEXTURE_BASE`, `0xF800_0000`), the way
scroll layer tiles and rounded clips travel: a *capture* before the
element's drop shadows, whose bounds are the region the glass reads (its
bounds grown by three standard deviations, the bending and two pixels,
within its content mask, and within the window's backdrop area when the
glass lies wholly inside it, below), and a *composite* after them: the element's
bounds, mask and radii, with the material in the sprite's tile fields. The
bounds tree orders the capture past everything painted before it over that
region and before everything painted after it there, so drawing the scene
in order reads the right backdrop. Being plain sprites, both come through
what the scene does to primitives (views replayed, layers translating and
clipping them, rounded clips moving them into a scene of their own)
unchanged. Only Windows paints them; elsewhere glass is its tint alone.

On Direct3D 11 (`gpui_windows::bisim::glass`) a capture copies its region
out of the render target bound at that moment, through an sRGB view so it
is filtered in linear light; shrinks it by halves with the dual Kawase
downsample until the Gaussian left is two to four texels wide (the region
is aligned to that factor in the target's pixels, so still content under a
moving glass, or moving content under a still one, is filtered the same way
on every frame); blurs that level along each axis in half floats, mirroring
at the region's edge (no dark fringe at the window's edge); and saturates
it and scales its lightness there, in Oklab, a few texels for each pixel
drawn. The composite magnifies it with a cubic B-spline, bends it near the
edge (red a little more than blue), encodes it to sRGB, lights the rim and
a soft sheen inside the lit edge, dithers it against banding, and
replaces what is under its rounded bounds and rounded clips by its coverage
with dual source blending, so the element's own shadow, painted between the
two, does not show through it. The shaders are compiled at run time from
`glass.hlsl` and the rounded clip coverage at the head of the renderer's
own generated source, on a thread of their own as soon as a renderer is
made (about a tenth of a second, once per process, in every app on this
fork, which also loads `d3dcompiler_47.dll` in release builds now); a
compile failure is logged and glass is drawn as its tint.

### What else had to change, and the fallbacks

Each of these assumed that a pixel depends only on what covers it.

- **The opaque pre-pass** (`fast::frame`) draws every opaque rectangle
  before any batch, so one painted over a glass would already be in its
  backdrop. With glass in a scene the pre-pass draws only the quads below
  the first glass (by draw order, a rounded clip group holding one
  included) and the globals tell the quad pass to draw the opaque
  rectangles past them, as rounded clip content and layer tiles already do.
  Test: `an_opaque_rectangle_painted_after_glass_stays_out_of_it`.
- **Overdraw culling** (`fast::occlusion`, software adapters) takes its
  occluders only from below the first glass, so a rectangle above a glass
  culls nothing the glass reads. `fast::opaque_tiles` only feeds it, and
  glass sprites are never occluders (a capture has opacity 0, a composite's
  texture is unknown to the atlas). Test:
  `overdraw_culling_keeps_what_glass_reads`.
- **Partial redraw** (`fast::partial`, software adapters): when the damage
  or the scroll copy touches a glass's region, the whole region is damage,
  drawn again in paint order before the glass reads it, and so on until no
  more glass is reached; too much damage draws the frame whole, as before.
  A capture whose region misses the damage rectangle being drawn is
  skipped. Tests: `partial_redraw_with_glass_equals_whole_drawing` (byte for
  byte against drawing whole, with content changing near two glass bars
  and scrolling under them) and the cases of `widen`.
- **Scroll layers** (`fast::layers`): glass over a layer reads its
  composited tiles like any content (test:
  `glass_over_layer_tiles_equals_glass_over_direct_drawing`). Glass inside
  a layer's content keeps the container off its layer from the next frame
  on, as an anchored element does
  (`fast::layers::invalidate::note_uncarried`), so it is drawn on today's
  path. On the one frame it is painted into tiles (the promotion, and a
  retry 8 to 256 frames later, both only while scrolling) the glass reads
  that tile alone: the layer's baked background and the content in the
  tile. Test: `glass_inside_a_scroll_layer_keeps_the_container_off_its_layer`.
  So a glass hover toolbar inside a message list keeps the list off its
  layer while it shows.
- **Retained scenes and views**: nothing to do. The sprites are replayed
  like any other, and a GPU draws the frame whole every time one is drawn,
  so a still header reads the messages scrolling under it on every frame.
- **Composition surfaces** (`fast::composition`): a glass on an overlay
  surface reads that surface only, the target bound; what other surfaces
  (a web view) show under it is not in its blur. The blending keeps the
  target's alpha (premultiplied), so translucent targets stay right.
- **Rounded clips**: the composite is clipped by the clip stack as every
  fragment is, and the region by the content mask, so it never reads past
  the clip. Test: `glass_inside_a_rounded_clip_is_clipped_by_it`, an element
  tree painted by GPUI at the window's scale factor and drawn by the
  renderer.
- **Device recovery, resize, scale factor**: the glass objects are made
  again for a new device (test: `glass_follows_a_new_device`); nothing is
  the window's size, and regions and parameters come from each frame's
  device pixels.
- **Tint only**: on platforms other than Windows; while a graphics debugger
  captures the frame (upstream's labelled loop skips glass sprites); on a
  target that is not 8-bit RGBA or BGRA; when the shaders fail to compile.
- **Software adapters** (WARP) draw glass with a cheaper composite:
  bilinear magnification, no red and blue split.
- **`Window::paint_layer`** (a scene layer, whose primitives share one draw
  order and are drawn kind by kind): glass painted inside one is not
  handled; its capture may come after what the layer paints after it. Only
  text lines and gpui-fast's own layer replay paint inside one today.

Covered by a rule but no test of their own: composition surfaces, retained
views (beyond the sprites coming through `Scene::insert_primitive` as any
sprite does), resize and the scale factor. On the real renderer, a window
scrolled by the wheel came out pixel for pixel the same with scroll layers,
without them, and with partial redraw and overdraw culling forced on
(`GPUI_SCROLL_LAYERS=0 GPUI_PARTIAL_REDRAW=1 GPUI_OVERDRAW_CULLING=1`).
The bending's own test is `refraction_bends_the_backdrop_near_the_edge_only`;
at the blurs the example uses the bending is subtle, and shows most on
clear glass (`Glass::clear`) over sharp content.

### Cost

Measured on the machine this was written on: Intel Core i9-12900K, NVIDIA
GeForce RTX 3080 Ti (the adapter the app runs on; the machine also has an
Intel UHD 770), a 140 Hz display, Windows 10 19045.

- `glass_cost` (`cargo test --release -p gpui_windows --lib glass_cost --
  --ignored --nocapture`): a 1440 by 900 frame of content under a full
  width glass header and a glass message box (`Glass::regular`), drawn
  whole. GPU time (timestamp queries): about 0.07 to 0.1 ms a frame with
  glass, against 0.015 to 0.04 ms with tints alone. On WARP (the CPU
  rasterizing, all 24 threads): about 4.5 ms against 0.6 ms. On the
  machine's integrated Intel UHD Graphics 770 (the benchmark also runs on
  every hardware adapter): 0.5 to 0.85 ms with glass against about 0.47 ms
  with tints alone, the timings noisier there. The lightness ceiling costs
  nothing measurable.
- `bisim_glass` scrolling by itself at 1200 px/s (`BISIM_GLASS_AUTOSCROLL`,
  its window 980 by 760): every frame at the display's 7.14 ms with glass
  and without, p99 about 10 ms in both, with the pointer over the header
  (the list on its scroll layer) and over the list (its hover toolbar of
  glass keeping the list off its layer); the process used 12 to 16 % of one
  core with glass and 12 to 17 % without (the same within the noise), and
  3 to 7 MB more memory with glass. Before the shaders were compiled ahead,
  the first frame with glass waited about 150 ms for them.

Nothing is cached between frames: every frame drawn reads and blurs the
backdrop again. What would keep it cheaper where it matters (software
adapters, large bars): caching the blurred backdrop while nothing under a
glass changes (partial redraw's damage already says when), a larger shrink
factor or less blur on large bars, or glass on floating surfaces only. An
app may also turn glass off on a software adapter
(`Window::gpu_specs().is_software_emulated`).

### Known gaps of glass

- Glass does not adapt to the content under it as iOS's does. What stands
  in for it is `max_lightness`: the backdrop's Oklab lightness is left alone
  up to 0.6 of the ceiling and brought towards the ceiling past it, along an
  exponential that meets the straight part with the same slope, so dark
  glass under light text stays dark over a white picture while colours keep
  their chroma (test: `a_lightness_ceiling_darkens_white_and_leaves_dark_alone`).
  Without it, dark glass over white turns mid grey and faint text on it
  cannot be read. Light glass has no floor yet.
- While an element fades (opacity below 1) its own drop shadow shows
  through the material in proportion.
- Glass reads what this window paints, never the desktop behind it (that
  is `WindowBackgroundAppearance::Blurred`).
- No glass on a transformed (rotated, scaled) element: sprites have no
  transformation.
- The light's direction is fixed: from the top and the start side, 30
  degrees from straight up.

## Run sizes

A text run can be drawn in a size of its own inside a line, as the web draws
a span with `font-size: 0.85em`: Bisim's messages show inline code at 0.85 of
the text and the "(edited)" mark at 0.67, inside wrapped paragraphs that mix
Persian and Latin. GPUI lays a line out at one size, so this is new.

```rust
use gpui::{TextRun, font};

let code = TextRun {
    len: "cargo run".len(),
    font: font("Consolas").size_adjust(0.85), // 0.85 of the text's size
    color,
    background_color: Some(code_background),
    underline: None,
    strikethrough: None,
};
let edited = TextRun {
    font: font("Inter").size_adjust(0.67),
    ..
};
StyledText::new(text).with_runs(vec![before, code, after, edited]);
```

`Font::size_adjust(scale)` is the whole API. Weight, style, features and
fallbacks stay on the font; a scale of 1 gives the font back unchanged, and
sizing a sized font multiplies the scales. It works wherever a `TextRun` or
a font goes: `StyledText`, `InteractiveText`, `shape_line`, `shape_text`,
`TextStyle::font_family`, `with_font_family_overrides`.

What it does:

- The run's glyphs are laid out and drawn at `scale` times the size of the
  line, and so are the glyphs of any fallback font its text is drawn in
  (Persian inside a sized Latin run comes from Vazirmatn or Segoe UI, at
  the run's size).
- They sit on the line's baseline. The line keeps the ascent and descent of
  its text at its own size, so a smaller run, even the first, does not move
  the baseline or change the line. A larger run raises them, and a text
  element with a relative line height (`relative(1.375)`) grows it to the
  largest run's, as CSS takes a unitless `line-height` for each inline box.
  An absolute line height stays, as in CSS.
- Wrapping, caret stops, hit testing, `x_ranges_for_range` (selections) and
  decorations follow the glyphs where they are laid out, in either
  direction: they are computed from glyph positions, which DirectWrite gives
  for the run's size.

### How it works

Nothing on a run can carry a size: GPUI Kit and apps build `TextRun`, `Font`,
`LineLayout`, `ShapedRun` and `ShapedGlyph` with exhaustive struct literals,
so a field on any of them would break them. The size therefore travels in
the font's identity (`bisim::run_size`):

- `size_adjust` gives the font a family that stands for its family at the
  scale (`"Consolas ×0.85"`, kept in a registry), so a sized font is a font of
  its own to every cache keyed by fonts or font runs.
- That family resolves to a *sized* font id, which stands for a face at a
  scale (ids from 2^30, below 2^32, as `fast::glyphs` packs a font id into
  half a `u64`).
- `TextSystem::new` puts `SizedFonts` between the text system and the
  platform. It answers for a sized id as for its face scaled: metrics,
  advances, bounds, and glyphs rasterized at the scaled size. So
  `paint_glyph(run.font_id, layout.font_size)` draws a glyph at its own size
  with no hook in painting, and the platform never sees a sized id outside
  `layout_line`.
- A platform that can size a range of a line (`bisim_sizes_runs`) gets the
  sized ids in `layout_line` and resolves them itself
  (`gpui::bisim_sized_face`). DirectWrite does: one `IDWriteTextLayout`
  sizes each range, and the line's metrics are read with the first run at
  the line's size, before the ranges are sized (upstream reads them from the
  first run's format). The runs it returns are given, glyph by glyph, the
  sized id of their face at the scale of the run their text is in, so a
  fallback face in a sized run is drawn at its size too.
- Any other platform gets the faces alone and lays the line out at one
  size, as upstream: on macOS, Linux and the web a sized run takes the size
  of the text around it.

### Known gaps of run sizes

- Only Windows (DirectWrite) lays a run out in its own size. CoreText and
  cosmic-text could (both size ranges of a line), but neither was written.
- A text element's rows are all one height: a run sized up grows every row
  of its paragraph, where CSS grows only the row it is on.
- GPUI Kit's textarea measures its own rows, so a sized run there would not
  grow them; Bisim's message box has no sized runs.
- A sized family whose family is not installed falls back to the fallback
  stack at the line's size.
- A decoration (underline, strikethrough, background) keeps the line's
  position and height, not the run's own: a background covers the whole line
  height, as GPUI paints it for every run.

## Letter spacing

A font can set its characters further apart or closer together, as CSS
draws `letter-spacing: <em>em`: Bisim's web app draws its headings with
Tailwind's `tracking-tight` (-0.025em) and some inputs and labels with
`tracking-wide` (0.025em) or `tracking-widest` (0.1em). GPUI has no letter
spacing, so the native app's sign-in heading, "Log in or sign up" in Inter
Black at 42 px, drew 338 px of ink against the web's 321.

```rust
use gpui::font;

// An element's text, and the text of what it holds, as CSS inherits it:
div().font_family(font("Inter").letter_spacing(-0.025).family)
// Or a run of its own:
TextRun { font: font("Consolas").letter_spacing(0.1), .. }
```

`Font::letter_spacing(em)` is the whole API. Like a run's size, it works
wherever a font goes: `StyledText`, `InteractiveText`, `shape_line`,
`shape_text`, `TextStyle::font_family`, an input's `.font_family(..)`.
Spacing a spaced font replaces its spacing, as CSS does; `0` gives the
font back without one; it composes with `Font::size_adjust` in either order
(an em is then the run's own size).

What it does, each point measured in Chrome 158 (headless, the app's own
font files) and drawn the same way here:

- Each character's spacing is added after it, the line's last character
  included: a line of `n` characters grows by `n` gaps. "Log in or sign
  up" in Inter Black at 42 px is 340.81 px wide without it and 322.95 with
  it in Chrome, its 17 characters 1.05 px closer each; DirectWrite gives
  340.80 and 322.95.
- The gap stands on the right of its glyphs in a right-to-left run too: in
  Chrome the leftmost glyph of a Hebrew or Persian line stays where it was
  and the first character's gap is at the line's right end. (CSS says
  "after" without saying which side; Chrome's widened advance is drawn
  this way.)
- One gap per grapheme cluster (a mark or a joiner adds none), none for a
  character that takes no room (a bidi control, ZWNJ, ZWJ).
- None for a letter of a cursive script (Arabic and so Persian, Syriac,
  N'Ko, Mandaic, Mongolian, Phags-pa, Hanifi Rohingya, the scripts CSS Text
  names), whose letters must stay joined, nor for a digit or a punctuation
  mark inside a run of one; a space there keeps its gap. In "سلام دنیا"
  only the space moves; in "ب.ب" and "ب1ب" nothing does; in "بAب" the A
  does; an "@" or a digit after Persian text takes no gap either, even
  at the start of an isolated name (`\u{2068}@Banana\u{2069}`).
- Ligatures and contextual alternates (`liga`, `clig`, `calt`) are off in
  spaced text unless the font's features set them, as Chrome turns them
  off (measured with Calibri's "ffi" and Inter's "->"): here Inter's "->"
  stays a hyphen and a greater-than sign.

### How it works

The spacing travels in the font's identity, as a run's size does
(`bisim::run_size`, whose registry now keeps both): `letter_spacing` names
a family that stands for the family at a scale and a spacing
(`"Inter ↔-0.025em"`, `"Consolas ×0.85 ↔0.1em"`), which resolves to a font id
of its own. So the line layout cache, recent shapes, numbers and a text
measurement's `shapes_as` tell spacings apart unchanged. The face is
resolved with the ligature features off (a font id of its own on every
platform, whose font cache is keyed by the whole `Font`).

The platform never sees the spacing. `SizedFonts::layout_line` hands it
the runs with ids that carry none (the face, or the face at its scale) and
then spaces what it returns (`bisim::letter_spacing::space`): each spaced
grapheme's gap is given to the glyph cluster it is drawn in, the glyphs
are walked left to right by x, each cluster moved by the gaps of the
clusters left of it, and the line's width grown by all of them. Glyphs
only move, so wrapping, caret stops, hit testing, `x_ranges_for_range`,
decorations, the reordering of right-to-left text (which keeps each
cluster's advance as the distance to the next glyph) and HarfBuzz's
placing of Persian runs on Windows (done inside the platform, before) all
follow, on every platform. The runs it returns carry the ids without the
spacing, so painting and the glyph atlas see the faces they always did.
`advance` of a spaced id adds the gap to each glyph's advance, as CSS
counts it in a character's advance, so `LineWrapper` (truncation) measures
spaced text as it is laid out.

Seen in Bisim's native app at 100 %, in a 1264 x 792 window beside
bisim.gg in Chrome at the same size: the sign-in heading's ink runs from
x 414 to 734 (321 px) in both, where it ran to 751 (338 px) unspaced. In
its code inputs (GPUI Kit's `Input`) typed text is as wide as Chrome draws
it (a backup code in Inter at 15 px with 0.025em: 96 px of ink in both; an
invite code in Consolas with 0.1em: 86 px in both), and a character typed
with the caret moved into the middle lands there.

### Known gaps of letter spacing

- Ems only: a spacing in pixels (`letter-spacing: 1px`) has no API.
- It rides in the font's family, so a `font_family` set on an element
  inside a spaced one replaces it, where CSS keeps `letter-spacing` as a
  property of its own: the inner element spaces its own family again.
- `advance` adds the gap to every glyph of a spaced font, a cursive letter's
  too, which shaping does not: `LineWrapper` (truncation with an ellipsis)
  over spaced Persian measures it wider than it is.
- Persian inside spaced text keeps its ligatures here: HarfBuzz places a
  right-to-left run on Windows (`gpui_windows::bisim::shape`) with its
  own default features. Chrome shapes it otherwise in spaced text (in
  Vazirmatn "پیام" comes out 0.7 px narrower than in plain), most likely
  with its ligatures off as for Latin; not looked into further.
  Bisim spaces Persian nowhere (the web's tracking is `ltr:` only).
- Which characters are cursive is read from their Unicode blocks, less the
  punctuation in Arabic's that has no script of its own, not from the
  Unicode script property; a character with no script of its own takes the
  script of the text before it (after it at the start), as a shaper
  splits script runs.
- GPUI's own number shaping (`fast::number_shaping`) does not take a
  spaced line: it compares the runs it gets back with the id it asked for,
  which differ, and leaves the line to the platform, which spaces it.

## Chips

(2026-12-10.) The web draws a mention on a rounded box padded at its sides
(`.mention`: `border-radius: 3px; padding: 0 2px`), inline code on another
(Tailwind's `rounded px-1 py-0.5`: 4 px corners, 4 px at the sides, 2 px
above and below) and a time on an inline block (`inline-block rounded px-1
py-px`). A text run's background in GPUI is a square band from glyph to
glyph over the whole line height, so the native app drew each chip square,
as tall as the line and tight to its letters, and the text after inline
code stood 8 px nearer it than the web's.

```rust
use gpui::{TextChip, font, px};

let code = TextChip {
    background: inset,
    corner_radius: px(4.),
    padding_x: px(4.),
    padding_y: px(2.),
    ..TextChip::default()
};
TextRun { font: font("Consolas").size_adjust(0.85).chip(code), background_color: None, .. }
```

`Font::chip(TextChip)` is the API. `TextChip` holds the box's colour
(`background`), `corner_radius`, `padding_x` (at each end, laid out: the
text after it moves, as CSS `padding-inline`), `padding_start` (additional
space on the paragraph's start side only, including a wrapped row's first
cluster, for the edited mark's 6 px gap), `padding_y` (above and
below, painted only: the line keeps its height, as CSS paints an inline
box's block padding), `inline_block` (the box stands on the run's line box,
the line height at its scale, rather than its content area, and takes no
row break, as CSS draws an `inline-block`), `nowrap` (no row break inside
it, `white-space: nowrap`) and `content_font` (the face whose ascent and
descent give the box its height, the run's own when `None`). Like a size
and a spacing, the chip works wherever a font goes and composes with both
in either order; another chip replaces it.

What it does:

- **A chip is a stretch of text**, however many runs cut it: a selection
  or a search mark inside it (run backgrounds of their own) keeps it one
  box. A new chip begins where an isolate opens right after another closes,
  so two mentions back to back (each in its own isolate, as Bisim writes
  them) are two boxes.
- **Its padding is laid out**: on its left a blank glyph of its own (the
  face's space, which draws nothing) with the byte index of the chip's
  leftmost glyph, on its right a gap after its rightmost glyph. Each
  belongs to the cluster beside it, so it wraps with it: a row that begins
  with a chip begins with its padding, and its box is flush with the rows
  above and below, as CSS lays it out; one that ends with a chip keeps the
  gap. A right-to-left chip has its padding outside its ends as well (on
  its left the padding of its last character, on its right the gap of its
  first). Caret stops, hit testing, `x_ranges_for_range`, wrapping and the
  reordering of right-to-left text all work from where glyphs stand, so
  they follow: a click in a padding names the character beside it, the
  caret before or after the chip stands outside its box, and a selection
  of its text takes the box's text.
- **Under a selection** (2026-12-10): a run background over a chip (a
  selection, a search mark) covers its text and leaves its side paddings
  to the chip, as Chrome paints a selection over an inline box with
  padding; over an inline block's text (a time) it is as tall as the
  block's own line box, not the row, as Chrome paints a selection inside
  an inline block. `paint_line_background` hands each background band to
  `bisim::chips::paint_band` with the line's `bisim::chips::cuts` (empty,
  and so upstream's single quad, on a line without chips). A chip with
  `backgrounds_cover_padding` is covered whole: a closed spoiler around a
  chip paints over its padding, as the web's spoiler paints its own
  background under the chip.
- **It is painted** first in `paint_line_background`, so a run background
  (a selection, a search mark, a spoiler) shows over it: a box from the
  chip's first glyph to its last, paddings included, rounded at the ends a
  padding stands at, square where a row break cuts it (as CSS slices an
  inline box), and with no padding at the sides, rounded at both. Its
  height is the content area of the chip's font (its ascent above the
  baseline, its descent below) and `padding_y` beyond, or for an inline
  block the line box (the line height at the run's scale, its half leading
  above the ascent) and `padding_y` beyond.

Seen in Bisim's native app at 100 %, 1264 x 792, beside the web in Chrome
at the same size, Persian and English, dark: inline code 77 px wide in
both ("cargo test"), its box 19 px tall; a time 25 px tall and as wide as
the web's (40.8 px for «۱۳:۳۰»); a mention 24 px tall in Persian (with
`content_font` Vazirmatn's, the web's first font there; Inter's content
area alone gave 18), where the web's is 23, measured again on 2026-12-10
(the app's Vazirmatn file against the web's), and 19 in English as the
web draws it, its padding 2 px at each end. A chip beginning a row is flush with the row's
start, in a left-to-right row and a right-to-left one; a selection dragged
across chips in either direction takes the same text as the web's, and
since 2026-12-10 leaves a chip's padding out as Chrome does (seen over a
time in a Persian window, beside the web's).

### How it works

The chip travels in the font's identity, as a run's size and spacing do
(`bisim::run_size`, whose registry keeps all three): `chip` names a family
that stands for the family with the chip's look (`"Inter ▢2"`), and
`SizedFonts::font_id` gives it an id of its own: that look on the run's
face at its scale (`chip_of`), with `CHIP_BIT` (1 << 29) set in it, so a
line is seen to hold a chip from its ids alone. The platform never sees a
chip: `SizedFonts::layout_line` lays the line out with the ids without one,
and every other method answers for the face at its scale.

`bisim::bidi::shape_line`, the one path every line is shaped through, ends
with `bisim::chips::lay_out`, once the line is in its final visual order:
it finds each chip's stretch from the runs, gives its glyphs the chip's id
(the padding on the left, and the rightmost glyph, ids that say so), puts
in the padding and moves every glyph right of it. The line layout cache
keeps the laid-out line. Wrapping drops the break opportunities inside a
chip kept whole, in upstream's `compute_wrap_boundaries` (a hook) and in
`bisim::bidi`'s logical rows. Painting walks the rows as
`paint_line_background` does (`bisim::chips::pieces`).

### Known gaps of chips

- Two chips of the same look next to each other with no isolate between
  them are one box: two inline code spans written back to back, or a chip
  without side padding beside one of the same look.
- A chip's text broken across rows by its own bidi order (a right-to-left
  word inside a left-to-right chip that is not in an isolate) is painted as
  one box per stretch it shows in, each square at its inner ends.
- `padding_y` is painted only and never grows the line, as CSS paints an
  inline box's; an inline block's taller box does not grow it either,
  where CSS would.
- The padding on the left is the face's space glyph; a face without one
  gets no side padding (its box is still drawn, rounded at both ends).
- `nowrap` and `inline_block` keep a chip on one row only while a row is
  wide enough for it: a chip wider than the row breaks inside, where CSS
  would let it overflow.
- The hit test of a line that does not reorder is upstream's glyph walk: a
  point in the right half of the chip's last character, nearer its left
  edge than the gap's end, names the boundary before it (the gap counts
  as the character's own width there).

## Smooth wheel scrolling

Upstream moves a scroll area by a notch's whole distance in the event that
brings it: Windows' three lines times the area's line height (72 px at
Bisim's rem of 15), in one frame. With
`cx.set_global(WheelScrolling::Smooth)` a notch moves 100 px and glides
there on Bisim Glide, Bisim's own motion model for the wheel
(`bisim::smooth_scroll`, `bisim::glide`, `bisim::frame_clock`); without it
nothing changes.

```rust
cx.set_global(gpui::WheelScrolling::Smooth);
// Optional, off by default: a fast spin moves farther per notch.
cx.set_global(gpui::WheelAcceleration::On);
```

**What a hand feels.**

- **The notch moves at once.** A glide starts already moving, not from
  rest, and the first frame after a notch shows a whole frame period of
  motion: 14.7 px of a 100 px notch at 60 Hz, 5.7 px at 144 Hz, whenever
  in the period the notch came. Then it eases out, and one notch is done
  166 ms after it came.
- **100 px a notch.** Windows' default of three lines moves 100 px,
  whatever the area's line height. With acceleration off, notches one way
  add up exactly: ten land on 1000 px, never a fraction off.
- **A quick spin carries smoothly.** A notch during a glide takes it on
  from its own speed and acceleration, so the speed never jumps from one
  notch to the next, and it lasts the time between notches plus 100 ms,
  so a steady spin does not stop between notches. A slow roll keeps its
  pace from one glide to the next.
- **A reversal stops at once.** A notch against a fast glide starts
  slowing it in the frame it comes, and the glide stands still within
  80 ms, without flying on to where it was going. A notch back soon after
  a single notch turns the glide back at once, in a single turn. A notch
  back within 20 ms of one forward is the wheel's own chatter, and is
  simply added.
- **Edges are reached softly.** A target never lies past where the
  content can go, and a fast glide that an edge cuts short eases into it
  over at least 280 ms (sooner only when the edge is too close to reach
  that slowly without passing it), arriving with no speed: nothing passes
  the edge or bounces back from it. In a `list` this holds where the rows
  between the glide and the edge were measured when the notch came; a
  fast glide toward an end the list has not measured yet stops at speed
  when the end turns up (see [Known gaps](#known-gaps)).
- **Frames land on the screen's refresh grid.** Each frame shows where the
  glide is when that frame reaches the screen, not when it is built, so
  the steps are even at 60, 144 or 240 Hz. On Windows the grid is the
  compositor's vblanks while a read of them makes sense, and otherwise now
  plus the display's refresh interval ([The frame clock](#the-frame-clock)).

Two globals set it, and an app may change either at any time.
`WheelScrolling` is `Instant` by default (upstream's jump) or `Smooth`
(Bisim Glide). A div's listener takes what a glide needs only as it is
painted while the app glides, so a window that painted a scroll div
without it watches `WheelScrolling` from then on and is drawn again
whenever the app changes it: the next notch after the app turns `Smooth`
on glides. A notch dispatched before that frame is drawn still moves at
once. `WheelAcceleration` is `Off` by default, or `On`, which
lets a fast spin move farther per notch ([Bisim Glide](#bisim-glide)).
Bisim's app sets `Smooth` and leaves acceleration off for now. The numbers
that tune the feel are listed under [What tunes it](#what-tunes-it).

**Distance.** A line is 100/3 px whatever the area's line height, so a
notch of Windows' default three lines moves 100 px (`LINE`). Windows sends
"one screen at a time" as about 4.29e9 lines (`PAGE_LINES` and up), which
upstream scrolls to the end; here a whole detent, 2^32 lines (`PAGE_NOTCH`:
the largest `u32` as an `f32`), moves 0.875 of the area (`PAGE`), so the
lines read last stay in view. A wheel with finer detents sends a share of
that, and moves that share of a page: four quarter detents move what one
whole detent does. The motion is
[Bisim Glide](#bisim-glide)'s.

**Lines per notch.** Windows says how many lines a notch scrolls (three by
default; the Control Panel's "Mouse" settings change it), and a notch glides
100/3 px a line. Upstream read the setting again only for a
`WM_SETTINGCHANGE` with a GET action, which Windows never sends; it sends
the SET action that made the change. `gpui_windows`' `bisim::wheel_settings`
matches the SET actions (`SPI_SETWHEELSCROLLLINES` 0x69,
`SPI_SETWHEELSCROLLCHARS` 0x6D) and not the GET ones, so a new setting
applies to the next notch, without a restart. This holds under `Instant`
too. Nothing in this branch reads the client area animation setting
(`SPI_SETCLIENTAREAANIMATION`, 0x1043): reduced motion is the app's to set
(`App::set_reduce_motion`).

**What glides.** A wheel notch (`ScrollDelta::Lines`) with no Ctrl, Alt or
platform key, over a div that scrolls (`overflow_*_scroll`), a
`uniform_list`, which scrolls through the div's listener, or a `list` (a
`ListState`, see [Lists](#lists-glide-too)). The div's listener
maps the delta onto the area's axes as upstream does, then hands it to
`div_wheel`, which takes the notch: the offset does not move in the event.
The notch goes to the area's glide with the range the content can go to,
in the glide's own coordinates, and the glide keeps its target in it, so a
fling eases into the end. A precise scroll (a touchpad's pixels, a
touchscreen) and a wheel with a modifier move at once as upstream has
them, and stop a glide of that area where it stands. Under reduced motion
(`App::reduce_motion`) a notch moves the smooth wheel's distance at once.
If the app sets the global back to `Instant`, or reduced motion on, a
glide under way lands on its target on the next frame, or as the next
notch over its area is dispatched (a list's stops where it stands, then
the notch moves it as upstream does). GPUI Kit's `ScrollBounce` takes the
wheel before the list or div it wraps, which then does not glide.

**Frames.** One glide per area, keyed by the address of its offset cell (a
list's by the address of its state), in the window's `WindowWheel`; the
window's glides step once a frame from one `Window::on_next_frame`
callback, which runs before the frame is drawn, so each step is drawn in
that frame. Never `request_animation_frame`, which marks the view that
holds the area as animating and keeps its scroll layer from compositing,
and never `refresh`, which draws everything again. The tick asks the frame
clock once when the frame will be on screen and the display's period
([The frame clock](#the-frame-clock)), and each glide is sampled there.
Each step writes the offset and sends what the div's wheel listener sends
for a scroll (the retained subtrees marked, `note_scrolled`, a
notification of the view), so a frame of a glide is a frame that only
scrolled. A step is taken only when it changes the device pixel the
content is drawn at (the offset times the scale, rounded half toward zero,
as scroll layers snap it); the last step goes whatever its size. The
offset written is the glide's own unrounded position, so a glide lands
exactly on its target. A div moves from an edge on its first step; a list
holds a step that would leave it within 1.5 px of the edge it leaves
(`LEAVE_EDGE_HOLD`), because its tail rules re-follow the end within a
pixel and would pull it back.

**Memory.** A glide that settles, or that an edge stops, leaves its
cadence and the wheel's rate for the next glide of its area
(`WindowWheel` keeps it by the area's key, with where the area stood),
for 400 ms after its last notch: a slow roll keeps its pace from one glide
to the next instead of starting over. It is used only while the area
still stands where the glide left it, and it is dropped when something
else wrote the offset, code moved the list, the area is gone, a precise
scroll or a wheel with a modifier came, or a glide landed at once
(reduced motion, `Instant`).

**Hover.** `fast::layers::hover_freeze` holds hover still for 100 ms after
a wheel event while the pointer stays where the event found it, so that the
rows a wheel moves under a still pointer are not rendered again for their
hover, nor start a hover animation that keeps the area off its scroll
layer. A glide moves rows for up to half a second after its last notch, so
`hover_freeze::frozen` also holds while a glide runs in the window
(`holds_hover`, a one-line hook), still only while the pointer has not
moved since the last wheel event. When the window's last glide settles with
hover held for it, the tick notes a wheel event that moved nothing
(`hover_freeze::note_wheel` with zero lines): hover stays held in the frame
the glide lands in, and the freeze's own timer draws the window again once,
110 ms later, where hover follows the pointer again, as after a notch. When
a wheel event of the last 100 ms or a swipe's fingers still hold it, their
own timer or lift does that instead. A pointer that moves hovers what is
under it at once, and from then on the rows the glide moves under it are
hovered as they pass. A glide that never ended would hold hover until the
pointer moves; every glide ends at its plan's end, and the tests check that
nothing is left once it does.

**A pointer moving during a glide.** Before a pointer move over a scroll
layer's content is dispatched, `fast::layers::input` paints the layer
again in a frame drawn at once if it was shown scrolled since it was
painted, so that the content's listeners see current bounds. Every step of
a glide composites the layer scrolled, so with the pointer moving over a
list's rows the list was painted again before every move, on every frame
of the glide (17 times in a glide of 4 notches), and a list's layer is not
demoted for its work. From the first frame in which a move had the list
painted again, `glide_bypasses` (a one-line hook in `policy::decide`) has
the policy draw the list's layer without its record, as after a jump, for
the rest of the glide: the rows are drawn where they are shown, nothing is
painted again for input, and the layer is not demoted. The next glide
starts on the layer again. A div's layer is left as it was: the policy
demotes it after a few such frames, as it does under `Instant` with the
same moves.

**A known cost.** Scroll layers credit another wheel listener's notify to a
scroll only when the container scrolled in that dispatch. A notch a glide
takes does not move the offset as it is dispatched, but the glide's steps
since the last notch did. So a listener that looks at the offset only as a
wheel event is dispatched, and notifies when it moved since it last looked,
makes the frame the notch lands in a change of content, which repaints the
layer. For one notch that moves a repaint rather than adding one: in the
test, 12 of 13 frames composite with that listener and without it, the one
repaint without it being a later frame (by the policy's code, a scroll
showing what the layer had not painted). A burst of notches demotes the
layer (four notches three frames apart: 3 of 18 frames composited, against
14 without the listener). A listener that also looks each time it is
prepainted does not pay this, as long as it is prepainted in each frame
the glide steps in: a step writes the offset before its frame is drawn, so
at the next notch the offset is the one it last saw, and it notifies
nothing (in the test, 12 of 13 and 14 of 18 frames composited, as without
a listener). GPUI Kit's scrollbar is such a listener: its prepaint takes
the offset into `last_scroll_offset`, and its wheel listener notifies only
when the offset differs from that (`crates/base/src/scrollbar.rs`). The
cost stays for a listener that looks only at dispatch.

**What ends a glide.** Anything else that writes the offset: the glide
compares the cell with what it last wrote before each step, so a
`ScrollHandle::set_offset`, `scroll_to_bottom`, a `uniform_list`'s
`scroll_to_item` (applied as it is prepainted), a scrollbar drag, or the
clamp after the content shrank wins, and the glide ends where that put the
content. This needs no hook in `ScrollHandle`, and relies on painting never
writing an offset back: the clamp in `clamp_scroll_position` changes
nothing in range, and the snapping of `fast::layers` and `uniform_list` is
never written to the cell. A glide also ends when its area is gone (the
cell dropped with its element state) or its window closes. An edge that
stops a step short (the content shrank) ends that axis.

**Upstream files.** The smooth wheel hooks seven, each with a line or two
that names `crate::bisim::...` by its full path (the detail is under
[Upstream files changed](#upstream-files-changed-and-why)):

- `crates/gpui/src/gpui.rs`: exports `WheelScrolling` and
  `WheelAcceleration`.
- `crates/gpui/src/window.rs`: the window's `bisim_wheel` field, which
  holds its glides, what settled glides leave for the next and the frame
  clock.
- `crates/gpui/src/elements/div.rs`: a div's wheel listener, and so a
  `uniform_list`'s, hands a notch to `div_wheel`, and `DivWheel::paint`
  takes what a step needs as the listener is painted.
- `crates/gpui/src/elements/list.rs`: a list's wheel listener hands a
  notch to `list_wheel`, and `ListWheel::paint` takes what a step needs;
  `StateInner::scroll` is `pub(crate)`, so each step goes through it; every
  `ListState` method that moves the list calls `list_jumped` first, and so
  does `List::prepaint` as it applies an autoscroll request.
- `crates/gpui/src/fast/layers/hover_freeze.rs`: hover stays held while a
  glide runs under a still pointer (`holds_hover`).
- `crates/gpui/src/fast/layers/policy.rs`: `last_decision` is no longer
  test only, so the trace can say what a scroll layer did in each frame,
  and `decide` draws a list's layer without its record while
  `glide_bypasses` says so.
- `crates/gpui_windows/src/system_settings.rs`: a new number of lines a
  notch scrolls is read when Windows announces it
  (`bisim::wheel_settings::changed`, the SET actions).

**Hooks.** `div.rs` has two: `DivWheel::paint` as the listener is painted,
and `div_wheel` in the listener. Without the global and with no glide in
the window `DivWheel::paint` returns nothing and `div_wheel` returns at
once, so upstream's path runs untouched. With it, `DivWheel::paint` takes
what a step needs (the scroll max, the retained subtrees, the scroll
container and the view) itself, rather than from the listener's own values,
so the hooks name no gpui-fast value and stand between upstream lines (see
[When merging](#when-merging-gpui-fast-or-zed)).

**Trace.** `BISIM_SCROLL_TRACE=1` (read once) logs at info level under the
target `bisim::wheel`: a line per notch (the area's key, lines, distance
after acceleration, the multiplier, the target, and the plan each axis
made: `push`, `carry`, `catch`, `brake` or `stop`, `held` where the target
did not move, `-` with no notch on the axis), a line per tick (ms since the
glide's first notch and since the last tick, the present time in ms since
the first notch and the period, so a present that repeats or skips a
period shows, the glide's value, the step, how far the area moved, the
offset after, and what the area's scroll layer did in the frame before:
`Composite`, `Repaint`, `Bypass` or `None`), and a line when a glide ends
(why: `settled`, `stopped`, `landed`, `written`, `jumped`, `gone`,
`unlaid`, `precise`, `modifier` or `instant`; when, its frames, the mean
and longest interval and how many were over 1.5 times the median, how far
it moved against its target, and how often each layer decision came).

### Lists glide too

A `list` keeps its position as a row and a distance into it
(`ListOffset`), which splices and measurements carry along with the
content, not as a number. So a list's glide keeps only what it has sent,
and at each frame steps the list from wherever it stands: rows prepended
during a glide (older history loaded) keep the row it shows still, and the
glide goes the rest of its way through them.

**Hooks.** `List::paint` takes a `ListWheel::paint` (the state and the view)
as it registers its wheel listener, and the listener hands the event to
`list_wheel` before upstream's own handling, returning when a glide took
the notch. Each step moves the list through upstream's own
`StateInner::scroll` (now `pub(crate)`), from where the list stands clamped
to its range (a bottom-aligned list at its end, or one `scroll_to_end` just
sent there, is resolved first), so a frame of a list's glide does what a
wheel event does upstream: the anchor set, following the tail stopped when
it scrolls up, the scroll handler run once, the scroll layer told
(`note_list_scrolled`) and the view notified. A notch toward the edge the
list stands at, with every row that way measured, starts no glide:
`list_wheel` leaves it to upstream's listener, which moves nothing but
runs the scroll handler, as it does upstream. Without the global and with
no glide in the window, `list_wheel` returns at once.

**Its range.** Rows a list has not measured count as 0 high. So the range
a notch's target is kept in is bounded only on a side where every row is
measured (the rows above the one at the top, or from it to the end): a
notch up into history the list has not drawn yet glides its whole
distance, the rows coming in measured as it goes. When a notch turns a
glide around, its old target is first brought within the room measured
the way it was going (`Glide::retarget`), so the notch back is not eaten by
a target the measured rows never reach. The wheel's chatter, a notch back
within 20 ms of the last (`Glide::chatters`), turns nothing around: it is
added to the target as it is anywhere else, the target kept. Where every row ahead is measured,
a step an edge cuts short ends the glide if its target lies past the edge;
a glide turned around that is still going the old way waits at the edge
instead. Otherwise a step cut short waits for the next frame's layout to
measure more rows, until there is no room ahead. Whether a step was cut
short is judged at the rounding of the farther of where the list stood and
where it went (its positions are f32).

**The tail.** A glide whose target the range kept at the end of a list
whose rows are all measured that way follows the end: content appended
during it (a message arriving) moves its target to the new end
(`Glide::retarget`, which keeps the glide's speed and cadence), so a list
that follows its tail and is glided back to it is still at its end, and
still following, when it lands.

**What ends a list's glide.** Code that moves the list: each of
`ListState::reset`, `scroll_by`, `scroll_to_end`, `set_follow_mode`,
`scroll_to`, `scroll_to_reveal_item`, `scrollbar_drag_started` and
`set_offset_from_scrollbar` calls `list_jumped` first, and so does
`List::prepaint` as it applies an autoscroll request (a focused row
revealed). `list_jumped` marks every glide of that state (a thread-local
list, `LIVE_LISTS`, read without borrowing the state), and the glide ends
before its next step, where the code put the list. On purpose, nothing
else ends it: `splice` and `splice_focusable` (rows added or removed),
`remeasure` and `remeasure_items`, and layout's own rewrite of the anchor
(following the tail, a row's height changing) keep it going, since the
list rewrites its anchor as it lays out and a glide that compared
positions would end on every prepend. It also ends when the state is
dropped, the window closes, or the list was never laid out.

### Bisim Glide

`bisim::glide` is Bisim's own motion model for the wheel. It is pure math
in model seconds, with no window, clock or element; `smooth_scroll` gives
it each notch (`Glide::notch`, with the notch's dispatch time, its distance
and the area's range) and samples it once a frame (`Glide::sample`, at the
frame's present time).

- **Plans.** Each axis follows one plan: a polynomial of the fifth degree
  in time, from where the glide stands (its position, speed and
  acceleration) to its target, where it arrives with no speed and no
  acceleration. A notch makes a new plan of one of four kinds. A push, from
  rest or nearly, starts at once at 1.5 times its distance over its
  duration and eases out: 200 ms for 100 px, growing as the cube root of
  the distance, 100 to 400 ms. A carry, while the wheel spins the same way,
  starts from the glide's own speed and acceleration, so the speed never
  steps, and lasts the mean of the last four gaps between notches plus
  100 ms, 140 to 220 ms. A catch, for a target behind the motion, makes one
  turn: its speed steps as the notch comes. A brake, for a notch against a
  fast glide, stops it within
  80 ms without turning, the target cut to where that brake reaches. A
  notch whose target the range moves behind the glide is a catch, not a
  brake.
- **Chatter, slow rolls, edges.** A notch back within 20 ms of a notch
  forward is the wheel's chatter: it is added, and brakes nothing. A slow
  roll's pace stretches its pushes up to 280 ms, and a carry into a target
  an edge cut lasts at least 280 ms, so a fling lands softly, unless it is
  too close to the edge to take that long without passing it.
- **Exact.** No plan passes its target, and none but a catch, in its one
  turn, moves away from it. Notches one way land exactly on the sum of
  their distances (N times 100 px with acceleration off): a plan is done
  once it stays within 0.25 px of its target, and is then exactly there.
- **Time.** `Glide::notch` and `Glide::sample` map the clock onto model
  time. The first sample sets it so that the first frame shows a whole
  frame period of motion (14.7 px at 60 Hz for a notch of 100 px), whenever
  in the period the notch came. When more notches came before that first
  frame (a main thread busy with input), it is set no earlier than the
  start of the last plan they made: the first frame shows the glide where
  that plan starts, or one period in when that is later, so no frame of it
  shows a time a plan made later then replaces, and every frame moves on.
  A notch takes effect when it came, never before the frame last shown;
  the cadence reads its dispatch time.
- **Memory.** A settled glide leaves its cadence and wheel rate
  (`Memory`) for 400 ms, so a slow roll keeps its pace from one glide to
  the next (see [Memory](#smooth-wheel-scrolling) above for when an area
  keeps it).
- **Acceleration** (`WheelRate`, `lead_bound`), only under
  `WheelAcceleration::On` and never for a notch that means a page: the
  wheel's rate in detents per second (a notch's lines over the lines a
  notch scrolls, read from Windows), leaking over 100 ms. From 28 to 64
  detents per second a notch's distance is multiplied by 1 up to 2.5, but
  a notch adds no more than its own distance while the target is 1.5 times
  the area's length ahead of the content.
- Every constant is named once at the top of `glide.rs`, with what it
  changes in the feel ([What tunes it](#what-tunes-it)).

### The frame clock

`bisim::frame_clock::pace` says when the frame being built will be on
screen (its present time) and the display's period, and a glide is sampled
at the present time, not at the time the frame is built: frames are built
a little early or late within a period, but shown on its vblanks, so a
glide sampled when its frames are built would step unevenly. On Windows the
vblanks come from the compositor (`DwmGetCompositionTimingInfo`: the time
of a vblank and the period, on the performance counter, mapped onto
`Instant` by reading both clocks together), read again every 250 ms, and
used only while they make sense: a period of 2 to 50 ms and a vblank
within a second of now. The present time is then the first vblank after
now; for the first frame after a pause of over two periods
(`PAUSE_PERIODS`), the first vblank 1.5 ms after now (`FIRST_FRAME_DRAW`).
Frames paced on the vblanks are built just after one, but the first after
a pause is drawn at once, anywhere in a period, and one started just
before a vblank is ready only after it: credited to it, the glide can
step a period too far on the next frame shown. In a measure at 140 Hz, 29
of 191 first frames were ready only after the vblank they were credited
to, and 8 of those glides showed a doubled step; with the margin 5 would
have been, and none that was ready in time would have been credited to
the next. Otherwise, and on other platforms, it is now plus the refresh
interval of the window's display (60 Hz when that is not known). A present
time never goes before the last one. In tests it is the executor's now
plus 1/60 s, with a period of 1/60 s. The clock is a field of the window's
`WindowWheel`; the Windows calls take the `windows` crate's features gpui
already has from the workspace, so no crate or feature was added.

### What tunes it

Each number is a constant named once, at the top of its file, with a line
on what it changes. The tests pin what these values give
(`tests/glide.rs`, `tests/glide_reference.txt`), so changing one shows
there, on purpose.

The feel, in `crates/gpui/src/bisim/glide.rs`:

| Constant | Value | What it changes |
|---|---|---|
| `T0` | 200 ms | how long one notch of `D0` glides from rest: longer is softer, shorter snappier |
| `D0` | 100 px | the notch `T0` is for: Windows' three lines |
| `P` | 1/3 | how much longer a farther notch glides (as its distance to this power), so a page glides longer, not only faster |
| `T_MIN`, `T_MAX` | 100, 400 ms | the shortest and the longest glide from rest |
| `B0` | 1.5 | how fast a push starts, in its distance over its duration: higher leaves the mark sooner |
| `PUSH_FRAC` | 0.25 | below this share of a push's own start speed a glide counts as nearly at rest, and a notch pushes it rather than carrying it on |
| `T_PLUS` | 100 ms | how much longer than the time between notches a carry lasts: more keeps a slow spin moving between notches, less lets it pause |
| `T_LO`, `T_HI` | 140, 220 ms | the shortest and the longest carry: how soon a fast spin may end, how long a slow one may coast |
| `T_SLOW` | 280 ms | the longest a slow roll's pace may stretch a push |
| `T_EDGE` | 280 ms | the shortest carry into a target an edge cut, unless the edge is too close to take that long without passing it: how softly a fling lands |
| `T_BRAKE` | 80 ms | the longest a notch against a fast glide takes to stop it |
| `B_MAX` | 4 | the fastest start a plan may take; a plan that starts at it only slows down |
| `DEBOUNCE` | 20 ms | a notch back sooner than this after the last one is the wheel's chatter: added, braking nothing |
| `GAP` | 400 ms | a pause longer than this ends a spin; also how long after its last notch a settled glide's memory lasts (`Memory::expired`) |
| `CADENCE` | 4 | how many of the last gaps between notches the pace is the mean of |
| `V_REST` | 1 px/s | slower than this a glide counts as still, and a notch back does not brake it |
| `SETTLE` | 0.25 px | how close to its target a plan must stay to be done; the last frame covers the rest |
| `EPS` | 0.01 px | targets closer than this are the same target |
| `TAU` | 100 ms | how fast the wheel's rate forgets earlier detents (acceleration only) |
| `R0`, `R1` | 28, 64 detents/s | the rate where acceleration starts, and where it reaches its most |
| `M_MAX` | 2.5 | the most acceleration multiplies a notch's distance by |
| `LEAD` | 1.5 | while the target is this many viewports ahead, acceleration adds nothing |

The distances and the edges, in `crates/gpui/src/bisim/smooth_scroll.rs`:

| Constant | Value | What it changes |
|---|---|---|
| `LINE` | 100/3 px | the distance of one wheel line, whatever the area's line height, so Windows' default three lines move 100 px |
| `PAGE` | 0.875 | the share of the area a notch moves when Windows is set to scroll one screen at a time: most of it, so the lines read last stay in view |
| `PAGE_LINES` | 1e6 | the lines at or past which a notch means a page (Windows sends about 4.29e9) |
| `PAGE_NOTCH` | 2^32 | the lines Windows sends for one whole detent set to scroll a page; a finer wheel's share of it moves that share of `PAGE` |
| `LINES_PER_NOTCH` | 3 | the lines a notch scrolls where the system's setting is not read (other platforms, tests) |
| `LEAVE_EDGE_HOLD` | 1.5 px | how far from the edge it leaves a list's step must go before it is taken |
| `AT_END` | 1 px | a list this close to its end is at it |
| `END_MOVED` | 0.5 px | how far a list's end must move for a glide bound for it to follow |

The clock, in `crates/gpui/src/bisim/frame_clock.rs`:

| Constant | Value | What it changes |
|---|---|---|
| `PIPELINE_FRAMES` | 1 | how many vblanks after it is built a frame is shown |
| `CLOCK_REREAD` | 250 ms | how often the compositor's vblanks are read again |
| `SHORTEST_PERIOD`, `LONGEST_PERIOD` | 2, 50 ms | the periods a read may give (500 to 20 Hz); any other is refused |
| `VBLANK_NEAR` | 1 s | how far from now a read's vblank may lie |
| `SIXTY_HZ` | 1/60 s | the period when the display's is not known, and in tests |
| `PAUSE_PERIODS` | 2 | how many periods may pass between two frames before the next is taken to come after a pause, drawn at once anywhere in a period |
| `FIRST_FRAME_DRAW` | 1.5 ms | how long the first frame after a pause is taken to need to reach the compositor: a vblank closer than this is left to the next frame |

The rest change nothing a hand can feel: `SCAN` (256 points) and
`BISECTIONS` (50 halvings) find where a plan ends, `INSTANT` (1e-9 s) is a
plan that takes no time, and in `smooth_scroll.rs` `SAME` (0.01 px: a
notch that would move a new glide less starts none) and `CUT` (1e-6 px:
how far short of its step a container may stop before an edge is taken to
have stopped it) are rounding slack.

## Performance monitor

Bisim's desktop app has a Performance monitor (in Developer Mode): a window
of its own showing which parts of the app use memory, processor and
graphics, live. The app reads what Windows says itself; what only GPUI
knows comes from `bisim::monitor`, exported as the module
`gpui::bisim_monitor`: each window's frames, its presents, the time each
part of the app takes in them, and the GPU's numbers, which
`gpui_windows`' renderer reports (`gpui_windows`' `bisim::monitor`, see
[The GPU](#the-gpu)). No crate was added, nor a Cargo feature: gpui's own
`profiler` feature, which needs `hdrhistogram`, is not used.

### What it keeps

- **On and off.** `set_enabled(true)` creates a recorder on the thread that
  calls it, the main thread, where windows draw; `set_enabled(false)` drops
  it at once. Everything below lives in it, so off nothing is kept. The
  state is per thread while on and off is per process, so tests that turn
  it on hold one lock.
- **A window's counters** (`counters`), which a window keeps whether the
  monitor is on or not: the phase laps gpui-fast takes every frame (build,
  prepaint, paint), the layout counters it counts every frame (views built
  and drawn from last frame, nodes created and carried over, measurements),
  the lines shaped, the layout nodes held, and two times kept only while
  the window times them: the layout solve with its measurements
  (`compute_layout_time`, also `layout_clock`) and the platform's shaping.
- **Frames** (`frames`): `frame_drawn`, a hook at the end of `Window::draw`,
  diffs the window's counters into a ring of its last 240 frames (`FRAMES`):
  build, prepaint, paint, the layout solve, shaping, the present that
  followed and the swap chain's present call in it, views built and
  reused, nodes created and reused, measurements and lines shaped. The
  first frame after the monitor turned on only starts the count. A counter
  smaller than at the last frame was reset (a test's
  `Window::reset_layout_stats`) and counts from zero.
- **Presents** (`presents`): a guard around `fast::composition::present`
  times each present on the clock, encoding the scene and handing it to the
  GPU, the swap chain's present call included, and keeps that call apart,
  raw (`Presents::call`, a `PresentCall`: its time on the clock and the main
  thread's cycles in it, summed), and gives both to the frame drawn before
  it (`Frame::present`, `Frame::present_call`); a present with no frame
  before it (an animation) counts on its own. The call is the one the
  window's renderer reports inside the present (`GpuReport::present_call`,
  handed over in the recorder from `publish_gpu` to the guard as it ends,
  its time held within the present's, its cycles as read): a present with
  no report, or a report that could not read the cycles, has none and is in
  `Presents::time` alone, and a report published outside a window's present
  is no present's (the guard clears it as it starts). Of the presents, it
  counts those the window's display can show (`Presents::shown`, since
  2026-12-10): a display shows at most one new frame a refresh, and of the
  presents between two refreshes only the last (gpui_windows presents with
  `Present(0, ..)`, a flip model swap chain, so a newer frame replaces one
  not yet shown). Where the refreshes fall is not known (the compositor's
  clock can be another display's, below), so the count does not depend on
  it (`ShownFrames`): each refresh that passes gives a present a frame to
  spend, up to two kept (`SHOWN_SLACK`), and a present counts for what it
  finds, a whole frame at most, at the refresh interval of the window's
  display as its last frame read it (`Window::refresh_interval`); with none
  read, each present counts whole. Presents once a refresh, early and late
  by up to half of one in turn, count one each (with half a refresh kept, a
  144 Hz window jittering 2 ms lost frames), presents faster count the
  refreshes that passed, and over any stretch the count is never more than
  its refreshes and 2. Whole frames, the part of one carried. It is what a
  display could show: a window covered or on no display counts the same.
  The monitor does not
  turn cycles into time: they count at the time stamp counter's rate, which
  the app measures; the call's time less its cycles at that rate is the
  main thread waiting for the GPU, the rest the runtime's and the driver's
  work (see [The GPU](#the-gpu)).
- **The timing switches.** The layout solve and shaping are timed only in a
  window whose `LayoutRetention::timed` and `LineShaping::shape_timed` are
  on. A window being updated cannot be reached from another window's
  update, and windows opened later must follow, so each window turns its
  own on as its frame ends while the monitor is on, and notes that the
  monitor did; its next frame is the first timed. Off, `PENDING_OFF` has each
  window it noted turn them off at its next frame, and only those: a window
  whose switches were on already (`Window::reset_layout_stats` turns them on
  for good) keeps them. Turned on again before a window drew, the monitor
  keeps its notes. `PENDING_OFF` clears once every window noted has turned
  its switches off or has closed.
- **Parts** (`part`, `parts`): `part(key, build)` wraps the element `build`
  returns in `Part`, a delegate that forwards every method of `Element` to
  it. While the monitor is on it times building
  the element (in `part` itself) and its layout request, prepaint and paint
  wherever they run, on a stack of the parts being timed: a part's own time
  is its time less the parts inside it and less the layout solve that ran
  inside it (the window's layout clock before and after), which count to
  themselves and to the layout. A part inside a part hands its time to the
  part around it without its layout solve, which the part around takes out
  from its own clock, so nothing is taken out twice. A window times its
  parts only while it times its layout solve (`LayoutRetention::timed`),
  which the monitor turns on as the window's first frame after it ends: that
  frame counts to no part, as it keeps no frame, since a layout solve inside
  a part could not be taken out of it (a resume after a pause, in a window
  whose timing went off meanwhile, included). The times add up per
  window and key since the monitor turned on; the app diffs them each
  second. Erased, as `.child()` and `.children()` erase what they are given,
  a part is not boxed as other elements are: boxed, it would be drawn in a
  draw of its own, and an element erased already inside it (an
  `AnyElement`, as `.children(menu)` hands over, or a part around one) in a
  second one, with a layout key and a dispatch node of its own. So
  `Part::into_any` erases the element as it would be alone and times it
  inside the element's own draw (`Timed`, which forwards every method of
  `ElementObject`); a parent that looks a child up by its type
  (`AnyElement::downcast_mut`) still finds the element. With the monitor
  off (and the part built while it was), `Part::into_any` is the element
  erased and nothing more, with no `Timed`: transparent by construction,
  and nothing allocated. `Part`'s own
  `Element` methods are what a delegate holding a part (GPUI Kit's
  `A11yDisabled`, say) draws it through.
- **GPU** (`publish_gpu`, `gpu`, `gpu_frames`): a renderer reports at each
  present (`GpuReport`: a frame read on the GPU if one was, and one read
  late, frames dropped since the last report, the swap chain's present
  call, the memory when it counted it, the adapter) under the address of the
  window's sprite atlas (`atlas_key`). The recorder adds the reports up per
  window: `gpu` gives the totals (frames read and dropped, the passes summed
  by kind) with the last memory (`None` until a report brings a count, so a
  window not counted since the monitor turned on reads as unknown, never as
  0) and adapter, and `gpu_frames` the last 240 frames read, each with its
  passes, the one read late before the one read with it, for the app to
  take percentiles from. Both find a window by its atlas. A report naming
  another adapter than the last (a lost device replaced on another) starts
  the frames read and the counts of frames read and dropped again, leaving
  out that report's drops (the old device's frames in flight), so the
  percentiles are never two adapters' at once; the passes keep adding up
  since the monitor turned on.
- **Frame memory** (`frame_memory`): what a window's frames hold, read
  from the window when asked, the monitor on or off, and kept nowhere: the
  app's element arena, its chunks whole (one arena for every window, so the
  same figure from each), and the room of the lists of the window's two
  scenes (paint operations and every kind of primitive), the one on screen
  and the one built next. What a primitive holds elsewhere (a path's
  points) and a scene's private bookkeeping are left out, so it is an
  estimate. A draw holding the arena reads as no arena: read it between
  frames.
- **Closed windows.** Nothing tells the monitor a window closed, so at the
  next frame any window draws, the frames, presents, parts, notes and GPU
  numbers of windows that are gone go.

### The GPU

`gpui_windows`' `bisim::monitor` times each frame a window's renderer draws
on the GPU, by kind of work, counts the GPU memory the renderer holds, and
reports both at each present, while the monitor is on.

- **Kinds** (`Kind`, `GpuPasses`). `fast::frame::draw_scene_masked` notes
  each batch's kind as the first line of its batch loop (`mark`): shapes
  (quads, shadows, paths), text (monochrome and subpixel sprites, which
  are glyphs and the monochrome icons that share their atlas, and
  underlines), pictures (other polychrome sprites, colour emoji included),
  scroll layers (a layer's tiles composited, and every batch drawn into a
  tile), and glass's three passes, which our glass code notes itself
  (`note`): capture (copying the backdrop out of the target), blur
  (shrinking and blurring it) and composite (drawing the material). The
  opaque pre-pass is noted as shapes by `bisim::glass::opaque_quads`, just
  before it draws. A scene drawn without the depth buffer and without a mask
  is a tile's; a rounded clip group's content is drawn without the depth
  buffer too, but with a mask, and is timed by its own kinds (or as scroll
  layers inside a tile). A glass batch and a rounded clip group's batch note
  nothing themselves: what they draw notes its kinds.
- **Clock readings.** The GPU's clock is read (a timestamp query ended)
  only where the kind changes, so the time between two readings is the
  kind's. A frame is one disjoint query around its timestamps, from its
  first note to its present, which ends it with one more timestamp. A frame
  takes at most 32 timestamps, its closing one included, so 33 queries with
  its disjoint one: a frame whose kind changes more often counts the rest
  of its work as other (`GpuPasses::other`).
- **Reading.** A frame is read three frames after it was drawn (a ring of
  four frames), at that present, before the swap chain presents, through
  `GetData` called through the vtable with `D3D11_ASYNC_GETDATA_DONOTFLUSH`
  (the wrapper folds `S_FALSE`, not ready, into success), never waiting. A
  frame the GPU has not finished then stays in its slot and is read again as
  the next frame begins there (`GpuReport::late`, reported at that frame's
  present), once that present has returned: with three frames queued
  (DXGI's default latency, which gpui_windows keeps) the swap chain's present
  waits for the oldest to finish, so a slow frame, which is the one most
  often not finished when due, is read rather than left out. Read before the
  present only, a GPU bound window or a spike lost exactly its slowest
  frames. A frame still not finished then, whose clock changed during it
  (disjoint) or gives no frequency, or whose timestamps go back, is dropped
  and counted (`GpuSample::dropped`), never read as nothing. Each query is
  made the first time a frame needs it and kept, with its
  `ID3D11Asynchronous` cast and the device that made it; on another device
  (a lost one replaced, `fast/device_recovery.rs`) the ring is made again,
  and its frames in flight count as dropped.
- **One frame at a time.** One disjoint query is open at a time, process
  wide: every window draws on the main thread with the same device context.
  The open frame keeps its owner (the address of its renderer's atlas, which
  is `atlas_key` of the window's sprite atlas), the device context that
  began it and its disjoint query, so the first note of another owner ends
  it, and its owner, finding it gone at its next note or present, drops it.
  A render that is never presented (`render_to_image`, or a draw that
  failed) leaves nothing open once another window draws, the monitor's own
  window included.
- **Memory** (`GpuMemory`). At the first present of a new ring, and at most
  once a second after, the renderer counts the textures it holds. A ring is
  made at the first present after the monitor turns on, unless the monitor
  was off for no present at all (a quick pause), when the ring kept goes on
  counting once a second from its last count: the new recorder reads that
  window's memory as unknown (`GpuSample::memory` is `None`) until then.
  Each texture is counted at its size as created: the monochrome and subpixel atlas
  textures (text), the polychrome ones (pictures), the scroll layers' tiles
  and their pool, glass's textures (`GlassFrame::bytes`: the backdrop's copy
  at 4 bytes a texel, the rest half floats at 8), and the swap chain's
  buffers and the depth buffer, from their descriptions.
- **The adapter.** Its locally unique id and whether it draws in software
  (WARP), from the renderer's own adapter (`GetDesc1`), once per device.
- **Reports.** `presenting`, a guard taken on the first line of
  `DirectXRenderer::present`, ends the frame, reads the one three back and
  counts the memory when due, before the swap chain presents; once the
  present returns it publishes the report (`publish_gpu`) with the swap
  chain's present call (`GpuReport::present_call`, the base swap chain's
  present only, the reads and the census left out), which the window's
  present timer takes (`Presents::call`).
- **The present call** (`PresentCall`). The swap chain is flip sequential
  with no frame latency object, so its present blocks only while frames are
  queued (three, DXGI's default); otherwise its time is the runtime's and
  the driver's own work on the main thread, flushing and submitting the
  frame, the kernel's part included. Its time alone, once reported as the
  present's wait, called that work waiting, and Presenting read low on the
  processor. So the guard reads the clock and the main thread's cycles
  (`QueryThreadCycleTime` on the current thread, declared in the guard's
  file with a kernel32 extern block: it is in the `windows` crate's
  `Win32_System_WindowsProgramming`, which gpui_windows does not enable)
  right before and right after the call: the clock then the cycles before
  it, the cycles then the clock after it, so the clock's stretch holds the
  cycles' whole. Both go out raw; a failed reading of the cycles on either
  side, or cycles that went back, report no call. The cycles are time stamp
  counter ticks while the thread ran: the app, which measures that rate,
  takes them out of the call's time, and what is left is the wait. The
  reading of the current thread includes the slice it is running. A thread
  spinning between two marks until it has run a million cycles of its own
  reads at least those, and never more than the counter's ticks around
  them (`the_present_guards_marks_count_the_threads_cycles_while_it_runs`),
  however long it is descheduled in the spin.
- **Off.** The first present after the monitor turns off drops the ring and
  every query with it, and ends a frame left open.

### Cost

- Off: `frame_drawn` is two relaxed loads (`ON`, `PENDING_OFF`) a drawn
  frame in each window, `present_timer` one a present, `part` one as it
  builds and one as it is erased, where it is its element erased and
  nothing more (one in each phase instead for a part a delegate draws as an
  `Element`). No clock is read and no timing switch is touched: the window
  is as it was. Nothing allocates: an erased part takes no slot of its own
  in the frame's element arena
  (`off_an_erased_part_takes_nothing_more_than_its_element`).
- On: the window's counters copied once a frame, its display's refresh
  interval looked up (a map's), and a frame pushed into its ring (allocated
  once, 240 frames); one slot in the frame's element
  arena for each erased part (the `Timed` around its element, a bump the
  arena frees with the frame); two clock reads and a borrow of
  the recorder for each phase of each part, and for its build; one clock
  read and a borrow of the recorder before and after each present (the
  call its renderer reports cleared, then taken, and the present counted
  against the display's refresh: a few float operations); and the timing the
  switches turn on,
  one clock read around each layout computation and each measurement in
  it, and around each line the platform shapes (only lines the caches
  miss).
- `frame_memory` runs only when an app asks, on or off: a borrow of the
  arena and the room of twenty lists, nothing kept.
- The renderer, off: each batch's `mark`, the pre-pass's and each glass
  pass's `note` is one relaxed load; `presenting` is two (the monitor's
  switch, and whether a frame is open). No ring, query or clock read
  exists, and nothing allocates.
- The renderer, on: one ring (one allocation) and up to 132 queries, made as
  frames first need them; a timestamp at each change of kind, at most 32 a
  frame; at each present, up to 33 reads of the frame three back, two
  clock reads and two of the thread's cycles around the swap chain's
  present, and a report, and as a frame begins, up to 33 more of a frame
  not finished at its present; once a second the census (the atlas's lock
  and a walk of its textures, of the tiles, and two descriptions).

### Known gaps of the monitor

- A view notified alone is built again without the view around it
  (`fast::splice`), so a part around the entity in its parent sees nothing
  of that frame, which counts to no part. A part inside the view, around
  what its `render` returns, counts it
  (`a_view_built_again_alone_counts_to_the_part_inside_it_not_around_it`).
- The window prepaints and paints a `deferred` element's child after
  everything else, so a part around the `deferred` element counts only
  building it and its layout request. Put the part inside it
  (`a_part_inside_a_deferred_element_counts_its_draw_and_one_around_it_does_not`).
- What the layout clock does not count stays in the part around it:
  gpui-fast's replays of a node's logged measurements and its measurements
  at a row's final width run outside `compute_layout_time`, and text an
  element shapes as it asks for its layout or paints is shaped outside it
  too. Shaping is timed apart (`Frame::shaping`) inside whatever part did it.
- A part's time is wall time on the main thread: a part that waits (a lock,
  a blocking call) counts the wait.
- A view in a list's row is built with the view that renders the rows,
  never again on its own (the gate checks it), so a list's rows count to
  the part around the list.
- A window's first frame after the monitor turns on counts to no part, as
  it keeps no frame: its layout solve is timed only from the frame after
  (`a_window_times_its_parts_only_once_it_times_its_layout`).
- A part erased while the monitor is off and drawn after it turns on, in
  the same frame, is its element alone and goes untimed in that frame.
- `Window::reset_layout_stats` called while the monitor is on, in a window
  the monitor turned timing on in, is undone when the monitor turns off.
  Test support only.
- `set_enabled`, the readers and the windows must be on one thread: the
  recorder is that thread's.
- A frame's GPU time runs from its first batch to its present: clearing the
  target and the uploads before its first batch are not timed, and what
  follows its last batch until the present (a partial redraw's copy into
  the window's buffer) counts to its last batch's kind. Other is only what
  the timestamps could not split.
- The passes' boundaries are estimates: the GPU overlaps a draw with the
  next. A frame's total is exact.
- Text includes the monochrome icons (SVGs), which share the glyphs' atlas.
  Glass drawn inside a scroll layer's tile counts to glass, the rest of the
  tile to scroll layers.
- A frame drawn and not presented on a window (a `render_to_image`, a draw
  that failed) counts into that window's next frame: only another window's
  note ends it.
- A frame is read only once three more are drawn, so a window that stops
  drawing keeps its last three frames unread until it draws again (four,
  when the oldest was not finished at its present and waits for the next
  frame to begin).
- A frame the GPU has not finished even as the next frame begins (a
  latency other than DXGI's default, or a driver slow to report) is still
  dropped, and so most often a slow one: while frames go untimed the
  percentiles and the summed passes read low.
- The census leaves out the partial redraw's canvas, the swap chains of
  GPUI's composition surfaces above the window's own, the rounded clip
  textures, dynamic textures, the instance buffers and the driver's padding:
  the app's Other holds them.
- On WARP the GPU's times are the processor's and its memory is RAM
  (`GpuSample::software`).
- `presenting` and a report published on a real window's present were read,
  not run: the tests drive the timer's own present offscreen, without a
  window or a swap chain, hand a present call to a window's present timer by
  calling it and `publish_gpu` themselves, and drive the guard's marks
  around a spin and its difference with readings of their own, not around a
  swap chain's present. That DXGI's present waits for the oldest of three
  frames queued, and that it otherwise returns once the runtime and the
  driver have done their work, are read from its documented latency, not
  measured.
- The present call's wait (its time less its cycles at the counter's rate,
  the app's sum) is the time the main thread did not run inside the call:
  waiting for the GPU's queue, and also a pre-emption by another thread, a
  lock the driver took, and the interrupts and DPCs its processor serviced
  meanwhile (the GPU's own completion interrupt can be one), which read as
  wait too: since Vista, Windows does not charge interrupt time to the
  thread it interrupted. That is read from how Microsoft describes its
  cycle accounting, not measured, and so is the reading of the current
  thread including the slice it is running, which the guard's test does not
  bound (a spinning thread's share of the counter's ticks depends on what
  else runs).
- `Presents::shown` is what the window's display could show, not what it
  showed: it does not know where the display's refreshes fall, nor whether
  the window is covered or on a display at all. DXGI's frame statistics
  (`IDXGISwapChain::GetFrameStatistics`, the presents the compositor
  showed) were read on the app's composition swap chain on 2026-12-10 and
  left alone: their count moved only while the window was on the main
  display (at its creation, and for about 20 s it spent there by mistake),
  and stood still on a 60 Hz display beside it and on no display, so they
  cannot say what a window on another display shows. Their refresh counts
  ran at the compositor's clock (280 Hz there), not the window's display's.
- **A window can draw and present faster than its display refreshes**
  (measured 2026-12-10 on Bisim's app, four displays, the main one at
  280 Hz): gpui_windows' frames are paced by `DwmFlush` (`vsync.rs`,
  `fast/frame_schedule.rs`), which returns at the compositor's next
  composition, on the main display's clock (`DwmGetCompositionTimingInfo`
  gave a period of 3.57 ms), whatever display the window is on. A trace
  (a patch not kept in the fork; the window belonging to the 280 Hz main
  display, the monitor closed): idle, 2 frames a second; a glide at a
  person's pace (a notch every 150 ms) drew and presented 105 to 109 times
  a second, present gaps p50 6.3 to 6.9 ms and never closer than one
  composition; a key every 150 ms, 6 a second, every 15 ms, 25; a drag of
  37 moves a second, 39. Only a posted burst (wheel notches 8 ms apart)
  presented closer than a composition (9 of 133 gaps), GPUI's
  present-only frames after high rate input. With the window belonging
  to a 60 Hz display beside it (the monitor open, read from its rows): a
  glide presented 105 to 156 times a second (the rows read 105, 112 and
  141; a trace of two glides averaged 156 and 137; the main thread 95 to
  97% busy; why the runs differ was not looked into); a drag of about
  115 moves a second presented 117 times a second, one of about 225,
  171, each frame drawn (none present-only); the display can show 60. In that trace the vsync worker woke about 200 times a
  second, against 108 to 122 with the monitor closed, and the monitor's
  window was invalidated 87 to 135 times a second while it drew under
  once. On a single display, or where the window's display is the main
  one, the clock is the window's own and nothing is wasted. Not changed:
  pacing a window by its own display's refreshes needs that display's
  vblank (`IDXGIOutput::WaitForVBlank` on its output, one worker serving
  windows on several displays), Glide samples on the compositor's clock
  (`bisim::frame_clock`) and would step differently, and nothing can be
  seen on a real screen in a test run. The monitor counts the presents a
  display can show apart (`Presents::shown`).

## Keystroke details

An app that records shortcuts as a browser does reads three things a
keystroke does not carry: whether the key is held down
(`KeyboardEvent.repeat`), whether it is a dead key (`key` is `Dead`), and
the physical key (`KeyboardEvent.code`). Bisim's app ignores a held
combination's repeats (it ran its action again and again), lets a dead key
pressed with nothing focused compose with the next key instead of typing
its bare accent, and records the number pad's keys as the web does
(Windows hands `*` on the number pad over as the character, which read as
Shift and 8). So `KeystrokeEvent` gains:

- **`is_held`**: the key is held down and this is the platform's repeat of
  it, copied from `KeyDownEvent::is_held`.
- **`prefer_character_input`**: the platform prefers character input for
  the key, copied from `KeyDownEvent::prefer_character_input`. On Windows
  that is a dead key (`ToUnicode` answers below zero) or a key whose
  modifiers type a character (AltGr); with no Ctrl, Alt or Win held, only a
  dead key. `input_preference` stays as it was: it says what the dispatch
  did, which also depends on whether the focused element takes text.
- **`physical_key`**: the physical key, where the keystroke's `key` does
  not tell it apart. Windows hands the number pad's keys over as the
  characters they type (`8`, `*`) or, with Num Lock off, as the keys they
  stand for (`up`, `home`), so `gpui_windows` names them: `numpad0` to
  `numpad9`, `numpaddecimal`, `numpadadd`, `numpadsubtract`,
  `numpadmultiply`, `numpaddivide` and `numpadenter`, told apart by the
  virtual key and, where the number pad shares one with another key (the
  arrows, Insert, Delete, Home, End, Page Up and Page Down, Enter), by the
  extended-key flag, which Windows sets for those beside the number pad
  and for its Enter. Input sent without that flag (a tool that posts
  `WM_KEYDOWN` for an arrow without bit 24) reads as the number pad's.
  `intlbackslash` names the ISO key between Shift and Z (`VK_OEM_102`),
  which the keystroke names by the layout's character there (`\` on US,
  `<` on German), a browser's `IntlBackslash` (since 2026-12-10).
  `capslock`, `printscreen`, `pause`, `scrolllock`, `numlock`,
  `mediaplaypause`, `mediastop`, `mediatracknext`, `mediatrackprevious`,
  `audiovolumemute`, `audiovolumedown` and `audiovolumeup` name those keys
  for a key-down dispatched for them, by virtual key whatever the
  extended-key flag says. Other platforms leave it `None`.

Windows' platform dispatches no key-down for Caps Lock (only a change of
the modifiers, `capslock` in `ModifiersChangedEvent`), Print Screen, Pause,
Scroll Lock, Num Lock, the media and volume keys, or the ISO key on a
layout that types nothing there (`MapVirtualKeyW` gives no character, so
they get no key), where a browser's `keydown` has `CapsLock`, `Pause`,
`ScrollLock` and the rest. An app that wants them calls
`gpui::bisim_keys::set_lock_key_downs(true)` (process-wide, off by
default): `gpui_windows` then dispatches a key-down for each
(`bisim::keys::lock_key_down`), its keystroke's `key` and its physical key
the key's name (`capslock`, `printscreen`, `pause`, `scrolllock`,
`numlock`, `mediaplaypause`, `mediastop`, `mediatracknext`,
`mediatrackprevious`, `audiovolumemute`, `audiovolumedown`,
`audiovolumeup`, `intlbackslash`), the modifiers held, no character,
`is_held` from the message; Caps Lock's change of the modifiers is
dispatched first, as before, and its key-down after it whether or not a
handler took the change (`caps_lock_down`). A handler that takes one
keeps Windows' default from running, as for any key: a media or volume
key the app takes does not play, pause or change the volume, and one no
handler takes goes on to `DefWindowProc`, which acts on it as before
(2026-12-10). Off, nothing reaches a
handler that did not before: such a key-down ends a pending multi-key
binding and reaches every key handler, which an app written for upstream
does not expect. Whether Windows sends a window Print Screen's key-down at
all was not seen: its screenshot shortcut may take it and leave the window
only the key-up. No key-down is made from a key-up.

The first two come from the key-down. The physical key does not travel on
`KeyDownEvent`, whose fields every platform and GPUI Kit's tests fill with
exhaustive literals: the platform names it around its dispatch
(`with_physical_key`, a thread-local holding the name with the key-down's
keystroke, put back as the dispatch returns), and the window takes it as it
starts dispatching the key-down of that keystroke. Input the window
dispatches before it (input queued while the app was borrowed,
`fast::misc::reentrant_window`, goes first) and a key-down dispatched while
it is handled (a simulated one) get none.
A keystroke that is not a key-down's (a lone modifier pressed and
released, a pending keystroke replayed after its timeout or a mismatch)
has all three at their defaults. Nothing else changes: keystrokes, key
events and their dispatch are as they were, so an app that reads none of
the three and does not ask for the lock keys behaves as before; code that
builds a `KeystrokeEvent` itself fills them.

## The pointer leaving a window

(2026-12-10.) Windows tells a window the pointer left with `WM_MOUSELEAVE`
(its client area) or `WM_NCMOUSELEAVE` (its non-client area, a title bar
among it), once `TrackMouseEvent` asked for it. Upstream's `gpui_windows`
then only marked the window not hovered and sent no `MouseExited`, which
macOS, X11 and Wayland send: the frame was still hit tested at the last
point the pointer was seen, so the element lit there under the pointer (a
row, a button) stayed lit, and its tooltip stayed up, until the pointer came
back. In Bisim's app every tooltip did.

- **`MouseExited` on Windows** (`gpui_windows::bisim::pointer::leave`):
  after upstream's handling of either leave, a `MouseExited` goes to the
  window when the real cursor is off it (`GetCursorPos`, then
  `WindowFromPoint` and its root window): a leave that Windows sends as the
  pointer moves between the client area and the title bar, or onto a child
  window, keeps the cursor on the window and sends none, and the move that
  follows hit tests where the pointer is. Such a leave also ends Windows'
  tracking, and upstream armed it again only at the next move to the
  window, so a pointer whose next report was already off the window (a
  quick exit up through the title bar or the top resize edge, about two
  reports across the bar) never got another leave, and the button it lit
  stayed lit (a review of 2026-12-10 traced it; not seen). Since then such
  a leave arms the tracking again at once, for the side the cursor crossed
  to (`bisim::pointer::rearm`: a client leave means the title bar now, a
  non-client one the client area), through upstream's
  `start_tracking_mouse`, which marks the window hovered again; not while
  the window holds the capture (the drag's own moves arm it), and not with
  the cursor over a child window or where it cannot be read, where Windows
  would answer with a leave at once. One re-arm of each side at most is
  made with the cursor at one point (`Rearms`), so a leave Windows answers
  a re-arm with at once never loops ahead of the input waiting. Its position is the real cursor's
  in the window's pixels (outside it), its button the one held. The point
  the last move named is set to it, so the pointer coming back in where it
  went out is not dropped as a repaint's move (`handle_mouse_move_msg`
  drops a move to the last point). None goes either while the window holds
  the mouse capture (a button pressed in it is still down, `GetCapture`):
  GPUI Kit ends a text selection, an input's drag and a resize handle's
  drag on `MouseExited`, so a leave sent mid drag would cut a drag that
  goes past the window's edge (seen with a posted leave in the middle of a
  posted drag over a message in Bisim's app, 2026-12-10: the selection
  stopped there). Whether Windows sends a leave while the capture is held
  was not seen; if it does, a hover can stay lit after a drag let go
  outside the window, as before.
- **A tooltip ends with it** (`bisim::tooltip::end_on_exit`): upstream ends
  a tooltip only on a mouse move off its element, and checks a shown one at
  paint against the last point the pointer was seen, which `MouseExited`
  leaves as it was, so even with the event a tooltip stayed up, and one
  still waiting for its delay showed after the pointer had gone. Each
  tooltip's handlers now clear it on `MouseExited`, shown, waiting to show
  or waiting to hide, on every platform. Hover styles and `on_hover`
  already ended on it (`fast::pointer`, `Interactivity`).
- **A posted pointer** (`gpui::bisim_pointer::set_posted_input(true)`,
  process-wide, off by default): a test driver that works a window kept off
  the screen with posted messages has a pointer the real cursor never
  follows, and Windows answers each posted move with a leave of its own at
  once, the real cursor being elsewhere, so every hover would end as it
  began. Under the switch `start_tracking_mouse` asks `TrackMouseEvent` for
  a query alone (`TME_QUERY`, which arms nothing), so the only leave is one
  the driver posts, and it ends in a `MouseExited` as it is. Only Windows
  reads it. Bisim's app turns it on in a test run (`BISIM_TEST_OFFSCREEN`).

Tests: `cargo test -p gpui --features test-support --lib
bisim::tests::tooltip` (a shown tooltip and the hover under it end as the
pointer leaves and come back as it returns where it went out; a tooltip
waiting to show never shows once it left; both fail without
`end_on_exit`), `cargo test -p gpui_windows --lib bisim::pointer` (which
leave is the pointer leaving, never while the window holds the capture;
a posted pointer arms no tracking; a leave with the cursor still on the
window arms the side it crossed to, never on a child window, while the
capture is held or while the pointer is posted, and once of each side at
one cursor point). The real
cursor leaving a window on the screen was not tried: the leave was seen in
Bisim's app with posted messages (its README), and under them a leave is
always the pointer leaving, so the re-arm is unit tested only.

## Pixel snapping

(2026-12-10.) Upstream rounds every length to a whole device pixel before
layout, and rounds half toward zero: a line of text 16.5 px tall (11 px at
a line height of 1.5) was laid out 16 px tall, one 19.5 px tall 19, and a
page of them ended pixels higher than the web draws it. Bisim's Privacy
settings card, four 16.5 px captions and three 19.5 px hints, ended at 660
where Chrome ends it at 664.5. Chrome keeps fractions through layout
(`LayoutUnit`, 1/64 of a pixel) and snaps where it paints, a box's edge
with `LayoutUnit::Round`, `floor(x + 0.5)`: 664.5 is drawn up to 665.
Rounding each length half up instead would have drawn the card 3 px too
low; keeping the fractions is what lands it.

`bisim::snap` does it as Chrome does:

- **Lengths go to layout unsnapped**, on the 1/64 grid: a style's absolute
  lengths (`AbsoluteLength::to_taffy`), the window's size given to the root
  (`fast::layout::stretch_retained_auto_size_to_fill`), and a text's line
  height (`fast::text::measure_inputs`, and a sized run's,
  `bisim::run_size::line_height`, both through `bisim::snap::unsnapped`).
  A scroll container's padding, where its scroll range is worked out
  (`Interactivity::prepaint` in `elements/div.rs`,
  `fast::layers::wheel::scroll_max`), is taken on the grid and then down to
  a whole device pixel (`bisim::snap::scroll_padding`): the range adds it to
  the content's snapped extent and takes away the box's snapped size, and a
  padding with a fraction in device pixels (4.25 px, or 2 px at 125 %) taken
  whole left a box its content fits scrollable by a device pixel when the
  box stood at a fraction, half a pixel down (seen in a test at the review
  of 2026-12-10). Taken down, a fitting box never scrolls, and content cut
  by the box still scrolls fully into view while the far padding is a
  device pixel or more; under that the range can stop a device pixel short.
  A measured leaf's height is kept on the
  grid as well (`taffy::snap_measured_size_to_device_pixels`); its width is
  still rounded up to a whole device pixel, as upstream does, so text laid
  out at its own width never wraps.
- **Edges are snapped half up**: a box's absolute edges after layout
  (`TaffyLayoutEngine::layout_bounds`), a quad's edges as it is painted
  (`Window::snap_bounds`), `Window::pixel_snap`, and a scroll offset where
  scroll layers and the smooth wheel put it
  (`fast::layers::paint::snap_offset`, `bisim::smooth_scroll`), all through
  `bisim::snap::round`. A value is first taken to the 1/64 grid, so float
  noise (16.499998 for 16.5) does not decide a tie, and `floor(x + 0.5)`
  moves by exactly a whole pixel when its input does, negative coordinates
  included (a scroll layer's overscan).
- **Left as upstream has it**: border and stroke widths (snapped before
  layout, never under one device pixel; Chrome snaps border widths before
  layout too), content masks (floor and ceiling), glyphs' subpixel variants
  (a glyph's baseline is Chrome's since 2026-12-12, from the top layout
  kept: `bisim::baseline`), an SVG's origin inside its box, `Window::pixel_snap_f64`
  (nothing calls it), and `TextStyle::line_height_in_pixels`
  (`Window::line_height`), which rounds half away from zero and which GPUI
  Kit's inputs read.

Seen in Bisim's app at 100 %, Persian, dark, beside the web in Chrome at the
same size: the Privacy card's rows, Server Settings' list and Channel
Settings' Overview, which drifted up to 4 px above the web's, now land on
the web's rows within a pixel. What moves elsewhere: a box centred with an
odd number of pixels to spare now stands half a pixel lower, rounded down
where it was rounded up, as Chrome draws it; a text 16.5 or 19.5 px tall
stacks as the web's, its rows a pixel apart in turn.

Tests: `bisim::snap`'s own (ties, the 1/64 grid, a shift by a whole pixel,
the Privacy card's steps), `bisim::tests::snap` (a scroll container its
content fits, at five scales, five paddings and eight places, fractions
included, does not scroll; one two pixels too short scrolls its content
into view) and every layout and painting test of the crate.
Two upstream tests assumed the old rounding and were changed with a `bisim`
note: `test_fractional_padding_does_not_make_a_fitting_container_scrollable`
now fits its child in a 50.5 px box (4.25 + 42 + 4.25, which the old
rounding fitted in 50), and
`text_laid_out_from_the_cache_paints_the_lines_of_its_box` counts the lines
a box holds rather than comparing its snapped height with an unsnapped line
height times the lines.

Known gaps: a list (`elements/list.rs`) measures each item as a layout
root of its own, so an item's height is snapped on its own and the items
stack by whole pixels: Bisim's chat rows, 70.5 px tall on the web (a
one-line message), stack 71 apart where Chrome stacks them 70.5 apart, so
from the list's anchored end the rows drift half a pixel a row (2 px four
rows up, seen at the review of 2026-12-10; upstream's rounding drew them 70
apart, the same drift the other way). GPUI Kit's `InlineFlow` takes its plain line height from
`Window::pixel_snap`, which now rounds 16.5 up to 17, where a plain text
line keeps 16.5; at a scale other than 100 % a box's length is fractional
in device pixels, so equal boxes may be drawn a device pixel apart in
size, as Chrome draws them.

## Moving pictures

(2026-12-10.) Upstream's `img` asks for an animation frame on every layout
while its picture has more than one frame (and has an id, the window is
active and motion is not reduced). That notifies the view being rendered on
the next frame the display shows, 60 to 280 times a second, which renders
everything it holds again only to find, most of the time, that the frame's
delay has not run out. In Bisim's app that view is the channel's, whose
message list is not a view of its own, so every visible message was built
again at the display's rate for as long as an animated emoji, sticker, GIF
or animated WebP was on screen, with nothing else happening. The request
also made the list's scroll layer ineligible
(`fast::layers::invalidate::animation_frame_requested`), so a glide over
the channel drew every row on every frame.

- **One wake a frame** (`bisim::moving_image::wake`): the picture's element
  state keeps a task (`FrameWake`, shaped like upstream's `LOADING_DELAY`
  task beside it) that sleeps until the frame shown is due to change and
  then notifies the view laid out with it, once. A layout before that time
  keeps the task; one that finds the frame changed replaces it; it is
  dropped with the element state, and when the picture stops moving (the
  window inactive, motion reduced, one frame), which upstream's `img`
  already notes by clearing `last_frame_time`. A wake that comes while the
  window is inactive or motion is reduced notifies nothing; activation and
  a change of reduced motion draw the window again anyway, and the picture
  starts from there. The timer is checked against the clock before it
  notifies, since a timer can end a little early and the layout would then
  keep the frame and wake nothing.
- **Late frames are not caught up** (`plan`): upstream's `img` moves on one
  frame a layout, keeping the time it was behind. Asked to wake at once for
  each frame it is behind (a row kept from a layer, a busy thread, a window
  back from the background), it would play the missed frames as fast as
  frames are drawn; a frame that is already past its time when laid out
  counts as shown from now, and the next waits its whole delay.
- **No delay** (`SOONEST`): a frame of 0 ms, which upstream moves on from
  at every layout, wakes its view 1 ms after it showed, about once a frame
  on a display, and never in a loop of its own (a test's clock stands still
  until the test moves it). Bisim's app plays a frame of 10 ms or less for
  100 ms, as the browser does, before it reaches `img`.
- **The frame's time** is read from the executor's clock (`now`), the wall
  clock outside tests, so a test moves pictures by moving its clock.

Measured in Bisim's app (2026-12-10, its README has the run): a channel
showing five moving pictures (frames of 80, 100, 100, 150 and 200 ms),
idle, the window active, on a 280 Hz display: before, 268 frames drawn and
presented a second and the main thread 86% busy; after, 23 a second (the
times those frames change) and 7 to 9%, the pictures changing 12.4, 9.7,
6.9 and 4.8 times a second as their delays say. That is the best case,
every picture having started in one layout: out of step (scrolled out of
the layer and back at different times) it was 29 to 30 a second and 14 to
17%, and pictures fully out of step wake the view once each, up to the
display's rate when there are many. A glide over the channel
drew from the list's layer on 109 of 114 frames, against none of 86 before.

What is rendered again at each wake is still the whole view holding the
picture. An app that wants only the picture's row built again puts the
picture, or the row, in a view of its own: the wake then notifies that view
alone, and a list composited from its layer renders that row alone
(`a_moving_picture_in_a_row_view_renders_its_row_alone`).

Tests: `cargo test -p gpui --features test-support --lib
bisim::tests::moving_image`: the view rendered once at each frame's own
delay (100, 50 and 200 ms) and not before, with no animation frame asked
for; a draw for something else before the frame is due keeps the wake; a
view kept from the last frame (another view changed) keeps it too; nothing
wakes an inactive window or one with reduced motion, a wake already pending
then included, and the picture moves again after; a picture laid out late
moves on one frame and waits its whole delay; frames of no delay move on
with the clock; a list showing a moving picture stays composited from its
layer while the picture moves and while it scrolls, and a picture in a row
that is a view of its own renders that row alone; a picture held in the
layer past the rows shown is moving when scrolled into view. With
upstream's request for an animation frame put back, six of the ten fail
(the list's layer bypassed, a frame asked for). `fast::tests::layers`'
`an_animation_frame_requested_inside_the_content_makes_it_ineligible`
stays as it is: an animation frame asked for inside a container still
makes it ineligible; `img` no longer asks for one.

## Toast pictures and staying toasts

(2026-12-10.) The web's notifications carry the sender's picture (`icon`)
and a call's stays until the ring ends (`requireInteraction`). Upstream's
`SystemNotification` has a tag, a title, a text and buttons only, and GPUI
Kit builds one with an exhaustive literal (`component/src/notification.rs`),
so a field would change upstream's type and break GPUI Kit's source. The look
goes beside it, as a key-down's physical key does (`bisim_keys`):

- **`gpui::bisim_toast`** (`bisim::toast`): `with_look(look, show)` holds a
  `ToastLook` in a thread-local while `show` runs (the app's
  `show_system_notification`, which builds the toast at once on Windows)
  and puts back what was there before, also when `show` panics (a guard's
  `Drop`); `current()` is what a platform reads. Nothing else changes: a
  notification shown outside `with_look` is upstream's.
- **On Windows** (`gpui_windows::bisim::toast::dress`, one call in
  `toast_document`): a picture is an `<image placement="appLogoOverride">`
  in the toast's binding, its `src` a `file:///` address of the path with
  `\` as `/` and every byte but letters, digits, `-._~`, `/` and `:`
  percent-encoded as UTF-8 (`file_uri`: a user's folder can be Persian or
  have a space), with `hint-crop="circle"` when `round`. A look that
  `stays` sets `scenario="reminder"` on `<toast>`, which Windows keeps on
  screen until it is acted on, and, when the toast has no button of its
  own, adds Windows' own Dismiss (`<action content="" arguments="dismiss"
  activationType="system"/>`): Windows is believed to show a reminder with
  no button as an ordinary toast (not confirmed). What a look adds is plain
  data first (`parts`), so its rules are tested without Windows.
- Not seen on screen: the picture drawn, its crop, the staying toast and its
  Dismiss (the tests read the document back, not the toast Windows draws);
  whether Windows takes a `file:///` address with a Persian folder was not
  run, nor a WebP (Bisim's app hands it a PNG).

## Centered popup motion

`Window::with_center_scale` paints a temporary panel around its final center. The scale applies
to that panel's display list only. Layout, scrolling, hit targets and the backdrop stay anchored.
Use the method inside the deferred panel. `window.rs` exposes `with_element_opacity` for the matching fade.

- `crates/gpui/src/bisim/center_scale.rs` records non-overlapping ranges on the window scene.
  Nested scopes keep the outer scale. Text and icons reuse atlas entries at the window's normal DPI.
- `fast/rounded_clip.rs` owns these ranges until the next frame. `fast/rounded_clip_scene.rs`
  applies them to the drawn primitives and their clips while compiling the scene. The original
  operations remain unscaled for replay. A frame at rest keeps the existing path.
- `path_winding.rs` also scales the tile geometry and curve coefficients when moving a binned path.

## Tests

- `cargo test -p gpui --features test-support --lib bisim`: caret stops,
  splitting, logical wrapping, decorations, alignment (the layout's start
  by default and the paragraph's with `TextStart::Paragraph`, in a window
  as painting reads it, and a click on a Persian link landing where each
  paints it), mirroring (a window
  switched to right to left and back, retained layout included; `list` and
  `uniform_list` padding), forced base directions (the cache bypass, caret
  stops and wrapping with a forced base), caret stops kept per line, and hit
  testing (a click on a Persian link in a wide and in a wrapped
  right-aligned paragraph; a click and the hand on a link in right-aligned
  text in a window), the direction set around a `deferred` element and
  around a nested view built again on its own, as both are prepainted and
  painted (`tests/deferred.rs`), the wheel over a mirrored `list`, and
  isolates and tabs put in UAX #9's order, and the base of a copied forced
  line (`tests/reorder.rs`), and an `anchored` host the size of the window
  covering it and a menu at a point growing toward the start side
  (`tests/anchored.rs`), and a background reaching the end of a row aligned
  right, centered, or the last row of a wrapped line, painted where the row
  is, and a background alone not beginning a font run
  (`tests/decorations.rs`), and drags over mixed Persian and English lines
  selecting what the browser selects, on the app's own layouts (glyphs
  DirectWrite placed for Vazirmatn and Inter at 15px, wrapped and not, a
  name isolated in a sentence) with the browser's measured ends, and the
  caret on a glyph's halves, both carets where runs meet, a wrapped row's
  end before its hanging spaces and an isolate's closing mark
  (`tests/drag_select.rs`), and the character under an x being the glyph
  covering it: two digits in right-to-left text, a glyph drawing nothing
  at a letter's x (`tests/bidi.rs`). Most of the caret and split tests are #57239's and
  #57240's, adapted. Note that `cargo test -p gpui --lib` without
  `--features test-support` does not compile on gpui-fast itself
  (`scene.rs` tests use `HitboxId::placeholder`, which is behind that
  feature).
- `cargo test -p gpui_windows --lib`: #67281's tests, and `bisim::tests`
  against DirectWrite itself (a Persian paragraph's base direction, the
  embeddings taking no room and forcing either direction, mirrored
  parentheses, a wrapped Persian paragraph reading from its top row down,
  isolated names and channels in Persian sentences, one line and wrapped at
  every width, the caret inside them, a number after an isolate, tabs in a
  Persian line, a word moved by a tab keeping its spacing with a ZWNJ, a
  background behind any part of a mixed Persian line leaving every glyph
  as it was, the character under a point and a character's range being
  its glyph's for the ZWNJ in «کانال‌های» and the digits of «25» in a
  Persian sentence), and
  `bisim::app_fonts::tests` (Persian in an app-loaded font after a Latin one,
  a family named in `Font::fallbacks` first; they read
  `C:\Windows\Fonts\tahoma.ttf` and the repository's IBM Plex Sans).
  `platform::tests::test_clipboard` uses the desktop's clipboard and can fail
  when something else uses it at the same time.
- Glass, `cargo test -p gpui --features test-support --lib bisim::tests::glass`:
  hover refinements keep the other parts, the sprites carry the material,
  the capture comes before the shadow and the composite between it and the
  background, a right-to-left element, opacity, and glass inside a scroll
  layer. `cargo test -p gpui_windows --lib bisim::glass`: pixel tests on
  Direct3D 11 (or WARP) through the depth buffer and the opaque pre-pass,
  listed under [Glass](#glass), and partial redraw's `widen`.
- `cargo run --release --example bisim_glass -p gpui`: a chat channel
  scrolling edge to edge under a glass header and a glass message box,
  with a glass hover toolbar, a right-to-left typing indicator, a glass
  menu (right click a message) and a glass dialog over the dimmed window,
  dark and light (its only gradients are the glass's own rim and sheen). Its
  header switches the theme, opens the dialog and turns glass off; `BISIM_GLASS_THEME`, `BISIM_GLASS_SCENE`, `BISIM_GLASS_OFF`,
  `BISIM_GLASS_SCROLL` and `BISIM_GLASS_AUTOSCROLL` set where it starts.
- Run sizes: `cargo test -p gpui --features test-support --lib run_size`
  (the family a sized font names, sized ids, the platform answering for a
  sized id as its face scaled, a platform that sizes runs getting sized ids
  and its runs marked, fallback faces included, any other platform laying
  the line out in one size, and a text element's line height grown by a
  larger run and kept by a smaller one) and `cargo test -p gpui_windows --lib
  bisim::run_size`, on DirectWrite itself: a run at 0.85 laid out 0.85 as
  wide and drawn at its size, a small first or last run keeping the line's
  ascent and descent and a larger one raising them, Persian in a sized
  Consolas run falling back to another face at the run's size, a small Latin
  run in a Persian paragraph (its place, width, caret stops, clicks and
  selection), a paragraph with sized runs wrapped at a width (rows within
  it but for a space hanging at a row's end, every caret position mapping
  back), and a sized font's metrics.
- Chips: `cargo test -p gpui --features test-support --lib
  bisim::tests::chips` (a chip padded at both ends and the text after it
  moved, none without side padding, a click in a padding, the caret around
  a chip and a selection of it, a right-to-left chip padded outside its
  ends and a selection ending inside it, two isolated mentions back to back
  as two boxes, a chip cut by a row break square there, a chip beginning a
  row with its padding and ending one with its gap, a right-to-left row
  beginning with a chip ending at its right edge, a chip kept whole taking
  no break inside, its box from the content area or the line box, painted
  without a run background and under a selection, laid out in a text
  element, and a row breaking before the isolate a mention opens after a
  space, left to right with and without a chip and in a right-to-left
  line's logical rows) and `cargo test -p gpui_windows --lib bisim::chips`,
  on DirectWrite with the app's fonts (inline code in Consolas padded at
  both ends; a channel mention isolated in a Persian line padded outside
  its ends, a selection of it covering its box; a row breaking before an
  isolated mention, whose marks DirectWrite gives no glyph).
- Letter spacing: `cargo test -p gpui --features test-support --lib
  letter_spacing` (the family a spaced font names, spacing and sizing in
  either order, ligatures off unless set, which characters take spacing as
  measured in Chrome, glyphs moved left to right with each gap on its
  cluster's right in a right-to-left run too, a cluster's graphemes, a
  sized run spaced in its own ems, and the platform getting the face
  without the spacing and the ligatures off) and `cargo test -p
  gpui_windows --lib bisim::letter_spacing`, on DirectWrite itself with the
  app's fonts (beside this repository or `BISIM_FONTS_DIR`; skipped without
  them): the sign-in heading as wide as Chrome's, a Latin word in a
  Persian paragraph spaced while the Persian keeps its glyphs and joins, a
  Hebrew line's gaps and caret stops, a wrapped Hebrew and a wrapped
  Persian paragraph with a Latin word (rows within the width, every caret
  position mapping back), a name isolated in a Persian sentence (the gaps
  Chrome gives it, the caret walking the name), lines of digits, a
  paragraph wrapping where its gaps take it, a sized run spaced in its own
  ems, and Inter's arrow not drawn.
- Smooth wheel scrolling: `cargo test -p gpui --features test-support --lib
  bisim::tests::smooth_scroll`. `smooth_scroll.rs` checks the glide as the
  wheel drives it, notches at their dispatch instants and frames at their
  present times, against the reference model's numbers (a notch's frames,
  push durations and ends by distance, the start and peak speed, bursts of
  notches, a notch during a glide keeping the speed, a held notch, a
  reverse notch, a notch after the end and after a stop, both axes, a late
  notch, and where model time counts from). `bisim::tests::frame_clock`
  checks the frame clock with a made-up timing source: the next vblank,
  the reads it refuses, the read every 250 ms and a failed one, presents
  that never go back, the first frame after a pause shown at a vblank it
  can reach and frames paced on the vblanks not, the counter's mapping onto
  `Instant`, and the glide spec's tests 18 and 19 timed by it (the first
  frame shows one period wherever the notch came; a notch between two
  frames starts at the frame last shown). On Windows, a test at the bottom of `frame_clock.rs` reads
  the compositor once on the machine it runs on: a read that makes sense,
  its next vblank within a period (none in a session with no desktop).
  `smooth_scroll_div.rs` drives a window frame by frame (the
  clock advanced, then `Window::simulate_next_frame`): a notch frame by
  frame at 60 and 144 Hz (10 and 23 frames) and exactly on its target, a
  frame drawn exactly when the step changes the device pixel (some frames
  held at 144 Hz), the distance whatever the line height, a whole page
  notch and four quarter ones, two notches before a late first frame
  never standing still, a notch after `set_offset` and before the next
  frame gliding from where it put the area, the window drawn again when
  the app turns the smooth wheel on, a horizontal area,
  notches adding up (settled on the 21st frame), a fling easing into the
  end and a notch back, a reverse notch, what a settled glide leaves for
  the next and what drops it, a fast spin moving exactly its notches with
  acceleration off, on, or not set, what ends a glide
  (`set_offset`, `scroll_to_bottom`, a `uniform_list`'s `scroll_to_item`, a
  precise scroll), drawing the window again at a scale of 1.5 with and
  without scroll layers not ending it, reduced motion, switching back to
  `Instant`, Ctrl and precise scrolls passing through, nothing changing
  without the global, a capture listener hearing each notch once, two
  windows, the area or window gone, the trace, and a glide's frames
  compositing the area's layer and drawing what a window without layers
  draws (at scales of 2 and 1.5, for a div and a `uniform_list`, each notch
  dispatched in the update of the frame after it, as a window draws them),
  and the same with a wheel listener that notifies when the offset moved
  since it looked at the last dispatch, and with one that also looks as it
  is prepainted, as GPUI Kit's scrollbar does: it prints the counts, and
  checks that the second composites as many frames as no listener (see the
  cost under [Smooth wheel scrolling](#smooth-wheel-scrolling)).
  `smooth_scroll_list.rs` does the same for a `list` of rows the test gave
  heights: a notch frame by frame at 60 and 144 Hz (upstream's list moves
  60 px at once), the smooth wheel's distance, a whole page notch and four
  quarter ones, the scroll handler
  run once for each frame that moved and once for a notch into the edge
  the list stands at (no glide), notches adding up and a notch back,
  50 rows prepended during a glide keeping the shown row where it was
  drawn, `remeasure` and `remeasure_items` not ending it, a notch up into
  rows not measured yet going its whole way and a notch back over them
  clamped, not eaten, the wheel's chatter during a glide up over rows not
  measured added rather than clamped, a fling easing into the end of a
  measured list and a
  small notch back held two frames by the leaving-edge hold, the same hold
  at the end of a list that follows its tail, a notch back a few
  pixels before a fling reaches either edge turning it around, each of the
  nine writers ending a glide where it put the list (and for `scroll_by`,
  `scroll_to`, `scrollbar_drag_started` and an autoscroll, which put it
  there at once, a notch dispatched after them and before the next frame
  gliding from there), a list following its
  tail at a scale of 1.5 and 144 Hz glided away and back while a row is
  appended (it lands on the new end, still following), a bottom-aligned
  list, reduced motion, Ctrl and precise scrolls, switching to `Instant`,
  the list or window gone, the trace, what a settled glide leaves for the
  next, wheel acceleration (off unless set: ten notches a frame apart over
  a list 400 px high glide 1000 px, or 1095.5 px with it on, the reference
  model's number), and a glide's frames compositing the
  list's scroll layer and drawing what a window without layers draws, at
  scales of 2 and 1.5. On every frame of the glides these two files draw
  with and without scroll layers, they also check that the frame ran the
  glide's tick alone (an animation frame asked for would add a callback),
  was not a refresh and was drawn at most once, and that both windows hit
  test alike. A notch of three lines over rows with hitboxes, hover held
  as the app has it, draws 10 frames at 60 Hz and composites every one
  after the two that promote the area or list (a promoted list every one;
  a promoted div all but at most one, a repaint that by the policy's code
  is a scroll showing what the layer had not painted of the test's 100 px
  area, not traced), and a click after each frame reaches the row drawn
  under it, the same row with layers as without. The windows drawn with
  and without layers share the test's clock, so each glide there starts
  after a pause longer than a spin's, for both to glide afresh.
  `smooth_scroll_window.rs` checks what a glide does to its window: hover
  held still under a still pointer through a glide of three notches (no
  row's `on_hover` heard, in a div and in a list), the window drawn again
  exactly once 110 ms after the glide settles, where the row under the
  pointer hears it and the row it left hears that, a glide ended by code
  while its notch's freeze still holds drawn again once by that notch's
  timer, a pointer that moves during a glide hovering at once, and nothing
  left once the last glide
  settles, ends with its list or goes with its window (no next-frame
  callback, no tick, no list in `LIVE_LISTS`), with a div and a list of one
  window gliding at once and two windows gliding on their own.
  `smooth_scroll_pointer.rs`: a pointer moving over a list's rows all
  through a glide of 4 notches has the rows painted again for input once,
  not on every frame, with no demotion, and the next glide composites the
  layer again.
  `fast::layers::hover_freeze` times its freeze on the real clock and the
  glides run on the test's, so these tests sleep 110 ms where a freeze must
  run out. `cargo test -p gpui_windows --lib bisim::wheel_settings`: the
  SET actions Windows sends for the wheel's lines and characters are seen,
  other settings' are not, nor the GET actions.
- Bisim Glide: `cargo test -p gpui --features test-support --lib
  bisim::tests::glide`, in model seconds with no window. One notch's frames
  at 60, 144 and 240 Hz, its speed and end, and other distances; exact
  landing for 1 to 20 notches 8 to 300 ms apart; never back and never past
  the target in random runs, with edges and finer wheels too; notches
  before a late first frame (each frame moving on, the first no earlier
  than the last plan's start); the speed continuous at every carry; push and carry durations and settle times; a
  brake, a catch, a brake cutting queued travel, and the chatter rule at 19
  and 21 ms; the soft landing at an edge and a range shrinking under a
  fast spin; no device pixel stepping back at 144 Hz at scales 1 to 1.75,
  and as many pixel turns as the motion turns; the first frame whatever
  the notch's phase, and a notch's time between two frames; the cadence
  kept and dropped across glides, and kept by a retarget; the wheel rate
  and acceleration (totals, a short pane, resets, a free spin under the
  lead bound); finite values for plans of next to no time, tiny and huge
  distances, and both axes at once. `tests/glide_reference.txt` holds 50
  seeded random sequences (gaps of 1 to 300 ms, distances of 1/8 to 7
  notches, edges, ranges that shrink, reversals, chatter, acceleration on
  and off, fast spins that reach the lead bound) with a reference model's
  positions every 10 ms: the glide gives
  the same within 1e-6 px, and the same kind of plan at every notch. The
  reference model is a scratch simulation kept outside this repository.
- Performance monitor: `cargo test -p gpui --features test-support --lib
  bisim::tests::monitor`. First the gate everything an app builds on
  `part()` rests on (`a_part_draws_as_its_element_alone_with_the_monitor_off`,
  `_on` and `_as_the_monitor_turns_on`): seven windows driven in step
  through thirteen frames (the first; the host built again around a nested
  view drawn from last frame; the nested view built again alone; a scroll;
  three frames of the pointer's wheel, which give a scrolling `div` and a
  `list` a scroll layer, painted into on the first and composited on the
  next two; the nested view built again inside the layer; one more wheel; a
  key; the host built again over the layer), with each shape Bisim's app
  wraps (an entity view, cached or not; a scrolling `div` with an id; a
  `list`, and a `list` in a window with accessibility off, as a list keeps
  its layer only then; content under `deferred` and `anchored`, the part
  around the `deferred` element and inside it; a focus handle with a key
  context and a key listener), left to right and right to left, the monitor
  off, on, and turned on partway (from the frame after the layer was
  painted, as opening the monitor does while windows draw). The windows
  with `part()` around the element as built, around the element
  erased first, around a part around the element erased first, and inside
  a plain delegate (which draws the part through its `Element` methods)
  draw in every frame what the window without it draws: the scene and
  hitboxes, what was painted with each composited layer's tiles replaced by
  the content they hold (`Window::painted_primitives`, which the scene does
  not show on a composited frame), the layout node count, the
  dispatch tree (parents, key contexts, focus, views, listeners), the
  accessibility tree, the layout counters (views built and drawn from last
  frame, nodes created and carried over, style and child writes,
  measurements, lines shaped, layer frames composited and painted, tiles
  dirtied) and the key heard. Two wrappers that are not
  transparent are each caught: a `div` around the element (by the layout
  nodes) and a plain delegate around the element erased, boxed again (by
  the dispatch tree). The window without parts is checked to draw what the
  frames are for (the nested view drawn from last frame, then built again
  alone, where the shape allows it; the key heard; the scrolling `div`'s
  and the list's layer painted into before the monitor turns on and
  composited after, so the layered frames are compared), and on, the parts
  were timed, in the windows with parts only. Then: off by default, no window's
  timing changed; on, each window times from its next frame, one opened
  later too, and keeps its frames from the frame after; off, the recorder
  goes at once and each window the monitor turned timing on in turns it off
  at its next frame, a window that closes first not waited for; a window
  timed by `Window::reset_layout_stats` before keeps its timing; resumed
  before a window drew, the monitor still turns its timing off later; the
  frames kept add up to `Window::layout_stats` over them, and `counters`
  gives the same numbers; a window keeps its last 240 frames; a present is
  timed and given to the frame before it, and one with no frame before it
  counts on its own; a renderer's reports add up for the window whose atlas
  they name (frames, drops and passes summed, its last 240 frames kept in
  order, a frame read late before the one read with it, the memory unknown
  until counted, then replaced only when counted) and go with the window,
  and nothing is kept off; a renderer on another adapter starts its frames
  and their counts again, the old device's drops left out and its passes
  still adding up; a present's call to the swap chain is the one its
  renderer reported inside it, its time and its cycles added to the
  window's presents and given to the frame before it, its time never more
  than the present took and its cycles raw, none with no report, with a
  report that could not read the cycles or from a report published outside
  a present, and a sum of cycles stopping at the most a count holds; the
  presents a display can show (`ShownFrames`, 2026-12-10): presents once a
  refresh, each 2 ms early or late against the refreshes, at 60 and 144 Hz,
  all count whole and each second reads its refreshes; 109 a second on a
  60 Hz display count 60 a second (61 the first, with the frame kept to
  spend); 40 presents 8 ms apart after a pause count 19 to 21.5; presents a
  refresh or more apart count whole, as every present with no refresh
  interval read or a zero one, and one with an interval after them starts
  with two to spend; a present read before the last finds nothing; over
  every stretch of 400 presents 0 to 30 ms apart, at 60, 144 and 280 Hz, the
  count is never more than the refreshes spanned and 2; a display that
  changes its rate counts each present at its own; and a window's presents
  count at its display's refresh as its frames read it (the test display's
  60 Hz: three back to back show two, one two refreshes later another); the
  glass passes and every
  pass add up; a part's own time leaves out the parts in it and the layout solve in
  it (an outer part spending 2 ms of its own around an erased inner part
  holding a list whose rows' measurements take 1 ms each in the layout
  solve: the two parts and the layout come to no more than the frame's
  work, which fails if either is not taken out); a view built again alone
  counts to a part inside it and not to one around it; a part inside a
  `deferred` element counts its draw and one around it does not; a window
  whose layout solve is not timed yet (its first frame after the monitor
  turned on, a resume after a pause included) counts to no part, and from
  its next frame its parts are timed with the layout solve taken out; an
  erased part is found by its element's type (`AnyElement::downcast_mut`),
  wrapped once or twice, erased first or not; off, an erased part around an
  element erased first is that same allocation, where on it takes a slot of
  its own; a window's frame memory is the app's element arena (the same
  from another window) and its two scenes, which grow by at least 3000
  quads' room once it draws 3000 squares, where the other window's do not.
- Performance monitor, the renderer: `cargo test -p gpui_windows --lib
  bisim::monitor`, offscreen on WARP and on each hardware adapter of the
  machine (here an RTX 3080 Ti and an Intel UHD 770), the monitor forced on
  for the test's thread alone (other tests draw on other threads at the same
  time). A frame read three frames after its present, with its shapes, text
  and pictures each timed and nothing dropped, and every frame after read in
  turn; the pre-pass opening the frame as shapes; a frame due before the GPU
  had it (read before it was handed over) kept in its slot, not dropped,
  and read whole with its shapes as the next frame begins there once the
  GPU has finished, then reported at that frame's present, and one due and
  still not finished as the next frame begins dropped then (here WARP,
  NVIDIA's and Intel's drivers all gave it not ready when due; a driver
  that hands work over by itself may have finished it, and it is read when
  due, so the test needs one driver that does not); without a device (no
  driver gives a disjoint clock on demand), a clock or timestamp not ready
  read as not ready, and one failed, a disjoint clock, no frequency and
  timestamps going back each failing the frame, never read as nothing, and
  spans counted to their kinds at the clock's frequency; at most
  33 queries a frame, the rest of a frame past its last timestamp but one
  counted as other, and four times as many for the ring; off, no ring and no
  query, and turned off, every query freed at the next present (only the
  test's own reference left) and a frame left open ended; the timer on a
  second device making its ring again, its open frame ended and its frames
  in flight counted dropped, then read there as before (on two WARP
  devices, which every machine has); a scroll layer timed as its tile is
  rasterized and as it is composited, the window's shapes between, and its
  tile's bytes counted; a frame drawn and
  never presented ended by another window's first note on the same device,
  its owner dropping it and nothing left open; glass timed in its capture,
  blur and composite; the census at the first present (the atlas's first
  glyph and picture textures, 1 MiB and 4 MiB, glass's textures, no surfaces
  offscreen), not again within a second, with the adapter's id and the
  software flag on WARP alone; a rounded clip group's content, drawn without
  the depth buffer, timed as shapes and not as a scroll layer; and the open
  frame known by the window's `atlas_key`. Without a device, the present
  guard's call is its two marks' difference, raw (no call when either
  reading of the cycles failed or they went back); and the marks around a
  spin that lasts until the thread has run a million cycles of its own read
  at least those and, on x86_64, never more than the time stamp counter's
  ticks around them, bounds that hold however long the thread waits for a
  processor while other tests and builds run (a share of the ticks, as it
  once also asserted, does not: here it fell below 1% with the processors
  oversubscribed).
- `cargo run --release --example bisim_run_size -p gpui`: messages as Bisim
  draws them, each before (every run at the text's size) and with inline
  code at 0.85 and the edited mark at 0.67, a wrapped one with every caret
  stop drawn, and a run sized up; a click puts a caret and names its byte.
  It takes the app's Inter and Vazirmatn from `BISIM_FONTS_DIR` or
  `../desktop-native/crates/app/assets/fonts`.
- `cargo run --release --example bisim_rtl -p gpui`: a right-to-left chat
  window. `BISIM_RTL_DIRECTION=ltr` starts it left to right, and
  `BISIM_RTL_TOGGLE_AFTER_MS=<ms>` switches it once at run time. Clicking a
  link in a message shows what was clicked in the header. Its last input is
  Persian first under `.text_direction(TextDirection::Ltr)`: it starts on the
  left and reads left to right, which exercises the `Window::with_text_style`
  path an input that shapes its own line takes.
- `bisim_glass`, `bisim_run_size` and `bisim_rtl` set `TextStart::Paragraph`,
  as Bisim's app does, so their paragraphs start on their own side.
- Keystroke details: `cargo test -p gpui --features test-support --lib
  bisim::tests::keys`: a key-down's held flag, its preference for
  character input and the physical key its platform named reach every
  interceptor and observer; a named key goes to the one key-down it was
  named for, not to a queued key-down dispatched before it, another
  dispatched inside it, nor one after; a lone
  modifier's keystroke carries none of the three; the lock keys' key-downs
  off until asked. `cargo test -p
  gpui_windows --lib bisim::keys`: the number pad named by virtual key with
  Num Lock on and, by the extended-key flag, with it off; the arrows and
  the keys above them, the main Enter, digits, letters and function keys
  not named; the three lock keys named, and only they made key-downs of.
  The key-downs themselves need a real window and a real key press: not
  run.
- The hover after a view change: `cargo test -p gpui --features test-support
  --lib fast::tests::pointer`: a row shown under a still pointer laid out
  with its rest text colour, then with its hover one in the frame asked for,
  and nothing asked after; a tab that dropped its hover style while chosen
  muted in the frame asked for once it is not; a hover style that moves its
  element off the pointer corrected once, then at rest; the gpui-kit#4072
  overlay's row hovered in the frame asked for, without a refresh.
- Picture edges: `cargo test -p gpui_windows --lib atlas_gutter` (the
  gutter repeats the edge; only pictures get one) and `cargo test -p
  gpui_windows --lib a_picture_drawn_larger` (on Direct3D 11, hardware or
  WARP): a clear picture and an opaque one packed beside it, each drawn
  7.5 times its size at 10.2 px, the clear one shows nothing of the opaque
  one (without the gutter its corner pixel took red 16) and the opaque one
  is red to its edge pixels.
- Spaces in Persian text: `cargo test -p gpui_windows --lib
  bisim::neutrals`: the stretches found beside Persian letters (across a
  bidi control, not between Latin words or digits); What's New's line at
  14 px 279.88 px wide marked, as Chrome 158 lays it out in Vazirmatn, and
  281.36 px plain, as Chrome with Inter named first; "در حال اتصال…" and
  "در حال اتصال مجدد…" as wide as Chrome's to 0.1 px; the marked line's
  glyphs where HarfBuzz places the whole sentence right to left; Latin lines
  as wide marked as plain; the marked family spaced or sized still marked
  (Latin as wide as plain Inter's in the same variant, the Persian line
  narrower), and plain Inter shaped after it keeping Inter's spaces.
- Underlines: `cargo test -p gpui_windows --lib bisim::underline`: a
  Persian and an English line of Inter (Persian from the app's Vazirmatn)
  at 14 px on a 20 px line underlined 1 px under the baseline worked out
  from their ascent and descent (the formula's own, not the painted
  glyphs' or Chrome's), the Persian line's descent over 5 px.
- Kerning: `cargo test -p gpui_windows --lib bisim::kerning`: Inter's "Te"
  (Bold and Regular), "Yo" and "rv" at 24 px kerned by what Chrome 158 gives
  each pair, to 0.02 px, Create Server's English title as wide as Chrome's
  to 0.5 px and its subtitle's first line to 0.1 px, and `kern` 0 keeping
  the plain advances; with Inter from Bisim's
  app beside this repository (or `BISIM_FONTS_DIR`), skipped without it.
- Toasts: `cargo test -p gpui --features test-support --lib
  bisim::tests::toast`: no look outside `with_look`, the look inside it,
  the outer one back after a nested call and after a panic inside it.
  `cargo test -p gpui_windows --lib bisim::toast`: `file_uri` with a space
  and a Persian folder; `parts` for a picture, a round one, a toast that
  stays with and without buttons of its own, and no look; and `dress` on a
  WinRT `XmlDocument` of the toast's shape, read back with `GetXml`: nothing
  added without a look, the scenario, the picture and the Dismiss with one.

## Known gaps

- Decorations: `paint_line` ends an underline or strikethrough still open
  after a line's last glyph at the first row's offset plus the line's
  width, as upstream does. In a wrapped line aligned right or centered, one
  reaching the end of a last row narrower or wider than the first is drawn
  to the wrong x (read from the code, not seen on screen: a link underlined
  under the pointer at the start of a wrapped Persian paragraph's last row
  would show it). The fix would be the background's
  (`bisim::decorations::last_row_end_x`).
- Dragging (`bisim::drag_select`): a ligature is one glyph cluster, so a
  drag's end inside the «لا» of «سلام» takes both its letters or neither;
  the browser divides a ligature's width between its letters and can stop
  between them («سل»). Splitting the cluster here would also need half a
  glyph's background painted, which `paint_line_background` paints per
  glyph. Seen in the browser's six drags ending there; every other drag it
  ran selected alike.
- Hit testing: at an x exactly on a caret stop, `ShapedLine::index_for_x`
  still answers from the boundaries there (#57239's rule, which its tests
  keep), which where runs meet can be the character on the other side of
  the stop or beyond it, not the cluster that begins at that x. Any other x
  answers from the cluster covering it. Read from the code (an independent
  review), not seen: a pointer lands on a glyph's exact edge only by chance.
- Keystroke details: only Windows names a physical key, and only the
  number pad's keys and the three lock keys. Asked for, a lock key's
  key-down has no key-up; Ctrl and Pause is Windows' Break (`VK_CANCEL`),
  not Pause. A key-down deferred because
  the app was borrowed when Windows sent it (`fast::misc::reentrant_window`)
  is dispatched later, without its physical key; a queued key-down of the
  same keystroke dispatched just before the named one (the row's 8 before
  the pad's) would take it. What a person pressing keys gives was not seen:
  a real dead key and the key after it, the number pad with Num Lock off,
  and Shift with the number pad (Windows is said to hand it over as with
  Num Lock off, Shift released, so `modifiers.shift` may be clear).
- Smooth wheel: `ListState::reset`, `scroll_to_end`, `set_follow_mode`,
  `scroll_to_reveal_item` and `set_offset_from_scrollbar` leave where the
  list goes to its next layout, so a notch dispatched after one of them and
  before the next frame glides from where the list stood before them, not
  from where they put it.
- Smooth wheel: the first frame after a pause is credited to a vblank by a
  margin measured at 140 Hz on one machine (`FIRST_FRAME_DRAW`); a new
  trace with no doubled first step was not taken. The last check, a trace
  of Bisim's app taken while the machine was under load, found 2 to 11
  presents a run that repeated a period (as the trace's present times show
  it), where the same check had found none before the
  last round of fixes, which brought this margin and the pointer fix
  (`glide_bypasses`). It put them down to the margin; that was not
  confirmed. Neither fix was seen on screen (the app's window was
  offscreen): not the first frame after a pause, nor a list gliding under a
  moving pointer. To check: `BISIM_SCROLL_TRACE` on an idle machine at 144
  and 60 Hz. Waking the next
  frame after an early `DwmFlush` a whole interval later (`gpui_windows`'
  `vsync.rs`, `fast/frame_schedule.rs`) is unchanged.
- Smooth wheel: a pointer moving over a gliding div's content still has
  the div's layer painted again before each move until the policy demotes
  it, as under `Instant` (see [Smooth wheel scrolling](#smooth-wheel-scrolling)).
- Smooth wheel: a fast glide toward either end of a `list` whose rows that
  way were not all measured when its notch came has no bound that way
  (`ListBounds`: the end's needs `exact_down`, the start's `exact_up`,
  unless the notch turns the glide around), and is not bound for the end
  either (`to_end` is decided at the notch alone), so when that end is
  measured mid-glide with the target still past it, the glide stops there
  at speed, without the soft carry into an edge (`T_EDGE`) that "Edges are
  reached softly" describes. Read from the code; not seen on screen.
  Bringing the target to that end once it is measured, with that carry,
  changes how a fling ends, so it waits for a look on screen.
- Smooth wheel: in Bisim's app, frames of a glide over the message list
  took 4.6 to 5.8 ms at the 99th percentile, against a budget of 3.5 ms,
  measured while the machine was under load. Not measured idle, at 60 Hz,
  at 150% scale or on a slow machine.
- Smooth wheel: a glide over Bisim's message list that the scroll trace
  counts as `composite` still renders about 46 of the rows its layer holds
  again on every frame, and paints them again (measured 2026-12-10 at
  280 Hz, a channel of 321 messages, wheel turns posted at a person's pace:
  a frame's work about 5 ms at the median and 6.3 to 6.6 at the 95th
  percentile, the main thread 97% busy). Each row reads GPUI Kit's `WindowSelectionState`, which
  Kit's `TextSelectionLayer` updates as it is prepainted, every time the
  view around it (Kit's `Root`) is drawn again, and an update while the
  window draws is a write (`fast::dependencies::note_update`), so
  `changed_rows` finds every row changed. `Root` is drawn again on every
  frame any view inside it is: its splice falls back when a deferred draw
  lies outside the dirty views (`splice_layout`), and Kit's toasts are
  always deferred. With Kit reading that state before it updates it (tried
  in a local copy of Kit, its own repository, and not kept), the rows
  rendered a frame fell from 46 to 0.02 and a frame's work from 5.0 to
  1.3 ms at the median.
  Letting a splice copy a deferred draw outside its gaps when nothing it
  read changed would end it here too, but that decides what popups and
  toasts show from one frame to the next, and was not tried.
- Smooth wheel: in Bisim's app, the conversation list and the Settings
  pages were not seen compositing while they glide. Since an image
  cache's lookup is asked through `fast::dependencies::query`, a glide over
  the conversation list no longer repaints for content changes, but a short
  list was only seen promoting its layer and repainting, and a long list
  and the Settings pages were not traced again. The cause is not known.
- Smooth wheel: only a mouse wheel glides. A scroll an app makes for a key
  (arrow keys, Page Up, Page Down) does not, nor do the scrollers GPUI
  Kit's `ScrollBounce` wraps, which take the wheel themselves; gliding
  either was left for later.
- Smooth wheel: a window that is not active draws at most one frame per
  `inactive_frame_interval` (33 ms by default) unless input comes fast
  enough to count as high-rate, and nothing in that throttle
  (`inactive_without_high_rate_input` in `window.rs`) knows about a glide,
  so a wheel over a window that is not active may glide at that rate. Read
  from the code; not seen on screen.

- For a wrapped line with right-to-left text, `WrappedLineLayout`'s
  `unwrapped_layout` is its rows laid end to end, each in visual order, and a
  wrap boundary's glyph is the row's leftmost glyph, not its first character.
  Through `WrappedLine` (its shadows), `TextLayout` and the hitboxes this is
  accounted for. Code that reads the `WrappedLineLayout` directly is not: its
  own `index_for_position` and `position_for_index` (reached through
  `TextLayout::line_layout_for_index`). GPUI Kit's textarea does not read
  it: it wraps and shapes rows itself (see GPUI Kit above).
- Mirroring does not reach elements that build their own `Style` beyond
  `list` and `anchored`: `canvas`, `surface`, `container_query`,
  `image_cache`, the `Text` element's node (a leaf, so only its own margins
  would matter), and GPUI Kit's `positioner`, `plot` and `inline_object`. A
  `canvas().ml_2()` does not mirror. GPUI Kit's positioner places popovers
  from its own global direction, not this branch's (see GPUI Kit above).
- A forced `text_direction` reaches an element that shapes text itself (an
  input) through `Window::with_text_style`, and in a deferred draw or a
  nested view built again on its own through the stack put back there. It
  is not part of a measurement's cache key beyond `fast::text`'s own
  comparison.
- The fast path for the window's direction: until an element sets a direction
  or text direction, both are read without resolving the text style; a
  direction pushed with `Window::with_text_style` directly, without an
  element, is not seen for layout until some element sets one.
- An in-place `anchored` menu in a block (not flex) container sat 30px lower
  in a right-to-left window than in a left-to-right one: Taffy's static
  position for an absolute child of a right-to-left block. Observed, not
  investigated; the example uses a flex container.
- Horizontally scrolling containers in a right-to-left subtree overflow to
  the left, where upstream's scroll offsets (never positive) cannot reach.
- `anchored().position(point)` keeps its window point: only the anchor corner
  flips. `anchored().attach(target, corner)` mirrors fully.
- Truncation and `line_clamp` with an ellipsis were only checked by eye, in
  the example: a truncated Persian channel name and a Persian message
  clamped to two lines put the ellipsis on the left. Since 2026-12-11 a
  Persian paragraph clamped to two lines is checked to end in an ellipsis
  within its rows (`fast::tests::truncation`, on the test text system, not
  DirectWrite).
- Isolates go to the platform as embeddings: the glyph a neutral character
  right next to an isolate gets (a bracket's mirroring) follows the
  embedding, while where it goes follows the isolate. An embedding left open
  inside an isolate is not closed by its PDI, which is the isolate's PDF
  now. UAX #9's own order is used only for a line with isolates or a
  right-to-left line with a tab; other lines keep the shaper's order.
- Only Windows (DirectWrite) was built and run. The embeddings that give a
  paragraph its base direction should work with CoreText and cosmic-text,
  which implement UAX #9 explicit embeddings, but macOS, Linux and the web
  were neither compiled nor run.
