//! `TracksView` on the 0.3 design: store-held heights, selection, playhead and view range;
//! user edits as bus actions; host writes without echo; a clip painter and header modes.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::gesture::{GestureStep, Modifiers};
use guiraffe_core::{
    GuiraffeTheme, PaintContext, Scheme, apply,
    protocol::{
        Action, ActionBus, ActionCall, ActionError, ControlId, Interceptor, Outcome, Source,
    },
};
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, Entity, IntoElement, MouseButton, ParentElement, Pixels,
    Point, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_state::Store;
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{
    ClipContentHandler, ClipDrop, ClipPaint, ClipPainter, ClipPointer, DropFilter, Edge,
    HeaderMode, Track, TracksEvent, TracksView,
    tracks_model::{
        ClipEdit, ClipRef, Follow, SetFollow, SetPlayhead, SetSelection, SetSelectionMany,
        SetTracks, SetView, TrackId, TrackRow, TrackUpdate, TracksAction, TracksModel, ViewRange,
        tracks_store,
    },
    tracks_view::RULER_H,
};

fn track(clips: &[(f64, f64)]) -> Track {
    let mut t = Track::default();
    for &(s, l) in clips {
        t.insert(s, l);
    }
    t
}

/// Rows of 40, 120, 30, 80, ... px; every row has clips at 1..3 and 5..6 s.
fn model(rows: usize) -> TracksModel {
    let heights = [40.0, 120.0, 30.0, 80.0];
    TracksModel::new(
        (0..rows)
            .map(|i| {
                TrackRow::new(
                    100 + i as u64,
                    format!("T{i}"),
                    track(&[(1.0, 2.0), (5.0, 1.0)]),
                )
                .with_height(heights[i % heights.len()])
            })
            .collect(),
    )
}

struct Root(Entity<TracksView>, Rc<std::cell::Cell<usize>>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.set(self.1.get() + 1);
        div().size_full().child(TracksView::cached_view(&self.0))
    }
}

/// Everything the bus saw: actions with their source, and outcomes.
#[derive(Default)]
struct Log {
    actions: RefCell<Vec<(Source, Action)>>,
    outcomes: RefCell<Vec<Outcome>>,
    groups: RefCell<usize>,
}
struct Recorder(Rc<Log>);
impl Interceptor for Recorder {
    fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
        self.0
            .actions
            .borrow_mut()
            .push((call.source(), call.action().clone()));
        Ok(())
    }
    fn after(&self, _: &ActionCall<'_>, result: &Result<Outcome, ActionError>, _: &App) {
        if let Ok(outcome) = result {
            self.0.outcomes.borrow_mut().push(outcome.clone());
        }
    }
    fn begin_group(&self, _: &guiraffe_core::protocol::Group<'_>, _: &App) {
        *self.0.groups.borrow_mut() += 1;
    }
}

struct Mounted<'a> {
    renders: Rc<std::cell::Cell<usize>>,
    view: Entity<TracksView>,
    store: Store<TracksModel>,
    id: Option<ControlId>,
    log: Rc<Log>,
    events: Rc<RefCell<Vec<TracksEvent>>>,
    vcx: &'a mut VisualTestContext,
}

impl Mounted<'_> {
    fn body(&mut self) -> Bounds<Pixels> {
        self.vcx.debug_bounds("tracks-body").expect("tracks body")
    }
    /// Window point at time `t` and content y `y` (before scrolling).
    fn at(&mut self, t: f64, y: f32) -> Point<Pixels> {
        let body = self.body();
        let (x, scroll) = self.vcx.update(|_, cx| {
            let v = self.view.read(cx);
            (v.axis().x(t), v.scroll_y())
        });
        body.origin + point(px(x as f32), px(y - scroll))
    }
    fn model(&mut self) -> TracksModel {
        self.vcx
            .update(|_, cx| self.store.state(cx).as_ref().clone())
    }
    fn drag(&mut self, a: Point<Pixels>, b: Point<Pixels>) {
        self.vcx
            .simulate_mouse_down(a, MouseButton::Left, Default::default());
        self.vcx
            .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
        self.vcx
            .simulate_mouse_up(b, MouseButton::Left, Default::default());
        self.vcx.run_until_parked();
    }
    fn click(&mut self, p: Point<Pixels>) {
        self.vcx.simulate_click(p, Default::default());
        self.vcx.run_until_parked();
    }
    fn wheel(&mut self, dy: f32) {
        let body = self.body();
        self.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
            position: body.center(),
            delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.0), px(dy))),
            ..Default::default()
        });
        self.vcx.run_until_parked();
    }
}

fn mount(cx: &mut TestAppContext, rows: usize, registered: bool) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        guiraffe_core::apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let log = Rc::new(Log::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let renders = Rc::new(std::cell::Cell::new(0));
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = tracks_store(model(rows), 50, cx);
        let view = TracksView::with_store(store.clone(), TimeFormat::Seconds, 10.0, cx);
        view.update(cx, |v, cx| v.set_resizable_tracks(true, cx));
        let id = registered.then(|| TracksView::register(&view, "arrange", window, cx));
        ActionBus::add_interceptor_in(Rc::new(Recorder(log.clone())), window, cx);
        let ev = events.clone();
        cx.subscribe(&view, move |_, _, e: &TracksEvent, _| {
            ev.borrow_mut().push(e.clone())
        })
        .detach();
        parts = Some((view.clone(), store, id));
        Root(view, renders.clone())
    });
    vcx.simulate_resize(size(px(1140.), px(260.)));
    vcx.run_until_parked();
    let (view, store, id) = parts.expect("mounted");
    Mounted {
        renders,
        view,
        store,
        id,
        log,
        events,
        vcx,
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn mixed_heights_lay_out_hit_test_and_scroll(cx: &mut TestAppContext) {
    let mut m = mount(cx, 8, true);
    // Content tops: 0, 40, 160, 190, 270, 310, 430, 460 (total 540; the body is ~236 tall).
    let tops = m.vcx.update(|_, cx| {
        let l = m.view.read(cx).layout().clone();
        (0..8).map(|i| l.start(i)).collect::<Vec<_>>()
    });
    assert_eq!(tops, [0.0, 40.0, 160.0, 190.0, 270.0, 310.0, 430.0, 460.0]);
    // Row 1 is 120 px tall: its lower part still hits row 1.
    let p = m.at(2.0, 150.0);
    m.click(p);
    assert_eq!(m.model().selection, Some(ClipRef::new(101, 1)));
    // Scroll down; content y 175 is row 2 at any scroll.
    m.wheel(-100.0);
    let scroll = m.vcx.update(|_, cx| m.view.read(cx).scroll_y());
    assert!(scroll > 0.0, "the rows overflow, so the wheel scrolls them");
    let p = m.at(2.0, 175.0);
    m.click(p);
    assert_eq!(m.model().selection, Some(ClipRef::new(102, 1)));
    // Resize row 3 by its bottom edge (content y 270) while scrolled.
    let (a, b) = (m.at(4.0, 270.0), m.at(4.0, 300.0));
    m.drag(a, b);
    assert_eq!(m.model().row(3).map(|r| r.height), Some(110.0));
    let p = m.at(2.0, 290.0);
    m.click(p);
    assert_eq!(
        m.model().selection,
        Some(ClipRef::new(103, 1)),
        "content y 290 is now inside the taller row 3"
    );
    let p = m.at(2.0, 305.0);
    m.click(p);
    assert_eq!(m.model().selection, Some(ClipRef::new(104, 1)));
    // The scroll is clamped to the new content height.
    m.wheel(-10_000.0);
    let (scroll, total) = m.vcx.update(|_, cx| {
        let v = m.view.read(cx);
        (v.scroll_y(), v.layout().total() as f32)
    });
    let height = f32::from(m.body().size.height);
    assert_eq!(scroll, total - height);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn row_scroll_padding_extends_the_bar_without_adding_rows(cx: &mut TestAppContext) {
    let mut m = mount(cx, 8, true);
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            assert_eq!(v.row_scroll_padding(), 0.0);
            v.set_row_scrollbar(true, cx);
            v.set_row_scroll_padding(80.0, cx);
        });
    });
    m.vcx.run_until_parked();
    let body = m.body();
    let bar = m.vcx.debug_bounds("tracks-row-scrollbar").expect("row bar");
    m.drag(
        point(bar.center().x, bar.top() + px(20.0)),
        point(bar.center().x, bar.bottom()),
    );
    let gap = point(body.center().x, body.bottom() - px(40.0));
    m.vcx.update(|_, cx| {
        let v = m.view.read(cx);
        assert_eq!(v.layout().total(), 540.0);
        assert_eq!(v.scroll_y(), 620.0 - f32::from(body.size.height));
        assert_eq!(
            v.row_bounds(7).map(|r| r.bottom()),
            Some(body.bottom() - px(80.0))
        );
        assert!(v.hit_test(gap, cx).is_none());
    });
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_row_scroll_padding(f32::NAN, cx);
            assert_eq!(v.row_scroll_padding(), 0.0);
            assert_eq!(v.scroll_y(), 540.0 - f32::from(body.size.height));
        });
    });
    assert!(m.log.actions.borrow().is_empty());
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn row_padding_alone_can_make_the_wheel_scroll(cx: &mut TestAppContext) {
    let mut m = mount(cx, 3, true);
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, cx| v.set_row_scroll_padding(100.0, cx));
    });
    m.vcx.run_until_parked();
    let height = f32::from(m.body().size.height);
    assert!((190.0..290.0).contains(&height));
    m.wheel(-10_000.);
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            assert_eq!(v.scroll_y(), 290.0 - height);
            v.set_row_scroll_padding(-1.0, cx);
            assert_eq!(v.scroll_y(), 0.0);
            v.set_scroll_y(1000.0, cx);
            assert_eq!(v.scroll_y(), 0.0);
        });
    });
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_resize_drag_is_one_bus_batch_and_one_undo_step(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let original = m.vcx.update(|_, cx| m.view.read(cx).layout().version());
    let a = m.at(4.0, 40.0);
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    for dy in [10.0, 20.0, 35.0] {
        let p = m.at(4.0, 40.0 + dy);
        m.vcx
            .simulate_mouse_move(p, Some(MouseButton::Left), Default::default());
        m.vcx.run_until_parked();
    }
    assert_eq!(
        m.model().row(0).map(|r| r.height),
        Some(40.0),
        "a preview until release"
    );
    assert_ne!(
        original,
        m.vcx.update(|_, cx| m.view.read(cx).layout().version())
    );
    let b = m.at(4.0, 75.0);
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(m.model().row(0).map(|r| r.height), Some(75.0));
    assert_eq!(*m.log.groups.borrow(), 1, "committed as one dispatch_batch");
    let actions: Vec<_> = m
        .log
        .actions
        .borrow()
        .iter()
        .map(|(s, a)| (*s, a.name.clone()))
        .collect();
    assert_eq!(actions, [(Source::Pointer, "resize_track".into())]);
    assert_eq!(
        *m.events.borrow(),
        [TracksEvent::TrackResized {
            track: TrackId(100),
            height: 75.0
        }]
    );
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();
    assert_eq!(
        m.model().row(0).map(|r| r.height),
        Some(40.0),
        "one undo step"
    );
}

/// Each user action, through the pointer, and the same action through the bus.
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn pointer_and_bus_paths_are_identical(cx: &mut TestAppContext) {
    let clip = ClipRef::new(100, 1);
    let mut pointer = mount(cx, 3, true);
    // Select by click, move by body drag, trim the end past the content, resize, seek.
    let p = pointer.at(2.0, 20.0);
    pointer.click(p);
    let (a, b) = (pointer.at(2.0, 20.0), pointer.at(2.5, 20.0));
    pointer.drag(a, b);
    let (a, b) = (pointer.at(3.5, 20.0), pointer.at(4.5, 20.0));
    pointer.drag(a, b); // the clip now ends at 3.5; drag its end edge to 4.5
    let (a, b) = (pointer.at(4.0, 40.0), pointer.at(4.0, 90.0));
    pointer.drag(a, b);
    let ruler = pointer.body().origin - point(px(0.0), px(RULER_H / 2.0));
    let x = pointer
        .vcx
        .update(|_, cx| pointer.view.read(cx).axis().x(4.2));
    pointer.click(ruler + point(px(x as f32), px(0.0)));
    let after_pointer = pointer.model();
    let sent: Vec<_> = pointer
        .log
        .actions
        .borrow()
        .iter()
        .map(|(s, a)| (*s, a.clone()))
        .collect();
    assert!(sent.iter().all(|(s, _)| *s == Source::Pointer));
    let names: Vec<_> = sent.iter().map(|(_, a)| a.name.to_string()).collect();
    assert_eq!(
        names,
        ["select", "move_clip", "trim_clip", "resize_track", "seek"]
    );
    let pointer_outcomes = pointer.log.outcomes.borrow().clone();
    let pointer_events = pointer.events.borrow().clone();
    assert!(matches!(
        pointer_events[2],
        TracksEvent::ClipChanged {
            edit: ClipEdit::Trim(Edge::End),
            ..
        }
    ));
    assert_eq!(
        after_pointer.clip(clip).map(|c| c.end()),
        Some(4.5),
        "the end trims past the content"
    );

    // A second window replays the same erased actions from a script.
    let mut bus = mount(cx, 3, true);
    let id = bus.id.expect("registered");
    bus.vcx.update(|window, cx| {
        for (_, action) in &sent {
            assert!(ActionBus::dispatch_in(id, action, Source::Script, window, cx).is_ok());
        }
    });
    bus.vcx.run_until_parked();
    assert_eq!(bus.model().rows(), after_pointer.rows());
    assert_eq!(bus.model().selection, after_pointer.selection);
    assert_eq!(bus.model().playhead(), after_pointer.playhead());
    assert_eq!(*bus.log.outcomes.borrow(), pointer_outcomes);
    let mut expected = pointer_events;
    let TracksEvent::SelectionChanged { source, .. } = &mut expected[0] else {
        panic!("first click should select a clip");
    };
    assert_eq!(*source, Source::Pointer);
    *source = Source::Script;
    assert_eq!(*bus.events.borrow(), expected);
}

/// With a minimum time, a wheel pan past it reads the minimum straight away, before the
/// next frame renders (#147).
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_wheel_pan_is_clamped_to_the_minimum_time_before_the_next_frame(cx: &mut TestAppContext) {
    let mut m = mount(cx, 2, false);
    let body = m.body();
    let mut starts = Vec::new();
    for dx in [400.0, -400.0] {
        let store = m.store.clone();
        let view = m.view.clone();
        m.vcx.update(|_, cx| {
            store.dispatch_now(guiraffe_timeline::tracks_model::SetMinTime(Some(0.0)), cx);
            store.dispatch_now(
                SetView(ViewRange {
                    start: 0.0,
                    scale: 50.0,
                }),
                cx,
            );
        });
        m.vcx.run_until_parked();
        // Dispatch the wheel and read the axis in one update: no frame runs in between.
        let start = m.vcx.update(|window, cx| {
            window.dispatch_event(
                guiraffe_gpui::PlatformInput::Scroll(guiraffe_gpui::ScrollEvent {
                    position: body.center(),
                    delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(dx), px(0.0))),
                    ..Default::default()
                }),
                cx,
            );
            view.read(cx).axis().start
        });
        starts.push(start);
        m.vcx.run_until_parked();
    }
    assert!(
        starts.iter().all(|&start| start >= 0.0),
        "the axis never reads below the minimum: {starts:?}"
    );
    assert!(
        starts.contains(&0.0) && starts.iter().any(|&start| start > 0.0),
        "one pan goes past the minimum and stops at it, the other moves away: {starts:?}"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn unregistered_pointer_input_applies_the_same_actions(cx: &mut TestAppContext) {
    let mut m = mount(cx, 2, false);
    let p = m.at(2.0, 20.0);
    m.click(p);
    let (a, b) = (m.at(2.0, 20.0), m.at(2.5, 20.0));
    m.drag(a, b);
    assert!(
        m.log.actions.borrow().is_empty(),
        "nothing registered, nothing on the bus"
    );
    assert_eq!(
        m.model().clip(ClipRef::new(100, 1)).map(|c| c.start),
        Some(1.5)
    );
    assert_eq!(m.events.borrow().len(), 2);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn host_writes_never_echo_and_zoom_survives_track_updates(cx: &mut TestAppContext) {
    let mut m = mount(cx, 3, true);
    let view = ViewRange {
        start: 2.0,
        scale: 0.004,
    };
    m.vcx.update(|_, cx| {
        m.store.dispatch(SetView(view), cx);
        m.store.dispatch(SetPlayhead(3.0), cx);
        m.store
            .dispatch(SetSelection(Some(ClipRef::new(101, 2))), cx);
        m.store.dispatch(SetFollow(Follow::Page), cx);
    });
    m.vcx.run_until_parked();
    // Outside project change: new clips on track 2, everything else equal.
    let rows: Vec<_> = m
        .model()
        .rows()
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let t = if i == 2 {
                track(&[(4.0, 1.0)])
            } else {
                r.track.clone()
            };
            TrackUpdate::new(r.id, r.name.clone(), t)
        })
        .collect();
    let before = m.model();
    let version = m.vcx.update(|_, cx| m.view.read(cx).layout().version());
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(rows), cx));
    m.vcx.run_until_parked();
    let after = m.model();
    assert_eq!(
        version,
        m.vcx.update(|_, cx| m.view.read(cx).layout().version())
    );
    assert!(
        m.log.actions.borrow().is_empty(),
        "host writes are not actions"
    );
    assert!(
        m.events.borrow().is_empty(),
        "host writes emit no TracksEvent"
    );
    assert_eq!(after.view, Some(view), "zoom and scroll survive");
    assert_eq!(after.playhead(), 3.0);
    assert_eq!(after.selection, before.selection);
    assert!(
        std::sync::Arc::ptr_eq(&after.rows()[0], &before.rows()[0]),
        "unchanged rows kept"
    );
    assert_eq!(after.rows()[1].height, 120.0);
    let axis = m.vcx.update(|_, cx| *m.view.read(cx).axis());
    assert_eq!((axis.start, axis.scale), (2.0, 0.004));
    // Follow mode turns the page for a host playhead write, still without an echo.
    m.vcx.update(|_, cx| m.store.dispatch(SetPlayhead(9.0), cx));
    m.vcx.run_until_parked();
    assert_eq!(m.model().view.map(|v| v.start), Some(9.0));
    assert!(m.events.borrow().is_empty());
    // A user seek is an action with its source.
    let id = m.id.expect("registered");
    m.vcx.update(|window, cx| {
        ActionBus::dispatch_in(
            id,
            &TracksAction::Seek(1.0).to_action(),
            Source::Shortcut,
            window,
            cx,
        )
        .ok();
    });
    assert_eq!(m.log.actions.borrow()[0].0, Source::Shortcut);
    assert_eq!(*m.events.borrow(), [TracksEvent::Seek(1.0)]);
}

/// Paints one bar per clip and counts calls.
struct Bars(Rc<RefCell<Vec<(usize, u32, bool)>>>);
impl ClipPainter for Bars {
    fn paint(&self, clip: &ClipPaint<'_>, p: &mut PaintContext<'_>) {
        self.0
            .borrow_mut()
            .push((clip.track, clip.clip.id, clip.selected));
        let b = clip.bounds;
        let dx = (clip.axis.x(clip.clip.start + 0.25) - clip.axis.x(clip.clip.start)) as f32;
        p.paint_quad(guiraffe_gpui::fill(
            Bounds::new(
                point(b.origin.x + px(dx), b.origin.y + px(4.)),
                size(px(6.), (b.size.height - px(8.)).max(px(1.))),
            ),
            guiraffe_gpui::rgb(0x22_88_cc),
        ));
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_painter_runs_for_visible_clips_only(cx: &mut TestAppContext) {
    let m = mount(cx, 8, true);
    let calls = Rc::new(RefCell::new(Vec::new()));
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.select_many([ClipRef::new(100, 1), ClipRef::new(101, 2)], cx);
            v.set_clip_painter(Some(Rc::new(Bars(calls.clone()))), cx)
        })
    });
    m.vcx.run_until_parked();
    let painted: std::collections::BTreeSet<_> = calls.borrow().iter().map(|c| c.0).collect();
    let visible = m.vcx.update(|_, cx| {
        let v = m.view.read(cx);
        let h = 236.0;
        v.layout().range_in(f64::from(v.scroll_y()), h, 0)
    });
    let marked: std::collections::BTreeSet<_> = calls
        .borrow()
        .iter()
        .filter(|c| c.2)
        .map(|c| (c.0, c.1))
        .collect();
    assert_eq!(marked, [(0, 1), (1, 2)].into());
    assert!(!painted.is_empty());
    assert!(
        painted.iter().all(|row| visible.contains(row)),
        "{painted:?} vs {visible:?}"
    );
    assert!(
        !painted.contains(&7),
        "the last row is scrolled out of view"
    );
}

#[test]
fn tracks_selection_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let render = |clips: Vec<ClipRef>| {
            let mut s = Snapshotter::new()
                .unwrap_or_else(|e| panic!("{e}"))
                .with_setup(guiraffe_components::init);
            s.render(size(px(640.), px(240.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let model = TracksModel::new(vec![
                    TrackRow::new(1, "Drums", track(&[(0.5, 2.0), (3.0, 1.5)])),
                    TrackRow::new(2, "Keys", track(&[(1.0, 4.0)])).with_height(90.0),
                    TrackRow::new(3, "Bass", track(&[(0.0, 1.5), (2.0, 2.0)])).with_height(30.0),
                ]);
                let store = tracks_store(model, 10, cx);
                store.dispatch_now(
                    guiraffe_timeline::tracks_model::SetSelectionMany(clips.into()),
                    cx,
                );
                store.dispatch_now(SetPlayhead(2.25), cx);
                let view = TracksView::with_store(store, TimeFormat::Seconds, 6.0, cx);
                view.update(cx, |v, cx| {
                    v.set_clip_painter(Some(Rc::new(Bars(Rc::default()))), cx);
                    v.set_header(
                        HeaderMode::Custom(
                            90.0,
                            Rc::new(|row, _, _| {
                                div()
                                    .size_full()
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .when(row.selected, |d| {
                                        d.font_weight(guiraffe_gpui::FontWeight::BOLD)
                                    })
                                    .child(row.row.name.clone())
                                    .into_any_element()
                            }),
                        ),
                        cx,
                    );
                });
                cx.new(|_| Root(view, Default::default()))
            })
            .unwrap_or_else(|e| panic!("{e:#}"))
        };
        let keys = ClipRef::new(2, 1);
        let drums = ClipRef::new(1, 2);
        let img = render(vec![keys]);
        let both = render(vec![keys, drums]);
        let other = render(vec![drums]);
        let empty = render(vec![]);
        // Selections occupy disjoint rows. Every changed pixel from either solo
        // selection must appear in the combined render, including its row header.
        assert!(img != empty && other != empty);
        for (((base, first), second), combined) in empty
            .pixels()
            .zip(img.pixels())
            .zip(other.pixels())
            .zip(both.pixels())
        {
            assert_eq!(combined, if second != base { second } else { first });
        }
        let name = if scheme == Scheme::Light {
            "tracks-selection/light"
        } else {
            "tracks-selection/dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn header_modes_size_the_column(cx: &mut TestAppContext) {
    let mut m = mount(cx, 2, false);
    assert_eq!(
        m.body().origin.x,
        px(guiraffe_timeline::tracks_view::HEADER_W)
    );
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, cx| v.set_header(HeaderMode::Hidden, cx))
    });
    m.vcx.run_until_parked();
    assert_eq!(
        m.body().origin.x,
        px(0.0),
        "hidden: the body starts at the left edge"
    );
    let custom = HeaderMode::Custom(60.0, Rc::new(|_, _, _| div().into_any_element()));
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_header(custom, cx)));
    m.vcx.run_until_parked();
    assert_eq!(m.body().origin.x, px(60.0));
}

/// Insert, remove and reorder tracks in the middle with host writes: heights, selection
/// and the rendered layout stay with each track's key, and nothing echoes.
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn track_inserts_removes_and_moves_keep_state_with_the_key(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true); // keys 100..=103, heights 40, 120, 30, 80
    let selected = ClipRef::new(102, 1);
    m.vcx
        .update(|_, cx| m.store.dispatch(SetSelection(Some(selected)), cx));
    m.vcx.run_until_parked();
    let rows = |m: &mut Mounted<'_>| -> Vec<TrackUpdate> {
        m.model()
            .rows()
            .iter()
            .map(|r| TrackUpdate::new(r.id, r.name.clone(), r.track.clone()))
            .collect()
    };
    let check =
        |m: &mut Mounted<'_>, keys: &[u64], heights: &[f32], selected_row: Option<usize>| {
            let model = m.model();
            let got: Vec<u64> = model.rows().iter().map(|r| r.id.0).collect();
            assert_eq!(got, keys);
            let got: Vec<f32> = model.rows().iter().map(|r| r.height).collect();
            assert_eq!(got, heights);
            let layout: Vec<f32> = m.vcx.update(|_, cx| {
                let l = m.view.read(cx).layout().clone();
                (0..l.len()).map(|i| l.size(i)).collect()
            });
            assert_eq!(layout, heights, "the rendered rows follow the keys");
            assert_eq!(model.selected_index().map(|s| s.0), selected_row);
            assert_eq!(
                m.vcx
                    .update(|_, cx| m.view.read(cx).selected(cx))
                    .map(|s| s.0),
                selected_row
            );
        };

    // Insert above the selection.
    let mut next = rows(&mut m);
    next.insert(1, TrackUpdate::new(150, "Inserted", track(&[(0.0, 9.0)])));
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(next), cx));
    m.vcx.run_until_parked();
    check(
        &mut m,
        &[100, 150, 101, 102, 103],
        &[40.0, 40.0, 120.0, 30.0, 80.0],
        Some(3),
    );
    assert_eq!(m.model().selection, Some(selected));

    // Remove a track above the selection.
    let mut next = rows(&mut m);
    next.retain(|u| u.id != TrackId(101));
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(next), cx));
    m.vcx.run_until_parked();
    check(
        &mut m,
        &[100, 150, 102, 103],
        &[40.0, 40.0, 30.0, 80.0],
        Some(2),
    );

    // Move the selected track to the top.
    let mut next = rows(&mut m);
    let moved = next.remove(2);
    next.insert(0, moved);
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(next), cx));
    m.vcx.run_until_parked();
    check(
        &mut m,
        &[102, 100, 150, 103],
        &[30.0, 40.0, 40.0, 80.0],
        Some(0),
    );

    // A click on the moved row still hits the selected track's clips by key.
    let p = m.at(2.0, 15.0);
    m.click(p);
    assert_eq!(m.model().selection, Some(selected), "same clip, no change");
    let p = m.at(2.0, 50.0);
    m.click(p);
    assert_eq!(m.model().selection, Some(ClipRef::new(100, 1)));
    assert_eq!(
        *m.events.borrow(),
        [TracksEvent::SelectionChanged {
            selected: Some(ClipRef::new(100, 1)),
            clips: [ClipRef::new(100, 1)].into(),
            source: Source::Pointer,
        }],
        "only the user's click emitted; the three host writes did not"
    );
    let names: Vec<_> = m
        .log
        .actions
        .borrow()
        .iter()
        .map(|(_, a)| a.name.to_string())
        .collect();
    assert_eq!(names, ["select"]);
}

/// A lock belongs to its clip's key, so it follows the track when tracks move, and the row
/// that takes the old position stays editable.
#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn clip_locks_follow_the_track_key(cx: &mut TestAppContext) {
    let mut m = mount(cx, 3, true); // keys 100, 101, 102
    let locked = ClipRef::new(101, 1);
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_locked(locked, true, cx)));
    // Move the locked track to the bottom: 100, 102, 101.
    let mut next: Vec<_> = m
        .model()
        .rows()
        .iter()
        .map(|r| TrackUpdate::new(r.id, r.name.clone(), r.track.clone()))
        .collect();
    let moved = next.remove(1);
    next.push(moved);
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(next), cx));
    m.vcx.run_until_parked();
    let id = m.id.expect("registered");
    let (moved_at, kept) = m.vcx.update(|window, cx| {
        let view = m.view.read(cx);
        let x = view.axis().x(2.0);
        let grabs = (0..3)
            .map(|row| view.grab(row, x, cx).is_some())
            .collect::<Vec<_>>();
        let refused = ActionBus::dispatch_in(
            id,
            &TracksAction::MoveClip {
                clip: locked,
                start: 1.5,
            }
            .to_action(),
            Source::Script,
            window,
            cx,
        );
        (grabs, refused)
    });
    assert_eq!(
        moved_at,
        [true, true, false],
        "only the moved track's clip is locked"
    );
    assert_eq!(
        kept,
        Err(ActionError::Disabled),
        "the bus refuses the locked clip too"
    );
    assert!(m.vcx.update(|_, cx| m.view.read(cx).is_locked(locked)));
    // The track now at the old position (102) still moves.
    let free = ClipRef::new(102, 1);
    m.vcx.update(|window, cx| {
        assert!(
            ActionBus::dispatch_in(
                id,
                &TracksAction::MoveClip {
                    clip: free,
                    start: 1.5
                }
                .to_action(),
                Source::Script,
                window,
                cx,
            )
            .is_ok()
        );
    });
    assert_eq!(m.model().clip(free).map(|c| c.start), Some(1.5));
}

#[guiraffe_gpui::test]
fn context_menu_selects_clip_and_reports_window_position(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let at = ClipRef::new(
        101,
        m.model().row(1).expect("second row").track.clips()[0].id,
    );
    let pointer = m.at(1.75, 92.);
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_focusable(Some(true), cx)));
    m.vcx
        .simulate_mouse_down(pointer, MouseButton::Right, Default::default());
    m.vcx
        .simulate_mouse_up(pointer, MouseButton::Right, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(m.model().selection, Some(at));
    assert_eq!(
        *m.events.borrow(),
        [
            TracksEvent::SelectionChanged {
                selected: Some(at),
                clips: [at].into(),
                source: Source::Pointer
            },
            TracksEvent::ContextMenu {
                track: at.track,
                clip: at.clip,
                position: pointer,
                source: Source::Pointer
            },
        ]
    );
    let center = m.at(2., 100.);
    for key in ["menu", "shift-f10"] {
        m.events.borrow_mut().clear();
        m.vcx.simulate_keystrokes(key);
        assert_eq!(
            *m.events.borrow(),
            [TracksEvent::ContextMenu {
                track: at.track,
                clip: at.clip,
                position: center,
                source: Source::Keyboard,
            }]
        );
    }
    m.events.borrow_mut().clear();
    for empty in [m.at(4., 92.), m.at(1.75, 41.)] {
        m.vcx
            .simulate_mouse_down(empty, MouseButton::Right, Default::default());
        m.vcx
            .simulate_mouse_up(empty, MouseButton::Right, Default::default());
    }
    m.vcx.run_until_parked();
    assert!(m.events.borrow().is_empty());
    assert_eq!(m.model().selection, Some(at));
}

#[guiraffe_gpui::test]
fn multi_selection_follows_pointer_marquee_host_and_context_menu(cx: &mut TestAppContext) {
    for registered in [false, true] {
        let mut m = mount(cx, 4, registered);
        let a = ClipRef::new(100, 1);
        let b = ClipRef::new(101, 1);
        let first = m.at(2., 15.);
        let second = m.at(2., 75.);
        m.click(first);
        let shift = guiraffe_gpui::Modifiers {
            shift: true,
            ..Default::default()
        };
        m.vcx.simulate_click(second, shift);
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [b, a]);
        m.vcx
            .simulate_mouse_down(first, MouseButton::Right, Default::default());
        m.vcx
            .simulate_mouse_up(first, MouseButton::Right, Default::default());
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [b, a]);
        assert!(
            matches!(m.events.borrow().last(), Some(TracksEvent::ContextMenu {track,clip:1,..}) if *track==a.track)
        );
        m.vcx.simulate_click(
            first,
            guiraffe_gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [b]);
        let before = m.events.borrow().len();
        m.vcx.update(|_, cx| {
            m.view
                .update(cx, |v, cx| v.select_many([a, a, ClipRef::new(999, 1)], cx))
        });
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [a]);
        assert_eq!(m.events.borrow().len(), before);
        let start = m.at(4., 125.);
        let end = m.at(1.5, 15.);
        m.drag(start, end);
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [a, b]);
        assert!(
            matches!(m.events.borrow().last(), Some(TracksEvent::SelectionChanged { clips,source:Source::Pointer,.. }) if clips.as_ref()==[a,b])
        );
        let third = m.at(5.5, 15.);
        m.vcx
            .simulate_mouse_down(third, MouseButton::Right, Default::default());
        m.vcx
            .simulate_mouse_up(third, MouseButton::Right, Default::default());
        assert_eq!(
            m.model().selected_clips().collect::<Vec<_>>(),
            [ClipRef::new(100, 2)]
        );
        if let Some(id) = m.id {
            m.vcx
                .update(|window, cx| {
                    ActionBus::dispatch_in(
                        id,
                        &TracksAction::SelectMany([b, a].into()).to_action(),
                        Source::Script,
                        window,
                        cx,
                    )
                })
                .expect("bus selection");
            assert!(
                matches!(m.events.borrow().last(), Some(TracksEvent::SelectionChanged {source:Source::Script,clips,..}) if clips.as_ref()==[b,a])
            );
        }
        m.click(first);
        assert_eq!(m.model().selected_clips().collect::<Vec<_>>(), [a]);
    }
}

/// Records what a clip content handler is offered; consumes when `consume` is set.
#[derive(Default)]
struct Notes {
    consume: std::cell::Cell<bool>,
    calls: RefCell<Vec<(&'static str, ClipRef, Point<Pixels>)>>,
}
struct NoteEditor(Rc<Notes>);
impl ClipContentHandler for NoteEditor {
    fn step(&self, at: &ClipPointer, step: &GestureStep<()>, _: &mut Window, _: &mut App) -> bool {
        let kind = match step {
            GestureStep::Press(_) => "down",
            GestureStep::Begin(_) | GestureStep::Update(_) => "move",
            GestureStep::End(_) | GestureStep::Click(_) => "up",
            GestureStep::Cancel(_) => "cancel",
            GestureStep::PressCancel(_) => "press-cancel",
            GestureStep::None => "none",
        };
        // The step carries the same clip-local position as the pointer.
        assert_eq!(step.position(), Some(at.local));
        self.0.calls.borrow_mut().push((kind, at.clip, at.local));
        self.0.consume.get()
    }
    fn hover(&self, at: &ClipPointer, _: Modifiers, _: &mut Window, _: &mut App) -> bool {
        self.0.calls.borrow_mut().push(("move", at.clip, at.local));
        self.0.consume.get()
    }
}

fn with_editor(m: &mut Mounted<'_>, consume: bool) -> Rc<Notes> {
    let notes = Rc::new(Notes::default());
    notes.consume.set(consume);
    let handler: Rc<dyn ClipContentHandler> = Rc::new(NoteEditor(notes.clone()));
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, cx| v.set_clip_content_handler(Some(handler), cx))
    });
    m.vcx.run_until_parked();
    notes
}

fn kinds(notes: &Notes) -> Vec<&'static str> {
    notes.calls.borrow().iter().map(|c| c.0).collect()
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_consumed_press_never_moves_the_clip_and_the_handler_keeps_the_gesture(
    cx: &mut TestAppContext,
) {
    let mut m = mount(cx, 4, true);
    let notes = with_editor(&mut m, true);
    let clip = ClipRef::new(100, 1);
    // Down inside clip 1..3 s on row 0, then across the gap to 4 s, then release there.
    let (a, b) = (m.at(2.0, 20.0), m.at(4.0, 20.0));
    m.drag(a, b);
    assert_eq!(kinds(&notes), ["down", "move", "up"]);
    let calls = notes.calls.borrow().clone();
    assert!(calls.iter().all(|c| c.1 == clip), "{calls:?}");
    let px_per_s = m.vcx.update(|_, cx| {
        let axis = *m.view.read(cx).axis();
        (axis.x(1.0) - axis.x(0.0)) as f32
    });
    // Clip-local: one second in from the clip's start, 16 px below its inset top.
    assert!(
        (f32::from(calls[0].2.x) - px_per_s).abs() < 0.01,
        "{calls:?}"
    );
    assert_eq!(calls[0].2.y, px(16.0));
    assert!(
        f32::from(calls[2].2.x) > 2.0 * px_per_s,
        "the release is reported past the clip's end: {calls:?}"
    );
    let model = m.model();
    assert_eq!(model.row(0).map(|r| r.track.clips()[0].start), Some(1.0));
    assert_eq!(model.selection, None, "a consumed press selects nothing");
    assert!(m.log.actions.borrow().is_empty(), "no bus action at all");
    assert!(m.events.borrow().is_empty());
    assert_eq!(
        m.vcx.update(|_, cx| m.view.read(cx).content_captured()),
        None
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_refused_press_moves_the_clip_as_before(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let notes = with_editor(&mut m, false);
    let (a, b) = (m.at(2.0, 20.0), m.at(2.5, 20.0));
    m.drag(a, b);
    assert_eq!(
        kinds(&notes),
        ["down"],
        "the view's own drag is not offered to the handler"
    );
    let model = m.model();
    assert_eq!(model.row(0).map(|r| r.track.clips()[0].start), Some(1.5));
    assert_eq!(model.selection, Some(ClipRef::new(100, 1)));
    assert!(m.events.borrow().iter().any(|e| matches!(
        e,
        TracksEvent::ClipChanged {
            edit: ClipEdit::Move,
            ..
        }
    )));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn clip_edges_still_trim_with_a_handler_set(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let notes = with_editor(&mut m, true);
    // The start edge of clip 1..3 s.
    let (a, b) = (m.at(1.0, 20.0), m.at(1.5, 20.0));
    m.drag(a, b);
    assert!(kinds(&notes).is_empty(), "{:?}", notes.calls.borrow());
    let c = m.model().row(0).map(|r| r.track.clips()[0]);
    assert_eq!(c.map(|c| (c.start, c.end())), Some((1.5, 3.0)));
    // A row's bottom resize edge keeps priority too (row 0 ends at content y 40).
    let (a, b) = (m.at(4.0, 40.0), m.at(4.0, 60.0));
    m.drag(a, b);
    assert!(kinds(&notes).is_empty());
    assert_eq!(m.model().row(0).map(|r| r.height), Some(60.0));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn hover_and_right_press_are_offered_and_a_consumed_right_press_opens_no_menu(
    cx: &mut TestAppContext,
) {
    let mut m = mount(cx, 4, true);
    let notes = with_editor(&mut m, true);
    let inside = m.at(2.0, 20.0);
    m.vcx.simulate_mouse_move(inside, None, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(kinds(&notes), ["move"]);
    m.vcx
        .simulate_mouse_down(inside, MouseButton::Right, Default::default());
    m.vcx
        .simulate_mouse_up(inside, MouseButton::Right, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(kinds(&notes), ["move", "down"]);
    assert!(
        m.events.borrow().is_empty(),
        "no selection, no context menu"
    );
    // Removing the handler restores the view's own behaviour.
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, cx| v.set_clip_content_handler(None, cx))
    });
    m.vcx
        .simulate_mouse_down(inside, MouseButton::Right, Default::default());
    m.vcx
        .simulate_mouse_up(inside, MouseButton::Right, Default::default());
    m.vcx.run_until_parked();
    assert!(
        matches!(
            m.events.borrow().last(),
            Some(TracksEvent::ContextMenu { clip: 1, .. })
        ),
        "{:?}",
        m.events.borrow()
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn window_hit_tests_and_bounds_follow_rows_and_scroll(cx: &mut TestAppContext) {
    let mut m = mount(cx, 8, true);
    let body = m.body();
    let p = m.at(2.0, 60.0);
    let hit = m.vcx.update(|_, cx| m.view.read(cx).hit_test(p, cx));
    let hit = hit.expect("row 1");
    assert_eq!((hit.row, hit.track, hit.clip), (1, TrackId(101), Some(1)));
    assert!((hit.time - 2.0).abs() < 1e-6);
    assert!(matches!(
        hit.grab,
        Some((1, guiraffe_timeline::tracks_view::Grab::Move { .. }))
    ));
    // In the gap between clips: a row and a time, no clip.
    let gap = m.at(4.0, 60.0);
    let hit = m.vcx.update(|_, cx| m.view.read(cx).hit_test(gap, cx));
    assert_eq!(hit.map(|h| (h.row, h.clip)), Some((1, None)));
    // Above the body (the ruler) is not a row.
    let ruler = body.origin - point(px(0.), px(RULER_H / 2.0));
    assert_eq!(
        m.vcx.update(|_, cx| m.view.read(cx).hit_test(ruler, cx)),
        None
    );
    m.wheel(-100.0);
    let (scroll, row, clip, body_bounds) = m.vcx.update(|_, cx| {
        let v = m.view.read(cx);
        (
            v.scroll_y(),
            v.row_bounds(1),
            v.clip_bounds(ClipRef::new(101, 1), cx),
            v.body_bounds(),
        )
    });
    assert!(scroll > 0.0);
    assert_eq!(body_bounds, m.body());
    let row = row.expect("row 1");
    assert_eq!(row.origin.y, body.origin.y + px(40.0 - scroll));
    assert_eq!(row.size.height, px(120.0));
    let clip = clip.expect("clip");
    let inside = m.at(2.0, 60.0);
    assert!(clip.contains(&inside));
    assert_eq!(clip.size.height, px(112.0));
    assert_eq!(
        m.vcx.update(|_, cx| m.view.read(cx).row_bounds(8)),
        None,
        "no ninth row"
    );
}

fn drag_with(
    m: &mut Mounted<'_>,
    a: Point<Pixels>,
    b: Point<Pixels>,
    mods: guiraffe_gpui::Modifiers,
) {
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx.simulate_mouse_move(b, Some(MouseButton::Left), mods);
    m.vcx.simulate_mouse_up(b, MouseButton::Left, mods);
    m.vcx.run_until_parked();
}

fn starts(m: &mut Mounted<'_>, row: usize) -> Vec<(u32, f64)> {
    m.model()
        .row(row)
        .map(|r| r.track.clips().iter().map(|c| (c.id, c.start)).collect())
        .unwrap_or_default()
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn clips_drag_and_copy_across_tracks_as_one_action(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    // Show 0..10 s across the 1000 px body.
    let store = m.store.clone();
    m.vcx.update(|_, cx| {
        store.dispatch_now(
            SetView(ViewRange {
                start: 0.0,
                scale: 0.01,
            }),
            cx,
        )
    });
    m.vcx.run_until_parked();
    // Off by default: a vertical drag stays on the clip's own track.
    let (a, b) = (m.at(2.0, 20.0), m.at(8.0, 175.0));
    m.drag(a, b);
    assert_eq!(
        starts(&mut m, 0),
        [(1, 3.0), (2, 5.0)],
        "moved in time only, clamped by its neighbour: {:?} {:?}",
        m.events.borrow(),
        m.log.actions.borrow()
    );
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0)]);
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_cross_track_drag(true, cx)));
    // The host styles the ghost from the drop it sees: the target track's colour.
    let ghosts: Rc<RefCell<Vec<ClipDrop>>> = Default::default();
    let seen = ghosts.clone();
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_ghost_style(
                Some(Rc::new(move |drop: &ClipDrop, cx: &guiraffe_gpui::App| {
                    seen.borrow_mut().push(*drop);
                    Some(guiraffe_timeline::SelectionStyle::colored(
                        guiraffe_core::GuiraffeTheme::global(cx),
                        guiraffe_core::ColorName::Teal,
                    ))
                })),
                cx,
            )
        })
    });
    m.events.borrow_mut().clear();
    m.log.actions.borrow_mut().clear();
    let groups = *m.log.groups.borrow();

    // Clip 1 of row 0 (1..3 s, grabbed at 2 s) dropped on row 2 at 8 s: starts at 7 s there.
    let (a, b) = (m.at(2.0, 20.0), m.at(8.0, 175.0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    assert_eq!(
        m.vcx.update(|_, cx| single_transfer(m.view.read(cx))),
        Some((TrackId(102), 7.0, false)),
        "a preview until release"
    );
    assert_eq!(
        ghosts.borrow().last(),
        Some(&ClipDrop {
            clip: ClipRef::new(100, 1),
            track: TrackId(102),
            start: 7.0,
            copy: false,
        }),
        "the ghost style sees the drop under the pointer"
    );
    assert_eq!(starts(&mut m, 0), [(1, 1.0), (2, 5.0)]);
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(starts(&mut m, 0), [(2, 5.0)]);
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0), (3, 7.0)]);
    let to = ClipRef::new(102, 3);
    assert_eq!(m.model().selection, Some(to));
    let events = m.events.borrow().clone();
    assert!(
        events.iter().any(|e| matches!(
            e,
            TracksEvent::ClipsTransferred { clips, copy: false, source: Source::Pointer }
                if clips.len() == 1 && clips[0].from == ClipRef::new(100, 1) && clips[0].to == to
        )),
        "{events:?}"
    );
    assert!(matches!(
        events.last(),
        Some(TracksEvent::SelectionChanged { selected: Some(s), source: Source::Pointer, .. }) if *s == to
    ));
    let names: Vec<_> = m
        .log
        .actions
        .borrow()
        .iter()
        .map(|(source, a)| (*source, a.name.to_string()))
        .collect();
    assert_eq!(
        names.last(),
        Some(&(Source::Pointer, "transfer_clips".to_owned()))
    );
    assert_eq!(*m.log.groups.borrow(), groups + 1, "one batch on release");
    // One undo step puts it back.
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();
    assert_eq!(starts(&mut m, 0), [(1, 1.0), (2, 5.0)]);
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0)]);

    // Alt held during the drag copies: clip 2 of row 1 (5..6 s) onto row 3 at 8 s.
    let alt = guiraffe_gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    let (a, b) = (m.at(5.5, 60.0), m.at(8.5, 230.0));
    drag_with(&mut m, a, b, alt);
    assert_eq!(
        starts(&mut m, 1),
        [(1, 1.0), (2, 5.0)],
        "the original stays"
    );
    assert_eq!(starts(&mut m, 3), [(1, 1.0), (2, 5.0), (3, 8.0)]);
    assert!(m.events.borrow().iter().any(|e| matches!(
        e,
        TracksEvent::ClipsTransferred { copy: true, clips, .. } if clips[0].from == ClipRef::new(101, 2)
    )));

    // A drop that would overlap commits nothing.
    m.log.actions.borrow_mut().clear();
    let (a, b) = (m.at(2.0, 20.0), m.at(2.0, 175.0));
    m.drag(a, b);
    assert_eq!(starts(&mut m, 0), [(1, 1.0), (2, 5.0)]);
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0)]);
    assert!(
        m.log
            .actions
            .borrow()
            .iter()
            .all(|(_, a)| a.name.as_ref() != "transfer_clips")
    );
}

/// A one-clip transfer preview: its target track, start and copy flag.
fn single_transfer(v: &TracksView) -> Option<(TrackId, f64, bool)> {
    let preview = v.transfer_preview()?;
    let [target] = preview.targets else {
        return None;
    };
    Some((target.track, target.span.start, preview.copy))
}

fn show_ten_seconds(m: &mut Mounted<'_>) {
    let store = m.store.clone();
    m.vcx.update(|_, cx| {
        store.dispatch_now(
            SetView(ViewRange {
                start: 0.0,
                scale: 0.01,
            }),
            cx,
        )
    });
    m.vcx.run_until_parked();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_drop_filter_refuses_tracks_while_the_preview_follows_the_pointer(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    show_ten_seconds(&mut m);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    // Row 2 (track 102) is the wrong kind of track for every clip.
    let filter: DropFilter = Rc::new(move |drop: &ClipDrop, _: &guiraffe_gpui::App| {
        log.borrow_mut().push(*drop);
        drop.track != TrackId(102)
    });
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_cross_track_drag(true, cx);
            v.set_drop_filter(Some(filter), cx);
        })
    });
    m.log.actions.borrow_mut().clear();
    let preview = |m: &mut Mounted<'_>| {
        m.vcx.update(|_, cx| {
            let v = m.view.read(cx);
            (single_transfer(v), v.refused_drop())
        })
    };
    // Clip 1 of row 0 (1..3 s, grabbed at 2 s), carried down over rows 1, 2 and 3 at 8 s.
    let a = m.at(2.0, 20.0);
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    let version = m.vcx.update(|_, cx| m.view.read(cx).layout().version());
    let over_1 = m.at(8.0, 100.0);
    m.vcx
        .simulate_mouse_move(over_1, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    assert_eq!(
        m.vcx.update(|_, cx| m.view.read(cx).layout().version()),
        version
    );
    assert_eq!(preview(&mut m), (Some((TrackId(101), 7.0, false)), None));
    let baseline = m.renders.get();
    for x in [8.2, 8.4, 8.6] {
        let over = m.at(x, 100.);
        m.vcx
            .simulate_mouse_move(over, Some(MouseButton::Left), Default::default());
        m.vcx.run_until_parked();
        assert_eq!(
            m.vcx.update(|_, cx| m.view.read(cx).layout().version()),
            version
        );
        assert!(preview(&mut m).0.is_some());
    }
    assert_eq!(m.renders.get(), baseline);
    let over_2 = m.at(8.0, 175.0);
    m.vcx
        .simulate_mouse_move(over_2, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    let refused = ClipDrop {
        clip: ClipRef::new(100, 1),
        track: TrackId(102),
        start: 7.0,
        copy: false,
    };
    assert_eq!(
        preview(&mut m),
        (None, Some(refused)),
        "refused: no preview"
    );
    assert_eq!(seen.borrow().last(), Some(&refused));
    // Released on the refused track: nothing is committed.
    m.vcx
        .simulate_mouse_up(over_2, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(preview(&mut m), (None, None));
    assert_eq!(starts(&mut m, 0), [(1, 1.0), (2, 5.0)]);
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0)]);
    assert!(
        m.log
            .actions
            .borrow()
            .iter()
            .all(|(_, a)| a.name.as_ref() != "transfer_clips"),
        "{:?}",
        m.log.actions.borrow()
    );

    // The same drag carried on to row 3 drops there.
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(over_2, Some(MouseButton::Left), Default::default());
    let over_3 = m.at(8.0, 230.0);
    m.vcx
        .simulate_mouse_move(over_3, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    assert_eq!(preview(&mut m), (Some((TrackId(103), 7.0, false)), None));
    m.vcx
        .simulate_mouse_up(over_3, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(starts(&mut m, 0), [(2, 5.0)]);
    assert_eq!(starts(&mut m, 3), [(1, 1.0), (2, 5.0), (3, 7.0)]);
    assert!(m.events.borrow().iter().any(|e| matches!(
        e,
        TracksEvent::ClipsTransferred { clips, source: Source::Pointer, .. } if clips[0].to == ClipRef::new(103, 3)
    )));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_multi_track_selection_drags_across_tracks_as_one_edit(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    show_ten_seconds(&mut m);
    let set = [ClipRef::new(100, 2), ClipRef::new(101, 2)];
    let store = m.store.clone();
    m.vcx.update(|_, cx| {
        store.dispatch_now(SetSelectionMany(set.into()), cx);
        m.view.update(cx, |v, cx| v.set_cross_track_drag(true, cx));
    });
    m.vcx.run_until_parked();
    m.events.borrow_mut().clear();
    m.log.actions.borrow_mut().clear();
    let groups = *m.log.groups.borrow();
    let before = m.model();

    // Both 5..6 s clips, grabbed on row 0 at 5.5 s, dropped two rows down at 8.5 s.
    let (a, b) = (m.at(5.5, 20.0), m.at(8.5, 175.0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    let preview = m.vcx.update(|_, cx| {
        let v = m.view.read(cx);
        v.transfer_preview().map(|p| {
            p.targets
                .iter()
                .map(|t| (t.from, t.track, t.span.start))
                .collect::<Vec<_>>()
        })
    });
    assert_eq!(
        preview,
        Some(vec![
            (set[0], TrackId(102), 8.0),
            (set[1], TrackId(103), 8.0)
        ]),
        "a ghost per clip; the press kept the selection"
    );
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(starts(&mut m, 0), [(1, 1.0)]);
    assert_eq!(starts(&mut m, 1), [(1, 1.0)]);
    assert_eq!(starts(&mut m, 2), [(1, 1.0), (2, 5.0), (3, 8.0)]);
    assert_eq!(starts(&mut m, 3), [(1, 1.0), (2, 5.0), (3, 8.0)]);
    let transfers: Vec<_> = m
        .events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            TracksEvent::ClipsTransferred {
                clips, copy: false, ..
            } => Some(clips.iter().map(|c| (c.from, c.to)).collect::<Vec<_>>()),
            _ => None,
        })
        .collect();
    assert_eq!(
        transfers,
        [vec![
            (set[0], ClipRef::new(102, 3)),
            (set[1], ClipRef::new(103, 3))
        ]],
        "one event with every clip's source and target"
    );
    let model = m.model();
    assert_eq!(model.selection, Some(ClipRef::new(102, 3)));
    assert_eq!(model.selected_clips().count(), 2);
    assert_eq!(*m.log.groups.borrow(), groups + 1, "one batch on release");

    // One undo step puts every clip back.
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();
    assert!(m.model().same_rows(&before) || m.model().rows() == before.rows());

    // A drop where one clip would collide commits nothing: 3.5 s earlier, both clips land
    // on the 1..3 s clips of rows 2 and 3.
    m.vcx
        .update(|_, cx| store.dispatch_now(SetSelectionMany(set.into()), cx));
    m.log.actions.borrow_mut().clear();
    let (a, b) = (m.at(5.5, 20.0), m.at(2.0, 175.0));
    m.drag(a, b);
    assert_eq!(m.model().rows(), before.rows());
    assert!(
        m.log
            .actions
            .borrow()
            .iter()
            .all(|(_, a)| a.name.as_ref() != "transfer_clips")
    );

    // A click without a drag on a clip of the selection selects just that clip.
    m.vcx
        .update(|_, cx| store.dispatch_now(SetSelectionMany(set.into()), cx));
    let p = m.at(5.5, 60.0);
    m.click(p);
    let model = m.model();
    assert_eq!(model.selection, Some(set[1]));
    assert_eq!(model.selected_clips().count(), 1);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn host_snap_targets_beat_the_grid_and_snap_a_group_as_one(cx: &mut TestAppContext) {
    use guiraffe_geometry::snap::{Snap, SnapSource, SnapTargets};
    let mut m = mount(cx, 4, true);
    // 0..10 s over 1000 px: an 8 px reach is 0.08 s.
    show_ten_seconds(&mut m);
    let targets = |points: &[f64]| {
        let mut t = SnapTargets::new();
        points.iter().for_each(|p| t.push(*p));
        t
    };
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_cross_track_drag(true, cx);
            v.set_snap(Snap {
                targets: true,
                radius_px: 8.0,
                ..Snap::every(1.0)
            });
            v.set_snap_targets(targets(&[4.45, 7.43]));
        })
    });
    let shift = guiraffe_gpui::Modifiers {
        shift: true,
        ..Default::default()
    };
    // Clip 1 of row 0 (1..3 s) grabbed at 2 s and carried to 3.4 s: raw start 2.4 s.
    let move_to = |m: &mut Mounted<'_>, modifiers: guiraffe_gpui::Modifiers| {
        let (a, b) = (m.at(2.0, 20.0), m.at(3.4, 20.0));
        m.vcx
            .simulate_mouse_down(a, MouseButton::Left, Default::default());
        m.vcx
            .simulate_mouse_move(b, Some(MouseButton::Left), modifiers);
        m.vcx.run_until_parked();
        let (action, snapped) = m.vcx.update(|_, cx| {
            let v = m.view.read(cx);
            (v.drag_preview_action().cloned(), v.drag_snapped())
        });
        m.vcx.simulate_mouse_up(b, MouseButton::Left, modifiers);
        m.vcx.run_until_parked();
        (action, snapped)
    };
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;

    // One clip: its end (4.4 s) is 0.05 s from 4.45, inside the reach, so the target beats
    // the nearer-in-pixels grid line at 2 s. The drop lands where the preview showed.
    let (action, snapped) = move_to(&mut m, Default::default());
    let Some(TracksAction::MoveClip { start, .. }) = action else {
        panic!("a move preview: {action:?}");
    };
    assert!(close(start, 2.45), "{start}");
    assert!(matches!(snapped, Some(s) if s.to == SnapSource::Target && close(s.value, 4.45)));
    assert!(
        close(starts(&mut m, 0)[0].1, 2.45),
        "the drop equals the preview"
    );
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();

    // Shift bypasses every snap: the raw 2.4 s.
    let (action, snapped) = move_to(&mut m, shift);
    assert!(matches!(action, Some(TracksAction::MoveClip { start, .. }) if close(start, 2.4)));
    assert_eq!(snapped.map(|s| s.to), Some(SnapSource::Bypassed));
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();

    // Out of reach, the grid wins: 2 s.
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, _| v.set_snap_targets(targets(&[4.6])))
    });
    let (action, snapped) = move_to(&mut m, Default::default());
    assert!(matches!(action, Some(TracksAction::MoveClip { start, .. }) if close(start, 2.0)));
    assert_eq!(snapped.map(|s| s.to), Some(SnapSource::Grid));
    m.vcx
        .update(|_, cx| m.store.dispatch(guiraffe_state::UndoEvent, cx));
    m.vcx.run_until_parked();

    // A group snaps as one: row 1's 5..6 s clip would end at 7.4 s, 0.03 s from 7.43, which
    // beats row 0's 0.05 s; both clips shift by the same 1.43 s.
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, _| v.set_snap_targets(targets(&[4.45, 7.43])));
        m.store.dispatch_now(
            SetSelectionMany([ClipRef::new(100, 1), ClipRef::new(101, 2)].into()),
            cx,
        );
    });
    let (action, snapped) = move_to(&mut m, Default::default());
    let Some(TracksAction::TransferClips { rows: 0, dt, .. }) = action else {
        panic!("a group preview: {action:?}");
    };
    assert!(close(dt, 1.43), "{dt}");
    assert!(matches!(snapped, Some(s) if s.to == SnapSource::Target && close(s.value, 7.43)));
    let (row0, row1) = (starts(&mut m, 0), starts(&mut m, 1));
    assert!(
        close(row0[0].1, 2.43) && close(row1[1].1, 6.43),
        "{row0:?} {row1:?}"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_left_edge_extends_a_trimmed_clip_back_to_its_source_offset(cx: &mut TestAppContext) {
    let mut m = mount(cx, 1, true);
    show_ten_seconds(&mut m);
    // The host's audio clip 5..6 s starts 1.5 s into its asset.
    let rows: Vec<_> = m
        .model()
        .rows()
        .iter()
        .map(|r| {
            let mut t = r.track.clone();
            t.set_source_offset(2, 1.5);
            TrackUpdate::new(r.id, r.name.clone(), t)
        })
        .collect();
    m.vcx.update(|_, cx| m.store.dispatch(SetTracks(rows), cx));
    m.vcx.run_until_parked();
    // Grab the left edge (1 px in) and pull it to 3.2 s: it stops at the asset start, 3.5 s.
    let (a, b) = (m.at(5.01, 20.0), m.at(3.2, 20.0));
    m.drag(a, b);
    let clip = m.model().clip(ClipRef::new(100, 2)).copied();
    assert_eq!(
        clip.map(|c| (c.start, c.len, c.source_offset)),
        Some((3.5, 2.5, 0.0))
    );
    assert!(m.events.borrow().iter().any(|e| matches!(
        e,
        TracksEvent::ClipChanged {
            clip: 2,
            edit: ClipEdit::Trim(Edge::Start),
            ..
        }
    )));
}

fn double_click(m: &mut Mounted<'_>, p: Point<Pixels>) {
    for click_count in [1, 2] {
        m.vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: p,
            modifiers: Default::default(),
            click_count,
            first_mouse: false,
        });
        m.vcx.simulate_event(guiraffe_gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: p,
            modifiers: Default::default(),
            click_count,
        });
    }
    m.vcx.run_until_parked();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_double_click_on_empty_space_reports_the_track_and_time(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let p = m.at(4.0, 60.0);
    double_click(&mut m, p);
    let events = m.events.borrow().clone();
    let [
        TracksEvent::EmptyDoubleClick {
            track,
            row,
            time,
            source,
        },
    ] = events.as_slice()
    else {
        panic!("one event: {events:?}");
    };
    assert_eq!((*track, *row, *source), (TrackId(101), 1, Source::Pointer));
    assert!((time - 4.0).abs() < 0.01, "{time}");
    // On a clip it is an ordinary click.
    m.events.borrow_mut().clear();
    let on_clip = m.at(2.0, 60.0);
    double_click(&mut m, on_clip);
    assert!(
        !m.events
            .borrow()
            .iter()
            .any(|e| matches!(e, TracksEvent::EmptyDoubleClick { .. }))
    );
    // A view that is not editable reports nothing.
    m.events.borrow_mut().clear();
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_editable(false, cx)));
    double_click(&mut m, p);
    assert!(m.events.borrow().is_empty());
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn time_and_row_scrollbars_pan_page_zoom_and_scroll(cx: &mut TestAppContext) {
    let mut m = mount(cx, 8, true);
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_time_scrollbar(true, cx);
            v.set_row_scrollbar(true, cx);
            v.set_time_extent(Some((0.0, 100.0)), cx);
        })
    });
    m.vcx.run_until_parked();
    // The row bar narrows the body; the view keeps its scale, so set it once laid out.
    m.vcx.update(|_, cx| {
        m.view
            .update(cx, |v, cx| v.set_visible_range(10.0, 20.0, cx))
    });
    m.vcx.run_until_parked();
    let range = |m: &mut Mounted| m.vcx.update(|_, cx| m.view.read(cx).visible_range(cx));
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    assert!(near(range(&mut m), (10.0, 20.0)), "{:?}", range(&mut m));
    assert!(m.events.borrow().is_empty(), "host writes do not emit");
    let bar = m
        .vcx
        .debug_bounds("tracks-time-scrollbar")
        .expect("time bar");
    let body = m.body();
    assert_eq!(bar.size.width, body.size.width, "the bar spans the body");
    assert!(bar.top() >= body.bottom());
    let track = f64::from(f32::from(bar.size.width));
    let x = |t: f64| bar.origin.x + px((t / 100.0 * track) as f32);
    let mid = bar.center().y;
    // Drag the thumb body: 10 units right.
    m.drag(
        point(x(15.0), mid),
        point(
            x(15.0) + px((10.0 / 90.0 * (track - 0.1 * track)) as f32),
            mid,
        ),
    );
    let (start, end) = range(&mut m);
    assert!(
        (start - 20.0).abs() < 0.2 && (end - start - 10.0).abs() < 1e-6,
        "{start}..{end}"
    );
    assert!(matches!(
        m.events.borrow().last(),
        Some(TracksEvent::ViewChanged {
            source: Source::Pointer,
            ..
        })
    ));
    // Drag the end edge right: zoom out, the start stays.
    let (start, end) = range(&mut m);
    let edge = x(end) - px(2.0);
    m.drag(
        point(edge, mid),
        point(edge + px((20.0 / 100.0 * track) as f32), mid),
    );
    let (s2, e2) = range(&mut m);
    assert!(
        (s2 - start).abs() < 1e-6 && (e2 - end - 20.0).abs() < 0.2,
        "{s2}..{e2}"
    );
    // A press on the track before the thumb pages back one view.
    let span = e2 - s2;
    m.click(point(x(1.0), mid));
    let (s3, e3) = range(&mut m);
    assert!(
        (s3 - (s2 - span).max(0.0)).abs() < 1e-6 && (e3 - s3 - span).abs() < 1e-6,
        "{s3}..{e3}"
    );
    // Nothing reached the bus: navigation is not an edit.
    assert!(m.log.actions.borrow().is_empty());
    // The row bar scrolls the rows.
    let rows = m.vcx.debug_bounds("tracks-row-scrollbar").expect("row bar");
    assert!(rows.left() >= body.right());
    m.click(point(rows.center().x, rows.bottom() - px(2.0)));
    let scroll = m.vcx.update(|_, cx| m.view.read(cx).scroll_y());
    assert!(scroll > 0.0, "paged down");
    // Wheel over the time bar pans time even though the rows overflow.
    let before = range(&mut m);
    m.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: point(x(50.0), mid),
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
        ..Default::default()
    });
    m.vcx.run_until_parked();
    assert!(range(&mut m).0 > before.0, "wheel on the bar pans time");
    assert_eq!(m.vcx.update(|_, cx| m.view.read(cx).scroll_y()), scroll);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_pending_trim_is_readable_while_the_edge_is_dragged(cx: &mut TestAppContext) {
    let mut m = mount(cx, 1, true);
    show_ten_seconds(&mut m);
    let trim = |m: &mut Mounted<'_>| m.vcx.update(|_, cx| m.view.read(cx).trim_preview(cx));
    assert_eq!(trim(&mut m), None, "no trim before a drag");
    // Grab the right edge of clip 2 (5..6 s, 1 px in) and pull it out.
    let (a, b) = (m.at(5.99, 20.0), m.at(6.6, 20.0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    let pending = trim(&mut m).expect("a trim is pending while the edge is dragged");
    assert_eq!(pending.clip, ClipRef::new(100, 2));
    assert_eq!(pending.edge, Edge::End);
    assert!(pending.len > 1.0, "the pending clip grew: {pending:?}");
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    assert_eq!(trim(&mut m), None, "the trim ends with the drag");
    let clip = m.model().clip(ClipRef::new(100, 2)).copied();
    assert_eq!(
        clip.map(|c| (c.start, c.len)),
        Some((pending.start, pending.len)),
        "the committed clip is the one previewed"
    );
}

fn ctrl() -> guiraffe_gpui::Modifiers {
    guiraffe_gpui::Modifiers {
        control: true,
        ..Default::default()
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn shift_during_a_clip_drag_bypasses_the_snap_grid_live(cx: &mut TestAppContext) {
    let mut m = mount(cx, 1, true);
    let view = m.view.clone();
    m.vcx.update(|_, cx| {
        view.update(cx, |v, _| {
            v.set_snap(guiraffe_geometry::snap::Snap::every(0.5))
        })
    });
    let shift = guiraffe_gpui::Modifiers::shift();
    let start = |m: &mut Mounted<'_>| {
        let v = m.view.clone();
        m.vcx
            .update(|_, cx| match v.read(cx).drag_preview_action() {
                Some(TracksAction::MoveClip { start, .. }) => Some(*start),
                _ => None,
            })
    };
    // The clip at 1..3 s, grabbed 1 s into its body.
    let a = m.at(2.0, 20.0);
    // A Shift press is a range select; the bypass applies once a plain-pressed drag moves.
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    let p = m.at(3.21, 20.0);
    m.vcx.simulate_mouse_move(p, Some(MouseButton::Left), shift);
    let held = start(&mut m).expect("a move preview");
    assert!((held - 2.21).abs() < 0.02, "off the grid: {held}");
    assert_ne!(held, 2.0);
    // Releasing Shift mid-drag snaps again.
    let p = m.at(3.33, 20.0);
    m.vcx
        .simulate_mouse_move(p, Some(MouseButton::Left), Default::default());
    assert_eq!(start(&mut m), Some(2.5));
    let p = m.at(3.37, 20.0);
    m.vcx.simulate_mouse_move(p, Some(MouseButton::Left), shift);
    m.vcx.simulate_mouse_up(p, MouseButton::Left, shift);
    m.vcx.run_until_parked();
    let committed = m.model().rows()[0].track.clips()[0].start;
    assert!(
        (committed - 2.37).abs() < 0.02,
        "commits the preview: {committed}"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn shift_double_click_on_empty_space_reports_the_raw_time(cx: &mut TestAppContext) {
    let mut m = mount(cx, 1, true);
    let view = m.view.clone();
    m.vcx.update(|_, cx| {
        view.update(cx, |v, _| {
            v.set_snap(guiraffe_geometry::snap::Snap::every(0.5))
        })
    });
    let times = |m: &Mounted<'_>| -> Vec<f64> {
        m.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                TracksEvent::EmptyDoubleClick { time, .. } => Some(*time),
                _ => None,
            })
            .collect()
    };
    let p = m.at(4.13, 20.0);
    m.vcx.simulate_click(p, Default::default());
    m.vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
        position: p,
        button: MouseButton::Left,
        modifiers: Default::default(),
        click_count: 2,
        first_mouse: false,
    });
    m.vcx
        .simulate_mouse_up(p, MouseButton::Left, Default::default());
    m.vcx.simulate_event(guiraffe_gpui::MouseDownEvent {
        position: p,
        button: MouseButton::Left,
        modifiers: guiraffe_gpui::Modifiers::shift(),
        click_count: 2,
        first_mouse: false,
    });
    m.vcx
        .simulate_mouse_up(p, MouseButton::Left, guiraffe_gpui::Modifiers::shift());
    m.vcx.run_until_parked();
    let times = times(&m);
    assert_eq!(times.len(), 2, "{times:?}");
    assert_eq!(times[0], 4.0, "snapped without Shift");
    assert!(
        (times[1] - 4.13).abs() < 0.02,
        "raw with Shift: {}",
        times[1]
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn click_selects_one_ctrl_toggles_and_shift_extends_from_the_anchor(cx: &mut TestAppContext) {
    let mut m = mount(cx, 3, true);
    let clip = |track: u64, clip: u32| ClipRef::new(track, clip);
    let selected = |m: &mut Mounted<'_>| m.model().selected_clips().collect::<Vec<_>>();
    // Rows are 40, 120 and 30 px; clips 1 (1..3 s) and 2 (5..6 s) on each.
    let first = m.at(2.0, 20.0);
    m.click(first);
    assert_eq!(selected(&mut m), [clip(100, 1)]);
    // Shift-click on row 2's later clip: every clip starting in 1..=5 s on rows 0..=2.
    let last = m.at(5.5, 175.0);
    m.vcx
        .simulate_click(last, guiraffe_gpui::Modifiers::shift());
    m.vcx.run_until_parked();
    let got = selected(&mut m);
    assert_eq!(
        got.first(),
        Some(&clip(102, 2)),
        "the clicked clip is primary"
    );
    let mut sorted = got.clone();
    sorted.sort();
    let mut want: Vec<_> = (100..=102).flat_map(|t| [clip(t, 1), clip(t, 2)]).collect();
    want.sort();
    assert_eq!(sorted, want);
    // A second Shift-click re-ranges from the same anchor (not the last click).
    let middle = m.at(2.0, 100.0);
    m.vcx
        .simulate_click(middle, guiraffe_gpui::Modifiers::shift());
    m.vcx.run_until_parked();
    let mut got = selected(&mut m);
    got.sort();
    assert_eq!(got, [clip(100, 1), clip(101, 1)]);
    // Ctrl toggles one clip out, then back in.
    m.vcx.simulate_click(middle, ctrl());
    m.vcx.run_until_parked();
    assert_eq!(selected(&mut m), [clip(100, 1)]);
    m.vcx.simulate_click(middle, ctrl());
    m.vcx.run_until_parked();
    assert_eq!(selected(&mut m).len(), 2);
    // A plain click selects just one.
    m.click(last);
    assert_eq!(selected(&mut m), [clip(102, 2)]);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_wobble_under_the_drag_slop_selects_without_an_edit(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let a = m.at(2.0, 20.0);
    m.drag(a, a + point(px(2.0), px(1.0)));
    let model = m.model();
    assert_eq!(model.row(0).map(|r| r.track.clips()[0].start), Some(1.0));
    assert_eq!(
        model.selection,
        Some(ClipRef::new(100, 1)),
        "a click selects"
    );
    assert!(
        !m.events
            .borrow()
            .iter()
            .any(|e| matches!(e, TracksEvent::ClipChanged { .. })),
        "{:?}",
        m.events.borrow()
    );
    // A trim edge wobbles without trimming too.
    let a = m.at(3.0, 20.0);
    m.drag(a, a + point(px(3.0), px(0.0)));
    assert_eq!(
        m.model().row(0).map(|r| r.track.clips()[0].end()),
        Some(3.0)
    );
    // Past the slop it moves; a per-view slop of 0 makes it press-to-drag.
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, _| v.set_drag_slop(Some(0.))));
    let a = m.at(2.0, 20.0);
    m.drag(a, a + point(px(2.0), px(0.0)));
    assert_ne!(
        m.model().row(0).map(|r| r.track.clips()[0].start),
        Some(1.0)
    );
}

/// Zones: a gain handle along the top 6 px (the host's), and a repeat edge in the right
/// 20 px that uses the view's own end trim.
struct GainAndRepeat(Rc<RefCell<Vec<&'static str>>>);
impl guiraffe_timeline::ClipZones for GainAndRepeat {
    fn zone_at(
        &self,
        clip: &guiraffe_timeline::ZoneQuery<'_>,
        local: Point<Pixels>,
    ) -> Option<guiraffe_timeline::ClipZone> {
        use guiraffe_timeline::{ClipZone, ZoneTarget};
        if local.y < px(6.0) {
            Some(ClipZone {
                kind: 1,
                cursor: guiraffe_gpui::CursorStyle::ResizeUpDown.into(),
                target: ZoneTarget::Host,
            })
        } else if local.x > clip.size.width - px(20.0) {
            Some(ClipZone {
                kind: 2,
                cursor: guiraffe_gpui::CursorStyle::ResizeLeftRight.into(),
                target: ZoneTarget::Trim(Edge::End),
            })
        } else {
            None
        }
    }
    fn step(
        &self,
        zone: &guiraffe_timeline::ClipZone,
        at: &ClipPointer,
        step: &GestureStep<()>,
        _: &mut Window,
        _: &mut App,
    ) {
        assert_eq!(zone.kind, 1);
        assert_eq!(step.position(), Some(at.local));
        self.0.borrow_mut().push(match step {
            GestureStep::Press(_) => "down",
            GestureStep::Begin(_) | GestureStep::Update(_) => "move",
            GestureStep::End(_) | GestureStep::Click(_) => "up",
            GestureStep::Cancel(_) => "cancel",
            GestureStep::PressCancel(_) => "press-cancel",
            GestureStep::None => "none",
        });
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn host_zones_take_presses_before_move_and_trim(cx: &mut TestAppContext) {
    let mut m = mount(cx, 4, true);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let zones: Rc<dyn guiraffe_timeline::ClipZones> = Rc::new(GainAndRepeat(calls.clone()));
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_clip_zones(Some(zones), cx)));
    m.vcx.run_until_parked();
    // Hover over the gain handle (content y 6: 2 px into the clip under its 4 px inset).
    let gain = m.at(2.0, 6.0);
    m.vcx.simulate_mouse_move(gain, None, Default::default());
    m.vcx.run_until_parked();
    let hovered = m.vcx.update(|_, cx| m.view.read(cx).hovered_zone());
    assert_eq!(
        hovered.map(|(c, z)| (c, z.kind)),
        Some((ClipRef::new(100, 1), 1))
    );
    // Its drag goes to the host: no move, no selection, no bus action.
    let to = m.at(2.5, 30.0);
    m.drag(gain, to);
    assert_eq!(calls.borrow().as_slice(), ["down", "move", "up"]);
    let model = m.model();
    assert_eq!(model.row(0).map(|r| r.track.clips()[0].start), Some(1.0));
    assert_eq!(model.selection, None);
    assert!(m.log.actions.borrow().is_empty());
    // The repeat edge (10 px before the end, a move for the view alone) trims the end.
    let edge = m.at(2.9, 20.0);
    let to = m.at(3.5, 20.0);
    m.drag(edge, to);
    let c = m.model().row(0).map(|r| r.track.clips()[0]);
    assert_eq!(c.map(|c| c.start), Some(1.0));
    assert!(c.is_some_and(|c| (c.end() - 3.5).abs() < 0.05), "{c:?}");
    // Without zones, a wider edge grab trims from 10 px in as well.
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_clip_zones(None, cx);
            v.set_edge_grab(12.0, cx);
        })
    });
    let start = m.at(1.1, 20.0);
    let to = m.at(1.5, 20.0);
    m.drag(start, to);
    let c = m.model().row(0).map(|r| r.track.clips()[0]);
    assert!(c.is_some_and(|c| (c.start - 1.4).abs() < 0.05), "{c:?}");
}

/// Logic-style right edge (#278): its upper half sets the repeat (the Loop image), its lower half
/// trims (a standard cursor).
struct RepeatOverTrim;
impl guiraffe_timeline::ClipZones for RepeatOverTrim {
    fn zone_at(
        &self,
        clip: &guiraffe_timeline::ZoneQuery<'_>,
        local: Point<Pixels>,
    ) -> Option<guiraffe_timeline::ClipZone> {
        use guiraffe_core::cursor::BuiltinCursor;
        use guiraffe_timeline::{ClipZone, ZoneTarget};
        if local.x <= clip.size.width - px(20.0) {
            return None;
        }
        Some(if local.y < clip.size.height / 2.0 {
            ClipZone {
                kind: 1,
                cursor: BuiltinCursor::Loop.into(),
                target: ZoneTarget::Host,
            }
        } else {
            ClipZone {
                kind: 2,
                cursor: guiraffe_gpui::CursorStyle::ResizeLeftRight.into(),
                target: ZoneTarget::Trim(Edge::End),
            }
        })
    }
    fn step(
        &self,
        _: &guiraffe_timeline::ClipZone,
        _: &ClipPointer,
        _: &GestureStep<()>,
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Hovers the upper and lower halves of the clip's right edge and returns the cursor shown
/// over each, as (style, image id).
fn edge_cursors(
    cx: &mut TestAppContext,
    images: bool,
) -> [(
    guiraffe_gpui::CursorStyle,
    Option<guiraffe_gpui::CustomCursorId>,
); 2] {
    cx.set_custom_cursors_supported(images);
    let mut m = mount(cx, 4, true);
    let zones: Rc<dyn guiraffe_timeline::ClipZones> = Rc::new(RepeatOverTrim);
    m.vcx
        .update(|_, cx| m.view.update(cx, |v, cx| v.set_clip_zones(Some(zones), cx)));
    m.vcx.simulate_hover_status_change(true);
    m.vcx.run_until_parked();
    // The clip spans 1..3 in a 40 px row with a 4 px inset: 10 px before its end, near its top
    // and near its bottom.
    [m.at(2.9, 8.0), m.at(2.9, 32.0)].map(|at| {
        m.vcx.simulate_mouse_move(at, None, Default::default());
        m.vcx.run_until_parked();
        m.vcx.active_cursor()
    })
}

#[guiraffe_gpui::test]
fn zones_on_one_edge_show_the_loop_image_above_and_a_trim_cursor_below(cx: &mut TestAppContext) {
    use guiraffe_core::cursor::BuiltinCursor;
    let loop_id = BuiltinCursor::Loop.cursor().map(|c| c.id());
    assert!(loop_id.is_some());
    let [upper, lower] = edge_cursors(cx, true);
    assert_eq!(upper.1, loop_id, "the upper half shows the Loop image");
    assert_eq!(
        lower,
        (guiraffe_gpui::CursorStyle::ResizeLeftRight, None),
        "the lower half shows the standard trim cursor"
    );
}

#[guiraffe_gpui::test]
fn without_image_support_the_loop_zone_shows_its_fallback(cx: &mut TestAppContext) {
    let [upper, lower] = edge_cursors(cx, false);
    assert_eq!(upper, (guiraffe_gpui::CursorStyle::ResizeLeftRight, None));
    assert_eq!(lower, (guiraffe_gpui::CursorStyle::ResizeLeftRight, None));
}

struct Lanes(Rc<RefCell<Vec<(usize, f32)>>>);
impl guiraffe_timeline::LanePainter for Lanes {
    fn paint(&self, lane: &guiraffe_timeline::LanePaint<'_>, _: &mut PaintContext<'_>) {
        assert_eq!(lane.bounds.size.height, px(lane.row.height));
        self.0
            .borrow_mut()
            .push((lane.track, f32::from(lane.bounds.size.height)));
    }
}

#[guiraffe_gpui::test]
fn the_lane_painter_runs_for_visible_rows_only(cx: &mut TestAppContext) {
    let m = mount(cx, 8, true);
    let calls = Rc::new(RefCell::new(Vec::new()));
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.set_lane_painter(Some(Rc::new(Lanes(calls.clone()))), cx)
        })
    });
    m.vcx.run_until_parked();
    let rows: std::collections::BTreeSet<_> = calls.borrow().iter().map(|c| c.0).collect();
    assert!(rows.contains(&0) && rows.contains(&1), "{rows:?}");
    assert!(!rows.contains(&7), "the last row is scrolled out of view");
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn allow_commits_free_crossings_but_clamp_stops_at_neighbours(cx: &mut TestAppContext) {
    use guiraffe_timeline::OverlapPolicy;
    let mut m = mount(cx, 4, true);
    show_ten_seconds(&mut m);
    let initial = [(1, 1.), (2, 5.)];
    let (a, b) = (m.at(2., 20.), m.at(7., 20.));
    m.drag(a, b);
    assert_eq!(starts(&mut m, 0), [(1, 3.), (2, 5.)]);
    m.vcx.update(|_, cx| {
        m.store.dispatch_now(guiraffe_state::UndoEvent, cx);
        m.view.update(cx, |v, cx| {
            v.set_overlap_policy(OverlapPolicy::Allow, cx);
            v.set_snap(guiraffe_geometry::snap::Snap::every(0.5));
        });
    });
    for (from, to, start, expected) in [
        (2., 7., 6., [(2, 5.), (1, 6.)]),
        (5.5, 0.5, 0., [(2, 0.), (1, 1.)]),
    ] {
        assert_eq!(starts(&mut m, 0), initial);
        m.events.borrow_mut().clear();
        let (a, b) = (m.at(from, 20.), m.at(to, 20.));
        m.vcx
            .simulate_mouse_down(a, MouseButton::Left, Default::default());
        m.vcx
            .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
        m.vcx.run_until_parked();
        m.vcx.update(|_, cx| {
            let v = m.view.read(cx);
            assert_eq!(single_transfer(v), Some((TrackId(100), start, false)));
            assert!(v.overlap_preview().is_empty());
        });
        m.vcx
            .simulate_mouse_up(b, MouseButton::Left, Default::default());
        m.vcx.run_until_parked();
        assert_eq!(starts(&mut m, 0), expected);
        assert!(
            m.events
                .borrow()
                .iter()
                .any(|e| matches!(e, TracksEvent::ClipsTransferred { copy: false, .. }))
        );
        m.vcx
            .update(|_, cx| m.store.dispatch_now(guiraffe_state::UndoEvent, cx));
        m.vcx.run_until_parked();
        assert_eq!(starts(&mut m, 0), initial);
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn allow_overlap_previews_and_reports_what_a_drag_covers(cx: &mut TestAppContext) {
    use guiraffe_timeline::{OverlapPolicy, tracks_model::Overlap};
    let mut m = mount(cx, 4, true);
    // Clamp (the default): moving 1..3 s right by 2.5 s stops at its neighbour (5 s).
    let (a, b) = (m.at(2.0, 20.0), m.at(4.5, 20.0));
    m.drag(a, b);
    assert_eq!(starts(&mut m, 0), [(1, 3.0), (2, 5.0)]);
    m.vcx.update(|_, cx| {
        m.store.dispatch_now(guiraffe_state::UndoEvent, cx);
        m.view
            .update(cx, |v, cx| v.set_overlap_policy(OverlapPolicy::Allow, cx))
    });
    m.events.borrow_mut().clear();
    // Allow: the same drag runs over 5..6 s; the preview shows the covered part.
    let (a, b) = (m.at(2.0, 20.0), m.at(4.5, 20.0));
    m.vcx
        .simulate_mouse_down(a, MouseButton::Left, Default::default());
    m.vcx
        .simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    m.vcx.run_until_parked();
    let covered = |o: &[Overlap]| -> Vec<_> {
        o.iter()
            .map(|o| (o.clip, o.under, o.span.clone(), o.overlapped.clone()))
            .collect()
    };
    let previewed = m
        .vcx
        .update(|_, cx| covered(m.view.read(cx).overlap_preview()));
    assert_eq!(previewed.len(), 1, "{previewed:?}");
    let (clip, under, span, overlapped) = previewed[0].clone();
    assert_eq!((clip, under), (ClipRef::new(100, 1), ClipRef::new(100, 2)));
    assert!(
        (span.start - 3.5).abs() < 1e-6 && (span.end - 5.5).abs() < 1e-6,
        "{span:?}"
    );
    assert!((overlapped.start - 5.0).abs() < 1e-6 && (overlapped.end - 5.5).abs() < 1e-6);
    m.vcx
        .simulate_mouse_up(b, MouseButton::Left, Default::default());
    m.vcx.run_until_parked();
    // The release hands the edit and the same overlaps to the host; nothing changed yet.
    let edit = m.events.borrow().iter().find_map(|e| match e {
        TracksEvent::OverlapEdit {
            action, overlaps, ..
        } => Some((action.clone(), covered(overlaps))),
        _ => None,
    });
    let (action, reported) = edit.expect("an overlap edit");
    assert_eq!(
        reported, previewed,
        "the commit reports what the preview showed"
    );
    assert_eq!(starts(&mut m, 0), [(1, 1.0), (2, 5.0)]);
    assert!(
        !m.events
            .borrow()
            .iter()
            .any(|e| matches!(e, TracksEvent::ClipChanged { .. })),
        "the view edits nothing itself"
    );
    // The host trims under, then applies the edit, which now fits.
    m.vcx.update(|_, cx| {
        m.view.update(cx, |v, cx| {
            v.perform(
                TracksAction::TrimClip {
                    clip: ClipRef::new(100, 2),
                    edge: Edge::Start,
                    time: 5.5,
                },
                cx,
            )
            .ok();
            v.perform(action, cx).ok();
        })
    });
    let row = starts(&mut m, 0);
    assert!(
        (row[0].1 - 3.5).abs() < 1e-6 && (row[1].1 - 5.5).abs() < 1e-6,
        "{row:?}"
    );

    // A trim runs over its neighbour too: the end of 3.5..5.5 dragged to 6.0 covers 5.5..6.
    m.events.borrow_mut().clear();
    let (a, b) = (m.at(5.5, 20.0), m.at(6.0, 20.0));
    m.drag(a, b);
    let trim = m.events.borrow().iter().find_map(|e| match e {
        TracksEvent::OverlapEdit {
            action: TracksAction::TrimClip { edge, .. },
            overlaps,
            ..
        } => Some((*edge, overlaps.len())),
        _ => None,
    });
    assert_eq!(trim, Some((Edge::End, 1)), "{:?}", m.events.borrow());
}
