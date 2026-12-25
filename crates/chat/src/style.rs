//! Controls keep native focus, keyboard and accessibility behavior while their
//! size and color recipes come from GUIraffe's inherited context and theme.
use guiraffe_components::button::Button;
use guiraffe_components::kit::Sizable;
use guiraffe_core::{ColorName, GuiraffeTheme, StyleContext, Variant};
use guiraffe_gpui::{App, ElementId, Styled, px};
pub(crate) fn button(
    id: impl Into<ElementId>,
    variant: Variant,
    color: Option<ColorName>,
    cx: &App,
) -> Button {
    let theme = GuiraffeTheme::global(cx);
    let context = StyleContext::current();
    let colors = theme.variant(color, variant);
    Button::new(id)
        .with_size(px(context.control_size.control_height()))
        .rounded(px(theme.default_radius.radius()))
        .variant(guiraffe_core::Variant::Subtle)
        .bg(colors.background.to_hsla())
        .text_color(colors.foreground.to_hsla())
        .hover_bg(colors.hover.to_hsla())
        .active_bg(colors.hover.to_hsla())
        .border_color(colors.border.to_hsla())
}
