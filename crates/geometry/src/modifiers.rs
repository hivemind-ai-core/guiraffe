//! The modifier keys, GPUI-free: what gestures report and what selection and snap read.
//! A setting that names one key is a [`Modifier`]; one that can be off is an
//! `Option<Modifier>` (`None`: never). `guiraffe_core::ModifiersExt` converts GPUI's
//! modifiers at the element edge.

/// The modifier keys held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// Command on macOS, the Windows or Super key elsewhere.
    pub platform: bool,
    pub function: bool,
}

impl Modifiers {
    /// No key held.
    pub const NONE: Self = Self {
        shift: false,
        control: false,
        alt: false,
        platform: false,
        function: false,
    };

    /// Whether any key is held.
    pub fn any(&self) -> bool {
        self.shift || self.control || self.alt || self.platform || self.function
    }
}

/// One modifier key, as a setting (a bypass, an extend key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Modifier {
    Shift,
    Control,
    Alt,
    Platform,
    Function,
    /// Control or Platform: the shortcut key on every OS (Cmd on macOS, Ctrl elsewhere),
    /// without per-OS settings.
    Command,
}

impl Modifier {
    /// Whether this key is among `held`.
    pub fn held(self, held: &Modifiers) -> bool {
        match self {
            Self::Shift => held.shift,
            Self::Control => held.control,
            Self::Alt => held.alt,
            Self::Platform => held.platform,
            Self::Function => held.function,
            Self::Command => held.control || held.platform,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_is_held_when_its_key_is() {
        let held = Modifiers {
            alt: true,
            ..Modifiers::NONE
        };
        assert!(Modifier::Alt.held(&held));
        assert!(!Modifier::Shift.held(&held));
        assert!(!Modifier::Command.held(&held));
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::NONE
        };
        let cmd = Modifiers {
            platform: true,
            ..Modifiers::NONE
        };
        assert!(Modifier::Command.held(&ctrl) && Modifier::Command.held(&cmd));
        assert!(held.any());
        assert!(!Modifiers::default().any());
        assert_eq!(Modifiers::default(), Modifiers::NONE);
    }
}
