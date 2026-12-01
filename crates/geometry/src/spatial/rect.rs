//! The 2-D rect index: a uniform grid of buckets over world space. An item is listed in every
//! cell its rect touches; a rect touching more than [`MAX_CELLS`] cells goes on a short
//! "oversize" list every query also checks. Queries visit only the cells under them and report
//! each item once (in the cell holding the corner where it first meets the query).

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

use super::ItemKey;
use crate::{WorldPoint, WorldRect};

/// Cells one item may occupy before it is kept on the oversize list instead.
const MAX_CELLS: i64 = 64;

#[derive(Clone, Copy, Debug)]
struct Entry {
    rect: WorldRect,
    z: i32,
    seq: u64,
    oversize: bool,
}

type Cell = (i32, i32);

/// A cheap multiplicative hasher (FxHash-style) for cell coordinates and item keys: the
/// index is not exposed to untrusted keys, and SipHash dominated query time.
#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.add(u64::from(*b));
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }
    fn write_i32(&mut self, n: i32) {
        self.add(u64::from(n as u32));
    }
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

impl FastHasher {
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type Fast = BuildHasherDefault<FastHasher>;

/// 2-D items with a bounding rect (zones in a key x velocity map, nodes, rack cards, handles).
/// `cell` is in world units and is the only tuning knob: choose it so a cell holds tens of
/// items. See the [module docs](super).
///
/// ```
/// use guiraffe_geometry::{WorldPoint, WorldRect, spatial::RectIndex};
///
/// let mut zones = RectIndex::new((16.0, 16.0));
/// zones.set(1, WorldRect::new(WorldPoint::new(0.0, 0.0), (60.0, 127.0)));
/// zones.set(2, WorldRect::new(WorldPoint::new(48.0, 64.0), (24.0, 63.0)));
/// assert_eq!(zones.topmost(WorldPoint::new(50.0, 70.0)), Some(2));
/// assert_eq!(zones.intersecting(WorldRect::new(WorldPoint::new(0.0, 0.0), (10.0, 10.0))).count(), 1);
/// ```
#[derive(Debug)]
pub struct RectIndex<K: ItemKey> {
    cell: (f64, f64),
    /// Each cell's items with a copy of their entry, so a query reads one map.
    grid: HashMap<Cell, Vec<(K, Entry)>, Fast>,
    items: HashMap<K, Entry, Fast>,
    oversize: Vec<K>,
    seq: u64,
    version: u64,
    /// The occupied cells' bounds (grows until a rebuild or clear).
    extent: Option<(Cell, Cell)>,
}

fn usable(c: f64) -> f64 {
    if c.is_finite() && c > f64::EPSILON {
        c
    } else {
        1.0
    }
}

fn valid(r: &WorldRect) -> bool {
    r.origin.x.is_finite() && r.origin.y.is_finite() && r.size.0.is_finite() && r.size.1.is_finite()
}

fn normalised(r: WorldRect) -> WorldRect {
    WorldRect::from_corners(r.origin, r.max())
}

fn contains(r: &WorldRect, p: WorldPoint) -> bool {
    let m = r.max();
    r.origin.x <= p.x && p.x <= m.x && r.origin.y <= p.y && p.y <= m.y
}

fn intersects(a: &WorldRect, b: &WorldRect) -> bool {
    let (am, bm) = (a.max(), b.max());
    a.origin.x <= bm.x && b.origin.x <= am.x && a.origin.y <= bm.y && b.origin.y <= am.y
}

fn inside(inner: &WorldRect, outer: &WorldRect) -> bool {
    let (im, om) = (inner.max(), outer.max());
    outer.origin.x <= inner.origin.x
        && outer.origin.y <= inner.origin.y
        && im.x <= om.x
        && im.y <= om.y
}

/// Distance from `p` to the nearest point of `r` (0 inside).
pub(crate) fn distance(r: &WorldRect, p: WorldPoint) -> f64 {
    let m = r.max();
    let dx = (r.origin.x - p.x).max(p.x - m.x).max(0.0);
    let dy = (r.origin.y - p.y).max(p.y - m.y).max(0.0);
    dx.hypot(dy)
}

impl<K: ItemKey> RectIndex<K> {
    /// An empty index with `cell`-sized buckets (world units; a bad size becomes 1).
    pub fn new(cell: (f64, f64)) -> Self {
        Self {
            cell: (usable(cell.0), usable(cell.1)),
            grid: HashMap::default(),
            items: HashMap::default(),
            oversize: Vec::new(),
            seq: 0,
            version: 0,
            extent: None,
        }
    }

    fn cell_of(&self, p: WorldPoint) -> Cell {
        let c = |v: f64, s: f64| {
            (v / s)
                .floor()
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        };
        (c(p.x, self.cell.0), c(p.y, self.cell.1))
    }

    fn cells_of(&self, r: &WorldRect) -> (Cell, Cell) {
        (self.cell_of(r.origin), self.cell_of(r.max()))
    }

    fn cell_count((a, b): (Cell, Cell)) -> i64 {
        (i64::from(b.0) - i64::from(a.0) + 1) * (i64::from(b.1) - i64::from(a.1) + 1)
    }

    fn unlink(&mut self, key: K, e: Entry) {
        if e.oversize {
            self.oversize.retain(|k| *k != key);
            return;
        }
        let (a, b) = self.cells_of(&e.rect);
        for cx in a.0..=b.0 {
            for cy in a.1..=b.1 {
                if let Some(v) = self.grid.get_mut(&(cx, cy))
                    && let Some(p) = v.iter().position(|(k, _)| *k == key)
                {
                    v.swap_remove(p);
                }
            }
        }
    }

    /// List `key` under `e`'s cells (or as oversize) and record it.
    fn link(&mut self, key: K, mut e: Entry) {
        let span = self.cells_of(&e.rect);
        e.oversize = Self::cell_count(span) > MAX_CELLS;
        self.items.insert(key, e);
        if e.oversize {
            self.oversize.push(key);
            return;
        }
        let (a, b) = span;
        for cx in a.0..=b.0 {
            for cy in a.1..=b.1 {
                self.grid.entry((cx, cy)).or_default().push((key, e));
            }
        }
        self.extent = Some(match self.extent {
            None => (a, b),
            Some((lo, hi)) => (
                (lo.0.min(a.0), lo.1.min(a.1)),
                (hi.0.max(b.0), hi.1.max(b.1)),
            ),
        });
    }

    /// Insert or move one item (it becomes the topmost at its z). A non-finite rect is ignored.
    /// O(cells touched); moving an item allocates nothing once its cells exist.
    pub fn set(&mut self, key: K, rect: WorldRect) {
        if !valid(&rect) {
            return;
        }
        let rect = normalised(rect);
        let z = match self.items.get(&key).copied() {
            Some(old) => {
                self.unlink(key, old);
                old.z
            }
            None => 0,
        };
        self.seq += 1;
        self.link(
            key,
            Entry {
                rect,
                z,
                seq: self.seq,
                oversize: false,
            },
        );
        self.version += 1;
    }

    /// Drop one item. Returns whether it was there.
    pub fn remove(&mut self, key: K) -> bool {
        let Some(old) = self.items.remove(&key) else {
            return false;
        };
        self.unlink(key, old);
        self.version += 1;
        true
    }

    pub fn clear(&mut self) {
        self.grid.clear();
        self.items.clear();
        self.oversize.clear();
        self.extent = None;
        self.version += 1;
    }

    /// Replace everything. Later items are on top; z orders are reset.
    pub fn rebuild(&mut self, items: impl IntoIterator<Item = (K, WorldRect)>) {
        for v in self.grid.values_mut() {
            v.clear();
        }
        self.items.clear();
        self.oversize.clear();
        self.extent = None;
        for (k, r) in items {
            if let Some(old) = self.items.get(&k).copied() {
                self.unlink(k, old);
            }
            if !valid(&r) {
                continue;
            }
            self.seq += 1;
            self.link(
                k,
                Entry {
                    rect: normalised(r),
                    z: 0,
                    seq: self.seq,
                    oversize: false,
                },
            );
        }
        self.version += 1;
    }

    /// Stack order: higher z is above, then the most recently set.
    pub fn set_z(&mut self, key: K, z: i32) {
        if let Some(e) = self.items.get(&key).copied()
            && e.z != z
        {
            // Relink so every cell's copy carries the new z (same cells: no allocation).
            self.unlink(key, e);
            self.link(key, Entry { z, ..e });
            self.version += 1;
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Increments on every change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Every item and its rect, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (K, WorldRect)> + '_ {
        self.items.iter().map(|(k, e)| (*k, e.rect))
    }

    pub fn get(&self, key: K) -> Option<WorldRect> {
        self.items.get(&key).map(|e| e.rect)
    }

    fn cell_items(&self, c: Cell) -> impl Iterator<Item = (K, &Entry)> + '_ {
        self.grid
            .get(&c)
            .into_iter()
            .flatten()
            .map(|(k, e)| (*k, e))
    }

    fn oversize_items(&self) -> impl Iterator<Item = (K, &Entry)> + '_ {
        self.oversize
            .iter()
            .filter_map(|k| self.items.get(k).map(|e| (*k, e)))
    }

    /// Items containing `p` (edges included), in no particular order. No allocation.
    /// [`Self::topmost`] picks the one on top.
    pub fn at(&self, p: WorldPoint) -> impl Iterator<Item = K> + '_ {
        self.cell_items(self.cell_of(p))
            .chain(self.oversize_items())
            .filter(move |(_, e)| contains(&e.rect, p))
            .map(|(k, _)| k)
    }

    /// The topmost item containing `p`: highest z, then most recently set.
    pub fn topmost(&self, p: WorldPoint) -> Option<K> {
        self.cell_items(self.cell_of(p))
            .chain(self.oversize_items())
            .filter(|(_, e)| contains(&e.rect, p))
            .max_by_key(|(_, e)| (e.z, e.seq))
            .map(|(k, _)| k)
    }

    /// Each item meeting `r` once, with its rect.
    fn meeting(&self, r: WorldRect) -> impl Iterator<Item = (K, &Entry)> + '_ {
        let ok = valid(&r);
        let r = normalised(r);
        let (a, b) = self.cells_of(&r);
        // Clip the walk to the occupied extent, so a huge query costs no more than the grid.
        let (a, b) = match (ok, self.extent) {
            (true, Some((lo, hi))) => (
                (a.0.max(lo.0), a.1.max(lo.1)),
                (b.0.min(hi.0), b.1.min(hi.1)),
            ),
            _ => ((1, 1), (0, 0)),
        };
        let cells = (a.0..=b.0).flat_map(move |cx| (a.1..=b.1).map(move |cy| (cx, cy)));
        let gridded = cells.flat_map(move |c| {
            self.cell_items(c).filter(move |(_, e)| {
                // Report in the cell holding the corner where item and query first meet.
                let corner = WorldPoint::new(
                    e.rect.origin.x.max(r.origin.x),
                    e.rect.origin.y.max(r.origin.y),
                );
                let home = self.cell_of(corner);
                let home = (home.0.clamp(a.0, b.0), home.1.clamp(a.1, b.1));
                home == c && intersects(&e.rect, &r)
            })
        });
        gridded.chain(
            self.oversize_items()
                .filter(move |(_, e)| ok && intersects(&e.rect, &r)),
        )
    }

    /// Items intersecting `r` (box select, culling), each once. No allocation.
    pub fn intersecting(&self, r: WorldRect) -> impl Iterator<Item = K> + '_ {
        self.meeting(r).map(|(k, _)| k)
    }

    /// Items fully inside `r` (box select in "contain" mode), each once. No allocation.
    pub fn contained(&self, r: WorldRect) -> impl Iterator<Item = K> + '_ {
        let n = normalised(r);
        self.meeting(r)
            .filter(move |(_, e)| inside(&e.rect, &n))
            .map(|(k, _)| k)
    }

    /// The item nearest `p` within `max_distance` (world units; 0 inside a rect), ties to
    /// the topmost. Searches rings of cells outward and stops once no closer item can exist.
    pub fn nearest(&self, p: WorldPoint, max_distance: f64) -> Option<K> {
        self.nearest_by(p, max_distance, None, |_, r| distance(r, p))
    }

    /// The item an arrow key moves to from `from` (a world point, usually the focused item's
    /// centre) in direction `dir` (`(1, 0)` right, `(0, 1)` down in world y): the nearest item
    /// whose centre lies ahead, favouring ones in line. `skip` is left out (the focused item).
    /// This is what a Canvas `set_arrow_target` closure calls.
    pub fn nearest_toward(&self, from: WorldPoint, dir: (f64, f64), skip: Option<K>) -> Option<K> {
        let len = dir.0.hypot(dir.1);
        if !(len.is_finite() && len > 0.0) {
            return None;
        }
        let (ux, uy) = (dir.0 / len, dir.1 / len);
        self.nearest_by(from, f64::INFINITY, Some((ux, uy)), move |k, r| {
            if Some(k) == skip {
                return f64::INFINITY;
            }
            let c = WorldPoint::new(r.origin.x + r.size.0 / 2.0, r.origin.y + r.size.1 / 2.0);
            let (dx, dy) = (c.x - from.x, c.y - from.y);
            let along = dx * ux + dy * uy;
            if along <= 1e-9 {
                return f64::INFINITY;
            }
            let across = (dx * uy - dy * ux).abs();
            // At least the true distance, so the ring search's bound holds.
            dx.hypot(dy) + 2.0 * across
        })
    }

    /// Ring search with any score that is never less than the distance from `p` to the rect.
    /// With `ahead` (a unit direction), a search with no occupied cell ahead ends at once.
    fn nearest_by(
        &self,
        p: WorldPoint,
        max_distance: f64,
        ahead: Option<(f64, f64)>,
        score: impl Fn(K, &WorldRect) -> f64,
    ) -> Option<K> {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return None;
        }
        type Best<K> = Option<(K, f64, (i32, u64))>;
        let consider = |best: &mut Best<K>, k: K, e: &Entry| {
            let s = score(k, &e.rect);
            if !(s.is_finite() && s <= max_distance) {
                return;
            }
            let rank = (e.z, e.seq);
            if best
                .as_ref()
                .is_none_or(|b| s < b.1 || (s == b.1 && rank > b.2))
            {
                *best = Some((k, s, rank));
            }
        };
        let mut best: Best<K> = None;
        for (k, e) in self.oversize_items() {
            consider(&mut best, k, e);
        }
        let Some((lo, hi)) = self.extent else {
            return best.map(|b| b.0);
        };
        let home = self.cell_of(p);
        let min_cell = self.cell.0.min(self.cell.1);
        // Rings beyond this cover no occupied cell.
        let reach = [
            i64::from(home.0) - i64::from(lo.0),
            i64::from(hi.0) - i64::from(home.0),
            i64::from(home.1) - i64::from(lo.1),
            i64::from(hi.1) - i64::from(home.1),
        ]
        .into_iter()
        .fold(0, i64::max);
        let reach = match ahead {
            Some((ux, uy)) => {
                // How far ahead the occupied extent reaches.
                let (x0, y0) = (f64::from(lo.0) * self.cell.0, f64::from(lo.1) * self.cell.1);
                let (x1, y1) = (
                    f64::from(hi.0 + 1) * self.cell.0,
                    f64::from(hi.1 + 1) * self.cell.1,
                );
                let far = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                    .into_iter()
                    .map(|(x, y)| (x - p.x) * ux + (y - p.y) * uy)
                    .fold(f64::NEG_INFINITY, f64::max);
                if far <= 0.0 {
                    return best.map(|b| b.0);
                }
                reach
            }
            None => reach,
        };
        let (hx, hy) = (i64::from(home.0), i64::from(home.1));
        // Visit only occupied cells, and for an axis-aligned direction only cells level with
        // or ahead of `p` (an item whose centre is ahead has its centre cell there).
        let (mut xlo, mut xhi) = (i64::from(lo.0), i64::from(hi.0));
        let (mut ylo, mut yhi) = (i64::from(lo.1), i64::from(hi.1));
        if let Some((ux, uy)) = ahead {
            if uy == 0.0 && ux > 0.0 {
                xlo = xlo.max(hx);
            } else if uy == 0.0 && ux < 0.0 {
                xhi = xhi.min(hx);
            } else if ux == 0.0 && uy > 0.0 {
                ylo = ylo.max(hy);
            } else if ux == 0.0 && uy < 0.0 {
                yhi = yhi.min(hy);
            }
        }
        if xlo > xhi || ylo > yhi {
            return best.map(|b| b.0);
        }
        let reach = reach.min(
            [hx - xlo, xhi - hx, hy - ylo, yhi - hy]
                .into_iter()
                .fold(0, i64::max),
        );
        let visit = |best: &mut Best<K>, c: (i64, i64)| {
            for (k, e) in self.cell_items((c.0 as i32, c.1 as i32)) {
                consider(best, k, e);
            }
        };
        for ring in 0..=reach {
            // Every point of ring `ring` is at least (ring - 1) cells from `p`.
            let floor = (ring - 1).max(0) as f64 * min_cell;
            if floor > max_distance || best.as_ref().is_some_and(|b| floor > b.1) {
                break;
            }
            let (x0, x1) = ((hx - ring).max(xlo), (hx + ring).min(xhi));
            let (y0, y1) = ((hy - ring).max(ylo), (hy + ring).min(yhi));
            if ring == 0 {
                if x0 <= x1 && y0 <= y1 {
                    visit(&mut best, (hx, hy));
                }
                continue;
            }
            // Top and bottom rows of the ring, clipped.
            for y in [hy - ring, hy + ring] {
                if (ylo..=yhi).contains(&y) {
                    for x in x0..=x1 {
                        visit(&mut best, (x, y));
                    }
                }
            }
            // Left and right columns, without the corners.
            let (cy0, cy1) = ((hy - ring + 1).max(ylo), (hy + ring - 1).min(yhi));
            for x in [hx - ring, hx + ring] {
                if (xlo..=xhi).contains(&x) {
                    for y in cy0..=cy1 {
                        visit(&mut best, (x, y));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> WorldRect {
        WorldRect::new(WorldPoint::new(x, y), (w, h))
    }

    fn scatter(n: u32) -> Vec<(u32, WorldRect)> {
        let mut seed = 0x9e37_79b9_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f64 / 10.0
        };
        (0..n)
            .map(|k| {
                let (x, y) = (next(), next());
                let (w, h) = if k % 97 == 0 {
                    (900.0, 700.0) // oversize
                } else {
                    (next() / 40.0, next() / 40.0)
                };
                (k, rect(x, y, w, h))
            })
            .collect()
    }

    fn sorted(it: impl Iterator<Item = u32>) -> Vec<u32> {
        let mut v: Vec<u32> = it.collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn queries_match_a_linear_scan_and_report_each_item_once() {
        let mut items = scatter(4_000);
        let mut idx = RectIndex::new((20.0, 20.0));
        for (k, r) in &items {
            idx.set(*k, *r);
        }
        for step in 0..2 {
            if step == 1 {
                for k in (0..4_000).step_by(5) {
                    let r = rect(f64::from(k % 300), f64::from(k % 170), 3.0, 30.0);
                    idx.set(k, r);
                    items[k as usize].1 = r;
                }
            }
            for q in [
                rect(0.0, 0.0, 50.0, 50.0),
                rect(333.0, 444.0, 120.0, 10.0),
                rect(-1e9, -1e9, 2e9, 2e9),
                rect(990.0, 990.0, 1.0, 1.0),
            ] {
                let want: Vec<u32> = items
                    .iter()
                    .filter(|(_, r)| intersects(r, &q))
                    .map(|i| i.0)
                    .collect();
                assert_eq!(sorted(idx.intersecting(q)), want, "{q:?}");
                let inside_want: Vec<u32> = items
                    .iter()
                    .filter(|(_, r)| inside(r, &q))
                    .map(|i| i.0)
                    .collect();
                assert_eq!(sorted(idx.contained(q)), inside_want);
            }
            for p in [WorldPoint::new(10.0, 10.0), WorldPoint::new(512.5, 77.7)] {
                let want: Vec<u32> = items
                    .iter()
                    .filter(|(_, r)| contains(r, p))
                    .map(|i| i.0)
                    .collect();
                assert_eq!(sorted(idx.at(p)), want);
                let best = items
                    .iter()
                    .map(|(k, r)| (distance(r, p), *k))
                    .filter(|d| d.0 <= 15.0)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let got = idx.nearest(p, 15.0);
                assert_eq!(
                    got.map(|k| distance(&items[k as usize].1, p)),
                    best.map(|b| b.0)
                );
            }
        }
        for k in 0..4_000 {
            assert!(idx.remove(k));
        }
        assert!(
            idx.is_empty()
                && idx
                    .intersecting(rect(-1e9, -1e9, 2e9, 2e9))
                    .next()
                    .is_none()
        );
    }

    #[test]
    fn topmost_follows_z_then_set_order() {
        let mut idx = RectIndex::new((10.0, 10.0));
        idx.set('a', rect(0.0, 0.0, 10.0, 10.0));
        idx.set('b', rect(5.0, 5.0, 10.0, 10.0));
        let p = WorldPoint::new(7.0, 7.0);
        assert_eq!(idx.topmost(p), Some('b'));
        idx.set_z('a', 1);
        assert_eq!(idx.topmost(p), Some('a'));
        idx.rebuild([
            ('a', rect(0.0, 0.0, 10.0, 10.0)),
            ('b', rect(5.0, 5.0, 10.0, 10.0)),
        ]);
        assert_eq!(idx.topmost(p), Some('b'), "rebuild resets z");
        let v = idx.version();
        idx.set('c', rect(f64::NAN, 0.0, 1.0, 1.0));
        assert_eq!(idx.version(), v);
        assert_eq!(idx.nearest(WorldPoint::new(100.0, 100.0), 5.0), None);
    }

    #[test]
    fn arrows_pick_the_nearest_item_ahead_preferring_in_line() {
        // A 3 x 3 grid of cells 10 apart; ids are row * 3 + column.
        let mut idx = RectIndex::new((8.0, 8.0));
        for i in 0..9u32 {
            let (c, r) = (f64::from(i % 3), f64::from(i / 3));
            idx.set(i, rect(c * 10.0, r * 10.0, 4.0, 4.0));
        }
        let centre =
            |i: u32| WorldPoint::new(f64::from(i % 3) * 10.0 + 2.0, f64::from(i / 3) * 10.0 + 2.0);
        assert_eq!(idx.nearest_toward(centre(4), (1.0, 0.0), Some(4)), Some(5));
        assert_eq!(idx.nearest_toward(centre(4), (-1.0, 0.0), Some(4)), Some(3));
        assert_eq!(idx.nearest_toward(centre(4), (0.0, -1.0), Some(4)), Some(1));
        assert_eq!(idx.nearest_toward(centre(4), (0.0, 1.0), Some(4)), Some(7));
        assert_eq!(
            idx.nearest_toward(centre(5), (1.0, 0.0), Some(5)),
            None,
            "edge"
        );
        assert_eq!(idx.nearest_toward(centre(0), (0.0, 0.0), None), None);
    }
}
