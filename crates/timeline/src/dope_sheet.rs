//! Hierarchical, frame-snapped dope sheet with viewport-culling and explicit selection.
#[path = "dope_sheet_button.rs"]
mod button;
#[path = "dope_sheet_frame.rs"]
mod frame;
#[path = "dope_sheet_hit.rs"]
mod hit;
#[path = "dope_sheet_input.rs"]
mod input;
#[path = "dope_sheet_orient.rs"]
mod orient;
use crate::live_playhead::{
    Follower, LivePlayhead, PlayheadHandle, PlayheadLayer, playhead_plot, rewatch,
};
use crate::tracks_model::Follow;
use guiraffe_core::{PaintContext, live::LiveCell};
use guiraffe_geometry::select::SelectMode;
pub use input::{DopeCommand, DopeKeyMap, DopeModifiers, KeyChord};
#[path = "dope_sheet_strip.rs"]
mod strip;
use crate::plot::append_diamond;
use crate::{Axis, LockStyle, PlotSurface, SelectionBox, TimeFormat, Zebra, dope_model::DopeModel};
use guiraffe_components::gesture::{
    Click, Drag as GestureDrag, GestureExt, GestureStep, Gestures, Modifiers,
};
use guiraffe_components::tooltip::Tooltip;
use guiraffe_core::{A11yDisabledExt, ColorName, GuiraffeTheme, StateKind, Variant};
use guiraffe_core::{ActiveTheme, Theme};
use guiraffe_geometry::spatial::GRAB_HANDLE;
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Render, Role, SharedString, Styled,
    TestSupportExt, Window, canvas, div, prelude::*, px,
};
use guiraffe_icons::IconName;
pub use hit::{DopeHit, DopeTarget};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
pub const ROW_H: f32 = 28.;
pub const NAME_W: f32 = 230.;
/// The key grab radius ([`GRAB_HANDLE`]) in the f64 pixels this view computes in.
const KEY_GRAB: f64 = GRAB_HANDLE as f64;
pub const RULER_H: f32 = 28.;
pub use crate::channels::{Channel, KeyShape, snap_time};
use crate::dope_store::ApplyDopeAction;
pub use crate::dope_store::{
    ChannelCurve, ChannelFlag, ChannelId, ChannelKind, CopiedKey, DopeAction, DopeChange,
    DopeChannel, DopeDoc, DopeKey, HandleSide, KeyId, KeyMove, KeyRef, NumberFormat, ValueBounds,
    ValueFormatter, dope_store,
};
use guiraffe_core::protocol::{
    Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot, Drive,
    Observe, Outcome, Source,
};
use guiraffe_state::{Selected, Store};
use std::sync::Arc;

/// Height of an expanded value channel's curve lane.
pub const LANE_H: f32 = 140.;

/// How an expanded value channel's curve lane evaluates and reads, so its preview matches
/// the host's playback ([`DopeSheet::set_curve_lane`] per channel,
/// [`DopeSheet::set_default_curve_lane`] for the rest). The default is GUIraffe's own
/// easing, a linear axis over the channel's bounds, and labels in the channel's
/// [`NumberFormat`] (or the sheet's [`ValueFormatter`]), unit included.
///
/// The lane samples the evaluator into a cached polyline when the channel's keys or this
/// spec change, never per frame, so dozens of expanded lanes cost nothing while the sheet
/// scrolls or plays.
#[derive(Clone, Default)]
pub struct CurveLane {
    /// How segments evaluate between keys (`None`: [`crate::BuiltinEase`]). Drawing, hit
    /// testing and drag previews all use it.
    pub segments: Option<Rc<dyn crate::SegmentCurve>>,
    /// The value axis: its mapping (log, taper) places values vertically and its
    /// [`ValueAxis::label`](guiraffe_geometry::axis::ValueAxis::label) is the label
    /// formatter (the plug's real units). `None`: linear, labelled as the channel's values.
    pub axis: Option<Rc<dyn guiraffe_geometry::axis::ValueAxis>>,
    /// The values at the lane's bottom and top edges (`None`: the channel's bounds).
    pub range: Option<(f64, f64)>,
}

impl CurveLane {
    pub fn with_segments(mut self, segments: Rc<dyn crate::SegmentCurve>) -> Self {
        self.segments = Some(segments);
        self
    }
    pub fn with_axis(mut self, axis: Rc<dyn guiraffe_geometry::axis::ValueAxis>) -> Self {
        self.axis = Some(axis);
        self
    }
    pub fn with_range(mut self, lo: f64, hi: f64) -> Self {
        self.range = Some((lo, hi));
        self
    }

    /// The values shown at the bottom and top of `channel`'s lane.
    pub fn window(&self, channel: &DopeChannel) -> (f64, f64) {
        self.range
            .filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo != hi)
            .unwrap_or((channel.curve.bounds.lo, channel.curve.bounds.hi))
    }
}

/// A row mini-curve's samples, keyed by channel id: the channel they were sampled from
/// (held, so a changed channel is a different `Arc` and its address can't be reused while
/// cached), the lane generation, the window and zoom, and the (time, value) points.
struct MiniTrace {
    channel: Arc<DopeChannel>,
    generation: u64,
    window: crate::TraceWindow,
    points: Rc<[(f64, f64)]>,
}

/// A linear lane axis labelled the way the sheet formats `channel`'s values.
struct ChannelLabels {
    channel: Arc<DopeChannel>,
    formatter: Option<Rc<dyn ValueFormatter>>,
}

impl guiraffe_geometry::axis::ValueAxis for ChannelLabels {
    fn to_axis(&self, v: f64) -> f64 {
        v
    }
    fn from_axis(&self, a: f64) -> f64 {
        a
    }
    fn label(&self, v: f64, out: &mut String) {
        out.clear();
        match &self.formatter {
            Some(f) => f.format(&self.channel, v, out),
            None => self.channel.format.write(v, out),
        }
    }
}

/// The margin each side of a fitted time range, as a fraction of it.
const FIT_MARGIN: f64 = 0.03;

/// A user action was applied (one per edit). Host writes to the store never emit these.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DopeEvent {
    KeyInserted {
        key: KeyRef,
        t: f64,
        v: f64,
    },
    KeysRemoved {
        keys: Vec<KeyRef>,
    },
    KeysRetimed {
        keys: Vec<KeyRef>,
        delta: f64,
    },
    KeysDuplicated {
        keys: Vec<KeyRef>,
        delta: f64,
    },
    KeyValueChanged {
        key: KeyRef,
        from: f64,
        to: f64,
    },
    SegmentInterpChanged {
        key: KeyRef,
        interp: crate::Interp,
    },
    SegmentBent {
        key: KeyRef,
        amount: f64,
    },
    SegmentTensionChanged {
        key: KeyRef,
        tension: f64,
    },
    SpanToggled {
        channel: ChannelId,
        t: f64,
        on: bool,
    },
    CurveEdited {
        channel: ChannelId,
    },
    SelectionChanged,
    ChannelChanged {
        channel: ChannelId,
        flag: ChannelFlag,
        on: bool,
    },
    Seek(f64),
    /// Graph mode ([`crate::DopeCurves`]) moved keys in time and value.
    KeysMoved {
        keys: Vec<KeyRef>,
    },
    /// Graph mode moved a bezier handle.
    HandleMoved {
        key: KeyRef,
        side: HandleSide,
        dt: f64,
        dv: f64,
    },
    /// A draw stroke replaced `removed` with `keys`.
    KeysDrawn {
        channel: ChannelId,
        keys: Vec<KeyRef>,
        removed: Vec<KeyRef>,
    },
    KeysScaled {
        keys: Vec<KeyRef>,
        anchor: f64,
        factor: f64,
    },
    KeysPasted {
        keys: Vec<KeyRef>,
    },
    /// A click (no drag) on a value segment, named by the key it starts at. The sheet then
    /// selects it (`add`: toggles it in the segment selection).
    SegmentClicked {
        key: KeyRef,
        add: bool,
        source: Source,
    },
    /// The user moved the visible time range (wheel pan or zoom, a time scrollbar drag or
    /// page). Host writes ([`DopeSheet::set_view`], [`DopeSheet::scroll_to_time`]) never
    /// emit it.
    ViewChanged {
        start: f64,
        end: f64,
        source: Source,
    },
}

impl From<DopeChange> for DopeEvent {
    fn from(change: DopeChange) -> Self {
        match change {
            DopeChange::KeyInserted { key, t, v } => Self::KeyInserted { key, t, v },
            DopeChange::KeysRemoved { keys } => Self::KeysRemoved { keys },
            DopeChange::KeysRetimed { keys, delta } => Self::KeysRetimed { keys, delta },
            DopeChange::KeysDuplicated { keys, delta } => Self::KeysDuplicated { keys, delta },
            DopeChange::KeyValueChanged { key, from, to } => {
                Self::KeyValueChanged { key, from, to }
            }
            DopeChange::SegmentInterpChanged { key, interp } => {
                Self::SegmentInterpChanged { key, interp }
            }
            DopeChange::SegmentBent { key, amount } => Self::SegmentBent { key, amount },
            DopeChange::SegmentTensionChanged { key, tension } => {
                Self::SegmentTensionChanged { key, tension }
            }
            DopeChange::SpanToggled { channel, t, on } => Self::SpanToggled { channel, t, on },
            DopeChange::CurveEdited { channel } => Self::CurveEdited { channel },
            DopeChange::SelectionChanged => Self::SelectionChanged,
            DopeChange::ChannelChanged { channel, flag, on } => {
                Self::ChannelChanged { channel, flag, on }
            }
            DopeChange::Seek { time } => Self::Seek(time),
            DopeChange::KeysMoved { keys } => Self::KeysMoved { keys },
            DopeChange::HandleMoved { key, side, dt, dv } => {
                Self::HandleMoved { key, side, dt, dv }
            }
            DopeChange::KeysDrawn {
                channel,
                keys,
                removed,
            } => Self::KeysDrawn {
                channel,
                keys,
                removed,
            },
            DopeChange::KeysScaled {
                keys,
                anchor,
                factor,
            } => Self::KeysScaled {
                keys,
                anchor,
                factor,
            },
            DopeChange::KeysPasted { keys } => Self::KeysPasted { keys },
        }
    }
}

/// The edit a left press on the body started (previewed until release).
#[derive(Clone)]
enum Edit {
    /// Retiming the selection: a preview on the derived model until release.
    Keys {
        last: f64,
        keys: Vec<KeyRef>,
        delta: f64,
    },
    Box {
        start: (f64, f64),
        end: (f64, f32),
        add: bool,
        base: std::collections::BTreeSet<(usize, u64)>,
        /// The value segment under the press: a release without a drag selects it.
        segment: Option<KeyRef>,
        /// The pointer left the press point.
        moved: bool,
    },
    /// Drag copies of the selection, previewed on a copy of the document.
    Duplicate {
        origin: f64,
        keys: Vec<KeyRef>,
        delta: f64,
    },
    /// Drag a transform-box side: scale the selection around the opposite side.
    Scale {
        keys: Vec<KeyRef>,
        anchor: f64,
        /// The dragged side's time at the press, and the pointer time then.
        edge: f64,
        origin: f64,
        factor: f64,
    },
    /// Alt-drag a value key vertically.
    Value {
        key: KeyRef,
        from_y: f32,
        from_v: f64,
        value: f64,
    },
    /// Ctrl-drag inside a value segment to bend it.
    Bend {
        key: KeyRef,
        from_y: f32,
        amount: f64,
    },
}

/// The derived render model is rebuilt per channel when the store changes; this is what it
/// was built from.
#[derive(Default)]
struct Derived {
    channels: Vec<*const DopeChannel>,
    selection: Option<*const std::collections::BTreeSet<KeyRef>>,
    /// Row tops (content y) as a prefix sum; one more entry than rows.
    tops: Vec<f64>,
}

/// Builds content for one visible channel. Return a child entity for independently
/// updating controls or plots, or None for channels without host content.
pub type DopeRowSlot =
    Rc<dyn Fn(ChannelId, &mut Window, &mut App) -> Option<guiraffe_gpui::AnyElement>>;

pub struct DopeSheet {
    store: Store<DopeDoc>,
    doc: Selected<DopeDoc>,
    /// The playhead's live position, painted over the body and over the ruler.
    playhead: LivePlayhead,
    playhead_layers: [(PlotSurface, PlayheadHandle); 2],
    _playhead_link: guiraffe_state::Watch,
    derived: Derived,
    /// The render and hit-test cache derived from the store's document.
    model: DopeModel,
    strip: Rc<RefCell<strip::DiamondStrip>>,
    surface: PlotSurface,
    foreground: PlotSurface,
    format: TimeFormat,
    drag: Option<Edit>,
    body: Rc<Cell<Bounds<Pixels>>>,
    content: Option<Rc<dyn DopeContentHandler>>,
    /// The press a content handler consumed: later steps of its gesture go to it.
    content_capture: Option<DopeHit>,
    /// A view to fit at the next layout: `(start, end, margin)`.
    pending_fit: Option<(f64, f64, f64)>,
    /// A time to bring into view after the pending fit.
    pending_reveal: Option<f64>,
    /// A channel row to scroll into view once the body has a height.
    pending_row: Option<ChannelId>,
    /// Take keyboard focus at the next frame (a window-free host request).
    pending_focus: bool,
    /// Page the view to keep the playhead in sight.
    follow: Rc<Cell<Follow>>,
    /// The playhead follow last saw: it pages only when the playhead moves, so the user
    /// can still pan away.
    followed: Option<f64>,
    /// A ruler drag is seeking.
    scrubbing: bool,
    /// Shade time outside the host's time bounds.
    shade_out_of_bounds: bool,
    offset: f64,
    /// The key a Shift-click range extends from: `(channel index, time bits)`.
    select_anchor: Option<(usize, u64)>,
    editable: bool,
    focusable: Option<bool>,
    focus: FocusHandle,
    lock_style: LockStyle,
    header_column: Option<Entity<HeaderColumn>>,
    header_slot: Option<DopeRowSlot>,
    header_extra_width: Pixels,
    row_overlay: Option<(DopeRowSlot, Entity<SheetContent>)>,
    key_painter: Option<Rc<dyn DopeKeyPainter>>,
    row_painter: Option<Rc<dyn DopeRowPainter>>,
    right_click_cycles_interp: bool,
    header_offset: f64,
    first_header_row: usize,
    headers: Vec<ChannelHeader>,
    id: Option<ControlId>,
    /// Keyboard row cursor (a row index).
    cursor_row: usize,
    formatter: Option<Rc<dyn ValueFormatter>>,
    /// Embedded curve editors for expanded value channels, with the channel they last
    /// showed.
    lanes: std::collections::HashMap<
        ChannelId,
        (
            Entity<crate::CurveView>,
            guiraffe_gpui::Subscription,
            *const DopeChannel,
            // The lane spec generation it last applied.
            u64,
        ),
    >,
    /// Per-channel curve lane specs, and the one the others use.
    curve_lanes: std::collections::HashMap<ChannelId, CurveLane>,
    default_curve_lane: CurveLane,
    /// Bumped when a lane spec or the formatter changes, so lanes re-apply it.
    lane_generation: u64,
    /// Collapsed rows' mini-curves sampled through a host evaluator, per channel id
    /// (entries for removed channels are evicted when the document changes).
    mini_traces: std::cell::RefCell<std::collections::HashMap<ChannelId, MiniTrace>>,
    readout: String,
    /// Paint value segments and toggle bars (on by default).
    segments: bool,
    /// Tab and Shift-Tab move focus (the root's binding); off, they stay with the host.
    tab_navigation: bool,
    modifiers: DopeModifiers,
    key_map: DopeKeyMap,
    /// What Copy (the key map) took, for Paste.
    clipboard: Vec<CopiedKey>,
    hover: Option<Hover>,
    /// Show the transform box on multi-key selections (on by default).
    transform_box: bool,
    /// The document a duplicate or scale drag previews; it keeps the derived cache's
    /// channel pointers alive until the gesture ends.
    preview: Option<DopeDoc>,
    /// The body's pointer gesture (left: select, retime, box; right: segment interpolation).
    gestures: Gestures<()>,
    /// The ruler's: held, a drag scrubs.
    scrub: Gestures<()>,
    /// The time scrollbar under the body, when shown.
    time_bar: Option<crate::scrollbar::ScrollbarState>,
    /// The row scrollbar right of the body, when shown.
    row_bar: Option<crate::scrollbar::ScrollbarState>,
    /// The time range the scrollbar spans (`None`: the time bounds, else `0..length`).
    time_extent: Option<(f64, f64)>,
    /// The length given at construction (the initial fit).
    length: f64,
}

/// Padding between the selection's outer keys and the transform box's sides.
const BOX_PAD: f64 = 10.;
/// How far from a transform-box side a press grabs it.
const HANDLE_GRAB: f64 = 3.;

/// The transform box in body coordinates, with the times of its outer keys.
#[derive(Debug, Clone, Copy)]
struct TransformBox {
    x0: f64,
    x1: f64,
    t0: f64,
    t1: f64,
    top: f64,
    bottom: f64,
}

/// What the pointer is over, for the hover tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DopeHover {
    Key(KeyRef),
    /// A value segment, by the key it starts at.
    Segment(KeyRef),
}

/// First refusal on pointer input over the sheet's rows: the interaction hook for an app's
/// own items drawn with [`DopeSheet::set_row_overlay`] (or its own meaning for keys), set
/// with [`DopeSheet::set_content_handler`].
///
/// Each press over a row (left or right, [`GestureStep::Press`], positions local to the
/// body) is offered first. A consumed press starts no selection, retime, box or segment
/// edit; after a consumed left press every later step of that gesture (`Begin`, `Update`,
/// `End`, `Click`, or `Cancel`) goes to the handler wherever the pointer is, whatever it
/// returns. During a capture `at` is the hit under the pointer, or the press's hit with the
/// time updated when the pointer is off the rows.
pub trait DopeContentHandler: 'static {
    fn step(&self, at: &DopeHit, step: &GestureStep<()>, window: &mut Window, cx: &mut App)
    -> bool;
}

/// One key as the sheet would draw it, for a [`DopeKeyPainter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DopeKeyPaint {
    pub channel: ChannelId,
    pub time: f64,
    /// The key's centre (window coordinates).
    pub center: guiraffe_gpui::Point<Pixels>,
    /// The default shape's radius (larger when selected or on a summary row).
    pub radius: Pixels,
    /// The shape the sheet would draw (from the interpolation or the channel's decor).
    pub shape: KeyShape,
    /// Where a hold bar to the next key ends (window x), if the key holds.
    pub hold_end: Option<Pixels>,
    /// The ink the sheet would use (selected, muted or normal).
    pub ink: guiraffe_gpui::Hsla,
    pub selected: bool,
    pub muted: bool,
    pub locked: bool,
    /// A summary row's key (a group's or the sheet's).
    pub summary: bool,
}

/// Paints keys in the app's own shapes, set with [`DopeSheet::set_key_painter`]. It is
/// offered each visible key at paint; return `false` to let the sheet draw its default
/// shape. With a painter set, the sheet's batched and strip fast paths stay off (each key
/// goes through the painter). It paints into the key's row ([`PaintContext::bounds`]). Hit testing stays
/// the sheet's (keys grab within the standard radius); a different hit shape belongs in a
/// [`DopeContentHandler`].
pub trait DopeKeyPainter: 'static {
    fn paint(&self, key: &DopeKeyPaint, p: &mut PaintContext<'_>) -> bool;
}

/// One visible row's key area, for a [`DopeRowPainter`].
pub struct DopeRowPaint<'a> {
    pub channel: ChannelId,
    /// A summary row (a group's keys).
    pub summary: bool,
    /// The row's key area (window coordinates).
    pub bounds: Bounds<Pixels>,
    /// Maps time to x, as for the keys.
    pub axis: &'a Axis,
}

/// Paints per-row content behind the keys (over the grid, under the value segments): a
/// waveform, an audio-event strip, a state band. Set with [`DopeSheet::set_row_painter`].
/// Paint-level and cheap, where [`DopeSheet::set_row_overlay`] mounts an element (an
/// independently updating view) per row.
pub trait DopeRowPainter: 'static {
    fn paint(&self, row: &DopeRowPaint<'_>, p: &mut PaintContext<'_>);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Hover {
    target: DopeHover,
    /// Display row and, for a key, its time.
    row: usize,
    t: f64,
}
impl EventEmitter<DopeEvent> for DopeSheet {}
impl Focusable for DopeSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Route an input as a bus client would send it: through the bus when registered (a drag
/// commit as a one-action batch), else straight to [`DopeSheet::perform`].
fn route(
    view: &guiraffe_gpui::WeakEntity<DopeSheet>,
    action: DopeAction,
    source: Source,
    batch: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    match entity.read(cx).id {
        Some(id) => {
            let action = action.to_action();
            if batch {
                let _ = ActionBus::dispatch_batch_in(
                    id,
                    std::slice::from_ref(&action),
                    source,
                    window,
                    cx,
                );
            } else {
                ActionBus::dispatch_in(id, &action, source, window, cx).ok();
            }
        }
        None => {
            entity.update(cx, |sheet, cx| sheet.perform(action, cx).ok());
        }
    }
}

/// Several actions as one bus batch (one undo step), or applied in turn when unregistered.
fn route_many(
    view: &guiraffe_gpui::WeakEntity<DopeSheet>,
    actions: &[DopeAction],
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    match entity.read(cx).id {
        Some(id) => {
            let erased: Vec<Action> = actions.iter().map(DopeAction::to_action).collect();
            let _ = ActionBus::dispatch_batch_in(id, &erased, source, window, cx);
        }
        None => entity.update(cx, |sheet, cx| {
            for action in actions {
                sheet.perform(action.clone(), cx).ok();
            }
        }),
    }
}

/// Legacy channels to a document: ids follow the flattened order (channels from 0, keys
/// from 1); channels made with key values (`with_keyframes`) become value channels.
fn doc_from_channels(channels: Vec<Channel>) -> DopeDoc {
    fn flatten(
        input: Vec<Channel>,
        parent: Option<u64>,
        out: &mut Vec<DopeChannel>,
        next_key: &mut u64,
    ) {
        for mut channel in input {
            let children = std::mem::take(&mut channel.children);
            let id = out.len() as u64;
            let values: Option<Vec<(f64, KeyShape)>> = channel.decor.as_ref().map(|d| {
                d.iter()
                    .map(|(v, shape)| (v.unwrap_or(0.0), *shape))
                    .collect()
            });
            let keys: Vec<DopeKey> = channel
                .keys()
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    *next_key += 1;
                    let (v, shape) = values
                        .as_ref()
                        .and_then(|v| v.get(i).copied())
                        .unwrap_or((0.0, KeyShape::Diamond));
                    let interp = match shape {
                        KeyShape::Square => crate::Interp::Constant,
                        KeyShape::Circle => crate::Interp::Bezier,
                        KeyShape::Diamond => crate::Interp::Linear,
                    };
                    DopeKey::new(*next_key, *t, v, interp)
                })
                .collect();
            let mut c = match &values {
                Some(values) => {
                    let lo = values.iter().map(|v| v.0).fold(f64::INFINITY, f64::min);
                    let hi = values.iter().map(|v| v.0).fold(f64::NEG_INFINITY, f64::max);
                    let (lo, hi) = if hi > lo {
                        (lo, hi)
                    } else {
                        (lo - 0.5, lo + 0.5)
                    };
                    DopeChannel::value(id, channel.name.clone(), keys, ValueBounds::new(lo, hi))
                }
                None if channel.group || !children.is_empty() => {
                    let mut g = DopeChannel::group(id, channel.name.clone());
                    g.curve =
                        ChannelCurve::new(keys, ValueBounds::default(), crate::Interp::Linear);
                    g
                }
                None => DopeChannel::keys(id, channel.name.clone(), keys),
            };
            c.color = channel.color;
            c.parent = parent.map(ChannelId);
            c.collapsed = channel.collapsed;
            c.muted = channel.muted;
            c.locked = channel.locked;
            c.visible = channel.visible;
            out.push(c);
            flatten(children, Some(id), out, next_key);
        }
    }
    let mut out = Vec::new();
    flatten(channels, None, &mut out, &mut 0);
    DopeDoc::new(out)
}

/// The render-cache channel for a document channel.
fn derive_channel(c: &DopeChannel, parent: Option<usize>) -> Channel {
    let mut ch = Channel::new(
        c.name.to_string(),
        c.curve.keys().iter().map(|k| k.key.t).collect(),
    );
    ch.color = c.color;
    ch.parent = parent;
    ch.group = c.group;
    ch.collapsed = c.collapsed;
    ch.muted = c.muted;
    ch.locked = c.locked || c.key_edit_locked;
    ch.visible = c.visible;
    // Value and toggle channels paint their own segments; the shape marks the mode.
    ch.decor = match c.kind {
        ChannelKind::Keys => None,
        ChannelKind::Value => Some(
            c.curve
                .keys()
                .iter()
                .map(|k| {
                    let shape = match k.key.interp {
                        crate::Interp::Constant => KeyShape::Square,
                        crate::Interp::Linear => KeyShape::Diamond,
                        _ => KeyShape::Circle,
                    };
                    (None, shape)
                })
                .collect(),
        ),
        ChannelKind::Toggle => Some(vec![(None, KeyShape::Square); c.curve.keys().len()]),
    };
    ch
}

impl DopeSheet {
    /// The view as the shared [`guiraffe_geometry::ViewTransform`] (time (x) only; rows scroll on their own).
    pub fn transform(&self) -> guiraffe_geometry::ViewTransform {
        self.surface.transform()
    }

    /// Show what `t` (a `Viewport`'s transform) shows: time (x) only; rows scroll on their own. The view keeps its own
    /// pixel size. Nothing happens, and nothing repaints, when it is unchanged.
    pub fn set_transform(&mut self, t: guiraffe_geometry::ViewTransform, cx: &mut Context<Self>) {
        if self.surface.set_transform(&t) {
            cx.notify();
        }
    }

    /// A sheet over a new store holding `channels` (ids follow their flattened order), with
    /// 100 steps of undo.
    pub fn new(
        channels: Vec<Channel>,
        format: TimeFormat,
        length: f64,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = dope_store(doc_from_channels(channels), 100, cx);
        Self::with_store(store, format, length, cx)
    }

    /// A sheet over the host's store (see [`dope_store`]).
    pub fn with_store(
        store: Store<DopeDoc>,
        format: TimeFormat,
        length: f64,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::with_store_and_ruler(store, format, length, crate::plot::Ruler(format), cx)
    }

    /// A sheet with a host-painted time ruler, for example a project's musical
    /// positions. The format still owns snapping and grid resolution.
    pub fn with_store_and_ruler(
        store: Store<DopeDoc>,
        format: TimeFormat,
        length: f64,
        ruler: impl crate::Layer,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let doc = store.select_by(cx, |d: &DopeDoc| d.clone(), DopeDoc::same_but_playhead);
            let axis = Axis::new(0., length.max(1e-3), 800.);
            let playhead = LivePlayhead::new(doc.get(cx).playhead, cx);
            let follow = Rc::new(Cell::new(Follow::Off));
            let view = cx.weak_entity();
            let layer = PlayheadLayer::new(&playhead, format).following(Follower {
                mode: follow.clone(),
                moved: Rc::new(move |_, cx| {
                    view.update(cx, |_: &mut Self, cx| cx.notify()).ok();
                }),
            });
            let playhead_layers = [
                playhead_plot(axis, layer, cx),
                playhead_plot(axis, PlayheadLayer::new(&playhead, format), cx),
            ];
            let link = playhead.clone();
            let view = cx.weak_entity();
            let playhead_link = store.watch(
                crate::dope_store::PLAYHEAD,
                move |at, cx| {
                    if link.sync(*at) {
                        // The write may come from an update of this very sheet.
                        let view = view.clone();
                        cx.defer(move |cx| {
                            view.update(cx, |v: &mut Self, cx| v.follow_seek(cx)).ok();
                        });
                    }
                },
                cx,
            );
            let mut sheet = Self {
                strip: {
                    let strip = Rc::new(RefCell::new(strip::DiamondStrip::default()));
                    let owned = strip.clone();
                    cx.on_release(move |_, cx| owned.borrow_mut().release(cx))
                        .detach();
                    strip
                },
                store,
                doc,
                playhead,
                playhead_layers,
                _playhead_link: playhead_link,
                derived: Derived::default(),
                model: DopeModel::from_flat(Vec::new()),
                surface: PlotSurface::timeline_with_ruler(axis, format, ruler),
                foreground: PlotSurface::new(axis),
                format,
                drag: None,
                body: Rc::default(),
                content: None,
                content_capture: None,
                pending_fit: Some((0., length.max(1e-3), FIT_MARGIN)),
                pending_reveal: None,
                pending_row: None,
                pending_focus: false,
                follow,
                followed: None,
                scrubbing: false,
                shade_out_of_bounds: true,
                offset: 0.,
                select_anchor: None,
                editable: true,
                focusable: None,
                focus: cx.focus_handle(),
                lock_style: LockStyle::Badge,
                header_column: None,
                header_slot: None,
                header_extra_width: px(0.),
                row_overlay: None,
                key_painter: None,
                row_painter: None,
                right_click_cycles_interp: true,
                header_offset: 0.,
                first_header_row: 0,
                headers: Vec::new(),
                id: None,
                cursor_row: 0,
                formatter: None,
                lanes: Default::default(),
                curve_lanes: Default::default(),
                default_curve_lane: CurveLane::default(),
                lane_generation: 0,
                mini_traces: Default::default(),
                readout: String::new(),
                segments: true,
                tab_navigation: true,
                modifiers: DopeModifiers::default(),
                key_map: DopeKeyMap::default(),
                clipboard: Vec::new(),
                hover: None,
                transform_box: true,
                preview: None,
                gestures: {
                    let view = cx.weak_entity();
                    Gestures::new(0.)
                        .on_step(move |step, window, cx| Self::body_step(&view, step, window, cx))
                },
                scrub: {
                    let view = cx.weak_entity();
                    Gestures::new(0.)
                        .only(MouseButton::Left)
                        .on_step(move |step, window, cx| Self::scrub_step(&view, step, window, cx))
                },
                time_bar: None,
                row_bar: None,
                time_extent: None,
                length: length.max(1e-3),
            };
            sheet.sync(cx);
            sheet
        })
    }

    /// Register on the window's action bus at `path`: pointer and keyboard input then go
    /// through the bus, so interceptors see them.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register_in(path, view, "dope-sheet", Capabilities::SELECT, window, cx);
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

    /// Rebuild the render cache from the document: only channels whose allocation changed.
    fn sync(&mut self, cx: &App) {
        let doc = self.doc.get(cx).clone();
        self.sync_with(&doc);
    }

    /// Rebuild the render cache from `doc` (the store's, or a gesture preview).
    fn sync_with(&mut self, doc: &DopeDoc) {
        let channels = doc.channels();
        let same_shape = channels.len() == self.derived.channels.len()
            && channels.len() == self.model.channels.len();
        let mut rows_changed = !same_shape;
        if same_shape {
            let mut replaced = false;
            for (i, c) in channels.iter().enumerate() {
                let ptr = Arc::as_ptr(c);
                if self.derived.channels[i] != ptr {
                    replaced = true;
                    let parent = c.parent.and_then(|p| doc.index_of(p));
                    let old = &self.model.channels[i];
                    rows_changed |= old.collapsed != c.collapsed
                        || old.visible != c.visible
                        || old.parent != parent;
                    self.model.channels[i] = derive_channel(c, parent);
                    self.derived.channels[i] = ptr;
                }
            }
            if rows_changed {
                self.model.rebuild_rows();
            }
            self.model.rebuild_summaries();
            if replaced {
                self.evict_mini_traces(doc);
            }
        } else {
            self.evict_mini_traces(doc);
            let derived: Vec<Channel> = channels
                .iter()
                .map(|c| derive_channel(c, c.parent.and_then(|p| doc.index_of(p))))
                .collect();
            self.model = DopeModel::from_flat(derived);
            self.derived.channels = channels.iter().map(Arc::as_ptr).collect();
        }
        let selection = Arc::as_ptr(&doc.selection);
        if rows_changed
            || !same_shape
            || self.derived.selection != Some(selection)
            || self.drag.is_none()
        {
            self.model.selected = doc
                .selection
                .iter()
                .filter_map(|k| {
                    let i = doc.index_of(k.channel)?;
                    let t = doc.channels()[i].curve.key(k.key)?.key.t;
                    Some((i, t.to_bits()))
                })
                .collect();
            self.derived.selection = Some(selection);
        }
        // Row tops: expanded value channels take a curve lane.
        self.derived.tops.clear();
        self.derived.tops.push(0.);
        let mut y = 0.;
        for row in self.model.rows() {
            y += f64::from(Self::row_height(&channels[row.channel]));
            self.derived.tops.push(y);
        }
        self.cursor_row = self
            .cursor_row
            .min(self.model.rows().len().saturating_sub(1));
    }

    fn row_height(c: &DopeChannel) -> f32 {
        if c.expanded && c.kind == ChannelKind::Value {
            ROW_H + LANE_H
        } else {
            ROW_H
        }
    }

    /// Whether the cache is behind the document (a store flush happened since).
    fn stale(&self, cx: &App) -> bool {
        let doc = self.doc.get(cx);
        doc.channels().len() != self.derived.channels.len()
            || doc
                .channels()
                .iter()
                .zip(&self.derived.channels)
                .any(|(c, p)| Arc::as_ptr(c) != *p)
            || self.derived.selection != Some(Arc::as_ptr(&doc.selection))
    }

    /// Rebuild the whole cache, dropping any preview.
    fn resync(&mut self, cx: &App) {
        self.derived.channels.clear();
        self.derived.selection = None;
        self.sync(cx);
        // After the cache points at the store's channels again.
        self.preview = None;
    }

    /// Preview `action` on a copy of the document: the cache shows its result until the
    /// gesture ends. Returns false (keeping the last preview) when the action is refused.
    fn preview(&mut self, action: DopeAction, cx: &App) -> bool {
        let mut next = self.doc(cx).clone();
        if next.apply(action).is_none() {
            return false;
        }
        // Key times may move under an unchanged selection: rebuild it too.
        self.derived.selection = None;
        self.sync_with(&next);
        self.preview = Some(next);
        true
    }

    /// The document on screen: a gesture's preview, else the store's.
    fn shown<'a>(&'a self, cx: &'a App) -> &'a DopeDoc {
        self.preview.as_ref().unwrap_or_else(|| self.doc.get(cx))
    }

    /// Apply a user action: what the bus, the pointer and the keyboard all run. Emits one
    /// [`DopeEvent`] and returns the change, or `None` for a no-op or refused edit.
    pub fn perform(
        &mut self,
        action: DopeAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<DopeChange>, ActionError> {
        if !self.editable && action.undoable() {
            return Err(ActionError::Disabled);
        }
        let mut next = self.doc(cx).clone();
        // A seek is from where the playhead is, not from where the last seek put it.
        next.playhead = self.playhead();
        let Some(change) = next.apply(action.clone()) else {
            return Ok(None);
        };
        self.store.dispatch_now(ApplyDopeAction(action), cx);
        if let DopeChange::Seek { time } = change {
            self.playhead.set(time);
        }
        self.sync(cx);
        cx.emit(DopeEvent::from(change.clone()));
        cx.notify();
        Ok(Some(change))
    }

    /// The selected keys, as stable references.
    pub fn selected_keys(&self, cx: &App) -> Vec<KeyRef> {
        self.doc(cx).selection.iter().copied().collect()
    }

    /// Reserve extra space after the native header controls for host content.
    /// The callback receives a stable channel id and runs for visible headers only.
    pub fn set_row_header(
        &mut self,
        width: Pixels,
        slot: Option<DopeRowSlot>,
        cx: &mut Context<Self>,
    ) {
        self.header_extra_width = if slot.is_some() {
            width.max(px(0.))
        } else {
            px(0.)
        };
        self.header_slot = slot;
        self.header_column = None;
        cx.notify();
    }

    /// Offer pointer presses to `handler` first (see [`DopeContentHandler`]). Replacing or
    /// removing it drops a gesture it had captured.
    pub fn set_content_handler(
        &mut self,
        handler: Option<Rc<dyn DopeContentHandler>>,
        cx: &mut Context<Self>,
    ) {
        self.content = handler;
        self.content_capture = None;
        cx.notify();
    }

    /// Offer `step` (at window position `position`) to the content handler: a press if
    /// it is over a row, any later step if the handler captured the gesture. Returns
    /// whether the handler has it.
    fn offer_content(
        view: &guiraffe_gpui::WeakEntity<Self>,
        step: &GestureStep<()>,
        position: guiraffe_gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(sheet) = view.upgrade() else {
            return false;
        };
        let (handler, captured, hit) = {
            let this = sheet.read(cx);
            let Some(handler) = this.content.clone() else {
                return false;
            };
            // Presses are offered over the rows only.
            let hit = this
                .hit_window(position, cx)
                .filter(|h| h.row.is_some() && this.body.get().contains(&position));
            (handler, this.content_capture, hit)
        };
        if let Some(pressed) = captured {
            let at = hit.unwrap_or_else(|| {
                let this = sheet.read(cx);
                let (x, _) = this.local(position);
                DopeHit {
                    time: this.surface.axis.t(x),
                    target: DopeTarget::Empty,
                    ..pressed
                }
            });
            if matches!(
                step,
                GestureStep::End(_) | GestureStep::Click(_) | GestureStep::Cancel(_)
            ) {
                sheet.update(cx, |this, _| this.content_capture = None);
            }
            handler.step(&at, step, window, cx);
            return true;
        }
        let GestureStep::Press(p) = step else {
            return false;
        };
        let Some(at) = hit else { return false };
        if !handler.step(&at, step, window, cx) {
            return false;
        }
        if p.button == MouseButton::Left {
            sheet.update(cx, |this, cx| {
                // A handler set during its own press call wins over this capture.
                if this.content.is_some() {
                    this.content_capture = Some(at);
                }
                this.cancel_drag(cx);
            });
        }
        true
    }

    /// Paint keys with `painter` (see [`DopeKeyPainter`]); `None` restores the sheet's shapes.
    pub fn set_key_painter(
        &mut self,
        painter: Option<Rc<dyn DopeKeyPainter>>,
        cx: &mut Context<Self>,
    ) {
        self.key_painter = painter;
        cx.notify();
    }

    /// Paint behind each visible row's keys (see [`DopeRowPainter`]).
    pub fn set_row_painter(
        &mut self,
        painter: Option<Rc<dyn DopeRowPainter>>,
        cx: &mut Context<Self>,
    ) {
        self.row_painter = painter;
        cx.notify();
    }

    /// Overlay each visible value area with host content. A full-size canvas can
    /// draw using its window bounds; a child view can repaint on its own telemetry.
    pub fn set_row_overlay(&mut self, slot: Option<DopeRowSlot>, cx: &mut Context<Self>) {
        let owner = cx.entity();
        self.row_overlay = slot.map(|build| {
            let content = cx.new(|cx| SheetContent {
                owner: owner.downgrade(),
                _subscription: cx.observe(&owner, |_, _, cx| cx.notify()),
            });
            (build, content)
        });
        cx.notify();
    }

    /// Protect a channel's keys from edits independently of the user lock button.
    pub fn set_key_edit_locked(&mut self, id: ChannelId, locked: bool, cx: &mut Context<Self>) {
        if self
            .doc(cx)
            .channel(id)
            .is_none_or(|c| c.key_edit_locked == locked)
        {
            return;
        }
        self.store
            .dispatch_now(crate::dope_store::SetKeyEditLocked(id, locked), cx);
        self.drag = None;
        self.resync(cx);
        cx.notify();
    }

    /// Let secondary clicks bubble to the host without cycling segment interpolation.
    /// Enabled by default; this setting only controls the built-in pointer gesture.
    pub fn set_right_click_cycles_interp(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.right_click_cycles_interp = enabled;
        cx.notify();
    }

    /// Show or hide value segments and toggle bars (keys always show).
    pub fn set_show_segments(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.segments != on {
            self.segments = on;
            cx.notify();
        }
    }

    /// Whether Tab and Shift-Tab move focus out of the focused sheet (the window root's
    /// binding; on by default). Off, the root leaves them alone inside the sheet, so a host
    /// can bind Tab to its own action in a key context around the sheet (a mode toggle), or
    /// handle the key down. See [`crate::keys::KEEPS_TAB`].
    pub fn set_tab_navigation(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tab_navigation != on {
            self.tab_navigation = on;
            cx.notify();
        }
    }

    /// Format values with `formatter` instead of each channel's [`NumberFormat`].
    pub fn set_value_formatter(
        &mut self,
        formatter: Option<Rc<dyn ValueFormatter>>,
        cx: &mut Context<Self>,
    ) {
        self.formatter = formatter;
        self.lane_generation += 1;
        cx.notify();
    }

    /// Host write: how `channel`'s expanded curve lane evaluates segments and maps and
    /// labels values (`None`: the [default](Self::set_default_curve_lane)). No event.
    pub fn set_curve_lane(
        &mut self,
        channel: ChannelId,
        lane: Option<CurveLane>,
        cx: &mut Context<Self>,
    ) {
        match lane {
            Some(lane) => self.curve_lanes.insert(channel, lane),
            None => self.curve_lanes.remove(&channel),
        };
        self.lane_generation += 1;
        cx.notify();
    }

    /// Host write: the [`CurveLane`] of every channel without its own. No event.
    pub fn set_default_curve_lane(&mut self, lane: CurveLane, cx: &mut Context<Self>) {
        self.default_curve_lane = lane;
        self.lane_generation += 1;
        cx.notify();
    }

    /// `channel`'s row mini-curve sampled through `segments`: cached, and re-sampled only
    /// when the channel or a lane spec changed.
    fn mini_trace(
        &self,
        channel: &Arc<DopeChannel>,
        segments: &dyn crate::SegmentCurve,
    ) -> Rc<[(f64, f64)]> {
        let axis = self.surface.axis;
        let view = crate::TraceWindow::around(axis.start, axis.end(), axis.width);
        let generation = self.lane_generation;
        let Ok(mut cache) = self.mini_traces.try_borrow_mut() else {
            return Rc::from(Vec::new());
        };
        if let Some(entry) = cache.get(&channel.id)
            && Arc::ptr_eq(&entry.channel, channel)
            && entry.generation == generation
            && entry.window.serves(&view)
        {
            return entry.points.clone();
        }
        let keys: Vec<crate::Key> = channel.curve.keys().iter().map(|k| k.key).collect();
        let mut points = Vec::new();
        crate::trace_into(&keys, segments, |v| v, view, &mut points);
        let points: Rc<[(f64, f64)]> = points.into();
        cache.insert(
            channel.id,
            MiniTrace {
                channel: channel.clone(),
                generation,
                window: view,
                points: points.clone(),
            },
        );
        points
    }

    /// Drop cached mini-curves of channels `doc` no longer has.
    fn evict_mini_traces(&self, doc: &DopeDoc) {
        if let Ok(mut cache) = self.mini_traces.try_borrow_mut()
            && !cache.is_empty()
        {
            cache.retain(|id, _| doc.channel(*id).is_some());
        }
    }

    /// The [`CurveLane`] `channel`'s expanded lane uses.
    pub fn curve_lane(&self, channel: ChannelId) -> &CurveLane {
        self.curve_lanes
            .get(&channel)
            .unwrap_or(&self.default_curve_lane)
    }

    /// The embedded curve editor of `channel`'s expanded lane, while it is shown.
    pub fn lane_view(&self, channel: ChannelId) -> Option<&Entity<crate::CurveView>> {
        self.lanes.get(&channel).map(|(lane, ..)| lane)
    }

    /// Expand a value channel into a curve-editor lane (a user action; see
    /// [`ChannelFlag::Expanded`]).
    pub fn set_expanded(&mut self, channel: ChannelId, expanded: bool, cx: &mut Context<Self>) {
        self.perform(
            DopeAction::SetChannelFlag {
                channel,
                flag: ChannelFlag::Expanded,
                on: expanded,
            },
            cx,
        )
        .ok();
    }

    /// Legacy channel view of the document (display order, `parent` as indices).
    pub fn channels(&self) -> &[Channel] {
        &self.model.channels
    }
    pub fn axis(&self) -> &Axis {
        &self.surface.axis
    }
    /// The render cache: rows, summaries and the selection as display indices.
    pub fn model(&self) -> &DopeModel {
        &self.model
    }
    pub fn add_layer(&mut self, layer: impl crate::Layer, cx: &mut Context<Self>) {
        self.surface.add_layer(layer);
        cx.notify();
    }
    /// Paint a host layer over expanded curves, below the playhead.
    pub fn add_foreground_layer(&mut self, layer: impl crate::Layer, cx: &mut Context<Self>) {
        self.foreground.add_layer(layer);
        cx.notify();
    }

    /// Format the badge on the ruler without changing snapping or seeking.
    pub fn set_playhead_label(
        &mut self,
        label: impl Fn(f64) -> SharedString + 'static,
        cx: &mut Context<Self>,
    ) {
        let label: Rc<dyn Fn(f64) -> SharedString> = Rc::new(label);
        for (_, layer) in &self.playhead_layers {
            layer.update(cx, |l| l.set_label(label.clone()));
        }
    }

    pub fn set_focusable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.focusable = Some(on);
        cx.notify();
    }
    pub fn set_editable(&mut self, on: bool, cx: &mut Context<Self>) {
        self.editable = on;
        self.drag = None;
        cx.notify();
    }
    /// Lock or unlock a channel by display index (a user action).
    pub fn set_locked(&mut self, channel: usize, locked: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.doc(cx).channels().get(channel).map(|c| c.id) {
            self.drag = None;
            self.perform(
                DopeAction::SetChannelFlag {
                    channel: id,
                    flag: ChannelFlag::Locked,
                    on: locked,
                },
                cx,
            )
            .ok();
        }
    }
    pub fn set_lock_style(&mut self, style: LockStyle, cx: &mut Context<Self>) {
        self.lock_style = style;
        cx.notify();
    }
    fn all_keys(&self, cx: &App) -> Vec<KeyRef> {
        self.doc(cx)
            .channels()
            .iter()
            .filter(|c| !c.group)
            .flat_map(|c| {
                c.curve.keys().iter().map(|k| KeyRef {
                    channel: c.id,
                    key: k.id,
                })
            })
            .collect()
    }
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let keys = self.all_keys(cx);
        self.perform(DopeAction::Select { keys, add: false }, cx)
            .ok();
    }
    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected_keys(cx);
        self.perform(DopeAction::RemoveKeys(keys), cx).ok();
    }
    pub fn nudge(&mut self, frames: f64, cx: &mut Context<Self>) {
        let keys = self.selected_keys(cx);
        let delta = frames * self.frame_step();
        self.perform(DopeAction::RetimeKeys { keys, delta }, cx)
            .ok();
    }
    pub fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        let keys = self.selected_keys(cx);
        let delta = self.frame_step();
        self.perform(DopeAction::DuplicateKeys { keys, delta }, cx)
            .ok();
    }
    /// A user seek (emits [`DopeEvent::Seek`]); hosts write `SetPlayhead` instead.
    pub fn seek(&mut self, t: f64, cx: &mut Context<Self>) {
        self.perform(DopeAction::Seek(snap_time(t, self.format)), cx)
            .ok();
    }
    /// Where the playhead is now: its live position. [`DopeDoc::playhead`] is where the last
    /// seek put it.
    pub fn playhead(&self) -> f64 {
        self.playhead.get()
    }

    /// The playhead's live position. Write it from any thread during playback
    /// (`sheet.read(cx).playhead_cell().set(seconds)`): only the playhead repaints, no row,
    /// lane or key, and the view follows it while [`DopeSheet::set_follow_playhead`] is on. A
    /// seek (by the user, or `SetPlayhead` in the store) also writes it.
    ///
    /// A host that plays through the cell also stops and rewinds through it: the store still
    /// has the last seek, so writing that same time to the store again changes nothing.
    pub fn playhead_cell(&self) -> LiveCell<f64> {
        self.playhead.cell()
    }

    /// Read the playhead from `cell` instead, so editors and rulers share one transport
    /// position.
    pub fn set_playhead_cell(&mut self, cell: LiveCell<f64>, cx: &mut Context<Self>) {
        let old = self.playhead.replace(cell.clone());
        for (_, layer) in &self.playhead_layers {
            rewatch(layer, &old, &cell, cx);
        }
    }

    /// Show `start..end` across the body (no margin). Before the first layout it replaces
    /// the initial fit. Ignored unless both are finite and `end > start`.
    pub fn set_view(&mut self, start: f64, end: f64, cx: &mut Context<Self>) {
        if !(start.is_finite() && end.is_finite() && end > start) {
            return;
        }
        self.pending_reveal = None;
        if self.pending_fit.is_some() {
            self.pending_fit = Some((start, end, 0.));
        } else {
            self.surface.fit(start, end, 0.);
        }
        cx.notify();
    }

    /// The visible time range `(start, end)` (before the first layout, the range waiting
    /// to be fitted, margin included).
    pub fn visible_range(&self) -> (f64, f64) {
        if let Some((a, b, margin)) = self.pending_fit {
            let mut axis = self.surface.axis;
            axis.fit(a, b, margin);
            return (axis.start, axis.end());
        }
        (self.surface.axis.start, self.surface.axis.end())
    }

    /// Show a horizontal scrollbar under the body (off by default): its thumb is the
    /// visible time range over [`Self::time_extent`]; drag it to pan, press the track to
    /// page, drag a thumb edge to zoom. Each change emits [`DopeEvent::ViewChanged`].
    pub fn set_time_scrollbar(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.time_bar.is_some() {
            self.time_bar = on.then(Default::default);
            cx.notify();
        }
    }

    pub fn time_scrollbar(&self) -> bool {
        self.time_bar.is_some()
    }

    /// Show a vertical scrollbar right of the rows (off by default).
    pub fn set_row_scrollbar(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.row_bar.is_some() {
            self.row_bar = on.then(Default::default);
            cx.notify();
        }
    }

    pub fn row_scrollbar(&self) -> bool {
        self.row_bar.is_some()
    }

    /// The time range the time scrollbar spans. `None` (the default): the time bounds
    /// ([`Self::set_time_bounds`]), else `0..length`. The visible range always fits: the bar
    /// widens to include it.
    pub fn set_time_extent(&mut self, extent: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let extent = extent.filter(|(a, b)| a.is_finite() && b.is_finite() && b > a);
        if extent != self.time_extent {
            self.time_extent = extent;
            cx.notify();
        }
    }

    /// The time range the time scrollbar spans; see [`Self::set_time_extent`].
    pub fn time_extent(&self, cx: &App) -> (f64, f64) {
        self.time_extent
            .or_else(|| self.time_bounds(cx))
            .unwrap_or((0., self.length))
    }

    /// A user move of the visible range: show it and emit [`DopeEvent::ViewChanged`].
    fn navigate(&mut self, (start, end): (f64, f64), source: Source, cx: &mut Context<Self>) {
        if !(start.is_finite() && end.is_finite() && end > start) {
            return;
        }
        let before = self.surface.axis;
        self.surface.fit(start, end, 0.);
        if self.surface.axis != before {
            cx.notify();
            let (start, end) = self.visible_range();
            cx.emit(DopeEvent::ViewChanged { start, end, source });
        }
    }

    /// Scroll the rows so `offset` px of content sit above the body (clamped).
    fn scroll_rows_to(&mut self, offset: f64, cx: &mut Context<Self>) {
        let total = self.derived.tops.last().copied().unwrap_or(0.);
        let max = (total - self.body_height().max(1.)).max(0.);
        let offset = if offset.is_finite() {
            offset.clamp(0., max)
        } else {
            0.
        };
        if offset != self.offset {
            self.offset = offset;
            cx.notify();
        }
    }

    /// A wheel over the body (`rows`: a plain vertical wheel scrolls the rows) or the time
    /// scrollbar (it always moves time).
    fn on_wheel(&mut self, e: &guiraffe_gpui::ScrollEvent, rows: bool, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(16.));
        let (x, _) = self.local(e.position);
        let zoom = e.modifiers.control || e.modifiers.platform;
        if rows && !zoom && !e.modifiers.shift {
            self.scroll_rows_to(self.offset - f64::from(f32::from(d.y)), cx);
            return;
        }
        if self.surface.navigate(
            x,
            f64::from(f32::from(d.x)),
            f64::from(f32::from(d.y)),
            zoom,
        ) {
            cx.notify();
            let (start, end) = self.visible_range();
            cx.emit(DopeEvent::ViewChanged {
                start,
                end,
                source: Source::Pointer,
            });
        }
    }

    /// Pan (without zooming) so `t` shows, centred; nothing happens when it already shows.
    pub fn scroll_to_time(&mut self, t: f64, cx: &mut Context<Self>) {
        if self.pending_fit.is_some() {
            self.pending_reveal = Some(t);
            cx.notify();
        } else if let Some(start) = orient::reveal_start(&self.surface.axis, t) {
            self.surface.axis.start = start;
            cx.notify();
        }
    }

    /// Follow the playhead: when it leaves the view (playback or a host seek), the view
    /// pages so it starts at the playhead. Paused while a pointer gesture runs. Off by
    /// default.
    pub fn set_follow_playhead(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.follow_playhead() != on {
            self.follow.set(if on { Follow::Page } else { Follow::Off });
            self.followed = None;
            cx.notify();
        }
    }

    pub fn follow_playhead(&self) -> bool {
        self.follow.get() != Follow::Off
    }

    /// The store moved the playhead: render to page to it, if it left the view.
    fn follow_seek(&mut self, cx: &mut Context<Self>) {
        if self.follow_playhead()
            && orient::follow_start(&self.surface.axis, self.playhead.get()).is_some()
        {
            cx.notify();
        }
    }

    /// Bring `channel`'s row into view: expand the groups above it, scroll the least to
    /// show it and put the keyboard cursor on it. A host write: no [`DopeEvent`]. Returns
    /// whether the channel exists.
    pub fn scroll_to_row(&mut self, channel: ChannelId, cx: &mut Context<Self>) -> bool {
        if self.doc(cx).channel(channel).is_none() {
            return false;
        }
        self.store
            .dispatch_now(crate::dope_store::RevealChannel(channel), cx);
        self.sync(cx);
        if let Some(row) = self.row_of(channel, cx) {
            self.cursor_row = row;
            if self.body_height() > 0. {
                self.scroll_row_into_view(row, self.body_height());
            } else {
                self.pending_row = Some(channel);
            }
        }
        cx.notify();
        true
    }

    /// [`DopeSheet::scroll_to_row`], then take keyboard focus at the next frame (no window
    /// needed), so the keyboard map acts on the row.
    pub fn focus_channel(&mut self, channel: ChannelId, cx: &mut Context<Self>) -> bool {
        let found = self.scroll_to_row(channel, cx);
        if found {
            self.pending_focus = true;
        }
        found
    }

    /// The display row showing `channel`.
    fn row_of(&self, channel: ChannelId, cx: &App) -> Option<usize> {
        let index = self.doc(cx).index_of(channel)?;
        self.model.rows().iter().position(|r| r.channel == index)
    }

    /// Limit keys to `bounds` (such as a clip's `0..=length`): insert, toggle, retime,
    /// duplicate and curve edits clamp into it, including drag previews. A host write; see
    /// [`crate::dope_store::SetTimeBounds`].
    pub fn set_time_bounds(&mut self, bounds: Option<(f64, f64)>, cx: &mut Context<Self>) {
        self.store
            .dispatch_now(crate::dope_store::SetTimeBounds(bounds), cx);
        cx.notify();
    }

    pub fn time_bounds(&self, cx: &App) -> Option<(f64, f64)> {
        self.doc(cx).time_bounds()
    }

    /// Shade time outside the time bounds with the theme's recess ink (on by default).
    pub fn set_out_of_bounds_shade(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.shade_out_of_bounds != on {
            self.shade_out_of_bounds = on;
            cx.notify();
        }
    }
    /// Steps per time unit when the time format snaps (frames or ticks), as
    /// [`snap_time`] rounds: scaled keys land on them.
    fn snap_steps(&self) -> Option<f64> {
        match self.format {
            TimeFormat::Musical { ticks_per_beat, .. } => Some(f64::from(ticks_per_beat.max(1))),
            TimeFormat::Frames(fps) if fps.is_finite() && fps > 0. => Some(fps),
            _ => None,
        }
    }
    fn frame_step(&self) -> f64 {
        match self.format {
            TimeFormat::Musical { ticks_per_beat, .. } => 1. / f64::from(ticks_per_beat.max(1)),
            TimeFormat::Frames(fps) if fps > 0. => 1. / fps,
            _ => 1.,
        }
    }

    /// The document key for a derived (index, time) pair.
    fn key_at(&self, channel: usize, t: f64, cx: &App) -> Option<KeyRef> {
        let c = self.doc(cx).channels().get(channel)?;
        Some(KeyRef {
            channel: c.id,
            key: c.curve.at_time(t)?.id,
        })
    }

    /// The derived selection as document keys.
    fn derived_selection(&self, cx: &App) -> Vec<KeyRef> {
        self.model
            .selected
            .iter()
            .filter_map(|(c, t)| self.key_at(*c, f64::from_bits(*t), cx))
            .collect()
    }

    pub fn press(&mut self, row: usize, x: f64, cx: &mut Context<Self>) -> bool {
        self.press_with(row, x, SelectMode::Replace, cx)
    }
    /// As [`Self::press`], changing the selection as `mode` says.
    pub fn press_with(
        &mut self,
        row: usize,
        x: f64,
        mode: SelectMode,
        cx: &mut Context<Self>,
    ) -> bool {
        let hit = self.press_key(row, x, mode, cx).is_some();
        if hit {
            let keys = self.derived_selection(cx);
            self.perform(DopeAction::Select { keys, add: false }, cx)
                .ok();
        }
        hit
    }

    // On a hit, report whether the selection needs repainting. Starting a
    // drag on an already selected key changes only the pending gesture.
    /// The key (display channel index and time) nearest body-local `x` on `row`, within
    /// [`KEY_GRAB`].
    fn key_hit(&self, row: usize, x: f64) -> Option<(usize, f64)> {
        let channel = self.model.rows().get(row).map(|r| r.channel).unwrap_or(row);
        let c = self.model.channels.get(channel).filter(|c| c.visible)?;
        let keys = if c.group {
            self.model.summary_keys(channel)
        } else {
            c.keys()
        };
        let axis = self.surface.axis;
        let index = keys.partition_point(|time| axis.x(*time) < x);
        [
            index.checked_sub(1).and_then(|i| keys.get(i)),
            keys.get(index),
        ]
        .into_iter()
        .flatten()
        .copied()
        .map(|t| (t, (axis.x(t) - x).abs()))
        .filter(|(_, distance)| *distance <= KEY_GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| (channel, t))
    }

    fn press_key(&mut self, row: usize, x: f64, mode: SelectMode, cx: &App) -> Option<bool> {
        let (channel, t) = self.key_hit(row, x)?;
        // The anchor's time still bounds the range after its key moved or went.
        let anchor = self
            .select_anchor
            .filter(|(c, _)| *c < self.model.channels.len());
        let ranged = matches!(mode, SelectMode::Range | SelectMode::RangeAdd);
        let extend = match (ranged, anchor) {
            (true, Some((c, bits))) => Some((c, f64::from_bits(bits))),
            _ => None,
        };
        if extend.is_none() {
            self.select_anchor = Some((channel, t.to_bits()));
        }
        let selected = self.model.selected.contains(&(channel, t.to_bits()));
        // Toggle flips the key; Add and RangeAdd keep the rest; Replace selects it alone.
        let add = matches!(
            mode,
            SelectMode::Toggle | SelectMode::Add | SelectMode::RangeAdd
        );
        let changed = match mode {
            SelectMode::Toggle => true,
            SelectMode::Add | SelectMode::RangeAdd if extend.is_none() => !selected,
            _ => extend.is_some() || !selected,
        };
        if let Some(from) = extend {
            self.model
                .extend_select(from, (channel, t), mode == SelectMode::RangeAdd);
        } else if changed {
            if self.model.channels[channel].group {
                self.model.select_summary(channel, t, add);
            } else {
                self.model.select(channel, t, add);
            }
        }
        self.drag = (self.editable && self.model.editable(channel)).then(|| Edit::Keys {
            last: self.surface.axis.t(x),
            keys: self.derived_selection(cx),
            delta: 0.,
        });
        Some(changed)
    }

    /// Continue a key, duplicate or transform-box drag to body-local `x`: a preview until
    /// [`DopeSheet::release`].
    pub fn drag_to(&mut self, x: f64, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let t = self.surface.axis.t(x);
        match self.drag.clone() {
            Some(Edit::Keys { last, keys, delta }) => {
                // Measured from where the drag started, within the host's time bounds.
                let origin = last - delta;
                let total = snap_time(t - origin, self.format);
                let step = self.doc(cx).clamp_delta(&keys, total) - delta;
                if step != 0. && self.model.translate(step, self.format) {
                    self.drag = Some(Edit::Keys {
                        last: last + step,
                        keys,
                        delta: delta + step,
                    });
                    cx.notify();
                }
            }
            Some(Edit::Duplicate {
                origin,
                keys,
                delta,
            }) => {
                let total = self
                    .doc(cx)
                    .clamp_delta(&keys, snap_time(t - origin, self.format));
                if total == delta {
                    return;
                }
                let shown = if total == 0. {
                    self.resync(cx);
                    true
                } else {
                    self.preview(
                        DopeAction::DuplicateKeys {
                            keys: keys.clone(),
                            delta: total,
                        },
                        cx,
                    )
                };
                if shown {
                    self.drag = Some(Edit::Duplicate {
                        origin,
                        keys,
                        delta: total,
                    });
                    cx.notify();
                }
            }
            Some(Edit::Scale {
                keys,
                anchor,
                edge,
                origin,
                factor,
            }) => {
                let side = edge - anchor;
                let moved = snap_time(edge + t - origin, self.format);
                // At least a frame from the anchor, on the side it started.
                let span = ((moved - anchor) * side.signum()).max(self.frame_step());
                let next = self.doc(cx).clamp_factor(&keys, anchor, span / side.abs());
                if next == factor {
                    return;
                }
                let shown = if next == 1. {
                    self.resync(cx);
                    true
                } else {
                    self.preview(
                        DopeAction::ScaleKeys {
                            keys: keys.clone(),
                            anchor,
                            factor: next,
                            snap: self.snap_steps(),
                        },
                        cx,
                    )
                };
                if shown {
                    self.drag = Some(Edit::Scale {
                        keys,
                        anchor,
                        edge,
                        origin,
                        factor: next,
                    });
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    /// The action a finished gesture commits.
    fn take_commit(&mut self, cx: &App) -> Option<DopeAction> {
        match self.drag.take()? {
            Edit::Keys { keys, delta, .. } => {
                (delta != 0.).then_some(DopeAction::RetimeKeys { keys, delta })
            }
            Edit::Box {
                segment: Some(segment),
                moved: false,
                add,
                ..
            } => Some(DopeAction::SelectSegments {
                segments: vec![segment],
                add,
            }),
            Edit::Box { .. } => Some(DopeAction::Select {
                keys: self.derived_selection(cx),
                add: false,
            }),
            Edit::Duplicate { keys, delta, .. } => {
                (delta != 0.).then_some(DopeAction::DuplicateKeys { keys, delta })
            }
            Edit::Scale {
                keys,
                anchor,
                factor,
                ..
            } => (factor != 1.).then_some(DopeAction::ScaleKeys {
                keys,
                anchor,
                factor,
                snap: self.snap_steps(),
            }),
            Edit::Value {
                key, value, from_v, ..
            } => (value != from_v).then_some(DopeAction::SetKeyValue { key, value }),
            Edit::Bend { key, amount, .. } => {
                (amount != 0.).then_some(DopeAction::BendSegment { key, amount })
            }
        }
    }

    /// Abort the gesture in progress (a key move, duplicate, scale, value or bend drag, or a
    /// box selection): the keys go back to where they were, the viewport and the selection
    /// stay, and nothing is committed or emitted. The release that follows does nothing.
    /// Escape does this while the sheet has focus. Returns whether a gesture was cancelled.
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        self.resync(cx);
        cx.notify();
        true
    }

    /// Whether a pointer gesture is in progress (see [`Self::cancel_drag`]).
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// End the gesture and commit it (one action).
    pub fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = self.take_commit(cx) {
            self.perform(action, cx).ok();
        }
        // The preview is dropped: rebuild the cache from the document (a refused or empty
        // commit leaves it as it was).
        self.resync(cx);
        cx.notify();
    }
    fn local(&self, p: guiraffe_gpui::Point<Pixels>) -> (f64, f32) {
        let b = self.body.get();
        (
            f64::from(f32::from(p.x - b.origin.x)),
            f32::from(p.y - b.origin.y),
        )
    }
    /// The snapped, non-negative time under a window point, its x held inside the plot.
    fn ruler_time(&self, p: guiraffe_gpui::Point<Pixels>) -> f64 {
        let (x, _) = self.local(p);
        let x = x.clamp(0., self.surface.axis.width);
        snap_time(self.surface.axis.t(x), self.format).max(0.)
    }
    /// The row at body-local content y (offset applied), by the row tops.
    fn row_at(&self, content_y: f64) -> Option<usize> {
        let tops = &self.derived.tops;
        if !(content_y >= 0. && tops.last().is_some_and(|t| content_y < *t)) {
            return None;
        }
        Some(tops.partition_point(|t| *t <= content_y) - 1)
    }
    fn flag_action(&self, channel: usize, kind: ChannelControl, cx: &App) -> Option<DopeAction> {
        let c = self.doc(cx).channels().get(channel)?;
        let (flag, on) = match kind {
            ChannelControl::Expand => (ChannelFlag::Collapsed, !c.collapsed),
            ChannelControl::Mute => (ChannelFlag::Muted, !c.muted),
            ChannelControl::Lock => (ChannelFlag::Locked, !c.locked),
            ChannelControl::Visibility => (ChannelFlag::Visible, !c.visible),
            ChannelControl::Curve => (ChannelFlag::Expanded, !c.expanded),
        };
        Some(DopeAction::SetChannelFlag {
            channel: c.id,
            flag,
            on,
        })
    }
}

impl DopeSheet {
    /// The doc channel shown on display row `row`.
    fn row_channel<'a>(&self, row: usize, cx: &'a App) -> Option<(usize, &'a DopeChannel)> {
        let index = self.model.rows().get(row)?.channel;
        Some((index, &**self.doc(cx).channels().get(index)?))
    }

    /// The value key that starts the segment under time `t` on `channel`.
    fn segment_at(c: &DopeChannel, t: f64) -> Option<KeyRef> {
        let keys = c.curve.keys();
        let i = keys.partition_point(|k| k.key.t <= t).checked_sub(1)?;
        keys.get(i + 1)?;
        Some(KeyRef {
            channel: c.id,
            key: keys[i].id,
        })
    }

    /// Right-click on a value segment: the next interpolation mode.
    fn segment_interp_action(
        &self,
        position: guiraffe_gpui::Point<Pixels>,
        cx: &App,
    ) -> Option<DopeAction> {
        if !self.right_click_cycles_interp {
            return None;
        }
        let (x, y) = self.local(position);
        let row = self.row_at(f64::from(y) + self.offset)?;
        let (_, c) = self.row_channel(row, cx)?;
        if c.kind != ChannelKind::Value {
            return None;
        }
        let key = Self::segment_at(c, self.surface.axis.t(x))?;
        let interp = c.curve.key(key.key)?.key.interp.next();
        Some(DopeAction::SetSegmentInterp { key, interp })
    }

    /// One step of the body's gesture (positions local to the body).
    fn body_step(
        view: &guiraffe_gpui::WeakEntity<Self>,
        step: GestureStep<()>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(sheet) = view.upgrade() else { return };
        let origin = sheet.read(cx).gestures.bounds().origin;
        if let Some(at) = step.position()
            && Self::offer_content(view, &step, origin + at, window, cx)
        {
            return;
        }
        match step {
            GestureStep::Press(p) if p.button == MouseButton::Right => {
                let action = sheet
                    .read(cx)
                    .segment_interp_action(origin + p.position, cx);
                if let Some(action) = action {
                    route(view, action, Source::Pointer, false, window, cx);
                }
            }
            GestureStep::Press(p) if p.button == MouseButton::Left => Self::pointer_press(
                view,
                origin + p.position,
                &p.modifiers,
                p.click_count,
                window,
                cx,
            ),
            GestureStep::Begin(d) | GestureStep::Update(d) if d.button == MouseButton::Left => {
                sheet.update(cx, |this, cx| this.drag_move(origin + d.position, cx))
            }
            GestureStep::End(GestureDrag {
                button: MouseButton::Left,
                ..
            })
            | GestureStep::Click(Click {
                button: MouseButton::Left,
                ..
            }) => Self::finish_gesture(view, window, cx),
            GestureStep::Cancel(_) => {
                sheet.update(cx, |this, cx| this.cancel_drag(cx));
            }
            _ => {}
        }
    }

    /// One step of the ruler's gesture: the press seeks, a drag scrubs (one bus `seek` per
    /// new time).
    fn scrub_step(
        view: &guiraffe_gpui::WeakEntity<Self>,
        step: GestureStep<()>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(sheet) = view.upgrade() else { return };
        let origin = sheet.read(cx).scrub.bounds().origin;
        match step {
            GestureStep::Press(p) => {
                let t = sheet.update(cx, |this, cx| {
                    this.scrubbing = true;
                    cx.notify();
                    this.ruler_time(origin + p.position)
                });
                route(
                    view,
                    DopeAction::Seek(t),
                    Source::Pointer,
                    false,
                    window,
                    cx,
                );
            }
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                let (t, playhead) = {
                    let this = sheet.read(cx);
                    (this.ruler_time(origin + d.position), this.playhead())
                };
                if t != playhead {
                    route(
                        view,
                        DopeAction::Seek(t),
                        Source::Pointer,
                        false,
                        window,
                        cx,
                    );
                }
            }
            GestureStep::End(_) | GestureStep::Click(_) | GestureStep::Cancel(_) => {
                sheet.update(cx, |this, cx| {
                    if std::mem::take(&mut this.scrubbing) {
                        cx.notify();
                    }
                })
            }
            GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    /// A left press on the body at `position` (window space).
    fn pointer_press(
        view: &guiraffe_gpui::WeakEntity<Self>,
        position: guiraffe_gpui::Point<Pixels>,
        modifiers: &Modifiers,
        click_count: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(sheet) = view.upgrade() else { return };
        let action = sheet.update(cx, |this, cx| {
            let m = this.modifiers;
            let mode = m.select.click_mode(modifiers);
            // The model has no XOR box: a toggle box adds, like an add box.
            let add = m.select.box_mode(modifiers) != SelectMode::Replace;
            let on = |k: Option<guiraffe_geometry::Modifier>| k.is_some_and(|k| k.held(modifiers));
            let duplicate = on(m.duplicate_drag);
            let value = !duplicate && on(m.value_drag);
            let bend = !duplicate && !value && on(m.bend_drag);
            let (x, y) = this.local(position);
            // A transform-box side scales the selection around the other side.
            if let Some((anchor, edge)) = this.transform_handle(x, y) {
                this.drag = Some(Edit::Scale {
                    keys: this.selected_keys(cx),
                    anchor,
                    edge,
                    origin: this.surface.axis.t(x),
                    factor: 1.,
                });
                return None;
            }
            let content = f64::from(y) + this.offset;
            let Some(row) = this.row_at(content) else {
                this.start_box(x, y, add, None);
                cx.notify();
                return None;
            };
            this.cursor_row = row;
            let t = snap_time(this.surface.axis.t(x), this.format).max(0.);
            if let Some(repaint) = this.press_key(row, x, mode, cx) {
                if duplicate && let Some(Edit::Keys { keys, .. }) = this.drag.take() {
                    this.drag = Some(Edit::Duplicate {
                        origin: this.surface.axis.t(x),
                        keys,
                        delta: 0.,
                    });
                }
                // The value modifier on a value key edits its value instead of its time.
                let value_key = value
                    && this.editable
                    && this.row_channel(row, cx).is_some_and(|(_, c)| {
                        c.kind == ChannelKind::Value && this.doc(cx).editable(c.id)
                    });
                if value_key
                    && let Some(&(index, bits)) = this.model.selected.iter().next()
                    && let Some(key) = this.key_at(index, f64::from_bits(bits), cx)
                    && let Some(v) = this.doc(cx).key(key).map(|k| k.key.v)
                {
                    this.drag = Some(Edit::Value {
                        key,
                        from_y: y,
                        from_v: v,
                        value: v,
                    });
                }
                if !repaint {
                    return None; // already selected: only the gesture starts
                }
                cx.notify();
                let keys = this.derived_selection(cx);
                return Some(DopeAction::Select { keys, add: false });
            }
            let (_, c) = this.row_channel(row, cx)?;
            let kind = c.kind;
            let id = c.id;
            let editable = this.editable && this.doc(cx).editable(id);
            if editable && click_count >= 2 && kind != ChannelKind::Toggle && !c.group {
                return Some(DopeAction::InsertKey {
                    channel: id,
                    t,
                    value: None,
                });
            }
            if editable && kind == ChannelKind::Toggle && !c.group {
                return Some(DopeAction::ToggleSpan { channel: id, t });
            }
            let segment = (kind == ChannelKind::Value)
                .then(|| Self::segment_at(c, this.surface.axis.t(x)))
                .flatten();
            if editable
                && bend
                && let Some(key) = segment
            {
                this.drag = Some(Edit::Bend {
                    key,
                    from_y: y,
                    amount: 0.,
                });
                return None;
            }
            this.start_box(x, y, add, segment);
            cx.notify();
            None
        });
        if let Some(action) = action {
            route(view, action, Source::Pointer, false, window, cx);
        }
    }

    /// End the pointer gesture and commit it as one bus batch (the release, anywhere).
    fn finish_gesture(view: &guiraffe_gpui::WeakEntity<Self>, window: &mut Window, cx: &mut App) {
        let Some(sheet) = view.upgrade() else { return };
        if sheet.read(cx).drag.is_none() {
            return;
        }
        let commit = sheet.update(cx, |this, cx| {
            if let Some(Edit::Box {
                segment: Some(key),
                moved: false,
                add,
                ..
            }) = this.drag
            {
                cx.emit(DopeEvent::SegmentClicked {
                    key,
                    add,
                    source: Source::Pointer,
                });
            }
            let commit = this.take_commit(cx);
            this.resync(cx);
            cx.notify();
            commit
        });
        if let Some(action) = commit {
            route(view, action, Source::Pointer, true, window, cx);
        }
    }

    fn start_box(&mut self, x: f64, y: f32, add: bool, segment: Option<KeyRef>) {
        if !add {
            self.model.selected.clear();
        }
        self.drag = Some(Edit::Box {
            start: (self.surface.axis.t(x), f64::from(y) + self.offset),
            end: (x, y),
            add,
            base: self.model.selected.clone(),
            segment,
            moved: false,
        });
    }

    /// The pointer moved to `position` (window space) during a body gesture.
    fn drag_move(&mut self, position: guiraffe_gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let (x, y) = self.local(position);
        match &mut self.drag {
            Some(Edit::Box {
                start,
                end,
                add,
                base,
                moved,
                ..
            }) => {
                // A click on a segment selects it; a few pixels of travel make a box.
                if !*moved {
                    let from = self.surface.axis.x(start.0);
                    let from_y = start.1 - self.offset;
                    if (x - from).abs() < 3. && (f64::from(y) - from_y).abs() < 3. {
                        return;
                    }
                    *moved = true;
                }
                *end = (x, y);
                let a = self
                    .derived
                    .tops
                    .partition_point(|t| *t <= start.1)
                    .saturating_sub(1);
                let b = self
                    .derived
                    .tops
                    .partition_point(|t| *t <= f64::from(y) + self.offset)
                    .saturating_sub(1);
                if *add {
                    self.model.selected = base.clone();
                }
                let (t0, add) = (start.0, *add);
                self.model
                    .box_select(a.min(b)..=a.max(b), t0, self.surface.axis.t(x), add);
                cx.notify();
            }
            Some(Edit::Value {
                key,
                from_y,
                from_v,
                value,
            }) => {
                let bounds = self
                    .doc
                    .get(cx)
                    .channel(key.channel)
                    .map(|c| c.curve.bounds)
                    .unwrap_or_default();
                // The full row height spans the channel's range.
                let span = bounds.hi - bounds.lo;
                let next = bounds.clamp(*from_v - f64::from(y - *from_y) / f64::from(ROW_H) * span);
                if next != *value {
                    *value = next;
                    cx.notify();
                }
            }
            Some(Edit::Bend { from_y, amount, .. }) => {
                let next = (f64::from(*from_y - y) / 40.).clamp(-1., 1.);
                if next != *amount {
                    *amount = next;
                    cx.notify();
                }
            }
            Some(Edit::Keys { .. } | Edit::Duplicate { .. } | Edit::Scale { .. }) => {
                self.drag_to(x, cx)
            }
            None => {}
        }
    }

    /// The actions a key press runs, by the key map (see [`DopeKeyMap::default`]).
    fn key_actions(
        &mut self,
        e: &guiraffe_gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> Vec<DopeAction> {
        let Some(command) = self
            .key_map
            .command(&e.keystroke.key, &e.keystroke.modifiers)
        else {
            return vec![];
        };
        let keys = self.selected_keys(cx);
        let step = self.frame_step();
        let playhead = self.playhead();
        let row = self
            .row_channel(self.cursor_row, cx)
            .map(|(_, c)| c.clone());
        use DopeCommand::*;
        match command {
            Delete => vec![DopeAction::RemoveKeys(keys)],
            NudgeBack => vec![DopeAction::RetimeKeys { keys, delta: -step }],
            NudgeForward => vec![DopeAction::RetimeKeys { keys, delta: step }],
            NudgeBackLarge => vec![DopeAction::RetimeKeys {
                keys,
                delta: -self.large_step(),
            }],
            NudgeForwardLarge => vec![DopeAction::RetimeKeys {
                keys,
                delta: self.large_step(),
            }],
            SelectAll => vec![DopeAction::Select {
                keys: self.all_keys(cx),
                add: false,
            }],
            Duplicate => vec![DopeAction::DuplicateKeys { keys, delta: step }],
            CursorUp | CursorDown => {
                let last = self.model.rows().len().saturating_sub(1);
                let next = if command == CursorUp {
                    self.cursor_row.saturating_sub(1)
                } else {
                    (self.cursor_row + 1).min(last)
                };
                if next != self.cursor_row {
                    self.cursor_row = next;
                    self.scroll_row_into_view(next, self.body_height());
                    cx.notify();
                }
                vec![]
            }
            StepBack => vec![DopeAction::Seek(snap_time(
                (playhead - step).max(0.),
                self.format,
            ))],
            StepForward => vec![DopeAction::Seek(snap_time(playhead + step, self.format))],
            PreviousKey | NextKey => {
                let Some(c) = row.filter(|c| !c.group) else {
                    return vec![];
                };
                let ks = c.curve.keys();
                let target = if command == NextKey {
                    ks.iter().find(|k| k.key.t > playhead)
                } else {
                    ks.iter().rev().find(|k| k.key.t < playhead)
                };
                target.map_or(vec![], |k| {
                    vec![
                        DopeAction::Select {
                            keys: vec![KeyRef {
                                channel: c.id,
                                key: k.id,
                            }],
                            add: false,
                        },
                        DopeAction::Seek(k.key.t),
                    ]
                })
            }
            InsertAtPlayhead => match row.filter(|c| !c.group) {
                Some(c) if c.kind == ChannelKind::Toggle => vec![DopeAction::ToggleSpan {
                    channel: c.id,
                    t: playhead,
                }],
                Some(c) => vec![DopeAction::InsertKey {
                    channel: c.id,
                    t: playhead,
                    value: None,
                }],
                None => vec![],
            },
            CycleInterp => {
                let doc = self.doc(cx);
                keys.iter()
                    .filter_map(|k| {
                        let c = doc.channel(k.channel)?;
                        let key = c.curve.key(k.key)?;
                        (c.kind == ChannelKind::Value).then(|| DopeAction::SetSegmentInterp {
                            key: *k,
                            interp: key.key.interp.next(),
                        })
                    })
                    .collect()
            }
            Copy => {
                self.clipboard = self.copy_selected(cx);
                vec![]
            }
            Paste => self
                .paste_action(self.retarget(self.clipboard.clone(), cx), playhead)
                .into_iter()
                .collect(),
        }
    }

    /// A bar in musical time, a second in frames, else ten steps.
    fn large_step(&self) -> f64 {
        match self.format {
            TimeFormat::Musical { beats_per_bar, .. } => f64::from(beats_per_bar.max(1)),
            TimeFormat::Frames(fps) if fps > 0. => 1.,
            _ => 10. * self.frame_step(),
        }
    }

    /// Keys copied from one channel paste into the cursor row's channel instead.
    fn retarget(&self, mut keys: Vec<CopiedKey>, cx: &App) -> Vec<CopiedKey> {
        let one = keys
            .first()
            .map(|(c, ..)| *c)
            .filter(|c| keys.iter().all(|(k, ..)| k == c));
        if one.is_some()
            && let Some((_, row)) = self.row_channel(self.cursor_row, cx)
            && !row.group
        {
            for (c, ..) in &mut keys {
                *c = row.id;
            }
        }
        keys
    }

    fn paste_action(&self, keys: Vec<CopiedKey>, at: f64) -> Option<DopeAction> {
        (!keys.is_empty()).then_some(DopeAction::PasteKeys { keys, at })
    }

    fn scroll_row_into_view(&mut self, row: usize, height: f64) {
        if let (Some(top), Some(bottom)) =
            (self.derived.tops.get(row), self.derived.tops.get(row + 1))
        {
            self.offset = orient::scroll_into_view(self.offset, *top, *bottom, height);
        }
    }

    fn body_height(&self) -> f64 {
        f64::from(f32::from(self.body.get().size.height))
    }

    /// The row the keyboard acts on.
    pub fn cursor_row(&self) -> usize {
        self.cursor_row
    }

    /// The vertical scroll: how far the first content row sits above the body's top.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// Scroll the rows so the body's top shows content y `offset` (clamped to the rows),
    /// for a host pan such as a middle-drag or Space-drag.
    pub fn set_offset(&mut self, offset: f64, cx: &mut Context<Self>) {
        self.scroll_rows_to(offset, cx);
    }

    /// `channel`'s key row in body coordinates (scroll applied; the curve lane of an
    /// expanded channel is below it), or `None` when its row isn't shown.
    pub fn row_rect(&self, channel: ChannelId, cx: &App) -> Option<Bounds<Pixels>> {
        let row = self.row_of(channel, cx)?;
        let top = self.derived.tops.get(row)? - self.offset;
        Some(Bounds::new(
            guiraffe_gpui::point(px(0.), px(top as f32)),
            guiraffe_gpui::size(px(self.surface.axis.width as f32), px(ROW_H)),
        ))
    }

    /// Which modifier starts which pointer gesture (see [`DopeModifiers`]).
    pub fn set_modifiers(&mut self, modifiers: DopeModifiers, cx: &mut Context<Self>) {
        self.modifiers = modifiers;
        cx.notify();
    }

    pub fn modifiers(&self) -> DopeModifiers {
        self.modifiers
    }

    /// Replace the key map. Keys it doesn't bind reach the host's handlers.
    pub fn set_key_map(&mut self, key_map: DopeKeyMap, cx: &mut Context<Self>) {
        self.key_map = key_map;
        cx.notify();
    }

    pub fn key_map(&self) -> &DopeKeyMap {
        &self.key_map
    }

    /// Show the transform box on selections of keys at two or more times (on by default):
    /// dragging a side scales the keys around the other side, committed as one
    /// [`DopeAction::ScaleKeys`].
    pub fn set_transform_box(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.transform_box != on {
            self.transform_box = on;
            cx.notify();
        }
    }

    /// The selected value segments, each by the key it starts at.
    pub fn selected_segments(&self, cx: &App) -> Vec<KeyRef> {
        self.doc(cx).selected_segments.iter().copied().collect()
    }

    /// What the pointer is over (drawn with the hover tint).
    pub fn hovered(&self) -> Option<DopeHover> {
        self.hover.map(|h| h.target)
    }

    /// The selected keys, each with its time after the earliest one (see
    /// [`DopeDoc::copy`]). The key map's Copy keeps them for its Paste.
    pub fn copy_selected(&self, cx: &App) -> Vec<CopiedKey> {
        let keys = self.selected_keys(cx);
        self.doc(cx).copy(&keys)
    }

    /// Paste copied keys at `at`, keeping their relative timing (a user action: one
    /// [`DopeAction::PasteKeys`], one undo step).
    pub fn paste(
        &mut self,
        keys: Vec<CopiedKey>,
        at: f64,
        cx: &mut Context<Self>,
    ) -> Option<DopeChange> {
        let action = self.paste_action(keys, at)?;
        self.perform(action, cx).ok().flatten()
    }

    /// The transform box over the selection (in the cache, so it follows a preview), when
    /// it shows: the keys span two or more times and the sheet is editable.
    fn transform_box(&self) -> Option<TransformBox> {
        if !self.transform_box || !self.editable || self.model.selected.len() < 2 {
            return None;
        }
        let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
        for (_, bits) in &self.model.selected {
            let t = f64::from_bits(*bits);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
        if t1 <= t0 {
            return None;
        }
        let mut rows = self
            .model
            .rows()
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                self.model
                    .selected
                    .range((r.channel, 0)..=(r.channel, u64::MAX))
                    .next()
                    .is_some()
            })
            .map(|(i, _)| i);
        let first = rows.next()?;
        let last = rows.next_back().unwrap_or(first);
        let top = self.derived.tops.get(first)? - self.offset;
        let bottom = self.derived.tops.get(last)? - self.offset + f64::from(ROW_H);
        Some(TransformBox {
            x0: self.surface.axis.x(t0) - BOX_PAD,
            x1: self.surface.axis.x(t1) + BOX_PAD,
            t0,
            t1,
            top,
            bottom,
        })
    }

    /// A transform-box side under body-local `(x, y)`: `(anchor, edge)` times.
    fn transform_handle(&self, x: f64, y: f32) -> Option<(f64, f64)> {
        let b = self.transform_box()?;
        let y = f64::from(y);
        if y < b.top || y > b.bottom {
            return None;
        }
        if (x - b.x0).abs() <= HANDLE_GRAB {
            Some((b.t1, b.t0))
        } else if (x - b.x1).abs() <= HANDLE_GRAB {
            Some((b.t0, b.t1))
        } else {
            None
        }
    }

    /// The key or value segment under a window point, for the hover tint.
    fn hover_at(&self, p: guiraffe_gpui::Point<Pixels>, cx: &App) -> Option<Hover> {
        let (x, y) = self.local(p);
        let content = f64::from(y) + self.offset;
        let row = self.row_at(content)?;
        if content - self.derived.tops.get(row)? >= f64::from(ROW_H) {
            return None; // over a curve lane
        }
        if let Some((channel, t)) = self.key_hit(row, x) {
            return self.key_at(channel, t, cx).map(|key| Hover {
                target: DopeHover::Key(key),
                row,
                t,
            });
        }
        let (_, c) = self.row_channel(row, cx)?;
        if c.kind != ChannelKind::Value || !c.visible {
            return None;
        }
        let t = self.surface.axis.t(x);
        Self::segment_at(c, t).map(|key| Hover {
            target: DopeHover::Segment(key),
            row,
            t,
        })
    }

    fn set_hover(&mut self, hover: Option<Hover>, cx: &mut Context<Self>) {
        if self.hover.map(|h| (h.target, h.row)) != hover.map(|h| (h.target, h.row)) {
            self.hover = hover;
            cx.notify();
        }
    }

    /// The live value while Alt-dragging a key, or the bend amount, formatted.
    fn readout_element(&mut self, cx: &App) -> Option<guiraffe_gpui::AnyElement> {
        let (channel, value) = match &self.drag {
            Some(Edit::Value { key, value, .. }) => (key.channel, *value),
            Some(Edit::Bend { amount, .. }) => {
                use std::fmt::Write;
                self.readout.clear();
                let _ = write!(self.readout, "bend {amount:+.2}");
                return Some(readout_label(self.readout.clone()));
            }
            _ => return None,
        };
        let c = self.doc(cx).channel(channel)?.clone();
        match &self.formatter {
            Some(f) => f.format(&c, value, &mut self.readout),
            None => c.format.write(value, &mut self.readout),
        }
        Some(readout_label(self.readout.clone()))
    }

    /// Curve editors for expanded value channels among rows `start..end`, kept in sync with
    /// the document; their edits commit as one `SetCurve` action each.
    fn lane_elements(
        &mut self,
        start: usize,
        end: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<guiraffe_gpui::AnyElement> {
        let doc = self.doc(cx).clone();
        let axis = self.surface.axis;
        let mut out = Vec::new();
        let mut keep = Vec::new();
        for row in start..end {
            let Some(index) = self.model.rows().get(row).map(|r| r.channel) else {
                continue;
            };
            let Some(c) = doc.channels().get(index) else {
                continue;
            };
            if !(c.expanded && c.kind == ChannelKind::Value) {
                continue;
            }
            keep.push(c.id);
            let curve = || {
                let mut curve = crate::Curve::default();
                for k in c.curve.keys() {
                    curve.set(k.key);
                }
                curve
            };
            let ptr = Arc::as_ptr(c);
            let generation = self.lane_generation;
            let (lane, fresh) = match self.lanes.get_mut(&c.id) {
                Some((lane, _, seen, applied)) => {
                    let fresh = *seen != ptr || *applied != generation;
                    if *seen != ptr {
                        *seen = ptr;
                        lane.update(cx, |l, cx| l.set_curve(curve(), cx));
                    }
                    *applied = generation;
                    (lane.clone(), fresh)
                }
                None => {
                    let lane = crate::CurveView::new(
                        curve(),
                        axis.start,
                        axis.end(),
                        c.curve.bounds.lo,
                        c.curve.bounds.hi,
                        cx,
                    );
                    let channel = c.id;
                    let sheet = cx.weak_entity();
                    let subscription = cx.subscribe_in(
                        &lane,
                        window,
                        move |_, lane, e: &crate::CurveEvent, window, cx| {
                            if matches!(e, crate::CurveEvent::Changed | crate::CurveEvent::Released)
                            {
                                let keys = lane.read(cx).curve().keys().to_vec();
                                let sheet = sheet.clone();
                                window.defer(cx, move |window, cx| {
                                    route(
                                        &sheet,
                                        DopeAction::SetCurve { channel, keys },
                                        Source::Pointer,
                                        true,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        },
                    );
                    self.lanes
                        .insert(c.id, (lane.clone(), subscription, ptr, generation));
                    (lane, true)
                }
            };
            let spec = self.curve_lane(c.id);
            let (lo, hi) = spec.window(c);
            if fresh {
                let segments = spec.segments.clone();
                let axis = spec.axis.clone().unwrap_or_else(|| {
                    Rc::new(ChannelLabels {
                        channel: c.clone(),
                        formatter: self.formatter.clone(),
                    })
                });
                lane.update(cx, |l, cx| {
                    l.set_segment_curve(segments, cx);
                    l.set_value_axis(Some(axis), cx);
                });
            }
            lane.update(cx, |l, cx| {
                let editable = self.editable && doc.editable(c.id);
                if l.is_editable() != editable {
                    l.set_editable(editable, cx);
                }
                l.set_view(axis.start, axis.scale, lo, hi, cx)
            });
            let top = (self.derived.tops[row] - self.offset) as f32 + ROW_H;
            out.push(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(top))
                    .h(px(LANE_H))
                    .child(lane)
                    .into_any_element(),
            );
        }
        self.lanes.retain(|id, _| keep.contains(id));
        out
    }
}

fn readout_label(text: String) -> guiraffe_gpui::AnyElement {
    div()
        .absolute()
        .top(px(4.))
        .right(px(8.))
        .px(px(6.))
        .rounded(px(4.))
        .text_size(px(11.))
        .child(text)
        .into_any_element()
}

impl Observe for DopeSheet {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(guiraffe_core::widget_value::Value::Num(self.playhead())),
            disabled: Some(!self.editable),
            ..Default::default()
        }
    }
}

/// The bus outcome of a [`DopeAction`]: the [`DopeChange`], or empty for a no-op.
pub struct DopeOutcome(pub Option<DopeChange>);

impl From<DopeOutcome> for Outcome {
    fn from(o: DopeOutcome) -> Self {
        o.0.map_or(Outcome::EMPTY, |c| Outcome((&c).into()))
    }
}

impl Drive for DopeSheet {
    type Action = DopeAction;
    type Output = DopeOutcome;
    fn decode(action: &Action) -> Result<DopeAction, ActionError> {
        DopeAction::decode(action)
    }
    fn apply(
        &mut self,
        action: DopeAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<DopeOutcome, ActionError> {
        self.perform(action, cx).map(DopeOutcome)
    }
}
#[derive(Clone, PartialEq)]
struct ChannelHeader {
    id: ChannelId,
    channel: usize,
    depth: usize,
    name: guiraffe_gpui::SharedString,
    color: ColorName,
    group: bool,
    collapsed: bool,
    muted: bool,
    locked: bool,
    visible: bool,
    /// A value channel (it can expand into a curve lane).
    value: bool,
    expanded: bool,
    /// Top relative to the first visible row.
    y: f32,
    owner: guiraffe_gpui::WeakEntity<DopeSheet>,
}

#[derive(Clone, Copy)]
enum ChannelControl {
    Expand,
    Mute,
    Lock,
    Visibility,
    /// Expand a value channel into a curve lane.
    Curve,
}

impl ChannelHeader {
    fn control(&self, kind: ChannelControl, theme: &Theme) -> impl IntoElement + use<> {
        let (id, label, icon, selected, disabled) = match kind {
            ChannelControl::Expand => (
                "channel-expand",
                "Expand or collapse channel",
                if !self.group {
                    IconName::Minus
                } else if self.collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                },
                false,
                !self.group,
            ),
            ChannelControl::Mute => (
                "channel-mute",
                "Mute channel",
                if self.muted {
                    IconName::VolumeX
                } else {
                    IconName::Volume2
                },
                self.muted,
                false,
            ),
            ChannelControl::Lock => (
                "channel-lock",
                "Lock channel",
                if self.locked {
                    IconName::Lock
                } else {
                    IconName::LockOpen
                },
                self.locked,
                false,
            ),
            ChannelControl::Visibility => (
                "channel-visible",
                "Channel visibility",
                if self.visible {
                    IconName::Eye
                } else {
                    IconName::EyeOff
                },
                false,
                false,
            ),
            ChannelControl::Curve => (
                "channel-curve",
                "Show the curve editor",
                IconName::PanelBottom,
                self.expanded,
                !self.value,
            ),
        };
        let owner = self.owner.clone();
        let channel = self.channel;
        let foreground = if disabled {
            theme.muted_foreground.opacity(0.5)
        } else {
            theme.secondary_foreground
        };
        let hover = theme.accent.opacity(if theme.is_dark() { 0.5 } else { 1. });
        let hover_foreground = theme.accent_foreground;
        let active = theme.button_active;
        let radius = theme.radius;
        let inner = div()
            .debug_selector(move || format!("{id}-{channel}"))
            .id((id, channel))
            .role(Role::Button)
            .aria_description(label)
            .aria_selected(selected)
            .size_5()
            .flex_shrink_0()
            .when(selected, |el| el.bg(theme.secondary_active).rounded(radius))
            .when(!disabled && !selected, |el| {
                el.hover(move |style| style.bg(hover).rounded(radius))
                    .active(move |style| style.bg(active).rounded(radius))
            })
            .when(!disabled, |el| {
                el.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        let Some(sheet) = owner.upgrade() else { return };
                        let action = sheet.read(cx).flag_action(channel, kind, cx);
                        if let Some(action) = action {
                            route(&owner, action, Source::Pointer, false, window, cx);
                        }
                    })
            })
            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
            .a11y_disabled(disabled);
        button::ChannelButton {
            inner,
            icon: icon.path(),
            foreground,
            hover_foreground: (!disabled && !selected).then_some(hover_foreground),
        }
    }
}

struct HeaderColumn {
    slot: Option<DopeRowSlot>,
    extra_width: Pixels,
    rows: Vec<ChannelHeader>,
    top: f32,
}

impl Render for HeaderColumn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .children(self.rows.iter().map(|header| {
                let slot = self
                    .slot
                    .as_ref()
                    .and_then(|build| build(header.id, window, cx));
                header
                    .element(cx)
                    .children(slot.map(|child| {
                        div()
                            .w(self.extra_width)
                            .h_full()
                            .flex_none()
                            .flex()
                            .justify_end()
                            .overflow_hidden()
                            .child(child)
                    }))
                    .absolute()
                    .top(px(self.top + header.y))
                    .w(px(NAME_W) + self.extra_width)
                    .h(px(ROW_H))
            }))
    }
}

impl ChannelHeader {
    fn element(&self, cx: &App) -> guiraffe_gpui::Div {
        let theme = GuiraffeTheme::global(cx);
        let control_theme = cx.theme();
        div()
            .size_full()
            .flex()
            .items_center()
            .pl(px(self.depth as f32 * 12.))
            .child(self.control(ChannelControl::Expand, control_theme))
            .child(
                div()
                    .w(px(4.))
                    .h(px(12.))
                    .rounded(px(2.))
                    .mr(px(4.))
                    .bg(theme
                        .variant(Some(self.color), Variant::Filled)
                        .background
                        .to_hsla()),
            )
            .child(div().flex_1().overflow_hidden().child(self.name.clone()))
            .child(self.control(ChannelControl::Mute, control_theme))
            .child(self.control(ChannelControl::Lock, control_theme))
            .child(self.control(ChannelControl::Visibility, control_theme))
            .when(self.value, |el| {
                el.child(self.control(ChannelControl::Curve, control_theme))
            })
    }
}

fn key_indices(
    times: &[f64],
    first: usize,
    end: usize,
    spacing: Option<f64>,
) -> impl Iterator<Item = usize> + Clone + '_ {
    std::iter::successors((first < end).then_some(first), move |&index| {
        let next = index + 1;
        // Preserve the source sequence for picking and editing. Only the
        // rendered marks skip diamonds that overlap at this zoom.
        let next = if let Some(spacing) = spacing
            && next < end
            && times[next] < times[index] + spacing
        {
            next + times[next..end].partition_point(|&t| t < times[index] + spacing)
        } else {
            next
        };
        (next < end).then_some(next)
    })
}

#[derive(Clone, Copy)]
struct KeyMark {
    channel: usize,
    time: f64,
    x: f64,
    y: f64,
    selected: bool,
    shape: KeyShape,
    hold: Option<f64>,
    muted: bool,
    summary: bool,
    locked: bool,
}

/// Rows overlapping the viewport. `tops` holds each row's content y (one more entry than
/// rows); rows are `ROW_H` apart unless a lane is expanded.
fn viewport_rows<'a>(
    model: &'a DopeModel,
    tops: &'a [f64],
    axis: Axis,
    height: f64,
    offset: f64,
) -> impl Iterator<Item = KeyRow<'a>> + Clone + 'a {
    let n = model.rows().len().min(tops.len().saturating_sub(1));
    let start = tops
        .partition_point(|t| *t <= offset)
        .saturating_sub(1)
        .min(n);
    let end = tops
        .partition_point(|t| *t < offset + height)
        .min(n)
        .max(start);
    model.rows()[start..end]
        .iter()
        .enumerate()
        .filter(|(_, row)| model.channels[row.channel].visible)
        .map(move |(row_index, row)| {
            let channel = row.channel;
            let c = &model.channels[channel];
            let times = if row.summary {
                model.summary_keys(channel)
            } else {
                c.keys()
            };
            let first = times.partition_point(|t| *t < axis.t(-KEY_GRAB));
            let end = times.partition_point(|t| *t <= axis.t(axis.width + KEY_GRAB));
            let has_selection = model
                .selected
                .range((channel, 0)..=(channel, u64::MAX))
                .next()
                .is_some();
            // Check spacing where the keys actually fall. A tight cluster can
            // cover a few pixels even when most of the viewport is empty.
            let compact = !row.summary && c.decor.is_none() && !has_selection;
            let locked = !model.editable(channel);
            let y = tops[start + row_index] - offset;
            KeyRow {
                model,
                channel,
                axis,
                times: &times[first..end],
                first,
                summary: row.summary,
                compact,
                locked,
                muted: c.muted,
                y,
            }
        })
}

#[derive(Clone, Copy)]
struct KeyRow<'a> {
    model: &'a DopeModel,
    channel: usize,
    axis: Axis,
    times: &'a [f64],
    first: usize,
    summary: bool,
    compact: bool,
    locked: bool,
    muted: bool,
    y: f64,
}

impl<'a> KeyRow<'a> {
    fn indices(self) -> impl Iterator<Item = usize> + Clone + 'a {
        key_indices(
            self.times,
            0,
            self.times.len(),
            self.compact.then_some(4. * self.axis.scale),
        )
    }

    fn marks(self) -> impl Iterator<Item = KeyMark> + Clone + 'a {
        self.indices().map(move |index| {
            let time = self.times[index];
            let selected = if self.compact {
                false
            } else if self.summary {
                self.model.summary_selected(self.channel, time)
            } else {
                self.model
                    .selected
                    .contains(&(self.channel, time.to_bits()))
            };
            let (shape, hold) = if self.compact {
                (KeyShape::Diamond, None)
            } else {
                self.model
                    .key_display(self.channel, self.summary, self.first + index)
            };
            KeyMark {
                channel: self.channel,
                time,
                x: self.axis.x(time),
                y: self.y,
                selected,
                shape,
                hold: hold.map(|t| self.axis.x(t)),
                muted: self.muted,
                summary: self.summary,
                locked: self.locked,
            }
        })
    }
}

#[cfg(test)]
fn viewport_keys<'a>(
    model: &'a DopeModel,
    tops: &'a [f64],
    axis: Axis,
    height: f64,
    offset: f64,
) -> impl Iterator<Item = KeyMark> + 'a {
    viewport_rows(model, tops, axis, height, offset).flat_map(KeyRow::marks)
}

#[cfg(test)]
fn uniform_tops(rows: usize) -> Vec<f64> {
    (0..=rows).map(|i| i as f64 * f64::from(ROW_H)).collect()
}

// Telemetry views are siblings of the cached native sheet. Notifying a meter
// invalidates its ancestors, but leaves the native plot and header reusable.
struct SheetContent {
    owner: guiraffe_gpui::WeakEntity<DopeSheet>,
    _subscription: guiraffe_gpui::Subscription,
}

impl Render for SheetContent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let owner = self.owner.clone();
        guiraffe_gpui::container_query(move |size, window, cx| {
            owner
                .upgrade()
                .map(|sheet| sheet.update(cx, |sheet, cx| sheet.render_at_size(size, window, cx)))
                .unwrap_or_else(|| div().into_any_element())
        })
    }
}

impl Render for DopeSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = cx.entity();
        guiraffe_gpui::container_query(move |size, window, cx| {
            let Some((build, native)) = editor.read(cx).row_overlay.clone() else {
                return editor.update(cx, |sheet, cx| sheet.render_at_size(size, window, cx));
            };
            let rail_width = px(NAME_W) + editor.read(cx).header_extra_width;
            let (bar_right, bar_bottom) = editor.read(cx).bar_insets(GuiraffeTheme::global(cx));
            div()
                .relative()
                .size_full()
                .child(native.cached(guiraffe_gpui::StyleRefinement::default().size_full()))
                .child(
                    div()
                        .absolute()
                        .left(rail_width)
                        .right(px(bar_right))
                        .top(px(RULER_H))
                        .bottom(px(bar_bottom))
                        .overflow_hidden()
                        .child(guiraffe_gpui::container_query(move |_, window, cx| {
                            // Native prepaint above has established the visible rows and their offset.
                            let rows: Vec<_> = {
                                let sheet = editor.read(cx);
                                let top = sheet
                                    .derived
                                    .tops
                                    .get(sheet.first_header_row)
                                    .copied()
                                    .unwrap_or(0.)
                                    - sheet.offset;
                                sheet
                                    .headers
                                    .iter()
                                    .map(|header| (header.id, top as f32 + header.y))
                                    .collect()
                            };
                            div()
                                .relative()
                                .size_full()
                                .children(rows.into_iter().filter_map(|(id, y)| {
                                    build(id, window, cx).map(|child| {
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .top(px(y))
                                            .h(px(ROW_H))
                                            .overflow_hidden()
                                            .child(child)
                                    })
                                }))
                        })),
                )
                .into_any_element()
        })
    }
}

impl DopeSheet {
    fn render_at_size(
        &mut self,
        size: guiraffe_gpui::Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> guiraffe_gpui::AnyElement {
        // A host write since the last frame: bring the cache up to date (allocates only for
        // the channels that changed). A gesture keeps its preview until it commits.
        if self.drag.is_none() && self.stale(cx) {
            self.sync(cx);
        }
        let theme = GuiraffeTheme::global(cx).clone();
        let s = theme.surfaces();
        // The outer layout fixes the rail and ruler dimensions. Use the actual
        // allocation on the first frame, including inside a split or tab.
        let header_width = px(NAME_W) + self.header_extra_width;
        let (bar_right, bar_bottom) = self.bar_insets(&theme);
        let w = f64::from((f32::from(size.width - header_width) - bar_right).max(0.));
        let h = f64::from((f32::from(size.height) - RULER_H - bar_bottom).max(1.));
        if w > 0. {
            self.surface.axis.set_width(w);
            if let Some((a, b, margin)) = self.pending_fit.take() {
                self.surface.fit(a, b, margin);
            }
            if let Some(start) = self
                .pending_reveal
                .take()
                .and_then(|t| orient::reveal_start(&self.surface.axis, t))
            {
                self.surface.axis.start = start;
            }
            let playhead = self.playhead();
            if self.follow_playhead()
                && self.followed != Some(playhead)
                && self.drag.is_none()
                && !self.scrubbing
            {
                self.followed = Some(playhead);
                if let Some(start) = orient::follow_start(&self.surface.axis, playhead) {
                    self.surface.axis.start = start;
                }
            }
        }
        if let Some(row) = self
            .pending_row
            .take()
            .and_then(|channel| self.row_of(channel, cx))
        {
            self.scroll_row_into_view(row, h);
        }
        if std::mem::take(&mut self.pending_focus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let total = self.derived.tops.last().copied().unwrap_or(0.);
        self.offset = self.offset.clamp(0., (total - h).max(0.));
        let tops = &self.derived.tops;
        let start = tops
            .partition_point(|t| *t <= self.offset)
            .saturating_sub(1);
        let end = tops.partition_point(|t| *t < self.offset + h);
        let first_top = tops.get(start).copied().unwrap_or(0.);
        let rows = self
            .model
            .rows()
            .get(start..end.min(self.model.rows().len()))
            .unwrap_or(&[]);
        let owner = cx.weak_entity();
        // Retain names and control state for channels still visible after scrolling.
        // Header equality below also handles edits and changes in the row tree.
        let mut headers_changed =
            self.header_offset != self.offset || rows.len() != self.headers.len();
        self.header_offset = self.offset;
        let shift = start
            .abs_diff(self.first_header_row)
            .min(self.headers.len());
        if start > self.first_header_row {
            self.headers.rotate_left(shift);
        } else {
            self.headers.rotate_right(shift);
        }
        self.first_header_row = start;
        let doc = self.doc.get(cx);
        for (index, row) in rows.iter().enumerate() {
            let c = &self.model.channels[row.channel];
            let Some(source) = doc.channels().get(row.channel) else {
                continue;
            };
            let y = (self.derived.tops[start + index] - first_top) as f32;
            let current = self.headers.get_mut(index);
            let name = current
                .as_ref()
                .map(|old| &old.name)
                .filter(|name| name.as_str() == c.name.as_str())
                .cloned()
                .unwrap_or_else(|| c.name.clone().into());
            let header = ChannelHeader {
                id: source.id,
                channel: row.channel,
                depth: row.depth,
                name,
                color: c.color,
                group: c.group,
                collapsed: c.collapsed,
                muted: c.muted,
                locked: source.locked,
                visible: c.visible,
                value: source.kind == ChannelKind::Value,
                expanded: source.expanded,
                y,
                owner: owner.clone(),
            };
            if let Some(entry) = current {
                if *entry != header {
                    headers_changed = true;
                    *entry = header;
                }
            } else {
                self.headers.push(header);
            }
        }
        self.headers.truncate(rows.len());
        let top = (first_top - self.offset) as f32;
        let header_rows = || self.headers.iter().cloned();
        let column = match &self.header_column {
            Some(column) => {
                if headers_changed {
                    column.update(cx, |column, cx| {
                        column.rows.clear();
                        column.rows.extend(header_rows());
                        column.top = top;
                        cx.notify();
                    });
                }
                column.clone()
            }
            None => {
                let column = cx.new(|_| HeaderColumn {
                    slot: self.header_slot.clone(),
                    extra_width: self.header_extra_width,
                    rows: header_rows().collect(),
                    top,
                });
                self.header_column = Some(column.clone());
                column
            }
        };
        let mut background = self.surface.clone();
        background.insert_layer(
            0,
            Zebra {
                rows: self.model.rows().len(),
            },
        );
        if self.shade_out_of_bounds
            && let Some((lo, hi)) = self.doc.get(cx).time_bounds()
        {
            // Far enough past any view; the layer clips to the plot.
            let far = 1e12;
            background.insert_layer(
                1,
                crate::plot::BackgroundBands {
                    intervals: Rc::from([(lo - far, lo), (hi, hi + far)]),
                    ink: crate::plot::Ink::Recess,
                },
            );
        }
        let mut foreground = self.foreground.clone();
        foreground.axis = self.surface.axis;
        for (plot, _) in &mut self.playhead_layers {
            plot.axis = self.surface.axis;
        }
        let [(body_playhead, _), (ruler_playhead, _)] = &self.playhead_layers;
        let (body_playhead, ruler_playhead) = (body_playhead.clone(), ruler_playhead.clone());
        let selection_box = match &self.drag {
            Some(Edit::Box { start, end, .. }) => {
                let mut plot = PlotSurface::new(self.surface.axis);
                plot.add_layer(SelectionBox {
                    start: (self.surface.axis.x(start.0), start.1 - self.offset),
                    end: (end.0, f64::from(end.1)),
                });
                Some(plot.element(theme.clone(), false, f64::from(ROW_H), self.offset))
            }
            _ => None,
        };
        let lanes = self.lane_elements(start, end, window, cx);
        let readout = self.readout_element(cx);
        let key_owner = cx.weak_entity();
        let body = self.body.clone();
        let key_selected = theme
            .state(StateKind::Selected, Variant::Filled, None)
            .background
            .to_hsla();
        let key_muted = s.dimmed.to_hsla();
        let key_normal = theme
            .variant(Some(ColorName::Yellow), Variant::Filled)
            .background
            .to_hsla();
        // Selection is an accent outline; hover is a tint.
        let accent = crate::plot::Ink::Accent.resolve(&theme, s.body).to_hsla();
        let tint = theme.variant(None, Variant::Light).background.to_hsla();
        let lock_style = self.lock_style;
        let tab = guiraffe_core::tab_stop(self.focusable);
        // `crate::keys::KEEPS_TAB` when the host keeps Tab.
        let key_context = if self.tab_navigation {
            "TimelineDope"
        } else {
            "TimelineDope GrKeepsTab"
        };
        let focus_visible = guiraffe_core::ring_visible(&self.focus, window);
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let (time_bar, row_bar) = self.scrollbars(header_width, total, h, &theme, cx);
        let root = div()
            .id("dope-sheet")
            .test_support()
            .role(Role::Tree)
            .aria_label("Dope sheet")
            .track_focus(&self.focus.clone().tab_stop(tab))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .size_full()
            .flex()
            .flex_col()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .text_size(px(12.))
            // Bound whenever the sheet has focus, a tab stop or not (a host may focus it).
            .map(|el| {
                let view = owner.clone();
                el.key_context(key_context).on_key_down(
                    move |e: &guiraffe_gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                        let Some(sheet) = view.upgrade() else { return };
                        // Escape during a drag cancels it, and does nothing else.
                        if e.keystroke.key == "escape"
                            && sheet.update(cx, |this, cx| this.cancel_drag(cx))
                        {
                            cx.stop_propagation();
                            return;
                        }
                        let actions = sheet.update(cx, |this, cx| this.key_actions(e, cx));
                        match actions.as_slice() {
                            [] => {}
                            [one] => route(&view, one.clone(), Source::Keyboard, false, window, cx),
                            many => route_many(&view, many, Source::Keyboard, window, cx),
                        }
                    },
                )
            })
            .child(
                div()
                    .h(px(RULER_H))
                    .flex_none()
                    .flex()
                    .child(
                        div()
                            .w(header_width)
                            .flex_none()
                            .px(px(8.))
                            .child("Channels"),
                    )
                    .child(
                        div()
                            .id("dope-ruler")
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .child(self.surface.element(
                                theme.clone(),
                                true,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .child(foreground.element(
                                theme.clone(),
                                true,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .child(ruler_playhead.element(
                                theme.clone(),
                                true,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .gestures(&self.scrub),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        column.cached(
                            guiraffe_gpui::StyleRefinement::default()
                                .w(header_width)
                                .flex_none()
                                .h_full(),
                        ),
                    )
                    .child(
                        div()
                            .id("dope-body")
                            .test_support()
                            .debug_selector(|| "dope-body".into())
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .cursor(guiraffe_gpui::CursorStyle::Crosshair)
                            // The plot owns its drag feedback. Suppress GPUI's generic
                            // pressed state before bubbling would refresh the whole window.
                            .capture_any_mouse_down(|event, window, _| {
                                if event.button == MouseButton::Left {
                                    window.prevent_default();
                                }
                            })
                            .on_scroll(cx.listener(
                                |this, e: &guiraffe_gpui::ScrollEvent, _, cx| {
                                    this.on_wheel(e, true, cx)
                                },
                            ))
                            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                                // Hover only: a held button is the gesture's.
                                if !this.gestures.is_active() && e.pressed_button.is_none() {
                                    let hover = this.hover_at(e.position, cx);
                                    this.set_hover(hover, cx);
                                }
                            }))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if !*hovered {
                                    this.set_hover(None, cx);
                                }
                            }))
                            .gestures(&self.gestures)
                            .child(
                                canvas(move |b, _, _| body.set(b), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            )
                            .child(background.element(
                                theme.clone(),
                                false,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .when(self.row_painter.is_some(), |el| {
                                el.child(row_canvas(owner.clone()))
                            })
                            .child(segment_canvas(
                                owner.clone(),
                                SegmentInks {
                                    ink: key_normal,
                                    muted: key_muted,
                                    tint,
                                    accent,
                                },
                                focus_visible,
                            ))
                            .child(key_canvas(
                                key_owner,
                                key_selected,
                                key_muted,
                                key_normal,
                                tint,
                                lock_style,
                            ))
                            .child(transform_canvas(owner.clone(), accent))
                            .children(lanes)
                            .children(readout)
                            .child(foreground.element(
                                theme.clone(),
                                false,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .child(body_playhead.element(
                                theme.clone(),
                                false,
                                f64::from(ROW_H),
                                self.offset,
                            ))
                            .children(selection_box),
                    )
                    .children(row_bar),
            )
            .children(time_bar);
        guiraffe_core::focus_ring(root, focus_visible, px(0.), ring).into_any_element()
    }
}
impl DopeSheet {
    /// The space the scrollbars take: right of the body and under it, in pixels.
    fn bar_insets(&self, theme: &GuiraffeTheme) -> (f32, f32) {
        let thickness = crate::scrollbar::ScrollbarStyle::themed(theme).thickness;
        let on = |bar: &Option<crate::scrollbar::ScrollbarState>| {
            if bar.is_some() { thickness } else { 0. }
        };
        (on(&self.row_bar), on(&self.time_bar))
    }

    /// The time scrollbar row (under the body) and the row scrollbar (right of it), when on.
    fn scrollbars(
        &self,
        header_width: Pixels,
        total: f64,
        body_h: f64,
        theme: &GuiraffeTheme,
        cx: &mut Context<Self>,
    ) -> (
        Option<guiraffe_gpui::AnyElement>,
        Option<guiraffe_gpui::AnyElement>,
    ) {
        use crate::scrollbar::{RangeScrollbar, ScrollOrientation, ScrollbarStyle};
        let style = ScrollbarStyle::themed(theme);
        let owner = cx.entity_id();
        let row_bar = self.row_bar.as_ref().map(|state| {
            let view = cx.weak_entity();
            div()
                .id("dope-row-scrollbar-slot")
                .flex_none()
                .h_full()
                .on_scroll(cx.listener(|this, e: &guiraffe_gpui::ScrollEvent, _, cx| {
                    this.on_wheel(e, true, cx)
                }))
                .child(
                    RangeScrollbar::new("dope-row-scrollbar", state, ScrollOrientation::Vertical)
                        .content(0., total)
                        .view(self.offset, self.offset + body_h)
                        .style(style)
                        .notify(owner)
                        .on_change(move |(start, _), _, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |v, cx| v.scroll_rows_to(start, cx));
                            }
                        }),
                )
                .into_any_element()
        });
        let time_bar = self.time_bar.as_ref().map(|state| {
            let (lo, hi) = self.time_extent(cx);
            let axis = self.surface.axis;
            let view = cx.weak_entity();
            div()
                .flex()
                .flex_none()
                .child(div().w(header_width).flex_none().bg(style.track))
                .child(
                    div()
                        .id("dope-time-scrollbar-slot")
                        .flex_1()
                        .min_w_0()
                        .on_scroll(cx.listener(|this, e: &guiraffe_gpui::ScrollEvent, _, cx| {
                            this.on_wheel(e, false, cx)
                        }))
                        .child(
                            RangeScrollbar::new(
                                "dope-time-scrollbar",
                                state,
                                ScrollOrientation::Horizontal,
                            )
                            .content(lo, hi)
                            .view(axis.start, axis.end())
                            .zoomable(axis.min_scale * axis.width)
                            .style(style)
                            .notify(owner)
                            .on_change(move |range, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |v, cx| v.navigate(range, Source::Pointer, cx));
                                }
                            }),
                        ),
                )
                .when(self.row_bar.is_some(), |el| {
                    el.child(div().w(px(style.thickness)).flex_none().bg(style.track))
                })
                .into_any_element()
        });
        (time_bar, row_bar)
    }
}

/// The transform box over a multi-key selection: an accent outline with a bar on each
/// side to drag.
fn transform_canvas(
    owner: guiraffe_gpui::WeakEntity<DopeSheet>,
    accent: guiraffe_gpui::Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let Some(owner) = owner.upgrade() else { return };
            let Some(tb) = owner.read(cx).transform_box() else {
                return;
            };
            let rect = |x: f64, y: f64, w: f64, h: f64| {
                Bounds::new(
                    guiraffe_gpui::point(b.origin.x + px(x as f32), b.origin.y + px(y as f32)),
                    guiraffe_gpui::size(px(w.max(0.) as f32), px(h.max(0.) as f32)),
                )
            };
            let h = tb.bottom - tb.top;
            window.paint_layer(b, |window| {
                window.paint_quad(guiraffe_gpui::outline(
                    rect(tb.x0, tb.top, tb.x1 - tb.x0, h),
                    accent,
                    guiraffe_gpui::BorderStyle::Solid,
                ));
                for x in [tb.x0, tb.x1] {
                    window.paint_quad(
                        guiraffe_gpui::fill(rect(x - 2., tb.top + h / 4., 4., h / 2.), accent)
                            .corner_radii(px(2.)),
                    );
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// Value segments (a mini-curve, or a bar for Constant), toggle on-bars and the keyboard row
/// cursor, under the keys. Quads only: nothing allocates per frame.
#[derive(Clone, Copy)]
struct SegmentInks {
    ink: guiraffe_gpui::Hsla,
    muted: guiraffe_gpui::Hsla,
    /// Hovered segments.
    tint: guiraffe_gpui::Hsla,
    /// Selected segments' outline.
    accent: guiraffe_gpui::Hsla,
}

fn segment_canvas(
    owner: guiraffe_gpui::WeakEntity<DopeSheet>,
    inks: SegmentInks,
    focused: bool,
) -> impl IntoElement {
    let SegmentInks {
        ink,
        muted,
        tint,
        accent,
    } = inks;
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let Some(owner) = owner.upgrade() else { return };
            let sheet = owner.read(cx);
            let doc = sheet.shown(cx);
            let hovered = match sheet.hover {
                Some(Hover {
                    target: DopeHover::Segment(key),
                    ..
                }) => Some(key),
                _ => None,
            };
            let outline = |x: f64, y: f64, w: f64, h: f64, window: &mut Window| {
                window.paint_quad(guiraffe_gpui::quad(
                    Bounds::new(
                        guiraffe_gpui::point(b.origin.x + px(x as f32), b.origin.y + px(y as f32)),
                        guiraffe_gpui::size(px(w.max(0.) as f32), px(h.max(0.) as f32)),
                    ),
                    px(3.),
                    guiraffe_gpui::transparent_black(),
                    px(1.5),
                    accent,
                    guiraffe_gpui::BorderStyle::Solid,
                ));
            };
            let axis = sheet.surface.axis;
            let tops = &sheet.derived.tops;
            let height = f64::from(f32::from(b.size.height));
            let n = sheet.model.rows().len().min(tops.len().saturating_sub(1));
            let start = tops
                .partition_point(|t| *t <= sheet.offset)
                .saturating_sub(1)
                .min(n);
            let end = tops
                .partition_point(|t| *t < sheet.offset + height)
                .min(n)
                .max(start);
            let quad = |x: f64, y: f64, w: f64, h: f64, color, window: &mut Window| {
                window.paint_quad(guiraffe_gpui::fill(
                    Bounds::new(
                        guiraffe_gpui::point(b.origin.x + px(x as f32), b.origin.y + px(y as f32)),
                        guiraffe_gpui::size(px(w.max(0.) as f32), px(h.max(0.) as f32)),
                    ),
                    color,
                ));
            };
            window.paint_layer(b, |window| {
                for (row, row_top) in tops.iter().enumerate().take(end).skip(start) {
                    let index = sheet.model.rows()[row].channel;
                    let Some(c) = doc.channels().get(index) else {
                        continue;
                    };
                    let top = row_top - sheet.offset;
                    if focused && row == sheet.cursor_row {
                        let mut hl = ink;
                        hl.a = 0.08;
                        quad(0., top, axis.width, f64::from(ROW_H), hl, window);
                    }
                    if !c.visible || c.group || !sheet.segments {
                        continue;
                    }
                    let color = if c.muted { muted } else { ink };
                    let keys = c.curve.keys();
                    // A host evaluator draws from its cached samples, never per frame.
                    let host = match (&sheet.curve_lane(c.id).segments, c.kind) {
                        (Some(segments), ChannelKind::Value) => {
                            Some(sheet.mini_trace(c, segments.as_ref()))
                        }
                        _ => None,
                    };
                    let value = |a: &crate::Key, z: &crate::Key, t: f64| match &host {
                        Some(points) => polyline_at(points, t),
                        None => crate::curves::segment_value(a, z, t),
                    };
                    match c.kind {
                        ChannelKind::Keys => {}
                        ChannelKind::Toggle => {
                            let mut bar = color;
                            bar.a = 0.45;
                            for (i, k) in keys.iter().enumerate() {
                                if k.key.v < 0.5 {
                                    continue;
                                }
                                let x0 = axis.x(k.key.t).max(0.);
                                let x1 = keys
                                    .get(i + 1)
                                    .map_or(axis.width, |n| axis.x(n.key.t))
                                    .min(axis.width);
                                if x1 > x0 {
                                    quad(
                                        x0,
                                        top + 7.,
                                        x1 - x0,
                                        f64::from(ROW_H) - 14.,
                                        bar,
                                        window,
                                    );
                                }
                            }
                        }
                        ChannelKind::Value => {
                            let (inset, span) = (4., f64::from(ROW_H) - 8.);
                            let y_of = |v: f64| top + inset + (1. - c.curve.bounds.unit(v)) * span;
                            let first = keys
                                .partition_point(|k| axis.x(k.key.t) < 0.)
                                .saturating_sub(1);
                            for i in first..keys.len().saturating_sub(1) {
                                let (a, z) = (&keys[i].key, &keys[i + 1].key);
                                let (x0, x1) = (axis.x(a.t), axis.x(z.t));
                                if x0 > axis.width {
                                    break;
                                }
                                let at = KeyRef {
                                    channel: c.id,
                                    key: keys[i].id,
                                };
                                let (l, r) = (x0.max(0.), x1.min(axis.width));
                                if hovered == Some(at) {
                                    quad(l, top + 2., r - l, f64::from(ROW_H) - 4., tint, window);
                                }
                                if !doc.selected_segments.is_empty()
                                    && doc.selected_segments.contains(&at)
                                {
                                    outline(l, top + 2., r - l, f64::from(ROW_H) - 4., window);
                                }
                                if a.interp == crate::Interp::Constant {
                                    let mut fill = color;
                                    fill.a = 0.3;
                                    let y = y_of(a.v);
                                    // A hold: a solid line at the value over a light fill,
                                    // so a hold at the bottom of the range still shows.
                                    quad(l, y, r - l, top + inset + span - y, fill, window);
                                    quad(l, y - 1.5, r - l, 3., color, window);
                                    continue;
                                }
                                // A sampled mini-curve: one short column per 2 px, joined.
                                let mut prev = y_of(value(a, z, axis.t(l)));
                                let mut x = l;
                                while x < r {
                                    let next_x = (x + 2.).min(r);
                                    let y = y_of(value(a, z, axis.t(next_x)));
                                    let (lo, hi) = (prev.min(y), prev.max(y));
                                    quad(
                                        x,
                                        lo - 0.75,
                                        next_x - x + 0.5,
                                        hi - lo + 1.5,
                                        color,
                                        window,
                                    );
                                    prev = y;
                                    x = next_x;
                                }
                            }
                        }
                    }
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// The value at `t` on a polyline sorted by time (linear between points, held at the ends;
/// at a vertical step, the value after it).
fn polyline_at(points: &[(f64, f64)], t: f64) -> f64 {
    let i = points.partition_point(|p| p.0 <= t);
    match (i.checked_sub(1).and_then(|j| points.get(j)), points.get(i)) {
        (Some(a), Some(b)) if b.0 > a.0 => a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0),
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => 0.0,
    }
}

/// The [`DopeRowPainter`]'s pass: each visible row's key area.
fn row_canvas(owner: guiraffe_gpui::WeakEntity<DopeSheet>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            let sheet = owner.read(cx);
            let Some(painter) = sheet.row_painter.clone() else {
                return;
            };
            let channels = sheet.doc(cx).channels();
            let height = f64::from(f32::from(b.size.height)).max(1.);
            let axis = sheet.surface.axis;
            PaintContext::new(b, window, cx).paint_layer(b, |p| {
                for row in viewport_rows(
                    &sheet.model,
                    &sheet.derived.tops,
                    axis,
                    height,
                    sheet.offset,
                ) {
                    let Some(c) = channels.get(row.channel) else {
                        continue;
                    };
                    let bounds = Bounds::new(
                        guiraffe_gpui::point(b.origin.x, b.origin.y + px(row.y as f32)),
                        guiraffe_gpui::size(b.size.width, px(ROW_H)),
                    );
                    painter.paint(
                        &DopeRowPaint {
                            channel: c.id,
                            summary: row.summary,
                            bounds,
                            axis: &axis,
                        },
                        &mut p.at(bounds),
                    );
                }
            });
        },
    )
    .absolute()
    .size_full()
}

fn key_canvas(
    key_owner: guiraffe_gpui::WeakEntity<DopeSheet>,
    key_selected: guiraffe_gpui::Hsla,
    key_muted: guiraffe_gpui::Hsla,
    key_normal: guiraffe_gpui::Hsla,
    tint: guiraffe_gpui::Hsla,
    lock_style: LockStyle,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let Some(owner) = key_owner.upgrade() else {
                return;
            };
            let sheet = owner.read(cx);
            // The hovered key: a tint disc under it.
            if let Some(Hover {
                target: DopeHover::Key(_),
                row,
                t,
            }) = sheet.hover
                && let Some(top) = sheet.derived.tops.get(row)
            {
                let r = 9.;
                let (x, y) = (
                    sheet.surface.axis.x(t),
                    top - sheet.offset + f64::from(ROW_H) / 2.,
                );
                window.paint_quad(
                    guiraffe_gpui::fill(
                        Bounds::new(
                            guiraffe_gpui::point(
                                b.origin.x + px((x - r) as f32),
                                b.origin.y + px((y - r) as f32),
                            ),
                            guiraffe_gpui::size(px(2. * r as f32), px(2. * r as f32)),
                        ),
                        tint,
                    )
                    .corner_radii(px(r as f32)),
                );
            }
            let height = f64::from(f32::from(b.size.height)).max(1.);
            let rows = viewport_rows(
                &sheet.model,
                &sheet.derived.tops,
                sheet.surface.axis,
                height,
                sheet.offset,
            );
            // Sparse scenes keep their original rasterization. Count
            // only up to the crossover before traversing for paint.
            let painter = sheet.key_painter.clone();
            let channels = sheet.doc(cx).channels();
            let batch_diamonds =
                painter.is_none() && rows.clone().flat_map(KeyRow::marks).nth(32).is_some();
            let at = |x: f64, y: f64| {
                guiraffe_gpui::point(b.origin.x + px(x as f32), b.origin.y + px(y as f32))
            };
            let mut diamonds: Option<(guiraffe_gpui::Hsla, guiraffe_gpui::Path<Pixels>)> = None;
            let paint_mark = |mark: KeyMark,
                              diamonds: &mut Option<(
                guiraffe_gpui::Hsla,
                guiraffe_gpui::Path<Pixels>,
            )>,
                              window: &mut Window| {
                let KeyMark {
                    channel,
                    time,
                    x,
                    y,
                    selected,
                    shape,
                    hold,
                    muted,
                    summary,
                    locked,
                } = mark;
                let ink = if selected {
                    key_selected
                } else if muted || (locked && lock_style == LockStyle::Dimmed) {
                    key_muted
                } else {
                    key_normal
                };
                let cy = y + f64::from(ROW_H) / 2.;
                let radius = if selected || summary { 6. } else { 4. };
                if let Some(painter) = &painter
                    && let Some(c) = channels.get(channel)
                    && painter.paint(
                        &DopeKeyPaint {
                            channel: c.id,
                            time,
                            center: at(x, cy),
                            radius: px(radius as f32),
                            shape,
                            hold_end: hold.map(|h| b.origin.x + px(h as f32)),
                            ink,
                            selected,
                            muted,
                            locked,
                            summary,
                        },
                        &mut PaintContext::new(
                            Bounds::new(at(0., y), guiraffe_gpui::size(b.size.width, px(ROW_H))),
                            window,
                            cx,
                        ),
                    )
                {
                    return;
                }
                if batch_diamonds
                    && shape == KeyShape::Diamond
                    && hold.is_none()
                    && !(locked && lock_style == LockStyle::Hatched)
                {
                    if diamonds.as_ref().is_some_and(|(color, _)| *color != ink)
                        && let Some((color, mesh)) = diamonds.take()
                    {
                        window.paint_path(mesh, color);
                    }
                    let (_, mesh) =
                        diamonds.get_or_insert_with(|| (ink, guiraffe_gpui::Path::new(at(x, cy))));
                    append_diamond(
                        mesh,
                        [
                            at(x, cy - radius),
                            at(x + radius, cy),
                            at(x, cy + radius),
                            at(x - radius, cy),
                        ],
                    );
                    return;
                }
                if let Some((color, mesh)) = diamonds.take() {
                    window.paint_path(mesh, color);
                }
                if let Some(end) = hold {
                    let mut path = guiraffe_gpui::PathBuilder::stroke(px(3.));
                    path.move_to(at(x, cy));
                    path.line_to(at(end, cy));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                }
                let mut path = guiraffe_gpui::PathBuilder::fill();
                if shape == KeyShape::Diamond {
                    for (i, (dx, dy)) in [(0., -radius), (radius, 0.), (0., radius), (-radius, 0.)]
                        .iter()
                        .enumerate()
                    {
                        if i == 0 {
                            path.move_to(at(x + dx, cy + dy));
                        } else {
                            path.line_to(at(x + dx, cy + dy));
                        }
                    }
                } else {
                    let sides = if shape == KeyShape::Circle { 16 } else { 4 };
                    for i in 0..sides {
                        let angle = (i as f64 + 0.5) * std::f64::consts::TAU / sides as f64;
                        let p = at(x + radius * angle.cos(), cy + radius * angle.sin());
                        if i == 0 {
                            path.move_to(p)
                        } else {
                            path.line_to(p)
                        }
                    }
                }
                path.close();
                if locked && lock_style == LockStyle::Hatched {
                    path.move_to(at(x - radius, cy + radius));
                    path.line_to(at(x + radius, cy - radius));
                }

                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            };
            let strip = sheet.strip.clone();
            let scale = window.scale_factor();
            let left = f32::from(b.left());
            let origin = (left * scale).floor();
            let mut centers = Vec::new();
            let mut previous = None;
            let mut can_replace = true;
            for row in rows {
                if painter.is_none()
                    && row.compact
                    && row.times.len() >= 64
                    && !(row.locked && lock_style == LockStyle::Hatched)
                {
                    // Bound comparisons by the viewport, even for a lane
                    // with millions of keys at subpixel spacing.
                    let same = row.times.len() <= 4096 && previous == Some(row.times);
                    if !same {
                        previous = Some(row.times);
                        centers.clear();
                        centers
                            .extend(row.indices().map(|i| {
                                (left + row.axis.x(row.times[i]) as f32) * scale - origin
                            }));
                    }
                    if centers.len() >= 64 {
                        let ink = if row.muted || (row.locked && lock_style == LockStyle::Dimmed) {
                            key_muted
                        } else {
                            key_normal
                        };
                        let cy = f32::from(b.top()) + row.y as f32 + ROW_H / 2.;
                        if let Some((color, mesh)) = diamonds.take() {
                            window.paint_path(mesh, color);
                        }
                        if strip
                            .borrow_mut()
                            .paint(&centers, b, cy, ink, can_replace, window)
                        {
                            can_replace = false;
                            continue;
                        }
                    }
                }
                for mark in row.marks() {
                    paint_mark(mark, &mut diamonds, window);
                }
            }
            if let Some((color, mesh)) = diamonds {
                window.paint_path(mesh, color);
            }
            if let Some(old) = strip.borrow_mut().retired.take() {
                cx.drop_image(old, Some(window));
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_curves_re_sample_on_a_new_channel_and_evict_removed_ones() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let channel = |id: u64, v: f64| {
            DopeChannel::value(
                id,
                "c",
                vec![
                    DopeKey::new(1, 0.0, 0.0, crate::Interp::EaseIn),
                    DopeKey::new(2, 2.0, v, crate::Interp::Linear),
                ],
                ValueBounds::new(0.0, 10.0),
            )
        };
        let (store, sheet) = cx.update(|cx| {
            let store = dope_store(
                DopeDoc::new(vec![channel(1, 10.0), channel(2, 10.0)]),
                10,
                cx,
            );
            let sheet = DopeSheet::with_store(store.clone(), TimeFormat::Seconds, 2.0, cx);
            (store, sheet)
        });
        let trace = |cx: &mut guiraffe_gpui::App, id: u64| {
            let sheet = sheet.read(cx);
            let c = sheet
                .doc(cx)
                .channels()
                .iter()
                .find(|c| c.id == ChannelId(id))
                .cloned();
            c.map(|c| sheet.mini_trace(&c, &crate::BuiltinEase))
        };
        cx.update(|cx| {
            let first = trace(cx, 1);
            let again = trace(cx, 1);
            assert!(
                matches!((&first, &again), (Some(a), Some(b)) if Rc::ptr_eq(a, b)),
                "unchanged: the cached samples"
            );
            trace(cx, 2);
            // Channel 1 replaced by a new version with the same id: re-sampled.
            store.dispatch_now(
                crate::dope_store::SetChannels(vec![channel(1, 4.0), channel(2, 10.0)]),
                cx,
            );
            sheet.update(cx, |s, cx| s.sync(cx));
            let replaced = trace(cx, 1);
            let peak = |t: &Option<Rc<[(f64, f64)]>>| {
                t.as_ref()
                    .map(|p| p.iter().map(|q| q.1).fold(f64::MIN, f64::max))
                    .unwrap_or_default()
            };
            assert_eq!(peak(&first), 10.0);
            assert_eq!(peak(&replaced), 4.0, "the new version's samples");
            // Channel 2 removed: its entry goes.
            store.dispatch_now(crate::dope_store::SetChannels(vec![channel(1, 4.0)]), cx);
            sheet.update(cx, |s, cx| s.sync(cx));
            let cached: Vec<ChannelId> = sheet
                .read(cx)
                .mini_traces
                .borrow()
                .keys()
                .copied()
                .collect();
            assert_eq!(cached, [ChannelId(1)]);
        });
    }

    #[test]
    fn a_cached_mini_curve_reads_linearly_between_samples() {
        let points = [(0.0, 0.0), (1.0, 2.0), (1.0, 5.0), (3.0, 1.0)];
        assert_eq!(polyline_at(&points, -1.0), 0.0, "held before");
        assert_eq!(polyline_at(&points, 0.5), 1.0);
        assert_eq!(polyline_at(&points, 1.0), 5.0, "after the step");
        assert_eq!(polyline_at(&points, 2.0), 3.0);
        assert_eq!(polyline_at(&points, 9.0), 1.0, "held after");
        assert_eq!(polyline_at(&[], 1.0), 0.0);
    }

    #[test]
    fn diamond_batch_matches_generic_triangle_vertices_and_bounds() {
        use guiraffe_gpui::{Path, point};

        let origin = point(px(2.), px(7.));
        let mut batch = Path::new(origin);
        let mut reference = Path::new(origin);
        let uv = point(0., 1.);
        for x in [-4., 20., 13.] {
            let top = point(px(x), px(4.));
            let right = point(px(x + 3.), px(7.));
            let bottom = point(px(x), px(10.));
            let left = point(px(x - 3.), px(7.));
            append_diamond(&mut batch, [top, right, bottom, left]);
            reference.push_triangle((top, right, bottom), (uv, uv, uv));
            reference.push_triangle((top, bottom, left), (uv, uv, uv));
        }
        assert_eq!(batch.bounds, reference.bounds);
        assert_eq!(batch.vertices.len(), reference.vertices.len());
        for (actual, expected) in batch.vertices.iter().zip(&reference.vertices) {
            assert_eq!(actual.xy_position, expected.xy_position);
            assert_eq!(actual.st_position, expected.st_position);
            assert_eq!(actual.content_mask, expected.content_mask);
        }
    }

    #[test]
    fn viewport_visits_only_intersecting_rows_at_both_scales() {
        for count in [10_000, 100_000] {
            let model =
                DopeModel::new((0..count).map(|_| Channel::new("lane", vec![1.])).collect());
            let axis = Axis::new(0., 10., 100.);
            let row_height = f64::from(ROW_H);
            let offset = 25.5 * row_height;
            let tops = uniform_tops(count);
            let rows: Vec<_> = viewport_keys(&model, &tops, axis, 2. * row_height, offset)
                .map(|mark| mark.y)
                .collect();
            assert_eq!(
                rows,
                [-0.5 * row_height, 0.5 * row_height, 1.5 * row_height]
            );
        }
    }

    #[test]
    fn a_cluster_in_an_otherwise_sparse_lane_retains_isolated_keys() {
        let model = DopeModel::new(vec![Channel::new("lane", vec![1., 2., 3., 5., 80.])]);
        let tops = uniform_tops(1);
        let marks: Vec<_> = viewport_keys(
            &model,
            &tops,
            Axis::new(0., 100., 100.),
            f64::from(ROW_H),
            0.,
        )
        .map(|mark| mark.x)
        .collect();
        assert_eq!(marks, [1., 5., 80.]);
    }

    #[test]
    fn dense_plain_keys_emit_the_same_marks_across_input_scales() {
        for count in [10_000, 100_000, 10_000_000] {
            let times: Vec<_> = (0..count).map(|i| i as f64 * 100. / count as f64).collect();
            let marks: Vec<_> = key_indices(&times, 0, count, Some(4.))
                .map(|i| times[i])
                .collect();
            assert_eq!(
                marks,
                (0..25).map(|i| f64::from(i) * 4.).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn channels_sort_dedup_and_refuse_collisions() {
        let mut c = Channel::new("x", vec![2.0, 1.0, 2.0, f64::NAN]);
        assert_eq!(c.keys(), &[1.0, 2.0]);
        assert_eq!(c.retime(0, 2.0), None, "collision");
        assert_eq!(c.retime(0, 3.0), Some(1), "reorders");
        assert_eq!(c.keys(), &[2.0, 3.0]);
        assert_eq!(c.retime(9, 1.0), None);
    }

    #[test]
    fn frames_snap() {
        assert_eq!(snap_time(0.51, TimeFormat::Frames(10.0)), 0.5);
        assert_eq!(snap_time(0.51, TimeFormat::Seconds), 0.51);
    }

    #[test]
    fn dragging_retimes_with_frame_snap_and_follows_reorder() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let view = cx.update(|cx| {
            DopeSheet::new(
                vec![Channel::new("pos", vec![0.5, 1.0])],
                TimeFormat::Frames(10.0),
                2.0,
                cx,
            )
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let ev = events.clone();
        let _s = cx.update(|cx| {
            cx.subscribe(&view, move |_, e: &DopeEvent, _| {
                ev.borrow_mut().push(e.clone())
            })
        });
        view.update(&mut cx.clone(), |v, cx| {
            let a = *v.axis();
            assert!(v.press(0, a.x(0.5), cx));
            v.drag_to(a.x(1.42), cx); // -> 1.4, now index 1
            v.drag_to(a.x(1.61), cx); // same key keeps moving -> 1.6
            v.release(cx); // one retime action
        });
        assert_eq!(
            view.read_with(&cx, |v, _| v.channels()[0].keys().to_vec()),
            vec![1.0, 1.6]
        );
        assert_eq!(events.borrow().len(), 2);
    }
}

#[cfg(test)]
mod hierarchy_regressions {
    use super::*;
    #[test]
    fn summary_drag_selects_real_children_and_duplicate_keeps_metadata() {
        let mut model = DopeModel::new(vec![Channel::group(
            "Object",
            vec![
                Channel::with_keyframes(
                    "x",
                    vec![crate::Key::new(0.5, 1., crate::Interp::Constant)],
                ),
                Channel::new("locked", vec![0.5]),
            ],
        )]);
        model.channels[2].locked = true;
        model.select_summary(0, 0.5, false);
        assert_eq!(model.selected.len(), 2);
        assert!(model.duplicate(0.1, TimeFormat::Frames(10.)));
        assert_eq!(model.channels[1].keys(), &[0.5, 0.6]);
        assert_eq!(model.channels[2].keys(), &[0.5]);
        assert_eq!(
            model.channels[1].decor,
            Some(vec![(Some(1.), KeyShape::Square); 2])
        );
    }
    #[test]
    fn adjacent_selected_keys_move_atomically() {
        let mut model = DopeModel::new(vec![Channel::new("x", vec![0., 1., 2.])]);
        model.select_all();
        assert!(model.translate(1., TimeFormat::Seconds));
        assert_eq!(model.channels[0].keys(), &[1., 2., 3.]);
        assert!(model.channels[0].decor.is_none());
    }
}

pub(crate) mod document;
