# Thousands of overlapping rectangles: quad batches

A piano roll draws about 10,000 rectangles that overlap: grid lines, notes that run over
their neighbours, velocity stems. Painted one by one with `paint_quad`, each goes into the
scene's bounds tree on its own, so the renderer can find which of the rectangles before it
it overlaps, and the scene then sorts them by the draw orders that come out. At 10,000
overlapping rectangles that work is most of a frame (#277). `paint_layer` avoids it only for
geometry that does not overlap.

A **quad batch** is many rectangles that may overlap, painted as one scene entry. It goes
into the bounds tree once, with the box around all of its rectangles, and draws them in the
order you pushed them, each over the ones before it. Whatever you paint before the batch is
drawn below it and whatever you paint after it above it, as if the batch were one rectangle
that covers all of them. It is clipped by the content mask like any other paint and works
inside `paint_layer`, cached views, paint records and patched frames. Hit testing is yours:
keep your own index of what you drew (`RectIndex`, the `hit` blocks).

## On the cached canvas: nothing to do

The `CachedCanvas` batches on its own. In a bucket it paints, each run of items whose
sketches hold only rectangles (`Sketch::rect`) becomes one batch, in item order, so it draws
exactly what it drew before. An item with text, a path or a shape paints as before and ends
the run. `last_stats()` reports `items_batched` and `batches_built`.

So keep rectangles and labels in separate items: note bodies, grid cells and stems on one
layer, labels on a layer above (`.layer(1)`). A bucket of note bodies is then one batch.
A note whose rectangle and label sit in one sketch still works, but it is painted on its own.

## In your own paint closure: `RetainedQuads`

`guiraffe_components::RetainedQuads` keeps a batch between frames:

```rust
use guiraffe_components::RetainedQuads;

struct Roll {
    notes: Rc<RefCell<RetainedQuads>>,
    // ...
}

// After an edit, a selection change, a scroll or a zoom:
self.notes.borrow_mut().invalidate();
cx.notify();

// In the canvas's paint closure, `|p|`: push in window pixels for a canvas at that origin.
let origin = p.bounds().origin;
notes.borrow_mut().paint(p, origin, |quads| {
    for line in grid_lines(&view) {
        quads.fill(line, grid_colour);
    }
    for note in visible_notes(&view) {
        quads.push(quad(note.bounds, px(2.), note.fill, px(1.), note.border, BorderStyle::Solid));
    }
});
```

`paint` copies what was built when nothing was invalidated and the scale factor, clip and
opacity are the ones it was built under. If layout moved the canvas (its origin differs from
the one it was built at) by whole device pixels, the kept rectangles are moved with it, without
calling your closure; otherwise it calls your closure and builds again.
Building again refills the buffer from the build before, so neither path allocates. Push in
window pixels; bounds and border widths are snapped to device pixels as `paint_quad` snaps
them. A border-only rectangle is drawn whole rather than split into strips.

In a painter without `RetainedQuads`, use `PaintContext::build_quad_batch(&mut QuadBatch, origin, |builder| ...)`
and `PaintContext::paint_quad_batch(&mut QuadBatch, origin) -> bool` (false when it must be built again).

## What it costs

| 10,000 quads, one frame | One by one | Batched |
|---|---|---|
| Scene entries | one per quad | one |
| Bounds tree insertions | one per quad | one |
| Draw orders to sort | up to one per quad | one |
| Work per quad | paint, insert, sort, gather | one copy into the scene |
| Allocations | GPUI's frame | GPUI's frame |

Measured numbers are in `docs/performance.md` (quad batches). The workloads are
`quads-10k-{click,zoom,marquee,steady}-{one-by-one,batched}` in `guiraffe-bench`
(wall clock with `run`, instruction counts with the `instructions` bench), and
`bench/tests/quad_batch.rs` holds the batched frames to GPUI's own allocations.

## Where the batch sits in the frame

Each rectangle is a plain quad in the scene's quad list, so the GPU renderer and lavapipe
draw it with the same instanced quad pipeline as any quad: one draw call for the run. The
goldens `quad_batch_*` in `crates/goldens` show a batch of overlapping rectangles between a
panel below and a badge above, clipped.

Scroll layers look at their content primitive by primitive (tiles, overlays), so a batch
painted inside a scrolling `div` that is composited as a layer is kept there as a layer of
quads: correct, but without the saving. Moving a recorded batch (a cached-canvas pan) moves
its quads into a buffer kept with the record, without allocating.
