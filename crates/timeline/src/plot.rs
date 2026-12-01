//! Shared, chart-independent plot composition. Layers see only visible coordinates.
use crate::{Axis, TimeFormat, ValueRange};
use gpui_kit::{
    AnyElement, Bounds, IntoElement, ParentElement, PathBuilder, Pixels, Styled, canvas, div,
    point, px, size,
};
use guiraffe_core::{
    ColorName, GuiraffeTheme, Rgb, Scheme, StateKind, SurfaceKind, Variant, readable_shade,
};
use guiraffe_geometry::{
    ViewTransform,
    axis::{ValueAxis, value_ticks_into},
};
use std::{ops::Range, rc::Rc};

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
    fn color(self, theme: &GuiraffeTheme, background: Rgb) -> gpui_kit::Hsla {
        self.resolve(theme, background).to_hsla()
    }
}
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
        text: String,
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
                text: crate::axis::label(t, self.0),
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
                text,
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
#[derive(Clone, Copy)]
pub struct Playhead {
    pub time: f64,
    pub format: TimeFormat,
}
impl Layer for Playhead {
    fn prepaint(&self, p: &PlotContext, o: &mut Vec<Primitive>) {
        let x = p.x.x(self.time);
        if !(0. ..=p.x.width).contains(&x) {
            return;
        }
        line(o, (x, 0.), (x, p.height), Ink::Accent);
        if p.header {
            let text = crate::axis::label(self.time, self.format);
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
pub struct Markers(pub Rc<[(f64, String)]>);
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
#[derive(Clone)]
pub struct PlotSurface {
    pub axis: Axis,
    pub range: Option<ValueRange>,
    /// The surface the plot is drawn on (it paints no background of its own). Inks are
    /// resolved against it, so grids and data stay readable on a sunken well.
    pub surface: SurfaceKind,
    layers: Rc<Vec<Rc<dyn Layer>>>,
}
impl PlotSurface {
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            range: None,
            surface: SurfaceKind::Body,
            layers: Rc::new(Vec::new()),
        }
    }
    pub fn timeline(axis: Axis, format: TimeFormat) -> Self {
        let mut s = Self::new(axis);
        s.add_layer(Ruler(format));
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
        let plot = self.clone();
        let background = theme.surfaces().of(self.surface);
        div()
            .absolute()
            .size_full()
            .child(
                canvas(
                    move |b, _, _| {
                        let mut x = plot.axis;
                        x.set_width(f64::from(f32::from(b.size.width)));
                        let height = f64::from(f32::from(b.size.height));
                        let y = plot.range.map(|mut y| {
                            y.height = height;
                            y
                        });
                        plot.commands(&PlotContext {
                            x,
                            y,
                            height,
                            row_height,
                            row_offset,
                            header,
                        })
                    },
                    move |b, commands, window, cx| {
                        paint(&commands, b, &theme, background, window, cx)
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

/// Paint plot primitives in `bounds` (coordinates are relative to its origin), resolving
/// inks against `background`. What [`PlotSurface::element`] runs; a view with its own canvas
/// (handles over a graph) calls it in its paint pass.
pub fn paint(
    commands: &[Primitive],
    bounds: Bounds<Pixels>,
    theme: &GuiraffeTheme,
    background: Rgb,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let at = |x: f64, y: f64| {
        point(
            bounds.origin.x + px(x as f32),
            bounds.origin.y + px(y as f32),
        )
    };
    let stroke = |window: &mut gpui_kit::Window, from: (f64, f64), to: (f64, f64), color| {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(at(from.0, from.1));
        path.line_to(at(to.0, to.1));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    for command in commands {
        match command {
            Primitive::Line { from, to, ink } => {
                stroke(window, *from, *to, ink.color(theme, background));
            }
            Primitive::Rect { x, y, w, h, ink } => {
                window.paint_quad(gpui_kit::fill(
                    gpui_kit::Bounds::new(
                        at(*x, *y),
                        size(px(w.max(0.) as f32), px(h.max(0.) as f32)),
                    ),
                    ink.color(theme, background),
                ));
            }
            Primitive::Handle {
                anchor,
                at: grip,
                ink,
                active,
            } => {
                let color = ink.color(theme, background);
                stroke(window, *anchor, *grip, color);
                let r = if *active {
                    HANDLE_GRIP_ACTIVE
                } else {
                    HANDLE_GRIP
                };
                window.paint_quad(
                    gpui_kit::fill(
                        gpui_kit::Bounds::new(
                            at(grip.0 - r, grip.1 - r),
                            size(px((2. * r) as f32), px((2. * r) as f32)),
                        ),
                        color,
                    )
                    .corner_radii(px(r as f32)),
                );
            }
            Primitive::Text { x, y, text, ink } => {
                let color = ink.color(theme, background);
                let shaped = window.text_system().shape_line(
                    text.clone().into(),
                    px(11.),
                    &[gpui_kit::TextRun {
                        len: text.len(),
                        font: gpui_kit::Font::default(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let _ = shaped.paint(
                    at(*x, *y),
                    px(16.),
                    gpui_kit::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }
}

// Append both triangles and extend the bounds once per diamond. GPUI's
// general-purpose triangle method extends the bounds once per vertex.
pub(crate) fn append_diamond(
    mesh: &mut gpui_kit::Path<Pixels>,
    [top, right, bottom, left]: [gpui_kit::Point<Pixels>; 4],
) {
    use gpui_kit::{PathVertex, point, size};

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
                text: text.clone(),
                ink: Ink::Dimmed,
            });
        }
    }
}
