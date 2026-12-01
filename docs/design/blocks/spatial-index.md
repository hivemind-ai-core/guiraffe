# Hit testing and the spatial index (#239)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `IntervalIndex`, `RectIndex`, `pick_nearest`, `GRAB_*` | IN PROGRESS (`danielytics/r2-vp`) |
| `HitTest` on DopeSheet, CurveView, DopeCurves, WaveformView | IN PROGRESS (`danielytics/r2-vp`) |
| `plot::pick_handle`, `HANDLE_GRAB`, `curve_view::KEY_GRAB`, `dope_sheet::KEY_GRAB` | removed on `danielytics/r2-vp` |
| `HitTest` on MeterBank cells | PLANNED |

Status: **in progress** on `danielytics/r2-vp`. Part of [building blocks](../building-blocks.md).

### Implementation notes (2026-12-01)

Where the code differs from the sketch below:

- `IntervalIndex::at` yields latest-*starting* first (sorting by set order would allocate);
  `topmost_at` returns the most recently set item. `get` and `overlapping_spans` were added.
  Lanes are sorted chunks of up to 512 items, each with its largest end, from the start.
- `RectIndex::at` is unordered; `topmost(p)` applies z then set order. `nearest(p, max)` and
  `nearest_toward(from, dir, skip)` (arrow-key navigation) search rings of cells outward.
  Rects touching more than 64 cells go on an oversize list every query checks. Cells keep a
  copy of each entry, and the maps use a cheap hasher: SipHash dominated query time.
- One public hit API per view. DopeSheet answers `DopeHit { target, row, channel, time }`
  (the same value its `DopeContentHandler` receives; there is no separate `hit_test`), with
  `DopeTarget::{Key(KeyRef), Segment(KeyRef), TransformHandle { anchor,
  edge }, Row(ChannelId), Lane(ChannelId), Ruler { t }, Empty}` (local to the whole sheet;
  `DopeSheet::body_origin()` gives the key area's offset); `CurveHit::{Key, Handle, Segment,
  Empty}` with curve and key indices (body-local; what a press grabs); `DopeCurvesHit::{Handle(KeyRef, HandleSide), Key(KeyRef), Empty}`;
  `WaveHit::{Fade(FadeEdge), Crossfade, Marker(MarkerId), Sample(u64)}` (slices are markers).
- Canvas (#250): `CanvasState::set_arrow_target_index(Rc<RefCell<RectIndex<ItemKey>>>)` serves
  arrow navigation from the index (`canvas::arrow_target` is the pure function).
- `dope_curves_model::pick` stays (public, now on `pick_nearest`).

## 1. Problem

- DopeSheet has no public hit test. Passage rebuilds one from the exported layout constants
  (Passage `note_dope/edit.rs:178`, `hit()`).
- CurveView's key picker is private (`crates/timeline/src/curve_view.rs:166`, `fn pick`).
  DopeCurves has its own (`crates/timeline/src/dope_curves_model.rs:156`).
- Passage finds the note under the pointer with a linear scan (`arrangement.rs:91`,
  `note_at`), and box-selects with another (`piano_selection.rs:56`, `in_rectangle`).
- `plot::pick_handle` (`crates/timeline/src/plot.rs:138`) is a good nearest-grip picker, but it
  has one fixed radius and only the plot uses it. Passage has a copy (`ui/shaping/plane.rs:74`,
  `nearest`, with its own `GRAB = 8.0`).

## 2. What it is

Two pure index types and one picker, in `guiraffe-geometry` (no GPUI, so Passage's model crates
can use them), plus a `HitTest` trait that every specialised view implements.

```rust
// guiraffe_geometry::spatial

/// Item ids are the caller's. `Copy + Eq + Hash`: a note id, a (lane, key) pair.
pub trait ItemKey: Copy + Eq + std::hash::Hash + 'static {}
impl<T: Copy + Eq + std::hash::Hash + 'static> ItemKey for T {}

/// 1-D items with a span on one axis (notes on time, clips, keys, regions).
/// Optionally bucketed by a lane (pitch row, track): queries name the lanes they want.
pub struct IntervalIndex<K: ItemKey> { .. }

impl<K: ItemKey> IntervalIndex<K> {
    pub fn new() -> Self;
    pub fn with_capacity(items: usize) -> Self;
    /// Insert or move one item. O(log n).
    pub fn set(&mut self, key: K, lane: u32, span: Span);
    pub fn remove(&mut self, key: K) -> bool;
    pub fn clear(&mut self);
    /// Replace everything from an iterator, reusing storage. O(n log n).
    pub fn rebuild(&mut self, items: impl IntoIterator<Item = (K, u32, Span)>);
    pub fn len(&self) -> usize;
    pub fn version(&self) -> u64;

    /// Items in `lane` covering `at`, topmost (last set) first. No allocation.
    pub fn at(&self, lane: u32, at: f64) -> impl Iterator<Item = K> + '_;
    /// Items in `lanes` overlapping `span`. No allocation.
    pub fn overlapping(&self, lanes: Range<u32>, span: Span) -> impl Iterator<Item = K> + '_;
    /// The item edge (start or end) nearest `at` within `slop`, for resize handles.
    pub fn edge_near(&self, lane: u32, at: f64, slop: f64) -> Option<(K, Edge)>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span { pub start: f64, pub end: f64 }   // end > start; zero-length items get `MIN_SPAN`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge { Start, End }

/// 2-D items with a bounding rect (zones in a key x velocity map, nodes, rack cards, handles).
/// A uniform grid of buckets; `cell` is in world units and is the only tuning knob.
pub struct RectIndex<K: ItemKey> { .. }

impl<K: ItemKey> RectIndex<K> {
    pub fn new(cell: (f64, f64)) -> Self;
    pub fn set(&mut self, key: K, rect: WorldRect);        // insert or move; O(cells touched)
    pub fn remove(&mut self, key: K) -> bool;
    pub fn rebuild(&mut self, items: impl IntoIterator<Item = (K, WorldRect)>);
    pub fn version(&self) -> u64;
    /// Items containing `p`, topmost (highest z, then last set) first.
    pub fn at(&self, p: WorldPoint) -> impl Iterator<Item = K> + '_;
    /// Items intersecting `r` (box select, culling).
    pub fn intersecting(&self, r: WorldRect) -> impl Iterator<Item = K> + '_;
    /// Items fully inside `r` (box select in "contain" mode).
    pub fn contained(&self, r: WorldRect) -> impl Iterator<Item = K> + '_;
    pub fn set_z(&mut self, key: K, z: i32);
}

/// Nearest point target within a pixel radius: handles, breakpoints, grips.
/// Generalises `plot::pick_handle`; works in *pixels* so the radius is the same at every zoom.
pub fn pick_nearest<K>(
    targets: impl IntoIterator<Item = (K, Point)>,
    at: Point,
    radius: f32,
) -> Option<K>;

/// The standard grab radii (theme-independent, density-scaled by callers if they want).
pub const GRAB_HANDLE: f32 = 7.0;   // replaces plot::HANDLE_GRAB and curve_view::KEY_GRAB
pub const GRAB_EDGE: f32 = 5.0;     // a resize edge
```

World coordinates are f64 everywhere (`WorldPoint`, `WorldRect` from
[viewport and axes](viewport-axes.md); spans are f64 like `Axis`). `pick_nearest` works in
local *pixels* (geometry's f32 `Point`), because a grab radius is a pixel distance.

### The view-level contract

Every specialised view answers "what is at this point" publicly, in its own local pixels, so
apps never rebuild geometry from constants:

```rust
// guiraffe_components::hit (GPUI side)

pub trait HitTest {
    /// What a view-local point is over. `Target` is the view's own enum.
    type Target: Clone + PartialEq + 'static;
    fn hit(&self, local: Point<Pixels>, cx: &App) -> Option<Self::Target>;
    /// Every target intersecting a view-local rect (for box selection), into `out`.
    fn hits_in(&self, rect: Bounds<Pixels>, cx: &App, out: &mut Vec<Self::Target>);
}
```

Implemented by `DopeSheet` (`DopeHit` with `DopeTarget::{Key, Segment, TransformHandle, Row, Lane, Ruler, Empty}`),
`CurveViewState` (`CurveHit::{Key(i), Handle(i, Side), Segment(i), Empty}`), `DopeCurves`,
`WaveformView` (`WaveHit::{Marker(i), Slice(i), Sample(f64)}`) and MeterBank cells
(`MeterHit::Cell(i)`). The same `hit` closure is what the gesture block's `Gestures::hit` takes
(see [gestures](gesture.md)), so a view's own drags and an app's overlay share one answer.

## 3. Composition

Piano roll hover and press (assumes the gesture block's `Gestures::hit` as found on the
`blk-gesture` branch; the doc for it is [gestures](gesture.md)):

```rust
let index = self.notes_index.clone();      // Rc<RefCell<IntervalIndex<NoteId>>>, lane = pitch
let view = self.viewport.clone();           // Rc<Cell<Viewport>>, see viewport.md
let gestures = Gestures::<RollHit>::new(DRAG_THRESHOLD).hit(move |p, _| {
    let v = view.get();
    let (t, pitch) = v.to_world((p.x.into(), p.y.into()));
    let idx = index.borrow();
    let px_per_tick = v.x.scale_px();
    if let Some((id, edge)) = idx.edge_near(pitch as u32, t, GRAB_EDGE as f64 / px_per_tick) {
        return Some(RollHit::Edge(id, edge));
    }
    idx.at(pitch as u32, t).next().map(RollHit::Note)
});
```

Box select with [selection](selection.md): `index.overlapping(lo_pitch..hi_pitch + 1, span)`
feeds `Selection::select_box`.

## 4. Cost model

- `IntervalIndex`: per lane, items sorted by start plus a running max of ends (an "augmented
  sorted array"); `at` is a binary search plus a short backward walk bounded by the longest
  item. `set` on one item is O(log n) amortised (a lane's vector shifts; lanes are short). For
  a lane holding more than 4,096 items it switches to a chunked layout; this is internal.
- `RectIndex`: uniform grid, `HashMap<(i32,i32), SmallVec<[K; 8]>>` plus `HashMap<K, WorldRect>`.
  A query touches only cells under the rect. Choose `cell` so a cell holds tens of items.
- Queries return borrowing iterators: **no allocation per query**. `hits_in` writes into a
  caller-owned `Vec` that is reused.
- `version()` increments on every change, so callers can cache derived results.
- Gates (`guiraffe-bench`): 100k notes, `at` and `edge_near` under 2 us and zero allocations;
  moving one note among 100k allocates nothing once warm; `rebuild` of 100k under 20 ms.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `plot::pick_handle`, `HANDLE_GRAB` (`crates/timeline/src/plot.rs:138`) | `spatial::pick_nearest`, `GRAB_HANDLE` |
| `curve_view::pick`, `KEY_GRAB` (`crates/timeline/src/curve_view.rs:166`) | `CurveViewState: HitTest` over `pick_nearest` |
| `dope_curves_model::pick` (`crates/timeline/src/dope_curves_model.rs:156`) | `DopeCurves: HitTest` |
| DopeSheet's private hit math | `DopeSheetState: HitTest` |
| Passage `note_dope/edit.rs:178` (`hit`, rebuilt from constants) | `DopeSheetState::hit` |
| Passage `arrangement.rs:91` (`note_at`, linear) | `IntervalIndex::at` |
| Passage `piano_selection.rs:56` (`in_rectangle`, linear) | `IntervalIndex::overlapping` |
| Passage `ui/shaping/plane.rs:74` (`nearest`, `GRAB`) | `pick_nearest`, `GRAB_HANDLE` |

## 6. Migration

1. Land `spatial` in `guiraffe-geometry` with tests and bench gates.
2. Move `pick_handle` to `pick_nearest`; delete `plot::pick_handle`, `HANDLE_GRAB`, `KEY_GRAB`.
   `Primitive::Handle` keeps painting; only picking moves.
3. Add `HitTest` to each specialised view and delete the private pickers. Each view's tests
   assert `hit` agrees with what its own drag grabs.
4. Passage: replace `note_at`/`in_rectangle` with an `IntervalIndex<NoteId>` kept beside the
   clip's notes (updated where notes are edited), and `note_dope/edit.rs` with
   `DopeSheetState::hit`. Migration notes go in the CHANGELOG under "Hit testing".
