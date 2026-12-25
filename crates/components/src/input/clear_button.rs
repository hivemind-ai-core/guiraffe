use gpui::App;

use crate::button::Button;
use crate::icon::{Icon, IconName};
use guiraffe_core::props::Sizable as _;

#[inline]
#[doc(hidden)]
pub fn clear_button(_: &App) -> Button {
    Button::new("clean")
        .icon(Icon::new(IconName::Close))
        // Icon-only: screen readers have nothing else to announce.
        .accessibility_label("Clear")
        .variant(crate::button::Variant::Transparent)
        .xsmall()
        .tab_stop(false)
}
