//! Scope and Spectrum: a live write repaints the trace alone, clicks and bus actions freeze the
//! scope and reset the spectrum's peaks with their source, smoothing keeps moving after the
//! host stops feeding, and goldens in both themes.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::live::{LivePublisher, LiveRing};
use guiraffe_core::{
    GuiraffeTheme, Scheme, apply,
    protocol::{Action, ActionBus, Observe, Source, names},
    widget_value::Value,
};
use guiraffe_gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};
use guiraffe_timeline::{
    Scope, ScopeEvent, ScopeOptions, Spectrum, SpectrumEvent, SpectrumOptions, Trigger,
    spectrum::RESET_PEAKS,
};

/// Panels of a fixed size, in a row, counting the host's renders.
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
                    .map(|p| div().w(px(300.)).h(px(100.)).child(p.clone())),
            )
    }
}

fn sine(cycles: f32, n: usize, amplitude: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amplitude * (std::f32::consts::TAU * cycles * i as f32 / n as f32).sin())
        .collect()
}

/// Deterministic uniform noise in `-1..1`.
fn noise(n: usize, mut seed: u32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect()
}

fn scope_in_window<'a>(
    cx: &'a mut TestAppContext,
    buffer: &LiveRing<f32>,
    options: ScopeOptions,
) -> (
    guiraffe_gpui::Entity<Scope>,
    Rc<RefCell<usize>>,
    &'a mut VisualTestContext,
) {
    cx.update(guiraffe_timeline::init);
    let renders = Rc::new(RefCell::new(0));
    let mut scope = None;
    let r = renders.clone();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let s = Scope::new(std::slice::from_ref(buffer), options, cx);
        scope = Some(s.clone());
        Host {
            panels: vec![s.into()],
            renders: r,
        }
    });
    let scope = scope.expect("scope");
    vcx.run_until_parked();
    (scope, renders, vcx)
}

#[guiraffe_gpui::test]
fn a_publish_repaints_the_trace_alone(cx: &mut TestAppContext) {
    let buffer = cx.update(|cx| LiveRing::<f32>::new(8192, cx));
    let (scope, host_renders, vcx) =
        scope_in_window(cx, &buffer, ScopeOptions::default().window(4096));
    let before = (
        *host_renders.borrow(),
        vcx.update(|_, cx| scope.read(cx).trace_renders()),
    );
    for block in 0..4 {
        vcx.update(|_, cx| {
            buffer.push_slice(&sine(4.0 + block as f32, 800, 0.8));
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
    }
    let after = (
        *host_renders.borrow(),
        vcx.update(|_, cx| scope.read(cx).trace_renders()),
    );
    assert_eq!(after.1 - before.1, 4, "the trace repaints once per publish");
    assert_eq!(after.0, before.0, "the host never renders");
    // The columns follow the buffer: a 0.8 sine fills ±0.8.
    let (lo, hi) = vcx
        .update(|_, cx| {
            scope.read(cx).columns(0, |c| {
                c.iter().fold((f32::MAX, f32::MIN), |(lo, hi), (a, b)| {
                    (lo.min(*a), hi.max(*b))
                })
            })
        })
        .expect("columns");
    assert!(
        (lo + 0.8).abs() < 0.01 && (hi - 0.8).abs() < 0.01,
        "{lo} {hi}"
    );
    assert_eq!(vcx.update(|_, cx| buffer.watchers(cx)), 1);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_click_and_the_bus_freeze_the_scope(cx: &mut TestAppContext) {
    let buffer = cx.update(|cx| LiveRing::<f32>::new(1024, cx));
    let (scope, _, vcx) = scope_in_window(
        cx,
        &buffer,
        ScopeOptions::default()
            .window(512)
            .trigger(Trigger::RisingZero),
    );
    let events = Rc::new(RefCell::new(Vec::new()));
    let e = events.clone();
    vcx.update(|_, cx| {
        cx.subscribe(&scope, move |_, ev: &ScopeEvent, _| {
            e.borrow_mut().push(*ev)
        })
        .detach()
    });
    let feed = |vcx: &mut VisualTestContext, amplitude: f32| {
        vcx.update(|_, cx| {
            buffer.push_slice(&sine(8.0, 1024, amplitude));
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            scope
                .read(cx)
                .columns(0, |c| c.iter().map(|c| c.1).fold(0.0, f32::max))
        })
        .expect("columns")
    };
    assert!((feed(vcx, 0.5) - 0.5).abs() < 0.01);

    let bounds = vcx.debug_bounds("scope").expect("scope bounds");
    vcx.simulate_click(bounds.center(), Default::default());
    vcx.run_until_parked();
    assert!(
        vcx.update(|_, cx| scope.read(cx).frozen()),
        "a click freezes"
    );
    assert!(
        (feed(vcx, 0.9) - 0.5).abs() < 0.01,
        "a frozen trace ignores new samples"
    );

    let id = vcx.update(|window, cx| Scope::register(&scope, "master/scope", window, cx));
    vcx.update(|window, cx| {
        let toggle = Action {
            name: names::TOGGLE.into(),
            payload: Value::Null,
        };
        assert!(ActionBus::dispatch_in(id, &toggle, Source::Shortcut, window, cx).is_ok());
    });
    assert!(
        !vcx.update(|_, cx| scope.read(cx).frozen()),
        "the bus unfreezes"
    );
    assert_eq!(
        vcx.update(|_, cx| scope.read(cx).snapshot(cx).checked),
        Some(false)
    );
    assert!((feed(vcx, 0.9) - 0.9).abs() < 0.01, "live again");
    // Host writes change state without an event.
    vcx.update(|_, cx| scope.update(cx, |s, cx| s.set_frozen(true, cx)));
    assert_eq!(
        *events.borrow(),
        [
            ScopeEvent::Frozen {
                frozen: true,
                source: Source::Pointer
            },
            ScopeEvent::Frozen {
                frozen: false,
                source: Source::Shortcut
            },
        ]
    );
}

#[guiraffe_gpui::test]
fn host_setters_need_no_window_and_a_dropped_scope_detaches(cx: &mut TestAppContext) {
    let buffer = cx.update(|cx| LiveRing::<f32>::new(64, cx));
    let scope =
        cx.update(|cx| Scope::new(std::slice::from_ref(&buffer), ScopeOptions::default(), cx));
    cx.update(|cx| {
        scope.update(cx, |s, cx| {
            s.set_trigger(Trigger::RisingZero, cx);
            s.set_window(32, cx);
            s.set_range(-0.5, 0.5, cx);
        })
    });
    let options = cx.update(|cx| scope.read(cx).options());
    assert_eq!(
        (options.trigger, options.window, options.range),
        (Trigger::RisingZero, 32, (-0.5, 0.5))
    );
    assert_eq!(cx.update(|cx| buffer.watchers(cx)), 1);
    drop(scope);
    // Releases are effects: the next update flushes them.
    cx.update(|_| ());
    assert_eq!(
        cx.update(|cx| buffer.watchers(cx)),
        0,
        "released with its scope"
    );
}

/// Magnitudes of a pink spectrum (−3 dB per octave) with deterministic jitter.
fn pink(bins: usize) -> Vec<f32> {
    let jitter = noise(bins, 7);
    (0..bins)
        .map(|k| 0.3 / (k.max(1) as f32).sqrt() * (1.0 + 0.4 * jitter[k]))
        .collect()
}

/// A tone at bin `at` with a little leakage, over a −100 dB floor.
fn tone(bins: usize, at: usize) -> Vec<f32> {
    (0..bins)
        .map(|k| match k.abs_diff(at) {
            0 => 0.5,
            1 => 0.1,
            2 => 0.01,
            _ => 1e-5,
        })
        .collect()
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI records debug bounds in debug builds"
)]
#[guiraffe_gpui::test]
fn a_click_and_the_bus_reset_the_spectrum_peaks(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let bins = cx.update(|cx| LiveRing::<f32>::new(1025, cx));
    let mut spectrum = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let s = Spectrum::new(&bins, SpectrumOptions::default(), cx);
        spectrum = Some(s.clone());
        Host {
            panels: vec![s.into()],
            renders: Rc::default(),
        }
    });
    let spectrum = spectrum.expect("spectrum");
    let events = Rc::new(RefCell::new(Vec::new()));
    let e = events.clone();
    vcx.update(|_, cx| {
        cx.subscribe(&spectrum, move |_, ev: &SpectrumEvent, _| {
            e.borrow_mut().push(*ev)
        })
        .detach()
    });
    let peak_then_quiet = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            bins.replace(&tone(1025, 43));
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            bins.replace(&[0.0; 1025]);
            LivePublisher::publish(cx);
        });
        vcx.run_until_parked();
        let held = vcx
            .update(|_, cx| spectrum.read(cx).readings(|_, peaks| peaks[43]))
            .expect("readings");
        assert!((held + 6.02).abs() < 0.1, "the tone's peak is held: {held}");
    };
    peak_then_quiet(vcx);
    let bounds = vcx.debug_bounds("spectrum").expect("spectrum bounds");
    vcx.simulate_click(bounds.center(), Default::default());
    vcx.run_until_parked();
    let floor = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| spectrum.read(cx).readings(|_, peaks| peaks[43]))
            .expect("readings")
    };
    assert_eq!(floor(vcx), -90.0, "a click drops the peaks");

    peak_then_quiet(vcx);
    let id = vcx.update(|window, cx| Spectrum::register(&spectrum, "master/spectrum", window, cx));
    vcx.update(|window, cx| {
        let reset = Action {
            name: RESET_PEAKS.into(),
            payload: Value::Null,
        };
        assert!(ActionBus::dispatch_in(id, &reset, Source::Script, window, cx).is_ok());
    });
    assert_eq!(floor(vcx), -90.0, "the bus drops them too");
    assert_eq!(
        *events.borrow(),
        [
            SpectrumEvent::PeaksReset {
                source: Source::Pointer
            },
            SpectrumEvent::PeaksReset {
                source: Source::Script
            },
        ]
    );
}

#[guiraffe_gpui::test]
fn smoothing_keeps_falling_after_the_host_stops_publishing(cx: &mut TestAppContext) {
    cx.update(guiraffe_timeline::init);
    let bins = cx.update(|cx| LiveRing::<f32>::new(257, cx));
    let mut spectrum = None;
    let renders = Rc::new(RefCell::new(0));
    let r = renders.clone();
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let s = Spectrum::new(&bins, SpectrumOptions::default().peak_hold(None), cx);
        spectrum = Some(s.clone());
        Host {
            panels: vec![s.into()],
            renders: r,
        }
    });
    let spectrum = spectrum.expect("spectrum");
    let level = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| spectrum.read(cx).readings(|smoothed, _| smoothed[10]))
            .expect("readings")
    };
    vcx.update(|_, cx| {
        bins.replace(&tone(257, 10));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    let loud = level(vcx);
    vcx.update(|_, cx| {
        bins.replace(&[0.0; 257]);
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    let host_before = *renders.borrow();
    // No more publishes: the trace asks for animation frames itself.
    for _ in 0..5 {
        vcx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        vcx.run_until_parked();
    }
    let later = level(vcx);
    assert!(
        later < loud - 10.0 && later > -90.0,
        "released on its own frames: {loud} -> {later}"
    );
    assert_eq!(*renders.borrow(), host_before, "the host never renders");
}

fn snapshot(name: &str, build: impl Fn(&mut guiraffe_gpui::App) -> Vec<AnyView> + Copy + 'static) {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut s = Snapshotter::new()
            .unwrap_or_else(|e| panic!("{e}"))
            .with_setup(guiraffe_timeline::init);
        let img = s
            .render(size(px(316.), px(340.)), move |_, cx| {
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
fn scope_sine_noise_and_silence_light_and_dark() {
    snapshot("scope", |cx| {
        let sine_buffer = LiveRing::new(8192, cx);
        sine_buffer.push_slice(&sine(24.0, 8192, 0.8));
        // Two channels, from interleaved noise.
        let noise = noise(8192, 3);
        let noise_buffer: Vec<LiveRing<f32>> = (0..2)
            .map(|c| {
                let ring = LiveRing::new(4096, cx);
                let lane: Vec<f32> = noise.iter().skip(c).step_by(2).map(|v| v * 0.5).collect();
                ring.push_slice(&lane);
                ring
            })
            .collect();
        let silence = LiveRing::new(1024, cx);
        silence.push_slice(&[0.0; 1024]);
        vec![
            Scope::new(
                &[sine_buffer],
                ScopeOptions::default()
                    .window(4096)
                    .trigger(Trigger::RisingZero),
                cx,
            )
            .into(),
            Scope::new(
                &noise_buffer,
                ScopeOptions::default().channels(2).window(4096),
                cx,
            )
            .into(),
            Scope::new(&[silence], ScopeOptions::default().window(1024), cx).into(),
        ]
    });
}

#[test]
fn spectrum_pink_noise_tone_and_silence_light_and_dark() {
    snapshot("spectrum", |cx| {
        let pink_bins = LiveRing::new(2049, cx);
        pink_bins.replace(&pink(2049));
        let tone_bins = LiveRing::new(2049, cx);
        // 1 kHz at 48 kHz: 11.71875 Hz per bin.
        tone_bins.replace(&tone(2049, 85));
        let silence = LiveRing::new(2049, cx);
        silence.replace(&[0.0; 2049]);
        let options = SpectrumOptions::default();
        vec![
            Spectrum::new(&pink_bins, options, cx).into(),
            Spectrum::new(&tone_bins, options, cx).into(),
            Spectrum::new(&silence, options, cx).into(),
        ]
    });
}
