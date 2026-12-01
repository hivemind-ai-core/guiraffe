# Scope and spectrum

`guiraffe_timeline::{Scope, Spectrum}` draw an oscilloscope and a spectrum analyser from
[`LiveRing`](../design/blocks/live-value.md)s: one ring of samples per scope channel, one ring
of FFT magnitudes for a spectrum. The engine writes the rings from any one producer thread (the
audio callback included; atomics only), and GUIraffe's live publisher repaints the trace once
per display frame in which a ring changed. Only the trace view repaints. The grid, the labels, the control
and the host's own views are not rendered again, and a frame allocates nothing per sample or
per bin.

```rust,ignore
use guiraffe_core::live::LiveRing;
use guiraffe_timeline::{Scope, ScopeOptions, Spectrum, SpectrumOptions, Trigger};

// Once: a ring per channel twice the shown window, and one frame of FFT magnitudes.
let (left, right) = (LiveRing::new(8192, cx), LiveRing::new(8192, cx));
let scope = Scope::new(
    &[left.clone(), right.clone()],
    ScopeOptions::default().channels(2).window(4096).trigger(Trigger::RisingZero),
    cx,
);
let bins = LiveRing::new(2049, cx); // DC to Nyquist of a 4096-point FFT
let spectrum = Spectrum::new(&bins, SpectrumOptions::default().sample_rate(48_000.0), cx);

// Every block, on the audio or analyser thread: no `cx`, nothing to publish.
left.push_slice(block_left);
right.push_slice(block_right);
bins.replace(&magnitudes);
```

Both controls fill their parent and paint their own sunken well (`.background(false)` leaves
it to the host). Inks come from the theme: `Ink::Accent` for the trace by default, resolved
against the well so it clears 3:1 in both schemes.

## Scope

- Each pixel column shows the exact minimum and maximum of its share of the window
  (`scope::min_max_columns`). A window narrower than the plot draws a line through the samples,
  interpolated per column. Neighbouring columns are joined, NaN samples are gaps.
- `channels` lanes stack top to bottom, one per ring. `range` sets the values at the
  bottom and top of a lane; samples outside are clamped.
- `Trigger::RisingZero` starts the window at the latest rising zero crossing of the first
  channel that still leaves a full window, so give the rings about twice the window.
- A click freezes and unfreezes the trace (`ScopeEvent::Frozen { frozen, source }`). After
  `Scope::register`, the `toggle` and `activate` bus actions do the same, and the snapshot's
  `checked` is the frozen state. Host setters (`set_frozen`, `set_trigger`, `set_window`,
  `set_range`, `set_options`) need no window and emit nothing.

## Spectrum

- Input is linear magnitude bins from DC to Nyquist: bin `k` sits at
  `k · sample_rate / 2 / (bins − 1)` Hz. The host does the FFT.
- The x axis is logarithmic from `min_hz` (20 Hz) to `max_hz` (Nyquist by default), with decade
  or octave lines (`FrequencyTicks`). The y axis is dB from `floor_db` (−90) to `ceiling_db` (0).
  Labels use the shared value formatters (`100 Hz`, `1 kHz`, `-60 dB`).
- Each bin is smoothed with an attack and release time constant (`Smoothing`, instant attack and
  0.3 s release by default) and carries a held peak (`PeakHold`, 1 s then 20 dB/s). Both run on
  the executor's clock, so they look the same at any frame rate. The trace keeps animating on
  its own until it settles, and reduced motion turns both off.
- Columns average the bins of at least a `1/6`-octave band around them (`octave_fraction`) in
  power. Columns narrower than a bin interpolate between bins.
- A click resets the held peaks (`SpectrumEvent::PeaksReset { source }`), as do the
  `reset_peaks` and `activate` bus actions after `Spectrum::register`.

## Composing your own plot

`ScopeGrid` and `SpectrumGrid` are the grids as `PlotSurface` layers. `ScopeLayer` and
`SpectrumLayer` draw the trace as a plain `Layer` (the spectrum unsmoothed), so you can stack
markers or bands on the same plot. That plot is rebuilt whenever it repaints, so prefer the
controls for anything fed per block. The pure parts (`ScopeColumns`, `SpectrumState`,
`column_spans`, `fold_columns`, `Smoothing::step`, `PeakHold::step`) are public and allocate
only when the buffer or the width grows.
