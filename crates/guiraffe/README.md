# guiraffe

One dependency for GUIraffe: `guiraffe::gpui` is GUIraffe's GPUI fork (`guiraffe-gpui`), and
`guiraffe::{core, layout, components, inputs, overlays, state, ui, motion, router, windows, icons}`
are the core crates. Larger blocks (`charts`, `datagrid`, `flow`, `markdown`, `timeline`, ...) are
behind a feature each; `full` enables them all except `devtools`.
