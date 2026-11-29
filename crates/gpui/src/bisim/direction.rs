//! Layout direction: a window, or an element subtree, laid out right to left.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The direction an element and its children are laid out in.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum LayoutDirection {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left: rows, columns and sides mirror.
    Rtl,
}

impl LayoutDirection {
    /// Whether this is right to left.
    pub fn is_rtl(self) -> bool {
        self == LayoutDirection::Rtl
    }
}
