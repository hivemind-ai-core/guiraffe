//! Axes (#245): one linear [`Axis`] (a window over world units: seconds, ticks, beats, pitch
//! rows), the value mappings ([`ValueAxis`], [`LinearAxis`], [`LogAxis`], [`TaperAxis`],
//! [`LogFrequency`]) with [`AxisMap`] and [`ValueRange`], and the 2-D [`Viewport`] built from
//! two axes. Every surface (TracksView, CurveView, PlotSurface, the cached canvas) consumes
//! the [`ViewTransform`](crate::ViewTransform) a viewport derives, so they zoom, scroll and
//! snap identically. See `docs/design/blocks/viewport-axes.md`.
//!
//! Everything here is `Copy` or borrowed and allocation-free, except the labels that return
//! a `String`; tick functions write into caller buffers.

mod frequency;
mod value;
mod viewport;

pub use frequency::{FrequencyTicks, LogFrequency, frequency_ticks, hz_label};
pub use value::{
    AxisMap, LinearAxis, LogAxis, TaperAxis, ValueAxis, ValueRange, compact_label,
    value_ticks_into, window,
};
pub use viewport::{Viewport, WheelZoom};

use crate::ViewTransform;

/// How ruler labels read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeFormat {
    /// `1:02.5` style.
    Seconds,
    /// Frame numbers at a frame rate.
    Frames(f64),
    /// Calendar days (time in seconds since the epoch, UTC).
    Days,
    /// Time is measured in beats. The host converts between beats and seconds at its tempo.
    /// Zero resolution or meter is treated as one.
    Musical {
        ticks_per_beat: u32,
        beats_per_bar: u32,
    },
}

/// One linear axis: a window over world units. Units are the caller's (seconds for a
/// timeline, ticks, beats, pitch rows); pixel `0` is `start`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    /// World value at pixel 0 (the left or top edge of the view).
    pub start: f64,
    /// World units per pixel.
    pub scale: f64,
    /// View width in pixels.
    pub width: f64,
    pub min_scale: f64,
    pub max_scale: f64,
}

impl Axis {
    pub fn new(start: f64, end: f64, width: f64) -> Axis {
        let width = if width.is_finite() && width > 0.0 {
            width
        } else {
            1.0
        };
        let span = if end.is_finite() && start.is_finite() && end > start {
            end - start
        } else {
            1.0
        };
        let mut a = Axis {
            start: if start.is_finite() { start } else { 0.0 },
            scale: span / width,
            width,
            min_scale: 1e-6,
            max_scale: 1e9,
        };
        a.scale = a.scale.clamp(a.min_scale, a.max_scale);
        a
    }

    pub fn end(&self) -> f64 {
        self.start + self.width * self.scale
    }

    pub fn x(&self, t: f64) -> f64 {
        (t - self.start) / self.scale
    }

    pub fn t(&self, x: f64) -> f64 {
        self.start + x * self.scale
    }

    /// Pixels per world unit (`1 / scale`).
    pub fn scale_px(&self) -> f64 {
        1.0 / self.scale.max(f64::MIN_POSITIVE)
    }

    /// This axis as a transform on x (y is the identity).
    pub fn transform(&self) -> ViewTransform {
        ViewTransform::new(
            (self.start, 0.0),
            (self.scale_px(), 1.0),
            (self.width as f32, 0.0),
        )
    }

    /// Take the window from a transform's x: start, scale and width. Limits are kept, and the
    /// scale is clamped to them. Returns whether anything changed.
    pub fn set_from_transform_x(&mut self, t: &ViewTransform) -> bool {
        self.set_window(t.origin.0, t.scale.0, f64::from(t.size.0))
    }

    /// Take the window from a transform's y (its magnitude: a flipped axis reads the same).
    pub fn set_from_transform_y(&mut self, t: &ViewTransform) -> bool {
        self.set_window(t.origin.1, t.scale.1, f64::from(t.size.1))
    }

    fn set_window(&mut self, start: f64, px_per_unit: f64, width: f64) -> bool {
        let before = *self;
        if start.is_finite() {
            self.start = start;
        }
        let px = px_per_unit.abs();
        if px.is_finite() && px > 0.0 {
            self.scale = (1.0 / px).clamp(self.min_scale, self.max_scale);
        }
        self.set_width(width);
        *self != before
    }

    /// Zoom by `factor` (> 1 zooms in) keeping the time under pixel `x` fixed.
    pub fn zoom_at(&mut self, x: f64, factor: f64) -> bool {
        if !factor.is_finite() || factor <= 0.0 || !x.is_finite() {
            return false;
        }
        let anchor = self.t(x);
        let scale = (self.scale / factor).clamp(self.min_scale, self.max_scale);
        if scale == self.scale {
            return false;
        }
        self.scale = scale;
        self.start = anchor - x * scale;
        true
    }

    /// Scroll by `dx` pixels (positive moves the view towards larger world values).
    pub fn pan_px(&mut self, dx: f64) {
        if dx.is_finite() {
            self.start += dx * self.scale;
        }
    }

    /// Show world `[a, b]` across the view with `margin_px` pixels each side (at least one
    /// pixel of content remains). Clamped to the scale limits.
    pub fn fit_px(&mut self, a: f64, b: f64, margin_px: f64) {
        if !(a.is_finite() && b.is_finite()) || b < a {
            return;
        }
        let margin = margin_px.clamp(0.0, ((self.width - 1.0) / 2.0).max(0.0));
        let span = (b - a).max(f64::MIN_POSITIVE);
        self.scale =
            (span / (self.width - 2.0 * margin).max(1.0)).clamp(self.min_scale, self.max_scale);
        self.start = (a + b) / 2.0 - self.width * self.scale / 2.0;
    }

    /// Pan the least that brings `[a, b]` into view with `margin_px` pixels to spare. A span
    /// wider than the view aligns its start. Returns whether the view moved.
    pub fn reveal(&mut self, a: f64, b: f64, margin_px: f64) -> bool {
        if !(a.is_finite() && b.is_finite()) || b < a {
            return false;
        }
        let pad = margin_px.max(0.0).min(self.width / 2.0) * self.scale;
        let before = self.start;
        if b - a + 2.0 * pad >= self.width * self.scale || a - pad < self.start {
            self.start = a - pad;
        } else if b + pad > self.end() {
            self.start = b + pad - self.width * self.scale;
        }
        self.start != before
    }

    /// Keep the view inside world `[lo, hi]`: zooming out stops at the whole range, and the
    /// start is pushed back inside. Returns whether anything changed.
    pub fn clamp_to(&mut self, lo: f64, hi: f64) -> bool {
        if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
            return false;
        }
        let before = (self.start, self.scale);
        let widest = ((hi - lo) / self.width).max(self.min_scale);
        if self.scale > widest {
            self.scale = widest;
        }
        let span = self.width * self.scale;
        self.start = self.start.min(hi - span).max(lo);
        (self.start, self.scale) != before
    }

    pub fn set_width(&mut self, width: f64) {
        if width.is_finite() && width > 0.0 {
            self.width = width;
        }
    }

    /// Fit `[a, b]` with `margin` fraction of padding on each side.
    pub fn fit(&mut self, a: f64, b: f64, margin: f64) {
        if !(a.is_finite() && b.is_finite()) || b <= a {
            return;
        }
        let pad = (b - a) * margin.clamp(0.0, 0.45);
        self.scale = ((b - a + 2.0 * pad) / self.width).clamp(self.min_scale, self.max_scale);
        self.start = a - pad;
    }

    /// Major tick step (seconds) giving ticks roughly every `min_px` pixels, chosen from a
    /// "nice" ladder for the format (1/2/5 decades; frames; minutes/hours; days/weeks).
    pub fn tick_step(&self, min_px: f64, format: TimeFormat) -> f64 {
        let target = (min_px.max(1.0) * self.scale).max(f64::MIN_POSITIVE);
        let nice_125 = |t: f64| {
            let p = 10f64.powf(t.log10().floor());
            [1.0, 2.0, 5.0, 10.0]
                .iter()
                .map(|m| m * p)
                .find(|s| *s >= t)
                .unwrap_or(10.0 * p)
        };
        match format {
            TimeFormat::Frames(fps) if fps > 0.0 => {
                let frames = (target * fps).max(1.0);
                nice_125(frames) / fps
            }
            TimeFormat::Musical {
                ticks_per_beat,
                beats_per_bar,
            } => {
                let bar = f64::from(beats_per_bar.max(1));
                if target > 1.0 {
                    return bar * nice_125((target / bar).max(1.0));
                }
                let mut ticks = ticks_per_beat.max(1);
                let mut step = 1.0;
                while ticks > 1 {
                    let divisor = [2, 3, 5]
                        .into_iter()
                        .find(|d| ticks.is_multiple_of(*d))
                        .unwrap_or(ticks);
                    let subdivision = step / f64::from(divisor);
                    if subdivision < target {
                        break;
                    }
                    ticks /= divisor;
                    step = subdivision;
                }
                step
            }
            TimeFormat::Days => {
                const DAY: f64 = 86_400.0;
                [
                    3600.0,
                    6.0 * 3600.0,
                    DAY,
                    7.0 * DAY,
                    30.0 * DAY,
                    365.0 * DAY,
                ]
                .into_iter()
                .find(|s| *s >= target)
                .unwrap_or_else(|| nice_125(target / (365.0 * DAY)) * 365.0 * DAY)
            }
            _ => {
                if target >= 60.0 {
                    [60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0]
                        .into_iter()
                        .find(|s| *s >= target)
                        .unwrap_or_else(|| nice_125(target / 3600.0) * 3600.0)
                } else {
                    nice_125(target)
                }
            }
        }
    }

    /// Major ticks for a ruler, into `out` (cleared first; reuse it). Long day-format
    /// intervals use the first day of a Gregorian month or year at midnight UTC.
    pub fn major_ticks_into(&self, min_px: f64, format: TimeFormat, out: &mut Vec<f64>) {
        let step = self.tick_step(min_px, format);
        const DAY: f64 = 86_400.;
        if !matches!(format, TimeFormat::Days) || step < 30. * DAY {
            return self.ticks_into(step, out);
        }
        out.clear();
        let end = self.end();
        if !step.is_finite() || self.start.abs().max(end.abs()) >= 1e15 {
            return;
        }
        let stride = if step < 365. * DAY {
            1
        } else {
            (step / (365. * DAY)).round().min(1e9) as i64 * 12
        };
        let index = |seconds: f64| {
            let (year, month, _) = civil_from_days((seconds / DAY).floor() as i64);
            year * 12 + i64::from(month) - 1
        };
        let first = index(self.start).div_euclid(stride) * stride;
        let last = index(end);
        if (last - first) / stride > 10_000 {
            return;
        }
        out.extend(
            (first..=last)
                .step_by(stride as usize)
                .map(|month| days_from_month(month) as f64 * DAY)
                .filter(|&tick| (self.start..=end).contains(&tick)),
        );
    }

    /// Tick positions within the view for `step` (aligned to multiples of the step), into
    /// `out` (cleared first). More than 10,000 ticks, or a bad step, gives none.
    pub fn ticks_into(&self, step: f64, out: &mut Vec<f64>) {
        out.clear();
        if !(step.is_finite() && step > 0.0) {
            return;
        }
        let (first, last) = ((self.start / step).ceil(), (self.end() / step).floor());
        if !(first.is_finite() && last.is_finite()) || last - first > 10_000.0 {
            return;
        }
        let (first, last) = (first as i64, last as i64);
        out.extend((first..=last).map(|i| i as f64 * step));
    }
}

/// Snap `t` to the nearest of `targets` or grid multiples of `grid`, if within `threshold`
/// (seconds). Returns the snapped time and whether it snapped.
pub fn snap(t: f64, grid: Option<f64>, targets: &[f64], threshold: f64) -> (f64, bool) {
    let mut best = (t, f64::INFINITY);
    if let Some(g) = grid.filter(|g| g.is_finite() && *g > 0.0) {
        let c = (t / g).round() * g;
        best = (c, (c - t).abs());
    }
    for &c in targets {
        let d = (c - t).abs();
        if d < best.1 {
            best = (c, d);
        }
    }
    if best.1 <= threshold {
        (best.0, true)
    } else {
        (t, false)
    }
}

/// `1:02.500`-style label for seconds.
pub fn label(t: f64, format: TimeFormat) -> String {
    match format {
        TimeFormat::Frames(fps) if fps > 0.0 => format!("{}", (t * fps).round() as i64),
        TimeFormat::Musical {
            ticks_per_beat,
            beats_per_bar,
        } => {
            let resolution = i128::from(ticks_per_beat.max(1));
            let meter = i128::from(beats_per_bar.max(1));
            let ticks = (t * resolution as f64).round() as i64;
            let ticks = i128::from(ticks);
            let beat = ticks.div_euclid(resolution);
            format!(
                "{}:{}:{}",
                beat.div_euclid(meter) + 1,
                beat.rem_euclid(meter) + 1,
                ticks.rem_euclid(resolution)
            )
        }
        TimeFormat::Days => {
            let days = (t / 86_400.0).floor() as i64;
            let (y, m, d) = civil_from_days(days);
            format!("{y:04}-{m:02}-{d:02}")
        }
        _ => {
            let neg = t < 0.0;
            let t = (t.abs() * 1000.0).round() / 1000.0; // ms precision: 59.9996 -> 1:00
            let m = (t / 60.0).floor();
            let s = t - m * 60.0;
            let body = if s.fract().abs() < 1e-9 {
                format!("{}:{:02}", m as i64, s as i64)
            } else {
                format!("{}:{:06.3}", m as i64, s)
            };
            if neg { format!("-{body}") } else { body }
        }
    }
}

/// Days since 1970-01-01 → (year, month, day) (Howard Hinnant's algorithm).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// Inverse of civil_from_days for the first day of a month.
fn days_from_month(index: i64) -> i64 {
    let month = index.rem_euclid(12) + 1;
    let year = index.div_euclid(12) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    era * 146_097 + 365 * yoe + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_ticks_follow_utc_calendar() {
        let start = 1_701_993_600.; // 2023-12-08
        let end = 1_709_337_600.; // 2024-03-02
        let mut axis = Axis::new(start, end, 100.);
        axis.scale = (end - start) / 100.;
        let mut ticks = Vec::new();
        axis.major_ticks_into(30., TimeFormat::Days, &mut ticks);
        assert_eq!(ticks, [1_704_067_200., 1_706_745_600., 1_709_251_200.]);

        let end = 1_768_000_000.;
        let mut axis = Axis::new(start, end, 100.);
        axis.scale = (end - start) / 100.;
        axis.major_ticks_into(40., TimeFormat::Days, &mut ticks);
        assert_eq!(ticks, [1_704_067_200., 1_735_689_600., 1_767_225_600.]);
    }

    #[test]
    fn mapping_round_trips_and_zoom_keeps_anchor() {
        let mut a = Axis::new(10.0, 20.0, 1000.0);
        assert_eq!(a.x(10.0), 0.0);
        assert!((a.t(a.x(13.7)) - 13.7).abs() < 1e-9);
        let before = a.t(250.0);
        assert!(a.zoom_at(250.0, 4.0));
        assert!((a.t(250.0) - before).abs() < 1e-9, "anchor stays put");
        assert!(!a.zoom_at(250.0, 0.0) && !a.zoom_at(f64::NAN, 2.0));
        a.pan_px(100.0);
        assert!((a.t(250.0) - before - 100.0 * a.scale).abs() < 1e-9);
    }

    #[test]
    fn zoom_clamps_and_degenerate_inputs_are_safe() {
        let mut a = Axis::new(0.0, 1.0, 100.0);
        for _ in 0..200 {
            a.zoom_at(50.0, 10.0);
        }
        assert_eq!(a.scale, a.min_scale);
        let bad = Axis::new(f64::NAN, -5.0, 0.0);
        assert!(bad.scale.is_finite() && bad.width > 0.0 && bad.start.is_finite());
        let mut f = Axis::new(0.0, 1.0, 1000.0);
        f.fit(100.0, 200.0, 0.1);
        assert!((f.start - 90.0).abs() < 1e-9 && (f.end() - 210.0).abs() < 1e-6);
    }

    #[test]
    fn ticks_are_nice_and_aligned() {
        let a = Axis::new(0.0, 10.0, 1000.0); // 0.01 s/px
        let step = a.tick_step(80.0, TimeFormat::Seconds);
        assert_eq!(step, 1.0);
        let mut ticks = Vec::new();
        a.ticks_into(step, &mut ticks);
        assert_eq!(ticks, (0..=10).map(f64::from).collect::<Vec<_>>());
        let f = Axis::new(0.0, 10.0, 1000.0);
        let fs = f.tick_step(60.0, TimeFormat::Frames(24.0));
        assert!(
            ((fs * 24.0) - (fs * 24.0).round()).abs() < 1e-9,
            "whole frames"
        );
        let d = Axis::new(0.0, 90.0 * 86_400.0, 1000.0);
        assert_eq!(
            d.tick_step(60.0, TimeFormat::Days),
            7.0 * 86_400.0,
            "weekly ticks over a quarter"
        );
        let m = Axis::new(0.0, 7200.0, 1000.0);
        assert_eq!(
            m.tick_step(80.0, TimeFormat::Seconds),
            600.0,
            "10-minute ticks over two hours"
        );
        a.ticks_into(f64::NAN, &mut ticks);
        assert!(ticks.is_empty(), "pathological steps produce no ticks");
        a.ticks_into(1e-9, &mut ticks);
        assert!(ticks.is_empty());
    }

    #[test]
    fn snapping_prefers_the_closest_target_within_threshold() {
        assert_eq!(snap(1.04, Some(0.5), &[], 0.1), (1.0, true));
        assert_eq!(
            snap(1.04, Some(0.5), &[1.05], 0.1),
            (1.05, true),
            "explicit target closer than grid"
        );
        assert_eq!(snap(1.3, Some(0.5), &[], 0.1), (1.3, false));
        assert_eq!(snap(2.0, None, &[], 1.0), (2.0, false));
    }

    #[test]
    fn musical_labels_and_spacing() {
        for ticks in [480, 960] {
            for meter in [4, 7] {
                let format = TimeFormat::Musical {
                    ticks_per_beat: ticks,
                    beats_per_bar: meter,
                };
                assert_eq!(label(0., format), "1:1:0");
                assert_eq!(label(3.5, format), format!("1:4:{}", ticks / 2));
                assert_eq!(
                    label(1000., format),
                    format!("{}:{}:0", 1000 / meter + 1, 1000 % meter + 1)
                );
                for (span, step) in [(0.25, 0.25), (1., 1.), (3., f64::from(meter))] {
                    assert_eq!(Axis::new(0., span, 100.).tick_step(100., format), step);
                }
            }
        }
    }
    #[test]
    fn reveal_pans_the_least_and_clamp_keeps_the_view_inside() {
        let mut a = Axis::new(0.0, 10.0, 100.0); // 0.1 units/px
        assert!(!a.reveal(2.0, 3.0, 5.0), "already visible");
        assert!(a.reveal(12.0, 13.0, 10.0));
        assert!(
            (a.end() - 14.0).abs() < 1e-9,
            "end lands one margin past the span"
        );
        assert!(a.reveal(-5.0, -4.0, 0.0));
        assert_eq!(a.start, -5.0);
        let mut c = Axis::new(-5.0, 100.0, 100.0);
        assert!(c.clamp_to(0.0, 50.0));
        assert_eq!(
            (c.start, c.end()),
            (0.0, 50.0),
            "zoom-out stops at the bounds"
        );
        let mut f = Axis::new(0.0, 1.0, 100.0);
        f.fit_px(10.0, 20.0, 10.0);
        assert!((f.x(10.0) - 10.0).abs() < 1e-9 && (f.x(20.0) - 90.0).abs() < 1e-9);
        assert!((f.scale_px() - 8.0).abs() < 1e-9);
    }

    #[test]
    fn the_transform_is_the_axis_on_x() {
        let a = Axis::new(5.0, 15.0, 200.0);
        let t = a.transform();
        assert_eq!(t.to_local((10.0, 3.0)), (100.0, 3.0));
        let mut b = Axis::new(0.0, 1.0, 1.0);
        assert!(b.set_from_transform_x(&t));
        assert!((b.start - 5.0).abs() < 1e-12 && (b.end() - 15.0).abs() < 1e-9);
        assert!(!b.set_from_transform_x(&t), "no change the second time");
    }

    #[test]
    fn labels() {
        assert_eq!(label(62.5, TimeFormat::Seconds), "1:02.500");
        assert_eq!(label(60.0, TimeFormat::Seconds), "1:00");
        assert_eq!(label(-1.0, TimeFormat::Seconds), "-0:01");
        assert_eq!(label(2.0, TimeFormat::Frames(30.0)), "60");
        assert_eq!(label(0.0, TimeFormat::Days), "1970-01-01");
        assert_eq!(label(19_723.0 * 86_400.0, TimeFormat::Days), "2024-01-01");
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}

#[cfg(test)]
mod review_regressions {
    use super::*;

    #[test]
    fn tiny_step_on_huge_range_returns_empty() {
        let mut ticks = vec![1.0];
        Axis::new(-1e10, 1e10, 1000.).ticks_into(1e-9, &mut ticks);
        assert!(ticks.is_empty());
    }

    #[test]
    fn labels_round_to_ms() {
        assert_eq!(label(59.9996, TimeFormat::Seconds), "1:00");
    }
}
