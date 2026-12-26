# Passage migration for GUIraffe #299

This note covers the GPUI fold and the whole [Kit consolidation](../plans/299-kit-consolidation.md):
the import paths first, then each control, then the theme. Wait for the tested release revision
before updating Passage's production pin.

## Use one GPUI across Passage

Pin all GUIraffe dependencies in the Passage workspace to the same git revision. Replace
the `gpui-kit` dependency with `guiraffe-gpui` and change GPUI imports from `gpui_kit` to
`guiraffe_gpui`. Remove the old Kit and GPUI patches once their consumers have migrated.
GUIraffe carries its own [fork and platform backends](../gpui-fork.md). Check the resolved
dependency graph for a second GPUI before mixing entities, windows or actions across crates.

The facade exposes GPUI, extensions and test helpers. Split out imports that used to come
through `gpui_kit::base` or `gpui_kit::component`. The Kit crates are gone.
`guiraffe_components::kit` is gone too: each item is imported from the crate that owns it, as in
the tables below. `guiraffe_components::init(cx)` is the one initializer of the controls.

GUIraffe is now Apache-2.0. Update the dependency and attribution inventory using the
[licence](../../LICENSE), [NOTICE](../../NOTICE) and [third-party licences](../../THIRD_PARTY_LICENSES.md).
These include the separate Lucide ISC and Feather notices.

For example, change `gpui_kit::component::menu::PopupMenu` to
`guiraffe_components::menu::PopupMenu`.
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
| Text engine, editor state, selection and highlighting | `guiraffe_text::{text, input, text_selection, selectable_text, highlighter, styled, description_list}`. The styled input control is in `guiraffe_components::input`. |
| Scrollbar, scrolling and resizable panels | `guiraffe_layout::scroll::{Scrollbar, ScrollableElement, ScrollbarMode}`, `guiraffe_layout::splitter_engine`. For the virtual list see [Virtual list](#virtual-list) |
| Kit easing, springs and animation helpers | `guiraffe_motion::kit::motion::{Easing, Spring}` and `guiraffe_motion::kit::animation`. The crate-root motion types have a separate API. |
| Kit dock types and panel traits | `guiraffe_dnd::dock::{DockArea, DockLayout, DockSkin, BasePanel, Panel, PanelEvent, panel_handle}`. Use `new_dock` for the managed drag overlay. The panicking `From<&dyn PanelView> for Entity<T>` is gone; use `panel.view().downcast::<T>()` and handle the error. |
| Kit date picker and time field | `guiraffe_inputs::{DatePicker, DateRangePicker, DateTimePicker, DateTimeRangePicker, TimePicker, PickerProps, PickerEvent}` |
| `kit::ThemeStyled` (focus ring, popover surface) | `guiraffe_components::styled::ThemeStyled` |
| `kit::window_border` | `guiraffe_components::window_border` |
| Kit's themed `resize_handle` | `guiraffe_layout::splitter_engine::resize_handle(..).with_appearance(resize_handle_appearance())` |
| Shared icon names and path resolution | `guiraffe_icons::{IconName, IconNamed, resolve_icon_path, set_icon_resolver}` |

Keep the two size scales distinct (see [Button sizes](#button-sizes) and [Field sizes](#field-sizes)). Kit builders still take `guiraffe_core::props::Size::Small`.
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

### Button sizes

A button has one size scale: the theme's. `Button::size`, `ButtonGroup::size`,
`DropdownButton::size` and `ButtonProps::size` draw the same as the size a button inherits from its
`StyleContext`. Buttons that set no size therefore grow, and buttons that set one with `.size(..)`
now really get that height.

| `guiraffe_core::Size` | Height now | Inherited before | Set with `.size(..)` before |
|---|---|---|---|
| `Xs` (toolbars) | 30 px | 20 px | 30 px icon only, 22 px with a label |
| `Sm` (the default) | 36 px | 24 px | 36 px icon only, 22 px with a label |
| `Md` | 42 px | 32 px | 42 px icon only, 22 px with a label |
| `Lg` | 50 px | 32 px | 50 px icon only, 22 px with a label |
| `Xl` | 60 px | 60 px icon only, 22 px with a label | the same |

Padding, text and icon size follow the same step (`Size::spacing`, `font_size`, `icon_size`).

To keep a button as small as it was, set the compact size on it. These sizes have not changed:

| Before | To keep the old height |
|---|---|
| No size, in a toolbar (`Xs`) | `.xsmall()` (20 px) |
| No size, elsewhere (`Sm`) | `.small()` (24 px) |
| No size, under `Md` or `Lg` | `.with_size(guiraffe_core::props::Size::Medium)` (32 px) |

`.with_size(px(h))` now also sets the height of a button with a label; it used to set only its
padding.

### Field sizes

`Input`, `InputGroup`, `Select` and `ColorPicker::field` use the same scale as buttons, so a field
and a button of the same size line up. Each has `.size(guiraffe_core::Size)`; without it the field
inherits the size from its `StyleContext`.

| `guiraffe_core::Size` | Height now | `Input` before, set or inherited |
|---|---|---|
| `Xs` (toolbars) | 30 px | 20 px |
| `Sm` (the default) | 36 px | 24 px |
| `Md` | 42 px | 32 px |
| `Lg` | 50 px | 44 px |
| `Xl` | 60 px | 44 px |

`InputGroup`, `Select` and `ColorPicker::field` used to ignore the inherited size and were 32 px tall
unless you set one. An `InputState` or `SelectState` placed directly in `ui!` was 32 px too, and now
inherits. The document widgets `text-input` and `select` were 24 px tall at every size.

Padding and text size follow the same step, and so do the rows of a select's menu.

To keep a field as small as it was, set the compact size on it. These sizes have not changed:

| Before | To keep the old height |
|---|---|
| `Input` with no size, in a toolbar (`Xs`) | `.xsmall()` (20 px) |
| `Input` with no size, elsewhere (`Sm`) | `.small()` (24 px) |
| `Input::size(Size::Md)`; `InputGroup`, `Select`, `ColorPicker::field` with no size | `.with_size(guiraffe_core::props::Size::Medium)` (32 px) |
| `Input::size(Size::Lg)` or `Xl` | `.large()` (44 px) |

Use a compact size for a field inside a table cell, a row or another control, where 36 px does not
fit.

Two props changed type, from a size that was always set to one that can be left out:

| Before | Now |
|---|---|
| `SelectProps { size: props::Size::Medium, .. }` | `size: Some(guiraffe_core::Size::Md)`, or `None` to inherit. For a compact select call `.with_size(..)` after `.props(..)`. |
| `ColorPickerProps { size: guiraffe_core::Size::Md, .. }` | `size: Some(guiraffe_core::Size::Md)`, or `None` |

`Textarea`, `Editor` and the plain `ColorPicker` swatch have not changed. The editors GUIraffe opens
inside sheets, grids, trees, value controls and tag fields keep their compact size.

### The Xl step

`Avatar`, `Badge`, `Checkbox`, `Switch` and `Progress` drew `Size::Xl` as `Lg`; they now have a
step of their own. An `Xl` avatar is 112 px (`Lg` 80), a switch 52 by 28 (44 by 24), a check box
20 (18), a progress bar 12 tall (10) and an icon badge 32 (24). To keep the old look, set
`Size::Lg`.

The compact `guiraffe_core::props::Size` has a matching `XLarge`, which `Size::Xl` converts to.
Add an arm for it where you match on every variant.

### Virtual list

`guiraffe_layout::virtual_list` (`v_virtual_list`, `h_virtual_list`, `VirtualListScrollHandle`) is
gone. The one virtual list is `guiraffe_layout::VirtualList`:

```rust
let scroll = ScrollSync::new(cx); // keep it in your view
let rows = Rc::new(Extents::new(heights)); // guiraffe_geometry::extent
VirtualList::new("rows", &scroll, rows).item(|ix, window, cx| row(ix).into_any_element())
```

It keeps the rows it has built: raise `.revision(n)` when their content changes. Scroll with
`scroll.scroll_to(..)` or `scroll.reveal(..)`, and use `.orientation(..)` for columns.

`ListState::scroll_handle()` returns GPUI's `ScrollHandle`. To bring an item into view, call
`ListState::scroll_to_item(..)`.

### Key bindings

`KeyBinding::new` takes the operating system as its fourth argument and returns
`Result<KeyBinding, InvalidBinding>`:

```rust
let os = cx.platform_info().os;
cx.bind_default_keys([
    KeyBinding::new("secondary-s", Save, Some("Editor"), os), // Command on macOS, else Control
]);
```

`bind_default_keys` logs the invalid bindings and registers the rest. Use it for shortcuts written
in code. For shortcuts a user can edit, handle the error yourself and pass the valid bindings to
`cx.bind_keys(..)`. `guiraffe_core::keys::{binding, bind_keys}` work as before.

### Flame graph and charts

Nothing to change: `guiraffe_flamegraph::init` still registers the flame graph for documents. The
code that drew tooltips in an upstream GPUI window layer is gone.

## WP7 Input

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
set explicitly. See [Field sizes](#field-sizes) for the heights and the former Medium default.

## WP8 Select

There is one select: `guiraffe_components::{Select, SelectState, SelectEvent, SelectOption,
SelectGroup, SelectProps}`. `SelectState<T>` is the control entity and `Select` draws it.
Kit's `SelectState<D>`, its list delegates (`SelectItem`, `SelectDelegate`, `SearchableVec`
and the rest of `kit::searchable_list`), the headless `kit::base::Select` and
`controls::SelectControl` are gone.

```rust
use guiraffe_components::{Select, SelectEvent, SelectState};

let mode = SelectState::builder()
    .options([(Mode::Read, "Read"), (Mode::Write, "Write")])
    .selected_value(Mode::Read)
    .path("track/mode")
    .build(window, cx);
cx.subscribe(&mode, |this, _, event, cx| {
    if let SelectEvent::Changed(Some(mode), source) = event {
        this.set_mode(*mode, *source, cx);
    }
})
.detach();
// In render:
Select::new(&mode).placeholder("Mode").w(px(160.))
```

| Before | Now |
|---|---|
| `SelectState::new(items, Some(IndexPath::new(1)), window, cx)` inside `cx.new` | `SelectState::builder().options(items).selected(1).build(window, cx)` |
| `SelectControl::new()`, `SelectControl::typed(pairs)`, `.values(pairs)` | `SelectState::builder().options(labels or pairs)` |
| `ui!`: `SelectControl { value <=> x .values(pairs) }` | `SelectState { value <=> x .options(pairs) }` |
| `SelectItem` with `disabled`, `render`, `display_title` | `SelectOption::new(value, label)` with `.disabled(true)`, `.row(..)`, `.title(..)` |
| `SearchableVec<SelectGroup<_>>` | `.groups([SelectGroup::new(title, options)])` |
| `IndexPath` positions | `usize`, counted through every group |
| `set_selected_index`, `set_selected_value`, `set_items` with a window | `set_selected`, `set_selected_value`, `set_options` or `set_groups`, without one |
| `SelectEvent::Confirm(value)`, `SelectionEvent`, `SelectedValue` | `SelectEvent::Changed(Option<T>, Source)` |
| `DismissEvent` | `SelectEvent::OpenChanged(false)` |
| Key context `Select` | `GrSelect` |

`Changed` reports a change only: picking the selected option again closes the menu and
reports nothing, where `Confirm` fired again. Options are held by the state, so a select that
fetches its choices calls `set_options` when they arrive; the per-item `matches` and async
`perform_search` hooks have no replacement, and search matches labels.

## WP9 Menus

Menus are in `guiraffe_components::menu`: `PopupMenu`, `PopupMenuItem`, `ContextMenuExt`,
`DropdownMenu` and `AppMenuBar`. `TextMenu` and its items are in
`guiraffe_components::text_menu`, and `MenuSectionStyle` and `MenuHighlight` in
`guiraffe_core`. `controls::MenuControl` is gone: a `PopupMenu` with a path is drivable.

```rust
use guiraffe_components::menu::{MenuEvent, PopupMenu, PopupMenuItem};

let menu = PopupMenu::build(window, cx, |menu, window, cx| {
    menu.path("track/menu")
        .menu("Rename", Box::new(Rename))
        .item(PopupMenuItem::new("Mute").action(Box::new(Mute)).checked(muted))
        .submenu("Colour", window, cx, colours)
});
cx.subscribe(&menu, |this, _, MenuEvent::Activated(row, source), cx| { .. }).detach();
```

| Before | Now |
|---|---|
| `menu_with_icon`, `menu_with_check`, `menu_with_disabled`, `menu_with_enable` and their combinations | `.item(PopupMenuItem::new(label).action(..))` with `.icon(..)`, `.checked(..)`, `.disabled(..)` |
| `menu_element`, `menu_element_with_*` | `.item(PopupMenuItem::element(..).action(..))` |
| `link_with_icon`, `link_with_disabled` | `.item(PopupMenuItem::link(label, url))` with `.icon(..)`, `.disabled(..)` |
| `submenu_with_icon` | `.item(PopupMenuItem::submenu(label, menu).icon(..))` |
| Matching on `PopupMenuItem` variants | `PopupMenuItem` is a struct; build it with its constructors |
| `MenuControl::new().item("a").path(p)` | `PopupMenu::build(..)` with `.path(p)` |
| `MenuControl`'s activation event | `MenuEvent::Activated(row, source)` |
| Key contexts `PopupMenu`, `AppMenuBar` | `GrMenu`, `GrMenuBar` |

A row's number counts every row of its own menu, headings and separators included. A menu
with a path sends each pick through the action bus, so an interceptor can refuse it; the
menu then stays open. The path lasts as long as the menu does, which for a dropdown or
context menu is while it is open.

## WP10 Popover, HoverCard and Tooltip

Each is one control at the root of `guiraffe_components`: `Popover`, `HoverCard`, `Tooltip`
and `FloatingTooltip`, with `PopoverProps`, `HoverCardProps`, `PopoverState`,
`HoverCardState` and `TooltipDefaults`. The unstyled versions in `kit::base` are gone; use
`.appearance(false)` for a popover or card without a surface. `guiraffe_overlays` still
exports the four controls, and `guiraffe_overlays::position` is now
`guiraffe_components::position`.

| Before | Now |
|---|---|
| `kit::popover::Popover`, `kit::hover_card::HoverCard`, `kit::tooltip::Tooltip` | `guiraffe_components::{Popover, HoverCard, Tooltip}`, same builders |
| `kit::base::{Popover, HoverCard}` | The same controls with `.appearance(false)` |
| `kit::base::{TooltipOverlay, TooltipPositioner, TooltipRequest}` | Internal; the controls' `.tooltip(..)` uses them |
| `FloatingTooltip::new(id, text, anchor)` | Unchanged, and it also takes a `Tooltip` with a shortcut, an element or its own style |
| `HoverCard` that only the pointer opens | `.open(bool)` with `.on_open_change(..)` controls it |
| Key contexts `Popover`, `PopoverContent` | `GrPopover`, `GrPopoverContent` |

A popover is now one element rather than a surface inside a dialog, so its `Styled` calls
apply to the element that takes focus.

## WP11 Display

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

## WP15 Theme

There is one theme type to install, `guiraffe_core::GuiraffeTheme`, and one to read,
`guiraffe_core::Theme`. Kit's own theme, its registry and its JSON theme files are gone.
Install with `guiraffe_core::apply(theme, cx)` and read with `cx.theme()`
(`guiraffe_core::ActiveTheme`). The resolved theme is not edited in place: change the
`GuiraffeTheme` and apply it again.

| Before | Now |
|---|---|
| `kit::Theme::global(cx)` | `guiraffe_core::Theme::global(cx)` |
| `Theme::update(cx, ..)`, `Theme::global_mut(cx)` | `guiraffe_core::apply(GuiraffeTheme { .. }, cx)` |
| `Theme::change(ThemeMode::Dark, ..)`, `ThemeMode` | `GuiraffeTheme { scheme: Scheme::Dark, .. }` |
| `theme.font_family`, `theme.font_size` | `cx.theme().fonts.ui`, `fonts.ui_size`; set through `GuiraffeTheme::fonts` |
| `theme.mono_font_family`, `theme.mono_font_size` | `cx.theme().fonts.mono`, `fonts.mono_size` |
| `theme.tokens.primary` and other gradient tokens | The solid colour, `cx.theme().primary`. For a gradient use `Styled::bg` on the element. |
| `theme.notification`, `NotificationSettings` | `guiraffe_overlays::ToastSettings`: change a default one and pass it to `cx.set_global` |
| `SheetSettings` | `guiraffe_overlays::DrawerSettings`, the same way |
| `theme.list`, `ListSettings` | `guiraffe_components::list::ListSettings`, as a global of its own |
| `theme.cursor_blink` | `cx.set_global(guiraffe_text::input::CursorBlink::blinking(interval))` |
| Theme motion durations, easings and springs | `guiraffe_motion::ControlMotion`, as a global |
| `theme.scrollbar_show` | `ScrollbarMode::set_global` in `guiraffe_layout::scroll` |

A scope that changes the scheme now takes that scheme's base colours too. It used to keep
the enclosing scheme's for the few colours the ladder does not set.

## WP15 Remaining controls

- Import `List`, `ListState`, `ListDelegate`, `ListItem` and `ListSettings` from
  `guiraffe_components::list`. Change the key context from `List` to `GrList`.
  Pass row state and the accessible name to `ListItem::props(ListItemProps { .. })`.
  Keep the row ID, children and handlers on the element. To change the default
  active highlight, set `active_highlight` on a default `ListSettings` and install
  it with `cx.set_global(settings)`. The default is enabled.
- Use `guiraffe_components::controls::ValueControl` with `ValueStyle::SLIDER`.
  The color picker's HSLA channel handles now hold `ValueControl` entities.
  Read `value()` for the committed number or `shown()` for a drag preview.
  `set_value(value, cx)` is silent. The tree property editor commits
  `ValueEvent::Changed(value, source)` and keeps the configured range and step.
- Use `SegmentedControl` for panel selection, as in the color picker. Its
  `set_selected_index` is a host write. Subscribe to `SegmentedEvent::Selected`
  for user selection. Dock tabs are private to `guiraffe_dnd`.
- Use `Disclosure` with `DisclosureStyle::ACCORDION` for expandable sections.
  The heading, trigger and panel are internal parts of that control.
- The private label, separator and skeleton helpers are gone. Use a styled
  `div()` with text, a one-pixel rule, or animated placeholder bars.

## Before you migrate

Verify the final imports against the release revision before changing Passage. The
[planning table](../plans/299-kit-consolidation.md#6-passage-migration-impact) records
the endpoints.
