//! WaveformView and SliceList: pointer and keyboard gestures, and visual goldens.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use guiraffe_core::{GuiraffeTheme, Scheme, apply, protocol::Source};
use guiraffe_gpui::{
    AnyView, App, AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};
use guiraffe_timeline::{
    Fade, FadeCurve, FadeEdge, FadeShape, Marker, MarkerId, MarkerKind, SliceList, SliceListEvent,
    WAVEFORM_SNAP, WaveformEvent, WaveformMarkers, WaveformPeaks, WaveformView,
};

const FRAMES: usize = 48_000;

/// A stereo test asset: decaying bursts on a beat, the right channel quieter.
fn asset() -> Arc<WaveformPeaks> {
    let wave = |amp: f32| -> Vec<f32> {
        (0..FRAMES)
            .map(|i| {
                let beat = i % 12_000;
                let env = (-(beat as f32) / 2_500.0).exp();
                amp * env * ((i as f32) * 0.07).sin() + 0.02 * ((i as f32) * 1.3).sin()
            })
            .collect()
    };
    let (l, r) = (wave(0.95), wave(0.55));
    Arc::new(WaveformPeaks::from_samples(48_000.0, &[&l, &r], 16, 4).expect("peaks"))
}

fn markers() -> WaveformMarkers {
    WaveformMarkers::new(vec![
        Marker::new(1, MarkerKind::Start, 6_000),
        Marker::new(2, MarkerKind::End, 42_000),
        Marker::new(3, MarkerKind::LoopStart, 12_000),
        Marker::new(4, MarkerKind::LoopEnd, 36_000),
        Marker::new(5, MarkerKind::Slice, 24_000),
        Marker::new(6, MarkerKind::Slice, 30_000).locked(true),
        Marker::new(7, MarkerKind::Warp, 18_000),
    ])
    .with_loop_crossfade(3_000)
}

fn fades() -> FadeCurve {
    FadeCurve {
        fade_in: Fade {
            frames: 4_000,
            shape: FadeShape::EqualPower,
        },
        fade_out: Fade {
            frames: 5_000,
            shape: FadeShape::Exponential,
        },
    }
}

struct Root(AnyView);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

struct Harness<'a> {
    view: Entity<WaveformView>,
    events: Rc<RefCell<Vec<WaveformEvent>>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Harness<'_> {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        guiraffe_timeline::init(cx);
        apply(Default::default(), cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut out = None;
    let sink = events.clone();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let view = WaveformView::new(Some(asset()), cx);
        view.update(cx, |v, cx| {
            v.set_markers(markers(), cx);
            v.set_fades(Some(fades()), cx);
            // No grid; only the markers snap, so drags land where they are dropped.
            v.set_snap(
                guiraffe_geometry::snap::Snap {
                    targets: false,
                    ..WAVEFORM_SNAP
                },
                cx,
            );
        });
        cx.subscribe(&view, move |_, _, e: &WaveformEvent, _| {
            sink.borrow_mut().push(e.clone())
        })
        .detach();
        out = Some(view.clone());
        Root(view.into())
    });
    vcx.run_until_parked();
    // The first layout measures the width and fits the asset; let it settle.
    vcx.run_until_parked();
    Harness {
        view: out.expect("view"),
        events,
        vcx,
    }
}

impl Harness<'_> {
    fn body(&mut self) -> guiraffe_gpui::Bounds<guiraffe_gpui::Pixels> {
        self.vcx
            .debug_bounds("waveform-view")
            .expect("waveform body")
    }
    /// The window point over `frame`, `y` pixels from the top.
    fn at(&mut self, frame: f64, y: f32) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
        let b = self.body();
        let axis = self.vcx.update(|_, cx| self.view.read(cx).axis());
        point(b.origin.x + px(axis.x(frame) as f32), b.origin.y + px(y))
    }
    fn frame_per_px(&mut self) -> f64 {
        self.vcx.update(|_, cx| self.view.read(cx).axis().scale)
    }
    fn drag(
        &mut self,
        a: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
        b: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    ) {
        self.vcx
            .simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
        let mid = point((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        self.vcx
            .simulate_mouse_move(mid, Some(MouseButton::Left), Modifiers::default());
        self.vcx
            .simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::default());
        self.vcx
            .simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
        self.vcx.run_until_parked();
    }
    fn take(&self) -> Vec<WaveformEvent> {
        std::mem::take(&mut self.events.borrow_mut())
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn marker_drag_previews_then_commits_once(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let fpp = h.frame_per_px();
    assert!(
        fpp > 1.0,
        "the whole asset is fitted: {fpp} frames per pixel"
    );
    let (from, to) = (h.at(24_000.0, 40.0), h.at(27_000.0, 40.0));
    h.drag(from, to);
    let events = h.take();
    let moved: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            WaveformEvent::MarkerMoved {
                id,
                frame,
                committed,
                source,
                ..
            } => Some((*id, *frame, *committed, *source)),
            _ => None,
        })
        .collect();
    assert_eq!(moved.len(), 3, "{events:?}");
    assert!(moved[..2].iter().all(|m| !m.2), "previews are uncommitted");
    let (id, frame, committed, source) = moved[2];
    assert_eq!(
        (id, committed, source),
        (MarkerId(5), true, Source::Pointer)
    );
    assert!((frame as f64 - 27_000.0).abs() <= fpp, "landed at {frame}");
    // The host owns the markers: the view did not move them.
    let still = h
        .vcx
        .update(|_, cx| h.view.read(cx).markers().get(MarkerId(5)).map(|m| m.frame));
    assert_eq!(still, Some(24_000));
    assert_eq!(
        h.vcx.update(|_, cx| h.view.read(cx).active_marker()),
        Some(MarkerId(5))
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn marker_drags_snap_and_stay_in_the_region(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    h.vcx.update(|_, cx| {
        h.view.update(cx, |v, cx| {
            v.set_snap(
                guiraffe_geometry::snap::Snap {
                    grid: Some(guiraffe_geometry::snap::Grid::Every(6_000.0)),
                    radius_px: 30.0,
                    targets: false,
                    ..WAVEFORM_SNAP
                },
                cx,
            )
        })
    });
    // A slice dragged near the 18 000 grid line snaps onto it.
    let (from, to) = (h.at(24_000.0, 40.0), h.at(18_400.0, 40.0));
    h.drag(from, to);
    let last = h.take().pop();
    assert!(
        matches!(
            last,
            Some(WaveformEvent::MarkerMoved {
                frame: 18_000,
                committed: true,
                ..
            })
        ),
        "{last:?}"
    );
    // The end marker cannot cross the start.
    let (from, to) = (h.at(42_000.0, 40.0), h.at(1_000.0, 40.0));
    h.drag(from, to);
    let last = h.take().pop();
    assert!(
        matches!(
            last,
            Some(WaveformEvent::MarkerMoved {
                id: MarkerId(2),
                frame: 6_000,
                ..
            })
        ),
        "{last:?}"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn locked_markers_refuse_drags_and_nudges(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let (from, to) = (h.at(30_000.0, 40.0), h.at(33_000.0, 40.0));
    h.drag(from, to);
    let events = h.take();
    assert!(
        events.iter().all(|e| !matches!(
            e,
            WaveformEvent::MarkerMoved { .. } | WaveformEvent::SelectionChanged { .. }
        )),
        "{events:?}"
    );
    assert!(events.contains(&WaveformEvent::MarkerLocked {
        id: MarkerId(6),
        source: Source::Pointer
    }));
    h.vcx.simulate_keystrokes("right");
    assert_eq!(
        h.take(),
        [WaveformEvent::MarkerLocked {
            id: MarkerId(6),
            source: Source::Keyboard
        }]
    );
    // Unlocked by the host, it nudges.
    h.vcx.update(|_, cx| {
        h.view.update(cx, |v, cx| {
            let mut m = v.markers().clone();
            m.markers[5].locked = false;
            v.set_markers(m, cx);
        })
    });
    let step = h.frame_per_px().round() as u64;
    h.vcx.simulate_keystrokes("right");
    assert_eq!(
        h.take(),
        [WaveformEvent::MarkerMoved {
            id: MarkerId(6),
            kind: MarkerKind::Slice,
            frame: 30_000 + step,
            committed: true,
            source: Source::Keyboard,
        }]
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn fade_handles_set_length_and_bend_the_curve(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let fpp = h.frame_per_px();
    // The fade-in handle sits at region start + 4 000, at the top.
    let (from, to) = (h.at(10_000.0, 3.0), h.at(14_000.0, 3.0));
    h.drag(from, to);
    let last = h.take().pop();
    match last {
        Some(WaveformEvent::FadeChanged {
            edge: FadeEdge::In,
            fade,
            committed: true,
            ..
        }) => {
            assert!((fade.frames as f64 - 8_000.0).abs() <= fpp, "{fade:?}");
            assert_eq!(fade.shape, FadeShape::EqualPower, "no vertical move");
        }
        other => panic!("{other:?}"),
    }
    // Dragging the fade-out handle down by 50 px bends it to tension -0.5 and is clamped
    // so it never crosses the fade-in.
    let (from, to) = (h.at(37_000.0, 3.0), h.at(1_000.0, 53.0));
    h.drag(from, to);
    match h.take().pop() {
        Some(WaveformEvent::FadeChanged {
            edge: FadeEdge::Out,
            fade,
            committed: true,
            ..
        }) => {
            assert_eq!(fade.frames, 36_000 - 4_000);
            assert_eq!(fade.shape, FadeShape::Tension(-0.5));
        }
        other => panic!("{other:?}"),
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn crossfade_handle_sets_the_loop_crossfade(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let bottom = f32::from(h.body().size.height) - 3.0;
    let fpp = h.frame_per_px();
    let (from, to) = (h.at(33_000.0, bottom), h.at(30_000.0, bottom));
    h.drag(from, to);
    match h.take().pop() {
        Some(WaveformEvent::LoopCrossfadeChanged {
            frames,
            committed: true,
            ..
        }) => assert!((frames as f64 - 6_000.0).abs() <= fpp, "{frames}"),
        other => panic!("{other:?}"),
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn click_seeks_drag_selects_escape_cancels(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let fpp = h.frame_per_px();
    let p = h.at(21_000.0, 40.0);
    h.vcx.simulate_click(p, Modifiers::default());
    h.vcx.run_until_parked();
    match h.take().as_slice() {
        [WaveformEvent::Seek { frame, .. }] => {
            assert!((*frame as f64 - 21_000.0).abs() <= fpp)
        }
        other => panic!("{other:?}"),
    }
    let (from, to) = (h.at(20_000.0, 40.0), h.at(22_000.0, 40.0));
    h.drag(from, to);
    match h.take().as_slice() {
        [WaveformEvent::SelectionChanged { range: Some(r), .. }] => {
            assert!((r.start as f64 - 20_000.0).abs() <= fpp, "{r:?}");
            assert!((r.end as f64 - 22_000.0).abs() <= fpp, "{r:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(h.vcx.update(|_, cx| h.view.read(cx).selection().is_some()));
    // Escape abandons a marker drag mid-gesture.
    let (from, to) = (h.at(24_000.0, 40.0), h.at(26_000.0, 40.0));
    h.vcx
        .simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    h.vcx
        .simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    h.vcx.simulate_keystrokes("escape");
    h.vcx
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    h.vcx.run_until_parked();
    let events = h.take();
    assert!(
        matches!(events.last(), Some(WaveformEvent::DragCancelled { .. })),
        "{events:?}"
    );
    assert!(!events.iter().any(|e| matches!(
        e,
        WaveformEvent::MarkerMoved {
            committed: true,
            ..
        }
    )));
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn wheel_zooms_at_the_pointer_and_scrolls(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let before = h.vcx.update(|_, cx| h.view.read(cx).axis());
    let p = h.at(24_000.0, 40.0);
    h.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p,
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.0), px(400.0))),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    });
    h.vcx.run_until_parked();
    let zoomed = h.vcx.update(|_, cx| h.view.read(cx).axis());
    assert!(zoomed.scale < before.scale / 2.0, "zoomed in");
    let x = f64::from(f32::from(p.x - h.body().origin.x));
    assert!(
        (zoomed.t(x) - 24_000.0).abs() < 1.0,
        "the pointer's frame stays put"
    );
    assert!(matches!(
        h.take().as_slice(),
        [WaveformEvent::ViewChanged {
            source: Source::Pointer,
            ..
        }]
    ));
    h.vcx.simulate_event(guiraffe_gpui::ScrollEvent {
        position: p,
        delta: guiraffe_gpui::ScrollDelta::Pixels(point(px(0.0), px(-100.0))),
        ..Default::default()
    });
    h.vcx.run_until_parked();
    let scrolled = h.vcx.update(|_, cx| h.view.read(cx).axis());
    assert!((scrolled.start - (zoomed.start + 100.0 * zoomed.scale)).abs() < 1e-6);
    assert_eq!(scrolled.scale, zoomed.scale);
    assert_eq!(h.take().len(), 1, "one ViewChanged for the scroll");
    // Host writes are silent.
    h.vcx
        .update(|_, cx| h.view.update(cx, |v, cx| v.set_axis(before, cx)));
    assert!(h.take().is_empty());
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn slice_list_follows_markers_and_activates_rows(cx: &mut TestAppContext) {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        apply(Default::default(), cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let mut out = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let list = SliceList::new(48_000.0, cx);
        list.update(cx, |l, cx| l.set_markers(&markers(), FRAMES as u64, cx));
        cx.subscribe(&list, move |_, _, e: &SliceListEvent, _| {
            sink.borrow_mut().push(e.clone())
        })
        .detach();
        out = Some(list.clone());
        Root(list.into())
    });
    vcx.run_until_parked();
    let list = out.expect("list");
    let ranges: Vec<_> = vcx.update(|_, cx| {
        list.read(cx)
            .rows()
            .iter()
            .map(|r| r.slice.range.clone())
            .collect()
    });
    assert_eq!(ranges, [6_000..24_000, 24_000..30_000, 30_000..42_000]);
    let row = vcx.debug_bounds("slice-row-1").expect("row 1");
    vcx.simulate_click(row.center(), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        events.borrow().as_slice(),
        [SliceListEvent::Activated {
            index: 1,
            range: 24_000..30_000,
            start_marker: Some(MarkerId(5)),
            source: Source::Pointer,
        }]
    );
    vcx.simulate_keystrokes("down enter");
    assert!(matches!(
        events.borrow().last(),
        Some(SliceListEvent::Activated {
            index: 2,
            source: Source::Keyboard,
            ..
        })
    ));
    // A slice marker removed by the host merges two rows.
    vcx.update(|_, cx| {
        list.update(cx, |l, cx| {
            let mut m = markers();
            m.markers.retain(|m| m.id != MarkerId(5));
            l.set_markers(&m, FRAMES as u64, cx);
        })
    });
    assert_eq!(vcx.update(|_, cx| list.read(cx).rows().len()), 2);
}

struct Scene {
    views: Vec<AnyView>,
}
impl Render for Scene {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(GuiraffeTheme::global(cx).surfaces().border.to_hsla())
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(self.views.iter().enumerate().map(|(i, v)| {
                div()
                    .h(px(match i {
                        0 => 140.,
                        1 => 60.,
                        _ => 70.,
                    }))
                    .w_full()
                    .child(v.clone())
            }))
    }
}

fn build(cx: &mut App) -> Vec<AnyView> {
    let full = WaveformView::new(Some(asset()), cx);
    full.update(cx, |v, cx| {
        v.set_markers(markers(), cx);
        v.set_fades(Some(fades()), cx);
        v.set_selection(Some(20_000..23_000), cx);
        v.set_playhead(Some(27_000));
        v.set_active_marker(Some(MarkerId(5)), cx);
    });
    // Zoomed in on a 2 000-frame window, mono, no RMS layer.
    let samples: Vec<f32> = (0..FRAMES)
        .map(|i| (-(((i % 12_000) as f32) / 2_500.0)).exp() * ((i as f32) * 0.07).sin())
        .collect();
    let mono = Arc::new(WaveformPeaks::from_samples(48_000.0, &[&samples], 4, 4).expect("mono"));
    let zoomed = WaveformView::new(Some(mono), cx);
    zoomed.update(cx, |v, cx| {
        v.set_show_rms(false, cx);
        v.set_axis(
            guiraffe_geometry::axis::Axis::new(1_000.0, 3_000.0, 640.0),
            cx,
        );
    });
    let list = SliceList::new(48_000.0, cx);
    list.update(cx, |l, cx| {
        l.set_markers(&markers(), FRAMES as u64, cx);
        l.set_label(
            Some(MarkerId(5)),
            "Snare",
            guiraffe_core::ColorName::Red,
            cx,
        );
        l.set_selected(Some(0), cx);
    });
    vec![full.into(), zoomed.into(), list.into()]
}

#[test]
fn waveform_editor_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_timeline::init);
        let img = s
            .render(size(px(640.), px(282.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let views = build(cx);
                cx.new(|_| Scene { views })
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let theme = if scheme == Scheme::Light {
            "light"
        } else {
            "dark"
        };
        assert_snapshot(&format!("waveform-{theme}"), &img, &cfg)
            .unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug selector bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_public_hit_test_agrees_with_what_a_press_grabs(cx: &mut TestAppContext) {
    use guiraffe_components::hit::HitTest;
    use guiraffe_timeline::WaveHit;
    let mut h = mount(cx);
    let body = h.body();
    let view = h.view.clone();
    let p = h.at(24_000.0, 40.0);
    let hit = h.vcx.update(|_, cx| view.read(cx).hit(p - body.origin, cx));
    assert_eq!(hit, Some(WaveHit::Marker(MarkerId(5))));
    let fpp = h.frame_per_px();
    // A drag from that point moves that slice (the host owns markers: the view emits).
    h.take();
    let to = p + point(px(20.0), px(0.0));
    h.drag(p, to);
    let moved = h.take().into_iter().any(|e| {
        matches!(e, WaveformEvent::MarkerMoved { id, committed: true, .. } if id == MarkerId(5))
    });
    assert!(moved, "the press grabbed the marker the hit test named");
    let p = h.at(9_000.0, 40.0);
    match h.vcx.update(|_, cx| view.read(cx).hit(p - body.origin, cx)) {
        Some(WaveHit::Sample(f)) => assert!((f as f64 - 9_000.0).abs() <= fpp),
        other => panic!("expected a sample, got {other:?}"),
    }
}

#[guiraffe_gpui::test]
fn a_seek_back_to_the_last_seek_moves_the_playhead(cx: &mut TestAppContext) {
    let mut h = mount(cx);
    let p = h.at(20_000., 60.);
    let view = h.view.clone();
    let cell = h.vcx.update(|_, cx| view.read(cx).playhead_cell());
    h.vcx.simulate_click(p, Modifiers::default());
    let sought = cell.get();
    assert_eq!(
        *h.events.borrow(),
        [WaveformEvent::Seek {
            frame: sought.expect("sought"),
            source: Source::Pointer,
        }]
    );
    for path in ["pointer", "host"] {
        cell.set(Some(40_000));
        let version = cell.version();
        if path == "pointer" {
            h.vcx.simulate_click(p, Modifiers::default());
        } else {
            h.vcx.update(|_, cx| view.read(cx).set_playhead(sought));
        }
        assert_eq!(cell.get(), sought, "{path}");
        assert_eq!(cell.version(), version + 1, "{path}: one write");
    }
}
