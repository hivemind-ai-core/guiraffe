//! Quad batches (#277): many overlapping rectangles painted as one scene entry draw in
//! the order they were pushed, between what is painted before and after them, clipped like
//! anything else, and are kept between frames. The cached canvas batches runs of
//! rectangle-only items without changing what it draws.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::RetainedQuads;
use guiraffe_components::cached_canvas::{
    CachedCanvas, CachedCanvasState, Sketch, ViewTransform, WorldPoint, WorldRect,
};
use guiraffe_core::PaintContext;
use guiraffe_gpui::{
    Bounds, ContentMask, Context, Entity, Hsla, IntoElement, ParentElement, Pixels, Quad, Render,
    Styled, TestAppContext, VisualTestContext, Window, canvas, div, fill, hsla, point, px, size,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Batched,
    OneByOne,
}

struct Host {
    mode: Mode,
    quads: Rc<RefCell<RetainedQuads>>,
    /// The clip the rectangles paint under.
    clip: Bounds<Pixels>,
    /// The height of a sibling above the canvas.
    spacer: Pixels,
}

fn rect(i: usize) -> Bounds<Pixels> {
    // Overlapping: each 40 px wide, 3 px to the right of the one before.
    Bounds::new(
        point(px(10. + i as f32 * 3.), px(20.)),
        size(px(40.), px(40.)),
    )
}

fn color(i: usize) -> Hsla {
    hsla((i % 360) as f32 / 360., 0.7, 0.5, 1.)
}

const COUNT: usize = 100;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (mode, quads, clip) = (self.mode, self.quads.clone(), self.clip);
        let at =
            |r: Bounds<Pixels>, o: guiraffe_gpui::Point<Pixels>| Bounds::new(r.origin + o, r.size);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(self.spacer))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let o = bounds.origin;
                        // Below the batch, overlapping all of it.
                        window.paint_quad(fill(
                            Bounds::new(point(px(0.), px(0.)), size(px(400.), px(100.))),
                            hsla(0., 0., 0.1, 1.),
                        ));
                        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                            match mode {
                                Mode::Batched => {
                                    quads.borrow_mut().paint(
                                        &mut PaintContext::new(bounds, window, cx),
                                        o,
                                        |batch| {
                                            for i in 0..COUNT {
                                                batch.fill(at(rect(i), o), color(i));
                                            }
                                        },
                                    );
                                }
                                Mode::OneByOne => {
                                    for i in 0..COUNT {
                                        window.paint_quad(fill(at(rect(i), o), color(i)));
                                    }
                                }
                            }
                        });
                        // Above the batch, overlapping part of it.
                        window.paint_quad(fill(
                            Bounds::new(point(px(30.), px(30.)), size(px(20.), px(20.))),
                            hsla(0., 0., 0.9, 1.),
                        ));
                    },
                )
                .size_full(),
            )
    }
}

fn mount(cx: &mut TestAppContext, mode: Mode) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(guiraffe_components::init);
    let (host, vcx) = cx.add_window_view(|_, _| Host {
        mode,
        quads: Rc::new(RefCell::new(RetainedQuads::new())),
        clip: Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(1000.))),
        spacer: px(0.),
    });
    vcx.run_until_parked();
    (host, vcx)
}

fn painted(cx: &mut VisualTestContext) -> Vec<Quad> {
    cx.update(|window, _| window.painted_quads())
}

/// What a frame draws, in drawing order: each quad's bounds, clip and colour.
fn drawn(quads: &[Quad]) -> Vec<String> {
    quads
        .iter()
        .map(|q| format!("{:?} {:?} {:?}", q.bounds, q.content_mask, q.background))
        .collect()
}

/// Both frames draw the same quads, and every two that overlap in the same order: the
/// same picture, whatever order they give quads that don't overlap.
fn assert_same_picture(a: &[Quad], b: &[Quad]) {
    let (da, db) = (drawn(a), drawn(b));
    let mut sorted_a = da.clone();
    let mut sorted_b = db.clone();
    sorted_a.sort();
    sorted_b.sort();
    assert_eq!(sorted_a, sorted_b, "the same quads");
    let place = |d: &[String], key: &String| d.iter().position(|x| x == key);
    for i in 0..a.len() {
        for j in i + 1..a.len() {
            let visible = |q: &Quad| q.bounds.intersect(&q.content_mask.bounds);
            if !visible(&a[i]).intersects(&visible(&a[j])) {
                continue;
            }
            let (bi, bj) = (place(&db, &da[i]), place(&db, &da[j]));
            assert!(bi < bj, "{} drawn under {} in both", da[i], da[j]);
        }
    }
}

fn builds(host: &Entity<Host>, cx: &mut VisualTestContext) -> u64 {
    cx.update(|_, cx| host.read(cx).quads.borrow().builds())
}

fn redraw(host: &Entity<Host>, cx: &mut VisualTestContext) {
    host.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[guiraffe_gpui::test]
fn a_batch_draws_what_painting_its_quads_one_by_one_draws(cx: &mut TestAppContext) {
    let (_, vcx) = mount(cx, Mode::OneByOne);
    let one_by_one = painted(vcx);
    let mut cx2 = TestAppContext::single();
    let (_, vcx2) = mount(&mut cx2, Mode::Batched);
    let batched = painted(vcx2);
    assert_eq!(batched.len(), COUNT + 2);
    assert_same_picture(&batched, &one_by_one);

    // One draw order for the whole batch, between the quads around it.
    let below = batched[0].order;
    let batch = batched[1].order;
    assert!(below < batch);
    assert!(batched[1..=COUNT].iter().all(|q| q.order == batch));
    assert!(batched[COUNT + 1].order > batch);
}

#[guiraffe_gpui::test]
fn an_unchanged_batch_is_copied_and_an_invalidated_one_built_again(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx, Mode::Batched);
    assert_eq!(builds(&host, vcx), 1);
    let first = drawn(&painted(vcx));
    redraw(&host, vcx);
    redraw(&host, vcx);
    assert_eq!(builds(&host, vcx), 1, "copied, not built");
    assert_eq!(drawn(&painted(vcx)), first);

    vcx.update(|_, cx| host.read(cx).quads.borrow_mut().invalidate());
    redraw(&host, vcx);
    assert_eq!(builds(&host, vcx), 2);
    assert_eq!(drawn(&painted(vcx)), first);
}

#[guiraffe_gpui::test]
fn a_new_clip_builds_again_and_clips_every_quad(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx, Mode::Batched);
    let clip = Bounds::new(point(px(20.), px(25.)), size(px(100.), px(20.)));
    host.update(vcx, |host, cx| {
        host.clip = clip;
        cx.notify();
    });
    vcx.run_until_parked();
    assert_eq!(builds(&host, vcx), 2);
    let quads = painted(vcx);
    let scale = vcx.update(|window, _| window.scale_factor());
    let mask = clip.scale(scale);
    // The quads reaching into the clip are kept, each carrying it; the rest are left out.
    let batch: Vec<&Quad> = quads
        .iter()
        .filter(|q| q.content_mask.bounds == mask)
        .collect();
    let reaching = (0..COUNT)
        .filter(|&i| !rect(i).intersect(&clip).is_empty())
        .count();
    assert!(reaching < COUNT);
    assert_eq!(batch.len(), reaching);
    assert_eq!(quads.len(), reaching + 2);
}

#[guiraffe_gpui::test]
fn a_batch_follows_its_canvas_when_layout_moves_it(cx: &mut TestAppContext) {
    let (host, vcx) = mount(cx, Mode::Batched);
    let before = painted(vcx);
    let scale = vcx.update(|window, _| window.scale_factor());
    // A sibling above grows by 12 px: the canvas, under the same clip, moves down.
    host.update(vcx, |host, cx| {
        host.spacer = px(12.);
        cx.notify();
    });
    vcx.run_until_parked();
    assert_eq!(builds(&host, vcx), 1, "moved, not built again");
    let after = painted(vcx);
    assert_eq!(after.len(), before.len());
    let dy = 12. * scale;
    // The quads below and above are painted where they were; the batch's followed.
    for (b, a) in before[1..=COUNT].iter().zip(&after[1..=COUNT]) {
        assert_eq!(a.bounds.origin.x, b.bounds.origin.x);
        assert_eq!(a.bounds.origin.y.0, b.bounds.origin.y.0 + dy);
        assert_eq!(a.bounds.size, b.bounds.size);
    }
    // And they draw what a fresh build there draws.
    vcx.update(|_, cx| host.read(cx).quads.borrow_mut().invalidate());
    redraw(&host, vcx);
    assert_eq!(builds(&host, vcx), 2);
    assert_eq!(drawn(&painted(vcx)), drawn(&after));
}

struct CanvasHost {
    state: Entity<CachedCanvasState>,
}

impl Render for CanvasHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(CachedCanvas::new(&self.state).w(px(800.)).h(px(600.)))
    }
}

/// Items 0..10 all over one spot, so each covers the one before; item 5 also draws text.
fn item(i: u64) -> Sketch {
    let bounds = WorldRect::new(WorldPoint::new(1.0 + i as f64 * 0.1, 1.0), (1.0, 1.0));
    let sketch = Sketch::new().rect(bounds, color(i as usize * 30));
    if i == 5 {
        sketch.text(
            bounds.origin,
            "x",
            px(9.),
            hsla(0., 0., 1., 1.),
            Some(bounds),
        )
    } else {
        sketch
    }
}

#[guiraffe_gpui::test]
fn the_cached_canvas_batches_runs_of_rect_only_items_in_order(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut state = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let s = CachedCanvasState::with_cell((100.0, 100.0), cx);
        s.update(cx, |s, cx| {
            s.set_transform(ViewTransform::new((0., 0.), (50., 12.), (800., 600.)), cx);
            s.set_items((0..10).map(|i| (i, item(i))), cx);
        });
        state = Some(s.clone());
        CanvasHost { state: s }
    });
    vcx.run_until_parked();
    let Some(state) = state else {
        panic!("the host built its state");
    };
    let stats = vcx.update(|_, cx| state.read(cx).last_stats());
    assert_eq!(stats.items_batched, 9, "{stats:?}");
    assert_eq!(stats.batches_built, 2, "{stats:?}");
    assert_eq!(stats.items_painted, 1, "{stats:?}");
    // Drawn in key order, each over the one before, whether batched or not.
    let colors: Vec<String> = painted(vcx)
        .iter()
        .map(|q| format!("{:?}", q.background))
        .collect();
    let expected: Vec<String> = (0..10)
        .map(|i| format!("{:?}", guiraffe_gpui::Background::from(color(i * 30))))
        .collect();
    assert_eq!(colors, expected);
    // That the second batch draws over item 5's label is checked in pixels in
    // `quad_batch_visual.rs`.
}
