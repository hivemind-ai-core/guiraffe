//! How to take back what an event, or a run of events, wrote.
//!
//! Handlers write a store's state in place when nothing shares it, so there is no old state to
//! go back to. The journal keeps the inverse of each such write instead: the value it
//! replaced, moved out rather than cloned. Whole-state replacements keep the old `Arc`, and
//! history steps keep what they dropped. Logs are reused, so once a store has seen its kinds
//! of write, journaling allocates nothing.

use std::{any::Any, any::TypeId, sync::Arc};

/// Puts one overwritten part of the state back.
pub(crate) trait Inverse<S>: 'static {
    fn undo(self, state: &mut S);
}

trait Log<S> {
    fn undo_last(&mut self, state: &mut S);
    fn clear(&mut self);
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

struct TypedLog<I>(Vec<I>);

impl<S, I: Inverse<S>> Log<S> for TypedLog<I> {
    fn undo_last(&mut self, state: &mut S) {
        if let Some(inverse) = self.0.pop() {
            inverse.undo(state);
        }
    }
    fn clear(&mut self) {
        self.0.clear();
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A history snapshot and its weight.
pub(crate) type Step = (Box<dyn Any>, u64);

/// What one event did to the undo history.
#[derive(Clone, Copy)]
pub(crate) enum HistoryChange {
    /// It recorded a step (or joined its group's), dropping `trimmed` old steps and `redo`
    /// redo steps, kept in the journal.
    Recorded {
        pushed: bool,
        trimmed: usize,
        redo: usize,
    },
    Undone,
    Redone {
        trimmed: usize,
    },
}

/// What [`Journal::undo_last`] did.
pub(crate) enum Undone {
    /// The state was put back.
    State,
    /// The caller puts the history back (`None` if it was replaced since).
    History(Option<HistoryChange>),
}

#[derive(Clone, Copy)]
enum Entry {
    /// The last inverse in this log.
    InPlace(usize),
    Replaced,
    History,
}

pub(crate) struct Journal<S> {
    logs: Vec<(TypeId, Box<dyn Log<S>>)>,
    order: Vec<Entry>,
    states: Vec<Arc<S>>,
    history: Vec<HistoryChange>,
    /// Steps trimmed off the old end of the history, oldest first per change.
    pub(crate) trimmed: Vec<Step>,
    /// Redo steps cleared by a change.
    pub(crate) redo: Vec<Step>,
}

impl<S> Default for Journal<S> {
    fn default() -> Self {
        Self {
            // Allocated with the store, not by its first edit.
            logs: Vec::with_capacity(4),
            order: Vec::with_capacity(8),
            states: Vec::new(),
            history: Vec::new(),
            trimmed: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl<S: Clone + 'static> Journal<S> {
    pub(crate) fn len(&self) -> usize {
        self.order.len()
    }

    /// Record the inverse of a write made in place.
    pub(crate) fn wrote<I: Inverse<S>>(&mut self, inverse: I) {
        let ty = TypeId::of::<I>();
        let index = match self.logs.iter().position(|(logged, _)| *logged == ty) {
            Some(index) => index,
            None => {
                self.logs.push((ty, Box::new(TypedLog::<I>(Vec::new()))));
                self.logs.len() - 1
            }
        };
        if let Some(log) = self.logs[index]
            .1
            .as_any_mut()
            .downcast_mut::<TypedLog<I>>()
        {
            log.0.push(inverse);
            self.order.push(Entry::InPlace(index));
        }
    }

    /// Record that the whole state replaced `old`.
    pub(crate) fn replaced(&mut self, old: Arc<S>) {
        self.states.push(old);
        self.order.push(Entry::Replaced);
    }

    pub(crate) fn history_changed(&mut self, change: HistoryChange) {
        self.history.push(change);
        self.order.push(Entry::History);
    }

    /// Take back the newest change, if there are more than `keep`.
    pub(crate) fn undo_last(&mut self, keep: usize, state: &mut Arc<S>) -> Option<Undone> {
        if self.order.len() <= keep {
            return None;
        }
        Some(match self.order.pop()? {
            Entry::InPlace(index) => {
                self.logs[index].1.undo_last(Arc::make_mut(state));
                Undone::State
            }
            Entry::Replaced => {
                if let Some(old) = self.states.pop() {
                    *state = old;
                }
                Undone::State
            }
            Entry::History => Undone::History(self.history.pop()),
        })
    }

    /// Everything so far stands.
    pub(crate) fn clear(&mut self) {
        for entry in self.order.drain(..) {
            if let Entry::InPlace(index) = entry {
                self.logs[index].1.clear();
            }
        }
        self.states.clear();
        self.forget_history();
    }

    /// The history was replaced: its changes can no longer be taken back.
    pub(crate) fn forget_history(&mut self) {
        // Entries stay in `order`, where `undo_last` finds no change for them, so positions
        // taken before this still hold.
        self.history.clear();
        self.trimmed.clear();
        self.redo.clear();
    }
}
