# Building Passage's surfaces from GUIraffe blocks

Status: design, 2026-12-01. For Passage (`/home/dan/projects/daw`). Read
[building blocks](building-blocks.md) first; each block has its own doc under `blocks/`.

Status words follow the block docs: EXISTS (on main), IN PROGRESS (on a named branch),
PLANNED. World coordinates in every block are f64 (ticks, keys, velocity, Hz), so keep
Passage's models in f64 or integer world units, not pixels.

Passage builds its own widgets. This guide says, for each surface, which blocks to use, what is
**safe to build now** on APIs that exist today, and what should **wait** for a block so no code
is thrown away. Rule of thumb: put model logic (zones, notes, bars, edits) in plain Rust with
unit tests now; it carries over unchanged. Keep interaction and painting thin until the blocks
land.

## Safe now, everywhere

These exist and won't change shape:

- `Store<S>`, undo groups (`begin_undo_group`/`end_undo_group`), lenses, the control bus and
  `Source`.
- `Canvas`/`CanvasState` (`guiraffe_components::canvas`): interactive custom drawing with
  accessible `VirtualItem`s, hover, drag events and thresholds. It moves onto the gesture block
  internally but keeps its API.
- `ValueControl` with `ValueStyle` (including `ValueStyle::FADER`), `MeterBank`, `PlotSurface`
  with `Line`/`Rect`/`Text`/`Handle`, `Layers`, DopeSheet, DopeCurves, CurveView, TracksView,
  `BarCurveView`.
- `Layers` (#225) for switching input between the roll and the curves overlay; for a
  decoration on one element use `Decorate` once #241 lands (IN PROGRESS, `danielytics/blk-compose`).
- `Axis`, `ValueAxis`, `LogAxis`, `TaperAxis`, `LogFrequency`, `ValueRange`, `Viewport`,
  `WheelZoom` from `guiraffe_geometry::axis` (#245), and `IntervalIndex`, `RectIndex`,
  `pick_nearest`, `GRAB_HANDLE` from `guiraffe_geometry::spatial` (#239).
- The #237 quick wins: DopeCurves instead of `note_dope/curves.rs`; `Ink::Recess` in
  `note_dope/orient.rs`; `LogFrequency` and `pick_nearest` in `ui/shaping/plane.rs`;
  `RowLayout` in `ui/tracks.rs`; `ValueStyle::FADER` for the mixer faders.

## Wait for, everywhere

| Don't write | Wait for | Instead, now |
|---|---|---|
| a new drag/click state machine | gestures #238 (IN PROGRESS, `danielytics/blk-gesture`) | `Canvas` events, or the current `canvas::gesture::Gesture` (it becomes `gesture::Gesture`, same shape) |
| a linear "item under the pointer" scan for >200 items | spatial index #239 | a pure `fn hit(model, x, y)` in the model, tested; swap its body later |
| a selection set with anchor/toggle/range, or modifier enums | selection #246 (PLANNED), `geometry::Modifiers` | keep using `piano_selection.rs` / `note_dope/select.rs` as is; don't add a third |
| new snap maths or a new grid enum | snap #247 | `snap_grid.rs` as is; implement `MeterMap` for `TimeMap` when #247 lands |
| a new viewport struct | viewport #245 | `piano_viewport.rs` as is |
| a new live feed type like `Readout<T>` | `LiveCell` #244 | `Readout<T>`, but notify with `cx.notify(id)` not `update` |
| hand-built `PathBuilder` strokes and fills | plot paths #243 | keep the existing code; don't add new ones |
| per-render quad vectors or a div per label | cached canvas #240 (IN PROGRESS, `danielytics/blk-canvas`) | the existing code |

## Piano roll (exists)

**Blocks:** cached canvas (notes and labels) + viewport (`Viewport`, `ViewTransform`) +
spatial index (`IntervalIndex<NoteId>`, lane = pitch) + gestures + selection + snap
(`Snap2`: time with the meter map, pitch `Every(1)`) + virtualisation (`ScrollSync` between
keys, grid and ruler; `Overview` for the minimap) + `LiveCell` (playhead) + `Layers` (note
dynamics overlay, already in use).

```text
Decorate / Layers (Layers = region views + Decorate + input routing)
├─ underlay: grid lines   (Snap::lines_into + ViewTransform, PaintView; repaints on zoom only)
├─ content:  notes         CachedCanvas(Sketch per NoteId) ← set_transform on ViewportEvent
│            .gestures(&Gestures<RollHit>)  hit = IntervalIndex::edge_near / at
└─ overlay:  curves        DopeCurves (#225 layers, today)
playhead: live_layer over a LiveCell    minimap: Overview + Passage's miniature painter
```

Flow of a note move: `Begin` → `store.begin_undo_group`; `Update` →
`vp.to_world(drag.position)` → `Snap2::snap(.., drag.modifiers)` → preview by re-sketching the
moved notes only; `End` → dispatch one `MoveNotes` edit → `end_undo_group`; `Cancel` → drop the
preview. Box select: `IntervalIndex::overlapping` → `Selection::apply(SelectOp::Box)`.

**Replaces:** `piano_panel.rs:750-790` (`quads(Vec<Quad>)` every render), `piano_gesture.rs:168`
(own 4 px threshold), `arrangement.rs:91` (`note_at`, linear), `piano_selection.rs:56`
(`in_rectangle`), `piano_viewport.rs`, `snap_grid.rs` arithmetic (the menu stays),
`ui/piano_minimap.rs` hit/drag/jump (`:151`, `:186`, `:201`).

**Now:** nothing new. Fixes and features go in the existing code; keep edits as pure functions
over `&[Note]` (`move_notes`, `resize_notes` are already right). **After #240 + #238:** move
painting to the cached canvas and input to `Gestures` (biggest win). **After #239/#245/#246/#247:**
swap hit test, viewport, selection, snap one at a time; each is a contained change.

## ZoneMap (daw#690)

Key x velocity grid of sample zones: drag edges, see roots, overlap, round-robin groups,
highlight the zones a played note hits.

**Blocks:** `RectIndex<ZoneId>` (world = key 0..128 x velocity 0..128) + `pick_nearest` /
edge grabbing with `GRAB_EDGE` + gestures + `Selection<ZoneId>` + `Snap2` (`Every(1)` on both
axes, `Always`) + `Viewport` (fixed, `fit` to 128 x 128; zoom optional) + cached canvas (one
`Sketch` per zone; overlap tint on a higher layer) + `LiveCell<HitZones>` for the played-note
highlight in a `LiveLayer` overlay + `Canvas` `VirtualItem`s for keyboard reach and
accessibility (one per zone, `on_item_action` for nudge keys).

```rust
// model (pure, Passage, safe now)
pub struct Zone { pub id: ZoneId, pub keys: RangeInclusive<u8>, pub vel: RangeInclusive<u8>, pub root: u8, pub group: Option<GroupId> }
pub enum ZoneHit { Body(ZoneId), Edge(ZoneId, Side), Root(ZoneId), Empty { key: u8, vel: u8 } }
pub fn hit(zones: &[Zone], key: f64, vel: f64, grab: (f64, f64)) -> Option<ZoneHit>;   // linear for now
pub fn drag_edge(zone: &Zone, side: Side, to: u8) -> Zone;                             // clamped
pub fn zones_at(zones: &[Zone], key: u8, vel: u8) -> impl Iterator<Item = ZoneId>;      // for the highlight
```

**Now:** the model above with unit tests (hit testing, value mapping, edits: the issue's
acceptance), keyboard model, and a first UI on `Canvas` (+ its `VirtualItem`s) painting rects
directly. A sampler has tens to a few hundred zones, so linear hit tests and repainting all
zones are fine at first. **Wait:** don't write your own drag machine (use `Canvas` drag events
until #238), selection set (#246) or snap (#247). **After the blocks:** `hit` uses
`RectIndex`, painting moves to the cached canvas, the highlight to a `LiveCell`.

## BarEditor (daw#691, exists)

Passage's `bar_editor.rs` already wraps GUIraffe's `BarCurveView` (levels and optional phase
rows, draw/line/reset). That is the right shape: keep it. Remaining acceptance (keyboard reach,
tooltips) needs no new block: `BarCurveView` keyboard support is a GUIraffe fix if missing
(file it). For very wide partial counts (>256 bars) it benefits from the cached canvas and
`LiveCell` (to show the playing step) once they land; nothing should be rebuilt for them now.

## Mixer strips

**Blocks:** `VirtualGrid` (strips x sections, `frozen(0, 1)` for master) + `ScrollSync` +
`ValueControl` with `ValueStyle::FADER` (bound to the Store, gesture undo groups built in) +
`MeterBank` cells fed by `LiveCell<MeterLevels>` (one `LiveSet::publish_all` per frame) +
`LiveText` readouts + `Strip` (orientation-generic insert/send/button rows, #248).

**Now:** switch faders to `ValueStyle::FADER` and meters to `MeterBank` (quick wins). Keep the
strip layout as is. **Wait:** virtualising strips (#242) and replacing `Readout<T>` (#244).
Don't build a custom fader or meter.

**Replaces later:** the strip loop in `ui/mixer.rs`, `ui/readouts.rs` `Readout<T>`.

## Shaping editors (EQ, envelope, LFO, compressor, oscillator, modulation, FFT, breakpoint)

**Blocks:** `PlotSurface` + plot paths (`Polyline`, `Area`, `Bezier`, `Stroke { glow }`) +
`LogFrequency`/`AxisMap` (`ValueAxis`) + `frequency_ticks` + `pick_nearest` for handles +
gestures + `Snap2` (value steps) + `LiveCell` for analyser traces and modulated positions in a
render-only layer. CurveView covers breakpoint envelopes directly.
For EQ and filter editors: `frequency_plot` + `FrequencyGrid` + your curve layer +
`LiveSpectrumLayer` (or any `LiveLayer<PlotFrame>`) through `PlotSurface::add_live_layer`; see
`docs/guides/scope-and-spectrum.md`. This replaces a hand-stacked `PaintView` over the plot
and its own axis mapping.

**Now:** use `LogFrequency`, `frequency_ticks` and `pick_nearest` instead of
`ui/shaping/plane.rs` (`freq_to_x`, `x_to_freq`, `nearest`, `freq_grid`). Keep each editor's
response maths pure. Replace the `div` handles and `HandleInput` with `PlotHandlesState` and the
hand-built type-value panel with `Popover::anchor_point` ([plot-handles](blocks/plot-handles.md)). **Wait:** for #243 before replacing `ui/shaping/mod.rs:180` (manual
`PathBuilder` grid, stroke, glow, fill) with `Primitive::Area`/`Polyline`. Don't add new manual
paths.

## Minimap

**Block:** `Overview` (#242): window drag = pan, edge drag = zoom (with a `ViewportState`),
click = jump, orientation-generic. Passage keeps the miniature (notes in miniature, colours) as
its own painter in `Overview::content` (a cached canvas or `PaintView`).

**Now:** leave `ui/piano_minimap.rs` alone; its pure geometry (`Map`, `hit`, `drag_to`, `jump`)
is what `Overview` generalises. **After #242:** delete that geometry, keep the painter.

## Racks (chain editor)

Cards in racks, dividers, card drag between racks, exposed controls.

**Blocks:** `Strip` (card rows and control strips, orientation-generic) + `Splitter` (dividers;
takes `Orientation`) + the dnd crate for card moves (exists) + `Selection<CardId>` for
multi-card ops + `RectIndex` only if a rack canvas has free placement.

**Now:** safe: rack layout with existing layout, `Splitter`, dnd. `ui/chain/design_split.rs`'s
divider drag should become `Splitter` (exists). **Wait:** `Strip` (#248, in progress) before
rewriting control strips; selection (#246) before adding multi-select.

**Device strip titles (#262):** `Text::new(name).rotate(QuarterTurn::Ccw).truncate(true)` with
`.flex_1()` or a fixed `.h(..)` in the card's left strip, icon buttons below it. `Ccw` (-90°)
reads bottom to top; `Cw` (+90°) top to bottom. The box is the turned size, so hits and
tooltips on a wrapper follow it; truncation puts an ellipsis on the turned axis; the theme's
type tokens apply as usual; the accessible name is the plain string (`.id(..)` per card when
labels are built in a loop). Only text turns: a turned label is glyphs, nothing else.

**Faceplates with their own palette (#268):** wrap a device's faceplate in
`.theme_scope(ThemePatch::new().background(..).track(..).accent(..).text(..))` (see
[scoped themes](../guides/theme-scope.md)). Knobs, sliders, switches, selects, segmented
controls and text inside take the faceplate's palette; unset tokens fall back to the app's
theme. Read colours for the faceplate's own chrome inside the scope (a small component), not in
the enclosing view's `render`.

## Order for Passage

1. Now: quick wins (#237 list) and pure models for ZoneMap and editors.
2. When #238 and #240 land: the piano roll's painting and input.
3. When #239, #245, #246, #247 land: piano roll hit test, viewport, selection, snap; ZoneMap's
   index and selection.
4. When #242, #243, #244 land: tracks and mixer virtualisation, shaping paths, live readouts,
   the minimap.
