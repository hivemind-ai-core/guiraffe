# Paths, fills and areas in PlotSurface (#243)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.
| Item | Status |
|---|---|
| `PlotSurface`, `Primitive::{Line, Rect, Text, Handle}`, `Ink` | EXISTS (`Text` holds `String` today; becomes `SharedString`) |
| `Polyline`, `Polygon`, `Area`, `Bezier`, `PathPoints`, `Stroke`, `Baseline`, layer paint cache | PLANNED (cache uses `PaintRecord`, IN PROGRESS on `danielytics/blk-canvas`) |

Status: **planned**. Part of [building blocks](../building-blocks.md).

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
    Polygon { points: PathPoints, fill: Option<Ink>, stroke: Option<Stroke> },
    /// Area between a trace and a baseline (`Baseline::Value(0.0)`, `Bottom`, `Top`),
    /// or between two traces (`Baseline::Trace(points)`).
    Area { trace: PathPoints, baseline: Baseline, fill: Ink },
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
pub struct Stroke { pub ink: Ink, pub width: StrokeWidth, pub glow: Option<Ink> }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StrokeWidth { Hairline, Trace, Bold }   // theme sizes, never raw pixels
#[derive(Clone, Debug, PartialEq)]
pub enum Baseline { Value(f64), Bottom, Top, Trace(PathPoints) }
```

`Ink` is unchanged (theme-resolved). `Stroke::glow` replaces Passage's hand-built
`PLOT_TRACE_GLOW` shadow stroke.

### Caching

A plot layer already has an identity (its index in the surface). The surface keeps, per
layer, the built `Path`s keyed by `(primitive index, PathPoints pointer, axes mapping,
bounds size)`. A layer whose primitives compare equal (pointer-equal `PathPoints`) to last
frame replays its paint record; a pan or zoom rebuilds paths but reuses the point lists.
With the cached canvas (#240) in place, the layer records its paint through
`gpui::PaintRecord` exactly as `CachedCanvas` buckets do (assumed API: `window.record_paint`
/ `window.replay_paint`, as on the `blk-canvas` branch), so an unchanged layer is a copy.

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
Everything else is additive. Passage's shaping editors move to the new primitives after the
plot gate lands; delete `plane::polyline` and the manual `PathBuilder` code.
