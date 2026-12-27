# Live layers: content that moves without rendering

A meter, a playhead, a transport position, a modulation ring: values that change many times a
second, inside a UI that does not. A **live layer** paints such a value over, under or inside
any element. A write to a source it watches repaints that layer alone. The host is not
rendered, nothing is laid out, and what lies under or over the layer keeps its paint.

A closure is enough for something simple:

```rust
use guiraffe_layout::{Decorate, Motion, live_paint};

let level: LiveCell<f32> = LiveCell::new(0.0, cx);       // the engine writes it, any thread
let read = level.clone();
let bar = live_paint(move |_, p| {
    let b = p.bounds();
    let color = p.theme().surfaces().text.to_hsla();
    p.paint_quad(fill(Bounds::new(b.origin, size(b.size.width * read.get(), b.size.height)), color));
    Motion::Settled
}, cx)
.with_source(&level, cx);                                // a write to `level` repaints it

div().child(content).with_overlay(&bar)                  // or .with_underlay(&bar), or .child(&bar)
```

For something with state, implement `LiveLayer`:

```rust
impl LiveLayer for Ring {
    fn watch(&self, sources: &mut Sources<'_>) { sources.add(&self.level); }
    fn paint(&mut self, f: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        self.shown = self.smoothing.step(self.shown, self.level.get(), f.dt());
        paint_ring(p, self.shown);
        Motion::moving_if(!self.settled())               // painted again next frame while moving
    }
}
let ring = live_layer(Ring::new(&level), cx);
ring.update(cx, |r| r.color = red());                    // change it and repaint it alone
```

- **`PaintContext`** (below) draws. **`LiveFrame`** says when: `time()` and `dt()` in seconds.
- **`Motion`** says whether anything still moves. A settled layer asks for no frames and costs
  nothing until the next write.
- **`LiveHandle`** is what you keep and place: `read`, `update`, `wake`, `watch`, `unwatch`.
  A layer stops watching when its last handle and element are gone.
- **Layers compose.** One layer can hold and paint others: `self.trace.paint(f, p)`,
  or with `&f.with_dt(0.)` to hold one still.
- **Hosts with more to say** give it to the frame: in a plot `f.plot()` has the axes
  (`PlotSurface::add_live_layer`, `LiveLayer<PlotFrame>`), in a tracks view `f.lanes()` the rows
  (`TracksView::add_live_layer`, `LiveLayer<TracksFrame>`). `live_layer_in` does it for your own
  hosts. The layer is written the same way.

**Text that changes** needs no layer of your own: `LiveText::new(&cell, |s| ..)` paints a
formatted value in the text style it is placed in.

```rust
let position = live_layer(LiveText::new(&seconds, |s| clock(s).into()).align(TextAlign::Right), cx);
div().w(px(90.)).h(px(20.)).child(&position)             // sized for the longest text
```

## Painting: `PaintContext`

Every custom painter in GUIraffe gets one `&mut PaintContext`: live layers, `Painter`, `Canvas`,
`ClipPainter`, `LanePainter`, the dope sheet's painters and `FillPaint`. It draws (`paint_quad`,
`paint_quad_batch`, `paint_path`, `paint_line`, `paint_text`, `paint_image`, `paint_svg`,
`with_content_mask`, `paint_layer`, `with_quarter_turn`) and it reads (`bounds`, `theme`,
`scale_factor`, `text_style`, `now`, `reduce_motion`, and any entity through `app()`).

It cannot notify, open a window, move the focus or change an entity: a painter only paints. State
changes belong in event handlers, store actions and `LiveHandle::update`. `p.at(bounds)` is the
same painter for a part of the area, which is how one painter hands its parts to others.

A live layer and a `PaintView` are drawn as one layer, which is what lets them move over other
content without redrawing it. Inside a layer things are drawn by kind: shadows, quads, paths,
then text and images. Where call order must win, such as a quad over a path, put what goes on
top in its own layer: `p.paint_layer(p.bounds(), |p| p.paint_quad(badge))`.

## Composing a meter

Three blocks show any live value: pure signal models, a live layer and a live readout. A
meter is a composition of them; so is a gain-reduction bar, a modulation ring or a scope's
peak line. `MeterBank` is the ready-made composition (its channels are these signal models,
its hover tooltip is a `LiveReadout`); compose your own when you want another look.

`MeterBank` paints its meters in its own view rather than in a `LiveLayer`, by measurement
(`bench/tests/allocator.rs`). Both repaint alone, one view for N meters, without rendering
the host. But a layer is a view nested in the bank's element (a decoration slot, its paint
layer and a region): a fed bank of one cost 34 allocations a frame on a layer against 16
as its own view, and many single meters are common (a meter per track header). A layer
that comes out the same shape each frame is also patched into last frame, and gpui-fast's
next idle draw then refuses a patch, so its cost alternates between frames. A bank that
owns its view is the cheaper, steadier composition for meters; a `LiveLayer` is the block
for a live paint on an element you do not own (a playhead over a list, a peak line over a
plot).

| Block | Where | What it does |
|---|---|---|
| `Smoothing` + `Smoother` | `guiraffe_core::signal` | eases toward a target in both directions and settles on it (a value display, automation) |
| `Ballistics` + `Envelope` | `guiraffe_core::signal` | peak follower: rises to a larger input at the attack rate, otherwise falls at the release rate |
| `PeakHold` + `Held` | `guiraffe_core::signal` | a peak held `hold_s`, then decaying |
| `ClipLatch` | `guiraffe_core::signal` | lights at a threshold, stays lit until `reset()` |
| `LiveLayer` | `guiraffe_layout` | paints over, under or inside any element, woken by the live sources it watches, repainting alone |
| `LiveText` | `guiraffe_components` | a live value as text, repainting alone |
| `LiveReadout` | `guiraffe_components::live_readout` | a tooltip of a live value on hover or keyboard focus, following it while shown |

The signal models are pure and `Copy`, anchored at the time of their last input: the
display at `now` depends only on the inputs and `now`, never on the frame rate. Each says
when it is `settled`. Non-finite input (NaN, ±inf) is ignored, so a bad sample never keeps
a meter animating (`ClipLatch` still lights on +inf), and a non-finite floor is taken as
`signal::SILENCE`. A layer that returns `Motion::Settled` stops asking
for frames and is idle until the next write.

A `LiveLayer` is one render-only view: a write to a watched `LiveCell`/`LiveRing`/
`LivePulse` repaints it alone, patched into last frame. The host does not render and
nothing is laid out again. One layer can paint any number of meters, so a mixer needs one
view per strip group, not one per meter. `.with_overlay(&layer)` and `.with_underlay(&layer)`
(`guiraffe_layout::Decorate`) are drawn at the element's bounds, under or over its
content whatever the call order, adding no layout. A layer or readout stops watching its
sources when its view is released.

## A meter strip from the blocks

```rust
use guiraffe_components::{LevelBarOptions, LevelColors, LevelReading, LiveReadout,
    LiveReadoutExt, paint_level_bar};
use guiraffe_layout::{Decorate, LiveFrame, LiveLayer, Motion, Sources, live_layer};
use guiraffe_core::signal::{Ballistics, ClipLatch, Envelope, Held, PeakHold};

struct Strip {
    cells: Vec<LiveCell<f32>>,                       // the engine writes dBFS, any thread
    seen: Vec<u64>,                                  // cell versions: a new one is fresh input
    models: Vec<(Envelope, Held, ClipLatch)>,
    bar: LevelBarOptions, ballistics: Ballistics, hold: PeakHold,
}

impl LiveLayer for Strip {
    fn watch(&self, sources: &mut Sources<'_>) {
        for cell in &self.cells { sources.add(cell); }   // one layer for every meter
    }
    fn paint(&mut self, f: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        let colors = LevelColors::resolve(p.theme(), &self.bar);
        let (now, floor) = (f.time(), self.bar.min);
        let mut moving = false;
        for (i, cell) in self.cells.iter().enumerate() {
            let (env, held, clip) = &mut self.models[i];
            if cell.version() != self.seen[i] {
                self.seen[i] = cell.version();
                let v = cell.get();
                *env = env.feed(v, now, floor, &self.ballistics);
                *held = held.feed(v, now, &self.hold);
                clip.feed(v);                           // true when it lights: raise an event
            }
            let bar = env.value(now, &self.ballistics);
            let tick = held.value(now, &self.hold).max(bar);
            moving |= !env.settled(now, floor, &self.ballistics)
                || !held.settled(now, floor, &self.hold);
            let lane = /* meter i's slice of p.bounds() */;
            paint_level_bar(&mut p.at(lane), &self.bar, &colors,
                LevelReading::new(bar).marker(tick).latched(clip.is_lit()));
        }
        Motion::moving_if(moving)                       // settled: idle, no more frames
    }
}

let layer = live_layer(strip, cx);

// Ballistics: 10 ms attack and 1.5 s release per 20 dB; hold 1 s, then 12 dB/s.
let ballistics = Ballistics::times(0.01, 1.5, 20.0);
let hold = PeakHold::new(1.0, 12.0);

// In the host's render (rendered once; the layer repaints alone):
div().id("strip").w(px(60.)).h_full().bg(well)
    .readout(&readout)            // hover readout
    .with_overlay(&layer)
```

The readout: `LiveReadout::cell(&cell, |db| format!("{db:.1} dB").into(), cx)` for a raw
value, or `LiveReadout::new(probe, format, cx).watch(&cell, cx)` to show what a painter
displays (its probe reads shared state; `Probe { moving: true }` keeps it following a
release while shown). The formatter runs only when the probed value changes. Show it on
keyboard focus with `.children(readout.when_focused(&focus, window))`.

Clip reset: `layer.update(cx, |strip| strip.reset_clips())` from your click handler changes the
layer's state and repaints it.

Targets that are not elements, such as an edge or a region painted on a canvas, use a hit
zone: `readout_zone(id, bounds, &readout)` is a transparent box over the region that shows
the readout on hover and lets clicks through to the parent. Place it where the pointer is
over the target and move it as the target changes (Flow's edge tooltips do this). An API that
asks its host for readouts of several value types takes `AnyReadout`
(`AnyReadout::from(&readout)`); `.readout(..)` accepts either.

`crates/components/tests/live_blocks.rs` is this recipe, tested and drawn as a golden.
