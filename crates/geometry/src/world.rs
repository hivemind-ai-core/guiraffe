//! World coordinates and the view transform every surface consumes
//! (docs/design/blocks/viewport-axes.md, section 2.1).
//!
//! World positions are `f64`, so ticks and sample-accurate seconds keep their precision far
//! from zero. They become `f32` pixels only at paint time, after the transform's origin is
//! subtracted. The one `Viewport` model (#245) derives a [`ViewTransform`]; surfaces such as
//! the cached canvas take it and keep no viewport of their own.

/// A point in world units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorldPoint {
    pub x: f64,
    pub y: f64,
}

impl WorldPoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// A rectangle in world units: its top-left (smallest) corner and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WorldRect {
    pub origin: WorldPoint,
    pub size: (f64, f64),
}

impl WorldRect {
    pub const fn new(origin: WorldPoint, size: (f64, f64)) -> Self {
        Self { origin, size }
    }

    /// The rectangle spanning two corners, in either order.
    pub fn from_corners(a: WorldPoint, b: WorldPoint) -> Self {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Self::new(WorldPoint::new(x0, y0), (x1 - x0, y1 - y0))
    }

    /// The far corner.
    pub fn max(&self) -> WorldPoint {
        WorldPoint::new(self.origin.x + self.size.0, self.origin.y + self.size.1)
    }

    /// The smallest rectangle holding both.
    pub fn union(&self, other: &Self) -> Self {
        let (a, b) = (self.max(), other.max());
        Self::from_corners(
            WorldPoint::new(
                self.origin.x.min(other.origin.x),
                self.origin.y.min(other.origin.y),
            ),
            WorldPoint::new(a.x.max(b.x), a.y.max(b.y)),
        )
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PxRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// `local_px = (world - origin) * scale`, per axis. `scale.1` is negative for a y axis whose
/// larger values sit higher.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ViewTransform {
    pub origin: (f64, f64),
    /// Pixels per world unit. A zero or non-finite scale is treated as the smallest positive
    /// one, so nothing divides by zero.
    pub scale: (f64, f64),
    /// The surface's pixel size this transform was made for.
    pub size: (f32, f32),
}

impl Default for ViewTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

fn usable(scale: f64) -> f64 {
    if scale.is_finite() && scale.abs() > f64::EPSILON {
        scale
    } else {
        f64::EPSILON
    }
}

impl ViewTransform {
    /// World units are pixels, origin at the surface's top-left, no size.
    pub const IDENTITY: Self = Self {
        origin: (0.0, 0.0),
        scale: (1.0, 1.0),
        size: (0.0, 0.0),
    };

    pub fn new(origin: (f64, f64), scale: (f64, f64), size: (f32, f32)) -> Self {
        Self {
            origin,
            scale,
            size,
        }
    }

    /// A world point in local pixels.
    pub fn to_local(&self, world: (f64, f64)) -> (f32, f32) {
        (
            ((world.0 - self.origin.0) * usable(self.scale.0)) as f32,
            ((world.1 - self.origin.1) * usable(self.scale.1)) as f32,
        )
    }

    /// Local pixels in world units.
    pub fn to_world(&self, local: (f32, f32)) -> (f64, f64) {
        (
            f64::from(local.0) / usable(self.scale.0) + self.origin.0,
            f64::from(local.1) / usable(self.scale.1) + self.origin.1,
        )
    }

    /// A world rectangle in local pixels (normalised, so a flipped axis still gives a
    /// positive size).
    pub fn rect_to_local(&self, world: WorldRect) -> PxRect {
        let max = world.max();
        let a = self.to_local((world.origin.x, world.origin.y));
        let b = self.to_local((max.x, max.y));
        PxRect {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    /// The world rectangle the surface shows.
    pub fn visible_world(&self) -> WorldRect {
        let a = self.to_world((0.0, 0.0));
        let b = self.to_world(self.size);
        WorldRect::from_corners(WorldPoint::new(a.0, a.1), WorldPoint::new(b.0, b.1))
    }

    /// Same scale and size, origin moved: a scroll.
    pub fn is_pan_of(&self, other: &Self) -> bool {
        self.scale == other.scale && self.size == other.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_far_from_zero() {
        let t = ViewTransform::new((1.0e9, 50.0), (4.0, 12.0), (800.0, 600.0));
        assert_eq!(t.to_local((1.0e9 + 10.0, 52.0)), (40.0, 24.0));
        assert_eq!(t.to_world((40.0, 24.0)), (1.0e9 + 10.0, 52.0));
    }

    #[test]
    fn flipped_rects_stay_positive_and_visible_world_spans_size() {
        let t = ViewTransform::new((0.0, 10.0), (2.0, -2.0), (100.0, 20.0));
        let r = t.rect_to_local(WorldRect::new(WorldPoint::new(0.0, 5.0), (5.0, 2.0)));
        assert_eq!(
            r,
            PxRect {
                x: 0.0,
                y: 6.0,
                w: 10.0,
                h: 4.0
            }
        );
        let v = t.visible_world();
        assert_eq!(v.origin, WorldPoint::new(0.0, 0.0));
        assert_eq!(v.size, (50.0, 10.0));
        assert!(t.is_pan_of(&ViewTransform {
            origin: (3.0, 3.0),
            ..t
        }));
        assert!(!t.is_pan_of(&ViewTransform {
            scale: (1.0, 1.0),
            ..t
        }));
    }

    #[test]
    fn a_zero_scale_does_not_divide_by_zero() {
        let t = ViewTransform::new((0.0, 0.0), (0.0, 0.0), (1.0, 1.0));
        assert!(t.to_world((1.0, 1.0)).0.is_finite());
    }
}
