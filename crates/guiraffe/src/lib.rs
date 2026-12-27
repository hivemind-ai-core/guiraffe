//! GUIraffe: one dependency for GPUI and the GUIraffe crates.
//!
//! [`gpui`] is GUIraffe's GPUI fork (`guiraffe-gpui`); the core crates are always here and the
//! larger blocks and controls are behind a feature each (`full` enables all but `devtools`).
//!
//! ```no_run
//! use guiraffe::gpui::{App, Window};
//! use guiraffe::core::GuiraffeTheme;
//! ```

#[cfg(feature = "calendar")]
pub use guiraffe_calendar as calendar;
#[cfg(feature = "charts")]
pub use guiraffe_charts as charts;
#[cfg(feature = "chat")]
pub use guiraffe_chat as chat;
#[cfg(feature = "code")]
pub use guiraffe_code as code;
#[cfg(feature = "commands")]
pub use guiraffe_commands as commands;
pub use guiraffe_components as components;
pub use guiraffe_core as core;
#[cfg(feature = "datagrid")]
pub use guiraffe_datagrid as datagrid;
#[cfg(feature = "devtools")]
pub use guiraffe_devtools as devtools;
#[cfg(feature = "dnd")]
pub use guiraffe_dnd as dnd;
#[cfg(feature = "flamegraph")]
pub use guiraffe_flamegraph as flamegraph;
#[cfg(feature = "flow")]
pub use guiraffe_flow as flow;
pub use guiraffe_gpui as gpui;
pub use guiraffe_icons as icons;
pub use guiraffe_inputs as inputs;
pub use guiraffe_layout as layout;
#[cfg(feature = "markdown")]
pub use guiraffe_markdown as markdown;
#[cfg(feature = "mcp")]
pub use guiraffe_mcp as mcp;
#[cfg(feature = "mermaid")]
pub use guiraffe_mermaid as mermaid;
pub use guiraffe_motion as motion;
pub use guiraffe_overlays as overlays;
pub use guiraffe_router as router;
#[cfg(feature = "sheet")]
pub use guiraffe_sheet as sheet;
pub use guiraffe_state as state;
#[cfg(feature = "timeline")]
pub use guiraffe_timeline as timeline;
#[cfg(feature = "tray")]
pub use guiraffe_tray as tray;
#[cfg(feature = "tree")]
pub use guiraffe_tree as tree;
pub use guiraffe_ui as ui;
pub use guiraffe_windows as windows;
