//! `XyPadControl`: a two-axis parameter control. A puck in a rectangle sets an X and a Y
//! value at once, each over its own [`ValueMapping`] (shared with knobs and sliders).
//!
//! The pad is a protocol control like the rest of this module. Its `set_value` takes a
//! `List` of two `Num`s, `[x, y]`. Each axis is also its own bind target, a small
//! [`XyAxisControl`] at `<path>/x` and `<path>/y` (or paths of your own) taking `set_value`
//! (num), `increment` and `decrement`, so a store or a modulation host can bind one axis the
//! way it binds a knob. A drag previews locally and commits one `set_value` in a
//! `dispatch_batch` on release, so a drag is one undo step. Host setters never emit, and
//! every event carries the input's [`Source`].
//!
//! Gestures follow the pad's [`GesturePreset`] ([`XyPadBuilder::gesture_preset`]): see
//! [`XyPadControl`].

use super::{
    GesturePreset, Identified, Identity, PressIntent, ValueMenuItems, action, build, enabled,
    gesture_menu, mount, route,
};
use crate::gesture::{GestureExt, GestureStep, Gestures, Modifiers};
use crate::input::{Input, InputEvent, InputState};
use crate::mapping::{ValueMap, ValueMapping};
use crate::menu::{ContextMenuExt as _, PopupMenu};
use crate::style::{hsla, surfaces};
use guiraffe_core::ModifiersExt as _;
use guiraffe_core::PaintContext;
use guiraffe_core::live::LiveCell;
use guiraffe_core::props::Sizable as _;
use guiraffe_core::protocol::{
    Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
    Outcome, Source, names,
};
use guiraffe_core::widget_value::Value;
use guiraffe_core::{GuiraffeTheme, StateKind, Variant};
use guiraffe_gpui::TestSupportExt as _;
use guiraffe_gpui::prelude::FluentBuilder;
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Point,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, canvas,
    div, point, px,
};
use guiraffe_layout::{PaintView, Painter, paint_view};
use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

/// Fine drags and fine nudges (Shift) move a tenth as far.
pub const XY_FINE: f64 = 0.1;
/// The longest trail a live overlay keeps.
pub const MAX_TRAIL: usize = 256;

// --- Pure logic -----------------------------------------------------------------------

/// Travel `(tx, ty)` (each 0–1, y up) at a point `(px, py)` inside a pad of `size` px
/// (y down), clamped to the pad.
pub fn pad_travel_at(px: f32, py: f32, size: (f32, f32)) -> (f64, f64) {
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    (
        f64::from(px / w).clamp(0.0, 1.0),
        f64::from(1.0 - py / h).clamp(0.0, 1.0),
    )
}

/// The pixel offset of travel `(tx, ty)` in a pad of `size` px (y down).
pub fn pad_point(t: (f64, f64), size: (f32, f32)) -> (f32, f32) {
    (
        t.0.clamp(0.0, 1.0) as f32 * size.0,
        (1.0 - t.1.clamp(0.0, 1.0)) as f32 * size.1,
    )
}

/// Travel `t` snapped to the nearest of `divisions` equal cells' edges.
pub fn snap_travel(t: f64, divisions: u32) -> f64 {
    if divisions == 0 {
        return t.clamp(0.0, 1.0);
    }
    let n = f64::from(divisions);
    ((t * n).round() / n).clamp(0.0, 1.0)
}

/// A pad's grid: how many cells each axis divides into. Drags (not fine ones) and arrow
/// nudges snap to its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XyGrid {
    pub columns: u32,
    pub rows: u32,
}

impl XyGrid {
    pub fn new(columns: u32, rows: u32) -> Self {
        debug_assert!(columns > 0 && rows > 0, "a grid needs cells");
        Self {
            columns: columns.clamp(1, 1024),
            rows: rows.clamp(1, 1024),
        }
    }
    /// `t` snapped to the grid lines.
    pub fn snap(&self, t: (f64, f64)) -> (f64, f64) {
        (snap_travel(t.0, self.columns), snap_travel(t.1, self.rows))
    }
}

/// The travel a drag reaches: from `anchor` travel, `delta` px moved (x right, y down) in a
/// pad of `size` px; scaled by [`XY_FINE`] when `fine`, and snapped to `grid` when not.
pub fn pad_drag_travel(
    anchor: (f64, f64),
    delta: (f32, f32),
    size: (f32, f32),
    fine: bool,
    grid: Option<XyGrid>,
) -> (f64, f64) {
    let scale = if fine { XY_FINE } else { 1.0 };
    let t = (
        (anchor.0 + f64::from(delta.0 / size.0.max(1.0)) * scale).clamp(0.0, 1.0),
        (anchor.1 - f64::from(delta.1 / size.1.max(1.0)) * scale).clamp(0.0, 1.0),
    );
    match grid {
        Some(grid) if !fine => grid.snap(t),
        _ => t,
    }
}

/// One step of travel along an axis divided into `divisions` cells, from `t`, towards the
/// end when `up`: to the next grid line, or a tenth of a cell when `fine`.
pub fn grid_nudge(t: f64, divisions: u32, up: bool, fine: bool) -> f64 {
    let n = f64::from(divisions.max(1));
    let sign = if up { 1.0 } else { -1.0 };
    if fine {
        return (t + sign / n * XY_FINE).clamp(0.0, 1.0);
    }
    // From off the grid, the first step lands on the nearest line in that direction.
    let cell = t * n;
    let next = if up {
        (cell + 1e-9).floor() + 1.0
    } else {
        (cell - 1e-9).ceil() - 1.0
    };
    (next / n).clamp(0.0, 1.0)
}

/// An X/Y region in value units, drawn as a translucent rectangle (a modulation range).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XyRange {
    pub x: (f64, f64),
    pub y: (f64, f64),
}

impl XyRange {
    pub fn new(x: (f64, f64), y: (f64, f64)) -> Self {
        Self { x, y }
    }
}

/// Which axis of a pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum XyAxis {
    X,
    Y,
}

/// Emitted when a pad commits a position.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum XyEvent {
    Changed { x: f64, y: f64, source: Source },
}

/// Typed actions of a pad.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum XyAction {
    Set(f64, f64),
}

/// Typed actions of one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum XyAxisAction {
    Set(f64),
    Increment,
    Decrement,
}

/// `[x, y]` as a pad's `set_value` payload.
pub fn xy_payload(x: f64, y: f64) -> Value {
    Value::List(Arc::from([Value::Num(x), Value::Num(y)]))
}

fn decode_pair(action: &Action) -> Result<(f64, f64), ActionError> {
    match &action.payload {
        Value::List(items) => match items.as_ref() {
            [Value::Num(x), Value::Num(y)] if x.is_finite() && y.is_finite() => Ok((*x, *y)),
            _ => Err(ActionError::Invalid("expected [x, y] finite numbers")),
        },
        _ => Err(ActionError::Invalid("expected [x, y] finite numbers")),
    }
}

// --- Builder ---------------------------------------------------------------------------

/// Builder for [`XyPadControl`].
pub struct XyPadBuilder {
    x: Rc<dyn ValueMapping>,
    y: Rc<dyn ValueMapping>,
    value: Option<(f64, f64)>,
    label: SharedString,
    axis_labels: (SharedString, SharedString),
    disabled: bool,
    path: Option<SharedString>,
    axis_paths: (Option<SharedString>, Option<SharedString>),
    derived_axes: bool,
    name: Option<SharedString>,
    size: (f32, f32),
    grid: Option<XyGrid>,
    modulation: Option<XyRange>,
    trail: usize,
    ink: Option<Hsla>,
    reset: Option<(f64, f64)>,
    preset: GesturePreset,
    menu: Option<ValueMenuItems>,
}

impl Default for XyPadBuilder {
    fn default() -> Self {
        Self {
            x: Rc::new(ValueMap::default()),
            y: Rc::new(ValueMap::default()),
            value: None,
            label: SharedString::default(),
            axis_labels: ("X".into(), "Y".into()),
            disabled: false,
            path: None,
            axis_paths: (None, None),
            derived_axes: true,
            name: None,
            size: (160.0, 160.0),
            grid: None,
            modulation: None,
            trail: 0,
            ink: None,
            reset: None,
            preset: GesturePreset::Classic,
            menu: None,
        }
    }
}

fn clamp_side(px: f32) -> f32 {
    if px.is_finite() {
        px.clamp(32.0, 2000.0)
    } else {
        160.0
    }
}

impl XyPadBuilder {
    /// The X axis's mapping: range, curve, step, default, units.
    pub fn x_mapping(mut self, map: impl ValueMapping) -> Self {
        self.x = Rc::new(map);
        self
    }
    /// The Y axis's mapping (bottom is the minimum).
    pub fn y_mapping(mut self, map: impl ValueMapping) -> Self {
        self.y = Rc::new(map);
        self
    }
    /// The initial `(x, y)`; each axis's mapping default when unset.
    pub fn value(mut self, x: f64, y: f64) -> Self {
        self.value = Some((x, y));
        self
    }
    /// Accessible name of the pad, read with both values (`Mix: X 25%, Y 70%`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
    /// Names of the two axes (`X` and `Y` by default), for accessible values and the axis
    /// controls' labels.
    pub fn axis_labels(mut self, x: impl Into<SharedString>, y: impl Into<SharedString>) -> Self {
        self.axis_labels = (x.into(), y.into());
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Register on the window's action bus under this inspect path. The axes register at
    /// `<path>/x` and `<path>/y` unless [`XyPadBuilder::axis_paths`] names them (or
    /// [`XyPadBuilder::derived_axes`] turns them off). Every registration ends when the pad
    /// is dropped, so a rebuilt pad registers the same paths again;
    /// `ActionBus::release(&pad, cx)` ends them sooner.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }
    /// Bind targets of the two axes, each a [`XyAxisControl`]. Either may be set without
    /// the pad's own path.
    pub fn axis_paths(
        mut self,
        x: Option<impl Into<SharedString>>,
        y: Option<impl Into<SharedString>>,
    ) -> Self {
        self.axis_paths = (x.map(Into::into), y.map(Into::into));
        self
    }
    /// Whether a pad with a [`XyPadBuilder::path`] registers `<path>/x` and `<path>/y` axis
    /// controls (the default). `false` registers the pad alone, for hosts that bind it as a
    /// whole; paths named by [`XyPadBuilder::axis_paths`] still register.
    pub fn derived_axes(mut self, derived: bool) -> Self {
        self.derived_axes = derived;
        self
    }
    /// Element id. Without it, the path (if any) names the element; with both, this wins.
    pub fn element_id(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The pad's size in px (default 160 × 160).
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.size = (clamp_side(width), clamp_side(height));
        self
    }
    /// Snap drags and arrow nudges to a grid of `columns` × `rows` cells, drawn on the pad.
    pub fn grid(mut self, grid: Option<XyGrid>) -> Self {
        self.grid = grid;
        self
    }
    /// A modulation region in value units, drawn under the puck.
    pub fn modulation(mut self, range: Option<XyRange>) -> Self {
        self.modulation = range;
        self
    }
    /// Keep the last `len` live positions as a fading trail behind the live marker (0, the
    /// default, keeps none; at most [`MAX_TRAIL`]).
    pub fn trail(mut self, len: usize) -> Self {
        self.trail = len.min(MAX_TRAIL);
        self
    }
    /// A theme-resolved colour for the puck (the theme accent when `None`).
    pub fn value_ink(mut self, ink: Option<Hsla>) -> Self {
        self.ink = ink;
        self
    }
    /// The `(x, y)` a reset restores; each axis's mapping default when unset.
    pub fn reset_value(mut self, x: f64, y: f64) -> Self {
        self.reset = Some((x, y));
        self
    }
    /// The gesture set ([`GesturePreset::Classic`] by default; see [`XyPadControl`]).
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
    /// Build the control, registering its paths (if any) in `window`.
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<XyPadControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. Paths are reserved now and register in the
    /// window the control first renders in; until then, the bus answers queries for them
    /// with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<XyPadControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, mut window: Option<&mut Window>, cx: &mut App) -> Entity<XyPadControl> {
        let derived = self.path.as_ref().filter(|_| self.derived_axes);
        let x_path = self.axis_paths.0.clone().or_else(|| {
            derived
                .as_ref()
                .map(|p| SharedString::from(format!("{p}/x")))
        });
        let y_path = self.axis_paths.1.clone().or_else(|| {
            derived
                .as_ref()
                .map(|p| SharedString::from(format!("{p}/y")))
        });
        let pad = build(
            "xy-pad",
            Capabilities::SET_VALUE,
            self.path.clone(),
            self.name.clone(),
            window.as_deref_mut(),
            cx,
            |identity, _, cx| {
                let (x, y) = (self.x, self.y);
                let (vx, vy) = self
                    .value
                    .unwrap_or_else(|| (x.default_value(), y.default_value()));
                let trail = self.trail;
                let reset = self
                    .reset
                    .unwrap_or_else(|| (x.default_value(), y.default_value()));
                let reset = (x.constrain(reset.0), y.constrain(reset.1));
                let weak = cx.weak_entity();
                let gestures = Gestures::new(0.)
                    .only(MouseButton::Left)
                    .on_step(move |step, window, cx| pad_step(&weak, step, window, cx));
                XyPadControl {
                    gestures,
                    identity,
                    value: (x.constrain(vx), y.constrain(vy)),
                    x,
                    y,
                    label: self.label,
                    axis_labels: self.axis_labels,
                    disabled: self.disabled,
                    preview: None,
                    drag: None,
                    focus: cx.focus_handle(),
                    size: self.size,
                    grid: self.grid,
                    modulation: self.modulation,
                    ink: self.ink,
                    trail,
                    live: None,
                    bounds: Rc::new(Cell::new(None)),
                    axes: Vec::new(),
                    reset,
                    preset: self.preset,
                    menu: self.menu,
                    entry: None,
                    error: None,
                }
            },
        );
        let mut axes = Vec::new();
        for (axis, path) in [(XyAxis::X, x_path), (XyAxis::Y, y_path)] {
            let Some(path) = path else { continue };
            let control = cx.new(|_| XyAxisControl {
                pad: pad.downgrade(),
                axis,
            });
            let id = match window.as_deref_mut() {
                Some(window) => ActionBus::register_child(
                    &path,
                    &control,
                    &pad,
                    "xy-axis",
                    AXIS_CAPABILITIES,
                    window,
                    cx,
                ),
                None => ActionBus::reserve_child(&path, &control, &pad, cx),
            };
            axes.push(AxisEntry {
                axis,
                control,
                id,
                mounted: window.as_ref().map(|w| w.window_handle().window_id()),
            });
        }
        pad.update(cx, |pad, _| pad.axes = axes);
        pad
    }
}

const AXIS_CAPABILITIES: Capabilities = Capabilities::SET_VALUE
    .union(Capabilities::INCREMENT)
    .union(Capabilities::DECREMENT);

struct AxisEntry {
    axis: XyAxis,
    control: Entity<XyAxisControl>,
    id: ControlId,
    mounted: Option<guiraffe_gpui::WindowId>,
}

// --- Pad ------------------------------------------------------------------------------

/// A two-axis parameter control: drag the puck to set X and Y at once.
///
/// A press jumps the puck to the pointer and drags it; Shift drags fine (relative, a tenth
/// as far) and skips grid snap. Arrow keys nudge (left/right X, up/down Y; Shift for fine
/// steps): to the next grid line on a grid, else by each mapping's step. Under
/// [`GesturePreset::Classic`] (the default) double-click resets both axes to the reset
/// value ([`XyPadBuilder::reset_value`]). Under [`GesturePreset::Unified`], Alt/Option-drag
/// is fine too; Control-click and Alt/Option-click (at release) reset both axes; double-click,
/// Enter and the right-click menu's Type value open X/Y entry, each parsed by its axis's
/// mapping (Enter or leaving both commits one pair, Escape cancels). A modulation region and a live marker with an
/// optional trail draw over the pad; the marker repaints alone ([`XyPadControl::live_cell`]). The element
/// exposes a slider role whose value reads both axes (`Mix: X 25%, Y 70%`), and shows the
/// shared focus ring for keyboard focus.
///
/// The host owns the values: listen for [`XyEvent::Changed`] and write back with
/// [`XyPadControl::set_value`], which never emits.
pub struct XyPadControl {
    identity: Identity,
    /// Press, capture, release and Escape (press-to-drag: threshold 0).
    gestures: Gestures<()>,
    x: Rc<dyn ValueMapping>,
    y: Rc<dyn ValueMapping>,
    value: (f64, f64),
    label: SharedString,
    axis_labels: (SharedString, SharedString),
    disabled: bool,
    preview: Option<(f64, f64)>,
    drag: Option<PadDrag>,
    focus: FocusHandle,
    size: (f32, f32),
    grid: Option<XyGrid>,
    modulation: Option<XyRange>,
    ink: Option<Hsla>,
    trail: usize,
    live: Option<XyLiveMarker>,
    /// The pad's painted bounds, for pointer hit-testing.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    axes: Vec<AxisEntry>,
    reset: (f64, f64),
    preset: GesturePreset,
    menu: Option<ValueMenuItems>,
    /// X/Y entry while it is open.
    entry: Option<PadEntry>,
    error: Option<SharedString>,
}

/// The pad's open X/Y entry.
struct PadEntry {
    x: Entity<InputState>,
    y: Entity<InputState>,
    _subscriptions: [guiraffe_gpui::Subscription; 2],
}

#[derive(Clone, Copy)]
struct PadDrag {
    /// Travel at the anchor.
    anchor: (f64, f64),
    /// Pointer px at the anchor.
    at: (f32, f32),
    fine: bool,
    /// An Alt/Option press under [`GesturePreset::Unified`]: the press point and the
    /// farthest the pointer went; released within [`super::CLICK_SLOP`], it resets.
    click_reset: Option<((f32, f32), f32)>,
    /// Under [`GesturePreset::Unified`], a plain press's jump to the pointer waits here
    /// (the press point) until the pointer passes [`super::CLICK_SLOP`]: a plain click never
    /// moves the puck or commits.
    armed: Option<(f32, f32)>,
}

impl Identified for XyPadControl {
    fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

impl XyPadControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> XyPadBuilder {
        XyPadBuilder::default()
    }
    /// The committed `(x, y)`.
    pub fn value(&self) -> (f64, f64) {
        self.value
    }
    /// The shown `(x, y)`: the drag preview while dragging, else the committed value.
    pub fn shown(&self) -> (f64, f64) {
        self.preview.unwrap_or(self.value)
    }
    pub fn x_mapping(&self) -> &dyn ValueMapping {
        &*self.x
    }
    pub fn y_mapping(&self) -> &dyn ValueMapping {
        &*self.y
    }
    /// Each shown value as its mapping formats it.
    pub fn formatted(&self) -> (String, String) {
        let (x, y) = self.shown();
        (self.x.format(x), self.y.format(y))
    }
    pub fn control_id(&self) -> Option<ControlId> {
        self.identity.id
    }
    /// The bind target of one axis, if it has a path.
    pub fn axis_id(&self, axis: XyAxis) -> Option<ControlId> {
        self.axes.iter().find(|a| a.axis == axis).map(|a| a.id)
    }
    pub fn element_id(&self) -> ElementId {
        self.identity.element()
    }
    pub fn size(&self) -> (f32, f32) {
        self.size
    }
    pub fn grid(&self) -> Option<XyGrid> {
        self.grid
    }
    pub fn modulation(&self) -> Option<XyRange> {
        self.modulation
    }
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
    /// Whether a drag is under way.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// The `(x, y)` a reset restores.
    pub fn reset_value(&self) -> (f64, f64) {
        self.reset
    }
    pub fn gesture_preset(&self) -> GesturePreset {
        self.preset
    }
    /// Switch the gesture set (takes effect at the next press).
    pub fn set_gesture_preset(&mut self, preset: GesturePreset, cx: &mut Context<Self>) {
        if preset != self.preset {
            self.preset = preset;
            if !preset.types_everywhere() {
                self.entry = None;
            }
            cx.notify();
        }
    }
    /// Whether X/Y entry is open.
    pub fn editing(&self) -> bool {
        self.entry.is_some()
    }
    /// The last X/Y entry's parse error, until the next commit.
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }
    /// The open entry's X and Y text states (tests and focus).
    pub fn entry(&self) -> Option<(&Entity<InputState>, &Entity<InputState>)> {
        self.entry.as_ref().map(|e| (&e.x, &e.y))
    }
    /// Open X/Y entry showing the formatted values, X focused ([`GesturePreset::Unified`]
    /// only). Enter, or focus leaving both inputs, commits one pair; Escape cancels.
    pub fn begin_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled || !self.preset.types_everywhere() || self.entry.is_some() {
            return;
        }
        self.gestures.cancel();
        self.drag = None;
        self.preview = None;
        self.error = None;
        let x = cx.new(|cx| InputState::new(window, cx));
        let y = cx.new(|cx| InputState::new(window, cx));
        let (tx, ty) = (self.x.format(self.value.0), self.y.format(self.value.1));
        x.update(cx, |e, cx| e.set_value(tx, window, cx));
        y.update(cx, |e, cx| e.set_value(ty, window, cx));
        let handle = self.identity.window.clone();
        let subscribe = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            let handle = handle.clone();
            cx.subscribe(input, move |pad: &mut Self, _, event: &InputEvent, cx| {
                let accept = match event {
                    InputEvent::Submitted { .. } => true,
                    InputEvent::Blur => false,
                    _ => return,
                };
                if pad.entry.is_none() {
                    return;
                }
                let this = cx.weak_entity();
                let handle = handle.clone();
                cx.defer(move |cx| {
                    super::in_window(&handle, cx, |window, cx| {
                        pad_entry_done(&this, accept, window, cx)
                    });
                });
            })
        };
        let subscriptions = [subscribe(&x, cx), subscribe(&y, cx)];
        x.update(cx, |e, cx| e.focus(window, cx));
        self.entry = Some(PadEntry {
            x,
            y,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }
    /// Close X/Y entry without committing.
    pub fn cancel_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry.take().is_some() {
            self.error = None;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }
    /// Restore the reset value on both axes as one committed edit.
    pub fn reset_to_default(this: &Entity<Self>, window: &mut Window, cx: &mut App) {
        pad_reset(&this.downgrade(), window, cx);
    }
    /// Host write: both values, without an event. Needs no window.
    pub fn set_value(&mut self, x: f64, y: f64, cx: &mut Context<Self>) {
        let next = (self.x.constrain(x), self.y.constrain(y));
        if next != self.value {
            self.value = next;
            cx.notify();
        }
    }
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            if disabled {
                self.gestures.cancel();
                self.drag = None;
                self.preview = None;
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
    /// Host write: the snap grid.
    pub fn set_grid(&mut self, grid: Option<XyGrid>, cx: &mut Context<Self>) {
        if grid != self.grid {
            self.grid = grid;
            cx.notify();
        }
    }
    /// Host write: the modulation region, in value units.
    pub fn set_modulation(&mut self, range: Option<XyRange>, cx: &mut Context<Self>) {
        if range != self.modulation {
            self.modulation = range;
            cx.notify();
        }
    }
    /// Host write: the puck's colour (`None`: the theme accent).
    pub fn set_value_ink(&mut self, ink: Option<Hsla>, cx: &mut Context<Self>) {
        if ink != self.ink {
            self.ink = ink;
            cx.notify();
        }
    }
    /// The live (post-modulation) position's cell, in value units (`[x, y]`; `None` hides
    /// the marker and clears its trail), made on first use. Write it from any thread, the
    /// audio callback included; the overlay repaints alone, once per frame in which it
    /// changed (no pad or parent render). Needs no window.
    pub fn live_cell(&mut self, cx: &mut Context<Self>) -> LiveCell<Option<[f64; 2]>> {
        if let Some(live) = &self.live {
            return live.cell.clone();
        }
        let cell = LiveCell::new(None, cx);
        let view = PaintView::new(
            XyLivePainter {
                cell: cell.clone(),
                x: self.x.clone(),
                y: self.y.clone(),
                state: LiveState {
                    at: None,
                    trail: VecDeque::with_capacity(self.trail),
                    cap: self.trail,
                },
            },
            cx,
        );
        cell.watch(view.entity_id(), cx);
        self.live = Some(XyLiveMarker {
            cell: cell.clone(),
            view,
        });
        cx.notify();
        cell
    }
    /// Host write: the live (post-modulation) position in value units, `None` to hide the
    /// marker. The same as writing [`XyPadControl::live_cell`]. Needs no window.
    pub fn set_live(&mut self, value: Option<(f64, f64)>, cx: &mut Context<Self>) {
        if self.live.is_none() && value.is_none() {
            return;
        }
        self.live_cell(cx).set(value.map(|(x, y)| [x, y]));
    }
    /// The live marker's travel as last painted (`None`: hidden).
    pub fn live_travel(&self, cx: &App) -> Option<(f64, f64)> {
        let live = self.live.as_ref()?;
        live.view.read(cx).painter().state.at
    }
    /// The live trail's travel as last painted, oldest first.
    pub fn live_trail(&self, cx: &App) -> Vec<(f64, f64)> {
        self.live.as_ref().map_or_else(Vec::new, |live| {
            live.view
                .read(cx)
                .painter()
                .state
                .trail
                .iter()
                .copied()
                .collect()
        })
    }
    /// Forget the live trail (the marker stays).
    pub fn clear_live_trail(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = &self.live {
            live.view
                .update(cx, |v, cx| v.update(|p| p.state.trail.clear(), cx));
        }
    }

    /// Apply a typed action: constrain, store, emit when it changed.
    fn apply_pair(&mut self, x: f64, y: f64, cx: &mut Context<Self>) -> Result<(), ActionError> {
        enabled(self.disabled)?;
        let next = (self.x.constrain(x), self.y.constrain(y));
        self.preview = None;
        if next != self.value {
            self.value = next;
            cx.emit(XyEvent::Changed {
                x: next.0,
                y: next.1,
                source: self.identity.source(cx),
            });
        }
        cx.notify();
        Ok(())
    }

    fn apply_axis(
        &mut self,
        axis: XyAxis,
        action: XyAxisAction,
        cx: &mut Context<Self>,
    ) -> Result<f64, ActionError> {
        enabled(self.disabled)?;
        let (map, current) = match axis {
            XyAxis::X => (self.x.clone(), self.value.0),
            XyAxis::Y => (self.y.clone(), self.value.1),
        };
        let next = match action {
            XyAxisAction::Set(v) => v,
            XyAxisAction::Increment => map.step_from(current, true, false),
            XyAxisAction::Decrement => map.step_from(current, false, false),
        };
        let (x, y) = match axis {
            XyAxis::X => (next, self.value.1),
            XyAxis::Y => (self.value.0, next),
        };
        self.apply_pair(x, y, cx)?;
        Ok(match axis {
            XyAxis::X => self.value.0,
            XyAxis::Y => self.value.1,
        })
    }

    fn travel(&self, value: (f64, f64)) -> (f64, f64) {
        (self.x.to_normal(value.0), self.y.to_normal(value.1))
    }

    fn value_at(&self, t: (f64, f64)) -> (f64, f64) {
        (
            self.x.constrain(self.x.value_at(t.0)),
            self.y.constrain(self.y.value_at(t.1)),
        )
    }

    /// `X 25%, Y 70%`.
    fn value_text(&self, v: (f64, f64)) -> String {
        format!(
            "{} {}, {} {}",
            self.axis_labels.0,
            self.x.format(v.0),
            self.axis_labels.1,
            self.y.format(v.1)
        )
    }

    fn accessible_label(&self, value: &str) -> String {
        if self.label.is_empty() {
            value.to_owned()
        } else {
            format!("{}: {value}", self.label)
        }
    }

    /// Register reserved axis paths in the window the pad renders in.
    fn mount_axes(&mut self, window: &Window, cx: &mut App) {
        let here = window.window_handle().window_id();
        for entry in &mut self.axes {
            if entry.mounted == Some(here) {
                continue;
            }
            entry.mounted = Some(here);
            ActionBus::mount(
                entry.id,
                &entry.control,
                "xy-axis",
                AXIS_CAPABILITIES,
                window,
                cx,
            );
        }
    }
}

impl Focusable for XyPadControl {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<XyEvent> for XyPadControl {}

impl Observe for XyPadControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(xy_payload(self.value.0, self.value.1)),
            label: Some(self.accessible_label(&self.value_text(self.value)).into()),
            disabled: Some(self.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for XyPadControl {
    type Action = XyAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<XyAction, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => decode_pair(action).map(|(x, y)| XyAction::Set(x, y)),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: XyAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let XyAction::Set(x, y) = action;
        self.apply_pair(x, y, cx)?;
        Ok(Outcome(xy_payload(self.value.0, self.value.1)))
    }
}

// --- Axis bind target -------------------------------------------------------------------

/// One axis of an [`XyPadControl`] as its own bind target: `set_value` (num), `increment`
/// and `decrement`, applied to the pad (which emits [`XyEvent::Changed`] with the
/// dispatch's source). Its snapshot is the axis's value with its formatted label.
pub struct XyAxisControl {
    pad: WeakEntity<XyPadControl>,
    axis: XyAxis,
}

impl XyAxisControl {
    pub fn axis(&self) -> XyAxis {
        self.axis
    }
}

impl Observe for XyAxisControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let Some(pad) = self.pad.upgrade() else {
            return ControlSnapshot::default();
        };
        let pad = pad.read(cx);
        let (value, map, name) = match self.axis {
            XyAxis::X => (pad.value.0, &pad.x, &pad.axis_labels.0),
            XyAxis::Y => (pad.value.1, &pad.y, &pad.axis_labels.1),
        };
        let text = format!("{name} {}", map.format(value));
        ControlSnapshot {
            value: Some(Value::Num(value)),
            label: Some(pad.accessible_label(&text).into()),
            disabled: Some(pad.disabled),
            ..ControlSnapshot::default()
        }
    }
}

impl Drive for XyAxisControl {
    type Action = XyAxisAction;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<XyAxisAction, ActionError> {
        match action.name.as_ref() {
            names::SET_VALUE => match action.payload {
                Value::Num(v) if v.is_finite() => Ok(XyAxisAction::Set(v)),
                _ => Err(ActionError::Invalid("expected a finite number")),
            },
            names::INCREMENT => Ok(XyAxisAction::Increment),
            names::DECREMENT => Ok(XyAxisAction::Decrement),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: XyAxisAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let pad = self.pad.upgrade().ok_or(ActionError::UnknownTarget)?;
        let axis = self.axis;
        let value = pad.update(cx, |pad, cx| pad.apply_axis(axis, action, cx))?;
        Ok(Outcome(Value::Num(value)))
    }
}

// --- Live overlay ------------------------------------------------------------------------

struct LiveState {
    /// Travel of the live position.
    at: Option<(f64, f64)>,
    /// Earlier positions, oldest first, at most `cap`.
    trail: VecDeque<(f64, f64)>,
    cap: usize,
}

impl LiveState {
    fn set(&mut self, at: Option<(f64, f64)>) {
        if self.cap > 0
            && let Some(prev) = self.at
            && at != Some(prev)
        {
            if self.trail.len() >= self.cap {
                self.trail.pop_front();
            }
            self.trail.push_back(prev);
        }
        if at.is_none() {
            self.trail.clear();
        }
        self.at = at;
    }
}

/// A pad's live-position overlay: the cell the engine writes and the render-only view that
/// paints it.
struct XyLiveMarker {
    cell: LiveCell<Option<[f64; 2]>>,
    view: Entity<PaintView<XyLivePainter>>,
}

/// Paints the trail's fading dots and the live marker. The trail is the positions painted
/// before, kept here (bounded, allocated once).
struct XyLivePainter {
    cell: LiveCell<Option<[f64; 2]>>,
    x: Rc<dyn ValueMapping>,
    y: Rc<dyn ValueMapping>,
    state: LiveState,
}

impl Painter for XyLivePainter {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        let bounds = p.bounds();
        let at = self
            .cell
            .get()
            .filter(|[x, y]| x.is_finite() && y.is_finite())
            .map(|[x, y]| (self.x.to_normal(x), self.y.to_normal(y)));
        self.state.set(at);
        let s = surfaces(p.app());
        let (dot, halo) = (hsla(s.text), hsla(s.body));
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let origin = bounds.origin;
        let n = self.state.trail.len();
        for (i, t) in self.state.trail.iter().enumerate() {
            let (x, y) = pad_point(*t, size);
            let alpha = 0.15 + 0.5 * (i + 1) as f32 / (n + 1) as f32;
            p.paint_quad(
                guiraffe_gpui::fill(
                    Bounds::centered_at(
                        point(origin.x + px(x), origin.y + px(y)),
                        guiraffe_gpui::size(px(4.0), px(4.0)),
                    ),
                    dot.opacity(alpha),
                )
                .corner_radii(px(2.0)),
            );
        }
        let Some(t) = self.state.at else { return };
        let (x, y) = pad_point(t, size);
        let at = point(origin.x + px(x), origin.y + px(y));
        for (r, color) in [(5.0, halo), (4.0, dot)] {
            p.paint_quad(
                guiraffe_gpui::fill(
                    Bounds::centered_at(at, guiraffe_gpui::size(px(r * 2.0), px(r * 2.0))),
                    color,
                )
                .corner_radii(px(r)),
            );
        }
    }
}

// --- Rendering ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct PadColors {
    border: Hsla,
    grid: Hsla,
    axis: Hsla,
    puck: Hsla,
    halo: Hsla,
    region: Hsla,
}

/// The pad frame's corner radius and border width, in px.
const FRAME_RADIUS: f32 = 4.0;
const FRAME_BORDER: f32 = 1.0;

/// The span `(start, end)` along a 1 px line at `pos` across a pad `extent` wide (the line
/// runs `length` px) that stays inside a frame of corner `radius` and `border` width.
fn line_span(pos: f32, extent: f32, length: f32, radius: f32, border: f32) -> (f32, f32) {
    // The inner edge of the frame is a rounded rect inset by the border.
    let r = (radius - border).max(0.0);
    let lo = border;
    let hi = extent - border;
    if pos + 1.0 <= lo || pos >= hi {
        return (0.0, 0.0);
    }
    // Distance into the corner zone from the nearer side, using the line's inner edge.
    let from_side = if pos < lo + r {
        (lo + r) - (pos + 1.0).min(lo + r)
    } else if pos + 1.0 > hi - r {
        (pos.max(hi - r)) - (hi - r)
    } else {
        0.0
    };
    let inset = if from_side > 0.0 {
        r - (r * r - from_side * from_side).max(0.0).sqrt()
    } else {
        0.0
    };
    (border + inset, length - border - inset)
}

fn paint_pad(
    bounds: Bounds<Pixels>,
    puck: (f64, f64),
    grid: Option<XyGrid>,
    region: Option<((f64, f64), (f64, f64))>,
    colors: PadColors,
    window: &mut Window,
) {
    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let o = bounds.origin;
    let line = |x0: f32, y0: f32, w: f32, h: f32, c: Hsla, window: &mut Window| {
        window.paint_quad(guiraffe_gpui::fill(
            Bounds::new(
                point(o.x + px(x0), o.y + px(y0)),
                guiraffe_gpui::size(px(w), px(h)),
            ),
            c,
        ));
    };
    // Lines stop at the frame: inside its border, and short of its rounded corners.
    let vline = |x: f32, c: Hsla, window: &mut Window| {
        let (a, b) = line_span(x, size.0, size.1, FRAME_RADIUS, FRAME_BORDER);
        if b > a {
            line(x, a, 1.0, b - a, c, window);
        }
    };
    let hline = |y: f32, c: Hsla, window: &mut Window| {
        let (a, b) = line_span(y, size.1, size.0, FRAME_RADIUS, FRAME_BORDER);
        if b > a {
            line(a, y, b - a, 1.0, c, window);
        }
    };
    if let Some(g) = grid {
        for i in 1..g.columns {
            let x = (size.0 * i as f32 / g.columns as f32).round();
            vline(x, colors.grid, window);
        }
        for i in 1..g.rows {
            let y = (size.1 * i as f32 / g.rows as f32).round();
            hline(y, colors.grid, window);
        }
    }
    if let Some(((x0, x1), (y0, y1))) = region {
        let (ax, ay) = pad_point((x0.min(x1), y0.max(y1)), size);
        let (bx, by) = pad_point((x0.max(x1), y0.min(y1)), size);
        window.paint_quad(
            guiraffe_gpui::fill(
                Bounds::new(
                    point(o.x + px(ax), o.y + px(ay)),
                    guiraffe_gpui::size(px((bx - ax).max(1.0)), px((by - ay).max(1.0))),
                ),
                colors.region.opacity(0.18),
            )
            .border_widths(px(1.0))
            .border_color(colors.region.opacity(0.6)),
        );
    }
    // The frame, painted here so the pad's travel spans its whole box.
    window.paint_quad(guiraffe_gpui::quad(
        bounds,
        px(4.0),
        guiraffe_gpui::transparent_black(),
        px(1.0),
        colors.border,
        guiraffe_gpui::BorderStyle::default(),
    ));
    let (x, y) = pad_point(puck, size);
    // Crosshair through the puck.
    vline(x.round(), colors.axis, window);
    hline(y.round(), colors.axis, window);
    let at = point(o.x + px(x), o.y + px(y));
    for (r, c) in [(8.0, colors.halo), (6.0, colors.puck)] {
        window.paint_quad(
            guiraffe_gpui::fill(
                Bounds::centered_at(at, guiraffe_gpui::size(px(r * 2.0), px(r * 2.0))),
                c,
            )
            .corner_radii(px(r)),
        );
    }
}

impl Render for XyPadControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        if !self.axes.is_empty() {
            self.mount_axes(window, cx);
        }
        let theme = GuiraffeTheme::global(cx);
        let s = theme.surfaces();
        let primary = theme.primary_color().to_hsla();
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let off = theme.state(StateKind::Disabled, Variant::Default, None);
        let colors = PadColors {
            border: hsla(s.border),
            grid: hsla(s.dimmed).opacity(0.3),
            axis: hsla(s.dimmed).opacity(0.35),
            puck: if self.disabled {
                hsla(off.foreground)
            } else {
                self.ink.unwrap_or(primary)
            },
            halo: hsla(s.body),
            region: primary,
        };
        let shown = self.shown();
        let puck = self.travel(shown);
        let region = self.modulation.map(|r| {
            (
                (self.x.to_normal(r.x.0), self.x.to_normal(r.x.1)),
                (self.y.to_normal(r.y.0), self.y.to_normal(r.y.1)),
            )
        });
        let grid = self.grid;
        let text = SharedString::from(self.value_text(shown));
        let label = SharedString::from(self.accessible_label(&text));
        let this = cx.weak_entity();
        let keys = this.clone();
        let editing = self.entry.as_ref().map(|e| (e.x.clone(), e.y.clone()));
        let preset = self.preset;
        let bounds = self.bounds.clone();
        let live = self.live.as_ref().map(|l| l.view.clone());
        let radius = px(FRAME_RADIUS);
        let ring_on = guiraffe_core::ring_visible(&self.focus, window);
        let root = div()
            .id(self.identity.element())
            .track_focus(&self.focus)
            .role(Role::Slider)
            .aria_label(label)
            .aria_value(text)
            .w(px(self.size.0))
            .h(px(self.size.1))
            .rounded(radius)
            .bg(hsla(s.sunken))
            .when(self.disabled, |el| el.cursor_not_allowed())
            .when(!self.disabled, |el| el.cursor_crosshair())
            .when(editing.is_none(), |el| {
                el.on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "enter" && preset.types_everywhere() {
                        if let Some(entity) = keys.upgrade() {
                            entity.update(cx, |pad, cx| pad.begin_entry(window, cx));
                        }
                        cx.stop_propagation();
                        return;
                    }
                    pad_key(&keys, e, window, cx);
                })
            })
            .child(
                canvas(
                    move |b, _, _| bounds.set(Some(b)),
                    move |b, _, window, _| paint_pad(b, puck, grid, region, colors, window),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when_some(live, |el, live| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(paint_view(&live).size_full()),
                )
            });
        let root = match editing {
            Some((x, y)) => root.child(pad_entry_row(&x, &y, &this, cx)),
            None => root.gestures(&self.gestures),
        };
        let root = guiraffe_core::focus_ring(root, ring_on, radius, ring);
        if !preset.has_menu() || self.entry.is_some() {
            return root.into_any_element();
        }
        let (disabled, extra) = (self.disabled, self.menu.clone());
        // Observe the pad itself (id, role, label) before the menu wraps it.
        root.test_support()
            .context_menu(move |menu, window, cx| {
                let (reset, typed) = (this.clone(), this.clone());
                gesture_menu(
                    menu,
                    disabled,
                    Rc::new(move |window, cx| pad_reset(&reset, window, cx)),
                    Rc::new(move |window, cx| {
                        if let Some(entity) = typed.upgrade() {
                            entity.update(cx, |pad, cx| pad.begin_entry(window, cx));
                        }
                    }),
                    extra.as_ref(),
                    window,
                    cx,
                )
            })
            .into_any_element()
    }
}

/// The X/Y entry row along the pad's bottom edge; Escape cancels.
fn pad_entry_row(
    x: &Entity<InputState>,
    y: &Entity<InputState>,
    this: &WeakEntity<XyPadControl>,
    cx: &App,
) -> impl IntoElement + use<> {
    let s = surfaces(cx);
    let this = this.clone();
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .p_1()
        .flex()
        .gap_1()
        .bg(hsla(s.body).opacity(0.9))
        .capture_key_down(move |e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape"
                && let Some(entity) = this.upgrade()
            {
                entity.update(cx, |pad, cx| pad.cancel_entry(window, cx));
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .flex_1()
                .child(Input::new(x).with_size(guiraffe_core::props::Size::Medium)),
        )
        .child(
            div()
                .flex_1()
                .child(Input::new(y).with_size(guiraffe_core::props::Size::Medium)),
        )
}

/// Route a committed position as a bus client would send it: a drag commit as a one-action
/// `dispatch_batch` (one undo step), anything else as a plain dispatch.
fn commit(
    this: &WeakEntity<XyPadControl>,
    value: (f64, f64),
    source: Source,
    batch: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let action = action(names::SET_VALUE, xy_payload(value.0, value.1));
    let Some(entity) = this.upgrade() else { return };
    match entity.read(cx).identity.id {
        Some(id) if batch => {
            let _ =
                ActionBus::dispatch_batch(id, std::slice::from_ref(&action), source, window, cx);
        }
        _ => {
            let _ = route(this, action, source, window, cx);
        }
    }
}

fn at(p: Point<Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

/// One step of the pad's gesture (positions local to the pad).
fn pad_step(
    this: &WeakEntity<XyPadControl>,
    step: GestureStep<()>,
    window: &mut Window,
    cx: &mut App,
) {
    match step {
        GestureStep::Press(p) => pad_down(
            this,
            at(p.position),
            p.click_count,
            &p.modifiers,
            window,
            cx,
        ),
        GestureStep::Begin(d) | GestureStep::Update(d) => {
            pad_move(this, at(d.position), &d.modifiers, cx)
        }
        GestureStep::End(_) | GestureStep::Click(_) => {
            let click_reset = this
                .upgrade()
                .and_then(|e| e.read(cx).drag?.click_reset)
                .is_some_and(|(_, farthest)| super::click_resets(farthest));
            if click_reset {
                pad_reset(this, window, cx);
            } else {
                pad_release(this, window, cx);
            }
        }
        GestureStep::Cancel(_) | GestureStep::PressCancel(_) => {
            if let Some(entity) = this.upgrade() {
                entity.update(cx, |pad, cx| {
                    pad.drag = None;
                    pad.preview = None;
                    cx.notify();
                });
            }
        }
        GestureStep::None => {}
    }
}

fn pad_down(
    this: &WeakEntity<XyPadControl>,
    at: (f32, f32),
    click_count: usize,
    modifiers: &Modifiers,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    let (disabled, preset) = {
        let pad = entity.read(cx);
        (pad.disabled, pad.preset)
    };
    if disabled {
        return;
    }
    let intent = match preset {
        // The original pad: double-click resets, Shift drags fine.
        GesturePreset::Classic if click_count >= 2 => PressIntent::Reset,
        GesturePreset::Classic if modifiers.shift => PressIntent::Fine {
            reset_on_click: false,
        },
        GesturePreset::Classic => PressIntent::Plain,
        GesturePreset::Unified => super::press_intent(preset, modifiers, click_count, false),
    };
    let click_reset = match intent {
        PressIntent::Reset => {
            window.prevent_default();
            cx.stop_propagation();
            pad_reset(this, window, cx);
            return;
        }
        PressIntent::TypeValue => {
            // Keep the default press focus off the pad: the X input holds it.
            window.prevent_default();
            cx.stop_propagation();
            entity.update(cx, |pad, cx| pad.begin_entry(window, cx));
            return;
        }
        PressIntent::Fine { reset_on_click } => reset_on_click.then_some((at, 0.0)),
        PressIntent::Plain => None,
    };
    let fine = matches!(intent, PressIntent::Fine { .. });
    entity.update(cx, |pad, cx| {
        window.focus(&pad.focus, cx);
        let anchor = if fine {
            // Fine: relative from where the puck is.
            pad.travel(pad.value)
        } else {
            let t = pad_travel_at(at.0, at.1, pad.size);
            match pad.grid {
                Some(g) => g.snap(t),
                None => t,
            }
        };
        pad.drag = Some(PadDrag {
            anchor,
            at,
            fine,
            click_reset,
            armed: (!fine && pad.preset == GesturePreset::Unified).then_some(at),
        });
        if pad.preset == GesturePreset::Classic {
            pad.preview = Some(pad.value_at(anchor));
        }
        cx.notify();
    });
}

fn pad_move(this: &WeakEntity<XyPadControl>, at: (f32, f32), modifiers: &Modifiers, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    entity.update(cx, |pad, cx| {
        let Some(mut drag) = pad.drag else { return };
        let fine = pad.preset.pad_fine(modifiers);
        if let Some((start, farthest)) = drag.click_reset {
            let dist = (at.0 - start.0).hypot(at.1 - start.1);
            drag.click_reset = Some((start, farthest.max(dist)));
        }
        if let Some(start) = drag.armed {
            if (at.0 - start.0).hypot(at.1 - start.1) <= super::CLICK_SLOP {
                pad.drag = Some(drag);
                return;
            }
            drag.armed = None;
        }
        if fine != drag.fine {
            // Re-anchor where the puck is, so toggling the fine modifier never jumps it.
            let shown = pad.shown();
            drag = PadDrag {
                anchor: pad.travel(shown),
                at,
                fine,
                click_reset: drag.click_reset,
                armed: None,
            };
        }
        pad.drag = Some(drag);
        let t = pad_drag_travel(
            drag.anchor,
            (at.0 - drag.at.0, at.1 - drag.at.1),
            pad.size,
            fine,
            pad.grid,
        );
        let preview = pad.value_at(t);
        if pad.preview != Some(preview) {
            pad.preview = Some(preview);
            cx.notify();
        }
    });
}

/// End a drag: commit the previewed position as one batch (one undo step).
fn pad_release(this: &WeakEntity<XyPadControl>, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let preview = entity.update(cx, |pad, cx| {
        pad.drag = None;
        cx.notify();
        pad.preview
    });
    if let Some(value) = preview {
        commit(this, value, Source::Pointer, true, window, cx);
    }
    // A vetoed commit leaves the committed value shown.
    entity.update(cx, |pad, cx| {
        if pad.preview.take().is_some() {
            cx.notify();
        }
    });
}

/// Restore the reset value on both axes as one plain commit, dropping any drag.
fn pad_reset(this: &WeakEntity<XyPadControl>, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let target = entity.update(cx, |pad, cx| {
        if pad.disabled {
            return None;
        }
        pad.drag = None;
        pad.preview = None;
        cx.notify();
        Some(pad.reset)
    });
    if let Some(target) = target {
        commit(this, target, Source::Pointer, false, window, cx);
    }
}

/// Close X/Y entry: on Enter (`accept`), or once focus has left both inputs, parse both
/// through their mappings and commit one pair. A parse error keeps entry open.
fn pad_entry_done(
    this: &WeakEntity<XyPadControl>,
    accept: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = this.upgrade() else { return };
    let parsed = entity.update(cx, |pad, cx| {
        let entry = pad.entry.as_ref()?;
        let focused = |input: &Entity<InputState>| input.focus_handle(cx).is_focused(window);
        if !accept && (focused(&entry.x) || focused(&entry.y)) {
            // Focus moved between the two inputs.
            return None;
        }
        let (tx, ty) = (
            entry.x.read(cx).value().clone(),
            entry.y.read(cx).value().clone(),
        );
        match (pad.x.parse(&tx), pad.y.parse(&ty)) {
            (Ok(x), Ok(y)) => {
                pad.entry = None;
                pad.error = None;
                cx.notify();
                Some((x, y))
            }
            (Err(e), _) | (_, Err(e)) => {
                pad.error = Some(e.to_string().into());
                cx.notify();
                None
            }
        }
    });
    if let Some(value) = parsed {
        commit(this, value, Source::Keyboard, false, window, cx);
        entity.update(cx, |pad, cx| window.focus(&pad.focus, cx));
    }
}

/// Arrow keys nudge (Shift: fine): left/right X, up/down Y.
fn pad_key(this: &WeakEntity<XyPadControl>, e: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    let Some(entity) = this.upgrade() else { return };
    let (axis, up) = match e.keystroke.key.as_str() {
        "right" => (XyAxis::X, true),
        "left" => (XyAxis::X, false),
        "up" => (XyAxis::Y, true),
        "down" => (XyAxis::Y, false),
        _ => return,
    };
    let fine = super::arrow_fine(&e.keystroke.modifiers.to_modifiers());
    let target = {
        let pad = entity.read(cx);
        let (map, value, divisions) = match axis {
            XyAxis::X => (&pad.x, pad.value.0, pad.grid.map(|g| g.columns)),
            XyAxis::Y => (&pad.y, pad.value.1, pad.grid.map(|g| g.rows)),
        };
        let next = match divisions {
            Some(n) => map.value_at(grid_nudge(map.to_normal(value), n, up, fine)),
            None => map.step_from(value, up, fine),
        };
        match axis {
            XyAxis::X => (next, pad.value.1),
            XyAxis::Y => (pad.value.0, next),
        }
    };
    commit(this, target, Source::Keyboard, false, window, cx);
    cx.stop_propagation();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_maps_pixels_with_y_up() {
        assert_eq!(pad_travel_at(0.0, 0.0, (100.0, 50.0)), (0.0, 1.0));
        assert_eq!(pad_travel_at(100.0, 50.0, (100.0, 50.0)), (1.0, 0.0));
        assert_eq!(pad_travel_at(25.0, 25.0, (100.0, 50.0)), (0.25, 0.5));
        assert_eq!(pad_travel_at(-10.0, 999.0, (100.0, 50.0)), (0.0, 0.0));
        assert_eq!(pad_point((0.25, 0.5), (100.0, 50.0)), (25.0, 25.0));
    }

    #[test]
    fn lines_stop_at_the_frame() {
        assert_eq!(line_span(50.0, 100.0, 80.0, 4.0, 1.0), (1.0, 79.0));
        let (a, b) = line_span(1.0, 100.0, 80.0, 4.0, 1.0);
        assert!(a > 1.5 && b < 78.5, "a corner shortens the line: {a} {b}");
        assert_eq!(
            line_span(0.0, 100.0, 80.0, 4.0, 1.0),
            (0.0, 0.0),
            "on the border"
        );
        assert_eq!(line_span(99.0, 100.0, 80.0, 4.0, 1.0), (0.0, 0.0));
    }

    #[test]
    fn grid_snaps_to_lines() {
        let g = XyGrid::new(4, 2);
        assert_eq!(g.snap((0.3, 0.3)), (0.25, 0.5));
        assert_eq!(g.snap((0.9, 0.1)), (1.0, 0.0));
        assert_eq!(snap_travel(0.4, 0), 0.4);
    }

    #[test]
    fn drags_are_relative_fine_and_snapped() {
        let size = (200.0, 100.0);
        let t = pad_drag_travel((0.5, 0.5), (50.0, 25.0), size, false, None);
        assert!((t.0 - 0.75).abs() < 1e-9 && (t.1 - 0.25).abs() < 1e-9);
        let fine = pad_drag_travel((0.5, 0.5), (50.0, 25.0), size, true, None);
        assert!((fine.0 - 0.525).abs() < 1e-9 && (fine.1 - 0.475).abs() < 1e-9);
        let snapped = pad_drag_travel(
            (0.5, 0.5),
            (30.0, 0.0),
            size,
            false,
            Some(XyGrid::new(4, 4)),
        );
        assert_eq!(snapped, (0.75, 0.5));
        let unsnapped =
            pad_drag_travel((0.5, 0.5), (30.0, 0.0), size, true, Some(XyGrid::new(4, 4)));
        assert!(unsnapped.0 > 0.5 && unsnapped.0 < 0.75, "fine skips snap");
        assert_eq!(
            pad_drag_travel((0.9, 0.1), (999.0, 999.0), size, false, None),
            (1.0, 0.0)
        );
    }

    #[test]
    fn nudges_step_to_grid_lines() {
        assert_eq!(grid_nudge(0.5, 4, true, false), 0.75);
        assert_eq!(grid_nudge(0.5, 4, false, false), 0.25);
        assert_eq!(grid_nudge(0.3, 4, true, false), 0.5);
        assert_eq!(grid_nudge(0.3, 4, false, false), 0.25);
        assert_eq!(grid_nudge(1.0, 4, true, false), 1.0);
        assert!((grid_nudge(0.5, 4, true, true) - 0.525).abs() < 1e-9);
    }

    #[test]
    fn payloads_decode_pairs_only() {
        let ok = Action {
            name: names::SET_VALUE.into(),
            payload: xy_payload(1.0, 2.0),
        };
        assert_eq!(decode_pair(&ok), Ok((1.0, 2.0)));
        let bad = Action {
            name: names::SET_VALUE.into(),
            payload: Value::Num(1.0),
        };
        assert!(decode_pair(&bad).is_err());
        let nan = Action {
            name: names::SET_VALUE.into(),
            payload: xy_payload(f64::NAN, 2.0),
        };
        assert!(decode_pair(&nan).is_err());
    }

    #[test]
    fn the_trail_is_bounded_and_clears_on_hide() {
        let mut s = LiveState {
            at: None,
            trail: VecDeque::new(),
            cap: 2,
        };
        for t in [0.1, 0.2, 0.3, 0.4] {
            s.set(Some((t, t)));
        }
        assert_eq!(s.trail, [(0.2, 0.2), (0.3, 0.3)]);
        s.set(Some((0.4, 0.4)));
        assert_eq!(s.trail.len(), 2, "an unchanged position adds nothing");
        s.set(None);
        assert!(s.trail.is_empty() && s.at.is_none());
    }
}
