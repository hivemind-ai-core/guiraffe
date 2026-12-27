use super::{
    Caret, SelectGroup, SelectOption, SelectProps, SelectValue,
    list::{Empty, OptionList},
    options::Options,
};
use crate::drawn_size::{DrawnSize, FieldSized as _};
use crate::icon::Icon;
use crate::input::{clear_button, input_style};
use crate::list::{List, ListState};
use crate::popover::dropdown_popup;
use crate::styled::ThemeStyled as _;
use guiraffe_core::A11yDisabledExt as _;
use guiraffe_core::ActiveTheme as _;
use guiraffe_core::props::{Disableable as _, Sizable as _};
use guiraffe_core::protocol::control::{
    Identified, Identity, action, build, enabled, index_payload, mount, route,
};
use guiraffe_core::root::POPUP_PRIORITY;
use guiraffe_core::{
    props::DROPDOWN_LIST_PADDING,
    protocol::{
        Action, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot, Drive,
        Observe, Outcome, Source, names,
    },
    widget_value::Value,
};
use guiraffe_gpui::{
    AccessibleAction, AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, ClickEvent,
    Context, Edges, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyBinding, Length, ParentElement as _, Pixels, Render,
    Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled as _,
    Subscription, WeakEntity, Window, deferred, div, prelude::FluentBuilder as _,
};
use guiraffe_gpui::{ElementExt as _, StyledExt as _, TestSupportExt as _, h_flex, v_flex};
use guiraffe_text::actions::{Cancel, Confirm, SelectDown, SelectUp};
use guiraffe_text::{DeferredPopover, GlobalState, OverlayNode};
use std::rc::Rc;

const CONTEXT: &str = "GrSelect";

pub(crate) fn init(cx: &mut App) {
    let context = Some(CONTEXT);
    let secondary = if cx.platform_info().is_mac() {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new(
            "space",
            Confirm { secondary: false },
            Some("GrSelect && !GrInput"),
            os,
        ),
        KeyBinding::new("up", SelectUp, context, os),
        KeyBinding::new("down", SelectDown, context, os),
        KeyBinding::new("enter", Confirm { secondary: false }, context, os),
        KeyBinding::new(secondary, Confirm { secondary: true }, context, os),
        KeyBinding::new("escape", Cancel, context, os),
    ]);
}

/// What a [`SelectState`] reports. Host writes report nothing.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SelectEvent<T = SharedString> {
    /// The user, or a bus client, picked another option; `None` when they cleared it.
    Changed(Option<T>, Source),
    /// The menu opened or closed.
    OpenChanged(bool),
}

enum Selection<T> {
    Index(usize),
    Value(T),
}

/// Builds a [`SelectState`].
pub struct SelectBuilder<T: SelectValue = SharedString> {
    options: Options<T>,
    selected: Option<Selection<T>>,
    label: SharedString,
    disabled: bool,
    searchable: bool,
    props: SelectProps,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl<T: SelectValue> Default for SelectBuilder<T> {
    fn default() -> Self {
        Self {
            options: Options::default(),
            selected: None,
            label: SharedString::default(),
            disabled: false,
            searchable: false,
            props: SelectProps::default(),
            path: None,
            name: None,
        }
    }
}

impl<T: SelectValue> SelectBuilder<T> {
    /// The choices: labels, `(value, label)` pairs or [`SelectOption`]s.
    pub fn options(
        mut self,
        options: impl IntoIterator<Item = impl Into<SelectOption<T>>>,
    ) -> Self {
        self.options = Options::flat(options.into_iter().map(Into::into).collect());
        self
    }
    /// The choices under titles. Indices count through every group.
    pub fn groups(mut self, groups: impl IntoIterator<Item = SelectGroup<T>>) -> Self {
        self.options = Options::grouped(groups);
        self
    }
    /// Start with the option at `index` selected.
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(Selection::Index(index));
        self
    }
    /// Start with the first option equal to `value` selected.
    pub fn selected_value(mut self, value: impl Into<T>) -> Self {
        self.selected = Some(Selection::Value(value.into()));
        self
    }
    /// Accessible name of the select.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Put a search field at the top of the menu.
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }
    /// How the state draws when placed without a [`Select`](super::Select), which brings
    /// its own props.
    pub fn props(mut self, props: SelectProps) -> Self {
        self.props = props;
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
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<SelectState<T>> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<SelectState<T>> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<SelectState<T>> {
        build(
            "select",
            Capabilities::SELECT,
            self.path,
            self.name,
            window,
            cx,
            |identity, _, cx| {
                let selected = match self.selected {
                    Some(Selection::Index(index)) => {
                        self.options.get(index).is_some().then_some(index)
                    }
                    Some(Selection::Value(value)) => self.options.position(&value),
                    None => None,
                };
                SelectState {
                    identity,
                    options: Rc::new(self.options),
                    selected,
                    label: self.label,
                    disabled: self.disabled,
                    searchable: self.searchable,
                    id: None,
                    size: self.props.size.map(DrawnSize::Theme),
                    props: self.props,
                    style: StyleRefinement::default(),
                    empty: None,
                    fill: false,
                    focus_handle: cx.focus_handle(),
                    bounds: Bounds::default(),
                    menu: None,
                    stale: false,
                    open: None,
                }
            },
        )
    }
}

/// The menu's list, made when it first opens.
struct Menu<T: SelectValue> {
    list: Entity<ListState<OptionList<T>>>,
    /// The window the list and its focus listeners belong to.
    window: AnyWindowHandle,
    _blur: [Subscription; 3],
}

/// Held while the menu is open, so a select dropped without closing takes its
/// registrations with it.
struct Open {
    _popover: DeferredPopover,
    /// The menu's place in the window's overlay stack, so a press on it is inside the
    /// popover it was opened from.
    overlay: OverlayNode,
}

/// A dropdown select: its options, its selection and its menu. See the
/// [module](super) docs.
///
/// Bus actions: `select` with an option's index, or with null to clear a cleanable
/// select. Outcome: the selected label.
pub struct SelectState<T: SelectValue = SharedString> {
    identity: Identity,
    options: Rc<Options<T>>,
    selected: Option<usize>,
    label: SharedString,
    disabled: bool,
    searchable: bool,
    // Written by the `Select` element that draws this.
    pub(super) id: Option<ElementId>,
    pub(super) size: Option<DrawnSize>,
    pub(super) props: SelectProps,
    pub(super) style: StyleRefinement,
    pub(super) empty: Option<Empty>,
    /// Fill the parent, as the `Select` element does. A state placed on its own hugs its
    /// content.
    pub(super) fill: bool,
    focus_handle: FocusHandle,
    bounds: Bounds<Pixels>,
    menu: Option<Menu<T>>,
    /// The options or the selection changed since the menu's list last took them.
    stale: bool,
    open: Option<Open>,
}

impl<T: SelectValue> SelectState<T> {
    pub fn builder() -> SelectBuilder<T> {
        SelectBuilder::default()
    }
    /// The selected option's index.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn selected_value(&self) -> Option<&T> {
        Some(&self.selected_option()?.value)
    }
    pub fn selected_label(&self) -> Option<&SharedString> {
        Some(&self.selected_option()?.label)
    }
    fn selected_option(&self) -> Option<&SelectOption<T>> {
        self.options.get(self.selected?)
    }
    /// Whether the menu is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
    /// Whether the state or the element drawing it is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled || self.props.disabled
    }
    /// The bus handle, when built with a path.
    pub fn control_id(&self) -> Option<ControlId> {
        self.identity.id
    }
    /// The id of the rendered root element (the path when registered).
    pub fn element_id(&self) -> ElementId {
        self.id.clone().unwrap_or_else(|| self.identity.element())
    }

    /// Host write: changes the selection without emitting an event.
    pub fn set_selected(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let index = index.filter(|&index| self.options.get(index).is_some());
        if index != self.selected {
            self.selected = index;
            self.stale = true;
            cx.notify();
        }
    }
    /// Host write: selects the first option equal to `value`, or nothing if none
    /// matches. Returns whether one matched.
    pub fn set_selected_value(&mut self, value: &T, cx: &mut Context<Self>) -> bool {
        let index = self.options.position(value);
        self.set_selected(index, cx);
        index.is_some()
    }
    /// Host write: replaces the choices. The selected value stays selected at its new
    /// index; one the new choices don't have is dropped.
    pub fn set_options(
        &mut self,
        options: impl IntoIterator<Item = impl Into<SelectOption<T>>>,
        cx: &mut Context<Self>,
    ) {
        self.replace(
            Options::flat(options.into_iter().map(Into::into).collect()),
            cx,
        );
    }
    /// Host write: [`Self::set_options`], under titles.
    pub fn set_groups(
        &mut self,
        groups: impl IntoIterator<Item = SelectGroup<T>>,
        cx: &mut Context<Self>,
    ) {
        self.replace(Options::grouped(groups), cx);
    }
    fn replace(&mut self, options: Options<T>, cx: &mut Context<Self>) {
        self.selected = self
            .selected_value()
            .and_then(|value| options.position(value));
        self.options = Rc::new(options);
        self.stale = true;
        cx.notify();
    }
    /// Host write.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
    /// Host write: the accessible name.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        let label = label.into();
        if label != self.label {
            self.label = label;
            cx.notify();
        }
    }
    /// Host write.
    pub fn set_searchable(&mut self, searchable: bool, cx: &mut Context<Self>) {
        if searchable != self.searchable {
            self.searchable = searchable;
            cx.notify();
        }
    }

    /// Focus the trigger.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// Open the menu and focus its list, or close it and drop the search. A disabled
    /// select does not open.
    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open == self.is_open() || (open && self.is_disabled()) {
            return;
        }
        if open {
            let list = self.list(window, cx);
            list.update(cx, |list, cx| {
                // Which decides what the list focuses below.
                list.set_searchable(self.searchable, cx);
                list.delegate_mut().sync(&self.options, self.selected);
                let selected = list.delegate().selected_path();
                list._set_selected_index(selected, window, cx);
                cx.notify();
            });
            self.stale = false;
            let list_focus = list.focus_handle(cx);
            self.open = Some(Open {
                _popover: GlobalState::register_deferred_popover(cx),
                // Before the list takes focus: its parent is the overlay focus is in now.
                overlay: OverlayNode::open(&list_focus, None, window, cx),
            });
            list_focus.focus(window, cx);
        } else {
            self.open = None;
            if let Some(menu) = &self.menu {
                menu.list.update(cx, |list, cx| {
                    if !list.query_input.read(cx).value().is_empty() {
                        list.set_query("", window, cx);
                    }
                });
            }
        }
        cx.emit(SelectEvent::OpenChanged(open));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn has_menu(&self) -> bool {
        self.menu.is_some()
    }

    /// The menu's list, made for `window` unless it has one there.
    fn list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ListState<OptionList<T>>> {
        let here = window.window_handle();
        if let Some(menu) = &self.menu
            && menu.window == here
        {
            return menu.list.clone();
        }
        let rows = OptionList::new(cx.weak_entity(), self.options.clone(), self.selected);
        let list = cx.new(|cx| {
            ListState::new(rows, window, cx)
                .reset_on_cancel(false)
                .hover_moves_cursor(true)
        });
        let (rows_focus, query_focus) = {
            let list = list.read(cx);
            (list.focus_handle.clone(), list.query_input.focus_handle(cx))
        };
        self.menu = Some(Menu {
            list: list.clone(),
            window: here,
            _blur: [
                cx.on_blur(&rows_focus, window, Self::on_blur),
                cx.on_blur(&query_focus, window, Self::on_blur),
                cx.on_blur(&self.focus_handle, window, Self::on_blur),
            ],
        });
        list
    }

    fn on_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.focus_handle.is_focused(window)
            || self
                .menu
                .as_ref()
                .is_some_and(|menu| menu.list.read(cx).is_focused(window, cx));
        if !inside {
            self.set_open(false, window, cx);
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() {
            cx.stop_propagation();
            self.set_open(false, window, cx);
            self.focus(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn on_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.set_open(true, window, cx);
    }

    /// Open the menu, or give an open one the focus.
    fn enter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.menu {
            Some(menu) if self.is_open() => menu.list.focus_handle(cx).focus(window, cx),
            _ => self.set_open(true, window, cx),
        }
    }

    /// The arrows open the menu. In an open one the list moves its highlight.
    fn on_arrow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_menu(window, cx);
        cx.propagate();
    }

    /// Enter and space open the menu. In an open one the list confirms its highlight.
    fn on_confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_disabled() {
            cx.propagate();
        } else {
            self.enter_menu(window, cx);
        }
    }

    fn clear(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            pick(&this, None, Source::Pointer, window, cx);
        });
    }

    fn drawn_size(&self) -> DrawnSize {
        self.size.unwrap_or_else(DrawnSize::inherited)
    }

    fn placeholder(&self) -> SharedString {
        self.props
            .placeholder
            .clone()
            .unwrap_or_else(|| "Please select".into())
    }

    /// The selected label as shown and read out, with its prefix.
    pub(super) fn accessible_value(&self) -> SharedString {
        match (self.selected_label(), &self.props.title_prefix) {
            (Some(label), Some(prefix)) => format!("{prefix}{label}").into(),
            (Some(label), None) => label.clone(),
            (None, _) => self.placeholder(),
        }
    }

    fn title(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let muted = self.selected.is_none() || self.is_disabled();
        let title = self
            .selected_option()
            .and_then(|option| option.title.clone())
            .map(|title| title(window, cx))
            .unwrap_or_else(|| self.accessible_value().into_any_element());
        div()
            .when(muted, |this| this.text_color(cx.theme().muted_foreground))
            .child(title)
            .into_any_element()
    }

    fn trigger(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<T> {
        let props = &self.props;
        let size = self.drawn_size();
        let disabled = self.is_disabled();
        let open = self.is_open();
        let outlined =
            props.appearance && (open || (!disabled && self.focus_handle.is_focused(window)));
        let (bg, fg) = input_style(disabled, cx);
        let trailing = if props.cleanable && self.selected.is_some() {
            let clear = clear_button(cx);
            if disabled {
                clear.disabled(true).into_any_element()
            } else {
                clear.on_click(cx.listener(Self::clear)).into_any_element()
            }
        } else if let Some(icon) = props.icon.clone() {
            Icon::xsmall(icon)
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        } else {
            Caret::new(size.compact())
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        };
        div()
            .id("input")
            .test_support()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .border_1()
            .border_color(guiraffe_gpui::transparent_black())
            .when(props.appearance, |this| {
                this.bg(bg)
                    .text_color(fg)
                    .when(disabled, |this| this.opacity(0.5))
                    .border_color(cx.theme().input)
                    .rounded(cx.theme().radius)
            })
            .field(size, cx)
            .refine_style(&self.style)
            .when(outlined, |this| {
                this.border_1().border_color(cx.theme().ring)
            })
            .when(outlined && props.focus_ring, |this| {
                this.focus_ring_style(window, cx)
            })
            .when(!(open || disabled), |this| {
                this.on_click(cx.listener(Self::on_click))
            })
            .child(
                h_flex()
                    .id("inner")
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id("title")
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .truncate()
                            .child(self.title(window, cx)),
                    )
                    .child(trailing),
            )
    }

    fn popup(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<T>> {
        let list = &self.menu.as_ref()?.list;
        let overlay = &self.open.as_ref()?.overlay;
        let props = &self.props;
        let width = match props.menu_width {
            Length::Auto => self.bounds.size.width.into(),
            Length::Definite(width) => width,
        };
        let surface = v_flex()
            .occlude()
            .w(width)
            .popover_style(cx)
            .child(
                overlay.surface(
                    List::new(list)
                        .when_some(props.search_placeholder.clone(), |list, placeholder| {
                            list.search_placeholder(placeholder)
                        })
                        .with_size(self.drawn_size().menu())
                        .max_h(props.menu_max_h)
                        .when_some(props.scroll_bounce, |list, on| list.scroll_bounce(on))
                        .paddings(Edges::all(DROPDOWN_LIST_PADDING)),
                ),
            )
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.dismiss(window, cx)));
        Some(
            deferred(dropdown_popup(
                ("select-popup", cx.entity_id()),
                self.bounds,
                surface,
                cx,
            ))
            .with_priority(POPUP_PRIORITY),
        )
    }

    /// Give the menu's list what changed since the last frame.
    fn sync_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale = std::mem::take(&mut self.stale);
        let size = self.drawn_size();
        let Some(menu) = &self.menu else {
            return;
        };
        menu.list.update(cx, |list, cx| {
            list.set_searchable(self.searchable, cx);
            let rows = list.delegate_mut();
            rows.size = size;
            rows.empty = self.empty.clone();
            if stale {
                let highlighted = rows.sync(&self.options, self.selected);
                list.set_selected_index(highlighted, window, cx);
                cx.notify();
            }
        });
    }
}

/// Pick an option, or none, as `source`: through the bus for a registered select, so its
/// interceptors can refuse it, which leaves the selection as it was.
pub(super) fn pick<T: SelectValue>(
    select: &WeakEntity<SelectState<T>>,
    index: Option<usize>,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let changed = select
        .upgrade()
        .is_some_and(|select| select.read(cx).selected != index);
    if changed {
        let payload = index.map_or(Value::Null, |index| Value::Num(index as f64));
        route(select, action(names::SELECT, payload), source, window, cx).ok();
    }
}

impl<T: SelectValue> Identified for SelectState<T> {
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

impl<T: SelectValue> EventEmitter<SelectEvent<T>> for SelectState<T> {}

impl<T: SelectValue> Focusable for SelectState<T> {
    /// The open menu's list, or the trigger.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.menu {
            Some(menu) if self.is_open() => menu.list.focus_handle(cx),
            _ => self.focus_handle.clone(),
        }
    }
}

impl<T: SelectValue> Observe for SelectState<T> {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: self.selected_label().map(|label| Value::Str(label.clone())),
            selected: self.selected.map(|index| Rc::from([index])),
            label: (!self.label.is_empty()).then(|| self.label.as_ref().into()),
            disabled: Some(self.is_disabled()),
            ..ControlSnapshot::default()
        }
    }
}

impl<T: SelectValue> Drive for SelectState<T> {
    type Action = Option<usize>;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<Option<usize>, ActionError> {
        if action.name != names::SELECT {
            return Err(ActionError::Unsupported);
        }
        match action.payload {
            Value::Null => Ok(None),
            _ => index_payload(action, usize::MAX).map(Some),
        }
    }
    fn apply(
        &mut self,
        index: Option<usize>,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<Outcome, ActionError> {
        enabled(self.is_disabled())?;
        let picked = match index {
            Some(index) => {
                let option = self
                    .options
                    .get(index)
                    .ok_or(ActionError::Invalid("index out of range"))?;
                enabled(option.disabled)?;
                Some((option.value.clone(), option.label.clone()))
            }
            None if self.props.cleanable => None,
            None => return Err(ActionError::Invalid("the select cannot be cleared")),
        };
        let (value, label) = picked.unzip();
        if self.selected != index {
            self.set_selected(index, cx);
            let source = self.identity.source(cx);
            cx.emit(SelectEvent::Changed(value, source));
        }
        Ok(Outcome(label.map_or(Value::Null, Value::Str)))
    }
}

impl<T: SelectValue> Render for SelectState<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        self.sync_list(window, cx);
        let disabled = self.is_disabled();
        let label = self
            .props
            .accessibility_label
            .clone()
            .or_else(|| (!self.label.is_empty()).then(|| self.label.clone()));
        let this = cx.weak_entity();
        div()
            .id(self.element_id())
            .test_support()
            .role(Role::ComboBox)
            .aria_expanded(self.is_open())
            .when_some(label, |this, label| this.aria_label(label))
            .aria_value(self.accessible_value())
            .key_context(CONTEXT)
            .when(!disabled, |root| {
                root.track_focus(&self.focus_handle.clone().tab_stop(true))
                    // Platform adapters may flatten the trigger, so the root takes the
                    // activation.
                    .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            if this.is_open() {
                                this.dismiss(window, cx);
                            } else {
                                this.set_open(true, window, cx);
                            }
                        })
                        .ok();
                    })
            })
            .on_action(cx.listener(|this, _: &SelectUp, window, cx| this.on_arrow(window, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| this.on_arrow(window, cx)))
            .on_action(cx.listener(Self::on_confirm))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.dismiss(window, cx)))
            .when(self.fill, |root| root.size_full())
            .child(
                div()
                    .size_full()
                    .relative()
                    .child(
                        div()
                            .relative()
                            .on_prepaint({
                                let state = cx.entity();
                                move |bounds, _, cx| {
                                    state.update(cx, |this, _| this.bounds = bounds)
                                }
                            })
                            .child(self.trigger(window, cx)),
                    )
                    .children(self.popup(cx)),
            )
            .a11y_disabled(disabled)
    }
}
