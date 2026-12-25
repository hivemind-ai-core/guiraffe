//! Three cached views stacked in one host, the shape `Layers` builds on
//! (#225): notifying one re-renders it alone and splices it into last frame.

use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AnyView, Context, Entity, Hsla, Render, StyleRefinement, TestAppContext, Window, div, px,
};
use guiraffe_test::render::RenderCounter;

struct Layer {
    renders: RenderCounter,
    tint: f32,
}

impl Render for Layer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size_full()
            .child(div().w(px(20.)).h(px(20.)).bg(Hsla::red().alpha(self.tint)))
    }
}

struct Host {
    renders: RenderCounter,
    layers: [Entity<Layer>; 3],
}

fn fill() -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style = style.absolute().inset_0().size_full();
    style
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        let mut stack = div().relative().w(px(200.)).h(px(100.));
        for layer in &self.layers {
            stack = stack.child(AnyView::from(layer.clone()).cached(fill()));
        }
        stack
    }
}

#[guiraffe_gpui::test]
fn notifying_one_cached_layer_rebuilds_it_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let counters: [RenderCounter; 3] = Default::default();
    let host_renders = RenderCounter::new();
    let layers = counters
        .clone()
        .map(|renders| cx.new(|_| Layer { renders, tint: 0.5 }));
    let (_, cx) = cx.add_window_view(|_, _| Host {
        renders: host_renders.clone(),
        layers: layers.clone(),
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    for (index, layer) in layers.iter().enumerate() {
        let before: Vec<usize> = counters.iter().map(RenderCounter::get).collect();
        let host_before = host_renders.get();
        let built = cx.update(|window, cx| {
            layer.update(cx, |layer, cx| {
                layer.tint = 0.1 * index as f32 + 0.2;
                cx.notify();
            });
            window.reset_layout_stats();
            window.draw(cx).clear(cx);
            window.layout_stats().views_built
        });
        let spliced = cx.update(|window, _| format!("{:?}", window.painted_quads()));
        for (other, counter) in counters.iter().enumerate() {
            let expected = before[other] + usize::from(other == index);
            assert_eq!(
                counter.get(),
                expected,
                "layer {other} after notifying {index}"
            );
        }
        assert_eq!(host_renders.get(), host_before, "host re-rendered");
        assert_eq!(built, 1, "only the notified layer is built");
        let full = cx.update(|window, cx| {
            window.set_view_retention(false);
            window.refresh();
            window.draw(cx).clear(cx);
            let quads = format!("{:?}", window.painted_quads());
            window.set_view_retention(true);
            window.refresh();
            window.draw(cx).clear(cx);
            quads
        });
        assert_eq!(
            spliced, full,
            "the spliced frame is what a full redraw draws"
        );
    }
}
