//! Framing: the time and value windows that show a set of keys or a time range. Pure, so
//! every view frames the same way.

/// Fraction of the framed span added on each side.
pub const FRAME_MARGIN: f64 = 0.05;

/// The span of `values` (`None` when empty or nothing is finite).
pub fn span(values: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    values
        .into_iter()
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((f64::min(lo, v), f64::max(hi, v))),
        })
}

/// The time window `(start, end)` that frames `lo..=hi`. An instant (one key, or keys at
/// one time) keeps the current span `current`, centred on it.
pub fn time_window(lo: f64, hi: f64, current: f64) -> Option<(f64, f64)> {
    if !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if hi - lo > f64::EPSILON * hi.abs().max(1.0) {
        return Some((lo, hi));
    }
    let half = if current.is_finite() && current > 0.0 {
        current / 2.0
    } else {
        0.5
    };
    Some((lo - half, lo + half))
}

/// The value window that frames `lo..=hi` with [`FRAME_MARGIN`] on each side. Equal values
/// get a window of `fallback` (the current window's height) centred on them.
pub fn value_window(lo: f64, hi: f64, fallback: f64) -> Option<(f64, f64)> {
    if !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let height = hi - lo;
    if height > f64::EPSILON * hi.abs().max(1.0) {
        let pad = height * FRAME_MARGIN;
        return Some((lo - pad, hi + pad));
    }
    let half = if fallback.is_finite() && fallback > 0.0 {
        fallback / 2.0
    } else {
        0.5
    };
    Some((lo - half, lo + half))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_skips_non_finite_values() {
        assert_eq!(span([2.0, f64::NAN, -1.0, 4.0]), Some((-1.0, 4.0)));
        assert_eq!(span([f64::INFINITY]), None);
        assert_eq!(span(std::iter::empty()), None);
    }

    #[test]
    fn an_instant_keeps_the_current_span_centred() {
        assert_eq!(time_window(1.0, 3.0, 10.0), Some((1.0, 3.0)));
        assert_eq!(time_window(3.0, 1.0, 10.0), Some((1.0, 3.0)), "swapped");
        assert_eq!(time_window(2.0, 2.0, 4.0), Some((0.0, 4.0)));
        assert_eq!(time_window(2.0, 2.0, f64::NAN), Some((1.5, 2.5)));
        assert_eq!(time_window(f64::NAN, 2.0, 4.0), None);
    }

    #[test]
    fn values_get_a_margin_and_equal_values_the_current_height() {
        let (lo, hi) = value_window(0.0, 10.0, 1.0).unwrap_or_default();
        assert!((lo + 0.5).abs() < 1e-12 && (hi - 10.5).abs() < 1e-12);
        assert_eq!(value_window(5.0, 5.0, 2.0), Some((4.0, 6.0)));
        assert_eq!(value_window(5.0, 5.0, 0.0), Some((4.5, 5.5)));
        assert_eq!(value_window(0.0, f64::INFINITY, 1.0), None);
    }
}
