//! The snap policy block (docs/design/blocks/snap.md): plain grids, a musical grid over the
//! caller's time-signature map, value steps, host targets, and a bypass modifier. GPUI-free.
//!
//! ```
//! use guiraffe_geometry::{Modifiers, snap::{FixedMeter, Grid, Snap, SnapSource, SnapTargets}};
//!
//! // 4/4 at 480 ticks per quarter; snap to eighth notes.
//! let meter = FixedMeter { ticks_per_quarter: 480.0, quarters_per_bar: 4.0 };
//! let snap = Snap::grid(Grid::Note { division: 8, feel: Default::default() });
//! let s = snap.snap(250.0, &meter, &SnapTargets::EMPTY, 0.1, &Modifiers::NONE);
//! assert_eq!((s.value, s.to), (240.0, SnapSource::Grid));
//! ```
//!
//! Nothing here allocates: [`SnapTargets`] and [`Snap::lines_into`] reuse caller buffers.

use std::ops::Range;

use crate::{Modifier, Modifiers};

/// Where bars and quarter notes fall. The app implements it over its own tempo/meter map,
/// so GUIraffe never owns musical time.
pub trait MeterMap {
    /// The bar containing `t` (world units, such as ticks).
    fn bar_at(&self, t: f64) -> BarSpan;
}

/// One bar: its start, its length, and the quarter-note length inside it (world units).
/// A 7/8 bar at 480 ticks per quarter is `len: 1680.0, quarter: 480.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSpan {
    pub start: f64,
    pub len: f64,
    pub quarter: f64,
}

/// A constant meter, for apps without a map. `quarters_per_bar` is 4 for 4/4, 3.5 for 7/8.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedMeter {
    pub ticks_per_quarter: f64,
    pub quarters_per_bar: f64,
}

impl FixedMeter {
    /// 4/4 at one unit per quarter: the meter for axes that only use [`Grid::Every`].
    pub const NONE: Self = Self {
        ticks_per_quarter: 1.0,
        quarters_per_bar: 4.0,
    };
}

impl MeterMap for FixedMeter {
    fn bar_at(&self, t: f64) -> BarSpan {
        let quarter = self.ticks_per_quarter.max(f64::MIN_POSITIVE);
        let len = quarter * self.quarters_per_bar.max(f64::MIN_POSITIVE);
        let start = (t / len).floor() * len;
        BarSpan {
            start: if start.is_finite() { start } else { 0.0 },
            len,
            quarter,
        }
    }
}

/// A grid division.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Grid {
    /// Every `step` world units (seconds, frames, value steps). Not finite or positive: off.
    Every(f64),
    /// Bar lines from the [`MeterMap`].
    Bar,
    /// A note value: `division` 4 is a quarter, 8 an eighth, 1 a whole note, with a feel.
    /// Counted from each bar's start, so it stays aligned across meter changes.
    Note { division: u32, feel: Feel },
}

/// The feel of a [`Grid::Note`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Feel {
    #[default]
    Straight,
    /// Two thirds of the straight value.
    Triplet,
    /// One and a half times the straight value.
    Dotted,
}

/// Whether the grid always applies or only near the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum SnapMode {
    /// Always snap to the grid (targets within the radius win when nearer).
    #[default]
    Always,
    /// Snap to the grid or a target only within the radius.
    Magnetic,
}

/// How a grid line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GridLevel {
    Bar,
    Beat,
    Sub,
}

/// One snapping policy for one axis. Cheap to copy; held by the widget or app.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Snap {
    /// The grid (`None`: no grid).
    pub grid: Option<Grid>,
    /// Snap to host targets (clip edges, markers, the playhead) within `radius_px`.
    pub targets: bool,
    /// The target (and magnetic grid) radius, in pixels.
    pub radius_px: f32,
    pub mode: SnapMode,
    /// Holding this modifier turns snapping off for the gesture (read live, per move).
    /// `None`: snapping can't be bypassed.
    pub bypass: Option<Modifier>,
}

impl Default for Snap {
    /// [`Snap::OFF`].
    fn default() -> Self {
        Self::OFF
    }
}

/// Host snap targets: points kept sorted for binary search. Reuse it across drags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapTargets {
    points: Vec<f64>,
    sorted: bool,
}

impl SnapTargets {
    /// No targets.
    pub const EMPTY: Self = Self {
        points: Vec::new(),
        sorted: true,
    };

    pub fn new() -> Self {
        Self::EMPTY
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.sorted = true;
    }

    /// Add a point (non-finite points are ignored). Call [`Self::sort`] before snapping.
    pub fn push(&mut self, t: f64) {
        if t.is_finite() {
            self.sorted = self.sorted && self.points.last().is_none_or(|&l| l <= t);
            self.points.push(t);
        }
    }

    /// Sort the points (once per drag start); unsorted targets fall back to a linear scan.
    pub fn sort(&mut self) {
        if !self.sorted {
            self.points.sort_by(f64::total_cmp);
            self.sorted = true;
        }
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn as_slice(&self) -> &[f64] {
        &self.points
    }

    /// The point nearest `t`.
    pub fn nearest(&self, t: f64) -> Option<f64> {
        let closer = |a: f64, b: f64| if (a - t).abs() <= (b - t).abs() { a } else { b };
        if !self.sorted {
            return self.points.iter().copied().reduce(closer);
        }
        let i = self.points.partition_point(|&p| p < t);
        match (i.checked_sub(1).map(|j| self.points[j]), self.points.get(i)) {
            (Some(a), Some(&b)) => Some(closer(a, b)),
            (a, b) => a.or(b.copied()),
        }
    }
}

/// What a snap did, so painters can show a guide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    pub value: f64,
    pub to: SnapSource,
}

/// Where a snapped value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SnapSource {
    /// Not snapped (nothing in range, or snapping off).
    None,
    Grid,
    Target,
    /// The bypass modifier was held.
    Bypassed,
}

impl Snapped {
    pub fn snapped(&self) -> bool {
        matches!(self.to, SnapSource::Grid | SnapSource::Target)
    }
}

const FEEL_TRIPLET: f64 = 2.0 / 3.0;
const FEEL_DOTTED: f64 = 1.5;
const MAX_LINES: usize = 20_000;

impl Snap {
    /// Off: no grid, no targets, a 6 px radius; Shift bypasses once something is on.
    pub const OFF: Self = Self {
        grid: None,
        targets: false,
        radius_px: 6.0,
        mode: SnapMode::Always,
        bypass: Some(Modifier::Shift),
    };

    /// Snap to `grid` always, with no targets.
    pub fn grid(grid: Grid) -> Self {
        Self {
            grid: Some(grid),
            ..Self::default()
        }
    }

    /// Snap to `Every(step)` (a value step, a frame, a second).
    pub fn every(step: f64) -> Self {
        Self::grid(Grid::Every(step))
    }

    /// This policy with `bypass` as the bypass modifier.
    pub fn with_bypass(mut self, bypass: Option<Modifier>) -> Self {
        self.bypass = bypass;
        self
    }

    /// Whether anything would snap (a usable grid or targets).
    pub fn is_on(&self) -> bool {
        self.targets
            || self
                .grid
                .is_some_and(|g| !matches!(g, Grid::Every(s) if !valid(s)))
    }

    /// Whether `modifiers` hold the bypass.
    pub fn bypassed(&self, modifiers: &Modifiers) -> bool {
        self.bypass.is_some_and(|m| m.held(modifiers))
    }

    /// Snap `t` (world units). `px_per_unit` turns `radius_px` into world units.
    pub fn snap(
        &self,
        t: f64,
        meter: &(impl MeterMap + ?Sized),
        targets: &SnapTargets,
        px_per_unit: f64,
        modifiers: &Modifiers,
    ) -> Snapped {
        if self.bypassed(modifiers) {
            return Snapped {
                value: t,
                to: SnapSource::Bypassed,
            };
        }
        self.snap_unbypassed(t, meter, targets, px_per_unit)
    }

    /// As [`Self::snap`] ignoring the bypass (keyboard nudges, host calls).
    pub fn snap_unbypassed(
        &self,
        t: f64,
        meter: &(impl MeterMap + ?Sized),
        targets: &SnapTargets,
        px_per_unit: f64,
    ) -> Snapped {
        let none = Snapped {
            value: t,
            to: SnapSource::None,
        };
        if !t.is_finite() {
            return none;
        }
        let radius = if px_per_unit.is_finite() && px_per_unit > 0.0 {
            f64::from(self.radius_px.max(0.0)) / px_per_unit
        } else {
            0.0
        };
        let grid = self
            .grid
            .and_then(|g| nearest_grid(g, t, meter))
            .filter(|&g| self.mode == SnapMode::Always || (g - t).abs() <= radius);
        let target = self
            .targets
            .then(|| targets.nearest(t))
            .flatten()
            .filter(|&p| (p - t).abs() <= radius);
        match (grid, target) {
            (Some(g), Some(p)) if (p - t).abs() <= (g - t).abs() => Snapped {
                value: p,
                to: SnapSource::Target,
            },
            (Some(g), _) => Snapped {
                value: g,
                to: SnapSource::Grid,
            },
            (None, Some(p)) => Snapped {
                value: p,
                to: SnapSource::Target,
            },
            (None, None) => none,
        }
    }

    /// The grid step at `t` (grid lines, new-note length, nudge size). `Bar` is the bar's
    /// length; `None` with no usable grid.
    pub fn step_at(&self, t: f64, meter: &(impl MeterMap + ?Sized)) -> Option<f64> {
        match self.grid? {
            Grid::Every(s) => valid(s).then_some(s),
            Grid::Bar => Some(meter.bar_at(t).len).filter(|l| valid(*l)),
            Grid::Note { division, feel } => note_step(division, feel, meter.bar_at(t).quarter),
        }
    }

    /// Grid lines in `range` into `out` (cleared first), with the level for styling. Stops at
    /// 20 000 lines.
    pub fn lines_into(
        &self,
        range: Range<f64>,
        meter: &(impl MeterMap + ?Sized),
        out: &mut Vec<(f64, GridLevel)>,
    ) {
        out.clear();
        let Some(grid) = self.grid else { return };
        if !(range.start.is_finite() && range.end.is_finite() && range.start <= range.end) {
            return;
        }
        if let Grid::Every(s) = grid {
            if !valid(s) {
                return;
            }
            let first = (range.start / s).ceil();
            let mut i = 0.0;
            while out.len() < MAX_LINES {
                let p = (first + i) * s;
                if p > range.end {
                    break;
                }
                out.push((p, GridLevel::Sub));
                i += 1.0;
            }
            return;
        }
        let mut bar = meter.bar_at(range.start);
        while bar.start <= range.end && out.len() < MAX_LINES {
            if !(valid(bar.len) && valid(bar.quarter)) {
                return;
            }
            let end = bar.start + bar.len;
            let step = match grid {
                Grid::Note { division, feel } => note_step(division, feel, bar.quarter),
                _ => None,
            }
            .unwrap_or(bar.len);
            let mut k = 0.0;
            while out.len() < MAX_LINES {
                let p = bar.start + k * step;
                if p >= end - step * 1e-9 || p > range.end {
                    break;
                }
                if p >= range.start {
                    let level = if k == 0.0 {
                        GridLevel::Bar
                    } else if on_multiple(p - bar.start, bar.quarter) {
                        GridLevel::Beat
                    } else {
                        GridLevel::Sub
                    };
                    out.push((p, level));
                }
                k += 1.0;
            }
            let next = meter.bar_at(end);
            if next.start <= bar.start {
                return; // a map that doesn't advance
            }
            bar = next;
        }
    }
}

fn valid(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

fn on_multiple(x: f64, step: f64) -> bool {
    let r = (x / step).round();
    (x - r * step).abs() <= step * 1e-9
}

fn note_step(division: u32, feel: Feel, quarter: f64) -> Option<f64> {
    if division == 0 {
        return None;
    }
    let straight = quarter * 4.0 / f64::from(division);
    let step = match feel {
        Feel::Straight => straight,
        Feel::Triplet => straight * FEEL_TRIPLET,
        Feel::Dotted => straight * FEEL_DOTTED,
    };
    valid(step).then_some(step)
}

fn nearest_grid(grid: Grid, t: f64, meter: &(impl MeterMap + ?Sized)) -> Option<f64> {
    let out = match grid {
        Grid::Every(s) => {
            if !valid(s) {
                return None;
            }
            (t / s).round() * s
        }
        Grid::Bar | Grid::Note { .. } => {
            let bar = meter.bar_at(t);
            if !valid(bar.len) {
                return None;
            }
            let end = bar.start + bar.len;
            let step = match grid {
                Grid::Note { division, feel } => note_step(division, feel, bar.quarter)?,
                _ => bar.len,
            };
            let p = bar.start + ((t - bar.start) / step).round() * step;
            // The bar's last division may be shorter than the step: the next bar's start wins.
            if (end - t).abs() < (p - t).abs() || p > end {
                end
            } else {
                p
            }
        }
    };
    out.is_finite().then_some(out)
}

/// Two axes: time and value (curves, the piano roll: time x pitch).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Snap2 {
    pub x: Snap,
    pub y: Snap,
}

impl Snap2 {
    /// Snap `(x, y)`: x against `meter` and `targets`, y against plain steps. Each axis
    /// checks its own bypass.
    pub fn snap(
        &self,
        (x, y): (f64, f64),
        meter: &(impl MeterMap + ?Sized),
        targets: &SnapTargets,
        px_per_unit: (f64, f64),
        modifiers: &Modifiers,
    ) -> (Snapped, Snapped) {
        (
            self.x.snap(x, meter, targets, px_per_unit.0, modifiers),
            self.y.snap(
                y,
                &FixedMeter::NONE,
                &SnapTargets::EMPTY,
                px_per_unit.1,
                modifiers,
            ),
        )
    }

    pub fn is_on(&self) -> bool {
        self.x.is_on() || self.y.is_on()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 4/4 bars of 4 quarters until 3840, then 7/8 bars (3.5 quarters).
    struct Map;
    impl MeterMap for Map {
        fn bar_at(&self, t: f64) -> BarSpan {
            let q = 480.0;
            let change = 2.0 * 4.0 * q;
            if t < change {
                let len = 4.0 * q;
                BarSpan {
                    start: (t / len).floor().max(0.0) * len,
                    len,
                    quarter: q,
                }
            } else {
                let len = 3.5 * q;
                BarSpan {
                    start: change + ((t - change) / len).floor() * len,
                    len,
                    quarter: q,
                }
            }
        }
    }

    fn s(snap: &Snap, t: f64) -> Snapped {
        snap.snap(t, &Map, &SnapTargets::EMPTY, 1.0, &Modifiers::NONE)
    }

    #[test]
    fn bars_follow_the_meter_map() {
        let bar = Snap::grid(Grid::Bar);
        assert_eq!(s(&bar, 1000.0).value, 1920.0);
        // 7/8 bars start at 3840, 5520, 7200.
        assert_eq!(s(&bar, 5000.0).value, 5520.0);
        assert_eq!(s(&bar, 6500.0).value, 7200.0);
        assert_eq!(bar.step_at(6000.0, &Map), Some(1680.0));
    }

    #[test]
    fn notes_count_from_the_bar_and_feels_scale() {
        let q = Snap::grid(Grid::Note {
            division: 4,
            feel: Feel::Straight,
        });
        // In 7/8 from 3840: quarters at 3840, 4320, 4800, 5280; the bar ends at 5520.
        assert_eq!(s(&q, 5300.0).value, 5280.0);
        assert_eq!(
            s(&q, 5450.0).value,
            5520.0,
            "the short last beat yields the bar line"
        );
        let trip = Snap::grid(Grid::Note {
            division: 8,
            feel: Feel::Triplet,
        });
        assert_eq!(trip.step_at(0.0, &Map), Some(160.0));
        let dotted = Snap::grid(Grid::Note {
            division: 8,
            feel: Feel::Dotted,
        });
        assert_eq!(dotted.step_at(0.0, &Map), Some(360.0));
    }

    #[test]
    fn every_steps_values() {
        let v = Snap::every(0.25);
        assert_eq!(s(&v, 1.13).value, 1.25);
        assert_eq!(s(&Snap::every(f64::NAN), 1.13).to, SnapSource::None);
        assert!(!Snap::every(0.0).is_on());
        assert!(!Snap::OFF.is_on());
    }

    #[test]
    fn targets_within_radius_win_when_nearer() {
        let mut targets = SnapTargets::new();
        for t in [130.0, 10.0, 55.0] {
            targets.push(t);
        }
        targets.sort();
        let snap = Snap {
            targets: true,
            radius_px: 10.0,
            ..Snap::every(100.0)
        };
        let at = |t| snap.snap(t, &Map, &targets, 1.0, &Modifiers::NONE);
        assert_eq!(at(127.0).value, 130.0);
        assert_eq!(at(127.0).to, SnapSource::Target);
        assert_eq!(at(108.0).to, SnapSource::Grid);
        assert_eq!(
            at(170.0).value,
            200.0,
            "always mode: grid with no target near"
        );
        let magnetic = Snap {
            mode: SnapMode::Magnetic,
            ..snap
        };
        let m = magnetic.snap(170.0, &Map, &targets, 1.0, &Modifiers::NONE);
        assert_eq!((m.value, m.to), (170.0, SnapSource::None));
        let zoomed = magnetic.snap(170.0, &Map, &targets, 0.1, &Modifiers::NONE);
        assert_eq!(
            zoomed.value, 200.0,
            "radius in pixels: 100 units at 0.1 px/unit"
        );
    }

    #[test]
    fn bypass_is_read_from_the_modifiers() {
        let snap = Snap::every(1.0);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        let r = snap.snap(0.4, &Map, &SnapTargets::EMPTY, 1.0, &shift);
        assert_eq!((r.value, r.to), (0.4, SnapSource::Bypassed));
        let never = snap.with_bypass(None);
        assert_eq!(
            never
                .snap(0.4, &Map, &SnapTargets::EMPTY, 1.0, &shift)
                .value,
            0.0
        );
    }

    #[test]
    fn lines_carry_levels_across_meter_changes() {
        let snap = Snap::grid(Grid::Note {
            division: 8,
            feel: Feel::Straight,
        });
        let mut out = Vec::new();
        snap.lines_into(3840.0..5520.0, &Map, &mut out);
        // 7/8: 7 eighths, then the next bar line.
        assert_eq!(out.len(), 8);
        assert_eq!(out[0], (3840.0, GridLevel::Bar));
        assert_eq!(out[1], (4080.0, GridLevel::Sub));
        assert_eq!(out[2], (4320.0, GridLevel::Beat));
        assert_eq!(out[7], (5520.0, GridLevel::Bar));
        Snap::every(10.0).lines_into(5.0..31.0, &Map, &mut out);
        assert_eq!(
            out.iter().map(|l| l.0).collect::<Vec<_>>(),
            [10.0, 20.0, 30.0]
        );
    }

    #[test]
    fn unsorted_targets_still_find_the_nearest() {
        let mut t = SnapTargets::new();
        t.push(5.0);
        t.push(1.0);
        assert_eq!(t.nearest(1.8), Some(1.0));
        t.sort();
        assert_eq!(t.nearest(4.0), Some(5.0));
        assert_eq!(SnapTargets::EMPTY.nearest(1.0), None);
    }
}
