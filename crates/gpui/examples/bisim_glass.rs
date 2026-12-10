//! Bisim's glass material at work: a chat channel whose messages, text and
//! pictures, scroll edge to edge under a glass header and a glass message
//! box floating over the bottom, with a glass hover toolbar on each message,
//! a typing indicator laid out right to left, a glass menu and a glass
//! dialog over the dimmed window.
//!
//! Right click a message for the menu; the header's buttons switch between
//! dark and light, open the dialog and turn glass off (the same tints,
//! without the material). Environment variables set where it starts:
//!
//! - `BISIM_GLASS_THEME=light`
//! - `BISIM_GLASS_SCENE=menu` or `dialog`
//! - `BISIM_GLASS_OFF=1`: tints alone
//! - `BISIM_GLASS_SCROLL=<px>`: the list scrolled down that far
//! - `BISIM_GLASS_AUTOSCROLL=<px per second>`: scrolls up and down without
//!   end, printing the frames' pace every few seconds
//!
//! Run it with `cargo run --release --example bisim_glass -p gpui`.

#![cfg_attr(target_family = "wasm", no_main)]

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, FontWeight, Glass, GlassStyled, Hsla, MouseButton, MouseDownEvent,
    Pixels, Point, RenderImage, ScrollHandle, SharedString, Window, WindowBounds, WindowOptions,
    anchored, deferred, div, hsla, img, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;

/// The pictures messages carry, drawn once at start.
struct Pictures {
    alps: Arc<RenderImage>,
    city: Arc<RenderImage>,
    sea: Arc<RenderImage>,
    tiles: Arc<RenderImage>,
    dunes: Arc<RenderImage>,
    paper: Arc<RenderImage>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Chat,
    Menu(Point<Pixels>),
    Dialog,
}

struct Theme {
    dark: bool,
    page: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    bar: Hsla,
    bar_edge: Hsla,
    control: Hsla,
    menu: Hsla,
    dialog: Hsla,
    scrim: Hsla,
    danger: Hsla,
    card: Hsla,
    code: Hsla,
    hover: Hsla,
    /// The glass's saturation, brightness and lightness ceiling.
    saturation: f32,
    brightness: f32,
    max_lightness: f32,
}

impl Theme {
    fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                dark,
                page: rgb(0x111214).into(),
                text: rgb(0xf2f3f5).into(),
                muted: hsla(225. / 360., 0.06, 0.70, 1.),
                faint: hsla(225. / 360., 0.05, 0.52, 1.),
                bar: hsla(228. / 360., 0.10, 0.12, 0.22),
                bar_edge: hsla(0., 0., 1., 0.10),
                control: hsla(0., 0., 1., 0.08),
                menu: hsla(228. / 360., 0.10, 0.11, 0.44),
                dialog: hsla(228. / 360., 0.10, 0.12, 0.50),
                scrim: hsla(0., 0., 0., 0.42),
                danger: rgb(0xf04c4c).into(),
                card: hsla(228. / 360., 0.08, 0.16, 1.),
                code: hsla(228. / 360., 0.10, 0.08, 1.),
                hover: hsla(0., 0., 1., 0.025),
                saturation: 1.8,
                brightness: 0.9,
                max_lightness: 0.38,
            }
        } else {
            Theme {
                dark,
                page: rgb(0xfbfbfc).into(),
                text: rgb(0x16171a).into(),
                muted: hsla(225. / 360., 0.06, 0.36, 1.),
                faint: hsla(225. / 360., 0.05, 0.52, 1.),
                bar: hsla(0., 0., 1., 0.42),
                bar_edge: hsla(0., 0., 0., 0.08),
                control: hsla(0., 0., 0., 0.05),
                menu: hsla(0., 0., 1., 0.52),
                dialog: hsla(0., 0., 1., 0.58),
                scrim: hsla(0., 0., 0., 0.30),
                danger: rgb(0xdc2626).into(),
                card: hsla(225. / 360., 0.20, 0.95, 1.),
                code: hsla(225. / 360., 0.16, 0.93, 1.),
                hover: hsla(0., 0., 0., 0.025),
                saturation: 1.7,
                brightness: 1.08,
                max_lightness: 1.,
            }
        }
    }
}

struct Message {
    author: &'static str,
    color: u32,
    time: &'static str,
    text: &'static str,
    picture: Option<fn(&Pictures) -> Arc<RenderImage>>,
    embed: Option<(&'static str, &'static str, u32)>,
    code: Option<&'static str>,
    reactions: &'static [(&'static str, u32)],
}

const fn message(
    author: &'static str,
    color: u32,
    time: &'static str,
    text: &'static str,
) -> Message {
    Message {
        author,
        color,
        time,
        text,
        picture: None,
        embed: None,
        code: None,
        reactions: &[],
    }
}

fn messages() -> Vec<Message> {
    vec![
        message(
            "Sara",
            0xf472b6,
            "Today at 09:12",
            "Morning! The new build is up, glass everywhere.",
        ),
        Message {
            picture: Some(|p| p.alps.clone()),
            reactions: &[("🔥", 12), ("😍", 7)],
            ..message(
                "Nima",
                0x60a5fa,
                "Today at 09:14",
                "Took this on the way up to Tochal yesterday.",
            )
        },
        Message {
            picture: Some(|p| p.paper.clone()),
            ..message(
                "Sara",
                0xf472b6,
                "Today at 09:14",
                "And the new sign in page, white as snow:",
            )
        },
        message(
            "Arash",
            0xfbbf24,
            "Today at 09:15",
            "That blue is unreal. Is the lake really that colour?",
        ),
        message("Nima", 0x60a5fa, "Today at 09:15", "No filter, promise."),
        Message {
            embed: Some((
                "Bisim 0.0.120 is out",
                "Message search is faster, voice joins sooner, and the desktop app updates itself in the background.",
                0x22c55e,
            )),
            ..message(
                "Bisim",
                0x22c55e,
                "Today at 09:20",
                "Release notes, for anyone who missed them:",
            )
        },
        message(
            "Leila",
            0xa78bfa,
            "Today at 09:31",
            "سلام به همه! عکس‌ها خیلی قشنگن، مخصوصاً اون دریاچه.",
        ),
        Message {
            picture: Some(|p| p.city.clone()),
            ..message(
                "Kian",
                0x34d399,
                "Today at 09:40",
                "Tehran from the roof last night.",
            )
        },
        Message {
            code: Some("let glass = Glass::regular();\ndiv().glass(glass).bg(tint)"),
            ..message(
                "Arash",
                0xfbbf24,
                "Today at 09:44",
                "This is all it takes on an element now:",
            )
        },
        message(
            "Sara",
            0xf472b6,
            "Today at 09:45",
            "And hover, active and the theme can change any part of it.",
        ),
        Message {
            picture: Some(|p| p.tiles.clone()),
            reactions: &[("✨", 21), ("🕌", 9), ("👏", 4)],
            ..message(
                "Leila",
                0xa78bfa,
                "Today at 10:02",
                "Kashi tiles from the Nasir ol Molk mosque, for the colour test.",
            )
        },
        message(
            "Kian",
            0x34d399,
            "Today at 10:05",
            "Scroll fast over that one, the header should keep up.",
        ),
        Message {
            picture: Some(|p| p.sea.clone()),
            ..message(
                "Nima",
                0x60a5fa,
                "Today at 10:20",
                "Caspian, early. Nobody else on the beach.",
            )
        },
        message(
            "Arash",
            0xfbbf24,
            "Today at 10:21",
            "Taking the weekend off for that.",
        ),
        Message {
            embed: Some((
                "Voice channel: Lounge",
                "4 people are talking. Join from the phone or the desktop app.",
                0x60a5fa,
            )),
            ..message("Bisim", 0x22c55e, "Today at 10:30", "Lounge is busy:")
        },
        Message {
            picture: Some(|p| p.dunes.clone()),
            reactions: &[("🐪", 5)],
            ..message(
                "Sara",
                0xf472b6,
                "Today at 10:48",
                "Maranjab dunes at sunset. Bring water.",
            )
        },
        message(
            "Leila",
            0xa78bfa,
            "Today at 10:50",
            "دفعه‌ی بعد منم میام! کی بریم؟",
        ),
        message(
            "Kian",
            0x34d399,
            "Today at 10:52",
            "Next month, once it is cooler.",
        ),
        Message {
            picture: Some(|p| p.alps.clone()),
            ..message(
                "Arash",
                0xfbbf24,
                "Today at 11:03",
                "Same mountain, other side.",
            )
        },
        message(
            "Nima",
            0x60a5fa,
            "Today at 11:05",
            "We should make a channel for photos.",
        ),
        message(
            "Sara",
            0xf472b6,
            "Today at 11:06",
            "Done: #photos. Pinned the best ones.",
        ),
    ]
}

struct GlassChat {
    theme: Theme,
    scene: Scene,
    glass_on: bool,
    pictures: Pictures,
    messages: Vec<Message>,
    scroll: ScrollHandle,
    initial_scroll: Option<Pixels>,
    autoscroll: Option<Autoscroll>,
}

struct Autoscroll {
    speed: f32,
    down: bool,
    last: Option<Instant>,
    frames: Vec<Duration>,
    report_at: Instant,
}

impl GlassChat {
    fn new() -> GlassChat {
        let var = |name: &str| std::env::var(name).ok();
        GlassChat {
            theme: Theme::new(var("BISIM_GLASS_THEME").as_deref() != Some("light")),
            scene: match var("BISIM_GLASS_SCENE").as_deref() {
                Some("menu") => Scene::Menu(point(px(470.), px(250.))),
                Some("dialog") => Scene::Dialog,
                _ => Scene::Chat,
            },
            glass_on: var("BISIM_GLASS_OFF").as_deref() != Some("1"),
            pictures: Pictures::draw(),
            messages: messages(),
            scroll: ScrollHandle::new(),
            initial_scroll: var("BISIM_GLASS_SCROLL")
                .and_then(|v| v.parse().ok())
                .map(px),
            autoscroll: var("BISIM_GLASS_AUTOSCROLL")
                .and_then(|v| v.parse().ok())
                .map(|speed| Autoscroll {
                    speed,
                    down: true,
                    last: None,
                    frames: Vec::new(),
                    report_at: Instant::now() + Duration::from_secs(3),
                }),
        }
    }

    /// The theme's material: `blur`, bending of `refraction` over a band of
    /// `width` (0: from the element's size) and a rim of `rim`, saturated and
    /// brightened as the theme's glass is; none when glass is turned off.
    fn material(&self, blur: f32, refraction: f32, width: f32, rim: f32) -> Glass {
        if !self.glass_on {
            return Glass {
                blur: px(0.),
                saturation: 1.,
                brightness: 1.,
                max_lightness: 1.,
                refraction: 0.,
                refraction_width: px(0.),
                rim: 0.,
                backdrop_area: false,
            };
        }
        Glass {
            blur: px(blur),
            saturation: self.theme.saturation,
            brightness: self.theme.brightness,
            max_lightness: self.theme.max_lightness,
            refraction,
            refraction_width: px(width),
            rim,
            backdrop_area: false,
        }
    }

    fn step_autoscroll(&mut self, window: &mut Window) {
        let Some(auto) = self.autoscroll.as_mut() else {
            return;
        };
        let now = Instant::now();
        let elapsed = auto.last.map_or(Duration::ZERO, |last| now - last);
        auto.last = Some(now);
        if !elapsed.is_zero() {
            auto.frames.push(elapsed);
        }
        let max = self.scroll.max_offset().y;
        let mut y = -self.scroll.offset().y;
        let step = px(auto.speed * elapsed.as_secs_f32());
        if auto.down {
            y += step;
            if y >= max {
                y = max;
                auto.down = false;
            }
        } else {
            y -= step;
            if y <= px(0.) {
                y = px(0.);
                auto.down = true;
            }
        }
        self.scroll.set_offset(point(px(0.), -y));
        if now >= auto.report_at && !auto.frames.is_empty() {
            let mut frames: Vec<f64> = auto
                .frames
                .iter()
                .map(|d| d.as_secs_f64() * 1000.)
                .collect();
            frames.sort_by(f64::total_cmp);
            let average = frames.iter().sum::<f64>() / frames.len() as f64;
            let p99 = frames[((frames.len() as f64 * 0.99) as usize).min(frames.len() - 1)];
            println!(
                "glass={} frames={} average={average:.2}ms p99={p99:.2}ms worst={:.2}ms",
                self.glass_on,
                frames.len(),
                frames[frames.len() - 1]
            );
            auto.frames.clear();
            auto.report_at = now + Duration::from_secs(4);
        }
        window.request_animation_frame();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .size(px(32.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.muted)
                .text_size(px(15.))
                .hover(|s| s.bg(t.control))
                .cursor_pointer()
                .child(label)
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(56.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .glass(self.material(18., 0.2, 14., 0.35))
            .bg(t.bar)
            .border_b_1()
            .border_color(t.bar_edge)
            .child(div().text_color(t.faint).text_size(px(22.)).child("#"))
            .child(
                div()
                    .text_color(t.text)
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("general"),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(t.bar_edge))
            .child(
                div()
                    .flex_1()
                    .text_color(t.muted)
                    .text_size(px(13.))
                    .truncate()
                    .child("Photos, releases and everything in between"),
            )
            .child(
                button("theme", if t.dark { "☀" } else { "☾" }).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.theme = Theme::new(!this.theme.dark);
                        cx.notify();
                    },
                )),
            )
            .child(
                button("dialog", "⚑").on_click(cx.listener(|this, _, _, cx| {
                    this.scene = Scene::Dialog;
                    cx.notify();
                })),
            )
            .child(button("glass", "◐").on_click(cx.listener(|this, _, _, cx| {
                this.glass_on = !this.glass_on;
                cx.notify();
            })))
            .child(
                div()
                    .w(px(168.))
                    .h(px(30.))
                    .px_3()
                    .rounded_full()
                    .bg(t.control)
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .text_color(t.faint)
                    .child("Search"),
            )
    }

    fn composer(&self) -> impl IntoElement {
        let t = &self.theme;
        div()
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(16.))
            .h(px(52.))
            .px(px(10.))
            .rounded_full()
            .flex()
            .items_center()
            .gap_3()
            .glass(self.material(10., 0.6, 16., 0.8))
            .bg(t.bar)
            .border_1()
            .border_color(t.bar_edge)
            .shadow(vec![gpui::BoxShadow {
                color: hsla(0., 0., 0., if t.dark { 0.35 } else { 0.12 }),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                div()
                    .size(px(32.))
                    .rounded_full()
                    .bg(t.control)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .text_size(px(20.))
                    .child("+"),
            )
            .child(
                div()
                    .flex_1()
                    .text_color(t.faint)
                    .text_size(px(15.))
                    .child("Message #general"),
            )
            .child(div().text_color(t.muted).text_size(px(18.)).child("☺"))
            .child(
                div()
                    .pr_2()
                    .text_color(t.muted)
                    .text_size(px(13.))
                    .child("GIF"),
            )
    }

    /// Who is typing, laid out right to left: the one element that is.
    fn typing(&self) -> impl IntoElement {
        let t = &self.theme;
        let dot = |color: u32| div().size(px(8.)).rounded_full().bg(rgb(color));
        div()
            .absolute()
            .right(px(28.))
            .bottom(px(80.))
            .rtl()
            .h(px(30.))
            .px_3()
            .rounded_full()
            .flex()
            .items_center()
            .gap_2()
            .glass(self.material(5., 0.6, 0., 0.8))
            .bg(if t.dark {
                hsla(228. / 360., 0.1, 0.1, 0.35)
            } else {
                hsla(0., 0., 1., 0.45)
            })
            .border_1()
            .border_color(t.bar_edge)
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(dot(0xa78bfa))
                    .child(dot(0x60a5fa))
                    .child(dot(0xf472b6)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(t.text)
                    .child("لیلا و نیما دارند می‌نویسند"),
            )
    }

    fn toolbar(&self) -> impl IntoElement {
        let t = &self.theme;
        let icon = |label: &'static str| {
            div()
                .size(px(28.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .text_color(t.muted)
                .hover(|s| s.bg(t.control))
                .child(label)
        };
        div()
            .absolute()
            .top(px(-14.))
            .right(px(20.))
            .p(px(3.))
            .rounded(px(10.))
            .flex()
            .gap(px(2.))
            .invisible()
            .group_hover("message", |s| s.visible())
            .glass(self.material(5., 0.6, 0., 0.8))
            .bg(if t.dark {
                hsla(228. / 360., 0.1, 0.12, 0.45)
            } else {
                hsla(0., 0., 1., 0.55)
            })
            .border_1()
            .border_color(t.bar_edge)
            .child(icon("☺"))
            .child(icon("↩"))
            .child(icon("✎"))
            .child(icon("⋯"))
    }

    fn message(&self, index: usize, message: &Message, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let initials: String = message.author.chars().take(1).collect();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_color(rgb(message.color))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(message.author),
                    )
                    .child(
                        div()
                            .text_color(t.faint)
                            .text_size(px(12.))
                            .child(message.time),
                    ),
            )
            .child(
                div()
                    .text_color(t.text)
                    .text_size(px(15.))
                    .child(SharedString::from(message.text)),
            );
        if let Some(code) = message.code {
            body = body.child(
                div()
                    .mt_1()
                    .p_3()
                    .rounded(px(8.))
                    .bg(t.code)
                    .border_1()
                    .border_color(t.bar_edge)
                    .font_family("Consolas")
                    .text_size(px(13.))
                    .text_color(if t.dark { rgb(0x7dd3fc) } else { rgb(0x0369a1) })
                    .children(
                        code.lines()
                            .map(|line| div().child(SharedString::from(line))),
                    ),
            );
        }
        if let Some((title, text, color)) = message.embed {
            body = body.child(
                div()
                    .mt_1()
                    .max_w(px(560.))
                    .rounded(px(8.))
                    .bg(t.card)
                    .border_l_4()
                    .border_color(rgb(color))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_color(rgb(color))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(title),
                    )
                    .child(div().text_color(t.muted).text_size(px(14.)).child(text)),
            );
        }
        if let Some(picture) = message.picture {
            body = body.child(
                img(picture(&self.pictures))
                    .mt_1()
                    .w(px(560.))
                    .h(px(315.))
                    .rounded(px(12.)),
            );
        }
        if !message.reactions.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .gap_1()
                    .mt_1()
                    .children(message.reactions.iter().map(|(emoji, count)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .h(px(26.))
                            .rounded(px(8.))
                            .bg(t.control)
                            .border_1()
                            .border_color(t.bar_edge)
                            .text_size(px(13.))
                            .text_color(t.muted)
                            .child(*emoji)
                            .child(count.to_string())
                    })),
            );
        }
        div()
            .id(("message", index))
            .group("message")
            .relative()
            .flex()
            .gap_4()
            .px_4()
            .py_2()
            .hover(|s| s.bg(t.hover))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.scene = Scene::Menu(event.position);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(message.color))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0x111214))
                    .font_weight(FontWeight::BOLD)
                    .child(initials),
            )
            .child(body)
            .child(self.toolbar())
    }

    fn menu(&self, position: Point<Pixels>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let item = |label: &'static str, key: &'static str, danger: bool| {
            div()
                .id(label)
                .h(px(32.))
                .px_2()
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(14.))
                .text_color(if danger { t.danger } else { t.text })
                .hover(|s| {
                    if danger {
                        s.bg(t.danger).text_color(rgb(0xffffff))
                    } else {
                        s.bg(t.control)
                    }
                })
                .child(label)
                .child(div().text_size(px(12.)).text_color(t.faint).child(key))
        };
        let separator = || div().my_1().mx_2().h(px(1.)).bg(t.bar_edge);
        deferred(
            anchored().position(position).child(
                div()
                    .id("menu")
                    .w(px(232.))
                    .p(px(6.))
                    .rounded(px(12.))
                    .flex()
                    .flex_col()
                    .glass(self.material(22., 0.3, 12., 0.5))
                    .bg(t.menu)
                    .border_1()
                    .border_color(t.bar_edge)
                    .shadow(vec![gpui::BoxShadow {
                        color: hsla(0., 0., 0., if t.dark { 0.45 } else { 0.16 }),
                        offset: point(px(0.), px(12.)),
                        blur_radius: px(32.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.scene = Scene::Chat;
                        cx.notify();
                    }))
                    .child(item("Add Reaction", "", false))
                    .child(item("Reply", "R", false))
                    .child(item("Forward", "F", false))
                    .child(item("Copy Text", "Ctrl C", false))
                    .child(item("Pin Message", "P", false))
                    .child(separator())
                    .child(item("Mark Unread", "Alt", false))
                    .child(item("Copy Message Link", "", false))
                    .child(separator())
                    .child(item("Delete Message", "Del", true)),
            ),
        )
        .with_priority(1)
    }

    fn dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let close = cx.listener(|this, _, _, cx| {
            this.scene = Scene::Chat;
            cx.notify();
        });
        deferred(
            div()
                .id("scrim")
                .absolute()
                .inset_0()
                .bg(t.scrim)
                .flex()
                .items_center()
                .justify_center()
                .on_click(close)
                .child(
                    div()
                        .id("dialog")
                        .w(px(440.))
                        .p_6()
                        .rounded(px(20.))
                        .flex()
                        .flex_col()
                        .gap_4()
                        .glass(self.material(28., 0.25, 18., 0.5))
                        .bg(t.dialog)
                        .border_1()
                        .border_color(t.bar_edge)
                        .shadow(vec![gpui::BoxShadow {
                            color: hsla(0., 0., 0., 0.4),
                            offset: point(px(0.), px(20.)),
                            blur_radius: px(48.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child("Leave Bisim Lounge?"),
                        )
                        .child(
                            div().text_size(px(15.)).text_color(t.muted).child(
                                "You will not be able to rejoin unless you are invited again.",
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_3()
                                .mt_2()
                                .child(
                                    div()
                                        .id("cancel")
                                        .h(px(38.))
                                        .px_4()
                                        .rounded(px(10.))
                                        .flex()
                                        .items_center()
                                        .bg(t.control)
                                        .border_1()
                                        .border_color(t.bar_edge)
                                        .text_size(px(14.))
                                        .text_color(t.text)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.scene = Scene::Chat;
                                            cx.notify();
                                        }))
                                        .child("Cancel"),
                                )
                                .child(
                                    div()
                                        .h(px(38.))
                                        .px_4()
                                        .rounded(px(10.))
                                        .flex()
                                        .items_center()
                                        .bg(t.danger)
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .child("Leave Server"),
                                ),
                        ),
                ),
        )
        .with_priority(1)
    }
}

impl Render for GlassChat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.step_autoscroll(window);
        if let Some(y) = self.initial_scroll.take() {
            self.scroll.set_offset(point(px(0.), -y));
        }
        let t = &self.theme;
        let rows: Vec<_> = self
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| self.message(index, message, cx).into_any_element())
            .collect();
        div()
            .size_full()
            .relative()
            .bg(t.page)
            .text_color(t.text)
            .font_family("Segoe UI")
            .child(
                div()
                    .id("messages")
                    .absolute()
                    .inset_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .pt(px(68.))
                            .pb(px(96.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(rows),
                    ),
            )
            .child(self.header(cx))
            .child(self.typing())
            .child(self.composer())
            .when_some(
                match self.scene {
                    Scene::Menu(position) => Some(self.menu(position, cx).into_any_element()),
                    Scene::Dialog => Some(self.dialog(cx).into_any_element()),
                    Scene::Chat => None,
                },
                |root, overlay| root.child(overlay),
            )
    }
}

impl Pictures {
    fn draw() -> Pictures {
        Pictures {
            alps: picture(alps),
            city: picture(city),
            sea: picture(sea),
            tiles: picture(tiles),
            dunes: picture(dunes),
            paper: picture(paper),
        }
    }
}

const PICTURE: (u32, u32) = (1120, 630);

/// A flat illustration: `shade` gives the colour at each point of a unit
/// wide frame (y from 0 at the top to the frame's height), sampled four
/// times a pixel, stored as the atlas takes it (BGRA).
fn picture(shade: fn(f32, f32) -> [f32; 3]) -> Arc<RenderImage> {
    let (width, height) = PICTURE;
    let mut buffer = image::RgbaImage::new(width, height);
    let scale = 1.0 / width as f32;
    for (x, y, pixel) in buffer.enumerate_pixels_mut() {
        let mut sum = [0.0f32; 3];
        for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let c = shade((x as f32 + dx) * scale, (y as f32 + dy) * scale);
            for i in 0..3 {
                sum[i] += c[i] * 0.25;
            }
        }
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        *pixel = image::Rgba([byte(sum[2]), byte(sum[1]), byte(sum[0]), 255]);
    }
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        buffer
    )]))
}

fn hex(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 0xff) as f32 / 255.0,
        ((color >> 8) & 0xff) as f32 / 255.0,
        (color & 0xff) as f32 / 255.0,
    ]
}

/// The height of a ridge at `x`: a few sines, for mountains and dunes.
fn ridge(x: f32, base: f32, waves: &[(f32, f32, f32)]) -> f32 {
    base + waves
        .iter()
        .map(|(amplitude, frequency, phase)| amplitude * (x * frequency + phase).sin())
        .sum::<f32>()
}

/// A white page with grey text and a blue button, as a screenshot of a
/// web page: the brightest thing a chat shows under its glass.
fn paper(x: f32, y: f32) -> [f32; 3] {
    let white = hex(0xffffff);
    if y < 0.05 {
        return hex(0xf3f4f6);
    }
    let line = |top: f32, left: f32, right: f32, height: f32| {
        y >= top && y < top + height && x >= left && x < right
    };
    if line(0.12, 0.30, 0.70, 0.035) {
        return hex(0x111827);
    }
    for (i, right) in [0.66, 0.62, 0.68].iter().enumerate() {
        if line(0.20 + i as f32 * 0.04, 0.34, *right, 0.014) {
            return hex(0x9ca3af);
        }
    }
    if line(0.34, 0.30, 0.70, 0.05) && !line(0.343, 0.302, 0.698, 0.044) {
        return hex(0xd1d5db);
    }
    if line(0.42, 0.30, 0.70, 0.05) {
        return hex(0x2563eb);
    }
    white
}

fn alps(x: f32, y: f32) -> [f32; 3] {
    let sun = ((x - 0.72).powi(2) + (y - 0.17).powi(2)).sqrt();
    if y < ridge(
        x,
        0.30,
        &[(0.08, 9.0, 0.4), (0.03, 23.0, 1.0), (0.012, 61.0, 0.2)],
    ) {
        if sun < 0.055 {
            return hex(0xfff4d6);
        }
        return hex(0x7cc4f2);
    }
    if y < ridge(
        x,
        0.33,
        &[(0.08, 9.0, 0.4), (0.03, 23.0, 1.0), (0.012, 61.0, 0.2)],
    ) {
        return hex(0xf8fafc);
    }
    if y < ridge(x, 0.40, &[(0.06, 6.0, 2.0), (0.02, 31.0, 0.5)]) {
        return hex(0x5b7fa6);
    }
    if y < ridge(x, 0.46, &[(0.04, 4.0, 1.0), (0.015, 40.0, 0.0)]) {
        return hex(0x2f6b4f);
    }
    if y < 0.47 {
        return hex(0x1f4d3a);
    }
    // The lake, its reflections in bands.
    let band = ((y - 0.47) * 140.0).floor() as i32;
    if band % 3 == 0 && ((x * 37.0 + band as f32 * 0.7).sin() > 0.2) {
        hex(0x9bd5f5)
    } else {
        hex(0x1e88c8)
    }
}

fn city(x: f32, y: f32) -> [f32; 3] {
    let moon = ((x - 0.18).powi(2) + (y - 0.12).powi(2)).sqrt();
    let column = (x * 26.0).floor();
    let top = 0.18 + 0.28 * ((column * 12.9898).sin() * 43_758.547).fract().abs();
    if y < top {
        if moon < 0.04 {
            return hex(0xfde68a);
        }
        return if y < 0.2 {
            hex(0x1e1b4b)
        } else {
            hex(0x312e81)
        };
    }
    let cell_x = (x * 26.0).fract();
    let cell_y = ((y - top) * 90.0).fract();
    let lit =
        (((x * 104.0).floor() * 7.0 + ((y * 90.0).floor()) * 13.0).sin() * 1000.0).fract() > 0.45;
    if cell_x > 0.12 && cell_x < 0.88 && cell_y > 0.25 && cell_y < 0.75 && lit {
        let hue = ((column * 3.7).sin() * 100.0).fract().abs();
        return if hue > 0.6 {
            hex(0xfbbf24)
        } else if hue > 0.3 {
            hex(0xfb923c)
        } else {
            hex(0xf472b6)
        };
    }
    if cell_x < 0.06 || cell_x > 0.94 {
        return hex(0x0f0d24);
    }
    hex(0x1c1a3a)
}

fn sea(x: f32, y: f32) -> [f32; 3] {
    let sun = ((x - 0.5).powi(2) + (y - 0.30).powi(2)).sqrt();
    if y < 0.30 {
        if sun < 0.09 {
            return hex(0xfff1c1);
        }
        return if y < 0.15 {
            hex(0xfdba74)
        } else {
            hex(0xfb923c)
        };
    }
    // A sail.
    let sail_x = (x - 0.30) / 0.08;
    let sail_y = (0.40 - y) / 0.14;
    if (0.0..1.0).contains(&sail_x) && (0.0..1.0).contains(&sail_y) && sail_x < 1.0 - sail_y {
        return hex(0xffffff);
    }
    if (0.26..0.40).contains(&x) && (0.40..0.425).contains(&y) {
        return hex(0x7c2d12);
    }
    let wave = (x * 60.0 + (y * 200.0).sin() * 1.5).sin();
    if wave > 0.85 && y > 0.32 {
        return hex(0xfde68a);
    }
    if y < 0.42 {
        hex(0x0e7490)
    } else {
        hex(0x155e75)
    }
}

fn tiles(x: f32, y: f32) -> [f32; 3] {
    // An eight pointed star pattern on a grid, in tile colours.
    let cells = 9.0;
    let (cx, cy) = ((x * cells).fract() - 0.5, (y * cells).fract() - 0.5);
    let row = (y * cells).floor() as i32;
    let col = (x * cells).floor() as i32;
    let square = cx.abs().max(cy.abs());
    let diamond = (cx.abs() + cy.abs()) / std::f32::consts::SQRT_2;
    let star = square.min(diamond);
    let palette = [0x1d4ed8, 0x0d9488, 0xf59e0b, 0xdc2626, 0x7c3aed];
    let accent = hex(palette[((row * 3 + col * 7).rem_euclid(5)) as usize]);
    if star < 0.16 {
        return hex(0xfef3c7);
    }
    if star < 0.30 {
        return accent;
    }
    if star < 0.33 {
        return hex(0xfef3c7);
    }
    if square > 0.47 {
        return hex(0x0f172a);
    }
    hex(0x0f3d5e)
}

fn dunes(x: f32, y: f32) -> [f32; 3] {
    let sun = ((x - 0.25).powi(2) + (y - 0.20).powi(2)).sqrt();
    if y < ridge(x, 0.30, &[(0.05, 5.0, 0.0), (0.02, 13.0, 1.3)]) {
        if sun < 0.07 {
            return hex(0xfffbeb);
        }
        return if y < 0.12 {
            hex(0xf97316)
        } else {
            hex(0xfdba74)
        };
    }
    let near = ridge(x, 0.40, &[(0.06, 4.0, 2.2), (0.02, 11.0, 0.3)]);
    let far = ridge(x, 0.33, &[(0.04, 7.0, 0.9)]);
    if y < far.max(0.0) {
        return hex(0xf59e0b);
    }
    if y < near {
        // The lit and the shaded face of a dune.
        let slope = (x * 4.0 + 2.2).cos();
        return if slope > 0.0 {
            hex(0xd97706)
        } else {
            hex(0xb45309)
        };
    }
    let slope = (x * 6.0 + 0.8).cos();
    if slope > 0.0 {
        hex(0xea580c)
    } else {
        hex(0xc2410c)
    }
}

fn run_example() {
    application().run(|cx: &mut App| {
        // Each paragraph starts on its own side, as Bisim's messages do (opt-in).
        cx.set_global(gpui::TextStart::Paragraph);
        let bounds = Bounds::centered(None, size(px(980.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Measured scrolling keeps its pace whether the window has the
                // focus or not.
                inactive_frame_interval: std::env::var("BISIM_GLASS_AUTOSCROLL")
                    .is_err()
                    .then(|| Duration::from_micros(33_333)),
                ..Default::default()
            },
            |window, cx| {
                if let Some(specs) = window.gpu_specs() {
                    println!(
                        "adapter: {} ({}){}",
                        specs.device_name,
                        specs.driver_name,
                        if specs.is_software_emulated {
                            ", software"
                        } else {
                            ""
                        }
                    );
                }
                cx.new(|_| GlassChat::new())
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
