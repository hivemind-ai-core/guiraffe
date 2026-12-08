// Added for GUIraffe on top of gpui-fast's scene.
//! Quad batches: many quads, which may overlap, drawn as one scene entry
//! (#277).
//!
//! Every primitive painted outside a layer is put into the scene's bounds
//! tree on its own, to find the draw order that keeps it above what it
//! overlaps, and the scene is then sorted by those orders. For ten thousand
//! overlapping quads (a piano roll's grid lines, notes and velocity stems)
//! that tree and sort are most of a frame.
//!
//! A batch goes into the bounds tree once, with the box around all of its
//! quads, and every quad in it takes that one draw order. Quads of one draw
//! order are drawn in the order they were inserted (the scene's sort is
//! stable and the renderer draws a run of quads as one instanced draw, which
//! blends instances in order), so the batch draws its quads in the order they
//! were pushed, and above or below everything else as a single quad with its
//! bounds would be. The renderer needs no change.
//!
//! The batch keeps its quads, already in device pixels and clipped to the
//! content mask they were built under, in a shared buffer. The scene holds a
//! reference to it, so an unchanged batch painted again (from a cached view,
//! a paint record or a patched frame) costs a reference count and one copy
//! of the quads into the scene's quad list, and a batch built again reuses
//! the buffer it was built in two builds ago.

use std::sync::Arc;

use crate::{
    Bounds, ContentMask, DrawOrder, PaintOperation, PaintQuad, Pixels, Point, Primitive, Quad,
    ScaledPixels, Scene, Window, size,
};

/// A batch of quads as the scene holds it: device pixels, clipped to `mask`,
/// all drawn at `order`.
#[derive(Clone, Debug)]
pub(crate) struct QuadRun {
    /// The quads, in drawing order. Their own `order` is not used: the scene
    /// draws them at the run's.
    pub(crate) quads: Arc<Vec<Quad>>,
    /// The box around the quads' bounds, clipped to `mask`: what the bounds
    /// tree orders the run by.
    pub(crate) bounds: Bounds<ScaledPixels>,
    /// The content mask every quad carries.
    pub(crate) mask: ContentMask<ScaledPixels>,
    /// The draw order the scene gave the run.
    pub(crate) order: DrawOrder,
}

impl QuadRun {
    /// The run with `edit` applied to a copy of each quad, and its bounds and
    /// mask worked out again. Allocates: for the paths that move or clip
    /// what was painted (scroll layers, moved views), not for painting a
    /// batch.
    fn mapped(&self, mask: ContentMask<ScaledPixels>, edit: impl Fn(&mut Quad)) -> QuadRun {
        let quads: Vec<Quad> = self
            .quads
            .iter()
            .map(|quad| {
                let mut quad = *quad;
                edit(&mut quad);
                quad.content_mask = mask.clone();
                quad
            })
            .collect();
        QuadRun {
            bounds: quads_bounds(&quads).intersect(&mask.bounds),
            quads: Arc::new(quads),
            mask,
            order: self.order,
        }
    }

    /// The run moved by `delta`.
    pub(crate) fn translated(&self, delta: Point<ScaledPixels>) -> QuadRun {
        let mut mask = self.mask.clone();
        mask.bounds.origin = mask.bounds.origin + delta;
        self.mapped(mask, |quad| quad.bounds.origin = quad.bounds.origin + delta)
    }

    /// The run clipped to `clip` as well as its own mask. Shares the quads
    /// when the clip takes nothing away.
    pub(crate) fn clipped(&self, clip: &Bounds<ScaledPixels>) -> QuadRun {
        let mask = ContentMask {
            bounds: self.mask.bounds.intersect(clip),
        };
        if mask == self.mask {
            return self.clone();
        }
        self.mapped(mask, |_| {})
    }

    /// The run moved by `delta` and clipped to `clip`.
    pub(crate) fn moved(&self, delta: Point<ScaledPixels>, clip: &Bounds<ScaledPixels>) -> QuadRun {
        if delta == Point::default() {
            return self.clipped(clip);
        }
        let mut mask = self.mask.clone();
        mask.bounds.origin = mask.bounds.origin + delta;
        mask.bounds = mask.bounds.intersect(clip);
        self.mapped(mask, |quad| quad.bounds.origin = quad.bounds.origin + delta)
    }

    /// The run moved by `delta` and clipped to `clip`, its quads written
    /// into `buffer`, which is refilled in place when nothing else holds it
    /// (a buffer from two frames ago): moving a kept batch every frame
    /// allocates nothing.
    pub(crate) fn moved_into(
        &self,
        buffer: &mut Arc<Vec<Quad>>,
        delta: Point<ScaledPixels>,
        clip: &Bounds<ScaledPixels>,
    ) -> QuadRun {
        let mut mask = self.mask.clone();
        mask.bounds.origin = mask.bounds.origin + delta;
        mask.bounds = mask.bounds.intersect(clip);
        if Arc::get_mut(buffer).is_none() {
            *buffer = Arc::new(Vec::with_capacity(self.quads.len()));
        }
        if let Some(quads) = Arc::get_mut(buffer) {
            quads.clear();
            quads.extend(self.quads.iter().map(|quad| {
                let mut quad = *quad;
                quad.bounds.origin = quad.bounds.origin + delta;
                quad.content_mask = mask.clone();
                quad
            }));
        }
        QuadRun {
            bounds: quads_bounds(buffer).intersect(&mask.bounds),
            quads: buffer.clone(),
            mask,
            order: self.order,
        }
    }

    /// Each quad as the primitive it draws as, at the run's draw order: for
    /// the code that looks at what a scene draws primitive by primitive.
    pub(crate) fn primitives(&self) -> impl Iterator<Item = Primitive> + '_ {
        self.quads.iter().map(|quad| {
            Primitive::Quad(Quad {
                order: self.order,
                ..*quad
            })
        })
    }
}

/// The box around `quads`' bounds.
fn quads_bounds(quads: &[Quad]) -> Bounds<ScaledPixels> {
    let mut quads = quads.iter();
    let Some(first) = quads.next() else {
        return Bounds::default();
    };
    quads.fold(first.bounds, |bounds, quad| bounds.union(&quad.bounds))
}

impl Scene {
    /// Inserts a batch of quads as one entry: one bounds tree insertion for
    /// the run's bounds (none in a layer, whose draw order it takes), then
    /// its quads appended to the scene's, at that order.
    pub(crate) fn insert_quads(&mut self, mut run: QuadRun) {
        if let Some(capture) = &mut self.capture {
            capture.operations.push(PaintOperation::Quads(run.clone()));
            let clip = capture.clip;
            run = run.clipped(&clip);
        }
        if run.bounds.is_empty() || run.quads.is_empty() {
            return;
        }
        let order = match self.layer_stack.last() {
            Some(order) => *order,
            None => self.primitive_bounds.insert(run.bounds),
        };
        run.order = order;
        self.quads
            .extend(run.quads.iter().map(|quad| Quad { order, ..*quad }));
        self.paint_operations.push(PaintOperation::Quads(run));
    }
}

impl Scene {
    /// Inserts `run` moved by `delta` as what it is equivalent to: a layer
    /// with its bounds holding each of its quads. Scroll layer content is
    /// kept this way, since its tiles and overlay look at it primitive by
    /// primitive.
    pub(crate) fn insert_quads_expanded(&mut self, run: &QuadRun, delta: Point<ScaledPixels>) {
        let mut bounds = run.bounds;
        bounds.origin = bounds.origin + delta;
        self.push_layer(bounds);
        for quad in run.quads.iter() {
            let mut quad = *quad;
            quad.bounds.origin = quad.bounds.origin + delta;
            quad.content_mask.bounds.origin = quad.content_mask.bounds.origin + delta;
            self.insert_primitive(quad);
        }
        self.pop_layer();
    }
}

/// `operations` with each quad batch replaced by what it is equivalent to:
/// a layer with its bounds holding each of its quads. Returns them as they
/// are when they hold no batch.
pub(crate) fn expand_runs(operations: Vec<PaintOperation>) -> Vec<PaintOperation> {
    if !operations
        .iter()
        .any(|operation| matches!(operation, PaintOperation::Quads(_)))
    {
        return operations;
    }
    let mut expanded = Vec::with_capacity(operations.len());
    for operation in operations {
        match operation {
            PaintOperation::Quads(run) => {
                expanded.push(PaintOperation::StartLayer(run.bounds));
                expanded.extend(run.primitives().map(PaintOperation::Primitive));
                expanded.push(PaintOperation::EndLayer);
            }
            other => expanded.push(other),
        }
    }
    expanded
}

/// When a batch was built: it is painted again only under the same.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BuildStamp {
    scale_factor: f32,
    mask: ContentMask<ScaledPixels>,
    opacity: f32,
}

/// Many quads, which may overlap, painted as one scene entry and kept from
/// one frame to the next.
///
/// Build it with [`Window::build_quad_batch`] and paint it with
/// [`Window::paint_quad_batch`]. Quads are drawn in the order they were
/// pushed, each over the ones before it, and the batch as a whole is drawn
/// above what was painted before it and below what is painted after it, as
/// one quad covering all of them would be. It costs one bounds tree
/// insertion and one copy of its quads, however many there are and however
/// much they overlap.
///
/// Painting an unchanged batch again copies the quads it keeps; nothing is
/// built or allocated. Building again reuses the buffer the batch was built
/// in the time before, once no frame still holds it, so a batch rebuilt every
/// frame allocates nothing either.
///
/// A batch has no hitboxes: hit testing is the caller's, with its own index
/// of what it drew.
#[derive(Clone, Debug, Default)]
pub struct QuadBatch {
    /// The buffer last built, and the one before.
    buffers: [Arc<Vec<Quad>>; 2],
    /// Which of `buffers` was built last.
    current: usize,
    bounds: Bounds<ScaledPixels>,
    stamp: Option<BuildStamp>,
    /// The origin (window pixels) the batch was built at.
    origin: Point<Pixels>,
    /// The built quads as last moved to another origin, two buffers used in
    /// turn: the one two frames old is no longer in any scene and is
    /// refilled in place.
    moved: [Arc<Vec<Quad>>; 2],
    turn: usize,
}

impl QuadBatch {
    /// An empty batch, never built.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many quads the batch holds.
    pub fn len(&self) -> usize {
        self.buffers[self.current].len()
    }

    /// Whether the batch holds no quads.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets what was built: the next [`Window::paint_quad_batch`] paints
    /// nothing and returns `false`. Keeps the buffers.
    pub fn invalidate(&mut self) {
        self.stamp = None;
    }
}

/// Pushes quads into a [`QuadBatch`]; see [`Window::build_quad_batch`].
pub struct QuadBatchBuilder<'a> {
    quads: &'a mut Vec<Quad>,
    scale_factor: f32,
    mask: ContentMask<ScaledPixels>,
    opacity: f32,
}

impl QuadBatchBuilder<'_> {
    /// Adds `quad` (window pixels) above the quads pushed before it. Its
    /// bounds and border widths are snapped to device pixels as
    /// [`Window::paint_quad`] snaps them. A quad wholly outside the content
    /// mask is left out, as `paint_quad` leaves it out.
    pub fn push(&mut self, quad: PaintQuad) {
        let scale = self.scale_factor;
        let snap = |v: Pixels| ScaledPixels(crate::util::round_to_device_pixel(v.0, scale));
        let left = snap(quad.bounds.left());
        let top = snap(quad.bounds.top());
        let right = snap(quad.bounds.right()).max(left);
        let bottom = snap(quad.bounds.bottom()).max(top);
        let bounds = Bounds {
            origin: Point { x: left, y: top },
            size: size(right - left, bottom - top),
        };
        if bounds.intersect(&self.mask.bounds).is_empty() {
            return;
        }
        self.quads.push(Quad {
            order: 0,
            border_style: quad.border_style,
            bounds,
            content_mask: self.mask.clone(),
            background: quad.background.opacity(self.opacity),
            border_color: quad.border_color.opacity(self.opacity),
            corner_radii: quad.corner_radii.scale(scale),
            border_widths: quad.border_widths.map(|width| {
                ScaledPixels(crate::util::round_stroke_to_device_pixel(width.0, scale))
            }),
        });
    }

    /// Adds a filled rectangle with no border or rounding.
    pub fn fill(&mut self, bounds: Bounds<Pixels>, color: impl Into<crate::Background>) {
        self.push(crate::fill(bounds, color));
    }

    /// How many quads have been pushed.
    pub fn len(&self) -> usize {
        self.quads.len()
    }

    /// Whether no quad has been pushed.
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }
}

impl Window {
    /// Builds `batch` again from what `build` pushes, under the current
    /// scale factor, content mask and element opacity, without painting it.
    /// Reuses the buffer the batch was built in the time before when no frame
    /// holds it any more. Only call this during the paint phase.
    pub fn build_quad_batch(
        &mut self,
        batch: &mut QuadBatch,
        origin: Point<Pixels>,
        build: impl FnOnce(&mut QuadBatchBuilder<'_>),
    ) {
        self.invalidator.debug_assert_paint();
        let stamp = self.quad_batch_stamp();
        let spare = 1 - batch.current;
        let buffer = &mut batch.buffers[spare];
        if Arc::get_mut(buffer).is_none() {
            // Still held by a frame or a record: start a new one as large.
            *buffer = Arc::new(Vec::with_capacity(buffer.len()));
        }
        let Some(quads) = Arc::get_mut(buffer) else {
            return;
        };
        quads.clear();
        let mut builder = QuadBatchBuilder {
            quads,
            scale_factor: stamp.scale_factor,
            mask: stamp.mask.clone(),
            opacity: stamp.opacity,
        };
        build(&mut builder);
        batch.bounds = quads_bounds(quads).intersect(&stamp.mask.bounds);
        batch.current = spare;
        batch.stamp = Some(stamp);
        batch.origin = origin;
    }

    /// Paints `batch` as it was last built, moved from the origin it was
    /// built at to `origin` (window pixels; pass the element's origin, the
    /// one the build pushed relative to). A move by whole device pixels
    /// offsets the kept quads into a buffer the batch keeps for it, without
    /// building or allocating once warm. Returns `false`, painting nothing,
    /// when it was never built, was built under another scale factor,
    /// content mask or element opacity than the current one, or moved by a
    /// fraction of a device pixel (snapping would place quads differently):
    /// build it again with [`Window::build_quad_batch`]. Only call this
    /// during the paint phase.
    pub fn paint_quad_batch(&mut self, batch: &mut QuadBatch, origin: Point<Pixels>) -> bool {
        self.invalidator.debug_assert_paint();
        let now = self.quad_batch_stamp();
        let Some(stamp) = &batch.stamp else {
            return false;
        };
        if *stamp != now {
            return false;
        }
        let mask = stamp.mask.clone();
        let base = &batch.buffers[batch.current];
        if origin == batch.origin {
            let quads = base.clone();
            self.next_frame.scene.insert_quads(QuadRun {
                quads,
                bounds: batch.bounds,
                mask,
                order: 0,
            });
            return true;
        }
        let scaled = (origin - batch.origin).scale(now.scale_factor);
        let whole = |v: f32| (v - v.round()).abs() < 1e-3;
        if !whole(scaled.x.0) || !whole(scaled.y.0) {
            return false;
        }
        let delta = Point {
            x: ScaledPixels(scaled.x.0.round()),
            y: ScaledPixels(scaled.y.0.round()),
        };
        let turn = batch.turn;
        batch.turn ^= 1;
        let buffer = &mut batch.moved[turn];
        if Arc::get_mut(buffer).is_none() {
            *buffer = Arc::new(Vec::with_capacity(base.len()));
        }
        let Some(quads) = Arc::get_mut(buffer) else {
            return false;
        };
        quads.clear();
        // The mask is the window's, unchanged: quads moved out of it are
        // left out, as a build there would leave them.
        quads.extend(base.iter().filter_map(|quad| {
            let mut quad = *quad;
            quad.bounds.origin = quad.bounds.origin + delta;
            (!quad.bounds.intersect(&mask.bounds).is_empty()).then_some(quad)
        }));
        let bounds = quads_bounds(quads).intersect(&mask.bounds);
        self.next_frame.scene.insert_quads(QuadRun {
            quads: buffer.clone(),
            bounds,
            mask,
            order: 0,
        });
        true
    }

    fn quad_batch_stamp(&self) -> BuildStamp {
        BuildStamp {
            scale_factor: self.scale_factor(),
            mask: self.snapped_content_mask(),
            opacity: self.element_opacity(),
        }
    }
}
