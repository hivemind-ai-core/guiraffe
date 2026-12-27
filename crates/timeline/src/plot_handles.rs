//! Plot handles: draggable nodes positioned in world units over a [`PlotSurface`] (EQ
//! bands, a filter cutoff, envelope corners, LFO points), with the shared value-gesture
//! model, one tab stop for the whole plot and accessible virtual items per handle.
//!
//! A Control: [`PlotHandlesState`] (an entity emitting [`PlotHandleEvent`], and a view the
//! host stacks over its plot) holds the handles, which the host owns: it writes them with
//! [`PlotHandlesState::set_handles`] and the plot's axes with [`PlotHandlesState::set_plot`].
//! The handles are painted as one layer on a [`Canvas`] (no element per handle) and hit-tested
//! against their centres.
//!
//! # Gestures
//!
//! The [`GesturePreset::Unified`] policy of the value controls, on two axes:
//!
//! | Input | Event |
//! |---|---|
//! | drag | [`Begin`](PlotHandleEvent::Begin), [`Move`](PlotHandleEvent::Move) per step (world position, clamped to the visible plot), [`End`](PlotHandleEvent::End) |
//! | Shift (or Alt) during a drag | fine: a tenth of the speed, re-anchored so nothing jumps |
//! | Alt-drag | the secondary axis (an EQ band's Q): [`Secondary`](PlotHandleEvent::Secondary) with the total vertical offset; Shift makes it fine |
//! | Escape during a drag | [`Cancel`](PlotHandleEvent::Cancel) with the start position: restore it |
//! | Ctrl-click, Alt-click (at release) | [`Reset`](PlotHandleEvent::Reset) |
//! | double-click, Enter | [`TypeValue`](PlotHandleEvent::TypeValue) (open a popover: [`PlotHandlesState::anchor`]) |
//! | wheel over a handle | [`Wheel`](PlotHandleEvent::Wheel) (lines, up positive; Shift fine) |
//! | arrows on the focused handle | [`Step`](PlotHandleEvent::Step) (Shift fine) |
//! | right-click, the Menu key | [`ContextMenu`](PlotHandleEvent::ContextMenu) |
//! | any press / still click | [`Press`](PlotHandleEvent::Press) on the press frame, [`Click`](PlotHandleEvent::Click) at a release that did not drag (on a handle or the empty plot) |
//! | drag on the empty plot | [`AreaDrag`](PlotHandleEvent::AreaDrag) `Begin`, `Update`, `End`, or `Cancel` on Escape |
//! | the pointer onto or off a handle | [`Hover`](PlotHandleEvent::Hover) |
//!
//! [`PlotHandlesState::set_fine`] makes every drag, wheel and arrow step fine (a "Fine drag"
//! toggle). [`PlotHandle::lock`] keeps a handle on one axis. Home and End are left to the host.
//! A pixel-precise wheel counts [`PlotHandlesState::set_wheel_line_px`] pixels per line.
//!
//! Per handle: a [`Size`] token ([`PlotHandle::size`]), [`HandleStyle::Hollow`] and a
//! [`tooltip`](PlotHandle::tooltip) shown above it while hovered.
//!
//! One drag is one undo step: open a group on `Begin`, write on `Move`/`Secondary`, close it
//! on `End`, and on `Cancel` write the start back (or close and undo the group).
//!
//! # Focus
//!
//! The plot is one tab stop. Tab and Shift+Tab walk the handles left to right (by x, then
//! top to bottom) and leave the plot at the ends. GUIraffe draws a round ring around the
//! focused handle only after keyboard input (focus-visible); a press focuses the handle
//! without a ring. Each handle is an accessibility node with its role, label and value.
//!
//! The pure part ([`HandleDrag`], [`handle_click`], [`handle_key`], [`reading_order`]) is
//! plain values, unit-tested here.

use guiraffe_geometry::snap::{FixedMeter, Snap2, SnapTargets};
use std::{cell::RefCell, rc::Rc};

use guiraffe_components::menu::{ContextMenuExt, PopupMenu};
use guiraffe_components::{
    canvas::{
        Canvas, CanvasEvent, CanvasState, ItemKey, ItemKeyEvent, ItemKeyOutcome, ItemNavigation,
        VirtualItem,
    },
    controls::{
        GesturePreset, PressIntent, RelativeDrag, arrow_fine, is_fine, press_intent, wheel_fine,
        wheel_lines,
    },
};
use guiraffe_core::{
    AxisLock, FocusIndicator, GuiraffeTheme, Modifiers, ModifiersExt, Size, SurfaceKind,
    protocol::{Action, ActionError, Capabilities, Outcome, Source, names},
};
use guiraffe_geometry::{
    ViewTransform,
    axis::{Axis, ValueRange},
};
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Entity, EventEmitter, Focusable, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Render, Role,
    ScrollDelta, SharedString, Styled, Subscription, TestSupportExt, Window, div, point, px, quad,
    size,
};

use crate::plot::{Ink, PlotSurface};

/// One handle on a plot. Positions are world units: the plot's axis coordinates (x in the
/// [`Axis`]'s units, y in its [`ValueRange`]'s; on a log-frequency axis, the axis
/// coordinate, not hertz).
#[derive(Debug, Clone, PartialEq)]
pub struct PlotHandle {
    pub key: ItemKey,
    pub at: (f64, f64),
    pub label: SharedString,
    /// The value read out to assistive technology ("1.2 kHz, +3 dB").
    pub value: Option<SharedString>,
    /// `Slider` by default.
    pub role: Role,
    /// The handle's colour on the plot's surface ([`Ink::Accent`] by default).
    pub ink: Ink,
    /// Shown but inert: not hit, not dragged, not stepped.
    pub disabled: bool,
    /// The handle's size token; `None` takes the plot's ([`PlotHandlesState::set_size`]).
    pub size: Option<Size>,
    /// Filled (the default) or hollow (a ring: a curve-shape handle beside corner handles).
    pub style: HandleStyle,
    /// Shown beside the handle while it is hovered and not dragged.
    pub tooltip: Option<SharedString>,
    /// Constrain drags and arrow steps to one axis: [`AxisLock::LockY`] moves horizontally
    /// only, [`AxisLock::LockX`] vertically only.
    pub lock: AxisLock,
}

/// How a handle is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandleStyle {
    #[default]
    Filled,
    /// A ring in the handle's ink over the plot.
    Hollow,
}

impl PlotHandle {
    pub fn new(key: ItemKey, at: (f64, f64), label: impl Into<SharedString>) -> Self {
        Self {
            key,
            at,
            label: label.into(),
            value: None,
            role: Role::Slider,
            ink: Ink::Accent,
            disabled: false,
            size: None,
            style: HandleStyle::Filled,
            tooltip: None,
            lock: AxisLock::Unlocked,
        }
    }
    pub fn size(mut self, size: Size) -> Self {
        self.size = Some(size);
        self
    }
    pub fn style(mut self, style: HandleStyle) -> Self {
        self.style = style;
        self
    }
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    pub fn lock(mut self, lock: AxisLock) -> Self {
        self.lock = lock;
        self
    }
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
    pub fn ink(mut self, ink: Ink) -> Self {
        self.ink = ink;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// What the handles report. Positions are world units unless they say pixels.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PlotHandleEvent {
    /// The pointer moved onto another handle (or off every handle): a hover readout.
    Hover { key: Option<ItemKey> },
    /// A button went down, on the press frame: on a handle, or on the empty plot (`key:
    /// None`). Feedback that must not wait for the drag threshold starts here. Every `Press`
    /// ends in exactly one of: `Click`; `Begin`…`End` or `Cancel` (a left drag on an enabled
    /// handle); `AreaDrag` `Begin`…`End` or `Cancel` (any other drag); or `PressCancel`.
    Press {
        key: Option<ItemKey>,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: usize,
    },
    /// A button came up without the pointer moving past the drag threshold, on a handle or on
    /// the empty plot. A click on a handle may also report its meaning (`Reset`, `TypeValue`,
    /// `ContextMenu`) right after.
    Click {
        key: Option<ItemKey>,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: usize,
    },
    /// Escape (or a lost capture) ended a press before it became a click or a drag.
    PressCancel {
        key: Option<ItemKey>,
        position: Point<Pixels>,
        button: MouseButton,
    },
    /// Any drag that is not a handle drag: one that started on the empty plot (a marquee,
    /// adding a point; `key: None`), or with another button than the left (or on a disabled
    /// handle; `key` is the enabled handle pressed, if any). `Begin`, `Update`s, then `End`,
    /// or `Cancel` on Escape. Positions are local pixels.
    AreaDrag {
        key: Option<ItemKey>,
        phase: AreaDragPhase,
        start: Point<Pixels>,
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    },
    /// Keyboard or pointer focus moved to another handle (or none).
    Focus {
        key: Option<ItemKey>,
        source: Source,
    },
    /// A drag started: open an undo group. `secondary`: an Alt-drag of the secondary axis.
    Begin { key: ItemKey, secondary: bool },
    /// The handle's new position during a drag.
    Move {
        key: ItemKey,
        at: (f64, f64),
        fine: bool,
    },
    /// The secondary axis during an Alt-drag: the total offset since the drag began, in
    /// plain-drag pixels (up positive; a fine pixel counts a tenth). Map it to the value
    /// from the value at `Begin` (a Q of `q0 * 2^(offset / 100)`).
    Secondary {
        key: ItemKey,
        offset: f64,
        fine: bool,
    },
    /// The drag finished: close the undo group.
    End { key: ItemKey },
    /// Escape (or [`PlotHandlesState::cancel`]) during a drag: write `start` back (and the
    /// secondary value from `Begin`), or undo the group.
    Cancel { key: ItemKey, start: (f64, f64) },
    /// Ctrl-click or Alt-click: restore the handle's default.
    Reset { key: ItemKey },
    /// Double-click, Enter or the bus `activate`: open typed entry.
    TypeValue { key: ItemKey },
    /// The wheel over a handle, in lines (up positive).
    Wheel {
        key: ItemKey,
        lines: f32,
        fine: bool,
    },
    /// An arrow on the focused handle: `x`/`y` are -1, 0 or 1 (right and up positive).
    Step {
        key: ItemKey,
        x: i8,
        y: i8,
        fine: bool,
    },
    /// Right-click or the Menu key: `position` is local pixels (the handle's centre from the
    /// keyboard).
    ContextMenu {
        key: ItemKey,
        position: Point<Pixels>,
    },
}

/// The phase of an [`PlotHandleEvent::AreaDrag`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaDragPhase {
    Begin,
    Update,
    End,
    Cancel,
}

/// What a click on a handle does (pure; see [`handle_click`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleClick {
    /// Only focus the handle.
    Focus,
    Reset,
    TypeValue,
    ContextMenu,
}

/// Classify a released click on a handle under the unified policy: right button: the menu;
/// a double-click types; Ctrl- or Alt-click resets; anything else focuses.
pub fn handle_click(button: MouseButton, modifiers: &Modifiers, click_count: usize) -> HandleClick {
    match button {
        MouseButton::Right => HandleClick::ContextMenu,
        MouseButton::Left => {
            match press_intent(GesturePreset::Unified, modifiers, click_count, false) {
                PressIntent::TypeValue => HandleClick::TypeValue,
                PressIntent::Reset
                | PressIntent::Fine {
                    reset_on_click: true,
                } => HandleClick::Reset,
                _ => HandleClick::Focus,
            }
        }
        _ => HandleClick::Focus,
    }
}

/// What a key on the focused handle does (pure; see [`handle_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleKey {
    TypeValue,
    Step { x: i8, y: i8, fine: bool },
    ContextMenu,
}

/// The handle action for `key` (a GPUI key name) on a handle under `lock`, or `None` to let
/// the key go (canvas navigation, then the host). Arrows along a locked axis are let go.
/// `fine_lock`: every step is fine.
pub fn handle_key(
    key: &str,
    modifiers: &Modifiers,
    lock: AxisLock,
    fine_lock: bool,
) -> Option<HandleKey> {
    let step = |x: i8, y: i8| {
        let blocked = match lock {
            AxisLock::Unlocked => false,
            AxisLock::LockX => x != 0,
            AxisLock::LockY => y != 0,
        };
        (!blocked).then_some(HandleKey::Step {
            x,
            y,
            fine: fine_lock || arrow_fine(modifiers),
        })
    };
    match key {
        "enter" => Some(HandleKey::TypeValue),
        "menu" => Some(HandleKey::ContextMenu),
        "f10" if modifiers.shift => Some(HandleKey::ContextMenu),
        "left" => step(-1, 0),
        "right" => step(1, 0),
        "up" => step(0, 1),
        "down" => step(0, -1),
        _ => None,
    }
}

/// Keys of `handles` in Tab order: left to right by x, then top to bottom (larger world y
/// first), then by key. Writes into `out` (cleared first).
pub fn reading_order(handles: &[PlotHandle], out: &mut Vec<ItemKey>) {
    out.clear();
    out.extend(handles.iter().map(|h| h.key));
    let at = |k: ItemKey| {
        handles
            .iter()
            .find(|h| h.key == k)
            .map_or((0.0, 0.0), |h| h.at)
    };
    out.sort_by(|a, b| {
        let (pa, pb) = (at(*a), at(*b));
        pa.0.total_cmp(&pb.0)
            .then(pb.1.total_cmp(&pa.1))
            .then(a.cmp(b))
    });
}

/// The world-to-pixel mapping of a plot over `axis` (fitted to `fit_x` when given, see
/// [`PlotSurface::fit_x`]) and `range` across `width` × `height` pixels, as the surface paints
/// it.
pub fn plot_transform(
    axis: Axis,
    fit_x: Option<(f64, f64)>,
    range: Option<ValueRange>,
    width: f64,
    height: f64,
) -> ViewTransform {
    let bounds = guiraffe_gpui::Bounds::new(
        guiraffe_gpui::point(guiraffe_gpui::px(0.), guiraffe_gpui::px(0.)),
        guiraffe_gpui::size(
            guiraffe_gpui::px(width as f32),
            guiraffe_gpui::px(height as f32),
        ),
    );
    crate::plot::plot_context(
        crate::plot::fit_axis(axis, fit_x, width),
        range,
        bounds,
        false,
        1.0,
        0.0,
    )
    .transform()
}

/// One handle drag (pure): the shared [`RelativeDrag`] per axis over the visible plot, so a
/// fine change re-anchors without a jump and the handle stays inside the plot, or an
/// unclamped accumulator for the secondary axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandleDrag {
    snap: Snap2,
    pub key: ItemKey,
    /// The handle's world position when the drag began.
    pub start: (f64, f64),
    /// An Alt-drag of the secondary axis.
    pub secondary: bool,
    /// The coordinate a locked axis keeps ([`HandleDrag::with_lock`]).
    lock: AxisLock,
    /// Every step is fine, whatever is held ([`HandleDrag::with_fine_lock`]).
    fine_lock: bool,
    /// The press (pointer along each drag axis) and the travels there: a fine lock given
    /// before the first step restarts the drags from it.
    press: (f64, f64),
    travel0: (f64, f64),
    /// The pointer at the last step (along each drag axis), where a mid-drag fine change
    /// re-anchors.
    last: (f64, f64),
    x: RelativeDrag,
    y: RelativeDrag,
    sec: Accumulator,
    /// The world x and y at the plot's left/right and bottom/top edges.
    span: ((f64, f64), (f64, f64)),
    /// Pixels across and down.
    px: (f64, f64),
}

/// What a drag step reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragStep {
    Move { at: (f64, f64), fine: bool },
    Secondary { offset: f64, fine: bool },
}

impl HandleDrag {
    /// Begin dragging handle `key` (at world `start`) with the pointer at local `pointer`,
    /// `modifiers` held at the press, on a plot mapped by `view` (its `size` set).
    pub fn begin(
        key: ItemKey,
        start: (f64, f64),
        pointer: (f32, f32),
        modifiers: &Modifiers,
        view: &ViewTransform,
    ) -> Self {
        let (w, h) = (f64::from(view.size.0), f64::from(view.size.1));
        let x0 = view.to_world((0.0, 0.0));
        let x1 = view.to_world((view.size.0, view.size.1));
        // y: the world at the bottom edge (travel 0) and the top (travel 1).
        let span = ((x0.0, x1.0), (x1.1, x0.1));
        let secondary = matches!(
            press_intent(GesturePreset::Unified, modifiers, 1, false),
            PressIntent::Fine {
                reset_on_click: true
            }
        );
        let travel = |v: f64, (lo, hi): (f64, f64)| {
            let d = hi - lo;
            if d.abs() > f64::EPSILON && d.is_finite() {
                (v - lo) / d
            } else {
                0.5
            }
        };
        let (px, py) = (f64::from(pointer.0), -f64::from(pointer.1));
        let fine = Self::fine_for(secondary, modifiers);
        Self {
            key,
            start,
            secondary,
            snap: Snap2::default(),
            lock: AxisLock::Unlocked,
            fine_lock: false,
            press: (px, py),
            last: (px, py),
            travel0: (travel(start.0, span.0), travel(start.1, span.1)),
            x: RelativeDrag::new(px, travel(start.0, span.0), fine),
            y: RelativeDrag::new(py, travel(start.1, span.1), fine),
            sec: Accumulator::new(py, fine),
            span,
            px: (w.max(1.0), h.max(1.0)),
        }
    }

    /// Keep the locked coordinate at its start value (see [`PlotHandle::lock`]).
    pub fn with_lock(mut self, lock: AxisLock) -> Self {
        self.lock = lock;
        self
    }

    /// Make every step fine (a persistent fine mode), or let the modifiers decide again. A
    /// change mid-drag re-anchors at the next step, without a jump.
    pub fn with_fine_lock(mut self, fine: bool) -> Self {
        self.fine_lock = fine;
        // Not stepped yet: start the drags fine at the press, so the first step is fine too.
        let f = self.x.fine() || fine;
        self.x = RelativeDrag::new(self.press.0, self.travel0.0, f);
        self.y = RelativeDrag::new(self.press.1, self.travel0.1, f);
        self.sec = Accumulator::new(self.press.1, self.sec.fine || fine);
        self
    }

    /// See [`Self::with_fine_lock`], mid-drag: re-anchors at the last pointer, so the next
    /// step moves at the new speed from where the handle is.
    pub fn set_fine_lock(&mut self, fine: bool) {
        self.fine_lock = fine;
        // The held modifiers are unknown here: the next step re-anchors again if they make
        // it fine anyway.
        let (px, py) = self.last;
        self.x.travel_at(px, fine, 1.0 / self.px.0);
        self.y.travel_at(py, fine, 1.0 / self.px.1);
        self.sec.at(py, fine);
    }

    fn fine_for(secondary: bool, modifiers: &Modifiers) -> bool {
        if secondary {
            modifiers.shift
        } else {
            is_fine(modifiers)
        }
    }

    /// Snap the reported position without quantising accumulated pointer travel.
    pub fn with_snap(mut self, snap: Snap2) -> Self {
        self.snap = snap;
        self
    }

    /// The step for the pointer at local `pointer` with `modifiers` held now.
    pub fn update(&mut self, pointer: (f32, f32), modifiers: &Modifiers) -> DragStep {
        let fine = self.fine_lock || Self::fine_for(self.secondary, modifiers);
        let (px, py) = (f64::from(pointer.0), -f64::from(pointer.1));
        self.last = (px, py);
        if self.secondary {
            return DragStep::Secondary {
                offset: self.sec.at(py, fine),
                fine,
            };
        }
        let tx = self.x.travel_at(px, fine, 1.0 / self.px.0);
        let ty = self.y.travel_at(py, fine, 1.0 / self.px.1);
        let lerp = |t: f64, (lo, hi): (f64, f64)| lo + t * (hi - lo);
        let at = (lerp(tx, self.span.0), lerp(ty, self.span.1));
        let at = if self.snap.is_on() {
            let scale = |px: f64, (lo, hi): (f64, f64)| px / (hi - lo).abs().max(f64::EPSILON);
            let (x, y) = self.snap.snap(
                at,
                &FixedMeter::NONE,
                &SnapTargets::EMPTY,
                (scale(self.px.0, self.span.0), scale(self.px.1, self.span.1)),
                modifiers,
            );
            let bound = |v: f64, (lo, hi): (f64, f64)| v.max(lo.min(hi)).min(lo.max(hi));
            (bound(x.value, self.span.0), bound(y.value, self.span.1))
        } else {
            at
        };
        let at = match self.lock {
            AxisLock::Unlocked => at,
            AxisLock::LockX => (self.start.0, at.1),
            AxisLock::LockY => (at.0, self.start.1),
        };
        DragStep::Move { at, fine }
    }
}

/// An unclamped relative drag in pixels: a fine change re-anchors.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Accumulator {
    anchor: f64,
    base: f64,
    fine: bool,
}

impl Accumulator {
    fn new(pointer: f64, fine: bool) -> Self {
        Self {
            anchor: pointer,
            base: 0.0,
            fine,
        }
    }
    fn raw(&self, pointer: f64) -> f64 {
        let scale = if self.fine {
            guiraffe_components::controls::FINE_SCALE
        } else {
            1.0
        };
        let next = self.base + (pointer - self.anchor) * scale;
        if next.is_finite() { next } else { self.base }
    }
    fn at(&mut self, pointer: f64, fine: bool) -> f64 {
        if fine != self.fine {
            self.base = self.raw(pointer);
            self.anchor = pointer;
            self.fine = fine;
        }
        self.raw(pointer)
    }
}

/// Handle centres in local pixels, as last laid out: what hit testing, anchors and the
/// accessibility nodes read. Rebuilt only when the handles, the plot or the size change.
#[derive(Default)]
struct Layout {
    /// The canvas size the centres were computed for.
    size: (f32, f32),
    centres: Vec<Centre>,
}

/// One laid-out handle.
#[derive(Debug, Clone, Copy)]
struct Centre {
    key: ItemKey,
    at: Point<Pixels>,
    disabled: bool,
    /// The hit radius: half the handle's hover diameter.
    radius: f32,
}

impl Layout {
    fn hit(&self, p: Point<Pixels>) -> Option<ItemKey> {
        // Topmost (last painted) first, nearest within its radius.
        let mut best: Option<(ItemKey, f32)> = None;
        for c in self.centres.iter().rev() {
            if c.disabled {
                continue;
            }
            let (dx, dy) = (f32::from(p.x - c.at.x), f32::from(p.y - c.at.y));
            let d = (dx * dx + dy * dy).sqrt();
            if d <= c.radius && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((c.key, d));
            }
        }
        best.map(|(k, _)| k)
    }
    fn centre(&self, key: ItemKey) -> Option<Point<Pixels>> {
        self.centres.iter().find(|c| c.key == key).map(|c| c.at)
    }
}

/// Pixels of a pixel-precise wheel per wheel line, by default.
pub const DEFAULT_WHEEL_LINE_PX: f32 = 20.0;

/// Native menu builder. The key is absent over empty plot space.
pub type HandleMenu =
    Rc<dyn Fn(Option<ItemKey>, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// The handles' state and view. See the [module docs](self).
pub struct PlotHandlesState {
    snap: Snap2,
    min_hit: f32,
    menu: Option<HandleMenu>,
    canvas: Entity<CanvasState<ItemKey>>,
    handles: Vec<PlotHandle>,
    axis: Axis,
    fit_x: Option<(f64, f64)>,
    range: Option<ValueRange>,
    surface: SurfaceKind,
    size: Size,
    layout: Rc<RefCell<Layout>>,
    order: Vec<ItemKey>,
    drag: Option<HandleDrag>,
    /// The area drag in progress, with the enabled handle it started on, if any.
    area_drag: Option<Option<ItemKey>>,
    fine_lock: bool,
    wheel_line_px: f32,
    _subscription: Subscription,
    /// Keyboard focus entering the plot focuses a handle (made at the first render).
    focus_in: Option<Subscription>,
}

impl EventEmitter<PlotHandleEvent> for PlotHandlesState {}

impl Focusable for PlotHandlesState {
    fn focus_handle(&self, cx: &App) -> guiraffe_gpui::FocusHandle {
        self.canvas.read(cx).focus_handle(cx)
    }
}

impl PlotHandlesState {
    /// Handles over `plot` (its axes and surface are copied; call [`Self::set_plot`] when
    /// they change).
    pub fn new(plot: &PlotSurface, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let canvas = CanvasState::<ItemKey>::new(cx);
            let weak = cx.weak_entity();
            canvas.update(cx, |c, _| {
                c.set_item_navigation(ItemNavigation::Tab);
                c.set_focus_indicator(FocusIndicator::Never);
                // Home/End are the host's (a value's minimum and maximum).
                c.set_jump_keys(false);
                let w = weak.clone();
                c.on_item_key(move |key, e, _, cx| {
                    w.update(cx, |this, cx| this.item_key(key, e, cx))
                        .unwrap_or(ItemKeyOutcome::Unhandled)
                });
                let w = weak.clone();
                c.on_item_action(move |key, action, _, _, cx| item_action(&w, key, action, cx));
            });
            let subscription = cx.subscribe(&canvas, |this, _, e, cx| this.canvas_event(e, cx));
            Self {
                canvas,
                snap: Snap2::default(),
                min_hit: 0.,
                menu: None,
                handles: Vec::new(),
                axis: plot.axis,
                fit_x: plot.fit_x,
                range: plot.range,
                surface: plot.surface,
                size: Size::Md,
                layout: Rc::default(),
                order: Vec::new(),
                drag: None,
                area_drag: None,
                fine_lock: false,
                wheel_line_px: DEFAULT_WHEEL_LINE_PX,
                _subscription: subscription,
                focus_in: None,
            }
        })
    }

    /// Replace the handles (the host owns their positions: write them back here on every
    /// `Move`). Notifies only on a change.
    pub fn set_handles(
        &mut self,
        handles: impl IntoIterator<Item = PlotHandle>,
        cx: &mut Context<Self>,
    ) {
        let next: Vec<PlotHandle> = handles.into_iter().collect();
        if next == self.handles {
            return;
        }
        self.handles = next;
        self.relayout(cx);
    }

    pub fn handles(&self) -> &[PlotHandle] {
        &self.handles
    }

    /// Take `plot`'s axes and surface (after a zoom or pan). Notifies only on a change.
    pub fn set_plot(&mut self, plot: &PlotSurface, cx: &mut Context<Self>) {
        if (plot.axis, plot.fit_x, plot.range, plot.surface)
            == (self.axis, self.fit_x, self.range, self.surface)
        {
            return;
        }
        self.axis = plot.axis;
        self.fit_x = plot.fit_x;
        self.range = plot.range;
        self.surface = plot.surface;
        self.relayout(cx);
    }

    /// The handles' size token ([`Size::handle`], [`Size::handle_hover`]); `Md` by default.
    pub fn set_size(&mut self, size: Size, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            self.relayout(cx);
        }
    }

    /// Build a native context menu on right press, before the click event.
    /// The menu participates in the enclosing overlay stack.
    pub fn set_context_menu(&mut self, menu: Option<HandleMenu>, cx: &mut Context<Self>) {
        self.menu = menu;
        cx.notify();
    }

    /// Grid for subsequent drags, in plot units. Use Snap::every on either axis.
    /// Each axis honours its live bypass modifier. No meter or targets are supplied.
    pub fn set_snap(&mut self, snap: Snap2) {
        self.snap = snap;
    }

    /// Minimum pointer and accessibility diameter in logical pixels. Zero restores
    /// the size token. The marker and tooltip keep their painted size.
    pub fn set_min_hit_diameter(&mut self, diameter: f32, cx: &mut Context<Self>) {
        let diameter = if diameter.is_finite() {
            diameter.max(0.)
        } else {
            0.
        };
        if self.min_hit != diameter {
            self.min_hit = diameter;
            self.relayout(cx);
        }
    }

    /// A persistent fine mode (a "Fine drag" toggle): drags, wheel and arrow steps are all
    /// fine, as with Shift held. Applies to a drag in progress at its next step.
    pub fn set_fine(&mut self, fine: bool, cx: &mut Context<Self>) {
        if self.fine_lock != fine {
            self.fine_lock = fine;
            if let Some(drag) = self.drag.as_mut() {
                drag.set_fine_lock(fine);
            }
            cx.notify();
        }
    }

    pub fn fine(&self) -> bool {
        self.fine_lock
    }

    /// Pixels of a pixel-precise wheel (a touchpad) per wheel line in
    /// [`PlotHandleEvent::Wheel`] ([`DEFAULT_WHEEL_LINE_PX`] by default). Clamped to at least 1.
    pub fn set_wheel_line_px(&mut self, px: f32) {
        debug_assert!(px.is_finite() && px > 0.0, "wheel line px {px}");
        self.wheel_line_px = if px.is_finite() {
            px.max(1.0)
        } else {
            DEFAULT_WHEEL_LINE_PX
        };
    }

    /// The handle's centre in local pixels (relative to the plot's top-left), as last laid
    /// out: where to anchor its popover ([`Popover::anchor_point`](guiraffe_components::popover::Popover::anchor_point)).
    pub fn anchor(&self, key: ItemKey) -> Option<Point<Pixels>> {
        self.layout.borrow().centre(key)
    }

    /// The focused handle.
    pub fn focused(&self, cx: &App) -> Option<ItemKey> {
        self.canvas.read(cx).focused_item()
    }

    /// Focus handle `key` (or none), as from the keyboard: it shows the ring once the plot
    /// has keyboard focus.
    pub fn focus(&mut self, key: Option<ItemKey>, cx: &mut Context<Self>) {
        self.canvas
            .update(cx, |c, cx| c.focus_item(key, Source::Host, cx));
    }

    /// The handle GUIraffe draws the focus ring around: the focused handle while the plot
    /// has focus and the last input was the keyboard (focus-visible), else none.
    pub fn focus_ring(&self, window: &Window, cx: &App) -> Option<ItemKey> {
        let canvas = self.canvas.read(cx);
        let visible = FocusIndicator::Keyboard.visible(
            canvas.focus_handle(cx).is_focused(window),
            window.last_input_was_keyboard(),
        );
        canvas.focused_item().filter(|_| visible)
    }

    /// The hovered handle.
    pub fn hovered(&self, cx: &App) -> Option<ItemKey> {
        self.canvas.read(cx).hovered()
    }

    /// The drag in progress.
    pub fn drag(&self) -> Option<HandleDrag> {
        self.drag
    }

    /// Cancel a drag in progress (emits [`PlotHandleEvent::Cancel`]).
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.canvas.update(cx, |c, cx| c.cancel(cx));
    }

    /// Register the plot on the action bus at `path`, each handle at `<path>/<key>`.
    pub fn register(&mut self, path: impl Into<SharedString>, cx: &mut Context<Self>) {
        let path = path.into();
        self.canvas.update(cx, |c, _| c.register(path));
    }

    /// The canvas underneath (for tests and bus registration details).
    pub fn canvas(&self) -> &Entity<CanvasState<ItemKey>> {
        &self.canvas
    }

    fn view(&self, width: f32, height: f32) -> ViewTransform {
        plot_transform(
            self.axis,
            self.fit_x,
            self.range,
            f64::from(width),
            f64::from(height),
        )
    }

    /// Recompute centres at the last laid-out size, then the virtual items and Tab order.
    fn relayout(&mut self, cx: &mut Context<Self>) {
        let (w, h) = self.layout.borrow().size;
        self.layout_at(w, h);
        self.sync_items(cx);
        cx.notify();
    }

    fn layout_at(&self, w: f32, h: f32) {
        let view = self.view(w, h);
        let mut layout = self.layout.borrow_mut();
        layout.size = (w, h);
        layout.centres.clear();
        let size = self.size;
        layout.centres.extend(self.handles.iter().map(|hd| {
            let (x, y) = view.to_local(hd.at);
            Centre {
                key: hd.key,
                at: point(px(x), px(y)),
                disabled: hd.disabled,
                radius: hd.size.unwrap_or(size).handle_hover().max(self.min_hit) / 2.0,
            }
        }));
    }

    fn sync_items(&mut self, cx: &mut Context<Self>) {
        reading_order(&self.handles, &mut self.order);
        let items: Vec<VirtualItem> = {
            let layout = self.layout.borrow();
            self.order
                .iter()
                .filter_map(|k| self.handles.iter().find(|h| h.key == *k))
                .map(|h| {
                    let c = layout.centre(h.key).unwrap_or_default();
                    let side = px(h.size.unwrap_or(self.size).handle_hover().max(self.min_hit));
                    let bounds = Bounds::new(c - point(side / 2., side / 2.), size(side, side));
                    let mut item = VirtualItem::new(h.key, bounds, h.role, h.label.clone())
                        .disabled(h.disabled)
                        .capabilities(Capabilities::ACTIVATE);
                    item.value = h.value.clone();
                    item
                })
                .collect()
        };
        self.canvas.update(cx, |c, cx| c.set_items(items, cx));
    }

    fn handle(&self, key: ItemKey) -> Option<&PlotHandle> {
        self.handles.iter().find(|h| h.key == key)
    }

    fn enabled(&self, key: ItemKey) -> bool {
        self.handle(key).is_some_and(|h| !h.disabled)
    }

    fn canvas_event(&mut self, e: &CanvasEvent<ItemKey>, cx: &mut Context<Self>) {
        match e {
            CanvasEvent::Hover(change) => {
                cx.emit(PlotHandleEvent::Hover {
                    key: change.entered,
                });
                cx.notify();
            }
            CanvasEvent::Press(p) => {
                cx.emit(PlotHandleEvent::Press {
                    key: p.item.filter(|k| self.enabled(*k)),
                    position: p.position,
                    button: p.button,
                    modifiers: p.modifiers,
                    click_count: p.click_count,
                });
            }
            CanvasEvent::HoverMove { .. } => {}
            CanvasEvent::FocusItem { key, source } => {
                cx.emit(PlotHandleEvent::Focus {
                    key: *key,
                    source: *source,
                });
                cx.notify();
            }
            CanvasEvent::Click(c) => {
                let key = c.item.filter(|k| self.enabled(*k));
                cx.emit(PlotHandleEvent::Click {
                    key,
                    position: c.position,
                    button: c.button,
                    modifiers: c.modifiers,
                    click_count: c.click_count,
                });
                let Some(key) = key else {
                    return;
                };
                self.focus_from_pointer(key, cx);
                let event = match handle_click(c.button, &c.modifiers, c.click_count) {
                    HandleClick::Focus => return,
                    HandleClick::Reset => PlotHandleEvent::Reset { key },
                    HandleClick::TypeValue => PlotHandleEvent::TypeValue { key },
                    HandleClick::ContextMenu => PlotHandleEvent::ContextMenu {
                        key,
                        position: c.position,
                    },
                };
                cx.emit(event);
            }
            CanvasEvent::DragBegin(d) => {
                // A left drag on an enabled handle moves it; every other drag is an area drag,
                // so its press still ends in a terminal event.
                let handle = d
                    .item
                    .filter(|k| self.enabled(*k) && d.button == MouseButton::Left)
                    .and_then(|k| self.handle(k).map(|h| (k, h.at, h.lock)));
                let Some((key, start, lock)) = handle else {
                    self.area_drag = Some(d.item.filter(|k| self.enabled(*k)));
                    self.emit_area(AreaDragPhase::Begin, d, cx);
                    return;
                };
                self.focus_from_pointer(key, cx);
                let (w, h) = self.layout.borrow().size;
                let mut drag = HandleDrag::begin(
                    key,
                    start,
                    (f32::from(d.start.x), f32::from(d.start.y)),
                    &d.start_modifiers,
                    &self.view(w, h),
                )
                .with_snap(self.snap)
                .with_lock(lock)
                .with_fine_lock(self.fine_lock);
                cx.emit(PlotHandleEvent::Begin {
                    key,
                    secondary: drag.secondary,
                });
                let step = drag.update(
                    (f32::from(d.position.x), f32::from(d.position.y)),
                    &d.modifiers,
                );
                self.drag = Some(drag);
                self.emit_step(key, step, cx);
                cx.notify();
            }
            CanvasEvent::DragUpdate(d) => {
                if self.area_drag.is_some() {
                    self.emit_area(AreaDragPhase::Update, d, cx);
                    return;
                }
                let Some(drag) = self.drag.as_mut() else {
                    return;
                };
                let key = drag.key;
                let step = drag.update(
                    (f32::from(d.position.x), f32::from(d.position.y)),
                    &d.modifiers,
                );
                self.emit_step(key, step, cx);
            }
            CanvasEvent::DragEnd(d) => {
                if self.area_drag.is_some() {
                    self.emit_area(AreaDragPhase::End, d, cx);
                    self.area_drag = None;
                }
                if let Some(drag) = self.drag.take() {
                    cx.emit(PlotHandleEvent::End { key: drag.key });
                    cx.notify();
                }
            }
            CanvasEvent::DragCancel(d) => {
                if self.area_drag.is_some() {
                    self.emit_area(AreaDragPhase::Cancel, d, cx);
                    self.area_drag = None;
                }
                if let Some(drag) = self.drag.take() {
                    cx.emit(PlotHandleEvent::Cancel {
                        key: drag.key,
                        start: drag.start,
                    });
                    cx.notify();
                }
            }
            CanvasEvent::PressCancel(p) => {
                cx.emit(PlotHandleEvent::PressCancel {
                    key: p.item.filter(|k| self.enabled(*k)),
                    position: p.position,
                    button: p.button,
                });
            }
            _ => {}
        }
    }

    fn emit_area(
        &self,
        phase: AreaDragPhase,
        d: &guiraffe_components::gesture::Drag<ItemKey>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PlotHandleEvent::AreaDrag {
            key: self.area_drag.flatten(),
            phase,
            start: d.start,
            position: d.position,
            button: d.button,
            modifiers: d.modifiers,
        });
    }

    fn emit_step(&self, key: ItemKey, step: DragStep, cx: &mut Context<Self>) {
        cx.emit(match step {
            DragStep::Move { at, fine } => PlotHandleEvent::Move { key, at, fine },
            DragStep::Secondary { offset, fine } => {
                PlotHandleEvent::Secondary { key, offset, fine }
            }
        });
    }

    fn focus_from_pointer(&mut self, key: ItemKey, cx: &mut Context<Self>) {
        self.canvas
            .update(cx, |c, cx| c.focus_item(Some(key), Source::Pointer, cx));
    }

    fn item_key(
        &mut self,
        key: ItemKey,
        e: &ItemKeyEvent,
        cx: &mut Context<Self>,
    ) -> ItemKeyOutcome {
        let Some(lock) = self.handle(key).filter(|h| !h.disabled).map(|h| h.lock) else {
            return ItemKeyOutcome::Unhandled;
        };
        let Some(action) = handle_key(e.key, &e.modifiers, lock, self.fine_lock) else {
            return ItemKeyOutcome::Unhandled;
        };
        cx.emit(match action {
            HandleKey::TypeValue => PlotHandleEvent::TypeValue { key },
            HandleKey::Step { x, y, fine } => PlotHandleEvent::Step { key, x, y, fine },
            HandleKey::ContextMenu => PlotHandleEvent::ContextMenu {
                key,
                position: self.anchor(key).unwrap_or_default(),
            },
        });
        ItemKeyOutcome::Handled
    }

    fn wheel(
        &mut self,
        position: Point<Pixels>,
        delta: ScrollDelta,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = self.layout.borrow().hit(position) else {
            return false;
        };
        let (dx, dy) = match delta {
            ScrollDelta::Lines(d) => (d.x, d.y),
            ScrollDelta::Pixels(d) => (
                f32::from(d.x) / self.wheel_line_px,
                f32::from(d.y) / self.wheel_line_px,
            ),
        };
        let preset = GesturePreset::Unified;
        let lines = wheel_lines(preset, &modifiers, dx, dy);
        if lines == 0.0 {
            return false;
        }
        cx.emit(PlotHandleEvent::Wheel {
            key,
            lines,
            fine: self.fine_lock || wheel_fine(preset, &modifiers),
        });
        true
    }
}

fn item_action(
    this: &guiraffe_gpui::WeakEntity<PlotHandlesState>,
    key: ItemKey,
    action: &Action,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    if action.name.as_ref() != names::ACTIVATE {
        return Err(ActionError::Unsupported);
    }
    this.update(cx, |_, cx| cx.emit(PlotHandleEvent::TypeValue { key }))
        .map_err(|_| ActionError::UnknownTarget)?;
    Ok(Outcome::EMPTY)
}

/// What one frame paints per handle.
struct Mark {
    at: (f64, f64),
    colour: Hsla,
    disabled: bool,
    /// Hovered or dragged: the hover ring.
    hot: bool,
    /// Focused while focus is visible: the focus ring.
    ring: bool,
    size: Size,
    hollow: bool,
}

impl Render for PlotHandlesState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_in.is_none() {
            let handle = self.canvas.read(cx).focus_handle(cx);
            // Tab into the plot lands on a handle (the first in order, or the one focused
            // before), not on the plot with nothing focused.
            self.focus_in = Some(cx.on_focus_in(&handle, window, |this, window, cx| {
                if this.focused(cx).is_none() && window.last_input_was_keyboard() {
                    let first = this.order.first().copied();
                    this.canvas
                        .update(cx, |c, cx| c.focus_item(first, Source::Keyboard, cx));
                }
            }));
        }
        let theme = GuiraffeTheme::global(cx).clone();
        let canvas = self.canvas.read(cx);
        let hovered = canvas.hovered();
        let ringed = self.focus_ring(window, cx);
        let dragging = self.drag.map(|d| d.key);
        let marks: Rc<[Mark]> = self
            .handles
            .iter()
            .map(|h| Mark {
                at: h.at,
                colour: h.ink.resolve_hsla(&theme, self.surface),
                disabled: h.disabled,
                hot: !h.disabled && (hovered == Some(h.key) || dragging == Some(h.key)),
                ring: ringed == Some(h.key),
                size: h.size.unwrap_or(self.size),
                hollow: h.style == HandleStyle::Hollow,
            })
            .collect();
        let (axis, fit_x, range, surface) = (self.axis, self.fit_x, self.range, self.surface);
        let layout = self.layout.clone();
        let hit_layout = self.layout.clone();
        let weak = cx.weak_entity();
        let ring = theme.focus_ring().to_hsla();
        let edge = theme.surfaces().of(surface).to_hsla();
        let dimmed = theme.surfaces().dimmed.to_hsla();
        let this = cx.weak_entity();
        // The hovered handle's tooltip, above it, while nothing is dragged.
        let tooltip = hovered
            .filter(|_| self.drag.is_none())
            .and_then(|k| {
                let h = self.handle(k)?;
                let text = h.tooltip.clone()?;
                let at = self.anchor(k)?;
                let lift = h.size.unwrap_or(self.size).handle_hover() / 2.0;
                Some((canvas.bounds().origin + at - point(px(0.), px(lift)), text))
            })
            .map(|(at, text)| {
                guiraffe_gpui::deferred(
                    guiraffe_gpui::anchored()
                        .position(at)
                        .anchor(guiraffe_gpui::Anchor::BottomLeft)
                        .snap_to_window()
                        .child(div().id("plot-handle-tooltip").test_support().child(
                            guiraffe_components::tooltip::Tooltip::new(text).build(window, cx),
                        )),
                )
                .with_priority(1)
            });
        let plot = div()
            .relative()
            .size_full()
            .on_scroll(move |e, _, cx| {
                let origin = this
                    .upgrade()
                    .map(|s| s.read(cx).canvas.read(cx).bounds().origin)
                    .unwrap_or_default();
                let used = this
                    .update(cx, |s, cx| {
                        s.wheel(e.position - origin, e.delta, e.modifiers.to_modifiers(), cx)
                    })
                    .unwrap_or(false);
                if used {
                    cx.stop_propagation();
                }
            })
            .child(
                // A resize moves every centre: update hit testing now, the accessibility
                // nodes after this frame.
                guiraffe_gpui::canvas(
                    move |bounds, _, cx| {
                        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        if layout.borrow().size != (w, h) {
                            if let Some(s) = weak.upgrade() {
                                s.read(cx).layout_at(w, h);
                            }
                            cx.defer(move |cx| {
                                weak.update(cx, |s, cx| s.sync_items(cx)).ok();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                Canvas::new("plot-handles", &self.canvas, cx)
                    .size_full()
                    .hit_test(move |p| hit_layout.borrow().hit(p))
                    .cursor(|item, dragging| match (item, dragging) {
                        (_, true) => CursorStyle::ClosedHand,
                        (Some(_), false) => CursorStyle::OpenHand,
                        (None, false) => CursorStyle::Arrow,
                    })
                    .paint(move |p| {
                        let bounds = p.bounds();
                        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        let view = plot_transform(axis, fit_x, range, f64::from(w), f64::from(h));
                        for m in marks.iter() {
                            let (rest, hover) = (m.size.handle(), m.size.handle_hover());
                            let (x, y) = view.to_local(m.at);
                            let c = bounds.origin + point(px(x), px(y));
                            let disc = |d: f32| {
                                Bounds::new(c - point(px(d / 2.), px(d / 2.)), size(px(d), px(d)))
                            };
                            if m.hot {
                                let mut halo = m.colour;
                                halo.a *= 0.3;
                                p.paint_quad(quad(
                                    disc(hover),
                                    px(hover / 2.),
                                    halo,
                                    px(0.),
                                    halo,
                                    Default::default(),
                                ));
                            }
                            let ink = if m.disabled { dimmed } else { m.colour };
                            let (fill, border) = if m.hollow {
                                (guiraffe_gpui::transparent_black(), ink)
                            } else {
                                (ink, edge)
                            };
                            p.paint_quad(quad(
                                disc(rest),
                                px(rest / 2.),
                                fill,
                                px(if m.hollow { 2. } else { 1.5 }),
                                border,
                                Default::default(),
                            ));
                            if m.ring {
                                let d = hover + 4.0;
                                p.paint_quad(quad(
                                    disc(d),
                                    px(d / 2.),
                                    guiraffe_gpui::transparent_black(),
                                    px(2.),
                                    ring,
                                    Default::default(),
                                ));
                            }
                        }
                    }),
            )
            .children(tooltip);
        let Some(menu) = self.menu.clone() else {
            return plot.into_any_element();
        };
        let canvas = self.canvas.clone();
        let layout = self.layout.clone();
        plot.context_menu(move |popup, window, cx| {
            let at = window.mouse_position() - canvas.read(cx).bounds().origin;
            let key = layout.borrow().hit(at);
            menu(key, popup, window, cx)
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(shift: bool, alt: bool, control: bool) -> Modifiers {
        Modifiers {
            shift,
            alt,
            control,
            ..Modifiers::default()
        }
    }

    #[test]
    fn clicks_follow_the_unified_policy() {
        let l = MouseButton::Left;
        assert_eq!(
            handle_click(l, &mods(false, false, false), 1),
            HandleClick::Focus
        );
        assert_eq!(
            handle_click(l, &mods(true, false, false), 1),
            HandleClick::Focus
        );
        assert_eq!(
            handle_click(l, &mods(false, true, false), 1),
            HandleClick::Reset
        );
        assert_eq!(
            handle_click(l, &mods(false, false, true), 1),
            HandleClick::Reset
        );
        assert_eq!(
            handle_click(l, &mods(false, false, true), 2),
            HandleClick::TypeValue
        );
        assert_eq!(
            handle_click(l, &mods(false, false, false), 2),
            HandleClick::TypeValue
        );
        assert_eq!(
            handle_click(MouseButton::Right, &mods(false, false, false), 1),
            HandleClick::ContextMenu
        );
        assert_eq!(
            handle_click(MouseButton::Middle, &mods(false, false, false), 1),
            HandleClick::Focus
        );
    }

    #[test]
    fn keys_type_step_and_open_the_menu() {
        let none = mods(false, false, false);
        let shift = mods(true, false, false);
        assert_eq!(
            handle_key("enter", &none, AxisLock::Unlocked, false),
            Some(HandleKey::TypeValue)
        );
        assert_eq!(
            handle_key("menu", &none, AxisLock::Unlocked, false),
            Some(HandleKey::ContextMenu)
        );
        assert_eq!(
            handle_key("f10", &shift, AxisLock::Unlocked, false),
            Some(HandleKey::ContextMenu)
        );
        assert_eq!(handle_key("f10", &none, AxisLock::Unlocked, false), None);
        assert_eq!(
            handle_key("up", &shift, AxisLock::Unlocked, false),
            Some(HandleKey::Step {
                x: 0,
                y: 1,
                fine: true
            })
        );
        assert_eq!(
            handle_key("left", &none, AxisLock::Unlocked, false),
            Some(HandleKey::Step {
                x: -1,
                y: 0,
                fine: false
            })
        );
        assert_eq!(
            handle_key("tab", &none, AxisLock::Unlocked, false),
            None,
            "navigation is the canvas's"
        );
        assert_eq!(
            handle_key("home", &none, AxisLock::Unlocked, false),
            None,
            "the host's"
        );
        // A horizontal-only handle lets vertical arrows go; a fine lock makes steps fine.
        assert_eq!(handle_key("up", &none, AxisLock::LockY, false), None);
        assert_eq!(
            handle_key("right", &none, AxisLock::LockY, true),
            Some(HandleKey::Step {
                x: 1,
                y: 0,
                fine: true
            })
        );
        assert_eq!(handle_key("left", &none, AxisLock::LockX, false), None);
    }

    #[test]
    fn reading_order_is_by_x_then_top_down() {
        let hs = [
            PlotHandle::new(1, (5.0, 0.0), "a"),
            PlotHandle::new(2, (1.0, 0.0), "b"),
            PlotHandle::new(3, (5.0, 9.0), "c"),
            PlotHandle::new(4, (f64::NAN, 0.0), "d"),
        ];
        let mut out = vec![99];
        reading_order(&hs, &mut out);
        assert_eq!(out, [2, 3, 1, 4], "NaN sorts last, nothing panics");
    }

    #[test]
    fn the_secondary_accumulator_re_anchors_without_a_jump() {
        let mut a = Accumulator::new(0.0, false);
        assert_eq!(a.at(10.0, false), 10.0);
        assert_eq!(a.at(10.0, true), 10.0, "no jump on the switch");
        assert!((a.at(20.0, true) - 11.0).abs() < 1e-12);
        assert!((a.at(20.0, false) - 11.0).abs() < 1e-12);
        assert!((a.at(30.0, false) - 21.0).abs() < 1e-12);
        assert_eq!(a.at(f64::NAN, false), 11.0, "NaN keeps the base");
    }

    #[test]
    fn a_degenerate_plot_starts_mid_way_and_alt_picks_the_secondary_axis() {
        let view = ViewTransform::new((0.0, 0.0), (1.0, 1.0), (0.0, 0.0));
        let mut d = HandleDrag::begin(7, (3.0, 4.0), (0.0, 0.0), &mods(false, true, false), &view);
        assert!(d.secondary);
        assert_eq!(
            d.update((0.0, -5.0), &mods(false, true, false)),
            DragStep::Secondary {
                offset: 5.0,
                fine: false
            }
        );
        let mut d = HandleDrag::begin(7, (3.0, 4.0), (0.0, 0.0), &mods(false, false, false), &view);
        assert!(!d.secondary);
        match d.update((1.0e9, 1.0e9), &mods(false, false, false)) {
            DragStep::Move { at, .. } => assert!(at.0.is_finite() && at.1.is_finite()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn locks_keep_one_coordinate_and_the_fine_lock_slows_the_drag() {
        let view = ViewTransform::new((0.0, 10.0), (2.0, -10.0), (200.0, 100.0));
        let none = mods(false, false, false);
        let mut d = HandleDrag::begin(1, (25.0, 5.0), (50.0, 50.0), &none, &view)
            .with_lock(AxisLock::LockY);
        match d.update((90.0, 10.0), &none) {
            DragStep::Move { at, .. } => {
                assert!((at.0 - 45.0).abs() < 1e-9 && at.1 == 5.0, "{at:?}")
            }
            other => panic!("{other:?}"),
        }
        let mut d = HandleDrag::begin(1, (25.0, 5.0), (50.0, 50.0), &none, &view)
            .with_lock(AxisLock::LockX)
            .with_fine_lock(true);
        match d.update((90.0, 30.0), &none) {
            DragStep::Move { at, fine } => {
                assert!(fine);
                assert!(at.0 == 25.0 && (at.1 - 5.2).abs() < 1e-9, "{at:?}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hits_pick_the_nearest_enabled_handle_within_the_radius() {
        let layout = Layout {
            size: (100.0, 100.0),
            centres: [
                (1, 10.0, 10.0, false),
                (2, 16.0, 10.0, false),
                (3, 50.0, 50.0, true),
            ]
            .into_iter()
            .map(|(key, x, y, disabled)| Centre {
                key,
                at: point(px(x), px(y)),
                disabled,
                radius: 8.0,
            })
            .collect(),
        };
        assert_eq!(layout.hit(point(px(14.0), px(10.0))), Some(2));
        assert_eq!(layout.hit(point(px(11.0), px(10.0))), Some(1));
        assert_eq!(layout.hit(point(px(50.0), px(50.0))), None, "disabled");
        assert_eq!(layout.hit(point(px(90.0), px(90.0))), None);
    }
}
