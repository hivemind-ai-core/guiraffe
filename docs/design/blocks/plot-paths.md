# Paths, fills and areas in PlotSurface (#243)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.
| Item | Status |
|---|---|
| `PlotSurface`, `Primitive::{Line, Rect, Text, Handle}`, `Ink` | EXISTS (`Text` holds `String` today; becomes `SharedString`) |
| `Polyline`, `Polygon`, `Area`, `Bezier`, `PathPoints`, `Stroke`, `Tint`, `Baseline`, layer paint cache | IN PROGRESS on `danielytics/fin-paths` |

Status: **in progress** (`danielytics/fin-paths`). Part of [building blocks](../building-blocks.md).

## 1. Problem

`plot::Primitive` (`crates/timeline/src/plot.rs:102`) has `Line`, `Rect`, `Text` and
`Handle`. Anything curved or filled drops out of the plot to raw `PathBuilder`: Passage's
shaping editors (`ui/shaping/mod.rs:180`, a stroke, a glow and a fill built by hand every
paint), its own `polyline` helper (`ui/shaping/plane.rs:85`), note_dope curves and the Tonnetz.
Those paths are rebuilt and re-tessellated every frame.

## 2. What it is

New primitives in `guiraffe_timeline::plot`, and a retained path cache keyed by the layer.

```rust
pub enum Primitive {
    Line { from: (f64, f64), to: (f64, f64), ink: Ink },
    Rect { x: f64, y: f64, w: f64, h: f64, ink: Ink },
    Text { x: f64, y: f64, text: SharedString, ink: Ink },      // was String: no clone per frame
    Handle { anchor: (f64, f64), at: (f64, f64), ink: Ink, active: bool },

    /// An open polyline through `points` (value units, mapped by the layer's axes).
    Polyline { points: PathPoints, stroke: Stroke },
    /// A closed path, filled and/or stroked.
    Polygon { points: PathPoints, fill: Option<Tint>, stroke: Option<Stroke> },
    /// Area between a trace and a baseline (`Baseline::Value(0.0)`, `Bottom`, `Top`),
    /// or between two traces (`Baseline::Trace(points)`).
    Area { trace: PathPoints, baseline: Baseline, fill: Tint },
    /// Cubic beziers: `segments` are (c1, c2, end) after `start`.
    Bezier { start: (f64, f64), segments: Rc<[[(f64, f64); 3]]>, stroke: Stroke },
}

/// Shared, immutable point lists: cloning is a refcount, so a `Vec<Primitive>` rebuilt from
/// the same data does not copy points, and equality is pointer-first.
#[derive(Clone)]
pub struct PathPoints(Rc<[(f64, f64)]>);
impl PathPoints {
    pub fn new(points: impl Into<Rc<[(f64, f64)]>>) -> Self;
    /// Sample `f` at `n` x positions across `x_range` (a transfer curve, a response).
    pub fn sample(x_range: Range<f64>, n: usize, f: impl Fn(f64) -> f64) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke { pub ink: Ink, pub width: StrokeWidth, pub glow: Option<Tint> }
/// An ink at an opacity (`Ink::Accent.alpha(0.2)`); `Ink` converts at full opacity.
pub struct Tint { pub ink: Ink, pub alpha: f32 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StrokeWidth { Hairline, Trace, Bold }   // theme sizes, never raw pixels
#[derive(Clone, Debug, PartialEq)]
pub enum Baseline { Value(f64), Bottom, Top, Trace(PathPoints) }
```

`Ink` is unchanged (theme-resolved); fills and glows take a `Tint` (implementation found
that fills under data need an opacity, which `Ink` alone can't carry).

Coordinates (as built): path primitives are in world units mapped by
`PlotContext::transform()`, a `guiraffe_geometry::ViewTransform` (x in the axis's units,
y in the value range's units, or pixels when the plot has no range). `Line`, `Rect`,
`Text` and `Handle` stay in layer pixels. `plot::paint(commands, transform, background, p)` (uncached) takes the transform. `Stroke::glow` replaces Passage's hand-built
`PLOT_TRACE_GLOW` shadow stroke.

### Caching (as built)

`PlotSurface` keeps a cache (shared by its clones) with, per layer: last frame's
primitives, the `gpui::PaintRecord` they painted, and per path primitive its tessellated
paths with the scale and size they were built under.

- A layer whose primitives equal last frame's (pointer-equal `PathPoints` compare in
  O(1)) under the same bounds, transform and theme replays its record: no allocation.
- A changed layer paints again. A path primitive with the same geometry (points, baseline,
  width, glow; ink may differ) under the same scale and size is not tessellated: its kept
  paths are moved to where its anchor point now maps (`Path::translated`). So a pan (an
  origin change) tessellates nothing; a zoom rebuilds. Areas down to `Bottom`/`Top` also
  rebuild on a vertical pan.
- Polylines are stroked in chunks of `CHUNK` (1,024) segments sharing end points. When a
  polyline's points change under the same stroke, only chunks whose points differ are
  rebuilt: a 10,000-point trace with one changed point rebuilds one chunk.
- `PlotSurface::last_stats()` reports layers painted/replayed and paths built/reused.

## 3. Composition

An EQ editor = plot surface (log-frequency x via [viewport and axes](viewport-axes.md)) + an
`Area` for the response + `Polyline` per band + `Handle`s picked with
[`pick_nearest`](spatial-index.md) + [gestures](gesture.md) + [snap](snap.md) (value steps)
+ a [`LiveCell`](live-value.md) for the analyser trace in its own render-only layer.

```rust
let response = PathPoints::sample(20.0..20_000.0, 256, |hz| eq.gain_db(hz));
layer.push(Primitive::Area { trace: response.clone(), baseline: Baseline::Value(0.0), fill: Ink::Accent.alpha(0.2) });
layer.push(Primitive::Polyline { points: response, stroke: Stroke::trace(Ink::Accent) });
```

Rebuild `response` only when the EQ changes; the plot then replays the layer.

## 4. Cost model

- An unchanged layer: one paint-record replay, zero allocations (gate).
- A changed layer: one `Path` build per path primitive; point lists are not copied.
- Pan/zoom: paths rebuilt (tessellation), no point-list rebuild.
- Gate: a 4-layer plot with 4 x 2,048-point polylines, unchanged frame, zero allocations
  and no tessellation; changing one layer tessellates only that layer.

## 5. What it replaces

| Today | Becomes |
|---|---|
| `Primitive` (`crates/timeline/src/plot.rs:102`) | extended enum, `Text` takes `SharedString` |
| Passage `ui/shaping/mod.rs:180` (hand-built grid, stroke, glow, fill) | `Polyline`/`Area` with `Stroke { glow }` |
| Passage `ui/shaping/plane.rs:85` (`polyline`) | `Primitive::Polyline` |
| Passage `ui/shaping/plane.rs:129` (`freq_grid`) | log-frequency ticks from [axes](viewport-axes.md) |
| note_dope curves' own paths (`note_dope/curves.rs`) | DopeCurves (#237 quick win) |

## 6. Migration

`Text { text: String }` becomes `SharedString`: callers change `format!(..)` to `.into()`.
`Markers` holds `SharedString` labels. `plot::paint` takes a `ViewTransform` after the
bounds (pass `ViewTransform::IDENTITY` for pixel-space primitives, or
`PlotContext::transform()`). Matches on `Primitive` gain four variants. Passage's shaping editors move to the new primitives after the
plot gate lands; delete `plane::polyline` and the manual `PathBuilder` code.
