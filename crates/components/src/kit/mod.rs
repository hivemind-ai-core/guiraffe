//! The styled controls absorbed from GPUI Kit (#299), with their headless halves in [`base`].
//! Phase 2 turns each into the one GUIraffe control and empties this module.
// Kit code as it moved (plan #299 R3): its lint debt is allowed here and paid off in Phase 2.
#![allow(
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::unwrap_used,
    clippy::arc_with_non_send_sync,
    clippy::let_underscore_future,
    clippy::reversed_empty_ranges,
    clippy::single_range_in_vec_init
)]

pub mod base;
use gpui::App;

mod component_traits;
mod element_ext;
pub mod global_state;
mod guiraffe;
mod icon;
mod index_path;
mod root;
mod styled;
mod touch_selection;
mod virtual_list;
mod window_border;
mod window_ext;

pub(crate) mod actions {
    pub use crate::kit::base::actions::*;
}

pub mod avatar;
pub mod badge;
pub mod button;
pub mod checkbox;
pub mod color_picker;
pub use guiraffe_text::description_list;
pub mod dialog;
pub use guiraffe_text::highlighter;
pub mod history;
pub mod hover_card;
pub mod input;
mod input_menu;
pub mod kbd;
pub mod list;
pub mod menu;
pub mod notification;
pub mod popover;
pub mod progress;
pub mod resizable;
pub mod scroll;
pub mod searchable_list;
pub mod select;
// Private: the loading row of `list`.
#[allow(dead_code)]
mod skeleton;
// Private: the colour picker separators.
#[allow(dead_code)]
mod separator;
// Hidden: the rotating loading icon of Button, Input, `guiraffe_components` icon buttons
// and overlay veils. It folds into `guiraffe_components::Loader` in #299 WP11.
#[doc(hidden)]
pub mod spinner;
// Hidden: the dock's tab bar and the colour picker's panel switch (the public Tabs are deleted, #299 D4).
#[doc(hidden)]
pub mod tab;
// Hidden: text labels of the completion menu and search bar.
#[doc(hidden)]
pub mod label;
// Hidden: the colour picker's channel sliders and guiraffe-tree's property slider
// still draw it; they move to `ValueControl` in #299 Phase 2 (D4).
pub mod sheet;
#[doc(hidden)]
pub mod slider;
pub mod switch;
pub mod text;
pub mod text_menu;
pub mod theme;
pub mod tooltip;

pub use crate::kit::Disableable;
pub use crate::kit::base::Root;
pub use crate::kit::base::animation;
pub use crate::kit::base::open_window;
pub use crate::kit::base::{
    AxisExt, Edges, FocusTrapElement, InteractiveElementExt, LengthExt, Measure, OngoingScrollExt,
    Placement, Side, measure, measure_if,
};
pub use element_ext::*;
pub use global_state::GlobalState;
pub use icon::*;
pub use index_path::IndexPath;
pub use input::{Rope, RopeExt, RopeLines};
pub use resizable::{
    ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState, h_resizable,
    resizable_panel, resize_handle, resize_handle_appearance, v_resizable,
};
pub use styled::*;
pub use text_menu::{TextMenu, TextMenuItem, TextMenuSpec};
pub use theme::*;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};
pub use window_border::{WindowBorder, window_border, window_corner_radii, window_paddings};
pub use window_ext::WindowExt;

/// The height of the window title bar overlays keep clear of.
pub const TITLE_BAR_HEIGHT: gpui::Pixels = gpui::px(34.);

/// Initialize the components.
///
/// You must initialize the components at your application's entry point.
/// Initializing again is a no-op: it keeps the theme, key bindings and
/// defaults the app has set since.
pub fn init(cx: &mut App) {
    if guiraffe::initialized(cx) {
        return;
    }
    // Keep a theme the app applied before initializing the controls.
    let applied = cx.try_global::<guiraffe_core::GuiraffeTheme>().cloned();
    guiraffe_core::init(cx);
    if let Some(theme) = applied {
        guiraffe_core::apply(theme, cx);
    }
    theme::init(cx);
    global_state::init(cx);
    root::init(cx);
    crate::kit::base::init(cx);
    input::init(cx);
    sheet::init(cx);
    list::init(cx);
    notification::init(cx);
    popover::init(cx);
    menu::init(cx);
    tooltip::init(cx);
    cx.set_global(guiraffe_layout::splitter_engine::ThemedHandleAppearance(
        resizable::resize_handle_appearance(),
    ));
    // Last: the layer writes the GUIraffe theme into the Kit theme `theme::init` installed.
    guiraffe::init(cx);
}

/// Draws a frame that re-renders every view. GPUI Fast replays retained
/// subtrees when nothing was invalidated, so a bare `window.draw` in a test
/// would skip `render`/`paint` and any side-channel recording they do.
#[cfg(test)]
pub(crate) fn test_redraw(window: &mut gpui::Window, cx: &mut gpui::App) {
    window.refresh();
    window.draw(cx).clear(cx);
}
