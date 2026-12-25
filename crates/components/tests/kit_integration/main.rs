//! The component crate's integration tests, in one binary.
//!
//! Each file under `tests/` is a binary of its own, linked with GPUI and
//! every component, so these are modules of one.

#![allow(clippy::unwrap_used, reason = "test assertions")]

mod accent_fill_rows;
mod controlled_change_callbacks;
