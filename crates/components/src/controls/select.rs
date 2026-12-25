use super::*;

/// Emitted when a [`SelectControl`] or [`TabsControl`] selection changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionEvent {
    Selected(usize, Source),
}

/// Emitted with the typed value when a [`SelectControl`] selection changes,
/// after the index-based [`SelectionEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedValue<T>(pub T, pub Source);

/// Bounds on a [`SelectControl`] value: a store enum or any comparable value.
pub trait SelectValue: Clone + PartialEq + 'static {}
impl<T: Clone + PartialEq + 'static> SelectValue for T {}

/// Builder for [`SelectControl`].
pub struct SelectBuilder<T: SelectValue = SharedString> {
    options: Vec<(T, SharedString)>,
    selected: Option<usize>,
    label: SharedString,
    disabled: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl<T: SelectValue> Default for SelectBuilder<T> {
    fn default() -> Self {
        Self {
            options: Vec::new(),
            selected: None,
            label: SharedString::default(),
            disabled: false,
            path: None,
            name: None,
        }
    }
}

impl SelectBuilder<SharedString> {
    /// Options whose values are their labels.
    pub fn options(mut self, options: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.options = options
            .into_iter()
            .map(|label| {
                let label = label.into();
                (label.clone(), label)
            })
            .collect();
        self
    }
}

impl<T: SelectValue> SelectBuilder<T> {
    /// Typed options as `(value, label)` pairs.
    pub fn values(
        mut self,
        options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    ) -> Self {
        self.options = options
            .into_iter()
            .map(|(value, label)| (value, label.into()))
            .collect();
        self
    }
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }
    /// Select the first option equal to `value`.
    pub fn selected_value(mut self, value: &T) -> Self {
        self.selected = self.options.iter().position(|(v, _)| v == value);
        self
    }
    /// Accessible name of the dropdown.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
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
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<SelectControl<T>> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<SelectControl<T>> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<SelectControl<T>> {
        build(
            "select",
            Capabilities::SELECT,
            self.path,
            self.name,
            window,
            cx,
            |identity, window, cx| {
                let (values, labels): (Vec<T>, Vec<SharedString>) =
                    self.options.into_iter().unzip();
                let selected = self.selected.filter(|&i| i < labels.len());
                let labels: Rc<[SharedString]> = labels.into();
                // The kit state needs a window; built without one, it is made at the
                // first render.
                let (state, subscription) = window
                    .map(|window| new_select(&identity.window, &labels, selected, window, cx))
                    .unzip();
                SelectControl {
                    identity,
                    state,
                    values: values.into(),
                    labels,
                    selected,
                    label: self.label,
                    disabled: self.disabled,
                    pending: false,
                    _subscription: subscription,
                }
            },
        )
    }
}

/// The kit state of a [`SelectControl`] living in `window`, routing a confirmed choice
/// as pointer input.
fn new_select<T: SelectValue>(
    handle: &WindowCell,
    labels: &Rc<[SharedString]>,
    selected: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SelectControl<T>>,
) -> (Entity<SelectState<Vec<SharedString>>>, Subscription) {
    let items = labels.to_vec();
    let state = cx.new(|cx| SelectState::new(items, selected.map(IndexPath::new), window, cx));
    let this: WeakEntity<SelectControl<T>> = cx.entity().downgrade();
    let handle = handle.clone();
    let subscription = App::subscribe(cx, &state, move |state, event, cx| {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let Some(control) = this.upgrade() else {
            return;
        };
        let (index, current) = {
            let control = control.read(cx);
            (
                control.labels.iter().position(|l| l == label),
                control.selected,
            )
        };
        let Some(index) = index else {
            return;
        };
        if Some(index) == current {
            return;
        }
        let routed = route_in(
            &handle,
            &this,
            action(names::SELECT, Value::Num(index as f64)),
            Source::Pointer,
            cx,
        );
        if routed.is_err() {
            in_window(&handle, cx, |window, cx| {
                state.update(cx, |s, cx| {
                    s.set_selected_index(current.map(IndexPath::new), window, cx)
                })
            });
        }
    });
    (state, subscription)
}

/// A dropdown select over typed values; `SelectControl` alone selects labels.
/// Actions: `select` (index). Outcome: the selected label.
pub struct SelectControl<T: SelectValue = SharedString> {
    identity: Identity,
    /// `None` until the first render for a control built without a window.
    state: Option<Entity<SelectState<Vec<SharedString>>>>,
    values: Rc<[T]>,
    labels: Rc<[SharedString]>,
    selected: Option<usize>,
    label: SharedString,
    disabled: bool,
    /// A host write the kit state has not seen yet.
    pending: bool,
    _subscription: Option<Subscription>,
}

impl SelectControl<SharedString> {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> SelectBuilder<SharedString> {
        SelectBuilder::default()
    }
}

impl<T: SelectValue> SelectControl<T> {
    /// A select over typed `(value, label)` options.
    pub fn typed(
        options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    ) -> SelectBuilder<T> {
        SelectBuilder::default().values(options)
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn selected_value(&self) -> Option<&T> {
        self.values.get(self.selected?)
    }
    /// The kit state that renders the dropdown and receives pointer input.
    /// The kit state; `None` before the first render of a control built without a
    /// window (`build_later`).
    pub fn state(&self) -> Option<&Entity<SelectState<Vec<SharedString>>>> {
        self.state.as_ref()
    }
    /// The kit state, made in `window` if the control was built without one.
    fn kit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SelectState<Vec<SharedString>>> {
        if let Some(state) = &self.state {
            return state.clone();
        }
        let (state, subscription) = new_select(
            &self.identity.window,
            &self.labels,
            self.selected,
            window,
            cx,
        );
        self.state = Some(state.clone());
        self._subscription = Some(subscription);
        state
    }
    /// Host write: changes the selection without emitting an event. Needs no
    /// window; the kit state follows at the next render.
    pub fn set_selected(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let index = index.filter(|&i| i < self.labels.len());
        if index != self.selected {
            self.selected = index;
            self.pending = true;
            cx.notify();
        }
    }
    /// Host write: selects the first option equal to `value`, or nothing if none
    /// matches. Returns whether one matched.
    pub fn set_selected_value(&mut self, value: &T, cx: &mut Context<Self>) -> bool {
        let index = self.values.iter().position(|v| v == value);
        self.set_selected(index, cx);
        index.is_some()
    }
    /// Host write: one-way.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
    /// Host write: the accessible name. One-way.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        let label = label.into();
        if label != self.label {
            self.label = label;
            cx.notify();
        }
    }
    fn sync_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.selected.map(IndexPath::new);
        let state = self.kit(window, cx);
        if state.read(cx).selected_index(cx) != wanted {
            state.update(cx, |state, cx| state.set_selected_index(wanted, window, cx));
        }
    }
}

impl<T: SelectValue> Identified for SelectControl<T> {
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

impl<T: SelectValue> SelectControl<T> {
    /// The bus handle, when built with a path.
    pub fn control_id(&self) -> Option<ControlId> {
        self.identity.id
    }
    /// The id of the rendered root element (the path when registered).
    pub fn element_id(&self) -> ElementId {
        self.identity.element()
    }
}

impl<T: SelectValue> EventEmitter<SelectionEvent> for SelectControl<T> {}
impl<T: SelectValue> EventEmitter<SelectedValue<T>> for SelectControl<T> {}

impl<T: SelectValue> Observe for SelectControl<T> {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: self
                .selected
                .and_then(|i| self.labels.get(i))
                .map(|l| Value::Str(l.clone())),
            selected: self.selected.map(|i| Rc::from([i])),
            label: (!self.label.is_empty()).then(|| self.label.as_ref().into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl<T: SelectValue> Drive for SelectControl<T> {
    type Action = usize;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<usize, ActionError> {
        if action.name != names::SELECT {
            return Err(ActionError::Unsupported);
        }
        index_payload(action, usize::MAX)
    }
    fn apply(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        enabled(self.disabled)?;
        let label = self
            .labels
            .get(index)
            .cloned()
            .ok_or(ActionError::Invalid("index out of range"))?;
        if self.selected != Some(index) {
            self.selected = Some(index);
            self.sync_state(window, cx);
            let source = self.identity.source(cx);
            cx.emit(SelectionEvent::Selected(index, source));
            if let Some(value) = self.values.get(index) {
                cx.emit(SelectedValue(value.clone(), source));
            }
        }
        Ok(Outcome(Value::Str(label)))
    }
}

impl<T: SelectValue> Render for SelectControl<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        if std::mem::take(&mut self.pending) {
            self.sync_state(window, cx);
        }
        let state = self.kit(window, cx);
        let mut select = Select::new(&state).disabled(self.disabled);
        if !self.label.is_empty() {
            select = select.accessibility_label(self.label.clone());
        }
        div().id(self.identity.element()).child(select)
    }
}
