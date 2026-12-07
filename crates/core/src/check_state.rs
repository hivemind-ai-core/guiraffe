//! The on/off/mixed state of a toggle shown in a list: a palette or ribbon command, a menu
//! item. One vocabulary for every surface, mapped to the accessibility tree's toggled state.

/// Whether a toggle is off, on, or mixed (on for part of a selection, say).
///
/// Surfaces draw `On` as a check mark and `Mixed` as a dash, in the leading slot, over the
/// theme's selected state, and expose it to assistive technology as toggled (aria-pressed
/// or aria-checked, by role) with [`CheckState::toggled`]. `Off` keeps the slot empty but
/// still tells assistive technology the item is a toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CheckState {
    #[default]
    Off,
    On,
    Mixed,
}

impl CheckState {
    /// `On` or `Mixed`: the surface paints the active state.
    pub fn is_active(self) -> bool {
        self != Self::Off
    }
    /// The accessibility tree's form of the state.
    pub fn toggled(self) -> gpui_kit::Toggled {
        match self {
            Self::Off => gpui_kit::Toggled::False,
            Self::On => gpui_kit::Toggled::True,
            Self::Mixed => gpui_kit::Toggled::Mixed,
        }
    }
}

impl From<bool> for CheckState {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bools_and_accessibility_map_one_to_one() {
        assert_eq!(CheckState::from(true), CheckState::On);
        assert_eq!(CheckState::from(false), CheckState::Off);
        assert!(!CheckState::Off.is_active());
        assert!(CheckState::On.is_active() && CheckState::Mixed.is_active());
        assert_eq!(CheckState::Off.toggled(), gpui_kit::Toggled::False);
        assert_eq!(CheckState::On.toggled(), gpui_kit::Toggled::True);
        assert_eq!(CheckState::Mixed.toggled(), gpui_kit::Toggled::Mixed);
    }
}
