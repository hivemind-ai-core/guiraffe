//! Layout primitives for GUIraffe.
//!
//! The widgets here answer "where does this go" and nothing else: they place
//! the children they are given, and they hand every styling decision the
//! caller makes straight to GPUI. The API follows Mantine, so a design that
//! reads `Stack`, `Group`, `Grid` and `Container` reads the same here.
//!
//! ```
//! use guiraffe_layout::{Align, Col, Grid, Group, Justify, Size, Stack};
//!
//! let page = Stack::new()
//!     .gap(Size::Md)
//!     .align(Align::Stretch)
//!     .child(Group::new().justify(Justify::Between).child("title"))
//!     .child(
//!         Grid::new()
//!             .child(Col::span(6).child("left"))
//!             .child(Col::span(6).child("right")),
//!     );
//! ```
//!
//! A declarative builder example using `guiraffe_ui::ui`:
//!
//! ```ignore
//! ui! { Center { min_height: px(100.) AspectRatio(2.0) { Space { width: Size::Sm } } } }
//! ```
//!
//! # Tokens
//!
//! Sizes come from [`Size`], the scale `guiraffe-core` owns: the same tokens
//! the theme and the palette use, so a gap here means what a gap means
//! everywhere else in GUIraffe.
//!
//! # Shapes
//!
//! The widgets come in the two shapes the house style asks for. A component is
//! stateless and cheap: [`Stack`], [`Group`], [`Flex`], [`Grid`], [`Container`],
//! [`Center`], [`AspectRatio`], [`Space`], [`AppShell`] and the rest. A control
//! keeps state that outlives a frame: [`Splitter`] takes a
//! [`SplitterState`] the application owns, so the pane sizes can be stored
//! and restored.
//!
//! # Responsiveness
//!
//! [`Breakpoint`] and [`Responsive`] decide which value a widget uses at a
//! given width. The rules are pure, so they can be tested without a window.
//! A widget reads the width of the window by default; a caller that knows the
//! width of its own container can say so with [`ContainerWidth`].

/// GPUI under the name its derive macros expect.
///
/// The `IntoElement` derive that ships with GPUI expands to paths that start
/// at `gpui::`, so the crate has to answer to that name. `gpui-kit` re-exports
/// GPUI in full, which is what this alias points at.
pub(crate) use guiraffe_gpui as gpui;

mod align;
mod chrome;
/// Scrolling blocks moved from Kit: scrollbar, bounce, edge mask, auto-scroll.
pub mod scroll;
/// The resizable panel engine under [`Splitter`] (Kit's `resizable`).
pub mod splitter_engine {
    pub use crate::splitter::engine::*;
}
/// The variable-size list along one axis, with an entity's own row renderer. See also
/// [`VirtualList`](crate::VirtualList).
pub mod virtual_list {
    pub use crate::virtualised::list::*;
}
pub use chrome::{
    ChromeColors, ChromeRadius, ChromeTheme, ChromeTokens, ResizableTheme, ScrollbarTheme,
    init as init_chrome,
};

// Short paths used throughout the crate.
pub(crate) use chrome::ChromeTheme as Theme;
pub(crate) use guiraffe_gpui::{
    AxisExt, ElementExt, InteractiveElementExt, OngoingScrollExt, StyledExt, TestSupportExt,
    h_flex, v_flex,
};
pub(crate) use guiraffe_motion::kit::animation;
pub(crate) use scroll::{ScrollBounceMotion, ScrollbarHandle, overscroll, scroll_bounce};
pub(crate) use splitter::engine as resizable;
mod app_shell;
mod aspect_ratio;
mod center;
mod compose;
mod container;
mod data_ui;
mod divider;
mod flex;
mod grid;
mod group;
mod layers;
mod responsive;
mod scroll_area;
mod simple_grid;
mod space;
mod splitter;
mod splitter_limits;
mod stack;
mod style;
mod theme;
mod tokens;
mod virtualised;
mod widget_specs;
mod width;
use guiraffe_core::widget_spec;

/// Install what the layout widgets need before they are shown.
///
/// The widgets draw their rules and their dimmed text from the core theme,
/// so this installs that theme. It also installs the store the layout
/// widgets keep their sizes in, unless the application has installed one of
/// its own. It is idempotent: calling it twice changes nothing.
pub fn init(cx: &mut guiraffe_gpui::App) {
    if !cx.has_global::<guiraffe_core::GuiraffeTheme>() {
        guiraffe_core::init(cx);
    }
    init_chrome(cx);
    data_ui::register(cx);
    if cx.try_global::<LayoutStore>().is_none() {
        cx.set_global(LayoutStore::in_memory());
    }
}

pub use align::{Align, Justify};
pub use app_shell::{AppShell, AppShellEvent, AppShellState};
pub use aspect_ratio::AspectRatio;
pub use center::Center;
pub use compose::{
    Decorate, Decorated, Fused, FusedCell, FusedKey, FusedPainter, FusedPlace, LivePainter,
    PaintView, Painter, PulsePainter, Region, live_view, paint_view, pulse_view, region,
};
pub use container::Container;
pub use divider::{Divider, LabelPosition};
pub use flex::{Flex, FlexDirection};
pub use grid::{Col, DEFAULT_COLUMNS, Grid, GridPlacement, Span};
pub use group::Group;
pub use guiraffe_core::Orientation;
pub use guiraffe_geometry::extent::{Extents, Kinetic, Scroll, ScrollPhysics};
pub use layers::{LayerRouting, LayerSlot, Layers, LayersEvent, LayersState, layer_view};
pub use responsive::{Breakpoint, Responsive};
pub use scroll_area::ScrollArea;
pub use simple_grid::{SimpleGrid, columns_for_min_width};
pub use space::Space;
pub use splitter::{
    LayoutPersist, LayoutStore, MemoryPersist, Splitter, SplitterEvent, SplitterSizes,
    SplitterState, layout_store,
};
pub use stack::Stack;
pub use tokens::Size;
pub use virtualised::{
    Overview, ScrollChange, ScrollState, ScrollSync, Source as ScrollSource, VirtualGrid,
    VirtualList, VirtualProbe, VirtualStats,
};
pub use width::{ContainerWidth, ContainerWidthState};
