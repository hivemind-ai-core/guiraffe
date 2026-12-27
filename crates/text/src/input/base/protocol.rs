//! Optional control registration on the single-line editor itself.
use super::{InputBaseState, InputEvent};
use crate::input::{InputMode, InputState, kind::InputExtras};
use gpui::{App, Context, ElementId, Entity, SharedString, Window};
use guiraffe_core::{
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Outcome, Source,
        control::{self, Identified, Identity},
        names,
    },
    widget_value::Value,
};

#[derive(Default)]
#[doc(hidden)]
pub struct SingleLineExtras {
    identity: Identity,
    built: bool,
    edit_queued: bool,
    committed: Option<SharedString>,
    pending: Option<SharedString>,
}

impl InputExtras for SingleLineExtras {}

impl Identified for InputState {
    fn identity(&self) -> &Identity {
        &self.extras.identity
    }
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.extras.identity
    }
}

/// Configuration for a single-line input that can be built before its window exists.
#[derive(Default)]
pub struct InputBuilder {
    value: SharedString,
    placeholder: SharedString,
    disabled: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl InputBuilder {
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = value.into();
        self
    }
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Register this field on the window's action bus.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }
    pub fn element_id(mut self, id: impl Into<SharedString>) -> Self {
        self.name = Some(id.into());
        self
    }
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<InputState> {
        self.build_with(Some(window), cx)
    }
    /// Reserve the path immediately and mount it on first render in each window.
    pub fn build_later(self, cx: &mut App) -> Entity<InputState> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<InputState> {
        let registered = self.path.is_some();
        control::build(
            "text_input",
            Capabilities::SET_VALUE | Capabilities::FOCUS,
            self.path,
            self.name,
            window,
            cx,
            move |identity, window, cx| {
                let mut state = InputState::new_in_mode(window, cx)
                    .placeholder(self.placeholder)
                    .default_value(self.value)
                    .disabled(self.disabled);
                state.extras.built = true;
                state.extras.identity = identity;
                if registered {
                    state.extras.committed = Some(state.value());
                }
                state
            },
        )
    }
}

impl InputBaseState<InputMode> {
    pub fn builder() -> InputBuilder {
        InputBuilder::default()
    }

    pub fn control_id(&self) -> Option<ControlId> {
        self.identity().id
    }

    pub fn element_id(&self) -> Option<ElementId> {
        self.extras.built.then(|| self.identity().element())
    }

    pub fn set_bound_placeholder(
        &mut self,
        value: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        if self.placeholder != value {
            self.placeholder = value;
            cx.notify();
        }
    }

    /// Queue a one-way store write when the binding has no window.
    pub fn set_bound_value(&mut self, value: SharedString, cx: &mut Context<Self>) {
        if self.extras.pending.as_ref() != Some(&value) {
            self.extras.pending = Some(value);
            cx.notify();
        }
    }

    pub(crate) fn mount_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.extras.built {
            control::mount(self, window, cx);
        }
        if let Some(value) = self.extras.pending.take()
            && value != self.value()
        {
            self.set_value(value, window, cx);
        }
    }

    pub(crate) fn note_host_write(&mut self) {
        self.extras.pending = None;
        self.extras.edit_queued = false;
        if self.control_id().is_some() {
            self.extras.committed = Some(self.value());
        }
    }

    pub(crate) fn route_change(&mut self, cx: &mut Context<Self>) {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Keyboard);
        if !self.extras.built {
            cx.emit(InputEvent::Changed(source));
            return;
        }
        // A single app update can insert several characters. Read the completed
        // edit after releasing the editor lease, just as a subscriber would.
        if std::mem::replace(&mut self.extras.edit_queued, true) {
            return;
        }
        let weak = cx.weak_entity();
        App::defer(cx, move |cx| {
            let Ok(Some((handle, previous, text))) = weak.update(cx, |state, cx| {
                if !std::mem::take(&mut state.extras.edit_queued) {
                    return None;
                }
                let Some(previous) = state.extras.committed.clone() else {
                    cx.emit(InputEvent::Changed(source));
                    return None;
                };
                let text = state.value();
                (text != previous).then(|| (state.identity().window.clone(), previous, text))
            }) else {
                return;
            };
            let action = control::action(names::SET_VALUE, Value::Str(text));
            if control::route_in(&handle, &weak, action, source, cx).is_err() {
                control::in_window(&handle, cx, |window, cx| {
                    let _ = weak.update(cx, |state, cx| state.set_value(previous, window, cx));
                });
            }
        });
    }
}

/// Actions supported by a registered single-line input.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InputAction {
    Set(SharedString),
    Focus,
}

impl Observe for InputState {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::Str(
                self.extras.pending.clone().unwrap_or_else(|| self.value()),
            )),
            label: (!self.placeholder.is_empty()).then(|| self.placeholder.as_ref().into()),
            disabled: Some(self.disabled),
            ..Default::default()
        }
    }
}

impl Drive for InputState {
    type Action = InputAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<InputAction, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => match &action.payload {
                Value::Str(value) => Ok(InputAction::Set(value.clone())),
                _ => Err(ActionError::Invalid("set_value expects a string")),
            },
            names::FOCUS => Ok(InputAction::Focus),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: InputAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<Outcome, ActionError> {
        let source = cx.source();
        control::enabled(self.disabled)?;
        match action {
            InputAction::Focus => {
                let (window, cx) = cx.require_window()?;
                self.focus(window, cx);
                Ok(Outcome::EMPTY)
            }
            InputAction::Set(text) => {
                let current = self.value();
                let previous = self
                    .extras
                    .committed
                    .clone()
                    .unwrap_or_else(|| current.clone());
                if current != text {
                    let (window, cx) = cx.require_window()?;
                    self.set_value(text, window, cx);
                }
                let value = self.value();
                if self.control_id().is_some() {
                    self.extras.committed = Some(value.clone());
                }
                if previous != value {
                    cx.emit(InputEvent::Changed(source));
                }
                Ok(Outcome(Value::Str(value)))
            }
        }
    }
}
