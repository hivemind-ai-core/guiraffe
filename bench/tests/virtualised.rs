//! Virtualised container gates (#242): scrolling a frame allocates a small
//! constant, the same for 1k items as for 100k, and the host is never
//! rendered. Render-count gates are in `crates/layout/tests/virtualised.rs`.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_gpui::{
    AnyElement, App, AppContext, Context, HeadlessAppContext, Hsla, IntoElement, ParentElement,
    Render, Styled, Window, div, px, size,
};
use guiraffe_layout::{Extents, ScrollSource, ScrollSync, VirtualList};
use std::cell::Cell;
use std::rc::Rc;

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

struct Host {
    sync: ScrollSync,
    rows: Rc<Extents>,
    renders: Rc<Cell<usize>>,
}

fn row(i: usize, _: &mut Window, _: &mut App) -> AnyElement {
    div()
        .size_full()
        .bg(Hsla::blue().alpha(0.2 + (i % 4) as f32 * 0.1))
        .into_any_element()
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .w(px(300.))
            .h(px(200.))
            .child(VirtualList::new("rows", &self.sync, self.rows.clone()).item(row))
    }
}

/// Median allocations of a 1 px scroll and its frame; and host renders.
fn scroll_frame(count: usize) -> (u64, usize) {
    let mut app = app();
    let sync = app.update(ScrollSync::new);
    let renders = Rc::new(Cell::new(0));
    let rows = Rc::new(Extents::new(
        (0..count).map(|i| 18.0 + (i % 3) as f32 * 4.0),
    ));
    let host = Host {
        sync: sync.clone(),
        rows,
        renders: renders.clone(),
    };
    app.open_window(size(px(300.), px(200.)), move |_, cx| cx.new(|_| host))
        .expect("window");
    app.run_until_parked();
    let before = renders.get();
    let mut counts = Vec::new();
    for i in 0..9 {
        let (_, c) = count_allocations(|| {
            // Back and forth inside the overscan: nothing new comes into view.
            let d = if i % 2 == 0 { 1.0 } else { -1.0 };
            app.update(|cx| sync.scroll_by(0.0, 10.0 + d, ScrollSource::Program, cx));
            app.run_until_parked();
        })
        .expect("scope");
        counts.push(c.allocations);
    }
    counts.sort_unstable();
    (counts[4], renders.get() - before)
}

#[test]
fn a_scroll_frame_allocates_the_same_for_1k_and_100k_items() {
    let (small, small_host) = scroll_frame(1_000);
    let (large, large_host) = scroll_frame(100_000);
    assert_eq!(
        (small_host, large_host),
        (0, 0),
        "a scroll rendered the host"
    );
    assert!(
        large <= small + small / 10 + 8,
        "100k items: {large} allocations a frame, 1k: {small}"
    );
    // Moved rows are drawn from their copies (#242 follow-up): no row
    // renders, about one allocation per visible row (its record's context)
    // plus the list's own render. Was 237 when moved rows rendered again.
    assert!(large <= 120, "{large} allocations a scroll frame");
    eprintln!("scroll frame allocations: 1k {small}, 100k {large}");
}
