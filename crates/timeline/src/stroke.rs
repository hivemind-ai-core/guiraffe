//! Freehand strokes for the draw and erase tools (#185), in pixel space. Pure.
//!
//! A draw stroke becomes keys in three steps: [`monotonic`] keeps the points that advance
//! in time (a value curve has one value per time), [`simplify`] removes the points within
//! a tolerance of the line through their neighbours (Ramer–Douglas–Peucker), and the view
//! maps what's left to snapped times and values. [`ramp`] is the Shift variant: a straight
//! line from the press to the release. [`crossed`] finds the keys an erase sweep passes
//! over.

/// The default draw tolerance in pixels: points closer than this to the simplified line
/// are dropped.
pub const DRAW_TOLERANCE: f64 = 2.0;

/// The points of a stroke that advance in x, in the stroke's overall direction (a stroke
/// drawn right to left is reversed), so each x has one point. The first point is kept.
pub fn monotonic(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Vec::new();
    };
    let forward = last.0 >= first.0;
    let ordered: Box<dyn Iterator<Item = &(f64, f64)>> = if forward {
        Box::new(points.iter())
    } else {
        Box::new(points.iter().rev())
    };
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for &(x, y) in ordered.filter(|(x, y)| x.is_finite() && y.is_finite()) {
        match out.last() {
            Some(&(px, _)) if x <= px => {}
            _ => out.push((x, y)),
        }
    }
    out
}

/// Ramer–Douglas–Peucker: the subset of `points` (in order, ends kept) such that every
/// dropped point is within `tolerance` of the polyline. Iterative, so a long stroke can't
/// overflow the stack.
pub fn simplify(points: &[(f64, f64)], tolerance: f64) -> Vec<(f64, f64)> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let tolerance = if tolerance.is_finite() {
        tolerance.max(0.0)
    } else {
        DRAW_TOLERANCE
    };
    let last = points.len() - 1;
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[last] = true;
    let mut spans = vec![(0, last)];
    while let Some((a, b)) = spans.pop() {
        let far = (a + 1..b)
            .map(|i| (i, distance_to_segment(points[i], points[a], points[b])))
            .max_by(|p, q| p.1.total_cmp(&q.1));
        if let Some((i, d)) = far
            && d > tolerance
        {
            keep[i] = true;
            spans.push((a, i));
            spans.push((i, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// A Shift-drawn ramp: the stroke's first and last points (one point if they coincide).
pub fn ramp(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    match (points.first(), points.last()) {
        (Some(a), Some(b)) if a != b => monotonic(&[*a, *b]),
        (Some(a), _) => vec![*a],
        _ => Vec::new(),
    }
}

/// Distance from `p` to the segment `a..b`.
pub fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let u = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - (a.0 + u * dx)).hypot(p.1 - (a.1 + u * dy))
}

/// Whether a sweep along `path` passes within `radius` of `p` (a single point is a dab).
pub fn crossed(path: &[(f64, f64)], p: (f64, f64), radius: f64) -> bool {
    match path {
        [] => false,
        [only] => (only.0 - p.0).hypot(only.1 - p.1) <= radius,
        _ => path
            .windows(2)
            .any(|w| distance_to_segment(p, w[0], w[1]) <= radius),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn simplify_drops_points_on_the_line_and_keeps_corners() {
        let line: Vec<_> = (0..=10).map(|i| (f64::from(i), f64::from(i))).collect();
        assert_eq!(simplify(&line, 0.5), [(0.0, 0.0), (10.0, 10.0)]);
        let corner = [
            (0.0, 0.0),
            (5.0, 0.1),
            (10.0, 0.0),
            (10.5, 6.0),
            (11.0, 10.0),
        ];
        assert_eq!(
            simplify(&corner, 0.5),
            [(0.0, 0.0), (10.0, 0.0), (11.0, 10.0)]
        );
        assert_eq!(
            simplify(&corner, 0.0).len(),
            corner.len(),
            "zero tolerance keeps all"
        );
        assert_eq!(simplify(&corner[..2], 9.0), corner[..2]);
    }

    #[test]
    fn simplify_handles_a_very_long_stroke() {
        let stroke: Vec<_> = (0..200_000)
            .map(|i| {
                let x = f64::from(i) * 0.01;
                (x, (x * 0.5).sin() * 40.0)
            })
            .collect();
        let out = simplify(&stroke, DRAW_TOLERANCE);
        assert!(out.len() > 2 && out.len() < 2_000, "{}", out.len());
    }

    #[test]
    fn monotonic_keeps_one_point_per_x_in_the_strokes_direction() {
        let back_and_forth = [(0.0, 0.0), (5.0, 1.0), (3.0, 2.0), (6.0, 3.0), (6.0, 9.0)];
        assert_eq!(
            monotonic(&back_and_forth),
            [(0.0, 0.0), (5.0, 1.0), (6.0, 3.0)]
        );
        let leftward = [(9.0, 0.0), (4.0, 1.0), (1.0, 2.0)];
        assert_eq!(monotonic(&leftward), [(1.0, 2.0), (4.0, 1.0), (9.0, 0.0)]);
        assert!(monotonic(&[]).is_empty());
        assert_eq!(monotonic(&[(f64::NAN, 0.0), (1.0, 1.0)]), [(1.0, 1.0)]);
    }

    #[test]
    fn ramp_is_the_ends_in_time_order() {
        assert_eq!(
            ramp(&[(9.0, 1.0), (5.0, 7.0), (2.0, 3.0)]),
            [(2.0, 3.0), (9.0, 1.0)]
        );
        assert_eq!(ramp(&[(1.0, 1.0)]), [(1.0, 1.0)]);
        assert!(ramp(&[]).is_empty());
    }

    #[test]
    fn crossed_tests_each_segment_of_the_sweep() {
        let sweep = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert!(crossed(&sweep, (5.0, 3.0), 3.0));
        assert!(crossed(&sweep, (13.0, 5.0), 3.0));
        assert!(!crossed(&sweep, (5.0, 5.0), 3.0));
        assert!(crossed(&[(1.0, 1.0)], (2.0, 1.0), 1.5), "a dab");
        assert!(!crossed(&[], (0.0, 0.0), 10.0));
    }

    proptest! {
        #[test]
        fn simplify_keeps_ends_order_and_tolerance(
            ys in prop::collection::vec(-50.0f64..50.0, 3..80),
            tolerance in 0.0f64..10.0,
        ) {
            let points: Vec<_> = ys.iter().enumerate().map(|(i, y)| (i as f64 * 3.0, *y)).collect();
            let out = simplify(&points, tolerance);
            prop_assert_eq!(out.first(), points.first());
            prop_assert_eq!(out.last(), points.last());
            prop_assert!(out.windows(2).all(|w| w[0].0 < w[1].0));
            // Every dropped point lies within the tolerance of the simplified polyline.
            for p in &points {
                let d = out
                    .windows(2)
                    .map(|w| distance_to_segment(*p, w[0], w[1]))
                    .fold(f64::INFINITY, f64::min);
                prop_assert!(d <= tolerance + 1e-9, "{:?} is {} away", p, d);
            }
        }
    }
}
