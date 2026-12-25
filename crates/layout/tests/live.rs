//! Live-value readers (#244): a `live_view` overlay over a cached region
//! repaints alone when its cell changes, and the spliced frame is what a full
//! redraw draws. The workstation gate is `bench/tests/workstation.rs`.

use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse};
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AnyView, Bounds, Context, Entity, Hsla, Pixels, Render, TestAppContext, VisualTestContext,
    Window, div, fill, point, px, size,
};
use guiraffe_layout::{Decorate, live_view, pulse_view, region};
use guiraffe_test::render::RenderCounter;

struct Content {
    renders: RenderCounter,
}

impl Render for Content {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size_full()
            .child(div().w(px(50.)).h(px(20.)).bg(Hsla::blue()))
    }
}

struct Host {
    renders: RenderCounter,
    content: Entity<Content>,
    playhead: AnyView,
    light: AnyView,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .p(px(10.))
            .flex()
            .flex_col()
            .child(
                region(&self.content).w(px(200.)).h(px(60.)).with_overlay(
                    self.playhead
                        .clone()
                        .cached(guiraffe_gpui::StyleRefinement::default().size_full()),
                ),
            )
            .child(
                div().w(px(10.)).h(px(10.)).child(
                    self.light
                        .clone()
                        .cached(guiraffe_gpui::StyleRefinement::default().size_full()),
                ),
            )
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        LivePublisher::publish(cx);
        window.draw(cx).clear(cx);
    });
}

fn quads(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| format!("{:?}", window.painted_quads()))
}

/// Asserts the spliced frame equals a full redraw.
fn assert_frame_is_full_redraw(cx: &mut VisualTestContext) {
    let spliced = quads(cx);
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

#[guiraffe_gpui::test]
fn a_live_overlay_and_a_pulse_repaint_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let host_renders = RenderCounter::new();
    let content_renders = RenderCounter::new();
    let paints = RenderCounter::new();
    let (cell, pulse) = cx.update(|cx| (LiveCell::new(0.0f32, cx), LivePulse::new(cx)));
    let (hr, cr, p, c, pl) = (
        host_renders.clone(),
        content_renders.clone(),
        paints.clone(),
        cell.clone(),
        pulse.clone(),
    );
    let (_, cx) = cx.add_window_view(move |_, cx| {
        let content = cx.new(|_| Content { renders: cr });
        let playhead = live_view(
            &c,
            move |x, bounds: Bounds<Pixels>, window, _| {
                p.hit();
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left() + px(x), bounds.top()),
                        size(px(1.), bounds.size.height),
                    ),
                    Hsla::red(),
                ));
            },
            cx,
        );
        let light = pulse_view(
            &pl,
            |frame, bounds, window, _| {
                if frame.lit {
                    window.paint_quad(fill(bounds, Hsla::green()));
                }
            },
            cx,
        );
        Host {
            renders: hr,
            content,
            playhead: playhead.into(),
            light: light.into(),
        }
    });
    frame(cx);
    let (host0, content0, paints0) = (host_renders.get(), content_renders.get(), paints.get());

    for x in [10.0, 40.0, 90.0] {
        cell.set(x);
        frame(cx);
        assert_frame_is_full_redraw(cx);
    }
    // `assert_frame_is_full_redraw` redraws everything twice per step; count
    // only what the live frames did by checking the splice once more alone.
    let host_before = host_renders.get();
    let content_before = content_renders.get();
    let paints_before = paints.get();
    cell.set(120.0);
    frame(cx);
    assert_eq!(host_renders.get(), host_before, "the host does not render");
    assert_eq!(
        content_renders.get(),
        content_before,
        "the content does not render"
    );
    assert_eq!(paints.get(), paints_before + 1, "the overlay paints once");
    // Painted quads are in device pixels.
    let moved = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .any(|q| q.bounds.size.width.0 == scale && q.bounds.origin.x.0 == 130. * scale)
    });
    assert!(moved, "the playhead moved: {}", quads(cx));
    assert!(host0 >= 1 && content0 >= 1 && paints0 >= 1);

    // A note-on and note-off inside one frame light the pulse for a frame.
    let lit = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .any(|q| q.background == Hsla::green().into())
        })
    };
    pulse.set_held(true);
    pulse.set_held(false);
    let host_before = host_renders.get();
    frame(cx);
    assert!(lit(cx), "lit for one frame");
    assert_frame_is_full_redraw(cx);
    frame(cx);
    assert!(!lit(cx), "then dark");
    assert_eq!(
        host_renders.get(),
        host_before + 2,
        "only the full redraw check rendered the host"
    );
}
