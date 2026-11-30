//! guiraffe-timeline: Gantt, DAW tracks, dope sheet, curve editor on one shared time axis.

use gpui_kit::{
    AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window,
    div, px,
};
use guiraffe_timeline::*;

use gpui_kit::component::button::Button;
use guiraffe_components::{SegmentedControl, SegmentedEvent, Text};
use guiraffe_core::{ColorName, Size};

use super::{column, example};
use crate::catalog::Entry;
use crate::events::EventLog;

pub fn entries() -> Vec<Entry> {
    vec![
        Entry {
            krate: "timeline",
            name: "Loop and locator ruler",
            summary: "Drag a loop, resize either edge, or move a named locator on a musical timeline.",
            covers: &["TimeRuler"],
            demo: time_ruler,
        },
        Entry {
            krate: "timeline",
            name: "Event timeline · Git history",
            summary: "Follow a release from branch to merge, with tags and multiple events at the same position.",
            covers: &["EventTimeline", "EventTimelineState"],
            demo: git_history,
        },
        Entry {
            krate: "timeline",
            name: "Event timeline · Concurrent processes",
            summary: "Trace parallel workers and the process that joins their results.",
            covers: &["EventTimeline"],
            demo: concurrent_processes,
        },
        Entry {
            krate: "timeline",
            name: "Gantt chart",
            summary: "Critical-path scheduling; drag a bar to reschedule and dependents follow. Wheel pans, Ctrl+wheel zooms.",
            covers: &["GanttView"],
            demo: gantt,
        },
        Entry {
            krate: "timeline",
            name: "Track timeline",
            summary: "Drag clips to move or trim them. Right-click a clip to see its context-menu request in the event log. The bar under the rows pans the song; drag its thumb edges to zoom.",
            covers: &["TracksView", "RangeScrollbar"],
            demo: tracks,
        },
        Entry {
            krate: "timeline",
            name: "Dope sheet",
            summary: "Hierarchical channels, summary keys, locks, box/group selection and frame-snapped editing (keyboard opt-in).",
            covers: &["DopeSheet"],
            demo: dope,
        },
        Entry {
            krate: "timeline",
            name: "Dope sheet · Curves mode",
            summary: "The sheet's graph over the same store and selection: drag keys and handles, draw or erase strokes, F frames the selection, Home the clip.",
            covers: &["DopeCurves"],
            demo: dope_curves,
        },
        Entry {
            krate: "timeline",
            name: "Bar curve editor",
            summary: "Draw a quantized bipolar curve across 32 bars; fast strokes fill every bar.",
            covers: &["BarCurveView"],
            demo: bars,
        },
        Entry {
            krate: "timeline",
            name: "Curve editor",
            summary: "Multiple curves, draggable tangent handles; external toolbar edits keys, interpolation and tangents.",
            covers: &["CurveView"],
            demo: curve,
        },
        Entry {
            krate: "timeline",
            name: "Scope",
            summary: "A two-lane oscilloscope over a shared SampleBuffer, triggered on rising zero crossings. Click to freeze.",
            covers: &["Scope"],
            demo: scope,
        },
        Entry {
            krate: "timeline",
            name: "Spectrum",
            summary: "Magnitude bins on a log-frequency, dB axis with smoothing and peak hold. Click to reset the peaks.",
            covers: &["Spectrum"],
            demo: spectrum,
        },
        Entry {
            krate: "timeline",
            name: "Wavetable",
            summary: "64 frames morphing from sine to saw, stacked in 3D and as a strip. Click or drag to pick a frame; the host moves the highlight.",
            covers: &["Wavetable"],
            demo: wavetable,
        },
        Entry {
            krate: "timeline",
            name: "Waveform editor",
            summary: "A stereo clip with trim, loop (drag the bottom square for the crossfade), slice and warp markers; drag the top squares for fade lengths, up or down to bend them. The grey slice is locked. Ctrl+wheel zooms. The host writes each edit back and the slice list follows.",
            covers: &["WaveformView", "SliceList"],
            demo: waveform,
        },
    ]
}

/// A small xorshift generator, so the demo signals are the same on every run.
struct Noise(u32);

impl Noise {
    /// Uniform in -1..1.
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

const RATE: f32 = 48_000.0;
const TICK_MS: u64 = 33;

/// A signal view fed from a timer: `fill` writes one block into `buffer`, then it publishes,
/// so only the trace repaints.
struct SignalDemo<V: 'static> {
    view: Entity<V>,
    label: &'static str,
    log: Entity<EventLog>,
    _task: gpui_kit::Task<()>,
}

impl<V: Render> Render for SignalDemo<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                self.label,
                div().w(px(720.)).h(px(220.)).child(self.view.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

/// Drive `fill` every tick and publish `buffer`, for as long as the demo is open.
fn drive<V: Render>(
    view: Entity<V>,
    label: &'static str,
    log: Entity<EventLog>,
    buffer: SampleBuffer,
    mut fill: impl FnMut(&SampleBuffer) + 'static,
    cx: &mut App,
) -> AnyView {
    fill(&buffer);
    buffer.publish(cx);
    cx.new(|cx: &mut Context<SignalDemo<V>>| {
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                executor
                    .timer(std::time::Duration::from_millis(TICK_MS))
                    .await;
                fill(&buffer);
                if this.update(cx, |_, cx| buffer.publish(cx)).is_err() {
                    break;
                }
            }
        });
        SignalDemo {
            view,
            label,
            log,
            _task: task,
        }
    })
    .into()
}

fn scope(window: &mut Window, cx: &mut App) -> AnyView {
    let buffer = SampleBuffer::new(2, 2048);
    let view = Scope::new(
        &buffer,
        ScopeOptions::default()
            .channels(2)
            .window(512)
            .trigger(Trigger::RisingZero),
        cx,
    );
    Scope::register(&view, "showcase.scope", window, cx);
    let log = EventLog::new(cx);
    EventLog::watch::<ScopeEvent, _>(&log, &view, cx);
    // One tick's frames, interleaved: a 440 Hz sine, and a 660 Hz sine with noise.
    let frames = (RATE * TICK_MS as f32 / 1000.0) as usize;
    let mut block = vec![0.0; frames * 2];
    let (mut phase, mut noise) = (0.0f32, Noise(0x9e37_79b9));
    let step = std::f32::consts::TAU / RATE;
    let fill = move |buffer: &SampleBuffer| {
        for [left, right] in block.as_chunks_mut::<2>().0 {
            phase = (phase + step) % (std::f32::consts::TAU * 100.0);
            *left = 0.8 * (440.0 * phase).sin();
            *right = 0.5 * (660.0 * phase).sin() + 0.2 * noise.next();
        }
        buffer.push_interleaved(&block);
    };
    drive(
        view,
        "440 Hz sine and 660 Hz sine with noise, 512 samples wide",
        log,
        buffer,
        fill,
        cx,
    )
}

fn spectrum(window: &mut Window, cx: &mut App) -> AnyView {
    const BINS: usize = 1025;
    let buffer = SampleBuffer::new(1, BINS);
    let view = Spectrum::new(&buffer, SpectrumOptions::default().sample_rate(RATE), cx);
    Spectrum::register(&view, "showcase.spectrum", window, cx);
    let log = EventLog::new(cx);
    EventLog::watch::<SpectrumEvent, _>(&log, &view, cx);
    // A synthetic analysis frame (no FFT): a pink noise floor and the harmonics of a
    // fundamental that sweeps slowly between 110 and 440 Hz.
    let hz_per_bin = RATE / 2.0 / (BINS - 1) as f32;
    let mut bins = vec![0.0; BINS];
    let (mut t, mut noise) = (0.0f32, Noise(0x2545_f491));
    let fill = move |buffer: &SampleBuffer| {
        t += TICK_MS as f32 / 1000.0;
        let f0 = 220.0 * 2f32.powf((t * 0.25).sin());
        for (k, bin) in bins.iter_mut().enumerate() {
            let hz = (k as f32 * hz_per_bin).max(1.0);
            *bin = 0.003 * (1000.0 / hz).sqrt() * (1.0 + 0.6 * noise.next());
        }
        for n in 1..=12 {
            let at = f0 * n as f32 / hz_per_bin;
            let amplitude = 0.4 / n as f32;
            let centre = at.round() as i64;
            for k in centre - 2..=centre + 2 {
                if let Some(bin) = usize::try_from(k).ok().and_then(|k| bins.get_mut(k)) {
                    let d = k as f32 - at;
                    *bin += amplitude * (-d * d).exp();
                }
            }
        }
        buffer.replace(&bins);
    };
    drive(
        view,
        "Harmonics of a sweeping 110-440 Hz tone over pink noise",
        log,
        buffer,
        fill,
        cx,
    )
}

/// Both layouts over one table; a pick in either moves the host's position in both.
struct Wavetables {
    stacked: Entity<Wavetable>,
    strip: Entity<Wavetable>,
    log: Entity<EventLog>,
}

impl Render for Wavetables {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                "Stacked",
                div()
                    .h(px(180.))
                    .overflow_hidden()
                    .child(self.stacked.clone()),
            ),
            example(
                "Strip (scroll to see every frame)",
                div().h(px(90.)).overflow_hidden().child(self.strip.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

fn wavetable(window: &mut Window, cx: &mut App) -> AnyView {
    const FRAMES: usize = 64;
    const LEN: usize = 2048;
    let table = SampleBuffer::new(1, FRAMES * LEN);
    let mut samples = Vec::with_capacity(FRAMES * LEN);
    for f in 0..FRAMES {
        let t = f as f32 / (FRAMES - 1) as f32;
        for i in 0..LEN {
            let phase = i as f32 / LEN as f32;
            let sine = (std::f32::consts::TAU * phase).sin();
            let saw = 2.0 * phase - 1.0;
            samples.push(0.8 * (sine * (1.0 - t) + saw * t));
        }
    }
    table.replace(&samples);
    let stacked = Wavetable::new(&table, WavetableOptions::default().frame_len(LEN), cx);
    let strip = Wavetable::new(
        &table,
        WavetableOptions::default()
            .frame_len(LEN)
            .layout(WavetableLayout::Strip),
        cx,
    );
    Wavetable::register(&stacked, "showcase.wavetable", window, cx);
    let log = EventLog::new(cx);
    EventLog::watch::<WavetableEvent, _>(&log, &stacked, cx);
    EventLog::watch::<WavetableEvent, _>(&log, &strip, cx);
    // The host owns the position: a pick in either view moves both.
    for source in [&stacked, &strip] {
        let (a, b) = (stacked.clone(), strip.clone());
        cx.subscribe(source, move |_, event: &WavetableEvent, cx| {
            let (WavetableEvent::Picked { position, .. }
            | WavetableEvent::PickEnded { position, .. }) = *event;
            for view in [&a, &b] {
                view.update(cx, |w, cx| w.set_position(position, cx));
            }
        })
        .detach();
    }
    for view in [&stacked, &strip] {
        view.update(cx, |w, cx| w.set_position(3.0, cx));
    }
    cx.new(|_| Wavetables {
        stacked,
        strip,
        log,
    })
    .into()
}

struct Holder<V: 'static>(Entity<V>, &'static str, f32, Entity<EventLog>);

impl<V: Render> Render for Holder<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                self.1,
                div().h(px(self.2)).overflow_hidden().child(self.0.clone()),
            ),
            example("Events", self.3.clone()),
        ])
    }
}

fn hold<V: Render>(
    e: Entity<V>,
    label: &'static str,
    h: f32,
    log: Entity<EventLog>,
    cx: &mut App,
) -> AnyView {
    cx.new(|_| Holder(e, label, h, log)).into()
}

fn time_ruler(window: &mut Window, cx: &mut App) -> AnyView {
    use ruler_model::{LocatorId, RulerAction, RulerModel, ruler_store};
    let format = TimeFormat::Musical {
        ticks_per_beat: 480,
        beats_per_bar: 4,
    };
    let mut model = RulerModel::new(0.0..32.0, format);
    model.apply(RulerAction::AddLocator {
        id: LocatorId(1),
        name: "Verse".into(),
        time: 4.,
    });
    model.apply(RulerAction::AddLocator {
        id: LocatorId(2),
        name: "Chorus".into(),
        time: 20.,
    });
    model.apply(RulerAction::RecolorLocator {
        id: LocatorId(2),
        color: Some(ColorName::Grape),
    });
    model.apply(RulerAction::SetRange { range: 8.0..16.0 });
    let store = ruler_store(model, 100, cx);
    let ruler = TimeRuler::new(store, Axis::new(0., 32., 640.), cx);
    ruler.update(cx, |r, cx| r.set_loop_toggle(true, cx));
    TimeRuler::register(&ruler, "showcase.time-ruler", window, cx);
    let log = EventLog::new(cx);
    EventLog::watch::<RulerEvent, _>(&log, &ruler, cx);
    EventLog::watch::<LocatorEvent, _>(&log, &ruler, cx);
    hold(ruler, "Loop and locators", 24., log, cx)
}

const DAY: f64 = 86_400.0;

const EDGES: [ResizeEdges; 4] = [
    ResizeEdges::Both,
    ResizeEdges::Start,
    ResizeEdges::End,
    ResizeEdges::None,
];

/// Live editing options shared by the Gantt and track demos: which edges resize, and a
/// global lock. Changing an option touches only the timeline view, not the shell.
struct EditOptions<V: 'static> {
    view: Entity<V>,
    label: &'static str,
    height: f32,
    edges: Entity<SegmentedControl>,
    lock: Entity<SegmentedControl>,
    style: Entity<SegmentedControl>,
    grid: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    note: &'static str,
    _subs: [gpui_kit::Subscription; 4],
}

const LOCK_STYLES: [LockStyle; 4] = [
    LockStyle::Badge,
    LockStyle::Dimmed,
    LockStyle::Hatched,
    LockStyle::None,
];

trait Editable: Render {
    /// Labels for the snapping / keyboard-step choices.
    const GRID: [&'static str; 3];
    fn set_edges(&mut self, edges: ResizeEdges, cx: &mut Context<Self>);
    fn set_all_editable(&mut self, editable: bool, cx: &mut Context<Self>);
    fn set_grid(&mut self, choice: usize, cx: &mut Context<Self>);
    fn set_style(&mut self, style: LockStyle, cx: &mut Context<Self>);
    fn watch(log: &Entity<EventLog>, view: &Entity<Self>, cx: &mut App);
}

impl Editable for GanttView {
    const GRID: [&'static str; 3] = ["Arrow step: 1 day", "1 week", "free"];
    fn set_grid(&mut self, choice: usize, cx: &mut Context<Self>) {
        self.set_key_step(
            [Some(DAY), Some(7. * DAY), None]
                .get(choice)
                .copied()
                .flatten(),
        );
        cx.notify();
    }
    fn watch(log: &Entity<EventLog>, view: &Entity<Self>, cx: &mut App) {
        EventLog::watch::<GanttEvent, _>(log, view, cx);
    }
    fn set_style(&mut self, style: LockStyle, cx: &mut Context<Self>) {
        self.set_lock_style(style, style, cx)
    }
    fn set_edges(&mut self, e: ResizeEdges, cx: &mut Context<Self>) {
        self.set_resize_edges(e, cx)
    }
    fn set_all_editable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_editable(on, cx)
    }
}

impl Editable for TracksView {
    const GRID: [&'static str; 3] = ["Snap: 0.25s", "1s", "off"];
    fn set_grid(&mut self, choice: usize, cx: &mut Context<Self>) {
        self.set_snap([Some(0.25), Some(1.0), None].get(choice).copied().flatten());
        cx.notify();
    }
    fn watch(log: &Entity<EventLog>, view: &Entity<Self>, cx: &mut App) {
        EventLog::watch::<TracksEvent, _>(log, view, cx);
    }
    fn set_style(&mut self, style: LockStyle, cx: &mut Context<Self>) {
        self.set_lock_style(style, style, cx)
    }
    fn set_edges(&mut self, e: ResizeEdges, cx: &mut Context<Self>) {
        self.set_resize_edges(e, cx)
    }
    fn set_all_editable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_editable(on, cx)
    }
}

fn with_options<V: Editable>(
    view: Entity<V>,
    label: &'static str,
    height: f32,
    note: &'static str,
    cx: &mut App,
) -> Entity<EditOptions<V>> {
    let edges = SegmentedControl::new(["Resize: both", "Start", "End", "None"], cx);
    let lock = SegmentedControl::new(["Editable", "Locked"], cx);
    let style = SegmentedControl::new(["Lock: badge", "Dimmed", "Hatched", "None"], cx);
    let grid = SegmentedControl::new(V::GRID, cx);
    view.update(cx, |view, cx| view.set_grid(0, cx));
    for c in [&edges, &lock, &style, &grid] {
        c.update(cx, |c, cx| c.update_style(|s| s.size = Some(Size::Xs), cx));
    }
    let log = EventLog::new(cx);
    V::watch(&log, &view, cx);
    cx.new(|cx| {
        let v1 = view.clone();
        let v2 = view.clone();
        let v3 = view.clone();
        let v4 = view.clone();
        let s3 = cx.subscribe(&style, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            let style = LOCK_STYLES.get(*i).copied().unwrap_or_default();
            v3.update(cx, |v, cx| v.set_style(style, cx));
        });
        let s4 = cx.subscribe(&grid, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            v4.update(cx, |v, cx| v.set_grid(*i, cx));
        });
        let s1 = cx.subscribe(&edges, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            let edges = EDGES.get(*i).copied().unwrap_or_default();
            v1.update(cx, |v, cx| v.set_edges(edges, cx));
        });
        let s2 = cx.subscribe(&lock, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            v2.update(cx, |v, cx| v.set_all_editable(*i == 0, cx));
        });
        EditOptions {
            view,
            label,
            height,
            edges,
            lock,
            style,
            grid,
            log,
            note,
            _subs: [s1, s2, s3, s4],
        }
    })
}

impl<V: Editable> Render for EditOptions<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                "Options",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.))
                    .child(self.edges.clone())
                    .child(self.lock.clone())
                    .child(self.style.clone())
                    .child(self.grid.clone())
                    .child(Text::new(self.note).size(Size::Xs).dimmed(true)),
            ),
            example(
                self.label,
                div()
                    .h(px(self.height))
                    .overflow_hidden()
                    .child(self.view.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

fn gantt(_: &mut Window, cx: &mut App) -> AnyView {
    gantt_options(cx).into()
}

fn gantt_options(cx: &mut App) -> Entity<EditOptions<GanttView>> {
    let start = 20_400.0 * DAY;
    let t = |id, name: &str, d: f64, after: &[u32]| Task {
        id,
        name: name.into(),
        not_before: start,
        duration: d * DAY,
        after: after.to_vec(),
    };
    let v = GanttView::new(
        vec![
            t(1, "Research", 3.0, &[]),
            t(2, "Design", 4.0, &[1]),
            t(3, "Build", 8.0, &[2]),
            t(4, "Docs", 3.0, &[2]),
            t(5, "QA", 3.0, &[3]),
            t(6, "Launch", 1.0, &[4, 5]),
        ],
        TimeFormat::Days,
        cx,
    );
    // Item locks keep their own small badge; global lock does not change styling.
    v.update(cx, |v, cx| {
        v.set_focusable(Some(true), cx);
        v.set_locked(6, true, cx);
    });
    with_options(
        v,
        "Project plan (critical path in red; Launch is locked)",
        280.,
        "Select a bar. ←/→ move by the Arrow step, Shift+←/→ resize the end, and Alt+←/→ resize the start.",
        cx,
    )
}

fn tracks(_: &mut Window, cx: &mut App) -> AnyView {
    let mk = |clips: &[(f64, f64)]| {
        let mut t = Track::default();
        for (s, l) in clips {
            t.insert(*s, *l);
        }
        t
    };
    let v = TracksView::new(
        vec![
            ("Drums".into(), mk(&[(0.0, 4.0), (5.0, 3.0)])),
            ("Bass".into(), mk(&[(1.0, 6.0)])),
            ("Keys".into(), mk(&[(2.0, 1.5), (4.0, 1.5), (6.0, 2.0)])),
            ("Vocals".into(), mk(&[(3.0, 5.0)])),
        ],
        TimeFormat::Seconds,
        10.0,
        cx,
    );

    // Lock the vocal take.
    v.update(cx, |v, cx| {
        v.set_focusable(Some(true), cx);
        // A song longer than the view: pan with the time bar, drag its thumb edges to zoom.
        v.set_time_scrollbar(true, cx);
        v.set_row_scrollbar(true, cx);
        v.set_time_extent(Some((0.0, 30.0)), cx);
        if let Some(id) = v
            .tracks(cx)
            .get(3)
            .and_then(|row| row.track.clips().first())
            .map(|c| c.id)
        {
            v.set_locked(
                guiraffe_timeline::tracks_model::ClipRef::new(3, id),
                true,
                cx,
            );
        }
    });
    with_options(
        v,
        "Four tracks, 0.25s snap (vocals locked)",
        220.,
        "←/→ move a clip. Shift+←/→ trim its end. Alt+←/→ trim its start. Menu or Shift+F10 requests its menu.",
        cx,
    )
    .into()
}

fn dope(_: &mut Window, cx: &mut App) -> AnyView {
    let view = DopeSheet::new(
        vec![
            Channel::group(
                "Scene summary",
                vec![
                    Channel::group(
                        "Camera",
                        vec![
                            Channel::with_keyframes(
                                "position.x",
                                vec![
                                    Key::new(0., 0., Interp::Constant),
                                    Key::new(0.5, 0., Interp::Bezier),
                                    Key::new(1., 1., Interp::Linear),
                                    Key::new(2., 1., Interp::Constant),
                                ],
                            )
                            .with_color(ColorName::Blue),
                            Channel::with_keyframes(
                                "position.y",
                                vec![
                                    Key::new(0., 0., Interp::Bezier),
                                    Key::new(0.75, 1., Interp::Bezier),
                                    Key::new(1.5, 0., Interp::Bezier),
                                ],
                            )
                            .with_color(ColorName::Teal),
                        ],
                    )
                    .with_color(ColorName::Violet),
                    Channel::group(
                        "Object",
                        vec![
                            Channel::new("rotation", vec![0.25, 1.25, 2.25])
                                .with_color(ColorName::Orange),
                            Channel::with_keyframes(
                                "opacity",
                                vec![
                                    Key::new(0., 0., Interp::Constant),
                                    Key::new(0.2, 1., Interp::Constant),
                                    Key::new(2.8, 1., Interp::Constant),
                                    Key::new(3., 0., Interp::Constant),
                                ],
                            )
                            .with_color(ColorName::Pink),
                        ],
                    )
                    .with_color(ColorName::Orange),
                ],
            )
            .with_color(ColorName::Violet),
        ],
        TimeFormat::Frames(24.),
        3.,
        cx,
    );
    view.update(cx, |view, cx| {
        view.set_focusable(true, cx);
        view.press(2, view.axis().x(0.5), cx);
        view.release(cx);
    });
    let lock = SegmentedControl::new(["Editable", "Locked"], cx);
    let style = SegmentedControl::new(["Lock: badge", "Dimmed", "Hatched", "None"], cx);
    for c in [&lock, &style] {
        c.update(cx, |c, cx| c.update_style(|s| s.size = Some(Size::Xs), cx));
    }
    let log = EventLog::new(cx);
    EventLog::watch::<DopeEvent, _>(&log, &view, cx);
    cx.new(|cx| {
        let target = view.clone();
        let sub = cx.subscribe(&lock, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            target.update(cx, |view, cx| view.set_editable(*i == 0, cx));
        });
        let target = view.clone();
        let sub2 = cx.subscribe(&style, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            let style = LOCK_STYLES.get(*i).copied().unwrap_or_default();
            target.update(cx, |view, cx| view.set_lock_style(style, cx));
        });
        DopeDemo {
            view,
            lock,
            style,
            log,
            _sub: [sub, sub2],
        }
    })
    .into()
}
struct DopeDemo {
    view: Entity<DopeSheet>,
    lock: Entity<SegmentedControl>,
    style: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    _sub: [gpui_kit::Subscription; 2],
}
impl Render for DopeDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                "Options",
                div()
                    .flex()
                    .gap(px(16.))
                    .child(self.lock.clone())
                    .child(self.style.clone()),
            ),
            example(
                "24 fps · Shift-click / box select · Tab to focus · Ctrl+A / Ctrl+D · Delete · Arrows",
                div().h(px(260.)).child(self.view.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

fn dope_curves(_: &mut Window, cx: &mut App) -> AnyView {
    use guiraffe_timeline::dope_sheet::{
        DopeChannel, DopeDoc, DopeKey, NumberFormat, ValueBounds, dope_store,
    };
    use guiraffe_timeline::value_axis::{LogAxis, ValueAxis};
    use std::rc::Rc;
    let doc = DopeDoc::new(vec![
        DopeChannel::value(
            1,
            "Cutoff",
            vec![
                DopeKey::new(1, 0.0, 200.0, Interp::Bezier),
                DopeKey::new(2, 1.0, 4_000.0, Interp::EaseOut),
                DopeKey::new(3, 2.5, 800.0, Interp::Linear),
                DopeKey::new(4, 4.0, 12_000.0, Interp::Linear),
            ],
            ValueBounds::new(20.0, 20_000.0),
        )
        .with_color(ColorName::Blue)
        .with_format(NumberFormat::new(0, "Hz")),
        DopeChannel::value(
            2,
            "Gain",
            vec![
                DopeKey::new(5, 0.0, 0.8, Interp::Linear),
                DopeKey::new(6, 2.0, 0.3, Interp::Bezier),
                DopeKey::new(7, 3.5, 0.9, Interp::Linear),
            ],
            ValueBounds::new(0.0, 1.0),
        )
        .with_color(ColorName::Orange)
        .with_format(NumberFormat::new(0, "%").with_scale(100.0)),
    ]);
    let store = dope_store(doc, 100, cx);
    let view = DopeCurves::new(store, TimeFormat::Frames(24.), 4.0, cx);
    view.update(cx, |v, cx| {
        v.set_focusable(true, cx);
        v.set_home(Some((0.0, 4.0)));
        // Cutoff follows a log taper; Gain stays linear.
        v.set_value_axes(
            Some(Rc::new(|c: &DopeChannel| {
                (c.name.as_str() == "Cutoff")
                    .then(|| Rc::new(LogAxis::new(20.0)) as Rc<dyn ValueAxis>)
            })),
            cx,
        );
    });
    let tools = SegmentedControl::new(["Select", "Draw", "Erase"], cx);
    let active = SegmentedControl::new(["Cutoff", "Gain"], cx);
    for c in [&tools, &active] {
        c.update(cx, |c, cx| c.update_style(|s| s.size = Some(Size::Xs), cx));
    }
    let log = EventLog::new(cx);
    EventLog::watch::<DopeCurvesEvent, _>(&log, &view, cx);
    cx.new(|cx| {
        let target = view.clone();
        let sub = cx.subscribe(&tools, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            let tool = [CurveTool::Select, CurveTool::Draw, CurveTool::Erase]
                .get(*i)
                .copied()
                .unwrap_or_default();
            target.update(cx, |v, cx| v.set_tool(tool, cx));
        });
        let target = view.clone();
        let sub2 = cx.subscribe(&active, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            let id = guiraffe_timeline::dope_sheet::ChannelId(*i as u64 + 1);
            target.update(cx, |v, cx| v.set_active(Some(id), cx));
        });
        CurvesDemo {
            view,
            tools,
            active,
            log,
            _sub: [sub, sub2],
        }
    })
    .into()
}
struct CurvesDemo {
    view: Entity<DopeCurves>,
    tools: Entity<SegmentedControl>,
    active: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    _sub: [gpui_kit::Subscription; 2],
}
impl Render for CurvesDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                "Tool · channel to draw on",
                div()
                    .flex()
                    .gap(px(16.))
                    .child(self.tools.clone())
                    .child(self.active.clone()),
            ),
            example(
                "Log-taper Cutoff over linear Gain · Shift-click / box select · Shift-draw a ramp · F · Home",
                div().h(px(300.)).child(self.view.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

fn curve(_: &mut Window, cx: &mut App) -> AnyView {
    let mut c = Curve::default();
    let mut k = Key::new(0.0, 0.0, Interp::Bezier);
    k.out_handle = (0.4, 0.0);
    c.set(k);
    let mut k = Key::new(1.0, 1.0, Interp::Linear);
    k.in_handle = (-0.4, 0.0);
    c.set(k);
    c.set(Key::new(2.0, 0.3, Interp::Constant));
    c.set(Key::new(3.0, 0.8, Interp::Linear));
    let view = CurveView::new(c, 0.0, 3.0, -0.2, 1.2, cx);
    let mut secondary = Curve::default();
    secondary.set(Key::new(0., 0.8, Interp::Linear));
    secondary.set(Key::new(3., 0.2, Interp::Linear));
    view.update(cx, |v, cx| {
        v.add_curve(
            CurveSeries::new("Opacity", secondary, ColorName::Orange),
            cx,
        );
        v.select_key(0, 0, cx);
    });
    let interp = SegmentedControl::new(["Constant", "Linear", "Bezier"], cx);
    let tangent = SegmentedControl::new(["Free", "Aligned", "Mirrored", "Flat"], cx);
    cx.new(|cx| {
        let a = view.clone();
        let b = view.clone();
        let s1 = cx.subscribe(&interp, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            a.update(cx, |v, cx| {
                v.set_interpolation(
                    [Interp::Constant, Interp::Linear, Interp::Bezier]
                        .get(*i)
                        .copied()
                        .unwrap_or(Interp::Linear),
                    cx,
                );
            });
        });
        let s2 = cx.subscribe(&tangent, move |_, _, e: &SegmentedEvent, cx| {
            let SegmentedEvent::Selected { index: i, .. } = e else {
                return;
            };
            b.update(cx, |v, _| {
                v.set_tangent_mode(
                    [
                        TangentMode::Free,
                        TangentMode::Aligned,
                        TangentMode::Mirrored,
                        TangentMode::Flat,
                    ]
                    .get(*i)
                    .copied()
                    .unwrap_or_default(),
                )
            });
        });
        let log = EventLog::new(cx);
        EventLog::watch::<CurveEvent, _>(&log, &view, cx);
        CurveDemo {
            view,
            interp,
            tangent,
            log,
            _subs: [s1, s2],
        }
    })
    .into()
}

struct CurveDemo {
    view: Entity<CurveView>,
    interp: Entity<SegmentedControl>,
    tangent: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    _subs: [gpui_kit::Subscription; 2],
}
impl Render for CurveDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let add = self.view.clone();
        let delete = self.view.clone();
        let fit = self.view.clone();
        column([
            example(
                "External editor toolbar",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Size::Sm.spacing()))
                    .child(
                        div()
                            .flex()
                            .gap(px(Size::Xs.spacing()))
                            .child(
                                Button::new("curve-add")
                                    .label("Add key")
                                    .tab_stop(false)
                                    .on_click(move |_, _, cx| {
                                        add.update(cx, |view, cx| {
                                            let time = (view.axis().start + view.axis().end()) / 2.;
                                            view.insert_at(time, cx);
                                        })
                                    }),
                            )
                            .child(
                                Button::new("curve-delete")
                                    .label("Delete key")
                                    .tab_stop(false)
                                    .on_click(move |_, _, cx| {
                                        delete.update(cx, |view, cx| {
                                            view.remove_selected(cx);
                                        })
                                    }),
                            )
                            .child(
                                Button::new("curve-fit")
                                    .label("Fit + normalize")
                                    .tab_stop(false)
                                    .on_click(move |_, _, cx| {
                                        fit.update(cx, |view, cx| view.fit_view(true, cx))
                                    }),
                            ),
                    )
                    .child(self.interp.clone())
                    .child(self.tangent.clone()),
            ),
            example(
                "Select keys to reveal tangent handles",
                div().h(px(260.)).child(self.view.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}
fn bars(_: &mut Window, cx: &mut App) -> AnyView {
    let mut model = BarCurve::new(32, -1., 1.);
    model.bipolar = true;
    model.set_steps(Some(16));
    model.draw((0., -0.8), (15., 0.8));
    model.draw((16., 0.8), (31., -0.4));
    let view = BarCurveView::new(model, cx);
    let log = EventLog::new(cx);
    EventLog::watch::<BarEvent, _>(&log, &view, cx);
    hold(
        view,
        "32 bars · bipolar · 16 steps · drag to draw",
        220.,
        log,
        cx,
    )
}

struct EventHistory(Entity<EventTimelineState>, Entity<EventTimelineState>);

impl Render for EventHistory {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(Text::new("Vertical").size(Size::Sm).dimmed(true))
                .child(div().h(px(275.)).child(EventTimeline::new(&self.0)))
                .into_any_element(),
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(Text::new("Horizontal").size(Size::Sm).dimmed(true))
                .child(div().h(px(158.)).child(EventTimeline::new(&self.1)))
                .into_any_element(),
        ])
    }
}

type HistoryRow = (
    u64,
    i64,
    &'static str,
    &'static str,
    &'static [&'static str],
);

fn history(
    labels: [&str; 3],
    rows: &[HistoryRow],
    endpoints: &[(u64, u64, LinkKind)],
    cx: &mut App,
) -> AnyView {
    let colors = [ColorName::Blue, ColorName::Teal, ColorName::Grape];
    let make_model = || {
        let tracks = labels
            .into_iter()
            .zip(colors)
            .enumerate()
            .map(|(id, (label, color))| EventTrack {
                id: id as u64,
                label: label.into(),
                color: Some(color),
            })
            .collect();
        let events = rows
            .iter()
            .enumerate()
            .map(
                |(id, &(track, position, label, content, tags))| TimelineEvent {
                    id: id as u64,
                    track,
                    position,
                    label: label.into(),
                    content: Some(content.into()),
                    tags: tags.iter().map(|tag| (*tag).into()).collect(),
                    color: (label == "Publish").then_some(ColorName::Green),
                },
            )
            .collect();
        let links = endpoints
            .iter()
            .map(|&(source, destination, kind)| EventLink {
                source,
                destination,
                kind,
                color: (kind == LinkKind::Merge && destination == 5).then_some(ColorName::Violet),
            })
            .collect();
        EventModel::new(tracks, events, links)
    };
    let (Ok(vertical), Ok(horizontal)) = (make_model(), make_model()) else {
        return cx.new(|_| InvalidHistory).into();
    };
    let vertical = cx.new(|cx| {
        EventTimelineState::new(vertical, cx)
            .size(Size::Sm)
            .focusable(true)
    });
    let horizontal = cx.new(|cx| {
        EventTimelineState::new(horizontal, cx)
            .orientation(EventOrientation::Horizontal)
            .size(Size::Xs)
            .focusable(true)
            .item_content(|item, _, _| {
                div()
                    .truncate()
                    .child(
                        Text::new(item.content.as_deref().unwrap_or_default().to_owned())
                            .size(Size::Xs)
                            .dimmed(true),
                    )
                    .into_any_element()
            })
    });
    cx.new(|_| EventHistory(vertical, horizontal)).into()
}

struct InvalidHistory;

impl Render for InvalidHistory {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("Invalid event history")
    }
}

fn git_history(_: &mut Window, cx: &mut App) -> AnyView {
    history(
        ["main", "release/0.2", "fix/focus"],
        &[
            (0, 0, "Prepare release", "f312cad · Update changelog", &[]),
            (1, 0, "Cut release", "6bd829e · Release branch", &["0.2"]),
            (1, 0, "Pin dependencies", "fa401c1 · Refresh lockfile", &[]),
            (
                2,
                1,
                "Preserve focus",
                "d119b3f · Restore keyboard focus",
                &[],
            ),
            (
                1,
                2,
                "Merge focus fix",
                "3d81cf4 · Verify both backends",
                &[],
            ),
            (0, 3, "Publish", "1b4f2f0 · Release GUIraffe", &["v0.2.0"]),
        ],
        &[
            (0, 1, LinkKind::Branch),
            (2, 3, LinkKind::Branch),
            (3, 4, LinkKind::Merge),
            (4, 5, LinkKind::Merge),
        ],
        cx,
    )
}

fn concurrent_processes(_: &mut Window, cx: &mut App) -> AnyView {
    history(
        ["Coordinator", "API worker", "UI worker"],
        &[
            (
                0,
                0,
                "Dispatch workers",
                "Run 47 · Two independent jobs",
                &[],
            ),
            (1, 1, "Run contract tests", "68 requests checked", &[]),
            (1, 1, "Upload trace", "Saved request timings", &[]),
            (2, 1, "Run visual tests", "Light and dark snapshots", &[]),
            (2, 2, "Upload captures", "Four references checked", &[]),
            (0, 3, "Join results", "All checks passed", &["Passed"]),
        ],
        &[
            (0, 1, LinkKind::Branch),
            (0, 3, LinkKind::Branch),
            (2, 5, LinkKind::Merge),
            (4, 5, LinkKind::Merge),
        ],
        cx,
    )
}

/// The waveform demo's host: it owns the markers and fades and writes back each commit.
struct WaveformDemo {
    view: Entity<WaveformView>,
    slices: Entity<SliceList>,
    log: Entity<EventLog>,
    _edits: gpui_kit::Subscription,
}

impl Render for WaveformDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        column([
            example(
                "Stereo clip, 2 s at 48 kHz",
                div().h(px(160.)).overflow_hidden().child(self.view.clone()),
            ),
            example(
                "Slices",
                div()
                    .h(px(90.))
                    .overflow_hidden()
                    .child(self.slices.clone()),
            ),
            example("Events", self.log.clone()),
        ])
    }
}

fn waveform(_: &mut Window, cx: &mut App) -> AnyView {
    const FRAMES: usize = 96_000;
    let wave = |amp: f32| -> Vec<f32> {
        (0..FRAMES)
            .map(|i| {
                let env = (-((i % 12_000) as f32) / 2_500.0).exp();
                amp * env * (i as f32 * 0.07).sin()
            })
            .collect()
    };
    let (left, right) = (wave(0.9), wave(0.6));
    let peaks = WaveformPeaks::from_samples(48_000.0, &[&left, &right], 16, 4)
        .ok()
        .map(std::sync::Arc::new);
    let markers = WaveformMarkers::new(vec![
        Marker::new(1, MarkerKind::Start, 6_000),
        Marker::new(2, MarkerKind::End, 90_000),
        Marker::new(3, MarkerKind::LoopStart, 24_000),
        Marker::new(4, MarkerKind::LoopEnd, 72_000),
        Marker::new(5, MarkerKind::Slice, 36_000),
        Marker::new(6, MarkerKind::Slice, 48_000).locked(true),
        Marker::new(7, MarkerKind::Slice, 60_000),
        Marker::new(8, MarkerKind::Warp, 12_000),
    ])
    .with_loop_crossfade(4_000);
    let fades = FadeCurve {
        fade_in: Fade {
            frames: 3_000,
            shape: FadeShape::EqualPower,
        },
        fade_out: Fade {
            frames: 6_000,
            shape: FadeShape::SCurve,
        },
    };
    let view = WaveformView::new(peaks, cx);
    view.update(cx, |v, cx| {
        v.set_markers(markers.clone(), cx);
        v.set_fades(Some(fades), cx);
        v.set_snap(
            WaveformSnap {
                grid: Some(6_000.0),
                ..Default::default()
            },
            cx,
        );
    });
    let slices = SliceList::new(48_000.0, cx);
    slices.update(cx, |l, cx| l.set_markers(&markers, FRAMES as u64, cx));
    let log = EventLog::new(cx);
    EventLog::watch::<WaveformEvent, _>(&log, &view, cx);
    EventLog::watch::<SliceListEvent, _>(&log, &slices, cx);
    cx.new(|cx| {
        let list = slices.clone();
        let edits = cx.subscribe(&view, move |_, view, e: &WaveformEvent, cx| {
            view.update(cx, |v, cx| match e {
                WaveformEvent::MarkerMoved {
                    id,
                    frame,
                    committed: true,
                    ..
                } => {
                    let mut m = v.markers().clone();
                    if let Some(marker) = m.markers.iter_mut().find(|m| m.id == *id) {
                        marker.frame = *frame;
                    }
                    list.update(cx, |l, cx| l.set_markers(&m, FRAMES as u64, cx));
                    v.set_markers(m, cx);
                }
                WaveformEvent::FadeChanged {
                    edge,
                    fade,
                    committed: true,
                    ..
                } => {
                    let mut f = v.fades().unwrap_or_default();
                    f.set(*edge, *fade);
                    v.set_fades(Some(f), cx);
                }
                WaveformEvent::LoopCrossfadeChanged {
                    frames,
                    committed: true,
                    ..
                } => {
                    let m = v.markers().clone().with_loop_crossfade(*frames);
                    v.set_markers(m, cx);
                }
                WaveformEvent::Seek { frame, .. } => v.set_playhead(Some(*frame), cx),
                _ => {}
            });
        });
        WaveformDemo {
            view,
            slices,
            log,
            _edits: edits,
        }
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Focusable, TestAppContext,
        test::{TestQueryExt, TestWindowExt},
    };

    struct GanttDemo(Entity<EditOptions<GanttView>>);

    impl Render for GanttDemo {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    #[gpui_kit::test]
    fn gantt_bar_click_and_live_grid_knob_control_arrow_step(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let options = cx.update(gantt_options);
        let (_, window) = cx.add_window_view(|_, _| GanttDemo(options.clone()));
        window.update(|w, cx| w.render_frame(cx));
        let gantt = options.read_with(window, |opts, _| opts.view.clone());
        let start = |window: &mut gpui_kit::VisualTestContext| {
            gantt.read_with(window, |view, _| {
                view.schedule().as_ref().expect("schedule")[&1].early_start
            })
        };
        let before = start(window);
        window.update(|w, cx| {
            w.click(("gantt-bar", 0usize), cx);
            assert!(gantt.read(cx).focus_handle(cx).is_focused(w));
            w.press("right", cx);
        });
        assert_eq!(start(window), before + DAY);
        let week = window.update(|w, _| w.find_by_label("1 week").bounds().center());
        window.simulate_click(week, Default::default());
        assert_eq!(
            options.read_with(window, |opts, cx| opts
                .grid
                .read(cx)
                .selected_index(cx)
                .unwrap_or(0)),
            1
        );
        window.update(|w, cx| {
            w.render_frame(cx);
            w.click(("gantt-bar", 0usize), cx);
            w.press("right", cx);
        });
        assert_eq!(start(window), before + 8. * DAY);
    }
}
