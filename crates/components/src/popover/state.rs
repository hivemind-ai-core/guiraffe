use std::{cell::RefCell, rc::Rc};

use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, IntoElement, KeyBinding,
    Render, Subscription, Window, div,
};

use guiraffe_text::actions::{Cancel, Confirm};
use guiraffe_text::{DeferredPopover, GlobalState, OverlayNode};

pub(super) const CONTEXT: &str = "GrPopover";
pub(super) const CONTENT_CONTEXT: &str = "GrPopoverContent";

pub(crate) fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT), os),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT), os),
        KeyBinding::new("space", Confirm { secondary: false }, Some(CONTEXT), os),
        KeyBinding::new("escape", Cancel, Some(CONTENT_CONTEXT), os),
        // The content is still a descendant of the trigger's dispatch node.
        // Leave activation to its controls, not the trigger or an outer dialog.
        // More deeply scoped input bindings retain precedence.
        KeyBinding::new("enter", gpui::NoAction, Some(CONTENT_CONTEXT), os),
        KeyBinding::new("space", gpui::NoAction, Some(CONTENT_CONTEXT), os),
    ]);
}

pub(super) type OpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A popover's open state and focus, passed to its content builder: dismissal, focus
/// capture and restoration, and its place among the window's overlays.
pub struct PopoverState {
    focus_handle: FocusHandle,
    tracked_focus_handle: Option<FocusHandle>,
    previous_focus_handle: Option<FocusHandle>,
    open: bool,
    on_open_change: Option<OpenChangeHandler>,
    dismiss_subscription: Option<Subscription>,
    /// Held while open, so that a state collected without being closed — this
    /// lives in element state — takes its registration with it.
    deferred_context: Option<DeferredPopover>,
    /// Its place in the window's overlay stack while open, so presses on overlays opened from
    /// its content (lists, menus, nested popovers) count as inside it.
    pub(super) overlay: Option<OverlayNode>,
    /// Registered on the trigger's dispatch node each frame, never focused: where the popover
    /// was opened from, so an enclosing overlay is found whatever holds focus.
    pub(super) trigger_node: FocusHandle,
    /// The focused handle when it was inside the open popover at its last render. A host that
    /// unmounts the popover while open gets focus back only if it is still there (#284).
    pub(super) focus_inside: Rc<RefCell<Option<FocusHandle>>>,
    /// The release observer that restores focus when the popover is unmounted while open.
    watching_release: bool,
}

impl PopoverState {
    pub(crate) fn new(default_open: bool, cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            tracked_focus_handle: None,
            previous_focus_handle: None,
            open: default_open,
            on_open_change: None,
            dismiss_subscription: None,
            deferred_context: None,
            overlay: None,
            trigger_node: cx.focus_handle(),
            focus_inside: Rc::default(),
            watching_release: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.toggle_open(window, cx);
        }
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            self.toggle_open(window, cx);
        }
    }

    pub(crate) fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        self.deferred_context = open.then(|| GlobalState::register_deferred_popover(cx));
        if !open {
            self.overlay = None;
        }
    }

    pub(crate) fn sync_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.transition_to(open, false, window, cx);
    }

    pub(crate) fn toggle_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.transition_to(!self.open, true, window, cx);
    }

    fn transition_to(
        &mut self,
        opening: bool,
        announce: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open == opening {
            return;
        }
        if opening {
            self.watch_release(window, cx);
            self.previous_focus_handle = window.focused(cx);
            // Before it takes focus: its parent is the overlay the focus is in now. Its own
            // handle is the one its content tracks, so overlays opened inside it find it.
            self.overlay = Some(OverlayNode::open(
                &self.focus_handle,
                Some(&self.trigger_node),
                window,
                cx,
            ));
        }
        self.set_open(opening, cx);

        if self.open {
            // Weak: the subscription is stored on this state, so a strong
            // handle would keep the state, and its deferred-popover
            // registration, alive after its trigger is gone.
            let state = cx.entity().downgrade();
            self.tracked_focus_handle
                .clone()
                .unwrap_or_else(|| self.focus_handle.clone())
                .focus(window, cx);

            self.dismiss_subscription =
                Some(
                    window.subscribe(&cx.entity(), cx, move |_, _: &DismissEvent, window, cx| {
                        _ = state.update(cx, |state, cx| state.dismiss(window, cx));
                        window.refresh();
                    }),
                );
        } else {
            self.dismiss_subscription = None;
            let previous = self.previous_focus_handle.take();
            if self.focus_handle.contains_focused(window, cx) {
                match previous {
                    Some(previous) => previous.focus(window, cx),
                    // Nothing had focus when the popover opened, so nothing has it now. Left
                    // alone, focus would stay on the closed popover's own handle, which is no
                    // longer in the tree.
                    None => window.blur(cx),
                }
            }
        }

        if announce && let Some(callback) = self.on_open_change.as_ref() {
            callback(&opening, window, cx);
        }
        cx.notify();
    }

    /// A controlled popover may be closed by its host simply not rendering it any more: its
    /// state is then released while open. Hand focus back as a close would, if it was inside.
    fn watch_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watching_release {
            return;
        }
        self.watching_release = true;
        window
            .observe_release(&cx.entity(), cx, |state: &mut PopoverState, window, cx| {
                if !state.open {
                    return;
                }
                // Live, as the close path checks: focus still in the popover (its last frame),
                // or still on the element that had it inside at the last render. A host that
                // moved focus elsewhere before unmounting keeps it there.
                let focused = window.focused(cx);
                let inside = state.focus_handle.contains_focused(window, cx)
                    || focused
                        .as_ref()
                        .is_some_and(|f| state.focus_inside.borrow().as_ref() == Some(f));
                if !inside {
                    return;
                }
                match state.previous_focus_handle.take() {
                    Some(previous) => previous.focus(window, cx),
                    None => window.blur(cx),
                }
            })
            .detach();
    }

    /// The focus the popover captured when it opened, which it restores when it closes. `None`
    /// while closed, or when nothing had focus at open.
    pub(crate) fn previous_focus(&self) -> Option<&FocusHandle> {
        self.previous_focus_handle.as_ref()
    }

    pub(crate) fn track_focus(&mut self, focus_handle: Option<FocusHandle>) {
        self.tracked_focus_handle = focus_handle;
    }

    pub(crate) fn set_on_open_change(&mut self, handler: Option<OpenChangeHandler>) {
        self.on_open_change = handler;
    }

    pub(crate) fn on_action_cancel(
        &mut self,
        _: &Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss(window, cx);
    }
}

impl Focusable for PopoverState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PopoverState {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl EventEmitter<DismissEvent> for PopoverState {}
