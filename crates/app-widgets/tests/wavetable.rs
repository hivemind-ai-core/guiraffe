//! Wavetable: a click and a drag pick frames with their source, the bus picks too, a position
//! change or a table write repaints the frames alone, and goldens of both layouts in both themes.
use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    AnyView, AppContext, Context, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_app_widgets::wavetable::{
    Wavetable, WavetableEvent, WavetableLayout, WavetableOptions,
};
use guiraffe_core::live::{LivePublisher, LiveRing};
use guiraffe_core::{
    GuiraffeTheme, Scheme, apply,
    protocol::{Action, ActionBus, Observe, Source, names},
    widget_value::Value,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Host {
    panels: Vec<AnyView>,
    renders: Rc<RefCell<usize>>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        div()
            .size_full()
            .bg(GuiraffeTheme::global(cx).surfaces().body.to_hsla())
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(
                self.panels
                    .iter()
                    .map(|p| div().w(px(300.)).h(px(140.)).child(p.clone())),
            )
    }
}

/// A table that morphs from a sine to a saw, `frames` frames of `len` samples.
fn morph(frames: usize, len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * len);
    for f in 0..frames {
        let t = if frames > 1 {
            f as f32 / (frames - 1) as f32
        } else {
            0.0
        };
        for i in 0..len {
            let phase = i as f32 / len as f32;
            let sine = (std::f32::consts::TAU * phase).sin();
            let saw = 2.0 * phase - 1.0;
            out.push(0.8 * (sine * (1.0 - t) + saw * t));
        }
    }
    out
}

type Mounted<'a> = (
    gpui_kit::Entity<Wavetable>,
    Rc<RefCell<usize>>,
    Rc<RefCell<Vec<WavetableEvent>>>,
    &'a mut VisualTestContext,
);

fn table_in_window<'a>(
    cx: &'a mut TestAppContext,
    table: &LiveRing<f32>,
    options: WavetableOptions,
) -> Mounted<'a> {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::new(RefCell::new(0));
    let mut view = None;
    let r = renders.clone();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let w = Wavetable::new(table, options, cx);
        view = Some(w.clone());
        Host {
            panels: vec![w.into()],
            renders: r,
        }
    });
    let view = view.expect("wavetable");
    let events = Rc::new(RefCell::new(Vec::new()));
    let e = events.clone();
    vcx.update(|_, cx| {
        cx.subscribe(&view, move |_, ev: &WavetableEvent, _| {
            e.borrow_mut().push(*ev)
        })
        .detach()
    });
    vcx.run_until_parked();
    (view, renders, events, vcx)
}

fn frames_of(events: &[WavetableEvent]) -> Vec<(bool, usize, Source)> {
    events
        .iter()
        .map(|e| match *e {
            WavetableEvent::Picked { frame, source, .. } => (false, frame, source),
            WavetableEvent::PickEnded { frame, source, .. } => (true, frame, source),
        })
        .collect()
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[gpui_kit::test]
fn a_click_and_a_drag_pick_strip_frames(cx: &mut TestAppContext) {
    let table = cx.update(|cx| LiveRing::<f32>::new(16 * 256, cx));
    table.replace(&morph(16, 256));
    let (view, _, events, vcx) = table_in_window(
        cx,
        &table,
        WavetableOptions::default()
            .frame_len(256)
            .layout(WavetableLayout::Strip)
            .cell_width(50.0),
    );
    let b = vcx.debug_bounds("wavetable").expect("wavetable bounds");
    let at = |x: f32| point(b.origin.x + px(x), b.origin.y + px(40.));
    // Cell 2 spans 100..150.
    vcx.simulate_click(at(120.), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        frames_of(&events.borrow()),
        [(false, 2, Source::Pointer), (true, 2, Source::Pointer)]
    );
    events.borrow_mut().clear();
    // The host owns the position: the view did not move itself.
    assert_eq!(vcx.update(|_, cx| view.read(cx).position()), 0.0);

    // A drag from cell 1 to cell 4, with a repeat inside cell 4 that emits nothing.
    vcx.simulate_mouse_down(at(70.), MouseButton::Left, Modifiers::default());
    for x in [130., 180., 230., 235.] {
        vcx.simulate_mouse_move(at(x), Some(MouseButton::Left), Modifiers::default());
    }
    vcx.simulate_mouse_up(at(235.), MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        frames_of(&events.borrow()),
        [
            (false, 1, Source::Pointer),
            (false, 2, Source::Pointer),
            (false, 3, Source::Pointer),
            (false, 4, Source::Pointer),
            (true, 4, Source::Pointer),
        ]
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[gpui_kit::test]
fn a_stacked_pick_walks_back_and_up_and_can_be_fractional(cx: &mut TestAppContext) {
    let table = cx.update(|cx| LiveRing::<f32>::new(9 * 128, cx));
    table.replace(&morph(9, 128));
    let (_, _, events, vcx) = table_in_window(
        cx,
        &table,
        WavetableOptions::default()
            .frame_len(128)
            .depth(0.25, 0.5)
            .snap(false),
    );
    let b = vcx.debug_bounds("wavetable").expect("wavetable bounds");
    // 300 × 140: frame 0's centre at (112.5, 105), frame 8's at (187.5, 35).
    let at = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
    vcx.simulate_click(at(150., 70.), Modifiers::default());
    vcx.simulate_click(at(187.5, 35.), Modifiers::default());
    vcx.simulate_click(at(0., 139.), Modifiers::default());
    vcx.run_until_parked();
    let picked: Vec<f32> = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            WavetableEvent::PickEnded { position, .. } => Some(*position),
            _ => None,
        })
        .collect();
    assert_eq!(picked.len(), 3);
    assert!((picked[0] - 4.0).abs() < 0.1, "the middle: {picked:?}");
    assert!((picked[1] - 8.0).abs() < 0.1, "the back: {picked:?}");
    assert_eq!(picked[2], 0.0, "the front, clamped");
}

#[gpui_kit::test]
fn the_bus_picks_and_a_position_repaints_the_frames_alone(cx: &mut TestAppContext) {
    let table = cx.update(|cx| LiveRing::<f32>::new(256 * 2048, cx));
    table.replace(&morph(256, 2048));
    let (view, host_renders, events, vcx) =
        table_in_window(cx, &table, WavetableOptions::default());
    let before = (
        *host_renders.borrow(),
        vcx.update(|_, cx| view.read(cx).frame_renders()),
    );
    for p in [10.0, 10.5, 200.25] {
        vcx.update(|_, cx| view.update(cx, |w, cx| w.set_position(p, cx)));
        vcx.run_until_parked();
    }
    // The same position again is not a change.
    vcx.update(|_, cx| view.update(cx, |w, cx| w.set_position(200.25, cx)));
    vcx.run_until_parked();
    let after = (
        *host_renders.borrow(),
        vcx.update(|_, cx| view.read(cx).frame_renders()),
    );
    assert_eq!(after.1 - before.1, 3, "one repaint per new position");
    assert_eq!(after.0, before.0, "the host never renders");
    // The table was decimated once, to the frame width, and never again.
    let (frames, width, rebuilds) = vcx
        .update(|_, cx| {
            view.read(cx)
                .columns(|c| (c.frames(), c.width(), c.rebuilds()))
        })
        .expect("columns");
    assert_eq!((frames, width, rebuilds), (256, 225, 1));
    vcx.update(|_, cx| {
        table.replace(&morph(256, 2048));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).columns(|c| c.rebuilds())),
        Some(2),
        "a new table rebuilds"
    );
    assert!(events.borrow().is_empty(), "host writes emit nothing");

    let id = vcx.update(|window, cx| Wavetable::register(&view, "osc1/table", window, cx));
    vcx.update(|window, cx| {
        let set = Action {
            name: names::SET_VALUE.into(),
            payload: Value::from(41.6),
        };
        assert!(ActionBus::dispatch(id, &set, Source::Script, window, cx).is_ok());
        let bad = Action {
            name: names::SET_VALUE.into(),
            payload: Value::Null,
        };
        assert!(ActionBus::dispatch(id, &bad, Source::Script, window, cx).is_err());
    });
    assert_eq!(
        *events.borrow(),
        [
            WavetableEvent::Picked {
                position: 42.0,
                frame: 42,
                source: Source::Script
            },
            WavetableEvent::PickEnded {
                position: 42.0,
                frame: 42,
                source: Source::Script
            },
        ]
    );
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).snapshot(cx).value),
        Some(Value::from(200.25))
    );
}

#[gpui_kit::test]
fn host_setters_need_no_window_and_a_dropped_view_detaches(cx: &mut TestAppContext) {
    let table = cx.update(|cx| LiveRing::<f32>::new(64, cx));
    let view =
        cx.update(|cx| Wavetable::new(&table, WavetableOptions::default().frame_len(16), cx));
    cx.update(|cx| {
        view.update(cx, |w, cx| {
            w.set_position(2.5, cx);
            w.set_layout(WavetableLayout::Strip, cx);
            w.scroll_to(3, cx);
        })
    });
    assert_eq!(cx.update(|cx| view.read(cx).position()), 2.5);
    assert_eq!(cx.update(|cx| table.watchers(cx)), 1);
    drop(view);
    cx.update(|_| ());
    assert_eq!(
        cx.update(|cx| table.watchers(cx)),
        0,
        "released with its view"
    );
}

fn snapshot(name: &str, build: impl Fn(&mut gpui_kit::App) -> Vec<AnyView> + Copy + 'static) {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_timeline::init);
        let img = s
            .render(size(px(316.), px(310.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let panels = build(cx);
                cx.new(|_| Host {
                    panels,
                    renders: Rc::default(),
                })
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let theme = if scheme == Scheme::Light {
            "light"
        } else {
            "dark"
        };
        assert_snapshot(&format!("{name}-{theme}"), &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[test]
fn wavetable_stacked_and_strip_light_and_dark() {
    snapshot("wavetable", |cx| {
        let table = LiveRing::new(32 * 2048, cx);
        table.replace(&morph(32, 2048));
        let stacked = Wavetable::new(&table, WavetableOptions::default(), cx);
        stacked.update(cx, |w, cx| w.set_position(12.5, cx));
        let strip = Wavetable::new(
            &table,
            WavetableOptions::default()
                .layout(WavetableLayout::Strip)
                .cell_width(60.0),
            cx,
        );
        strip.update(cx, |w, cx| w.set_position(2.25, cx));
        vec![stacked.into(), strip.into()]
    });
}
