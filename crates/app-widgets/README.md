# guiraffe-app-widgets

DAW-shaped widgets that used to ship inside GUIraffe (#249). GUIraffe provides building blocks
and orientation-generic base controls; widgets with no use outside a DAW belong in the app.
These three are kept here, building and tested against GUIraffe's **public API only**, so
Passage can vendor them as a starting point and rebuild them on the blocks. Nothing in GUIraffe
depends on this crate and it is not published (`publish = false`).

## The widgets

### Wavetable (`src/wavetable.rs`)

The frames of a wavetable, stacked back and up in pseudo-3D or laid out as a scrollable strip,
with the current (fractional) position highlighted. Click or drag picks a frame
(`WavetableEvent::Picked` / `PickEnded`); the host owns the position. Registers on the action
bus (`set_value`).

Built from:
- `guiraffe_core::live::LiveRing`: the engine-written table (`replace` from any one producer
  thread); the frames view watches it and repaints alone.
- `guiraffe_timeline::scope::{min_max_columns, bridge_columns}`: per-column min/max reduction,
  cached per table version (a repaint with an unchanged table allocates nothing).
- `guiraffe_timeline::plot::Ink`: themed trace colours.
- `guiraffe_core::FillPaint`: an allocation-free fill-the-parent paint element.
- `guiraffe_core::protocol`: the control protocol (bus registration, snapshots).

Will improve with: the cached canvas block (#240), so the stacked frames are recorded once per
table change and replayed when only the highlight moves.

### StepGrid (`src/step_grid.rs`, `src/step_model.rs`)

A fixed-cell matrix editor (step sequencer, pad grid): rows × columns painted in one pass,
levels, accents, ghosts, probability, ratchets, polymeter rows, a fed playhead
(a `LiveCell<Option<usize>>`, `StepGrid::playhead`) that repaints alone, drag-paint as one undo step. `step_model` is the
GPUI-free store model (`StepDoc`, `StepAction`, `step_store`).

Built from:
- `guiraffe_state::{Store, Selected, Event, Fx, HistoryLimits}`: the store and undo.
- `guiraffe_core::protocol`: action bus registration and `StepAction`s.
- `guiraffe_core::{FocusPolicy, FocusIndicator, ResolvedFocus}`: focus behaviour.
- `guiraffe_core::{GuiraffeTheme, ColorName, Variant}`: colours.

Will improve with: the gesture state machine (#238) for click / drag-paint / Alt-level /
Ctrl-nudge, and orientation strips (#248) for the row headers and ruler.

### Cables (`src/cables.rs`)

Patch cables from any element (`.cable_anchor(id)`) to flow ports and other elements, drawn by
a window-level `CableLayer` over a `Store<Cables>`, solid, dashed or dotted, in a theme colour.
They follow pans, zooms and node moves.

Built from:
- `guiraffe_flow::{FlowState, AnchorsMoved, PortAnchor}`: port positions and the moved signal.
- `guiraffe_flow::core::{cable_curve_capped, dashes, HandleCaps, Side, StrokeStyle}`: the edge
  curve and dash pattern, so cables bend and dash like edges.
- `guiraffe_core::variant::stroke_hue`: a palette colour shaded for strokes (3:1 against the
  canvas in both schemes), the same colour flow edges use.

Will improve with: compositing (#241), so the cable layer composites over the window instead of
being an absolutely positioned cached view.

## Vendoring into Passage

1. Copy `src/` (and `tests/` with `tests/snapshots/` if you want the tests) into a Passage crate
   or module, e.g. `crates/passage-gui/src/widgets/`.
2. Add the dependencies from this crate's `Cargo.toml` (`gpui-kit`, `guiraffe-core`,
   `guiraffe-flow`, `guiraffe-state`, `guiraffe-timeline`).
3. Adjust imports: `guiraffe_app_widgets::step_grid::…` (formerly
   `guiraffe_components::step_grid::…`), `…::wavetable::…` (formerly `guiraffe_timeline::…`),
   `…::cables::…` (formerly `guiraffe_flow::cables::…`) become your module path. Inside the
   copied files, `crate::step_model` becomes your module path to `step_model`.
4. Run the copied tests; goldens are looked up under `CARGO_MANIFEST_DIR/tests/snapshots`.
