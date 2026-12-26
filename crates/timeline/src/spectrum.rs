//! Spectrum: magnitude bins on a log-frequency axis and a dB scale, smoothed per bin with an
//! optional peak-hold line, repainted per block without rebuilding its plot.
//!
//! The host does the FFT and writes one frame of linear magnitude bins (DC to Nyquist, so bin
//! `k` sits at `k · nyquist / (bins − 1)`) into a [`LiveRing`] with [`LiveRing::replace`],
//! from any one producer thread; GUIraffe's live publisher repaints the trace once per frame
//! in which it changed. Only the trace view repaints; the grid and its
//! labels (a [`PlotSurface`] with a [`SpectrumGrid`] layer) are not rebuilt. Bins are folded into
//! pixel columns by fractional-octave averaging ([`column_spans`], [`fold_columns`]), so the
//! dense top octaves do not alias and the sparse bottom ones interpolate.
//!
//! ```ignore
//! let bins = LiveRing::new(1025, cx);
//! let spectrum = Spectrum::new(&bins, SpectrumOptions::default().sample_rate(48_000.0), cx);
//! // every analysis frame, on the analyser thread:
//! bins.replace(&magnitudes);
//! ```
//!
//! A click resets the held peaks, as does the `reset_peaks` bus action once the spectrum is
//! registered ([`Spectrum::register`]). Smoothing and peak hold are functions of time (the
//! executor's clock), so they look the same at any frame rate; reduced motion turns them off.

use guiraffe_geometry::axis::{FrequencyTicks, LogFrequency, frequency_ticks};

use crate::{
    Axis,
    plot::{Ink, Layer, PlotContext, PlotSurface, Primitive},
    signal::line_runs,
};
use guiraffe_components::mapping::{Unit, ValueMap, ValueMapping as _};
use guiraffe_core::live::{LivePublisher, LiveRing};
use guiraffe_core::{
    FillPaint, GuiraffeTheme, Size, SurfaceKind,
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Source, names,
    },
    widget_value::Value,
};
use guiraffe_gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
    point, prelude::FluentBuilder, px, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

/// Decibels of a linear magnitude, never below `floor_db`. Zero, negative and NaN
/// magnitudes read as the floor.
pub fn magnitude_db(magnitude: f32, floor_db: f32) -> f32 {
    if magnitude > 0.0 {
        let db = 20.0 * magnitude.log10();
        if db.is_nan() {
            floor_db
        } else {
            db.max(floor_db)
        }
    } else {
        floor_db
    }
}

/// Hertz between neighbouring bins of `bins` bins from DC to Nyquist.
pub fn hz_per_bin(bins: usize, sample_rate: f32) -> f64 {
    f64::from(sample_rate) / 2.0 / bins.saturating_sub(1).max(1) as f64
}

/// The bins one pixel column reads: `first..=last`, or, when it is narrower than a bin
/// (`first > last`), the fractional bin `at` its centre to interpolate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BinSpan {
    pub first: usize,
    pub last: usize,
    pub at: f64,
}

impl BinSpan {
    pub fn is_interpolated(&self) -> bool {
        self.first > self.last
    }
}

/// The bins of each of `columns` pixel columns on `axis`, into `out` (cleared first; reuse it).
/// With `fraction = Some(n)` each column averages at least the `1/n`-octave band around its
/// centre frequency; it always covers its own pixel's frequencies, so no bin is skipped.
pub fn column_spans(
    axis: &LogFrequency,
    columns: usize,
    bins: usize,
    sample_rate: f32,
    fraction: Option<f32>,
    out: &mut Vec<BinSpan>,
) {
    out.clear();
    let per_bin = hz_per_bin(bins, sample_rate);
    let widen = fraction
        .filter(|n| n.is_finite() && *n > 0.0)
        .map(|n| 2f64.powf(1.0 / (2.0 * f64::from(n))));
    let top = bins.saturating_sub(1) as f64;
    for c in 0..columns {
        let (a, b) = (axis.hz(c as f64), axis.hz(c as f64 + 1.0));
        let centre = (a * b).sqrt();
        let (a, b) = match widen {
            Some(k) => (a.min(centre / k), b.max(centre * k)),
            None => (a, b),
        };
        let first = (a / per_bin).ceil().max(0.0);
        let last = (b / per_bin).floor().min(top);
        let at = centre / per_bin;
        out.push(if bins > 0 && first <= last {
            BinSpan {
                first: first as usize,
                last: last as usize,
                at,
            }
        } else {
            BinSpan {
                first: 1,
                last: 0,
                at,
            }
        });
    }
}

/// How a column combines the bins it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    /// The mean power, in dB: the level of a band.
    Power,
    /// The loudest bin: peaks.
    Max,
}

/// Fold dB `values` (one per bin) into one dB value per span. A span narrower than a bin
/// interpolates linearly in dB between its neighbours; a span past the last bin is NaN (a gap).
pub fn fold_columns(values: &[f32], spans: &[BinSpan], fold: Fold, out: &mut [f32]) {
    for (span, slot) in spans.iter().zip(out.iter_mut()) {
        let covered = if span.is_interpolated() {
            None
        } else {
            values.get(span.first..=span.last)
        };
        *slot = match covered {
            Some(bins) if !bins.is_empty() => match fold {
                Fold::Power => {
                    let sum: f32 = bins.iter().map(|db| 10f32.powf(db / 10.0)).sum();
                    10.0 * (sum / bins.len() as f32).log10()
                }
                Fold::Max => bins.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            },
            _ => interpolate(values, span.at),
        };
    }
}

fn interpolate(values: &[f32], at: f64) -> f32 {
    let last = values.len().saturating_sub(1) as f64;
    if values.is_empty() || !(0.0..=last).contains(&at) {
        return f32::NAN;
    }
    let i = at.floor() as usize;
    let t = (at - i as f64) as f32;
    let a = values.get(i).copied().unwrap_or(f32::NAN);
    match values.get(i + 1) {
        Some(b) if t > 0.0 => a + (b - a) * t,
        _ => a,
    }
}

/// Attack and release times, in seconds: the time constant of the exponential approach to a
/// higher or a lower reading. Zero follows at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smoothing {
    pub attack: f32,
    pub release: f32,
}

impl Default for Smoothing {
    fn default() -> Self {
        Self {
            attack: 0.0,
            release: 0.3,
        }
    }
}

impl Smoothing {
    /// No smoothing.
    pub const NONE: Self = Self {
        attack: 0.0,
        release: 0.0,
    };

    /// `current` after `dt` seconds of approaching `target`. A NaN target holds; a
    /// non-finite current jumps to the target.
    pub fn step(&self, current: f32, target: f32, dt: f32) -> f32 {
        if target.is_nan() {
            return current;
        }
        if !current.is_finite() {
            return target;
        }
        let tau = if target > current {
            self.attack
        } else {
            self.release
        };
        if tau.is_nan() || tau <= 0.0 {
            return target;
        }
        if dt.is_nan() || dt <= 0.0 {
            return current;
        }
        current + (target - current) * (1.0 - (-dt / tau).exp())
    }
}

/// How long a peak holds, in seconds, and how fast it then falls, in dB per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakHold {
    pub hold: f32,
    pub fall: f32,
}

impl Default for PeakHold {
    fn default() -> Self {
        Self {
            hold: 1.0,
            fall: 20.0,
        }
    }
}

impl PeakHold {
    /// A peak `held` seconds old after `dt` more seconds of `level`: `(peak, held)`. A level at
    /// or above the peak takes its place.
    pub fn step(&self, peak: f32, held: f32, level: f32, dt: f32) -> (f32, f32) {
        if level >= peak || !peak.is_finite() {
            return (level, 0.0);
        }
        let dt = dt.max(0.0);
        let age = held + dt;
        let falling = (age - self.hold.max(0.0)).clamp(0.0, dt);
        if falling > 0.0 {
            ((peak - self.fall.max(0.0) * falling).max(level), age)
        } else {
            (peak, age)
        }
    }
}

/// The dB step of the grid: the smallest of 1, 2, 3, 6, 10, 12, 20, 24, 30, 40, 60 and 120 dB
/// whose lines are at least `min_spacing` pixels apart.
pub fn db_step(range_db: f32, height: f32, min_spacing: f32) -> f32 {
    const STEPS: [f32; 12] = [
        1.0, 2.0, 3.0, 6.0, 10.0, 12.0, 20.0, 24.0, 30.0, 40.0, 60.0, 120.0,
    ];
    let per_db = height / range_db.max(f32::EPSILON);
    STEPS
        .into_iter()
        .find(|s| s * per_db >= min_spacing)
        .unwrap_or(120.0)
}

/// How a spectrum looks and reads its bins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumOptions {
    /// The rate the bins were analysed at, so bin `k` sits at `k · rate / 2 / (bins − 1)` Hz.
    pub sample_rate: f32,
    /// The left edge (20 Hz by default).
    pub min_hz: f32,
    /// The right edge, or `None` for Nyquist.
    pub max_hz: Option<f32>,
    /// The bottom of the scale; quieter bins read as the floor.
    pub floor_db: f32,
    pub ceiling_db: f32,
    pub ticks: FrequencyTicks,
    /// Frequency and dB labels (on by default).
    pub labels: bool,
    pub smoothing: Smoothing,
    /// A held-peak line above the level (on by default).
    pub peak_hold: Option<PeakHold>,
    /// Each column averages at least the `1/n`-octave band around it (`Some(6.0)` by default).
    pub octave_fraction: Option<f32>,
    /// The level line's ink (the theme's primary colour by default).
    pub ink: Ink,
    pub peak_ink: Ink,
    /// The surface the spectrum sits on: its well, and what inks are resolved against.
    pub surface: SurfaceKind,
    /// Paint the well (on by default).
    pub background: bool,
    /// A fill under the level line (none by default).
    pub fill: Option<SpectrumFill>,
}

/// The fill under a spectrum's level line: `ink` at `alpha` along the line, fading to
/// `alpha · fade` at the bottom (`fade` 1 is flat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumFill {
    pub ink: Ink,
    pub alpha: f32,
    pub fade: f32,
}

impl Default for SpectrumFill {
    fn default() -> Self {
        Self {
            ink: Ink::Accent,
            alpha: 0.35,
            fade: 0.15,
        }
    }
}

impl SpectrumFill {
    /// A flat fill of `ink` at `alpha`.
    pub fn flat(ink: Ink, alpha: f32) -> Self {
        Self {
            ink,
            alpha,
            fade: 1.0,
        }
    }
}

impl Default for SpectrumOptions {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            min_hz: 20.0,
            max_hz: None,
            floor_db: -90.0,
            ceiling_db: 0.0,
            ticks: FrequencyTicks::Decades,
            labels: true,
            smoothing: Smoothing::default(),
            peak_hold: Some(PeakHold::default()),
            octave_fraction: Some(6.0),
            ink: Ink::Accent,
            peak_ink: Ink::Dimmed,
            surface: SurfaceKind::Sunken,
            background: true,
            fill: None,
        }
    }
}

impl SpectrumOptions {
    pub fn sample_rate(mut self, rate: f32) -> Self {
        self.sample_rate = rate;
        self
    }
    pub fn frequencies(mut self, min_hz: f32, max_hz: Option<f32>) -> Self {
        self.min_hz = min_hz;
        self.max_hz = max_hz;
        self
    }
    pub fn range(mut self, floor_db: f32, ceiling_db: f32) -> Self {
        self.floor_db = floor_db;
        self.ceiling_db = ceiling_db;
        self
    }
    pub fn ticks(mut self, ticks: FrequencyTicks) -> Self {
        self.ticks = ticks;
        self
    }
    pub fn labels(mut self, labels: bool) -> Self {
        self.labels = labels;
        self
    }
    pub fn smoothing(mut self, smoothing: Smoothing) -> Self {
        self.smoothing = smoothing;
        self
    }
    pub fn peak_hold(mut self, hold: Option<PeakHold>) -> Self {
        self.peak_hold = hold;
        self
    }
    pub fn octave_fraction(mut self, fraction: Option<f32>) -> Self {
        self.octave_fraction = fraction;
        self
    }
    pub fn ink(mut self, ink: Ink) -> Self {
        self.ink = ink;
        self
    }
    pub fn surface(mut self, surface: SurfaceKind) -> Self {
        self.surface = surface;
        self
    }
    pub fn background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }
    pub fn fill(mut self, fill: Option<SpectrumFill>) -> Self {
        self.fill = fill;
        self
    }
    pub fn peak_ink(mut self, ink: Ink) -> Self {
        self.peak_ink = ink;
        self
    }

    /// The options with bad values clamped: a positive rate, `min_hz` below Nyquist, a floor
    /// below the ceiling.
    pub fn sanitized(mut self) -> Self {
        let rate_ok = self.sample_rate.is_finite() && self.sample_rate > 0.0;
        let range_ok = self.floor_db.is_finite()
            && self.ceiling_db.is_finite()
            && self.ceiling_db > self.floor_db;
        debug_assert!(rate_ok && range_ok, "bad spectrum options: {self:?}");
        if !rate_ok {
            self.sample_rate = 48_000.0;
        }
        if !range_ok {
            (self.floor_db, self.ceiling_db) = (-90.0, 0.0);
        }
        let nyquist = self.sample_rate / 2.0;
        if !(self.min_hz > 0.0 && self.min_hz < nyquist) {
            self.min_hz = 20f32.min(nyquist / 2.0);
        }
        self.max_hz = self.max_hz.filter(|hz| hz.is_finite() && *hz > self.min_hz);
        self
    }

    /// The axis across `width` pixels.
    pub fn axis(&self, width: f64) -> LogFrequency {
        let hi = self.max_hz.unwrap_or(self.sample_rate / 2.0);
        LogFrequency::new(f64::from(self.min_hz), f64::from(hi), width)
    }

    /// The `y` of `db` in a plot `height` tall (clamped to the plot).
    pub fn y(&self, db: f32, height: f32) -> f32 {
        let t = (self.ceiling_db - db) / (self.ceiling_db - self.floor_db);
        if t.is_nan() {
            height
        } else {
            t.clamp(0.0, 1.0) * height
        }
    }

    fn grid(&self) -> SpectrumGrid {
        let axis = self.axis(1.0);
        SpectrumGrid {
            min_hz: axis.lo,
            max_hz: axis.hi,
            floor_db: self.floor_db,
            ceiling_db: self.ceiling_db,
            ticks: self.ticks,
            labels: self.labels,
        }
    }
}

/// The spectrum grid: frequency lines (decades or octaves), dB lines, and their labels
/// formatted by the shared value formatters (`100 Hz`, `1 kHz`, `-60 dB`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumGrid {
    pub min_hz: f64,
    pub max_hz: f64,
    pub floor_db: f32,
    pub ceiling_db: f32,
    pub ticks: FrequencyTicks,
    pub labels: bool,
}

/// Label metrics of the plot's 11 px text: an estimated advance per character, and the line.
const CHAR_W: f64 = 6.5;
const LINE_H: f64 = 16.0;

impl Layer for SpectrumGrid {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        let (w, h) = (p.x.width, p.height);
        let axis = LogFrequency::new(self.min_hz, self.max_hz, w);
        let mut ticks = Vec::new();
        frequency_ticks(axis.lo, axis.hi, self.ticks, &mut ticks);
        let hertz = ValueMap::new(1.0, 1e6).unit(Unit::Hertz);
        let mut label_end = f64::NEG_INFINITY;
        for (hz, major) in ticks {
            let x = axis.x(hz).round();
            out.push(Primitive::Line {
                from: (x, 0.),
                to: (x, h),
                ink: if major { Ink::Border } else { Ink::Minor },
            });
            if self.labels && major && h >= 2.0 * LINE_H {
                let text = hertz.format(hz);
                let width = text.len() as f64 * CHAR_W;
                if x + 3. > label_end + 6. && x + 3. + width <= w {
                    label_end = x + 3. + width;
                    out.push(Primitive::Text {
                        x: x + 3.,
                        y: h - LINE_H,
                        text: text.into(),
                        ink: Ink::Dimmed,
                    });
                }
            }
        }
        let range = self.ceiling_db - self.floor_db;
        if range.is_nan() || range <= 0.0 || h <= 0.0 {
            return;
        }
        let step = db_step(range, h as f32, 24.0);
        let decibels = ValueMap::new(-1000.0, 1000.0)
            .unit(Unit::Decibels)
            .decimals(0);
        let mut db = (self.ceiling_db / step).floor() * step;
        // Lines below the ceiling, above the floor.
        while db > self.floor_db {
            let y = (f64::from((self.ceiling_db - db) / range) * h).round();
            if y > 0.0 {
                out.push(Primitive::Line {
                    from: (0., y),
                    to: (w, y),
                    ink: Ink::Minor,
                });
            }
            if self.labels && y + LINE_H <= h - LINE_H {
                out.push(Primitive::Text {
                    x: 3.,
                    y: y + 1.,
                    text: decibels.format(f64::from(db)).into(),
                    ink: Ink::Dimmed,
                });
            }
            db -= step;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SpanKey {
    columns: usize,
    bins: usize,
    rate: u32,
    lo: u64,
    hi: u64,
    fraction: Option<u32>,
}

/// A spectrum's state and working storage, reused frame to frame: each bin's level, smoothed
/// level and held peak, and the per-column fold. Allocates only when the bin count or the width
/// grows.
#[derive(Debug, Default)]
pub struct SpectrumState {
    raw: Vec<f32>,
    levels: Vec<f32>,
    smoothed: Vec<f32>,
    peaks: Vec<f32>,
    held: Vec<f32>,
    bins: usize,
    version: Option<(u64, usize)>,
    spans: Vec<BinSpan>,
    key: Option<SpanKey>,
    level_columns: Vec<f32>,
    peak_columns: Vec<f32>,
}

/// Readings closer than this are at rest.
const SETTLED_DB: f32 = 0.05;

impl SpectrumState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take the ring's bins when they changed, then move the smoothing and the peaks on by
    /// `dt` seconds. Returns whether anything is still moving (the caller keeps animating).
    pub fn advance(&mut self, bins: &LiveRing<f32>, options: &SpectrumOptions, dt: f32) -> bool {
        let capacity = bins.capacity();
        self.advance_with(
            capacity,
            (bins.written(), bins.len()),
            |out| bins.latest_into(capacity, out),
            options,
            dt,
        )
    }

    /// [`SpectrumState::advance`] over any source: `version` changes whenever the bins do,
    /// and `read(out)` fills `out` with up to `capacity` bins, DC first.
    pub fn advance_with(
        &mut self,
        capacity: usize,
        version: (u64, usize),
        read: impl FnOnce(&mut Vec<f32>),
        options: &SpectrumOptions,
        dt: f32,
    ) -> bool {
        let floor = options.floor_db;
        if self.raw.len() != capacity {
            self.raw.resize(capacity, 0.0);
            for v in [&mut self.levels, &mut self.smoothed, &mut self.peaks] {
                v.clear();
                v.resize(capacity, floor);
            }
            self.held.clear();
            self.held.resize(capacity, 0.0);
            self.version = None;
        }
        if self.version != Some(version) {
            self.version = Some(version);
            read(&mut self.raw);
            self.bins = self.raw.len().min(capacity);
            self.raw.resize(capacity, 0.0);
            for (i, (level, raw)) in self.levels.iter_mut().zip(&self.raw).enumerate() {
                *level = if i < self.bins {
                    magnitude_db(*raw, floor)
                } else {
                    floor
                };
            }
        }
        let mut moving = false;
        for (((level, smoothed), peak), held) in self
            .levels
            .iter()
            .zip(self.smoothed.iter_mut())
            .zip(self.peaks.iter_mut())
            .zip(self.held.iter_mut())
            .take(self.bins)
        {
            *smoothed = options.smoothing.step(*smoothed, *level, dt);
            moving |= (*smoothed - level).abs() > SETTLED_DB;
            match options.peak_hold {
                Some(hold) => {
                    (*peak, *held) = hold.step(*peak, *held, *level, dt);
                    moving |= *peak > level + SETTLED_DB;
                }
                None => (*peak, *held) = (*level, 0.0),
            }
        }
        moving
    }

    /// The bins of the last frame.
    pub fn bins(&self) -> usize {
        self.bins
    }

    /// Each bin's level, in dB, as of the last frame.
    pub fn levels(&self) -> &[f32] {
        self.levels.get(..self.bins).unwrap_or_default()
    }

    /// Each bin's smoothed level, in dB.
    pub fn smoothed(&self) -> &[f32] {
        self.smoothed.get(..self.bins).unwrap_or_default()
    }

    /// Each bin's held peak, in dB.
    pub fn peaks(&self) -> &[f32] {
        self.peaks.get(..self.bins).unwrap_or_default()
    }

    /// Drop the held peaks to the current levels. Returns whether any was held.
    pub fn reset_peaks(&mut self) -> bool {
        let mut any = false;
        for ((peak, held), level) in self.peaks.iter_mut().zip(&mut self.held).zip(&self.levels) {
            any |= *peak > level + SETTLED_DB;
            (*peak, *held) = (*level, 0.0);
        }
        any
    }

    /// Fold the smoothed levels and the peaks into `width` columns: `(levels, peaks)` in dB,
    /// peaks NaN without peak hold.
    pub fn fold(&mut self, options: &SpectrumOptions, width: usize) -> (&[f32], &[f32]) {
        let axis = options.axis(width as f64);
        let key = SpanKey {
            columns: width,
            bins: self.bins,
            rate: options.sample_rate.to_bits(),
            lo: axis.lo.to_bits(),
            hi: axis.hi.to_bits(),
            fraction: options.octave_fraction.map(f32::to_bits),
        };
        if self.key != Some(key) {
            column_spans(
                &axis,
                width,
                self.bins,
                options.sample_rate,
                options.octave_fraction,
                &mut self.spans,
            );
            self.key = Some(key);
        }
        self.level_columns.resize(width, f32::NAN);
        self.peak_columns.resize(width, f32::NAN);
        let bins = self.bins;
        fold_columns(
            self.smoothed.get(..bins).unwrap_or_default(),
            &self.spans,
            Fold::Power,
            &mut self.level_columns,
        );
        if options.peak_hold.is_some() {
            fold_columns(
                self.peaks.get(..bins).unwrap_or_default(),
                &self.spans,
                Fold::Max,
                &mut self.peak_columns,
            );
            // A peak on the floor is no peak: the level line already draws it.
            let floor = options.floor_db + SETTLED_DB;
            for peak in &mut self.peak_columns {
                if *peak <= floor {
                    *peak = f32::NAN;
                }
            }
        } else {
            self.peak_columns.fill(f32::NAN);
        }
        (&self.level_columns, &self.peak_columns)
    }
}

/// The level line as a plain [`Layer`], for a host composing its own [`PlotSurface`]: reads the
/// bins at prepaint and draws the folded bins unsmoothed (smoothing and peak hold carry state
/// across frames; [`Spectrum`] does both and repaints the trace alone).
pub struct SpectrumLayer {
    bins: LiveRing<f32>,
    options: SpectrumOptions,
    state: RefCell<SpectrumState>,
}

impl SpectrumLayer {
    pub fn new(bins: &LiveRing<f32>, options: SpectrumOptions) -> Self {
        Self {
            bins: bins.clone(),
            options: options
                .sanitized()
                .smoothing(Smoothing::NONE)
                .peak_hold(None),
            state: RefCell::default(),
        }
    }
}

impl Layer for SpectrumLayer {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        state.advance(&self.bins, &self.options, 0.0);
        let height = p.height as f32;
        let (levels, _) = state.fold(&self.options, p.x.width.max(0.) as usize);
        let ink = self.options.ink;
        line_runs(
            levels,
            |db| self.options.y(db, height),
            |c, top, h| {
                out.push(Primitive::Rect {
                    x: c as f64,
                    y: f64::from(top),
                    w: 1.,
                    h: f64::from(h),
                    ink,
                })
            },
        );
    }
}

/// Emitted when a user resets the held peaks (a click or the `reset_peaks` action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpectrumEvent {
    PeaksReset { source: Source },
}

/// The bus action that resets a spectrum's held peaks.
pub const RESET_PEAKS: &str = "reset_peaks";

/// The erased `reset_peaks` action.
pub fn reset_peaks_action() -> Action {
    Action {
        name: SharedString::new_static(RESET_PEAKS),
        payload: Value::Null,
    }
}

struct TraceShared {
    options: Cell<SpectrumOptions>,
    renders: Cell<usize>,
}

/// The trace: the only part of a spectrum that renders per frame.
struct SpectrumTrace {
    bins: LiveRing<f32>,
    shared: Rc<TraceShared>,
    state: Rc<RefCell<SpectrumState>>,
    last: Option<Instant>,
    colors: Option<(GuiraffeTheme, TraceInks, TraceColors)>,
}

/// The line ink, the peak ink, the surface they were resolved on and the fill.
type TraceInks = (Ink, Ink, SurfaceKind, Option<SpectrumFill>);

/// A trace's resolved colours.
#[derive(Debug, Clone, Copy)]
struct TraceColors {
    line: Hsla,
    peak: Hsla,
    /// The fill along the line and at the bottom.
    fill: Option<(Hsla, Hsla)>,
}

impl TraceColors {
    fn resolve(
        options: &SpectrumOptions,
        theme: &GuiraffeTheme,
        surface: guiraffe_core::Rgb,
    ) -> Self {
        let fill = options.fill.map(|f| {
            let mut top = f.ink.resolve(theme, surface).to_hsla();
            let alpha = if f.alpha.is_finite() {
                f.alpha.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let fade = if f.fade.is_finite() {
                f.fade.clamp(0.0, 1.0)
            } else {
                1.0
            };
            top.a = alpha;
            let mut bottom = top;
            bottom.a = alpha * fade;
            (top, bottom)
        });
        Self {
            line: options.ink.resolve(theme, surface).to_hsla(),
            peak: options.peak_ink.resolve(theme, surface).to_hsla(),
            fill,
        }
    }
}

/// The folded columns a trace paints, in dB (NaN is a gap): the fill, the level line and the
/// peak line.
struct TraceColumns<'a> {
    fill: &'a [f32],
    levels: &'a [f32],
    peaks: &'a [f32],
}

/// Paints a trace's columns in a plot `height` tall at `origin`: the fill (one quad per
/// column, down to the bottom), then the peak line and the level line as 1 px column runs.
fn paint_trace(
    options: &SpectrumOptions,
    colors: &TraceColors,
    origin: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    height: f32,
    columns: TraceColumns<'_>,
    window: &mut Window,
) {
    if let Some((top, bottom)) = colors.fill {
        for (c, db) in columns.fill.iter().enumerate() {
            if !db.is_finite() {
                continue;
            }
            let y = options.y(*db, height);
            if y >= height {
                continue;
            }
            let bounds = guiraffe_gpui::Bounds::new(
                point(origin.x + px(c as f32), origin.y + px(y)),
                size(px(1.0), px(height - y)),
            );
            if top == bottom {
                window.paint_quad(guiraffe_gpui::fill(bounds, top));
            } else {
                // Faded by depth from the plot's top, so neighbouring columns agree.
                let t = |y: f32| if height > 0.0 { y / height } else { 0.0 };
                let mix = |k: f32| {
                    let mut c = top;
                    c.a = top.a + (bottom.a - top.a) * k;
                    c
                };
                window.paint_quad(guiraffe_gpui::fill(
                    bounds,
                    guiraffe_gpui::linear_gradient(
                        180.,
                        guiraffe_gpui::linear_color_stop(mix(t(y)), 0.),
                        guiraffe_gpui::linear_color_stop(bottom, 1.),
                    ),
                ));
            }
        }
    }
    for (values, color) in [(columns.peaks, colors.peak), (columns.levels, colors.line)] {
        line_runs(
            values,
            |db| options.y(db, height),
            |c, top, h| {
                window.paint_quad(guiraffe_gpui::fill(
                    guiraffe_gpui::Bounds::new(
                        point(origin.x + px(c as f32), origin.y + px(top)),
                        size(px(1.0), px(h)),
                    ),
                    color,
                ));
            },
        );
    }
}

/// Time steps longer than this (a hidden window, a stalled host) are cut short, so smoothing
/// resumes where it was instead of jumping.
const MAX_STEP: f32 = 0.25;

impl Render for SpectrumTrace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        LivePublisher::ensure_attached(window, cx);
        let shared = self.shared.clone();
        shared.renders.set(shared.renders.get() + 1);
        let options = shared.options.get();
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let dt = if reduce {
            f32::INFINITY
        } else {
            self.last
                .map(|last| {
                    now.saturating_duration_since(last)
                        .as_secs_f32()
                        .min(MAX_STEP)
                })
                .unwrap_or(0.0)
        };
        self.last = Some(now);
        let moving = self
            .state
            .try_borrow_mut()
            .is_ok_and(|mut state| state.advance(&self.bins, &options, dt));
        if moving && !reduce {
            window.request_animation_frame();
        }
        let theme = GuiraffeTheme::global(cx);
        let inks = (options.ink, options.peak_ink, options.surface, options.fill);
        let colors = match &self.colors {
            Some((seen, seen_inks, colors)) if seen == theme && *seen_inks == inks => *colors,
            _ => {
                let colors =
                    TraceColors::resolve(&options, theme, theme.surfaces().of(options.surface));
                self.colors = Some((theme.clone(), inks, colors));
                colors
            }
        };
        let state = self.state.clone();
        FillPaint::new(
            move |bounds: guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>,
                  window: &mut Window,
                  _: &mut App| {
                let Ok(mut state) = state.try_borrow_mut() else {
                    return;
                };
                let width = f32::from(bounds.size.width).max(0.0) as usize;
                let height = f32::from(bounds.size.height);
                let origin = bounds.origin;
                let (levels, peaks) = state.fold(&options, width);
                paint_trace(
                    &options,
                    &colors,
                    origin,
                    height,
                    TraceColumns {
                        fill: levels,
                        levels,
                        peaks,
                    },
                    window,
                );
            },
        )
    }
}

/// A spectrum analyser display over a [`LiveRing`] of magnitude bins. Renders once; its trace
/// repaints alone, once per frame in which the bins changed and while smoothing or peaks are
/// still moving. Fills its parent.
pub struct Spectrum {
    bins: LiveRing<f32>,
    shared: Rc<TraceShared>,
    state: Rc<RefCell<SpectrumState>>,
    trace: Entity<SpectrumTrace>,
    id: Option<ControlId>,
}

impl EventEmitter<SpectrumEvent> for Spectrum {}

impl Spectrum {
    /// A spectrum over `bins` (one frame of magnitudes, DC to Nyquist, written with
    /// [`LiveRing::replace`]; give it a capacity of the bin count).
    pub fn new(bins: &LiveRing<f32>, options: SpectrumOptions, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let shared = Rc::new(TraceShared {
                options: Cell::new(options.sanitized()),
                renders: Cell::new(0),
            });
            let state = Rc::new(RefCell::new(SpectrumState::new()));
            let trace = cx.new(|_| SpectrumTrace {
                bins: bins.clone(),
                shared: shared.clone(),
                state: state.clone(),
                last: None,
                colors: None,
            });
            let trace_id = trace.entity_id();
            bins.watch(trace_id, cx);
            let ring = bins.clone();
            guiraffe_gpui::App::observe_release(cx, &trace, move |_, cx| {
                ring.unwatch(trace_id, cx)
            })
            .detach();
            Self {
                bins: bins.clone(),
                shared,
                state,
                trace,
                id: None,
            }
        })
    }

    /// The bins' ring.
    pub fn bins(&self) -> &LiveRing<f32> {
        &self.bins
    }

    pub fn options(&self) -> SpectrumOptions {
        self.shared.options.get()
    }

    /// Each bin's smoothed level and held peak, in dB, as of the last repaint.
    pub fn readings<R>(&self, read: impl FnOnce(&[f32], &[f32]) -> R) -> Option<R> {
        let state = self.state.try_borrow().ok()?;
        Some(read(state.smoothed(), state.peaks()))
    }

    /// The trace view's id: the view the bins repaint.
    pub fn trace_id(&self) -> EntityId {
        self.trace.entity_id()
    }

    /// Times the trace has rendered (render-count tests).
    pub fn trace_renders(&self) -> usize {
        self.shared.renders.get()
    }

    /// Host write: every option. Repaints the trace, and the grid when it changed. Needs no
    /// window.
    pub fn set_options(&mut self, options: SpectrumOptions, cx: &mut Context<Self>) {
        let options = options.sanitized();
        let old = self.shared.options.replace(options);
        if old == options {
            return;
        }
        guiraffe_gpui::App::notify(cx, self.trace.entity_id());
        if (old.grid(), old.surface, old.background)
            != (options.grid(), options.surface, options.background)
        {
            cx.notify();
        }
    }

    pub fn set_sample_rate(&mut self, rate: f32, cx: &mut Context<Self>) {
        self.set_options(self.options().sample_rate(rate), cx);
    }

    pub fn set_range(&mut self, floor_db: f32, ceiling_db: f32, cx: &mut Context<Self>) {
        self.set_options(self.options().range(floor_db, ceiling_db), cx);
    }

    pub fn set_smoothing(&mut self, smoothing: Smoothing, cx: &mut Context<Self>) {
        self.set_options(self.options().smoothing(smoothing), cx);
    }

    pub fn set_peak_hold(&mut self, hold: Option<PeakHold>, cx: &mut Context<Self>) {
        self.set_options(self.options().peak_hold(hold), cx);
    }

    /// User action: drop the held peaks, emitting [`SpectrumEvent::PeaksReset`] tagged with the
    /// bus dispatch's source (`Host` outside one) when any was held.
    pub fn reset_peaks(&mut self, cx: &mut Context<Self>) -> bool {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        self.reset_from(source, cx)
    }

    fn reset_from(&mut self, source: Source, cx: &mut Context<Self>) -> bool {
        let reset = self
            .state
            .try_borrow_mut()
            .is_ok_and(|mut state| state.reset_peaks());
        if reset {
            guiraffe_gpui::App::notify(cx, self.trace.entity_id());
            cx.emit(SpectrumEvent::PeaksReset { source });
        }
        reset
    }

    /// Register on the window's action bus at `path`: `reset_peaks` (or `activate`) then
    /// resets the peaks from shortcuts, scripts or MCP, and a click goes through the bus too.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register_in(path, view, "spectrum", Capabilities::ACTIVATE, window, cx);
        view.update(cx, |s, _| s.id = Some(id));
        id
    }

    fn route_reset(owner: &WeakEntity<Self>, source: Source, window: &mut Window, cx: &mut App) {
        let Some(spectrum) = owner.upgrade() else {
            return;
        };
        match spectrum.read(cx).id {
            Some(id) => {
                ActionBus::dispatch_in(id, &reset_peaks_action(), source, window, cx).ok();
            }
            None => {
                spectrum.update(cx, |s, cx| s.reset_from(source, cx));
            }
        }
    }
}

impl Observe for Spectrum {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot::default()
    }
}

impl Drive for Spectrum {
    type Action = ();
    type Output = ();
    fn decode(action: &Action) -> Result<(), ActionError> {
        match action.name.as_ref() {
            RESET_PEAKS | names::ACTIVATE => Ok(()),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(&mut self, (): (), cx: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
        self.reset_peaks(cx);
        Ok(())
    }
}

impl Render for Spectrum {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.options();
        let theme = GuiraffeTheme::global(cx).clone();
        let well = theme.surfaces().of(options.surface).to_hsla();
        let mut plot = PlotSurface::new(Axis::new(0., 1., 1.));
        plot.surface = options.surface;
        plot.add_layer(options.grid());
        let owner = cx.weak_entity();
        div()
            .id("spectrum")
            .debug_selector(|| "spectrum".into())
            .relative()
            .size_full()
            .cursor_pointer()
            .when(options.background, |d| {
                d.bg(well).rounded(px(Size::Sm.radius()))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                Spectrum::route_reset(&owner, Source::Pointer, window, cx);
            })
            .child(plot.element(theme, false, 1., 0.))
            .child(self.trace.clone())
    }
}

/// A spectrum as a [live layer](crate::plot::LiveLayer) of a frequency plot
/// ([`crate::plot::frequency`]): behind a response curve, on the plot's own log-frequency x,
/// repainting alone once per frame in which the bins changed and while smoothing or peaks
/// still move. It draws no grid (give the plot a [`FrequencyGrid`](crate::plot::FrequencyGrid)).
///
/// It reads `bins` as [`Spectrum`] does, with the options' smoothing, peak hold, fill and
/// inks. The plot's visible frequencies set its columns; its dB scale is its own
/// (`floor_db..ceiling_db` over the plot's height), independent of the plot's gain range.
/// `ticks`, `labels`, `surface` and `background` are the standalone view's and are not used.
///
/// With [`LiveSpectrumLayer::with_pre`] it shows a pre/post pair: the pre spectrum as the
/// fill, the post spectrum (`bins`) as the line and peaks.
pub struct LiveSpectrumLayer {
    bins: LiveRing<f32>,
    options: SpectrumOptions,
    state: SpectrumState,
    pre: Option<(LiveRing<f32>, SpectrumState)>,
}

impl LiveSpectrumLayer {
    pub fn new(bins: &LiveRing<f32>, options: SpectrumOptions) -> Self {
        Self {
            bins: bins.clone(),
            options: options.sanitized(),
            state: SpectrumState::new(),
            pre: None,
        }
    }

    /// Also shows `pre` (the spectrum before processing) as the fill, with the line and the
    /// peaks from the post spectrum. Without a [`SpectrumOptions::fill`] the pre fill is
    /// [`SpectrumFill::default`] in the peak ink.
    pub fn with_pre(mut self, pre: &LiveRing<f32>) -> Self {
        self.pre = Some((pre.clone(), SpectrumState::new()));
        self
    }

    pub fn options(&self) -> SpectrumOptions {
        self.options
    }

    /// Takes new options (through [`LiveHandle::update`](crate::plot::LiveHandle::update), which
    /// repaints it).
    pub fn set_options(&mut self, options: SpectrumOptions) {
        self.options = options.sanitized();
    }

    /// Drops the held peaks to the current levels. Returns whether any was held.
    pub fn reset_peaks(&mut self) -> bool {
        self.state.reset_peaks()
    }

    /// The post spectrum's state (levels, smoothed levels, peaks).
    pub fn state(&self) -> &SpectrumState {
        &self.state
    }

    /// The options folding columns over `lo..hi` hertz.
    fn view_options(&self, lo: f64, hi: f64) -> SpectrumOptions {
        self.options.frequencies(lo as f32, Some(hi as f32))
    }
}

impl crate::plot::LiveLayer for LiveSpectrumLayer {
    fn watch(&self, view: EntityId, cx: &mut App) {
        self.bins.watch(view, cx);
        if let Some((pre, _)) = &self.pre {
            pre.watch(view, cx);
        }
    }

    fn unwatch(&self, view: EntityId, cx: &mut App) {
        self.bins.unwatch(view, cx);
        if let Some((pre, _)) = &self.pre {
            pre.unwatch(view, cx);
        }
    }

    fn paint(
        &mut self,
        frame: &crate::plot::LiveFrame<'_>,
        window: &mut Window,
        _: &mut App,
    ) -> bool {
        use crate::plot::frequency::x_to_hz;
        let p = &frame.plot;
        let (lo, hi) = (x_to_hz(p.x.start), x_to_hz(p.x.end()));
        let view = self.view_options(lo, hi);
        let options = self.options;
        let mut moving = self.state.advance(&self.bins, &options, frame.dt);
        let pre_options = options.peak_hold(None);
        if let Some((ring, state)) = &mut self.pre {
            moving |= state.advance(ring, &pre_options, frame.dt);
        }
        let width = p.x.width.max(0.) as usize;
        let height = p.height as f32;
        let mut colors = TraceColors::resolve(&options, frame.theme, frame.background);
        let (levels, peaks) = self.state.fold(&view, width);
        let fill = match &mut self.pre {
            Some((_, state)) => {
                if colors.fill.is_none() {
                    let pre_fill = SpectrumFill {
                        ink: options.peak_ink,
                        ..SpectrumFill::default()
                    };
                    colors.fill = TraceColors::resolve(
                        &options.fill(Some(pre_fill)),
                        frame.theme,
                        frame.background,
                    )
                    .fill;
                }
                state.fold(&view.peak_hold(None), width).0
            }
            None => levels,
        };
        paint_trace(
            &options,
            &colors,
            frame.bounds.origin,
            height,
            TraceColumns {
                fill,
                levels,
                peaks,
            },
            window,
        );
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn db_conversion_floors_silence_and_bad_input() {
        assert_eq!(magnitude_db(1.0, -90.0), 0.0);
        assert!((magnitude_db(0.5, -90.0) + 6.0206).abs() < 1e-3);
        assert_eq!(magnitude_db(1e-9, -90.0), -90.0);
        assert_eq!(magnitude_db(0.0, -90.0), -90.0);
        assert_eq!(magnitude_db(-1.0, -90.0), -90.0);
        assert_eq!(magnitude_db(f32::NAN, -90.0), -90.0);
        assert_eq!(magnitude_db(10.0, -90.0), 20.0, "above full scale is kept");
    }

    #[test]
    fn bins_map_to_the_columns_that_cover_their_frequency() {
        // 1025 bins at 48 kHz: 23.4375 Hz per bin.
        assert!(close(hz_per_bin(1025, 48_000.0), 23.4375));
        let axis = LogFrequency::new(20.0, 24_000.0, 200.0);
        let mut spans = Vec::new();
        column_spans(&axis, 200, 1025, 48_000.0, None, &mut spans);
        assert_eq!(spans.len(), 200);
        // The lowest columns are narrower than a bin: they interpolate, in order.
        assert!(spans[0].is_interpolated());
        assert!(spans.windows(2).all(|w| w[0].at < w[1].at));
        // The top column covers the last bins up to Nyquist, and every bin above the
        // interpolated region lands in a column.
        let top = spans[199];
        assert_eq!(top.last, 1024);
        let covered: usize = spans
            .iter()
            .filter(|s| !s.is_interpolated())
            .map(|s| s.last + 1 - s.first)
            .sum();
        let first = spans
            .iter()
            .find(|s| !s.is_interpolated())
            .map_or(0, |s| s.first);
        assert!(covered >= 1025 - first, "no bin skipped");
        // Fractional-octave averaging widens the low columns to whole bins.
        column_spans(&axis, 200, 1025, 48_000.0, Some(3.0), &mut spans);
        let widened = spans.iter().filter(|s| s.is_interpolated()).count();
        column_spans(&axis, 200, 1025, 48_000.0, None, &mut spans);
        let narrow = spans.iter().filter(|s| s.is_interpolated()).count();
        assert!(widened < narrow, "{widened} < {narrow}");
    }

    #[test]
    fn folding_averages_power_takes_maxima_and_interpolates() {
        let values = [-10.0, -10.0, -20.0, 0.0];
        let spans = [
            BinSpan {
                first: 0,
                last: 1,
                at: 0.5,
            },
            BinSpan {
                first: 2,
                last: 3,
                at: 2.5,
            },
            BinSpan {
                first: 1,
                last: 0,
                at: 1.5,
            },
            BinSpan {
                first: 1,
                last: 0,
                at: 9.0,
            },
        ];
        let mut out = [0.0; 4];
        fold_columns(&values, &spans, Fold::Power, &mut out);
        assert!((out[0] + 10.0).abs() < 1e-4, "equal bins keep their level");
        // Mean of 0.01 and 1.0 power: 10·log10(0.505).
        assert!((out[1] + 2.967).abs() < 1e-3, "{}", out[1]);
        assert_eq!(out[2], -15.0, "halfway between bins 1 and 2");
        assert!(out[3].is_nan(), "past the last bin");
        fold_columns(&values, &spans, Fold::Max, &mut out);
        assert_eq!(&out[..3], &[-10.0, 0.0, -15.0]);
    }

    #[test]
    fn smoothing_steps_exponentially_toward_the_target() {
        let s = Smoothing {
            attack: 0.1,
            release: 1.0,
        };
        // One time constant covers 1 − 1/e of the distance.
        let up = s.step(-60.0, 0.0, 0.1);
        assert!((up - (-60.0 * (-1.0f32).exp())).abs() < 1e-3, "{up}");
        let down = s.step(0.0, -60.0, 1.0);
        assert!(
            (down + 60.0 * (1.0 - (-1.0f32).exp())).abs() < 1e-3,
            "{down}"
        );
        // Converges, never overshoots.
        let mut v = -60.0;
        for _ in 0..100 {
            v = s.step(v, 0.0, 0.01);
            assert!(v <= 0.0);
        }
        assert!(v > -0.01);
        assert_eq!(
            Smoothing::NONE.step(-60.0, 0.0, 0.0),
            0.0,
            "no smoothing jumps"
        );
        assert_eq!(s.step(-60.0, 0.0, 0.0), -60.0, "no time, no change");
        assert_eq!(s.step(-6.0, f32::NAN, 0.1), -6.0);
        assert_eq!(s.step(f32::NEG_INFINITY, -6.0, 0.1), -6.0);
    }

    #[test]
    fn peaks_hold_then_fall_to_the_level() {
        let h = PeakHold {
            hold: 1.0,
            fall: 20.0,
        };
        assert_eq!(h.step(-90.0, 0.0, -6.0, 0.1), (-6.0, 0.0), "a new peak");
        assert_eq!(h.step(-6.0, 0.0, -30.0, 0.5), (-6.0, 0.5), "held");
        // 0.5 s more: 1.25 s old, 0.25 s of falling at 20 dB/s.
        let (p, age) = h.step(-6.0, 0.75, -30.0, 0.5);
        assert!(
            (p + 11.0).abs() < 1e-4 && (age - 1.25).abs() < 1e-6,
            "{p} {age}"
        );
        assert_eq!(
            h.step(-29.0, 5.0, -30.0, 1.0).0,
            -30.0,
            "falls no lower than the level"
        );
    }

    #[test]
    fn db_steps_keep_lines_apart() {
        assert_eq!(db_step(90.0, 120.0, 24.0), 20.0);
        assert_eq!(db_step(90.0, 400.0, 24.0), 6.0);
    }

    #[test]
    fn a_frame_lifts_its_bins_and_silence_decays_to_the_floor() {
        // A ring of 5 bins, written with `replace`: the bins and a version.
        let mut version = 0u64;
        let mut bins = (version, [0.0f32; 5]);
        let mut replace = |bins: &mut (u64, [f32; 5]), frame: [f32; 5]| {
            version += 1;
            *bins = (version, frame);
        };
        let advance = |state: &mut SpectrumState, bins: &(u64, [f32; 5]), dt: f32| {
            let frame = bins.1;
            state.advance_with(
                5,
                (bins.0, 5),
                |out| {
                    out.clear();
                    out.extend_from_slice(&frame)
                },
                &SpectrumOptions::default(),
                dt,
            )
        };
        let mut state = SpectrumState::new();
        replace(&mut bins, [1.0, 0.1, 0.0, 0.0, 0.0]);
        advance(&mut state, &bins, 0.0);
        assert_eq!(state.bins(), 5);
        assert_eq!(state.smoothed()[0], 0.0, "instant attack");
        assert_eq!(state.smoothed()[1], -20.0);
        assert_eq!(state.smoothed()[2], -90.0);
        replace(&mut bins, [0.0; 5]);
        assert!(advance(&mut state, &bins, 0.1), "still falling");
        assert!(state.smoothed()[0] < 0.0 && state.smoothed()[0] > -90.0);
        assert_eq!(state.peaks()[0], 0.0, "held");
        for _ in 0..200 {
            advance(&mut state, &bins, 0.05);
        }
        assert!(!advance(&mut state, &bins, 0.05), "at rest on the floor");
        assert!(
            state
                .smoothed()
                .iter()
                .all(|db| (*db + 90.0).abs() <= SETTLED_DB)
        );
        // Peaks reset to the level.
        replace(&mut bins, [1.0, 0.0, 0.0, 0.0, 0.0]);
        advance(&mut state, &bins, 0.0);
        replace(&mut bins, [0.0; 5]);
        advance(&mut state, &bins, 0.0);
        assert!(state.reset_peaks());
        assert_eq!(state.peaks()[0], -90.0);
        assert!(!state.reset_peaks());
    }

    #[test]
    fn the_grid_labels_with_the_shared_formatters() {
        let grid = SpectrumOptions::default().grid();
        let p = PlotContext {
            x: Axis::new(0., 1., 400.),
            y: None,
            height: 120.,
            row_height: 1.,
            row_offset: 0.,
            header: false,
        };
        let mut out = Vec::new();
        grid.prepaint(&p, &mut out);
        let texts: Vec<&str> = out
            .iter()
            .filter_map(|p| match p {
                Primitive::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            [
                "100 Hz", "1 kHz", "10 kHz", "0 dB", "-20 dB", "-40 dB", "-60 dB"
            ]
        );
    }
}
