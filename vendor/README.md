# GPUI patches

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
| Both `src/inherited.rs`, `src/gpui.rs` | Add `InheritedState` / `set_inherited_state`: a one-word hook for state an embedder keeps outside the window while an element lays out its children (GUIraffe's style context stack). Upstream only declares it; it renders every view inside its ancestors. |
| `gpui-fast/src/window.rs`, `gpui-pre/src/window.rs` | `Window::is_dispatching_held_key()`: whether the key event being dispatched is an auto-repeat. Keystroke interceptors and observers receive a `KeystrokeEvent` without `is_held`, and the command ribbon's leader needs it: telling repeats apart by time and key-ups dropped quick presses whenever the key-up went elsewhere (#148). One bool set at the top of `dispatch_key_event`. |
| `gpui-fast/src/window.rs` | `Window::text_input_focused()`: whether a text entry holds focus, from the private `focused_text_input` the draw already keeps, and only while focus is still on it, so blur and Escape show at once. Lets a pointer-targeted single-key shortcut give way to typing (#260). |
| `gpui-fast/src/fast/quarter_turn.rs` (new), `window.rs`, `fast/glyphs.rs`, `fast/mod.rs`, `gpui.rs`, `scene.rs`, `fast/patch.rs`, `fast/layers/verify.rs` | **Quarter-turned text (#262).** `Window::with_quarter_turn(turn, turned_bounds, f)` and `QuarterTurn::{Ccw, Cw}`: `f` paints text upright in the unturned box (width and height swapped), and every glyph sprite painted inside carries a quarter-turn matrix onto the turned box, its translation rounded to a whole device pixel so glyphs stay crisp. The wgpu shader already applies sprite matrices and clips the turned quad in window space, so each sprite carries the current content mask mapped back into the window. Inside the scope `content_mask()` is in the unturned box (the real mask mapped in, exact for quarter turns), so a mask pushed inside clips turned glyphs as it would upright ones; the line painter's glyph culling uses it, and `paint_layer` clips its layer bounds by it and maps them back out. `cover_bounds` is `pub(crate)` for this. Subpixel antialiasing is off for turned glyphs; emoji (no matrix on polychrome sprites) are drawn upright where the turned glyph would be. The scene (and the frame patch and layer verifier, which must agree with it) now keeps and orders a sprite with a non-unit matrix by its transformed bounds (`scene::inserted_bounds`); before, the untransformed bounds dropped glyphs a turn carried into the mask. Other primitives are kept exactly as before. Outside a scope nothing changes but an `Option` check per glyph. Unit tests in the module. |
| `gpui-fast/src/app/entity_map.rs` | `EntityMap::insert` no longer records an access for the new entity. Creating an entity while a view renders (a parent mounting a child view, a list mounting a row) made the creator depend on everything the child later did, so the first store edit of a freshly mounted bound control rebuilt its parent once. Reads through the handle still record. `ui` binding tests and `bench/tests/bound.rs` cover the first edit. |
| `gpui-fast/src/fast/dependencies.rs` | `RenderDependencies::union` keeps the other side's write windows when that side read nothing. Before, a view whose own prepaint and paint read nothing, but whose nested views wrote an entity it read while rendering (a focused text input storing its layout in the state its component configured), lost those windows. The writes then looked foreign, so every edit of a nested row rebuilt the view around it instead of splicing it. A fully mounted 1k to 10k row list now splices its page and copies the unchanged rows as ranges, using the existing retained/splice machinery. The `fully_visible_row_edits_splice_the_page` bench test covers this in release builds. |
| `gpui-fast/src/fast/high_water.rs` (new), `window.rs`, `fast/dependencies.rs` | **Frame buffers shrink after a lasting drop.** The element-state map, the element-state access log, the tab-stop history and the entity access log are trimmed once their use has stayed under a quarter of their capacity for 8 frames in a row, to twice what they used then; buffers under 64 KiB are left alone. Steady and alternating frames never trim, so an unchanged repaint still allocates nothing. Replaces the accepted 0.2 exception that kept them at their peak. |
| `gpui-fast/src/fast/dependencies.rs`, `fast/retained.rs`, `fast/splice.rs`, `fast/patch.rs`, `fast/bounds_tree.rs` | **Fewer allocations per re-rendered view.** `RenderDependencies::default`, a new record's hovers, layout keys and placeholder context, and empty paint hover lists share per-thread empty `Rc`s. A splice gap reuses the text-style, content-mask and element-offset stacks the last one left. The patch reuses its slot and nearby-bounds buffers. A re-rendered view allocates 8, 20 and 76 times (an empty, a plain and a component view), down from 29, 41 and 103 (`docs/performance.md`). |
| `gpui-fast/src/fast/patch.rs` (new), `window.rs`, `fast/splice.rs`, `fast/scene.rs`, `scene.rs`, `fast/bounds_tree.rs`, `fast/layout.rs`, `taffy.rs`, `text_system/line_layout.rs`, `text_system.rs`, `fast/global_id.rs`, `fast/dependencies.rs`, `fast/tab_stop.rs`, `fast/composition.rs`, `fast/tracked_entities.rs`, `fast/interactivity.rs`, `fast/layers/invalidate.rs`, `fast/retained.rs`, `app/entity_map.rs`, `gpui.rs` | **Patched frames.** When exactly one cached view has to be built again, and nothing else that a frame depends on changed since the last one, the view is built into a small scratch frame. Nothing else may have changed: no pointer, focus, scroll, layer, drag, prompt, accessibility, composition surface or global, and no state version or entity outside the records' own reads. If the view comes out the same shape as it was drawn, it is patched into the rendered frame instead of drawing a new one. Same shape means the same primitive kinds under the same clips, the same hitbox ids and bounds, dispatch nodes, tab stops, cursor styles, element-state accesses and listener counts. Its primitives, listeners, dispatch nodes, element states and records take the old ones' places. The scene stays sorted: the sort now records where each primitive went (`SceneSlots`), and every primitive keeps its draw order. A primitive in a layer takes the layer's order. A layer or a primitive outside one may move only where `BoundsTree::patch` proves that a full redraw gives every bounds the order it has. The hitboxes, the bounds tree, the tab order and the dispatch tree's indices stand as they are. The changed views are found from an entity change log (`PatchLog`) and an index of the records by what they read, built once after each full frame. Global and state epochs rule out other changes in O(1). Layout claims are given back, so no node is swept. The line-layout cache gives the old lines' slots to the new ones. The global-id cache, the entity-access set and the render maps use small spares during a patch, so nothing sized by the whole frame is cleared. Anything else falls back to the existing splice, which builds the view a second time. `Window::frame_patch_stats` and `Window::frame_fingerprint` (test support, also stubbed in gpui-pre) let tests compare a patched frame with a full redraw. `GPUI_FRAME_PATCH=0` turns patching off. |
| `gpui-fast/src/fast/retained.rs`, `fast/splice.rs`, `fast/layers/reuse.rs` | Capture the hook's word in each retained layout (beside the text style), carry it in `Rebuild`, enter/leave it around a view built again on its own in a splice gap, and refuse to reuse a retained or kept layout whose word changed. Without this, a notified view re-rendered in isolation read the default style context (losing `focus_scope` tab stops, provided size and density). Capture is one thread-local read; nothing allocates. |
| `gpui-fast/src/fast/splice.rs`, `fast/dependencies.rs` | **Splice around unchanged deferred draws (#214).** A splice used to fall back to rebuilding the whole host view whenever the host had a deferred draw (a popover or menu) outside the rebuilt nested views, so a 25 Hz readout next to a menu rebuilt the app root every tick. Now such a draw is copied when no view it drew is dirty (its dispatch nodes) and none of the entities it read is dirty or changed since the host was recorded, nested deferred draws included. Otherwise it falls back as before. `a_notified_view_beside_an_unchanged_deferred_draw_does_not_rebuild_its_host` covers it; the existing mixed deferred tests cover a dirty overlay. |
| `gpui-fast/src/window.rs`, `elements/div.rs`, `fast/retained.rs`, `fast/splice.rs`, `fast/layers/policy.rs` | **Input-inert scopes (#225).** `Window::with_input_inert(inert, f)` and `Window::input_inert()`: inside an inert scope `insert_hitbox` stores no hitbox and hands out the reserved `HitboxId::INERT`, so what is painted there is never hovered, never hit and occludes nothing, and a `track_focus` div is no tab stop. Painting is unchanged. The flag is part of a retained record's context (a view drawn in one state is drawn again, not copied, in the other), of `Rebuild` and the gap state, so a view built again on its own is built in the state it was laid out in, and of the scroll-layer context. The one reserved id keeps a view built again inert the same shape for `fast::patch`. GUIraffe's `Layers` wraps each inactive layer in one. `crates/layout/tests/layers.rs` covers it. |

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

# GPUI Kit 0.9.1 patches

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

# Taffy 0.15.1 patches

Both GPUI backends use the vendored crates.io release from Taffy commit
`0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a`. The local patch reuses
temporary block items, out-of-flow work entries, and hoisted IDs through
`TaffyTree::clear`. Each pool keeps up to sixteen cleared buffers of up to
16 KiB each. The layout algorithms, result ownership, and ordering stay the
same.
