//! CachedCanvas: a paint block for custom surfaces with thousands of items (a piano
//! roll's notes and labels, a clip's markers, a timeline's events).
//!
//! The host keeps one [`Sketch`] per item, by key, in a [`CachedCanvasState`]: rectangles,
//! paths and text placed in world units. The canvas groups items into buckets (by
//! [layer](Sketch::layer), then by world cell) and keeps what each bucket painted as a
//! [`PaintRecord`]. A frame paints again only the buckets whose items changed; the rest
//! are copied into the scene as they were, with no per-item work. Changing one note
//! among 10,000 costs about what it costs among 10.
//!
//! World coordinates are f64 ([`WorldPoint`], [`WorldRect`]); a [`ViewTransform`] from the
//! one viewport (#245) maps them to pixels. Scrolling and zooming are a
//! [`CachedCanvasState::set_transform`]: the items are not rebuilt. The visible buckets
//! paint again from the sketches they keep: text is not shaped again, pixel
//! [`CachedPath`]s are not tessellated again, and a scroll reuses the triangles of
//! world-space paths. Buckets outside the canvas (plus [overscan](CachedCanvasState::set_overscan))
//! are skipped.
//!
//! Compose it: render [`CachedCanvas::new`] for a plain surface, or call
//! [`CachedCanvasState::paint`] from any paint closure (the interactive
//! [`Canvas`](crate::Canvas), a `gpui::canvas`) to put the cached items under hit
//! testing and gestures of your own. A playhead or a hover belongs in its own small
//! view or element on top, so it never repaints the items. See
//! `docs/blocks/cached-canvas.md`.

pub mod model;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    ops::Bound,
    rc::Rc,
};

use guiraffe_gpui::{
    App, AppContext, BorderStyle, Bounds, ContentMask, Context, Entity, Font, Hsla, IntoElement,
    PaintRecord, ParentElement, Path, PathBuilder, Pixels, Point, QuadBatch, QuadBatchBuilder,
    RenderOnce, ShapedLine, StyleRefinement, Styled, TextAlign, TextRun, Window, canvas, div,
    point, px, quad, size,
};

use crate::canvas::ItemKey;
pub use guiraffe_geometry::{ViewTransform, WorldPoint, WorldRect};
pub use model::{BucketKey, Change, DEFAULT_CELL, ItemStore, Mark, Sketch, visible};

/// A shape tessellated once, in pixels relative to its own origin, and painted anywhere
/// without tessellating it again (a marker, a handle, an arrowhead).
///
/// [`PathBuilder::build`] already keeps the triangles of shapes it built recently; a
/// `CachedPath` holds them for as long as you hold it, and skips the lookup.
#[derive(Clone)]
pub struct CachedPath(Rc<Path<Pixels>>);

impl CachedPath {
    /// Builds `builder`'s path, placed relative to the origin you will paint it at.
    pub fn new(builder: PathBuilder) -> anyhow::Result<Self> {
        builder.build().map(|path| CachedPath(Rc::new(path)))
    }

    /// The shape's bounds, relative to its origin.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.0.bounds
    }

    /// Paints the shape with its origin at `origin` (window pixels).
    pub fn paint_at(&self, origin: Point<Pixels>, color: impl Into<Hsla>, window: &mut Window) {
        window.paint_path(self.0.translated(origin), color.into());
    }
}

impl PartialEq for CachedPath {
    /// The same built shape: equal only to its clones.
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for CachedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CachedPath").field(&self.0.bounds).finish()
    }
}

/// What the last paint of a [`CachedCanvasState`] did, for tests, benchmarks and
/// overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PaintStats {
    /// Buckets painted from their sketches.
    pub buckets_painted: usize,
    /// Buckets copied from what they painted before.
    pub buckets_replayed: usize,
    /// Buckets copied from what they painted before, moved by a pan: no item is painted
    /// again and nothing is allocated.
    pub buckets_moved: usize,
    /// Buckets near the canvas (in the overscan, not in view) left for a later frame: more
    /// than [`CachedCanvasState::set_prewarm`] needed painting.
    pub buckets_deferred: usize,
    /// Buckets outside the canvas, not painted.
    pub buckets_culled: usize,
    /// Items painted from their sketches (in painted buckets, and visible), one by one.
    pub items_painted: usize,
    /// Items whose sketches hold only rectangles, painted from their sketches into one
    /// quad batch with the rect-only items next to them in their bucket (see the module
    /// docs).
    pub items_batched: usize,
    /// Quad batches built: runs of rect-only items, in painted buckets.
    pub batches_built: usize,
    /// Text lines shaped.
    pub lines_shaped: usize,
    /// World-space paths tessellated (polygons and polylines): new or changed ones, and
    /// visible ones after a zoom. A pan tessellates none.
    pub paths_built: usize,
    /// World-space paths moved without tessellating them again (on a pan).
    pub paths_translated: usize,
}

/// The default overscan: how far around the canvas buckets are painted ahead of a pan.
pub const DEFAULT_OVERSCAN: Pixels = px(256.0);
/// The default number of buckets painted ahead per frame.
pub const DEFAULT_PREWARM: usize = 2;

/// When a bucket's record was painted: it replays only under the same.
#[derive(Clone, PartialEq)]
struct FrameStamp {
    transform: ViewTransform,
    bounds: Bounds<Pixels>,
    overscan: Pixels,
    font: Font,
}

#[derive(Default)]
struct BucketPaint {
    record: PaintRecord,
    stamp: Option<FrameStamp>,
    /// One per run of rect-only items, kept so a repaint refills their buffers.
    batches: Vec<QuadBatch>,
}

/// What one mark keeps between paints.
enum Kept {
    /// A text mark's shaped line, and the font it was shaped in.
    Text { font: Font, line: Box<ShapedLine> },
    /// A world-space path as tessellated under `scale`, and where (window pixels) its first
    /// point was then: under the same scale it is only moved.
    Path {
        path: Path<Pixels>,
        scale: (f64, f64),
        anchor: Point<Pixels>,
    },
}

struct Inner {
    store: ItemStore,
    transform: ViewTransform,
    overscan: Pixels,
    records: BTreeMap<BucketKey, BucketPaint>,
    /// What each painted item painted, under its bucket's stamp: a dirty bucket replays
    /// its unchanged items from here and paints only the changed ones.
    item_records: HashMap<ItemKey, BucketPaint>,
    /// Buckets near the canvas, not yet in it, painted ahead per frame at most.
    prewarm: usize,
    /// The transform last painted with, snapped to device pixels.
    painted_transform: ViewTransform,
    /// Items changed since the last paint.
    changed: HashSet<ItemKey>,
    /// Per item, per mark: shaped text and tessellated paths.
    shaped: HashMap<ItemKey, Vec<Option<Kept>>>,
    stats: PaintStats,
}

/// The items of a [`CachedCanvas`], by key, and what they painted. See the
/// [module docs](self).
pub struct CachedCanvasState {
    inner: Rc<RefCell<Inner>>,
}

impl CachedCanvasState {
    /// A canvas grouping items into the [`DEFAULT_CELL`].
    pub fn new(cx: &mut App) -> Entity<Self> {
        Self::with_cell(DEFAULT_CELL, cx)
    }

    /// A canvas grouping items into world cells of `cell`. Pick a cell that holds tens
    /// to a few hundred items: a change paints its whole bucket again, and every bucket
    /// is one more record to copy.
    pub fn with_cell(cell: (f64, f64), cx: &mut App) -> Entity<Self> {
        cx.new(|_| CachedCanvasState {
            inner: Rc::new(RefCell::new(Inner {
                store: ItemStore::new(cell),
                transform: ViewTransform::IDENTITY,
                overscan: DEFAULT_OVERSCAN,
                records: BTreeMap::new(),
                item_records: HashMap::new(),
                prewarm: DEFAULT_PREWARM,
                painted_transform: ViewTransform::IDENTITY,
                changed: HashSet::new(),
                shaped: HashMap::new(),
                stats: PaintStats::default(),
            })),
        })
    }

    fn changed(&self, change: Change, cx: &mut Context<Self>) {
        if change == Change::Changed {
            cx.notify();
        }
    }

    /// Adds or replaces the item at `key`. An equal sketch changes nothing and
    /// repaints nothing.
    pub fn set_item(&mut self, key: ItemKey, sketch: Sketch, cx: &mut Context<Self>) {
        let change = {
            let mut inner = self.inner.borrow_mut();
            let change = inner.store.set(key, sketch);
            if change == Change::Changed {
                inner.shaped.remove(&key);
                inner.changed.insert(key);
            }
            change
        };
        self.changed(change, cx);
    }

    /// Adds or replaces many items, notifying once.
    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = (ItemKey, Sketch)>,
        cx: &mut Context<Self>,
    ) {
        let mut any = Change::Same;
        {
            let mut inner = self.inner.borrow_mut();
            for (key, sketch) in items {
                if inner.store.set(key, sketch) == Change::Changed {
                    inner.shaped.remove(&key);
                    inner.changed.insert(key);
                    any = Change::Changed;
                }
            }
        }
        self.changed(any, cx);
    }

    /// Removes the item at `key`.
    pub fn remove_item(&mut self, key: ItemKey, cx: &mut Context<Self>) {
        let change = {
            let mut inner = self.inner.borrow_mut();
            inner.shaped.remove(&key);
            inner.item_records.remove(&key);
            inner.store.remove(key)
        };
        self.changed(change, cx);
    }

    /// Removes every item.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        let change = {
            let mut inner = self.inner.borrow_mut();
            inner.shaped.clear();
            inner.records.clear();
            inner.item_records.clear();
            inner.changed.clear();
            inner.store.clear()
        };
        self.changed(change, cx);
    }

    /// A clone of the item at `key`.
    pub fn item(&self, key: ItemKey) -> Option<Sketch> {
        self.inner.borrow().store.get(key).cloned()
    }

    /// How many items the canvas holds.
    pub fn len(&self) -> usize {
        self.inner.borrow().store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.borrow().store.is_empty()
    }

    pub fn transform(&self) -> ViewTransform {
        self.inner.borrow().transform
    }

    /// Scrolls or zooms, with the transform of the one viewport (#245). An equal transform
    /// does nothing. No item is rebuilt; see the [module docs](self).
    pub fn set_transform(&mut self, transform: ViewTransform, cx: &mut Context<Self>) {
        let change = {
            let mut inner = self.inner.borrow_mut();
            if inner.transform == transform {
                Change::Same
            } else {
                inner.transform = transform;
                Change::Changed
            }
        };
        self.changed(change, cx);
    }

    /// How far outside the canvas, in pixels, buckets are painted ahead of a pan (default
    /// [`DEFAULT_OVERSCAN`]), at most [`Self::set_prewarm`] a frame. Text and pixel shapes
    /// are culled by their anchor point, so it should also cover the widest label that may
    /// hang into view.
    pub fn set_overscan(&mut self, overscan: Pixels, cx: &mut Context<Self>) {
        let change = {
            let mut inner = self.inner.borrow_mut();
            let overscan = overscan.max(Pixels::ZERO);
            if inner.overscan == overscan {
                Change::Same
            } else {
                inner.overscan = overscan;
                Change::Changed
            }
        };
        self.changed(change, cx);
    }

    /// How many buckets near the canvas, but not yet in it, are painted ahead each frame
    /// (default [`DEFAULT_PREWARM`]). Buckets in view always paint; this bounds what a
    /// fling costs a frame.
    pub fn set_prewarm(&mut self, buckets: usize) {
        self.inner.borrow_mut().prewarm = buckets;
    }

    /// The transform the last paint used: [`Self::transform`] with its origin snapped to
    /// device pixels (less than a pixel away). Hit tests use it to agree with what is drawn.
    pub fn painted_transform(&self) -> ViewTransform {
        self.inner.borrow().painted_transform
    }

    /// What the last paint did.
    pub fn last_stats(&self) -> PaintStats {
        self.inner.borrow().stats
    }

    /// Paints `state`'s items into `bounds` (window pixels): the changed and newly
    /// visible buckets from their sketches, the rest from what they painted before.
    /// Call it during paint, from any element's paint closure.
    pub fn paint(state: &Entity<Self>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let inner = state.read(cx).inner.clone();
        let Ok(mut inner) = inner.try_borrow_mut() else {
            debug_assert!(false, "a CachedCanvasState painted inside its own paint");
            return;
        };
        inner.paint(bounds, window, cx);
        // Buckets left near the canvas: keep painting them ahead, a budget a frame, until
        // none is left, so a pan that starts from rest finds them ready.
        if inner.stats.buckets_deferred > 0 && inner.prewarm > 0 {
            // A write, not a bare notify: what painted from the state (not what rendered
            // it) is invalidated by writes only.
            let state = state.downgrade();
            window.on_next_frame(move |_, cx| {
                state.update(cx, |_, cx| cx.notify()).ok();
            });
        }
    }
}

/// What a bucket or item records under: unbounded, so a record is whole wherever a pan
/// later moves it; replays clip it to the canvas.
fn unbounded() -> Bounds<Pixels> {
    const FAR: f32 = 1_048_576.0;
    Bounds::new(
        point(px(-FAR), px(-FAR)),
        size(px(2.0 * FAR), px(2.0 * FAR)),
    )
}

/// `transform` with its origin moved by less than a device pixel, so that any two snapped
/// transforms of one scale differ by whole device pixels: every pan moves kept paint.
pub fn snap_transform(transform: ViewTransform, scale_factor: f32) -> ViewTransform {
    let sf = f64::from(scale_factor.max(f32::EPSILON));
    let snap = |origin: f64, scale: f64| {
        let step = scale * sf;
        if step.is_finite() && step.abs() > f64::EPSILON {
            (origin * step).round() / step
        } else {
            origin
        }
    };
    ViewTransform {
        origin: (
            snap(transform.origin.0, transform.scale.0),
            snap(transform.origin.1, transform.scale.1),
        ),
        ..transform
    }
}

impl Inner {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let stamp = FrameStamp {
            transform: snap_transform(self.transform, window.scale_factor()),
            bounds,
            overscan: self.overscan,
            font: window.text_style().font(),
        };
        self.painted_transform = stamp.transform;
        let mut stats = PaintStats::default();
        let mut budget = self.prewarm;
        let Inner {
            store,
            records,
            item_records,
            changed,
            shaped,
            ..
        } = self;
        let mask = ContentMask { bounds };
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let overscan = f32::from(stamp.overscan);
        let region = unbounded();
        window.with_content_mask(Some(mask), |window| {
            // Walked by key rather than collected, so a frame allocates nothing here.
            let mut next = store.buckets.keys().next().copied();
            while let Some(key) = next {
                next = store
                    .buckets
                    .range((Bound::Excluded(key), Bound::Unbounded))
                    .next()
                    .map(|(key, _)| *key);
                let dirty = store.buckets.get(&key).is_some_and(|b| b.dirty);
                if dirty {
                    store.refresh_bounds(&key);
                }
                let Some(bucket) = store.buckets.get(&key) else {
                    continue;
                };
                if !visible(&stamp.transform, size, overscan, bucket.bounds) {
                    stats.buckets_culled += 1;
                    continue;
                }
                let paint = records.entry(key).or_default();
                if !dirty && let Some(then) = paint.stamp.as_ref() {
                    if *then == stamp && window.replay_paint(&paint.record) {
                        stats.buckets_replayed += 1;
                        continue;
                    }
                    if let Some(offset) = pan_offset(then, &stamp)
                        && window.replay_paint_at(&mut paint.record, offset)
                    {
                        stats.buckets_moved += 1;
                        continue;
                    }
                }
                // Not shown yet, only near (new, changed or never painted): painted ahead
                // while this frame's budget lasts.
                if !visible(&stamp.transform, size, 0.0, bucket.bounds) {
                    if budget == 0 {
                        stats.buckets_deferred += 1;
                        continue;
                    }
                    budget -= 1;
                }
                stats.buckets_painted += 1;
                let BucketPaint {
                    record, batches, ..
                } = paint;
                window.record_paint_in(record, region, |window| {
                    let keys = &bucket.keys;
                    let rects_only = |key: &ItemKey| {
                        store
                            .items
                            .get(key)
                            .is_some_and(|item| sketch_is_rects(&item.sketch))
                    };
                    let (mut at, mut built) = (0, 0);
                    while at < keys.len() {
                        // A run of items drawing only rectangles: one quad batch, in
                        // the same order, so it draws exactly what they would.
                        let run = at;
                        while at < keys.len() && rects_only(&keys[at]) {
                            at += 1;
                        }
                        if at > run {
                            if batches.len() <= built {
                                batches.push(QuadBatch::new());
                            }
                            let Some(batch) = batches.get_mut(built) else {
                                continue;
                            };
                            built += 1;
                            let origin = stamp.bounds.origin;
                            window.build_quad_batch(batch, origin, |quads| {
                                for key in &keys[run..at] {
                                    if let Some(item) = store.items.get(key) {
                                        push_rects(&item.sketch, &stamp, quads);
                                    }
                                }
                            });
                            window.paint_quad_batch(batch, origin);
                            stats.items_batched += at - run;
                            stats.batches_built += 1;
                            continue;
                        }
                        let item_key = &keys[at];
                        at += 1;
                        let Some(item) = store.items.get(item_key) else {
                            continue;
                        };
                        let kept = item_records.entry(*item_key).or_default();
                        if !changed.contains(item_key)
                            && let Some(then) = kept.stamp.as_ref()
                        {
                            if *then == stamp && window.replay_paint(&kept.record) {
                                continue;
                            }
                            if let Some(offset) = pan_offset(then, &stamp)
                                && window.replay_paint_at(&mut kept.record, offset)
                            {
                                continue;
                            }
                        }
                        stats.items_painted += 1;
                        let shaped = shaped.entry(*item_key).or_default();
                        window.record_paint_in(&mut kept.record, region, |window| {
                            paint_sketch(&item.sketch, shaped, &stamp, &mut stats, window, cx)
                        });
                        kept.stamp = Some(stamp.clone());
                    }
                    batches.truncate(built);
                });
                paint.stamp = Some(stamp.clone());
                if let Some(bucket) = store.buckets.get_mut(&key) {
                    bucket.dirty = false;
                }
            }
        });
        changed.clear();
        if item_records.len() > store.items.len() {
            item_records.retain(|key, _| store.items.contains_key(key));
        }
        if records.len() > store.buckets.len() {
            records.retain(|key, _| store.buckets.contains_key(key));
        }
        self.stats = stats;
    }
}

/// How far something recorded under `then` moved under `now`, if `now` is a pan of it
/// (the same scale and font). Records are whole, so any distance will do.
fn pan_offset(then: &FrameStamp, now: &FrameStamp) -> Option<Point<Pixels>> {
    if then.font != now.font || then.transform.scale != now.transform.scale {
        return None;
    }
    let (x, y) = now.transform.to_local(then.transform.origin);
    Some(point(px(x), px(y)) + (now.bounds.origin - then.bounds.origin))
}

/// Whether `sketch` draws only rectangles, which a quad batch can hold.
fn sketch_is_rects(sketch: &Sketch) -> bool {
    sketch
        .marks
        .iter()
        .all(|mark| matches!(mark, Mark::Rect { .. }))
}

/// Where a world rectangle lies in window pixels under `stamp`.
fn local_rect(stamp: &FrameStamp, r: WorldRect) -> Bounds<Pixels> {
    let l = stamp.transform.rect_to_local(r);
    Bounds::new(
        stamp.bounds.origin + point(px(l.x), px(l.y)),
        size(px(l.w), px(l.h)),
    )
}

/// The quad a rectangle mark paints.
fn rect_quad(
    stamp: &FrameStamp,
    bounds: WorldRect,
    fill: Hsla,
    corner_radius: Pixels,
    border: Option<(Pixels, Hsla)>,
) -> guiraffe_gpui::PaintQuad {
    let (width, color) = border.unwrap_or((Pixels::ZERO, Hsla::transparent_black()));
    quad(
        local_rect(stamp, bounds),
        corner_radius,
        fill,
        width,
        color,
        BorderStyle::Solid,
    )
}

/// Pushes the rectangles of `sketch` into a quad batch.
fn push_rects(sketch: &Sketch, stamp: &FrameStamp, quads: &mut QuadBatchBuilder<'_>) {
    for mark in &sketch.marks {
        if let Mark::Rect {
            bounds,
            fill,
            corner_radius,
            border,
        } = mark
        {
            quads.push(rect_quad(stamp, *bounds, *fill, *corner_radius, *border));
        }
    }
}

fn paint_sketch(
    sketch: &Sketch,
    shaped: &mut Vec<Option<Kept>>,
    stamp: &FrameStamp,
    stats: &mut PaintStats,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = stamp.bounds.origin;
    let transform = &stamp.transform;
    let at = |p: WorldPoint| {
        let (x, y) = transform.to_local((p.x, p.y));
        origin + point(px(x), px(y))
    };
    let rect = |r: WorldRect| {
        let l = transform.rect_to_local(r);
        Bounds::new(origin + point(px(l.x), px(l.y)), size(px(l.w), px(l.h)))
    };
    if shaped.len() < sketch.marks.len() {
        shaped.resize_with(sketch.marks.len(), || None);
    }
    for (index, mark) in sketch.marks.iter().enumerate() {
        match mark {
            Mark::Rect {
                bounds,
                fill,
                corner_radius,
                border,
            } => window.paint_quad(rect_quad(stamp, *bounds, *fill, *corner_radius, *border)),
            Mark::Polygon { points, fill } => {
                let path = kept_path(shaped.get_mut(index), points, transform, &at, stats, || {
                    let mut builder = PathBuilder::fill();
                    polyline(&mut builder, points, &at);
                    builder.close();
                    builder
                });
                if let Some((path, offset)) = path {
                    window.paint_path_at(path, offset, *fill);
                }
            }
            Mark::Polyline {
                points,
                width,
                color,
            } => {
                let path = kept_path(shaped.get_mut(index), points, transform, &at, stats, || {
                    let mut builder = PathBuilder::stroke(*width);
                    polyline(&mut builder, points, &at);
                    builder
                });
                if let Some((path, offset)) = path {
                    window.paint_path_at(path, offset, *color);
                }
            }
            Mark::Shape { at: p, shape, fill } => shape.paint_at(at(*p), *fill, window),
            Mark::Text {
                at: p,
                inset,
                text,
                font_size,
                color,
                clip,
            } => {
                let Some(slot) = shaped.get_mut(index) else {
                    continue;
                };
                if !matches!(slot, Some(Kept::Text { font, .. }) if *font == stamp.font) {
                    let run = TextRun {
                        len: text.len(),
                        font: stamp.font.clone(),
                        color: *color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line =
                        window
                            .text_system()
                            .shape_line(text.clone(), *font_size, &[run], None);
                    stats.lines_shaped += 1;
                    *slot = Some(Kept::Text {
                        font: stamp.font.clone(),
                        line: Box::new(line),
                    });
                }
                let Some(Kept::Text { line: shaped, .. }) = slot.as_ref() else {
                    continue;
                };
                let line_height = (*font_size * 1.3).round();
                let position = at(*p) + *inset;
                let mut draw = |window: &mut Window| {
                    // A glyph that can't be drawn is left out; there is nothing to report it to.
                    let _ = shaped.paint(position, line_height, TextAlign::Left, None, window, cx);
                };
                match clip {
                    Some(clip) => {
                        let local = rect(*clip);
                        window.with_content_mask(Some(ContentMask { bounds: local }), draw);
                    }
                    None => draw(window),
                }
            }
        }
    }
}

/// The path of a polygon or polyline mark at the current transform: the kept
/// tessellation moved when only the origin changed (a pan), else tessellated again and kept.
fn kept_path<'a>(
    slot: Option<&'a mut Option<Kept>>,
    points: &[WorldPoint],
    transform: &ViewTransform,
    at: &impl Fn(WorldPoint) -> Point<Pixels>,
    stats: &mut PaintStats,
    build: impl FnOnce() -> PathBuilder,
) -> Option<(&'a Path<Pixels>, Point<Pixels>)> {
    let first = at(*points.first()?);
    let slot = slot?;
    let reuse = matches!(slot, Some(Kept::Path { scale, .. }) if *scale == transform.scale);
    if reuse {
        stats.paths_translated += 1;
    } else {
        stats.paths_built += 1;
        let path = build().build().ok()?;
        *slot = Some(Kept::Path {
            path,
            scale: transform.scale,
            anchor: first,
        });
    }
    match slot.as_ref() {
        Some(Kept::Path { path, anchor, .. }) => Some((path, first - *anchor)),
        _ => None,
    }
}

fn polyline(
    builder: &mut PathBuilder,
    points: &[WorldPoint],
    at: &impl Fn(WorldPoint) -> Point<Pixels>,
) {
    let mut iter = points.iter();
    if let Some(first) = iter.next() {
        builder.move_to(at(*first));
    }
    for p in iter {
        builder.line_to(at(*p));
    }
}

/// Renders a [`CachedCanvasState`]: fills its box (style it like a div) with the
/// state's items. See the [module docs](self).
#[derive(IntoElement)]
pub struct CachedCanvas {
    state: Entity<CachedCanvasState>,
    style: StyleRefinement,
}

impl CachedCanvas {
    pub fn new(state: &Entity<CachedCanvasState>) -> Self {
        CachedCanvas {
            state: state.clone(),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for CachedCanvas {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for CachedCanvas {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let state = self.state;
        let mut root = div().relative();
        *root.style() = self.style;
        root.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| CachedCanvasState::paint(&state, bounds, window, cx),
            )
            .absolute()
            .size_full(),
        )
    }
}
