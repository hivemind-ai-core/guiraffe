//! The pointer gestures every value control shares (knob, slider, mixer fader):
//! Shift- or Alt/Option-drag for a fine adjustment, Control-click (and double-click) to
//! reset to the configured default. The pure part ([`value_press`], [`RelativeDrag`]) is
//! plain values, unit-tested here; the slider glue below wires it into [`SliderControl`].

use gpui_kit::{
    App, DispatchPhase, InteractiveElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Stateful, Styled, WeakEntity, Window, canvas,
};
use guiraffe_core::protocol::{Source, names};
use guiraffe_core::widget_value::Value;

use super::{SliderControl, action, route};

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

/// A pointer drag on a slider. `rel` is `None` while the kit slider runs its ordinary
/// absolute drag; the first fine modifier takes the drag over, relative, until release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SliderDrag {
    rel: Option<RelativeDrag>,
}

/// The position along a slider's axis that grows with its value.
fn along(vertical: bool, p: Point<Pixels>) -> f64 {
    if vertical {
        -f64::from(f32::from(p.y))
    } else {
        f64::from(f32::from(p.x))
    }
}

/// Add the shared gestures to a slider's root element.
pub(super) fn slider_gestures(
    root: Stateful<gpui_kit::Div>,
    this: WeakEntity<SliderControl>,
    dragging: bool,
) -> Stateful<gpui_kit::Div> {
    let down = this.clone();
    let root = root.capture_any_mouse_down(move |e: &MouseDownEvent, window, cx| {
        if e.button != MouseButton::Left {
            return;
        }
        slider_down(&down, e, window, cx);
    });
    if !dragging {
        return root;
    }
    root.child(
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moves = this.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    // Capture: a relative drag claims the move before the kit's absolute one.
                    if phase == DispatchPhase::Capture && slider_move(&moves, e, window, cx) {
                        cx.stop_propagation();
                    }
                });
                let ups = this.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && let Some(entity) = ups.upgrade()
                    {
                        entity.update(cx, |s, cx| {
                            s.drag = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0(),
    )
}

fn slider_down(
    this: &WeakEntity<SliderControl>,
    e: &MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    if entity.read(cx).disabled {
        return;
    }
    match value_press(&e.modifiers, e.click_count) {
        ValuePress::Reset => {
            window.prevent_default();
            cx.stop_propagation();
            entity.update(cx, |s, cx| {
                s.drag = None;
                cx.notify();
            });
            let target = entity.read(cx).default_value();
            let _ = route(
                this,
                action(names::SET_VALUE, Value::Num(target)),
                Source::Pointer,
                window,
                cx,
            );
        }
        press => {
            let fine = press == ValuePress::Fine;
            if fine {
                // The kit would jump the thumb to the pointer: keep the press ourselves.
                window.prevent_default();
                cx.stop_propagation();
            }
            entity.update(cx, |s, cx| {
                let vertical = s.vertical;
                let travel = s.travel();
                s.drag = Some(SliderDrag {
                    rel: fine.then(|| RelativeDrag::new(along(vertical, e.position), travel, true)),
                });
                cx.notify();
            });
        }
    }
}

/// Follow a slider drag; true when the move was handled here (relative).
fn slider_move(
    this: &WeakEntity<SliderControl>,
    e: &MouseMoveEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(entity) = this.upgrade() else {
        return false;
    };
    if e.pressed_button != Some(MouseButton::Left) {
        return false;
    }
    let fine = is_fine(&e.modifiers);
    let target = entity.update(cx, |s, cx| {
        let drag = s.drag?;
        let vertical = s.vertical;
        let pointer = along(vertical, e.position);
        let mut rel = match drag.rel {
            Some(rel) => rel,
            None if fine => RelativeDrag::new(pointer, s.travel(), false),
            None => return None,
        };
        let bounds = s.state.read(cx).bounds();
        let length = f64::from(f32::from(if vertical {
            bounds.size.height
        } else {
            bounds.size.width
        }));
        if length <= 0.0 {
            return None;
        }
        let travel = rel.travel_at(pointer, fine, 1.0 / length);
        s.drag = Some(SliderDrag { rel: Some(rel) });
        Some(s.value_at_travel(travel))
    });
    let Some(value) = target else { return false };
    if value != entity.read(cx).value_f64() {
        let _ = route(
            this,
            action(names::SET_VALUE, Value::Num(value)),
            Source::Pointer,
            window,
            cx,
        );
    }
    true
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
