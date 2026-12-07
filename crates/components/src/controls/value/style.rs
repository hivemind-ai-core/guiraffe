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
    /// The finer look of a knob or slider: value-arc policy, caption, stroke widths, thumb.
    /// [`ValueAppearance::DEFAULT`] is the look the presets have always had.
    pub appearance: ValueAppearance,
}

/// When a knob's value arc, or a slider's filled part, shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueArc {
    /// Always.
    Always,
    /// While the pointer is over the control, during a drag or typed entry, and whenever
    /// modulation (a range or arcs) shows. The pointer or thumb and the track always show.
    Interactive,
}

/// Where the built-in label text sits on a knob or slider (a field shows none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueCaption {
    /// No visible label; the label is the accessible name only.
    Hidden,
    /// Before the dial or track: above it, or left of a horizontal slider.
    Above,
    /// After the dial or track and before the value readout.
    Below,
}

/// Which circle a knob's live-value dot rides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiveRing {
    /// The value arc.
    Value,
    /// Modulation ring `i` (0 innermost), at the live value's mapped travel. The ring's
    /// place is fixed by its index, whether or not that arc is present.
    Modulation(usize),
}

/// How a slider's thumb is painted. Its hit geometry never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueThumb {
    /// A raised disc with a ring in the value colour.
    Raised,
    /// A disc filled with the value colour.
    Solid,
}

/// The finer look of a [`ValueStyle`]: plain data, every field independent. Sizes are px;
/// `None` takes the look's own size. None of it changes the value's hit geometry (a
/// slider's travel, a knob's drag), and the accessible name and value never change.
///
/// ```
/// # use guiraffe_components::controls::{ValueCaption, LiveRing, ValueThumb, ValueAppearance, ValueArc, ValueStyle};
/// // Thin modulation rings, a 4 px live dot on the first ring, the label above the dial
/// // and no readout (the host shows the value in a cell of its own).
/// let knob = ValueStyle {
///     appearance: ValueAppearance {
///         value_arc: ValueArc::Interactive,
///         caption: ValueCaption::Above,
///         readout: false,
///         mod_width: Some(2.0),
///         live_radius: Some(2.0),
///         live_ring: LiveRing::Modulation(0),
///         ..ValueAppearance::DEFAULT
///     },
///     ..ValueStyle::KNOB
/// };
/// // A fader with a thin rail and a solid thumb.
/// let fader = ValueStyle {
///     appearance: ValueAppearance { track: Some(2.0), thumb: ValueThumb::Solid, ..ValueAppearance::DEFAULT },
///     ..ValueStyle::FADER
/// };
/// # let _ = (knob, fader);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueAppearance {
    pub value_arc: ValueArc,
    pub caption: ValueCaption,
    /// Show the formatted value as text (below a knob, after a slider). `false` hides
    /// every built-in value text, for a host that shows the value in a cell of its own:
    /// the readout, and with [`ValueStyle::compact`] also the value floating above while
    /// dragging and the value tooltip. The accessible value is unchanged, so assistive
    /// technology still reads it. ([`ValueStyle::compact`] alone hides the readout but
    /// shows the value while dragging and in a tooltip.) A field always shows its value.
    pub readout: bool,
    /// Modulation ring (knob) or lane (slider) stroke width, and the range's stroke.
    /// Rings and lanes are hit-tested where they paint.
    pub mod_width: Option<f32>,
    /// The live-value dot's radius (its halo adds 1 px).
    pub live_radius: Option<f32>,
    /// Which circle a knob's live dot rides.
    pub live_ring: LiveRing,
    /// A slider's rail and fill thickness, at most the slider's breadth.
    pub track: Option<f32>,
    pub thumb: ValueThumb,
    /// A slider's painted thumb radius, at most half the thumb's hit size.
    pub thumb_radius: Option<f32>,
}

impl ValueAppearance {
    /// Every look as it has always been.
    pub const DEFAULT: ValueAppearance = ValueAppearance {
        value_arc: ValueArc::Always,
        caption: ValueCaption::Hidden,
        readout: true,
        mod_width: None,
        live_radius: None,
        live_ring: LiveRing::Value,
        track: None,
        thumb: ValueThumb::Raised,
        thumb_radius: None,
    };

    /// Whether the value arc or fill shows, given the control's state. Pure.
    pub fn shows_value(&self, hovered: bool, active: bool, modulated: bool) -> bool {
        match self.value_arc {
            ValueArc::Always => true,
            ValueArc::Interactive => hovered || active || modulated,
        }
    }
}

impl Default for ValueAppearance {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A finite, positive px size clamped to `lo..=hi`, or `None`.
pub(super) fn px_in(size: Option<f32>, lo: f32, hi: f32) -> Option<f32> {
    size.filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.clamp(lo, hi))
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
        appearance: ValueAppearance::DEFAULT,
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
        appearance: ValueAppearance::DEFAULT,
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
        appearance: ValueAppearance::DEFAULT,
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
    fn interactive_arcs_show_on_any_activity() {
        let a = ValueAppearance {
            value_arc: ValueArc::Interactive,
            ..ValueAppearance::DEFAULT
        };
        assert!(!a.shows_value(false, false, false));
        assert!(a.shows_value(true, false, false));
        assert!(a.shows_value(false, true, false));
        assert!(a.shows_value(false, false, true));
        assert!(ValueAppearance::DEFAULT.shows_value(false, false, false));
        for (_, p) in ValueStyle::PRESETS {
            assert_eq!(p.appearance, ValueAppearance::DEFAULT);
        }
    }

    #[test]
    fn sizes_are_finite_and_clamped() {
        assert_eq!(px_in(None, 1.0, 8.0), None);
        assert_eq!(px_in(Some(f32::NAN), 1.0, 8.0), None);
        assert_eq!(px_in(Some(-2.0), 1.0, 8.0), None);
        assert_eq!(px_in(Some(0.2), 1.0, 8.0), Some(1.0));
        assert_eq!(px_in(Some(20.0), 1.0, 8.0), Some(8.0));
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
