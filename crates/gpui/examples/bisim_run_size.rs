//! Text runs in sizes of their own (`Font::size_adjust`), as Bisim's messages
//! draw them: inline code at 0.85 of the text and the "(edited)" mark at
//! 0.67, inside wrapped paragraphs that mix Persian and Latin. Each message
//! is shown twice: first as GPUI drew it before (every run in the text's
//! size), then with the runs sized.
//!
//! A click in a sized message puts a caret where the click landed, and the
//! header says which byte it is; the long message shows every caret stop as
//! a thin line. The button in the header switches the window's direction.
//!
//! It uses the app's own fonts (Inter and Vazirmatn) when it finds them in
//! `BISIM_FONTS_DIR` or in `../desktop-native/crates/app/assets/fonts`, and
//! Segoe UI otherwise. `BISIM_RUN_SIZE_DIRECTION=ltr` starts it left to right,
//! and `BISIM_RUN_SIZE_CARET=<message>:<byte>` puts a caret before any click.
//!
//! Run it with `cargo run --release --example bisim_run_size -p gpui`.

#![cfg_attr(target_family = "wasm", no_main)]

use std::{borrow::Cow, cell::RefCell, path::PathBuf, rc::Rc};

use gpui::{
    App, Bounds, Context, Font, FontWeight, Hsla, LayoutDirection, MouseButton, MouseDownEvent,
    Pixels, SharedString, StyledText, TextLayout, TextRun, Window, WindowBounds, WindowOptions,
    canvas, div, fill, font, point, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;

fn bg() -> Hsla {
    rgb(0x313338).into()
}
fn panel() -> Hsla {
    rgb(0x2b2d31).into()
}
fn text_color() -> Hsla {
    rgb(0xdbdee1).into()
}
fn muted() -> Hsla {
    rgb(0x949ba4).into()
}
fn code_bg() -> Hsla {
    rgb(0x1e1f22).into()
}
fn accent() -> Hsla {
    rgb(0xc8f53c).into()
}

/// What a piece of a message is drawn as.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Bold,
    Code,
    Edited,
    Large,
}

/// A message as pieces of text, each of a kind.
struct Message {
    pieces: Vec<(&'static str, Kind)>,
    /// The column it is laid out in.
    width: Pixels,
    /// Whether to show every caret stop.
    stops: bool,
}

impl Message {
    fn text(&self) -> String {
        self.pieces.iter().map(|(text, _)| *text).collect()
    }

    /// The message's runs: sized as Bisim's web draws them, or every run in
    /// the text's size, as GPUI drew them before.
    fn runs(&self, family: &SharedString, sized: bool) -> Vec<TextRun> {
        self.pieces
            .iter()
            .map(|(text, kind)| {
                let base = |family: SharedString| Font { family, ..font("") };
                let (font, color, background) = match kind {
                    Kind::Text => (base(family.clone()), text_color(), None),
                    Kind::Bold => (
                        Font {
                            weight: FontWeight::SEMIBOLD,
                            ..base(family.clone())
                        },
                        text_color(),
                        None,
                    ),
                    Kind::Code => (
                        size_adjust(base("Consolas".into()), sized, 0.85),
                        text_color(),
                        Some(code_bg()),
                    ),
                    Kind::Edited => (
                        size_adjust(base(family.clone()), sized, 0.67),
                        muted(),
                        None,
                    ),
                    Kind::Large => (
                        size_adjust(base(family.clone()), sized, 1.4),
                        accent(),
                        None,
                    ),
                };
                TextRun {
                    len: text.len(),
                    font,
                    color,
                    background_color: background,
                    underline: None,
                    strikethrough: None,
                }
            })
            .collect()
    }
}

fn size_adjust(font: Font, sized: bool, scale: f32) -> Font {
    if sized { font.size_adjust(scale) } else { font }
}

struct RunSizes {
    family: SharedString,
    messages: Vec<Message>,
    /// The layouts of the sized messages, by message, for clicks.
    layouts: Vec<Rc<RefCell<TextLayout>>>,
    /// The caret a click put, as message and byte.
    caret: Option<(usize, usize)>,
}

impl RunSizes {
    fn new(family: SharedString) -> Self {
        let messages = vec![
            Message {
                pieces: vec![
                    ("برای نصب ", Kind::Text),
                    ("cargo run --release", Kind::Code),
                    (" را بزنید و بعد ", Kind::Text),
                    ("Bisim", Kind::Bold),
                    (" را باز کنید ", Kind::Text),
                    ("(ویرایش شده)", Kind::Edited),
                ],
                width: px(420.),
                stops: false,
            },
            Message {
                pieces: vec![
                    ("Run ", Kind::Text),
                    ("bisim --debug", Kind::Code),
                    (" then open سلام دنیا in the app ", Kind::Text),
                    ("(edited)", Kind::Edited),
                ],
                width: px(420.),
                stops: false,
            },
            Message {
                pieces: vec![
                    ("پیام بلندی که در چند ردیف می‌شکند: کد ", Kind::Text),
                    ("let x = 42;", Kind::Code),
                    (" وسط متن فارسی است و کلمه‌ی Discord هم کنار ", Kind::Text),
                    ("git push", Kind::Code),
                    (" آمده ", Kind::Text),
                    ("(ویرایش شده)", Kind::Edited),
                ],
                width: px(260.),
                stops: true,
            },
            Message {
                pieces: vec![
                    ("A run sized up: ", Kind::Text),
                    ("۱۲۳ Bisim", Kind::Large),
                    (" grows the line, as CSS does.", Kind::Text),
                ],
                width: px(420.),
                stops: false,
            },
        ];
        let layouts = messages.iter().map(|_| Rc::default()).collect();
        let caret = std::env::var("BISIM_RUN_SIZE_CARET")
            .ok()
            .and_then(|value| {
                let (message, byte) = value.split_once(':')?;
                Some((message.parse().ok()?, byte.parse().ok()?))
            });
        RunSizes {
            family,
            messages,
            layouts,
            caret,
        }
    }

    fn message(&self, ix: usize, sized: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let message = &self.messages[ix];
        let text = StyledText::new(SharedString::from(message.text()))
            .with_runs(message.runs(&self.family, sized));
        let layout = self.layouts[ix].clone();
        if sized {
            *layout.borrow_mut() = text.layout().clone();
        }
        let caret = self
            .caret
            .filter(|(at, _)| sized && *at == ix)
            .map(|(_, byte)| byte);
        let stops = (sized && message.stops).then(|| message.text().len());
        let label = if sized { "sized" } else { "before" };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(muted()).child(label))
            .child(
                div()
                    .relative()
                    .w(message.width)
                    .p_2()
                    .rounded_md()
                    .bg(panel())
                    .child(text)
                    .when(sized, |this| {
                        this.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                let layout = this.layouts[ix].borrow().clone();
                                let index = match layout.index_for_position(event.position) {
                                    Ok(index) | Err(index) => index,
                                };
                                this.caret = Some((ix, index));
                                cx.notify();
                            }),
                        )
                        .child(overlay(layout, caret, stops))
                    }),
            )
    }
}

/// Paints the caret stops of a message (every byte that starts a character,
/// and its end) and the caret a click put, over the message.
fn overlay(
    layout: Rc<RefCell<TextLayout>>,
    caret: Option<usize>,
    stops: Option<usize>,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let layout = layout.borrow().clone();
            let line_height = layout.line_height();
            let text = layout.text();
            let mut mark = |index: usize, width: Pixels, color: Hsla| {
                if let Some(position) = layout.position_for_index(index) {
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(position.x - width / 2., position.y),
                            size: size(width, line_height),
                        },
                        color,
                    ));
                }
            };
            if let Some(len) = stops {
                let indices = text
                    .char_indices()
                    .map(|(ix, _)| ix)
                    .chain([len])
                    .collect::<Vec<_>>();
                for index in indices {
                    let mut color = accent();
                    color.a = 0.35;
                    mark(index, px(1.), color);
                }
            }
            if let Some(index) = caret {
                mark(index, px(2.), accent());
            }
        },
    )
    .absolute()
    .top_2()
    .left_2()
    .size_0()
}

impl Render for RunSizes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let direction = window.layout_direction();
        let status: SharedString = match self.caret {
            Some((message, byte)) => {
                let text = self.messages[message].text();
                let next = text
                    .get(byte..)
                    .and_then(|rest| rest.chars().next())
                    .map_or(String::from("the end"), |c| format!("{c:?}"));
                format!("caret: message {message}, byte {byte}, before {next}").into()
            }
            None => "click a sized message".into(),
        };
        div()
            .size_full()
            .bg(bg())
            .text_color(text_color())
            .font_family(self.family.clone())
            .text_size(px(16.))
            .line_height(relative(1.375))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .bg(panel())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Run sizes"))
                    .child(div().text_sm().text_color(muted()).child(status))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("direction")
                            .px_2()
                            .rounded_md()
                            .bg(code_bg())
                            .text_sm()
                            .cursor_pointer()
                            .child(if direction == LayoutDirection::Rtl {
                                "RTL"
                            } else {
                                "LTR"
                            })
                            .on_click(cx.listener(|_, _, window, cx| {
                                let next = if window.layout_direction() == LayoutDirection::Rtl {
                                    LayoutDirection::Ltr
                                } else {
                                    LayoutDirection::Rtl
                                };
                                window.set_layout_direction(next);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("messages")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children((0..self.messages.len()).map(|ix| {
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_4()
                            .child(self.message(ix, false, cx))
                            .child(self.message(ix, true, cx))
                    })),
            )
    }
}

/// Loads Inter and Vazirmatn from the app's assets, if they are there, and
/// says which family to draw text in.
fn load_fonts(cx: &mut App) -> SharedString {
    let dir = std::env::var_os("BISIM_FONTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../desktop-native/crates/app/assets/fonts"));
    let files = [
        "vazirmatn/Vazirmatn-Regular.ttf",
        "vazirmatn/Vazirmatn-SemiBold.ttf",
        "inter/Inter-Regular.ttf",
        "inter/Inter-SemiBold.ttf",
    ];
    let fonts = files
        .iter()
        .filter_map(|file| std::fs::read(dir.join(file)).ok())
        .map(Cow::Owned)
        .collect::<Vec<_>>();
    if fonts.len() == files.len() && cx.text_system().add_fonts(fonts).is_ok() {
        "Inter".into()
    } else {
        "Segoe UI".into()
    }
}

fn run_example() {
    application().run(|cx: &mut App| {
        // Each paragraph starts on its own side, as Bisim's messages do (opt-in).
        cx.set_global(gpui::TextStart::Paragraph);
        let family = load_fonts(cx);
        let start_ltr = std::env::var("BISIM_RUN_SIZE_DIRECTION").is_ok_and(|value| value == "ltr");
        let bounds = Bounds::centered(None, size(px(960.), px(820.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                window.set_layout_direction(if start_ltr {
                    LayoutDirection::Ltr
                } else {
                    LayoutDirection::Rtl
                });
                cx.new(|_| RunSizes::new(family))
            },
        )
        .unwrap();
        cx.activate(true);
    });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    run_example();
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    gpui_platform::web_init();
    run_example();
}
