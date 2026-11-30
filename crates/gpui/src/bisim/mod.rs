//! Everything Bisim adds to gpui-fast for right-to-left text and layout
//! (Persian) lives under this module.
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
pub(crate) mod line_notes;
pub(crate) mod reorder;
pub(crate) mod text_direction;
pub(crate) mod text_hit;

#[cfg(test)]
mod tests;
