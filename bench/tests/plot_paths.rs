//! PlotSurface path allocation gates (#243): a frame where no layer changed costs what an
//! empty plot costs, whatever the layers hold; changing one layer costs that layer.
//!
//! The plot holds 4 layers of a 2,048-point polyline each (the design doc's gate). Each
//! scenario counts the allocations of one step and the frame it causes (median of 11
//! after a warm-up).

use std::{cell::RefCell, rc::Rc};

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::GuiraffeTheme;
use guiraffe_geometry::axis::{Axis, ValueRange};
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render, Styled,
    Window, div, px, size,
};
use guiraffe_timeline::{
    Layer, PlotSurface,
    plot::{Ink, PathPoints, PlotContext, Primitive, Stroke},
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// Measured 2026-12-01 (debug, headless): steady 13 empty and 13 with 4 x 2,048 points;
// one layer replaced 90 (its 2 chunks tessellated); one point of a 10,000-point polyline
// changed 71 (one chunk of 10 tessellated; the other 9 are painted again, which copies
// their vertices once each in `paint_path`). Ceilings sit a little above.
/// Slack between a steady frame of the full plot and of an empty one.
const SLACK: u64 = 4;
/// One layer's 2,048-point polyline replaced by another: its 2 chunks rebuilt.
const CHANGE: u64 = 100;
/// One point of a 10,000-point polyline changed: one chunk of 10 rebuilt.
const POINT: u64 = 75;

fn app() -> HeadlessAppContext {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_timeline::init);
    app
}

struct Data(Rc<RefCell<Primitive>>);
impl Layer for Data {
    fn prepaint(&self, _: &PlotContext, out: &mut Vec<Primitive>) {
        out.push(self.0.borrow().clone());
    }
}

struct Root {
    surface: PlotSurface,
}
impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        div()
            .relative()
            .w(px(800.))
            .h(px(300.))
            .child(self.surface.element(theme, false, 20., 0.))
    }
}

fn trace(phase: f64) -> Primitive {
    Primitive::Polyline {
        points: PathPoints::sample(0.0..2_047.0, 2_048, |x| (x * 0.02 + phase).sin()),
        stroke: Stroke::trace(Ink::Accent),
    }
}

/// Median allocations of `step` and its frame, with `layers` polyline layers.
fn per_frame(
    layers: usize,
    step: impl Fn(&Entity<Root>, &[Rc<RefCell<Primitive>>], usize, &mut guiraffe_gpui::App),
) -> u64 {
    let mut app = app();
    let cells: Vec<_> = (0..layers)
        .map(|k| Rc::new(RefCell::new(trace(k as f64))))
        .collect();
    let mut surface = PlotSurface::new(Axis::new(0., 2_048., 800.));
    surface.range = Some(ValueRange::new(-1.2, 1.2, 300.));
    for cell in &cells {
        surface.add_layer(Data(cell.clone()));
    }
    let handle = app
        .open_window(size(px(800.), px(300.)), move |_, cx| {
            cx.new(|_| Root { surface })
        })
        .expect("window");
    app.run_until_parked();
    let root = app
        .update_window(handle.into(), |_, window, _| {
            window.root::<Root>().flatten().expect("root")
        })
        .expect("live");
    let mut counts = Vec::new();
    for i in 0..15 {
        let (_, c) = count_allocations(|| {
            app.update_window(handle.into(), |_, _, cx| step(&root, &cells, i, cx))
                .ok();
            app.run_until_parked();
        })
        .expect("scope");
        if i >= 4 {
            counts.push(c.allocations);
        }
    }
    counts.sort_unstable();
    counts[counts.len() / 2]
}

#[test]
fn plot_frames_cost_what_changed() {
    let notify = |root: &Entity<Root>,
                  _: &[Rc<RefCell<Primitive>>],
                  _: usize,
                  cx: &mut guiraffe_gpui::App| { cx.notify(root.entity_id()) };
    let steady_empty = per_frame(0, notify);
    let steady_full = per_frame(4, notify);
    // Two prebuilt traces, swapped into layer 0 in turn: the swap itself allocates nothing.
    let (a, b) = (trace(10.), trace(20.));
    let change = per_frame(4, move |root, cells, i, cx| {
        *cells[0].borrow_mut() = if i % 2 == 0 { a.clone() } else { b.clone() };
        cx.notify(root.entity_id())
    });
    // A 10,000-point trace, and a copy with one point moved, in turn in layer 0.
    let long: Vec<(f64, f64)> = (0..10_000).map(|i| (f64::from(i) * 0.2, 0.)).collect();
    let mut moved = long.clone();
    moved[5_000].1 = 0.5;
    let line = |points: Vec<(f64, f64)>| Primitive::Polyline {
        points: points.into(),
        stroke: Stroke::trace(Ink::Accent),
    };
    let (c, d) = (line(long), line(moved));
    let point = per_frame(1, move |root, cells, i, cx| {
        *cells[0].borrow_mut() = if i % 2 == 0 { c.clone() } else { d.clone() };
        cx.notify(root.entity_id())
    });
    eprintln!(
        "allocations per frame: steady empty={steady_empty} 4x2048={steady_full}; \
         one layer changed={change}; one point of 10k changed={point}"
    );
    assert!(
        point <= steady_empty + POINT,
        "one point of 10k changed: {point}"
    );
    assert!(
        steady_full <= steady_empty + SLACK,
        "an unchanged plot allocates nothing extra: {steady_full} vs empty {steady_empty}"
    );
    assert!(
        change <= steady_empty + CHANGE,
        "one layer changed: {change}"
    );
}
