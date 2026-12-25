use gpui::App;

use crate::button::{Button, ButtonVariants as _};
use crate::kit::{Icon, IconName, Sizable as _};

#[inline]
#[doc(hidden)]
pub fn clear_button(_: &App) -> Button {
    Button::new("clean")
        .icon(Icon::new(IconName::Close))
        // Icon-only: screen readers have nothing else to announce.
        .accessibility_label("Clear")
        .text()
        .xsmall()
        .tab_stop(false)
}
