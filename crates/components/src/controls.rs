//! Drivable control entities for the shared control protocol.
//!
//! The kit builders (`Button`, `Checkbox`, ...) stay the zero-cost default for an
//! unbound, unnamed control. These entities are opt-in: build one when a control
//! needs an inspect path or (from item 9) a store binding.
//!
//! ```ignore
//! let theme = ToggleControl::new(ToggleStyle::SWITCH).label("Dark mode").path("settings/dark").build(window, cx);
//! ```
//!
//! Every control has the same surface:
//! - `XControl::new()` plus builder props, then `.path(..)` to register it on the
//!   window's action bus at build time. Without a path nothing is registered.
//! - `build(window, cx) -> Entity<XControl>`, or `build_later(cx)` where no window is at
//!   hand: the path is reserved at once and registers in the window the control first
//!   renders in, following it if it renders in another. Until then the bus answers
//!   queries and actions for the path with `ActionError::NotMounted`. Text inputs, selects
//!   and number fields make their kit state at that first render.
//! - A typed event (`XEvent`) per user-visible change. Bindings subscribe to it for
//!   `control → store`.
//! - Host setters (`set_checked`, `set_value`, ...) for `store → control`. They never
//!   emit, so a host write never echoes as a user action.
//!
//! Pointer and keyboard handlers build the same erased [`Action`] a bus client sends.
//! A registered control dispatches it through [`guiraffe_core::protocol::ActionBus`], tagged `Source::Pointer`
//! or `Source::Keyboard`, so interceptors see physical input too. An unregistered
//! control applies it directly. Both paths run the same [`Drive::apply`].
//!
//! Payloads: `set_value` takes a `Bool`, `Num` or `Str` matching the control.
//! `select` and a menu's `activate` take a `Num` index. `increment` and
//! `decrement` take `Null`.
use crate::button::Button;
pub use crate::button::Variant;
use crate::kit::IconName;
use crate::{
    input::{Input, InputEvent, InputState},
    kit::{
        Disableable, IndexPath, Selectable, Sizable, Size as KitSize,
        checkbox::Checkbox,
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
    },
};
use guiraffe_core::protocol::{
    Action, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe, Outcome, Source,
    names,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{
    App, AppContext, Context, ElementId, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window, div,
};
use std::rc::Rc;

use guiraffe_core::protocol::control::*;

macro_rules! identified {
    ($($ty:ty),*) => {$(
        impl Identified for $ty {
            fn identity_mut(&mut self) -> &mut Identity {
                &mut self.identity
            }
            fn identity(&self) -> &Identity {
                &self.identity
            }
        }
        impl $ty {
            /// The bus handle, when built with a path.
            pub fn control_id(&self) -> Option<ControlId> {
                self.identity.id
            }
            /// The id of the rendered root element (the path when registered).
            pub fn element_id(&self) -> ElementId {
                self.identity.element()
            }
        }
    )*};
}

/// The compact sizes a button control renders at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ControlSize {
    #[default]
    Medium,
    Small,
    XSmall,
}

impl ControlSize {
    fn kit(self) -> KitSize {
        match self {
            Self::Medium => KitSize::Medium,
            Self::Small => KitSize::Small,
            Self::XSmall => KitSize::XSmall,
        }
    }
}

mod text_input;
pub use text_input::*;

mod select;
pub use select::*;

mod menu;
pub use menu::*;

mod cycle;
pub use cycle::*;

mod toggle;
pub use toggle::*;

mod value;
pub use value::*;

mod xypad;
pub use xypad::*;
mod value_gesture;
pub use value_gesture::{
    CLICK_SLOP, FINE_SCALE, GesturePreset, PressIntent, RelativeDrag, ValuePress, arrow_fine,
    click_resets, is_fine, press_intent, value_press, wheel_fine, wheel_lines,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn act(name: &'static str, payload: Value) -> Action {
        action(name, payload)
    }

    #[test]
    fn payloads_decode_and_reject() {
        assert_eq!(
            decode_toggle(&act(names::SET_VALUE, Value::Bool(true))),
            Ok(ToggleAction::Set(true))
        );
        assert!(decode_toggle(&act(names::SET_VALUE, Value::Null)).is_err());
        assert_eq!(
            decode_toggle(&act(names::OPEN, Value::Null)),
            Err(ActionError::Unsupported)
        );
        assert_eq!(
            index_payload(&act(names::SELECT, Value::Num(2.0)), 3),
            Ok(2)
        );
        for bad in [3.0, -1.0, 0.5, f64::NAN] {
            assert!(index_payload(&act(names::SELECT, Value::Num(bad)), 3).is_err());
        }
        assert!(num_payload(&act(names::SET_VALUE, Value::Num(f64::INFINITY))).is_err());
    }
}
