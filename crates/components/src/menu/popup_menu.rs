use super::{
    item::{Kind, PopupMenuItem},
    row::MenuRow,
};
use crate::icon::{Icon, IconName};
use crate::kbd::Kbd;
use crate::styled::ThemeStyled as _;
use gpui::{
    Action, Anchor, App, AppContext, Bounds, Context, DismissEvent, Edges, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels,
    Rems, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, WeakEntity,
    Window, anchored, deferred, div, prelude::FluentBuilder, px, rems,
};
use gpui::{ClickEvent, MouseDownEvent, OwnedMenuItem, Point, Subscription};
use guiraffe_core::ActiveTheme;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::protocol::control::{
    Identified, Identity, action, enabled, index_payload, route,
};
use guiraffe_gpui::TestSupportExt as _;
use guiraffe_gpui::{ElementExt, Side, h_flex, v_flex};
use guiraffe_layout::scroll::ScrollableElement;
use guiraffe_text::actions::{Cancel, Confirm, SelectDown, SelectUp};
use guiraffe_text::actions::{SelectLeft, SelectRight};

use super::section::resolve_menu_section;
use guiraffe_core::{
    MenuSectionAlign, MenuSectionStyle,
    protocol::{
        self, ActionBus, ActionContext, ActionError, Capabilities, ControlSnapshot, Drive, Observe,
        Outcome, Source, names,
    },
    widget_value::Value,
};
use std::rc::Rc;

const CONTEXT: &str = "GrMenu";

/// How many frames a newly opened scrollable menu waits for its items to be
/// measured before it gives up scrolling to the checked item.
const SCROLL_TO_CHECKED_FRAMES: u8 = 4;

pub fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT), os),
        KeyBinding::new("escape", Cancel, Some(CONTEXT), os),
        KeyBinding::new("up", SelectUp, Some(CONTEXT), os),
        KeyBinding::new("down", SelectDown, Some(CONTEXT), os),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT), os),
        KeyBinding::new("right", SelectRight, Some(CONTEXT), os),
    ]);
}

/// What a [`PopupMenu`] reports. It also emits [`DismissEvent`] when it closes, whether or
/// not something was picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MenuEvent {
    /// The row at this index was picked, after its handler ran or its action was sent.
    Activated(usize, Source),
}

/// A menu of commands, options and submenus.
///
/// Rows are numbered in the order they were added, headings and separators included.
///
/// Bus action, for a menu built with a [`path`](Self::path): `activate` with a row's
/// number, which picks a command or opens a submenu. Outcome: the row's number.
pub struct PopupMenu {
    identity: Identity,
    path: Option<SharedString>,
    /// The click being routed through the bus, for the row's handler.
    click: Option<ClickEvent>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) menu_items: Vec<PopupMenuItem>,
    /// The focus handle of Entity to handle actions.
    pub(crate) action_context: Option<FocusHandle>,
    /// The focus to restore on dismiss. Unlike `action_context`, this does not
    /// change where actions are dispatched: they still bubble from the menu's
    /// own focus path (through the trigger element's ancestors).
    pub(crate) previous_focus_handle: Option<FocusHandle>,
    /// A focus handle on the trigger's dispatch path, so shortcut hints can
    /// resolve against the key contexts the menu's actions bubble through on
    /// the very frame the menu opens. GPUI looks a handle up in the previously
    /// rendered frame, and the trigger was in it when the menu was not yet.
    pub(crate) trigger_focus_handle: Option<FocusHandle>,
    selected_index: Option<usize>,
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    max_height: Option<Pixels>,
    bounds: Bounds<Pixels>,
    check_side: Side,

    /// The parent menu of this menu, if this is a submenu
    parent_menu: Option<WeakEntity<Self>>,
    /// Its place in the window's overlay stack, from its first render: a press on it (or on
    /// overlays opened from it) is inside the popovers it was opened from.
    overlay: Option<guiraffe_text::OverlayNode>,
    /// The submenu item Escape closed: it stays highlighted with its submenu hidden until it is
    /// opened again (Right, Enter, a click or the pointer).
    closed_submenu: Option<usize>,
    scrollable: bool,
    /// Frames left to scroll the checked item into view on open. Zero once
    /// done, so the user's scrolling is not overridden afterwards.
    scroll_to_checked_frames: u8,
    external_link_icon: bool,
    scroll_handle: ScrollHandle,
    // This will update on render
    submenu_anchor: (Anchor, Pixels),

    /// Paint priority for this menu layer. The top-level menu starts at 1 and
    /// each nested submenu increments it, so deeper levels are always drawn on
    /// top of shallower ones. This fixes background content (e.g. the
    /// underlying list) bleeding through multi-level submenus, which happens
    /// when nested `anchored` popovers share the same paint order.
    ///
    /// The top-level menu relies on its container (e.g. `Popover`,
    /// `ContextMenu`) to `deferred`-draw it, and each submenu is deferred once
    /// in `render_item` with `priority + 1`. Keeping a single deferred layer
    /// per level matters because GPUI caps nested deferred depth (see
    /// `prepaint_deferred_draws`).
    ///
    /// Deferring is also what lets a submenu open from a `scrollable` menu:
    /// GPUI paints a deferred draw at the window level with no inherited
    /// content mask, so the items container's `overflow_y_scroll` clip never
    /// reaches it, while the scroll offset is still baked into its anchor.
    priority: usize,
    /// Section label style for this menu (GUIraffe patch); falls back to the
    /// scoped hook, the per-theme global and theme defaults.
    section_style: Option<MenuSectionStyle>,

    _subscriptions: Vec<Subscription>,
}

impl PopupMenu {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            identity: Identity::default(),
            path: None,
            click: None,
            focus_handle: cx.focus_handle(),
            action_context: None,
            previous_focus_handle: None,
            trigger_focus_handle: None,
            parent_menu: None,
            overlay: None,
            closed_submenu: None,
            menu_items: Vec::new(),
            selected_index: None,
            min_width: None,
            max_width: None,
            max_height: None,
            check_side: Side::Left,
            bounds: Bounds::default(),
            scrollable: false,
            scroll_to_checked_frames: SCROLL_TO_CHECKED_FRAMES,
            scroll_handle: ScrollHandle::default(),
            external_link_icon: true,
            submenu_anchor: (Anchor::TopLeft, Pixels::ZERO),
            priority: guiraffe_core::root::POPUP_PRIORITY,
            section_style: None,
            _subscriptions: vec![],
        }
    }

    pub fn build(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(Self, &mut Window, &mut Context<PopupMenu>) -> Self,
    ) -> Entity<Self> {
        // Capture the scoped section style where the menu is built: a menu
        // renders in a deferred layer, outside its trigger's style scope.
        let scoped = guiraffe_core::menu_section::scoped_style();
        let menu = cx.new(|cx| {
            let mut menu = Self::new(cx);
            menu.section_style = scoped;
            f(menu, window, cx)
        });
        if let Some(path) = menu.read(cx).path.clone() {
            let id =
                ActionBus::register_in(&path, &menu, "menu", Capabilities::ACTIVATE, window, cx);
            menu.update(cx, |menu, _| menu.identity.id = Some(id));
        }
        menu
    }

    /// Register the menu on the window's action bus under this inspect path, for as long as
    /// it exists: while open, for a dropdown or context menu.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Override how this menu's section labels look. Unset fields fall back
    /// to the scoped style, the per-theme global and theme defaults.
    pub fn section_style(mut self, style: MenuSectionStyle) -> Self {
        self.section_style = Some(match self.section_style.take() {
            Some(base) => style.or(&base),
            None => style,
        });
        self
    }

    /// Set the focus handle of Entity to handle actions.
    ///
    /// When the menu is dismissed or before an action is triggered, the focus will be returned to this handle.
    ///
    /// Then the action will be dispatched to this handle.
    /// Submenus without their own action context use the nearest parent's
    /// explicit context for actions and shortcut hints.
    pub fn action_context(mut self, handle: FocusHandle) -> Self {
        self.action_context = Some(handle);
        self
    }

    pub(crate) fn set_action_context(
        &mut self,
        action_context: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.action_context = action_context.clone();

        for item in &self.menu_items {
            if let Some(menu) = item.opens() {
                menu.update(cx, |menu, cx| {
                    menu.set_action_context(action_context.clone(), cx);
                });
            }
        }
    }

    /// Set the focus to restore when the menu is dismissed, without changing
    /// where actions are dispatched.
    pub(crate) fn set_previous_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.previous_focus_handle = handle.clone();

        for item in &self.menu_items {
            if let Some(menu) = item.opens() {
                menu.update(cx, |menu, cx| {
                    menu.set_previous_focus(handle.clone(), cx);
                });
            }
        }
    }

    /// Set the focus handle on the trigger's dispatch path that shortcut hints
    /// resolve against, without changing focus or where actions are dispatched.
    pub(crate) fn set_trigger_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_focus_handle = handle.clone();

        for item in &self.menu_items {
            if let Some(menu) = item.opens() {
                menu.update(cx, |menu, cx| {
                    menu.set_trigger_focus(handle.clone(), cx);
                });
            }
        }
    }

    /// Set min width of the popup menu, default is 8rem
    pub fn min_w(mut self, width: impl Into<Pixels>) -> Self {
        self.min_width = Some(width.into());
        self
    }

    /// Set max width of the popup menu, default is 31.25rem (500px at the
    /// default 16px rem)
    pub fn max_w(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = Some(width.into());
        self
    }

    /// Set max height of the popup menu, default is half of the window height,
    /// at most 28.125rem (450px at the default 16px rem)
    pub fn max_h(mut self, height: impl Into<Pixels>) -> Self {
        self.max_height = Some(height.into());
        self
    }

    /// Set the menu to be scrollable to show vertical scrollbar.
    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// Set the side to show check icon, default is `Side::Left`.
    pub fn check_side(mut self, side: Side) -> Self {
        self.check_side = side;
        self
    }

    /// Set the menu to show external link icon, default is true.
    pub fn external_link_icon(mut self, visible: bool) -> Self {
        self.external_link_icon = visible;
        self
    }

    /// Add a row that dispatches `action`. For an icon, a check mark or a disabled row, add
    /// a [`PopupMenuItem`] with [`Self::item`].
    pub fn menu(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        self.item(PopupMenuItem::new(label).action(action))
    }

    /// Add a heading over the rows after it.
    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.item(PopupMenuItem::label(label))
    }

    /// Add a row that opens a URL.
    pub fn link(self, label: impl Into<SharedString>, href: impl Into<String>) -> Self {
        self.item(PopupMenuItem::link(label, href))
    }

    /// Add a separator Menu Item
    pub fn separator(mut self) -> Self {
        if self.menu_items.is_empty() {
            return self;
        }

        if self
            .menu_items
            .last()
            .is_some_and(PopupMenuItem::is_separator)
        {
            return self;
        }

        self.menu_items.push(PopupMenuItem::separator());
        self
    }

    /// Add a row that opens another menu, built by `f`. For an icon or a disabled row, add
    /// a [`PopupMenuItem::submenu`] with [`Self::item`].
    pub fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
    ) -> Self {
        let menu = PopupMenu::build(window, cx, f);
        self.item(PopupMenuItem::submenu(label, menu))
    }

    /// Add menu item.
    pub fn item(mut self, item: impl Into<PopupMenuItem>) -> Self {
        let item: PopupMenuItem = item.into();
        self.menu_items.push(item);
        self
    }

    /// Replace all menu items by re-running a builder on this menu, keeping its
    /// identity (focus, parent menu, layer priority).
    ///
    /// For menus whose content arrives asynchronously after the menu is shown,
    /// e.g. swapping a "loading…" placeholder for the loaded items:
    ///
    /// ```ignore
    /// cx.spawn_in(window, async move |menu, cx| {
    ///     let items = fetch_items().await;
    ///     _ = menu.update_in(cx, |menu, window, cx| {
    ///         menu.rebuild(window, cx, |menu, _, _| {
    ///             items.into_iter().fold(menu, |menu, item| {
    ///                 menu.menu(item.label, Box::new(item.action))
    ///             })
    ///         });
    ///     });
    /// })
    /// .detach();
    /// ```
    pub fn rebuild(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) {
        let mut menu = std::mem::replace(self, Self::new(cx));
        menu.menu_items.clear();
        menu.selected_index = None;
        *self = f(menu, window, cx);
        cx.notify();
    }

    pub(super) fn with_menu_items<I>(
        mut self,
        items: impl IntoIterator<Item = I>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self
    where
        I: Into<OwnedMenuItem>,
    {
        for item in items {
            match item.into() {
                OwnedMenuItem::Action {
                    name,
                    action,
                    checked,
                    disabled,
                    ..
                } => {
                    // Every application menu action has a check state, so an
                    // unchecked one is not known to be an option.
                    self = self.item(
                        PopupMenuItem::new(name)
                            .action(action.boxed_clone())
                            .disabled(disabled)
                            .when(checked, |item| item.checked(true)),
                    )
                }
                OwnedMenuItem::Separator => {
                    self = self.separator();
                }
                OwnedMenuItem::Submenu(submenu) => {
                    self = self.submenu(submenu.name, window, cx, move |menu, window, cx| {
                        menu.with_menu_items(submenu.items.clone(), window, cx)
                    })
                }
                OwnedMenuItem::SystemMenu(_) => {}
            }
        }

        if self.menu_items.len() > 20 {
            self.scrollable = true;
        }

        self
    }

    pub(crate) fn active_submenu(&self) -> Option<Entity<PopupMenu>> {
        if self.closed_submenu.is_some() && self.closed_submenu == self.selected_index {
            return None;
        }
        self.menu_items.get(self.selected_index?)?.opens().cloned()
    }

    pub fn is_empty(&self) -> bool {
        self.menu_items.is_empty()
    }

    fn clickable_menu_items(&self) -> impl Iterator<Item = (usize, &PopupMenuItem)> {
        self.menu_items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_clickable())
    }

    fn on_click(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.prevent_default();
        self.selected_index = Some(ix);
        self.closed_submenu = None;
        let source = match event {
            ClickEvent::Mouse(_) => Source::Pointer,
            _ => Source::Keyboard,
        };
        self.pick(ix, event.clone(), source, window, cx);
    }

    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected_index {
            self.pick(ix, ClickEvent::default(), Source::Keyboard, window, cx);
        }
    }

    /// Activate a row as physical input: through the bus for a registered menu, so its
    /// interceptors see the pick and can refuse it.
    fn pick(
        &mut self,
        ix: usize,
        event: ClickEvent,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.identity.id.is_none() {
            self.activate(ix, &event, source, window, cx).ok();
            return;
        }
        self.click = Some(event);
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let activate = action(names::ACTIVATE, Value::Num(ix as f64));
            route(&this, activate, source, window, cx).ok();
            this.update(cx, |menu, _| menu.click = None).ok();
        });
    }

    fn activate(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        let item = self
            .menu_items
            .get(ix)
            .ok_or(ActionError::Invalid("index out of range"))?;
        enabled(item.disabled)?;
        if !item.is_clickable() {
            return Err(ActionError::Invalid("the row is not a command"));
        }
        if item.opens().is_some() {
            self.selected_index = Some(ix);
            self.select_submenu(window, cx);
            return Ok(());
        }
        if let Some(handler) = item.handler.clone() {
            handler(event, window, cx);
        } else if let Some(action) = &item.action {
            self.dispatch_confirm_action(action.as_ref(), window, cx);
        }
        cx.emit(MenuEvent::Activated(ix, source));
        self.dismiss(&Cancel, window, cx);
        Ok(())
    }

    fn dispatch_confirm_action(
        &self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(context) = self.resolved_action_context(cx) {
            context.focus(window, cx);
        }

        window.dispatch_action(action.boxed_clone(), cx);
    }

    fn resolved_action_context(&self, cx: &App) -> Option<FocusHandle> {
        self.action_context.clone().or_else(|| {
            let parent = self.parent_menu.as_ref()?.upgrade()?;
            parent.read(cx).resolved_action_context(cx)
        })
    }

    fn set_selected_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.closed_submenu = None;
        if self.selected_index != Some(ix) {
            self.selected_index = Some(ix);
            self.scroll_handle.scroll_to_item(ix);
            cx.notify();
        }
    }

    /// Scroll a scrollable menu once, as it opens, so its checked item is the
    /// first one in view, the way a native picker opens on its current value.
    ///
    /// `ScrollHandle::scroll_to_top_of_item` is not used: it measures the item
    /// against the container bounds recorded on the previous frame, which a
    /// just-opened `anchored` menu does not have at its final position yet, so
    /// it would land off by the distance the menu moved. The offset here is
    /// the distance between the first item and the checked one, measured in
    /// the same frame, so it does not depend on where the container is. Items
    /// are measured on the first prepaint, so until then this asks for another
    /// frame, up to `SCROLL_TO_CHECKED_FRAMES` times.
    fn scroll_to_checked_item(&mut self, cx: &mut Context<Self>) {
        if !self.scrollable || self.scroll_to_checked_frames == 0 {
            return;
        }

        // Only a trailing separator is not rendered, so an item's index is
        // also its index among the scroll container's children.
        let checked_ix = self.menu_items.iter().position(|item| item.is_checked());
        let Some(ix) = checked_ix.filter(|ix| *ix > 0) else {
            self.scroll_to_checked_frames = 0;
            return;
        };

        match (
            self.scroll_handle.bounds_for_item(0),
            self.scroll_handle.bounds_for_item(ix),
        ) {
            (Some(first), Some(checked)) => {
                self.scroll_to_checked_frames = 0;
                let mut offset = self.scroll_handle.offset();
                offset.y = first.top() - checked.top();
                self.scroll_handle.set_offset(offset);
            }
            _ => {
                self.scroll_to_checked_frames -= 1;
                cx.notify();
            }
        }
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let ix = self.selected_index.unwrap_or(0);

        if let Some((prev_ix, _)) = self
            .menu_items
            .iter()
            .enumerate()
            .rev()
            .find(|(i, item)| *i < ix && item.is_clickable())
        {
            self.set_selected_index(prev_ix, cx);
            return;
        }

        let last_clickable_ix = self.clickable_menu_items().last().map(|(ix, _)| ix);
        if let Some(ix) = last_clickable_ix {
            self.set_selected_index(ix, cx);
        }
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(ix) = self.selected_index else {
            let first_clickable_ix = self.clickable_menu_items().next().map(|(ix, _)| ix);
            if let Some(ix) = first_clickable_ix {
                self.set_selected_index(ix, cx);
            }
            return;
        };

        if let Some((next_ix, _)) = self
            .menu_items
            .iter()
            .enumerate()
            .find(|(i, item)| *i > ix && item.is_clickable())
        {
            self.set_selected_index(next_ix, cx);
            return;
        }

        let first_clickable_ix = self.clickable_menu_items().next().map(|(ix, _)| ix);
        if let Some(ix) = first_clickable_ix {
            self.set_selected_index(ix, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let handled = if matches!(self.submenu_anchor.0, Anchor::TopLeft | Anchor::BottomLeft) {
            self.unselect_submenu(window, cx)
        } else {
            self.select_submenu(window, cx)
        };

        if self.parent_side(cx).is_left() {
            self.focus_parent_menu(window, cx);
        }

        if handled {
            return;
        }

        // For parent AppMenuBar to handle.
        if self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let handled = if matches!(self.submenu_anchor.0, Anchor::TopLeft | Anchor::BottomLeft) {
            self.select_submenu(window, cx)
        } else {
            self.unselect_submenu(window, cx)
        };

        if self.parent_side(cx).is_right() {
            self.focus_parent_menu(window, cx);
        }

        if handled {
            return;
        }

        // For parent AppMenuBar to handle.
        if self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    fn select_submenu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.closed_submenu = None;
        if let Some(active_submenu) = self.active_submenu() {
            // Focus the submenu, so that can be handle the action.
            active_submenu.update(cx, |view, cx| {
                let first_clickable_ix = view.clickable_menu_items().next().map(|(ix, _)| ix);
                if let Some(ix) = first_clickable_ix {
                    view.set_selected_index(ix, cx);
                } else {
                    view.selected_index = None;
                    cx.notify();
                }
                view.focus_handle.focus(window, cx);
            });
            cx.notify();
            return true;
        }

        false
    }

    fn unselect_submenu(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(active_submenu) = self.active_submenu() {
            active_submenu.update(cx, |view, cx| {
                view.selected_index = None;
                cx.notify();
            });
            return true;
        }

        false
    }

    fn focus_parent_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_menu.as_ref() else {
            return;
        };
        let Some(parent) = parent.upgrade() else {
            return;
        };

        self.selected_index = None;
        parent.update(cx, |view, cx| {
            view.focus_handle.focus(window, cx);
            cx.notify();
        });
    }

    fn parent_side(&self, cx: &App) -> Side {
        let Some(parent) = self.parent_menu.as_ref() else {
            return Side::Left;
        };

        let Some(parent) = parent.upgrade() else {
            return Side::Left;
        };

        match parent.read(cx).submenu_anchor.0 {
            Anchor::TopLeft | Anchor::BottomLeft => Side::Left,
            Anchor::TopRight | Anchor::BottomRight => Side::Right,
            // Center anchors are not used for submenu positioning, but we must cover them.
            _ => Side::Left,
        }
    }

    /// Escape: a submenu closes alone and hands focus back to its parent menu, its item still
    /// highlighted (WAI-ARIA); a top-level menu dismisses.
    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self
            .parent_menu
            .as_ref()
            .and_then(|parent| parent.upgrade())
        else {
            self.dismiss(&Cancel, window, cx);
            return;
        };
        self.selected_index = None;
        parent.update(cx, |parent, cx| {
            parent.closed_submenu = parent.selected_index;
            parent.focus_handle.focus(window, cx);
            cx.notify();
        });
        cx.notify();
    }

    /// Dismiss the menu and the entire parent chain.
    ///
    /// The submenu is closed together with its parent, same as macOS menus.
    fn dismiss(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_index = None;
        cx.emit(DismissEvent);

        // Focus back to the previous focused handle, unless the item's click
        // handler has already moved focus elsewhere (e.g. opened a dialog and
        // focused its input) -- stealing focus back would break that.
        let focus_moved_away =
            window.focused(cx).is_some() && !self.focus_handle.contains_focused(window, cx);
        if !focus_moved_away
            && let Some(handle) = self
                .previous_focus_handle
                .as_ref()
                .or(self.action_context.as_ref())
        {
            window.focus(handle, cx);
        }

        let Some(parent_menu) = self.parent_menu.clone() else {
            return;
        };

        // Dismiss parent menu, when this menu is dismissed
        _ = parent_menu.update(cx, |view, cx| {
            view.dismiss(&Cancel, window, cx);
        });
    }

    fn handle_dismiss(
        &mut self,
        position: &Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Nor on an overlay opened from this menu.
        if self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.descendant_contains(*position, window, cx))
        {
            return;
        }

        // Do not dismiss, if click inside the parent menu
        if let Some(parent) = self.parent_menu.as_ref()
            && let Some(parent) = parent.upgrade()
            && parent.read(cx).bounds.contains(position)
        {
            return;
        }

        // Do not dismiss, if there have an active submenu, the click may be
        // inside the submenu, let the submenu to handle it.
        //
        // Otherwise the submenu will be dismissed before its item's `on_click`.
        if self.active_submenu().is_some() {
            return;
        }

        self.dismiss(&Cancel, window, cx);
    }

    /// The menu's overlay node, registered on first use: a submenu under its parent menu's,
    /// any other menu under the overlay its trigger lies in (the trigger's focus node, drawn
    /// where the trigger is, so focus elsewhere doesn't matter), else the overlay its previous
    /// focus is in.
    fn overlay_node(&mut self, window: &Window, cx: &App) -> guiraffe_text::OverlayNode {
        if let Some(node) = &self.overlay {
            return node.clone();
        }
        let parent = self
            .parent_menu
            .as_ref()
            .and_then(|parent| parent.upgrade())
            .and_then(|parent| parent.read(cx).overlay.clone());
        let node = match parent {
            Some(parent) => guiraffe_text::OverlayNode::open_child(&parent, &self.focus_handle, cx),
            None => guiraffe_text::OverlayNode::open(
                &self.focus_handle,
                self.trigger_focus_handle
                    .as_ref()
                    .or(self.previous_focus_handle.as_ref()),
                window,
                cx,
            ),
        };
        self.overlay = Some(node.clone());
        node
    }

    fn on_mouse_down_out(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_dismiss(&e.position, window, cx);
    }

    /// The shortcut that dispatches `action` where the menu would.
    fn shortcut(&self, action: &dyn Action, window: &Window, cx: &App) -> Option<Kbd> {
        // Each handle names a dispatch path GPUI can resolve in the previously
        // rendered frame: the explicit action target, the trigger the menu
        // opened from (already rendered when the menu first draws), the focus
        // the menu interrupted, then the menu's own path once it has been
        // rendered. A binding registered without a key context applies on
        // every path, so it is the last resort rather than the window's
        // leftover context stack, which only holds the path of whatever
        // element happened to paint last.
        let action_context = self.resolved_action_context(cx);
        [
            action_context.as_ref(),
            self.trigger_focus_handle.as_ref(),
            self.previous_focus_handle.as_ref(),
            Some(&self.focus_handle),
        ]
        .into_iter()
        .flatten()
        .find_map(|handle| Kbd::binding_for_action_in(action, handle, window))
        .or_else(|| Kbd::global_binding_for_action(action, window))
        .map(|this| {
            this.p_0()
                .flex_nowrap()
                .border_0()
                .bg(gpui::transparent_white())
        })
    }

    fn render_icon(has_icon: bool, checked: bool, icon: Option<Icon>) -> Option<impl IntoElement> {
        if !has_icon {
            return None;
        }

        let icon = if let Some(icon) = icon {
            icon
        } else if checked {
            Icon::new(IconName::Check)
        } else {
            Icon::empty()
        };

        Some(icon.xsmall())
    }

    /// Calculate the anchor corner and left offset for child submenu
    fn update_submenu_menu_anchor(&mut self, window: &Window, cx: &App) {
        let bounds = self.bounds;
        // Open the submenu on the left only when, placed at this menu's right
        // edge, it would run past the window's. Its width is the one it was
        // last drawn at, or this menu's own until it has been drawn.
        let submenu_width = self
            .selected_index
            .and_then(|ix| self.menu_items.get(ix)?.opens())
            .map(|menu| menu.read(cx).bounds.size.width)
            .filter(|width| *width > Pixels::ZERO)
            .unwrap_or(bounds.size.width);
        let rem_size = window.rem_size();
        let (anchor, left) = if bounds.right() + submenu_width > window.viewport_size().width {
            (Anchor::TopRight, -rems(1.).to_pixels(rem_size))
        } else {
            (
                Anchor::TopLeft,
                bounds.size.width - rems(0.5).to_pixels(rem_size),
            )
        };

        let is_bottom_pos = bounds.origin.y + bounds.size.height > window.bounds().size.height;
        self.submenu_anchor = if is_bottom_pos {
            (anchor.other_side_along(gpui::Axis::Vertical), left)
        } else {
            (anchor, left)
        };
    }

    fn render_item(
        &self,
        ix: usize,
        item: &PopupMenuItem,
        options: RenderOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MenuRow {
        let has_left_icon = options.has_left_icon;
        let is_left_check = options.check_side.is_left() && item.is_checked();
        let right_check_icon = if options.check_side.is_right() && item.is_checked() {
            Some(Icon::new(IconName::Check).xsmall())
        } else {
            None
        };

        let selected = self.selected_index == Some(ix);
        const EDGE_PADDING: Pixels = px(4.);
        const INNER_PADDING: Rems = rems(0.5);

        let is_submenu = item.opens().is_some();

        let item_height = rems(1.625);

        let this =
            MenuRow::new(ix)
                .relative()
                .text_sm()
                .py_0()
                .px(INNER_PADDING)
                .rounded(options.radius)
                .items_center()
                .selected(selected)
                .on_hover(cx.listener(move |this, hovered, window, cx| {
                    if *hovered {
                        // Pointing elsewhere closes the open submenu; take back
                        // the focus the keyboard may have moved into it.
                        if this.selected_index != Some(ix)
                            && this.active_submenu().is_some_and(|submenu| {
                                submenu.focus_handle(cx).contains_focused(window, cx)
                            })
                        {
                            this.focus_handle.focus(window, cx);
                        }
                        this.selected_index = Some(ix);
                        this.closed_submenu = None;
                    } else if !is_submenu
                    && this.selected_index == Some(ix)
                    // A key press ends hover under a still pointer; keep the
                    // highlight so the next arrow key moves on from this item.
                    && !window.last_input_was_keyboard()
                    {
                        // TODO: Better handle the submenu unselection when hover out
                        this.selected_index = None;
                    }

                    cx.notify();
                }))
                .when_some(item.accessible_label(), |this, label| {
                    this.aria_label(label)
                })
                .checked(item.checked)
                .disabled(item.disabled)
                .when(item.is_clickable(), |this| {
                    this.on_click(cx.listener(move |this, event, window, cx| {
                        this.on_click(ix, event, window, cx)
                    }))
                });

        match &item.kind {
            Kind::Separator => this
                .h_auto()
                .p_0()
                .my_0p5()
                .mx_neg_1()
                .border_b(px(2.))
                .border_color(cx.theme().border)
                .disabled(true),
            Kind::Label(label) => {
                let section = resolve_menu_section(self.section_style.as_ref(), cx);
                this.disabled(true)
                    .cursor_default()
                    .p_0()
                    .mx_neg_1()
                    .my_0p5()
                    .rounded_none()
                    .child(
                        h_flex()
                            .flex_1()
                            .cursor_default()
                            .px(INNER_PADDING)
                            .py(section.padding_y)
                            .bg(section.background)
                            .text_color(section.color)
                            .font_family(section.font_family)
                            .text_xs()
                            .map(|this| match section.align {
                                MenuSectionAlign::Start => this.justify_start(),
                                MenuSectionAlign::Center => this.justify_center(),
                                MenuSectionAlign::End => this.justify_end(),
                            })
                            .child(label.clone()),
                    )
            }
            Kind::Element(render) => this.child(
                h_flex()
                    .flex_1()
                    .min_h(item_height)
                    .items_center()
                    .gap_x_1()
                    .children(Self::render_icon(
                        has_left_icon,
                        is_left_check,
                        item.icon.clone(),
                    ))
                    .child((render)(window, cx))
                    .children(right_check_icon.map(|icon| icon.ml_3())),
            ),
            Kind::Text { label, link } => {
                let show_link_icon = *link && self.external_link_icon;
                let key = item
                    .action
                    .as_deref()
                    .and_then(|action| self.shortcut(action, window, cx));

                this.h(item_height)
                    .gap_x_1()
                    .children(Self::render_icon(
                        has_left_icon,
                        is_left_check,
                        item.icon.clone(),
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .when(!show_link_icon, |this| this.child(label.clone()))
                            .children(right_check_icon)
                            .when(show_link_icon, |this| {
                                this.child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .gap_1p5()
                                        .child(label.clone())
                                        .child(
                                            Icon::new(IconName::ExternalLink)
                                                .xsmall()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                )
                            })
                            .children(key),
                    )
            }
            Kind::Submenu { label, menu } => this
                .items_start()
                .child(
                    h_flex()
                        .min_h(item_height)
                        .size_full()
                        .items_center()
                        .gap_x_1()
                        .children(Self::render_icon(has_left_icon, false, item.icon.clone()))
                        .child(
                            h_flex()
                                .flex_1()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .child(label.clone())
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .when(selected && self.closed_submenu != Some(ix), |this| {
                    this.child({
                        let (anchor, left) = self.submenu_anchor;
                        let is_bottom_pos =
                            matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight);
                        deferred(
                            anchored()
                                .anchor(anchor)
                                .child(
                                    div()
                                        .id("submenu")
                                        .test_support()
                                        .occlude()
                                        .when(is_bottom_pos, |this| this.bottom_0())
                                        .when(!is_bottom_pos, |this| this.top_neg_1())
                                        .left(left)
                                        .child(menu.clone()),
                                )
                                .snap_to_window_with_margin(Edges::all(EDGE_PADDING)),
                        )
                        .with_priority(self.priority + 1)
                    })
                }),
        }
    }
}

impl Identified for PopupMenu {
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

impl Observe for PopupMenu {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            selected: self.selected_index.map(|ix| Rc::from([ix])),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for PopupMenu {
    type Action = usize;
    type Output = Outcome;
    fn decode(action: &protocol::Action) -> Result<usize, ActionError> {
        if action.name != names::ACTIVATE {
            return Err(ActionError::Unsupported);
        }
        index_payload(action, usize::MAX)
    }
    fn apply(
        &mut self,
        ix: usize,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<Outcome, ActionError> {
        let event = self.click.take().unwrap_or_default();
        let source = self.identity.source(cx);
        let (window, cx) = cx.require_window()?;
        self.activate(ix, &event, source, window, cx)?;
        Ok(Outcome(Value::Num(ix as f64)))
    }
}

impl FluentBuilder for PopupMenu {}
impl EventEmitter<MenuEvent> for PopupMenu {}
impl EventEmitter<DismissEvent> for PopupMenu {}
impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[derive(Clone, Copy)]
struct RenderOptions {
    has_left_icon: bool,
    check_side: Side,
    radius: Pixels,
}

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_submenu_menu_anchor(window, cx);

        // A submenu learns its parent here: only the finished menu knows its own layer and
        // section style.
        let parent = cx.entity().downgrade();
        let parent_priority = self.priority;
        for item in &self.menu_items {
            if let Some(menu) = item.opens()
                && menu.read(cx).parent_menu.is_none()
            {
                menu.update(cx, |menu, _| {
                    menu.parent_menu = Some(parent.clone());
                    menu.priority = parent_priority + 1;
                    if let Some(section) = &self.section_style {
                        menu.section_style = Some(match &menu.section_style {
                            Some(own) => own.or(section),
                            None => section.clone(),
                        });
                    }
                });
            }
        }

        self.scroll_to_checked_item(cx);

        let view = cx.entity().clone();
        let items_count = self.menu_items.len();

        let max_height = self.max_height.unwrap_or_else(|| {
            let window_half_height = window.window_bounds().get_bounds().size.height * 0.5;
            window_half_height.min(rems(28.125).to_pixels(window.rem_size()))
        });

        let has_left_icon = self
            .menu_items
            .iter()
            .any(|item| item.has_left_icon(self.check_side));

        let options = RenderOptions {
            has_left_icon,
            check_side: self.check_side,
            radius: cx.theme().radius.min(px(8.)),
        };

        let overlay = self.overlay_node(window, cx);
        overlay.surface(
            v_flex()
                .id("popup-menu")
                .test_support()
                .role(Role::Menu)
                .key_context(CONTEXT)
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::select_up))
                .on_action(cx.listener(Self::select_down))
                .on_action(cx.listener(Self::select_left))
                .on_action(cx.listener(Self::select_right))
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_mouse_down_out(cx.listener(Self::on_mouse_down_out))
                .popover_style(cx)
                .text_color(cx.theme().popover_foreground)
                .relative()
                .occlude()
                .child(
                    v_flex()
                        .id("items")
                        .p_1()
                        .gap_y_0p5()
                        .min_w(rems(8.))
                        .when_some(self.min_width, |this, min_width| this.min_w(min_width))
                        .map(|this| match self.max_width {
                            Some(max_width) => this.max_w(max_width),
                            None => this.max_w(rems(31.25)),
                        })
                        .when(self.scrollable, |this| {
                            this.max_h(max_height)
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_handle)
                        })
                        .children(
                            self.menu_items
                                .iter()
                                .enumerate()
                                // Ignore last separator
                                .filter(|(ix, item)| {
                                    !(*ix + 1 == items_count && item.is_separator())
                                })
                                .map(|(ix, item)| self.render_item(ix, item, options, window, cx)),
                        )
                        .on_prepaint(move |bounds, _, cx| {
                            view.update(cx, |menu, cx| {
                                let width_changed = menu.bounds.size.width != bounds.size.width;
                                menu.bounds = bounds;
                                if width_changed
                                    && let Some(parent) = menu
                                        .parent_menu
                                        .as_ref()
                                        .and_then(|parent| parent.upgrade())
                                {
                                    parent.update(cx, |_, cx| cx.notify());
                                }
                            });
                        }),
                )
                .when(self.scrollable, |this| {
                    this.vertical_scrollbar(&self.scroll_handle)
                }),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use super::*;

    #[gpui::test]
    fn custom_menu_item_preserves_mouse_event(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, MouseUpEvent};
        use std::cell::RefCell;

        cx.update(crate::init);
        let events = Rc::new(RefCell::new(Vec::new()));
        let (_, cx) = cx.add_window_view({
            let events = events.clone();
            move |_, cx| {
                PopupMenu::new(cx).item(
                    PopupMenuItem::element(|_, _| {
                        div()
                            .debug_selector(|| "custom-menu-content".into())
                            .w(px(100.))
                            .h(px(20.))
                            .child("Custom")
                    })
                    .on_click(move |event, _, _| events.borrow_mut().push(event.clone())),
                )
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let position = cx.debug_bounds("custom-menu-content").unwrap().center();
        let modifiers = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        cx.simulate_mouse_down(position, MouseButton::Left, modifiers);
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: 2,
        });
        cx.run_until_parked();
        let events = events.borrow();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].mouse_position(), Some(position));
        assert_eq!(events[0].modifiers(), modifiers);
        let ClickEvent::Mouse(event) = &events[0] else {
            panic!("expected the original mouse click");
        };
        assert_eq!(event.up.click_count, 2);
    }

    #[gpui::test]
    fn popup_menu_item_accessible_label_uses_visible_label(cx: &mut gpui::TestAppContext) {
        let submenu = cx.update(|cx| cx.new(|cx| PopupMenu::new(cx)));

        assert_eq!(
            PopupMenuItem::new("Open").accessible_label(),
            Some("Open".into())
        );
        assert_eq!(
            PopupMenuItem::link("Docs", "https://example.com").accessible_label(),
            Some("Docs".into())
        );
        assert_eq!(
            PopupMenuItem::label("Recent files").accessible_label(),
            Some("Recent files".into())
        );
        assert_eq!(
            PopupMenuItem::submenu("More", submenu).accessible_label(),
            Some("More".into())
        );
        assert_eq!(PopupMenuItem::separator().accessible_label(), None);
        assert_eq!(
            PopupMenuItem::element(|_, _| div()).accessible_label(),
            None
        );
    }
}
