//! Meter (a one-cell MeterBank): snapshots in both themes, the clip latch through a click and the bus, and decay
//! that continues on its own after the host stops feeding.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::{
    ClipReset, Level, MeterBank, MeterLevels, MeterOptions, ScaleSide, meter::RESET_CLIP,
};
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_core::{
    GuiraffeTheme, Scheme, apply,
    protocol::{ActionBus, Source},
};
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, MouseButton, ParentElement, Render, Styled,
    TestAppContext, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// The level cell of a bank of one.
fn one(meter: &Entity<MeterBank>, cx: &guiraffe_gpui::App) -> LiveCell<MeterLevels> {
    meter.read(cx).level_cell(0).expect("a bank of one")
}

struct Row(Vec<Entity<MeterBank>>);
impl Render for Row {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(16.))
            .children(self.0.iter().cloned())
    }
}

/// Mono and stereo, a clipped meter, gain reduction, horizontal with LUFS.
fn wall(cx: &mut guiraffe_gpui::App) -> Vec<Entity<MeterBank>> {
    let end = ScaleSide::End;
    let mono = MeterBank::new(1, MeterOptions::default().with_scale(end), cx);
    let stereo = MeterBank::new(1, MeterOptions::stereo().with_scale(end), cx);
    let clipped = MeterBank::new(1, MeterOptions::stereo().with_scale(end), cx);
    let gr = MeterBank::new(
        1,
        MeterOptions::default().gain_reduction(20.0).with_scale(end),
        cx,
    );
    let horizontal = MeterBank::new(
        1,
        MeterOptions::stereo()
            .horizontal()
            .with_lufs()
            .with_scale(end),
        cx,
    );
    let feeds: Vec<_> = [&mono, &stereo, &clipped, &gr, &horizontal]
        .iter()
        .map(|m| one(m, cx))
        .collect();
    feeds[0].store(MeterLevels::mono(Level::new(-18.0, -24.0)));
    feeds[1].store(MeterLevels::stereo(
        Level::new(-8.0, -14.0),
        Level::new(-3.0, -10.0),
    ));
    feeds[2].store(MeterLevels::stereo(
        Level::new(1.0, -4.0),
        Level::new(-2.0, -6.0),
    ));
    feeds[3].store(MeterLevels::gain_reduction(6.0));
    feeds[4].store(MeterLevels::stereo(
        Level::new(-12.0, -20.0),
        Level::new(-5.0, -11.0),
    ));
    if let Some(lufs) = horizontal.read(cx).lufs_cell(0) {
        lufs.set(Some(-14.23));
    }
    vec![mono, stereo, clipped, gr, horizontal]
}

#[test]
fn meters_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render(size(px(520.), px(220.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let meters = wall(cx);
                cx.new(|_| Row(meters))
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "meter-light"
        } else {
            "meter-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_clip_latch_resets_by_click_and_by_bus_action(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut meters = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let wall = vec![MeterBank::new(1, MeterOptions::stereo(), cx)];
        meters = Some(wall.clone());
        Row(wall)
    });
    let meter = meters.and_then(|m| m.into_iter().next()).expect("meter");
    let resets = Rc::new(RefCell::new(0));
    let r = resets.clone();
    vcx.update(|_, cx| {
        cx.subscribe(&meter, move |_, _: &ClipReset, _| *r.borrow_mut() += 1)
            .detach()
    });
    let feed = vcx.update(|_, cx| one(&meter, cx));
    let clip = |vcx: &mut guiraffe_gpui::VisualTestContext| {
        vcx.update(|_, cx| {
            feed.store(MeterLevels::stereo(
                Level::new(0.5, -3.0),
                Level::new(-10.0, -12.0),
            ));
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
        assert!(
            vcx.update(|_, cx| meter.read(cx).clipped(0)),
            "latched at 0 dBFS"
        );
    };
    clip(vcx);
    // A click in the clip area (the top 12 px) resets.
    let bars = vcx
        .update(|_, cx| meter.read(cx).bars_bounds())
        .expect("bars");
    let top = guiraffe_gpui::point(bars.center().x, bars.origin.y + px(4.));
    vcx.simulate_click(top, Default::default());
    vcx.run_until_parked();
    assert!(
        !vcx.update(|_, cx| meter.read(cx).clipped(0)),
        "a click resets"
    );
    assert_eq!(*resets.borrow(), 1);

    clip(vcx);
    let id = vcx.update(|window, cx| MeterBank::register(&meter, "mix/master", window, cx));
    vcx.update(|window, cx| {
        let action = guiraffe_core::protocol::Action {
            name: RESET_CLIP.into(),
            payload: guiraffe_core::widget_value::Value::Null,
        };
        assert!(ActionBus::dispatch_in(id, &action, Source::Shortcut, window, cx).is_ok());
    });
    assert!(
        !vcx.update(|_, cx| meter.read(cx).clipped(0)),
        "the bus resets"
    );
    assert_eq!(*resets.borrow(), 2);
    let _ = MouseButton::Left;
}

#[guiraffe_gpui::test]
fn decay_continues_after_the_host_stops_feeding(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut meters = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let wall = vec![MeterBank::new(1, MeterOptions::default(), cx)];
        meters = Some(wall.clone());
        Row(wall)
    });
    let meter = meters.and_then(|m| m.into_iter().next()).expect("meter");
    let feed = vcx.update(|_, cx| one(&meter, cx));
    vcx.update(|_, cx| {
        feed.store(MeterLevels::mono(Level::new(-6.0, -12.0)));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    feed.store(MeterLevels::mono(Level::SILENT));
    let peak = |vcx: &mut guiraffe_gpui::VisualTestContext| {
        vcx.update(|_, cx| meter.read(cx).channel_states(0).expect("meter 0")[0])
    };
    let start = peak(vcx);
    // No more publishes: the bars ask for animation frames themselves.
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    vcx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    vcx.run_until_parked();
    let later = peak(vcx);
    assert_eq!(start.rms, -12.0);
    assert_eq!(
        later.rms,
        f32::NEG_INFINITY,
        "the bars re-rendered on their own animation frame and read the silent cell"
    );
}

struct Resizable {
    meter: Entity<MeterBank>,
    length: f32,
    renders: Rc<RefCell<usize>>,
}
impl Render for Resizable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        div()
            .w(px(60.))
            .h(px(self.length))
            .child(self.meter.clone())
    }
}

#[guiraffe_gpui::test]
fn a_filling_meter_follows_its_container_without_parent_renders(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let renders = Rc::new(RefCell::new(0));
    let r = renders.clone();
    let (host, vcx) = cx.add_window_view(move |_, cx| Resizable {
        meter: MeterBank::new(1, MeterOptions::stereo().fill(), cx),
        length: 90.,
        renders: r,
    });
    vcx.run_until_parked();
    let bars = |vcx: &mut guiraffe_gpui::VisualTestContext| {
        let meter = vcx.update(|_, cx| host.read(cx).meter.clone());
        let bounds = vcx.update(|_, cx| meter.read(cx).bars_bounds());
        f32::from(bounds.expect("bars").size.height)
    };
    assert_eq!(bars(vcx), 90.);
    vcx.update(|_, cx| {
        host.update(cx, |h, cx| {
            h.length = 210.;
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert_eq!(bars(vcx), 210., "the bar fills the resized container");
    // Filling adds no parent renders: feeding costs the parent what a fixed meter's does
    // (none).
    let parent_renders = |vcx: &mut guiraffe_gpui::VisualTestContext, host: &Entity<Resizable>| {
        let renders = vcx.update(|_, cx| host.read(cx).renders.clone());
        let before = *renders.borrow();
        let meter = vcx.update(|_, cx| host.read(cx).meter.clone());
        let feed = vcx.update(|_, cx| one(&meter, cx));
        for i in 0..3 {
            vcx.update(|_, cx| {
                feed.store(MeterLevels::stereo(
                    Level::new(-20.0 + i as f32, -30.0),
                    Level::new(-18.0, -28.0),
                ));
                LivePublisher::publish(cx);
            });
            vcx.run_until_parked();
        }
        *renders.borrow() - before
    };
    let filling = parent_renders(vcx, &host);
    vcx.update(|_, cx| {
        let fixed = MeterBank::new(1, MeterOptions::stereo(), cx);
        host.update(cx, |h, cx| {
            h.meter = fixed;
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert_eq!(parent_renders(vcx, &host), filling);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn lufs_readouts_and_the_scale_are_options_on_any_bank(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut banks = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let options = MeterOptions::stereo()
            .with_lufs()
            .with_scale(ScaleSide::Start);
        let wall = vec![
            MeterBank::new(3, options.clone(), cx),
            MeterBank::new(1, MeterOptions::default(), cx),
        ];
        banks = Some(wall.clone());
        Row(wall)
    });
    let banks = banks.expect("banks");
    let (three, plain) = (banks[0].clone(), banks[1].clone());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let bank = three.read(cx);
        assert_eq!(
            bank.scale_side(),
            Some(ScaleSide::Start),
            "from the options"
        );
        assert!(
            (0..3).all(|i| bank.lufs_readout(i).is_some()),
            "one per meter"
        );
        assert!(bank.lufs_readout(3).is_none());
        let plain = plain.read(cx);
        assert_eq!(plain.scale_side(), None, "no scale unless asked");
        assert!(plain.lufs_readout(0).is_none(), "no readout unless asked");
    });
    // Each meter's feed drives its own readout and its own bars.
    let feeds = vcx.update(|_, cx| MeterBank::level_cells(&three, cx));
    assert_eq!(feeds.len(), 3);
    vcx.update(|_, cx| {
        if let Some(lufs) = three.read(cx).lufs_cell(1) {
            lufs.set(Some(-14.23));
        }
        feeds[2].store(MeterLevels::stereo(
            Level::new(1.0, -3.0),
            Level::new(-9.0, -12.0),
        ));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let bank = three.read(cx);
        assert!(!bank.clipped(0) && !bank.clipped(1) && bank.clipped(2));
    });
    let scale = vcx
        .debug_bounds("level-scale")
        .expect("the bank's scale is drawn");
    let bars = vcx
        .update(|_, cx| three.read(cx).bars_bounds())
        .expect("bars");
    assert!(
        scale.origin.x < bars.origin.x,
        "the scale sits at the start"
    );
}
