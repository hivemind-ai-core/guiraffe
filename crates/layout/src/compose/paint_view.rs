//! Render-only blocks (#241): content that repaints at a fixed size without
//! rebuilding anything around it. See `docs/design/compositing.md`.

use super::region::{Region, region};
use guiraffe_core::{live::LivePublisher, paint::PaintContext};
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Render, Style, Window, relative, size,
};
use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;

/// What a [`PaintView`] paints: a meter, a playhead, a readout, a scrolling
/// waveform. It is given its bounds and paints into them.
pub trait Painter: 'static {
    /// Paints into [`PaintContext::bounds`].
    fn paint(&mut self, p: &mut PaintContext<'_>);
}

/// A view that only paints: its size comes from where it is placed
/// ([`paint_view`]), and it holds one [`Painter`].
///
/// Changing the painter through [`PaintView::update`] repaints this view
/// alone. Its host is not rendered, its siblings are copied from last frame,
/// and its size is the node its host laid out, so nothing is laid out again:
/// the view's one leaf node is reused. Use it for anything whose look changes
/// often and whose size does not.
///
/// The painter paints inside a paint layer over the view's bounds, so a
/// primitive it moves over other content (a playhead over a piano roll) is
/// patched into last frame instead of making the window draw again.
pub struct PaintView<P: Painter> {
    painter: Rc<RefCell<P>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl<P: Painter> PaintView<P> {
    /// A view painting with `painter`.
    pub fn new(painter: P, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            painter: Rc::new(RefCell::new(painter)),
            bounds: Rc::new(Cell::new(None)),
        })
    }

    /// The painter.
    pub fn painter(&self) -> Ref<'_, P> {
        self.painter.borrow()
    }

    /// Changes the painter with `f` and repaints this view alone.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut P) -> R, cx: &mut Context<Self>) -> R {
        let result = f(&mut self.painter.borrow_mut());
        cx.notify();
        result
    }

    /// Where the view was last painted (window coordinates), for hit testing.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }
}

impl<P: Painter> Render for PaintView<P> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        PaintLeaf {
            painter: self.painter.clone(),
            bounds: self.bounds.clone(),
        }
    }
}

/// Places a [`PaintView`]: a [`Region`] to size like any element
/// (`paint_view(&meter).w(px(8.)).h_full()`).
pub fn paint_view<P: Painter>(view: &Entity<PaintView<P>>) -> Region {
    region(view)
}

/// The one leaf a `PaintView` renders: fills the region, paints the painter.
struct PaintLeaf<P> {
    painter: Rc<RefCell<P>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl<P: Painter> IntoElement for PaintLeaf<P> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<P: Painter> Element for PaintLeaf<P> {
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
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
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
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.bounds.set(Some(bounds));
        // Whatever it reads may be a live value: this window's frames publish them.
        LivePublisher::ensure_attached(window, cx);
        if let Ok(mut painter) = self.painter.try_borrow_mut() {
            // In a layer over the view's bounds: what it paints takes the layer's draw
            // order wherever it lies, so a moving primitive over cached content is patched
            // into last frame (a bare one meeting other primitives each frame would not be).
            window.paint_layer(bounds, |window| {
                painter.paint(&mut PaintContext::new(bounds, window, cx))
            });
        }
    }
}
