//! Stores on the action bus.
//!
//! [`Store::expose`] gives a store a path, so scripts, MCP clients, commands and tests query
//! its state and dispatch its events by name with [`ActionBus`], the way they drive controls.
//! Interceptors, recording and replay see those actions, and a batch is one undo step.
//!
//! A [`BusActions`] says what is offered. Nothing else is reachable, and a store that is
//! never exposed pays nothing. `store!` generates one from its `#[bus]` fields and events;
//! written out it is:
//!
//! ```
//! use guiraffe_state::{BusActions, Event, Field, Fx};
//! #[derive(Clone, PartialEq, Debug, Default)]
//! struct Song { gain: f32, bars: u32 }
//! const GAIN: Field<Song, f32> = Field::new("gain", |s| &s.gain, |s| &mut s.gain);
//!
//! #[derive(Debug)]
//! struct InsertBars(u32);
//! impl Event<Song> for InsertBars {
//!     fn handle(self, fx: &mut Fx<'_, Song>) {
//!         fx.update(|song| song.bars += self.0);
//!     }
//! }
//!
//! let actions = BusActions::new()
//!     .event("insert_bars", ["count"], |args| Ok(InsertBars(args.get("count")?)))
//!     .field(GAIN)
//!     .query("bars", |song: &Song| song.bars);
//! // store.expose("song", actions, cx);
//! # let _ = actions;
//! ```
//!
//! What a client sees at the path:
//! - The snapshot's `value` is a record of the fields and queries.
//! - Each event is an action; its payload is a record of its arguments.
//! - `set` takes a record of fields to write. All are validated first, and they are one undo
//!   step.
//! - `undo` and `redo` exist when the store keeps history, and answer
//!   [`ActionError::Disabled`] when there is nothing to undo or redo.
//!
//! An action is applied when it returns, so a query after it sees the new state. The one
//! exception is an action dispatched by an effect handler of the same store, which joins the
//! flush that is running.

use std::{fmt, rc::Rc};

use guiraffe_core::protocol::{
    Action, ActionBus, ActionContext, ActionError, ActionSpec, Capabilities, ControlId,
    ControlSnapshot, Drive, Observe, Source,
};
use guiraffe_core::widget_value::{FromValue, ToValue, Value};
use guiraffe_gpui::{App, AppContext, SharedString};

use crate::{
    Event, Fx, HistoryLimits, KeyedList, RedoEvent, Sourced, Store, UndoEvent, WeakStore,
    lens::Lens,
};

/// The action that writes fields.
pub const SET: &str = "set";
/// The action that undoes the store's last undo step.
pub const UNDO: &str = "undo";
/// The action that redoes it.
pub const REDO: &str = "redo";

/// The arguments of a named event, as its decoder reads them.
pub struct EventArgs<'a>(&'a Value);

impl EventArgs<'_> {
    /// The argument `name` as a `T`, or [`ActionError::Invalid`] naming it. A missing
    /// argument reads as null, which an `Option` accepts.
    pub fn get<T: FromValue>(&self, name: &'static str) -> Result<T, ActionError> {
        T::from_value(self.value(name)).ok_or(ActionError::Invalid(name))
    }
    /// The raw argument, null when it is missing: for a type read with
    /// [`Value::deserialize`].
    pub fn value(&self, name: &str) -> &Value {
        self.0.get(name).unwrap_or(&Value::Null)
    }
}

type Run<S> = Box<dyn FnOnce(&Store<S>, Source, &mut App) -> Result<(), ActionError>>;
type Write<S> = Box<dyn FnOnce(&mut Fx<'_, S>)>;
type Decode<A, T> = Box<dyn Fn(&A) -> Result<T, ActionError>>;
type Read<S> = Box<dyn Fn(&S) -> Value>;

struct NamedEvent<S: Clone + PartialEq + 'static> {
    name: SharedString,
    args: Rc<[SharedString]>,
    decode: Decode<Value, Run<S>>,
}

struct NamedValue<S> {
    name: SharedString,
    read: Read<S>,
    write: Option<WriteField<S>>,
}

struct WriteField<S> {
    undoable: bool,
    /// Decode and validate a value into the write it makes.
    decode: Decode<Value, Write<S>>,
}

/// What a store offers on the action bus: events by name, and state to read and write. See
/// [`Store::expose`].
pub struct BusActions<S: Clone + PartialEq + 'static> {
    events: Vec<NamedEvent<S>>,
    values: Vec<NamedValue<S>>,
}

impl<S: Clone + PartialEq + 'static> Default for BusActions<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Clone + PartialEq + 'static> BusActions<S> {
    pub fn new() -> Self {
        Self {
            events: Vec::new(),
            values: Vec::new(),
        }
    }

    /// Offer an event as the action `name`, made by `decode` from the arguments `args`.
    /// The names in `args` are for discovery; `decode` reads and checks them.
    pub fn event<E: Event<S>, const N: usize>(
        mut self,
        name: impl Into<SharedString>,
        args: [&'static str; N],
        decode: impl Fn(&EventArgs<'_>) -> Result<E, ActionError> + 'static,
    ) -> Self {
        self.events.push(NamedEvent {
            name: name.into(),
            args: args.into_iter().map(SharedString::new_static).collect(),
            decode: Box::new(move |payload| {
                let event = decode(&EventArgs(payload))?;
                Ok(Box::new(move |store, source, cx| {
                    store.dispatch_now(Sourced { event, source }, cx);
                    Ok(())
                }))
            }),
        });
        self
    }

    /// Offer a field to read, and to write with `set` under the lens's own checks and undo
    /// rules. It is named after the lens; see [`BusActions::field_as`] for another name.
    pub fn field<L>(self, lens: L) -> Self
    where
        L: Lens<Root = S>,
        L::Target: ToValue + FromValue + PartialEq,
    {
        self.field_as(lens.name(), lens)
    }

    /// [`BusActions::field`] under another name, such as for a nested lens.
    pub fn field_as<L>(mut self, name: &'static str, lens: L) -> Self
    where
        L: Lens<Root = S>,
        L::Target: ToValue + FromValue + PartialEq,
    {
        self.values.push(NamedValue {
            name: name.into(),
            read: read(lens),
            write: Some(WriteField {
                undoable: lens.undoable(),
                decode: Box::new(move |value| {
                    let value = L::Target::from_value(value)
                        .and_then(|value| lens.check(value))
                        .ok_or(ActionError::Invalid(name))?;
                    Ok(Box::new(move |fx| {
                        fx.set_at(lens, value);
                    }))
                }),
            }),
        });
        self
    }

    /// Offer a field to read only.
    pub fn read_only<L>(mut self, lens: L) -> Self
    where
        L: Lens<Root = S>,
        L::Target: ToValue,
    {
        self.values.push(NamedValue {
            name: lens.name().into(),
            read: read(lens),
            write: None,
        });
        self
    }

    /// Offer a value computed from the state when it is queried.
    pub fn query<T: ToValue>(
        mut self,
        name: impl Into<SharedString>,
        f: impl Fn(&S) -> T + 'static,
    ) -> Self {
        self.values.push(NamedValue {
            name: name.into(),
            read: Box::new(move |state| f(state).to_value()),
            write: None,
        });
        self
    }

    fn decode_set(&self, payload: &Value) -> Result<Run<S>, ActionError> {
        let Value::Record(fields) = payload else {
            return Err(ActionError::Invalid("expected a record of fields"));
        };
        let mut set = SetFields {
            names: Vec::with_capacity(fields.len()),
            writes: Vec::with_capacity(fields.len()),
            undoable: false,
        };
        for (name, value) in fields.iter() {
            let field = self
                .values
                .iter()
                .find(|field| field.name == *name)
                .ok_or(ActionError::Invalid("unknown field"))?;
            let write = field.write.as_ref().ok_or(ActionError::ReadOnly)?;
            set.writes.push((write.decode)(value)?);
            set.names.push(name.clone());
            set.undoable |= write.undoable;
        }
        Ok(Box::new(move |store, source, cx| {
            store.dispatch_now(Sourced { event: set, source }, cx);
            Ok(())
        }))
    }
}

fn read<L: Lens>(lens: L) -> Read<L::Root>
where
    L::Target: ToValue,
{
    Box::new(move |state| lens.get(state).map_or(Value::Null, ToValue::to_value))
}

/// The writes of one `set` action, already validated.
struct SetFields<S> {
    names: Vec<SharedString>,
    writes: Vec<Write<S>>,
    undoable: bool,
}

impl<S> fmt::Debug for SetFields<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Set({})", self.names.join(", "))
    }
}

impl<S: 'static> Event<S> for SetFields<S> {
    fn handle(self, fx: &mut Fx<'_, S>) {
        for write in self.writes {
            write(fx);
        }
    }
    fn undoable(&self) -> bool {
        self.undoable
    }
}

/// The bus target of an exposed store. The store owns it, so the registration ends with the
/// store; it is an entity of its own because the store's is busy while an event runs.
struct Exposed<S: Clone + PartialEq + 'static> {
    store: WeakStore<S>,
    actions: BusActions<S>,
}

impl<S: Clone + PartialEq + 'static> Observe for Exposed<S> {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let value = self.store.upgrade().map(|store| {
            let state = store.snapshot(cx);
            Value::record(
                self.actions
                    .values
                    .iter()
                    .map(|value| (value.name.clone(), (value.read)(&state))),
            )
        });
        ControlSnapshot {
            value,
            ..Default::default()
        }
    }
}

impl<S: Clone + PartialEq + 'static> Drive for Exposed<S> {
    type Action = Run<S>;
    type Output = ();

    fn decode(_: &Action) -> Result<Run<S>, ActionError> {
        Err(ActionError::Unsupported)
    }

    fn decode_for(&self, action: &Action) -> Result<Run<S>, ActionError> {
        let name = action.name.as_ref();
        if let Some(event) = self.actions.events.iter().find(|event| event.name == name) {
            return (event.decode)(&action.payload);
        }
        match name {
            SET => self.actions.decode_set(&action.payload),
            UNDO => Ok(Box::new(|store, source, cx| {
                store.settle(cx);
                if !store.can_undo(cx) {
                    return Err(ActionError::Disabled);
                }
                let event = UndoEvent;
                store.dispatch_now(Sourced { event, source }, cx);
                Ok(())
            })),
            REDO => Ok(Box::new(|store, source, cx| {
                store.settle(cx);
                if !store.can_redo(cx) {
                    return Err(ActionError::Disabled);
                }
                let event = RedoEvent;
                store.dispatch_now(Sourced { event, source }, cx);
                Ok(())
            })),
            _ => Err(ActionError::Unsupported),
        }
    }

    fn actions(&self, cx: &App) -> Vec<ActionSpec> {
        let mut specs: Vec<_> = self
            .actions
            .events
            .iter()
            .map(|event| ActionSpec::new(event.name.clone(), event.args.iter().cloned()))
            .collect();
        let fields = || {
            let values = self.actions.values.iter();
            values.filter(|value| value.write.is_some())
        };
        if fields().next().is_some() {
            specs.push(ActionSpec::new(
                SET,
                fields().map(|field| field.name.clone()),
            ));
        }
        if let Some(store) = self.store.upgrade()
            && store.undo_limits(cx) != HistoryLimits::DISABLED
        {
            specs.extend([UNDO, REDO].map(|name| ActionSpec::new(name, [])));
        }
        specs
    }

    fn apply(&mut self, run: Run<S>, cx: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
        let store = self.store.upgrade().ok_or(ActionError::UnknownTarget)?;
        let source = cx.source();
        run(&store, source, cx)?;
        store.settle(cx);
        Ok(())
    }
}

impl<S: Clone + PartialEq + 'static> Store<S> {
    /// Put this store on the action bus at `path`, offering `actions` to scripts, commands,
    /// MCP clients and tests. The registration is with the app, needs no window, and lasts as
    /// long as the store. Exposing the same path again replaces what it offers.
    #[track_caller]
    pub fn expose(&self, path: &str, actions: BusActions<S>, cx: &mut App) -> ControlId {
        self.unexpose(path, cx);
        let store = self.downgrade();
        let exposed = cx.new(|_| Exposed { store, actions });
        let id = ActionBus::register(path, &exposed, "store", Capabilities::empty(), cx);
        self.keep_exposed(path, exposed.into_any(), cx);
        id
    }

    /// Take this store off the action bus at `path`. Returns whether it was there.
    pub fn unexpose(&self, path: &str, cx: &mut App) -> bool {
        let Some(exposed) = self.take_exposed(path, cx) else {
            return false;
        };
        if let Ok(exposed) = exposed.downcast::<Exposed<S>>() {
            ActionBus::release(&exposed, cx);
        }
        true
    }
}

/// The items in order, each a record of its `key` and `item`.
impl<K, T> ToValue for KeyedList<K, T>
where
    K: Clone + std::hash::Hash + Eq + ToValue,
    T: Clone + ToValue,
{
    fn to_value(&self) -> Value {
        Value::List(
            self.iter()
                .map(|(key, item)| {
                    Value::record([("key", key.to_value()), ("item", item.to_value())])
                })
                .collect(),
        )
    }
}
