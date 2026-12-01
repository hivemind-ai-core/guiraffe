# Block: cached canvas (#240)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `gpui::PaintRecord`, `record_paint`, `replay_paint`, `Path::translated` | IN PROGRESS (`danielytics/blk-canvas`) |
| `CachedCanvasState`, `CachedCanvas`, `Sketch`, `Mark`, `CachedPath`, `PaintStats` | IN PROGRESS (`danielytics/blk-canvas`) with f32 world and its own `Viewport`; the f64 world types and `set_transform(ViewTransform)` below are the agreed API (foreman, 2026-12-01) and replace them on that branch |

Retained painting keyed by item, for surfaces with thousands of painted things (piano roll notes
and labels, clip markers, automation points, meters in a mixer). A frame costs what changed, not
what is shown. User guide: [docs/guides/cached-canvas.md](../../guides/cached-canvas.md).

## Two layers

1. **`gpui::PaintRecord`** (vendor/gpui-fast, `src/fast/paint_record.rs`, its own module): keep
   what a paint closure painted and put it in the scene again in later frames.
2. **`guiraffe_components::cached_canvas`**: items by key, bucketed by layer and world cell, one
   `PaintRecord` per bucket, a viewport. Pure model in `cached_canvas::model`.

## API

### gpui (gpui-fast)

```rust
pub struct PaintRecord;            // Default, Clone, Debug
impl PaintRecord {
    pub fn new() -> Self;
    pub fn len(&self) -> usize;          // scene operations held
    pub fn is_empty(&self) -> bool;
    pub fn is_recorded(&self) -> bool;
    pub fn clear(&mut self);             // keeps the buffer
}
impl Window {
    /// Paint phase only. Runs `f` and keeps a copy of what it painted.
    pub fn record_paint<R>(&mut self, record: &mut PaintRecord, f: impl FnOnce(&mut Window) -> R) -> R;
    /// Paint phase only. `false` (paints nothing) if never recorded or recorded under another
    /// scale factor, content mask or element opacity; the caller then records afresh.
    pub fn replay_paint(&mut self, record: &PaintRecord) -> bool;
}
impl Path<Pixels> {
    /// Moves a built path without tessellating it again.
    pub fn translated(&self, offset: Point<Pixels>) -> Path<Pixels>;
}
```

The record owns copies of its primitives, so it is not tied to a frame: it survives frames where
gpui-fast replayed the surrounding view whole. The element tracks its own origin.

### guiraffe-components

```rust
// No viewport type of its own: the canvas consumes `guiraffe_geometry::axis::ViewTransform`
// (viewport-axes.md). World coordinates are f64 (`WorldPoint`, `WorldRect`, geometry crate);
// they become f32 pixels only at paint time, after subtracting the transform's origin.

pub enum Mark {
    Rect { bounds: WorldRect, fill: Hsla, corner_radius: Pixels, border: Option<(Pixels, Hsla)> },
    Polygon { points: Rc<[WorldPoint]>, fill: Hsla },
    Polyline { points: Rc<[WorldPoint]>, width: Pixels, color: Hsla },
    Shape { at: WorldPoint, shape: CachedPath, fill: Hsla },          // pixel shape at a world point
    Text { at: WorldPoint, inset: Point<Pixels>, text: SharedString, font_size: Pixels,
           color: Hsla, clip: Option<WorldRect> },   // text is SharedString: painting never allocates it
}

pub struct Sketch { pub layer: i32, pub marks: Vec<Mark> }  // Clone, PartialEq
impl Sketch {
    pub fn new() -> Self;
    pub fn layer(self, layer: i32) -> Self;
    pub fn mark(self, mark: Mark) -> Self;
    pub fn rect(self, bounds: WorldRect, fill: impl Into<Hsla>) -> Self;
    pub fn text(self, at: WorldPoint, text: impl Into<SharedString>, font_size: Pixels,
                color: impl Into<Hsla>, clip: Option<WorldRect>) -> Self;
    pub fn world_bounds(&self) -> Option<WorldRect>;
}

pub struct CachedPath;   // Clone; PartialEq = same build
impl CachedPath {
    pub fn new(builder: PathBuilder) -> anyhow::Result<Self>;
    pub fn bounds(&self) -> Bounds<Pixels>;
    pub fn paint_at(&self, origin: Point<Pixels>, color: impl Into<Hsla>, window: &mut Window);
}

pub struct CachedCanvasState;   // an Entity; ItemKey = u64 (shared with canvas::ItemKey)
impl CachedCanvasState {
    pub fn new(cx: &mut App) -> Entity<Self>;                       // cell 256 x 256 world units
    pub fn with_cell(cell: (f64, f64), cx: &mut App) -> Entity<Self>;
    pub fn set_item(&mut self, key: ItemKey, sketch: Sketch, cx: &mut Context<Self>);
    pub fn set_items(&mut self, items: impl IntoIterator<Item = (ItemKey, Sketch)>, cx: &mut Context<Self>);
    pub fn remove_item(&mut self, key: ItemKey, cx: &mut Context<Self>);
    pub fn clear(&mut self, cx: &mut Context<Self>);
    pub fn item(&self, key: ItemKey) -> Option<Sketch>;
    pub fn len(&self) -> usize;  pub fn is_empty(&self) -> bool;
    pub fn transform(&self) -> ViewTransform;
    pub fn set_transform(&mut self, transform: ViewTransform, cx: &mut Context<Self>); // a pure pan rebuilds nothing
    pub fn set_overscan(&mut self, overscan: Pixels, cx: &mut Context<Self>); // default 64 px
    pub fn last_stats(&self) -> PaintStats;
    /// Paint from any element's paint closure.
    pub fn paint(state: &Entity<Self>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App);
}

pub struct PaintStats { buckets_painted, buckets_replayed, buckets_culled,
                        items_painted, lines_shaped, paths_built: usize }

#[derive(IntoElement)] pub struct CachedCanvas;   // Styled, like a div
impl CachedCanvas { pub fn new(state: &Entity<CachedCanvasState>) -> Self; }
```

Pure model (`cached_canvas::model`): `ItemStore` (`new(cell)`, `set`, `remove`, `clear`, `get`,
`len`, `bucket_count`, `dirty_count`), `Change { Same, Changed }`, `BucketKey = (layer, row, col)`,
`visible(viewport, size, overscan, bounds)`.

## Composing

- **With a Store**: the app's store holds the notes; an observer or the panel's update maps
  changed note ids to `set_items` / `remove_item`. The sketch is derived data: equal sketches are
  ignored, so re-sending everything after a bulk edit is correct, just O(n) to compare.
- **With the interactive `Canvas`** (hover, drags, virtual accessible items): call
  `CachedCanvasState::paint(&state, bounds, window, cx)` in `Canvas::paint`. Hit testing maps the
  pointer with `transform().to_world`. With #239's spatial index, hit test against the same
  world bounds.
- **With overlays (`Decorate`, #241)**: the playhead, hover and selection rubber band go in a
  separate layer or small view, so they never repaint the items.
- **With viewport and axes (#245)**: the one `Viewport` owns zoom and pan; its `ViewTransform` is pushed here with `set_transform`.

## Example: a piano roll

```rust
let notes = CachedCanvasState::with_cell(size(4.0, 12.0), cx);   // beats x rows
notes.update(cx, |n, cx| {
    n.set_transform(viewport.transform(), cx);   // from the one Viewport (#245)
    n.set_items(clip.notes().map(|note| (note.id, Sketch::new()
        .rect(note_bounds(note), colour(note))
        .text(note_bounds(note).origin, note.name(), px(9.), label_ink, Some(note_bounds(note))))), cx);
});
// render
div().relative().size_full()
    .child(CachedCanvas::new(&notes).size_full())
    .child(playhead_view.clone())   // its own view: moving it repaints a line
```

This replaces piano_panel.rs:750-790 (`quads(Vec<Quad>)` rebuilt every render) and the
one-div-per-label layout.

## Cost model

| Event | Work | Allocations |
|---|---|---|
| nothing changed in the canvas, its view re-rendered | copy each visible bucket's primitives | none in the block (scene vectors grow as usual) |
| one item changed | repaint its bucket from sketches (shapes that item's text once), copy the rest | the bucket's paths and text; record buffer reused |
| scroll / zoom | repaint the visible buckets from kept sketches; no text shaping, `CachedPath`s not re-tessellated; world paths re-tessellated on zoom only | world paths only |
| equal `set_item` | nothing, no notify, no render | none |
| bucket off screen | skipped | none |

Notify rule: the state notifies only on a real change. Gates: `crates/components/tests/cached_canvas.rs`.

## Unchanged

`Canvas` / `CanvasState` (interactive canvas) and `gpui::canvas` are unchanged; this block
composes with them. No existing API changes, so Passage has nothing to migrate; adopting it in
the piano roll is optional work for Passage.
