# Migrating to the one ValueControl (0.3, #231)

`KnobControl`, `NumberFieldControl` and `SliderControl` (horizontal slider and vertical fader)
are now one control: `ValueControl`, whose look and drag come from a `ValueStyle`. The style
is plain data with `const` presets; start from one and override any field:

```rust
use guiraffe_components::controls::{ValueControl, ValueStyle};

let knob = ValueControl::new().mapping(cutoff).build(window, cx); // KNOB is the default
let fader = ValueControl::new()
    .style(ValueStyle { length: Some(140.), ..ValueStyle::FADER })
    .build(window, cx);
```

| Preset | Was | Drag |
|---|---|---|
| `KNOB` | `KnobControl` | relative, vertical, 200 px for the range |
| `SLIDER` | `SliderControl` | absolute: the press jumps to the pointer |
| `FADER` | `SliderControl::vertical()` | relative: a press on the cap never jumps |
| `NUMBER_FIELD` | `NumberFieldControl` | relative, up or right |

There are no deprecated aliases: the old names are gone. The slider no longer wraps the kit
`SliderState`; it paints its own track with the knob's drag model and gestures.

## Old call → new call

### Types and events

| Old | New |
|---|---|
| `KnobControl`, `NumberFieldControl`, `SliderControl` | `ValueControl` |
| `KnobBuilder`, `NumberFieldBuilder`, `SliderBuilder` | `ValueBuilder` |
| `ParamEvent` | `ValueEvent` (same variants) |
| `SliderControlEvent::Changed(f32, Source)` | `ValueEvent::Changed(f64, Source)` |
| `ParamAction`, `SliderAction` | `ValueAction` (`Set(f64)`) |
| `KnobLiveFeed` | `live_cell(cx)`, a `LiveCell<Option<f64>>` (sliders and faders have one too; #244) |
| `ui!` binding of a slider (`f32`) | `f64`, like knobs and fields: make the store field `f64` |

### Knob

| Old | New |
|---|---|
| `KnobControl::new()` | `ValueControl::new()` |
| `.diameter(px)` | `.style(ValueStyle { length: Some(px), ..ValueStyle::KNOB })` |
| `.compact(b)` | `.style(ValueStyle { compact: b, ..ValueStyle::KNOB })` |
| `k.is_compact()` | `k.style().compact` |
| everything else (`modulation`, `modulation_arcs`, `value_ink`, `set_live`, …) | unchanged (`live_feed` became `live_cell`, #244) |

### Number field

| Old | New |
|---|---|
| `NumberFieldControl::new()` | `ValueControl::new().style(ValueStyle::NUMBER_FIELD)` |
| `.size(s)` / `f.size()` | `.style(ValueStyle { size: s, ..ValueStyle::NUMBER_FIELD })` / `f.style().size` |
| `.default_value(v)` (reset on Alt- or Ctrl-click) | `.reset_value(v)`; the reset is Control-click |
| `f.reset_value()` → `Option<f64>` | `f.reset_value()` → `f64` (the mapping's default unless set) |
| `begin_entry`, `editing`, `error`, `entry` | unchanged |

Behaviour: Alt/Option-drag is now a fine drag (as on knobs, #223), and Control-click resets
even without `.reset_value(..)` (to the mapping's default). Double-click still opens typed
entry.

### Slider and fader

| Old | New |
|---|---|
| `SliderControl::new()` | `ValueControl::new().style(ValueStyle::SLIDER)` |
| `.vertical()` | `.style(ValueStyle::FADER)` |
| `.length(px)` | `ValueStyle { length: Some(px), .. }` |
| `.range(min, max)` (f32) | `.range(min, max)` (f64, a linear `ValueMap`) |
| `.step(s)` | `.mapping(ValueMap::new(min, max).step(s))` |
| `.value(f32)`, `.reset_value(f32)`, `set_value(f32, cx)` | the same with `f64` |
| `s.value()` → `f32`, `s.value_f64()` | `s.value()` → `f64` |
| `s.state()` (the kit `SliderState`) | gone; read `value()`, `shown()`, drive it through the bus |

Behaviour: a slider drag now previews and commits once on release (one undo step), as a knob
does, instead of emitting `Changed` on every move. Hosts that follow a drag live observe the
control and read `shown()`. A `range` slider's writes now snap to its mapping's step like
any mapped control (the 0.2 clamp-only mode is gone). The default mapping is
`ValueMap::default()` (`0..=1`), not `0..=100` step 1. A fader is relative by default; use
`ValueStyle { drag: ValueDrag::Absolute, ..ValueStyle::FADER }` for the old jump-on-press.
