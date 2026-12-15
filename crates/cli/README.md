# guiraffe CLI

Build with `cargo build -p guiraffe-cli`; the binary is `target/debug/guiraffe`.

- `guiraffe new my-app --path /absolute/path/to/guiraffe` creates a standalone Cargo app using the local GUIraffe checkout. The app includes typed routes, an event-driven store, a themed shell, overlays and the window manager. Existing directories are never overwritten.
- `guiraffe preview screen.guiraffe.json` opens a data-UI document and reloads it when saved. `--screen <id|name>` selects a screen in a Mocket document. Invalid saves show an error while keeping the last valid document; compatible live slot values survive a reload.
- `guiraffe import design.mocket.json --screen 'Order detail'` writes GUIraffe JSON to stdout and coverage diagnostics to stderr.

Generated apps depend on `guiraffe-gpui`, GUIraffe's GPUI fork (docs/gpui-fork.md), by path into the same checkout. The generated app must be built independently of this workspace to check dependency resolution.

The checkout's `Cargo.lock` is copied alongside. The scaffold tests check that `cargo metadata` resolves every `guiraffe-gpui*` crate from the checkout and that no upstream GPUI or GPUI Kit crate is in the graph. `guiraffe doctor` fails an app that also depends on `gpui-kit`, `gpui-fast`, `gpui-pre`, `gpui-base` or `gpui-component`.

Preview checks modification time and length every 300 ms on a background executor, where file reading and JSON parsing also run. UI template compilation currently happens when applying the loaded document on the UI thread. An idle poll does not update the preview entity. Changes that preserve both file length and modification time are not detected.

This is the initial `new`/`preview`/`import` tool. Code generation, packaging, devtools and additional app templates remain roadmap work. The source named by the generated path dependencies must remain available: the checkout, or Cargo's git cache for a CLI installed with `cargo install --git`. Published crate distribution is deferred.
