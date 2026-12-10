//! A toast's picture and whether it stays, for `gpui::bisim_toast`: the
//! look an app gave the notification it is showing is added to the toast's
//! document as GPUI builds it (`toast_document`, one call). A picture is the
//! app logo's (`placement="appLogoOverride"`, cut to a circle when asked); a
//! toast that stays is a reminder (`scenario="reminder"`), which Windows keeps
//! on screen until it is acted on, with Windows' own Dismiss button when it
//! has no button of its own.

use std::path::Path;

use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::core::{HSTRING, h};

/// What a look adds to a toast, as plain data, so the rules are tested
/// without Windows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    /// `<toast scenario>`.
    pub scenario: Option<&'static str>,
    /// The picture's `src` and whether it is cut to a circle.
    pub image: Option<(String, bool)>,
    /// Windows' own Dismiss button, for a toast that stays with no button.
    pub dismiss: bool,
}

pub(crate) fn parts(look: &gpui::bisim_toast::ToastLook, has_actions: bool) -> Parts {
    Parts {
        scenario: look.stays.then_some("reminder"),
        image: look
            .picture
            .as_deref()
            .map(|path| (file_uri(path), look.round)),
        dismiss: look.stays && !has_actions,
    }
}

/// Adds the look of the notification being shown, if it has one, to its
/// document: the picture to `binding`, the scenario and a Dismiss button to
/// `toast`. Called before the toast's `<audio>` is added.
pub(crate) fn dress(
    document: &XmlDocument,
    toast: &XmlElement,
    binding: &XmlElement,
    has_actions: bool,
) -> windows::core::Result<()> {
    let Some(look) = gpui::bisim_toast::current() else {
        return Ok(());
    };
    let parts = parts(&look, has_actions);
    if let Some(scenario) = parts.scenario {
        toast.SetAttribute(h!("scenario"), &HSTRING::from(scenario))?;
    }
    if let Some((src, round)) = &parts.image {
        let image = document.CreateElement(h!("image"))?;
        image.SetAttribute(h!("placement"), h!("appLogoOverride"))?;
        image.SetAttribute(h!("src"), &HSTRING::from(src.as_str()))?;
        if *round {
            image.SetAttribute(h!("hint-crop"), h!("circle"))?;
        }
        binding.AppendChild(&image)?;
    }
    if parts.dismiss {
        let actions = document.CreateElement(h!("actions"))?;
        let action = document.CreateElement(h!("action"))?;
        action.SetAttribute(h!("content"), &HSTRING::new())?;
        action.SetAttribute(h!("arguments"), h!("dismiss"))?;
        action.SetAttribute(h!("activationType"), h!("system"))?;
        actions.AppendChild(&action)?;
        toast.AppendChild(&actions)?;
    }
    Ok(())
}

/// A file on this machine as a `file:///` address: `\` as `/`, and every
/// byte but letters, digits, `-._~`, `/` and `:` percent-encoded as UTF-8
/// (a user's folder may be named in Persian, or have a space).
pub(crate) fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut uri = String::from("file:///");
    for byte in text.trim_start_matches('/').bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                uri.push(char::from(byte))
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use gpui::bisim_toast::{ToastLook, with_look};
    use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
    use windows::core::h;

    use super::{Parts, dress, file_uri, parts};

    #[test]
    fn a_file_is_addressed_with_its_spaces_and_persian_letters_encoded() {
        assert_eq!(
            file_uri(Path::new(r"C:\Users\a b\x.png")),
            "file:///C:/Users/a%20b/x.png"
        );
        assert_eq!(
            file_uri(Path::new("C:\\Users\\\u{0639}\u{0644}\u{06CC}\\x.png")),
            "file:///C:/Users/%D8%B9%D9%84%DB%8C/x.png"
        );
    }

    #[test]
    fn a_look_gives_its_picture_scenario_and_dismiss() {
        let picture = ToastLook {
            picture: Some(PathBuf::from(r"C:\p\a.png")),
            ..ToastLook::default()
        };
        let uri = "file:///C:/p/a.png".to_string();
        assert_eq!(
            parts(&picture, false),
            Parts {
                image: Some((uri.clone(), false)),
                ..Parts::default()
            }
        );
        let round = ToastLook {
            round: true,
            ..picture.clone()
        };
        assert_eq!(parts(&round, false).image, Some((uri, true)));
        // One that stays is a reminder, with Windows' Dismiss only when it
        // has no button of its own.
        let stays = ToastLook {
            stays: true,
            ..ToastLook::default()
        };
        assert_eq!(
            parts(&stays, false),
            Parts {
                scenario: Some("reminder"),
                image: None,
                dismiss: true
            }
        );
        assert_eq!(
            parts(&stays, true),
            Parts {
                scenario: Some("reminder"),
                image: None,
                dismiss: false
            }
        );
        assert_eq!(parts(&ToastLook::default(), false), Parts::default());
    }

    fn document() -> (XmlDocument, XmlElement, XmlElement) {
        let document = XmlDocument::new().unwrap();
        let toast = document.CreateElement(h!("toast")).unwrap();
        document.AppendChild(&toast).unwrap();
        let visual = document.CreateElement(h!("visual")).unwrap();
        toast.AppendChild(&visual).unwrap();
        let binding = document.CreateElement(h!("binding")).unwrap();
        binding
            .SetAttribute(h!("template"), h!("ToastGeneric"))
            .unwrap();
        visual.AppendChild(&binding).unwrap();
        (document, toast, binding)
    }

    #[test]
    fn the_look_reaches_the_toasts_document() {
        let (document, toast, binding) = document();
        dress(&document, &toast, &binding, false).unwrap();
        let plain = document.GetXml().unwrap().to_string();
        assert!(
            !plain.contains("image") && !plain.contains("scenario"),
            "{plain}"
        );

        let (document, toast, binding) = document_with_look();
        let xml = document.GetXml().unwrap().to_string();
        assert!(xml.contains(r#"<toast scenario="reminder">"#), "{xml}");
        assert!(
            xml.contains(r#"<image placement="appLogoOverride" src="file:///C:/p/a%20b.png"/>"#),
            "{xml}"
        );
        assert!(
            xml.contains(r#"activationType="system""#) && xml.contains(r#"arguments="dismiss""#),
            "{xml}"
        );
        assert!(!xml.contains("hint-crop"), "{xml}");
        drop((toast, binding));
    }

    fn document_with_look() -> (XmlDocument, XmlElement, XmlElement) {
        let (document, toast, binding) = document();
        let look = ToastLook {
            picture: Some(PathBuf::from(r"C:\p\a b.png")),
            round: false,
            stays: true,
        };
        with_look(look, || dress(&document, &toast, &binding, false)).unwrap();
        (document, toast, binding)
    }
}
