//! Provisional control protocol. Persist paths; integer handles belong to one App.
use crate::widget_value::Value;
use guiraffe_gpui::{
    App, Context, Entity, Global, PanicPayload, PanicPolicy, SharedString, Window, WindowId,
    catch_panic,
};
use std::{cell::Cell, collections::HashMap, panic::Location, rc::Rc};

#[doc(hidden)]
pub mod control;
mod record;
#[doc(hidden)]
pub mod transaction;
pub use record::{Recorded, Recorder, replay};
use transaction::Transaction;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct ControlId(u64);

#[derive(Default)]
struct Paths {
    ids: HashMap<Rc<str>, ControlId>,
    paths: Vec<Rc<str>>,
}
impl Global for Paths {}

impl ControlId {
    /// Intern at registration or re-key time.
    fn intern(path: &str, cx: &mut App) -> Self {
        let paths = cx.default_global::<Paths>();
        if let Some(id) = paths.ids.get(path) {
            return *id;
        }
        let id = Self(paths.paths.len() as u64);
        let path: Rc<str> = path.into();
        paths.paths.push(path.clone());
        paths.ids.insert(path, id);
        id
    }
    pub fn lookup(path: &str, cx: &App) -> Option<Self> {
        cx.try_global::<Paths>()?.ids.get(path).copied()
    }
    pub(crate) fn shared_path(self, cx: &App) -> Option<Rc<str>> {
        cx.try_global::<Paths>()?
            .paths
            .get(self.0 as usize)
            .cloned()
    }
    pub fn path(self, cx: &App) -> Option<&str> {
        cx.try_global::<Paths>()?
            .paths
            .get(self.0 as usize)
            .map(AsRef::as_ref)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControlSnapshot {
    pub value: Option<Value>,
    pub checked: Option<bool>,
    pub selected: Option<Rc<[usize]>>,
    pub open: Option<bool>,
    pub disabled: Option<bool>,
    pub focused: Option<bool>,
    pub label: Option<Rc<str>>,
}

impl ControlSnapshot {
    /// Wire form for the inspect/drive API, MCP and scripts. Absent fields are omitted.
    pub fn to_json(&self) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        if let Some(value) = &self.value {
            out.insert("value".into(), value.to_json());
        }
        for (key, flag) in [
            ("checked", self.checked),
            ("open", self.open),
            ("disabled", self.disabled),
            ("focused", self.focused),
        ] {
            if let Some(flag) = flag {
                out.insert(key.into(), flag.into());
            }
        }
        if let Some(selected) = &self.selected {
            out.insert(
                "selected".into(),
                selected.iter().copied().collect::<Vec<_>>().into(),
            );
        }
        if let Some(label) = &self.label {
            out.insert("label".into(), label.as_ref().into());
        }
        serde_json::Value::Object(out)
    }
}

pub trait Observe {
    type Snapshot: Clone + PartialEq + Into<ControlSnapshot> + 'static;
    fn snapshot(&self, cx: &App) -> Self::Snapshot;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub name: guiraffe_gpui::SharedString,
    pub payload: Value,
}

impl Action {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"name": self.name.as_ref(), "payload": self.payload.to_json()})
    }
    pub fn from_json(json: &serde_json::Value) -> Result<Self, ActionError> {
        let name = json
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or(ActionError::Invalid("missing action name"))?;
        let payload = json
            .get("payload")
            .ok_or(ActionError::Invalid("missing action payload"))?;
        Ok(Self {
            name: name.to_owned().into(),
            payload: Value::item_from_json(payload).map_err(ActionError::Invalid)?,
        })
    }
}

/// Reasons the bus or a control rejects an action. More variants may follow.
/// Erased result of an applied action, such as `KeyInserted { t }`.
/// Empty (`Value::Null`) by default, which costs no allocation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome(pub Value);

impl Outcome {
    pub const EMPTY: Self = Self(Value::Null);
    pub fn is_empty(&self) -> bool {
        self.0 == Value::Null
    }
}
impl From<()> for Outcome {
    fn from((): ()) -> Self {
        Self::EMPTY
    }
}
impl From<Value> for Outcome {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionError {
    UnknownTarget,
    /// The path is reserved by a control built without a window
    /// ([`ActionBus::reserve`]) that has not rendered in this window yet.
    NotMounted,
    Unsupported,
    Disabled,
    Invalid(&'static str),
    ReadOnly,
    /// The control, or an interceptor deciding on the action, panicked. Stores are back to
    /// what they held before the action, or before the whole batch.
    HandlerPanicked {
        control: ControlId,
        action: SharedString,
    },
}

/// The largest id a bus action can carry exactly. Payload numbers are `f64`, so an integer
/// id above 2^53 - 1 cannot round-trip: every bus-registered control that takes ids (track
/// keys, dope sheet channel, key and group ids, flow node ids, canvas item keys, tab ids)
/// rejects larger ones with [`ActionError::Invalid`]. Keep host ids at or below this.
pub const MAX_BUS_ID: u64 = (1 << 53) - 1;

/// `v` as a bus id: a non-negative integer no larger than [`MAX_BUS_ID`], else `None`.
/// 2^53 itself is refused because the id 2^53 + 1 also encodes to it.
#[inline]
pub fn bus_id(v: f64) -> Option<u64> {
    (v >= 0.0 && v.fract() == 0.0 && v <= MAX_BUS_ID as f64).then_some(v as u64)
}

/// Remembers which (control kind, field) pairs already reported a rejected gesture, so a
/// drag reports once instead of on every move.
#[derive(Default)]
struct GestureReports(std::collections::HashSet<(&'static str, &'static str)>);

impl GestureReports {
    /// The report for an action a control encoded itself from a pointer or keyboard gesture
    /// and then refused to decode, the first time this kind and field fail. Such a refusal is
    /// a bug or an out-of-range id (see [`MAX_BUS_ID`]); the gesture otherwise does nothing.
    fn note(
        &mut self,
        kind: &'static str,
        action: &Action,
        source: Source,
        error: &ActionError,
    ) -> Option<String> {
        let ActionError::Invalid(field) = error else {
            return None;
        };
        if !matches!(source, Source::Pointer | Source::Keyboard) || !self.0.insert((kind, field)) {
            return None;
        }
        Some(format!(
            "guiraffe: {kind} rejected its own {source:?} action `{}`: invalid {field}. \
             Ids on the action bus must be integers at most 2^53 - 1 (MAX_BUS_ID).",
            action.name
        ))
    }
}

thread_local! {
    static GESTURE_REPORTS: std::cell::RefCell<GestureReports> =
        std::cell::RefCell::new(GestureReports::default());
}

/// Called only on a failed dispatch, so the success path pays nothing for the bookkeeping
/// (the `registered_dispatch` and `registered_batch` instruction gates).
#[cold]
#[inline(never)]
fn report_gesture(
    entry: Option<&'static str>,
    action: &Action,
    source: Source,
    error: &ActionError,
) {
    let Some(kind) = entry else {
        return;
    };
    let report = GESTURE_REPORTS.with(|reports| {
        reports
            .try_borrow_mut()
            .ok()
            .and_then(|mut reports| reports.note(kind, action, source, error))
    });
    if let Some(report) = report {
        eprintln!("{report}");
    }
}

pub trait Drive: Sized + 'static {
    type Action: 'static;
    /// Typed result; `()` for actions with nothing to report.
    type Output: Into<Outcome>;
    fn decode(action: &Action) -> Result<Self::Action, ActionError>;
    /// Decode against this control's current state, for a control whose action kinds
    /// depend on it (for example on its items). The bus calls this; it defaults to
    /// the static [`Drive::decode`].
    fn decode_for(&self, action: &Action) -> Result<Self::Action, ActionError> {
        Self::decode(action)
    }
    fn apply(
        &mut self,
        action: Self::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self::Output, ActionError>;
}

/// Where an action came from. More sources may follow.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
#[non_exhaustive]
pub enum Source {
    Pointer,
    Keyboard,
    Shortcut,
    Spotlight,
    Ribbon,
    DataUi,
    Script,
    Mcp,
    Replay,
    /// The application itself, outside any user gesture.
    Host,
    Devtools,
    Test,
}

/// Outcomes of a batch, in action order. Batches of up to eight stay inline.
pub type Outcomes = smallvec::SmallVec<[Outcome; 8]>;

/// The action at `index` was rejected and the batch stopped there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchError {
    pub index: usize,
    pub error: ActionError,
}

/// Result of `dispatch_batch`: the applied prefix's outcomes and, if the batch
/// stopped early, why.
#[derive(Debug, Clone, PartialEq)]
#[must_use]
pub struct Batch {
    pub outcomes: Outcomes,
    pub error: Option<BatchError>,
}

impl Batch {
    /// All outcomes when every action applied; the rejection otherwise.
    pub fn into_result(self) -> Result<Outcomes, BatchError> {
        match self.error {
            None => Ok(self.outcomes),
            Some(error) => Err(error),
        }
    }
}

/// A run of actions on one target that is one undo step, such as a drag-paint.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Group {
    pub id: ControlId,
    pub source: Source,
    pub len: usize,
}

/// Observes and may veto dispatch. Hooks get read access to the window and app,
/// so they can consult the store for permission checks or recording.
pub trait Interceptor {
    fn before(
        &self,
        id: ControlId,
        action: &Action,
        source: Source,
        window: &Window,
        cx: &App,
    ) -> Result<(), ActionError>;
    fn after(
        &self,
        id: ControlId,
        action: &Action,
        source: Source,
        result: &Result<Outcome, ActionError>,
        window: &Window,
        cx: &App,
    );
    /// A `dispatch_batch` starts; its actions follow as ordinary `before`/`after` calls.
    fn begin_group(&self, _group: Group, _window: &Window, _cx: &App) {}
    /// The batch ended, after its last applied or rejected action. If that action panicked
    /// the whole batch has been taken back.
    fn end_group(
        &self,
        _group: Group,
        _result: &Result<(), ActionError>,
        _window: &Window,
        _cx: &App,
    ) {
    }
}

trait Endpoint {
    fn apply(
        &self,
        action: &Action,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError>;
    fn snapshot(&self, cx: &App) -> Result<ControlSnapshot, ActionError>;
}
impl<T: Observe + Drive> Endpoint for guiraffe_gpui::WeakEntity<T> {
    fn apply(
        &self,
        action: &Action,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let entity = self.upgrade().ok_or(ActionError::UnknownTarget)?;
        entity
            .update(cx, |state, cx| {
                let typed = state.decode_for(action)?;
                state.apply(typed, window, cx)
            })
            .map(Into::into)
    }
    fn snapshot(&self, cx: &App) -> Result<ControlSnapshot, ActionError> {
        let entity = self.upgrade().ok_or(ActionError::UnknownTarget)?;
        Ok(entity.read(cx).snapshot(cx).into())
    }
}
bitflags::bitflags! {
    /// Provisional set of shared actions offered by a registered control.
    /// Bits 10 through 63 are reserved for future shared actions.
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
    pub struct Capabilities: u64 {
        const SET_VALUE = 1 << 0;
        const ACTIVATE = 1 << 1;
        const TOGGLE = 1 << 2;
        const OPEN = 1 << 3;
        const CLOSE = 1 << 4;
        const SELECT = 1 << 5;
        const FOCUS = 1 << 6;
        const SCROLL_TO = 1 << 7;
        const INCREMENT = 1 << 8;
        const DECREMENT = 1 << 9;
        const NEXT = 1 << 10;
        const PREVIOUS = 1 << 11;
    }
}

impl Capabilities {
    /// Enumerate bindable shared actions using their protocol wire names.
    pub fn action_names(self) -> impl Iterator<Item = &'static str> {
        [
            (Self::SET_VALUE, names::SET_VALUE),
            (Self::ACTIVATE, names::ACTIVATE),
            (Self::TOGGLE, names::TOGGLE),
            (Self::OPEN, names::OPEN),
            (Self::CLOSE, names::CLOSE),
            (Self::SELECT, names::SELECT),
            (Self::FOCUS, names::FOCUS),
            (Self::SCROLL_TO, names::SCROLL_TO),
            (Self::INCREMENT, names::INCREMENT),
            (Self::DECREMENT, names::DECREMENT),
            (Self::NEXT, names::NEXT),
            (Self::PREVIOUS, names::PREVIOUS),
        ]
        .into_iter()
        .filter_map(move |(flag, name)| self.contains(flag).then_some(name))
    }
}

struct Entry {
    owner: guiraffe_gpui::EntityId,
    /// The entity whose life the registration shares: the control itself, or the parent
    /// of a derived control ([`ActionBus::register_child`]).
    lifetime: guiraffe_gpui::AnyWeakEntity,
    endpoint: Rc<dyn Endpoint>,
    kind: &'static str,
    capabilities: Capabilities,
    site: &'static Location<'static>,
    _release: guiraffe_gpui::Subscription,
}

#[derive(Default)]
struct Buses(HashMap<WindowId, WindowBus>);
impl Global for Buses {}

/// Paths reserved by controls built without a window, which register in the window they
/// first render in. See [`ActionBus::reserve`].
#[derive(Default)]
struct Reserved(HashMap<ControlId, Reservation>);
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
#[derive(Default)]
struct WindowBus {
    entries: HashMap<ControlId, Entry>,
    hooks: Rc<Vec<Rc<dyn Interceptor>>>,
}

/// Window-scoped access to the shared registry and synchronous action bus.
pub struct ActionBus;

impl ActionBus {
    fn window_bus<'a>(window: &Window, cx: &'a mut App) -> &'a mut WindowBus {
        if !cx.has_global::<Buses>() {
            cx.on_window_closed(|cx, id| {
                cx.default_global::<Buses>().0.remove(&id);
            })
            .detach();
        }
        cx.default_global::<Buses>()
            .0
            .entry(window.window_handle().window_id())
            .or_default()
    }

    /// Register `entity` at `path` in `window`. The registration belongs to the entity and
    /// ends when it is released; [`ActionBus::release`] or [`ActionBus::unregister`] end it
    /// sooner. Registering a path another control holds takes the path over, so a rebuilt
    /// control just registers again; in debug builds, the displaced owner must be gone by
    /// the end of the update (it is a duplicate otherwise, two live controls on one path).
    #[track_caller]
    pub fn register<T: Observe + Drive>(
        path: &str,
        entity: &Entity<T>,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> ControlId {
        Self::register_in(
            path,
            entity,
            entity.downgrade().into(),
            kind,
            capabilities,
            window,
            cx,
        )
    }

    /// Register `child`, a control derived from `parent` (such as an XY pad's axis), at
    /// `path`. The registration lives as long as `parent`: a rebuilt parent takes the path
    /// over even while the old parent's children await release, and
    /// [`ActionBus::release`] of the parent releases it too.
    #[track_caller]
    pub fn register_child<T: Observe + Drive, P: 'static>(
        path: &str,
        child: &Entity<T>,
        parent: &Entity<P>,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> ControlId {
        Self::register_in(
            path,
            child,
            parent.downgrade().into(),
            kind,
            capabilities,
            window,
            cx,
        )
    }

    #[track_caller]
    fn register_in<T: Observe + Drive>(
        path: &str,
        entity: &Entity<T>,
        lifetime: guiraffe_gpui::AnyWeakEntity,
        kind: &'static str,
        capabilities: Capabilities,
        window: &Window,
        cx: &mut App,
    ) -> ControlId {
        let id = ControlId::intern(path, cx);
        let wid = window.window_handle().window_id();
        let owner = entity.entity_id();
        let site = Location::caller();
        if let Some(existing) = Self::window_bus(window, cx).entries.remove(&id)
            && existing.owner != owner
        {
            check_displaced(id, existing.lifetime, existing.site, site, Some(window), cx);
        }
        let release = cx.observe_release(entity, move |_, cx| {
            if let Some(bus) = cx.default_global::<Buses>().0.get_mut(&wid)
                && bus.entries.get(&id).is_some_and(|e| e.owner == owner)
            {
                bus.entries.remove(&id);
            }
        });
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
        id
    }

    /// Reserve `path` for a control built without a window. It registers in the window it
    /// first renders in through [`ActionBus::mount`], and moves there if it later renders
    /// in another. Until then, a query or a dispatch for the path in any window answers
    /// [`ActionError::NotMounted`]. The reservation ends with the entity. A path reserved
    /// twice is a duplicate, rejected in debug builds as [`ActionBus::register`] rejects one.
    #[track_caller]
    pub fn reserve<T: 'static>(path: &str, entity: &Entity<T>, cx: &mut App) -> ControlId {
        Self::reserve_in(path, entity, entity.downgrade().into(), cx)
    }

    /// [`ActionBus::reserve`] for a control derived from `parent`, living as long as it
    /// (see [`ActionBus::register_child`]).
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
                Self::drop_entry(id, existing.owner, existing.window, cx);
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
            Self::drop_entry(id, owner, reservation.window, cx);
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

    /// Remove `owner`'s registration of `id` in `window`, if it is still the occupant.
    fn drop_entry(
        id: ControlId,
        owner: guiraffe_gpui::EntityId,
        window: Option<WindowId>,
        cx: &mut App,
    ) {
        if let Some(window) = window
            && let Some(bus) = cx.default_global::<Buses>().0.get_mut(&window)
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
        if let Some(previous) = previous
            && let Some(bus) = cx.default_global::<Buses>().0.get_mut(&previous)
            && bus
                .entries
                .get(&id)
                .is_some_and(|entry| entry.owner == owner)
        {
            bus.entries.remove(&id);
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

    /// End this entity's registration of `id` in `window`, before re-keying or moving
    /// windows. [`ActionBus::release`] ends all of an entity's registrations.
    /// A stale owner cannot remove the current occupant of the same path.
    pub fn unregister<T: 'static>(
        id: ControlId,
        owner: &Entity<T>,
        window: &Window,
        cx: &mut App,
    ) -> bool {
        if Self::bus(window, cx)
            .ok()
            .and_then(|bus| bus.entries.get(&id))
            .is_none_or(|entry| entry.owner != owner.entity_id())
        {
            return false;
        }
        Self::window_bus(window, cx).entries.remove(&id);
        true
    }
    /// End every registration and reservation `owner` holds, in every window, including
    /// those of controls derived from it ([`ActionBus::register_child`]), for a host that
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
            for bus in cx.default_global::<Buses>().0.values_mut() {
                let before = bus.entries.len();
                bus.entries.retain(|_, e| !holds(e.owner, &e.lifetime));
                ended += before - bus.entries.len();
            }
        }
        ended
    }

    pub fn add_interceptor(hook: Rc<dyn Interceptor>, window: &Window, cx: &mut App) {
        let bus = Self::window_bus(window, cx);
        Rc::make_mut(&mut bus.hooks).push(hook);
    }
    fn bus<'a>(window: &Window, cx: &'a App) -> Result<&'a WindowBus, ActionError> {
        cx.try_global::<Buses>()
            .and_then(|b| b.0.get(&window.window_handle().window_id()))
            .ok_or(ActionError::UnknownTarget)
    }
    /// Enumerate this window's registered targets without taking snapshots.
    pub fn controls<'a>(
        window: &Window,
        cx: &'a App,
    ) -> impl Iterator<Item = (ControlId, &'static str, Capabilities)> + use<'a> {
        Self::bus(window, cx).into_iter().flat_map(|bus| {
            bus.entries
                .iter()
                .filter(|(_, entry)| entry.lifetime.is_upgradable())
                .map(|(id, entry)| (*id, entry.kind, entry.capabilities))
        })
    }
    pub fn describe(
        id: ControlId,
        window: &Window,
        cx: &App,
    ) -> Option<(&'static str, Capabilities)> {
        let entry = Self::bus(window, cx).ok()?.entries.get(&id)?;
        entry
            .lifetime
            .is_upgradable()
            .then_some((entry.kind, entry.capabilities))
    }
    /// The control's state. A panic in its [`Observe::snapshot`] is contained and answers
    /// [`ActionError::HandlerPanicked`].
    pub fn query(id: ControlId, window: &Window, cx: &App) -> Result<ControlSnapshot, ActionError> {
        let entry = Self::bus(window, cx)
            .ok()
            .and_then(|bus| bus.entries.get(&id))
            .ok_or_else(|| Self::missing(id, cx))?;
        catch_panic(|| entry.endpoint.snapshot(cx)).unwrap_or_else(|payload| {
            if cx.panic_policy() == PanicPolicy::Propagate {
                payload.resume();
            }
            Err(ActionError::HandlerPanicked {
                control: id,
                action: SharedString::new_static("query"),
            })
        })
    }

    /// Apply `action` to a target as one unit: if the control panics, every store it wrote
    /// goes back to its state and history before the action, and the result is
    /// [`ActionError::HandlerPanicked`].
    pub fn dispatch(
        id: ControlId,
        action: &Action,
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let bus = Self::bus(window, cx).map_err(|_| Self::missing(id, cx))?;
        let entry = bus.entries.get(&id);
        let kind = entry.map(|e| e.kind);
        let target = entry.map(|e| e.endpoint.clone());
        let hooks = (!bus.hooks.is_empty()).then(|| bus.hooks.clone());
        crate::crash::note_action(id, action, source, cx);
        let mut transaction = Some(Transaction::begin());
        let mut panics = Panics::new();
        let result = match &hooks {
            // The empty interceptor list costs a branch (design section 8.5).
            None => {
                let target = target.ok_or_else(|| Self::missing(id, cx))?;
                match catch_panic(|| with_source(source, || target.apply(action, window, cx))) {
                    Ok(result) => result,
                    Err(payload) => {
                        Self::panicked(id, action, payload, &mut transaction, &mut panics, cx)
                    }
                }
            }
            Some(hooks) => Self::run(
                id,
                target.as_deref(),
                hooks,
                action,
                source,
                &mut transaction,
                &mut panics,
                window,
                cx,
            ),
        };
        if let Some(transaction) = transaction {
            transaction.commit(cx);
        }
        if let Err(error) = &result {
            report_gesture(kind, action, source, error);
            report_panics(panics, cx);
        } else if !panics.is_empty() {
            report_panics(panics, cx);
        }
        result
    }

    /// Take back what a panicking action, or its batch, wrote.
    #[cold]
    fn panicked(
        id: ControlId,
        action: &Action,
        payload: PanicPayload,
        transaction: &mut Option<Transaction>,
        panics: &mut Panics,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        if let Some(transaction) = transaction.take() {
            transaction.roll_back(cx);
        }
        panics.push(("action", payload));
        Err(ActionError::HandlerPanicked {
            control: id,
            action: action.name.clone(),
        })
    }

    /// The outermost `dispatch_batch` running now, as a serial that differs for each
    /// batch, or `None` outside a batch. A store with history joins the batch's undo
    /// group when it is written during one.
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
        id: ControlId,
        actions: &[Action],
        source: Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Batch {
        let bus = match Self::bus(window, cx) {
            Ok(bus) => bus,
            Err(error) => {
                return Batch {
                    outcomes: Outcomes::new(),
                    error: Some(BatchError { index: 0, error }),
                };
            }
        };
        let entry = bus.entries.get(&id);
        let kind = entry.map(|e| e.kind);
        let target = entry.map(|e| e.endpoint.clone());
        let hooks = bus.hooks.clone();
        let open = cx.default_global::<OpenBatch>();
        if open.depth.get() == 0 {
            open.serial.set(open.serial.get().wrapping_add(1));
        }
        open.depth.set(open.depth.get() + 1);
        let group = Group {
            id,
            source,
            len: actions.len(),
        };
        let mut transaction = Some(Transaction::begin());
        let mut panics = Panics::new();
        for hook in hooks.iter() {
            contain_hook(&mut panics, || hook.begin_group(group, window, cx));
        }
        let mut outcomes = Outcomes::new();
        let mut failed = None;
        for (index, action) in actions.iter().enumerate() {
            crate::crash::note_action(id, action, source, cx);
            match Self::run(
                id,
                target.as_deref(),
                &hooks,
                action,
                source,
                &mut transaction,
                &mut panics,
                window,
                cx,
            ) {
                Ok(outcome) => outcomes.push(outcome),
                Err(error) => {
                    report_gesture(kind, action, source, &error);
                    failed = Some((index, error));
                    break;
                }
            }
        }
        let result = match &failed {
            None => Ok(()),
            Some((_, error)) => Err(error.clone()),
        };
        for hook in hooks.iter().rev() {
            contain_hook(&mut panics, || hook.end_group(group, &result, window, cx));
        }
        match transaction {
            Some(transaction) => transaction.commit(cx),
            None => outcomes.clear(),
        }
        if let Some(open) = cx.try_global::<OpenBatch>() {
            open.depth.set(open.depth.get().saturating_sub(1));
        }
        if !panics.is_empty() {
            report_panics(panics, cx);
        }
        Batch {
            outcomes,
            error: failed.map(|(index, error)| BatchError { index, error }),
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one call shared by dispatch and batch"
    )]
    fn run(
        id: ControlId,
        target: Option<&dyn Endpoint>,
        hooks: &[Rc<dyn Interceptor>],
        action: &Action,
        source: Source,
        transaction: &mut Option<Transaction>,
        panics: &mut Panics,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Outcome, ActionError> {
        let mut called = 0;
        let result = catch_panic(|| {
            hooks
                .iter()
                .try_for_each(|hook| {
                    called += 1;
                    hook.before(id, action, source, window, cx)
                })
                .and_then(|()| {
                    let target = target.ok_or_else(|| Self::missing(id, cx))?;
                    with_source(source, || target.apply(action, window, cx))
                })
        });
        let result = match result {
            Ok(result) => result,
            Err(payload) => Self::panicked(id, action, payload, transaction, panics, cx),
        };
        for hook in hooks[..called].iter().rev() {
            contain_hook(panics, || {
                hook.after(id, action, source, &result, window, cx);
            });
        }
        result
    }
}

/// Panics caught during a dispatch. They are reported last, because reporting goes on
/// unwinding under [`PanicPolicy::Propagate`].
type Panics = Vec<(&'static str, PanicPayload)>;

/// An observing hook's panic does not undo the action it observed.
fn contain_hook(panics: &mut Panics, hook: impl FnOnce()) {
    if let Err(payload) = catch_panic(hook) {
        panics.push(("action interceptor", payload));
    }
}

#[cold]
fn report_panics(panics: Panics, cx: &mut App) {
    for (boundary, payload) in panics {
        cx.report_panic(boundary, payload);
    }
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
    /// under [`ActionBus::dispatch`] or [`ActionBus::dispatch_batch`], or while delivering its deferred callback.
    /// Otherwise `None`. Nested dispatches see their own source and restore the outer one.
    pub fn current_source(_cx: &App) -> Option<Source> {
        CURRENT_SOURCE.with(std::cell::Cell::get)
    }
}

/// Shared names on the action wire. Domain controls may define additional names.
pub mod names {
    pub const SET_VALUE: &str = "set_value";
    pub const ACTIVATE: &str = "activate";
    pub const TOGGLE: &str = "toggle";
    pub const OPEN: &str = "open";
    pub const CLOSE: &str = "close";
    pub const SELECT: &str = "select";
    pub const FOCUS: &str = "focus";
    pub const SCROLL_TO: &str = "scroll_to";
    pub const INCREMENT: &str = "increment";
    pub const DECREMENT: &str = "decrement";
    pub const NEXT: &str = "next";
    pub const PREVIOUS: &str = "previous";
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{AppContext, Empty, TestAppContext};

    #[test]
    fn bus_ids_stop_below_two_to_the_53() {
        assert_eq!(bus_id(0.0), Some(0));
        assert_eq!(bus_id(MAX_BUS_ID as f64), Some(MAX_BUS_ID));
        // 2^53 is ambiguous: 2^53 + 1 encodes to the same f64.
        assert_eq!((MAX_BUS_ID + 2) as f64, (MAX_BUS_ID + 1) as f64);
        assert_eq!(bus_id((MAX_BUS_ID + 1) as f64), None);
        assert_eq!(bus_id(u64::MAX as f64), None);
        assert_eq!(bus_id(-1.0), None);
        assert_eq!(bus_id(1.5), None);
        assert_eq!(bus_id(f64::NAN), None);
        assert_eq!(bus_id(f64::INFINITY), None);
    }

    #[test]
    fn rejected_gestures_report_once_per_kind_and_field() {
        let mut reports = GestureReports::default();
        let action = Action {
            name: "move".into(),
            payload: Value::Null,
        };
        let invalid = ActionError::Invalid("track");
        let report = reports.note("tracks", &action, Source::Pointer, &invalid);
        assert!(
            report
                .as_deref()
                .is_some_and(|r| r.contains("tracks") && r.contains("invalid track")),
            "{report:?}"
        );
        // A drag repeats the same failure: reported once.
        assert_eq!(
            reports.note("tracks", &action, Source::Pointer, &invalid),
            None
        );
        assert!(
            reports
                .note(
                    "tracks",
                    &action,
                    Source::Keyboard,
                    &ActionError::Invalid("clip")
                )
                .is_some()
        );
        assert!(
            reports
                .note("dope-sheet", &action, Source::Pointer, &invalid)
                .is_some()
        );
        // Scripts and MCP clients get the error back; other errors are not decode failures.
        let fresh = ActionError::Invalid("other");
        assert_eq!(
            reports.note("tracks", &action, Source::Script, &fresh),
            None
        );
        assert_eq!(reports.note("tracks", &action, Source::Mcp, &fresh), None);
        assert_eq!(
            reports.note("tracks", &action, Source::Pointer, &ActionError::Disabled),
            None
        );
    }

    #[test]
    fn erased_action_roundtrip() {
        let input = serde_json::json!({"name":"select","payload":{"indices":[1,3]}});
        assert_eq!(
            Action::from_json(&input).map(|action| action.to_json()),
            Ok(input)
        );
        assert!(Action::from_json(&serde_json::json!({"name":"select"})).is_err());
    }
    #[test]
    fn flags_enumerate_only_advertised_actions() {
        let flags = Capabilities::TOGGLE
            | Capabilities::FOCUS
            | Capabilities::NEXT
            | Capabilities::PREVIOUS;
        assert_eq!(
            flags.action_names().collect::<Vec<_>>(),
            [names::TOGGLE, names::FOCUS, names::NEXT, names::PREVIOUS]
        );
        assert_eq!(Capabilities::all().action_names().count(), 12);
    }

    struct Toggle(bool);
    impl Observe for Toggle {
        type Snapshot = ControlSnapshot;
        fn snapshot(&self, _: &App) -> ControlSnapshot {
            ControlSnapshot {
                checked: Some(self.0),
                ..Default::default()
            }
        }
    }
    impl guiraffe_gpui::EventEmitter<bool> for Toggle {}
    /// A typed outcome with its erased conversion.
    struct Toggled(bool);
    impl From<Toggled> for Outcome {
        fn from(Toggled(on): Toggled) -> Self {
            Self(Value::Bool(on))
        }
    }
    impl Drive for Toggle {
        type Action = ();
        type Output = Toggled;
        fn decode(action: &Action) -> Result<(), ActionError> {
            if action.name == names::TOGGLE {
                Ok(())
            } else {
                Err(ActionError::Unsupported)
            }
        }
        fn apply(
            &mut self,
            _: (),
            _: &mut Window,
            cx: &mut Context<Self>,
        ) -> Result<Toggled, ActionError> {
            self.0 = !self.0;
            cx.emit(self.0);
            Ok(Toggled(self.0))
        }
    }
    #[guiraffe_gpui::test]
    fn dropped_controls_disappear_before_release_callbacks_run(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        // Let GPUI deliver entity creation before dropping the last handle.
        let toggle = vcx.update(|_, cx| cx.new(|_| Toggle(false)));
        vcx.update(|window, cx| {
            let id = ActionBus::register("p", &toggle, "toggle", Capabilities::TOGGLE, window, cx);
            assert!(ActionBus::describe(id, window, cx).is_some());
            assert!(ActionBus::controls(window, cx).any(|e| e.0 == id));
            drop(toggle);
            assert!(ActionBus::describe(id, window, cx).is_none());
            assert!(!ActionBus::controls(window, cx).any(|e| e.0 == id));
        });
    }

    #[guiraffe_gpui::test]
    fn a_displaced_owners_release_leaves_the_new_occupant(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let old = vcx.update(|window, cx| {
            let old = cx.new(|_| Toggle(false));
            ActionBus::register("p", &old, "toggle", Capabilities::TOGGLE, window, cx);
            old
        });
        let (id, _new) = vcx.update(|window, cx| {
            let new = cx.new(|_| Toggle(true));
            let id = ActionBus::register("p", &new, "toggle", Capabilities::TOGGLE, window, cx);
            (id, new)
        });
        drop(old);
        vcx.update(|_, _| {});
        vcx.update(|window, cx| {
            window.simulate_next_frame(cx);
            assert_eq!(
                ActionBus::query(id, window, cx).map(|s| s.checked),
                Ok(Some(true))
            );
            // A stale owner cannot unregister or release the new occupant.
        });
    }

    #[guiraffe_gpui::test]
    fn windows_share_path_identity_and_resolve_their_own_targets(cx: &mut TestAppContext) {
        let (_, first) = cx.add_window_view(|_, _| Empty);
        let (first_id, _keep_first) = first.update(|window, cx| {
            let entity = cx.new(|_| Toggle(true));
            let id = ActionBus::register(
                "panel/theme",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            (id, entity)
        });
        let (_, second) = cx.add_window_view(|_, _| Empty);
        second.update(|window, cx| {
            assert_eq!(ControlId::lookup("panel/theme", cx), Some(first_id));
            assert_eq!(
                ActionBus::query(first_id, window, cx),
                Err(ActionError::UnknownTarget)
            );
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register(
                "panel/theme",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            assert_eq!(first_id, id);
            assert_eq!(id.path(cx), Some("panel/theme"));
            assert_eq!(
                ActionBus::query(id, window, cx).map(|s| s.checked),
                Ok(Some(false))
            );
            assert_eq!(
                ActionBus::controls(window, cx).collect::<Vec<_>>(),
                [(id, "toggle", Capabilities::TOGGLE)]
            );
        });
    }

    #[guiraffe_gpui::test]
    fn denied_dispatch_preserves_state_and_reports_outcome(cx: &mut TestAppContext) {
        struct Deny(std::cell::Cell<usize>);
        impl Interceptor for Deny {
            fn before(
                &self,
                _: ControlId,
                _: &Action,
                _: Source,
                _: &Window,
                _: &App,
            ) -> Result<(), ActionError> {
                Err(ActionError::ReadOnly)
            }
            fn after(
                &self,
                _: ControlId,
                _: &Action,
                _: Source,
                result: &Result<Outcome, ActionError>,
                _: &Window,
                _: &App,
            ) {
                assert_eq!(result, &Err(ActionError::ReadOnly));
                self.0.set(self.0.get() + 1);
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let (entity, id) = vcx.update(|window, cx| {
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register(
                "panel/control",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            let deny = Rc::new(Deny(std::cell::Cell::new(0)));
            ActionBus::add_interceptor(deny.clone(), window, cx);
            let action = Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch(id, &action, Source::Mcp, window, cx),
                Err(ActionError::ReadOnly)
            );
            assert_eq!(deny.0.get(), 1);
            assert!(!entity.read(cx).0);
            (entity, id)
        });
        vcx.update(|_, _| drop(entity));
        vcx.run_until_parked();
        vcx.update(|window, cx| assert_eq!(ActionBus::describe(id, window, cx), None));
    }

    #[guiraffe_gpui::test]
    fn every_source_reaches_the_same_control(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let entity = vcx.update(|_, cx| {
            let entity = cx.new(|_| Toggle(false));
            let events = events.clone();
            cx.subscribe(&entity, move |_, value, _| events.borrow_mut().push(*value))
                .detach();
            entity
        });
        vcx.update(|window, cx| {
            let id = ActionBus::register(
                "settings/theme",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            assert_eq!(ControlId::lookup("settings/theme", cx), Some(id));
            let action = Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            };
            for (i, source) in [
                Source::Pointer,
                Source::Keyboard,
                Source::Shortcut,
                Source::Spotlight,
                Source::Ribbon,
                Source::DataUi,
                Source::Script,
                Source::Mcp,
                Source::Replay,
                Source::Host,
                Source::Devtools,
                Source::Test,
            ]
            .into_iter()
            .enumerate()
            {
                assert_eq!(
                    ActionBus::dispatch(id, &action, source, window, cx),
                    Ok(Outcome(Value::Bool(i % 2 == 0)))
                );
                assert_eq!(
                    ActionBus::query(id, window, cx).map(|s| s.checked),
                    Ok(Some(i % 2 == 0))
                );
            }
            let invalid = Action {
                name: names::OPEN.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch(id, &invalid, Source::Mcp, window, cx),
                Err(ActionError::Unsupported)
            );
            assert_eq!(
                ActionBus::query(id, window, cx).map(|s| s.checked),
                Ok(Some(false))
            );
            let stranger = cx.new(|_| Toggle(false));
            assert!(!ActionBus::unregister(id, &stranger, window, cx));
            assert!(ActionBus::unregister(id, &entity, window, cx));
            assert_eq!(
                ActionBus::dispatch(id, &action, Source::Script, window, cx),
                Err(ActionError::UnknownTarget)
            );
        });
        assert_eq!(
            *events.borrow(),
            [
                true, false, true, false, true, false, true, false, true, false, true, false
            ]
        );
    }

    #[guiraffe_gpui::test]
    fn batch_is_one_group_and_hooks_see_outcomes_and_state(cx: &mut TestAppContext) {
        use std::cell::RefCell;
        #[derive(Default)]
        struct Record {
            target: RefCell<Option<Entity<Toggle>>>,
            log: RefCell<Vec<String>>,
        }
        impl Interceptor for Record {
            fn before(
                &self,
                _: ControlId,
                action: &Action,
                _: Source,
                _: &Window,
                cx: &App,
            ) -> Result<(), ActionError> {
                // Read access: a permission check can consult current state.
                let on = self.target.borrow().as_ref().map(|e| e.read(cx).0);
                self.log
                    .borrow_mut()
                    .push(format!("before {} {on:?}", action.name));
                if action.name == names::OPEN {
                    return Err(ActionError::ReadOnly);
                }
                Ok(())
            }
            fn after(
                &self,
                _: ControlId,
                _: &Action,
                _: Source,
                result: &Result<Outcome, ActionError>,
                _: &Window,
                _: &App,
            ) {
                self.log.borrow_mut().push(format!("after {result:?}"));
            }
            fn begin_group(&self, group: Group, _: &Window, _: &App) {
                self.log
                    .borrow_mut()
                    .push(format!("begin {} {:?}", group.len, group.source));
            }
            fn end_group(&self, _: Group, result: &Result<(), ActionError>, _: &Window, _: &App) {
                self.log.borrow_mut().push(format!("end {result:?}"));
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, cx| {
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register(
                "grid/steps",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            let hook = Rc::new(Record::default());
            *hook.target.borrow_mut() = Some(entity.clone());
            ActionBus::add_interceptor(hook.clone(), window, cx);
            let toggle = Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            };
            let open = Action {
                name: names::OPEN.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch_batch(
                    id,
                    &[toggle.clone(), toggle.clone()],
                    Source::Pointer,
                    window,
                    cx
                ),
                Batch {
                    error: None,
                    outcomes: Outcomes::from_iter([
                        Outcome(Value::Bool(true)),
                        Outcome(Value::Bool(false))
                    ]),
                }
            );
            assert_eq!(
                ActionBus::dispatch_batch(
                    id,
                    &[toggle.clone(), open, toggle],
                    Source::Pointer,
                    window,
                    cx
                ),
                Batch {
                    outcomes: Outcomes::from_iter([Outcome(Value::Bool(true))]),
                    error: Some(BatchError {
                        index: 1,
                        error: ActionError::ReadOnly,
                    }),
                }
            );
            assert!(entity.read(cx).0, "the rejected action stops the batch");
            assert_eq!(
                *hook.log.borrow(),
                [
                    "begin 2 Pointer",
                    "before toggle Some(false)",
                    "after Ok(Outcome(Bool(true)))",
                    "before toggle Some(true)",
                    "after Ok(Outcome(Bool(false)))",
                    "end Ok(())",
                    "begin 3 Pointer",
                    "before toggle Some(false)",
                    "after Ok(Outcome(Bool(true)))",
                    "before open Some(true)",
                    "after Err(ReadOnly)",
                    "end Err(ReadOnly)",
                ]
            );
            drop(hook.target.borrow_mut().take());
        });
    }

    #[guiraffe_gpui::test]
    fn apply_sees_its_own_source_and_nested_dispatch_restores_it(cx: &mut TestAppContext) {
        use std::cell::RefCell;
        struct Probe {
            inner: Option<ControlId>,
            seen: Rc<RefCell<Vec<Option<Source>>>>,
        }
        impl Observe for Probe {
            type Snapshot = ControlSnapshot;
            fn snapshot(&self, _: &App) -> ControlSnapshot {
                ControlSnapshot::default()
            }
        }
        impl Drive for Probe {
            type Action = ();
            type Output = ();
            fn decode(_: &Action) -> Result<(), ActionError> {
                Ok(())
            }
            fn apply(
                &mut self,
                _: (),
                window: &mut Window,
                cx: &mut Context<Self>,
            ) -> Result<(), ActionError> {
                self.seen.borrow_mut().push(ActionBus::current_source(cx));
                if let Some(inner) = self.inner {
                    let action = Action {
                        name: names::ACTIVATE.into(),
                        payload: Value::Null,
                    };
                    ActionBus::dispatch(inner, &action, Source::Script, window, cx)?;
                    self.seen.borrow_mut().push(ActionBus::current_source(cx));
                }
                Ok(())
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let seen = Rc::new(RefCell::new(Vec::new()));
        vcx.update(|window, cx| {
            let inner = cx.new(|_| Probe {
                inner: None,
                seen: seen.clone(),
            });
            let inner_id = ActionBus::register(
                "nest/inner",
                &inner,
                "probe",
                Capabilities::ACTIVATE,
                window,
                cx,
            );
            let outer = cx.new(|_| Probe {
                inner: Some(inner_id),
                seen: seen.clone(),
            });
            let outer_id = ActionBus::register(
                "nest/outer",
                &outer,
                "probe",
                Capabilities::ACTIVATE,
                window,
                cx,
            );
            let action = Action {
                name: names::ACTIVATE.into(),
                payload: Value::Null,
            };
            assert_eq!(ActionBus::current_source(cx), None);
            assert!(ActionBus::dispatch(outer_id, &action, Source::Mcp, window, cx).is_ok());
            assert_eq!(ActionBus::current_source(cx), None);
            assert!(
                ActionBus::dispatch_batch(outer_id, &[action], Source::Ribbon, window, cx)
                    .into_result()
                    .is_ok()
            );
            assert_eq!(ActionBus::current_source(cx), None);
            drop((inner, outer));
        });
        assert_eq!(
            *seen.borrow(),
            [
                Some(Source::Mcp),
                Some(Source::Script),
                Some(Source::Mcp),
                Some(Source::Ribbon),
                Some(Source::Script),
                Some(Source::Ribbon),
            ]
        );
    }

    #[guiraffe_gpui::test]
    fn decode_for_sees_the_control_state(cx: &mut TestAppContext) {
        // A control whose wire actions depend on its state: `select` takes an item name.
        struct Items(Vec<&'static str>, Option<usize>);
        impl Observe for Items {
            type Snapshot = ControlSnapshot;
            fn snapshot(&self, _: &App) -> ControlSnapshot {
                ControlSnapshot::default()
            }
        }
        impl Drive for Items {
            type Action = usize;
            type Output = ();
            fn decode(_: &Action) -> Result<usize, ActionError> {
                Err(ActionError::Unsupported)
            }
            fn decode_for(&self, action: &Action) -> Result<usize, ActionError> {
                let Value::Str(name) = &action.payload else {
                    return Err(ActionError::Invalid("expected an item name"));
                };
                self.0
                    .iter()
                    .position(|item| *item == name.as_ref())
                    .ok_or(ActionError::Invalid("no such item"))
            }
            fn apply(
                &mut self,
                index: usize,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Result<(), ActionError> {
                self.1 = Some(index);
                Ok(())
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, cx| {
            let entity = cx.new(|_| Items(vec!["a", "b"], None));
            let id =
                ActionBus::register("items", &entity, "items", Capabilities::SELECT, window, cx);
            let pick = |name: &'static str| Action {
                name: names::SELECT.into(),
                payload: Value::Str(name.into()),
            };
            assert_eq!(
                ActionBus::dispatch(id, &pick("b"), Source::Mcp, window, cx),
                Ok(Outcome::EMPTY)
            );
            assert_eq!(entity.read(cx).1, Some(1));
            assert_eq!(
                ActionBus::dispatch(id, &pick("z"), Source::Mcp, window, cx),
                Err(ActionError::Invalid("no such item"))
            );
            assert_eq!(entity.read(cx).1, Some(1));
        });
    }
}
