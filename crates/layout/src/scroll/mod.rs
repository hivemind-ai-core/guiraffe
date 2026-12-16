//! Scrolling blocks: the scrollbar, overscroll bounce, the scrollable edge mask, auto-scroll
//! and the `overflow_scrollbar` element extension. Moved from Kit (#299 WP2).
// Kit code as it moved (plan #299 R3): its lint debt is allowed here and paid off in Phase 2.
#![allow(clippy::style, clippy::complexity, clippy::perf, clippy::unwrap_used)]
mod auto_scroll;
#[doc(hidden)]
pub mod overscroll;
#[doc(hidden)]
pub mod scroll_bounce;
mod scrollable;
mod scrollable_mask;
mod scrollbar;

pub use auto_scroll::AutoScroll;
pub use scroll_bounce::{ScrollBounce, ScrollBounceMotion};
pub use scrollable::*;
#[doc(hidden)]
pub use scrollable_mask::horizontal_scroll_area;
pub use scrollable_mask::{
    HorizontalScrollClaim, RoundedFrameCover, ScrollableMask, last_horizontal_scroll_claim,
};
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
