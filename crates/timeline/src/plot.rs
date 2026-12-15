//! Shared, chart-independent plot composition. Layers see only visible coordinates.
use crate::{Axis, TimeFormat, ValueRange};
use guiraffe_gpui::{
    AnyElement, Bounds, IntoElement, ParentElement, Pixels, SharedString, Styled, canvas, div,
};
use guiraffe_core::{
    ColorName, GuiraffeTheme, Rgb, Scheme, StateKind, SurfaceKind, Variant, readable_shade,
};
use guiraffe_geometry::{
    ViewTransform,
    axis::{ValueAxis, value_ticks_into},
};
use std::{cell::RefCell, ops::Range, rc::Rc};

mod cache;
pub mod frequency;
mod hsla;
mod live;
mod paths;
pub use cache::{LayerPaints, PlotPaintCounts, PlotPaintStats};
pub use frequency::FrequencyGrid;
pub use live::{LiveFrame, LiveHandle, LiveLayer, LivePlacement};
pub use paths::{
    Baseline, CHUNK, PathPoints, Stroke, StrokeWidth, Tint, chunk_changed, chunk_ranges,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Border,
    /// Minor grid lines: the border colour, darkened or lightened until it clears
    /// [`GRID_CONTRAST`] on the plot's surface.
    Minor,
    Text,
    Dimmed,
    /// The theme's primary colour, at the nearest shade that clears [`INK_CONTRAST`].
    Accent,
    Selection,
    SelectionText,
    LabelBackground,
    /// Alternating bands: a neutral that clears [`STRIPE_CONTRAST`] on the plot's surface.
    Stripe,
    /// The theme's recessed (sunken) surface: inactive or out-of-range time.
    Recess,
    /// A palette family at the nearest shade to the filled one that clears [`INK_CONTRAST`]
    /// on the plot's surface.
    Color(ColorName),
    /// Exact shades of a family per scheme: `(color, light, dark)`.
    Shade(ColorName, u8, u8),
    /// An exact colour in both schemes.
    Rgb(Rgb),
}

/// Lines and marks that carry data: 3:1 (WCAG 1.4.11).
pub const INK_CONTRAST: f32 = 3.0;
/// Grid lines: visible, but well below data ink.
pub const GRID_CONTRAST: f32 = 1.25;
/// Alternating bands: the smallest step that still reads as a band.
pub const STRIPE_CONTRAST: f32 = 1.08;

impl Ink {
    /// The colour this ink paints on `background` (the plot's surface).
    pub fn resolve(self, theme: &GuiraffeTheme, background: Rgb) -> Rgb {
        let s = theme.surfaces();
        let neutral = match theme.scheme {
            Scheme::Light => ColorName::Gray,
            Scheme::Dark => ColorName::Dark,
        };
        let index_of = |rgb: Rgb, fallback: u8| {
            neutral
                .shades()
                .iter()
                .position(|shade| *shade == rgb)
                .and_then(|i| u8::try_from(i).ok())
                .unwrap_or(fallback)
        };
        let filled = theme.resolve_ctx().filled_shade();
        match self {
            Self::Border => s.border,
            Self::LabelBackground => s.body,
            Self::Minor => {
                if s.border.contrast(background) >= GRID_CONTRAST {
                    s.border
                } else {
                    readable_shade(neutral, index_of(s.border, 3), background, GRID_CONTRAST)
                }
            }
            Self::Stripe => {
                readable_shade(neutral, index_of(s.surface, 1), background, STRIPE_CONTRAST)
            }
            Self::Recess => s.sunken,
            Self::Text => s.text,
            Self::Dimmed => s.dimmed,
            Self::Accent => readable_shade(theme.primary, filled, background, INK_CONTRAST),
            Self::SelectionText => {
                theme
                    .state(StateKind::Selected, Variant::Filled, None)
                    .foreground
            }
            Self::Selection => {
                theme
                    .state(StateKind::Selected, Variant::Filled, None)
                    .background
            }
            Self::Color(c) => readable_shade(c, filled, background, INK_CONTRAST),
            Self::Shade(c, light, dark) => c.shade(match theme.scheme {
                Scheme::Light => light,
                Scheme::Dark => dark,
            }),
            Self::Rgb(rgb) => rgb,
        }
    }
}
/// A drawing command of a plot layer. `Line`, `Rect`, `Text` and `Handle` are in the
/// layer's pixels (relative to the plot's top-left); the path primitives (`Polyline`,
/// `Polygon`, `Area`, `Bezier`) are in world units, mapped by
/// [`PlotContext::transform`], and are tessellated once and kept: see [`PlotSurface`].
#[derive(Clone, Debug, PartialEq)]
pub enum Primitive {
    Line {
        from: (f64, f64),
        to: (f64, f64),
        ink: Ink,
    },
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        ink: Ink,
    },
    Text {
        x: f64,
        y: f64,
        text: SharedString,
        ink: Ink,
    },
    /// A bezier tangent handle: a line from the key at `anchor` to a grip at `at`. `active`
    /// draws the grip larger (hovered or dragged). Hit-test grips with
    /// [`guiraffe_geometry::spatial::pick_nearest`] and `GRAB_HANDLE`.
    Handle {
        anchor: (f64, f64),
        at: (f64, f64),
        ink: Ink,
        active: bool,
    },
    /// An open polyline through `points`.
    Polyline { points: PathPoints, stroke: Stroke },
    /// A closed path through `points`, filled and/or outlined.
    Polygon {
        points: PathPoints,
        fill: Option<Tint>,
        stroke: Option<Stroke>,
    },
    /// The area between `trace` and `baseline`: a value, the plot's bottom or top edge, or
    /// a second trace (a band). Outline it with a [`Primitive::Polyline`] on the same points.
    Area {
        trace: PathPoints,
        baseline: Baseline,
        fill: Tint,
    },
    /// Cubic beziers from `start`: each segment is `[c1, c2, end]`.
    Bezier {
        start: (f64, f64),
        segments: Rc<[[(f64, f64); 3]]>,
        stroke: Stroke,
    },
}

/// Half the side of a handle grip, in pixels; [`HANDLE_GRIP_ACTIVE`] when active.
pub const HANDLE_GRIP: f64 = 3.0;
pub const HANDLE_GRIP_ACTIVE: f64 = 4.5;
#[derive(Clone, Copy)]
pub struct PlotContext {
    pub x: Axis,
    pub y: Option<ValueRange>,
    pub height: f64,
    pub row_height: f64,
    pub row_offset: f64,
    pub header: bool,
}
impl PlotContext {
    /// World units to the layer's pixels: x in the axis's units (time), y in the value
    /// range's units (larger values higher) when the plot has one, else in pixels. Path
    /// primitives are mapped with it.
    pub fn transform(&self) -> ViewTransform {
        let mut t = self.x.transform();
        if let Some(y) = self.y {
            t.origin.1 = y.hi;
            t.scale.1 = -y.height / (y.hi - y.lo).max(f64::EPSILON);
        }
        t.size.1 = self.height as f32;
        t
    }
    pub fn visible_rows(&self, count: usize) -> Range<usize> {
        let row = self.row_height.max(1.);
        let start = (self.row_offset.max(0.) / row).floor() as usize;
        start.min(count)
            ..(((self.row_offset.max(0.) + self.height.max(0.)) / row)
                .ceil()
                .max(0.) as usize)
                .min(count)
    }
}
/// Custom layers append bounded viewport drawing commands in stack order.
pub trait Layer: 'static {
    fn prepaint(&self, plot: &PlotContext, out: &mut Vec<Primitive>);
}
fn line(out: &mut Vec<Primitive>, a: (f64, f64), b: (f64, f64), ink: Ink) {
    out.push(Primitive::Line {
        from: a,
        to: b,
        ink,
    });
}
#[derive(Clone, Copy)]
pub struct Ruler(pub TimeFormat);
impl Layer for Ruler {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if !p.header {
            return;
        }
        let mut ticks = Vec::new();
        p.x.major_ticks_into(90., self.0, &mut ticks);
        for &t in &ticks {
            let x = p.x.x(t);
            line(o, (x, 0.), (x, p.height), Ink::Border);
            o.push(Primitive::Text {
                x: x + 4.,
                y: 4.,
                text: crate::axis::label(t, self.0).into(),
                ink: Ink::Dimmed,
            });
        }
    }
}
#[derive(Clone, Copy)]
pub struct Gridlines {
    pub x: bool,
    pub y: bool,
    pub minor: bool,
    pub format: TimeFormat,
}
impl Default for Gridlines {
    fn default() -> Self {
        Self {
            x: true,
            y: true,
            minor: true,
            format: TimeFormat::Seconds,
        }
    }
}
impl Layer for Gridlines {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if p.header {
            return;
        }
        if self.x {
            let major = p.x.tick_step(90., self.format);
            let calendar = matches!(self.format, TimeFormat::Days) && major >= 30. * 86_400.;
            let step = if !self.minor {
                major
            } else if matches!(self.format, TimeFormat::Musical { .. }) {
                p.x.tick_step(18., self.format)
            } else {
                major / 5.
            };
            let mut ticks = Vec::new();
            if calendar {
                p.x.major_ticks_into(90., self.format, &mut ticks);
            } else {
                p.x.ticks_into(step, &mut ticks);
            }
            for &t in &ticks {
                let x = p.x.x(t);
                let major_tick = calendar || (t / major - (t / major).round()).abs() < 1e-6;
                line(
                    o,
                    (x, 0.),
                    (x, p.height),
                    if major_tick { Ink::Border } else { Ink::Minor },
                );
            }
        }
        if self.y
            && let Some(y) = p.y
        {
            let mut ticks = Vec::new();
            value_ticks_into(&y, 48., &mut ticks);
            for &v in &ticks {
                let yy = y.y(v);
                line(o, (0., yy), (p.x.width, yy), Ink::Border);
            }
        }
    }
}
/// Value labels paint in a foreground pass so data never obscures them.
#[derive(Clone, Copy)]
pub struct ValueLabels;
impl Layer for ValueLabels {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if p.header {
            return;
        }
        let Some(y) = p.y else { return };
        let mut ticks = Vec::new();
        value_ticks_into(&y, 48., &mut ticks);
        for &value in &ticks {
            let text = format!("{value:.2}");
            let yy = (y.y(value) - 8.).clamp(2., (p.height - 18.).max(2.));
            let width = (text.len() as f64 * 7. + 8.).min(p.x.width);
            o.push(Primitive::Rect {
                x: 2.,
                y: yy,
                w: width,
                h: 16.,
                ink: Ink::LabelBackground,
            });
            o.push(Primitive::Text {
                x: 6.,
                y: yy,
                text: text.into(),
                ink: Ink::Dimmed,
            });
        }
    }
}
#[derive(Clone, Copy)]
pub struct GridMarks(pub TimeFormat);
impl Layer for GridMarks {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if p.header {
            let mut ticks = Vec::new();
            p.x.major_ticks_into(18., self.0, &mut ticks);
            for &t in &ticks {
                let x = p.x.x(t);
                line(o, (x, p.height - 4.), (x, p.height), Ink::Dimmed);
            }
        }
    }
}
/// Vertical line in logical pixels relative to the plot's top left.
/// Convert a world coordinate with the plot axis before storing it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VRule {
    pub x_px: f64,
    pub top_px: f64,
    pub bottom_px: f64,
    pub ink: Ink,
}

impl Layer for VRule {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        let x = self.x_px;
        let bottom = self.bottom_px;
        if !(0. ..=p.x.width).contains(&x) || !self.top_px.is_finite() || !bottom.is_finite() {
            return;
        }
        let top = self.top_px.max(0.);
        let bottom = bottom.min(p.height);
        if top < bottom {
            line(out, (x, top), (x, bottom), self.ink);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Playhead {
    pub time: f64,
    pub format: TimeFormat,
}
impl Layer for Playhead {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        self.paint(p, o, || crate::axis::label(self.time, self.format).into());
    }
}

struct LabelledPlayhead(Playhead, SharedString);

impl Layer for LabelledPlayhead {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        self.0.paint(p, o, || self.1.clone());
    }
}

impl Playhead {
    pub(crate) fn with_label(self, label: SharedString) -> impl Layer {
        LabelledPlayhead(self, label)
    }

    fn paint(&self, p: &PlotContext, o: &mut Vec<Primitive>, label: impl FnOnce() -> SharedString) {
        let x = p.x.x(self.time);
        if !(0. ..=p.x.width).contains(&x) {
            return;
        }
        line(o, (x, 0.), (x, p.height), Ink::Accent);
        if p.header {
            let text = label();
            let width = (text.len() as f64 * 8. + 8.)
                .clamp(24., 150.)
                .min(p.x.width);
            let left = (x - width / 2.).clamp(0., (p.x.width - width).max(0.));
            o.push(Primitive::Rect {
                x: left,
                y: 0.,
                w: width,
                h: p.height,
                ink: Ink::Selection,
            });
            o.push(Primitive::Text {
                x: left + 4.,
                y: 4.,
                text,
                ink: Ink::SelectionText,
            });
        }
    }
}
#[derive(Clone, Copy)]
pub struct SelectionBox {
    pub start: (f64, f64),
    pub end: (f64, f64),
}
impl Layer for SelectionBox {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if p.header {
            return;
        }
        let (x0, x1) = (self.start.0.min(self.end.0), self.start.0.max(self.end.0));
        let (y0, y1) = (self.start.1.min(self.end.1), self.start.1.max(self.end.1));
        for (a, b) in [
            ((x0, y0), (x1, y0)),
            ((x1, y0), (x1, y1)),
            ((x1, y1), (x0, y1)),
            ((x0, y1), (x0, y0)),
        ] {
            line(o, a, b, Ink::Accent);
        }
    }
}

#[derive(Clone)]
pub struct Markers(pub Rc<[(f64, SharedString)]>);
impl Layer for Markers {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        for (t, text) in self
            .0
            .iter()
            .filter(|(t, _)| *t >= p.x.start && *t <= p.x.end())
        {
            let x = p.x.x(*t);
            line(o, (x, 0.), (x, p.height), Ink::Dimmed);
            if p.header {
                o.push(Primitive::Text {
                    x: x + 4.,
                    y: 4.,
                    text: text.clone(),
                    ink: Ink::Text,
                });
            }
        }
    }
}
#[derive(Clone, Copy)]
pub struct Zebra {
    pub rows: usize,
}
impl Layer for Zebra {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if !p.header {
            for r in p.visible_rows(self.rows).filter(|r| r % 2 == 1) {
                o.push(Primitive::Rect {
                    x: 0.,
                    y: r as f64 * p.row_height - p.row_offset,
                    w: p.x.width,
                    h: p.row_height,
                    ink: Ink::Stripe,
                });
            }
        }
    }
}
#[derive(Clone)]
pub struct BackgroundBands {
    pub intervals: Rc<[(f64, f64)]>,
    pub ink: Ink,
}
impl Layer for BackgroundBands {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if !p.header {
            for (a, b) in self
                .intervals
                .iter()
                .filter(|(a, b)| *b >= p.x.start && *a <= p.x.end())
            {
                let x = p.x.x(*a).max(0.);
                o.push(Primitive::Rect {
                    x,
                    y: 0.,
                    w: p.x.x(*b).min(p.x.width) - x,
                    h: p.height,
                    ink: self.ink,
                });
            }
        }
    }
}
/// A plot: an axis, an optional value range and a stack of [`Layer`]s.
///
/// Painting keeps, per layer, what it painted and the paths it tessellated. A frame
/// replays a layer whose primitives equal last frame's (pointer-equal [`PathPoints`]
/// compare in O(1)) under the same bounds, transform and theme; a changed layer paints
/// again, moving its unchanged path primitives rather than tessellating them (a pan), and
/// rebuilding only the changed chunks of a polyline. See [`PlotSurface::last_stats`].
/// Clones share that cache: paint one clone in one place.
#[derive(Clone)]
pub struct PlotSurface {
    pub axis: Axis,
    pub range: Option<ValueRange>,
    /// The surface the plot is drawn on (it paints no background of its own). Inks are
    /// resolved against it, so grids and data stay readable on a sunken well.
    pub surface: SurfaceKind,
    /// Fill the plot's width with this x range at every size (a frequency plot): each frame
    /// fits the axis's start and scale to it. `None` (the default) keeps the axis's scale, so
    /// a wider plot shows more (a timeline).
    pub fit_x: Option<(f64, f64)>,
    layers: Rc<Vec<Rc<dyn Layer>>>,
    cache: Rc<RefCell<cache::PlotCache>>,
    live: live::LiveLayers,
}
impl PlotSurface {
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            range: None,
            surface: SurfaceKind::Body,
            fit_x: None,
            layers: Rc::new(Vec::new()),
            cache: Rc::default(),
            live: Default::default(),
        }
    }
    pub fn timeline(axis: Axis, format: TimeFormat) -> Self {
        Self::timeline_with_ruler(axis, format, Ruler(format))
    }

    pub(crate) fn timeline_with_ruler(axis: Axis, format: TimeFormat, ruler: impl Layer) -> Self {
        let mut s = Self::new(axis);
        s.add_layer(ruler);
        s.add_layer(GridMarks(format));
        s.add_layer(Gridlines {
            format,
            ..Default::default()
        });
        s
    }
    pub fn add_layer(&mut self, layer: impl Layer) {
        Rc::make_mut(&mut self.layers).push(Rc::new(layer));
    }
    pub fn insert_layer(&mut self, index: usize, layer: impl Layer) {
        let layers = Rc::make_mut(&mut self.layers);
        layers.insert(index.min(layers.len()), Rc::new(layer));
    }
    pub fn clear_layers(&mut self) {
        self.layers = Rc::default();
    }
    pub fn commands(&self, context: &PlotContext) -> Vec<Primitive> {
        let mut out = Vec::new();
        for l in self.layers.iter() {
            l.prepaint(context, &mut out)
        }
        out
    }
    /// What the last paint did.
    pub fn last_stats(&self) -> PlotPaintStats {
        self.cache.borrow().stats
    }

    /// Adds a layer fed by live data over the static layers: it is woken by the sources it
    /// watches and repaints alone, with the static layers' [`PlotContext`] (see
    /// [`LiveLayer`]). Live layers paint in the order added, over every static layer, and
    /// are placed by [`PlotSurface::element`] (or [`PlotSurface::live_element`] beside a
    /// canvas of your own). Add them once and keep the surface: each is a view.
    pub fn add_live_layer<L: LiveLayer>(
        &mut self,
        layer: L,
        cx: &mut guiraffe_gpui::App,
    ) -> LiveHandle<L> {
        self.live.add(layer, LivePlacement::Over, cx)
    }

    /// [`PlotSurface::add_live_layer`] at `placement` in the stack: `LivePlacement::Below(1)`
    /// puts a spectrum over the grid (layer 0) and under the response curve. It still repaints
    /// alone: the static layers over it are kept from last frame.
    pub fn add_live_layer_at<L: LiveLayer>(
        &mut self,
        layer: L,
        placement: LivePlacement,
        cx: &mut guiraffe_gpui::App,
    ) -> LiveHandle<L> {
        self.live.add(layer, placement, cx)
    }

    /// The x axis a frame `width` pixels wide paints with: the axis, fitted to
    /// [`PlotSurface::fit_x`] when set. Map pointer positions with it.
    pub fn x_axis(&self, width: f64) -> Axis {
        fit_axis(self.axis, self.fit_x, width)
    }

    /// Starts counting paints afresh (see [`PlotSurface::paints_since_mark`]).
    pub fn mark_paints(&self) {
        if let Ok(mut cache) = self.cache.try_borrow_mut() {
            cache
                .counts
                .iter_mut()
                .for_each(|c| *c = LayerPaints::default());
        }
        self.live.mark();
    }

    /// Per layer, how often it prepainted and painted since [`PlotSurface::mark_paints`] (or
    /// since it was made): for render-locality tests ("a spectrum frame painted only the
    /// spectrum").
    pub fn paints_since_mark(&self) -> PlotPaintCounts {
        PlotPaintCounts {
            layers: self
                .cache
                .try_borrow()
                .map(|c| c.counts.clone())
                .unwrap_or_default(),
            live: self.live.counts(),
        }
    }

    /// The context a frame of `bounds` gives the layers.
    fn context(
        &self,
        bounds: Bounds<Pixels>,
        header: bool,
        row_height: f64,
        row_offset: f64,
    ) -> PlotContext {
        plot_context(
            self.x_axis(f64::from(f32::from(bounds.size.width))),
            self.range,
            bounds,
            header,
            row_height,
            row_offset,
        )
    }

    /// Paints the plot into `bounds` through its cache (see the [type docs](Self)). What
    /// [`PlotSurface::element`] runs; call it from a canvas of your own to draw a plot
    /// under your own hit testing.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        header: bool,
        row_height: f64,
        row_offset: f64,
        theme: &GuiraffeTheme,
        window: &mut guiraffe_gpui::Window,
        cx: &mut guiraffe_gpui::App,
    ) {
        self.paint_layers(
            bounds,
            0..self.layers.len(),
            header,
            row_height,
            row_offset,
            theme,
            window,
            cx,
        );
    }

    /// Paints static layers `range` (see [`PlotSurface::paint`]).
    #[allow(clippy::too_many_arguments)]
    fn paint_layers(
        &self,
        bounds: Bounds<Pixels>,
        range: Range<usize>,
        header: bool,
        row_height: f64,
        row_offset: f64,
        theme: &GuiraffeTheme,
        window: &mut guiraffe_gpui::Window,
        cx: &mut guiraffe_gpui::App,
    ) {
        let context = self.context(bounds, header, row_height, row_offset);
        let Ok(mut cache) = self.cache.try_borrow_mut() else {
            return;
        };
        let frame = cache::Frame {
            bounds,
            transform: context.transform(),
            theme,
            background: theme.surfaces().of(self.surface),
        };
        let layers = &self.layers;
        cache.paint(
            layers.len(),
            range,
            |i, out| {
                if let Some(layer) = layers.get(i) {
                    layer.prepaint(&context, out)
                }
            },
            &frame,
            window,
            cx,
        );
    }

    pub fn navigate(&mut self, x: f64, dx: f64, dy: f64, zoom: bool) -> bool {
        if zoom {
            self.axis.zoom_at(x, (1. + dy * 0.002).max(0.1))
        } else {
            let d = if dx != 0. { dx } else { dy };
            if !d.is_finite() || d == 0. {
                false
            } else {
                self.axis.pan_px(-d);
                true
            }
        }
    }
    pub fn fit(&mut self, start: f64, end: f64, margin: f64) {
        self.axis.fit(start, end, margin);
    }

    /// The view as the shared [`ViewTransform`]: x is the time axis; y is the value window
    /// (larger values higher, so a negative y scale) or the identity without one.
    pub fn transform(&self) -> ViewTransform {
        let mut t = self.axis.transform();
        if let Some(r) = self.range {
            t.origin.1 = r.hi;
            t.scale.1 = -r.height / (r.hi - r.lo).max(f64::EPSILON);
            t.size.1 = r.height as f32;
        }
        t
    }

    /// Take the origin and scale of `t` (a viewport's transform). The surface keeps its own
    /// pixel size, which its view measures. y applies only with a value window. Returns
    /// whether anything changed.
    pub fn set_transform(&mut self, t: &ViewTransform) -> bool {
        let width = self.axis.width;
        let mut changed = self.axis.set_from_transform_x(&ViewTransform {
            size: (width as f32, t.size.1),
            ..*t
        });
        if let Some(r) = self.range {
            let px = t.scale.1.abs();
            if px.is_finite() && px > 0.0 && t.origin.1.is_finite() {
                let hi = t.origin.1;
                let next = ValueRange::new(hi - r.height / px, hi, r.height);
                changed |= next != r;
                self.range = Some(next);
            }
        }
        changed
    }
    pub fn value_labels(&self, theme: GuiraffeTheme) -> AnyElement {
        let mut labels = Self::new(self.axis);
        labels.range = self.range;
        labels.surface = self.surface;
        labels.add_layer(ValueLabels);
        labels.element(theme, false, 1., 0.)
    }
    pub fn element(
        &self,
        theme: GuiraffeTheme,
        header: bool,
        row_height: f64,
        row_offset: f64,
    ) -> AnyElement {
        let layers = self.layers.len();
        let canvas_of = |range: Range<usize>| {
            let plot = self.clone();
            let theme = theme.clone();
            canvas(
                |_, _, _| {},
                move |b, _, window, cx| {
                    plot.paint_layers(
                        b,
                        range.clone(),
                        header,
                        row_height,
                        row_offset,
                        &theme,
                        window,
                        cx,
                    )
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element()
        };
        let root = div().absolute().size_full();
        let Some(view) = self.live_view(&theme, header, row_height, row_offset) else {
            return root.child(canvas_of(0..layers)).into_any_element();
        };
        // The static stack in ranges, with the live layers placed between them.
        let mut children = vec![self.live.sync(view)];
        let mut start = 0;
        for split in self.live.splits(layers) {
            if split > start {
                children.push(canvas_of(start..split));
                start = split;
            }
            children.extend(self.live.regions(layers, Some(split)));
        }
        if start < layers {
            children.push(canvas_of(start..layers));
        }
        root.children(children).into_any_element()
    }

    /// The live layers alone, filling their parent: place it over a canvas of your own that
    /// calls [`PlotSurface::paint`] with the same arguments. Every live layer is placed over
    /// that canvas, whatever its [`LivePlacement`]; [`PlotSurface::element`] honours it.
    pub fn live_element(
        &self,
        theme: GuiraffeTheme,
        header: bool,
        row_height: f64,
        row_offset: f64,
    ) -> AnyElement {
        let mut root = div().absolute().size_full();
        if let Some(view) = self.live_view(&theme, header, row_height, row_offset) {
            root = root
                .child(self.live.sync(view))
                .children(self.live.regions(self.layers.len(), None));
        }
        root.into_any_element()
    }

    fn live_view(
        &self,
        theme: &GuiraffeTheme,
        header: bool,
        row_height: f64,
        row_offset: f64,
    ) -> Option<live::LiveView> {
        (!self.live.is_empty()).then(|| live::LiveView {
            axis: self.axis,
            range: self.range,
            fit_x: self.fit_x,
            surface: self.surface,
            theme: theme.clone(),
            header,
            row_height,
            row_offset,
        })
    }
}

/// `axis` at `width` pixels, fitted to `fit` when given.
pub(crate) fn fit_axis(mut axis: Axis, fit: Option<(f64, f64)>, width: f64) -> Axis {
    axis.set_width(width);
    if let Some((a, b)) = fit {
        axis.fit(a, b, 0.0);
    }
    axis
}

/// The context a frame of `bounds` gives the layers of a plot over `axis` and `range`.
pub(crate) fn plot_context(
    axis: Axis,
    range: Option<ValueRange>,
    bounds: Bounds<Pixels>,
    header: bool,
    row_height: f64,
    row_offset: f64,
) -> PlotContext {
    let mut x = axis;
    x.set_width(f64::from(f32::from(bounds.size.width)));
    let height = f64::from(f32::from(bounds.size.height));
    let y = range.map(|mut y| {
        y.height = height;
        y
    });
    PlotContext {
        x,
        y,
        height,
        row_height,
        row_offset,
        header,
    }
}

/// Paints plot primitives in `bounds` once, without the [`PlotSurface`] cache: pixel
/// primitives are relative to the bounds' origin, path primitives are mapped by
/// `transform` (a [`PlotContext::transform`]). Inks resolve against `background`. For a
/// view with its own canvas (handles over a graph) painting a few primitives per frame.
pub fn paint(
    commands: &[Primitive],
    bounds: Bounds<Pixels>,
    transform: ViewTransform,
    theme: &GuiraffeTheme,
    background: Rgb,
    window: &mut guiraffe_gpui::Window,
    cx: &mut guiraffe_gpui::App,
) {
    let frame = cache::Frame {
        bounds,
        transform,
        theme,
        background,
    };
    cache::paint_primitives(
        commands,
        None,
        &frame,
        &mut PlotPaintStats::default(),
        window,
        cx,
    );
}

// Append both triangles and extend the bounds once per diamond. GPUI's
// general-purpose triangle method extends the bounds once per vertex.
pub(crate) fn append_diamond(
    mesh: &mut guiraffe_gpui::Path<Pixels>,
    [top, right, bottom, left]: [guiraffe_gpui::Point<Pixels>; 4],
) {
    use guiraffe_gpui::{PathVertex, point, size};

    mesh.bounds = mesh.bounds.union(&Bounds::new(
        point(left.x, top.y),
        size(right.x - left.x, bottom.y - top.y),
    ));
    mesh.vertices.extend(
        [top, right, bottom, top, bottom, left].map(|xy_position| PathVertex {
            xy_position,
            st_position: point(0., 1.),
            content_mask: Default::default(),
        }),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn grid_and_default_inks_are_readable_on_every_surface_in_both_schemes() {
        use guiraffe_core::{GuiraffeTheme, Scheme, SurfaceKind};
        for scheme in [Scheme::Light, Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let s = theme.surfaces();
            for kind in [SurfaceKind::Body, SurfaceKind::Raised, SurfaceKind::Sunken] {
                let bg = s.of(kind);
                let check = |ink: super::Ink, min: f32| {
                    let c = ink.resolve(&theme, bg).contrast(bg);
                    assert!(c >= min, "{scheme:?} {kind:?} {ink:?}: {c:.2}:1 < {min}");
                };
                check(super::Ink::Minor, super::GRID_CONTRAST);
                check(super::Ink::Stripe, super::STRIPE_CONTRAST);
                check(super::Ink::Accent, super::INK_CONTRAST);
                for family in guiraffe_core::ColorName::ALL {
                    if !matches!(
                        family,
                        guiraffe_core::ColorName::Dark | guiraffe_core::ColorName::Gray
                    ) {
                        let threshold = super::INK_CONTRAST + guiraffe_core::CONTRAST_MARGIN;
                        let best = family
                            .shades()
                            .iter()
                            .copied()
                            .max_by(|a, b| a.contrast(bg).total_cmp(&b.contrast(bg)))
                            .unwrap_or(bg);
                        if best.contrast(bg) >= threshold {
                            check(super::Ink::Color(family), super::INK_CONTRAST);
                        } else {
                            // No shade clears 3:1 (yellow on a light surface, KNOWN_ISSUES):
                            // the ink is the family's most readable shade.
                            assert_eq!(
                                super::Ink::Color(family).resolve(&theme, bg),
                                best,
                                "{scheme:?} {kind:?} {family:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn exact_inks_are_used_as_given() {
        use guiraffe_core::{ColorName, GuiraffeTheme, Rgb, Scheme};
        let light = GuiraffeTheme::default();
        let dark = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        let ink = super::Ink::Shade(ColorName::Teal, 8, 4);
        assert_eq!(ink.resolve(&light, Rgb::WHITE), ColorName::Teal.shade(8));
        assert_eq!(ink.resolve(&dark, Rgb::WHITE), ColorName::Teal.shade(4));
        assert_eq!(
            super::Ink::Rgb(Rgb::hex(0xabcdef)).resolve(&dark, Rgb::BLACK),
            Rgb::hex(0xabcdef)
        );
    }

    #[test]
    fn recess_is_the_sunken_surface_and_separates_from_the_body() {
        use guiraffe_core::{GuiraffeTheme, SURFACE_STEP, Scheme};
        for scheme in [Scheme::Light, Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let s = theme.surfaces();
            let recess = super::Ink::Recess.resolve(&theme, s.body);
            assert_eq!(recess, s.sunken);
            assert!(recess.contrast(s.body) >= SURFACE_STEP, "{scheme:?}");
        }
    }

    use super::*;
    #[test]
    fn layers_are_ordered_culled_and_share_navigation() {
        let mut surface = PlotSurface::timeline(Axis::new(0., 10., 500.), TimeFormat::Seconds);
        surface.add_layer(BackgroundBands {
            intervals: Rc::from([(-10., -1.), (2., 4.), (12., 20.)]),
            ink: Ink::Stripe,
        });
        let p = PlotContext {
            x: surface.axis,
            y: None,
            height: 100.,
            row_height: 20.,
            row_offset: 40.,
            header: false,
        };
        assert_eq!(p.visible_rows(100), 2..7);
        let commands = surface.commands(&p);
        assert!(matches!(
            commands.last(),
            Some(Primitive::Rect {
                x: 100.,
                w: 100.,
                ..
            })
        ));
        let mut lines = Vec::new();
        let rule = VRule {
            x_px: p.x.x(2.),
            top_px: 4.,
            bottom_px: 110.,
            ink: Ink::Accent,
        };
        rule.prepaint(&p, &mut lines);
        VRule { x_px: -1., ..rule }.prepaint(&p, &mut lines);
        assert!(matches!(
            lines.as_slice(),
            [Primitive::Line {
                from: (100., 4.),
                to: (100., 100.),
                ..
            }]
        ));
        let anchor = surface.axis.t(125.);
        assert!(surface.navigate(125., 0., 100., true));
        assert!((surface.axis.t(125.) - anchor).abs() < 1e-10);
        assert!(!surface.navigate(0., 0., 0., false));
        surface.fit(-1., 1., 0.);
        assert!((surface.axis.end() - 1.).abs() < 1e-10);
    }
}

/// Value labels through a [`ValueAxis`]: at the grid lines, each reading the value there.
/// The plot's window (`PlotContext::y`) is in axis coordinates. Paint it in a foreground
/// pass, like [`ValueLabels`].
#[derive(Clone)]
pub struct MappedValueLabels(pub Rc<dyn ValueAxis>);

impl Layer for MappedValueLabels {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        if p.header {
            return;
        }
        let Some(y) = p.y else { return };
        let mut text = String::new();
        let mut ticks = Vec::new();
        value_ticks_into(&y, 48., &mut ticks);
        for &a in &ticks {
            self.0.label(self.0.from_axis(a), &mut text);
            let yy = (y.y(a) - 8.).clamp(2., (p.height - 18.).max(2.));
            let width = (text.len() as f64 * 7. + 8.).min(p.x.width);
            o.push(Primitive::Rect {
                x: 2.,
                y: yy,
                w: width,
                h: 16.,
                ink: Ink::LabelBackground,
            });
            o.push(Primitive::Text {
                x: 6.,
                y: yy,
                text: text.clone().into(),
                ink: Ink::Dimmed,
            });
        }
    }
}
