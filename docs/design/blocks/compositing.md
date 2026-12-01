# Block: compositing (#241)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `Layers`, `LayersState`, `LayerRouting`, `LayerSlot`, `layer_view` | EXISTS (#225) |
| `region`, `PaintView`, `Painter`, `paint_view`, `Fused`, `Decorate`, `Decorated` | IN PROGRESS (`danielytics/blk-compose`) |
| `Layers` built on `Decorate` | IN PROGRESS (`danielytics/blk-compose`) |

Custom controls must not pay for each other's redraws. Four blocks in `guiraffe-layout`
(`src/compose/`), all built on gpui-fast's cached views and splice (`fast/splice.rs`,
`fast/patch.rs`, `fast/retained.rs`); none needs a GPUI change.

| You have | Use | A change costs |
|---|---|---|
| a view that changes on its own (a clip, a track header, a curve editor) | `region(&view)` | rendering that view; host and siblings copied |
| something that changes often at a fixed size (playhead, meter, readout, scrolling waveform) | `PaintView` + `paint_view` | one paint call; no render of anything else, no new layout node |
| many small items in many hosts (meters in mixer strips, LEDs in track rows, clip badges) | `Fused` | one view painting N items; hosts not rendered |
| a decoration on any element (selection wash, drop target, grid under a roll, focus ring) | `.with_overlay(..)` / `.with_underlay(..)` | no wrapper box, no state entity; drawn at the element's bounds |
| several independent full-size views with a switch for which takes input | `Layers` (#225): `region` views + `Decorate` + input routing | as `region` per layer |

## API

```rust
// Decoupled regions
pub struct Region;                                    // Styled; IntoElement
pub fn region<V: Render>(view: &Entity<V>) -> Region; // a cached view sized by its host

// Render-only views
pub trait Painter: 'static {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App);
}
pub struct PaintView<P: Painter>;                     // an entity
impl<P: Painter> PaintView<P> {
    pub fn new(painter: P, cx: &mut App) -> Entity<Self>;
    pub fn painter(&self) -> Ref<'_, P>;
    pub fn update<R>(&mut self, f: impl FnOnce(&mut P) -> R, cx: &mut Context<Self>) -> R; // repaints
    pub fn bounds(&self) -> Option<Bounds<Pixels>>;   // last painted, window coordinates
}
pub fn paint_view<P: Painter>(view: &Entity<PaintView<P>>) -> Region;

// Fused views: items addressed by a stable key (a track id); Fused::new(n) keys them 0..n
pub type FusedKey = u64;
#[derive(Clone)] pub struct Fused;                    // shared places of N items
pub struct FusedPlace { pub bounds: Bounds<Pixels>, pub mask: Bounds<Pixels> }
impl Fused {
    pub fn new(count: usize) -> Self;                 // keys 0..count
    pub fn keyed(keys: impl IntoIterator<Item = FusedKey>) -> Self;
    pub fn set_keys(&self, keys: impl IntoIterator<Item = FusedKey>); // resize/reorder in place
    pub fn len(&self) -> usize;  pub fn is_empty(&self) -> bool;
    pub fn index_of(&self, key: FusedKey) -> Option<usize>;
    pub fn key(&self, index: usize) -> Option<FusedKey>;
    pub fn place(&self, key: FusedKey) -> Option<FusedPlace>;
    pub fn cell(&self, key: FusedKey) -> FusedCell;   // Styled placeholder for a host
    pub fn cell_id(&self, key: FusedKey) -> ElementId; // for a custom cell element
    pub fn record(&self, key: FusedKey, global_id: &GlobalElementId,
                  bounds: Bounds<Pixels>, window: &mut Window); // from that element's prepaint
    // `paint` gets each drawn item's position in key order (see `key`) and bounds.
    pub fn paint_each(&self, window: &mut Window, paint: impl FnMut(usize, Bounds<Pixels>, &mut Window));
    pub fn painter<F: FnMut(usize, Bounds<Pixels>, &mut Window, &mut App) + 'static>(&self, paint: F)
        -> FusedPainter<F>;                           // element for the owner's render
    pub fn watch<T: 'static>(&self, cx: &mut Context<T>) -> Task<()>; // notify owner on moves
}

// MeterBank (guiraffe-components), on Fused: every meter is addressed by key
pub type MeterKey = FusedKey;
impl MeterBank {
    pub fn new(count: usize, options: MeterOptions, cx: &mut App) -> Entity<Self>; // keys 0..count
    pub fn keyed(keys: impl IntoIterator<Item = MeterKey>, options: MeterOptions, cx: &mut App)
        -> Entity<Self>;
    pub fn set_cells(&mut self, keys: impl IntoIterator<Item = MeterKey>, cx: &mut Context<Self>);
    pub fn keys(&self) -> Vec<MeterKey>;
    // feed, cell_bounds, channel_states, clipped, lufs_readout, reset_clip(Option<MeterKey>),
    // MeterCells::cell take a MeterKey; the bus action `reset_clip` takes a key.
}

// Overlays and underlays on any element
pub trait Decorate: IntoElement {                     // implemented for every IntoElement
    fn with_underlay(self, underlay: impl IntoElement) -> Decorated;
    fn with_overlay(self, overlay: impl IntoElement) -> Decorated;
}
pub struct Decorated;                                 // IntoElement
impl Decorated {
    pub fn new(child: impl IntoElement) -> Self;
    pub fn with_underlay(self, e: impl IntoElement) -> Self;
    pub fn with_overlay(self, e: impl IntoElement) -> Self;
    pub fn underlay_input(self, input: bool) -> Self; // default false: passes input through
    pub fn overlay_input(self, input: bool) -> Self;
}
```

### Semantics

- **Region**: notifying the view renders it alone, wherever it sits: a stack, a `Layers` slot, a
  `ScrollArea`, a `uniform_list` row. The host decides its size (`region(&v).w(..).h(..)`, or
  `.size_full()`); the view's content is laid out inside and never asks the host to lay out
  again. Without a size it takes no room.
- **PaintView**: renders one leaf that fills its region and calls the painter. `update` changes
  the painter and repaints; the leaf's node is reused, so nothing is laid out again (gated:
  `nodes_created`, `style_writes` and `children_writes` all 0). Painters with input read
  `bounds()` in the host's handlers, or wrap the region in an element that listens.
- **Fused**: a host places `fused.cell(i)` (styled like any element; it paints nothing and takes
  no input) or its own element that calls `record` in prepaint with id `cell_id(i)`. The owning
  view renders `fused.painter(..)` and keeps `fused.watch(cx)`. Changing items repaints the owner
  only. A cell that moves (scroll, resize, reorder) or disappears wakes the owner, which paints
  the item at its new place, or not at all, next frame. Each item is clipped as its host clips
  the cell. The owner must paint after the hosts (a later sibling or an overlay) and where no
  ancestor clips it. `MeterBank::cells` is built on it.
- **Keyed cells, resize in place**: items have stable keys. `set_keys` adds and removes items
  and reorders them; survivors keep their cells and places whatever their position, and the
  owner keeps its per-key state. `MeterBank::set_cells(keys)` does this for meters: survivors
  keep feeds, readouts, ballistics, peak hold and clip latch. Only the bank renders (gated:
  the view holding it and a sibling region render 0 times). A side-by-side bank changes width,
  so the view enclosing its region is laid out again from last frame, without rendering
  (`views_built <= 2`); a placed bank takes no room and does not. Hosts of a placed
  bank place cells for new keys themselves (adding a track renders the strip that holds it).
  Rare (user edits): `set_cells` is O(n²) in the bank size for n ≈ 256, allocating new vectors.
- **Decorated**: the child is laid out as it is. Each decoration is laid out on its own (as a
  root) at the child's bounds after the child, so a `size_full` decoration fills it, and it
  takes no room. Paint order underlay, child, overlay. A decoration passes input through by
  default (see `Window::with_input_inert`, #225): no hitbox, never hovered, occludes nothing.
  `overlay_input(true)` puts the overlay over the child for input as well. Make a decoration a
  `region` or `paint_view` to redraw it without the child.

- **Patch-safe overlays (rule)**: a `PaintView` (and so `live_view` and `pulse_view`) paints
  its painter inside a paint layer over its bounds, and `Decorated` paints each decoration inside
  a paint layer over the child's bounds. When only such an overlay changed, gpui-fast patches the
  frame into last frame: the overlay is built once and nothing else is. A bare primitive outside
  any layer takes its draw order from what it meets, so it may only move where it meets what it
  met before; a playhead or note highlight crossing other content would make the patch refuse,
  and the frame would build the overlay a second time. Painters need not add their own layer.
  Anything else that paints a moving primitive over cached content (a plain view used as an
  overlay without `Decorate`) wraps it in `window.paint_layer(bounds, ..)`. Gated:
  `bench/tests/workstation.rs`, `a_moving_overlay_over_cached_content_is_patched_and_built_once`.

## Composing with stores and other blocks

- **Store**: a store observer updates the leaf view that shows the field (`PaintView::update`,
  or a region's view notifying itself), not the panel. The panel renders once.
- **Cached canvas (#240)**: a `CachedCanvas` is a fine region content or underlay; put the
  playhead and rubber band in a `PaintView` overlay so moving them never touches its buckets.
- **Gestures (#238)**: attach gestures to the decorated child or to an `overlay_input(true)`
  overlay; a `PaintView`'s painter gets `bounds()` for hit tests.
- **Layers (#225)**: a composition, not a second overlay mechanism. **Rule:** `Decorate`
  (`with_overlay`/`with_underlay` on any element, input passes through by default) is the
  overlay primitive; use it for anything drawn over or under one element. `Layers` is
  `region()` views stacked with `Decorate`, adding only input routing between independent
  views (`set_active_layer`). `layer_view(&v)` is `region(&v).absolute().inset_0().size_full()`.
  `Layers` is implemented on `Decorate` (`danielytics/blk-compose`).

## Example: a mixer strip and a piano roll

```rust
// Owner: one fused view paints every strip's meter.
let fused = Fused::new(tracks.len());
let meters = cx.new(|cx| Meters { watch: fused.watch(cx), fused: fused.clone(), levels });
impl Render for Meters {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let levels = self.levels.clone();
        self.fused.painter(move |i, bounds, window, _| paint_meter(levels[i], bounds, window))
    }
}

// Mixer: strips are plain elements; each holds a cell. Feeding levels never renders this.
div().relative().flex()
    .children(tracks.iter().enumerate().map(|(i, t)| strip(t).child(fused.cell(i).w(px(8.)).h_full())))
    .child(region(&meters).absolute().size_full())   // after the strips

// Piano roll: notes in a cached canvas; grid underneath, playhead on top.
CachedCanvas::new(&notes).size_full()
    .with_underlay(region(&grid).size_full())
    .with_overlay(paint_view(&playhead).size_full())  // PaintView<Playhead>; moves cost a paint
```

## Cost model (gated)

| Event | Renders | Layout | Allocations (bench/tests/compose.rs) |
|---|---|---|---|
| notify a region | that view | its own content only | ≤ an isolated cached view |
| `PaintView::update` | the paint view (one leaf) | none: no node created, no style or child write | ≤ an isolated cached view |
| change a fused view's items | the owner | none | ≤ an isolated cached view, independent of N |
| a fused cell moves | host as usual; owner once next frame | as usual | — |
| `MeterBank::set_cells` (resize) | the bank only (parent 0) | the bank's own content | vectors of the new size; steady-state frames unchanged |
| draw a `Decorated` | — | child as usual + one root layout per decoration | ≤ the same in `Layers` |
| move an overlay over cached content (only it changed) | the overlay once; frame patched, never refused | none | ≤ an isolated cached view |

Render-count gates: `crates/layout/tests/compose.rs`.

## Unchanged

`Layers`, `LayersState`, `LayerRouting`, `LayerSlot` and `layer_view` keep their API
(`layer_view` returns `Region` instead of an opaque `impl IntoElement`); `Layers` is now built on
`Decorate`. `MeterBank`'s public API
is unchanged; its cells now use `Fused` inside.
