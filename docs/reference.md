# Reference

Generate the API documentation with `cargo doc --workspace --no-deps --open`.

## Crates

### Foundation

| Crate | Provides |
|---|---|
| [`guiraffe-core`](../crates/core) | Theme, tokens, style context, focus and press behavior |
| [`guiraffe-layout`](../crates/layout) | Stack, Group, Grid, AppShell, Splitter and other layout |
| [`guiraffe-text`](../crates/text) | Text view (Markdown, HTML), the styled text view, the syntax highlighter (`syntect`, `tree-sitter-*` features), description list, text selection and the text input engine, moved from Kit (#299) |
| [`guiraffe-icons`](../crates/icons) | The Lucide icon set |
| [`guiraffe-motion`](../crates/motion) | Springs, transitions, presence, layout animation |

### Writing UI

| Crate | Provides |
|---|---|
| [`guiraffe-ui`](../crates/ui/README.md) | `ui!`, `#[component]` and DataUi |
| [`guiraffe-macros`](../crates/macros/README.md) | The macros behind `guiraffe-ui` |
| [`guiraffe-mocket`](../crates/mocket) | Import Mocket designs as DataUi documents |

### App services

| Crate | Provides |
|---|---|
| [`guiraffe-state`](../crates/state) | Event-driven store, effects, undo, selections |
| [`guiraffe-router`](../crates/router) | Typed routes, history, guards |
| [`guiraffe-commands`](../crates/commands/README.md) | Commands, keybindings, menus, Spotlight adapter |
| [`guiraffe-mcp`](../crates/mcp/README.md) | MCP server and script transport over the app's controls and stores, its commands, and tools of your own |
| [`guiraffe-windows`](../crates/windows) | Window registry, persistence, notification windows |
| [`guiraffe-tray`](../crates/tray) | System tray |
| [`guiraffe-dnd`](../crates/dnd) | Drag and drop, sortable boards, docking |

### Components

| Crate | Provides |
|---|---|
| [`guiraffe-components`](../crates/components) | Cards, typography, segmented control, stepper and more |
| [`guiraffe-inputs`](../crates/inputs) | Chips, tags, range slider, dropzone, date and time pickers |
| [`guiraffe-overlays`](../crates/overlays/README.md) | Modals, drawers, toasts, menus, Spotlight, system notifications |

### Data

| Crate | Provides |
|---|---|
| [`guiraffe-datagrid`](../crates/datagrid) | Virtualized data grid |
| [`guiraffe-sheet`](../crates/sheet) | Spreadsheet with formulas |
| [`guiraffe-tree`](../crates/tree) | Tree list and property grid |
| [`guiraffe-calendar`](../crates/calendar) | Year, month, week and day calendar |

### Visualization

| Crate | Provides |
|---|---|
| [`guiraffe-charts`](../crates/charts) | Grammar-of-graphics charts |
| [`guiraffe-flamegraph`](../crates/flamegraph) | Flame graphs |
| [`guiraffe-timeline`](../crates/timeline/README.md) | Gantt, tracks, dope sheet, curve and bar editors, event timeline |
| [`guiraffe-flow`](../crates/flow/README.md) | Node graph editor |
| [`guiraffe-flow-core`](../crates/flow-core/README.md) | The GPUI-free graph model |

### Documents

| Crate | Provides |
|---|---|
| [`guiraffe-code`](../crates/code/README.md) | Code viewer with annotations |
| [`guiraffe-markdown`](../crates/markdown/README.md) | Markdown viewer |
| [`guiraffe-mermaid`](../crates/mermaid/README.md) | Mermaid diagrams |
| [`guiraffe-chat`](../crates/chat/README.md) | Streaming agent chat |

### Tools

| Crate | Provides |
|---|---|
| [`guiraffe-cli`](../crates/cli/README.md) | The `guiraffe` command |
| [`guiraffe-devtools`](../crates/devtools/README.md) | Render inspector, profiler, state history |
| [`guiraffe-test`](../crates/test) | Snapshots, inspect and drive, render counters |
| [`guiraffe-showcase`](../crates/showcase) | Every component, live |

## Examples

These commands run from a checkout. To run the apps without one, see the
[install commands](../README.md#how-to-use-it).

| Example | Run |
|---|---|
| Showcase | `cargo run --release -p guiraffe-showcase` |
| Gallery: components working together as an app | `cargo run --release -p guiraffe-gallery` |
| Quickstart | `cargo run -p getting-started-examples --example 00_quickstart` |
| Tutorial apps | `cargo run -p getting-started-examples --example 01_hello` (through `06_router_store`) |
| Team tasks, written with `ui!` | `cargo run -p team-tasks` |
| Notifications and tray | `cargo run -p desktop` |

Several crates also have focused examples in their `examples` directory.

## Command line

Install it without a checkout:

```sh
cargo install --locked --git https://github.com/hivemind-ai-core/guiraffe \
  --rev 716d957e4cdd3c950099800dcee5d4210508117e \
  --debug guiraffe-cli
```


| Command | Does |
|---|---|
| `guiraffe new <dir> [--path <checkout>]` | Create an app with path dependencies on that checkout, or on the CLI's own source |
| `guiraffe add <crate>...` | Add GUIraffe crates to an app with path dependencies |
| `guiraffe dev` | Rebuild and relaunch on change |
| `guiraffe doctor` | Check the toolchain, system libraries and GPUI dependency |
| `guiraffe catalog --json\|--schema\|--markdown` | Print the DataUi catalogue |
| `guiraffe preview <file>` | Preview a DataUi document with reload |
| `guiraffe import <file>` | Convert a Mocket design |

## Features

- `devtools`: developer overlay. Absent from normal builds.
