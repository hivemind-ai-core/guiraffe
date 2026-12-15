// Added for GUIraffe (see vendor/README.md).
//! Globals overridden for a subtree: a theme for one panel, say.
//!
//! A [`GlobalScope`] holds values for some global types. The app keeps it
//! under a [`GlobalScopeId`] ([`App::insert_global_scope`]). While a scope is
//! active ([`enter_global_scope`] until the matching [`leave_global_scope`]),
//! [`App::global`] and [`App::try_global`] answer from it for the types it
//! holds and from the app's globals for the rest. [`App::global_mut`] and
//! [`App::set_global`] always reach the app's own global.
//!
//! The active id is one thread-local word, so code outside any scope pays one
//! comparison per global read, and entering a scope allocates nothing once
//! the stack has grown to its depth. An element enters its scope around each
//! phase of its children; a view built again on its own is put back in the
//! scope it was laid out in by the embedder's [`crate::InheritedState`] word,
//! which carries the id.
//!
//! Ids are never reused, so an id captured in a retained layout never names
//! another scope later. A removed scope's id reads the app's globals.

use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    num::NonZeroU32,
};

use crate::{App, Global};

/// Values for some global types, put in effect for a subtree.
#[derive(Default)]
pub struct GlobalScope {
    values: Vec<(TypeId, Box<dyn Any>)>,
}

impl GlobalScope {
    /// An empty scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the global of type `G` with `value` (replacing an earlier one).
    pub fn with<G: Global>(mut self, value: G) -> Self {
        let id = TypeId::of::<G>();
        let value: Box<dyn Any> = Box::new(value);
        match self.values.iter_mut().find(|(type_id, _)| *type_id == id) {
            Some(slot) => slot.1 = value,
            None => self.values.push((id, value)),
        }
        self
    }

    /// The value it holds for `G`.
    #[inline]
    pub fn get<G: Global>(&self) -> Option<&G> {
        let id = TypeId::of::<G>();
        self.values
            .iter()
            .find(|(type_id, _)| *type_id == id)
            .and_then(|(_, value)| value.downcast_ref::<G>())
    }
}

/// Names a [`GlobalScope`] the app keeps. Never `0`, so `0` can stand for "no
/// scope" in a packed word ([`GlobalScopeId::to_raw`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalScopeId(NonZeroU32);

impl GlobalScopeId {
    /// The id as a nonzero number.
    pub fn to_raw(self) -> u32 {
        self.0.get()
    }

    /// The id [`GlobalScopeId::to_raw`] gave `raw`; `None` for `0`.
    pub fn from_raw(raw: u32) -> Option<Self> {
        NonZeroU32::new(raw).map(Self)
    }
}

/// The scopes an app keeps.
#[derive(Default)]
pub(crate) struct GlobalScopes {
    next: u32,
    scopes: collections::FxHashMap<u32, GlobalScope>,
}

thread_local! {
    /// The active scope's raw id, `0` for none.
    static ACTIVE: Cell<u32> = const { Cell::new(0) };
    /// The ids the active ones were entered over.
    static OUTER: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Makes `scope` the active scope (`None`: no scope, the app's globals), until
/// the matching [`leave_global_scope`].
pub fn enter_global_scope(scope: Option<GlobalScopeId>) {
    let raw = scope.map_or(0, GlobalScopeId::to_raw);
    let outer = ACTIVE.replace(raw);
    OUTER.with(|stack| stack.borrow_mut().push(outer));
}

/// Ends the innermost [`enter_global_scope`].
pub fn leave_global_scope() {
    let outer = OUTER.with(|stack| stack.borrow_mut().pop());
    ACTIVE.set(outer.unwrap_or(0));
}

/// The active scope, if any.
#[inline]
pub fn active_global_scope() -> Option<GlobalScopeId> {
    GlobalScopeId::from_raw(ACTIVE.get())
}

impl App {
    /// Keeps `scope`, returning the id to enter it with. See [`crate::global_scope`]
    /// (module docs) for how scopes apply.
    pub fn insert_global_scope(&mut self, scope: GlobalScope) -> GlobalScopeId {
        let scopes = &mut self.global_scopes;
        // Ids are not reused; skip 0 when the counter wraps.
        scopes.next = scopes.next.wrapping_add(1).max(1);
        let raw = scopes.next;
        scopes.scopes.insert(raw, scope);
        GlobalScopeId(NonZeroU32::new(raw).unwrap_or(NonZeroU32::MIN))
    }

    /// Drops the scope `id` names, returning it. Reads in it then go to the app's
    /// globals.
    pub fn remove_global_scope(&mut self, id: GlobalScopeId) -> Option<GlobalScope> {
        self.global_scopes.scopes.remove(&id.to_raw())
    }

    /// The scope `id` names, if the app still keeps it.
    pub fn global_scope(&self, id: GlobalScopeId) -> Option<&GlobalScope> {
        self.global_scopes.scopes.get(&id.to_raw())
    }

    /// The active scope's value for `G`, if a scope is active and holds one.
    #[inline]
    pub(crate) fn scoped_global<G: Global>(&self) -> Option<&G> {
        let raw = ACTIVE.get();
        if raw == 0 {
            return None;
        }
        self.global_scopes.scopes.get(&raw)?.get::<G>()
    }
}
