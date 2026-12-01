//! The knob's dial: pure geometry (angles, rings, hit tests) and its painting.

use crate::style::{hsla, surfaces};
use gpui_kit::{
    App, Bounds, ElementId, Hsla, IntoElement, PathBuilder, Pixels, SharedString, Styled, Window,
    canvas, point, px,
};
use guiraffe_core::GuiraffeTheme;

/// Travel per pixel of vertical drag: 200 px covers the whole range.
pub(super) const TRAVEL_PER_PX: f64 = 1.0 / 200.0;
/// Fine drag (Shift or Alt/Option) moves a tenth as far.
const FINE: f64 = crate::controls::FINE_SCALE;
/// A bipolar drag within this much travel of the centre snaps to it.
const DETENT: f64 = 0.02;
/// The knob's sweep: 270° clockwise from the bottom left, leaving the gap at the bottom.
const SWEEP: f32 = 0.75;
const START: f32 = 0.625;

/// The travel a drag reaches from `start` after `dy` pixels (up is positive), with the fine
/// modifier and the bipolar centre detent.
pub fn drag_travel(start: f64, dy: f64, fine: bool, detent: Option<f64>) -> f64 {
    let raw =
        crate::controls::RelativeDrag::new(0.0, start, fine).travel_at(dy, fine, TRAVEL_PER_PX);
    with_detent(raw, fine, detent)
}

/// Snap `next` to a bipolar centre unless the drag is fine.
pub(super) fn with_detent(next: f64, fine: bool, detent: Option<f64>) -> f64 {
    match detent {
        Some(centre) if !fine && (next - centre).abs() < DETENT => centre,
        _ => next,
    }
}

/// The angle, in turns from the top, that travel `t` points at on the knob.
pub fn knob_angle(t: f64) -> f32 {
    START + SWEEP * t.clamp(0.0, 1.0) as f32
}

/// The `(from, to)` travel the value arc covers: from the start, or from the centre when
/// bipolar.
pub fn value_span(travel: f64, centre: Option<f64>) -> (f64, f64) {
    match centre {
        Some(c) => (c.min(travel), c.max(travel)),
        None => (0.0, travel),
    }
}

/// One modulation route shown on a knob: the span it sweeps in normalised travel (0–1), in
/// the source's colour. Arcs draw as thin rings outside the value arc, stacked outwards in
/// order (index 0 innermost); events name an arc by that index.
#[derive(Debug, Clone, PartialEq)]
pub struct ModArc {
    pub from: f64,
    pub to: f64,
    /// A theme-resolved colour (the source's identity colour).
    pub color: Hsla,
    /// The host's route id, for its own lookup (`ValueControl::modulation_arcs()[arc].id`).
    pub id: Option<ElementId>,
    /// Shown while the pointer is over the arc (`Envelope 2 → depth 0.40`).
    pub tooltip: Option<SharedString>,
}

impl ModArc {
    pub fn new(from: f64, to: f64, color: Hsla) -> Self {
        Self {
            from,
            to,
            color,
            id: None,
            tooltip: None,
        }
    }
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    pub fn tooltip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }
    /// `(lo, hi)`, clamped to travel and ordered.
    pub fn span(&self) -> (f64, f64) {
        let (a, b) = (self.from.clamp(0.0, 1.0), self.to.clamp(0.0, 1.0));
        (a.min(b), a.max(b))
    }
}

/// Ring layout of a knob dial of `diameter` px: the value arc, then the modulation rings
/// stacked outwards. The first rings fit in the dial's margin; more paint past its box
/// (without changing layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialGeometry {
    pub diameter: f32,
}

impl DialGeometry {
    pub fn new(diameter: f32) -> Self {
        Self { diameter }
    }
    /// Value arc and track stroke width.
    pub fn width(&self) -> f32 {
        (self.diameter / 10.0).max(2.0)
    }
    /// Radius of the value arc's centreline.
    pub fn value_radius(&self) -> f32 {
        self.diameter / 2.0 - self.width() * 1.5 - 1.0
    }
    /// Modulation ring stroke width.
    pub fn ring_width(&self) -> f32 {
        (self.width() / 3.0).max(1.5)
    }
    /// Centre-to-centre distance between rings.
    pub fn ring_pitch(&self) -> f32 {
        self.ring_width() + 1.0
    }
    /// Radius of ring `i`'s centreline.
    pub fn ring_radius(&self, i: usize) -> f32 {
        self.value_radius()
            + self.width() / 2.0
            + 1.0
            + self.ring_width() / 2.0
            + i as f32 * self.ring_pitch()
    }
    /// How far from a ring's centreline a press still hits it: its own lane, so rings never
    /// steal each other's presses. The outermost ring also takes [`OUTER_SLACK`] px outwards.
    pub fn ring_hit(&self) -> f32 {
        self.ring_pitch() / 2.0
    }
}

/// The travel (0–1) at a point `(dx, dy)` px from the dial centre (y down), or `None` in the
/// gap at the bottom.
pub fn travel_at(dx: f32, dy: f32) -> Option<f64> {
    let turns = dx.atan2(-dy) / std::f32::consts::TAU;
    let t = f64::from((turns - START).rem_euclid(1.0) / SWEEP);
    (t <= 1.0).then_some(t)
}

/// Extra px outside the outermost ring that still hit it.
pub const OUTER_SLACK: f32 = 2.0;

/// Travel slack when hit-testing an arc's span, so zero-depth arcs stay reachable.
const SPAN_SLACK: f64 = 0.03;

/// The modulation arc under `(dx, dy)` px from the dial centre: the nearest ring within
/// [`DialGeometry::ring_hit`] whose span covers the pointer's angle.
pub fn mod_arc_at(geometry: DialGeometry, arcs: &[ModArc], dx: f32, dy: f32) -> Option<usize> {
    let t = travel_at(dx, dy)?;
    let r = dx.hypot(dy);
    let hit = geometry.ring_hit();
    arcs.iter()
        .enumerate()
        .filter_map(|(i, arc)| {
            let (lo, hi) = arc.span();
            let d = r - geometry.ring_radius(i);
            let reach = if i + 1 == arcs.len() && d > 0.0 {
                hit + OUTER_SLACK
            } else {
                hit
            };
            let off = d.abs();
            (off <= reach && t >= lo - SPAN_SLACK && t <= hi + SPAN_SLACK).then_some((i, off))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The depth change, in travel, of an arc drag moving `dy` px (up is positive).
pub fn mod_depth_delta(dy: f64, fine: bool) -> f64 {
    dy * if fine {
        TRAVEL_PER_PX * FINE
    } else {
        TRAVEL_PER_PX
    }
}

/// Arc colours of a knob, from the theme.
#[derive(Clone, Copy)]
struct KnobColors {
    track: Hsla,
    value: Hsla,
    modulation: Hsla,
    pointer: Hsla,
}

fn arc(
    bounds: Bounds<Pixels>,
    inset: f32,
    width: f32,
    from: f64,
    to: f64,
    color: Hsla,
    window: &mut Window,
) {
    if to - from <= 1e-4 {
        return;
    }
    let c = bounds.center();
    let r = f32::from(bounds.size.width.min(bounds.size.height)) / 2.0 - inset - width / 2.0;
    if r <= 0.0 {
        return;
    }
    let at = |t: f64| {
        let a = knob_angle(t) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        point(c.x + px(r * a.cos()), c.y + px(r * a.sin()))
    };
    // Arc commands stay under 180° each: split into thirds of at most 90°.
    let mut b = PathBuilder::stroke(px(width));
    b.move_to(at(from));
    for i in 1..=3 {
        let t = from + (to - from) * f64::from(i) / 3.0;
        b.arc_to(point(px(r), px(r)), px(0.0), false, true, at(t));
    }
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

fn pointer(bounds: Bounds<Pixels>, travel: f64, width: f32, color: Hsla, window: &mut Window) {
    let c = bounds.center();
    let r = f32::from(bounds.size.width.min(bounds.size.height)) / 2.0;
    let a = knob_angle(travel) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let mut b = PathBuilder::stroke(px(width));
    b.move_to(point(
        c.x + px(r * 0.25 * a.cos()),
        c.y + px(r * 0.25 * a.sin()),
    ));
    b.line_to(point(
        c.x + px(r * 0.7 * a.cos()),
        c.y + px(r * 0.7 * a.sin()),
    ));
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

/// The painted dial of a knob: track, value arc, modulation arc and pointer. Also used by
/// the unbound-cost gate as the plain element of the same shape.
pub fn knob_dial(
    travel: f64,
    centre: Option<f64>,
    modulation: Option<(f64, f64)>,
    diameter: f32,
    cx: &App,
) -> impl IntoElement + use<> {
    dial(travel, centre, modulation, diameter, None, None, None, cx)
}

/// The dial: track, value arc, modulation rings and range, pointer. `painted` learns where
/// it drew (an absolute press reads it).
#[allow(clippy::too_many_arguments)]
pub(super) fn dial(
    travel: f64,
    centre: Option<f64>,
    modulation: Option<(f64, f64)>,
    diameter: f32,
    ink: Option<Hsla>,
    rings: Option<super::Rings>,
    painted: Option<super::BoundsCell>,
    cx: &App,
) -> impl IntoElement + use<> {
    let s = surfaces(cx);
    let primary = GuiraffeTheme::global(cx).primary_color().to_hsla();
    let colors = KnobColors {
        track: hsla(s.track),
        value: ink.unwrap_or(primary),
        modulation: primary.opacity(0.45),
        pointer: hsla(s.text),
    };
    let g = DialGeometry::new(diameter);
    let width = g.width();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if let Some(cell) = &painted {
                super::record(cell, bounds);
            }
            arc(bounds, width + 1.0, width, 0.0, 1.0, colors.track, window);
            let (from, to) = value_span(travel, centre);
            arc(bounds, width + 1.0, width, from, to, colors.value, window);
            if let Some(rings) = &rings {
                paint_rings(bounds, g, rings, window);
                super::ring_listeners(bounds, super::RingHit::Dial(g), rings, window);
            }
            if let Some((lo, hi)) = modulation {
                arc(
                    bounds,
                    0.0,
                    1.0_f32.max(width / 3.0),
                    lo.min(hi),
                    lo.max(hi),
                    colors.modulation,
                    window,
                );
            }
            pointer(
                bounds,
                travel,
                (width * 0.6).max(1.5),
                colors.pointer,
                window,
            );
        },
    )
    .size(px(diameter))
}

/// Paint the modulation rings outside the value arc.
fn paint_rings(bounds: Bounds<Pixels>, g: DialGeometry, rings: &super::Rings, window: &mut Window) {
    let half = g.diameter / 2.0;
    for (i, a) in rings.arcs.iter().enumerate() {
        let (mut lo, mut hi) = a.span();
        if hi - lo < 0.01 {
            // A zero-depth route still shows as a tick.
            let mid = (lo + hi) / 2.0;
            (lo, hi) = ((mid - 0.005).max(0.0), (mid + 0.005).min(1.0));
        }
        let w = if rings.hovered == Some(i) {
            g.ring_width() + 1.0
        } else {
            g.ring_width()
        };
        let inset = half - g.ring_radius(i) - w / 2.0;
        arc(bounds, inset, w, lo, hi, a.color, window);
    }
}

/// Where the live-value dot sits on a dial in `bounds`, and its radius.
pub(super) fn live_dot(
    bounds: Bounds<Pixels>,
    diameter: f32,
    travel: f64,
) -> (gpui_kit::Point<Pixels>, f32) {
    let g = DialGeometry::new(diameter);
    let a = knob_angle(travel) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let c = bounds.center();
    let r = g.value_radius();
    (
        point(c.x + px(r * a.cos()), c.y + px(r * a.sin())),
        (g.width() * 0.6).max(2.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_scale_fine_and_detent() {
        assert!((drag_travel(0.5, 100.0, false, None) - 1.0).abs() < 1e-9);
        assert!((drag_travel(0.5, 100.0, true, None) - 0.55).abs() < 1e-9);
        assert_eq!(drag_travel(0.9, 1_000.0, false, None), 1.0);
        assert_eq!(drag_travel(0.1, -1_000.0, false, None), 0.0);
        assert_eq!(
            drag_travel(0.4, 21.0, false, Some(0.5)),
            0.5,
            "snaps to the centre"
        );
        assert!(
            drag_travel(0.4, 21.0, true, Some(0.5)) < 0.5,
            "fine drags skip the detent"
        );
    }

    #[test]
    fn arcs_sweep_from_the_start_or_the_centre() {
        assert_eq!(knob_angle(0.0), START);
        assert!((knob_angle(1.0) - (START + SWEEP)).abs() < 1e-6);
        assert_eq!(value_span(0.3, None), (0.0, 0.3));
        assert_eq!(value_span(0.3, Some(0.5)), (0.3, 0.5));
        assert_eq!(value_span(0.8, Some(0.5)), (0.5, 0.8));
    }
}
