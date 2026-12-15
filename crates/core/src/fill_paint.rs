//! [`FillPaint`]: an element that fills its parent and paints with one closure.
//!
//! A building block for custom-drawn layers (traces, plots, frames) that repaint often. Unlike
//! GPUI's `canvas`, which boxes its closures, the closure lives inline in the element, so
//! building one per frame allocates nothing of its own. It is absolutely positioned at inset 0,
//! so it sits over (or under) its siblings and never affects layout. It has no hit testing and
//! no cache: wrap it in an interactive `div` for input, and give it its own view when it should
//! repaint without its parent.
//!
//! ```ignore
//! div().relative().size_full().child(FillPaint::new(move |bounds, window, _| {
//!     window.paint_quad(fill(bounds, color));
//! }))
//! ```

use guiraffe_gpui::{
    App, Bounds, Edges, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Length, Pixels, Position, Style, Window, px, relative, size,
};

/// An element that fills its parent and runs `paint` once with its bounds. See the
/// [module docs](self).
pub struct FillPaint<F>(Option<F>);

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> FillPaint<F> {
    /// Paint with `paint(bounds, window, cx)` in this frame's paint phase.
    pub fn new(paint: F) -> Self {
        Self(Some(paint))
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> IntoElement for FillPaint<F> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> Element for FillPaint<F> {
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
            position: Position::Absolute,
            inset: Edges::all(Length::from(px(0.))),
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
        if let Some(paint) = self.0.take() {
            paint(bounds, window, cx);
        }
    }
}
