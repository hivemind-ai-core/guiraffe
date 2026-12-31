//! DAW / animation track timeline: named tracks of clips with per-track heights, a playhead,
//! drag to move, drag clip edges to trim, drag a row's bottom edge to resize it, wheel pan
//! and scroll, ctrl+wheel zoom.
//!
//! The model ([`TracksModel`]) lives in a [`Store`]. Hosts write it with store events
//! ([`SetTracks`](crate::tracks_model::SetTracks), [`SetPlayhead`](crate::tracks_model::SetPlayhead),
//! [`SetView`](crate::tracks_model::SetView), ...), which never come back as user actions.
//! User edits are [`TracksAction`]s: pointer and keyboard input build the same erased action
//! a bus client sends and, once the view is registered ([`TracksView::register`]), dispatch it
//! through the [`ActionBus`]. A drag previews locally and commits one action on release in a
//! `dispatch_batch`, so it is one undo step. Every applied action emits a [`TracksEvent`] and
//! returns the [`TracksChange`] as its bus outcome.

use crate::live_playhead::{
    Follower, LivePlayhead, PlayheadHandle, PlayheadLayer, playhead_plot, rewatch,
};
use crate::plot::{HostView, LiveLayers};
use guiraffe_core::props::Sizable as _;
use guiraffe_core::{PaintContext, live::LiveCell};
use guiraffe_layout::{LiveContext, LiveFrame, LiveHandle, LiveLayer, Motion, Sources};
use std::{cell::Cell, rc::Rc, sync::Arc};

use guiraffe_components::gesture::{GestureExt, GestureStep, Gestures, Modifiers, Press};
use guiraffe_core::cursor::CursorExt as _;
use guiraffe_core::{
    GuiraffeTheme, ModifiersExt, StateKind, Variant, focus_ring,
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Outcome, Source,
    },
    ring_visible,
    widget_value::Value,
};
use guiraffe_geometry::extent::Extents;
use guiraffe_geometry::select::{Ordering, SelectMode, SelectModifiers, SelectOp, Selection};
use guiraffe_geometry::snap::{FixedMeter, MeterMap, Snap, SnapSource, SnapTargets, Snapped};
use guiraffe_gpui::{
    AnyElement, App, Bounds, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Render,
    Role, ScrollEvent, SharedString, Styled, TestSupportExt, WeakEntity, Window, canvas, div,
    prelude::*, px,
};
use guiraffe_state::{Selected, Store};

pub use crate::tracks_model::{
    ClipEdit, ClipRef, ClipTransfer, DEFAULT_TRACK_HEIGHT, Follow, TrackId, TrackRow, TrackUpdate,
    TracksAction, TracksChange, TracksModel, TransferTarget, ViewRange, tracks_store,
};
use crate::{
    axis::{Axis, TimeFormat, label},
    clips::{Clip, Edge, Track},
    edit::{
        EndEarlier, EndLater, MoveEarlier, MoveLater, Nudge, SelectNextItem, SelectPrevItem,
        StartEarlier, StartLater, key_step,
    },
    scrollbar::{RangeScrollbar, ScrollOrientation, ScrollbarState},
    tracks_model::{ApplyAction, SetSelection, SetSelectionMany, SetViewport},
};

/// Default row height (rows may differ; see [`TrackRow::height`]).
pub const TRACK_H: f32 = DEFAULT_TRACK_HEIGHT;
pub const HEADER_W: f32 = 140.0;
pub const RULER_H: f32 = 24.0;
/// Pixels either side of a row's bottom edge that start a resize.
pub const RESIZE_GRAB: f32 = 3.0;
/// Vertical inset of a clip inside its row.
const CLIP_INSET: f32 = 4.0;
pub use crate::edit::EDGE_GRAB;

/// A user action was applied. Host writes to the store never emit these.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TracksEvent {
    ClipChanged {
        track: TrackId,
        clip: u32,
        edit: ClipEdit,
    },
    TrackResized {
        track: TrackId,
        height: f32,
    },
    SelectionChanged {
        selected: Option<ClipRef>,
        clips: Arc<[ClipRef]>,
        source: Source,
    },
    /// Open the host menu for this clip at a point in window coordinates.
    ContextMenu {
        track: TrackId,
        clip: u32,
        position: guiraffe_gpui::Point<Pixels>,
        source: Source,
    },
    /// Clips were dragged onto other tracks or times as one edit (or copied, with Alt or
    /// Ctrl held), see [`TracksView::set_cross_track_drag`]: each clip's original and new
    /// key and span. One change, one undo step. A move along the clips' own rows (no copy)
    /// keeps every id (`to == from`) and the selection; otherwise the clips get new ids and
    /// the new clips become the selection.
    ClipsTransferred {
        clips: Arc<[ClipTransfer]>,
        copy: bool,
        source: Source,
    },
    /// Under [`OverlapPolicy::Allow`], a released edit that runs over existing clips. The
    /// view applied nothing: the host trims the clips underneath (`overlaps`, as the drag
    /// previewed them in [`TracksView::overlap_preview`]) and then applies `action`
    /// ([`TracksView::perform`] or the bus), which then fits.
    OverlapEdit {
        action: TracksAction,
        overlaps: Arc<[crate::tracks_model::Overlap]>,
        source: Source,
    },
    /// A double-click on a row where there is no clip: the host may add one there.
    EmptyDoubleClick {
        track: TrackId,
        /// The row's display position.
        row: usize,
        /// The time under the pointer, snapped like a clip edit (raw while the snap bypass,
        /// Shift by default, is held at the click).
        time: f64,
        source: Source,
    },
    Seek(f64),
    /// The user moved the visible time range (wheel pan or zoom, a time scrollbar drag or
    /// page). Host writes ([`TracksView::set_visible_range`], `SetView`) never emit it.
    ViewChanged {
        start: f64,
        end: f64,
        source: Source,
    },
}

impl From<TracksChange> for TracksEvent {
    fn from(change: TracksChange) -> Self {
        match change {
            TracksChange::ClipChanged { clip, edit, .. } => Self::ClipChanged {
                track: clip.track,
                clip: clip.clip,
                edit,
            },
            TracksChange::TrackResized { track, height } => Self::TrackResized { track, height },
            TracksChange::SelectionChanged { selection, clips } => Self::SelectionChanged {
                selected: selection,
                clips,
                source: Source::Host,
            },
            TracksChange::ClipsTransferred { clips, copy } => Self::ClipsTransferred {
                clips,
                copy,
                source: Source::Host,
            },
            TracksChange::Seek { time } => Self::Seek(time),
        }
    }
}

pub use crate::edit::{Grab, ResizeEdges};

/// What a [`ClipPainter`] paints: a snapshot of one visible clip.
pub struct ClipPaint<'a> {
    pub track: usize,
    pub row: &'a TrackRow,
    pub clip: &'a Clip,
    /// The clip's on-screen rectangle.
    pub bounds: Bounds<Pixels>,
    /// Maps time to x, so content lines up with the ruler.
    pub axis: &'a Axis,
    pub selected: bool,
}

/// Paints inside each visible clip, after its background and before the selection. It gets
/// a snapshot of the clip, and paints into its bounds ([`PaintContext::bounds`]).
pub trait ClipPainter: 'static {
    fn paint(&self, clip: &ClipPaint<'_>, p: &mut PaintContext<'_>);
}

/// What a [`LanePainter`] paints: one visible row's lane, behind its clips.
pub struct LanePaint<'a> {
    /// The row's display position.
    pub track: usize,
    pub row: &'a TrackRow,
    /// The lane's on-screen rectangle: the row across the visible body.
    pub bounds: Bounds<Pixels>,
    /// Maps time to x, so content lines up with the clips and the ruler.
    pub axis: &'a Axis,
}

/// Paints per-row background content behind the clips (over the grid): automation lanes,
/// a waveform underlay, a muted-region tint. Set with [`TracksView::set_lane_painter`]. It
/// runs once per visible row at paint. A view without one pays nothing.
pub trait LanePainter: 'static {
    fn paint(&self, lane: &LanePaint<'_>, p: &mut PaintContext<'_>);
}

/// What a [`TracksView`] gives its live layers ([`TracksView::add_live_layer`]): the axis and
/// where the visible rows are, as the clips are drawn.
pub struct TracksFrame {
    axis: Axis,
    rows: Rc<[LiveRow]>,
    bounds: Bounds<Pixels>,
}

/// One visible row of a [`TracksFrame`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackLane {
    /// The row's display position.
    pub index: usize,
    pub id: TrackId,
    /// The row across the visible body, in window coordinates.
    pub bounds: Bounds<Pixels>,
}

impl TracksFrame {
    /// Maps time to x from the body's left edge, as for the clips and the ruler.
    pub fn axis(&self) -> &Axis {
        &self.axis
    }

    /// The visible rows, top to bottom.
    pub fn lanes(&self) -> impl Iterator<Item = TrackLane> + '_ {
        self.rows.iter().map(|row| TrackLane {
            index: row.index,
            id: row.id,
            bounds: Bounds::new(
                self.bounds.origin + guiraffe_gpui::point(px(0.), px(row.top)),
                guiraffe_gpui::size(self.bounds.size.width, px(row.height)),
            ),
        })
    }

    /// The row of `track`, while visible.
    pub fn lane(&self, track: TrackId) -> Option<TrackLane> {
        self.lanes().find(|lane| lane.id == track)
    }

    /// The window x of `time`, while visible.
    pub fn x(&self, time: f64) -> Option<Pixels> {
        let x = self.axis.x(time);
        (0.0..=self.axis.width)
            .contains(&x)
            .then(|| self.bounds.origin.x + px(x as f32))
    }
}

impl LiveContext for TracksFrame {}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LiveRow {
    index: usize,
    id: TrackId,
    top: f32,
    height: f32,
}

/// The rows as the view last rendered them.
#[derive(Clone, PartialEq)]
struct TracksLive {
    axis: Axis,
    rows: Rc<[LiveRow]>,
}

impl HostView for TracksLive {
    type Frame = TracksFrame;
    fn frame(&self, bounds: Bounds<Pixels>) -> TracksFrame {
        TracksFrame {
            axis: self.axis,
            rows: self.rows.clone(),
            bounds,
        }
    }
}

/// The playheads of rows with their own clocks ([`TracksView::set_row_playheads`]).
struct RowPlayheads {
    clocks: Vec<(TrackId, LiveCell<f64>)>,
}

impl LiveLayer<TracksFrame> for RowPlayheads {
    fn watch(&self, sources: &mut Sources<'_>) {
        for (_, clock) in &self.clocks {
            sources.add(clock);
        }
    }

    fn paint(&mut self, f: &LiveFrame<'_, TracksFrame>, p: &mut PaintContext<'_>) -> Motion {
        let theme = p.theme();
        let ink = crate::Ink::Accent
            .resolve(theme, theme.surfaces().body)
            .to_hsla();
        for (track, clock) in &self.clocks {
            if let (Some(lane), Some(x)) = (f.lane(*track), f.x(clock.get())) {
                p.paint_quad(guiraffe_gpui::fill(
                    Bounds::new(
                        guiraffe_gpui::point(x, lane.bounds.origin.y),
                        guiraffe_gpui::size(px(1.), lane.bounds.size.height),
                    ),
                    ink,
                ));
            }
        }
        Motion::Settled
    }
}

/// Where a pointer event landed in one clip, for a [`ClipContentHandler`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipPointer {
    /// The clip's stable key.
    pub clip: ClipRef,
    /// The row's display position as of the last render.
    pub row: usize,
    /// The pointer relative to the clip's top-left corner. During a captured gesture it can
    /// lie outside the clip.
    pub local: guiraffe_gpui::Point<Pixels>,
    /// The clip's rectangle in window coordinates (the painted body, as [`ClipPaint::bounds`]).
    pub bounds: Bounds<Pixels>,
    /// The time under the pointer.
    pub time: f64,
    /// Maps time to x, as for the painter.
    pub axis: Axis,
}

/// What a move, trim or transfer does where it would run over other clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlapPolicy {
    /// Stop at neighbours; refuse a drop over other clips (the default).
    #[default]
    Clamp,
    /// Run over them: the drag previews where it lands and what it covers
    /// ([`TracksView::overlap_preview`]), and the release hands the edit and its overlaps to
    /// the host ([`TracksEvent::OverlapEdit`]) to trim under. Locks, the drop filter, the
    /// time floor and the track range still refuse.
    Allow,
}

/// What a press on a [`ClipZone`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneTarget {
    /// The host handles it: the gesture's steps go to [`ClipZones::step`] (positions local to
    /// the clip, as for a [`ClipContentHandler`]). The view starts no move, trim, selection
    /// or marquee.
    Host,
    /// The view's own clip move.
    Move,
    /// The view's own trim of one edge.
    Trim(crate::Edge),
}

/// A host-defined grab zone inside a clip: a repeat edge, a fade handle, a gain handle.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipZone {
    /// The host's id for the zone's kind.
    pub kind: u32,
    /// The cursor over the zone: a `CursorStyle`, a `BuiltinCursor` (such as `Loop`) or the
    /// host's `CustomCursor`, with `.into()`. Build a custom image once and clone it here.
    pub cursor: guiraffe_core::cursor::Cursor,
    pub target: ZoneTarget,
}

/// One clip as [`ClipZones::zone_at`] sees it.
pub struct ZoneQuery<'a> {
    pub clip: ClipRef,
    pub row: &'a TrackRow,
    pub data: &'a Clip,
    /// The clip's painted size (clip space runs from its top-left corner).
    pub size: guiraffe_gpui::Size<Pixels>,
    pub selected: bool,
}

/// Host grab zones inside clips, set with [`TracksView::set_clip_zones`]. Zones take
/// priority over the view's move and trim (and over a [`ClipContentHandler`]); a row's bottom
/// resize edge keeps priority. Locked clips, a read-only view and rows at overview density
/// have no zones.
pub trait ClipZones: 'static {
    /// The zone at `local` (clip space: from the clip's top-left corner), if any. Runs on
    /// every hover move and press over a clip, so keep it cheap and allocation-free: compare
    /// against rectangles derived from `clip.size` (a fade corner, a top-edge gain handle).
    fn zone_at(
        &self,
        clip: &ZoneQuery<'_>,
        local: guiraffe_gpui::Point<Pixels>,
    ) -> Option<ClipZone>;
    /// A step of a gesture that pressed a [`ZoneTarget::Host`] zone: the `Press`, then every
    /// later step (`Begin`, `Update`, `End`, `Click` or `Cancel`) wherever the pointer is.
    /// Edit through your own store actions.
    fn step(
        &self,
        _zone: &ClipZone,
        _at: &ClipPointer,
        _step: &GestureStep<()>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// A host zone's captured gesture: the zone, its clip and the clip's rectangle at the press.
#[derive(Debug, Clone, PartialEq)]
struct ZoneCapture {
    zone: ClipZone,
    clip: ClipRef,
    row: usize,
    bounds: Bounds<Pixels>,
}

/// A cross-track drop under the pointer, as the host's drop filter sees it (see
/// [`TracksView::set_drop_filter`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipDrop {
    /// The dragged clip, on its own track.
    pub clip: ClipRef,
    /// The track under the pointer.
    pub track: TrackId,
    /// Where the clip would start there.
    pub start: f64,
    /// Whether the drop copies (Alt or Ctrl held) rather than moves.
    pub copy: bool,
}

impl ClipDrop {
    fn of(target: &TransferTarget, copy: bool) -> Self {
        Self {
            clip: target.from,
            track: target.track,
            start: target.span.start,
            copy,
        }
    }
}

/// The host's verdict on a cross-track drop: `true` allows it. It runs on every pointer
/// move that changes track, so keep it cheap.
pub type DropFilter = Rc<dyn Fn(&ClipDrop, &App) -> bool>;

/// The host's style for a cross-track drag ghost (`None`: the selection style). It runs on
/// each paint during the drag, so keep it cheap.
pub type GhostStyle = Rc<dyn Fn(&ClipDrop, &App) -> Option<SelectionStyle>>;

/// First refusal on pointer input inside a clip: the interaction counterpart of
/// [`ClipPainter`], set with [`TracksView::set_clip_content_handler`]. It hears the view's
/// gesture ([`GestureStep`], positions local to the clip's top-left corner, as
/// [`ClipPointer::local`]) and hover moves.
///
/// [`ClipContentHandler::step`] is offered each press over a clip ([`GestureStep::Press`],
/// left or right button) and returns whether it consumed it. A consumed press starts no
/// move, trim, selection or marquee; the handler edits through its own store actions. After
/// a consumed left press, every later step of that gesture (`Begin`, `Update`, `End`,
/// `Click`, or `Cancel` on Escape or a lost release) goes to the handler, even outside the
/// body, whatever it returns. A consumed right press suppresses the clip's selection and
/// [`TracksEvent::ContextMenu`]. [`ClipContentHandler::hover`] is offered moves with no
/// button down while the view has no gesture of its own; a consumed hover clears the view's
/// move/trim cursor.
///
/// The view keeps priority on a row's bottom resize edge and on trimmable clip edges
/// ([`EDGE_GRAB`] pixels, capped at a third of the clip's width). Rows drawn at overview
/// density (no painted content) are not offered.
pub trait ClipContentHandler: 'static {
    /// A gesture step over (or captured by) a clip; see the trait docs.
    fn step(
        &self,
        at: &ClipPointer,
        step: &GestureStep<()>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;
    /// The pointer moved over a clip with no button down.
    fn hover(
        &self,
        _at: &ClipPointer,
        _modifiers: Modifiers,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }
}

/// What a window position is over, as of the last paint ([`TracksView::hit_test`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracksHit {
    /// The row's display position.
    pub row: usize,
    pub track: TrackId,
    /// The time under the pointer.
    pub time: f64,
    /// The clip whose painted body is under the pointer.
    pub clip: Option<u32>,
    /// What a left press there would grab, honouring locks, resize edges and editability.
    pub grab: Option<(u32, Grab)>,
}

/// A clip under the pointer, if the point (body-local `x`, row-local `row_y`) is inside the
/// painted body of one: its key and window rectangle. Pure; tested.
fn clip_under(
    row: &TrackRow,
    axis: &Axis,
    origin: guiraffe_gpui::Point<Pixels>,
    top: f32,
    x: f64,
    row_y: f32,
) -> Option<(ClipRef, Bounds<Pixels>)> {
    let at = menu_clip(row, axis, x, row_y)?;
    let clip = row.track.clip(at.clip)?;
    Some((at, clip_rect(origin, axis, clip, top, row.height)))
}

/// A gesture a [`ClipContentHandler`] consumed: the clip and its last known rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Capture {
    clip: ClipRef,
    bounds: Bounds<Pixels>,
}

/// A paint job for the clip painter, gathered so the painter can take `&mut App`.
struct PaintJob {
    row: usize,
    track: Arc<TrackRow>,
    clip: Clip,
    bounds: Bounds<Pixels>,
    selected: bool,
}

/// How the selected clip is marked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionStyle {
    pub border: Hsla,
    pub fill: Hsla,
    pub width: Pixels,
}

impl SelectionStyle {
    /// The theme's accent: an accent border with a light accent tint.
    pub fn themed(theme: &GuiraffeTheme) -> Self {
        let accent = theme.variant(None, Variant::Filled).background.to_hsla();
        Self {
            border: accent,
            fill: Hsla { a: 0.18, ..accent },
            width: px(2.),
        }
    }

    /// A palette colour in the place of the accent: a border at the theme's filled shade
    /// that clears 3:1 on the body, with a light tint of it, for a per-track or per-clip
    /// colour such as a drag ghost (see [`TracksView::set_ghost_style`]).
    pub fn colored(theme: &GuiraffeTheme, color: guiraffe_core::ColorName) -> Self {
        let border = crate::plot::Ink::Color(color)
            .resolve(theme, theme.surfaces().body)
            .to_hsla();
        Self {
            border,
            fill: Hsla { a: 0.18, ..border },
            width: px(2.),
        }
    }
}

/// One row handed to a custom header renderer.
pub struct HeaderRow {
    pub index: usize,
    pub row: Arc<TrackRow>,
    pub height: f32,
    /// Whether the selected clip is on this track.
    pub selected: bool,
}

/// Renders one header cell; the view sizes and positions it.
pub type HeaderRenderer = Rc<dyn Fn(&HeaderRow, &mut Window, &mut App) -> AnyElement>;

/// The track header column.
#[derive(Clone, Default)]
pub enum HeaderMode {
    /// Names and a lock toggle, [`HEADER_W`] wide.
    #[default]
    Default,
    /// No header column.
    Hidden,
    /// The host's own cells, `width` pixels wide, aligned to the rows.
    Custom(f32, HeaderRenderer),
}

impl HeaderMode {
    pub fn width(&self) -> f32 {
        match self {
            Self::Default => HEADER_W,
            Self::Hidden => 0.0,
            Self::Custom(w, _) => w.max(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Clip {
        clip: ClipRef,
        grab: Grab,
    },
    Resize {
        track: TrackId,
        from_y: f32,
        from_h: f32,
    },
}

/// Clip order for range selection: [`TracksModel::clip_range`] between two clips, display
/// order for select-all.
struct ClipOrder<'a>(&'a TracksModel);

impl Ordering<ClipRef> for ClipOrder<'_> {
    fn between(&self, a: ClipRef, b: ClipRef, out: &mut dyn FnMut(ClipRef)) {
        let clips = self.0.clip_range(a, b);
        if clips.is_empty() {
            out(b);
        }
        clips.into_iter().for_each(out);
    }
    fn step(&self, from: ClipRef, _delta: isize) -> Option<ClipRef> {
        Some(from)
    }
    fn all(&self, out: &mut dyn FnMut(ClipRef)) {
        for row in self.0.rows() {
            row.track
                .clips()
                .iter()
                .for_each(|c| out(ClipRef::new(row.id, c.id)));
        }
    }
}

#[derive(Clone, Copy)]
struct Marquee {
    start: (f64, f32),
    end: (f64, f32),
    additive: bool,
}

impl Marquee {
    fn moved(self) -> bool {
        (self.end.0 - self.start.0).abs() >= 2. || (self.end.1 - self.start.1).abs() >= 2.
    }

    fn hits(self, model: &TracksModel, axis: &Axis, layout: &Extents) -> Vec<ClipRef> {
        let left = self.start.0.min(self.end.0);
        let right = self.start.0.max(self.end.0);
        let top = self.start.1.min(self.end.1);
        let bottom = self.start.1.max(self.end.1);
        let mut hits = Vec::new();
        for i in layout.range_in(f64::from(top), f64::from(bottom) - f64::from(top), 0) {
            let Some(row) = model.row(i) else { continue };
            if layout.start(i) as f32 + CLIP_INSET > bottom
                || layout.start(i) as f32 + row.height - CLIP_INSET < top
            {
                continue;
            }
            let clips = row.track.clips();
            let first = clips.partition_point(|c| axis.x(c.end()).max(axis.x(c.start) + 2.) < left);
            hits.extend(
                clips[first..]
                    .iter()
                    .take_while(|c| axis.x(c.start) <= right)
                    .map(|c| ClipRef::new(row.id, c.id)),
            );
        }
        hits
    }
}

pub struct TracksView {
    /// The ruler rows above the body, top to bottom (empty: the built-in seek strip).
    rulers: Vec<Entity<crate::TimeRuler>>,
    store: Store<TracksModel>,
    model: Selected<TracksModel>,
    /// The playhead's live position, painted by the plot below.
    playhead: LivePlayhead,
    playhead_plot: crate::PlotSurface,
    playhead_layer: PlayheadHandle,
    follow: Rc<Cell<crate::tracks_model::Follow>>,
    _playhead_link: guiraffe_state::Watch,
    /// Live layers over the rows ([`TracksView::add_live_layer`]).
    live: LiveLayers<TracksLive>,
    row_playheads: Option<LiveHandle<RowPlayheads, TracksFrame>>,
    layout: Extents,
    // Cheap Arc identity for the common drag-only frame. A changed allocation
    // may still represent only a clip edit, so compare geometry before rebuilding.
    layout_model: TracksModel,
    layout_resize: Option<(usize, f32)>,
    length: f64,
    surface: crate::PlotSurface,
    lock_style: crate::LockStyle,
    global_lock_style: crate::LockStyle,
    format: TimeFormat,
    snap: Snap,
    /// The host's snap targets (clip edges, markers, the playhead), sorted.
    snap_targets: SnapTargets,
    /// How the active clip drag snapped on its last pointer move.
    drag_snap: Option<Snapped>,
    /// The bars a musical grid follows (`None`: 4/4 at one unit per quarter).
    meter: Option<Rc<dyn MeterMap>>,
    drag: Option<Drag>,
    marquee: Option<Marquee>,
    /// The action a drag will commit on release; painted as a preview meanwhile.
    preview: Option<TracksAction>,
    body: Rc<Cell<Bounds<Pixels>>>,
    /// Range to fit once the real width is known.
    pending_fit: Option<(f64, f64)>,
    resize: ResizeEdges,
    /// Clips that cannot be moved or resized, by (track, clip id).
    /// Clips that cannot be moved or resized, by stable key (they survive track moves).
    pub(crate) locked: std::collections::HashSet<ClipRef>,
    /// When false, nothing can be edited (seek still works).
    editable: bool,
    resizable: bool,
    /// Clip drags may change track (and copy with Alt or Ctrl).
    cross_track: bool,
    drop_filter: Option<DropFilter>,
    ghost_style: Option<GhostStyle>,
    /// The cross-track drop under the pointer, when it would be refused (by the host's
    /// filter or because the clip does not fit there).
    refused: Option<ClipDrop>,
    /// The clips a clip drag carries, the grabbed one first (the selection when the grabbed
    /// clip is part of a multi-selection and cross-track drags are on).
    drag_set: Option<Arc<[ClipRef]>>,
    /// Where each clip of the previewed transfer lands; reused between pointer moves.
    transfer: Vec<TransferTarget>,
    /// A press on a clip of a multi-selection keeps the selection for a group drag; a click
    /// without a drag then selects just this clip.
    deferred_select: Option<ClipRef>,
    header: HeaderMode,
    painter: Option<Rc<dyn ClipPainter>>,
    /// Reused between paints, so the painter can run without borrowing the view.
    paint_jobs: Rc<Cell<Vec<PaintJob>>>,
    lane_painter: Option<Rc<dyn LanePainter>>,
    zones: Option<Rc<dyn ClipZones>>,
    overlap: OverlapPolicy,
    /// The previewed edit's overlaps (Allow), reused between pointer moves.
    overlaps: Vec<crate::tracks_model::Overlap>,
    zone_capture: Option<ZoneCapture>,
    /// The host zone under the pointer.
    hover_zone: Option<(ClipRef, ClipZone)>,
    /// Trim zone width in pixels.
    edge_grab: f64,
    content: Option<Rc<dyn ClipContentHandler>>,
    capture: Option<Capture>,
    /// The left button's press, capture and release (press-to-drag), shared by the clip,
    /// resize and marquee drags and the content handlers.
    gestures: Gestures<()>,
    selection_style: Option<SelectionStyle>,
    /// Vertical scroll of the rows, in pixels.
    scroll_y: f32,
    row_scroll_padding: f32,
    /// Whether the snap bypass is held, as of the last pointer event.
    bypassing: bool,
    /// Click selection, resolved by the selection block: its anchor is the clip a range
    /// extends from (the last plain or toggle click). Refilled from the model per click.
    clicks: Selection<ClipRef>,
    /// Which modifiers toggle, range-select and add a marquee.
    select_modifiers: SelectModifiers,
    /// The time scrollbar under the body, when shown.
    time_bar: Option<ScrollbarState>,
    /// The row scrollbar right of the body, when shown.
    row_bar: Option<ScrollbarState>,
    /// The time range the scrollbar spans (`None`: from the minimum time to the last clip
    /// or `length`, whichever is later).
    time_extent: Option<(f64, f64)>,
    /// What the pointer is over, for the cursor.
    hover: Option<Grab>,
    hover_resize: bool,
    id: Option<ControlId>,
    focus: FocusHandle,
    /// `None`: a tab stop only inside a focus scope.
    focusable: Option<bool>,
    /// Drops from other views; see [`TracksView::set_external_drop`].
    external: drop::External,
}

impl EventEmitter<TracksEvent> for TracksView {}

impl Focusable for TracksView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Element id of the clip `clip` on track `track` (for tests and accessibility).
pub fn clip_element_id(track: usize, clip: u32) -> ElementId {
    ElementId::NamedInteger(SharedString::from(format!("clip-{track}")), u64::from(clip))
}

/// Decide what a press at time `t` (pixel `x`) on `track` grabs. Pure; tested.
/// `edge` is the trim zone's width in pixels ([`EDGE_GRAB`] by default).
pub fn hit(
    track: &Track,
    axis: &Axis,
    x: f64,
    edges: ResizeEdges,
    edge: f64,
) -> Option<(u32, Grab)> {
    let (index, grab) = hit_index(track, axis, x, edges, edge)?;
    Some((track.clips()[index].id, grab))
}

fn hit_index(
    track: &Track,
    axis: &Axis,
    x: f64,
    edges: ResizeEdges,
    edge: f64,
) -> Option<(usize, Grab)> {
    let t = axis.t(x);
    // Clips are sorted and disjoint; only those near x can match.
    let clips = track.clips();
    let first = clips.partition_point(|c| c.end() < axis.t((x - edge).max(0.)));
    let last = clips.partition_point(|c| c.start <= axis.t((x + edge).min(axis.width)));
    clips
        .get(first..last)?
        .iter()
        .enumerate()
        .find_map(|(i, c)| {
            crate::edit::grab_at(axis.x(c.start), axis.x(c.end()), x, t, c.start, edges, edge)
                .map(|g| (first + i, g))
        })
}

/// Route an input exactly as a bus client would send it: through the bus when registered
/// (a drag commit as a one-action batch), else straight to [`TracksView::perform`].
fn route(
    view: &WeakEntity<TracksView>,
    action: TracksAction,
    source: Source,
    batch: bool,
    window: &mut Window,
    cx: &mut App,
) -> Result<Option<TracksChange>, ActionError> {
    let entity = view.upgrade().ok_or(ActionError::UnknownTarget)?;
    match entity.read(cx).id {
        Some(id) => {
            let action = action.to_action();
            let outcome = if batch {
                ActionBus::dispatch_batch_in(id, std::slice::from_ref(&action), source, window, cx)
                    .into_result()
                    .map(|mut o| o.pop().unwrap_or(Outcome::EMPTY))
                    .map_err(|e| e.error)?
            } else {
                ActionBus::dispatch_in(id, &action, source, window, cx)?
            };
            // Bus clients see the change as the outcome; the model is already updated.
            drop(outcome);
            Ok(None)
        }
        None => entity.update(cx, |view, cx| view.perform_from(action, source, cx)),
    }
}

impl TracksView {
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

    /// A view over a new store holding `tracks`, with 100 steps of undo.
    pub fn new(
        tracks: Vec<(String, Track)>,
        format: TimeFormat,
        length: f64,
        cx: &mut App,
    ) -> Entity<Self> {
        let store = tracks_store(TracksModel::from_tracks(tracks), 100, cx);
        Self::with_store(store, format, length, cx)
    }

    /// A view over the host's store (see [`tracks_store`]). `length` is the range fitted
    /// until the store has a view range.
    pub fn with_store(
        store: Store<TracksModel>,
        format: TimeFormat,
        length: f64,
        cx: &mut App,
    ) -> Entity<Self> {
        let length = length.max(1.0);
        cx.new(|cx| {
            let model = store.select_by(
                cx,
                |m: &TracksModel| m.clone(),
                TracksModel::same_but_playhead,
            );
            let state = model.get(cx).clone();
            let axis = state.axis(800.0, length);
            let playhead = LivePlayhead::new(state.last_seek(), cx);
            let follow = Rc::new(Cell::new(state.follow));
            let view = cx.weak_entity();
            let layer = PlayheadLayer::new(&playhead, format).following(Follower {
                mode: follow.clone(),
                moved: Rc::new(move |time, cx| {
                    view.update(cx, |v: &mut Self, cx| v.follow_live(time, cx))
                        .ok();
                }),
            });
            let (playhead_plot, playhead_layer) = playhead_plot(axis, layer, cx);
            let link = playhead.clone();
            let playhead_link = store.watch(
                crate::tracks_model::PLAYHEAD,
                move |at, _| {
                    link.sync(*at);
                },
                cx,
            );
            let mut layout = Extents::default();
            layout.rebuild(state.rows().iter().map(|r| r.height));
            Self {
                rulers: Vec::new(),
                surface: crate::PlotSurface::timeline(axis, format),
                pending_fit: state.view.is_none().then_some((0.0, length)),
                store,
                model,
                playhead,
                playhead_plot,
                playhead_layer,
                follow,
                _playhead_link: playhead_link,
                live: LiveLayers::default(),
                row_playheads: None,
                layout,
                layout_model: state,
                layout_resize: None,
                length,
                lock_style: crate::LockStyle::Badge,
                global_lock_style: crate::LockStyle::None,
                format,
                snap: Snap::OFF,
                snap_targets: SnapTargets::new(),
                drag_snap: None,
                meter: None,
                drag: None,
                marquee: None,
                preview: None,
                body: Rc::default(),
                resize: ResizeEdges::default(),
                locked: Default::default(),
                editable: true,
                resizable: false,
                cross_track: false,
                drop_filter: None,
                ghost_style: None,
                refused: None,
                drag_set: None,
                transfer: Vec::new(),
                deferred_select: None,
                header: HeaderMode::Default,
                painter: None,
                paint_jobs: Rc::default(),
                lane_painter: None,
                zones: None,
                overlap: OverlapPolicy::Clamp,
                overlaps: Vec::new(),
                zone_capture: None,
                hover_zone: None,
                edge_grab: EDGE_GRAB,
                content: None,
                capture: None,
                gestures: {
                    let view = cx.weak_entity();
                    Gestures::themed()
                        .only(MouseButton::Left)
                        .on_step(move |step, window, cx| Self::step(&view, step, window, cx))
                },
                selection_style: None,
                scroll_y: 0.0,
                row_scroll_padding: 0.0,
                bypassing: false,
                clicks: Selection::new(),
                select_modifiers: SelectModifiers::default(),
                time_bar: None,
                row_bar: None,
                time_extent: None,
                hover: None,
                hover_resize: false,
                id: None,
                focus: cx.focus_handle(),
                focusable: None,
                external: Default::default(),
            }
        })
    }

    /// Register on the window's action bus at `path`. Pointer and keyboard input then go
    /// through the bus, so interceptors see them.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register_in(path, view, "tracks", Capabilities::SELECT, window, cx);
        view.update(cx, |v, _| v.id = Some(id));
        id
    }

    /// Replace the built-in seek strip with a stack of ruler rows on the tracks axis, top to
    /// bottom (empty: the seek strip again). Each row shows its own layers
    /// ([`crate::RulerStyle`]): for example sections, loop and time selection, then bars with
    /// the playhead. The header is as tall as the rows' styles together.
    pub fn set_time_rulers(&mut self, rows: Vec<Entity<crate::TimeRuler>>, cx: &mut Context<Self>) {
        self.rulers = rows;
        cx.notify();
    }

    pub fn control_id(&self) -> Option<ControlId> {
        self.id
    }

    pub fn store(&self) -> &Store<TracksModel> {
        &self.store
    }

    /// The model as of the last store flush.
    pub fn model<'a>(&self, cx: &'a App) -> &'a TracksModel {
        self.model.get(cx)
    }

    pub fn tracks<'a>(&self, cx: &'a App) -> &'a [Arc<TrackRow>] {
        self.model(cx).rows()
    }

    /// The selected clip as `(display position, clip id)`; see [`TracksModel::selection`]
    /// for its stable [`ClipRef`].
    pub fn selected(&self, cx: &App) -> Option<(usize, u32)> {
        self.model(cx).selected_index()
    }

    /// Where the playhead is now: its live position. [`TracksModel::playhead`] is where the
    /// last seek put it.
    pub fn playhead(&self) -> f64 {
        self.playhead.get()
    }

    /// The playhead's live position. Write it from any thread during playback
    /// (`tracks.read(cx).playhead_cell().set(seconds)`): only the playhead repaints, no row,
    /// lane or clip, and the view follows it as its follow mode says. A seek (by the user, or
    /// `SetPlayhead` in the store) also writes it.
    pub fn playhead_cell(&self) -> LiveCell<f64> {
        self.playhead.cell()
    }

    /// Read the playhead from `cell` instead, so editors and rulers share one transport
    /// position.
    pub fn set_playhead_cell(&mut self, cell: LiveCell<f64>, cx: &mut Context<Self>) {
        let old = self.playhead.replace(cell.clone());
        rewatch(&self.playhead_layer, &old, &cell, cx);
    }

    /// The live playhead moved: page or centre the view as the follow mode says.
    fn follow_live(&mut self, time: f64, cx: &mut Context<Self>) {
        let model = self.model(cx);
        if let Some(view) = model.follow_view(time) {
            let width = model.viewport;
            self.store.dispatch(SetViewport(width, Some(view)), cx);
        }
    }

    /// Adds a layer fed by live data over the rows and their clips, under the playhead: it is
    /// woken by the sources it watches and repaints alone, with the rows' own axis and places
    /// ([`TracksFrame`]). Add it once and keep the handle: each is a view.
    pub fn add_live_layer<L: LiveLayer<TracksFrame>>(
        &mut self,
        layer: L,
        cx: &mut Context<Self>,
    ) -> LiveHandle<L, TracksFrame> {
        let handle = self.live.add(layer, crate::LivePlacement::Over, cx);
        cx.notify();
        handle
    }

    /// Playheads of rows with their own clocks (a looping clip launcher, a preview): a line
    /// across each row given, at its cell's time. A write repaints the lines alone. Replaces
    /// the ones set before; an empty list removes them.
    pub fn set_row_playheads(
        &mut self,
        clocks: impl IntoIterator<Item = (TrackId, LiveCell<f64>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = self.row_playheads.take() {
            old.detach(cx);
        }
        let clocks: Vec<_> = clocks.into_iter().collect();
        if !clocks.is_empty() {
            self.row_playheads = Some(self.add_live_layer(RowPlayheads { clocks }, cx));
        }
    }

    pub fn track_height(&self, track: usize, cx: &App) -> f32 {
        self.model(cx).row(track).map_or(0.0, |r| r.height)
    }

    /// Mount in a fixed-size parent so transfer previews can repaint independently
    /// of the host. Keep host reads of transient drag state outside its render.
    pub fn cached_view(view: &Entity<Self>) -> impl IntoElement + use<> {
        view.clone()
            .cached(guiraffe_gpui::StyleRefinement::default().size_full())
    }

    /// Row tops and heights as of the last render.
    pub fn layout(&self) -> &Extents {
        &self.layout
    }

    /// Host write of the selection (no event).
    pub fn select(&mut self, sel: Option<(usize, u32)>, cx: &mut Context<Self>) {
        self.store.dispatch_now(
            SetSelection(
                sel.and_then(|(track, clip)| {
                    Some(ClipRef::new(self.model(cx).row(track)?.id, clip))
                }),
            ),
            cx,
        );
    }

    /// All selected stable clip keys, primary first.
    pub fn selected_clips<'a>(&self, cx: &'a App) -> impl Iterator<Item = ClipRef> + 'a {
        self.model(cx).selected_clips()
    }

    /// Window-free host write. Unknown keys are discarded; the first valid key is primary.
    pub fn select_many(
        &mut self,
        clips: impl IntoIterator<Item = ClipRef>,
        cx: &mut Context<Self>,
    ) {
        self.store
            .dispatch_now(SetSelectionMany(clips.into_iter().collect()), cx);
    }

    /// Apply a user action: what the bus, the pointer and the keyboard all run. Emits a
    /// [`TracksEvent`] and returns the change, or `None` for a no-op.
    pub fn perform(
        &mut self,
        action: TracksAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<TracksChange>, ActionError> {
        self.perform_from(
            action,
            ActionBus::current_source(cx).unwrap_or(Source::Host),
            cx,
        )
    }

    fn perform_from(
        &mut self,
        action: TracksAction,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Result<Option<TracksChange>, ActionError> {
        let locked = |clip: &ClipRef| {
            self.model(cx).row_by_id(clip.track).is_some() && self.locked.contains(clip)
        };
        let blocked = match &action {
            TracksAction::MoveClip { clip, .. } | TracksAction::TrimClip { clip, .. } => {
                !self.editable || locked(clip)
            }
            TracksAction::TransferClips { clips, .. } => !self.editable || clips.iter().any(locked),
            _ => false,
        };
        if blocked {
            return Err(ActionError::Disabled);
        }
        if matches!(action, TracksAction::ResizeTrack { .. }) && !self.editable {
            return Err(ActionError::Disabled);
        }
        let mut next = self.model(cx).clone();
        let stored = next.playhead();
        let Some(change) = next.apply(action.clone()) else {
            return Ok(None);
        };
        let seek = matches!(change, TracksChange::Seek { .. });
        if let TracksChange::Seek { time } = change
            && self.playhead.is_at(time, stored)
        {
            return Ok(None);
        }
        // A seek moves the live playhead through the store's watch, as `SetPlayhead` does.
        self.store.dispatch_now(ApplyAction(action), cx);
        let mut event = TracksEvent::from(change.clone());
        if let TracksEvent::SelectionChanged {
            source: event_source,
            ..
        }
        | TracksEvent::ClipsTransferred {
            source: event_source,
            ..
        } = &mut event
        {
            *event_source = source;
        }
        cx.emit(event);
        // A transfer to new ids also moves the selection onto the new clips.
        if let TracksChange::ClipsTransferred { clips, .. } = &change
            && clips.iter().any(|c| c.from != c.to)
        {
            let model = self.store.state(cx);
            let selected = model.selection;
            let clips: Arc<[ClipRef]> = model.selected_clips().collect();
            cx.emit(TracksEvent::SelectionChanged {
                selected,
                clips,
                source,
            });
        }
        if !seek {
            cx.notify();
        }
        Ok(Some(change))
    }

    /// `Some(true)` enables Tab and focus on item clicks. `None` follows the
    /// enclosing Tab scope and preserves focus on clicks. `Some(false)` opts out.
    pub fn set_focusable(&mut self, v: Option<bool>, cx: &mut Context<Self>) {
        self.focusable = v;
        cx.notify();
    }

    /// Paint inside each visible clip (see [`ClipPainter`]).
    pub fn set_clip_painter(
        &mut self,
        painter: Option<Rc<dyn ClipPainter>>,
        cx: &mut Context<Self>,
    ) {
        self.painter = painter;
        cx.notify();
    }

    /// How far (px) a press moves before a move, trim, row resize or marquee starts: a
    /// smaller wobble is a click (it selects; nothing is edited). `None` (the default) is the
    /// theme's [`drag_slop`](guiraffe_core::GuiraffeTheme::drag_slop).
    pub fn set_drag_slop(&mut self, slop: Option<f32>) {
        self.gestures.set_threshold(slop);
    }

    /// The trim zone's width at each clip edge, in pixels ([`EDGE_GRAB`] by default; capped
    /// at a third of the clip's width).
    pub fn set_edge_grab(&mut self, px: f64, cx: &mut Context<Self>) {
        let px = if px.is_finite() {
            px.max(0.)
        } else {
            EDGE_GRAB
        };
        if self.edge_grab != px {
            self.edge_grab = px;
            cx.notify();
        }
    }

    /// Whether drags may run over other clips (see [`OverlapPolicy`]).
    pub fn set_overlap_policy(&mut self, policy: OverlapPolicy, cx: &mut Context<Self>) {
        if self.overlap != policy {
            self.overlap = policy;
            self.cancel_drag();
            cx.notify();
        }
    }

    pub fn overlap_policy(&self) -> OverlapPolicy {
        self.overlap
    }

    /// The overlaps of the edit the drag previews (under [`OverlapPolicy::Allow`]): each
    /// landing span and the existing clip part it covers, for the host's overlay. Empty when
    /// nothing is covered. Releasing reports exactly these in [`TracksEvent::OverlapEdit`].
    pub fn overlap_preview(&self) -> &[crate::tracks_model::Overlap] {
        &self.overlaps
    }

    /// Host grab zones inside clips (see [`ClipZones`]). Replacing or removing them drops a
    /// gesture a zone had captured.
    pub fn set_clip_zones(&mut self, zones: Option<Rc<dyn ClipZones>>, cx: &mut Context<Self>) {
        self.zones = zones;
        self.zone_capture = None;
        self.hover_zone = None;
        cx.notify();
    }

    /// The host zone under the pointer, as of the last move.
    pub fn hovered_zone(&self) -> Option<(ClipRef, ClipZone)> {
        self.hover_zone.clone()
    }

    /// The host zone `position` (window space) is over: the zones, the zone and the pointer.
    fn zone_under(
        &self,
        position: guiraffe_gpui::Point<Pixels>,
        cx: &App,
    ) -> Option<(Rc<dyn ClipZones>, ClipZone, ClipPointer)> {
        let zones = self.zones.as_ref()?;
        if !self.editable {
            return None;
        }
        let (x, y) = self.local(position);
        if y < 0.0 {
            return None;
        }
        let content = y + self.scroll_y;
        if self.resizable
            && self
                .layout
                .edge_at(f64::from(content), f64::from(RESIZE_GRAB))
                .is_some()
        {
            return None;
        }
        let row = self.layout.index_at(f64::from(content))?;
        let model = self.model(cx);
        let r = model.row(row)?;
        let axis = &self.surface.axis;
        if overview(&r.track, axis) {
            return None;
        }
        let top = self.layout.start(row) as f32;
        let (clip, bounds) = clip_under(
            r,
            axis,
            self.body.get().origin,
            top - self.scroll_y,
            x,
            content - top,
        )?;
        if self.locked.contains(&clip) {
            return None;
        }
        let data = r.track.clip(clip.clip)?;
        let local = position - bounds.origin;
        let zone = zones.zone_at(
            &ZoneQuery {
                clip,
                row: r,
                data,
                size: bounds.size,
                selected: model.is_selected(clip),
            },
            local,
        )?;
        Some((
            zones.clone(),
            zone,
            ClipPointer {
                clip,
                row,
                local,
                bounds,
                time: axis.t(x),
                axis: *axis,
            },
        ))
    }

    /// The pointer for a zone's captured gesture.
    fn zone_pointer(
        &self,
        capture: &ZoneCapture,
        position: guiraffe_gpui::Point<Pixels>,
    ) -> ClipPointer {
        let (x, _) = self.local(position);
        ClipPointer {
            clip: capture.clip,
            row: capture.row,
            local: position - capture.bounds.origin,
            bounds: capture.bounds,
            time: self.surface.axis.t(x),
            axis: self.surface.axis,
        }
    }

    /// Paint behind each visible row's clips (see [`LanePainter`]).
    pub fn set_lane_painter(
        &mut self,
        painter: Option<Rc<dyn LanePainter>>,
        cx: &mut Context<Self>,
    ) {
        self.lane_painter = painter;
        cx.notify();
    }

    /// Give `handler` first refusal on pointer events inside clips (see
    /// [`ClipContentHandler`]). Replacing or removing it drops a gesture it had captured.
    pub fn set_clip_content_handler(
        &mut self,
        handler: Option<Rc<dyn ClipContentHandler>>,
        cx: &mut Context<Self>,
    ) {
        self.content = handler;
        self.capture = None;
        cx.notify();
    }

    /// Whether a clip content handler holds the pointer (it consumed the press).
    pub fn content_captured(&self) -> Option<ClipRef> {
        self.capture.map(|c| c.clip)
    }

    /// The rows' area in window coordinates, as of the last paint (below the ruler, right of
    /// the header column).
    pub fn body_bounds(&self) -> Bounds<Pixels> {
        self.body.get()
    }

    /// Row `row`'s rectangle in window coordinates, as of the last paint. It lies outside
    /// [`body_bounds`](Self::body_bounds) when the row is scrolled out of view.
    pub fn row_bounds(&self, row: usize) -> Option<Bounds<Pixels>> {
        if row >= self.layout.len() {
            return None;
        }
        let body = self.body.get();
        Some(Bounds::new(
            body.origin
                + guiraffe_gpui::point(px(0.), px(self.layout.start(row) as f32 - self.scroll_y)),
            guiraffe_gpui::size(body.size.width, px(self.layout.size(row))),
        ))
    }

    /// A clip's painted rectangle in window coordinates, as of the last paint (the bounds a
    /// [`ClipPainter`] gets).
    pub fn clip_bounds(&self, clip: ClipRef, cx: &App) -> Option<Bounds<Pixels>> {
        let model = self.model(cx);
        let row = model.index_of(clip.track)?;
        let c = model.row(row)?.track.clip(clip.clip)?;
        let body = self.body.get();
        Some(clip_rect(
            body.origin,
            &self.surface.axis,
            c,
            self.layout.start(row) as f32 - self.scroll_y,
            self.layout.size(row),
        ))
    }

    /// What the window position `position` is over: a row, the time, the clip body there
    /// and what a press would grab. `None` above or below the rows or outside the body.
    pub fn hit_test(&self, position: guiraffe_gpui::Point<Pixels>, cx: &App) -> Option<TracksHit> {
        if !self.body.get().contains(&position) {
            return None;
        }
        let (x, y) = self.local(position);
        let content = y + self.scroll_y;
        let row = self.layout.index_at(f64::from(content))?;
        let r = self.model(cx).row(row)?;
        Some(TracksHit {
            row,
            track: r.id,
            time: self.surface.axis.t(x),
            clip: menu_clip(
                r,
                &self.surface.axis,
                x,
                content - self.layout.start(row) as f32,
            )
            .map(|at| at.clip),
            grab: self.grab(row, x, cx),
        })
    }

    /// The handler and where `position` lands in a clip it may claim, if any.
    fn content_offer(
        &self,
        position: guiraffe_gpui::Point<Pixels>,
        cx: &App,
    ) -> Option<(Rc<dyn ClipContentHandler>, ClipPointer)> {
        let handler = self.content.clone()?;
        let (x, y) = self.local(position);
        if y < 0.0 {
            return None;
        }
        let content = y + self.scroll_y;
        if self.resizable
            && self.editable
            && self
                .layout
                .edge_at(f64::from(content), f64::from(RESIZE_GRAB))
                .is_some()
        {
            return None;
        }
        let row = self.layout.index_at(f64::from(content))?;
        let r = self.model(cx).row(row)?;
        let axis = &self.surface.axis;
        if overview(&r.track, axis) {
            return None;
        }
        let top = self.layout.start(row) as f32;
        let (clip, bounds) = clip_under(
            r,
            axis,
            self.body.get().origin,
            top - self.scroll_y,
            x,
            content - top,
        )?;
        if matches!(self.grab(row, x, cx), Some((_, Grab::Trim(_))))
            || self.zone_under(position, cx).is_some()
        {
            return None;
        }
        Some((
            handler,
            ClipPointer {
                clip,
                row,
                local: position - bounds.origin,
                bounds,
                time: axis.t(x),
                axis: *axis,
            },
        ))
    }

    /// The pointer for a captured gesture: the clip's current rectangle, or its last known
    /// one if the clip is gone.
    fn captured_pointer(
        &self,
        position: guiraffe_gpui::Point<Pixels>,
        cx: &App,
    ) -> Option<(Rc<dyn ClipContentHandler>, ClipPointer)> {
        let capture = self.capture?;
        let handler = self.content.clone()?;
        let bounds = self.clip_bounds(capture.clip, cx).unwrap_or(capture.bounds);
        let (x, _) = self.local(position);
        Some((
            handler,
            ClipPointer {
                clip: capture.clip,
                row: self
                    .model(cx)
                    .index_of(capture.clip.track)
                    .unwrap_or_default(),
                local: position - bounds.origin,
                bounds,
                time: self.surface.axis.t(x),
                axis: self.surface.axis,
            },
        ))
    }

    /// Offer a move or release to the handler: the captured gesture's, or one over a clip
    /// while the view has no gesture of its own. Returns the handler, the pointer and
    /// whether the gesture is captured.
    fn pointer_offer(
        &self,
        position: guiraffe_gpui::Point<Pixels>,
        cx: &App,
    ) -> Option<(Rc<dyn ClipContentHandler>, ClipPointer, bool)> {
        self.content.as_ref()?;
        if self.capture.is_some() {
            return self
                .captured_pointer(position, cx)
                .map(|(h, at)| (h, at, true));
        }
        if self.drag.is_some() || self.marquee.is_some() {
            return None;
        }
        self.content_offer(position, cx)
            .map(|(h, at)| (h, at, false))
    }

    /// Override the selection style (`None`: the theme's accent).
    pub fn set_selection_style(&mut self, style: Option<SelectionStyle>, cx: &mut Context<Self>) {
        self.selection_style = style;
        cx.notify();
    }

    /// The selection style in effect.
    pub fn selection_style(&self, cx: &App) -> SelectionStyle {
        self.selection_style
            .unwrap_or_else(|| SelectionStyle::themed(GuiraffeTheme::global(cx)))
    }

    /// Whether the header column is hidden.
    pub fn header_hidden(&self) -> bool {
        matches!(self.header, HeaderMode::Hidden)
    }

    pub fn set_header(&mut self, header: HeaderMode, cx: &mut Context<Self>) {
        self.header = header;
        cx.notify();
    }

    /// Let the user drag a row's bottom edge to resize it (a `ResizeTrack` action).
    pub fn set_resizable_tracks(&mut self, on: bool, cx: &mut Context<Self>) {
        self.resizable = on;
        cx.notify();
    }

    /// Let a clip drag change track: dropping it on another row moves it there, and holding
    /// Alt or Ctrl during the drag copies it (onto its own track too). Dragging a clip of a
    /// multi-selection carries the whole selection, keeping each clip's row offset and
    /// timing (the grabbed clip snaps; the rest follow it). The drop commits one
    /// [`TracksAction::TransferClips`] and emits [`TracksEvent::ClipsTransferred`], one undo
    /// step; it is all or nothing: if any clip would leave the rows, overlap a clip, be
    /// locked or be refused by [`TracksView::set_drop_filter`], nothing is committed. Off by
    /// default.
    pub fn set_cross_track_drag(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.cross_track != on {
            self.cross_track = on;
            cx.notify();
        }
    }

    /// Let the host refuse cross-track drops: `filter` sees each dragged clip's drop while
    /// the drag is over it (the clip, its target track, its start and whether it copies)
    /// and returns whether it is allowed; one refused clip refuses the whole drop. A refused target shows a not-allowed cursor, no
    /// preview, and a release there commits nothing. A drop where the clip would overlap
    /// another is refused the same way. Moves within the clip's own track are not filtered.
    /// The filter gates pointer drags only: actions sent through the bus or
    /// [`TracksView::perform`] are the host's own.
    pub fn set_drop_filter(&mut self, filter: Option<DropFilter>, cx: &mut Context<Self>) {
        self.drop_filter = filter;
        cx.notify();
    }

    /// Style the cross-track drag ghosts per clip, for example in the dragged clip's or the
    /// target track's colour with [`SelectionStyle::colored`]. `style` sees each ghost's
    /// drop; `None` from it (or no style) draws the selection style.
    pub fn set_ghost_style(&mut self, style: Option<GhostStyle>, cx: &mut Context<Self>) {
        self.ghost_style = style;
        cx.notify();
    }

    /// The ghost style of a drop: the host's, else the selection style.
    fn ghost_style_for(
        &self,
        selection: SelectionStyle,
        drop: &ClipDrop,
        cx: &App,
    ) -> SelectionStyle {
        self.ghost_style
            .as_ref()
            .and_then(|style| style(drop, cx))
            .unwrap_or(selection)
    }

    /// The cross-track drop under the pointer, when the active drag would be refused there.
    pub fn refused_drop(&self) -> Option<ClipDrop> {
        self.refused
    }

    /// Vertical scroll offset of the rows.
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    pub fn set_scroll_y(&mut self, y: f32, cx: &mut Context<Self>) {
        let y = self.clamp_scroll(y);
        if y != self.scroll_y {
            self.scroll_y = y;
            cx.notify();
        }
    }

    /// Reserve blank space in pixels below the last row, including it in the
    /// vertical scrollbar and wheel range. No rows are added to [`Self::layout`]:
    /// [`Self::hit_test`] returns `None` in the space. With no rows there is
    /// nothing to scroll. The default, negative and non-finite values mean zero.
    pub fn set_row_scroll_padding(&mut self, pixels: f32, cx: &mut Context<Self>) {
        let padding = if pixels.is_finite() {
            pixels.max(0.0)
        } else {
            0.0
        };
        if padding != self.row_scroll_padding {
            self.row_scroll_padding = padding;
            self.scroll_y = self.clamp_scroll(self.scroll_y);
            cx.notify();
        }
    }

    /// The blank space requested below the last row in pixels.
    pub fn row_scroll_padding(&self) -> f32 {
        self.row_scroll_padding
    }

    /// Show a horizontal scrollbar under the body (off by default): its thumb is the
    /// visible time range over [`Self::time_extent`]; drag it to pan, press the track to
    /// page, drag a thumb edge to zoom. Each change emits [`TracksEvent::ViewChanged`].
    pub fn set_time_scrollbar(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.time_bar.is_some() {
            self.time_bar = on.then(ScrollbarState::default);
            cx.notify();
        }
    }

    pub fn time_scrollbar(&self) -> bool {
        self.time_bar.is_some()
    }

    /// Show a vertical scrollbar right of the rows (off by default): it drives
    /// [`Self::set_scroll_y`].
    pub fn set_row_scrollbar(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.row_bar.is_some() {
            self.row_bar = on.then(ScrollbarState::default);
            cx.notify();
        }
    }

    pub fn row_scrollbar(&self) -> bool {
        self.row_bar.is_some()
    }

    /// The time range the time scrollbar spans (the song). `None` (the default): from the
    /// minimum time (or 0) to the end of the last clip or the view's `length`, whichever is
    /// later. The visible range always fits: the bar widens to include it.
    pub fn set_time_extent(&mut self, extent: Option<(f64, f64)>, cx: &mut Context<Self>) {
        let extent = extent.filter(|(a, b)| a.is_finite() && b.is_finite() && b > a);
        if extent != self.time_extent {
            self.time_extent = extent;
            cx.notify();
        }
    }

    /// The time range the time scrollbar spans; see [`Self::set_time_extent`].
    pub fn time_extent(&self, cx: &App) -> (f64, f64) {
        if let Some(extent) = self.time_extent {
            return extent;
        }
        let model = self.model(cx);
        let end = model
            .rows()
            .iter()
            .filter_map(|r| r.track.clips().last().map(Clip::end))
            .fold(self.length, f64::max);
        (model.min_time.unwrap_or(0.0).min(end), end)
    }

    /// The visible time range `(start, end)`: the store's view range over the body width
    /// (before the first layout, the range waiting to be fitted).
    pub fn visible_range(&self, cx: &App) -> (f64, f64) {
        if let Some(fit) = self.pending_fit {
            return fit;
        }
        let axis = self.model(cx).axis(self.surface.axis.width, self.length);
        (axis.start, axis.end())
    }

    /// Show `start..end` across the body. A host write: no [`TracksEvent`]. Before the first
    /// layout it replaces the initial fit. Ignored unless both are finite and `end > start`;
    /// the start is held at the minimum time.
    pub fn set_visible_range(&mut self, start: f64, end: f64, cx: &mut Context<Self>) {
        if !(start.is_finite() && end.is_finite() && end > start) {
            return;
        }
        self.write_view(start, end, cx);
    }

    fn write_view(&mut self, start: f64, end: f64, cx: &mut Context<Self>) -> bool {
        let Some(width) = crate::measure::width(&self.body) else {
            self.pending_fit = Some((start, end));
            cx.notify();
            return true;
        };
        let mut axis = self.surface.axis;
        axis.set_width(width);
        axis.fit(start, end, 0.0);
        let before = self.model(cx).view;
        let view = ViewRange {
            start: axis.start,
            scale: axis.scale,
        };
        self.store.dispatch_now(SetViewport(width, Some(view)), cx);
        self.surface.axis = self.store.state(cx).axis(width, self.length);
        let changed = self.model(cx).view != before;
        if changed {
            cx.notify();
        }
        changed
    }

    /// A user move of the visible range: write it and emit [`TracksEvent::ViewChanged`].
    fn navigate(&mut self, (start, end): (f64, f64), source: Source, cx: &mut Context<Self>) {
        if self.write_view(start, end, cx) {
            let (start, end) = self.visible_range(cx);
            cx.emit(TracksEvent::ViewChanged { start, end, source });
        }
    }

    fn body_height(&self) -> f32 {
        f32::from(self.body.get().size.height)
    }

    fn row_scroll_extent(&self) -> f64 {
        if self.layout.is_empty() {
            0.0
        } else {
            self.layout.total() + f64::from(self.row_scroll_padding)
        }
    }

    fn clamp_scroll(&self, y: f32) -> f32 {
        let max = ((self.row_scroll_extent() as f32) - self.body_height()).max(0.0);
        if y.is_finite() {
            y.clamp(0.0, max)
        } else {
            0.0
        }
    }

    /// Keyboard edit of the selected clip by `dir` steps (snap grid, else a quarter tick).
    pub fn nudge(&mut self, what: Nudge, dir: f64, cx: &mut Context<Self>) {
        if let Some(action) = self.nudge_action(what, dir, cx) {
            self.perform(action, cx).ok();
        }
    }

    fn nudge_action(&self, what: Nudge, dir: f64, cx: &App) -> Option<TracksAction> {
        let model = self.model(cx);
        let clip = model.selection?;
        let c = *model.clip(clip)?;
        let d = dir
            * key_step(
                self.snap.step_at(c.start, self.meter()),
                self.surface.axis.tick_step(80.0, self.format),
            );
        let snapped = |t: f64| self.snapped(t);
        Some(match what {
            Nudge::Move => TracksAction::MoveClip {
                clip,
                start: snapped(c.start + d),
            },
            Nudge::End => TracksAction::TrimClip {
                clip,
                edge: Edge::End,
                time: snapped(c.end() + d),
            },
            Nudge::Start => TracksAction::TrimClip {
                clip,
                edge: Edge::Start,
                time: snapped(c.start + d),
            },
        })
    }

    fn select_step_action(&self, dir: i32, cx: &App) -> Option<TracksAction> {
        let model = self.model(cx);
        let rows = model.rows();
        let current = model.selection.and_then(|s| {
            let row = model.index_of(s.track)?;
            Some((row, rows[row].track.index_of(s.clip)?))
        });
        let next = if dir < 0 {
            match current {
                Some((row, index)) if index > 0 => Some((row, index - 1)),
                _ => rows
                    .iter()
                    .enumerate()
                    .take(current.map_or(rows.len(), |(row, _)| row))
                    .rev()
                    .find_map(|(row, r)| r.track.clips().len().checked_sub(1).map(|i| (row, i)))
                    .or(current),
            }
        } else {
            match current {
                Some((row, index)) if index + 1 < rows[row].track.clips().len() => {
                    Some((row, index + 1))
                }
                _ => rows
                    .iter()
                    .enumerate()
                    .skip(current.map_or(0, |(row, _)| row + 1))
                    .find_map(|(row, r)| (!r.track.clips().is_empty()).then_some((row, 0)))
                    .or(current),
            }
        };
        (next != current).then(|| {
            TracksAction::Select(next.map(|(row, index)| ClipRef {
                track: rows[row].id,
                clip: rows[row].track.clips()[index].id,
            }))
        })
    }

    pub fn add_layer(&mut self, layer: impl crate::Layer, cx: &mut Context<Self>) {
        self.surface.add_layer(layer);
        cx.notify();
    }
    pub fn set_lock_style(
        &mut self,
        item: crate::LockStyle,
        global: crate::LockStyle,
        cx: &mut Context<Self>,
    ) {
        self.lock_style = item;
        self.global_lock_style = global;
        cx.notify();
    }
    /// The time axis as of the last render (or the initial fit).
    pub fn axis(&self) -> &Axis {
        &self.surface.axis
    }

    /// Set how clip moves, trims and nudges snap. With snapping off, musical time still
    /// snaps to ticks. `snap.bypass` turns snapping off while a clip move or trim drag runs
    /// (read live on each pointer move) and for an empty double-click (read at the click);
    /// keyboard nudges always snap.
    pub fn set_snap(&mut self, snap: Snap) {
        self.snap = snap;
        if snap.bypass.is_none() {
            self.bypassing = false;
        }
    }

    pub fn snap(&self) -> &Snap {
        &self.snap
    }

    /// The host's snap targets in seconds (clip edges, markers, the playhead), used by clip
    /// move and trim drags when [`Snap::targets`] is on. Within [`Snap::radius_px`] at the
    /// current zoom a target beats the grid; the bypass (Shift by default) turns all snapping
    /// off. A moved group snaps as one: the smallest correction that puts any moving clip's
    /// start or end on a target is applied to every clip, so offsets are kept. A clip never
    /// snaps to its own original edges. Set them when they change, not per frame: they are
    /// sorted once here and read without allocating on every pointer move.
    pub fn set_snap_targets(&mut self, mut targets: SnapTargets) {
        targets.sort();
        self.snap_targets = targets;
    }

    pub fn snap_targets(&self) -> &SnapTargets {
        &self.snap_targets
    }

    /// How the active clip move or trim snapped on its last pointer move: the target or grid
    /// time that won (`to` says which), or `None` with no clip drag. The preview and the
    /// drop use the same result, so a host indicator drawn from it matches the ghost.
    pub fn drag_snapped(&self) -> Option<Snapped> {
        self.drag_snap.filter(|_| self.drag.is_some())
    }

    /// The target-snap reach in seconds at the current zoom.
    fn snap_reach(&self) -> f64 {
        f64::from(self.snap.radius_px.max(0.0)) * self.surface.axis.scale
    }

    /// Snap a trim edge at `t`: a target within reach, else the grid (raw when bypassed).
    fn snap_edge(&mut self, t: f64) -> f64 {
        let (value, snapped) = if self.bypassing {
            (
                t,
                Snapped {
                    value: t,
                    to: SnapSource::Bypassed,
                },
            )
        } else {
            match self
                .snap_targets
                .nearest(t)
                .filter(|p| self.snap.targets && (p - t).abs() <= self.snap_reach())
            {
                Some(p) => (
                    p,
                    Snapped {
                        value: p,
                        to: SnapSource::Target,
                    },
                ),
                None => self.grid_snapped(t),
            }
        };
        self.drag_snap = Some(snapped);
        value
    }

    fn grid_snapped(&self, t: f64) -> (f64, Snapped) {
        let g = self.snapped(t);
        let to = if g != t {
            SnapSource::Grid
        } else {
            SnapSource::None
        };
        (g, Snapped { value: g, to })
    }

    /// Snap a clip move whose grabbed clip would start at `raw`: the smallest correction
    /// that puts any carried clip's start or end on a host target within reach, else the
    /// grabbed clip's start on the grid. Returns the grabbed clip's snapped start.
    fn snap_move(&mut self, grabbed: ClipRef, raw: f64, cx: &App) -> f64 {
        // Clamp at the time floor first (the group's earliest clip stops there), snap, then
        // clamp again so a snap never pulls the group back past it.
        let one = [grabbed];
        let model = self.model(cx);
        let set = self.drag_set.as_deref().unwrap_or(&one);
        let floor = model
            .clip(grabbed)
            .map_or(f64::NEG_INFINITY, |c| c.start + model.min_shift(set));
        let raw = raw.max(floor);
        let start = self.snap_move_unclamped(grabbed, raw, cx);
        start.max(floor)
    }

    fn snap_move_unclamped(&mut self, grabbed: ClipRef, raw: f64, cx: &App) -> f64 {
        if self.bypassing {
            self.drag_snap = Some(Snapped {
                value: raw,
                to: SnapSource::Bypassed,
            });
            return raw;
        }
        let model = self.model(cx);
        let mut best: Option<(f64, f64)> = None;
        if self.snap.targets
            && !self.snap_targets.is_empty()
            && let Some(origin) = model.clip(grabbed)
        {
            let (dt, reach) = (raw - origin.start, self.snap_reach());
            let one = [grabbed];
            let set = self.drag_set.as_deref().unwrap_or(&one);
            for span in set.iter().filter_map(|at| model.clip(*at)) {
                for edge in [span.start, span.end()] {
                    let moved = edge + dt;
                    let Some(p) = self.snap_targets.nearest(moved) else {
                        continue;
                    };
                    let d = p - moved;
                    // Never back onto its own original edge.
                    if (p - edge).abs() > 1e-9
                        && d.abs() <= reach
                        && best.is_none_or(|(b, _)| d.abs() < b.abs())
                    {
                        best = Some((d, p));
                    }
                }
            }
        }
        let (start, snapped) = match best {
            Some((d, p)) => (
                raw + d,
                Snapped {
                    value: p,
                    to: SnapSource::Target,
                },
            ),
            None => self.grid_snapped(raw),
        };
        self.drag_snap = Some(snapped);
        start
    }

    /// The meter map a musical grid ([`guiraffe_geometry::snap::Grid::Bar`], `Note`) follows.
    pub fn set_meter(&mut self, meter: Option<Rc<dyn MeterMap>>) {
        self.meter = meter;
    }

    fn meter(&self) -> &dyn MeterMap {
        self.meter.as_deref().unwrap_or(&FixedMeter::NONE)
    }

    /// A pointer edit's time: snapped unless the bypass is held (then the raw time).
    fn pointer_snapped(&self, t: f64) -> f64 {
        if self.bypassing { t } else { self.snapped(t) }
    }

    fn snapped(&self, t: f64) -> f64 {
        if self.snap.is_on() {
            self.snap
                .snap_unbypassed(
                    t,
                    self.meter(),
                    &SnapTargets::EMPTY,
                    1.0 / self.surface.axis.scale,
                )
                .value
        } else if matches!(self.format, TimeFormat::Musical { .. }) {
            crate::channels::snap_time(t, self.format)
        } else {
            t
        }
    }

    /// Which modifiers toggle a clip, select a range from the anchor clip, and make a
    /// marquee add ([`SelectModifiers::default`]: Cmd/Ctrl, Shift, Shift).
    pub fn set_select_modifiers(&mut self, modifiers: SelectModifiers) {
        self.select_modifiers = modifiers;
    }

    pub fn select_modifiers(&self) -> SelectModifiers {
        self.select_modifiers
    }

    /// The selection a modified click on `at` makes, through the selection block: Toggle
    /// flips it, Range selects the clips between the anchor clip and it (see
    /// [`TracksModel::clip_range`]), RangeAdd adds them. The clicked clip becomes primary.
    fn click_select(&mut self, at: ClipRef, mode: SelectMode, cx: &App) -> TracksAction {
        let model = self.model(cx);
        let current: Vec<ClipRef> = model.selected_clips().collect();
        let anchor = self
            .clicks
            .anchor()
            .filter(|a| model.clip(*a).is_some())
            .or(model.selection);
        let order = ClipOrder(model);
        self.clicks.apply(SelectOp::Set(&current), &order);
        self.clicks.set_anchor_focus(anchor, model.selection);
        self.clicks.apply(SelectOp::Click { key: at, mode }, &order);
        // The clicked clip first, so it is the primary (keyboard) clip when still selected.
        let clicked = self.clicks.contains(at).then_some(at);
        let clips: Vec<ClipRef> = clicked
            .into_iter()
            .chain(self.clicks.iter().filter(|k| *k != at))
            .collect();
        TracksAction::SelectMany(clips.into())
    }

    /// A user seek (emits [`TracksEvent::Seek`]); hosts write `SetPlayhead` instead.
    pub fn seek(&mut self, t: f64, cx: &mut Context<Self>) {
        self.perform(TracksAction::Seek(t), cx).ok();
    }

    /// Begin a drag at body-local pixel `x` on `track`, selecting the clip under it.
    /// Returns whether a clip was grabbed.
    pub fn press(&mut self, track: usize, x: f64, cx: &mut Context<Self>) -> bool {
        self.bypassing = false;
        if let Some(select) = self.press_item(track, x, None, cx) {
            if let TracksAction::Select(at) = select {
                self.clicks.set_anchor_focus(at, at);
            }
            self.perform(select, cx).ok();
        }
        self.drag.is_some()
    }

    /// Start a drag; returns the selection action to route, if the press hit a clip.
    /// `forced`: the grab a zone chose instead of the view's own.
    fn press_item(
        &mut self,
        track: usize,
        x: f64,
        forced: Option<(u32, Grab)>,
        cx: &App,
    ) -> Option<TracksAction> {
        let model = self.model(cx);
        let id = model.row(track)?.id;
        let hit = model.row(track).and_then(|row| {
            hit_index(
                &row.track,
                &self.surface.axis,
                x,
                ResizeEdges::None,
                EDGE_GRAB,
            )
            .map(|(index, _)| row.track.clips()[index].id)
        });
        self.preview = None;
        self.refused = None;
        self.transfer.clear();
        self.deferred_select = None;
        self.drag = forced
            .or_else(|| self.grab(track, x, cx))
            .map(|(clip, grab)| Drag::Clip {
                clip: ClipRef::new(id, clip),
                grab,
            });
        let multi = model.selected_clips().nth(1).is_some();
        // A move grab on a clip of a multi-selection carries the selection across tracks.
        let group = match self.drag {
            Some(Drag::Clip {
                clip,
                grab: Grab::Move { .. },
            }) if self.cross_track && multi && model.is_selected(clip) => Some(clip),
            _ => None,
        };
        self.drag_set = match (self.drag, group) {
            (_, Some(grabbed)) => Some(
                std::iter::once(grabbed)
                    .chain(model.selected_clips().filter(|at| *at != grabbed))
                    .collect(),
            ),
            (Some(Drag::Clip { clip, .. }), None) => Some(Arc::from([clip])),
            _ => None,
        };
        if group.is_some() {
            self.deferred_select = group;
            return None;
        }
        let selection = model.selection;
        hit.map(|clip| ClipRef::new(id, clip))
            .filter(|at| selection != Some(*at) || multi)
            .map(|at| TracksAction::Select(Some(at)))
    }

    /// Begin resizing `track` from content y `y`.
    pub fn press_resize(&mut self, track: usize, y: f32, cx: &App) -> bool {
        let Some(row) = self.model(cx).row(track) else {
            return false;
        };
        if !(self.resizable && self.editable) {
            return false;
        }
        self.preview = None;
        self.drag = Some(Drag::Resize {
            track: row.id,
            from_y: y,
            from_h: row.height,
        });
        true
    }

    /// What a press at (`track`, `x`) would grab, honouring locks and the resize policy.
    pub fn grab(&self, track: usize, x: f64, cx: &App) -> Option<(u32, Grab)> {
        if !self.editable {
            return None;
        }
        let row = self.model(cx).row(track)?;
        hit(
            &row.track,
            &self.surface.axis,
            x,
            self.resize,
            self.edge_grab,
        )
        .filter(|(clip, _)| !self.locked.contains(&ClipRef::new(row.id, *clip)))
    }

    /// Which clip edges resize (default: both).
    pub fn set_resize_edges(&mut self, edges: ResizeEdges, cx: &mut Context<Self>) {
        self.resize = edges;
        cx.notify();
    }

    /// Lock or unlock one clip's position and size, by its stable key. The lock stays with
    /// the clip when its track moves.
    pub fn set_locked(&mut self, clip: ClipRef, locked: bool, cx: &mut Context<Self>) {
        let changed = if locked {
            self.locked.insert(clip)
        } else {
            self.locked.remove(&clip)
        };
        if changed {
            cx.notify();
        }
    }

    pub fn is_locked(&self, clip: ClipRef) -> bool {
        self.locked.contains(&clip)
    }

    /// Allow or forbid all edits (a global lock).
    pub fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        if self.editable != editable {
            self.editable = editable;
            self.drag = None;
            self.preview = None;
            cx.notify();
        }
    }

    /// Update the hover grab (cursor); re-renders only when it changes.
    fn hover_at(&mut self, y: f32, x: f64, cx: &mut Context<Self>) {
        if self.zones.is_some() {
            let position = self.body.get().origin + guiraffe_gpui::point(px(x as f32), px(y));
            let zone = self
                .zone_under(position, cx)
                .map(|(_, zone, at)| (at.clip, zone));
            // Only a change of zone (its clip, kind or cursor) repaints; moves within one
            // zone cost nothing.
            let over_zone = zone.is_some();
            if zone != self.hover_zone {
                self.hover_zone = zone;
                cx.notify();
            }
            if over_zone {
                return;
            }
        }
        let content = y + self.scroll_y;
        let resize = self.resizable
            && self.editable
            && self
                .layout
                .edge_at(f64::from(content), f64::from(RESIZE_GRAB))
                .is_some();
        let g = if resize {
            None
        } else {
            self.layout
                .index_at(f64::from(content))
                .and_then(|row| self.grab(row, x, cx))
                .map(|(_, g)| g)
        };
        let kind = |g: Option<Grab>| g.map(|g| matches!(g, Grab::Move { .. }));
        let edge = |g: Option<Grab>| match g {
            Some(Grab::Trim(e)) => Some(e),
            _ => None,
        };
        if kind(g) != kind(self.hover) || edge(g) != edge(self.hover) || resize != self.hover_resize
        {
            self.hover = g;
            self.hover_resize = resize;
            cx.notify();
        }
    }

    /// Continue the active drag to body-local pixel `x` (and content y `y` for a resize).
    fn drag_preview(&mut self, x: f64, y: f32, cx: &App) -> bool {
        self.drag_preview_at(x, y, None, cx)
    }

    /// As [`Self::drag_preview`]; `across` is the content y and copy modifier of a pointer
    /// move, which may take a clip drag to another track.
    fn drag_preview_at(&mut self, x: f64, y: f32, across: Option<(f32, bool)>, cx: &App) -> bool {
        let Some(drag) = self.drag else { return false };
        let action = match drag {
            Drag::Clip { clip, grab } => {
                let t = self.surface.axis.t(x);
                match grab {
                    Grab::Move { grab_dt } => {
                        let start = self.snap_move(clip, t - grab_dt, cx);
                        match (across.filter(|_| self.cross_track), &self.drag_set) {
                            (Some((y, copy)), Some(set)) => {
                                let model = self.model(cx);
                                let source = model.index_of(clip.track);
                                let target = self
                                    .layout
                                    .index_at(f64::from(y))
                                    .filter(|i| *i < model.rows().len())
                                    .or(source);
                                let rows = match (source, target) {
                                    (Some(s), Some(t)) => t as isize - s as isize,
                                    _ => 0,
                                };
                                let dt = model.clip(clip).map_or(0.0, |c| start - c.start);
                                if rows != 0
                                    || copy
                                    || set.len() > 1
                                    || self.overlap == OverlapPolicy::Allow
                                {
                                    TracksAction::TransferClips {
                                        clips: Arc::clone(set),
                                        rows,
                                        dt,
                                        copy,
                                    }
                                } else {
                                    TracksAction::MoveClip { clip, start }
                                }
                            }
                            _ if self.overlap == OverlapPolicy::Allow => {
                                let dt = self.model(cx).clip(clip).map_or(0.0, |c| start - c.start);
                                TracksAction::TransferClips {
                                    clips: self
                                        .drag_set
                                        .clone()
                                        .unwrap_or_else(|| Arc::from([clip])),
                                    rows: 0,
                                    dt,
                                    copy: false,
                                }
                            }
                            _ => TracksAction::MoveClip { clip, start },
                        }
                    }
                    Grab::Trim(edge) => TracksAction::TrimClip {
                        clip,
                        edge,
                        time: self.snap_edge(t),
                    },
                }
            }
            Drag::Resize {
                track,
                from_y,
                from_h,
            } => TracksAction::ResizeTrack {
                track,
                height: crate::tracks_model::clamp_height(from_h + (y - from_y)),
            },
        };
        let (next, refused) = match &action {
            TracksAction::TransferClips {
                clips,
                rows,
                dt,
                copy,
            } => self.preview_transfer(clips, *rows, *dt, *copy, cx),
            TracksAction::TrimClip { clip, edge, time } if self.overlap == OverlapPolicy::Allow => {
                self.transfer.clear();
                let model = self.model(cx);
                let mut overlaps = std::mem::take(&mut self.overlaps);
                let fits = model
                    .plan_trim_over(*clip, *edge, *time, &mut overlaps)
                    .is_some();
                self.overlaps = overlaps;
                (fits, None)
            }
            _ => {
                self.transfer.clear();
                self.overlaps.clear();
                let mut probe = self.model(cx).clone();
                (probe.apply(action.clone()).is_some(), None)
            }
        };
        let next = next.then_some(action);
        let changed = next != self.preview || refused != self.refused;
        self.preview = next;
        self.refused = refused;
        changed
    }

    /// Plan a dragged transfer into the reused `transfer` buffer and run the host's drop
    /// filter on every clip: whether it may drop, and the grabbed clip's drop when refused.
    fn preview_transfer(
        &mut self,
        clips: &[ClipRef],
        rows: isize,
        dt: f64,
        copy: bool,
        cx: &App,
    ) -> (bool, Option<ClipDrop>) {
        let model = self.model(cx);
        let Some(&grabbed) = clips.first() else {
            return (false, None);
        };
        let grabbed_drop = model
            .index_of(grabbed.track)
            .and_then(|r| r.checked_add_signed(rows))
            .and_then(|r| model.row(r))
            .zip(model.clip(grabbed))
            .map(|(row, c)| ClipDrop {
                clip: grabbed,
                track: row.id,
                start: c.start + dt,
                copy,
            });
        let planned = match self.overlap {
            OverlapPolicy::Clamp => {
                self.overlaps.clear();
                model.plan_transfer(clips, rows, dt, copy, &mut self.transfer)
            }
            OverlapPolicy::Allow => model.plan_transfer_over(
                clips,
                rows,
                dt,
                copy,
                &mut self.transfer,
                &mut self.overlaps,
            ),
        };
        let allowed = planned
            && !self.transfer.iter().any(|t| self.locked.contains(&t.from))
            && self.drop_filter.as_ref().is_none_or(|filter| {
                self.transfer.iter().all(|t| {
                    (t.track == t.from.track && !copy) || filter(&ClipDrop::of(t, copy), cx)
                })
            });
        if !allowed {
            self.transfer.clear();
            self.overlaps.clear();
        }
        (allowed, grabbed_drop.filter(|_| !allowed))
    }

    /// Continue the active clip drag to body-local pixel `x` (the change shows as a
    /// preview until [`TracksView::release`]).
    pub fn drag_to(&mut self, x: f64, cx: &mut Context<Self>) {
        if self.drag_preview(x, 0.0, cx) {
            cx.notify();
        }
    }

    /// Continue a resize drag to content y `y`.
    pub fn drag_resize_to(&mut self, y: f32, cx: &mut Context<Self>) {
        if self.drag_preview(0.0, y, cx) {
            cx.notify();
        }
    }

    /// End the drag, taking the action to commit.
    fn take_commit(&mut self) -> Option<TracksAction> {
        self.drag = None;
        self.drag_set = None;
        self.bypassing = false;
        self.refused = None;
        self.transfer.clear();
        self.preview.take()
    }

    /// Under [`OverlapPolicy::Allow`], hand a commit that runs over clips to the host as
    /// [`TracksEvent::OverlapEdit`] (applying nothing); returns the commit otherwise.
    fn overlap_commit(
        &mut self,
        action: Option<TracksAction>,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Option<TracksAction> {
        let overlaps = std::mem::take(&mut self.overlaps);
        match action {
            Some(action) if !overlaps.is_empty() => {
                let event = TracksEvent::OverlapEdit {
                    action,
                    overlaps: Arc::from(overlaps.as_slice()),
                    source,
                };
                self.overlaps = overlaps;
                self.overlaps.clear();
                cx.emit(event);
                None
            }
            action => {
                self.overlaps = overlaps;
                self.overlaps.clear();
                action
            }
        }
    }

    /// The edit the active drag previews (what releasing commits), if any.
    pub fn drag_preview_action(&self) -> Option<&TracksAction> {
        self.preview.as_ref()
    }

    /// Drop an active drag without committing it.
    pub fn cancel_drag(&mut self) {
        self.overlaps.clear();
        self.marquee = None;
        self.drag = None;
        self.drag_set = None;
        self.preview = None;
        self.refused = None;
        self.transfer.clear();
        self.deferred_select = None;
    }

    /// End the drag and commit its change (one action).
    pub fn release(&mut self, cx: &mut Context<Self>) {
        let deferred = self.deferred_select.take();
        let commit = self.take_commit();
        let action = self
            .overlap_commit(commit, Source::Host, cx)
            .or_else(|| deferred.map(|at| TracksAction::Select(Some(at))));
        if let Some(action) = action {
            self.perform(action, cx).ok();
        }
        cx.notify();
    }

    /// Continue the active clip drag to body-local pixel `x` and content y `y` (rows
    /// scrolled in), as a pointer move does: with cross-track drags on, the clips follow the
    /// row under `y`, and `copy` copies them (Alt or Ctrl).
    pub fn drag_across(&mut self, x: f64, y: f32, copy: bool, cx: &mut Context<Self>) {
        if self.drag_preview_at(x, y, Some((y, copy)), cx) {
            cx.notify();
        }
    }

    fn local(&self, p: guiraffe_gpui::Point<Pixels>) -> (f64, f32) {
        let b = self.body.get();
        (
            f64::from(f32::from(p.x - b.origin.x)),
            f32::from(p.y - b.origin.y),
        )
    }

    /// A wheel over the body (`rows`: a plain vertical wheel scrolls overflowing rows) or
    /// over the time scrollbar (it always moves time).
    fn on_wheel(&mut self, e: &ScrollEvent, rows: bool, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(16.0));
        let (dx, dy) = (f64::from(f32::from(d.x)), f64::from(f32::from(d.y)));
        let zoom = e.modifiers.control || e.modifiers.platform;
        let overflow = rows && (self.row_scroll_extent() as f32) > self.body_height();
        // A vertical wheel scrolls the rows when they overflow (shift: pan time instead).
        if !zoom && dx == 0.0 && overflow && !e.modifiers.shift {
            let y = self.clamp_scroll(self.scroll_y - dy as f32);
            if y != self.scroll_y {
                self.scroll_y = y;
                cx.notify();
            }
            return;
        }
        let (x, _) = self.local(e.position);
        let mut surface = self.surface.clone();
        if surface.navigate(x, dx, dy, zoom) {
            let view = ViewRange {
                start: surface.axis.start,
                scale: surface.axis.scale,
            };
            self.store
                .dispatch_now(SetViewport(surface.axis.width, Some(view)), cx);
            // The model clamps the view to its minimum time: the axis follows it now, so it
            // is never out of range between this event and the next frame.
            self.surface.axis = self.store.state(cx).axis(surface.axis.width, self.length);
            cx.notify();
            let axis = self.surface.axis;
            cx.emit(TracksEvent::ViewChanged {
                start: axis.start,
                end: axis.end(),
                source: Source::Pointer,
            });
        }
    }

    /// Fit `start..end` once the width is known (keeps the current scroll).
    pub fn fit(&mut self, start: f64, end: f64, cx: &mut Context<Self>) {
        self.pending_fit = Some((start, end));
        cx.notify();
    }

    /// The rectangle a transfer ghost paints in its target row (body origin `origin`,
    /// scrolled by `scroll`).
    fn transfer_ghost(
        &self,
        target: &TransferTarget,
        origin: guiraffe_gpui::Point<Pixels>,
        scroll: f32,
    ) -> Bounds<Pixels> {
        clip_rect(
            origin,
            &self.surface.axis,
            &target.span,
            self.layout.start(target.row) as f32 - scroll,
            self.layout.size(target.row),
        )
    }

    /// The transfer the active drag would drop (every clip's landing place, sorted by
    /// target row then start), or `None` when no transfer is pending or it is refused.
    pub fn transfer_preview(&self) -> Option<TransferPreview<'_>> {
        match &self.preview {
            Some(TracksAction::TransferClips { copy, .. }) => Some(TransferPreview {
                targets: &self.transfer,
                copy: *copy,
            }),
            _ => None,
        }
    }

    /// The clip edge trim the user is dragging now, as it would leave the clip (clamped by
    /// its neighbours and the minimum length), or `None` when no trim is pending. Read it from
    /// an observer of the view to show the pending length elsewhere; the view notifies on
    /// every drag step.
    pub fn trim_preview(&self, cx: &App) -> Option<TrimPreview> {
        let Some(TracksAction::TrimClip { clip, edge, time }) = self.preview else {
            return None;
        };
        let pending = self
            .model(cx)
            .row_by_id(clip.track)?
            .track
            .trimmed(clip.clip, edge, time)?;
        Some(TrimPreview {
            clip,
            edge,
            start: pending.start,
            len: pending.len,
        })
    }

    /// The body's cursor: the row resize, a refused drop, or the grab under the pointer.
    fn cursor(&self) -> guiraffe_core::cursor::Cursor {
        use guiraffe_core::cursor::Cursor;
        match self.drag {
            Some(Drag::Resize { .. }) => guiraffe_gpui::CursorStyle::ResizeUpDown.into(),
            _ if self.hover_resize => guiraffe_gpui::CursorStyle::ResizeUpDown.into(),
            Some(Drag::Clip { .. }) if self.refused.is_some() => {
                guiraffe_gpui::CursorStyle::OperationNotAllowed.into()
            }
            Some(Drag::Clip { grab, .. }) => crate::edit::cursor_for(Some(grab)).into(),
            None if self.zone_capture.is_some() => self
                .zone_capture
                .as_ref()
                .map_or(Cursor::default(), |c| c.zone.cursor.clone()),
            None => match &self.hover_zone {
                Some((_, zone)) => zone.cursor.clone(),
                None => crate::edit::cursor_for(self.hover).into(),
            },
        }
    }

    /// The clip as the active preview would leave it.
    fn shown(&self, row: usize, clip: &Clip, model: &TracksModel) -> Clip {
        let Some(track) = model.row(row).map(|r| r.id) else {
            return *clip;
        };
        let preview = match self.preview {
            Some(TracksAction::MoveClip { clip: at, start })
                if at.track == track && at.clip == clip.id =>
            {
                model.row(row).and_then(|r| r.track.moved(clip.id, start))
            }
            Some(TracksAction::TrimClip {
                clip: at,
                edge,
                time,
            }) if at.track == track && at.clip == clip.id => {
                model.row(row).and_then(|r| match self.overlap {
                    OverlapPolicy::Clamp => r.track.trimmed(clip.id, edge, time),
                    OverlapPolicy::Allow => r.track.trimmed_over(clip.id, edge, time),
                })
            }
            _ => None,
        };
        preview.unwrap_or(*clip)
    }
}

impl Observe for TracksView {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let model = self.model(cx);
        ControlSnapshot {
            value: Some(Value::Num(self.playhead.get())),
            // The existing row/clip pair is repeated for every selected key.
            selected: model.selection.map(|_| {
                model
                    .selected_clips()
                    .flat_map(|at| {
                        model
                            .index_of(at.track)
                            .map(|i| [i, at.clip as usize])
                            .into_iter()
                            .flatten()
                    })
                    .collect()
            }),
            disabled: Some(!self.editable),
            ..Default::default()
        }
    }
}

/// The bus outcome of a [`TracksAction`]: the [`TracksChange`], or empty for a no-op.
pub struct TracksOutcome(pub Option<TracksChange>);

impl From<TracksOutcome> for Outcome {
    fn from(o: TracksOutcome) -> Self {
        o.0.map_or(Outcome::EMPTY, |c| Outcome(c.into()))
    }
}

impl Drive for TracksView {
    type Action = TracksAction;
    type Output = TracksOutcome;
    fn decode(action: &Action) -> Result<TracksAction, ActionError> {
        TracksAction::decode(action)
    }
    fn apply(
        &mut self,
        action: TracksAction,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<TracksOutcome, ActionError> {
        self.perform(action, cx).map(TracksOutcome)
    }
}

// At overview zoom, each column represents the first clip intersecting it.
fn overview_columns(track: &Track, axis: Axis) -> impl Iterator<Item = (usize, u32)> + '_ {
    let width = axis.width.ceil().clamp(0., 16_384.) as usize;
    let step = axis.width / width.max(1) as f64;
    let mut remaining = track.clips();
    let nearby = remaining.len() <= width * 2;
    (0..width).filter_map(move |column| {
        let start = axis.t(column as f64 * step);
        let end = axis.t((column + 1) as f64 * step);
        let expired = |clip: &crate::Clip| clip.end() <= start;
        let skip = if nearby {
            // Around one clip per column, check the next few intervals before
            // searching the tail. A discontinuous pan can still jump by index.
            let prefix = remaining.len().min(3);
            let near = remaining[..prefix]
                .iter()
                .take_while(|clip| expired(clip))
                .count();
            if near == prefix {
                near + remaining[near..].partition_point(expired)
            } else {
                near
            }
        } else {
            remaining.partition_point(expired)
        };
        remaining = &remaining[skip..];
        remaining
            .first()
            .filter(|clip| clip.start < end)
            .map(|clip| (column, clip.id))
    })
}

// Plain clips have no per-element input handlers. For populated rows the
// canvas paints the same bordered, rounded rectangles; the body owns picking.
fn canvas_clips(track: &Track, axis: &Axis) -> bool {
    crate::visible(track.clips(), axis, |c| c.start, |c| c.end()).len() >= 16
}

fn overview(track: &Track, axis: &Axis) -> bool {
    crate::visible(track.clips(), axis, |c| c.start, |c| c.end()).len() > (axis.width / 4.) as usize
}

/// A single selected clip has a direct lookup; for multiple clips walk the visible span
/// once rather than searching the entire row for every selected key.
fn selection_candidates<'a>(model: &TracksModel, row: &'a TrackRow, axis: &Axis) -> &'a [Clip] {
    let mut selected = model.selected_on(row.id);
    match (selected.next(), selected.next()) {
        (None, _) => &[],
        (Some(at), None) => row
            .track
            .clip(at.clip)
            .filter(|c| c.end() >= axis.start && c.start <= axis.t(axis.width))
            .map_or(&[], std::slice::from_ref),
        _ => crate::visible(row.track.clips(), axis, |c| c.start, |c| c.end()),
    }
}

/// A clip's rectangle inside a row whose top is `top` (body-local) and height `height`.
fn clip_rect(
    origin: guiraffe_gpui::Point<Pixels>,
    axis: &Axis,
    clip: &Clip,
    top: f32,
    height: f32,
) -> Bounds<Pixels> {
    let left = axis.x(clip.start) as f32;
    let right = axis.x(clip.end()) as f32;
    Bounds::new(
        origin + guiraffe_gpui::point(px(left), px(top + CLIP_INSET)),
        guiraffe_gpui::size(
            px((right - left).max(2.)),
            px((height - 2. * CLIP_INSET).max(1.)),
        ),
    )
}

/// The [`LanePainter`]'s pass: each visible row's lane, behind the clips. Nothing runs
/// without a painter.
fn paint_lanes(
    view: &TracksView,
    rows: std::ops::Range<usize>,
    axis: Axis,
    scroll: f32,
    p: &mut PaintContext<'_>,
) {
    let Some(painter) = &view.lane_painter else {
        return;
    };
    let model = view.model(p.app());
    let b = p.bounds();
    p.paint_layer(b, |p| {
        for index in rows {
            let Some(row) = model.rows().get(index) else {
                continue;
            };
            let top = view.layout.start(index) as f32 - scroll;
            let bounds = Bounds::new(
                b.origin + guiraffe_gpui::point(px(0.), px(top)),
                guiraffe_gpui::size(b.size.width, px(view.layout.size(index))),
            );
            painter.paint(
                &LanePaint {
                    track: index,
                    row,
                    bounds,
                    axis: &axis,
                },
                &mut p.at(bounds),
            );
        }
    });
}

/// Pick only the painted clip body, excluding the vertical gutters between clips.
fn menu_clip(row: &TrackRow, axis: &Axis, x: f64, row_y: f32) -> Option<ClipRef> {
    if row_y < CLIP_INSET || row_y >= row.height - CLIP_INSET {
        return None;
    }
    let (clip, _) = hit(&row.track, axis, x, ResizeEdges::None, EDGE_GRAB)?;
    Some(ClipRef::new(row.id, clip))
}

impl TracksView {
    fn pointer_menu(
        view: &WeakEntity<Self>,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(entity) = view.upgrade() else { return };
        let offer = entity.read(cx).content_offer(e.position, cx);
        if let Some((handler, at)) = offer {
            let press = GestureStep::Press(Press {
                item: None,
                button: e.button,
                position: e.position,
                modifiers: e.modifiers.to_modifiers(),
                click_count: e.click_count,
            });
            if handler.step(&at, &clip_step(&press, &at), window, cx) {
                window.prevent_default();
                return;
            }
        }
        let this = entity.read(cx);
        let (x, y) = this.local(e.position);
        let Some(index) = this.layout.index_at(f64::from(y + this.scroll_y)) else {
            return;
        };
        let Some(row) = this.model(cx).row(index) else {
            return;
        };
        let row_y = y + this.scroll_y - this.layout.start(index) as f32;
        let Some(at) = menu_clip(row, &this.surface.axis, x, row_y) else {
            return;
        };
        window.prevent_default();
        if this.focusable == Some(true) {
            this.focus.clone().focus(window, cx);
        }
        if !entity.read(cx).model(cx).is_selected(at)
            && route(
                view,
                TracksAction::Select(Some(at)),
                Source::Pointer,
                false,
                window,
                cx,
            )
            .is_err()
        {
            return;
        }
        entity.update(cx, |this, cx| {
            if this.store.state(cx).is_selected(at) {
                cx.emit(TracksEvent::ContextMenu {
                    track: at.track,
                    clip: at.clip,
                    position: e.position,
                    source: Source::Pointer,
                });
            }
        });
    }

    fn keyboard_menu(&self, cx: &mut Context<Self>) {
        let model = self.model(cx);
        let Some(at) = model.selection else { return };
        let Some(index) = model.index_of(at.track) else {
            return;
        };
        let Some(row) = model.row(index) else { return };
        let Some(clip) = row.track.clip(at.clip) else {
            return;
        };
        let body = self.body.get();
        let center = clip_rect(
            body.origin,
            &self.surface.axis,
            clip,
            self.layout.start(index) as f32 - self.scroll_y,
            row.height,
        )
        .center();
        let position = guiraffe_gpui::point(
            center.x.clamp(body.left(), body.right()),
            center.y.clamp(body.top(), body.bottom()),
        );
        cx.emit(TracksEvent::ContextMenu {
            track: at.track,
            clip: at.clip,
            position,
            source: Source::Keyboard,
        });
    }

    /// One step of the left-button gesture (positions local to the body).
    fn step(view: &WeakEntity<Self>, step: GestureStep<()>, window: &mut Window, cx: &mut App) {
        let Some(entity) = view.upgrade() else { return };
        let origin = entity.read(cx).gestures.bounds().origin;
        // A host zone's gesture: every later step goes to the zones.
        let captured = {
            let this = entity.read(cx);
            this.zone_capture
                .clone()
                .zip(this.zones.clone())
                .map(|(capture, zones)| {
                    let at = step
                        .position()
                        .map(|p| this.zone_pointer(&capture, origin + p));
                    (capture, zones, at)
                })
        };
        if let Some((capture, zones, at)) = captured
            && !matches!(step, GestureStep::Press(_))
        {
            if matches!(
                step,
                GestureStep::End(_) | GestureStep::Click(_) | GestureStep::Cancel(_)
            ) {
                entity.update(cx, |this, _| this.zone_capture = None);
            }
            if let Some(at) = at {
                zones.step(&capture.zone, &at, &clip_step(&step, &at), window, cx);
            }
            return;
        }
        match &step {
            GestureStep::Press(p) => Self::pointer_press(
                view,
                &step,
                origin + p.position,
                p.modifiers,
                p.click_count,
                window,
                cx,
            ),
            GestureStep::Begin(d) | GestureStep::Update(d) => Self::pointer_move(
                view,
                origin + d.position,
                d.modifiers,
                Some(&step),
                window,
                cx,
            ),
            GestureStep::End(d) => {
                Self::pointer_release(view, &step, origin + d.position, window, cx)
            }
            GestureStep::Click(c) => {
                Self::pointer_release(view, &step, origin + c.position, window, cx)
            }
            // Escape, or the release happened outside the window: drop everything.
            GestureStep::Cancel(d) => {
                let captured = entity.read(cx).captured_pointer(origin + d.position, cx);
                if let Some((handler, at)) = captured {
                    handler.step(&at, &clip_step(&step, &at), window, cx);
                }
                entity.update(cx, |this, cx| {
                    this.capture = None;
                    this.cancel_drag();
                    this.bypassing = false;
                    cx.notify();
                })
            }
            GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    /// A left press at `position` (window space).
    fn pointer_press(
        view: &WeakEntity<Self>,
        step: &GestureStep<()>,
        position: guiraffe_gpui::Point<Pixels>,
        modifiers: Modifiers,
        click_count: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Claim focus only for a clicked item in an explicitly opted-in editor.
        window.prevent_default();
        let Some(entity) = view.upgrade() else { return };
        let offer = entity.read(cx).content_offer(position, cx);
        if let Some((handler, at)) = offer
            && handler.step(&at, &clip_step(step, &at), window, cx)
        {
            entity.update(cx, |this, cx| {
                this.cancel_drag();
                // A handler set during its own press call wins over this capture.
                if this.content.is_some() {
                    this.capture = Some(Capture {
                        clip: at.clip,
                        bounds: at.bounds,
                    });
                }
                if this.hover.take().is_some() {
                    cx.notify();
                }
            });
            return;
        }
        let zone = entity.read(cx).zone_under(position, cx);
        if let Some((zones, zone, at)) = &zone
            && zone.target == ZoneTarget::Host
        {
            entity.update(cx, |this, cx| {
                this.cancel_drag();
                this.zone_capture = Some(ZoneCapture {
                    zone: zone.clone(),
                    clip: at.clip,
                    row: at.row,
                    bounds: at.bounds,
                });
                cx.notify();
            });
            zones.step(zone, at, &clip_step(step, at), window, cx);
            return;
        }
        // A zone that picks the view's own move or trim.
        let forced = zone.and_then(|(_, zone, at)| {
            let grab = match zone.target {
                ZoneTarget::Host => return None,
                ZoneTarget::Move => {
                    let start = entity.read(cx).model(cx).clip(at.clip)?.start;
                    Grab::Move {
                        grab_dt: at.time - start,
                    }
                }
                ZoneTarget::Trim(edge) => Grab::Trim(edge),
            };
            Some((at.clip.clip, grab))
        });
        let (select, focus) = entity.update(cx, |this, cx| {
            let (x, y) = this.local(position);
            if y < 0.0 {
                return (None, false);
            }
            let content = y + this.scroll_y;
            this.marquee = None;
            if this.resizable
                && let Some(track) = this
                    .layout
                    .edge_at(f64::from(content), f64::from(RESIZE_GRAB))
                && this.press_resize(track, content, cx)
            {
                cx.notify();
                return (None, false);
            }
            this.bypassing = this.snap.bypassed(&modifiers);
            let held = modifiers;
            let mode = this.select_modifiers.click_mode(&held);
            let additive = this.select_modifiers.box_mode(&held) != SelectMode::Replace;
            let row = this.layout.index_at(f64::from(content));
            let hit = row.and_then(|i| {
                let r = this.model(cx).row(i)?;
                menu_clip(
                    r,
                    &this.surface.axis,
                    x,
                    content - this.layout.start(i) as f32,
                )
            });
            let previous = this.drag;
            this.cancel_drag();
            let select = match (row, hit) {
                (Some(_), Some(at)) if mode != SelectMode::Replace => {
                    Some(this.click_select(at, mode, cx))
                }
                (Some(row), Some(at)) => {
                    this.clicks.set_anchor_focus(Some(at), Some(at));
                    this.press_item(row, x, forced, cx)
                }
                (Some(row), None) if click_count == 2 && this.editable => {
                    if let Some(track) = this.model(cx).row(row).map(|r| r.id) {
                        let time = this.pointer_snapped(this.surface.axis.t(x)).max(0.0);
                        cx.emit(TracksEvent::EmptyDoubleClick {
                            track,
                            row,
                            time,
                            source: Source::Pointer,
                        });
                    }
                    None
                }
                _ => {
                    this.marquee = Some(Marquee {
                        start: (x, content),
                        end: (x, content),
                        additive,
                    });
                    None
                }
            };
            if previous != this.drag {
                cx.notify();
            }
            let focus = select.is_some() && this.focusable == Some(true);
            (select, focus)
        });
        if focus {
            let handle = entity.read(cx).focus.clone();
            handle.focus(window, cx);
        }
        if let Some(select) = select {
            route(view, select, Source::Pointer, false, window, cx).ok();
        }
    }

    /// The pointer moved to `position` (window space): during the left gesture (`step`) or a
    /// hover (`None`).
    fn pointer_move(
        view: &WeakEntity<Self>,
        position: guiraffe_gpui::Point<Pixels>,
        modifiers: Modifiers,
        step: Option<&GestureStep<()>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(entity) = view.upgrade() else { return };
        if entity.read(cx).content.is_some() {
            let offer = entity.read(cx).pointer_offer(position, cx);
            if let Some((handler, at, captured)) = offer {
                let consumed = match step {
                    Some(step) if captured => {
                        handler.step(&at, &clip_step(step, &at), window, cx);
                        return;
                    }
                    Some(_) => false,
                    None => handler.hover(&at, modifiers, window, cx),
                };
                if consumed {
                    entity.update(cx, |this, cx| {
                        if this.hover.take().is_some() || std::mem::take(&mut this.hover_resize) {
                            cx.notify();
                        }
                    });
                    return;
                }
            }
        }
        let left = step.is_some();
        entity.update(cx, |this, cx| {
            let (x, y) = this.local(position);
            if let Some(m) = &mut this.marquee {
                if left {
                    m.end = (x, y + this.scroll_y);
                } else {
                    this.marquee = None;
                }
                cx.notify();
            } else if left && this.drag.is_some() {
                let copy = modifiers.alt || modifiers.control;
                this.bypassing = this.snap.bypassed(&modifiers);
                let content = y + this.scroll_y;
                if this.drag_preview_at(x, content, Some((content, copy)), cx) {
                    cx.notify();
                }
            } else if y >= 0.0 {
                this.hover_at(y, x, cx);
            }
        });
    }

    /// The left button came up at `position` (window space): `End` or `Click`.
    fn pointer_release(
        view: &WeakEntity<Self>,
        step: &GestureStep<()>,
        position: guiraffe_gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(entity) = view.upgrade() else { return };
        let captured = entity.read(cx).captured_pointer(position, cx);
        if let Some((handler, at)) = captured {
            entity.update(cx, |this, _| this.capture = None);
            handler.step(&at, &clip_step(step, &at), window, cx);
            return;
        }
        let commit = entity.update(cx, |this, cx| {
            if let Some(mut m) = this.marquee.take() {
                let (x, y) = this.local(position);
                m.end = (x, y + this.scroll_y);
                cx.notify();
                if !m.moved() {
                    return None;
                }
                let model = this.model(cx);
                let mut clips = if m.additive {
                    model.selected_clips().collect()
                } else {
                    Vec::new()
                };
                clips.extend(m.hits(model, &this.surface.axis, &this.layout));
                return Some(TracksAction::SelectMany(clips.into()));
            }
            let deferred = this.deferred_select.take();
            let commit = this.take_commit();
            let commit = this
                .overlap_commit(commit, Source::Pointer, cx)
                .or_else(|| {
                    // A click (no drag) on a clip of a multi-selection selects just that clip.
                    deferred
                        .filter(|_| matches!(step, GestureStep::Click(_)))
                        .map(|at| TracksAction::Select(Some(at)))
                });
            cx.notify();
            commit
        });
        if let Some(action) = commit {
            route(view, action, Source::Pointer, true, window, cx).ok();
        }
    }

    fn header_column(
        &self,
        model: &TracksModel,
        rows: std::ops::Range<usize>,
        line: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = self.header.width();
        if width <= 0.0 {
            return None;
        }
        let scroll = self.scroll_y;

        let column = div()
            .id("tracks-header")
            .relative()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .border_r_1()
            .border_color(line);
        let cell = |i: usize| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(self.layout.start(i) as f32 - scroll))
                .h(px(self.layout.size(i)))
                .border_b_1()
                .border_color(line)
        };
        Some(match &self.header {
            HeaderMode::Hidden => return None,
            HeaderMode::Custom(_, render) => {
                let render = render.clone();
                let mut cells = Vec::with_capacity(rows.len());
                for i in rows {
                    let Some(row) = model.rows().get(i).cloned() else {
                        continue;
                    };
                    let info = HeaderRow {
                        index: i,
                        height: self.layout.size(i),
                        selected: model.selected_on(row.id).next().is_some(),
                        row,
                    };
                    cells.push(cell(i).child(render(&info, window, cx)));
                }
                column.children(cells).into_any_element()
            }
            HeaderMode::Default => column
                .children(rows.filter_map(|i| {
                    let row = model.rows().get(i)?;
                    let first = row.track.clips().first().map(|c| c.id);
                    let key = row.id;
                    let locked = first.is_some_and(|id| self.is_locked(ClipRef::new(key, id)));
                    Some(
                        cell(i)
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .child(crate::locks::probe(
                                "track-lock",
                                i,
                                guiraffe_components::button::Button::new(("track-lock", i))
                                    .with_size(guiraffe_core::props::Size::Medium)
                                    .icon(guiraffe_components::icon::Icon::new(if locked {
                                        guiraffe_icons::IconName::Lock
                                    } else {
                                        guiraffe_icons::IconName::LockOpen
                                    }))
                                    .tab_stop(false)
                                    .tooltip("Toggle track clip locks")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let ids: Vec<_> = this
                                            .model(cx)
                                            .row_by_id(key)
                                            .map(|r| r.track.clips().iter().map(|c| c.id).collect())
                                            .unwrap_or_default();
                                        for id in ids {
                                            this.set_locked(ClipRef::new(key, id), !locked, cx);
                                        }
                                    })),
                            ))
                            .child(row.name.clone()),
                    )
                }))
                .into_any_element(),
        })
    }
}

impl Render for TracksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        let t = &theme;
        let s = t.surfaces();
        let clip_v = t.variant(None, Variant::Light);
        let ring = t.state(StateKind::FocusRing, Variant::Light, None).border;
        let ring_on = ring_visible(&self.focus, window);
        let tab = guiraffe_core::tab_stop(self.focusable);
        let selection_style = self
            .selection_style
            .unwrap_or_else(|| SelectionStyle::themed(t));
        let model = self.model(cx).clone();

        let accessibility = window.is_a11y_active();
        let view = cx.weak_entity();

        // Row layout: a prefix sum over heights, with a resize preview applied.
        let resizing = match self.preview {
            Some(TracksAction::ResizeTrack { track, height }) => {
                model.index_of(track).map(|i| (i, height))
            }
            _ => None,
        };
        if resizing != self.layout_resize || !model.same_rows(&self.layout_model) {
            let heights = model
                .rows()
                .iter()
                .enumerate()
                .map(|(i, r)| match resizing {
                    Some((track, h)) if track == i => h,
                    _ => r.height,
                });
            if self.layout.len() != heights.len()
                || heights.clone().enumerate().any(|(i, h)| {
                    self.layout.size(i) != h || self.layout_model.rows()[i].id != model.rows()[i].id
                })
            {
                self.layout.rebuild(heights);
            }
            self.layout_model = model.clone();
            self.layout_resize = resizing;
        }
        self.scroll_y = self.clamp_scroll(self.scroll_y);
        let scroll = self.scroll_y;
        let body_h = self.body_height();
        let rows = self
            .layout
            .range_in(f64::from(scroll), f64::from(body_h.max(1.0)), 0);

        // The axis comes from the store's view range; a first fit or a width change is
        // written back once.
        let mut axis = model.axis(self.surface.axis.width, self.length);
        if let Some(w) = crate::measure::width(&self.body) {
            axis = model.axis(w, self.length);
            let mut fitted = None;
            if let Some((a, b)) = self.pending_fit.take() {
                axis.fit(a, b, 0.0);
                fitted = Some(ViewRange {
                    start: axis.start,
                    scale: axis.scale,
                });
            }
            if fitted.is_some() || model.viewport != w {
                self.store.dispatch(SetViewport(w, fitted), cx);
            }
        }
        self.surface.axis = axis;
        self.playhead_plot.axis = axis;
        self.follow.set(model.follow);
        let mut ruler_h = 0.;
        for ruler in &self.rulers {
            ruler.update(cx, |r, cx| {
                r.set_axis(axis, cx);
                ruler_h += r.style().height;
            });
        }
        let ruler_h = if self.rulers.is_empty() {
            RULER_H
        } else {
            ruler_h
        };
        let line = s.border.to_hsla();
        let (time_bar, row_bar) = self.scrollbars(axis, body_h, t, cx);
        let header = self.header_column(&model, rows.clone(), line, window, cx);
        let this: &Self = self;
        let format = this.format;
        let editable = this.editable;
        let item_style = this.lock_style;
        let global_style = this.global_lock_style;
        let locked = &this.locked;
        let layout = &this.layout;
        let body = this.body.clone();
        let owner = cx.entity_id();
        let header_w = this.header.width();
        let cursor = this.cursor();
        let on = |view: &WeakEntity<Self>,
                  f: fn(&mut Self, &mut Context<Self>) -> Option<TracksAction>| {
            let view = view.clone();
            move |window: &mut Window, cx: &mut App| {
                let Some(entity) = view.upgrade() else { return };
                if let Some(action) = entity.update(cx, f) {
                    route(&view, action, Source::Keyboard, false, window, cx).ok();
                }
            }
        };
        macro_rules! key {
            ($act:ty, $f:expr) => {{
                let run = on(&view, $f);
                move |_: &$act, window: &mut Window, cx: &mut App| run(window, cx)
            }};
        }
        let root = div()
            .id("tracks")
            .test_support()
            .role(Role::ListBox)
            .aria_label("Tracks")
            .track_focus(&this.focus.clone().tab_stop(tab))
            .key_context("GrTimelineEdit GrTracks")
            .on_action(cx.listener(|this, _: &crate::edit::OpenClipMenu, _, cx| this.keyboard_menu(cx)))
            .on_action(key!(MoveEarlier, |v, cx| v.nudge_action(Nudge::Move, -1.0, cx)))
            .on_action(key!(MoveLater, |v, cx| v.nudge_action(Nudge::Move, 1.0, cx)))
            .on_action(key!(EndEarlier, |v, cx| v.nudge_action(Nudge::End, -1.0, cx)))
            .on_action(key!(EndLater, |v, cx| v.nudge_action(Nudge::End, 1.0, cx)))
            .on_action(key!(StartEarlier, |v, cx| v.nudge_action(Nudge::Start, -1.0, cx)))
            .on_action(key!(StartLater, |v, cx| v.nudge_action(Nudge::Start, 1.0, cx)))
            .on_action(key!(SelectPrevItem, |v, cx| v.select_step_action(-1, cx)))
            .on_action(key!(SelectNextItem, |v, cx| v.select_step_action(1, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .text_size(px(12.))
            .child(
                div()
                    .h(px(ruler_h))
                    .flex()
                    .border_b_1()
                    .border_color(line)
                    .when(header_w > 0.0, |el| {
                        el.child(
                            div()
                                .w(px(header_w))
                                .flex_none()
                                .border_r_1()
                                .border_color(line),
                        )
                    })
                    .child(
                        if !this.rulers.is_empty() { div().relative().flex_1().flex().flex_col().overflow_hidden().children(this.rulers.iter().cloned()).into_any_element() } else { div()
                            .id("tracks-ruler")
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .on_mouse_down(MouseButton::Left, {
                                let view = view.clone();
                                move |e: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                                    let Some(entity) = view.upgrade() else { return };
                                    let time = {
                                        let this = entity.read(cx);
                                        let (x, _) = this.local(e.position);
                                        this.surface.axis.t(x)
                                    };
                                    route(&view, TracksAction::Seek(time), Source::Pointer, false, window, cx)
                                        .ok();
                                }
                            })
                            .child(this.surface.element(t.clone(), true, f64::from(TRACK_H), 0.)).into_any_element() },
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(header)
                    .child(
                        div()
                            .id("tracks-body")
                            .test_support()
                            .debug_selector(|| "tracks-body".into())
                            .with_cursor(&cursor)
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .on_scroll(
                                cx.listener(|this, e: &ScrollEvent, _, cx| this.on_wheel(e, true, cx)),
                            )
                            .on_mouse_down(MouseButton::Right, {
                                let view = view.clone();
                                move |e, window, cx| Self::pointer_menu(&view, e, window, cx)
                            })
                            // Hover only: a held left button is the gesture's.
                            .on_mouse_move({
                                let view = view.clone();
                                move |e: &MouseMoveEvent, window: &mut Window, cx: &mut App| {
                                    if !view.upgrade().is_some_and(|v| v.read(cx).gestures.is_active()) {
                                        Self::pointer_move(&view, e.position, e.modifiers.to_modifiers(), None, window, cx)
                                    }
                                }
                            })
                            .gestures(&this.gestures)
                            .map(|lanes| this.external.attach(lanes, &view))
                            .child(
                                canvas(
                                    move |b, _, cx| crate::measure::record(&body, b, cx, owner),
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(this.surface.element(t.clone(), false, 32., 0.))
                            .child(canvas(
                                |_, _, _| (),
                                {
                                    let theme = t.clone();
                                    let view = view.clone();
                                    let rows = rows.clone();
                                    move |b, _, window, cx| {
                                        let Some(view) = view.upgrade() else { return };
                                        // Lanes first, behind every clip.
                                        if !accessibility {
                                            paint_lanes(view.read(cx), rows.clone(), axis, scroll, &mut PaintContext::new(b, window, cx));
                                        }
                                        let view = view.read(cx);
                                        let model = view.model(cx);
                                        let count = axis.width.ceil().clamp(1., 16_384.);
                                        let step = (axis.width / count) as f32;
                                        let normal = theme.variant(None, Variant::Light).background.to_hsla();
                                        let disabled = theme.state(StateKind::Disabled, Variant::Light, None).background.to_hsla();
                                        let dim = theme.state(StateKind::Dimmed, Variant::Light, None).background.to_hsla();
                                        if accessibility {
                                            return;
                                        }
                                        let layout = &view.layout;
                                        window.paint_layer(b, |window| {
                                            for row in rows.clone() {
                                                let Some(r) = model.rows().get(row) else { continue };
                                                let track = &r.track;
                                                let top = layout.start(row) as f32 - scroll;
                                                let height = layout.size(row);
                                                if !overview(track, &axis) {
                                                    if editable && canvas_clips(track, &axis) {
                                                        for clip in crate::visible(track.clips(), &axis, |c| c.start, |c| c.end()) {
                                                            if model.is_selected(ClipRef::new(r.id, clip.id)) || view.locked.contains(&ClipRef::new(r.id, clip.id)) {
                                                                continue;
                                                            }
                                                            let shown = view.shown(row, clip, model);
                                                            window.paint_quad(guiraffe_gpui::quad(
                                                                clip_rect(b.origin, &axis, &shown, top, height),
                                                                px(4.), normal, px(1.), clip_v.foreground.to_hsla(), guiraffe_gpui::BorderStyle::Solid,
                                                            ));
                                                        }
                                                    }
                                                    continue;
                                                }
                                                let paint = |start: usize, end: usize, ink, window: &mut Window| {
                                                    window.paint_quad(guiraffe_gpui::fill(
                                                        Bounds::new(
                                                            b.origin + guiraffe_gpui::point(px(start as f32 * step), px(top + CLIP_INSET)),
                                                            guiraffe_gpui::size(px((end - start) as f32 * step), px((height - 2. * CLIP_INSET).max(1.))),
                                                        ),
                                                        ink,
                                                    ));
                                                };
                                                let mut run = None;
                                                for (column, clip) in overview_columns(track, axis) {
                                                    let style = if view.locked.contains(&ClipRef::new(r.id, clip)) {
                                                        item_style
                                                    } else if !editable {
                                                        global_style
                                                    } else {
                                                        crate::LockStyle::None
                                                    };
                                                    let ink = match style {
                                                        crate::LockStyle::None => normal,
                                                        crate::LockStyle::Badge => disabled,
                                                        crate::LockStyle::Dimmed | crate::LockStyle::Hatched => dim,
                                                    };
                                                    if let Some((start, end, color)) = run {
                                                        if end == column && color == ink {
                                                            run = Some((start, column + 1, color));
                                                            continue;
                                                        }
                                                        paint(start, end, color, window);
                                                    }
                                                    run = Some((column, column + 1, ink));
                                                }
                                                if let Some((start, end, color)) = run {
                                                    paint(start, end, color, window);
                                                }
                                            }
                                        });
                                    }
                                },
                            ).absolute().size_full())
                            .children(rows.clone().flat_map(|i| {
                                let r = &model.rows()[i];
                                let tr = &r.track;
                                let top = layout.start(i) as f32 - scroll;
                                let height = layout.size(i);
                                let overview_row = !accessibility && overview(tr, &axis);
                                let clips = if overview_row { selection_candidates(&model, r, &axis) } else {
                                    crate::visible(tr.clips(), &axis, |c| c.start, |c| c.end())
                                };
                                let detailed_canvas = !overview_row && !accessibility && editable && canvas_clips(tr, &axis);
                                let name = &r.name;
                                let key = r.id;
                                let model = &model;
                                clips
                                    .iter()
                                    .filter(move |clip| (!overview_row && !detailed_canvas) || model.is_selected(ClipRef::new(key,clip.id)) || (!overview_row && locked.contains(&ClipRef::new(key, clip.id))))
                                    .map(move |c| {
                                        let shown = this.shown(i, c, model);
                                        let (x0, x1) = (axis.x(shown.start) as f32, axis.x(shown.end()) as f32);
                                        let on = model.is_selected(ClipRef::new(key,c.id));
                                        let is_locked = !editable || locked.contains(&ClipRef::new(key, c.id));
                                        div()
                                            .id(clip_element_id(i, c.id))
                                            .test_support()
                                            .role(Role::ListBoxOption)
                                            .aria_label(format!(
                                                "{name} clip {}: {} – {}",
                                                c.id,
                                                label(shown.start, format),
                                                label(shown.end(), format)
                                            ))
                                            .aria_selected(on)
                                            .absolute()
                                            .top(px(top + CLIP_INSET))
                                            .left(px(x0))
                                            .w(px((x1 - x0).max(2.0)))
                                            .h(px((height - 2. * CLIP_INSET).max(1.)))
                                            .rounded(px(4.))
                                            .border_1()
                                            .bg(clip_v.background.to_hsla())
                                            .border_color(clip_v.foreground.to_hsla())
                                            .when(is_locked, |el| {
                                                if locked.contains(&ClipRef::new(key, c.id)) {
                                                    item_style.decorate(el, t)
                                                } else {
                                                    global_style.decorate(el, t)
                                                }
                                            })
                                    })
                            }))
                            // Clip content (the painter) and the selection, over every clip.
                            .child(canvas(|_, _, _| (), {
                                let view = view.clone();
                                let rows = rows.clone();
                                move |b, _, window, cx| {
                                    let Some(entity) = view.upgrade() else { return };
                                    // Gather the painter's clips first, so it can take `&mut App`;
                                    // the buffer is reused between paints.
                                    let (painter, jobs_cell, mut jobs) = {
                                        let view = entity.read(cx);
                                        let mut jobs = view.paint_jobs.take();
                                        jobs.clear();
                                        if view.painter.is_some() {
                                            let model = view.model(cx);
                                            for row in rows.clone() {
                                                let Some(r) = model.rows().get(row) else { continue };
                                                if overview(&r.track, &axis) {
                                                    continue;
                                                }
                                                let top = view.layout.start(row) as f32 - scroll;
                                                let height = view.layout.size(row);
                                                for clip in crate::visible(r.track.clips(), &axis, |c| c.start, |c| c.end()) {
                                                    let shown = view.shown(row, clip, model);
                                                    jobs.push(PaintJob {
                                                        row,
                                                        track: r.clone(),
                                                        clip: shown,
                                                        bounds: clip_rect(b.origin, &axis, &shown, top, height),
                                                        selected: model.is_selected(ClipRef::new(r.id, clip.id)),
                                                    });
                                                }
                                            }
                                        }
                                        (view.painter.clone(), view.paint_jobs.clone(), jobs)
                                    };
                                    window.paint_layer(b, |window| {
                                        if let Some(painter) = &painter {
                                            for job in &jobs {
                                                painter.paint(
                                                    &ClipPaint {
                                                        track: job.row,
                                                        row: &job.track,
                                                        clip: &job.clip,
                                                        bounds: job.bounds,
                                                        axis: &axis,
                                                        selected: job.selected,
                                                    },
                                                    &mut PaintContext::new(job.bounds, window, cx),
                                                );
                                            }
                                        }
                                        jobs.clear();
                                        jobs_cell.set(std::mem::take(&mut jobs));
                                        let view = entity.read(cx);
                                        let model = view.model(cx);
                                        let layout = &view.layout;
                                        for row in rows.clone() {
                                            let Some(r) = model.rows().get(row) else { continue };
                                            let top = layout.start(row) as f32 - scroll;
                                            let height = layout.size(row);
                                            for clip in selection_candidates(model, r, &axis).iter().filter(|c| model.is_selected(ClipRef::new(r.id,c.id)))
                                            {
                                                let shown = view.shown(row, clip, model);
                                                let rect = clip_rect(b.origin, &axis, &shown, top, height);
                                                window.paint_quad(guiraffe_gpui::quad(
                                                    rect,
                                                    px(4.),
                                                    selection_style.fill,
                                                    selection_style.width,
                                                    selection_style.border,
                                                    guiraffe_gpui::BorderStyle::Solid,
                                                ));
                                            }
                                        }
                                        if let Some(preview) = view.transfer_preview() {
                                            // Every ghost in this one paint, visible rows only.
                                            let (top, bottom) = (b.origin.y, b.origin.y + b.size.height);
                                            for target in preview.targets {
                                                let ghost = view.transfer_ghost(target, b.origin, scroll);
                                                if ghost.origin.y > bottom || ghost.origin.y + ghost.size.height < top {
                                                    continue;
                                                }
                                                let drop = ClipDrop::of(target, preview.copy);
                                                let ghost_style = view.ghost_style_for(selection_style, &drop, cx);
                                                window.paint_quad(guiraffe_gpui::quad(
                                                    ghost,
                                                    px(4.),
                                                    ghost_style.fill,
                                                    ghost_style.width,
                                                    ghost_style.border,
                                                    guiraffe_gpui::BorderStyle::Dashed,
                                                ));
                                            }
                                        }
                                        if let Some(ghost) = view.external_ghost(b.origin, scroll) {
                                            window.paint_quad(guiraffe_gpui::quad(
                                                ghost,
                                                px(4.),
                                                selection_style.fill,
                                                selection_style.width,
                                                selection_style.border,
                                                guiraffe_gpui::BorderStyle::Dashed,
                                            ));
                                        }
                                        if let Some(m) = view.marquee.filter(|m| m.moved()) {
                                            let (x,y) = m.start;
                                            let (xx,yy) = m.end;
                                            let rect = Bounds::new(b.origin + guiraffe_gpui::point(px(x.min(xx) as f32),px(y.min(yy)-scroll)),
                                                guiraffe_gpui::size(px((x-xx).abs() as f32),px((y-yy).abs())));
                                            window.paint_quad(guiraffe_gpui::quad(rect,px(0.),selection_style.fill,px(1.),selection_style.border,guiraffe_gpui::BorderStyle::Solid));
                                        }
                                    });
                                }
                            }).absolute().size_full())
                            .children(this.live_elements(axis, rows.clone(), scroll, &model))
                            .child(this.playhead_plot.element(t.clone(), false, f64::from(TRACK_H), 0.)),
                    )
                    .children(row_bar),
            )
            .children(time_bar);
        focus_ring(root, ring_on, px(0.), ring)
    }
}

impl TracksView {
    /// The live layers over the rows, and the step that tells them where the rows are.
    fn live_elements(
        &self,
        axis: Axis,
        rows: std::ops::Range<usize>,
        scroll: f32,
        model: &TracksModel,
    ) -> Vec<AnyElement> {
        if self.live.is_empty() {
            return Vec::new();
        }
        let rows = rows
            .filter_map(|index| {
                Some(LiveRow {
                    index,
                    id: model.row(index)?.id,
                    top: self.layout.start(index) as f32 - scroll,
                    height: self.layout.size(index),
                })
            })
            .collect();
        let mut elements = vec![self.live.sync(TracksLive { axis, rows })];
        elements.extend(self.live.regions(0, None));
        elements
    }

    /// The time scrollbar row (under the body) and the row scrollbar (right of it), when on.
    fn scrollbars(
        &self,
        axis: Axis,
        body_h: f32,
        theme: &GuiraffeTheme,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        let style = crate::scrollbar::ScrollbarStyle::themed(theme);
        let owner = cx.entity_id();
        let row_bar = self.row_bar.as_ref().map(|state| {
            let view = cx.weak_entity();
            div()
                .id("tracks-row-scrollbar-slot")
                .flex_none()
                .h_full()
                .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| this.on_wheel(e, true, cx)))
                .child(
                    RangeScrollbar::new("tracks-row-scrollbar", state, ScrollOrientation::Vertical)
                        .content(0.0, self.row_scroll_extent())
                        .view(
                            f64::from(self.scroll_y),
                            f64::from(self.scroll_y + body_h.max(0.0)),
                        )
                        .style(style)
                        .notify(owner)
                        .on_change(move |(start, _), _, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |v, cx| v.set_scroll_y(start as f32, cx));
                            }
                        }),
                )
                .into_any_element()
        });
        let time_bar = self.time_bar.as_ref().map(|state| {
            let (lo, hi) = self.time_extent(cx);
            let view = cx.weak_entity();
            let header_w = self.header.width();
            let line = theme.surfaces().border.to_hsla();
            div()
                .flex()
                .flex_none()
                .border_t_1()
                .border_color(line)
                .when(header_w > 0.0, |el| {
                    el.child(
                        div()
                            .w(px(header_w))
                            .flex_none()
                            .border_r_1()
                            .border_color(line)
                            .bg(style.track),
                    )
                })
                .child(
                    div()
                        .id("tracks-time-scrollbar-slot")
                        .flex_1()
                        .min_w_0()
                        .on_scroll(
                            cx.listener(|this, e: &ScrollEvent, _, cx| this.on_wheel(e, false, cx)),
                        )
                        .child(
                            RangeScrollbar::new(
                                "tracks-time-scrollbar",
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

#[path = "tracks_drop.rs"]
mod drop;
pub use drop::{ExternalDropAt, ExternalDropPreview, TransferPreview, TrimPreview};

/// A body-local gesture step re-based on the clip `at` points into (clip-local positions).
fn clip_step(step: &GestureStep<()>, at: &ClipPointer) -> GestureStep<()> {
    let by = step
        .position()
        .map_or_else(Default::default, |p| at.local - p);
    step.clone().offset(by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::Edge;

    fn hit_default(t: &Track, a: &Axis, x: f64, e: ResizeEdges) -> Option<(u32, Grab)> {
        hit(t, a, x, e, EDGE_GRAB)
    }

    fn track() -> Track {
        let mut t = Track::default();
        t.insert(1.0, 2.0);
        t.insert(5.0, 1.0);
        t
    }

    fn axis() -> Axis {
        Axis::new(0.0, 10.0, 1000.0) // 100 px per second
    }

    #[test]
    fn overview_emits_one_mark_per_occupied_column_at_any_density() {
        for count in [100, 10_000, 100_000] {
            let axis = Axis::new(0., count as f64 * 0.001, 100.);
            let mut track = Track::default();
            for index in 0..count {
                track.insert(index as f64 * 0.001, 0.001);
            }
            assert_eq!(overview_columns(&track, axis).count(), 100);
        }
    }

    #[test]
    fn menu_hit_excludes_clip_gutters_and_time_gaps() {
        let row = TrackRow::new(101, "Drums", track()).with_height(40.);
        let at = ClipRef::new(row.id, row.track.clips()[0].id);
        assert_eq!(menu_clip(&row, &axis(), 200., 4.), Some(at));
        assert_eq!(menu_clip(&row, &axis(), 200., 3.), None);
        assert_eq!(menu_clip(&row, &axis(), 200., 36.), None);
        assert_eq!(menu_clip(&row, &axis(), 400., 20.), None);
    }

    #[test]
    fn clip_under_gives_the_key_and_the_painted_window_rectangle() {
        let row = TrackRow::new(7, "Keys", track()).with_height(60.);
        let origin = guiraffe_gpui::point(px(100.), px(50.));
        let (at, bounds) = clip_under(&row, &axis(), origin, 20., 150., 30.).expect("in clip 1");
        assert_eq!(at, ClipRef::new(7, row.track.clips()[0].id));
        // Clip 1..3 s at 100 px/s, inset 4 px in a 60 px row whose top is at y 20.
        assert_eq!(
            bounds,
            Bounds::new(
                guiraffe_gpui::point(px(200.), px(74.)),
                guiraffe_gpui::size(px(200.), px(52.))
            )
        );
        assert_eq!(clip_under(&row, &axis(), origin, 20., 150., 2.), None);
        assert_eq!(clip_under(&row, &axis(), origin, 20., 400., 30.), None);
    }

    #[test]
    fn hit_distinguishes_edges_body_and_gaps() {
        let (t, a) = (track(), axis());
        let first = t.clips()[0].id;
        assert_eq!(
            hit_default(&t, &a, 102.0, ResizeEdges::Both),
            Some((first, Grab::Trim(Edge::Start)))
        );
        assert_eq!(
            hit_default(&t, &a, 297.0, ResizeEdges::Both),
            Some((first, Grab::Trim(Edge::End)))
        );
        assert!(
            matches!(hit_default(&t, &a, 200.0, ResizeEdges::Both), Some((id, Grab::Move { .. })) if id == first)
        );
        assert_eq!(hit_default(&t, &a, 400.0, ResizeEdges::Both), None);
    }

    #[test]
    fn drag_moves_with_snap_and_seek_emits() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let view = cx.update(|cx| {
            TracksView::new(vec![("A".into(), track())], TimeFormat::Seconds, 10.0, cx)
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let ev = events.clone();
        let _s = cx.update(|cx| {
            cx.subscribe(&view, move |_, e: &TracksEvent, _| {
                ev.borrow_mut().push(e.clone())
            })
        });
        view.update(&mut cx.clone(), |v, cx| {
            v.set_snap(Snap::every(0.5));
            let a = *v.axis();
            let x = |t: f64| a.x(t);
            assert!(v.press(0, x(2.0), cx)); // clip body, grab_dt = 1
            v.drag_to(x(3.21), cx); // 2.21 -> snaps to 2.0
            assert_eq!(
                v.tracks(cx)[0].track.clips()[0].start,
                1.0,
                "a preview until release"
            );
            v.release(cx);
            v.seek(4.0, cx);
            v.seek(4.0, cx); // no-op
        });
        let start = view.read_with(&cx, |v, cx| v.tracks(cx)[0].track.clips()[0].start);
        assert_eq!(start, 2.0);
        let events = events.borrow();
        assert_eq!(
            *events,
            [
                TracksEvent::SelectionChanged {
                    selected: Some(ClipRef::new(0, 1)),
                    clips: [ClipRef::new(0, 1)].into(),
                    source: Source::Host,
                },
                TracksEvent::ClipChanged {
                    track: TrackId(0),
                    clip: 1,
                    edit: ClipEdit::Move
                },
                TracksEvent::Seek(4.0),
            ]
        );
    }

    #[test]
    fn a_refused_cross_track_drop_shows_not_allowed_and_commits_nothing() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let tracks = vec![("A".into(), track()), ("B".into(), Track::default())];
        let view = cx.update(|cx| TracksView::new(tracks, TimeFormat::Seconds, 10.0, cx));
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        let filter: DropFilter = Rc::new(move |drop: &ClipDrop, _: &App| {
            log.borrow_mut().push(*drop);
            drop.copy
        });
        view.update(&mut cx.clone(), |v, cx| {
            v.set_cross_track_drag(true, cx);
            v.set_drop_filter(Some(filter), cx);
            let x = |v: &TracksView, t: f64| v.axis().x(t);
            assert!(v.press(0, x(v, 2.0), cx));
            assert_eq!(v.cursor().style(), guiraffe_gpui::CursorStyle::OpenHand);
            // Over track B (rows are 40 px): the filter refuses moves there.
            assert!(v.drag_preview_at(x(v, 3.0), 60.0, Some((60.0, false)), cx));
            let refused = ClipDrop {
                clip: ClipRef::new(0, 1),
                track: TrackId(1),
                start: 2.0,
                copy: false,
            };
            assert_eq!(v.refused_drop(), Some(refused));
            assert_eq!(v.transfer_preview(), None, "no preview on a refused track");
            assert_eq!(
                v.cursor().style(),
                guiraffe_gpui::CursorStyle::OperationNotAllowed
            );
            assert!(!v.drag_preview_at(x(v, 3.0), 61.0, Some((61.0, false)), cx));
            // Back on its own track the move previews again and is not filtered.
            let calls = seen.borrow().len();
            assert!(v.drag_preview_at(x(v, 3.0), 20.0, Some((20.0, false)), cx));
            assert_eq!((v.refused_drop(), seen.borrow().len()), (None, calls));
            assert_eq!(v.cursor().style(), guiraffe_gpui::CursorStyle::OpenHand);
            // A copy is allowed: the preview follows the pointer to B live.
            assert!(v.drag_preview_at(x(v, 3.0), 60.0, Some((60.0, true)), cx));
            let preview = v
                .transfer_preview()
                .map(|p| (p.targets[0].track, p.targets[0].span.start, p.copy));
            assert_eq!(preview, Some((TrackId(1), 2.0, true)));
            // Back to the refused move, then release: nothing is committed.
            assert!(v.drag_preview_at(x(v, 3.0), 60.0, Some((60.0, false)), cx));
            v.release(cx);
            assert_eq!(v.refused_drop(), None);
            assert_eq!(v.cursor().style(), guiraffe_gpui::CursorStyle::Arrow);
            assert_eq!(v.tracks(cx)[0].track.clips().len(), 2);
            assert!(v.tracks(cx)[1].track.clips().is_empty());
        });
        assert_eq!(
            seen.borrow().first(),
            Some(&ClipDrop {
                clip: ClipRef::new(0, 1),
                track: TrackId(1),
                start: 2.0,
                copy: false,
            })
        );
    }

    #[test]
    fn trim_end_and_press_on_missing_track() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let view = cx.update(|cx| {
            TracksView::new(vec![("A".into(), track())], TimeFormat::Seconds, 10.0, cx)
        });
        view.update(&mut cx.clone(), |v, cx| {
            let a = *v.axis();
            let x = |t: f64| a.x(t);
            assert!(!v.press(7, x(2.0), cx));
            assert!(v.press(0, x(3.0), cx));
            v.drag_to(x(4.5), cx); // end -> 4.5 (next clip at 5)
            v.drag_to(x(9.0), cx); // clamped by neighbour
            v.release(cx);
        });
        let c = view.read_with(&cx, |v, cx| v.tracks(cx)[0].track.clips()[0]);
        assert!(c.end() <= 5.0 + 1e-9 && c.end() >= 4.5 - 1e-9, "{c:?}");
    }

    #[test]
    fn short_clips_stay_movable_and_negative_seek_is_idempotent() {
        let mut t = Track::default();
        let id = t.insert(1.0, 0.05).unwrap_or_default();
        let a = axis(); // 100 px/s: clip is 5 px wide
        assert!(
            matches!(hit_default(&t, &a, 102.5, ResizeEdges::Both), Some((i, Grab::Move { .. })) if i == id)
        );
        let cx = guiraffe_gpui::TestAppContext::single();
        let view = cx.update(|cx| {
            TracksView::new(vec![("A".into(), track())], TimeFormat::Seconds, 10.0, cx)
        });
        let n = Rc::new(std::cell::RefCell::new(0));
        let ev = n.clone();
        let _s =
            cx.update(|cx| cx.subscribe(&view, move |_, _: &TracksEvent, _| *ev.borrow_mut() += 1));
        view.update(&mut cx.clone(), |v, cx| {
            v.set_snap(Snap::every(f64::INFINITY));
            v.seek(-1.0, cx);
            v.seek(-2.0, cx);
        });
        assert_eq!(*n.borrow(), 0, "already at 0");
        assert!(
            view.read_with(&cx, |v, _| !v.snap.is_on()),
            "inf grid is off"
        );
    }

    #[test]
    fn locks_and_resize_policy() {
        let cx = guiraffe_gpui::TestAppContext::single();
        let view = cx.update(|cx| {
            TracksView::new(vec![("A".into(), track())], TimeFormat::Seconds, 10.0, cx)
        });
        view.update(&mut cx.clone(), |v, cx| {
            let a = *v.axis();
            let first = v.tracks(cx)[0].track.clips()[0].id;
            // Start-edge trim: clip [1,3] -> [1.5,3] (source offset advances; extending left
            // past the media start is refused by the model).
            assert!(v.press(0, a.x(1.0), cx));
            v.drag_to(a.x(1.5), cx);
            v.release(cx);
            let c = v.tracks(cx)[0].track.clips()[0];
            assert_eq!((c.start, c.end(), c.source_offset), (1.5, 3.0, 0.5));
            v.set_locked(ClipRef::new(0, first), true, cx);
            assert!(v.grab(0, a.x(2.0), cx).is_none());
            assert_eq!(
                v.perform(
                    TracksAction::MoveClip {
                        clip: ClipRef::new(0, first),
                        start: 2.0
                    },
                    cx
                ),
                Err(ActionError::Disabled),
                "a locked clip refuses bus edits too"
            );
            v.set_locked(ClipRef::new(0, first), false, cx);
            v.set_resize_edges(ResizeEdges::End, cx);
            assert!(
                matches!(v.grab(0, a.x(1.5) + 1.0, cx), Some((_, Grab::Move { .. }))),
                "start edge disabled"
            );
            v.set_editable(false, cx);
            assert!(!v.press(0, a.x(2.0), cx));
            v.seek(1.0, cx);
            assert_eq!(v.playhead(), 1.0, "seek still works when not editable");
        });
    }
}

pub(crate) mod document;
