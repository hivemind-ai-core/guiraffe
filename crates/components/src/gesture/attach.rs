//! [`Gestures`]: the [`Gesture`] machine attached to an element, with pointer capture,
//! Escape, live modifiers, a lost release and the wheel.

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    App, Bounds, DispatchPhase, FocusHandle, Hitbox, HitboxBehavior, InteractiveElement,
    IntoElement, KeyDownEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, ScrollDelta, ScrollEvent, Styled, Window, canvas,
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

struct Inner<H: 'static> {
    machine: Gesture<H>,
    /// The element's bounds as last painted (window space).
    bounds: Bounds<Pixels>,
    button: Option<MouseButton>,
    focus: Option<FocusHandle>,
    hit: Option<GestureHit<H>>,
    on_step: Option<StepFn<H>>,
    on_wheel: Option<WheelFn>,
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
        Self::new(DRAG_THRESHOLD)
    }
}

impl<H: Clone + 'static> Gestures<H> {
    /// Drags start after `threshold` px (see [`Gesture::new`]); 0 for press-to-drag.
    pub fn new(threshold: f32) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                machine: Gesture::new(threshold),
                bounds: Bounds::default(),
                button: None,
                focus: None,
                hit: None,
                on_step: None,
                on_wheel: None,
            })),
        }
    }

    /// Answer only presses of `button` (every button by default).
    pub fn only(self, button: MouseButton) -> Self {
        self.inner.borrow_mut().button = Some(button);
        self
    }

    /// Focus `handle` on a press, so Escape and modifier changes reach the element.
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

    /// The drag threshold; takes effect at the next press.
    pub fn set_threshold(&self, threshold: f32) {
        let mut inner = self.inner.borrow_mut();
        if !inner.machine.is_active() {
            inner.machine = Gesture::new(threshold);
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
        self.inner.borrow_mut().bounds = bounds;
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
                this.deliver(step, window, cx);
            });
        }
        {
            let this = self.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !this.is_active() {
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

    /// A live modifier change (no pointer move): updates a drag.
    pub fn modifiers_changed(&self, modifiers: Modifiers, window: &mut Window, cx: &mut App) {
        let step = self.inner.borrow_mut().machine.modifiers(modifiers);
        self.deliver(step, window, cx);
    }
}

/// Attach [`Gestures`] to an element.
pub trait GestureExt: InteractiveElement + ParentElement + Sized {
    /// Drive `gestures` from this element: presses on it, then capture; Escape and modifier
    /// changes while it (or a child) has focus ([`Gestures::focus_on_press`]); the wheel.
    /// Adds one absolutely positioned, full-size child that measures the element.
    fn gestures<H: Clone + 'static>(self, gestures: &Gestures<H>) -> Self {
        let (keys, mods, paint) = (gestures.clone(), gestures.clone(), gestures.clone());
        self.on_key_down(move |e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape" && keys.escape(window, cx) {
                cx.stop_propagation();
            }
        })
        .on_modifiers_changed(move |e: &ModifiersChangedEvent, window, cx| {
            mods.modifiers_changed(e.modifiers.to_modifiers(), window, cx);
        })
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| paint.paint(bounds, &hitbox, None, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }
}

impl<E: InteractiveElement + ParentElement + Sized> GestureExt for E {}
