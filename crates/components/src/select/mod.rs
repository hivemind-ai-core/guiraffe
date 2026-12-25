//! A dropdown select over typed options.
//!
//! [`SelectState`] is the control: it owns the options, the selection and the open menu,
//! and takes part in the control protocol. [`Select`] draws it with per-use props. Placed
//! on its own (as `ui!` does) the state draws itself with the props it was built with.
//!
//! ```ignore
//! let theme = SelectState::builder()
//!     .options([(Theme::Light, "Light"), (Theme::Dark, "Dark")])
//!     .selected_value(Theme::Dark)
//!     .path("settings/theme")
//!     .build(window, cx);
//! cx.subscribe(&theme, |this, _, event, cx| match event {
//!     SelectEvent::Changed(value, source) => { .. }
//!     SelectEvent::OpenChanged(open) => { .. }
//! });
//! Select::new(&theme).placeholder("Theme").w(px(240.))
//! ```
mod caret;
mod element;
mod list;
mod options;
mod row;
mod state;
#[cfg(test)]
mod tests;

pub use caret::Caret;
pub use element::{Select, SelectProps};
pub use options::{SelectGroup, SelectOption, SelectValue};
#[doc(hidden)]
pub use row::SelectRow;
pub use state::{SelectBuilder, SelectEvent, SelectState};

pub(crate) use state::init;
