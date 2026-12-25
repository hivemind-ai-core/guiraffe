//! Layers gate (#225): notifying the overlay of a `Layers` allocates no more
//! than notifying the same view cached on its own.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, Hsla, IntoElement, ParentElement, Render,
    Styled, Window, WindowHandle, div, px, size,
};
use guiraffe_layout::{LayerSlot, Layers, LayersState, layer_view};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn app() -> HeadlessAppContext {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_layout::init);
    app
}

/// A layer: a few boxes, one tinted by `tint`.
struct Curves {
    tint: f32,
}

impl Render for Curves {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w(px(40.)).h(px(10.)).bg(Hsla::red().alpha(self.tint)))
            .child(div().w(px(20.)).h(px(10.)).bg(Hsla::blue()))
    }
}

enum Shape {
    Layers {
        state: Entity<LayersState>,
        underlay: Entity<Curves>,
        content: Entity<Curves>,
    },
    Alone,
}

struct Root {
    shape: Shape,
    overlay: Entity<Curves>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let stack = div().relative().w(px(200.)).h(px(100.));
        match &self.shape {
            Shape::Layers {
                state,
                underlay,
                content,
            } => div().child(
                Layers::new(state)
                    .w(px(200.))
                    .h(px(100.))
                    .underlay(layer_view(underlay))
                    .content(layer_view(content))
                    .overlay(layer_view(&self.overlay)),
            ),
            Shape::Alone => div().child(stack.child(layer_view(&self.overlay))),
        }
    }
}

fn open(app: &mut HeadlessAppContext, layers: Option<LayerSlot>) -> WindowHandle<Root> {
    let handle = app
        .open_window(size(px(300.), px(200.)), move |window, cx| {
            let curves = |cx: &mut guiraffe_gpui::App| cx.new(|_| Curves { tint: 0.5 });
            let overlay = curves(cx);
            let shape = match layers {
                Some(active) => {
                    let state = LayersState::new(cx);
                    state.update(cx, |state, cx| state.set_active_layer(active, window, cx));
                    Shape::Layers {
                        state,
                        underlay: curves(cx),
                        content: curves(cx),
                    }
                }
                None => Shape::Alone,
            };
            cx.new(|_| Root { shape, overlay })
        })
        .expect("window");
    app.run_until_parked();
    handle
}

/// Median allocations of changing the overlay's tint, notifying it, and drawing.
fn overlay_notify(app: &mut HeadlessAppContext, window: WindowHandle<Root>) -> u64 {
    let overlay = app
        .update_window(window.into(), |_, window, cx| {
            let root = window.root::<Root>().flatten().expect("root");
            root.read(cx).overlay.clone()
        })
        .expect("live");
    let mut counts = Vec::new();
    for step in 0..9 {
        let (_, c) = count_allocations(|| {
            app.update_window(window.into(), |_, _, cx| {
                overlay.update(cx, |curves, cx| {
                    curves.tint = 0.1 + 0.05 * step as f32;
                    cx.notify();
                })
            })
            .ok();
            app.run_until_parked();
        })
        .expect("scope");
        counts.push(c.allocations);
    }
    counts.sort_unstable();
    counts[4]
}

#[test]
fn an_overlay_notify_allocates_no_more_than_an_isolated_cached_view() {
    let mut app = app();
    let alone = open(&mut app, None);
    let alone = overlay_notify(&mut app, alone);
    for active in [LayerSlot::Content, LayerSlot::Overlay] {
        let layers = open(&mut app, Some(active));
        let layered = overlay_notify(&mut app, layers);
        assert!(
            layered <= alone,
            "overlay notify in Layers ({active:?} active): {layered} allocations, a cached view alone: {alone}"
        );
    }
}
