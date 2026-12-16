//! Kit's integration tests, in one binary.
//!
//! Each file under `tests/` is a binary of its own, linked with all of GPUI
//! and every component -- about 230 MB apiece in a debug build, thirty of
//! them. So they are modules of this one, and a module is compiled where
//! the features it needs are on, which is what each file's `[[test]]` entry
//! used to say with `required-features`.
//!
//! Two stay targets of their own. `rendering` needs a real renderer and its
//! own harness, and is selected with `--test rendering`. `ui` is the example
//! the testing guide shows and tells a reader to copy as a `tests/ui.rs` of
//! their own, beside `tests/common/mod.rs`, so it stays in that shape.

#[cfg(feature = "test-support")]
#[path = "../common/mod.rs"]
mod common;

mod assets;
#[cfg(feature = "test-support")]
mod collection_steps;
#[cfg(feature = "test-support")]
mod collections;
#[cfg(feature = "test-support")]
mod components;
#[cfg(feature = "test-support")]
mod composition_helpers;
#[cfg(feature = "test-support")]
mod control_steps;
#[cfg(feature = "test-support")]
mod controls;
#[cfg(feature = "test-support")]
mod date_picker;
#[cfg(feature = "test-support")]
mod dock;
#[cfg(feature = "test-support")]
mod environment;
#[cfg(feature = "test-support")]
mod event_helpers;
mod exports;
#[cfg(feature = "test-support")]
mod input;
#[cfg(feature = "test-support")]
mod input_focus;
#[cfg(feature = "test-support")]
mod interactions;
#[cfg(feature = "test-support")]
mod lifecycle;
#[cfg(feature = "test-support")]
mod menu;
#[cfg(feature = "test-support")]
mod overlays;
#[cfg(feature = "test-support")]
mod painted_text;
#[cfg(feature = "test-support")]
mod query_helpers;
#[cfg(feature = "test-support")]
mod root;
#[cfg(feature = "test-support")]
mod test_macro;
#[cfg(feature = "test-support")]
mod text_selection;
mod touch_selection;
#[cfg(feature = "test-support")]
mod window;
