//! Live playheads: playback writes a cell and only the playhead repaints, in every editor that
//! has one; seeks, follow modes, undo and the reported value stay right; the frame a tick
//! patches is the frame a full redraw draws.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::{
    PaintContext,
    live::{LiveCell, LivePublisher},
    protocol::{Action, ActionBus, ControlId, Observe, Source},
    widget_value::Value,
};
use guiraffe_geometry::axis::TimeFormat;
use guiraffe_gpui::{
    AnyView, Bounds, Context, Entity, IntoElement, ParentElement, Pixels, Point, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, fill, point, px, size,
};
use guiraffe_layout::{LiveFrame, LiveLayer, Motion, Sources};
use guiraffe_state::Store;
use guiraffe_timeline::{
    ClipPaint, ClipPainter, DopeCurves, Interp, LanePaint, LanePainter, Track, TracksFrame,
    TracksView, WaveformView,
    dope_sheet::{
        DopeAction, DopeChannel, DopeDoc, DopeKey, DopeKeyPaint, DopeKeyPainter, DopeSheet,
        RULER_H, ValueBounds, dope_store,
    },
    dope_store::SetPlayhead as SetDopePlayhead,
    tracks_model::{
        ClipRef, Follow, SetFollow, SetPlayhead, SetView, TrackId, TrackRow, TracksAction,
        TracksModel, ViewRange, tracks_store,
    },
};

struct Root(AnyView, Rc<RefCell<usize>>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.1.borrow_mut() += 1;
        div().w(px(1000.)).h(px(500.)).child(self.0.clone())
    }
}

/// Counts what the host's painters paint.
#[derive(Clone, Default)]
struct Painted(Rc<RefCell<usize>>);
impl ClipPainter for Painted {
    fn paint(&self, clip: &ClipPaint<'_>, p: &mut PaintContext<'_>) {
        assert_eq!(p.bounds(), clip.bounds);
        *self.0.borrow_mut() += 1;
    }
}
impl LanePainter for Painted {
    fn paint(&self, lane: &LanePaint<'_>, p: &mut PaintContext<'_>) {
        assert_eq!(p.bounds(), lane.bounds);
        *self.0.borrow_mut() += 1;
    }
}
impl DopeKeyPainter for Painted {
    fn paint(&self, _: &DopeKeyPaint, _: &mut PaintContext<'_>) -> bool {
        *self.0.borrow_mut() += 1;
        false
    }
}

struct Mounted<'a, V: 'static, S: Clone + PartialEq + 'static> {
    view: Entity<V>,
    store: Store<S>,
    renders: Rc<RefCell<usize>>,
    painted: Painted,
    vcx: &'a mut VisualTestContext,
}

/// A frame: what was written is published, then what that woke is drawn.
fn frame(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.simulate_next_frame(cx);
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
}

/// How many views one frame builds after `write`.
fn views_built(vcx: &mut VisualTestContext, write: impl FnOnce(&mut VisualTestContext)) -> u64 {
    vcx.update(|window, _| window.reset_layout_stats());
    write(vcx);
    frame(vcx);
    vcx.update(|window, _| {
        let stats = window.layout_stats();
        assert_eq!(
            (stats.nodes_created, stats.style_writes),
            (0, 0),
            "nothing is laid out: {stats:?}"
        );
        stats.views_built
    })
}

/// Asserts the frame on screen is what drawing everything again gives.
fn assert_is_a_full_redraw(vcx: &mut VisualTestContext) {
    let patched = vcx.update(|window, _| window.painted_primitives());
    let full = vcx.update(|window, cx| {
        window.set_view_retention(false);
        window.refresh();
        window.draw(cx).clear(cx);
        let full = window.painted_primitives();
        window.set_view_retention(true);
        full
    });
    assert_eq!(patched, full, "a patched frame equals a full redraw");
}

fn tracks(cx: &mut TestAppContext) -> Mounted<'_, TracksView, TracksModel> {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::<RefCell<usize>>::default();
    let painted = Painted::default();
    let (r, p) = (renders.clone(), painted.clone());
    let mut made = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        LivePublisher::attach(window, cx);
        let rows = (0..6u64)
            .map(|i| {
                let mut t = Track::default();
                for c in 0..5 {
                    t.insert(f64::from(c) * 2., 1.5);
                }
                TrackRow::new(100 + i, format!("T{i}"), t).with_height(40.)
            })
            .collect();
        let store = tracks_store(TracksModel::new(rows), 10, cx);
        let view = TracksView::with_store(store.clone(), TimeFormat::Seconds, 10., cx);
        view.update(cx, |v, cx| {
            v.set_clip_painter(Some(Rc::new(p.clone())), cx);
            v.set_lane_painter(Some(Rc::new(p)), cx);
        });
        made = Some((view.clone(), store));
        Root(view.into(), r)
    });
    vcx.run_until_parked();
    let (view, store) = made.expect("made");
    Mounted {
        view,
        store,
        renders,
        painted,
        vcx,
    }
}

impl Mounted<'_, TracksView, TracksModel> {
    fn cell(&mut self) -> LiveCell<f64> {
        let view = self.view.clone();
        self.vcx.update(|_, cx| view.read(cx).playhead_cell())
    }
    fn at(&mut self) -> f64 {
        let view = self.view.clone();
        self.vcx.update(|_, cx| view.read(cx).playhead())
    }
    fn start(&mut self) -> f64 {
        let store = self.store.clone();
        self.vcx
            .update(|_, cx| store.state(cx).view.expect("fitted").start)
    }
    fn perform(&mut self, action: TracksAction) -> bool {
        let view = self.view.clone();
        let changed = self.vcx.update(|_, cx| {
            view.update(cx, |v, cx| v.perform(action, cx).expect("performed"))
                .is_some()
        });
        frame(self.vcx);
        changed
    }
}

#[guiraffe_gpui::test]
fn a_tracks_tick_paints_the_playhead_alone_by_either_path(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    let (renders, painted) = (*m.renders.borrow(), *m.painted.0.borrow());
    assert!(painted > 0);
    for t in [0.5, 1.0, 3.25] {
        assert_eq!(views_built(m.vcx, |_| cell.set(t)), 1, "playback");
        assert_eq!(m.at(), t);
    }
    let store = m.store.clone();
    let seek =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| store.dispatch(SetPlayhead(4.), cx));
    assert_eq!(views_built(m.vcx, seek), 1, "a seek through the store");
    assert_eq!(
        (m.at(), cell.get()),
        (4., 4.),
        "the live playhead follows the store"
    );
    assert_eq!(*m.renders.borrow(), renders, "the host never renders");
    assert_eq!(*m.painted.0.borrow(), painted, "no clip or lane is painted");
    assert_is_a_full_redraw(m.vcx);
}

#[guiraffe_gpui::test]
fn a_seek_starts_from_the_live_playhead_and_is_never_undone(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    assert!(m.perform(TracksAction::Seek(2.)));
    cell.set(5.);
    frame(m.vcx);
    // The store still says 2: seeking back there is a move all the same.
    assert!(m.perform(TracksAction::Seek(2.)));
    assert_eq!((m.at(), cell.get()), (2., 2.));
    assert!(!m.perform(TracksAction::Seek(2.)), "already there");

    assert!(m.perform(TracksAction::MoveClip {
        clip: ClipRef::new(100, 5),
        start: 8.25,
    }));
    cell.set(6.);
    frame(m.vcx);
    let store = m.store.clone();
    m.vcx
        .update(|_, cx| store.dispatch(guiraffe_state::UndoEvent, cx));
    frame(m.vcx);
    assert_eq!(m.at(), 6., "undoing an edit leaves playback alone");

    let view = m.view.clone();
    let value = m.vcx.update(|_, cx| view.read(cx).snapshot(cx).value);
    assert_eq!(
        value,
        Some(Value::Num(6.)),
        "what the control protocol reads"
    );
}

#[guiraffe_gpui::test]
fn the_view_follows_a_live_playhead_and_lets_the_user_pan_away(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    let store = m.store.clone();
    m.vcx.update(|_, cx| {
        store.dispatch(
            SetView(ViewRange {
                start: 0.,
                scale: 0.002,
            }),
            cx,
        );
        store.dispatch(SetFollow(Follow::Page), cx);
    });
    frame(m.vcx);
    cell.set(1.);
    frame(m.vcx);
    frame(m.vcx);
    assert_eq!(m.start(), 0., "in view");
    cell.set(3.);
    frame(m.vcx);
    frame(m.vcx);
    assert_eq!(m.start(), 3., "the page turned");
    assert_eq!(m.at(), 3., "following does not move the playhead");
    // Paused: the user scrolls away and stays there, whatever renders.
    let view = m.view.clone();
    m.vcx
        .update(|_, cx| view.update(cx, |v, cx| v.set_visible_range(6., 8., cx)));
    for _ in 0..3 {
        frame(m.vcx);
        m.vcx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    }
    frame(m.vcx);
    assert!((m.start() - 6.).abs() < 1e-9, "{}", m.start());

    m.vcx
        .update(|_, cx| store.dispatch(SetFollow(Follow::Center), cx));
    cell.set(5.);
    frame(m.vcx);
    frame(m.vcx);
    let store = m.store.clone();
    let middle = m.vcx.update(|_, cx| {
        let s = store.state(cx);
        let v = s.view.expect("fitted");
        v.start + v.scale * s.viewport / 2.
    });
    assert!((middle - 5.).abs() < 1e-9, "centred: {middle}");
}

#[guiraffe_gpui::test]
fn editors_can_share_a_playhead_cell(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let old = m.cell();
    let shared = m.vcx.update(|_, cx| LiveCell::new(7., cx));
    let (view, cell) = (m.view.clone(), shared.clone());
    m.vcx
        .update(|_, cx| view.update(cx, |v, cx| v.set_playhead_cell(cell, cx)));
    frame(m.vcx);
    assert_eq!(m.at(), 7.);
    assert_eq!(m.vcx.update(|_, cx| old.watchers(cx)), 0, "let go of");
    assert_eq!(views_built(m.vcx, |_| shared.set(8.)), 1);
    assert!(m.perform(TracksAction::Seek(1.)));
    assert_eq!(shared.get(), 1., "a seek writes the shared cell");
}

/// A visible row: its position, track and place.
type Seen = (usize, TrackId, Bounds<Pixels>);

/// The rows a layer saw.
struct Rows {
    wake: LiveCell<f32>,
    seen: Rc<RefCell<Vec<Seen>>>,
}
impl LiveLayer<TracksFrame> for Rows {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.wake);
    }
    fn paint(&mut self, f: &LiveFrame<'_, TracksFrame>, p: &mut PaintContext<'_>) -> Motion {
        let mut seen = self.seen.borrow_mut();
        seen.clear();
        for lane in f.lanes() {
            seen.push((lane.index, lane.id, lane.bounds));
            p.paint_quad(fill(
                Bounds::new(lane.bounds.origin, size(px(3.), px(3.))),
                guiraffe_gpui::red(),
            ));
        }
        Motion::Settled
    }
}

#[guiraffe_gpui::test]
fn live_layers_know_the_rows_and_row_playheads_have_their_own_clocks(cx: &mut TestAppContext) {
    let m = tracks(cx);
    let seen = Rc::<RefCell<Vec<_>>>::default();
    let (wake, a, b) = m.vcx.update(|_, cx| {
        (
            LiveCell::new(0f32, cx),
            LiveCell::new(1., cx),
            LiveCell::new(4., cx),
        )
    });
    let view = m.view.clone();
    let layer = m.vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_row_playheads([(TrackId(101), a.clone()), (TrackId(103), b.clone())], cx);
            v.add_live_layer(
                Rows {
                    wake: wake.clone(),
                    seen: seen.clone(),
                },
                cx,
            )
        })
    });
    frame(m.vcx);
    assert_eq!(seen.borrow().len(), 6);
    let row = seen.borrow()[3];
    assert_eq!((row.0, row.1), (3, TrackId(103)));
    assert_eq!(f32::from(row.2.size.height), 40.);

    let (renders, painted) = (*m.renders.borrow(), *m.painted.0.borrow());
    // Each source wakes its own layer.
    assert_eq!(views_built(m.vcx, |_| wake.set(1.)), 1);
    assert_eq!(views_built(m.vcx, |_| b.set(6.)), 1);
    assert_eq!(*m.renders.borrow(), renders);
    assert_eq!(*m.painted.0.borrow(), painted);
    assert_is_a_full_redraw(m.vcx);

    // Its line is at its own time, across its own row.
    let x = m.vcx.update(|_, cx| view.read(cx).axis().x(6.)) as f32;
    let found = m.vcx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().iter().any(|q| {
            (q.bounds.origin.x.0 - (f32::from(row.2.origin.x) + x) * scale).abs() < 1.
                && (q.bounds.origin.y.0 - f32::from(row.2.origin.y) * scale).abs() < 1.
                && (q.bounds.size.height.0 - 40. * scale).abs() < 1.
        })
    });
    assert!(found, "a line across row 3 at 6 s");

    // The rows scroll: the layer is given their new places in the same frame.
    m.vcx.update(|_, cx| {
        let store = m.store.clone();
        store.dispatch(
            guiraffe_timeline::tracks_model::SetTrackHeight(TrackId(100), 60.),
            cx,
        );
    });
    frame(m.vcx);
    assert_eq!(
        f32::from(seen.borrow()[3].2.origin.y) - f32::from(row.2.origin.y),
        20.
    );

    m.vcx.update(|_, cx| {
        layer.detach(cx);
        view.update(cx, |v, cx| v.set_row_playheads([], cx));
    });
    frame(m.vcx);
    for watched in [
        m.vcx.update(|_, cx| wake.watchers(cx)),
        m.vcx.update(|_, cx| b.watchers(cx)),
    ] {
        assert_eq!(watched, 0, "detached layers stop watching");
    }
}

/// Sends `action` over the bus, as a script does.
fn bus(vcx: &mut VisualTestContext, id: ControlId, action: &Action) {
    vcx.update(|window, cx| {
        ActionBus::dispatch_in(id, action, Source::Script, window, cx).expect("dispatched")
    });
}

/// Plays `cell` on from a seek to 2 s, then makes the same seek again: the playhead goes back,
/// in one write, and only `playheads` views are built beyond the `input` ones that a click
/// builds anyway.
fn assert_seeks_back(
    vcx: &mut VisualTestContext,
    cell: &LiveCell<f64>,
    (input, playheads): (u64, u64),
    path: &str,
    mut seek: impl FnMut(&mut VisualTestContext),
) {
    cell.set(0.5);
    frame(vcx);
    seek(vcx);
    frame(vcx);
    let time = cell.get();
    assert!((time - 2.).abs() < 0.02, "{path}: sought to {time}");
    cell.set(5.);
    frame(vcx);
    let version = cell.version();
    let built = views_built(vcx, |vcx| seek(vcx));
    assert_eq!(cell.get(), time, "{path}: back to the last seek");
    assert_eq!(cell.version(), version + 1, "{path}: one write");
    assert!(
        built <= input + playheads,
        "{path}: only playheads are built: {built}, {input} by the input"
    );
}

/// The views built by a click at `at` where the playhead already is: the press and the focus.
fn click_alone(vcx: &mut VisualTestContext, at: Point<Pixels>) -> u64 {
    for _ in 0..2 {
        vcx.simulate_click(at, Default::default());
        frame(vcx);
    }
    views_built(vcx, |vcx| vcx.simulate_click(at, Default::default()))
}

#[guiraffe_gpui::test]
fn tracks_seek_back_to_the_last_seek_after_playing(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    let view = m.view.clone();
    let id = m
        .vcx
        .update(|window, cx| TracksView::register(&view, "tracks", window, cx));
    frame(m.vcx);
    let (body, x) = m.vcx.update(|_, cx| {
        let v = view.read(cx);
        (v.body_bounds(), v.axis().x(2.))
    });
    let ruler = body.origin + point(px(x as f32), px(-8.));
    let (renders, painted) = (*m.renders.borrow(), *m.painted.0.borrow());
    let store = m.store.clone();
    assert_seeks_back(m.vcx, &cell, (0, 1), "store", |vcx| {
        vcx.update(|_, cx| store.dispatch(SetPlayhead(2.), cx))
    });
    assert_seeks_back(m.vcx, &cell, (0, 1), "bus", |vcx| {
        bus(vcx, id, &TracksAction::Seek(2.).to_action())
    });
    assert_eq!(*m.renders.borrow(), renders, "the host never renders");
    assert_eq!(*m.painted.0.borrow(), painted, "no clip or lane is painted");
    let click = click_alone(m.vcx, ruler);
    assert_seeks_back(m.vcx, &cell, (click, 1), "pointer", |vcx| {
        vcx.simulate_click(ruler, Default::default())
    });
    assert!(
        !m.vcx.update(|_, cx| m.store.can_undo(cx)),
        "a seek is no undo step"
    );
}

#[guiraffe_gpui::test]
fn only_a_seek_moves_a_playing_tracks_playhead(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    let store = m.store.clone();
    m.perform(TracksAction::Seek(2.));
    m.perform(TracksAction::MoveClip {
        clip: ClipRef::new(100, 5),
        start: 8.25,
    });
    // A seek between the edit and its undo: the undo must not bring the earlier one back.
    m.perform(TracksAction::Seek(3.));
    cell.set(5.);
    let version = cell.version();
    m.vcx.update(|_, cx| {
        store.dispatch(SetFollow(Follow::Page), cx);
        store.dispatch(guiraffe_state::UndoEvent, cx);
        store.dispatch(guiraffe_state::RedoEvent, cx);
    });
    frame(m.vcx);
    assert_eq!(cell.version(), version, "nothing wrote the playhead");
}

/// A host's own event: the session it saved comes back as a whole model.
#[derive(Clone, Debug)]
struct Restore(TracksModel);
impl guiraffe_state::Event<TracksModel> for Restore {
    fn handle(self, fx: &mut guiraffe_state::Fx<'_, TracksModel>) {
        fx.set(self.0);
    }
    fn undoable(&self) -> bool {
        false
    }
}

#[guiraffe_gpui::test]
fn a_restored_session_brings_its_playhead(cx: &mut TestAppContext) {
    let mut m = tracks(cx);
    let cell = m.cell();
    m.perform(TracksAction::Seek(2.));
    cell.set(5.);
    let mut saved = m.vcx.update(|_, cx| TracksModel::clone(&m.store.state(cx)));
    // Saved at the time of the last seek.
    saved.set_playhead(2.);
    let store = m.store.clone();
    m.vcx.update(|_, cx| store.dispatch(Restore(saved), cx));
    frame(m.vcx);
    assert_eq!(cell.get(), 2.);
}

fn doc() -> DopeDoc {
    DopeDoc::new(vec![DopeChannel::value(
        10,
        "Cutoff",
        vec![
            DopeKey::new(1, 0.0, 0.0, Interp::Linear),
            DopeKey::new(2, 3.0, 10.0, Interp::Linear),
            DopeKey::new(3, 6.0, 2.0, Interp::Linear),
        ],
        ValueBounds::new(0., 10.),
    )])
}

fn dope(cx: &mut TestAppContext) -> Mounted<'_, DopeSheet, DopeDoc> {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::<RefCell<usize>>::default();
    let painted = Painted::default();
    let (r, p) = (renders.clone(), painted.clone());
    let mut made = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        LivePublisher::attach(window, cx);
        let store = dope_store(doc(), 10, cx);
        let view = DopeSheet::with_store(store.clone(), TimeFormat::Seconds, 10., cx);
        view.update(cx, |v, cx| v.set_key_painter(Some(Rc::new(p)), cx));
        made = Some((view.clone(), store));
        Root(view.into(), r)
    });
    vcx.run_until_parked();
    let (view, store) = made.expect("made");
    Mounted {
        view,
        store,
        renders,
        painted,
        vcx,
    }
}

#[guiraffe_gpui::test]
fn a_dope_tick_paints_the_two_playheads_alone(cx: &mut TestAppContext) {
    let m = dope(cx);
    let (view, store) = (m.view.clone(), m.store.clone());
    let cell = m.vcx.update(|_, cx| view.read(cx).playhead_cell());
    let labels = Rc::<RefCell<Vec<f64>>>::default();
    let l = labels.clone();
    m.vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_playhead_label(
                move |t| {
                    l.borrow_mut().push(t);
                    format!("bar {t}").into()
                },
                cx,
            )
        })
    });
    frame(m.vcx);
    let (renders, painted) = (*m.renders.borrow(), *m.painted.0.borrow());
    assert!(painted > 0);
    labels.borrow_mut().clear();
    assert_eq!(views_built(m.vcx, |_| cell.set(2.5)), 2, "ruler and body");
    assert_eq!(
        *labels.borrow(),
        [2.5],
        "the badge is written once, in the ruler"
    );
    let seek =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| store.dispatch(SetDopePlayhead(4.), cx));
    assert_eq!(views_built(m.vcx, seek), 2);
    assert_eq!(cell.get(), 4.);
    assert_eq!(*m.renders.borrow(), renders);
    assert_eq!(*m.painted.0.borrow(), painted, "no key is painted");
    assert_is_a_full_redraw(m.vcx);

    // The follow pages a live playhead too, and a seek is from the live position.
    m.vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_view(0., 5., cx);
            v.set_follow_playhead(true, cx);
        })
    });
    frame(m.vcx);
    cell.set(5.5);
    frame(m.vcx);
    frame(m.vcx);
    let start = m.vcx.update(|_, cx| view.read(cx).axis().start);
    assert_eq!(start, 5.5, "paged");
    let seeked = m.vcx.update(|_, cx| {
        view.update(cx, |v, cx| v.perform(DopeAction::Seek(4.), cx).expect("ok"))
            .is_some()
    });
    assert!(seeked, "back to where the store still is");
    assert_eq!(cell.get(), 4.);
}

#[guiraffe_gpui::test]
fn a_dope_sheet_seeks_back_to_the_last_seek_after_playing(cx: &mut TestAppContext) {
    let m = dope(cx);
    let (view, store) = (m.view.clone(), m.store.clone());
    let id = m
        .vcx
        .update(|window, cx| DopeSheet::register(&view, "sheet", window, cx));
    frame(m.vcx);
    let (cell, x) = m.vcx.update(|_, cx| {
        let v = view.read(cx);
        (v.playhead_cell(), v.axis().x(2.))
    });
    let body = m.vcx.debug_bounds("dope-body").expect("body");
    let ruler: Point<Pixels> = body.origin + point(px(x as f32), px(-RULER_H / 2.));
    let (renders, painted) = (*m.renders.borrow(), *m.painted.0.borrow());
    assert_seeks_back(m.vcx, &cell, (0, 2), "store", |vcx| {
        vcx.update(|_, cx| store.dispatch(SetDopePlayhead(2.), cx))
    });
    assert_seeks_back(m.vcx, &cell, (0, 2), "bus", |vcx| {
        bus(vcx, id, &DopeAction::Seek(2.).to_action())
    });
    assert_eq!(*m.renders.borrow(), renders, "the host never renders");
    assert_eq!(*m.painted.0.borrow(), painted, "no key is painted");
    let click = click_alone(m.vcx, ruler);
    assert_seeks_back(m.vcx, &cell, (click, 2), "pointer", |vcx| {
        vcx.simulate_click(ruler, Default::default())
    });
    assert!(!m.vcx.update(|_, cx| store.can_undo(cx)));

    // Undoing an edit leaves playback alone.
    let remove = DopeAction::RemoveKeys(vec![guiraffe_timeline::dope_sheet::KeyRef::new(10, 2)]);
    m.vcx.update(|_, cx| {
        view.update(cx, |v, cx| v.perform(remove, cx).expect("removed"));
        store.dispatch(SetDopePlayhead(3.), cx);
    });
    cell.set(5.);
    m.vcx
        .update(|_, cx| store.dispatch(guiraffe_state::UndoEvent, cx));
    frame(m.vcx);
    assert_eq!(cell.get(), 5.);
}

#[guiraffe_gpui::test]
fn curves_share_the_sheets_playhead_and_tick_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::<RefCell<usize>>::default();
    let r = renders.clone();
    let mut made = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        LivePublisher::attach(window, cx);
        let store = dope_store(doc(), 10, cx);
        let sheet = DopeSheet::with_store(store.clone(), TimeFormat::Seconds, 10., cx);
        let curves = DopeCurves::for_sheet(&sheet, cx);
        made = Some((sheet, curves.clone(), store));
        Root(curves.into(), r)
    });
    vcx.run_until_parked();
    frame(vcx);
    let (sheet, curves, store) = made.expect("made");
    let cell = vcx.update(|_, cx| sheet.read(cx).playhead_cell());
    let before = *renders.borrow();
    assert_eq!(views_built(vcx, |_| cell.set(2.)), 1);
    assert_eq!(vcx.update(|_, cx| curves.read(cx).playhead()), 2.);

    let id = vcx.update(|window, cx| DopeCurves::register(&curves, "curves", window, cx));
    frame(vcx);
    assert_seeks_back(vcx, &cell, (0, 1), "store", |vcx| {
        vcx.update(|_, cx| store.dispatch(SetDopePlayhead(2.), cx))
    });
    assert_seeks_back(vcx, &cell, (0, 1), "bus", |vcx| {
        bus(vcx, id, &DopeAction::Seek(2.).to_action())
    });
    assert_eq!(*renders.borrow(), before);
    assert_is_a_full_redraw(vcx);
}

#[guiraffe_gpui::test]
fn a_waveform_tick_paints_the_playhead_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::<RefCell<usize>>::default();
    let r = renders.clone();
    let mut made = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        LivePublisher::attach(window, cx);
        let samples: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.05).sin()).collect();
        let peaks = guiraffe_timeline::WaveformPeaks::from_samples(48_000., &[&samples], 16, 4)
            .expect("peaks");
        let view = WaveformView::new(Some(std::sync::Arc::new(peaks)), cx);
        made = Some(view.clone());
        Root(view.into(), r)
    });
    vcx.run_until_parked();
    frame(vcx);
    let view = made.expect("made");
    let cell = vcx.update(|_, cx| view.read(cx).playhead_cell());
    assert_eq!(cell.get(), None);
    for at in [Some(1_000), Some(2_000), None, Some(3_000)] {
        assert_eq!(views_built(vcx, |_| cell.set(at)), 1);
    }
    vcx.update(|_, cx| view.read(cx).set_playhead(Some(40)));
    frame(vcx);
    assert_eq!(vcx.update(|_, cx| view.read(cx).playhead()), Some(40));
    assert_is_a_full_redraw(vcx);
}
