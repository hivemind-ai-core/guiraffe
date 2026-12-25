//! Virtualised containers (#242): render-count gates at 100k items. A scroll
//! renders the container alone (the host 0 times), moves built items without
//! rendering them, and builds only the items that came into view. Allocation
//! gates are in `bench/tests/virtualised.rs`.

use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AnyElement, App, Context, Hsla, Modifiers, MouseButton, Render, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px,
};
use guiraffe_layout::{
    Extents, Orientation, Overview, ScrollSync, VirtualGrid, VirtualList, VirtualProbe,
};
use guiraffe_test::render::RenderCounter;
use std::rc::Rc;

const ROWS: usize = 100_000;
const ROW_H: f32 = 20.0;
const VIEW: f32 = 200.0;

thread_local! {
    /// Calls of `item`: every render of a built item.
    static ITEM_RENDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn item_renders() -> usize {
    ITEM_RENDERS.with(|c| c.get())
}

fn item(i: usize, _: &mut Window, _: &mut App) -> AnyElement {
    ITEM_RENDERS.with(|c| c.set(c.get() + 1));
    div()
        .size_full()
        .bg(Hsla::red().alpha(0.2 + (i % 5) as f32 * 0.1))
        .into_any_element()
}

/// A host with two lists sharing vertical scroll (headers and lanes).
struct Lists {
    renders: RenderCounter,
    sync: ScrollSync,
    rows: Rc<Extents>,
    headers: VirtualProbe,
    lanes: VirtualProbe,
    revision: u64,
}

impl Render for Lists {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .flex()
            .w(px(300.))
            .h(px(VIEW))
            .child(
                div().w(px(100.)).h_full().child(
                    VirtualList::new("headers", &self.sync, self.rows.clone())
                        .item(item)
                        .revision(self.revision)
                        .probe(&self.headers),
                ),
            )
            .child(
                div().w(px(200.)).h_full().child(
                    VirtualList::new("lanes", &self.sync, self.rows.clone())
                        .item(item)
                        .probe(&self.lanes),
                ),
            )
    }
}

/// Asserts the frame drawn from moved copies equals a full redraw.
fn assert_frame_is_full_redraw(cx: &mut VisualTestContext) {
    let moved = cx.update(|window, _| format!("{:?}", window.painted_quads()));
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
    assert_eq!(moved, full, "the moved frame is what a full redraw draws");
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn lists(cx: &mut TestAppContext) -> (guiraffe_gpui::Entity<Lists>, &mut VisualTestContext) {
    cx.update(guiraffe_components::kit::init);
    let sync = cx.update(ScrollSync::new);
    // Variable sizes: every tenth row is taller.
    let rows = Rc::new(Extents::new(
        (0..ROWS).map(|i| if i % 10 == 0 { ROW_H * 2.0 } else { ROW_H }),
    ));
    let (view, cx) = cx.add_window_view(|_, _| Lists {
        renders: RenderCounter::new(),
        sync,
        rows,
        headers: VirtualProbe::new(),
        lanes: VirtualProbe::new(),
        revision: 0,
    });
    frame(cx);
    frame(cx);
    (view, cx)
}

#[guiraffe_gpui::test]
fn a_scroll_renders_neither_the_host_nor_built_items(cx: &mut TestAppContext) {
    let (view, cx) = lists(cx);
    let (sync, host, headers, lanes) = cx.update(|_, cx| {
        let v = view.read(cx);
        (
            v.sync.clone(),
            v.renders.clone(),
            v.headers.clone(),
            v.lanes.clone(),
        )
    });
    let visible = headers.get().items_live;
    assert!(
        visible > 0 && visible < 30,
        "only the view is built: {visible}"
    );
    assert_eq!(
        cx.update(|_, cx| sync.y(cx)).total,
        2_200_000.0,
        "the lists wrote the axis total"
    );

    // Within the overscan: nothing is built, the host is not rendered.
    let (host0, built0, renders0) = (host.get(), headers.get().items_built, headers.get().renders);
    let (lanes0, lane_built0) = (lanes.get().renders, lanes.get().items_built);
    let items0 = item_renders();
    for _ in 0..10 {
        cx.update(|_, cx| sync.scroll_by(0.0, 1.0, guiraffe_gpui_source(), cx));
        frame(cx);
    }
    assert_eq!(host.get(), host0, "a scroll re-rendered the host");
    assert_eq!(item_renders(), items0, "a scroll re-rendered built rows");
    assert_eq!(
        headers.get().items_built,
        built0,
        "a scroll inside the built range built items"
    );
    assert_eq!(
        headers.get().renders,
        renders0 + 10,
        "the list renders once per scroll frame"
    );
    assert_eq!(lanes.get().renders, lanes0 + 10, "the other pane follows");
    assert_eq!(lanes.get().items_built, lane_built0);

    // One screen: builds at most visible + 2 * overscan, all far from item count.
    let built = headers.get().items_built;
    cx.update(|_, cx| sync.scroll_by(0.0, f64::from(VIEW), guiraffe_gpui_source(), cx));
    frame(cx);
    let new = headers.get().items_built - built;
    assert!(
        new > 0 && new as usize <= visible + 4,
        "built {new} for one screen"
    );
    assert_eq!(host.get(), host0);

    // A jump to the end of 100k rows builds one screen too.
    let built = headers.get().items_built;
    cx.update(|_, cx| sync.scroll_to(None, Some(f64::MAX), guiraffe_gpui_source(), cx));
    frame(cx);
    assert!((headers.get().items_built - built) as usize <= visible + 4);
    assert!(headers.get().items_live <= visible + 4);
    assert_eq!(host.get(), host0);

    // A small scroll again: rows drawn from their copies draw what a full
    // redraw draws.
    cx.update(|_, cx| sync.scroll_by(0.0, -3.0, guiraffe_gpui_source(), cx));
    frame(cx);
    assert_frame_is_full_redraw(cx);
}

fn guiraffe_gpui_source() -> guiraffe_layout::ScrollSource {
    guiraffe_layout::ScrollSource::Program
}

#[guiraffe_gpui::test]
fn a_new_revision_rebuilds_built_items(cx: &mut TestAppContext) {
    let (view, cx) = lists(cx);
    let headers = cx.update(|_, cx| view.read(cx).headers.clone());
    let (built, live) = (headers.get().items_built, headers.get().items_live);
    view.update(cx, |v, cx| {
        v.revision += 1;
        cx.notify();
    });
    frame(cx);
    assert_eq!(headers.get().items_built, built + live as u64);
}

#[guiraffe_gpui::test]
fn the_wheel_scrolls_both_panes(cx: &mut TestAppContext) {
    let (view, cx) = lists(cx);
    let sync = cx.update(|_, cx| view.read(cx).sync.clone());
    cx.simulate_event(ScrollEvent {
        position: point(px(250.), px(50.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-35.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: guiraffe_gpui::ScrollSource::Pointer,
    });
    assert_eq!(cx.update(|_, cx| sync.y(cx)).offset, 35.0);
    assert_eq!(
        cx.update(|_, cx| sync.x(cx)).offset,
        0.0,
        "a vertical list leaves x"
    );
}

/// A 100k x 100 grid with one frozen row and column.
struct GridHost {
    renders: RenderCounter,
    sync: ScrollSync,
    probe: VirtualProbe,
}

impl Render for GridHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().w(px(300.)).h(px(VIEW)).child(
            VirtualGrid::new(
                "grid",
                &self.sync,
                Rc::new(Extents::uniform(ROWS, ROW_H)),
                Rc::new(Extents::new((0..100).map(|c| 40.0 + (c % 3) as f32 * 10.0))),
            )
            .frozen(1, 1)
            .cell(|r, c, w, cx| item(r + c, w, cx))
            .probe(&self.probe),
        )
    }
}

#[guiraffe_gpui::test]
fn a_grid_scrolls_both_axes_without_rendering_its_host(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let sync = cx.update(ScrollSync::new);
    let (view, cx) = cx.add_window_view(|_, _| GridHost {
        renders: RenderCounter::new(),
        sync: sync.clone(),
        probe: VirtualProbe::new(),
    });
    frame(cx);
    frame(cx);
    let (host, probe) =
        cx.update(|_, cx| (view.read(cx).renders.clone(), view.read(cx).probe.clone()));
    let live = probe.get().items_live;
    assert!(live > 0 && live < 300, "only cells in view: {live}");
    let host0 = host.get();
    let built = probe.get().items_built;
    cx.update(|_, cx| sync.scroll_by(3.0, 3.0, guiraffe_gpui_source(), cx));
    frame(cx);
    assert_eq!(host.get(), host0);
    assert_eq!(
        probe.get().items_built,
        built,
        "a small scroll builds nothing"
    );
    cx.update(|_, cx| sync.scroll_by(1000.0, 50_000.0, guiraffe_gpui_source(), cx));
    frame(cx);
    assert_eq!(host.get(), host0);
    assert!(
        probe.get().items_live < 300,
        "{} live",
        probe.get().items_live
    );
}

struct OverviewHost {
    sync: ScrollSync,
    rows: Rc<Extents>,
}

impl Render for OverviewHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .child(
                div()
                    .w(px(100.))
                    .h(px(100.))
                    .child(VirtualList::new("list", &self.sync, self.rows.clone()).item(item)),
            )
            .child(
                div().w(px(20.)).h(px(100.)).child(
                    Overview::new("overview", &self.sync).orientation(Orientation::Vertical),
                ),
            )
    }
}

#[guiraffe_gpui::test]
fn an_overview_jumps_and_pans(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let sync = cx.update(ScrollSync::new);
    let (_, cx) = cx.add_window_view(|_, _| OverviewHost {
        sync: sync.clone(),
        rows: Rc::new(Extents::uniform(100, 10.0)), // 1000 px in a 100 px view
    });
    frame(cx);
    frame(cx);
    // Click at 50% of the track: centre the view there.
    let at = point(px(110.), px(50.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert_eq!(cx.update(|_, cx| sync.y(cx)).offset, 450.0);
    // Drag 10 px (10% of the track) down: pan by 100 px.
    cx.simulate_mouse_move(
        point(px(110.), px(60.)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(cx.update(|_, cx| sync.y(cx)).offset, 550.0);
    cx.simulate_mouse_up(
        point(px(110.), px(60.)),
        MouseButton::Left,
        Modifiers::default(),
    );
}
