# API stability

From 0.3 on, GUIraffe follows Cargo's version rules: a change that can break your app comes with a
new minor version before 1.0 (0.3 to 0.4), and never in a patch release. Migration notes are in
[docs/migrations](migrations).

The API is built so that most improvements need no such change:

- **You describe what to draw and what it depends on.** How GUIraffe caches, patches and layers it
  is internal, and can get faster under the same code.
- **Painters get a `PaintContext`**, not the window. It can gain methods.
- **Controls take props structs with defaults.** Write `..Default::default()`, and a new prop does
  not break you.
- **Events, errors and actions are `#[non_exhaustive]`.** Match them with a `_` arm. New variants
  can then arrive in a patch release.

## What is not covered

- **Items hidden from the documentation** (`#[doc(hidden)]`), and what the `test-support` features
  add.
- **The code editor's language types.** Completions, hovers, diagnostics and `Position` are
  `lsp-types` types, an input's text is a `ropey` `Rope`, and grammars are `tree-sitter` types.
  Those crates are before 1.0 or in beta. When one changes, these parts change in a minor version.
- **The forked crates' own API** (`guiraffe-gpui-core`, `guiraffe-taffy`, the Mermaid renderer).
  Import them through `guiraffe_gpui`. It keeps GPUI's names, but the fork does not follow Zed's.
- **Pixels and performance figures.** Sizes and colours come from theme tokens. A release that
  changes them on purpose says so in the [changelog](../CHANGELOG.md).
