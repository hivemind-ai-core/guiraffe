//! Message severity, shared by in-window toasts and desktop notification cards.
use guiraffe_gpui::component::IconName;
use serde::{Deserialize, Serialize};

use crate::ColorName;

/// How serious a message is. Picks the accent colour, the default icon, the
/// accessible role and the label screen readers announce before the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Severity {
    /// No accent and no icon.
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    pub const ALL: [Self; 5] = [
        Self::Neutral,
        Self::Info,
        Self::Success,
        Self::Warning,
        Self::Error,
    ];

    /// The accent hue (`None` for [`Severity::Neutral`]).
    pub fn accent(self) -> Option<ColorName> {
        match self {
            Self::Neutral => None,
            Self::Info => Some(ColorName::Blue),
            Self::Success => Some(ColorName::Green),
            Self::Warning => Some(ColorName::Orange),
            Self::Error => Some(ColorName::Red),
        }
    }

    /// The default icon (`None` for [`Severity::Neutral`]).
    pub fn icon(self) -> Option<IconName> {
        match self {
            Self::Neutral => None,
            Self::Info => Some(IconName::Info),
            Self::Success => Some(IconName::CircleCheck),
            Self::Warning => Some(IconName::TriangleAlert),
            Self::Error => Some(IconName::CircleX),
        }
    }

    /// The word announced before the message.
    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral => "Notification",
            Self::Info => "Information",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }

    /// Warnings and errors interrupt (`alert`); the rest are polite (`status`).
    pub fn is_alert(self) -> bool {
        matches!(self, Self::Warning | Self::Error)
    }

    /// The accessible role for a message of this severity.
    pub fn role(self) -> guiraffe_gpui::Role {
        if self.is_alert() {
            guiraffe_gpui::Role::Alert
        } else {
            guiraffe_gpui::Role::Status
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_severity_but_neutral_has_an_accent_and_icon() {
        for severity in Severity::ALL {
            let neutral = severity == Severity::Neutral;
            assert_eq!(severity.accent().is_none(), neutral, "{severity:?}");
            assert_eq!(severity.icon().is_none(), neutral, "{severity:?}");
        }
    }

    #[test]
    fn only_warning_and_error_are_alerts() {
        let alerts: Vec<_> = Severity::ALL.into_iter().filter(|s| s.is_alert()).collect();
        assert_eq!(alerts, [Severity::Warning, Severity::Error]);
        assert_eq!(Severity::Error.role(), guiraffe_gpui::Role::Alert);
        assert_eq!(Severity::Info.role(), guiraffe_gpui::Role::Status);
    }
}
