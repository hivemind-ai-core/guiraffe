//! Compositing blocks (#241): render-count gates. A notify on a region, a
//! paint view or a fused view renders that view alone; overlays pass input
//! through. Allocation gates are in `bench/tests/compose.rs`.

use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    App, Bounds, Context, Entity, Hsla, MouseButton, Pixels, Render, TestAppContext,
    VisualTestContext, Window, div, fill, point, px, size, uniform_list,
};
use guiraffe_layout::{Decorate, Fused, PaintView, Painter, ScrollArea, paint_view, region};
use guiraffe_test::render::RenderCounter;
use std::cell::Cell;
use std::rc::Rc;

/// A view with a counter and a tint.
struct Leaf {
    renders: RenderCounter,
    tint: f32,
}

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size_full()
            .child(div().w(px(20.)).h(px(10.)).bg(Hsla::red().alpha(self.tint)))
    }
}

fn leaf(cx: &mut App) -> (Entity<Leaf>, RenderCounter) {
    let renders = RenderCounter::new();
    let counter = renders.clone();
    (cx.new(|_| Leaf { renders, tint: 0.5 }), counter)
}

/// The painted quads' bounds, in logical pixels.
fn quad_bounds(cx: &mut VisualTestContext) -> Vec<Bounds<f32>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .map(|q| {
                Bounds::new(
                    point(q.bounds.origin.x.0 / scale, q.bounds.origin.y.0 / scale),
                    size(
                        q.bounds.size.width.0 / scale,
                        q.bounds.size.height.0 / scale,
                    ),
                )
            })
            .collect()
    })
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Notifies `view` after changing it, draws, and returns the views built.
fn notify_and_draw(cx: &mut VisualTestContext, view: &Entity<Leaf>, tint: f32) -> u64 {
    cx.update(|window, cx| {
        view.update(cx, |leaf, cx| {
            leaf.tint = tint;
            cx.notify();
        });
        window.reset_layout_stats();
        window.draw(cx).clear(cx);
        window.layout_stats().views_built
    })
}

/// Asserts the spliced frame equals a full redraw.
fn assert_frame_is_full_redraw(cx: &mut VisualTestContext) {
    let spliced = cx.update(|window, _| format!("{:?}", window.painted_quads()));
    let full = cx.update(|window, cx| {
        window.set_view_retention(false);
        window.refresh();
        window.draw(cx).clear(cx);
        let quads = format!("{:?}", window.painted_quads());
        window.set_view_retention(true);
        window.refresh();
        window.draw(cx).clear(cx);
        quads
    });
    assert_eq!(
        spliced, full,
        "the spliced frame is what a full redraw draws"
    );
}

// ---------------------------------------------------------------------------
// Decoupled regions, in a stack, a scroll area and a uniform list.

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Stack,
    Scroll,
    List,
}

struct RegionHost {
    renders: RenderCounter,
    place: Place,
    regions: Vec<Entity<Leaf>>,
}

impl Render for RegionHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        match self.place {
            Place::Stack => div()
                .flex()
                .flex_col()
                .children(
                    self.regions
                        .iter()
                        .map(|r| region(r).w(px(100.)).h(px(20.))),
                )
                .into_any_element(),
            Place::Scroll => div()
                .size(px(200.))
                .child(
                    ScrollArea::new("scroll").size_full().children(
                        self.regions
                            .iter()
                            .map(|r| region(r).w(px(100.)).h(px(20.))),
                    ),
                )
                .into_any_element(),
            Place::List => {
                let regions = self.regions.clone();
                div()
                    .size(px(200.))
                    .child(
                        uniform_list("rows", regions.len(), move |range, _, _| {
                            range
                                .filter_map(|i| regions.get(i))
                                .map(|r| region(r).w(px(100.)).h(px(20.)))
                                .collect()
                        })
                        .size_full(),
                    )
                    .into_any_element()
            }
        }
    }
}

fn region_case(cx: &mut TestAppContext, place: Place) {
    cx.update(guiraffe_components::kit::init);
    let host_renders = RenderCounter::new();
    let made: Vec<(Entity<Leaf>, RenderCounter)> = (0..3).map(|_| cx.update(leaf)).collect();
    let regions: Vec<Entity<Leaf>> = made.iter().map(|(e, _)| e.clone()).collect();
    let counters: Vec<RenderCounter> = made.iter().map(|(_, c)| c.clone()).collect();
    let (_, cx) = cx.add_window_view(|_, _| RegionHost {
        renders: host_renders.clone(),
        place,
        regions: regions.clone(),
    });
    frame(cx);
    frame(cx);
    for (index, view) in regions.iter().enumerate() {
        let before: Vec<usize> = counters.iter().map(RenderCounter::get).collect();
        let host_before = host_renders.get();
        let built = notify_and_draw(cx, view, 0.1 * index as f32 + 0.2);
        for (other, counter) in counters.iter().enumerate() {
            assert_eq!(
                counter.get(),
                before[other] + usize::from(other == index),
                "region {other} after notifying {index}"
            );
        }
        assert_eq!(host_renders.get(), host_before, "the host re-rendered");
        assert_eq!(built, 1, "only the notified region is built");
        assert_frame_is_full_redraw(cx);
    }
}

#[guiraffe_gpui::test]
fn a_region_in_a_stack_renders_alone(cx: &mut TestAppContext) {
    region_case(cx, Place::Stack);
}

#[guiraffe_gpui::test]
fn a_region_in_a_scroll_area_renders_alone(cx: &mut TestAppContext) {
    region_case(cx, Place::Scroll);
}

#[guiraffe_gpui::test]
fn a_region_in_a_list_row_renders_alone(cx: &mut TestAppContext) {
    region_case(cx, Place::List);
}

// ---------------------------------------------------------------------------
// Render-only views.

struct Playhead {
    x: f32,
    paints: Rc<Cell<usize>>,
}

impl Painter for Playhead {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, _: &mut App) {
        self.paints.set(self.paints.get() + 1);
        let origin = bounds.origin + point(px(self.x), px(0.));
        window.paint_quad(fill(
            Bounds::new(origin, size(px(1.), bounds.size.height)),
            Hsla::red(),
        ));
    }
}

struct PaintHost {
    renders: RenderCounter,
    playhead: Entity<PaintView<Playhead>>,
    sibling: Entity<Leaf>,
}

impl Render for PaintHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .flex()
            .child(region(&self.sibling).w(px(50.)).h(px(40.)))
            .child(paint_view(&self.playhead).w(px(120.)).h(px(40.)))
    }
}

#[guiraffe_gpui::test]
fn a_paint_view_repaints_without_its_host_its_siblings_or_new_layout(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let paints = Rc::new(Cell::new(0));
    let playhead = cx.update(|cx| {
        PaintView::new(
            Playhead {
                x: 0.,
                paints: paints.clone(),
            },
            cx,
        )
    });
    let (sibling, sibling_renders) = cx.update(leaf);
    let host_renders = RenderCounter::new();
    let (_, cx) = cx.add_window_view(|_, _| PaintHost {
        renders: host_renders.clone(),
        playhead: playhead.clone(),
        sibling,
    });
    frame(cx);
    frame(cx);
    let bounds = cx.update(|_, cx| playhead.read(cx).bounds());
    assert_eq!(bounds.map(|b| b.size), Some(size(px(120.), px(40.))));
    for step in 1..=5 {
        let (host, sibling, painted) = (host_renders.get(), sibling_renders.get(), paints.get());
        let stats = cx.update(|window, cx| {
            playhead.update(cx, |view, cx| view.update(|p| p.x = step as f32 * 10., cx));
            window.reset_layout_stats();
            window.draw(cx).clear(cx);
            window.layout_stats()
        });
        assert_eq!(paints.get(), painted + 1, "painted once per update");
        assert_eq!(host_renders.get(), host, "the host re-rendered");
        assert_eq!(sibling_renders.get(), sibling, "a sibling re-rendered");
        assert_eq!(stats.views_built, 1);
        assert_eq!(stats.nodes_created, 0, "a node was created");
        assert_eq!(stats.style_writes, 0, "a style was written");
        assert_eq!(stats.children_writes, 0, "a child list was written");
        assert_frame_is_full_redraw(cx);
    }
}

// ---------------------------------------------------------------------------
// Fused views.

/// Paints item i as a quad at its cell, tinted by `levels[i]`.
struct Bank {
    renders: RenderCounter,
    fused: Fused,
    levels: Vec<f32>,
    _watch: guiraffe_gpui::Task<()>,
}

impl Render for Bank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        let levels = self.levels.clone();
        self.fused.painter(move |index, bounds, window, _| {
            let alpha = levels.get(index).copied().unwrap_or(0.);
            window.paint_quad(fill(bounds, Hsla::green().alpha(alpha)));
        })
    }
}

/// Rows of a host, each holding one fused cell.
struct Rows {
    renders: RenderCounter,
    fused: Fused,
    order: Vec<guiraffe_layout::FusedKey>,
    bank: Entity<Bank>,
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        // The bank paints after the rows: a later sibling.
        div()
            .relative()
            .size(px(200.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(self.order.iter().map(|&i| {
                        div()
                            .h(px(20.))
                            .flex()
                            .child(div().w(px(30.)))
                            .child(self.fused.cell(i).w(px(8.)).h(px(16.)))
                    })),
            )
            .child(region(&self.bank).absolute().size_full())
    }
}

#[guiraffe_gpui::test]
fn a_fused_view_paints_every_item_at_its_cell_without_rendering_the_rows(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let fused = Fused::new(3);
    let bank_renders = RenderCounter::new();
    let rows_renders = RenderCounter::new();
    let bank = cx.update(|cx| {
        let fused = fused.clone();
        let renders = bank_renders.clone();
        cx.new(|cx| Bank {
            renders,
            _watch: fused.watch(cx),
            fused,
            levels: vec![0.5; 3],
        })
    });
    let (rows, cx) = cx.add_window_view(|_, _| Rows {
        renders: rows_renders.clone(),
        fused: fused.clone(),
        order: vec![0, 1, 2],
        bank: bank.clone(),
    });
    for _ in 0..3 {
        frame(cx);
    }
    cx.run_until_parked();
    frame(cx);
    let places: Vec<_> = (0..3).map(|i| fused.place(i).map(|p| p.bounds)).collect();
    assert!(places.iter().all(Option::is_some), "every cell is placed");
    assert_eq!(
        places[1].map(|b| b.origin.y - places[0].map_or(px(0.), |a| a.origin.y)),
        Some(px(20.))
    );
    let quads = |cx: &mut VisualTestContext| {
        quad_bounds(cx)
            .iter()
            .filter(|b| b.size == size(8., 16.))
            .count()
    };
    assert_eq!(quads(cx), 3, "one quad per item");

    // Changing the levels repaints the bank alone.
    for step in 0..4 {
        let rows_before = rows_renders.get();
        let bank_before = bank_renders.get();
        let built = cx.update(|window, cx| {
            bank.update(cx, |bank, cx| {
                bank.levels = vec![0.1 * step as f32 + 0.1; 3];
                cx.notify();
            });
            window.reset_layout_stats();
            window.draw(cx).clear(cx);
            window.layout_stats().views_built
        });
        assert_eq!(bank_renders.get(), bank_before + 1);
        assert_eq!(rows_renders.get(), rows_before, "the rows re-rendered");
        assert_eq!(built, 1);
        assert_eq!(quads(cx), 3);
    }

    // The rows reorder: the items follow their cells; one cell goes away.
    cx.update(|_, cx| {
        rows.update(cx, |rows, cx| {
            rows.order = vec![2, 0];
            cx.notify();
        })
    });
    frame(cx);
    cx.run_until_parked();
    frame(cx);
    assert_eq!(fused.place(1), None, "a cell no longer drawn is hidden");
    assert_eq!(
        fused.place(2).map(|p| p.bounds.origin.y),
        places[0].map(|b| b.origin.y),
        "item 2 moved to the first row"
    );
    assert_eq!(quads(cx), 2);
}

// ---------------------------------------------------------------------------
// Overlays and underlays on any element.

struct Decorated {
    clicks: Rc<Cell<usize>>,
    overlay_clicks: Rc<Cell<usize>>,
    overlay_input: bool,
    overlay: Entity<Leaf>,
}

impl Render for Decorated {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        let overlay_clicks = self.overlay_clicks.clone();
        div().p(px(10.)).child(
            div()
                .id("content")
                .w(px(100.))
                .h(px(40.))
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    clicks.set(clicks.get() + 1)
                })
                .with_underlay(div().size_full().bg(Hsla::blue()))
                .with_overlay(
                    div()
                        .id("over")
                        .size_full()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            overlay_clicks.set(overlay_clicks.get() + 1)
                        })
                        .child(region(&self.overlay).size_full()),
                )
                .overlay_input(self.overlay_input),
        )
    }
}

#[guiraffe_gpui::test]
fn an_overlay_fills_its_element_passes_input_through_and_redraws_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::init);
    let (overlay, overlay_renders) = cx.update(leaf);
    let clicks = Rc::new(Cell::new(0));
    let overlay_clicks = Rc::new(Cell::new(0));
    let (host, cx) = cx.add_window_view(|_, _| Decorated {
        clicks: clicks.clone(),
        overlay_clicks: overlay_clicks.clone(),
        overlay_input: false,
        overlay: overlay.clone(),
    });
    frame(cx);
    // The underlay fills the element's bounds.
    let filled = quad_bounds(cx).contains(&Bounds::new(point(10., 10.), size(100., 40.)));
    assert!(filled, "the underlay is drawn at the element's bounds");

    cx.simulate_click(point(px(50.), px(30.)), guiraffe_gpui::Modifiers::none());
    assert_eq!(
        (clicks.get(), overlay_clicks.get()),
        (1, 0),
        "the overlay passes input"
    );

    // The overlay's region redraws alone.
    let before = overlay_renders.get();
    let built = notify_and_draw(cx, &overlay, 0.9);
    assert_eq!(overlay_renders.get(), before + 1);
    assert_eq!(built, 1);
    assert_frame_is_full_redraw(cx);

    // An overlay taking input is over the element.
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.overlay_input = true;
            cx.notify();
        })
    });
    frame(cx);
    cx.simulate_click(point(px(50.), px(30.)), guiraffe_gpui::Modifiers::none());
    assert_eq!(
        (clicks.get(), overlay_clicks.get()),
        (1, 1),
        "the overlay takes input"
    );
}
