//! MeterBank as a self-repainting block (#283): a level write repaints the bank alone (zero
//! host renders), the release animates on its own and then goes idle, the clip latch lights
//! with an event and resets, and the hover readout appears and follows the value live.
use std::{cell::RefCell, rc::Rc};

use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use guiraffe_components::{
    Ballistics, ClipLatched, ClipReset, Level, MeterBank, MeterLevels, MeterOptions, ScaleSide,
};
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_core::{GuiraffeTheme, Scheme, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// A sibling view that counts its renders.
struct Counter(Rc<RefCell<usize>>);
impl Render for Counter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.0.borrow_mut() += 1;
        div().w(px(20.)).h(px(20.))
    }
}

/// The host: a bank and a sibling, counting its own renders.
struct Host {
    bank: Entity<MeterBank>,
    sibling: Entity<Counter>,
    renders: Rc<RefCell<usize>>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(10.))
            .flex()
            .gap(px(10.))
            .child(self.bank.clone())
            .child(self.sibling.clone())
    }
}

struct Mounted {
    host: Entity<Host>,
    bank: Entity<MeterBank>,
    host_renders: Rc<RefCell<usize>>,
    sibling_renders: Rc<RefCell<usize>>,
}

fn mount(cx: &mut TestAppContext, options: MeterOptions) -> (Mounted, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let host_renders = Rc::new(RefCell::new(0));
    let sibling_renders = Rc::new(RefCell::new(0));
    let (h, s) = (host_renders.clone(), sibling_renders.clone());
    let (host, vcx) = cx.add_window_view(move |_, cx| Host {
        bank: MeterBank::new(3, options, cx),
        sibling: cx.new(|_| Counter(s)),
        renders: h,
    });
    vcx.run_until_parked();
    let bank = vcx.update(|_, cx| host.read(cx).bank.clone());
    (
        Mounted {
            host,
            bank,
            host_renders,
            sibling_renders,
        },
        vcx,
    )
}

fn cell(bank: &Entity<MeterBank>, key: u64, vcx: &mut VisualTestContext) -> LiveCell<MeterLevels> {
    vcx.update(|_, cx| bank.read(cx).level_cell(key as _).expect("meter"))
}

fn publish(feed: &LiveCell<MeterLevels>, level: Level, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        feed.store(MeterLevels::mono(level));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
}

fn renders(m: &Mounted) -> (usize, usize) {
    (*m.host_renders.borrow(), *m.sibling_renders.borrow())
}

#[guiraffe_gpui::test]
fn a_level_write_repaints_the_meter_alone(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, MeterOptions::default());
    let before = renders(&m);
    let feed = cell(&m.bank, 1, vcx);
    for i in 0..4 {
        let db = -30.0 + 6.0 * i as f32;
        publish(&feed, Level::new(db, db - 6.0), vcx);
        let shown = vcx.update(|_, cx| m.bank.read(cx).readout(1).expect("meter 1"));
        assert_eq!(shown.level[0], db, "the bank repainted with the new input");
    }
    assert_eq!(
        renders(&m),
        before,
        "publishing renders neither the host nor its siblings"
    );
    let _ = &m.host;
}

#[guiraffe_gpui::test]
fn the_release_animates_without_input_then_goes_idle(cx: &mut TestAppContext) {
    let options = MeterOptions {
        ballistics: Ballistics::default()
            .with_times(0.0, 0.5)
            .with_hold(0.5, 40.0),
        ..MeterOptions::default()
    };
    let (m, vcx) = mount(cx, options);
    let feed = cell(&m.bank, 0, vcx);
    publish(&feed, Level::new(-6.0, -12.0), vcx);
    assert!(vcx.update(|_, cx| m.bank.read(cx).is_animating()));
    let before = renders(&m);
    let level = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| m.bank.read(cx).readout(0).expect("meter 0").level[0])
    };
    let mut last = level(vcx);
    let mut frames = 0;
    // No more writes: the bank asks for its own frames until everything is at rest.
    while vcx.update(|_, cx| m.bank.read(cx).is_animating()) {
        frames += 1;
        assert!(frames < 50, "the release must end");
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
        let now = level(vcx);
        assert!(now <= last, "the bar only falls: {now} after {last}");
        last = now;
    }
    // 54 dB at 40 dB/s takes 0.5 s release; the hold tick 0.5 s + 54/40 s.
    assert!((15..=25).contains(&frames), "{frames} frames to rest");
    assert!(last <= -60.0, "released to the floor: {last}");
    assert_eq!(renders(&m), before, "the release renders no host");
}

#[guiraffe_gpui::test]
fn the_clip_light_latches_with_an_event_until_reset(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, MeterOptions::default());
    let latched = Rc::new(RefCell::new(Vec::new()));
    let resets = Rc::new(RefCell::new(0));
    let (l, r) = (latched.clone(), resets.clone());
    vcx.update(|_, cx| {
        cx.subscribe(&m.bank, move |_, e: &ClipLatched, _| {
            l.borrow_mut().push(e.key)
        })
        .detach();
        cx.subscribe(&m.bank, move |_, _: &ClipReset, _| *r.borrow_mut() += 1)
            .detach();
    });
    let feed = cell(&m.bank, 2, vcx);
    publish(&feed, Level::new(0.4, -3.0), vcx);
    publish(&feed, Level::new(1.0, -3.0), vcx);
    publish(&feed, Level::new(-30.0, -40.0), vcx);
    let clipped = |vcx: &mut VisualTestContext| vcx.update(|_, cx| m.bank.read(cx).clipped(2));
    assert!(clipped(vcx), "latched after the input drops");
    assert_eq!(
        *latched.borrow(),
        vec![2],
        "one event when the light comes on"
    );
    assert!(!vcx.update(|_, cx| m.bank.read(cx).clipped(0)));
    // A click in its clip area resets it.
    let bars = vcx
        .update(|_, cx| m.bank.read(cx).bars_bounds())
        .expect("bars");
    let meter = vcx.update(|_, cx| m.bank.read(cx).options().thickness) + 6.0;
    let top = point(
        bars.origin.x + px(2.0 * meter + 4.0),
        bars.origin.y + px(4.),
    );
    vcx.simulate_click(top, Modifiers::default());
    vcx.run_until_parked();
    assert!(!clipped(vcx), "a click resets");
    assert_eq!(*resets.borrow(), 1);
    // It lights again, then resets in code.
    publish(&feed, Level::new(0.5, -3.0), vcx);
    assert_eq!(*latched.borrow(), vec![2, 2]);
    vcx.update(|_, cx| m.bank.update(cx, |b, cx| b.reset_clip(Some(2), cx)));
    assert!(!clipped(vcx));
    assert_eq!(*resets.borrow(), 2);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn hovering_a_meter_shows_its_value_live(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, MeterOptions::default());
    let feed = cell(&m.bank, 1, vcx);
    publish(&feed, Level::new(-18.0, -24.0), vcx);
    let bars = vcx
        .update(|_, cx| m.bank.read(cx).bars_bounds())
        .expect("bars");
    assert!(vcx.debug_bounds("live-readout").is_none(), "no readout yet");
    let before = renders(&m);
    // Over the middle of the second meter.
    let meter = vcx.update(|_, cx| m.bank.read(cx).options().thickness) + 6.0;
    let over = point(bars.origin.x + px(meter + 4.0), bars.center().y);
    vcx.simulate_mouse_move(over, None, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| m.bank.read(cx).hovered()), Some(1));
    let text = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| MeterBank::readout_text(&m.bank, cx))
            .map(|t| t.to_string())
    };
    assert_eq!(text(vcx).as_deref(), Some("-18.0 dB · peak -18.0"));
    assert!(
        vcx.debug_bounds("live-readout").is_some(),
        "the tooltip is drawn"
    );
    // It tracks the value while hovered.
    publish(&feed, Level::new(-6.0, -12.0), vcx);
    assert_eq!(text(vcx).as_deref(), Some("-6.0 dB · peak -6.0"));
    // A custom formatter (Passage shows no dB scale; the readout carries the number).
    vcx.update(|_, cx| {
        m.bank.update(cx, |b, cx| {
            b.set_readout(
                Some(Rc::new(|r: &guiraffe_components::MeterReadout| {
                    format!("{:.0}", r.level[0]).into()
                })),
                cx,
            )
        })
    });
    vcx.run_until_parked();
    assert_eq!(text(vcx).as_deref(), Some("-6"));
    publish(&feed, Level::new(-3.0, -9.0), vcx);
    assert_eq!(text(vcx).as_deref(), Some("-3"));
    assert_eq!(
        renders(&m),
        before,
        "hovering and live updates render no host"
    );
    // Leaving the meters hides it.
    vcx.simulate_mouse_move(
        point(
            bars.origin.x + px(1.0),
            bars.origin.y + bars.size.height + px(30.),
        ),
        None,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| m.bank.read(cx).hovered()), None);
    assert_eq!(text(vcx), None);
}

/// Several meters with peak hold above a lower bar and a lit clip, vertical and horizontal.
struct Wall(Vec<Entity<MeterBank>>);
impl Render for Wall {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(20.))
            .children(self.0.iter().cloned())
    }
}

#[test]
fn meter_banks_with_hold_and_clip() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let feeds: Rc<RefCell<Vec<LiveCell<MeterLevels>>>> = Rc::default();
        let (f1, f2) = (feeds.clone(), feeds.clone());
        // A quick release: 0.4 s later the quieter input shows under the held peaks.
        let ballistics = Ballistics::default().with_times(0.0, 0.1);
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render_after(
                size(px(420.), px(200.)),
                move |_, cx| {
                    apply(
                        GuiraffeTheme {
                            scheme,
                            ..Default::default()
                        },
                        cx,
                    );
                    let vertical = MeterBank::new(
                        4,
                        MeterOptions {
                            ballistics,
                            ..MeterOptions::stereo().with_scale(ScaleSide::End)
                        },
                        cx,
                    );
                    let horizontal = MeterBank::new(
                        3,
                        MeterOptions {
                            ballistics,
                            length: 200.0,
                            ..MeterOptions::default().horizontal()
                        },
                        cx,
                    );
                    let mut cells = MeterBank::level_cells(&vertical, cx);
                    cells.extend(MeterBank::level_cells(&horizontal, cx));
                    // Loud first frame: the peaks (and one clip on each bank).
                    let loud = [
                        (-6.0, -3.0),
                        (1.5, -2.0),
                        (-12.0, -9.0),
                        (-20.0, -24.0),
                        (-4.0, 0.0),
                        (0.8, 0.0),
                        (-15.0, 0.0),
                    ];
                    for (cell, (l, r)) in cells.iter().zip(loud) {
                        cell.store(MeterLevels::stereo(
                            Level::new(l, l - 8.0),
                            Level::new(r, r - 8.0),
                        ));
                    }
                    *f1.borrow_mut() = cells;
                    cx.new(|_| Wall(vec![vertical, horizontal]))
                },
                move |_, cx| {
                    cx.background_executor()
                        .advance_clock(std::time::Duration::from_millis(400));
                    // Quieter: the bars drop under the held peak ticks.
                    for (i, cell) in f2.borrow().iter().enumerate() {
                        let d = -14.0 - 4.0 * i as f32;
                        cell.store(MeterLevels::stereo(
                            Level::new(d, d - 8.0),
                            Level::new(d - 5.0, d - 12.0),
                        ));
                    }
                    LivePublisher::publish(cx);
                },
            )
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "meter-bank-hold-clip-light"
        } else {
            "meter-bank-hold-clip-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}
