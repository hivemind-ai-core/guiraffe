//! Where the window's own surfaces sit: how far toasts and drawers keep from its edges.
use guiraffe_gpui::{App, Edges, Global, Pixels, px};
use std::sync::LazyLock;

/// The height of the window title bar the surfaces keep clear of.
pub const TITLE_BAR_HEIGHT: Pixels = px(34.);

/// Where toasts stack and how many show. Set another with `cx.set_global`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ToastSettings {
    /// The space between the stack and the window's edges.
    pub margins: Edges<Pixels>,
    /// The most toasts to show at once. The default is 10.
    pub max_items: usize,
    /// How wide a toast is. The default is 382px.
    pub width: Pixels,
}

impl Global for ToastSettings {}

impl ToastSettings {
    /// The settings in effect.
    pub fn global(cx: &App) -> &Self {
        static DEFAULT: LazyLock<ToastSettings> = LazyLock::new(ToastSettings::default);
        cx.try_global::<Self>().unwrap_or(&DEFAULT)
    }
}

impl Default for ToastSettings {
    fn default() -> Self {
        let margin = px(16.);
        Self {
            margins: Edges {
                top: TITLE_BAR_HEIGHT + margin,
                right: margin,
                bottom: margin,
                left: margin,
            },
            max_items: 10,
            width: px(382.),
        }
    }
}

/// How drawers sit in the window. Set another with `cx.set_global`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DrawerSettings {
    /// The space above a side drawer. The default is [`TITLE_BAR_HEIGHT`].
    pub margin_top: Pixels,
}

impl Global for DrawerSettings {}

impl DrawerSettings {
    /// The settings in effect.
    pub fn global(cx: &App) -> &Self {
        static DEFAULT: LazyLock<DrawerSettings> = LazyLock::new(DrawerSettings::default);
        cx.try_global::<Self>().unwrap_or(&DEFAULT)
    }
}

impl Default for DrawerSettings {
    fn default() -> Self {
        Self {
            margin_top: TITLE_BAR_HEIGHT,
        }
    }
}
