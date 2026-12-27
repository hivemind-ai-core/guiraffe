//! The pure model behind the waveform editor widgets ([`WaveformView`](crate::WaveformView)
//! and [`SliceList`](crate::SliceList)): host-supplied peak mip chains and the column
//! reduction that draws them, fade curves, markers with hit testing, constraints and
//! snapping, and the slices the slice markers define. Nothing here touches GPUI, so it is
//! tested on its own and safe to call off the UI thread.
//!
//! Positions are asset frames (`u64`). The view's [`Axis`] runs over frames too, as `f64`.
//!
//! ```
//! use guiraffe_geometry::axis::Axis;
//! use guiraffe_timeline::waveform::{Column, WaveformPeaks};
//!
//! // One channel, 8 frames, peaks every 2 frames, mip factor 2 (levels of 2 and 4 frames).
//! let samples = [0.0, 0.5, -0.5, 1.0, 0.25, -1.0, 0.0, 0.1];
//! let peaks = WaveformPeaks::from_samples(48_000.0, &[&samples], 2, 2).expect("peaks");
//! let axis = Axis::new(0.0, 8.0, 4.0); // two frames per pixel
//! let mut columns: Vec<Column> = Vec::with_capacity(4);
//! peaks.columns(0, &axis, &mut columns);
//! assert_eq!(columns.len(), 4);
//! assert_eq!((columns[1].min, columns[1].max), (-0.5, 1.0));
//! ```

use std::ops::Range;

use crate::{Axis, Interp, curves::ease};
use guiraffe_geometry::Modifiers;
use guiraffe_geometry::snap::{FixedMeter, Snap, SnapMode, SnapTargets, Snapped};
#[cfg(test)]
use guiraffe_geometry::snap::{Grid, SnapSource};

/// One peak: the extremes and the RMS of the frames it covers, each in `-1..=1` (RMS in
/// `0..=1`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

/// One mip level: every channel's peaks, each peak covering `frames_per_peak` frames.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakLevel {
    pub frames_per_peak: u32,
    /// One vector per channel, all the same length.
    pub channels: Vec<Vec<Peak>>,
}

/// Why a peak set was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeaksError {
    /// No levels, or a level with no channels.
    Empty,
    /// A level has a different channel count from the first.
    ChannelCount,
    /// A level's channels differ in length.
    ChannelLength,
    /// `frames_per_peak` is zero or the levels are not strictly increasing.
    LevelOrder,
}

impl std::fmt::Display for PeaksError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "peaks need at least one level with at least one channel",
            Self::ChannelCount => "every peak level needs the same channel count",
            Self::ChannelLength => "a level's channels must all be the same length",
            Self::LevelOrder => "frames per peak must be non-zero and increase level by level",
        })
    }
}

impl std::error::Error for PeaksError {}

/// One drawn pixel column: its x offset in the view and the reduced peak.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Column {
    pub x: u32,
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

/// An asset's peak mip chain, supplied by the host (built off the UI thread). Level 0 is
/// the finest; each later level covers more frames per peak.
#[derive(Debug, Clone, PartialEq)]
pub struct WaveformPeaks {
    sample_rate: f64,
    frames: u64,
    levels: Vec<PeakLevel>,
}

impl WaveformPeaks {
    /// Check and wrap host peaks. `frames` is the asset length; levels must be ordered
    /// finest first.
    pub fn new(sample_rate: f64, frames: u64, levels: Vec<PeakLevel>) -> Result<Self, PeaksError> {
        let channels = levels
            .first()
            .map(|l| l.channels.len())
            .filter(|n| *n > 0)
            .ok_or(PeaksError::Empty)?;
        let mut last = 0;
        for level in &levels {
            if level.channels.len() != channels {
                return Err(PeaksError::ChannelCount);
            }
            let len = level.channels.first().map_or(0, Vec::len);
            if level.channels.iter().any(|c| c.len() != len) {
                return Err(PeaksError::ChannelLength);
            }
            if level.frames_per_peak <= last {
                return Err(PeaksError::LevelOrder);
            }
            last = level.frames_per_peak;
        }
        Ok(Self {
            sample_rate: if sample_rate.is_finite() && sample_rate > 0.0 {
                sample_rate
            } else {
                1.0
            },
            frames,
            levels,
        })
    }

    /// Build a mip chain from raw samples (one slice per channel): level 0 has a peak per
    /// `base` frames, each next level `factor` times coarser, until one level holds a
    /// single peak. For tests, demos and small assets; real hosts build peaks off-thread.
    pub fn from_samples(
        sample_rate: f64,
        channels: &[&[f32]],
        base: u32,
        factor: u32,
    ) -> Result<Self, PeaksError> {
        let base = base.max(1);
        let factor = factor.max(2);
        let frames = channels.iter().map(|c| c.len()).max().unwrap_or(0);
        let mut levels = Vec::new();
        let mut fpp = base;
        loop {
            let step = fpp as usize;
            let channels: Vec<Vec<Peak>> = channels
                .iter()
                .map(|c| {
                    c.chunks(step)
                        .map(|chunk| {
                            let (mut min, mut max, mut sq) = (f32::MAX, f32::MIN, 0.0_f64);
                            for &s in chunk {
                                let s = if s.is_finite() {
                                    s.clamp(-1.0, 1.0)
                                } else {
                                    0.0
                                };
                                min = min.min(s);
                                max = max.max(s);
                                sq += f64::from(s) * f64::from(s);
                            }
                            Peak {
                                min,
                                max,
                                rms: (sq / chunk.len().max(1) as f64).sqrt() as f32,
                            }
                        })
                        .collect()
                })
                .collect();
            let len = channels.first().map_or(0, Vec::len);
            levels.push(PeakLevel {
                frames_per_peak: fpp,
                channels,
            });
            if len <= 1 {
                break;
            }
            match fpp.checked_mul(factor) {
                Some(next) => fpp = next,
                None => break,
            }
        }
        Self::new(sample_rate, frames as u64, levels)
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// The asset length in frames.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn channels(&self) -> usize {
        self.levels.first().map_or(0, |l| l.channels.len())
    }

    pub fn levels(&self) -> &[PeakLevel] {
        &self.levels
    }

    /// The level to draw at `frames_per_pixel`: the coarsest one whose peaks are no wider
    /// than a pixel, so a column reduces at most a few peaks; the finest when zoomed in
    /// past it.
    pub fn level_for(&self, frames_per_pixel: f64) -> usize {
        self.levels
            .iter()
            .rposition(|l| f64::from(l.frames_per_peak) <= frames_per_pixel)
            .unwrap_or(0)
    }

    /// The largest `min`/`max` magnitude of `channel` over `range`, from the coarsest
    /// level (for normalising).
    pub fn peak_in(&self, range: Range<u64>) -> f32 {
        let Some(level) = self.levels.last() else {
            return 0.0;
        };
        let fpp = u64::from(level.frames_per_peak);
        let (a, b) = (
            (range.start / fpp) as usize,
            range.end.div_ceil(fpp) as usize,
        );
        level
            .channels
            .iter()
            .flat_map(|c| c.get(a..b.min(c.len()).max(a)).unwrap_or_default())
            .fold(0.0_f32, |m, p| m.max(p.max.abs()).max(p.min.abs()))
    }

    /// Reduce `channel` to one [`Column`] per pixel of `axis` (whose time is frames) into
    /// `out`, cleared first. Columns outside the asset are skipped. Picks the mip level
    /// with [`level_for`](Self::level_for), so each column reads O(mip factor) peaks;
    /// allocates nothing once `out` holds a view's width.
    pub fn columns(&self, channel: usize, axis: &Axis, out: &mut Vec<Column>) {
        out.clear();
        let Some(level) = self.levels.get(self.level_for(axis.scale)) else {
            return;
        };
        let Some(peaks) = level.channels.get(channel) else {
            return;
        };
        let fpp = f64::from(level.frames_per_peak);
        let frames = self.frames as f64;
        let width = axis.width.max(0.0).ceil() as u32;
        // Only the pixel columns that overlap the asset.
        let first = axis.x(0.0).floor().max(0.0) as u32;
        let last = (axis.x(frames).ceil().max(0.0) as u32).min(width);
        for x in first..last {
            let a = axis.t(f64::from(x)).max(0.0);
            let b = axis.t(f64::from(x) + 1.0).min(frames);
            if b <= a {
                continue;
            }
            let lo = ((a / fpp).floor() as usize).min(peaks.len());
            let hi = ((b / fpp).ceil() as usize).clamp(lo + 1, peaks.len().max(lo + 1));
            let Some(span) = peaks.get(lo..hi.min(peaks.len())) else {
                continue;
            };
            if span.is_empty() {
                continue;
            }
            let (mut min, mut max, mut sq) = (f32::MAX, f32::MIN, 0.0_f32);
            for p in span {
                min = min.min(p.min);
                max = max.max(p.max);
                sq += p.rms * p.rms;
            }
            out.push(Column {
                x,
                min: min.clamp(-1.0, 1.0),
                max: max.clamp(-1.0, 1.0),
                rms: (sq / span.len() as f32).sqrt().clamp(0.0, 1.0),
            });
        }
    }
}

/// A fade's curve shape. Every shape maps 0 to 0 and 1 to 1 and rises monotonically.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum FadeShape {
    #[default]
    Linear,
    /// `sin(u·π/2)`: constant power when crossfaded with its mirror.
    EqualPower,
    /// Slow start, fast finish: `(e^(4u) − 1) / (e^4 − 1)`.
    Exponential,
    /// Fast start, slow finish: the mirror of [`Exponential`](Self::Exponential).
    Logarithmic,
    /// Smoothstep, the DopeSheet's classic ease-in-out.
    SCurve,
    /// A bend in `-1..=1` with the DopeSheet's [`ease`] powers: positive eases in (slow
    /// start), negative eases out, zero is linear.
    Tension(f64),
}

impl FadeShape {
    /// Every named shape, for shape menus (tension at 0.5).
    pub const ALL: [FadeShape; 6] = [
        Self::Linear,
        Self::EqualPower,
        Self::Exponential,
        Self::Logarithmic,
        Self::SCurve,
        Self::Tension(0.5),
    ];

    /// A short name for menus and accessibility.
    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::EqualPower => "Equal power",
            Self::Exponential => "Exponential",
            Self::Logarithmic => "Logarithmic",
            Self::SCurve => "S-curve",
            Self::Tension(_) => "Tension",
        }
    }

    /// The fade-in gain at `u` in `0..=1` (clamped; NaN reads as 0).
    pub fn gain(self, u: f64) -> f64 {
        let u = if u.is_nan() { 0.0 } else { u.clamp(0.0, 1.0) };
        const K: f64 = 4.0;
        let exp = |u: f64| (K * u).exp_m1() / K.exp_m1();
        match self {
            Self::Linear => u,
            Self::EqualPower => (u * std::f64::consts::FRAC_PI_2).sin(),
            Self::Exponential => exp(u),
            Self::Logarithmic => 1.0 - exp(1.0 - u),
            Self::SCurve => ease(Interp::EaseInOut, crate::DEFAULT_TENSION, u),
            Self::Tension(t) => {
                let t = if t.is_finite() {
                    t.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                if t >= 0.0 {
                    ease(Interp::EaseIn, t, u)
                } else {
                    ease(Interp::EaseOut, -t, u)
                }
            }
        }
    }

    /// The same family bent by `delta` (a vertical handle drag): a `Tension` shape moves its
    /// tension; any other shape becomes a `Tension` starting from 0.
    pub fn bend(self, delta: f64) -> FadeShape {
        let t = match self {
            Self::Tension(t) => t,
            _ => 0.0,
        };
        let delta = if delta.is_finite() { delta } else { 0.0 };
        Self::Tension((t + delta).clamp(-1.0, 1.0))
    }
}

/// Which fade of a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FadeEdge {
    In,
    Out,
}

/// One fade: its length in frames (from the region edge inward) and its shape.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fade {
    pub frames: u64,
    pub shape: FadeShape,
}

/// A region's fade-in and fade-out, drawn as [`FadeHandle`]s over the waveform.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FadeCurve {
    pub fade_in: Fade,
    pub fade_out: Fade,
}

impl FadeCurve {
    pub fn get(&self, edge: FadeEdge) -> Fade {
        match edge {
            FadeEdge::In => self.fade_in,
            FadeEdge::Out => self.fade_out,
        }
    }

    pub fn set(&mut self, edge: FadeEdge, fade: Fade) {
        match edge {
            FadeEdge::In => self.fade_in = fade,
            FadeEdge::Out => self.fade_out = fade,
        }
    }

    /// The gain at `frame` in `region`: 0 outside, the fades' product inside.
    pub fn gain_at(&self, region: Range<u64>, frame: u64) -> f64 {
        if !region.contains(&frame) {
            return 0.0;
        }
        let mut g = 1.0;
        if self.fade_in.frames > 0 {
            let u = (frame - region.start) as f64 / self.fade_in.frames as f64;
            g *= self.fade_in.shape.gain(u);
        }
        if self.fade_out.frames > 0 {
            let u = (region.end - frame) as f64 / self.fade_out.frames as f64;
            g *= self.fade_out.shape.gain(u);
        }
        g
    }

    /// Clamp a fade length for `edge` so the two fades never overlap in `region`.
    pub fn clamp_len(&self, edge: FadeEdge, region: &Range<u64>, frames: u64) -> u64 {
        let other = self
            .get(match edge {
                FadeEdge::In => FadeEdge::Out,
                FadeEdge::Out => FadeEdge::In,
            })
            .frames;
        frames.min(
            region
                .end
                .saturating_sub(region.start)
                .saturating_sub(other),
        )
    }
}

/// The handle that drags a fade: the region edge it belongs to and where it sits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeHandle {
    pub edge: FadeEdge,
    /// The handle's frame: the fade's inner end.
    pub frame: u64,
}

impl FadeHandle {
    /// The two handles of `fades` over `region`.
    pub fn of(fades: &FadeCurve, region: &Range<u64>) -> [FadeHandle; 2] {
        [
            FadeHandle {
                edge: FadeEdge::In,
                frame: region
                    .start
                    .saturating_add(fades.fade_in.frames)
                    .min(region.end),
            },
            FadeHandle {
                edge: FadeEdge::Out,
                frame: region
                    .end
                    .saturating_sub(fades.fade_out.frames)
                    .max(region.start),
            },
        ]
    }

    /// The fade length a drag of this handle to `frame` gives, clamped so the fades never
    /// cross.
    pub fn length_at(&self, fades: &FadeCurve, region: &Range<u64>, frame: u64) -> u64 {
        let raw = match self.edge {
            FadeEdge::In => frame.saturating_sub(region.start),
            FadeEdge::Out => region.end.saturating_sub(frame),
        };
        fades.clamp_len(self.edge, region, raw)
    }
}

/// A marker's identity, stable across host updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MarkerId(pub u64);

/// What a marker does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    /// The region start (trim in).
    Start,
    /// The region end (trim out).
    End,
    LoopStart,
    LoopEnd,
    /// A slice point inside the region.
    Slice,
    /// A warp marker pinning this frame to a beat; anywhere in the asset.
    Warp,
}

impl MarkerKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::End => "End",
            Self::LoopStart => "Loop start",
            Self::LoopEnd => "Loop end",
            Self::Slice => "Slice",
            Self::Warp => "Warp",
        }
    }
}

/// One marker.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub id: MarkerId,
    pub kind: MarkerKind,
    pub frame: u64,
    /// A locked marker is drawn but cannot be dragged or nudged.
    pub locked: bool,
}

impl Marker {
    pub fn new(id: u64, kind: MarkerKind, frame: u64) -> Self {
        Self {
            id: MarkerId(id),
            kind,
            frame,
            locked: false,
        }
    }

    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
}

/// The default snap for marker and fade drags: magnetic (only within 6 px), to the host
/// targets and the other markers, with no grid; Shift bypasses.
pub const WAVEFORM_SNAP: Snap = Snap {
    grid: None,
    targets: true,
    radius_px: 6.0,
    mode: SnapMode::Magnetic,
    bypass: Some(guiraffe_geometry::Modifier::Shift),
};

/// The marker set over one asset, plus the loop crossfade length.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WaveformMarkers {
    pub markers: Vec<Marker>,
    /// The loop crossfade in frames, drawn before the loop end.
    pub loop_crossfade: u64,
}

impl WaveformMarkers {
    pub fn new(markers: Vec<Marker>) -> Self {
        Self {
            markers,
            loop_crossfade: 0,
        }
    }

    pub fn with_loop_crossfade(mut self, frames: u64) -> Self {
        self.loop_crossfade = frames;
        self
    }

    pub fn get(&self, id: MarkerId) -> Option<&Marker> {
        self.markers.iter().find(|m| m.id == id)
    }

    fn first(&self, kind: MarkerKind) -> Option<u64> {
        self.markers
            .iter()
            .find(|m| m.kind == kind)
            .map(|m| m.frame)
    }

    /// The region from the start to the end marker (the whole asset when one is missing).
    pub fn region(&self, frames: u64) -> Range<u64> {
        let start = self.first(MarkerKind::Start).unwrap_or(0).min(frames);
        let end = self.first(MarkerKind::End).unwrap_or(frames).min(frames);
        start..end.max(start)
    }

    /// The loop range, when both loop markers are present.
    pub fn loop_range(&self) -> Option<Range<u64>> {
        let (a, b) = (
            self.first(MarkerKind::LoopStart)?,
            self.first(MarkerKind::LoopEnd)?,
        );
        Some(a.min(b)..a.max(b))
    }

    /// The marker nearest pixel `x` within `radius` pixels, if any. Locked markers are hit
    /// too (the caller refuses the drag), and ties go to the later marker so the one drawn
    /// on top wins.
    pub fn hit(&self, axis: &Axis, x: f64, radius: f64) -> Option<MarkerId> {
        let mut best: Option<(MarkerId, f64)> = None;
        for m in &self.markers {
            let d = (axis.x(m.frame as f64) - x).abs();
            if d <= radius && best.is_none_or(|(_, b)| d <= b) {
                best = Some((m.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    /// Where a drag may put marker `id`: start and end stay ordered inside the asset,
    /// loop markers and slices stay inside the region, loop start before loop end; warp
    /// markers anywhere in the asset.
    pub fn constrain(&self, id: MarkerId, frame: u64, frames: u64) -> u64 {
        let Some(m) = self.get(id) else {
            return frame;
        };
        let region = self.region(frames);
        let frame = frame.min(frames);
        match m.kind {
            MarkerKind::Start => frame.min(region.end),
            MarkerKind::End => frame.max(region.start),
            MarkerKind::LoopStart => {
                let hi = self.first(MarkerKind::LoopEnd).unwrap_or(region.end);
                frame.clamp(region.start, hi.clamp(region.start, region.end))
            }
            MarkerKind::LoopEnd => {
                let lo = self.first(MarkerKind::LoopStart).unwrap_or(region.start);
                frame.clamp(lo.clamp(region.start, region.end), region.end)
            }
            MarkerKind::Slice => frame.clamp(region.start, region.end),
            MarkerKind::Warp => frame,
        }
    }

    /// The snap targets of a drag: `host` plus every marker but `skip` (a marker never
    /// snaps to itself), sorted into `out` (cleared first; its buffer is reused).
    pub fn snap_targets_into(
        &self,
        skip: Option<MarkerId>,
        host: &SnapTargets,
        out: &mut SnapTargets,
    ) {
        out.clear();
        host.as_slice().iter().for_each(|&t| out.push(t));
        self.markers
            .iter()
            .filter(|m| Some(m.id) != skip)
            .for_each(|m| out.push(m.frame as f64));
        out.sort();
    }

    /// Where a drag of `id` lands for `snapped` (from [`snap_frame`] with targets from
    /// [`Self::snap_targets_into`]): rounded to a frame, then constrained.
    pub fn snap_drag(&self, id: MarkerId, snapped: Snapped, frames: u64) -> u64 {
        let t = if snapped.value.is_finite() {
            snapped.value.round().max(0.0)
        } else {
            0.0
        } as u64;
        self.constrain(id, t, frames)
    }

    /// The slices the slice markers cut the region into, in order: region start to the
    /// first slice marker, and so on to the region end. Empty slices are dropped.
    pub fn slices(&self, frames: u64) -> Vec<Slice> {
        let region = self.region(frames);
        let mut cuts: Vec<(u64, Option<MarkerId>)> = self
            .markers
            .iter()
            .filter(|m| m.kind == MarkerKind::Slice && region.contains(&m.frame))
            .map(|m| (m.frame, Some(m.id)))
            .collect();
        cuts.sort_by_key(|c| c.0);
        let mut out = Vec::with_capacity(cuts.len() + 1);
        let mut from = (region.start, None);
        for cut in cuts.into_iter().chain(std::iter::once((region.end, None))) {
            if cut.0 > from.0 {
                out.push(Slice {
                    range: from.0..cut.0,
                    start_marker: from.1,
                });
            }
            from = cut;
        }
        out
    }
}

/// Snap `frame` on `axis` (frames per pixel turn `radius_px` into frames) with `snap`.
pub fn snap_frame(
    frame: f64,
    axis: &Axis,
    snap: &Snap,
    targets: &SnapTargets,
    held: &Modifiers,
) -> Snapped {
    snap.snap(frame, &FixedMeter::NONE, targets, 1.0 / axis.scale, held)
}

/// One slice of the region: its frames, and the slice marker that starts it (`None` for
/// the first slice, which starts at the region start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    pub range: Range<u64>,
    pub start_marker: Option<MarkerId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 / n as f32) * 2.0 - 1.0).collect()
    }

    #[test]
    fn mips_chain_down_to_one_peak() {
        let s = ramp(1000);
        let p = WaveformPeaks::from_samples(44_100.0, &[&s, &s], 4, 4).expect("peaks");
        let fpp: Vec<u32> = p.levels().iter().map(|l| l.frames_per_peak).collect();
        assert_eq!(fpp, [4, 16, 64, 256, 1024]);
        assert_eq!(p.channels(), 2);
        assert_eq!(p.frames(), 1000);
        assert_eq!(p.levels()[4].channels[0].len(), 1);
    }

    #[test]
    fn bad_levels_are_refused() {
        let level = |fpp, lens: &[usize]| PeakLevel {
            frames_per_peak: fpp,
            channels: lens.iter().map(|n| vec![Peak::default(); *n]).collect(),
        };
        assert_eq!(WaveformPeaks::new(1.0, 0, vec![]), Err(PeaksError::Empty));
        assert_eq!(
            WaveformPeaks::new(1.0, 8, vec![level(2, &[4]), level(4, &[2, 2])]),
            Err(PeaksError::ChannelCount)
        );
        assert_eq!(
            WaveformPeaks::new(1.0, 8, vec![level(2, &[4, 3])]),
            Err(PeaksError::ChannelLength)
        );
        assert_eq!(
            WaveformPeaks::new(1.0, 8, vec![level(4, &[2]), level(4, &[2])]),
            Err(PeaksError::LevelOrder)
        );
        assert_eq!(
            WaveformPeaks::new(1.0, 8, vec![level(0, &[2])]),
            Err(PeaksError::LevelOrder)
        );
    }

    #[test]
    fn level_choice_is_the_coarsest_no_wider_than_a_pixel() {
        let s = ramp(100_000);
        let p = WaveformPeaks::from_samples(48_000.0, &[&s], 16, 4).expect("peaks");
        assert_eq!(p.level_for(0.5), 0);
        assert_eq!(p.level_for(16.0), 0);
        assert_eq!(p.level_for(63.9), 0);
        assert_eq!(p.level_for(64.0), 1);
        assert_eq!(p.level_for(1e9), p.levels().len() - 1);
        assert_eq!(p.level_for(f64::NAN), 0);
    }

    #[test]
    fn columns_reduce_one_per_pixel_and_skip_outside_the_asset() {
        let s = ramp(10_000);
        let p = WaveformPeaks::from_samples(48_000.0, &[&s], 8, 2).expect("peaks");
        let mut out = Vec::new();
        // Whole asset over 100 px.
        p.columns(0, &Axis::new(0.0, 10_000.0, 100.0), &mut out);
        assert_eq!(out.len(), 100);
        assert!(out.windows(2).all(|w| w[1].x == w[0].x + 1));
        assert!((out[0].min - -1.0).abs() < 1e-3);
        assert!(out[99].max > 0.99);
        // Scrolled half off the left: only the right half has columns.
        p.columns(0, &Axis::new(-5_000.0, 5_000.0, 100.0), &mut out);
        assert_eq!(out.first().map(|c| c.x), Some(50));
        assert_eq!(out.len(), 50);
        // Zoomed in past the finest level: still a column per pixel.
        p.columns(0, &Axis::new(100.0, 110.0, 40.0), &mut out);
        assert_eq!(out.len(), 40);
        // A missing channel draws nothing.
        p.columns(3, &Axis::new(0.0, 10_000.0, 100.0), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn columns_match_a_brute_force_reduction() {
        let s: Vec<f32> = (0..4096)
            .map(|i| ((i * 37 % 101) as f32 / 50.0) - 1.0)
            .collect();
        let p = WaveformPeaks::from_samples(48_000.0, &[&s], 4, 2).expect("peaks");
        let axis = Axis::new(0.0, 4096.0, 64.0); // 64 frames per pixel: level fpp 64
        let mut out = Vec::new();
        p.columns(0, &axis, &mut out);
        for c in &out {
            let a = c.x as usize * 64;
            let chunk = &s[a..a + 64];
            let min = chunk.iter().copied().fold(f32::MAX, f32::min);
            let max = chunk.iter().copied().fold(f32::MIN, f32::max);
            assert_eq!((c.min, c.max), (min, max), "column {}", c.x);
        }
    }

    #[test]
    fn peak_in_reads_the_region() {
        let mut s = vec![0.1_f32; 1000];
        s[700] = -0.9;
        let p = WaveformPeaks::from_samples(1.0, &[&s], 10, 10).expect("peaks");
        assert!((p.peak_in(0..1000) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn fade_shapes_are_exact_at_the_ends_and_known_at_half() {
        for shape in FadeShape::ALL.into_iter().chain([
            FadeShape::Tension(-1.0),
            FadeShape::Tension(1.0),
            FadeShape::Tension(0.0),
        ]) {
            assert_eq!(shape.gain(0.0), 0.0, "{shape:?}");
            assert!((shape.gain(1.0) - 1.0).abs() < 1e-12, "{shape:?}");
            let mut last = 0.0;
            for i in 0..=100 {
                let g = shape.gain(f64::from(i) / 100.0);
                assert!(g >= last - 1e-12, "{shape:?} not monotone");
                last = g;
            }
        }
        let half = |s: FadeShape| s.gain(0.5);
        assert_eq!(half(FadeShape::Linear), 0.5);
        assert!((half(FadeShape::EqualPower) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!((half(FadeShape::SCurve) - 0.5).abs() < 1e-12);
        assert!(half(FadeShape::Exponential) < 0.2);
        assert!(
            (half(FadeShape::Logarithmic) - (1.0 - half(FadeShape::Exponential))).abs() < 1e-12
        );
        assert_eq!(half(FadeShape::Tension(0.0)), 0.5);
        assert_eq!(half(FadeShape::Tension(1.0)), 0.0625);
        assert_eq!(half(FadeShape::Tension(-1.0)), 0.9375);
        assert_eq!(FadeShape::Linear.gain(f64::NAN), 0.0);
        assert_eq!(FadeShape::Tension(f64::NAN).gain(0.5), 0.5);
    }

    #[test]
    fn bend_moves_tension_and_clamps() {
        assert_eq!(FadeShape::Linear.bend(0.3), FadeShape::Tension(0.3));
        assert_eq!(FadeShape::Tension(0.9).bend(0.3), FadeShape::Tension(1.0));
        assert_eq!(
            FadeShape::Tension(-0.9).bend(-0.3),
            FadeShape::Tension(-1.0)
        );
        assert_eq!(FadeShape::SCurve.bend(f64::NAN), FadeShape::Tension(0.0));
    }

    #[test]
    fn fades_multiply_and_never_cross() {
        let fades = FadeCurve {
            fade_in: Fade {
                frames: 100,
                shape: FadeShape::Linear,
            },
            fade_out: Fade {
                frames: 200,
                shape: FadeShape::Linear,
            },
        };
        let r = 1000..2000;
        assert_eq!(fades.gain_at(r.clone(), 999), 0.0);
        assert_eq!(fades.gain_at(r.clone(), 1000), 0.0);
        assert_eq!(fades.gain_at(r.clone(), 1050), 0.5);
        assert_eq!(fades.gain_at(r.clone(), 1500), 1.0);
        assert_eq!(fades.gain_at(r.clone(), 1900), 0.5);
        let [h_in, h_out] = FadeHandle::of(&fades, &r);
        assert_eq!((h_in.frame, h_out.frame), (1100, 1800));
        assert_eq!(h_in.length_at(&fades, &r, 1300), 300);
        // Dragging the fade-in past the fade-out's start stops at it.
        assert_eq!(h_in.length_at(&fades, &r, 1950), 800);
        assert_eq!(h_out.length_at(&fades, &r, 500), 900);
        assert_eq!(h_in.length_at(&fades, &r, 10), 0);
    }

    fn set() -> WaveformMarkers {
        WaveformMarkers::new(vec![
            Marker::new(1, MarkerKind::Start, 100),
            Marker::new(2, MarkerKind::End, 900),
            Marker::new(3, MarkerKind::LoopStart, 200),
            Marker::new(4, MarkerKind::LoopEnd, 600),
            Marker::new(5, MarkerKind::Slice, 400),
            Marker::new(6, MarkerKind::Slice, 300).locked(true),
            Marker::new(7, MarkerKind::Warp, 50),
        ])
    }

    #[test]
    fn hit_takes_the_nearest_marker_in_reach() {
        let m = set();
        let axis = Axis::new(0.0, 1000.0, 1000.0);
        assert_eq!(m.hit(&axis, 402.0, 5.0), Some(MarkerId(5)));
        assert_eq!(m.hit(&axis, 301.0, 5.0), Some(MarkerId(6)));
        assert_eq!(m.hit(&axis, 350.0, 5.0), None);
        // Zoomed out the markers crowd: the nearest still wins.
        let wide = Axis::new(0.0, 10_000.0, 100.0);
        assert_eq!(m.hit(&wide, 4.1, 5.0), Some(MarkerId(5)));
    }

    #[test]
    fn constraints_keep_markers_in_order_and_in_the_region() {
        let m = set();
        assert_eq!(m.constrain(MarkerId(1), 950, 1000), 900);
        assert_eq!(m.constrain(MarkerId(2), 50, 1000), 100);
        assert_eq!(m.constrain(MarkerId(2), 5000, 1000), 1000);
        assert_eq!(m.constrain(MarkerId(3), 700, 1000), 600);
        assert_eq!(m.constrain(MarkerId(3), 0, 1000), 100);
        assert_eq!(m.constrain(MarkerId(4), 150, 1000), 200);
        assert_eq!(m.constrain(MarkerId(5), 999, 1000), 900);
        assert_eq!(m.constrain(MarkerId(7), 0, 1000), 0);
        assert_eq!(m.constrain(MarkerId(99), 5, 1000), 5);
        assert_eq!(m.region(1000), 100..900);
        assert_eq!(m.loop_range(), Some(200..600));
        assert_eq!(WaveformMarkers::default().region(500), 0..500);
    }

    #[test]
    fn snapping_prefers_the_nearest_target() {
        let m = set();
        let axis = Axis::new(0.0, 1000.0, 1000.0);
        let snap = Snap {
            grid: Some(Grid::Every(64.0)),
            ..WAVEFORM_SNAP
        };
        let mut host = SnapTargets::new();
        host.push(395.0);
        let mut targets = SnapTargets::new();
        let none = Modifiers::NONE;
        let drag = |id: u64, frame: f64, snap: &Snap, axis: &Axis, targets: &mut SnapTargets| {
            m.snap_targets_into(Some(MarkerId(id)), &host, targets);
            let s = snap_frame(frame, axis, snap, targets, &none);
            (m.snap_drag(MarkerId(id), s, 1000), s.snapped())
        };
        // Near slice 5 at 400 and target 395: 397 is nearer 395, and grid 384 is out of reach.
        assert_eq!(drag(6, 397.0, &snap, &axis, &mut targets), (395, true));
        // A marker never snaps to itself.
        assert_eq!(drag(5, 402.0, &snap, &axis, &mut targets), (402, false));
        // Grid within reach.
        assert_eq!(drag(5, 515.0, &snap, &axis, &mut targets), (512, true));
        assert_eq!(
            drag(5, 397.0, &Snap::OFF, &axis, &mut targets),
            (397, false)
        );
        // Zoomed out, the same pixel radius reaches further in frames.
        let wide = Axis::new(0.0, 10_000.0, 100.0);
        assert_eq!(
            drag(5, 650.0, &WAVEFORM_SNAP, &wide, &mut targets),
            (600, true)
        );
        // The bypass frees the drag.
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        m.snap_targets_into(Some(MarkerId(5)), &host, &mut targets);
        let s = snap_frame(515.0, &axis, &snap, &targets, &shift);
        assert_eq!(
            (m.snap_drag(MarkerId(5), s, 1000), s.to),
            (515, SnapSource::Bypassed)
        );
    }

    #[test]
    fn slices_cut_the_region_at_slice_markers() {
        let m = set();
        let s = m.slices(1000);
        let ranges: Vec<_> = s.iter().map(|s| s.range.clone()).collect();
        assert_eq!(ranges, [100..300, 300..400, 400..900]);
        assert_eq!(s[0].start_marker, None);
        assert_eq!(s[1].start_marker, Some(MarkerId(6)));
        // Slices cover the region without gaps.
        assert_eq!(
            s.iter().map(|s| s.range.end - s.range.start).sum::<u64>(),
            800
        );
        // A slice marker on the region start adds no empty slice.
        let edge = WaveformMarkers::new(vec![Marker::new(1, MarkerKind::Slice, 0)]);
        assert_eq!(edge.slices(10).len(), 1);
    }
}
