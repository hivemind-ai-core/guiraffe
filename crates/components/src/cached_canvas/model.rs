//! The pure part of [`CachedCanvas`](super::CachedCanvas): items by key, grouped into
//! buckets by layer and world cell, and which buckets changed. World coordinates are f64
//! ([`WorldPoint`], [`WorldRect`]); the [`ViewTransform`] maps them to pixels. No window, no
//! painting.

use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use guiraffe_gpui::{Hsla, Pixels, Point, SharedString};
use guiraffe_geometry::{ViewTransform, WorldPoint, WorldRect};

use super::CachedPath;
use crate::canvas::ItemKey;

fn clamp_cell(cell: f64) -> f64 {
    debug_assert!(cell > 0.0, "a cell must be above zero");
    if cell.is_finite() && cell > f64::EPSILON {
        cell
    } else {
        1.0
    }
}

/// One thing an item paints. Positions are in world units unless they say pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// A filled rectangle, with optional rounded corners and border (in pixels, which
    /// don't zoom).
    Rect {
        bounds: WorldRect,
        fill: Hsla,
        corner_radius: Pixels,
        border: Option<(Pixels, Hsla)>,
    },
    /// A filled polygon through world points. Tessellated again when the canvas zooms;
    /// a scroll reuses the triangles (paths of the same shape are kept).
    Polygon {
        points: Rc<[WorldPoint]>,
        fill: Hsla,
    },
    /// A line through world points, `width` pixels wide.
    Polyline {
        points: Rc<[WorldPoint]>,
        width: Pixels,
        color: Hsla,
    },
    /// A shape built once in pixels, placed with its origin at a world point. Never
    /// tessellated again, whatever the viewport does.
    Shape {
        at: WorldPoint,
        shape: CachedPath,
        fill: Hsla,
    },
    /// One line of text at a world point, offset by `inset` pixels, in the canvas's
    /// font at `font_size`. Shaped once per text and font, and kept. With `clip`, the
    /// text is clipped to those world bounds (a note's label to its note).
    Text {
        at: WorldPoint,
        inset: Point<Pixels>,
        text: SharedString,
        font_size: Pixels,
        color: Hsla,
        clip: Option<WorldRect>,
    },
}

impl Mark {
    /// The world area the mark touches, as far as world units tell: text and pixel
    /// shapes count as their anchor point, and culling pads by
    /// [`CachedCanvasState::set_overscan`](super::CachedCanvasState::set_overscan).
    pub fn world_bounds(&self) -> WorldRect {
        match self {
            Mark::Rect { bounds, .. } => *bounds,
            Mark::Polygon { points, .. } | Mark::Polyline { points, .. } => points_bounds(points),
            Mark::Shape { at, .. } => WorldRect::new(*at, (0.0, 0.0)),
            Mark::Text { at, clip, .. } => clip.unwrap_or(WorldRect::new(*at, (0.0, 0.0))),
        }
    }
}

fn points_bounds(points: &[WorldPoint]) -> WorldRect {
    let mut iter = points.iter();
    let Some(first) = iter.next() else {
        return WorldRect::default();
    };
    let (mut min, mut max) = (*first, *first);
    for p in iter {
        min = WorldPoint::new(min.x.min(p.x), min.y.min(p.y));
        max = WorldPoint::new(max.x.max(p.x), max.y.max(p.y));
    }
    WorldRect::from_corners(min, max)
}

fn union(a: WorldRect, b: WorldRect) -> WorldRect {
    a.union(&b)
}

/// What one item paints, in order, and the layer it paints on. Layers paint in
/// ascending order, so every item of layer 1 paints over every item of layer 0 (note
/// labels over notes); within a layer, overlapping items in different cells have no
/// promised order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sketch {
    pub layer: i32,
    pub marks: Vec<Mark>,
}

impl Sketch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    pub fn mark(mut self, mark: Mark) -> Self {
        self.marks.push(mark);
        self
    }

    /// A filled rectangle in world units.
    pub fn rect(self, bounds: WorldRect, fill: impl Into<Hsla>) -> Self {
        self.mark(Mark::Rect {
            bounds,
            fill: fill.into(),
            corner_radius: Pixels::ZERO,
            border: None,
        })
    }

    /// A line of text at a world point, clipped to `clip` if given.
    pub fn text(
        self,
        at: WorldPoint,
        text: impl Into<SharedString>,
        font_size: Pixels,
        color: impl Into<Hsla>,
        clip: Option<WorldRect>,
    ) -> Self {
        self.mark(Mark::Text {
            at,
            inset: Point::default(),
            text: text.into(),
            font_size,
            color: color.into(),
            clip,
        })
    }

    /// The world area of all marks; `None` without marks.
    pub fn world_bounds(&self) -> Option<WorldRect> {
        self.marks.iter().map(Mark::world_bounds).reduce(union)
    }
}

/// Where items are grouped: their layer, then the world cell their bounds start in.
/// Ordered layer-first, so painting buckets in key order paints layers in order.
pub type BucketKey = (i32, i64, i64);

/// The default world cell: 256 by 256 units.
pub const DEFAULT_CELL: (f64, f64) = (256.0, 256.0);

#[derive(Debug)]
pub(crate) struct Item {
    pub(crate) sketch: Sketch,
    pub(crate) bounds: WorldRect,
    bucket: BucketKey,
}

/// A group of items painted and kept together.
#[derive(Debug, Default)]
pub(crate) struct Bucket {
    /// In the order they were added.
    pub(crate) keys: Vec<ItemKey>,
    /// The union of the items' bounds; stale while `dirty`.
    pub(crate) bounds: WorldRect,
    /// Changed since last painted.
    pub(crate) dirty: bool,
}

/// Items by key, grouped into buckets, with the buckets that changed.
#[derive(Debug)]
pub struct ItemStore {
    pub(crate) items: HashMap<ItemKey, Item>,
    pub(crate) buckets: BTreeMap<BucketKey, Bucket>,
    cell: (f64, f64),
}

impl Default for ItemStore {
    fn default() -> Self {
        Self::new(DEFAULT_CELL)
    }
}

/// What a change did to the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing: the item was already exactly that (or already absent).
    Same,
    /// The item was added, replaced or removed.
    Changed,
}

impl ItemStore {
    /// A store grouping items into world cells of `cell` (clamped above zero).
    pub fn new(cell: (f64, f64)) -> Self {
        ItemStore {
            items: HashMap::new(),
            buckets: BTreeMap::new(),
            cell: (clamp_cell(cell.0), clamp_cell(cell.1)),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, key: ItemKey) -> Option<&Sketch> {
        self.items.get(&key).map(|item| &item.sketch)
    }

    /// How many buckets hold items.
    pub fn bucket_count(&self) -> usize {
        self.buckets.len()
    }

    /// How many buckets changed since they were last painted.
    pub fn dirty_count(&self) -> usize {
        self.buckets.values().filter(|bucket| bucket.dirty).count()
    }

    fn bucket_of(&self, layer: i32, bounds: WorldRect) -> BucketKey {
        let cell = |v: f64, size: f64| {
            let c = (v / size).floor();
            if c.is_finite() { c as i64 } else { 0 }
        };
        (
            layer,
            cell(bounds.origin.y, self.cell.1),
            cell(bounds.origin.x, self.cell.0),
        )
    }

    /// Adds or replaces the item at `key`. Replacing it with an equal sketch changes
    /// nothing.
    pub fn set(&mut self, key: ItemKey, sketch: Sketch) -> Change {
        if self
            .items
            .get(&key)
            .is_some_and(|item| item.sketch == sketch)
        {
            return Change::Same;
        }
        let bounds = sketch.world_bounds().unwrap_or_default();
        let bucket = self.bucket_of(sketch.layer, bounds);
        match self.items.get_mut(&key) {
            Some(item) if item.bucket == bucket => {
                item.sketch = sketch;
                item.bounds = bounds;
                if let Some(b) = self.buckets.get_mut(&bucket) {
                    b.dirty = true;
                }
                return Change::Changed;
            }
            Some(_) => {
                self.remove(key);
            }
            None => {}
        }
        self.items.insert(
            key,
            Item {
                sketch,
                bounds,
                bucket,
            },
        );
        let b = self.buckets.entry(bucket).or_default();
        b.keys.push(key);
        b.dirty = true;
        Change::Changed
    }

    /// Removes the item at `key`.
    pub fn remove(&mut self, key: ItemKey) -> Change {
        let Some(item) = self.items.remove(&key) else {
            return Change::Same;
        };
        if let Some(bucket) = self.buckets.get_mut(&item.bucket) {
            bucket.keys.retain(|k| *k != key);
            bucket.dirty = true;
            if bucket.keys.is_empty() {
                self.buckets.remove(&item.bucket);
            }
        }
        Change::Changed
    }

    /// Removes every item.
    pub fn clear(&mut self) -> Change {
        if self.items.is_empty() {
            return Change::Same;
        }
        self.items.clear();
        self.buckets.clear();
        Change::Changed
    }

    /// Recomputes the bounds of a dirty bucket.
    pub(crate) fn refresh_bounds(&mut self, key: &BucketKey) {
        let Some(bucket) = self.buckets.get_mut(key) else {
            return;
        };
        bucket.bounds = bucket
            .keys
            .iter()
            .filter_map(|k| self.items.get(k).map(|item| item.bounds))
            .reduce(union)
            .unwrap_or_default();
    }
}

/// Whether world `bounds` show in a surface of `size` pixels through `transform`, padded
/// by `overscan` pixels on every side.
pub fn visible(
    transform: &ViewTransform,
    size: (f32, f32),
    overscan: f32,
    bounds: WorldRect,
) -> bool {
    let b = transform.rect_to_local(bounds);
    b.x <= size.0 + overscan
        && b.y <= size.1 + overscan
        && b.x + b.w >= -overscan
        && b.y + b.h >= -overscan
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{black, px, red};

    fn note(x: f64, y: f64) -> Sketch {
        Sketch::new().rect(WorldRect::new(WorldPoint::new(x, y), (10.0, 5.0)), red())
    }

    #[test]
    fn changing_one_item_dirties_only_its_bucket() {
        let mut store = ItemStore::new((100.0, 100.0));
        for i in 0..1000u64 {
            store.set(i, note((i % 100) as f64 * 30.0, (i / 100) as f64 * 30.0));
        }
        for bucket in store.buckets.values_mut() {
            bucket.dirty = false;
        }
        assert_eq!(store.set(5, note(151.0, 0.0)), Change::Changed);
        assert_eq!(store.dirty_count(), 1);
        assert_eq!(store.set(5, note(151.0, 0.0)), Change::Same);
        assert_eq!(store.dirty_count(), 1);
    }

    #[test]
    fn moving_an_item_across_cells_dirties_both() {
        let mut store = ItemStore::new((100.0, 100.0));
        store.set(1, note(0.0, 0.0));
        store.set(2, note(10.0, 0.0));
        for bucket in store.buckets.values_mut() {
            bucket.dirty = false;
        }
        store.set(1, note(500.0, 0.0));
        assert_eq!(store.bucket_count(), 2);
        assert_eq!(store.dirty_count(), 2);
        store.remove(1);
        assert_eq!(store.bucket_count(), 1, "an emptied bucket goes");
    }

    #[test]
    fn layers_order_buckets_before_cells() {
        let mut store = ItemStore::new((100.0, 100.0));
        store.set(1, note(900.0, 900.0).layer(0));
        store.set(2, note(0.0, 0.0).layer(1));
        let layers: Vec<i32> = store.buckets.keys().map(|k| k.0).collect();
        assert_eq!(layers, vec![0, 1]);
    }

    #[test]
    fn bucket_bounds_are_the_union() {
        let mut store = ItemStore::new((100.0, 100.0));
        store.set(1, note(0.0, 0.0));
        store.set(2, note(50.0, 20.0));
        let key = (0, 0, 0);
        store.refresh_bounds(&key);
        let bounds = store.buckets.get(&key).map(|b| b.bounds);
        assert_eq!(
            bounds,
            Some(WorldRect::from_corners(
                WorldPoint::new(0.0, 0.0),
                WorldPoint::new(60.0, 25.0)
            ))
        );
    }

    #[test]
    fn culls_through_the_transform() {
        let t = ViewTransform::new((100.0, 50.0), (4.0, 2.0), (200.0, 100.0));
        let inside = WorldRect::new(WorldPoint::new(120.0, 60.0), (5.0, 5.0));
        let left = WorldRect::new(WorldPoint::new(0.0, 60.0), (5.0, 5.0));
        assert!(visible(&t, t.size, 0.0, inside));
        assert!(!visible(&t, t.size, 0.0, left));
        assert!(visible(&t, t.size, 400.0, left), "overscan pads");
    }

    #[test]
    fn a_sketch_spans_its_marks() {
        let s = Sketch::new()
            .rect(
                WorldRect::new(WorldPoint::new(0.0, 0.0), (1.0, 1.0)),
                black(),
            )
            .mark(Mark::Polyline {
                points: Rc::from(vec![WorldPoint::new(5.0, -2.0), WorldPoint::new(8.0, 3.0)]),
                width: px(1.0),
                color: black(),
            });
        assert_eq!(
            s.world_bounds(),
            Some(WorldRect::from_corners(
                WorldPoint::new(0.0, -2.0),
                WorldPoint::new(8.0, 3.0)
            ))
        );
        assert_eq!(Sketch::new().world_bounds(), None);
    }
}
