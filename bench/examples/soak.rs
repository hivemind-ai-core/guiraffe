//! Headless CPU interaction timing. Samples include GPUI event dispatch and render/paint.
#[cfg(any(all(test, target_os = "linux"), feature = "warm-repaint-probe"))]
#[path = "mounted/warm_repaint.rs"]
mod warm_repaint;

#[cfg(not(any(all(test, target_os = "linux"), feature = "warm-repaint-probe")))]
mod warm_repaint {
    pub fn enabled() -> bool {
        false
    }

    pub fn measure(_: &mut guiraffe_gpui::Window, _: &mut guiraffe_gpui::App) -> super::Result<()> {
        Err("rebuild with --features warm-repaint-probe".into())
    }
}
use guiraffe_charts::{Channels, ChartOptions, ChartSpec, ChartView, Layer, Mark, Stream};
use guiraffe_flow::{
    Flow, FlowOptions,
    core::{Edge, Graph, Node, Point, Viewport},
};
use guiraffe_gpui::{
    AppContext, Bounds, MouseButton, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext,
    TestDispatcher, TouchPhase, VisualTestContext, WindowBounds, WindowOptions, point, px,
    test::TestWindowExt,
};

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{Channel, DopeSheet};
use std::time::{Duration, Instant};

fn open_soak_window<V: guiraffe_gpui::Render>(
    options: WindowOptions,
    cx: &mut guiraffe_gpui::App,
    build: impl FnOnce(&mut guiraffe_gpui::Window, &mut guiraffe_gpui::App) -> guiraffe_gpui::Entity<V>,
) -> anyhow::Result<(guiraffe_gpui::AnyWindowHandle, guiraffe_gpui::Entity<V>)> {
    use guiraffe_gpui::{
        AnyView, AppContext, Context, IntoElement, Render, StyleRefinement, Styled, Window,
    };

    struct ReplayHost(AnyView);
    impl Render for ReplayHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0
                .clone()
                .cached(StyleRefinement::default().size_full())
        }
    }

    if !warm_repaint::enabled() {
        return guiraffe_components::kit::base::open_window(options, cx, build);
    }

    let mut view = None;
    let (window, _) = guiraffe_components::kit::base::open_window(options, cx, |window, cx| {
        let child = build(window, cx);
        view = Some(child.clone());
        cx.new(|_| ReplayHost(child.into()))
    })?;
    Ok((
        window,
        view.ok_or_else(|| anyhow::anyhow!("missing soak view"))?,
    ))
}

fn memory_kib() -> Result<[u64; 2]> {
    let rollup = std::fs::read_to_string("/proc/self/smaps_rollup")?;
    let read = |field: &str| -> Result<u64> {
        Ok(rollup
            .lines()
            .find_map(|line| line.strip_prefix(field))
            .and_then(|value| value.split_whitespace().next())
            .ok_or_else(|| format!("missing {field} in smaps_rollup"))?
            .parse()?)
    };
    Ok([read("Rss:")?, read("Pss:")?])
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn finish_replay_frame(window: &mut VisualTestContext) {
    window.run_until_parked();
    // Text snapshots are test-only. A retained Fast root might not render
    // to clear them, so discard them at the replay boundary ourselves.
    window.update(|window, _| guiraffe_components::kit::base::test_support::begin_frame(window));
}

/// `SOAK_SCALE=n` divides every dataset size by `n` (profiling under callgrind).
fn scaled(size: usize) -> usize {
    #[cfg(all(test, target_os = "linux"))]
    if let Some(items) = warm_repaint::test_items() {
        return items;
    }
    if let Ok(size) = std::env::var("SOAK_ITEMS") {
        return size.parse::<usize>().expect("validated limits size").max(1);
    }
    let divisor = std::env::var("SOAK_SCALE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    (size / divisor).max(1)
}

fn flow_graph(nodes: u64) -> Result<Graph> {
    let degree = nodes.saturating_sub(1).min(2);
    Ok(Graph::from_parts(
        (0..nodes).map(|i| {
            Node::new(
                i,
                format!("Node {i}"),
                Point::new((i % 100) as f32 * 240., (i / 100) as f32 * 150.),
            )
        }),
        (0..nodes * degree).map(|i| {
            let offset = if i < nodes {
                1
            } else if nodes > 100 {
                100
            } else {
                2
            };
            Edge::new(i, i % nodes, ((i % nodes) + offset) % nodes)
        }),
    )?)
}

fn flow(
    no_minimap: bool,
    mount_started: Instant,
    run: impl FnOnce(&mut dyn FnMut(usize) -> Result<()>, Duration),
) -> Result<()> {
    let nodes = scaled(50_000) as u64;
    let graph = flow_graph(nodes)?;
    let mut cx = TestAppContext::build(TestDispatcher::new(0), Some("flow_stress"));
    let (window, view) = cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        open_soak_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                Flow::new(graph, cx)
                    .expect("validated stress graph")
                    .options(FlowOptions {
                        minimap: !no_minimap,
                        ..Default::default()
                    })
            })
        })
        .expect("window")
    });
    window.update(&mut cx, |_, w, cx| w.render_frame(cx))?;
    let mount = mount_started.elapsed();
    // The test dispatcher needs to be pumped explicitly to publish the spatial index.
    cx.run_until_parked();
    println!(
        "background_ready_us={}",
        mount_started.elapsed().as_micros()
    );
    if warm_repaint::enabled() {
        return window.update(&mut cx, |_, window, cx| warm_repaint::measure(window, cx))?;
    }
    let warm_replay = std::env::var_os("SOAK_FLOW_WARM_REPLAY").is_some();
    let mut frame = |i: usize| {
        let i = if warm_replay { i % 32 } else { i };
        let zoom = if i % 31 < 15 { 1.25 } else { 1. };
        view.update(&mut cx, |v, cx| {
            v.set_viewport(
                Viewport {
                    pan: Point::new(
                        -((i % 97) as f32) * 240. * zoom,
                        -((i % 490) as f32) * 150. * zoom,
                    ),
                    zoom,
                },
                cx,
            )
        })?;
        window.update(&mut cx, |_, w, cx| w.render_frame(cx))?;
        if warm_replay {
            window.update(&mut cx, |_, w, cx| {
                w.simulate_mouse_move(point(px(if i % 2 == 0 { 40. } else { 210. }), px(24.)), cx);
                w.render_frame(cx);
            })?;
        }
        Ok(())
    };
    if warm_replay {
        for i in 0..64 {
            frame(i)?;
        }
    }
    run(&mut frame, mount);
    Ok(())
}

/// Shut a test app down and say whether that released it.
///
/// The leak check reads what is left at exit, so a scenario must leave nothing behind that a
/// real app would free. Two things need help in a test app:
/// - a window from `add_window_view` is owned by the app's quit handlers and holds the app in
///   turn, so only `quit` breaks that cycle;
/// - dropping the app cancels its tasks, and a cancelled task is freed when the scheduler next
///   runs it, so the scheduler runs once more afterwards.
///
/// Otherwise whatever was pending at the last frame is abandoned, and the amount differs between
/// a short and a long run, which reads as a leak.
fn release(cx: TestAppContext) -> bool {
    let app = std::rc::Rc::downgrade(&cx.app);
    let executor = cx.executor();
    cx.quit();
    drop(cx);
    executor.run_until_parked();
    app.strong_count() == 0
}

fn timeline(run: impl FnOnce(&mut dyn FnMut(usize) -> Result<()>)) -> Result<()> {
    let mut cx = TestAppContext::build(TestDispatcher::new(0), Some("timeline_soak"));
    cx.update(|cx| {
        guiraffe_components::kit::init(cx);
        guiraffe_timeline::init(cx);
    });
    let (_, window) = cx.add_window_view(|window, cx| {
        let channels = (0..100)
            .map(|i| {
                Channel::new(
                    format!("Lane {i} · عربي 日本語 🎵"),
                    (0..scaled(1_000)).map(|k| k as f64).collect(),
                )
            })
            .collect();
        let sheet = DopeSheet::new(channels, TimeFormat::Frames(24.), 1_000., cx);
        guiraffe_components::kit::base::Root::new(sheet, window, cx)
    });
    window.update(|window, cx| window.render_frame(cx));
    window.run_until_parked();
    run(&mut |i| {
        let b = window
            .update(|window, _| window.try_find("dope-body").map(|item| item.bounds()))
            .ok_or("missing dope sheet body")?;
        let at = b.origin + point(b.size.width * 0.45, px(50.));
        if i % 4 == 0 {
            let target = at + point(px(8.), px(0.));
            window.simulate_mouse_down(at, MouseButton::Left, Default::default());
            window.simulate_mouse_move(target, Some(MouseButton::Left), Default::default());
            window.simulate_mouse_up(target, MouseButton::Left, Default::default());
        } else {
            let delta = if i % 2 == 0 { -20. } else { 20. };
            window.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                modifiers: Default::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            });
        }
        finish_replay_frame(window);
        Ok(())
    });
    if release(cx) {
        Ok(())
    } else {
        Err("the timeline app is still held after quit".into())
    }
}

fn streaming_spec(stream: Stream<u32>) -> ChartSpec {
    ChartSpec::new("Streaming observations").layer(Layer::new(
        Mark::Line,
        stream,
        Channels::new(|i: &u32| f64::from(*i), |i| (f64::from(*i) * 0.002).sin()),
    ))
}

fn charts(
    scatter: bool,
    streaming: bool,
    run: impl FnOnce(&mut dyn FnMut(usize) -> Result<()>, Duration),
) -> Result<()> {
    const STREAM_RATE: u32 = 10_000;
    let retained = if std::env::var_os("SOAK_LIMIT_PROBE").is_some() {
        scaled(STREAM_RATE as usize)
    } else {
        STREAM_RATE as usize
    };
    const STREAM_BATCH: u32 = 500;
    let mut stream = Stream::default();
    if streaming {
        stream.append((0..retained as u32).collect());
    }
    let mount_started = Instant::now();
    let cx = TestAppContext::build(TestDispatcher::new(0), Some("charts_soak"));
    cx.update(|cx| {
        guiraffe_components::kit::base::init(cx);
        guiraffe_charts::init(cx);
        guiraffe_components::kit::init(cx);
        guiraffe_core::apply(Default::default(), cx);
    });
    let (handle, view) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::maximized(None, cx))),
            ..Default::default()
        };
        open_soak_window(options, cx, |_, cx| {
            let (mark, count) = if scatter {
                (Mark::Point, scaled(1_000_000) as u32)
            } else {
                (Mark::Line, scaled(10_000_000) as u32)
            };
            let options = ChartOptions {
                legend: false,
                navigation: !streaming,
                ..Default::default()
            };
            if streaming {
                ChartView::new(streaming_spec(stream.clone()).prepare(), options, cx)
            } else {
                let spec = ChartSpec::new("Observations · عربي 日本語 🎵").layer(Layer::new(
                    mark,
                    (0..count).collect::<Vec<u32>>(),
                    Channels::new(|i: &u32| f64::from(*i), |i| (f64::from(*i) * 0.002).sin())
                        .group(move |i| if scatter { i % 100 } else { 0 }),
                ));
                ChartView::from_spec(spec, options, cx)
            }
        })
    })?;
    // TestAppContext::add_window_view drains the background work before returning.
    let mut window = VisualTestContext::from_window(handle, &cx);
    window.update(|window, cx| window.render_frame(cx));
    let first_frame = mount_started.elapsed();
    println!("first_chart_frame_us={}", first_frame.as_micros());
    window.run_until_parked();
    if !streaming {
        if window.update(|_, cx| view.read(cx).scene_build_count()) < 2 {
            return Err("full chart scene did not publish".into());
        }
        println!(
            "full_chart_scene_us={}",
            mount_started.elapsed().as_micros()
        );
    }
    if warm_repaint::enabled() {
        return window.update(warm_repaint::measure);
    }
    let stream_started = Instant::now();
    let initial = retained as u32;
    let mut next = initial;
    let mut due = initial;
    run(
        &mut |i| {
            if streaming {
                due = initial
                    + (stream_started.elapsed().as_secs_f64() * f64::from(STREAM_RATE)) as u32;
                if due.saturating_sub(next) >= STREAM_BATCH {
                    let end = due - (due - next) % STREAM_BATCH;
                    stream.append((next..end).collect());
                    stream.retain_last(retained);
                    next = end;
                    let spec = streaming_spec(stream.clone());
                    window
                        .update(|_, cx| view.update(cx, |chart, cx| chart.replace_spec(spec, cx)));
                }
            }
            let bounds = window
                .update(|window, _| window.try_find("chart-canvas").map(|item| item.bounds()))
                .ok_or("missing chart canvas")?;
            let at = bounds.origin
                + point(
                    bounds.size.width * (0.35 + 0.05 * (i % 7) as f32),
                    bounds.size.height * 0.5,
                );
            match i % 4 {
                0 => window.simulate_mouse_move(at, None, Default::default()),
                1 => window.simulate_click(at, Default::default()),
                _ => {
                    let delta = if i % 2 == 0 { 12. } else { -12. };
                    window.simulate_event(ScrollEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(delta), px(delta))),
                        modifiers: Default::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    });
                }
            }
            finish_replay_frame(&mut window);
            Ok(())
        },
        first_frame,
    );
    if streaming {
        let elapsed = stream_started.elapsed().as_secs_f64();
        let points = next - initial;
        let pending = due.saturating_sub(next);
        println!("stream_points={points} stream_seconds={elapsed:.3} stream_pending={pending}");
        if pending >= STREAM_BATCH {
            return Err("stream failed to sustain 10,000 points per second".into());
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let component = args
        .first()
        .map(String::as_str)
        .ok_or("usage: soak <mixed|grid|sheet|code|empty|flow|timeline|chart-line|chart-scatter|chart-stream|gantt|gantt-fan-out|gantt-chain|tracks|tracks-painter|curve-editor|bar-editor|flamegraph|tree|property-grid|markdown|mermaid|chat|code-annotations> [--short] [--no-minimap]")?;
    if std::env::var_os("SOAK_WARM_REPAINT").is_some() {
        if !warm_repaint::enabled() {
            return Err("warm repaint requires --features warm-repaint-probe".into());
        }
        if !matches!(
            component,
            "grid" | "flow" | "chart-line" | "chart-scatter" | "gantt" | "markdown" | "mermaid"
        ) {
            return Err(format!("no warm repaint fixture for {component}").into());
        }
    }
    run_component(
        component,
        args.iter().any(|arg| arg == "--short"),
        args.iter().any(|arg| arg == "--no-minimap"),
    )
}

fn run_component(component: &str, short: bool, no_minimap: bool) -> Result<()> {
    let mount_started = Instant::now();
    let mut result = Ok(());
    match component {
        "code-annotations" => mounted::code_annotations(mount_started, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "mixed" => return mounted::mixed::run(short),
        "grid" | "code" => mounted::mixed::run_data(component, mount_started, |frame, mount| {
            result = sample(frame, mount, short);
        })?,
        "empty" => mounted::empty(|frame| result = sample(frame, mount_started.elapsed(), short))?,
        "sheet" => mounted::sheet(mount_started, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "flow" => flow(no_minimap, mount_started, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "timeline" => timeline(|frame| result = sample(frame, mount_started.elapsed(), short))?,
        "chart-line" => charts(false, false, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "chart-scatter" => charts(true, false, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "chart-stream" => charts(false, true, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "gantt" | "gantt-fan-out" | "gantt-chain" => {
            let graph = match component {
                "gantt-fan-out" => mounted::GanttGraph::FanOut,
                "gantt-chain" => mounted::GanttGraph::Chain,
                _ => mounted::GanttGraph::Sparse,
            };
            mounted::gantt(graph, |frame| {
                result = sample(frame, mount_started.elapsed(), short)
            })?;
        }
        "tracks" => {
            mounted::tracks(|frame| result = sample(frame, mount_started.elapsed(), short))?
        }
        "tracks-painter" => {
            mounted::tracks_painter(|frame| result = sample(frame, mount_started.elapsed(), short))?
        }
        "curve-editor" => {
            mounted::curve_editor(|frame| result = sample(frame, mount_started.elapsed(), short))?
        }
        "bar-editor" => {
            mounted::bar_editor(|frame| result = sample(frame, mount_started.elapsed(), short))?
        }
        "flamegraph" => mounted::flamegraph(mount_started, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "tree" => mounted::tree(|frame| result = sample(frame, mount_started.elapsed(), short))?,
        "property-grid" => {
            mounted::property_grid(|frame| result = sample(frame, mount_started.elapsed(), short))?
        }
        "markdown" => mounted::markdown(mount_started, |frame, mount| {
            result = sample(frame, mount, short)
        })?,
        "mermaid" => return mounted::mermaid(mount_started, short),
        "chat" => mounted::chat(|frame| result = sample(frame, mount_started.elapsed(), short))?,
        _ => return Err("unknown soak component".into()),
    }
    result
}

struct Samples {
    times: Vec<u128>,
    index: usize,
    interval: Instant,
    sample: usize,
    warmed_memory: Option<[u64; 2]>,
    short: bool,
    failed: bool,
    profile_frames: Option<usize>,
    /// `SOAK_LIMIT_PROBE` mode for loops that cannot use `sample` (Mermaid's
    /// executor-driven probe): a fixed replay that reports one `LIMIT` line.
    limit: Option<Duration>,
}

impl Samples {
    fn new(mount: Duration, short: bool) -> Self {
        if std::env::var_os("SOAK_LIMIT_PROBE").is_some() {
            return Self {
                times: Vec::with_capacity(120),
                index: 0,
                interval: Instant::now(),
                sample: 0,
                warmed_memory: None,
                short,
                failed: false,
                // Once mount fails there is no reason to run this dataset through the replay.
                profile_frames: Some(if mount <= Duration::from_millis(200) {
                    128
                } else {
                    0
                }),
                limit: Some(mount),
            };
        }
        println!("setup_and_first_frame_us={}", mount.as_micros());
        Self {
            times: Vec::with_capacity(1_200),
            index: 0,
            interval: Instant::now(),
            sample: 0,
            warmed_memory: None,
            short,
            failed: !short && mount > Duration::from_millis(200),
            profile_frames: std::env::var("SOAK_FRAMES")
                .ok()
                .and_then(|n| n.parse().ok()),
            limit: None,
        }
    }

    fn done(&self) -> bool {
        match self.profile_frames {
            Some(frames) => self.index >= frames,
            None => self.sample >= if self.short { 2 } else { 181 },
        }
    }

    fn record(&mut self, elapsed: Duration) {
        self.index += 1;
        // Limit replays skip the first eight warm-up frames, like `limit_sample`.
        if self.profile_frames.is_none() || (self.limit.is_some() && self.index > 8) {
            self.times.push(elapsed.as_micros());
        }
    }

    fn finish_interval(&mut self) -> Result<()> {
        if self.profile_frames.is_some() || self.interval.elapsed() < Duration::from_secs(10) {
            return Ok(());
        }
        self.times.sort_unstable();
        let percentile = |p: usize| self.times[(self.times.len() * p).div_ceil(100) - 1];
        let (p50, p95, p99, max) = (
            percentile(50),
            percentile(95),
            percentile(99),
            percentile(100),
        );
        let [rss, pss] = memory_kib()?;
        let [base_rss, base_pss] = *self.warmed_memory.get_or_insert([rss, pss]);
        let drifted = rss * 100 > base_rss * 102 || pss * 100 > base_pss * 102;
        println!(
            "sample={} frames={} p50_us={p50} p95_us={p95} p99_us={p99} max_us={max} rss_kib={rss} pss_kib={pss} drifted={drifted}",
            self.sample,
            self.times.len()
        );
        self.failed |= !self.short && self.sample > 0 && (drifted || p99 > 8_000 || max > 16_000);
        self.sample += 1;
        self.times.clear();
        self.interval = Instant::now();
        Ok(())
    }

    fn result(&self) -> Result<()> {
        if let Some(mount) = self.limit {
            return limit_report(mount, self.times.clone());
        }
        if let Some(frames) = self.profile_frames {
            println!("profiled_frames={frames}");
        } else if self.failed {
            return Err("Headless soak exceeded a timing or memory budget".into());
        }
        Ok(())
    }
}

fn sample(frame: &mut dyn FnMut(usize) -> Result<()>, mount: Duration, short: bool) -> Result<()> {
    if let Some(component) = std::env::var_os("SOAK_LIMIT_PROBE") {
        return limit_sample(frame, mount, component == "chart-stream");
    }
    let mut samples = Samples::new(mount, short);
    while !samples.done() {
        let started = Instant::now();
        frame(samples.index)?;
        let elapsed = started.elapsed();
        samples.record(elapsed);
        if samples.profile_frames.is_none() {
            std::thread::sleep(Duration::from_micros(8_334).saturating_sub(elapsed));
        }
        samples.finish_interval()?;
    }
    samples.result()
}

fn limit_sample(
    frame: &mut dyn FnMut(usize) -> Result<()>,
    mount: Duration,
    stream: bool,
) -> Result<()> {
    use nix::time::{ClockId, clock_gettime};

    let cpu_clock = std::env::var_os("SOAK_FRAME_CPU").map(|_| ClockId::CLOCK_THREAD_CPUTIME_ID);
    let mut cpu_times = Vec::new();
    let mut times = Vec::with_capacity(120);
    // Limits can stop after a mount failure. Baseline sweeps need the frame data at every size.
    if mount <= Duration::from_millis(200) || std::env::var_os("SOAK_BASELINE_SWEEP").is_some() {
        for index in 0..128 {
            let cpu_start = cpu_clock.map(clock_gettime).transpose()?;
            let start = Instant::now();
            frame(index)?;
            let elapsed = start.elapsed();
            if index >= 8 {
                times.push(elapsed.as_micros());
                if let (Some(clock), Some(start)) = (cpu_clock, cpu_start) {
                    let delta = clock_gettime(clock)? - start;
                    cpu_times.push(Duration::from(delta).as_micros());
                }
            }
            if stream {
                std::thread::sleep(Duration::from_micros(8_334).saturating_sub(elapsed));
            }
        }
    }
    if !cpu_times.is_empty() {
        cpu_times.sort_unstable();
        println!(
            "frame_thread_cpu_p99_us={}",
            cpu_times[(cpu_times.len() * 99).div_ceil(100) - 1]
        );
    }
    limit_report(mount, times)
}

/// Print the `LIMIT <mount_us> <p99_us> <peak_rss_kib>` line `limits` parses.
fn limit_report(mount: Duration, mut times: Vec<u128>) -> Result<()> {
    times.sort_unstable();
    let p99 = times
        .get((times.len() * 99).div_ceil(100usize).saturating_sub(1))
        .copied()
        .unwrap_or(0);
    let status = std::fs::read_to_string("/proc/self/status")?;
    let hwm: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .ok_or("missing VmHWM in /proc/self/status")?
        .parse()?;
    println!("LIMIT {} {p99} {hwm}", mount.as_micros());
    Ok(())
}

/// Mounted scale probes: each mounts the real component over a large
/// deterministic dataset and performs one realistic interaction per frame.
mod mounted {
    use super::{Instant, Result, finish_replay_frame, open_soak_window, scaled};
    pub mod mixed;
    use guiraffe_gpui::{
        App, AppContext, Bounds, Context, ElementId, Entity, IntoElement, Modifiers, MouseButton,
        ParentElement, Pixels, Point, Render, ScrollDelta, ScrollEvent, ScrollSource, Styled,
        TestAppContext, TestDispatcher, TouchPhase, VisualTestContext, Window, WindowBounds,
        WindowOptions, div, point, px, size, test::TestWindowExt,
    };
    use std::{rc::Rc, sync::Arc, time::Duration};

    type Frame<'a> = &'a mut dyn FnMut(usize) -> Result<()>;

    fn raw_bytes(bytes: usize) {
        if std::env::var_os("SOAK_LIMIT_PROBE").is_some() {
            println!("RAW {bytes}");
        }
    }

    /// Simulated time per frame for timer-driven work (stream drains, coalescing, settles).
    const FRAME: Duration = Duration::from_millis(16);
    /// Timeline wheel zoom: `1 + dy * 0.002`; out is the exact reciprocal of in.
    const ZOOM_IN: f32 = 50.;
    const ZOOM_OUT: f32 = (1. / 1.1 - 1.) / 0.002;

    /// Alternate direction every `period` interactions so long soaks stay in range.
    fn sign(i: usize, period: usize) -> f32 {
        if (i / period).is_multiple_of(2) {
            1.
        } else {
            -1.
        }
    }

    pub fn sheet(mount_started: Instant, run: impl FnOnce(Frame, Duration)) -> Result<()> {
        use guiraffe_sheet::{Cell, CellPos, SheetModel, SheetState};

        let count = scaled(100_000);
        let (mut window, sheet) = mount("sheet_soak", guiraffe_sheet::init, |_, cx| {
            let cells = (1..=count.min(999_999))
                .map(|row| (CellPos::new(row, 0), Cell::new(format!("=A{row}+1"))));
            let model = SheetModel::from_cells(1_000_000, 1000, cells);
            cx.new(|cx| SheetState::new(model, cx))
        })?;
        #[cfg(test)]
        if std::env::var("GUIRAFFE_MOUNTED_RSS_TEST_SCENARIO").as_deref() == Ok("sheet") {
            for seed in [0, 1] {
                if seed != 0 {
                    window.update(|_, cx| {
                        sheet.update(cx, |state, cx| {
                            state.edit([(CellPos::default(), Cell::new(seed.to_string()))], cx);
                        })
                    });
                }
                let deadline = Instant::now() + Duration::from_secs(120);
                while window.update(|_, cx| {
                    sheet
                        .read(cx)
                        .calculation()
                        .and_then(|c| c.value(CellPos::new(count, 0)))
                        != Some(Ok((count + seed) as f64))
                }) {
                    if Instant::now() >= deadline {
                        return Err("formula chain did not finish".into());
                    }
                    settle(&mut window);
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
        }
        let at = point(px(380.), px(310.));
        let elapsed = mount_started.elapsed();
        if std::env::var_os("SOAK_LIMIT_PROBE").is_some() {
            // Two coordinates and the UTF-8 formula text in each input record.
            let raw = (1..=count.min(999_999))
                .map(|row| std::mem::size_of::<CellPos>() + row.ilog10() as usize + 5)
                .sum();
            raw_bytes(raw);
        }
        run(
            &mut |frame| {
                if frame.is_multiple_of(16) {
                    window.update(|_, cx| {
                        sheet.update(cx, |sheet, cx| {
                            sheet.edit([(CellPos::default(), Cell::new(frame.to_string()))], cx);
                        })
                    });
                }
                if frame.is_multiple_of(2) {
                    wheel(
                        &mut window,
                        at,
                        sign(frame, 64) * 40.,
                        sign(frame, 128) * 96.,
                        false,
                    );
                } else {
                    window.simulate_click(at, Modifiers::default());
                }
                settle(&mut window);
                Ok(())
            },
            elapsed,
        );
        // The sheet holds its recalculation session and a poll task that waits on a timer;
        // a short and a long run leave different amounts of both behind if the app is abandoned.
        drop(sheet);
        let cx = window.cx.clone();
        drop(window);
        if !crate::release(cx) {
            return Err("the sheet app is still held after quit".into());
        }
        // Dropping the session joins its worker, so no recalculation thread is left behind.
        // The count is process-wide, so it is only meaningful in the soak run itself: unit
        // tests run in parallel and other tests may hold their own sessions.
        // A joined thread can linger in /proc for a moment on a loaded machine: allow it 2 s.
        if !cfg!(test) && !recalc_threads_gone(std::time::Duration::from_secs(2)) {
            return Err("the sheet recalculation thread outlived its session".into());
        }
        Ok(())
    }

    /// Whether no `sheet-recalc` thread is left within `within`.
    pub(crate) fn recalc_threads_gone(within: std::time::Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            if recalc_threads() == 0 {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Live `sheet-recalc` threads in this process (Linux; elsewhere always 0).
    pub(crate) fn recalc_threads() -> usize {
        let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
            return 0;
        };
        tasks
            .flatten()
            .filter(|task| {
                std::fs::read_to_string(task.path().join("comm"))
                    .is_ok_and(|name| name.trim_end() == "sheet-recalc")
            })
            .count()
    }

    pub fn code_annotations(
        mount_started: Instant,
        run: impl FnOnce(Frame, Duration),
    ) -> Result<()> {
        use guiraffe_code::{
            AnchorBias, Annotation, AnnotationKind, BlameCommit, CodeDocument, CodeHandle,
            CodeViewer, DecorationInput, DecorationStyle, Decorations, GutterMark, HighlightShape,
            InlineWidget, Position, Severity, SourceRange, UnderlinePattern,
        };
        use guiraffe_core::ColorName;

        struct CodeHost(CodeHandle);

        impl Render for CodeHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                CodeViewer::new(&self.0)
            }
        }

        let lines = scaled(1_000_000);
        let doc = Arc::new(CodeDocument::new(
            "let value = source(argument);\n".repeat(lines),
        ));
        let mut decorations = Decorations::new(doc.clone())?;
        let mut annotations = Vec::new();
        let decoration = |id, start, end, style| DecorationInput {
            id,
            range: SourceRange::new(start, end),
            style,
            start_bias: AnchorBias::Left,
            end_bias: AnchorBias::Right,
        };
        for (kind, count, color, text) in [
            (
                AnnotationKind::Highlight,
                100_000,
                ColorName::Blue,
                "reference",
            ),
            (
                AnnotationKind::Underline,
                20_000,
                ColorName::Red,
                "diagnostic",
            ),
            (
                AnnotationKind::Bubble,
                5_000,
                ColorName::Blue,
                "review comment",
            ),
            (
                AnnotationKind::Highlight,
                50_000,
                ColorName::Yellow,
                "search match",
            ),
            (AnnotationKind::InlineHint, 1_000, ColorName::Gray, "type"),
            (AnnotationKind::Symbol, 1, ColorName::Blue, "symbol"),
        ] {
            let count = scaled(count);
            let payload: Arc<str> = text.into();
            if kind == AnnotationKind::Bubble {
                let style = decorations.intern_style(DecorationStyle::Block {
                    estimated_rows: 2,
                    payload,
                })?;
                decorations.update_layer(
                    5,
                    Default::default(),
                    &[],
                    (0..count).map(|i| {
                        let at = Position::new(i * lines / count, 4);
                        decoration(i as u64, at, at, style)
                    }),
                )?;
                continue;
            }
            if kind == AnnotationKind::InlineHint {
                let style = decorations.intern_style(DecorationStyle::Inline {
                    widget: InlineWidget::Inlay,
                    label: payload,
                })?;
                decorations.update_layer(
                    6,
                    Default::default(),
                    &[],
                    (0..count).map(|i| {
                        let at = Position::new(i % lines.min(40), i / 40 % 25);
                        decoration(i as u64, at, at, style)
                    }),
                )?;
                continue;
            }
            if matches!(kind, AnnotationKind::Highlight | AnnotationKind::Underline) {
                let (layer, style) = if kind == AnnotationKind::Underline {
                    (
                        2,
                        DecorationStyle::Diagnostic {
                            severity: Severity::Error,
                            pattern: UnderlinePattern::Wavy,
                            message: payload,
                        },
                    )
                } else {
                    (
                        if color == ColorName::Yellow { 1 } else { 0 },
                        DecorationStyle::Highlight {
                            shape: HighlightShape::Background,
                            color,
                        },
                    )
                };
                let style = decorations.intern_style(style)?;
                decorations.update_layer(
                    layer,
                    Default::default(),
                    &[],
                    (0..count).map(|i| {
                        let line = i * lines / count;
                        decoration(
                            i as u64,
                            Position::new(line, 4),
                            Position::new(line, 5),
                            style,
                        )
                    }),
                )?;
                continue;
            }
            for i in 0..count {
                let (line, column) = match kind {
                    AnnotationKind::InlineHint => (i % lines.min(40), i / 40 % 25),
                    AnnotationKind::Symbol => (0, 0),
                    _ => (i * lines / count, 4),
                };
                annotations.push(Annotation {
                    id: annotations.len() as u64,
                    range: SourceRange::new(
                        Position::new(line, column),
                        Position::new(line, column + 1),
                    ),
                    kind,
                    color,
                    payload: payload.clone(),
                });
            }
        }
        let mark = decorations.intern_style(DecorationStyle::Gutter {
            lane: 0,
            mark: GutterMark::Error,
        })?;
        let count = scaled(50_000);
        decorations.update_layer(
            3,
            Default::default(),
            &[],
            (0..count).map(|i| {
                let at = Position::new(i * lines / count, 0);
                decoration(i as u64, at, at, mark)
            }),
        )?;
        let commit_count = scaled(2_000);
        let mut blame = Vec::with_capacity(commit_count);
        for i in 0..commit_count {
            let style =
                decorations.intern_style(DecorationStyle::Blame(Arc::new(BlameCommit {
                    author: format!("author {i:04}").into(),
                    short_hash: format!("{i:07x}").into(),
                    message: "Review fixture commit".into(),
                    date: "2026-11-01".into(),
                    age_days: 1 + i as u32 % 500,
                    url: None,
                })))?;
            let start = i * lines / commit_count;
            let end = (i + 1) * lines / commit_count - 1;
            let end_column = doc.line(end).map_or(0, str::len);
            blame.push(decoration(
                i as u64,
                Position::new(start, 0),
                Position::new(end, end_column),
                style,
            ));
        }
        decorations.update_layer(4, Default::default(), &[], blame)?;
        let decorations = Arc::new(decorations);
        let prepared = decorations.prepare_analysis(annotations, Vec::new());
        let (mut window, view) = mount(
            "code_annotations_soak",
            |_| {},
            |_, cx| {
                let code = CodeHandle::new(1, doc, cx);
                code.set_analysis(prepared, cx);
                code.set_decorations(Some(decorations.clone()), cx);
                cx.new(|_| CodeHost(code))
            },
        )?;
        let mount = mount_started.elapsed();
        run(
            &mut |step| {
                let code = window.update(|_, cx| view.read(cx).0.clone());
                window.update(|_, cx| match step % 8 {
                    0 => code.scroll_to_line(0, cx),
                    1 => code.set_hover(Some(Position::new(0, 4)), cx),
                    2 | 3 => {
                        code.set_hover(None, cx);
                        let mut viewport = code.viewport();
                        viewport.y += if step % 8 == 2 { 18. } else { 720. };
                        code.scroll_to(viewport, cx);
                    }
                    4 => code.scroll_to_line((step * 997) % lines, cx),
                    5 => code.select(
                        Some(SourceRange::new(Position::new(0, 0), Position::new(0, 3))),
                        cx,
                    ),
                    6 if step % 128 == 6 => {
                        code.set_decorations(None, cx);
                    }
                    7 if step % 128 == 7 => {
                        code.set_decorations(Some(decorations.clone()), cx);
                    }
                    _ => {}
                });
                window.update(|window, cx| window.render_frame(cx));
                settle(&mut window);
                Ok(())
            },
            mount,
        );
        Ok(())
    }

    /// Sample the process cost of the same window without fixture content.
    pub fn empty(run: impl FnOnce(Frame)) -> Result<()> {
        let (mut window, _) = mount(
            "empty_soak",
            |_| {},
            |_, cx| cx.new(|_| guiraffe_gpui::Empty),
        )?;
        run(&mut |_| {
            settle(&mut window);
            Ok(())
        });
        Ok(())
    }

    /// Open a 1280x800 window (base Root) and render the first frame.
    fn mount<V: Render>(
        name: &'static str,
        init: impl FnOnce(&mut App),
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    ) -> Result<(VisualTestContext, Entity<V>)> {
        let (mut window, view) = open(name, init, build)?;
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        settle(&mut window);
        // Views that measure themselves (axis width, viewport bounds) lay out again.
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        Ok((window, view))
    }

    fn open<V: Render>(
        name: &'static str,
        init: impl FnOnce(&mut App),
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    ) -> Result<(VisualTestContext, Entity<V>)> {
        let cx = TestAppContext::build(TestDispatcher::new(0), Some(name));
        cx.update(|cx| {
            guiraffe_components::kit::init(cx);
            init(cx);
        });
        let (handle, view) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1280.), px(800.)),
                ))),
                ..Default::default()
            };
            open_soak_window(options, cx, build)
        })?;
        Ok((VisualTestContext::from_window(handle, &cx), view))
    }

    /// Close the window and run what its release wakes, so the process exits with an empty
    /// test scheduler. A woken task waits in the scheduler's queue, and its schedule
    /// closure holds the scheduler, so a task left there at exit is a reference cycle
    /// that keeps itself, the scheduler and the future's state alive. Valgrind then reports
    /// all of it as lost (markdown's parser task holds the whole parsed document).
    fn close(mut window: VisualTestContext) {
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
    }

    fn settle(window: &mut VisualTestContext) {
        window.run_until_parked();
        window.executor().advance_clock(FRAME);
        finish_replay_frame(window);
    }

    fn bounds(window: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
        let id = id.into();
        window.update(|window, _| window.try_find(id).map(|item| item.bounds()))
    }

    fn require(window: &mut VisualTestContext, id: &'static str) -> Result<Bounds<Pixels>> {
        bounds(window, id).ok_or_else(|| format!("missing {id}").into())
    }

    fn wheel(window: &mut VisualTestContext, at: Point<Pixels>, dx: f32, dy: f32, control: bool) {
        window.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: Modifiers {
                control,
                ..Default::default()
            },
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
    }

    fn hover(window: &mut VisualTestContext, at: Point<Pixels>) {
        window.simulate_mouse_move(at, None, Modifiers::default());
    }

    fn drag(window: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
        window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for step in 1..=4 {
            let at = from + (to - from) * (step as f32 / 4.);
            window.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::default());
        }
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    }

    fn inside(b: Bounds<Pixels>, p: Point<Pixels>) -> bool {
        b.contains(&p)
    }

    // ---------------------------------------------------------------- timeline

    /// Gantt: 100,000 bars in chains of ten finish→start dependencies.
    /// The view lays out every row (no vertical virtualization or scrolling);
    /// vertical wheel input pans its time axis like horizontal input.
    pub enum GanttGraph {
        Sparse,
        FanOut,
        Chain,
    }

    fn gantt_tasks(count: u32, graph: GanttGraph) -> Vec<guiraffe_timeline::Task> {
        use guiraffe_timeline::Task;
        (0..count)
            .map(|id| Task {
                id,
                name: format!("Task {id}"),
                not_before: f64::from((id / 10) % 100) * 3.,
                duration: 1. + f64::from(id % 3),
                after: match graph {
                    GanttGraph::FanOut if id > 0 => vec![0],
                    GanttGraph::Chain if id > 0 => vec![id - 1],
                    GanttGraph::Sparse if id % 10 != 0 => vec![id - 1],
                    _ => vec![],
                },
            })
            .collect()
    }

    pub fn gantt(graph: GanttGraph, run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_geometry::axis::TimeFormat;
        use guiraffe_timeline::{GanttView, gantt_view::RULER_H};
        let count = scaled(100_000) as u32;
        let tasks = gantt_tasks(count, graph);
        let (mut window, _view) = mount("gantt_soak", guiraffe_timeline::init, |_, cx| {
            GanttView::new(tasks, TimeFormat::Seconds, cx)
        })?;
        let root = require(&mut window, "gantt")?;
        if super::warm_repaint::enabled() {
            return window.update(super::warm_repaint::measure);
        }
        let body = root.origin + point(root.size.width * 0.6, px(RULER_H + 120.));
        run(&mut |i| {
            let d = 30. * sign(i, 64);
            match i % 4 {
                0 => wheel(&mut window, body, d, 0., false),
                1 => wheel(&mut window, body, 0., d, false),
                _ => {
                    let row = (i / 4) % 16;
                    let at = bounds(&mut window, ("gantt-bar", row))
                        .map(|b| b.center())
                        .filter(|p| inside(root, *p))
                        .unwrap_or(body);
                    hover(&mut window, at);
                }
            }
            finish_replay_frame(&mut window);
            Ok(())
        });
        Ok(())
    }

    /// Tracks: 100 tracks of 1,000 clips (100,000 clips), fitted to the full length.
    pub fn tracks(run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_geometry::axis::TimeFormat;
        use guiraffe_timeline::{Track, TracksView, tracks_view::TRACK_H};
        let per_track = scaled(1_000);
        let tracks = (0..100)
            .map(|t| {
                let mut track = Track::default();
                for k in 0..per_track {
                    let start = k as f64 * 2. + (t % 4) as f64 * 0.25;
                    track.insert(start, 1.5);
                }
                (format!("Track {t}"), track)
            })
            .collect();
        let length = per_track as f64 * 2. + 1.;
        let (mut window, view) = mount("tracks_soak", guiraffe_timeline::init, |_, cx| {
            TracksView::new(tracks, TimeFormat::Seconds, length, cx)
        })?;
        let root = require(&mut window, "tracks")?;
        let track_body = require(&mut window, "tracks-body")?;
        let body = root.origin + point(root.size.width * 0.55, root.size.height * 0.4);
        run(&mut |i| {
            match i % 4 {
                0 => wheel(&mut window, body, 30. * sign(i, 64), 0., false),
                1 => {
                    let dy = if sign(i, 32) > 0. { ZOOM_IN } else { ZOOM_OUT };
                    wheel(&mut window, body, 0., dy, true)
                }
                2 => {
                    let track = (i / 4) % 16;
                    let (clip_id, x) = window
                        .update(|_, cx| {
                            let view = view.read(cx);
                            let axis = view.axis();
                            let mid = axis.t(axis.width * 0.5);
                            let clips = view.tracks(cx).get(track)?.track.clips();
                            let first = clips.partition_point(|clip| clip.end() <= axis.start);
                            let end = clips.partition_point(|clip| clip.start < axis.end());
                            let visible = clips.get(first..end)?;
                            let index = visible
                                .partition_point(|clip| clip.start < mid)
                                .min(visible.len().saturating_sub(1));
                            let clip = visible.get(index)?;
                            let left = clip.start.max(axis.start);
                            let right = clip.end().min(axis.end());
                            Some((clip.id, axis.x(left + (right - left) * 0.5)))
                        })
                        .ok_or("missing visible clip during tracks selection")?;
                    let at =
                        track_body.origin + point(px(x as f32), px((track as f32 + 0.5) * TRACK_H));
                    window.simulate_click(at, Modifiers::default());
                    let selected = window.update(|_, cx| view.read(cx).selected(cx));
                    if selected != Some((track, clip_id)) {
                        return Err(format!(
                            "tracks selection expected ({track}, {clip_id}), got {selected:?}"
                        )
                        .into());
                    }
                }
                _ => hover(
                    &mut window,
                    body + point(px(((i * 37) % 400) as f32), px(((i * 13) % 300) as f32)),
                ),
            }
            finish_replay_frame(&mut window);
            Ok(())
        });
        Ok(())
    }

    /// Paints `RECTS` note rectangles inside every visible clip, from the clip snapshot.
    struct NotePainter;
    const RECTS: usize = 16;
    impl guiraffe_timeline::ClipPainter for NotePainter {
        fn paint(
            &self,
            clip: &guiraffe_timeline::ClipPaint<'_>,
            window: &mut guiraffe_gpui::Window,
            _: &mut guiraffe_gpui::App,
        ) {
            let b = clip.bounds;
            let w = f32::from(b.size.width) / RECTS as f32;
            let h = f32::from(b.size.height) / 12.0;
            for k in 0..RECTS {
                let pitch = (k * 7 + clip.clip.id as usize) % 12;
                window.paint_quad(guiraffe_gpui::fill(
                    guiraffe_gpui::Bounds::new(
                        b.origin + point(px(k as f32 * w), px(pitch as f32 * h)),
                        guiraffe_gpui::size(px((w - 1.0).max(1.0)), px(h.max(1.0))),
                    ),
                    guiraffe_gpui::rgb(0x33_66_cc),
                ));
            }
        }
    }

    /// Tracks with a clip painter: 64 tracks of 200 clips (12,800), 16 rectangles painted
    /// inside each visible clip, mixed row heights. The 60 fps gate (16 ms p99).
    pub fn tracks_painter(run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_geometry::axis::TimeFormat;
        use guiraffe_timeline::{
            Track, TracksView,
            tracks_model::{TrackRow, TracksModel, tracks_store},
        };
        let per_track = scaled(200);
        let rows = (0..64)
            .map(|t| {
                let mut track = Track::default();
                for k in 0..per_track {
                    track.insert(k as f64 * 2. + (t % 4) as f64 * 0.25, 1.5);
                }
                TrackRow::new(t as u64, format!("Track {t}"), track)
                    .with_height([40., 64., 96.][t % 3])
            })
            .collect();
        let length = per_track as f64 * 2. + 1.;
        let (mut window, view) = mount("tracks_painter_soak", guiraffe_timeline::init, |_, cx| {
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            let view = TracksView::with_store(store, TimeFormat::Seconds, length, cx);
            view.update(cx, |v, cx| {
                v.set_clip_painter(Some(std::rc::Rc::new(NotePainter)), cx);
                v.set_resizable_tracks(true, cx);
            });
            view
        })?;
        let root = require(&mut window, "tracks")?;
        let track_body = require(&mut window, "tracks-body")?;
        let body = root.origin + point(root.size.width * 0.55, root.size.height * 0.4);
        run(&mut |i| {
            match i % 4 {
                0 => wheel(&mut window, body, 30. * sign(i, 64), 0., false),
                1 => {
                    let dy = if sign(i, 32) > 0. { ZOOM_IN } else { ZOOM_OUT };
                    wheel(&mut window, body, 0., dy, true)
                }
                2 => wheel(&mut window, body, 0., 40. * sign(i, 48), false),
                _ => {
                    let y = window.update(|_, cx| {
                        let view = view.read(cx);
                        let layout = view.layout();
                        let row = (i / 4) % layout.len().max(1);
                        layout.start(row) as f32 + layout.size(row) * 0.5 - view.scroll_y()
                    });
                    hover(
                        &mut window,
                        track_body.origin + point(px(((i * 37) % 400) as f32), px(y.max(1.))),
                    )
                }
            }
            finish_replay_frame(&mut window);
            Ok(())
        });
        Ok(())
    }

    /// Curve editor: one bezier/linear curve of 100,000 keys, 1,000 keys in view.
    /// The editor has no hover state; hover frames measure pointer dispatch only.
    pub fn curve_editor(run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_timeline::{Curve, CurveView, Interp, Key};
        let mut curve = Curve::default();
        for k in 0..scaled(100_000) {
            let t = k as f64;
            let interp = if k % 3 == 0 {
                Interp::Linear
            } else {
                Interp::Bezier
            };
            let mut key = Key::new(t, (t * 0.05).sin() + 0.3 * (t * 0.31).cos(), interp);
            key.in_handle = (-0.3, 0.);
            key.out_handle = (0.3, 0.);
            curve.set(key);
        }
        let (mut window, view) = mount("curve_soak", guiraffe_timeline::init, |_, cx| {
            CurveView::new(curve, 0., 1_000., -1.5, 1.5, cx)
        })?;
        let body = require(&mut window, "curve-body")?;
        let center = body.center();
        run(&mut |i| {
            match i % 4 {
                0 => wheel(&mut window, center, 30. * sign(i, 64), 0., false),
                1 => {
                    let dy = if sign(i, 32) > 0. { ZOOM_IN } else { ZOOM_OUT };
                    wheel(&mut window, center, 0., dy, true)
                }
                2 => hover(
                    &mut window,
                    body.origin + point(px(((i * 37) % 1000) as f32), px(((i * 13) % 600) as f32)),
                ),
                _ => {
                    let at = window.update(|_, cx| {
                        let v = view.read(cx);
                        let (axis, range) = (v.axis(), v.range());
                        let keys = v.curve().keys();
                        let t =
                            axis.start + axis.width * axis.scale * (0.2 + 0.05 * (i % 12) as f64);
                        keys.get(keys.partition_point(|k| k.t < t)).map(|k| {
                            body.origin + point(px(axis.x(k.t) as f32), px(range.y(k.v) as f32))
                        })
                    });
                    window.simulate_click(at.unwrap_or(center), Modifiers::default());
                }
            }
            finish_replay_frame(&mut window);
            Ok(())
        });
        Ok(())
    }

    /// Bar curve editor: 100,000 bars, always fitted. The view has no scroll,
    /// zoom or hover handling, so frames alternate hover (dispatch only) with
    /// drawn strokes, its real editing interaction.
    pub fn bar_editor(run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_timeline::{BarCurve, BarCurveView};
        let count = scaled(100_000);
        let mut model = BarCurve::new(count, 0., 1.);
        for k in 0..count {
            model.set(k, 0.5 + 0.45 * (k as f64 * 0.003).sin());
        }
        let (mut window, _view) = mount("bar_soak", guiraffe_timeline::init, |_, cx| {
            BarCurveView::new(model, cx)
        })?;
        let body = require(&mut window, "bar-curve")?;
        run(&mut |i| {
            let x =
                body.origin.x + body.size.width * (0.05 + 0.9 * ((i * 37) % 1000) as f32 / 1000.);
            let y = body.origin.y + body.size.height * (0.2 + 0.6 * ((i * 13) % 100) as f32 / 100.);
            if i % 4 == 3 {
                drag(
                    &mut window,
                    point(x, y),
                    point(x + px(40.), body.origin.y + body.size.height * 0.5),
                );
            } else {
                hover(&mut window, point(x, y));
            }
            finish_replay_frame(&mut window);
            Ok(())
        });
        Ok(())
    }

    // -------------------------------------------------------------- flamegraph

    /// FlameGraph: 10,000,000 frames as 20,000 stacks of depth 500 (mirrors
    /// the `flamegraph_ten_million` bench source).
    pub fn flamegraph(started: Instant, run: impl FnOnce(Frame, Duration)) -> Result<()> {
        use guiraffe_flamegraph::{FlameGraph, Frame as Sample, FrameSource};
        const LABELS: [&str; 8] = [
            "main", "run", "dispatch", "render", "layout", "paint", "alloc", "hash",
        ];
        struct Profile(usize);
        impl FrameSource for Profile {
            fn len(&self) -> usize {
                self.0
            }
            fn frame(&self, index: usize) -> Sample<'_> {
                let depth = index % 500;
                Sample {
                    id: index as u64,
                    parent: (depth > 0).then(|| index as u64 - 1),
                    self_value: if depth == 499 || index + 1 == self.0 {
                        1.
                    } else {
                        0.
                    },
                    total: 1.,
                    label: LABELS[(depth + index / 500) % LABELS.len()],
                    package: "bench",
                }
            }
        }
        let frames = scaled(10_000_000);
        let (mut window, view) = open("flamegraph_soak", guiraffe_flamegraph::init, |_, cx| {
            cx.new(|cx| {
                FlameGraph::from_source(Arc::new(Profile(frames)), cx)
                    .unwrap_or_else(|error| panic!("invalid soak profile: {error:?}"))
            })
        })?;
        // The deterministic test dispatcher runs its background queue when
        // parked. Draw and verify the preview before draining that queue.
        window.update(|window, cx| window.render_frame(cx));
        require(&mut window, "flame-plot")?;
        let mount = started.elapsed();
        println!(
            "preview_pending={}",
            view.read_with(&window, |view, _| view.is_loading())
        );
        settle(&mut window);
        window.update(|window, cx| window.render_frame(cx));
        if let Some(error) = view.read_with(&window, |view, _| view.load_failure()) {
            return Err(format!("invalid soak profile: {error:?}").into());
        }
        println!("setup_and_full_layout_us={}", started.elapsed().as_micros());
        let plot = require(&mut window, "flame-plot")?;
        run(
            &mut |i| {
                let at = point(
                    plot.origin.x + plot.size.width * (0.1 + 0.8 * ((i * 37) % 100) as f32 / 100.),
                    plot.origin.y + plot.size.height - px(10. + 21. * ((i * 7) % 30) as f32),
                );
                match i % 8 {
                    0 | 1 => wheel(&mut window, at, 0., 35., false),
                    2 | 3 => wheel(&mut window, at, 0., -35., false),
                    6 => drag(&mut window, at, at + point(px(22. * sign(i, 16)), px(0.))),
                    _ => hover(&mut window, at),
                }
                finish_replay_frame(&mut window);
                Ok(())
            },
            mount,
        );
        Ok(())
    }

    // -------------------------------------------------------------------- tree

    const NAMES: [&str; 8] = [
        "src",
        "lib.rs",
        "assets",
        "main.rs",
        "README.md",
        "tests",
        "Cargo.toml",
        "build.rs",
    ];

    /// Root 0 → `branches` → nine leaves each (1,000,000 nodes at full scale).
    struct Forest {
        branches: Vec<u64>,
        leaves: Vec<u64>,
    }
    impl Forest {
        fn new(branches: usize, per: usize) -> Self {
            let b = branches as u64;
            Self {
                branches: (1..=b).collect(),
                leaves: (b + 1..b + 1 + b * per as u64).collect(),
            }
        }
        fn kids(&self, id: u64, per: usize) -> &[u64] {
            if id == 0 {
                return &self.branches;
            }
            if id as usize <= self.branches.len() {
                let begin = (id as usize - 1) * per;
                return self.leaves.get(begin..begin + per).unwrap_or(&[]);
            }
            &[]
        }
    }

    struct Files(Forest);
    impl guiraffe_tree::TreeSource for Files {
        fn roots(&self) -> &[u64] {
            &[0]
        }
        fn children(&self, id: u64) -> guiraffe_tree::Children<'_> {
            guiraffe_tree::Children::Ready(self.0.kids(id, 9))
        }
        fn label(&self, id: u64) -> &str {
            NAMES[id as usize % NAMES.len()]
        }
    }
    impl guiraffe_tree::TreeData for Files {
        fn badge(&self, id: u64) -> Option<&str> {
            (id != 0 && id as usize <= self.0.branches.len()).then_some("9")
        }
    }

    /// Expand every branch while the root is collapsed (cheap), then the root.
    fn expand_all<const P: bool>(
        view: &mut guiraffe_tree::TreeView<P>,
        branches: usize,
        cx: &mut Context<guiraffe_tree::TreeView<P>>,
    ) {
        for id in 1..=branches as u64 {
            view.set_expanded(id, true, cx);
        }
        view.set_expanded(0, true, cx);
    }

    /// Scroll, select by click, hover, and collapse/expand of one branch.
    fn tree_frames<const P: bool>(
        window: &mut VisualTestContext,
        view: &Entity<guiraffe_tree::TreeView<P>>,
        branches: usize,
        i: usize,
    ) {
        // The tree is a fixed 288px tall at the top of the window, rows of 36px.
        let row = point(px(110.), px(18. + 36. * ((i / 4) % 7) as f32));
        match i % 4 {
            0 => wheel(window, row, 0., -480. * sign(i, 512), false),
            1 => window.simulate_click(row, Modifiers::default()),
            2 => {
                let id = 1 + ((i / 8) % branches) as u64;
                let open = i % 8 != 2;
                window.update(|_, cx| view.update(cx, |v, cx| v.set_expanded(id, open, cx)));
            }
            _ => hover(window, row + point(px(40.), px(0.))),
        }
        finish_replay_frame(window);
    }

    /// TreeList: 1,000,000 nodes with all 100,000 branches expanded.
    pub fn tree(run: impl FnOnce(Frame)) -> Result<()> {
        let branches = scaled(100_000);
        let source = Rc::new(Files(Forest::new(branches, 9)));
        let (mut window, view) = mount(
            "tree_soak",
            |_| {},
            |_, cx| {
                let view = cx.new(|cx| guiraffe_tree::TreeList::new(source, cx));
                view.update(cx, |v, cx| expand_all(v, branches, cx));
                view
            },
        )?;
        run(&mut |i| {
            tree_frames(&mut window, &view, branches, i);
            Ok(())
        });
        Ok(())
    }

    const PROPERTIES_PER_GROUP: usize = 9;

    struct Settings {
        groups: Forest,
        values: [guiraffe_tree::Value; 4],
        defaults: [guiraffe_tree::Value; 4],
        choices: Vec<String>,
    }
    impl guiraffe_tree::TreeSource for Settings {
        fn roots(&self) -> &[u64] {
            &[0]
        }
        fn children(&self, id: u64) -> guiraffe_tree::Children<'_> {
            guiraffe_tree::Children::Ready(self.groups.kids(id, PROPERTIES_PER_GROUP))
        }
        fn label(&self, id: u64) -> &str {
            if id == 0 {
                "Settings"
            } else if id as usize <= self.groups.branches.len() {
                "Group"
            } else {
                ["Opacity", "Visible", "Name", "Blend", "Width"][id as usize % 5]
            }
        }
    }
    impl guiraffe_tree::TreeData for Settings {
        fn property(&self, id: u64) -> Option<guiraffe_tree::Property<'_>> {
            let kind = id as usize % 4;
            (id as usize > self.groups.branches.len()).then(|| guiraffe_tree::Property {
                value: &self.values[kind],
                default: if id.is_multiple_of(5) {
                    &self.defaults[kind]
                } else {
                    &self.values[kind]
                },
                choices: &self.choices,
                read_only: id.is_multiple_of(7),
            })
        }
    }

    /// PropertyGrid: 100,000 groups of nine properties (1,000,001 rows) all expanded.
    fn settings(groups: usize) -> Rc<Settings> {
        use guiraffe_tree::Value;
        Rc::new(Settings {
            groups: Forest::new(groups, PROPERTIES_PER_GROUP),
            values: [
                Value::Number(0.75),
                Value::Bool(true),
                Value::Text("Layer".into()),
                Value::Enum("Normal".into()),
            ],
            defaults: [
                Value::Number(1.),
                Value::Bool(false),
                Value::Text(String::new()),
                Value::Enum("Multiply".into()),
            ],
            choices: vec!["Normal".into(), "Multiply".into(), "Screen".into()],
        })
    }

    pub fn property_grid(run: impl FnOnce(Frame)) -> Result<()> {
        let groups = scaled(100_000);
        println!(
            "property_groups={groups} visible_rows={}",
            1 + groups * (1 + PROPERTIES_PER_GROUP)
        );
        let source = settings(groups);
        let (mut window, view) = mount(
            "property_grid_soak",
            |_| {},
            |_, cx| {
                let view = cx.new(|cx| guiraffe_tree::PropertyGrid::new(source, cx));
                view.update(cx, |v, cx| expand_all(v, groups, cx));
                view
            },
        )?;
        run(&mut |i| {
            tree_frames(&mut window, &view, groups, i);
            Ok(())
        });
        Ok(())
    }

    // ---------------------------------------------------------------- markdown

    /// A deterministic GFM document of at least `lines` lines.
    fn document(lines: usize) -> String {
        let mut out = String::new();
        let mut count = 0;
        let mut block = 0;
        while count < lines {
            let n = block;
            let text = match block % 10 {
                0 if block % 100 == 0 => format!("# Chapter {}\n\n", n / 100),
                0 => format!("## Section {n}\n\n"),
                3 => format!(
                    "- item {n} with **bold** text\n- item {n}b with `inline code`\n- [ ] task {n}\n- [x] done {n}\n\n"
                ),
                6 => format!("```rust\nfn section_{n}() -> u64 {{\n    {n} * 2\n}}\n```\n\n"),
                9 => format!(
                    "| key | value | note |\n|---|---|---|\n| {n} | alpha | first |\n| {n}b | beta | second |\n| {n}c | gamma | third |\n\n"
                ),
                _ => format!(
                    "Paragraph {n} opens with *emphasis* and a [link](https://example.org/{n}).\nIt continues with ordinary prose about block {n} so wrapping matters,\nthen a second sentence that mentions `code_{n}` and **strong words**.\nThe block ends here.\n\n"
                ),
            };
            count += text.lines().count();
            out.push_str(&text);
            block += 1;
        }
        out
    }

    struct MarkdownHost(Entity<guiraffe_markdown::MarkdownState>);
    impl Render for MarkdownHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                guiraffe_markdown::MarkdownView::new("soak")
                    .state(&self.0)
                    .scrollable(true),
            )
        }
    }

    /// Markdown: a 50,000-line document, scrolled, with a streamed chunk
    /// appended every fourth frame.
    pub fn markdown(started: Instant, run: impl FnOnce(Frame, Duration)) -> Result<()> {
        let source = document(scaled(50_000));
        raw_bytes(source.len());
        let (mut window, view) = open(
            "markdown_soak",
            |_| {},
            |_, cx| {
                let state = cx.new(|cx| guiraffe_markdown::MarkdownState::new(source, cx));
                cx.new(|_| MarkdownHost(state))
            },
        )?;
        let state = window.update(|_, cx| view.read(cx).0.clone());
        let published = |window: &mut VisualTestContext| {
            window.update(|_, cx| {
                state
                    .read(cx)
                    .text()
                    .read(cx)
                    .rendered_text()
                    .source()
                    .starts_with("# Chapter ")
            })
        };
        window.update(|window, cx| window.render_frame(cx));
        if !published(&mut window) {
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
            if !published(&mut window) {
                return Err("Markdown document did not render".into());
            }
        }
        let mount = started.elapsed();
        settle(&mut window);
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        println!("background_ready_us={}", started.elapsed().as_micros());
        if super::warm_repaint::enabled() {
            return window.update(super::warm_repaint::measure);
        }

        let center = point(px(640.), px(400.));
        run(
            &mut |i| {
                if i % 4 == 0 {
                    let chunk = match (i / 4) % 64 {
                        63 => format!("\n\n## Streamed {i}\n\n"),
                        k if k % 16 == 15 => "\n\n".to_string(),
                        _ => format!("token{i} "),
                    };
                    window.update(|_, cx| state.update(cx, |s, cx| s.append(&chunk, cx)));
                } else {
                    wheel(&mut window, center, 0., -120. * sign(i, 256), false);
                }
                settle(&mut window);
                Ok(())
            },
            mount,
        );
        drop((view, state));
        close(window);
        Ok(())
    }

    // ----------------------------------------------------------------- mermaid

    struct MermaidHost(Entity<guiraffe_mermaid::MermaidViewState>);
    impl Render for MermaidHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(guiraffe_mermaid::MermaidView::new("diagram").state(&self.0))
        }
    }

    /// Sample Mermaid on the production executor with a window that draws to no display.
    pub fn mermaid(started: Instant, short: bool) -> Result<()> {
        use guiraffe_gpui::{WindowingRequest, application};
        let nodes = scaled(500).max(2);
        let mut source = String::from("flowchart TD\n");
        for i in 0..nodes {
            source.push_str(&format!("  n{i}[Node {i}]\n"));
        }
        for i in 1..nodes {
            source.push_str(&format!("  n{} --> n{i}\n", (i - 1) / 3));
            if i % 10 == 0 {
                source.push_str(&format!("  n{i} -.-> n{}\n", (i * 7) % nodes));
            }
        }
        raw_bytes(source.len());
        let result = Rc::new(std::cell::RefCell::new(None));
        let output = result.clone();
        application()
            .with_windowing(WindowingRequest::Headless)
            .run(move |cx| {
                guiraffe_components::kit::init(cx);
                let window = open_soak_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(1280.), px(800.)),
                        ))),
                        show: false,
                        ..Default::default()
                    },
                    cx,
                    |_, cx| {
                        let state = guiraffe_mermaid::MermaidView::create_state("diagram", cx);
                        state.update(cx, |s, cx| s.set_source(source.into(), false, cx));
                        cx.new(|_| MermaidHost(state))
                    },
                );
                let (window, view) = match window {
                    Ok(window) => window,
                    Err(error) => {
                        *output.borrow_mut() = Some(Err(error.into()));
                        cx.quit();
                        return;
                    }
                };
                cx.spawn(async move |cx| {
                    let executor = cx.background_executor().clone();
                    let result: Result<()> = async {
                        let mut samples = None::<super::Samples>;
                        let mut raster_size = None;
                        let mut zoom_rasters = 0;
                        let mut refined_index = 0;
                        loop {
                            let frame_started = Instant::now();
                            if let Some(samples) = &samples
                                && !samples.done()
                            {
                                cx.update(|cx| {
                                    window.update(cx, |_, window, cx| {
                                        mermaid_input(window, cx, samples.index - refined_index);
                                    })
                                })?;
                            }
                            let (frame, ready_size) = cx.update(|cx| {
                                window.update(cx, |_, window, cx| {
                                    window.draw(cx).clear(cx);
                                    let diagram = view.read(cx).0.read(cx);
                                    let frame = if diagram.has_preview() {
                                        Some("preview")
                                    } else if diagram.image().is_some() {
                                        Some("raster")
                                    } else {
                                        None
                                    };
                                    match diagram.status() {
                                        guiraffe_mermaid::view::Status::Failed(error) => {
                                            Err(error.clone())
                                        }
                                        guiraffe_mermaid::view::Status::Ready => Ok((
                                            frame,
                                            diagram.image().map(|image| image.image.size(0)),
                                        )),
                                        _ => Ok((frame, None)),
                                    }
                                })
                            })??;
                            if ready_size.is_some() && super::warm_repaint::enabled() {
                                break cx.update(|cx| {
                                    window.update(cx, |_, window, cx| {
                                        super::warm_repaint::measure(window, cx)
                                    })
                                })?;
                            }
                            if let Some(size) = ready_size {
                                match raster_size.replace(size) {
                                    None => {
                                        println!(
                                            "refined_ready_us={}",
                                            started.elapsed().as_micros()
                                        );
                                        refined_index = samples.as_ref().map_or(0, |s| s.index + 1);
                                        // Start the refined interaction at 1× to exercise
                                        // zoom-dependent raster sizes after the preview.
                                        cx.update(|cx| {
                                            let diagram = view.read(cx).0.clone();
                                            diagram
                                                .update(cx, |diagram, cx| diagram.reset_zoom(cx));
                                        });
                                    }
                                    Some(previous) if previous != size => zoom_rasters += 1,
                                    Some(_) => {}
                                }
                            } else if raster_size.is_none()
                                && started.elapsed() >= Duration::from_secs(30)
                            {
                                break Err("Mermaid refinement timed out".into());
                            }
                            if let Some(samples) = &mut samples {
                                let elapsed = frame_started.elapsed();
                                if !samples.done() {
                                    samples.record(elapsed);
                                }
                                executor
                                    .timer(Duration::from_micros(8_334).saturating_sub(elapsed))
                                    .await;
                                if !samples.done() {
                                    samples.finish_interval()?;
                                }
                                if samples.done()
                                    && (raster_size.is_some() || samples.limit.is_some())
                                {
                                    println!("zoom_raster_changes={zoom_rasters}");
                                    if samples.profile_frames.is_none() && zoom_rasters == 0 {
                                        break Err(
                                            "Mermaid soak did not exercise zoom re-rasterization"
                                                .into(),
                                        );
                                    }
                                    break samples.result();
                                }
                            } else if let Some(frame) = frame {
                                eprintln!("Mermaid first frame: {frame}");
                                samples = Some(super::Samples::new(started.elapsed(), short));
                            } else {
                                executor.timer(Duration::from_millis(1)).await;
                            }
                        }
                    }
                    .await;
                    *output.borrow_mut() = Some(result);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        result
            .take()
            .ok_or("Mermaid sample stopped before completion")?
    }

    fn mermaid_input(window: &mut Window, cx: &mut App, i: usize) {
        use guiraffe_gpui::{InputEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
        let at = point(px(640.), px(380.))
            + point(
                px(((i * 37) % 200) as f32 - 100.),
                px(((i * 13) % 160) as f32 - 80.),
            );
        match i % 32 {
            0..4 => {
                // Inverse of the +40 px wheel step keeps the zoom cycling.
                let dy = if sign(i, 32) > 0.0 {
                    40.0
                } else {
                    40.0 * (1.0 / 1.15 - 1.0) / 0.15
                };
                window.dispatch_event(
                    ScrollEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            8..16 => {
                let d = 20. * sign(i, 16);
                window.dispatch_event(
                    MouseDownEvent {
                        position: at,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                for step in 1..=4 {
                    window.dispatch_event(
                        MouseMoveEvent {
                            position: at + point(px(d), px(d * 0.5)) * (step as f32 / 4.),
                            pressed_button: Some(MouseButton::Left),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                }
                window.dispatch_event(
                    MouseUpEvent {
                        position: at + point(px(d), px(d * 0.5)),
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            _ => {
                window.dispatch_event(
                    MouseMoveEvent {
                        position: at,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
        }
    }

    // -------------------------------------------------------------------- chat

    struct ChatHost(Entity<guiraffe_chat::ChatState>);
    impl Render for ChatHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            guiraffe_chat::Chat::new(&self.0)
        }
    }

    /// Chat: 100,000-message history, scrolled while a reply streams one token
    /// per frame; each reply finishes after 400 tokens and the next begins.
    /// Reduced motion, as in the crate's own interaction tests.
    fn chat_message(index: u64) -> guiraffe_chat::Message {
        use guiraffe_chat::{Message, MessageId, Role};
        let (role, text) = if index.is_multiple_of(2) {
            (
                Role::User,
                format!(
                    "Question {index}: how should the **cache** behave when entry {index} is evicted?"
                ),
            )
        } else if index % 10 == 1 {
            (
                Role::Assistant,
                format!(
                    "Here is answer {index}.\n\n- keep the *hot* set\n- drop the cold tail\n\n```rust\nlet entry = cache.get({index});\n```\n"
                ),
            )
        } else {
            (
                Role::Assistant,
                format!(
                    "Answer {index}: evict the least recently used entry and keep `stats` updated. See [docs](https://example.org/{index})."
                ),
            )
        };
        Message::new(MessageId(index + 1), role, text)
    }

    pub fn chat(run: impl FnOnce(Frame)) -> Result<()> {
        use guiraffe_chat::ChatState;
        let count = scaled(100_000) as u64;
        let (mut window, view) = mount(
            "chat_soak",
            |cx| {
                guiraffe_chat::init(cx);
                guiraffe_motion::MotionPrefs::set(
                    guiraffe_motion::MotionPrefs {
                        reduced: true,
                        ..guiraffe_motion::MotionPrefs::global(cx)
                    },
                    cx,
                );
            },
            |window, cx| {
                let state = cx.new(|cx| ChatState::new(window, cx));
                state.update(cx, |chat, cx| {
                    for index in 0..count {
                        chat.push_message(chat_message(index), cx);
                    }
                });
                cx.new(|_| ChatHost(state))
            },
        )?;
        let state = window.update(|_, cx| view.read(cx).0.clone());
        if std::env::var_os("SOAK_LIMIT_PROBE").is_some() {
            let total: usize = window.update(|_, cx| {
                state
                    .read(cx)
                    .messages(cx)
                    .map(|message| message.text.len())
                    .sum()
            });
            raw_bytes(total + count as usize * 9);
        }
        let history = require(&mut window, "chat-history")?;
        let mut producer = None;
        let mut tokens = 0usize;
        run(&mut |i| {
            let reply = producer.get_or_insert_with(|| {
                tokens = 0;
                window.update(|_, cx| state.update(cx, |chat, cx| chat.begin_reply(cx).1))
            });
            let token = match tokens % 48 {
                47 => "\n\n".to_string(),
                _ => format!("token{tokens} "),
            };
            if reply.push(token).is_ok() {
                tokens += 1;
            }
            if tokens >= 400 {
                producer = None;
            }
            if i % 2 == 0 {
                let at = history.center() + point(px(0.), px(((i * 13) % 200) as f32 - 100.));
                wheel(&mut window, at, 0., 120. * sign(i, 256), false);
            }
            settle(&mut window);
            Ok(())
        });
        drop((producer, view, state));
        close(window);
        Ok(())
    }
    #[cfg(all(test, target_os = "linux"))]
    mod tests {
        use super::{
            ChatHost, MarkdownHost, chat, chat_message, document, empty, finish_replay_frame,
            markdown, mount,
        };
        use guiraffe_bench::allocator::count_allocations;
        use guiraffe_gpui::{AppContext as _, test::TestWindowExt as _};
        use std::{process::Command, time::Instant};

        const SCENARIO: &str = "GUIRAFFE_MOUNTED_RSS_TEST_SCENARIO";

        fn mounted_peak(test: &str, scenario: &str) -> u64 {
            let output = Command::new(std::env::current_exe().expect("test executable"))
                .args(["--exact", test, "--nocapture"])
                .env(SCENARIO, scenario)
                .env_remove("SOAK_SCALE")
                .env_remove("SOAK_ITEMS")
                .output()
                .expect("run mount in isolated process");
            assert!(
                output.status.success(),
                "scenario {scenario}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .find_map(|line| line.strip_prefix("mounted-test-rss-kib="))
                .and_then(|value| value.parse().ok())
                .expect("child peak RSS")
        }

        fn run_rss_child() -> bool {
            if let Ok(scenario) = std::env::var(SCENARIO) {
                match scenario.as_str() {
                    "empty" => empty(|_| {}).expect("mount baseline"),
                    "sheet" => {
                        super::sheet(Instant::now(), |_, _| {}).expect("calculate 100k formulas")
                    }
                    "code" => super::mixed::run_data("code", Instant::now(), |_, _| {})
                        .expect("load 10M lines"),
                    "chat" => chat(|_| {}).expect("mount 100k chat history"),
                    "markdown" => markdown(Instant::now(), |frame, _| {
                        for index in 0..64 {
                            frame(index).expect("scroll and append");
                        }
                    })
                    .expect("mount 50k-line Markdown"),
                    _ => panic!("unknown scenario {scenario}"),
                }
                let status = std::fs::read_to_string("/proc/self/status").expect("process status");
                let peak = status
                    .lines()
                    .find_map(|line| line.strip_prefix("VmHWM:"))
                    .and_then(|value| value.split_whitespace().next())
                    .expect("kernel peak RSS");
                println!("mounted-test-rss-kib={peak}");
                return true;
            }
            false
        }

        fn assert_rss_budget(test: &str, scenario: &str, raw_bytes: usize) {
            // Peak RSS of one child process varies by up to ~3 MB between runs, which is more than
            // the headroom some scenarios have. Alternate empty/loaded children and take the median
            // delta so the gate measures the component, not allocator and page-fault noise.
            const RUNS: usize = 5;
            let mut samples: Vec<(u64, u64)> = (0..RUNS)
                .map(|_| {
                    let baseline = mounted_peak(test, "empty");
                    let loaded = mounted_peak(test, scenario);
                    (loaded.saturating_sub(baseline), baseline)
                })
                .collect();
            samples.sort_unstable();
            let (delta, baseline) = samples[RUNS / 2];
            let loaded = baseline + delta;
            let budget = (raw_bytes + raw_bytes / 4).div_ceil(1024) as u64 + 64 * 1024;
            let deltas: Vec<u64> = samples.iter().map(|sample| sample.0).collect();
            println!("{test}: deltas {deltas:?} KiB (median of {RUNS})");
            println!(
                "loaded {loaded} KiB, baseline {baseline} KiB, delta {delta} KiB, budget {budget} KiB"
            );
            assert!(
                delta <= budget,
                "loaded {loaded} KiB, baseline {baseline} KiB, delta {delta} KiB, budget {budget} KiB"
            );
        }

        #[test]
        fn sheet_rss_budget() {
            if !run_rss_child() {
                assert_rss_budget("mounted::tests::sheet_rss_budget", "sheet", 100_000 * 32);
            }
        }

        #[test]
        fn code_load_rss_budget() {
            if !run_rss_child() {
                assert_rss_budget(
                    "mounted::tests::code_load_rss_budget",
                    "code",
                    10_000_000 * 20 - 1,
                );
            }
        }

        #[test]
        fn chat_history_rss_budget() {
            if run_rss_child() {
                return;
            }
            let raw_bytes: usize = (0..100_000)
                .map(|index| chat_message(index).text.len())
                .sum();
            assert_rss_budget("mounted::tests::chat_history_rss_budget", "chat", raw_bytes);
        }

        #[test]
        fn markdown_rss_budget() {
            if !run_rss_child() {
                assert_rss_budget(
                    "mounted::tests::markdown_rss_budget",
                    "markdown",
                    document(50_000).len(),
                );
            }
        }

        #[test]
        fn replay_releases_test_text_at_the_frame_boundary() {
            let (mut window, _) = mount(
                "markdown-replay-text",
                |_| {},
                |_, cx| {
                    let state = cx.new(|cx| guiraffe_markdown::MarkdownState::new("Text", cx));
                    cx.new(|_| MarkdownHost(state))
                },
            )
            .expect("Markdown mount");

            window.update(|window, cx| {
                window.render_frame(cx);
                assert!(!guiraffe_components::kit::base::test_support::texts(window).is_empty());
            });
            finish_replay_frame(&mut window);
            window.update(|window, _| {
                assert!(guiraffe_components::kit::base::test_support::texts(window).is_empty());
            });
        }

        #[test]
        fn text_warm_repaint_work_does_not_grow_with_history() -> anyhow::Result<()> {
            // Count the draw with caches enabled, outside test-window dispatch.
            let count_draw = |window: &mut guiraffe_gpui::VisualTestContext| {
                window.update(|window, cx| {
                    count_allocations(|| window.draw(cx).clear(cx)).map(|(_, counts)| counts)
                })
            };
            let markdown_allocs = |lines| {
                let (mut window, _) = mount(
                    "markdown-warm-allocation",
                    |_| {},
                    |_, cx| {
                        let state =
                            cx.new(|cx| guiraffe_markdown::MarkdownState::new(document(lines), cx));
                        cx.new(|_| MarkdownHost(state))
                    },
                )
                .expect("Markdown mount");
                for _ in 0..4 {
                    window.update(|window, cx| window.draw(cx).clear(cx));
                }
                count_draw(&mut window)
            };
            let chat_allocs = |rows| {
                let (mut window, _) = mount(
                    "chat-warm-allocation",
                    |cx| {
                        guiraffe_chat::init(cx);
                        guiraffe_motion::MotionPrefs::set(
                            guiraffe_motion::MotionPrefs {
                                reduced: true,
                                ..guiraffe_motion::MotionPrefs::global(cx)
                            },
                            cx,
                        );
                    },
                    |window, cx| {
                        let state = cx.new(|cx| guiraffe_chat::ChatState::new(window, cx));
                        state.update(cx, |chat, cx| {
                            // The tail-following viewport sees the same message IDs.
                            for id in (1..=rows).rev() {
                                chat.push_message(
                                    guiraffe_chat::Message::new(
                                        guiraffe_chat::MessageId(id),
                                        guiraffe_chat::Role::User,
                                        "Same visible **message**",
                                    ),
                                    cx,
                                );
                            }
                        });
                        cx.new(|_| ChatHost(state))
                    },
                )
                .expect("Chat mount");
                for _ in 0..4 {
                    window.update(|window, cx| window.draw(cx).clear(cx));
                }
                count_draw(&mut window)
            };
            let markdown_small = markdown_allocs(5_000)?;
            let markdown_large = markdown_allocs(50_000)?;
            let chat_small = chat_allocs(10_000)?;
            let chat_large = chat_allocs(100_000)?;
            eprintln!("Markdown: {markdown_small:?} -> {markdown_large:?}");
            eprintln!("Chat: {chat_small:?} -> {chat_large:?}");
            assert_eq!(markdown_small, markdown_large);
            assert_eq!(chat_small, chat_large);
            Ok(())
        }
    }
}

#[cfg(test)]
mod teardown_tests {
    use super::{Result, release};
    use guiraffe_gpui::{AppContext, TestAppContext, TestDispatcher};
    use std::{cell::Cell, rc::Rc, time::Duration};

    struct Dropped(Rc<Cell<bool>>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    // A view that is waiting on a timer or a channel at the last frame must not count as lost.
    #[test]
    fn release_frees_a_task_that_was_still_pending() {
        let cx = TestAppContext::build(TestDispatcher::new(0), Some("release"));
        let dropped = Rc::new(Cell::new(false));
        let guard = Dropped(dropped.clone());
        let owner = cx.update(|cx| {
            let timer = cx.background_executor().timer(Duration::from_secs(3_600));
            let task = cx.spawn(async move |_| {
                timer.await;
                drop(guard);
            });
            cx.new(|_| task)
        });
        cx.run_until_parked();
        assert!(!dropped.get(), "the task is still waiting");
        drop(owner);
        assert!(release(cx));
        assert!(dropped.get(), "the pending task was abandoned");
    }

    // The leak check reads what is left at exit, so a scenario has to release its app.
    #[test]
    fn timeline_scenario_releases_its_app() -> Result<()> {
        let mut frames = Ok(());
        super::timeline(|frame| {
            for i in 0..8 {
                frames = frame(i);
                if frames.is_err() {
                    break;
                }
            }
        })?;
        frames
    }

    #[test]
    fn sheet_scenario_releases_its_app() -> Result<()> {
        let mut frames = Ok(());
        super::mounted::sheet(std::time::Instant::now(), |frame, _| {
            // Frame 0 edits a cell, so a recalculation and its poll task are in flight.
            for i in 0..8 {
                frames = frame(i);
                if frames.is_err() {
                    break;
                }
            }
        })?;
        frames
    }
}

#[cfg(all(test, target_os = "linux"))]
mod warm_repaint_tests {
    use super::{Result, warm_repaint::test_fixture};

    #[test]
    fn markdown_replays_within_budget() -> Result<()> {
        test_fixture("markdown", 1_000, 0)
    }

    #[test]
    fn datagrid_replays_within_budget() -> Result<()> {
        test_fixture("grid", 1_000, 0)
    }

    #[test]
    fn gantt_replays_within_budget() -> Result<()> {
        test_fixture("gantt", 1_000, 0)
    }

    #[test]
    fn flow_replays_within_budget() -> Result<()> {
        test_fixture("flow", 1_000, 0)
    }

    #[test]
    fn charts_replay_within_budget() -> Result<()> {
        test_fixture("chart-scatter", 1_000, 0)
    }

    #[test]
    fn mermaid_replays_within_budget() -> Result<()> {
        test_fixture("mermaid", 200, 0)
    }
}
