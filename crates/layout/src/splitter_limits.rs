//! How a splitter's per-pane limits become the range each pane may take.
//!
//! This is the pure half of the per-pane limits: no window, no entity, only
//! numbers, so every rule here can be tested on its own. The splitter hands
//! the ranges to the resizable group, whose drag already keeps every pane
//! inside its own range, and whose flex layout shrinks the panes that are
//! not fixed down to their minimums before anything else gives way.
//!
//! The one thing flex cannot do on its own is decide that a fixed pane gives
//! up space once the others are at their minimums: a fixed pane does not
//! shrink. [`fixed_pane_cap`] is that decision: the fixed pane may be no
//! larger than what the container has left once every other pane is at its
//! minimum.

/// The range one pane may take, in pixels: `min..=max`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaneRange {
    /// The smallest the pane may become.
    pub min: f32,
    /// The largest the pane may become.
    pub max: f32,
}

/// A size that can be used as a limit: a number, not negative.
fn usable(size: f32) -> Option<f32> {
    (size.is_finite() && size >= 0.).then_some(size)
}

/// The range each of `panes` panes may take.
///
/// A pane's own minimum and maximum replace the splitter's shared ones; a
/// pane without one of its own takes the shared one. A limit that is not a
/// number, or is negative, is no limit at all. A maximum below the minimum is
/// raised to the minimum: the minimum wins, so the pane never becomes smaller
/// than the caller asked for.
pub(crate) fn pane_ranges(
    panes: usize,
    shared_min: f32,
    shared_max: Option<f32>,
    mins: &[Option<f32>],
    maxs: &[Option<f32>],
) -> Vec<PaneRange> {
    let shared_min = usable(shared_min).unwrap_or(0.);
    let shared_max = shared_max.and_then(usable).unwrap_or(f32::MAX);
    (0..panes)
        .map(|index| {
            let min = mins
                .get(index)
                .copied()
                .flatten()
                .and_then(usable)
                .unwrap_or(shared_min);
            let max = maxs
                .get(index)
                .copied()
                .flatten()
                .and_then(usable)
                .unwrap_or(shared_max);
            PaneRange {
                min,
                max: max.max(min),
            }
        })
        .collect()
}

/// The largest the fixed pane at `fixed` may be in a container of
/// `container` pixels.
///
/// The fixed pane keeps its size while there is room; when there is not, the
/// other panes shrink to their minimums first, and only then does the fixed
/// pane give up space, never below its own minimum. The answer is `None` when
/// there is nothing to cap: no container measured yet, or no such pane.
pub(crate) fn fixed_pane_cap(container: f32, ranges: &[PaneRange], fixed: usize) -> Option<f32> {
    if !container.is_finite() || container <= 0. {
        return None;
    }
    let own = ranges.get(fixed)?;
    let others: f32 = ranges
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != fixed)
        .map(|(_, range)| range.min)
        .sum();
    Some((container - others).clamp(own.min, own.max))
}

/// The ranges the splitter hands to its panes: [`pane_ranges`], with the
/// fixed pane capped by [`fixed_pane_cap`].
pub(crate) fn layout_ranges(
    container: f32,
    ranges: Vec<PaneRange>,
    fixed: Option<usize>,
) -> Vec<PaneRange> {
    let mut ranges = ranges;
    let cap = fixed.and_then(|fixed| Some((fixed, fixed_pane_cap(container, &ranges, fixed)?)));
    if let Some((fixed, cap)) = cap
        && let Some(range) = ranges.get_mut(fixed)
    {
        range.max = cap;
    }
    ranges
}

/// The sizes the panes end up at, as the flex layout lays them out.
///
/// This is a model of the group's layout, kept next to the rules so the
/// rules can be checked against the outcome: the fixed pane takes its size
/// inside its range; the others share what is left in proportion to their
/// sizes, each kept inside its own range. Space that runs out is taken from
/// the panes that are above their minimums; when every pane is at its
/// minimum the panes overflow.
#[cfg(test)]
pub(crate) fn distribute(
    container: f32,
    sizes: &[f32],
    ranges: &[PaneRange],
    fixed: Option<usize>,
) -> Vec<f32> {
    let clamp = |size: f32, range: &PaneRange| size.clamp(range.min, range.max);
    let mut out: Vec<f32> = sizes
        .iter()
        .zip(ranges)
        .map(|(size, range)| clamp(*size, range))
        .collect();
    let fixed_size = fixed
        .and_then(|fixed| out.get(fixed).copied())
        .unwrap_or(0.);
    let available = container - fixed_size;
    // Water-filling: scale the free panes to the space they share; a pane
    // that hits a limit keeps it and drops out of the next round.
    let mut free: Vec<usize> = (0..out.len()).filter(|i| Some(*i) != fixed).collect();
    let mut space = available;
    for _ in 0..=out.len() {
        let total: f32 = free.iter().map(|i| sizes[*i].max(0.)).sum();
        // As CSS flex does: clamp every share, and freeze only the panes
        // clamped in the direction the clamping moved the total.
        let mut violation = 0.;
        let mut moved = Vec::new();
        for &i in &free {
            let share = if total > 0. {
                space * sizes[i].max(0.) / total
            } else {
                space / free.len() as f32
            };
            out[i] = clamp(share, &ranges[i]);
            violation += out[i] - share;
            moved.push((i, out[i] - share));
        }
        let settled: Vec<usize> = moved
            .into_iter()
            .filter(|(_, by)| (violation > 0. && *by > 0.) || (violation < 0. && *by < 0.))
            .map(|(i, _)| i)
            .collect();
        if settled.is_empty() {
            break;
        }
        space -= settled.iter().map(|i| out[*i]).sum::<f32>();
        free.retain(|i| !settled.contains(i));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{PaneRange, distribute, fixed_pane_cap, layout_ranges, pane_ranges};

    fn range(min: f32, max: f32) -> PaneRange {
        PaneRange { min, max }
    }

    /// A small deterministic generator, so a failing case can be replayed.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as f32) / ((1u64 << 31) as f32)
        }
        fn upto(&mut self, max: f32) -> f32 {
            (self.next() * max).round()
        }
    }

    #[test]
    fn without_limits_of_their_own_every_pane_takes_the_shared_range() {
        assert_eq!(
            pane_ranges(3, 72., None, &[], &[]),
            vec![range(72., f32::MAX); 3]
        );
        assert_eq!(
            pane_ranges(2, 40., Some(300.), &[], &[]),
            vec![range(40., 300.); 2]
        );
    }

    #[test]
    fn a_pane_of_its_own_replaces_the_shared_limit() {
        let ranges = pane_ranges(
            3,
            72.,
            Some(500.),
            &[None, Some(200.)],
            &[Some(150.), None, Some(90.)],
        );
        assert_eq!(
            ranges,
            vec![range(72., 150.), range(200., 500.), range(72., 90.)]
        );
    }

    #[test]
    fn a_maximum_below_the_minimum_is_raised_to_it() {
        let ranges = pane_ranges(1, 72., None, &[Some(200.)], &[Some(100.)]);
        assert_eq!(ranges, vec![range(200., 200.)]);
    }

    #[test]
    fn a_limit_that_is_not_a_size_is_ignored() {
        let ranges = pane_ranges(
            2,
            72.,
            None,
            &[Some(f32::NAN), Some(-5.)],
            &[Some(f32::INFINITY), None],
        );
        assert_eq!(ranges, vec![range(72., f32::MAX); 2]);
    }

    #[test]
    fn a_fixed_pane_keeps_its_range_while_there_is_room() {
        let ranges = [range(100., 400.), range(72., f32::MAX)];
        assert_eq!(fixed_pane_cap(1000., &ranges, 0), Some(400.));
    }

    #[test]
    fn a_fixed_pane_gives_up_space_only_once_the_others_are_at_their_minimum() {
        // The Mixer (fixed, 300 high) under a rack that needs 250.
        let ranges = [range(250., f32::MAX), range(72., f32::MAX)];
        assert_eq!(fixed_pane_cap(400., &ranges, 1), Some(150.));
        let sizes = distribute(
            400.,
            &[300., 300.],
            &layout_ranges(400., ranges.to_vec(), Some(1)),
            Some(1),
        );
        assert_eq!(sizes, vec![250., 150.]);
    }

    #[test]
    fn mins_that_sum_past_the_space_leave_every_pane_at_its_minimum() {
        let ranges = [
            range(200., f32::MAX),
            range(100., f32::MAX),
            range(150., f32::MAX),
        ];
        assert_eq!(fixed_pane_cap(300., &ranges, 1), Some(100.));
        let capped = layout_ranges(300., ranges.to_vec(), Some(1));
        let sizes = distribute(300., &[300., 300., 300.], &capped, Some(1));
        assert_eq!(
            sizes,
            vec![200., 100., 150.],
            "the panes overflow at their minimums"
        );
    }

    #[test]
    fn nothing_is_capped_before_the_container_is_measured() {
        let ranges = [range(72., f32::MAX), range(72., f32::MAX)];
        assert_eq!(fixed_pane_cap(0., &ranges, 0), None);
        assert_eq!(fixed_pane_cap(f32::NAN, &ranges, 0), None);
        assert_eq!(fixed_pane_cap(500., &ranges, 5), None);
        assert_eq!(layout_ranges(0., ranges.to_vec(), Some(0)), ranges.to_vec());
    }

    #[test]
    fn without_a_fixed_pane_the_ranges_are_unchanged() {
        let ranges = vec![range(72., 300.), range(100., f32::MAX)];
        assert_eq!(layout_ranges(50., ranges.clone(), None), ranges);
    }

    #[test]
    fn the_layout_keeps_every_pane_in_range_and_fills_the_container() {
        let mut rng = Lcg(0x5eed);
        for case in 0..2000 {
            let panes = 2 + (rng.upto(3.) as usize);
            let mins: Vec<Option<f32>> = (0..panes)
                .map(|_| (rng.next() < 0.6).then(|| rng.upto(200.)))
                .collect();
            let maxs: Vec<Option<f32>> = (0..panes)
                .map(|_| (rng.next() < 0.4).then(|| rng.upto(600.)))
                .collect();
            let fixed = (rng.next() < 0.6).then(|| rng.upto(panes as f32 - 1.) as usize);
            let container = rng.upto(1200.);
            let sizes: Vec<f32> = (0..panes).map(|_| 1. + rng.upto(500.)).collect();

            let ranges = pane_ranges(panes, 72., None, &mins, &maxs);
            let capped = layout_ranges(container, ranges.clone(), fixed);
            let out = distribute(container, &sizes, &capped, fixed);

            let mins_sum: f32 = ranges.iter().map(|r| r.min).sum();
            for (index, (size, range)) in out.iter().zip(&ranges).enumerate() {
                assert!(
                    *size >= range.min - 0.01 && *size <= range.max + 0.01,
                    "case {case}: pane {index} at {size} is outside {range:?}"
                );
            }
            let total: f32 = out.iter().sum();
            let maxs_sum: f32 = ranges.iter().map(|r| r.max.min(1e7)).sum();
            if mins_sum <= container && container <= maxs_sum && fixed.is_none() {
                assert!(
                    (total - container).abs() < 0.5,
                    "case {case}: {out:?} does not fill {container}: {ranges:?} {sizes:?}"
                );
            }
            if let Some(fixed) = fixed.filter(|_| container > 0.) {
                // Overflow only when every pane is at its minimum.
                if total > container + 0.5 {
                    for (index, (size, range)) in out.iter().zip(&ranges).enumerate() {
                        assert!(
                            (size - range.min).abs() < 0.01,
                            "case {case}: {out:?} overflows {container} while pane {index} \
                             is above its minimum (fixed {fixed})"
                        );
                    }
                }
                // The fixed pane only shrinks below its own size when the
                // others are at their minimums.
                let wanted = sizes[fixed].clamp(ranges[fixed].min, ranges[fixed].max);
                if out[fixed] < wanted - 0.01 {
                    for (index, (size, range)) in out.iter().zip(&ranges).enumerate() {
                        if index != fixed {
                            assert!(
                                (size - range.min).abs() < 0.01,
                                "case {case}: fixed pane shrank while pane {index} has room"
                            );
                        }
                    }
                }
            }
        }
    }
}
