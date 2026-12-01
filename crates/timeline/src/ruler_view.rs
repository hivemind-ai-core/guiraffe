//! A beat- or second-based loop and locator editor.
use crate::{
    Axis, PlotSurface, SelectionStyle,
    ruler_model::{Commit, LocatorId, RulerAction, RulerChange, RulerModel, SetRuler},
};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Render,
    TestSupportExt, Window, canvas, div, prelude::*, px,
};
use guiraffe_components::gesture::{Click, Drag as GestureDrag, GestureExt, GestureStep, Gestures};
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
    pub position: gpui_kit::Point<gpui_kit::Pixels>,
    pub source: Source,
}

#[derive(Clone)]
enum Target {
    Empty,
    Edge(f64),
    Body(Range<f64>),
    Locator(LocatorId),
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
    /// The action the gesture commits; `snap` snaps a time (with the held modifiers).
    fn action(
        &self,
        axis: Axis,
        model: &RulerModel,
        snap: &dyn Fn(f64, &Modifiers) -> f64,
    ) -> RulerAction {
        let snap = |t| snap(t, &self.held);
        let t = snap(axis.t(self.current));
        if (self.current - self.start).abs() < 3. {
            let seek = match self.target {
                Target::Locator(id) => model.locators.get(&id).map(|l| l.time).unwrap_or(t),
                _ => t,
            };
            return RulerAction::Seek(seek);
        }
        match &self.target {
            Target::Empty => RulerAction::SetRange {
                range: snap(axis.t(self.start))..t,
            },
            Target::Edge(other) => RulerAction::SetRange { range: *other..t },
            Target::Body(range) => {
                // The range keeps its length; its start snaps.
                let moved = range.start + axis.t(self.current) - axis.t(self.start);
                let offset = (snap(moved) - range.start).clamp(
                    model.bounds.start - range.start,
                    model.bounds.end - range.end,
                );
                RulerAction::SetRange {
                    range: range.start + offset..range.end + offset,
                }
            }
            Target::Locator(id) => RulerAction::MoveLocator {
                id: *id,
                time: model.locators.get(id).map_or(t, |l| {
                    snap(l.time + (self.current - self.start) * axis.scale)
                }),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Range,
    Locator(LocatorId),
}

struct PartControl {
    parent: gpui_kit::WeakEntity<TimeRuler>,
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
}
impl Render for TickStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        PlotSurface::timeline(self.axis, self.format).element(self.theme.clone(), true, 24., 0.)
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
    overlay_commands: std::rc::Rc<std::cell::RefCell<Vec<crate::plot::Primitive>>>,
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
impl Focusable for TimeRuler {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TimeRuler {
    pub fn new(store: Store<RulerModel>, axis: Axis, cx: &mut App) -> Entity<Self> {
        let format = store.state(cx).format;
        let theme = GuiraffeTheme::global(cx).clone();
        let ticks = cx.new(|_| TickStrip {
            axis,
            format,
            theme,
        });
        cx.new(|cx| Self {
            ticks,
            overlay_commands: std::rc::Rc::new(std::cell::RefCell::new(Vec::with_capacity(2))),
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
    /// The host's time selection, used by the L shortcut.
    pub fn set_selection(&mut self, range: Option<Range<f64>>) {
        self.selection = range;
    }
    fn x(&self, position: gpui_kit::Pixels) -> f64 {
        f64::from(f32::from(position - self.body.get().origin.x))
    }
    fn target(&self, x: f64, model: &RulerModel) -> Target {
        if let Some((&id, _)) = model
            .locators
            .iter()
            .find(|(_, l)| (self.axis.x(l.time) - x).abs() <= 5.)
        {
            return Target::Locator(id);
        }
        if let Some(r) = &model.loop_range {
            if (self.axis.x(r.start) - x).abs() <= 5. {
                return Target::Edge(r.end);
            }
            if (self.axis.x(r.end) - x).abs() <= 5. {
                return Target::Edge(r.start);
            }
            if r.contains(&self.axis.t(x)) {
                return Target::Body(r.clone());
            }
        }
        Target::Empty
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
                let model = v.store.state(cx);
                // A label reaches past its line: the hovered label wins.
                let target = match v.hover_label {
                    Some(id) => Target::Locator(id),
                    None => v.target(x, &model),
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
                    Some(g.action(v.axis, &v.store.state(cx), &|t, held| v.snap_time(t, held)))
                });
                if let Some(a) = action {
                    Self::route(view, a, Source::Pointer, window, cx);
                }
            }
            GestureStep::Cancel(_) => view.update(cx, |v, cx| {
                if v.gesture.take().is_some() {
                    cx.notify();
                }
            }),
            GestureStep::None => {}
        }
    }

    /// Report a pointer gesture on a locator, making it the active one.
    fn locator_gesture(
        &mut self,
        id: LocatorId,
        gesture: LocatorGesture,
        position: gpui_kit::Point<gpui_kit::Pixels>,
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
        match self.target(x, model) {
            Target::Locator(id) => Some(id),
            _ => None,
        }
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
            style.fill = gpui_kit::Hsla {
                a: style.fill.a,
                ..neutral
            };
        }
        let axis = self.axis;
        let preview = self
            .gesture
            .as_ref()
            .map(|g| g.action(axis, m, &|t, held| self.snap_time(t, held)));
        let format = m.format;
        self.ticks.update(cx, |ticks, cx| {
            if ticks.axis != axis || ticks.format != format || ticks.theme != theme {
                ticks.axis = axis;
                ticks.format = format;
                ticks.theme = theme.clone();
                cx.notify();
            }
        });
        let m = self.selected.get(cx);
        let range = match &preview {
            Some(RulerAction::SetRange { range }) => m.normalized_range(range.clone()),
            _ => m.loop_range.clone(),
        };
        let body = self.body.clone();
        let owner = cx.entity_id();
        let mut root = div()
            .id("time-ruler")
            .test_support()
            .debug_selector(|| "time-ruler".into())
            .relative()
            .w_full()
            .h(px(24.))
            .overflow_hidden()
            .role(gpui_kit::Role::Group)
            .aria_label("Loop range and locators")
            .track_focus(&self.focus.clone().tab_stop(true))
            .bg(theme.surfaces().body.to_hsla())
            .text_color(theme.surfaces().text.to_hsla())
            .text_size(px(11.))
            .child(
                self.ticks
                    .clone()
                    .cached(gpui_kit::StyleRefinement::default().absolute().size_full()),
            )
            .child(
                canvas(
                    move |b, _, cx| crate::measure::record(&body, b, cx, owner),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .gestures(&self.gestures)
            .on_mouse_move(cx.listener(|v, e: &gpui_kit::MouseMoveEvent, _, cx| {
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
                move |e: &gpui_kit::KeyDownEvent, window, cx| {
                    let Some(v) = view.upgrade() else { return };
                    let this = v.read(cx);
                    let m = this.store.state(cx);
                    if e.keystroke.modifiers != Default::default() {
                        return;
                    }
                    if matches!(e.keystroke.key.as_str(), "up" | "down") {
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
                        "l" => this
                            .selection
                            .clone()
                            .map(|range| RulerAction::SetRange { range }),
                        key @ ("left" | "right") => this.active.and_then(|id| {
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
        let overlay = RulerOverlay {
            range: range.clone(),
            playhead: m.playhead,
        };
        let commands = self.overlay_commands.clone();
        root = root.child(
            canvas(
                move |b, _, _| {
                    let mut commands = commands.borrow_mut();
                    commands.clear();
                    crate::Layer::prepaint(
                        &overlay,
                        &crate::plot::PlotContext {
                            x: axis,
                            y: None,
                            height: f64::from(f32::from(b.size.height)),
                            row_height: 0.,
                            row_offset: 0.,
                            header: true,
                        },
                        &mut commands,
                    );
                    drop(commands);
                },
                {
                    let commands = self.overlay_commands.clone();
                    move |b, _, w, _| {
                        for command in commands.borrow().iter() {
                            use crate::plot::Primitive;
                            let (x, width, color) = match command {
                                Primitive::Rect { x, w, .. } => (*x, *w, style.fill),
                                Primitive::Line { from, .. } => (from.0, 1., style.border),
                                Primitive::Text { .. } | Primitive::Handle { .. } => continue,
                            };
                            let bounds = gpui_kit::Bounds::new(
                                gpui_kit::point(b.origin.x + px(x as f32), b.origin.y),
                                gpui_kit::size(px(width as f32), b.size.height),
                            );
                            w.paint_quad(gpui_kit::fill(bounds, color));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        if let Some(r) = range {
            let x = axis.x(r.start) as f32;

            for edge in [x, axis.x(r.end) as f32] {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(edge - 2.))
                        .w(px(4.))
                        .h_full()
                        .bg(style.border)
                        .cursor(gpui_kit::CursorStyle::ResizeLeftRight),
                );
            }
        }
        for (id, l) in m.locators.iter() {
            let time = match preview {
                Some(RulerAction::MoveLocator { id: active, time }) if active == *id => {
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
                    .cursor(gpui_kit::CursorStyle::OpenHand)
                    .when(self.active == Some(id), |el| el.bg(style.fill))
                    .on_hover(cx.listener(move |v, hovered: &bool, _, cx| {
                        let next = if *hovered {
                            Some(id)
                        } else {
                            v.hover_label.filter(|h| *h != id)
                        };
                        if v.hover_label != next {
                            v.hover_label = next;
                            cx.notify();
                        }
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
        if self.loop_toggle {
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
                    .role(gpui_kit::Role::Button)
                    .aria_label("Loop")
                    .aria_toggled(if on {
                        gpui_kit::Toggled::True
                    } else {
                        gpui_kit::Toggled::False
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
                    .cursor(gpui_kit::CursorStyle::PointingHand)
                    .child(
                        gpui_kit::component::Icon::empty()
                            .path("icons/repeat.svg")
                            .size(px(14.)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click({
                        let view = cx.weak_entity();
                        move |_: &gpui_kit::ClickEvent, w, cx| {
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
