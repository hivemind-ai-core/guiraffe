//! The input menu drawn as a [`PopupMenu`].
//!
//! It renders the menu through an overlay held by [`crate::kit::Root`], clipped to the window.

use crate::kit::root::WindowState;
use gpui::{
    App, Context, DismissEvent, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Pixels,
    Point, Render, Subscription, Window, anchored, deferred, div, px,
};

use crate::kit::menu::{PopupMenu, PopupMenuItem};

use super::InputMenuItem;

/// Overlay held by [`crate::kit::Root`] that renders the active fallback popup menu, if any.
pub(crate) struct InputMenuOverlay {
    active: Option<ActiveMenu>,
}

struct ActiveMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _subscription: Subscription,
}

impl InputMenuOverlay {
    pub(crate) fn new() -> Self {
        Self { active: None }
    }

    /// Build a [`PopupMenu`] from `items` and show it anchored at `position`.
    ///
    /// `action_context` is the focus handle the selected action is dispatched
    /// to, matching the native backends (which dispatch to the window's focus).
    fn show(
        &mut self,
        items: Vec<InputMenuItem>,
        position: Point<Pixels>,
        action_context: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = build_popup(items, action_context, window, cx);

        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active = None;
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);

        self.active = Some(ActiveMenu {
            menu,
            position,
            _subscription: subscription,
        });
        cx.notify();
    }
}

/// Recursively build a [`PopupMenu`] entity from native menu items.
fn build_popup(
    items: Vec<InputMenuItem>,
    action_context: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    PopupMenu::build(window, cx, move |mut menu, window, cx| {
        if let Some(handle) = action_context.clone() {
            menu = menu.action_context(handle);
        }
        for item in items {
            menu = match item {
                InputMenuItem::Separator => menu.separator(),
                InputMenuItem::Item {
                    label,
                    disabled,
                    checked,
                    icon: Some(icon),
                    action: Some(action),
                } => menu.item(
                    PopupMenuItem::new(label)
                        .icon(*icon)
                        .action(action)
                        .disabled(disabled)
                        .checked(checked),
                ),
                InputMenuItem::Item {
                    label,
                    disabled,
                    checked,
                    icon: None,
                    action: Some(action),
                } => menu.item(
                    PopupMenuItem::new(label)
                        .action(action)
                        .disabled(disabled)
                        .checked(checked),
                ),
                InputMenuItem::Item { action: None, .. } => menu,
                InputMenuItem::Submenu {
                    label,
                    disabled,
                    items,
                } => {
                    let submenu = build_popup(items, action_context.clone(), window, cx);
                    menu.item(PopupMenuItem::submenu(label, submenu).disabled(disabled))
                }
            };
        }
        menu
    })
}

impl Render for InputMenuOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut root = div();
        if let Some(active) = self.active.as_ref() {
            root = root.child(
                deferred(
                    anchored()
                        .position(active.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(active.menu.clone()),
                )
                .with_priority(crate::kit::base::POPUP_PRIORITY),
            );
        }
        root
    }
}

/// Show the fallback popup menu through [`crate::kit::Root`]'s overlay.
#[allow(dead_code)] // Only called where the native menu falls back (e.g. Linux).
pub(super) fn show(
    items: Vec<InputMenuItem>,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let action_context = window.focused(cx);
    let Some(overlay) = WindowState::input_menu_overlay(window, cx) else {
        return;
    };
    overlay.update(cx, |overlay, cx| {
        overlay.show(items, position, action_context, window, cx);
    });
}
