# Building blocks: primitives, blocks, components

Status: design, 2026-12-01. Umbrella issue #237. Read with [architecture](../architecture.md),
[API conventions](../contributing/api-conventions.md), [control protocol](control-protocol.md),
[store-first `ui!`](store-first-ui.md) and [layers](layers.md).

GUIraffe provides highly optimised, composable **blocks** and orientation-generic base
controls. GUIraffe's own components and Passage's custom widgets are built from the same public
blocks, so an app never waits for a widget: if the blocks exist, it builds the widget itself.
App-specific widgets (Wavetable first, #249) move to the app.

## 1. Three layers

| Layer | What it is | Examples | Depends on |
|---|---|---|---|
| **Primitives** | GPUI and gpui-fast mechanisms: elements, paint, hitboxes, `PaintRecord`, entities, `cx.notify(id)` | `canvas`, `PathBuilder`, `Window::record_paint`/`replay_paint` | GPUI |
| **Blocks** | One job each, public, documented, gated for cost. Pure model + optional GPUI shell. No look of their own beyond theme tokens | cached canvas, viewport, spatial index, gestures, selection, snap, `LiveCell`, virtual list | primitives, `guiraffe-geometry`, `guiraffe-core` |
| **Components** | Things a user sees and names: built by composing blocks; own their look and domain | TracksView, DopeSheet, CurveView, MeterBank, DataGrid; Passage's piano roll, ZoneMap, mixer strip | blocks |

Rules:

- A component never reaches past a block to a primitive for something a block does (no private
  drag machines, hit tests, snap maths or feeds). If a block is missing a feature, extend the
  block.
- Pure logic lives in **`guiraffe-geometry`** (GPUI-free, already holds `Point` and `AxisLock`)
  so app model crates and tests use it without a window: spatial index, extents, selection,
  snap, axes and viewport. GPUI shells live in `guiraffe-components` or `guiraffe-layout`.
- A specialised component exposes its geometry publicly (`HitTest`, its `ViewTransform`, its
  layout), so an app can draw over it or extend it without copying constants.

## 2. Blocks and the state model

The state model is `Store<S>` (`crates/state/src/store.rs:134`) plus the control protocol's
bus (`crates/core/src/protocol.rs`). Blocks plug in at four points.

| Concern | Where it lives | Block rule |
|---|---|---|
| **Document state** (notes, zones, partials) | the app's `Store` | Blocks never own document state. They read it (by key) and report edits as events or actions. |
| **View state** (viewport, scroll, hover, selection by default) | the block's entity or the app's UI store field marked `#[no_undo]` | Not undone. May persist per panel with `persist_key`. |
| **Live state** (meters, playheads, modulated values) | [`LiveCell<T>`](blocks/live-value.md) | Never in a Store, never undone, never recorded. |
| **Derived paint** (sketches, paths, ticks) | the block's cache, keyed by item id | Rebuilt only for changed items. |

**Undo groups.** One gesture is one undo step. On `GestureStep::Begin` call
`store.begin_undo_group(cx)`; write on `Update` (or preview locally); `End` calls
`end_undo_group`; `Cancel` ends and reverts. An edit and the selection change it causes go in
the same group when selection is document state ([selection](blocks/selection.md)).

**Bus paths.** A component that hosts blocks is the control; blocks are not separately
addressable. Its `ControlId` is built from its id scope (control-protocol §3). It answers the
shared actions its blocks provide, with the same code path as pointer input:

| Block | Shared action (control-protocol §5) | Snapshot field |
|---|---|---|
| selection | `Select(SelectAction { ids, mode })` | `selected` |
| viewport | `ScrollTo(Target)`, `ZoomTo(WorldRect)`, `ZoomBy`, `Fit` | visible world rect |
| virtualisation | `ScrollTo(Target)` | visible range |
| snap | none (configuration; set through the component's setter or a bound store field) | |
| gestures | none: gestures *become* domain actions (`MoveItem`, `Resize`) dispatched with `Source::Pointer` | |
| live value | none (read-only; devtools may show the last value) | |

Rows and items inside a virtualised component are addressed through the component's own
actions (control-protocol §8.6), never registered per item.

## 3. Shared conventions

Every block follows the [API conventions](../contributing/api-conventions.md), plus:

- **Builders.** `X::new(id)` for anything interactive, builder methods take `self`. A block with
  state is an entity (`XState`) plus an element `X::new(&state)`, like any Control.
- **Setters take a context.** Runtime changes are `set_*(value, cx)` on the state entity:
  `set_transform(t, cx)`, `set_snap(s, cx)`, `set_item(key, sketch, cx)`. Each compares and
  notifies only on a real change. Pure models (`Selection`, `IntervalIndex`, `Viewport`) have
  plain `&mut self` methods returning `bool` "changed".
- **Events carry `Source`.** Every event a block's state emits says where it came from
  (`Source::Pointer`, `Keyboard`, `Host`, `Script`, ... `crates/core/src/protocol.rs:244`), so a
  host can ignore its own echoes: `ViewportEvent::Changed { viewport, source }`,
  `SelectionChanged { source }`, `ScrollChange { source }`.
- **Ids are the caller's.** Items are addressed by stable keys the app chooses (`NoteId`,
  `ZoneId`, `(lane, key)`), never by index: `ItemKey = u64` for the cached canvas (shared with
  `canvas::ItemKey`); generic `K: Copy + Eq + Hash` for the pure models.
- **Orientation.** One `guiraffe_core::Orientation { Horizontal, Vertical }`
  ([orientation](blocks/orientation.md)). Every block that runs along an axis takes it
  (`VirtualList`, `Overview`, meters, strips). Radial layouts are `StripLayout::Ring`, not a
  third orientation.
- **One transform.** Surfaces consume a `ViewTransform` produced by the one `Viewport`
  ([viewport and axes](blocks/viewport-axes.md)); none keeps its own.
- **Modifiers are policy.** Which key toggles, extends or bypasses is a value
  (`SelectModifiers`, `Snap::bypass`, both `geometry::Modifier`), read live from
  `Drag::modifiers`, never hard-coded.
- **Theme only.** No pixel or colour constants: grab radii are named constants in geometry
  (`GRAB_HANDLE`, `GRAB_EDGE`); strokes are `StrokeWidth` tokens; inks are `Ink`.

## 4. Cost rules

These are gates in `guiraffe-bench` (allocation and render counts), not goals.

1. **No per-frame allocation.** An unchanged frame of any block allocates nothing. Queries
   return borrowing iterators or write into caller-owned buffers (`*_into(&mut Vec)`).
2. **Work follows change.** Changing one item among 10,000 costs about the same as among ten
   (cached canvas, plot layers, selection restyle).
3. **Render-only paths.** Values that change at frame rate (meters, playheads, live markers,
   readouts, scroll offsets) repaint without layout and without their parent rendering:
   `LiveCell` → `PaintView` ([compositing](blocks/compositing.md)).
4. **Cached paths.** Painted content is retained (`PaintRecord`); a pan translates or replays,
   a zoom re-tessellates world paths only.
5. **Notify purely.** `cx.notify(entity_id)`, never `update` to notify (conventions §6.2).
6. **Scale.** Index queries are O(log n) or O(cells touched); virtual containers build only
   entering items. Gates at 100k items.
7. **Zero cost unused.** A component that does not use a block pays nothing for it.

## 5. Status

| Block | Issue | Status | Doc |
|---|---|---|---|
| Gestures (`Gesture`, `Gestures`, `GestureExt`) | #238 | in progress (`blk-gesture`) | [gesture](blocks/gesture.md) |
| Hit testing, spatial index (`IntervalIndex`, `RectIndex`, `pick_nearest`, `HitTest`) | #239 | planned | [spatial-index](blocks/spatial-index.md) |
| Cached canvas (`CachedCanvasState`, `Sketch`, `CachedPath`, `PaintRecord`) | #240 | in progress (`blk-canvas`) | [cached-canvas](blocks/cached-canvas.md) |
| Compositing (`PaintView`, `region`, `Fused`, `Decorate`, `Layers`) | #241 | in progress (`blk-compose`); `Layers` exists (#225) | [compositing](blocks/compositing.md), [layers](layers.md) |
| Virtualisation, scrollers (`Extents`, `ScrollSync`, `VirtualList`, `VirtualGrid`, `Overview`) | #242 | planned (`RowLayout` exists inside tracks) | [virtualisation](blocks/virtualisation.md) |
| Plot paths (`Polyline`, `Polygon`, `Area`, `Bezier`) | #243 | planned (`PlotSurface` exists) | [plot-paths](blocks/plot-paths.md) |
| Live value (`LiveCell`, `LiveSet`) | #244 | planned (five ad-hoc feeds exist) | [live-value](blocks/live-value.md) |
| Viewport and axes (`Viewport`, `ViewTransform`, `Axis`, `ValueAxis`, `LogFrequency`) | #245 | planned (`Axis`, `ValueAxis` exist in timeline) | [viewport-axes](blocks/viewport-axes.md) |
| Selection (`Selection`, `SelectOp`, `SelectModifiers`) | #246 | planned | [selection](blocks/selection.md) |
| Snap (`Snap`, `Snap2`, `Grid`, `MeterMap`) | #247 | planned | [snap](blocks/snap.md) |
| Orientation, `Strip` | #248 | in progress (`blk-orient`) | [orientation](blocks/orientation.md) |
| App widgets out (Wavetable first) | #249 | waits for #240, #241 | |

Existing base pieces that are already blocks and stay: `Canvas`/`CanvasState` with accessible
`VirtualItem`s (`crates/components/src/canvas.rs:62`), `ValueControl` and `ValueStyle`,
`MeterBank`, `PlotSurface`, `Layers`, `RowLayout` (until `Extents`), DopeCurves, `BarCurveView`.

For Passage's widgets, see the [Passage guide](passage-guide.md).

## 6. Open API conflicts

Found while writing the block docs, to settle before implementation:

1. **Viewport type.** The cached canvas draft defines `Viewport { origin: Point<f32>, scale:
   Size<f32> }` and `set_viewport`. Decision (coordinator, 2026-12-01): one `Viewport`
   model in geometry; the canvas takes a `ViewTransform` through `set_transform`. The canvas
   doc and guide (`docs/guides/cached-canvas.md`) still show `set_viewport(Viewport::new(..))`.
2. **f32 vs f64 world units.** `Axis` and timeline time are f64; cached-canvas sketches are
   `Bounds<f32>`. `ViewTransform` carries an f64 origin; the canvas must make sketches relative
   to a cell origin to keep precision for long sessions (ticks past 2^24).
3. **Modifier types.** The gesture block reports `gpui::Modifiers`; selection and snap
   policies use `geometry::Modifier`/`Mods` (GPUI-free). Needs `From<gpui::Modifiers> for Mods`
   in components. `GestureModifier` (DopeSheet) and `SnapBypass` (CurveView) are both replaced.
4. **Issue references.** The cached-canvas doc says "#238's spatial index"; the spatial index is
   #239 (#238 is gestures).
5. **Overlays in two places.** `Layers` (layout, #225) and the compositing draft's `Decorate`
   (`with_underlay`/`with_overlay`) both host overlays. The compositing doc should say which a
   component uses (proposal: `Decorate` for one element, `Layers` for whole-panel input routing).
6. **`Text` in plots** takes `String` today; plot paths changes it to `SharedString` to match
   `Mark::Text`.
7. **Orientation.** #248 asks for radial where it makes sense; the orientation block keeps
   `Orientation` two-valued and puts radial in `StripLayout::Ring`. Blocks here follow that.
