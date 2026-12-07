//! [`Gestures`]: the [`Gesture`] machine attached to an element, with pointer capture,
//! Escape, live modifiers, a lost release and the wheel.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    App, Bounds, DispatchPhase, Element, ElementId, EntityId, FocusHandle, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement, LayoutId,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Refineable, ScrollDelta, ScrollEvent, Style,
    StyleRefinement, Styled, Window,
};

use guiraffe_core::ModifiersExt;

use super::{DRAG_THRESHOLD, Drag, Gesture, GestureStep, Modifiers};

/// A wheel turn over the element, in element-local coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Wheel {
    pub position: Point<Pixels>,
    pub delta: ScrollDelta,
    pub modifiers: Modifiers,
}

/// A hit test: the subject under a local point.
pub type GestureHit<H> = Rc<dyn Fn(Point<Pixels>, &App) -> Option<H>>;
type StepFn<H> = Rc<dyn Fn(GestureStep<H>, &mut Window, &mut App)>;
type WheelFn = Rc<dyn Fn(&Wheel, &mut Window, &mut App)>;
type HoverFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;

struct Inner<H: 'static> {
    machine: Gesture<H>,
    /// `None`: the theme's [`drag_slop`](guiraffe_core::GuiraffeTheme::drag_slop), read at
    /// each press.
    threshold: Option<f32>,
    /// The element's bounds as last painted (window space).
    bounds: Bounds<Pixels>,
    button: Option<MouseButton>,
    focus: Option<FocusHandle>,
    hit: Option<GestureHit<H>>,
    on_step: Option<StepFn<H>>,
    on_wheel: Option<WheelFn>,
    on_hover: Option<HoverFn>,
    /// Whether the pointer was over the element at the last move ([`Gestures::on_hover`]).
    hovered: bool,
    /// The view that last painted the element, notified on a press.
    view: Option<EntityId>,
    window: Option<gpui_kit::WindowId>,
    live_modifiers: bool,
    /// Escape, anywhere in the window while a button is down (made at the first press).
    escape: Option<gpui_kit::Subscription>,
}

/// A [`Gesture`] machine shared between a view and the element it is attached to
/// ([`GestureExt::gestures`]). Cheap to clone (one `Rc`); keep one in the view, built once,
/// and attach it in every render. Every position it reports is local to the element.
///
/// ```ignore
/// let gestures = Gestures::new(0.)
///     .only(MouseButton::Left)
///     .focus_on_press(focus.clone())
///     .on_step(move |step, window, cx| { /* Press, Begin, Update, End, Cancel, Click */ });
/// // in render:
/// div().track_focus(&focus).size(px(160.)).gestures(&gestures)
/// ```
pub struct Gestures<H: 'static> {
    inner: Rc<RefCell<Inner<H>>>,
}

impl<H: 'static> Clone for Gestures<H> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<H: Clone + 'static> Default for Gestures<H> {
    fn default() -> Self {
        Self::themed()
    }
}

impl<H: Clone + 'static> Gestures<H> {
    /// Drags start after the theme's [`drag_slop`](guiraffe_core::GuiraffeTheme::drag_slop)
    /// (read at each press; [`DRAG_THRESHOLD`] by default). The default.
    pub fn themed() -> Self {
        let gestures = Self::new(DRAG_THRESHOLD);
        gestures.inner.borrow_mut().threshold = None;
        gestures
    }

    /// Drags start after `threshold` px (see [`Gesture::new`]); 0 for press-to-drag.
    pub fn new(threshold: f32) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                machine: Gesture::new(threshold),
                threshold: Some(threshold),
                bounds: Bounds::default(),
                button: None,
                focus: None,
                hit: None,
                on_step: None,
                on_wheel: None,
                on_hover: None,
                hovered: false,
                view: None,
                window: None,
                live_modifiers: false,
                escape: None,
            })),
        }
    }

    /// Follow modifier changes without a pointer move during a press (the element must
    /// have focus: [`Gestures::focus_on_press`]). Off by default: moves carry the modifiers,
    /// and the listener costs two allocations per frame while a button is down.
    pub fn live_modifiers(self) -> Self {
        self.inner.borrow_mut().live_modifiers = true;
        self
    }

    /// Answer only presses of `button` (every button by default).
    pub fn only(self, button: MouseButton) -> Self {
        self.inner.borrow_mut().button = Some(button);
        self
    }

    /// Focus `handle` on a press (keyboard-first controls; live modifier changes need it).
    pub fn focus_on_press(self, handle: FocusHandle) -> Self {
        self.inner.borrow_mut().focus = Some(handle);
        self
    }

    /// The subject under a local point, for [`Press::item`](super::Press::item) and the
    /// drag's subject. Without it, every subject is `None`.
    pub fn hit(self, hit: impl Fn(Point<Pixels>, &App) -> Option<H> + 'static) -> Self {
        self.inner.borrow_mut().hit = Some(Rc::new(hit));
        self
    }

    /// Hear every step (never [`GestureStep::None`]).
    pub fn on_step(self, f: impl Fn(GestureStep<H>, &mut Window, &mut App) + 'static) -> Self {
        self.inner.borrow_mut().on_step = Some(Rc::new(f));
        self
    }

    /// Hear wheel turns over the element.
    pub fn on_wheel(self, f: impl Fn(&Wheel, &mut Window, &mut App) + 'static) -> Self {
        self.inner.borrow_mut().on_wheel = Some(Rc::new(f));
        self
    }

    /// Hear the pointer enter (`true`) and leave (`false`) the element: the plain hit test
    /// of its box, during a press too, never changing the press or capture. Costs one
    /// window listener per paint (it shares the drag's move listener), plus one for the
    /// pointer leaving the window while hovered.
    pub fn on_hover(self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.inner.borrow_mut().on_hover = Some(Rc::new(f));
        self
    }

    /// Whether the pointer is over the element (with [`Gestures::on_hover`] set).
    pub fn is_hovered(&self) -> bool {
        self.inner.borrow().hovered
    }

    /// Record a hover change and tell the handler, outside any borrow.
    fn set_hovered(&self, over: bool, window: &mut Window, cx: &mut App) {
        let handler = {
            let mut inner = self.inner.borrow_mut();
            if inner.hovered == over {
                return;
            }
            inner.hovered = over;
            inner.on_hover.clone()
        };
        if let Some(f) = handler {
            f(over, window, cx);
        }
    }

    /// The drag threshold (`None`: the theme's drag slop); takes effect at the next press.
    pub fn set_threshold(&self, threshold: Option<f32>) {
        let mut inner = self.inner.borrow_mut();
        inner.threshold = threshold;
        if !inner.machine.is_active()
            && let Some(t) = threshold
        {
            inner.machine = Gesture::new(t);
        }
    }

    pub fn threshold(&self) -> f32 {
        self.inner.borrow().machine.threshold()
    }

    /// Whether a button is down (the element has pointer capture).
    pub fn is_active(&self) -> bool {
        self.inner.borrow().machine.is_active()
    }

    pub fn is_dragging(&self) -> bool {
        self.inner.borrow().machine.is_dragging()
    }

    /// The drag in progress.
    pub fn drag(&self) -> Option<Drag<H>> {
        self.inner.borrow().machine.drag().cloned()
    }

    /// The subject of the press or drag in progress.
    pub fn subject(&self) -> Option<H> {
        self.inner.borrow().machine.subject().cloned()
    }

    /// The element's bounds as last painted (window space).
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.inner.borrow().bounds
    }

    /// `position` (window space) local to the element.
    pub fn local(&self, position: Point<Pixels>) -> Point<Pixels> {
        position - self.inner.borrow().bounds.origin
    }

    /// Host cancel: drop the press or drag in progress and return its step (a drag's
    /// [`GestureStep::Cancel`]) without calling the step handler, since the host asked.
    pub fn cancel(&self) -> GestureStep<H> {
        self.inner.borrow_mut().machine.cancel()
    }

    /// Feed a step's result to the handler, outside any borrow.
    fn deliver(&self, step: GestureStep<H>, window: &mut Window, cx: &mut App) {
        if matches!(step, GestureStep::None) {
            return;
        }
        let handler = self.inner.borrow().on_step.clone();
        if let Some(f) = handler {
            f(step, window, cx);
        }
    }

    /// Escape: cancel what is in progress. True when there was something to cancel.
    pub fn escape(&self, window: &mut Window, cx: &mut App) -> bool {
        let (active, step) = {
            let mut inner = self.inner.borrow_mut();
            (inner.machine.is_active(), inner.machine.cancel())
        };
        self.deliver(step, window, cx);
        active
    }

    /// Register the window listeners for one frame: presses inside `hitbox`, and once a
    /// button is down, moves and the release anywhere in the window. `hit` overrides the
    /// stored hit test for this frame. Call during paint; [`GestureExt::gestures`] does.
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        hitbox: &Hitbox,
        hit: Option<GestureHit<H>>,
        window: &mut Window,
    ) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.bounds = bounds;
            inner.view = Some(window.current_view());
            inner.window = Some(window.window_handle().window_id());
        }
        let origin = bounds.origin;
        {
            let (this, hitbox, hit) = (self.clone(), hitbox.clone(), hit.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let (button, active, focus, stored) = {
                    let inner = this.inner.borrow();
                    (
                        inner.button,
                        inner.machine.is_active(),
                        inner.focus.clone(),
                        inner.hit.clone(),
                    )
                };
                if active || button.is_some_and(|b| b != e.button) {
                    return;
                }
                let p = e.position - origin;
                let item = hit.as_ref().or(stored.as_ref()).and_then(|f| f(p, cx));
                {
                    let mut inner = this.inner.borrow_mut();
                    if inner.threshold.is_none() {
                        let slop = guiraffe_core::GuiraffeTheme::global(cx).drag_slop;
                        if inner.machine.threshold() != slop {
                            inner.machine = Gesture::new(slop);
                        }
                    }
                }
                let step = this.inner.borrow_mut().machine.press(
                    item,
                    e.button,
                    p,
                    e.modifiers.to_modifiers(),
                    e.click_count,
                );
                if let Some(focus) = focus {
                    focus.focus(window, cx);
                }
                this.listen_for_escape(cx);
                // The capture listeners install when the view that painted us re-renders.
                let view = this.inner.borrow().view;
                if let Some(view) = view {
                    cx.notify(view);
                }
                this.deliver(step, window, cx);
            });
        }
        // Moves matter while a button is down, and for hover. Moves before the next frame
        // installs this listener are skipped harmlessly: positions are absolute, the next one
        // catches up. One listener serves both, so hover adds nothing during a drag.
        let (hover, hovered) = {
            let inner = self.inner.borrow();
            (inner.on_hover.is_some(), inner.hovered)
        };
        if self.is_active() || hover {
            let this = self.clone();
            let hitbox = hover.then(|| hitbox.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if let Some(hitbox) = &hitbox {
                    this.set_hovered(hitbox.is_hovered(window), window, cx);
                }
                if !this.is_active() {
                    return;
                }
                let step = if e.pressed_button.is_none() {
                    // The release happened outside the window: it never reaches us.
                    this.inner.borrow_mut().machine.cancel()
                } else {
                    this.inner
                        .borrow_mut()
                        .machine
                        .move_to(e.position - origin, e.modifiers.to_modifiers())
                };
                this.deliver(step, window, cx);
            });
        }
        if hover && hovered {
            // The pointer can leave the window without a final move.
            let this = self.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    this.set_hovered(false, window, cx);
                }
            });
        }
        {
            let this = self.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !this.is_active() {
                    return;
                }
                let step = this.inner.borrow_mut().machine.release(
                    e.button,
                    e.position - origin,
                    e.modifiers.to_modifiers(),
                );
                this.deliver(step, window, cx);
            });
        }
        if self.inner.borrow().on_wheel.is_some() {
            let (this, hitbox) = (self.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let f = this.inner.borrow().on_wheel.clone();
                if let Some(f) = f {
                    let wheel = Wheel {
                        position: e.position - origin,
                        delta: e.delta,
                        modifiers: e.modifiers.to_modifiers(),
                    };
                    f(&wheel, window, cx);
                }
            });
        }
    }

    /// Escape cancels while a button is down, whatever has focus: one keystroke
    /// interceptor per `Gestures`, made at its first press.
    fn listen_for_escape(&self, cx: &mut App) {
        if self.inner.borrow().escape.is_some() {
            return;
        }
        let weak = Rc::downgrade(&self.inner);
        let sub = cx.intercept_keystrokes(move |e, window, cx| {
            let Some(inner) = weak.upgrade() else { return };
            let this = Gestures { inner };
            let here = this.inner.borrow().window == Some(window.window_handle().window_id());
            if here && e.keystroke.key == "escape" && this.escape(window, cx) {
                cx.stop_propagation();
            }
        });
        self.inner.borrow_mut().escape = Some(sub);
    }

    /// A live modifier change (no pointer move): updates a drag.
    pub fn modifiers_changed(&self, modifiers: Modifiers, window: &mut Window, cx: &mut App) {
        let step = self.inner.borrow_mut().machine.modifiers(modifiers);
        self.deliver(step, window, cx);
    }
}

/// Attach [`Gestures`] to an element.
pub trait GestureExt: InteractiveElement + ParentElement + Sized {
    /// Drive `gestures` from this element: presses on it, then capture; Escape during a
    /// press (whatever has focus); modifier changes without a move when opted in
    /// ([`Gestures::live_modifiers`]); the wheel. Adds one absolutely positioned, full-size child that measures the element.
    /// Idle, it costs the child and two window listeners per paint.
    fn gestures<H: Clone + 'static>(self, gestures: &Gestures<H>) -> Self {
        let active = gestures.is_active();
        let mut el = self;
        if active && gestures.inner.borrow().live_modifiers {
            let mods = gestures.clone();
            el = el.on_modifiers_changed(move |e: &ModifiersChangedEvent, window, cx| {
                mods.modifiers_changed(e.modifiers.to_modifiers(), window, cx);
            });
        }
        el.child(GestureLayer {
            gestures: gestures.clone(),
        })
    }
}

impl<E: InteractiveElement + ParentElement + Sized> GestureExt for E {}

/// The measuring, hit-testing child [`GestureExt::gestures`] adds.
struct GestureLayer<H: 'static> {
    gestures: Gestures<H>,
}

impl<H: Clone + 'static> IntoElement for GestureLayer<H> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<H: Clone + 'static> Element for GestureLayer<H> {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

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
        let mut style = Style::default();
        style.refine(&StyleRefinement::default().absolute().inset_0());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Option<Hitbox> {
        Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(hitbox) = hitbox {
            self.gestures.paint(bounds, hitbox, None, window);
        }
    }
}
