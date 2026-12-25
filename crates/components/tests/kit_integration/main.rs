//! The component crate's integration tests, in one binary.
//!
//! Each file under `tests/` is a binary of its own, linked with GPUI and
//! every component, so these are modules of one.

// Kit tests as they moved (plan #299 R3).
#![allow(clippy::unwrap_used)]

mod accent_fill_rows;
mod controlled_change_callbacks;
