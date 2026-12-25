//! Private document controls pending the picker merge (#299 WP13).
#![allow(clippy::style, clippy::complexity, clippy::perf, clippy::unwrap_used)]

pub(crate) mod base {
    pub(crate) mod calendar;
    pub(crate) mod date_picker;
    pub(crate) mod time_field;
}
pub(crate) mod calendar;
pub(crate) mod date_picker;
#[cfg(test)]
mod tests;
pub(crate) mod time_field;
#[cfg(test)]
mod utils;

pub(super) fn init(cx: &mut guiraffe_gpui::App) {
    base::time_field::init(cx);
    date_picker::init(cx);
}
