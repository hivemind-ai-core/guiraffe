//! The 1-D interval index: per lane, items sorted by start in bounded chunks, each chunk
//! knowing its largest end. A point query binary-searches the chunks and walks back only as
//! far as the longest item in the lane could reach.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

use super::ItemKey;

/// The length a zero-length (or inverted) span is given, so it can still be hit.
pub const MIN_SPAN: f64 = 1e-9;

/// Items per chunk before it splits in two.
const CHUNK: usize = 256;

/// A half-open span `[start, end)` on the index's axis (seconds, ticks, beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

impl Span {
    /// A span; `end` at or before `start` becomes `start + MIN_SPAN`.
    pub fn new(start: f64, end: f64) -> Self {
        let end = if end > start { end } else { start + MIN_SPAN };
        Self { start, end }
    }

    fn valid(&self) -> bool {
        self.start.is_finite() && self.end.is_finite()
    }

    fn normalised(self) -> Self {
        Self::new(self.start, self.end)
    }

    pub fn contains(&self, at: f64) -> bool {
        self.start <= at && at < self.end
    }

    pub fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// Which end of an item a resize grabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug)]
struct Item<K> {
    span: Span,
    key: K,
    /// Set order: larger is newer, so drawn on top.
    seq: u64,
}

#[derive(Debug)]
struct Chunk<K> {
    items: Vec<Item<K>>,
    max_end: f64,
}

impl<K: Copy> Chunk<K> {
    fn first_start(&self) -> f64 {
        self.items.first().map_or(f64::INFINITY, |i| i.span.start)
    }

    fn last_start(&self) -> f64 {
        self.items
            .last()
            .map_or(f64::NEG_INFINITY, |i| i.span.start)
    }

    fn refresh(&mut self) {
        self.max_end = self
            .items
            .iter()
            .fold(f64::NEG_INFINITY, |m, i| m.max(i.span.end));
    }
}

#[derive(Debug)]
struct Lane<K> {
    chunks: Vec<Chunk<K>>,
    /// An upper bound on any item's length (never shrinks between rebuilds).
    max_len: f64,
}

impl<K: ItemKey> Lane<K> {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            max_len: 0.0,
        }
    }

    /// The chunk an item starting at `start` belongs in.
    fn chunk_for(&self, start: f64) -> usize {
        self.chunks
            .partition_point(|c| c.first_start() <= start)
            .saturating_sub(1)
    }

    fn insert(&mut self, item: Item<K>) {
        self.max_len = self.max_len.max(item.span.end - item.span.start);
        if self.chunks.is_empty() {
            self.chunks.push(Chunk {
                items: Vec::with_capacity(CHUNK),
                max_end: f64::NEG_INFINITY,
            });
        }
        let c = self.chunk_for(item.span.start);
        let Some(chunk) = self.chunks.get_mut(c) else {
            return;
        };
        let at = chunk
            .items
            .partition_point(|i| i.span.start <= item.span.start);
        chunk.items.insert(at, item);
        chunk.max_end = chunk.max_end.max(item.span.end);
        if chunk.items.len() > CHUNK * 2 {
            let mut tail = Vec::with_capacity(CHUNK * 2);
            tail.extend(chunk.items.drain(CHUNK..));
            chunk.refresh();
            let mut next = Chunk {
                items: tail,
                max_end: f64::NEG_INFINITY,
            };
            next.refresh();
            self.chunks.insert(c + 1, next);
        }
    }

    fn remove(&mut self, key: K, start: f64) -> bool {
        // Equal starts may straddle chunks: look from the first chunk that could hold `start`.
        let mut c = self
            .chunks
            .partition_point(|c| c.last_start() < start)
            .min(self.chunks.len());
        while let Some(chunk) = self.chunks.get_mut(c) {
            if chunk.first_start() > start {
                return false;
            }
            let from = chunk.items.partition_point(|i| i.span.start < start);
            let found = chunk.items[from..]
                .iter()
                .take_while(|i| i.span.start <= start)
                .position(|i| i.key == key);
            if let Some(p) = found {
                chunk.items.remove(from + p);
                chunk.refresh();
                if chunk.items.is_empty() && self.chunks.len() > 1 {
                    self.chunks.remove(c);
                }
                return true;
            }
            c += 1;
        }
        false
    }

    /// Chunk indices `lo..hi` that may hold items overlapping `[a, b)`.
    fn chunk_range(&self, a: f64, b: f64) -> Range<usize> {
        let reach = a - self.max_len;
        let lo = self
            .chunks
            .partition_point(|c| c.last_start() < reach)
            .min(self.chunks.len());
        let hi = self.chunks.partition_point(|c| c.first_start() < b);
        lo..hi.max(lo)
    }

    fn overlapping(&self, span: Span) -> impl Iterator<Item = &Item<K>> + '_ {
        let range = self.chunk_range(span.start, span.end);
        self.chunks
            .get(range)
            .unwrap_or(&[])
            .iter()
            .filter(move |c| c.max_end > span.start)
            .flat_map(move |c| {
                let hi = c.items.partition_point(|i| i.span.start < span.end);
                c.items[..hi]
                    .iter()
                    .filter(move |i| i.span.end > span.start)
            })
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    lane: u32,
    start: f64,
}

/// 1-D items with a span on one axis, bucketed by lane (a pitch row, a track, a channel).
/// Queries name the lanes they want. See the [module docs](super).
///
/// ```
/// use guiraffe_geometry::spatial::{Edge, IntervalIndex, Span};
///
/// let mut notes = IntervalIndex::new();
/// notes.set("c4", 60, Span::new(0.0, 1.0));
/// notes.set("e4", 64, Span::new(0.5, 2.0));
/// assert_eq!(notes.at(60, 0.25).collect::<Vec<_>>(), ["c4"]);
/// assert_eq!(notes.overlapping(60..65, Span::new(0.9, 1.1)).count(), 2);
/// assert_eq!(notes.edge_near(64, 1.98, 0.05), Some(("e4", Edge::End)));
/// ```
#[derive(Debug)]
pub struct IntervalIndex<K: ItemKey> {
    lanes: BTreeMap<u32, Lane<K>>,
    slots: HashMap<K, Slot>,
    seq: u64,
    version: u64,
}

impl<K: ItemKey> Default for IntervalIndex<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: ItemKey> IntervalIndex<K> {
    pub fn new() -> Self {
        Self {
            lanes: BTreeMap::new(),
            slots: HashMap::new(),
            seq: 0,
            version: 0,
        }
    }

    /// Room for `items` without rehashing.
    pub fn with_capacity(items: usize) -> Self {
        Self {
            slots: HashMap::with_capacity(items),
            ..Self::new()
        }
    }

    /// Insert or move one item (it becomes the topmost). A non-finite span is ignored.
    /// O(log n) plus a shift within one chunk.
    pub fn set(&mut self, key: K, lane: u32, span: Span) {
        if !span.valid() {
            return;
        }
        let span = span.normalised();
        if let Some(old) = self.slots.get(&key).copied()
            && let Some(l) = self.lanes.get_mut(&old.lane)
        {
            l.remove(key, old.start);
        }
        self.seq += 1;
        self.lanes
            .entry(lane)
            .or_insert_with(Lane::new)
            .insert(Item {
                span,
                key,
                seq: self.seq,
            });
        self.slots.insert(
            key,
            Slot {
                lane,
                start: span.start,
            },
        );
        self.version += 1;
    }

    /// Drop one item. Returns whether it was there.
    pub fn remove(&mut self, key: K) -> bool {
        let Some(old) = self.slots.remove(&key) else {
            return false;
        };
        if let Some(l) = self.lanes.get_mut(&old.lane) {
            l.remove(key, old.start);
        }
        self.version += 1;
        true
    }

    pub fn clear(&mut self) {
        self.lanes.clear();
        self.slots.clear();
        self.version += 1;
    }

    /// Replace everything, reusing the key map's storage. O(n log n). Later items are on top.
    pub fn rebuild(&mut self, items: impl IntoIterator<Item = (K, u32, Span)>) {
        self.lanes.clear();
        self.slots.clear();
        let mut staged: BTreeMap<u32, Vec<Item<K>>> = BTreeMap::new();
        for (key, lane, span) in items {
            if !span.valid() {
                continue;
            }
            let span = span.normalised();
            self.seq += 1;
            if let Some(old) = self.slots.insert(
                key,
                Slot {
                    lane,
                    start: span.start,
                },
            ) {
                // A repeated key: the later one wins.
                if let Some(v) = staged.get_mut(&old.lane) {
                    v.retain(|i| i.key != key);
                }
            }
            staged.entry(lane).or_default().push(Item {
                span,
                key,
                seq: self.seq,
            });
        }
        for (id, mut items) in staged {
            items.sort_by(|a, b| a.span.start.total_cmp(&b.span.start));
            let mut lane = Lane::new();
            lane.max_len = items
                .iter()
                .fold(0.0, |m, i| f64::max(m, i.span.end - i.span.start));
            for part in items.chunks(CHUNK) {
                let mut v = Vec::with_capacity(CHUNK * 2);
                v.extend_from_slice(part);
                let mut c = Chunk {
                    items: v,
                    max_end: f64::NEG_INFINITY,
                };
                c.refresh();
                lane.chunks.push(c);
            }
            self.lanes.insert(id, lane);
        }
        self.version += 1;
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Increments on every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The item's lane and span.
    pub fn get(&self, key: K) -> Option<(u32, Span)> {
        let slot = self.slots.get(&key)?;
        let lane = self.lanes.get(&slot.lane)?;
        lane.overlapping(Span::new(slot.start, slot.start))
            .find(|i| i.key == key)
            .map(|i| (slot.lane, i.span))
    }

    /// Items in `lane` covering `at` (`start <= at < end`), latest-starting first. No
    /// allocation. [`Self::topmost_at`] picks the one drawn on top.
    pub fn at(&self, lane: u32, at: f64) -> impl Iterator<Item = K> + '_ {
        let items = self.lanes.get(&lane).map(|l| {
            let hi = l.chunks.partition_point(|c| c.first_start() <= at);
            let reach = at - l.max_len;
            l.chunks[..hi]
                .iter()
                .rev()
                .take_while(move |c| c.last_start() >= reach)
                .filter(move |c| c.max_end > at)
                .flat_map(move |c| {
                    let n = c.items.partition_point(|i| i.span.start <= at);
                    // Earlier items end before `at`: stop at the longest item's reach.
                    c.items[..n]
                        .iter()
                        .rev()
                        .take_while(move |i| i.span.start >= reach)
                })
                .filter(move |i| i.span.end > at)
                .map(|i| i.key)
        });
        items.into_iter().flatten()
    }

    /// The topmost (most recently set) item in `lane` covering `at`.
    pub fn topmost_at(&self, lane: u32, at: f64) -> Option<K> {
        let l = self.lanes.get(&lane)?;
        l.overlapping(Span::new(at, at))
            .filter(|i| i.span.contains(at))
            .max_by_key(|i| i.seq)
            .map(|i| i.key)
    }

    /// Items in `lanes` overlapping `span`, lane by lane in start order. No allocation.
    pub fn overlapping(&self, lanes: Range<u32>, span: Span) -> impl Iterator<Item = K> + '_ {
        let span = if span.valid() {
            span.normalised()
        } else {
            Span {
                start: f64::INFINITY,
                end: f64::INFINITY,
            }
        };
        let lanes = if lanes.start < lanes.end { lanes } else { 0..0 };
        self.lanes
            .range(lanes)
            .flat_map(move |(_, l)| l.overlapping(span).map(|i| i.key))
    }

    /// Like [`Self::overlapping`], with each item's lane and span.
    pub fn overlapping_spans(
        &self,
        lanes: Range<u32>,
        span: Span,
    ) -> impl Iterator<Item = (K, u32, Span)> + '_ {
        let lanes = if lanes.start < lanes.end { lanes } else { 0..0 };
        let span = span.normalised();
        self.lanes
            .range(lanes)
            .flat_map(move |(id, l)| l.overlapping(span).map(move |i| (i.key, *id, i.span)))
    }

    /// The item edge (start or end) in `lane` nearest `at` within `slop`, for resize handles.
    /// Ties go to the topmost item; between its own edges, to the end.
    pub fn edge_near(&self, lane: u32, at: f64, slop: f64) -> Option<(K, Edge)> {
        let l = self.lanes.get(&lane)?;
        let slop = if slop.is_finite() { slop.max(0.0) } else { 0.0 };
        let mut best: Option<(K, Edge, f64, u64)> = None;
        for i in l.overlapping(Span::new(at - slop, at + slop + MIN_SPAN)) {
            for (edge, x) in [(Edge::End, i.span.end), (Edge::Start, i.span.start)] {
                let d = (x - at).abs();
                if d > slop {
                    continue;
                }
                let better = best
                    .as_ref()
                    .is_none_or(|b| d < b.2 || (d == b.2 && i.seq > b.3));
                if better {
                    best = Some((i.key, edge, d, i.seq));
                }
            }
        }
        best.map(|b| (b.0, b.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute(items: &[(u32, u32, Span)], lanes: Range<u32>, span: Span) -> Vec<u32> {
        let mut v: Vec<u32> = items
            .iter()
            .filter(|(_, l, s)| lanes.contains(l) && s.overlaps(&span))
            .map(|i| i.0)
            .collect();
        v.sort_unstable();
        v
    }

    fn sorted(it: impl Iterator<Item = u32>) -> Vec<u32> {
        let mut v: Vec<u32> = it.collect();
        v.sort_unstable();
        v
    }

    /// A deterministic scatter with long and zero-length items, many per lane (chunks split).
    fn scatter(n: u32) -> Vec<(u32, u32, Span)> {
        let mut seed = 0x2545_f491_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        (0..n)
            .map(|k| {
                let start = (next() % 100_000) as f64 / 10.0;
                let len = match k % 50 {
                    0 => 2_000.0,
                    1 => 0.0,
                    _ => (next() % 400) as f64 / 100.0,
                };
                (k, (next() % 4) as u32, Span::new(start, start + len))
            })
            .collect()
    }

    #[test]
    fn queries_match_a_linear_scan_through_inserts_moves_and_removes() {
        let mut items = scatter(5_000);
        let mut idx = IntervalIndex::new();
        for (k, l, s) in &items {
            idx.set(*k, *l, *s);
        }
        let check = |idx: &IntervalIndex<u32>, items: &[(u32, u32, Span)]| {
            assert_eq!(idx.len(), items.len());
            for q in [0.0, 1.5, 555.5, 4_999.9, 9_999.0, 10_500.0] {
                for lane in 0..4 {
                    let want = brute(items, lane..lane + 1, Span::new(q, q));
                    let want: Vec<u32> = want
                        .into_iter()
                        .filter(|k| items[*k as usize].2.contains(q))
                        .collect();
                    assert_eq!(sorted(idx.at(lane, q)), want, "at {q} lane {lane}");
                }
                let span = Span::new(q, q + 25.0);
                assert_eq!(
                    sorted(idx.overlapping(1..3, span)),
                    brute(items, 1..3, span)
                );
            }
        };
        // `brute` indexes items by key, so keep them in key order.
        check(&idx, &items);
        for k in (0..5_000).step_by(7) {
            let s = Span::new(f64::from(k), f64::from(k) + 3.0);
            idx.set(k, 2, s);
            items[k as usize] = (k, 2, s);
        }
        check(&idx, &items);
        for k in (0..5_000).step_by(11) {
            assert!(idx.remove(k));
            // A removed item can't be found: park it in an unused lane in the reference.
            items[k as usize] = (k, 99, Span::new(0.0, 0.0));
        }
        let live: Vec<_> = items.iter().filter(|i| i.1 != 99).copied().collect();
        assert_eq!(idx.len(), live.len());
        for q in [10.0, 777.7, 3_333.3] {
            let span = Span::new(q, q + 50.0);
            assert_eq!(
                sorted(idx.overlapping(0..4, span)),
                brute(&live, 0..4, span)
            );
        }
        assert!(!idx.remove(0));
    }

    #[test]
    fn rebuild_agrees_with_incremental_sets_and_later_duplicates_win() {
        let items = scatter(3_000);
        let mut a = IntervalIndex::new();
        for (k, l, s) in &items {
            a.set(*k, *l, *s);
        }
        let mut b = IntervalIndex::with_capacity(items.len());
        b.rebuild(
            items
                .iter()
                .copied()
                .chain([(5, 0, Span::new(-50.0, -40.0))]),
        );
        assert_eq!(b.get(5), Some((0, Span::new(-50.0, -40.0))));
        assert_eq!(b.len(), a.len());
        let span = Span::new(100.0, 400.0);
        let without = |v: Vec<u32>| v.into_iter().filter(|k| *k != 5).collect::<Vec<_>>();
        assert_eq!(
            without(sorted(a.overlapping(0..4, span))),
            without(sorted(b.overlapping(0..4, span)))
        );
    }

    #[test]
    fn topmost_is_the_latest_set_and_edges_pick_the_nearest() {
        let mut idx = IntervalIndex::new();
        idx.set('a', 0, Span::new(0.0, 10.0));
        idx.set('b', 0, Span::new(2.0, 4.0));
        assert_eq!(idx.topmost_at(0, 3.0), Some('b'));
        idx.set('a', 0, Span::new(0.0, 10.0));
        assert_eq!(
            idx.topmost_at(0, 3.0),
            Some('a'),
            "re-set brings it to the top"
        );
        assert_eq!(idx.at(0, 3.0).collect::<Vec<_>>(), ['b', 'a']);
        assert_eq!(idx.edge_near(0, 3.9, 0.2), Some(('b', Edge::End)));
        assert_eq!(idx.edge_near(0, 0.1, 0.2), Some(('a', Edge::Start)));
        assert_eq!(idx.edge_near(0, 6.0, 0.2), None);
        assert_eq!(idx.at(0, 10.0).count(), 0, "half-open");
        assert_eq!(idx.at(7, 1.0).count(), 0, "unknown lane");
        let v = idx.version();
        idx.set('z', 0, Span::new(f64::NAN, 1.0));
        assert_eq!(idx.version(), v, "bad spans are ignored");
        idx.set('z', 0, Span::new(5.0, 5.0));
        assert_eq!(idx.at(0, 5.0).next(), Some('z'), "zero length is still hit");
        assert_eq!(
            idx.overlapping(std::ops::Range { start: 3, end: 1 }, Span::new(0.0, 9.0))
                .count(),
            0
        );
    }
}
