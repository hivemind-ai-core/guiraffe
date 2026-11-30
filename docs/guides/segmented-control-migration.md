# Migrating to the one SegmentedControl (0.3, #235)

`Tabs`, the old index-based `SegmentedControl`, the protocol `TabsControl` and `ChipGroup`'s
single-select mode are now one control: `SegmentedControl`, whose look and behaviour come
from a `SegmentedStyle`. The style is plain data with `const` presets; start from one and
override any field:

```rust
use guiraffe_components::{Orientation, SegmentedControl, SegmentedStyle};

let tabs = SegmentedControl::with_store(store, SegmentedStyle::TABS, cx);
let mixer = SegmentedStyle { orientation: Orientation::Vertical, ..SegmentedStyle::SEGMENTED };
control.update(cx, |c, cx| c.set_style(mixer, cx));
```

| Preset | Look | Indicator | Role | Arrows |
|---|---|---|---|---|
| `TABS` | underline | static | TabList/Tab | move focus, Enter selects |
| `TABS_VERTICAL` | underline strip | static | TabList/Tab | Up/Down move focus |
| `PILL_TABS` | pills on a track | static | TabList/Tab | move focus, Enter selects |
| `SEGMENTED` | track | spring | RadioGroup/RadioButton | select |
| `CHIPS` | outlined chips | static | RadioGroup/RadioButton | select |

There are no deprecated aliases: the old names are gone. The model is id-keyed (as `Tabs`
was); items built without an id (`SegmentedItem::new`, plain strings) get their position as
their id, so index-style code keeps working through the `*_index` methods.

## Old call → new call

### SegmentedControl (index-based)

| Old | New |
|---|---|
| `SegmentedControl::new(items, cx)` | unchanged (style `SEGMENTED`) |
| `SegmentedItem::new(label)` and its builders | unchanged; `tooltip_text()` takes `truncated: bool` |
| `SegmentedEvent::Changed(index)` | `SegmentedEvent::Selected { id, index, source }` (an enum with `Closed` and `Reselected` too: match with `let ... else`) |
| `SegmentedSelected { index, source }` | `SegmentedEvent::Selected { index, source, .. }` |
| `c.selected()` (0 when none) | `c.selected_index(cx)` (`Option<usize>`) |
| `c.selection()` | `c.selected_index(cx)` |
| `c.set_selected(i, cx)` | `c.set_selected_index(Some(i), cx)` |
| `c.set_selection(opt, cx)` | `c.set_selected_index(opt, cx)` |
| `c.select(i, cx)` | unchanged (emits `Selected` with `Source::Host`) |
| `c.set_size(Some(s), cx)` | `c.update_style(\|st\| st.size = Some(s), cx)` |
| `c.set_full_width(b, cx)` | `c.update_style(\|st\| st.full_width = b, cx)` |
| `c.set_overflow(m, cx)` | `c.update_style(\|st\| st.overflow = m, cx)` |
| `c.set_focusable(Some(b), cx)` | `c.update_style(\|st\| st.focus = st.focus.tab(b), cx)` |
| `c.set_item_disabled(i, b, cx)` | `c.set_item_disabled(SegmentId(i as u64), b, cx)` (auto ids are positions) |
| `c.items()` | `c.items(cx)` |
| `c.is_enabled(i)` | `c.is_enabled(i, cx)` |
| `c.overflow()` | `c.style().overflow` |
| `SegmentedAction::Select(i)` | `SegmentedAction::select_index(i)` (or `select(id)`) |
| `segment_selection(theme)` | `segment_selection(theme, None)` |
| bus `select` with a number | the item **id** (equal to the index for auto ids); `{ "index": n }` or `set_value` for an index |

### Tabs

| Old | New |
|---|---|
| `Tabs` | `SegmentedControl` |
| `TabId(n)` | `SegmentId(n)` |
| `TabItem::new(id, label)` | `SegmentedItem::keyed(id, label)` |
| `TabItem::icon(IconName)` | `SegmentedItem::icon(..)` (any `IconNamed`) |
| `TabsDoc::new(tabs)` / `doc.tabs()` | `SegmentedDoc::new(items)` / `doc.items()` |
| `tabs_store(doc, cx)` | `segmented_store(doc, cx)` |
| `Tabs::new(store, TabsOptions::default(), cx)` | `SegmentedControl::with_store(store, SegmentedStyle::TABS, cx)` |
| `TabsOptions::default().vertical()` | `SegmentedStyle::TABS_VERTICAL` |
| `.variant(TabsVariant::Pill)` | `SegmentedStyle::PILL_TABS` (`look: SegmentedLook::Track`) |
| `.size(s)` / `.strip_width(w)` / `.reselect_events(b)` / `.selected_color(c)` | the style fields `size: Some(s)`, `strip_width: Some(w)`, `reselect_events`, `selected_color` |
| `.overflow(false)` | `overflow: SegmentedOverflow::Clip` (`Menu` is the `TABS` default) |
| `TabsOptions::trailing` | `c.set_trailing(Some(..), cx)` |
| `SetTabs(tabs)` | `SetItems(items)` |
| `SetSelected(id)` | `SetSelected(Some(id))` |
| `TabsEvent::Selected(id)` | `SegmentedEvent::Selected { id, .. }` |
| `TabsEvent::Closed { id, selected }` | `SegmentedEvent::Closed { id, selected, .. }` |
| `TabsEvent::Reselected { id, source }` | unchanged shape, `SegmentedEvent::Reselected` |
| `t.selected(cx)` | `t.selected_id(cx)` |
| `t.set_size/set_variant/set_orientation/set_selected_color/set_overflow/set_reselect_events` | `t.update_style(\|s\| ..., cx)` |
| `t.size()`, `t.variant()`, `t.orientation()`, `t.selected_color()` | `t.style().size`, `.look`, `.orientation`, `.selected_color` |
| `t.focused_tab()` | `t.focused_item()` |
| `t.overflowed(cx)`, `t.set_hidden(..)`, `t.reselect(..)`, `t.perform(..)` | unchanged names (`perform` takes a `SegmentedAction`) |
| `TabsAction::Select(id)` / `Close(id)` | `SegmentedAction::select(id)` / `close(id)` |
| `TabsOrientation` | `Orientation` (shared with meters) |
| `tab_step(key, o)` | `arrow_step(Arrow, o)` |
| `strip_width(&options)` | `strip_width(&style, size)` |

### TabsControl and ChipGroup

| Old | New |
|---|---|
| `TabsControl::new().tabs(labels).path(p).build(window, cx)` | `SegmentedControl::new(labels, cx)`, `set_style(SegmentedStyle::TABS)`, `SegmentedControl::register(&c, p, window, cx)` |
| `TabsControl` `select(index)` on the bus | `select` with an id or `{index}`, or `set_value(index)` |
| `ChipGroup::new(labels, false, cx)` | `SegmentedControl::new(labels, cx)` with `SegmentedStyle::CHIPS` (then `set_selected_index(None, cx)` for an empty start) |
| `ChipGroup::new(labels, true, cx)` | `ChipGroup::new(labels, cx)` |

### Documents

`segmented-control` and the new `tabs` kind are the same control with a `preset` property
(`tabs`, `tabs-vertical`, `pill-tabs`, `segmented`, `chips`); their defaults are `segmented`
and `tabs`. `chip-group` with `multiple: false` renders the `chips` preset.

## What Passage uses

`SegmentedControl::new`, `SegmentedItem::new` and its builders, `SegmentedEvent::Changed`,
`selected()`, `selection()`, `set_selected`, `set_selection`, `set_size`,
`set_item_disabled`, `select`; and `Tabs`, `TabsOptions::default()` (with `.vertical()`),
`TabsDoc::new`, `TabItem::new`, `TabId`, `tabs_store`, `SetTabs`, `SetSelected`,
`TabsEvent::{Selected, Closed, Reselected}`, `overflowed`. Every one is in the tables above.
The mixer's vertical density switch (daw#1137) becomes
`SegmentedStyle { orientation: Orientation::Vertical, ..SegmentedStyle::SEGMENTED }` with
icon-only `SegmentedItem`s and tooltips: a radio group stepped with Up/Down.
