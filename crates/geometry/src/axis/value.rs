//! Value axes (#182): how values map onto a plot axis, so a curve editor can
//! follow a parameter's taper (log for frequencies, a power curve for times) and label it in
//! the parameter's unit.
//!
//! A [`ValueAxis`] maps a value to an *axis coordinate* and back. Views keep their vertical
//! window in axis coordinates, so grid lines, panning and zooming are even along the axis,
//! and only the labels and the data go through the mapping. The default is linear (the
//! coordinate is the value).
//!
//! A parameter that already has a `guiraffe_components::mapping::ValueMapping` (a knob's or
//! slider's taper) adapts in a few lines: `to_axis` is its `to_normal`, `from_axis` its
//! `value_at`, and `label` its `format`. (A normalised mapping clamps outside its range, so
//! a view zoomed out past the range shows the ends flat.)
//!
//! ```
//! use guiraffe_geometry::axis::{AxisMap, LogAxis};
//! use std::rc::Rc;
//!
//! let axis = Rc::new(LogAxis::new(20.0));
//! let map = AxisMap::new(Some(axis), 20.0, 20_000.0, 300.0);
//! // 632 Hz is half way up a 20 Hz .. 20 kHz log axis.
//! assert!((map.y(632.455_532) - 150.0).abs() < 1e-3);
//! assert!((map.v(150.0) - 632.455_532).abs() < 1e-3);
//! ```

use std::{fmt::Write, rc::Rc};

use super::{Axis, TimeFormat};

/// A vertical window over values (or value-axis coordinates): `lo` at the bottom, `hi` at
/// the top, across `height` pixels (pixel 0 is the top).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
    pub lo: f64,
    pub hi: f64,
    pub height: f64,
}

impl ValueRange {
    /// A range with `lo`/`hi` swapped if needed and a non-degenerate span.
    pub fn new(lo: f64, hi: f64, height: f64) -> Self {
        let lo = if lo.is_finite() { lo } else { 0. };
        let hi = if hi.is_finite() { hi } else { 1. };
        let height = if height.is_finite() && height > 0. {
            height
        } else {
            1.
        };
        let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        let hi = if hi - lo < 1e-9 { lo + 1.0 } else { hi };
        Self { lo, hi, height }
    }

    /// Pixel y of `v` (top is 0).
    pub fn y(&self, v: f64) -> f64 {
        let span = (self.hi - self.lo).max(f64::EPSILON);
        (self.hi - v) / span * self.height
    }

    /// The value at pixel y.
    pub fn v(&self, y: f64) -> f64 {
        let span = (self.hi - self.lo).max(f64::EPSILON);
        self.hi - y / self.height.max(f64::EPSILON) * span
    }

    /// This window as a flipped y [`Axis`] (larger values sit higher).
    pub fn axis(&self) -> Axis {
        Axis::new(self.lo, self.hi, self.height)
    }

    /// The window a flipped y axis shows.
    pub fn from_axis(axis: &Axis) -> Self {
        Self::new(axis.start, axis.end(), axis.width)
    }
}

/// A monotonic mapping from values to axis coordinates, with labels.
// `from_axis` is the inverse of `to_axis`, as hosts name it, not a constructor.
#[allow(clippy::wrong_self_convention)]
pub trait ValueAxis: 'static {
    /// The axis coordinate of `v`. Must increase with `v` and be finite for finite `v`.
    fn to_axis(&self, v: f64) -> f64;
    /// The value at axis coordinate `a` (the inverse of [`ValueAxis::to_axis`]).
    fn from_axis(&self, a: f64) -> f64;
    /// Write the label for `v` into `out` (cleared first, so a caller can reuse one buffer).
    fn label(&self, v: f64, out: &mut String) {
        compact_label(v, out);
    }
}

/// Fewer decimals for larger values: `0.25`, `2.5`, `25`, `250`.
pub fn compact_label(v: f64, out: &mut String) {
    out.clear();
    let decimals = match v.abs() {
        a if a >= 100.0 => 0,
        a if a >= 10.0 => 1,
        _ => 2,
    };
    let _ = write!(out, "{v:.decimals$}");
}

/// The coordinate is the value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinearAxis;

impl ValueAxis for LinearAxis {
    fn to_axis(&self, v: f64) -> f64 {
        v
    }
    fn from_axis(&self, a: f64) -> f64 {
        a
    }
}

/// Base-10 logarithmic: equal steps per decade. Values at or below `floor` map to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogAxis {
    pub floor: f64,
}

impl LogAxis {
    /// `floor` must be positive; anything else becomes `1e-9`.
    pub fn new(floor: f64) -> Self {
        Self {
            floor: if floor.is_finite() && floor > 0.0 {
                floor
            } else {
                debug_assert!(false, "LogAxis floor must be positive: {floor}");
                1e-9
            },
        }
    }
}

impl ValueAxis for LogAxis {
    fn to_axis(&self, v: f64) -> f64 {
        v.max(self.floor).log10()
    }
    fn from_axis(&self, a: f64) -> f64 {
        10f64.powf(a)
    }
}

/// A power taper over `lo..=hi`: the coordinate is `u^(1/exponent)` for `u` the value's
/// fraction of the range, so `exponent` 3 gives a cubic taper (fine control near `lo`).
/// The sign is kept outside the range, so the mapping stays invertible everywhere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaperAxis {
    pub lo: f64,
    pub hi: f64,
    pub exponent: f64,
}

impl TaperAxis {
    /// A degenerate range becomes `lo..lo + 1`; an exponent that isn't positive becomes 1.
    pub fn new(lo: f64, hi: f64, exponent: f64) -> Self {
        let r = ValueRange::new(lo, hi, 1.0);
        Self {
            lo: r.lo,
            hi: r.hi,
            exponent: if exponent.is_finite() && exponent > 0.0 {
                exponent
            } else {
                1.0
            },
        }
    }
}

impl ValueAxis for TaperAxis {
    fn to_axis(&self, v: f64) -> f64 {
        let u = (v - self.lo) / (self.hi - self.lo);
        u.signum() * u.abs().powf(1.0 / self.exponent)
    }
    fn from_axis(&self, a: f64) -> f64 {
        self.lo + (self.hi - self.lo) * a.signum() * a.abs().powf(self.exponent)
    }
}

/// A vertical window in axis coordinates and the axis that maps values onto it.
#[derive(Clone)]
pub struct AxisMap {
    /// The window, in axis coordinates (values for a linear axis).
    pub range: ValueRange,
    /// `None` is linear.
    pub axis: Option<Rc<dyn ValueAxis>>,
}

impl std::fmt::Debug for AxisMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AxisMap")
            .field("range", &self.range)
            .field("linear", &self.axis.is_none())
            .finish()
    }
}

impl AxisMap {
    /// The window showing values `lo..=hi` over `height` pixels.
    pub fn new(axis: Option<Rc<dyn ValueAxis>>, lo: f64, hi: f64, height: f64) -> Self {
        let range = window(axis.as_deref(), lo, hi, height);
        Self { range, axis }
    }

    /// The axis coordinate of `v`.
    pub fn to_axis(&self, v: f64) -> f64 {
        match &self.axis {
            Some(a) => a.to_axis(v),
            None => v,
        }
    }

    /// The value at axis coordinate `a`.
    pub fn from_axis(&self, a: f64) -> f64 {
        match &self.axis {
            Some(axis) => axis.from_axis(a),
            None => a,
        }
    }

    /// Pixel y of value `v` (the window's top is 0).
    pub fn y(&self, v: f64) -> f64 {
        self.range.y(self.to_axis(v))
    }

    /// The value at pixel y.
    pub fn v(&self, y: f64) -> f64 {
        self.from_axis(self.range.v(y))
    }

    /// The values at the bottom and top edges.
    pub fn values(&self) -> (f64, f64) {
        (self.from_axis(self.range.lo), self.from_axis(self.range.hi))
    }

    /// Write the label for `v` into `out`.
    pub fn label(&self, v: f64, out: &mut String) {
        match &self.axis {
            Some(a) => a.label(v, out),
            None => compact_label(v, out),
        }
    }
}

/// The window, in axis coordinates, that shows values `lo..=hi` on `axis`.
pub fn window(axis: Option<&dyn ValueAxis>, lo: f64, hi: f64, height: f64) -> ValueRange {
    match axis {
        Some(a) => ValueRange::new(a.to_axis(lo), a.to_axis(hi), height),
        None => ValueRange::new(lo, hi, height),
    }
}

/// Grid line positions (axis coordinates) roughly every `min_px` pixels, into `out`
/// (cleared first): the same 1/2/5 ladder the linear gridlines use, so labels sit on lines.
pub fn value_ticks_into(range: &ValueRange, min_px: f64, out: &mut Vec<f64>) {
    let axis = Axis::new(range.lo, range.hi, range.height.max(1.));
    axis.ticks_into(axis.tick_step(min_px, TimeFormat::Seconds), out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trips(axis: &dyn ValueAxis, values: &[f64]) {
        for &v in values {
            let back = axis.from_axis(axis.to_axis(v));
            assert!((back - v).abs() <= 1e-9 * v.abs().max(1.0), "{v} -> {back}");
        }
    }

    #[test]
    fn built_in_axes_round_trip_and_increase() {
        round_trips(&LinearAxis, &[-3.0, 0.0, 7.5]);
        round_trips(&LogAxis::new(1e-3), &[0.01, 1.0, 440.0, 20_000.0]);
        round_trips(
            &TaperAxis::new(0.0, 10.0, 3.0),
            &[-2.0, 0.0, 0.5, 5.0, 10.0, 12.0],
        );
        for axis in [
            &LinearAxis as &dyn ValueAxis,
            &LogAxis::new(1e-3),
            &TaperAxis::new(0.0, 10.0, 3.0),
        ] {
            let a: Vec<f64> = [0.01, 0.1, 1.0, 5.0, 9.0]
                .iter()
                .map(|v| axis.to_axis(*v))
                .collect();
            assert!(a.windows(2).all(|w| w[0] < w[1]), "{a:?}");
        }
    }

    #[test]
    fn log_axis_clamps_at_its_floor_and_rejects_bad_floors() {
        let a = LogAxis::new(10.0);
        assert_eq!(a.to_axis(0.0), 1.0);
        assert_eq!(a.to_axis(-5.0), 1.0);
        let t = TaperAxis::new(5.0, 5.0, -1.0);
        assert_eq!((t.lo, t.hi, t.exponent), (5.0, 6.0, 1.0));
    }

    #[test]
    fn cubic_taper_gives_the_low_end_most_of_the_axis() {
        let map = AxisMap::new(
            Some(Rc::new(TaperAxis::new(0.0, 1000.0, 3.0))),
            0.0,
            1000.0,
            100.0,
        );
        // 125 ms is half way up a cubic 0..1000 ms axis.
        assert!((map.y(125.0) - 50.0).abs() < 1e-9);
        assert!((map.v(50.0) - 125.0).abs() < 1e-9);
        assert_eq!(map.values(), (0.0, 1000.0));
    }

    #[test]
    fn linear_map_matches_value_range() {
        let map = AxisMap::new(None, -1.0, 1.0, 200.0);
        let r = ValueRange::new(-1.0, 1.0, 200.0);
        for v in [-1.0, 0.0, 0.3, 1.0] {
            assert_eq!(map.y(v), r.y(v));
        }
    }

    #[test]
    fn value_ticks_follow_the_ladder() {
        let mut out = Vec::new();
        value_ticks_into(&ValueRange::new(0.0, 10.0, 100.0), 20.0, &mut out);
        assert_eq!(out, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    }

    #[test]
    fn compact_labels_drop_decimals_as_values_grow() {
        let mut s = String::new();
        for (v, want) in [
            (0.25, "0.25"),
            (2.5, "2.50"),
            (25.0, "25.0"),
            (250.0, "250"),
        ] {
            compact_label(v, &mut s);
            assert_eq!(s, want);
        }
    }
}
