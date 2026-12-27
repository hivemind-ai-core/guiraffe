//!
//! A Rust `ui!` example.
//!
//! ```ignore
//! ui! { div { {cx.new(|cx| SortableBoard::new(columns, cx).with_grid(2))} } }
//! ```
mod board;
mod chrome;
mod ghost;
pub use board::{BoardDragOverlay, Card, SortableBoard, gap_at};
pub use ghost::{GhostStatus, GhostStyle, GhostTone};
pub mod dock;
pub mod sortable;

use guiraffe_core::widget_specs::dnd as widget_specs;
use guiraffe_gpui::{
    AnyView, App, AppContext, Bounds, Context, CursorStyle, Entity, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, ScrollHandle,
    StatefulInteractiveElement, StyleRefinement, Styled, Subscription, WeakEntity, Window, div, px,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, Default)]
pub enum Axis {
    #[default]
    Both,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Default)]
pub struct Constraints {
    pub axis: Axis,
    pub containment: Option<Bounds<Pixels>>,
}

impl Constraints {
    /// Projects the pointer onto the allowed axis and bounds.
    pub fn position(self, origin: Point<Pixels>, mut pointer: Point<Pixels>) -> Point<Pixels> {
        match self.axis {
            Axis::Both => {}
            Axis::Horizontal => pointer.y = origin.y,
            Axis::Vertical => pointer.x = origin.x,
        }
        if let Some(bounds) = self.containment {
            let end = bounds.bottom_right();
            pointer.x = pointer.x.max(bounds.origin.x).min(end.x);
            pointer.y = pointer.y.max(bounds.origin.y).min(end.y);
        }
        pointer
    }
}

pub struct Drag<T> {
    pub payload: Rc<T>,
    pub constraints: Constraints,
    origin: Cell<Point<Pixels>>,
    gesture: RefCell<Weak<()>>,
    /// The drag's preview, released when the drag ends (dropped or cancelled).
    preview: RefCell<Option<WeakEntity<Preview>>>,
}

impl<T> Drag<T> {
    pub fn position(&self, pointer: Point<Pixels>) -> Point<Pixels> {
        self.constraints.position(self.origin.get(), pointer)
    }
}

struct Preview {
    view: AnyView,
    constraints: Constraints,
    origin: Point<Pixels>,
    _gesture: Rc<()>,
}

/// Keeps the app-wide Escape handler of [`cancel_drags_on_escape`] alive.
struct EscapeCancelsDrags(#[allow(dead_code)] Subscription);

/// Hover ends to run when Escape cancels a drag: one per drop target hovered by a gesture,
/// pruned once that gesture is gone. The drag preview's release also ends a hover, but a
/// retained frame can keep the preview alive until the next draw.
#[derive(Default)]
struct DragEndListeners(Vec<(Weak<()>, DragEnd)>);

/// Ends one drop target's hover.
type DragEnd = Rc<dyn Fn(&mut App)>;

impl guiraffe_gpui::Global for DragEndListeners {}

/// Run `f` if Escape cancels the drag whose gesture is `gesture`.
fn on_escape_cancel(gesture: Weak<()>, f: DragEnd, cx: &mut App) {
    let listeners = cx.default_global::<DragEndListeners>();
    listeners.0.retain(|(g, _)| g.strong_count() > 0);
    listeners.0.push((gesture, f));
}

impl guiraffe_gpui::Global for EscapeCancelsDrags {}

/// Makes Escape cancel any GPUI drag in progress, in every window, whoever started it
/// (`DragSource`, a board, or a plain `on_drag`). The key is consumed only when a drag
/// was cancelled. Idempotent; [`init`] and every `DragSource` drag call it.
pub fn cancel_drags_on_escape(cx: &mut App) {
    if cx.has_global::<EscapeCancelsDrags>() {
        return;
    }
    let subscription = cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape" && cx.stop_active_drag(window) {
            let ended = cx
                .try_global::<DragEndListeners>()
                .map(|l| l.0.iter().map(|(_, f)| f.clone()).collect::<Vec<_>>())
                .unwrap_or_default();
            if cx.has_global::<DragEndListeners>() {
                cx.global_mut::<DragEndListeners>().0.clear();
            }
            for f in ended {
                f(cx);
            }
            cx.stop_propagation();
        }
    });
    cx.set_global(EscapeCancelsDrags(subscription));
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pointer = window.mouse_position();
        let delta = self.constraints.position(self.origin, pointer) - pointer;
        div()
            .relative()
            .left(delta.x)
            .top(delta.y)
            .child(self.view.clone())
    }
}

pub struct DragSource<T> {
    pub payload: T,
    pub constraints: Constraints,
    pub focus: Option<FocusHandle>,
}

impl<T: 'static> DragSource<T> {
    pub fn new(payload: T) -> Self {
        Self {
            payload,
            constraints: Constraints::default(),
            focus: None,
        }
    }

    pub fn attach<E: StatefulInteractiveElement + Styled, P: Render>(
        self,
        element: E,
        preview: impl Fn(&T, &mut Window, &mut App) -> Entity<P> + 'static,
    ) -> E {
        self.attach_with(element, move |payload, _, window, cx| {
            preview(payload, window, cx).into()
        })
    }

    /// Like [`DragSource::attach`], with a ghost for the preview: `render` draws the
    /// dragged element again (the same element the source draws), translucent and lifted,
    /// with `status` as a chip under it. The pointer keeps the place it grabbed.
    pub fn attach_ghost<E: StatefulInteractiveElement + Styled>(
        self,
        element: E,
        status: GhostStatus,
        style: GhostStyle,
        render: impl Fn(&T, &mut Window, &mut App) -> guiraffe_gpui::AnyElement + 'static,
    ) -> E {
        let render = Rc::new(render);
        self.attach_with(element, move |payload, grab, _, cx| {
            let payload = payload.clone();
            let render = render.clone();
            cx.new(|_| ghost::Ghost {
                render: Rc::new(move |window, cx| render(&payload, window, cx)),
                status: status.clone(),
                style,
                grab,
            })
            .into()
        })
    }

    /// Attach a custom preview that needs the shared payload and GPUI's
    /// cursor offset at drag initiation. GPUI already subtracts that offset
    /// from the pointer when positioning the preview.
    pub fn attach_with<E: StatefulInteractiveElement + Styled>(
        self,
        element: E,
        preview: impl Fn(&Rc<T>, Point<Pixels>, &mut Window, &mut App) -> AnyView + 'static,
    ) -> E {
        let drag = Drag {
            payload: Rc::new(self.payload),
            constraints: self.constraints,
            origin: Cell::default(),
            gesture: RefCell::default(),
            preview: RefCell::default(),
        };
        let element =
            element
                .cursor(CursorStyle::OpenHand)
                .on_drag(drag, move |drag, grab, window, cx| {
                    let origin = window.mouse_position();
                    drag.origin.set(origin);
                    let gesture = Rc::new(());
                    *drag.gesture.borrow_mut() = Rc::downgrade(&gesture);
                    let view = preview(&drag.payload, grab, window, cx);
                    cancel_drags_on_escape(cx);
                    let preview = cx.new(|_| Preview {
                        view,
                        origin,
                        constraints: drag.constraints,
                        _gesture: gesture,
                    });
                    *drag.preview.borrow_mut() = Some(preview.downgrade());
                    preview
                });
        if let Some(focus) = self.focus {
            element.track_focus(&focus)
        } else {
            element
        }
    }
}

pub struct DropTarget;

impl DropTarget {
    pub fn attach<T: 'static, E: InteractiveElement>(
        element: E,
        accept: impl Fn(&T, Point<Pixels>, &App) -> bool + 'static,
        indicator: impl Fn(StyleRefinement, &T, &App) -> StyleRefinement + 'static,
        drop: impl Fn(&T, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> E {
        element
            .can_drop(move |value, window, cx| {
                value.downcast_ref::<Drag<T>>().is_some_and(|value| {
                    accept(&value.payload, value.position(window.mouse_position()), cx)
                })
            })
            .drag_over::<Drag<T>>(move |style, payload, _, cx| {
                indicator(style, &payload.payload, cx)
            })
            .on_drop::<Drag<T>>(move |payload, window, cx| {
                drop(
                    &payload.payload,
                    payload.position(window.mouse_position()),
                    window,
                    cx,
                );
            })
    }
}

/// Where a drag hovers over a drop target, for [`DropTarget::attach_with_move`]. Retain one
/// per target across renders (like [`EdgeAutoScroll`]): it remembers whether the pointer is
/// over the target, so the target hears once when the hover ends.
#[derive(Clone, Default)]
pub struct DropHover(Rc<HoverState>);

#[derive(Default)]
struct HoverState {
    /// Whether an accepted drag is over the target.
    hovering: Cell<bool>,
    /// The gesture last seen over the target.
    gesture: RefCell<Weak<()>>,
    /// The gesture whose end is already being watched.
    watched: RefCell<Weak<()>>,
}

impl DropHover {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether an accepted drag is over the target.
    pub fn is_hovered(&self) -> bool {
        self.0.hovering.get()
    }

    /// Record a pointer move of `drag`; returns whether the hover state changed.
    fn moved<T>(&self, drag: &Drag<T>, over: bool) -> bool {
        let gesture = drag.gesture.borrow().clone();
        let mut current = self.0.gesture.borrow_mut();
        let was = self.0.hovering.get() && Weak::ptr_eq(&current, &gesture);
        *current = gesture;
        self.0.hovering.set(over);
        was != over
    }

    /// Whether the end of `drag` still has to be watched (once per gesture).
    fn watch<T>(&self, drag: &Drag<T>) -> bool {
        let gesture = drag.gesture.borrow().clone();
        let mut watched = self.0.watched.borrow_mut();
        if Weak::ptr_eq(&watched, &gesture) {
            return false;
        }
        *watched = gesture;
        true
    }

    /// End the hover; returns whether it was hovering.
    fn leave(&self) -> bool {
        self.0.hovering.replace(false)
    }
}

impl DropTarget {
    /// Like [`DropTarget::attach`], and also reports where an accepted drag hovers, so the
    /// host can show an insertion gap or a ghost. `hover` gets `Some((payload, position))`
    /// on every pointer move over the element while `accept` holds, and `None` once when the
    /// pointer leaves, the payload stops being accepted, or the drag ends anywhere
    /// (dropped or cancelled with Escape). On a drop here `None` comes before `drop`.
    /// `state` must be retained across renders. Only drags started by [`DragSource`] are seen.
    pub fn attach_with_move<T: 'static, E: InteractiveElement>(
        element: E,
        state: &DropHover,
        accept: impl Fn(&T, Point<Pixels>, &App) -> bool + 'static,
        indicator: impl Fn(StyleRefinement, &T, &App) -> StyleRefinement + 'static,
        hover: impl Fn(Option<(&T, Point<Pixels>)>, &mut App) + 'static,
        drop: impl Fn(&T, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> E {
        let accept = Rc::new(accept);
        let hover = Rc::new(hover);
        let (moving, dropping) = (state.clone(), state.clone());
        let (accept_move, hover_drop) = (accept.clone(), hover.clone());
        let element = element.on_drag_move::<Drag<T>>(move |event, window, cx| {
            let drag = event.drag(cx);
            let position = drag.position(window.mouse_position());
            let over = event.bounds.contains(&event.event.position)
                && accept_move(&drag.payload, position, cx);
            let changed = moving.moved(drag, over);
            if over {
                let mut escape = None;
                let preview = drag.preview.borrow().as_ref().and_then(|p| p.upgrade());
                if let Some(preview) = preview.filter(|_| moving.watch(drag)) {
                    let (state, hover) = (moving.clone(), hover.clone());
                    let end: DragEnd = Rc::new(move |cx| {
                        if state.leave() {
                            hover(None, cx);
                        }
                    });
                    let on_release = end.clone();
                    cx.observe_release(&preview, move |_, cx| on_release(cx))
                        .detach();
                    escape = Some(end);
                }
                let gesture = drag.gesture.borrow().clone();
                let payload = drag.payload.clone();
                if let Some(end) = escape {
                    on_escape_cancel(gesture, end, cx);
                }
                hover(Some((&payload, position)), cx);
            } else if changed {
                hover(None, cx);
            }
        });
        Self::attach(
            element,
            move |payload, position, cx| accept(payload, position, cx),
            indicator,
            move |payload, position, window, cx| {
                if dropping.leave() {
                    hover_drop(None, cx);
                }
                drop(payload, position, window, cx);
            },
        )
    }
}

/// Scroll displacement per tick. Positive values move toward the trailing edge.
pub fn edge_scroll(
    position: Pixels,
    start: Pixels,
    end: Pixels,
    edge: Pixels,
    speed: Pixels,
) -> Pixels {
    let edge = edge.min((end - start) / 2.0);
    if edge <= px(0.) || position < start || position > end {
        return px(0.);
    }
    let trailing = ((position - (end - edge)) / edge).max(0.);
    let leading = (((start + edge) - position) / edge).max(0.);
    speed * (trailing - leading)
}

/// Handles a keyboard gesture on a focused source. The destination resolver
/// supplies descriptions and acceptance for the application's list or grid.
pub struct KeyboardDrag {
    destination: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyboardEvent {
    PickedUp(usize),
    Moved(usize),
    Dropped(usize),
    Cancelled,
}

impl KeyboardDrag {
    pub fn new() -> Self {
        Self { destination: None }
    }

    pub fn key(
        &mut self,
        key: &str,
        source: usize,
        step: impl FnOnce(usize, &str) -> Option<usize>,
        accept: impl FnOnce(usize) -> bool,
    ) -> Option<KeyboardEvent> {
        match (key, self.destination) {
            ("space", None) => {
                self.destination = Some(source);
                Some(KeyboardEvent::PickedUp(source))
            }
            ("space", Some(index)) if accept(index) => {
                self.destination = None;
                Some(KeyboardEvent::Dropped(index))
            }
            ("escape", Some(_)) => {
                self.destination = None;
                Some(KeyboardEvent::Cancelled)
            }
            ("up" | "down" | "left" | "right", Some(index)) => {
                let next = step(index, key).filter(|next| *next != index)?;
                self.destination = Some(next);
                Some(KeyboardEvent::Moved(next))
            }
            _ => None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.destination.is_some()
    }
}

impl Default for KeyboardDrag {
    fn default() -> Self {
        Self::new()
    }
}

/// Exposes a status message as a polite live region. Keep the element ID
/// stable as the text changes and give the element an accessibility role.
pub fn announce<E: StatefulInteractiveElement>(
    element: E,
    message: guiraffe_gpui::SharedString,
) -> E {
    element.a11y_synthetic_children(move |tree| {
        let node = tree.parent_node();
        node.set_live(accesskit::Live::Polite);
        node.set_label(message.to_string());
    })
}

/// Keeps a vertical viewport scrolling while a matching drag stays near an edge.
/// Retain the handle across renders and pass the same scroll handle to GPUI's
/// `track_scroll` on the attached element.
#[derive(Clone)]
pub struct EdgeAutoScroll {
    scroll: ScrollHandle,
    edge: Pixels,
    speed: Pixels,
    scheduled: Rc<Cell<bool>>,
}

impl EdgeAutoScroll {
    pub fn new(scroll: ScrollHandle, edge: Pixels, speed: Pixels) -> Self {
        Self {
            scroll,
            edge,
            speed,
            scheduled: Rc::new(Cell::new(false)),
        }
    }

    pub fn attach<T: 'static, E: InteractiveElement>(&self, element: E) -> E {
        let control = self.clone();
        element.on_drag_move::<Drag<T>>(move |event, window, cx| {
            let drag = event.drag(cx);
            if control.scheduled.get() || !event.bounds.contains(&event.event.position) {
                return;
            }
            let gesture = drag.gesture.borrow().clone();
            control.clone().tick(gesture, window, cx);
        })
    }

    fn tick(self, gesture: Weak<()>, window: &mut Window, cx: &mut App) {
        self.scheduled.set(false);
        let bounds = self.scroll.bounds();
        let pointer = window.mouse_position();
        if !cx.has_active_drag() || gesture.upgrade().is_none() || !bounds.contains(&pointer) {
            return;
        }
        let amount = edge_scroll(
            pointer.y,
            bounds.top(),
            bounds.bottom(),
            self.edge,
            self.speed,
        );
        let mut offset = self.scroll.offset();
        let next = (offset.y - amount)
            .max(-self.scroll.max_offset().y)
            .min(px(0.));
        if next == offset.y {
            return;
        }
        offset.y = next;
        self.scroll.set_offset(offset);
        window.refresh();
        self.scheduled.set(true);
        window.on_next_frame(move |window, cx| self.tick(gesture, window, cx));
    }
}

/// Register the sortable board for document authoring.
pub fn init(cx: &mut guiraffe_gpui::App) {
    if !cx.has_global::<guiraffe_core::GuiraffeTheme>() {
        guiraffe_components::init(cx);
    }
    cancel_drags_on_escape(cx);
    board::document::register(cx);
    dock::skin::init(cx);
    dock::document::register(cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{point, size};

    #[test]
    fn edge_scroll_ramps_and_stops_outside_the_viewport() {
        let displacement = |position| edge_scroll(px(position), px(10.), px(110.), px(20.), px(8.));
        assert_eq!(displacement(9.), px(0.));
        assert_eq!(displacement(20.), px(-4.));
        assert_eq!(displacement(60.), px(0.));
        assert_eq!(displacement(100.), px(4.));
        assert_eq!(displacement(111.), px(0.));
    }

    #[test]
    fn axis_lock_and_containment_project_drag_coordinates() {
        let limits = Constraints {
            axis: Axis::Vertical,
            containment: Some(Bounds::new(point(px(10.), px(20.)), size(px(60.), px(40.)))),
        };
        assert_eq!(
            limits.position(point(px(30.), px(30.)), point(px(0.), px(100.))),
            point(px(30.), px(60.))
        );
    }
}
