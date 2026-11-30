//! [`SegmentedStyle`]: everything about a [`SegmentedControl`](super::SegmentedControl)'s
//! look and behaviour, as plain data with `const` presets.
//!
//! A host starts from a preset and overrides any field:
//!
//! ```
//! # use guiraffe_components::{Orientation, SegmentedStyle, SegmentedRole};
//! let mixer = SegmentedStyle { orientation: Orientation::Vertical, ..SegmentedStyle::SEGMENTED };
//! assert_eq!(mixer.role, SegmentedRole::RadioGroup);
//! ```

use guiraffe_core::{ColorName, FocusPolicy, Size};

use crate::Orientation;

/// How the items and the selection are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SegmentedLook {
    /// Items on a baseline; the selection is an accent underline (a bar on a vertical
    /// strip's inner edge).
    Underline,
    /// Items on a recessed track; the selection is a raised chip.
    Track,
    /// Rounded, outlined chips with gaps between them; the selection is a tinted chip
    /// with a check mark.
    Chip,
}

/// How the selection indicator moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SegmentedIndicator {
    /// No indicator: the selected item shows by its label's weight and colour only (and,
    /// on a track, the indicator jumps without animating).
    None,
    /// Painted on the selected item itself; it never animates and costs nothing per
    /// frame. On a track this is the compact pill row.
    Static,
    /// A separate layer that slides to the selected item with a spring. Only the
    /// control re-renders while it moves.
    Spring,
}

/// What assistive technology is told the control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SegmentedRole {
    /// `TabList` of `Tab`s.
    TabList,
    /// `RadioGroup` of `RadioButton`s.
    RadioGroup,
}

/// What the arrow keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SegmentedActivation {
    /// Arrows move a roving focus; Enter or Space selects (tabs).
    Manual,
    /// Arrows select (a radio group).
    FollowsFocus,
}

/// What happens when the items don't fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SegmentedOverflow {
    /// Clip at the control's bounds.
    #[default]
    Clip,
    /// Scroll, with edge fades and arrows on the sides that have more (rows only; a
    /// vertical control clips).
    Scroll,
    /// Wrap onto more rows.
    Wrap,
    /// Move the items that don't fit into a trailing "…" menu.
    Menu,
}

/// A segmented control's look and behaviour. Every field is public; start from a preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentedStyle {
    pub look: SegmentedLook,
    pub indicator: SegmentedIndicator,
    pub role: SegmentedRole,
    pub activation: SegmentedActivation,
    /// A row (Left/Right) or a column (Up/Down). Home/End work in both.
    pub orientation: Orientation,
    pub overflow: SegmentedOverflow,
    /// Xs, Sm or Md; `None` inherits the context's control size.
    pub size: Option<Size>,
    /// Stretch to the width it is given.
    pub full_width: bool,
    /// Show close buttons on closable items, and close with Delete or Ctrl+W.
    pub closable: bool,
    /// Pointer focus, Tab stop and focus indicator ([`FocusPolicy::INHERIT`]: a press
    /// never takes focus, a Tab stop only inside a focus scope, ring on keyboard focus).
    pub focus: FocusPolicy,
    /// Width of a vertical underline strip; `None` is twice the item height.
    pub strip_width: Option<f32>,
    /// Emit [`SegmentedEvent::Reselected`](super::SegmentedEvent::Reselected) when the
    /// selected item is activated again.
    pub reselect_events: bool,
    /// The selection colour; `None` follows the theme's
    /// [`selected`](guiraffe_core::GuiraffeTheme::selected) token.
    pub selected_color: Option<ColorName>,
}

impl SegmentedStyle {
    /// A primary tab row: underlined, a tab list with manual activation, closable tabs,
    /// a "…" menu when the tabs don't fit.
    pub const TABS: SegmentedStyle = SegmentedStyle {
        look: SegmentedLook::Underline,
        indicator: SegmentedIndicator::Static,
        role: SegmentedRole::TabList,
        activation: SegmentedActivation::Manual,
        orientation: Orientation::Horizontal,
        overflow: SegmentedOverflow::Menu,
        size: Some(Size::Sm),
        full_width: false,
        closable: true,
        focus: FocusPolicy::INHERIT,
        strip_width: None,
        reselect_events: false,
        selected_color: None,
    };

    /// [`Self::TABS`] as a fixed-width strip, tabs stacked top to bottom.
    pub const TABS_VERTICAL: SegmentedStyle = SegmentedStyle {
        orientation: Orientation::Vertical,
        ..Self::TABS
    };

    /// A compact secondary tab row: tabs on a recessed track, the selected one a pill.
    pub const PILL_TABS: SegmentedStyle = SegmentedStyle {
        look: SegmentedLook::Track,
        ..Self::TABS
    };

    /// A segmented control: a radio group on a track whose indicator slides with a
    /// spring; arrows select.
    pub const SEGMENTED: SegmentedStyle = SegmentedStyle {
        look: SegmentedLook::Track,
        indicator: SegmentedIndicator::Spring,
        role: SegmentedRole::RadioGroup,
        activation: SegmentedActivation::FollowsFocus,
        orientation: Orientation::Horizontal,
        overflow: SegmentedOverflow::Clip,
        size: None,
        full_width: false,
        closable: false,
        focus: FocusPolicy::INHERIT,
        strip_width: None,
        reselect_events: false,
        selected_color: None,
    };

    /// Single-select chips: a radio group of outlined chips that wrap.
    pub const CHIPS: SegmentedStyle = SegmentedStyle {
        look: SegmentedLook::Chip,
        indicator: SegmentedIndicator::Static,
        overflow: SegmentedOverflow::Wrap,
        ..Self::SEGMENTED
    };

    /// The presets by name, as the showcase and documents list them.
    pub const PRESETS: [(&'static str, SegmentedStyle); 5] = [
        ("tabs", Self::TABS),
        ("tabs-vertical", Self::TABS_VERTICAL),
        ("pill-tabs", Self::PILL_TABS),
        ("segmented", Self::SEGMENTED),
        ("chips", Self::CHIPS),
    ];

    /// The preset called `name` ([`Self::PRESETS`]).
    pub fn preset(name: &str) -> Option<SegmentedStyle> {
        Self::PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)
    }

    pub fn is_vertical(&self) -> bool {
        self.orientation == Orientation::Vertical
    }

    /// Which renderer draws this style.
    pub fn engine(&self) -> Engine {
        match (self.look, self.indicator) {
            (SegmentedLook::Chip, _) => Engine::Chips,
            (SegmentedLook::Underline, _) | (SegmentedLook::Track, SegmentedIndicator::Static) => {
                Engine::Row
            }
            (SegmentedLook::Track, _) => Engine::Segments,
        }
    }

    /// The control kind on the action bus: `tabs` for a tab list, else `segmented`.
    pub fn bus_kind(&self) -> &'static str {
        match self.role {
            SegmentedRole::TabList => "tabs",
            SegmentedRole::RadioGroup => "segmented",
        }
    }
}

impl Default for SegmentedStyle {
    fn default() -> Self {
        Self::SEGMENTED
    }
}

/// The renderer behind a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// Items painted with their own selection (underline, a vertical bar or a pill), a
    /// roving focus ring per item.
    Row,
    /// Equal-height segments on a track with a separate, measured indicator layer.
    Segments,
    /// Outlined chips with gaps.
    Chips,
}

/// One keyboard step through the visible, enabled items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
    First,
    Last,
}

/// An arrow key, as the control's key bindings report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

/// The step an arrow makes in `orientation`: Left/Right in a row, Up/Down in a column.
/// The other axis does nothing, so it stays free for the host.
pub fn arrow_step(arrow: Arrow, orientation: Orientation) -> Option<Step> {
    match (arrow, orientation) {
        (Arrow::Left, Orientation::Horizontal) | (Arrow::Up, Orientation::Vertical) => {
            Some(Step::Previous)
        }
        (Arrow::Right, Orientation::Horizontal) | (Arrow::Down, Orientation::Vertical) => {
            Some(Step::Next)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_pick_their_engine_role_and_activation() {
        use SegmentedStyle as S;
        assert_eq!(S::TABS.engine(), Engine::Row);
        assert_eq!(S::TABS_VERTICAL.engine(), Engine::Row);
        assert_eq!(S::PILL_TABS.engine(), Engine::Row);
        assert_eq!(S::SEGMENTED.engine(), Engine::Segments);
        assert_eq!(S::CHIPS.engine(), Engine::Chips);
        for s in [S::TABS, S::TABS_VERTICAL, S::PILL_TABS] {
            assert_eq!(
                (s.role, s.activation),
                (SegmentedRole::TabList, SegmentedActivation::Manual)
            );
            assert_eq!(s.bus_kind(), "tabs");
        }
        for s in [S::SEGMENTED, S::CHIPS] {
            assert_eq!(
                (s.role, s.activation),
                (SegmentedRole::RadioGroup, SegmentedActivation::FollowsFocus)
            );
            assert_eq!(s.bus_kind(), "segmented");
        }
        assert!(S::TABS_VERTICAL.is_vertical() && !S::TABS.is_vertical());
        assert_eq!(S::default(), S::SEGMENTED);
    }

    #[test]
    fn a_track_without_animation_keeps_the_segment_engine() {
        let s = SegmentedStyle {
            indicator: SegmentedIndicator::None,
            ..SegmentedStyle::SEGMENTED
        };
        assert_eq!(s.engine(), Engine::Segments);
        let underline = SegmentedStyle {
            indicator: SegmentedIndicator::Spring,
            ..SegmentedStyle::TABS
        };
        assert_eq!(underline.engine(), Engine::Row);
    }

    #[test]
    fn presets_by_name() {
        for (name, style) in SegmentedStyle::PRESETS {
            assert_eq!(SegmentedStyle::preset(name), Some(style));
        }
        assert_eq!(SegmentedStyle::preset("nope"), None);
    }

    #[test]
    fn arrows_follow_the_orientation() {
        use Orientation::{Horizontal, Vertical};
        assert_eq!(arrow_step(Arrow::Left, Horizontal), Some(Step::Previous));
        assert_eq!(arrow_step(Arrow::Right, Horizontal), Some(Step::Next));
        assert_eq!(arrow_step(Arrow::Up, Horizontal), None, "free for the host");
        assert_eq!(arrow_step(Arrow::Up, Vertical), Some(Step::Previous));
        assert_eq!(arrow_step(Arrow::Down, Vertical), Some(Step::Next));
        assert_eq!(arrow_step(Arrow::Left, Vertical), None);
    }
}
