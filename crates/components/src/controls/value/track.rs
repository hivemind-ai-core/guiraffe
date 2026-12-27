//! The slider look: pure track geometry (travel along the axis, modulation lanes, hit
//! tests) and its painting.

use super::dial::ModArc;
use crate::style::{hsla, surfaces};
use guiraffe_core::GuiraffeTheme;
use guiraffe_core::PaintContext;
use guiraffe_gpui::{
    App, Bounds, Hsla, IntoElement, Pixels, Point, Styled, Window, canvas, point, px,
};

/// The thumb's diameter.
pub const THUMB: f32 = 16.0;
/// The track's thickness.
pub const TRACK: f32 = 6.0;
/// The slider's box across its axis.
pub const BREADTH: f32 = 24.0;
/// A modulation lane's thickness, and the gap between lanes.
const LANE: f32 = 2.0;
const LANE_GAP: f32 = 1.0;
/// Travel slack when hit-testing a lane's span, so zero-depth arcs stay reachable.
const SPAN_SLACK: f64 = 0.03;

/// A slider's track of `length` px along its axis. Positions are measured from the
/// minimum end (left, or bottom when vertical) along the axis, and across it from the
/// track's centreline (right of, or below, the track is positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackGeometry {
    pub length: f32,
    pub vertical: bool,
    /// The rail's thickness ([`TRACK`] unless set).
    pub rail: f32,
    /// A modulation lane's thickness.
    pub lane: f32,
}

impl TrackGeometry {
    pub fn new(length: f32, vertical: bool) -> Self {
        Self {
            length,
            vertical,
            rail: TRACK,
            lane: LANE,
        }
    }

    /// With a rail thickness and a modulation lane width
    /// ([`ValueAppearance`](super::ValueAppearance)'s `track` and `mod_width`; `None` keeps
    /// each). The thumb's travel, and so the value's hit geometry, stays the same.
    pub fn with_rail(self, rail: Option<f32>, lane: Option<f32>) -> Self {
        Self {
            rail: super::style::px_in(rail, 1.0, BREADTH).unwrap_or(self.rail),
            lane: super::style::px_in(lane, 0.5, BREADTH / 4.0).unwrap_or(self.lane),
            ..self
        }
    }

    /// The span the thumb's centre travels: the length less a thumb.
    pub fn usable(&self) -> f32 {
        (self.length - THUMB).max(1.0)
    }

    /// Travel per pixel along the axis.
    pub fn per_px(&self) -> f64 {
        1.0 / f64::from(self.usable())
    }

    /// The travel (0..=1) at `along` px from the minimum end.
    pub fn travel_at(&self, along: f32) -> f64 {
        let t = f64::from((along - THUMB / 2.0) / self.usable());
        if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) }
    }

    /// Where the thumb's centre sits for `travel`, in px from the minimum end.
    pub fn offset_of(&self, travel: f64) -> f32 {
        THUMB / 2.0 + self.usable() * travel.clamp(0.0, 1.0) as f32
    }

    /// The centreline distance of modulation lane `i` from the track's centreline.
    pub fn lane_offset(&self, i: usize) -> f32 {
        self.rail / 2.0 + LANE_GAP + self.lane / 2.0 + i as f32 * (self.lane + LANE_GAP)
    }

    /// `(along, across)` of a window point in a track drawn in `bounds`.
    pub fn local(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> (f32, f32) {
        let c = bounds.center();
        if self.vertical {
            (f32::from(bounds.bottom() - p.y), f32::from(p.x - c.x))
        } else {
            (f32::from(p.x - bounds.left()), f32::from(p.y - c.y))
        }
    }

    /// The modulation lane under `(along, across)`: the nearest lane within half a lane
    /// pitch whose span covers the pointer.
    pub fn mod_arc_at(&self, arcs: &[ModArc], along: f32, across: f32) -> Option<usize> {
        let t = f64::from((along - THUMB / 2.0) / self.usable());
        let reach = (self.lane + LANE_GAP) / 2.0;
        arcs.iter()
            .enumerate()
            .filter_map(|(i, arc)| {
                let (lo, hi) = arc.span();
                let off = (across - self.lane_offset(i)).abs();
                (off <= reach && t >= lo - SPAN_SLACK && t <= hi + SPAN_SLACK).then_some((i, off))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// A window-space rectangle covering `from..to` travel, `thickness` px across,
    /// centred `across` px off the centreline.
    fn band(
        &self,
        bounds: Bounds<Pixels>,
        from: f64,
        to: f64,
        across: f32,
        thickness: f32,
    ) -> Bounds<Pixels> {
        let (a, b) = (self.offset_of(from.min(to)), self.offset_of(from.max(to)));
        let c = bounds.center();
        if self.vertical {
            Bounds::new(
                point(c.x + px(across - thickness / 2.0), bounds.bottom() - px(b)),
                guiraffe_gpui::size(px(thickness), px(b - a)),
            )
        } else {
            Bounds::new(
                point(bounds.left() + px(a), c.y + px(across - thickness / 2.0)),
                guiraffe_gpui::size(px(b - a), px(thickness)),
            )
        }
    }

    /// The thumb's (or a live dot's) centre for `travel`.
    pub(super) fn point_at(&self, bounds: Bounds<Pixels>, travel: f64) -> Point<Pixels> {
        let at = self.offset_of(travel);
        let c = bounds.center();
        if self.vertical {
            point(c.x, bounds.bottom() - px(at))
        } else {
            point(bounds.left() + px(at), c.y)
        }
    }
}

/// A round dot with a halo ring (a thumb or a live marker).
pub(super) fn paint_dot(
    at: Point<Pixels>,
    radius: f32,
    dot: Hsla,
    halo: Hsla,
    p: &mut PaintContext<'_>,
) {
    for (r, color) in [(radius + 1.0, halo), (radius, dot)] {
        p.paint_quad(
            guiraffe_gpui::fill(
                Bounds::centered_at(at, guiraffe_gpui::size(px(r * 2.0), px(r * 2.0))),
                color,
            )
            .corner_radii(px(r)),
        );
    }
}

/// A track's appearance, resolved from a [`ValueAppearance`](super::ValueAppearance).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TrackLook {
    pub show_value: bool,
    pub rail: Option<f32>,
    pub lane: Option<f32>,
    pub thumb: super::ValueThumb,
    pub thumb_radius: Option<f32>,
}

/// The painted track: rail, filled part (from the start, or the centre when bipolar),
/// modulation range and lanes, thumb. Fills its box; `bounds_out` learns where it drew
/// (an absolute press reads it).
#[allow(clippy::too_many_arguments)]
pub(super) fn track(
    travel: f64,
    centre: Option<f64>,
    modulation: Option<(f64, f64)>,
    vertical: bool,
    look: TrackLook,
    ink: Option<Hsla>,
    disabled: bool,
    rings: Option<super::Rings>,
    painted: super::BoundsCell,
    cx: &App,
) -> impl IntoElement + use<> {
    let s = surfaces(cx);
    let primary = GuiraffeTheme::global(cx).primary_color().to_hsla();
    let fill = ink.unwrap_or(primary);
    let rail = hsla(s.track);
    let (thumb, thumb_halo) = match look.thumb {
        super::ValueThumb::Raised => (hsla(s.raised), fill.opacity(0.5)),
        super::ValueThumb::Solid => (fill, hsla(s.body)),
    };
    let thumb_r =
        super::style::px_in(look.thumb_radius, 1.0, THUMB / 2.0 - 1.0).unwrap_or(THUMB / 2.0 - 1.0);
    let fade = if disabled { 0.5 } else { 1.0 };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            super::record(&painted, bounds);
            let length = f32::from(if vertical {
                bounds.size.height
            } else {
                bounds.size.width
            });
            let g = TrackGeometry::new(length, vertical).with_rail(look.rail, look.lane);
            let (thick, lane) = (g.rail, g.lane);
            let pill = |b: Bounds<Pixels>, color: Hsla, window: &mut Window| {
                let r = b.size.width.min(b.size.height) / 2.0;
                window.paint_quad(guiraffe_gpui::fill(b, color.opacity(fade)).corner_radii(r));
            };
            pill(g.band(bounds, 0.0, 1.0, 0.0, thick), rail, window);
            let (from, to) = super::dial::value_span(travel, centre);
            if look.show_value && to - from > 1e-4 {
                pill(g.band(bounds, from, to, 0.0, thick), fill, window);
            }
            if let Some((lo, hi)) = modulation {
                pill(
                    g.band(bounds, lo, hi, -(thick / 2.0 + LANE_GAP + lane / 2.0), lane),
                    primary.opacity(0.45),
                    window,
                );
            }
            if let Some(rings) = &rings {
                for (i, a) in rings.arcs.iter().enumerate() {
                    let (mut lo, mut hi) = a.span();
                    if hi - lo < 0.01 {
                        let mid = (lo + hi) / 2.0;
                        (lo, hi) = ((mid - 0.005).max(0.0), (mid + 0.005).min(1.0));
                    }
                    let w = if rings.hovered == Some(i) {
                        lane + 1.0
                    } else {
                        lane
                    };
                    pill(g.band(bounds, lo, hi, g.lane_offset(i), w), a.color, window);
                }
                super::ring_listeners(bounds, super::RingHit::Track(g), rings, window);
            }
            if !disabled {
                paint_dot(
                    g.point_at(bounds, travel),
                    thumb_r,
                    thumb,
                    thumb_halo,
                    &mut PaintContext::new(bounds, window, cx),
                );
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_round_trips_and_clamps() {
        let g = TrackGeometry::new(216.0, false);
        assert_eq!(g.usable(), 200.0);
        assert_eq!(g.travel_at(8.0), 0.0);
        assert_eq!(g.travel_at(208.0), 1.0);
        assert!((g.travel_at(108.0) - 0.5).abs() < 1e-9);
        assert_eq!(g.travel_at(-50.0), 0.0);
        assert_eq!(g.travel_at(1e6), 1.0);
        for t in [0.0, 0.25, 0.7, 1.0] {
            assert!((g.travel_at(g.offset_of(t)) - t).abs() < 1e-6);
        }
        assert!((g.per_px() - 0.005).abs() < 1e-12);
    }

    #[test]
    fn a_short_track_never_divides_by_zero() {
        let g = TrackGeometry::new(4.0, true);
        assert_eq!(g.usable(), 1.0);
        assert!(g.travel_at(f32::NAN) == 0.0);
    }

    #[test]
    fn local_coordinates_grow_with_the_value() {
        let b = Bounds::new(
            point(px(10.), px(20.)),
            guiraffe_gpui::size(px(100.), px(24.)),
        );
        let h = TrackGeometry::new(100.0, false);
        assert_eq!(h.local(b, point(px(30.), px(32.))), (20.0, 0.0));
        let b = Bounds::new(
            point(px(10.), px(20.)),
            guiraffe_gpui::size(px(24.), px(100.)),
        );
        let v = TrackGeometry::new(100.0, true);
        // 30 px above the bottom, 4 px right of the centreline.
        assert_eq!(v.local(b, point(px(26.), px(90.))), (30.0, 4.0));
    }

    #[test]
    fn a_thin_rail_keeps_the_travel_and_moves_the_lanes() {
        let g = TrackGeometry::new(216.0, false);
        let thin = g.with_rail(Some(2.0), Some(2.0));
        assert_eq!(
            (thin.usable(), thin.offset_of(0.3)),
            (g.usable(), g.offset_of(0.3))
        );
        assert!(thin.lane_offset(0) < g.lane_offset(0));
        let red = guiraffe_gpui::Hsla::default();
        let arcs = [ModArc::new(0.2, 0.6, red)];
        assert_eq!(
            thin.mod_arc_at(&arcs, thin.offset_of(0.4), thin.lane_offset(0)),
            Some(0)
        );
        assert_eq!(g.with_rail(Some(f32::INFINITY), None), g);
        assert_eq!(g.with_rail(Some(100.0), None).rail, BREADTH);
    }

    #[test]
    fn lanes_hit_their_own_band_and_span() {
        let g = TrackGeometry::new(216.0, false);
        let red = guiraffe_gpui::Hsla::default();
        let arcs = [ModArc::new(0.2, 0.6, red), ModArc::new(0.5, 0.9, red)];
        let along = |t: f64| g.offset_of(t);
        assert_eq!(g.mod_arc_at(&arcs, along(0.4), g.lane_offset(0)), Some(0));
        assert_eq!(g.mod_arc_at(&arcs, along(0.7), g.lane_offset(1)), Some(1));
        // Outside the first arc's span, on its lane.
        assert_eq!(g.mod_arc_at(&arcs, along(0.8), g.lane_offset(0)), None);
        // On the track itself.
        assert_eq!(g.mod_arc_at(&arcs, along(0.4), 0.0), None);
    }
}
