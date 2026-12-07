# Parameters: value controls and value mapping

> **Provisional (0.3.1).** Built for Passage's device cards. The names can still change
> before 0.4.

One `ValueControl` draws a knob, a slider, a fader or a number field, chosen by its
`ValueStyle`. Every look shares one value mapping, so a cutoff reads, drags, steps and parses
the same way in all of them. (Before #231 these were `KnobControl`, `SliderControl` and
`NumberFieldControl`; see the [migration guide](value-control-migration.md).)

## Value mapping

```rust
use guiraffe_components::mapping::{Curve, Unit, ValueMap};

let cutoff = ValueMap::new(20.0, 20_000.0)
    .curve(Curve::Log)        // equal travel, equal ratio
    .unit(Unit::Hertz)        // 440 Hz, 1.25 kHz
    .default_to(1_000.0);     // double-click and reset return here
let pan = ValueMap::new(-1.0, 1.0).bipolar(true).decimals(2);
let semitones = ValueMap::new(-24.0, 24.0).step(1.0).unit(Unit::Semitones);
```

| Part | What it does |
|---|---|
| `Curve::Linear`, `Curve::Log`, `Curve::Exp(k)` | How travel maps to the value. `Log` needs a positive range; one that touches zero falls back to linear. |
| `.step(s)` | Values snap to multiples of `s` from `min`. It is also the keyboard and `increment` step. Without it, a step is a hundredth of the travel (a thousandth when fine). |
| `.default_to(v)` | The reset value. |
| `.unit(u)` | Formatting and the suffixes typed entry accepts. |
| `.decimals(n)` | Fixed precision instead of the unit's adaptive one. |
| `.bipolar(true)` | Centred: the value arc grows from the centre (0, or mid-travel) and drags detent there. |

Units:

| `Unit` | Shows | Typed entry |
|---|---|---|
| `Hertz` | `440 Hz`, `1.25 kHz` | `440`, `880 Hz`, `2.5k`, `2.5 kHz` |
| `Seconds` | `250 ms`, `1.5 s` | `0.25`, `250 ms`, `1.5 s` |
| `Decibels` | `-6.0 dB`, `+3.0 dB`, `-inf dB` (at `min <= -96`) | `-6`, `-6 dB`, `-inf` |
| `Percent` (value `0..=1`) | `50%` | `50%`, `50`, `0.5` |
| `Semitones` | `+7 st` | `7`, `+7 st` |
| `Note` (MIDI number) | `C4`, `F#3` | `C4`, `F#3`, `Db5`, `60` |
| `None` | `0.75` | a number |

Typed entry is clamped and snapped like any write. Text that is not a number, or a suffix
the unit doesn't know, is a `ParseError`.

`ValueMapping` is the trait behind `ValueMap`. Implement it for a custom scale (a table of
detents, a tempo-synced rate) and pass it with `.mapping(…)`.

## ValueControl and its styles

```rust
use guiraffe_components::controls::{ValueControl, ValueStyle};

let knob = ValueControl::new()
    .mapping(cutoff)
    .label("Cutoff")            // read as "Cutoff: 1.25 kHz"
    .modulation(Some((400.0, 4_000.0)))
    .style(ValueStyle { length: Some(48.), ..ValueStyle::KNOB })
    .path("synth/filter/cutoff")
    .build(window, cx);
let fader = ValueControl::new()
    .mapping(ValueMap::new(-60.0, 6.0).unit(Unit::Decibels).default_to(0.0))
    .style(ValueStyle { length: Some(140.), ..ValueStyle::FADER })
    .build(window, cx);
let field = ValueControl::new().mapping(cutoff).style(ValueStyle::NUMBER_FIELD).build(window, cx);
```

`ValueStyle` is plain data with `const` presets; start from one and override any field.

| Preset | `look` | `orientation` | `drag` | Shows |
|---|---|---|---|---|
| `KNOB` (the default) | `Knob` | – | `Relative` (200 px vertical) | dial and value |
| `SLIDER` | `Slider` | `Horizontal` | `Absolute` (the press jumps) | track (`compact`) |
| `FADER` | `Slider` | `Vertical` | `Relative` (the cap never jumps) | track (`compact`) |
| `NUMBER_FIELD` | `Field` | – | `Relative` (up or right) | value, typed entry |

Fields: `length` (a knob's diameter, default 40 px; a slider's length, default: fill the
parent; a field's minimum width), `show_mod_arcs`, `compact` (hide the value text; a compact
knob shows it in a tooltip and above the dial while dragging) and `size` (a field's `Xs`,
`Sm`, `Md` control size). `set_style` changes it at run time.

`appearance` (a `ValueAppearance`, `ValueAppearance::DEFAULT` in every preset) holds the
finer look. Each field is independent; none changes the value's hit geometry or the
accessible name and value:

| Field | Effect |
|---|---|
| `value_arc` | `Always`, or `Interactive`: the value arc (a slider's fill) shows on hover, during a drag or typed entry, and while modulation shows. Pointer, thumb and track always show. |
| `caption` | `Hidden`, or the label as text `Above` (before) or `Below` (after) the dial or track. |
| `readout` | `false` hides the value text for good (a host's own value cell); `compact` instead shows it while dragging and in a tooltip. |
| `mod_width` | Modulation ring or lane stroke, and the range's stroke, in px. Rings are hit-tested where they paint. |
| `live_radius`, `live_ring` | The live dot's radius, and whether a knob's dot rides the value arc or modulation ring `i` (`LiveRing::Modulation(i)`). It still paints alone. |
| `track`, `thumb`, `thumb_radius` | A slider's rail thickness, `Raised` or `Solid` thumb, and painted thumb radius (at most the hit size). |

```rust
let knob = ValueStyle {
    appearance: ValueAppearance {
        value_arc: ValueArc::Interactive,
        caption: ValueCaption::Above,
        readout: false,
        mod_width: Some(2.0),
        live_radius: Some(2.0), // a 4 px dot
        live_ring: LiveRing::Modulation(0),
        ..ValueAppearance::DEFAULT
    },
    ..ValueStyle::KNOB
};
```

In every look:

- A drag previews locally (`preview()`, `shown()`) and commits one `set_value` in a
  `dispatch_batch` on release, so it is one undo step. Hosts that follow a drag live (a fader
  driving audio) observe the control and read `shown()`.
- (Classic preset; see [Gesture presets](#gesture-presets) for Unified.) Shift or
  Alt/Option drags at a tenth of the speed; changing the modifier mid-drag never jumps.
  Control-click resets to `.reset_value(v)` (the mapping's default unless set), and
  so does a double-click, except on a field, where a double-click opens typed entry.
- The arrow keys step (Shift for fine), Home and End go to the ends, the wheel steps knobs
  and sliders.
- Bipolar mappings draw from the centre and detent there (a fine drag skips the detent).
- `modulation` draws the range (an outer arc, a band beside the track, a field's underline);
  per-route `ModArc`s are rings round a knob and lanes beside a track. Alt- or Control-drag
  on one emits `ValueEvent::ModDepth` (then `ModDepthEnd`), a right-click `ModContext`.
- `live_cell(cx)` gives a `LiveCell<Option<f64>>` (parameter units): writing it from any
  thread, the audio callback included, repaints only the live marker once per frame, never
  the control or its parents.
- `ValueEvent::Hover(bool)` reports the pointer entering and leaving (`hovered()` reads it),
  beside the built-in tooltip and without touching the press, capture or drag: subscribe
  to it for a hint line instead of wrapping the control in a second hover listener. Arrow
  keys keep a hovered control hovered.
- Knobs and sliders are `Slider`s to assistive technology, a field a `SpinButton`, with a
  numeric value, min, max and the formatted text. The bus snapshot's label is
  `Cutoff: 1.25 kHz`.

A field shows the formatted value. Double-click or Enter opens typed entry, which parses
through the mapping. Enter commits. Text that doesn't parse keeps entry open, with `error()`
saying why.

### Gesture presets

The gestures above are `GesturePreset::Classic`, the default. A host opts a control into
`GesturePreset::Unified` (#258) with `.gesture_preset(GesturePreset::Unified)` on
`ValueControl::new()` or `XyPadControl::new()` (or `set_gesture_preset` later). The same
policy then holds on knobs, sliders, faders, fields and XY pads:

| Gesture | Unified |
|---|---|
| Shift-drag, Alt/Option-drag | fine (a tenth), relative from the current value; a slider never jumps; changing the modifier mid-drag changes speed without a jump |
| Shift-wheel, Shift-arrow | a fine step (the mapping's fine step) |
| Plain click | changes nothing and commits nothing: an absolute slider's or pad's jump to the pointer waits until the pointer moves past `CLICK_SLOP` |
| Control-click | reset to `.reset_value` (pad: `.reset_value(x, y)`), one commit |
| Alt/Option-click | reset, recognised at release: moved more than `CLICK_SLOP` (4 px) it is a fine drag |
| Double-click, Enter | typed entry in every look (a pad: X and Y inputs), parsed by the mapping; Enter or blur commits once, Escape cancels; double-click never resets |
| Right-click | a menu: Reset, Type value, then the host's `.menu_items(..)` (a Control-click that arrives as a secondary click opens it too) |

Modulation arcs keep their own gestures first, a disabled control ignores all of these, and
every gesture uses the control's focus, preview and commit path. `reset_to_default`,
`begin_entry` and `cancel_entry` are the same actions for host code. The pure policy is
`press_intent`, `click_resets`, `wheel_fine` and `RelativeDrag` in `controls`.
A Unified control is observed for mounted tests (`window.find(id)`: its id, role and
label) under its menu.

## On the bus and in `ui!`

Every look takes `set_value` (num), `increment` and `decrement`, and registers as `knob`,
`slider` or `number-field`. Every parameter can be bound to shortcuts, Spotlight and the
ribbon without a custom action. Events are `ValueEvent::Changed(f64, Source)`. Host setters
(`set_value`, `set_modulation`, `set_modulation_arcs`, `set_value_ink`, `set_live`,
`set_disabled`, `set_label`, `set_style`) need no window and never emit, so a host write
never echoes.

```rust
ui! {
    store(synth) {
        ValueControl { value <=> cutoff  .mapping(cutoff_map)  .label("Cutoff")  .path("synth/cutoff") }
        ValueControl { value <=> attack  .mapping(attack_map)  .style(ValueStyle::NUMBER_FIELD) }
    }
}
```

Bound values are `f64`. A binding update allocates nothing (gated in `guiraffe-bench`,
`tests/knob.rs`), an unbound knob re-renders for what a plain element of the same shape
costs, and a fed, host-set or dragged control allocates no more per frame than the knob and
kit slider it replaced (`tests/value_frame.rs`).
