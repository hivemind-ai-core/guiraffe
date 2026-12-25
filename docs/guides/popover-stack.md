# Popovers with menus and lists inside

A popover closes on a press outside it (`overlay_closable`, on by default) and on Escape. A press
on an overlay opened from inside it counts as inside, at any depth:

- a `dropdown_menu` and its submenus,
- a `Select` or `Combobox` list,
- a date picker's calendar (Kit's and `guiraffe_inputs`'),
- a context menu,
- a nested popover.

Picking an option keeps the popover open. A press outside the whole stack closes all of it.
Escape closes one level at a time: a submenu (focus back to its parent menu, the item still
highlighted), then the menu, the list or the nested popover, then the popover. Focus then
returns as for any menu (`docs/contributing/ui-ux/accessibility.md`).

So leave `overlay_closable` on. Turning it off was the workaround for nested dropdowns and menus
closing their popover; it is no longer needed.

## How it works

Each overlay registers a `guiraffe_components::kit::base::OverlayNode` when it opens and drops it when it
closes. The parent is found once, at open: the deepest open overlay whose focus is, or contains,
the focus it was opened from. Popovers and menus use a focus node on their trigger (registered each frame, never focused), so where the trigger lies decides, whatever holds focus. Each frame the overlay's surface records its hitbox
(`OverlayNode::surface`: one hitbox and one cell write, no allocation). A popover's outside-press
check asks `descendant_contains(position)`: does the press hit the surface of an overlay opened
from it? Hit testing, not bounds, so an overlay hidden under another doesn't count. Nothing else
runs per frame.

## Your own overlays

An overlay you draw yourself (`deferred(anchored()...)`) joins the stack in two steps:

```rust
// When it opens, before it takes focus:
self.overlay = Some(OverlayNode::open(&self.focus, None, window, cx));
// When it closes:
self.overlay = None;
// Where it is drawn:
deferred(anchored().child(match &self.overlay {
    Some(node) => node.surface(content).into_any_element(),
    None => content.into_any_element(),
}))
```

If it dismisses itself on outside presses, skip the dismiss when
`node.descendant_contains(event.position, window, cx)`, so overlays opened from it stay usable.
