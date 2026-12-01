# Live values: `LiveCell` (#244)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.
| Item | Status |
|---|---|
| `SampleBuffer`, `MeterFeed`, `LiveFeed`, `XyLiveFeed`, `StepPlayheadFeed` (replaced) | EXISTS |
| `LiveCell`, `LiveSet` | PLANNED |
| `live_view` (readers are `PaintView`s) | PLANNED; `PaintView` IN PROGRESS (`danielytics/blk-compose`) |

Status: **planned**. Part of [building blocks](../building-blocks.md).

## 1. Problem

Five toolkit types write a value without a context and then publish a repaint of one view:

| Type | Where | Value |
|---|---|---|
| `SampleBuffer` | `crates/timeline/src/signal.rs:44` | ring of frames, versioned |
| `MeterFeed` | `crates/components/src/meter.rs:352` | levels, GR, LUFS |
| `LiveFeed` | `crates/components/src/controls/value.rs:321` | `Option<f64>` marker |
| `XyLiveFeed` | `crates/components/src/controls/xypad.rs:821` | position + trail |
| `StepPlayheadFeed` | `crates/components/src/step_grid.rs:285` | `Option<usize>` column |

Passage has a sixth, `Readout<T>` (`ui/readouts.rs:15`), which goes through `Entity::update`
and so counts as a write on gpui-fast (api-conventions §6.2). Each type reinvents
"write from anywhere, repaint one view, skip when unchanged".

## 2. What it is

```rust
// guiraffe_core::live  (GPUI types only; no widgets)

/// A value written by a host (audio callback poller, transport, analyser) and read by
/// render-only painters. Cloning shares it. Writes need no context; `publish` repaints only
/// the views that read the cell, and only if a write changed the value since the last publish.
pub struct LiveCell<T: 'static> { .. }

impl<T: PartialEq + 'static> LiveCell<T> {
    pub fn new(value: T) -> Self;
    /// Store `value`; marks dirty only if it differs. No allocation, no notify.
    pub fn set(&self, value: T);
    /// Mutate in place (rings, trails). `f` returns whether it changed anything.
    pub fn update(&self, f: impl FnOnce(&mut T) -> bool);
    /// Read during paint. Borrow is released before returning.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R;
    pub fn get(&self) -> T where T: Copy;
    pub fn version(&self) -> u64;
    /// Repaint every view that `watch`es this cell, if dirty. Call once per host frame.
    pub fn publish(&self, cx: &mut App);
    /// Register `view` as a reader. Called once when the reader is created, never in render.
    pub fn watch(&self, view: EntityId);
    pub fn unwatch(&self, view: EntityId);
}

/// Publish many cells with one call (a mixer's meters). Cells added once; `publish_all`
/// walks only the cells written since the last call.
pub struct LiveSet { .. }
impl LiveSet {
    pub fn new() -> Self;
    pub fn add<T: PartialEq + 'static>(&mut self, cell: &LiveCell<T>);
    pub fn publish_all(&self, cx: &mut App);
}
```

A reader is any render-only view: the compositing block's `PaintView` (assumed API from the
`blk-compose` branch: `PaintView::new(painter, cx)`, `trait Painter { fn paint(&mut self,
bounds, window, cx) }`) or a `Fused` cell. `LiveCell::publish` calls `cx.notify(view)` for each
watcher (pure notify, never `update`), so the painter repaints without layout and without its
parent rendering.

```rust
// guiraffe_layout::compose (convenience, owned by the compositing block)
pub fn live_view<T, P>(cell: &LiveCell<T>, paint: P, cx: &mut App) -> Entity<PaintView<LivePainter<T, P>>>
where P: Fn(&T, Bounds<Pixels>, &mut Window, &mut App) + 'static;
```

### Store, bus and undo

A `LiveCell` is **not** state: it is never in a `Store`, never undone, never recorded or
replayed, and not addressable on the bus. It shows what the engine is doing (a meter, a
playhead, a modulated value). The *parameter* a live marker decorates lives in the Store as
usual; only the effective value flows through the cell. Snapshots may include the last
published value for devtools (`Observe` reads `with`).

## 3. Composition

Mixer strip: fader = `ValueControl` with `ValueStyle::FADER` (bound to the Store); the live
fader position under automation = its `live_cell()`; the meter = `MeterBank` cell whose feed is
a `LiveCell<MeterLevels>`; the peak readout = `live_view(&peak, paint_db, cx)`. One `LiveSet`
holds every strip's cells and the host calls `publish_all` once per UI frame.

## 4. Cost model

- `set` with an equal value: a compare, nothing else.
- `publish` with nothing written: one branch per cell. With `LiveSet`: zero work for clean cells.
- A published change: one notify per watching view; the view paints, nothing lays out.
- Gates: 256 meter cells published at 60 Hz with one changed, exactly one view paints, zero
  allocations per frame; unchanged publish allocates nothing.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `SampleBuffer` (`signal.rs:44`) | `LiveCell<Ring<f32>>` (the ring type stays, as the cell's value) |
| `MeterFeed` (`meter.rs:352`) | `LiveCell<MeterLevels>` + the bank's fused cells |
| `LiveFeed` (`value.rs:321`) | `LiveCell<Option<f64>>` from `ValueControl::live_cell` |
| `XyLiveFeed` (`xypad.rs:821`) | `LiveCell<LiveTrail>` |
| `StepPlayheadFeed` (`step_grid.rs:285`) | `LiveCell<Option<usize>>` |
| Passage `Readout<T>` (`ui/readouts.rs:15`) | `live_view` over a `LiveCell<T>` |

## 6. Migration

Each `*_feed()` accessor becomes `*_cell()` returning a `LiveCell<..>`; `feed.set(v);
feed.publish(cx)` stays the same call shape. The five types are deleted. Passage replaces
`Readout::set(&entity, v, cx)` with `cell.set(v)` and one `LiveSet::publish_all` in
`feed_readouts`.
