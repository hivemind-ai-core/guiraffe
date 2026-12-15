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

pub use guiraffe_gpui::{CursorBitmap, CustomCursor, CustomCursorError, CustomCursorId};
use guiraffe_gpui::{CursorStyle, InteractiveElement, Styled, point, px, size};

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

/// Any cursor an element can show: a standard style, a built-in image, or the host's own image.
///
/// What host APIs take where a cursor is configurable (`guiraffe_timeline::ClipZone::cursor`),
/// so a host can ask for any of the three. A `CursorStyle`, `BuiltinCursor` or `CustomCursor`
/// converts with `.into()`. Cheap to clone (a custom image is one `Arc`); equal when the style,
/// built-in or image id is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cursor {
    /// A standard system cursor.
    Style(CursorStyle),
    /// One of GUIraffe's images.
    Builtin(BuiltinCursor),
    /// The host's image, built once and cloned.
    Custom(CustomCursor),
}

impl Default for Cursor {
    fn default() -> Self {
        Self::Style(CursorStyle::Arrow)
    }
}

impl From<CursorStyle> for Cursor {
    fn from(style: CursorStyle) -> Self {
        Self::Style(style)
    }
}

impl From<BuiltinCursor> for Cursor {
    fn from(cursor: BuiltinCursor) -> Self {
        Self::Builtin(cursor)
    }
}

impl From<CustomCursor> for Cursor {
    fn from(cursor: CustomCursor) -> Self {
        Self::Custom(cursor)
    }
}

impl From<&CustomCursor> for Cursor {
    fn from(cursor: &CustomCursor) -> Self {
        Self::Custom(cursor.clone())
    }
}

impl Cursor {
    /// The standard style shown where images are not: the style itself, or an image's fallback.
    pub fn style(&self) -> CursorStyle {
        match self {
            Self::Style(style) => *style,
            Self::Builtin(cursor) => cursor.fallback(),
            Self::Custom(cursor) => cursor.fallback(),
        }
    }

    /// The image, if any (`None` for a style, or a built-in whose artwork failed to parse).
    pub fn image(&self) -> Option<&CustomCursor> {
        match self {
            Self::Style(_) => None,
            Self::Builtin(cursor) => cursor.cursor(),
            Self::Custom(cursor) => Some(cursor),
        }
    }
}

/// Shows a [`BuiltinCursor`] or any [`Cursor`] on an element.
pub trait CursorExt: InteractiveElement + Styled + Sized {
    /// Show `cursor` while the element is hovered: its image where the platform can, else its
    /// standard style. Clones the image handle (no image is built or rasterized here).
    fn with_cursor(self, cursor: &Cursor) -> Self {
        let this = self.cursor(cursor.style());
        match cursor.image() {
            Some(image) => this.custom_cursor(image),
            None => this,
        }
    }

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
