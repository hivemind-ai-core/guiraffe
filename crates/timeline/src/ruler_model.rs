//! Shared loop and locator state. Time values use the model's axis units.
use crate::{TimeFormat, channels::snap_time};
use gpui_kit::{App, SharedString};
use guiraffe_core::{
    protocol::{Action, ActionError},
    widget_value::Value,
};
use guiraffe_state::{Event, Fx, HistoryLimits, Store};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocatorId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub struct Locator {
    pub name: SharedString,
    pub time: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RulerModel {
    pub bounds: Range<f64>,
    pub format: TimeFormat,
    pub loop_range: Option<Range<f64>>,
    pub loop_enabled: bool,
    pub playhead: f64,
    pub locators: Arc<BTreeMap<LocatorId, Locator>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RulerAction {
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
    Seek(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RulerChange {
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
            playhead: bounds.start,
            bounds,
            format,
            loop_range: None,
            loop_enabled: false,
            locators: Arc::default(),
        }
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
                self.playhead = self.time(t)?;
                Some(RulerChange::Seek(self.playhead))
            }
            AddLocator { id, name, time } => {
                let time = self.time(time)?;
                if self.locators.contains_key(&id) {
                    return None;
                }
                let locator = Locator { name, time };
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
        }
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
}

impl RulerAction {
    /// Locator IDs travel as decimal strings to preserve all 64 bits.
    pub fn to_action(&self) -> Action {
        use RulerAction::*;
        let key = |id: LocatorId| Value::from(id.0.to_string());
        let (name, payload) = match self {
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
        Ok(match action.name.as_ref() {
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
            _ => return Err(ActionError::Unsupported),
        })
    }
}

impl From<RulerChange> for Value {
    fn from(change: RulerChange) -> Self {
        match change {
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
                        record([("time", l.time.into()), ("name", l.name.into())])
                    }),
                ),
            ]),
        }
    }
}

pub fn ruler_store(
    model: RulerModel,
    undo: impl Into<HistoryLimits>,
    cx: &mut App,
) -> Store<RulerModel> {
    let store = Store::new(model, cx);
    store.enable_undo_lens(
        undo,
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
        !matches!(self.0, RulerAction::Seek(_))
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
                Seek(_) => assert_eq!(model.playhead, 1.),
                ClearRange => assert!(model.loop_range.is_none()),
            }
        }
    }
}
