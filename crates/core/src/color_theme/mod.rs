//! The resolved theme: what [`crate::GuiraffeTheme`] works out to in plain values.
//!
//! A control reads [`ActiveTheme::theme`]. [`crate::apply`] writes the global and a
//! [`crate::theme_scope`] puts its own copy in effect for a subtree.

use std::{ops::Deref, sync::Arc};

use guiraffe_gpui::{App, Global, Hsla, Pixels, px, transparent_black};

use crate::{GuiraffeTheme, Scheme};

mod colorize;
mod colors;
mod fonts;
mod highlight;
pub(crate) mod roles;

pub use colorize::*;
pub use colors::*;
pub use fonts::*;
pub use highlight::*;

/// Past half of any side, so a corner this round is a circle or a pill.
const RADIUS_FULL: Pixels = px(9999.);

/// Everything the controls draw with, resolved from a [`GuiraffeTheme`]. The colours are
/// reached directly: `cx.theme().border`.
///
/// Change it through [`crate::apply`]; the next one replaces a value written here.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Theme {
    pub scheme: Scheme,
    /// One colour per role.
    pub colors: ThemeColors,
    /// How code and diagnostics are coloured.
    pub highlight: Arc<HighlightTheme>,
    pub fonts: Fonts,
    /// Corners of controls.
    pub radius: Pixels,
    /// Corners of large surfaces: dialogs, toasts.
    pub radius_lg: Pixels,
    /// [`GuiraffeTheme::window_radius`].
    pub window_radius: Pixels,
    /// [`GuiraffeTheme::outer_focus_ring`].
    pub focus_ring: bool,
}

impl Theme {
    /// What `theme` works out to, with its fonts as named.
    pub fn resolve(theme: &GuiraffeTheme) -> Self {
        Self {
            scheme: theme.scheme,
            colors: ThemeColors::resolve(theme),
            highlight: HighlightTheme::default_for(theme.scheme),
            fonts: theme.fonts.clone(),
            radius: px(theme.default_radius.radius()),
            radius_lg: px(8.),
            window_radius: px(theme.window_radius),
            focus_ring: theme.outer_focus_ring,
        }
    }

    /// The theme in effect: the global, or the one a scope put in effect for the subtree
    /// being drawn.
    #[inline]
    pub fn global(cx: &App) -> &Self {
        cx.try_global::<Self>().unwrap_or_else(|| default_theme())
    }

    pub fn is_dark(&self) -> bool {
        self.scheme == Scheme::Dark
    }

    /// The radius of a circle or a pill. A theme whose [`Self::radius`] is zero squares these
    /// too, so one setting governs every corner.
    pub fn radius_full(&self) -> Pixels {
        if self.radius == px(0.) {
            px(0.)
        } else {
            RADIUS_FULL
        }
    }

    /// The fill of a text field: the background, or a wash of the outline in the dark scheme.
    pub fn input_background(&self) -> Hsla {
        if self.is_dark() {
            self.input.mix_oklab(transparent_black(), 0.3)
        } else {
            self.background
        }
    }

    /// The fill of a code editor.
    pub fn editor_background(&self) -> Hsla {
        self.highlight
            .style
            .editor_background
            .unwrap_or_else(|| self.input_background())
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::resolve(&GuiraffeTheme::default())
    }
}

/// The theme read before any is applied, made once per thread.
fn default_theme() -> &'static Theme {
    thread_local! {
        static DEFAULT: &'static Theme = Box::leak(Box::default());
    }
    DEFAULT.with(|theme| *theme)
}

impl Deref for Theme {
    type Target = ThemeColors;

    fn deref(&self) -> &ThemeColors {
        &self.colors
    }
}

impl Global for Theme {}

/// Reads the [`Theme`] in effect.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    #[inline]
    fn theme(&self) -> &Theme {
        Theme::global(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_theme_squares_circles_and_pills() {
        let mut theme = Theme::default();
        assert_eq!(theme.radius_full(), RADIUS_FULL);
        theme.radius = px(0.);
        assert_eq!(theme.radius_full(), px(0.));
    }

    #[test]
    fn colors_follow_the_primary_and_the_surface_ladder() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let source = GuiraffeTheme {
                scheme,
                primary: crate::ColorName::Grape,
                ..Default::default()
            };
            let theme = Theme::resolve(&source);
            let primary = source
                .variant(None, crate::Variant::Filled)
                .background
                .to_hsla();
            for color in [theme.primary, theme.button_primary, theme.slider_bar] {
                assert_eq!(color, primary, "{scheme:?}");
            }
            assert_ne!(theme.button_primary_active, theme.button_primary_hover);
            assert_eq!(theme.background, source.surfaces().body.to_hsla());
            assert_eq!(theme.is_dark(), scheme == Scheme::Dark);
            assert_eq!(theme.highlight.appearance, scheme);
        }
    }
}
