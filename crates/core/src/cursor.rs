//! Cursor images: GUIraffe's built-in cursors, and custom images with a hotspot.
//!
//! [`CustomCursor`] (from the vendored GPUI) is an image plus hotspot and a standard
//! [`CursorStyle`] fallback. It is parsed once, rasterized once per scale factor, and cached;
//! clones share all of it. Show one on an element with `.custom_cursor(&cursor)`, or from paint
//! code with `window.set_custom_cursor(&cursor, &hitbox)`.
//!
//! Platform support: X11 (RENDER) and Wayland (a `wl_shm` cursor surface) show the image at
//! the window's scale. macOS and Windows show the fallback style: their GPUI backends are the
//! unpatched crates.io builds and implement no image cursors. The headless test platform shows
//! the fallback unless a test turns images on (`set_custom_cursors_supported`).
//!
//! ```ignore
//! use guiraffe_core::cursor::{BuiltinCursor, CursorExt as _};
//! // Logic-style clip edge: the upper half sets the loop length.
//! div().id("loop-handle").builtin_cursor(BuiltinCursor::Loop)
//! ```
use std::sync::LazyLock;

pub use gpui_kit::{CursorBitmap, CustomCursor, CustomCursorError, CustomCursorId};
use gpui_kit::{CursorStyle, InteractiveElement, Styled, point, px, size};

/// A cursor image GUIraffe ships.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BuiltinCursor {
    /// A circular arrow, for setting a loop or repeat length (a clip's loop handle). 24 px,
    /// hotspot in the middle; falls back to [`CursorStyle::ResizeLeftRight`].
    Loop,
}

const LOOP_SVG: &str = include_str!("../assets/cursors/loop.svg");

static LOOP: LazyLock<Option<CustomCursor>> = LazyLock::new(|| {
    CustomCursor::from_svg(
        LOOP_SVG.as_bytes(),
        size(px(24.), px(24.)),
        point(px(12.), px(12.)),
        CursorStyle::ResizeLeftRight,
    )
    .ok()
});

impl BuiltinCursor {
    /// The shared cursor, built on first use. `None` only if the shipped artwork failed to
    /// parse, which the crate's tests rule out; [`CursorExt::builtin_cursor`] then shows
    /// [`fallback`](Self::fallback).
    pub fn cursor(self) -> Option<&'static CustomCursor> {
        match self {
            Self::Loop => LOOP.as_ref(),
        }
    }

    /// The standard cursor shown where images are not supported.
    pub fn fallback(self) -> CursorStyle {
        match self {
            Self::Loop => CursorStyle::ResizeLeftRight,
        }
    }

    /// The SVG artwork, for drawing the cursor elsewhere (a legend, a tooltip).
    pub fn svg(self) -> &'static str {
        match self {
            Self::Loop => LOOP_SVG,
        }
    }
}

/// Shows a [`BuiltinCursor`] on an element.
pub trait CursorExt: InteractiveElement + Styled + Sized {
    /// Show `cursor` while the element is hovered (its fallback style where the platform cannot
    /// show images).
    fn builtin_cursor(self, cursor: BuiltinCursor) -> Self {
        match cursor.cursor() {
            Some(image) => self.cursor(cursor.fallback()).custom_cursor(image),
            None => self.cursor(cursor.fallback()),
        }
    }
}

impl<E: InteractiveElement + Styled> CursorExt for E {}
