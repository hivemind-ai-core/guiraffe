# Migrating to the one meter, MeterBank (0.3, #234)

`Meter` is gone. A single meter is a `MeterBank` of one; there are no aliases. Everything
a `Meter` did is an option on any bank:

```rust
use guiraffe_components::{MeterBank, MeterOptions, ScaleSide};

// Before: let meter = Meter::new(MeterOptions::stereo().with_lufs(), cx);
let meter = MeterBank::new(
    1,
    MeterOptions::stereo().with_lufs().with_scale(ScaleSide::End),
    cx,
);
let levels = meter.read(cx).level_cell(0); // Option<LiveCell<MeterLevels>>; Some for key 0
```

| `Meter` | `MeterBank` |
|---|---|
| `Meter::new(options, cx)` | `MeterBank::new(1, options, cx)` |
| `meter.read(cx).feed()` | `meter.read(cx).level_cell(0)` (an `Option`); or `MeterBank::level_cells(&meter, cx)` |
| `meter.read(cx).options()` | `meter.read(cx).options()` |
| `meter.read(cx).channel_states(cx)` | `meter.read(cx).channel_states(0)` (an `Option`) |
| `meter.read(cx).clipped(cx)` | `meter.read(cx).clipped(0)` |
| `meter.update(cx, \|m, cx\| m.reset_clip(cx))` | `meter.update(cx, \|m, cx\| m.reset_clip(None, cx))` (or `Some(0)`) |
| `Meter::register(&meter, path, window, cx)` | `MeterBank::register(..)`; bus kind `meter-bank`; `reset_clip` takes `null` or an index, and `activate` resets all |
| `Entity<Meter>` emitting `ClipReset` | `Entity<MeterBank>` emits the same `ClipReset` |
| Observe: `checked` = clipped | `checked` = any clipped; `selected` = the clipped indices |
| Ticks drawn whenever `options.ticks` is non-empty | Drawn only with `MeterOptions::scale` (`with_scale(ScaleSide::End)` puts them right of / below the bars, as `Meter` did) or `MeterBank::set_scale` |
| LUFS readout (`options.lufs`) | The same option, one readout per meter of the bank; with placed cells the host places `MeterBank::lufs_readout(i)` |
| A click anywhere on the bars resets the latch | A click in the meter's clip area (its top 12 px, or right end when horizontal) |

Since #253 a meter's input is a `LiveCell<MeterLevels>` written from any thread with `store`
(no `publish`), and its bars are general `LevelBar`s; see the 0.3.0 CHANGELOG for the
feed-to-cell migration.

A bank of one is cheaper per fed frame than `Meter` was: writing a level cell repaints the
bank's one view (a `Meter` repainted a bar view nested inside its own), and the scale and
LUFS readouts are views of their own that the bank places and never renders again. The
`meter-bars` debug selector is gone; `MeterBank::bars_bounds()` gives where the meters were
painted.

## Self-repainting meters for Passage (#283)

To build a meter with your own look, compose it from the live blocks instead
(`docs/guides/live-blocks.md`); `MeterBank` is the ready-made composition.

A `MeterBank` (one meter is a bank of one) already repaints only itself: a write to its
`LiveCell<MeterLevels>` repaints the bank's one view, each meter in its own paint layer,
and never renders the host. Replace one render-only wrapper view per `LevelBar` with one
bank per strip group (or `MeterBank::cells` to place its meters in your own strips):

```rust
let meters = MeterBank::keyed(track_ids, MeterOptions {
    ballistics: Ballistics::default()
        .with_times(0.01, 1.5)   // attack, release: seconds per 20 dB
        .with_hold(1.0, 12.0),   // hold 1 s, then fall 12 dB/s
    ..MeterOptions::stereo().fill()
}, cx);
meters.update(cx, |b, cx| b.set_readout(Some(Rc::new(|r: &MeterReadout| {
    format!("{} dB", readout_db(r.level[0])).into()
})), cx));
cx.subscribe(&meters, |_, _, e: &ClipLatched, _| { /* e.key clipped */ }).detach();
```

- No dB scale: leave `MeterOptions::scale` unset; the hover readout (on by default,
  `default_readout`) shows the value and peak, and follows it live without host renders.
- The release animates without input and then the bank goes idle (`is_animating()`).
- Clip: `ClipLatched { key }` when it lights; a click in its clip area,
  `reset_clip(Some(key))` or the `reset_clip` bus action resets it (`ClipReset`).
