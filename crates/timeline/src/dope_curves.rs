//! The dope sheet's graph (Curves) mode (#181): value channels drawn over time from the
//! sheet's own [`Store<DopeDoc>`](guiraffe_state::Store) and selection, so a host shows it
//! in place of (or beside) a [`DopeSheet`] without copying channels or keeping two
//! selections in step.
//!
//! - **Shared document.** Edits are [`DopeAction`]s applied to the same store (one undo
//!   history); the sheet shows them at once, and its selection is this graph's selection.
//! - **Host evaluator.** [`DopeCurves::set_evaluator`] draws with the host's own
//!   interpolation (tensioned eases, ...), so the drawn curve matches playback.
//! - **Value axes.** Each channel maps its range onto one shared vertical unit (0 at its
//!   lowest value, 1 at its highest) through an optional [`ValueAxis`] per channel
//!   ([`DopeCurves::set_value_axes`]): channels with different ranges and tapers overlay,
//!   and the labels read in the active channel's values and unit.
//! - **Host gestures and layout.** [`DopeCurves::set_content_handler`] lets a host claim
//!   gestures before built-in edits. [`DopeCurves::set_key_drag_adjuster`] adjusts key
//!   moves for both preview and commit. [`DopeCurves::set_gutter`] moves value labels
//!   out of the plot while keeping the time ruler aligned.
//! - **Handles** show on every selected key whose segment is Bezier and drag as
//!   [`DopeAction::MoveHandle`], through an optional host clamp.
//! - **Tools** ([`CurveTool`]): Select (click, Shift-click, box, drag keys in time and value,
//!   double-click to insert on the active channel), Draw (a freehand stroke on the active
//!   channel becomes one [`DopeAction::DrawKeys`], simplified within a tolerance and snapped
//!   to the time format; Shift draws a straight ramp) and Erase (one
//!   [`DopeAction::RemoveKeys`] per sweep for the keys it crosses).
//! - **Framing**: [`DopeCurves::frame_keys`] (F frames the selection) and
//!   [`DopeCurves::frame_time`] (Home frames the host's range, [`DopeCurves::set_home`]).
//!
//! Every edit emits one [`DopeCurvesEvent`] with its [`Source`]. Register the view on the
//! action bus ([`DopeCurves::register`]) and pointer and keyboard edits go through it, so
//! interceptors and recorders see them.
//!
//! ```ignore
//! let curves = DopeCurves::for_sheet(&sheet, cx);
//! curves.update(cx, |c, cx| c.set_evaluator(Some(Rc::new(|ch, t| my_eval(ch, t))), cx));
//! ```

use crate::live_playhead::{LivePlayhead, PlayheadHandle, PlayheadLayer, playhead_plot, rewatch};
use guiraffe_core::{PaintContext, live::LiveCell};
use std::{collections::BTreeSet, rc::Rc};

use guiraffe_components::gesture::{GestureExt, GestureStep, Gestures, Modifiers};
use guiraffe_core::{
    GuiraffeTheme, Rgb, StateKind, Variant,
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Source,
    },
};
use guiraffe_geometry::ViewTransform;
use guiraffe_gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    MouseButton, ParentElement, PathBuilder, Pixels, Render, Role, Styled, TestSupportExt,
    WeakEntity, Window, canvas, div, point, prelude::*, px,
};
use guiraffe_state::{Selected, Store};

use crate::{
    Axis, Key, PlotSurface, TimeFormat, ValueRange,
    channels::snap_time,
    dope_sheet::{DopeSheet, RULER_H},
    dope_store::{
        ApplyDopeAction, ChannelId, ChannelKind, DopeAction, DopeChange, DopeChannel, DopeDoc,
        HandleSide, KeyMove, KeyRef,
    },
    framing,
    plot::{Ink, PathPoints, Primitive, Stroke},
    stroke,
};
use guiraffe_geometry::{
    Point as PxPoint,
    axis::{ValueAxis, value_ticks_into},
    spatial::{GRAB_HANDLE, pick_nearest},
};

/// The standard key grab radius, in the f64 pixels this view computes in.
const KEY_GRAB: f64 = GRAB_HANDLE as f64;

fn px_point(p: (f64, f64)) -> PxPoint {
    PxPoint::new(p.0 as f32, p.1 as f32)
}

#[path = "dope_curves_model.rs"]
pub mod model;
use model::{ChannelScale, Graph};

/// Samples the host's curve for a channel at a time (what playback hears).
pub type CurveEvaluator = Rc<dyn Fn(&DopeChannel, f64) -> f64>;
/// The value axis of a channel (`None` is linear over its bounds).
pub type ChannelAxes = Rc<dyn Fn(&DopeChannel) -> Option<Rc<dyn ValueAxis>>>;
/// Limits a handle offset `(dt, dv)` before it is sent (the host's own handle rules, such as
/// a normalized range). The model still clamps to the segment and the bounds.
pub type HandleClamp = Rc<dyn Fn(&DopeChannel, KeyRef, HandleSide, (f64, f64)) -> (f64, f64)>;

/// A key drag before snapping. The same displacement applies to all selected keys.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CurveKeyDrag {
    /// The key under the original press.
    pub anchor: KeyRef,
    /// Unsnapped displacement along the time axis, in document units.
    pub delta_time: f64,
    /// Modifiers on this drag update.
    pub modifiers: Modifiers,
}

/// Adjust a default proposal to an absolute (time, value) pair. To bypass snapping,
/// add the drag's raw time delta to the original key's time in the document.
/// Document bounds, locks and collisions still apply to the entire edit.
pub type KeyDragAdjuster = Rc<dyn Fn(&DopeDoc, CurveKeyDrag, KeyMove) -> (f64, f64)>;

/// First refusal on a graph gesture, in graph body pixels. See
/// [`DopeCurves::set_content_handler`].
pub type CurveContentHandler = Rc<dyn Fn(&GestureStep<()>, &mut Window, &mut App) -> bool>;

/// What a press in the graph does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CurveTool {
    /// Select, box-select and drag keys and handles; double-click inserts.
    #[default]
    Select,
    /// Draw a stroke on the active channel; Shift draws a straight ramp.
    Draw,
    /// Remove the keys a sweep crosses.
    Erase,
}

/// A user edit was applied (one per action), and where it came from. Host writes to the
/// store never emit one.
#[derive(Debug, Clone, PartialEq)]
pub struct DopeCurvesEvent {
    pub change: DopeChange,
    pub source: Source,
}

/// The default vertical window, in graph units: every channel's full range with a margin.
const UNIT_WINDOW: (f64, f64) = (-0.05, 1.05);

/// The edit a left press started (previewed until release).
#[derive(Clone)]
enum Edit {
    Keys {
        anchor: KeyRef,
        adjusted: Option<Vec<KeyMove>>,
        from: (f64, f64),
        to: (f64, f64),
    },
    Handle {
        key: KeyRef,
        side: HandleSide,
        at: (f64, f64),
    },
    Box {
        from: (f64, f64),
        to: (f64, f64),
        add: bool,
    },
    Draw {
        channel: ChannelId,
        points: Vec<(f64, f64)>,
        ramp: bool,
    },
    Erase {
        path: Vec<(f64, f64)>,
        hit: BTreeSet<KeyRef>,
    },
}

pub struct DopeCurves {
    store: Store<DopeDoc>,
    doc: Selected<DopeDoc>,
    /// The playhead's live position, painted by the plot below.
    playhead: LivePlayhead,
    playhead_plot: PlotSurface,
    playhead_layer: PlayheadHandle,
    _playhead_link: guiraffe_state::Watch,
    surface: PlotSurface,
    format: TimeFormat,
    shown: Option<Vec<ChannelId>>,
    active: Option<ChannelId>,
    evaluator: Option<CurveEvaluator>,
    axes: Option<ChannelAxes>,
    handle_clamp: Option<HandleClamp>,
    adjust_keys: Option<KeyDragAdjuster>,
    content: Option<CurveContentHandler>,
    captured: Option<CurveContentHandler>,
    gutter: Pixels,
    tool: CurveTool,
    tolerance: f64,
    gesture: Option<Edit>,
    gestures: Gestures<()>,
    body: crate::measure::BodyCell,
    pending_fit: Option<(f64, f64)>,
    home: Option<(f64, f64)>,
    editable: bool,
    focus: FocusHandle,
    focusable: Option<bool>,
    tab_navigation: bool,
    ruler: bool,
    id: Option<ControlId>,
}

impl EventEmitter<DopeCurvesEvent> for DopeCurves {}
impl Focusable for DopeCurves {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Route an input as a bus client would send it (a drag commit as a one-action batch).
fn route(
    view: &WeakEntity<DopeCurves>,
    action: DopeAction,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    match entity.read(cx).id {
        Some(id) => {
            let action = action.to_action();
            let _ =
                ActionBus::dispatch_batch_in(id, std::slice::from_ref(&action), source, window, cx);
        }
        None => {
            entity.update(cx, |v, cx| v.perform(action, source, cx).ok());
        }
    }
}

impl DopeCurves {
    /// The view as the shared [`guiraffe_geometry::ViewTransform`] (time on x, the unit value window on y).
    pub fn transform(&self) -> guiraffe_geometry::ViewTransform {
        self.surface.transform()
    }

    /// Show what `t` (a `Viewport`'s transform) shows: time on x, the unit value window on y. The view keeps its own
    /// pixel size. Nothing happens, and nothing repaints, when it is unchanged.
    pub fn set_transform(&mut self, t: guiraffe_geometry::ViewTransform, cx: &mut Context<Self>) {
        if self.surface.set_transform(&t) {
            cx.notify();
        }
    }

    /// A graph over `store` (the store a [`DopeSheet`] shows), showing `0..length`.
    pub fn new(
        store: Store<DopeDoc>,
        format: TimeFormat,
        length: f64,
        cx: &mut App,
    ) -> Entity<Self> {
        let length = length.max(1e-3);
        cx.new(|cx| {
            let doc = store.select_by(cx, |d: &DopeDoc| d.clone(), DopeDoc::same_but_playhead);
            let playhead = LivePlayhead::new(doc.get(cx).last_seek(), cx);
            let (playhead_plot, playhead_layer) = playhead_plot(
                Axis::new(0., length, 800.),
                PlayheadLayer::new(&playhead, format),
                cx,
            );
            let link = playhead.clone();
            let playhead_link = store.watch(
                crate::dope_store::PLAYHEAD,
                move |at, _| {
                    link.sync(*at);
                },
                cx,
            );
            let mut surface = PlotSurface::timeline(Axis::new(0., length, 800.), format);
            surface.range = Some(ValueRange::new(UNIT_WINDOW.0, UNIT_WINDOW.1, 300.));
            Self {
                store,
                doc,
                playhead,
                playhead_plot,
                playhead_layer,
                _playhead_link: playhead_link,
                surface,
                format,
                shown: None,
                active: None,
                evaluator: None,
                axes: None,
                handle_clamp: None,
                adjust_keys: None,
                content: None,
                captured: None,
                gutter: px(0.),
                tool: CurveTool::Select,
                tolerance: stroke::DRAW_TOLERANCE,
                gesture: None,
                gestures: {
                    let view = cx.weak_entity();
                    Gestures::new(0.)
                        .only(MouseButton::Left)
                        .on_step(move |step, window, cx| Self::step(&view, step, window, cx))
                },
                body: Rc::default(),
                pending_fit: Some((0., length)),
                home: None,
                editable: true,
                focus: cx.focus_handle(),
                focusable: None,
                tab_navigation: true,
                ruler: true,
                id: None,
            }
        })
    }

    /// A graph over `sheet`'s store, time format, live playhead and current view.
    pub fn for_sheet(sheet: &Entity<DopeSheet>, cx: &mut App) -> Entity<Self> {
        let (store, format, axis) = {
            let s = sheet.read(cx);
            (s.store().clone(), s.time_format(), *s.axis())
        };
        let view = Self::new(store, format, axis.end() - axis.start, cx);
        let playhead = sheet.read(cx).playhead_cell();
        view.update(cx, |v, cx| {
            v.set_time_view(axis.start, axis.scale, cx);
            v.set_playhead_cell(playhead, cx);
        });
        view
    }

    /// Register on the window's action bus at `path`: pointer and keyboard edits then go
    /// through the bus.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id =
            ActionBus::register_in(path, view, "dope-curves", Capabilities::SELECT, window, cx);
        view.update(cx, |v, _| v.id = Some(id));
        id
    }

    pub fn control_id(&self) -> Option<ControlId> {
        self.id
    }

    pub fn store(&self) -> &Store<DopeDoc> {
        &self.store
    }

    /// The document as of the last store flush.
    pub fn doc<'a>(&self, cx: &'a App) -> &'a DopeDoc {
        self.doc.get(cx)
    }

    /// Apply a user action from `source`: what the bus, the pointer and the keyboard all
    /// run. Emits one [`DopeCurvesEvent`] and returns the change, or `None` for a no-op.
    pub fn perform(
        &mut self,
        action: DopeAction,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Result<Option<DopeChange>, ActionError> {
        if !self.editable && action.undoable() {
            return Err(ActionError::Disabled);
        }
        let mut next = self.doc(cx).clone();
        let stored = next.playhead();
        let Some(change) = next.apply(action.clone()) else {
            return Ok(None);
        };
        let seek = matches!(change, DopeChange::Seek { .. });
        if let DopeChange::Seek { time } = change
            && self.playhead.is_at(time, stored)
        {
            return Ok(None);
        }
        // A seek moves the live playhead through the store's watch, as `SetPlayhead` does.
        self.store.dispatch_now(ApplyDopeAction(action), cx);
        cx.emit(DopeCurvesEvent {
            change: change.clone(),
            source,
        });
        if !seek {
            cx.notify();
        }
        Ok(Some(change))
    }

    /// Where the playhead is now: its live position. [`DopeDoc::playhead`] is where the last
    /// seek put it.
    pub fn playhead(&self) -> f64 {
        self.playhead.get()
    }

    /// The playhead's live position. Write it from any thread during playback
    /// (`curves.read(cx).playhead_cell().set(seconds)`): only the playhead repaints, no curve,
    /// key or handle. A seek (by the user, or `SetPlayhead` in the store) also writes it.
    pub fn playhead_cell(&self) -> LiveCell<f64> {
        self.playhead.cell()
    }

    /// Read the playhead from `cell` instead, so editors and rulers share one transport
    /// position.
    pub fn set_playhead_cell(&mut self, cell: LiveCell<f64>, cx: &mut Context<Self>) {
        let old = self.playhead.replace(cell.clone());
        rewatch(&self.playhead_layer, &old, &cell, cx);
    }

    // ----- host setters (no events) -----

    /// Show these channels, in this order (value channels only; hidden ones are skipped).
    /// `None` shows every visible value channel.
    pub fn set_shown(&mut self, channels: Option<Vec<ChannelId>>, cx: &mut Context<Self>) {
        if self.shown != channels {
            self.shown = channels;
            cx.notify();
        }
    }

    /// The channel the draw tool writes, double-click inserts on and the labels read
    /// (`None`: the first shown channel).
    pub fn set_active(&mut self, channel: Option<ChannelId>, cx: &mut Context<Self>) {
        if self.active != channel {
            self.active = channel;
            cx.notify();
        }
    }

    /// Draw curves with the host's evaluator (`None`: [`crate::dope_store::ChannelCurve::value_at`]).
    pub fn set_evaluator(&mut self, evaluator: Option<CurveEvaluator>, cx: &mut Context<Self>) {
        self.evaluator = evaluator;
        cx.notify();
    }

    /// Each channel's value axis (log, taper, host units; `None`: linear for all).
    pub fn set_value_axes(&mut self, axes: Option<ChannelAxes>, cx: &mut Context<Self>) {
        self.axes = axes;
        cx.notify();
    }

    /// Limit handle offsets before they are sent.
    pub fn set_handle_clamp(&mut self, clamp: Option<HandleClamp>, cx: &mut Context<Self>) {
        self.handle_clamp = clamp;
        cx.notify();
    }

    /// Adjust the selected keys on each drag update. Preview and release use the
    /// same adjusted moves, even when the host changes its snap grid before release.
    /// Pass `None` to restore the time format's snap for subsequent updates.
    pub fn set_key_drag_adjuster(&mut self, adjust: Option<KeyDragAdjuster>) {
        self.adjust_keys = adjust;
    }

    /// Offer each left press to the host before selection, handle and tool edits.
    /// Return true on press to own all steps through click, release or cancellation,
    /// even outside the graph. The original handler keeps a captured gesture through
    /// its last step if replaced. It can read the view via a weak entity, for example
    /// to test grips of a transform box drawn with [`Self::add_layer`].
    pub fn set_content_handler(&mut self, handler: Option<CurveContentHandler>) {
        self.content = handler;
    }

    /// Reserve a left gutter for value labels. The ruler, plot, playhead and input
    /// origin move together. Zero (the default) overlays the labels on the graph.
    /// [`Self::key_point`] and gesture coordinates stay relative to the graph body.
    pub fn set_gutter(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let width = if f32::from(width).is_finite() {
            width.max(px(0.))
        } else {
            px(0.)
        };
        if self.gutter != width {
            self.gutter = width;
            cx.notify();
        }
    }

    pub fn tool(&self) -> CurveTool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: CurveTool, cx: &mut Context<Self>) {
        if self.tool != tool {
            self.tool = tool;
            self.gesture = None;
            cx.notify();
        }
    }

    /// How far (pixels) a drawn point may be from the simplified stroke (default
    /// [`stroke::DRAW_TOLERANCE`]).
    pub fn set_draw_tolerance(&mut self, pixels: f64) {
        self.tolerance = if pixels.is_finite() {
            pixels.max(0.0)
        } else {
            stroke::DRAW_TOLERANCE
        };
    }

    /// The range Home frames, such as the clip's time bounds (`None`: all shown keys).
    pub fn set_home(&mut self, range: Option<(f64, f64)>) {
        self.home = range;
    }

    pub fn set_editable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.editable = on;
        self.gesture = None;
        cx.notify();
    }

    pub fn set_focusable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.focusable = Some(on);
        cx.notify();
    }

    /// Whether Tab and Shift-Tab move focus out of the focused graph (on by default); see
    /// [`crate::keys::KEEPS_TAB`].
    pub fn set_tab_navigation(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tab_navigation != on {
            self.tab_navigation = on;
            cx.notify();
        }
    }

    /// Show the time ruler above the graph (on by default; off when the host lines the
    /// graph up under the sheet's own ruler).
    pub fn set_show_ruler(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ruler != on {
            self.ruler = on;
            cx.notify();
        }
    }

    /// Draw behind the curves (for example to shade a time range or repetitions).
    /// The layer's [`crate::plot::PlotContext`] excludes the gutter. Skip the header
    /// pass to shade only the graph.
    pub fn add_layer(&mut self, layer: impl crate::Layer, cx: &mut Context<Self>) {
        self.surface.add_layer(layer);
        cx.notify();
    }

    // ----- view -----

    pub fn axis(&self) -> &Axis {
        &self.surface.axis
    }

    pub fn time_format(&self) -> TimeFormat {
        self.format
    }

    /// Host write: show time from `start` at `scale` seconds per pixel (to line up with
    /// the sheet). No event.
    pub fn set_time_view(&mut self, start: f64, scale: f64, cx: &mut Context<Self>) {
        let mut axis = self.surface.axis;
        if start.is_finite() && scale.is_finite() && scale > 0.0 {
            axis.start = start;
            axis.scale = scale.clamp(axis.min_scale, axis.max_scale);
        }
        if axis != self.surface.axis {
            self.surface.axis = axis;
            self.pending_fit = None;
            cx.notify();
        }
    }

    fn window(&self) -> ValueRange {
        self.surface
            .range
            .unwrap_or(ValueRange::new(UNIT_WINDOW.0, UNIT_WINDOW.1, 300.))
    }

    /// The vertical window in graph units: 0 is each channel's lowest value, 1 its highest.
    pub fn value_window(&self) -> (f64, f64) {
        let w = self.window();
        (w.lo, w.hi)
    }

    /// Host write: the vertical window in graph units (no event).
    pub fn set_value_window(&mut self, lo: f64, hi: f64, cx: &mut Context<Self>) {
        let w = ValueRange::new(lo, hi, self.window().height);
        if self.surface.range != Some(w) {
            self.surface.range = Some(w);
            cx.notify();
        }
    }

    /// The values `channel` shows at the bottom and top edges.
    pub fn channel_value_window(&self, channel: ChannelId, cx: &App) -> Option<(f64, f64)> {
        let c = self.doc(cx).channel(channel)?;
        let scale = self.scale(c);
        let w = self.window();
        Some((scale.value(w.lo), scale.value(w.hi)))
    }

    /// Host write: show `t0..=t1` with a small margin (Home). No event.
    pub fn frame_time(&mut self, t0: f64, t1: f64, cx: &mut Context<Self>) {
        let axis = self.surface.axis;
        let Some((a, b)) = framing::time_window(t0, t1, axis.end() - axis.start) else {
            return;
        };
        if crate::measure::width(&self.body).is_some() {
            self.surface.fit(a, b, framing::FRAME_MARGIN);
            self.pending_fit = None;
        } else {
            self.pending_fit = Some((a, b));
        }
        cx.notify();
    }

    /// Host write: show `keys` in time and value (F). One key keeps the current zoom,
    /// centred on it. Returns whether any key is shown here. No event.
    pub fn frame_keys(&mut self, keys: &[KeyRef], cx: &mut Context<Self>) -> bool {
        let doc = self.doc(cx).clone();
        let found: Vec<(f64, f64)> = keys
            .iter()
            .filter_map(|k| {
                let c = doc.channel(k.channel).filter(|c| self.is_shown(c))?;
                let key = c.curve.key(k.key)?;
                Some((key.key.t, self.scale(c).unit(key.key.v)))
            })
            .collect();
        let (Some(times), Some(units)) = (
            framing::span(found.iter().map(|p| p.0)),
            framing::span(found.iter().map(|p| p.1)),
        ) else {
            return false;
        };
        let w = self.window();
        if let Some((lo, hi)) = framing::value_window(units.0, units.1, w.hi - w.lo) {
            self.surface.range = Some(ValueRange::new(lo, hi, w.height));
        }
        self.frame_time(times.0, times.1, cx);
        true
    }

    /// Frame the selected keys (F).
    pub fn frame_selected(&mut self, cx: &mut Context<Self>) -> bool {
        let keys: Vec<KeyRef> = self.doc(cx).selection.iter().copied().collect();
        self.frame_keys(&keys, cx)
    }

    /// Frame the home range, else every shown key, and the full value range (Home).
    pub fn frame_home(&mut self, cx: &mut Context<Self>) {
        let range = self.home.or_else(|| {
            let doc = self.doc(cx);
            framing::span(
                self.shown_channels(doc)
                    .iter()
                    .flat_map(|c| c.curve.keys().iter().map(|k| k.key.t)),
            )
        });
        let height = self.window().height;
        self.surface.range = Some(ValueRange::new(UNIT_WINDOW.0, UNIT_WINDOW.1, height));
        match range {
            Some((a, b)) => self.frame_time(a, b, cx),
            None => cx.notify(),
        }
    }

    /// Where `key` is drawn, in pixels from the graph body's top left (for host tooltips
    /// and tests). `None` when it isn't on a shown channel.
    pub fn key_point(&self, key: KeyRef, cx: &App) -> Option<(f64, f64)> {
        let c = self
            .doc(cx)
            .channel(key.channel)
            .filter(|c| self.is_shown(c))?;
        let k = c.curve.key(key.key)?;
        Some(self.graph().point(&self.scale(c), k.key.t, k.key.v))
    }

    /// Where `key`'s handle grip on `side` is drawn, when it shows (the key is selected and
    /// the segment on that side is Bezier).
    pub fn handle_point(&self, key: KeyRef, side: HandleSide, cx: &App) -> Option<(f64, f64)> {
        let doc = self.doc(cx);
        if !doc.selection.contains(&key) {
            return None;
        }
        let c = doc.channel(key.channel).filter(|c| self.is_shown(c))?;
        let i = c.curve.index_of(key.key)?;
        let k = c.curve.keys().get(i)?.key;
        let [incoming, outgoing] = model::handle_offsets(c.curve.keys(), i);
        let (dt, dv) = match side {
            HandleSide::In => incoming,
            HandleSide::Out => outgoing,
        }?;
        Some(self.graph().point(&self.scale(c), k.t + dt, k.v + dv))
    }

    // ----- model helpers -----

    fn is_shown(&self, c: &DopeChannel) -> bool {
        c.kind == ChannelKind::Value
            && c.visible
            && !c.group
            && self.shown.as_ref().is_none_or(|ids| ids.contains(&c.id))
    }

    /// The channels drawn, in order.
    fn shown_channels<'a>(&self, doc: &'a DopeDoc) -> Vec<&'a DopeChannel> {
        match &self.shown {
            Some(ids) => ids
                .iter()
                .filter_map(|id| doc.channel(*id))
                .filter(|c| self.is_shown(c))
                .collect(),
            None => doc
                .channels()
                .iter()
                .map(|c| &**c)
                .filter(|c| self.is_shown(c))
                .collect(),
        }
    }

    /// The channel the draw tool writes.
    pub fn active_channel(&self, cx: &App) -> Option<ChannelId> {
        let doc = self.doc(cx);
        let shown = self.shown_channels(doc);
        self.active
            .filter(|id| shown.iter().any(|c| c.id == *id))
            .or_else(|| shown.first().map(|c| c.id))
    }

    fn scale(&self, c: &DopeChannel) -> ChannelScale {
        ChannelScale::new(c.curve.bounds, self.axes.as_ref().and_then(|f| f(c)))
    }

    fn graph(&self) -> Graph {
        Graph {
            axis: self.surface.axis,
            window: self.window(),
        }
    }

    fn eval(&self, c: &DopeChannel, t: f64) -> f64 {
        match &self.evaluator {
            Some(f) => f(c, t),
            None => c.curve.value_at(t),
        }
    }

    fn local(&self, p: guiraffe_gpui::Point<Pixels>) -> (f64, f64) {
        let b = self.body.get();
        (
            f64::from(f32::from(p.x - b.origin.x)),
            f64::from(f32::from(p.y - b.origin.y)),
        )
    }

    /// The handle grip of a selected key under `(x, y)`.
    fn handle_at(&self, doc: &DopeDoc, x: f64, y: f64) -> Option<(KeyRef, HandleSide)> {
        let graph = self.graph();
        let mut grips = Vec::new();
        for k in doc.selection.iter() {
            let Some(c) = doc.channel(k.channel).filter(|c| self.is_shown(c)) else {
                continue;
            };
            let Some(i) = c.curve.index_of(k.key) else {
                continue;
            };
            let Some(key) = c.curve.keys().get(i).map(|k| k.key) else {
                continue;
            };
            let scale = self.scale(c);
            for (offset, side) in model::handle_offsets(c.curve.keys(), i)
                .into_iter()
                .zip(model::SIDES)
            {
                if let Some((dt, dv)) = offset {
                    grips.push((*k, side, graph.point(&scale, key.t + dt, key.v + dv)));
                }
            }
        }
        pick_nearest(
            grips.iter().map(|g| ((g.0, g.1), px_point(g.2))),
            px_point((x, y)),
            GRAB_HANDLE,
        )
    }

    fn key_at(&self, doc: &DopeDoc, x: f64, y: f64) -> Option<KeyRef> {
        let graph = self.graph();
        let shown = self.shown_channels(doc);
        let scales: Vec<ChannelScale> = shown.iter().map(|c| self.scale(c)).collect();
        // The last drawn channel is on top.
        shown.iter().zip(&scales).rev().find_map(|(c, scale)| {
            let keys = c.curve.keys();
            let range = model::visible(keys, &graph.axis, KEY_GRAB);
            model::pick(
                &graph,
                keys.get(range)
                    .unwrap_or(&[])
                    .iter()
                    .map(|k| (scale, *c, k)),
                x,
                y,
                KEY_GRAB,
            )
        })
    }

    fn key_moves(&self, doc: &DopeDoc, dx: f64, dy: f64) -> Vec<KeyMove> {
        let picked: Vec<(&DopeChannel, ChannelScale, &crate::dope_store::DopeKey)> = doc
            .selection
            .iter()
            .filter_map(|k| {
                let c = doc.channel(k.channel).filter(|c| self.is_shown(c))?;
                Some((c, self.scale(c), c.curve.key(k.key)?))
            })
            .collect();
        model::drag_moves(
            &self.graph(),
            self.format,
            picked.iter().map(|(c, s, k)| (*c, s, *k)),
            dx,
            dy,
        )
    }

    /// The edit the current gesture would commit (also what the preview draws).
    fn pending(&self, doc: &DopeDoc) -> Option<DopeAction> {
        let graph = self.graph();
        match self.gesture.as_ref()? {
            Edit::Keys {
                from, to, adjusted, ..
            } => {
                if from == to {
                    return None;
                }
                let moves = adjusted
                    .clone()
                    .unwrap_or_else(|| self.key_moves(doc, to.0 - from.0, to.1 - from.1));
                Some(DopeAction::MoveKeys(moves))
            }
            Edit::Handle { key, side, at } => {
                let c = doc.channel(key.channel)?;
                let k = c.curve.key(key.key)?;
                let mut offset = model::handle_offset_at(&graph, &self.scale(c), k, at.0, at.1);
                if let Some(clamp) = &self.handle_clamp {
                    offset = clamp(c, *key, *side, offset);
                }
                Some(DopeAction::MoveHandle {
                    key: *key,
                    side: *side,
                    dt: offset.0,
                    dv: offset.1,
                })
            }
            Edit::Box { from, to, add } => {
                let shown = self.shown_channels(doc);
                let scales: Vec<ChannelScale> = shown.iter().map(|c| self.scale(c)).collect();
                let keys = model::boxed(
                    &graph,
                    shown
                        .iter()
                        .zip(&scales)
                        .flat_map(|(c, s)| c.curve.keys().iter().map(move |k| (s, *c, k))),
                    *from,
                    *to,
                );
                Some(DopeAction::Select { keys, add: *add })
            }
            Edit::Draw {
                channel,
                points,
                ramp,
            } => {
                let c = doc.channel(*channel)?;
                let scale = self.scale(c);
                let line = if *ramp {
                    stroke::ramp(points)
                } else {
                    stroke::simplify(&stroke::monotonic(points), self.tolerance)
                };
                let keys: Vec<Key> = line
                    .iter()
                    .map(|(x, y)| {
                        Key::new(
                            snap_time(graph.t(*x), self.format).max(0.0),
                            c.curve.bounds.clamp(scale.value(graph.u(*y))),
                            c.curve.default_interp,
                        )
                    })
                    .collect();
                (!keys.is_empty()).then_some(DopeAction::DrawKeys {
                    channel: *channel,
                    keys,
                })
            }
            Edit::Erase { hit, .. } => {
                (!hit.is_empty()).then(|| DopeAction::RemoveKeys(hit.iter().copied().collect()))
            }
        }
    }

    /// Keys on shown, editable channels that the last erase segment crossed.
    fn erase_hits(&self, doc: &DopeDoc, segment: &[(f64, f64)], hit: &mut BTreeSet<KeyRef>) {
        let graph = self.graph();
        for c in self.shown_channels(doc) {
            if !doc.editable(c.id) {
                continue;
            }
            let scale = self.scale(c);
            let keys = c.curve.keys();
            let range = model::visible(keys, &graph.axis, KEY_GRAB);
            for k in keys.get(range).unwrap_or(&[]) {
                if stroke::crossed(segment, graph.point(&scale, k.key.t, k.key.v), KEY_GRAB) {
                    hit.insert(KeyRef {
                        channel: c.id,
                        key: k.id,
                    });
                }
            }
        }
    }

    /// One step of the left-button gesture (positions local to the body).
    fn step(view: &WeakEntity<Self>, step: GestureStep<()>, window: &mut Window, cx: &mut App) {
        let Some(this) = view.upgrade() else { return };
        // Call outside the view update so a host may read the graph or dispatch edits.
        if let Some(handler) = this.read(cx).captured.clone() {
            if matches!(
                step,
                GestureStep::End(_)
                    | GestureStep::Click(_)
                    | GestureStep::Cancel(_)
                    | GestureStep::PressCancel(_)
            ) {
                this.update(cx, |this, _| this.captured = None);
            }
            handler(&step, window, cx);
            return;
        }
        if matches!(step, GestureStep::Press(_))
            && let Some(handler) = this.read(cx).content.clone()
            && handler(&step, window, cx)
        {
            this.update(cx, |this, _| {
                this.gesture = None;
                this.captured = Some(handler);
            });
            return;
        }
        let xy = |p: guiraffe_gpui::Point<Pixels>| {
            (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)))
        };
        let action = this.update(cx, |this, cx| match step {
            GestureStep::Press(p) => {
                let (x, y) = xy(p.position);
                let action = this.press(x, y, p.modifiers.shift, p.click_count, cx);
                cx.notify();
                action
            }
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                let (x, y) = xy(d.position);
                if this.drag_to(x, y, d.modifiers, cx) {
                    cx.notify();
                }
                None
            }
            GestureStep::End(_) | GestureStep::Click(_) => {
                let action = this.release(cx);
                cx.notify();
                action
            }
            GestureStep::Cancel(_) => {
                if this.gesture.take().is_some() {
                    cx.notify();
                }
                None
            }
            GestureStep::None | GestureStep::PressCancel(_) => None,
        });
        if let Some(action) = action {
            route(view, action, Source::Pointer, window, cx);
        }
    }

    /// A press at body-local `(x, y)`: starts a gesture, or returns an immediate edit.
    pub(crate) fn press(
        &mut self,
        x: f64,
        y: f64,
        shift: bool,
        clicks: usize,
        cx: &App,
    ) -> Option<DopeAction> {
        self.gesture = None;
        let doc = self.doc(cx).clone();
        let can_edit = self.editable;
        let editable = |id: ChannelId| can_edit && doc.editable(id);
        match self.tool {
            CurveTool::Select => {
                if let Some((key, side)) = self.handle_at(&doc, x, y)
                    && editable(key.channel)
                {
                    self.gesture = Some(Edit::Handle {
                        key,
                        side,
                        at: (x, y),
                    });
                    return None;
                }
                if let Some(key) = self.key_at(&doc, x, y) {
                    let selected = doc.selection.contains(&key);
                    if editable(key.channel) && (selected || !shift) {
                        self.gesture = Some(Edit::Keys {
                            anchor: key,
                            adjusted: None,
                            from: (x, y),
                            to: (x, y),
                        });
                    }
                    if shift || !selected {
                        return Some(DopeAction::Select {
                            keys: vec![key],
                            add: shift,
                        });
                    }
                    return None;
                }
                if clicks >= 2
                    && let Some(channel) = self.active_channel(cx).filter(|id| editable(*id))
                    && let Some(c) = doc.channel(channel)
                {
                    let graph = self.graph();
                    return Some(DopeAction::InsertKey {
                        channel,
                        t: snap_time(graph.t(x), self.format).max(0.0),
                        value: Some(self.scale(c).value(graph.u(y))),
                    });
                }
                self.gesture = Some(Edit::Box {
                    from: (x, y),
                    to: (x, y),
                    add: shift,
                });
                None
            }
            CurveTool::Draw => {
                if let Some(channel) = self.active_channel(cx).filter(|id| editable(*id)) {
                    self.gesture = Some(Edit::Draw {
                        channel,
                        points: vec![(x, y)],
                        ramp: shift,
                    });
                }
                None
            }
            CurveTool::Erase => {
                if self.editable {
                    let mut hit = BTreeSet::new();
                    self.erase_hits(&doc, &[(x, y)], &mut hit);
                    self.gesture = Some(Edit::Erase {
                        path: vec![(x, y)],
                        hit,
                    });
                }
                None
            }
        }
    }

    /// Continue the gesture to body-local `(x, y)` (a preview until release).
    fn drag_to(&mut self, x: f64, y: f64, modifiers: Modifiers, cx: &App) -> bool {
        let doc = self.doc(cx).clone();
        let adjusted = if let Some(Edit::Keys { anchor, from, .. }) = &self.gesture
            && let Some(adjust) = &self.adjust_keys
            && *from != (x, y)
        {
            let dx = x - from.0;
            let drag = CurveKeyDrag {
                anchor: *anchor,
                delta_time: dx * self.surface.axis.scale,
                modifiers,
            };
            let mut moves = self.key_moves(&doc, dx, y - from.1);
            for proposed in &mut moves {
                (proposed.t, proposed.v) = adjust(&doc, drag, *proposed);
            }
            Some(moves)
        } else {
            None
        };
        let mut erase = None;
        match &mut self.gesture {
            None => return false,
            Some(Edit::Keys {
                to,
                adjusted: preview,
                ..
            }) => {
                *to = (x, y);
                *preview = adjusted;
            }
            Some(Edit::Box { to, .. }) | Some(Edit::Handle { at: to, .. }) => *to = (x, y),
            Some(Edit::Draw { points, ramp, .. }) => {
                points.push((x, y));
                *ramp = modifiers.shift;
            }
            Some(Edit::Erase { path, .. }) => {
                let last = path.last().copied().unwrap_or((x, y));
                path.push((x, y));
                erase = Some([last, (x, y)]);
            }
        }
        if let Some(segment) = erase {
            let mut found = BTreeSet::new();
            self.erase_hits(&doc, &segment, &mut found);
            if let Some(Edit::Erase { hit, .. }) = &mut self.gesture {
                hit.extend(found);
            }
        }
        true
    }

    /// End the gesture: the edit to commit, if any.
    pub(crate) fn release(&mut self, cx: &App) -> Option<DopeAction> {
        let action = self.pending(self.doc(cx));
        self.gesture = None;
        action
    }

    /// The keyboard map: Delete removes the selection, F frames it, Home frames the home
    /// range, Ctrl+A selects every shown key, Escape cancels a gesture.
    fn key_down(
        &mut self,
        e: &guiraffe_gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> Option<DopeAction> {
        let m = &e.keystroke.modifiers;
        let doc = self.doc(cx).clone();
        match e.keystroke.key.as_str() {
            "delete" | "backspace" => Some(DopeAction::RemoveKeys(
                doc.selection
                    .iter()
                    .copied()
                    .filter(|k| doc.channel(k.channel).is_some_and(|c| self.is_shown(c)))
                    .collect(),
            )),
            "a" if m.control || m.platform => Some(DopeAction::Select {
                keys: self
                    .shown_channels(&doc)
                    .iter()
                    .flat_map(|c| {
                        c.curve.keys().iter().map(|k| KeyRef {
                            channel: c.id,
                            key: k.id,
                        })
                    })
                    .collect(),
                add: false,
            }),
            "f" => {
                self.frame_selected(cx);
                None
            }
            "home" => {
                self.frame_home(cx);
                None
            }
            "escape" => {
                if self.gesture.take().is_some() {
                    cx.notify();
                }
                None
            }
            _ => None,
        }
    }
}

impl Observe for DopeCurves {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(guiraffe_core::widget_value::Value::Num(self.playhead())),
            disabled: Some(!self.editable),
            ..Default::default()
        }
    }
}

impl Drive for DopeCurves {
    type Action = DopeAction;
    type Output = crate::dope_sheet::DopeOutcome;
    fn decode(action: &Action) -> Result<DopeAction, ActionError> {
        DopeAction::decode(action)
    }
    fn apply(
        &mut self,
        action: DopeAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<crate::dope_sheet::DopeOutcome, ActionError> {
        let source = cx.source();
        self.perform(action, source, cx)
            .map(crate::dope_sheet::DopeOutcome)
    }
}

/// What one frame paints, computed in render from the document and the gesture.
/// A sampled curve: its polyline, colour and whether it is the active channel.
struct Scene {
    /// Channel curves as plot polylines, in pixels (painted under the keys).
    curves: Vec<Primitive>,
    /// `(x, y, selected, marked for erasing, colour)`.
    keys: Vec<(f64, f64, bool, bool, guiraffe_gpui::Hsla)>,
    /// The handles, over the keys and under the playhead.
    overlay: Vec<Primitive>,
    /// The box selection and value labels, over the playhead.
    front: Vec<Primitive>,
    gutter: Vec<Primitive>,
    /// The draw or erase stroke being made, as a plot polyline in pixels (painted on top).
    stroke: Vec<Primitive>,
    background: Rgb,
}

impl DopeCurves {
    fn scene(&self, doc: &DopeDoc, theme: &GuiraffeTheme, width: f64) -> Scene {
        let background = theme.surfaces().body;
        let graph = self.graph();
        // The preview: the document with the pending edit applied.
        let preview;
        let doc = match self.pending(doc) {
            Some(action @ (DopeAction::MoveKeys(_) | DopeAction::MoveHandle { .. })) => {
                let mut next = doc.clone();
                next.apply(action);
                preview = next;
                &preview
            }
            _ => doc,
        };
        let marked: BTreeSet<KeyRef> = match &self.gesture {
            Some(Edit::Erase { hit, .. }) => hit.clone(),
            _ => BTreeSet::new(),
        };
        let active = self.active_channel_in(doc);
        let mut scene = Scene {
            curves: Vec::new(),
            keys: Vec::new(),
            overlay: Vec::new(),
            front: Vec::new(),
            gutter: Vec::new(),
            stroke: Vec::new(),
            background,
        };
        let samples = (width / 2.).ceil().max(1.) as usize;
        for c in self.shown_channels(doc) {
            let scale = self.scale(c);
            let ink = Ink::Color(c.color).resolve(theme, background).to_hsla();
            if !c.curve.keys().is_empty() {
                let points = PathPoints::sample(0.0..width, samples + 1, |x| {
                    graph.y(scale.unit(self.eval(c, graph.t(x))))
                });
                let stroke = if Some(c.id) == active {
                    Stroke::bold(Ink::Color(c.color))
                } else {
                    Stroke::trace(Ink::Color(c.color))
                };
                scene.curves.push(Primitive::Polyline { points, stroke });
            }
            let keys = c.curve.keys();
            let range = model::visible(keys, &graph.axis, KEY_GRAB);
            for (i, k) in keys.iter().enumerate().take(range.end).skip(range.start) {
                let r = KeyRef {
                    channel: c.id,
                    key: k.id,
                };
                let (x, y) = graph.point(&scale, k.key.t, k.key.v);
                let selected = doc.selection.contains(&r);
                scene.keys.push((x, y, selected, marked.contains(&r), ink));
                if selected {
                    let dragging = |side| matches!(&self.gesture, Some(Edit::Handle { key, side: s, .. }) if *key == r && *s == side);
                    for (offset, side) in
                        model::handle_offsets(keys, i).into_iter().zip(model::SIDES)
                    {
                        if let Some((dt, dv)) = offset {
                            scene.overlay.push(Primitive::Handle {
                                anchor: (x, y),
                                at: graph.point(&scale, k.key.t + dt, k.key.v + dv),
                                ink: Ink::Color(c.color),
                                active: dragging(side),
                            });
                        }
                    }
                }
            }
        }
        // Gesture feedback.
        match &self.gesture {
            Some(Edit::Box { from, to, .. }) => {
                let (a, b) = (*from, *to);
                for (p, q) in [
                    ((a.0, a.1), (b.0, a.1)),
                    ((b.0, a.1), (b.0, b.1)),
                    ((b.0, b.1), (a.0, b.1)),
                    ((a.0, b.1), (a.0, a.1)),
                ] {
                    scene.front.push(Primitive::Line {
                        from: p,
                        to: q,
                        ink: Ink::Accent,
                    });
                }
            }
            Some(Edit::Draw { points, ramp, .. }) => {
                scene.stroke = drawn(if *ramp {
                    stroke::ramp(points)
                } else {
                    points.clone()
                });
            }
            Some(Edit::Erase { path, .. }) => scene.stroke = drawn(path.clone()),
            _ => {}
        }
        // Value labels in the active channel's values and unit.
        if let Some(c) = active.and_then(|id| doc.channel(id)) {
            let scale = self.scale(c);
            let mut text = String::new();
            let mut ticks = Vec::new();
            let (labels, width) = if self.gutter > px(0.) {
                (&mut scene.gutter, f64::from(f32::from(self.gutter)))
            } else {
                (&mut scene.front, width)
            };
            value_ticks_into(&graph.window, 48., &mut ticks);
            for &u in &ticks {
                scale.label(c, scale.value(u), &mut text);
                let y = (graph.y(u) - 8.).clamp(2., (graph.window.height - 18.).max(2.));
                labels.push(Primitive::Rect {
                    x: 2.,
                    y,
                    w: (text.len() as f64 * 7. + 8.).min(width),
                    h: 16.,
                    ink: Ink::LabelBackground,
                });
                labels.push(Primitive::Text {
                    x: 6.,
                    y,
                    text: text.clone().into(),
                    ink: Ink::Dimmed,
                });
            }
        }
        scene
    }

    fn active_channel_in(&self, doc: &DopeDoc) -> Option<ChannelId> {
        let shown = self.shown_channels(doc);
        self.active
            .filter(|id| shown.iter().any(|c| c.id == *id))
            .or_else(|| shown.first().map(|c| c.id))
    }
}

/// Paints the curves, keys and handles.
fn paint_scene(scene: &Scene, p: &mut PaintContext<'_>) {
    let (b, theme) = (p.bounds(), p.theme());
    let at = |x: f64, y: f64| point(b.origin.x + px(x as f32), b.origin.y + px(y as f32));
    let pixels = ViewTransform::IDENTITY;
    crate::plot::paint(&scene.curves, pixels, scene.background, p);
    let text = theme.surfaces().text.to_hsla();
    let dimmed = theme.surfaces().dimmed.to_hsla();
    for (x, y, selected, marked, color) in &scene.keys {
        let r = if *selected { 6. } else { 4. };
        let mut path = PathBuilder::fill();
        path.move_to(at(*x, y - r));
        path.line_to(at(x + r, *y));
        path.line_to(at(*x, y + r));
        path.line_to(at(x - r, *y));
        path.close();
        if let Ok(path) = path.build() {
            let fill = if *marked {
                dimmed
            } else if *selected {
                text
            } else {
                *color
            };
            p.paint_path(path, fill);
        }
    }
    crate::plot::paint(&scene.overlay, pixels, scene.background, p);
}

/// Paints what goes over the playhead: labels and gesture feedback.
fn paint_front(scene: &Scene, p: &mut PaintContext<'_>) {
    let pixels = ViewTransform::IDENTITY;
    crate::plot::paint(&scene.front, pixels, scene.background, p);
    crate::plot::paint(&scene.stroke, pixels, scene.background, p);
}

/// A draw or erase stroke (pixels) as a polyline; nothing for fewer than two points.
fn drawn(points: Vec<(f64, f64)>) -> Vec<Primitive> {
    if points.len() < 2 {
        return Vec::new();
    }
    vec![Primitive::Polyline {
        points: points.into(),
        stroke: Stroke::trace(Ink::Accent),
    }]
}

impl Render for DopeCurves {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        let b = self.body.get();
        let (w, h) = (
            f64::from(f32::from(b.size.width)),
            f64::from(f32::from(b.size.height)),
        );
        if w > 0. && h > 0. {
            self.surface.axis.set_width(w);
            let mut range = self.window();
            range.height = h;
            self.surface.range = Some(range);
            if let Some((a, b)) = self.pending_fit.take() {
                self.surface.fit(a, b, framing::FRAME_MARGIN);
            }
        }
        let scene = Rc::new(self.scene(&self.doc(cx).clone(), &theme, w.max(1.)));
        let body = self.body.clone();
        let owner = cx.entity_id();
        let view = cx.weak_entity();
        let tab = guiraffe_core::tab_stop(self.focusable);
        let ring_on = guiraffe_core::ring_visible(&self.focus, window);
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let key_context = if self.tab_navigation {
            "TimelineDopeCurves"
        } else {
            "TimelineDopeCurves GrKeepsTab"
        };
        let cursor = match self.tool {
            CurveTool::Select => guiraffe_gpui::CursorStyle::Arrow,
            CurveTool::Draw | CurveTool::Erase => guiraffe_gpui::CursorStyle::Crosshair,
        };
        let front = scene.clone();
        let labels = scene.clone();
        let gutter = self.gutter;
        self.playhead_plot.axis = self.surface.axis;
        let graph = div()
            .id("dope-curves-body")
            .test_support()
            .debug_selector(|| "dope-curves-body".into())
            .relative()
            .flex_1()
            .when(gutter > px(0.), |el| el.ml(gutter))
            .overflow_hidden()
            .cursor(cursor)
            .on_scroll(cx.listener(|this, e: &guiraffe_gpui::ScrollEvent, _, cx| {
                let d = e.delta.pixel_delta(px(16.));
                let (x, y) = this.local(e.position);
                let (dx, dy) = (f64::from(f32::from(d.x)), f64::from(f32::from(d.y)));
                let changed = if e.modifiers.shift || e.modifiers.alt {
                    let mut w = this.window();
                    let span = w.hi - w.lo;
                    if e.modifiers.alt {
                        // Zoom values about the pointer.
                        let anchor = w.v(y);
                        let f = (1. + dy * 0.002).max(0.1);
                        w = ValueRange::new(
                            anchor - (anchor - w.lo) / f,
                            anchor + (w.hi - anchor) / f,
                            w.height,
                        );
                    } else {
                        let du = dy / w.height.max(1.) * span;
                        w = ValueRange::new(w.lo + du, w.hi + du, w.height);
                    }
                    let changed = this.surface.range != Some(w);
                    this.surface.range = Some(w);
                    changed
                } else {
                    this.surface
                        .navigate(x, dx, dy, e.modifiers.control || e.modifiers.platform)
                };
                if changed {
                    cx.notify();
                }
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
            .child(self.surface.element(theme.clone(), false, 1., 0.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| {
                        paint_scene(&scene, &mut PaintContext::new(b, window, cx))
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(self.playhead_plot.element(theme.clone(), false, 1., 0.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| {
                        paint_front(&front, &mut PaintContext::new(b, window, cx))
                    },
                )
                .absolute()
                .size_full(),
            );
        let root = div()
            .id("dope-curves")
            .test_support()
            .role(Role::Group)
            .aria_label("Curves")
            .track_focus(&self.focus.clone().tab_stop(tab))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surfaces().body.to_hsla())
            .when(tab, |el| {
                let view = view.clone();
                el.key_context(key_context).on_key_down(
                    move |e: &guiraffe_gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                        let Some(this) = view.upgrade() else { return };
                        if let Some(action) = this.update(cx, |this, cx| this.key_down(e, cx)) {
                            route(&view, action, Source::Keyboard, window, cx);
                        }
                    },
                )
            })
            .when(self.ruler, |el| {
                el.child(
                    div()
                        .relative()
                        .h(px(RULER_H))
                        .when(gutter > px(0.), |el| el.ml(gutter))
                        .flex_none()
                        .overflow_hidden()
                        .child(self.surface.element(theme.clone(), true, 1., 0.)),
                )
            })
            .child(graph)
            .when(gutter > px(0.), |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(if self.ruler { RULER_H } else { 0. }))
                        .bottom_0()
                        .w(gutter)
                        .overflow_hidden()
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |b, _, window, cx| {
                                    crate::plot::paint(
                                        &labels.gutter,
                                        ViewTransform::IDENTITY,
                                        labels.background,
                                        &mut PaintContext::new(b, window, cx),
                                    )
                                },
                            )
                            .size_full(),
                        ),
                )
            });
        guiraffe_core::focus_ring(div().size_full().child(root), ring_on, px(0.), ring)
    }
}

/// What a point on [`DopeCurves`] is over.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DopeCurvesHit {
    /// A tangent handle grip of a selected key.
    Handle(KeyRef, HandleSide),
    /// A key (the topmost shown channel's first).
    Key(KeyRef),
    /// Inside the graph, over nothing.
    Empty,
}

impl guiraffe_components::hit::HitTest for DopeCurves {
    type Target = DopeCurvesHit;

    /// `local` is relative to the graph body. Handles win over keys, as a press grabs them.
    fn hit(&self, local: guiraffe_gpui::Point<Pixels>, cx: &App) -> Option<DopeCurvesHit> {
        let (x, y) = (f64::from(f32::from(local.x)), f64::from(f32::from(local.y)));
        let size = self.body.get().size;
        if x < 0. || y < 0. || x > f64::from(f32::from(size.width)).max(self.surface.axis.width) {
            return None;
        }
        let doc = self.doc(cx);
        if let Some((key, side)) = self.handle_at(doc, x, y) {
            return Some(DopeCurvesHit::Handle(key, side));
        }
        Some(
            self.key_at(doc, x, y)
                .map_or(DopeCurvesHit::Empty, DopeCurvesHit::Key),
        )
    }

    /// The keys whose markers lie in body-local `rect`, as [`DopeCurvesHit::Key`].
    fn hits_in(&self, rect: guiraffe_gpui::Bounds<Pixels>, cx: &App, out: &mut Vec<DopeCurvesHit>) {
        let doc = self.doc(cx);
        let graph = self.graph();
        let px = |p: guiraffe_gpui::Pixels| f64::from(f32::from(p));
        let a = (px(rect.origin.x), px(rect.origin.y));
        let b = (px(rect.bottom_right().x), px(rect.bottom_right().y));
        let shown = self.shown_channels(doc);
        for c in shown {
            let scale = self.scale(c);
            out.extend(
                model::boxed(&graph, c.curve.keys().iter().map(|k| (&scale, c, k)), a, b)
                    .into_iter()
                    .map(DopeCurvesHit::Key),
            );
        }
    }
}
