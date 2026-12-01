# Migrating to ProgressRail (0.3, #230)

`Stepper` and the components-crate `Timeline` are now one stateless component,
`ProgressRail`, whose look and behaviour come from a `ProgressRailStyle`. The style is plain
data with `const` presets; start from one and override any field:

```rust
use guiraffe_components::{Orientation, ProgressRail, ProgressRailStyle, RailItem};

let steps = ProgressRail::new(ProgressRailStyle::STEPPER, [RailItem::new("Account")]).active(0);
let vertical = ProgressRailStyle { orientation: Orientation::Vertical, ..ProgressRailStyle::STEPPER };
```

| Preset | Orientation | Bullet | Active item | Connector out of the active item | Clickable |
|---|---|---|---|---|---|
| `STEPPER` | horizontal | `Numbered` (✓ when done) | `Ring` | not complete | yes (`interactive`) |
| `TIMELINE` | vertical | `Dot` | `Filled` | complete | no |

Other style fields: `focusable` (`None`: Tab stops only inside a focus scope),
`bullet_size` and `line_width` (`None`: from the size scale). A per-item custom bullet
(`RailItem::bullet`) replaces the number or dot in any style.

There are no deprecated aliases: the old names are gone.

## Old call → new call

| Old | New |
|---|---|
| `Stepper::new(steps)` | `ProgressRail::new(ProgressRailStyle::STEPPER, items)` |
| `Timeline::new(items)` | `ProgressRail::new(ProgressRailStyle::TIMELINE, items)` |
| `Step::new(label)` / `TimelineItem::new(title)` | `RailItem::new(title)` |
| `.description(d)` (both) | unchanged |
| `Step::icon(el)` | `RailItem::bullet(el)` |
| `TimelineItem::color(c)` / `bullet(el)` | unchanged |
| `.active(i)`, `.color(c)`, `.size(s)` | unchanged |
| `Stepper::on_step_click(f)` | `ProgressRail::on_item_click(f)` (only when the style is `interactive`) |
| `Stepper::focusable(b)` | `.update_style(\|s\| s.focusable = Some(b))` |
| `Timeline::bullet_size(px)` / `line_width(px)` | `.update_style(\|s\| s.bullet_size = Some(px))` / `s.line_width = Some(px)` |
| `StepState` / `ItemState` | `RailState` |
| `step_state(i, a)` / `timeline::item_state(i, a)` | `rail_state(i, a)` |
| `connector_complete(i, a)` | `connector_complete(i, a, false)` |
| `timeline::line_reached(i, a)` | `connector_complete(i, a, true)` |
| `timeline::bullet_filled(i, a)` | `ProgressRailStyle::TIMELINE.bullet_filled(i, a)` |
| `stepper::bubble_size`, `stepper::rail_thickness` | `progress_rail::bubble_size`, `progress_rail::rail_thickness` |
| test selectors `gr-step:{i}`, `gr-step-bubble:{i}` | `gr-rail-item:{i}`, `gr-rail-bullet:{i}` |

## Documents

The `stepper` and `activity-timeline` kinds are unchanged and render `ProgressRail` with the
`STEPPER` and `TIMELINE` presets.

## What Passage uses

Nothing: Passage uses neither `Stepper` nor the components `Timeline`.
