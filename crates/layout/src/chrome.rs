//! The colours, scrollbar and resize-handle defaults the scroll and splitter blocks draw with.
//!
//! [`init`] registers them as a layer of [`guiraffe_core::Theme`], so they follow the theme and
//! its scopes. Before that the blocks draw a plain light palette without motion.

use std::time::Duration;

use guiraffe_core::{Theme, ThemeLayer, register_theme_layer};
use guiraffe_gpui::{
    App, Global, GlobalScope, Hsla, Pixels, hsla, is_mobile, prelude::FluentBuilder as _, px,
};

use crate::scroll::{ScrollbarEntrance, ScrollbarMode, ScrollbarMotion, ScrollbarStyles};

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

/// Marks the layer registered, so a second [`init`] keeps the one there is.
struct Registered;

impl Global for Registered {}

/// Makes scrollbars and splitters follow the theme. Every GUIraffe `init` that draws them
/// calls it; calling it again does nothing.
pub fn init(cx: &mut App) {
    if cx.has_global::<Registered>() {
        return;
    }
    cx.set_global(Registered);
    register_theme_layer(ThemeLayer { apply, scope }, cx);
}

fn apply(theme: &Theme, cx: &mut App) {
    cx.set_global(ChromeTheme::from_theme(theme, ScrollbarMode::global(cx)));
}

fn scope(theme: &Theme, scope: GlobalScope, cx: &App) -> GlobalScope {
    scope.with(ChromeTheme::from_theme(theme, ScrollbarMode::global(cx)))
}

impl ScrollbarMode {
    /// When scrollbars show: what [`Self::set_global`] chose, or the system's preference.
    pub fn global(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_else(|| {
            if cx.should_auto_hide_scrollbars() {
                Self::Scrolling
            } else {
                Self::Hover
            }
        })
    }

    /// Chooses when every scrollbar shows.
    pub fn set_global(self, cx: &mut App) {
        cx.set_global(self);
        // Resolves the open scopes again too.
        guiraffe_core::apply(guiraffe_core::GuiraffeTheme::global(cx).clone(), cx);
    }
}

impl Global for ScrollbarMode {}

const RADIUS_FULL: Pixels = px(9999.);

/// How long the scrollbar stays visible after the last scroll, drag, or hover.
const SCROLLBAR_IDLE: Duration = Duration::from_secs(2);
/// How long the scrollbar takes to appear.
const SCROLLBAR_ENTER: Duration = Duration::from_millis(300);
/// How long the scrollbar takes to fade away once the idle hold expires.
const SCROLLBAR_EXIT: Duration = Duration::from_millis(500);
/// How long the thumb takes to reach its hovered or resting width.
const SCROLLBAR_EXPAND: Duration = Duration::from_millis(300);

/// The resting thumb width on iOS and Android, matching the 3pt indicator
/// those platforms draw. Hover and drag keep the desktop widths, so a
/// grabbed thumb still grows under the finger.
const MOBILE_SCROLLBAR_THUMB_WIDTH: Pixels = px(3.);
/// How far the resting thumb sits from the edge on iOS and Android. The
/// desktop inset leaves a 3px thumb floating too far from the edge.
const MOBILE_SCROLLBAR_THUMB_INSET: Pixels = px(2.);
/// The desktop resting thumb width, restated so the hovered thumb keeps it when
/// the mobile resting width would otherwise cascade into it.
const SCROLLBAR_THUMB_HOVER_WIDTH: Pixels = px(6.);
/// The desktop dragged thumb width, restated for the same reason.
const SCROLLBAR_THUMB_ACTIVE_WIDTH: Pixels = px(8.);
/// The desktop hovered and dragged thumb inset, restated for the same reason.
const SCROLLBAR_THUMB_INSET: Pixels = px(4.);

/// How scrollbars appear and leave.
///
/// Scrolling and track hover reveal a scrollbar by fading it in place. In hover
/// mode, pointing at the thumb slides it in from the nearest edge as it fades.
fn scrollbar_motion(mode: ScrollbarMode) -> ScrollbarMotion {
    ScrollbarMotion::default()
        .with_idle(SCROLLBAR_IDLE)
        .with_enter(SCROLLBAR_ENTER)
        .with_exit(SCROLLBAR_EXIT)
        .with_expand(SCROLLBAR_EXPAND)
        .with_entrance(ScrollbarEntrance::Fade)
        .with_thumb_hover_entrance(match mode {
            ScrollbarMode::Scrolling | ScrollbarMode::Always => ScrollbarEntrance::Fade,
            ScrollbarMode::Hover => ScrollbarEntrance::SlideAndFade,
        })
}

impl ChromeTheme {
    /// What the blocks draw with under `theme`.
    pub fn from_theme(theme: &Theme, mode: ScrollbarMode) -> Self {
        let tokens = ChromeTokens::new(
            ChromeColors::new(theme.background, theme.foreground, theme.border, theme.ring),
            theme.radius,
        );
        let scrollbar = ScrollbarTheme::new()
            .with_mode(mode)
            .with_motion(scrollbar_motion(mode))
            .with_styles(
                ScrollbarStyles::default()
                    .track(|style| style.bg(theme.scrollbar))
                    .track_hover(|style| style.bg(theme.scrollbar))
                    .track_active(|style| style.bg(theme.scrollbar).border_color(theme.border))
                    .thumb(|style| {
                        style.bg(theme.scrollbar_thumb).radius(theme.radius).when(
                            is_mobile(),
                            |style| {
                                style
                                    .width(MOBILE_SCROLLBAR_THUMB_WIDTH)
                                    .inset(MOBILE_SCROLLBAR_THUMB_INSET)
                                    .radius(RADIUS_FULL)
                            },
                        )
                    })
                    .thumb_hover(|style| {
                        style
                            .bg(theme.scrollbar_thumb_hover)
                            .radius(theme.radius)
                            .when(is_mobile(), |style| {
                                style
                                    .width(SCROLLBAR_THUMB_HOVER_WIDTH)
                                    .inset(SCROLLBAR_THUMB_INSET)
                            })
                    })
                    .thumb_active(|style| {
                        style
                            .bg(theme.scrollbar_thumb_hover)
                            .radius(theme.radius)
                            .when(is_mobile(), |style| {
                                style
                                    .width(SCROLLBAR_THUMB_ACTIVE_WIDTH)
                                    .inset(SCROLLBAR_THUMB_INSET)
                            })
                    }),
            );
        Self {
            tokens,
            scrollbar,
            resizable: ResizableTheme {
                handle: Some(theme.border),
                active_handle: Some(theme.drag_border),
            },
        }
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
/// `motion` defaults to motionless.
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
