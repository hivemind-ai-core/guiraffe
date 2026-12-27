//! The pure, GPUI-free event engine (re-frame's "dominoes" 1-3).
//!
//! 1. Events are queued ([`Engine::dispatch`]) and processed run-to-completion, FIFO.
//! 2. A handler reads the state and *coeffects* (injected inputs such as the time) and
//!    describes its outcome through [`Fx`]: a new state and *effects as data*.
//! 3. The caller executes the returned effects.
//!
//! Handlers are therefore pure functions of `(state, event, coeffects)`, testable without GPUI.

use guiraffe_core::protocol::Source;
use guiraffe_gpui::{PanicPayload, catch_panic};

use crate::journal::{HistoryChange, Inverse, Journal, Step, Undone};
use crate::keyed::KeyedList;
use crate::lens::{Lens, write_keys};

use crate::history::{BoundedHistory, HistoryLimits};
use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, HashMap, VecDeque},
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};

/// An event for state `S`. Implement on a plain struct or enum per feature module.
///
/// ```
/// # use guiraffe_state::{Event, Fx};
/// #[derive(Clone, Default, PartialEq)]
/// struct Counter { n: i32 }
/// #[derive(Debug)]
/// struct Add(i32);
/// impl Event<Counter> for Add {
///     fn handle(self, fx: &mut Fx<'_, Counter>) {
///         fx.update(|s| s.n += self.0);
///     }
/// }
/// ```
pub trait Event<S>: fmt::Debug + 'static {
    fn handle(self, fx: &mut Fx<'_, S>);

    /// Whether a state change from this event is recorded for undo (default: yes).
    fn undoable(&self) -> bool {
        true
    }

    /// Whether to confirm a change by comparing old and new state (`PartialEq`). Return
    /// `false` for hot events on large states where every `update` is a real change; the
    /// engine then trusts that `update`/`set` was called.
    fn compare_state(&self) -> bool {
        true
    }

    /// Where the event came from. Bound controls tag their edits with the gesture or bus
    /// source; app code defaults to [`Source::Host`]. Interceptors, undo and recording use it
    /// to tell a user edit from a host write.
    fn source(&self) -> Source {
        Source::Host
    }

    /// Set by the built-in [`UndoEvent`] and [`RedoEvent`], which the engine runs itself.
    #[doc(hidden)]
    fn history_step(&self) -> Option<HistoryStep> {
        None
    }
}

#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStep {
    Undo,
    Redo,
}

trait ErasedEvent<S> {
    fn source(&self) -> Source;
    fn handle(self: Box<Self>, fx: &mut Fx<'_, S>);
    fn undoable(&self) -> bool;
    fn compare_state(&self) -> bool;
    fn describe(&self) -> String;
    fn history_step(&self) -> Option<HistoryStep>;
}

impl<S, E: Event<S>> ErasedEvent<S> for E {
    fn history_step(&self) -> Option<HistoryStep> {
        Event::history_step(self)
    }
    fn source(&self) -> Source {
        Event::source(self)
    }
    fn handle(self: Box<Self>, fx: &mut Fx<'_, S>) {
        Event::handle(*self, fx)
    }
    fn undoable(&self) -> bool {
        Event::undoable(self)
    }
    fn compare_state(&self) -> bool {
        Event::compare_state(self)
    }
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

/// An effect is plain data; the host runs the handler registered for its type.
pub struct Effect {
    /// `std::any::type_name` of the effect, for diagnostics.
    pub name: &'static str,
    pub value: Box<dyn Any>,
}

/// Effect: dispatch an event after a delay.
pub struct DispatchLater<S> {
    pub delay: Duration,
    /// Debounce key: a newer `DispatchLater` with the same key cancels the pending one.
    pub key: Option<&'static str>,
    pub(crate) event: Box<dyn ErasedEventSend<S>>,
}

#[doc(hidden)]
pub trait ErasedEventSend<S>: 'static {
    #[doc(hidden)]
    fn into_queued(self: Box<Self>) -> Queued<S>;
}

impl<S: 'static, E: Event<S>> ErasedEventSend<S> for E {
    fn into_queued(self: Box<Self>) -> Queued<S> {
        Queued(self)
    }
}

#[doc(hidden)]
pub struct Queued<S>(Box<dyn ErasedEvent<S>>);

/// An event about to be processed: queued, or typed and not boxed.
trait Process<S> {
    fn history_step(&self) -> Option<HistoryStep>;
    fn source(&self) -> Source;
    fn undoable(&self) -> bool;
    fn compare_state(&self) -> bool;
    fn describe(&self) -> String;
    fn handle(self, fx: &mut Fx<'_, S>);
}

impl<S> Process<S> for Queued<S> {
    fn history_step(&self) -> Option<HistoryStep> {
        self.0.history_step()
    }
    fn source(&self) -> Source {
        self.0.source()
    }
    fn undoable(&self) -> bool {
        self.0.undoable()
    }
    fn compare_state(&self) -> bool {
        self.0.compare_state()
    }
    fn describe(&self) -> String {
        self.0.describe()
    }
    fn handle(self, fx: &mut Fx<'_, S>) {
        self.0.handle(fx);
    }
}

struct Typed<E>(E);

impl<S, E: Event<S>> Process<S> for Typed<E> {
    fn history_step(&self) -> Option<HistoryStep> {
        Event::history_step(&self.0)
    }
    fn source(&self) -> Source {
        Event::source(&self.0)
    }
    fn undoable(&self) -> bool {
        self.0.undoable()
    }
    fn compare_state(&self) -> bool {
        self.0.compare_state()
    }
    fn describe(&self) -> String {
        format!("{:?}", self.0)
    }
    fn handle(self, fx: &mut Fx<'_, S>) {
        self.0.handle(fx);
    }
}

/// Takes back [`Fx::set_at`].
struct SetBack<L: Lens>(L, L::Target);

impl<L: Lens> Inverse<L::Root> for SetBack<L> {
    fn undo(self, state: &mut L::Root) {
        if let Some(slot) = self.0.get_mut(state) {
            *slot = self.1;
        }
    }
}

/// Takes back [`Fx::set_keyed_field`].
struct SetFieldBack<F, T>(F, T);

impl<S, T: 'static, F: Fn(&mut S) -> &mut T + 'static> Inverse<S> for SetFieldBack<F, T> {
    fn undo(self, state: &mut S) {
        *(self.0)(state) = self.1;
    }
}

enum ListEdit<K, T> {
    Inserted(K),
    Replaced(K, T),
    Removed(usize, K, T),
    Moved(K, usize),
}

/// Takes back a structural edit of a keyed list.
struct ListBack<L, K, T> {
    list: L,
    edit: ListEdit<K, T>,
    stamp: u64,
}

impl<L, K, T> Inverse<L::Root> for ListBack<L, K, T>
where
    L: Lens<Target = KeyedList<K, T>>,
    K: Copy + std::hash::Hash + Eq + 'static,
    T: Clone + 'static,
{
    fn undo(self, state: &mut L::Root) {
        let Some(list) = self.list.get_mut(state) else {
            return;
        };
        match self.edit {
            ListEdit::Inserted(key) => {
                list.remove(&key);
            }
            ListEdit::Replaced(key, item) | ListEdit::Removed(_, key, item)
                if list.contains(&key) =>
            {
                list.insert(0, key, item);
            }
            ListEdit::Replaced(..) => {}
            ListEdit::Removed(index, key, item) => list.insert(index, key, item),
            ListEdit::Moved(key, from) => {
                list.move_to(&key, from);
            }
        }
        list.restore_stamp(self.stamp);
    }
}

/// Injected inputs available to handlers (re-frame "coeffects").
#[derive(Default)]
pub struct Coeffects {
    pub now: Option<Instant>,
    values: HashMap<TypeId, Box<dyn Any>>,
}

impl Coeffects {
    pub fn with_now(now: Instant) -> Self {
        Self {
            now: Some(now),
            values: HashMap::new(),
        }
    }
    pub fn provide<T: 'static>(&mut self, value: T) {
        self.values.insert(TypeId::of::<T>(), Box::new(value));
    }
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|v| v.downcast_ref())
    }
}

/// Keys name independent projections within one store. A write without a key
/// conservatively refreshes every registered projection.
///
/// Each entry is a key and whether its whole subtree changed (`true`) or only the
/// projections registered exactly at it (`false`). Up to eight keys are stored inline, so a
/// write through a lens of depth eight or less never allocates.
#[derive(Default)]
pub(crate) struct DirtyKeys {
    pub(crate) all: bool,
    inline: [(u64, bool); 8],
    len: usize,
    rest: BTreeMap<u64, bool>,
}

impl DirtyKeys {
    pub(crate) fn everything() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }
    /// Mark `key` and its whole subtree.
    pub(crate) fn insert(&mut self, key: u64) {
        self.mark(key, true);
    }

    pub(crate) fn mark(&mut self, key: u64, subtree: bool) {
        if let Some(entry) = self.inline[..self.len].iter_mut().find(|(k, _)| *k == key) {
            entry.1 |= subtree;
            return;
        }
        if self.len < self.inline.len() {
            self.inline[self.len] = (key, subtree);
            self.len += 1;
        } else {
            *self.rest.entry(key).or_default() |= subtree;
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (u64, bool)> + '_ {
        self.inline[..self.len]
            .iter()
            .copied()
            .chain(self.rest.iter().map(|(k, s)| (*k, *s)))
    }
}

/// The handler's window onto the world.
pub struct Fx<'a, S> {
    state: &'a mut Arc<S>,
    candidate: Option<S>,
    dirty: &'a mut DirtyKeys,
    direct: bool,
    changed_in_place: bool,
    journal: &'a mut Journal<S>,
    effects: &'a mut Vec<Effect>,
    queue: &'a mut VecDeque<(u32, Queued<S>)>,
    /// The action the event belongs to, which the events it queues belong to as well.
    action: u32,
    cofx: &'a Coeffects,
    source: Source,
}

impl<S: Clone + PartialEq + 'static> Fx<'_, S> {
    /// Current state.
    pub fn state(&self) -> &S {
        self.candidate.as_ref().unwrap_or(self.state)
    }

    /// Mutate a working copy of the state, leaving shared snapshots untouched.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut S) -> R) -> R {
        self.dirty.all = true;
        f(self.candidate.get_or_insert_with(|| (**self.state).clone()))
    }

    /// Replace the whole state.
    pub fn set(&mut self, state: S) {
        self.dirty.all = true;
        self.candidate = Some(state);
    }

    /// Write a projected field without cloning the state when the value is equal.
    /// The reader and writer must address the same field.
    pub fn set_field<T: PartialEq>(
        &mut self,
        value: T,
        read: impl FnOnce(&S) -> &T,
        write: impl FnOnce(&mut S, T),
    ) {
        if *read(self.state()) != value {
            self.update(|state| write(state, value));
        }
    }

    /// Keyed field write. Readers registered for this key must depend
    /// only on fields that publish under it. Ordinary selections observe all writes.
    /// The projections must select the same field. Structural edits should use
    /// `update` so that keyed readers are refreshed after reordering.
    ///
    /// `field` runs again to put the old value back if the handler, or the bus action it is
    /// part of, panics later.
    pub fn set_keyed_field<T: PartialEq + 'static>(
        &mut self,
        key: u64,
        value: T,
        read: impl FnOnce(&S) -> &T,
        field: impl Fn(&mut S) -> &mut T + 'static,
    ) {
        if *read(self.state()) == value {
            return;
        }
        self.dirty.insert(key);
        if self.direct && self.candidate.is_none() {
            let old = std::mem::replace(field(Arc::make_mut(self.state)), value);
            self.journal.wrote(SetFieldBack(field, old));
            self.changed_in_place = true;
        } else {
            *field(self.candidate.get_or_insert_with(|| (**self.state).clone())) = value;
        }
    }

    /// Write `value` through `lens` if it differs. The write marks only the lens's path, so
    /// only watchers at or below it, and those registered exactly at its prefixes, re-check.
    /// Returns whether the state changed. A lens that reads `None` (a removed item) is a no-op.
    pub fn set_at<L: Lens<Root = S>>(&mut self, lens: L, value: L::Target) -> bool
    where
        L::Target: PartialEq,
    {
        let Some(value) = lens.check(value) else {
            return false;
        };
        if lens
            .get(self.state())
            .is_none_or(|current| *current == value)
        {
            return false;
        }
        write_keys(&lens, |key, subtree| self.dirty.mark(key, subtree));
        self.write_in_place(|state| {
            let slot = lens.get_mut(state)?;
            Some(SetBack(lens, std::mem::replace(slot, value)))
        });
        true
    }

    /// Insert an item into a keyed list. Notifies the list's watchers and the item's own,
    /// not the other items'. An existing key is replaced in place.
    pub fn list_insert<L, K, T>(&mut self, list: L, index: usize, key: K, item: T)
    where
        L: Lens<Root = S, Target = KeyedList<K, T>>,
        K: Copy + std::hash::Hash + Eq + 'static,
        T: Clone + 'static,
    {
        self.structural(list, key, |list| {
            Some(match list.insert_replacing(index, key, item) {
                Some(old) => ListEdit::Replaced(key, old),
                None => ListEdit::Inserted(key),
            })
        });
    }

    /// Remove an item from a keyed list. Returns whether it existed.
    pub fn list_remove<L, K, T>(&mut self, list: L, key: K) -> bool
    where
        L: Lens<Root = S, Target = KeyedList<K, T>>,
        K: Copy + std::hash::Hash + Eq + 'static,
        T: Clone + 'static,
    {
        if !list.get(self.state()).is_some_and(|l| l.contains(&key)) {
            return false;
        }
        self.structural(list, key, |list| {
            let (index, item) = list.remove_at(&key)?;
            Some(ListEdit::Removed(index, key, item))
        });
        true
    }

    /// Move an item within a keyed list. Returns whether it moved.
    pub fn list_move<L, K, T>(&mut self, list: L, key: K, index: usize) -> bool
    where
        L: Lens<Root = S, Target = KeyedList<K, T>>,
        K: Copy + std::hash::Hash + Eq + 'static,
        T: Clone + 'static,
    {
        let Some(from) = list.get(self.state()).and_then(|l| l.index_of(&key)) else {
            return false;
        };
        let len = list.get(self.state()).map_or(0, KeyedList::len);
        if from == index.min(len.saturating_sub(1)) {
            return false;
        }
        self.structural(list, key, |list| {
            list.move_to(&key, index)
                .then_some(ListEdit::Moved(key, from))
        });
        true
    }

    fn structural<L, K, T>(
        &mut self,
        list: L,
        key: K,
        edit: impl FnOnce(&mut KeyedList<K, T>) -> Option<ListEdit<K, T>>,
    ) where
        L: Lens<Root = S, Target = KeyedList<K, T>>,
        K: Copy + std::hash::Hash + Eq + 'static,
        T: Clone + 'static,
    {
        // The list and its prefixes exactly (list views, whole-list readers), and the item's
        // subtree. Other items' watchers are untouched.
        list.for_each_key(&mut |k| self.dirty.mark(k, false));
        let item = crate::lens::ListLens::by_key(list, key);
        self.dirty.mark(item.key(), true);
        self.write_in_place(|state| {
            let target = list.get_mut(state)?;
            let stamp = target.order_stamp();
            edit(target).map(|edit| ListBack { list, edit, stamp })
        });
    }

    /// Write to the state, or to the working copy if there is one. `write` returns how to
    /// take the write back, which only a write to the state itself needs.
    fn write_in_place<I: Inverse<S>>(&mut self, write: impl FnOnce(&mut S) -> Option<I>) {
        if self.direct && self.candidate.is_none() {
            if let Some(inverse) = write(Arc::make_mut(self.state)) {
                self.journal.wrote(inverse);
            }
            self.changed_in_place = true;
        } else {
            write(self.candidate.get_or_insert_with(|| (**self.state).clone()));
        }
    }

    /// The source of the event being handled.
    pub fn source(&self) -> Source {
        self.source
    }

    /// Queue another event; it runs after the current one (and after earlier queued events).
    pub fn dispatch(&mut self, event: impl Event<S>) {
        self.queue.push_back((self.action, Queued(Box::new(event))));
    }

    /// Ask the host to dispatch `event` after `delay`.
    pub fn dispatch_later(&mut self, delay: Duration, event: impl Event<S>) {
        self.push_effect(DispatchLater {
            delay,
            key: None,
            event: Box::new(event) as Box<dyn ErasedEventSend<S>>,
        });
    }

    /// Dispatch `event` after `delay`, cancelling any pending debounced event with the same
    /// `key` (search-as-you-type, autosave).
    pub fn dispatch_debounced(&mut self, key: &'static str, delay: Duration, event: impl Event<S>) {
        self.push_effect(DispatchLater {
            delay,
            key: Some(key),
            event: Box::new(event) as Box<dyn ErasedEventSend<S>>,
        });
    }

    /// Emit an effect as data, executed by the handler registered for `E`.
    pub fn effect<E: 'static>(&mut self, effect: E) {
        self.push_effect(effect);
    }

    fn push_effect<E: 'static>(&mut self, effect: E) {
        self.effects.push(Effect {
            name: std::any::type_name::<E>(),
            value: Box::new(effect),
        });
    }

    pub fn now(&self) -> Option<Instant> {
        self.cofx.now
    }

    pub fn cofx<T: 'static>(&self) -> Option<&T> {
        self.cofx.get()
    }
}

/// Observes every processed event (logging, validation, analytics, devtools).
pub trait Interceptor<S>: 'static {
    /// Called after an event's handler ran. `before`/`after` are cheap `Arc` snapshots.
    fn after(&mut self, record: &EventRecord, before: &Arc<S>, after: &Arc<S>);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRecord {
    pub seq: u64,
    pub description: String,
    pub changed: bool,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineError {
    /// More than `limit` events cascaded from one batch (likely a dispatch loop).
    CascadeLimit { limit: usize },
    /// Host code the store called panicked. `boundary` says which: an `"event handler"` (its
    /// writes, effects and dispatches were dropped), a `"store interceptor"`, a `"selection"`
    /// (a selection, derived value or watcher, which keeps its last value) or an
    /// `"effect handler"`.
    Panicked {
        boundary: &'static str,
        message: String,
    },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::CascadeLimit { limit } => write!(
                f,
                "more than {limit} events cascaded in one batch; likely a dispatch loop"
            ),
            EngineError::Panicked { boundary, message } => {
                write!(f, "a store's {boundary} panicked: {message}")
            }
        }
    }
}

impl std::error::Error for EngineError {}

/// Result of processing the queue.
pub struct Outcome {
    pub changed: bool,
    pub processed: usize,
    pub effects: Vec<Effect>,
    /// The last error. A panicking event does not stop the ones queued after it.
    pub error: Option<EngineError>,
    /// Panics caught, for the store to report.
    pub(crate) panics: Vec<Caught>,
}

/// A panic caught in host code.
pub(crate) struct Caught {
    pub(crate) boundary: &'static str,
    /// The bus action whose event handler failed, so the action fails too. 0 for an event
    /// outside any, and for code whose failure takes no state back.
    pub(crate) action: u32,
    pub(crate) payload: PanicPayload,
}

impl Caught {
    pub(crate) fn error(&self) -> EngineError {
        EngineError::Panicked {
            boundary: self.boundary,
            message: self.payload.message().to_string(),
        }
    }
}

/// Snapshot the undo scope and weigh it once, at capture.
type Capture<S> = Box<dyn Fn(&Arc<S>) -> (Box<dyn Any>, u64)>;
type Restore<S> = Box<dyn Fn(&mut Arc<S>, Box<dyn Any>)>;

/// Undo history over a *scope* of the state (the whole state, or a lens onto part of it).
struct Undo<S> {
    past: BoundedHistory<Box<dyn Any>>,
    future: Vec<Step>,
    capture: Capture<S>,
    restore: Restore<S>,
    /// Open [`Engine::begin_undo_group`] calls.
    group_depth: usize,
    /// The open group already recorded its step.
    group_recorded: bool,
}

/// Where a bus action began writing to the store, to go back to if it panics.
struct Mark {
    action: u32,
    journal: usize,
    group_depth: usize,
    group_recorded: bool,
    batch: Option<u64>,
}

pub struct Engine<S> {
    state: Arc<S>,
    /// Queued events, each with the depth of the bus action that dispatched it (0 for none).
    queue: VecDeque<(u32, Queued<S>)>,
    journal: Journal<S>,
    /// The bus actions running now that wrote to this store, outermost first.
    marks: Vec<Mark>,
    interceptors: Vec<Box<dyn Interceptor<S>>>,
    undo: Option<Undo<S>>,
    seq: u64,
    pub cascade_limit: usize,
}

/// Built-in event: undo the last undoable change (no-op without history).
#[derive(Debug, Clone, Copy)]
pub struct UndoEvent;
/// Built-in event: redo.
#[derive(Debug, Clone, Copy)]
pub struct RedoEvent;

impl<S: Clone + PartialEq + 'static> Engine<S> {
    pub fn new(state: S) -> Self {
        Self {
            state: Arc::new(state),
            queue: VecDeque::new(),
            journal: Journal::default(),
            marks: Vec::new(),
            interceptors: Vec::new(),
            undo: None,
            seq: 0,
            cascade_limit: 10_000,
        }
    }

    pub fn state(&self) -> &Arc<S> {
        &self.state
    }

    pub fn dispatch(&mut self, event: impl Event<S>) {
        self.dispatch_queued(Queued(Box::new(event)));
    }

    #[doc(hidden)]
    pub fn dispatch_queued(&mut self, q: Queued<S>) {
        self.queue.push_back((self.action(), q));
    }

    /// The depth of the innermost bus action writing to this store, 0 for none.
    pub(crate) fn action(&self) -> u32 {
        self.marks.last().map_or(0, |mark| mark.action)
    }

    /// The bus action at depth `action` starts writing. `batch` comes back from
    /// [`Engine::roll_back_action`].
    pub(crate) fn begin_action(&mut self, action: u32, batch: Option<u64>) {
        let (group_depth, group_recorded) = self
            .undo
            .as_ref()
            .map_or((0, false), |u| (u.group_depth, u.group_recorded));
        self.marks.push(Mark {
            action,
            journal: self.journal.len(),
            group_depth,
            group_recorded,
            batch,
        });
    }

    /// The bus action at depth `action` succeeded: what it did belongs to the one around it.
    pub(crate) fn commit_action(&mut self, action: u32) {
        while self.marks.pop_if(|mark| mark.action >= action).is_some() {}
        let outer = self.action();
        for (queued, _) in &mut self.queue {
            *queued = (*queued).min(outer);
        }
        if self.marks.is_empty() {
            self.journal.clear();
        }
    }

    /// The bus action at depth `action` panicked: take back its writes, history steps and
    /// queued events. Returns whether the state changed, and the `batch` it began with.
    pub(crate) fn roll_back_action(&mut self, action: u32) -> Option<(bool, Option<u64>)> {
        let mut mark = None;
        while let Some(newer) = self.marks.pop_if(|mark| mark.action >= action) {
            mark = Some(newer);
        }
        let mark = mark?;
        self.queue.retain(|(queued, _)| *queued < action);
        let changed = self.undo_journal(mark.journal);
        if let Some(u) = self.undo.as_mut() {
            u.group_depth = mark.group_depth;
            u.group_recorded = mark.group_recorded;
        }
        if self.marks.is_empty() {
            self.journal.clear();
        }
        Some((changed, mark.batch))
    }

    /// Take back everything journaled after the first `keep` changes.
    fn undo_journal(&mut self, keep: usize) -> bool {
        let mut changed = false;
        while let Some(undone) = self.journal.undo_last(keep, &mut self.state) {
            match undone {
                Undone::State => changed = true,
                Undone::History(None) => {}
                Undone::History(Some(change)) => self.undo_history_change(change),
            }
        }
        changed
    }

    fn undo_history_change(&mut self, change: HistoryChange) {
        let Some(u) = self.undo.as_mut() else { return };
        // The step an undo or redo consumed is captured again from the state it led to, which
        // the journal has not put back yet.
        let recapture = || catch_panic(|| (u.capture)(&self.state)).ok();
        let (trimmed, redo) = match change {
            HistoryChange::Recorded {
                pushed,
                trimmed,
                redo,
            } => {
                if pushed {
                    u.past.pop();
                }
                (trimmed, redo)
            }
            HistoryChange::Undone => {
                let step = recapture();
                u.future.pop();
                if let Some((step, weight)) = step {
                    u.past.push(step, weight);
                }
                (0, 0)
            }
            HistoryChange::Redone { trimmed } => {
                let step = recapture();
                u.past.pop();
                u.future.extend(step);
                (trimmed, 0)
            }
        };
        for _ in 0..trimmed {
            if let Some(step) = self.journal.trimmed.pop() {
                u.past.restore_oldest(step);
            }
        }
        let kept = self.journal.redo.len().saturating_sub(redo);
        u.future.extend(self.journal.redo.drain(kept..));
    }

    pub fn has_pending(&self) -> bool {
        !self.queue.is_empty()
    }

    pub fn add_interceptor(&mut self, i: impl Interceptor<S>) {
        self.interceptors.push(Box::new(i));
    }

    /// Undo/redo over the **whole** state within `limits` (a step count converts; 0 or
    /// [`HistoryLimits::DISABLED`] disables undo). Each step weighs `size_of::<S>()`; use
    /// [`Engine::enable_undo_weighed`] to supply a better estimate for a weight limit.
    /// Calling again replaces (and clears) any existing history.
    ///
    /// Caveat: undo restores the entire state, so it also reverts changes made by
    /// non-undoable events since that step (e.g. data that was loaded). Prefer
    /// [`Engine::enable_undo_lens`] to scope undo to the document part of the state.
    pub fn enable_undo(&mut self, limits: impl Into<HistoryLimits>) {
        self.enable_undo_weighed(limits, |_| size_of::<S>() as u64);
    }

    /// [`Engine::enable_undo`] with `weigh` estimating each step's size (approximate bytes).
    /// It runs once per recorded step, so keep it cheap (e.g. a length times a row size).
    pub fn enable_undo_weighed(
        &mut self,
        limits: impl Into<HistoryLimits>,
        weigh: impl Fn(&S) -> u64 + 'static,
    ) {
        self.set_undo(
            limits.into(),
            Box::new(move |s: &Arc<S>| (Box::new(s.clone()) as Box<dyn Any>, weigh(s))),
            Box::new(|st: &mut Arc<S>, snap: Box<dyn Any>| {
                if let Ok(prev) = snap.downcast::<Arc<S>>() {
                    *st = *prev;
                }
            }),
        );
    }

    /// Undo/redo scoped to the part of the state reached by `get`/`set` (re-frame's
    /// undo `:path`). State outside the lens is never touched by undo or redo. Each step
    /// weighs `size_of::<U>()`; see [`Engine::enable_undo_lens_weighed`].
    pub fn enable_undo_lens<U: Clone + 'static>(
        &mut self,
        limits: impl Into<HistoryLimits>,
        get: impl Fn(&S) -> U + 'static,
        set: impl Fn(&mut S, U) + 'static,
    ) {
        self.enable_undo_lens_weighed(limits, get, set, |_| size_of::<U>() as u64);
    }

    /// [`Engine::enable_undo_lens`] with `weigh` estimating each step's size.
    pub fn enable_undo_lens_weighed<U: Clone + 'static>(
        &mut self,
        limits: impl Into<HistoryLimits>,
        get: impl Fn(&S) -> U + 'static,
        set: impl Fn(&mut S, U) + 'static,
        weigh: impl Fn(&U) -> u64 + 'static,
    ) {
        self.set_undo(
            limits.into(),
            Box::new(move |s: &Arc<S>| {
                let u = get(s);
                let w = weigh(&u);
                (Box::new(u) as Box<dyn Any>, w)
            }),
            Box::new(move |st: &mut Arc<S>, snap: Box<dyn Any>| {
                if let Ok(u) = snap.downcast::<U>() {
                    set(Arc::make_mut(st), *u);
                }
            }),
        );
    }

    fn set_undo(&mut self, limits: HistoryLimits, capture: Capture<S>, restore: Restore<S>) {
        self.journal.forget_history();
        self.undo = limits.is_enabled().then(|| Undo {
            past: BoundedHistory::new(limits),
            future: Vec::new(),
            capture,
            restore,
            group_depth: 0,
            group_recorded: false,
        });
    }

    /// Change the history limits without clearing it; the oldest steps that no longer fit
    /// are dropped. Has no effect while undo is disabled.
    pub fn set_undo_limits(&mut self, limits: impl Into<HistoryLimits>) {
        let limits = limits.into();
        if !limits.is_enabled() {
            self.journal.forget_history();
            self.undo = None;
        } else if let Some(u) = self.undo.as_mut() {
            u.past.set_limits(limits);
        }
    }

    /// The current history limits ([`HistoryLimits::DISABLED`] without undo).
    pub fn undo_limits(&self) -> HistoryLimits {
        self.undo
            .as_ref()
            .map_or(HistoryLimits::DISABLED, |u| u.past.limits())
    }

    /// Undo steps kept, and their total weight.
    pub fn undo_depth(&self) -> (usize, u64) {
        self.undo
            .as_ref()
            .map_or((0, 0), |u| (u.past.len(), u.past.weight()))
    }

    /// Start an undo group: every undoable change until the matching
    /// [`Engine::end_undo_group`] is one step (the state before the group), undone and
    /// dropped as a unit. Groups nest; only the outermost one records. This is how a
    /// control-protocol `dispatch_batch` becomes one step.
    pub fn begin_undo_group(&mut self) {
        if let Some(u) = self.undo.as_mut() {
            if u.group_depth == 0 {
                u.group_recorded = false;
            }
            u.group_depth += 1;
        }
    }

    /// End the innermost undo group (a no-op without one).
    pub fn end_undo_group(&mut self) {
        if let Some(u) = self.undo.as_mut() {
            u.group_depth = u.group_depth.saturating_sub(1);
        }
    }

    pub fn can_undo(&self) -> bool {
        self.undo.as_ref().is_some_and(|u| !u.past.is_empty())
    }
    pub fn can_redo(&self) -> bool {
        self.undo.as_ref().is_some_and(|u| !u.future.is_empty())
    }

    /// Restore the previous undoable state. Returns whether anything changed.
    pub fn undo(&mut self) -> bool {
        self.step(true)
    }

    /// Re-apply an undone state. Returns whether anything changed.
    pub fn redo(&mut self) -> bool {
        self.step(false)
    }

    fn step(&mut self, back: bool) -> bool {
        let Some(u) = self.undo.as_mut() else {
            return false;
        };
        if (back && u.past.is_empty()) || (!back && u.future.is_empty()) {
            return false;
        }
        // The app's capture and restore run on copies, so the state and the other steps are
        // intact if one panics. The step whose restore panicked is spent.
        let (current, weight) = (u.capture)(&self.state);
        let target = if back {
            u.past.pop()
        } else {
            u.future.pop().map(|(t, _)| t)
        };
        let Some(target) = target else { return false };
        let mut next = self.state.clone();
        (u.restore)(&mut next, target);
        let changed = !Arc::ptr_eq(&next, &self.state) && *next != *self.state;
        let journaled = !self.marks.is_empty();
        let old = std::mem::replace(&mut self.state, next);
        if journaled {
            self.journal.replaced(old);
        }
        if back {
            u.future.push((current, weight));
            if journaled {
                self.journal.history_changed(HistoryChange::Undone);
            }
        } else if journaled {
            let trimmed = &mut self.journal.trimmed;
            let trimmed = u.past.push_with(current, weight, |step| trimmed.push(step));
            self.journal
                .history_changed(HistoryChange::Redone { trimmed });
        } else {
            u.past.push(current, weight);
        }
        // A change after an undo or redo inside a group starts a new step.
        u.group_recorded = false;
        changed
    }

    /// Process queued events until the queue is empty, with a fresh cascade budget.
    pub fn process(&mut self, cofx: &Coeffects) -> Outcome {
        let mut budget = self.cascade_limit;
        self.process_with_budget(cofx, &mut budget)
    }

    /// Process queued events, spending from `budget` (shared across calls, so loops that go
    /// through effects and back are caught too). When the budget runs out the remaining queue
    /// **and this batch's effects** are dropped and an error is reported, instead of hanging.
    pub fn process_with_budget(&mut self, cofx: &Coeffects, budget: &mut usize) -> Outcome {
        self.process_with_first::<UndoEvent>(None, cofx, budget, &mut DirtyKeys::default())
    }

    pub(crate) fn process_with_first<E: Event<S>>(
        &mut self,
        mut first: Option<E>,
        cofx: &Coeffects,
        budget: &mut usize,
        dirty: &mut DirtyKeys,
    ) -> Outcome {
        let mut effects = Vec::new();
        let mut processed = 0;
        let mut any_change = false;
        let mut error = None;
        let mut panics = Vec::new();
        while first.is_some() || !self.queue.is_empty() {
            if *budget == 0 {
                self.queue.clear();
                effects.clear();
                error = Some(EngineError::CascadeLimit {
                    limit: self.cascade_limit,
                });
                break;
            }
            *budget -= 1;
            processed += 1;
            any_change |= if let Some(event) = first.take() {
                let action = self.action();
                self.process_event(Typed(event), action, dirty, &mut effects, cofx, &mut panics)
            } else if let Some((action, event)) = self.queue.pop_front() {
                self.process_event(event, action, dirty, &mut effects, cofx, &mut panics)
            } else {
                break;
            };
        }
        if error.is_none() {
            error = panics.last().map(Caught::error);
        }
        Outcome {
            changed: any_change,
            processed,
            effects,
            error,
            panics,
        }
    }

    /// Process one event as a unit: if its handler panics, the state, the history, the queue
    /// and the effects are as they were before it. Returns whether the state changed.
    fn process_event(
        &mut self,
        event: impl Process<S>,
        action: u32,
        dirty: &mut DirtyKeys,
        effects: &mut Vec<Effect>,
        cofx: &Coeffects,
        panics: &mut Vec<Caught>,
    ) -> bool {
        self.seq += 1;
        let (journaled, queued, produced) = (self.journal.len(), self.queue.len(), effects.len());
        let changed = match catch_panic(|| self.apply_event(event, action, dirty, effects, cofx)) {
            Ok((changed, None)) => changed,
            Ok((changed, Some((record, before)))) => {
                for i in &mut self.interceptors {
                    if let Err(payload) = catch_panic(|| i.after(&record, &before, &self.state)) {
                        panics.push(Caught {
                            boundary: "store interceptor",
                            action: 0,
                            payload,
                        });
                    }
                }
                changed
            }
            Err(payload) => {
                self.undo_journal(journaled);
                self.queue.truncate(queued);
                effects.truncate(produced);
                panics.push(Caught {
                    boundary: "event handler",
                    action,
                    payload,
                });
                false
            }
        };
        if self.marks.is_empty() {
            self.journal.clear();
        } else if action < self.action() {
            // An event from before the running action, processed during it, stands if the
            // action fails, provided the action had not written yet.
            let end = self.journal.len();
            for mark in &mut self.marks {
                if mark.action > action && mark.journal == journaled {
                    mark.journal = end;
                }
            }
        }
        changed
    }

    /// Run the handler and publish what it wrote. All host code runs before the first change
    /// that is not in the journal.
    fn apply_event(
        &mut self,
        event: impl Process<S>,
        action: u32,
        dirty: &mut DirtyKeys,
        effects: &mut Vec<Effect>,
        cofx: &Coeffects,
    ) -> (bool, Option<(EventRecord, Arc<S>)>) {
        let description = (!self.interceptors.is_empty()).then(|| event.describe());
        let (history_step, source) = (event.history_step(), event.source());
        let (undoable, compare) = (event.undoable(), event.compare_state());
        // Keep an old snapshot only when undo or an interceptor observes it;
        // holding one would make a keyed write copy the whole state. Shared
        // snapshots are still protected by `Arc::make_mut`.
        let before = ((undoable && self.undo.is_some()) || description.is_some())
            .then(|| self.state.clone());
        let changed = if let Some(step) = history_step {
            dirty.all = true;
            self.step(step == HistoryStep::Undo)
        } else {
            let mut fx = Fx {
                state: &mut self.state,
                candidate: None,
                direct: before.is_none(),
                changed_in_place: false,
                dirty,
                journal: &mut self.journal,
                effects,
                queue: &mut self.queue,
                action,
                cofx,
                source,
            };
            event.handle(&mut fx);
            // Without an in-place write the state is still the old one, so a
            // candidate is compared with it. An equal one is dropped, which keeps the
            // original snapshot and needs no new Arc.
            let in_place = fx.changed_in_place;
            let candidate = fx
                .candidate
                .take()
                .filter(|candidate| in_place || !compare || **fx.state != *candidate);
            let changed = in_place || candidate.is_some();
            let mut step = None;
            if changed
                && undoable
                && let (Some(u), Some(before)) = (self.undo.as_ref(), before.as_ref())
                && !(u.group_depth > 0 && u.group_recorded)
            {
                step = Some((u.capture)(before));
            }
            if let Some(candidate) = candidate {
                let old = std::mem::replace(&mut self.state, Arc::new(candidate));
                if !self.marks.is_empty() {
                    self.journal.replaced(old);
                }
            }
            if changed && undoable && before.is_some() {
                self.record_step(step);
            }
            changed
        };
        let record = description.zip(before).map(|(description, before)| {
            let record = EventRecord {
                seq: self.seq,
                description,
                changed,
                source,
            };
            (record, before)
        });
        (changed, record)
    }

    /// Record an undoable change: `step` is the state before it, or `None` if its group has
    /// one. Either way there is nothing left to redo.
    fn record_step(&mut self, step: Option<Step>) {
        let Some(u) = self.undo.as_mut() else { return };
        let pushed = step.is_some();
        if self.marks.is_empty() {
            if let Some((snapshot, weight)) = step {
                u.past.push(snapshot, weight);
            }
            u.future.clear();
        } else {
            let journal = &mut self.journal;
            let trimmed = step.map_or(0, |(snapshot, weight)| {
                u.past
                    .push_with(snapshot, weight, |step| journal.trimmed.push(step))
            });
            let redo = u.future.len();
            journal.redo.append(&mut u.future);
            journal.history_changed(HistoryChange::Recorded {
                pushed,
                trimmed,
                redo,
            });
        }
        if pushed {
            u.group_recorded = u.group_depth > 0;
        }
    }
}

impl<S: Clone + PartialEq + 'static> Event<S> for UndoEvent {
    fn handle(self, _: &mut Fx<'_, S>) {}
    fn undoable(&self) -> bool {
        false
    }
    fn history_step(&self) -> Option<HistoryStep> {
        Some(HistoryStep::Undo)
    }
}

impl<S: Clone + PartialEq + 'static> Event<S> for RedoEvent {
    fn handle(self, _: &mut Fx<'_, S>) {}
    fn undoable(&self) -> bool {
        false
    }
    fn history_step(&self) -> Option<HistoryStep> {
        Some(HistoryStep::Redo)
    }
}

impl<S: 'static> DispatchLater<S> {
    #[doc(hidden)]
    pub fn into_queued(self) -> Queued<S> {
        self.event.into_queued()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct S {
        n: i32,
        log: Vec<&'static str>,
    }

    #[derive(Debug)]
    struct Add(i32);
    impl Event<S> for Add {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.update(|s| s.n += self.0);
        }
    }

    #[derive(Debug)]
    struct Chain;
    impl Event<S> for Chain {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.update(|s| s.log.push("chain"));
            fx.dispatch(Note("a"));
            fx.dispatch(Note("b"));
        }
    }

    #[derive(Debug)]
    struct Note(&'static str);
    impl Event<S> for Note {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.update(|s| s.log.push(self.0));
        }
    }

    #[derive(Debug)]
    struct Noop;
    impl Event<S> for Noop {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.update(|s| s.n += 0);
        }
    }

    #[derive(Debug)]
    struct Loop;
    impl Event<S> for Loop {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.dispatch(Loop);
        }
    }

    #[derive(Debug, PartialEq)]
    struct Save(i32);
    #[derive(Debug)]
    struct Persist;
    impl Event<S> for Persist {
        fn handle(self, fx: &mut Fx<'_, S>) {
            let n = fx.state().n;
            fx.effect(Save(n));
            if let Some(tag) = fx.cofx::<&'static str>() {
                let tag = *tag;
                fx.update(|s| s.log.push(tag));
            }
        }
    }

    #[derive(Debug)]
    struct Silent(i32);
    impl Event<S> for Silent {
        fn handle(self, fx: &mut Fx<'_, S>) {
            fx.update(|s| s.n = self.0);
        }
        fn undoable(&self) -> bool {
            false
        }
    }

    fn run(e: &mut Engine<S>) -> Outcome {
        e.process(&Coeffects::default())
    }

    #[test]
    fn handlers_update_state_fifo_with_nested_dispatch() {
        let mut e = Engine::new(S::default());
        e.dispatch(Chain);
        e.dispatch(Note("c"));
        let out = run(&mut e);
        assert!(out.changed);
        assert_eq!(out.processed, 4);
        assert_eq!(
            e.state().log,
            vec!["chain", "c", "a", "b"],
            "queued events run after earlier ones"
        );
    }

    #[test]
    fn noop_update_is_not_a_change_and_keeps_allocation() {
        let mut e = Engine::new(S::default());
        let before = e.state().clone();
        e.dispatch(Noop);
        let out = run(&mut e);
        assert!(!out.changed);
        assert!(Arc::ptr_eq(&before, e.state()));
    }

    #[test]
    fn effects_are_data_and_coeffects_are_injected() {
        let mut e = Engine::new(S {
            n: 7,
            ..Default::default()
        });
        e.dispatch(Persist);
        let mut cofx = Coeffects::default();
        cofx.provide::<&'static str>("injected");
        let out = e.process(&cofx);
        assert_eq!(out.effects.len(), 1);
        assert_eq!(out.effects[0].value.downcast_ref::<Save>(), Some(&Save(7)));
        assert!(out.effects[0].name.ends_with("Save"));
        assert_eq!(e.state().log, vec!["injected"]);
    }

    #[test]
    fn cascade_limit_stops_dispatch_loops() {
        let mut e = Engine::new(S::default());
        e.cascade_limit = 100;
        e.dispatch(Loop);
        let out = run(&mut e);
        assert_eq!(out.error, Some(EngineError::CascadeLimit { limit: 100 }));
        assert!(!e.has_pending(), "queue dropped, not left to loop again");
    }

    #[test]
    fn undo_redo_and_non_undoable_events() {
        let mut e = Engine::new(S::default());
        e.enable_undo(2);
        for n in [1, 2, 3] {
            e.dispatch(Add(n));
        }
        run(&mut e);
        assert_eq!(e.state().n, 6);
        e.dispatch(UndoEvent);
        run(&mut e);
        assert_eq!(e.state().n, 3);
        e.dispatch(UndoEvent);
        e.dispatch(UndoEvent); // limit 2: third undo is a no-op
        run(&mut e);
        assert_eq!(e.state().n, 1);
        e.dispatch(RedoEvent);
        run(&mut e);
        assert_eq!(e.state().n, 3);
        e.dispatch(Silent(50));
        run(&mut e);
        assert!(e.can_redo(), "non-undoable change keeps redo history");
        e.dispatch(Add(1));
        run(&mut e);
        assert!(!e.can_redo(), "a new undoable change clears redo");
        let mut plain = Engine::new(S::default());
        plain.dispatch(UndoEvent);
        assert!(!run(&mut plain).changed, "undo without history is a no-op");
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Doc {
        title: String,
        loaded: Vec<i32>,
        big: Arc<Vec<u8>>,
    }

    #[derive(Debug)]
    struct Rename(&'static str);
    impl Event<Doc> for Rename {
        fn handle(self, fx: &mut Fx<'_, Doc>) {
            fx.update(|d| d.title = self.0.into());
        }
    }

    #[derive(Debug)]
    struct Loaded(i32);
    impl Event<Doc> for Loaded {
        fn handle(self, fx: &mut Fx<'_, Doc>) {
            fx.update(|d| d.loaded.push(self.0));
        }
        fn undoable(&self) -> bool {
            false
        }
    }

    #[test]
    fn lens_undo_never_reverts_state_outside_the_lens() {
        let mut e = Engine::new(Doc::default());
        e.enable_undo_lens(10, |d: &Doc| d.title.clone(), |d: &mut Doc, t| d.title = t);
        e.dispatch(Rename("a"));
        e.dispatch(Loaded(1));
        e.dispatch(UndoEvent);
        e.process(&Coeffects::default());
        assert_eq!(e.state().title, "");
        assert_eq!(e.state().loaded, vec![1], "loaded data survives undo");
        e.dispatch(Loaded(2));
        e.dispatch(RedoEvent);
        e.process(&Coeffects::default());
        assert_eq!(e.state().title, "a");
        assert_eq!(
            e.state().loaded,
            vec![1, 2],
            "redo doesn't resurrect stale data"
        );
    }

    #[test]
    fn whole_state_undo_caveat_is_real_and_documented() {
        let mut e = Engine::new(Doc::default());
        e.enable_undo(10);
        e.dispatch(Rename("a"));
        e.dispatch(Loaded(1));
        e.dispatch(UndoEvent);
        e.process(&Coeffects::default());
        assert!(
            e.state().loaded.is_empty(),
            "whole-state undo reverts everything (see enable_undo docs)"
        );
    }

    #[test]
    fn undo_limit_zero_disables_and_reenabling_clears() {
        let mut e = Engine::new(S::default());
        e.enable_undo(0);
        e.dispatch(Add(1));
        run(&mut e);
        assert!(!e.can_undo());
        e.enable_undo(5);
        e.dispatch(Add(1));
        run(&mut e);
        assert!(e.can_undo());
        e.enable_undo(5);
        assert!(!e.can_undo(), "re-enabling replaces history");
    }

    #[test]
    fn structurally_shared_fields_are_not_deep_cloned() {
        let big = Arc::new(vec![0u8; 1_000_000]);
        let mut e = Engine::new(Doc {
            big: big.clone(),
            ..Default::default()
        });
        e.enable_undo(10);
        e.dispatch(Rename("x"));
        run_doc(&mut e);
        assert!(
            Arc::ptr_eq(&e.state().big, &big),
            "Arc field shared, not copied, by update + undo snapshot"
        );
    }

    fn run_doc(e: &mut Engine<Doc>) -> Outcome {
        e.process(&Coeffects::default())
    }

    #[test]
    fn compare_state_opt_out_trusts_update() {
        #[derive(Debug)]
        struct Hot;
        impl Event<S> for Hot {
            fn handle(self, fx: &mut Fx<'_, S>) {
                fx.update(|s| s.n += 0);
            }
            fn compare_state(&self) -> bool {
                false
            }
        }
        let mut e = Engine::new(S::default());
        e.dispatch(Hot);
        assert!(
            run(&mut e).changed,
            "no comparison: update is trusted as a change"
        );
    }

    #[test]
    fn shared_budget_catches_loops_across_process_calls_and_drops_effects() {
        #[derive(Debug)]
        struct Ping;
        impl Event<S> for Ping {
            fn handle(self, fx: &mut Fx<'_, S>) {
                fx.effect(Save(0));
            }
        }
        let mut e = Engine::new(S::default());
        e.cascade_limit = 10;
        let mut budget = 10;
        let mut errors = 0;
        for _ in 0..50 {
            // Simulates an effect handler that dispatches Ping again.
            e.dispatch(Ping);
            let out = e.process_with_budget(&Coeffects::default(), &mut budget);
            if out.error.is_some() {
                errors += 1;
                assert!(
                    out.effects.is_empty(),
                    "effects of the aborted batch are dropped"
                );
                break;
            }
        }
        assert_eq!(errors, 1);
    }

    struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<EventRecord>>>);
    impl Interceptor<S> for Recorder {
        fn after(&mut self, record: &EventRecord, before: &Arc<S>, after: &Arc<S>) {
            assert_eq!(record.changed, before != after);
            self.0.borrow_mut().push(record.clone());
        }
    }

    #[test]
    fn interceptors_see_every_event_with_snapshots() {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut e = Engine::new(S::default());
        e.add_interceptor(Recorder(log.clone()));
        e.dispatch(Add(2));
        e.dispatch(Noop);
        run(&mut e);
        let log = log.borrow();
        assert_eq!(log.len(), 2);
        assert_eq!(
            (log[0].seq, log[0].changed, log[0].description.as_str()),
            (1, true, "Add(2)")
        );
        assert!(!log[1].changed);
    }

    #[test]
    fn dispatch_later_is_an_effect() {
        #[derive(Debug)]
        struct Later;
        impl Event<S> for Later {
            fn handle(self, fx: &mut Fx<'_, S>) {
                fx.dispatch_later(Duration::from_millis(5), Add(1));
            }
        }
        let mut e = Engine::new(S::default());
        e.dispatch(Later);
        let out = run(&mut e);
        let later = out
            .effects
            .into_iter()
            .next()
            .and_then(|b| b.value.downcast::<DispatchLater<S>>().ok())
            .map(|l| *l);
        let Some(later) = later else {
            panic!("expected DispatchLater")
        };
        assert_eq!(later.delay, Duration::from_millis(5));
        e.dispatch_queued(later.into_queued());
        run(&mut e);
        assert_eq!(e.state().n, 1);
    }

    fn apply(e: &mut Engine<S>, events: &[i32]) {
        for &n in events {
            e.dispatch(Add(n));
            run(e);
        }
    }

    fn undo_all(e: &mut Engine<S>) -> Vec<i32> {
        let mut seen = Vec::new();
        while e.undo() {
            seen.push(e.state().n);
        }
        seen
    }

    #[test]
    fn weight_limit_drops_the_oldest_steps() {
        let mut e = Engine::new(S::default());
        // Every step weighs 10, so a cap of 25 keeps two.
        e.enable_undo_weighed(HistoryLimits::steps(100).with_max_weight(25), |_| 10);
        apply(&mut e, &[1, 1, 1, 1]);
        assert_eq!(e.undo_depth(), (2, 20));
        assert_eq!(undo_all(&mut e), [3, 2]);
    }

    #[test]
    fn a_step_heavier_than_the_cap_is_still_undoable() {
        let mut e = Engine::new(S::default());
        // A step weighs the `n` it restores.
        e.enable_undo_weighed(HistoryLimits::steps(100).with_max_weight(10), |s| {
            s.n.unsigned_abs().into()
        });
        apply(&mut e, &[1, 1, 48, 10]); // steps restore 0, 1, 2, 50
        assert_eq!(
            e.undo_depth(),
            (1, 50),
            "the heavy newest step is kept alone"
        );
        assert_eq!(undo_all(&mut e), [50]);
        assert!(e.can_redo());
    }

    #[test]
    fn default_estimate_is_the_scope_size() {
        let mut e = Engine::new(S::default());
        let step = size_of::<S>() as u64;
        e.enable_undo(HistoryLimits::steps(100).with_max_weight(step * 3));
        apply(&mut e, &[1, 1, 1, 1, 1]);
        assert_eq!(e.undo_depth(), (3, step * 3));
        let mut e = Engine::new(S::default());
        e.enable_undo_lens(
            HistoryLimits::steps(100).with_max_weight(4),
            |s| s.n,
            |s, n| s.n = n,
        );
        apply(&mut e, &[1, 1, 1]);
        assert_eq!(e.undo_depth(), (1, 4), "an i32 lens step weighs four bytes");
    }

    #[test]
    fn a_group_is_one_step_and_is_dropped_as_a_unit() {
        let mut e = Engine::new(S::default());
        e.enable_undo(2);
        apply(&mut e, &[1]);
        e.begin_undo_group();
        apply(&mut e, &[1, 1, 1]);
        e.end_undo_group();
        assert_eq!(e.undo_depth().0, 2);
        // A third step evicts the oldest one, never part of the group.
        apply(&mut e, &[10]);
        assert_eq!(e.undo_depth().0, 2);
        assert_eq!(undo_all(&mut e), [4, 1], "the group undoes at once");
        // One more step evicts the whole group.
        let mut e = Engine::new(S::default());
        e.enable_undo(2);
        e.begin_undo_group();
        apply(&mut e, &[1, 1, 1]);
        e.end_undo_group();
        apply(&mut e, &[1, 1]);
        assert_eq!(undo_all(&mut e), [4, 3]);
    }

    #[test]
    fn a_group_straddling_the_weight_cap_stays_whole() {
        let mut e = Engine::new(S::default());
        e.enable_undo_weighed(HistoryLimits::steps(100).with_max_weight(15), |_| 10);
        apply(&mut e, &[1]);
        e.begin_undo_group();
        // Recorded singly these would be three steps of 30; grouped they are one of 10.
        apply(&mut e, &[1, 1, 1]);
        e.end_undo_group();
        assert_eq!(
            e.undo_depth(),
            (1, 10),
            "the older step went, the group stayed"
        );
        assert_eq!(undo_all(&mut e), [1]);
    }

    #[test]
    fn nested_groups_record_once_and_empty_groups_record_nothing() {
        let mut e = Engine::new(S::default());
        e.enable_undo(10);
        e.begin_undo_group();
        e.end_undo_group();
        assert!(!e.can_undo());
        e.begin_undo_group();
        apply(&mut e, &[1]);
        e.begin_undo_group();
        apply(&mut e, &[1]);
        e.end_undo_group();
        apply(&mut e, &[1]);
        e.end_undo_group();
        e.end_undo_group(); // unbalanced end is ignored
        apply(&mut e, &[1]);
        assert_eq!(undo_all(&mut e), [3, 0]);
    }

    #[test]
    fn set_undo_limits_trims_without_clearing() {
        let mut e = Engine::new(S::default());
        e.enable_undo(10);
        apply(&mut e, &[1, 1, 1, 1]);
        e.set_undo_limits(2);
        assert_eq!(e.undo_limits(), HistoryLimits::steps(2));
        assert_eq!(undo_all(&mut e), [3, 2]);
        e.set_undo_limits(HistoryLimits::DISABLED);
        assert!(!e.can_undo() && !e.can_redo());
    }
}
