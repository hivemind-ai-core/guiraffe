# Virtualised containers and scrollers (#242)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.
| Item | Status |
|---|---|
| `tracks_model::RowLayout` | removed on `danielytics/r2-virt` |
| `Extents`, `Scroll`, `ScrollPhysics`, `Kinetic`, `ScrollSync`, `VirtualList`, `VirtualGrid`, `Overview` | IN PROGRESS (`danielytics/r2-virt`) |
| TracksView rows, tree row geometry on `Extents` | IN PROGRESS (`danielytics/r2-virt`) |

`Extents` sizes are layout pixels (f32) and positions (starts, offsets, totals) are f64: the
tree shows 10M rows (360M px), past f32's exact range. Not world coordinates; a virtual list lays
out elements. World-coordinate content inside a lane uses `ViewTransform`.

Status: **in progress** (`danielytics/r2-virt`). Implementation notes that changed the spec
are marked **(changed)** below. Part of [building blocks](../building-blocks.md).

## 1. Problem

- `tracks_model::RowLayout` (`crates/timeline/src/tracks_model.rs:130`, `rows_in` at `:185`) is
  a good prefix-sum windowing model, but it lives in the tracks model and is named for rows.
- Passage re-implements it with a linear scan (`ui/tracks.rs:2132`, `visible_rows`).
- GPUI's `uniform_list`/`list` cover fixed-height or measured 1-D lists only. There is no 2-D
  variable-size grid (a mixer: strips x sends; a rack: cards x parameters), and no shared scroll
  between panes (track headers and lanes; piano keys and grid; a minimap and its view).

## 2. What it is

A pure layer (`guiraffe-geometry::extent`) and a GPUI layer (`guiraffe-layout::virtual`).

### Pure: extents

**(changed)** Positions are `f64`; `Extents::sparse(count, base, overrides)` (the tree's
representation) replaces the planned Fenwick tree: `set` is O(overrides) on sparse extents and
O(n - i) on dense ones. `range_in` with a zero span is a point query. `Scroll` gains `clamp`,
`resize`, `offset_for_thumb`, `offset_centred_on`; `ScrollPhysics` and `Kinetic` (pure fling
decay) live here too.

```rust
// guiraffe_geometry::extent

/// Variable sizes along one axis as a prefix sum. Generalises `RowLayout`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extents { .. }

impl Extents {
    pub fn new(sizes: impl IntoIterator<Item = f32>) -> Self;
    pub fn uniform(count: usize, size: f32) -> Self;        // O(1) storage
    pub fn rebuild(&mut self, sizes: impl IntoIterator<Item = f32>);  // reuses storage
    /// Change one size. O(n - i) for the prefix fix-up; a Fenwick tree above 16k items.
    pub fn set(&mut self, i: usize, size: f32);
    pub fn len(&self) -> usize;
    pub fn start(&self, i: usize) -> f32;
    pub fn size(&self, i: usize) -> f32;
    pub fn total(&self) -> f32;
    pub fn index_at(&self, offset: f32) -> Option<usize>;
    /// Items overlapping `offset..offset + span`, widened by `overscan` items each side.
    pub fn range_in(&self, offset: f32, span: f32, overscan: usize) -> Range<usize>;
    /// The item whose far edge is within `grab` of `offset` (resize handles).
    pub fn edge_at(&self, offset: f32, grab: f32) -> Option<usize>;
    pub fn version(&self) -> u64;
}

/// A scroll position on one axis, clamped to `0..=total - viewport`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll { pub offset: f32, pub viewport: f32, pub total: f32 }
impl Scroll {
    pub fn max(&self) -> f32;
    pub fn by(&mut self, delta: f32) -> bool;             // true when it moved
    pub fn to(&mut self, offset: f32) -> bool;
    pub fn reveal(&mut self, start: f32, end: f32) -> bool;  // minimal scroll to show a span
    /// The thumb's fraction and position for a scrollbar or minimap window.
    pub fn thumb(&self) -> (f32, f32);
}
```

### GPUI: containers

**(changed)** The module is `guiraffe_layout` (`virtual` is a reserved word; the items are
re-exported at the crate root). `Source` is exported as `ScrollSource`.
`ScrollSync::subscribe` takes `Fn(&ScrollChange, &mut App)` (no window); `scroll_by`/`scroll_to`
take f64 and return whether anything moved; `fling(vx, vy)`, `stop`, `axis`, `scroll_axis_by`,
`scroll_axis_to` and `resize_axis` were added. `VirtualList`/`VirtualGrid` gain `revision(u64)`
(rebuild every built item), `probe(&VirtualProbe)` (render and build counts for gates) and
`overscan`; `VirtualGrid` gains `key`. `Overview::zoom(&Entity<ViewportState>)` became
`on_zoom(Fn(Range<f64>, ..))`: edge drags report the visible content span asked for and the
caller zooms (there is no `ViewportState` block yet).

```rust
// guiraffe_layout::virtual

/// Shared scroll state on one or two axes. Cloning shares it. Panes that hold the same
/// `ScrollSync` scroll together: headers and lanes share `y`, ruler and lanes share `x`.
#[derive(Clone)]
pub struct ScrollSync { .. }
impl ScrollSync {
    pub fn new(cx: &mut App) -> Self;
    pub fn x(&self, cx: &App) -> Scroll;
    pub fn y(&self, cx: &App) -> Scroll;
    pub fn scroll_by(&self, dx: f32, dy: f32, source: Source, cx: &mut App);
    pub fn scroll_to(&self, x: Option<f32>, y: Option<f32>, source: Source, cx: &mut App);
    pub fn reveal(&self, x: Option<Range<f32>>, y: Option<Range<f32>>, cx: &mut App);
    /// Kinetic flings (trackpad momentum) and wheel line size come from here.
    pub fn set_physics(&self, physics: ScrollPhysics, cx: &mut App);
    pub fn subscribe(&self, f: impl Fn(&ScrollChange, &mut Window, &mut App) + 'static, cx: &mut App) -> Subscription;
}

/// 1-D virtualised list of variable-size items along `orientation`.
pub struct VirtualList { .. }
impl VirtualList {
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollSync, extents: Rc<Extents>) -> Self;
    pub fn orientation(self, o: Orientation) -> Self;   // core::Orientation (#248)
    pub fn overscan(self, items: usize) -> Self;         // default 2
    /// Builds one item. Called only for items newly revealed or whose key changed.
    pub fn item(self, f: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static) -> Self;
    /// Stable key per index so a reorder keeps built items. Default: the index.
    pub fn key(self, f: impl Fn(usize) -> u64 + 'static) -> Self;
}

/// 2-D virtualised grid: rows x columns, variable sizes on both. Same rules.
pub struct VirtualGrid { .. }
impl VirtualGrid {
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollSync, rows: Rc<Extents>, cols: Rc<Extents>) -> Self;
    pub fn cell(self, f: impl Fn(usize, usize, &mut Window, &mut App) -> AnyElement + 'static) -> Self;
    /// Frozen leading rows/columns (headers) that scroll on one axis only.
    pub fn frozen(self, rows: usize, cols: usize) -> Self;
}

/// An overview of a scrolled area: draws a caller-painted miniature and the visible window,
/// and turns drags into `ScrollSync` changes (drag window = pan, drag edge = zoom when a
/// `Viewport` is attached, click = jump). Orientation-generic.
pub struct Overview { .. }
impl Overview {
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollSync) -> Self;
    pub fn orientation(self, o: Orientation) -> Self;
    pub fn zoom(self, viewport: &Entity<ViewportState>) -> Self;   // edges zoom (viewport.md)
    /// The miniature: a cached painter (cached-canvas or a PaintView), repainted only on content change.
    pub fn content(self, content: impl IntoElement) -> Self;
}
```

`ScrollSync` is an entity-backed handle. Scrolling is a **position change, not a re-render**:
items are positioned with a transform applied at paint time; the container re-renders only
when the visible *range* changes (an item enters), and then builds only the entering items.
**(changed, as built)** The container is a `region` view (not observed by its host): it
subscribes to `ScrollSync` and re-renders itself when an axis it reads moves; the host renders
0 times. Each item is a cached view built only when it comes into view (the built range is kept
while the visible items stay inside it, so scrolling within the overscan builds nothing). Items
are placed as `region(..).movable()` at whole device pixels: gpui-fast draws a built item that
only moved from a copy of what it drew with its own clips (`ViewElement::movable`,
`fast/moved.rs`), translated and clipped to the list, so a scroll renders 0 rows. A row is
built again when it moves under the pointer (its hover changes), when it holds what cannot be
moved (an input handler, a deferred draw, a rounded clip, a nested retained view such as a
`region` inside it, accessibility nodes while those are on), or when a listener of its own
captured a position (a contract of `movable`: listeners must read their hitbox).

The overview scroller is a block, not Passage's piano minimap: the minimap's look and
note miniature stay in Passage, painted into `Overview::content`.

## 3. Composition

Track list: headers and lanes share vertical scroll; the ruler and lanes share horizontal.

```rust
let scroll = ScrollSync::new(cx);
let rows = Rc::new(Extents::new(tracks.iter().map(|t| t.height)));
h_flex()
    .child(VirtualList::new("headers", &scroll, rows.clone())
        .orientation(Orientation::Vertical)
        .item(move |i, w, cx| header(i, w, cx)))
    .child(VirtualList::new("lanes", &scroll, rows)
        .orientation(Orientation::Vertical)
        .item(move |i, w, cx| lane(i, w, cx)))   // each lane a cached canvas region
```

Mixer: `VirtualGrid` with one column per strip, rows for inserts/sends/fader, `frozen(0, 1)`
for the master strip.

## 4. Cost model

- Scrolling within the built range: the host renders 0 times and no item is built; a frame
  allocates the same for 1k items as for 100k and at most 120 (`bench/tests/virtualised.rs`;
  237 before moved rows were drawn from copies). What remains is the list's own render and
  about one allocation per visible row (its retained record's context).
- Revealing items: builds only the entering items; leaving items are dropped. Gate: scrolling
  one screen of a 100k-row list builds at most `visible + 2 * overscan` items.
- `Extents::range_in` and `index_at` are binary searches.
- `ScrollSync` notifies only views that read the axis that moved.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `tracks_model::RowLayout` (`crates/timeline/src/tracks_model.rs:130`) | `extent::Extents` (TracksView migrates) |
| TracksView's private scroll sync | `ScrollSync` |
| Passage `ui/tracks.rs:2132` (`visible_rows`, linear) | `Extents::range_in` / `VirtualList` |
| Passage `ui/piano_minimap.rs` hit/drag/jump math (`:151`, `:186`, `:201`) | `Overview` (Passage keeps its miniature painter) |
| Passage piano keys/grid scroll fields (`piano_viewport.rs:5`) | `ScrollSync` via `Viewport` |

## 6. Migration

1. `Extents` and `Scroll` in geometry; `RowLayout` becomes a re-export removed in the same
   release (no shims: TracksView and Passage switch together).
2. `ScrollSync`, `VirtualList`, `VirtualGrid`, `Overview` in layout, with render-count gates.
3. TracksView (rows) and the tree (row geometry, `Extents::sparse`) move onto `Extents`.
   **(changed)** DataGrid keeps its own windowing for now: its rows are uniform f64 math
   (`window.rs`) and its columns are banded (pinned left/right, centre), which `Extents` does
   not model; moving them is a follow-up.
4. Passage: tracks headers/lanes on `VirtualList` + `ScrollSync`; minimap on `Overview`.
