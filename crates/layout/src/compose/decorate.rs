//! Overlays and underlays on any element (#241): drawn at the element's
//! bounds, with no wrapper box and no state entity. See
//! `docs/design/compositing.md`.

use guiraffe_gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Window,
};

/// One decoration: what is drawn, and whether it takes pointer input.
struct Layer {
    element: AnyElement,
    input: bool,
}

/// An element with an underlay drawn under it and an overlay drawn over it,
/// both at its bounds ([`Decorate`]).
///
/// The element is laid out as it is: the decorations add no box around it
/// and take no room. Each is laid out on its own at the element's size (a
/// `size_full` decoration fills it), after the element. By default they pass
/// input through: no hitbox, never hovered, occluding nothing. Use a
/// [`region`](crate::region) or [`paint_view`](crate::paint_view) as the
/// decoration to redraw it without the element. Each decoration paints
/// inside a paint layer at the element's bounds, so one that moves over the
/// element is patched into last frame.
pub struct Decorated {
    child: AnyElement,
    underlay: Option<Layer>,
    overlay: Option<Layer>,
}

/// Adds an underlay or overlay to any element.
///
/// ```
/// use guiraffe_gpui::{IntoElement, Styled, div, px};
/// use guiraffe_layout::Decorate;
///
/// fn row() -> impl IntoElement {
///     div()
///         .h(px(20.))
///         .with_underlay(div().size_full())
///         .with_overlay(div().size_full())
/// }
/// ```
pub trait Decorate: IntoElement + Sized {
    /// Draws `underlay` under this element, at its bounds.
    fn with_underlay(self, underlay: impl IntoElement) -> Decorated {
        Decorated::new(self).with_underlay(underlay)
    }

    /// Draws `overlay` over this element, at its bounds.
    fn with_overlay(self, overlay: impl IntoElement) -> Decorated {
        Decorated::new(self).with_overlay(overlay)
    }
}

impl<E: IntoElement> Decorate for E {}

impl Decorated {
    /// `child` with no decorations yet.
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            child: child.into_any_element(),
            underlay: None,
            overlay: None,
        }
    }

    /// Draws `underlay` under the element, replacing any underlay.
    pub fn with_underlay(mut self, underlay: impl IntoElement) -> Self {
        self.underlay = Some(Layer {
            element: underlay.into_any_element(),
            input: false,
        });
        self
    }

    /// Draws `overlay` over the element, replacing any overlay.
    pub fn with_overlay(mut self, overlay: impl IntoElement) -> Self {
        self.overlay = Some(Layer {
            element: overlay.into_any_element(),
            input: false,
        });
        self
    }

    /// Lets the underlay take pointer input where the element does not cover it.
    pub fn underlay_input(mut self, input: bool) -> Self {
        if let Some(layer) = &mut self.underlay {
            layer.input = input;
        }
        self
    }

    /// Lets the overlay take pointer input; it is then over the element.
    pub fn overlay_input(mut self, input: bool) -> Self {
        if let Some(layer) = &mut self.overlay {
            layer.input = input;
        }
        self
    }
}

impl IntoElement for Decorated {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

fn prepaint_layer(
    layer: &mut Option<Layer>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layer) = layer else { return };
    let available = bounds.size.map(AvailableSpace::Definite);
    let element = &mut layer.element;
    window.with_input_inert(!layer.input, |window| {
        element.prepaint_as_root(bounds.origin, available, window, cx);
    });
}

/// Paints a decoration inside a paint layer at the element's bounds: what it
/// draws takes the layer's draw order wherever it lies, so a decoration that
/// moves over the element is patched into last frame.
fn paint_decoration(
    layer: &mut Option<Layer>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layer) = layer else { return };
    let element = &mut layer.element;
    window.with_input_inert(!layer.input, |window| {
        window.paint_layer(bounds, |window| element.paint(window, cx))
    });
}

impl Element for Decorated {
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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Hitboxes in drawing order: the topmost is inserted last.
        prepaint_layer(&mut self.underlay, bounds, window, cx);
        self.child.prepaint(window, cx);
        prepaint_layer(&mut self.overlay, bounds, window, cx);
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
        paint_decoration(&mut self.underlay, bounds, window, cx);
        self.child.paint(window, cx);
        paint_decoration(&mut self.overlay, bounds, window, cx);
    }
}
