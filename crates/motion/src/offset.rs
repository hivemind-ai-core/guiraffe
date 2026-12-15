//! Keyed reflow by offsets the host computes (FLIP without measuring).
//!
//! [`AnimatedOffset`] paints its child shifted by an offset that eases to whatever target the
//! host gives it each render: a column that slides apart to open a landing slot, then back.
//! Layout is untouched (the child keeps its laid-out place and size); only paint moves, so
//! siblings, hit tests of other elements and scrolling stay as laid out. The track lives in
//! element state under the element's id, so the same key keeps easing across renders and
//! reorders.

use std::time::{Duration, Instant};

use guiraffe_gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Point, Window, point, px,
};

use crate::{Animated, Easing, MotionPrefs, Timing};

/// The default reflow: 120 ms, ease-out cubic.
pub const REFLOW: Timing = Timing::tween(
    Duration::from_millis(120),
    Easing::CubicBezier(0.33, 1.0, 0.68, 1.0),
);

/// Offsets closer than this are equal (sub-pixel noise never starts an animation).
const EPSILON: f32 = 0.01;

const ZERO: Point<Pixels> = Point {
    x: Pixels::ZERO,
    y: Pixels::ZERO,
};

/// An offset that eases to its latest target: the pure state behind [`AnimatedOffset`].
#[derive(Debug, Clone, PartialEq)]
pub struct OffsetTrack {
    anim: Animated<Point<Pixels>>,
}

impl OffsetTrack {
    /// A track at rest at `offset`.
    pub fn new(offset: Point<Pixels>, timing: Timing) -> Self {
        Self {
            anim: Animated::new(sanitize(offset), timing),
        }
    }

    /// The offset it is heading to.
    pub fn target(&self) -> Point<Pixels> {
        *self.anim.target()
    }

    pub fn set_timing(&mut self, timing: Timing) {
        self.anim.set_timing(timing);
    }

    /// Head for `target` from where it is now (no jump). Returns whether the target changed.
    pub fn retarget(&mut self, target: Point<Pixels>, now: Instant, prefs: &MotionPrefs) -> bool {
        let target = sanitize(target);
        let current = self.target();
        if (f32::from(target.x - current.x)).abs() <= EPSILON
            && (f32::from(target.y - current.y)).abs() <= EPSILON
        {
            return false;
        }
        self.anim.set_at(target, now, prefs)
    }

    /// The offset to paint at `now`, and whether it is still moving.
    pub fn offset_at(&self, now: Instant, prefs: &MotionPrefs) -> (Point<Pixels>, bool) {
        self.anim.value_at(now, prefs)
    }
}

fn sanitize(p: Point<Pixels>) -> Point<Pixels> {
    let clean = |v: Pixels| {
        if f32::from(v).is_finite() { v } else { px(0.) }
    };
    point(clean(p.x), clean(p.y))
}

/// Paints `child` shifted by an offset easing to `target`; see the module docs.
pub fn animated_offset(
    id: impl Into<ElementId>,
    target: Point<Pixels>,
    child: impl IntoElement,
) -> AnimatedOffset {
    AnimatedOffset {
        id: id.into(),
        target,
        timing: None,
        child: child.into_any_element(),
    }
}

/// See [`animated_offset`].
pub struct AnimatedOffset {
    id: ElementId,
    target: Point<Pixels>,
    timing: Option<Timing>,
    child: AnyElement,
}

impl AnimatedOffset {
    /// The timing of the slide; [`REFLOW`] by default. Reduced motion jumps.
    pub fn timing(mut self, timing: Timing) -> Self {
        self.timing = Some(timing);
        self
    }
}

impl IntoElement for AnimatedOffset {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for AnimatedOffset {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let prefs = MotionPrefs::global(cx);
        let now = cx.background_executor().now();
        let timing = self.timing.unwrap_or(REFLOW);
        let target = self.target;
        let (offset, moving) = match global_id {
            Some(global_id) => {
                window.with_element_state(global_id, |state: Option<OffsetTrack>, _| {
                    // A new key starts at its target: only a change of target animates.
                    let mut track = state.unwrap_or_else(|| OffsetTrack::new(target, timing));
                    track.set_timing(timing);
                    track.retarget(target, now, &prefs);
                    (track.offset_at(now, &prefs), track)
                })
            }
            None => (sanitize(target), false),
        };
        if moving {
            window.request_animation_frame();
        }
        if offset == ZERO {
            self.child.prepaint(window, cx);
        } else {
            window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, start: Instant) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_new_target_eases_there_from_where_the_offset_is() {
        let prefs = MotionPrefs::default();
        let start = Instant::now();
        let mut track = OffsetTrack::new(ZERO, REFLOW);
        assert!(track.retarget(point(px(100.), px(0.)), start, &prefs));
        let (half, moving) = track.offset_at(at(60, start), &prefs);
        assert!(moving);
        // Ease-out: past halfway at half time.
        assert!(
            f32::from(half.x) > 50. && f32::from(half.x) < 100.,
            "{half:?}"
        );
        let (end, moving) = track.offset_at(at(200, start), &prefs);
        assert_eq!((end, moving), (point(px(100.), px(0.)), false));
    }

    #[test]
    fn retargeting_mid_slide_continues_from_the_current_offset() {
        let prefs = MotionPrefs::default();
        let start = Instant::now();
        let mut track = OffsetTrack::new(ZERO, REFLOW);
        track.retarget(point(px(100.), px(0.)), start, &prefs);
        let (mid, _) = track.offset_at(at(40, start), &prefs);
        assert!(track.retarget(ZERO, at(40, start), &prefs));
        let (now, moving) = track.offset_at(at(40, start), &prefs);
        assert!(moving);
        assert!(
            (f32::from(now.x) - f32::from(mid.x)).abs() < 0.5,
            "no jump: {mid:?} {now:?}"
        );
        assert_eq!(track.offset_at(at(400, start), &prefs).0, ZERO);
    }

    #[test]
    fn the_same_target_and_noise_do_not_restart_and_reduced_motion_jumps() {
        let prefs = MotionPrefs::default();
        let start = Instant::now();
        let mut track = OffsetTrack::new(point(px(10.), px(0.)), REFLOW);
        assert!(!track.retarget(point(px(10.004), px(0.)), start, &prefs));
        // A non-finite target counts as zero.
        assert!(track.retarget(point(px(f32::NAN), px(0.)), start, &prefs));
        assert_eq!(track.target(), ZERO);

        let reduced = MotionPrefs {
            reduced: true,
            ..MotionPrefs::default()
        };
        let mut track = OffsetTrack::new(ZERO, REFLOW);
        track.retarget(point(px(0.), px(-40.)), start, &reduced);
        assert_eq!(
            track.offset_at(start, &reduced),
            (point(px(0.), px(-40.)), false)
        );
    }
}
