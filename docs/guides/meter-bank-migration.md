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
