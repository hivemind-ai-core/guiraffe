//! Modals: the [`Modal`] builder, its parts, and the entity that keeps one open.
mod anchor;
mod parts;
#[cfg(test)]
mod selection_tests;
mod surface;

pub use parts::{
    ModalAction, ModalClose, ModalContent, ModalDescription, ModalFooter, ModalHeader, ModalTitle,
};
pub(crate) use surface::init;

use crate::{OverlayHost, stack::OverlayId};
use guiraffe_components::kit::StyledExt;
use guiraffe_components::kit::base::{
    TestSupportExt, TextSelectionScopeExt as _, TextSelectionScopeId,
};
use guiraffe_core::{GuiraffeTheme, Size};
use guiraffe_gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, Role, StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};
use guiraffe_motion::{
    MotionPrefs, Presence, Transition, TransitionKind, framed, sample_presence, set_presence,
};
use std::rc::Rc;
use surface::ModalSurface;
type Decision = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) -> bool>;
type Closed = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Content = Rc<dyn Fn(ModalContent, &mut Window, &mut App) -> ModalContent>;
pub(crate) type Builder = Rc<dyn Fn(Modal, &mut Window, &mut App) -> Modal>;
/// Describes a modal opened with [`OverlayHost::open`]. The builder runs again whenever the
/// modal redraws, so create entities before opening it, not inside the builder.
pub struct Modal {
    title: Option<AnyElement>,
    content: Option<Content>,
    children: Vec<AnyElement>,
    footer: Option<AnyElement>,
    style: StyleRefinement,
    keyboard: bool,
    outside: bool,
    overlay: bool,
    close_button: bool,
    width: guiraffe_gpui::Pixels,
    top: Option<guiraffe_gpui::Pixels>,
    label: Option<guiraffe_gpui::SharedString>,
    alert: bool,
    on_ok: Decision,
    on_cancel: Decision,
    on_close: Closed,
}
impl Modal {
    pub fn new(cx: &App) -> Self {
        let theme = GuiraffeTheme::global(cx);
        let surface = theme.surfaces();
        Self {
            title: None,
            content: None,
            children: Vec::new(),
            footer: None,
            style: StyleRefinement::default()
                .bg(surface.surface.to_hsla())
                .text_color(surface.text.to_hsla())
                .rounded(px(theme.default_radius.radius()))
                .p(px(Size::Md.spacing())),
            keyboard: true,
            outside: true,
            overlay: true,
            close_button: true,
            width: px(Size::Xs.container_width()),
            top: None,
            label: None,
            alert: false,
            on_ok: Rc::new(|_, _, _| true),
            on_cancel: Rc::new(|_, _, _| true),
            on_close: Rc::new(|_, _, _| {}),
        }
    }
    pub fn title(mut self, title: impl IntoElement) -> Self {
        self.title = Some(title.into_any_element());
        self
    }
    pub fn content(
        mut self,
        build: impl Fn(ModalContent, &mut Window, &mut App) -> ModalContent + 'static,
    ) -> Self {
        self.content = Some(Rc::new(build));
        self
    }
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
    pub fn keyboard(mut self, enabled: bool) -> Self {
        self.keyboard = enabled;
        self
    }
    pub fn overlay_closable(mut self, enabled: bool) -> Self {
        self.outside = enabled;
        self
    }
    pub fn overlay(mut self, enabled: bool) -> Self {
        self.overlay = enabled;
        self
    }
    pub fn close_button(mut self, enabled: bool) -> Self {
        self.close_button = enabled;
        self
    }
    pub fn width(mut self, width: impl Into<guiraffe_gpui::Pixels>) -> Self {
        self.width = width.into();
        self
    }
    pub fn w(self, width: impl Into<guiraffe_gpui::Pixels>) -> Self {
        self.width(width)
    }
    /// Anchor the surface this far below the top of the window instead of centering it
    /// (command bars sit in the upper third so results grow downward).
    pub fn offset_top(mut self, top: impl Into<guiraffe_gpui::Pixels>) -> Self {
        self.top = Some(top.into());
        self
    }
    /// Accessible name of the dialog (a visible title is preferred when there is one).
    pub fn accessibility_label(mut self, label: impl Into<guiraffe_gpui::SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Announce the modal as an alert: a message that needs an answer before work goes on.
    pub fn alert(mut self) -> Self {
        self.alert = true;
        self
    }
    pub fn on_ok(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_ok = Rc::new(handler);
        self
    }
    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_cancel = Rc::new(handler);
        self
    }
    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Rc::new(handler);
        self
    }
}
impl ParentElement for Modal {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(children);
    }
}
impl Styled for Modal {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
pub(crate) struct ManagedModal {
    pub focus: FocusHandle,
    /// Text selection stays inside this scope while the modal is topmost.
    pub selection_scope: TextSelectionScopeId,
    id: OverlayId,
    host: guiraffe_gpui::WeakEntity<OverlayHost>,
    build: Builder,
    presence: Presence,
    transition: Transition,
    closing: bool,
}
impl ManagedModal {
    pub fn new(
        id: OverlayId,
        host: guiraffe_gpui::WeakEntity<OverlayHost>,
        build: Builder,
        kind: TransitionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let transition = Transition::themed(kind, &MotionPrefs::global(cx).tokens);
        let mut presence = Presence::new(false, transition.enter, transition.exit);
        set_presence(&mut presence, true, cx);
        Self {
            focus,
            selection_scope: TextSelectionScopeId::new(),
            id,
            host,
            build,
            presence,
            transition,
            closing: false,
        }
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            self.closing = true;
            set_presence(&mut self.presence, false, cx);
            cx.notify();
        }
    }
}
impl Render for ManagedModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(visibility) = sample_presence(&mut self.presence, window, cx) else {
            let id = self.id;
            let host = self.host.clone();
            window.defer(cx, move |_, cx| {
                let _ = host.update(cx, |host, cx| host.release_modal(id, cx));
            });
            return div().into_any_element();
        };
        // Monotonic IDs keep exiting layers below subsequently opened dialogs.
        // Reusing the active-stack index would give an old exit and new enter the same priority.
        let layer = self.id.0.min((usize::MAX - 10) as u64) as usize;
        let topmost = self.host.upgrade().is_some_and(|host| {
            host.read(cx)
                .stack()
                .top()
                .is_some_and(|entry| entry.id == self.id)
        });
        let modal = (self.build)(Modal::new(cx), window, cx);
        let theme = GuiraffeTheme::global(cx);
        let surface = theme.surfaces();
        let gap = px(Size::Md.spacing());
        let viewport = window.viewport_size();
        // The exit transition still draws the modal; it must not answer a second time.
        let closing = self.closing;
        // Read when the answer comes, since two can arrive before the next redraw.
        let modal_entity = cx.weak_entity();
        let once = |decision: Decision| -> Decision {
            let modal = modal_entity.clone();
            Rc::new(move |event, window, cx| {
                modal
                    .read_with(cx, |modal, _| !modal.closing)
                    .unwrap_or(false)
                    && decision(event, window, cx)
            })
        };
        let id = self.id;
        let host = self.host.clone();
        let body =
            div()
                .id(("managed-dialog-surface", id.0))
                .test_support()
                .relative()
                .occlude()
                .flex()
                .flex_col()
                .gap(gap)
                .w(modal.width.min((viewport.width - gap * 2.).max(px(0.))))
                .max_h((viewport.height - gap * 2.).max(px(0.)))
                .border_1()
                .border_color(surface.border.to_hsla())
                .refine_style(&modal.style)
                .children(modal.title.map(|title| ModalTitle::new().child(title)))
                .children(
                    modal
                        .content
                        .map(|content| content(ModalContent::new(), window, cx)),
                )
                .children(modal.children)
                .children(modal.footer)
                .when(modal.close_button, |body| {
                    body.child(div().absolute().top(gap).right(gap).child(
                        ModalClose::new().trigger(|button| {
                            button
                                .label("×")
                                .accessibility_label("Close")
                                .tab_stop(guiraffe_core::tab_stop(None))
                        }),
                    ))
                });
        let popup = framed(
            body,
            self.transition.kind.frame(visibility, Size::Md.spacing()),
        );
        let surface = ModalSurface::new(self.focus.clone())
            .layer(layer)
            .close_on_escape(modal.keyboard && topmost && !closing)
            .close_on_backdrop_press(modal.outside && topmost && !closing)
            .when(modal.alert, |surface| surface.role(Role::AlertDialog))
            .when_some(modal.top, |surface, top| surface.items_start().pt(top))
            .when_some(modal.label, |surface, label| surface.label(label))
            .when(modal.overlay, |surface| {
                surface.backdrop(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(GuiraffeTheme::global(cx).scrim().to_hsla()),
                )
            })
            .decisions(once(modal.on_ok), once(modal.on_cancel))
            .on_close(modal.on_close)
            .request_close(move |confirmed, window, cx| {
                if let Some(host) = host.upgrade() {
                    OverlayHost::settle_entity(&host, window, cx, id, confirmed);
                }
            })
            .popup(popup.text_selection_scope(self.selection_scope));
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(surface)
            .into_any_element()
    }
}
