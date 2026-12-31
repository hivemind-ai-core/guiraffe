# guiraffe

One dependency for GUIraffe: `guiraffe::gpui` is GUIraffe's GPUI fork (`guiraffe-gpui`), and
`guiraffe::{core, layout, components, inputs, overlays, state, ui, motion, router, windows, icons}`
are the core crates. Larger blocks (`charts`, `datagrid`, `flow`, `markdown`, `timeline`, ...) are
behind a feature each; `full` enables them all except `devtools` and `mcp`.

Use one dependency and enable the larger blocks you need. For example, a timeline app uses

```toml
[dependencies]
guiraffe = { version = "0.3.2", features = ["timeline"] }
```

```rust
use guiraffe::{gpui::App, timeline::TracksView};
```

To upgrade, change the `guiraffe` version and run `cargo update -p guiraffe`.
The umbrella requires the compatible component versions for that release.
Individual crates keep their own versions and remain available separately.
