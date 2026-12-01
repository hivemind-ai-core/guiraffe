//! Variable sizes along one axis, scroll positions and kinetic scrolling (#242).
//!
//! [`Extents`] is the prefix-sum windowing model behind every virtualised
//! container: item starts, the item at an offset, and the items a viewport
//! shows, all by binary search. It has three representations, picked by the
//! constructor: [`Extents::uniform`] (O(1) storage), [`Extents::sparse`] (a
//! base size plus a few overrides: O(overrides) storage, for 10M-row trees)
//! and [`Extents::new`] (one prefix entry per item).
//!
//! Positions (starts, offsets, totals) are `f64`: 1M rows of 36 px are 36M px,
//! past f32's exact-integer range, and an f32 offset would jitter. Sizes are
//! `f32` layout pixels.
//!
//! [`Scroll`] is one axis's clamped scroll position; [`Kinetic`] a fling that
//! decays.
//!
//! ```
//! use guiraffe_geometry::extent::{Extents, Scroll};
//!
//! let rows = Extents::new([20.0, 40.0, 20.0, 20.0]);
//! assert_eq!(rows.start(2), 60.0);
//! assert_eq!(rows.index_at(30.0), Some(1));
//! assert_eq!(rows.range_in(25.0, 40.0, 0), 1..3);
//!
//! let mut scroll = Scroll { offset: 0.0, viewport: 50.0, total: rows.total() };
//! assert!(scroll.by(100.0));
//! assert_eq!(scroll.offset, 50.0); // clamped to total - viewport
//! ```

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

fn next_version() -> u64 {
    NEXT_VERSION.fetch_add(1, Ordering::Relaxed)
}

fn clean(size: f32) -> f64 {
    if size.is_finite() && size > 0.0 {
        f64::from(size)
    } else {
        0.0
    }
}

/// One size that differs from a sparse extent's base.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Override {
    index: usize,
    size: f64,
    /// Sum of `size - base` over this and every earlier override.
    delta: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum Repr {
    Uniform {
        count: usize,
        size: f64,
    },
    Sparse {
        count: usize,
        base: f64,
        overrides: Vec<Override>,
    },
    /// `starts[i]` is item `i`'s start; the last entry is the total.
    Dense {
        starts: Vec<f64>,
    },
}

/// Variable sizes along one axis, as a prefix sum.
///
/// Every query is O(1) or a binary search; none allocates. [`Extents::version`]
/// changes whenever the sizes do (and differs between two `Extents` built
/// separately), so a container holding an `Rc<Extents>` can tell new sizes
/// from the ones it laid out.
///
/// Negative, NaN and infinite sizes count as 0. A zero-size item is never the
/// item at an offset and is never in a range unless a neighbour's overscan
/// takes it in.
#[derive(Clone, Debug, PartialEq)]
pub struct Extents {
    repr: Repr,
    version: u64,
}

impl Default for Extents {
    fn default() -> Self {
        Self::uniform(0, 0.0)
    }
}

impl Extents {
    /// One size per item.
    pub fn new(sizes: impl IntoIterator<Item = f32>) -> Self {
        let mut extents = Self {
            repr: Repr::Dense { starts: Vec::new() },
            version: 0,
        };
        extents.rebuild(sizes);
        extents
    }

    /// `count` items of `size` each, in O(1) storage.
    pub fn uniform(count: usize, size: f32) -> Self {
        Self {
            repr: Repr::Uniform {
                count,
                size: clean(size),
            },
            version: next_version(),
        }
    }

    /// `count` items of `base` size, except the `(index, size)` overrides
    /// (indices past `count` are ignored; a repeated index takes the last
    /// size). Storage and `set` are O(overrides).
    pub fn sparse(
        count: usize,
        base: f32,
        overrides: impl IntoIterator<Item = (usize, f32)>,
    ) -> Self {
        let base = clean(base);
        let mut list: Vec<Override> = overrides
            .into_iter()
            .filter(|&(i, _)| i < count)
            .map(|(index, size)| Override {
                index,
                size: clean(size),
                delta: 0.0,
            })
            .collect();
        // Stable sort keeps a repeated index in input order, so the last wins.
        list.sort_by_key(|o| o.index);
        let mut deduped: Vec<Override> = Vec::with_capacity(list.len());
        for o in list {
            match deduped.last_mut() {
                Some(last) if last.index == o.index => *last = o,
                _ => deduped.push(o),
            }
        }
        let mut extents = Self {
            repr: Repr::Sparse {
                count,
                base,
                overrides: deduped,
            },
            version: next_version(),
        };
        extents.fix_deltas(0);
        extents
    }

    /// Replaces the sizes with one per item, reusing this extent's storage.
    pub fn rebuild(&mut self, sizes: impl IntoIterator<Item = f32>) {
        let mut starts = match std::mem::replace(
            &mut self.repr,
            Repr::Uniform {
                count: 0,
                size: 0.0,
            },
        ) {
            Repr::Dense { starts } => starts,
            _ => Vec::new(),
        };
        starts.clear();
        starts.push(0.0);
        let mut at = 0.0;
        for size in sizes {
            at += clean(size);
            starts.push(at);
        }
        self.repr = Repr::Dense { starts };
        self.version = next_version();
    }

    /// Changes item `i`'s size (ignored past the end). Uniform extents become
    /// sparse; sparse ones update an override in O(overrides); dense ones fix
    /// the prefix in O(len - i).
    pub fn set(&mut self, i: usize, size: f32) {
        if i >= self.len() {
            return;
        }
        let size = clean(size);
        if let Repr::Uniform { count, size: base } = self.repr {
            self.repr = Repr::Sparse {
                count,
                base,
                overrides: Vec::new(),
            };
        }
        let mut fix = None;
        match &mut self.repr {
            Repr::Uniform { .. } => {}
            Repr::Sparse {
                base, overrides, ..
            } => {
                let base = *base;
                let at = overrides.partition_point(|o| o.index < i);
                let existing = overrides.get(at).is_some_and(|o| o.index == i);
                if existing && size == base {
                    overrides.remove(at);
                } else if let Some(o) = overrides.get_mut(at).filter(|o| o.index == i) {
                    o.size = size;
                } else if size != base {
                    overrides.insert(
                        at,
                        Override {
                            index: i,
                            size,
                            delta: 0.0,
                        },
                    );
                }
                fix = Some(at);
            }
            Repr::Dense { starts } => {
                let old = starts[i + 1] - starts[i];
                let diff = size - old;
                if diff != 0.0 {
                    for s in &mut starts[i + 1..] {
                        *s += diff;
                    }
                }
            }
        }
        if let Some(at) = fix {
            self.fix_deltas(at);
        }
        self.version = next_version();
    }

    fn fix_deltas(&mut self, from: usize) {
        if let Repr::Sparse {
            base, overrides, ..
        } = &mut self.repr
        {
            let mut delta = from
                .checked_sub(1)
                .and_then(|p| overrides.get(p))
                .map_or(0.0, |o| o.delta);
            for o in overrides.iter_mut().skip(from) {
                delta += o.size - *base;
                o.delta = delta;
            }
        }
    }

    /// The number of items.
    pub fn len(&self) -> usize {
        match &self.repr {
            Repr::Uniform { count, .. } | Repr::Sparse { count, .. } => *count,
            Repr::Dense { starts } => starts.len().saturating_sub(1),
        }
    }

    /// Whether there are no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Item `i`'s start; the total for `i >= len`.
    pub fn start(&self, i: usize) -> f64 {
        let i = i.min(self.len());
        match &self.repr {
            Repr::Uniform { size, .. } => i as f64 * size,
            Repr::Sparse {
                base, overrides, ..
            } => {
                let k = overrides.partition_point(|o| o.index < i);
                let delta = k.checked_sub(1).map_or(0.0, |p| overrides[p].delta);
                i as f64 * base + delta
            }
            Repr::Dense { starts } => starts.get(i).copied().unwrap_or_default(),
        }
    }

    /// Item `i`'s end (the next item's start).
    pub fn end(&self, i: usize) -> f64 {
        self.start(i.saturating_add(1))
    }

    /// Item `i`'s size; 0 past the end.
    pub fn size(&self, i: usize) -> f32 {
        if i >= self.len() {
            return 0.0;
        }
        (self.end(i) - self.start(i)) as f32
    }

    /// The sum of all sizes.
    pub fn total(&self) -> f64 {
        self.start(self.len())
    }

    /// The number of leading items with `pred(i)` true, for a predicate that
    /// is true then false. A binary search over indices.
    fn count_while(&self, pred: impl Fn(usize) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if pred(mid) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The items entirely before `offset` (ending at or before it).
    fn before(&self, offset: f64) -> usize {
        self.count_while(|i| self.end(i) <= offset)
    }

    /// The items starting before `offset`.
    fn starting_before(&self, offset: f64) -> usize {
        self.count_while(|i| self.start(i) < offset)
    }

    /// The item containing `offset`, if any.
    pub fn index_at(&self, offset: f64) -> Option<usize> {
        if !(offset >= 0.0 && offset < self.total()) {
            return None;
        }
        let i = self.before(offset);
        (i < self.len()).then_some(i)
    }

    /// Items overlapping `offset..offset + span`, widened by `overscan`
    /// items each side. A zero span is a point: the item containing `offset`.
    pub fn range_in(&self, offset: f64, span: f64, overscan: usize) -> Range<usize> {
        let n = self.len();
        if n == 0 || offset.is_nan() || span.is_nan() || span < 0.0 {
            return 0..0;
        }
        if span == 0.0 {
            return match self.index_at(offset) {
                Some(i) => i.saturating_sub(overscan)..i.saturating_add(overscan + 1).min(n),
                None => 0..0,
            };
        }
        let first = self.before(offset).min(n);
        let last = self.starting_before(offset + span).max(first);
        first.saturating_sub(overscan)..last.saturating_add(overscan).min(n)
    }

    /// The item whose far edge is within `grab` of `offset` (resize handles);
    /// the first such item when several end there.
    pub fn edge_at(&self, offset: f64, grab: f64) -> Option<usize> {
        let i = self.count_while(|i| self.end(i) < offset - grab);
        (i < self.len() && (self.end(i) - offset).abs() <= grab).then_some(i)
    }

    /// Changes whenever the sizes do; unique across separately built extents.
    pub fn version(&self) -> u64 {
        self.version
    }
}

/// A scroll position on one axis, clamped to `0..=total - viewport`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    /// The content position at the viewport's leading edge.
    pub offset: f64,
    /// The viewport's size.
    pub viewport: f64,
    /// The content's size.
    pub total: f64,
}

impl Scroll {
    /// The largest offset.
    pub fn max(&self) -> f64 {
        let max = self.total - self.viewport;
        if max.is_finite() { max.max(0.0) } else { 0.0 }
    }

    /// `offset` clamped into range (NaN becomes 0).
    pub fn clamp(&self, offset: f64) -> f64 {
        if offset.is_nan() {
            0.0
        } else {
            offset.clamp(0.0, self.max())
        }
    }

    /// Scrolls by `delta`. True when the offset moved.
    pub fn by(&mut self, delta: f64) -> bool {
        self.to(self.offset + delta)
    }

    /// Scrolls to `offset`, clamped. True when the offset moved.
    pub fn to(&mut self, offset: f64) -> bool {
        let next = self.clamp(offset);
        let moved = next != self.offset;
        self.offset = next;
        moved
    }

    /// The smallest scroll that shows `start..end`; its start when it is
    /// larger than the viewport. True when the offset moved.
    pub fn reveal(&mut self, start: f64, end: f64) -> bool {
        if start < self.offset || end - start > self.viewport {
            self.to(start)
        } else if end > self.offset + self.viewport {
            self.to(end - self.viewport)
        } else {
            false
        }
    }

    /// Sets the viewport and total sizes and re-clamps. True when anything
    /// changed.
    pub fn resize(&mut self, viewport: f64, total: f64) -> bool {
        let before = *self;
        self.viewport = viewport.max(0.0);
        self.total = total.max(0.0);
        self.offset = self.clamp(self.offset);
        before != *self
    }

    /// The thumb of a scrollbar or the window of an overview: its size and
    /// its start as fractions of the track, both in `0..=1`.
    pub fn thumb(&self) -> (f64, f64) {
        if self.total <= 0.0 || self.viewport >= self.total {
            return (1.0, 0.0);
        }
        let size = (self.viewport / self.total).clamp(0.0, 1.0);
        let start = (self.offset / self.total).clamp(0.0, 1.0 - size);
        (size, start)
    }

    /// The offset that puts the thumb's start at `fraction` of the track.
    pub fn offset_for_thumb(&self, fraction: f64) -> f64 {
        self.clamp(fraction * self.total)
    }

    /// The offset that centres the viewport on content position `at`.
    pub fn offset_centred_on(&self, at: f64) -> f64 {
        self.clamp(at - self.viewport / 2.0)
    }
}

/// How wheels and flings scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollPhysics {
    /// Pixels per wheel line (mice that report lines, not pixels).
    pub line: f64,
    /// The fraction of a fling's velocity left after one second (0..1).
    pub friction: f64,
    /// A fling stops below this speed, in pixels per second.
    pub min_velocity: f64,
}

impl Default for ScrollPhysics {
    fn default() -> Self {
        Self {
            line: 40.0,
            friction: 0.05,
            min_velocity: 10.0,
        }
    }
}

/// A fling's velocity on one axis, decaying by [`ScrollPhysics::friction`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kinetic {
    /// Pixels per second.
    pub velocity: f64,
}

impl Kinetic {
    /// Whether it is still moving.
    pub fn moving(&self) -> bool {
        self.velocity != 0.0
    }

    /// Advances `dt` seconds and returns the distance moved. Stops (velocity
    /// 0) once below `physics.min_velocity`.
    pub fn step(&mut self, dt: f64, physics: &ScrollPhysics) -> f64 {
        if !self.moving() || dt.is_nan() || dt <= 0.0 {
            return 0.0;
        }
        let friction = physics.friction.clamp(1e-6, 1.0);
        let decay = friction.powf(dt);
        // Integral of v * friction^t over 0..dt.
        let distance = if friction >= 1.0 {
            self.velocity * dt
        } else {
            self.velocity * (decay - 1.0) / friction.ln()
        };
        self.velocity *= decay;
        if self.velocity.abs() < physics.min_velocity {
            self.velocity = 0.0;
        }
        distance
    }

    /// The total distance a fling from here travels.
    pub fn distance(&self, physics: &ScrollPhysics) -> f64 {
        let friction = physics.friction.clamp(1e-6, 1.0 - 1e-9);
        -self.velocity / friction.ln()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(sizes: &[f32]) -> [Extents; 1] {
        [Extents::new(sizes.iter().copied())]
    }

    #[test]
    fn dense_starts_sizes_and_total() {
        let [e] = all(&[10.0, 20.0, 0.0, 30.0]);
        assert_eq!(e.len(), 4);
        assert_eq!(e.start(0), 0.0);
        assert_eq!(e.start(3), 30.0);
        assert_eq!(e.start(99), 60.0);
        assert_eq!(e.size(1), 20.0);
        assert_eq!(e.size(4), 0.0);
        assert_eq!(e.total(), 60.0);
    }

    #[test]
    fn index_at_skips_zero_sizes_and_is_none_outside() {
        let [e] = all(&[10.0, 20.0, 0.0, 30.0]);
        assert_eq!(e.index_at(0.0), Some(0));
        assert_eq!(e.index_at(9.99), Some(0));
        assert_eq!(e.index_at(10.0), Some(1));
        assert_eq!(e.index_at(30.0), Some(3));
        assert_eq!(e.index_at(-1.0), None);
        assert_eq!(e.index_at(60.0), None);
        assert_eq!(e.index_at(f64::NAN), None);
    }

    #[test]
    fn range_in_matches_the_old_row_layout() {
        let [e] = all(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(e.range_in(0.0, 10.0, 0), 0..1);
        assert_eq!(e.range_in(5.0, 10.0, 0), 0..2);
        assert_eq!(e.range_in(10.0, 20.0, 0), 1..2);
        assert_eq!(e.range_in(0.0, 1000.0, 0), 0..4);
        assert_eq!(e.range_in(1000.0, 10.0, 0), 4..4);
        assert_eq!(e.range_in(15.0, 10.0, 1), 0..3);
        assert_eq!(e.range_in(15.0, 0.0, 1), 0..3);
        assert_eq!(e.range_in(15.0, -1.0, 1), 0..0);
    }

    #[test]
    fn the_track_row_layout_cases_still_hold() {
        // Ported from `tracks_model::RowLayout`, which `Extents` replaced.
        let layout = Extents::new([40.0, 100.0, 25.0]);
        assert_eq!(
            (layout.start(1), layout.start(2), layout.total()),
            (40.0, 140.0, 165.0)
        );
        assert_eq!(layout.size(1), 100.0);
        assert_eq!(layout.index_at(39.9), Some(0));
        assert_eq!(layout.index_at(164.0), Some(2));
        assert_eq!(layout.index_at(165.0), None);
        assert_eq!(layout.range_in(50.0, 100.0, 0), 1..3);
        assert_eq!(layout.range_in(0.0, 40.0, 0), 0..1);
        assert_eq!(layout.range_in(200.0, 100.0, 0), 3..3);
        assert_eq!(layout.edge_at(141.0, 3.0), Some(1));
        assert_eq!(layout.edge_at(100.0, 3.0), None);
        assert_eq!(
            layout.edge_at(-2.0, 3.0),
            None,
            "the top edge is not an item's end"
        );
        let mut again = layout.clone();
        again.rebuild([10.0, 10.0, 10.0]);
        assert_eq!(again.index_at(25.0), Some(2));
    }

    #[test]
    fn edge_at_finds_the_far_edge() {
        let [e] = all(&[10.0, 20.0, 30.0]);
        assert_eq!(e.edge_at(10.0, 2.0), Some(0));
        assert_eq!(e.edge_at(31.0, 2.0), Some(1));
        assert_eq!(e.edge_at(20.0, 2.0), None);
        assert_eq!(e.edge_at(60.0, 2.0), Some(2));
    }

    #[test]
    fn uniform_and_sparse_agree_with_dense() {
        let count = 50;
        let mut sizes = vec![12.0f32; count];
        sizes[3] = 40.0;
        sizes[17] = 0.0;
        sizes[49] = 5.0;
        let dense = Extents::new(sizes.iter().copied());
        let sparse = Extents::sparse(count, 12.0, [(17, 0.0), (3, 40.0), (49, 5.0), (60, 1.0)]);
        let mut set = Extents::uniform(count, 12.0);
        set.set(49, 5.0);
        set.set(3, 40.0);
        set.set(17, 0.0);
        for e in [&sparse, &set] {
            assert_eq!(e.total(), dense.total());
            for i in 0..=count {
                assert_eq!(e.start(i), dense.start(i), "start {i}");
            }
            let mut y = -3.0;
            while y < dense.total() + 5.0 {
                assert_eq!(e.index_at(y), dense.index_at(y), "at {y}");
                assert_eq!(e.range_in(y, 33.0, 1), dense.range_in(y, 33.0, 1), "in {y}");
                assert_eq!(e.edge_at(y, 2.0), dense.edge_at(y, 2.0), "edge {y}");
                y += 1.5;
            }
        }
        let uniform = Extents::uniform(count, 12.0);
        let flat = Extents::new(std::iter::repeat_n(12.0, count));
        for y in [0.0, 11.9, 12.0, 300.0, 599.0, 600.0] {
            assert_eq!(uniform.index_at(y), flat.index_at(y));
            assert_eq!(uniform.range_in(y, 30.0, 2), flat.range_in(y, 30.0, 2));
        }
    }

    #[test]
    fn set_updates_dense_and_sparse_and_bumps_the_version() {
        let mut e = Extents::new([10.0, 10.0, 10.0]);
        let v = e.version();
        e.set(1, 30.0);
        assert_ne!(e.version(), v);
        assert_eq!(e.start(2), 40.0);
        assert_eq!(e.total(), 50.0);
        e.set(9, 1.0);
        assert_eq!(e.total(), 50.0);

        let mut s = Extents::sparse(4, 10.0, [(1, 30.0)]);
        s.set(1, 10.0); // back to base: the override goes
        assert_eq!(s.total(), 40.0);
        s.set(2, 20.0);
        assert_eq!(s.start(3), 40.0);
    }

    #[test]
    fn separately_built_extents_have_different_versions() {
        assert_ne!(Extents::new([1.0]).version(), Extents::new([1.0]).version());
        let mut e = Extents::new([1.0]);
        let v = e.version();
        e.rebuild([2.0, 3.0]);
        assert_ne!(e.version(), v);
        assert_eq!(e.total(), 5.0);
    }

    #[test]
    fn bad_sizes_count_as_zero() {
        let e = Extents::new([f32::NAN, -5.0, f32::INFINITY, 4.0]);
        assert_eq!(e.total(), 4.0);
        assert_eq!(e.index_at(1.0), Some(3));
    }

    #[test]
    fn ten_million_sparse_rows_stay_precise() {
        let e = Extents::sparse(10_000_000, 36.0, [(5_000_000, 72.0)]);
        assert_eq!(e.total(), 360_000_036.0);
        assert_eq!(e.index_at(360_000_000.0), Some(9_999_999));
        assert_eq!(e.range_in(180_000_000.0, 72.0, 0), 5_000_000..5_000_001);
    }

    #[test]
    fn scroll_clamps_reveals_and_reports_movement() {
        let mut s = Scroll {
            offset: 0.0,
            viewport: 100.0,
            total: 1000.0,
        };
        assert!(!s.by(-5.0));
        assert!(s.by(950.0));
        assert_eq!(s.offset, 900.0);
        assert!(s.to(f64::NAN));
        assert_eq!(s.offset, 0.0);
        assert!(s.reveal(150.0, 180.0));
        assert_eq!(s.offset, 80.0);
        assert!(!s.reveal(100.0, 120.0));
        assert!(s.reveal(10.0, 20.0));
        assert_eq!(s.offset, 10.0);
        assert!(s.reveal(300.0, 600.0)); // larger than the viewport: show its start
        assert_eq!(s.offset, 300.0);
        assert!(s.resize(100.0, 200.0));
        assert_eq!(s.offset, 100.0);
    }

    #[test]
    fn thumb_is_a_fraction_of_the_track() {
        let s = Scroll {
            offset: 250.0,
            viewport: 250.0,
            total: 1000.0,
        };
        assert_eq!(s.thumb(), (0.25, 0.25));
        assert_eq!(s.offset_for_thumb(0.5), 500.0);
        assert_eq!(s.offset_centred_on(1000.0), 750.0);
        assert_eq!(Scroll::default().thumb(), (1.0, 0.0));
    }

    #[test]
    fn kinetic_decays_to_rest_and_travels_its_distance() {
        let physics = ScrollPhysics::default();
        let mut k = Kinetic { velocity: 2000.0 };
        let expected = k.distance(&physics);
        let mut travelled = 0.0;
        for _ in 0..10_000 {
            travelled += k.step(1.0 / 120.0, &physics);
            if !k.moving() {
                break;
            }
        }
        assert!(!k.moving());
        assert!(
            (travelled - expected).abs() < expected * 0.02,
            "{travelled} vs {expected}"
        );
        assert_eq!(k.step(0.1, &physics), 0.0);
    }
}
