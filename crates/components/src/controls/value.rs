//! `ValueControl`: one parameter control over a [`ValueMapping`], drawn as a knob, a
//! slider, a fader or a number field by its [`ValueStyle`] (`const` presets
//! [`ValueStyle::KNOB`], [`ValueStyle::SLIDER`], [`ValueStyle::FADER`],
//! [`ValueStyle::NUMBER_FIELD`]; a host overrides any field).
//!
//! ```ignore
//! let cutoff = ValueControl::new()
//!     .mapping(ValueMap::new(20.0, 20_000.0).curve(Curve::Log).unit(Unit::Hertz))
//!     .style(ValueStyle::KNOB)
//!     .path("synth/cutoff")
//!     .build(window, cx);
//! let fader = ValueControl::new()
//!     .style(ValueStyle { length: Some(120.0), ..ValueStyle::FADER })
//!     .build(window, cx);
//! ```
//!
//! It is a protocol control entity like the rest of this module. Actions: `set_value`
//! (num), `increment`, `decrement`. A drag previews locally ([`ValueControl::preview`])
//! and commits one `set_value` in a `dispatch_batch` on release, so a drag is one undo
//! step. Host setters never emit, and every event carries the input's [`Source`].
//!
//! **Gestures, in every look** (#223), by [`GesturePreset`]
//! ([`ValueBuilder::gesture_preset`]). [`GesturePreset::Classic`] (the default): Shift- or
//! Alt/Option-drag adjusts fine, Control-click resets to [`ValueBuilder::reset_value`] (the
//! mapping's default unless set), and so does a double-click, except on a field, where it
//! opens typed entry. Arrow keys step (Shift: fine), Home/End go to the ends, the wheel
//! steps knobs and sliders. [`GesturePreset::Unified`] (#258): Shift is fine for drags, the
//! wheel and the arrows (Alt/Option-drag too); Control-click and Alt/Option-click (at
//! release) reset; double-click and Enter open typed entry in every look, through the
//! mapping's parser (Enter or blur commits once, Escape cancels); a right-click menu offers
//! Reset and Type value ([`ValueBuilder::menu_items`] appends the host's own). Every
//! gesture previews, commits and reports focus through the same path; a disabled control
//! ignores them all, and a modulation arc's own gestures come first. A bipolar mapping
//! draws from its centre and detents there.
//!
//! Wheel edits follow the app-wide [`ValueWheelPolicy`]. By default, an unfocused
//! control leaves the wheel to its scroll pane, including at the ends of the pane.
//!
//! **Modulation** in every look: a range ([`ValueControl::set_modulation`]) and per-route
//! arcs ([`ModArc`]) drawn as rings round a knob and lanes beside a slider's track (with
//! [`ValueStyle::show_mod_arcs`]). Alt- or Control-drag on an arc emits
//! [`ValueEvent::ModDepth`], a right-click [`ValueEvent::ModContext`]. A live
//! (post-modulation) marker repaints alone, read from a [`LiveCell`] written from any thread
//! ([`ValueControl::live_cell`]).

use super::{
    GesturePreset, Identified, Identity, PressIntent, action, build, enabled, mount, num_payload,
    route,
};
use crate::gesture::{GestureExt, GestureStep, Gestures, Modifiers};
use crate::input::{Input, InputEvent, InputState};
use crate::mapping::{ValueMap, ValueMapping};
use crate::menu::{ContextMenuExt as _, ContextMenuHandle, PopupMenu, PopupMenuItem};
use crate::style::{hsla, surfaces};
use guiraffe_core::ModifiersExt as _;
use guiraffe_core::PaintContext;
use guiraffe_core::live::LiveCell;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::protocol::{
    Action, ActionBus, ActionContext, ActionError, Capabilities, ControlSnapshot, Drive, Observe,
    Outcome, Source, names,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::TestSupportExt as _;
use guiraffe_gpui::prelude::FluentBuilder;
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, Role, ScrollDelta,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity,
    Window, div, px,
};
use guiraffe_layout::{PaintView, Painter, paint_view};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

mod dial;
mod style;
mod track;

pub use dial::{
    DialGeometry, ModArc, OUTER_SLACK, drag_travel, knob_angle, knob_dial, mod_arc_at,
    mod_depth_delta, travel_at, value_span,
};
pub use style::{
    LiveRing, ValueAppearance, ValueArc, ValueCaption, ValueDrag, ValueLook, ValueStyle, ValueThumb,
};
pub use track::TrackGeometry;

use dial::{TRAVEL_PER_PX, with_detent};

/// Emitted when a value control commits a value, or a modulation arc is dragged or
/// right-clicked.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ValueEvent {
    Changed(f64, Source),
    /// Alt- or Ctrl-drag on arc `arc`: change its depth by `delta_normal` travel since the
    /// previous `ModDepth` (Shift for fine). The value drag does not start.
    ModDepth {
        arc: usize,
        delta_normal: f64,
        source: Source,
    },
    /// The arc drag ended (one undo step for the host).
    ModDepthEnd {
        arc: usize,
        source: Source,
    },
    /// Right-click on arc `arc` (to remove the route, say), at a window position.
    ModContext {
        arc: usize,
        position: Point<Pixels>,
        source: Source,
    },
    /// The pointer entered (`true`) or left (`false`) the control, every look alike. It
    /// rides alongside the built-in tooltip and never touches the press, capture or drag;
    /// a host shows its own hint from it without wrapping the control. Keyboard input
    /// leaves it hovered; a drag that carries the pointer off the control reports the
    /// leave when the pointer leaves.
    Hover(bool),
}

/// Typed actions of a value control.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ValueAction {
    Set(f64),
    Increment,
    Decrement,
}

/// The axis a drag reads the pointer along, growing with the value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Axis {
    /// Up (a knob, a fader).
    Up,
    /// Right (a slider).
    Right,
    /// Up and right both (a field).
    UpRight,
}

impl Axis {
    fn along(self, p: Point<Pixels>) -> f64 {
        let (x, y) = (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)));
        match self {
            Self::Up => -y,
            Self::Right => x,
            Self::UpRight => x - y,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    rel: super::RelativeDrag,
    axis: Axis,
    per_px: f64,
    /// An Alt/Option press under [`GesturePreset::Unified`]: where it went down and the
    /// farthest the pointer has gone since. Released within [`super::CLICK_SLOP`], it resets.
    click_reset: Option<(Point<Pixels>, f32)>,
    /// Under [`GesturePreset::Unified`], an absolute press's jump waits here (the press
    /// point) until the pointer passes [`super::CLICK_SLOP`]: a plain click never moves the
    /// value or commits.
    armed: Option<Point<Pixels>>,
}

/// A host's own items for a value control's right-click menu, appended after Reset and
/// Type value ([`ValueBuilder::menu_items`], [`XyPadBuilder::menu_items`](super::XyPadBuilder::menu_items)).
pub type ValueMenuItems = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// What a gesture-menu item does.
type MenuAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// The right-click menu of a [`GesturePreset::Unified`] control: Reset, Type value, then the
/// host's items. Disabled controls show the items disabled.
pub(super) fn gesture_menu(
    menu: PopupMenu,
    disabled: bool,
    reset: MenuAction,
    type_value: MenuAction,
    extra: Option<&ValueMenuItems>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = menu
        .item(
            PopupMenuItem::new("Reset")
                .disabled(disabled)
                .on_click(move |_, window, cx| reset(window, cx)),
        )
        .item(
            PopupMenuItem::new("Type value")
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    // After the menu has closed and handed focus back, so entry keeps it.
                    let type_value = type_value.clone();
                    window.defer(cx, move |window, cx| type_value(window, cx));
                }),
        );
    match extra {
        Some(extra) => extra(menu, window, cx),
        None => menu,
    }
}

#[derive(Clone, Copy)]
struct ModDrag {
    arc: usize,
    y: f32,
}

/// Builder for [`ValueControl`].
pub struct ValueBuilder {
    map: Rc<dyn ValueMapping>,
    value: Option<f64>,
    reset: Option<f64>,
    label: SharedString,
    disabled: bool,
    tab_stop: bool,
    path: Option<SharedString>,
    name: Option<SharedString>,
    style: ValueStyle,
    modulation: Option<(f64, f64)>,
    arcs: Vec<ModArc>,
    ink: Option<Hsla>,
    preset: GesturePreset,
    menu: Option<ValueMenuItems>,
}

impl Default for ValueBuilder {
    fn default() -> Self {
        Self {
            map: Rc::new(ValueMap::default()),
            value: None,
            reset: None,
            label: SharedString::default(),
            disabled: false,
            tab_stop: false,
            path: None,
            name: None,
            style: ValueStyle::KNOB,
            modulation: None,
            arcs: Vec::new(),
            ink: None,
            preset: GesturePreset::Classic,
            menu: None,
        }
    }
}

impl ValueBuilder {
    /// The look and drag ([`ValueStyle::KNOB`] by default).
    pub fn style(mut self, style: ValueStyle) -> Self {
        self.style = style;
        self
    }
    /// The value mapping: range, curve, step, default, units.
    pub fn mapping(mut self, map: impl ValueMapping) -> Self {
        self.map = Rc::new(map);
        self
    }
    /// A linear `min..=max` mapping; [`Self::mapping`] gives steps, curves and units.
    pub fn range(self, min: f64, max: f64) -> Self {
        self.mapping(ValueMap::new(min, max))
    }
    pub fn value(mut self, value: f64) -> Self {
        self.value = Some(value);
        self
    }
    /// The value a reset restores (Control-click; Classic double-click; Unified
    /// Alt/Option-click and the menu's Reset). Without it, the mapping's default.
    pub fn reset_value(mut self, value: f64) -> Self {
        self.reset = Some(value);
        self
    }
    /// Accessible name, read with the formatted value (`Cutoff: 1.25 kHz`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Include the enabled control in the window's Tab order. Defaults to false.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }
    /// Register on the window's action bus under this inspect path.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }
    /// Element id. Without it, the path (if any) names the element; with both, this wins.
    pub fn element_id(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// A modulation range, in value units.
    pub fn modulation(mut self, range: Option<(f64, f64)>) -> Self {
        self.modulation = range;
        self
    }
    /// Per-route modulation arcs (see [`ModArc`]).
    pub fn modulation_arcs(mut self, arcs: Vec<ModArc>) -> Self {
        self.arcs = arcs;
        self
    }
    /// A theme-resolved colour for the value arc or fill (the theme accent when `None`).
    pub fn value_ink(mut self, ink: Option<Hsla>) -> Self {
        self.ink = ink;
        self
    }
    /// The gesture set ([`GesturePreset::Classic`] by default; see the [module docs](self)).
    pub fn gesture_preset(mut self, preset: GesturePreset) -> Self {
        self.preset = preset;
        self
    }
    /// Append the host's items to the [`GesturePreset::Unified`] right-click menu.
    pub fn menu_items(
        mut self,
        items: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.menu = Some(Rc::new(items));
        self
    }
    /// Build the control, registering its path (if any) in `window`.
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<ValueControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<ValueControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<ValueControl> {
        build(
            self.style.bus_kind(),
            Capabilities::SET_VALUE | Capabilities::INCREMENT | Capabilities::DECREMENT,
            self.path.clone(),
            self.name.clone(),
            window,
            cx,
            |identity, window, cx| {
                // A field's entry state needs a window; built without one, it is made when
                // typed entry first opens.
                let (entry, subscription) = match window {
                    Some(window) if self.style.look == ValueLook::Field => {
                        let (e, s) = new_entry(&identity.window, window, cx);
                        (Some(e), Some(s))
                    }
                    _ => (None, None),
                };
                let map = self.map;
                let value = map.constrain(self.value.unwrap_or_else(|| map.default_value()));
                let reset = map.constrain(self.reset.unwrap_or_else(|| map.default_value()));
                let (weak, hover) = (cx.weak_entity(), cx.weak_entity());
                // Hover rides the gesture layer's move listener: no extra listener per frame.
                let gestures = Gestures::new(0.)
                    .only(MouseButton::Left)
                    .on_step(move |step, window, cx| value_step(&weak, step, window, cx))
                    .on_hover(move |over, _, cx| {
                        if let Some(entity) = hover.upgrade() {
                            entity.update(cx, |c, cx| c.set_pointer_over(over, cx));
                        }
                    });
                ValueControl {
                    identity,
                    gestures,
                    map,
                    value,
                    reset,
                    label: self.label,
                    disabled: self.disabled,
                    preview: None,
                    drag: None,
                    focus: cx.focus_handle().tab_stop(self.tab_stop && !self.disabled),
                    tab_stop: self.tab_stop,
                    style: self.style,
                    modulation: self.modulation,
                    arcs: (!self.arcs.is_empty()).then(|| Rc::from(self.arcs)),
                    ink: self.ink,
                    hovered: None,
                    pointer_over: false,
                    mod_drag: None,
                    live: None,
                    bounds: Rc::new(Cell::new(None)),
                    entry,
                    editing: false,
                    error: None,
                    _subscription: subscription,
                    preset: self.preset,
                    menu: self.menu,
                    menu_handle: OnceCell::new(),
                }
            },
        )
    }
}

/// A parameter control over a [`ValueMapping`], styled by a [`ValueStyle`]: a knob, a
/// slider, a fader or a number field. See the [module docs](self).
pub struct ValueControl {
    identity: Identity,
    /// Press, capture, release and Escape (press-to-drag: threshold 0).
    gestures: Gestures<()>,
    map: Rc<dyn ValueMapping>,
    value: f64,
    reset: f64,
    label: SharedString,
    disabled: bool,
    /// The value shown while a drag is under way, committed on release.
    preview: Option<f64>,
    drag: Option<Drag>,
    focus: FocusHandle,
    tab_stop: bool,
    style: ValueStyle,
    modulation: Option<(f64, f64)>,
    arcs: Option<Rc<[ModArc]>>,
    ink: Option<Hsla>,
    hovered: Option<usize>,
    /// Whether the pointer is over the control ([`ValueEvent::Hover`]).
    pointer_over: bool,
    mod_drag: Option<ModDrag>,
    live: Option<LiveMarker>,
    /// Where the dial or track last painted, for an absolute press.
    bounds: BoundsCell,
    /// A field's typed entry; `None` until it first opens in a control built without a
    /// window.
    entry: Option<Entity<InputState>>,
    editing: bool,
    error: Option<SharedString>,
    _subscription: Option<Subscription>,
    menu_handle: OnceCell<ContextMenuHandle>,
    preset: GesturePreset,
    menu: Option<ValueMenuItems>,
}

/// A control's live-value marker: the cell the engine writes and the render-only view that
/// paints it.
struct LiveMarker {
    cell: LiveCell<Option<f64>>,
    view: Entity<PaintView<MarkerPainter>>,
}

/// Paints the live marker: one dot on the dial's value arc or the slider's track, at the
/// cell's value through the control's mapping.
struct MarkerPainter {
    cell: LiveCell<Option<f64>>,
    map: Rc<dyn ValueMapping>,
    /// The control's style: look, axis, diameter and the dot's [`ValueAppearance`].
    style: ValueStyle,
}

impl Painter for MarkerPainter {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        let bounds = p.bounds();
        let Some(t) = live_travel(&*self.map, self.cell.get()) else {
            return;
        };
        let s = surfaces(p.app());
        let (dot, halo) = (hsla(s.text), hsla(s.body));
        let a = self.style.appearance;
        let (at, r) = match self.style.look {
            ValueLook::Knob => {
                let g = DialGeometry::new(self.style.diameter()).with_mod_width(a.mod_width);
                dial::live_dot(bounds, g, a.live_ring, a.live_radius, t)
            }
            _ => {
                let vertical = self.style.is_vertical();
                let length = f32::from(if vertical {
                    bounds.size.height
                } else {
                    bounds.size.width
                });
                (
                    TrackGeometry::new(length, vertical).point_at(bounds, t),
                    style::px_in(a.live_radius, 0.5, track::BREADTH / 2.0)
                        .unwrap_or(track::TRACK / 2.0),
                )
            }
        };
        track::paint_dot(at, r, dot, halo, p);
    }
}

/// The marker's travel for a live value in parameter units: hidden for `None` or a
/// non-finite value. Pure.
fn live_travel(map: &dyn ValueMapping, value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite()).map(|v| map.to_normal(v))
}

impl Identified for ValueControl {
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

impl ValueControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> ValueBuilder {
        ValueBuilder::default()
    }
    /// The committed value.
    pub fn value(&self) -> f64 {
        self.value
    }
    /// The drag preview, while a drag differs from the committed value.
    pub fn preview(&self) -> Option<f64> {
        self.preview
    }
    /// The value shown now: the drag preview, else the committed value.
    pub fn shown(&self) -> f64 {
        self.preview.unwrap_or(self.value)
    }
    /// The shown value as the mapping formats it (`1.25 kHz`).
    pub fn formatted(&self) -> String {
        self.map.format(self.shown())
    }
    pub fn mapping(&self) -> &dyn ValueMapping {
        &*self.map
    }
    pub fn style(&self) -> &ValueStyle {
        &self.style
    }
    /// Host write: the look and drag. Needs no window; a field built without one makes
    /// its entry state when typed entry first opens.
    pub fn set_style(&mut self, style: ValueStyle, cx: &mut Context<Self>) {
        if style != self.style {
            self.style = style;
            if style.look != ValueLook::Field {
                self.editing = false;
            }
            // The marker's geometry follows the look.
            if let Some(live) = &self.live {
                live.view
                    .update(cx, |v, cx| v.update(|m| m.style = style, cx));
            }
            cx.notify();
        }
    }
    /// Where the dial or track last painted, in window coordinates (`None` for a field, or
    /// before the first frame).
    pub fn painted_bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }
    /// The value Control-click and double-click restore.
    pub fn reset_value(&self) -> f64 {
        self.reset
    }
    pub fn control_id(&self) -> Option<guiraffe_core::protocol::ControlId> {
        self.identity.id
    }
    pub fn element_id(&self) -> ElementId {
        self.identity.element()
    }
    /// Host write: the value, without an event. Needs no window.
    pub fn set_value(&mut self, value: f64, cx: &mut Context<Self>) {
        let value = self.map.constrain(value);
        if value != self.value {
            self.value = value;
            cx.notify();
        }
    }
    /// Whether a drag is under way (a compact knob shows its value then).
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// Host write: the modulation range, in value units.
    pub fn set_modulation(&mut self, range: Option<(f64, f64)>, cx: &mut Context<Self>) {
        if range != self.modulation {
            self.modulation = range;
            cx.notify();
        }
    }
    /// Host write: the per-route modulation arcs. Needs no window.
    pub fn set_modulation_arcs(&mut self, arcs: Vec<ModArc>, cx: &mut Context<Self>) {
        if self.arcs.as_deref().unwrap_or(&[]) == arcs.as_slice() {
            return;
        }
        let len = arcs.len();
        self.arcs = (!arcs.is_empty()).then(|| Rc::from(arcs));
        self.hovered = self.hovered.filter(|&i| i < len);
        if self.mod_drag.is_some_and(|d| d.arc >= len) {
            self.mod_drag = None;
        }
        cx.notify();
    }
    /// The modulation arcs shown now.
    pub fn modulation_arcs(&self) -> &[ModArc] {
        self.arcs.as_deref().unwrap_or(&[])
    }
    /// Whether the pointer is over the control (the latest [`ValueEvent::Hover`]).
    pub fn hovered(&self) -> bool {
        self.pointer_over
    }
    fn set_pointer_over(&mut self, over: bool, cx: &mut Context<Self>) {
        if over != self.pointer_over {
            self.pointer_over = over;
            cx.emit(ValueEvent::Hover(over));
            // Only an interactive value arc paints differently.
            if self.style.appearance.value_arc == ValueArc::Interactive {
                cx.notify();
            }
        }
    }
    /// Whether the value arc (a slider's fill) paints now, under
    /// [`ValueAppearance::value_arc`]: always, or with an interactive policy while hovered,
    /// dragging, in typed entry or an arc depth drag, or while modulation shows.
    pub fn value_arc_shown(&self) -> bool {
        let show_mod = self.style.show_mod_arcs;
        self.style.appearance.shows_value(
            self.pointer_over,
            self.drag.is_some() || self.editing || self.mod_drag.is_some(),
            show_mod && (self.modulation.is_some() || self.arcs.is_some()),
        )
    }
    /// The arc under the pointer, if any.
    pub fn hovered_arc(&self) -> Option<usize> {
        self.hovered
    }
    /// Host write: the value arc's or fill's colour (`None`: the theme accent). Needs no
    /// window.
    pub fn set_value_ink(&mut self, ink: Option<Hsla>, cx: &mut Context<Self>) {
        if ink != self.ink {
            self.ink = ink;
            cx.notify();
        }
    }
    /// The live (post-modulation) value's cell, in parameter units (`None` hides the
    /// marker), made on first use. Write it from any thread, the audio callback included;
    /// the marker repaints alone, once per frame in which it changed (no control or parent
    /// render). Needs no window. A field has no marker.
    pub fn live_cell(&mut self, cx: &mut Context<Self>) -> LiveCell<Option<f64>> {
        if let Some(live) = &self.live {
            return live.cell.clone();
        }
        let cell = LiveCell::new(None, cx);
        let style = self.style;
        let view = PaintView::new(
            MarkerPainter {
                cell: cell.clone(),
                map: self.map.clone(),
                style,
            },
            cx,
        );
        cell.watch(view.entity_id(), cx);
        self.live = Some(LiveMarker {
            cell: cell.clone(),
            view,
        });
        cx.notify();
        cell
    }
    /// The marker's travel now (`None`: hidden).
    pub fn live_travel(&self) -> Option<f64> {
        let live = self.live.as_ref()?;
        live_travel(&*self.map, live.cell.get())
    }
    /// Host write: the live (post-modulation) value in parameter units, `None` to hide the
    /// marker. The same as writing [`ValueControl::live_cell`]. Needs no window.
    pub fn set_live(&mut self, value: Option<f64>, cx: &mut Context<Self>) {
        if self.live.is_none() && value.is_none() {
            return;
        }
        self.live_cell(cx).set(value);
    }
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            if self.tab_stop {
                self.focus = self.focus.clone().tab_stop(!disabled);
            }
            cx.notify();
        }
    }
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        let label = label.into();
        if label != self.label {
            self.label = label;
            cx.notify();
        }
    }
    /// Whether typed entry is open (a field).
    pub fn editing(&self) -> bool {
        self.editing
    }
    /// The last typed entry's parse error, until the next commit.
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }
    /// A field's text entry state (tests and focus); `None` for other looks, and before
    /// typed entry first opens in a field built without a window.
    pub fn entry(&self) -> Option<&Entity<InputState>> {
        self.entry.as_ref()
    }
    /// The gesture set.
    pub fn gesture_preset(&self) -> GesturePreset {
        self.preset
    }
    /// Switch the gesture set (takes effect at the next press).
    pub fn set_gesture_preset(&mut self, preset: GesturePreset, cx: &mut Context<Self>) {
        if preset != self.preset {
            self.preset = preset;
            if self.editing && !self.takes_entry() {
                self.editing = false;
            }
            cx.notify();
        }
    }
    /// Open the mounted [`GesturePreset::Unified`] control's context menu at the
    /// control, as with Shift+F10 or the Menu key. Dismissal restores focus to
    /// this control. Returns false if unavailable, already open or editing.
    pub fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.disabled || self.editing || !self.preset.has_menu() {
            return false;
        }
        self.menu_handle
            .get()
            .is_some_and(|handle| handle.open(&self.focus, window, cx))
    }

    /// Whether this control takes typed entry: a field always, every look under
    /// [`GesturePreset::Unified`].
    pub fn takes_entry(&self) -> bool {
        self.style.look == ValueLook::Field || self.preset.types_everywhere()
    }
    /// Open typed entry showing the formatted value: a field, or any look under
    /// [`GesturePreset::Unified`]. Enter or blur commits through the mapping's parser
    /// (one commit), Escape cancels ([`Self::cancel_entry`]).
    pub fn begin_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled || !self.takes_entry() {
            return;
        }
        let text = self.map.format(self.value);
        let entry = match &self.entry {
            Some(entry) => entry.clone(),
            None => {
                let (entry, subscription) = new_entry(&self.identity.window, window, cx);
                self.entry = Some(entry.clone());
                self._subscription = Some(subscription);
                entry
            }
        };
        entry.update(cx, |entry, cx| {
            entry.set_value(text, window, cx);
            entry.focus(window, cx);
        });
        self.editing = true;
        self.error = None;
        self.drag = None;
        self.preview = None;
        cx.notify();
    }
    /// Close typed entry without committing; the value stays as it was.
    pub fn cancel_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing {
            self.editing = false;
            self.error = None;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }
    /// Restore the reset value ([`ValueBuilder::reset_value`]) as one committed edit, the
    /// way Control-click and the menu's Reset do. A disabled control ignores it.
    pub fn reset_to_default(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        reset_now(&this.downgrade(), window, cx);
    }

    fn detent(&self) -> Option<f64> {
        self.map
            .bipolar()
            .then(|| self.map.to_normal(centre(&*self.map)))
    }

    /// `Cutoff: 1.25 kHz`.
    fn label_with(&self, value: &str) -> String {
        if self.label.is_empty() {
            value.to_owned()
        } else {
            format!("{}: {value}", self.label)
        }
    }

    /// Start a value drag at a primary press (not a reset): the axis and rate of the look,
    /// and for an absolute drag the jump to the pointer.
    fn start_drag(&mut self, position: Point<Pixels>, fine: bool, click_reset: bool) {
        let travel = self.map.to_normal(self.value);
        let vertical = self.style.is_vertical();
        let bounds = self.bounds.get();
        let (axis, per_px, jump) = match self.style.look {
            ValueLook::Knob => {
                let jump = bounds.and_then(|b| {
                    let c = b.center();
                    travel_at(f32::from(position.x - c.x), f32::from(position.y - c.y))
                });
                (Axis::Up, TRAVEL_PER_PX, jump)
            }
            ValueLook::Field => (Axis::UpRight, TRAVEL_PER_PX, None),
            ValueLook::Slider => {
                let axis = if vertical { Axis::Up } else { Axis::Right };
                match bounds {
                    Some(b) => {
                        let length = f32::from(if vertical {
                            b.size.height
                        } else {
                            b.size.width
                        });
                        let g = TrackGeometry::new(length, vertical);
                        let jump = g.travel_at(g.local(b, position).0);
                        (axis, g.per_px(), Some(jump))
                    }
                    None => (axis, TRAVEL_PER_PX, None),
                }
            }
        };
        let absolute = self.style.drag == ValueDrag::Absolute && !fine;
        let start = match jump {
            Some(jump) if absolute => {
                let value = self.map.value_at(jump);
                if self.preset == GesturePreset::Classic {
                    self.preview = (value != self.value).then_some(value);
                }
                self.map.to_normal(value)
            }
            _ => travel,
        };
        self.drag = Some(Drag {
            rel: super::RelativeDrag::new(axis.along(position), start, fine),
            axis,
            per_px,
            click_reset: click_reset.then_some((position, 0.0)),
            armed: (absolute && jump.is_some() && self.preset == GesturePreset::Unified)
                .then_some(position),
        });
    }

    /// Follow a drag; true when the preview changed.
    fn drag_to(&mut self, position: Point<Pixels>, fine: bool) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if let Some((at, farthest)) = drag.click_reset {
            let d = position - at;
            let dist = f32::from(d.x).hypot(f32::from(d.y));
            drag.click_reset = Some((at, farthest.max(dist)));
        }
        if let Some(at) = drag.armed {
            let d = position - at;
            if f32::from(d.x).hypot(f32::from(d.y)) <= super::CLICK_SLOP {
                return false;
            }
            drag.armed = None;
        }
        let raw = drag
            .rel
            .travel_at(drag.axis.along(position), fine, drag.per_px);
        self.drag = Some(drag);
        let travel = with_detent(raw, fine, self.detent());
        let value = self.map.value_at(travel);
        let preview = (value != self.value).then_some(value);
        if preview != self.preview {
            self.preview = preview;
            return true;
        }
        false
    }
}

/// The bipolar centre of a mapping: 0 when the range spans it, else the middle of travel.
fn centre(map: &dyn ValueMapping) -> f64 {
    if map.min() < 0.0 && map.max() > 0.0 {
        0.0
    } else {
        map.value_at(0.5)
    }
}

impl Focusable for ValueControl {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<ValueEvent> for ValueControl {}

impl Observe for ValueControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::Num(self.value)),
            label: Some(self.label_with(&self.map.format(self.shown())).into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for ValueControl {
    type Action = ValueAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<ValueAction, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => num_payload(action).map(ValueAction::Set),
            names::INCREMENT => Ok(ValueAction::Increment),
            names::DECREMENT => Ok(ValueAction::Decrement),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: ValueAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<Outcome, ActionError> {
        let source = cx.source();
        enabled(self.disabled)?;
        let next = match action {
            ValueAction::Set(value) => self.map.constrain(value),
            ValueAction::Increment => self.map.step_from(self.value, true, false),
            ValueAction::Decrement => self.map.step_from(self.value, false, false),
        };
        let had_preview = self.preview.take().is_some();
        if next != self.value {
            self.value = next;
            cx.emit(ValueEvent::Changed(next, source));
            cx.notify();
        } else if had_preview {
            cx.notify();
        }
        Ok(Outcome(Value::Num(self.value)))
    }
}

/// Route a committed edit as a bus client would send it: a drag commit as a one-action
/// `dispatch_batch` (one undo step), anything else as a plain dispatch.
fn commit(
    this: &WeakEntity<ValueControl>,
    value: f64,
    source: Source,
    batch: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let action = action(names::SET_VALUE, Value::Num(value));
    let Some(entity) = this.upgrade() else { return };
    match entity.read(cx).identity().id {
        Some(id) if batch => {
            let _ =
                ActionBus::dispatch_batch_in(id, std::slice::from_ref(&action), source, window, cx);
        }
        _ => {
            let _ = route(this, action, source, window, cx);
        }
    }
}

fn send(
    this: &WeakEntity<ValueControl>,
    name: &'static str,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = route(this, action(name, Value::Null), source, window, cx);
}

// --- Modulation arcs ------------------------------------------------------------------

/// Modulation arcs and their pointer handling, painted with a dial or a track.
pub(super) struct Rings {
    arcs: Rc<[ModArc]>,
    hovered: Option<usize>,
    control: WeakEntity<ValueControl>,
}

/// How a look hit-tests its arcs.
#[derive(Clone, Copy)]
pub(super) enum RingHit {
    Dial(DialGeometry),
    Track(TrackGeometry),
}

impl RingHit {
    fn at(&self, bounds: Bounds<Pixels>, arcs: &[ModArc], p: Point<Pixels>) -> Option<usize> {
        match self {
            Self::Dial(g) => {
                let c = bounds.center();
                mod_arc_at(*g, arcs, f32::from(p.x - c.x), f32::from(p.y - c.y))
            }
            Self::Track(g) => {
                let (along, across) = g.local(bounds, p);
                g.mod_arc_at(arcs, along, across)
            }
        }
    }
}

/// Listen for arc presses, drags and hovers. The listeners hit-test the arcs' own
/// geometry, since outer rings paint past the dial's box.
fn ring_listeners(bounds: Bounds<Pixels>, hit: RingHit, rings: &Rings, window: &mut Window) {
    let (arcs, control) = (rings.arcs.clone(), rings.control.clone());
    window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let Some(i) = hit.at(bounds, &arcs, e.position) else {
            return;
        };
        let Some(entity) = control.upgrade() else {
            return;
        };
        let handled = entity.update(cx, |k, cx| {
            if k.disabled {
                return false;
            }
            match e.button {
                MouseButton::Right => {
                    cx.emit(ValueEvent::ModContext {
                        arc: i,
                        position: e.position,
                        source: Source::Pointer,
                    });
                    true
                }
                MouseButton::Left if e.modifiers.alt || e.modifiers.control => {
                    k.mod_drag = Some(ModDrag {
                        arc: i,
                        y: f32::from(e.position.y),
                    });
                    cx.notify();
                    true
                }
                _ => false,
            }
        });
        if handled {
            window.prevent_default();
            cx.stop_propagation();
        }
    });
    let (arcs, control) = (rings.arcs.clone(), rings.control.clone());
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let Some(entity) = control.upgrade() else {
            return;
        };
        entity.update(cx, |k, cx| {
            if let Some(drag) = k.mod_drag {
                let y = f32::from(e.position.y);
                let delta = mod_depth_delta(f64::from(drag.y - y), e.modifiers.shift);
                if delta != 0.0 {
                    k.mod_drag = Some(ModDrag { y, ..drag });
                    cx.emit(ValueEvent::ModDepth {
                        arc: drag.arc,
                        delta_normal: delta,
                        source: Source::Pointer,
                    });
                }
                return;
            }
            let hovered = hit.at(bounds, &arcs, e.position);
            if hovered != k.hovered {
                k.hovered = hovered;
                cx.notify();
            }
        });
    });
    let control = rings.control.clone();
    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
            return;
        }
        let Some(entity) = control.upgrade() else {
            return;
        };
        entity.update(cx, |k, cx| {
            if let Some(drag) = k.mod_drag.take() {
                cx.emit(ValueEvent::ModDepthEnd {
                    arc: drag.arc,
                    source: Source::Pointer,
                });
                cx.notify();
            }
        });
    });
}

// --- Rendering ------------------------------------------------------------------------

/// A small floating label above the control (the hovered arc's tooltip, a compact knob's
/// value while dragging).
fn floating(id: &'static str, text: SharedString, cx: &App) -> impl IntoElement + use<> {
    let s = surfaces(cx);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .absolute()
        .bottom_full()
        .mb_1()
        .px_1()
        .rounded_sm()
        .bg(hsla(s.surface))
        .border_1()
        .border_color(hsla(s.border))
        .whitespace_nowrap()
        .test_support()
        .child(text)
}

/// The visible label of a knob or slider ([`ValueCaption`]). Presentation only: the
/// accessible name is the root's label either way.
fn caption(label: &SharedString, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_color(hsla(surfaces(cx).dimmed))
        .whitespace_nowrap()
        .child(label.clone())
}

impl Render for ValueControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        let s = surfaces(cx);
        let map = self.map.clone();
        let shown = self.shown();
        // Formatted once: the visible value, the accessible value and its label share it.
        let text = SharedString::from(map.format(shown));
        let label: SharedString = if self.label.is_empty() {
            text.clone()
        } else {
            self.label_with(&text).into()
        };
        let this = cx.weak_entity();
        let look = self.style.look;
        let field = look == ValueLook::Field;
        let root = div()
            .id(self.identity.element())
            .track_focus(&self.focus)
            .role(if field {
                Role::SpinButton
            } else {
                Role::Slider
            })
            .aria_label(label)
            .aria_value(text.clone())
            .aria_numeric_value(shown)
            .aria_min_numeric_value(map.min())
            .aria_max_numeric_value(map.max());
        if field {
            return self.render_field(root, text, cx);
        }
        let editing = self.entry.clone().filter(|_| self.editing);
        let dragging = self.drag.is_some();
        let compact = self.style.compact;
        let vertical = self.style.is_vertical();
        let travel = map.to_normal(shown);
        let detent = self.detent();
        let show_mod = self.style.show_mod_arcs;
        let modulation = self
            .modulation
            .filter(|_| show_mod)
            .map(|(lo, hi)| (map.to_normal(lo), map.to_normal(hi)));
        let rings = self.arcs.clone().filter(|_| show_mod).map(|arcs| Rings {
            arcs,
            hovered: self.hovered,
            control: this.clone(),
        });
        let live = self.live.as_ref().map(|l| l.view.clone());
        let marker_diameter = self.style.diameter();
        let appearance = self.style.appearance;
        let show_value = self.value_arc_shown();
        let arc_tip = self
            .hovered
            .and_then(|i| self.arcs.as_ref()?.get(i)?.tooltip.clone());
        let bounds = self.bounds.clone();
        let (wheel, keys) = (this.clone(), this.clone());
        let preset = self.preset;
        let body = div().relative();
        let body = match look {
            ValueLook::Knob => body.child(dial::dial(
                travel,
                detent,
                modulation,
                DialGeometry::new(self.style.diameter()).with_mod_width(appearance.mod_width),
                show_value,
                self.ink,
                rings,
                Some(bounds),
                cx,
            )),
            _ => {
                let body = match (vertical, self.style.length) {
                    (false, None) => body.w_full().h(px(track::BREADTH)),
                    (false, Some(l)) => body.w(px(l)).h(px(track::BREADTH)),
                    (true, None) => body.h_full().w(px(track::BREADTH)),
                    (true, Some(l)) => body.h(px(l)).w(px(track::BREADTH)),
                };
                body.child(track::track(
                    travel,
                    detent,
                    modulation,
                    vertical,
                    track::TrackLook {
                        show_value,
                        rail: appearance.track,
                        lane: appearance.mod_width,
                        thumb: appearance.thumb,
                        thumb_radius: appearance.thumb_radius,
                    },
                    self.ink,
                    self.disabled,
                    rings,
                    bounds,
                    cx,
                ))
            }
        };
        let body = body
            .when_some(live, |el, live| {
                let marker = paint_view(&live);
                let marker = match look {
                    ValueLook::Knob => marker.size(px(marker_diameter)),
                    _ => marker.size_full(),
                };
                el.child(div().absolute().top_0().left_0().size_full().child(marker))
            })
            .when_some(arc_tip, |el, tip| {
                el.child(floating("knob-arc-tip", tip, cx))
            });
        let slider = look == ValueLook::Slider;
        let el = root
            .flex()
            .when(!slider || vertical, |el| el.flex_col())
            .items_center()
            .when(slider && !vertical, |el| el.w_full())
            .when(slider && vertical && self.style.length.is_none(), |el| {
                el.h_full()
            })
            .gap_1()
            .text_xs()
            .text_color(hsla(s.text))
            .map(|el| {
                if slider && !vertical {
                    el.cursor_ew_resize()
                } else {
                    el.cursor_ns_resize()
                }
            })
            .when(editing.is_none(), |el| {
                el.on_scroll(move |e: &ScrollEvent, window, cx| {
                    value_wheel(&wheel, preset, e, window, cx);
                })
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "enter" && preset.types_everywhere() {
                        if let Some(entity) = keys.upgrade() {
                            entity.update(cx, |c, cx| c.begin_entry(window, cx));
                        }
                        cx.stop_propagation();
                        return;
                    }
                    value_key(&keys, e, window, cx);
                })
            })
            .when(compact && appearance.readout && editing.is_none(), |el| {
                let tip = text.clone();
                el.tooltip(move |window, cx| {
                    crate::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
            })
            .when(appearance.caption == ValueCaption::Above, |el| {
                el.child(caption(&self.label, cx))
            })
            .child(body)
            .when(appearance.caption == ValueCaption::Below, |el| {
                el.child(caption(&self.label, cx))
            });
        if let Some(entry) = editing {
            return el.child(entry_box(&entry, &this, false)).into_any_element();
        }
        let el =
            el.gestures(&self.gestures)
                .map(|el| match (appearance.readout, compact, dragging) {
                    // No built-in value text at all: the host shows its own.
                    (false, _, _) => el,
                    // Compact: the value floats above while dragging, without layout.
                    (true, true, true) => {
                        el.relative().child(floating("knob-drag-readout", text, cx))
                    }
                    (true, true, false) => el,
                    (true, false, _) => el.child(text),
                });
        self.with_menu(el, this)
    }
}

/// Typed entry with Escape as Cancel. `fill`: the input fills its box (a field).
fn entry_box(
    entry: &Entity<InputState>,
    this: &WeakEntity<ValueControl>,
    fill: bool,
) -> guiraffe_gpui::Div {
    let this = this.clone();
    div()
        .when(fill, |el| el.flex_1())
        .when(!fill, |el| el.w(px(72.)))
        .capture_key_down(move |e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape"
                && let Some(entity) = this.upgrade()
            {
                entity.update(cx, |c, cx| c.cancel_entry(window, cx));
                cx.stop_propagation();
            }
        })
        .child(Input::new(entry).with_size(guiraffe_core::props::Size::Medium))
}

/// Where a dial or track last painted.
pub(super) type BoundsCell = Rc<Cell<Option<Bounds<Pixels>>>>;

fn record(cell: &BoundsCell, bounds: Bounds<Pixels>) {
    if cell.get() != Some(bounds) {
        cell.set(Some(bounds));
    }
}

impl ValueControl {
    /// Wrap the control in its [`GesturePreset::Unified`] right-click menu.
    /// Under [`GesturePreset::Unified`], observe the control for tests (its id, role and
    /// label) and wrap it in the right-click menu; otherwise return it as it is.
    fn with_menu(
        &self,
        el: guiraffe_gpui::Stateful<guiraffe_gpui::Div>,
        control: WeakEntity<Self>,
    ) -> guiraffe_gpui::AnyElement {
        if !self.preset.has_menu() {
            return el.into_any_element();
        }
        // Observed forwards the element traits the menu needs, so the observation sits on
        // the control itself and the menu adds no second wrapper.
        let el = el.test_support();
        let (disabled, extra) = (self.disabled, self.menu.clone());
        el.context_menu(move |menu, window, cx| {
            let (reset, typed) = (control.clone(), control.clone());
            gesture_menu(
                menu,
                disabled,
                Rc::new(move |window, cx| reset_now(&reset, window, cx)),
                Rc::new(move |window, cx| {
                    if let Some(entity) = typed.upgrade() {
                        entity.update(cx, |c, cx| c.begin_entry(window, cx));
                    }
                }),
                extra.as_ref(),
                window,
                cx,
            )
        })
        .track(self.menu_handle.get_or_init(ContextMenuHandle::default))
        .into_any_element()
    }

    fn render_field(
        &mut self,
        root: guiraffe_gpui::Stateful<guiraffe_gpui::Div>,
        text: SharedString,
        cx: &mut Context<Self>,
    ) -> guiraffe_gpui::AnyElement {
        let s = surfaces(cx);
        let size = self.style.size;
        let border = if self.error.is_some() {
            hsla(
                crate::style::variant(
                    cx,
                    Some(guiraffe_core::ColorName::Red),
                    guiraffe_core::Variant::Filled,
                )
                .background,
            )
        } else {
            hsla(s.border)
        };
        let min_w = self
            .style
            .length
            .filter(|l| l.is_finite())
            .unwrap_or(size.control_height() * 2.);
        let base = root
            .min_w(px(min_w))
            .h(px(size.control_height()))
            .flex()
            .items_center()
            .px(px(size.spacing()))
            .rounded_sm()
            .border_1()
            .border_color(border)
            .text_size(px(size.font_size()))
            .text_color(hsla(s.text));
        if self.editing
            && let Some(entry) = &self.entry
        {
            return base
                .child(entry_box(entry, &cx.weak_entity(), true))
                .test_support()
                .into_any_element();
        }
        let keys = cx.weak_entity();
        let wheel = keys.clone();
        let preset = self.preset;
        let modulation = self
            .modulation
            .filter(|_| self.style.show_mod_arcs)
            .map(|(lo, hi)| (self.map.to_normal(lo), self.map.to_normal(hi)));
        let primary = guiraffe_core::GuiraffeTheme::global(cx)
            .primary_color()
            .to_hsla()
            .opacity(0.45);
        let base = base
            .relative()
            .cursor_ew_resize()
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "enter" {
                    if let Some(entity) = keys.upgrade() {
                        entity.update(cx, |field, cx| field.begin_entry(window, cx));
                    }
                    cx.stop_propagation();
                    return;
                }
                value_key(&keys, e, window, cx);
            })
            .when(preset.types_everywhere(), |el| {
                el.on_scroll(move |e: &ScrollEvent, window, cx| {
                    value_wheel(&wheel, preset, e, window, cx);
                })
            })
            .gestures(&self.gestures)
            .when_some(modulation, |el, (lo, hi)| {
                // The modulation range as an underline across the field.
                let (lo, hi) = (lo.min(hi) as f32, lo.max(hi) as f32);
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(guiraffe_gpui::relative(lo))
                        .w(guiraffe_gpui::relative((hi - lo).max(0.01)))
                        .h(px(2.))
                        .bg(primary),
                )
            })
            .child(text);
        if self.preset.has_menu() {
            // Observed inside with_menu, before the menu wraps it.
            self.with_menu(base, cx.weak_entity())
        } else {
            base.test_support().into_any_element()
        }
    }
}

// --- Input ----------------------------------------------------------------------------

/// One step of the control's gesture. Positions arrive local to the control; the drag
/// maths reads them in window space, against the dial's or track's painted bounds.
fn value_step(
    this: &WeakEntity<ValueControl>,
    step: GestureStep<()>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    let origin = entity.read(cx).gestures.bounds().origin;
    match step {
        GestureStep::Press(p) => value_down(
            this,
            origin + p.position,
            &p.modifiers,
            p.click_count,
            window,
            cx,
        ),
        GestureStep::Begin(d) | GestureStep::Update(d) => entity.update(cx, |c, cx| {
            if c.drag_to(origin + d.position, super::is_fine(&d.modifiers)) {
                cx.notify();
            }
        }),
        GestureStep::End(_) | GestureStep::Click(_) => {
            let click_reset = entity
                .read(cx)
                .drag
                .and_then(|d| d.click_reset)
                .is_some_and(|(_, farthest)| super::click_resets(farthest));
            if click_reset {
                // An Alt/Option-click: a reset, not the fine drag it might have become.
                reset_now(this, window, cx);
            } else {
                drag_release(this, window, cx);
            }
        }
        GestureStep::Cancel(_) | GestureStep::PressCancel(_) => entity.update(cx, |c, cx| {
            c.drag = None;
            c.preview = None;
            cx.notify();
        }),
        GestureStep::None => {}
    }
}

fn value_down(
    this: &WeakEntity<ValueControl>,
    position: Point<Pixels>,
    modifiers: &Modifiers,
    click_count: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    let (disabled, look, preset) = {
        let c = entity.read(cx);
        (c.disabled, c.style.look, c.preset)
    };
    if disabled {
        return;
    }
    let (fine, click_reset) =
        match super::press_intent(preset, modifiers, click_count, look == ValueLook::Field) {
            PressIntent::TypeValue => {
                window.prevent_default();
                cx.stop_propagation();
                entity.update(cx, |c, cx| c.begin_entry(window, cx));
                return;
            }
            PressIntent::Reset => {
                window.prevent_default();
                cx.stop_propagation();
                reset_now(this, window, cx);
                return;
            }
            PressIntent::Fine { reset_on_click } => (true, reset_on_click),
            PressIntent::Plain => (false, false),
        };
    if look == ValueLook::Slider {
        // The ancestors never see a press on a slider's track as their own drag.
        cx.stop_propagation();
    }
    entity.update(cx, |c, cx| {
        window.focus(&c.focus, cx);
        c.start_drag(position, fine, click_reset);
        cx.notify();
    });
}

/// Restore the reset value as one plain commit, dropping any drag.
fn reset_now(this: &WeakEntity<ValueControl>, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let target = entity.update(cx, |c, cx| {
        if c.disabled {
            return None;
        }
        c.drag = None;
        c.preview = None;
        cx.notify();
        Some(c.reset)
    });
    if let Some(target) = target {
        commit(this, target, Source::Pointer, false, window, cx);
    }
}

/// When a [`ValueControl`] with a wheel gesture may step its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValueWheelPolicy {
    /// Allow a focused control, or a gesture started over this control outside
    /// a scrollable region. Unphased events form a gesture until 180 ms of inactivity.
    #[default]
    Automatic,
    /// Only a focused control may take the wheel.
    Focused,
    /// A hovered control always takes the wheel, even inside a scroll pane.
    Hover,
    /// Leave all wheel events to the host.
    Disabled,
}

impl guiraffe_gpui::Global for ValueWheelPolicy {}

/// Set the app-wide policy for wheel edits. Takes effect on the next wheel event.
pub fn set_value_wheel_policy(policy: ValueWheelPolicy, cx: &mut App) {
    cx.set_global(policy);
}

/// The wheel steps the value: plainly through the bus's increment and decrement, or fine
/// (Shift, under [`GesturePreset::Unified`]) by the mapping's fine step.
fn value_wheel(
    this: &WeakEntity<ValueControl>,
    preset: GesturePreset,
    e: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    let control = entity.read(cx);
    if control.disabled
        || e.source == guiraffe_gpui::ScrollSource::Touch
        || e.touch_phase == guiraffe_gpui::TouchPhase::Cancelled
    {
        return;
    }
    let focused = control.focus.is_focused(window);
    let allowed = match cx
        .try_global::<ValueWheelPolicy>()
        .copied()
        .unwrap_or_default()
    {
        ValueWheelPolicy::Automatic => {
            focused || window.claim_uncontested_scroll(entity.entity_id())
        }
        ValueWheelPolicy::Focused => focused,
        ValueWheelPolicy::Hover => true,
        ValueWheelPolicy::Disabled => false,
    };
    if !allowed {
        return;
    }
    let (dx, dy) = match e.delta {
        ScrollDelta::Lines(d) => (d.x, d.y),
        ScrollDelta::Pixels(d) => (f32::from(d.x) / 20.0, f32::from(d.y) / 20.0),
    };
    let mods = e.modifiers.to_modifiers();
    let lines = super::wheel_lines(preset, &mods, dx, dy);
    if lines.abs() <= f32::EPSILON {
        return;
    }
    cx.stop_propagation();
    let up = lines > 0.0;
    if !super::wheel_fine(preset, &mods) {
        let name = if up {
            names::INCREMENT
        } else {
            names::DECREMENT
        };
        send(this, name, Source::Pointer, window, cx);
        return;
    }
    let target = {
        let c = entity.read(cx);
        c.map.step_from(c.value, up, true)
    };
    commit(this, target, Source::Pointer, false, window, cx);
}

/// End a drag: commit the previewed value as one batch (one undo step).
fn drag_release(this: &WeakEntity<ValueControl>, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let preview = entity.update(cx, |control, cx| {
        control.drag = None;
        cx.notify();
        control.preview
    });
    if let Some(value) = preview {
        commit(this, value, Source::Pointer, true, window, cx);
    }
    // A vetoed commit leaves the committed value shown.
    entity.update(cx, |control, cx| {
        if control.preview.take().is_some() {
            cx.notify();
        }
    });
}

/// Arrow keys step (Shift: fine), Home/End go to the ends.
fn value_key(this: &WeakEntity<ValueControl>, e: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    if crate::text_menu::is_menu_key(e)
        && entity.read(cx).focus.is_focused(window)
        && entity.update(cx, |control, cx| control.open_menu(window, cx))
    {
        cx.stop_propagation();
        return;
    }
    let fine = super::arrow_fine(&e.keystroke.modifiers.to_modifiers());
    let up = match e.keystroke.key.as_str() {
        "up" | "right" => Some(true),
        "down" | "left" => Some(false),
        _ => None,
    };
    let (map, value) = {
        let c = entity.read(cx);
        (c.map.clone(), c.value)
    };
    let target = match (up, e.keystroke.key.as_str()) {
        (Some(up), _) if !fine => {
            let name = if up {
                names::INCREMENT
            } else {
                names::DECREMENT
            };
            send(this, name, Source::Keyboard, window, cx);
            cx.stop_propagation();
            return;
        }
        (Some(up), _) => map.step_from(value, up, true),
        (None, "home") => map.min(),
        (None, "end") => map.max(),
        _ => return,
    };
    commit(this, target, Source::Keyboard, false, window, cx);
    cx.stop_propagation();
}

// --- Typed entry (field) --------------------------------------------------------------

/// The typed-entry state of a field living in `window`: Enter or blur commits.
fn new_entry(
    handle: &super::WindowCell,
    window: &mut Window,
    cx: &mut Context<ValueControl>,
) -> (Entity<InputState>, Subscription) {
    let entry = cx.new(|cx| InputState::new(window, cx));
    let this = cx.weak_entity();
    let handle = handle.clone();
    let subscription = cx.subscribe(
        &entry,
        move |field: &mut ValueControl, _, event: &InputEvent, cx| match event {
            InputEvent::Submitted { .. } | InputEvent::Blur if field.editing => {
                let this = this.clone();
                let handle = handle.clone();
                cx.defer(move |cx| {
                    super::in_window(&handle, cx, |window, cx| {
                        entry_done(&this, true, window, cx)
                    });
                });
            }
            _ => {}
        },
    );
    (entry, subscription)
}

/// Close typed entry: parse and commit (`accept`), or cancel. A parse error keeps entry open.
fn entry_done(this: &WeakEntity<ValueControl>, accept: bool, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let parsed = entity.update(cx, |field, cx| {
        if !field.editing {
            return None;
        }
        if !accept {
            field.editing = false;
            cx.notify();
            return None;
        }
        let Some(text) = field
            .entry
            .as_ref()
            .map(|entry| entry.read(cx).value().clone())
        else {
            field.editing = false;
            cx.notify();
            return None;
        };
        match field.map.parse(&text) {
            Ok(value) => {
                field.editing = false;
                field.error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                field.error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    });
    if let Some(value) = parsed {
        commit(this, value, Source::Keyboard, false, window, cx);
        entity.update(cx, |field, cx| window.focus(&field.focus, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_grow_with_the_value() {
        let p = guiraffe_gpui::point(px(3.), px(5.));
        assert_eq!(Axis::Up.along(p), -5.0);
        assert_eq!(Axis::Right.along(p), 3.0);
        assert_eq!(Axis::UpRight.along(p), -2.0);
    }

    #[test]
    fn the_bipolar_centre_is_zero_when_spanned() {
        assert_eq!(centre(&ValueMap::new(-1.0, 1.0)), 0.0);
        assert_eq!(centre(&ValueMap::new(2.0, 4.0)), 3.0);
    }
}

#[cfg(test)]
mod slider_tests {
    use gpui::{Context, Modifiers, Render, TestAppContext, point};

    use super::{ValueControl, ValueStyle};
    use gpui::{Entity, IntoElement, ParentElement as _, Styled as _, Window, div, px};

    struct Harness {
        state: Entity<ValueControl>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(100.)).h(px(24.)).child(self.state.clone())
        }
    }

    fn harness(
        cx: &mut TestAppContext,
        disabled: bool,
    ) -> (&mut gpui::VisualTestContext, Entity<ValueControl>) {
        cx.update(crate::init);
        let state = cx.update(|cx| {
            ValueControl::new()
                .style(ValueStyle::SLIDER)
                .range(0., 100.)
                .value(0.)
                .disabled(disabled)
                .build_later(cx)
        });
        let result = state.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Harness { state });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, result)
    }

    #[gpui::test]
    fn pointer_updates_the_migrated_state(cx: &mut TestAppContext) {
        let (cx, state) = harness(cx, false);
        cx.simulate_click(point(px(50.), px(12.)), Modifiers::default());
        cx.update(|_, cx| assert!((state.read(cx).value() - 50.).abs() < 1.));
    }

    #[gpui::test]
    fn disabled_slider_is_inert(cx: &mut TestAppContext) {
        let (cx, state) = harness(cx, true);
        cx.simulate_click(point(px(50.), px(12.)), Modifiers::default());
        cx.update(|_, cx| assert_eq!(state.read(cx).value(), 0.));
    }
}
