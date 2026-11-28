//! Pure viewport arithmetic for the dope sheet: revealing a time, following the playhead and
//! scrolling a row into view.

use crate::Axis;

/// The view start that centres `t`, or `None` when `t` is already in view.
pub(super) fn reveal_start(axis: &Axis, t: f64) -> Option<f64> {
    if !t.is_finite() || (t >= axis.start && t <= axis.end()) {
        return None;
    }
    Some(t - axis.width * axis.scale / 2.)
}

/// Follow mode pages: once the playhead leaves the view (either side), the view starts at
/// it. `None` while it shows.
pub(super) fn follow_start(axis: &Axis, t: f64) -> Option<f64> {
    (t.is_finite() && (t < axis.start || t >= axis.end())).then_some(t)
}

/// The smallest scroll that shows content rows `top..bottom` in a body `height` high.
pub(super) fn scroll_into_view(offset: f64, top: f64, bottom: f64, height: f64) -> f64 {
    let height = height.max(1.);
    if top < offset {
        top
    } else if bottom > offset + height {
        (bottom - height).min(top)
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis() -> Axis {
        // 0..10 s over 100 px.
        Axis::new(0., 10., 100.)
    }

    #[test]
    fn reveal_centres_only_times_out_of_view() {
        assert_eq!(reveal_start(&axis(), 4.), None);
        assert_eq!(reveal_start(&axis(), 10.), None, "the right edge shows");
        assert_eq!(reveal_start(&axis(), 25.), Some(20.));
        assert_eq!(reveal_start(&axis(), -3.), Some(-8.));
        assert_eq!(reveal_start(&axis(), f64::NAN), None);
    }

    #[test]
    fn follow_pages_when_the_playhead_leaves_either_side() {
        assert_eq!(follow_start(&axis(), 9.9), None);
        assert_eq!(follow_start(&axis(), 10.), Some(10.), "a page at the edge");
        assert_eq!(follow_start(&axis(), 31.), Some(31.), "a jump");
        let mut later = axis();
        later.start = 20.;
        assert_eq!(follow_start(&later, 2.), Some(2.), "a loop back");
        assert_eq!(follow_start(&axis(), f64::INFINITY), None);
    }

    #[test]
    fn rows_scroll_the_least_to_show() {
        assert_eq!(scroll_into_view(0., 28., 56., 100.), 0., "already shows");
        assert_eq!(
            scroll_into_view(50., 28., 56., 100.),
            28.,
            "above: align the top"
        );
        assert_eq!(
            scroll_into_view(0., 140., 168., 100.),
            68.,
            "below: align the bottom"
        );
        assert_eq!(
            scroll_into_view(0., 140., 400., 100.),
            140.,
            "a row taller than the body shows its top"
        );
    }
}
