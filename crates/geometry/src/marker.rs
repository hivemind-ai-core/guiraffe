//! Marker shapes: the small glyphs that mark a point (a port, a chart point, a plot handle).
//!
//! [`MarkerShape`] is the pure geometry: how large a shape of a given nominal size is
//! ([`MarkerShape::extent`]), whether a point is inside it ([`MarkerShape::contains`], for
//! hit tests that follow the shape) and its corner points ([`MarkerShape::outline`], for
//! painters). Shapes are sized to carry about the visual weight of a circle of radius `size`,
//! so a square, a diamond and a triangle next to a dot read as the same size. The painter is
//! `guiraffe_components::paint_marker`.

use crate::Point;

/// A marker's outline. Whether it is filled or hollow is the painter's choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum MarkerShape {
    /// A dot, or a ring when hollow.
    #[default]
    Circle,
    /// An axis-aligned square.
    Square,
    /// A square standing on a corner.
    Diamond,
    /// An equilateral triangle pointing along the facing direction (a signal's direction).
    Triangle,
}

/// The corner points of a polygonal marker, without allocating.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outline {
    points: [Point; 4],
    len: usize,
}

impl Outline {
    /// The corners in order; empty for a [`MarkerShape::Circle`].
    pub fn points(&self) -> &[Point] {
        &self.points[..self.len]
    }
}

impl MarkerShape {
    pub const ALL: [MarkerShape; 4] = [
        MarkerShape::Circle,
        MarkerShape::Square,
        MarkerShape::Diamond,
        MarkerShape::Triangle,
    ];

    /// How far the shape reaches from its centre along either axis (half the side of the
    /// square box that holds it, whatever the facing), for a marker of nominal `size` (a
    /// circle's radius). Size a marker's element or hit box `2 * extent` square.
    pub fn extent(self, size: f32) -> f32 {
        size * match self {
            MarkerShape::Circle => 1.,
            // Equal in area to the circle.
            MarkerShape::Square => 0.89,
            // A little larger than equal area: a diamond's points read small.
            MarkerShape::Diamond => 1.3,
            MarkerShape::Triangle => 1.4,
        }
    }

    /// The largest [`MarkerShape::extent`] of any shape at `size`: how far to widen a query
    /// for markers of unknown shape.
    pub fn largest_extent(size: f32) -> f32 {
        MarkerShape::ALL
            .iter()
            .fold(0., |most, shape| shape.extent(size).max(most))
    }

    /// The corners of the shape centred on `centre`, with nominal `size`, a triangle pointing
    /// along `facing` (any non-zero vector; zero points right). Empty for a circle.
    pub fn outline(self, centre: Point, size: f32, facing: Point) -> Outline {
        let r = self.extent(size);
        let p = |x: f32, y: f32| Point::new(centre.x + x, centre.y + y);
        match self {
            MarkerShape::Circle => Outline::default(),
            MarkerShape::Square => Outline {
                points: [p(-r, -r), p(r, -r), p(r, r), p(-r, r)],
                len: 4,
            },
            MarkerShape::Diamond => Outline {
                points: [p(0., -r), p(r, 0.), p(0., r), p(-r, 0.)],
                len: 4,
            },
            MarkerShape::Triangle => {
                let (dx, dy) = unit(facing);
                // Rotations of the facing by ±120°: cos = -1/2, sin = ±√3/2.
                let (c, s) = (-0.5_f32, 3f32.sqrt() / 2.);
                let a = (dx * c - dy * s, dx * s + dy * c);
                let b = (dx * c + dy * s, -dx * s + dy * c);
                Outline {
                    points: [
                        p(dx * r, dy * r),
                        p(a.0 * r, a.1 * r),
                        p(b.0 * r, b.1 * r),
                        Point::default(),
                    ],
                    len: 3,
                }
            }
        }
    }

    /// Whether `at` is inside the shape centred on `centre` with nominal `size` (edges count
    /// as inside), a triangle facing `facing`. Pass a larger size for a hit target bigger
    /// than the drawn shape.
    pub fn contains(self, centre: Point, size: f32, facing: Point, at: Point) -> bool {
        let (x, y) = (at.x - centre.x, at.y - centre.y);
        let r = self.extent(size);
        match self {
            MarkerShape::Circle => x * x + y * y <= r * r,
            MarkerShape::Square => x.abs() <= r && y.abs() <= r,
            MarkerShape::Diamond => x.abs() + y.abs() <= r,
            MarkerShape::Triangle => {
                let outline = self.outline(centre, size, facing);
                let pts = outline.points();
                let side =
                    |a: Point, b: Point| (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
                let (d0, d1, d2) = (
                    side(pts[0], pts[1]),
                    side(pts[1], pts[2]),
                    side(pts[2], pts[0]),
                );
                let eps = 1e-4 * r.max(1.);
                (d0 >= -eps && d1 >= -eps && d2 >= -eps) || (d0 <= eps && d1 <= eps && d2 <= eps)
            }
        }
    }
}

fn unit(v: Point) -> (f32, f32) {
    let len = (v.x * v.x + v.y * v.y).sqrt();
    if len.is_finite() && len > f32::EPSILON {
        (v.x / len, v.y / len)
    } else {
        (1., 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Point = Point::new(10., 20.);
    const RIGHT: Point = Point::new(1., 0.);

    #[test]
    fn every_outline_stays_inside_its_extent() {
        for shape in MarkerShape::ALL {
            let r = shape.extent(5.);
            for facing in [RIGHT, Point::new(0., -1.), Point::new(-3., 4.)] {
                for p in shape.outline(C, 5., facing).points() {
                    assert!((p.x - C.x).abs() <= r + 1e-4, "{shape:?}");
                    assert!((p.y - C.y).abs() <= r + 1e-4, "{shape:?}");
                }
            }
        }
    }

    #[test]
    fn contains_follows_the_shape() {
        let s = 5.;
        // Every shape holds its centre.
        for shape in MarkerShape::ALL {
            assert!(shape.contains(C, s, RIGHT, C), "{shape:?}");
        }
        // A square's corner is in the square, not in the circle or the diamond.
        let corner = Point::new(C.x + 4.3, C.y + 4.3);
        assert!(MarkerShape::Square.contains(C, s, RIGHT, corner));
        assert!(!MarkerShape::Circle.contains(C, s, RIGHT, corner));
        assert!(!MarkerShape::Diamond.contains(C, s, RIGHT, corner));
        // A diamond's point reaches past the square's side.
        let tip = Point::new(C.x + 6.3, C.y);
        assert!(MarkerShape::Diamond.contains(C, s, RIGHT, tip));
        assert!(!MarkerShape::Square.contains(C, s, RIGHT, tip));
        // A triangle facing right holds its tip and not the point behind it.
        let ahead = Point::new(C.x + 6.5, C.y);
        let behind = Point::new(C.x - 6.5, C.y);
        assert!(MarkerShape::Triangle.contains(C, s, RIGHT, ahead));
        assert!(!MarkerShape::Triangle.contains(C, s, RIGHT, behind));
        // Facing left flips it.
        let left = Point::new(-1., 0.);
        assert!(MarkerShape::Triangle.contains(C, s, left, behind));
        assert!(!MarkerShape::Triangle.contains(C, s, left, ahead));
    }

    #[test]
    fn a_zero_or_non_finite_facing_points_right() {
        let zero = MarkerShape::Triangle.outline(C, 5., Point::default());
        let nan = MarkerShape::Triangle.outline(C, 5., Point::new(f32::NAN, 0.));
        let right = MarkerShape::Triangle.outline(C, 5., RIGHT);
        assert_eq!(zero, right);
        assert_eq!(nan, right);
        assert!(
            MarkerShape::Circle
                .outline(C, 5., RIGHT)
                .points()
                .is_empty()
        );
    }
}
