//! A DopeSheet's expanded curve lanes with a host segment evaluator and value axis (#257):
//! the lane draws, hit-tests and previews drags through the host's curve, labels values in
//! the host's units, and samples the curve only when it changes.
use std::{cell::Cell, rc::Rc};

use guiraffe_components::hit::HitTest;
use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_geometry::axis::{Axis, TimeFormat, ValueAxis};
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Point,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};
use guiraffe_timeline::{
    BuiltinEase, CurveHit, CurveLane, CurveView, Interp, Key, SegmentCurve,
    dope_sheet::{
        ChannelId, DopeChannel, DopeDoc, DopeKey, DopeSheet, KeyRef, LANE_H, NAME_W, NumberFormat,
        ROW_H, RULER_H, ValueBounds, dope_store,
    },
};

/// Ease In as `u⁴` (the built-in is `u²` at the default tension), counting its calls.
#[derive(Default)]
struct Quartic {
    calls: Cell<usize>,
}

impl SegmentCurve for Quartic {
    fn value(&self, a: &Key, b: &Key, t: f64) -> f64 {
        self.calls.set(self.calls.get() + 1);
        if a.interp != Interp::EaseIn || b.t <= a.t {
            return BuiltinEase.value(a, b, t);
        }
        let u = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
        a.v + (b.v - a.v) * u.powi(4)
    }
}

/// Normalised 0..1 values that read as 20 Hz .. 20 kHz.
struct Hertz;

impl ValueAxis for Hertz {
    fn to_axis(&self, v: f64) -> f64 {
        v
    }
    fn from_axis(&self, a: f64) -> f64 {
        a
    }
    fn label(&self, v: f64, out: &mut String) {
        out.clear();
        let hz = 20.0 * 1000f64.powf(v);
        if hz >= 1000.0 {
            out.push_str(&format!("{:.1} kHz", hz / 1000.0));
        } else {
            out.push_str(&format!("{hz:.0} Hz"));
        }
    }
}

/// One value channel (10) easing in from 0 to 10 over 0..2 s, then linear to 4 at 3 s.
fn doc() -> DopeDoc {
    let mut channel = DopeChannel::value(
        10,
        "Cutoff",
        vec![
            DopeKey::new(1, 0.0, 0.0, Interp::EaseIn),
            DopeKey::new(2, 2.0, 10.0, Interp::Linear),
            DopeKey::new(3, 3.0, 4.0, Interp::Linear),
        ],
        ValueBounds::new(0.0, 10.0),
    );
    channel.format = NumberFormat::new(1, "dB");
    DopeDoc::new(vec![channel])
}

struct Root(Entity<DopeSheet>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

struct Mounted<'a> {
    sheet: Entity<DopeSheet>,
    vcx: &'a mut VisualTestContext,
}

impl Mounted<'_> {
    fn lane(&mut self) -> Entity<CurveView> {
        self.vcx.update(|_, cx| {
            self.sheet
                .read(cx)
                .lane_view(ChannelId(10))
                .cloned()
                .expect("an expanded lane")
        })
    }
    /// Lane-body-local pixel of `(t, v)`.
    fn local(&mut self, t: f64, v: f64) -> (f64, f64) {
        let lane = self.lane();
        self.vcx.update(|_, cx| {
            let l = lane.read(cx);
            (l.axis().x(t), l.axis_map().y(v))
        })
    }
    /// Window position of `(t, v)` in the lane.
    fn at(&mut self, t: f64, v: f64) -> Point<Pixels> {
        let body = self.vcx.debug_bounds("curve-body").expect("lane body");
        let (x, y) = self.local(t, v);
        body.origin + point(px(x as f32), px(y as f32))
    }
    fn hit(&mut self, t: f64, v: f64) -> Option<CurveHit> {
        let (x, y) = self.local(t, v);
        let lane = self.lane();
        self.vcx
            .update(|_, cx| lane.read(cx).hit(point(px(x as f32), px(y as f32)), cx))
    }
}

fn mount(cx: &mut TestAppContext, lane: CurveLane) -> Mounted<'_> {
    mount_with(cx, lane, true)
}

fn mount_with(cx: &mut TestAppContext, lane: CurveLane, expand: bool) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_gpui::component::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
    });
    let mut sheet = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let store = dope_store(doc(), 50, cx);
        let s = DopeSheet::with_store(store, TimeFormat::Seconds, 8.0, cx);
        // (Fitted at the first width; 8 s keeps 0..3 s in view after the resize.)
        s.update(cx, |s, cx| {
            s.set_curve_lane(ChannelId(10), Some(lane), cx);
            s.set_expanded(ChannelId(10), expand, cx);
        });
        sheet = Some(s.clone());
        Root(s)
    });
    vcx.simulate_resize(size(px(1000.), px(400.)));
    vcx.run_until_parked();
    Mounted {
        sheet: sheet.expect("mounted"),
        vcx,
    }
}

#[test]
fn a_lane_window_defaults_to_the_channel_bounds() {
    let doc = doc();
    let Some(channel) = doc.channel(ChannelId(10)) else {
        panic!("channel 10");
    };
    assert_eq!(CurveLane::default().window(channel), (0.0, 10.0));
    assert_eq!(
        CurveLane::default().with_range(-2.0, 12.0).window(channel),
        (-2.0, 12.0)
    );
    for bad in [(1.0, 1.0), (f64::NAN, 1.0), (0.0, f64::INFINITY)] {
        assert_eq!(
            CurveLane::default()
                .with_range(bad.0, bad.1)
                .window(channel),
            (0.0, 10.0),
            "{bad:?} falls back"
        );
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_custom_ease_is_what_the_lane_evaluates_and_hit_tests(cx: &mut TestAppContext) {
    let host = Rc::new(Quartic::default());
    let mut m = mount(cx, CurveLane::default().with_segments(host.clone()));
    let lane = m.lane();
    // Halfway through the ease: the host's u⁴ gives 0.625, the built-in u² 2.5.
    let value = m.vcx.update(|_, cx| lane.read(cx).value_at(1.0));
    assert!((value - 0.625).abs() < 1e-9, "{value}");
    assert_eq!(
        m.hit(1.0, 0.625),
        Some(CurveHit::Segment { curve: 0, key: 0 }),
        "the line is where the host evaluates"
    );
    assert_eq!(
        m.hit(1.0, 2.5),
        Some(CurveHit::Empty),
        "not where the built-in ease would be"
    );
    // Without a host evaluator the lane is back on the built-in ease.
    m.vcx.update(|_, cx| {
        m.sheet
            .update(cx, |s, cx| s.set_curve_lane(ChannelId(10), None, cx))
    });
    m.vcx.run_until_parked();
    assert_eq!(
        m.hit(1.0, 2.5),
        Some(CurveHit::Segment { curve: 0, key: 0 })
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_drag_previews_through_the_host_curve_and_samples_only_on_edit(cx: &mut TestAppContext) {
    let host = Rc::new(Quartic::default());
    // Padded so the dragged key (at the top of the bounds) is inside the lane.
    let lane = CurveLane::default()
        .with_segments(host.clone())
        .with_range(-2.0, 12.0);
    let mut m = mount(cx, lane);
    let lane = m.lane();
    let sampled = host.calls.get();
    assert!(sampled > 0, "the lane drew through the host");
    // Repaints without an edit replay the cached polyline: no evaluation.
    for _ in 0..3 {
        m.vcx.update(|_, cx| lane.update(cx, |_, cx| cx.notify()));
        m.vcx.run_until_parked();
    }
    assert_eq!(host.calls.get(), sampled, "nothing sampled per frame");
    // Drag the eased segment's end key from 10 down to 6, and hold it there.
    let from = m.at(2.0, 10.0);
    let to = m.at(2.0, 6.0);
    m.vcx.simulate_mouse_move(from, None, Modifiers::none());
    m.vcx
        .simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    m.vcx
        .simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    m.vcx.run_until_parked();
    let moved = m.vcx.update(|_, cx| lane.read(cx).curve().keys()[1].v);
    assert!((moved - 6.0).abs() < 0.1, "previewed at {moved}");
    assert!(
        host.calls.get() > sampled,
        "the preview re-sampled the host"
    );
    // The preview's line is the host's u⁴ to the moved key: 0.0625 of the way at 1 s.
    let expected = moved * 0.0625;
    let value = m.vcx.update(|_, cx| lane.read(cx).value_at(1.0));
    assert!((value - expected).abs() < 1e-6, "{value} vs {expected}");
    assert_eq!(
        m.hit(1.0, expected),
        Some(CurveHit::Segment { curve: 0, key: 0 })
    );
    m.vcx
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    m.vcx.run_until_parked();
    let committed = m.vcx.update(|_, cx| {
        m.sheet
            .read(cx)
            .doc(cx)
            .key(KeyRef::new(10, 2))
            .map(|k| k.key.v)
    });
    assert!(
        committed.is_some_and(|v| (v - moved).abs() < 1e-6),
        "the release commits the preview: {committed:?} vs {moved}"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_host_axis_sets_the_window_and_labels_in_its_units(cx: &mut TestAppContext) {
    let mut m = mount(cx, CurveLane::default());
    let lane = m.lane();
    let label = |m: &mut Mounted, v: f64| {
        m.vcx.update(|_, cx| {
            let mut out = String::new();
            lane.read(cx).axis_map().label(v, &mut out);
            out
        })
    };
    // By default the lane reads in the channel's own format, unit included.
    assert_eq!(label(&mut m, 2.0), "2.0 dB");
    let window = m.vcx.update(|_, cx| lane.read(cx).value_window());
    assert_eq!(window, (0.0, 10.0));
    m.vcx.update(|_, cx| {
        m.sheet.update(cx, |s, cx| {
            s.set_curve_lane(
                ChannelId(10),
                Some(
                    CurveLane::default()
                        .with_axis(Rc::new(Hertz))
                        .with_range(0.0, 1.0),
                ),
                cx,
            )
        })
    });
    m.vcx.run_until_parked();
    assert_eq!(label(&mut m, 0.0), "20 Hz");
    assert_eq!(label(&mut m, 1.0), "20.0 kHz");
    let window = m.vcx.update(|_, cx| lane.read(cx).value_window());
    assert_eq!(window, (0.0, 1.0), "the host range replaces the bounds");
    // A key at 0.5 sits halfway up the lane.
    let (_, y) = m.local(2.0, 0.5);
    let height = m
        .vcx
        .debug_bounds("curve-body")
        .map(|b| f64::from(f32::from(b.size.height)))
        .unwrap_or_default();
    assert!((y - height / 2.0).abs() < 1.0, "{y} of {height}");
}

/// A custom-eased lane labelled in Hz: the drawn line follows the host's curve, not the
/// built-in ease.
#[test]
fn a_custom_eased_lane_with_unit_labels() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    let mut s = Snapshotter::new()
        .unwrap_or_else(|e| panic!("{e}"))
        .with_setup(guiraffe_gpui::component::init);
    let width = 640.0;
    let length = 3.0;
    let keys = [
        Key::new(0.0, 0.1, Interp::EaseIn),
        Key::new(1.5, 0.9, Interp::EaseOut),
        Key::new(3.0, 0.2, Interp::Linear),
    ];
    let img = s
        .render(
            size(px(width), px(RULER_H + ROW_H + LANE_H + 12.)),
            move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme: Scheme::Light,
                        ..Default::default()
                    },
                    cx,
                );
                guiraffe_timeline::init(cx);
                let channel = DopeChannel::value(
                    1,
                    "Cutoff",
                    keys.iter()
                        .enumerate()
                        .map(|(i, k)| DopeKey::new(i as u64 + 1, k.t, k.v, k.interp))
                        .collect(),
                    ValueBounds::new(0.0, 1.0),
                );
                let store = dope_store(DopeDoc::new(vec![channel]), 10, cx);
                let sheet = DopeSheet::with_store(store, TimeFormat::Seconds, length, cx);
                sheet.update(cx, |s, cx| {
                    s.set_default_curve_lane(
                        CurveLane::default()
                            .with_segments(Rc::new(Quartic::default()))
                            .with_axis(Rc::new(Hertz)),
                        cx,
                    );
                    s.set_expanded(ChannelId(1), true, cx);
                });
                cx.new(|_| Root(sheet))
            },
        )
        .unwrap_or_else(|e| panic!("{e:#}"));
    assert_snapshot("dope-lane/custom-ease-light", &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    // The trace sits on the host's curve: sample the lane's columns in the eased segments.
    let mut axis = Axis::new(0.0, length, f64::from(width - NAME_W));
    axis.fit(0.0, length, 0.03);
    let scale = img.width() as f64 / f64::from(width);
    let top = f64::from(RULER_H + ROW_H);
    let y_of = |v: f64| (top + (1.0 - v) * f64::from(LANE_H)) * scale;
    let ink = |p: &image::Rgba<u8>| i32::from(p[2]) - i32::from(p[0]) > 80;
    let host = Quartic::default();
    for t in [0.5, 0.75, 1.0, 1.2] {
        let host_v = guiraffe_timeline::eval_with(&keys, &host, t);
        let builtin_v = guiraffe_timeline::eval_with(&keys, &BuiltinEase, t);
        let x = ((f64::from(NAME_W) + axis.x(t)) * scale).round() as u32;
        let near = |v: f64| {
            let y = y_of(v);
            (0..img.height())
                .filter(|row| ink(img.get_pixel(x, *row)))
                .map(|row| (f64::from(row) - y).abs())
                .fold(f64::INFINITY, f64::min)
        };
        assert!(
            near(host_v) <= 2.5 * scale,
            "t={t}: drawn {} device px from the host value",
            near(host_v)
        );
        assert!(
            near(builtin_v) > 6.0 * scale,
            "t={t}: a line where the built-in ease would be"
        );
        // The collapsed row's mini-curve above the lane follows the same host curve.
        let row_y =
            |v: f64| (f64::from(RULER_H) + 4.0 + (1.0 - v) * f64::from(ROW_H - 8.0)) * scale;
        let orange = |p: &image::Rgba<u8>| i32::from(p[0]) - i32::from(p[2]) > 80;
        let row_near = |v: f64| {
            let y = row_y(v);
            (0..(f64::from(RULER_H + ROW_H) * scale) as u32)
                .filter(|row| orange(img.get_pixel(x, *row)))
                .map(|row| (f64::from(row) - y).abs())
                .fold(f64::INFINITY, f64::min)
        };
        assert!(
            row_near(host_v) <= 2.0 * scale,
            "t={t}: the row is {} device px from the host value",
            row_near(host_v)
        );
    }
}

#[guiraffe_gpui::test]
fn a_collapsed_row_draws_through_the_host_and_samples_only_on_edit(cx: &mut TestAppContext) {
    let host = Rc::new(Quartic::default());
    let m = mount_with(cx, CurveLane::default().with_segments(host.clone()), false);
    let sampled = host.calls.get();
    assert!(sampled > 0, "the row's mini-curve drew through the host");
    for _ in 0..3 {
        m.vcx
            .update(|_, cx| m.sheet.update(cx, |_, cx| cx.notify()));
        m.vcx.run_until_parked();
    }
    assert_eq!(host.calls.get(), sampled, "nothing sampled per frame");
    // An edit re-samples once.
    m.vcx.update(|_, cx| {
        m.sheet.update(cx, |s, cx| {
            let mut keys: Vec<Key> = s
                .doc(cx)
                .channel(ChannelId(10))
                .map(|c| c.curve.keys().iter().map(|k| k.key).collect())
                .unwrap_or_default();
            keys[1].v = 6.0;
            s.perform(
                guiraffe_timeline::dope_sheet::DopeAction::SetCurve {
                    channel: ChannelId(10),
                    keys,
                },
                cx,
            )
            .ok();
        })
    });
    m.vcx.run_until_parked();
    let after_edit = host.calls.get();
    assert!(after_edit > sampled, "the edit re-sampled the host");
    m.vcx
        .update(|_, cx| m.sheet.update(cx, |_, cx| cx.notify()));
    m.vcx.run_until_parked();
    assert_eq!(host.calls.get(), after_edit);
}
