pub use crate::kit::base::AutoScroll;
pub use crate::kit::base::ScrollableMask;
pub use crate::kit::base::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
pub use guiraffe_layout::scroll::{Scrollable, ScrollableElement};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scrollbar_is_the_base_type() {
        fn accepts_base(_: crate::kit::base::Scrollbar) {}
        fn accepts_handle(_: impl crate::kit::base::ScrollbarHandle) {}

        let handle = gpui::ScrollHandle::default();
        let scrollbar: crate::kit::scroll::Scrollbar =
            Scrollbar::vertical(&handle).styles(|styles| {
                styles
                    .track(|style| style.bg(gpui::transparent_black()))
                    .thumb(|style| style.bg(gpui::transparent_black()))
                    .thumb_hover(|style| style.bg(gpui::transparent_black()))
                    .thumb_active(|style| style.bg(gpui::transparent_black()))
            });
        accepts_base(scrollbar);
        accepts_handle(handle);
    }
}
