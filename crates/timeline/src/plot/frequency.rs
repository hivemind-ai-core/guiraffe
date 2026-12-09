//! Frequency plots (#280): a [`PlotSurface`] whose x is log frequency and whose y is decibels,
//! for response editors (EQ, filters) with a live spectrum behind the curve.
//!
//! The plot's x axis is in **log10 hertz** ([`hz_to_x`]), so every layer, static or live,
//! maps frequency through the same [`PlotContext`] and [`ViewTransform`](guiraffe_geometry::ViewTransform),
//! and pans and zooms move them together. The y range is in dB (a gain range such as ±24 dB).
//!
//! ```ignore
//! let mut plot = frequency_plot(20.0, 20_000.0, -24.0, 24.0);
//! plot.add_layer(FrequencyGrid::default());
//! plot.add_layer(curve); // points at (hz_to_x(hz), gain_db)
//! plot.add_live_layer(LiveSpectrumLayer::new(&bins, options), cx);
//! ```

use super::{Ink, Layer, PlotContext, PlotSurface, Primitive};
use crate::{Axis, ValueRange, spectrum::db_step};
use guiraffe_components::mapping::{Unit, ValueMap, ValueMapping as _};
use guiraffe_geometry::axis::{FrequencyTicks, frequency_ticks};

/// The plot x of `hz`: its base-10 logarithm (non-positive frequencies read as 1e-6 Hz).
pub fn hz_to_x(hz: f64) -> f64 {
    hz.max(1e-6).log10()
}

/// The frequency at plot x `x`.
pub fn x_to_hz(x: f64) -> f64 {
    10f64.powf(x)
}

/// An x axis from `lo_hz` to `hi_hz` (log10 hertz; the plot sets its width).
pub fn frequency_axis(lo_hz: f64, hi_hz: f64) -> Axis {
    Axis::new(hz_to_x(lo_hz), hz_to_x(hi_hz), 0.0)
}

/// A plot from `lo_hz` to `hi_hz` across (fitted to its width at every size, see
/// [`PlotSurface::fit_x`]) and `lo_db` to `hi_db` up, with no layers.
pub fn frequency_plot(lo_hz: f64, hi_hz: f64, lo_db: f64, hi_db: f64) -> PlotSurface {
    let mut plot = PlotSurface::new(frequency_axis(lo_hz, hi_hz));
    plot.fit_x = Some((hz_to_x(lo_hz), hz_to_x(hi_hz)));
    plot.range = Some(ValueRange::new(lo_db, hi_db, 0.0));
    plot
}

/// The grid of a frequency plot: frequency lines (decades or octaves) across the plot's x, dB
/// lines up its y range at a step chosen for the height ([`db_step`]), a stronger 0 dB line,
/// and labels by the shared formatters (`1 kHz`, `+12 dB`). It reads both ranges from the plot
/// (see the [module docs](self)), so it never disagrees with the curve or the spectrum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrequencyGrid {
    pub ticks: FrequencyTicks,
    /// Frequency and dB labels (on by default; off for compact mounts).
    pub labels: bool,
    /// Draw 0 dB in the major ink (on by default).
    pub zero_line: bool,
    /// The least distance between dB lines, in pixels (24 by default).
    pub db_spacing: f32,
}

impl Default for FrequencyGrid {
    fn default() -> Self {
        Self {
            ticks: FrequencyTicks::Decades,
            labels: true,
            zero_line: true,
            db_spacing: 24.0,
        }
    }
}

impl FrequencyGrid {
    pub fn ticks(mut self, ticks: FrequencyTicks) -> Self {
        self.ticks = ticks;
        self
    }
    pub fn labels(mut self, labels: bool) -> Self {
        self.labels = labels;
        self
    }
    pub fn zero_line(mut self, zero_line: bool) -> Self {
        self.zero_line = zero_line;
        self
    }
    pub fn db_spacing(mut self, pixels: f32) -> Self {
        self.db_spacing = pixels;
        self
    }

    /// The dB lines of `range` in a plot `height` tall: `(db, y)` from the top, into `out`
    /// (cleared first).
    pub fn db_lines(&self, range: &ValueRange, height: f64, out: &mut Vec<(f64, f64)>) {
        out.clear();
        let span = range.hi - range.lo;
        if !(span.is_finite() && span > 0.0 && height > 0.0) {
            return;
        }
        let step = f64::from(db_step(
            span as f32,
            height as f32,
            self.db_spacing.max(1.0),
        ));
        let mut range = *range;
        range.height = height;
        let mut db = (range.hi / step).floor() * step;
        while db >= range.lo - 1e-9 && out.len() < 1024 {
            out.push((db, range.y(db).round()));
            db -= step;
        }
    }
}

/// Label metrics of the plot's 11 px text: an estimated advance per character, and the line.
const CHAR_W: f64 = 6.5;
const LINE_H: f64 = 16.0;

impl Layer for FrequencyGrid {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        if p.header {
            return;
        }
        let (w, h) = (p.x.width, p.height);
        let mut ticks = Vec::new();
        frequency_ticks(
            x_to_hz(p.x.start),
            x_to_hz(p.x.end()),
            self.ticks,
            &mut ticks,
        );
        let hertz = ValueMap::new(1.0, 1e6).unit(Unit::Hertz);
        let labels = self.labels && h >= 2.0 * LINE_H;
        let mut label_end = f64::NEG_INFINITY;
        for (hz, major) in ticks {
            let x = p.x.x(hz_to_x(hz)).round();
            out.push(Primitive::Line {
                from: (x, 0.),
                to: (x, h),
                ink: if major { Ink::Border } else { Ink::Minor },
            });
            if labels && major {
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
        let Some(range) = p.y else { return };
        let mut lines = Vec::new();
        self.db_lines(&range, h, &mut lines);
        let decibels = ValueMap::new(-1000.0, 1000.0)
            .unit(Unit::Decibels)
            .decimals(0);
        for (db, y) in lines {
            let zero = self.zero_line && db.abs() < 1e-9;
            if y > 0.0 && y < h {
                out.push(Primitive::Line {
                    from: (0., y),
                    to: (w, y),
                    ink: if zero { Ink::Dimmed } else { Ink::Minor },
                });
            }
            // Clear of the frequency labels along the bottom.
            if labels && y + LINE_H <= h - LINE_H {
                out.push(Primitive::Text {
                    x: 3.,
                    y: y + 1.,
                    text: decibels.format(db).into(),
                    ink: Ink::Dimmed,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(lo_hz: f64, hi_hz: f64, db: (f64, f64), w: f64, h: f64) -> PlotContext {
        let x = frequency_plot(lo_hz, hi_hz, db.0, db.1).x_axis(w);
        PlotContext {
            x,
            y: Some(ValueRange::new(db.0, db.1, h)),
            height: h,
            row_height: 1.,
            row_offset: 0.,
            header: false,
        }
    }

    #[test]
    fn hz_round_trips_through_the_plot_x() {
        for hz in [20.0, 440.0, 1000.0, 20_000.0] {
            assert!((x_to_hz(hz_to_x(hz)) - hz).abs() < 1e-9 * hz);
        }
        assert!(hz_to_x(0.0).is_finite());
        let plot = frequency_plot(20.0, 20_000.0, -24.0, 24.0);
        // Fitted to any width.
        for width in [100.0, 640.0] {
            let x = plot.x_axis(width);
            assert!((x.start - 20f64.log10()).abs() < 1e-9);
            assert!((x.end() - 20_000f64.log10()).abs() < 1e-9);
            assert!((x.x(hz_to_x(20_000.0)) - width).abs() < 1e-6);
        }
    }

    #[test]
    fn db_lines_follow_the_height_and_include_zero() {
        let grid = FrequencyGrid::default();
        let mut lines = Vec::new();
        // 48 dB over 240 px: 5 px per dB, so 6 dB steps (30 px).
        grid.db_lines(&ValueRange::new(-24., 24., 0.), 240., &mut lines);
        let dbs: Vec<f64> = lines.iter().map(|l| l.0).collect();
        assert_eq!(dbs, [24., 18., 12., 6., 0., -6., -12., -18., -24.]);
        assert_eq!(lines[4].1, 120.);
        // Shorter: coarser (1.25 px per dB: 20 dB clears 24 px).
        grid.db_lines(&ValueRange::new(-24., 24., 0.), 60., &mut lines);
        assert_eq!(
            lines.iter().map(|l| l.0).collect::<Vec<_>>(),
            [20., 0., -20.]
        );
        // An asymmetric range.
        grid.db_lines(&ValueRange::new(-36., 24., 0.), 120., &mut lines);
        assert_eq!(lines.first().map(|l| l.0), Some(24.));
        assert!(lines.iter().any(|l| l.0 == 0.));
        grid.db_lines(&ValueRange::new(-1., 1., 0.), 0., &mut lines);
        assert!(lines.is_empty());
    }

    #[test]
    fn the_grid_marks_decades_a_stronger_zero_and_toggles_labels() {
        let p = context(20., 20_000., (-24., 24.), 600., 240.);
        let mut out = Vec::new();
        FrequencyGrid::default().prepaint(&p, &mut out);
        let texts: Vec<String> = out
            .iter()
            .filter_map(|c| match c {
                Primitive::Text { text, .. } => Some(text.to_string()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("1") && t.contains("kHz")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.starts_with("+12")), "{texts:?}");
        // 1 kHz sits where the plot's own axis puts it.
        let x1k = p.x.x(hz_to_x(1000.)).round();
        assert!(out.iter().any(|c| matches!(c,
            Primitive::Line { from, ink: Ink::Border, .. } if from.0 == x1k)));
        // 0 dB is a major line, ±6 dB minor.
        let border_rows: Vec<f64> = out
            .iter()
            .filter_map(|c| match c {
                Primitive::Line {
                    from,
                    to,
                    ink: Ink::Dimmed,
                } if from.1 == to.1 => Some(from.1),
                _ => None,
            })
            .collect();
        assert_eq!(border_rows, [120.]);
        let mut bare = Vec::new();
        FrequencyGrid::default()
            .labels(false)
            .zero_line(false)
            .prepaint(&p, &mut bare);
        assert!(!bare.iter().any(|c| matches!(c, Primitive::Text { .. })));
        assert!(!bare.iter().any(|c| matches!(c,
            Primitive::Line { from, to, ink: Ink::Dimmed } if from.1 == to.1)));
    }

    #[test]
    fn the_grid_follows_a_zoomed_plot() {
        let p = context(100., 1000., (-12., 12.), 400., 200.);
        let mut out = Vec::new();
        FrequencyGrid::default().prepaint(&p, &mut out);
        let verticals: Vec<f64> = out
            .iter()
            .filter_map(|c| match c {
                Primitive::Line { from, to, .. } if from.0 == to.0 => Some(from.0),
                _ => None,
            })
            .collect();
        // 100, 200, ... 900, 1000 Hz.
        assert_eq!(verticals.len(), 10);
        assert_eq!(verticals.first(), Some(&0.));
        assert_eq!(verticals.last(), Some(&400.));
    }
}
