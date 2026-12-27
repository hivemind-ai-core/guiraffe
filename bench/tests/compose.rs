//! Compositing gates (#241): what a change costs in allocations.
//!
//! - a region in a list row, and a decorated element's overlay region,
//!   notify for no more than a region alone;
//! - a `PaintView` update costs no more than notifying a cached view;
//! - a fused view's change costs the same for 4 items as for 64.
//!
//! Render-count gates are in `crates/layout/tests/compose.rs`.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::PaintContext;
use guiraffe_gpui::{
    App, AppContext, Context, Entity, HeadlessAppContext, Hsla, IntoElement, ParentElement, Render,
    Styled, Task, Window, WindowHandle, div, fill, px, size, uniform_list,
};
use guiraffe_layout::{Decorate, Fused, PaintView, Painter, paint_view, region};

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

/// Median allocations of `step` (a change and a notify) followed by a frame.
fn median(app: &mut HeadlessAppContext, mut step: impl FnMut(usize, &mut App)) -> u64 {
    let mut counts = Vec::new();
    for i in 0..9 {
        let (_, c) = count_allocations(|| {
            app.update(|cx| step(i, cx));
            app.run_until_parked();
        })
        .expect("scope");
        counts.push(c.allocations);
    }
    counts.sort_unstable();
    counts[4]
}

/// A small view: a few boxes, one tinted.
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

fn tint(view: &Entity<Curves>, step: usize, cx: &mut App) {
    view.update(cx, |c, cx| {
        c.tint = 0.1 + 0.05 * step as f32;
        cx.notify();
    });
}

#[derive(Clone, Copy)]
enum Shape {
    Alone,
    ListRow,
    Overlay,
}

struct Host {
    shape: Shape,
    target: Entity<Curves>,
    others: Vec<Entity<Curves>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = div().w(px(200.)).h(px(100.));
        match self.shape {
            Shape::Alone => frame
                .child(region(&self.target).size_full())
                .into_any_element(),
            Shape::ListRow => {
                let mut rows = self.others.clone();
                rows.insert(1, self.target.clone());
                frame
                    .child(
                        uniform_list("rows", rows.len(), move |range, _, _| {
                            range
                                .filter_map(|i| rows.get(i))
                                .map(|r| region(r).w(px(100.)).h(px(20.)))
                                .collect()
                        })
                        .size_full(),
                    )
                    .into_any_element()
            }
            Shape::Overlay => frame
                .child(
                    div()
                        .size_full()
                        .child(div().w(px(30.)).h(px(30.)).bg(Hsla::green()))
                        .with_underlay(region(&self.others[0]).size_full())
                        .with_overlay(region(&self.target).size_full()),
                )
                .into_any_element(),
        }
    }
}

fn open<V: 'static + Render>(
    app: &mut HeadlessAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> WindowHandle<V> {
    let handle = app
        .open_window(size(px(300.), px(200.)), build)
        .expect("window");
    app.run_until_parked();
    handle
}

fn region_notify(app: &mut HeadlessAppContext, shape: Shape) -> u64 {
    let target = app.update(|cx| cx.new(|_| Curves { tint: 0.5 }));
    let others: Vec<_> = (0..3)
        .map(|_| app.update(|cx| cx.new(|_| Curves { tint: 0.5 })))
        .collect();
    let t = target.clone();
    let _window = open(app, move |_, cx| {
        cx.new(|_| Host {
            shape,
            target: t,
            others,
        })
    });
    median(app, |step, cx| tint(&target, step, cx))
}

#[test]
fn a_region_in_a_list_row_or_an_overlay_notifies_for_no_more_than_alone() {
    let mut app = app();
    let alone = region_notify(&mut app, Shape::Alone);
    assert!(alone > 0, "a notify draws a frame");
    for shape in [Shape::ListRow, Shape::Overlay] {
        let placed = region_notify(&mut app, shape);
        let name = match shape {
            Shape::ListRow => "list row",
            _ => "overlay",
        };
        assert!(
            placed <= alone,
            "region notify in a {name}: {placed} allocations, alone: {alone}"
        );
    }
}

// ---------------------------------------------------------------------------

struct Playhead {
    x: f32,
}

impl Painter for Playhead {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        let bounds = p.bounds();
        let mut line = bounds;
        line.origin.x += px(self.x);
        line.size.width = px(1.);
        p.paint_quad(fill(line, Hsla::red()));
    }
}

struct PaintHost {
    playhead: Entity<PaintView<Playhead>>,
}

impl Render for PaintHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(200.))
            .h(px(100.))
            .child(paint_view(&self.playhead).size_full())
    }
}

#[test]
fn a_paint_view_update_costs_no_more_than_a_cached_view_notify() {
    let mut app = app();
    let alone = region_notify(&mut app, Shape::Alone);
    let playhead = app.update(|cx| PaintView::new(Playhead { x: 0. }, cx));
    let p = playhead.clone();
    let _window = open(&mut app, move |_, cx| cx.new(|_| PaintHost { playhead: p }));
    let painted = median(&mut app, |step, cx| {
        playhead.update(cx, |view, cx| view.update(|p| p.x = step as f32, cx));
    });
    assert!(
        painted <= alone,
        "PaintView update: {painted} allocations, a cached view notify: {alone}"
    );
}

// ---------------------------------------------------------------------------

struct Bank {
    fused: Fused,
    level: f32,
    _watch: Task<()>,
}

impl Render for Bank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let level = self.level;
        self.fused.painter(move |_, p| {
            let bounds = p.bounds();
            p.paint_quad(fill(bounds, Hsla::green().alpha(level)));
        })
    }
}

struct Strips {
    fused: Fused,
    bank: Entity<Bank>,
}

impl Render for Strips {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(div().flex().flex_wrap().children(
                (0..self.fused.len() as u64).map(|i| self.fused.cell(i).w(px(4.)).h(px(20.))),
            ))
            .child(region(&self.bank).absolute().size_full())
    }
}

fn fused_change(app: &mut HeadlessAppContext, count: usize) -> u64 {
    let fused = Fused::new(count);
    let f = fused.clone();
    let bank = app.update(|cx| {
        cx.new(|cx| Bank {
            _watch: f.watch(cx),
            fused: f,
            level: 0.5,
        })
    });
    let b = bank.clone();
    let _window = open(app, move |_, cx| cx.new(|_| Strips { fused, bank: b }));
    median(app, |step, cx| {
        bank.update(cx, |bank, cx| {
            bank.level = 0.1 + 0.05 * step as f32;
            cx.notify();
        })
    })
}

#[test]
fn a_fused_change_costs_the_same_for_4_items_as_for_64() {
    let mut app = app();
    let few = fused_change(&mut app, 4);
    let many = fused_change(&mut app, 64);
    assert!(few > 0, "a change draws a frame");
    assert!(
        many <= few,
        "fused change: 64 items {many} allocations, 4 items {few}"
    );
}

// ---------------------------------------------------------------------------
// A MeterBank resized in place: a steady-state fed frame costs what it did.

struct MeterRoot {
    bank: Entity<guiraffe_components::MeterBank>,
}

impl Render for MeterRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(region(&self.bank).w(px(1600.)).h(px(120.)))
    }
}

fn fed_frame(app: &mut HeadlessAppContext, bank: &Entity<guiraffe_components::MeterBank>) -> u64 {
    let feeds = app.update(|cx| guiraffe_components::MeterBank::level_cells(bank, cx));
    median(app, |step, cx| {
        let level = -30. + step as f32;
        for feed in &feeds {
            feed.store(guiraffe_components::MeterLevels::stereo(
                guiraffe_components::Level::new(level, level - 6.),
                guiraffe_components::Level::new(level, level - 6.),
            ));
        }
        guiraffe_core::live::LivePublisher::publish(cx);
    })
}

#[test]
fn a_resized_meter_bank_costs_the_same_per_fed_frame() {
    let mut app = app();
    app.update(guiraffe_components::init);
    let options = guiraffe_components::MeterOptions {
        ticks: Vec::new(),
        ..guiraffe_components::MeterOptions::stereo()
    };
    let bank = app.update(|cx| guiraffe_components::MeterBank::keyed(0..64, options, cx));
    let b = bank.clone();
    let _window = open(&mut app, move |_, cx| cx.new(|_| MeterRoot { bank: b }));
    let before = fed_frame(&mut app, &bank);
    // 64 -> 65 -> 64 other keys: the same size, survivors and new meters mixed.
    app.update(|cx| bank.update(cx, |bank, cx| bank.set_cells(0..65, cx)));
    app.run_until_parked();
    app.update(|cx| bank.update(cx, |bank, cx| bank.set_cells(32..96, cx)));
    app.run_until_parked();
    let after = fed_frame(&mut app, &bank);
    assert!(
        after <= before,
        "fed frame after resizing: {after} allocations, before: {before}"
    );
}
