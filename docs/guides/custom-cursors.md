# Custom cursors

GPUI's `CursorStyle` names only system cursors. For anything else (a loop handle, a scrub tool, a
pencil) show an image: a `CustomCursor` is an image plus a hotspot, with a standard `CursorStyle`
to fall back to.

```rust
use guiraffe_core::cursor::{BuiltinCursor, CursorExt as _, CustomCursor};

// A built-in: Loop/Repeat, for a clip's loop handle (falls back to ResizeLeftRight).
div().id("loop-handle").builtin_cursor(BuiltinCursor::Loop)

// Your own: build once (a static LazyLock or view state), clone where it is shown.
static PENCIL: LazyLock<Option<CustomCursor>> = LazyLock::new(|| {
    CustomCursor::from_svg(PENCIL_SVG, size(px(20.), px(20.)), point(px(1.), px(19.)), CursorStyle::Crosshair).ok()
});
div().cursor(CursorStyle::Crosshair).when_some(PENCIL.as_ref(), |d, c| d.custom_cursor(c))

// From paint code with your own hitbox, like set_cursor_style:
window.set_custom_cursor(&cursor, &hitbox);
```

- **Host zones.** APIs where the host picks a cursor take `guiraffe_core::cursor::Cursor`, an
  enum of a `CursorStyle`, a `BuiltinCursor` or a `CustomCursor` (all convert with `.into()`).
  A TracksView `ClipZone`'s `cursor` is one: a clip's right edge can show `BuiltinCursor::Loop`
  on its upper half and `CursorStyle::ResizeLeftRight` on its lower half. Elements show any
  `Cursor` with `.with_cursor(&cursor)`. `Canvas::cursor` still returns a plain `CursorStyle`:
  while a drag is active it sets a window-wide cursor, for which GPUI has no image request yet.
- **Size and hotspot are logical pixels** (at most 256 a side). The image is rasterized at the
  window's scale factor, so it is crisp on HiDPI displays.
- **Cached once per image.** An SVG is parsed when the cursor is built and rasterized on first use
  at each scale factor (quarter steps); the platform builds its native cursor once per image and
  scale. Clones share all of it, so build each image once. `CustomCursor::from_bitmaps` takes
  ready rasters per scale instead (premultiplied ARGB words, `CursorBitmap`).
- **Fallback.** Where images are not shown the element shows `fallback()`. Images are shown on
  Linux X11 (RENDER extension) and Wayland (a `wl_shm` cursor surface; the buffer scale is the
  output's integer scale, and a raster that scale does not divide falls back). macOS and Windows
  always show the fallback: their GPUI backends are the unpatched crates.io builds
  (`gpui-fast-macos`, `gpui-fast-windows`) with no image cursor support, and `CursorStyle` is not
  extended because those builds match on it exhaustively.
- **Tests.** The headless test platform shows the fallback. `cx.set_custom_cursors_supported(true)`
  makes it show images; `cx.active_cursor()` returns the style and the shown image's id, and
  `simulate_hover_status_change(true)` lets a test window set the cursor at all. See
  `crates/core/tests/custom_cursor.rs`.
