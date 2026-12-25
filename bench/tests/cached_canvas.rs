//! CachedCanvas per-frame allocation gates (#240 follow-up): the cost of a frame follows
//! what changed and what is visible, never how many items the canvas holds.
//!
//! Each scenario counts the allocations of one step and the frame it causes (median of 11
//! after a warm-up), with notes as the piano roll draws them: a rectangle, a clipped label
//! and a short curve. The view shows the same notes whatever the count; the rest lie below.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_components::cached_canvas::{
    CachedCanvas, CachedCanvasState, Mark, Sketch, ViewTransform, WorldPoint, WorldRect,
};
use guiraffe_gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render, Styled,
    Window, WindowHandle, div, hsla, px, size,
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// Measured 2026-12-01 (debug, headless): steady 14 at 10 and 10,000 items; one change 33
// at 10 and 10,000; pan 14 at 7,000 and 10,000 (buckets moved, see PAN). Ceilings sit a little above.
/// A frame where nothing in the canvas changed: GPUI's own frame, independent of the canvas.
const STEADY: u64 = 20;
/// One changed note's frame.
const CHANGE: u64 = 45;
/// A pan of about 600 visible notes, by whole device pixels within the overscan: the
/// buckets are moved, not painted (2026-12-01: 14 at 7,000 and 10,000, as a steady frame;
/// it was 1,358 when pans painted the visible notes again).
const PAN: u64 = 20;
/// Slack between a 10,000-item and a 10-item canvas for the same step.
const SLACK: u64 = 8;

fn app() -> HeadlessAppContext {
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    let mut app = HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    );
    app.update(guiraffe_components::init);
    app
}

struct Root {
    canvas: Entity<CachedCanvasState>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(CachedCanvas::new(&self.canvas).w(px(800.)).h(px(600.)))
    }
}

/// Note `i` and a velocity-like tint. 100 per row, 1.5 beats apart: 800 px at 50 px/beat
/// shows about 11 per row, and 600 px at 12 px/row shows 50 rows.
fn note(i: u64, tint: f32) -> Sketch {
    let x = (i % 100) as f64 * 1.5;
    let y = (i / 100) as f64;
    let bounds = WorldRect::new(WorldPoint::new(x, y), (1.0, 1.0));
    let points: std::rc::Rc<[WorldPoint]> = (0..4)
        .map(|k| WorldPoint::new(x + f64::from(k) * 0.3, y + 0.2 + 0.2 * f64::from(k % 2)))
        .collect();
    let marks = MARKS.with(|m| m.get());
    let mut s = Sketch::new();
    if marks.contains('r') {
        s = s.rect(bounds, hsla(0.6, 0.5, tint, 1.0));
    }
    if marks.contains('t') {
        s = s.text(
            bounds.origin,
            "C4",
            px(9.),
            hsla(0., 0., 1., 1.),
            Some(bounds),
        );
    }
    if marks.contains('p') {
        s = s.mark(Mark::Polyline {
            points,
            width: px(1.),
            color: hsla(0.1, 0.6, 0.5, 1.0),
        });
    }
    s
}

thread_local! {
    static MARKS: std::cell::Cell<&'static str> = const { std::cell::Cell::new("rtp") };
}

fn view(x: f64, y: f64, scale: f64) -> ViewTransform {
    ViewTransform::new((x, y), (50. * scale, 12. * scale), (800., 600.))
}

fn mount(
    app: &mut HeadlessAppContext,
    count: u64,
) -> (WindowHandle<Root>, Entity<CachedCanvasState>) {
    let handle = app
        .open_window(size(px(800.), px(600.)), move |_, cx| {
            let canvas = CachedCanvasState::with_cell((8.0, 8.0), cx);
            canvas.update(cx, |c, cx| {
                c.set_transform(view(0., 0., 1.), cx);
                c.set_items((0..count).map(|i| (i, note(i, 0.5))), cx);
            });
            cx.new(|_| Root { canvas })
        })
        .expect("window");
    app.run_until_parked();
    let canvas = app
        .update_window(handle.into(), |_, window, cx| {
            window
                .root::<Root>()
                .flatten()
                .expect("root")
                .read(cx)
                .canvas
                .clone()
        })
        .expect("live");
    (handle, canvas)
}

fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

/// What a step may touch.
struct Scene {
    root: Entity<Root>,
    canvas: Entity<CachedCanvasState>,
}

/// Median allocations of `step` and the frame it causes, after a warm-up, on a canvas of
/// `count` notes.
fn per_frame(count: u64, step: impl Fn(&Scene, usize, &mut guiraffe_gpui::App)) -> u64 {
    let mut app = app();
    let (handle, canvas) = mount(&mut app, count);
    let root = app
        .update_window(handle.into(), |_, window, _| {
            window.root::<Root>().flatten().expect("root")
        })
        .expect("live");
    let scene = Scene { root, canvas };
    let mut counts = Vec::new();
    for i in 0..15 {
        let (_, c) = count_allocations(|| {
            app.update_window(handle.into(), |_, _, cx| step(&scene, i, cx))
                .ok();
            app.run_until_parked();
        })
        .expect("scope");
        if i >= 4 {
            counts.push(c.allocations);
        }
    }
    median(counts)
}

/// The host re-renders; the canvas didn't change.
fn steady(count: u64) -> u64 {
    per_frame(count, |s, _, cx| cx.notify(s.root.entity_id()))
}

/// One visible note changes colour each frame.
fn one_change(count: u64) -> u64 {
    per_frame(count, |s, i, cx| {
        let tint = if i % 2 == 0 { 0.3 } else { 0.7 };
        s.canvas
            .update(cx, |c, cx| c.set_item(3, note(3, tint), cx));
    })
}

/// A pan back and forth by a fraction of a beat and a row.
fn pan(count: u64) -> u64 {
    per_frame(count, |s, i, cx| {
        let d = if i % 2 == 0 { 0.25 } else { 0.0 };
        s.canvas
            .update(cx, |c, cx| c.set_transform(view(d, d, 1.), cx));
    })
}

#[test]
fn canvas_frames_cost_what_changed_not_what_is_held() {
    let (steady_10, steady_10k) = (steady(10), steady(10_000));
    let (change_10, change_10k) = (one_change(10), one_change(10_000));
    let (pan_7k, pan_10k) = (pan(7_000), pan(10_000));
    eprintln!(
        "allocations per frame: steady 10={steady_10} 10k={steady_10k}; \
         one change 10={change_10} 10k={change_10k}; pan 7k={pan_7k} 10k={pan_10k}"
    );
    assert!(steady_10k <= STEADY, "steady 10k: {steady_10k}");
    assert!(
        steady_10k <= steady_10 + SLACK,
        "steady 10k {steady_10k} vs 10 {steady_10}"
    );
    assert!(change_10k <= CHANGE, "change 10k: {change_10k}");
    assert!(pan_10k <= PAN, "pan 10k: {pan_10k}");
    assert!(
        change_10k <= change_10 + SLACK,
        "change 10k {change_10k} vs 10 {change_10}"
    );
    assert!(
        pan_10k <= pan_7k + SLACK,
        "pan 10k {pan_10k} vs 7k {pan_7k}"
    );
}

/// A two-second fling at 60 Hz: fractional offsets, decelerating from 3,000 px/s across
/// and 600 px/s down, over 10,000 notes, every frame counted. Returns (max, median).
fn fling(count: u64, overscan: f32, prewarm: usize) -> (u64, u64, Vec<u64>) {
    let mut app = app();
    let (handle, canvas) = mount(&mut app, count);
    app.update_window(handle.into(), |_, _, cx| {
        canvas.update(cx, |c, cx| {
            c.set_prewarm(prewarm);
            c.set_overscan(px(overscan), cx)
        })
    })
    .ok();
    app.run_until_parked();
    // At rest, the canvas asks for frames until the overscan is painted ahead; headless
    // windows don't deliver frames, so notify it as they would.
    for _ in 0..30 {
        app.update(|cx| canvas.update(cx, |_, cx| cx.notify()));
        app.run_until_parked();
    }
    let mut counts = Vec::new();
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    for frame in 0..120 {
        let t = f64::from(frame) / 60.0;
        let decay = (-1.5 * t).exp();
        // px per frame, in world units: 50 px a beat, 12 px a row.
        x += 3000.0 / 60.0 * decay / 50.0;
        y += 600.0 / 60.0 * decay / 12.0;
        let (_, c) = count_allocations(|| {
            app.update_window(handle.into(), |_, _, cx| {
                canvas.update(cx, |c, cx| c.set_transform(view(x, y, 1.), cx))
            })
            .ok();
            app.run_until_parked();
        })
        .expect("scope");
        counts.push(c.allocations);
        if false {
            let st = app.update(|cx| canvas.read(cx).last_stats());
            eprintln!("{frame}: {} {:?}", c.allocations, st);
        }
    }
    let max = counts.iter().copied().max().unwrap_or(0);
    (max, median(counts.clone()), counts)
}

// Fling, measured 2026-12-01 (debug, headless, piano-roll notes: rect and label), max and
// median allocations per frame over 120 frames, by overscan and prewarm buckets per frame
// (before warming at rest; with it, the defaults give max 307, median 14):
//   overscan  64: prewarm 1 1037/14, 2 892/14, 4 597/14
//   overscan 128: prewarm 1 868/14,  2 576/14, 4 598/14
//   overscan 256: prewarm 1 450/135, 2 308/14, 4 599/14
//   overscan   0 (prewarm 4): 1258/14, buckets painted only once in view
// Defaults: overscan 256, prewarm 2. Notes that also carry a curve each cost about 30
// allocations more per note the first time (tessellation), see `a_fling_of_curved_notes`.

/// Painting buckets ahead of a fling: what a frame may cost above a steady frame.
const FLING_BUDGET: u64 = 350;
/// The same, when every note also carries a curve to tessellate.
const CURVED_FLING_BUDGET: u64 = 6000;

#[test]
fn a_fling_costs_a_bounded_flat_amount_per_frame() {
    MARKS.with(|c| c.set("rt"));
    let (max, median, counts) = fling(10_000, 256., 2);
    eprintln!("fling 10k notes: max={max} median={median} frames={counts:?}");
    assert!(max <= STEADY + FLING_BUDGET, "fling max {max}");
    assert!(median <= STEADY, "fling median {median}");
}

#[test]
fn a_fling_of_curved_notes() {
    MARKS.with(|c| c.set("rtp"));
    let (max, median, _) = fling(10_000, 256., 2);
    eprintln!("fling 10k curved notes: max={max} median={median}");
    assert!(
        max <= STEADY + CURVED_FLING_BUDGET,
        "curved fling max {max}"
    );
}
