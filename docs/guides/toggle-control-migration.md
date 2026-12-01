# Migrating to the one ToggleControl (0.3, #228)

`CheckboxControl`, `SwitchControl`, `ToggleChipControl` and the latched (`.toggled()`)
`ButtonControl` are now one control: `ToggleControl`, whose look comes from a
`ToggleStyle`. The style is plain data with `const` presets; start from one and override any
field:

```rust
use guiraffe_components::controls::{ButtonVariant, ControlSize, ToggleControl, ToggleStyle};

let dark = ToggleControl::new(ToggleStyle::SWITCH).label("Dark").build(window, cx);
let record = ToggleStyle { on_variant: ButtonVariant::Danger, ..ToggleStyle::LATCHED };
let rec = ToggleControl::new(record).label("Rec").path("transport/rec").build(window, cx);
rec.update(cx, |c, cx| c.update_style(|s| s.size = Some(ControlSize::Small), cx));
```

| Preset | Look (`ToggleLook`) | Off / on variant | Size | Compact | Bus kind |
|---|---|---|---|---|---|
| `CHECKBOX` | `Checkbox` (role checkbox) | n/a | kit default | no | `checkbox` |
| `SWITCH` | `Switch` (role switch) | n/a | kit default | no | `switch` |
| `CHIP` | `Button` (pressed state) | ghost / primary | `XSmall` | yes | `toggle_chip` |
| `LATCHED` | `Button` (pressed state) | default / default | medium | no | `button` |

The on variant paints in the theme's selection colour where `takes_selected_color` holds,
as before. A compact button is named by its tooltip; a full button by its label, else its
tooltip; a checkbox or switch by its label. Every look takes `toggle` and `set_value` (bool)
on the bus and emits `ToggleEvent::Changed(bool, Source)`.

There are no deprecated aliases: the old names are gone. A plain `ButtonControl` stays and
is `activate` only.

## Old call → new call

| Old | New |
|---|---|
| `CheckboxControl::new()` / `CheckboxBuilder` | `ToggleControl::new(ToggleStyle::CHECKBOX)` / `ToggleBuilder` |
| `SwitchControl::new()` / `SwitchBuilder` | `ToggleControl::new(ToggleStyle::SWITCH)` / `ToggleBuilder` |
| `ToggleChipControl::new()` / `ToggleChipBuilder` | `ToggleControl::new(ToggleStyle::CHIP)` / `ToggleBuilder` |
| `ToggleChipBuilder::variant(v)` | `ToggleStyle { on_variant: v, ..ToggleStyle::CHIP }` |
| `ToggleChipBuilder::small()` | `ToggleStyle { size: Some(ControlSize::Small), ..ToggleStyle::CHIP }` |
| `ButtonControl::new().toggled(on)` | `ToggleControl::new(ToggleStyle::LATCHED).checked(on)` |
| `ButtonBuilder::variant(v)` on a latched button | `ToggleStyle { on_variant: v, ..ToggleStyle::LATCHED }` |
| `ButtonBuilder::small()` / `xsmall()` on a latched button | `size: Some(ControlSize::Small)` / `Some(ControlSize::XSmall)` |
| `ButtonBuilder::icon`, `tooltip`, `label` on a latched button | the same `ToggleBuilder` methods |
| `ButtonControl::toggled()` (`Option<bool>`) | `ToggleControl::checked()` (`bool`) |
| `ButtonControl::set_toggled(on, cx)` | `ToggleControl::set_checked(on, cx)` |
| `ButtonControl::set_variant(v, cx)` on a latched button | `c.update_style(\|s\| s.on_variant = v, cx)` |
| `ButtonAction::Toggle(a)` | `ToggleAction` (the control's `Drive::Action`) |
| `checked()`, `set_checked`, `set_label`, `set_disabled`, `path`, `element_id`, `build`, `build_later`, `control_id`, `element_id()` | unchanged on `ToggleControl` |
| `Entity<CheckboxControl>` etc. | `Entity<ToggleControl>` |
| `ui! { SwitchControl { checked <=> x .label(..) } }` | `ui! { ToggleControl { checked <=> x .style(ToggleStyle::SWITCH) .label(..) } }` (`ui!` starts from `CHECKBOX`) |

`ButtonControl` no longer emits `ToggleEvent` and has no `toggled`/`set_toggled`; a
subscription to `ToggleEvent` on a latched button moves to the `ToggleControl`.

## Documents

The `checkbox` and `switch` document kinds render the `CHECKBOX` and `SWITCH` presets; their
properties are unchanged.

## What Passage uses

None of the removed names appear in Passage's crates at the time of the change, so Passage
needs no edits for this release.
