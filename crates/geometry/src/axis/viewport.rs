//! The 2-D viewport: two [`Axis`]es and the operations a zoomable editor needs (anchored zoom,
//! zoom to a box, pan, fit, reveal, clamping to world bounds, per-axis scale limits). It is
//! the one model; surfaces consume the [`ViewTransform`] it derives.

use super::Axis;
use crate::{PxRect, ViewTransform, WorldPoint, WorldRect};

/// Two axes and the 2-D operations. `x` is usually time, `y` pitch rows or a value.
///
/// Pixel y grows downward. With `y_flipped`, larger world y sits higher (a value plot, a piano
/// roll whose high notes are on top); `y.start` is still the smallest visible world y.
/// Per-axis zoom limits are each axis's `min_scale`/`max_scale` (world units per pixel).
///
/// ```
/// use guiraffe_geometry::axis::{Axis, Viewport};
///
/// let mut v = Viewport::new(Axis::new(0.0, 100.0, 1000.0), Axis::new(0.0, 128.0, 640.0));
/// let under = v.to_world((250.0, 100.0));
/// v.zoom_at((250.0, 100.0), 2.0, 1.0);
/// assert!((v.to_world((250.0, 100.0)).0 - under.0).abs() < 1e-9);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub x: Axis,
    pub y: Axis,
    pub y_flipped: bool,
    /// World bounds the view may not leave (`None`: unbounded).
    pub bounds: Option<WorldRect>,
}

impl Viewport {
    /// Unflipped and unbounded.
    pub fn new(x: Axis, y: Axis) -> Self {
        Self {
            x,
            y,
            y_flipped: false,
            bounds: None,
        }
    }

    /// The same view with larger y values on top.
    pub fn flipped(mut self, flipped: bool) -> Self {
        self.y_flipped = flipped;
        self
    }

    /// Keep the view inside `bounds` (applied now and after every change).
    pub fn bounded(mut self, bounds: Option<WorldRect>) -> Self {
        self.bounds = bounds;
        self.clamp();
        self
    }

    /// A world point in view pixels.
    pub fn to_px(&self, world: (f64, f64)) -> (f64, f64) {
        let y = self.y.x(world.1);
        (
            self.x.x(world.0),
            if self.y_flipped { self.y.width - y } else { y },
        )
    }

    /// View pixels in world units.
    pub fn to_world(&self, px: (f64, f64)) -> (f64, f64) {
        (self.x.t(px.0), self.y.t(self.unflip(px.1)))
    }

    /// A view pixel y as a distance along the y axis from its `start`.
    fn unflip(&self, py: f64) -> f64 {
        if self.y_flipped {
            self.y.width - py
        } else {
            py
        }
    }

    /// Scroll by pixels: positive `dx` shows later x, positive `dy` shows what is below.
    /// Returns whether the view moved.
    pub fn pan_px(&mut self, dx: f64, dy: f64) -> bool {
        let before = *self;
        self.x.pan_px(dx);
        self.y.pan_px(if self.y_flipped { -dy } else { dy });
        self.clamp();
        *self != before
    }

    /// Anchored zoom: the world point under `at` (view pixels) stays under it. Per-axis
    /// factors; above 1 zooms in, 1 leaves that axis alone.
    pub fn zoom_at(&mut self, at: (f64, f64), fx: f64, fy: f64) -> bool {
        let before = *self;
        if fx != 1.0 {
            self.x.zoom_at(at.0, fx);
        }
        if fy != 1.0 {
            let ay = self.unflip(at.1);
            self.y.zoom_at(ay, fy);
        }
        self.clamp();
        *self != before
    }

    /// Zoom so the pixel box fills the view (each axis independently, within its limits).
    /// An empty box on an axis leaves that axis alone.
    pub fn zoom_to_box(&mut self, px_box: PxRect) -> bool {
        let before = *self;
        let (x0, x1) = (f64::from(px_box.x), f64::from(px_box.x + px_box.w));
        let (y0, y1) = (f64::from(px_box.y), f64::from(px_box.y + px_box.h));
        let a = self.to_world((x0.min(x1), y0.min(y1)));
        let b = self.to_world((x0.max(x1), y0.max(y1)));
        if (x1 - x0).abs() >= 1.0 {
            self.x.fit_px(a.0.min(b.0), a.0.max(b.0), 0.0);
        }
        if (y1 - y0).abs() >= 1.0 {
            self.y.fit_px(a.1.min(b.1), a.1.max(b.1), 0.0);
        }
        self.clamp();
        *self != before
    }

    /// Show `world` with `margin_px` pixels around it (each axis within its limits).
    pub fn fit(&mut self, world: WorldRect, margin_px: f64) {
        let max = world.max();
        self.x.fit_px(world.origin.x, max.x, margin_px);
        self.y.fit_px(world.origin.y, max.y, margin_px);
        self.clamp();
    }

    /// Pan the least that brings `world` into view with `margin_px` to spare.
    pub fn reveal(&mut self, world: WorldRect, margin_px: f64) -> bool {
        let before = *self;
        let max = world.max();
        self.x.reveal(world.origin.x, max.x, margin_px);
        self.y.reveal(world.origin.y, max.y, margin_px);
        self.clamp();
        *self != before
    }

    /// Resize the view (pixels); the world at the start edges stays put.
    pub fn set_size(&mut self, w: f64, h: f64) {
        if self.y_flipped && h.is_finite() && h > 0.0 {
            // Keep the top edge's world value, as an unflipped view keeps its top.
            let top = self.y.end();
            self.y.set_width(h);
            self.y.start = top - self.y.width * self.y.scale;
        } else {
            self.y.set_width(h);
        }
        self.x.set_width(w);
        self.clamp();
    }

    /// The world rectangle on screen.
    pub fn visible(&self) -> WorldRect {
        WorldRect::new(
            WorldPoint::new(self.x.start, self.y.start),
            (self.x.end() - self.x.start, self.y.end() - self.y.start),
        )
    }

    /// The transform surfaces consume: `local = (world - origin) * scale`, with a negative
    /// y scale when flipped.
    pub fn transform(&self) -> ViewTransform {
        let (sx, sy) = (self.x.scale_px(), self.y.scale_px());
        ViewTransform::new(
            (
                self.x.start,
                if self.y_flipped {
                    self.y.end()
                } else {
                    self.y.start
                },
            ),
            (sx, if self.y_flipped { -sy } else { sy }),
            (self.x.width as f32, self.y.width as f32),
        )
    }

    /// Apply `bounds`: zoom-out stops at them and the view is pushed back inside.
    pub fn clamp(&mut self) -> bool {
        let Some(b) = self.bounds else { return false };
        let max = b.max();
        let x = self.x.clamp_to(b.origin.x, max.x);
        let y = self.y.clamp_to(b.origin.y, max.y);
        x || y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> Viewport {
        Viewport::new(Axis::new(0.0, 100.0, 1000.0), Axis::new(0.0, 64.0, 640.0))
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn anchored_zoom_keeps_the_point_under_the_pointer_on_both_axes_and_flips() {
        for flipped in [false, true] {
            let mut v = view().flipped(flipped);
            let at = (300.0, 200.0);
            let under = v.to_world(at);
            assert!(v.zoom_at(at, 2.0, 4.0));
            assert!(close(v.to_world(at), under), "flipped={flipped}");
            assert!((v.x.scale_px() - 20.0).abs() < 1e-9);
            assert!((v.y.scale_px() - 40.0).abs() < 1e-9);
            assert!(close(v.to_px(v.to_world((12.0, 34.0))), (12.0, 34.0)));
        }
    }

    #[test]
    fn flipped_puts_larger_y_on_top_and_the_transform_agrees() {
        let v = view().flipped(true);
        assert!(close(v.to_px((0.0, 64.0)), (0.0, 0.0)));
        assert!(close(v.to_px((0.0, 0.0)), (0.0, 640.0)));
        let t = v.transform();
        for w in [(10.0, 5.0), (73.5, 60.25)] {
            let (lx, ly) = t.to_local(w);
            let p = v.to_px(w);
            assert!((f64::from(lx) - p.0).abs() < 1e-3 && (f64::from(ly) - p.1).abs() < 1e-3);
        }
        assert!(t.scale.1 < 0.0);
        let unflipped = view().transform();
        assert!(close(
            (
                f64::from(unflipped.to_local((10.0, 5.0)).0),
                f64::from(unflipped.to_local((10.0, 5.0)).1)
            ),
            view().to_px((10.0, 5.0))
        ));
    }

    #[test]
    fn pan_moves_both_axes_and_flipped_pans_follow_the_screen() {
        let mut v = view();
        assert!(v.pan_px(100.0, 10.0));
        assert!(close((v.x.start, v.y.start), (10.0, 1.0)));
        let mut f = view().flipped(true);
        f.pan_px(0.0, 10.0); // show what is below: smaller world y
        assert!((f.y.start + 1.0).abs() < 1e-9);
        assert!(!v.pan_px(0.0, 0.0));
    }

    #[test]
    fn zoom_to_box_fills_the_view_with_the_box() {
        let mut v = view();
        let r = PxRect {
            x: 100.0,
            y: 64.0,
            w: 200.0,
            h: 128.0,
        };
        assert!(v.zoom_to_box(r));
        let vis = v.visible();
        assert!(close((vis.origin.x, vis.origin.y), (10.0, 6.4)));
        assert!(close(vis.size, (20.0, 12.8)));
        let mut f = view().flipped(true);
        let world_top = f.to_world((0.0, 64.0)).1;
        f.zoom_to_box(r);
        assert!(
            (f.y.end() - world_top).abs() < 1e-9,
            "the box's top is the view's top"
        );
    }

    #[test]
    fn bounds_and_scale_limits_clamp_every_operation() {
        let mut v = view().bounded(Some(WorldRect::new(
            WorldPoint::new(0.0, 0.0),
            (200.0, 64.0),
        )));
        v.x.max_scale = 0.15;
        assert!(!v.pan_px(-100.0, -100.0), "already at the top-left bound");
        v.zoom_at((0.0, 0.0), 0.01, 0.5);
        assert_eq!(v.x.scale, 0.15, "x max scale (zoom-out limit)");
        assert_eq!((v.y.start, v.y.end()), (0.0, 64.0), "y stops at the bounds");
        v.pan_px(1e6, 0.0);
        assert!((v.x.end() - 200.0).abs() < 1e-9);
    }

    #[test]
    fn fit_and_reveal() {
        let mut v = view();
        let r = WorldRect::new(WorldPoint::new(50.0, 10.0), (10.0, 4.0));
        v.fit(r, 20.0);
        let (a, b) = (v.to_px((50.0, 10.0)), v.to_px((60.0, 14.0)));
        assert!((a.0 - 20.0).abs() < 1e-9 && (b.0 - 980.0).abs() < 1e-9);
        assert!((a.1 - 20.0).abs() < 1e-9 && (b.1 - 620.0).abs() < 1e-9);
        let mut v = view();
        assert!(v.reveal(WorldRect::new(WorldPoint::new(150.0, 1.0), (5.0, 1.0)), 0.0));
        assert!((v.x.end() - 155.0).abs() < 1e-9 && v.y.start == 0.0);
    }

    #[test]
    fn resizing_a_flipped_view_keeps_its_top() {
        let mut v = view().flipped(true);
        let top = v.to_world((0.0, 0.0)).1;
        v.set_size(500.0, 320.0);
        assert!((v.to_world((0.0, 0.0)).1 - top).abs() < 1e-9);
        assert_eq!(v.transform().size, (500.0, 320.0));
    }
}

/// The wheel policy of a zoomable 2-D view: wheel scrolls y, Shift scrolls x, Ctrl or
/// Cmd zooms x about the pointer, Ctrl+Alt (or Cmd+Alt) zooms y. Deltas are pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelZoom {
    /// Zoom factor per pixel of wheel travel (`factor = (1 + rate)^delta`).
    pub rate: f64,
    /// Whether plain wheel x (a trackpad's sideways swipe) scrolls x.
    pub horizontal_scroll: bool,
}

impl Default for WheelZoom {
    fn default() -> Self {
        Self {
            rate: 0.0025,
            horizontal_scroll: true,
        }
    }
}

impl WheelZoom {
    /// Apply a wheel turn of `delta` pixels (positive y: towards the user, i.e. scroll down /
    /// zoom out) at view pixel `at`. Returns whether the view changed.
    pub fn apply(
        &self,
        view: &mut Viewport,
        at: (f64, f64),
        delta: (f64, f64),
        modifiers: crate::Modifiers,
    ) -> bool {
        let zoom = modifiers.control || modifiers.platform;
        // The dominant component drives a zoom (a mouse wheel with Shift reports on x).
        let amount = if delta.1.abs() >= delta.0.abs() {
            delta.1
        } else {
            delta.0
        };
        let factor = (1.0 + self.rate).powf(-amount);
        if zoom && modifiers.alt {
            view.zoom_at(at, 1.0, factor)
        } else if zoom {
            view.zoom_at(at, factor, 1.0)
        } else if modifiers.shift {
            view.pan_px(amount, 0.0)
        } else if self.horizontal_scroll {
            view.pan_px(delta.0, delta.1)
        } else {
            view.pan_px(0.0, delta.1)
        }
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::*;
    use crate::Modifiers;

    #[test]
    fn the_wheel_policy_scrolls_and_zooms_by_modifier() {
        let base = Viewport::new(Axis::new(0.0, 100.0, 1000.0), Axis::new(0.0, 64.0, 640.0));
        let w = WheelZoom::default();
        let mut v = base;
        assert!(w.apply(&mut v, (0.0, 0.0), (0.0, 10.0), Modifiers::NONE));
        assert!(
            (v.y.start - 1.0).abs() < 1e-9 && v.x.start == 0.0,
            "wheel scrolls y"
        );
        let mut v = base;
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        w.apply(&mut v, (0.0, 0.0), (0.0, 10.0), shift);
        assert!(
            (v.x.start - 1.0).abs() < 1e-9 && v.y.start == 0.0,
            "Shift scrolls x"
        );
        let mut v = base;
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::NONE
        };
        let under = v.to_world((500.0, 100.0));
        w.apply(&mut v, (500.0, 100.0), (0.0, -100.0), ctrl);
        assert!(v.x.scale < base.x.scale && v.y == base.y, "Ctrl zooms x in");
        assert!((v.to_world((500.0, 100.0)).0 - under.0).abs() < 1e-9);
        let mut v = base;
        let ctrl_alt = Modifiers { alt: true, ..ctrl };
        w.apply(&mut v, (500.0, 100.0), (0.0, 100.0), ctrl_alt);
        assert!(
            v.y.scale > base.y.scale && v.x == base.x,
            "Ctrl+Alt zooms y out"
        );
    }
}
