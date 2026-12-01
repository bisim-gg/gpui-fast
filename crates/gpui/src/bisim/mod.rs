//! Everything Bisim adds to gpui-fast lives under this module: right-to-left
//! text and layout (Persian), the glass material (`glass`), run sizes
//! (`run_size`) and where a tooltip stands (`tooltip`).
//!
//! gpui-fast is a fork of Zed's GPUI that keeps merging upstream; Bisim's
//! fork keeps merging gpui-fast the same way. So this module follows
//! gpui-fast's own rule for `fast/` (see `docs/upstream-sync.md`): the logic
//! lives here, one file per topic, and the files we share with upstream only
//! call into it, naming it by its full path (`crate::bisim::bidi::...`).
//! Every upstream file Bisim changes, and why, is listed in `docs/bisim.md`.

pub(crate) mod bidi;
pub(crate) mod decorations;
pub(crate) mod direction;
pub(crate) mod glass;
pub(crate) mod line_notes;
pub(crate) mod reorder;
pub(crate) mod run_size;
pub(crate) mod text_direction;
pub(crate) mod text_hit;
pub(crate) mod tooltip;

#[cfg(test)]
mod tests;
