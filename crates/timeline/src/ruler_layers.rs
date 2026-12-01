//! What a [`TimeRuler`](crate::TimeRuler) row shows: independent layers, so a track view can
//! stack several rows on one time viewport, each with only its own content (sections, loop
//! and time selection, bars and the playhead). Gestures follow the shown layers. Pure: no
//! GPUI.
use crate::ruler_model::{Locator, LocatorId};
use std::{collections::BTreeMap, ops::Range};

/// How a ruler row draws locators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocatorLayer {
    /// No locators, and no locator gestures.
    Hidden,
    /// A line and a name at each locator.
    Markers,
    /// Each locator starts a named block that runs to the next locator (or the end of the
    /// bounds): song sections. Pressing a block grabs its locator.
    Sections,
}

/// The layers a [`TimeRuler`](crate::TimeRuler) row shows, and with them its gestures. Start
/// from a preset and change fields: `RulerStyle { height: 18., ..RulerStyle::SECTIONS }`.
///
/// | Layer | Shows | Gestures |
/// |---|---|---|
/// | `ticks` | major lines and minor marks | none |
/// | `numbers` | a label at each major tick | none |
/// | `playhead` | the playhead (render-only, from a `LiveCell`) | none |
/// | `seek` | | a click seeks (to the locator under it, if any) |
/// | `loop_range` | the loop shading and edges, the loop toggle | drag empty space to make a loop, an edge to resize, inside to move; L applies the time selection |
/// | `time_selection` | the time selection | drag to select, an edge to resize, inside to move; a click clears it |
/// | `locators` | markers or sections | drag, double-click, context menu, Up/Down/Left/Right |
///
/// With both `loop_range` and `time_selection` the row splits: the top half is the loop
/// lane, the bottom half the selection lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RulerStyle {
    pub ticks: bool,
    pub numbers: bool,
    pub playhead: bool,
    pub seek: bool,
    pub loop_range: bool,
    pub time_selection: bool,
    pub locators: LocatorLayer,
    /// The row's height in pixels.
    pub height: f32,
}

impl RulerStyle {
    /// Everything on one row: ticks, numbers, playhead, seek, loop and markers (the default).
    pub const FULL: RulerStyle = RulerStyle {
        ticks: true,
        numbers: true,
        playhead: true,
        seek: true,
        loop_range: true,
        time_selection: false,
        locators: LocatorLayer::Markers,
        height: 24.,
    };
    /// The bar/beat row: ticks, numbers and the playhead; a click seeks.
    pub const BARS: RulerStyle = RulerStyle {
        ticks: true,
        numbers: true,
        playhead: true,
        seek: true,
        loop_range: false,
        time_selection: false,
        locators: LocatorLayer::Hidden,
        height: 24.,
    };
    /// The sections row: named section blocks and their gestures; a click jumps to the
    /// section.
    pub const SECTIONS: RulerStyle = RulerStyle {
        ticks: false,
        numbers: false,
        playhead: false,
        seek: true,
        loop_range: false,
        time_selection: false,
        locators: LocatorLayer::Sections,
        height: 20.,
    };
    /// The loop/time row: the loop range above the time selection, with their drags.
    pub const LOOP: RulerStyle = RulerStyle {
        ticks: false,
        numbers: false,
        playhead: false,
        seek: false,
        loop_range: true,
        time_selection: true,
        locators: LocatorLayer::Hidden,
        height: 20.,
    };
    /// A marker row: locator lines and names, nothing else.
    pub const MARKERS: RulerStyle = RulerStyle {
        ticks: false,
        numbers: false,
        playhead: false,
        seek: true,
        loop_range: false,
        time_selection: false,
        locators: LocatorLayer::Markers,
        height: 20.,
    };

    /// The lane at `y` (row-local, pixels): which range a press there edits.
    pub fn lane_at(&self, y: f64) -> Option<RulerLane> {
        match (self.loop_range, self.time_selection) {
            (true, true) if y >= f64::from(self.height) / 2. => Some(RulerLane::Selection),
            (true, _) => Some(RulerLane::Loop),
            (false, true) => Some(RulerLane::Selection),
            (false, false) => None,
        }
    }

    /// The vertical span `(top, height)` of `lane`, in row pixels.
    pub fn lane_span(&self, lane: RulerLane) -> (f32, f32) {
        if self.loop_range && self.time_selection {
            let half = self.height / 2.;
            match lane {
                RulerLane::Loop => (0., half),
                RulerLane::Selection => (half, self.height - half),
            }
        } else {
            (0., self.height)
        }
    }
}

impl Default for RulerStyle {
    fn default() -> Self {
        Self::FULL
    }
}

/// A range lane of a ruler row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerLane {
    /// The loop range.
    Loop,
    /// The time selection.
    Selection,
}

/// One section: a locator and the time span it heads.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: LocatorId,
    pub span: Range<f64>,
}

/// The sections `locators` make within `bounds`, in time order: each runs from its locator
/// to the next one (or `bounds.end`). `moved` overrides one locator's time (a drag preview).
/// Writes into `out` (cleared first), so a caller can reuse it.
pub fn sections_into(
    locators: &BTreeMap<LocatorId, Locator>,
    bounds: &Range<f64>,
    moved: Option<(LocatorId, f64)>,
    out: &mut Vec<Section>,
) {
    out.clear();
    out.extend(locators.iter().map(|(&id, l)| {
        let time = match moved {
            Some((m, t)) if m == id => t,
            _ => l.time,
        };
        Section {
            id,
            span: time..time,
        }
    }));
    out.sort_by(|a, b| a.span.start.total_cmp(&b.span.start).then(a.id.cmp(&b.id)));
    let mut next = bounds.end;
    for s in out.iter_mut().rev() {
        s.span.end = next.max(s.span.start);
        next = s.span.start;
    }
}

/// Clamp a moved range (keeping its length) into `bounds`.
pub(crate) fn shift_within(range: &Range<f64>, offset: f64, bounds: &Range<f64>) -> Range<f64> {
    let offset = offset.clamp(bounds.start - range.start, bounds.end - range.end);
    range.start + offset..range.end + offset
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locator(time: f64) -> Locator {
        Locator {
            name: "x".into(),
            time,
            color: None,
        }
    }

    #[test]
    fn lanes_split_only_when_both_ranges_show() {
        let both = RulerStyle::LOOP;
        assert_eq!(both.lane_at(2.), Some(RulerLane::Loop));
        assert_eq!(both.lane_at(15.), Some(RulerLane::Selection));
        assert_eq!(both.lane_span(RulerLane::Selection), (10., 10.));
        assert_eq!(RulerStyle::FULL.lane_at(20.), Some(RulerLane::Loop));
        assert_eq!(RulerStyle::FULL.lane_span(RulerLane::Loop), (0., 24.));
        assert_eq!(RulerStyle::BARS.lane_at(2.), None);
        let sel = RulerStyle {
            loop_range: false,
            ..RulerStyle::LOOP
        };
        assert_eq!(sel.lane_at(2.), Some(RulerLane::Selection));
    }

    #[test]
    fn sections_run_to_the_next_locator_in_time_order() {
        let mut map = BTreeMap::new();
        map.insert(LocatorId(1), locator(8.));
        map.insert(LocatorId(2), locator(0.));
        map.insert(LocatorId(3), locator(4.));
        let mut out = Vec::new();
        sections_into(&map, &(0.0..16.), None, &mut out);
        let spans: Vec<_> = out.iter().map(|s| (s.id.0, s.span.clone())).collect();
        assert_eq!(spans, [(2, 0.0..4.), (3, 4.0..8.), (1, 8.0..16.)]);
        // A drag preview reorders.
        sections_into(&map, &(0.0..16.), Some((LocatorId(2), 10.)), &mut out);
        let spans: Vec<_> = out.iter().map(|s| (s.id.0, s.span.clone())).collect();
        assert_eq!(spans, [(3, 4.0..8.), (1, 8.0..10.), (2, 10.0..16.)]);
    }

    #[test]
    fn shifted_ranges_stay_inside_the_bounds() {
        assert_eq!(shift_within(&(2.0..4.), 20., &(0.0..10.)), 8.0..10.);
        assert_eq!(shift_within(&(2.0..4.), -5., &(0.0..10.)), 0.0..2.);
        assert_eq!(shift_within(&(2.0..4.), 1., &(0.0..10.)), 3.0..5.);
    }
}
