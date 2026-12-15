# Custom controls on the cached canvas

`guiraffe_components::cached_canvas` is the block for surfaces with thousands of painted items:
a piano roll's notes and labels, markers on a clip, events on a timeline. You keep one `Sketch`
per item, by key. The canvas paints each group of items once and copies what it painted into
later frames, so a frame costs what changed, not what is shown.

| You do | The canvas does |
|---|---|
| `set_item(key, sketch)` | repaints that item's bucket (its layer and world cell), copies the rest |
| `set_item` with an equal sketch | nothing, not even a render |
| `set_transform`, any pan (snapped to whole device pixels) | moves each visible bucket's kept paint: no note painted, nothing allocated; buckets entering the overscan band paint ahead, `set_prewarm` a frame |
| `set_transform` (other scrolls, zoom) | paints the visible buckets from the kept sketches: no text shaping, no rebuild |
| nothing (a sibling re-rendered) | copies every visible bucket |

`last_stats()` tells you which happened (`buckets_painted`, `buckets_replayed`,
`buckets_culled`, `items_painted`, `lines_shaped`, `paths_built`). The tests in
`crates/components/tests/cached_canvas.rs` hold the canvas to this: one changed note among
10,000 repaints one bucket, as among 10.

Items whose sketches hold only rectangles are painted as quad batches: each run of them in a
bucket is one scene entry, drawn in item order (#277, `items_batched` and `batches_built` in
the stats). Keep labels in their own items on a layer above (`.layer(1)`) so note bodies batch;
see [quad batches](quad-batches.md).

## A piano roll

World units are the roll's own, as f64: beats across, pitch rows down. A `ViewTransform` from
the one viewport (#245) maps them to pixels; the canvas keeps no viewport of its own.

```rust
use guiraffe_gpui::{Entity, hsla, px};
use guiraffe_components::cached_canvas::{
    CachedCanvas, CachedCanvasState, Sketch, ViewTransform, WorldPoint, WorldRect,
};

struct PianoRoll {
    notes: Entity<CachedCanvasState>,
}

fn note_sketch(note: &Note) -> Sketch {
    let bounds = WorldRect::new(WorldPoint::new(note.start, 127.0 - f64::from(note.pitch)), (note.length, 1.0));
    Sketch::new()
        .rect(bounds, note.colour)
        // The label paints over its own rectangle. For labels over every rectangle, make
        // them separate items with `.layer(1)`.
        .text(bounds.origin, note.name.clone(), px(9.), hsla(0., 0., 1., 1.), Some(bounds))
}

impl PianoRoll {
    fn new(cx: &mut Context<Self>) -> Self {
        // A cell of 4 beats by 12 rows holds tens of notes.
        let notes = CachedCanvasState::with_cell((4.0, 12.0), cx);
        PianoRoll { notes }
    }

    /// After an edit: send only the notes that changed. Unchanged sketches cost nothing.
    fn sync(&mut self, changed: &[(u64, Note)], removed: &[u64], cx: &mut Context<Self>) {
        self.notes.update(cx, |notes, cx| {
            notes.set_items(changed.iter().map(|(id, n)| (*id, note_sketch(n))), cx);
            for id in removed {
                notes.remove_item(*id, cx);
            }
        });
    }

    /// Scroll and zoom (from the viewport's `transform()`): no note is rebuilt.
    fn set_view(&mut self, transform: ViewTransform, cx: &mut Context<Self>) {
        self.notes.update(cx, |notes, cx| notes.set_transform(transform, cx));
    }
}
```

Render it with `CachedCanvas::new(&self.notes).size_full()`. Keep the playhead and the hover
highlight out of it: put them in their own small view or element on top (see `Layers`), so a
moving playhead repaints a line, not the notes.

## Under your own interaction

`CachedCanvasState::paint(&state, bounds, window, cx)` paints from any paint closure. To get
hover, drags and accessible items from the interactive `Canvas`, paint the cached items in its
paint closure:

```rust
let notes = self.notes.clone();
Canvas::new("roll", &self.pointer, cx)
    .hit_test(move |p| hit_note(p))
    .paint(move |bounds, window, cx| CachedCanvasState::paint(&notes, bounds, window, cx))
```

Convert pointer positions with `state.read(cx).painted_transform().to_world((x, y))`, the
transform the canvas painted with (the set transform with its origin snapped to device pixels).

## Marks

- `Mark::Rect`: world bounds, fill, pixel corner radius and border.
- `Mark::Polygon`, `Mark::Polyline`: world points. Tessellated again only when zooming (a scroll
  reuses the triangles: `PathBuilder::build` keeps shapes it built).
- `Mark::Shape`: a `CachedPath` built once in pixels and placed at a world point. Never
  tessellated again. Use it for markers, handles and arrowheads. `CachedPath::paint_at` works
  outside the canvas too.
- `Mark::Text`: one line at a world point, shaped once per text and font and kept, optionally
  clipped to world bounds.

Text and pixel shapes are culled by their anchor point; `set_overscan` (default 64 px) should
cover the widest label that can hang into view.

## Choosing a cell

A change repaints its whole bucket, and each bucket on screen is one copy per frame. Aim for
tens to a few hundred items per cell. Items paint in layer order; within a layer, overlapping
items in different cells have no promised order, so put anything that must sit on top on a
higher layer.

## Underneath

The block is built on `gpui::PaintRecord`: `window.record_paint(&mut record, |window| ...)`
keeps a copy of what a closure painted and `window.replay_paint(&record)` puts it in the scene
again. A replay is refused (returns `false`) under another scale factor, content mask or element
opacity, and the caller paints afresh. Use it directly for any element that paints a lot and
changes little.
