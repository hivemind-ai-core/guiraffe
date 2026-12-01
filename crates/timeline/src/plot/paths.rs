//! The pure half of plot paths: point lists, strokes, baselines, outlines and the chunking
//! that lets a long polyline rebuild only what changed. No GPUI here.

use super::Ink;
use std::{fmt, ops::Range, rc::Rc};

/// A shared, immutable point list in world units (the plot's axis units, see
/// [`PlotContext::transform`](super::PlotContext::transform)). Cloning is a refcount, so a
/// layer that pushes the same list every frame copies no points, and equality is
/// pointer-first (an unchanged list compares in O(1)).
#[derive(Clone)]
pub struct PathPoints(Rc<[(f64, f64)]>);

impl PathPoints {
    pub fn new(points: impl Into<Rc<[(f64, f64)]>>) -> Self {
        Self(points.into())
    }

    /// `f` sampled at `n` evenly spaced x positions across `x_range`, both ends included
    /// (a transfer curve, a frequency response). `n` below 2 samples the start only.
    pub fn sample(x_range: Range<f64>, n: usize, f: impl Fn(f64) -> f64) -> Self {
        let span = x_range.end - x_range.start;
        let last = n.saturating_sub(1).max(1) as f64;
        Self(
            (0..n.max(1))
                .map(|i| {
                    let x = x_range.start + span * i as f64 / last;
                    (x, f(x))
                })
                .collect(),
        )
    }

    pub fn points(&self) -> &[(f64, f64)] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The same list (a clone of it), not merely equal points.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for PathPoints {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0[..] == other.0[..]
    }
}

impl fmt::Debug for PathPoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PathPoints")
            .field("len", &self.0.len())
            .field("first", &self.0.first())
            .finish()
    }
}

impl From<Vec<(f64, f64)>> for PathPoints {
    fn from(points: Vec<(f64, f64)>) -> Self {
        Self(points.into())
    }
}

impl From<&[(f64, f64)]> for PathPoints {
    fn from(points: &[(f64, f64)]) -> Self {
        Self(points.into())
    }
}

/// An ink at an opacity: area fills, polygon fills and glows sit under data, so they are
/// usually translucent. `Ink::Accent.alpha(0.2)`; a bare [`Ink`] converts at full opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub ink: Ink,
    pub alpha: f32,
}

impl From<Ink> for Tint {
    fn from(ink: Ink) -> Self {
        Self { ink, alpha: 1.0 }
    }
}

impl Ink {
    /// This ink at `alpha` (clamped to 0..=1).
    pub fn alpha(self, alpha: f32) -> Tint {
        Tint {
            ink: self,
            alpha: if alpha.is_finite() {
                alpha.clamp(0.0, 1.0)
            } else {
                1.0
            },
        }
    }
}

/// Theme stroke widths: plots never take raw pixel widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StrokeWidth {
    /// 1 px: grids, guides, secondary traces.
    Hairline,
    /// 1.5 px: a data trace.
    Trace,
    /// 2.5 px: the active or selected trace.
    Bold,
}

impl StrokeWidth {
    pub fn px(self) -> f32 {
        match self {
            Self::Hairline => 1.0,
            Self::Trace => 1.5,
            Self::Bold => 2.5,
        }
    }

    /// The glow's width: a soft halo three times the stroke.
    pub fn glow_px(self) -> f32 {
        self.px() * 3.0
    }
}

/// How a path is outlined. `glow` paints a wider, usually translucent stroke under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub ink: Ink,
    pub width: StrokeWidth,
    pub glow: Option<Tint>,
}

impl Stroke {
    pub fn hairline(ink: Ink) -> Self {
        Self {
            ink,
            width: StrokeWidth::Hairline,
            glow: None,
        }
    }

    pub fn trace(ink: Ink) -> Self {
        Self {
            ink,
            width: StrokeWidth::Trace,
            glow: None,
        }
    }

    pub fn bold(ink: Ink) -> Self {
        Self {
            ink,
            width: StrokeWidth::Bold,
            glow: None,
        }
    }

    pub fn glow(mut self, glow: impl Into<Tint>) -> Self {
        self.glow = Some(glow.into());
        self
    }
}

/// What an [`Area`](super::Primitive::Area) fills down (or up) to.
#[derive(Clone, Debug, PartialEq)]
pub enum Baseline {
    /// A value on the y axis (`Value(0.0)`: the zero line).
    Value(f64),
    /// The plot's bottom edge.
    Bottom,
    /// The plot's top edge.
    Top,
    /// A second trace: the area between two traces (a band, an envelope's range).
    Trace(PathPoints),
}

impl Baseline {
    /// Whether the outline depends on where the plot's edges sit in world units, so a
    /// vertical pan changes its shape rather than moving it.
    pub(crate) fn follows_edges(&self) -> bool {
        matches!(self, Self::Bottom | Self::Top)
    }
}

/// Segments per polyline chunk. A long polyline is stroked as chunks of this many segments
/// (sharing their end points), so changing a few points rebuilds only their chunks. Large
/// enough that a curve sampled per pixel or two is one path (no joints to anti-alias).
pub const CHUNK: usize = 1024;

/// The point ranges of a polyline's chunks: each holds up to [`CHUNK`] segments and shares
/// its last point with the next chunk's first.
pub fn chunk_ranges(len: usize) -> impl Iterator<Item = Range<usize>> {
    let count = if len < 2 {
        usize::from(len == 1)
    } else {
        (len - 1).div_ceil(CHUNK)
    };
    (0..count).map(move |k| {
        let start = k * CHUNK;
        start..(start + CHUNK + 1).min(len)
    })
}

/// Whether chunk `range` of `new` differs from the same chunk of `old`.
pub fn chunk_changed(old: &[(f64, f64)], new: &[(f64, f64)], range: Range<usize>) -> bool {
    old.get(range.clone()) != new.get(range)
}

/// The closed outline of an area under `trace` down to `baseline`, in local pixels.
/// `map` takes world points to local pixels; `edges` are the plot's top and bottom in
/// local pixels.
pub(crate) fn area_outline(
    trace: &[(f64, f64)],
    baseline: &Baseline,
    map: impl Fn((f64, f64)) -> (f32, f32),
    edges: (f32, f32),
) -> Vec<(f32, f32)> {
    let (Some(first), Some(last)) = (trace.first(), trace.last()) else {
        return Vec::new();
    };
    let mut out: Vec<(f32, f32)> = trace.iter().map(|p| map(*p)).collect();
    let (x0, x1) = (map(*first).0, map(*last).0);
    match baseline {
        Baseline::Value(v) => {
            let y = map((first.0, *v)).1;
            out.extend([(x1, y), (x0, y)]);
        }
        Baseline::Bottom => out.extend([(x1, edges.1), (x0, edges.1)]),
        Baseline::Top => out.extend([(x1, edges.0), (x0, edges.0)]),
        Baseline::Trace(other) => out.extend(other.points().iter().rev().map(|p| map(*p))),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_lists_compare_equal_and_clones_by_pointer() {
        let a = PathPoints::new(vec![(0., 1.), (2., 3.)]);
        let b = PathPoints::from(vec![(0., 1.), (2., 3.)]);
        assert_eq!(a, b);
        assert!(!a.ptr_eq(&b));
        assert!(a.ptr_eq(&a.clone()));
        assert_ne!(a, PathPoints::from(vec![(0., 1.)]));
    }

    #[test]
    fn sample_includes_both_ends() {
        let p = PathPoints::sample(0.0..10.0, 3, |x| x * 2.);
        assert_eq!(p.points(), &[(0., 0.), (5., 10.), (10., 20.)]);
        assert_eq!(PathPoints::sample(1.0..2.0, 0, |x| x).points(), &[(1., 1.)]);
    }

    #[test]
    fn chunks_cover_every_segment_once_and_share_ends() {
        assert_eq!(chunk_ranges(0).count(), 0);
        assert_eq!(chunk_ranges(1).collect::<Vec<_>>(), vec![0..1]);
        assert_eq!(chunk_ranges(2).collect::<Vec<_>>(), vec![0..2]);
        assert_eq!(
            chunk_ranges(CHUNK + 1).collect::<Vec<_>>(),
            vec![0..CHUNK + 1]
        );
        let r: Vec<_> = chunk_ranges(CHUNK * 2 + 2).collect();
        assert_eq!(
            r,
            vec![0..CHUNK + 1, CHUNK..2 * CHUNK + 1, 2 * CHUNK..2 * CHUNK + 2]
        );
        let segments: usize = chunk_ranges(10_000).map(|r| r.len() - 1).sum();
        assert_eq!(segments, 9_999);
    }

    #[test]
    fn one_changed_point_changes_only_its_chunks() {
        let old: Vec<_> = (0..10_000).map(|i| (i as f64, 0.)).collect();
        let mut new = old.clone();
        new[5_000].1 = 1.;
        let changed = chunk_ranges(new.len())
            .filter(|r| chunk_changed(&old, &new, r.clone()))
            .count();
        assert_eq!(changed, 1);
        // A shared end point belongs to two chunks.
        let mut new = old.clone();
        new[CHUNK].1 = 1.;
        let changed = chunk_ranges(new.len())
            .filter(|r| chunk_changed(&old, &new, r.clone()))
            .count();
        assert_eq!(changed, 2);
    }

    #[test]
    fn area_outlines_close_to_their_baseline() {
        let trace = [(0., 1.), (1., 2.)];
        let map = |(x, y): (f64, f64)| (x as f32 * 10., 100. - y as f32 * 10.);
        assert_eq!(
            area_outline(&trace, &Baseline::Value(0.), map, (0., 100.)),
            vec![(0., 90.), (10., 80.), (10., 100.), (0., 100.)]
        );
        assert_eq!(
            area_outline(&trace, &Baseline::Top, map, (0., 100.))[2..],
            [(10., 0.), (0., 0.)]
        );
        let lower = PathPoints::from(vec![(0., 0.5), (1., 0.)]);
        assert_eq!(
            area_outline(&trace, &Baseline::Trace(lower), map, (0., 100.))[2..],
            [(10., 100.), (0., 95.)]
        );
        assert!(area_outline(&[], &Baseline::Bottom, map, (0., 100.)).is_empty());
    }

    #[test]
    fn alpha_clamps() {
        assert_eq!(Ink::Accent.alpha(2.).alpha, 1.);
        assert_eq!(Ink::Accent.alpha(f32::NAN).alpha, 1.);
        assert_eq!(Tint::from(Ink::Text).alpha, 1.);
    }
}
