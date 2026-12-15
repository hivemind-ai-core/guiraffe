//! Path primitives in a PlotSurface (#243): an unchanged layer replays, a pan moves kept
//! paths without tessellating them, and a change to a 10,000-point polyline rebuilds only
//! the chunk it touched.
use std::{cell::RefCell, rc::Rc};

use guiraffe_core::GuiraffeTheme;
use guiraffe_geometry::axis::{Axis, ValueRange};
use guiraffe_gpui::{
    Context, IntoElement, ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window,
    div, px,
};
use guiraffe_timeline::{
    Layer, PlotSurface,
    plot::{Baseline, CHUNK, Ink, PathPoints, PlotContext, Primitive, Stroke},
};

/// A layer that pushes whatever the test put in its cell.
struct Data(Rc<RefCell<Vec<Primitive>>>);
impl Layer for Data {
    fn prepaint(&self, _: &PlotContext, out: &mut Vec<Primitive>) {
        out.extend(self.0.borrow().iter().cloned());
    }
}

struct Host {
    surface: PlotSurface,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        div()
            .w(px(400.))
            .h(px(200.))
            .relative()
            .child(self.surface.element(theme, false, 20., 0.))
    }
}

fn polyline(n: usize, f: impl Fn(f64) -> f64) -> PathPoints {
    PathPoints::from((0..n).map(|i| (i as f64, f(i as f64))).collect::<Vec<_>>())
}

struct Plot<'a> {
    host: guiraffe_gpui::Entity<Host>,
    layers: Vec<Rc<RefCell<Vec<Primitive>>>>,
    cx: &'a mut VisualTestContext,
}

impl Plot<'_> {
    fn frame(&mut self) -> guiraffe_timeline::plot::PlotPaintStats {
        self.host.update(self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
        self.cx
            .update(|_, cx| self.host.read(cx).surface.last_stats())
    }
    fn set(&mut self, layer: usize, primitives: Vec<Primitive>) {
        *self.layers[layer].borrow_mut() = primitives;
    }
    fn pan(&mut self, seconds: f64) {
        self.host
            .update(self.cx, |h, _| h.surface.axis.start += seconds);
    }
}

fn plot(cx: &mut TestAppContext, layers: usize) -> Plot<'_> {
    cx.update(guiraffe_timeline::init);
    let cells: Vec<_> = (0..layers)
        .map(|_| Rc::new(RefCell::new(Vec::new())))
        .collect();
    let mut surface = PlotSurface::new(Axis::new(0., 10_000., 400.));
    surface.range = Some(ValueRange::new(-1., 1., 200.));
    for cell in &cells {
        surface.add_layer(Data(cell.clone()));
    }
    let (_, vcx) = cx.add_window_view(|_, _| Host { surface });
    let host = vcx
        .update(|window, _| window.root::<Host>().flatten())
        .expect("host");
    Plot {
        host,
        layers: cells,
        cx: vcx,
    }
}

#[guiraffe_gpui::test]
fn an_unchanged_layer_replays_and_a_changed_one_paints_alone(cx: &mut TestAppContext) {
    let mut p = plot(cx, 4);
    let traces: Vec<_> = (0..4)
        .map(|k| polyline(2_048, move |x| (x * 0.01 + k as f64).sin()))
        .collect();
    for (k, t) in traces.iter().enumerate() {
        p.set(
            k,
            vec![Primitive::Polyline {
                points: t.clone(),
                stroke: Stroke::trace(Ink::Accent),
            }],
        );
    }
    let first = p.frame();
    assert_eq!(first.layers_painted, 4);
    assert!(first.paths_built >= 4 * (2_047usize.div_ceil(CHUNK)));
    let steady = p.frame();
    assert_eq!(steady.layers_replayed, 4, "{steady:?}");
    assert_eq!((steady.layers_painted, steady.paths_built), (0, 0));
    // Equal points in a new list still compare equal: the layer replays.
    p.set(
        2,
        vec![Primitive::Polyline {
            points: PathPoints::from(traces[2].points()),
            stroke: Stroke::trace(Ink::Accent),
        }],
    );
    assert_eq!(p.frame().layers_replayed, 4);
    // An ink change repaints the layer but keeps its tessellation.
    p.set(
        1,
        vec![Primitive::Polyline {
            points: traces[1].clone(),
            stroke: Stroke::trace(Ink::Text),
        }],
    );
    let ink = p.frame();
    assert_eq!((ink.layers_painted, ink.layers_replayed), (1, 3));
    assert_eq!(ink.paths_built, 0, "{ink:?}");
}

#[guiraffe_gpui::test]
fn a_pan_moves_paths_without_tessellating(cx: &mut TestAppContext) {
    let mut p = plot(cx, 2);
    let trace = polyline(4_000, |x| (x * 0.01).sin());
    p.set(
        0,
        vec![
            Primitive::Area {
                trace: trace.clone(),
                baseline: Baseline::Value(0.),
                fill: Ink::Accent.alpha(0.2),
            },
            Primitive::Polyline {
                points: trace.clone(),
                stroke: Stroke::trace(Ink::Accent).glow(Ink::Accent.alpha(0.3)),
            },
        ],
    );
    p.set(
        1,
        vec![
            Primitive::Polygon {
                points: PathPoints::from(vec![(10., 0.), (500., 0.9), (900., -0.5)]),
                fill: Some(Ink::Dimmed.alpha(0.5)),
                stroke: Some(Stroke::hairline(Ink::Text)),
            },
            Primitive::Bezier {
                start: (0., 0.),
                segments: Rc::from([[(100., 1.), (200., -1.), (300., 0.)]]),
                stroke: Stroke::bold(Ink::Text),
            },
        ],
    );
    let first = p.frame();
    assert!(first.paths_built > 0);
    for step in 1..4 {
        p.pan(37.5 * f64::from(step));
        let pan = p.frame();
        assert_eq!(pan.paths_built, 0, "a pan tessellates nothing: {pan:?}");
        assert_eq!(pan.paths_reused, first.paths_built);
    }
    // A zoom changes the scale: everything is built again.
    p.host.update(p.cx, |h, _| h.surface.axis.scale *= 2.);
    assert_eq!(p.frame().paths_built, first.paths_built);
}

#[guiraffe_gpui::test]
fn a_change_to_a_long_polyline_rebuilds_only_its_chunk(cx: &mut TestAppContext) {
    let mut p = plot(cx, 1);
    let mut points: Vec<_> = (0..10_000).map(|i| (i as f64, 0.)).collect();
    let set = |p: &mut Plot, points: &[(f64, f64)]| {
        p.set(
            0,
            vec![Primitive::Polyline {
                points: PathPoints::from(points),
                stroke: Stroke::trace(Ink::Accent),
            }],
        )
    };
    set(&mut p, &points);
    let first = p.frame();
    assert_eq!(first.paths_built, 9_999usize.div_ceil(CHUNK));
    points[5_000].1 = 0.5;
    set(&mut p, &points);
    let one = p.frame();
    assert_eq!(one.paths_built, 1, "{one:?}");
    assert_eq!(one.paths_reused, first.paths_built - 1);
    // A point in each of nine chunks: nine chunks.
    for k in 0..9 {
        points[k * CHUNK + 10].1 = 0.25;
    }
    set(&mut p, &points);
    assert_eq!(p.frame().paths_built, 9);
}
