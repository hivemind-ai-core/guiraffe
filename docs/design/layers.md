# Layers: underlay, content, overlay (#225)

A component that stacks independently drawn layers in the same bounds and picks which one takes
input. Passage's case: a piano roll is the content; note dynamics (pitch bends, swing) are curves
on an overlay. In *informational* mode the overlay only shows and the piano roll takes input; in
*editing* mode the overlay takes input and the piano roll does not.

Requirements (from the issue):

1. A toggle picks which layer receives pointer and keyboard input; the others pass input through.
2. Redrawing or notifying one layer does not re-render the others.

## API (`guiraffe-layout`)

```rust
let state = LayersState::new(cx); // Entity<LayersState>, content active
state.update(cx, |s, _| s.set_layer_focus(LayerSlot::Content, roll_focus.clone()));
state.update(cx, |s, _| s.set_layer_focus(LayerSlot::Overlay, curves_focus.clone()));

// in render
Layers::new(&state)
    .size_full()
    .content(layer_view(&piano_roll))   // a cached view: notifies stay inside it
    .overlay(layer_view(&curves))
    .underlay(grid_lines)               // or any element

// editing mode
state.update(cx, |s, cx| s.set_active_layer(LayerSlot::Overlay, window, cx));
```

- `LayerSlot::{Underlay, Content, Overlay}`, painted bottom to top.
- `Layers::new(&state)` with `.underlay(..)`, `.content(..)`, `.overlay(..)` or `.slot(slot, ..)`;
  each takes any element. `Layers` is `Styled`: the content layer is the box styled so, and the
  underlay and overlay are its `Decorate` decorations, each a `size_full` box laid out at its
  bounds (#241).
- `layer_view(&entity)` turns a view into a `region` (a cached view) filling its layer. Use it for any layer
  that is redrawn on its own; that is what makes requirement 2 hold.
- `LayersState` (a Control's state entity): `set_active_layer`, `active_layer`, `routing`,
  `set_layer_focus`, `layer_focus`, `set_receives_input`. It emits
  `LayersEvent::ActiveChanged(slot)`.
- `LayerRouting` is the pure model (which layers take input), unit-tested without a window.
- Passthrough: by default every layer but the active one passes input through.
  `set_receives_input(slot, true)` lets a passive layer take pointer input as well (it does not
  get focus).

## Layers is a composition (#241)

**Rule:** `Decorate` (`with_overlay`/`with_underlay` on any element, input passes through by
default; see [blocks/compositing.md](blocks/compositing.md)) is the overlay primitive; use it for
anything drawn over or under one element. `Layers` is `region()` views stacked with `Decorate`,
adding only input routing between independent views (`set_active_layer`) and per-layer focus.
It is implemented that way: the content is the child, the underlay and overlay its decorations,
each layer's input set from `LayerRouting`.

## Input routing

An inactive layer is laid out, prepainted and painted inside `Window::with_input_inert(true, ..)`,
a small addition to the vendored GPUI (see `docs/gpui-fork.md`). Inside that scope:

- `insert_hitbox` stores no hitbox. It returns a hitbox with the reserved id `HitboxId::INERT`,
  which is never in a hit test. So the layer's elements are never hovered, their mouse listeners
  (which check `is_hovered`) never fire, and the layer **occludes nothing**: an `.occlude()` in an
  inactive overlay does not block the content under it.
- A `track_focus` element is no tab stop, so Tab cannot walk into an inactive layer.
- Painting is unchanged: an inactive layer looks the same.

Keyboard input follows focus. `set_active_layer` moves focus to the new layer's focus handle when
focus was in one of the layers, or nowhere. A layer's handle is its own box's handle by default;
`set_layer_focus` replaces it with the layer view's own handle (the piano roll's), so keys reach
that view's handlers. Focus elsewhere in the app is left alone. Since the inactive layers are
siblings of the active one, not ancestors, their key handlers are never on the dispatch path.

The flag is part of what a retained subtree was drawn in (its `RetainedContext`, beside the
content mask and text style), so a cached view drawn active is drawn again, not copied, once it
is inert, and the other way round, nested cached views included. The splice's `Rebuild` and gap
state carry it too, so a view rebuilt on its own is rebuilt in the state it was laid out in.

### Why not without a GPUI change

- **Content-mask trick** (prepaint the inactive layer under an empty content mask so its hitboxes
  never contain the pointer): elements cull against the content mask in prepaint (lists, text),
  so the layer would also stop drawing.
- **Occluder ordering** (prepaint inactive layers first, then a `BlockMouse` hitbox, then the
  active layer, while painting in visual order): it hides the inactive layers, but also
  everything behind the `Layers` box, ancestors' handlers included.
- **Asking each layer view to stop listening** (pass "inactive" in): every layer view must
  implement it, and the arbitrary-element slots cannot.
- **Composition surfaces** (`with_composition_surface`): built for native views between GPUI's
  base and overlay surfaces; far heavier than a flag and no input exclusion.

## Spike: does requirement 2 hold with today's GPUI?

Yes, without any change. `crates/layout/tests/cached_layer_isolation.rs` stacks three cached views
(`AnyView::cached`, absolute, filling a host) and notifies each in turn: only the notified view
re-renders (render counters), the host does not, the frame builds exactly one view
(`LayoutStats::views_built == 1`, the splice/patch of `fast/splice.rs` and `fast/patch.rs`), and
the spliced frame's quads equal a full redraw's (`set_view_retention(false)`). The #214 fix is not
involved (no deferred draws), and the layers are siblings, so none is an ancestor that would be
rebuilt.

`crates/layout/tests/layers.rs` repeats this through `Layers` for every layer, in both modes.
A first version re-rendered an inactive layer twice per notify: its inert hitboxes took fresh
ids, so the rebuilt view never matched its old shape and the patch fell back. Inert hitboxes now
share one reserved id, and the flag is set during layout too, so a rebuilt view is patched like
any other.

## Costs

- A notify on one layer: what notifying the same cached view alone costs. Gated in
  `bench/tests/layers.rs` (overlay notify ≤ an isolated cached view; both 10 allocations today),
  with the content and with the overlay active.
- Per frame: one `div` per layer (the content's is the `Layers` box itself), a scope element for
  the content, and one root layout per decoration (#241), no clip (no clipping container;
  see #221), no extra hitbox for the inactive layers. An inactive layer's hitboxes cost nothing.
- Switching the active layer re-renders the host that renders `Layers` (it reads the state) and
  draws again the layers whose input changed. Switching is rare (a mode toggle).

## Limits

- A deferred draw (a popover, a menu) opened from inside an inactive layer is drawn later,
  outside the scope, and takes input. Close such popovers when switching layers.
- Scroll wheel events go by hitboxes too, so an inactive layer does not scroll.
- Layers share bounds; a layer that needs its own clip adds it itself.
