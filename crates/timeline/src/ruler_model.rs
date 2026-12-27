//! Shared loop and locator state. Time values use the model's axis units.
use crate::live_playhead::LastSeek;
use crate::{TimeFormat, channels::snap_time};
use guiraffe_core::{
    ColorName,
    protocol::{Action, ActionError},
    widget_value::Value,
};
use guiraffe_gpui::{App, SharedString};
use guiraffe_state::{Event, Fx, HistoryLimits, Store};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocatorId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub struct Locator {
    pub name: SharedString,
    pub time: f64,
    /// The marker's palette colour (`None`: the ruler's accent).
    pub color: Option<ColorName>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RulerModel {
    pub bounds: Range<f64>,
    pub format: TimeFormat,
    pub loop_range: Option<Range<f64>>,
    pub loop_enabled: bool,
    playhead: LastSeek,
    pub locators: Arc<BTreeMap<LocatorId, Locator>>,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RulerAction {
    /// Change the editable time bounds. The loop range, locators and playhead are clamped
    /// into the new bounds; a loop range that collapses is cleared.
    SetBounds {
        range: Range<f64>,
    },
    SetRange {
        range: Range<f64>,
    },
    ClearRange,
    ToggleLoop,
    AddLocator {
        id: LocatorId,
        name: SharedString,
        time: f64,
    },
    MoveLocator {
        id: LocatorId,
        time: f64,
    },
    RemoveLocator {
        id: LocatorId,
    },
    RenameLocator {
        id: LocatorId,
        name: SharedString,
    },
    RecolorLocator {
        id: LocatorId,
        color: Option<ColorName>,
    },
    Seek(f64),
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RulerChange {
    Bounds(Range<f64>),
    Range(Option<Range<f64>>),
    Enabled(bool),
    Locator(LocatorId, Option<Locator>),
    Seek(f64),
}

impl RulerModel {
    pub fn new(bounds: Range<f64>, format: TimeFormat) -> Self {
        let bounds =
            if bounds.start.is_finite() && bounds.end.is_finite() && bounds.end > bounds.start {
                bounds
            } else {
                0.0..1.0
            };
        Self {
            playhead: LastSeek::start(bounds.start),
            bounds,
            format,
            loop_range: None,
            loop_enabled: false,
            locators: Arc::default(),
        }
    }

    pub(crate) fn last_seek(&self) -> LastSeek {
        self.playhead
    }

    /// Where the last seek put the playhead. During playback a view's live position moves on
    /// from it ([`TimeRuler::playhead_cell`](crate::TimeRuler::playhead_cell)).
    pub fn playhead(&self) -> f64 {
        self.playhead.time()
    }

    /// Move the playhead, snapped to the format and clamped into the bounds. A seek even when
    /// it is at `time` already: a live playhead that moved on comes back.
    pub fn set_playhead(&mut self, time: f64) {
        self.apply(RulerAction::Seek(time));
    }

    /// Equal in everything but the playhead, which a view paints from its live cell.
    pub(crate) fn same_but_playhead(&self, other: &Self) -> bool {
        self.bounds == other.bounds
            && self.format == other.format
            && self.loop_range == other.loop_range
            && self.loop_enabled == other.loop_enabled
            && self.locators == other.locators
    }

    pub(crate) fn time(&self, t: f64) -> Option<f64> {
        if !t.is_finite()
            || !self.bounds.start.is_finite()
            || !self.bounds.end.is_finite()
            || self.bounds.is_empty()
        {
            return None;
        }
        let t = t.clamp(self.bounds.start, self.bounds.end);
        let resolution = match self.format {
            TimeFormat::Frames(fps) if fps.is_finite() && fps > 0. => Some(fps),
            TimeFormat::Musical { ticks_per_beat, .. } => Some(f64::from(ticks_per_beat.max(1))),
            _ => None,
        };
        if let Some(resolution) = resolution {
            let first = (self.bounds.start * resolution).ceil() / resolution;
            let last = (self.bounds.end * resolution).floor() / resolution;
            if first > last || !first.is_finite() || !last.is_finite() {
                return None;
            }
            Some(snap_time(t, self.format).clamp(first, last))
        } else {
            Some(t)
        }
    }

    pub(crate) fn normalized_range(&self, range: Range<f64>) -> Option<Range<f64>> {
        let (a, b) = (self.time(range.start)?, self.time(range.end)?);
        (a != b).then_some(a.min(b)..a.max(b))
    }

    pub fn apply(&mut self, action: RulerAction) -> Option<RulerChange> {
        use RulerAction::*;
        match action {
            SetBounds { range } => {
                if !(range.start.is_finite() && range.end.is_finite() && range.end > range.start)
                    || range == self.bounds
                {
                    return None;
                }
                let previous = std::mem::replace(&mut self.bounds, range);
                // Bounds too narrow for a single tick or frame hold no time.
                let Some(start) = self.time(self.bounds.start) else {
                    self.bounds = previous;
                    return None;
                };
                self.loop_range = self
                    .loop_range
                    .take()
                    .and_then(|r| self.normalized_range(r));
                self.playhead
                    .clamp_to(self.time(self.playhead.time()).unwrap_or(start));
                let clamped: Vec<_> = self
                    .locators
                    .iter()
                    .filter_map(|(id, l)| {
                        let time = self.time(l.time).unwrap_or(start);
                        (time != l.time).then_some((*id, time))
                    })
                    .collect();
                if !clamped.is_empty() {
                    let locators = Arc::make_mut(&mut self.locators);
                    for (id, time) in clamped {
                        if let Some(l) = locators.get_mut(&id) {
                            l.time = time;
                        }
                    }
                }
                Some(RulerChange::Bounds(self.bounds.clone()))
            }
            SetRange { range } => {
                let range = self.normalized_range(range)?;
                if self.loop_range.as_ref() == Some(&range) {
                    return None;
                }
                self.loop_range = Some(range);
                Some(RulerChange::Range(self.loop_range.clone()))
            }
            ClearRange => {
                self.loop_range.take()?;
                Some(RulerChange::Range(None))
            }
            ToggleLoop => {
                self.loop_enabled = !self.loop_enabled;
                Some(RulerChange::Enabled(self.loop_enabled))
            }
            Seek(t) => {
                let time = self.time(t)?;
                self.playhead.seek(time);
                Some(RulerChange::Seek(time))
            }
            AddLocator { id, name, time } => {
                let time = self.time(time)?;
                if self.locators.contains_key(&id) {
                    return None;
                }
                let locator = Locator {
                    name,
                    time,
                    color: None,
                };
                Arc::make_mut(&mut self.locators).insert(id, locator.clone());
                Some(RulerChange::Locator(id, Some(locator)))
            }
            MoveLocator { id, time } => {
                let time = self.time(time)?;
                if self.locators.get(&id)?.time == time {
                    return None;
                }
                let locator = Arc::make_mut(&mut self.locators).get_mut(&id)?;
                locator.time = time;
                Some(RulerChange::Locator(id, Some(locator.clone())))
            }
            RemoveLocator { id } => {
                self.locators.get(&id)?;
                Arc::make_mut(&mut self.locators).remove(&id);
                Some(RulerChange::Locator(id, None))
            }
            RenameLocator { id, name } => {
                if self.locators.get(&id)?.name == name {
                    return None;
                }
                let locator = Arc::make_mut(&mut self.locators).get_mut(&id)?;
                locator.name = name;
                Some(RulerChange::Locator(id, Some(locator.clone())))
            }
            RecolorLocator { id, color } => {
                if self.locators.get(&id)?.color == color {
                    return None;
                }
                let locator = Arc::make_mut(&mut self.locators).get_mut(&id)?;
                locator.color = color;
                Some(RulerChange::Locator(id, Some(locator.clone())))
            }
        }
    }

    /// The actions that turn this model's bounds, loop and locators into `target`'s,
    /// applied in order. A host that owns the undo history records `after.diff(&before)` as
    /// the undo step and `before.diff(&after)` as the redo step (see [`RulerEvent`]).
    /// The playhead is not part of the diff.
    ///
    /// [`RulerEvent`]: crate::RulerEvent
    pub fn diff(&self, target: &RulerModel) -> Vec<RulerAction> {
        use RulerAction::*;
        let mut out = Vec::new();
        if self.bounds != target.bounds {
            out.push(SetBounds {
                range: target.bounds.clone(),
            });
        }
        if self.loop_range != target.loop_range {
            out.push(match &target.loop_range {
                Some(range) => SetRange {
                    range: range.clone(),
                },
                None => ClearRange,
            });
        }
        if self.loop_enabled != target.loop_enabled {
            out.push(ToggleLoop);
        }
        if !Arc::ptr_eq(&self.locators, &target.locators) {
            for id in self.locators.keys() {
                if !target.locators.contains_key(id) {
                    out.push(RemoveLocator { id: *id });
                }
            }
            for (&id, to) in target.locators.iter() {
                let Some(from) = self.locators.get(&id) else {
                    out.push(AddLocator {
                        id,
                        name: to.name.clone(),
                        time: to.time,
                    });
                    if to.color.is_some() {
                        out.push(RecolorLocator {
                            id,
                            color: to.color,
                        });
                    }
                    continue;
                };
                if from.time != to.time {
                    out.push(MoveLocator { id, time: to.time });
                }
                if from.name != to.name {
                    out.push(RenameLocator {
                        id,
                        name: to.name.clone(),
                    });
                }
                if from.color != to.color {
                    out.push(RecolorLocator {
                        id,
                        color: to.color,
                    });
                }
            }
        }
        out
    }
}

fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Record(Arc::new(
        fields.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    ))
}

/// Bus action names and payload shapes. Times are finite numbers, names are strings,
/// and IDs are decimal strings representing unsigned 64-bit integers.
pub mod action_names {
    /// `{start, end}`
    pub const SET_BOUNDS: &str = "set_bounds";
    /// `{start, end}`
    pub const SET_RANGE: &str = "set_range";
    /// `null`
    pub const CLEAR_RANGE: &str = "clear_range";
    /// `null`
    pub const TOGGLE_LOOP: &str = "toggle_loop";
    /// `{id, name, time}`
    pub const ADD_LOCATOR: &str = "add_locator";
    /// `{id, time}`
    pub const MOVE_LOCATOR: &str = "move_locator";
    /// `{id}`
    pub const REMOVE_LOCATOR: &str = "remove_locator";
    /// `{id, name}`
    pub const RENAME_LOCATOR: &str = "rename_locator";
    /// `{id, color}`: a palette colour name (`"teal"`) or `null` for the accent.
    pub const RECOLOR_LOCATOR: &str = "recolor_locator";
}

impl RulerAction {
    /// Locator IDs travel as decimal strings to preserve all 64 bits.
    pub fn to_action(&self) -> Action {
        use RulerAction::*;
        let key = |id: LocatorId| Value::from(id.0.to_string());
        let color = |c: &Option<ColorName>| c.map_or(Value::Null, |c| c.name().into());
        let (name, payload) = match self {
            SetBounds { range } => (
                action_names::SET_BOUNDS,
                record([("start", range.start.into()), ("end", range.end.into())]),
            ),
            SetRange { range } => (
                action_names::SET_RANGE,
                record([("start", range.start.into()), ("end", range.end.into())]),
            ),
            ClearRange => (action_names::CLEAR_RANGE, Value::Null),
            ToggleLoop => (action_names::TOGGLE_LOOP, Value::Null),
            Seek(time) => ("seek", record([("time", (*time).into())])),
            AddLocator { id, name, time } => (
                action_names::ADD_LOCATOR,
                record([
                    ("id", key(*id)),
                    ("name", name.clone().into()),
                    ("time", (*time).into()),
                ]),
            ),
            MoveLocator { id, time } => (
                action_names::MOVE_LOCATOR,
                record([("id", key(*id)), ("time", (*time).into())]),
            ),
            RenameLocator { id, name } => (
                action_names::RENAME_LOCATOR,
                record([("id", key(*id)), ("name", name.clone().into())]),
            ),
            RemoveLocator { id } => (action_names::REMOVE_LOCATOR, record([("id", key(*id))])),
            RecolorLocator { id, color: c } => (
                action_names::RECOLOR_LOCATOR,
                record([("id", key(*id)), ("color", color(c))]),
            ),
        };
        Action {
            name: name.into(),
            payload,
        }
    }

    pub fn decode(action: &Action) -> Result<Self, ActionError> {
        let field = |k| action.payload.field(&[SharedString::new_static(k)]);
        let number = |k| {
            field(k)
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or(ActionError::Invalid(k))
        };
        let id = || {
            field("id")
                .as_str()
                .and_then(|s| s.parse().ok())
                .map(LocatorId)
                .ok_or(ActionError::Invalid("id"))
        };
        let name = || {
            field("name")
                .as_str()
                .map(SharedString::from)
                .ok_or(ActionError::Invalid("name"))
        };
        let color = || match field("color") {
            Value::Null => Ok(None),
            v => v
                .as_str()
                .and_then(ColorName::from_name)
                .map(Some)
                .ok_or(ActionError::Invalid("color")),
        };
        Ok(match action.name.as_ref() {
            action_names::SET_BOUNDS => Self::SetBounds {
                range: number("start")?..number("end")?,
            },
            action_names::SET_RANGE => Self::SetRange {
                range: number("start")?..number("end")?,
            },
            action_names::CLEAR_RANGE => Self::ClearRange,
            action_names::TOGGLE_LOOP => Self::ToggleLoop,
            "seek" => Self::Seek(number("time")?),
            action_names::ADD_LOCATOR => Self::AddLocator {
                id: id()?,
                name: name()?,
                time: number("time")?,
            },
            action_names::MOVE_LOCATOR => Self::MoveLocator {
                id: id()?,
                time: number("time")?,
            },
            action_names::RENAME_LOCATOR => Self::RenameLocator {
                id: id()?,
                name: name()?,
            },
            action_names::REMOVE_LOCATOR => Self::RemoveLocator { id: id()? },
            action_names::RECOLOR_LOCATOR => Self::RecolorLocator {
                id: id()?,
                color: color()?,
            },
            _ => return Err(ActionError::Unsupported),
        })
    }
}

impl From<RulerChange> for Value {
    fn from(change: RulerChange) -> Self {
        match change {
            RulerChange::Bounds(r) => record([
                ("kind", "bounds".into()),
                (
                    "bounds",
                    record([("start", r.start.into()), ("end", r.end.into())]),
                ),
            ]),
            RulerChange::Range(range) => record([
                ("kind", "range".into()),
                (
                    "range",
                    range.map_or(Value::Null, |r| {
                        record([("start", r.start.into()), ("end", r.end.into())])
                    }),
                ),
            ]),
            RulerChange::Enabled(v) => record([("kind", "enabled".into()), ("enabled", v.into())]),
            RulerChange::Seek(t) => record([("kind", "seek".into()), ("time", t.into())]),
            RulerChange::Locator(id, locator) => record([
                ("kind", "locator".into()),
                ("id", id.0.to_string().into()),
                (
                    "locator",
                    locator.map_or(Value::Null, |l| {
                        record([
                            ("time", l.time.into()),
                            ("name", l.name.into()),
                            ("color", l.color.map_or(Value::Null, |c| c.name().into())),
                        ])
                    }),
                ),
            ]),
        }
    }
}

/// The playhead, for the views that show it live.
pub(crate) const PLAYHEAD: guiraffe_state::Field<RulerModel, LastSeek> =
    guiraffe_state::Field::new("playhead", |m| &m.playhead, |m| &mut m.playhead);

/// Who keeps the undo history of the ruler's edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerHistory {
    /// The store keeps its own history of loop and locator edits, within these limits.
    Own(HistoryLimits),
    /// The host keeps the history: the store records none, and each [`RulerEvent`] carries
    /// the `undo` and `redo` actions the host replays with [`SetRuler`].
    ///
    /// [`RulerEvent`]: crate::RulerEvent
    Host,
}
impl From<usize> for RulerHistory {
    fn from(steps: usize) -> Self {
        Self::Own(steps.into())
    }
}
impl From<HistoryLimits> for RulerHistory {
    fn from(limits: HistoryLimits) -> Self {
        Self::Own(limits)
    }
}

/// A ruler store. Pass a step count or [`HistoryLimits`] for the store's own undo history,
/// or [`RulerHistory::Host`] when the host's history owns ruler edits.
pub fn ruler_store(
    model: RulerModel,
    history: impl Into<RulerHistory>,
    cx: &mut App,
) -> Store<RulerModel> {
    let store = Store::new(model, cx);
    let RulerHistory::Own(limits) = history.into() else {
        return store;
    };
    store.enable_undo_lens(
        limits,
        |m: &RulerModel| (m.loop_range.clone(), m.loop_enabled, m.locators.clone()),
        |m, (range, enabled, locators)| {
            m.loop_range = range;
            m.loop_enabled = enabled;
            m.locators = locators
        },
        cx,
    );
    store
}

/// A silent, non-undoable host write.
#[derive(Debug, Clone)]
pub struct SetRuler(pub RulerAction);
impl Event<RulerModel> for SetRuler {
    fn handle(self, fx: &mut Fx<'_, RulerModel>) {
        apply_store(self.0, fx);
    }
    fn undoable(&self) -> bool {
        false
    }
}

#[derive(Debug)]
pub(crate) struct Commit(pub RulerAction, pub guiraffe_core::protocol::Source);
impl Event<RulerModel> for Commit {
    fn source(&self) -> guiraffe_core::protocol::Source {
        self.1
    }
    fn handle(self, fx: &mut Fx<'_, RulerModel>) {
        apply_store(self.0, fx);
    }
    fn undoable(&self) -> bool {
        self.0.undoable()
    }
}
impl RulerAction {
    /// Whether the edit goes into the undo history: everything but seeks and bounds, which
    /// follow the host's transport and song length.
    pub fn undoable(&self) -> bool {
        !matches!(self, RulerAction::Seek(_) | RulerAction::SetBounds { .. })
    }
}
fn apply_store(action: RulerAction, fx: &mut Fx<'_, RulerModel>) {
    let mut model = fx.state().clone();
    if model.apply(action).is_some() {
        fx.set(model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    proptest::proptest! {
        #[test]
        fn undo_restores_every_range(a in -100f64..100.,b in -100f64..100.) {
            let original=RulerModel::new(0.0..32.0,TimeFormat::Musical{ticks_per_beat:480,beats_per_bar:4});
            let mut engine=guiraffe_state::Engine::new(original.clone());
            engine.enable_undo(1);
            engine.dispatch(Commit(RulerAction::SetRange{range:a..b},guiraffe_core::protocol::Source::Test));
            engine.process(&Default::default());
            if **engine.state()!=original {proptest::prop_assert!(engine.undo());}
            proptest::prop_assert_eq!(&**engine.state(),&original);
        }
    }
    #[test]
    fn action_roundtrip_and_effects() {
        let mut model = RulerModel::new(0.0..8., TimeFormat::Frames(2.));
        let id = LocatorId(u64::MAX);
        use RulerAction::*;
        for a in [
            SetRange { range: 7.9..-2. },
            ToggleLoop,
            AddLocator {
                id,
                time: 3.2,
                name: "A".into(),
            },
            MoveLocator { id, time: 5.3 },
            RenameLocator {
                id,
                name: "Verse".into(),
            },
            RemoveLocator { id },
            Seek(1.1),
            ClearRange,
        ] {
            assert_eq!(RulerAction::decode(&a.to_action()), Ok(a.clone()));
            let change = model.apply(a.clone());
            assert!(change.is_some());
            match a {
                SetRange { .. } => assert_eq!(model.loop_range, Some(0.0..8.0)),
                ToggleLoop => assert!(model.loop_enabled),
                AddLocator { .. } => assert_eq!(model.locators[&id].time, 3.),
                MoveLocator { .. } => assert_eq!(model.locators[&id].time, 5.5),
                RenameLocator { .. } => assert_eq!(model.locators[&id].name.as_ref(), "Verse"),
                RemoveLocator { .. } => assert!(model.locators.is_empty()),
                Seek(_) => assert_eq!(model.playhead(), 1.),
                ClearRange => assert!(model.loop_range.is_none()),
                SetBounds { .. } | RecolorLocator { .. } => unreachable!(),
            }
        }
    }

    fn musical(bounds: Range<f64>) -> RulerModel {
        RulerModel::new(
            bounds,
            TimeFormat::Musical {
                ticks_per_beat: 4,
                beats_per_bar: 4,
            },
        )
    }

    #[test]
    fn bounds_clamp_the_loop_locators_and_playhead() {
        use RulerAction::*;
        let mut m = musical(0.0..64.);
        let id = LocatorId(1);
        for a in [
            SetRange { range: 8.0..40. },
            AddLocator {
                id,
                name: "Outro".into(),
                time: 48.,
            },
            Seek(50.),
        ] {
            m.apply(a);
        }
        let shrink = SetBounds { range: 0.0..32. };
        assert_eq!(RulerAction::decode(&shrink.to_action()), Ok(shrink.clone()));
        assert_eq!(m.apply(shrink.clone()), Some(RulerChange::Bounds(0.0..32.)));
        assert_eq!(m.apply(shrink), None, "unchanged bounds are no edit");
        assert_eq!(m.loop_range, Some(8.0..32.));
        assert_eq!(m.locators[&id].time, 32.);
        assert_eq!(m.playhead(), 32.);
        m.apply(SetBounds { range: 0.0..4. });
        assert_eq!(m.loop_range, None, "a loop past the new end collapses");
        for bad in [5.0..5., 6.0..2., f64::NAN..3., 0.0..f64::INFINITY, 1.1..1.2] {
            assert_eq!(m.apply(SetBounds { range: bad }), None);
        }
        assert_eq!(m.bounds, 0.0..4.);
        assert!(!SetBounds { range: 0.0..1. }.undoable());
        assert!(!Seek(1.).undoable());
        assert!(ToggleLoop.undoable());
    }

    #[test]
    fn locator_colours_travel_and_apply() {
        let mut m = musical(0.0..16.);
        let id = LocatorId(3);
        m.apply(RulerAction::AddLocator {
            id,
            name: "Verse".into(),
            time: 4.,
        });
        assert_eq!(m.locators[&id].color, None);
        for color in [Some(ColorName::Teal), None] {
            let a = RulerAction::RecolorLocator { id, color };
            assert_eq!(RulerAction::decode(&a.to_action()), Ok(a.clone()));
            assert!(m.apply(a.clone()).is_some());
            assert_eq!(m.apply(a), None);
            assert_eq!(m.locators[&id].color, color);
        }
        let bad = Action {
            name: action_names::RECOLOR_LOCATOR.into(),
            payload: record([("id", "3".into()), ("color", "plaid".into())]),
        };
        assert_eq!(
            RulerAction::decode(&bad),
            Err(ActionError::Invalid("color"))
        );
        m.apply(RulerAction::RecolorLocator {
            id,
            color: Some(ColorName::Red),
        });
        let change = Value::from(RulerChange::Locator(id, Some(m.locators[&id].clone())));
        assert_eq!(
            change.field(&["locator".into(), "color".into()]).as_str(),
            Some("red")
        );
    }

    proptest::proptest! {
        /// A host-owned history replays `diff` both ways and lands on each state exactly.
        #[test]
        fn diff_undoes_and_redoes_any_edit_sequence(
            edits in proptest::collection::vec((0u8..9, 0u64..3, -10f64..80., -10f64..80.), 1..12)
        ) {
            use RulerAction::*;
            let mut m = musical(0.0..64.);
            for (kind, id, a, b) in edits {
                let id = LocatorId(id);
                let action = match kind {
                    0 => SetRange { range: a..b },
                    1 => ClearRange,
                    2 => ToggleLoop,
                    3 => AddLocator { id, name: format!("L{a}").into(), time: a },
                    4 => MoveLocator { id, time: b },
                    5 => RemoveLocator { id },
                    6 => RenameLocator { id, name: format!("R{b}").into() },
                    7 => RecolorLocator { id, color: ColorName::ALL.get(a.abs() as usize % 15).copied() },
                    _ => SetBounds { range: a.min(b)..a.max(b) },
                };
                let before = m.clone();
                if m.apply(action).is_none() {
                    continue;
                }
                let mut undone = m.clone();
                for a in m.diff(&before) {
                    undone.apply(a);
                }
                proptest::prop_assert_eq!(&undone.bounds, &before.bounds);
                proptest::prop_assert_eq!(&undone.loop_range, &before.loop_range);
                proptest::prop_assert_eq!(undone.loop_enabled, before.loop_enabled);
                proptest::prop_assert_eq!(&*undone.locators, &*before.locators);
                for a in undone.diff(&m) {
                    undone.apply(a);
                }
                proptest::prop_assert_eq!(&undone.loop_range, &m.loop_range);
                proptest::prop_assert_eq!(&*undone.locators, &*m.locators);
            }
        }
    }
}
