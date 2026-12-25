//! The dialogs, sheets and notifications absorbed from GPUI Kit (#299), with their headless
//! halves in [`base`]. Phase 2 merges them with this crate's overlay services.
// Kit code as it moved (plan #299 R3): its lint debt is allowed here and paid off in Phase 2.
#![allow(
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::unwrap_used,
    clippy::expect_used
)]

pub mod base;
pub mod dialog;
#[cfg(test)]
mod modal_selection_tests;
pub mod notification;
pub mod sheet;
mod window_ext;
mod window_layers;

pub use window_ext::WindowExt;

pub(crate) fn init(cx: &mut guiraffe_gpui::App) {
    base::init(cx);
    window_layers::init(cx);
    notification::init(cx);
}
