//! A beat- or second-based loop and locator editor. One `TimeRuler` is one ruler row; its
//! [`RulerStyle`] picks the layers it shows, so a track view stacks several rows on one time
//! viewport (sections, loop and time selection, bars and the playhead).
use crate::{
    Axis, PlotSurface, SelectionStyle,
    ruler_layers::{LocatorLayer, RulerLane, RulerStyle, Section, sections_into, shift_within},
    ruler_model::{Commit, LocatorId, RulerAction, RulerChange, RulerModel, SetRuler},
};
use guiraffe_components::gesture::{Click, Drag as GestureDrag, GestureExt, GestureStep, Gestures};
use guiraffe_core::PaintContext;
use guiraffe_core::live::LiveCell;
use guiraffe_core::{
    GuiraffeTheme,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Outcome, Source,
    },
    widget_value::Value,
};
use guiraffe_geometry::Modifiers;
use guiraffe_geometry::snap::{FixedMeter, MeterMap, Snap, SnapTargets};
use guiraffe_gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Render,
    TestSupportExt, Window, canvas, div, prelude::*, px,
};
use guiraffe_layout::{PaintView, Painter, paint_view};
use guiraffe_state::{Selected, Store};
use std::{collections::BTreeMap, ops::Range};

/// An applied edit: the change, its source, and the actions that undo and redo it.
#[derive(Debug, Clone, PartialEq)]
pub struct RulerEvent {
    pub change: RulerChange,
    pub source: Source,
    /// Replayed in order with [`SetRuler`], these restore the model as it was before the
    /// edit. A host that owns the history (`RulerHistory::Host`) records them as its undo
    /// step. Empty for seeks and bounds, which are not undoable.
    pub undo: Vec<RulerAction>,
    /// Replayed in order with [`SetRuler`], these apply the edit again.
    pub redo: Vec<RulerAction>,
}

/// A pointer gesture on a locator that the host answers, such as a context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocatorGesture {
    /// A secondary (right) click.
    ContextMenu,
    /// A primary double-click.
    DoubleClick,
}

/// A locator gesture: which locator, where (window coordinates) and the source.
#[derive(Debug, Clone, PartialEq)]
pub struct LocatorEvent {
    pub id: LocatorId,
    pub gesture: LocatorGesture,
    pub position: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    pub source: Source,
}

/// A change to the host's time selection: the new range (`None`: cleared) and its source.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeSelectionEvent {
    pub range: Option<Range<f64>>,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// Loop lane, away from the range: a drag makes a loop.
    Empty,
    /// A loop edge; the other edge's time.
    Edge(f64),
    /// Inside the loop range.
    Body(Range<f64>),
    Locator(LocatorId),
    /// No range lane: a click (or drag) seeks when the row seeks.
    Seek,
    /// Selection lane, away from the selection.
    SelEmpty,
    /// A selection edge; the other edge's time.
    SelEdge(f64),
    SelBody(Range<f64>),
}

/// What a finished (or previewed) gesture commits.
#[derive(Clone, Debug, PartialEq)]
enum Gesture {
    Ruler(RulerAction),
    Selection(Option<Range<f64>>),
}

/// A left press's edit in progress: what it grabbed and where (body-local x).
#[derive(Clone)]
struct Edit {
    target: Target,
    start: f64,
    current: f64,
    /// The modifiers held, as of the last pointer event (the snap bypass reads them).
    held: Modifiers,
}
impl Edit {
    /// What the gesture commits; `seek` is whether a click seeks, `snap` snaps a time (with
    /// the held modifiers).
    fn action(
        &self,
        axis: Axis,
        model: &RulerModel,
        seek: bool,
        snap: &dyn Fn(f64, &Modifiers) -> f64,
    ) -> Option<Gesture> {
        use Gesture::{Ruler, Selection};
        let snap = |t| snap(t, &self.held);
        let t = snap(axis.t(self.current));
        if (self.current - self.start).abs() < 3. {
            return match &self.target {
                Target::Locator(id) if seek => Some(Ruler(RulerAction::Seek(
                    model.locators.get(id).map(|l| l.time).unwrap_or(t),
                ))),
                _ if seek => Some(Ruler(RulerAction::Seek(t))),
                Target::SelEmpty | Target::SelEdge(_) | Target::SelBody(_) => Some(Selection(None)),
                _ => None,
            };
        }
        let moved = |range: &Range<f64>| {
            let start = range.start + axis.t(self.current) - axis.t(self.start);
            shift_within(range, snap(start) - range.start, &model.bounds)
        };
        match &self.target {
            Target::Empty => Some(Ruler(RulerAction::SetRange {
                range: snap(axis.t(self.start))..t,
            })),
            Target::Edge(other) => Some(Ruler(RulerAction::SetRange { range: *other..t })),
            // The range keeps its length; its start snaps.
            Target::Body(range) => Some(Ruler(RulerAction::SetRange {
                range: moved(range),
            })),
            Target::Locator(id) => Some(Ruler(RulerAction::MoveLocator {
                id: *id,
                time: model.locators.get(id).map_or(t, |l| {
                    snap(l.time + (self.current - self.start) * axis.scale)
                }),
            })),
            Target::Seek => seek.then_some(Ruler(RulerAction::Seek(t))),
            Target::SelEmpty => Some(Selection(
                model.normalized_range(snap(axis.t(self.start))..t),
            )),
            Target::SelEdge(other) => Some(Selection(model.normalized_range(*other..t))),
            Target::SelBody(range) => Some(Selection(Some(moved(range)))),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Range,
    Locator(LocatorId),
}

struct PartControl {
    parent: guiraffe_gpui::WeakEntity<TimeRuler>,
    part: Part,
}
impl Observe for PartControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let Some(parent) = self.parent.upgrade() else {
            return Default::default();
        };
        let model = parent.read(cx).store.state(cx);
        match self.part {
            Part::Range => ControlSnapshot {
                value: Some(RulerChange::Range(model.loop_range.clone()).into()),
                checked: Some(model.loop_enabled),
                ..Default::default()
            },
            Part::Locator(id) => model
                .locators
                .get(&id)
                .map(|l| ControlSnapshot {
                    value: Some(l.time.into()),
                    label: Some(l.name.as_ref().into()),
                    ..Default::default()
                })
                .unwrap_or_default(),
        }
    }
}
impl Drive for PartControl {
    type Action = RulerAction;
    type Output = Outcome;
    fn decode(a: &Action) -> Result<RulerAction, ActionError> {
        RulerAction::decode(a)
    }
    fn decode_for(&self, a: &Action) -> Result<RulerAction, ActionError> {
        if a.name.as_ref() == "set_value" {
            return match self.part {
                Part::Range => RulerAction::decode(&Action {
                    name: crate::ruler_model::action_names::SET_RANGE.into(),
                    payload: a.payload.clone(),
                }),
                Part::Locator(id) => a
                    .payload
                    .as_f64()
                    .filter(|t| t.is_finite())
                    .map(|time| RulerAction::MoveLocator { id, time })
                    .ok_or(ActionError::Invalid("time")),
            };
        }
        let action = Self::decode(a)?;
        match (&action, self.part) {
            (
                RulerAction::ClearRange | RulerAction::ToggleLoop | RulerAction::SetRange { .. },
                Part::Range,
            ) => Ok(action),
            (
                RulerAction::MoveLocator { id, .. }
                | RulerAction::RemoveLocator { id }
                | RulerAction::RenameLocator { id, .. },
                Part::Locator(target),
            ) if *id == target => Ok(action),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        a: RulerAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        Ok(self
            .parent
            .upgrade()
            .ok_or(ActionError::UnknownTarget)?
            .update(cx, |v, cx| v.commit(a, source, cx)))
    }
}

struct TickStrip {
    axis: Axis,
    format: crate::TimeFormat,
    theme: GuiraffeTheme,
    ticks: bool,
    numbers: bool,
}
impl Render for TickStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut surface = PlotSurface::new(self.axis);
        surface.add_layer(RulerTicks {
            format: self.format,
            ticks: self.ticks,
            numbers: self.numbers,
        });
        surface.element(self.theme.clone(), true, 24., 0.)
    }
}

/// A ruler row's tick layer: major lines and minor marks (`ticks`), labels (`numbers`).
#[derive(Clone, Copy)]
struct RulerTicks {
    format: crate::TimeFormat,
    ticks: bool,
    numbers: bool,
}
impl crate::Layer for RulerTicks {
    fn prepaint(&self, p: &crate::plot::PlotContext, out: &mut Vec<crate::plot::Primitive>) {
        use crate::plot::{GridMarks, Primitive, Ruler};
        match (self.ticks, self.numbers) {
            (true, true) => {
                Ruler(self.format).prepaint(p, out);
                GridMarks(self.format).prepaint(p, out);
            }
            (true, false) => {
                Ruler(self.format).prepaint(p, out);
                out.retain(|c| !matches!(c, Primitive::Text { .. }));
                GridMarks(self.format).prepaint(p, out);
            }
            (false, true) => {
                Ruler(self.format).prepaint(p, out);
                out.retain(|c| matches!(c, Primitive::Text { .. }));
            }
            (false, false) => {}
        }
    }
}

/// Paints the playhead line from a [`LiveCell`] at paint: playhead moves repaint this view
/// alone, never the ruler row.
struct PlayheadPainter {
    cell: LiveCell<f64>,
    axis: Axis,
    color: guiraffe_gpui::Hsla,
}
impl Painter for PlayheadPainter {
    fn paint(&mut self, p: &mut PaintContext<'_>) {
        let b = p.bounds();
        let x = self.axis.x(self.cell.get());
        if !(0.0..=self.axis.width).contains(&x) {
            return;
        }
        // `PaintView` paints this in a layer over the row, so a move is patched into last
        // frame (see docs/design/blocks/compositing.md).
        p.paint_quad(guiraffe_gpui::fill(
            guiraffe_gpui::Bounds::new(
                guiraffe_gpui::point(b.origin.x + px(x as f32), b.origin.y),
                guiraffe_gpui::size(px(1.), b.size.height),
            ),
            self.color,
        ));
    }
}

/// The content shading and playhead painted over a timeline. Reuse the command buffer between frames.
#[derive(Clone, Debug)]
pub struct RulerOverlay {
    pub range: Option<Range<f64>>,
    pub playhead: f64,
}
impl crate::Layer for RulerOverlay {
    fn prepaint(&self, p: &crate::plot::PlotContext, out: &mut Vec<crate::plot::Primitive>) {
        use crate::plot::{Ink, Primitive};
        if let Some(r) = &self.range {
            let left = p.x.x(r.start).max(0.);
            let right = p.x.x(r.end).min(p.x.width);
            if right > left {
                out.push(Primitive::Rect {
                    x: left,
                    y: 0.,
                    w: right - left,
                    h: p.height,
                    ink: Ink::Selection,
                });
            }
        }
        let x = p.x.x(self.playhead);
        if (0.0..=p.x.width).contains(&x) {
            out.push(Primitive::Line {
                from: (x, 0.),
                to: (x, p.height),
                ink: Ink::Accent,
            });
        }
    }
}

pub struct TimeRuler {
    ticks: Entity<TickStrip>,
    style: RulerStyle,
    /// The playhead's live position, painted by `playhead_view`.
    playhead: LiveCell<f64>,
    playhead_view: Entity<PaintView<PlayheadPainter>>,
    /// The model playhead last copied into `playhead`.
    synced_playhead: f64,
    /// Sections in time order, reused between renders.
    sections: Vec<Section>,
    path: Option<String>,
    parts: BTreeMap<Part, Entity<PartControl>>,
    store: Store<RulerModel>,
    selected: Selected<RulerModel>,
    axis: Axis,
    body: crate::measure::BodyCell,
    focus: FocusHandle,
    id: Option<ControlId>,
    gesture: Option<Edit>,
    gestures: Gestures<()>,
    selection: Option<Range<f64>>,
    active: Option<LocatorId>,
    /// The locator whose line is under the pointer.
    hover_line: Option<LocatorId>,
    /// The locator whose label is under the pointer.
    hover_label: Option<LocatorId>,
    loop_toggle: bool,
    snap: Snap,
    meter: Option<std::rc::Rc<dyn MeterMap>>,
}
impl EventEmitter<RulerEvent> for TimeRuler {}
impl EventEmitter<LocatorEvent> for TimeRuler {}
impl EventEmitter<TimeSelectionEvent> for TimeRuler {}
impl Focusable for TimeRuler {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TimeRuler {
    pub fn new(store: Store<RulerModel>, axis: Axis, cx: &mut App) -> Entity<Self> {
        let (format, at) = {
            let m = store.state(cx);
            (m.format, m.playhead)
        };
        let theme = GuiraffeTheme::global(cx).clone();
        let style = RulerStyle::default();
        let ticks = cx.new(|_| TickStrip {
            axis,
            format,
            theme: theme.clone(),
            ticks: style.ticks,
            numbers: style.numbers,
        });
        let playhead = LiveCell::new(at, cx);
        let playhead_view = PaintView::new(
            PlayheadPainter {
                cell: playhead.clone(),
                axis,
                color: SelectionStyle::themed(&theme).border,
            },
            cx,
        );
        playhead.watch(playhead_view.entity_id(), cx);
        cx.new(|cx| Self {
            ticks,
            style,
            playhead,
            playhead_view,
            synced_playhead: at,
            sections: Vec::new(),
            path: None,
            parts: Default::default(),
            selected: store.select(cx, Clone::clone),
            store,
            axis,
            body: Default::default(),
            focus: cx.focus_handle(),
            id: None,
            gesture: None,
            gestures: {
                let view = cx.weak_entity();
                Gestures::new(0.).on_step(move |step, window, cx| {
                    if let Some(view) = view.upgrade() {
                        Self::step(&view, step, window, cx);
                    }
                })
            },
            selection: None,
            active: None,
            hover_line: None,
            hover_label: None,
            loop_toggle: false,
            snap: Snap::OFF,
            meter: None,
        })
    }

    /// The layers this row shows, and with them its gestures (see [`RulerStyle`]).
    pub fn set_style(&mut self, style: RulerStyle, cx: &mut Context<Self>) {
        if self.style != style {
            let view = self.playhead_view.entity_id();
            match (self.style.playhead, style.playhead) {
                (true, false) => self.playhead.unwatch(view, cx),
                (false, true) => self.playhead.watch(view, cx),
                _ => {}
            }
            self.style = style;
            self.gesture = None;
            if style.locators == LocatorLayer::Hidden {
                self.hover_line = None;
                self.hover_label = None;
            }
            cx.notify();
        }
    }

    pub fn style(&self) -> &RulerStyle {
        &self.style
    }

    /// The playhead's live position. Write it from any thread during playback
    /// (`ruler.read(cx).playhead_cell().set(beats)`): only the playhead repaints, no ruler
    /// row renders. A seek (a click, or `SetRuler(RulerAction::Seek(..))`) also writes it.
    pub fn playhead_cell(&self) -> LiveCell<f64> {
        self.playhead.clone()
    }

    /// Read the playhead from `cell` instead, so a stack of rows (and the content view) share
    /// one transport position.
    pub fn set_playhead_cell(&mut self, cell: LiveCell<f64>, cx: &mut Context<Self>) {
        let view = self.playhead_view.entity_id();
        if self.style.playhead {
            // Only a row that shows the playhead repaints for it.
            self.playhead.unwatch(view, cx);
            cell.watch(view, cx);
        }
        self.playhead = cell.clone();
        self.playhead_view
            .update(cx, |v, cx| v.update(|p| p.cell = cell, cx));
    }

    /// How loop-range, locator and seek drags snap (off by default); `snap.bypass` frees a
    /// drag while held.
    pub fn set_snap(&mut self, snap: Snap) {
        self.snap = snap;
    }

    pub fn snap(&self) -> &Snap {
        &self.snap
    }

    /// The meter map a musical grid follows (`None`: 4/4 at one unit per quarter).
    pub fn set_meter(&mut self, meter: Option<std::rc::Rc<dyn MeterMap>>) {
        self.meter = meter;
    }

    /// `t` as a pointer drag with `held` modifiers would snap it.
    pub fn snap_time(&self, t: f64, held: &Modifiers) -> f64 {
        if !self.snap.is_on() {
            return t;
        }
        let meter: &dyn MeterMap = self.meter.as_deref().unwrap_or(&FixedMeter::NONE);
        self.snap
            .snap(t, meter, &SnapTargets::EMPTY, 1.0 / self.axis.scale, held)
            .value
    }
    /// The ruler's store, as passed to [`TimeRuler::new`].
    pub fn store(&self) -> &Store<RulerModel> {
        &self.store
    }
    /// The locator last pressed, right-clicked or chosen with Up and Down.
    pub fn active_locator(&self) -> Option<LocatorId> {
        self.active
    }
    /// The locator under the pointer.
    pub fn hovered_locator(&self) -> Option<LocatorId> {
        self.hover_label.or(self.hover_line)
    }
    /// Make `id` the active locator (`None` clears it).
    pub fn set_active_locator(&mut self, id: Option<LocatorId>, cx: &mut Context<Self>) {
        if self.active != id {
            self.active = id;
            cx.notify();
        }
    }
    /// Show a loop on/off toggle at the ruler's right edge (off by default).
    pub fn set_loop_toggle(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.loop_toggle != show {
            self.loop_toggle = show;
            cx.notify();
        }
    }
    /// Whether the loop toggle is shown.
    pub fn loop_toggle(&self) -> bool {
        self.loop_toggle
    }
    /// Silently change the editable time bounds, for example to follow the song length.
    /// The loop range, locators and playhead are clamped into them. No event, no undo step.
    pub fn set_bounds(&mut self, range: Range<f64>, cx: &mut Context<Self>) {
        self.store
            .dispatch_now(SetRuler(RulerAction::SetBounds { range }), cx);
    }
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "time-ruler", Capabilities::empty(), window, cx);
        view.update(cx, |v, cx| {
            v.id = Some(id);
            v.path = Some(path.to_owned());
            v.sync_parts(window, cx);
        });
        id
    }
    fn sync_parts(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let model = self.store.state(cx);
        self.parts.retain(|part, _| match part {
            Part::Range => true,
            Part::Locator(id) => model.locators.contains_key(id),
        });
        for part in
            std::iter::once(Part::Range).chain(model.locators.keys().copied().map(Part::Locator))
        {
            self.parts.entry(part).or_insert_with(|| {
                let parent = cx.weak_entity();
                let entity = cx.new(|_| PartControl { parent, part });
                let key = match part {
                    Part::Range => format!("{path}/range"),
                    Part::Locator(id) => format!("{path}/locators/{}", id.0),
                };
                ActionBus::register(
                    &key,
                    &entity,
                    "ruler-part",
                    Capabilities::SET_VALUE,
                    window,
                    cx,
                );
                entity
            });
        }
    }

    pub fn set_axis(&mut self, axis: Axis, cx: &mut Context<Self>) {
        if self.axis != axis {
            self.axis = axis;
            cx.notify();
        }
    }

    /// The row's time window as the shared [`guiraffe_geometry::ViewTransform`] (x only).
    pub fn transform(&self) -> guiraffe_geometry::ViewTransform {
        self.axis.transform()
    }

    /// Show what `t` (a `Viewport`'s transform, shared by every row of a ruler stack and the
    /// content view) shows: time (x) only. A transform with no width keeps the row's own.
    /// Nothing repaints when it is unchanged.
    pub fn set_transform(&mut self, t: guiraffe_geometry::ViewTransform, cx: &mut Context<Self>) {
        let width = if t.size.0 > 0. {
            t.size.0
        } else {
            self.axis.width as f32
        };
        let mut axis = self.axis;
        if axis.set_from_transform_x(&guiraffe_geometry::ViewTransform {
            size: (width, t.size.1),
            ..t
        }) {
            self.set_axis(axis, cx);
        }
    }

    /// Set the host's time selection silently (no event). The L shortcut applies it as the
    /// loop; a row with the `time_selection` layer shows and edits it.
    pub fn set_selection(&mut self, range: Option<Range<f64>>, cx: &mut Context<Self>) {
        if self.selection != range {
            self.selection = range;
            if self.style.time_selection {
                cx.notify();
            }
        }
    }

    /// The time selection.
    pub fn selection(&self) -> Option<&Range<f64>> {
        self.selection.as_ref()
    }

    /// Apply a user's time selection edit and report it.
    fn commit_selection(
        &mut self,
        range: Option<Range<f64>>,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        if self.selection != range {
            self.selection = range.clone();
            cx.notify();
            cx.emit(TimeSelectionEvent { range, source });
        }
    }
    fn x(&self, position: guiraffe_gpui::Pixels) -> f64 {
        f64::from(f32::from(position - self.body.get().origin.x))
    }
    fn target(&self, x: f64, y: f64, model: &RulerModel) -> Target {
        if self.style.locators != LocatorLayer::Hidden
            && let Some((&id, _)) = model
                .locators
                .iter()
                .find(|(_, l)| (self.axis.x(l.time) - x).abs() <= 5.)
        {
            return Target::Locator(id);
        }
        if self.style.locators == LocatorLayer::Sections {
            let t = self.axis.t(x);
            if let Some(s) = self.sections.iter().find(|s| s.span.contains(&t)) {
                return Target::Locator(s.id);
            }
        }
        let near = |t: f64| (self.axis.x(t) - x).abs() <= 5.;
        match self.style.lane_at(y) {
            Some(RulerLane::Loop) => match &model.loop_range {
                Some(r) if near(r.start) => Target::Edge(r.end),
                Some(r) if near(r.end) => Target::Edge(r.start),
                Some(r) if r.contains(&self.axis.t(x)) => Target::Body(r.clone()),
                _ => Target::Empty,
            },
            Some(RulerLane::Selection) => match &self.selection {
                Some(r) if near(r.start) => Target::SelEdge(r.end),
                Some(r) if near(r.end) => Target::SelEdge(r.start),
                Some(r) if r.contains(&self.axis.t(x)) => Target::SelBody(r.clone()),
                _ => Target::SelEmpty,
            },
            None => Target::Seek,
        }
    }
    fn begin(
        &mut self,
        target: Target,
        x: f64,
        held: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        self.active = match target {
            Target::Locator(id) => Some(id),
            _ => None,
        };
        self.gesture = Some(Edit {
            target,
            start: x,
            current: x,
            held,
        });
        cx.notify();
    }

    fn commit(&mut self, action: RulerAction, source: Source, cx: &mut Context<Self>) -> Outcome {
        let before = self.store.state(cx);
        let mut next = (*before).clone();
        let Some(change) = next.apply(action.clone()) else {
            return Outcome::EMPTY;
        };
        let (undo, redo) = if action.undoable() {
            (next.diff(&before), before.diff(&next))
        } else {
            Default::default()
        };
        self.store.dispatch_now(Commit(action, source), cx);
        if let RulerChange::Seek(time) = change {
            // The store may already hold this time while the live playhead has moved on.
            self.playhead.set(time);
        }
        let result = Outcome(Value::from(change.clone()));
        cx.emit(RulerEvent {
            change,
            source,
            undo,
            redo,
        });
        result
    }
    /// One pointer step on the ruler (positions local to it). Left: seek, set or move the
    /// range, or move a locator; right on a locator: its context menu.
    fn step(view: &Entity<Self>, step: GestureStep<()>, window: &mut Window, cx: &mut App) {
        let origin = view.read(cx).gestures.bounds().origin;
        match step {
            GestureStep::Press(p) => view.update(cx, |v, cx| {
                let x = f64::from(f32::from(p.position.x));
                let y = f64::from(f32::from(p.position.y));
                let model = v.store.state(cx);
                // A label reaches past its line: the hovered label wins.
                let target = match v.hover_label {
                    Some(id) => Target::Locator(id),
                    None => v.target(x, y, &model),
                };
                let at = origin + p.position;
                match (p.button, target) {
                    (MouseButton::Left, Target::Locator(id)) if p.click_count == 2 => {
                        v.locator_gesture(id, LocatorGesture::DoubleClick, at, cx)
                    }
                    (MouseButton::Left, target) => v.begin(target, x, p.modifiers, window, cx),
                    (MouseButton::Right, Target::Locator(id)) => {
                        v.locator_gesture(id, LocatorGesture::ContextMenu, at, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }),
            GestureStep::Begin(d) | GestureStep::Update(d) => view.update(cx, |v, cx| {
                if let Some(g) = &mut v.gesture {
                    g.current = f64::from(f32::from(d.position.x));
                    g.held = d.modifiers;
                    cx.notify();
                }
            }),
            GestureStep::End(GestureDrag {
                position,
                modifiers,
                ..
            })
            | GestureStep::Click(Click {
                position,
                modifiers,
                ..
            }) => {
                let action = view.update(cx, |v, cx| {
                    let mut g = v.gesture.take()?;
                    g.current = f64::from(f32::from(position.x));
                    g.held = modifiers;
                    cx.notify();
                    g.action(v.axis, &v.store.state(cx), v.style.seek, &|t, held| {
                        v.snap_time(t, held)
                    })
                });
                match action {
                    Some(Gesture::Ruler(a)) => Self::route(view, a, Source::Pointer, window, cx),
                    Some(Gesture::Selection(range)) => {
                        view.update(cx, |v, cx| v.commit_selection(range, Source::Pointer, cx))
                    }
                    None => {}
                }
            }
            GestureStep::Cancel(_) => view.update(cx, |v, cx| {
                if v.gesture.take().is_some() {
                    cx.notify();
                }
            }),
            GestureStep::None => {}
            // A press that never became a drag: nothing to undo.
            GestureStep::PressCancel(_) => {}
        }
    }

    /// The pointer entered or left a locator's label (or section block).
    fn hover_section(&mut self, id: LocatorId, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(id)
        } else {
            self.hover_label.filter(|h| *h != id)
        };
        if self.hover_label != next {
            self.hover_label = next;
            cx.notify();
        }
    }

    /// Report a pointer gesture on a locator, making it the active one.
    fn locator_gesture(
        &mut self,
        id: LocatorId,
        gesture: LocatorGesture,
        position: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.gesture = None;
        self.active = Some(id);
        cx.notify();
        cx.emit(LocatorEvent {
            id,
            gesture,
            position,
            source: Source::Pointer,
        });
    }
    /// The locator under `x`, if any.
    fn locator_at(&self, x: f64, model: &RulerModel) -> Option<LocatorId> {
        if self.style.locators == LocatorLayer::Hidden {
            return None;
        }
        model
            .locators
            .iter()
            .find(|(_, l)| (self.axis.x(l.time) - x).abs() <= 5.)
            .map(|(&id, _)| id)
    }
    fn route(
        view: &Entity<Self>,
        action: RulerAction,
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = view.read(cx).id {
            let _ = ActionBus::dispatch_batch(id, &[action.to_action()], source, window, cx);
        } else {
            view.update(cx, |v, cx| v.commit(action, source, cx));
        }
    }
}
impl Drive for TimeRuler {
    type Action = RulerAction;
    type Output = Outcome;
    fn decode(a: &Action) -> Result<RulerAction, ActionError> {
        RulerAction::decode(a)
    }
    fn apply(
        &mut self,
        a: RulerAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        Ok(self.commit(a, ActionBus::current_source(cx).unwrap_or(Source::Host), cx))
    }
}
impl Observe for TimeRuler {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let m = self.store.state(cx);
        ControlSnapshot {
            value: Some(RulerChange::Range(m.loop_range.clone()).into()),
            checked: Some(m.loop_enabled),
            ..Default::default()
        }
    }
}

impl Render for TimeRuler {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_parts(window, cx);
        let theme = GuiraffeTheme::global(cx).clone();
        let mut style = SelectionStyle::themed(&theme);
        let m = self.selected.get(cx);
        if !m.loop_enabled {
            let neutral = theme.surfaces().dimmed.to_hsla();
            style.fill = guiraffe_gpui::Hsla {
                a: style.fill.a,
                ..neutral
            };
        }
        let axis = self.axis;
        let layers = self.style;
        let preview = self
            .gesture
            .as_ref()
            .and_then(|g| g.action(axis, m, layers.seek, &|t, held| self.snap_time(t, held)));
        let format = m.format;
        let at = m.playhead;
        if at.to_bits() != self.synced_playhead.to_bits() {
            // A seek through the store: the live playhead follows.
            self.synced_playhead = at;
            self.playhead.set(at);
        }
        self.ticks.update(cx, |ticks, cx| {
            if ticks.axis != axis
                || ticks.format != format
                || ticks.theme != theme
                || ticks.ticks != layers.ticks
                || ticks.numbers != layers.numbers
            {
                ticks.axis = axis;
                ticks.format = format;
                ticks.theme = theme.clone();
                ticks.ticks = layers.ticks;
                ticks.numbers = layers.numbers;
                cx.notify();
            }
        });
        let playhead_color = style.border;
        self.playhead_view.update(cx, |v, cx| {
            let changed = {
                let p = v.painter();
                p.axis != axis || p.color != playhead_color
            };
            if changed {
                v.update(
                    |p| {
                        p.axis = axis;
                        p.color = playhead_color;
                    },
                    cx,
                );
            }
        });
        let m = self.selected.get(cx);
        let range = match &preview {
            _ if !layers.loop_range => None,
            Some(Gesture::Ruler(RulerAction::SetRange { range })) => {
                m.normalized_range(range.clone())
            }
            _ => m.loop_range.clone(),
        };
        let selection = match &preview {
            _ if !layers.time_selection => None,
            Some(Gesture::Selection(range)) => range.clone(),
            _ => self.selection.clone(),
        };
        let body = self.body.clone();
        let owner = cx.entity_id();
        let mut root = div()
            .id("time-ruler")
            .test_support()
            .debug_selector(|| "time-ruler".into())
            .relative()
            .w_full()
            .h(px(layers.height))
            .overflow_hidden()
            .role(guiraffe_gpui::Role::Group)
            .aria_label(match (layers.loop_range, layers.locators) {
                (true, LocatorLayer::Hidden) => "Loop range",
                (false, LocatorLayer::Sections) => "Sections",
                (false, LocatorLayer::Markers) => "Locators",
                (false, LocatorLayer::Hidden) => "Time ruler",
                (true, _) => "Loop range and locators",
            })
            .track_focus(&self.focus.clone().tab_stop(true))
            .bg(theme.surfaces().body.to_hsla())
            .text_color(theme.surfaces().text.to_hsla())
            .text_size(px(11.))
            .when(layers.ticks || layers.numbers, |el| {
                el.child(
                    self.ticks.clone().cached(
                        guiraffe_gpui::StyleRefinement::default()
                            .absolute()
                            .size_full(),
                    ),
                )
            })
            .child(
                canvas(
                    move |b, _, cx| crate::measure::record(&body, b, cx, owner),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .gestures(&self.gestures)
            .on_mouse_move(cx.listener(|v, e: &guiraffe_gpui::MouseMoveEvent, _, cx| {
                let x = v.x(e.position.x);
                let near = v.locator_at(x, &v.store.state(cx));
                if v.hover_line != near {
                    v.hover_line = near;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| {
                if !*hovered && (v.hover_line.is_some() || v.hover_label.is_some()) {
                    v.hover_line = None;
                    v.hover_label = None;
                    cx.notify();
                }
            }))
            .on_key_down({
                let view = cx.weak_entity();
                move |e: &guiraffe_gpui::KeyDownEvent, window, cx| {
                    let Some(v) = view.upgrade() else { return };
                    let this = v.read(cx);
                    let m = this.store.state(cx);
                    if e.keystroke.modifiers != Default::default() {
                        return;
                    }
                    let layers = this.style;
                    let locators = layers.locators != LocatorLayer::Hidden;
                    if locators && matches!(e.keystroke.key.as_str(), "up" | "down") {
                        use std::ops::Bound::{Excluded, Unbounded};
                        let next = match (e.keystroke.key.as_str(), this.active) {
                            ("up", Some(id)) => m
                                .locators
                                .range((Unbounded, Excluded(id)))
                                .next_back()
                                .or_else(|| m.locators.last_key_value()),
                            ("down", Some(id)) => m
                                .locators
                                .range((Excluded(id), Unbounded))
                                .next()
                                .or_else(|| m.locators.first_key_value()),
                            _ => m.locators.first_key_value(),
                        };
                        if let Some((&id, _)) = next {
                            v.update(cx, |v, cx| {
                                v.active = Some(id);
                                cx.notify();
                            });
                            cx.stop_propagation();
                        }
                        return;
                    }
                    let action = match e.keystroke.key.as_str() {
                        "l" if layers.loop_range => this
                            .selection
                            .clone()
                            .map(|range| RulerAction::SetRange { range }),
                        key @ ("left" | "right") if locators => this.active.and_then(|id| {
                            let l = m.locators.get(&id)?;
                            let step = match m.format {
                                crate::TimeFormat::Musical { ticks_per_beat, .. } => {
                                    1. / f64::from(ticks_per_beat.max(1))
                                }
                                crate::TimeFormat::Frames(fps) if fps > 0. => 1. / fps,
                                _ => axis.tick_step(18., m.format),
                            };
                            Some(RulerAction::MoveLocator {
                                id,
                                time: l.time + if key == "left" { -step } else { step },
                            })
                        }),
                        _ => None,
                    };
                    if let Some(a) = action {
                        Self::route(&v, a, Source::Keyboard, window, cx);
                        cx.stop_propagation();
                    }
                }
            });
        // The range shadings, each in its lane.
        let loop_lane = layers.lane_span(RulerLane::Loop);
        let selection_lane = layers.lane_span(RulerLane::Selection);
        let selection_fill = theme
            .state(
                guiraffe_core::StateKind::Selected,
                guiraffe_core::Variant::Light,
                None,
            )
            .background
            .to_hsla();
        let shades = [
            range.clone().map(|r| (r, loop_lane, style.fill)),
            selection
                .clone()
                .map(|r| (r, selection_lane, selection_fill)),
        ];
        if shades.iter().any(Option::is_some) {
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        for (r, (top, height), color) in shades.iter().flatten() {
                            let left = axis.x(r.start).max(0.);
                            let right = axis.x(r.end).min(axis.width);
                            if right <= left {
                                continue;
                            }
                            w.paint_quad(guiraffe_gpui::fill(
                                guiraffe_gpui::Bounds::new(
                                    guiraffe_gpui::point(
                                        b.origin.x + px(left as f32),
                                        b.origin.y + px(*top),
                                    ),
                                    guiraffe_gpui::size(px((right - left) as f32), px(*height)),
                                ),
                                *color,
                            ));
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        if let Some(r) = &selection {
            let (top, height) = selection_lane;
            for edge in [axis.x(r.start) as f32, axis.x(r.end) as f32] {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(edge - 1.))
                        .top(px(top))
                        .w(px(2.))
                        .h(px(height))
                        .bg(style.border)
                        .cursor(guiraffe_gpui::CursorStyle::ResizeLeftRight),
                );
            }
        }
        if let Some(r) = range {
            let x = axis.x(r.start) as f32;

            let (top, height) = loop_lane;
            for edge in [x, axis.x(r.end) as f32] {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(edge - 2.))
                        .top(px(top))
                        .w(px(4.))
                        .h(px(height))
                        .bg(style.border)
                        .cursor(guiraffe_gpui::CursorStyle::ResizeLeftRight),
                );
            }
        }
        let moved = match preview {
            Some(Gesture::Ruler(RulerAction::MoveLocator { id, time })) => {
                m.time(time).map(|t| (id, t))
            }
            _ => None,
        };
        let colors = |c: Option<guiraffe_core::ColorName>| match c {
            Some(c) => (
                crate::plot::Ink::Color(c)
                    .resolve(&theme, theme.surfaces().body)
                    .to_hsla(),
                guiraffe_core::readable_shade(
                    c,
                    theme.resolve_ctx().filled_shade(),
                    theme.surfaces().body,
                    4.5,
                )
                .to_hsla(),
            ),
            None => (style.border, theme.surfaces().text.to_hsla()),
        };
        if layers.locators == LocatorLayer::Sections {
            let mut sections = std::mem::take(&mut self.sections);
            sections_into(&m.locators, &m.bounds, moved, &mut sections);
            for (k, section) in sections.iter().enumerate() {
                let Some(l) = m.locators.get(&section.id) else {
                    continue;
                };
                let id = section.id;
                let (x0, x1) = (axis.x(section.span.start), axis.x(section.span.end));
                if x1 < 0. || x0 > axis.width {
                    continue;
                }
                let (line, text) = colors(l.color);
                let fill = if k % 2 == 0 {
                    theme.surfaces().hover.to_hsla()
                } else {
                    theme.surfaces().body.to_hsla()
                };
                root = root.child(
                    div()
                        .id(("ruler-section", id.0))
                        .debug_selector(move || format!("ruler-section-{}", id.0))
                        .cursor(guiraffe_gpui::CursorStyle::OpenHand)
                        .on_hover(cx.listener(move |v, hovered: &bool, _, cx| {
                            v.hover_section(id, *hovered, cx)
                        }))
                        .absolute()
                        .left(px(x0 as f32))
                        .w(px((x1 - x0).max(1.) as f32))
                        .top_0()
                        .h_full()
                        .overflow_hidden()
                        .bg(if self.active == Some(id) {
                            style.fill
                        } else {
                            fill
                        })
                        .border_l_2()
                        .border_color(line)
                        .px_1()
                        .text_color(text)
                        .child(l.name.clone()),
                );
            }
            self.sections = sections;
        }
        if layers.locators == LocatorLayer::Markers {
            for (id, l) in m.locators.iter() {
                let time = match preview {
                    Some(Gesture::Ruler(RulerAction::MoveLocator { id: active, time }))
                        if active == *id =>
                    {
                        m.time(time).unwrap_or(l.time)
                    }
                    _ => l.time,
                };
                let id = *id;
                let (line, text) = match l.color {
                    Some(c) => (
                        crate::plot::Ink::Color(c)
                            .resolve(&theme, theme.surfaces().body)
                            .to_hsla(),
                        guiraffe_core::readable_shade(
                            c,
                            theme.resolve_ctx().filled_shade(),
                            theme.surfaces().body,
                            4.5,
                        )
                        .to_hsla(),
                    ),
                    None => (style.border, theme.surfaces().text.to_hsla()),
                };
                root = root.child(
                    div()
                        .id(("ruler-locator", id.0))
                        .debug_selector(move || format!("ruler-locator-{}", id.0))
                        .cursor(guiraffe_gpui::CursorStyle::OpenHand)
                        .when(self.active == Some(id), |el| el.bg(style.fill))
                        .on_hover(cx.listener(move |v, hovered: &bool, _, cx| {
                            v.hover_section(id, *hovered, cx)
                        }))
                        .absolute()
                        .left(px(axis.x(time) as f32))
                        .bottom_0()
                        .border_l_1()
                        .border_color(line)
                        .text_color(text)
                        .child(l.name.clone()),
                );
            }
        }
        if layers.playhead {
            root = root.child(
                paint_view(&self.playhead_view)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );
        }
        if self.loop_toggle && layers.loop_range {
            let on = m.loop_enabled;
            let selected = theme.state(
                guiraffe_core::StateKind::Selected,
                guiraffe_core::Variant::Filled,
                None,
            );
            let (bg, fg) = if on {
                (selected.background.to_hsla(), selected.foreground.to_hsla())
            } else {
                (
                    theme.surfaces().body.to_hsla(),
                    theme.surfaces().dimmed.to_hsla(),
                )
            };
            let hover = theme.surfaces().hover.to_hsla();
            root = root.child(
                div()
                    .id("ruler-loop-toggle")
                    .debug_selector(|| "ruler-loop-toggle".into())
                    .role(guiraffe_gpui::Role::Button)
                    .aria_label("Loop")
                    .aria_toggled(if on {
                        guiraffe_gpui::Toggled::True
                    } else {
                        guiraffe_gpui::Toggled::False
                    })
                    .absolute()
                    .right_0()
                    .top_0()
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_color(theme.surfaces().border.to_hsla())
                    .bg(bg)
                    .when(!on, |el| el.hover(move |s| s.bg(hover)))
                    .text_color(fg)
                    .cursor(guiraffe_gpui::CursorStyle::PointingHand)
                    .child(
                        guiraffe_components::icon::Icon::empty()
                            .path("icons/repeat.svg")
                            .size(px(14.)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click({
                        let view = cx.weak_entity();
                        move |_: &guiraffe_gpui::ClickEvent, w, cx| {
                            if let Some(v) = view.upgrade() {
                                Self::route(&v, RulerAction::ToggleLoop, Source::Pointer, w, cx);
                            }
                        }
                    }),
            );
        }

        guiraffe_core::focus_ring(
            root,
            guiraffe_core::ring_visible(&self.focus, window),
            px(0.),
            theme
                .state(
                    guiraffe_core::StateKind::FocusRing,
                    guiraffe_core::Variant::Light,
                    None,
                )
                .border,
        )
    }
}
