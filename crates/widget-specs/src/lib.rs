//! The descriptions of GUIraffe's DataUi widgets: their props, events and defaults, one module per
//! crate. They are data without GPUI, so that `guiraffe-ui`'s build script can write the catalogue
//! and schema from the same source the widgets use. Apps reach them through `guiraffe_ui::catalog`.

pub mod widget_spec;

pub mod calendar;
pub mod charts;
pub mod chat;
pub mod code;
pub mod commands;
pub mod components;
pub mod datagrid;
pub mod dnd;
pub mod flamegraph;
pub mod flow;
pub mod inputs;
pub mod layout;
pub mod markdown;
pub mod mermaid;
pub mod overlays;
pub mod sheet;
pub mod timeline;
pub mod tree;
