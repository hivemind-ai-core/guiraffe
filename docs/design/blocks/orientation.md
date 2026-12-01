# Block: orientation-generic base controls and `Strip` (#248)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `Orientation` in `guiraffe_core`, the control audit, `Strip`, `StripLayout::Ring` | IN PROGRESS (`danielytics/blk-orient`) |
| `SegmentedStyle::orientation`, `ValueStyle` orientation, `Divider` | EXISTS |

Decision (foreman, 2026-12-01): `Orientation` is only `Horizontal` or `Vertical`. Radial is a
strip layout (`StripLayout::Ring`), never an orientation.

Part of the building-blocks plan (#237). Apps should never need to ask for "X, but
vertical": every base control takes one `Orientation`, and `Strip` arranges arbitrary
controls in a row, column or ring.

## One orientation type

```rust
// guiraffe_core (re-exported as guiraffe_components::Orientation and guiraffe_layout::Orientation)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Orientation { #[default] Horizontal, Vertical }
impl Orientation {
    pub fn is_vertical(self) -> bool;
    pub fn axis(self) -> gpui::Axis;   // the axis items flow along
    pub fn cross(self) -> Self;
}
```

Audit (which control takes it, and how):

| Control | Orientation |
|---|---|
| `SegmentedControl` (tabs, segments, chips) | `SegmentedStyle::orientation` (#235) |
| `ValueControl` (knob/slider/fader/number) | `ValueStyle` (#231) |
| `Meter`, `MeterBank` | `MeterOptions::orientation` (default vertical) |
| `ProgressRail` (steppers, timelines) | `ProgressRailStyle::orientation` |
| `Divider` | `.orientation(..)` / `Divider::vertical()` |
| `Splitter` | `.orientation(..)` (was `.axis(SplitterAxis)`) |
| `OverflowRow` | `.axis(orientation.axis())` |
| `RangeSlider` | **new** `set_orientation` (vertical: bottom→top, Up/Down keys) |
| `ChipGroup` | **new** `set_orientation` (vertical: one column) |
| toolbars, button groups, icon strips, radial menus | **new** `Strip` |
| `SpeedDial` | `DialLayout::{Vertical, Horizontal, Radial}` (unchanged) |
| `RingProgress` | radial by nature |

## `Strip`

```rust
pub enum StripLayout { Line(Orientation), Ring(Ring) }          // Default: Line(Horizontal)
pub struct Ring { pub radius: f32, pub cell: f32, pub start_degrees: f32,
                  pub sweep_degrees: f32, pub clockwise: bool }  // Ring::FULL; is_full(); extent()
pub enum StripAlign { Start, #[default] Center, End, Stretch }   // cross axis

pub struct StripItem;   // one entry
impl StripItem {
    pub fn new(label: impl Into<SharedString>, element: impl IntoElement) -> Self;
    pub fn icon(self, IconName) -> Self;            // overflow menu icon
    pub fn disabled(self, bool) -> Self;            // greyed in the menu, skipped by keys
    pub fn focus(self, FocusHandle) -> Self;        // arrow keys move focus here
    pub fn control(self, ControlId) -> Self;        // menu activates a bus control
    pub fn on_activate(self, impl Fn(Source, &mut Window, &mut App) + 'static) -> Self;
}

#[derive(IntoElement)] pub struct Strip;            // RenderOnce, Styled
impl Strip {
    pub fn new(id: impl Into<ElementId>) -> Self;
    pub fn orientation(self, Orientation) -> Self;  // = layout(Line(o))
    pub fn layout(self, StripLayout) -> Self;
    pub fn align(self, StripAlign) -> Self;
    pub fn size(self, Size) -> Self;                // "…" size and default gap
    pub fn spacing(self, f32) -> Self;
    pub fn overflow(self, bool) -> Self;            // lines only; ring shows all
    pub fn item(self, StripItem) -> Self;
    pub fn items(self, impl IntoIterator<Item = StripItem>) -> Self;
}

// Pure logic, unit-tested:
pub enum StripKey { Arrow(Arrow), Home, End }       // StripKey::parse("left")
pub fn strip_step(layout: StripLayout, key: StripKey, current: Option<usize>,
                  enabled: &[bool]) -> Option<usize>;
pub fn ring_offsets(ring: Ring, count: usize) -> impl Iterator<Item = (f32, f32)>;
```

Keys: with focus inside an item that has a `focus` handle, the arrows along a line step
(Left/Right in a row, Up/Down in a column, no wrap); the cross arrows are left to the item
(a slider in a toolbar keeps them). On a ring Right/Down go to the next item, Left/Up to the
previous, wrapping on a full ring. Home/End go to the ends. Disabled and overflow-hidden
items are skipped.

## Composing with state

`Strip` holds no app state: items are the app's own controls (entities bound to a `Store`,
`ValueControl`s, `ToggleControl`s, buttons). Its only state is the overflow split, kept in
window element state under the strip's `id`. A hidden item that is a bus control stays on
the `ActionBus`, so commands, scripts and shortcuts still reach it.

```rust
// A mixer channel strip in Passage: a column of mute/solo toggles, a fader, a pan knob.
Strip::new(("channel", ch))
    .orientation(Orientation::Vertical)
    .align(StripAlign::Center)
    .spacing(4.)
    .item(StripItem::new("Mute", mute.clone()).focus(mute.focus_handle(cx)).control(mute_id))
    .item(StripItem::new("Solo", solo.clone()).focus(solo.focus_handle(cx)).control(solo_id))
    .item(StripItem::new("Pan", pan.clone()).focus(pan.focus_handle(cx)))
    .item(StripItem::new("Volume", fader.clone()).focus(fader.focus_handle(cx)))

// A piano-roll tool palette: a vertical column that overflows into "…".
Strip::new("piano-tools").orientation(Orientation::Vertical).overflow(true).items(tools)

// A radial quick menu around the pointer.
Strip::new("quick").layout(StripLayout::Ring(Ring { radius: 48., ..Ring::FULL })).items(actions)
```

## Cost

- Building a strip allocates its item list and one small `Rc<[Option<FocusHandle>]>` per
  render (as many as items); no per-frame work beyond its children.
- Lines without overflow are a plain flex div. Overflow lines reuse `OverflowRow`: a
  resize changes only what is painted and re-renders nothing.
- Rings place items by arithmetic in fixed-size cells: no measuring pass.
- A key press allocates one `Vec<bool>` of item count; nothing allocates without input.

## Unchanged

`SegmentedControl`, `ValueControl`, `Meter`, `ProgressRail`, `SpeedDial`, `OverflowRow`,
`OverflowSplit` and `overflow_split` keep their API. Breaking: `OverflowToolbar`/`ToolbarItem`
→ `Strip`/`StripItem`; `DividerOrientation`/`SplitterAxis` → `Orientation`;
`Splitter::axis` → `Splitter::orientation` (see CHANGELOG 0.3.0 Changed).
