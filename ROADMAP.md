# Roadmap

Work is tracked in [GitHub issues](https://github.com/hivemind-ai-core/guiraffe/issues), sequenced
into [milestones](https://github.com/hivemind-ai-core/guiraffe/milestones). Each milestone is about
a day of work followed by a night of benchmarking on a quiet machine. Passage, the DAW built on
GUIraffe, comes first; GPU surfaces and compositing wait until the project that needs them is active.
Unsequenced work carries the `backlog` label. The sections below give the reasoning; the issues
are the source of truth.

| Milestone | Theme |
|---|---|
| 0.3 | Finish 0.3: trim per-frame buffers, the quiet benchmark night, golden tool in real use, release |
| 0.3.1 | Passage controls: Knob and NumberField, StepGrid, Tabs, overflow menus, Canvas |
| 0.3.2 | Passage timeline and port: time ruler, scope and spectrum, clip interaction, frame stats |
| 0.3.3 | Freeze the `ui!` binding syntax |
| 0.4 | Our own GPUI fork, tracking gpui-fast |
| 0.4.1 | Umbrella crate and publishing on the fork |
| 0.4.2 | Passage frame cost on the fork: plain-notify and multi-view patching, flow canvas windows, rounded clips, meter repaint, TracksView at scale |
| 0.5 | Real-time rendering for Passage: paint-only sinks, boundaries, several changed views |
| 0.5.1 | Performance budgets |
| 0.6 | Allocation-free rendering |
| 0.7 | Compiled `ui!` bindings |
| 0.7.1 | Compiled `ui!` lists and scheduling |
| 0.8 | Hardening, part 1: no panics in library code, contained host-callback panics, property and model tests for stores and the bus, nightly hardening CI |
| 0.8.1 | Hardening, part 2: component model tests, fuzzing every untrusted input, extreme-size stress, long soaks, fault injection |
| 0.9 | GPU surfaces and compositing |
| 0.10 | Text |
| 0.11 | Accessibility |
| 0.12 | Platforms |

## Passage performance stock take (2026-11-28)

Where GUIraffe costs Passage frame time, re-renders and memory, ranked by benefit per effort.
Passage records no GUI frame metrics yet, so the gains are estimates from the nightly runs.

1. **Measure Passage's frames** (#5, 0.3.2) and add a Passage-shaped playback benchmark to the
   nightly (#189, 0.3.2): fed meters, a moving playhead, a cable layer, rounded scopes.
2. **Root re-render at 25 Hz.** Passage's 40 ms ticker notifies its root view every tick
   (`passage-gui/src/main.rs:433-452`), although playhead and meters already update through
   stores and feeds. Passage-side fix; GUIraffe adds a debug warning and a convention (#188, 0.3.2).
3. **Several changed views per frame** (#1) and **plain `cx.notify` patching** (#155): Passage's
   frames change many views at once and it has about 60 plain notify sites, so it rarely gets the
   retained patch. 0.4.2, on the fork.
4. **Meters:** 34 separate fed `Meter`s at 16 tracks cost about 2,000 allocations per tick.
   `MeterBank` now (Passage side); paint-only repaint later (#3, #141). 0.4.2.
5. **Flow canvas windows are never patched** and every cable redraws each frame while the chain is
   open (#153, flow p50 2.6 ms in the soak). 0.4.2.
6. **Rounded overflow clips** rebuild the scene (#43): Passage's scope and spectrum panels. 0.4.2.
7. **ScopeLayer** fed from a shared buffer instead of a plot rebuilt per frame (#26, 0.3.2).
8. Later: `uniform_list` row patching (#6), single build on fallback (#128), TracksView at
   thousands of clips (#190, 0.4.2), coalesced store writes (#59), soak memory growth (#46, #138),
   drag reflow timers replaced by #173.


Older section numbers below (0.4 "Text, pixels and platforms", 0.5 "Compiled reactivity") predate
this sequencing; their items now live in the milestones above.

## 0.3: One action, every input

**Goal:** any control in a GUIraffe app can be addressed, observed and driven the same way from a
pointer, key, command palette, ribbon, script or agent, in any window, and a change costs work in
proportion to what changed.

0.3 is done when:

1. A real internal tool, with at least two windows, is built on stores and `ui!` and used for its job.
2. Every interactive control in that tool can be bound to a shortcut, Spotlight and the ribbon, and
   driven over MCP, without simulated clicks. Each source produces the same events and state.
3. A label edit among 3,000 live rows does the same work as among 1,000, in at most 0.5 ms of CPU.
   It took 19-46 ms in 0.2 (provisional).
4. A control nobody has bound costs what it did in 0.2.
5. No budget that 0.2 met regresses, and every P0 issue below is closed.

### How 0.3 is run

- Budgets are measured at the end of every phase, at a sweep of sizes as well as at the maximum.
  Level of detail hid 0.2's worst hot spots at the largest size.
- A bench is dry-run end to end before anyone is asked to leave a machine idle.
- A new component or request displaces something of equal size, or waits for 0.4.
- P0 finishes before P1 APIs are frozen. P3 is cut first.

### P0: foundations (first)

| # | Item | Why it comes first |
|---|---|---|
| 1 | Review 0.2's bench, long soak and heap profile; commit a baseline | Nothing can regress visibly without one |
| 2 | Make CI pass from a clean clone, including the size sweep and leak check | Every later gate depends on it |
| 3 | **Replace `im` with `imbl` everywhere**, including vendored gpui-base, then rerun Miri and drop the two `im` advisory exceptions. `im` must not be used | `im` is unmaintained, with no commit in over four years, and has an unsoundness advisory and a Miri finding in `sized-chunks`. `imbl` is its maintained, nearly drop-in successor. One catch: flow-core's bulk loader assumes `im`'s 64-entry nodes, and `imbl` has 16-entry leaves |
| 4 | Fix FlameGraph, Tracks and dope sheet at mid sizes, and Mermaid's 64-node mount | They break the central performance claim |
| 5 | Fix Sheet memory and CodeViewer's load peak; attribute the remaining RSS growth | Known budget failures |
| 6 | Prototype reactive sinks and dirty-path replay on the 3,000-row benchmark | The biggest unknown. **Go/no-go before the binding syntax is frozen** |

### P1: the theme

| # | Item | Notes |
|---|---|---|
| 7 | Control protocol core: ids, snapshots, actions, one bus | [Design](docs/design/control-protocol.md). Includes the inspect and drive ids |
| 8 | Reactive sinks and cheap keyed boundaries | Completes item 6. Includes zero-allocation repaint for DataUi, `ui!`, menus and devtools |
| 9 | Store binding and store-first `ui!` | [Design](docs/design/store-first-ui.md). The builder API stays first-class |
| 10 | Adopt the protocol: simple controls, then rich components | Only as far as the dogfood tool needs before spreading to the rest |
| 11 | Bounded undo history | Count limits exist. Add an optional byte or weight limit, make limits configurable everywhere, drop oldest first |

### P2: what the theme unlocks

| # | Item | Notes |
|---|---|---|
| 12 | Keymap, Spotlight, DataUi, MCP, scripts and replay on the bus. Toast actions too | Replaces simulated clicks. In-app toasts have no action button today, so Undo has to live elsewhere; a toast action is a bus action |
| 13 | Command ribbon | [Design](docs/design/command-ribbon.md). The one new component, and the bus's first real client. Core landed in `guiraffe-commands::ribbon`; open parts in KNOWN_ISSUES |
| 14 | Multi-window docking | Pop out, dock back, restore layout. Control ids survive the move. Spike cross-window drag early |
| 15 | The dogfood tool | Start with item 9, so it shapes the API |

### P3: release quality

| # | Item | Notes |
|---|---|---|
| 16 | `guiraffe` umbrella crate and one supported way to consume the vendored patches | If time allows; otherwise the first 0.4 item |
| 19 | Trim GPUI's per-frame high-water buffers | Accepted 0.2 exception. Falls out of item 8 |

Items 17, 18 and 20 are deferred until after 0.4 (decided on 2026-11-25; see "After 0.4").

### Added for 0.3

The dogfood tool, the go/no-go on reactivity, the size-sweep gate, replacing `im`, working
CI, the umbrella crate, compile-only platform CI and the process rules above.

### Moved to 0.4

| Item | Reason |
|---|---|
| Live drag of panels between windows | Requires upstream typed drag transport. Source inspection found file-URI-only `start_external_drag` on both locked Linux backends. The Wayland pointer grab keeps release on the source surface |
| Tear-off panels, parent/child and modal windows, X11 restore offset | Not needed for docking |
| Devtools time travel | 0.3 ships the action log it needs |
| Agent authoring: fixtures, recipes library, Mocket coverage overlay | The protocol supersedes the urgent part |
| Mermaid render-cache rework, calendar agenda view, DnD source-card ghost | Unrelated to the theme |
| UI/UX backlog: inactive-window presentation, layout-default pilot, workflow showcases | Better done once apps use stores |
| Selection across virtualized Chat history | Needs the text work in 0.4 |
| GPUI Kit visual and accessibility gaps | Report upstream first |
| Calendar-aware Timeline ticks, style helper traits, showcase option matrix | Polish |
| `guiraffe dev` hot relaunch, docs site, input-latency and energy benchmarks | Tooling |

## 0.3.1: What Passage needs

**Goal:** Passage, a DAW built on GUIraffe, can drop its hand-built controls and its own undo
stack. Requested on 2026-11-25 against rev `716d957e`. Starts after 0.3 and comes before
any 0.4 work. Reread the requests in `../daw/docs/guiraffe-requests/` when it starts: the list may have changed. Passage moves to 0.3 when 0.3 ships, so every item is built on the 0.3 design,
not on the 0.2 shapes the requests sketch.

How the 0.3 design changes the requests:

- **The model lives in a store.** Keys, curves, track heights, clip data, the loop range, step
  cells and knob values are store state bound with `ui!` lenses. There are no `&mut self` model
  setters on views and no host-held copies to keep in sync.
- **Every edit is an action.** Insert key, set a segment's interpolation, resize a track, trim a
  clip, toggle a step and set a value are each one domain action on the bus with an erased,
  schema-described form. Pointer, keyboard, shortcut, Spotlight, ribbon, MCP and scripts all go
  through `apply`. Undo comes from the store, so Passage's `NoteEditStack` becomes store history
  over the project revision.
- **Events are bus outcomes.** `KeyInserted`, `TrackResized`, `SelectionChanged` and the rest
  are what interceptors and subscribers observe, not a second channel.
- **The host writes, the view doesn't echo.** Setting the playhead, the view range or the
  tracks is a store write. A write never comes back as a user action, so Passage needs no
  feedback filter. User seeks are `Seek` actions tagged with their source. Because the model is
  diffed in place, nothing is rebuilt and zoom survives.
- **Hot values are sinks.** Meter levels and the playhead are fed through reactive sinks, so a
  frame repaints the meter alone at zero allocation and never rerenders the parent.
- **Formatting and mapping are shared types.** Value formatters and the value-mapping trait
  (linear, log, exp, units) are plain data or traits used by `Knob`, `NumberField`, `Slider` and
  the dope sheet readout. Closures stay out of the model.
- **Every control registers ids and snapshots,** with paged snapshots for grids and sheets, so
  devtools, MCP and tests drive them without simulated clicks.

| # | Item | Notes |
|---|---|---|
| 1 | `DopeSheet` authoring: insert and remove keys, value channels with segment interpolation (Constant, Linear, Bezier, eases), toggle channels, `ChannelCurve::value_at`, expand a row into a `CurveView` lane | The dope sheet and `CurveView` bind the same store slice. Actions: `InsertKey`, `RemoveKeys`, `SetKeyValue`, `SetSegmentInterp`, `BendSegment`, `ToggleSpan`. `value_at` is pure, matches the drawn segment, and is usable off the UI thread. Includes a keyboard-only flow |
| 2 | `TracksView`: per-track height and resizing, a clip painter, a themed selection style, move vs trim, end trim past the content, and a header column that can be hidden or replaced (`HeaderMode`) | Heights and selection are store state. Actions: `ResizeTrack`, `MoveClip`, `TrimClip`, `Select`. Row layout becomes a prefix sum; hit testing uses binary search. The clip painter only paints, from a snapshot of the clip. 60 fps with 64 tracks × 200 clips |
| 3 | Playhead, follow mode and view range as store state; in-place track updates | Replaces `set_playhead`/`set_view`/`update_tracks`: the host writes the store, and the view diffs |
| 4 | `Meter`: peak, RMS, peak hold, clip latch, dB zones from theme tokens, gain reduction, stereo, LUFS slot | Level is a sink. Clip reset is an action. Zero allocation per frame |
| 5 | `Knob` and a `NumberField` with units, scrub, typed entry and log mapping | One value-mapping trait shared with `Slider`. Standard `SetValue`/`Increment`/`Decrement` actions, so every parameter is bindable to shortcuts and the ribbon |
| 6 | `StepGrid`: fixed cells, row headers, column grouping, per-cell value styles, paint and erase by drag, keyboard, per-row length | Cells are store state; a drag-paint is one action, so one undo step. State never changes layout. Painted in one pass |
| 7 | Time ruler with a loop range, locators and `TimeFormat::Musical` | The loop range and locators are store state with `SetRange`/`MoveLocator` actions. Shared by the piano roll and the arrangement |
| 8 | `ScopeLayer` and `SpectrumLayer` presets for `PlotSurface` | Sample buffers come in through sinks. Min/max per pixel column; log-frequency and dB axes |
| 9 | `Canvas` helper: local coordinates, hover, drag gestures, cursor, virtual accessible items | Virtual items register control ids and snapshots, so custom editors are drivable and accessible |
| 10 | GUIraffe `Tabs`: themed, keyboard-navigable, optional icons, badges and closable tabs | Replaces Kit's `TabBar` in Passage's editor pane. Tab switching is a `Select` action on the bus |

Requests: `../daw/docs/guiraffe-requests/`. Items 2 and 3 change `TracksView`, which the 0.3
performance work also touches, so they start after it merges. If a 0.3 API turns out unable to
express one of these items, fix the API before 0.3 freezes rather than working around it in
0.3.1.

New `TracksView` features found while porting Passage (#29), not yet sequenced:

- **Drag a clip onto another track.** The view moves clips in time only. Passage's arrangement
  (`passage-gui/src/clip_timeline.rs`, `drop_clip`, `drop_master_copy`) watches the window for
  the release and moves or copies the placement itself, using `TracksView::hit_test` for the
  target row. Wanted: a vertical component on `MoveClip` (a target `TrackId`), a cross-row
  preview, and Ctrl/Alt-drag to copy.
- **Empty-space double-click.** Passage adds a master clip on a double-click in an empty
  stretch of the master row through its own window listener. Wanted:
  `TracksEvent::EmptyDoubleClick { track, time, source }`.

## 0.4: Text, pixels and platforms

Candidates, in likely order. Item 0 comes first, after 0.3.1 has landed what Passage needs.

0. **Our own GPUI fork and the umbrella crate.** Fork `gpui-fast` into a crate we publish on
   crates.io. The name is open: `gpui-faster` and `guiraffe-gpui` are free; avoid `gpui-warp`,
   which collides with Warp's own Rust UI framework. Its package keeps the `gpui` crate name, so
   GPUI Kit and macros resolve unchanged. We track `gpui-fast` releases and it tracks Zed:
   GUIraffe's changes live in their own module, as gpui-fast keeps its additions in `fast/`, so a
   sync stays a merge, with a script and a gate per release. The patches in `vendor/README.md`
   become commits in the fork. Drop the upstream GPUI backend from the gates and keep one frozen
   upstream measurement in `docs/performance.md` as a baseline. Ship the `guiraffe` umbrella crate
   on top (0.3 item 16, if 0.3 didn't ship it), so apps depend on one crate and copy no patch
   table. Check Longbridge's release cadence first: syncing is our job from then on.
1. **Text:** evaluate Parley against GPUI's text system, then rich text editing with IME,
   accessibility text ranges and selection across virtualized content.
2. **Accessibility:** an incremental tree fed by the control registry, its measured cost, and
   screen-reader passes.
3. **Rendering:** gradients, blend modes, filters, masks; decide between patching GPUI and Vello
   in a layer. System compositor layers for video and animation. **GPU surfaces in the UI**: an
   element that shows a wgpu texture from the app (a 3D viewport, a custom GPU view), clipped and
   layered like any other, on the renderer's own device so frames stay in order. The renderer
   already reserves a surface pipeline that draws nothing today. Pulsar's WGPUI
   (`wgpu_surface`) shows the approach; we patch our GPUI rather than adopt that fork.
   gpui-fast's `ExternalGpu` composition layer is the alternative for video.
4. **Platforms:** test and support macOS and Windows on hardware; publish to crates.io. In the
   fork, decide
   whether macOS and Windows draw with the wgpu renderer that Linux and the web use (wgpu runs on
   Metal and Direct3D 12) instead of GPUI's native Metal and Direct3D 11 renderers. One renderer
   would carry gpui-fast's renderer work and GPU surfaces everywhere; measure startup, frame
   time, memory and binary size against the native ones first.
5. **Architecture:** a conformance suite for UI documents and one virtualized data-source interface.
6. **Styling API:** custom palettes and surfaces (apps derive some roles themselves today), any
   color for `Text` rather than palette colors only, and a type scale beyond 20px. For charts,
   dashed and neutral comparison series and tick formatters, so a "last year" series can be
   styled as a comparison, and axes get labels instead of sparse defaults.
7. The items moved from 0.3 above.

Mobile is out of scope until the desktop platforms are supported.

## 0.5: Compiled reactivity

**Goal:** a typical store-and-`ui!` app costs, per change, only what that change touches, and
beats the same app written for plain gpui-fast. In 0.3 the Store's share of a label edit is
already small and flat (1-20 µs of about 250 µs). What remains is rendering, which only our own
GPUI fork (0.4) can change.

Passage, the DAW built on GUIraffe, is the real-world stress test: a complex UI with dense
timelines, meters, step grids and many windows. Each item is measured on Passage as well as on
the composed benchmarks, and against a plain gpui-fast version of the same workload (the
store-vs-plain A/B bench added in 0.3).

Candidates:

1. **Fine-grained updates instead of re-rendering:** `ui!` knows at compile time which element
   property reads which lens, so a write patches that element in place without running a render
   function (Solid-style rather than React-style). Builds on the retained-element step from 0.3.
2. **Change kinds known statically:** paint-only bindings (colour, value, progress) skip layout
   and hit testing; only text and geometry bindings pay for shaping and layout.
3. **Static subtrees from `ui!`:** subtrees with no bindings are built once and kept, with no
   per-frame bookkeeping.
4. **Keyed list deltas:** keyed store writes and `imbl` snapshots give inserts, removes and moves
   directly, so list updates cost what changed, with no diffing.
5. **Sinks that skip the view tree (#3):** high-rate values (meters, playheads, scopes) write straight
   into retained scene primitives.
6. **Scheduling:** coalesce writes per frame, update visible items first, slow down high-rate
   sources, and prepare snapshots (text shaping, layout inputs) off the UI thread.
7. **Compiled dispatch:** `ui!` resolves binding routes once, so a direct binding costs close to
   nothing instead of a bus lookup.
8. **Allocation-free re-render (#4):** a view that does re-render allocates nothing. Use a per-frame
   bump arena for listener closures, formatted ids and temporary vectors (elements already live
   in GPUI's arena), interned ids instead of formatted strings, and pooled layout nodes and
   element state. Today one re-rendered view costs about 61 allocations on gpui-fast, which is
   most of a fed Meter's per-frame cost. Needs our fork. Depending on the 0.5 theme, this may
   move after 0.5; 0.3's item 19 first breaks down where those allocations come from.
9. **Layout and repaint boundaries:** regions sized by their parent, not their content (a dock
   panel, a channel strip, a card). Inside one, a child can change shape without affecting
   anything outside, so the retained patch also covers shape-changing rebuilds, and boundaries
   never affect each other. `ui!` inserts them where a region has a fixed size (#2).
10. **Several changed views per frame:** extend the retained patch from one changed view to any
    number in separate subtrees, with cost proportional to what changed (#1).

Tracked as GitHub issues under the 0.5 milestone (#1-#4, #6). For a real-time app such as
Passage the likely order is paint-only sinks (#3), then boundaries, then several changed views,
then allocation-free re-render; measure Passage first (#5).

Rules: the builder API and plain views keep gpui-fast's behaviour as the fallback, and every fast
path is tested against a full redraw.

## After 0.4

Deferred from 0.3 P3:

- Compile-only CI for macOS and Windows (was 0.3 item 17). Can't be done yet.
- Startup study (was 0.3 item 18): phase breakdown, floor against an empty GPUI window, cheap
  wins. Nice to have; can be done any time.
- Re-test and close the 0.1 and 0.2 visual bug reports, remove the date-picker StyleContext
  workaround, make Kit's skeleton respect reduced motion (was 0.3 item 20).
