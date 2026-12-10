//! Tests of the performance monitor's core (`bisim::monitor`).
//!
//! First the gate everything else rests on: an element wrapped by `part()`
//! is drawn exactly as the element alone, the monitor on, off or turned on
//! partway. The app cannot test its own wraps, so the gate covers the shapes
//! it wraps (an entity view, cached or not and built again on its own, a
//! scrolling `div` with an id and a `list`, each on its scroll layer too, content
//! under `deferred` and `anchored`, a focus handle with a key context), in
//! both directions, and it is shown to fail on two wrappers that are not
//! transparent.

use crate::bisim::monitor::{self, part};
use crate::{
    A11ySubtreeBuilder, AnyElement, App, AppContext as _, Bounds, Context, DevicePixels, Element,
    ElementId, Entity, FocusHandle, Font, FontId, FontMetrics, FontRun, GlobalElementId, GlyphId,
    Hsla, InspectorElementId, InteractiveElement as _, IntoElement, LayoutDirection, LayoutId,
    LayoutStats, LineLayout, ListAlignment, ListOffset, ListState, NoopTextSystem,
    ParentElement as _, Pixels, PlatformTextSystem, Render, RenderGlyphParams, Result,
    ScrollHandle, Size, StatefulInteractiveElement as _, StyleRefinement, Styled as _,
    TestAppContext, TextRenderingMode, Window, WindowHandle, anchored, deferred, div, hsla, list,
    point, px, size,
};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The monitor is on or off for the whole process while its state is kept
/// per thread, and tests run on threads side by side: the tests that turn
/// it on hold this, and leave it off.
static SERIAL: Mutex<()> = Mutex::new(());

struct Serial(#[allow(dead_code)] MutexGuard<'static, ()>);

fn serial() -> Serial {
    let guard = SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    monitor::forget_for_tests();
    Serial(guard)
}

impl Drop for Serial {
    fn drop(&mut self) {
        monitor::forget_for_tests();
    }
}

/// The no-op text system, except that every glyph rasterizes to a small box,
/// so text paints a sprite per glyph and where each glyph went is compared.
struct GlyphBoxTextSystem(NoopTextSystem);

impl PlatformTextSystem for GlyphBoxTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.0.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.0.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, _params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        Ok(Bounds {
            origin: point(DevicePixels(0), DevicePixels(-8)),
            size: size(DevicePixels(5), DevicePixels(9)),
        })
    }

    fn rasterize_glyph(
        &self,
        _params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        let area = raster_bounds.size.width.0 * raster_bounds.size.height.0;
        Ok((raster_bounds.size, vec![u8::MAX; area as usize]))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

fn test_context() -> TestAppContext {
    TestAppContext::with_text_system(Arc::new(GlyphBoxTextSystem(NoopTextSystem)))
}

const PALETTE: [Hsla; 4] = [
    hsla(0.0, 0.0, 0.1, 1.0),
    hsla(0.6, 0.7, 0.5, 1.0),
    hsla(0.3, 0.6, 0.4, 1.0),
    hsla(0.0, 0.8, 0.6, 1.0),
];

/// A delegate that forwards every method of `Element` and nothing more, as
/// one written without knowing that an erased element boxed again gets a
/// draw of its own (a layout key, a dispatch node). Not transparent around
/// an `AnyElement`, on purpose.
struct Plain<E>(E);

impl<E: Element> Element for Plain<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.0.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.0.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.0.prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .paint(id, inspector, bounds, layout, prepaint, window, cx)
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.0.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.0.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.0.a11y_synthetic_children(prepaint, builder);
    }
}

/// How the element at the shape's place is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrap {
    Bare,
    /// `part()` around the element as it was built.
    Part,
    /// `part()` around the element erased first, as `.children(menu)` hands
    /// over an `Option<AnyElement>`.
    PartAny,
    /// `part()` around `part()` around the element erased first: an area
    /// whose content is a part of its own.
    Nested,
    /// [`Plain`] around `part()` around the element: a part inside a
    /// delegate of the app's or GPUI Kit's, which draws it as an `Element`.
    Delegated,
    /// Not transparent, on purpose: a `div` around the element.
    ExtraDiv,
    /// Not transparent, on purpose: [`Plain`] around the element erased.
    Reboxed,
}

fn wrap<E: IntoElement>(how: Wrap, key: &'static str, element: E) -> AnyElement {
    match how {
        Wrap::Bare => element.into_any_element(),
        Wrap::Part => part(key, || element).into_any_element(),
        Wrap::PartAny => part(key, || element.into_any_element()).into_any_element(),
        Wrap::Nested => {
            part(key, || part("nested", || element.into_any_element())).into_any_element()
        }
        Wrap::Delegated => Plain(part(key, || element)).into_any_element(),
        Wrap::ExtraDiv => div().child(element).into_any_element(),
        Wrap::Reboxed => Plain(element.into_any_element()).into_any_element(),
    }
}

/// What the app wraps, and where the nested view sits in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// An entity view: the members list, a channel's messages.
    View,
    /// An entity view drawn as a cached view.
    CachedView,
    /// A scrolling `div` with an id: the channel list.
    Scroll,
    /// A `list`: the messages.
    List,
    /// A `list` in a window with accessibility off, as a window is drawn
    /// with no screen reader: a list keeps a scroll layer only then (the
    /// layer holds rows its viewport does not show), so its rows are drawn
    /// on the layer, as the messages and the channel list are for most.
    ListWithoutA11y,
    /// `part(deferred(anchored(..)))`: a popover mounted in place.
    DeferredAround,
    /// `deferred(anchored(part(..)))`: the Settings overlay, a picker, the
    /// profile card.
    DeferredInside,
    /// A focus handle with a key context and a key listener: the message box.
    Focus,
}

const SHAPES: [Shape; 8] = [
    Shape::View,
    Shape::CachedView,
    Shape::Scroll,
    Shape::List,
    Shape::ListWithoutA11y,
    Shape::DeferredAround,
    Shape::DeferredInside,
    Shape::Focus,
];

/// A view nested in the shape, notified on its own to be built again alone.
/// Its content is a part too when the shape is.
struct Panel {
    wrap: Wrap,
    count: usize,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = div()
            .flex()
            .flex_col()
            .w(px(120.))
            .bg(PALETTE[self.count % PALETTE.len()])
            .child(format!("panel {}", self.count))
            .child(
                div()
                    .h(px(6.))
                    .bg(PALETTE[(self.count + 1) % PALETTE.len()]),
            );
        match self.wrap {
            Wrap::Part | Wrap::PartAny | Wrap::Nested | Wrap::Delegated => {
                wrap(self.wrap, "panel", body)
            }
            Wrap::Bare | Wrap::ExtraDiv | Wrap::Reboxed => body.into_any_element(),
        }
    }
}

struct Host {
    shape: Shape,
    wrap: Wrap,
    tick: usize,
    panel: Entity<Panel>,
    list: ListState,
    scroll: ScrollHandle,
    focus: FocusHandle,
    keys: Rc<Cell<usize>>,
}

impl Host {
    fn new(shape: Shape, wrap: Wrap, cx: &mut Context<Self>) -> Self {
        Host {
            shape,
            wrap,
            tick: 0,
            panel: cx.new(|_| Panel { wrap, count: 0 }),
            list: ListState::new(12, ListAlignment::Top, px(0.)),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            keys: Rc::default(),
        }
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        let how = self.wrap;
        let panel = self.panel.clone();
        match self.shape {
            Shape::View => wrap(how, "view", panel),
            Shape::CachedView => wrap(
                how,
                "view",
                panel.cached(StyleRefinement::default().w(px(140.)).h(px(60.))),
            ),
            Shape::Scroll => wrap(
                how,
                "scroll",
                div()
                    .id("scroll")
                    .role(accesskit::Role::List)
                    .aria_label("rows")
                    .h(px(90.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(panel)
                    .children((0..12).map(|ix| {
                        div()
                            .h(px(16.))
                            .bg(PALETTE[ix % PALETTE.len()])
                            .child(format!("row {ix}"))
                    })),
            ),
            Shape::List | Shape::ListWithoutA11y => {
                let rows = list(self.list.clone(), move |ix, _, _| {
                    if ix == 1 {
                        div().child(panel.clone()).into_any_element()
                    } else {
                        div()
                            .h(px(14. + ix as f32))
                            .bg(PALETTE[ix % PALETTE.len()])
                            .child(format!("message {ix}"))
                            .into_any_element()
                    }
                })
                .h(px(90.));
                wrap(how, "list", rows)
            }
            Shape::DeferredAround => div()
                .relative()
                .size(px(60.))
                .child(wrap(
                    how,
                    "popover",
                    deferred(anchored().child(div().bg(PALETTE[2]).child(panel))),
                ))
                .into_any_element(),
            Shape::DeferredInside => div()
                .relative()
                .size(px(60.))
                .child(deferred(anchored().child(wrap(
                    how,
                    "popover",
                    div().bg(PALETTE[2]).child(panel),
                ))))
                .into_any_element(),
            Shape::Focus => {
                let keys = self.keys.clone();
                wrap(
                    how,
                    "composer",
                    div()
                        .id("composer")
                        .role(accesskit::Role::TextInput)
                        .aria_label("message")
                        .track_focus(&self.focus)
                        .key_context("Composer")
                        .on_key_down(cx.listener(move |_, _, _, cx| {
                            keys.set(keys.get() + 1);
                            cx.notify();
                        }))
                        .child(panel),
                )
            }
        }
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An opaque background, as the app's panels have, and a header tall
        // enough for its line: a scroll layer's tiles are cleared with what
        // lies under the container, which must be one opaque colour, with
        // nothing else (the header's glyphs) reaching into it, for the
        // container to get a layer.
        div()
            .size_full()
            .bg(PALETTE[0])
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .bg(PALETTE[self.tick % PALETTE.len()])
                    .child(format!("header {}", self.tick)),
            )
            .child(div().flex_1().child(self.content(cx)))
            .child(div().h(px(10.)).bg(PALETTE[3]))
    }
}

/// What a window drew in a frame, as two windows can be compared by.
#[derive(Debug, PartialEq)]
struct Drawn {
    scene: Vec<String>,
    /// What the scene draws with each composited scroll layer's tiles
    /// replaced by the content they hold, which `scene` does not show.
    painted: Vec<String>,
    layout_nodes: usize,
    dispatch: Vec<String>,
    a11y: Vec<String>,
    stats: LayoutStats,
    keys: usize,
}

/// The accessibility tree a window last sent, node by node from the root,
/// each named by its path rather than its id.
fn a11y(window: &Window) -> Vec<String> {
    let Some(tree) = crate::fast::a11y::last_tree(window) else {
        return vec!["no tree".into()];
    };
    let nodes: collections::FxHashMap<accesskit::NodeId, &accesskit::Node> =
        tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut lines = Vec::new();
    let mut stack = vec![(crate::window::a11y::ROOT_NODE_ID, String::from("r"))];
    while let Some((id, path)) = stack.pop() {
        let Some(node) = nodes.get(&id) else {
            lines.push(format!("{path} not sent"));
            continue;
        };
        if id == tree.focus {
            lines.push(format!("focus {path}"));
        }
        for (ix, child) in node.children().iter().enumerate().rev() {
            stack.push((*child, format!("{path}.{ix}")));
        }
        let mut bare = (*node).clone();
        bare.clear_children();
        lines.push(format!("{path} {bare:?}"));
    }
    lines
}

fn drawn(window: &mut Window, keys: usize) -> Drawn {
    let dispatch = window
        .rendered_frame
        .dispatch_tree
        .nodes
        .iter()
        .map(|node| {
            format!(
                "{:?} {:?} focus {} view {} keys {} actions {}",
                node.parent,
                node.context,
                node.focus_id.is_some(),
                node.view_id.is_some(),
                node.key_listeners.len(),
                node.action_listeners.len(),
            )
        })
        .collect();
    let stats = LayoutStats {
        build_time: Duration::ZERO,
        prepaint_time: Duration::ZERO,
        paint_time: Duration::ZERO,
        compute_layout_time: Duration::ZERO,
        measure_time: Duration::ZERO,
        shape_time: Duration::ZERO,
        ..window.layout_stats()
    };
    Drawn {
        scene: window.describe_rendered_frame(),
        painted: window.painted_primitives(),
        layout_nodes: window.layout_node_count(),
        dispatch,
        a11y: a11y(window),
        stats,
        keys,
    }
}

/// A frame of the gate, and what changes before it.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// The first frame.
    First,
    /// The host notified: built again, the nested view drawn from last frame.
    Host,
    /// The nested view notified alone: built again on its own.
    Panel,
    /// The shape scrolled (a scrolling `div` and a `list`), the host notified.
    Scroll,
    /// The pointer's wheel over a shape that scrolls, 10 px down, and nothing
    /// else: a scrolling `div` or a `list` scrolled on the frame before too
    /// is given a scroll layer, painted into, and on a frame after
    /// composited. Nothing in the other shapes, whose frames stay as they
    /// were.
    Wheel,
    /// A key pressed in the focused element.
    Key,
}

const STEPS: [Step; 13] = [
    Step::First,
    Step::Host,
    Step::Panel,
    Step::Scroll,
    // The second frame in a row that scrolls: the layer is painted.
    Step::Wheel,
    // Only scrolled: the layer is composited, its content not drawn.
    Step::Wheel,
    Step::Wheel,
    // The nested view, inside the layer, built again alone: painted again.
    Step::Panel,
    Step::Wheel,
    Step::Key,
    // The view holding the layer built again: the layer painted again.
    Step::Host,
    Step::Panel,
    Step::Host,
];

/// When the gate turns the monitor on partway: the frames before it are
/// drawn with the monitor off, the layer painted among them, and the frames
/// from it on, the layer composited among them, with the monitor on.
const TURN_ON_AT: usize = 5;

/// The monitor through the gate's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Monitor {
    Off,
    On,
    /// Off, then on from the frame [`TURN_ON_AT`], as opening the monitor
    /// turns it on while the windows are drawn.
    TurnedOn,
}

fn draw(cx: &mut TestAppContext, window: WindowHandle<Host>) {
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
}

fn take(cx: &mut TestAppContext, window: WindowHandle<Host>) -> Drawn {
    window
        .update(cx, |host, window, _| {
            let keys = host.keys.get();
            drawn(window, keys)
        })
        .unwrap()
}

/// Drives a window of each wrap through the gate's frames, returning what
/// each drew in each frame, and the parts the monitor timed in each. The
/// monitor is turned on before the frame `turn_on_at`, if given.
fn run(
    shape: Shape,
    direction: LayoutDirection,
    wraps: &[Wrap],
    turn_on_at: Option<usize>,
) -> (Vec<Vec<Drawn>>, Vec<Vec<monitor::PartTime>>) {
    let mut cx = test_context();
    let windows: Vec<WindowHandle<Host>> = wraps
        .iter()
        .map(|&how| {
            cx.add_window(move |window, cx| {
                window.set_layout_direction(direction);
                window.set_a11y_active_for_tests(shape != Shape::ListWithoutA11y);
                Host::new(shape, how, cx)
            })
        })
        .collect();
    let scrolls = matches!(shape, Shape::Scroll | Shape::List | Shape::ListWithoutA11y);
    let mut frames: Vec<Vec<Drawn>> = windows.iter().map(|_| Vec::new()).collect();
    for (ix, step) in STEPS.into_iter().enumerate() {
        if turn_on_at == Some(ix) {
            monitor::set_enabled(true);
        }
        for &window in &windows {
            cx.update_window(window.into(), |_, window, _| window.reset_layout_stats())
                .unwrap();
        }
        for &window in &windows {
            match step {
                Step::First => {
                    draw(&mut cx, window);
                    window
                        .update(&mut cx, |host, window, cx| window.focus(&host.focus, cx))
                        .unwrap();
                    draw(&mut cx, window);
                }
                Step::Host => {
                    window
                        .update(&mut cx, |host, _, cx| {
                            host.tick += 1;
                            cx.notify();
                        })
                        .unwrap();
                }
                Step::Panel => {
                    let panel = window.read_with(&cx, |host, _| host.panel.clone()).unwrap();
                    panel.update(&mut cx, |panel, cx| {
                        panel.count += 1;
                        cx.notify();
                    });
                }
                Step::Scroll => {
                    window
                        .update(&mut cx, |host, _, cx| {
                            host.scroll.set_offset(point(px(0.), px(-30.)));
                            host.list.scroll_to(ListOffset {
                                item_ix: 0,
                                offset_in_item: px(5.),
                            });
                            cx.notify();
                        })
                        .unwrap();
                }
                Step::Wheel if scrolls => {
                    cx.update_window(window.into(), |_, window, cx| {
                        window.dispatch_event(
                            crate::PlatformInput::Scroll(crate::ScrollEvent {
                                position: point(px(30.), px(60.)),
                                delta: crate::ScrollDelta::Pixels(point(px(0.), px(-10.))),
                                touch_phase: crate::TouchPhase::Moved,
                                ..Default::default()
                            }),
                            cx,
                        );
                    })
                    .unwrap();
                }
                Step::Wheel => {}
                Step::Key => {
                    cx.simulate_keystrokes(window.into(), "a");
                }
            }
            // Updates draw the windows they leave dirty as they flush; a
            // window left dirty otherwise is drawn here.
            let dirty = cx
                .update_window(window.into(), |_, window, _| window.invalidator.is_dirty())
                .unwrap();
            if dirty {
                draw(&mut cx, window);
            }
        }
        for (ix, &window) in windows.iter().enumerate() {
            frames[ix].push(take(&mut cx, window));
        }
    }
    let parts = windows
        .iter()
        .map(|window| monitor::parts(window.window_id()))
        .collect();
    (frames, parts)
}

fn first_difference(a: &[Drawn], b: &[Drawn]) -> Option<(usize, String)> {
    a.iter().zip(b).enumerate().find_map(|(ix, (a, b))| {
        if a == b {
            return None;
        }
        let what = if a.scene != b.scene {
            let line = a
                .scene
                .iter()
                .zip(&b.scene)
                .position(|(a, b)| a != b)
                .unwrap_or(a.scene.len().min(b.scene.len()));
            format!(
                "scene at line {line} ({} lines against {}): {:?} against {:?}",
                a.scene.len(),
                b.scene.len(),
                a.scene.get(line),
                b.scene.get(line)
            )
        } else if a.painted != b.painted {
            let line = a
                .painted
                .iter()
                .zip(&b.painted)
                .position(|(a, b)| a != b)
                .unwrap_or(a.painted.len().min(b.painted.len()));
            format!(
                "what was painted, the layers' content in, at line {line}: {:?} against {:?}",
                a.painted.get(line),
                b.painted.get(line)
            )
        } else if a.layout_nodes != b.layout_nodes {
            format!("layout nodes {} against {}", a.layout_nodes, b.layout_nodes)
        } else if a.dispatch != b.dispatch {
            format!(
                "dispatch tree of {} nodes against {}",
                a.dispatch.len(),
                b.dispatch.len()
            )
        } else if a.a11y != b.a11y {
            let line = a
                .a11y
                .iter()
                .zip(&b.a11y)
                .position(|(a, b)| a != b)
                .unwrap_or(a.a11y.len().min(b.a11y.len()));
            format!(
                "accessibility tree at line {line}: {:?} against {:?}",
                a.a11y.get(line),
                b.a11y.get(line)
            )
        } else if a.stats != b.stats {
            format!("layout stats {:?} against {:?}", a.stats, b.stats)
        } else {
            format!("keys heard {} against {}", a.keys, b.keys)
        };
        Some((ix, what))
    })
}

const WRAPS: [Wrap; 7] = [
    Wrap::Bare,
    Wrap::Part,
    Wrap::PartAny,
    Wrap::Nested,
    Wrap::Delegated,
    Wrap::ExtraDiv,
    Wrap::Reboxed,
];

fn gate(mode: Monitor) {
    let _serial = serial();
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        for shape in SHAPES {
            // Each run starts afresh: windows of another app may have the
            // same ids.
            monitor::forget_for_tests();
            monitor::set_enabled(mode == Monitor::On);
            let turn_on_at = (mode == Monitor::TurnedOn).then_some(TURN_ON_AT);
            let (frames, parts) = run(shape, direction, &WRAPS, turn_on_at);
            let bare = &frames[0];
            let context = format!("{shape:?}, {direction:?}, monitor {mode:?}");

            // On, the parts were timed, and only where there are parts.
            for (how, parts) in WRAPS.iter().zip(&parts) {
                let keys: Vec<&str> = parts.iter().map(|part| part.key).collect();
                let timed = mode != Monitor::Off
                    && matches!(
                        how,
                        Wrap::Part | Wrap::PartAny | Wrap::Nested | Wrap::Delegated
                    );
                assert_eq!(
                    !keys.is_empty(),
                    timed,
                    "{context}, {how:?}: parts timed {keys:?}"
                );
                if timed {
                    assert!(keys.contains(&"panel"), "{context}, {how:?}: {keys:?}");
                    assert_eq!(
                        keys.contains(&"nested"),
                        *how == Wrap::Nested,
                        "{context}, {how:?}: {keys:?}"
                    );
                    assert!(
                        parts.iter().all(|part| part.time > Duration::ZERO),
                        "{context}, {how:?}: {parts:?}"
                    );
                }
            }

            // The gate compares something: the frames draw (with an
            // accessibility tree where accessibility is on), the nested view
            // is built again alone, the key is heard.
            let a11y = shape != Shape::ListWithoutA11y;
            assert!(
                bare.iter()
                    .all(|frame| !frame.scene.is_empty() && (!a11y || frame.a11y.len() > 1)),
                "{context}: a frame drew nothing, or sent no accessibility tree"
            );
            // A view in a deferred draw is not always drawn from last frame
            // when the view around it is built, nor built again alone; one
            // in a list's row is drawn from last frame, but built with the
            // view that renders the rows; one in a scroll layer's content,
            // once the layer is painted, is built with the view holding the
            // container, which paints the layer again.
            let deferred = matches!(shape, Shape::DeferredAround | Shape::DeferredInside);
            let alone = !deferred && !matches!(shape, Shape::List | Shape::ListWithoutA11y);
            let mut layered = false;
            for (step, frame) in STEPS.iter().zip(bare) {
                let stats = &frame.stats;
                match step {
                    Step::Host => assert!(
                        stats.views_built >= 1 && (deferred || layered || stats.views_reused >= 1),
                        "{context}: the host was not built around the nested view drawn \
                         from last frame: {stats:?}"
                    ),
                    Step::Panel if alone && !layered => assert_eq!(
                        stats.views_built, 1,
                        "{context}: the nested view was not built again alone: {stats:?}"
                    ),
                    Step::Panel => assert!(
                        stats.views_built >= 1,
                        "{context}: the nested view was not built: {stats:?}"
                    ),
                    _ => {}
                }
                layered |= stats.layer_frames_repainted > 0;
            }
            if shape == Shape::Focus {
                assert_eq!(
                    bare.last().unwrap().keys,
                    1,
                    "{context}: the key was not heard"
                );
            }
            // The scrolling `div` and the `list` with accessibility off are
            // drawn on their scroll layer too: painted into before the frame
            // the monitor turns on at, composited from it on.
            if crate::fast::layers::COMPILED
                && matches!(shape, Shape::Scroll | Shape::ListWithoutA11y)
            {
                let (before, after) = bare.split_at(TURN_ON_AT);
                let painted: u64 = before
                    .iter()
                    .map(|frame| frame.stats.layer_frames_repainted)
                    .sum();
                let composited: u64 = after
                    .iter()
                    .map(|frame| frame.stats.layer_frames_composited)
                    .sum();
                assert!(
                    painted >= 1 && composited >= 1,
                    "{context}: the layer was painted into on {painted} frames before \
                     frame {TURN_ON_AT} and composited on {composited} from it on"
                );
            }

            for (how, wrapped) in WRAPS.iter().zip(&frames).skip(1) {
                let difference = first_difference(bare, wrapped);
                match how {
                    Wrap::Part | Wrap::PartAny | Wrap::Nested | Wrap::Delegated => {
                        if let Some((step, what)) = difference {
                            panic!(
                                "{context}, {how:?}: frame {step} ({:?}) differs from the \
                                 element alone: {what}",
                                STEPS[step]
                            );
                        }
                    }
                    // An extra `div` is an extra layout node; an erased
                    // element boxed again, an extra dispatch node.
                    Wrap::ExtraDiv | Wrap::Reboxed => {
                        let seen = if *how == Wrap::ExtraDiv {
                            "layout nodes"
                        } else {
                            "dispatch tree"
                        };
                        assert!(
                            matches!(&difference, Some((0, what)) if what.starts_with(seen)),
                            "{context}: the gate does not see {how:?}, which is not \
                             transparent, by its {seen}: {difference:?}"
                        );
                    }
                    Wrap::Bare => unreachable!(),
                }
            }
        }
    }
}

/// The gate, with the monitor off: `part()` draws as the element alone.
#[test]
fn a_part_draws_as_its_element_alone_with_the_monitor_off() {
    gate(Monitor::Off);
}

/// The gate, with the monitor on: `part()` times its element and still
/// draws as the element alone.
#[test]
fn a_part_draws_as_its_element_alone_with_the_monitor_on() {
    gate(Monitor::On);
}

/// The gate, with the monitor turned on partway: parts erased while it was
/// off are their elements erased, those built from then on are timed, a
/// layer painted while it was off is composited while it is on, and each
/// frame draws as the elements alone.
#[test]
fn a_part_draws_as_its_element_alone_as_the_monitor_turns_on() {
    gate(Monitor::TurnedOn);
}

/// A window drawing one line of text that changes each frame.
struct Line {
    tick: usize,
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(format!("frame {}", self.tick))
            .child(div().size(px(10.)).bg(PALETTE[self.tick % PALETTE.len()]))
    }
}

/// Draws the window again, with a line it has not drawn before.
fn redraw(cx: &mut TestAppContext, window: WindowHandle<Line>) {
    window
        .update(cx, |line, _, cx| {
            line.tick += 1;
            cx.notify();
        })
        .unwrap();
}

/// Whether the window times its layout solve, and its shaping.
fn switches(cx: &mut TestAppContext, window: impl Into<crate::AnyWindowHandle>) -> (bool, bool) {
    cx.update_window(window.into(), |_, window, _| {
        (
            window.layout_engine.as_ref().unwrap().retention.timed,
            window
                .text_system
                .line_layout_cache
                .shaping
                .shape_timed
                .load(Ordering::Relaxed),
        )
    })
    .unwrap()
}

fn close(cx: &mut TestAppContext, window: impl Into<crate::AnyWindowHandle>) {
    cx.update_window(window.into(), |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

/// Off, as the app starts: nothing is kept, and no window's timing changes.
#[test]
fn the_monitor_is_off_by_default_and_changes_no_window() {
    let _serial = serial();
    assert!(!monitor::enabled());
    assert!(!monitor::recording());
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    for _ in 0..3 {
        redraw(&mut cx, window);
    }
    assert_eq!(switches(&mut cx, window), (false, false));
    let id = window.window_id();
    assert!(monitor::frames(id).is_empty());
    assert!(monitor::parts(id).is_empty());
    assert_eq!(monitor::presents(id), monitor::Presents::default());
    assert!(!monitor::recording());

    // A window's counters read with the monitor off: frames, nothing timed.
    let counters = cx
        .update_window(window.into(), |_, window, _| monitor::counters(window))
        .unwrap();
    assert!(counters.frames >= 3, "{counters:?}");
    assert!(counters.lines_shaped >= 3, "{counters:?}");
    assert!(!counters.timed);
    assert_eq!(counters.layout, Duration::ZERO);
    assert_eq!(counters.shaping, Duration::ZERO);
}

/// On, each window times its layout and shaping from its next frame, a
/// window opened later too, and keeps its frames from the frame after.
#[test]
fn turned_on_each_window_times_from_its_next_frame_one_opened_later_too() {
    let _serial = serial();
    let mut cx = test_context();
    let first = cx.add_window(|_, _| Line { tick: 0 });
    let second = cx.add_window(|_, _| Line { tick: 0 });

    monitor::set_enabled(true);
    assert!(monitor::enabled());
    assert!(monitor::recording());
    // Nothing changes in a window before it draws.
    assert_eq!(switches(&mut cx, first), (false, false));

    redraw(&mut cx, first);
    assert_eq!(switches(&mut cx, first), (true, true));
    assert_eq!(switches(&mut cx, second), (false, false));
    redraw(&mut cx, second);
    assert_eq!(switches(&mut cx, second), (true, true));
    let later = cx.add_window(|_, _| Line { tick: 0 });
    assert_eq!(switches(&mut cx, later), (true, true));

    // The first frame after the monitor turned on starts the count.
    assert!(monitor::frames(first.window_id()).is_empty());
    redraw(&mut cx, first);
    let frames = monitor::frames(first.window_id());
    assert_eq!(frames.len(), 1);
    assert!(frames[0].layout > Duration::ZERO, "{frames:?}");
    assert_eq!(frames[0].lines_shaped, 1, "{frames:?}");
    let counters = cx
        .update_window(first.into(), |_, window, _| monitor::counters(window))
        .unwrap();
    assert!(counters.timed);
}

/// Off, everything kept goes at once, and each window the monitor turned
/// timing on in turns it off at its next frame; a window that closes first
/// is not waited for.
#[test]
fn turned_off_each_window_stops_timing_at_its_next_frame_and_nothing_is_kept() {
    let _serial = serial();
    let mut cx = test_context();
    let windows: Vec<_> = (0..3)
        .map(|_| cx.add_window(|_, _| Line { tick: 0 }))
        .collect();
    monitor::set_enabled(true);
    for &window in &windows {
        redraw(&mut cx, window);
        redraw(&mut cx, window);
    }
    assert_eq!(monitor::frames(windows[0].window_id()).len(), 1);

    monitor::set_enabled(false);
    assert!(!monitor::enabled());
    assert!(!monitor::recording());
    assert!(monitor::frames(windows[0].window_id()).is_empty());
    assert!(monitor::pending_off());
    assert_eq!(switches(&mut cx, windows[0]), (true, true));

    redraw(&mut cx, windows[0]);
    assert_eq!(switches(&mut cx, windows[0]), (false, false));
    assert_eq!(switches(&mut cx, windows[1]), (true, true));
    assert!(monitor::pending_off());
    redraw(&mut cx, windows[1]);
    assert_eq!(switches(&mut cx, windows[1]), (false, false));
    assert!(monitor::pending_off());

    close(&mut cx, windows[2]);
    redraw(&mut cx, windows[0]);
    assert!(!monitor::pending_off());
    assert_eq!(switches(&mut cx, windows[0]), (false, false));
    assert!(!monitor::recording());
}

/// A window timed before the monitor turned on, as a test's
/// `Window::reset_layout_stats` times it for good, keeps its timing when
/// the monitor turns off.
#[test]
fn a_window_timed_before_the_monitor_keeps_its_timing() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    cx.update_window(window.into(), |_, window, _| window.reset_layout_stats())
        .unwrap();
    assert_eq!(switches(&mut cx, window), (true, true));

    monitor::set_enabled(true);
    redraw(&mut cx, window);
    redraw(&mut cx, window);
    monitor::set_enabled(false);
    // The monitor turned nothing on, so it has nothing to turn off.
    assert!(!monitor::pending_off());
    redraw(&mut cx, window);
    assert_eq!(switches(&mut cx, window), (true, true));
}

/// Paused, then resumed before a window drew: the monitor still knows it
/// turned that window's timing on, and turns it off when it goes off again.
#[test]
fn resumed_before_a_window_draws_the_monitor_still_turns_its_timing_off_later() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    monitor::set_enabled(false);
    assert!(monitor::pending_off());
    monitor::set_enabled(true);
    assert!(!monitor::pending_off());
    redraw(&mut cx, window);
    assert_eq!(switches(&mut cx, window), (true, true));

    monitor::set_enabled(false);
    assert!(monitor::pending_off());
    redraw(&mut cx, window);
    assert_eq!(switches(&mut cx, window), (false, false));
    assert!(!monitor::pending_off());
}

/// The frames kept add up to what the window counted over them.
#[test]
fn the_frames_kept_add_up_to_the_window_counters() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    let stats = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, _| {
            (window.layout_stats(), monitor::counters(window))
        })
        .unwrap()
    };
    let (before, _) = stats(&mut cx);
    const DRAWN: usize = 6;
    for _ in 0..DRAWN {
        redraw(&mut cx, window);
    }
    let (after, counters) = stats(&mut cx);
    let frames = monitor::frames(window.window_id());
    assert_eq!(frames.len(), DRAWN);
    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].drawn_at <= pair[1].drawn_at)
    );

    let total = |field: fn(&monitor::Frame) -> Duration| frames.iter().map(field).sum::<Duration>();
    let count = |field: fn(&monitor::Frame) -> u64| frames.iter().map(field).sum::<u64>();
    assert_eq!(total(|f| f.build), after.build_time - before.build_time);
    assert_eq!(
        total(|f| f.prepaint),
        after.prepaint_time - before.prepaint_time
    );
    assert_eq!(total(|f| f.paint), after.paint_time - before.paint_time);
    assert_eq!(
        total(|f| f.layout),
        after.compute_layout_time - before.compute_layout_time
    );
    assert_eq!(total(|f| f.shaping), after.shape_time - before.shape_time);
    assert_eq!(
        count(|f| f.views_built),
        after.views_built - before.views_built
    );
    assert_eq!(
        count(|f| f.views_reused),
        after.views_reused - before.views_reused
    );
    assert_eq!(
        count(|f| f.nodes_created),
        after.nodes_created - before.nodes_created
    );
    assert_eq!(
        count(|f| f.nodes_reused),
        after.nodes_reused - before.nodes_reused
    );
    assert_eq!(
        count(|f| f.measure_calls),
        after.measure_calls - before.measure_calls
    );
    assert_eq!(
        count(|f| f.lines_shaped),
        after.lines_shaped - before.lines_shaped
    );
    assert_eq!(after.frames - before.frames, DRAWN as u64);

    // Each frame shaped its new line and timed its layout; nothing is empty.
    assert!(frames.iter().all(|frame| frame.lines_shaped == 1
        && frame.layout > Duration::ZERO
        && frame.layout <= frame.prepaint
        && frame.views_built == 1));
    assert!(total(|f| f.shaping) > Duration::ZERO);

    // The window's counters are the same numbers.
    assert_eq!(counters.build, after.build_time);
    assert_eq!(counters.prepaint, after.prepaint_time);
    assert_eq!(counters.paint, after.paint_time);
    assert_eq!(counters.layout, after.compute_layout_time);
    assert_eq!(counters.measure, after.measure_time);
    assert_eq!(counters.shaping, after.shape_time);
    assert_eq!(counters.lines_shaped, after.lines_shaped);
    assert_eq!(counters.frames, after.frames);
    assert_eq!(
        counters.layout_nodes,
        cx.update_window(window.into(), |_, window, _| window.layout_node_count())
            .unwrap()
    );
}

/// A window keeps its last `FRAMES` frames, oldest first.
#[test]
fn a_window_keeps_its_last_frames_only() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    let mut drawn_at = Vec::new();
    for _ in 0..monitor::FRAMES + 10 {
        redraw(&mut cx, window);
        drawn_at.push(monitor::frames(window.window_id()).last().unwrap().drawn_at);
    }
    let frames = monitor::frames(window.window_id());
    assert_eq!(frames.len(), monitor::FRAMES);
    assert_eq!(
        frames
            .iter()
            .map(|frame| frame.drawn_at)
            .collect::<Vec<_>>(),
        drawn_at[10..]
    );
}

/// A present is timed, and its time given to the frame drawn before it; a
/// present with no frame before it counts on its own.
#[test]
fn a_present_is_timed_and_given_to_the_frame_before_it() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    redraw(&mut cx, window);
    let id = window.window_id();
    assert_eq!(monitor::frames(id).last().unwrap().present, None);

    let platform = cx.test_window(window.into());
    let present = || {
        platform.simulate_frame_request(crate::RequestFrameOptions {
            require_presentation: true,
            ..Default::default()
        })
    };
    present();
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 1);
    let frame = *monitor::frames(id).last().unwrap();
    assert_eq!(frame.present, Some(presents.time));

    present();
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 2);
    assert_eq!(monitor::frames(id).last().unwrap().present, frame.present);
    assert_eq!(monitor::frames(id).len(), 1);
}

/// A display that refreshes `hz` times a second refreshes this often.
fn every(hz: f64) -> Duration {
    Duration::from_secs_f64(1.0 / hz)
}

/// Each present's share of a frame shown, the presents at `at` (ms from the
/// first), on a display refreshing every `interval`.
fn shares(at: &[f64], interval: Option<Duration>) -> Vec<f64> {
    let start = scheduler::Instant::now();
    let mut shown = monitor::ShownFrames::default();
    at.iter()
        .map(|ms| shown.present(start + Duration::from_secs_f64(ms / 1000.0), interval))
        .collect()
}

/// The shares of the presents in each whole second.
fn per_second(at: &[f64], shares: &[f64]) -> Vec<f64> {
    let seconds = (at.last().copied().unwrap_or(0.0) / 1000.0) as usize;
    (0..seconds)
        .map(|second| {
            at.iter()
                .zip(shares)
                .filter(|(ms, _)| (**ms / 1000.0) as usize == second)
                .map(|(_, share)| share)
                .sum()
        })
        .collect()
}

/// Presents once a refresh, each up to 2 ms early or late against the
/// display's refreshes (a window drawn on the compositor's clock), all count
/// whole, wherever the refreshes fall: a second reads the refreshes in it.
#[test]
fn presents_once_a_refresh_count_whole_however_they_jitter() {
    for hz in [60.0, 144.0] {
        let period = 1000.0 / hz;
        // A spread of offsets within 2 ms either way, none repeating soon.
        let jitter = |k: usize| ((k * 7919 % 41) as f64 - 20.0) / 10.0;
        let at: Vec<f64> = (0..(hz as usize * 5))
            .map(|k| k as f64 * period + 2.0 + jitter(k))
            .collect();
        let shares = shares(&at, Some(every(hz)));
        assert!(shares.iter().all(|share| *share == 1.0), "{hz} Hz: {shares:?}");
        for (second, shown) in per_second(&at, &shares).into_iter().enumerate() {
            assert!((shown - hz).abs() <= 1.0, "{hz} Hz, second {second}: {shown}");
        }
    }
}

/// A window presenting 109 times a second (drawn on a 280 Hz compositor's
/// clock) on a 60 Hz display shows 60 of them a second.
#[test]
fn presents_faster_than_the_display_count_its_refreshes() {
    let at: Vec<f64> = (0..109 * 5).map(|k| k as f64 * 1000.0 / 109.0).collect();
    let shares = shares(&at, Some(every(60.0)));
    let seconds = per_second(&at, &shares);
    assert!((seconds[0] - 61.0).abs() < 0.6, "{seconds:?}");
    for shown in &seconds[1..] {
        assert!((shown - 60.0).abs() < 0.6, "{seconds:?}");
    }
}

/// A burst of 40 presents 8 ms apart after a pause spans 312 ms, about 19
/// refreshes at 60 Hz: it counts about 20, not 40.
#[test]
fn a_burst_counts_the_refreshes_it_spans() {
    let at: Vec<f64> = (0..40).map(|k| 1000.0 + k as f64 * 8.0).collect();
    let shown: f64 = shares(&at, Some(every(60.0))).iter().sum();
    assert!((19.0..=21.5).contains(&shown), "{shown}");
}

/// Presents a refresh or more apart count whole; a present with no refresh
/// interval read counts whole too, and one with an interval again starts
/// with a refresh to spend.
#[test]
fn sparse_presents_and_an_unknown_refresh_count_whole() {
    let at: Vec<f64> = (0..20).map(|k| k as f64 * 100.0).collect();
    assert!(shares(&at, Some(every(60.0))).iter().all(|share| *share == 1.0));
    let at: Vec<f64> = (0..20).map(|k| k as f64 * 0.5).collect();
    assert!(shares(&at, None).iter().all(|share| *share == 1.0));
    assert!(shares(&at, Some(Duration::ZERO)).iter().all(|share| *share == 1.0));

    let start = scheduler::Instant::now();
    let mut shown = monitor::ShownFrames::default();
    for k in 0..5 {
        assert_eq!(shown.present(start + Duration::from_micros(k), None), 1.0);
    }
    assert_eq!(shown.present(start + Duration::from_micros(5), Some(every(60.0))), 1.0);
    assert_eq!(shown.whole(), 6);
    // A refresh was left: the next present at once counts it, the one after
    // nothing.
    assert_eq!(shown.present(start + Duration::from_micros(5), Some(every(60.0))), 1.0);
    assert_eq!(shown.present(start + Duration::from_micros(5), Some(every(60.0))), 0.0);
    assert_eq!(shown.whole(), 7);
    // A present read before the last finds no refresh passed.
    assert_eq!(shown.present(start, Some(every(60.0))), 0.0);
}

/// Over any stretch of presents, however they come, the frames counted are
/// never more than the refreshes the stretch spans and 2; a display that
/// changes its rate is counted at each present's rate.
#[test]
fn never_more_than_the_refreshes_spanned() {
    // Gaps of 0 to 30 ms, a spread with runs of short ones.
    let mut ms = 0.0;
    let at: Vec<f64> = (0..400)
        .map(|k| {
            ms += (k * 104_729 % 31) as f64 * if k % 50 < 25 { 0.2 } else { 1.0 };
            ms
        })
        .collect();
    for hz in [60.0, 144.0, 280.0] {
        let shares = shares(&at, Some(every(hz)));
        for i in 0..at.len() {
            let mut sum = 0.0;
            for j in i..at.len() {
                sum += shares[j];
                let refreshes = (at[j] - at[i]) / (1000.0 / hz);
                assert!(sum <= refreshes + 2.0 + 1e-6, "{hz} Hz, {i}..={j}: {sum} > {refreshes} + 2");
            }
        }
    }
    // 60 Hz, then 144 Hz: presents every 7 ms count 0.42 then whole.
    let start = scheduler::Instant::now();
    let mut shown = monitor::ShownFrames::default();
    let mut at = start;
    for _ in 0..10 {
        at += Duration::from_millis(7);
        shown.present(at, Some(every(60.0)));
    }
    at += Duration::from_millis(7);
    let share = shown.present(at, Some(every(60.0)));
    assert!((share - 0.42).abs() < 0.01, "{share}");
    for _ in 0..10 {
        at += Duration::from_millis(7);
        assert_eq!(shown.present(at, Some(every(144.0))), 1.0);
    }
}

/// A window's presents count as shown against its display's refresh, as its
/// frames read it (the test display's 60 Hz): three presents back to back
/// show two refreshes' worth, one two refreshes later shows another.
#[test]
fn a_windows_presents_count_as_shown_at_its_displays_refresh() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    let id = window.window_id();
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    redraw(&mut cx, window);
    for _ in 0..3 {
        drop(monitor::present_timer(id));
    }
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 3);
    assert_eq!(presents.shown, 2);
    std::thread::sleep(every(60.0) * 2);
    drop(monitor::present_timer(id));
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 4);
    assert_eq!(presents.shown, 3);
    assert!(presents.shown <= presents.count);
    monitor::set_enabled(false);
}

/// A frame of `micros` µs of text on the GPU.
fn gpu_frame(micros: u64) -> monitor::GpuPasses {
    monitor::GpuPasses {
        text: Duration::from_micros(micros),
        ..Default::default()
    }
}

/// A report with a frame of `micros` µs, `dropped` frames dropped, and the
/// memory counted when `text_bytes` is given.
fn report(micros: u64, dropped: u64, text_bytes: Option<u64>) -> monitor::GpuReport {
    monitor::GpuReport {
        frame: Some(gpu_frame(micros)),
        late: None,
        dropped,
        present_call: Some(monitor::PresentCall {
            time: Duration::from_micros(10),
            cycles: 20_000,
        }),
        memory: text_bytes.map(|text| monitor::GpuMemory {
            text,
            ..Default::default()
        }),
        adapter_luid: 7,
        software: false,
    }
}

/// A renderer's reports add up for the window whose atlas it names: frames,
/// drops and passes summed, its last frames kept in order (a frame read late
/// before the frame read with it), the memory replaced only when counted;
/// and they go with the window.
#[test]
fn a_renderers_gpu_reports_add_up_for_its_window_and_go_with_it() {
    let _serial = serial();
    let mut cx = test_context();
    let first = cx.add_window(|_, _| Line { tick: 0 });
    let second = cx.add_window(|_, _| Line { tick: 0 });
    let key = |cx: &mut TestAppContext, window: WindowHandle<Line>| {
        cx.update_window(window.into(), |_, window, _| {
            monitor::atlas_key(&window.sprite_atlas)
        })
        .unwrap()
    };
    let gpu = |cx: &mut TestAppContext, window: WindowHandle<Line>| {
        cx.update_window(window.into(), |_, window, _| {
            (monitor::gpu(window), monitor::gpu_frames(window))
        })
        .unwrap()
    };
    let (first_key, second_key) = (key(&mut cx, first), key(&mut cx, second));
    assert_ne!(first_key, second_key);

    // Off, nothing is kept.
    monitor::publish_gpu(first_key, report(100, 0, Some(1024)));
    assert_eq!(gpu(&mut cx, first), (None, Vec::new()));

    monitor::set_enabled(true);
    // Not counted yet: no memory, never a 0.
    monitor::publish_gpu(first_key, report(100, 0, None));
    assert_eq!(gpu(&mut cx, first).0.unwrap().memory, None);
    monitor::publish_gpu(first_key, report(300, 2, Some(1024)));
    monitor::publish_gpu(
        first_key,
        monitor::GpuReport {
            frame: None,
            ..report(0, 1, Some(4096))
        },
    );
    monitor::publish_gpu(
        first_key,
        monitor::GpuReport {
            late: Some(gpu_frame(500)),
            ..report(200, 0, None)
        },
    );
    monitor::publish_gpu(second_key, report(50, 0, Some(8)));
    let (sample, frames) = gpu(&mut cx, first);
    let sample = sample.unwrap();
    assert_eq!(
        frames,
        vec![
            gpu_frame(100),
            gpu_frame(300),
            gpu_frame(500),
            gpu_frame(200)
        ]
    );
    assert_eq!(sample.frames, 4);
    assert_eq!(sample.dropped, 3);
    assert_eq!(sample.passes.text, Duration::from_micros(1100));
    assert_eq!(sample.passes.total(), Duration::from_micros(1100));
    assert_eq!(sample.memory.map(|memory| memory.text), Some(4096));
    assert_eq!(sample.adapter_luid, 7);
    let (second_sample, second_frames) = gpu(&mut cx, second);
    assert_eq!(second_frames, vec![gpu_frame(50)]);
    assert_eq!(
        second_sample.unwrap().memory.map(|memory| memory.text),
        Some(8)
    );

    // A window keeps its last 240 frames.
    for micros in 0..300 {
        monitor::publish_gpu(second_key, report(micros, 0, None));
    }
    let (_, second_frames) = gpu(&mut cx, second);
    assert_eq!(second_frames.len(), monitor::FRAMES);
    assert_eq!(second_frames[0], gpu_frame(300 - monitor::FRAMES as u64));
    assert_eq!(*second_frames.last().unwrap(), gpu_frame(299));

    redraw(&mut cx, second);
    redraw(&mut cx, second);
    assert_eq!(monitor::frames(second.window_id()).len(), 1);
    close(&mut cx, second);
    redraw(&mut cx, first);
    assert_eq!(monitor::gpu_samples_kept(), 1);
    assert!(monitor::frames(second.window_id()).is_empty());
    assert_eq!(gpu(&mut cx, first).0, Some(sample));

    monitor::set_enabled(false);
    assert_eq!(gpu(&mut cx, first), (None, Vec::new()));
}

/// A renderer that moves to another adapter (a lost device replaced on
/// another) starts its frames and their counts again: the frames read on the
/// adapter before are not this one's, nor are the old device's frames in
/// flight dropped with it. Its passes keep adding up, and its memory stays
/// until counted again.
#[test]
fn a_renderer_on_another_adapter_starts_its_frames_again() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    let key = cx
        .update_window(window.into(), |_, window, _| {
            monitor::atlas_key(&window.sprite_atlas)
        })
        .unwrap();
    let gpu = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, _| {
            (monitor::gpu(window).unwrap(), monitor::gpu_frames(window))
        })
        .unwrap()
    };
    let on = |luid: u64, micros: u64, dropped: u64| monitor::GpuReport {
        adapter_luid: luid,
        ..report(micros, dropped, None)
    };
    monitor::set_enabled(true);
    monitor::publish_gpu(key, on(7, 100, 0));
    monitor::publish_gpu(key, on(7, 300, 1));
    monitor::publish_gpu(key, report(0, 0, Some(64)));
    let (sample, frames) = gpu(&mut cx);
    assert_eq!((sample.frames, sample.dropped, frames.len()), (3, 1, 3));

    // The first report on the new adapter: its frame only, its drops (the
    // old device's frames in flight) left out.
    monitor::publish_gpu(key, on(9, 50, 3));
    let (sample, frames) = gpu(&mut cx);
    assert_eq!(frames, vec![gpu_frame(50)]);
    assert_eq!((sample.frames, sample.dropped), (1, 0));
    assert_eq!(sample.adapter_luid, 9);
    assert_eq!(sample.passes.text, Duration::from_micros(450));
    assert_eq!(sample.memory.map(|memory| memory.text), Some(64));
    // Then as before.
    monitor::publish_gpu(key, on(9, 70, 2));
    let (sample, frames) = gpu(&mut cx);
    assert_eq!(frames, vec![gpu_frame(50), gpu_frame(70)]);
    assert_eq!((sample.frames, sample.dropped), (2, 2));
}

/// A present's call to the swap chain is the one the window's renderer
/// reported inside it, its time on the clock and the main thread's cycles in
/// it: added to the window's presents and given to the frame drawn before it,
/// its time within the present's own and its cycles raw. A present with no
/// report has no call known (it stays in the present's time alone), and a
/// report published outside a window's present is no present's.
#[test]
fn a_presents_call_is_the_one_its_renderer_reported_inside_it() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, _| Line { tick: 0 });
    let id = window.window_id();
    let key = cx
        .update_window(window.into(), |_, window, _| {
            monitor::atlas_key(&window.sprite_atlas)
        })
        .unwrap();
    let call = |micros: u64, cycles: u64| monitor::PresentCall {
        time: Duration::from_micros(micros),
        cycles,
    };
    let called = |micros: u64, cycles: u64| monitor::GpuReport {
        present_call: Some(call(micros, cycles)),
        ..report(0, 0, None)
    };
    monitor::set_enabled(true);
    redraw(&mut cx, window);
    redraw(&mut cx, window);

    // The renderer's report comes inside the window's present.
    let timer = monitor::present_timer(id);
    spin(Duration::from_micros(200));
    monitor::publish_gpu(key, called(150, 300_000));
    drop(timer);
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 1);
    assert_eq!(presents.call, call(150, 300_000));
    assert!(presents.time >= presents.call.time);
    let frame = *monitor::frames(id).last().unwrap();
    assert_eq!(frame.present, Some(presents.time));
    assert_eq!(frame.present_call, Some(call(150, 300_000)));

    // A report outside a present, then a present with none.
    monitor::publish_gpu(key, called(900, 1));
    redraw(&mut cx, window);
    drop(monitor::present_timer(id));
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 2);
    assert_eq!(presents.call, call(150, 300_000));
    assert_eq!(monitor::frames(id).last().unwrap().present_call, None);

    // A renderer that could not read the cycles reports no call: the
    // present counts, its call is in its time alone.
    redraw(&mut cx, window);
    let timer = monitor::present_timer(id);
    monitor::publish_gpu(
        key,
        monitor::GpuReport {
            present_call: None,
            ..report(0, 0, None)
        },
    );
    drop(timer);
    let presents = monitor::presents(id);
    assert_eq!(presents.count, 3);
    assert_eq!(presents.call, call(150, 300_000));
    assert_eq!(monitor::frames(id).last().unwrap().present_call, None);

    // Calls add up, the time never more than the present itself took, the
    // cycles as reported.
    redraw(&mut cx, window);
    let timer = monitor::present_timer(id);
    monitor::publish_gpu(key, called(1_000_000, 7));
    drop(timer);
    let frame = *monitor::frames(id).last().unwrap();
    let present = frame.present.unwrap();
    assert_eq!(
        frame.present_call,
        Some(monitor::PresentCall {
            time: present,
            cycles: 7
        })
    );
    let presents = monitor::presents(id);
    assert_eq!(presents.call.time, Duration::from_micros(150) + present);
    assert_eq!(presents.call.cycles, 300_007);
    // A sum of cycles stops at the most a count holds.
    let mut full = call(1, u64::MAX);
    full.add(call(2, 5));
    assert_eq!(full, call(3, u64::MAX));
}

/// The glass passes and every pass add up.
#[test]
fn gpu_passes_add_up() {
    let passes = monitor::GpuPasses {
        shapes: Duration::from_micros(1),
        text: Duration::from_micros(2),
        pictures: Duration::from_micros(4),
        scroll_layers: Duration::from_micros(8),
        glass_capture: Duration::from_micros(16),
        glass_blur: Duration::from_micros(32),
        glass_composite: Duration::from_micros(64),
        other: Duration::from_micros(128),
    };
    assert_eq!(passes.glass(), Duration::from_micros(112));
    assert_eq!(passes.total(), Duration::from_micros(255));
    let memory = monitor::GpuMemory {
        text: 1,
        pictures: 2,
        scroll_layers: 4,
        glass: 8,
        surfaces: 16,
    };
    assert_eq!(memory.total(), 31);
}

/// The glyph boxes, except that the platform takes 1 ms to shape a line
/// that starts with "slow".
struct SlowShaping(GlyphBoxTextSystem);

impl PlatformTextSystem for SlowShaping {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.0.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.0.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        if text.starts_with("slow") {
            spin(Duration::from_millis(1));
        }
        self.0.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

fn spin(time: Duration) {
    let started_at = std::time::Instant::now();
    while started_at.elapsed() < time {
        std::hint::spin_loop();
    }
}

/// A leaf whose measurement takes 1 ms. Its width changes each frame, so a
/// replay of last frame's measurement does not stand and the layout solve
/// measures it again.
struct SlowLeaf(f32);

impl Element for SlowLeaf {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let width = px(self.0);
        let layout = window.request_measured_layout(crate::Style::default(), move |_, _, _, _| {
            spin(Duration::from_millis(1));
            size(width, px(12.))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// An outer part spending 2 ms of its own in prepaint, around an inner part,
/// erased, holding a list whose rows are laid out in the list's prepaint,
/// inside the inner part: their measurements (1 ms each) in the layout
/// solve (and in a replay before it), and their text shaped (1 ms a line)
/// as each row asks for its layout.
struct Nest {
    tick: usize,
    rows: ListState,
}

impl Render for Nest {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (tick, rows) = (self.tick, self.rows.clone());
        div().size_full().child(part("outer", || {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    crate::canvas(|_, _, _| spin(Duration::from_millis(2)), |_, _, _, _| {})
                        .size(px(10.)),
                )
                .child(part("inner", move || {
                    list(rows, move |ix, _, _| {
                        div()
                            .flex()
                            .child(SlowLeaf(20. + (tick % 5) as f32))
                            .child(format!("slow {tick} {ix}"))
                            .into_any_element()
                    })
                    .h(px(100.))
                    .into_any_element()
                }))
        }))
    }
}

/// A part's own time leaves out the parts inside it and the layout solves
/// inside it, so nothing is counted twice: the parts' times and the layout
/// add up to no more than the frame.
#[test]
fn a_part_counts_its_own_time_only() {
    let _serial = serial();
    let mut cx =
        TestAppContext::with_text_system(Arc::new(SlowShaping(GlyphBoxTextSystem(NoopTextSystem))));
    let window = cx.add_window(|_, _| Nest {
        tick: 0,
        rows: ListState::new(4, ListAlignment::Top, px(0.)),
    });
    monitor::set_enabled(true);
    let next = |cx: &mut TestAppContext| {
        window
            .update(cx, |nest, _, cx| {
                nest.tick += 1;
                cx.notify();
            })
            .unwrap();
    };
    // The first frame turns timing on.
    next(&mut cx);
    for _ in 0..3 {
        let before = monitor::parts(window.window_id());
        next(&mut cx);
        let after = monitor::parts(window.window_id());
        let frame = *monitor::frames(window.window_id()).last().unwrap();
        let spent = |key: &str| {
            let of = |parts: &[monitor::PartTime]| {
                parts
                    .iter()
                    .find(|part| part.key == key)
                    .map_or(Duration::ZERO, |part| part.time)
            };
            of(&after) - of(&before)
        };
        let (outer, inner) = (spent("outer"), spent("inner"));
        // The rows were measured in the layout solve, and their text
        // shaped, inside the inner part: the shaping is its own, the layout
        // solve is not.
        assert!(frame.layout >= Duration::from_millis(4), "{frame:?}");
        assert!(frame.shaping >= Duration::from_millis(4), "{frame:?}");
        assert!(
            outer >= Duration::from_millis(2),
            "outer {outer:?}, {frame:?}"
        );
        assert!(
            inner >= Duration::from_millis(4),
            "inner {inner:?}, {frame:?}"
        );
        assert!(
            outer + inner + frame.layout <= frame.work(),
            "outer {outer:?} and inner {inner:?} with the layout {:?} come to more than \
             the frame's work {:?}",
            frame.layout,
            frame.work()
        );
    }
}

/// A window whose layout solve is not timed yet (its first frame after the
/// monitor turned on, a resume after a pause included) times no part, since
/// the layout solve inside a part could not be taken out of it; from its
/// next frame its parts are timed with the layout solve taken out.
#[test]
fn a_window_times_its_parts_only_once_it_times_its_layout() {
    let _serial = serial();
    let mut cx =
        TestAppContext::with_text_system(Arc::new(SlowShaping(GlyphBoxTextSystem(NoopTextSystem))));
    let window = cx.add_window(|_, _| Nest {
        tick: 0,
        rows: ListState::new(4, ListAlignment::Top, px(0.)),
    });
    let next = |cx: &mut TestAppContext| {
        window
            .update(cx, |nest, _, cx| {
                nest.tick += 1;
                cx.notify();
            })
            .unwrap();
    };
    let timed_frame = |cx: &mut TestAppContext| {
        let before = monitor::parts(window.window_id());
        next(cx);
        let after = monitor::parts(window.window_id());
        let frame = *monitor::frames(window.window_id()).last().unwrap();
        let spent = |key: &str| {
            let of = |parts: &[monitor::PartTime]| {
                parts
                    .iter()
                    .find(|part| part.key == key)
                    .map_or(Duration::ZERO, |part| part.time)
            };
            of(&after) - of(&before)
        };
        let (outer, inner) = (spent("outer"), spent("inner"));
        assert!(frame.layout >= Duration::from_millis(4), "{frame:?}");
        assert!(inner >= Duration::from_millis(4), "inner {inner:?}");
        assert!(
            outer + inner + frame.layout <= frame.work(),
            "outer {outer:?} and inner {inner:?} with the layout {:?} come to more than \
             the frame's work {:?}",
            frame.layout,
            frame.work()
        );
    };
    let untimed = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, _| {
            !window.layout_engine.as_ref().unwrap().retention.timed
        })
        .unwrap()
    };

    assert!(untimed(&mut cx));
    monitor::set_enabled(true);
    next(&mut cx);
    assert!(monitor::parts(window.window_id()).is_empty());
    timed_frame(&mut cx);

    // Paused, the window draws and turns its timing off; resumed, its next
    // frame turns it on again and counts to no part.
    monitor::set_enabled(false);
    next(&mut cx);
    assert!(untimed(&mut cx));
    monitor::set_enabled(true);
    next(&mut cx);
    assert!(monitor::parts(window.window_id()).is_empty());
    assert!(!untimed(&mut cx));
    timed_frame(&mut cx);
}

/// A view around a part, put in its parent inside another part.
struct Leaf {
    count: usize,
}

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        part("inside", || {
            div()
                .w(px(80.))
                .h(px(20.))
                .bg(PALETTE[self.count % PALETTE.len()])
                .child(format!("leaf {}", self.count))
        })
    }
}

struct AroundLeaf {
    leaf: Entity<Leaf>,
}

impl Render for AroundLeaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(part("around", || self.leaf.clone()))
    }
}

/// A view notified alone is built again without the view around it, so a
/// part put around it in its parent sees nothing of that frame, while a part
/// inside it, around what it renders, counts it.
#[test]
fn a_view_built_again_alone_counts_to_the_part_inside_it_not_around_it() {
    let _serial = serial();
    let mut cx = test_context();
    let window = cx.add_window(|_, cx| AroundLeaf {
        leaf: cx.new(|_| Leaf { count: 0 }),
    });
    monitor::set_enabled(true);
    let leaf = window.read_with(&cx, |view, _| view.leaf.clone()).unwrap();
    let notify_leaf = |cx: &mut TestAppContext| {
        leaf.update(cx, |leaf, cx| {
            leaf.count += 1;
            cx.notify();
        })
    };
    notify_leaf(&mut cx);
    let time = |key: &str| {
        monitor::parts(window.window_id())
            .iter()
            .find(|part| part.key == key)
            .map_or(Duration::ZERO, |part| part.time)
    };
    let (around, inside) = (time("around"), time("inside"));
    notify_leaf(&mut cx);
    let frame = *monitor::frames(window.window_id()).last().unwrap();
    assert_eq!((frame.views_built, frame.views_reused), (1, 1), "{frame:?}");
    assert_eq!(time("around"), around);
    assert!(time("inside") > inside);
}

/// A view whose popover's content spends 2 ms of its own in prepaint, with
/// a part around the `deferred` element or inside it.
struct Popover {
    inside: bool,
}

impl Render for Popover {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let content = || {
            div().child(
                crate::canvas(|_, _, _| spin(Duration::from_millis(2)), |_, _, _, _| {})
                    .size(px(10.)),
            )
        };
        let popover = if self.inside {
            deferred(anchored().child(part("popover", content))).into_any_element()
        } else {
            part("popover", || deferred(anchored().child(content()))).into_any_element()
        };
        div().size_full().child(popover)
    }
}

/// The window prepaints and paints a `deferred` element's child after
/// everything else, so a part around the `deferred` element misses that
/// draw, and a part inside it counts it.
#[test]
fn a_part_inside_a_deferred_element_counts_its_draw_and_one_around_it_does_not() {
    let _serial = serial();
    let mut cx = test_context();
    monitor::set_enabled(true);
    for inside in [false, true] {
        // Its first frame turns its timing on and counts to no part; the two
        // after it spend 2 ms each in the popover's content.
        let window = cx.add_window(move |_, _| Popover { inside });
        for _ in 0..2 {
            cx.update_window(window.into(), |_, window, _| window.refresh())
                .unwrap();
            cx.run_until_parked();
        }
        let popover = monitor::parts(window.window_id())
            .iter()
            .find(|part| part.key == "popover")
            .map_or(Duration::ZERO, |part| part.time);
        assert_eq!(
            popover >= Duration::from_millis(4),
            inside,
            "inside: {inside}, {popover:?}"
        );
    }
}

/// Erased, a part is its element erased: a parent that looks a child up by
/// its type finds the element, wrapped once or twice, erased first or not.
#[test]
fn an_erased_part_is_found_by_its_element_type() {
    let _serial = serial();
    for on in [false, true] {
        monitor::set_enabled(on);
        let mut built = part("part", || div().id("child")).into_any_element();
        assert!(
            built
                .downcast_mut::<crate::Stateful<crate::Div>>()
                .is_some()
        );
        let mut erased = part("part", || div().into_any_element()).into_any_element();
        assert!(erased.downcast_mut::<crate::Div>().is_some());
        let mut nested =
            part("outer", || part("inner", || div().into_any_element())).into_any_element();
        assert!(nested.downcast_mut::<crate::Div>().is_some());
    }
}

/// Off, an erased part is its element erased and nothing more: around an
/// element erased first, it is the same allocation, where on it takes a slot
/// of its own in the element arena to be timed in.
#[test]
fn off_an_erased_part_takes_nothing_more_than_its_element() {
    let _serial = serial();
    let address = |any: &AnyElement| {
        std::ptr::from_ref::<dyn crate::element::ElementObject>(&*any.0).cast::<()>()
    };
    for on in [false, true] {
        monitor::set_enabled(on);
        let element = div().into_any_element();
        let alone = address(&element);
        let wrapped = part("part", || element).into_any_element();
        assert_eq!(address(&wrapped) == alone, !on, "monitor on: {on}");

        let element = div().into_any_element();
        let alone = address(&element);
        let nested = part("outer", || part("inner", || element)).into_any_element();
        assert_eq!(address(&nested) == alone, !on, "monitor on: {on}");
    }
}

/// A window drawing `n` filled squares.
struct Squares {
    n: usize,
}

impl Render for Squares {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_wrap()
            .children((0..self.n).map(|ix| div().size(px(2.)).bg(PALETTE[ix % PALETTE.len()])))
    }
}

/// What a window's frames hold is read from the window, the monitor on or
/// off: the app's element arena (one for every window, so the same from
/// each) and the window's two scenes, which grow with what it draws.
#[test]
fn a_windows_frame_memory_is_its_arena_and_its_scenes() {
    let mut cx = test_context();
    let small = cx.add_window(|_, _| Squares { n: 1 });
    let large = cx.add_window(|_, _| Squares { n: 1 });
    let read = |cx: &mut TestAppContext, window: WindowHandle<Squares>| {
        cx.update_window(window.into(), |_, window, cx| {
            (
                monitor::frame_memory(window, cx),
                cx.element_arena.borrow().capacity(),
            )
        })
        .unwrap()
    };
    let (before, arena) = read(&mut cx, large);
    assert!(arena >= 1 << 20, "{arena}");
    assert_eq!(before.arena, arena);
    assert_eq!(before.total(), before.arena + before.scenes);

    // Two frames of 3000 squares: the scene drawn and the one built next
    // each held them once.
    const SQUARES: usize = 3000;
    for _ in 0..2 {
        large
            .update(&mut cx, |squares, _, cx| {
                squares.n = SQUARES;
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        large
            .update(&mut cx, |_, window, _| window.refresh())
            .unwrap();
        cx.run_until_parked();
    }
    let (after, arena) = read(&mut cx, large);
    assert_eq!(after.arena, arena);
    let quads = SQUARES * std::mem::size_of::<crate::Quad>();
    assert!(
        after.scenes >= before.scenes + quads,
        "{before:?} then {after:?}"
    );
    // The arena is the app's: the same from the other window, whose scenes
    // stay small.
    let (other, _) = read(&mut cx, small);
    assert_eq!(other.arena, after.arena);
    assert!(other.scenes < after.scenes, "{other:?} against {after:?}");
}
