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

use gpui_kit::{App, Bounds, Entity, EntityId, ParentElement, Pixels, Styled, Window};
use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse, LiveRing, LiveValue};
use guiraffe_layout::{PaintView, Painter, Region, paint_view};
use std::{cell::Cell, rc::Rc, time::Instant};

/// A live source a layer or readout can watch: a write wakes the views watching it.
pub trait LiveSource {
    fn watch(&self, view: EntityId, cx: &mut App);
    fn unwatch(&self, view: EntityId, cx: &mut App);
}

impl<T: LiveValue> LiveSource for LiveCell<T> {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LiveCell::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LiveCell::unwatch(self, view, cx)
    }
}

impl<T: LiveValue> LiveSource for LiveRing<T> {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LiveRing::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LiveRing::unwatch(self, view, cx)
    }
}

impl LiveSource for LivePulse {
    fn watch(&self, view: EntityId, cx: &mut App) {
        LivePulse::watch(self, view, cx)
    }
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        LivePulse::unwatch(self, view, cx)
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
        if moving && !cx.reduce_motion() {
            window.request_animation_frame();
        }
    }
}

/// A live paint attached to an element (see the [module docs](self)). Cheap to clone.
#[derive(Clone)]
pub struct LiveLayer {
    view: Entity<PaintView<LayerPainter>>,
    paints: Rc<Cell<usize>>,
    moving: Rc<Cell<bool>>,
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
        let view = PaintView::new(
            LayerPainter {
                paint: Box::new(paint),
                epoch: None,
                last: None,
                paints: paints.clone(),
                moving: moving.clone(),
            },
            cx,
        );
        Self {
            view,
            paints,
            moving,
        }
    }

    /// Repaint this layer whenever `source` is written.
    pub fn watch(self, source: &impl LiveSource, cx: &mut App) -> Self {
        source.watch(self.view.entity_id(), cx);
        self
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

    /// The layer as an element filling its parent (absolutely positioned); the parent must
    /// be positioned (`relative()`), as [`LiveLayerExt`] makes it.
    pub fn region(&self) -> Region {
        paint_view(&self.view)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }
}

/// Attach live layers to any styled parent element.
pub trait LiveLayerExt: ParentElement + Styled + Sized {
    /// Paint `layer` over the element's content (attach after its children).
    fn overlay(self, layer: &LiveLayer) -> Self {
        self.relative().child(layer.region())
    }

    /// Paint `layer` under the element's content: attach it *before* the element's other
    /// children (children paint in order), over its background.
    fn underlay(self, layer: &LiveLayer) -> Self {
        self.relative().child(layer.region())
    }
}

impl<E: ParentElement + Styled + Sized> LiveLayerExt for E {}
