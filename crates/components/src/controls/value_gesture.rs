//! The pointer and keyboard gestures every value control shares (knob, slider, fader,
//! field, XY pad), chosen per control by a [`GesturePreset`]:
//!
//! - [`GesturePreset::Classic`] (the default): Shift- or Alt/Option-drag adjusts fine,
//!   Control-click and double-click reset (a field's double-click types instead), Shift
//!   steps the arrow keys fine, the wheel always steps plainly.
//! - [`GesturePreset::Unified`] (opt in): Shift (Alt/Option as a drag alias) is fine for
//!   drags, wheel and arrows; Control-click and Alt/Option-click (recognised at release, so
//!   an Alt-drag stays fine) reset to the configured default; double-click and Enter open
//!   typed entry in every look; a right-click menu offers Reset and Type value.
//!
//! The pure part ([`press_intent`], [`click_resets`], [`wheel_fine`], [`RelativeDrag`]) is
//! plain values, unit-tested here; [`ValueControl`](super::ValueControl) and
//! [`XyPadControl`](super::XyPadControl) wire it in.

use guiraffe_core::Modifiers;

/// How far (px) an Alt/Option press may wander and still be a click (a reset) under
/// [`GesturePreset::Unified`].
pub const CLICK_SLOP: f32 = 4.0;

/// Which gesture set a value control answers to. Hosts opt in per control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GesturePreset {
    /// The original gestures (see the [module docs](self)).
    #[default]
    Classic,
    /// The shared fine / reset / typed-entry policy with a right-click menu.
    Unified,
}

impl GesturePreset {
    /// Whether every look takes typed entry (double-click, Enter, the menu).
    pub fn types_everywhere(self) -> bool {
        self == Self::Unified
    }
    /// Whether the control installs its Reset / Type value right-click menu.
    pub fn has_menu(self) -> bool {
        self == Self::Unified
    }
    /// Whether the held modifiers make an XY pad's drag fine: Shift, and under
    /// [`Self::Unified`] Alt/Option too. (A [`ValueControl`](super::ValueControl) drag reads
    /// [`is_fine`] in both presets.)
    pub fn pad_fine(self, modifiers: &Modifiers) -> bool {
        match self {
            Self::Classic => modifiers.shift,
            Self::Unified => is_fine(modifiers),
        }
    }
}

/// What a primary press does, decided at the press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressIntent {
    /// Restore the configured default now; start no drag.
    Reset,
    /// Open typed entry; start no drag.
    TypeValue,
    /// A relative fine drag from the current value. `reset_on_click`: released without
    /// moving past [`CLICK_SLOP`], it resets instead (an Alt/Option-click).
    Fine { reset_on_click: bool },
    /// The control's ordinary press.
    Plain,
}

/// Classify a primary press under `preset`. `field`: the control is a number field
/// (whose Classic double-click types rather than resets).
pub fn press_intent(
    preset: GesturePreset,
    modifiers: &Modifiers,
    click_count: usize,
    field: bool,
) -> PressIntent {
    match preset {
        GesturePreset::Classic => {
            if field && click_count >= 2 && !modifiers.control {
                return PressIntent::TypeValue;
            }
            match value_press(modifiers, click_count) {
                ValuePress::Reset => PressIntent::Reset,
                ValuePress::Fine => PressIntent::Fine {
                    reset_on_click: false,
                },
                ValuePress::Plain => PressIntent::Plain,
            }
        }
        GesturePreset::Unified => {
            if click_count >= 2 {
                // A double-click never resets, whatever is held.
                PressIntent::TypeValue
            } else if modifiers.control {
                PressIntent::Reset
            } else if modifiers.alt {
                PressIntent::Fine {
                    reset_on_click: true,
                }
            } else if modifiers.shift {
                PressIntent::Fine {
                    reset_on_click: false,
                }
            } else {
                PressIntent::Plain
            }
        }
    }
}

/// Whether a press armed to reset on click (`Fine { reset_on_click: true }`), whose pointer
/// never went further than `farthest` px from the press, is a click.
pub fn click_resets(farthest: f32) -> bool {
    farthest.is_finite() && farthest <= CLICK_SLOP
}

/// Whether a wheel step is fine under `preset`.
pub fn wheel_fine(preset: GesturePreset, modifiers: &Modifiers) -> bool {
    preset == GesturePreset::Unified && is_fine(modifiers)
}

/// Whether an arrow-key step is fine: Shift in both presets.
pub fn arrow_fine(modifiers: &Modifiers) -> bool {
    modifiers.shift
}

/// The wheel's vertical step, in lines (positive up): `dy`, or `dx` when Shift turned a
/// vertical wheel horizontal (as some platforms do) and the preset reads Shift.
pub fn wheel_lines(preset: GesturePreset, modifiers: &Modifiers, dx: f32, dy: f32) -> f32 {
    if dy.abs() <= f32::EPSILON && wheel_fine(preset, modifiers) {
        dx
    } else {
        dy
    }
}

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
    fn classic_intents_match_the_original_press() {
        let c = GesturePreset::Classic;
        assert_eq!(
            press_intent(c, &mods(false, false, false), 2, false),
            PressIntent::Reset
        );
        assert_eq!(
            press_intent(c, &mods(false, false, false), 2, true),
            PressIntent::TypeValue
        );
        assert_eq!(
            press_intent(c, &mods(false, false, true), 2, true),
            PressIntent::Reset
        );
        assert_eq!(
            press_intent(c, &mods(false, true, false), 1, false),
            PressIntent::Fine {
                reset_on_click: false
            }
        );
        assert_eq!(
            press_intent(c, &mods(false, false, false), 1, false),
            PressIntent::Plain
        );
        assert!(!wheel_fine(c, &mods(true, false, false)));
        assert_eq!(GesturePreset::default(), c);
        assert!(!c.has_menu() && !c.types_everywhere());
    }

    #[test]
    fn unified_intents() {
        let u = GesturePreset::Unified;
        for field in [false, true] {
            // A double-click types, never resets, even with Control held.
            assert_eq!(
                press_intent(u, &mods(false, false, false), 2, field),
                PressIntent::TypeValue
            );
            assert_eq!(
                press_intent(u, &mods(false, false, true), 2, field),
                PressIntent::TypeValue
            );
            assert_eq!(
                press_intent(u, &mods(false, false, true), 1, field),
                PressIntent::Reset
            );
            assert_eq!(
                press_intent(u, &mods(false, true, false), 1, field),
                PressIntent::Fine {
                    reset_on_click: true
                }
            );
            assert_eq!(
                press_intent(u, &mods(true, false, false), 1, field),
                PressIntent::Fine {
                    reset_on_click: false
                }
            );
            assert_eq!(
                press_intent(u, &mods(false, false, false), 1, field),
                PressIntent::Plain
            );
        }
        assert!(wheel_fine(u, &mods(true, false, false)));
        assert!(!wheel_fine(u, &mods(false, false, false)));
        assert!(u.has_menu() && u.types_everywhere());
    }

    #[test]
    fn alt_clicks_reset_only_within_the_slop() {
        assert!(click_resets(0.0));
        assert!(click_resets(CLICK_SLOP));
        assert!(!click_resets(CLICK_SLOP + 0.5));
        assert!(!click_resets(f32::NAN));
    }

    #[test]
    fn shifted_wheels_read_the_horizontal_delta() {
        let u = GesturePreset::Unified;
        let shift = mods(true, false, false);
        assert_eq!(wheel_lines(u, &shift, 2.0, 0.0), 2.0);
        assert_eq!(wheel_lines(u, &shift, 2.0, -1.0), -1.0);
        assert_eq!(wheel_lines(GesturePreset::Classic, &shift, 2.0, 0.0), 0.0);
        assert!(arrow_fine(&shift));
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
