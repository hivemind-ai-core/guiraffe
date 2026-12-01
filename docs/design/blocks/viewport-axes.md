# Viewport and axes (#245)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `Axis`, `TimeFormat`, `ValueAxis`, `LinearAxis`, `LogAxis`, `TaperAxis`, `AxisMap`, `ValueRange` | IN PROGRESS (`danielytics/r2-vp`): moved to `guiraffe_geometry::axis` |
| `LogFrequency`, `FrequencyTicks`, `frequency_ticks`, `hz_label` | IN PROGRESS (`danielytics/r2-vp`): moved to `guiraffe_geometry::axis` |
| `ViewTransform`, `WorldPoint`, `WorldRect`, `PxRect` | EXISTS (`guiraffe_geometry::world`) |
| `Viewport`, `WheelZoom`, `*_into` tick functions, `ViewportState` | IN PROGRESS (`danielytics/r2-vp`) |
| `set_transform`/`transform` on PlotSurface, TracksView, DopeSheet, DopeCurves, CurveView, WaveformView | IN PROGRESS (`danielytics/r2-vp`) |
| `ViewportState` as a Control (`Drive` actions), `link_scroll` | PLANNED |

Status: **in progress** on `danielytics/r2-vp`.

### Implementation notes (2026-12-01)

Where the code differs from the sketch below:

- `Axis` gains `fit_px` (margins in pixels; `fit` keeps its fraction), `set_from_transform_x`/`_y`
  and `ticks_into`; `reveal` takes a pixel margin. `major_ticks` and `ticks` (returning `Vec`)
  are gone.
- `value_ticks_into` takes the `ValueRange` (the window), not an `AxisMap`: the ticks are even
  in axis coordinates, so the mapping is not needed. `ValueRange` moved with the axes.
- `LogFrequency` as a `ValueAxis` maps hertz to the *fraction* of its range (`lo` is 0, `hi`
  is 1), so it works on either axis and inside an `AxisMap`; `x`/`hz` still give pixels.
- `WheelZoom` is pure (`guiraffe_geometry::axis`), so the policy is unit-tested without GPUI;
  `ViewportState::wheel(&Wheel, cx)` applies it from `Gestures::on_wheel`.
- A view's `set_transform` takes the origin and scale; the view keeps its own measured pixel
  size. `MappedValueLabels` (a plot layer) stays in `guiraffe_timeline::plot`.
Part of [building blocks](../building-blocks.md).

## 1. Problem

- `Axis` (`crates/timeline/src/axis.rs:23`) is a good 1-D time window (zoom about a point,
  pan, fit, nice ticks), but there is no 2-D viewport. Passage writes one
  (`piano_viewport.rs:5`: `pan`, `zoom`, `zoom_to_box`, `fit`, `fit_rows`, `reveal`).
- `LogFrequency` and `frequency_ticks` sit in the spectrum module
  (`crates/timeline/src/spectrum.rs:70`, `:311`); Passage duplicates them
  (`ui/shaping/plane.rs:15`, `:22`, `freq_to_x`/`x_to_freq`, and `:129`, `freq_grid`).
- `ValueAxis`/`LinearAxis`/`LogAxis`/`TaperAxis` (`crates/timeline/src/value_axis.rs:37-139`)
  are the right value mappings but are undocumented as the standard.
- The cached canvas has its own `Viewport { origin, scale }` (on the `blk-canvas` branch,
  `cached_canvas/model.rs:21`). Three viewports would be one too many.

## 2. What it is

The pure math moves to `guiraffe-geometry::axis` (no GPUI). `guiraffe-timeline` re-exports
nothing; callers import from geometry.

```rust
// guiraffe_geometry::axis

/// One linear axis: a window over world units (seconds, ticks, beats, pitch rows).
/// This is today's `timeline::Axis`, moved and generalised (units are the caller's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis { pub start: f64, pub scale: f64, pub width: f64, pub min_scale: f64, pub max_scale: f64 }
impl Axis {
    pub fn new(start: f64, end: f64, width: f64) -> Self;
    pub fn end(&self) -> f64;
    pub fn x(&self, t: f64) -> f64;          // world -> px
    pub fn t(&self, x: f64) -> f64;          // px -> world
    pub fn scale_px(&self) -> f64;           // px per world unit (1 / scale)
    pub fn zoom_at(&mut self, x: f64, factor: f64) -> bool;
    pub fn pan_px(&mut self, dx: f64);
    pub fn set_width(&mut self, width: f64);
    pub fn fit(&mut self, a: f64, b: f64, margin: f64);
    pub fn reveal(&mut self, a: f64, b: f64, margin: f64) -> bool;   // minimal pan
    pub fn clamp_to(&mut self, lo: f64, hi: f64);                     // content bounds
    pub fn tick_step(&self, min_px: f64, format: TimeFormat) -> f64;
    pub fn major_ticks_into(&self, min_px: f64, format: TimeFormat, out: &mut Vec<f64>);
}

/// A value mapping (unchanged trait, moved): linear, log, taper, or the app's own.
pub trait ValueAxis: 'static { fn to_axis(&self, v: f64) -> f64; fn from_axis(&self, a: f64) -> f64; }
pub struct LinearAxis; pub struct LogAxis { .. } pub struct TaperAxis { .. }
pub struct AxisMap { .. }                         // ValueAxis + lo/hi + pixel extent
pub fn value_ticks_into(range: &AxisMap, min_px: f64, out: &mut Vec<f64>);

/// Log frequency (moved from spectrum) as a ValueAxis, so it works on either axis.
pub struct LogFrequency { pub lo: f64, pub hi: f64, pub width: f64 }
pub fn frequency_ticks(lo: f64, hi: f64, ticks: FrequencyTicks, out: &mut Vec<(f64, bool)>);
pub fn hz_label(hz: f64, out: &mut String);       // "1.2k", no allocation

/// World coordinates are f64 everywhere; pixels are f32 and appear only at paint time.
pub struct WorldPoint { pub x: f64, pub y: f64 }
pub struct WorldRect  { pub origin: WorldPoint, pub size: (f64, f64) }
pub struct PxRect     { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

/// Two axes and the 2-D operations. `x` is usually time, `y` pitch rows or value.
/// `y` grows downward in pixels; `y_flipped` makes larger world values sit higher.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub x: Axis,
    pub y: Axis,
    pub y_flipped: bool,
    /// World bounds the view may not leave (None: unbounded).
    pub bounds: Option<WorldRect>,
}
impl Viewport {
    pub fn to_px(&self, world: (f64, f64)) -> (f64, f64);
    pub fn to_world(&self, px: (f64, f64)) -> (f64, f64);
    pub fn pan_px(&mut self, dx: f64, dy: f64) -> bool;
    /// Anchored zoom: the world point under `at` stays under it. Per-axis factors.
    pub fn zoom_at(&mut self, at: (f64, f64), fx: f64, fy: f64) -> bool;
    pub fn zoom_to_box(&mut self, px_box: PxRect) -> bool;
    pub fn fit(&mut self, world: WorldRect, margin_px: f64);
    pub fn reveal(&mut self, world: WorldRect, margin_px: f64) -> bool;
    pub fn set_size(&mut self, w: f64, h: f64);
    pub fn visible(&self) -> WorldRect;
    /// The transform every surface consumes (section 2.1).
    pub fn transform(&self) -> ViewTransform;
}
```

### 2.1 The transform contract: `ViewTransform`

`Viewport` is the one *model* (zoom, pan, clamp, fit). What surfaces consume is a plain
transform derived from it. The cached canvas, PlotSurface, TracksView, DopeSheet, CurveView,
rulers and Passage's piano roll all take a `ViewTransform` and never keep a viewport of their
own.

```rust
// guiraffe_geometry::axis
/// local_px = (world - origin) * scale, per axis. `scale.y` is negative when `y_flipped`.
/// f64 so world positions (ticks, seconds at sample resolution) keep precision far from 0;
/// surfaces convert to f32 *after* subtracting `origin`, so pixels stay exact at any offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransform {
    pub origin: (f64, f64),
    pub scale: (f64, f64),   // px per world unit
    pub size: (f32, f32),    // the surface's px size this transform was made for
}
impl ViewTransform {
    pub const IDENTITY: Self;
    pub fn to_local(&self, world: (f64, f64)) -> (f32, f32);
    pub fn to_world(&self, local: (f32, f32)) -> (f64, f64);
    pub fn rect_to_local(&self, world: WorldRect) -> PxRect;
    pub fn visible_world(&self) -> WorldRect;
    /// Same scale, origin moved: a scroll. Surfaces may translate kept paint instead of repainting.
    pub fn is_pan_of(&self, other: &Self) -> bool;
}
```

Rules every consumer follows:

1. Take it by value with `set_transform(t, cx)` (or a `.transform(t)` builder for
   stateless elements); compare, and do nothing when equal.
2. A pure pan (`is_pan_of`) must not rebuild items; a zoom may re-tessellate world paths but
   must not rebuild item data.
3. Hit tests (`HitTest`, [spatial index](spatial-index.md)) convert with the same
   transform's `to_world`, so painting and picking can't disagree.
4. 1-D consumers (rulers, TracksView's time axis) read `origin.0`/`scale.0` only; an `Axis`
   is `ViewTransform` restricted to x (`Axis::transform()` gives one with y identity).

### GPUI side: `ViewportState`

```rust
// guiraffe_components::viewport
pub struct ViewportState { .. }               // Entity: owns a Viewport, emits ViewportEvent
impl ViewportState {
    pub fn viewport(&self) -> Viewport;
    pub fn set_viewport(&mut self, v: Viewport, source: Source, cx: &mut Context<Self>);
    pub fn zoom_at(&mut self, at: Point<Pixels>, fx: f64, fy: f64, source: Source, cx: &mut Context<Self>);
    pub fn pan_px(&mut self, d: Point<Pixels>, source: Source, cx: &mut Context<Self>);
    pub fn link_scroll(&mut self, scroll: &ScrollSync, cx: &mut Context<Self>);  // virtualisation.md
}
pub enum ViewportEvent { Changed { viewport: Viewport, source: Source } }
/// Wheel policy: wheel = scroll y, Shift = scroll x, Ctrl/Cmd = zoom x, Ctrl+Alt = zoom y.
pub struct WheelZoom { .. }  // configurable, plugs into Gestures::on_wheel
```

It is a Control: `Drive` actions `ZoomTo(WorldRect)`, `ZoomBy { fx, fy }`, `PanTo(x, y)`,
`Fit`. A viewport is **view state**, not document state: it is not undone, and Passage keeps it
out of its project Store (it may persist per panel with `persist_key`).

## 3. Composition

Piano roll = viewport + cached canvas + spatial index + gestures + selection + snap:

```rust
let vp = cx.new(|_| ViewportState::new(Viewport { y_flipped: true, ..musical_view }));
cx.subscribe(&vp, |roll, vp, ViewportEvent::Changed { viewport, .. }, cx| {
    roll.notes.update(cx, |c, cx| c.set_transform(viewport.transform(), cx));  // no note rebuilt
}).detach();
// wheel
gestures.on_wheel({ let vp = vp.clone(); move |w, _, cx| WheelZoom::default().apply(&vp, w, cx) });
```

Rulers read `vp.x` for `major_ticks_into`; the keyboard strip reads `vp.y`.

## 4. Cost model

- All math is `Copy` and allocation-free; tick functions write into caller buffers
  (`major_ticks_into` replaces the allocating `major_ticks`, `axis.rs:176`).
- `ViewportState` notifies only on real change (compare first).
- Readers re-render only if they render from the viewport; the cached canvas replays.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `timeline::Axis` (`crates/timeline/src/axis.rs:23`) | `geometry::axis::Axis` |
| `timeline::value_axis::*` (`value_axis.rs:37-212`) | `geometry::axis::*` |
| `spectrum::LogFrequency`, `frequency_ticks` (`spectrum.rs:70`, `:311`) | `geometry::axis::LogFrequency`, `frequency_ticks` |
| Passage `piano_viewport.rs:5` (`Viewport`, `zoom`, `zoom_to_box`, `fit`) | `Viewport` + `ViewportState` |
| Passage `ui/shaping/plane.rs:15-60` (`freq_to_x`, `Span`) | `LogFrequency`, `AxisMap` |
| cached canvas `Viewport { origin, scale }` (`blk-canvas` draft) | `ViewTransform` input (`set_transform`) |

## 6. Migration

Move the types, fix imports (no re-exports). `major_ticks` returning `Vec` is removed for
`major_ticks_into`. Surfaces that keep a private transform (TracksView, DopeSheet, CurveView,
PlotSurface's `PlotContext { x: Axis, .. }`, `crates/timeline/src/plot.rs:151`) take a
`ViewTransform` instead. The cached canvas drops its own `Viewport` type for `ViewTransform`
(foreman decision 1, 2026-12-01); its `set_viewport` becomes `set_transform`. Its sketches
take f64 world coordinates (decision 2) and convert to f32 pixels at paint time.
