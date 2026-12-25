use super::*;

/// Emitted when a [`TextInputControl`] value changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputEvent {
    Changed(SharedString, Source),
}

/// Typed actions of a text input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputAction {
    Set(SharedString),
    Focus,
}

/// Builder for [`TextInputControl`].
#[derive(Default)]
pub struct TextInputBuilder {
    value: SharedString,
    placeholder: SharedString,
    disabled: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl TextInputBuilder {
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
    /// Register on the window's action bus under this inspect path.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }
    /// Element id. Without it, the path (if any) names the element; with both, this wins.
    pub fn element_id(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Build the control, registering its path (if any) in `window`.
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<TextInputControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<TextInputControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<TextInputControl> {
        build(
            "text_input",
            Capabilities::SET_VALUE | Capabilities::FOCUS,
            self.path,
            self.name,
            window,
            cx,
            |identity, window, cx| {
                // The kit state needs a window; built without one, it is made at the
                // first render.
                let kit = window.map(|window| {
                    new_input(&identity.window, &self.value, &self.placeholder, window, cx)
                });
                let (input, subscription) = kit.unzip();
                TextInputControl {
                    identity,
                    input,
                    value: self.value,
                    placeholder: self.placeholder,
                    value_pending: false,
                    placeholder_pending: false,
                    disabled: self.disabled,
                    _subscription: subscription,
                }
            },
        )
    }
}

/// The kit state of a [`TextInputControl`] living in `window`, routing typing as
/// keyboard input.
fn new_input(
    handle: &WindowCell,
    value: &SharedString,
    placeholder: &SharedString,
    window: &mut Window,
    cx: &mut Context<TextInputControl>,
) -> (Entity<InputState>, Subscription) {
    let placeholder = placeholder.clone();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let value = value.clone();
    input.update(cx, |state, cx| state.set_value(value, window, cx));
    let this: WeakEntity<TextInputControl> = cx.entity().downgrade();
    let handle = handle.clone();
    let subscription = App::subscribe(cx, &input, move |input, event, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(control) = this.upgrade() else {
            return;
        };
        let typed = input.read(cx).value();
        let current = control.read(cx).value.clone();
        if typed == current {
            return;
        }
        let routed = route_in(
            &handle,
            &this,
            action(names::SET_VALUE, Value::Str(typed)),
            Source::Keyboard,
            cx,
        );
        if routed.is_err() {
            in_window(&handle, cx, |window, cx| {
                input.update(cx, |s, cx| s.set_value(current, window, cx))
            });
        }
    });
    (input, subscription)
}

/// A single-line text input. Actions: `set_value` (str), `focus`.
/// Outcome: the new text.
pub struct TextInputControl {
    identity: Identity,
    /// `None` until the first render for a control built without a window.
    input: Option<Entity<InputState>>,
    value: SharedString,
    placeholder: SharedString,
    /// Host writes the kit state has not seen yet.
    value_pending: bool,
    placeholder_pending: bool,
    disabled: bool,
    _subscription: Option<Subscription>,
}

impl TextInputControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> TextInputBuilder {
        TextInputBuilder::default()
    }
    pub fn value(&self) -> &SharedString {
        &self.value
    }
    /// The kit state that renders the input and receives typing; `None` before the first
    /// render of a control built without a window (`build_later`).
    pub fn input(&self) -> Option<&Entity<InputState>> {
        self.input.as_ref()
    }
    /// The kit state, made in `window` if the control was built without one.
    fn kit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let (input, subscription) = new_input(
            &self.identity.window,
            &self.value,
            &self.placeholder,
            window,
            cx,
        );
        self.input = Some(input.clone());
        self._subscription = Some(subscription);
        self.placeholder_pending = false;
        input
    }
    /// Host write: changes the text without emitting an event. Needs no window;
    /// the kit state follows at the next render.
    pub fn set_value(&mut self, value: impl Into<SharedString>, cx: &mut Context<Self>) {
        let value = value.into();
        if value != self.value {
            self.value = value;
            self.value_pending = true;
            cx.notify();
        }
    }
    /// Host write: one-way.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
    /// Host write: the placeholder, which is the input's visible label. One-way.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if placeholder != self.placeholder {
            self.placeholder = placeholder;
            self.placeholder_pending = true;
            cx.notify();
        }
    }
    fn sync_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.value_pending = false;
        let input = self.kit(window, cx);
        if input.read(cx).value() != self.value {
            let value = self.value.clone();
            input.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if std::mem::take(&mut self.placeholder_pending) {
            let placeholder = self.placeholder.clone();
            input.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
    }
}

impl EventEmitter<TextInputEvent> for TextInputControl {}

impl Observe for TextInputControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::Str(self.value.clone())),
            label: (!self.placeholder.is_empty()).then(|| self.placeholder.as_ref().into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for TextInputControl {
    type Action = TextInputAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<TextInputAction, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => match &action.payload {
                Value::Str(text) => Ok(TextInputAction::Set(text.clone())),
                _ => Err(ActionError::Invalid("set_value expects a string")),
            },
            names::FOCUS => Ok(TextInputAction::Focus),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: TextInputAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        enabled(self.disabled)?;
        match action {
            TextInputAction::Set(text) => {
                if text != self.value {
                    self.value = text.clone();
                    self.sync_input(window, cx);
                    cx.emit(TextInputEvent::Changed(text, self.identity.source(cx)));
                }
                Ok(Outcome(Value::Str(self.value.clone())))
            }
            TextInputAction::Focus => {
                self.kit(window, cx)
                    .update(cx, |state, cx| state.focus(window, cx));
                Ok(Outcome::EMPTY)
            }
        }
    }
}

impl Render for TextInputControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        if self.value_pending || self.placeholder_pending {
            self.sync_input(window, cx);
        }
        let input = self.kit(window, cx);
        div()
            .id(self.identity.element())
            .w_full()
            .child(Input::new(&input).disabled(self.disabled))
    }
}

identified!(TextInputControl);
