use gpui::{App, Global};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{SemanticThemeTokens, input::CursorBlink};

/// Application-wide defaults for Base behavior modules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAppearance {
    #[default]
    Light,
    Dark,
}

/// Construct with [`Theme::default`] and assign fields; new fields may be
/// added without a breaking change.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct Theme {
    pub appearance: ThemeAppearance,
    pub tokens: SemanticThemeTokens,
    /// Application-wide caret blink behavior.
    pub cursor_blink: CursorBlink,
}

impl Global for Theme {}

impl Theme {
    /// The theme in effect: the global, or the one a scope put in effect for
    /// the subtree being drawn (see `App::try_global`). A borrow, never a copy.
    pub fn global(cx: &App) -> &Self {
        cx.try_global::<Self>().unwrap_or_else(|| default_theme())
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global_mut::<Self>()
    }
}

/// Access to the active base theme through an application context.
pub(crate) trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

/// The theme read before any is installed, made once per thread.
fn default_theme() -> &'static Theme {
    thread_local! {
        static DEFAULT: &'static Theme = Box::leak(Box::default());
    }
    DEFAULT.with(|theme| *theme)
}

impl ActiveTheme for App {
    #[inline(always)]
    fn theme(&self) -> &Theme {
        Theme::global(self)
    }
}

pub use guiraffe_layout::{ResizableTheme, ScrollbarTheme};
