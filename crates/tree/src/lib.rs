//! Virtualized tree views with a shared visible-row and navigation model.
//!
//! A Rust `ui!` example. Create shared entities before rendering when the host owns their state.
//!
//! ```ignore
//! ui! { div { {cx.new(|cx| PropertyGrid::new(source.clone(), cx).split_ratio(0.55))} } }
//! ```
mod collapse_motion;
mod geometry;
mod model;
mod property;
mod rows;
mod search;
pub use model::*;
pub use property::*;

mod view;
pub use view::*;

use guiraffe_core::widget_spec;
mod widget_specs;

/// Register the tree list and property grid for document authoring.
pub fn init(cx: &mut guiraffe_gpui::App) {
    if !cx.has_global::<guiraffe_core::GuiraffeTheme>() {
        guiraffe_components::kit::init(cx);
    }
    view::document::register(cx);
}
