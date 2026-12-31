//! Hints: [`Tooltip`], shown on hover, and [`FloatingTooltip`], placed by its host.
use crate::kbd::Kbd;
use gpui::{
    Action, AnyElement, AnyView, App, AppContext, Context, Div, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder,
};
use guiraffe_core::ActiveTheme;
use guiraffe_gpui::{StyledExt, TestSupportExt as _};
use guiraffe_text::styled::Text;

mod floating;
mod managed;
mod overlay;

pub use floating::FloatingTooltip;
pub(crate) use managed::{ComponentTooltip, ManagedTooltipExt, TooltipLifetime};
pub use overlay::TooltipDefaults;
pub(crate) use overlay::TooltipOverlay;

type BuildElement = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

enum Content {
    Text(Text),
    Element(BuildElement),
}

/// What a hint says: text or an element, with an optional shortcut beside it.
///
/// [`Self::build`] makes the view `.tooltip()` shows on hover. [`FloatingTooltip`] draws one
/// at a place of its host's choosing.
pub struct Tooltip {
    style: StyleRefinement,
    content: Content,
    key_binding: Option<Kbd>,
    action: Option<(Box<dyn Action>, Option<SharedString>)>,
}

impl Tooltip {
    /// Plain text wraps at [`TooltipDefaults::max_width`]. A custom text view
    /// supplies its own layout.
    pub fn new(text: impl Into<Text>) -> Self {
        Self {
            style: StyleRefinement::default(),
            content: Content::Text(text.into()),
            key_binding: None,
            action: None,
        }
    }

    /// Create a Tooltip with a custom element.
    pub fn element<E, F>(builder: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        Self {
            style: StyleRefinement::default(),
            key_binding: None,
            action: None,
            content: Content::Element(Box::new(move |window, cx| {
                builder(window, cx).into_any_element()
            })),
        }
    }

    /// Set Action to display key binding information for the tooltip if it exists.
    pub fn action(mut self, action: &dyn Action, context: Option<&str>) -> Self {
        self.action = Some((action.boxed_clone(), context.map(SharedString::new)));
        self
    }

    /// Set KeyBinding information for the tooltip.
    pub fn key_binding(mut self, key_binding: Option<Kbd>) -> Self {
        self.key_binding = key_binding;
        self
    }

    /// Build the tooltip and return it as an `AnyView`.
    pub fn build(self, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| self).into()
    }
}

impl FluentBuilder for Tooltip {}
impl Styled for Tooltip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl From<SharedString> for Tooltip {
    fn from(text: SharedString) -> Self {
        Self::new(text)
    }
}
impl From<&'static str> for Tooltip {
    fn from(text: &'static str) -> Self {
        Self::new(text)
    }
}
impl From<String> for Tooltip {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl Tooltip {
    /// Lay the content and its shortcut out in `surface`, under the tooltip's own style.
    fn fill(
        &self,
        surface: Div,
        window: &mut Window,
        cx: &mut App,
    ) -> guiraffe_gpui::ObservedElement<Stateful<Div>> {
        let key_binding = self.key_binding.clone().or_else(|| {
            let (action, context) = self.action.as_ref()?;
            Kbd::binding_for_action(action.as_ref(), context.as_deref(), window)
        });
        let plain = matches!(&self.content, Content::Text(Text::String(_)));
        surface
            .id("tooltip-popup")
            .test_support()
            .role(Role::Tooltip)
            .h_flex()
            .justify_between()
            .gap_3()
            .when(plain, |this| {
                this.whitespace_normal()
                    .when(self.style.size.width.is_none(), |this| {
                        // Reserve the two m_3 margins and the positioner's window inset.
                        let available = window.viewport_size().width
                            - window.rem_size() * 1.5
                            - overlay::WINDOW_MARGIN * 2.;
                        this.max_w(
                            TooltipDefaults::global(cx)
                                .max_width()
                                .min(available.max(gpui::px(1.))),
                        )
                    })
            })
            .refine_style(&self.style)
            .child(match &self.content {
                Content::Text(text) => div().when(plain, |this| this.min_w_0()).child(text.clone()),
                Content::Element(builder) => div().child(builder(window, cx)),
            })
            .when_some(key_binding, |this, kbd| {
                this.child(
                    div()
                        .text_xs()
                        .flex_shrink_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(kbd.appearance(false)),
                )
            })
    }
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = div()
            .font_family(cx.theme().fonts.ui.clone())
            .m_3()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .rounded(cx.theme().radius)
            .py_0p5()
            .px_2()
            .text_sm();
        // In a child, so that the margin takes effect.
        div().child(self.fill(surface, window, cx))
    }
}
