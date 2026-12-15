//! The view-level hit-test contract (#239): every specialised view answers "what is at this
//! point" publicly, in its own local pixels, so apps never rebuild geometry from layout
//! constants. The pure indexes and the nearest-grip picker are in
//! [`guiraffe_geometry::spatial`]. See `docs/design/blocks/spatial-index.md`.
//!
//! The same answer feeds the gesture block: `Gestures::hit(move |p, cx| view.read(cx).hit(p,
//! cx))`, so a view's own drags and an app's overlay agree on what is under the pointer.

use guiraffe_gpui::{App, Bounds, Pixels, Point};

/// What a view-local point is over.
pub trait HitTest {
    /// The view's own target enum.
    type Target: Clone + PartialEq + 'static;

    /// The target under `local` (pixels from the view's top-left corner), if any.
    fn hit(&self, local: Point<Pixels>, cx: &App) -> Option<Self::Target>;

    /// Every target intersecting the view-local `rect` (box selection), appended to `out`
    /// (a caller-owned buffer, reused across calls).
    fn hits_in(&self, rect: Bounds<Pixels>, cx: &App, out: &mut Vec<Self::Target>);
}
