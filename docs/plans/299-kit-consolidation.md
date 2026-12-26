# #299: one implementation per control (Kit consolidation plan)

Status: done on `299-final` (2026-12-26), not yet merged to main,
except that the two virtual lists are still separate (KNOWN_ISSUES.md). Written as a plan, 2026-12-16, on top of the GPUI/Kit fold (`01b7caa0`). Must land before the UI crates
are published to crates.io. Breaking for Passage; section 6 is the migration note.

Goal: every control exists once, with GUIraffe's API (api-conventions §1-§12): the protocol
(`Observe`/`Drive`, path registration, `Source`-tagged events, host setters that don't emit),
the inherited `StyleContext`, theme tokens, a11y, and test observation. The Kit crates
`guiraffe-gpui-base` and `guiraffe-gpui-component` disappear. The wrapper layer
(`ButtonControl`, `TextInputControl`, `SelectControl`, `MenuControl`, `kit_bridge`, `kit_size`,
`project_kit`, the menu section hook, `kit_surfaces`) is deleted. The protocol moves into the
controls themselves.

Size: Kit base is 140.7k lines, Kit component 114.9k. About 45% of that is deleted (unused
controls). Most of what is left is text and editing (base `text` 35k, base `input` 36k,
component `input` 8k, `highlighter` 5k).

How usage was measured: a parser over `use`/path expressions naming
`guiraffe_gpui::{component,base}` (GUIraffe, `crates/` and `examples/`, without the Kit
crates) and `gpui_kit::{component,base}` (Passage `~/orca/workspaces/daw/release-next` at
`e46810f6d` plus the 8 `issue-*` worktrees, which add nothing new). Passage refs:
menu 107, tooltip 97, Icon 66, button 32, input 28, slider 19, Sizable 14, scroll 8,
test_support 8, Disableable 7, Size 5, TestTextExt 5, theme 4, switch 4, dialog 4, Easing 3,
popover 2, Selectable 2, Root 2, OverlayNode 2, tab 1, color_picker 1, progress 1,
FocusableExt 1, ActiveTheme 1, actions 1. Uses only in `crates/showcase/src/demos/kit.rs`
and `demos/charts.rs` (the "Kit" gallery pages) don't count as uses.

## 1. Inventory

Legend for the action column:
- **port → X**: becomes the one public implementation in crate X with GUIraffe's API; the
  base (headless) and component (styled) halves merge into one type.
- **move → X**: internal plumbing or a foundation; moves as-is (renamed to conventions where
  public).
- **delete**: no GUIraffe or Passage user (or a GUIraffe equivalent exists); deleted with its
  tests, docs and Kit gallery entry.

"Kit-int" means it's used only inside Kit by something that's kept.

### 1a. Foundations (no control of their own)

| Kit module (b = base, c = component) | Lines | GUIraffe wrapper | Users | Action |
|---|---|---|---|---|
| b `styled` (`StyledExt`, `h_flex`, `v_flex`, `box_shadow`, `RoleOverride`), c `styled` | 285 + 327 | — | components, layout (`refine_style`), Kit-wide | Theme-free part: **move → guiraffe-gpui** `ext`. Theme-reading helpers (`popover_style`, focus ring) **move → core** (`StyledThemeExt`). |
| b `element_ext`, c `element_ext`, b `event` (`InteractiveElementExt`, `OngoingScrollExt`), b `geometry` (`Side`, `Placement`, edges), b `measure` | 35+34+60+151+48 | — | layout, dnd, overlays, ui; Passage `Side` | **move → guiraffe-gpui** `ext`. `Placement`/`Side` go to **core** (merge with core `Orientation`/`position`). |
| b `observe` (`TestSupportExt`, `ObservedElement`, `TestTextExt`), b `test_support` (`texts`, `begin_frame`, `ElementSnapshot`) | 105 + 737 | — | chat, overlays, showcase, commands, bench, test, dnd, timeline, tree; Passage (test_support 8, TestTextExt 5) | **move → guiraffe-gpui** `observe` (inert without `test-support`), next to the facade's `test` harness. |
| b `component_traits` (`Disableable`, `Selectable`, `FocusableExt`), c `sizing` (`Sizable`, Kit `Size`) | 114 + 412 | `guiraffe_core::kit_size` | components, ui, devtools, markdown, mermaid, overlays, showcase; Passage | **move → core `props`** (conventions §2 already names them). Kit `Size` is deleted: `Sizable::with_size(impl Into<guiraffe_core::Size>)`. `kit_size` is deleted. |
| b `theme`, `theme_tokens`, c `theme/` (`Theme`, `ThemeColor`, `ThemeMode`, registry, JSON themes, `ActiveTheme`, scrollbar/plot themes) | 176+265+4870 | `guiraffe_core::{apply, project_kit, kit_bridge}`, `theme_scope` bumps | everyone; Passage `Theme::global/update`, `ActiveTheme` | **move → core**: `GuiraffeTheme` stays the source of truth. Kit's colour table becomes `guiraffe_core::ThemeColors`, derived once in `apply` (today's `project_kit`, now the only constructor) and reached through `ActiveTheme::theme(cx)`. `ThemeMode` → `Scheme`. Registry, JSON theme files and `Theme::change` are **deleted**. The highlight theme goes **→ guiraffe-text**. `kit_bridge` folds into `theme.rs`. |
| b `global_state`, c `global_state` (`GlobalState`, `DeferredPopover`) | 312 + 9 | — | Kit-int (popover, menu, searchable_list, text) | **move → core** (private-ish, `#[doc(hidden)]` unless needed). |
| b `root` (`Root`, `RootPlugin`), c `root`, b `overlay_stack` (`OverlayNode`, `OverlaySurface`), b `popup` (`POPUP_PRIORITY`), b `positioner` (`Positioner`, `Align`), b `focus_trap` | 615+778+331+377+792+287 | overlays `host.rs` (`RootPlugin` bridge) | overlays, commands, showcase, bench, calendar, charts, flamegraph, timeline, tree, inputs, components; Passage `Root`, `OverlayNode` | **move → core** `root`: headless window root, overlay stack, positioning, focus trap. The styled layers (dialog, sheet, notification) plug in as `RootPlugin`s registered by `guiraffe_overlays::init`. Root's `TextSelection` link becomes a plugin that `guiraffe-text::init` registers (if that is infeasible, `text_selection` moves to core). `gpui_base::open_window` → `guiraffe_core::open_window`. |
| b `a11y_disabled`, b `macos_accessibility`, b `state_style`, b `reduce_motion` | 304+78+103+244 | — | Kit-int (every control) | **move → core** (`a11y`, `StateStyle` joins `state.rs`; reduce motion → motion). |
| b `actions` (`Confirm`, `Cancel`, `Select*`) | 39 | — | overlays; Passage `actions::Cancel` | **move → core `actions`** under key context docs (§3). |
| b `async_util`, b `index_path`, c `index_path`, b `history`, c `history`, b `undo_history` | 7+102+14+283+1+329 | — | markdown (`unbounded`), components (`IndexPath`) | `IndexPath` → **core**. `async_util` → **guiraffe-text** (its only user is markdown streaming). `History`/`UndoHistory` → **guiraffe-text** (input undo; architecture says bounded `HistoryLimits`, so it adopts them). |
| b `animation`, b `motion.rs` + `motion/` (`Easing`, `Spring`, `Transition`, `Presence`, `Keyframes`, `Stagger`, `Sequence`) | 404+2356+1134 | duplicates `guiraffe-motion` (`easing`, `spring`, `presence`, `transition`, `timing`) | Kit-int widely; Passage `Easing`, `Spring` | **move → guiraffe-motion**, merged: one `Easing`, `Spring`, `Transition`, `Presence`. Kit-only types (`Keyframes`, `Stagger`, `Sequence`, `MotionValue`) are added. Needs motion to drop its `guiraffe-core` dependency (it uses only `Rgb`; the `Lerp for Rgb` impl moves to core). |
| b `scrollbar`, `scroll_bounce`, `scrollable_mask`, `overscroll`, `auto_scroll`, c `scroll/` (`Scrollbar`, `ScrollableElement`, `ScrollbarMode`) | 3049+1580+1507+682+155+1208 | — (layout has its own `Scroll`/`ScrollArea`) | components tests; Kit-int (menu, list, input, text, dock); Passage scroll 8 | **move → guiraffe-layout** `scroll`. Layout's `ScrollArea` draws Kit's scrollbar, so there is one scrollbar (sizes and colours from tokens). |
| b `virtual_list`, c `virtual_list` | 1024+22 | duplicates `guiraffe_layout::VirtualList` | Kit-int (table, list, text) | **move → layout**. The two virtual lists merge into one `VirtualList`. The Kit one is the 1-D uniform/variable list and stays behind it; the layout API wins. |
| b `resizable/`, c `resizable` (`h_resizable`, `ResizableState`) | 2648+151 | `guiraffe_layout::Splitter` | layout | **move → layout** as `Splitter`'s private engine. The public `h_resizable`/`v_resizable` are deleted. |
| b `text_selection`, `selectable_text`, `text_boundary`, `touch_selection`, c `touch_selection` | 5821+366+82+297+550 | — | core (`TextSelection`), Kit-int (text, input) | **move → guiraffe-text**. Touch selection is mobile-only, so **delete** it (desktop-only fork, no iOS/Android). |
| b `text/` (rich text, Markdown/HTML parse, `TextView`), c `text/`, c `highlighter/`, c `description_list` (frontmatter only) | 34968+3965+5135+384 | `guiraffe-markdown`, `guiraffe-code`, `guiraffe-chat` build on it | markdown, code, chat, core (`text_menu`) | **move → guiraffe-text** (new, see D1). Tree-sitter and syntect features move with it. `description_list` becomes a private frontmatter renderer. |
| b `input/` (editor core: rope, `InputBase`, editor, textarea) | 36438 | — | Kit-int (component input) | **move → guiraffe-text** `edit` (headless editing engine, no menus or buttons). |
| b `list_settings`, c `list/`, c `searchable_list/` | 18+1960+1185 | — | Kit-int (select; combobox and command are deleted) | **move → components** (private, `select` internals). |
| c `icon` (`Icon`), c `IconName`/`IconNamed` (from assets), `icon_named!` | 385 | `guiraffe_components::ThemeIcon`, `icons.rs` | ui, components, core, showcase, timeline; Passage Icon 66 | `IconName`/`IconNamed` → **guiraffe-icons**, generated by its `build.rs` (`icon_named!` deleted). `Icon` element → **components** (merged with `ThemeIcon`; one `Icon`). `resolve_icon_path` → icons. |
| c `window_border`, `window_ext` (`WindowExt`: push notification/dialog), c `title_bar` | 525+282+442 | overlays `host.rs` | overlays | `window_border` and `WindowExt` → **overlays**. `title_bar` → **delete** (windows crate owns chrome; no user). |
| c `inspector` | 689 | — | none (devtools is GUIraffe's) | **delete**. Inspector feature plumbing stays in gpui-core. |
| c `clipboard` | 163 | `guiraffe_components::CopyButton` | markdown (code-block copy) | **delete**; markdown uses `CopyButton`. |
| c `native_menu` | 1369 | — | Kit-int (input's context menu path) | Input's right-click menu uses `PopupMenu`, so **delete** this unless D6 says keep native context menus. |
| b `grid_layout/`, c `grid_layout` | 2642+105 | `guiraffe_layout::{Grid, SimpleGrid}` | none | **delete**. |
| b `plot/`, c `plot/`, c `chart/`, macros `IntoPlot` | 6084+663+6655 | `guiraffe-charts` | showcase Kit charts page only; Kit `ProgressCircle` uses `plot::shape::Arc` | **delete**. `ProgressCircle` goes too (`components::RingProgress`). The showcase `kit-charts` page and its goldens (`area-chart`, `bar-chart`, `line-chart` if they are that page's) are deleted. |

### 1b. Controls

| Kit control | Lines (b + c) | GUIraffe wrapper(s) | GUIraffe users | Passage | Action |
|---|---|---|---|---|---|
| Button, ButtonGroup, `ButtonVariant(s)`, `ButtonCustomVariant`, `ButtonRounded` | 674 + 3844 | `ButtonControl`, `controls::selected_variant`, `takes_selected_color`, `ScopedButton`, `ActionIcon`, ui `button` builtin | components, devtools, flow, markdown, mermaid, overlays, showcase, timeline, ui, examples | 32 | **port → components** `Button` (D3). `ButtonControl` folds in (D2). |
| Tooltip (`Tooltip`, `TooltipDefaults`, `TooltipOverlay`) | 465 + 822 | `overlays::FloatingTooltip`; overlays re-export | components, flow, overlays, timeline, tree | 97 | **port → components** `Tooltip` (one tooltip; `FloatingTooltip` merges). |
| Popover (`Popover`, `PopoverState`, `anchor_point`) | 734 + 1016 | overlays re-export, `kit_surfaces` | components, overlays, timeline | 2 | **port → components** `Popover` (`open`/`on_open_change`, §3). |
| HoverCard | 417 + 245 | overlays re-export, `kit_surfaces` | overlays | 0 | **port → components** `HoverCard`. |
| PopupMenu, `PopupMenuItem`, `ContextMenuExt`, `DropdownMenu`, `MenuSectionStyle`, `MenuHighlight` | 0 + 3888 | `MenuControl`; `core::menu_section` (hook + re-export); `core::text_menu`; overlays re-export | bench, components, core, overlays, timeline | 107 | **port → components** `menu` (D2: the menu entity is drivable). The section style reads `StyleContext` directly, so `set_menu_section_hook` is deleted. `text_menu` → components. |
| Select, `SelectState`, `SelectEvent` | 603 + 1226 | `SelectControl<T>`, `SelectedValue`, `SelectionEvent`; ui `select` builtin | components, ui | 0 | **port → components** (D2: protocol on `SelectState<T>`). |
| Input, `InputState`, `InputEvent`, Textarea, InputGroup, Editor | (in `input/`) 8218 styled | `TextInputControl`; ui `input` builtin; xypad and value typed entry | components, overlays, ui, chat | 28 | **port → components** `input` (styled), on the guiraffe-text engine (D2). |
| NumberInput, OtpInput | 503 + 237 (+ c input files) | `ValueControl` with `NUMBER_FIELD` | showcase Kit page only | 0 | **delete** (`ValueControl` is the number field). |
| Checkbox | 712 + 540 | `ToggleControl` (`ToggleStyle::CHECKBOX`) | components, ui | 0 | **port → components** `Checkbox` (stateless look). `ToggleControl` keeps drawing it. |
| Switch | 743 + 598 | `ToggleControl` (`SWITCH`) | components, ui | 4 | **port → components** `Switch` (same as Checkbox). |
| Radio, RadioGroup | 415+67 + 455 | — | showcase Kit page only | 0 | **delete** (D7: or keep as a `ToggleStyle::RADIO` look later). |
| Toggle, ToggleGroup | 458+67 | `ToggleControl` `LATCHED`/chips, `SegmentedControl` | none | 0 | **delete**. |
| Slider (`SliderState`, `SliderEvent`) | 1471 + 370 | `ValueControl` (`SLIDER`/`FADER`), `inputs::RangeSlider` | showcase Kit page only | 19 (mixer, knob, devices, piano HUD, ...) | **delete**; Passage moves to `ValueControl` (D4). |
| Tabs, Tab, TabBar | 429 + 3407 | `SegmentedControl` (`TABS`, `TABS_VERTICAL`, `PILL_TABS`) | none | 1 (meters) | **delete** (D4). |
| Badge, Tag | 0 + 165+273 | `components::misc` badge, `Pill` | components | 0 | Badge: **port → components** (merge with `misc`). Tag: **delete** (`Pill`). |
| Kbd | 0 + 342 | `KbdGroup` composes it | components | 0 | **port → components** `Kbd` (next to `KbdGroup`). |
| Avatar, AvatarGroup | 187 + 455 | `components::AvatarGroup` | chat (`base::Avatar`) | 0 | **port → components** `Avatar` (one group). |
| Progress (bar), ProgressCircle | 182 + 411 | `ProgressRail`, `RingProgress`, `LevelBar` | overlays | 1 | Bar: **port → components** `Progress`. Circle: **delete** (`RingProgress`). |
| Spinner | 0 + 103 | `components::Loader` | components (`icons.rs`), overlays | 0 | **delete**; `Loader` gets the spinner look if it lacks it (check pixels). |
| ColorPicker, ColorSelect, ColorSwatch, HslaSliders | 1008 + 897 | `components::ColorSwatch` | components test (#202 palette-only) | 1 (colour.rs) | **port → components** `ColorPicker` (one `ColorSwatch`). |
| Combobox | 250 + 1936 | — | components test only (`popover_stack_more`) | 0 | **delete**; the test uses `Select`. |
| Dialog, AlertDialog, DialogFooter/Action/Close/Title | 944+352 + 2683 | `overlays::Modal`, `modals`, `confirm`, host | overlays | 4 | **port → overlays** (one `Modal`; the dialog parts become its slots). |
| Sheet | 270 + 269 | `overlays::Drawer` | overlays | 0 | **port → overlays** `Drawer`. |
| Notification, Toast (base `toast`) | 1014 + 1838 | `overlays::{notifications, Toast}`, `windows::notify` | overlays | 0 | **port → overlays** (one toast; #236 pass-through kept). |
| Dock (`DockArea`, `PaneTree`, `Panel`, `DockLayout`) | 10536 + 3767 | `guiraffe_dnd::dock` (re-exports and manages it) | dnd, goldens, showcase | 0 | **move → dnd** `dock` (already GUIraffe's API surface; drop the re-export). |
| Calendar (base), DatePicker, TimeField (c `time/`) | 1078+114+816 + 1540 | `inputs::{DatePicker, DateTimePicker, TimePicker}` (built from base Calendar and TimeField); ui `date_picker`/`time_field` builtins use Kit's | inputs, ui | 0 | Calendar and TimeField: **move → inputs** `dates` (private engine). Kit `DatePicker`: **delete**; ui builtins map to `inputs::{DatePicker, TimePicker}`. |
| Accordion, Collapsible | 507+112 + 485+145 | `components::Disclosure`, `Spoiler` | none | 0 | **delete**. |
| Tree | 855 + 145 | `guiraffe-tree` | tree uses only `Selectable` | 0 | **delete**. |
| Table | 424 + 4965 | `guiraffe-datagrid` | none | 0 | **delete**. |
| Link | 469 + 189 | — | Kit-int? (text uses its own link runs) | 0 | **delete** unless guiraffe-text needs it; if so it moves there as private. |
| Pagination | 281 + 278 | — | none | 0 | **delete**. |
| Toolbar | 780 + 379 | `components::OverflowRow`, command ribbon | none | 0 | **delete**. |
| NavStack | 834 | `guiraffe-router` | none | 0 | **delete**. |
| Questionnaire | 2946 + 2249 | — | none | 0 | **delete**. |
| Alert, Breadcrumb, Bubble, Message, MessageScroller, Attachment, Carousel, Command, Diff, Empty, Form, GroupBox, Label, Marker, Rating, Separator, Setting, Shimmer, Sidebar, Skeleton, Speech, StatusBar, Stepper | ~35k together | GUIraffe has equivalents for most (chat, Paper/Card, Divider, `marker.rs`, `ProgressRail` STEPPER, `Text`, `Loader`, spotlight/commands) | none (showcase Kit page only) | 0 | **delete**. |

`guiraffe-gpui-assets` (433 lines, 7.3 MB SVGs) folds into **guiraffe-icons**, which already serves
the full Lucide set and delegates to Kit's assets. After the merge there is one asset source and
one `IconName`. `guiraffe-gpui-component-macros` (319 lines) has `IntoPlot`, which is deleted with
`chart`, and `icon_named!`, which is replaced by icons' `build.rs`. So the crate is **deleted**
rather than merged into guiraffe-macros, which keeps guiraffe-macros free of the Lucide JSON.
`crates/gpui-component/locales/ui.yml` (rust-i18n) goes with D6.

## 2. Target layout

```text
guiraffe-gpui-macros ─┐
guiraffe-taffy ───────┴─ guiraffe-gpui-core ── platform/wgpu/linux/macos/windows/apple
                                   │
                         guiraffe-gpui (facade)          GPUI + element ext + observe + test
                                   │
              ┌────────────────────┼───────────────┐
       guiraffe-motion       guiraffe-icons    guiraffe-geometry
              └─────────┬──────────┘───────────────┘
                  guiraffe-core       theme + ThemeColors, StyleContext, props, protocol,
                        │             Root, overlay stack, positioner, focus trap, a11y, actions
                  guiraffe-layout     + scroll (scrollbar, bounce, mask), VirtualList, Splitter engine
                        │
                  guiraffe-text (new, D1)   rich text, Markdown/HTML, highlighter, edit engine,
                        │                   text selection, history
               guiraffe-components   Button, Icon, Tooltip, Popover, HoverCard, menu (+ text_menu),
                        │            Select (+ list), Input, Checkbox, Switch, Badge, Kbd, Avatar,
                        │            Progress, ColorPicker, the protocol controls
         ┌──────────────┼──────────────┬─────────────┐
   guiraffe-overlays  guiraffe-inputs  guiraffe-dnd   markdown / code / chat / ...
   (Modal, Drawer,    (dates: Calendar, (dock)
    toasts, host,      TimeField engine)
    spotlight)
```

New or changed edges: motion no longer depends on core (the reverse is new). core depends on
icons. overlays depends on components (popover, menu, button and input come from there). markdown
and code depend on guiraffe-text and components (for `text_menu` and `CopyButton`). There are no
cycles: components doesn't depend on overlays, inputs, dnd, markdown or code, and text doesn't
depend on components (the editor engine is headless; the styled `Input` with its clear button and
context menu sits in components).

Where things go:
- **theme**: core. One theme: `GuiraffeTheme` plus the derived `ThemeColors`. `theme_scope`
  swaps one global, not three.
- **root, overlay stack, positioning, focus trap**: core. The styled layers (dialogs, sheets,
  notifications) are `RootPlugin`s from overlays.
- **popover, tooltip, hover card, menus**: components (anchored primitives). **Window-level
  services** (modals, drawers, toasts, spotlight, host): overlays.
- **dock**: dnd.
- **input and text editing**: engine in guiraffe-text; the styled `Input`/`InputState` control
  in components.
- **component macros**: deleted (see above). There is no `#[derive(Props)]`; props are plain structs.
- **assets**: guiraffe-icons.

The facade `guiraffe-gpui` (`guiraffe_gpui`) ends up with:
- `pub use ::gpui::*`, the gpui macros and `actions!`, plus the hidden `gpui` self-alias;
- `platform` / `application()`;
- `test` (test-support): the headless UI test harness;
- `observe`: `TestSupportExt`, `ObservedElement`, `TestTextExt`, `test_support::{texts,
  begin_frame, ElementSnapshot}`;
- `ext`: theme-free element extensions (`StyledExt`, `h_flex`, `v_flex`, `ElementExt`,
  `InteractiveElementExt`, `OngoingScrollExt`, geometry helpers, `measure`).

It loses `base`, `component`, `assets`, `init`, `open_window`, `is_mobile`, and the features
`component`, `assets`, `decimal`, `speech`, `syntect` and `tree-sitter-*` (the tree-sitter and
syntect features move to guiraffe-text). The umbrella `guiraffe::init` calls each crate's init
(core first), as §4 says.

Published crates: 46 today, minus base, component, assets and component-macros, plus
guiraffe-text, gives **43** (42 with D1 option A). D8 (merge guiraffe-gpui-macros into
guiraffe-macros) would take one more off.

## 3. API decisions (where Kit and wrapper disagree)

1. **Protocol lives in the control** (§1). Stateful controls use the existing Kit state entity
   as the Control entity: `SelectState<T>`, `InputState` and `PopupMenu` implement `Observe` +
   `Drive`. They get `.path(..)`, `build(window, cx)` / `build_later(cx)`, events tagged with
   `Source`, and host setters (`set_value`, `set_selected`, `set_disabled`, ...) that don't emit.
   `SelectControl`, `TextInputControl` and `MenuControl` are deleted. `SelectState<T>` takes
   over `SelectControl`'s typed values (`SelectValue`, `selected_value`), so there is one select
   type.
2. **Stateless Button is drivable without an entity.** `Button::new(id).path("x")` registers on
   the bus through keyed element state (`window.use_keyed_state`) at render. Without `.path` it
   costs what it costs today. `ButtonControl` is deleted. If keyed-state registration can't meet
   `build_later`'s semantics (registered before first render), keep a thin `ButtonState`
   entity instead; owner decision D2.
3. **Props follow Mantine (§2).** Button variants: Kit's `ButtonVariant` and `ButtonVariants`
   shorthands (`.primary()`, `.danger()`, `.ghost()`, `.link()`, `.text()`) and
   `ButtonCustomVariant` give way to `.variant(Variant)` + `.color(ColorName)`. Mapping:
   Primary → Filled/primary; Secondary → Default; Danger → Filled/`Severity::Danger` colour;
   Ghost → Subtle; Link/Text → Transparent; Custom → `Styled` override. `selected_variant` and
   `takes_selected_color` become Button's own `.selected(true)` behaviour (§5 selected token).
   `ButtonRounded` → `.radius(Size)`. Each control gets a plain
   `XProps` struct (`Clone + Debug + Default`, as `MenuProps` and `RibbonProps` are) and a
   `.props(XProps)` builder as it is ported, so the ui builtins fill the same props.
4. **Sizes**: one `guiraffe_core::Size`. Kit `Size::{XSmall, Small, Medium, Large, Size(px)}`
   maps to `Xs/Sm/Md/Lg` (`Size(px)` → a `Styled` override). The default comes from
   `StyleContext` (control size, density), not a per-widget default (§5).
5. **Events and callbacks** (§3): `on_change` / `value` / `default_value` (never both),
   `open` / `on_open_change` for Popover, HoverCard, menus, Select and Tooltip. Kit names such
   as `on_click` stay where they match. Kit `InputEvent::{Change, PressEnter, Focus, Blur}`
   become `InputEvent::{Changed(Source), Submitted, Focus, Blur}`. A host `set_value` never
   emits (Kit emits `Change` today; Passage code that relies on that must subscribe
   differently).
6. **Focus** (§12.3): every ported mouse-first control takes `FocusPolicy`. Kit buttons take
   focus on click today; with `FocusOpt::Inherit` nothing changes until an app sets a policy.
7. **Styling**: Kit's `*Styles` structs (`ButtonStyles`, `InputStyles`, `TabStyles`) are
   deleted. Styles resolve from the `StyleContext` and theme recipes, with `Styled` as the
   escape hatch. No colour or px constants (§5): any constants found while porting become
   tokens, without visual change.
8. **One of each**: one `Icon` (Kit `Icon` + `ThemeIcon`), one `ColorSwatch`, one `AvatarGroup`,
   one `VirtualList` (layout's API), one scrollbar (Kit's painter under layout's `ScrollArea`),
   one motion vocabulary (guiraffe-motion's names; Kit's `Transition` and `Presence` merge with
   ours), one toast, one modal.
9. **Init and key contexts** (§3, §4): each destination crate's `init` registers the moved
   actions under `Gr*` key contexts (Kit's `"Input"`, `"PopupMenu"`, `"Select"`, ... are renamed
   `GrInput`, `GrMenu`, `GrSelect`). Apps re-binding Kit contexts must rename them.
10. **Errors** (§7): moved library code drops `unwrap`/`expect`. Kit crates have their own
    `[lints.clippy]` allow lists today; they go when the code lands in a GUIraffe crate. This is
    the largest mechanical cost; see risk R3.

## 4. Work packages

Rule: each package leaves the workspace green (fast-track gate) and goldens pixel-identical,
except for the deletions it lists. Phase 1 is serial because every step flips a crate edge. After
WP5 the Kit crates are gone and the Phase 2 packages are independent file sets.

### Phase 1: foundations (serial)

**WP1: invert the core and Kit edge, foundations into the facade, core and motion.** About 9k
lines moved, 1,000+ import edits (mechanical).
- `crates/motion` drops `guiraffe-core`; Kit `motion`/`animation`/`reduce_motion` merge in.
- Kit `styled`, `element_ext`, `event`, `geometry`, `measure`, `observe` and `test_support` →
  `crates/gpui/src/{ext,observe}`.
- `component_traits`, `sizing` → `core/src/props.rs`.
- Kit theme → `core/src/theme.rs` + `theme_colors.rs`; delete `kit_bridge.rs`, `project_kit`,
  `kit_size`.
- `root`, `overlay_stack`, `popup`, `positioner`, `focus_trap`, `a11y_disabled`, `actions`,
  `index_path`, `global_state` → `core/src/root/…`.
- `core/src/text_menu.rs` moves out to `gpui-component` (temporary) so core no longer needs Kit.
- The Kit crates then depend on core and motion. The facade drops `base`, `component` and
  `assets`; GUIraffe crates depend on the Kit crates directly until WP5.
- Tests: the moved unit tests move with their code. Workspace tests, `guiraffe-bench`
  (allocation gates), every golden must be unchanged, and the theme contrast tests must pass. Add
  a test that `ThemeColors` equals the old `project_kit` output for every `ColorName` × scheme
  (golden-safe proof).

**WP2: layout absorbs scroll, virtual list and resizable.** About 12k lines.
- Kit `scrollbar`, `scroll_bounce`, `scrollable_mask`, `overscroll`, `auto_scroll`, c `scroll`
  → `layout/src/scroll/`.
- `virtual_list` → `layout/src/virtualised/` (merge APIs; Kit call sites switch).
- `resizable` → `layout/src/splitter/engine`.
- The Kit crates now depend on layout.
- Tests: `components/tests/scrollbar_wheel.rs` (#206), layout's virtualisation and splitter
  tests; goldens unchanged.

**WP3: create guiraffe-text.** About 80k lines moved (mostly `git mv`).
- Kit b `text/`, `text_selection`, `selectable_text`, `text_boundary`, b `input/` (engine),
  `history`, `undo_history`, `async_util`, c `text/`, `highlighter/`, `description_list` →
  `crates/text`.
- Features `tree-sitter-*` and `syntect` move here.
- markdown, code and chat depend on it; Kit's styled input depends on it.
- Touch selection is deleted. Root's text-selection hook becomes a plugin.
- Tests: Kit's text suites move. Note the 5 known pre-existing failures from gpui-fork.md:
  carry them as `#[ignore]` with a KNOWN_ISSUES entry, not silently. Run markdown, code and
  chat goldens and the chat/markdown memory bounds tests.

**WP4: delete the unused Kit modules** (parallel with WP2 and WP3 if their file sets don't
overlap; Kit `lib.rs` conflicts are trivial). Removes about 110k lines.
- Delete every row marked delete in section 1: chart/plot, tab, table, tree, accordion,
  collapsible, radio, toggle(-group), slider, number/otp input, combobox, command, diff,
  questionnaire, sidebar, setting, speech, carousel, attachment, bubble, message(-scroller),
  stepper, rating, shimmer, skeleton, status_bar, title_bar, toolbar, pagination, link,
  nav_stack, grid_layout, inspector, clipboard, native_menu, tag, empty, form, group_box, label,
  marker, separator, alert, breadcrumb, spinner, ProgressCircle, Kit DatePicker.
- Delete Kit integration `*_compat.rs` tests.
- In `showcase/demos/kit.rs` and `charts.rs`, delete the entries for deleted controls and their
  goldens (`kit-accordion`, `kit-alert`, `kit-breadcrumb-pagination`, `kit-slider`,
  `kit-table`, `kit-tabs`, `kit-date-picker`, the Kit chart goldens). Keep `kit-button`,
  `kit-select`, `kit-text-input`, `kit-checkbox-radio-switch` (radio removed from it, an intended
  change), `kit-dropdown-menu`, `kit-avatar-kbd`, `kit-badge-tag` (tag removed) and
  `kit-progress-loading`: these are the pixel guards for Phase 2.
- Update markdown (clipboard → `CopyButton`), components `icons.rs` (spinner → `Loader`), the
  overlays spinner, and the `popover_stack_more` combobox case.
- Tests: list each removed or changed golden in the report.

**WP5: absorb the rest of Kit; delete the Kit crates.** Mechanical, about 40k lines moved.
- Remaining styled controls plus their headless halves → `components/src/kit/` (private module
  tree; the public re-exports keep today's paths for one step).
- Dock → `dnd/src/dock/kit/`.
- Dialog, sheet, notification, toast, `window_border`, `window_ext` → `overlays/src/kit/`
  (overlays now depends on components).
- Calendar, time_field → `inputs/src/dates/kit/`.
- `text_menu` → components.
- `guiraffe-gpui-assets` → guiraffe-icons (assets, `IconName` codegen in `build.rs`).
- Delete `crates/gpui-base`, `crates/gpui-component`, `crates/gpui-assets` and
  `crates/gpui-component-macros`; update workspace deps, publish order, docs/gpui-fork.md
  (Kit section → "absorbed") and NOTICE/licence files (R1).
- Tests: full `scripts/gate.sh`; goldens unchanged except for WP4's.

### Phase 2: one implementation per control (parallel; separate worktrees off the release branch)

| WP | Files (owned) | Size | Content |
|---|---|---|---|
| **6 Button** | `components/src/kit/button*`, `controls.rs` (Button part), `misc.rs` (`ScopedButton`, `ActionIcon`), ui `builtins.rs` button arm | M (~5k) | Merge base + styled Button; decisions 2, 3, 4, 6, 7; `ButtonProps`; delete `ButtonControl` and `selected_variant`; migrate about 60 call sites (devtools, flow, markdown, mermaid, overlays, timeline, showcase). |
| **7 Input** | `components/src/kit/input/`, `controls.rs` (TextInput part), `controls/{value,xypad}.rs` typed entry, ui `input` arm, overlays spotlight input | L (~10k) | Protocol on `InputState`; delete `TextInputControl`; decision 5 events. |
| **8 Select** | `components/src/kit/{select,list,searchable_list}`, `controls.rs` (Select part), ui `select` arm | M (~5k) | Protocol and typed values on `SelectState<T>`; delete `SelectControl`. |
| **9 Menus** | `components/src/kit/menu/`, `controls.rs` (Menu part), `text_menu.rs`, `core/src/menu_section.rs`, `segmented.rs` menu use | M (~5k) | Drivable `PopupMenu`; delete `MenuControl` and the section hook; the section style reads `StyleContext`. |
| **10 Floating** | `components/src/kit/{popover,tooltip,hover_card}`, `overlays/src/{floating,kit_surfaces}.rs` | M (~4k) | One Tooltip (merge `FloatingTooltip`), Popover, HoverCard; `open`/`on_open_change`. |
| **11 Display** | `components/src/kit/{checkbox,switch,badge,kbd,avatar,progress,icon,color_picker}`, `components/src/{misc,kbd,avatar_group,color_swatch,icons}.rs`, `controls/toggle.rs` look calls | M (~6k) | Stateless looks with props; one Icon, ColorSwatch, AvatarGroup. |
| **12 Overlay services** | `overlays/src/kit/`, `host.rs`, `modal.rs`, `toast.rs`, `notifications.rs` | L (~8k) | One Modal (Dialog/AlertDialog slots), Drawer (Sheet), toast (Notification + base toast), `RootPlugin`s. |
| **13 Dates** | `inputs/src/dates/`, ui `date_picker`/`time_field` arms | S (~3k) | Calendar and TimeField as private engine; ui maps to `inputs::{DatePicker, TimePicker}`. |
| **14 Dock** | `dnd/src/dock/` | M (~14k moved, little API change) | Fold Kit dock in under dnd's API; remove the re-export. |
| **15 Facade + docs** (last) | `crates/gpui/src/lib.rs`, `crates/guiraffe`, docs (architecture, api-conventions §12.1 "Build on Kit controls" → "Build on GUIraffe controls", gpui-fork), showcase catalogue (`kit` entries become component entries), Passage migration note | S | Final facade surface (section 2); catalogue_drift and coverage tests. |

WP15 sizing decision: settle on one Button size scale. An explicit `.size(Size::Sm)`
uses the theme control height, while an inherited `Sm` uses compact toolbar geometry.
(Done: both use the theme control height; `with_size` keeps the compact geometry. Inputs,
input groups, selects and the colour field share that scale through `DrawnSize`.)

Order and overlap: WP6 goes first in Phase 2 (Input, Tooltip and others use Button). WP7–14 then
run in parallel. Shared files with small hunks: `components/src/controls.rs` (split per control in
WP6, before the others branch), `ui/src/builtins.rs` (one arm per WP), `showcase/demos/kit.rs`
(one entry per WP). Splitting `controls.rs` into `controls/{button,text_input,select,menu}.rs` is
the first commit of WP6, so the later packages edit disjoint files.

Test strategy for every package:
- Moved tests move with the code.
- The wrappers' tests (`components/tests/protocol_controls.rs`, `ui/tests/*`,
  `menu_focus_return.rs`, `popover_stack*.rs`, `theme_scope.rs`, `color_picker_palette.rs`,
  `overlays/src/gpui_tests.rs`) are re-pointed at the merged control and must pass unchanged in
  behaviour.
- Each ported Control gets a render-count test (§6.8) and the §12.5 interaction tests (click
  without focus capture, disabled suppression, keyboard activation in a form scope, a11y node).
- The Kit goldens kept in WP4 plus every GUIraffe golden must be pixel-identical; any change
  needs a written reason in the report.
- Allocation gates (`guiraffe-bench`) run on WP1, WP2, WP3, WP5, WP7 and WP9 (render paths).
- `scripts/gate.sh` at the end of Phase 1 and after the Phase 2 batch; `ci-local.sh --all`
  before the push.

## 5. Risks and owner decisions

Risks:
- **R1 Licensing.** Kit code is Apache-2.0 (Longbridge); GUIraffe crates are MIT. Moving it
  makes core, layout, text, components, overlays, inputs, dnd, motion and icons
  `MIT AND Apache-2.0`. The Apache licence text, NOTICE and modification notices travel with
  each moved file. Lucide is ISC and is already in icons. Needs owner sign-off (D5).
- **R2 Theme fold pixel drift.** 1,050 `cx.theme()` reads switch to `ThemeColors`. The
  equality test in WP1 makes this a proof, not a hope. The JSON theme registry goes; if Passage
  loads Kit JSON themes it breaks (it doesn't today: only `Theme::global/update`).
- **R3 Lint debt.** Kit code has many `unwrap`s, no `-D warnings` history, and about 2,900
  tests. Keep module-level `#[allow]`s during Phase 1 and pay them off per Phase 2 package, with
  a tracked list. Don't fix lints and move code in the same commit.
- **R4 Compile time.** components grows by about 25k lines and text is about 80k. With D1
  option A, components would be about 105k lines larger and serialise the build.
- **R5 Phase 1 serial bottleneck.** WP1 touches every Kit file's imports, and anything else on
  Kit conflicts with it. Freeze Kit edits (and Passage-driven Kit fixes) from WP1 start to WP5
  end, about 2–3 days.
- **R6 Behaviour changes hidden in API changes.** Host setters stop emitting (decision 5), key
  contexts are renamed (decision 9), and focus is opt-in. Every one goes in the migration note.
- **R7 Pre-existing Kit test failures** (5 text tests) and Kit's wasm `cfg` branches: delete
  the wasm branches while moving.

Decisions for the owner:
- **D1** guiraffe-text as its own crate (recommended: 43 crates, parallel builds, and markdown,
  code and chat don't need the control set) or folded into components (42 crates).
- **D2** A stateless `Button` registering through keyed element state (recommended), or keep a
  `ButtonState` entity. Also: is `SelectState`/`InputState`/`PopupMenu` taking the protocol
  (deleting the `*Control` names) acceptable? Recommended, per §1 naming.
- **D3** Button variant mapping (section 3, item 3), including dropping `ButtonCustomVariant`
  and the `.primary()` shorthands. Keeping the shorthands as sugar over
  `.variant().color()` is possible but it's two ways to say one thing.
- **D4** Delete Kit `Slider` and `Tabs` in favour of `ValueControl` and `SegmentedControl`
  (recommended; Passage has 19 slider refs and 1 tabs ref to migrate) or keep them as GUIraffe
  components.
- **D5** Licence: crates become `MIT AND Apache-2.0` (or relicense GUIraffe as
  `MIT OR Apache-2.0` and keep notices).
- **D6** Drop rust-i18n (`locales/ui.yml`, English-only strings, overridable through props)
  and native context menus (`native_menu`). Recommended: drop both.
- **D7** Radio: delete now (no users), or add `ToggleStyle::RADIO` in this issue so the
  Mantine-style set stays complete.
- **D8** Optional: merge guiraffe-gpui-macros into guiraffe-macros (−1 crate; gpui-core then
  depends on guiraffe-macros).

## 6. Passage migration impact

Passage (`passage-gui` about 450 files, `passage-widgets` 5) imports `gpui_kit` 0.9.1 with git
patches. It needs the fold migration (`gpui_kit` → `guiraffe_gpui`) anyway; #299 adds the
following. Migration notes (no shims):

| Passage use (refs) | After #299 |
|---|---|
| `component::menu::{PopupMenu, PopupMenuItem, ContextMenuExt, DropdownMenu}` (107) | `guiraffe_components::menu::…`, same builders. `PopupMenu` also takes `.path()` to be drivable. Key context `PopupMenu` → `GrMenu`. |
| `component::tooltip::Tooltip` (97) | `guiraffe_components::Tooltip` (`new`, `element` unchanged). |
| `component::{Icon, IconName}` (66) | `guiraffe_components::Icon`, `guiraffe_icons::IconName`. |
| `component::button::{Button, ButtonVariants, ButtonCustomVariant}` (32) | `guiraffe_components::Button`; `.primary()` → `.variant(Variant::Filled)` (+ `.color`); `ButtonCustomVariant` → `Styled` overrides or a theme recipe (D3). |
| `component::input::{Input, InputState, InputEvent::Change}` (28) | `guiraffe_components::input::…`; `InputEvent::Change` → `InputEvent::Changed(source)`; `set_value` no longer emits. |
| `component::slider::{SliderState, SliderEvent::Release}` (19; mixer, knob, devices, piano HUD, accessible_slider) | `ValueControl` with `ValueStyle::SLIDER`/`FADER` (`ValueEvent` commit on release) (D4). |
| `Sizable`, `Disableable`, `Selectable`, `FocusableExt`, `Size` (29) | `guiraffe_core::props::…`; `Size::Small` → `Size::Sm`, etc. |
| `component::scroll::{Scrollbar, ScrollableElement, ScrollbarMode}` (8) | `guiraffe_layout::scroll::…`. |
| `base::test_support`, `TestTextExt` (13) | `guiraffe_gpui::observe::…`. |
| `component::theme::Theme::{global, update}`, `ActiveTheme` (5) | Read `cx.theme()` (`guiraffe_core::ThemeColors`); write through `GuiraffeTheme` + `guiraffe_core::apply`. Direct Kit theme writes go away. |
| `component::switch::Switch` (4) | `guiraffe_components::Switch` (or `ToggleControl`). |
| `component::dialog::{DialogAction, DialogClose, DialogFooter}` (4) | `guiraffe_overlays::Modal` slots. |
| `base::{Easing, Spring}` (3) | `guiraffe_motion::{Easing, Spring}`. |
| `component::popover::{Popover, PopoverState}` (2) | `guiraffe_components::Popover`. |
| `base::{Root, OverlayNode}`, `base::actions::Cancel` (5) | `guiraffe_core::{Root, OverlayNode, actions::Cancel}`. |
| `component::tab::{Tab, TabBar}` (1, meters) | `SegmentedControl` with `SegmentedStyle::TABS` (D4). |
| `component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState}` (1) | `guiraffe_components::ColorPicker` (same state/event names). |
| `component::progress::Progress` (1) | `guiraffe_components::Progress`. |
| `Side` | `guiraffe_core::Side`. |

Passage's protocol controls (`SegmentedControl` 116 refs, `ValueControl` 61, `XyPadControl` 5) are
unchanged. Passage uses none of the deleted wrappers (`ButtonControl`, `SelectControl`,
`MenuControl`, `TextInputControl`).
Estimate: a day of mostly mechanical edits for Passage. The slider move (D4) is the only
behavioural port. Ship the note with the WP15 release and tell Passage which rev to pin.
