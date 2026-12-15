//! CachedCanvas pans (#240): buckets moved from what they painted draw the same pixels as
//! painting the panned view afresh.
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::cached_canvas::{
    CachedCanvas, CachedCanvasState, Mark, Sketch, ViewTransform, WorldPoint, WorldRect,
};
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, hsla, px,
    size,
};
use guiraffe_test::{
    diff::{Tolerance, diff},
    snapshot::Snapshotter,
};

struct Host(Entity<CachedCanvasState>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(hsla(0., 0., 0.1, 1.))
            .child(CachedCanvas::new(&self.0).w(px(300.)).h(px(200.)))
    }
}

fn note(i: u64) -> Sketch {
    let x = (i % 20) as f64 * 1.5;
    let y = (i / 20) as f64;
    let bounds = WorldRect::new(WorldPoint::new(x, y), (1.2, 1.0));
    let points: Rc<[WorldPoint]> = (0..4)
        .map(|k| WorldPoint::new(x + f64::from(k) * 0.3, y + 0.2 + 0.5 * f64::from(k % 2)))
        .collect();
    Sketch::new()
        .rect(bounds, hsla((i % 7) as f32 / 7., 0.6, 0.5, 1.))
        .text(
            bounds.origin,
            "C4",
            px(9.),
            hsla(0., 0., 1., 1.),
            Some(bounds),
        )
        .mark(Mark::Polyline {
            points,
            width: px(1.5),
            color: hsla(0.15, 0.9, 0.7, 1.),
        })
}

/// 50 px a beat, 16 px a row; the pan is 12.5 px across and 4 px down: whole device pixels
/// at the test window's scale of 2.
fn view(panned: bool) -> ViewTransform {
    let (x, y) = if panned {
        PAN.with(|p| p.get())
    } else {
        (0., 0.)
    };
    ViewTransform::new((x, y), (50., 16.), (300., 200.))
}

thread_local! {
    static PAN: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((0.25, 0.25)) };
}

fn render(panned_at_start: bool, pan_later: bool) -> image::RgbaImage {
    let state: Rc<RefCell<Option<Entity<CachedCanvasState>>>> = Rc::default();
    let keep = state.clone();
    let mut snap = Snapshotter::new()
        .expect("snapshotter")
        .with_setup(guiraffe_components::init);
    snap.render_after(
        size(px(300.), px(200.)),
        move |_, cx| {
            let canvas = CachedCanvasState::with_cell((6.0, 4.0), cx);
            canvas.update(cx, |c, cx| {
                c.set_transform(view(panned_at_start), cx);
                c.set_items((0..400).map(|i| (i, note(i))), cx);
            });
            *keep.borrow_mut() = Some(canvas.clone());
            cx.new(|_| Host(canvas))
        },
        {
            let state = state.clone();
            move |_, cx| {
                if pan_later && let Some(s) = state.borrow().as_ref() {
                    s.update(cx, |c, cx| c.set_transform(view(true), cx));
                }
            }
        },
    )
    .expect("render (is a wgpu adapter available?)")
}

#[test]
fn a_moved_pan_draws_what_painting_afresh_draws() {
    let fresh = render(true, false);
    let moved = render(false, true);
    let report = diff(
        (fresh.as_raw(), fresh.width(), fresh.height()),
        (moved.as_raw(), moved.width(), moved.height()),
        Tolerance::EXACT,
    );
    assert!(
        report.matches(Tolerance::EXACT),
        "a moved pan differs from a fresh paint: {report:?}"
    );
}

/// A trackpad pan of fractions of a pixel: snapped to device pixels, moved, and still the
/// pixels a fresh paint at that (snapped) position draws.
#[test]
fn a_fractional_pan_draws_what_painting_afresh_draws() {
    PAN.with(|p| p.set((0.2537, 0.3191)));
    let fresh = render(true, false);
    let moved = render(false, true);
    let report = diff(
        (fresh.as_raw(), fresh.width(), fresh.height()),
        (moved.as_raw(), moved.width(), moved.height()),
        Tolerance::EXACT,
    );
    assert!(report.matches(Tolerance::EXACT), "{report:?}");
}
