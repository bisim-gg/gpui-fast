//! Everything Bisim adds to gpui-fast lives under this module: right-to-left
//! text and layout (Persian), the glass material (`glass`), run sizes
//! (`run_size`), letter spacing (`letter_spacing`) and a run drawn on a box
//! of its own (`chips`), where a tooltip
//! stands (`tooltip`) and the smooth wheel (`smooth_scroll`), which glides
//! on Bisim Glide (`glide`), sampled when each frame will be on screen
//! (`frame_clock`), the performance monitor's core (`monitor`, exported as
//! `gpui::bisim_monitor`), what a keystroke event tells of its key press
//! (`keys`, exported as `gpui::bisim_keys`), and the pointer leaving a
//! window (`pointer`, exported as `gpui::bisim_pointer`), pixel snapping
//! as a browser snaps (`snap`), pictures of more than one frame woken
//! at their own pace (`moving_image`), and a system notification's picture
//! and whether it stays (`toast`, exported as `gpui::bisim_toast`).
//!
//! gpui-fast is a fork of Zed's GPUI that keeps merging upstream; Bisim's
//! fork keeps merging gpui-fast the same way. So this module follows
//! gpui-fast's own rule for `fast/` (see `docs/upstream-sync.md`): the logic
//! lives here, one file per topic, and the files we share with upstream only
//! call into it, naming it by its full path (`crate::bisim::bidi::...`).
//! Every upstream file Bisim changes, and why, is listed in `docs/bisim.md`.

pub(crate) mod baseline;
pub(crate) mod bidi;
pub(crate) mod center_scale;
pub(crate) mod chips;
pub(crate) mod decorations;
pub(crate) mod direction;
pub(crate) mod drag_select;
pub(crate) mod frame_clock;
pub(crate) mod glass;
pub(crate) mod glide;
pub mod keys;
pub(crate) mod letter_spacing;
pub(crate) mod line_notes;
pub mod monitor;
pub(crate) mod moving_image;
pub mod pointer;
pub(crate) mod reorder;
pub(crate) mod run_size;
pub(crate) mod smooth_scroll;
pub(crate) mod snap;
pub(crate) mod text_direction;
pub(crate) mod text_effect;
pub(crate) mod text_hit;
pub mod toast;
pub(crate) mod tooltip;

#[cfg(test)]
mod tests;
