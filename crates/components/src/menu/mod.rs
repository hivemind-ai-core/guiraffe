//! Popup menus: [`PopupMenu`] itself, a button's [`DropdownMenu`], a right-click
//! [`ContextMenu`] and the application [`AppMenuBar`].
use gpui::App;

mod app_menu_bar;
mod context_menu;
mod dropdown_menu;
mod item;
mod popup_menu;
mod row;
mod section;

pub use app_menu_bar::AppMenuBar;
pub(crate) use context_menu::ContextMenuHandle;
pub use context_menu::{ContextMenu, ContextMenuExt, ContextMenuState};
pub use dropdown_menu::DropdownMenu;
pub use item::PopupMenuItem;
pub use popup_menu::{MenuEvent, PopupMenu};
pub(crate) use row::MenuRow;
pub(crate) use section::menu_highlight;

pub(crate) fn init(cx: &mut App) {
    app_menu_bar::init(cx);
    popup_menu::init(cx);
}
