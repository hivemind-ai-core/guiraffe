//! Curve editor: a sampled polyline of a [`Curve`] over the shared [`Axis`] (time) and a value
//! range, with draggable keys. Pure mapping (`ValueRange`, `pick_key`) is split out and tested.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ModifiersChangedEvent, MouseButton, ParentElement, PathBuilder, Pixels, Render, Role, Styled,
    TestSupportExt, Window, canvas, div, point, prelude::*, px,
};
use guiraffe_components::gesture::{GestureExt, GestureStep, Gestures};
use guiraffe_core::{ColorName, GuiraffeTheme, Modifiers, ModifiersExt, Variant};

use crate::{axis::Axis, curves::Curve};
use guiraffe_components::hit::HitTest;
use guiraffe_geometry::{
    Point as PxPoint,
    axis::ValueRange,
    spatial::{GRAB_EDGE, GRAB_HANDLE, pick_nearest},
};

// Include the same margin as key picking so partially visible handles do not pop.
fn visible_key_indices(keys: &[crate::Key], axis: Axis) -> std::ops::Range<usize> {
    let margin = KEY_GRAB * axis.scale;
    keys.partition_point(|key| key.t < axis.start - margin)
        ..keys.partition_point(|key| key.t <= axis.end() + margin)
}

/// Vertical value mapping: `hi` at y = 0, `lo` at y = height.
/// A regular snap grid for breakpoint edits, in curve units: `time` in axis units and
/// `value` in value units (not value-axis coordinates). A `None` step leaves that
/// coordinate free. Steps that are not finite and positive count as `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CurveSnapGrid {
    pub time: Option<f64>,
    pub value: Option<f64>,
}

impl CurveSnapGrid {
    pub fn new(time: Option<f64>, value: Option<f64>) -> Self {
        Self { time, value }
    }

    /// `(t, v)` rounded to the nearest multiple of each step.
    pub fn snap(&self, t: f64, v: f64) -> (f64, f64) {
        (round_to(t, self.time), round_to(v, self.value))
    }
}

fn round_to(x: f64, step: Option<f64>) -> f64 {
    match step.filter(|s| s.is_finite() && *s > 0.0) {
        Some(s) => {
            let r = (x / s).round() * s;
            if r.is_finite() { r } else { x }
        }
        None => x,
    }
}

/// How [`CurveView`] snaps breakpoint moves and inserts while editing.
#[derive(Clone, Default)]
pub enum CurveSnap {
    /// No snapping (the default).
    #[default]
    Off,
    /// A regular grid.
    Grid(CurveSnapGrid),
    /// A host grid: maps the pointer's `(time, value)` to the snapped `(time, value)`.
    /// Non-finite results are ignored (the point stays unsnapped).
    Custom(Rc<dyn Fn(f64, f64) -> (f64, f64)>),
}

impl CurveSnap {
    /// A host snap function.
    pub fn custom(f: impl Fn(f64, f64) -> (f64, f64) + 'static) -> Self {
        Self::Custom(Rc::new(f))
    }

    /// `(t, v)` snapped; unchanged when off or when a custom snap returns non-finite values.
    pub fn apply(&self, t: f64, v: f64) -> (f64, f64) {
        let out = match self {
            Self::Off => (t, v),
            Self::Grid(grid) => grid.snap(t, v),
            Self::Custom(f) => f(t, v),
        };
        if out.0.is_finite() && out.1.is_finite() {
            out
        } else {
            (t, v)
        }
    }
}

impl std::fmt::Debug for CurveSnap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::Grid(g) => f.debug_tuple("Grid").field(g).finish(),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

/// The modifier held to bypass [`CurveSnap`] during a drag (Shift by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapBypass {
    #[default]
    Shift,
    Alt,
    Control,
    /// Cmd on macOS, Super elsewhere.
    Platform,
    /// Snapping cannot be bypassed.
    Never,
}

impl SnapBypass {
    /// Whether `modifiers` hold this bypass.
    pub fn held(self, modifiers: &Modifiers) -> bool {
        match self {
            Self::Shift => modifiers.shift,
            Self::Alt => modifiers.alt,
            Self::Control => modifiers.control,
            Self::Platform => modifiers.platform,
            Self::Never => false,
        }
    }
}

/// What a point on a [`CurveView`] is over (see [`CurveView::hit_at`]). Curves and keys are
/// indices into [`CurveView::curves`] and each curve's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveHit {
    Key {
        curve: usize,
        key: usize,
    },
    /// A tangent handle of the selected key; `incoming` is the left one.
    Handle {
        curve: usize,
        key: usize,
        incoming: bool,
    },
    /// The segment starting at `key`.
    Segment {
        curve: usize,
        key: usize,
    },
    Empty,
}

impl HitTest for CurveView {
    type Target = CurveHit;

    /// `local` is relative to the plot body (where time 0 of the view is x 0).
    fn hit(&self, local: gpui_kit::Point<Pixels>, _: &App) -> Option<CurveHit> {
        let (x, y) = (f64::from(f32::from(local.x)), f64::from(f32::from(local.y)));
        let size = self.body.get().size;
        if x < 0. || y < 0. || x > f64::from(f32::from(size.width)).max(self.surface.axis.width) {
            return None;
        }
        Some(self.hit_at(x, y))
    }

    /// The keys whose markers lie in body-local `rect`, as [`CurveHit::Key`].
    fn hits_in(&self, rect: gpui_kit::Bounds<Pixels>, _: &App, out: &mut Vec<CurveHit>) {
        let map = self.axis_map();
        let axis = &self.surface.axis;
        let (x0, y0) = (
            f64::from(f32::from(rect.origin.x)),
            f64::from(f32::from(rect.origin.y)),
        );
        let (x1, y1) = (
            x0 + f64::from(f32::from(rect.size.width)),
            y0 + f64::from(f32::from(rect.size.height)),
        );
        for (c, series) in self.curves.iter().enumerate().filter(|(_, c)| c.visible) {
            let keys = series.curve.keys();
            let lo = keys.partition_point(|k| axis.x(k.t) < x0);
            for (i, k) in keys.iter().enumerate().skip(lo) {
                if axis.x(k.t) > x1 {
                    break;
                }
                if (y0..=y1).contains(&map.y(k.v)) {
                    out.push(CurveHit::Key { curve: c, key: i });
                }
            }
        }
    }
}

/// The key grab radius ([`GRAB_HANDLE`]) in the f64 pixels this view computes in.
const KEY_GRAB: f64 = GRAB_HANDLE as f64;

/// Index of the nearest key within [`GRAB_HANDLE`] of pixel `(x, y)`.
pub fn pick_key(curve: &Curve, axis: &Axis, range: &ValueRange, x: f64, y: f64) -> Option<usize> {
    pick(curve, axis, |v| range.y(v), x, y)
}

/// [`pick_key`] through any value mapping (`y` of a value).
fn pick(curve: &Curve, axis: &Axis, y_of: impl Fn(f64) -> f64, x: f64, y: f64) -> Option<usize> {
    let keys = curve.keys();
    let lo = keys.partition_point(|k| k.t < axis.t(x - KEY_GRAB));
    let hi = keys.partition_point(|k| k.t <= axis.t(x + KEY_GRAB));
    let point = |x: f64, y: f64| PxPoint::new(x as f32, y as f32);
    pick_nearest(
        keys.get(lo..hi)
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(i, k)| (lo + i, point(axis.x(k.t), y_of(k.v)))),
        point(x, y),
        GRAB_HANDLE,
    )
}

/// Effective handle locations include visible defaults for newly enabled Bezier keys.
fn tangent_handles(curve: &Curve, index: usize) -> Option<[(bool, (f64, f64)); 2]> {
    let key = curve.keys().get(index)?;
    let previous = index.checked_sub(1).and_then(|i| curve.keys().get(i));
    if key.interp != crate::Interp::Bezier
        && !previous.is_some_and(|k| k.interp == crate::Interp::Bezier)
    {
        return None;
    }
    let left = previous.map(|k| (key.t - k.t) / 3.).unwrap_or_else(|| {
        curve
            .keys()
            .get(index + 1)
            .map(|k| (k.t - key.t) / 3.)
            .unwrap_or(1. / 3.)
    });
    let right = curve
        .keys()
        .get(index + 1)
        .map(|k| (k.t - key.t) / 3.)
        .unwrap_or(left);
    Some([
        (
            true,
            if key.in_handle == (0., 0.) {
                (-left, 0.)
            } else {
                key.in_handle
            },
        ),
        (
            false,
            if key.out_handle == (0., 0.) {
                (right, 0.)
            } else {
                key.out_handle
            },
        ),
    ])
}
#[derive(Debug, Clone, PartialEq)]
pub enum CurveEvent {
    KeyMoved {
        index: usize,
        t: f64,
        v: f64,
    },
    Changed,
    SelectionChanged,
    /// A key or handle drag ended (after its `KeyMoved` events): commit it as one edit.
    Released,
}
#[derive(Clone)]
pub struct CurveSeries {
    pub name: String,
    pub curve: Rc<Curve>,
    pub color: ColorName,
    pub visible: bool,
}
impl CurveSeries {
    pub fn new(name: impl Into<String>, curve: Curve, color: ColorName) -> Self {
        Self {
            name: name.into(),
            curve: Rc::new(curve),
            color,
            visible: true,
        }
    }
}
#[derive(Clone, Copy)]
enum Drag {
    Key(usize, usize),
    Handle(usize, usize, bool),
}
pub struct CurveView {
    curves: Vec<CurveSeries>,
    active: usize,
    surface: crate::PlotSurface,
    selected: Option<(usize, usize)>,
    drag: Option<Drag>,
    /// Press, capture, release and Escape (press-to-drag).
    gestures: Gestures<()>,
    body: Rc<Cell<Bounds<Pixels>>>,
    pending_fit: Option<(f64, f64)>,
    tangent_mode: crate::TangentMode,
    editable: bool,
    focus: FocusHandle,
    focusable: Option<bool>,
    /// `None` is linear; the surface's range is in this axis's coordinates.
    value_axis: Option<Rc<dyn guiraffe_geometry::axis::ValueAxis>>,
    tab_navigation: bool,
    snap: CurveSnap,
    snap_bypass: SnapBypass,
    /// Whether the bypass modifier is held (updated from pointer and modifier events).
    bypassing: bool,
    /// The last drag pointer position, re-applied when the bypass modifier changes.
    drag_at: Option<(f64, f64)>,
}
impl EventEmitter<CurveEvent> for CurveView {}
impl Focusable for CurveView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl CurveView {
    /// The view as the shared [`guiraffe_geometry::ViewTransform`] (time on x, the value window (in value-axis coordinates) on y).
    pub fn transform(&self) -> guiraffe_geometry::ViewTransform {
        self.surface.transform()
    }

    /// Show what `t` (a `Viewport`'s transform) shows: time on x, the value window (in value-axis coordinates) on y. The view keeps its own
    /// pixel size. Nothing happens, and nothing repaints, when it is unchanged.
    pub fn set_transform(&mut self, t: guiraffe_geometry::ViewTransform, cx: &mut Context<Self>) {
        if self.surface.set_transform(&t) {
            cx.notify();
        }
    }

    pub fn new(curve: Curve, t0: f64, t1: f64, lo: f64, hi: f64, cx: &mut App) -> Entity<Self> {
        let mut surface =
            crate::PlotSurface::timeline(Axis::new(t0, t1, 600.), crate::TimeFormat::Seconds);
        surface.range = Some(ValueRange::new(lo, hi, 300.));
        cx.new(|cx| Self {
            gestures: {
                let view = cx.weak_entity();
                Gestures::new(0.)
                    .only(MouseButton::Left)
                    .on_step(move |step, _, cx| {
                        if let Some(v) = view.upgrade() {
                            v.update(cx, |v: &mut Self, cx| v.step(step, cx));
                        }
                    })
            },
            curves: vec![CurveSeries::new("Curve", curve, ColorName::Blue)],
            active: 0,
            surface,
            selected: None,
            drag: None,
            body: Rc::default(),
            pending_fit: Some((t0, t1)),
            tangent_mode: Default::default(),
            editable: true,
            focus: cx.focus_handle(),
            focusable: None,
            value_axis: None,
            tab_navigation: true,
            snap: CurveSnap::Off,
            snap_bypass: SnapBypass::Shift,
            bypassing: false,
            drag_at: None,
        })
    }

    /// Host write: map values onto the vertical axis through `axis` (a log or taper axis;
    /// `None` is linear). The values shown at the edges stay the same; labels read through
    /// the axis. No event.
    pub fn set_value_axis(
        &mut self,
        axis: Option<Rc<dyn guiraffe_geometry::axis::ValueAxis>>,
        cx: &mut Context<Self>,
    ) {
        let (lo, hi) = self.value_window();
        let height = self.range().height;
        self.value_axis = axis;
        self.surface.range = Some(guiraffe_geometry::axis::window(
            self.value_axis.as_deref(),
            lo,
            hi,
            height,
        ));
        cx.notify();
    }

    /// The vertical mapping: the window in axis coordinates and the axis.
    pub fn axis_map(&self) -> guiraffe_geometry::axis::AxisMap {
        guiraffe_geometry::axis::AxisMap {
            range: *self.range(),
            axis: self.value_axis.clone(),
        }
    }

    /// Whether Tab and Shift-Tab move focus out of the focused view (on by default); see
    /// [`crate::keys::KEEPS_TAB`].
    pub fn set_tab_navigation(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tab_navigation != on {
            self.tab_navigation = on;
            cx.notify();
        }
    }
    /// Host write: snap breakpoint moves (while dragging, so the preview shows the snapped
    /// position) and [`Self::insert_at`] times. Tangent handles are not snapped. No event.
    pub fn set_snap(&mut self, snap: CurveSnap, cx: &mut Context<Self>) {
        self.snap = snap;
        self.redrag(cx);
    }

    /// Host write: a regular snap grid (`None` steps leave that coordinate free; both
    /// `None` turns snapping off). No event.
    pub fn set_snap_grid(&mut self, time: Option<f64>, value: Option<f64>, cx: &mut Context<Self>) {
        let valid = |s: Option<f64>| s.filter(|s| s.is_finite() && *s > 0.0);
        let grid = CurveSnapGrid::new(valid(time), valid(value));
        let snap = if grid == CurveSnapGrid::default() {
            CurveSnap::Off
        } else {
            CurveSnap::Grid(grid)
        };
        self.set_snap(snap, cx);
    }

    pub fn snap(&self) -> &CurveSnap {
        &self.snap
    }

    /// Host write: the modifier that bypasses snapping while held (Shift by default).
    pub fn set_snap_bypass(&mut self, bypass: SnapBypass) {
        self.snap_bypass = bypass;
    }

    pub fn snap_bypass(&self) -> SnapBypass {
        self.snap_bypass
    }

    /// Host write: whether the bypass modifier is held. Pointer and modifier events set
    /// this; a drag in progress re-applies its last position so the preview follows.
    pub fn set_bypassing(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.bypassing != held {
            self.bypassing = held;
            self.redrag(cx);
        }
    }

    /// `(t, v)` as a breakpoint edit would place it now (snapped unless bypassed).
    pub fn snap_point(&self, t: f64, v: f64) -> (f64, f64) {
        if self.bypassing {
            (t, v)
        } else {
            self.snap.apply(t, v)
        }
    }

    fn redrag(&mut self, cx: &mut Context<Self>) {
        if let (Some(Drag::Key(..)), Some((x, y))) = (self.drag, self.drag_at) {
            self.drag_to(x, y, cx);
        }
    }

    /// Host write: replace the active curve (no event; keeps the selection when it still
    /// exists).
    pub fn set_curve(&mut self, curve: Curve, cx: &mut Context<Self>) {
        if *self.curves[self.active].curve != curve {
            self.curves[self.active].curve = Rc::new(curve);
            let len = self.curves[self.active].curve.keys().len();
            self.selected = self.selected.filter(|(c, k)| *c != self.active || *k < len);
            cx.notify();
        }
    }
    /// Host write: show time from `start` at `scale` seconds per pixel over values
    /// `lo..hi` (no event). An embedding view passes its own axis so both line up.
    pub fn set_view(&mut self, start: f64, scale: f64, lo: f64, hi: f64, cx: &mut Context<Self>) {
        let mut axis = self.surface.axis;
        if start.is_finite() && scale.is_finite() && scale > 0.0 {
            axis.start = start;
            axis.scale = scale.clamp(axis.min_scale, axis.max_scale);
        }
        let range = guiraffe_geometry::axis::window(
            self.value_axis.as_deref(),
            lo,
            hi,
            self.range().height,
        );
        if self.surface.axis != axis || self.surface.range != Some(range) {
            self.surface.axis = axis;
            self.surface.range = Some(range);
            self.pending_fit = None;
            cx.notify();
        }
    }
    pub fn curve(&self) -> &Curve {
        &self.curves[self.active].curve
    }
    pub fn curves(&self) -> &[CurveSeries] {
        &self.curves
    }
    pub fn axis(&self) -> &Axis {
        &self.surface.axis
    }
    /// The vertical window in axis coordinates: values, unless a
    /// [`value axis`](Self::set_value_axis) is set (see [`Self::value_window`]).
    pub fn range(&self) -> &ValueRange {
        self.surface.range.as_ref().unwrap_or(&DEFAULT_RANGE)
    }
    pub fn selection(&self) -> Option<(usize, usize)> {
        self.selected
    }
    pub fn add_layer(&mut self, layer: impl crate::Layer, cx: &mut Context<Self>) {
        self.surface.add_layer(layer);
        cx.notify();
    }
    pub fn add_curve(&mut self, curve: CurveSeries, cx: &mut Context<Self>) -> usize {
        self.curves.push(curve);
        cx.notify();
        self.curves.len() - 1
    }
    pub fn set_curve_visible(&mut self, index: usize, visible: bool, cx: &mut Context<Self>) {
        if let Some(c) = self.curves.get_mut(index) {
            c.visible = visible;
            cx.notify();
        }
    }
    pub fn set_focusable(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        self.focusable = on;
        cx.notify();
    }
    pub fn set_editable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.editable = on;
        self.drag = None;
        cx.notify();
    }
    pub(crate) fn is_editable(&self) -> bool {
        self.editable
    }

    pub fn set_tangent_mode(&mut self, mode: crate::TangentMode) {
        self.tangent_mode = mode;
    }
    pub fn select_key(&mut self, curve: usize, key: usize, cx: &mut Context<Self>) -> bool {
        if !self
            .curves
            .get(curve)
            .is_some_and(|c| key < c.curve.keys().len())
        {
            return false;
        }
        self.active = curve;
        self.selected = Some((curve, key));
        cx.emit(CurveEvent::SelectionChanged);
        cx.notify();
        true
    }
    pub fn add_key(&mut self, key: crate::Key, cx: &mut Context<Self>) -> Option<usize> {
        if !self.editable {
            return None;
        }
        let i = Rc::make_mut(&mut self.curves[self.active].curve).set(key)?;
        self.select_key(self.active, i, cx);
        cx.emit(CurveEvent::Changed);
        Some(i)
    }
    pub fn insert_at(&mut self, time: f64, cx: &mut Context<Self>) -> Option<usize> {
        if !self.editable {
            return None;
        }
        let time = self
            .snap_point(time, self.curves[self.active].curve.eval(time))
            .0;
        let i = Rc::make_mut(&mut self.curves[self.active].curve).insert_at(time)?;
        self.select_key(self.active, i, cx);
        cx.emit(CurveEvent::Changed);
        Some(i)
    }
    pub fn remove_selected(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((c, i)) = self.selected else {
            return false;
        };
        if !self.editable {
            return false;
        }
        if Rc::make_mut(&mut self.curves[c].curve).remove(i) {
            self.selected = None;
            self.drag = None;
            cx.emit(CurveEvent::Changed);
            cx.notify();
            true
        } else {
            false
        }
    }
    pub fn set_interpolation(&mut self, interp: crate::Interp, cx: &mut Context<Self>) -> bool {
        let Some((c, i)) = self.selected else {
            return false;
        };
        if self.editable && Rc::make_mut(&mut self.curves[c].curve).set_interpolation(i, interp) {
            cx.emit(CurveEvent::Changed);
            cx.notify();
            true
        } else {
            false
        }
    }
    pub fn set_tangent(
        &mut self,
        incoming: bool,
        handle: (f64, f64),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((c, i)) = self.selected else {
            return false;
        };
        if !handle.0.is_finite() || !handle.1.is_finite() {
            return false;
        }
        if self.editable && self.tangent_mode == crate::TangentMode::Aligned {
            let opposite = self.curves[c]
                .curve
                .keys()
                .get(i)
                .map(|k| if incoming { k.out_handle } else { k.in_handle });
            if opposite == Some((0., 0.))
                && let Some((_, fallback)) = tangent_handles(&self.curves[c].curve, i)
                    .and_then(|handles| handles.into_iter().find(|(side, _)| *side != incoming))
            {
                Rc::make_mut(&mut self.curves[c].curve).set_tangent(
                    i,
                    !incoming,
                    fallback,
                    crate::TangentMode::Free,
                );
            }
        }
        let metric = (
            1. / self.surface.axis.scale,
            self.range().height / (self.range().hi - self.range().lo),
        );
        if self.editable
            && Rc::make_mut(&mut self.curves[c].curve).set_tangent_scaled(
                i,
                incoming,
                handle,
                self.tangent_mode,
                metric,
            )
        {
            cx.emit(CurveEvent::Changed);
            cx.notify();
            true
        } else {
            false
        }
    }
    pub fn split_segment(&mut self, index: usize, t: f64, cx: &mut Context<Self>) -> Option<usize> {
        if !self.editable {
            return None;
        }
        let i = Rc::make_mut(&mut self.curves[self.active].curve).split_segment(index, t)?;
        self.select_key(self.active, i, cx);
        cx.emit(CurveEvent::Changed);
        Some(i)
    }
    pub fn remove_segment(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.editable && Rc::make_mut(&mut self.curves[self.active].curve).remove_segment(index)
        {
            self.selected = None;
            cx.emit(CurveEvent::Changed);
            cx.notify();
            true
        } else {
            false
        }
    }
    pub fn fit_view(&mut self, normalize: bool, cx: &mut Context<Self>) {
        let mut times = (f64::INFINITY, f64::NEG_INFINITY);
        let mut values = times;
        for c in self.curves.iter().filter(|c| c.visible) {
            for k in c.curve.keys() {
                times = (times.0.min(k.t), times.1.max(k.t));
                values = (values.0.min(k.v), values.1.max(k.v));
            }
        }
        self.surface.fit(times.0, times.1, 0.05);
        if normalize && values.0.is_finite() {
            self.surface.range = Some(guiraffe_geometry::axis::window(
                self.value_axis.as_deref(),
                values.0,
                values.1,
                self.range().height,
            ));
        }
        cx.notify();
    }
    /// Host write: show `t0..=t1` with a small margin (no event).
    pub fn frame_time(&mut self, t0: f64, t1: f64, cx: &mut Context<Self>) {
        let axis = self.surface.axis;
        let Some((a, b)) = crate::framing::time_window(t0, t1, axis.end() - axis.start) else {
            return;
        };
        if f32::from(self.body.get().size.width) > 0. {
            self.surface.fit(a, b, crate::framing::FRAME_MARGIN);
            self.pending_fit = None;
        } else {
            self.pending_fit = Some((a, b));
        }
        cx.notify();
    }

    /// Host write: show `keys` (`(curve, key)` indices) in time and value. One key keeps
    /// the current zoom, centred on it. Returns whether any key exists. No event.
    pub fn frame_keys(&mut self, keys: &[(usize, usize)], cx: &mut Context<Self>) -> bool {
        let found = || {
            keys.iter().filter_map(|(c, k)| {
                self.curves
                    .get(*c)
                    .and_then(|s| s.curve.keys().get(*k))
                    .copied()
            })
        };
        let map = self.axis_map();
        // Framed in axis coordinates, so a log axis gets an even margin.
        let (Some(times), Some(values)) = (
            crate::framing::span(found().map(|k| k.t)),
            crate::framing::span(found().map(|k| map.to_axis(k.v))),
        ) else {
            return false;
        };
        let range = *self.range();
        if let Some((lo, hi)) =
            crate::framing::value_window(values.0, values.1, range.hi - range.lo)
        {
            self.surface.range = Some(ValueRange::new(lo, hi, range.height));
        }
        self.frame_time(times.0, times.1, cx);
        true
    }

    /// Frame the selected key (what F does).
    pub fn frame_selected(&mut self, cx: &mut Context<Self>) -> bool {
        match self.selected {
            Some(key) => self.frame_keys(&[key], cx),
            None => false,
        }
    }

    /// The value window `(lo, hi)`: the values at the bottom and top edges.
    pub fn value_window(&self) -> (f64, f64) {
        self.axis_map().values()
    }

    /// Host write: the value window (swapped if reversed; no event).
    pub fn set_value_window(&mut self, lo: f64, hi: f64, cx: &mut Context<Self>) {
        let range = guiraffe_geometry::axis::window(
            self.value_axis.as_deref(),
            lo,
            hi,
            self.range().height,
        );
        if self.surface.range != Some(range) {
            self.surface.range = Some(range);
            cx.notify();
        }
    }

    /// What body-local pixel `(x, y)` is over: the selected key's tangent handles first, then
    /// keys (topmost curve first), then a segment within [`GRAB_EDGE`] of its line. This is
    /// what a press grabs.
    pub fn hit_at(&self, x: f64, y: f64) -> CurveHit {
        let map = self.axis_map();
        let axis = &self.surface.axis;
        if let Some((c, i)) = self.selected
            && let Some(series) = self.curves.get(c)
            && let Some(key) = series.curve.keys().get(i)
        {
            let grips = tangent_handles(&series.curve, i)
                .into_iter()
                .flatten()
                .filter(|(_, h)| *h != (0., 0.))
                .map(|(incoming, h)| {
                    (
                        incoming,
                        PxPoint::new(axis.x(key.t + h.0) as f32, map.y(key.v + h.1) as f32),
                    )
                });
            if let Some(incoming) =
                pick_nearest(grips, PxPoint::new(x as f32, y as f32), GRAB_HANDLE)
            {
                return CurveHit::Handle {
                    curve: c,
                    key: i,
                    incoming,
                };
            }
        }
        let shown = || {
            self.curves
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, c)| c.visible)
        };
        for (c, series) in shown() {
            if let Some(i) = pick(&series.curve, axis, |v| map.y(v), x, y) {
                return CurveHit::Key { curve: c, key: i };
            }
        }
        let t = axis.t(x);
        for (c, series) in shown() {
            let keys = series.curve.keys();
            let Some(i) = keys.partition_point(|k| k.t <= t).checked_sub(1) else {
                continue;
            };
            if i + 1 < keys.len() && (map.y(series.curve.eval(t)) - y).abs() <= f64::from(GRAB_EDGE)
            {
                return CurveHit::Segment { curve: c, key: i };
            }
        }
        CurveHit::Empty
    }

    pub fn press(&mut self, x: f64, y: f64) -> bool {
        self.drag = None;
        self.drag_at = None;
        match self.hit_at(x, y) {
            CurveHit::Handle {
                curve,
                key,
                incoming,
            } => {
                self.drag = self.editable.then_some(Drag::Handle(curve, key, incoming));
                true
            }
            CurveHit::Key { curve, key } => {
                self.selected = Some((curve, key));
                self.active = curve;
                self.drag = self.editable.then_some(Drag::Key(curve, key));
                true
            }
            CurveHit::Segment { .. } | CurveHit::Empty => {
                self.selected = None;
                false
            }
        }
    }
    pub fn drag_to(&mut self, x: f64, y: f64, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Some(drag) = self.drag else { return };
        self.drag_at = Some((x, y));
        let (t, v) = (self.surface.axis.t(x), self.axis_map().v(y));
        match drag {
            Drag::Key(c, i) => {
                let (t, v) = self.snap_point(t, v);
                if Rc::make_mut(&mut self.curves[c].curve).move_key(i, t, v) {
                    if let Some(k) = self.curves[c].curve.keys().get(i) {
                        cx.emit(CurveEvent::KeyMoved {
                            index: i,
                            t: k.t,
                            v: k.v,
                        });
                    }
                    cx.notify();
                }
            }
            Drag::Handle(c, i, incoming) => {
                if let Some(k) = self.curves[c].curve.keys().get(i).copied() {
                    self.set_tangent(incoming, (t - k.t, v - k.v), cx);
                }
            }
        }
    }
    pub fn release(&mut self) {
        self.drag = None;
        self.drag_at = None;
    }

    /// One step of the pointer gesture (press-to-drag; positions local to the body). Edits
    /// apply live, so a cancel (Escape, a lost release) ends the drag where it is.
    fn step(&mut self, step: GestureStep<()>, cx: &mut Context<Self>) {
        let at =
            |p: gpui_kit::Point<Pixels>| (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)));
        match step {
            GestureStep::Press(p) => {
                self.bypassing = self.snap_bypass.held(&p.modifiers);
                let (x, y) = at(p.position);
                self.press(x, y);
                cx.emit(CurveEvent::SelectionChanged);
                cx.notify();
            }
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                self.bypassing = self.snap_bypass.held(&d.modifiers);
                let (x, y) = at(d.position);
                self.drag_to(x, y, cx);
            }
            // Commit what the preview shows: the release position is not re-applied.
            GestureStep::End(_) | GestureStep::Click(_) | GestureStep::Cancel(_) => {
                if self.drag.is_some() {
                    cx.emit(CurveEvent::Released);
                }
                self.release();
            }
            GestureStep::None => {}
        }
    }
    fn local(&self, p: gpui_kit::Point<Pixels>) -> (f64, f64) {
        let b = self.body.get();
        (
            f64::from(f32::from(p.x - b.origin.x)),
            f64::from(f32::from(p.y - b.origin.y)),
        )
    }
}
const DEFAULT_RANGE: ValueRange = ValueRange {
    lo: 0.,
    hi: 1.,
    height: 1.,
};
impl Render for CurveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        let b = self.body.get();
        let (w, h) = (
            f64::from(f32::from(b.size.width)),
            f64::from(f32::from(b.size.height)),
        );
        if w > 0. && h > 0. {
            self.surface.axis.set_width(w);
            if let Some(r) = self.surface.range.as_mut() {
                r.height = h;
            }
            if let Some((a, b)) = self.pending_fit.take() {
                self.surface.fit(a, b, 0.02);
            }
        }
        let (axis, range) = (self.surface.axis, self.axis_map());
        let curves = self.curves.clone();
        let selected = self.selected;
        let body = self.body.clone();
        let owner = cx.entity_id();
        let paint_theme = theme.clone();
        let ring_on = guiraffe_core::ring_visible(&self.focus, window);
        let ring = theme
            .state(guiraffe_core::StateKind::FocusRing, Variant::Default, None)
            .border;
        let tab = guiraffe_core::tab_stop(self.focusable);
        let root = div()
            .id("curve-body")
            .test_support()
            .role(Role::Group)
            .aria_label("Curve editor")
            .track_focus(&self.focus.clone().tab_stop(tab))
            .when(!self.tab_navigation, |el| {
                el.key_context("TimelineCurve GrKeepsTab")
            })
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .debug_selector(|| "curve-body".into())
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme.surfaces().body.to_hsla())
            .cursor(gpui_kit::CursorStyle::Crosshair)
            .on_scroll(cx.listener(|this, e: &gpui_kit::ScrollEvent, _, cx| {
                let d = e.delta.pixel_delta(px(16.));
                let (x, _) = this.local(e.position);
                if this.surface.navigate(
                    x,
                    f64::from(f32::from(d.x)),
                    f64::from(f32::from(d.y)),
                    e.modifiers.control || e.modifiers.platform,
                ) {
                    cx.notify();
                }
            }))
            // Pointer events carry the modifiers; this catches a bypass pressed or released
            // without moving, which GPUI delivers only while the view is focused.
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, _, cx| {
                let held = this.snap_bypass.held(&e.modifiers.to_modifiers());
                this.set_bypassing(held, cx);
            }))
            .gestures(&self.gestures)
            .child(
                canvas(
                    move |b, _, cx| crate::measure::record(&body, b, cx, owner),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(self.surface.element(theme.clone(), false, 24., 0.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        let at = |x: f64, y: f64| {
                            point(b.origin.x + px(x as f32), b.origin.y + px(y as f32))
                        };
                        let width = f64::from(f32::from(b.size.width));
                        for (c, series) in curves.iter().enumerate().filter(|(_, c)| c.visible) {
                            if series.curve.keys().is_empty() {
                                continue;
                            }
                            let stroke = paint_theme
                                .variant(Some(series.color), guiraffe_core::Variant::Filled)
                                .background
                                .to_hsla();
                            let mut path = PathBuilder::stroke(px(1.5));
                            let n = (width / 2.).ceil().max(1.) as usize;
                            for i in 0..=n {
                                let x = width * i as f64 / n as f64;
                                let p = at(x, range.y(series.curve.eval(axis.t(x))));
                                if i == 0 {
                                    path.move_to(p)
                                } else {
                                    path.line_to(p)
                                }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, stroke);
                            }
                            let keys = series.curve.keys();
                            let visible = visible_key_indices(keys, axis);
                            let batch = visible.len() > 512;
                            let mut diamonds = None;
                            for k in visible {
                                let key = &keys[k];
                                let chosen = selected == Some((c, k));
                                let x = axis.x(key.t);
                                let y = range.y(key.v);
                                if chosen {
                                    if let Some(mesh) = diamonds.take() {
                                        window.paint_path(mesh, stroke);
                                    }
                                    for (_, handle) in
                                        tangent_handles(&series.curve, k).into_iter().flatten()
                                    {
                                        let p =
                                            at(axis.x(key.t + handle.0), range.y(key.v + handle.1));
                                        let mut path = PathBuilder::stroke(px(1.));
                                        path.move_to(at(x, y));
                                        path.line_to(p);
                                        if let Ok(path) = path.build() {
                                            window.paint_path(path, stroke);
                                        }
                                        window.paint_quad(gpui_kit::fill(
                                            Bounds::new(
                                                point(p.x - px(3.), p.y - px(3.)),
                                                gpui_kit::size(px(6.), px(6.)),
                                            ),
                                            stroke,
                                        ));
                                    }
                                }
                                if batch && !chosen {
                                    let mesh = diamonds
                                        .get_or_insert_with(|| gpui_kit::Path::new(at(x, y)));
                                    crate::plot::append_diamond(
                                        mesh,
                                        [
                                            at(x, y - 4.),
                                            at(x + 4., y),
                                            at(x, y + 4.),
                                            at(x - 4., y),
                                        ],
                                    );
                                    continue;
                                }
                                let r = if chosen { 6. } else { 4. };
                                let mut path = PathBuilder::fill();
                                path.move_to(at(x, y - r));
                                path.line_to(at(x + r, y));
                                path.line_to(at(x, y + r));
                                path.line_to(at(x - r, y));
                                path.close();
                                if let Ok(path) = path.build() {
                                    window.paint_path(
                                        path,
                                        if chosen {
                                            paint_theme.surfaces().text.to_hsla()
                                        } else {
                                            stroke
                                        },
                                    );
                                }
                            }
                            if let Some(mesh) = diamonds {
                                window.paint_path(mesh, stroke);
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(match &self.value_axis {
                Some(axis) => {
                    let mut labels = crate::PlotSurface::new(self.surface.axis);
                    labels.range = self.surface.range;
                    labels.surface = self.surface.surface;
                    labels.add_layer(crate::plot::MappedValueLabels(axis.clone()));
                    labels.element(theme, false, 1., 0.)
                }
                None => self.surface.value_labels(theme),
            });
        guiraffe_core::focus_ring(div().size_full().child(root), ring_on, px(0.), ring)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::curves::{Interp, Key};

    fn curve() -> Curve {
        let mut c = Curve::default();
        c.set(Key::new(0.0, 0.0, Interp::Linear));
        c.set(Key::new(1.0, 1.0, Interp::Linear));
        c.set(Key::new(2.0, 0.0, Interp::Linear));
        c
    }

    #[test]
    fn curve_marker_work_depends_on_viewport_not_offscreen_keys() {
        let axis = Axis::new(80., 160., 800.);
        for count in [10_000, 100_000] {
            let keys: Vec<_> = (0..count)
                .map(|i| crate::Key::new(i as f64, 0., crate::Interp::Linear))
                .collect();
            assert_eq!(visible_key_indices(&keys, axis), 80..161);
        }
    }

    #[test]
    fn value_range_round_trips() {
        let r = ValueRange {
            lo: -1.0,
            hi: 1.0,
            height: 200.0,
        };
        assert_eq!(r.y(1.0), 0.0);
        assert_eq!(r.y(-1.0), 200.0);
        assert!((r.v(r.y(0.3)) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn pick_key_takes_nearest_within_radius() {
        let (c, a) = (curve(), Axis::new(0.0, 2.0, 200.0));
        let r = ValueRange {
            lo: 0.0,
            hi: 1.0,
            height: 100.0,
        };
        assert_eq!(pick_key(&c, &a, &r, 101.0, 2.0), Some(1));
        assert_eq!(pick_key(&c, &a, &r, 50.0, 50.0), None);
    }

    #[test]
    fn dragging_a_key_moves_it_and_emits() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 2.0, 0.0, 1.0, cx));
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let ev = events.clone();
        let _s = cx.update(|cx| {
            cx.subscribe(&view, move |_, e: &CurveEvent, _| {
                ev.borrow_mut().push(e.clone())
            })
        });
        view.update(&mut cx.clone(), |v, cx| {
            let (a, r) = (*v.axis(), *v.range());
            assert!(v.press(a.x(1.0), r.y(1.0)));
            v.drag_to(a.x(1.2), r.y(0.5), cx);
            v.release();
            v.drag_to(a.x(0.5), r.y(0.0), cx); // released: ignored
        });
        let k = view.read_with(&cx, |v, _| v.curve().keys()[1]);
        assert!(
            (k.t - 1.2).abs() < 1e-9 && (k.v - 0.5).abs() < 1e-9,
            "{k:?}"
        );
        assert_eq!(events.borrow().len(), 1);
    }

    #[test]
    fn the_hit_test_agrees_with_what_a_press_grabs_and_set_transform_round_trips() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 2.0, 0.0, 1.0, cx));
        view.update(&mut cx.clone(), |v, cx| {
            let (a, r) = (*v.axis(), *v.range());
            let (x, y) = (a.x(1.0), r.y(1.0));
            assert_eq!(
                v.hit_at(x + 2.0, y - 2.0),
                CurveHit::Key { curve: 0, key: 1 }
            );
            assert!(v.press(x + 2.0, y - 2.0));
            assert_eq!(v.selection(), Some((0, 1)));
            v.release();
            // On the line between keys 0 and 1, away from both.
            let t = 0.5;
            let on_line = r.y(v.curve().eval(t));
            assert_eq!(
                v.hit_at(a.x(t), on_line + 3.0),
                CurveHit::Segment { curve: 0, key: 0 }
            );
            assert_eq!(v.hit_at(a.x(t), on_line + 40.0), CurveHit::Empty);
            let mut out = Vec::new();
            let all = gpui_kit::Bounds::new(
                gpui_kit::point(gpui_kit::px(-1.), gpui_kit::px(-1.)),
                gpui_kit::size(gpui_kit::px(1e4), gpui_kit::px(1e4)),
            );
            v.hits_in(all, cx, &mut out);
            assert_eq!(out.len(), v.curve().keys().len());
            // The view as a transform, and back: the same window.
            let t = v.transform();
            let mut moved = t;
            moved.origin.0 += 0.25;
            v.set_transform(moved, cx);
            assert!((v.axis().start - (a.start + 0.25)).abs() < 1e-9);
            assert!((v.range().hi - r.hi).abs() < 1e-9 && (v.range().lo - r.lo).abs() < 1e-9);
        });
    }

    #[test]
    fn a_value_axis_maps_keys_and_keeps_the_shown_values() {
        let cx = gpui_kit::TestAppContext::single();
        let mut c = Curve::default();
        c.set(Key::new(0.0, 10.0, Interp::Linear));
        c.set(Key::new(1.0, 100.0, Interp::Linear));
        let view = cx.update(|cx| CurveView::new(c, 0.0, 2.0, 1.0, 1000.0, cx));
        view.update(&mut cx.clone(), |v, cx| {
            v.set_value_axis(
                Some(Rc::new(guiraffe_geometry::axis::LogAxis::new(1.0))),
                cx,
            );
            let (lo, hi) = v.value_window();
            assert!((lo - 1.0).abs() < 1e-9 && (hi - 1000.0).abs() < 1e-9);
            // On a log axis 1..1000, 10 is a third of the way up and 100 two thirds.
            let map = v.axis_map();
            let h = v.range().height;
            assert!((map.y(10.0) - h * 2.0 / 3.0).abs() < 1e-9);
            assert!((map.y(100.0) - h / 3.0).abs() < 1e-9);
            // Pressing at the mapped position picks the key.
            let (a, m) = (*v.axis(), v.axis_map());
            assert!(v.press(a.x(1.0), m.y(100.0)));
            assert_eq!(v.selection(), Some((0, 1)));
            // Dragging through the mapping lands on the value under the pointer.
            v.drag_to(a.x(1.0), m.y(300.0), cx);
            v.release();
            assert!((v.curve().keys()[1].v - 300.0).abs() < 1e-6);
        });
    }

    #[test]
    fn frame_keys_fits_time_and_value_and_set_value_window_round_trips() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 10.0, -5.0, 5.0, cx));
        view.update(&mut cx.clone(), |v, cx| {
            assert!(v.frame_keys(&[(0, 0), (0, 1)], cx));
            let (lo, hi) = v.value_window();
            assert!(lo < 0.0 && lo > -0.1 && hi > 1.0 && hi < 1.1, "{lo} {hi}");
            assert!(!v.frame_keys(&[(0, 9), (3, 0)], cx), "no such keys");
            v.set_value_window(2.0, -2.0, cx);
            assert_eq!(v.value_window(), (-2.0, 2.0));
            v.frame_time(1.0, 3.0, cx);
            assert!(v.pending_fit.is_some(), "applies at the first layout");
        });
    }

    #[test]
    fn snap_grid_rounds_each_step_and_ignores_bad_steps() {
        let g = CurveSnapGrid::new(Some(0.25), Some(0.1));
        let (t, v) = g.snap(1.13, 0.47);
        assert!(
            (t - 1.25).abs() < 1e-12 && (v - 0.5).abs() < 1e-12,
            "{t} {v}"
        );
        assert_eq!(
            CurveSnapGrid::new(Some(0.5), None).snap(0.8, 0.33),
            (1.0, 0.33)
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                CurveSnapGrid::new(Some(bad), Some(bad)).snap(0.3, 0.7),
                (0.3, 0.7)
            );
        }
        assert_eq!(CurveSnap::Off.apply(0.3, 0.7), (0.3, 0.7));
        let nan = CurveSnap::custom(|_, _| (f64::NAN, 0.0));
        assert_eq!(
            nan.apply(0.3, 0.7),
            (0.3, 0.7),
            "non-finite snap is ignored"
        );
        assert_eq!(
            CurveSnap::custom(|t, v| (t.floor(), -v)).apply(1.7, 0.5),
            (1.0, -0.5)
        );
    }
    fn press_key_1(v: &mut CurveView) -> (Axis, guiraffe_geometry::axis::AxisMap) {
        let (a, m) = (*v.axis(), v.axis_map());
        assert!(v.press(a.x(1.0), m.y(1.0)));
        (a, m)
    }
    #[test]
    fn drag_preview_is_snapped_and_release_commits_the_preview() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 2.0, 0.0, 1.0, cx));
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let ev = events.clone();
        let _s = cx.update(|cx| {
            cx.subscribe(&view, move |_, e: &CurveEvent, _| {
                ev.borrow_mut().push(e.clone())
            })
        });
        view.update(&mut cx.clone(), |v, cx| {
            v.set_snap_grid(Some(0.25), Some(0.1), cx);
            let (a, m) = press_key_1(v);
            v.drag_to(a.x(1.13), m.y(0.47), cx);
            // The preview (the curve while dragging) is already on the grid.
            let k = v.curve().keys()[1];
            assert!(
                (k.t - 1.25).abs() < 1e-9 && (k.v - 0.5).abs() < 1e-9,
                "{k:?}"
            );
            v.drag_to(a.x(1.16), m.y(0.52), cx); // same grid cell: no event
            v.release();
        });
        let k = view.read_with(&cx, |v, _| v.curve().keys()[1]);
        assert!(
            (k.t - 1.25).abs() < 1e-9 && (k.v - 0.5).abs() < 1e-9,
            "{k:?}"
        );
        let moved: Vec<_> = events
            .borrow()
            .iter()
            .filter(|e| matches!(e, CurveEvent::KeyMoved { .. }))
            .cloned()
            .collect();
        assert_eq!(moved.len(), 1);
        assert!(matches!(moved[0], CurveEvent::KeyMoved { index: 1, t, v }
            if (t - k.t).abs() < 1e-12 && (v - k.v).abs() < 1e-12));
    }
    #[test]
    fn bypass_frees_the_drag_and_toggling_it_updates_the_preview() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 2.0, 0.0, 1.0, cx));
        view.update(&mut cx.clone(), |v, cx| {
            v.set_snap_grid(Some(0.5), Some(0.5), cx);
            let (a, m) = press_key_1(v);
            v.drag_to(a.x(1.2), m.y(0.4), cx);
            assert_eq!(v.curve().keys()[1].t, 1.0);
            v.set_bypassing(true, cx); // Shift pressed without moving
            let k = v.curve().keys()[1];
            assert!(
                (k.t - 1.2).abs() < 1e-9 && (k.v - 0.4).abs() < 1e-9,
                "{k:?}"
            );
            v.set_bypassing(false, cx);
            let k = v.curve().keys()[1];
            assert_eq!((k.t, k.v), (1.0, 0.5));
            v.release();
            v.set_bypassing(true, cx); // after release: nothing moves
            assert_eq!(v.curve().keys()[1].t, 1.0);
        });
    }
    #[test]
    fn custom_snap_applies_to_moves_and_insert_times_but_not_handles() {
        let cx = gpui_kit::TestAppContext::single();
        let view = cx.update(|cx| CurveView::new(curve(), 0.0, 2.0, 0.0, 1.0, cx));
        view.update(&mut cx.clone(), |v, cx| {
            v.set_snap(
                CurveSnap::custom(|t, v| ((t * 10.0).round() / 10.0, v.min(0.8))),
                cx,
            );
            let (a, m) = press_key_1(v);
            v.drag_to(a.x(1.234), m.y(0.95), cx);
            v.release();
            let k = v.curve().keys()[1];
            assert!(
                (k.t - 1.2).abs() < 1e-9 && (k.v - 0.8).abs() < 1e-9,
                "{k:?}"
            );
            let i = v.insert_at(0.46, cx).expect("inserted");
            let k = v.curve().keys()[i];
            assert!((k.t - 0.5).abs() < 1e-9, "insert time snaps: {k:?}");
            assert!(
                (k.v - v.curve().eval(0.5)).abs() < 1e-9,
                "stays on the curve"
            );
            v.set_snap(CurveSnap::Off, cx);
            assert_eq!(v.snap_point(0.46, 0.33), (0.46, 0.33));
            v.set_snap_bypass(SnapBypass::Never);
            assert!(
                !v.snap_bypass()
                    .held(&gpui_kit::Modifiers::shift().to_modifiers())
            );
        });
    }
    #[test]
    fn value_range_new_swaps_and_widens() {
        let r = ValueRange::new(1.0, -1.0, 100.0);
        assert_eq!((r.lo, r.hi), (-1.0, 1.0));
        let d = ValueRange::new(2.0, 2.0, 100.0);
        assert!(d.y(2.0).is_finite() && d.hi > d.lo);
    }
}

#[cfg(test)]
mod tangent_defaults {
    use super::*;
    #[test]
    fn newly_enabled_bezier_has_separate_pickable_handles() {
        let mut c = Curve::default();
        c.set(crate::Key::new(0., 0., crate::Interp::Linear));
        c.set(crate::Key::new(1., 1., crate::Interp::Linear));
        assert!(tangent_handles(&c, 0).is_none());
        c.set_interpolation(0, crate::Interp::Bezier);
        let handles = tangent_handles(&c, 0).expect("bezier handles");
        assert_eq!(handles[0].1, (-1. / 3., 0.));
        assert_eq!(handles[1].1, (1. / 3., 0.));
    }
}

pub(crate) mod document;
