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

/// Samples per segment a [`SegmentCurve`] gets by default: fine enough that a smooth ease
/// reads as a curve across a full-width lane, coarse enough that hundreds of keys stay
/// cheap to rebuild.
pub const SEGMENT_SAMPLES: usize = 32;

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

    /// How many evenly spaced samples to draw the segment with (at least 1, which draws a
    /// straight line from `a` to the segment's end value). Defaults to [`SEGMENT_SAMPLES`].
    fn samples(&self, a: &Key, b: &Key) -> usize {
        let _ = (a, b);
        SEGMENT_SAMPLES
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

    /// Straight modes need one sample; curved ones [`SEGMENT_SAMPLES`].
    fn samples(&self, a: &Key, _: &Key) -> usize {
        match a.interp {
            Interp::Constant | Interp::Linear => 1,
            Interp::Bezier | Interp::EaseIn | Interp::EaseOut | Interp::EaseInOut => {
                SEGMENT_SAMPLES
            }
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

/// Write the polyline of `keys` (sorted by time) into `out` (cleared first), segments
/// sampled through `curve`, as `(t, y)` with `y = to_y(value)` (a value-axis coordinate,
/// say). The first and last values are held out to `hold.0` and `hold.1` (times; ignored
/// when inside the keys). Consecutive duplicate points are dropped, so a continuous curve
/// shares each key's point and a step draws as a vertical edge. Empty keys write nothing.
pub fn trace_into<S: SegmentCurve + ?Sized>(
    keys: &[Key],
    curve: &S,
    to_y: impl Fn(f64) -> f64,
    hold: (f64, f64),
    out: &mut Vec<(f64, f64)>,
) {
    out.clear();
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return;
    };
    let mut push = |t: f64, v: f64| {
        let p = (t, to_y(v));
        if p.0.is_finite() && p.1.is_finite() && out.last() != Some(&p) {
            out.push(p);
        }
    };
    if hold.0 < first.t {
        push(hold.0, first.v);
    }
    for pair in keys.windows(2) {
        let [a, b] = pair else { continue };
        let span = b.t - a.t;
        if span.is_nan() || span <= 0.0 {
            push(a.t, a.v);
            continue;
        }
        let n = curve.samples(a, b).max(1);
        for i in 0..n {
            let t = a.t + span * i as f64 / n as f64;
            push(t, finite_or(curve.value(a, b, t), a.v));
        }
        // The segment's own end (a step holds `a`'s value to `b.t`), then `b` starts the
        // next one.
        push(b.t, finite_or(curve.value(a, b, b.t), b.v));
    }
    push(last.t, last.v);
    if hold.1 > last.t {
        push(hold.1, last.v);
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
        trace_into(&keys(), &Broken, |v| v, (0.0, 4.0), &mut out);
        assert!(out.iter().all(|p| p.1.is_finite()));
    }

    #[test]
    fn the_trace_steps_holds_and_samples_through_the_evaluator() {
        let mut out = vec![(9.0, 9.0)];
        trace_into(&keys(), &Cubic, |v| v * 10.0, (-1.0, 5.0), &mut out);
        // Hold, a step at 1 (0 up to 40), a straight line, the eased segment, a hold.
        assert_eq!(
            &out[..4],
            &[(-1.0, 0.0), (0.0, 0.0), (1.0, 0.0), (1.0, 40.0)]
        );
        assert_eq!(out[4], (2.0, 80.0));
        let eased = &out[4..out.len() - 1];
        assert_eq!(eased.len(), SEGMENT_SAMPLES + 1, "samples plus the end key");
        for &(t, y) in eased {
            let expected = eval_with(&keys(), &Cubic, t) * 10.0;
            assert!((y - expected).abs() < 1e-9, "t={t}: {y} vs {expected}");
        }
        assert_eq!(out.last(), Some(&(5.0, 0.0)));
        // Holds inside the keys are ignored; empty keys write nothing.
        trace_into(&keys(), &BuiltinEase, |v| v, (1.0, 2.0), &mut out);
        assert_eq!(out.first(), Some(&(0.0, 0.0)));
        assert_eq!(out.last(), Some(&(4.0, 0.0)));
        trace_into(&[], &BuiltinEase, |v| v, (0.0, 1.0), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_single_key_is_a_held_line() {
        let mut out = Vec::new();
        let one = [Key::new(1.0, 3.0, Interp::EaseIn)];
        trace_into(&one, &BuiltinEase, |v| v, (0.0, 2.0), &mut out);
        assert_eq!(out, [(0.0, 3.0), (1.0, 3.0), (2.0, 3.0)]);
    }
}
