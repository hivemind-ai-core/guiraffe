# guiraffe-flow

A GPUI flow editor on `guiraffe-gpui`, with a GPUI-independent document and
editing model in `guiraffe-flow-core`. Initialize `guiraffe_components::kit::init(cx)` before
opening a window so Controls and the canvas share GUIraffe theme tokens.

```rust,ignore
let graph = Graph::from_parts(nodes, edges)?;
let state = cx.new(|cx| FlowState::new(graph, cx)
    .expect("validated graph")
    .options(FlowOptions::default())
    .node_renderer(MyRenderer));
// In the host view:
let canvas = FlowCanvas::new(&state);
```

`Flow` remains an alias for `FlowState`, including its lightweight Render host,
so existing `.child(flow_entity)` compositions continue to work. `FlowCanvas`
provides the state/element control shape. Camera and pointer feedback live in
`FlowViewport` and `FlowGesture` leaf entities; document/history/selection remain
in the model. Hosts that read the document do not depend on pan or gesture state.

The graph fits once after its first nonempty, measured layout by default. Set
`FlowOptions::fit_on_init = false` or explicitly set a camera before layout to
opt out; later graph edits and resizes preserve the user camera.

See `examples/editor.rs` for a complete runnable application:
`cargo run -p guiraffe-flow --example editor`.

Zoomed out so far that more than 256 visible cards would each be shorter than
`FlowOptions::overview_card_height` (16 px by default) on screen, the canvas draws an overview
of node regions instead of cards and edges. Set it to `0.` to keep cards at any zoom.

Set `edge.stroke_width = EdgeStrokeWidth::new(2.0)` to override the 1.5 px width
at zoom 1. The optional
`stroke_width` property in a DataUi flow graph takes the same world-space width.
Finite positive widths above 64 px are clamped during rendering. Omitted widths
use the default. The native constructor returns `None` for invalid widths and
the graph reader rejects nonpositive widths. Width scales with zoom and applies to solid and patterned
edges, including selected edges and host route previews. Arrowheads and connection
feedback keep their existing appearance. Picking follows the centerline across
pattern gaps and widens the target when the stroke exceeds the usual pick radius.

The canvas mounts only visible nodes and edge labels. Node entities persist while visible; GPUI paint reuse applies only when absolute
bounds, text style and state match (a pan still changes their bounds). World-space routes and
scene-scoped tessellated meshes are cached separately from viewport translation.
Dragged nodes and incident edges stay mounted during previews; only release
creates a document history entry. `NodeRenderer` receives the node and zoom;
custom content should scale its internal typography and spacing to match the
scaled node frame. Theme changes are reflected on the next render.

Pointer gestures:

- Drag empty background to pan; wheel pans; Control/platform + wheel and pinch
  zoom about the pointer.
- Click a node to select; Shift/Control/platform + click toggles selection.
  Drag a selected node to move selected draggable roots and their descendants.
- Shift + drag on empty canvas replaces the selection; Control/platform + Shift
  + drag adds the touched nodes.
- Drag a source handle onto a target handle to connect. Structural and optional
  host semantic validators run before the edge is accepted.
- Click the minimap to recenter the camera. Controls offer zoom, fit, undo and
  redo; the selected node toolbar deletes the selection.

Keyboard (with the canvas focused): arrows pan, `+`/`-` zoom at center, `f` fits,
Click an edge to select it (modifier-click toggles additive selection).
Escape cancels a preview, Delete/Backspace deletes selected edges, nodes and descendants,
Control/platform + A selects all, Z undoes, Shift+Z/Y redoes.

Use `Flow::edit` for document changes so history and caches remain coherent.
Subscribe to `FlowEvent` on the state for accepted edits, selection changes and
rejected connections. Camera events are emitted by `state.viewport_entity()`;
subscribe there for `ViewportChanged` so panning never writes the document entity.
No-op input and document operations emit no redundant events or notifications.
`last_error` exposes the most recent rejected interaction.
`FlowOptions` controls snapping, background (dots/lines/cross/none), minimap,
controls and the selected-node toolbar. Bezier, smooth-step, step and straight
edges support labels, start/end arrow markers and optional animated beads.

Validation uses real GPUI TestAppContext pointer/key/wheel dispatch, plus pure
interaction tests and core tests. Headless tests verify state/layout, not pixels,
OS trackpad delivery or GPU rendering. A desktop visual/refresh-rate run remains
necessary before claiming 60fps. No published 60fps claim is made here.

Run `cargo run -p guiraffe-flow --example stress` for a headless GPUI CPU benchmark
with 5,000 nodes and 10,000 edges, including culling, node rendering, edge painting
and cached grid/minimap work. It reports 200 measured pan frames after 20 warm-up frames.
The workspace dev profile optimizes dependencies at level 2 and this crate at
level 0; record the profile with any result. For an optimized local-crate comparison
without rebuilding dependency optimization settings, run
`CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo run -p guiraffe-flow --example stress`.
Use `-- --no-minimap` for an explicit diagnostic comparison. `flow-core` offers an independent
release geometry benchmark.

History snapshots share unchanged document pages. Moves/deletes refit BVHs and
update affected routes; quality degradation triggers a balanced rebuild. Deleting
a child removes its depth entry without rebuilding unrelated depths. Arbitrary
`edit` closures still perform full structural validation (O(n)), and hierarchy
reparenting may update the affected subtree. Selection remains view state and is
not serialized. Base and selected minimap geometry are cached independently.

The UI creates GPUI elements and submits owned visible triangles each frame, so
it does not promise zero allocations. Edge transformations are batched by colour,
with an owned vertex buffer per batch instead of one allocation per edge.
Every visible node gets full content; fitting a graph so all 5,000 nodes are
visible needs separate performance evaluation. Parent ownership has no implicit
group frames or relative child transforms, parallel edges share their paths,
and keyboard focus does not yet navigate individual handles/edge labels.

`Interaction::viewport()` is read-only; use `set_viewport` to reject invalid cameras
and clamp finite positive zooms. Selection stays outside document/history and does
not invalidate minimap geometry. Parent and child coordinates are absolute world
coordinates; parent moves translate descendants and preserve their offsets.

Run the tests with `cargo test -p guiraffe-flow-core -p guiraffe-flow`. Render-isolation
tests check that a child change re-renders the leaf alone.

## Migration note (review 2)
- `Flow` is now an alias of `FlowState` (the model). Camera changes live on a separate leaf entity, so
  **`FlowEvent::ViewportChanged` is emitted on `flow.viewport_entity()`, not on `Flow`**. Subscribe there
  for pan/zoom. This split is what keeps panning from re-rendering the host on gpui-fast.
- `Changed` / `SelectionChanged` are currently emitted on both the model and the viewport entity:
  subscribe to one of them (follow-up: emit on the model only).

### Paint styles

Colours are theme palette names (`"teal"`, `"orange"`: `guiraffe_core::ColorName`), shaded per
scheme to keep 3:1 against the canvas, so typed edges and ports stay distinct in both schemes.

- `Edge::color` colours an idle edge (the default is the dimmed edge colour); a selected edge is
  drawn in the accent whatever its colour. It combines with `Edge::stroke` (solid, dashed,
  dotted). Edges batch by colour: one vertex buffer per colour in use, none per edge.
- `Handle::color`, `Handle::ring` (`PortRing::Dot`, or `Ring`: hollow until connected or
  hovered, then filled) and `Handle::tooltip`. A ring keeps the dot's hit target and anchor.
  Connection state is shown for a node's first 64 ports.
- `Handle::display_only(true)` (#197): a port shown but not connectable, such as an implicit
  input the host drives itself. It is drawn as a hollow ring in the theme's dimmed colour, keeps
  its tooltip, starts no connection gesture, takes no drop, and `Graph::validate_connection`
  refuses it (`FlowError::DisplayOnlyPort`). It is never an open input
  (`Graph::open_inputs`, `Scene::open_inputs`), and `PortAnchor::connectable` is false for it,
  for hosts hit-testing their own cable drops. Edges already on it are kept.
- `Node::frame`: `NodeFrame::Rounded` (default), `Pill`, or `None`, for a renderer that draws the
  whole node; with `None` the renderer shows selection itself (`Node::selected`).
- `Graph::hide_markers` draws no edge markers, for graphs whose direction is plain from their
  ports.
- `FlowOptions::grid`: `GridStyle { color, step, dot }`; the step follows the snap grid by
  default.
- Cables moved to Passage (#249), built on the public API; they colour with `guiraffe_core::variant::stroke_hue`, as edges do.

### Selection by id

`FlowState::set_selection(nodes, edges, source, cx)` sets the selection of a mounted flow to
exactly these ids (unknown ids are ignored), for a host that keeps another view, such as a rack
or an inspector, in step. The current selection again is a no-op and emits nothing. Positions,
the viewport, keyboard focus and undo history are untouched. `FlowEvent::SelectionChanged`
carries the `Source`: `Pointer` or `Keyboard` for canvas input, the caller's for
`set_selection`, the dispatch's for the bus `select` action (`{nodes: [...], edges: [...]}`,
`FlowAction::Select`).

### Transient previews

`FlowState::set_preview(Some(patch), cx)` draws the graph with a `core::GraphPatch` applied:
nodes shifted by world offsets, edges hidden, and edges added (an added edge may reuse a hidden
edge's id to replace it). It is for showing a reorder or a splice while a drag is in progress. It
never edits the document: no undo entry, no `FlowEvent`, and a gesture in progress carries on.
Edges, nodes, port anchors and `AnchorsMoved` follow the preview, and it is re-applied after
later edits until the host clears it with `set_preview(None, cx)` (or drops it when it no longer
applies). A patch that does not apply is refused and the current preview stays. Pointer hits
(clicks, drags, connections) use the document's positions by default. Hosts that enable edge
routing pick the displayed edge geometry. A shifted node's children stay put unless they are
listed too.

### Host edge routes

Use `core::EdgePolyline::new` with world-space samples from the source port to the target port.
Include intermediate samples for rounded bends. The samples drive strokes, markers, labels
and picking while the edge keeps its identity and style. Route state belongs to the mounted
canvas and stays outside document history.

Call `enable_edge_routing` to subscribe to `EdgeRouteGeometryChanged` on the viewport entity.
Capture `edge_route_revision` with the inputs to each routing job. For preview routing,
`edge_route_anchor` and `node_world_bounds` read the current positions, including patch and
pointer offsets. On the UI thread, publish a sparse batch through `update_edge_routes`:

- `EdgeRouteUpdate::Committed` uses document edges and positions. Supply `None` to restore
  built-in routing. Apply a committed batch and clear the route preview atomically with
  `clear_preview: true`.
- `EdgeRouteUpdate::Preview` uses the displayed graph, including edges added by `GraphPatch`.
  Supply `None` to remove that edge's preview override. Cancel with
  `EdgeRouteUpdate::ClearPreview`. A stale job fails before any entries change.

`edge_at` uses the painted frame's camera and clip and returns an edge ID and its nearest
centerline point. Use it for host hover, context menus and drops. The result can be a
preview-only edge, so resolve document identity before applying an edit.

`FlowState::edge_centerline_at(window_point, cx)` is an opt-in Rust host API for overlays
that follow a picked edge. The viewport entity offers the same query. It uses the same pick
as `edge_at` and keeps only the winning route. `PaintedEdgeCenterline::points()` returns
the full world-space samples in source-to-target order for either a host route or the
built-in fallback. The hit's segment index and fraction locate it even at a self-crossing.
Project the samples with the returned viewport, add the canvas bounds origin and clip the
overlay against the returned window-space clip. `preview_only` identifies edges added or
replaced by the displayed graph patch, including replacements that reuse a hidden edge's ID.

`edge_centerline_is_current` checks the sampled edge against the latest canvas paint.
Identical geometry and paint context remain current across repaints. Endpoint or centerline
changes, removal, and changes to the window, camera, bounds or clip invalidate the sample.
The check can reuse the hit while positioning an overlay. A new pick answers which edge
wins after other edges or nodes change. The captured route input revision identifies the
inputs used for the paint and can be shared by multiple paints.

The two query methods and the sample type are public Flow host APIs. Flow Core's
doc-hidden segment projection and Flow's route-frame internals are implementation details.

### Auto-layout

Call `FlowState::arrange(engine, options, duration, cx)` to compute geometry on
the background executor. Repeated requests supersede earlier ones. Use
`FlowState::cancel_layout(cx)` to cancel the active request explicitly.

For small graphs the canvas shows interpolated positions before committing
the final arrangement as one undoable edit. Pass a zero duration for an
immediate transition. The canvas also skips preview frames under reduced motion
or when the graph exceeds 150 nodes or 300 edges.

### Port shapes, node dimming and live tooltips (#285)

**Port shapes.** `Handle::shape` is a `MarkerShape` (`Circle` by default, `Square`,
`Diamond`, `Triangle`); `Handle::ring` still chooses filled (`Dot`) or hollow until connected
(`Ring`). A triangle points the way the signal flows: out of the node at a source, in at a
target (`Handle::facing`). The port's box and the connection pick follow the shape
(`MarkerShape::extent`, `Handle::hit`). The shape geometry lives in
`guiraffe_geometry::marker` and the painter is `guiraffe_components::paint_marker` (or the
`marker` element), so charts and custom widgets draw the same markers.

```rust
Handle::new("cv", HandleKind::Target, Side::Left)
    .with_shape(MarkerShape::Diamond)
    .with_ring(PortRing::Ring)
    .with_color(Hue::Orange)
```

**Node dimming.** `FlowState::set_node_emphasis(NodeEmphasis::Focus(path), cx)` fades every
node not on `path` (`Dim(nodes)` fades just those; `None` clears it) to
`FlowOptions::dimmed_node_opacity`. It is view state: no edit, no undo step, no layout. Only
the cards whose fade changes render again, so updating it on every hover is cheap. Edges are
faded through their colour as before.

**Live tooltips.** `FlowState::set_live_tooltips(Some(tips), cx)` gives ports and edges
tooltips from `LiveReadout`s. `tips(&TipTarget, cx)` returns the readout for the hovered port
or edge (`AnyReadout::from(&readout)`), or `None` (a port then shows its static
`Handle::tooltip`). It is asked when a tooltip opens. While shown, the readout follows its
live value with no canvas or card render. One readout can serve every target: point its
probe at the target you were asked for. Edge hover tracking runs only when tooltips are set.

```rust
let tip = LiveReadout::new(
    move |_| Probe { value: hovered_value(), moving: false },
    |v: &Reading| format!("Signal · {} · {}", v.name, v.text).into(),
    cx,
)
.watch(&engine_cell, cx);
flow.set_live_tooltips(
    Some(move |target: &TipTarget, _: &mut App| {
        set_hovered(target);                  // the probe reads this target
        Some(AnyReadout::from(&tip))
    }),
    cx,
);
```
