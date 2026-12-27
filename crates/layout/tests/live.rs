//! Live-value readers (#244): a `live_view` overlay over a cached region
//! repaints alone when its cell changes, and the spliced frame is what a full
//! redraw draws. The workstation gate is `bench/tests/workstation.rs`.

use guiraffe_core::PaintContext;
use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse};
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AnyView, Bounds, Context, Entity, Hsla, Render, TestAppContext, VisualTestContext, Window, div,
    fill, point, px, size,
};
use guiraffe_layout::{
    Decorate, LiveFrame, LiveHandle, LiveLayer, Motion, Sources, live_layer, live_view, pulse_view,
    region,
};
use guiraffe_test::render::RenderCounter;
use std::{cell::RefCell, rc::Rc};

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
    cx.update(guiraffe_components::init);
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
            move |x, f| {
                p.hit();
                let bounds = f.bounds();
                f.paint_quad(fill(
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
            |frame, p| {
                if frame.lit {
                    p.paint_quad(fill(p.bounds(), Hsla::green()));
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

/// Records the step it is given, and moves for `left` more frames.
struct Trace {
    cell: LiveCell<f32>,
    steps: Rc<RefCell<Vec<f32>>>,
    left: usize,
}

impl LiveLayer for Trace {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.cell);
    }
    fn paint(&mut self, f: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        self.steps.borrow_mut().push(f.dt());
        p.paint_quad(fill(p.bounds(), Hsla::red()));
        let moving = Motion::moving_if(self.left > 0);
        self.left = self.left.saturating_sub(1);
        moving
    }
}

/// Two traces in one layer, the first held still.
struct Pair(Trace, Trace);

impl LiveLayer for Pair {
    fn watch(&self, sources: &mut Sources<'_>) {
        self.0.watch(sources);
        self.1.watch(sources);
    }
    fn paint(&mut self, f: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        let _ = self.0.paint(&f.with_dt(0.), p);
        self.1.paint(f, p)
    }
}

struct LayerHost(Option<LiveHandle<Pair>>);
impl Render for LayerHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(50.))
            .h(px(20.))
            .children(self.0.as_ref().map(|layer| layer.into_element()))
    }
}

#[guiraffe_gpui::test]
fn a_layer_paints_other_layers_until_they_settle_and_lets_go_of_their_sources(
    cx: &mut TestAppContext,
) {
    cx.update(guiraffe_components::init);
    let (a, b) = cx.update(|cx| (LiveCell::new(0f32, cx), LiveCell::new(0f32, cx)));
    let (held, stepped) = (Rc::<RefCell<Vec<f32>>>::default(), Rc::default());
    let trace = |cell: &LiveCell<f32>, steps: &Rc<RefCell<Vec<f32>>>| Trace {
        cell: cell.clone(),
        steps: steps.clone(),
        left: 0,
    };
    let pair = Pair(trace(&a, &held), trace(&b, &stepped));
    let (host, cx) = cx.add_window_view(|_, cx| LayerHost(Some(live_layer(pair, cx))));
    let layer = cx
        .update(|_, cx| host.read(cx).0.clone())
        .expect("the layer");
    let next = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(10));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            LivePublisher::publish(cx);
        });
        cx.run_until_parked();
    };
    next(cx);
    let painted = layer.paints();
    a.set(1.);
    next(cx);
    assert_eq!(layer.paints(), painted + 1, "either source wakes it");
    b.set(1.);
    next(cx);
    assert_eq!(layer.paints(), painted + 2);
    assert!(held.borrow().iter().all(|dt| *dt == 0.));
    assert!(stepped.borrow().last().is_some_and(|dt| *dt > 0.));

    cx.update(|_, cx| layer.update(cx, |pair| pair.1.left = 2));
    for _ in 0..6 {
        next(cx);
    }
    assert_eq!(
        layer.paints(),
        painted + 5,
        "changed, two more frames of motion, then idle"
    );
    assert!(!layer.is_moving());

    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.0 = None;
            cx.notify();
        });
    });
    drop(layer);
    next(cx);
    next(cx);
    assert_eq!(cx.update(|_, cx| a.watchers(cx) + b.watchers(cx)), 0);
}

/// A line, then a badge over it: in a layer of its own or not.
struct Stacked(bool);
impl LiveLayer for Stacked {
    fn paint(&mut self, _: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        let b = p.bounds();
        let mut line = guiraffe_gpui::PathBuilder::stroke(px(2.));
        line.move_to(b.origin);
        line.line_to(b.bottom_right());
        p.paint_path(line.build().expect("a line"), Hsla::red());
        let badge = fill(b, Hsla::blue());
        if self.0 {
            p.paint_layer(b, |p| p.paint_quad(badge));
        } else {
            p.paint_quad(badge);
        }
        Motion::Settled
    }
}

struct StackedHost(LiveHandle<Stacked>);
impl Render for StackedHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(50.)).h(px(20.)).child(&self.0)
    }
}

#[guiraffe_gpui::test]
fn a_layer_inside_a_live_layer_draws_over_what_came_before(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    for nested in [false, true] {
        let (_, cx) = cx.add_window_view(|_, cx| StackedHost(live_layer(Stacked(nested), cx)));
        cx.run_until_parked();
        let drawn = cx.update(|window, _| window.painted_primitives());
        let at = |kind: &str| {
            drawn
                .iter()
                .position(|line| line.contains(kind))
                .unwrap_or_else(|| panic!("no {kind} in {drawn:#?}"))
        };
        assert_eq!(
            at("Path") < at("Quad"),
            nested,
            "by kind in one layer, over it in another"
        );
    }
}
