//! What text views take from the theme: the [`TextViewDefaults`] layer over
//! [`guiraffe_core::Theme`].
use crate::text::{TextViewDefaults, TextViewStyle};
use gpui::{App, Global, GlobalScope};
use guiraffe_core::{Theme, ThemeLayer, register_theme_layer};

/// Marks the layer registered, so a second [`crate::init`] keeps the one there is.
struct Registered;

impl Global for Registered {}

pub(crate) fn init(cx: &mut App) {
    if cx.has_global::<Registered>() {
        return;
    }
    cx.set_global(Registered);
    register_theme_layer(ThemeLayer { apply, scope }, cx);
}

fn apply(theme: &Theme, cx: &mut App) {
    defaults(theme).install(cx);
}

fn scope(theme: &Theme, scope: GlobalScope, _: &App) -> GlobalScope {
    scope.with(defaults(theme))
}

/// The defaults of every text view under `theme`. The window root sets the theme's text
/// colour, so a container that sets its own is one a text view should follow.
fn defaults(theme: &Theme) -> TextViewDefaults {
    let defaults = TextViewDefaults::new()
        .with_style(TextViewStyle::from_theme(theme))
        .with_inherit_text_color(true);
    #[cfg(any(feature = "tree-sitter", feature = "syntect"))]
    let defaults = defaults.with_code_block_highlighter(
        crate::styled::component_code_block_highlighter(theme.highlight.clone()),
    );
    defaults
}

/// The global theme, for a test to change one value of.
#[cfg(test)]
pub(crate) fn theme_mut(cx: &mut App) -> &mut Theme {
    if !cx.has_global::<Theme>() {
        cx.set_global(Theme::default());
    }
    cx.global_mut::<Theme>()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{StyleRefinement, Styled as _, px};
    use guiraffe_core::Theme;

    use crate::{styled::TextViewStyle as StyledTextViewStyle, text::TextViewStyle};

    #[test]
    fn the_theme_maps_onto_every_text_role() {
        let theme = Theme::default();
        let style = TextViewStyle::from_theme(&theme);

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.muted_foreground(), theme.muted_foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        assert_eq!(style.table_row_hover(), Some(theme.table_hover));
        let radius = theme.radius;
        assert_eq!(style.table().corner_radii.top_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.top_right, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_right, Some(radius.into()));
    }

    #[test]
    fn a_square_theme_squares_tables() {
        let mut theme = Theme::default();
        theme.radius = gpui::px(0.);

        let style = TextViewStyle::from_theme(&theme);
        let square = Some(gpui::px(0.).into());
        assert_eq!(style.table().corner_radii.top_left, square);
        assert_eq!(style.table().corner_radii.top_right, square);
        assert_eq!(style.table().corner_radii.bottom_left, square);
        assert_eq!(style.table().corner_radii.bottom_right, square);
    }

    #[test]
    fn a_default_style_keeps_the_theme_colors() {
        let mut theme = Theme::default();
        theme.colors.foreground = gpui::rgb(0xf4f4f5).into();
        theme.colors.link = gpui::rgb(0x38bdf8).into();
        theme.colors.selection = gpui::rgba(0x2563eb66).into();

        let style = crate::styled::refine_text_view_style(
            TextViewStyle::from_theme(&theme),
            StyledTextViewStyle::default(),
        );

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
    }

    #[test]
    fn a_table_refinement_keeps_the_theme_radius() {
        let theme = Theme::default();
        let mut table = gpui::StyleRefinement::default();
        table.overflow.x = Some(gpui::Overflow::Scroll);

        let style = crate::styled::refine_text_view_style(
            TextViewStyle::from_theme(&theme),
            StyledTextViewStyle::default().table(table),
        );

        let radius = Some(theme.radius.into());
        assert_eq!(style.table().corner_radii.top_left, radius);
        assert_eq!(style.table().corner_radii.top_right, radius);
        assert_eq!(style.table().corner_radii.bottom_left, radius);
        assert_eq!(style.table().corner_radii.bottom_right, radius);
        assert_eq!(style.table().overflow.x, Some(gpui::Overflow::Scroll));
    }

    #[test]
    fn partial_styles_refine_the_theme_style() {
        let theme = Theme::default();
        let mut table_head = gpui::StyleRefinement::default();
        table_head.text.font_weight = Some(gpui::FontWeight::BOLD);
        let inline_code = gpui::HighlightStyle {
            font_style: Some(gpui::FontStyle::Italic),
            ..Default::default()
        };

        let style = crate::styled::refine_text_view_style(
            TextViewStyle::from_theme(&theme),
            StyledTextViewStyle::default()
                .table_head(table_head)
                .inline_code(inline_code),
        );

        assert_eq!(style.table_head().background, Some(theme.table_head.into()));
        assert_eq!(
            style.table_head().text.color,
            Some(theme.table_head_foreground)
        );
        assert_eq!(
            style.table_head().text.font_weight,
            Some(gpui::FontWeight::BOLD)
        );
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        assert_eq!(
            style.inline_code().font_style,
            Some(gpui::FontStyle::Italic)
        );
    }

    #[test]
    fn heading_sizes_map_onto_heading_styles() {
        let theme = Theme::default();
        let style = StyledTextViewStyle {
            heading_base_font_size: px(10.),
            heading_font_size: Some(Arc::new(|level, base| base * level as f32)),
            ..Default::default()
        };

        let style = crate::styled::refine_text_view_style(TextViewStyle::from_theme(&theme), style);

        assert_eq!(
            style.heading(2),
            StyleRefinement::default().text_size(px(20.))
        );
    }
}
