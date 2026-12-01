# Migrating to one Spotlight element (0.3, #233)

`Spotlight` and `SpotlightPopover` are now one element, `Spotlight`, with a
`SpotlightPresentation` field. One `SpotlightState` still drives all three forms.

| Presentation | Preset | Shows the panel | Opened with |
|---|---|---|---|
| `Inline` (default) | `Spotlight::new` / `Spotlight::inline` | always, in place | nothing to open |
| `Anchored` | `Spotlight::anchored` | while anchored open, as a non-modal popover | `SpotlightState::open_at` |
| `Overlay` | `Spotlight::overlay` | never in place: the overlay host draws it | `SpotlightState::open` |

```rust
use guiraffe_overlays::spotlight::{Spotlight, SpotlightPresentation};

div().child(Spotlight::anchored(&state));
div().child(Spotlight::new(&state).presentation(SpotlightPresentation::Anchored));
```

There are no deprecated aliases.

| Old | New |
|---|---|
| `SpotlightPopover::new(&state)` | `Spotlight::anchored(&state)` |
| `use guiraffe_overlays::SpotlightPopover` | `use guiraffe_overlays::Spotlight` |
| `Spotlight::new(&state)` | unchanged (inline) |
