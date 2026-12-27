//! Live layers in a host's stack: a plot's ([`PlotSurface::add_live_layer`]
//! (super::PlotSurface::add_live_layer)) and a tracks view's.
//!
//! Each is a [live layer](guiraffe_layout::LiveLayer) stacked with the host's static layers and
//! woken by the sources it watches. A wake paints that layer and nothing else: the host does
//! not render, the static layers do not prepaint, and the layer is patched into last frame.
//! When the host renders with a new view (a pan, a zoom, a theme), its live layers are woken in
//! the same frame, before they are laid out, so they always paint what the static layers show.

use super::{Ink, PlotContext, Primitive, Tint, cache::LayerPaints};
use crate::{Axis, ValueRange};
use guiraffe_core::{GuiraffeTheme, PaintContext, Rgb, SurfaceKind};
use guiraffe_gpui::{
    AnyElement, App, Bounds, Element, ElementId, EntityId, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, Position, Style, Styled, Window,
};
use guiraffe_layout::{LiveContext, LiveHandle, LiveLayer, Region, live_layer_in};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// What a plot gives its live layers: the same axes and transform its static layers get, its
/// surface and its theme. A layer reads it straight from its frame:
///
/// ```
/// use guiraffe_core::live::LiveCell;
/// use guiraffe_core::PaintContext;
/// use guiraffe_layout::{LiveFrame, LiveLayer, Motion, Sources};
/// use guiraffe_timeline::{Ink, PlotFrame, Primitive};
///
/// struct Dot { at: LiveCell<[f64; 2]> }
/// impl LiveLayer<PlotFrame> for Dot {
///     fn watch(&self, sources: &mut Sources<'_>) { sources.add(&self.at); }
///     fn paint(&mut self, f: &LiveFrame<'_, PlotFrame>, p: &mut PaintContext<'_>) -> Motion {
///         let [x, y] = self.at.get();
///         let (x, y) = f.plot().transform().to_local((x, y));
///         let (x, y) = (f64::from(x), f64::from(y));
///         f.primitives(&[Primitive::Rect { x, y, w: 4., h: 4., ink: Ink::Accent }], p);
///         Motion::Settled
///     }
/// }
/// ```
pub struct PlotFrame {
    plot: PlotContext,
    background: Rgb,
    theme: Rc<GuiraffeTheme>,
}

impl LiveContext for PlotFrame {
    fn theme(&self) -> Option<&GuiraffeTheme> {
        Some(&self.theme)
    }
}

impl PlotFrame {
    /// The context the static layers get.
    pub fn plot(&self) -> PlotContext {
        self.plot
    }

    /// The plot's surface colour: inks resolve against it.
    pub fn background(&self) -> Rgb {
        self.background
    }

    /// `ink` on the plot's surface.
    pub fn color(&self, ink: Ink) -> Hsla {
        ink.color(&self.theme, self.background)
    }

    /// `tint` (an ink at an alpha) on the plot's surface.
    pub fn tint(&self, tint: Tint) -> Hsla {
        let mut c = self.color(tint.ink);
        c.a *= tint.alpha;
        c
    }

    /// Paints plot primitives as a static layer would, without its cache: pixel primitives
    /// relative to the plot's top left, path primitives in world units.
    pub fn primitives(&self, primitives: &[Primitive], p: &mut PaintContext<'_>) {
        super::paint(primitives, self.plot.transform(), self.background, p);
    }
}

/// The plot's view as the host last rendered it: what a live layer's context is made from.
#[derive(Clone, PartialEq)]
pub(crate) struct LiveView {
    pub axis: Axis,
    pub range: Option<ValueRange>,
    pub fit_x: Option<(f64, f64)>,
    pub surface: SurfaceKind,
    pub theme: Rc<GuiraffeTheme>,
    pub header: bool,
    pub row_height: f64,
    pub row_offset: f64,
}

impl HostView for LiveView {
    type Frame = PlotFrame;
    fn frame(&self, bounds: Bounds<Pixels>) -> PlotFrame {
        let width = f64::from(f32::from(bounds.size.width));
        PlotFrame {
            plot: super::plot_context(
                super::fit_axis(self.axis, self.fit_x, width),
                self.range,
                bounds,
                self.header,
                self.row_height,
                self.row_offset,
            ),
            background: self.theme.surfaces().of(self.surface),
            theme: self.theme.clone(),
        }
    }
}

/// What a host's live layers see of it: its view when it last rendered, made into the frame
/// context of a layer painting into some bounds.
pub(crate) trait HostView: Clone + PartialEq + 'static {
    type Frame: LiveContext;
    fn frame(&self, bounds: Bounds<Pixels>) -> Self::Frame;
}

/// Where a live layer sits in a plot's stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LivePlacement {
    /// Over every static layer (a playhead, voice dots).
    #[default]
    Over,
    /// Under static layer `n` and the ones after it, over the ones before it: `Below(1)` puts
    /// a spectrum between a grid (layer 0) and a response curve. Clamped to the stack.
    Below(usize),
}

impl LivePlacement {
    /// The static layer it sits under, in a stack of `layers`.
    pub(crate) fn split(self, layers: usize) -> usize {
        match self {
            Self::Over => layers,
            Self::Below(n) => n.min(layers),
        }
    }
}

struct Live {
    view: EntityId,
    region: Box<dyn Fn() -> Region>,
    paints: Box<dyn Fn() -> usize>,
    /// Its paints at the last mark.
    marked: Cell<usize>,
    placement: LivePlacement,
}

/// A host's live layers and the view they share. Clones share them.
pub(crate) struct LiveLayers<V> {
    slots: Rc<RefCell<Vec<Live>>>,
    view: Rc<RefCell<Option<V>>>,
    /// The view that last rendered the host: told to render again when a layer comes or goes.
    host: Rc<Cell<Option<EntityId>>>,
}

pub(crate) type PlotLive = LiveLayers<LiveView>;

impl<V> Clone for LiveLayers<V> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            view: self.view.clone(),
            host: self.host.clone(),
        }
    }
}

impl<V> Default for LiveLayers<V> {
    fn default() -> Self {
        Self {
            slots: Rc::default(),
            view: Rc::default(),
            host: Rc::default(),
        }
    }
}

impl<V: HostView> LiveLayers<V> {
    pub(crate) fn add<L: LiveLayer<V::Frame>>(
        &self,
        layer: L,
        placement: LivePlacement,
        cx: &mut App,
    ) -> LiveHandle<L, V::Frame> {
        let view = self.view.clone();
        let handle = live_layer_in(
            layer,
            move |bounds| Some(view.borrow().as_ref()?.frame(bounds)),
            cx,
        );
        let (placed, counted) = (handle.clone(), handle.clone());
        self.slots.borrow_mut().push(Live {
            view: handle.view_id(),
            region: Box::new(move || placed.region()),
            paints: Box::new(move || counted.paints()),
            marked: Cell::new(0),
            placement,
        });
        let (slots, host) = (Rc::downgrade(&self.slots), self.host.clone());
        let id = handle.view_id();
        handle.on_detach(move |cx| {
            if let Some(slots) = slots.upgrade() {
                slots.borrow_mut().retain(|s| s.view != id);
            }
            if let Some(host) = host.get() {
                cx.notify(host);
            }
        });
        // A layer added after the host rendered shows at its next render.
        if let Some(host) = self.host.get() {
            cx.notify(host);
        }
        handle
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    pub(crate) fn mark(&self) {
        for slot in self.slots.borrow().iter() {
            slot.marked.set((slot.paints)());
        }
    }

    pub(crate) fn counts(&self) -> Vec<LayerPaints> {
        self.slots
            .borrow()
            .iter()
            .map(|slot| {
                let painted = (slot.paints)().saturating_sub(slot.marked.get()) as u64;
                LayerPaints {
                    prepaints: painted,
                    painted,
                    replayed: 0,
                }
            })
            .collect()
    }

    /// The splits (static layer indices, ascending, deduplicated) live layers sit under in a
    /// stack of `layers`.
    pub(crate) fn splits(&self, layers: usize) -> Vec<usize> {
        let mut splits: Vec<usize> = self
            .slots
            .borrow()
            .iter()
            .map(|s| s.placement.split(layers))
            .collect();
        splits.sort_unstable();
        splits.dedup();
        splits
    }

    /// The step that hands the live layers the host's view: place it before every region.
    pub(crate) fn sync(&self, view: V) -> AnyElement {
        LiveSync {
            live: self.clone(),
            view: Some(view),
        }
        .into_any_element()
    }

    /// The regions of the live layers under static layer `split` (in a stack of `layers`), in
    /// the order added; every region when `split` is `None`.
    pub(crate) fn regions(&self, layers: usize, split: Option<usize>) -> Vec<AnyElement> {
        self.slots
            .borrow()
            .iter()
            .filter(|s| split.is_none_or(|n| s.placement.split(layers) == n))
            .map(|s| {
                (s.region)()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .into_any_element()
            })
            .collect()
    }
}

/// Before the live regions lay out: when the host rendered a new view, store it and wake every
/// live layer, so they repaint in this frame with the static layers' context.
struct LiveSync<V> {
    live: LiveLayers<V>,
    view: Option<V>,
}

impl<V: HostView> IntoElement for LiveSync<V> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<V: HostView> Element for LiveSync<V> {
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
        self.live.host.set(Some(window.current_view()));
        if let Some(view) = self.view.take()
            && let Ok(mut shared) = self.live.view.try_borrow_mut()
            && shared.as_ref() != Some(&view)
        {
            *shared = Some(view);
            for slot in self.live.slots.borrow().iter() {
                cx.notify(slot.view);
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
