# Plot handles and point-anchored popovers (#280)

Status: **EXISTS** (branch `plot-handles-280`). Part of [building blocks](../building-blocks.md).

Editable plots (EQ bands, a filter cutoff, envelope corners, LFO points) share one handle
block instead of positioning a `div` and a `FocusHandle` per handle.

## Pieces

| Piece | Where |
|---|---|
| `PlotHandlesState` (Control and view), `PlotHandle`, `PlotHandleEvent` | `guiraffe_timeline::plot_handles` |
| Pure parts: `HandleDrag`, `handle_click`, `handle_key`, `reading_order`, `plot_transform` | same module |
| `Popover::anchor_point(Point)`: a popover with no trigger, anchored to a point | `guiraffe_gpui::component::popover` |
| `CanvasState::set_focus_indicator(FocusIndicator)`, `focus_ring_visible` | `guiraffe_components::canvas` |
| `Ink::resolve_hsla` / `Tint::resolve_hsla` (an ink on a `SurfaceKind`) | `guiraffe_timeline::plot` |
| `Size::handle()` / `Size::handle_hover()` (diameters at rest / hovered) | `guiraffe_core::Size` |

## Model

- The host owns the values. It writes `PlotHandle { key, at, label, value, ink, role }` with
  `set_handles` (positions in world units: the plot's axis coordinates, so on a log-frequency
  axis the axis coordinate, not hertz) and the plot's axes with `set_plot(&plot)`.
- The handles paint as one layer on a `Canvas` over the plot: no element per handle, hit tests
  against the centres (radius `Size::handle_hover() / 2`), a hover halo, and a round focus ring
  drawn by GUIraffe only on keyboard focus (focus-visible).
- Gestures are the value controls' `GesturePreset::Unified`: drag (`Begin`, `Move`, `End`),
  Shift fine with re-anchoring, Alt-drag the secondary axis (`Secondary { offset }`), Ctrl- or
  Alt-click `Reset` at release, double-click / Enter / bus `activate` `TypeValue`, wheel `Wheel`,
  arrows `Step`, right-click / Menu key `ContextMenu`, Escape `Cancel { start }`.
- One drag is one undo step: open a group on `Begin`, write on `Move` / `Secondary`, close on
  `End`, restore `start` (or undo) on `Cancel`.
- The plot is one tab stop. Tab into it lands on the first handle (left to right by x); Tab and
  Shift+Tab walk the handles and leave at the ends. Each handle is an accessibility node (role
  `Slider` by default, its label and value) and a bus item at `<path>/<key>`
  (`register(path)`).

- Raw pointer events for a host's own behaviour: `Press` on the press frame (a handle or the
  empty plot), `Click` at a release that did not drag, `AreaDrag { key, phase }` for every
  drag that is not a left drag on an enabled handle (the empty plot, a right drag; Escape sends
  `Cancel`), `PressCancel` when Escape ends a press below the drag threshold, `Hover { key }`
  when the hovered handle changes.
- **Every `Press` ends in exactly one terminal event:** `Click`, `Begin`…`End`/`Cancel`,
  `AreaDrag` `Begin`…`End`/`Cancel`, or `PressCancel`. The same holds for `CanvasEvent`
  (`Press` → `Click` | `DragBegin`…`DragEnd`/`DragCancel` | `PressCancel`) and `GestureStep`.
- Per handle: `size(Size)`, `style(HandleStyle::Hollow)`, `tooltip(text)` (the kit tooltip
  above the hovered handle) and `lock(AxisLock::LockY)` (horizontal only) or `LockX`.
- `set_fine(true)`: a persistent fine mode for drags, wheel and arrows. `set_wheel_line_px(px)`
  (20 by default). Home and End propagate to the host (`CanvasState::set_jump_keys(false)`).
- A controlled `Popover` (`open` + `on_open_change`) may be rendered only while open: when the
  host stops rendering it, it hands focus back as a close would (#284).

## Usage

```rust
let handles = PlotHandlesState::new(&plot, cx);
cx.subscribe(&handles, |this, _, e, cx| match e {
    PlotHandleEvent::Begin { .. } => this.store.begin_undo_group(),
    PlotHandleEvent::Move { key, at, .. } => this.set_band(*key, *at, cx),
    PlotHandleEvent::End { .. } => this.store.end_undo_group(),
    PlotHandleEvent::Cancel { key, start } => this.set_band(*key, *start, cx),
    PlotHandleEvent::TypeValue { key } => { this.editing = Some(*key); cx.notify() }
    _ => {}
}).detach();

// render: the plot, the handles over it, and the typed-value popover at the handle.
div().relative().size_full()
    .child(plot.element(theme, false, 1., 0.))
    .child(self.handles.clone())
    .when_some(self.editing.and_then(|k| self.handles.read(cx).anchor(k)), |d, at| {
        d.child(Popover::new("type-value").anchor_point(at).open(true)
            .on_open_change(/* false: editing = None */)
            .content(/* Freq, Gain, Q fields */))
    })
```

The popover closes on Escape or a press outside it; presses on its Select lists and menus
count as inside (#279). Focus returns to the plot, still on the handle.

## Performance notes

- An open popover checks once per render whether focus is inside it (a dispatch-path walk).
- A tooltip builds the kit `Tooltip` view on each render of the handles while it shows.

- Hover and focus changes re-render only the handles' view, never the host.
- A frame paints a few quads per handle; the per-render `Mark` list is built only when the view
  renders (a handle write, hover, focus), not per frame.
- A resize moves every centre: hit testing updates in the paint, the accessibility nodes one
  deferred update later.
- `set_handles` diffs (no notify when unchanged); lookups are linear in the handle count,
  sized for tens of handles, not thousands.
