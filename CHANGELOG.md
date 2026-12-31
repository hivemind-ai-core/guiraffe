# Changelog

## 0.3.2

- Update just `guiraffe` for this batch. Its manifest now tracks the required
  versions of GPUI core, components, overlays and the optional timeline.
  Unchanged crates retain their existing versions.

- `App::set_interface_scale` reflows current and future windows at 80–200%
  while keeping desktop bounds unchanged (#303).
- A hover change discovered during retained paint can rebuild its owning view
  without rebuilding all its ancestors (#304).
- Open a focused value control's menu with Menu, Shift+F10 or
  `ValueControl::open_menu` (#305).
- Use `notifications::show_progress` and `set_progress` for job percentages.
  Finish with `update` using the same toast ID (#306).
- Built-in text tooltips wrap at 320 pixels by default. Configure this with
  `TooltipDefaults::with_max_width` (#307).
- `TracksView::set_row_scroll_padding` adds optional blank space after the last row (#308).
- `DopeCurves` accepts a key drag adjuster, a content gesture handler for host
  tools such as a transform box, and a custom graph gutter (#309).

## 0.3.1

- Pressing Enter on a focused dialog button activates that button. Enter elsewhere
  still invokes the default action (#302).
- Value controls leave wheel gestures to the surrounding scroll pane unless focused.
  Outside a pane, the gesture must begin over the control. Apps can override this
  with `set_value_wheel_policy` (#301).
- An idle scroll panel without a retained layer no longer prevents independent
  updates elsewhere in the window from patching the previous frame (#310).

## 0.3.0

### Changed

- **GPUI Kit is absorbed (#299).** There is one control of each kind, in the crate that owns it,
  and no `kit` module. Menus, selects, inputs, buttons, popovers and lists take `XProps` with
  `.props(..)`, report changes with their `Source`, and can be driven by path. Dialogs, drawers and
  toasts are `guiraffe-overlays`, dates `guiraffe-inputs`, the dock `guiraffe-dnd`.
  `guiraffe_core::Theme` is the one resolved theme; Kit's theme, JSON themes and gradient tokens are
  gone. A dark `ThemeScope` in a light app now gets the dark theme's switch thumb.
  Migration: [docs/migrations/299-kit-consolidation.md](docs/migrations/299-kit-consolidation.md).

- **Buttons have one size scale (#299).** A button draws the same whether its size is set with
  `.size(..)` or inherited: 30, 36, 42, 50 or 60 px for `Xs` to `Xl`. A button without a size is now
  36 px tall instead of 24 (30 instead of 20 in a toolbar), and `.size(..)` on a button with a label
  now sets its height, which was 22 px at every size. `.xsmall()`, `.small()` and `with_size(..)`
  keep the old compact sizes. Migration:
  [Button sizes](docs/migrations/299-kit-consolidation.md#button-sizes).

- **Text fields are as tall as buttons (#299).** `Input`, `InputGroup`, `Select` and
  `ColorPicker::field` use the buttons' scale: 30, 36, 42, 50 or 60 px, set with `.size(..)` or
  inherited. Without a size they are now 36 px tall; an `Input` was 24, the others 32.
  `SelectProps::size` and `ColorPickerProps::size` are `Option<guiraffe_core::Size>`. `.small()` and
  `with_size(..)` keep the compact sizes. Migration:
  [Field sizes](docs/migrations/299-kit-consolidation.md#field-sizes).

- **`Size::Xl` is its own step** on `Avatar`, `Badge`, `Checkbox`, `Switch` and `Progress`, which
  drew it as `Lg`. `guiraffe_core::props::Size` gains `XLarge`. Migration:
  [The Xl step](docs/migrations/299-kit-consolidation.md#the-xl-step).

- **There is one `VirtualList`**, `guiraffe_layout::VirtualList`. The module
  `guiraffe_layout::virtual_list` is gone, and `ListState::scroll_handle()` returns GPUI's
  `ScrollHandle`. Migration:
  [Virtual list](docs/migrations/299-kit-consolidation.md#virtual-list).

- **`KeyBinding::new` returns an error for a malformed shortcut or context (#124)** instead of
  panicking, and takes the operating system, which decides what `secondary-` means. Migration:
  [Key bindings](docs/migrations/299-kit-consolidation.md#key-bindings).

- **Painters get one `PaintContext`.** `Painter`, `Canvas`, `FillPaint`, `live_view`, `pulse_view`
  and the timeline painters take `p: &mut PaintContext` in place of bounds, window and app. It
  draws and reads, and cannot change state. Guide: [live layers](docs/guides/live-blocks.md).
- **Clicks, hovers, focus changes and tooltips redraw only their own view**, not the window. A
  handler that changes a plain field must call `cx.notify()`; the window refresh used to hide that.
- **There is one `LiveLayer`**, for elements, plots and tracks. Give a closure to `live_paint`, or
  implement the trait. Layers state their sources in `watch` and return a `Motion`.
- **Playheads are live cells.** Write `view.playhead_cell().set(t)` on each tick. No view renders:
  at 50 tracks and 2,000 clips a tick takes 0.22 ms instead of 1.4.
- **Dates, times and time zones use `jiff`** in `guiraffe-calendar` and `guiraffe-inputs`, in place of
  the unmaintained `chrono` and `chrono-tz`. `CalendarZone` is replaced by `jiff::tz::TimeZone`.
  Time zone rules are now from 2026, and the system's own rules are used where it has them.
- **Commands, controls and stores work without a window.** `ActionBus::dispatch`, `query` and
  `register` need only the app; code holding a window uses the `_in` forms. `Drive::apply` gets an
  `ActionContext`, command handlers a `CommandContext`, and both ask for a window only when they need
  one. `Source` replaces `InvocationSource`, and `Commands::invoke` replaces `execute_with`.
- **Interceptors see commands** as well as actions, with their source and arguments, and can refuse
  them. A rule that matches action names must also check `call.command()`.
- **Event, error and action enums are `#[non_exhaustive]`.** Add a `_` arm where you match one. New
  variants no longer break apps ([API stability](docs/api-stability.md)).
- `Fx::set_keyed_field` takes a `'static` `Fn` for its field.

### Fixed

- **A panic in a handler no longer ends the app (#130).** Listeners, bus actions, commands, store
  handlers and document handlers are contained. Actions, commands and batches roll their stores back
  and answer `HandlerPanicked`. `App::on_contained_panic` and `Store::on_error` report panics, and
  `guiraffe_core::crash::install` writes a crash report with the last 32 actions. A panic while
  drawing still ends the app.
- **Invalid input no longer panics or hangs (#136)**: text ranges, key contexts, paths, dash
  patterns, animations and empty images.
- **Less is redrawn (#125, #153).** Cached views inside deferred overlays keep their layout and paint
  records across idle frames. Several live surfaces can repaint in one frame without rebuilding
  unchanged content, also beside a flow canvas or scroll panel and with accessibility enabled. A
  native drag, a dock indicator and a splitter press update only the views they affect.
- **The calendar's year view is about twice as fast**: it draws a day as one element, and changing the
  year takes 6 ms instead of 11 (p99, 10,000 events).
- **Text selection redraws when only the text view repaints (#299).** Word, line and long-press
  selections could keep a stale highlight or copy the wrong text.
- A control that is removed takes its tooltip with it at once, not after the grace period (#299).
- A Mermaid flowchart edge from a node to itself no longer runs back through the node.
- The check mark on a `List` row is drawn in the row's text colour; it was nearly invisible (#299).

### Added

- **Stores on the action bus.** `#[bus]` on a `store!` field or event, and `store.expose(path, ..)`,
  offer them to scripts, tests and MCP clients by name.
- **`guiraffe-mcp`** serves an app to MCP clients over stdio or a private Unix socket. Nothing
  listens until the app starts it. Guide: [commands, scripting and MCP](docs/guides/scripting.md).
- **`Store::follow`** runs a function with a selected value now and on each change, without a view:
  for an audio engine, a file or a connection that follows the state.
- **Plot and timeline controls (#290, #291, #293, #294).** Use
  `PlotHandlesState::set_context_menu` for a native menu on right press,
  `set_min_hit_diameter` for larger pointer and accessibility targets, and
  `set_snap` for per-axis grids with modifier bypass. `VRule` takes pixel coordinates.
  `BarCurveView::set_value_labels(false)` hides the scale for hosts with their own readout.
- **TreeList (#292, #296).** `set_highlight_query` marks matching text in native rows.
  `set_native_row_drag` lifts the measured row under the pointer. The destination callback
  returns a replacement preview or `None` to restore the row.
- **Popover and track rendering (#288, #289, #295).** Popovers opened at mount acquire
  focus after their trigger is registered. Cached paint leaves inside deferred content
  can repaint independently with stable scene length. `TracksView` retains row extents
  through transfers. Use `TracksView::cached_view` in a fixed-size parent to isolate them.

- **Turned text (#262).** `Text::rotate(QuarterTurn::Ccw | Cw)` paints one line a quarter turn
  (-90° reads bottom to top, +90° top to bottom) in a box of the turned size, so layout, hits
  and tooltips follow it; `truncate(true)` ends it in an ellipsis along the turned axis; the
  accessible label is the plain string (`Text::id` to name it). DataUi `text` takes
  `"rotate": "ccw" | "cw"`. Underneath, GPUI's `Window::with_quarter_turn` paints glyph sprites
  with a pixel-exact quarter-turn matrix (no extra rasterization, monochrome antialiasing).
- **Extendable bases (#237): TimeRuler rows, TracksView and DopeSheet hooks.** Guide:
  [docs/guides/extending-bases.md](docs/guides/extending-bases.md).
  - `RulerStyle` (presets `FULL`, the default, `BARS`, `SECTIONS`, `LOOP`, `MARKERS`) and
    `LocatorLayer` pick a `TimeRuler` row's layers (ticks, numbers, playhead, seek, loop range,
    time selection, markers or section blocks); gestures follow the layers.
    `TimeRuler::set_style`, `style`, `set_transform`, `transform`, `selection`,
    `TimeSelectionEvent` (time-selection drags on a row with that layer).
  - The ruler playhead is a render-only overlay read from a `LiveCell<f64>`
    (`TimeRuler::playhead_cell`, `set_playhead_cell` to share one): playback writes the cell
    and no ruler row renders (gated in `bench/tests/timeline_hooks.rs`).
  - `TracksView::set_lane_painter` (`LanePainter`, `LanePaint`): per-row content behind clips.
  - `TracksView::set_clip_zones` (`ClipZones`, `ClipZone`, `ZoneQuery`, `ZoneTarget`):
    host grab zones inside clips (fade corners, a gain handle, a repeat edge), before move
    and trim; `hovered_zone`; `set_edge_grab` sets the trim zone width.
  - `TracksView::set_overlap_policy(OverlapPolicy::Allow)`: moves, trims and transfers run
    over other clips; `overlap_preview` lists the covered spans (`tracks_model::Overlap`) and
    the release emits `TracksEvent::OverlapEdit` for the host to trim under, then apply.
    `TracksModel::plan_transfer_over`, `plan_trim_over`; `Track::trimmed_over`,
    `Track::overlapping`.
  - `GuiraffeTheme::drag_slop` (4 px): how far a press moves before it is a drag.
    `Gestures::themed()` (now the default) reads it at each press; `TracksView::set_drag_slop`
    overrides it per view.
  - `DopeSheet::set_key_painter` (`DopeKeyPainter`, `DopeKeyPaint`): custom key shapes;
    `DopeSheet::set_row_painter` (`DopeRowPainter`, `DopeRowPaint`): paint-level per-row
    content behind keys.
- Paths, fills and areas in `PlotSurface` (#243, `docs/design/blocks/plot-paths.md`).
  `plot::Primitive::{Polyline, Polygon, Area, Bezier}` in world units mapped by the new
  `PlotContext::transform()` (a `ViewTransform`), with `PathPoints` (shared `Rc` point lists,
  pointer-first equality, `PathPoints::sample`), `Stroke` (`hairline`/`trace`/`bold`, theme
  `StrokeWidth`s, optional `glow`), `Tint` (`Ink::alpha`) and `Baseline::{Value, Bottom, Top,
  Trace}` (an area between two traces). `PlotSurface` now caches per layer: an unchanged
  layer replays its paint record (no allocation), a pan moves kept paths without
  tessellating them, and a changed polyline rebuilds only its changed 1,024-segment chunks.
  `PlotSurface::paint` (draw a plot from your own canvas) and `PlotSurface::last_stats`
  (`PlotPaintStats`). Gates: `bench/tests/plot_paths.rs`, `crates/timeline/tests/plot_paths.rs`.

- TracksView host snap targets: `TracksView::set_snap_targets(SnapTargets)` (clip edges,
  markers, the playhead; sorted once, read without allocating per move) with `Snap::targets`
  and `Snap::radius_px` as the reach. Within the reach a target beats the grid; the bypass
  (Shift) turns all snapping off. A moved group snaps as one: the smallest correction that
  puts any moving clip's start or end on a target moves every clip, keeping offsets; a clip
  never snaps to its own original edges. Trims snap their edge the same way. The preview is
  the drop (no jump on release), and `TracksView::drag_snapped() -> Option<Snapped>` reports
  the time and source (`Target`, `Grid`, `Bypassed`) that won, for the host's indicator.
  Gated with 300 targets and a 300-clip group (`bench/tests/allocator.rs`).
- gpui-fast: movable cached views (#242 follow-up). `ViewElement::movable()` (and
  `guiraffe_layout::Region::movable()`) lets a cached view that only moved by whole device
  pixels be drawn from a copy of what it drew, translated and clipped to its new mask, instead
  of rendering it again. `VirtualList` and `VirtualGrid` place their items this way: a scroll
  renders 0 rows, and a scroll frame at 100k items allocates 98 (was 237). Cached views laid out
  again as they were now reuse last frame's layout record (no allocation), and a moved view
  keeps its rebuild handle when it is still valid.

- **Viewport and axis blocks (#245).** `guiraffe_geometry::axis` is the one home of the axis
  maths: `Axis` (now with `scale_px`, `fit_px`, `reveal`, `clamp_to`, `transform`,
  `set_from_transform_x`/`_y`), `ValueAxis`, `LinearAxis`, `LogAxis`, `TaperAxis`, `AxisMap`,
  `ValueRange`, `LogFrequency` (now also a `ValueAxis`), `frequency_ticks` and `hz_label`. New
  `Viewport` (two axes, `y_flipped`, `bounds`): anchored `zoom_at`, `zoom_to_box`, `pan_px`,
  `fit`, `reveal`, `set_size`, `visible`, `clamp` and per-axis scale limits, deriving the
  `ViewTransform` every surface consumes. `WheelZoom` is the wheel policy (wheel scrolls y,
  Shift x, Ctrl/Cmd zooms x, Ctrl+Alt zooms y). `guiraffe_components::viewport::ViewportState`
  owns a `Viewport` and emits `ViewportEvent::Changed` only on a real change; `wheel(&Wheel, cx)`
  plugs into `Gestures::on_wheel`. `PlotSurface`, `TracksView`, `DopeSheet`, `DopeCurves`,
  `CurveView` and `WaveformView` gain `transform()` and `set_transform(t, cx)`. Allocation gates
  in `guiraffe-bench` (`tests/spatial.rs`): viewport changes allocate nothing.
- **Hit testing and spatial indexes (#239).** `guiraffe_geometry::spatial`: `IntervalIndex`
  (1-D items on lanes: `set`, `remove`, `rebuild`, `at`, `topmost_at`, `overlapping`,
  `edge_near`), `RectIndex` (uniform grid: `set`, `remove`, `set_z`, `at`, `topmost`,
  `intersecting`, `contained`, `nearest`, `nearest_toward`), `pick_nearest` and the standard
  radii `GRAB_HANDLE` (7 px) and `GRAB_EDGE` (5 px). Queries borrow and allocate nothing; gates
  over 100k items check microsecond queries, allocation-free queries and moves. New
  `guiraffe_components::hit::HitTest` (`hit`, `hits_in`), implemented by `DopeSheet`
  (`DopeHit { target: DopeTarget, row, channel, time }`), `CurveView` (`CurveHit`), `DopeCurves`
  (`DopeCurvesHit`) and `WaveformView` (`WaveHit`); each agrees with what its own press grabs.
  `CanvasState::set_arrow_target_index` serves Canvas arrow navigation (#250) from a
  `RectIndex` (`canvas::arrow_target` is the pure step).
- Virtualised containers and scrollers (#242, `docs/design/blocks/virtualisation.md`).
  `guiraffe_geometry::extent::{Extents, Scroll, ScrollPhysics, Kinetic}`: prefix-sum windowing
  along one axis (uniform O(1), sparse base + overrides, or dense), binary-search `index_at`,
  `range_in` and `edge_at`, f64 positions (exact past 10M rows); clamped `Scroll` with `reveal`
  and `thumb`; decaying flings. `guiraffe_layout::{VirtualList, VirtualGrid, ScrollSync,
  Overview}` (also re-exports the extent types, and `ScrollSource`, `ScrollChange`,
  `VirtualProbe`): a 1-D list of variable-size items in either orientation, a 2-D grid with
  frozen header rows/columns, scroll shared between panes (wheel, `fling`, `reveal`), and an
  overview window (drag to pan, click to jump, `on_zoom` for edge drags). A scroll renders the
  container alone (the host 0 times) and builds only items that came into view; gated at 100k
  items (`crates/layout/tests/virtualised.rs`, `bench/tests/virtualised.rs`). Known gap: moved
  built items still re-render (KNOWN_ISSUES.md).
- Gesture block, rest of the widgets (#238): DopeSheet (body and ruler scrub), DopeCurves,
  TimeRuler, GanttView, Flow (canvas and minimap), DataGrid, Sheet, SortableBoard and the
  managed dock (tab moves, split and dock-edge resizes) now run on `Gestures`; their private
  pointer capture and threshold code is gone. Escape now cancels a drag on every one of them
  (wherever focus is), and a release outside the window cancels instead of leaving a drag stuck.
  `GestureStep::offset` re-bases a step's positions into another frame; `GestureStep::position`
  and `GestureStep::modifiers` read them off any step.
- DopeSheet extension hooks: `DopeSheet::set_content_handler` with the
  `DopeContentHandler` trait: first refusal on presses over the rows, then the whole captured
  gesture, like TracksView's `ClipContentHandler`. Apps draw their own items with
  `set_row_overlay` and handle them here. The handler receives the sheet's one hit answer,
  `DopeHit { target, row, channel, time }`, the same value `HitTest::hit` returns (#239);
  each view has exactly one public hit API (`HitTest`).
- Selection block (#246): `guiraffe_geometry::select::{Selection, SelectOp, SelectMode,
  Ordering, ListOrder, IndexOrder, NoOrder, SelectModifiers, RectQuery, BoxSelect}`. One
  GPUI-free model over the caller's stable ids: an O(1) `contains`, insertion order, an anchor
  for Shift-range, a focus for the keyboard, `version()` for repaint gating, and the ops Click
  (Replace, Toggle, Add, Range, RangeAdd over an `Ordering`), Box, All, None, Invert, Step and
  Set. `BoxSelect` re-applies a rect query's hits to the press-time selection on every move;
  `RectQuery` is any `Fn(WorldRect, &mut dyn FnMut(K))`, so the spatial index (#239) plugs in.
  `SelectModifiers` maps held keys to a mode (toggle Cmd/Ctrl, range Shift, box-add Shift).
  Gates (`crates/geometry/tests/alloc_gates.rs`): 120 box-select moves over 10k ids allocate
  nothing; a 10k range op allocates nothing and stays in microseconds.
- Snap block (#247): `guiraffe_geometry::snap::{Snap, Snap2, Grid, Feel, SnapMode, MeterMap,
  BarSpan, FixedMeter, SnapTargets, Snapped, SnapSource, GridLevel}`. One snap policy per axis:
  `Grid::Every(step)` (seconds, frames, value steps), `Grid::Bar` and `Grid::Note { division,
  feel }` resolved against the app's `MeterMap` (so 7/8 after 4/4 snaps right), host targets
  within a pixel radius, `Always` or `Magnetic`, and a bypass `Option<Modifier>` read live from
  the held modifiers. `step_at` and `lines_into` give nudge sizes and leveled grid lines.
  10k snaps with a 100-change meter map and 1k targets allocate nothing.
- `Modifier::Command` (Control or Platform: the shortcut key on every OS).
- `TimeRuler::set_snap`/`set_meter`/`snap_time`: loop-range, locator and seek drags snap.
- `CurveView::set_meter`, `set_snap_targets`, `set_held_modifiers`; `TracksView::set_meter`,
  `set_select_modifiers`; `WaveformView::set_snap_targets`; `SortableBoard::selected`,
  `set_select_modifiers`, `select_click`; `GridOptions::select_modifiers`.

- CachedCanvas flings stay flat (#240): the transform's origin is snapped to whole device
  pixels when painting (`snap_transform`, `CachedCanvasState::painted_transform` for hit tests),
  so every pan, fractional trackpad offsets included, moves kept paint and draws exactly what a
  fresh paint at the snapped position draws. Buckets and items now record whole (unclipped), so a
  moved bucket is complete at any distance; buckets entering the overscan band are painted ahead
  at most `set_prewarm(n)` a frame (default `DEFAULT_PREWARM` = 2; buckets in view always paint),
  and at rest the canvas keeps painting ahead until the band is ready. `DEFAULT_OVERSCAN` is now
  256 px (was 64). A 2 s fling at 60 Hz over 10,000 notes allocates at most 307 a frame, median 14
  (steady 14); with a curve per note, max 4,130, median 1,214 (first tessellations).
  `PaintStats::buckets_deferred` counts buckets left for a later frame.
- Live values (#244), `guiraffe_core::live`: `LiveCell<T: LiveValue>` (a small `Copy` value),
  `LivePulse` (discrete events that latch for at least one frame; `PulseFrame { lit, held, count }`,
  optional `with_hold`) and `LiveRing<T>` (a single-producer stream). Writes come from any thread,
  including a real-time audio callback: atomics only, no lock, allocation or syscall. Readers
  `watch` a source; `LivePublisher::attach(window, cx)` publishes once per display frame, notifying
  exactly the views that read a dirty source (no host pump, no root notify), and sleeps when idle
  (idle poll, or `LiveWaker::wake` from non-real-time threads). `LivePublisher::publish(cx)` for
  tests and manual hosts. Readers in `guiraffe_layout`: `live_view(&cell, paint, cx)` and
  `pulse_view(&pulse, paint, cx)` (`PaintView`s). Gated by `bench/tests/workstation.rs`.
- **`LevelBar`, the general progress or level bar (#253)**, `guiraffe_components::level_bar`.
  `LevelBarOptions` (orientation, `min..max` range, `from_end` fill, colour stops `LevelZone`,
  `color`, `value_alpha`, `secondary_inset`, `marker_px`, `latch_px`, `well`, `track_alpha`,
  `ticks`, `thickness`, `length`, `fill`; `sized(el)` sizes an element as the bar) and
  `LevelReading { value, secondary, marker, latched }` (a two-word `LiveValue`). Two forms:
  `paint_level_bar(bounds, &options, &LevelColors, reading, window)` paints one bar (no
  allocation; composites call it), and `LevelBar::new(&LiveCell<LevelReading>, options, cx)` is a
  render-only `PaintView` painter that repaints alone when the cell is written from any thread.
  `LevelScale` is the general tick-label column (`scale_marks`, `scale_label`, `ScaleMark`,
  `ScaleSide`). A meter is now a composition of these bars (see Changed).
- Live values: `LiveRing::{len, is_empty, clear, replace}` (a producer replaces a frame of bins
  or a wavetable in place), `LiveCell::watchers` and `LiveRing::watchers` (diagnostics), and
  `LivePublisher::{ensure_attached, is_attached}`. GUIraffe's live readers (`live_view`,
  `pulse_view`, `LevelBar`, `MeterBank`, the value and XY live markers, the step grid's
  playhead, `Scope`, `Spectrum`, `Wavetable`) attach the publisher to their window when they
  first paint, so an app never calls `LivePublisher::attach` itself. When the attached window
  closes, the publisher detaches and the next reader to paint attaches it to its own window.
- gpui-fast: `Window::observe_frames(f) -> Subscription` (an allocation-free hook at the start of
  each delivered frame, returning `FrameDemand::{Continue, Idle}`), `Window::request_frames`,
  `Window::frames_requested`, `Window::run_frame_observers`.
- **Disabled reasons on every command surface.** `CommandAvailability` (in
  `guiraffe_commands`) is the one presentation of a command that cannot run: the palette, the
  `Menu` and the ribbon all list it inert and dimmed, with the reason (the command's
  `disabled_reason`, `"Disabled"` without one, or `"Not available here"`) as a hover tooltip and
  the row's accessible description. The palette (`spotlight_actions`, `open_spotlight`) now
  carries the reason; before it only had the enabled flag. `Commands::set_disabled_reason`
  (and `Registry::set_disabled_reason`) changes it live: with `set_enabled` it emits
  `RegistryEvent::AvailabilityChanged` without moving `RegistryState::revision`, so an open
  palette patches that one row (`SpotlightState::set_availability` /
  `SpotlightModel::set_availability`: no re-projection, no re-index, no rebuild) and menus read
  availability at paint time from their cached rows. Nothing changes, nothing renders.

- Compositing blocks in `guiraffe_layout` (#241), so custom controls never pay for each other's
  redraws. `region(&view)` places a view as a decoupled region (a `Styled` cached view sized by
  its host): notifying it renders it alone, in a stack, a scroll area or a `uniform_list` row.
  `PaintView<P: Painter>` with `paint_view(&view)` is a render-only view: `PaintView::update`
  repaints it with no render of anything else and no new layout (no node created, no style or
  child write). `Fused` generalises `MeterBank`'s cell lease: hosts place `fused.cell(i)` (or
  call `Fused::record` from their own element), one owner view paints every item at its cell
  (`Fused::painter`, `Fused::watch`), and changing N items repaints one view. `Decorate` adds
  `.with_overlay(..)` / `.with_underlay(..)` to any element: drawn at its bounds with no wrapper
  box or state entity, passing input through unless `overlay_input(true)`. Render-count gates in
  `crates/layout/tests/compose.rs`, allocation gates in `bench/tests/compose.rs`. Design:
  `docs/design/blocks/compositing.md`.
- CachedCanvas pans allocate nothing (#240): a pan by whole device pixels within the overscan
  moves each visible bucket's kept primitives instead of painting its notes again
  (`PaintStats::buckets_moved`). A pan frame allocates 14 at 7,000 and 10,000 items, as a steady
  frame does (it was 1,358), and draws exactly what painting the panned view afresh draws
  (`tests/cached_canvas_visual.rs`). gpui-fast: `Window::record_paint_in(record, region, f)`
  records under a mask reaching past the element, replays clip to the current mask, and
  `Window::replay_paint_at(&mut record, offset)` moves a record (quads and sprites copied, paths'
  vertices moved in place in two kept copies used in turn); it refuses offsets that aren't whole
  device pixels, and the canvas then paints afresh.
- CachedCanvas allocation gates (`bench/tests/cached_canvas.rs`): a steady frame allocates 14 at
  10 and 10,000 items, one changed note 33 at both, a pan 1,358 at 7,000 and 10,000 (bounded by
  the visible notes). A pan moves kept path tessellations (`PaintStats::paths_translated`) instead
  of tessellating again; a zoom tessellates only visible paths. A changed item repaints alone:
  the rest of its bucket replays per-item records. gpui-fast: `Window::paint_path_at` paints a
  path moved by an offset with one vertex copy.
- `guiraffe_core::FillPaint`: an element that fills its parent and paints with one inline
  closure, allocating nothing per frame (unlike GPUI's `canvas`). Scope, Spectrum and the
  wavetable view use it (#249).
- `guiraffe_core::variant::{stroke_hue, STROKE_CONTRAST}`: a palette colour shaded for a
  stroke on the theme's body surface (3:1 non-text contrast). Flow edges and ports use it
  (#249).
- `SampleBuffer::watch(&view, cx)`: repaint a custom view on every `publish` until it is
  released, for views drawing a buffer outside guiraffe-timeline (#249).
- Gesture block (#238): `guiraffe_components::gesture`. The pure `Gesture<H>` machine (press,
  click versus drag by a threshold, click count, modifiers captured and live, cancel) now
  reports `GestureStep::Press(Press<H>)` first; `Press::is_double` and `Click::is_double`.
  `Gestures<H>` attaches it to any element with `GestureExt::gestures(&g)`: pointer capture
  outside the element, Escape, live modifier changes, a lost release (cancels) and the wheel
  (`on_wheel`, `Wheel`), all in element-local coordinates. Builder: `only(button)`,
  `focus_on_press`, `hit`, `on_step`; host `cancel()`. Canvas, XyPad, ValueControl,
  TracksView, CurveView and WaveformView run on it. See docs/design/blocks/gesture.md.
- Canvas keyboard editing (#250): the canvas is a tab stop; `CanvasState::on_item_key` hears
  the focused item's keys (every press and repeat, with `guiraffe_geometry::Modifiers`) before
  navigation and answers `ItemKeyOutcome::Handled` or `Unhandled`; `ItemNavigation::{Arrows,
  Tab, Along(Orientation)}` picks how unhandled keys move focus; `set_arrow_target` lets a
  spatial index pick arrow targets. Re-entering the canvas restores its focused item.
- BarCurveView keyboard editing (#251): a focused bar (`focused_bar`, `set_focused_bar`; a press
  focuses the bar under it); Left/Right/Home/End move along the row, Up/Down nudge the bar by
  `BarCurve::nudge_step` (a quantisation step, or 1% of the range; Shift fine) with one
  `BarEvent` per press and per repeat; read-only views navigate only. A focus ring marks the
  bar and the view's accessible value reads "Bar i of n: value". The pointer runs on the
  gesture block. `canvas::nav_index` is the index form of the canvas navigation rule.
- `guiraffe_geometry::{Modifiers, Modifier}` (GPUI-free modifier keys and one-key settings)
  and `guiraffe_core::ModifiersExt::to_modifiers()` for GPUI's modifiers.
- `guiraffe_components::cached_canvas` (#240): a paint block for surfaces with thousands of items.
  `CachedCanvasState` keeps one `Sketch` (rects, polygons, polylines, `CachedPath` shapes and
  `SharedString` text, in f64 world units) per `u64` key, buckets items by layer and world cell,
  and keeps each bucket's paint as a `gpui::PaintRecord`. One changed item repaints its bucket
  and copies the rest; equal sketches notify nothing; `set_transform(ViewTransform)` scrolls and
  zooms without rebuilding items or reshaping text. Render it with `CachedCanvas::new(&state)` or
  call `CachedCanvasState::paint` from any paint closure (the interactive `Canvas`).
  `last_stats()` reports buckets painted, replayed and culled. Guide: docs/guides/cached-canvas.md.
- gpui-fast: `PaintRecord`, `Window::record_paint` and `Window::replay_paint` keep what a paint
  closure painted and paint it again in later frames (refused under another scale factor, content
  mask or opacity); `Path::<Pixels>::translated` moves a built path without tessellating it again.
- `guiraffe_geometry::{WorldPoint, WorldRect, PxRect, ViewTransform}`: the world coordinates and
  view transform every surface consumes (docs/design/blocks/viewport-axes.md).
- Orientation-generic base controls (#248). `Strip` (`guiraffe_components::strip`): a row,
  column or ring of arbitrary controls (`StripItem`s), with spacing, cross-axis `StripAlign`,
  optional overflow into a "…" menu (`.overflow(true)`, rows and columns, the `OverflowRow`
  machinery) and keyboard stepping that follows the layout: Left/Right in a row, Up/Down in a
  column, either pair around a `Ring` (wrapping on a full ring), Home/End to the ends, for
  items given a `StripItem::focus` handle. `StripLayout::{Line(Orientation), Ring(Ring)}`;
  pure logic in `strip_step` and `ring_offsets`. `RangeSlider::set_orientation` (vertical:
  bottom to top, Up/Down keys) and `ChipGroup::set_orientation` (vertical: one column).
  One shared `guiraffe_core::Orientation` (default `Horizontal`) for every orientable control.
- `guiraffe_layout::Layers` (#225): an underlay, the content and an overlay stacked in the same
  bounds, driven by a `LayersState`. `set_active_layer(slot, window, cx)` picks the layer that takes
  pointer and keyboard input; the others pass it through (they register no hitboxes, occlude
  nothing and are no tab stops), and focus moves to the active layer's handle
  (`set_layer_focus`). `set_receives_input` lets a passive layer take the pointer too.
  `layer_view(&entity)` makes a layer a cached view, so notifying one layer re-renders it alone;
  an overlay notify allocates what notifying the same cached view alone does (gated in
  `bench/tests/layers.rs`). No clip is added. Pure routing is `LayerRouting`. Design:
  `docs/design/layers.md`. GPUI gains `Window::with_input_inert` for it (vendor/README.md).

- Timeline snap bypass and selection modifiers (#213, #215). `TracksView` clip moves, trims
  and empty double-clicks skip the snap grid while Shift is held, read live on each pointer
  move (`set_snap_bypass(SnapBypass)`, the `CurveView` setting; keyboard nudges always snap);
  `TracksView::drag_preview_action` reads the pending drag edit. In `TracksView` and
  `DopeSheet` a click selects one item, Ctrl/Cmd-click toggles one and Shift-click extends a
  range from the anchor (the last plain or toggle click): clips starting between the two
  clips' starts on the tracks between them (`TracksModel::clip_range`), or keys in the time
  range on the rows between (`DopeModel::extend_select`). `DopeSheet::set_offset` scrolls the
  rows for host pans.
- `TreeModel::navigate_shown`: keyboard navigation over a projection of the rows (#211).
  With a filter or search set, Left and Right in a tree now fold and unfold the cursor's
  group (or move to its parent or first listed child): a folded group hides its matching
  rows and stays listed as their path, and unfolding lists them again.
- Toast severity (#212): `Toast::severity` / `Toast.severity` takes the new shared
  `guiraffe_core::Severity` (`Neutral`, the default, `Info`, `Success`, `Warning`, `Error`).
  It sets the card's icon in the theme's semantic colour (info, success, warning, danger
  tokens), the accessible role (`alert` for warnings and errors, `status` otherwise) and the
  label read before the message ("Error: …"). Document toasts take `"severity"`.
- Toasts no longer block the UI underneath (#236): only the card's own buttons (action,
  close) take the pointer; clicks and wheel events elsewhere on a toast reach the UI below.
  Hovering still pauses the countdown. The vendored `Notification` gains `occlude(bool)`.

- One `ToggleControl` for checkboxes, switches, toggle chips and latched buttons (#228),
  styled by `ToggleStyle`: plain public fields (`look`: `ToggleLook::{Checkbox, Switch,
  Button}`, `off_variant`, `on_variant`, `size`, `compact`) and `const` presets `CHECKBOX`,
  `SWITCH`, `CHIP` and `LATCHED`. Builder `ToggleControl::new(style)` with `label`, `icon`,
  `tooltip`, `checked`, `disabled`, `path`, `element_id`, `style`; host setters
  `set_checked`, `set_label`, `set_disabled`, `set_style`, `update_style`. Actions `toggle`
  and `set_value` (bool), event `ToggleEvent`. The `checkbox` and `switch` document kinds
  render the `CHECKBOX` and `SWITCH` presets.
- One `ProgressRail` for step indicators and activity timelines (#230), styled by
  `ProgressRailStyle`: public fields `orientation`, `interactive`, `bullet` (`Numbered`,
  `Dot`), `active_look` (`Ring`, `Filled`), `connector_includes_active`, `focusable`,
  `bullet_size`, `line_width`, and `const` presets `STEPPER` and `TIMELINE`. Items are
  `RailItem`s (title, description, colour, custom bullet). The `stepper` and
  `activity-timeline` document kinds render the two presets.

- One `SegmentedControl` for tab rows, segmented controls and single-select chips (#235),
  styled by `SegmentedStyle`: plain public fields (`look`, `indicator`, `role`, `activation`,
  `orientation`, `overflow`, `size`, `full_width`, `closable`, `focus`, `strip_width`,
  `reselect_events`, `selected_color`) and `const` presets `TABS`, `TABS_VERTICAL`,
  `PILL_TABS`, `SEGMENTED` and `CHIPS`. One id-keyed model (`SegmentedDoc` in a store,
  `SegmentId`, `segmented_store`, `SetItems`, `SetSelected`) with index access
  (`selected_index`, `set_selected_index`, bus `set_value`) and an optional selection. Every
  item feature (icon, icon only, tooltip, badge, closable, disabled, accessibility label)
  works in every style. The bus `select` takes an id, `{index}` or a label. A vertical
  segmented radio group (Up/Down, icon-only segments with tooltips) covers daw#1137. The
  showcase has one SegmentedControl entry with a preset switcher. The `tabs` document kind
  and a `preset` property on `segmented-control` map documents to presets.

- One `Disclosure` for accordions and expanding lists (#229), styled by `DisclosureStyle`:
  plain public fields (`variant`: `Contained`, `Separated`, `Filled`, `Rising`; `chevron`,
  `multiple`, `body`: `BodyHeight::Natural` or `Reserved(px)`, `heading_level`,
  `escape_closes`, `focusable`) and `const` presets `ACCORDION` and `EXPANDING_LIST`. One
  change event, `DisclosureChange(Vec<usize>)`, carries the open set. The `accordion` and
  `expanding-list` document kinds map to the presets.

- Splitter per-pane limits (#224): `pane_min_size(index, px)` and `pane_max_size(index, px)`
  replace the shared `min_size`/`max_size` for one pane (DataUi `pane-min-sizes`,
  `pane-max-sizes`). A drag stops at them, and when the container runs out of space the panes
  above their minimums shrink first; only then does a `fixed_pane` give way, down to its own
  minimum. Panes are not clipped. Without per-pane limits the layout is unchanged.
- MeterBank dB scale (#227): `MeterBank::set_scale(Some(ScaleSide::Start | End))` draws a
  shared scale column of `MeterOptions.ticks` beside the bank, aligned with its meters' length
  (fixed or filling) and with the same unit mapping as `Meter`. The scale is its own view
  (`MeterScale`), so publishing levels repaints the meters alone; a host placing the bank's
  cells puts `MeterBank::scale` where it wants. `scale_marks` and `scale_label` are the pure
  label logic `Meter` now shares.
- Timeline: waveform editor widgets (#209). `WaveformView` draws a static, multi-channel
  peak/RMS view from host-supplied mip levels (`WaveformPeaks`) on a frame `Axis`, picking a
  mip level per zoom and at most one column per pixel, with the trimmed region highlighted, a
  playhead and a time-range selection. It edits `WaveformMarkers` (start, end, loop with a
  crossfade handle, slices, warp; snapping to a grid, host targets and other markers; locks)
  and fade handles over a `FadeCurve` (`FadeShape`: linear, equal power, exponential,
  logarithmic, S-curve, tension), emitting live and committed `WaveformEvent`s; the host owns
  the data and undo. `SliceList` lists the slices and follows the markers.
- XY pad (#222): `XyPadControl` sets two values at once with a draggable puck, each axis over its
  own `ValueMapping`. Optional grid snap (`XyGrid`), Shift for fine drags and nudges, arrow-key
  nudging, double-click resets to the defaults. `set_value` takes `[x, y]`; each axis is also its
  own bind target (`XyAxisControl` at `<path>/x` and `<path>/y`, or `axis_paths`). A modulation
  region (`XyRange`) and a live marker with an optional fading trail (`XyLiveFeed`, repaints
  alone). Emits `XyEvent::Changed { x, y, source }`; host setters never emit.
- CurveView edit-time snapping (#220): `set_snap_grid(time, value)` or
  `set_snap(CurveSnap::custom(|t, v| ..))` snaps breakpoint drags while dragging (the preview is
  the snapped position, and the committed edit is the last preview) and `insert_at` times.
  Shift bypasses it (`set_snap_bypass(SnapBypass)` picks another modifier or `Never`);
  `snap_point(t, v)` snaps a host's own inserts. Tangent handles are not snapped.
- Knob and slider gestures (#223): Alt/Option-drag adjusts fine on `KnobControl` and on
  horizontal and vertical `SliderControl`s (mixer faders), at the knob's Shift sensitivity, from
  the current value with no jump to the pointer; pressing or releasing Shift/Alt mid-drag changes
  speed without a jump. Control-click (and, on sliders too, double-click) restores the default
  with one change event and no drag; a modulation arc keeps its Alt/Control drag.
  `SliderBuilder::reset_value` sets a slider's reset target (otherwise the mapping's default),
  `SliderControl::reset_value` reads it (#226). The shared pieces are public: `value_press`,
  `ValuePress`, `is_fine`, `RelativeDrag`, `FINE_SCALE`.
- DopeSheet drag cancel (#219): `cancel_drag(cx)` aborts a key move, duplicate, scale, value or
  bend drag, or a box selection: the keys go back, the viewport and selection stay, nothing is
  committed. Escape does it while the sheet has focus. `is_dragging()` reports a gesture.
- TracksView trim preview (#218): `trim_preview(cx)` returns the clip edge trim being dragged
  (`TrimPreview`: clip, edge, pending start and length in seconds), so a host can show the pending
  length elsewhere while a clip is resized.
- TreeList cursor (#217): `TreeEvent::CursorMoved { node }` when the keyboard moves the cursor
  (the selection does not follow), and a `cursor()` getter, so a browser can preview the row
  under the cursor.
- TreeView viewport height (#216): `set_fill_height(true, cx)` makes the tree fill its parent's
  height, measured at layout, with scrolling and the rows drawn following it;
  `set_viewport_height(px, cx)` sets a fixed height (288 by default); `viewport_height()` reads it.
- SegmentedControl item features (#205): `SegmentedItem` segments with an icon (any `IconNamed`;
  icon only or icon plus label), a tooltip and a disabled flag; `&str`, `String` and
  `SharedString` still convert into text segments. An optional no-selection state for mixed
  selections (`set_selection(None)`, `selection()`) hides the indicator; ←/→ then start at the
  last/first enabled segment. Disabled segments refuse pointer, menu and bus selection
  (`ActionError::Disabled`) and the keyboard skips them; `set_item_disabled` is a window-free
  host write. All overflow modes keep working. `items()` now returns `&[SegmentedItem]`.
- Time scrollbars (#207): `TracksView` and `DopeSheet` take an optional horizontal scrollbar
  under the body (`set_time_scrollbar`: drag the thumb to pan, press the track to page, drag
  a thumb edge to zoom, the wheel over it pans time) and an optional row scrollbar
  (`set_row_scrollbar`). `set_time_extent` sets the range the bar spans. `TracksView` gains
  `visible_range` / `set_visible_range` (a host write, no event); `DopeSheet` gains
  `visible_range` next to `set_view`. User navigation (wheel and bar) emits
  `TracksEvent::ViewChanged` / `DopeEvent::ViewChanged` with its `Source`. Both views share
  one element, `RangeScrollbar`, with pure `ScrollGeometry` and `ScrollGrip` math.

- `MeterBank` cells (#200): `MeterBank::cells` gives `MeterCells`, whose `cell(index)` is an
  element the host places in its own containers (mixer strips, track header rows). The bank's
  one view still paints every meter per frame, where its cell was drawn; the hosts are not
  rendered again. `MeterBank::cell_bounds` reports where a cell was drawn.

- Flow display-only ports (#197): `Handle::display_only(true)` draws a port muted, keeps its
  tooltip and refuses connection gestures, drops and `validate_connection`
  (`FlowError::DisplayOnlyPort`). `Graph::open_inputs` / `Scene::open_inputs` list the open
  inputs, never display-only ones; `PortAnchor::connectable`.

- `KnobControl` and `NumberFieldControl`, and `mapping::{ValueMapping, ValueMap}`, a value mapping
  (linear/log/exp, units, typed parsing) shared with `SliderControl`. See
  [Parameters](docs/guides/parameters.md).

- `Scope` and `Spectrum` (`guiraffe-timeline`): an oscilloscope (min/max per pixel column,
  trigger, lanes) and a spectrum analyser (log-frequency and dB axes, per-bin smoothing, peak
  hold, fractional-octave columns), fed from a shared `SampleBuffer` and repainting the trace
  alone. `ScopeLayer`, `SpectrumLayer`, `ScopeGrid` and `SpectrumGrid` for `PlotSurface`. See
  [Scope and spectrum](docs/guides/scope-and-spectrum.md).

- `Wavetable` (`guiraffe-timeline`, #221): a wavetable's frames over a shared `SampleBuffer`,
  stacked back and up in pseudo-3D or as a scrollable strip (`WavetableLayout`), with the host's
  (possibly fractional) position highlighted as a blend of the frames either side. A click or
  drag emits `WavetableEvent::Picked` / `PickEnded` with their `Source`; the host owns the table,
  the position and undo, and `set_value` on the action bus picks too. Each frame is decimated to
  its pixel width once per table change (`wavetable::WavetableColumns`), so a repaint of 256
  frames of 2048 samples with an unchanged table allocates nothing.

- Store binding (provisional): `store!`, `#[derive(Lens)]`, lenses with per-path change keys,
  `KeyedList`, and `ui!` bindings (`store(s) { … }`, `prop <= lens`, `prop <=> lens`,
  `{<= lens}`, `if <= lens`, `for row in <= list`, `on_x => Event`). See
  [Stores and binding](docs/guides/stores.md).
- `#[component(stateful)]`: components with their own state, registered on the action bus.
- `Event::source` and `EventRecord::source`; `ActionBus::current_source`.
- Overflow rows (`guiraffe_components::overflow`): `overflow_split`, `OverflowRow`, a "…"
  `more_button` and `OverflowToolbar`. Items that don't fully fit move into a menu; the
  selected and focused items are swapped in. `Tabs` overflows by default, horizontal rows
  and vertical strips alike (`TabsOptions::overflow`, `Tabs::overflowed`).
- `SegmentedControl` overflow modes (`set_overflow`: Clip, Scroll, Wrap, Menu), a measured
  `min_width`, bus registration (`register`, `register_later`: `select`, `next`,
  `previous`), `SegmentedSelected { index, source }` and the non-echoing `set_selected`.
- `Canvas` and `CanvasState` (`guiraffe_components::canvas`): local coordinates, hover per
  hit item, click versus drag with a threshold (modifiers at the start and live, pointer
  capture, Escape cancels), a cursor per item or drag, and accessible virtual items
  (`VirtualItem`) registered on the action bus at `<path>/<key>`, with arrow-key focus
  between them and paged snapshots. The pure gesture machine is `canvas::gesture`.
- Timeline: `DopeCurves`, the dope sheet's graph mode over the sheet's store and selection
  (host evaluator, per-channel value axes, bezier handles on every selected key, draw and
  erase tools); `value_axis` (log and taper axes) on `CurveView`; `frame_keys`/`frame_time`;
  `Primitive::Handle` on plot surfaces; `set_tab_navigation(false)` to keep Tab from the
  root's focus traversal. New `DopeAction`s `MoveKeys`, `MoveHandle` and `DrawKeys`.
- Theme: a `selected` token apart from primary (`GuiraffeTheme::selected`,
  `selected_colors`, `SelectedColors`), contrast-checked at 3:1 like the menu highlight. It
  colours the segmented control's selection, the Tabs indicator (underline, vertical, pill;
  per row `TabsOptions::selected_color`, `Tabs::set_selected_color`, `tab_selection`) and
  the "on" state of latched buttons and toggle chips (`controls::selected_variant`,
  `takes_selected_color`); semantic variants keep their colour. Unset, nothing changes.

### Changed

- `crates/app-widgets` is removed (#249): Passage owns Wavetable, StepGrid and Cables in its own crate, built on GUIraffe's public API. The StepGrid and Wavetable allocation gates went with them.

- **Render-only overlays are patch-safe.** `PaintView` (and `live_view`, `pulse_view`) paints
  its painter inside a paint layer over its bounds, and `Decorated` paints each underlay and
  overlay inside a paint layer over the child's bounds. A playhead, caret or note highlight
  moving over cached content is now patched into last frame and built once, instead of the
  patch being refused and the overlay built twice. Migration: none required; painters that
  wrapped their own output in `window.paint_layer` for this reason may drop it (`TimeRuler`'s
  playhead did).

- **TracksView clicks no longer nudge clips; ruler stacks; edge width parameters.**
  Migration:
  - A press on a clip now moves, trims, resizes a row or starts a marquee only after the
    pointer passes the theme's drag slop (4 px; it was press-to-drag): a smaller wobble is a
    click that selects. `TracksView::set_drag_slop(Some(0.))` restores press-to-drag.
  - `TracksView::set_time_ruler(Some(ruler), cx)` → `set_time_rulers(vec![ruler], cx)`;
    `set_time_ruler(None, cx)` → `set_time_rulers(Vec::new(), cx)`.
  - `TimeRuler::set_selection(range)` → `set_selection(range, cx)` (a row with the
    time-selection layer shows it).
  - `tracks_view::hit(track, axis, x, edges)` → `hit(track, axis, x, edges, EDGE_GRAB)`;
    `edit::grab_at(.., edges)` → `grab_at(.., edges, EDGE_GRAB)`.
  - `Gestures::set_threshold(px)` → `set_threshold(Some(px))` (`None`: the theme's slop);
    `Gestures::default()` now follows the theme's `drag_slop`.
  - `GuiraffeTheme` has a new field, `drag_slop`: struct literals without `..` add it.
  - `TracksEvent` has a new variant, `OverlapEdit` (only under `OverlapPolicy::Allow`).
- **Plot text is `SharedString`; `plot::paint` takes a transform (#243).** Migrate:
  `Primitive::Text { text: format!(..) }` -> `text: format!(..).into()` (a `&'static str`
  label: `.into()`, no allocation); `Markers(Rc<[(f64, String)]>)` -> `Rc<[(f64,
  SharedString)]>`; `plot::paint(cmds, bounds, theme, bg, window, cx)` -> `plot::paint(cmds,
  bounds, transform, theme, bg, window, cx)` with `ViewTransform::IDENTITY` for pixel-space
  primitives or `PlotContext::transform()`. Exhaustive `match`es on `Primitive` need arms for
  `Polyline`, `Polygon`, `Area` and `Bezier`. Hand-built `PathBuilder` curves, fills and glows
  in a plot become those primitives (`Stroke::trace(ink).glow(ink.alpha(0.3))`). DopeCurves
  now strokes its curves at the theme widths (trace 1.5 px, active 2.5 px; were 1.25/2).
- **One live mechanism: the five feed types are rebuilt on `LiveCell`/`LiveRing` (#244, #253).**
  `MeterFeed`, `LiveFeed`, `XyLiveFeed`, `StepPlayheadFeed` and `SampleBuffer` are removed. Every
  live value is now a `guiraffe_core::live` source written from any thread (atomics only; the
  audio callback may write it) and published by GUIraffe once per display frame, repainting only
  the views that read it. Nobody calls `publish` any more; the publisher attaches itself (see
  Added). Migration (Passage: `ui/level_meters.rs`, `ui/theme.rs`,
  `ui/chain/wavetable_view.rs`, `ui/compose/drum_editor.rs`):
  - Meters: `bank.feed(key)` -> `bank.level_cell(key)` (`LiveCell<MeterLevels>`);
    `MeterBank::feeds(&view, cx)` -> `MeterBank::level_cells(&view, cx)`;
    `feed.set_stereo(l, r); feed.publish(cx)` -> `cell.store(MeterLevels::stereo(l, r))`;
    `feed.set(0, l)` -> `cell.store(MeterLevels::mono(l))`; `feed.set_gain_reduction(db)` ->
    `cell.store(MeterLevels::gain_reduction(db))` (or set `gain_reduction` on the same
    `MeterLevels`); `feed.set_lufs(v, cx)` -> `bank.lufs_cell(key)?.set(v)`. Write with `store`
    (every write is fresh input to the ballistics, even an equal level; `set` skips equal
    values, so a steady level written with `set` decays). `MeterFeed` -> `LiveCell<MeterLevels>`.
  - Meters are a composition of general level bars: `MeterZone` -> `LevelZone` (field
    `below_db` -> `below`); `MeterScale` -> `LevelScale` (and `MeterBank::scale` returns
    `Entity<LevelScale>`; its debug selector is `level-scale`); `meter_well(theme, &options)` ->
    `level_well(theme, &options.level_bar())`; `zone_color` and `METER_INK_CONTRAST` move to
    `guiraffe_components::level_bar` (`zone_color`, `LEVEL_INK_CONTRAST`); `ScaleMark::db` ->
    `ScaleMark::value`; `scale_marks` takes `&LevelBarOptions` (`&options.level_bar()`).
    `MeterOptions::level_bar()` gives the bar options a meter channel is drawn with;
    `MeterBank::level_bar()` returns them. Ballistics (`Ballistics`, `ChannelState`) and the
    LUFS readout stay in the meter layer above the bar.
  - Value controls: `control.live_feed(cx)` -> `control.live_cell(cx)`
    (`LiveCell<Option<f64>>` in parameter units; `None` hides the marker);
    `feed.set(v); feed.publish(cx)` -> `cell.set(v)`; `feed.travel()` ->
    `control.live_travel()`. `set_live` is unchanged.
  - XY pads: `pad.live_feed(cx)` -> `pad.live_cell(cx)` (`LiveCell<Option<[f64; 2]>>` in value
    units); `feed.set(Some((x, y)))` -> `cell.set(Some([x, y]))`; `feed.travel()` /
    `feed.trail()` / `feed.clear_trail()` -> `pad.live_travel(cx)` / `pad.live_trail(cx)` /
    `pad.clear_live_trail(cx)` (the trail is the positions painted, one per frame).
  - Step grid (`guiraffe_app_widgets`): `grid.playhead()` returns `LiveCell<Option<usize>>`;
    `feed.set(c); feed.publish(cx)` -> `grid.read(cx).playhead().set(c)` (keep the cell).
  - Signals: `SampleBuffer` -> one `LiveRing<f32>` per channel. `SampleBuffer::new(ch, cap)` ->
    `LiveRing::new(cap, cx)` per channel; `push_interleaved(block)` -> `push_slice(lane)` on
    each channel's ring (de-interleave); `replace(bins)` -> `ring.replace(&bins)`; `clear()` ->
    `ring.clear()`; `len()` / `capacity()` / `version()` -> `len()` / `capacity()` /
    `written()`; `copy_latest(ch, out)` -> `ring.latest_into(n, &mut vec)`; `watch(&view, cx)`
    -> `ring.watch(view.entity_id(), cx)`; `publish(cx)` -> nothing. `Scope::new(&buffer, ..)` ->
    `Scope::new(&[left, right], ..)` (`Scope::buffer` -> `Scope::channels`);
    `Spectrum::new(&bins_ring, ..)` (`Spectrum::buffer` -> `Spectrum::bins`);
    `Wavetable::new(&table_ring, ..)` (`Wavetable::buffer` -> `Wavetable::table`);
    `ScopeLayer::new(&[ring], ..)`, `SpectrumLayer::new(&ring, ..)`; `ScopeColumns::update`,
    `SpectrumState::advance` and `WavetableColumns::update` take rings (pure `update_with` /
    `advance_with` take any source). `guiraffe_timeline::signal` is private now.

- **TracksView moves multi-clip selections across tracks as one edit (a same-row move keeps clip ids; every move clamps at time 0 or the minimum time, keeping offsets); `TransferClip` is now
  `TransferClips`.** Pressing a clip of a multi-selection (with `set_cross_track_drag` on)
  keeps the selection and drags all of it, each clip keeping its row offset and timing; one
  dashed ghost per clip, painted in one pass. The drop is atomic (refused whole if any clip
  leaves the rows, overlaps, is locked or is refused by the drop filter, which is asked per
  clip), one action, one event and one undo step. New: `TracksModel::plan_transfer`,
  `tracks_model::{TransferTarget, ClipTransfer}`, `TransferPreview`,
  `TracksView::drag_across`. Migrate:
  - `TracksAction::TransferClip { clip, track, start, copy }` ->
    `TracksAction::TransferClips { clips: [clip].into(), rows, dt, copy }`, where `rows` is the
    target row minus the clip's row (display positions) and `dt = start - clip.start`.
  - Erased `transfer_clip` `{track, clip, toTrack, start, copy}` -> `transfer_clips`
    `{clips: [{track, clip}], rows, dt, copy}` (`action_names::TRANSFER_CLIP` ->
    `TRANSFER_CLIPS`).
  - `TracksChange::ClipTransferred { from, to, copy, span }` ->
    `TracksChange::ClipsTransferred { clips: Arc<[ClipTransfer]>, copy }` (each
    `ClipTransfer { from, to, span }`); bus outcome kind `clipTransferred` ->
    `clipsTransferred` with a `clips` list.
  - `TracksEvent::ClipTransferred { from, to, copy, source }` ->
    `TracksEvent::ClipsTransferred { clips, copy, source }`: apply every clip as one undo group.
  - `transfer_preview() -> Option<(TrackId, f64, bool)>` ->
    `Option<TransferPreview { targets: &[TransferTarget], copy }>`; for one clip read
    `targets[0].track` and `targets[0].span.start`.
  - `DropFilter` and `GhostStyle` keep their `ClipDrop` signature but now run once per dragged
    clip; `refused_drop()` reports the grabbed clip's drop.
- **Axes moved to `guiraffe_geometry::axis` (#245); `guiraffe_timeline` re-exports none of
  them.** Migration: `guiraffe_timeline::{Axis, TimeFormat, ValueRange}`,
  `guiraffe_timeline::axis::{label, snap, civil_from_days}`,
  `guiraffe_timeline::value_axis::{ValueAxis, LinearAxis, LogAxis, TaperAxis, AxisMap,
  compact_label, window}` and `guiraffe_timeline::spectrum::{LogFrequency, FrequencyTicks,
  frequency_ticks}` are now imported from `guiraffe_geometry::axis` (add the
  `guiraffe-geometry` dependency). `guiraffe_charts::TimeFormat` is gone too: import it from
  `guiraffe_geometry::axis`. `value_axis::MappedValueLabels` is now
  `guiraffe_timeline::plot::MappedValueLabels`. `Axis::major_ticks(min_px, format) -> Vec` is
  now `major_ticks_into(min_px, format, &mut out)`, `Axis::ticks(step)` is
  `ticks_into(step, &mut out)`, and `value_axis::ticks(&range, min_px)` is
  `value_ticks_into(&range, min_px, &mut out)` (buffers are cleared first; reuse them).
- **Hit testing (#239).** `plot::pick_handle` and `plot::HANDLE_GRAB` are removed: use
  `guiraffe_geometry::spatial::pick_nearest(targets, at, GRAB_HANDLE)` (targets are
  `(key, Point)`, f32 pixels; it returns your key, not an index). `curve_view::KEY_GRAB` and
  `dope_sheet::KEY_GRAB` are removed: use `GRAB_HANDLE`. Code that rebuilt the dope sheet's hit
  test from `NAME_W`, `RULER_H` and `ROW_H` should call `DopeSheet`'s
  `HitTest::hit(local, cx)` (`DopeSheet::body_origin()` gives the key area's offset). Linear
  "item under the pointer" and box-select scans become `IntervalIndex::at`/`topmost_at`/
  `edge_near` and `overlapping`.
- **`tracks_model::RowLayout` is removed; `TracksView::layout()` returns
  `guiraffe_geometry::extent::Extents` (#242).** Positions are `f64`. Migrate: `top(i)` ->
  `start(i)` (f64), `height(i)` -> `size(i)`, `total()` -> `total()` (f64), `row_at(y)` ->
  `index_at(f64::from(y))`, `rows_in(top, bottom)` -> `range_in(top, bottom - top, 0)`,
  `bottom_edge_at(y, grab)` -> `edge_at(y, grab)`, `RowLayout::new` -> `Extents::new`.
- **`ClipContentHandler` takes gesture steps (#238).** TracksView no longer turns its
  gesture back into GPUI mouse events. The trait is now
  `fn step(&self, at: &ClipPointer, step: &GestureStep<()>, window, cx) -> bool` (offered each
  left or right `Press` over a clip; after a consumed left press it gets every later step,
  `Begin`/`Update`/`End`/`Click`, and now `Cancel` on Escape or a lost release) plus
  `fn hover(&self, at: &ClipPointer, modifiers: Modifiers, window, cx) -> bool` (moves with no
  button down; default `false`). Positions in the step are clip-local, the same as
  `ClipPointer::local`; modifiers are `guiraffe_geometry::Modifiers`. Migration: rename
  `mouse_down` to `step` and match `GestureStep::Press(p)` (`p.button`, `p.click_count`,
  `p.position`, which is clip-local where `event.position` was in window space: compare with
  `at.local`, or `at.bounds.origin + p.position` for a window point); move `mouse_move` bodies to
  the `Begin`/`Update` arms (a drag) or to `hover` (no button); move `mouse_up` bodies to the
  `End`/`Click` arms. An uncaptured release is no longer offered.
- SortableBoard and the managed dock start a pointer move after the gesture block's 4 px
  (Euclidean) instead of 5 px on either axis; split and dock-edge resizes start after 4 px too.
- **Selection and snapping use the shared blocks (#246, #247).** Migration:
  - `CurveSnap`, `CurveSnapGrid` and `SnapBypass` are gone. `CurveView::set_snap(Snap2, cx)`
    takes a time and a value `Snap`: `set_snap_grid(Some(t), Some(v), cx)` becomes
    `set_snap(Snap2 { x: Snap::every(t), y: Snap::every(v) }, cx)`; a missing step is
    `Snap::OFF`. `CurveSnap::Custom` has no replacement: use a musical grid with
    `set_meter`, or `set_snap_targets`. `set_snap_bypass(SnapBypass::X)` becomes the axis's
    `bypass: Some(Modifier::X)` (`Never` is `None`); `set_bypassing(bool)` becomes
    `set_held_modifiers(Modifiers)`.
  - `TracksView::set_snap(Option<f64>)` becomes `set_snap(Snap)`: `Some(g)` is
    `Snap::every(g)`, `None` is `Snap::OFF` (musical time still snaps to ticks). A meter-aware
    grid: `Snap::grid(Grid::Note { division: 16, feel: Feel::Straight })` plus `set_meter`.
    `set_snap_bypass`/`snap_bypass` are gone: set `Snap::bypass`.
  - `WaveformSnap` is gone: `WaveformView::set_snap(Snap, cx)` (default `WAVEFORM_SNAP`:
    magnetic, markers and host targets, 6 px). `enabled: false` is `Snap::OFF`; `grid:
    Some(n)` is `grid: Some(Grid::Every(n))`; `targets` go to `set_snap_targets`;
    `threshold_px` is `radius_px`; `markers: false` is `targets: false`. Shift now bypasses.
    `snap_frame(frame, axis, &Snap, &SnapTargets, &held)` returns a `Snapped` (targets from
    `WaveformMarkers::snap_targets_into`); `WaveformMarkers::snap_drag(id, snapped, frames)`
    rounds and constrains it.
  - `timeline::axis::snap` is gone: use `Snap { mode: SnapMode::Magnetic, .. }.snap(..)`.
  - DopeSheet: `GestureModifier` and the sheet's `SelectMode` are gone. `DopeModifiers {
    toggle_select, extend_select, .. }` becomes `DopeModifiers { select: SelectModifiers {
    toggle, range, add }, .. }`; `duplicate_drag`, `value_drag` and `bend_drag` are
    `Option<Modifier>` (`GestureModifier::Off` is `None`, `Command` is
    `Some(Modifier::Command)`). `press_with` takes `guiraffe_geometry::select::SelectMode`
    (`Extend` is `Range`). Toggle and range held together now add the range (`RangeAdd`)
    instead of toggling.
  - TracksView: a click with toggle and range held adds the range instead of toggling; the
    modifiers come from `set_select_modifiers`.
  - DataGrid: `DataGrid::select(pos, shift, ctrl, cx)` becomes `select(pos, SelectMode, cx)`
    (`false, false` is `Replace`, `true, false` `Range`, `false, true` `Toggle`, `true,
    true` `RangeAdd`); `selection::Selection::click` likewise.
  - dnd: `sortable::Selection` (the drag payload) is `SortDrag`; `Sortable::selection` is
    `Sortable::drag`. The board selects with Cmd/Ctrl (toggle) and Shift (range in board
    order) instead of Shift-toggle.

- gpui-fast (#244): a view placed as a `Decorate` overlay (laid out as the root of its own layout
  tree in its host's prepaint) is now rebuilt on its own when notified, instead of rendering the
  host view. `Window::parent_layout_key` returns the prepaint-scope key at the root of a tree, and
  `splice_layout` accepts a dirty view under a separate layout root that re-lays out unchanged. No
  API change; overlays such as a playhead over a cached piano roll now cost only their own paint.
- **Availability changes no longer bump `RegistryState::revision`.** `Commands::set_enabled`
  and the new `set_disabled_reason` emit `RegistryEvent::AvailabilityChanged(id)` and notify,
  but listings keyed on `revision` stay valid. Migration: code that watched `revision` to
  repaint a command's enabled state should subscribe to `RegistryEvent` (or just re-render on
  the notification and read `CommandAvailability::of(command, contexts)`).

- **App-specific widgets moved out (#249).** `Wavetable` (from `guiraffe-timeline`),
  `StepGrid` with its `step_grid`/`step_model` modules (from `guiraffe-components`) and
  `cables` (`CableLayer`, `Cable`, `Cables`, `CableAnchorExt`, from `guiraffe-flow`) are no
  longer part of GUIraffe. They live in the unpublished `crates/app-widgets` built only on the
  public API, for Passage to vendor (see its README). Migration: copy
  `crates/app-widgets/src` into Passage and change `guiraffe_components::step_grid::X`,
  `guiraffe_components::{StepGrid, StepRow, …}`, `guiraffe_timeline::{Wavetable, …}` /
  `guiraffe_timeline::wavetable::X` and `guiraffe_flow::cables::X` to the vendored module.
  Their showcase entries are gone.
- `Layers` (#241) is built on `Decorate`: the content is the box `Layers` is styled as, and the
  underlay and overlay are its decorations laid out at its bounds (before, a relative box held
  three absolute layer boxes). Behaviour and API are unchanged. `layer_view` now returns a
  `Region` (it is `region(&v).absolute().inset_0().size_full()`), not an opaque
  `impl IntoElement`. `MeterBank::cells` uses `Fused` inside.
- `MeterBank` meters are addressed by key (#241), so a bank resizes in place. Migration:
  `feed(i)`, `cell_bounds(i)`, `channel_states(i)`, `clipped(i)`, `lufs_readout(i)`,
  `reset_clip(Some(i))` and `MeterCells::cell(i)` take a `MeterKey` (`u64`) instead of a
  `usize` index; `MeterBank::new(n, ..)` keys its meters `0..n`, so existing calls only need
  `as MeterKey` where they pass a `usize` variable. New: `MeterBank::keyed(keys, options, cx)`,
  `set_cells(keys, cx)` (adds and removes meters by key; survivors keep feeds, readouts,
  ballistics, peak hold and clip latch) and `keys()`. The `reset_clip` bus action's payload and
  the snapshot's `selected` are keys. `Fused` cells are keyed the same way (`FusedKey`,
  `Fused::keyed`, `set_keys`, `index_of`, `key`); `Fused::set_len` is gone.
- **App-specific widgets moved out (#249).** `Wavetable` (from `guiraffe-timeline`),
  `StepGrid` with its `step_grid`/`step_model` modules (from `guiraffe-components`) and
  `cables` (`CableLayer`, `Cable`, `Cables`, `CableAnchorExt`, from `guiraffe-flow`) are no
  longer part of GUIraffe. They live in the unpublished `crates/app-widgets` built only on the
  public API, for Passage to vendor (see its README). Migration: copy
  `crates/app-widgets/src` into Passage and change `guiraffe_components::step_grid::X`,
  `guiraffe_components::{StepGrid, StepRow, …}`, `guiraffe_timeline::{Wavetable, …}` /
  `guiraffe_timeline::wavetable::X` and `guiraffe_flow::cables::X` to the vendored module.
  Their showcase entries are gone.
- Gesture types moved (#238): `components::canvas::gesture::*` and the `canvas::{Click,
  DRAG_THRESHOLD, Drag, Gesture, GestureStep, Hover, HoverChange}` re-exports are now
  `components::gesture::*` (also at the crate root, except `Hover`/`HoverChange`). `Drag`,
  `Click` and `GestureStep` carry `guiraffe_geometry::Modifiers` instead of GPUI's (same field
  names). `Gesture::press` returns `GestureStep::Press` instead of `None`: add an arm (or
  `_ => {}`) to exhaustive matches.
- `CanvasState::set_item_navigation(bool)` takes an `ItemNavigation` (#250):
  `true` becomes `ItemNavigation::Arrows` (the default); for `false`, handle the keys in
  `on_item_key`. The canvas is now a tab stop.
- `controls::value_press` and `controls::is_fine` take `&guiraffe_core::Modifiers`: pass
  `&e.modifiers.to_modifiers()` (`use guiraffe_core::ModifiersExt`).
- `timeline::SnapBypass::held` takes `&guiraffe_core::Modifiers`: pass
  `&e.modifiers.to_modifiers()`.
- Escape now cancels an XyPad or value-control drag (the preview is dropped, nothing commits),
  and a CurveView drag ends where it is. WaveformView decides seek versus selection by the
  gesture block's 3 px threshold in any direction (was horizontal distance only), and a
  TracksView drag whose release happens outside the window is cancelled instead of committed.
- Bus registrations belong to their owning entity: registering a path another control
  holds takes it over (the newest control wins), and the old owner's release no longer
  removes the new occupant, so a card rebuilt with controls at the same paths just works.
  Debug builds still reject a duplicate, now when the displaced owner is still alive after
  the window's next frame (or, without a window, at the end of the update) instead of at
  once. `ActionBus::release(&entity, cx)` ends every registration and reservation an
  entity holds, in every window, including derived ones; `ActionBus::register_child` and
  `reserve_child` register a control that lives as long as a parent; `XyPadControl`'s
  axes use them. `XyPadBuilder::derived_axes(false)` registers the pad without its
  `<path>/x` and `<path>/y` axis controls. Migration (Passage): delete the code that frees
  bus paths before a rebuild (`LiveBridges` and its `Release` in
  `ui/controls/knob.rs`, the `unregister` before `make` in `bridged`, `LivePads` and
  `free` in `ui/controls/xy_pad.rs`), and give the pad its bus path back (add
  `.derived_axes(false)` to bind it as a whole).
- Orientation (#248), migration:
  - `OverflowToolbar` and `ToolbarItem` are gone: use `Strip::new(id).overflow(true)` with
    `StripItem` (same `label`/`icon`/`disabled`/`control`/`on_activate`; add `.focus(handle)` for
    arrow keys). A strip without `.overflow(true)` lays out every item.
  - `guiraffe_layout::DividerOrientation` and `SplitterAxis` are replaced by
    `guiraffe_layout::Orientation` (= `guiraffe_core::Orientation`, same variant names), and
    `Splitter::axis(..)` is `Splitter::orientation(..)`.
  - `guiraffe_components::Orientation` is now `guiraffe_core::Orientation` (re-exported, same
    variants); its `Default` is `Horizontal` (meters still default to vertical in
    `MeterOptions`).
- One meter component (#234): `Meter` is removed, with no alias; a single meter is a
  `MeterBank` of one. `Meter::new(options, cx)` becomes `MeterBank::new(1, options, cx)`,
  `meter.read(cx).feed()` becomes `meter.read(cx).feed(0)` (an `Option`),
  `channel_states(cx)` becomes `channel_states(0)` (an `Option`), `clipped(cx)` becomes
  `clipped(0)`, `reset_clip(cx)` becomes `reset_clip(None, cx)`, and `Meter::register`
  becomes `MeterBank::register` (bus kind `meter-bank`, which now also takes `activate`).
  `MeterBank::feed(i, cx)` loses its `cx`: `feed(i)`. The tick scale and the LUFS readout
  are options on any bank: `MeterOptions::scale` (`with_scale(ScaleSide::End)` draws the
  ticks where `Meter` drew them; a bank draws no scale by default, so a `Meter` with ticks
  needs it) and `MeterOptions::lufs` (one readout per meter; `MeterBank::lufs_readout(i)`
  for placed cells). New: `MeterBank::options`, `MeterBank::channel_states`,
  `MeterBank::bars_bounds`. The clip latch resets on a click in the clip area (the top
  12 px), not anywhere on the bars. A bank of one costs fewer allocations per fed frame
  than `Meter` did (one view instead of a view nested in a view). See `docs/guides/meter-bank-migration.md`.

- **One `ValueControl` replaces `KnobControl`, `NumberFieldControl` and `SliderControl`**
  (#231), styled by `ValueStyle`: public fields `look` (`ValueLook::{Knob, Slider, Field}`),
  `orientation`, `length`, `drag` (`ValueDrag::{Relative, Absolute}`), `show_mod_arcs`,
  `compact`, `size`, and `const` presets `KNOB` (the default), `SLIDER`, `FADER` and
  `NUMBER_FIELD`. One event, `ValueEvent` (`Changed(f64, Source)`, `ModDepth`, `ModDepthEnd`,
  `ModContext`), one action type `ValueAction`, and modulation (range, per-route arcs, the
  `LiveFeed` marker) in every look. The #223 gestures (Shift or Alt fine drag, Control-click
  and double-click reset to `.reset_value(v)`) work in every look; a field's double-click
  stays typed entry. The slider no longer wraps the kit `SliderState`: it paints its own track
  and, like the knob, previews a drag and commits it once on release (`preview()`, `shown()`).
  No aliases remain. Migration ([guide](docs/guides/value-control-migration.md)):
  `KnobControl::new()` → `ValueControl::new()`; `.diameter(px)` / `.compact(b)` →
  `.style(ValueStyle { length: Some(px), compact: b, ..ValueStyle::KNOB })`;
  `NumberFieldControl::new()` → `ValueControl::new().style(ValueStyle::NUMBER_FIELD)`,
  `.size(s)` → `ValueStyle { size: s, .. }`, `.default_value(v)` → `.reset_value(v)` (reset is
  now Control-click; Alt-drag is fine); `SliderControl::new()` →
  `ValueControl::new().style(ValueStyle::SLIDER)`, `.vertical()` → `ValueStyle::FADER`,
  `.length(px)` → `ValueStyle { length: Some(px), .. }`, `.step(s)` →
  `.mapping(ValueMap::new(min, max).step(s))`, `value_f64()` → `value()`, `state()` removed;
  `ParamEvent` and `SliderControlEvent` → `ValueEvent` (the slider's value is `f64`, so
  `ui!`-bound slider fields become `f64`); `ParamAction`/`SliderAction` → `ValueAction`;
  `KnobLiveFeed` → `LiveFeed`. Bus kinds stay `knob`, `slider` and `number-field`.
- **One backend: GUIraffe always uses its own GPUI (gpui-fast).** The `gpui-fast` feature is
  removed from every crate, and the workspace's `gpui-kit` dependency enables gpui-kit's
  `gpui-fast` feature itself. Upstream GPUI is no longer supported or tested: the gate and CI run
  one test pass, and screenshot goldens live directly in `tests/snapshots/` (no `upstream/` or
  `gpui-fast/` directory; `SnapshotConfig::new` no longer adds one). Apps drop `gpui-fast` from
  the features of their GUIraffe dependencies (a GUIraffe crate no longer has that feature).
- One `Spotlight` element for every Spotlight presentation (#233): it takes a
  `SpotlightPresentation` (`Overlay`, `Inline`, the default, or `Anchored`) through
  `.presentation(..)` or the presets `Spotlight::inline`, `Spotlight::anchored` and
  `Spotlight::overlay`. `SpotlightPopover` is removed, with no alias:
  `SpotlightPopover::new(&state)` becomes `Spotlight::anchored(&state)`.
  `Spotlight::new(&state)` is unchanged (inline). `SpotlightState::open`, `open_at` and
  `close_anchored` are unchanged. See
  [docs/guides/spotlight-presentation.md](docs/guides/spotlight-presentation.md).
- `Stepper` and the components `Timeline` are replaced by `ProgressRail` (#230); see
  [the migration guide](docs/guides/progress-rail-migration.md). `Stepper::new(steps)` becomes
  `ProgressRail::new(ProgressRailStyle::STEPPER, items)`, `Timeline::new(items)` becomes
  `ProgressRail::new(ProgressRailStyle::TIMELINE, items)`; `Step`/`TimelineItem` become
  `RailItem` (`Step::icon` is `RailItem::bullet`); `on_step_click` becomes `on_item_click`;
  `Stepper::focusable`, `Timeline::bullet_size` and `line_width` become style fields
  (`update_style`); `StepState`/`ItemState` become `RailState`, `step_state` becomes
  `rail_state`, `connector_complete(i, a)` takes `includes_active` (`false` for the old
  stepper, `true` for the old `line_reached`). Test selectors `gr-step:{i}` and
  `gr-step-bubble:{i}` are `gr-rail-item:{i}` and `gr-rail-bullet:{i}`.

- `DopeModifiers::add_select` is replaced by `toggle_select` (Ctrl or Cmd by default) and
  `extend_select` (Shift by default) (#215): `add_select: GestureModifier::Command` becomes
  `toggle_select: GestureModifier::Command` (now the default, so the override can go). A
  Shift-click in `TracksView` and `DopeSheet` now extends a range instead of toggling.
  `DopeSheet::press_with(row, x, add: bool, cx)` takes a `SelectMode` (`Replace`, `Toggle`,
  `Extend`): `false` becomes `SelectMode::Replace`, `true` becomes `SelectMode::Toggle`.

- `overflow_*_scrollbar` areas deliver wheel events to descendants first (#206): an inner
  `on_scroll` that calls `stop_propagation` keeps the event, as inside `overflow_y_scroll`, and
  the wrapped element keeps its own id (it was re-ided to `(id, "content")`), so test lookups by
  that id resolve. No call changes; a handler inside such an area that stops propagation now
  stops the area scrolling for that event.
- Desktop notification cards use the shared `guiraffe_core::Severity` (#212, #232):
  `guiraffe_windows::notify::NotificationKind` is removed. Migrate
  `WindowNotification::kind(NotificationKind::X)` to `.severity(Severity::X)` and the field
  `kind` to `severity`; the variants are unchanged, and `WindowNotification` still defaults
  to `Info`.
- `CheckboxControl`, `SwitchControl`, `ToggleChipControl` and the latched `ButtonControl`
  (`ButtonBuilder::toggled`) are replaced by one `ToggleControl` (#228); there are no
  deprecated aliases. `ButtonControl` is a plain push button: `toggled`, `set_toggled`,
  `ButtonAction::Toggle` and its `ToggleEvent` are gone. Old to new:
  `CheckboxControl::new()` → `ToggleControl::new(ToggleStyle::CHECKBOX)`,
  `SwitchControl::new()` → `ToggleControl::new(ToggleStyle::SWITCH)`,
  `ToggleChipControl::new().variant(v)` → `ToggleControl::new(ToggleStyle { on_variant: v,
  ..ToggleStyle::CHIP })`, `ButtonControl::new().variant(v).small().toggled(on)` →
  `ToggleControl::new(ToggleStyle { on_variant: v, size: Some(ControlSize::Small),
  ..ToggleStyle::LATCHED }).checked(on)`, `set_toggled(on)` → `set_checked(on)`,
  `toggled()` → `checked()`. Every call: [docs/guides/toggle-control-migration.md](docs/guides/toggle-control-migration.md).
- `Accordion` and `ExpandingList` are replaced by `Disclosure` (#229); there are no deprecated
  aliases. `AccordionOptions` → `DisclosureStyle`, `AccordionVariant` → `DisclosureVariant`,
  `AccordionChange` and `ExpandingListChange` → `DisclosureChange`, `set_options` →
  `set_style`, `ExpandingList::set_focusable` → `update_style`. Every old call and its
  replacement: [docs/guides/disclosure-migration.md](docs/guides/disclosure-migration.md).

- `Tabs`, `TabsControl` and the index-based `SegmentedControl` API are replaced by the one
  `SegmentedControl` (#235); there are no deprecated aliases. `ChipGroup` is multi-select
  only (`ChipGroup::new(labels, cx)`); single-select chips are the `CHIPS` preset. Every old
  call and its replacement: [docs/guides/segmented-control-migration.md](docs/guides/segmented-control-migration.md).

- `MeterBank` cell element ids are scoped per bank (#203): cells with the same index from two
  banks can share a parent without ids of its own.

- Action bus ids (#204): `protocol::MAX_BUS_ID` (2^53 - 1) and `protocol::bus_id` are the one
  id limit for every bus-registered control (tracks, dope sheet, flow, canvas, tabs, step
  grid); 2^53 itself is now refused, since 2^53 + 1 encodes to it. When a control rejects an
  action it encoded from a pointer or keyboard gesture, the bus prints the control kind, the
  action and the invalid field to stderr, once per kind and field.

- `GuiraffeTheme` has a `selected` field. A `GuiraffeTheme` literal without
  `..Default::default()` must set it (`None` keeps the previous look).

- `EventRecord` has a `source` field. Code that builds an `EventRecord` must set it.
- Flow draws its overview when more than 256 visible cards would be shorter than
  `FlowOptions::overview_card_height` (new, 16 px by default; `0.` keeps cards). A fitted
  1,024-node graph uses 12 MiB instead of 96 MiB. A `FlowOptions` literal without `..Default::default()`
  must set the new field.

## 0.2.0 (unreleased)

### Added

- Sheet, Calendar, multi-track event timeline, and date and time pickers.
- A redesigned Spotlight, system notifications, notification windows and a system tray.
- The `ui!` and `#[component]` macros, and opt-in layout animation.
- DataUi coverage for the built-in widgets, with a generated catalogue and schema.
- CodeViewer annotations: squiggles, gutter lanes, blame, inlays, code lens, review bubbles.
- PropertyGrid editing options, resizable columns, search and typed editors.
- `scripts/leak-check.py`, a short Valgrind leak check over every soak scenario.

### Changed

- Extensive time, memory and allocation work across the components. Budgets still open are in
  [known issues](KNOWN_ISSUES.md).
- Flow's public model now uses `Name` and `Handles`.
- `Decorations` style keys stay valid until `release_unused_styles` is called.
- `TreeView::forget_removed` and other removal APIs release state for deleted data.
- Kanban columns, rather than cards, are the drop zones.
- Apps must copy the vendored `[patch.crates-io]` table. `guiraffe new` does this.

## 0.1.0 (unreleased)

The first version: theming, layout, components, inputs, overlays, windows, state, routing,
motion, data grid, charts, timeline editors, flow, code, Markdown, Mermaid, chat, devtools, DataUi
and the CLI.

## Catalogue versions

Catalogue 1.0.0 snapshot `3b5ae0c8b27d9e56` introduces descriptors and a schema for the built-in DataUi vocabulary.
Catalogue 1.1.0 snapshot `135f06ec7e53a9cb` adds invalid text-input and select states.
Catalogue 1.2.0 snapshot `9cfca66b723596b0` adds crate-owned views and controls, plus more properties and events on existing components (including the Spotlight command bar, picker, input-wrapper and event-timeline kinds, and PropertyGrid editing options).
Catalogue 1.3.0 snapshot `f02fd1904da6e29f` adds the `sheet` kind, PropertyGrid and Stack `animate-layout`, and ActionIcon `toggled` and `tooltip`.
Catalogue 1.4.0 snapshot `22c2039e50e7f7bf` adds the toast `severity` property.
Catalogue 1.4.0 snapshot `76541662a452565a` adds the DopeSheet `right-click-cycles-interp` property.
Catalogue 1.4.0 snapshot `0edb361650440556` adds musical timing to tracks, dope sheets and curve editors.
Catalogue 1.4.0 snapshot `32f852d2b157035f` adds the `calendar` kind.
Catalogue 1.4.0 snapshot `122b9294916716ca` adds the Splitter `fixed-pane` property.
Catalogue 1.4.0 snapshot `236170235e3e979e` adds the Splitter `pane-min-sizes` and `pane-max-sizes` properties.
Catalogue 1.4.0 snapshot `bcbe38d18d3993d0` adds the `command-ribbon` kind.
Catalogue 1.4.0 snapshot `efb3096902ebc504` combines the DopeSheet `right-click-cycles-interp` property with musical timing.
Catalogue 1.4.0 snapshot `762e8e6453dbd752` adds `tracks-view` track `id` and `height` fields and the `header` prop.
Catalogue 1.4.0 snapshot `b411d15c62b969b8` adds `trackId` (the track key) to the `tracks-view` clip-change payload.
Catalogue 1.4.0 snapshot `3a0a8d98c2582322` adds the `ease-in`, `ease-out` and `ease-in-out` interpolations to curve and dope sheet keys.
Catalogue 1.4.0 snapshot `e4825f32bd6d242f` adds the `tabs` kind and the `preset` property on `segmented-control` (one SegmentedControl, #235).
Catalogue 1.4.0 snapshot `47c157efb68ef5f2` adds the token-backed `rotate` property (`ccw` or `cw`) and its binding to `text` (#262).
Catalogue 1.4.0 snapshot `590756710225ba2b` adds optional `stroke_width` to Flow graph edges (#271).
Catalogue 1.4.0 snapshot `09871ccab6cbafcf` adds `highlight-query` to `tree-list` and `value-labels` to `bar-curve` (#292, #294).
Catalogue 1.4.0 snapshot `ac81b633259fa751` adds the `picker` `exclude-weekdays` property and removes the `date-picker` and `time-field` kinds, which `picker` replaces.
Catalogue 1.4.0 snapshot `4ba7cfc589ae6dcf` replaces the `button` descriptor with the one Button's properties and removes `resizable` from `drawer`, which never had an effect.
