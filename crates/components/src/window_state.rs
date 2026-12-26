use crate::input::AnyInputState;
use crate::input::input_menu::InputMenuOverlay;
use crate::input::touch_selection::WindowTouchSelectionOverlay;
use crate::tooltip::{TooltipLifetime, TooltipOverlay};
use crate::window_border::{window_border, window_corner_radii};
use gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, Entity, GlobalElementId, IntoElement,
    MouseMoveEvent, ParentElement as _, Pixels, Render, Styled, Task, Window, canvas, div,
};
use guiraffe_core::ActiveTheme;

pub(crate) fn init(cx: &mut App) {
    guiraffe_core::root::Root::register_plugin::<WindowState>(cx, WindowState::new);
}

/// The window state the controls share: the focused input, tooltips, input menus and touch
/// selection. Core owns the actual root; `guiraffe-overlays` adds dialogs, sheets and toasts.
pub(crate) struct WindowState {
    pub(crate) focused_input: Option<AnyInputState>,
    pub(crate) tooltip_overlay: Entity<TooltipOverlay>,
    tooltip_hovered_trigger: Option<GlobalElementId>,
    tooltip_trigger_watch: Option<Task<()>>,
    /// Bounds of the tooltip trigger last pressed, whose tooltip stays
    /// dismissed until the pointer moves outside them.
    tooltip_pressed_trigger: Option<Bounds<Pixels>>,
    pub(crate) input_menu_overlay: Entity<InputMenuOverlay>,
    touch_selection_overlay: Entity<WindowTouchSelectionOverlay>,
}

impl WindowState {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focused_input: None,
            tooltip_overlay: cx.new(|_| TooltipOverlay::default()),
            tooltip_hovered_trigger: None,
            tooltip_trigger_watch: None,
            tooltip_pressed_trigger: None,
            input_menu_overlay: cx.new(|_| InputMenuOverlay::new()),
            touch_selection_overlay: cx.new(|cx| WindowTouchSelectionOverlay::new(window, cx)),
        }
    }

    fn entity(window: &Window, cx: &App) -> Option<Entity<Self>> {
        window
            .root::<guiraffe_core::root::Root>()??
            .read(cx)
            .plugin::<Self>()
    }

    pub(crate) fn try_read<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        Self::entity(window, cx).map(|root| root.read(cx))
    }

    pub(crate) fn try_update<F, R>(window: &mut Window, cx: &mut App, f: F) -> Option<R>
    where
        F: FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    {
        let root = Self::entity(window, cx)?;
        Some(root.update(cx, |root, cx| f(root, window, cx)))
    }

    /// Get the tooltip overlay entity for this window.
    pub(crate) fn tooltip_overlay(window: &Window, cx: &App) -> Option<Entity<TooltipOverlay>> {
        let root = Self::entity(window, cx)?;
        Some(root.read(cx).tooltip_overlay.clone())
    }

    /// Only the current trigger may request a hide. Hover listeners run in
    /// reverse paint order, so a new trigger can enter before the old one leaves.
    pub(crate) fn tooltip_overlay_for_trigger(
        trigger: &GlobalElementId,
        lifetime: &std::rc::Weak<TooltipLifetime>,
        hovered: bool,
        window: &Window,
        cx: &mut App,
    ) -> Option<Entity<TooltipOverlay>> {
        Self::entity(window, cx)?.update(cx, |state, cx| {
            if hovered {
                // A trigger that is already gone has nothing to explain.
                let lifetime = lifetime.upgrade()?;
                state.tooltip_hovered_trigger = Some(trigger.clone());
                state.watch_tooltip_trigger(&lifetime, cx);
            } else if state.tooltip_hovered_trigger.as_ref() == Some(trigger) {
                state.tooltip_hovered_trigger = None;
                // The watch stays: a trigger that is left because it was removed takes its
                // tooltip along at once, without the grace period.
            } else {
                return None;
            }
            Some(state.tooltip_overlay.clone())
        })
    }

    /// Hides the tooltip once its trigger is gone. The window root need not render again for
    /// that: only the view that dropped the trigger does.
    fn watch_tooltip_trigger(&mut self, lifetime: &TooltipLifetime, cx: &mut Context<Self>) {
        let removed = lifetime.watch();
        // Replacing the task drops the watch on the previous trigger.
        self.tooltip_trigger_watch = Some(cx.spawn(async move |state, cx| {
            // Nothing is ever sent: this ends when the trigger drops the channel.
            _ = removed.recv().await;
            _ = state.update(cx, |state, cx| {
                state.tooltip_hovered_trigger = None;
                state
                    .tooltip_overlay
                    .update(cx, |overlay, cx| overlay.hide(cx));
            });
        }));
    }

    /// Keeps the tooltip of the trigger at `bounds` dismissed until the
    /// pointer moves outside them.
    pub(crate) fn press_tooltip_trigger(bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        Self::try_update(window, cx, |state, _, cx| {
            state.tooltip_pressed_trigger = Some(bounds);
            cx.notify();
        });
    }

    pub(crate) fn is_tooltip_trigger_pressed(
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &App,
    ) -> bool {
        Self::try_read(window, cx)
            .is_some_and(|state| state.tooltip_pressed_trigger == Some(bounds))
    }

    /// Ends the press on the first pointer move outside the trigger. It is
    /// window-level because a removed or moved trigger never reports a
    /// hover-leave.
    fn tooltip_press_listener(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let bounds = self.tooltip_pressed_trigger?;
        let state = cx.entity().downgrade();
        Some(canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || bounds.contains(&event.position) {
                        return;
                    }
                    _ = state.update(cx, |state, cx| {
                        if state.tooltip_pressed_trigger == Some(bounds) {
                            state.tooltip_pressed_trigger = None;
                            cx.notify();
                        }
                    });
                });
            },
        ))
    }

    /// Get the fallback native-menu overlay entity for this window.
    pub(crate) fn input_menu_overlay(
        window: &Window,
        cx: &App,
    ) -> Option<Entity<InputMenuOverlay>> {
        let root = Self::entity(window, cx)?;
        Some(root.read(cx).input_menu_overlay.clone())
    }
}

impl guiraffe_core::root::RootPlugin for WindowState {
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_rem_size(cx.theme().fonts.ui_size);
    }

    fn style(&self, surface: &mut gpui::Stateful<gpui::Div>, window: &mut Window, cx: &mut App) {
        use gpui::Refineable as _;
        // The surface's background must follow the window's rounded corners.
        let radii = window_corner_radii(window, cx);
        surface.style().refine(
            &gpui::StyleRefinement::default()
                .font_family(cx.theme().fonts.ui.clone())
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .rounded_tl(radii.top_left)
                .rounded_tr(radii.top_right)
                .rounded_bl(radii.bottom_left)
                .rounded_br(radii.bottom_right),
        );
    }

    fn decorate(
        &self,
        surface: gpui::AnyElement,
        _root: &guiraffe_core::root::Root,
        _window: &mut Window,
        _cx: &mut App,
    ) -> impl IntoElement {
        window_border().child(surface)
    }
}

impl Render for WindowState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .child(self.touch_selection_overlay.clone())
            .child(self.tooltip_overlay.clone())
            .children(self.tooltip_press_listener(cx))
            .child(self.input_menu_overlay.clone())
    }
}
