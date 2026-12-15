//! Custom cursor images: an image with a hotspot, drawn at the window's scale factor, with a
//! standard [`CursorStyle`] to fall back to where the platform cannot show images.
//!
//! A [`CustomCursor`] is cheap to clone (one `Arc`) and is identified by a [`CustomCursorId`]
//! unique to the process, so a platform can build its native cursor once per image and scale
//! and reuse it. Request one with [`Window::set_custom_cursor`](crate::Window::set_custom_cursor)
//! or an element's `custom_cursor`.

use crate::{CursorStyle, Pixels, Point, Size};
use parking_lot::Mutex;
use resvg::tiny_skia::{Pixmap, Transform};
use smallvec::SmallVec;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// The identity of a [`CustomCursor`] image, unique for the life of the process. Clones of a
/// cursor share it; platforms key their native cursor caches by it and the scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CustomCursorId(u64);

impl CustomCursorId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// The raw id.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

/// One raster of a cursor image for a scale factor: premultiplied ARGB, one native-endian `u32`
/// per pixel (`0xAARRGGBB`; BGRA bytes on little-endian), rows top to bottom with no padding.
/// The format X11 RENDER `ARGB32` pictures and Wayland `wl_shm` `Argb8888` buffers take.
#[derive(Debug, PartialEq, Eq)]
pub struct CursorBitmap {
    /// Width in device pixels.
    pub width: u32,
    /// Height in device pixels.
    pub height: u32,
    /// The hotspot in device pixels, inside the bitmap.
    pub hotspot: (u32, u32),
    /// `width * height * 4` bytes.
    pub pixels: Box<[u8]>,
}

/// Rasters are cached per scale factor in quarter steps (1, 1.25, 1.5, ... ).
fn scale_key(scale: f32) -> u32 {
    if scale.is_finite() && scale > 0.0 {
        (scale * 4.0).round().clamp(1.0, 64.0) as u32
    } else {
        4
    }
}

enum Source {
    Svg(resvg::usvg::Tree),
    /// Caller rasters, best match by scale.
    Bitmaps(Vec<(f32, Arc<CursorBitmap>)>),
}

struct Inner {
    id: CustomCursorId,
    size: Size<Pixels>,
    hotspot: Point<Pixels>,
    fallback: CursorStyle,
    source: Source,
    /// SVG rasters by [`scale_key`]; a cursor is drawn at one or two scales in practice.
    rasters: Mutex<SmallVec<[(u32, Arc<CursorBitmap>); 2]>>,
}

/// A cursor drawn from an image, with a hotspot and a standard cursor to fall back to.
///
/// Build it once per image (a `static` `LazyLock`, or state the view keeps) and clone it where
/// it is requested: the id, the parsed image and the rasters are shared, so each image is
/// parsed once and rasterized once per scale factor.
///
/// Platforms: X11 (RENDER extension) and Wayland (a `wl_shm` cursor surface) show the image;
/// macOS, Windows, the web and the headless test platform show [`fallback`](Self::fallback).
#[derive(Clone)]
pub struct CustomCursor(Arc<Inner>);

impl std::fmt::Debug for CustomCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomCursor")
            .field("id", &self.0.id)
            .field("size", &self.0.size)
            .field("hotspot", &self.0.hotspot)
            .field("fallback", &self.0.fallback)
            .finish()
    }
}

impl PartialEq for CustomCursor {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl Eq for CustomCursor {}

/// Why a cursor image could not be built.
#[derive(Debug, thiserror::Error)]
pub enum CustomCursorError {
    /// The SVG did not parse.
    #[error("cursor SVG did not parse: {0}")]
    Svg(#[from] resvg::usvg::Error),
    /// The size is empty, or larger than 256 logical pixels on a side.
    #[error("cursor size {0:?} is empty or larger than 256 px")]
    Size(Size<Pixels>),
    /// The hotspot lies outside the image.
    #[error("cursor hotspot {0:?} lies outside the image")]
    Hotspot(Point<Pixels>),
    /// A bitmap's hotspot lies outside the bitmap.
    #[error("cursor bitmap hotspot {hotspot:?} lies outside its {width}x{height} pixels")]
    BitmapHotspot {
        /// The hotspot given, in device pixels.
        hotspot: (u32, u32),
        /// The bitmap's width.
        width: u32,
        /// The bitmap's height.
        height: u32,
    },
    /// A bitmap's pixel buffer does not match its size, or no bitmap was given.
    #[error("cursor bitmap has {got} bytes, expected {expected}")]
    Bitmap {
        /// Bytes given.
        got: usize,
        /// `width * height * 4`.
        expected: usize,
    },
}

const MAX_SIDE: f32 = 256.0;

fn check(size: Size<Pixels>, hotspot: Point<Pixels>) -> Result<(), CustomCursorError> {
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    if !(w > 0.0 && h > 0.0 && w <= MAX_SIDE && h <= MAX_SIDE) {
        return Err(CustomCursorError::Size(size));
    }
    let (x, y) = (f32::from(hotspot.x), f32::from(hotspot.y));
    if !(x >= 0.0 && y >= 0.0 && x < w && y < h) {
        return Err(CustomCursorError::Hotspot(hotspot));
    }
    Ok(())
}

impl CustomCursor {
    /// A cursor drawn from SVG, `size` logical pixels (the SVG is scaled to fit), with the click
    /// point at `hotspot` (logical pixels from the top left). The SVG is parsed now and
    /// rasterized on first use at each scale factor.
    pub fn from_svg(
        svg: &[u8],
        size: Size<Pixels>,
        hotspot: Point<Pixels>,
        fallback: CursorStyle,
    ) -> Result<Self, CustomCursorError> {
        check(size, hotspot)?;
        let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default())?;
        Ok(Self::new(size, hotspot, fallback, Source::Svg(tree)))
    }

    /// A cursor from ready rasters: `(scale factor, bitmap)` pairs, each bitmap drawn for its
    /// scale (a 16 px cursor is 32 device pixels at scale 2). The platform takes the raster for
    /// the smallest scale at or above the window's, else the largest. `size` and `hotspot` are
    /// logical, as for [`from_svg`](Self::from_svg).
    pub fn from_bitmaps(
        bitmaps: impl IntoIterator<Item = (f32, CursorBitmap)>,
        size: Size<Pixels>,
        hotspot: Point<Pixels>,
        fallback: CursorStyle,
    ) -> Result<Self, CustomCursorError> {
        check(size, hotspot)?;
        let mut list = Vec::new();
        for (scale, bitmap) in bitmaps {
            let expected = bitmap.width as usize * bitmap.height as usize * 4;
            if bitmap.pixels.len() != expected || expected == 0 {
                return Err(CustomCursorError::Bitmap {
                    got: bitmap.pixels.len(),
                    expected,
                });
            }
            if bitmap.hotspot.0 >= bitmap.width || bitmap.hotspot.1 >= bitmap.height {
                return Err(CustomCursorError::BitmapHotspot {
                    hotspot: bitmap.hotspot,
                    width: bitmap.width,
                    height: bitmap.height,
                });
            }
            list.push((scale, Arc::new(bitmap)));
        }
        if list.is_empty() {
            return Err(CustomCursorError::Bitmap {
                got: 0,
                expected: 0,
            });
        }
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Self::new(size, hotspot, fallback, Source::Bitmaps(list)))
    }

    fn new(
        size: Size<Pixels>,
        hotspot: Point<Pixels>,
        fallback: CursorStyle,
        source: Source,
    ) -> Self {
        Self(Arc::new(Inner {
            id: CustomCursorId::next(),
            size,
            hotspot,
            fallback,
            source,
            rasters: Mutex::new(SmallVec::new()),
        }))
    }

    /// This image's identity, shared by its clones.
    pub fn id(&self) -> CustomCursorId {
        self.0.id
    }

    /// The logical size.
    pub fn size(&self) -> Size<Pixels> {
        self.0.size
    }

    /// The logical hotspot.
    pub fn hotspot(&self) -> Point<Pixels> {
        self.0.hotspot
    }

    /// The standard cursor shown where images are not supported.
    pub fn fallback(&self) -> CursorStyle {
        self.0.fallback
    }

    /// The raster for `scale_factor`. SVG cursors rasterize once per scale (in quarter steps)
    /// and return the cached raster after; `None` only if rasterizing failed.
    pub fn bitmap(&self, scale_factor: f32) -> Option<Arc<CursorBitmap>> {
        match &self.0.source {
            Source::Bitmaps(list) => {
                let pick = list
                    .iter()
                    .find(|(scale, _)| *scale >= scale_factor - 0.01)
                    .or(list.last());
                pick.map(|(_, bitmap)| bitmap.clone())
            }
            Source::Svg(tree) => {
                let key = scale_key(scale_factor);
                let mut rasters = self.0.rasters.lock();
                if let Some((_, bitmap)) = rasters.iter().find(|(k, _)| *k == key) {
                    return Some(bitmap.clone());
                }
                let bitmap = Arc::new(rasterize(
                    tree,
                    self.0.size,
                    self.0.hotspot,
                    key as f32 / 4.0,
                )?);
                rasters.push((key, bitmap.clone()));
                Some(bitmap)
            }
        }
    }

    /// How many SVG rasters are cached (test support for the once-per-scale cache).
    #[doc(hidden)]
    pub fn cached_rasters(&self) -> usize {
        self.0.rasters.lock().len()
    }
}

fn rasterize(
    tree: &resvg::usvg::Tree,
    logical: Size<Pixels>,
    hotspot: Point<Pixels>,
    scale: f32,
) -> Option<CursorBitmap> {
    let width = (f32::from(logical.width) * scale).ceil().max(1.0) as u32;
    let height = (f32::from(logical.height) * scale).ceil().max(1.0) as u32;
    let mut pixmap = Pixmap::new(width, height)?;
    let svg = tree.size();
    let transform = Transform::from_scale(
        width as f32 / svg.width().max(f32::EPSILON),
        height as f32 / svg.height().max(f32::EPSILON),
    );
    resvg::render(tree, transform, &mut pixmap.as_mut());
    // tiny-skia is premultiplied RGBA bytes; cursors take premultiplied ARGB words.
    let mut pixels = pixmap.take().into_boxed_slice();
    for px in pixels.chunks_exact_mut(4) {
        let argb = u32::from_be_bytes([px[3], px[0], px[1], px[2]]);
        px.copy_from_slice(&argb.to_ne_bytes());
    }
    let hx = ((f32::from(hotspot.x) * scale).round() as u32).min(width - 1);
    let hy = ((f32::from(hotspot.y) * scale).round() as u32).min(height - 1);
    Some(CursorBitmap {
        width,
        height,
        hotspot: (hx, hy),
        pixels,
    })
}

/// Makes room in a platform's native cursor cache before one more entry goes in: when it holds
/// `cap` or more, removes every entry `in_use` does not keep and returns their values for the
/// caller to free. Entries in use (the cursor a window shows now) are never evicted, so the
/// cache can exceed `cap` only by the cursors on screen.
#[doc(hidden)]
pub fn evict_cursor_cache<K, V, S>(
    cache: &mut std::collections::HashMap<K, V, S>,
    cap: usize,
    in_use: impl Fn(&K, &V) -> bool,
) -> Vec<V>
where
    K: Eq + std::hash::Hash + Clone,
    S: std::hash::BuildHasher,
{
    if cache.len() < cap {
        return Vec::new();
    }
    let stale: Vec<K> = cache
        .iter()
        .filter(|(key, value)| !in_use(key, value))
        .map(|(key, _)| key.clone())
        .collect();
    stale
        .into_iter()
        .filter_map(|key| cache.remove(&key))
        .collect()
}
