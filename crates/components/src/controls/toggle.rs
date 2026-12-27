//! One on/off control: a checkbox, a switch, a compact chip or a latched button, by style.
//!
//! [`ToggleControl`] replaces the old `CheckboxControl`, `SwitchControl`,
//! `ToggleChipControl` and latched buttons (#228). What it looks like comes from a
//! [`ToggleStyle`]: plain data with `const` presets a host starts from and overrides.
//!
//! ```ignore
//! let dark = ToggleControl::new(ToggleStyle::SWITCH).label("Dark").build(window, cx);
//! let record = ToggleStyle { on_variant: Variant::Filled, on_color:Some(guiraffe_core::ColorName::Red), ..ToggleStyle::LATCHED };
//! let rec = ToggleControl::new(record).icon(IconName::Circle).tooltip("Record").build(window, cx);
//! ```
use super::*;

/// Emitted when a [`ToggleControl`] changes state through input or the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToggleEvent {
    Changed(bool, Source),
}

/// Typed actions of a [`ToggleControl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToggleAction {
    Toggle,
    Set(bool),
}

pub(super) fn decode_toggle(action: &Action) -> Result<ToggleAction, ActionError> {
    match action.name.as_ref() {
        names::TOGGLE => Ok(ToggleAction::Toggle),
        names::SET_VALUE => bool_payload(action).map(ToggleAction::Set),
        _ => Err(ActionError::Unsupported),
    }
}

/// The state `action` leads to from `current`.
pub fn toggle_next(current: bool, action: ToggleAction) -> bool {
    match action {
        ToggleAction::Toggle => !current,
        ToggleAction::Set(value) => value,
    }
}

/// Which kit widget a [`ToggleControl`] draws, and so its accessibility role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleLook {
    /// A checkbox (role checkbox).
    Checkbox,
    /// A switch (role switch).
    Switch,
    /// A button with a pressed state (role button, pressed).
    Button,
}

/// How a [`ToggleControl`] looks. Start from a preset and override any field:
/// `ToggleStyle { on_variant: Variant::Filled, on_color:Some(guiraffe_core::ColorName::Red), ..ToggleStyle::LATCHED }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleStyle {
    pub look: ToggleLook,
    /// The button variant while off. Button look only.
    pub off_variant: Variant,
    /// The button variant while on, painted in the theme's selection colour where
    /// no explicit colour is set. Button look only.
    pub on_variant: Variant,
    pub on_color: Option<guiraffe_core::ColorName>,
    /// The size; `None` is the kit default (medium).
    pub size: Option<ControlSize>,
    /// A compact button (tight padding). Its tooltip is its accessible name, so a
    /// one-letter label ("M") still reads as "Mute". Button look only.
    pub compact: bool,
}

impl ToggleStyle {
    /// A checkbox.
    pub const CHECKBOX: Self = Self {
        look: ToggleLook::Checkbox,
        off_variant: Variant::Default,
        on_variant: Variant::Default,
        on_color: None,
        size: None,
        compact: false,
    };
    /// A switch.
    pub const SWITCH: Self = Self {
        look: ToggleLook::Switch,
        ..Self::CHECKBOX
    };
    /// A compact extra-small chip, ghost while off, primary while on (mute, solo, arm).
    pub const CHIP: Self = Self {
        look: ToggleLook::Button,
        off_variant: Variant::Subtle,
        on_variant: Variant::Filled,
        on_color: None,
        size: Some(ControlSize::XSmall),
        compact: true,
    };
    /// A latched button (Record, Arm): default while off, `on_variant` while on.
    pub const LATCHED: Self = Self {
        look: ToggleLook::Button,
        off_variant: Variant::Default,
        on_variant: Variant::Default,
        on_color: None,
        size: None,
        compact: false,
    };

    /// The kind the control registers on the bus as.
    pub fn kind(&self) -> &'static str {
        match (self.look, self.compact) {
            (ToggleLook::Checkbox, _) => "checkbox",
            (ToggleLook::Switch, _) => "switch",
            (ToggleLook::Button, true) => "toggle_chip",
            (ToggleLook::Button, false) => "button",
        }
    }

    /// The button variant for state `on`, before the theme's selection colour.
    pub fn variant(&self, on: bool) -> Variant {
        if on {
            self.on_variant
        } else {
            self.off_variant
        }
    }

    /// The accessible name for `label` and `tooltip`: a checkbox or switch reads its label;
    /// a compact button its tooltip, else its label; a full button its label, else its
    /// tooltip (an icon button).
    pub fn accessible_name<'a>(
        &self,
        label: &'a SharedString,
        tooltip: Option<&'a SharedString>,
    ) -> Option<&'a SharedString> {
        match self.look {
            ToggleLook::Checkbox | ToggleLook::Switch => Some(label),
            ToggleLook::Button if self.compact => tooltip.or(Some(label)),
            ToggleLook::Button => Some(label).filter(|l| !l.is_empty()).or(tooltip),
        }
    }
}

impl Default for ToggleStyle {
    fn default() -> Self {
        Self::CHECKBOX
    }
}

/// Builder for [`ToggleControl`].
pub struct ToggleBuilder {
    style: ToggleStyle,
    label: SharedString,
    icon: Option<IconName>,
    tooltip: Option<SharedString>,
    checked: bool,
    disabled: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl ToggleBuilder {
    pub fn style(mut self, style: ToggleStyle) -> Self {
        self.style = style;
        self
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    /// An icon, beside the label or alone. Button look only.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// A tooltip; the accessible name of a compact or icon-only button.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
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
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<ToggleControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<ToggleControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<ToggleControl> {
        build(
            self.style.kind(),
            Capabilities::TOGGLE | Capabilities::SET_VALUE,
            self.path,
            self.name,
            window,
            cx,
            |identity, _, _| ToggleControl {
                identity,
                style: self.style,
                label: self.label,
                icon: self.icon,
                tooltip: self.tooltip,
                checked: self.checked,
                disabled: self.disabled,
            },
        )
    }
}

/// An on/off control drawn as a checkbox, a switch or a button with a pressed state, by
/// its [`ToggleStyle`]. Actions: `toggle`, `set_value` (bool). Outcome: the new state.
/// Emits [`ToggleEvent`].
pub struct ToggleControl {
    identity: Identity,
    style: ToggleStyle,
    label: SharedString,
    icon: Option<IconName>,
    tooltip: Option<SharedString>,
    checked: bool,
    disabled: bool,
}

impl ToggleControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(style: ToggleStyle) -> ToggleBuilder {
        ToggleBuilder {
            style,
            label: SharedString::default(),
            icon: None,
            tooltip: None,
            checked: false,
            disabled: false,
            path: None,
            name: None,
        }
    }
    pub fn checked(&self) -> bool {
        self.checked
    }
    /// Host write: changes state without emitting an event. Needs no window.
    pub fn set_checked(&mut self, checked: bool, cx: &mut Context<Self>) {
        if self.checked != checked {
            self.checked = checked;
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
    /// Host write: one-way.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        let label = label.into();
        if label != self.label {
            self.label = label;
            cx.notify();
        }
    }
    pub fn style(&self) -> &ToggleStyle {
        &self.style
    }
    /// Host write: the whole style. The bus kind stays the one registered at build.
    pub fn set_style(&mut self, style: ToggleStyle, cx: &mut Context<Self>) {
        if style != self.style {
            self.style = style;
            cx.notify();
        }
    }
    /// Host write: change some style fields, `c.update_style(|s| s.on_variant = v, cx)`.
    pub fn update_style(&mut self, f: impl FnOnce(&mut ToggleStyle), cx: &mut Context<Self>) {
        let mut style = self.style;
        f(&mut style);
        self.set_style(style, cx);
    }
    fn name(&self) -> Option<&SharedString> {
        self.style
            .accessible_name(&self.label, self.tooltip.as_ref())
    }
}

impl EventEmitter<ToggleEvent> for ToggleControl {}

impl Observe for ToggleControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            checked: Some(self.checked),
            label: self.name().map(|l| l.as_ref().into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for ToggleControl {
    type Action = ToggleAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<ToggleAction, ActionError> {
        decode_toggle(action)
    }
    fn apply(
        &mut self,
        action: ToggleAction,
        cx: &mut guiraffe_core::protocol::ActionContext<'_, Self>,
    ) -> Result<Outcome, ActionError> {
        let source = cx.source();
        enabled(self.disabled)?;
        let next = toggle_next(self.checked, action);
        if next != self.checked {
            self.checked = next;
            cx.emit(ToggleEvent::Changed(next, source));
            cx.notify();
        }
        Ok(Outcome(Value::Bool(next)))
    }
}

impl Render for ToggleControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        let this = cx.entity().downgrade();
        let press = this.clone();
        let set = move |requested: &bool, window: &mut Window, cx: &mut App| {
            route(
                &this,
                action(names::SET_VALUE, Value::Bool(*requested)),
                Source::Pointer,
                window,
                cx,
            )
            .ok();
        };
        let style = self.style;
        match style.look {
            ToggleLook::Checkbox => {
                let mut checkbox = Checkbox::new(self.identity.element())
                    .label(self.label.clone())
                    .checked(self.checked)
                    .disabled(self.disabled);
                if let Some(size) = style.size {
                    checkbox = checkbox.with_size(size.kit());
                }
                if let Some(tooltip) = &self.tooltip {
                    checkbox = checkbox.tooltip(tooltip.clone());
                }
                checkbox.on_click(set).into_any_element()
            }
            ToggleLook::Switch => {
                let mut switch = Switch::new(self.identity.element())
                    .label(self.label.clone())
                    .checked(self.checked)
                    .disabled(self.disabled);
                if let Some(size) = style.size {
                    switch = switch.with_size(size.kit());
                }
                if let Some(tooltip) = &self.tooltip {
                    switch = switch.tooltip(tooltip.clone());
                }
                switch.on_click(set).into_any_element()
            }
            ToggleLook::Button => {
                let variant = style.variant(self.checked);
                let mut button = Button::new(self.identity.element())
                    .variant(variant)
                    .with_size(style.size.unwrap_or_default().kit())
                    .selected(self.checked)
                    .disabled(self.disabled);
                if self.checked
                    && let Some(color) = style.on_color
                {
                    button = button.color(color);
                }
                if style.compact {
                    button = button.compact();
                }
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
                button
                    .on_click(move |_, window, cx| {
                        route(
                            &press,
                            action(names::TOGGLE, Value::Null),
                            Source::Pointer,
                            window,
                            cx,
                        )
                        .ok();
                    })
                    .into_any_element()
            }
        }
    }
}

identified!(ToggleControl);

#[cfg(test)]
mod tests {
    use super::*;

    fn act(name: &'static str, payload: Value) -> Action {
        action(name, payload)
    }

    #[test]
    fn toggle_actions_decode_and_apply() {
        assert_eq!(
            decode_toggle(&act(names::SET_VALUE, Value::Bool(true))),
            Ok(ToggleAction::Set(true))
        );
        assert_eq!(
            decode_toggle(&act(names::TOGGLE, Value::Null)),
            Ok(ToggleAction::Toggle)
        );
        assert!(decode_toggle(&act(names::SET_VALUE, Value::Null)).is_err());
        assert_eq!(
            decode_toggle(&act(names::OPEN, Value::Null)),
            Err(ActionError::Unsupported)
        );
        assert!(toggle_next(false, ToggleAction::Toggle));
        assert!(!toggle_next(true, ToggleAction::Toggle));
        assert!(toggle_next(true, ToggleAction::Set(true)));
        assert!(!toggle_next(true, ToggleAction::Set(false)));
    }

    #[test]
    fn presets_keep_the_old_controls_kinds_and_defaults() {
        assert_eq!(ToggleStyle::CHECKBOX.kind(), "checkbox");
        assert_eq!(ToggleStyle::SWITCH.kind(), "switch");
        assert_eq!(ToggleStyle::CHIP.kind(), "toggle_chip");
        assert_eq!(ToggleStyle::LATCHED.kind(), "button");
        assert_eq!(ToggleStyle::default(), ToggleStyle::CHECKBOX);
        // The chip: extra small, compact, ghost while off, primary while on.
        assert_eq!(ToggleStyle::CHIP.size, Some(ControlSize::XSmall));
        const { assert!(ToggleStyle::CHIP.compact) };
        assert_eq!(ToggleStyle::CHIP.variant(false), Variant::Subtle);
        assert_eq!(ToggleStyle::CHIP.variant(true), Variant::Filled);
        // A latched button is default while off; a host overrides the on variant.
        let record = ToggleStyle {
            on_variant: Variant::Filled,
            on_color: Some(guiraffe_core::ColorName::Red),
            ..ToggleStyle::LATCHED
        };
        assert_eq!(record.variant(false), Variant::Default);
        assert_eq!(record.variant(true), Variant::Filled);
        assert_eq!(record.kind(), "button");
    }

    #[test]
    fn accessible_name_follows_the_look() {
        let label = SharedString::from("M");
        let empty = SharedString::default();
        let tip = SharedString::from("Mute");
        let name = |style: ToggleStyle, label, tooltip| {
            style
                .accessible_name(label, tooltip)
                .map(|s: &SharedString| s.to_string())
        };
        assert_eq!(
            name(ToggleStyle::CHECKBOX, &label, Some(&tip)),
            Some("M".into())
        );
        assert_eq!(name(ToggleStyle::SWITCH, &empty, None), Some("".into()));
        assert_eq!(
            name(ToggleStyle::CHIP, &label, Some(&tip)),
            Some("Mute".into())
        );
        assert_eq!(name(ToggleStyle::CHIP, &label, None), Some("M".into()));
        assert_eq!(
            name(ToggleStyle::LATCHED, &label, Some(&tip)),
            Some("M".into())
        );
        assert_eq!(
            name(ToggleStyle::LATCHED, &empty, Some(&tip)),
            Some("Mute".into())
        );
        assert_eq!(name(ToggleStyle::LATCHED, &empty, None), None);
    }
}
