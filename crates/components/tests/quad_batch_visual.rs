//! Golden of a quad batch (#277): overlapping translucent rectangles (some rounded, some
//! bordered) painted as one batch over a panel and under a badge, clipped on the right, and
//! a second batch inside a `paint_layer`. Painting the same rectangles one by one draws the
//! same pixels.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test quad_batch_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::{cell::RefCell, rc::Rc};

use guiraffe_components::RetainedQuads;
use guiraffe_core::PaintContext;
use guiraffe_gpui::{
    AppContext, BorderStyle, Bounds, ContentMask, Context, IntoElement, PaintQuad, ParentElement,
    Pixels, Render, Styled, Window, canvas, div, fill, hsla, point, px, quad, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

/// The batched rectangles, in drawing order: a staircase of translucent notes, each over
/// the one before, some rounded and bordered, and stems across them.
fn rects(origin_y: f32) -> Vec<PaintQuad> {
    let mut quads = Vec::new();
    for i in 0..24 {
        let x = 24. + i as f32 * 14.;
        let y = origin_y + (i % 6) as f32 * 9.;
        let color = hsla((i as f32 * 0.041) % 1., 0.75, 0.55, 0.8);
        let (radius, border) = match i % 3 {
            0 => (px(0.), px(0.)),
            1 => (px(4.), px(0.)),
            _ => (px(3.), px(1.5)),
        };
        quads.push(quad(
            at(x, y, 40., 26.),
            radius,
            color,
            border,
            hsla(0., 0., 0.05, 1.),
            BorderStyle::Solid,
        ));
    }
    for i in 0..30 {
        quads.push(fill(
            at(20. + i as f32 * 12., origin_y + 30., 2., 40.),
            hsla(0.33, 0.8, 0.45, 0.9),
        ));
    }
    quads
}

struct Scene {
    batched: bool,
    first: Rc<RefCell<RetainedQuads>>,
    second: Rc<RefCell<RetainedQuads>>,
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (batched, first, second) = (self.batched, self.first.clone(), self.second.clone());
        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let window = &mut PaintContext::new(bounds, window, cx);
                    let paint =
                        |window: &mut PaintContext<'_>, kept: &Rc<RefCell<RetainedQuads>>, y| {
                            let quads = rects(y);
                            if batched {
                                kept.borrow_mut()
                                    .paint(window, point(px(0.), px(0.)), |batch| {
                                        for q in quads {
                                            batch.push(q);
                                        }
                                    });
                            } else {
                                for q in quads {
                                    window.paint_quad(q);
                                }
                            }
                        };
                    window.paint_quad(fill(at(0., 0., 420., 220.), hsla(0.6, 0.1, 0.12, 1.)));
                    // Below the batch: a panel it overlaps.
                    window.paint_quad(quad(
                        at(12., 8., 300., 90.),
                        px(8.),
                        hsla(0.6, 0.3, 0.3, 1.),
                        px(2.),
                        hsla(0.6, 0.4, 0.6, 1.),
                        BorderStyle::Solid,
                    ));
                    // Clipped on the right.
                    window.with_content_mask(
                        Some(ContentMask {
                            bounds: at(0., 0., 330., 220.),
                        }),
                        |window| paint(window, &first, 14.),
                    );
                    // Above the batch: a badge over part of it.
                    window.paint_quad(quad(
                        at(150., 30., 80., 30.),
                        px(15.),
                        hsla(0.0, 0.85, 0.5, 1.),
                        px(2.),
                        hsla(0., 0., 1., 1.),
                        BorderStyle::Solid,
                    ));
                    // A batch inside a paint layer, over a strip it overlaps.
                    window.paint_quad(fill(at(40., 130., 280., 20.), hsla(0.12, 0.9, 0.6, 1.)));
                    window.paint_layer(at(0., 110., 420., 110.), |window| {
                        paint(window, &second, 120.);
                    });
                },
            )
            .size_full(),
        )
    }
}

fn render(batched: bool) -> image::RgbaImage {
    let mut snap = Snapshotter::new()
        .unwrap()
        .with_setup(guiraffe_components::init);
    snap.render(size(px(420.), px(220.)), move |_, cx| {
        cx.new(|_| Scene {
            batched,
            first: Rc::new(RefCell::new(RetainedQuads::new())),
            second: Rc::new(RefCell::new(RetainedQuads::new())),
        })
    })
    .unwrap()
}

#[test]
fn quad_batch_between_content_below_and_above() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    let batched = render(true);
    let one_by_one = render(false);
    assert!(
        batched.as_raw() == one_by_one.as_raw(),
        "a batch draws what its quads drawn one by one draw"
    );
    assert_snapshot("quad-batch", &batched, &cfg).unwrap();
}

struct CanvasScene {
    state: guiraffe_gpui::Entity<guiraffe_components::CachedCanvasState>,
}

impl Render for CanvasScene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(hsla(0., 0., 0., 1.)).child(
            guiraffe_components::CachedCanvas::new(&self.state)
                .w(px(400.))
                .h(px(200.)),
        )
    }
}

/// Item 5's area, in device pixels, and the rendered canvas: items 0 to 4 rect-only,
/// item 5 a rectangle with a large white label, and with `covered` items 6 to 9 opaque
/// rectangles exactly over item 5 (a second batch).
fn canvas_with_label(covered: bool) -> (image::RgbaImage, Bounds<f32>) {
    use guiraffe_components::cached_canvas::{
        CachedCanvasState, Sketch, ViewTransform, WorldPoint, WorldRect,
    };
    let mut snap = Snapshotter::new()
        .unwrap()
        .with_setup(guiraffe_components::init);
    // 50 px a world unit: item 5 spans (100, 50) to (200, 100).
    let item = |i: u64| {
        let bounds = if i >= 5 {
            WorldRect::new(WorldPoint::new(2.0, 1.0), (2.0, 1.0))
        } else {
            WorldRect::new(WorldPoint::new(0.2 * i as f64, 0.5), (2.0, 1.0))
        };
        let sketch = Sketch::new().rect(bounds, hsla(0.6 + 0.05 * i as f32, 0.8, 0.35, 1.));
        if i == 5 {
            sketch.text(
                bounds.origin,
                "MMMMMMMM",
                px(40.),
                hsla(0., 0., 1., 1.),
                Some(bounds),
            )
        } else {
            sketch
        }
    };
    let count = if covered { 10 } else { 6 };
    let image = snap
        .render(size(px(400.), px(200.)), move |_, cx| {
            let state = CachedCanvasState::with_cell((100.0, 100.0), cx);
            state.update(cx, |s, cx| {
                s.set_transform(ViewTransform::new((0., 0.), (50., 50.), (400., 200.)), cx);
                s.set_items((0..count).map(|i| (i, item(i))), cx);
            });
            cx.new(|_| CanvasScene { state })
        })
        .unwrap();
    let scale = image.width() as f32 / 400.;
    let area = Bounds::new(
        point(100. * scale, 50. * scale),
        size(100. * scale, 50. * scale),
    );
    (image, area)
}

fn white_pixels(image: &image::RgbaImage, area: Bounds<f32>) -> usize {
    let mut white = 0;
    for y in area.origin.y as u32 + 2..(area.origin.y + area.size.height) as u32 - 2 {
        for x in area.origin.x as u32 + 2..(area.origin.x + area.size.width) as u32 - 2 {
            let p = image.get_pixel(x, y);
            if p[0] > 200 && p[1] > 200 && p[2] > 200 {
                white += 1;
            }
        }
    }
    white
}

#[test]
fn a_later_batch_draws_over_an_earlier_items_label() {
    let (uncovered, area) = canvas_with_label(false);
    assert!(
        white_pixels(&uncovered, area) > 50,
        "the label shows over its own rectangle"
    );
    let (covered, area) = canvas_with_label(true);
    assert_eq!(
        white_pixels(&covered, area),
        0,
        "items 6 to 9, batched after the label, cover it"
    );
}
