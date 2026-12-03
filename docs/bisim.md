# Bisim's changes: right-to-left text, layout and fonts, run sizes, and glass

Bisim (بی‌سیم) is a chat app whose first language is Persian. Its fork of
gpui-fast adds what GPUI lacks for that: bidirectional text (Unicode UAX #9)
and right-to-left layout. This page lists every file of gpui-fast that the
fork changes and why, so that merging gpui-fast (and through it Zed) knows
where the conflicts will be. It also adds a glass material, an element's
background showing what is painted behind it blurred, as iOS draws its
controls ("Liquid Glass"); see [Glass](#glass); and a text run in a size of
its own, smaller inline code inside a line; see [Run sizes](#run-sizes). It follows gpui-fast's own rule for `fast/`
(`docs/upstream-sync.md`): Bisim's code lives in `crates/<crate>/src/bisim/`,
one file per topic, and files we share with upstream only call into it,
naming it by its full path (`crate::bisim::bidi::...`).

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
  bidi level and mapped to its cluster's byte index in any order, so Persian,
  Arabic and Hebrew runs are no longer drawn reversed.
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
  selection; between two x positions where runs meet it takes the
  boundaries one character apart, as hit testing does, so selecting a Latin
  word in a Persian line no longer takes in the spaces on either side) and `WrappedLine::{index_for_position, closest_index_for_position,
  position_for_index, x_ranges_for_range}`. They shadow the `LineLayout` and
  `WrappedLineLayout` methods of the same names, which a `ShapedLine` or
  `WrappedLine` reaches through `Deref`, so upstream's call sites get them
  without a change. A bare `LineLayout` has no text and keeps upstream's
  glyph walk. Text without right-to-left characters answers exactly as
  upstream does. Where runs meet and several boundaries share an x, the
  character between two x positions is taken from the pair of boundaries one
  character apart (#57239 took the first of each, which can be a run's other
  end).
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
- **Decorations** (Zed PR #57240, closed unmerged upstream): underline,
  strikethrough, background and text color are looked up by each glyph's byte
  index instead of walking the decoration runs in glyph order. Bisim kept the
  underline handler's byte range (newer than #57240) and gpui-fast's glyph
  painting hooks.
- **Hit testing aligned text** (`bisim::text_hit`): a line is painted at an
  offset its alignment gives each row, which upstream's hit testing never took
  off; with Persian aligned right by default, a click on a link in a wide or
  wrapped Persian message missed. What decides the alignment is noted per
  `TextLayout` as the text prepaints, and `TextLayout::index_for_position` and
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
- **Alignment** (`bisim::direction::line_align`): `TextAlign::Left`, the
  default, is the start of the paragraph: the side its first strong character
  reads from (`dir="auto"` with `text-align: start`, as Bisim's web app styles
  messages; decided with the lead), so a Persian paragraph aligns right even in
  a left-to-right window and an English one left even in a right-to-left
  window. A forced `text_direction` decides the start instead. Text with no
  strong character (digits, punctuation) starts where the layout does.
  `TextAlign::Right` is the end of the layout direction and mirrors to the
  left in a right-to-left subtree.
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
- **The app's fonts as fallbacks** (`gpui_windows::bisim::app_fonts`, Windows
  only): DirectWrite draws a character the chosen font lacks in a fallback
  font, and upstream looks `Font::fallbacks` up among the system's fonts
  only, so a family the app embedded could never be one. Now a font's
  fallback is the families in `Font::fallbacks` (the app's fonts first, then
  the system's), then every other family the app loaded, in the order it
  loaded them, then the system's. Bisim asks for Inter and gets Persian from
  its embedded Vazirmatn instead of Segoe UI. It matters for more than the
  letters' shapes: GPUI centres a line's glyphs on its ascent and descent,
  which DirectWrite takes from the fonts the line's glyphs come from.
  Vazirmatn's descent is deep (1100 of 2048 units, for Persian letters), so
  Latin text drawn in Vazirmatn sat about 0.15 em above the middle of its
  line; Inter's ascent less its descent is its capital height, so a
  capital-letter label is centred exactly. While the app has loaded no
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

## New public API

All of it exported from `gpui.rs` or defined in `bisim/`:

- Glass (`bisim::glass`): `gpui::Glass` (`blur`, `saturation`,
  `brightness`, `refraction`, `refraction_width`, `rim`; `Glass::regular`,
  `Glass::clear`, `Glass::is_visible`) and its `GlassRefinement`,
  `Style::glass` and `StyleRefinement::glass`, and the `gpui::GlassStyled`
  trait, implemented for every `Styled`: `backdrop_blur`,
  `backdrop_saturation`, `backdrop_brightness`, `glass_refraction`,
  `glass_refraction_width`, `glass_rim` and `glass`. Hidden from the docs,
  for renderer crates: `GLASS_TEXTURE_BASE`, `GlassPass`, `GlassComposite`,
  `glass_pass`, `glass_sprites` and `is_glass_texture`.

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
- `gpui::TooltipPlacement { AtPointer, AbovePointer }`, a global
  (`cx.set_global(TooltipPlacement::AbovePointer)`); `AtPointer`,
  upstream's, is the default.
- `Font::size_adjust(scale)`: the font drawn at `scale` times the size of the
  text it is in, for a run in a size of its own ([Run sizes](#run-sizes)).
  Hidden from the docs, for platform crates: `gpui::bisim_sized_face` and
  `PlatformTextSystem::bisim_sizes_runs` (a method with a default body).
- `ShapedLine::x_ranges_for_range`, `ShapedLine::paragraph_direction`,
  `WrappedLine::x_ranges_for_range`, `WrappedLine::paragraph_direction` (the
  base a line was shaped with, forced or its own), and the bidi-aware shadows
  listed above.

`LineLayout`, `ShapedRun` and `ShapedGlyph` keep upstream's fields: GPUI Kit
builds them with exhaustive struct literals (`tab_stops.rs`, `inline.rs`), so
a new field there would break it; what Bisim keeps about a line lives beside
it (`bisim::line_notes`). `TextStyle` and `Style` gained fields; GPUI Kit
builds those with `..Default::default()` only. GPUI Kit 0.11.0 compiles
against this branch with its `gpui-fast` feature.

## Upstream files changed, and why

From gpui-fast's point of view each of these is upstream, `fast/` included.

| File | Change | Why |
|---|---|---|
| `crates/gpui_windows/src/direct_write.rs` | Zed PR #67281 verbatim: `DrawGlyphRun`, `StringIndexConverter`, `glyph_utf16_start_indices`, tests; `ClusterAnalyzer` removed | RTL runs were drawn reversed. Expect conflicts until upstream merges #67281, then take upstream's. |
| `crates/gpui/src/text_system/line_layout.rs` | #67281's `LineLayout::split_at` partition; hooks: `layout_line` shapes through `bisim::bidi::shape_line`, `layout_wrapped_line` passes the result through `bisim::bidi::wrap_logically`, and both first hand a line with a forced direction to `bisim::bidi::forced_line` / `forced_wrapped`; `apply_force_width_to_layout` is `pub(crate)` | base direction, logical wrapping, forced direction |
| `crates/gpui/src/text_system/line.rs` | #67281's test; `paint_line` and `paint_line_background` decorate by glyph index (#57240, an in-place rewrite of their decoration code); `ShapedLine::split_at` splits through `bisim::bidi::split_layout`; four one-line hooks resolve the alignment through `bisim::direction::line_align` | decorations and alignment |
| `crates/gpui/src/style.rs` | `Style::direction`, `TextStyle::direction` and `TextStyle::text_direction`, with their defaults | direction, inherited through the text style |
| `crates/gpui/src/styled.rs` | `Styled::rtl`, `Styled::ltr`, `Styled::text_direction`, forwarding to `bisim::direction::set` and `bisim::text_direction::set` (allow-listed, one hunk of 15 lines) | public API |
| `crates/gpui/src/elements/div.rs` | `compute_style_internal` ends with `bisim::direction::mirror_style` | mirrors every element style once, for layout and paint alike |
| `crates/gpui/src/elements/list.rs` | `bisim::direction::mirror_style` after each of the three places `List` computes its style | the list's padding and node mirror |
| `crates/gpui/src/elements/anchored.rs` | `pub(crate)` on `anchor`, `placement`, `offset` and `Placement`; `request_layout` calls `bisim::direction::mirror_anchored` and mirrors its own node's style (`bisim::direction::mirrored`); `prepaint` passes the children's offset through `bisim::direction::anchored_offset` | anchored corners flip; children placed from the right edge |
| `crates/gpui/src/elements/text.rs` | `TextLayout::wrapped_text` takes each row's first byte from `bisim::bidi::wrap_boundary_index`; `index_for_position` and `position_for_index` go through `bisim::text_hit::unaligned` and `position` | logical rows; alignment in hit testing |
| `crates/gpui/src/taffy.rs` | the Taffy style's `direction` from `bisim::direction::taffy_direction` | flex rows and grid columns run right to left |
| `crates/gpui/src/fast/layout.rs` | `layout_fingerprint` hashes the direction (`bisim::direction::hash_direction`) | retained layout nodes see a direction change |
| `crates/gpui/src/fast/text.rs` | `measure_text` shapes under the measured style's `text_direction` (`bisim::text_direction::ShapingDirection`); `shapes_as` compares it (`shapes_alike`); `prepaint_text` notes the alignment (`bisim::text_hit::note_alignment`) | forced direction; hit testing |
| `crates/gpui/src/fast/interactive_text.rs` | `insert_clickable_hitboxes` lays its stretches through `bisim::text_hit::clickable_stretches` | the hand shows over a link where it is painted |
| `crates/gpui/src/window.rs` | `Window::bisim_direction` field (`bisim::direction::WindowDirection`) and its initial value; `with_text_style` shapes under the refinement's `text_direction` while it is pushed; a deferred draw's prepaint shapes under its stack's (`ShapingDirection::follow`), and its paint puts its stack back (`bisim::direction::enter_deferred_paint`, emptied after by `leave_deferred_paint`) | the window's direction, and whether any element set one (until one does, the direction is read without resolving the text style, so a window that never mirrors pays nothing); forced direction for elements that shape themselves; direction inside popovers and menus |
| `crates/gpui/src/fast/splice.rs` | `Inherited` holds a `ShapingDirection` set in `enter_gap` from the gap's stack and dropped in `leave_gap` | a nested view built again on its own shapes with the direction around it |
| `crates/gpui/src/gpui.rs` | `mod bisim;` and `pub use` of `LayoutDirection` and `TextDirection` | module and public types |
| `crates/gpui/src/text_system.rs`, run sizes | `TextSystem::new` keeps the platform's text system behind `bisim::run_size::SizedFonts::wrap` | every call with a sized font id answers for its face scaled |
| `crates/gpui/src/platform.rs` | `PlatformTextSystem::bisim_sizes_runs`, `false` by default, `#[doc(hidden)]` | a platform says it lays a run out in its own size |
| `crates/gpui/src/fast/text.rs`, run sizes | `measure_inputs` passes the line height through `bisim::run_size::line_height` | a run sized up grows a relative line height |
| `crates/gpui/src/gpui.rs`, run sizes | `#[doc(hidden)] pub use` of `bisim::run_size::sized_face` as `bisim_sized_face` | for platform crates |
| `crates/gpui_windows/src/direct_write.rs`, run sizes | `layout_line_without_separators` takes each run's face from `bisim::run_size::face`, its size from `bisim::run_size::size`, sizes the first run once the line's metrics are read (`size_first_run`) and raises them for a larger run (`grown_metrics`); `bisim_sizes_runs` is `true` | DirectWrite lays a run out in its own size |
| `crates/gpui/Cargo.toml` | `unicode-bidi` dependency (already a workspace dependency of `gpui_wgpu`) | UAX #9 |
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
| `Cargo.lock` | `unicode-bidi` for `gpui` | build |

New files: `crates/gpui/src/bisim/` (`mod.rs`, `bidi.rs`, `decorations.rs`,
`direction.rs`, `glass.rs`, `line_notes.rs`, `reorder.rs`, `run_size.rs`,
`text_direction.rs`, `text_hit.rs`, `tooltip.rs`, `tests/`),
`crates/gpui_windows/src/bisim/` (`mod.rs`, `app_fonts.rs`, `glass/mod.rs`,
`glass/glass.hlsl`, `glass/tests.rs`, `run_size.rs`),
`crates/gpui/examples/bisim_rtl.rs`, `crates/gpui/examples/bisim_glass.rs`,
`crates/gpui/examples/bisim_run_size.rs` and this page. No crate was added
for glass or run sizes.

## When merging gpui-fast or Zed

- `direct_write.rs`: if upstream merged #67281, keep upstream's version. If
  it changed `DrawGlyphRun` otherwise, port the change onto #67281's loop.
- `line.rs`, `paint_line` and `paint_line_background`: upstream's decoration
  walk was replaced by a per-glyph lookup. Port any change upstream makes to
  how runs are decorated onto the lookup (`bisim::decorations`).
- `line_layout.rs`, `layout_line` and `layout_wrapped_line`: keep the
  `crate::bisim::bidi` hooks at their start and around upstream's shaping and
  wrapping.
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
  between the text system and the platform and forwards every method. A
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
mirrors as a whole, paragraphs keep their own direction as on the web, and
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

### How it is drawn

`Style::paint` paints two polychrome sprites whose texture ids lie in a
range no atlas allocates (`GLASS_TEXTURE_BASE`, `0xF800_0000`), the way
scroll layer tiles and rounded clips travel: a *capture* before the
element's drop shadows, whose bounds are the region the glass reads (its
bounds grown by three standard deviations, the bending and two pixels,
within its content mask), and a *composite* after them: the element's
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

## Tests

- `cargo test -p gpui --features test-support --lib bisim`: caret stops,
  splitting, logical wrapping, decorations, alignment, mirroring (a window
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
  (`tests/anchored.rs`). Most of the caret and split tests are #57239's and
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
  Persian line, a word moved by a tab keeping its spacing with a ZWNJ), and
  `bisim::app_fonts::tests` (Persian in an app-loaded font after a Latin one,
  a family named in `Font::fallbacks` first; they read
  `C:\Windows\Fonts	ahoma.ttf` and the repository's IBM Plex Sans).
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

## Known gaps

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
  clamped to two lines put the ellipsis on the left. Not tested otherwise.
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
