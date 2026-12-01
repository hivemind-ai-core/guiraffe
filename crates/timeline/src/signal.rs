//! Shared drawing helpers for the signal views ([`Scope`](crate::scope::Scope),
//! [`Spectrum`](crate::spectrum::Spectrum)). Their samples are
//! [`LiveRing`](guiraffe_core::live::LiveRing)s written from any one producer thread.

/// A one-value-per-column trace as vertical runs: column `c` spans from the previous column's
/// `y` to its own, so the trace has no gaps; a non-finite value breaks it. `emit(column, top,
/// height)` gets heights of at least one pixel.
pub(crate) fn line_runs(
    values: &[f32],
    y: impl Fn(f32) -> f32,
    mut emit: impl FnMut(usize, f32, f32),
) {
    let mut prev: Option<f32> = None;
    for (column, value) in values.iter().enumerate() {
        if !value.is_finite() {
            prev = None;
            continue;
        }
        let at = y(*value);
        let (top, bottom) = match prev {
            Some(p) => (p.min(at), p.max(at)),
            None => (at, at),
        };
        emit(column, top, (bottom - top).max(1.));
        prev = Some(at);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn line_runs_join_columns_and_break_at_gaps() {
        let mut runs = Vec::new();
        super::line_runs(
            &[0., 4., f32::NAN, 2., 2.],
            |v| v * 10.,
            |c, t, h| runs.push((c, t, h)),
        );
        assert_eq!(
            runs,
            [(0, 0., 1.), (1, 0., 40.), (3, 20., 1.), (4, 20., 1.)]
        );
    }
}
