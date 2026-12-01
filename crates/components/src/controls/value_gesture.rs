//! The pointer gestures every value control shares (knob, slider, fader, field, XY pad):
//! Shift- or Alt/Option-drag for a fine adjustment, Control-click (and double-click) to
//! reset to the configured default. The pure part ([`value_press`], [`RelativeDrag`]) is
//! plain values, unit-tested here; [`ValueControl`](super::ValueControl) wires it in.

use guiraffe_core::Modifiers;

/// A fine drag moves this fraction as far as a plain one (the knob's Shift sensitivity).
pub const FINE_SCALE: f64 = 0.1;

/// What a primary-button press on a value control starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValuePress {
    /// Control-click or double-click: restore the configured default, start no drag.
    Reset,
    /// Shift or Alt/Option held: a relative fine drag from the current value.
    Fine,
    /// The control's ordinary press.
    Plain,
}

/// Classify a primary press by its modifiers and click count.
pub fn value_press(modifiers: &Modifiers, click_count: usize) -> ValuePress {
    if modifiers.control || click_count >= 2 {
        ValuePress::Reset
    } else if is_fine(modifiers) {
        ValuePress::Fine
    } else {
        ValuePress::Plain
    }
}

/// Whether the held modifiers ask for fine adjustment: Shift or Alt/Option.
pub fn is_fine(modifiers: &Modifiers) -> bool {
    modifiers.shift || modifiers.alt
}

/// A drag that moves travel (0..=1) relative to where it started, never jumping to the
/// pointer. Changing the fine modifier mid-drag re-anchors at the current travel, so the
/// sensitivity changes without a jump.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelativeDrag {
    anchor: f64,
    travel: f64,
    fine: bool,
}

impl RelativeDrag {
    /// Start at `pointer` (a position along the drag axis, growing in the direction of
    /// increasing travel) from `travel`.
    pub fn new(pointer: f64, travel: f64, fine: bool) -> Self {
        Self {
            anchor: pointer,
            travel: travel.clamp(0.0, 1.0),
            fine,
        }
    }

    /// Whether the drag currently runs fine.
    pub fn fine(&self) -> bool {
        self.fine
    }

    /// The travel at `pointer`, with `per_px` travel per pixel of a plain drag.
    pub fn travel_at(&mut self, pointer: f64, fine: bool, per_px: f64) -> f64 {
        if fine != self.fine {
            self.travel = self.raw(pointer, per_px);
            self.anchor = pointer;
            self.fine = fine;
        }
        self.raw(pointer, per_px)
    }

    fn raw(&self, pointer: f64, per_px: f64) -> f64 {
        let scale = if self.fine { FINE_SCALE } else { 1.0 };
        let next = self.travel + (pointer - self.anchor) * per_px * scale;
        if next.is_nan() {
            self.travel
        } else {
            next.clamp(0.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(shift: bool, alt: bool, control: bool) -> Modifiers {
        Modifiers {
            shift,
            alt,
            control,
            ..Modifiers::default()
        }
    }

    #[test]
    fn presses_classify_by_modifier_and_count() {
        assert_eq!(
            value_press(&mods(false, false, false), 1),
            ValuePress::Plain
        );
        assert_eq!(value_press(&mods(true, false, false), 1), ValuePress::Fine);
        assert_eq!(value_press(&mods(false, true, false), 1), ValuePress::Fine);
        assert_eq!(value_press(&mods(false, false, true), 1), ValuePress::Reset);
        assert_eq!(value_press(&mods(false, true, true), 1), ValuePress::Reset);
        assert_eq!(
            value_press(&mods(false, false, false), 2),
            ValuePress::Reset
        );
    }

    #[test]
    fn fine_moves_a_tenth_as_far() {
        let per_px = 1.0 / 200.0;
        let mut plain = RelativeDrag::new(0.0, 0.5, false);
        let mut fine = RelativeDrag::new(0.0, 0.5, true);
        let p = plain.travel_at(40.0, false, per_px) - 0.5;
        let f = fine.travel_at(40.0, true, per_px) - 0.5;
        assert!((p - 0.2).abs() < 1e-12);
        assert!((f - p * FINE_SCALE).abs() < 1e-12);
    }

    #[test]
    fn starting_moves_nothing() {
        let mut d = RelativeDrag::new(123.0, 0.3, true);
        assert_eq!(d.travel_at(123.0, true, 0.01), 0.3);
    }

    #[test]
    fn modifier_changes_mid_drag_do_not_jump() {
        let per_px = 0.01;
        let mut d = RelativeDrag::new(0.0, 0.2, false);
        let before = d.travel_at(10.0, false, per_px);
        // Press Alt at the same pointer: the travel stays put.
        assert!((d.travel_at(10.0, true, per_px) - before).abs() < 1e-12);
        let fine = d.travel_at(20.0, true, per_px);
        assert!((fine - (before + 0.01)).abs() < 1e-12);
        // Release Alt: again no jump, then full speed.
        assert!((d.travel_at(20.0, false, per_px) - fine).abs() < 1e-12);
        assert!((d.travel_at(30.0, false, per_px) - (fine + 0.1)).abs() < 1e-12);
    }

    #[test]
    fn travel_clamps_and_ignores_nan() {
        let mut d = RelativeDrag::new(0.0, 0.9, false);
        assert_eq!(d.travel_at(1_000.0, false, 0.01), 1.0);
        assert_eq!(d.travel_at(f64::NAN, false, 0.01), 0.9);
    }
}
