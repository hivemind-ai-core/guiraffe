use super::*;

/// Emitted when a [`ButtonControl`] is activated. A latched button is a [`ToggleControl`]
/// with [`ToggleStyle::LATCHED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    Activated(Source),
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
        gpui_component::button::ButtonCustomVariant::new(cx)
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
        if let Some(icon) = self.icon {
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

identified!(ButtonControl);
