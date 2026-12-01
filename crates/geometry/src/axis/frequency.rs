//! Log frequency (moved from the spectrum module): a [`ValueAxis`] for hertz on either axis,
//! the decade and octave grids, and compact labels.

use std::fmt::Write;

use super::ValueAxis;

/// A logarithmic frequency axis from `lo` to `hi` hertz across `width` pixels. As a
/// [`ValueAxis`] the coordinate is the fraction of the range (`lo` is 0, `hi` is 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogFrequency {
    pub lo: f64,
    pub hi: f64,
    pub width: f64,
}

impl LogFrequency {
    /// A bad range is clamped: `lo` to 20 Hz when it is not positive, `hi` above `lo`.
    pub fn new(lo: f64, hi: f64, width: f64) -> Self {
        let lo = if lo.is_finite() && lo > 0.0 { lo } else { 20.0 };
        let hi = if hi.is_finite() && hi > lo {
            hi
        } else {
            lo * 1000.0
        };
        Self {
            lo,
            hi,
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// The `x` of `hz` (outside `0..=width` for frequencies outside the range).
    pub fn x(&self, hz: f64) -> f64 {
        self.to_axis(hz) * self.width
    }

    /// The frequency at `x`.
    pub fn hz(&self, x: f64) -> f64 {
        if self.width <= 0.0 {
            return self.lo;
        }
        self.from_axis(x / self.width)
    }
}

impl ValueAxis for LogFrequency {
    fn to_axis(&self, hz: f64) -> f64 {
        (hz.max(f64::MIN_POSITIVE) / self.lo).ln() / (self.hi / self.lo).ln()
    }
    fn from_axis(&self, a: f64) -> f64 {
        self.lo * (self.hi / self.lo).powf(a)
    }
    fn label(&self, hz: f64, out: &mut String) {
        hz_label(hz, out);
    }
}

/// Which frequencies the grid marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrequencyTicks {
    /// 1 to 9 times each power of ten; the powers are major and labelled.
    #[default]
    Decades,
    /// The nominal octave centres (31.5 Hz, 63 Hz, 125 Hz, ... 16 kHz), all labelled.
    Octaves,
}

const OCTAVES: [f64; 14] = [
    8.0, 16.0, 31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0, 32000.0,
    64000.0,
];

/// The grid frequencies from `lo` to `hi` as `(hz, major)`, into `out` (cleared first).
pub fn frequency_ticks(lo: f64, hi: f64, ticks: FrequencyTicks, out: &mut Vec<(f64, bool)>) {
    out.clear();
    if !(lo > 0.0 && hi > lo && hi.is_finite()) {
        return;
    }
    let inside = |f: f64| f >= lo * (1.0 - 1e-9) && f <= hi * (1.0 + 1e-9);
    match ticks {
        FrequencyTicks::Decades => {
            let first = lo.log10().floor() as i32;
            let last = (hi.log10().ceil() as i32).min(first + 12);
            for e in first..=last {
                let decade = 10f64.powi(e);
                for m in 1..=9 {
                    let f = f64::from(m) * decade;
                    if inside(f) {
                        out.push((f, m == 1));
                    }
                }
            }
        }
        FrequencyTicks::Octaves => {
            out.extend(OCTAVES.iter().filter(|f| inside(**f)).map(|f| (*f, true)));
        }
    }
}

/// A compact frequency label into `out` (cleared first): `20`, `440`, `1k`, `1.2k`, `20k`.
/// Writes into the caller's buffer, so a reused one allocates nothing.
pub fn hz_label(hz: f64, out: &mut String) {
    out.clear();
    if !hz.is_finite() {
        out.push('-');
        return;
    }
    if hz.abs() >= 1000.0 {
        let k = (hz / 100.0).round() / 10.0;
        if k.fract() == 0.0 {
            let _ = write!(out, "{k:.0}k");
        } else {
            let _ = write!(out, "{k:.1}k");
        }
    } else if hz.abs() < 10.0 && hz.fract() != 0.0 {
        let _ = write!(out, "{hz:.1}");
    } else {
        let _ = write!(out, "{hz:.0}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn the_log_axis_maps_decades_evenly_and_round_trips() {
        let axis = LogFrequency::new(20.0, 20_000.0, 300.0);
        assert!(close(axis.x(20.0), 0.0));
        assert!(close(axis.x(200.0), 100.0));
        assert!(close(axis.x(2_000.0), 200.0));
        assert!(close(axis.x(20_000.0), 300.0));
        assert!(close(axis.hz(150.0), (20.0f64 * 20_000.0).sqrt()));
        assert!(close(axis.from_axis(axis.to_axis(440.0)), 440.0));
        let bad = LogFrequency::new(0.0, -1.0, 100.0);
        assert_eq!((bad.lo, bad.hi), (20.0, 20_000.0));
    }

    #[test]
    fn ticks_mark_decades_and_octaves() {
        let mut ticks = Vec::new();
        frequency_ticks(20.0, 24_000.0, FrequencyTicks::Decades, &mut ticks);
        let majors: Vec<f64> = ticks.iter().filter(|t| t.1).map(|t| t.0).collect();
        assert_eq!(majors, [100.0, 1_000.0, 10_000.0]);
        assert_eq!(ticks.first(), Some(&(20.0, false)));
        assert_eq!(ticks.last(), Some(&(20_000.0, false)));
        frequency_ticks(20.0, 24_000.0, FrequencyTicks::Octaves, &mut ticks);
        assert_eq!(ticks.first(), Some(&(31.5, true)));
        assert_eq!(ticks.last(), Some(&(16_000.0, true)));
        frequency_ticks(0.0, 10.0, FrequencyTicks::Decades, &mut ticks);
        assert!(ticks.is_empty());
    }

    #[test]
    fn labels_are_compact() {
        let mut s = String::new();
        for (hz, want) in [
            (20.0, "20"),
            (440.0, "440"),
            (1000.0, "1k"),
            (1250.0, "1.3k"),
            (20_000.0, "20k"),
            (31.5, "32"),
            (2.5, "2.5"),
        ] {
            hz_label(hz, &mut s);
            assert_eq!(s, want, "{hz}");
        }
    }
}
