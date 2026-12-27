//! Commands as clients of the action bus (control-protocol design, section 6).
//!
//! A command can be "apply action X to control Y" with no closure ([`crate::Handler::apply`]),
//! and every registered control action is addressable as the command
//! `control.<path>.<action>` without registering anything. Spotlight lists them when it
//! opens; a shortcut binds one with [`crate::Commands::control_command`]. Nothing is
//! enumerated or allocated for controls until a palette opens or a binding is made.
use crate::{Command, CommandId, Commands, Error, Handler};
use guiraffe_core::{
    protocol::{Action, ActionBus, ActionError, ControlId, Outcome, Source},
    widget_value::Value,
};
use guiraffe_gpui::{App, SharedString, Window};

/// Command-id prefix for control actions.
pub const PREFIX: &str = "control.";

/// A declarative command target: the action to apply and the control path to apply it to.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlAction {
    pub path: SharedString,
    pub action: Action,
}

impl ControlAction {
    /// `control.<path>.<action>`, with a `Null` payload (the shared bindable actions).
    pub fn parse(id: &str) -> Option<Self> {
        let (path, name) = id.strip_prefix(PREFIX)?.rsplit_once('.')?;
        if path.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self {
            path: path.to_owned().into(),
            action: Action {
                name: name.to_owned().into(),
                payload: Value::Null,
            },
        })
    }
    /// The command id this target answers to.
    pub fn command_id(path: &str, action: &str) -> String {
        format!("{PREFIX}{path}.{action}")
    }
    /// Dispatch with `source` to the control at the path, wherever it is registered.
    pub fn dispatch(&self, source: Source, cx: &mut App) -> Result<Outcome, Error> {
        self.run(None, source, None, cx)
    }
    /// Dispatch with `source`, preferring the control `window` holds at the path.
    pub fn dispatch_in(
        &self,
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, Error> {
        self.run(None, source, Some(window), cx)
    }
    /// Dispatch, naming the `command` declared as this action to interceptors.
    pub(crate) fn run(
        &self,
        command: Option<&str>,
        source: Source,
        window: Option<&mut Window>,
        cx: &mut App,
    ) -> Result<Outcome, Error> {
        let id = ControlId::lookup(&self.path, cx)
            .ok_or_else(|| rejected(&self.path, ActionError::UnknownTarget))?;
        match window {
            Some(window) if ActionBus::describe_in(id, window, cx).is_ok() => {
                ActionBus::dispatch_in_as(id, &self.action, source, command, window, cx)
            }
            _ => ActionBus::dispatch_as(id.into(), &self.action, source, command, cx),
        }
        .map_err(|error| rejected(&self.path, error))
    }
}

pub(crate) fn rejected(path: &str, error: ActionError) -> Error {
    if let ActionError::HandlerPanicked { action, .. } = &error {
        return Error::HandlerPanicked(format!("{path}: {action}"));
    }
    Error::Action {
        path: path.to_owned(),
        error,
    }
}

/// "set_value" -> "Set value".
fn title(action: &str) -> String {
    let mut out = String::with_capacity(action.len());
    for (i, c) in action.chars().enumerate() {
        match (i, c) {
            (0, c) => out.extend(c.to_uppercase()),
            (_, '_') => out.push(' '),
            (_, c) => out.push(c),
        }
    }
    out
}

/// The control's display name (its snapshot label, else the last path segment) and its
/// toggle state, from one snapshot.
fn label_and_checked(
    id: impl Into<guiraffe_core::protocol::Target>,
    path: &str,
    cx: &App,
) -> (String, Option<bool>) {
    let snapshot = ActionBus::query(id, cx).ok();
    let checked = snapshot.as_ref().and_then(|snapshot| snapshot.checked);
    let label = snapshot
        .and_then(|snapshot| snapshot.label)
        .map(|label| label.to_string())
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned());
    (label, checked)
}

/// Catalogue metadata for a control kind: the widget's summary, when the kind is a
/// catalogue widget id.
fn summary(kind: &str, cx: &App) -> Option<&'static str> {
    cx.try_global::<guiraffe_core::widget_catalog::WidgetRegistry>()?
        .registrations()
        .find(|registration| registration.spec.id == kind)
        .map(|registration| registration.spec.summary)
}

/// One Spotlight entry per bindable action of every control registered in `window`.
/// Called only when a palette opens.
pub(crate) fn spotlight_actions(
    window: &Window,
    cx: &App,
) -> Vec<guiraffe_overlays::SpotlightAction> {
    let mut out = Vec::new();
    for control in ActionBus::controls_in(window, cx) {
        let (id, kind) = (control.id, control.kind);
        let Some(path) = id.path(cx) else { continue };
        let target = control.window.map_or(id.into(), |window| id.at(window));
        let (name, checked) = label_and_checked(target, path, cx);
        let keywords = match summary(kind, cx) {
            Some(summary) => format!("{kind} {path} {summary}"),
            None => format!("{kind} {path}"),
        };
        for action in control.capabilities.action_names() {
            let mut entry = guiraffe_overlays::SpotlightAction::new(
                ControlAction::command_id(path, action),
                format!("{name}: {}", title(action)),
            )
            .group("Controls")
            .keywords(keywords.clone());
            // A checkable control's toggle shows its state, like a toggle command.
            if action == guiraffe_core::protocol::names::TOGGLE {
                entry.checked = checked.map(Into::into);
            }
            out.push(entry);
        }
    }
    // Deterministic order: the registry is a hash map.
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

impl Commands {
    /// A command for one control action, titled from the control's label and the action,
    /// for binding a shortcut or a ribbon entry: `commands.register_handler(
    /// commands.control_command("settings/theme", "toggle", cx)?.keybinding(kb), cx)`.
    /// The control must be registered, for the label; the command dispatches wherever it is
    /// invoked.
    pub fn control_command(
        &self,
        path: &str,
        action: &str,
        cx: &App,
    ) -> Result<Command<Handler>, Error> {
        let id = ControlId::lookup(path, cx)
            .ok_or_else(|| rejected(path, ActionError::UnknownTarget))?;
        let control = ActionBus::describe(id, cx).map_err(|error| rejected(path, error))?;
        if !control
            .capabilities
            .action_names()
            .any(|name| name == action)
        {
            return Err(rejected(path, ActionError::Unsupported));
        }
        let command_id = CommandId::parse(&ControlAction::command_id(path, action))?;
        let handler = Handler::apply(
            path.to_owned(),
            Action {
                name: action.to_owned().into(),
                payload: Value::Null,
            },
        );
        Ok(Command::new(
            command_id,
            format!("{}: {}", label_and_checked(id, path, cx).0, title(action)),
            handler,
        )
        .category("Controls")
        .keywords(format!("{} {path}", control.kind)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_control_command_ids() {
        let parsed = ControlAction::parse("control.settings/appearance/theme.set_value");
        assert_eq!(
            parsed
                .as_ref()
                .map(|c| (c.path.as_ref(), c.action.name.as_ref())),
            Some(("settings/appearance/theme", "set_value"))
        );
        assert!(ControlAction::parse("file.save").is_none());
        assert!(ControlAction::parse("control.toggle").is_none());
        assert!(CommandId::parse("control.settings/theme.toggle").is_ok());
        assert_eq!(title("scroll_to"), "Scroll to");
    }
}
