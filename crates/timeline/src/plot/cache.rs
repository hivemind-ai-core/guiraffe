//! What a [`PlotSurface`](super::PlotSurface) keeps between frames: per layer, last frame's
//! primitives, the paint record they made, and the tessellated paths of its path primitives.
//!
//! - A layer whose primitives equal last frame's, under the same transform, bounds and
//!   theme, replays its [`PaintRecord`]: nothing is built, shaped or allocated.
//! - A layer that changed paints again. Its path primitives whose geometry is unchanged
//!   under the same scale are moved, not tessellated again (a pan); a polyline whose points
//!   changed rebuilds only the [chunks](super::paths::CHUNK) that differ.

use super::paths::{PathPoints, Stroke, Tint, area_outline, chunk_changed, chunk_ranges};
use super::{Ink, Primitive};
use guiraffe_core::{GuiraffeTheme, Rgb};
use guiraffe_geometry::ViewTransform;
use guiraffe_gpui::{
    Bounds, Hsla, PaintRecord, Path, PathBuilder, Pixels, Point, Window, point, px,
};

/// What the last paint of a [`PlotSurface`](super::PlotSurface) did, for tests,
/// benchmarks and overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlotPaintStats {
    /// Layers painted from their primitives.
    pub layers_painted: usize,
    /// Layers copied from what they painted last frame.
    pub layers_replayed: usize,
    /// Paths tessellated (a polyline counts each chunk built, and its glow's).
    pub paths_built: usize,
    /// Paths kept from an earlier frame and painted again, moved if the view panned.
    pub paths_reused: usize,
}

/// How often one layer was drawn since [`PlotSurface::mark_paints`](super::PlotSurface::mark_paints).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayerPaints {
    /// Times its primitives were asked for: a static layer's [`Layer::prepaint`](super::Layer::prepaint)
    /// runs on every paint of the surface, a live layer's paint on every frame it is woken.
    pub prepaints: u64,
    /// Times it painted afresh.
    pub painted: u64,
    /// Times a static layer was copied from what it painted before (its primitives were equal).
    pub replayed: u64,
}

/// Per-layer paint counts since a mark ([`PlotSurface::paints_since_mark`](super::PlotSurface::paints_since_mark)):
/// static layers in stack order, then live layers in the order they were added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlotPaintCounts {
    pub layers: Vec<LayerPaints>,
    pub live: Vec<LayerPaints>,
}

impl PlotPaintCounts {
    /// Prepaints of all static layers.
    pub fn static_prepaints(&self) -> u64 {
        self.layers.iter().map(|l| l.prepaints).sum()
    }
    /// Paints of all live layers.
    pub fn live_paints(&self) -> u64 {
        self.live.iter().map(|l| l.painted).sum()
    }
}

/// A tessellated path, and where one of its world points sat (in window pixels) when it was
/// built: under the same scale it is only moved.
struct KeptPath {
    path: Path<Pixels>,
    anchor: (f64, f64),
    at: Point<Pixels>,
}

/// One path primitive's tessellation, under the frame it was built in.
pub(crate) struct Kept {
    source: Primitive,
    frame: GeometryFrame,
    fill: Vec<KeptPath>,
    glow: Vec<KeptPath>,
    stroke: Vec<KeptPath>,
}

/// What a kept path's shape depends on besides its points: the scale, the size (edges) and,
/// for areas down to an edge, where the edges sit in world units.
#[derive(Clone, Copy, PartialEq)]
struct GeometryFrame {
    scale: (f64, f64),
    size: (f32, f32),
    y_origin: Option<f64>,
}

#[derive(Clone, PartialEq)]
struct Stamp {
    transform: ViewTransform,
    bounds: Bounds<Pixels>,
    background: Rgb,
}

#[derive(Default)]
struct LayerPaint {
    primitives: Vec<Primitive>,
    record: PaintRecord,
    stamp: Option<Stamp>,
    kept: Vec<Option<Kept>>,
}

#[derive(Default)]
pub(crate) struct PlotCache {
    layers: Vec<LayerPaint>,
    scratch: Vec<Primitive>,
    theme: Option<GuiraffeTheme>,
    pub(crate) stats: PlotPaintStats,
    /// Per layer, since the last mark.
    pub(crate) counts: Vec<LayerPaints>,
}

/// Paints one frame of a plot's layers through the cache. `layer(i, out)` appends layer
/// `i`'s primitives.
pub(crate) struct Frame<'a> {
    pub bounds: Bounds<Pixels>,
    pub transform: ViewTransform,
    pub theme: &'a GuiraffeTheme,
    pub background: Rgb,
}

impl PlotCache {
    /// Paints layers `range` of `layers` (a plot split around live layers paints its stack
    /// in several ranges per frame; the stats of a frame start at the range from 0).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        &mut self,
        layers: usize,
        range: std::ops::Range<usize>,
        mut layer: impl FnMut(usize, &mut Vec<Primitive>),
        frame: &Frame,
        window: &mut Window,
        cx: &mut guiraffe_gpui::App,
    ) {
        let mut stats = if range.start == 0 {
            PlotPaintStats::default()
        } else {
            self.stats
        };
        if self.theme.as_ref() != Some(frame.theme) {
            self.theme = Some(frame.theme.clone());
            // Every layer paints afresh, whichever range it is painted in.
            for slot in &mut self.layers {
                slot.stamp = None;
            }
        }
        self.layers.resize_with(layers, LayerPaint::default);
        self.counts.resize(layers, LayerPaints::default());
        let stamp = Stamp {
            transform: frame.transform,
            bounds: frame.bounds,
            background: frame.background,
        };
        for ((i, slot), count) in self
            .layers
            .iter_mut()
            .enumerate()
            .zip(&mut self.counts)
            .skip(range.start)
            .take(range.end.saturating_sub(range.start))
        {
            self.scratch.clear();
            layer(i, &mut self.scratch);
            count.prepaints += 1;
            if slot.stamp.as_ref() == Some(&stamp)
                && slot.primitives == self.scratch
                && window.replay_paint(&slot.record)
            {
                stats.layers_replayed += 1;
                count.replayed += 1;
                continue;
            }
            stats.layers_painted += 1;
            count.painted += 1;
            let primitives = &self.scratch;
            let kept = &mut slot.kept;
            window.record_paint(&mut slot.record, |window| {
                paint_primitives(primitives, Some(kept), frame, &mut stats, window, cx)
            });
            std::mem::swap(&mut slot.primitives, &mut self.scratch);
            slot.stamp = Some(stamp.clone());
        }
        self.stats = stats;
    }
}

/// Paints `primitives`, keeping their paths in `kept` (by index) when given.
pub(crate) fn paint_primitives(
    primitives: &[Primitive],
    mut kept: Option<&mut Vec<Option<Kept>>>,
    frame: &Frame,
    stats: &mut PlotPaintStats,
    window: &mut Window,
    cx: &mut guiraffe_gpui::App,
) {
    if let Some(kept) = kept.as_deref_mut() {
        kept.resize_with(primitives.len(), || None);
    }
    let bounds = frame.bounds;
    let at = |x: f64, y: f64| {
        point(
            bounds.origin.x + px(x as f32),
            bounds.origin.y + px(y as f32),
        )
    };
    let color = |ink: Ink| ink.color(frame.theme, frame.background);
    let tint = |t: Tint| {
        let mut c = color(t.ink);
        c.a *= t.alpha;
        c
    };
    let line = |window: &mut Window, from: (f64, f64), to: (f64, f64), color| {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(at(from.0, from.1));
        path.line_to(at(to.0, to.1));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    for (index, primitive) in primitives.iter().enumerate() {
        match primitive {
            Primitive::Line { from, to, ink } => line(window, *from, *to, color(*ink)),
            Primitive::Rect { x, y, w, h, ink } => {
                window.paint_quad(guiraffe_gpui::fill(
                    Bounds::new(
                        at(*x, *y),
                        guiraffe_gpui::size(px(w.max(0.) as f32), px(h.max(0.) as f32)),
                    ),
                    color(*ink),
                ));
            }
            Primitive::Handle {
                anchor,
                at: grip,
                ink,
                active,
            } => {
                let c = color(*ink);
                line(window, *anchor, *grip, c);
                let r = if *active {
                    super::HANDLE_GRIP_ACTIVE
                } else {
                    super::HANDLE_GRIP
                };
                window.paint_quad(
                    guiraffe_gpui::fill(
                        Bounds::new(
                            at(grip.0 - r, grip.1 - r),
                            guiraffe_gpui::size(px((2. * r) as f32), px((2. * r) as f32)),
                        ),
                        c,
                    )
                    .corner_radii(px(r as f32)),
                );
            }
            Primitive::Text { x, y, text, ink } => {
                let c = color(*ink);
                let shaped = window.text_system().shape_line(
                    text.clone(),
                    px(11.),
                    &[guiraffe_gpui::TextRun {
                        len: text.len(),
                        font: guiraffe_gpui::Font::default(),
                        color: c,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let _ = shaped.paint(
                    at(*x, *y),
                    px(16.),
                    guiraffe_gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            Primitive::Polyline { .. }
            | Primitive::Polygon { .. }
            | Primitive::Area { .. }
            | Primitive::Bezier { .. } => {
                let mut fresh = None;
                let slot = match kept.as_deref_mut().and_then(|k| k.get_mut(index)) {
                    Some(slot) => slot,
                    None => &mut fresh,
                };
                let shape = shape(primitive, slot, frame, stats);
                let (fill, stroke) = match primitive {
                    Primitive::Polyline { stroke, .. } | Primitive::Bezier { stroke, .. } => {
                        (None, Some(*stroke))
                    }
                    Primitive::Polygon { fill, stroke, .. } => (*fill, *stroke),
                    Primitive::Area { fill, .. } => (Some(*fill), None),
                    _ => (None, None),
                };
                if let Some(fill) = fill {
                    paint_kept(&shape.fill, tint(fill), frame, window);
                }
                if let Some(stroke) = stroke {
                    if let Some(glow) = stroke.glow {
                        paint_kept(&shape.glow, tint(glow), frame, window);
                    }
                    paint_kept(&shape.stroke, color(stroke.ink), frame, window);
                }
            }
        }
    }
}

fn paint_kept(paths: &[KeptPath], color: Hsla, frame: &Frame, window: &mut Window) {
    for kept in paths {
        let now = local(frame, kept.anchor);
        let offset = now - kept.at;
        if offset == Point::default() {
            window.paint_path(kept.path.clone(), color);
        } else {
            window.paint_path(kept.path.translated(offset), color);
        }
    }
}

/// A world point in window pixels.
fn local(frame: &Frame, world: (f64, f64)) -> Point<Pixels> {
    let (x, y) = frame.transform.to_local(world);
    point(frame.bounds.origin.x + px(x), frame.bounds.origin.y + px(y))
}

fn geometry_frame(primitive: &Primitive, frame: &Frame) -> GeometryFrame {
    let edges = matches!(primitive, Primitive::Area { baseline, .. } if baseline.follows_edges());
    GeometryFrame {
        scale: frame.transform.scale,
        size: frame.transform.size,
        y_origin: edges.then_some(frame.transform.origin.1),
    }
}

/// Whether two path primitives have the same shape (they may differ in ink).
fn same_geometry(a: &Primitive, b: &Primitive) -> bool {
    use Primitive::*;
    let glow = |s: &Stroke| (s.width, s.glow.is_some());
    match (a, b) {
        (
            Polyline {
                points: p,
                stroke: s,
            },
            Polyline {
                points: q,
                stroke: t,
            },
        ) => glow(s) == glow(t) && p == q,
        (
            Polygon {
                points: p,
                fill: f,
                stroke: s,
            },
            Polygon {
                points: q,
                fill: g,
                stroke: t,
            },
        ) => f.is_some() == g.is_some() && s.as_ref().map(glow) == t.as_ref().map(glow) && p == q,
        (
            Area {
                trace: p,
                baseline: b,
                ..
            },
            Area {
                trace: q,
                baseline: c,
                ..
            },
        ) => b == c && p == q,
        (
            Bezier {
                start: p,
                segments: s,
                stroke: a,
            },
            Bezier {
                start: q,
                segments: t,
                stroke: b,
            },
        ) => glow(a) == glow(b) && p == q && (std::rc::Rc::ptr_eq(s, t) || s == t),
        _ => false,
    }
}

/// The tessellated paths of `primitive`, kept in `slot` and reused when they still fit.
fn shape<'a>(
    primitive: &Primitive,
    slot: &'a mut Option<Kept>,
    frame: &Frame,
    stats: &mut PlotPaintStats,
) -> &'a Kept {
    let geometry = geometry_frame(primitive, frame);
    let fits = matches!(slot, Some(k) if k.frame == geometry);
    match slot {
        Some(k) if fits && same_geometry(&k.source, primitive) => {
            stats.paths_reused += k.fill.len() + k.glow.len() + k.stroke.len();
            k.source = primitive.clone();
        }
        Some(k)
            if fits
                && matches!(
                    (&k.source, primitive),
                    (Primitive::Polyline { stroke: s, .. }, Primitive::Polyline { stroke: t, .. })
                        if s.width == t.width && s.glow.is_some() == t.glow.is_some()
                ) =>
        {
            // Same stroke, other points: rebuild the chunks that changed.
            if let (
                Primitive::Polyline { points: old, .. },
                Primitive::Polyline { points, stroke },
            ) = (&k.source, primitive)
            {
                let old = old.clone();
                rebuild_polyline(k, &old, points, stroke, frame, stats);
            }
            k.source = primitive.clone();
        }
        _ => *slot = Some(build(primitive, geometry, frame, stats)),
    }
    // Every arm above leaves the slot filled.
    slot.get_or_insert_with(|| build(primitive, geometry, frame, stats))
}

fn rebuild_polyline(
    kept: &mut Kept,
    old: &PathPoints,
    points: &PathPoints,
    stroke: &Stroke,
    frame: &Frame,
    stats: &mut PlotPaintStats,
) {
    let ranges: Vec<_> = chunk_ranges(points.len()).collect();
    let glow = stroke.glow.is_some();
    kept.stroke.truncate(ranges.len());
    if glow {
        kept.glow.truncate(ranges.len());
    }
    for (k, range) in ranges.into_iter().enumerate() {
        let changed = chunk_changed(old.points(), points.points(), range.clone());
        let chunk = &points.points()[range];
        if changed || k >= kept.stroke.len() {
            let built = stroke_path(chunk, stroke.width.px(), frame);
            stats.paths_built += 1;
            put(&mut kept.stroke, k, built);
        } else {
            stats.paths_reused += 1;
        }
        if glow {
            if changed || k >= kept.glow.len() {
                let built = stroke_path(chunk, stroke.width.glow_px(), frame);
                stats.paths_built += 1;
                put(&mut kept.glow, k, built);
            } else {
                stats.paths_reused += 1;
            }
        }
    }
}

fn put(paths: &mut Vec<KeptPath>, k: usize, path: Option<KeptPath>) {
    let Some(path) = path else { return };
    match paths.get_mut(k) {
        Some(slot) => *slot = path,
        None => paths.push(path),
    }
}

fn build(
    primitive: &Primitive,
    geometry: GeometryFrame,
    frame: &Frame,
    stats: &mut PlotPaintStats,
) -> Kept {
    let mut kept = Kept {
        source: primitive.clone(),
        frame: geometry,
        fill: Vec::new(),
        glow: Vec::new(),
        stroke: Vec::new(),
    };
    let mut push = |into: &mut Vec<KeptPath>, path: Option<KeptPath>| {
        if let Some(path) = path {
            stats.paths_built += 1;
            into.push(path);
        }
    };
    match primitive {
        Primitive::Polyline { points, stroke } => {
            for range in chunk_ranges(points.len()) {
                let chunk = &points.points()[range];
                if stroke.glow.is_some() {
                    push(
                        &mut kept.glow,
                        stroke_path(chunk, stroke.width.glow_px(), frame),
                    );
                }
                push(
                    &mut kept.stroke,
                    stroke_path(chunk, stroke.width.px(), frame),
                );
            }
        }
        Primitive::Polygon {
            points,
            fill,
            stroke,
        } => {
            let pts = points.points();
            if fill.is_some() {
                let outline: Vec<_> = pts.iter().map(|p| local(frame, *p)).collect();
                push(&mut kept.fill, fill_path(&outline, pts.first().copied()));
            }
            if let Some(stroke) = stroke {
                let closed = |width| {
                    let first = pts.first().copied()?;
                    let mut b = PathBuilder::stroke(px(width));
                    b.move_to(local(frame, first));
                    for p in &pts[1..] {
                        b.line_to(local(frame, *p));
                    }
                    b.close();
                    kept_from(b, first, frame)
                };
                if stroke.glow.is_some() {
                    push(&mut kept.glow, closed(stroke.width.glow_px()));
                }
                push(&mut kept.stroke, closed(stroke.width.px()));
            }
        }
        Primitive::Area {
            trace, baseline, ..
        } => {
            let edges = (0.0, frame.transform.size.1);
            let origin = frame.bounds.origin;
            let outline: Vec<_> = area_outline(
                trace.points(),
                baseline,
                |p| frame.transform.to_local(p),
                edges,
            )
            .into_iter()
            .map(|(x, y)| point(origin.x + px(x), origin.y + px(y)))
            .collect();
            let anchor = trace.points().first().copied();
            push(&mut kept.fill, fill_path(&outline, anchor));
        }
        Primitive::Bezier {
            start,
            segments,
            stroke,
        } => {
            let path = |width: f32| {
                let mut b = PathBuilder::stroke(px(width));
                b.move_to(local(frame, *start));
                for [c1, c2, end] in segments.iter() {
                    b.cubic_bezier_to(local(frame, *end), local(frame, *c1), local(frame, *c2));
                }
                kept_from(b, *start, frame)
            };
            if stroke.glow.is_some() {
                push(&mut kept.glow, path(stroke.width.glow_px()));
            }
            push(&mut kept.stroke, path(stroke.width.px()));
        }
        _ => {}
    }
    kept
}

fn kept_from(builder: PathBuilder, anchor: (f64, f64), frame: &Frame) -> Option<KeptPath> {
    let path = builder.build().ok()?;
    Some(KeptPath {
        path,
        anchor,
        at: local(frame, anchor),
    })
}

fn stroke_path(chunk: &[(f64, f64)], width: f32, frame: &Frame) -> Option<KeptPath> {
    let (first, rest) = chunk.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut b = PathBuilder::stroke(px(width));
    b.move_to(local(frame, *first));
    for p in rest {
        b.line_to(local(frame, *p));
    }
    kept_from(b, *first, frame)
}

fn fill_path(outline: &[Point<Pixels>], anchor: Option<(f64, f64)>) -> Option<KeptPath> {
    let anchor = anchor?;
    let (first, rest) = outline.split_first()?;
    if rest.len() < 2 {
        return None;
    }
    let mut b = PathBuilder::fill();
    b.move_to(*first);
    for p in rest {
        b.line_to(*p);
    }
    b.close();
    let path = b.build().ok()?;
    // The anchor's pixel position is the outline's first point (the trace's first point).
    Some(KeptPath {
        path,
        anchor,
        at: *first,
    })
}

impl Ink {
    pub(crate) fn color(self, theme: &GuiraffeTheme, background: Rgb) -> Hsla {
        self.resolve(theme, background).to_hsla()
    }
}
