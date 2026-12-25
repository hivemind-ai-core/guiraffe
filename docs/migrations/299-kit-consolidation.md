# Passage migration for GUIraffe #299

This note describes the integration branch at the end of Phase 1. It covers the GPUI fold and
the first part of [Kit consolidation](../plans/299-kit-consolidation.md). Wait for the tested
release revision before updating Passage's production pin. The control changes at the end
of this note are still planned.

## Use one GPUI across Passage

Pin all GUIraffe dependencies in the Passage workspace to the same git revision. Replace
the `gpui-kit` dependency with `guiraffe-gpui` and change GPUI imports from `gpui_kit` to
`guiraffe_gpui`. Remove the old Kit and GPUI patches once their consumers have migrated.
GUIraffe carries its own [fork and platform backends](../gpui-fork.md). Check the resolved
dependency graph for a second GPUI before mixing entities, windows or actions across crates.

The facade exposes GPUI, extensions and test helpers. Split out imports that used to come
through `gpui_kit::base` or `gpui_kit::component`. The Kit crates are gone.
Select, PopupMenu, Tooltip and the other remaining styled controls are in
`guiraffe_components::kit`, and their headless halves in `guiraffe_components::kit::base`.
Those paths are transitional: Phase 2 replaces each control in place.

GUIraffe is now Apache-2.0. Update the dependency and attribution inventory using the
[licence](../../LICENSE), [NOTICE](../../NOTICE) and [third-party licences](../../THIRD_PARTY_LICENSES.md).
These include the separate Lucide ISC and Feather notices.

For example, change `gpui_kit::component::menu::PopupMenu` to
`guiraffe_components::kit::menu::PopupMenu` at this revision. The key context is still
`PopupMenu` until the menu migration.
Apply Passage's theme through `guiraffe_core::apply(theme, cx)` with a
`guiraffe_core::GuiraffeTheme`.

## Startup and windows

- Use `guiraffe_gpui::application()`. Install the icon source before opening windows.
- Initialize the controls Passage uses. **Date and time field key bindings require
  `guiraffe_inputs::init(cx)`**. This also initializes components. Initializing only
  `guiraffe_components` no longer installs those bindings.
- Call `guiraffe_dnd::init(cx)` for docking and drag handling. Register panel factories
  before restoring saved layouts.
- Import `open_window`, `Root`, `RootPlugin`, `GlobalState`, `OverlayNode`, `OverlaySurface`,
  `FocusTrapElement`, `Popup`, `Positioner` and `ResolvedPosition` from `guiraffe_core`.
  `guiraffe_core::open_window(options, cx, build)` returns the window and content entity.
  Positioning alignment is `guiraffe_core::root::Align`. Core initialization installs
  root and focus-trap support.

## Import changes already available

| Previous use | Path at this revision |
|---|---|
| Kit test helpers and text observation | Enable `guiraffe-gpui/test-support`. Use `guiraffe_gpui::test_support` and `guiraffe_gpui::{TestSupportExt, TestTextExt}`. |
| Base geometry, styling and placement | `guiraffe_gpui::{Placement, Side, StyledExt, KitEdges}` |
| Control sizing and state traits | `guiraffe_core::props::{Sizable, Size, Disableable, Selectable, FocusableExt}` |
| Text engine, editor state, selection and highlighting | `guiraffe_text::{text, input, text_selection, selectable_text, highlighter, styled, description_list}`. The styled input control still lives in `guiraffe_components::kit::input`. |
| Scrollbar, scrolling, virtual list and resizable panels | `guiraffe_layout::scroll::{Scrollbar, ScrollableElement, ScrollbarMode}`, `guiraffe_layout::virtual_list` and `guiraffe_layout::splitter_engine` |
| Kit easing, springs and animation helpers | `guiraffe_motion::kit::motion::{Easing, Spring}` and `guiraffe_motion::kit::animation`. The crate-root motion types have a separate API. |
| Kit dock types and panel traits | `guiraffe_dnd::dock::{DockArea, DockLayout, DockSkin, BasePanel, Panel, PanelEvent, panel_handle}`. Use `new_dock` for the managed drag overlay. The panicking `From<&dyn PanelView> for Entity<T>` is gone; use `panel.view().downcast::<T>()` and handle the error. |
| Kit date picker and time field | `guiraffe_inputs::{DatePicker, DateRangePicker, DateTimePicker, DateTimeRangePicker, TimePicker, PickerProps, PickerEvent}` |
| Shared icon names and path resolution | `guiraffe_icons::{IconName, IconNamed, resolve_icon_path, set_icon_resolver}` |

Keep the two size scales distinct. Kit builders still take `guiraffe_core::props::Size::Small`.
Convert a theme size with `guiraffe_core::props::Size::from(guiraffe_core::Size::Sm)`.
Both `Lg` and `Xl` currently map to `Large`.

### Dialogs, sheets and notifications

`guiraffe-overlays` has one of each, owned by the window's `OverlayHost`. Call
`guiraffe_overlays::init(cx)` before opening a window; without it the calls below return
`OverlayError::MissingRoot`.

| Removed | Use |
|---|---|
| `window.open_dialog(cx, build)` | `OverlayHost::open(window, cx, Policy::default(), build)`, which returns the ID to close it with |
| `window.open_alert_dialog` with `confirm()` | `OverlayHost::confirm(window, cx, title, message)`, or `Modal::alert` for your own content |
| `window.close_dialog`, `close_all_dialogs` | `OverlayHost::close(window, cx, id)`, `close_all` |
| `window.open_sheet`, `open_sheet_at` | `Drawer::new().position(Side::Left).open(window, cx, build)` |
| `window.push_notification(note, cx)` | `OverlayHost::notify(window, cx, Toast::new(ToastId(1), message))`. A toast has a severity instead of a type, and `auto_close: None` instead of `autohide(false)`. |
| `window.remove_notification`, `clear_notifications` | `OverlayHost::dismiss_toast`, `clear_toasts` |
| `DialogHeader`, `DialogTitle`, `DialogDescription`, `DialogContent`, `DialogFooter`, `DialogAction`, `DialogClose` | The `Modal…` part of the same name in `guiraffe_overlays` |
| Headless `Dialog`, `AlertDialog`, `Sheet`, `Toast*` parts | No replacement; build on `Modal`, `Drawer` and `Toast` |
| `NotificationDelivery`, `NotificationSettings::{placement, delivery}` | `Toast::position`, and `desktop::DesktopNotification` for system notifications |
| `window.focused_input(cx)`, `window.has_focused_input(cx)` | `guiraffe_components::input::InputWindowExt` |

The document widget `drawer` no longer has `resizable`, which never did anything.

A `RootPlugin` can set `const ORDER: i32` to place itself under (negative) or over (positive)
the plugins that use the default of 0. Equal orders keep registration order.

### Dates and times

Create the picker entity once, for example
`let date = guiraffe_inputs::DatePicker::new(window, cx, |props| props.placeholder("Choose"));`.
Use `TimePicker` for a time alone. Review focus, controlled values, formatting and range
presets when porting a Kit state.

The document widgets `date-picker` and `time-field` are gone. Use `picker` with
`mode` set to `date`, `date-range`, `time` or `date-time`:

| Old property | `picker` property |
|---|---|
| `range: true` | `mode: "date-range"` |
| `precision` | `mode: "date-time"` or `"time"`, plus `with-seconds` |
| `hour-cycle: "h23"` | `hour-format: "h24"` |
| `cleanable`, `months`, `first-day` | `clearable`, `number-of-months`, `first-day-of-week` |
| `date-format` (strftime) | `value-format` (such as `YYYY-MM-DD`) |
| `disabled-weekdays: [0, 6]` | `exclude-weekdays: ["sun", "sat"]` |
| `years` | `min-date` and `max-date` |
| `appearance: false` | `variant: "unstyled"` |
| `invalid: true` | `error` with the message to show |
| `presets` with a `value` pair | `presets` with `range: "fixed"`, `start` and `end` |

A range value always has both ends; `null` is no value.

### Icons

Replace `guiraffe-gpui-assets` with `guiraffe-icons`. Use
`guiraffe_icons::GuiraffeAssets::default()` for the full catalogue, or
`guiraffe_icons::GuiraffeAssets::COMPONENT` for the original 106 component SVGs.
The full catalogue prefers GUIraffe's Lucide artwork where the collections overlap.
Use the compact bundle for comparisons against the old component bundle.

There is one generated `IconName`. Check exhaustive matches against the expanded enum.
The `Icon` element is `guiraffe_components::Icon`. Import `guiraffe_components::icon::IconNameExt`
for `name.view(cx)`. For custom names implement `guiraffe_icons::IconNamed`.
The directory-scanning `icon_named!` macro is gone. The separate
`guiraffe_icons::icon_assets!` macro still embeds a selection of named SVGs.

## Removed Kit controls

Remove imports of the retired Kit chart and plot, table, tree, combobox, radio, accordion,
collapsible, pagination, clipboard, tag, toolbar, native context menu and title bar.
Use GUIraffe's charts, data grid and tree crates for their respective views. For copy
actions use `guiraffe_components::CopyButton`. For loading indicators use
`guiraffe_components::Loader`. The [WP4 inventory](../plans/299-kit-consolidation.md)
also lists the retired app-specific demo controls. Kit's internal tabs and sliders
still support a few built-in controls. Avoid adding Passage dependencies on them.

For the meter tab strip, use `guiraffe_components::SegmentedControl` with
`SegmentedStyle::TABS`. Keep existing protocol-based segmented controls, value controls
and XY pads on their current paths.

For the mixer, knob, device controls and piano HUD, audit each Kit slider's value,
drag completion and undo handling before migrating. GUIraffe already provides
`guiraffe_components::controls::{ValueControl, ValueStyle, ValueEvent}`.
Check the intended orientation and range with `ValueStyle::SLIDER` or `FADER`.
Test a complete pointer drag, keyboard edit and undo. Do not assume a one-to-one
mapping from Kit's release event to `ValueEvent::Changed`.

## WP6 Button

Import `Button`, `ButtonProps`, `ButtonGroup` and `DropdownButton` from
`guiraffe_components`. Build a fresh element in the host's render method. Replace
`ButtonControl` entities, setters and event subscriptions with host fields, a stable
element id and a callback. For example, a destructive action can use the following builder.

```rust
use guiraffe_components::{Button, ButtonProps};
use guiraffe_core::{ColorName, Size, Variant};

let remove = Button::new("remove")
    .props(ButtonProps {
        label: Some("Remove".into()),
        variant: Variant::Filled,
        color: Some(ColorName::Red),
        size: Some(Size::Sm),
        ..Default::default()
    })
    .path("edit/remove")
    .on_activate(move |source, window, cx| remove_selection(source, window, cx));
```

| Former Button style | Builder |
|---|---|
| Primary | `.variant(Variant::Filled)` |
| Secondary or default | `.variant(Variant::Default)` |
| Danger, success, warning, info | Filled with `.color(ColorName::Red)`, Green, Orange or Blue respectively |
| Ghost | `.variant(Variant::Subtle)` |
| Text | `.variant(Variant::Transparent)` |
| Link | Transparent with `.role(guiraffe_gpui::Role::Link)` |
| Custom | Use `Styled` for background and text, plus `.hover_bg(...)` and `.active_bg(...)` |
| ButtonRounded | `.radius(Size::Sm)`, `Md` or `Lg`, or `Styled::rounded` for pixels |

Use `.selected(true)` directly. The theme selection token applies to neutral, subtle and
primary buttons. Explicit colors retain their own selection styling. Keep
`ToggleControl` with `ToggleStyle::LATCHED` for persistent toggles, using `on_variant`
and `on_color` for their active appearance. Replace `ScopedButton` with
`.inherit_focus_scope()` and use `.focus_policy(...)` for per-button overrides.

A path registers at first draw. Before that, and immediately after removal, the path is
unknown in that window. There is no Button `build_later`. The same handler receives
clicks, keyboard activation and the bus action `activate`. Use `on_activate` to read
`Source` or `on_click` for the click event. In a `ui!` store block use
`Button("remove") { .path("edit/remove") on_click => Remove }`. Disabled and loading
buttons reject activation.

## Input (WP7)

Import `Input`, `InputProps`, `InputState` and `InputEvent` from
`guiraffe_components::input`. Replace `TextInputControl` with the editor entity itself.
Use `InputState::builder().path("review/reason").build(window, cx)` for a registered
field, or `.build_later(cx)` before the window exists. Draw it with
`Input::new(&state).props(props)`. Unregistered fields can still use
`cx.new(|cx| InputState::new(window, cx))`. In `ui!`, change the bound control
name to `InputState` and keep the existing value binding and path.

Match `InputEvent::Changed(source)` on edits and
`InputEvent::Submitted { source, secondary, shift }` on Return.
`Focus` and `Blur` are unchanged. Host writes through `set_value` are silent.
Use `set_bound_value` for store updates without a window. Value and XY pad typed
entry use the same event names.

Rename the key context `Input` to `GrInput`. Replace `InputStyles` with
`Styled` methods on the field. Size comes from the current style context unless
set explicitly. Use `.size(guiraffe_core::Size::Md)` for the former Medium default.

## Display controls (WP11)

Import `Avatar`, `Badge`, `Checkbox`, `ColorPicker`, `Kbd`, `Progress` and `Switch`
directly from `guiraffe_components`. Pass presentation options with `.props(...)`
or individual builders. Keep callbacks and child elements on the builder.
Use `Styled` with conditional refinements for checked and disabled visuals.
For a path and protocol events, use `ToggleControl` with the checkbox or switch look.

- Replace `ThemeIcon::new(name)` with `Icon::themed(name)` and its `.size(size)`
  with `.tile_size(size)`. Use `Icon::new(name)` for a bare glyph and
  `Icon::from_asset(path)` for a themed asset. The document name remains `theme-icon`.
- Use `Loader::spinner()` for an inline loading icon. A button can supply its own
  loading glyph with `.loading_icon(...)`.
- Use `AvatarGroup::new(people)` for a row of people with overflow counts.
  Replace the old empty group and `.children(avatars)` with
  `AvatarGroup::from_avatars(avatars)`. Set `.limit(3)` to retain the old cutoff.
- Use `ColorPicker::new(&state)` for a compact trigger or `ColorPicker::field(&state)`
  for the framed field previously called `ColorSelect`. Change bindings from
  `ColorPicker` to `GrColorPicker`. Use `ColorSwatch` for standalone colors.

## Planned per-control API changes (WP8–WP10)

These packages are pending. Keep the current imports and event handling until the
corresponding package lands. The source split under `guiraffe_components::controls`
preserves the existing public paths.

| Package | Passage work to revisit |
|---|---|
| WP8 Select | Typed selection and protocol bindings |
| WP9 Menus | Popup menus, context menus, key context and focus return |
| WP10 Floating | Tooltip, popover and hover-card open state |

Verify the final imports against the release revision before changing Passage. The
[planning table](../plans/299-kit-consolidation.md#6-passage-migration-impact) records
the proposed endpoints.
