//! How every command surface presents a command it cannot run.
//!
//! The palette, menus and the ribbon all present availability through
//! [`CommandAvailability`], so they cannot drift apart: a disabled command stays listed but
//! inert, dimmed, says why in a hover tooltip, and exposes the same text as its accessible
//! description (screen readers announce it after the name).
//!
//! ```
//! use guiraffe_commands::{Command, CommandAvailability, CommandId, ContextStack};
//! let command = Command::new(CommandId::parse("clip.split")?, "Split", ())
//!     .enabled(false)
//!     .disabled_reason("Select a clip first");
//! let shown = CommandAvailability::of(&command, &ContextStack::default());
//! assert!(!shown.enabled());
//! assert_eq!(shown.reason().map(|r| r.as_ref()), Some("Select a clip first"));
//! # Ok::<(), guiraffe_commands::Error>(())
//! ```
use crate::{Command, ContextStack};
use guiraffe_components::button::Button;
use guiraffe_components::kit::Disableable;
use guiraffe_gpui::SharedString;

/// Whether a command can run here and, when it cannot, why. Pure data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandAvailability {
    reason: Option<SharedString>,
}

impl CommandAvailability {
    /// Available.
    pub fn available() -> Self {
        Self::default()
    }
    /// Unavailable, for `reason`.
    pub fn disabled(reason: impl Into<SharedString>) -> Self {
        Self {
            reason: Some(reason.into()),
        }
    }
    /// From [`Command::unavailable_reason`]: the command's own reason when disabled
    /// (`"Disabled"` when it gave none), `"Not available here"` outside its `when`.
    pub fn of<Run>(command: &Command<Run>, contexts: &ContextStack) -> Self {
        Self {
            reason: command
                .unavailable_reason(contexts)
                .map(|r| SharedString::from(r.to_owned())),
        }
    }
    pub fn enabled(&self) -> bool {
        self.reason.is_none()
    }
    /// Why the command cannot run, or `None` when it can.
    pub fn reason(&self) -> Option<&SharedString> {
        self.reason.as_ref()
    }
    /// A command row button: inert when unavailable, with the reason as its tooltip and
    /// accessible description. The caller still chooses the row's colors.
    pub fn button(&self, button: Button) -> Button {
        let button = button.disabled(!self.enabled());
        match &self.reason {
            Some(reason) => button.tooltip(reason.clone()),
            None => button,
        }
    }
    /// A palette action: listed but inert when unavailable, the reason as its tooltip and
    /// accessible description.
    pub fn spotlight(
        &self,
        action: guiraffe_overlays::SpotlightAction,
    ) -> guiraffe_overlays::SpotlightAction {
        guiraffe_overlays::SpotlightAction {
            disabled: !self.enabled(),
            tooltip: self.reason.clone(),
            ..action
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CommandId, When};

    fn command() -> Command {
        Command::new(CommandId::parse("clip.split").expect("id"), "Split", ())
    }

    #[test]
    fn reasons_follow_the_catalogue() {
        let none = ContextStack::default();
        assert!(CommandAvailability::of(&command(), &none).enabled());
        let disabled = command().enabled(false).disabled_reason("No audio device");
        assert_eq!(
            CommandAvailability::of(&disabled, &none),
            CommandAvailability::disabled("No audio device")
        );
        assert_eq!(
            CommandAvailability::of(&command().enabled(false), &none)
                .reason()
                .map(|r| r.as_ref()),
            Some("Disabled")
        );
        let elsewhere = command().when(When::parse("editor").expect("when"));
        assert_eq!(
            CommandAvailability::of(&elsewhere, &none)
                .reason()
                .map(|r| r.as_ref()),
            Some("Not available here")
        );
    }

    #[test]
    fn a_spotlight_action_carries_the_reason() {
        let action = guiraffe_overlays::SpotlightAction::new("clip.split", "Split").group("Clip");
        let shown = CommandAvailability::disabled("Select a clip first").spotlight(action);
        assert!(shown.disabled);
        assert_eq!(shown.tooltip.as_deref(), Some("Select a clip first"));
        assert_eq!(shown.group.as_deref(), Some("Clip"));
        let back = CommandAvailability::available().spotlight(shown);
        assert!(!back.disabled);
        assert_eq!(back.tooltip, None);
    }
}
