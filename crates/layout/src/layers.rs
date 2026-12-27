//! `Layers`: an underlay, the content and an overlay stacked in the same
//! bounds, each drawn on its own, with one of them taking the input (#225).
//!
//! See `docs/design/layers.md`.

use crate::Decorated;
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, Entity, EventEmitter, FocusHandle,
    GlobalElementId, InspectorElementId, LayoutId, Pixels, Render, StyleRefinement, Window, div,
};

/// One of the three layers of a [`Layers`], bottom to top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerSlot {
    /// Drawn under the content.
    Underlay,
    /// The normal children.
    #[default]
    Content,
    /// Drawn over the content.
    Overlay,
}

impl LayerSlot {
    /// Every slot, bottom to top.
    pub const ALL: [LayerSlot; 3] = [LayerSlot::Underlay, LayerSlot::Content, LayerSlot::Overlay];

    fn index(self) -> usize {
        match self {
            LayerSlot::Underlay => 0,
            LayerSlot::Content => 1,
            LayerSlot::Overlay => 2,
        }
    }
}

/// Which layers take input: pure, so it is tested without a window.
///
/// One layer is active. It takes the pointer and the keyboard focus. The
/// others pass input through unless [`LayerRouting::set_receives_input`]
/// lets one take pointer input as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerRouting {
    active: LayerSlot,
    also: [bool; 3],
}

impl Default for LayerRouting {
    fn default() -> Self {
        Self::new(LayerSlot::Content)
    }
}

impl LayerRouting {
    /// `active` takes input, the others pass it through.
    pub fn new(active: LayerSlot) -> Self {
        Self {
            active,
            also: [false; 3],
        }
    }

    /// The layer that takes input and keyboard focus.
    pub fn active(&self) -> LayerSlot {
        self.active
    }

    /// Makes `slot` the active layer; the others pass input through again.
    /// Returns whether anything changed.
    pub fn set_active(&mut self, slot: LayerSlot) -> bool {
        let next = Self::new(slot);
        let changed = *self != next;
        *self = next;
        changed
    }

    /// Lets `slot` take pointer input besides the active layer (`true`), or
    /// pass it through (`false`). The active layer always takes input.
    /// Returns whether anything changed.
    pub fn set_receives_input(&mut self, slot: LayerSlot, receives: bool) -> bool {
        let flag = &mut self.also[slot.index()];
        let changed = *flag != receives;
        *flag = receives;
        changed
    }

    /// Whether `slot` takes pointer input. A layer that does not registers
    /// no hitboxes, so it is never hovered and occludes nothing.
    pub fn receives_input(&self, slot: LayerSlot) -> bool {
        slot == self.active || self.also[slot.index()]
    }
}

/// Emitted by [`LayersState`] when the active layer changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayersEvent {
    /// The layer that now takes input.
    ActiveChanged(LayerSlot),
}

/// The state of a [`Layers`]: which layer takes input, and the focus handle
/// keyboard focus moves to when a layer becomes active.
pub struct LayersState {
    routing: LayerRouting,
    /// The focus target of each layer: the layer's own (tracked by the
    /// layer's box) unless [`LayersState::set_layer_focus`] gave another.
    focus: [FocusHandle; 3],
    own_focus: [bool; 3],
}

impl EventEmitter<LayersEvent> for LayersState {}

impl LayersState {
    /// New state with the content active, as an entity.
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            routing: LayerRouting::default(),
            focus: [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()],
            own_focus: [true; 3],
        })
    }

    /// Which layers take input.
    pub fn routing(&self) -> LayerRouting {
        self.routing
    }

    /// The layer that takes input and keyboard focus.
    pub fn active_layer(&self) -> LayerSlot {
        self.routing.active()
    }

    /// The handle keyboard focus moves to when `slot` becomes active.
    pub fn layer_focus(&self, slot: LayerSlot) -> &FocusHandle {
        &self.focus[slot.index()]
    }

    /// Moves focus to `handle` (the focus handle of the layer's own view,
    /// say a piano roll's) when `slot` becomes active, instead of the layer's
    /// box. Keys then reach that view's handlers.
    pub fn set_layer_focus(&mut self, slot: LayerSlot, handle: FocusHandle) {
        self.focus[slot.index()] = handle;
        self.own_focus[slot.index()] = false;
    }

    /// Makes `slot` the active layer: it takes pointer input and keyboard
    /// focus, and the others pass input through. If focus was in one of the
    /// layers, or nowhere, it moves to `slot`'s focus handle. Only the layers
    /// whose input changed are drawn again; nothing happens when `slot` is
    /// already the only layer taking input.
    pub fn set_active_layer(
        &mut self,
        slot: LayerSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.routing.set_active(slot) {
            return;
        }
        let focus_in_layers = window.focused(cx).is_none()
            || self
                .focus
                .iter()
                .any(|handle| handle.contains_focused(window, cx));
        if focus_in_layers {
            window.focus(&self.focus[slot.index()], cx);
        }
        cx.emit(LayersEvent::ActiveChanged(slot));
        cx.notify();
    }

    /// Lets `slot` take pointer input besides the active layer, or pass it
    /// through again. See [`LayerRouting::set_receives_input`].
    pub fn set_receives_input(&mut self, slot: LayerSlot, receives: bool, cx: &mut Context<Self>) {
        if self.routing.set_receives_input(slot, receives) {
            cx.notify();
        }
    }
}

/// A cached view filling its layer: notifying it draws it again on its own,
/// without the other layers or the view around the [`Layers`].
/// A [`region`](crate::region) placed absolute and filling its layer.
pub fn layer_view<V: Render>(view: &Entity<V>) -> crate::Region {
    crate::region(view).absolute().inset_0().size_full()
}

/// An underlay, the content and an overlay stacked in the same bounds,
/// painted in that order. The active layer (see [`LayersState`]) takes
/// pointer and keyboard input; the others pass it through.
///
/// Each slot takes any element. Give a layer that is redrawn on its own a
/// cached view with [`layer_view`]: notifying it then re-renders it alone.
/// `Layers` adds no clip: the layers share its bounds and draw as they like.
///
/// ```
/// use guiraffe_gpui::{App, AppContext, Context, Entity, IntoElement, Render, Window, div};
/// use guiraffe_layout::{LayerSlot, Layers, LayersState, layer_view};
///
/// struct Curves;
/// impl Render for Curves {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         div()
///     }
/// }
///
/// fn editor(state: &Entity<LayersState>, curves: &Entity<Curves>) -> Layers {
///     Layers::new(state)
///         .content(div())
///         .overlay(layer_view(curves))
/// }
///
/// fn edit(state: &Entity<LayersState>, window: &mut Window, cx: &mut App) {
///     state.update(cx, |state, cx| state.set_active_layer(LayerSlot::Overlay, window, cx));
/// }
/// ```
#[derive(IntoElement)]
pub struct Layers {
    state: Entity<LayersState>,
    slots: [Option<AnyElement>; 3],
    style: StyleRefinement,
}

impl Layers {
    /// Layers driven by `state`, with nothing in them yet.
    pub fn new(state: &Entity<LayersState>) -> Self {
        Self {
            state: state.clone(),
            slots: [None, None, None],
            style: StyleRefinement::default(),
        }
    }

    /// What is drawn under the content.
    pub fn underlay(self, element: impl IntoElement) -> Self {
        self.slot(LayerSlot::Underlay, element)
    }

    /// The content: what the layers are about.
    pub fn content(self, element: impl IntoElement) -> Self {
        self.slot(LayerSlot::Content, element)
    }

    /// What is drawn over the content.
    pub fn overlay(self, element: impl IntoElement) -> Self {
        self.slot(LayerSlot::Overlay, element)
    }

    /// Puts `element` in `slot`, replacing what was there.
    pub fn slot(mut self, slot: LayerSlot, element: impl IntoElement) -> Self {
        self.slots[slot.index()] = Some(element.into_any_element());
        self
    }
}

impl Styled for Layers {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Layers {
    /// The content is the box `Layers` is styled as; the underlay and the
    /// overlay are its [`Decorate`] decorations, laid out at its bounds.
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.read(cx);
        let routing = state.routing;
        let [underlay, content, overlay] = self.slots;
        let layer = |slot: LayerSlot, layer: guiraffe_gpui::Stateful<guiraffe_gpui::Div>| {
            if state.own_focus[slot.index()] {
                layer.track_focus(&state.focus[slot.index()])
            } else {
                layer
            }
        };
        let mut root = div().id(ElementId::Name(slot_name(LayerSlot::Content).into()));
        *root.style() = self.style;
        let root = layer(LayerSlot::Content, root).children(content);
        let mut layers = Decorated::new(InputScope {
            inert: !routing.receives_input(LayerSlot::Content),
            child: root.into_any_element(),
        });
        for (slot, element) in [
            (LayerSlot::Underlay, underlay),
            (LayerSlot::Overlay, overlay),
        ] {
            let Some(element) = element else { continue };
            let decoration = layer(
                slot,
                div()
                    .id(ElementId::Name(slot_name(slot).into()))
                    .size_full(),
            )
            .child(element);
            let input = routing.receives_input(slot);
            layers = match slot {
                LayerSlot::Underlay => layers.with_underlay(decoration).underlay_input(input),
                _ => layers.with_overlay(decoration).overlay_input(input),
            };
        }
        layers
    }
}

fn slot_name(slot: LayerSlot) -> &'static str {
    match slot {
        LayerSlot::Underlay => "gr-layer-underlay",
        LayerSlot::Content => "gr-layer-content",
        LayerSlot::Overlay => "gr-layer-overlay",
    }
}

/// Lays out, prepaints and paints its child as is, without input when
/// `inert` (see `Window::with_input_inert`).
struct InputScope {
    inert: bool,
    child: AnyElement,
}

impl IntoElement for InputScope {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for InputScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = &mut self.child;
        let layout = window.with_input_inert(self.inert, |window| child.request_layout(window, cx));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        window.with_input_inert(self.inert, |window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        window.with_input_inert(self.inert, |window| child.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_active_layer_alone_takes_input() {
        let mut routing = LayerRouting::default();
        assert_eq!(routing.active(), LayerSlot::Content);
        assert!(routing.receives_input(LayerSlot::Content));
        assert!(!routing.receives_input(LayerSlot::Overlay));
        assert!(!routing.receives_input(LayerSlot::Underlay));
        assert!(routing.set_active(LayerSlot::Overlay));
        assert!(!routing.set_active(LayerSlot::Overlay));
        assert!(routing.receives_input(LayerSlot::Overlay));
        assert!(!routing.receives_input(LayerSlot::Content));
    }

    #[test]
    fn a_passive_layer_can_take_pointer_input_too_until_the_active_one_changes() {
        let mut routing = LayerRouting::new(LayerSlot::Content);
        assert!(routing.set_receives_input(LayerSlot::Underlay, true));
        assert!(!routing.set_receives_input(LayerSlot::Underlay, true));
        assert!(routing.receives_input(LayerSlot::Underlay));
        assert!(routing.set_active(LayerSlot::Overlay));
        assert!(!routing.receives_input(LayerSlot::Underlay));
    }
}
