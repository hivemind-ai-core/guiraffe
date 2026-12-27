//! RetainedQuads: thousands of rectangles, which may overlap, painted as one scene entry
//! and kept from frame to frame (a piano roll's grid lines, notes and velocity stems, a
//! heat map's cells, a waveform's bars).
//!
//! Painting a rectangle on its own costs a bounds tree insertion to order it against what
//! it overlaps, and the scene then sorts by those orders; at ten thousand overlapping
//! rectangles that is most of a frame. A `RetainedQuads` goes into the scene once, ordered
//! by the box around all of its rectangles, and draws them in the order you pushed them,
//! each over the ones before it. What you paint before it is drawn below it and what you
//! paint after it above it, so it layers like any other paint.
//!
//! It keeps its rectangles (in device pixels) between frames, with the origin you painted
//! them at. A frame in which nothing changed copies them into the scene, moved with the
//! element if layout moved it; [`RetainedQuads::invalidate`] after an edit, a
//! scroll or a zoom builds them again from your closure, reusing the buffer from the build
//! before, so neither allocates. A new scale factor, clip or opacity rebuilds on its own.
//!
//! There are no hitboxes: hit test with your own index of what you drew (the `RectIndex`
//! and hit blocks). For items that also draw text and paths, use the
//! [`CachedCanvas`](crate::CachedCanvas), which batches runs of rectangle-only items the
//! same way. See `docs/guides/quad-batches.md`.

use guiraffe_core::PaintContext;
use guiraffe_gpui::{Pixels, Point, QuadBatch, QuadBatchBuilder};

/// Rectangles painted as one batch and kept between frames. See the [module docs](self).
#[derive(Debug, Clone, Default)]
pub struct RetainedQuads {
    batch: QuadBatch,
    stale: bool,
    builds: u64,
}

impl RetainedQuads {
    /// An empty batch, built on its first paint.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks what was built as out of date: the next [`paint`](Self::paint) builds it
    /// again. Call after any change to what the build closure would push.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// How many rectangles the last build pushed.
    pub fn len(&self) -> usize {
        self.batch.len()
    }

    /// Whether the last build pushed nothing.
    pub fn is_empty(&self) -> bool {
        self.batch.is_empty()
    }

    /// How many times the batch has been built: for tests and overlays.
    pub fn builds(&self) -> u64 {
        self.builds
    }

    /// Paints the rectangles for an element at `origin` (window pixels; a canvas's
    /// `bounds.origin`). Builds them first from `build` (window pixels, in drawing order,
    /// pushed for the element at `origin`) when invalidated, never built, built under another
    /// scale factor, clip or opacity, or when the element moved by a fraction of a device
    /// pixel. Otherwise it copies what was built, moved with the element when layout moved
    /// it. Returns whether it built. Only call this during the paint phase (from a canvas's
    /// paint closure).
    pub fn paint(
        &mut self,
        p: &mut PaintContext<'_>,
        origin: Point<Pixels>,
        build: impl FnOnce(&mut QuadBatchBuilder<'_>),
    ) -> bool {
        if !self.stale && p.paint_quad_batch(&mut self.batch, origin) {
            return false;
        }
        p.build_quad_batch(&mut self.batch, origin, build);
        p.paint_quad_batch(&mut self.batch, origin);
        self.stale = false;
        self.builds += 1;
        true
    }
}
