# Live blocks: compose a meter (#283)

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
| `LiveLayer` | `guiraffe_components::live_layer` | a paint closure over/under any element, woken by the live sources it watches, repainting alone |
| `LiveReadout` | `guiraffe_components::live_readout` | a tooltip of a live value on hover or keyboard focus, following it while shown |

The signal models are pure and `Copy`, anchored at the time of their last input: the
display at `now` depends only on the inputs and `now`, never on the frame rate. Each says
when it is `settled`. Non-finite input (NaN, ±inf) is ignored, so a bad sample never keeps
a meter animating (`ClipLatch` still lights on +inf), and a non-finite floor is taken as
`signal::SILENCE`. A layer whose closure returns `false` (nothing moving) stops asking
for frames and is idle until the next write.

A `LiveLayer` is one render-only view: a write to a watched `LiveCell`/`LiveRing`/
`LivePulse` repaints it alone, patched into last frame. The host does not render and
nothing is laid out again. One layer can paint any number of meters, so a mixer needs one
view per strip group, not one per meter. `.overlay(&layer)` and `.underlay(&layer)` use
`guiraffe_layout::Decorate`'s slots: drawn at the element's bounds, under or over its
content whatever the call order, adding no layout. A layer or readout stops watching its
sources when its view is released.

## A meter strip from the blocks

```rust
use guiraffe_components::{LevelBarOptions, LevelColors, LevelReading, LiveFrame, LiveLayer,
    LiveLayerExt, LiveReadout, LiveReadoutExt, paint_level_bar};
use guiraffe_core::signal::{Ballistics, ClipLatch, Envelope, Held, PeakHold};

struct Strip {
    cells: Vec<LiveCell<f32>>,                       // the engine writes dBFS, any thread
    seen: Vec<u64>,                                  // cell versions: a new one is fresh input
    models: Vec<(Envelope, Held, ClipLatch)>,
    bar: LevelBarOptions, ballistics: Ballistics, hold: PeakHold,
}

impl Strip {
    fn paint(&mut self, f: &LiveFrame, window: &mut Window, cx: &mut App) -> bool {
        let colors = LevelColors::resolve(GuiraffeTheme::global(cx), &self.bar);
        let floor = self.bar.min;
        let mut moving = false;
        for (i, cell) in self.cells.iter().enumerate() {
            let (env, held, clip) = &mut self.models[i];
            if cell.version() != self.seen[i] {
                self.seen[i] = cell.version();
                let v = cell.get();
                *env = env.feed(v, f.now, floor, &self.ballistics);
                *held = held.feed(v, f.now, &self.hold);
                clip.feed(v);                           // true when it lights: raise an event
            }
            let bar = env.value(f.now, &self.ballistics);
            let tick = held.value(f.now, &self.hold).max(bar);
            moving |= !env.settled(f.now, floor, &self.ballistics)
                || !held.settled(f.now, floor, &self.hold);
            let lane = /* meter i's slice of f.bounds */;
            paint_level_bar(lane, &self.bar, &colors,
                LevelReading::new(bar).marker(tick).latched(clip.is_lit()), window);
        }
        moving                                          // false: idle, no more frames
    }
}

// One layer for the whole strip, watching every cell.
let strip = Rc::new(RefCell::new(strip));
let mut layer = LiveLayer::new(move |f, w, cx| strip.borrow_mut().paint(f, w, cx), cx);
for cell in &cells { layer = layer.watch(cell, cx); }

// Ballistics: 10 ms attack and 1.5 s release per 20 dB; hold 1 s, then 12 dB/s.
let ballistics = Ballistics::times(0.01, 1.5, 20.0);
let hold = PeakHold::new(1.0, 12.0);

// In the host's render (rendered once; the layer repaints alone):
div().id("strip").w(px(60.)).h_full().bg(well)
    .readout(&readout)            // hover readout
    .overlay(&layer)
```

The readout: `LiveReadout::cell(&cell, |db| format!("{db:.1} dB").into(), cx)` for a raw
value, or `LiveReadout::new(probe, format, cx).watch(&cell, cx)` to show what a painter
displays (its probe reads shared state; `Probe { moving: true }` keeps it following a
release while shown). The formatter runs only when the probed value changes. Show it on
keyboard focus with `.children(readout.when_focused(&focus, window))`.

Clip reset: keep the latches where your click handler can reach them (an
`Rc<RefCell<..>>` shared with the painter), call `reset()`, then `layer.wake(cx)`.

Targets that are not elements, such as an edge or a region painted on a canvas, use a hit
zone: `readout_zone(id, bounds, &readout)` is a transparent box over the region that shows
the readout on hover and lets clicks through to the parent. Place it where the pointer is
over the target and move it as the target changes (Flow's edge tooltips do this). An API that
asks its host for readouts of several value types takes `AnyReadout`
(`AnyReadout::from(&readout)`); `.readout(..)` accepts either.

`crates/components/tests/live_blocks.rs` is this recipe, tested and drawn as a golden.
