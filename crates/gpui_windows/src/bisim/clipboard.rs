//! An opt-in clipboard for an offscreen Windows test. It starts empty,
//! keeps the whole item (including metadata) and dies with the process.
//! In particular an empty test clipboard must never fall back to Windows.

use std::sync::LazyLock;

use gpui::ClipboardItem;
use parking_lot::Mutex;

#[derive(Default)]
pub(crate) struct TestClipboard(Mutex<Option<ClipboardItem>>);

impl TestClipboard {
    pub(crate) fn read(&self) -> Option<ClipboardItem> {
        self.0.lock().clone()
    }

    pub(crate) fn write(&self, item: ClipboardItem) {
        *self.0.lock() = Some(item);
    }
}

fn for_test(offscreen: bool, mode: Option<&str>) -> Option<TestClipboard> {
    (offscreen && mode == Some("memory")).then(TestClipboard::default)
}

pub(crate) fn isolated() -> Option<&'static TestClipboard> {
    static TEST: LazyLock<Option<TestClipboard>> = LazyLock::new(|| {
        for_test(
            std::env::var_os("BISIM_TEST_OFFSCREEN").is_some(),
            std::env::var("BISIM_TEST_CLIPBOARD").ok().as_deref(),
        )
    });
    TEST.as_ref()
}

#[cfg(test)]
mod tests {
    use super::{ClipboardItem, for_test};

    #[test]
    fn only_the_explicit_offscreen_test_keeps_a_private_clipboard() {
        assert!(for_test(false, Some("memory")).is_none());
        assert!(for_test(true, None).is_none());
        assert!(for_test(true, Some("other")).is_none());

        let clip = for_test(true, Some("memory")).unwrap();
        assert_eq!(clip.read(), None);
        let first = ClipboardItem::new_string("one\tدو".into());
        clip.write(first.clone());
        assert_eq!(clip.read().as_ref(), Some(&first));
        assert_eq!(clip.read(), Some(first));
        let second = ClipboardItem::new_string("two".into());
        clip.write(second.clone());
        assert_eq!(clip.read(), Some(second));
        assert_eq!(for_test(true, Some("memory")).unwrap().read(), None);
    }
}
