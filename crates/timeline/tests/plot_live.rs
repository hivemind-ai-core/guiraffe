//! Live plot layers (#280): a live layer repaints alone over the cached static layers (no host
//! render, no static prepaint), follows the host's pan in the same frame, a handle update
//! repaints it alone, and a golden of an EQ-style plot (grid, a static curve, a live spectrum).
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::live::{LiveCell, LivePublisher, LiveRing};
use guiraffe_core::{GuiraffeTheme, Scheme, SurfaceKind, apply};
use guiraffe_gpui::{
    App, AppContext, Context, EntityId, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};
use guiraffe_timeline::{
    FrequencyGrid, Layer, LiveFrame, LiveHandle, LiveLayer, LivePlacement, LiveSpectrumLayer,
    PlotSurface, SpectrumFill, SpectrumOptions,
    plot::{
        Ink, PlotContext, Primitive, Stroke,
        frequency::{frequency_plot, hz_to_x},
    },
};

/// A host rendering one plot, counting its renders.
struct Host {
    plot: PlotSurface,
    renders: Rc<RefCell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        *self.renders.borrow_mut() += 1;
        let theme = GuiraffeTheme::global(cx).clone();
        div()
            .size_full()
            .bg(theme.surfaces().body.to_hsla())
            .p(px(8.))
            .child(
                div()
                    .relative()
                    .w(px(400.))
                    .h(px(200.))
                    .bg(theme.surfaces().of(self.plot.surface).to_hsla())
                    .child(self.plot.element(theme, false, 1., 0.)),
            )
    }
}

/// A peaking EQ band's gain in dB at `hz` (an RBJ-style bell, magnitude only).
fn bell(hz: f64, centre: f64, gain_db: f64, q: f64) -> f64 {
    let x = (hz / centre).log2() * q * 2.0;
    gain_db / (1.0 + x * x)
}

/// The response curve, a static layer in world units (log10 Hz, dB).
struct Curve;
impl Layer for Curve {
    fn prepaint(&self, _: &PlotContext, out: &mut Vec<Primitive>) {
        let points: Vec<(f64, f64)> = (0..=200)
            .map(|i| {
                let hz = 20.0 * 1000f64.powf(f64::from(i) / 200.0);
                (
                    hz_to_x(hz),
                    bell(hz, 120.0, 6.0, 0.8) + bell(hz, 3000.0, -9.0, 1.5),
                )
            })
            .collect();
        out.push(Primitive::Polyline {
            points: points.into(),
            stroke: Stroke::trace(Ink::Accent),
        });
    }
}

/// Pink-ish magnitudes: -3 dB per octave from bin 1, with a tone at `tone`.
fn pink(bins: usize, tone: usize) -> Vec<f32> {
    (0..bins)
        .map(|k| {
            let base = 0.3 / (k.max(1) as f32).sqrt();
            if k == tone { 0.5 } else { base }
        })
        .collect()
}

fn eq_plot(bins: &LiveRing<f32>, cx: &mut App) -> (PlotSurface, LiveHandle<LiveSpectrumLayer>) {
    let mut plot = frequency_plot(20.0, 20_000.0, -18.0, 18.0);
    plot.surface = SurfaceKind::Sunken;
    plot.add_layer(FrequencyGrid::default());
    plot.add_layer(Curve);
    // Over the grid (layer 0), under the curve.
    let spectrum = plot.add_live_layer_at(
        LiveSpectrumLayer::new(
            bins,
            SpectrumOptions::default()
                .range(-80.0, 0.0)
                .ink(Ink::Dimmed)
                .fill(Some(SpectrumFill {
                    ink: Ink::Dimmed,
                    ..SpectrumFill::default()
                })),
        ),
        LivePlacement::Below(1),
        cx,
    );
    (plot, spectrum)
}

type Mounted<'a> = (
    guiraffe_gpui::Entity<Host>,
    Rc<RefCell<usize>>,
    &'a mut VisualTestContext,
);

fn mount(cx: &mut TestAppContext, plot: PlotSurface) -> Mounted<'_> {
    let renders = Rc::new(RefCell::new(0));
    let r = renders.clone();
    let (host, vcx) = cx.add_window_view(|_, _| Host { plot, renders: r });
    vcx.run_until_parked();
    (host, renders, vcx)
}

#[guiraffe_gpui::test]
fn a_spectrum_frame_repaints_only_the_spectrum(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let bins = cx.update(|cx| LiveRing::<f32>::new(1025, cx));
    let (plot, _spectrum) = cx.update(|cx| eq_plot(&bins, cx));
    let (_host, renders, vcx) = mount(cx, plot.clone());
    let first = plot.paints_since_mark();
    assert_eq!(first.layers.len(), 2);
    assert!(
        first
            .layers
            .iter()
            .all(|l| l.prepaints >= 1 && l.painted >= 1)
    );
    assert!(first.live_paints() >= 1, "{first:?}");

    let host_before = *renders.borrow();
    plot.mark_paints();
    for frame in 0..3 {
        bins.replace(&pink(1025, 40 + frame * 10));
        vcx.update(|_, cx| {
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
    }
    let counts = plot.paints_since_mark();
    assert_eq!(*renders.borrow(), host_before, "the host never renders");
    assert_eq!(counts.static_prepaints(), 0, "{counts:?}");
    assert!(
        counts
            .layers
            .iter()
            .all(|l| l.painted == 0 && l.replayed == 0)
    );
    assert_eq!(counts.live.len(), 1);
    assert!(counts.live_paints() >= 3, "a paint per publish: {counts:?}");

    // Nothing written: nothing paints.
    plot.mark_paints();
    vcx.update(|_, cx| {
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    assert_eq!(plot.paints_since_mark().live_paints(), 0);
}

/// Records the plot window each paint saw; woken by a cell.
struct Probe {
    cell: LiveCell<f64>,
    seen: Rc<RefCell<Vec<(f64, f64)>>>,
}
impl LiveLayer for Probe {
    fn watch(&self, view: EntityId, cx: &mut App) {
        self.cell.watch(view, cx);
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        self.cell.unwatch(view, cx);
    }
    fn paint(&mut self, f: &LiveFrame<'_>, window: &mut Window, cx: &mut App) -> bool {
        self.seen
            .borrow_mut()
            .push((f.plot.x.start, f.plot.x.width));
        let x = f.plot.x.x(self.cell.get());
        f.primitives(
            &[Primitive::Line {
                from: (x, 0.),
                to: (x, f.plot.height),
                ink: Ink::Accent,
            }],
            window,
            cx,
        );
        false
    }
}

#[guiraffe_gpui::test]
fn a_pan_repaints_live_layers_in_the_same_frame_and_updates_repaint_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let cell = cx.update(|cx| LiveCell::new(2.0, cx));
    let mut plot = frequency_plot(20.0, 20_000.0, -12.0, 12.0);
    plot.add_layer(FrequencyGrid::default());
    let probe = cx.update(|cx| {
        plot.add_live_layer(
            Probe {
                cell: cell.clone(),
                seen: seen.clone(),
            },
            cx,
        )
    });
    let (host, renders, vcx) = mount(cx, plot.clone());
    assert_eq!(
        seen.borrow().last().map(|s| s.1),
        Some(400.),
        "the plot's width"
    );

    // A cell write: the probe alone.
    plot.mark_paints();
    seen.borrow_mut().clear();
    let host_before = *renders.borrow();
    cell.set(3.0);
    vcx.update(|_, cx| {
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(*renders.borrow(), host_before);
    assert_eq!(plot.paints_since_mark().static_prepaints(), 0);

    // The host zooms (a frequency plot moves its fitted range): the static layer prepaints
    // and the live layer repaints, both at the new window, in the frame the host rendered.
    plot.mark_paints();
    seen.borrow_mut().clear();
    vcx.update(|_, cx| {
        host.update(cx, |h, cx| {
            h.plot.fit_x = Some((hz_to_x(100.), hz_to_x(10_000.)));
            cx.notify();
        })
    });
    vcx.run_until_parked();
    let start = hz_to_x(100.);
    assert_eq!(seen.borrow().len(), 1);
    assert!((seen.borrow()[0].0 - start).abs() < 1e-9 && seen.borrow()[0].1 == 400.);
    let counts = plot.paints_since_mark();
    assert_eq!(counts.layers[0].painted, 1, "{counts:?}");
    assert_eq!(counts.live_paints(), 1);

    // A host render with the same view does not wake the layer (no notify), but the window
    // draws its region once more around the host's new paint: exactly one paint.
    seen.borrow_mut().clear();
    vcx.update(|_, cx| host.update(cx, |_, cx| cx.notify()));
    vcx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1);

    // A handle update repaints the layer alone.
    let host_before = *renders.borrow();
    vcx.update(|_, cx| probe.update(cx, |p| p.seen.borrow_mut().clear()));
    vcx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(*renders.borrow(), host_before);

    // Detached: the host renders once by itself (dropping the layer's image), and the layer
    // is no longer woken or placed.
    let host_before = *renders.borrow();
    vcx.update(|_, cx| probe.clone().detach(cx));
    vcx.run_until_parked();
    assert_eq!(
        *renders.borrow(),
        host_before + 1,
        "detach renders the host"
    );
    seen.borrow_mut().clear();
    cell.set(4.0);
    vcx.update(|_, cx| {
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    assert!(seen.borrow().is_empty());
    assert_eq!(*renders.borrow(), host_before + 1);
    assert!(plot.paints_since_mark().live.is_empty());
}

#[test]
fn eq_plot_with_a_live_spectrum_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_timeline::init);
        let img = s
            .render(size(px(416.), px(216.)), move |_, cx| {
                apply(
                    GuiraffeTheme {
                        scheme,
                        ..Default::default()
                    },
                    cx,
                );
                let bins = LiveRing::new(1025, cx);
                // 1 kHz at 48 kHz: 23.4375 Hz per bin.
                bins.replace(&pink(1025, 43));
                let (plot, _) = eq_plot(&bins, cx);
                cx.new(|_| Host {
                    plot,
                    renders: Rc::default(),
                })
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let theme = if scheme == Scheme::Light {
            "light"
        } else {
            "dark"
        };
        assert_snapshot(&format!("eq-plot-{theme}"), &img, &cfg)
            .unwrap_or_else(|e| panic!("{e:#}"));
    }
}

struct OverlayHost(Host);
impl Render for OverlayHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.0.renders.borrow_mut() += 1;
        let plot = self.0.plot.clone();
        div().size_full().child(
            guiraffe_components::kit::popover::Popover::new("live-popup")
                .anchor_point(guiraffe_gpui::point(px(10.), px(10.)))
                .open(true)
                .appearance(false)
                .content(move |_, _, cx| {
                    div().relative().w(px(400.)).h(px(200.)).child(plot.element(
                        GuiraffeTheme::global(cx).clone(),
                        false,
                        1.,
                        0.,
                    ))
                }),
        )
    }
}

#[guiraffe_gpui::test]
fn live_view_inside_popover_repaints_without_root(cx: &mut TestAppContext) {
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_components::init(cx);
        guiraffe_timeline::init(cx);
    });
    let renders = Rc::new(RefCell::new(0));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let cell = cx.update(|cx| LiveCell::new(2., cx));
    let mut plot = frequency_plot(20., 20_000., -12., 12.);
    plot.add_layer(FrequencyGrid::default());
    let _probe = cx.update(|cx| {
        plot.add_live_layer(
            Probe {
                cell: cell.clone(),
                seen: seen.clone(),
            },
            cx,
        )
    });
    let (_, vcx) = cx.add_window_view(|_, _| {
        OverlayHost(Host {
            plot: plot.clone(),
            renders: renders.clone(),
        })
    });
    vcx.run_until_parked();
    assert!(!seen.borrow().is_empty());
    let before = *renders.borrow();
    plot.mark_paints();
    seen.borrow_mut().clear();
    for x in [2.2, 2.4, 2.6, 2.8] {
        cell.set(x);
        vcx.update(|_, cx| {
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
    }
    assert_eq!(seen.borrow().len(), 4);
    assert_eq!(*renders.borrow(), before);
    assert_eq!(plot.paints_since_mark().static_prepaints(), 0);
}
