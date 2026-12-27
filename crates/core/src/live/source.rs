//! What a view can watch, and the set of sources one view watches.

use super::{LiveCell, LivePulse, LiveRing, LiveValue};
use guiraffe_gpui::{App, Entity, EntityId};
use std::{cell::RefCell, rc::Rc};

/// A live source a view can watch: a [`LiveCell`], [`LiveRing`] or [`LivePulse`]. A write
/// wakes the views watching it.
pub trait LiveSource: 'static {
    fn watch(&self, view: EntityId, cx: &mut App);
    fn unwatch(&self, view: EntityId, cx: &mut App);
    /// Another handle to the same source.
    fn erased(&self) -> Box<dyn LiveSource>;
}

macro_rules! source {
    ([$($g:tt)*] $t:ty) => {
        impl<$($g)*> LiveSource for $t {
            fn watch(&self, view: EntityId, cx: &mut App) {
                <$t>::watch(self, view, cx)
            }
            fn unwatch(&self, view: EntityId, cx: &mut App) {
                <$t>::unwatch(self, view, cx)
            }
            fn erased(&self) -> Box<dyn LiveSource> {
                Box::new(self.clone())
            }
        }
    };
}
source!([T: LiveValue] LiveCell<T>);
source!([T: LiveValue] LiveRing<T>);
source!([] LivePulse);

/// The sources one view watches. They are unwatched when the view is released, so a dropped
/// view leaves no watcher behind.
#[derive(Clone)]
pub struct Watched {
    view: EntityId,
    sources: Rc<RefCell<Vec<Box<dyn LiveSource>>>>,
}

impl Watched {
    /// Watches nothing yet, for `view`.
    pub fn new<T: 'static>(view: &Entity<T>, cx: &mut App) -> Self {
        let watched = Self {
            view: view.entity_id(),
            sources: Rc::default(),
        };
        let held = watched.clone();
        cx.observe_release(view, move |_, cx| held.clear(cx))
            .detach();
        watched
    }

    /// Wakes the view whenever `source` is written.
    pub fn add(&self, source: &dyn LiveSource, cx: &mut App) {
        source.watch(self.view, cx);
        self.sources.borrow_mut().push(source.erased());
    }

    /// Stops watching every source.
    pub fn clear(&self, cx: &mut App) {
        let sources = std::mem::take(&mut *self.sources.borrow_mut());
        for source in sources {
            source.unwatch(self.view, cx);
        }
    }
}
