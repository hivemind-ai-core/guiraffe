//! Window-local overlay state: open modals, the drawer and the toasts.
use crate::modal::{ManagedModal, Modal, ModalAction, ModalClose, ModalFooter};
use crate::settings::ToastSettings;
use crate::{
    ConfirmResult,
    confirm::{self, ConfirmSender},
    drawer::ActiveDrawer,
    position::Side,
    stack::{Dismiss, OverlayId, OverlayKind, OverlayStack, Policy},
    toast::{JobProgress, Toast, ToastCard, ToastId, ToastList, ToastQueue},
};
use guiraffe_components::input::forget_focused_input;
use guiraffe_components::window_border::window_safe_insets;
use guiraffe_core::GuiraffeTheme;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::root::{Root, RootPlugin};
use guiraffe_gpui::ElementExt as _;
use guiraffe_gpui::prelude::FluentBuilder;
use guiraffe_gpui::{
    App, AppContext, Context, DefiniteLength, Entity, EntityId, InteractiveElement, IntoElement,
    ParentElement, Render, RenderOnce, Styled, Task, Window, div,
};
use guiraffe_text::{TextSelection, TextSelectionScopeId};
use std::{collections::HashMap, rc::Rc, time::Duration};

guiraffe_gpui::actions!(guiraffe_overlays, [IgnoreEscape]);
/// Prefer WeakEntity captures. Window-close cleanup releases even accidentally strong Root captures.
pub type ContextBuilder = Rc<dyn Fn(Modal, &mut Window, &mut App) -> Modal>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlayError {
    MissingRoot,
    NotTopmost,
    DrawerRequiresEmptyStack,
    UnknownContext,
}
impl std::fmt::Display for OverlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for OverlayError {}
/// State belongs to the window Root, and is destroyed with it (including pending confirms).
#[derive(Default)]
pub struct OverlayHost {
    stack: OverlayStack,
    confirms: HashMap<OverlayId, ConfirmSender>,
    dialogs: HashMap<OverlayId, Entity<ManagedModal>>,
    dialog_order: Vec<OverlayId>,
    drawer: Option<ActiveDrawer>,
    /// The drawn drawer's size, which toasts stay clear of.
    drawer_size: Option<DefiniteLength>,
    root_scope: Option<guiraffe_gpui::FocusHandle>,
    root_focus: Option<guiraffe_gpui::FocusHandle>,
    focus_chain: HashMap<
        OverlayId,
        (
            guiraffe_gpui::FocusHandle,
            Option<guiraffe_gpui::WeakFocusHandle>,
        ),
    >,
    contexts: HashMap<String, ContextBuilder>,
    toasts: ToastQueue,
    jobs: HashMap<ToastId, Entity<JobProgress>>,
    cards: HashMap<ToastId, Entity<ToastCard>>,
    toast_list: Option<Entity<ToastList>>,
    timer: Option<Task<()>>,
    next_document_toast: u64,
    requested_toast_limit: Option<usize>,
    /// The theme's limit when the toasts were last placed.
    toast_cap: usize,
    _window_closed: Option<guiraffe_gpui::Subscription>,
}
impl RootPlugin for OverlayHost {
    // Under the controls' own layer, so tooltips and input menus opened from an overlay cover it.
    const ORDER: i32 = -1;

    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        TextSelection::activate_scope(self.selection_scope(cx), window, cx);
    }

    fn decorate(
        &self,
        surface: guiraffe_gpui::AnyElement,
        _: &Root,
        _: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        let escape = self.stack.top().is_none_or(|e| e.policy.escape);
        div()
            .when_some(self.root_scope.as_ref(), |root, focus| {
                let focus = focus.clone();
                // Register the scope for containment checks without taking
                // pointer focus from the application content.
                root.on_children_prepainted(move |_, window, cx| {
                    window.set_focus_handle(&focus, cx);
                })
            })
            .size_full()
            .key_context(if escape {
                "GrModal"
            } else {
                "GrModalEscapeDisabled"
            })
            .on_action(|_: &IgnoreEscape, _, cx| cx.stop_propagation())
            .child(surface)
    }
}
impl OverlayHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = window.window_handle().window_id();
        let host = cx.weak_entity();
        let subscription = cx.on_window_closed(move |cx, closed| {
            if id == closed {
                let _ = host.update(cx, |host, _| {
                    host.contexts.clear();
                    host.dialogs.clear();
                    host.dialog_order.clear();
                    host.drawer = None;
                    host.focus_chain.clear();
                    host.confirms.clear();
                    host.cards.clear();
                    host.jobs.clear();
                    host.toasts.clear();
                    host.timer = None;
                });
            }
        });
        let toasts = cx.weak_entity();
        Self {
            toast_list: Some(cx.new(|_| ToastList::new(toasts))),
            root_scope: Some(cx.focus_handle()),
            root_focus: Some(cx.focus_handle()),
            _window_closed: Some(subscription),
            ..Self::default()
        }
    }
    pub fn entity(window: &Window, cx: &App) -> Result<Entity<Self>, OverlayError> {
        window
            .root::<Root>()
            .flatten()
            .and_then(|r| r.read(cx).plugin::<Self>())
            .ok_or(OverlayError::MissingRoot)
    }
    pub(crate) fn refresh_document_modal(window: &Window, cx: &mut App, id: OverlayId) {
        if let Ok(host) = Self::entity(window, cx) {
            let dialog = host.read(cx).dialogs.get(&id).cloned();
            if let Some(dialog) = dialog {
                dialog.update(cx, |_, cx| cx.notify());
            }
        }
    }

    pub(crate) fn allocate_document_toast(
        window: &Window,
        cx: &mut App,
    ) -> Result<ToastId, OverlayError> {
        let host = Self::entity(window, cx)?;
        Ok(host.update(cx, |host, _| {
            loop {
                let id = ToastId(u64::MAX - host.next_document_toast);
                host.next_document_toast = host.next_document_toast.wrapping_add(1);
                if !host
                    .toasts
                    .visible()
                    .iter()
                    .chain(host.toasts.queued())
                    .any(|toast| toast.id == id)
                {
                    break id;
                }
            }
        }))
    }

    pub fn stack(&self) -> &OverlayStack {
        &self.stack
    }
    pub fn toasts(&self) -> &ToastQueue {
        &self.toasts
    }
    /// The scope of the topmost overlay, which confines text selection to it.
    fn selection_scope(&self, cx: &App) -> TextSelectionScopeId {
        let Some(top) = self.stack.top() else {
            return TextSelectionScopeId::default();
        };
        let modal = self.dialogs.get(&top.id);
        let drawer = self.drawer.as_ref().filter(|drawer| drawer.id == top.id);
        modal
            .map(|modal| modal.read(cx).selection_scope)
            .or(drawer.map(|drawer| drawer.selection_scope))
            .unwrap_or_default()
    }
    pub(crate) fn settled(window: &mut Window, cx: &mut App, id: OverlayId, result: bool) {
        if let Ok(host) = Self::entity(window, cx) {
            Self::settle_entity(&host, window, cx, id, result);
        }
    }
    pub(crate) fn settle_entity(
        entity: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
        id: OverlayId,
        result: bool,
    ) {
        entity.update(cx, |host, cx| {
            if !host.stack.dismiss(id, Dismiss::Programmatic) {
                return;
            }
            if let Some(sender) = host.confirms.remove(&id) {
                sender.resolve(result);
            }
            if let Some((focus, previous)) = host.focus_chain.remove(&id) {
                let owns_focus = focus.contains_focused(window, cx)
                    || window.focused(cx).as_ref() == Some(&focus);
                for (_, prior) in host.focus_chain.values_mut() {
                    if prior
                        .as_ref()
                        .and_then(|p| p.upgrade())
                        .is_some_and(|prior| prior == focus || focus.contains(&prior, window))
                    {
                        *prior = previous.clone();
                    }
                }
                if owns_focus {
                    forget_focused_input(window, cx);
                    let restore = host.restore_target(previous, window);
                    if let Some(restore) = restore {
                        window.focus(&restore, cx);
                    }
                }
            }
            if host.drawer.as_ref().is_some_and(|drawer| drawer.id == id) {
                host.drawer = None;
                host.drawer_size = None;
            } else if let Some(dialog) = host.dialogs.get(&id) {
                dialog.update(cx, |dialog, cx| dialog.close(cx));
            }
            TextSelection::clear(window, cx);
            cx.notify();
        });
    }
    fn restore_target(
        &self,
        previous: Option<guiraffe_gpui::WeakFocusHandle>,
        window: &Window,
    ) -> Option<guiraffe_gpui::FocusHandle> {
        let outer = self
            .stack
            .top()
            .and_then(|entry| self.focus_chain.get(&entry.id))
            .map(|(focus, _)| focus);
        let scope = outer.or(self.root_scope.as_ref())?;
        previous
            .and_then(|focus| focus.upgrade())
            .filter(|focus| focus == scope || scope.contains(focus, window))
            .or_else(|| outer.or(self.root_focus.as_ref()).cloned())
    }

    pub(crate) fn release_modal(&mut self, id: OverlayId, cx: &mut Context<Self>) {
        if self.dialogs.remove(&id).is_some() {
            self.dialog_order.retain(|entry| *entry != id);
            cx.notify();
        }
    }
    /// Close an overlay by ID, whatever is above it.
    pub fn close(window: &mut Window, cx: &mut App, id: OverlayId) -> Result<(), OverlayError> {
        let host = Self::entity(window, cx)?;
        if !host.read(cx).stack.entries().iter().any(|e| e.id == id) {
            return Err(OverlayError::NotTopmost);
        }
        Self::settle_entity(&host, window, cx, id, false);
        Ok(())
    }
    pub fn close_all(window: &mut Window, cx: &mut App) -> Result<(), OverlayError> {
        loop {
            let host = Self::entity(window, cx)?;
            let id = host.read(cx).stack.top().map(|e| e.id);
            let Some(id) = id else { return Ok(()) };
            Self::close(window, cx, id)?;
        }
    }
    pub fn open(
        window: &mut Window,
        cx: &mut App,
        policy: Policy,
        build: impl Fn(Modal, &mut Window, &mut App) -> Modal + 'static,
    ) -> Result<OverlayId, OverlayError> {
        Self::open_inner(window, cx, policy, OverlayKind::Modal, None, build)
    }
    pub(crate) fn open_inner(
        window: &mut Window,
        cx: &mut App,
        policy: Policy,
        kind: OverlayKind,
        sender: Option<ConfirmSender>,
        build: impl Fn(Modal, &mut Window, &mut App) -> Modal + 'static,
    ) -> Result<OverlayId, OverlayError> {
        Self::open_layer(
            window,
            cx,
            policy,
            kind,
            sender,
            guiraffe_motion::TransitionKind::Fade,
            build,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_layer(
        window: &mut Window,
        cx: &mut App,
        policy: Policy,
        kind: OverlayKind,
        sender: Option<ConfirmSender>,
        transition: guiraffe_motion::TransitionKind,
        build: impl Fn(Modal, &mut Window, &mut App) -> Modal + 'static,
    ) -> Result<OverlayId, OverlayError> {
        let host = Self::entity(window, cx)?;
        let id = host.update(cx, |host, cx| {
            let id = host.stack.push(kind, policy);
            if let Some(sender) = sender {
                host.confirms.insert(id, sender);
            }
            cx.notify();
            id
        });
        let previous = window.focused(cx).map(|focus| focus.downgrade());
        let builder = Rc::new(move |dialog: Modal, window: &mut Window, cx: &mut App| {
            build(dialog, window, cx)
                .keyboard(policy.escape)
                .overlay_closable(policy.outside)
        });
        let weak = host.downgrade();
        let dialog = cx.new(|cx| ManagedModal::new(id, weak, builder, transition, window, cx));
        let focus = dialog.read(cx).focus.clone();
        host.update(cx, |host, cx| {
            host.focus_chain.insert(id, (focus, previous));
            host.dialogs.insert(id, dialog);
            host.dialog_order.push(id);
            cx.notify();
        });
        // What was selected behind the modal must not stay selected under it.
        TextSelection::clear(window, cx);
        Ok(id)
    }
    pub(crate) fn open_drawer(
        window: &mut Window,
        cx: &mut App,
        policy: Policy,
        drawer: impl FnOnce(OverlayId, guiraffe_gpui::FocusHandle) -> ActiveDrawer,
    ) -> Result<OverlayId, OverlayError> {
        let host = Self::entity(window, cx)?;
        if !host.read(cx).stack.entries().is_empty() {
            return Err(OverlayError::DrawerRequiresEmptyStack);
        }
        let previous = window.focused(cx).map(|focus| focus.downgrade());
        let focus = cx.focus_handle();
        let id = host.update(cx, |host, cx| {
            let id = host.stack.push(OverlayKind::Drawer, policy);
            host.drawer = Some(drawer(id, focus.clone()));
            host.focus_chain.insert(id, (focus.clone(), previous));
            cx.notify();
            id
        });
        focus.focus(window, cx);
        TextSelection::clear(window, cx);
        Ok(id)
    }
    pub fn confirm(
        window: &mut Window,
        cx: &mut App,
        title: impl Into<guiraffe_gpui::SharedString>,
        message: impl Into<guiraffe_gpui::SharedString>,
    ) -> Result<(OverlayId, ConfirmResult), OverlayError> {
        let (sender, result) = confirm::channel();
        let identity = Rc::new(std::cell::Cell::new(None));
        let callback_id = identity.clone();
        let title = title.into();
        let message = message.into();
        let id = Self::open_inner(
            window,
            cx,
            Policy {
                outside: false,
                ..Default::default()
            },
            OverlayKind::Modal,
            Some(sender),
            move |dialog, _, _| {
                dialog
                    .alert()
                    .title(title.clone())
                    .content({
                        let message = message.clone();
                        move |content, _, _| content.child(message.clone())
                    })
                    .footer(
                        ModalFooter::new()
                            .child(ModalClose::new().trigger(|button| button.label("Cancel")))
                            .child(
                                ModalAction::new().child(
                                    guiraffe_components::button::Button::new("ok")
                                        .with_size(guiraffe_core::props::Size::Medium)
                                        .label("OK"),
                                ),
                            ),
                    )
                    .on_ok({
                        let callback_id = callback_id.clone();
                        move |_, window, cx| {
                            if let Ok(host) = Self::entity(window, cx) {
                                host.update(cx, |host, _| {
                                    if let Some(id) = callback_id.get()
                                        && let Some(sender) = host.confirms.get(&id)
                                    {
                                        sender.resolve(true);
                                    }
                                });
                            }
                            true
                        }
                    })
            },
        )?;
        identity.set(Some(id));
        Ok((id, result))
    }
    pub fn register_context(
        window: &mut Window,
        cx: &mut App,
        name: impl Into<String>,
        build: ContextBuilder,
    ) -> Result<(), OverlayError> {
        Self::entity(window, cx)?.update(cx, |host, _| {
            host.contexts.insert(name.into(), build);
        });
        Ok(())
    }
    /// Remove a named builder. Already open overlays keep their own lifetime.
    pub fn remove_context(
        window: &mut Window,
        cx: &mut App,
        name: &str,
    ) -> Result<bool, OverlayError> {
        Ok(Self::entity(window, cx)?.update(cx, |host, _| host.contexts.remove(name).is_some()))
    }

    pub fn open_context(
        window: &mut Window,
        cx: &mut App,
        name: &str,
        policy: Policy,
    ) -> Result<OverlayId, OverlayError> {
        let host = Self::entity(window, cx)?;
        let build = host
            .read(cx)
            .contexts
            .get(name)
            .cloned()
            .ok_or(OverlayError::UnknownContext)?;
        Self::open(window, cx, policy, move |dialog, window, cx| {
            build(dialog, window, cx)
        })
    }
    /// Push or replace a toast. A single cancellable per-window timer services all visible cards.
    pub fn notify(window: &mut Window, cx: &mut App, toast: Toast) -> Result<(), OverlayError> {
        Self::show_toast(window, cx, toast, None)
    }

    pub(crate) fn show_toast(
        window: &mut Window,
        cx: &mut App,
        mut toast: Toast,
        percent: Option<f32>,
    ) -> Result<(), OverlayError> {
        let host = Self::entity(window, cx)?;
        host.update(cx, |host, cx| {
            if let Some(percent) = percent {
                toast.auto_close = None;
                let job = cx.new(|_| JobProgress {
                    percent,
                    label: toast.message.clone().into(),
                });
                host.jobs.insert(toast.id, job);
            } else {
                host.jobs.remove(&toast.id);
            }
            host.toasts.push(toast);
            host.sync_cards(window, cx);
        });
        Ok(())
    }
    pub(crate) fn job(&self, id: ToastId) -> Option<Entity<JobProgress>> {
        self.jobs.get(&id).cloned()
    }
    pub fn dismiss_toast(
        window: &mut Window,
        cx: &mut App,
        id: ToastId,
    ) -> Result<(), OverlayError> {
        Self::entity(window, cx)?.update(cx, |host, cx| {
            host.jobs.remove(&id);
            host.toasts.remove(id);
            host.sync_cards(window, cx);
        });
        Ok(())
    }
    pub fn toast_limit(
        window: &mut Window,
        cx: &mut App,
        limit: usize,
    ) -> Result<(), OverlayError> {
        Self::entity(window, cx)?.update(cx, |host, cx| {
            host.requested_toast_limit = Some(limit);
            host.sync_cards(window, cx);
        });
        Ok(())
    }
    pub fn clear_toasts(window: &mut Window, cx: &mut App) -> Result<(), OverlayError> {
        Self::entity(window, cx)?.update(cx, |host, cx| {
            host.jobs.clear();
            host.toasts.clear();
            host.sync_cards(window, cx);
            cx.notify();
        });
        Ok(())
    }
    fn ensure_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .toasts
            .visible()
            .iter()
            .any(|t| t.auto_close.is_some() && !t.paused)
        {
            self.timer = None;
            return;
        }
        if self.timer.is_some() {
            return;
        }
        self.timer = Some(cx.spawn_in(window, async move |weak, cx| {
            let mut last = cx.background_executor().now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let now = cx.background_executor().now();
                let delta = now.saturating_duration_since(last);
                last = now;
                let Ok(active) = weak.update_in(cx, |host, window, cx| {
                    // A reader inside the stack keeps the toasts from leaving.
                    if !host.toast_list(|list| list.is_focused(), cx) {
                        host.toasts.advance(delta);
                    }
                    host.sync_cards(window, cx);
                    host.toasts
                        .visible()
                        .iter()
                        .any(|t| t.auto_close.is_some() && !t.paused)
                }) else {
                    break;
                };
                if !active {
                    let _ = weak.update(cx, |host, _| host.timer = None);
                    break;
                }
            }
        }));
    }
    fn toast_list(&self, read: impl FnOnce(&ToastList) -> bool, cx: &App) -> bool {
        self.toast_list
            .as_ref()
            .is_some_and(|list| read(list.read(cx)))
    }
    pub(crate) fn pause_toast(
        &mut self,
        id: ToastId,
        paused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toasts.pause(id, paused);
        self.ensure_timer(window, cx);
    }
    /// The user dismissed a toast on its card. An exiting card no longer speaks for its id.
    pub(crate) fn toast_dismissed(
        &mut self,
        id: ToastId,
        card: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cards.get(&id).is_some_and(|c| c.entity_id() == card) {
            self.jobs.remove(&id);
            self.toasts.remove(id);
            self.sync_cards(window, cx);
        }
    }
    /// Make the mounted cards match the queue.
    fn sync_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.toast_list.clone() else {
            return;
        };
        self.toast_cap = ToastSettings::global(cx).max_items;
        self.toasts
            .set_limit(self.requested_toast_limit.unwrap_or(5).min(self.toast_cap));
        let visible = self.toasts.visible();
        self.cards.retain(|id, _| {
            let keep = visible.iter().any(|toast| toast.id == *id);
            if !keep {
                list.update(cx, |list, cx| list.close(*id, window, cx));
            }
            keep
        });
        for toast in visible {
            let job = self.job(toast.id);
            if let Some(card) = self.cards.get(&toast.id) {
                if card.read(cx).toast != *toast || card.read(cx).job != job {
                    card.update(cx, |card, cx| card.sync(toast, job, cx));
                }
            } else {
                let card = list.update(cx, |list, cx| list.push(toast.clone(), job, window, cx));
                self.cards.insert(toast.id, card);
            }
        }
        self.ensure_timer(window, cx);
    }
}
impl Render for OverlayHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.toast_cap != ToastSettings::global(cx).max_items {
            cx.defer_in(window, Self::sync_cards);
        }
        div()
            .absolute()
            .inset_0()
            // The fallback is inside the Root so its Tab actions still apply.
            .children(
                self.root_focus
                    .as_ref()
                    .map(|focus| div().absolute().size_0().track_focus(focus)),
            )
            .child(EdgeLayers { host: cx.entity() })
            .children(
                self.dialog_order
                    .iter()
                    .filter_map(|id| self.dialogs.get(id).cloned()),
            )
    }
}
/// The drawer and the toasts. An element of its own, so the drawer's builder runs while the
/// host is free to read.
#[derive(IntoElement)]
struct EdgeLayers {
    host: Entity<OverlayHost>,
}
impl RenderOnce for EdgeLayers {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let host = self.host.read(cx);
        let (drawer, list) = (host.drawer.clone(), host.toast_list.clone());
        let covered = drawer.as_ref().map(|d| d.side).zip(host.drawer_size);
        let drawer = drawer.map(|drawer| {
            let panel = drawer.panel(window, cx);
            let size = panel.size;
            div().relative().child(panel).on_prepaint(move |_, _, cx| {
                self.host
                    .update(cx, |host, _| host.drawer_size = Some(size));
            })
        });
        // Toasts keep out from under the system bars and the on-screen keyboard.
        let safe = window_safe_insets(window);
        let toasts = div()
            .absolute()
            .top(safe.top)
            .right(safe.right)
            .bottom(safe.bottom)
            .left(safe.left)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .when_some(covered, |this, (side, size)| match side {
                        Side::Top => this.mt(size),
                        Side::Right => this.mr(size),
                        Side::Bottom => this.mb(size),
                        Side::Left => this.ml(size),
                    })
                    .children(list),
            );
        div().absolute().inset_0().children(drawer).child(toasts)
    }
}
/// Initialize Kit, theme and the window-local overlay plugin before opening windows.
struct Initialized;
impl guiraffe_gpui::Global for Initialized {}
pub fn init(cx: &mut App) {
    if cx.has_global::<Initialized>() {
        return;
    }
    let theme = cx.try_global::<GuiraffeTheme>().cloned();
    guiraffe_components::init(cx);
    if let Some(theme) = theme {
        guiraffe_core::apply(theme, cx);
    } else {
        guiraffe_components::init(cx);
    }
    crate::modal::init(cx);
    crate::drawer::init(cx);
    Root::register_plugin::<OverlayHost>(cx, OverlayHost::new);
    let os = cx.platform_info().os;
    cx.bind_default_keys([guiraffe_gpui::KeyBinding::new(
        "escape",
        IgnoreEscape,
        Some("GrModalEscapeDisabled > Sheet"),
        os,
    )]);
    guiraffe_motion::init(cx);
    crate::spotlight::init(cx);
    crate::data_ui::register(cx);
    crate::document_services::register(cx);
    crate::kit_surfaces::register(cx);
    crate::spotlight::document::register(cx);
    cx.set_global(Initialized);
}
/// Build this Root inside `WindowManager::open` to keep its typed window handle.
pub fn root(
    view: impl Into<guiraffe_gpui::AnyView>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Root> {
    match view.into().downcast::<Root>() {
        Ok(root) => root,
        Err(view) => {
            let cached = cx.new(|_| CachedContent { view });
            cx.new(|cx| Root::new(cached, window, cx))
        }
    }
}

struct CachedContent {
    view: guiraffe_gpui::AnyView,
}
impl Render for CachedContent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.view
            .clone()
            .cached(guiraffe_gpui::StyleRefinement::default().size_full())
    }
}
#[cfg(test)]
mod review_tests {
    use super::*;
    use guiraffe_gpui::TestAppContext;
    use std::cell::Cell;
    #[guiraffe_gpui::test]
    fn review_6_paused_toasts_stop_timer(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        cx.update_window(handle.into(), |_, window, cx| {
            OverlayHost::notify(window, cx, Toast::new(ToastId(1), "timer")).expect("toast");
            OverlayHost::entity(window, cx)
                .expect("host")
                .update(cx, |host, cx| {
                    host.toasts.pause(ToastId(1), true);
                    host.ensure_timer(window, cx);
                    assert!(
                        host.timer.is_none(),
                        "all-paused work must have no wakeup task"
                    );
                });
        })
        .expect("window");
    }
    #[guiraffe_gpui::test]
    fn review_7_clean_notifies_observers(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        let changes = Rc::new(Cell::new(0));
        let observed = changes.clone();
        let subscription = cx
            .update_window(handle.into(), |_, window, cx| {
                OverlayHost::notify(window, cx, Toast::new(ToastId(1), "one")).expect("toast");
                let host = OverlayHost::entity(window, cx).expect("host");
                cx.observe(&host, move |_, _| observed.set(observed.get() + 1))
            })
            .expect("observe");
        cx.update_window(handle.into(), |_, window, cx| {
            OverlayHost::clear_toasts(window, cx).expect("clear")
        })
        .expect("window");
        assert!(
            changes.get() > 0,
            "clean must notify interested overlay observers"
        );
        drop(subscription);
    }
    #[guiraffe_gpui::test]
    fn job_progress_keeps_the_same_card_and_starts_a_timer_only_on_completion(
        cx: &mut TestAppContext,
    ) {
        use crate::notifications;
        use guiraffe_gpui::test::TestWindowExt;
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        let id = ToastId(7);
        let (host, card) = cx
            .update_window(handle.into(), |_, window, cx| {
                let host = OverlayHost::entity(window, cx).expect("host");
                notifications::set_limit(window, cx, 1).expect("limit");
                notifications::show(window, cx, Toast::new(ToastId(1), "First")).expect("show");
                notifications::show_progress(window, cx, Toast::new(id, "Uploading"), 0.)
                    .expect("job");
                assert!(notifications::set_progress(window, cx, id, 42.).expect("queued update"));
                notifications::hide(window, cx, ToastId(1)).expect("promote");
                window.render_frame(cx);
                let card = host.read(cx).cards[&id].clone();
                assert_eq!(
                    card.read(cx)
                        .job
                        .as_ref()
                        .expect("promoted")
                        .read(cx)
                        .percent,
                    42.
                );
                assert!(host.read(cx).timer.is_none());
                (host, card)
            })
            .expect("window");
        cx.run_until_parked();
        cx.background_executor.advance_clock(Duration::from_secs(8));
        cx.run_until_parked();
        let changes = Rc::new(Cell::new(0));
        let observed = changes.clone();
        let _watch =
            cx.update(|cx| cx.observe(&card, move |_, _| observed.set(observed.get() + 1)));
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let bar = window.find("toast-job-progress");
            assert_eq!(bar.role(), Some(guiraffe_gpui::Role::ProgressIndicator));
            assert_eq!(bar.label(), Some("Uploading"));
            let position = window.find(("guiraffe-toast", id.0)).bounds();
            for value in [53., 60., 90., 100.] {
                assert!(notifications::set_progress(window, cx, id, value).expect("job update"));
                window.render_frame(cx);
                assert_eq!(window.find(("guiraffe-toast", id.0)).bounds(), position);
                assert_eq!(
                    card.read(cx).job.as_ref().expect("job").read(cx).percent,
                    value
                );
            }
            assert_eq!(host.read(cx).cards[&id], card);
            assert!(host.read(cx).timer.is_none());
        })
        .expect("updates");
        assert_eq!(
            changes.get(),
            0,
            "progress must not notify the message card"
        );
        cx.update_window(handle.into(), |_, window, cx| {
            notifications::update(window, cx, Toast::new(id, "Uploaded")).expect("finish");
            window.render_frame(cx);
            assert_eq!(host.read(cx).cards[&id], card);
            assert!(window.try_find("toast-job-progress").is_none());
            assert_eq!(card.read(cx).toast.progress(), Some(1.));
            assert!(host.read(cx).timer.is_some());
            assert!(!notifications::set_progress(window, cx, id, 85.).expect("late update"));
            notifications::show_progress(window, cx, Toast::new(id, "Again"), 0.).expect("job");
            notifications::hide(window, cx, id).expect("dismiss");
            assert!(!notifications::set_progress(window, cx, id, 90.).expect("dismissed job"));
        })
        .expect("finish");
    }

    #[guiraffe_gpui::test]
    fn an_update_keeps_the_toast_card(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        cx.update_window(handle.into(), |_, window, cx| {
            for id in [1, 2] {
                OverlayHost::notify(window, cx, Toast::new(ToastId(id), "old")).expect("toast");
            }
            let host = OverlayHost::entity(window, cx).expect("host");
            let card = host.read(cx).cards[&ToastId(1)].clone();
            OverlayHost::notify(window, cx, Toast::new(ToastId(1), "new")).expect("update");
            let host = host.read(cx);
            assert_eq!(host.cards[&ToastId(1)], card);
            assert_eq!(card.read(cx).toast.message, "new");
            let order: Vec<_> = host
                .toasts
                .visible()
                .iter()
                .map(|toast| toast.id.0)
                .collect();
            assert_eq!(order, [1, 2]);
        })
        .expect("window");
    }
    #[guiraffe_gpui::test]
    fn removed_contexts_release_builders_under_churn(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let builder: ContextBuilder = Rc::new(|dialog, _, _| dialog);
            OverlayHost::register_context(window, cx, "keep", builder.clone())
                .expect("register persistent context");
            for id in 0..1024 {
                let name = format!("temporary-{id}");
                OverlayHost::register_context(window, cx, &name, builder.clone())
                    .expect("register temporary context");
                assert!(
                    OverlayHost::remove_context(window, cx, &name)
                        .expect("remove temporary context")
                );
            }
            let host = OverlayHost::entity(window, cx).expect("overlay host");
            assert_eq!(host.read(cx).contexts.len(), 1);
            assert_eq!(Rc::strong_count(&builder), 2);
        })
        .expect("test window");
    }

    #[guiraffe_gpui::test]
    fn window_close_releases_toasts_even_when_host_handle_survives(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        let host = cx
            .update_window(handle.into(), |_, window, cx| {
                let host = OverlayHost::entity(window, cx).expect("host");
                host.update(cx, |host, _| {
                    host.toasts.set_limit(0);
                    for id in 0..1_000 {
                        host.toasts
                            .push(Toast::new(ToastId(id), "queued payload".repeat(128)));
                    }
                    assert_eq!(host.toasts.queued().len(), 1_000);
                });
                window.remove_window();
                host
            })
            .expect("close");
        cx.run_until_parked();
        cx.update(|cx| {
            let host = host.read(cx);
            assert!(host.toasts.visible().is_empty());
            assert_eq!(host.toasts.queued().capacity(), 0);
        });
    }

    #[guiraffe_gpui::test]
    fn review_12_window_close_breaks_context_root_cycle(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = crate::gpui_tests::open(cx);
        let weak = cx
            .update_window(handle.into(), |_, window, cx| {
                let root = window.root::<Root>().flatten().expect("root");
                OverlayHost::register_context(
                    window,
                    cx,
                    "cycle",
                    Rc::new(move |dialog, _, _| {
                        let _ = &root;
                        dialog
                    }),
                )
                .expect("register");
                OverlayHost::entity(window, cx).expect("host").downgrade()
            })
            .expect("window");
        cx.update_window(handle.into(), |_, window, _| window.remove_window())
            .expect("close");
        cx.run_until_parked();
        assert!(
            weak.upgrade().is_none(),
            "window close must release a strongly captured Root"
        );
    }
}
