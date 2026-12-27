# Architecture

```text
your app
  ├─ guiraffe-ui          ui!, #[component], DataUi documents
  ├─ components           layout, inputs, overlays, datagrid, sheet, charts, flow, ...
  ├─ app services         state, router, commands, windows, motion, tray
  ├─ guiraffe-core        theme tokens, style context, focus and press behavior
  └─ GPUI fork            elements, text, layout, GPU rendering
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

## Panics

A panic in code the app gives GUIraffe is caught at the call. The failed piece of work has no
effect on the state GUIraffe keeps, somebody hears about it, and the app goes on.

| Where | What a panic does |
|---|---|
| `ActionBus::dispatch`, a command, with or without a window | Takes back everything the action wrote to any `Store`: state, undo history and events still queued. The result is `ActionError::HandlerPanicked` or the commands' `Error::HandlerPanicked`, and interceptors' `after` sees it. |
| `ActionBus::dispatch_batch` | Takes back the whole batch. There are no outcomes, and the error has the index of the action. (A rejected action still keeps the ones before it.) |
| `ActionBus::query` | The answer is `ActionError::HandlerPanicked`. It has no app to report to. `ActionBus::actions` does the same. |
| A tool of `guiraffe-mcp` | Takes back everything it wrote. The client gets an error answer and the server goes on. |
| Bus interceptors | In `before` it is a veto. `after`, `begin_group` and `end_group` only watch, so the action stands. |
| Store events | The event changes nothing: its writes, effects and dispatches are dropped, and the next event runs. During a bus action or command, an event dispatched with `dispatch_now` fails the action too. |
| Selections, derived values, bindings | Keep their last value until the state changes again. The write stands. |
| Store interceptors, effect handlers | The write stands and the other effects run. |
| `DataUi` logic | Its patches are dropped and an optimistic input value goes back. |
| GPUI listeners, observers, subscriptions, deferred closures, foreground tasks, quit handlers | The callback is dropped and the ones after it run. An input event whose listener panicked counts as handled. A window whose close handler panicked stays open. |
| `render`, layout, prepaint and paint | **Ends the app**, after the panic hook has run. |

Reports go to `Store::on_error` for stores, and to `App::on_contained_panic` for all of these but `query`.
`guiraffe_core::crash::install` gives the app a `CrashReport` for every panic, contained or not,
with the message, the location and the last 32 bus actions and commands. GUIraffe sends it nowhere.

What cannot be taken back:

- The fields of a view, a control or a `Logic` stay as the panicking code left them. Keep state
  that must survive in a `Store`.
- Effects that have run, and events a control emitted before it panicked, which are still
  delivered.
- Events queued with `Store::dispatch` run after their action has finished, so each one succeeds
  or fails alone.

A half-built frame is not resumed. By the time `render` runs, the draw has moved the input handler
and the retained layers out of the last frame and used up the flags saying what changed, so there
is nothing sound to go on from. Leases on entities and windows still go back while it unwinds.

How it holds together:

- A dispatch is a transaction (`protocol::transaction`). A store joins it on its first write and
  keeps the inverse of each write made in place, so rolling back needs no copy of the state and
  success allocates nothing once warm.
- GPUI puts back what it moves onto the stack around a callback (`containment.rs` in the fork).
- Nothing relies on unwinding to be correct. With `panic = "abort"` the first panic writes its
  crash report and ends the process; `crates/abort-tests` runs in that profile.
- Test apps let panics through (`PanicPolicy::Propagate`), or a failed assertion in a callback
  would pass. Call `cx.set_panic_policy(PanicPolicy::Contain)` to test containment.

## One backend

GUIraffe always runs on its own GPUI, a fork of `gpui-fast` reached through the `guiraffe-gpui`
facade (there is no feature to choose a backend). It retains layout and paint for
unchanged subtrees, so a notified view re-renders on its own, without its ancestors. Upstream GPUI
is no longer tracked or tested.

## The GPUI fork

GUIraffe forks GPUI (GPUI Fast and its platform backends), GPUI Kit, Taffy and the Mermaid
renderer into workspace crates published under its own names (`crates/gpui*`, `crates/taffy`,
`crates/mermaid-renderer`); everything used unmodified stays a pinned crates.io dependency.
[docs/gpui-fork.md](gpui-fork.md) lists the crates and every local change. Code imports
`guiraffe_gpui` (the former `gpui_kit` umbrella's surface).
