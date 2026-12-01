# Migrating to the one Disclosure (0.3, #229)

`Accordion` and `ExpandingList` are now one component: `Disclosure`, whose look and
behaviour come from a `DisclosureStyle`. The style is plain data with `const` presets; start
from one and override any field:

```rust
use guiraffe_components::{BodyHeight, Disclosure, DisclosureStyle};

let faq = Disclosure::new(items, DisclosureStyle::ACCORDION, vec![0], cx);
let cards = DisclosureStyle { body: BodyHeight::Reserved(72.), ..DisclosureStyle::EXPANDING_LIST };
let list = Disclosure::new(items, cards, Vec::new(), cx);
```

| Field | `ACCORDION` | `EXPANDING_LIST` |
|---|---|---|
| `variant` | `Contained` (also `Separated`, `Filled`) | `Rising` (elevated cards) |
| `chevron` | `End` | `End` |
| `multiple` | `false` | `false` |
| `body` | `Natural` | `Reserved(100.)`: fixed body, room reserved for one open card |
| `heading_level` | `Some(3)` | `None` |
| `escape_closes` | `false` | `true` |
| `focusable` | `None` | `None` |

The change event is one type for every style: `DisclosureChange(Vec<usize>)`, the sorted
open set; a style without `multiple` has at most one index in it. Spoiler stays separate.
There are no deprecated aliases: the old names are gone.

## Old call → new call

| Old | New |
|---|---|
| `Accordion::new(items, options, open, cx)` | `Disclosure::new(items, style, open, cx)` |
| `AccordionOptions::default()` | `DisclosureStyle::ACCORDION` |
| `AccordionOptions { variant, chevron, multiple, focusable }` | `DisclosureStyle { variant, chevron, multiple, focusable, ..DisclosureStyle::ACCORDION }` |
| `AccordionVariant::{Contained, Separated, Filled}` | `DisclosureVariant::{Contained, Separated, Filled}` |
| `AccordionChange(Vec<usize>)` | `DisclosureChange(Vec<usize>)` |
| `a.set_options(options, cx)` | `a.set_style(style, cx)` or `a.update_style(\|s\| ..., cx)` |
| `a.open()`, `a.set_controlled(..)` | unchanged |
| `ExpandingList::new(items, px(h), cx)` | `Disclosure::new(items, DisclosureStyle { body: BodyHeight::Reserved(h), ..DisclosureStyle::EXPANDING_LIST }, Vec::new(), cx)` |
| `ExpandingListChange(Some(i))` / `(None)` | `DisclosureChange(vec![i])` / `DisclosureChange(vec![])` |
| `l.open()` (`Option<usize>`) | `l.open().first().copied()` |
| `l.set_open(Some(i), cx)` / `(None, cx)` | `l.set_open(vec![i], cx)` / `(Vec::new(), cx)` (emits on change) |
| `l.set_focusable(f, cx)` | `l.update_style(\|s\| s.focusable = f, cx)` |
| `guiraffe_components::accordion::DisclosureBody` | `guiraffe_components::disclosure::DisclosureBody` |

## Documents

The `accordion` and `expanding-list` kinds are unchanged: they render `Disclosure` with the
`ACCORDION` and `EXPANDING_LIST` presets, keep their properties and keep their `change`
payloads (an index list, and one index or null).

## What Passage uses

Nothing: Passage does not use `Accordion` or `ExpandingList`.
