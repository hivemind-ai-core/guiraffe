//! How a curve evaluates between its keys, and the polyline a view draws from it.
//!
//! A host whose playback interpolates differently from GUIraffe's built-in maths (its own
//! ease equations, a tensioned spline) implements [`SegmentCurve`] and hands it to the
//! view ([`crate::CurveView::set_segment_curve`], or per channel on a
//! [`crate::DopeSheet`] lane through [`crate::CurveLane`]). The view draws, hit-tests and
//! previews drags through it, so what is shown is what plays.
//!
//! The evaluator is not called per pixel per frame: a view samples it into a polyline
//! ([`trace_into`]) when the curve, the evaluator or the value axis changes, and replays
//! that polyline while panning and zooming. Only hit tests call [`eval_with`] directly
//! (once per pointer press or hover).

use crate::curves::{Interp, Key, segment_value};

/// The spacing, in pixels, of a traced curve's samples: chords this short stay well under
/// half a pixel from any smooth curve.
pub const TRACE_SPACING_PX: f64 = 2.0;

/// The most samples one segment gets in one trace (a bound on a huge zoom-in's cost).
pub const MAX_SEGMENT_SAMPLES: usize = 8192;

/// A curve's segment evaluator: the value of the segment from key `a` to key `b` at a time
/// between them. Object safe (views hold an `Rc<dyn SegmentCurve>`) and also usable
/// generically ([`eval_with`], [`trace_into`]).
///
/// Implement it to draw keys with the host's own interpolation; fall back to
/// [`BuiltinEase`] for the modes the host does not override:
///
/// ```
/// use guiraffe_timeline::{BuiltinEase, Interp, Key, SegmentCurve};
///
/// /// Ease In as a cubic instead of the built-in power curve.
/// struct CubicEaseIn;
/// impl SegmentCurve for CubicEaseIn {
///     fn value(&self, a: &Key, b: &Key, t: f64) -> f64 {
///         if a.interp != Interp::EaseIn || b.t <= a.t {
///             return BuiltinEase.value(a, b, t);
///         }
///         let u = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
///         a.v + (b.v - a.v) * u * u * u
///     }
/// }
///
/// let (a, b) = (Key::new(0.0, 0.0, Interp::EaseIn), Key::new(1.0, 8.0, Interp::Linear));
/// assert_eq!(CubicEaseIn.value(&a, &b, 0.5), 1.0);
/// ```
pub trait SegmentCurve: 'static {
    /// The value at `t` (`a.t <= t <= b.t`) of the segment from `a` to `b`. `a.interp` is
    /// the segment's mode. The value at `b.t` may differ from `b.v` (a step).
    fn value(&self, a: &Key, b: &Key, t: f64) -> f64;

    /// The most samples the segment needs: 1 when it is straight (a line from `a` to its end
    /// value), otherwise unbounded, so a trace samples it every [`TRACE_SPACING_PX`] pixels
    /// at the current zoom. Override it to cap a curve that is cheap to draw coarsely.
    fn samples(&self, a: &Key, b: &Key) -> usize {
        let _ = (a, b);
        usize::MAX
    }
}

/// GUIraffe's own interpolation ([`segment_value`]): constant, linear, bezier and the
/// tensioned eases. What every view uses unless the host supplies a [`SegmentCurve`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuiltinEase;

impl SegmentCurve for BuiltinEase {
    fn value(&self, a: &Key, b: &Key, t: f64) -> f64 {
        segment_value(a, b, t)
    }

    /// Straight modes need one sample; curved ones as many as the zoom asks.
    fn samples(&self, a: &Key, _: &Key) -> usize {
        match a.interp {
            Interp::Constant | Interp::Linear => 1,
            Interp::Bezier | Interp::EaseIn | Interp::EaseOut | Interp::EaseInOut => usize::MAX,
        }
    }
}

/// The value at `t` of keys sorted by time, segments evaluated by `curve` (held before the
/// first and after the last key; 0 when empty). With [`BuiltinEase`] this is
/// [`crate::Curve::eval`].
pub fn eval_with<S: SegmentCurve + ?Sized>(keys: &[Key], curve: &S, t: f64) -> f64 {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return 0.0;
    };
    if t.is_nan() || t <= first.t {
        return first.v;
    }
    if t >= last.t {
        return last.v;
    }
    let i = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    match (keys.get(i), keys.get(i + 1)) {
        (Some(a), Some(b)) => finite_or(curve.value(a, b, t), a.v),
        _ => last.v,
    }
}

fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

/// What a trace covers: the times `t0..t1` (the visible range plus a margin) at
/// `px_per_t` pixels per time unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TraceWindow {
    pub t0: f64,
    pub t1: f64,
    pub px_per_t: f64,
}

impl TraceWindow {
    /// The window of a view showing `start..end` over `width` pixels, with one view span of
    /// margin each side (so panning by up to a view re-uses the trace).
    pub fn around(start: f64, end: f64, width: f64) -> Self {
        let span = (end - start).max(f64::EPSILON);
        Self {
            t0: start - span,
            t1: end + span,
            px_per_t: width.max(1.0) / span,
        }
    }

    /// Whether a trace made for `self` still serves a view of `other`: it covers the view
    /// and the zoom is within a factor of 1.5 (the chords stay short enough).
    pub fn serves(&self, other: &TraceWindow) -> bool {
        let ratio = other.px_per_t / self.px_per_t;
        self.t0 <= other.t0 + (other.t1 - other.t0) / 3.0
            && self.t1 >= other.t1 - (other.t1 - other.t0) / 3.0
            && (1.0 / 1.5..=1.5).contains(&ratio)
    }
}

/// Write the polyline of `keys` (sorted by time) within `window` into `out` (cleared
/// first), as `(t, y)` with `y = to_y(value)` (a value-axis coordinate, say). Curved
/// segments are sampled through `curve` every [`TRACE_SPACING_PX`] pixels of their visible
/// part (at most [`MAX_SEGMENT_SAMPLES`], or the curve's own
/// [`samples`](SegmentCurve::samples)); segments outside the window are skipped, so the
/// cost follows the window, not the zoom. The first and last values are held out to the
/// window's ends. Consecutive duplicate points are dropped, so a continuous curve shares each
/// key's point and a step draws as a vertical edge. Empty keys write nothing.
pub fn trace_into<S: SegmentCurve + ?Sized>(
    keys: &[Key],
    curve: &S,
    to_y: impl Fn(f64) -> f64,
    window: TraceWindow,
    out: &mut Vec<(f64, f64)>,
) {
    out.clear();
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return;
    };
    let TraceWindow { t0, t1, px_per_t } = window;
    if !(t0.is_finite() && t1.is_finite()) || t1 < t0 {
        return;
    }
    let mut push = |t: f64, v: f64| {
        let p = (t, to_y(v));
        if p.0.is_finite() && p.1.is_finite() && out.last() != Some(&p) {
            out.push(p);
        }
    };
    if t0 < first.t {
        push(t0, first.v);
        push(first.t.min(t1), first.v);
    }
    let start = keys.partition_point(|k| k.t <= t0).saturating_sub(1);
    for pair in keys.get(start..).unwrap_or(&[]).windows(2) {
        let [a, b] = pair else { continue };
        if a.t >= t1 {
            break;
        }
        let span = b.t - a.t;
        if span.is_nan() || span <= 0.0 || b.t <= t0 {
            continue;
        }
        let (lo, hi) = (a.t.max(t0), b.t.min(t1));
        let by_px = ((hi - lo) * px_per_t / TRACE_SPACING_PX).ceil();
        let by_px = if by_px.is_finite() {
            by_px.clamp(1.0, MAX_SEGMENT_SAMPLES as f64) as usize
        } else {
            1
        };
        let n = curve.samples(a, b).clamp(1, by_px);
        for i in 0..n {
            let t = lo + (hi - lo) * i as f64 / n as f64;
            push(t, finite_or(curve.value(a, b, t), a.v));
        }
        // The segment's own end (a step holds `a`'s value to `b.t`), then `b` starts the
        // next one.
        push(hi, finite_or(curve.value(a, b, hi), b.v));
    }
    if (t0..=t1).contains(&last.t) {
        push(last.t, last.v);
    }
    if t1 > last.t {
        push(last.t.max(t0), last.v);
        push(t1, last.v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Curve;

    fn keys() -> Vec<Key> {
        vec![
            Key::new(0.0, 0.0, Interp::Constant),
            Key::new(1.0, 4.0, Interp::Linear),
            Key::new(2.0, 8.0, Interp::EaseIn),
            Key::new(4.0, 0.0, Interp::Linear),
        ]
    }

    /// Ease In as `u³` (the built-in is `u²` at the default tension).
    struct Cubic;
    impl SegmentCurve for Cubic {
        fn value(&self, a: &Key, b: &Key, t: f64) -> f64 {
            if a.interp != Interp::EaseIn {
                return BuiltinEase.value(a, b, t);
            }
            let u = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
            a.v + (b.v - a.v) * u * u * u
        }
        fn samples(&self, a: &Key, b: &Key) -> usize {
            BuiltinEase.samples(a, b)
        }
    }

    #[test]
    fn the_builtin_evaluator_is_curve_eval() {
        let keys = keys();
        let mut curve = Curve::default();
        for k in &keys {
            curve.set(*k);
        }
        for i in -10..=50 {
            let t = f64::from(i) / 10.0;
            assert_eq!(eval_with(&keys, &BuiltinEase, t), curve.eval(t), "t={t}");
        }
        assert_eq!(eval_with(&[], &BuiltinEase, 1.0), 0.0);
        assert_eq!(eval_with(&keys, &BuiltinEase, f64::NAN), 0.0);
    }

    #[test]
    fn a_host_evaluator_replaces_only_what_it_overrides() {
        let keys = keys();
        // Halfway through the 8 -> 0 ease in over 2..4: built-in 8 - 8/4, cubic 8 - 8/8.
        assert_eq!(eval_with(&keys, &BuiltinEase, 3.0), 6.0);
        assert_eq!(eval_with(&keys, &Cubic, 3.0), 7.0);
        let dynamic: &dyn SegmentCurve = &Cubic;
        assert_eq!(eval_with(&keys, dynamic, 3.0), 7.0, "object safe");
        // Other segments are unchanged.
        assert_eq!(eval_with(&keys, &Cubic, 1.5), 6.0);
        assert_eq!(eval_with(&keys, &Cubic, 0.5), 0.0);
    }

    #[test]
    fn a_non_finite_host_value_falls_back_to_the_segment_start() {
        struct Broken;
        impl SegmentCurve for Broken {
            fn value(&self, _: &Key, _: &Key, _: f64) -> f64 {
                f64::NAN
            }
        }
        assert_eq!(eval_with(&keys(), &Broken, 1.5), 4.0);
        let mut out = Vec::new();
        trace_into(&keys(), &Broken, |v| v, window(0.0, 4.0, 10.0), &mut out);
        assert!(out.iter().all(|p| p.1.is_finite()));
    }

    fn window(t0: f64, t1: f64, px_per_t: f64) -> TraceWindow {
        TraceWindow { t0, t1, px_per_t }
    }

    #[test]
    fn the_trace_steps_holds_and_samples_through_the_evaluator() {
        let mut out = vec![(9.0, 9.0)];
        // 32 px per second: the 2 s ease gets 32 samples.
        trace_into(
            &keys(),
            &Cubic,
            |v| v * 10.0,
            window(-1.0, 5.0, 32.0),
            &mut out,
        );
        // Hold, a step at 1 (0 up to 40), a straight line, the eased segment, a hold.
        assert_eq!(
            &out[..4],
            &[(-1.0, 0.0), (0.0, 0.0), (1.0, 0.0), (1.0, 40.0)]
        );
        assert_eq!(out[4], (2.0, 80.0));
        let eased = &out[4..out.len() - 1];
        assert_eq!(eased.len(), 33, "samples plus the end key");
        for &(t, y) in eased {
            let expected = eval_with(&keys(), &Cubic, t) * 10.0;
            assert!((y - expected).abs() < 1e-9, "t={t}: {y} vs {expected}");
        }
        assert_eq!(out.last(), Some(&(5.0, 0.0)));
        trace_into(&[], &BuiltinEase, |v| v, window(0.0, 1.0, 1.0), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn only_the_window_is_traced_and_its_ends_are_on_the_curve() {
        let mut out = Vec::new();
        // Inside the ease (2..4 s) at 1000 px/s: 2.5..3.5 s is 1000 px, 500 samples.
        trace_into(&keys(), &Cubic, |v| v, window(2.5, 3.5, 1000.0), &mut out);
        assert_eq!(out.len(), 501);
        assert_eq!(out[0].0, 2.5);
        assert_eq!(out[500].0, 3.5);
        assert_eq!(out[0].1, eval_with(&keys(), &Cubic, 2.5));
        // Before every key: a hold at the first value.
        trace_into(&keys(), &Cubic, |v| v, window(-3.0, -1.0, 10.0), &mut out);
        assert_eq!(out, [(-3.0, 0.0), (-1.0, 0.0)]);
        // A huge zoom is capped per segment.
        trace_into(&keys(), &Cubic, |v| v, window(2.0, 4.0, 1e12), &mut out);
        assert!(out.len() <= MAX_SEGMENT_SAMPLES + 2);
    }

    #[test]
    fn chords_stay_within_half_a_pixel_at_high_zoom() {
        // 20 000 px per second and 2 000 px per value unit, on the eased segment.
        let (px_t, px_v) = (20_000.0, 2_000.0);
        let mut out = Vec::new();
        trace_into(&keys(), &Cubic, |v| v, window(2.9, 3.0, px_t), &mut out);
        let mut worst: f64 = 0.0;
        for pair in out.windows(2) {
            let [(ta, va), (tb, vb)] = [pair[0], pair[1]];
            for k in 1..8 {
                let u = f64::from(k) / 8.0;
                let t = ta + (tb - ta) * u;
                let chord = va + (vb - va) * u;
                worst = worst.max((chord - eval_with(&keys(), &Cubic, t)).abs() * px_v);
            }
        }
        assert!(out.len() > 100, "{}", out.len());
        assert!(worst < 0.5, "{worst} px");
    }

    #[test]
    fn a_window_serves_small_pans_and_zooms_only() {
        let w = TraceWindow::around(0.0, 1.0, 100.0);
        assert_eq!(w, window(-1.0, 2.0, 100.0));
        assert!(
            w.serves(&TraceWindow::around(0.5, 1.5, 100.0)),
            "pan by half a view"
        );
        assert!(
            !w.serves(&TraceWindow::around(1.5, 2.5, 100.0)),
            "pan past the margin"
        );
        assert!(
            w.serves(&TraceWindow::around(0.0, 0.8, 100.0)),
            "zoom in 1.25x"
        );
        assert!(
            !w.serves(&TraceWindow::around(0.0, 0.5, 100.0)),
            "zoom in 2x"
        );
        assert!(
            !w.serves(&TraceWindow::around(-1.0, 1.0, 100.0)),
            "zoom out 2x"
        );
    }

    #[test]
    fn a_single_key_is_a_held_line() {
        let mut out = Vec::new();
        let one = [Key::new(1.0, 3.0, Interp::EaseIn)];
        trace_into(&one, &BuiltinEase, |v| v, window(0.0, 2.0, 10.0), &mut out);
        assert_eq!(out, [(0.0, 3.0), (1.0, 3.0), (2.0, 3.0)]);
    }
}
