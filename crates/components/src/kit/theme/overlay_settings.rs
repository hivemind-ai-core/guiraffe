//! The theme's settings for the window surfaces `guiraffe-overlays` draws.
use gpui::{Pixels, px};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kit::{Edges, TITLE_BAR_HEIGHT};

const DEFAULT_NOTIFICATION_WIDTH: Pixels = px(382.);

/// The settings for notifications.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct NotificationSettings {
    /// The margins of the notification with respect to the window edges.
    pub margins: Edges<Pixels>,
    /// The maximum number of notifications to show at once, default: 10
    pub max_items: usize,
    /// The width of the notifications, default: 382px
    pub width: Pixels,
}

impl gpui::Global for NotificationSettings {}

impl NotificationSettings {
    /// The settings in effect: the design system's, or the defaults when none
    /// has installed any.
    pub fn global(cx: &gpui::App) -> &NotificationSettings {
        static DEFAULT: std::sync::LazyLock<NotificationSettings> =
            std::sync::LazyLock::new(NotificationSettings::default);
        cx.try_global::<NotificationSettings>().unwrap_or(&DEFAULT)
    }
}

impl Default for NotificationSettings {
    fn default() -> Self {
        let offset = px(16.);
        Self {
            margins: Edges {
                top: TITLE_BAR_HEIGHT + offset, // avoid overlap with title bar
                right: offset,
                bottom: offset,
                left: offset,
            },
            max_items: 10,
            width: DEFAULT_NOTIFICATION_WIDTH,
        }
    }
}

/// The settings for sheets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct SheetSettings {
    /// The margin top for the sheet, default is [`TITLE_BAR_HEIGHT`].
    pub margin_top: Pixels,
}

impl gpui::Global for SheetSettings {}

impl SheetSettings {
    /// The settings in effect: the design system's, or the defaults when none
    /// has installed any.
    pub fn global(cx: &gpui::App) -> &SheetSettings {
        static DEFAULT: std::sync::LazyLock<SheetSettings> =
            std::sync::LazyLock::new(SheetSettings::default);
        cx.try_global::<SheetSettings>().unwrap_or(&DEFAULT)
    }
}

impl Default for SheetSettings {
    fn default() -> Self {
        Self {
            margin_top: TITLE_BAR_HEIGHT,
        }
    }
}
