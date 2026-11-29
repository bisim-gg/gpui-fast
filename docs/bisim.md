# Bisim's changes: right-to-left text and layout

Bisim (بی‌سیم) is a chat app whose first language is Persian. Its fork of
gpui-fast adds what GPUI lacks for that: bidirectional text (Unicode UAX #9)
and right-to-left layout. This page lists every file of gpui-fast that the
fork changes and why, so that merging gpui-fast (and through it Zed) knows
where the conflicts will be. It follows gpui-fast's own rule for `fast/`
(`docs/upstream-sync.md`): Bisim's code lives in `crates/<crate>/src/bisim/`,
one file per topic, and files we share with upstream only call into it,
naming it by its full path (`crate::bisim::bidi::...`).

Where it differs from gpui-fast's rules: porting Zed's pull requests changes
upstream code in place (`direct_write.rs`, `line.rs`, `line_layout.rs`), and
there is a little new public API, listed below. `script/check-upstream`
therefore fails on this branch; the violations it reports are the entries of
this page. When this page was written it reported 20: the nine files Bisim
adds (`bisim/` in `gpui` and `gpui_windows`, and the example), and eleven
changed files, from the hooks that name `bisim` rather than `fast` to the
ported pull requests in `direct_write.rs`, `line.rs` and `line_layout.rs`,
and `div.rs` and `window.rs` going one and two lines over their allowlisted
budgets. Run it as `PYTHONIOENCODING=utf-8 python script/check-upstream` on
Windows: its report prints Persian test strings, which the console's code
page cannot.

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
  land where a right-to-left reader expects, and brackets mirror.
- **Caret mapping** (Zed PR #57239, closed unmerged upstream): caret stops for
  every character boundary, computed from the glyphs and the text, back
  `ShapedLine::{index_for_x, closest_index_for_x, x_for_index}`, the new
  `ShapedLine::x_ranges_for_range` (one x range per visual run, to paint a
  selection) and `WrappedLine::{index_for_position, closest_index_for_position,
  position_for_index, x_ranges_for_range}`. They shadow the `LineLayout` and
  `WrappedLineLayout` methods of the same names, which a `ShapedLine` or
  `WrappedLine` reaches through `Deref`, so upstream's call sites get them
  without a change. A bare `LineLayout` has no text and keeps upstream's
  glyph walk. Text without right-to-left characters answers exactly as
  upstream does.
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
- **Layout direction** (`bisim::direction`, ours): a window
  (`Window::set_layout_direction`) or an element subtree (`.rtl()`, `.ltr()`)
  lays out right to left, mirrored the way rtlcss mirrors a stylesheet. Flex
  rows and grid columns run right to left through Taffy's `direction`; the
  left and right sides of padding, margin, inset and border widths swap, as do
  the corner radii and box shadow offsets; an `anchored` element attached to
  a target or placed at a point anchors to the mirrored corner, and one placed
  where it is laid out keeps its anchor, since its layout is mirrored
  already. Direction is inherited like CSS
  `direction`: it rides in the text style, so deferred draws, retained views
  and splices carry it with no change of their own, and changing the window's
  direction redraws the window. `.ltr()` keeps a subtree (media controls, a
  waveform) left to right in a right-to-left window. Glyphs and images are
  never mirrored.
- **Alignment** (`bisim::direction::line_align`): `TextAlign::Left`, the
  default, is the start of the paragraph: the side its first strong character
  reads from (`dir="auto"` with `text-align: start`, as Bisim's web app styles
  messages), so a Persian paragraph aligns right even in a left-to-right
  window and an English one left even in a right-to-left window. Text with no
  strong character (digits, punctuation) starts where the layout does.
  `TextAlign::Right` is the end of the layout direction and mirrors to the
  left in a right-to-left subtree.

## New public API

All of it exported from `gpui.rs` or defined in `bisim/`:

- `gpui::LayoutDirection { Ltr, Rtl }`.
- `Window::set_layout_direction`, `Window::layout_direction`.
- `Styled::rtl`, `Styled::ltr`.
- `TextStyle::direction: Option<LayoutDirection>` (inherited; `None` is the
  window's), and through `Refineable` `TextStyleRefinement::direction`.
- `Style::direction: LayoutDirection` (the direction an element lays its
  children out in, resolved from the text style when its style is computed),
  and `StyleRefinement::direction`.
- `ShapedLine::x_ranges_for_range`, `ShapedLine::paragraph_direction`,
  `WrappedLine::x_ranges_for_range`, `WrappedLine::paragraph_direction`, and
  the bidi-aware shadows listed above.

`LineLayout`, `ShapedRun` and `ShapedGlyph` keep upstream's fields: GPUI Kit
builds them with exhaustive struct literals (`tab_stops.rs`, `inline.rs`), so
a new field there would break it. `TextStyle` and `Style` gained a field each;
GPUI Kit builds those with `..Default::default()` only.

## Upstream files changed, and why

From gpui-fast's point of view each of these is upstream, `fast/` included.

| File | Change | Why |
|---|---|---|
| `crates/gpui_windows/src/direct_write.rs` | Zed PR #67281 verbatim: `DrawGlyphRun`, `StringIndexConverter`, `glyph_utf16_start_indices`, tests; `ClusterAnalyzer` removed | RTL runs were drawn reversed. Expect conflicts until upstream merges #67281, then take upstream's. |
| `crates/gpui/src/text_system/line_layout.rs` | #67281's `LineLayout::split_at` partition; two hooks: `layout_line` shapes through `bisim::bidi::shape_line`, `layout_wrapped_line` passes the result through `bisim::bidi::wrap_logically` | base direction and logical wrapping |
| `crates/gpui/src/text_system/line.rs` | #67281's test; `paint_line` and `paint_line_background` decorate by glyph index (#57240, an in-place rewrite of their decoration code); `ShapedLine::split_at` splits through `bisim::bidi::split_layout`; four one-line hooks resolve the alignment through `bisim::direction::line_align` | decorations and alignment |
| `crates/gpui/src/style.rs` | `Style::direction` and `TextStyle::direction` with their defaults | direction, inherited through the text style |
| `crates/gpui/src/styled.rs` | `Styled::rtl`, `Styled::ltr`, forwarding to `bisim::direction::set` | public API |
| `crates/gpui/src/elements/div.rs` | `compute_style_internal` ends with `bisim::direction::mirror_style` | mirrors every element style once, for layout and paint alike |
| `crates/gpui/src/taffy.rs` | the Taffy style's `direction` from `bisim::direction::taffy_direction` | flex rows and grid columns run right to left |
| `crates/gpui/src/fast/layout.rs` | `layout_fingerprint` hashes the direction (`bisim::direction::hash_direction`) | retained layout nodes see a direction change |
| `crates/gpui/src/window.rs` | `Window::bisim_direction` field (`bisim::direction::WindowDirection`) and its initial value | the window's direction, and whether any element set one (until one does, the direction is read without resolving the text style, so a window that never mirrors pays nothing) |
| `crates/gpui/src/elements/anchored.rs` | `pub(crate)` on `anchor`, `placement`, `offset` and `Placement`; `request_layout` calls `bisim::direction::mirror_anchored` | anchored corners flip |
| `crates/gpui/src/elements/text.rs` | `TextLayout::wrapped_text` takes each row's first byte from `bisim::bidi::wrap_boundary_index` | a logically wrapped row's boundary glyph is its leftmost, not its first character |
| `crates/gpui/src/gpui.rs` | `mod bisim;` and `pub use bisim::direction::LayoutDirection;` | module and public type |
| `crates/gpui/Cargo.toml` | `unicode-bidi` dependency (already a workspace dependency of `gpui_wgpu`) | UAX #9 |
| `crates/gpui_windows/src/gpui_windows.rs` | `mod bisim;` (tests against DirectWrite only) | tests |
| `Cargo.lock` | `unicode-bidi` for `gpui`, and the `gpui-pre-*` compat versions the `bisim` branch's last commit bumped without updating the lock | build |

New files: `crates/gpui/src/bisim/` (`mod.rs`, `bidi.rs`, `decorations.rs`,
`direction.rs`, `tests/`), `crates/gpui_windows/src/bisim/mod.rs`,
`crates/gpui/examples/bisim_rtl.rs` and this page.

## When merging gpui-fast or Zed

- `direct_write.rs`: if upstream merged #67281, keep upstream's version. If
  it changed `DrawGlyphRun` otherwise, port the change onto #67281's loop.
- `line.rs`, `paint_line` and `paint_line_background`: upstream's decoration
  walk was replaced by a per-glyph lookup. Port any change upstream makes to
  how runs are decorated onto the lookup (`bisim::decorations`).
- `line_layout.rs`, `layout_line` and `layout_wrapped_line`: keep the two
  `crate::bisim::bidi` hooks around upstream's shaping and wrapping.
- gpui-fast's `docs/upstream-sync.md` step 5 (`fast/interactive_text.rs`
  follows `LineLayout::index_for_x`) applies here too: the hand cursor's
  hitboxes over links still follow upstream's glyph walk, not the bidi caret
  stops, so in right-to-left text they can disagree with where a click lands.

## Tests

- `cargo test -p gpui --features test-support --lib bisim`: caret stops,
  splitting, logical wrapping, decorations, alignment and mirroring (a window
  switched to right to left and back, retained layout included). Most of the
  caret and split tests are #57239's and #57240's, adapted. Note that
  `cargo test -p gpui --lib` without `--features test-support` does not
  compile on gpui-fast itself (`scene.rs` tests use `HitboxId::placeholder`,
  which is behind that feature).
- `cargo test -p gpui_windows --lib`: #67281's tests, and `bisim::tests`
  against DirectWrite itself (a Persian paragraph's base direction, the
  embedding taking no room, mirrored parentheses, a wrapped Persian paragraph
  reading from its top row down).
- `cargo run --release --example bisim_rtl -p gpui`: a right-to-left chat
  window. `BISIM_RTL_DIRECTION=ltr` starts it left to right, and
  `BISIM_RTL_TOGGLE_AFTER_MS=<ms>` switches it once at run time.

## Known gaps

- `TextLayout::index_for_position` and `position_for_index` (the `Text`
  element's hit testing, used by `InteractiveText` and text selection) ignore
  the text alignment. Upstream has the same bug, but only for text an app
  aligned right or centered; here every Persian paragraph aligns right by
  default, so clicking a link or selecting in a wide Persian `Text` misses by
  the alignment offset. This is worse than before for Persian and is the
  first thing to fix for message selection.
- For a wrapped line with right-to-left text, `WrappedLineLayout`'s
  `unwrapped_layout` is now its rows laid end to end, each in visual order,
  and a wrap boundary's glyph is the row's leftmost glyph, not its first
  character. Through `WrappedLine` (its shadows) and `TextLayout::wrapped_text`
  this is accounted for. Code that reads the `WrappedLineLayout` directly is
  not: its own `index_for_position` and `position_for_index` (reached through
  `TextLayout::line_layout_for_index`), the hand cursor hitboxes of
  `fast/interactive_text.rs`, and GPUI Kit's textarea, which reads
  `unwrapped_layout` and `wrap_boundaries` itself. GPUI Kit was checked to
  still compile against the structs, not to behave.
- Mirroring reaches elements whose style goes through
  `Interactivity::compute_style_internal`: `div`, `img`, `svg` and
  `uniform_list`. Elements that build their own `Style` (`canvas`, `list`,
  `surface`, `anchored`'s own node, `container_query`, `image_cache`, the
  `Text` element's node, and GPUI Kit's `positioner`, `plot` and
  `inline_object`) are laid out left to right and keep their sides: a
  `canvas().ml_2()` does not mirror.
- Caret stops are computed from scratch on every caret query (a UAX #9 pass
  and a sort per `x_for_index` call on a line with right-to-left text); an
  input that calls them in a loop should be watched.
- Until an element sets a direction with `.rtl()` or `.ltr()`, the window's
  direction is read without resolving the text style; a direction pushed
  with `Window::with_text_style` directly, without an element, is not seen
  until some element sets one.
- An in-place `anchored` menu in a block (not flex) container sat 30px lower
  in a right-to-left window than in a left-to-right one: Taffy's static
  position for an absolute child of a right-to-left block. Observed, not
  investigated; the example uses a flex container.
- Horizontally scrolling containers in a right-to-left subtree overflow to
  the left, where upstream's scroll offsets (never positive) cannot reach.
- `anchored().position(point)` keeps its window point: only the anchor corner
  flips. `anchored().attach(target, corner)` mirrors fully.
- An English paragraph in a right-to-left window aligns left, as Bisim's
  web app shows messages (`dir="auto"` with `unicode-bidi: plaintext` and
  `text-align: start`). The brief asked for the right edge by default; a
  label sized to its text (a flex item without `flex_1`) is not affected,
  but English text in a full-width box is. There is no switch to align a
  paragraph to the layout's start instead.
- A code editor that wants a left-to-right base for every line (a Hebrew
  comment at the start of a line) has no switch yet; base direction is always
  the first strong character's.
- Truncation and `line_clamp` with an ellipsis were only checked by eye, in
  the example: a truncated Persian channel name and a Persian message
  clamped to two lines put the ellipsis on the left. Not tested otherwise.
- Only Windows (DirectWrite) was built and run. The embedding that gives a
  Persian paragraph its base direction should work with CoreText and
  cosmic-text, which implement UAX #9 explicit embeddings, but macOS, Linux
  and the web were neither compiled nor run.
