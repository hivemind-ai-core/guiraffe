//! Window-local overlays: modals, drawers, toasts, popovers, menus and the spotlight.
//!
//! Call [`init`] before opening windows. `guiraffe_core::open_window` mounts a Root automatically;
//! with guiraffe-windows, return [`root`] from the window builder. [`OverlayHost`] owns a window's
//! modals, drawer and toasts.
//!
//! A Rust `ui!` example. Create shared entities before rendering when the host owns their state.
//!
//! ```ignore
//! ui! { Affix { position: ToastPosition::TopRight; offset: Size::Sm LoadingOverlay { visible: false } } }
//! ```
mod confirm;
mod data_ui;
mod document_services;
mod drawer;
mod host;
mod kit_surfaces;
pub mod position;
pub mod search;
pub mod stack;
pub mod toast;
pub use confirm::ConfirmResult;
pub use drawer::{Drawer, DrawerPanel};
pub use guiraffe_components::kit::menu::{ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu};
pub use guiraffe_components::kit::{hover_card::HoverCard, popover::Popover, tooltip::Tooltip};
pub use host::{ContextBuilder, OverlayError, OverlayHost, init, root};
mod widgets;
pub use widgets::{Affix, LoadingOverlay};
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod spotlight;
pub use spotlight::{
    Spotlight, SpotlightAction, SpotlightDrag, SpotlightEvent, SpotlightPresentation,
    SpotlightState,
};
#[cfg(test)]
mod gpui_tests;

/// Mantine-style name for the window-local modal manager.
pub type Modals = OverlayHost;
pub mod modals;
pub mod notifications;
pub use host::OverlayError as Error;
mod floating;
pub use floating::FloatingTooltip;

mod modal;
pub use modal::{
    Modal, ModalAction, ModalClose, ModalContent, ModalDescription, ModalFooter, ModalHeader,
    ModalTitle,
};

use guiraffe_core::widget_spec;
mod widget_specs;
