use super::*;
/// Whether a selected button of `variant` takes the theme's selection colour: the neutral,
/// ghost and primary variants do; the semantic ones (a red Record) and custom colours keep
/// their own.
pub fn takes_selected_color(variant: ButtonVariant) -> bool {
    matches!(
        variant,
        ButtonVariant::Default
            | ButtonVariant::Ghost
            | ButtonVariant::Primary
            | ButtonVariant::Secondary
    )
}

/// The variant a selected (on) button paints: `variant` itself, or the theme's selection
/// colour ([`guiraffe_core::GuiraffeTheme::selected`]) as a custom variant when the app set
/// one and [`takes_selected_color`] holds. Latched buttons and toggle chips use it; a host
/// with a raw Kit `Button::selected(true)` can pass its variant through it too.
pub fn selected_variant(variant: ButtonVariant, cx: &App) -> ButtonVariant {
    let theme = guiraffe_core::GuiraffeTheme::global(cx);
    if !theme.has_selected() || !takes_selected_color(variant) {
        return variant;
    }
    let sel = theme.selected_colors(None);
    let fill = sel.fill.to_hsla();
    ButtonVariant::Custom(
        crate::kit::button::ButtonCustomVariant::new(cx)
            .color(fill)
            .foreground(sel.foreground.to_hsla())
            .hover(fill)
            .active(fill),
    )
}
