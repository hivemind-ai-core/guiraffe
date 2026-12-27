//! The viewport entity (#245): owns one [`Viewport`] model, applies zoom, pan and the wheel
//! policy, and emits [`ViewportEvent::Changed`] only on a real change. Surfaces subscribe and
//! take [`Viewport::transform`] (`CachedCanvasState::set_transform`, TracksView,
//! CurveView); they keep no viewport of their own. See
//! `docs/design/blocks/viewport-axes.md`.
//!
//! A viewport is view state, not document state: it is not undone.
//!
//! ```ignore
//! let vp = cx.new(|_| ViewportState::new(Viewport::new(time, pitch).flipped(true)));
//! cx.subscribe(&vp, |roll, _, ViewportEvent::Changed { viewport, .. }, cx| {
//!     roll.notes.update(cx, |c, cx| c.set_transform(viewport.transform(), cx));
//! }).detach();
//! gestures.on_wheel({ let vp = vp.clone(); move |w, _, cx| vp.update(cx, |v, cx| v.wheel(w, cx)) });
//! ```

use guiraffe_core::protocol::Source;
use guiraffe_geometry::{
    PxRect, WorldRect,
    axis::{Viewport, WheelZoom},
};
use guiraffe_gpui::{Context, EventEmitter, Pixels, Point, ScrollDelta, px};

use crate::gesture::Wheel;

/// Pixels per wheel line, for line-based (mouse wheel) deltas.
const LINE_PX: f32 = 20.0;

/// The viewport changed.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ViewportEvent {
    Changed { viewport: Viewport, source: Source },
}

/// The viewport entity. See the [module docs](self).
pub struct ViewportState {
    viewport: Viewport,
    wheel: WheelZoom,
}

impl EventEmitter<ViewportEvent> for ViewportState {}

fn xy(p: Point<Pixels>) -> (f64, f64) {
    (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)))
}

impl ViewportState {
    pub fn new(viewport: Viewport) -> Self {
        Self {
            viewport,
            wheel: WheelZoom::default(),
        }
    }

    /// Replace the wheel policy.
    pub fn with_wheel(mut self, wheel: WheelZoom) -> Self {
        self.wheel = wheel;
        self
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Change the model with `f`; notify and emit when it differs. Returns whether it did.
    pub fn update_viewport(
        &mut self,
        source: Source,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Viewport),
    ) -> bool {
        let mut next = self.viewport;
        f(&mut next);
        if next == self.viewport {
            return false;
        }
        self.viewport = next;
        cx.emit(ViewportEvent::Changed {
            viewport: next,
            source,
        });
        cx.notify();
        true
    }

    pub fn set_viewport(&mut self, v: Viewport, source: Source, cx: &mut Context<Self>) -> bool {
        self.update_viewport(source, cx, |m| {
            *m = v;
            m.clamp();
        })
    }

    /// Anchored zoom about view-local `at`.
    pub fn zoom_at(
        &mut self,
        at: Point<Pixels>,
        fx: f64,
        fy: f64,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        self.update_viewport(source, cx, |m| {
            m.zoom_at(xy(at), fx, fy);
        })
    }

    pub fn pan_px(&mut self, d: Point<Pixels>, source: Source, cx: &mut Context<Self>) -> bool {
        let (dx, dy) = xy(d);
        self.update_viewport(source, cx, |m| {
            m.pan_px(dx, dy);
        })
    }

    pub fn zoom_to_box(&mut self, px_box: PxRect, source: Source, cx: &mut Context<Self>) -> bool {
        self.update_viewport(source, cx, |m| {
            m.zoom_to_box(px_box);
        })
    }

    pub fn fit(
        &mut self,
        world: WorldRect,
        margin_px: f64,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        self.update_viewport(source, cx, |m| m.fit(world, margin_px))
    }

    pub fn reveal(
        &mut self,
        world: WorldRect,
        margin_px: f64,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        self.update_viewport(source, cx, |m| {
            m.reveal(world, margin_px);
        })
    }

    /// Resize to the surface's pixel size (call from the host's layout or prepaint).
    pub fn set_size(&mut self, w: Pixels, h: Pixels, cx: &mut Context<Self>) -> bool {
        let (w, h) = (f64::from(f32::from(w)), f64::from(f32::from(h)));
        self.update_viewport(Source::Host, cx, |m| m.set_size(w, h))
    }

    /// Apply a wheel turn by the wheel policy (wheel scrolls y, Shift x, Ctrl/Cmd zooms x,
    /// Ctrl+Alt zooms y). Plugs into `Gestures::on_wheel`.
    pub fn wheel(&mut self, w: &Wheel, cx: &mut Context<Self>) -> bool {
        let delta = match w.delta {
            ScrollDelta::Pixels(p) => p,
            ScrollDelta::Lines(l) => Point::new(px(l.x * LINE_PX), px(l.y * LINE_PX)),
        };
        // GPUI's delta is the content's motion; scrolling down moves content up.
        let (dx, dy) = xy(delta);
        let policy = self.wheel;
        let at = xy(w.position);
        let modifiers = w.modifiers;
        self.update_viewport(Source::Pointer, cx, |m| {
            policy.apply(m, at, (-dx, -dy), modifiers);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_geometry::{Modifiers, axis::Axis};
    use guiraffe_gpui::{AppContext, TestAppContext, point};
    use std::{cell::RefCell, rc::Rc};

    #[guiraffe_gpui::test]
    fn changes_emit_once_and_no_ops_stay_quiet(cx: &mut TestAppContext) {
        let vp = cx.new(|_| {
            ViewportState::new(Viewport::new(
                Axis::new(0.0, 100.0, 1000.0),
                Axis::new(0.0, 64.0, 640.0),
            ))
        });
        let seen = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let seen = seen.clone();
            cx.subscribe(&vp, move |_, e: &ViewportEvent, _| {
                seen.borrow_mut().push(*e)
            })
            .detach();
        });
        vp.update(cx, |v, cx| {
            assert!(v.zoom_at(point(px(500.), px(0.)), 2.0, 1.0, Source::Pointer, cx));
            assert!(!v.pan_px(point(px(0.), px(0.)), Source::Pointer, cx));
            let ctrl = Modifiers {
                control: true,
                ..Modifiers::NONE
            };
            let w = Wheel {
                position: point(px(10.), px(10.)),
                delta: ScrollDelta::Lines(Point::new(0., -1.)),
                modifiers: Modifiers::NONE,
            };
            assert!(v.wheel(&w, cx), "a wheel line scrolls");
            assert!(v.wheel(
                &Wheel {
                    modifiers: ctrl,
                    ..w
                },
                cx
            ));
        });
        let seen = seen.borrow();
        assert_eq!(seen.len(), 3);
        let ViewportEvent::Changed { viewport, source } = seen[0];
        assert_eq!(source, Source::Pointer);
        assert!((viewport.x.scale_px() - 20.0).abs() < 1e-9);
        let ViewportEvent::Changed { viewport: last, .. } = seen[2];
        assert_eq!(last, vp.read_with(cx, |v, _| v.viewport()));
    }
}
