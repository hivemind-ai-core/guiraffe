# Snap policy with time-signature maps (#247)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `Snap`, `Snap2`, `Grid`, `Feel`, `MeterMap`, `FixedMeter`, `SnapTargets`, `Snapped` | EXISTS (`guiraffe_geometry::snap`) |
| `axis::snap`, `CurveSnap`, `SnapBypass`, `WaveformSnap` | removed (#247) |
| XyPad `snap_travel` (`xypad.rs:60`) | not migrated yet (not in #247's widget list); it would be `Snap2` with `Every(1/divisions)` |

Status: **landed**. Part of [building blocks](../building-blocks.md).

As built, the API differs from the sketch below in these ways:

- `BarSpan` is `{ start, len, quarter }`: the quarter-note length, not "the beat", because a
  note value (`Grid::Note { division }`) is a fraction of a whole note, and a 6/8 or 7/8 beat
  is not a quarter. `FixedMeter` is `{ ticks_per_quarter, quarters_per_bar }` (3.5 for 7/8).
- `Snap::bypass` is `Option<Modifier>` (`None`: can't be bypassed). `Snap::OFF` is the default.
- `Snap::snap_unbypassed` snaps ignoring the bypass (keyboard nudges); `Snap::is_on`.
- Note lines count from each bar's start; a bar's short last division yields to the next bar
  line. `lines_into` levels: `Bar` at bar starts, `Beat` on quarter-note multiples, `Sub`
  otherwise; `Every` lines are `Sub`.
- Widgets: `CurveView::set_snap(Snap2)` + `set_meter` + `set_snap_targets`,
  `TracksView::set_snap(Snap)` + `set_meter`, `WaveformView::set_snap(Snap)` +
  `set_snap_targets` (markers join the targets; default `WAVEFORM_SNAP`, magnetic),
  `TimeRuler::set_snap(Snap)` + `set_meter`. DopeSheet keeps its frame/tick quantise
  (`snap_time` by `TimeFormat`), which is the time format's resolution, not a user grid.

## 1. Problem

- `axis::snap` (`crates/timeline/src/axis.rs:223`) snaps to a uniform grid or targets; it has
  no meter map, so bars in 7/8 after 4/4 snap wrong.
- CurveView has `CurveSnap`/`CurveSnapGrid` (`crates/timeline/src/curve_view.rs:64`, #220) and
  `SnapBypass` (`:133`); WaveformView has `WaveformSnap` (`crates/timeline/src/waveform.rs:521`);
  XyPad has its own (`crates/components/src/controls/xypad.rs:84`); TracksView takes a bypass (#213).
- Passage has `SnapGrid` (`snap_grid.rs:5`: bar, straight, triplet, dotted, off) with
  `EditorMeter` over `project::TimeMap` (`snap_grid.rs:125`), and a fixed 4/4 `BarClock`
  (`note_dope/select.rs:24`).

## 2. What it is

```rust
// guiraffe_geometry::snap

/// Where bars and beats fall. The app implements it over its own tempo/meter map
/// (Passage: `project::TimeMap`), so GUIraffe never owns musical time.
pub trait MeterMap {
    /// The bar containing `t` (world units, e.g. ticks): its start and length, and the beat length.
    fn bar_at(&self, t: f64) -> BarSpan;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSpan { pub start: f64, pub len: f64, pub beat: f64 }
/// A constant meter (4/4 at a ticks-per-beat), for apps without a map.
pub struct FixedMeter { pub ticks_per_beat: f64, pub beats_per_bar: u32 }

/// A grid division, in musical or plain units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grid {
    /// Every `step` world units (seconds, frames, value steps).
    Every(f64),
    /// A note value relative to the meter: `Bar`, or `Beat(n)` = 1/n of a whole note,
    /// with a feel. Resolved against the `MeterMap` at the snapped position.
    Bar,
    Note { division: u32, feel: Feel },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Feel { #[default] Straight, Triplet, Dotted }

/// One snapping policy for one axis. Cheap to copy; held by the widget or app.
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub grid: Option<Grid>,
    /// Snap to targets (clip edges, markers, the playhead) within `radius_px` pixels.
    pub targets: bool,
    pub radius_px: f32,
    /// `Always` snaps to the grid; `Magnetic` only within `radius_px` (like `axis::snap`).
    pub mode: SnapMode,
    /// Holding this modifier disables snapping for the gesture (read live, per move).
    pub bypass: Modifier,
}
pub enum SnapMode { Always, Magnetic }

/// Host targets: an index of points (a sorted Vec; reuse it).
pub struct SnapTargets { .. }
impl SnapTargets {
    pub fn clear(&mut self);
    pub fn push(&mut self, t: f64);
    pub fn sort(&mut self);                         // once per drag start
    pub fn nearest(&self, t: f64) -> Option<f64>;   // binary search
}

/// The result says what happened, so painters can show a snap guide.
pub struct Snapped { pub value: f64, pub to: SnapSource }
pub enum SnapSource { None, Grid, Target, Bypassed }

impl Snap {
    /// Snap `t` (world units). `px_per_unit` turns `radius_px` into world units.
    pub fn snap(&self, t: f64, meter: &dyn MeterMap, targets: &SnapTargets,
                px_per_unit: f64, modifiers: &Modifiers) -> Snapped;
    /// The grid step at `t` (for drawing grid lines, new-note length, nudge size).
    pub fn step_at(&self, t: f64, meter: &dyn MeterMap) -> Option<f64>;
    /// Grid lines in `range` into `out`, with the level (bar, beat, sub) for styling.
    pub fn lines_into(&self, range: Range<f64>, meter: &dyn MeterMap, out: &mut Vec<(f64, GridLevel)>);
}

/// Two axes: time and value (CurveView, the piano roll: time x pitch, ZoneMap: key x velocity).
pub struct Snap2 { pub x: Snap, pub y: Snap }
```

Value snapping uses `Grid::Every(step)` on the value axis, in value units (not pixels or axis
coordinates), as `CurveSnapGrid` does today. Integer domains (pitch, key, velocity) use
`Every(1.0)` with `Always`.

`Modifier`/`Modifiers` are the one GPUI-free modifiers type in `guiraffe_geometry` (see
[selection](selection.md)); the gesture block supplies the live `Modifiers` on every `Drag` update (`Drag::modifiers`, `blk-gesture`
branch), so pressing or releasing the bypass mid-drag re-snaps without moving the mouse
(`GestureStep::Update` fires on modifier change).

### Store and bus

A `Snap` is configuration, often a user setting (Passage's grid menu): keep the user's choice
in a store field; build the `Snap` from it. Widgets that snap take `.snap(Snap)` /
`set_snap(snap, cx)`. A snap change never enters undo.

## 3. Composition

Piano roll note move: gestures give the drag delta in pixels; [viewport](viewport-axes.md)
converts to ticks; `Snap2` snaps start tick (meter-aware) and pitch (`Every(1)`); targets are
other notes' starts from the [spatial index](spatial-index.md) near the pointer.

```rust
let (t, pitch) = vp.to_world(drag.position.into());
let s = self.snap.x.snap(t - grab_offset, &self.meter, &self.targets, vp.x.scale_px(), &drag.modifiers);
let p = self.snap.y.snap(pitch, &FixedMeter::NONE, &SnapTargets::EMPTY, vp.y.scale_px(), &drag.modifiers);
```

## 4. Cost model

`snap` is O(log m) in meter changes (the app's map) plus O(log n) in targets. No allocation.
`lines_into` writes into a reused buffer. Gate: 10k snaps with a 100-change meter map and 1k
targets allocate nothing.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `axis::snap` (`crates/timeline/src/axis.rs:223`) | `Snap { mode: Magnetic, .. }` |
| `CurveSnap`, `CurveSnapGrid`, `SnapBypass` (`curve_view.rs:64-160`) | `Snap2`, `Modifier` |
| `WaveformSnap` (`waveform.rs:521`) | `Snap` |
| XyPad snap (`xypad.rs:84`) | `Snap2` with `Every` steps |
| TracksView bypass (#213) | `Snap::bypass` |
| Passage `SnapGrid`, `EditorMeter` (`snap_grid.rs:5`, `:125`) | `Grid` + `impl MeterMap for TimeMap` in Passage |
| Passage `BarClock` 4/4 (`note_dope/select.rs:24`) | the same `MeterMap` |

## 6. Migration

Land `snap`; migrate CurveView, WaveformView, TracksView, XyPad, deleting their snap types.
Passage keeps its grid *menu* (labels, groups, `LENGTH_PRESETS`) and maps each `SnapGrid` to a
`Grid`; it implements `MeterMap` for `project::TimeMap` (its `meter_bar_ticks_at` logic).
