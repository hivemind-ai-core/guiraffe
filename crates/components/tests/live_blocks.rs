//! The live blocks (#283): a `LiveLayer` on any element repaints alone (zero host renders),
//! asks for frames only while its signal models move and then goes idle; a `LiveReadout`
//! follows its value on hover and on keyboard focus; and a meter strip composed from the
//! blocks alone (one layer for many meters), drawn as a golden.
use std::{cell::RefCell, rc::Rc, time::Duration};

use guiraffe_gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    Modifiers, ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div,
    point, px, size,
};
use guiraffe_components::{
    LevelBarOptions, LevelColors, LevelReading, LevelZone, LiveFrame, LiveLayer, LiveLayerExt,
    LiveReadout, LiveReadoutExt, Orientation, paint_level_bar,
};
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_core::signal::{Ballistics, ClipLatch, Envelope, Held, PeakHold};
use guiraffe_core::{ColorName, GuiraffeTheme, Scheme, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

/// The recipe: a strip of meters composed from the blocks, painted by one live layer.
struct Strip {
    cells: Vec<LiveCell<f32>>,
    seen: Vec<u64>,
    models: Vec<(Envelope, Held, ClipLatch)>,
    bar: LevelBarOptions,
    ballistics: Ballistics,
    hold: PeakHold,
    gap: f32,
}

impl Strip {
    fn new(n: usize, orientation: Orientation, ballistics: Ballistics, cx: &mut App) -> Self {
        Self {
            cells: (0..n)
                .map(|_| LiveCell::new(f32::NEG_INFINITY, cx))
                .collect(),
            seen: vec![0; n],
            models: vec![(Envelope::default(), Held::default(), ClipLatch::new(0.0)); n],
            bar: LevelBarOptions {
                orientation,
                min: -60.0,
                max: 6.0,
                zones: vec![
                    LevelZone::new(-6.0, ColorName::Green),
                    LevelZone::new(0.0, ColorName::Orange),
                ],
                color: ColorName::Red,
                value_alpha: 0.45,
                ..LevelBarOptions::default()
            },
            ballistics,
            hold: PeakHold::new(1.5, 12.0),
            gap: 6.0,
        }
    }

    /// Steps every meter's models at `f.now` and paints them side by side into `f.bounds`.
    /// Returns whether any still moves.
    fn paint(&mut self, f: &LiveFrame<'_>, window: &mut Window, cx: &mut App) -> bool {
        let colors = LevelColors::resolve(GuiraffeTheme::global(cx), &self.bar);
        let floor = self.bar.min;
        let n = self.cells.len() as f32;
        let vertical = self.bar.orientation == Orientation::Vertical;
        let across = f32::from(if vertical {
            f.bounds.size.width
        } else {
            f.bounds.size.height
        });
        let thick = (across - self.gap * (n - 1.0)) / n;
        let mut moving = false;
        for (i, cell) in self.cells.iter().enumerate() {
            let (env, held, clip) = &mut self.models[i];
            if cell.version() != self.seen[i] {
                self.seen[i] = cell.version();
                let v = cell.get();
                *env = env.feed(v, f.now, floor, &self.ballistics);
                *held = held.feed(v, f.now, &self.hold);
                clip.feed(v);
            }
            let bar = env.value(f.now, &self.ballistics);
            let tick = held.value(f.now, &self.hold).max(bar);
            moving |= !env.settled(f.now, floor, &self.ballistics)
                || !held.settled(f.now, floor, &self.hold);
            let offset = i as f32 * (thick + self.gap);
            let b = if vertical {
                Bounds::new(
                    f.bounds.origin + point(px(offset), px(0.)),
                    size(px(thick), f.bounds.size.height),
                )
            } else {
                Bounds::new(
                    f.bounds.origin + point(px(0.), px(offset)),
                    size(f.bounds.size.width, px(thick)),
                )
            };
            let reading = LevelReading::new(bar).marker(tick).latched(clip.is_lit());
            paint_level_bar(b, &self.bar, &colors, reading, window);
        }
        moving
    }
}

/// Wraps a strip in a layer watching all its cells.
fn strip_layer(strip: Strip, cx: &mut App) -> (LiveLayer, Vec<LiveCell<f32>>) {
    let cells = strip.cells.clone();
    let strip = Rc::new(RefCell::new(strip));
    let mut layer = LiveLayer::new(
        move |f, window, cx| strip.borrow_mut().paint(f, window, cx),
        cx,
    );
    for cell in &cells {
        layer = layer.watch(cell, cx);
    }
    (layer, cells)
}

/// A host counting its renders: a well with the layer over it, and a readout target.
struct Host {
    layer: LiveLayer,
    readout: LiveReadout<f32>,
    focus: FocusHandle,
    renders: Rc<RefCell<usize>>,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(10.))
            .flex()
            .gap(px(20.))
            .child(
                div()
                    .id("meters")
                    .w(px(60.))
                    .h(px(120.))
                    .readout(&self.readout)
                    .overlay(&self.layer),
            )
            .child(
                div()
                    .id("knob")
                    .track_focus(&self.focus)
                    .w(px(30.))
                    .h(px(30.))
                    .children(self.readout.when_focused(&self.focus, window)),
            )
    }
}

struct Mounted {
    layer: LiveLayer,
    cells: Vec<LiveCell<f32>>,
    readout: LiveReadout<f32>,
    host: Entity<Host>,
    renders: Rc<RefCell<usize>>,
}

/// What mounting made.
type Made = (LiveLayer, Vec<LiveCell<f32>>, LiveReadout<f32>);

fn mount(cx: &mut TestAppContext, ballistics: Ballistics) -> (Mounted, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let renders = Rc::new(RefCell::new(0));
    let r = renders.clone();
    let made: Rc<RefCell<Option<Made>>> = Rc::default();
    let m = made.clone();
    let (host, vcx) = cx.add_window_view(move |_, cx| {
        let (layer, cells) = strip_layer(Strip::new(3, Orientation::Vertical, ballistics, cx), cx);
        let readout = LiveReadout::cell(&cells[0], |db: f32| format!("{db:.1} dB").into(), cx);
        *m.borrow_mut() = Some((layer.clone(), cells, readout.clone()));
        Host {
            layer,
            readout,
            focus: cx.focus_handle(),
            renders: r,
        }
    });
    vcx.run_until_parked();
    let (layer, cells, readout) = made.borrow_mut().take().expect("mounted");
    (
        Mounted {
            layer,
            cells,
            readout,
            host,
            renders,
        },
        vcx,
    )
}

fn publish(cell: &LiveCell<f32>, v: f32, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        cell.set(v);
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn a_publish_repaints_only_the_layer(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, Ballistics::release(24.0));
    let (renders, paints) = (*m.renders.borrow(), m.layer.paints());
    assert!(paints >= 1, "painted with the host");
    for i in 0..4 {
        publish(&m.cells[i % 3], -30.0 + i as f32, vcx);
    }
    assert!(
        m.layer.paints() >= paints + 4,
        "every publish repaints the layer"
    );
    assert_eq!(*m.renders.borrow(), renders, "zero host renders");
    let bounds = vcx.update(|_, cx| m.layer.bounds(cx)).expect("painted");
    assert_eq!(
        bounds.size,
        size(px(60.), px(120.)),
        "the element's bounds: no relayout"
    );
}

#[guiraffe_gpui::test]
fn the_layer_animates_while_unsettled_then_goes_idle(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, Ballistics::times(0.05, 0.5, 20.0));
    publish(&m.cells[1], -6.0, vcx);
    assert!(m.layer.is_moving());
    let renders = *m.renders.borrow();
    let mut frames = 0;
    while m.layer.is_moving() {
        frames += 1;
        assert!(frames < 100, "the release must settle");
        vcx.executor().advance_clock(Duration::from_millis(100));
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    }
    // The bar falls 54 dB at 40 dB/s; the tick holds 1.5 s then falls 54 dB at 12 dB/s.
    assert!((55..=65).contains(&frames), "{frames} frames to settle");
    let idle = m.layer.paints();
    for _ in 0..3 {
        vcx.executor().advance_clock(Duration::from_millis(100));
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    }
    assert_eq!(m.layer.paints(), idle, "idle: no more paints");
    assert_eq!(
        *m.renders.borrow(),
        renders,
        "the animation renders no host"
    );
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn the_readout_follows_its_value_on_hover_and_focus(cx: &mut TestAppContext) {
    let (m, vcx) = mount(cx, Ballistics::release(24.0));
    publish(&m.cells[0], -18.0, vcx);
    assert!(vcx.debug_bounds("live-readout").is_none());
    let bounds = vcx.update(|_, cx| m.layer.bounds(cx)).expect("painted");
    vcx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("live-readout").is_some(), "shown on hover");
    let text = |vcx: &mut VisualTestContext| vcx.update(|_, cx| m.readout.text(cx).to_string());
    assert_eq!(text(vcx), "-18.0 dB");
    let renders = *m.renders.borrow();
    publish(&m.cells[0], -7.25, vcx);
    assert_eq!(text(vcx), "-7.2 dB", "it follows the value");
    assert!(vcx.debug_bounds("live-readout").is_some());
    assert_eq!(*m.renders.borrow(), renders, "updates render no host");
    // Keyboard focus shows it too, on an element without hover.
    vcx.simulate_mouse_move(point(px(390.), px(290.)), None, Modifiers::default());
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let focus = m.host.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("live-readout").is_some(), "shown on focus");
}

/// Two strips (vertical and horizontal), each one live layer over a well.
struct Wall {
    layers: [LiveLayer; 2],
}

impl Render for Wall {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(24.))
            .child(div().w(px(86.)).h(px(160.)).overlay(&self.layers[0]))
            .child(div().w(px(200.)).h(px(52.)).overlay(&self.layers[1]))
    }
}

#[test]
fn a_meter_strip_composed_from_the_blocks() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let cells: Rc<RefCell<Vec<LiveCell<f32>>>> = Rc::default();
        let (c1, c2) = (cells.clone(), cells.clone());
        let b = Ballistics::times(0.0, 0.1, 20.0);
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_components::init);
        let img = s
            .render_after(
                size(px(360.), px(190.)),
                move |_, cx| {
                    apply(
                        GuiraffeTheme {
                            scheme,
                            ..Default::default()
                        },
                        cx,
                    );
                    let (v, mut all) = strip_layer(Strip::new(5, Orientation::Vertical, b, cx), cx);
                    let (h, more) = strip_layer(Strip::new(3, Orientation::Horizontal, b, cx), cx);
                    all.extend(more);
                    // Loud: the peaks, and a clip on each strip.
                    for (cell, db) in all
                        .iter()
                        .zip([-6.0, 1.5, -12.0, -3.0, -20.0, -4.0, 0.8, -15.0])
                    {
                        cell.set(db);
                    }
                    *c1.borrow_mut() = all;
                    cx.new(|_| Wall { layers: [v, h] })
                },
                move |_, cx| {
                    cx.background_executor()
                        .advance_clock(Duration::from_millis(400));
                    // Quieter: the bars drop under their held peaks.
                    for (i, cell) in c2.borrow().iter().enumerate() {
                        cell.set(-16.0 - 4.0 * i as f32);
                    }
                    LivePublisher::publish(cx);
                },
            )
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "live-blocks-meters-light"
        } else {
            "live-blocks-meters-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

/// Paint order log: underlay, content, overlay, whatever order they were attached in.
struct Ordered {
    under: LiveLayer,
    over: LiveLayer,
    log: Rc<RefCell<Vec<&'static str>>>,
}

impl Render for Ordered {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        div().size_full().child(
            div()
                .w(px(40.))
                .h(px(40.))
                .child(
                    guiraffe_gpui::canvas(
                        |_, _, _| (),
                        move |_, _, _, _| log.borrow_mut().push("content"),
                    )
                    .size_full(),
                )
                // Overlay attached first, underlay last: the slots decide the order.
                .overlay(&self.over)
                .underlay(&self.under),
        )
    }
}

#[guiraffe_gpui::test]
fn underlay_paints_under_the_content_and_overlay_over_it(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (l1, l2, l3) = (log.clone(), log.clone(), log.clone());
    let (view, vcx) = cx.add_window_view(move |_, cx| Ordered {
        under: LiveLayer::new(
            move |_, _, _| {
                l1.borrow_mut().push("under");
                false
            },
            cx,
        ),
        over: LiveLayer::new(
            move |_, _, _| {
                l2.borrow_mut().push("over");
                false
            },
            cx,
        ),
        log: l3,
    });
    vcx.run_until_parked();
    assert_eq!(*log.borrow(), vec!["under", "content", "over"]);
    let under = vcx.update(|_, cx| view.read(cx).under.clone());
    assert_eq!(
        vcx.update(|_, cx| under.bounds(cx)).map(|b| b.size),
        Some(size(px(40.), px(40.))),
        "at the element's bounds"
    );
}

#[guiraffe_gpui::test]
fn a_dropped_layer_or_readout_stops_watching(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| Counter);
    let cell = vcx.update(|_, cx| LiveCell::new(0.0f32, cx));
    let (layer, readout) = vcx.update(|_, cx| {
        let layer = LiveLayer::new(|_, _, _| false, cx).watch(&cell, cx);
        let readout = LiveReadout::cell(&cell, |v: f32| format!("{v}").into(), cx);
        (layer, readout)
    });
    assert_eq!(vcx.update(|_, cx| cell.watchers(cx)), 2);
    vcx.update(|_, _| drop(layer));
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| cell.watchers(cx)),
        1,
        "the layer unwatched"
    );
    vcx.update(|_, _| drop(readout));
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| cell.watchers(cx)),
        0,
        "the readout unwatched"
    );
    // Publishing notifies nobody.
    vcx.update(|_, cx| {
        cell.set(1.0);
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
}

struct Counter;
impl Render for Counter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
