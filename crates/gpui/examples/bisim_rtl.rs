//! A right-to-left chat window, to see Bisim's RTL support at work: a channel
//! list, messages in Persian, English and both, a text input to try the
//! caret and selection in, and a popover.
//!
//! The window starts right to left. The button in the header switches it;
//! `BISIM_RTL_DIRECTION=ltr` starts it left to right, and
//! `BISIM_RTL_TOGGLE_AFTER_MS=<ms>` switches it once by itself after that
//! long (to check that nothing kept from the last frame is stale).
//!
//! Run it with `cargo run --release --example bisim_rtl -p gpui`.

#![cfg_attr(target_family = "wasm", no_main)]

use std::{ops::Range, time::Duration};

use gpui::{
    Anchor, App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, FontWeight, GlobalElementId,
    HighlightStyle, Hsla, InteractiveText, KeyBinding, LayoutDirection, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, StrikethroughStyle, Style, StyledText, TextDirection, TextRun, UTF16Selection,
    UnderlineStyle, Window, WindowBounds, WindowOptions, actions, anchored, deferred, div, fill,
    hsla, point, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;
use unicode_segmentation::UnicodeSegmentation as _;

actions!(
    bisim_rtl,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Quit
    ]
);

const LINK: &str = "https://bisim.gg";

fn bg() -> Hsla {
    rgb(0x313338).into()
}
fn sidebar_bg() -> Hsla {
    rgb(0x2b2d31).into()
}
fn rail_bg() -> Hsla {
    rgb(0x1e1f22).into()
}
fn text_color() -> Hsla {
    rgb(0xdbdee1).into()
}
fn muted() -> Hsla {
    rgb(0x949ba4).into()
}
fn accent() -> Hsla {
    rgb(0x23a55a).into()
}
fn link_color() -> Hsla {
    rgb(0x00a8fc).into()
}

/// A text input after GPUI's `examples/input.rs`, with the caret mapping,
/// selection and arrow keys made bidi-aware.
struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    /// Where the line was painted: its origin and the input's bounds.
    last_origin: Option<Point<Pixels>>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
}

impl TextInput {
    fn new(content: &str, selected_range: Range<usize>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::new(content),
            selected_range,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_origin: None,
            last_bounds: None,
            is_selecting: false,
        }
    }

    /// Whether the line reads right to left, so the arrow keys swap.
    fn is_rtl(&self, window: &Window) -> bool {
        self.last_layout
            .as_ref()
            .and_then(|line| line.paragraph_direction())
            .unwrap_or(window.layout_direction())
            == LayoutDirection::Rtl
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_rtl(window) {
            self.forward(window, cx)
        } else {
            self.backward(window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_rtl(window) {
            self.backward(window, cx)
        } else {
            self.forward(window, cx)
        }
    }

    fn backward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.is_rtl(window) {
            self.next_boundary(self.cursor_offset())
        } else {
            self.previous_boundary(self.cursor_offset())
        };
        self.select_to(offset, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.is_rtl(window) {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.next_boundary(self.cursor_offset())
        };
        self.select_to(offset, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace("\n", " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(origin), Some(line)) = (
            self.last_bounds.as_ref(),
            self.last_origin,
            self.last_layout.as_ref(),
        ) else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - origin.x)
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    /// The bounds of each visual piece of `range`, left to right.
    fn range_bounds(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let (Some(line), Some(origin), Some(bounds)) = (
            self.last_layout.as_ref(),
            self.last_origin,
            self.last_bounds,
        ) else {
            return Vec::new();
        };
        line.x_ranges_for_range(range)
            .into_iter()
            .map(|x| {
                Bounds::from_corners(
                    point(origin.x + x.start, bounds.top()),
                    point(origin.x + x.end, bounds.bottom()),
                )
            })
            .collect()
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        self.range_bounds(range)
            .into_iter()
            .reduce(|a, b| a.union(&b))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        self.range_bounds(range)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let origin = self.last_origin?;
        let line = self.last_layout.as_ref()?;
        let utf8_index = line.closest_index_for_x(point.x - origin.x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    origin: Point<Pixels>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();
        let run = TextRun {
            len: content.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(content, font_size, &[run], None);

        // A line that reads right to left starts on the input's right.
        let rtl = line
            .paragraph_direction()
            .unwrap_or(window.layout_direction())
            == LayoutDirection::Rtl;
        let origin = if rtl {
            point(bounds.right() - line.width(), bounds.top())
        } else {
            bounds.origin
        };

        let (selection, cursor) = if selected_range.is_empty() {
            let x = origin.x + line.x_for_index(cursor);
            (
                Vec::new(),
                Some(fill(
                    Bounds::new(
                        point(x - px(1.), bounds.top()),
                        size(px(2.), bounds.size.height),
                    ),
                    gpui::blue(),
                )),
            )
        } else {
            (
                line.x_ranges_for_range(selected_range)
                    .into_iter()
                    .map(|x| {
                        fill(
                            Bounds::from_corners(
                                point(origin.x + x.start, bounds.top()),
                                point(origin.x + x.end, bounds.bottom()),
                            ),
                            hsla(0.58, 0.9, 0.55, 0.45),
                        )
                    })
                    .collect(),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            origin,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for selection in prepaint.selection.drain(..) {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            prepaint.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();
        if let Some(cursor) = prepaint.cursor.take() {
            window.paint_quad(cursor);
        }
        let origin = prepaint.origin;
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_origin = Some(origin);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .flex_1()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(rgb(0x383a40))
            .text_color(text_color())
            .line_height(px(26.))
            .text_size(px(17.))
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

struct Message {
    author: &'static str,
    time: &'static str,
    color: u32,
    text: &'static str,
    /// Byte ranges to highlight, and how.
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

fn range_of(text: &str, part: &str) -> Range<usize> {
    let start = text.find(part).expect("part of the text");
    start..start + part.len()
}

fn messages() -> Vec<Message> {
    let link = HighlightStyle {
        color: Some(link_color()),
        underline: Some(UnderlineStyle {
            color: Some(link_color()),
            thickness: px(1.),
            wavy: false,
        }),
        ..Default::default()
    };
    let mixed = "من با Discord کار می‌کنم، ۱۲۳ پیام دارم 😀 و سایت ما https://bisim.gg است.";
    let decorated = "این کلمه زیرخط دارد، این یکی خط‌خورده است و این پس‌زمینه دارد.";
    let long = "می‌خواهم این پیام طولانی را بنویسم تا ببینیم شکستن خط در متن فارسی چگونه کار می‌کند؛ ردیف‌ها باید از بالا به پایین خوانده شوند، حتی وقتی وسط جمله چند English words هم آمده باشد و عدد 2026 هم داشته باشیم.";
    vec![
        Message {
            author: "سارا",
            time: "۱۰:۴۲",
            color: 0xf47fff,
            text: "سلام! به بی‌سیم خوش آمدید.",
            highlights: Vec::new(),
        },
        Message {
            author: "Alex",
            time: "10:43",
            color: 0x00a8fc,
            text: "Hello everyone, this message is in English (and it stays left to right).",
            highlights: Vec::new(),
        },
        Message {
            author: "رضا",
            time: "۱۰:۴۴",
            color: 0xf0b232,
            text: mixed,
            highlights: vec![(range_of(mixed, LINK), link)],
        },
        Message {
            author: "Mina",
            time: "10:45",
            color: 0x23a55a,
            text: "The price is 250 هزار تومان (about $5) today.",
            highlights: Vec::new(),
        },
        Message {
            author: "نگار",
            time: "۱۰:۴۶",
            color: 0xf23f43,
            text: decorated,
            highlights: vec![
                (
                    range_of(decorated, "زیرخط"),
                    HighlightStyle {
                        underline: Some(UnderlineStyle {
                            color: Some(accent()),
                            thickness: px(2.),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ),
                (
                    range_of(decorated, "خط‌خورده"),
                    HighlightStyle {
                        strikethrough: Some(StrikethroughStyle {
                            color: Some(rgb(0xf23f43).into()),
                            thickness: px(2.),
                        }),
                        ..Default::default()
                    },
                ),
                (
                    range_of(decorated, "پس‌زمینه"),
                    HighlightStyle {
                        background_color: Some(hsla(0.13, 0.9, 0.5, 0.35)),
                        ..Default::default()
                    },
                ),
            ],
        },
        Message {
            author: "علی",
            time: "۱۰:۴۷",
            color: 0x5865f2,
            text: long,
            // In text order, as StyledText takes highlights.
            highlights: vec![
                (range_of(long, "وسط جمله"), link),
                (
                    range_of(long, "English words"),
                    HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                ),
            ],
        },
        Message {
            author: "سارا",
            time: "۱۰:۴۸",
            color: 0xf47fff,
            text: "(سلام) [دنیا] «می‌خواهم»",
            highlights: Vec::new(),
        },
    ]
}

struct ChatWindow {
    input: Entity<TextInput>,
    caret_input: Entity<TextInput>,
    /// Persian first, forced left to right, as a code or number field would be.
    forced_input: Entity<TextInput>,
    messages: Vec<Message>,
    /// What the last click on a link in a message was on.
    status: SharedString,
}

impl ChatWindow {
    fn toggle_direction(&mut self, window: &mut Window) {
        let direction = match window.layout_direction() {
            LayoutDirection::Ltr => LayoutDirection::Rtl,
            LayoutDirection::Rtl => LayoutDirection::Ltr,
        };
        window.set_layout_direction(direction);
    }

    fn channel(&self, name: &'static str, selected: bool) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .mx_2()
            .px_2()
            .py_1()
            .rounded_md()
            .when(selected, |this| this.bg(rgb(0x404249)))
            .text_color(if selected { text_color() } else { muted() })
            .child(div().text_color(muted()).child("#"))
            .child(div().min_w_0().truncate().child(name))
    }

    fn message(
        &self,
        message: &Message,
        clamp: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let links = message
            .highlights
            .iter()
            .filter(|(_, style)| style.color == Some(link_color()))
            .map(|(range, _)| range.clone())
            .collect::<Vec<_>>();
        let styled = StyledText::new(message.text).with_highlights(message.highlights.clone());
        let view = cx.entity().downgrade();
        let text = message.text;
        let clicked = links.clone();
        let text = InteractiveText::new(SharedString::from(message.time), styled).on_click(
            links,
            move |link, _, cx| {
                let label = text[clicked[link].clone()].to_string();
                view.update(cx, |view, cx| {
                    view.status = format!("لینک: {label}").into();
                    cx.notify();
                })
                .ok();
            },
        );
        div()
            .flex()
            .flex_row()
            .gap_3()
            .px_4()
            .py_1p5()
            .child(
                div()
                    .size(px(38.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(message.color))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(gpui::white())
                    .child(message.author.chars().next().unwrap().to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .items_baseline()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(message.color))
                                    .child(message.author),
                            )
                            .child(div().text_xs().text_color(muted()).child(message.time)),
                    )
                    .child(
                        div()
                            .text_color(text_color())
                            .when_some(clamp, |this, lines| this.line_clamp(lines).text_ellipsis())
                            .child(text),
                    ),
            )
    }
}

impl ChatWindow {
    /// A code block whose lines start with Persian comments: left to right
    /// whatever they start with, through `text_direction`.
    fn code_block(&self) -> impl IntoElement {
        div()
            .mx_4()
            .my_1()
            .p_2()
            .rounded_md()
            .bg(rgb(0x2b2d31))
            .border_1()
            .border_color(rgb(0x1f2023))
            .text_direction(TextDirection::Ltr)
            .font_family("Consolas")
            .text_sm()
            .text_color(text_color())
            .child("// سلام: این یک کامنت است!")
            .child("let پیام = \"Bisim\"; // (متغیر)")
    }
}

impl Render for ChatWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let direction = window.layout_direction();
        let rail = div()
            .w(px(64.))
            .flex_none()
            .bg(rail_bg())
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_3()
            .child(
                div()
                    .size(px(44.))
                    .rounded_xl()
                    .rounded_tl_none()
                    .bg(accent())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(gpui::white())
                    .text_size(px(22.))
                    .child("ب"),
            )
            .child(div().size(px(44.)).rounded_full().bg(rgb(0x313338)))
            .child(div().size(px(44.)).rounded_full().bg(rgb(0x313338)));

        let sidebar = div()
            .w(px(220.))
            .flex_none()
            .bg(sidebar_bg())
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(48.))
                    .px_4()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(0x1f2023))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text_color())
                    .child("سرور بی‌سیم"),
            )
            .child(
                div()
                    .px_4()
                    .pt_4()
                    .pb_1()
                    .text_xs()
                    .text_color(muted())
                    .child("کانال‌های متنی"),
            )
            .child(self.channel("عمومی", true))
            .child(self.channel("گفتگو", false))
            .child(self.channel("general", false))
            .child(self.channel("بازی‌ها ۲", false))
            .child(self.channel("کانالی با نامی بسیار طولانی که کوتاه می‌شود", false))
            .child(
                div()
                    .relative()
                    .mx_2()
                    .mt_4()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(0x404249))
                            .text_color(text_color())
                            .text_sm()
                            .child("منو"),
                    )
                    .child(deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(point(px(0.), px(30.)))
                            .child(
                                div()
                                    .w(px(150.))
                                    .p_1()
                                    .rounded_md()
                                    .bg(rgb(0x111214))
                                    .shadow_lg()
                                    .text_color(text_color())
                                    .text_sm()
                                    .flex()
                                    .flex_col()
                                    .child(div().px_2().py_1().child("سنجاق‌شده‌ها"))
                                    .child(div().px_2().py_1().child("اعضا"))
                                    .child(div().px_2().py_1().child("Settings")),
                            ),
                    )),
            )
            .child(
                div()
                    .mt_auto()
                    .m_2()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(0x232428))
                    .border_l_4()
                    .border_color(accent())
                    .text_xs()
                    .text_color(muted())
                    .child("نوار سبز سمت شروع است"),
            );

        // Media controls stay left to right in either window.
        let media = div()
            .ltr()
            .mx_4()
            .my_2()
            .p_2()
            .rounded_lg()
            .bg(rgb(0x2b2d31))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .text_color(text_color())
            .child(
                div()
                    .size(px(28.))
                    .rounded_full()
                    .bg(accent())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child("▶"),
            )
            .children((0..24).map(|ix| {
                let height = [8., 14., 20., 12., 18., 24., 10., 16.][ix % 8];
                div().w(px(3.)).h(px(height)).rounded_sm().bg(if ix < 9 {
                    accent()
                } else {
                    muted()
                })
            }))
            .child(div().text_xs().text_color(muted()).child("0:12 / 1:30"));

        let header = div()
            .h(px(48.))
            .flex_none()
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(0x1f2023))
            .child(div().text_color(muted()).child("#"))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text_color())
                    .child("عمومی"),
            )
            .child(
                div()
                    .text_color(muted())
                    .text_sm()
                    .child("گفتگوی آزاد درباره‌ی همه چیز"),
            )
            .child(
                div()
                    .id("status")
                    .text_sm()
                    .text_color(accent())
                    .child(self.status.clone()),
            )
            .child(
                div()
                    .id("toggle")
                    .ml_auto()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(0x5865f2))
                    .text_color(gpui::white())
                    .text_sm()
                    .cursor_pointer()
                    .child(match direction {
                        LayoutDirection::Rtl => "RTL ⇄ LTR",
                        LayoutDirection::Ltr => "LTR ⇄ RTL",
                    })
                    .on_click(cx.listener(|this, _, window, _| this.toggle_direction(window))),
            );

        let mut rows = Vec::new();
        for message in &self.messages {
            rows.push(self.message(message, None, cx).into_any_element());
        }
        let list = div()
            .id("messages")
            .flex_1()
            .overflow_y_scroll()
            .py_2()
            .flex()
            .flex_col()
            .children(rows)
            .child(self.code_block())
            .child(self.message(
                &Message {
                    author: "رضا",
                    time: "۱۰:۴۹",
                    color: 0xf0b232,
                    text: "این پیام بلند فقط در دو خط نشان داده می‌شود و باقی آن با سه نقطه کوتاه می‌شود، چون بیش از دو خط جا می‌گیرد و ما نمی‌خواهیم همه‌ی آن دیده شود؛ این جمله فقط برای پر کردن است.",
                    highlights: Vec::new(),
                },
                Some(2),
                cx,
            ));

        let composer = div()
            .flex_none()
            .px_4()
            .pb_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.input.clone())
            .child(self.caret_input.clone())
            .child(
                div()
                    .text_direction(TextDirection::Ltr)
                    .child(self.forced_input.clone()),
            );

        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(bg())
            .text_size(px(15.))
            .line_height(px(22.))
            .child(rail)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(list)
                    .child(media)
                    .child(composer),
            )
    }
}

fn run_example() {
    application().run(|cx: &mut App| {
        // Each paragraph starts on its own side, as Bisim's messages do (opt-in).
        cx.set_global(gpui::TextStart::Paragraph);
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, None),
            KeyBinding::new("delete", Delete, None),
            KeyBinding::new("left", Left, None),
            KeyBinding::new("right", Right, None),
            KeyBinding::new("shift-left", SelectLeft, None),
            KeyBinding::new("shift-right", SelectRight, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("ctrl-v", Paste, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("ctrl-x", Cut, None),
            KeyBinding::new("home", Home, None),
            KeyBinding::new("end", End, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        let start_ltr = std::env::var("BISIM_RTL_DIRECTION").is_ok_and(|value| value == "ltr");
        let toggle_after = std::env::var("BISIM_RTL_TOGGLE_AFTER_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok());

        let bounds = Bounds::centered(None, size(px(1040.), px(720.)), cx);
        let window = cx
            .open_window(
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
                    // A preset selection across a Persian word, an English
                    // one and a number, so it shows without typing.
                    let text = "سلام Bisim دنیا ۱۲۳ می‌خواهم";
                    let selection = range_of(text, "م Bisim د");
                    let input = cx.new(|cx| TextInput::new(text, selection, cx));
                    let caret_text = "Caret here: سلام";
                    let caret = range_of(caret_text, "لام").start;
                    let caret_input = cx.new(|cx| TextInput::new(caret_text, caret..caret, cx));
                    let forced_input = cx.new(|cx| TextInput::new("سلام Bisim!", 0..0, cx));
                    cx.new(|_| ChatWindow {
                        input,
                        caret_input,
                        forced_input,
                        messages: messages(),
                        status: "".into(),
                    })
                },
            )
            .unwrap();
        window
            .update(cx, |view, window, cx| {
                window.focus(&view.input.focus_handle(cx), cx);
                cx.activate(true);
            })
            .unwrap();

        if let Some(after) = toggle_after {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(after))
                    .await;
                window
                    .update(cx, |view, window, _| view.toggle_direction(window))
                    .ok();
            })
            .detach();
        }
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
