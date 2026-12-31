# GUIraffe's GPUI fork

GUIraffe builds on its own fork of GPUI (Longbridge's GPUI Fast), GPUI Kit, Taffy and the Mermaid
renderer. The forked crates are ordinary workspace members under `crates/`, published under
GUIraffe names; there is no `[patch.crates-io]` and no `vendor/` directory. Crates used
unmodified stay normal crates.io dependencies, pinned to exact versions.

GUIraffe code depends on `guiraffe-gpui` (`use guiraffe_gpui::...`): GPUI, its platform, the
element extensions and UI test observation. GPUI Kit's own layers were merged into
GUIraffe's crates (`guiraffe-text`, `guiraffe-layout`, `guiraffe-components` and others, #299).
Applications can take everything through the `guiraffe` umbrella crate instead
(`guiraffe::gpui`, `guiraffe::components`, ...; larger blocks behind features).

## Publishing changed crates

Give each changed crate its own new `[package].version`, replacing `version.workspace = true`
on its first independent release. Leave the workspace baseline and compatible dependency
minimums alone. Raise a minimum only when the code requires a newer dependency.
Refresh the workspace and standalone lockfiles and commit the changes.

Run `scripts/publish.sh` to review the plan. It compares with the previous version tag
(override with `RELEASE_BASE=v0.3.1`), ignores test-only and Markdown edits, and checks for
missing or unnecessary version bumps. Review shared workspace changes and files outside
crate directories separately. The order comes from `scripts/publish-order.txt`.
Run `scripts/publish.sh --dry-run` to verify the selected packages together, then
`scripts/publish.sh --go` after release gates pass. Rerunning skips published versions.

The repository tag and `guiraffe` umbrella share the batch version. In
`crates/guiraffe/Cargo.toml`, raise the dependency minimums for the changed crates,
preserving optional features. Include a direct minimum for a transitive fix when
an unchanged facade would otherwise allow an older lockfile to retain the bug.
Consumers can update just `guiraffe`. Leave unrelated crates at their own versions.

## Platforms

Linux (Wayland, X11), macOS and Windows. `cargo check --target x86_64-pc-windows-msvc`
passes from Linux. A macOS check needs a macOS host: `guiraffe-gpui-apple`'s build script stitches
the Metal shaders only when the build host is macOS.

## Crates

| Directory | Package (lib) | Forked from | Why it is forked |
| --- | --- | --- | --- |
| `crates/gpui` | `guiraffe-gpui` (`guiraffe_gpui`) | `gpui-kit` 0.9.1 | The facade; GPUI Fast is the only backend |
| `crates/gpui-core` | `guiraffe-gpui-core` (`gpui`) | `gpui-fast` 0.1.15 | The local changes below |
| `crates/gpui-macros` | `guiraffe-gpui-macros` (`gpui_macros`) | `gpui-fast-macros` 0.1.15 | Rewrites `gpui::` paths to the facade (the rewrite `gpui-pre-macros` 0.3.12 carried for `gpui-kit`) |
| `crates/gpui-platform` | `guiraffe-gpui-platform` (`gpui_platform`) | `gpui-fast-platform` 0.1.15 | Depends on the forked core; Linux, macOS and Windows only (no iOS, which needed `gpui-pre-ios`, and no web) |
| `crates/gpui-linux` | `guiraffe-gpui-linux` (`gpui_linux`) | `gpui-fast-linux` 0.1.15 | Wayland pacing, presentation trace, power listener, custom cursors (below) |
| `crates/gpui-wgpu` | `guiraffe-gpui-wgpu` (`gpui_wgpu`) | `gpui-fast-wgpu` 0.1.15 | Depends on the forked core |
| `crates/gpui-macos` | `guiraffe-gpui-macos` (`gpui_macos`) | `gpui-fast-macos` 0.1.15 | Depends on the forked core |
| `crates/gpui-apple` | `guiraffe-gpui-apple` (`gpui_apple`) | `gpui-fast-apple` 0.1.15 | Depends on the forked core |
| `crates/gpui-windows` | `guiraffe-gpui-windows` (`gpui_windows`) | `gpui-fast-windows` 0.1.15 | Depends on the forked core |
| Text, layout, motion, core, dnd and others | `guiraffe-text`, `guiraffe-layout`, ... | `gpui-base` 0.9.1 | Merged into GUIraffe's own crates (#299); the crate is gone |
| Components, overlays and others | `guiraffe-components`, `guiraffe-overlays`, ... | `gpui-component` 0.9.1 | Merged into GUIraffe's own controls (#299); the crate is gone |
| `crates/icons` | `guiraffe-icons` (`guiraffe_icons`) | `gpui-kit-assets` 0.9.1 | Absorbed into guiraffe-icons with a generated IconName and a compact component bundle (#299) |
| `crates/taffy` | `guiraffe-taffy` (`taffy`) | `taffy` 0.15.1 | Scratch reuse (below) |
| `crates/mermaid-renderer` | `guiraffe-mermaid-renderer` (`mermaid_rs_renderer`) | `mermaid-rs-renderer` 0.3.1 | Layout and routing changes ([proposal](gpui-fork/upstream-mermaid.md)) |

Forked crates keep the upstream library names, and dependents name the package through a
dependency alias (`gpui = { package = "guiraffe-gpui-core", ... }`), so their sources did not
change. All are version 0.1.0; the description names the upstream crate and version.

Unmodified dependencies from crates.io, pinned with `=`: Zed's utility crates
`gpui-pre-collections`, `-util`, `-sum-tree`, `-scheduler`, `-refineable`, `-shared-string`,
`-http-client`, `-bench-metrics` (0.3.12, which GPUI Fast itself uses; Kit base and component use
the same `sum-tree`).

The browser backend (`gpui-fast-web`) and wasm support are dropped: the platform crate, the facade
and the assets crate have no wasm code or wasm-only dependencies. Kit base and component still
contain upstream `cfg(target_family = "wasm")` branches, which are never compiled.

`gpui-pre` (upstream GPUI) is gone. Kit 0.9.1 compiled it into every build because `gpui-base`,
`gpui-component`, `gpui-kit-assets` and `gpui-kit` depended on it unconditionally; the
`gpui-fast` feature and every `cfg(feature = "gpui-fast")` are removed, so the Fast core is the
only path. Rows in the change tables below that say "Both" or name `gpui-pre` describe changes
that were made to both cores; only the `gpui-fast` (now `crates/gpui-core`) half remains.

Proposals written for upstream (not sent; no upstream PRs are planned):
[GPUI](gpui-fork/upstream-gpui.md), [GPUI Kit](gpui-fork/upstream-gpui-kit.md),
[Mermaid renderer](gpui-fork/upstream-mermaid.md).

## Licensing

Every forked crate keeps its upstream license (Apache-2.0; Taffy and the Mermaid renderer as
published) and its `LICENSE` file, and carries a `NOTICE` naming the upstream crate, version
and copyright holder and stating that GUIraffe modified it. GUIraffe's own crates are Apache-2.0 (root `LICENSE`, `NOTICE`, `THIRD_PARTY_LICENSES.md`); taffy and mermaid-renderer stay MIT.
Test fonts in `crates/gpui-core/test-assets/fonts` (IBM Plex Sans, Lilex) are under the SIL Open
Font License; their license files sit beside them.

## Kit pruning (#299)

Kit controls GUIraffe has its own of, and Kit extras nobody uses, are deleted rather than kept
(plan `docs/plans/299-kit-consolidation.md`): charts and plot (with the `IntoPlot` derive),
accordion (styled), alert, attachment, breadcrumb, bubble, carousel, clipboard, collapsible,
combobox, command, diff, empty, form, grid layout, group box, inspector, link, marker, message,
message scroller, nav stack, number and OTP inputs, pagination, progress circle, questionnaire,
radio, rating, setting, shimmer, sidebar, speech (the `speech` feature), status bar, stepper,
table, tag, title bar, toggle (group), toolbar and tree. rust-i18n is gone: Kit's strings are
English literals. The input context menu is always drawn by GPUI (`input_menu`); the macOS and
Windows native menus are deleted.

The Kit crates are absorbed, and nothing is imported under a `kit` path from
`guiraffe-components` any more. Each control is the one GUIraffe control of its name in
`guiraffe-components`; the dock and its tab bar are in `guiraffe-dnd`, the calendar and time field in
`guiraffe-inputs`, dialogs, drawers and toasts in `guiraffe-overlays`, the resizable panels, scrolling
and virtual list in `guiraffe-layout`, text in `guiraffe-text` and the icons in `guiraffe-icons`.

There is one theme. `GuiraffeTheme` is installed with `guiraffe_core::apply`, which resolves it into
`guiraffe_core::Theme`, the colours, fonts and radii every control reads. Kit's theme, its JSON themes
and its gradient tokens are gone.

A crate that derives its own global from the theme (text view defaults, scrollbar and resize handle
looks) registers a `ThemeLayer` (`register_theme_layer`), which `apply` and scoped themes run. `guiraffe_components::init` runs
`guiraffe_core::init` and keeps a theme applied before it; `guiraffe_overlays::init` runs both and
adds the window layers. Initializing again is a no-op.

The window root, overlay stack, popup positioning and focus traps are in `guiraffe_core::root`. Each
crate adds its own `RootPlugin`, and `RootPlugin::ORDER` sets which is drawn on top. Code that builds
observation types uses `cfg(guiraffe_test_support)` from the facade's `links` metadata (see the
facade README), never its own `test-support` feature.

Kit motion is `guiraffe_motion::kit`, the control props `guiraffe_core::props`, the scroll blocks
and resizable engine `guiraffe_layout` (`scroll`, `splitter_engine`;
they read a `ChromeTheme` the Kit theme projects), and the text view, text selection, input engine
and global state `guiraffe-text`.

The Kit theme is split the same way. `guiraffe_core::color_theme` holds the plain data: the
colour table (`ThemeColors`, `ThemeTokens`), `ThemeMode`, the highlight theme with its defaults
(the default theme file lives there too), and the `ColorTheme` global blocks read through
`ActiveColorTheme`. List, notification and sheet settings are globals of their own. Kit fills
all of them in `Theme::sync_base` and in every `Theme::derive` scope, like `ChromeTheme`.
Kit's styled text view (`guiraffe_text::styled`), the syntax highlighter
(`guiraffe_text::highlighter`, with the `syntect` and `tree-sitter-*` features) and the
description list are in `guiraffe-text`. Kit forwards its features to it and builds its
highlighter glue against the features `guiraffe-text` was actually built with (the
`guiraffe_tree_sitter` and `guiraffe_syntect` cfgs, via `links` metadata), so a crate that
enables a highlighter only on `guiraffe-text` still builds Kit.

## Lints and tests

The forked crates are in the gate like any member: `cargo fmt` applies, and clippy runs with
`-D warnings`, but each forked manifest allows the clippy `style`, `complexity` and `perf` groups
plus `single_range_in_vec_init` (and `duplicate_mod` in the backends that share test fixtures by
path); Taffy and the Mermaid renderer add crate-level allows in `lib.rs`. Tightening this is
issue #129. Their lib tests run in `cargo test --workspace`; the fonts, images and fixtures they
read live in `test-assets/` beside the crate, and tests that share a sibling crate's fixture
reach it by a relative path (they compile in the workspace, not from a packaged crate).

## Change history

Carried over from the former `vendor/README.md`. Paths are relative to the forked crate (`gpui-fast/` is `crates/gpui-core/`, `gpui-fast-linux/` is `crates/gpui-linux/`).

## GPUI changes

GUIraffe builds only on `gpui-fast` (the gpui-kit `gpui-fast` feature is on in the workspace
dependency). The `gpui-pre` patch stays anyway: GPUI Kit 0.9.1 (`gpui-base`, `gpui-component`)
depends on `gpui-pre` unconditionally as its `gpui` dependency, so it must still resolve and
compile even though nothing renders through it. Its local changes below are no longer tested and
can go when GPUI Kit is folded into GUIraffe.

The root Cargo manifest patches the crates.io packages `gpui-pre 0.3.12`
(Zed snapshot `d2a4fb6`) and `gpui-fast 0.1.15` (Longbridge). Each directory
retains the published crate sources, manifests and Apache 2.0 license.
Registry extraction markers are omitted. The GPUI Kit pin is `=0.9.1`.

The root and standalone comparison app also patch `gpui-fast-linux 0.1.15`.
On Wayland, a previously presented surface with callback demand can request
another compositor tick through a commit that keeps its current buffer.
The platform still parks when demand ends and uses its timer for bootstrap
and outstanding presentation retries where a callback may never arrive.
The change uses the existing single pending callback slot per window.
With `GPUI_WAYLAND_PRESENTATION_TRACE=1`, the Wayland backend also
requests `wp_presentation` feedback for buffer submissions. Set
`WAYLAND_DEBUG=client` to see those timestamps in the protocol log.
The system power mode listener (a D-Bus connection to power-profiles-daemon)
starts with the first display connection instead of when the app registers
its callback. A headless platform has no frames to pace and opens no
connection, so a headless process exits with the same memory every run
(the mermaid soak's leak check flipped on its teardown state).

| File | Local change |
| --- | --- |
| Both `src/scene.rs` | Changes `Path::vertices` to an `Arc<Vec<_>>`-backed `PathVertices` wrapper. Scene replay, insertion and fast gather share vertices. Mutation detaches via `Arc::make_mut`. Scaling still computes device-space coordinates in the same order. |
| Both `src/elements/list.rs` | Retains the measurement tree when the viewport produces identical sizes and readiness. Changed records still follow the existing measurement update path. |
| Both `src/arena.rs` | Invalidates the token before dropping values. Resets it in place when no handles survive and allocates a new token when a stale handle still owns the old one. |
| Both `src/window.rs` | Exposes a test-support observer at the completed scene swap, so frame regressions capture drawn and retained paint. |
| Both `src/window.rs` | Exposes the rendered path count under test support so the allocation test verifies replay produced all 1,000 paths. |
| `gpui-fast/src/window.rs` | Adds `Window::on_any_mouse_event` so gestures can share one paint-time listener across mouse moves, releases and window exits. Typed listeners use the same registration path. |
| `gpui-pre/src/scene.rs` | Sorts paths in place by draw order and sequential `PathId`. Other primitive kinds share a reusable stable sort permutation capped at 65,536 entries per scene. |
| `gpui-pre/src/window.rs`, `gpui-pre/src/view.rs`, `gpui-base/src/root.rs` | Kit opts its viewport root into cached layout and paint. Refresh and child invalidation rebuild as usual. The root prepaints live when accessibility is active. |
| `gpui-pre/src/window.rs`, `gpui-pre/src/element.rs` | Reuses exact global element ID paths from 64 direct-mapped slots per window. Collisions compare complete paths before reusing a value. IDs still use their original backing and equality. |
| `gpui-pre/src/key_dispatch.rs` | Keeps the replay stack inline for up to 32 dispatch ancestors. Deeper trees spill into a temporary buffer. |
| Both `src/keymap/context.rs` | Shares immutable key context entries during retained dispatch replay and detaches on mutation. |
| Both `src/window.rs` and `src/elements/div.rs` | Shares test-only bounds selector strings across replay records and lookup maps. |
| `gpui-fast/src/window.rs`, `gpui-fast/src/fast/rounded_clip*.rs` | Reuses the preceding compiled scene after a complete replay with matching layer metadata. |
| `gpui-pre/src/tab_stop.rs`, `gpui-fast/src/fast/tab_stop.rs` | Upstream reuses tab lookup and order buffers across frames. Fast builds its query index on demand and drops it at frame clear. Both retain tab insertion history capacity. Group paths and insertion order resolve ties. |
| `gpui-pre/src/text_system/font_features.rs` | Shares one empty font feature vector across default styles. |
| `gpui-fast/src/fast/layers/paint.rs` | Keeps shared backing when all vertex masks are empty and preserves clipping for custom masks. |
| `gpui-fast/src/fast/paint_record.rs`, `gpui.rs`, `fast/mod.rs` | `PaintRecord` with `Window::record_paint`/`replay_paint` (owned copies of a closure's scene operations, replay refused under another scale factor, content mask or opacity) and `Path::<Pixels>::translated`, for GUIraffe's cached canvas (#240). Own module; the other files only declare and export it. Lib tests in the module. |
| `gpui-fast/src/fast/path_cache.rs` | Converts the path-cache test fixture from a vector to the wrapper. |
| `gpui-fast/src/global_scope.rs` (new), `app.rs`, `gpui.rs` | **Global scopes (#268).** `GlobalScope` (values for some global types), kept by the app under a `GlobalScopeId` (`App::insert_global_scope` / `remove_global_scope`; ids are never reused). While one is active (`enter_global_scope` / `leave_global_scope`, a thread-local id), `App::global` and `try_global` answer from it for the types it holds; `global_mut` and `set_global` reach the app's own globals. Outside a scope a read costs one comparison; entering allocates nothing. GUIraffe's theme scopes are built on it and carry the id in the `InheritedState` word. Tested in `crates/core/tests/global_scope.rs`. |
| `gpui-fast/src/window.rs`, `fast/splice.rs` | `DeferredDraw` captures the embedder's inherited word where the draw was deferred and enters it around the deferred prepaint and paint (and keeps it when a deferred draw is reused), so a popup laid out inside a style context or theme scope also paints inside it (#268). A guard (`inherited::Entered`) leaves the word even if the draw panics. `Window::retained_inherited_states(f)` calls `f` with every word the drawn frame keeps (retained layouts and rebuilds, deferred draws, kept layer layouts), so the embedder frees only state no view can be put back in. |
| `gpui-base/src/theme.rs` | `Theme::global` and the crate's `ActiveTheme::theme` return `&Theme` (a per-thread default when none is installed) instead of cloning the whole theme on every read (#268). |
| `gpui-component/src/theme/mod.rs`, `text/mod.rs` | `Theme::derive(edit) -> DerivedTheme`: a copy with `edit` applied and tokens reconciled, plus the Base theme and text view defaults it projects, installing nothing; what a scoped theme puts in effect (#268). |
| Both `src/inherited.rs`, `src/gpui.rs` | Add `InheritedState` / `set_inherited_state`: a one-word hook for state an embedder keeps outside the window while an element lays out its children (GUIraffe's style context stack). Upstream only declares it; it renders every view inside its ancestors. |
| `gpui-fast/src/window.rs`, `gpui-pre/src/window.rs` | `Window::is_dispatching_held_key()`: whether the key event being dispatched is an auto-repeat. Keystroke interceptors and observers receive a `KeystrokeEvent` without `is_held`, and the command ribbon's leader needs it: telling repeats apart by time and key-ups dropped quick presses whenever the key-up went elsewhere (#148). One bool set at the top of `dispatch_key_event`. |
| `gpui-fast/src/window.rs` | `Window::text_input_focused()`: whether a text entry holds focus, from the private `focused_text_input` the draw already keeps, and only while focus is still on it, so blur and Escape show at once. Lets a pointer-targeted single-key shortcut give way to typing (#260). |
| `gpui-fast/src/fast/quarter_turn.rs` (new), `window.rs`, `fast/glyphs.rs`, `fast/mod.rs`, `gpui.rs`, `scene.rs`, `fast/patch.rs`, `fast/layers/verify.rs` | **Quarter-turned text (#262).** `Window::with_quarter_turn(turn, turned_bounds, f)` and `QuarterTurn::{Ccw, Cw}`: `f` paints text upright in the unturned box (width and height swapped), and every glyph sprite painted inside carries a quarter-turn matrix onto the turned box, its translation rounded to a whole device pixel so glyphs stay crisp. The wgpu shader already applies sprite matrices and clips the turned quad in window space, so each sprite carries the current content mask mapped back into the window. Inside the scope `content_mask()` is in the unturned box (the real mask mapped in, exact for quarter turns), so a mask pushed inside clips turned glyphs as it would upright ones; the line painter's glyph culling uses it, and `paint_layer` clips its layer bounds by it and maps them back out. `cover_bounds` is `pub(crate)` for this. Subpixel antialiasing is off for turned glyphs; emoji (no matrix on polychrome sprites) are drawn upright where the turned glyph would be. The scene (and the frame patch and layer verifier, which must agree with it) now keeps and orders a sprite with a non-unit matrix by its transformed bounds (`scene::inserted_bounds`); before, the untransformed bounds dropped glyphs a turn carried into the mask. Other primitives are kept exactly as before. Outside a scope nothing changes but an `Option` check per glyph. Unit tests in the module. |
| `gpui-fast/src/app/entity_map.rs` | `EntityMap::insert` no longer records an access for the new entity. Creating an entity while a view renders (a parent mounting a child view, a list mounting a row) made the creator depend on everything the child later did, so the first store edit of a freshly mounted bound control rebuilt its parent once. Reads through the handle still record. `ui` binding tests and `bench/tests/bound.rs` cover the first edit. |
| `gpui-fast/src/fast/dependencies.rs` | `RenderDependencies::union` keeps the other side's write windows when that side read nothing. Before, a view whose own prepaint and paint read nothing, but whose nested views wrote an entity it read while rendering (a focused text input storing its layout in the state its component configured), lost those windows. The writes then looked foreign, so every edit of a nested row rebuilt the view around it instead of splicing it. A fully mounted 1k to 10k row list now splices its page and copies the unchanged rows as ranges, using the existing retained/splice machinery. The `fully_visible_row_edits_splice_the_page` bench test covers this in release builds. |
| `gpui-fast/src/fast/quad_batch.rs` (new), `scene.rs`, `fast/scene.rs`, `fast/patch.rs`, `fast/paint_record.rs`, `fast/moved.rs`, `fast/composition.rs`, `fast/rounded_clip_scene.rs`, `fast/layers/{background,lists,overlay,paint,scene,tiles,verify}.rs`, `window.rs`, `gpui.rs` | **Quad batches (#277).** `PaintOperation::Quads(QuadRun)`: many quads, possibly overlapping, as one scene entry. `Scene::insert_quads` inserts the run's clipped bounding box into the bounds tree once (or takes its layer's order) and appends its quads to `scene.quads` at that one draw order; the stable draw-order sort and the instanced quad pipeline keep them in push order, so the renderer is unchanged. The run's quads (device pixels, masked) are an `Arc<Vec<Quad>>`: replays, paint records and patches share it; `QuadBatch` double-buffers it so a rebuild refills the buffer from two builds ago; `replay_paint_at` moves runs into per-record buffers used in turn, like `moved_paths`. Public: `QuadBatch`, `QuadBatchBuilder`, `Window::build_quad_batch(batch, origin, ..)` / `paint_quad_batch(batch, origin)`: a batch keeps the origin it was built at, and painting at another origin by whole device pixels offsets the kept quads into two buffers used in turn (a fractional move asks for a rebuild); test support `painted_scene_entries`, `painted_quad_count`. `SceneSlots` gives a run the slot of its first quad; a frame patch replaces a run with one of as many quads under the same mask in place. Scroll-layer content expands runs to the equivalent layer of quads (`expand_runs`, `insert_quads_expanded`), since tiles, overlays and background baking look at it primitive by primitive. Tested in `crates/components/tests/{retained_quads,quad_batch_visual}.rs` and `bench/tests/quad_batch.rs`. |
| `gpui-fast/src/fast/high_water.rs` (new), `window.rs`, `fast/dependencies.rs` | **Frame buffers shrink after a lasting drop.** The element-state map, the element-state access log, the tab-stop history and the entity access log are trimmed once their use has stayed under a quarter of their capacity for 8 frames in a row, to twice what they used then; buffers under 64 KiB are left alone. Steady and alternating frames never trim, so an unchanged repaint still allocates nothing. Replaces the accepted 0.2 exception that kept them at their peak. |
| `gpui-fast/src/fast/dependencies.rs`, `fast/retained.rs`, `fast/splice.rs`, `fast/patch.rs`, `fast/bounds_tree.rs` | **Fewer allocations per re-rendered view.** `RenderDependencies::default`, a new record's hovers, layout keys and placeholder context, and empty paint hover lists share per-thread empty `Rc`s. A splice gap reuses the text-style, content-mask and element-offset stacks the last one left. The patch reuses its slot and nearby-bounds buffers. A re-rendered view allocates 8, 20 and 76 times (an empty, a plain and a component view), down from 29, 41 and 103 (`docs/performance.md`). |
| `gpui-core/src/fast/{retained,splice,patch}.rs` | **Late hover changes (#304).** When a copied hitbox changes hover during paint, the next draw checks each retained view’s own hover reads in the dependency walk. Its ancestors may splice around it. |
| `gpui-fast/src/fast/patch.rs` (new), `window.rs`, `fast/splice.rs`, `fast/scene.rs`, `scene.rs`, `fast/bounds_tree.rs`, `fast/layout.rs`, `taffy.rs`, `text_system/line_layout.rs`, `text_system.rs`, `fast/global_id.rs`, `fast/dependencies.rs`, `fast/tab_stop.rs`, `fast/composition.rs`, `fast/tracked_entities.rs`, `fast/interactivity.rs`, `fast/layers/invalidate.rs`, `fast/retained.rs`, `app/entity_map.rs`, `gpui.rs` | **Patched frames.** An idle non-list scroll container with no retained layer record paints into the ordinary frame and allows sibling patches (#310). When exactly one cached view has to be built again, and nothing else that a frame depends on changed since the last one, the view is built into a small scratch frame. Nothing else may have changed: no pointer, focus, scroll, layer, drag, prompt, accessibility, composition surface or global, and no state version or entity outside the records' own reads. If the view comes out the same shape as it was drawn, it is patched into the rendered frame instead of drawing a new one. Same shape means the same primitive kinds under the same clips, the same hitbox ids and bounds, dispatch nodes, tab stops, cursor styles, element-state accesses and listener counts. Its primitives, listeners, dispatch nodes, element states and records take the old ones' places. The scene stays sorted: the sort now records where each primitive went (`SceneSlots`), and every primitive keeps its draw order. A primitive in a layer takes the layer's order. A layer or a primitive outside one may move only where `BoundsTree::patch` proves that a full redraw gives every bounds the order it has. The hitboxes, the bounds tree, the tab order and the dispatch tree's indices stand as they are. The changed views are found from an entity change log (`PatchLog`) and an index of the records by what they read, built once after each full frame. Global and state epochs rule out other changes in O(1). Layout claims are given back, so no node is swept. The line-layout cache gives the old lines' slots to the new ones. The global-id cache, the entity-access set and the render maps use small spares during a patch, so nothing sized by the whole frame is cleared. Anything else falls back to the existing splice, which builds the view a second time. `Window::frame_patch_stats` and `Window::frame_fingerprint` (test support, also stubbed in gpui-pre) let tests compare a patched frame with a full redraw. `GPUI_FRAME_PATCH=0` turns patching off. |
| `gpui-fast/src/fast/retained.rs`, `fast/splice.rs`, `fast/layers/reuse.rs` | Capture the hook's word in each retained layout (beside the text style), carry it in `Rebuild`, enter/leave it around a view built again on its own in a splice gap, and refuse to reuse a retained or kept layout whose word changed. Without this, a notified view re-rendered in isolation read the default style context (losing `focus_scope` tab stops, provided size and density). Capture is one thread-local read; nothing allocates. |
| `gpui-fast/src/fast/splice.rs`, `fast/dependencies.rs` | **Splice around unchanged deferred draws (#214).** A splice used to fall back to rebuilding the whole host view whenever the host had a deferred draw (a popover or menu) outside the rebuilt nested views, so a 25 Hz readout next to a menu rebuilt the app root every tick. Now such a draw is copied when no view it drew is dirty (its dispatch nodes) and none of the entities it read is dirty or changed since the host was recorded, nested deferred draws included. Otherwise it falls back as before. `a_notified_view_beside_an_unchanged_deferred_draw_does_not_rebuild_its_host` covers it; the existing mixed deferred tests cover a dirty overlay. |
| `gpui-core/src/window.rs`, `elements/div.rs`, `elements/list.rs` | **Scroll gesture ownership (#301).** Scrollable divs and lists mark the region under the pointer during capture, even at an edge. A hovered control may claim an uncontested gesture during bubbling only if it began there. For devices with no phase boundaries, 180 ms of inactivity starts a new gesture. |
| `gpui-fast/src/window.rs`, `elements/div.rs`, `fast/retained.rs`, `fast/splice.rs`, `fast/layers/policy.rs` | **Input-inert scopes (#225).** `Window::with_input_inert(inert, f)` and `Window::input_inert()`: inside an inert scope `insert_hitbox` stores no hitbox and hands out the reserved `HitboxId::INERT`, so what is painted there is never hovered, never hit and occludes nothing, and a `track_focus` div is no tab stop. Painting is unchanged. The flag is part of a retained record's context (a view drawn in one state is drawn again, not copied, in the other), of `Rebuild` and the gap state, so a view built again on its own is built in the state it was laid out in, and of the scroll-layer context. The one reserved id keeps a view built again inert the same shape for `fast::patch`. GUIraffe's `Layers` wraps each inactive layer in one. `crates/layout/tests/layers.rs` covers it. |
| `gpui-component/src/menu/dropdown_menu.rs`, `gpui-base/src/popover.rs` | **Menu focus return (#276).** The dropdown hands its `PopupMenu` the focus its popover captured at open (`PopoverState::previous_focus`, hidden), so Escape or a pick restores it in the same dispatch: the trigger when the keyboard opened the menu. Before, the menu had no restore target and focus stayed on its own handle until the popover's deferred dismiss subscription ran, so a key pressed in between went nowhere. Tested in `crates/components/tests/menu_focus_return.rs`. |
| `gpui-fast/src/custom_cursor.rs` (new), `window.rs`, `elements/div.rs`, `platform.rs`, `fast/patch.rs`, `platform/test/platform.rs`, `platform/test/window.rs`, `app/test_context.rs`, `gpui.rs`; `gpui-fast-linux/src/linux/{platform.rs,display_connection.rs,x11/client.rs,wayland/client.rs,wayland/cursor.rs}` | **Custom cursor images (#275).** `CustomCursor` (an SVG or per-scale ARGB rasters, a logical hotspot, a fallback `CursorStyle`, a process-unique id; SVGs parse once and rasterize once per quarter-step scale, cached). Cursor requests carry an optional image (`Window::set_custom_cursor`, `InteractiveElement::custom_cursor`); the frame-end cursor update asks `Platform::set_custom_cursor` (default `false`, so unpatched backends show the fallback) and otherwise sets the fallback style. `CursorStyle` itself is unchanged: the unpatched macOS and web backends match it exhaustively. X11 builds an ARGB cursor through RENDER, Wayland attaches a memfd `wl_shm` buffer to the cursor surface at the output's integer scale; both cache per image and raster size (at most 32 beyond the cursors on screen, through `gpui::evict_cursor_cache`, which never evicts the cursor shown; X11 frees evicted and remaining cursors with `FreeCursor`, does not cache a failed creation, checks every request's reply and sends pixels in the server's image byte order; Wayland never destroys the attached buffer and re-applies when the output scale changes) and keep the image across hide/restore and pointer enter. The test platform shows images only after `TestAppContext::set_custom_cursors_supported(true)`; `active_cursor()` and `VisualTestContext::simulate_hover_status_change` are test support. Tested in `crates/core/tests/custom_cursor.rs`. |
| `gpui-base/src/overlay_stack.rs` (new), `global_state.rs`, `popover.rs`, `lib.rs`; `gpui-component/src/menu/popup_menu.rs`, `select.rs`, `combobox.rs`, `searchable_list/state.rs`, `time/date_picker.rs` | **Overlay stack (#279).** `OverlayNode` records an open overlay and the overlay it was opened from (the deepest whose focus is or contains the opening focus, found once at open; a submenu under its parent menu). `OverlaySurface` records the surface's hitbox each frame, inserted after its child so the child's occluding hitbox doesn't hide it: one hitbox and one cell write, no allocation. The registry sits in a cell on `GlobalState`, so registering doesn't change the global. A popover's outside-press dismissal ignores presses that hit a descendant overlay's surface; PopupMenu does too. Popover (parent found from a focus node registered on its trigger, `TriggerNode`, never focused), PopupMenu (dropdowns, submenus, context menus; parent found from the trigger's focus node, so focus elsewhere doesn't matter), Select and Combobox (in `set_open`, so pointer, keyboard and accessibility opens all register) and the date picker register. Escape in a submenu now closes only that submenu (`closed_submenu`) and refocuses its parent menu; picks still dismiss the whole chain. `OverlayNode::surfaces` is test support. Tested in `crates/components/tests/popover_stack.rs` and `popover_stack_more.rs`. |
| `gpui-fast/Cargo.toml`, `gpui-fast/src/fast/a11y.rs` | Time-stamps the accessibility debug dump with `jiff`. `chrono` stays only for the return type of `gpui-pre-scheduler`'s `Clock::utc_now`. |
| `gpui-core/src/containment.rs` (new), `app.rs`, `app/async_context.rs`, `app/entity_map.rs`, `platform.rs`, `subscription.rs`, `window.rs` | **Panic containment** (#130). Listeners, observers, deferred closures, foreground tasks, text input handlers and quit handlers run through `App::contain`. Entity, window and global leases, the update depth and taken subscriber lists go back when a callback unwinds. A panic that unwinds a draw is never contained. |
| `gpui-core/src/elements/{animation,img,list,text}.rs`, `fast/text.rs`, `keymap/context.rs`, `path_builder.rs`, `platform.rs`, `text_system.rs`, `window.rs` | **Reachable panics** (#136): highlights, text runs, newlines, dash patterns, coordinates, list ranges, empty images, key contexts, deferred depth and nested prompts from an app no longer panic, overflow the stack or hang. Tests: `reachable_panics.rs` and `crates/test/tests/hostile_input.rs`. |

Existing callers can borrow, index, reserve, extend and iterate by reference.
Use `vec.into()` when assigning a vector to the public field. The wrapper
dereferences to `Vec` so existing mutating APIs retain copy-on-write semantics.
Code that consumes a raw vector by value needs a separate owned copy or an
iterator over borrowed vertices.

Each shared buffer follows the lives of its path owners. The change adds one
Arc header per independent buffer and no vertex cache. The ID cache retains
at most 64 paths per window. Each cached path holds at most 32 element IDs. The font cache retains one process-wide empty vector.

Sprite primitives are copied without allocating. Cached text already reuses
`Arc<CacheKey>` and shaped layout handles in both backends. Tab-stop replay retains two frame-owned order buffers per window, each sized to the
largest number of focus registrations seen by that frame. Unusually deep groups
can still spill a tab path past its six inline entries.

## GPUI Kit 0.9.1 changes

The crates are from the crates.io releases of `gpui-base` and
`gpui-component`, both published from longbridge/gpui-kit commit
`39ab849a93b5f15507b969164d49891db8d5b470`. Each copy retains its Apache
license, published manifest, and sources. The Kit patch in the root Cargo manifest replaces
these two crates. The workspace pin remains `gpui-kit =0.9.1`.

| File | Local changes and reason |
|---|---|
| `gpui-base/Cargo.toml` | Declares `imbl` (the maintained successor of `im`) for persistent top-level block storage. |
| `gpui-base/src/text/state.rs` | Adds `markdown_with_estimated_block_height` and threads the estimate into list creation and population. List growth reseeds estimates and restores the logical anchor because neither backend exposes a height-hinted splice. The constructor also publishes a bounded, complete initial chunk when available while the existing revisioned worker parses the full document. The worker checks for a newer replacement or view drop between parse sections. Exposes the existing selection predicate so a host can preserve window-owned selection endpoints during eviction. Appends replace the last block and join the new tail while sharing settled leaves. The scaling test checks sharing, continuation text, and stable source spans. The opt-in worker stores large Markdown’s settled text paragraphs as cold descriptions. The initial background parser can hand raw AST sections to a one-shot metadata observer before conversion. Parses borrowed pending input and builds the appended source with exact capacity. Estimated-height views overdraw 512 px instead of 1,000 px to bound retained memory; full-measure views keep 1,000 px. |
| `gpui-base/src/text/document.rs` | Seeds unknown heights on list population and lets the existing viewport and overscan layout replace them with measurements. The default full-measure policy still uses exact heights. Tracks up to 256 recently visited top-level blocks for decoration and metric caching. Uses an `im::Vector` for persistent block snapshots and an indexed flow helper for both vectors and slices. Reuses the viewport cache to evict materialized paragraphs and tests cross-window copy and eviction. |
| `gpui-base/src/text/mod.rs` | Re-exports the section visitor for metadata consumers that need the same source positions. |
| `gpui-base/src/text/format/html.rs` | Routes paragraph edits and ownership transfers through the copy-on-write inline-run storage and builds the root block vector. Moves boxed image payloads through HTML inline merges. |
| `gpui-base/src/text/format/markdown.rs` | Splits eligible Markdown at unindented ATX heading boundaries and translates chunk positions to document coordinates and consumes each raw AST independently. Falls back to the one-shot parser around document-wide references, footnotes, and ambiguous block constructs. Equivalence tests cover mixed GFM blocks, UTF-8 positions, and the fallback. Uses the new paragraph ownership helper when merging inline content and stores parsed roots in the persistent vector. Reserves inline runs from the child count, trims excess capacity, and moves compact source maps and boxed image payloads through inline merges. Keeps the final parsed block to preserve streaming fades. Builds the persistent block index directly, sizes tables to their parsed rows and columns, and omits linear source maps that the source ranges reconstruct. |
| `gpui-base/src/text/node.rs` | Releases cached decorations, table metrics, and fence styles for a distant block independently of selection. Shares immutable inline runs when appending clones existing paragraphs and detaches them on mutation. Passes indexed nested blocks to the flow helper and adapts test documents to the root vector. Heap-allocates image and custom payloads only when present and stores source maps in exact-size slices. Enforces the inline run footprint. Stores inactive text paragraphs as shared source ranges, inline metadata and selection handles. Only layout within the viewport and overscan retains materialized runs. Stores whole-run marks inline (at most 48 bytes for a source-backed run, enforced by a test) and allocates per-run selection state only for images and custom inline objects. |
| `gpui-base/src/text/range_highlight.rs` | Reads shared inline runs through the paragraph slice accessor and visits root and nested blocks through iterators. Explicit full-text indexing can materialize one cold paragraph at a time. |
| `gpui-base/src/text/editor_host.rs`, `gpui-base/src/text/block_surface_tests.rs` | Collects parsed roots into the editor host’s existing vector interface and adapts tests for the unchanged interface. |
| `gpui-base/src/text/inline.rs` | Caps retained shaped layouts at 4,096 entries per thread and discards older entries in batches. Keeps measured text in the element until paint, so eviction cannot remove text needed by the current frame. Selection remains in the corresponding inline state. Includes a live-state cache bound test. |
| `gpui-component/src/highlighter/highlighter.rs` | Shares compiled Tree-sitter queries via `Arc`, keyed by canonical language and query purpose, with grammar and source validation. The process-wide cache is capped at 128 entries. The separate combined, injection-discovery, and injected-highlight queries retain their existing semantics. |
| `gpui-component/src/text/mod.rs` | Keeps up to eight recent canonical fence parsers per thread, limits cached input to 64 KiB per parser, skips unknown languages, and invalidates on registry changes. |
| `gpui-component/src/notification.rs` | **Pass-through toasts** (GUIraffe issue 236). `Notification::occlude(false)` stops the card body from occluding, so clicks and wheel events reach the UI underneath; the close and action buttons stop mouse-down propagation so their presses stay theirs (they don't occlude, which would drop the card's group hover under them), and hover (group hover, content `on_hover`) still works. A body `on_click` and middle-click dismissal are ignored then. Default `true` (upstream behaviour). `crates/overlays/src/gpui_tests.rs` covers it. |
| `gpui-component/src/color_picker.rs` | **Palette-only picker** (GUIraffe issue 202). `ColorPicker::palette_only` and `ColorSelect::palette_only` limit the popover to the featured colours (the theme accents when none are set), wrapped into rows, with no extra palettes, HSLA tab or hex input; the hover preview shows the hex as text. Off by default. `crates/components/tests/color_picker_palette.rs` covers it. |
| `gpui-base/src/scroll_bounce.rs`, `gpui-component/src/scroll/scrollable.rs` | **Wheel events reach descendants of a scrollbar area** (GUIraffe issue 206). `ScrollBounce` in wheel mode still claims the event in the capture phase, but now scrolls in the bubble phase, after everything inside it: a descendant `on_scroll` that stops propagation keeps the event, as inside a plain `overflow_y_scroll` div. It restores the offset from capture first, so the inner area's own scroll is not applied twice. `Scrollable` (`overflow_*_scrollbar`) keeps an id the wrapped element already has on that element instead of replacing it with `(id, "content")`. `crates/components/tests/scrollbar_wheel.rs` covers both. |
| `gpui-component/src/menu/section_style.rs` (new), `menu/mod.rs`, `menu/popup_menu.rs` | **Distinct menu section labels** (GUIraffe issue 149). `PopupMenuItem::Label` renders as a full-width shaded band with centred monospace text instead of a greyed-out item. The band is the popover colour darkened by 5% in light themes and lightened by 30% in dark ones. Labels stay disabled and keyboard navigation still skips them. `MenuSectionStyle` sets the background, text colour, font family, alignment and vertical padding. Each unset field falls back, in order, to `PopupMenu::section_style` on the menu (submenus inherit their parent's), an embedder hook read when the menu is built and when it renders (`set_menu_section_hook`, which GUIraffe uses for its style-context override), the per-theme `MenuSectionStyles` global, and theme defaults. Resolving a style clones shared strings only. |

The viewport policy bounds measurement work by the viewport and overscan
except for the list index rebuild when the item count changes. The index
stores one estimate or measurement per block. Paragraph decoration, table metrics, and fence highlight results for
scrollable Markdown are retained for at most 256 top-level blocks per view.
Materialized cold paragraphs share that bound. Chat
retains selected rows until the window releases their selection endpoints.

The standalone GPUI Kit 0.9.1 Fast text suite has five pre-existing
`gpui-base` failures, reproduced against the published crates with GPUI
Fast 0.1.15. They cover two long-press selection interactions, ordered-list
markers, table row corner radius, and an unsuccessful range reveal. The
standalone `gpui-component` text suite passes all 78 checks on both stock
and patched Kit. The GUIraffe workspace gate passes.
These are results for the published crates; the tests now run in `guiraffe-text` (#299).

## Taffy 0.15.1 changes

Both GPUI backends use the vendored crates.io release from Taffy commit
`0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a`. The local patch reuses
temporary block items, out-of-flow work entries, and hoisted IDs through
`TaffyTree::clear`. Each pool keeps up to sixteen cleared buffers of up to
16 KiB each. The layout algorithms, result ownership, and ordering stay the
same.

## Interface size

Call `cx.set_interface_scale(1.25)` for 125% zoom. This setting applies to all
windows after the current update and to windows opened later. Persist the
preference separately from native window bounds. Use `window.viewport_size()`
for layout and `window.bounds()` for desktop placement. Pointer events, canvas
bounds and text layout use layout pixels. The renderer and accessibility tree
use the combined monitor and interface scale from `window.scale_factor()`.
Only integrations crossing into native window coordinates need to multiply
layout positions by `window.interface_scale()`.
