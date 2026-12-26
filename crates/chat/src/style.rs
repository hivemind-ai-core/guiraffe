//! Controls keep native focus, keyboard and accessibility behavior while their
//! size and color recipes come from GUIraffe's inherited context and theme.
use guiraffe_components::button::Button;
use guiraffe_core::props::Sizable;
use guiraffe_core::{ColorName, GuiraffeTheme, Variant};
use guiraffe_gpui::{App, ElementId, Styled, px};
pub(crate) fn button(
    id: impl Into<ElementId>,
    variant: Variant,
    color: Option<ColorName>,
    cx: &App,
) -> Button {
    let theme = GuiraffeTheme::global(cx);
    let colors = theme.variant(color, variant);
    Button::new(id)
        .rounded(px(theme.default_radius.radius()))
        .variant(guiraffe_core::Variant::Subtle)
        .bg(colors.background.to_hsla())
        .text_color(colors.foreground.to_hsla())
        .hover_bg(colors.hover.to_hsla())
        .active_bg(colors.hover.to_hsla())
        .border_color(colors.border.to_hsla())
}

/// A compact button for the actions that sit in the flow of a message.
pub(crate) fn inline_button(
    id: impl Into<ElementId>,
    variant: Variant,
    color: Option<ColorName>,
    cx: &App,
) -> Button {
    button(id, variant, color, cx).small()
}
