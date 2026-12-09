//! Live layers (#280): plot layers fed by live data (a spectrum, a playhead, voice dots) that
//! repaint alone over a [`PlotSurface`](super::PlotSurface)'s cached static layers.
//!
//! Each live layer is a [`PaintView`] stacked over the surface's canvas, woken by the
//! [`LiveRing`](guiraffe_core::live::LiveRing)s, [`LiveCell`](guiraffe_core::live::LiveCell)s
//! or pulses it watches ([`LiveLayer::watch`]). A wake paints that layer and nothing else: the
//! host does not render, the static layers do not prepaint, and the layer is patched into last
//! frame. It paints with the same [`PlotContext`] (axis, value range, transform) as the static
//! layers: when the host renders with a new view (a pan, a zoom, a theme), the live layers are
//! woken in the same frame, before they are laid out.

use super::{Ink, PlotContext, Primitive, Tint, cache::LayerPaints};
use crate::{Axis, ValueRange};
use gpui_kit::{
    App, Bounds, Element, ElementId, Entity, EntityId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Pixels, Position, Style, Window,
};
use guiraffe_core::{GuiraffeTheme, Rgb, SurfaceKind, live::LivePublisher};
use guiraffe_layout::{PaintView, Painter, paint_view};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

/// A plot layer fed by live data: painted alone whenever a source it watches changes, over
/// the surface's cached layers. Add it with
/// [`PlotSurface::add_live_layer`](super::PlotSurface::add_live_layer).
///
/// ```ignore
/// struct Dot { at: LiveCell<[f64; 2]> }
/// impl LiveLayer for Dot {
///     fn watch(&self, view: EntityId, cx: &mut App) { self.at.watch(view, cx) }
///     fn paint(&mut self, f: &LiveFrame, window: &mut Window, cx: &mut App) -> bool {
///         let [wx, wy] = self.at.get();
///         let (x, y) = f.plot.transform().to_local((wx, wy));
///         let (x, y) = (f64::from(x), f64::from(y));
///         f.primitives(&[Primitive::Rect { x, y, w: 4., h: 4., ink: Ink::Accent }], window, cx);
///         false
///     }
/// }
/// ```
pub trait LiveLayer: 'static {
    /// Watches the live sources this layer reads, so a change wakes `view`
    /// (`ring.watch(view, cx)`). Called once, when the layer is added.
    fn watch(&self, view: EntityId, cx: &mut App);

    /// Stops watching what [`LiveLayer::watch`] watched. Called by
    /// [`LiveHandle::detach`].
    fn unwatch(&self, view: EntityId, cx: &mut App) {
        let _ = (view, cx);
    }

    /// Paints one frame into `frame.bounds`, with raw quads and paths or through
    /// [`LiveFrame::primitives`]. Returns whether it is still moving (smoothing, a falling
    /// peak): it is then painted again next frame without a wake.
    fn paint(&mut self, frame: &LiveFrame<'_>, window: &mut Window, cx: &mut App) -> bool;
}

/// What a live layer paints with: the plot's context and pixel bounds, its theme and surface,
/// and the time since the layer last painted.
pub struct LiveFrame<'a> {
    /// The same context the static layers get.
    pub plot: PlotContext,
    /// The plot's bounds, in window coordinates.
    pub bounds: Bounds<Pixels>,
    pub theme: &'a GuiraffeTheme,
    /// The plot's surface colour: inks resolve against it.
    pub background: Rgb,
    /// Seconds since this layer last painted, at most [`MAX_STEP`]: 0 on its first frame,
    /// infinite under reduced motion (smoothing settles at once).
    pub dt: f32,
}

/// The longest step a live layer is given: a hidden window or a stalled host resumes where
/// it was instead of jumping.
pub const MAX_STEP: f32 = 0.25;

impl LiveFrame<'_> {
    /// `ink` on the plot's surface.
    pub fn color(&self, ink: Ink) -> Hsla {
        ink.color(self.theme, self.background)
    }

    /// `tint` (an ink at an alpha) on the plot's surface.
    pub fn tint(&self, tint: Tint) -> Hsla {
        let mut c = self.color(tint.ink);
        c.a *= tint.alpha;
        c
    }

    /// Paints plot primitives as a static layer would, without its cache: pixel primitives
    /// relative to the plot's top-left, path primitives in world units.
    pub fn primitives(&self, commands: &[Primitive], window: &mut Window, cx: &mut App) {
        super::paint(
            commands,
            self.bounds,
            self.plot.transform(),
            self.theme,
            self.background,
            window,
            cx,
        );
    }
}

/// The plot's view as the host last rendered it: what a live layer's context is made from.
#[derive(Clone, PartialEq)]
pub(crate) struct LiveView {
    pub axis: Axis,
    pub range: Option<ValueRange>,
    pub fit_x: Option<(f64, f64)>,
    pub surface: SurfaceKind,
    pub theme: GuiraffeTheme,
    pub header: bool,
    pub row_height: f64,
    pub row_offset: f64,
}

/// One live layer's painter: the layer, the view it shares with its surface, its clock and
/// its counts.
pub(crate) struct LiveSlot {
    layer: Rc<RefCell<dyn LiveLayer>>,
    view: Rc<RefCell<Option<LiveView>>>,
    counts: Rc<Cell<LayerPaints>>,
    last: Option<Instant>,
}

impl Painter for LiveSlot {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        LivePublisher::ensure_attached(window, cx);
        let Ok(view) = self.view.try_borrow() else {
            return;
        };
        let Some(view) = view.as_ref() else {
            return;
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let dt = if reduce {
            f32::INFINITY
        } else {
            self.last
                .map(|last| {
                    now.saturating_duration_since(last)
                        .as_secs_f32()
                        .min(MAX_STEP)
                })
                .unwrap_or(0.0)
        };
        self.last = Some(now);
        let frame = LiveFrame {
            plot: super::plot_context(
                super::fit_axis(
                    view.axis,
                    view.fit_x,
                    f64::from(f32::from(bounds.size.width)),
                ),
                view.range,
                bounds,
                view.header,
                view.row_height,
                view.row_offset,
            ),
            bounds,
            theme: &view.theme,
            background: view.theme.surfaces().of(view.surface),
            dt,
        };
        let mut count = self.counts.get();
        count.prepaints += 1;
        count.painted += 1;
        self.counts.set(count);
        let moving = self
            .layer
            .try_borrow_mut()
            .is_ok_and(|mut layer| layer.paint(&frame, window, cx));
        if moving && !reduce {
            window.request_animation_frame();
        }
    }
}

struct Live {
    view: Entity<PaintView<LiveSlot>>,
    counts: Rc<Cell<LayerPaints>>,
}

/// A surface's live layers and the view they share. Clones share them.
#[derive(Clone, Default)]
pub(crate) struct LiveLayers {
    slots: Rc<RefCell<Vec<Live>>>,
    view: Rc<RefCell<Option<LiveView>>>,
}

impl LiveLayers {
    pub(crate) fn add<L: LiveLayer>(&self, layer: L, cx: &mut App) -> LiveHandle<L> {
        let layer = Rc::new(RefCell::new(layer));
        let counts = Rc::new(Cell::new(LayerPaints::default()));
        let erased: Rc<RefCell<dyn LiveLayer>> = layer.clone();
        let view = PaintView::new(
            LiveSlot {
                layer: erased,
                view: self.view.clone(),
                counts: counts.clone(),
                last: None,
            },
            cx,
        );
        if let Ok(layer) = layer.try_borrow() {
            layer.watch(view.entity_id(), cx);
        }
        self.slots.borrow_mut().push(Live {
            view: view.clone(),
            counts,
        });
        LiveHandle {
            layer,
            view,
            slots: Rc::downgrade(&self.slots),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    pub(crate) fn mark(&self) {
        for slot in self.slots.borrow().iter() {
            slot.counts.set(LayerPaints::default());
        }
    }

    pub(crate) fn counts(&self) -> Vec<LayerPaints> {
        self.slots.borrow().iter().map(|s| s.counts.get()).collect()
    }

    /// The sync step and one region per live layer, stacked over the plot.
    pub(crate) fn children(
        &self,
        view: LiveView,
    ) -> impl Iterator<Item = gpui_kit::AnyElement> + use<> {
        use gpui_kit::Styled as _;
        let sync = LiveSync {
            live: self.clone(),
            view: Some(view),
        }
        .into_any_element();
        let regions: Vec<_> = self
            .slots
            .borrow()
            .iter()
            .map(|s| {
                paint_view(&s.view)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .into_any_element()
            })
            .collect();
        std::iter::once(sync).chain(regions)
    }
}

/// A live layer on a surface: read or change it, and it repaints alone.
pub struct LiveHandle<L> {
    layer: Rc<RefCell<L>>,
    view: Entity<PaintView<LiveSlot>>,
    slots: std::rc::Weak<RefCell<Vec<Live>>>,
}

impl<L> Clone for LiveHandle<L> {
    fn clone(&self) -> Self {
        Self {
            layer: self.layer.clone(),
            view: self.view.clone(),
            slots: self.slots.clone(),
        }
    }
}

impl<L: LiveLayer> LiveHandle<L> {
    /// Reads the layer (`None` while it is painting).
    pub fn read<R>(&self, f: impl FnOnce(&L) -> R) -> Option<R> {
        self.layer.try_borrow().ok().map(|l| f(&l))
    }

    /// Changes the layer and repaints it alone (`None` while it is painting).
    pub fn update<R>(&self, cx: &mut App, f: impl FnOnce(&mut L) -> R) -> Option<R> {
        let result = self.layer.try_borrow_mut().ok().map(|mut l| f(&mut l))?;
        cx.notify(self.view.entity_id());
        Some(result)
    }

    /// The view the layer paints in: what its sources wake.
    pub fn view_id(&self) -> EntityId {
        self.view.entity_id()
    }

    /// Removes the layer from its surface and stops watching its sources.
    pub fn detach(self, cx: &mut App) {
        if let Ok(layer) = self.layer.try_borrow() {
            layer.unwatch(self.view.entity_id(), cx);
        }
        if let Some(slots) = self.slots.upgrade() {
            let id = self.view.entity_id();
            slots.borrow_mut().retain(|s| s.view.entity_id() != id);
        }
    }
}

/// Before the live regions lay out: when the host rendered a new view, store it and wake every
/// live layer, so they repaint in this frame with the static layers' context.
struct LiveSync {
    live: LiveLayers,
    view: Option<LiveView>,
}

impl IntoElement for LiveSync {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for LiveSync {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if let Some(view) = self.view.take()
            && let Ok(mut shared) = self.live.view.try_borrow_mut()
            && shared.as_ref() != Some(&view)
        {
            *shared = Some(view);
            for slot in self.live.slots.borrow().iter() {
                cx.notify(slot.view.entity_id());
            }
        }
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
