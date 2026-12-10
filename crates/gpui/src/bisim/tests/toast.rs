use std::path::PathBuf;

use crate::bisim::toast::{ToastLook, current, with_look};

fn look(name: &str) -> ToastLook {
    ToastLook {
        picture: Some(PathBuf::from(name)),
        round: false,
        stays: true,
    }
}

#[test]
fn a_look_holds_only_while_its_notification_is_shown() {
    assert_eq!(current(), None);
    let seen = with_look(look("a.png"), current);
    assert_eq!(seen, Some(look("a.png")));
    assert_eq!(current(), None);
}

#[test]
fn a_look_inside_another_gives_the_outer_one_back() {
    with_look(look("outer.png"), || {
        with_look(look("inner.png"), || {
            assert_eq!(current(), Some(look("inner.png")))
        });
        assert_eq!(current(), Some(look("outer.png")));
    });
    assert_eq!(current(), None);
}

#[test]
fn a_panic_while_showing_gives_the_look_back() {
    with_look(look("outer.png"), || {
        let caught =
            std::panic::catch_unwind(|| with_look(look("inner.png"), || panic!("showing failed")));
        assert!(caught.is_err());
        assert_eq!(current(), Some(look("outer.png")));
    });
    assert_eq!(current(), None);
}
