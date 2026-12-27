//! Workstation gate (#244): a DAW-like window during playback.
//!
//! A root view holds a heavy content region (20,000 note rectangles, cached),
//! a playhead `PaintView` overlay moved every frame, 256 meters as live cells
//! (four change per frame), 64 sparklines as live rings in one fused view (two
//! push per frame) and 16 trigger pulses fired from a separate `std::thread`
//! at 200 events per second. The app's `LivePublisher` drives every frame;
//! nothing notifies the root.
//!
//! Asserted per frame: the root and the content render 0 times and paint 0
//! times; only the overlay, the changed meters, the sparkline view and the
//! changed triggers paint; no layout node is created or restyled; allocations
//! per frame are bounded and do not grow. The writer thread asserts its writes
//! allocate nothing and never block. Run with `--nocapture` for the numbers.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::PaintContext;
use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse, LiveRing};
use guiraffe_gpui::{
    AppContext, Bounds, Context, Entity, HeadlessAppContext, Hsla, IntoElement, ParentElement,
    Pixels, Render, Styled, Task, Window, WindowHandle, canvas, div, fill, point, px, size,
};
use guiraffe_layout::{
    Decorate, Decorated, Fused, PaintView, Painter, live_view, paint_view, pulse_view, region,
};
use guiraffe_test::render::RenderCounter;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const NOTES: usize = 20_000;
const METERS: usize = 256;
const SPARKS: usize = 64;
const TRIGGERS: usize = 16;
const FRAMES: usize = 120;
const WARMUP: usize = 10;
const METERS_PER_FRAME: usize = 4;
const SPARKS_PER_FRAME: usize = 2;

fn app() -> HeadlessAppContext {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_layout::init);
    app
}

/// Counters the views bump.
#[derive(Clone, Default)]
struct Counts {
    root_renders: RenderCounter,
    notes_renders: RenderCounter,
    notes_paints: RenderCounter,
    playhead_paints: RenderCounter,
    meter_paints: RenderCounter,
    spark_paints: RenderCounter,
    spark_items: RenderCounter,
    trigger_paints: RenderCounter,
}

/// The heavy content: 20,000 note rectangles in one canvas, some marked.
struct Notes {
    counts: Counts,
    rects: Rc<Vec<Bounds<Pixels>>>,
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.counts.notes_renders.hit();
        let rects = self.rects.clone();
        let paints = self.counts.notes_paints.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                paints.hit();
                for (i, r) in rects.iter().enumerate() {
                    let at = bounds.origin + r.origin;
                    window.paint_quad(fill(Bounds::new(at, r.size), Hsla::blue()));
                    // A velocity mark over every seventh note: the content stacks, so an
                    // overlay crossing it meets primitives of different draw orders.
                    if i % 7 == 0 {
                        window
                            .paint_quad(fill(Bounds::new(at, size(px(1.), px(2.))), Hsla::white()));
                    }
                }
            },
        )
        .size_full()
    }
}

/// 64 sparklines painted by one view, at places the host's fused cells hold.
struct Sparks {
    fused: Fused,
    rings: Vec<LiveRing<f32>>,
    buf: Vec<f32>,
    counts: Counts,
}

impl Painter for Sparks {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        self.counts.spark_paints.hit();
        let Self {
            fused,
            rings,
            buf,
            counts,
        } = self;
        fused.paint_each(p, |i, p| {
            let bounds = p.bounds();
            counts.spark_items.hit();
            if let Some(ring) = rings.get(i) {
                ring.latest_into(16, buf);
                for (k, v) in buf.iter().enumerate() {
                    let x = bounds.left() + px(k as f32);
                    let h = bounds.size.height * v.clamp(0., 1.);
                    p.paint_quad(fill(
                        Bounds::new(point(x, bounds.bottom() - h), size(px(1.), h)),
                        Hsla::green(),
                    ));
                }
            }
        });
    }
}

/// A view placed like `region`, for a list of differently typed views.
struct Placed {
    view: guiraffe_gpui::AnyView,
    style: guiraffe_gpui::StyleRefinement,
}

fn placed(view: &guiraffe_gpui::AnyView) -> Placed {
    Placed {
        view: view.clone(),
        style: Default::default(),
    }
}

impl Styled for Placed {
    fn style(&mut self) -> &mut guiraffe_gpui::StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for Placed {
    type Element = guiraffe_gpui::AnyElement;
    fn into_element(self) -> guiraffe_gpui::AnyElement {
        self.view.cached(self.style).into_any_element()
    }
}

struct Root {
    counts: Counts,
    notes: Entity<Notes>,
    playhead: guiraffe_gpui::AnyView,
    meters: Vec<guiraffe_gpui::AnyView>,
    triggers: Vec<guiraffe_gpui::AnyView>,
    fused: Fused,
    sparks: Entity<PaintView<Sparks>>,
    _fused_watch: Task<()>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.counts.root_renders.hit();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                region(&self.notes)
                    .w_full()
                    .h(px(400.))
                    .with_overlay(placed(&self.playhead).size_full()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .w(px(1024.))
                    .children(self.meters.iter().map(|m| placed(m).w(px(4.)).h(px(20.)))),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_wrap()
                    .w(px(1024.))
                    .children((0..SPARKS).map(|i| self.fused.cell(i as u64).w(px(16.)).h(px(10.))))
                    .child(paint_view(&self.sparks).absolute().size_full()),
            )
            .child(
                div()
                    .flex()
                    .children(self.triggers.iter().map(|t| placed(t).w(px(8.)).h(px(8.)))),
            )
    }
}

struct Live {
    playhead: LiveCell<f64>,
    meters: Vec<LiveCell<f32>>,
    sparks: Vec<LiveRing<f32>>,
    triggers: Vec<LivePulse>,
}

fn open(app: &mut HeadlessAppContext, counts: &Counts) -> (WindowHandle<Root>, Live) {
    let live = app.update(|cx| Live {
        playhead: LiveCell::new(0.0, cx),
        meters: (0..METERS).map(|_| LiveCell::new(0.0f32, cx)).collect(),
        sparks: (0..SPARKS).map(|_| LiveRing::new(64, cx)).collect(),
        triggers: (0..TRIGGERS).map(|_| LivePulse::new(cx)).collect(),
    });
    let counts = counts.clone();
    let cells = (
        live.playhead.clone(),
        live.meters.clone(),
        live.sparks.clone(),
        live.triggers.clone(),
    );
    let handle = app
        .open_window(size(px(1200.), px(800.)), move |window, cx| {
            LivePublisher::attach(window, cx);
            let (playhead, meters, sparks, triggers) = cells;
            let rects: Vec<_> = (0..NOTES)
                .map(|i| {
                    let x = (i % 1000) as f32 * 1.2;
                    let y = (i / 1000) as f32 * 20.;
                    Bounds::new(point(px(x), px(y)), size(px(1.), px(6.)))
                })
                .collect();
            let notes = cx.new(|_| Notes {
                counts: counts.clone(),
                rects: Rc::new(rects),
            });
            let c = counts.playhead_paints.clone();
            let playhead = live_view(
                &playhead,
                move |ticks, p| {
                    let bounds = p.bounds();
                    c.hit();
                    let x = bounds.left() + px((ticks % 1000.) as f32);
                    p.paint_quad(fill(
                        Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height)),
                        Hsla::red(),
                    ));
                },
                cx,
            );
            let meters = meters
                .iter()
                .map(|m| {
                    let c = counts.meter_paints.clone();
                    live_view(
                        m,
                        move |level, p| {
                            let bounds = p.bounds();
                            c.hit();
                            let h = bounds.size.height * level.clamp(0., 1.);
                            p.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.left(), bounds.bottom() - h),
                                    size(bounds.size.width, h),
                                ),
                                Hsla::green(),
                            ));
                        },
                        cx,
                    )
                    .into()
                })
                .collect();
            let triggers = triggers
                .iter()
                .map(|t| {
                    let c = counts.trigger_paints.clone();
                    pulse_view(
                        t,
                        move |frame, p| {
                            let bounds = p.bounds();
                            c.hit();
                            if frame.lit {
                                p.paint_quad(fill(bounds, Hsla::white()));
                            }
                        },
                        cx,
                    )
                    .into()
                })
                .collect();
            let fused = Fused::new(SPARKS);
            let spark_view = PaintView::new(
                Sparks {
                    fused: fused.clone(),
                    rings: sparks.clone(),
                    buf: Vec::with_capacity(64),
                    counts: counts.clone(),
                },
                cx,
            );
            for ring in &sparks {
                ring.watch(spark_view.entity_id(), cx);
            }
            // The owner keeps the fused watch: a cell that moves wakes it.
            let fused_watch = spark_view.update(cx, |_, cx| fused.watch(cx));
            cx.new(|_| Root {
                counts: counts.clone(),
                notes,
                playhead: playhead.into(),
                meters,
                triggers,
                _fused_watch: fused_watch,
                fused,
                sparks: spark_view,
            })
        })
        .expect("window");
    app.run_until_parked();
    (handle, live)
}

#[derive(Debug, Default, Clone, Copy)]
struct Frame {
    allocations: u64,
    root: usize,
    notes: usize,
    notes_paint: usize,
    playhead: usize,
    meters: usize,
    sparks: usize,
    spark_items: usize,
    triggers: usize,
    views_built: u64,
    nodes_created: u64,
    style_writes: u64,
    children_writes: u64,
    compute_layout_calls: u64,
    micros: u128,
}

/// The publisher's frame then GPUI's draw, as a display frame runs them.
fn frame(app: &mut HeadlessAppContext, handle: &WindowHandle<Root>, counts: &Counts) -> Frame {
    let before = snapshot(counts);
    let mut out = Frame::default();
    let any: guiraffe_gpui::AnyWindowHandle = (*handle).into();
    any.update(app, |_, window, cx| {
        window.reset_layout_stats();
        let start = Instant::now();
        let ((), c) = count_allocations(|| {
            window.run_frame_observers(cx);
            window.draw(cx).clear(cx);
        })
        .expect("scope");
        out.micros = start.elapsed().as_micros();
        out.allocations = c.allocations;
        let s = window.layout_stats();
        out.views_built = s.views_built;
        out.nodes_created = s.nodes_created;
        out.style_writes = s.style_writes;
        out.children_writes = s.children_writes;
        out.compute_layout_calls = s.compute_layout_calls;
    })
    .expect("frame");
    let after = snapshot(counts);
    out.root = after[0] - before[0];
    out.notes = after[1] - before[1];
    out.notes_paint = after[2] - before[2];
    out.playhead = after[3] - before[3];
    out.meters = after[4] - before[4];
    out.sparks = after[5] - before[5];
    out.spark_items = after[6] - before[6];
    out.triggers = after[7] - before[7];
    out
}

fn snapshot(c: &Counts) -> [usize; 8] {
    [
        c.root_renders.get(),
        c.notes_renders.get(),
        c.notes_paints.get(),
        c.playhead_paints.get(),
        c.meter_paints.get(),
        c.spark_paints.get(),
        c.spark_items.get(),
        c.trigger_paints.get(),
    ]
}

/// What the off-thread writer measured.
#[derive(Debug, Default)]
struct WriterReport {
    events: u64,
    allocations: u64,
    max_write: Duration,
}

/// Fires triggers from its own thread, as a MIDI or audio thread would: for each
/// request `(frame, n)` it fires `n` triggers (note-on, note-off and a plain fire) chosen
/// from `frame`, then acknowledges. The test sends one request between frames and waits for
/// the acknowledgement, so which pulses land in which frame never depends on timing.
fn writer(
    triggers: Vec<LivePulse>,
    requests: std::sync::mpsc::Receiver<(usize, usize)>,
    done: std::sync::mpsc::Sender<()>,
) -> std::thread::JoinHandle<WriterReport> {
    std::thread::spawn(move || {
        let mut report = WriterReport::default();
        for (frame, n) in requests {
            for k in 0..n {
                let pulse = &triggers[(frame * 3 + k) % triggers.len()];
                let ((), counts) = count_allocations(|| {
                    let start = Instant::now();
                    pulse.set_held(true);
                    pulse.set_held(false);
                    pulse.fire();
                    report.max_write = report.max_write.max(start.elapsed());
                })
                .expect("scope");
                report.allocations += counts.allocations;
                report.events += 1;
            }
            if done.send(()).is_err() {
                break;
            }
        }
        report
    })
}

#[test]
fn a_playing_workstation_paints_only_what_moved() {
    let mut app = app();
    let counts = Counts::default();
    let (handle, live) = open(&mut app, &counts);
    // Settle: the first frames build everything.
    for _ in 0..3 {
        frame(&mut app, &handle, &counts);
    }

    // Frames and writes are driven explicitly, never by the wall clock: allocation counts
    // must not depend on load or timing.
    let (request, requests) = std::sync::mpsc::channel();
    let (ack, acks) = std::sync::mpsc::channel();
    let thread = writer(live.triggers.clone(), requests, ack);
    let mut frames = Vec::with_capacity(FRAMES);
    for f in 0..FRAMES + WARMUP {
        // The MIDI thread: 0 to 4 trigger events this frame (about 200 a second at 60 Hz).
        request.send((f, f % 5)).expect("writer alive");
        acks.recv().expect("writer acknowledged");
        // The engine: the transport moves, a few meters and sparklines change.
        live.playhead.set(f as f64 * 7.0);
        for k in 0..METERS_PER_FRAME {
            let m = (f * METERS_PER_FRAME + k) % METERS;
            live.meters[m].set(((f + k) % 10) as f32 / 10. + 0.05);
        }
        for k in 0..SPARKS_PER_FRAME {
            let s = (f * SPARKS_PER_FRAME + k) % SPARKS;
            live.sparks[s].push(((f * 3 + k) % 7) as f32 / 7.);
        }
        let report = frame(&mut app, &handle, &counts);
        if f >= WARMUP {
            frames.push(report);
        }
    }
    drop(request);
    let writer = thread.join().expect("writer");

    for (i, f) in frames.iter().enumerate() {
        assert_eq!(f.root, 0, "frame {i}: the root rendered: {f:?}");
        assert_eq!(f.notes, 0, "frame {i}: the content rendered: {f:?}");
        assert_eq!(f.notes_paint, 0, "frame {i}: the content painted: {f:?}");
        assert_eq!(f.playhead, 1, "frame {i}: the playhead paints once: {f:?}");
        assert_eq!(
            f.meters, METERS_PER_FRAME,
            "frame {i}: only changed meters paint: {f:?}"
        );
        assert_eq!(
            f.sparks, 1,
            "frame {i}: the sparkline view paints once: {f:?}"
        );
        assert_eq!(f.spark_items, SPARKS, "frame {i}: {f:?}");
        assert!(f.triggers <= TRIGGERS, "frame {i}: {f:?}");
        let painted_views = 1 + METERS_PER_FRAME + 1 + f.triggers;
        assert_eq!(
            f.views_built as usize, painted_views,
            "frame {i}: only the painting views render: {f:?}"
        );
        assert_eq!(
            (f.nodes_created, f.style_writes, f.children_writes),
            (0, 0, 0),
            "frame {i}: no layout node is created or restyled: {f:?}"
        );
    }
    let trigger_paints: usize = frames.iter().map(|f| f.triggers).sum();
    assert!(
        trigger_paints > 0,
        "the triggers showed the writer's pulses"
    );

    // Allocations: bounded per painted view, and flat over time.
    let per_view: Vec<u64> = frames
        .iter()
        .map(|f| f.allocations / f.views_built.max(1))
        .collect();
    let max_alloc = frames.iter().map(|f| f.allocations).max().unwrap_or(0);
    let min_alloc = frames.iter().map(|f| f.allocations).min().unwrap_or(0);
    let mut micros: Vec<u128> = frames.iter().map(|f| f.micros).collect();
    micros.sort_unstable();
    println!(
        "workstation: {} frames; allocations per frame min {min_alloc} max {max_alloc}; per painted view max {}; \
         frame time median {} us, p95 {} us; trigger paints {trigger_paints}; \
         layout calls per frame {:?}; writer: {} events, {} allocations, max write {:?}; {:?}",
        frames.len(),
        per_view.iter().max().unwrap_or(&0),
        micros[micros.len() / 2],
        micros[micros.len() * 95 / 100],
        frames.iter().map(|f| f.compute_layout_calls).max(),
        writer.events,
        writer.allocations,
        writer.max_write,
        app.update(LivePublisher::stats),
    );
    // Constant: frames that paint the same views allocate the same, early
    // and late.
    let mut by_views: std::collections::BTreeMap<u64, Vec<u64>> = Default::default();
    for f in &frames {
        by_views
            .entry(f.views_built)
            .or_default()
            .push(f.allocations);
    }
    for (views, allocs) in &by_views {
        let (lo, hi) = (
            allocs.iter().min().copied().unwrap_or(0),
            allocs.iter().max().copied().unwrap_or(0),
        );
        println!(
            "  {views} views painted: {} frames, allocations {lo}..={hi}",
            allocs.len()
        );
        assert!(
            hi <= lo + 4,
            "frames painting {views} views allocate {lo}..={hi}: not constant"
        );
    }
    assert!(
        per_view.iter().all(|a| *a <= 16),
        "allocations per painted view exceed 16: {per_view:?}"
    );
    assert_eq!(writer.allocations, 0, "off-thread writes allocate nothing");
    assert!(
        writer.max_write < Duration::from_millis(1),
        "off-thread writes never block: max {:?}",
        writer.max_write
    );
    assert!(writer.events > 50, "the writer ran: {writer:?}");
}

/// The render-only overlays of a piano roll: each moves over cached content.
struct Roll {
    notes: Entity<Notes>,
    playhead: guiraffe_gpui::AnyView,
    highlight: guiraffe_gpui::AnyView,
    trigger: guiraffe_gpui::AnyView,
    caret: Entity<Caret>,
}

/// A plain view (no `PaintView`) drawing an edit caret on the first row with a canvas.
struct Caret {
    x: f32,
    paints: RenderCounter,
}

impl Render for Caret {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (x, paints) = (self.x, self.paints.clone());
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                paints.hit();
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left() + px(x), bounds.top()),
                        size(px(1.), px(6.)),
                    ),
                    Hsla::black(),
                ));
            },
        )
        .size_full()
    }
}

impl Render for Roll {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .relative()
                .w_full()
                .h(px(400.))
                .child(
                    Decorated::new(
                        region(&self.notes)
                            .size_full()
                            .with_overlay(region(&self.caret).size_full()),
                    )
                    .with_overlay(placed(&self.playhead).size_full()),
                )
                .child(placed(&self.highlight).absolute().size_full())
                .child(
                    placed(&self.trigger)
                        .absolute()
                        .size_full()
                        .with_underlay(div().size_full()),
                ),
        )
    }
}

/// A playhead (a `Decorate` overlay), a note highlight (an absolute
/// `paint_view`), an edit caret (a plain view in a `Decorate` overlay right
/// over the notes) and a pulse-lit note (a `pulse_view`, lit for one frame), each a bare primitive
/// that crosses other notes every frame. With only it changed, the frame is
/// patched into last frame: it is built once, nothing else is, and gpui-fast
/// never refuses the patch.
#[test]
fn a_moving_overlay_over_cached_content_is_patched_and_built_once() {
    let mut app = app();
    let counts = Counts::default();
    let (playhead, highlight, pulse) = app.update(|cx| {
        (
            LiveCell::new(0.0f64, cx),
            LiveCell::new(0usize, cx),
            LivePulse::new(cx),
        )
    });
    let note = Rc::new(std::cell::Cell::new(0usize));
    let cells = (
        playhead.clone(),
        highlight.clone(),
        pulse.clone(),
        note.clone(),
    );
    let counts2 = counts.clone();
    let rect = |i: usize| {
        let x = (i % 1000) as f32 * 1.2;
        let y = (i / 1000) as f32 * 20.;
        Bounds::new(point(px(x), px(y)), size(px(1.), px(6.)))
    };
    let handle = app
        .open_window(size(px(1200.), px(800.)), move |window, cx| {
            LivePublisher::attach(window, cx);
            let (playhead, highlight, pulse, note) = cells;
            let counts = counts2;
            let notes = cx.new(|_| Notes {
                counts: counts.clone(),
                rects: Rc::new((0..NOTES).map(rect).collect()),
            });
            let c = counts.playhead_paints.clone();
            let playhead = live_view(
                &playhead,
                move |ticks, p| {
                    let bounds = p.bounds();
                    c.hit();
                    let x = bounds.left() + px((ticks % 1000.) as f32);
                    p.paint_quad(fill(
                        Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height)),
                        Hsla::red(),
                    ));
                },
                cx,
            );
            let c = counts.meter_paints.clone();
            let highlight = live_view(
                &highlight,
                move |i, p| {
                    let bounds = p.bounds();
                    c.hit();
                    let r = rect(i);
                    p.paint_quad(fill(
                        Bounds::new(bounds.origin + r.origin, size(px(30.), r.size.height)),
                        Hsla::white(),
                    ));
                },
                cx,
            );
            let c = counts.trigger_paints.clone();
            let trigger = pulse_view(
                &pulse,
                move |_, p| {
                    let bounds = p.bounds();
                    c.hit();
                    let r = rect(note.get());
                    p.paint_quad(fill(
                        Bounds::new(bounds.origin + r.origin, size(px(12.), r.size.height)),
                        Hsla::green(),
                    ));
                },
                cx,
            );
            let caret2 = cx.new(|_| Caret {
                x: 0.,
                paints: counts.spark_paints.clone(),
            });
            cx.new(|_| Roll {
                notes,
                playhead: playhead.into(),
                highlight: highlight.into(),
                trigger: trigger.into(),
                caret: caret2,
            })
        })
        .expect("window");
    app.run_until_parked();
    let caret = handle
        .update(&mut app, |roll, _, _| roll.caret.clone())
        .expect("caret");
    let any: guiraffe_gpui::AnyWindowHandle = handle.into();
    // `caret_x` moves the caret inside the frame's update, as an app's event handler
    // would, so the headless app does not draw it before the frame does.
    let draw = |app: &mut HeadlessAppContext, caret_x: Option<f32>| {
        any.update(app, |_, window, cx| {
            if let Some(x) = caret_x {
                caret.update(cx, |c, cx| {
                    c.x = x;
                    cx.notify();
                });
            }
            window.reset_layout_stats();
            window.run_frame_observers(cx);
            window.draw(cx).clear(cx);
            (
                window.layout_stats().views_built,
                window.frame_patch_stats(),
            )
        })
        .expect("frame")
    };
    let mut last = draw(&mut app, None).1;
    for _ in 0..3 {
        last = draw(&mut app, None).1;
    }
    let paints = |c: &Counts| {
        [
            c.playhead_paints.get(),
            c.meter_paints.get(),
            c.trigger_paints.get(),
            c.spark_paints.get(),
            c.notes_renders.get() + c.notes_paints.get(),
        ]
    };
    for f in 0..FRAMES {
        // The fourth frame moves nothing else: the pulse lit on the third goes dark.
        let which = match f % 5 {
            3 => 2,
            4 => 3,
            k => k,
        };
        match f % 5 {
            0 => playhead.set(f as f64 * 7.0 + 0.6),
            1 => highlight.set((f * 37) % NOTES),
            2 => {
                note.set((f * 53) % NOTES);
                pulse.fire();
            }
            _ => {}
        }
        let caret_x = (f % 5 == 4).then(|| (f * 11 % 1000) as f32 + 0.3);
        let before = paints(&counts);
        let (built, stats) = draw(&mut app, caret_x);
        let after = paints(&counts);
        let mut expected = [0; 5];
        expected[which] = 1;
        let painted: Vec<usize> = (0..5).map(|k| after[k] - before[k]).collect();
        assert_eq!(
            painted, expected,
            "frame {f}: only the moved overlay paints"
        );
        assert_eq!(built, 1, "frame {f}: the overlay is built once");
        assert_eq!(
            (stats.patched - last.patched, stats.refused - last.refused),
            (1, 0),
            "frame {f}: the move is patched into last frame"
        );
        last = stats;
    }
}
