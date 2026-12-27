//! Marker painting: [`paint_marker`] draws a [`MarkerShape`] (dot or ring, square, diamond,
//! triangle), filled or hollow, and [`marker`] is the same as an element that fills its
//! parent. Ports, chart points and plot handles share it; the geometry (size, hit test) is
//! `guiraffe_geometry::marker`.
//!
//! ```ignore
//! // A hollow diamond in a 12 px box, its hit area the same box.
//! div().id("port").size(px(2. * MarkerShape::Diamond.extent(5.)))
//!     .child(marker(MarkerShape::Diamond, MarkerPaint::hollow(ink, px(1.5))))
//! ```

use guiraffe_core::PaintContext;
use guiraffe_geometry::{MarkerShape, Point as GeoPoint};
use guiraffe_gpui::{
    Bounds, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled, canvas, fill, point, px,
};

/// How a marker is inked: a fill, an outline, or both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerPaint {
    /// The fill; `None` draws it hollow.
    pub fill: Option<Hsla>,
    /// The outline colour and width, drawn inside the shape's extent.
    pub stroke: Option<(Hsla, Pixels)>,
    /// The direction a [`MarkerShape::Triangle`] points (ignored by the others).
    pub facing: GeoPoint,
}

impl MarkerPaint {
    /// Filled with `color`, no outline.
    pub fn filled(color: Hsla) -> Self {
        Self {
            fill: Some(color),
            stroke: None,
            facing: GeoPoint::new(1., 0.),
        }
    }

    /// An outline of `color`, `width` wide, with nothing inside.
    pub fn hollow(color: Hsla, width: Pixels) -> Self {
        Self {
            fill: None,
            stroke: Some((color, width)),
            facing: GeoPoint::new(1., 0.),
        }
    }

    /// Also fill the inside (a hollow marker on a surface colour, say).
    pub fn with_fill(mut self, fill: Hsla) -> Self {
        self.fill = Some(fill);
        self
    }

    /// Point a triangle along `facing`.
    pub fn facing(mut self, facing: GeoPoint) -> Self {
        self.facing = facing;
        self
    }
}

/// Paint `shape` centred on `centre` at nominal `size` (a circle's radius; the shape reaches
/// [`MarkerShape::extent`] from the centre). Circles and squares are quads; a diamond or a
/// triangle is a tessellated path, so keep them in a cached view or paint record when there
/// are many.
pub fn paint_marker(
    p: &mut PaintContext<'_>,
    centre: Point<Pixels>,
    size: Pixels,
    shape: MarkerShape,
    paint: MarkerPaint,
) {
    let size = size.as_f32();
    let r = shape.extent(size);
    if !(r.is_finite() && r > 0.) {
        return;
    }
    match shape {
        MarkerShape::Circle | MarkerShape::Square => {
            let bounds = Bounds::new(
                point(centre.x - px(r), centre.y - px(r)),
                guiraffe_gpui::size(px(2. * r), px(2. * r)),
            );
            let radius = if shape == MarkerShape::Circle {
                px(r)
            } else {
                px(0.)
            };
            let mut quad = fill(bounds, paint.fill.unwrap_or_default()).corner_radii(radius);
            if let Some((color, width)) = paint.stroke {
                quad = quad.border_widths(width).border_color(color);
            }
            p.paint_quad(quad);
        }
        MarkerShape::Diamond | MarkerShape::Triangle => {
            let c = GeoPoint::new(centre.x.as_f32(), centre.y.as_f32());
            let to_px = |at: &GeoPoint| point(px(at.x), px(at.y));
            if let Some(color) = paint.fill {
                let outline = shape.outline(c, size, paint.facing);
                let mut path = PathBuilder::fill();
                trace(&mut path, outline.points().iter().map(to_px));
                if let Ok(path) = path.build() {
                    p.paint_path(path, color);
                }
            }
            if let Some((color, width)) = paint.stroke {
                // Inset by half the width so the outline stays inside the extent.
                let inset = (size - width.as_f32() / 2. * size / r).max(0.);
                let outline = shape.outline(c, inset, paint.facing);
                let mut path = PathBuilder::stroke(width);
                trace(&mut path, outline.points().iter().map(to_px));
                if let Ok(path) = path.build() {
                    p.paint_path(path, color);
                }
            }
        }
    }
}

fn trace(path: &mut PathBuilder, mut points: impl Iterator<Item = Point<Pixels>>) {
    if let Some(first) = points.next() {
        path.move_to(first);
        for p in points {
            path.line_to(p);
        }
        path.close();
    }
}

/// A marker that fills its parent: centred, as large as the parent's shorter side allows
/// for `shape` (`2 * extent` fits it). Size the parent to the hit area you want.
pub fn marker(shape: MarkerShape, paint: MarkerPaint) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let half = bounds.size.width.min(bounds.size.height).as_f32() / 2.;
            let size = half / shape.extent(1.);
            paint_marker(
                &mut PaintContext::new(bounds, window, cx),
                bounds.center(),
                px(size),
                shape,
                paint,
            );
        },
    )
    .size_full()
}
