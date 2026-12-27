//! What one playhead tick costs a TracksView of 50 tracks and 2,000 clips, by either path
//! (playback writing the live cell, a seek through the store): the playhead's line and
//! nothing else, whatever the number of rows. `--nocapture` prints the times.
use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::{PaintContext, live::LivePublisher};
use guiraffe_geometry::axis::TimeFormat;
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render, Styled,
    Window, WindowHandle, div, px, size,
};
use guiraffe_state::Store;
use guiraffe_test::render::RenderCounter;
use guiraffe_timeline::{
    ClipPaint, ClipPainter, LanePaint, LanePainter, Track, TracksView,
    tracks_model::{SetPlayhead, TrackRow, TracksModel, tracks_store},
};
use std::rc::Rc;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Root(Entity<TracksView>, RenderCounter);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.hit();
        div().size_full().child(TracksView::cached_view(&self.0))
    }
}

/// Counts every clip and lane painted.
struct Counted(RenderCounter);
impl ClipPainter for Counted {
    fn paint(&self, _: &ClipPaint<'_>, _: &mut PaintContext<'_>) {
        self.0.hit();
    }
}
impl LanePainter for Counted {
    fn paint(&self, _: &LanePaint<'_>, _: &mut PaintContext<'_>) {
        self.0.hit();
    }
}

#[derive(Debug, Clone, Copy)]
enum Path {
    Cell,
    Store,
}

#[test]
fn a_playhead_tick_paints_the_playhead_alone() {
    // Painters count what is painted; the timed runs go without them, as a plain view does.
    for (path, painters) in [
        (Path::Cell, true),
        (Path::Store, true),
        (Path::Cell, false),
        (Path::Store, false),
    ] {
        tick(path, painters);
    }
}

fn tick(path: Path, painters: bool) {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_layout::init);
    let renders = RenderCounter::default();
    let painted = RenderCounter::default();
    let mut made: Option<(Store<TracksModel>, Entity<TracksView>)> = None;
    let handle: WindowHandle<Root> = app
        .open_window(size(px(1600.), px(2100.)), |window, cx| {
            LivePublisher::attach(window, cx);
            guiraffe_timeline::init(cx);
            let rows = (0..50u64)
                .map(|i| {
                    let mut t = Track::default();
                    for c in 0..40 {
                        t.insert(f64::from(c) * 2., 1.5);
                    }
                    TrackRow::new(100 + i, format!("Track {i}"), t).with_height(40.)
                })
                .collect();
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            let view = TracksView::with_store(store.clone(), TimeFormat::Seconds, 80., cx);
            if painters {
                view.update(cx, |v, cx| {
                    v.set_clip_painter(Some(Rc::new(Counted(painted.clone()))), cx);
                    v.set_lane_painter(Some(Rc::new(Counted(painted.clone()))), cx);
                });
            }
            made = Some((store, view.clone()));
            cx.new(|_| Root(view, renders.clone()))
        })
        .expect("window");
    let (store, view) = made.expect("made");
    let cell = app.update(|cx| view.read(cx).playhead_cell());
    let any: guiraffe_gpui::AnyWindowHandle = handle.into();
    let mut results = Vec::new();
    let mut before = (0, 0);
    for f in 0..220 {
        any.update(&mut app, |_, window, _| window.reset_layout_stats())
            .expect("reset");
        if f == 20 {
            before = (renders.get(), painted.get());
        }
        let at = f64::from(f + 1) * 0.1;
        let start = std::time::Instant::now();
        // The write, the flush it causes, and the frame that shows it, wherever each runs.
        let (stats, c) = count_allocations(|| {
            match path {
                Path::Cell => cell.set(at),
                Path::Store => app.update(|cx| store.dispatch(SetPlayhead(at), cx)),
            }
            any.update(&mut app, |_, window, cx| {
                window.run_frame_observers(cx);
            })
            .expect("publish");
            // A dirty window is drawn as the update ends.
            any.update(&mut app, |_, window, _| window.layout_stats())
                .expect("frame")
        })
        .expect("scope");
        let us = start.elapsed().as_secs_f64() * 1e6;
        if f >= 20 {
            assert_eq!(
                stats.views_built, 1,
                "{path:?} {f}: the playhead's view: {stats:?}"
            );
            assert_eq!(
                (
                    stats.nodes_created,
                    stats.style_writes,
                    stats.children_writes
                ),
                (0, 0, 0),
                "{path:?} {f}: no layout change: {stats:?}"
            );
            assert!(
                c.allocations < 200,
                "{path:?} {f}: {} allocations",
                c.allocations
            );
            results.push((us, c.allocations));
        }
    }
    assert_eq!(
        app.update(|cx| view.read(cx).playhead()).max(0.),
        220. * 0.1,
        "the view reports the live playhead"
    );
    assert_eq!(renders.get(), before.0, "{path:?}: the host never renders");
    assert_eq!(
        painted.get(),
        before.1,
        "{path:?}: no clip or lane is painted"
    );
    if painters {
        assert!(before.1 > 2_000, "the clips were painted to begin with");
    }
    results.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mid = results[results.len() / 2];
    println!(
        "TICK {path:?} painters {painters}: median {:.0} us, p95 {:.0} us, {} allocations",
        mid.0,
        results[results.len() * 95 / 100].0,
        mid.1,
    );
}
