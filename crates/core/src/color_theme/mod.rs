//! The colour side of the design system as plain data: the colour table
//! ([`ThemeColors`]), the syntax highlight theme ([`HighlightTheme`]) and the
//! light or dark mode they belong to.
//!
//! Blocks read the [`ColorTheme`] global (or a scope's copy of it) and never
//! the design system itself; the design system (Kit) fills it in whenever its
//! theme changes, the way it fills in the scroll and splitter chrome.

use std::{
    ops::Deref,
    sync::{Arc, LazyLock},
};

use guiraffe_gpui::{App, Global, WindowAppearance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod colors;
mod highlight;

pub use colors::*;
pub use highlight::*;

/// Whether a theme is light or dark.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    PartialOrd,
    Eq,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    #[inline(always)]
    pub fn is_dark(&self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Return lower_case theme name: `light`, `dark`.
    pub fn name(&self) -> &'static str {
        match self {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
}

impl From<WindowAppearance> for ThemeMode {
    fn from(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }
}

/// The colour table, highlight theme and mode in effect, as the design system
/// projected them. Read it with [`ActiveColorTheme::color_theme`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ColorTheme {
    /// Light or dark.
    pub mode: ThemeMode,
    /// One solid colour per role.
    pub colors: ThemeColors,
    /// The renderable token per role, which may carry a gradient.
    pub tokens: ThemeTokens,
    /// The syntax highlight theme.
    pub highlight: Arc<HighlightTheme>,
}

impl ColorTheme {
    /// A colour theme from its parts.
    pub fn new(
        mode: ThemeMode,
        colors: ThemeColors,
        tokens: ThemeTokens,
        highlight: Arc<HighlightTheme>,
    ) -> Self {
        Self {
            mode,
            colors,
            tokens,
            highlight,
        }
    }

    /// The colour theme in effect, or the empty default when no design system
    /// has installed one.
    pub fn global(cx: &App) -> &ColorTheme {
        cx.try_global::<ColorTheme>()
            .unwrap_or(&DEFAULT_COLOR_THEME)
    }

    /// Whether the theme is dark.
    pub fn is_dark(&self) -> bool {
        self.mode.is_dark()
    }
}

impl Default for ColorTheme {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Light,
            colors: ThemeColors::default(),
            tokens: ThemeTokens::default(),
            highlight: HighlightTheme::default_light(),
        }
    }
}

impl Deref for ColorTheme {
    type Target = ThemeColors;

    fn deref(&self) -> &ThemeColors {
        &self.colors
    }
}

impl Global for ColorTheme {}

static DEFAULT_COLOR_THEME: LazyLock<ColorTheme> = LazyLock::new(ColorTheme::default);

/// Reads the [`ColorTheme`] in effect.
pub trait ActiveColorTheme {
    /// The colour theme in effect.
    fn color_theme(&self) -> &ColorTheme;
}

impl ActiveColorTheme for App {
    #[inline]
    fn color_theme(&self) -> &ColorTheme {
        ColorTheme::global(self)
    }
}
