//! The unstyled modal host: focus trap, keyboard actions and dismissal.
use std::rc::Rc;

use guiraffe_core::root::FocusTrapElement as _;
use guiraffe_gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, MouseButton, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, anchored, deferred, div,
    point, prelude::FluentBuilder as _, px,
};
use guiraffe_gpui::{StyledExt as _, TestSupportExt as _};
use guiraffe_text::actions::{Cancel, Confirm};

use super::{Closed, Decision};

const CONTEXT: &str = "Dialog";
type CloseRequest = Rc<dyn Fn(bool, &mut Window, &mut App)>;

pub(crate) fn init(cx: &mut App) {
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT), os),
        // An action on key-down would swallow the focused button's native click.
        KeyBinding::new(
            "enter",
            Confirm { secondary: false },
            Some("Dialog && !GrButtonActivation && !GrModalClose"),
            os,
        ),
        // ModalClose also accepts a plain child that delegates clicks to the wrapper.
        KeyBinding::new(
            "enter",
            Cancel,
            Some("(Dialog > GrModalClose) && !GrButtonActivation"),
            os,
        ),
    ]);
}

#[derive(IntoElement)]
pub(super) struct ModalSurface {
    style: StyleRefinement,
    focus: FocusHandle,
    role: Role,
    label: Option<SharedString>,
    layer: usize,
    keyboard: bool,
    dismiss_on_press: bool,
    backdrop: Option<AnyElement>,
    popup: Option<AnyElement>,
    on_ok: Decision,
    on_cancel: Decision,
    on_close: Closed,
    request_close: CloseRequest,
}

impl ModalSurface {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            style: StyleRefinement::default(),
            focus,
            role: Role::Dialog,
            label: None,
            layer: 0,
            keyboard: true,
            dismiss_on_press: true,
            backdrop: None,
            popup: None,
            on_ok: Rc::new(|_, _, _| true),
            on_cancel: Rc::new(|_, _, _| true),
            on_close: Rc::new(|_, _, _| {}),
            request_close: Rc::new(|_, _, _| {}),
        }
    }
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Higher layers draw above lower ones and trap focus separately.
    pub fn layer(mut self, layer: usize) -> Self {
        self.layer = layer;
        self
    }
    pub fn close_on_escape(mut self, enabled: bool) -> Self {
        self.keyboard = enabled;
        self
    }
    pub fn close_on_backdrop_press(mut self, enabled: bool) -> Self {
        self.dismiss_on_press = enabled;
        self
    }
    pub fn backdrop(mut self, element: impl IntoElement) -> Self {
        self.backdrop = Some(element.into_any_element());
        self
    }
    pub fn popup(mut self, element: impl IntoElement) -> Self {
        self.popup = Some(element.into_any_element());
        self
    }
    /// `ok` and `cancel` may refuse to close by returning false.
    pub fn decisions(mut self, ok: Decision, cancel: Decision) -> Self {
        self.on_ok = ok;
        self.on_cancel = cancel;
        self
    }
    /// Runs after `request_close`.
    pub fn on_close(mut self, handler: Closed) -> Self {
        self.on_close = handler;
        self
    }
    /// Asks the owner to close; the flag says whether the user confirmed.
    pub fn request_close(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.request_close = Rc::new(handler);
        self
    }
}

impl Styled for ModalSurface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ModalSurface {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let decide = |decision: Decision, confirmed: bool| {
            let request = self.request_close.clone();
            let closed = self.on_close.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                let event = ClickEvent::default();
                if decision(&event, window, cx) {
                    request(confirmed, window, cx);
                    closed(&event, window, cx);
                }
            })
        };
        let cancel = decide(self.on_cancel, false);
        let confirm = decide(self.on_ok, true);
        let press = cancel.clone();
        let dismiss_on_press = self.dismiss_on_press;
        let viewport = window.viewport_size();
        let id = ElementId::from(("dialog", self.layer));

        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .id(id.clone())
                    .test_support()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(viewport.width)
                    .h(viewport.height)
                    // A popup in normal flow lands centered; `refine_style`
                    // below lets the caller lay the host out differently.
                    .flex()
                    .items_center()
                    .justify_center()
                    .role(self.role)
                    .when_some(self.label, |this, label| this.aria_label(label))
                    .track_focus(&self.focus)
                    .focus_trap(id, &self.focus)
                    .when(self.keyboard, |this| this.key_context(CONTEXT))
                    .on_action(move |_: &Cancel, window, cx| cancel(window, cx))
                    .on_action(move |_: &Confirm, window, cx| confirm(window, cx))
                    .when_some(self.backdrop, |this, backdrop| {
                        this.child(
                            div()
                                // The backdrop covers the host, so a caller's
                                // `absolute()` surface has a box to fill.
                                .absolute()
                                .inset_0()
                                .on_any_mouse_down(move |event, window, cx| {
                                    cx.stop_propagation();
                                    if event.button == MouseButton::Left && dismiss_on_press {
                                        press(window, cx);
                                    }
                                })
                                .child(backdrop),
                        )
                    })
                    .children(self.popup)
                    .refine_style(&self.style),
            ),
        )
        .with_priority(10 + self.layer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{Bounds, Context, Pixels, Render, canvas};
    use std::cell::Cell;

    #[guiraffe_gpui::test]
    fn a_dialog_takes_an_accessible_name(cx: &mut guiraffe_gpui::TestAppContext) {
        struct Named;
        impl Render for Named {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().child(
                    ModalSurface::new(cx.focus_handle())
                        .label("Discard draft?")
                        .popup(div().size(px(10.))),
                )
            }
        }
        cx.update(guiraffe_components::init);
        let (_, cx) = cx.add_window_view(|_, _| Named);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let dialog = cx.update(|window, _| {
            guiraffe_gpui::test_support::snapshots(window)
                .into_iter()
                .find(|node| node.role() == Some(Role::Dialog))
                .expect("a dialog node")
        });
        assert_eq!(dialog.label(), Some("Discard draft?"));
    }

    /// The backdrop is the dimming surface every caller hands over as an
    /// `absolute()` element, so it has to have the host's box to resolve
    /// against — a collapsed wrapper leaves it zero-sized and invisible.
    #[guiraffe_gpui::test]
    fn the_backdrop_fills_the_host(cx: &mut guiraffe_gpui::TestAppContext) {
        struct Harness {
            focus: FocusHandle,
            bounds: Rc<Cell<Bounds<Pixels>>>,
        }
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let bounds = self.bounds.clone();
                ModalSurface::new(self.focus.clone())
                    .backdrop(
                        canvas(
                            move |bounds_of_backdrop, _, _| bounds.set(bounds_of_backdrop),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .popup(div().size(px(100.)))
            }
        }

        cx.update(guiraffe_components::init);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (_, cx) = cx.add_window_view({
            let bounds = bounds.clone();
            move |_, cx| Harness {
                focus: cx.focus_handle(),
                bounds,
            }
        });
        let viewport = cx.update(|window, cx| {
            let viewport = window.viewport_size();
            window.draw(cx).clear(cx);
            viewport
        });

        assert_eq!(
            bounds.get().size,
            viewport,
            "a zero-sized backdrop paints no overlay behind the dialog"
        );
    }

    /// The backdrop sits under the popup, so a press on the popup must not
    /// reach it and dismiss the dialog.
    #[guiraffe_gpui::test]
    fn pressing_the_popup_does_not_dismiss(cx: &mut guiraffe_gpui::TestAppContext) {
        struct Harness(Rc<Cell<bool>>);
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let open = self.0.clone();
                ModalSurface::new(cx.focus_handle())
                    .request_close(move |_, _, _| open.set(false))
                    .backdrop(div().absolute().size_full())
                    .popup(div().id("popup").occlude().size(px(100.)))
            }
        }

        cx.update(guiraffe_components::init);
        let handle = Rc::new(Cell::new(true));
        let (_, cx) = cx.add_window_view({
            let handle = handle.clone();
            move |_, _| Harness(handle)
        });
        let viewport = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.viewport_size()
        });

        cx.simulate_click(
            point(viewport.width / 2., viewport.height / 2.),
            Default::default(),
        );
        assert!(handle.get(), "a press on the popup keeps the dialog open");

        cx.simulate_click(point(px(5.), px(5.)), Default::default());
        assert!(!handle.get(), "a press on the backdrop still dismisses");
    }

    #[guiraffe_gpui::test]
    fn the_popup_is_centered_by_default(cx: &mut guiraffe_gpui::TestAppContext) {
        struct Harness(Rc<Cell<Bounds<Pixels>>>);
        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let bounds = self.0.clone();
                ModalSurface::new(cx.focus_handle()).popup(
                    canvas(move |popup, _, _| bounds.set(popup), |_, _, _, _| {}).size(px(100.)),
                )
            }
        }

        cx.update(guiraffe_components::init);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (_, cx) = cx.add_window_view({
            let bounds = bounds.clone();
            move |_, _| Harness(bounds)
        });
        let viewport = cx.update(|window, cx| {
            let viewport = window.viewport_size();
            window.draw(cx).clear(cx);
            viewport
        });

        assert_eq!(
            bounds.get().center(),
            point(viewport.width / 2., viewport.height / 2.)
        );
    }
}
