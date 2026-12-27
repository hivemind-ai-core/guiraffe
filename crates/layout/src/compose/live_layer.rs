//! Live layers: paint live data over, under or inside any element, repainting alone.
//!
//! A live layer is a painter in a render-only [`PaintView`]. It names the live sources it
//! reads ([`LiveLayer::watch`]), and a write to one repaints the layer and nothing else: the
//! host is not rendered, nothing is laid out, and what the layer paints is patched into last
//! frame. Paint returns a [`Motion`]: a layer still moving (a release, a decaying peak) is
//! painted again next frame, until it settles and goes idle.
//!
//! For something simple, a closure ([`live_paint`]):
//!
//! ```
//! use guiraffe_core::live::LiveCell;
//! use guiraffe_gpui::{App, Bounds, IntoElement, Styled, div, fill, px, size};
//! use guiraffe_layout::{Decorate, Motion, live_paint};
//!
//! fn bar(level: &LiveCell<f32>, cx: &mut App) -> impl IntoElement + use<> {
//!     let read = level.clone();
//!     let bar = live_paint(
//!         move |_, p| {
//!             let b = p.bounds();
//!             let color = p.theme().surfaces().text.to_hsla();
//!             p.paint_quad(fill(
//!                 Bounds::new(b.origin, size(b.size.width * read.get(), b.size.height)),
//!                 color,
//!             ));
//!             Motion::Settled
//!         },
//!         cx,
//!     )
//!     .with_source(level, cx);
//!     div().w(px(120.)).h(px(8.)).with_overlay(&bar)
//! }
//! ```
//!
//! For something with state, implement [`LiveLayer`] and make it with [`live_layer`]; the
//! [`LiveHandle`] reads and changes it afterwards.
//!
//! Some hosts give their layers more to paint with: a plot its axes, a tracks view its rows.
//! That is the `C` in `LiveLayer<C>`, read straight from the frame ([`LiveFrame`]).
//!
//! One layer may paint many things (a whole bank of meters): it is one view, whatever it
//! paints.

use super::{PaintView, Painter, Region, paint_view};
use guiraffe_core::{
    GuiraffeTheme,
    live::{LiveSource, Watched},
    paint::PaintContext,
};
use guiraffe_gpui::{App, Bounds, Entity, EntityId, IntoElement, Pixels, Styled};
use std::{
    cell::{Cell, RefCell},
    ops::Deref,
    rc::Rc,
    time::Instant,
};

/// Whether a live layer is done, or wants to paint again next frame.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Motion {
    /// Nothing moves: paint again when a watched source is written.
    #[default]
    Settled,
    /// Still moving: paint again next frame (not under reduced motion).
    Moving,
}

impl Motion {
    /// [`Motion::Moving`] when `moving`.
    pub fn moving_if(moving: bool) -> Self {
        if moving { Self::Moving } else { Self::Settled }
    }

    pub fn is_moving(self) -> bool {
        self == Self::Moving
    }

    /// Moving when either is: for a layer painting several things.
    pub fn or(self, other: Self) -> Self {
        Self::moving_if(self.is_moving() || other.is_moving())
    }
}

/// Paints live data (see the [module docs](crate::live_paint)). `C` is the context its host gives it, `()`
/// for a layer placed on any element.
pub trait LiveLayer<C = ()>: 'static {
    /// Names the live sources this layer reads: `sources.add(&self.level)`. Called once, when
    /// the layer is made. They are unwatched when it goes.
    fn watch(&self, sources: &mut Sources<'_>) {
        let _ = sources;
    }

    /// Paints one frame.
    fn paint(&mut self, frame: &LiveFrame<'_, C>, p: &mut PaintContext<'_>) -> Motion;
}

/// What a host gives its live layers to paint with.
pub trait LiveContext: 'static {
    /// The theme the host paints with, where it is not the current one.
    fn theme(&self) -> Option<&GuiraffeTheme> {
        None
    }
}

impl LiveContext for () {}

/// Where a [`LiveLayer`] names what it reads.
pub struct Sources<'a> {
    watched: &'a Watched,
    app: &'a mut App,
}

impl Sources<'_> {
    /// Repaint the layer whenever `source` is written.
    pub fn add(&mut self, source: &impl LiveSource) -> &mut Self {
        self.watched.add(source, self.app);
        self
    }
}

/// The longest step [`LiveFrame::dt`] gives: a hidden window or a stalled host resumes where it
/// was instead of jumping.
pub const MAX_STEP: f32 = 0.25;

/// One frame of a live layer: its clock, and what its host gives it. The host's context `C` is
/// read straight from the frame, which derefs to it: `f.plot()`, `f.lanes()`.
pub struct LiveFrame<'a, C = ()> {
    context: &'a C,
    time: f64,
    dt: f32,
}

impl<C> Clone for LiveFrame<'_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for LiveFrame<'_, C> {}

impl<'a, C> LiveFrame<'a, C> {
    /// What the layer's host gives it.
    pub fn context(&self) -> &'a C {
        self.context
    }

    /// Seconds on the layer's clock, 0 on its first frame: feed it to the
    /// [signal models](guiraffe_core::signal).
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Seconds since the layer last painted, at most [`MAX_STEP`]: 0 on its first frame,
    /// infinite under reduced motion (smoothing settles at once).
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// This frame with another step, for a layer painted by this one:
    /// `self.trace.paint(&f.with_dt(0.), p)` paints a trace that holds still.
    pub fn with_dt(self, dt: f32) -> Self {
        Self { dt, ..self }
    }
}

impl<C> Deref for LiveFrame<'_, C> {
    type Target = C;
    fn deref(&self) -> &C {
        self.context
    }
}

type Paint<C> = dyn FnMut(&LiveFrame<'_, C>, &mut PaintContext<'_>) -> Motion;

/// A [`LiveLayer`] painted by a closure ([`live_paint`]).
pub struct LiveFn<C = ()>(Box<Paint<C>>);

impl<C: 'static> LiveFn<C> {
    pub fn new(
        paint: impl FnMut(&LiveFrame<'_, C>, &mut PaintContext<'_>) -> Motion + 'static,
    ) -> Self {
        Self(Box::new(paint))
    }
}

impl<C: 'static> LiveLayer<C> for LiveFn<C> {
    fn paint(&mut self, frame: &LiveFrame<'_, C>, p: &mut PaintContext<'_>) -> Motion {
        (self.0)(frame, p)
    }
}

/// A live layer painted by `paint`. Name what it reads with [`LiveHandle::with_source`].
pub fn live_paint(
    paint: impl FnMut(&LiveFrame<'_>, &mut PaintContext<'_>) -> Motion + 'static,
    cx: &mut App,
) -> LiveHandle {
    live_layer(LiveFn::new(paint), cx)
}

/// A live layer painted by `layer`.
pub fn live_layer<L: LiveLayer>(layer: L, cx: &mut App) -> LiveHandle<L> {
    live_layer_in(layer, |_| Some(()), cx)
}

/// A live layer whose host gives it a context, made by `context` from the layer's bounds each
/// time it paints. The layer paints nothing while that is `None`.
pub fn live_layer_in<C: LiveContext, L: LiveLayer<C>>(
    layer: L,
    context: impl Fn(Bounds<Pixels>) -> Option<C> + 'static,
    cx: &mut App,
) -> LiveHandle<L, C> {
    let layer = Rc::new(RefCell::new(layer));
    let state = Rc::new(SlotState::default());
    let view = PaintView::new(
        LiveSlot {
            layer: layer.clone(),
            context: Box::new(context),
            state: state.clone(),
            first: None,
            last: None,
        },
        cx,
    );
    state.view.set(Some(view.entity_id()));
    let watched = Watched::new(&view, cx);
    layer.borrow().watch(&mut Sources {
        watched: &watched,
        app: cx,
    });
    LiveHandle {
        layer,
        view,
        state,
        watched,
    }
}

#[derive(Default)]
struct SlotState {
    /// The layer's own view: the one a moving layer wakes.
    view: Cell<Option<EntityId>>,
    paints: Cell<usize>,
    motion: Cell<Motion>,
    /// Takes the layer off the host that placed it.
    detach: RefCell<Option<Detach>>,
}

type Detach = Box<dyn FnOnce(&mut App)>;

/// The painter in a live layer's view.
pub struct LiveSlot<C: 'static> {
    layer: Rc<RefCell<dyn LiveLayer<C>>>,
    context: Box<dyn Fn(Bounds<Pixels>) -> Option<C>>,
    state: Rc<SlotState>,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl<C: LiveContext> Painter for LiveSlot<C> {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        let Some(context) = (self.context)(p.bounds()) else {
            return;
        };
        let Ok(mut layer) = self.layer.try_borrow_mut() else {
            return;
        };
        let now = p.now();
        let still = p.reduce_motion();
        let first = *self.first.get_or_insert(now);
        let dt = match self.last.replace(now) {
            _ if still => f32::INFINITY,
            Some(last) => now
                .saturating_duration_since(last)
                .as_secs_f32()
                .min(MAX_STEP),
            None => 0.0,
        };
        let theme = context.theme().unwrap_or(p.theme());
        let frame = LiveFrame {
            context: &context,
            time: now.saturating_duration_since(first).as_secs_f64(),
            dt,
        };
        let motion = layer.paint(&frame, &mut p.themed(theme));
        self.state.paints.set(self.state.paints.get() + 1);
        self.state.motion.set(motion);
        // Wake this layer's own view. An animation frame would wake the view being drawn,
        // which can be the host the layer is placed in, and render it every frame.
        if motion.is_moving()
            && !still
            && let Some(view) = self.state.view.get()
        {
            p.before_next_frame(move |cx| cx.notify(view));
        }
    }
}

/// A live layer: place it, read it or change it. Clones are the same layer.
///
/// It is an element filling whatever it is placed in, so it goes in
/// [`Decorate::with_overlay`](super::Decorate::with_overlay),
/// [`Decorate::with_underlay`](super::Decorate::with_underlay) or any parent
/// (`.child(&layer)`). Use [`LiveHandle::region`] to size it yourself.
pub struct LiveHandle<L = LiveFn, C: LiveContext = ()> {
    layer: Rc<RefCell<L>>,
    view: Entity<PaintView<LiveSlot<C>>>,
    state: Rc<SlotState>,
    watched: Watched,
}

impl<L, C: LiveContext> Clone for LiveHandle<L, C> {
    fn clone(&self) -> Self {
        Self {
            layer: self.layer.clone(),
            view: self.view.clone(),
            state: self.state.clone(),
            watched: self.watched.clone(),
        }
    }
}

impl<L: 'static, C: LiveContext> LiveHandle<L, C> {
    /// [`LiveHandle::watch`], when making the layer.
    pub fn with_source(self, source: &impl LiveSource, cx: &mut App) -> Self {
        self.watch(source, cx);
        self
    }

    /// Repaint the layer whenever `source` is written.
    pub fn watch(&self, source: &impl LiveSource, cx: &mut App) {
        self.watched.add(source, cx);
    }

    /// Stop watching `source`.
    pub fn unwatch(&self, source: &impl LiveSource, cx: &mut App) {
        source.unwatch(self.view_id(), cx);
    }

    /// Takes the layer off the plot or view it was added to, and stops watching its sources.
    /// A layer you placed yourself stops watching; leave it out of the next render.
    pub fn detach(&self, cx: &mut App) {
        self.watched.clear(cx);
        let detach = self.state.detach.borrow_mut().take();
        if let Some(detach) = detach {
            detach(cx);
        }
    }

    /// For a host that places layers: runs `f` when the layer is detached.
    pub fn on_detach(&self, f: impl FnOnce(&mut App) + 'static) {
        *self.state.detach.borrow_mut() = Some(Box::new(f));
    }

    /// Repaint the layer now: something it reads changed outside a live source.
    pub fn wake(&self, cx: &mut App) {
        cx.notify(self.view_id());
    }

    /// Reads the layer.
    pub fn read<R>(&self, f: impl FnOnce(&L) -> R) -> R {
        f(&self.layer.borrow())
    }

    /// Changes the layer and repaints it alone.
    pub fn update<R>(&self, cx: &mut App, f: impl FnOnce(&mut L) -> R) -> R {
        let result = f(&mut self.layer.borrow_mut());
        self.wake(cx);
        result
    }

    /// The view the layer paints in: what its sources wake.
    pub fn view_id(&self) -> EntityId {
        self.view.entity_id()
    }

    /// How many times the layer has painted, for tests and budgets.
    pub fn paints(&self) -> usize {
        self.state.paints.get()
    }

    /// Whether the last paint was still moving.
    pub fn is_moving(&self) -> bool {
        self.state.motion.get().is_moving()
    }

    /// Where the layer last painted, in window coordinates.
    pub fn bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.view.read(cx).bounds()
    }

    /// The layer as a region to size and place, filling its parent until told otherwise.
    pub fn region(&self) -> Region {
        paint_view(&self.view).size_full()
    }
}

impl<L: 'static, C: LiveContext> IntoElement for &LiveHandle<L, C> {
    type Element = <Region as IntoElement>::Element;
    fn into_element(self) -> Self::Element {
        self.region().into_element()
    }
}

impl<L: 'static, C: LiveContext> IntoElement for LiveHandle<L, C> {
    type Element = <Region as IntoElement>::Element;
    fn into_element(self) -> Self::Element {
        self.region().into_element()
    }
}
