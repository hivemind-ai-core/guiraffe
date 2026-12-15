//! Drivable control entities for the shared control protocol.
//!
//! The kit builders (`Button`, `Checkbox`, ...) stay the zero-cost default for an
//! unbound, unnamed control. These entities are opt-in: build one when a control
//! needs an inspect path or (from item 9) a store binding.
//!
//! ```ignore
//! let theme = ToggleControl::new(ToggleStyle::SWITCH).label("Dark mode").path("settings/dark").build(window, cx);
//! ```
//!
//! Every control has the same surface:
//! - `XControl::new()` plus builder props, then `.path(..)` to register it on the
//!   window's action bus at build time. Without a path nothing is registered.
//! - `build(window, cx) -> Entity<XControl>`, or `build_later(cx)` where no window is at
//!   hand: the path is reserved at once and registers in the window the control first
//!   renders in, following it if it renders in another. Until then the bus answers
//!   queries and actions for the path with `ActionError::NotMounted`. Text inputs, selects
//!   and number fields make their kit state at that first render.
//! - A typed event (`XEvent`) per user-visible change. Bindings subscribe to it for
//!   `control → store`.
//! - Host setters (`set_checked`, `set_value`, ...) for `store → control`. They never
//!   emit, so a host write never echoes as a user action.
//!
//! Pointer and keyboard handlers build the same erased [`Action`] a bus client sends.
//! A registered control dispatches it through [`ActionBus`], tagged `Source::Pointer`
//! or `Source::Keyboard`, so interceptors see physical input too. An unregistered
//! control applies it directly. Both paths run the same [`Drive::apply`].
//!
//! Payloads: `set_value` takes a `Bool`, `Num` or `Str` matching the control.
//! `select` and a menu's `activate` take a `Num` index. `increment` and
//! `decrement` take `Null`.
use guiraffe_gpui::component::IconName;
pub use guiraffe_gpui::component::button::ButtonVariant;
use guiraffe_gpui::component::{
    Disableable, IndexPath, Selectable, Sizable, Size as KitSize,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
};
use guiraffe_gpui::{
    AnyWindowHandle, App, AppContext, Context, ElementId, Entity, EventEmitter, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window,
    div,
};
use guiraffe_core::protocol::{
    Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
    Outcome, Source, names,
};
use guiraffe_core::widget_value::Value;
use std::rc::Rc;

/// Identity shared by every control: its bus handle and element id base.
#[derive(Clone, Debug)]
struct Identity {
    id: Option<ControlId>,
    base: SharedString,
    /// Source of a direct (unregistered) input while its `apply` runs.
    direct: Option<Source>,
    /// For a control built without a window ([`ActionBus::reserve`]): what it registers
    /// as, in the window it renders in.
    deferred: Option<(&'static str, Capabilities)>,
    /// The window a deferred control is registered in.
    mounted: Option<guiraffe_gpui::WindowId>,
    /// The window the control was built for or last rendered in, which a kit state
    /// subscription routes its input through ([`route_in`]).
    window: WindowCell,
}

/// The window a control lives in, shared with its kit state subscriptions.
type WindowCell = Rc<std::cell::Cell<Option<AnyWindowHandle>>>;

impl Identity {
    fn element(&self) -> ElementId {
        ElementId::Name(self.base.clone())
    }
    fn child(&self, ix: usize) -> ElementId {
        ElementId::NamedInteger(self.base.clone(), ix as u64)
    }
    /// The source of the edit being applied: the bus dispatch's, else the direct
    /// input's. A host calling `apply` itself is tagged `Host`.
    fn source(&self, cx: &App) -> Source {
        ActionBus::current_source(cx)
            .or(self.direct)
            .unwrap_or(Source::Host)
    }
}

/// Build a control, registering its path in `window`; or, without a window, reserving the
/// path for the window it first renders in ([`mount`]).
fn build<T: Observe + Drive + Render + Identified>(
    kind: &'static str,
    capabilities: Capabilities,
    path: Option<SharedString>,
    name: Option<SharedString>,
    mut window: Option<&mut Window>,
    cx: &mut App,
    make: impl FnOnce(Identity, Option<&mut Window>, &mut Context<T>) -> T,
) -> Entity<T> {
    let entity = cx.new(|cx| {
        // An explicit element id names the element even when a path registers the control,
        // so tests can find it by either.
        let base = name
            .or_else(|| path.clone())
            .unwrap_or_else(|| format!("{kind}-{}", cx.entity_id().as_u64()).into());
        make(
            Identity {
                id: None,
                base,
                direct: None,
                deferred: None,
                mounted: None,
                window: Rc::new(std::cell::Cell::new(
                    window.as_ref().map(|window| window.window_handle()),
                )),
            },
            window.as_deref_mut(),
            cx,
        )
    });
    if let Some(path) = path {
        match window {
            Some(window) => {
                let id = ActionBus::register(&path, &entity, kind, capabilities, window, cx);
                entity.update(cx, |control, _| control.identity_mut().id = Some(id));
            }
            None => {
                let id = ActionBus::reserve(&path, &entity, cx);
                entity.update(cx, |control, _| {
                    let identity = control.identity_mut();
                    identity.id = Some(id);
                    identity.deferred = Some((kind, capabilities));
                });
            }
        }
    }
    entity
}

/// Register a control built without a window in the window it renders in, at its first
/// render there. Once registered, a frame in the same window is one comparison.
fn mount<T: Observe + Drive + Identified>(control: &mut T, window: &Window, cx: &mut Context<T>) {
    let identity = control.identity_mut();
    let handle = window.window_handle();
    if identity.window.get() != Some(handle) {
        identity.window.set(Some(handle));
    }
    let Some((kind, capabilities)) = identity.deferred else {
        return;
    };
    let here = window.window_handle().window_id();
    if identity.mounted == Some(here) {
        return;
    }
    identity.mounted = Some(here);
    if let Some(id) = identity.id {
        ActionBus::mount(id, &cx.entity(), kind, capabilities, window, cx);
    }
}

/// Access to the shared identity, for the routing helpers.
trait Identified {
    fn identity_mut(&mut self) -> &mut Identity;
    fn identity(&self) -> &Identity;
}

/// Route a physical input exactly as a bus client would send it.
fn route<T: Observe + Drive + Identified>(
    this: &WeakEntity<T>,
    action: Action,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let entity = this.upgrade().ok_or(ActionError::UnknownTarget)?;
    match entity.read(cx).identity().id {
        Some(id) => ActionBus::dispatch(id, &action, source, window, cx),
        None => entity
            .update(cx, |control, cx| {
                let typed = control.decode_for(&action)?;
                control.identity_mut().direct = Some(source);
                let result = control.apply(typed, window, cx);
                control.identity_mut().direct = None;
                result
            })
            .map(Into::into),
    }
}

/// Route from a kit state subscription, which runs outside any window update, in the
/// window the control lives in.
fn route_in<T: Observe + Drive + Identified>(
    window: &WindowCell,
    this: &WeakEntity<T>,
    action: Action,
    source: Source,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let handle = window.get().ok_or(ActionError::NotMounted)?;
    handle
        .update(cx, |_, window, cx| route(this, action, source, window, cx))
        .unwrap_or(Err(ActionError::UnknownTarget))
}

/// Run `f` in the window the control lives in, if it lives in one.
fn in_window(window: &WindowCell, cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(handle) = window.get() {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

fn action(name: &'static str, payload: Value) -> Action {
    Action {
        name: name.into(),
        payload,
    }
}

fn bool_payload(action: &Action) -> Result<bool, ActionError> {
    match action.payload {
        Value::Bool(value) => Ok(value),
        _ => Err(ActionError::Invalid("set_value expects a bool")),
    }
}

fn num_payload(action: &Action) -> Result<f64, ActionError> {
    match action.payload {
        Value::Num(value) if value.is_finite() => Ok(value),
        _ => Err(ActionError::Invalid("expected a finite number")),
    }
}

fn index_payload(action: &Action, len: usize) -> Result<usize, ActionError> {
    let value = num_payload(action)?;
    if value < 0.0 || value.fract() != 0.0 || value >= len as f64 {
        return Err(ActionError::Invalid("index out of range"));
    }
    Ok(value as usize)
}

fn enabled(disabled: bool) -> Result<(), ActionError> {
    if disabled {
        Err(ActionError::Disabled)
    } else {
        Ok(())
    }
}

macro_rules! identified {
    ($($ty:ty),*) => {$(
        impl Identified for $ty {
            fn identity_mut(&mut self) -> &mut Identity {
                &mut self.identity
            }
            fn identity(&self) -> &Identity {
                &self.identity
            }
        }
        impl $ty {
            /// The bus handle, when built with a path.
            pub fn control_id(&self) -> Option<ControlId> {
                self.identity.id
            }
            /// The id of the rendered root element (the path when registered).
            pub fn element_id(&self) -> ElementId {
                self.identity.element()
            }
        }
    )*};
}

// --- Button -------------------------------------------------------------------

/// Emitted when a [`ButtonControl`] is activated. A latched button is a [`ToggleControl`]
/// with [`ToggleStyle::LATCHED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    Activated(Source),
}

/// The compact sizes a button control renders at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ControlSize {
    #[default]
    Medium,
    Small,
    XSmall,
}

impl ControlSize {
    fn kit(self) -> KitSize {
        match self {
            Self::Medium => KitSize::Medium,
            Self::Small => KitSize::Small,
            Self::XSmall => KitSize::XSmall,
        }
    }
}

/// Builder for [`ButtonControl`].
#[derive(Default)]
pub struct ButtonBuilder {
    label: SharedString,
    icon: Option<IconName>,
    tooltip: Option<SharedString>,
    size: ControlSize,
    variant: ButtonVariant,
    disabled: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl ButtonBuilder {
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    /// An icon, beside the label or alone (an icon button) when there is no label.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// A tooltip; it is also the accessible name of an icon-only button.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    pub fn small(mut self) -> Self {
        self.size = ControlSize::Small;
        self
    }
    pub fn xsmall(mut self) -> Self {
        self.size = ControlSize::XSmall;
        self
    }
    /// The kit's style variant: primary, danger, ghost and so on.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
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
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<ButtonControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<ButtonControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<ButtonControl> {
        build(
            "button",
            Capabilities::ACTIVATE,
            self.path,
            self.name,
            window,
            cx,
            |identity, _, _| ButtonControl {
                identity,
                label: self.label,
                icon: self.icon,
                tooltip: self.tooltip,
                size: self.size,
                variant: self.variant,
                disabled: self.disabled,
            },
        )
    }
}

/// A push button. Action: `activate`. A latched button is a [`ToggleControl`].
pub struct ButtonControl {
    identity: Identity,
    label: SharedString,
    icon: Option<IconName>,
    tooltip: Option<SharedString>,
    size: ControlSize,
    variant: ButtonVariant,
    disabled: bool,
}

/// Typed actions of a [`ButtonControl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    Activate,
}

impl ButtonControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> ButtonBuilder {
        ButtonBuilder::default()
    }
    /// Host write: one-way.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
    /// Host write: one-way.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        let label = label.into();
        if label != self.label {
            self.label = label;
            cx.notify();
        }
    }
    pub fn variant(&self) -> &ButtonVariant {
        &self.variant
    }
    /// Host write: the style variant. One-way.
    pub fn set_variant(&mut self, variant: ButtonVariant, cx: &mut Context<Self>) {
        if variant != self.variant {
            self.variant = variant;
            cx.notify();
        }
    }
    /// The accessible name: the label, else the tooltip.
    fn name(&self) -> Option<&SharedString> {
        Some(&self.label)
            .filter(|l| !l.is_empty())
            .or(self.tooltip.as_ref())
    }
}

impl EventEmitter<ButtonEvent> for ButtonControl {}

impl Observe for ButtonControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            label: self.name().map(|l| l.as_ref().into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for ButtonControl {
    type Action = ButtonAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<ButtonAction, ActionError> {
        if action.name == names::ACTIVATE {
            Ok(ButtonAction::Activate)
        } else {
            Err(ActionError::Unsupported)
        }
    }
    fn apply(
        &mut self,
        action: ButtonAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        enabled(self.disabled)?;
        let ButtonAction::Activate = action;
        cx.emit(ButtonEvent::Activated(self.identity.source(cx)));
        Ok(Outcome::EMPTY)
    }
}

/// Whether a selected button of `variant` takes the theme's selection colour: the neutral,
/// ghost and primary variants do; the semantic ones (a red Record) and custom colours keep
/// their own.
pub fn takes_selected_color(variant: ButtonVariant) -> bool {
    matches!(
        variant,
        ButtonVariant::Default
            | ButtonVariant::Ghost
            | ButtonVariant::Primary
            | ButtonVariant::Secondary
    )
}

/// The variant a selected (on) button paints: `variant` itself, or the theme's selection
/// colour ([`guiraffe_core::GuiraffeTheme::selected`]) as a custom variant when the app set
/// one and [`takes_selected_color`] holds. Latched buttons and toggle chips use it; a host
/// with a raw Kit `Button::selected(true)` can pass its variant through it too.
pub fn selected_variant(variant: ButtonVariant, cx: &App) -> ButtonVariant {
    let theme = guiraffe_core::GuiraffeTheme::global(cx);
    if !theme.has_selected() || !takes_selected_color(variant) {
        return variant;
    }
    let sel = theme.selected_colors(None);
    let fill = sel.fill.to_hsla();
    ButtonVariant::Custom(
        guiraffe_gpui::component::button::ButtonCustomVariant::new(cx)
            .color(fill)
            .foreground(sel.foreground.to_hsla())
            .hover(fill)
            .active(fill),
    )
}

impl Render for ButtonControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        let this = cx.entity().downgrade();
        let mut button = Button::new(self.identity.element())
            .with_variant(self.variant)
            .with_size(self.size.kit())
            .disabled(self.disabled);
        if !self.label.is_empty() {
            button = button.label(self.label.clone());
        }
        if let Some(icon) = self.icon.clone() {
            button = button.icon(icon);
        }
        if let Some(tooltip) = &self.tooltip {
            button = button.tooltip(tooltip.clone());
        }
        if let Some(name) = self.name() {
            button = button.accessibility_label(name.clone());
        }
        button.on_click(move |_, window, cx| {
            route(
                &this,
                action(names::ACTIVATE, Value::Null),
                Source::Pointer,
                window,
                cx,
            )
            .ok();
        })
    }
}

mod cycle;
pub use cycle::*;

mod toggle;
pub use toggle::*;

mod value;
pub use value::*;

mod xypad;
pub use xypad::*;
mod value_gesture;
pub use value_gesture::{
    CLICK_SLOP, FINE_SCALE, GesturePreset, PressIntent, RelativeDrag, ValuePress, arrow_fine,
    click_resets, is_fine, press_intent, value_press, wheel_fine, wheel_lines,
};

// --- Text input -----------------------------------------------------------------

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

// --- Select ---------------------------------------------------------------------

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

// --- Menu -----------------------------------------------------------------------

/// Emitted when a [`MenuControl`] item is activated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEvent {
    Activated(usize, Source),
}

/// Builder for [`MenuControl`].
#[derive(Default)]
pub struct MenuBuilder {
    items: Vec<(SharedString, bool)>,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl MenuBuilder {
    pub fn item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push((label.into(), false));
        self
    }
    pub fn disabled_item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push((label.into(), true));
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
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<MenuControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<MenuControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<MenuControl> {
        build(
            "menu",
            Capabilities::ACTIVATE,
            self.path,
            self.name,
            window,
            cx,
            |identity, _, _| MenuControl {
                identity,
                items: self.items.into(),
            },
        )
    }
}

/// A list of menu items. Actions: `activate` (index). Outcome: the item index.
pub struct MenuControl {
    identity: Identity,
    items: Rc<[(SharedString, bool)]>,
}

impl MenuControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> MenuBuilder {
        MenuBuilder::default()
    }
    /// The element id of item `index`.
    pub fn item_id(&self, index: usize) -> ElementId {
        self.identity.child(index)
    }
}

impl EventEmitter<MenuEvent> for MenuControl {}

impl Observe for MenuControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot::default()
    }
}

impl Drive for MenuControl {
    type Action = usize;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<usize, ActionError> {
        if action.name != names::ACTIVATE {
            return Err(ActionError::Unsupported);
        }
        index_payload(action, usize::MAX)
    }
    fn apply(
        &mut self,
        index: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let (_, disabled) = self
            .items
            .get(index)
            .ok_or(ActionError::Invalid("index out of range"))?;
        enabled(*disabled)?;
        cx.emit(MenuEvent::Activated(index, self.identity.source(cx)));
        Ok(Outcome(Value::Num(index as f64)))
    }
}

impl Render for MenuControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        let this = cx.entity().downgrade();
        let identity = &self.identity;
        div()
            .id(identity.element())
            .flex()
            .flex_col()
            .children(self.items.iter().enumerate().map(|(i, (label, disabled))| {
                let this = this.clone();
                Button::new(identity.child(i))
                    .ghost()
                    .label(label.clone())
                    .disabled(*disabled)
                    .on_click(move |_, window, cx| {
                        route(
                            &this,
                            action(names::ACTIVATE, Value::Num(i as f64)),
                            Source::Pointer,
                            window,
                            cx,
                        )
                        .ok();
                    })
            }))
    }
}

identified!(ButtonControl, TextInputControl, MenuControl);

#[cfg(test)]
mod tests {
    use super::*;

    fn act(name: &'static str, payload: Value) -> Action {
        action(name, payload)
    }

    #[test]
    fn payloads_decode_and_reject() {
        assert_eq!(
            decode_toggle(&act(names::SET_VALUE, Value::Bool(true))),
            Ok(ToggleAction::Set(true))
        );
        assert!(decode_toggle(&act(names::SET_VALUE, Value::Null)).is_err());
        assert_eq!(
            decode_toggle(&act(names::OPEN, Value::Null)),
            Err(ActionError::Unsupported)
        );
        assert_eq!(
            index_payload(&act(names::SELECT, Value::Num(2.0)), 3),
            Ok(2)
        );
        for bad in [3.0, -1.0, 0.5, f64::NAN] {
            assert!(index_payload(&act(names::SELECT, Value::Num(bad)), 3).is_err());
        }
        assert!(num_payload(&act(names::SET_VALUE, Value::Num(f64::INFINITY))).is_err());
    }
}
