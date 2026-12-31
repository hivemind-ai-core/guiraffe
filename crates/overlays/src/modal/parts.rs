//! The parts of a modal's surface, and the controls that close it.
use super::anchor::DispatchAnchor;
use guiraffe_components::button::{Button, ButtonFrame};
use guiraffe_core::ActiveTheme as _;
use guiraffe_core::props::Sizable as _;
use guiraffe_gpui::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, relative,
};
use guiraffe_gpui::{StyledExt as _, h_flex, v_flex};
use guiraffe_text::actions::{Cancel, Confirm};
use std::{cell::RefCell, rc::Rc};

macro_rules! modal_part {
    ($(#[$meta:meta])* $name:ident, |$cx:ident| $base:expr) => {
        $(#[$meta])*
        #[derive(IntoElement, Default)]
        pub struct $name {
            style: StyleRefinement,
            children: Vec<AnyElement>,
        }

        impl $name {
            pub fn new() -> Self {
                Self::default()
            }
        }

        impl ParentElement for $name {
            fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
                self.children.extend(elements);
            }
        }

        impl Styled for $name {
            fn style(&mut self) -> &mut StyleRefinement {
                &mut self.style
            }
        }

        impl RenderOnce for $name {
            fn render(self, _: &mut Window, $cx: &mut App) -> impl IntoElement {
                let base: Div = $base;
                base.refine_style(&self.style).children(self.children)
            }
        }
    };
}

modal_part!(
    /// Groups a [`ModalTitle`] and a [`ModalDescription`].
    ModalHeader,
    |_cx| v_flex().gap_2()
);
modal_part!(
    /// The modal's title.
    ModalTitle,
    |_cx| div().text_base().font_semibold().line_height(relative(1.25))
);
modal_part!(
    /// Muted text under the title.
    ModalDescription,
    |cx| div().text_sm().text_color(cx.theme().muted_foreground)
);
modal_part!(
    /// The modal's body.
    ModalContent,
    |cx| v_flex().w_full().flex_1().rounded(cx.theme().radius_lg)
);
modal_part!(
    /// A row of buttons at the end of the modal.
    ///
    /// ```ignore
    /// ModalFooter::new()
    ///     .child(ModalClose::new().trigger(|button| button.label("Cancel")))
    ///     .child(ModalAction::new().child(Button::new("save").label("Save")))
    /// ```
    ModalFooter,
    |cx| h_flex()
        .gap_2()
        .justify_end()
        .line_height(relative(1.25))
        .rounded_b(cx.theme().radius_lg)
);

/// Cancels the modal it sits in when its content is clicked.
#[derive(IntoElement, Default)]
pub struct ModalClose {
    children: Vec<AnyElement>,
    trigger: Option<AnyElement>,
    /// Filled at render and read on click, so the trigger built earlier reaches it too.
    anchor: Rc<RefCell<Option<DispatchAnchor>>>,
}

impl ModalClose {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a button that already cancels the modal; `build` only styles it. A button left
    /// without a label is announced as "Close".
    pub fn trigger<E: IntoElement>(mut self, build: impl FnOnce(Button) -> E) -> Self {
        let anchor = self.anchor.clone();
        let base = ButtonFrame::new("close")
            .accessibility_label("Close")
            .on_click(move |_, window, cx| Self::activate(&anchor, window, cx));
        self.trigger = Some(
            build(
                Button::new("close")
                    .with_size(guiraffe_core::props::Size::Medium)
                    .with_base(base),
            )
            .into_any_element(),
        );
        self
    }

    fn activate(anchor: &RefCell<Option<DispatchAnchor>>, window: &mut Window, cx: &mut App) {
        // Clone out first, so the modal's handlers never run while the cell is borrowed.
        let anchor = anchor.borrow().clone();
        match anchor {
            Some(anchor) => anchor.dispatch(&Cancel, window, cx),
            None => window.dispatch_action(Box::new(Cancel), cx),
        }
    }
}

impl ParentElement for ModalClose {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ModalClose {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = DispatchAnchor::new("dialog-close-anchor", window, cx);
        self.anchor.replace(Some(anchor.clone()));
        let cell = self.anchor;
        let close = div().id("dialog-close").child(anchor.element());
        let close = match self.trigger {
            Some(trigger) => close.child(trigger),
            None => close
                .key_context("GrModalClose")
                .on_click(move |_, window, cx| Self::activate(&cell, window, cx)),
        };
        div().size_full().child(close.children(self.children))
    }
}

/// Confirms the modal it sits in when its content is clicked.
#[derive(IntoElement, Default)]
pub struct ModalAction {
    children: Vec<AnyElement>,
}

impl ModalAction {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for ModalAction {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ModalAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = DispatchAnchor::new("dialog-action-anchor", window, cx);
        div()
            .size_full()
            .id("dialog-action")
            .child(anchor.element())
            .on_click(move |_, window, cx| {
                anchor.dispatch(&Confirm { secondary: false }, window, cx)
            })
            .children(self.children)
    }
}
