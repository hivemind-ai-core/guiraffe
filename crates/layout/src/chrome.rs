//! The colours, scrollbar and resize-handle defaults the scroll and splitter blocks draw with.
//!
//! A styled layer (Kit) projects its theme into [`ChromeTheme`] the way it projects its Base
//! theme, and puts a derived copy in a scoped theme's global scope. With nothing projected the
//! blocks draw with Base's default light palette.

use guiraffe_gpui::{App, Global, Hsla, Pixels, hsla, px};

use crate::scroll::{ScrollbarMode, ScrollbarMotion, ScrollbarStyles};

/// What the scroll and splitter blocks read from the theme.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ChromeTheme {
    /// The semantic colours and radius the blocks fall back to.
    pub tokens: ChromeTokens,
    pub scrollbar: ScrollbarTheme,
    pub resizable: ResizableTheme,
}

impl Global for ChromeTheme {}

impl ChromeTheme {
    /// The theme in effect: the global, or the one a scope put in effect for the subtree being
    /// drawn. A borrow, never a copy.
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

/// The theme read before any is installed, made once per thread.
fn default_theme() -> &'static ChromeTheme {
    thread_local! {
        static DEFAULT: &'static ChromeTheme = Box::leak(Box::default());
    }
    DEFAULT.with(|theme| *theme)
}

/// Access to the active chrome theme through an application context.
pub(crate) trait ActiveTheme {
    fn theme(&self) -> &ChromeTheme;
}

impl ActiveTheme for App {
    #[inline(always)]
    fn theme(&self) -> &ChromeTheme {
        ChromeTheme::global(self)
    }
}

/// The semantic tokens the blocks read.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChromeTokens {
    pub colors: ChromeColors,
    pub radius: ChromeRadius,
}

impl Default for ChromeTokens {
    fn default() -> Self {
        Self {
            colors: ChromeColors::default(),
            radius: ChromeRadius { md: px(6.) },
        }
    }
}

/// The semantic colours the blocks read; the defaults are Base's light palette.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChromeColors {
    pub background: Hsla,
    pub foreground: Hsla,
    pub border: Hsla,
    pub ring: Hsla,
}

impl Default for ChromeColors {
    fn default() -> Self {
        Self {
            background: hsla(0., 0., 1., 1.),
            foreground: hsla(0., 0., 0.039, 1.),
            border: hsla(0., 0., 0.898, 1.),
            ring: hsla(0., 0., 0.639, 1.),
        }
    }
}

/// The radius the blocks read.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChromeRadius {
    pub md: Pixels,
}

impl ChromeColors {
    /// Colours from a palette's semantic tokens.
    pub fn new(background: Hsla, foreground: Hsla, border: Hsla, ring: Hsla) -> Self {
        Self {
            background,
            foreground,
            border,
            ring,
        }
    }
}

impl ChromeTokens {
    pub fn new(colors: ChromeColors, radius_md: Pixels) -> Self {
        Self {
            colors,
            radius: ChromeRadius { md: radius_md },
        }
    }
}

/// Global defaults used by [`crate::scroll::Scrollbar`].
///
/// `motion` defaults to motionless. Styled layers project their own timing;
/// Base never installs a fade or slide of its own.
#[derive(Clone, Default)]
pub struct ScrollbarTheme {
    mode: ScrollbarMode,
    motion: ScrollbarMotion,
    styles: ScrollbarStyles,
}

impl ScrollbarTheme {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_mode(mut self, mode: ScrollbarMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_motion(mut self, motion: ScrollbarMotion) -> Self {
        self.motion = motion;
        self
    }

    pub fn with_styles(mut self, styles: ScrollbarStyles) -> Self {
        self.styles = styles;
        self
    }

    pub fn mode(&self) -> ScrollbarMode {
        self.mode
    }

    pub fn motion(&self) -> ScrollbarMotion {
        self.motion
    }

    pub fn styles(&self) -> &ScrollbarStyles {
        &self.styles
    }
}

/// Global visual defaults used by resizable panel handles.
///
/// `None` means *unset*, not invisible: a handle with nothing projected onto it
/// resolves from the active [`ChromeTokens`] -- `border` at rest, `ring`
/// while dragging -- which are the tokens those two states already mean
/// everywhere else.
///
/// These were plain colors, so the Base default was `Hsla::default()`: fully
/// transparent. That reads as a deliberate choice next to a styled façade,
/// which projects its own values and never sees it, and as a missing divider
/// to anything that does not -- and a consumer with no façade has no way to
/// project anything. Making them optional keeps the projection exactly as it
/// was while giving the unprojected case an answer.
#[derive(Clone, Copy, Default)]
#[non_exhaustive]
pub struct ResizableTheme {
    pub handle: Option<Hsla>,
    pub active_handle: Option<Hsla>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_theme_supports_builder_construction() {
        let mode = ScrollbarMode::Hover;
        let motion = ScrollbarMotion::default().with_enter(std::time::Duration::from_millis(120));
        let styles = ScrollbarStyles::default();
        let theme = ScrollbarTheme::new()
            .with_mode(mode)
            .with_motion(motion)
            .with_styles(styles);

        assert_eq!(theme.mode(), mode);
        assert_eq!(theme.motion(), motion);
        let _ = theme.styles();
    }
}
