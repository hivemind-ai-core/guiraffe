//! Hit testing and spatial indexes (#239): [`IntervalIndex`] for 1-D items on lanes (notes on
//! time by pitch, clips by track, keys by channel), [`RectIndex`] for 2-D items (zones, nodes,
//! cards), and [`pick_nearest`], the standard nearest-grip picker with the [`GRAB_HANDLE`] and
//! [`GRAB_EDGE`] radii. See `docs/design/blocks/spatial-index.md`.
//!
//! Both indexes update incrementally (`set` inserts or moves one item, `remove` drops it) and
//! answer queries through borrowing iterators, so a query allocates nothing. Moving an item
//! allocates nothing once the index is warm. `version()` increments on every change, so
//! callers can cache derived results.

mod interval;
mod rect;

pub use interval::{Edge, IntervalIndex, MIN_SPAN, Span};
pub use rect::RectIndex;

use crate::Point;

/// Item ids are the caller's: a note id, a `(lane, key)` pair.
pub trait ItemKey: Copy + Eq + std::hash::Hash + 'static {}
impl<T: Copy + Eq + std::hash::Hash + 'static> ItemKey for T {}

/// The standard grab radius of a point handle (a key, a breakpoint, a grip), in pixels.
pub const GRAB_HANDLE: f32 = 7.0;
/// The standard grab distance of a resize edge, in pixels.
pub const GRAB_EDGE: f32 = 5.0;

/// The target nearest `at` within `radius`, all in the same units (pixels, so a grab radius
/// is the same at every zoom). Ties go to the first target. Allocation-free.
///
/// ```
/// use guiraffe_geometry::{Point, spatial::{GRAB_HANDLE, pick_nearest}};
///
/// let grips = [(1, Point::new(10.0, 10.0)), (2, Point::new(14.0, 10.0))];
/// assert_eq!(pick_nearest(grips, Point::new(13.0, 11.0), GRAB_HANDLE), Some(2));
/// assert_eq!(pick_nearest(grips, Point::new(40.0, 40.0), GRAB_HANDLE), None);
/// ```
pub fn pick_nearest<K>(
    targets: impl IntoIterator<Item = (K, Point)>,
    at: Point,
    radius: f32,
) -> Option<K> {
    let limit = radius * radius;
    let mut best: Option<(K, f32)> = None;
    for (key, p) in targets {
        let (dx, dy) = (p.x - at.x, p.y - at.y);
        let d = dx * dx + dy * dy;
        if d <= limit && best.as_ref().is_none_or(|b| d < b.1) {
            best = Some((key, d));
        }
    }
    best.map(|b| b.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_nearest_takes_the_closest_within_the_radius_and_the_first_on_ties() {
        let at = Point::new(0.0, 0.0);
        let t = [
            ('a', Point::new(3.0, 0.0)),
            ('b', Point::new(0.0, -3.0)),
            ('c', Point::new(1.0, 1.0)),
        ];
        assert_eq!(pick_nearest(t, at, 7.0), Some('c'));
        assert_eq!(pick_nearest(t[..2].iter().copied(), at, 7.0), Some('a'));
        assert_eq!(pick_nearest(t, at, 1.0), None);
        assert_eq!(pick_nearest(t, at, 2.0), Some('c'));
        assert_eq!(pick_nearest(Vec::<(u8, Point)>::new(), at, 9.0), None);
    }
}
