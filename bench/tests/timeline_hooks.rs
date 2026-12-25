//! Extendable bases cost nothing they don't use: a ruler stack whose playhead moves renders
//! no ruler row, a TracksView lane painter adds no frame allocation, and hovering host clip
//! zones renders no ancestor and allocates nothing per move.
use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_geometry::axis::{Axis, TimeFormat};
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, Modifiers, MouseMoveEvent,
    ParentElement, PlatformInput, Render, Styled, Window, WindowHandle, div, point, px, size,
};
use guiraffe_test::render::RenderCounter;
use guiraffe_timeline::{
    RulerStyle, TimeRuler, Track, TracksView,
    ruler_model::{LocatorId, RulerAction, RulerModel, ruler_store},
    tracks_model::{TrackRow, TracksModel, tracks_store},
};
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

struct Stack {
    rows: Vec<Entity<TimeRuler>>,
    renders: RenderCounter,
}
impl Render for Stack {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .w(px(1200.))
            .flex()
            .flex_col()
            .children(self.rows.iter().cloned())
    }
}

/// Four ruler rows on one viewport and one live playhead: each playhead frame paints the
/// bar row's playhead view alone. No row renders, no layout node changes, and frames
/// allocate the same early and late.
#[test]
fn a_moving_playhead_renders_no_ruler_row() {
    let mut app = app();
    let renders = RenderCounter::default();
    let playhead = app.update(|cx| LiveCell::new(0.0, cx));
    let (cell, counter) = (playhead.clone(), renders.clone());
    let handle: WindowHandle<Stack> = app
        .open_window(size(px(1200.), px(200.)), move |window, cx| {
            LivePublisher::attach(window, cx);
            guiraffe_timeline::init(cx);
            let mut model = RulerModel::new(0.0..256., TimeFormat::Seconds);
            for k in 0..32u64 {
                model.apply(RulerAction::AddLocator {
                    id: LocatorId(k),
                    name: format!("Part {k}").into(),
                    time: k as f64 * 8.,
                });
            }
            model.apply(RulerAction::SetRange { range: 16.0..48.0 });
            let store = ruler_store(model, 8, cx);
            let t = Axis::new(0., 64., 1200.).transform();
            let styles = [
                RulerStyle::SECTIONS,
                RulerStyle::LOOP,
                RulerStyle::MARKERS,
                RulerStyle::BARS,
            ];
            let rows = styles
                .into_iter()
                .map(|style| {
                    let row = TimeRuler::new(store.clone(), Axis::new(0., 1., 1200.), cx);
                    row.update(cx, |r, cx| {
                        r.set_style(style, cx);
                        r.set_transform(t, cx);
                        r.set_playhead_cell(cell.clone(), cx);
                    });
                    row
                })
                .collect();
            cx.new(|_| Stack {
                rows,
                renders: counter,
            })
        })
        .expect("window");
    let frame = |app: &mut HeadlessAppContext| {
        let any: guiraffe_gpui::AnyWindowHandle = handle.into();
        any.update(app, |_, window, cx| {
            window.reset_layout_stats();
            let ((), c) = count_allocations(|| {
                window.run_frame_observers(cx);
                window.draw(cx).clear(cx);
            })
            .expect("scope");
            (c.allocations, window.layout_stats())
        })
        .expect("frame")
    };
    for _ in 0..3 {
        frame(&mut app);
    }
    let before = renders.get();
    let mut allocations = Vec::new();
    for f in 0..40 {
        playhead.set(f64::from(f + 1) * 0.5);
        let (a, stats) = frame(&mut app);
        assert_eq!(
            stats.views_built, 1,
            "frame {f}: only the playhead view renders: {stats:?}"
        );
        assert_eq!(
            (
                stats.nodes_created,
                stats.style_writes,
                stats.children_writes
            ),
            (0, 0, 0),
            "frame {f}: no layout change: {stats:?}"
        );
        if f >= 5 {
            allocations.push(a);
        }
    }
    assert_eq!(renders.get(), before, "the stack never rendered");
    let (min, max) = (
        allocations.iter().min().copied().unwrap_or(0),
        allocations.iter().max().copied().unwrap_or(0),
    );
    println!("ruler stack playhead frame allocations: min {min} max {max}");
    assert_eq!(min, max, "playhead frames allocate a constant amount");
}

struct TracksRoot {
    view: Entity<TracksView>,
    renders: RenderCounter,
}
impl Render for TracksRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().size_full().child(self.view.clone())
    }
}

struct Lanes;
impl guiraffe_timeline::LanePainter for Lanes {
    fn paint(
        &self,
        lane: &guiraffe_timeline::LanePaint<'_>,
        window: &mut Window,
        _: &mut guiraffe_gpui::App,
    ) {
        let b = lane.bounds;
        window.paint_quad(guiraffe_gpui::fill(
            guiraffe_gpui::Bounds::new(b.origin, size(b.size.width, px(1.))),
            guiraffe_gpui::rgb(0x33_66_cc),
        ));
    }
}

/// Fade corners and a gain handle on every clip.
struct Handles;
impl guiraffe_timeline::ClipZones for Handles {
    fn zone_at(
        &self,
        clip: &guiraffe_timeline::ZoneQuery<'_>,
        local: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    ) -> Option<guiraffe_timeline::ClipZone> {
        use guiraffe_timeline::{ClipZone, ZoneTarget};
        let w = clip.size.width;
        let kind = if local.y < px(6.) && local.x < px(8.) {
            1
        } else if local.y < px(6.) && local.x > w - px(8.) {
            2
        } else if local.y < px(4.) {
            3
        } else {
            return None;
        };
        Some(ClipZone {
            kind,
            cursor: guiraffe_gpui::CursorStyle::ResizeUpDown.into(),
            target: ZoneTarget::Host,
        })
    }
}

fn tracks(
    app: &mut HeadlessAppContext,
    lanes: bool,
    zones: bool,
) -> (WindowHandle<TracksRoot>, Entity<TracksView>, RenderCounter) {
    let renders = RenderCounter::default();
    let counter = renders.clone();
    let mut handle = None;
    let window = app
        .open_window(size(px(1200.), px(800.)), |_, cx| {
            guiraffe_timeline::init(cx);
            // 20 rows of 30 clips: 600 clips in view.
            let rows = (0..20)
                .map(|t| {
                    let mut track = Track::default();
                    for k in 0..30 {
                        track.insert(k as f64 * 2., 1.5);
                    }
                    TrackRow::new(t as u64, format!("Track {t}"), track).with_height(36.)
                })
                .collect();
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            let view = TracksView::with_store(store, TimeFormat::Seconds, 60., cx);
            view.update(cx, |v, cx| {
                if lanes {
                    v.set_lane_painter(Some(Rc::new(Lanes)), cx);
                }
                if zones {
                    v.set_clip_zones(Some(Rc::new(Handles)), cx);
                }
            });
            handle = Some(view.clone());
            cx.new(|_| TracksRoot {
                view,
                renders: counter,
            })
        })
        .expect("window");
    (window, handle.expect("view"), renders)
}

fn repaint(
    app: &mut HeadlessAppContext,
    w: WindowHandle<TracksRoot>,
    view: &Entity<TracksView>,
) -> u64 {
    let frame = |app: &mut HeadlessAppContext| {
        app.update_window(w.into(), |_, win, cx| {
            view.update(cx, |_, cx| cx.notify());
            win.draw(cx).clear(cx)
        })
        .expect("frame")
    };
    for _ in 0..6 {
        frame(app);
        app.run_until_parked();
    }
    let ((), c) = count_allocations(|| frame(app)).expect("scope");
    c.allocations
}

/// The lane painter runs per visible row without allocating; zones that aren't hovered
/// cost a repaint nothing.
#[test]
fn tracks_lane_painter_and_idle_zones_add_no_frame_allocations() {
    let mut app = app();
    let (w, v, _) = tracks(&mut app, false, false);
    let plain = repaint(&mut app, w, &v);
    let (w, v, _) = tracks(&mut app, true, false);
    let lanes = repaint(&mut app, w, &v);
    let (w, v, _) = tracks(&mut app, false, true);
    let zones = repaint(&mut app, w, &v);
    println!("tracks repaint allocations: plain {plain}, lanes {lanes}, zones {zones}");
    assert_eq!(lanes, plain, "the lane painter allocates nothing");
    assert_eq!(zones, plain, "unhovered zones cost nothing");
}

/// Hovering across 600 clips with three zones each: moves within a zone allocate nothing
/// and render nothing; no move renders the view's ancestors.
#[test]
fn hovering_clip_zones_renders_no_ancestor_and_allocates_nothing_per_move() {
    let mut app = app();
    let (w, view, root_renders) = tracks(&mut app, false, true);
    for _ in 0..3 {
        app.update_window(w.into(), |_, win, cx| win.draw(cx).clear(cx))
            .expect("frame");
    }
    let body = app.update(|cx| view.read(cx).body_bounds()).origin;
    let move_to = |app: &mut HeadlessAppContext, x: f32, y: f32| {
        app.update_window(w.into(), |_, win, cx| {
            win.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: body + point(px(x), px(y)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
            win.draw(cx).clear(cx);
        })
        .expect("move")
    };
    let before = root_renders.get();
    // Each clip's gain handle: enter it, then wobble inside it.
    let px_per_s = app.update(|cx| {
        let a = view.read(cx).axis();
        (a.x(1.) - a.x(0.)) as f32
    });
    let mut wobble = Vec::new();
    for row in 0..10 {
        for clip in 0..10 {
            let x = (clip as f32 * 2. + 0.75) * px_per_s;
            let y = row as f32 * 36. + 5.;
            move_to(&mut app, x, y);
            let hovered = app.update(|cx| view.read(cx).hovered_zone());
            assert_eq!(
                hovered.map(|(_, z)| z.kind),
                Some(3),
                "row {row} clip {clip}"
            );
            let ((), c) = count_allocations(|| move_to(&mut app, x + 1., y)).expect("scope");
            wobble.push(c.allocations);
        }
    }
    assert_eq!(root_renders.get(), before, "no ancestor rendered");
    let max = wobble.iter().max().copied().unwrap_or(0);
    println!("zone hover: moves within a zone allocate at most {max}");
    assert_eq!(max, 0, "a move within a zone allocates nothing");
}

/// Under `OverlapPolicy::Allow`, a 300-clip group dragged over 300 others: each pointer
/// move plans the landing and the 300 overlaps into reused buffers, allocating nothing
/// beyond a plain notify, and renders no ancestor.
#[test]
fn an_overlapping_300_clip_group_drag_allocates_nothing_per_move() {
    use guiraffe_timeline::{
        OverlapPolicy,
        tracks_model::{ClipRef, SetSelectionMany},
    };
    let mut app = app();
    let renders = RenderCounter::default();
    let counter = renders.clone();
    let mut handle = None;
    let w = app
        .open_window(size(px(1200.), px(800.)), |_, cx| {
            guiraffe_timeline::init(cx);
            // 40 rows of 15 clips at 0, 2, 4, ... s; the top 20 rows' 300 clips are selected.
            let rows = (0..40)
                .map(|t| {
                    let mut track = Track::default();
                    for k in 0..15 {
                        track.insert(k as f64 * 2., 1.);
                    }
                    TrackRow::new(t as u64, format!("Track {t}"), track).with_height(10.)
                })
                .collect();
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            let all: std::sync::Arc<[ClipRef]> = (0..20u64)
                .flat_map(|t| (1..=15).map(move |c| ClipRef::new(t, c)))
                .collect();
            store.dispatch_now(SetSelectionMany(all), cx);
            let view = TracksView::with_store(store, TimeFormat::Seconds, 40., cx);
            view.update(cx, |v, cx| {
                v.set_cross_track_drag(true, cx);
                v.set_overlap_policy(OverlapPolicy::Allow, cx);
            });
            handle = Some(view.clone());
            cx.new(|_| TracksRoot {
                view,
                renders: counter,
            })
        })
        .expect("window");
    let view = handle.expect("view");
    for _ in 0..3 {
        app.update_window(w.into(), |_, win, cx| win.draw(cx).clear(cx))
            .expect("frame");
    }
    let before = renders.get();
    let x = |v: &TracksView, t: f64| v.axis().x(t);
    app.update_window(w.into(), |_, _, cx| {
        view.update(cx, |v, cx| {
            let at = x(v, 0.5);
            v.press(0, at, cx)
        })
    })
    .expect("press");
    // 20 rows down, 0.5 s or 0.25 s later: every clip lands over another.
    let down = app.update(|cx| view.read(cx).layout().start(20) as f32 + 1.);
    let step = |app: &mut HeadlessAppContext, k: u32| {
        app.update_window(w.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                let at = x(v, 0.5 + [0.5, 0.25][k as usize % 2]);
                v.drag_across(at, down, false, cx);
            })
        })
        .expect("step")
    };
    for k in 0..8 {
        step(&mut app, k);
    }
    let ((), idle) = count_allocations(|| {
        app.update_window(w.into(), |_, _, cx| view.update(cx, |_, cx| cx.notify()))
            .expect("idle")
    })
    .expect("scope");
    let ((), preview) = count_allocations(|| step(&mut app, 0)).expect("scope");
    let overlaps = app.update(|cx| view.read(cx).overlap_preview().len());
    assert_eq!(overlaps, 300, "every landing clip covers one clip");
    println!(
        "overlapping 300-clip drag step: {} allocations (idle notify {})",
        preview.allocations, idle.allocations
    );
    assert!(
        preview.allocations <= idle.allocations,
        "a drag step with 300 overlaps allocates nothing extra"
    );
    assert_eq!(renders.get(), before, "no ancestor rendered");
}
