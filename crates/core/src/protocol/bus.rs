//! The registry of targets and the synchronous action bus over it.
use super::{
    Action, ActionCall, ActionContext, ActionError, ActionSpec, Batch, BatchError, Capabilities,
    ControlId, ControlInfo, ControlSnapshot, Drive, Group, Interceptor, Observe, Outcome, Outcomes,
    Source, Target, report_gesture,
    transaction::{Transaction, transact},
};
use crate::widget_value::Value;
use guiraffe_gpui::{
    AnyWindowHandle, App, AppContext, Entity, Global, PanicPayload, PanicPolicy, SharedString,
    Window, WindowId, catch_panic,
};
use rustc_hash::FxHashMap;
use std::{cell::Cell, panic::Location, rc::Rc};

/// Where an action runs: from whom, and in which window.
struct Place<'a> {
    source: Source,
    /// The command that is being run, if one is.
    command: Option<&'a str>,
    window: Option<&'a mut Window>,
    /// The window the target is registered in, also when it cannot be entered.
    handle: Option<AnyWindowHandle>,
}

impl Place<'_> {
    fn reborrow(&mut self) -> Place<'_> {
        Place {
            source: self.source,
            command: self.command,
            window: self.window.as_deref_mut(),
            handle: self.handle,
        }
    }
    fn call<'a>(&'a self, control: Option<ControlId>, action: &'a Action) -> ActionCall<'a> {
        ActionCall {
            control,
            command: self.command,
            action,
            source: self.source,
            window: self.window.as_deref(),
        }
    }
    fn group(&self, id: ControlId, len: usize) -> Group<'_> {
        Group {
            id,
            source: self.source,
            len,
            window: self.window.as_deref(),
        }
    }
}

/// One all-or-nothing piece of work, and the panics caught during it. They are reported last,
/// because reporting goes on unwinding under [`PanicPolicy::Propagate`].
struct Unit {
    /// `None` once it was rolled back.
    transaction: Option<Transaction>,
    panics: Vec<(&'static str, PanicPayload)>,
}

impl Unit {
    fn begin() -> Self {
        Self {
            transaction: Some(Transaction::begin()),
            panics: Vec::new(),
        }
    }
    /// Take back what the work wrote.
    #[cold]
    fn fail(&mut self, boundary: &'static str, payload: PanicPayload, cx: &mut App) {
        if let Some(transaction) = self.transaction.take() {
            transaction.roll_back(cx);
        }
        self.panics.push((boundary, payload));
    }
    /// An observing hook's panic does not undo the action it observed.
    fn contain_hook(&mut self, hook: impl FnOnce()) {
        if let Err(payload) = catch_panic(hook) {
            self.panics.push(("action interceptor", payload));
        }
    }
    /// Keep what was written, unless the work failed. Returns whether it stands.
    fn close(&mut self, cx: &mut App) -> bool {
        match self.transaction.take() {
            Some(transaction) => {
                transaction.commit(cx);
                true
            }
            None => false,
        }
    }
    fn report(self, cx: &mut App) {
        if !self.panics.is_empty() {
            self.report_panics(cx);
        }
    }
    #[cold]
    fn report_panics(self, cx: &mut App) {
        for (boundary, payload) in self.panics {
            cx.report_panic(boundary, payload);
        }
    }
}

trait Endpoint {
    fn apply(
        &self,
        action: &Action,
        place: Place<'_>,
        cx: &mut App,
    ) -> Result<Outcome, ActionError>;
    fn snapshot(&self, cx: &App) -> Result<ControlSnapshot, ActionError>;
    fn actions(&self, cx: &App) -> Vec<ActionSpec>;
}
impl<T: Observe + Drive> Endpoint for guiraffe_gpui::WeakEntity<T> {
    fn apply(
        &self,
        action: &Action,
        place: Place<'_>,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let entity = self.upgrade().ok_or(ActionError::UnknownTarget)?;
        cx.update_entity_owned(&entity, |state, cx| {
            let typed = state.decode_for(action)?;
            let mut cx = ActionContext::with_handle(place.source, place.window, place.handle, cx);
            state.apply(typed, &mut cx)
        })
        .map(Into::into)
    }
    fn snapshot(&self, cx: &App) -> Result<ControlSnapshot, ActionError> {
        let entity = self.upgrade().ok_or(ActionError::UnknownTarget)?;
        Ok(entity.read(cx).snapshot(cx).into())
    }
    fn actions(&self, cx: &App) -> Vec<ActionSpec> {
        self.upgrade()
            .map(|entity| entity.read(cx).actions(cx))
            .unwrap_or_default()
    }
}

struct Entry {
    owner: guiraffe_gpui::EntityId,
    /// The entity whose life the registration shares: the control itself, or the parent
    /// of a derived control ([`ActionBus::register_child_in`]).
    lifetime: guiraffe_gpui::AnyWeakEntity,
    endpoint: Rc<dyn Endpoint>,
    kind: &'static str,
    capabilities: Capabilities,
    site: &'static Location<'static>,
    _release: guiraffe_gpui::Subscription,
}

type Hooks = Rc<Vec<Rc<dyn Interceptor>>>;

/// The targets and hooks of one window, or of the app.
#[derive(Default)]
struct Bus {
    entries: FxHashMap<ControlId, Entry>,
    hooks: Hooks,
}

struct WindowBus {
    handle: AnyWindowHandle,
    bus: Bus,
}

#[derive(Default)]
struct Buses {
    app: Bus,
    windows: FxHashMap<WindowId, WindowBus>,
}
impl Global for Buses {}

impl Buses {
    fn bus(&self, window: Option<WindowId>) -> Option<&Bus> {
        match window {
            Some(id) => self.windows.get(&id).map(|w| &w.bus),
            None => Some(&self.app),
        }
    }
    fn bus_mut(&mut self, window: Option<WindowId>) -> Option<&mut Bus> {
        match window {
            Some(id) => self.windows.get_mut(&id).map(|w| &mut w.bus),
            None => Some(&mut self.app),
        }
    }
    fn all_mut(&mut self) -> impl Iterator<Item = &mut Bus> {
        std::iter::once(&mut self.app).chain(self.windows.values_mut().map(|w| &mut w.bus))
    }
}

/// The hooks one dispatch runs: the app's, then the window's.
struct Hooked {
    app: Option<Hooks>,
    window: Option<Hooks>,
}

impl Hooked {
    fn of(buses: &Buses, window: Option<&Bus>) -> Self {
        let some = |hooks: &Hooks| (!hooks.is_empty()).then(|| hooks.clone());
        Self {
            app: some(&buses.app.hooks),
            window: window.and_then(|bus| some(&bus.hooks)),
        }
    }
    fn is_empty(&self) -> bool {
        self.app.is_none() && self.window.is_none()
    }
    fn iter(&self) -> impl DoubleEndedIterator<Item = &Rc<dyn Interceptor>> {
        fn list(hooks: &Option<Hooks>) -> &[Rc<dyn Interceptor>] {
            hooks.as_ref().map_or(&[], |hooks| hooks.as_slice())
        }
        list(&self.app).iter().chain(list(&self.window))
    }

    /// Run `apply` between these hooks, as part of `unit`. A panic in it, or in a hook's
    /// `before`, takes the unit back.
    fn run(
        &self,
        control: Option<ControlId>,
        action: &Action,
        mut place: Place<'_>,
        unit: &mut Unit,
        cx: &mut App,
        apply: impl FnOnce(Place<'_>, &mut App) -> Result<Outcome, ActionError>,
    ) -> Result<Outcome, ActionError> {
        let boundary = match control {
            Some(_) => "action",
            None => "command",
        };
        let failed = |payload, unit: &mut Unit, cx: &mut App| {
            unit.fail(boundary, payload, cx);
            Err(ActionError::HandlerPanicked {
                control,
                action: action.name.clone(),
            })
        };
        // No interceptor costs a branch (design section 8.5).
        if self.is_empty() {
            return match catch_panic(|| apply(place, cx)) {
                Ok(result) => result,
                Err(payload) => failed(payload, unit, cx),
            };
        }
        let mut called = 0;
        let result = catch_panic(|| {
            let call = place.call(control, action);
            self.iter().try_for_each(|hook| {
                called += 1;
                hook.before(&call, cx)
            })?;
            apply(place.reborrow(), cx)
        });
        let result = match result {
            Ok(result) => result,
            Err(payload) => failed(payload, unit, cx),
        };
        let hooks: smallvec::SmallVec<[_; 4]> = self.iter().take(called).collect();
        let call = place.call(control, action);
        for hook in hooks.into_iter().rev() {
            unit.contain_hook(|| hook.after(&call, &result, cx));
        }
        result
    }
}

/// A target ready to run: found before any user code, so no registry borrow is held.
struct Found {
    endpoint: Option<Rc<dyn Endpoint>>,
    kind: Option<&'static str>,
    hooks: Hooked,
}

impl Found {
    /// `id` in `window`, or else registered with the app.
    fn resolve(id: ControlId, window: Option<WindowId>, cx: &App) -> Option<Self> {
        let buses = cx.try_global::<Buses>()?;
        let local = window.and_then(|window| buses.bus(Some(window)));
        let entry = local
            .and_then(|bus| bus.entries.get(&id))
            .or_else(|| buses.app.entries.get(&id));
        Some(Self {
            endpoint: entry.map(|entry| entry.endpoint.clone()),
            kind: entry.map(|entry| entry.kind),
            hooks: Hooked::of(buses, local),
        })
    }

    /// One action as part of `unit`.
    fn run(
        &self,
        id: ControlId,
        action: &Action,
        place: Place<'_>,
        unit: &mut Unit,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let source = place.source;
        crate::crash::note_action(id, action, source, cx);
        let apply = |place: Place<'_>, cx: &mut App| match &self.endpoint {
            Some(endpoint) => with_source(source, || endpoint.apply(action, place, cx)),
            None => Err(ActionBus::missing(id, cx)),
        };
        let result = self.hooks.run(Some(id), action, place, unit, cx, apply);
        if let Err(error) = &result {
            report_gesture(self.kind, action, source, error);
        }
        result
    }

    /// One action as a unit of its own.
    fn run_alone(
        &self,
        id: ControlId,
        action: &Action,
        place: Place<'_>,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let mut unit = Unit::begin();
        let result = self.run(id, action, place, &mut unit, cx);
        unit.close(cx);
        unit.report(cx);
        result
    }

    /// A batch without interceptors. A panic takes the whole batch back, so one guard around
    /// all of it does.
    fn apply_all(
        &self,
        id: ControlId,
        actions: &[Action],
        place: &mut Place<'_>,
        unit: &mut Unit,
        outcomes: &mut Outcomes,
        cx: &mut App,
    ) -> Option<BatchError> {
        let source = place.source;
        let mut index = 0;
        let applied = catch_panic(|| {
            with_source(source, || {
                for action in actions {
                    crate::crash::note_action(id, action, source, cx);
                    let Some(endpoint) = &self.endpoint else {
                        return Err(ActionBus::missing(id, cx));
                    };
                    outcomes.push(endpoint.apply(action, place.reborrow(), cx)?);
                    index += 1;
                }
                Ok(())
            })
        });
        let action = actions.get(index)?;
        let error = match applied {
            Ok(result) => result.err()?,
            Err(payload) => {
                unit.fail("action", payload, cx);
                ActionError::HandlerPanicked {
                    control: Some(id),
                    action: action.name.clone(),
                }
            }
        };
        report_gesture(self.kind, action, source, &error);
        Some(BatchError { index, error })
    }

    fn run_batch(
        &self,
        id: ControlId,
        actions: &[Action],
        mut place: Place<'_>,
        cx: &mut App,
    ) -> Batch {
        let open = cx.default_global::<OpenBatch>();
        if open.depth.get() == 0 {
            open.serial.set(open.serial.get().wrapping_add(1));
        }
        open.depth.set(open.depth.get() + 1);
        let mut unit = Unit::begin();
        for hook in self.hooks.iter() {
            unit.contain_hook(|| hook.begin_group(&place.group(id, actions.len()), cx));
        }
        let mut outcomes = Outcomes::new();
        let mut failed = None;
        if self.hooks.is_empty() {
            failed = self.apply_all(id, actions, &mut place, &mut unit, &mut outcomes, cx);
        } else {
            for (index, action) in actions.iter().enumerate() {
                match self.run(id, action, place.reborrow(), &mut unit, cx) {
                    Ok(outcome) => outcomes.push(outcome),
                    Err(error) => {
                        failed = Some(BatchError { index, error });
                        break;
                    }
                }
            }
        }
        let result = match &failed {
            None => Ok(()),
            Some(failed) => Err(failed.error.clone()),
        };
        for hook in self.hooks.iter().rev() {
            unit.contain_hook(|| hook.end_group(&place.group(id, actions.len()), &result, cx));
        }
        if !unit.close(cx) {
            outcomes.clear();
        }
        if let Some(open) = cx.try_global::<OpenBatch>() {
            open.depth.set(open.depth.get().saturating_sub(1));
        }
        unit.report(cx);
        Batch {
            outcomes,
            error: failed,
        }
    }
}

/// Paths reserved by controls built without a window, which register in the window they
/// first render in. See [`ActionBus::reserve`].
#[derive(Default)]
struct Reserved(FxHashMap<ControlId, Reservation>);
impl Global for Reserved {}

struct Reservation {
    owner: guiraffe_gpui::EntityId,
    lifetime: guiraffe_gpui::AnyWeakEntity,
    /// The window it is registered in, once it rendered in one.
    window: Option<WindowId>,
    site: &'static Location<'static>,
    _release: guiraffe_gpui::Subscription,
}

/// A registration of `id` was taken over from a control living as long as `lifetime`. That
/// is a rebuild when the old control is gone once `window` next draws (or, without a window,
/// by the end of the update): a drawn frame holds the views it drew until the next one
/// replaces it. Otherwise it is a duplicate (two live controls on one path), rejected in
/// debug builds. Release builds keep
/// the newest registration and check nothing.
#[cfg_attr(not(debug_assertions), allow(unused_variables))]
fn check_displaced(
    id: ControlId,
    lifetime: guiraffe_gpui::AnyWeakEntity,
    old: &'static Location<'static>,
    new: &'static Location<'static>,
    window: Option<&Window>,
    cx: &mut App,
) {
    #[cfg(debug_assertions)]
    {
        let check = move |cx: &mut App| {
            if lifetime.is_upgradable() {
                let path = id.path(cx).unwrap_or("?").to_owned();
                debug_assert!(false, "duplicate control {path} at {old} and {new}");
            }
        };
        match window {
            Some(window) => window.on_next_frame(move |_, cx| check(cx)),
            None => cx.defer(check),
        }
    }
}

/// The `dispatch_batch` currently running on this app, if any. Stores read it to record a
/// batch's writes as one undo step, so no interceptor is installed and a single `dispatch`
/// keeps the hook-free fast path.
#[derive(Default)]
struct OpenBatch {
    /// Nested `dispatch_batch` calls; only the outermost opens a group.
    depth: Cell<usize>,
    /// Counts outermost batches, so consecutive batches are distinct groups.
    serial: Cell<u64>,
}
impl Global for OpenBatch {}

/// The registry of targets, and the synchronous bus that queries and drives them.
///
/// A target is registered with the app, or in the window it is shown in. The plain
/// functions need no window: they find the target wherever it is and enter its window for
/// it. When several windows hold one path they answer [`ActionError::Ambiguous`]; name the
/// window with [`ControlId::at`].
///
/// Code that already holds a [`Window`] uses the `*_in` functions, which look in that window
/// and then in the app. The plain functions also work there, but the window cannot be
/// entered twice: an action on a control of the window being updated runs without it, and
/// answers [`ActionError::NeedsWindow`] if it cannot.
pub struct ActionBus;

/// Run `f` in `window`, or without it when it is being updated further up the stack.
#[doc(hidden)]
pub fn enter_window<R>(
    window: AnyWindowHandle,
    cx: &mut App,
    f: impl FnOnce(Option<&mut Window>, &mut App) -> R,
) -> Option<R> {
    let mut f = Some(f);
    let entered = cx.update_window(window, |_, window, cx| {
        f.take().map(|f| f(Some(window), cx))
    });
    match entered {
        Ok(result) => result,
        Err(_) => f.take().map(|f| f(None, cx)),
    }
}

impl ActionBus {
    fn window_bus<'a>(window: &Window, cx: &'a mut App) -> &'a mut Bus {
        if !cx.has_global::<Buses>() {
            cx.on_window_closed(|cx, id| {
                cx.default_global::<Buses>().windows.remove(&id);
            })
            .detach();
        }
        let handle = window.window_handle();
        &mut cx
            .default_global::<Buses>()
            .windows
            .entry(handle.window_id())
            .or_insert_with(|| WindowBus {
                handle,
                bus: Bus::default(),
            })
            .bus
    }

    /// Register `entity` at `path` with the app: for state that belongs to no window, such
    /// as a store or an engine. The registration belongs to the entity and ends when it is
    /// released, or sooner with [`ActionBus::release`] or [`ActionBus::unregister`].
    /// Registering a path again takes it over, as [`ActionBus::register_in`] does.
    #[track_caller]
    pub fn register<T: Observe + Drive>(
        path: &str,
        entity: &Entity<T>,
        kind: &'static str,
        capabilities: Capabilities,
        cx: &mut App,
    ) -> ControlId {
        let lifetime = entity.downgrade().into();
        Self::insert(path, entity, lifetime, kind, capabilities, None, cx)
    }

    /// Register `entity` at `path` in `window`. The registration belongs to the entity and
    /// ends when it is released; [`ActionBus::release`] or [`ActionBus::unregister`] end it
    /// sooner. Registering a path another control holds takes the path over, so a rebuilt
    /// control just registers again; in debug builds, the displaced owner must be gone by
    /// the end of the update (it is a duplicate otherwise, two live controls on one path).
    #[track_caller]
    pub fn register_in<T: Observe + Drive>(
        path: &str,
        entity: &Entity<T>,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> ControlId {
        let lifetime = entity.downgrade().into();
        Self::insert(path, entity, lifetime, kind, capabilities, Some(window), cx)
    }

    /// Register `child`, a control derived from `parent` (such as an XY pad's axis), at
    /// `path`. The registration lives as long as `parent`: a rebuilt parent takes the path
    /// over even while the old parent's children await release, and
    /// [`ActionBus::release`] of the parent releases it too.
    #[track_caller]
    pub fn register_child_in<T: Observe + Drive, P: 'static>(
        path: &str,
        child: &Entity<T>,
        parent: &Entity<P>,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> ControlId {
        let lifetime = parent.downgrade().into();
        Self::insert(path, child, lifetime, kind, capabilities, Some(window), cx)
    }

    #[track_caller]
    fn insert<T: Observe + Drive>(
        path: &str,
        entity: &Entity<T>,
        lifetime: guiraffe_gpui::AnyWeakEntity,
        kind: &'static str,
        capabilities: Capabilities,
        window: Option<&Window>,
        cx: &mut App,
    ) -> ControlId {
        let id = ControlId::intern(path, cx);
        let wid = window.map(|window| window.window_handle().window_id());
        let owner = entity.entity_id();
        let site = Location::caller();
        let existing = Self::bus_for(window, cx).entries.remove(&id);
        if let Some(existing) = existing
            && existing.owner != owner
        {
            check_displaced(id, existing.lifetime, existing.site, site, window, cx);
        }
        let release = cx.observe_release(entity, move |_, cx| {
            Self::drop_entry(id, owner, wid, cx);
        });
        Self::bus_for(window, cx).entries.insert(
            id,
            Entry {
                owner,
                lifetime,
                endpoint: Rc::new(entity.downgrade()),
                kind,
                capabilities,
                site,
                _release: release,
            },
        );
        id
    }

    fn bus_for<'a>(window: Option<&Window>, cx: &'a mut App) -> &'a mut Bus {
        match window {
            Some(window) => Self::window_bus(window, cx),
            None => {
                if !cx.has_global::<Buses>() {
                    cx.on_window_closed(|cx, id| {
                        cx.default_global::<Buses>().windows.remove(&id);
                    })
                    .detach();
                }
                &mut cx.default_global::<Buses>().app
            }
        }
    }

    /// Reserve `path` for a control built without a window. It registers in the window it
    /// first renders in through [`ActionBus::mount`], and moves there if it later renders
    /// in another. Until then, a query or a dispatch for the path in any window answers
    /// [`ActionError::NotMounted`]. The reservation ends with the entity. A path reserved
    /// twice is a duplicate, rejected in debug builds as [`ActionBus::register_in`] rejects one.
    #[track_caller]
    pub fn reserve<T: 'static>(path: &str, entity: &Entity<T>, cx: &mut App) -> ControlId {
        Self::reserve_in(path, entity, entity.downgrade().into(), cx)
    }

    /// [`ActionBus::reserve`] for a control derived from `parent`, living as long as it
    /// (see [`ActionBus::register_child_in`]).
    #[track_caller]
    pub fn reserve_child<T: 'static, P: 'static>(
        path: &str,
        child: &Entity<T>,
        parent: &Entity<P>,
        cx: &mut App,
    ) -> ControlId {
        Self::reserve_in(path, child, parent.downgrade().into(), cx)
    }

    #[track_caller]
    fn reserve_in<T: 'static>(
        path: &str,
        entity: &Entity<T>,
        lifetime: guiraffe_gpui::AnyWeakEntity,
        cx: &mut App,
    ) -> ControlId {
        let id = ControlId::intern(path, cx);
        let owner = entity.entity_id();
        let site = Location::caller();
        if let Some(existing) = cx.default_global::<Reserved>().0.get(&id) {
            if existing.owner == owner {
                return id;
            }
            if let Some(existing) = cx.default_global::<Reserved>().0.remove(&id) {
                if existing.window.is_some() {
                    Self::drop_entry(id, existing.owner, existing.window, cx);
                }
                check_displaced(id, existing.lifetime, existing.site, site, None, cx);
            }
        }
        let release = cx.observe_release(entity, move |_, cx| {
            let reserved = &mut cx.default_global::<Reserved>().0;
            if !reserved.get(&id).is_some_and(|r| r.owner == owner) {
                return;
            }
            let Some(reservation) = reserved.remove(&id) else {
                return;
            };
            if reservation.window.is_some() {
                Self::drop_entry(id, owner, reservation.window, cx);
            }
        });
        cx.default_global::<Reserved>().0.insert(
            id,
            Reservation {
                owner,
                lifetime,
                window: None,
                site,
                _release: release,
            },
        );
        id
    }

    /// Remove `owner`'s registration of `id` in `window` (or with the app), if it is still
    /// the occupant.
    fn drop_entry(
        id: ControlId,
        owner: guiraffe_gpui::EntityId,
        window: Option<WindowId>,
        cx: &mut App,
    ) {
        if let Some(bus) = cx.default_global::<Buses>().bus_mut(window)
            && bus.entries.get(&id).is_some_and(|e| e.owner == owner)
        {
            bus.entries.remove(&id);
        }
    }

    /// Register the control that reserved `id` ([`ActionBus::reserve`]) in `window`, which
    /// it renders in, moving its registration there from the window it was registered in
    /// before. Returns whether anything changed; a control calls it when it renders in a
    /// window other than the last one, so a frame in the same window costs nothing.
    pub fn mount<T: Observe + Drive>(
        id: ControlId,
        entity: &Entity<T>,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> bool {
        let wid = window.window_handle().window_id();
        let owner = entity.entity_id();
        let (previous, site, lifetime) = match cx.default_global::<Reserved>().0.get_mut(&id) {
            Some(reservation) if reservation.owner == owner => {
                if reservation.window == Some(wid) {
                    return false;
                }
                (
                    reservation.window.replace(wid),
                    reservation.site,
                    reservation.lifetime.clone(),
                )
            }
            _ => return false,
        };
        if previous.is_some() {
            Self::drop_entry(id, owner, previous, cx);
        }
        if let Some(existing) = Self::window_bus(window, cx).entries.remove(&id)
            && existing.owner != owner
        {
            check_displaced(id, existing.lifetime, existing.site, site, Some(window), cx);
        }
        // The reservation's release removes the entry; the entry keeps no subscription of
        // its own.
        let release = guiraffe_gpui::Subscription::new(|| {});
        Self::window_bus(window, cx).entries.insert(
            id,
            Entry {
                owner,
                lifetime,
                endpoint: Rc::new(entity.downgrade()),
                kind,
                capabilities,
                site,
                _release: release,
            },
        );
        true
    }

    /// What a missing target means: a path reserved but not rendered here yet, or none.
    fn missing(id: ControlId, cx: &App) -> ActionError {
        if cx
            .try_global::<Reserved>()
            .is_some_and(|reserved| reserved.0.contains_key(&id))
        {
            ActionError::NotMounted
        } else {
            ActionError::UnknownTarget
        }
    }

    /// End `owner`'s registration of `id`, wherever it is registered, before re-keying.
    /// [`ActionBus::release`] ends all of an entity's registrations.
    /// A stale owner cannot remove the current occupant of the same path.
    pub fn unregister<T: 'static>(id: ControlId, owner: &Entity<T>, cx: &mut App) -> bool {
        if !cx.has_global::<Buses>() {
            return false;
        }
        let owner = owner.entity_id();
        let mut ended = false;
        for bus in cx.default_global::<Buses>().all_mut() {
            if bus.entries.get(&id).is_some_and(|e| e.owner == owner) {
                bus.entries.remove(&id);
                ended = true;
            }
        }
        ended
    }

    /// End every registration and reservation `owner` holds, in every window, including
    /// those of controls derived from it ([`ActionBus::register_child_in`]), for a host that
    /// keeps the entity but drops its paths. Returns how many ended. Paths the owner no
    /// longer holds (taken over by a rebuilt control) are left alone.
    pub fn release<T: 'static>(owner: &Entity<T>, cx: &mut App) -> usize {
        let owner = owner.entity_id();
        let holds = |o: guiraffe_gpui::EntityId, l: &guiraffe_gpui::AnyWeakEntity| {
            o == owner || l.entity_id() == owner
        };
        let mut ended = 0;
        if let Some(reserved) = cx.try_global::<Reserved>()
            && reserved.0.values().any(|r| holds(r.owner, &r.lifetime))
        {
            let reserved = &mut cx.default_global::<Reserved>().0;
            let before = reserved.len();
            reserved.retain(|_, r| !holds(r.owner, &r.lifetime));
            ended += before - reserved.len();
        }
        if cx.has_global::<Buses>() {
            for bus in cx.default_global::<Buses>().all_mut() {
                let before = bus.entries.len();
                bus.entries.retain(|_, e| !holds(e.owner, &e.lifetime));
                ended += before - bus.entries.len();
            }
        }
        ended
    }

    /// Run `hook` around every action in the app, before any window's own hooks.
    pub fn add_interceptor(hook: Rc<dyn Interceptor>, cx: &mut App) {
        Rc::make_mut(&mut Self::bus_for(None, cx).hooks).push(hook);
    }

    /// Run `hook` around the actions on `window`'s controls, and those dispatched from it
    /// with [`ActionBus::dispatch_in`].
    pub fn add_interceptor_in(hook: Rc<dyn Interceptor>, window: &Window, cx: &mut App) {
        Rc::make_mut(&mut Self::window_bus(window, cx).hooks).push(hook);
    }

    /// Where `target` is registered: with the app (`None`) or in a window.
    fn locate(target: Target, cx: &App) -> Result<Option<AnyWindowHandle>, ActionError> {
        let Target { id, window } = target;
        let Some(buses) = cx.try_global::<Buses>() else {
            return Err(Self::missing(id, cx));
        };
        let live = |bus: &Bus| {
            bus.entries
                .get(&id)
                .is_some_and(|entry| entry.lifetime.is_upgradable())
        };
        if let Some(window) = window {
            return match buses.windows.get(&window.window_id()) {
                Some(held) if live(&held.bus) => Ok(Some(held.handle)),
                _ => Err(Self::missing(id, cx)),
            };
        }
        if live(&buses.app) {
            return Ok(None);
        }
        let mut holders = buses.windows.values().filter(|held| live(&held.bus));
        match (holders.next(), holders.next()) {
            (Some(held), None) => Ok(Some(held.handle)),
            (Some(_), Some(_)) => Err(ActionError::Ambiguous),
            (None, _) => Err(Self::missing(id, cx)),
        }
    }

    fn entry(target: Target, cx: &App) -> Result<(&Entry, Option<AnyWindowHandle>), ActionError> {
        let window = Self::locate(target, cx)?;
        cx.try_global::<Buses>()
            .and_then(|buses| buses.bus(window.map(|w| w.window_id())))
            .and_then(|bus| bus.entries.get(&target.id))
            .map(|entry| (entry, window))
            .ok_or_else(|| Self::missing(target.id, cx))
    }

    /// The entry `id` names inside `window`: the window's own, else the app's.
    fn entry_in<'a>(
        id: ControlId,
        window: &Window,
        cx: &'a App,
    ) -> Result<(&'a Entry, Option<AnyWindowHandle>), ActionError> {
        let buses = cx
            .try_global::<Buses>()
            .ok_or_else(|| Self::missing(id, cx))?;
        let handle = window.window_handle();
        let local = buses
            .bus(Some(handle.window_id()))
            .and_then(|bus| bus.entries.get(&id))
            .map(|entry| (entry, Some(handle)));
        local
            .or_else(|| buses.app.entries.get(&id).map(|entry| (entry, None)))
            .ok_or_else(|| Self::missing(id, cx))
    }

    /// Every registered target, with the app and in every window, without taking snapshots.
    pub fn controls(cx: &App) -> impl Iterator<Item = ControlInfo> + use<'_> {
        cx.try_global::<Buses>().into_iter().flat_map(|buses| {
            infos(&buses.app, None).chain(
                buses
                    .windows
                    .values()
                    .flat_map(|held| infos(&held.bus, Some(held.handle))),
            )
        })
    }

    /// The targets registered in `window`, then those registered with the app.
    pub fn controls_in<'a>(
        window: &Window,
        cx: &'a App,
    ) -> impl Iterator<Item = ControlInfo> + use<'a> {
        let handle = window.window_handle();
        cx.try_global::<Buses>().into_iter().flat_map(move |buses| {
            buses
                .bus(Some(handle.window_id()))
                .into_iter()
                .flat_map(move |bus| infos(bus, Some(handle)))
                .chain(infos(&buses.app, None))
        })
    }

    /// What `target` is and offers.
    pub fn describe(target: impl Into<Target>, cx: &App) -> Result<ControlInfo, ActionError> {
        let target = target.into();
        let (entry, window) = Self::entry(target, cx)?;
        entry.info(target.id, window)
    }

    /// [`ActionBus::describe`] for a control of `window`, or one registered with the app.
    pub fn describe_in(
        id: ControlId,
        window: &Window,
        cx: &App,
    ) -> Result<ControlInfo, ActionError> {
        let (entry, window) = Self::entry_in(id, window, cx)?;
        entry.info(id, window)
    }

    /// The actions `target` takes beyond its shared [`Capabilities`], such as a store's
    /// events. A control that does not list its own actions answers none.
    pub fn actions(target: impl Into<Target>, cx: &App) -> Result<Vec<ActionSpec>, ActionError> {
        let target = target.into();
        let entry = Self::entry(target, cx)?.0;
        contain_read(target.id, "actions", cx, || Ok(entry.endpoint.actions(cx)))
    }

    /// The current state of `target`. A panic in its [`Observe::snapshot`] is contained and
    /// answers [`ActionError::HandlerPanicked`].
    pub fn query(target: impl Into<Target>, cx: &App) -> Result<ControlSnapshot, ActionError> {
        let target = target.into();
        let entry = Self::entry(target, cx)?.0;
        contain_read(target.id, "query", cx, || entry.endpoint.snapshot(cx))
    }

    /// [`ActionBus::query`] for a control of `window`, or one registered with the app.
    pub fn query_in(
        id: ControlId,
        window: &Window,
        cx: &App,
    ) -> Result<ControlSnapshot, ActionError> {
        let entry = Self::entry_in(id, window, cx)?.0;
        contain_read(id, "query", cx, || entry.endpoint.snapshot(cx))
    }

    /// Apply `action` to `target`, wherever it is registered, as one unit: if the control
    /// panics, every store it wrote goes back to its state and history before the action, and
    /// the result is [`ActionError::HandlerPanicked`].
    pub fn dispatch(
        target: impl Into<Target>,
        action: &Action,
        source: Source,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        Self::dispatch_as(target.into(), action, source, None, cx)
    }

    /// [`ActionBus::dispatch`] for a command declared as this action.
    #[doc(hidden)]
    pub fn dispatch_as(
        target: Target,
        action: &Action,
        source: Source,
        command: Option<&str>,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let run = |handle: Option<AnyWindowHandle>, window: Option<&mut Window>, cx: &mut App| {
            let found = Found::resolve(target.id, handle.map(|w| w.window_id()), cx)
                .ok_or_else(|| Self::missing(target.id, cx))?;
            let place = Place {
                command,
                source,
                window,
                handle,
            };
            found.run_alone(target.id, action, place, cx)
        };
        match Self::locate(target, cx)? {
            None => run(None, None, cx),
            Some(handle) => enter_window(handle, cx, |window, cx| run(Some(handle), window, cx))
                .unwrap_or(Err(ActionError::UnknownTarget)),
        }
    }

    /// [`ActionBus::dispatch`] to a control of `window`, or one registered with the app.
    pub fn dispatch_in(
        id: ControlId,
        action: &Action,
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        Self::dispatch_in_as(id, action, source, None, window, cx)
    }

    /// [`ActionBus::dispatch_in`] for a command declared as this action.
    #[doc(hidden)]
    pub fn dispatch_in_as(
        id: ControlId,
        action: &Action,
        source: Source,
        command: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let handle = window.window_handle();
        let found = Found::resolve(id, Some(handle.window_id()), cx)
            .ok_or_else(|| Self::missing(id, cx))?;
        let place = Place {
            command,
            source,
            window: Some(window),
            handle: Some(handle),
        };
        found.run_alone(id, action, place, cx)
    }

    /// The outermost batch running now, as a serial that differs for each batch, or `None`
    /// outside a batch. A store with history joins the batch's undo group when it is
    /// written during one.
    pub fn open_batch(cx: &App) -> Option<u64> {
        let open = cx.try_global::<OpenBatch>()?;
        (open.depth.get() > 0).then(|| open.serial.get())
    }

    /// Apply `actions` to one target as one group: interceptors see `begin_group`,
    /// each action, then `end_group`, and store history records one undo step.
    /// Returns each action's outcome, or stops at the first rejected action, keeping the
    /// ones before it. If one panics, the stores the batch wrote go back to where it began
    /// and there are no outcomes.
    /// Up to eight actions allocate nothing.
    pub fn dispatch_batch(
        target: impl Into<Target>,
        actions: &[Action],
        source: Source,
        cx: &mut App,
    ) -> Batch {
        let target = target.into();
        let run = |handle: Option<AnyWindowHandle>, window: Option<&mut Window>, cx: &mut App| {
            let Some(found) = Found::resolve(target.id, handle.map(|w| w.window_id()), cx) else {
                return Batch::rejected(Self::missing(target.id, cx));
            };
            let place = Place {
                command: None,
                source,
                window,
                handle,
            };
            found.run_batch(target.id, actions, place, cx)
        };
        match Self::locate(target, cx) {
            Err(error) => Batch::rejected(error),
            Ok(None) => run(None, None, cx),
            Ok(Some(handle)) => {
                enter_window(handle, cx, |window, cx| run(Some(handle), window, cx))
                    .unwrap_or_else(|| Batch::rejected(ActionError::UnknownTarget))
            }
        }
    }

    /// [`ActionBus::dispatch_batch`] on a control of `window`, or one registered with the
    /// app.
    pub fn dispatch_batch_in(
        id: ControlId,
        actions: &[Action],
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Batch {
        let handle = window.window_handle();
        let Some(found) = Found::resolve(id, Some(handle.window_id()), cx) else {
            return Batch::rejected(Self::missing(id, cx));
        };
        let place = Place {
            command: None,
            source,
            window: Some(window),
            handle: Some(handle),
        };
        found.run_batch(id, actions, place, cx)
    }
}

/// Read a target, containing its panic. There is no `&mut App` to report it to.
fn contain_read<R>(
    id: ControlId,
    what: &'static str,
    cx: &App,
    read: impl FnOnce() -> Result<R, ActionError>,
) -> Result<R, ActionError> {
    catch_panic(read).unwrap_or_else(|payload| {
        if cx.panic_policy() == PanicPolicy::Propagate {
            payload.resume();
        }
        Err(ActionError::HandlerPanicked {
            control: Some(id),
            action: SharedString::new_static(what),
        })
    })
}

/// One run of a command with a handler, for [`ActionBus::run_command`].
#[doc(hidden)]
pub struct CommandRun<'a> {
    pub id: &'a str,
    pub source: Source,
    pub window: Option<&'a mut Window>,
    /// The window it is meant for, also when that cannot be entered.
    pub handle: Option<AnyWindowHandle>,
}

/// Why a command with a handler has no outcome.
#[doc(hidden)]
#[derive(Debug)]
pub enum CommandFailure<E> {
    /// An interceptor refused it, and the handler did not run.
    Refused(ActionError),
    /// It panicked, and what it wrote was taken back.
    Panicked,
    Failed(E),
}

impl ActionBus {
    /// Run a command's handler as one unit, between the app's interceptors and those of its
    /// window. They see it as an action named after the command, with `args` as its payload;
    /// without interceptors that action is never built. `describe` is what they see of a
    /// failure.
    #[doc(hidden)]
    pub fn run_command<E>(
        run: CommandRun<'_>,
        args: impl FnOnce() -> Value,
        cx: &mut App,
        handler: impl FnOnce(Option<&mut Window>, &mut App) -> Result<Outcome, E>,
        describe: impl FnOnce(&E) -> ActionError,
    ) -> Result<Outcome, CommandFailure<E>> {
        let hooks = cx.try_global::<Buses>().map(|buses| {
            let window = run.handle.map(|window| window.window_id());
            Hooked::of(buses, window.and_then(|window| buses.bus(Some(window))))
        });
        let hooks = hooks.filter(|hooks| !hooks.is_empty());
        let action = (hooks.is_some() || crate::crash::installed()).then(|| Action {
            name: run.id.to_owned().into(),
            payload: args(),
        });
        if let Some(action) = &action {
            crate::crash::note_command(action, run.source);
        }
        let (Some(hooks), Some(action)) = (hooks, action) else {
            return match transact(cx, |cx| handler(run.window, cx)) {
                Ok(result) => result.map_err(CommandFailure::Failed),
                Err(payload) => {
                    cx.report_panic("command", payload);
                    Err(CommandFailure::Panicked)
                }
            };
        };
        let place = Place {
            source: run.source,
            command: Some(run.id),
            window: run.window,
            handle: run.handle,
        };
        let mut unit = Unit::begin();
        let mut failure = None;
        let result = hooks.run(None, &action, place, &mut unit, cx, |place, cx| {
            handler(place.window, cx).map_err(|error| {
                let shown = describe(&error);
                failure = Some(error);
                shown
            })
        });
        let stands = unit.close(cx);
        unit.report(cx);
        match (result, failure) {
            (Ok(outcome), _) => Ok(outcome),
            (Err(_), _) if !stands => Err(CommandFailure::Panicked),
            (Err(_), Some(error)) => Err(CommandFailure::Failed(error)),
            (Err(error), None) => Err(CommandFailure::Refused(error)),
        }
    }
}

type Runner =
    dyn Fn(&str, &Value, Source, Option<&mut Window>, &mut App) -> Result<Outcome, ActionError>;
struct CommandRunner(Rc<Runner>);
impl Global for CommandRunner {}

/// How [`super::replay`] runs a recorded command; set by the crate that knows commands.
#[doc(hidden)]
pub fn set_command_runner(
    run: impl Fn(&str, &Value, Source, Option<&mut Window>, &mut App) -> Result<Outcome, ActionError>
    + 'static,
    cx: &mut App,
) {
    cx.set_global(CommandRunner(Rc::new(run)));
}

/// Run the command `action` names, as interceptors saw it.
pub(super) fn replay_command(
    action: &Action,
    window: Option<&mut Window>,
    cx: &mut App,
) -> Result<Outcome, ActionError> {
    let runner = cx
        .try_global::<CommandRunner>()
        .map(|runner| runner.0.clone())
        .ok_or(ActionError::UnknownTarget)?;
    runner(&action.name, &action.payload, Source::Replay, window, cx)
}

impl Batch {
    fn rejected(error: ActionError) -> Self {
        Self {
            outcomes: Outcomes::new(),
            error: Some(BatchError { index: 0, error }),
        }
    }
}

impl Entry {
    fn info(
        &self,
        id: ControlId,
        window: Option<AnyWindowHandle>,
    ) -> Result<ControlInfo, ActionError> {
        if !self.lifetime.is_upgradable() {
            return Err(ActionError::UnknownTarget);
        }
        Ok(ControlInfo {
            id,
            kind: self.kind,
            capabilities: self.capabilities,
            window,
        })
    }
}

fn infos(bus: &Bus, window: Option<AnyWindowHandle>) -> impl Iterator<Item = ControlInfo> + '_ {
    bus.entries
        .iter()
        .filter_map(move |(id, entry)| entry.info(*id, window).ok())
}

thread_local! {
    static CURRENT_SOURCE: std::cell::Cell<Option<Source>> = const { std::cell::Cell::new(None) };
}

/// Restores the enclosing dispatch's source, also when `apply` unwinds.
struct RestoreSource(Option<Source>);

impl Drop for RestoreSource {
    fn drop(&mut self) {
        CURRENT_SOURCE.with(|current| current.set(self.0));
    }
}

/// Restore the originating action source around a callback delivered after dispatch.
#[doc(hidden)]
pub fn with_source<R>(source: Source, apply: impl FnOnce() -> R) -> R {
    let _restore = RestoreSource(CURRENT_SOURCE.with(|current| current.replace(Some(source))));
    apply()
}

impl ActionBus {
    /// The source of the action being applied, while a control's `Drive::apply` runs
    /// under [`ActionBus::dispatch_in`] or [`ActionBus::dispatch_batch_in`], or while delivering its deferred callback.
    /// Otherwise `None`. Nested dispatches see their own source and restore the outer one.
    pub fn current_source(_cx: &App) -> Option<Source> {
        CURRENT_SOURCE.with(std::cell::Cell::get)
    }
}
