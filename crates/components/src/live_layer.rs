//! Live layers (#283): paint a live value over or under any element, repainting alone.
//!
//! A [`LiveLayer`] is a paint closure in a render-only [`PaintView`]. It watches the live
//! sources it reads ([`LiveLayer::watch`]: a [`LiveCell`], [`LiveRing`] or [`LivePulse`]),
//! and a write to one repaints the layer alone: the host is not rendered, nothing is laid
//! out again (the layer's one leaf is reused), and the layer's paint is patched into last
//! frame. The closure returns whether it is still moving (a release, a decaying peak: see
//! [`guiraffe_core::signal`]); the layer then asks for frames on its own until it reports
//! settled, and then goes idle.
//!
//! Attach a layer to any styled parent element with [`LiveLayerExt::overlay`] or
//! [`LiveLayerExt::underlay`]:
//!
//! ```ignore
//! let level = LiveCell::new(f32::NEG_INFINITY, cx);
//! let bar = LiveLayer::new(move |f: &LiveFrame, window, _| {
//!     // read the cell, step a signal model at f.now, paint into f.bounds
//!     false // settled
//! }, cx)
//! .watch(&level, cx);
//! div().w(px(8.)).h(px(120.)).bg(well).overlay(&bar)
//! ```
//!
//! One layer may paint many things (a whole bank of meters): it is one view, whatever it
//! paints. PlotSurface's live layers (`guiraffe_timeline::LiveLayer`) are the same idea with
//! the plot's context; this is the general block.

use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse, LiveRing, LiveValue};
use guiraffe_gpui::{App, Bounds, Entity, EntityId, IntoElement, Pixels, Styled, Window};
use guiraffe_layout::{Decorate, Decorated, PaintView, Painter, Region, paint_view};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

/// A live source a layer or readout can watch: a write wakes the views watching it.
pub trait LiveSource: 'static {
    fn watch(&self, view: EntityId, cx: &mut App);
    fn unwatch(&self, view: EntityId, cx: &mut App);
    /// A boxed handle to the same source (kept to unwatch it when the watcher goes).
    fn erased(&self) -> Box<dyn LiveSource>;
}

/// The sources a view watches, unwatched when the view is released (so a dropped layer or
/// readout leaves no stale watcher in the live registry).
#[derive(Clone, Default)]
pub(crate) struct Watched(Rc<RefCell<Vec<Box<dyn LiveSource>>>>);

impl Watched {
    /// Watches nothing yet; unwatches everything it is given when `view` is released.
    pub(crate) fn for_view<T: 'static>(view: &Entity<T>, cx: &mut App) -> Self {
        let watched = Self::default();
        let sources = watched.0.clone();
        let id = view.entity_id();
        cx.observe_release(view, move |_, cx| {
            for source in sources.borrow_mut().drain(..) {
                source.unwatch(id, cx);
            }
        })
        .detach();
        watched
    }

    pub(crate) fn add(&self, source: &impl LiveSource, view: EntityId, cx: &mut App) {
        source.watch(view, cx);
        self.0.borrow_mut().push(source.erased());
    }
}

impl<T: LiveValue> LiveSource for LiveCell<T> {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LiveCell::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LiveCell::unwatch(self, view, cx)
    }
    fn erased(&self) -> Box<dyn LiveSource> {
        Box::new(self.clone())
    }
}

impl<T: LiveValue> LiveSource for LiveRing<T> {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LiveRing::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LiveRing::unwatch(self, view, cx)
    }
    fn erased(&self) -> Box<dyn LiveSource> {
        Box::new(self.clone())
    }
}

impl LiveSource for LivePulse {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LivePulse::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LivePulse::unwatch(self, view, cx)
    }
    fn erased(&self) -> Box<dyn LiveSource> {
        Box::new(self.clone())
    }
}

/// What a live layer paints with.
pub struct LiveFrame<'a> {
    /// The layer's bounds (the element it is attached to), in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Seconds on the layer's clock: feed it to the signal models.
    pub now: f64,
    /// Seconds since the layer last painted (0 on its first frame).
    pub dt: f32,
    _life: std::marker::PhantomData<&'a ()>,
}

type PaintFn = dyn FnMut(&LiveFrame<'_>, &mut Window, &mut App) -> bool;

/// The painter inside a layer's view.
pub struct LayerPainter {
    paint: Box<PaintFn>,
    epoch: Option<Instant>,
    last: Option<Instant>,
    paints: Rc<Cell<usize>>,
    moving: Rc<Cell<bool>>,
    /// The layer's own view: the one a moving layer wakes next frame.
    view: Rc<Cell<Option<EntityId>>>,
}

impl Painter for LayerPainter {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        LivePublisher::ensure_attached(window, cx);
        let now = cx.background_executor().now();
        let epoch = *self.epoch.get_or_insert(now);
        let dt = self
            .last
            .map(|l| now.saturating_duration_since(l).as_secs_f32())
            .unwrap_or(0.0);
        self.last = Some(now);
        self.paints.set(self.paints.get() + 1);
        let frame = LiveFrame {
            bounds,
            now: now.saturating_duration_since(epoch).as_secs_f64(),
            dt,
            _life: std::marker::PhantomData,
        };
        let moving = (self.paint)(&frame, window, cx);
        self.moving.set(moving);
        // Ask for the next frame for this layer's view alone. `request_animation_frame`
        // would notify the view being drawn, which can be the host the layer is placed in
        // (its paint view is painted inside the host's element): that would render the host
        // on the next frame.
        if moving
            && !cx.reduce_motion()
            && let Some(view) = self.view.get()
        {
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
    }
}

/// A live paint attached to an element (see the [module docs](self)). Cheap to clone.
#[derive(Clone)]
pub struct LiveLayer {
    view: Entity<PaintView<LayerPainter>>,
    paints: Rc<Cell<usize>>,
    moving: Rc<Cell<bool>>,
    watched: Watched,
}

impl LiveLayer {
    /// A layer painted by `paint`, which returns whether it is still moving (then it is
    /// painted again next frame without a wake).
    pub fn new(
        paint: impl FnMut(&LiveFrame<'_>, &mut Window, &mut App) -> bool + 'static,
        cx: &mut App,
    ) -> Self {
        let paints = Rc::new(Cell::new(0));
        let moving = Rc::new(Cell::new(false));
        let own = Rc::new(Cell::new(None));
        let view = PaintView::new(
            LayerPainter {
                paint: Box::new(paint),
                epoch: None,
                last: None,
                paints: paints.clone(),
                moving: moving.clone(),
                view: own.clone(),
            },
            cx,
        );
        own.set(Some(view.entity_id()));
        let watched = Watched::for_view(&view, cx);
        Self {
            view,
            paints,
            moving,
            watched,
        }
    }

    /// Repaint this layer whenever `source` is written. The layer stops watching when its
    /// view is released (every handle dropped and no longer drawn).
    pub fn watch(self, source: &impl LiveSource, cx: &mut App) -> Self {
        self.watch_more(source, cx);
        self
    }

    /// [`LiveLayer::watch`] through a reference (a source added later).
    pub fn watch_more(&self, source: &impl LiveSource, cx: &mut App) {
        self.watched.add(source, self.view.entity_id(), cx);
    }

    /// Stop watching `source`.
    pub fn unwatch(&self, source: &impl LiveSource, cx: &mut App) {
        source.unwatch(self.view.entity_id(), cx);
    }

    /// Repaint the layer alone (its painter's state changed outside a live source).
    pub fn wake(&self, cx: &mut App) {
        cx.notify(self.view.entity_id());
    }

    /// The layer's view: what its sources wake.
    pub fn view_id(&self) -> EntityId {
        self.view.entity_id()
    }

    /// How many times the layer has painted (for tests and budgets).
    pub fn paints(&self) -> usize {
        self.paints.get()
    }

    /// Whether the last paint reported it was still moving (asking for frames).
    pub fn is_moving(&self) -> bool {
        self.moving.get()
    }

    /// Where the layer last painted, in window coordinates.
    pub fn bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.view.read(cx).bounds()
    }

    /// The layer as an element filling the element it decorates.
    pub fn region(&self) -> Region {
        paint_view(&self.view).size_full()
    }
}

/// Attach live layers to any element, through [`Decorate`]'s underlay and overlay slots: drawn
/// at the element's bounds, adding no box and no layout, whatever the call order.
pub trait LiveLayerExt: IntoElement + Sized {
    /// Paint `layer` over the element and its content.
    fn overlay(self, layer: &LiveLayer) -> Decorated {
        self.with_overlay(layer.region())
    }

    /// Paint `layer` under the element's content (over nothing the element paints itself:
    /// put a background in the layer, or under it).
    fn underlay(self, layer: &LiveLayer) -> Decorated {
        self.with_underlay(layer.region())
    }
}

impl<E: IntoElement + Sized> LiveLayerExt for E {}
