use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Global settings for list presentation behavior.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct ListSettings {
    /// Whether list items use the active highlight style by default.
    pub active_highlight: bool,
}

impl gpui::Global for ListSettings {}

impl ListSettings {
    /// The settings in effect: the design system's, or the defaults when none
    /// has installed any.
    pub fn global(cx: &gpui::App) -> &ListSettings {
        static DEFAULT: std::sync::LazyLock<ListSettings> =
            std::sync::LazyLock::new(ListSettings::default);
        cx.try_global::<ListSettings>().unwrap_or(&DEFAULT)
    }
}

impl Default for ListSettings {
    fn default() -> Self {
        Self {
            active_highlight: true,
        }
    }
}
