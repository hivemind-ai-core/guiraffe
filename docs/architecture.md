# Architecture

```text
your app
  ├─ guiraffe-ui          ui!, #[component], DataUi documents
  ├─ components           layout, inputs, overlays, datagrid, sheet, charts, flow, ...
  ├─ app services         state, router, commands, windows, motion, tray
  ├─ guiraffe-core        theme tokens, style context, focus and press behavior
  └─ GPUI Kit + GPUI      widgets, text, layout, GPU rendering
```

Each crate is usable without the others above it. `guiraffe-state` is optional.

## Building blocks

- A **component** is a value built during render, like `Card::new()`. It has no identity.
- A **control** is backed by an entity that owns interaction state and emits typed events, like a
  grid or a picker. Create its state once and render it as often as you like.
- A **document** is JSON compiled once into a template with slots. Changes patch slots.

[API conventions](contributing/api-conventions.md) defines the rules all three follow.

## Style flows down

Containers provide size, spacing, density and radius through an inherited style context, and
widgets read it. A prop on one widget is an escape hatch. Colors come from semantic theme tokens,
so states keep their contrast across schemes.

## Work follows change

- State that changes often lives in a small view, which notifies only itself.
- Large collections are virtualized or culled to the viewport.
- Caches have a bound or an owner that releases them.
- Undo history is bounded the same way everywhere (store history, grid and sheet, flow editor):
  `HistoryLimits { max_steps, max_weight }`. Each step's weight (approximate bytes) is provided or
  estimated once, when it is recorded. Over a limit the oldest steps go first; the newest is
  always kept. An undo group is one step and is dropped whole.
- Parsing, sorting, layout of large graphs and recalculation run off the UI thread and cancel when
  superseded.

## One backend

GUIraffe always runs on its own GPUI, the vendored `gpui-fast` (enabled through the workspace
`gpui-kit` dependency; there is no feature to choose a backend). It retains layout and paint for
unchanged subtrees, so a notified view re-renders on its own, without its ancestors. Upstream GPUI
is no longer tracked or tested.

## Vendored patches

GUIraffe patches GPUI, GPUI Kit, Taffy and the Mermaid renderer. [vendor/README.md](../vendor/README.md)
lists every change. Apps outside the workspace must repeat the `[patch.crates-io]` table, which
`guiraffe new` does for you and [getting started](getting-started.md#create-your-own-app) shows for git
dependencies.
