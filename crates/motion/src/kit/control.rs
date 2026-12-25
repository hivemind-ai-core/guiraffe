//! How the controls move: switches, checkboxes, tab indicators, progress bars and drags.
use std::{cell::OnceCell, time::Duration};

use super::motion::{Easing, Spring};
use guiraffe_gpui::{App, Global};

/// The timings the controls animate with. Set others with `cx.set_global`.
///
/// [`crate::MotionPrefs`] times transitions, disclosures and layout instead.
#[derive(Clone, Debug)]
pub struct ControlMotion {
    /// A colour or size answering the pointer.
    pub fast: Duration,
    /// A value moving to its new place, such as a progress bar's.
    pub normal: Duration,
    /// The curve of both.
    pub easing: Easing,
    /// A mark drawn in place: a checkbox's tick.
    pub mark: Spring,
    /// A part that travels: a switch's thumb, a tab indicator, a dragged card settling.
    pub travel: Spring,
}

impl Default for ControlMotion {
    fn default() -> Self {
        Self {
            fast: Duration::from_millis(120),
            normal: Duration::from_millis(180),
            easing: Easing::cubic_bezier(0.2, 0.0, 0.0, 1.0).unwrap_or(Easing::EaseOut),
            mark: Spring::new(Duration::from_millis(180)),
            // Travel is in pixels, so it settles at a tenth of one.
            travel: Spring::new(Duration::from_millis(280))
                .with_damping(0.85)
                .with_epsilon(0.1),
        }
    }
}

impl Global for ControlMotion {}

impl ControlMotion {
    /// The timings in effect.
    pub fn global(cx: &App) -> &Self {
        thread_local! {
            static DEFAULT: OnceCell<&'static ControlMotion> = const { OnceCell::new() };
        }
        cx.try_global::<Self>()
            .unwrap_or_else(|| DEFAULT.with(|cell| *cell.get_or_init(|| Box::leak(Box::default()))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_settle_in_the_units_they_move_in() {
        let motion = ControlMotion::default();
        assert!(motion.mark.epsilon() < 0.01);
        assert_eq!(motion.travel.epsilon(), 0.1);
    }
}
