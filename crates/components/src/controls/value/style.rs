//! [`ValueStyle`]: everything about a [`ValueControl`](super::ValueControl)'s look and
//! drag, as plain data with `const` presets.
//!
//! ```
//! # use guiraffe_components::controls::{ValueStyle, ValueLook};
//! # use guiraffe_components::Orientation;
//! // A 120 px mixer fader that hides its readout.
//! let fader = ValueStyle { length: Some(120.0), ..ValueStyle::FADER };
//! assert_eq!(fader.look, ValueLook::Slider);
//! assert_eq!(fader.orientation, Orientation::Vertical);
//! ```

use guiraffe_core::Size;

use crate::Orientation;

/// What the control draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueLook {
    /// A rotary dial: 270° sweep, value arc, pointer, modulation rings outside.
    Knob,
    /// A track with a filled part and a round thumb, along [`ValueStyle::orientation`]
    /// (a vertical one is a mixer fader).
    Slider,
    /// A compact numeric field with typed entry (double-click or Enter).
    Field,
}

/// How a plain (not fine) pointer drag moves the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueDrag {
    /// The value moves with the pointer's travel from where the press started; the press
    /// itself never changes it. A knob and a field: 200 px cover the range; a slider:
    /// its track length.
    Relative,
    /// The press jumps the value to the pointer (a slider's track position, a knob's
    /// angle), then the drag follows the pointer. A field has no position and drags
    /// relatively.
    Absolute,
}

/// A value control's look and drag. Every field is public; start from a preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueStyle {
    pub look: ValueLook,
    /// A slider's axis (a vertical slider has its minimum at the bottom). Knobs and fields
    /// ignore it.
    pub orientation: Orientation,
    /// A knob's diameter (`None`: 40 px); a slider's length along its axis (`None`: it
    /// fills its parent along that axis); a field's minimum width (`None`: twice its
    /// height).
    pub length: Option<f32>,
    pub drag: ValueDrag,
    /// Draw the modulation range and the per-route modulation arcs
    /// ([`ValueControl::set_modulation_arcs`](super::ValueControl::set_modulation_arcs)).
    /// Arcs take presses (depth drag, context menu) on knobs and sliders.
    pub show_mod_arcs: bool,
    /// Hide the value text: a knob shows its dial only (the value in a tooltip and above
    /// the dial while dragging), a slider its track only. The accessible value is
    /// unchanged. A field always shows its value.
    pub compact: bool,
    /// A field's control size (`Xs`, `Sm`, `Md`); the others ignore it.
    pub size: Size,
}

impl ValueStyle {
    /// A 40 px rotary knob with its value below, dragged vertically.
    pub const KNOB: ValueStyle = ValueStyle {
        look: ValueLook::Knob,
        orientation: Orientation::Vertical,
        length: None,
        drag: ValueDrag::Relative,
        show_mod_arcs: true,
        compact: false,
        size: Size::Sm,
    };

    /// A horizontal slider filling its parent's width: the press jumps to the pointer.
    pub const SLIDER: ValueStyle = ValueStyle {
        look: ValueLook::Slider,
        orientation: Orientation::Horizontal,
        length: None,
        drag: ValueDrag::Absolute,
        show_mod_arcs: true,
        compact: true,
        size: Size::Sm,
    };

    /// A vertical slider (a mixer fader) filling its parent's height, dragged relatively
    /// so a press on the cap never jumps the level.
    pub const FADER: ValueStyle = ValueStyle {
        orientation: Orientation::Vertical,
        drag: ValueDrag::Relative,
        ..Self::SLIDER
    };

    /// A compact numeric field: scrub by dragging, type on double-click or Enter.
    pub const NUMBER_FIELD: ValueStyle = ValueStyle {
        look: ValueLook::Field,
        orientation: Orientation::Horizontal,
        length: None,
        drag: ValueDrag::Relative,
        show_mod_arcs: false,
        compact: false,
        size: Size::Sm,
    };

    /// The presets by name, as the showcase and documents list them.
    pub const PRESETS: [(&'static str, ValueStyle); 4] = [
        ("knob", Self::KNOB),
        ("slider", Self::SLIDER),
        ("fader", Self::FADER),
        ("number-field", Self::NUMBER_FIELD),
    ];

    /// The preset called `name` ([`Self::PRESETS`]).
    pub fn preset(name: &str) -> Option<ValueStyle> {
        Self::PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)
    }

    pub fn is_vertical(&self) -> bool {
        self.orientation == Orientation::Vertical
    }

    /// A knob's diameter: [`Self::length`] clamped to 16–400 px, 40 by default.
    pub fn diameter(&self) -> f32 {
        match self.length {
            Some(px) if px.is_finite() => px.clamp(16.0, 400.0),
            _ => 40.0,
        }
    }

    /// The protocol kind the control registers as.
    pub fn bus_kind(&self) -> &'static str {
        match self.look {
            ValueLook::Knob => "knob",
            ValueLook::Slider => "slider",
            ValueLook::Field => "number-field",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_named_and_distinct() {
        for (name, style) in ValueStyle::PRESETS {
            assert_eq!(ValueStyle::preset(name), Some(style));
        }
        assert_eq!(ValueStyle::preset("dial"), None);
        assert!(ValueStyle::FADER.is_vertical() && !ValueStyle::SLIDER.is_vertical());
        assert_eq!(ValueStyle::SLIDER.drag, ValueDrag::Absolute);
        assert_eq!(ValueStyle::FADER.drag, ValueDrag::Relative);
    }

    #[test]
    fn knob_diameter_defaults_and_clamps() {
        assert_eq!(ValueStyle::KNOB.diameter(), 40.0);
        let big = ValueStyle {
            length: Some(1_000.0),
            ..ValueStyle::KNOB
        };
        assert_eq!(big.diameter(), 400.0);
        let nan = ValueStyle {
            length: Some(f32::NAN),
            ..ValueStyle::KNOB
        };
        assert_eq!(nan.diameter(), 40.0);
    }
}
