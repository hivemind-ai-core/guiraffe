//! CachedCanvas (#240): one changed item repaints one bucket whatever the item count,
//! scrolling and zooming rebuild nothing, unchanged frames copy every bucket.
use guiraffe_components::cached_canvas::{
    CachedCanvas, CachedCanvasState, PaintStats, Sketch, ViewTransform, WorldPoint, WorldRect,
};
use guiraffe_gpui::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext, VisualTestContext,
    Window, div, hsla, px,
};
use guiraffe_test::render::RenderCounter;

struct Host {
    state: Entity<CachedCanvasState>,
    renders: RenderCounter,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size_full()
            .child(CachedCanvas::new(&self.state).w(px(800.)).h(px(600.)))
    }
}

/// A note as the piano roll draws it: a rectangle and a label clipped to it. World
/// units: x in beats (16 per 800 px at scale 50), y in rows (12 px each).
fn note(i: u64, velocity: f32) -> Sketch {
    let x = (i % 100) as f64 * 1.5;
    let y = (i / 100) as f64;
    let bounds = WorldRect::new(WorldPoint::new(x, y), (1.0, 1.0));
    Sketch::new()
        .rect(bounds, hsla(0.6, 0.5, velocity, 1.0))
        .text(
            WorldPoint::new(x, y),
            "C4",
            px(9.),
            hsla(0., 0., 1., 1.),
            Some(bounds),
        )
}

fn view(x: f64, y: f64, sx: f64, sy: f64) -> ViewTransform {
    ViewTransform::new((x, y), (sx, sy), (800., 600.))
}

fn mount(
    cx: &mut TestAppContext,
    count: u64,
) -> (
    Entity<CachedCanvasState>,
    Entity<Host>,
    RenderCounter,
    &mut VisualTestContext,
) {
    cx.update(guiraffe_components::init);
    let renders = RenderCounter::new();
    let r = renders.clone();
    let mut state = None;
    let (host, vcx) = cx.add_window_view(|_, cx| {
        // Cells of 8 beats by 8 rows: about 40 notes each.
        let s = CachedCanvasState::with_cell((8.0, 8.0), cx);
        s.update(cx, |s, cx| {
            // In-view painting only: nothing is painted ahead, so every frame's stats
            // describe the change it shows.
            s.set_prewarm(0);
            s.set_transform(view(0., 0., 50., 12.), cx);
            s.set_items((0..count).map(|i| (i, note(i, 0.5))), cx);
        });
        state = Some(s.clone());
        Host {
            state: s,
            renders: r,
        }
    });
    let Some(state) = state else {
        panic!("the host built its state");
    };
    vcx.run_until_parked();
    (state, host, renders, vcx)
}

fn stats(state: &Entity<CachedCanvasState>, cx: &mut VisualTestContext) -> PaintStats {
    cx.update(|_, cx| state.read(cx).last_stats())
}

fn one_change_among(count: u64, cx: &mut TestAppContext) -> PaintStats {
    let (state, _, _, cx) = mount(cx, count);
    let first = stats(&state, cx);
    assert!(first.buckets_painted >= 1);
    assert_eq!(first.buckets_replayed, 0);
    state.update(cx, |s, cx| s.set_item(3, note(3, 0.8), cx));
    cx.run_until_parked();
    stats(&state, cx)
}

#[guiraffe_gpui::test]
fn one_changed_item_among_10_000_repaints_one_bucket(cx: &mut TestAppContext) {
    let s = one_change_among(10_000, cx);
    assert_eq!(s.buckets_painted, 1, "{s:?}");
    assert!(
        s.buckets_replayed > 10,
        "the other visible buckets are copied: {s:?}"
    );
    assert!(s.items_painted <= 64, "only the bucket's items: {s:?}");
    assert_eq!(
        s.lines_shaped, 1,
        "only the changed note's label is shaped: {s:?}"
    );
    assert!(
        s.buckets_culled > 0,
        "buckets out of view aren't touched: {s:?}"
    );
}

#[guiraffe_gpui::test]
fn one_changed_item_among_10_costs_the_same(cx: &mut TestAppContext) {
    let s = one_change_among(10, cx);
    assert_eq!(s.buckets_painted, 1, "{s:?}");
    assert_eq!(s.lines_shaped, 1, "{s:?}");
}

#[guiraffe_gpui::test]
fn an_equal_item_repaints_nothing(cx: &mut TestAppContext) {
    let (state, _, renders, cx) = mount(cx, 1000);
    let before = renders.get();
    state.update(cx, |s, cx| s.set_item(3, note(3, 0.5), cx));
    cx.run_until_parked();
    assert_eq!(renders.get(), before, "no change, no render");
}

#[guiraffe_gpui::test]
fn an_unchanged_canvas_replays_every_visible_bucket(cx: &mut TestAppContext) {
    let (state, host, _, cx) = mount(cx, 10_000);
    let first = stats(&state, cx);
    host.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let s = stats(&state, cx);
    assert_eq!(s.buckets_painted, 0, "{s:?}");
    assert_eq!(s.items_painted, 0, "{s:?}");
    assert_eq!(
        s.buckets_replayed + s.buckets_painted,
        first.buckets_painted
    );
}

#[guiraffe_gpui::test]
fn scrolling_and_zooming_rebuild_no_items(cx: &mut TestAppContext) {
    let (state, _, _, cx) = mount(cx, 10_000);
    let first = stats(&state, cx);
    assert!(first.lines_shaped > 0);

    state.update(cx, |s, cx| s.set_transform(view(0., 8., 50., 12.), cx));
    cx.run_until_parked();
    let scrolled = stats(&state, cx);
    assert!(
        scrolled.items_painted > 0,
        "visible items paint at the new place"
    );
    assert!(
        scrolled.items_painted < 10_000 / 4,
        "only the visible items: {scrolled:?}"
    );

    state.update(cx, |s, cx| s.set_transform(view(0., 8., 100., 24.), cx));
    cx.run_until_parked();
    let zoomed = stats(&state, cx);
    assert!(zoomed.items_painted > 0);
    assert_eq!(
        zoomed.lines_shaped, 0,
        "labels shown before keep their shaping: {zoomed:?}"
    );

    // Back to the first view: every label was shaped before.
    state.update(cx, |s, cx| s.set_transform(view(0., 0., 50., 12.), cx));
    cx.run_until_parked();
    let back = stats(&state, cx);
    assert_eq!(back.lines_shaped, 0, "{back:?}");
    assert_eq!(state.read_with(cx, |s, _| s.len()), 10_000);
}

#[guiraffe_gpui::test]
fn removing_and_clearing_items(cx: &mut TestAppContext) {
    let (state, _, _, cx) = mount(cx, 100);
    state.update(cx, |s, cx| s.remove_item(3, cx));
    cx.run_until_parked();
    let s = stats(&state, cx);
    assert_eq!(s.buckets_painted, 1, "{s:?}");
    assert!(state.read_with(cx, |s, _| s.item(3).is_none()));
    state.update(cx, |s, cx| s.clear(cx));
    cx.run_until_parked();
    assert_eq!(stats(&state, cx), PaintStats::default());
    assert!(state.read_with(cx, |s, _| s.is_empty()));
}

/// A curve per row, as an automation lane draws it.
fn curve(i: u64) -> Sketch {
    let x = (i % 100) as f64 * 1.5;
    let y = (i / 100) as f64;
    let points: std::rc::Rc<[WorldPoint]> = (0..8)
        .map(|k| WorldPoint::new(x + f64::from(k) * 0.15, y + 0.5 + 0.3 * f64::from(k % 2)))
        .collect();
    Sketch::new().mark(guiraffe_components::cached_canvas::Mark::Polyline {
        points,
        width: px(1.5),
        color: hsla(0.3, 0.6, 0.5, 1.0),
    })
}

#[guiraffe_gpui::test]
fn panning_moves_paths_and_zooming_tessellates_only_visible_ones(cx: &mut TestAppContext) {
    let (state, _, _, cx) = mount(cx, 0);
    state.update(cx, |s, cx| {
        s.set_items((0..10_000).map(|i| (i, curve(i))), cx)
    });
    cx.run_until_parked();
    let first = stats(&state, cx);
    assert!(first.paths_built > 0);
    assert_eq!(first.paths_built, first.items_painted, "{first:?}");

    // A fractional pan (snapped to device pixels) and back: buckets are moved, no path is
    // tessellated or even moved one by one.
    for (x, y) in [(0.3, 0.4), (0., 0.)] {
        state.update(cx, |s, cx| s.set_transform(view(x, y, 50., 12.), cx));
        cx.run_until_parked();
        let panned = stats(&state, cx);
        assert!(
            panned.buckets_moved + panned.buckets_replayed > 0,
            "{panned:?}"
        );
        assert_eq!(
            panned.paths_built, 0,
            "a pan tessellates nothing: {panned:?}"
        );
    }

    state.update(cx, |s, cx| s.set_transform(view(0., 0., 100., 24.), cx));
    cx.run_until_parked();
    let zoomed = stats(&state, cx);
    assert_eq!(
        zoomed.paths_translated, 0,
        "a zoom tessellates again: {zoomed:?}"
    );
    assert_eq!(
        zoomed.paths_built, zoomed.items_painted,
        "only the visible: {zoomed:?}"
    );
    assert!(zoomed.paths_built < 10_000 / 4, "{zoomed:?}");
}

#[guiraffe_gpui::test]
fn a_pan_by_whole_pixels_moves_buckets_without_painting_items(cx: &mut TestAppContext) {
    let (state, _, _, cx) = mount(cx, 10_000);
    // 1 px across, 3 px down; back and forth, always within the overscan.
    for (x, y) in [(0.02, 0.25), (0., 0.), (0.02, 0.25)] {
        state.update(cx, |s, cx| s.set_transform(view(x, y, 50., 12.), cx));
        cx.run_until_parked();
        let s = stats(&state, cx);
        assert!(s.buckets_moved + s.buckets_replayed > 10, "{s:?}");
        assert_eq!(
            s.buckets_moved > 0,
            x != 0.,
            "moved unless back where recorded: {s:?}"
        );
        assert_eq!(s.items_painted, 0, "{s:?}");
        assert_eq!(s.buckets_painted, 0, "{s:?}");
        assert_eq!(
            s.lines_shaped + s.paths_built + s.paths_translated,
            0,
            "{s:?}"
        );
    }
    // Past the overscan: painted afresh, then moved again from there.
    state.update(cx, |s, cx| s.set_transform(view(10., 10., 50., 12.), cx));
    cx.run_until_parked();
    assert!(stats(&state, cx).buckets_painted > 0);
}
