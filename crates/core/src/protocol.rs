//! The control protocol: every control and store an app registers has a path, a snapshot and
//! named actions, and pointers, shortcuts, commands, scripts, tests and MCP clients all use
//! the same ones, through the [`ActionBus`].
//!
//! The contract:
//! - A path names a target for as long as an app exists. Persist paths; a [`ControlId`]
//!   belongs to one [`App`].
//! - An action is data: a name and a [`Value`]. The shared names are in [`names`]; a control
//!   documents its own.
//! - No window is needed to find, query or drive a target. An action that does need one
//!   says so with [`ActionError::NeedsWindow`].
//! - Types that can grow have private fields or are `#[non_exhaustive]`.
use crate::widget_value::Value;
use guiraffe_gpui::{AnyWindowHandle, App, Global, SharedString, Window};
use std::{collections::HashMap, rc::Rc};

mod bus;
mod context;
#[doc(hidden)]
pub mod control;
mod record;
#[doc(hidden)]
pub mod transaction;
pub use bus::{ActionBus, enter_window, with_source};
#[doc(hidden)]
pub use bus::{CommandFailure, CommandRun, set_command_runner};
pub use context::ActionContext;
pub use record::{Recorded, Recorder, replay, replay_in};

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

/// Reasons the bus or a control rejects an action. More variants may follow.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ActionError {
    #[error("there is no such target")]
    UnknownTarget,
    /// Several windows hold the path: name one with [`ControlId::at`].
    #[error("several windows hold this target; name the window")]
    Ambiguous,
    /// The path is reserved by a control built without a window
    /// ([`ActionBus::reserve`]) that has not rendered in this window yet.
    #[error("the control has not been shown yet")]
    NotMounted,
    /// The action works on a window, and there is none, or the target's window is being
    /// updated by the caller. Inside an update, use [`ActionBus::dispatch_in`].
    #[error("the action needs a window")]
    NeedsWindow,
    #[error("the target does not support this action")]
    Unsupported,
    #[error("the target is disabled")]
    Disabled,
    #[error("invalid action: {0}")]
    Invalid(&'static str),
    #[error("the target is read-only")]
    ReadOnly,
    /// The control or command, or an interceptor deciding on the action, panicked. Stores are
    /// back to what they held before the action, or before the whole batch.
    #[error("the handler of `{action}` panicked; its changes were taken back")]
    HandlerPanicked {
        /// `None` when it was a command; `action` is then its id.
        control: Option<ControlId>,
        action: SharedString,
    },
    /// A command ran and failed, for this reason.
    #[error("{0}")]
    Failed(SharedString),
}

/// A target of the bus: a control, and the window it is in when several hold its path.
/// Made from a [`ControlId`], or by [`ControlId::at`].
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Target {
    id: ControlId,
    window: Option<AnyWindowHandle>,
}

impl From<ControlId> for Target {
    fn from(id: ControlId) -> Self {
        Self { id, window: None }
    }
}

impl ControlId {
    /// This control in `window`, for a path that several windows hold.
    pub fn at(self, window: impl Into<AnyWindowHandle>) -> Target {
        Target {
            id: self,
            window: Some(window.into()),
        }
    }
}

/// A registered target, as [`ActionBus::controls`] and [`ActionBus::describe`] report it.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ControlInfo {
    pub id: ControlId,
    /// What it is, such as `"toggle"` or `"store"`.
    pub kind: &'static str,
    pub capabilities: Capabilities,
    /// The window it is registered in; `None` when it is registered with the app.
    pub window: Option<AnyWindowHandle>,
}

/// An action a target takes beyond the shared ones in its [`Capabilities`], for discovery
/// by scripts and MCP clients. See [`Drive::actions`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ActionSpec {
    pub name: guiraffe_gpui::SharedString,
    /// The payload's fields, in order; empty when it takes none.
    pub args: Rc<[guiraffe_gpui::SharedString]>,
}

impl ActionSpec {
    pub fn new(
        name: impl Into<guiraffe_gpui::SharedString>,
        args: impl IntoIterator<Item = guiraffe_gpui::SharedString>,
    ) -> Self {
        Self {
            name: name.into(),
            args: args.into_iter().collect(),
        }
    }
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
    /// The actions it takes beyond the shared ones, for discovery. Empty by default.
    fn actions(&self, _cx: &App) -> Vec<ActionSpec> {
        Vec::new()
    }
    /// Apply `action`. `cx` derefs to the control's own context; it also carries the source,
    /// and the window for the actions that need one.
    fn apply(
        &mut self,
        action: Self::Action,
        cx: &mut ActionContext<'_, Self>,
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
#[derive(Copy, Clone)]
pub struct Group<'a> {
    id: ControlId,
    source: Source,
    len: usize,
    window: Option<&'a Window>,
}

impl<'a> Group<'a> {
    pub fn id(&self) -> ControlId {
        self.id
    }
    pub fn source(&self) -> Source {
        self.source
    }
    /// How many actions were asked for. Fewer run when one is rejected.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn window(&self) -> Option<&'a Window> {
        self.window
    }
}

/// One action on its way to a control or store, or one run of a command, as an
/// [`Interceptor`] sees it.
///
/// | What runs | `control()` | `command()` | `action()` |
/// |---|---|---|---|
/// | An action | its target | `None` | the action |
/// | A command | `None` | its id | the id as name, the arguments as payload |
/// | A command declared as a control action | its target | its id | the control's action |
///
/// Each runs once through the interceptors. What a command's handler dispatches runs through
/// them too, as actions of their own.
#[derive(Copy, Clone)]
pub struct ActionCall<'a> {
    control: Option<ControlId>,
    command: Option<&'a str>,
    action: &'a Action,
    source: Source,
    window: Option<&'a Window>,
}

impl<'a> ActionCall<'a> {
    /// The control or store the action is for; `None` for a command with a handler.
    pub fn control(&self) -> Option<ControlId> {
        self.control
    }
    /// The id of the command that runs; `None` for an action no command declared.
    pub fn command(&self) -> Option<&'a str> {
        self.command
    }
    /// The control's path, or else the command's id.
    pub fn path<'b>(&self, cx: &'b App) -> Option<&'b str>
    where
        'a: 'b,
    {
        match self.control {
            Some(control) => control.path(cx),
            None => self.command,
        }
    }
    /// The action. For a command with a handler, its name is the command id and its payload a
    /// record of the arguments, or null without any.
    pub fn action(&self) -> &'a Action {
        self.action
    }
    pub fn source(&self) -> Source {
        self.source
    }
    /// The window the action is applied in, when there is one.
    pub fn window(&self) -> Option<&'a Window> {
        self.window
    }
    /// Whether `result` says that this call panicked, so its changes were taken back.
    fn panicked(&self, result: &Result<Outcome, ActionError>) -> bool {
        matches!(result, Err(ActionError::HandlerPanicked { control, action })
            if *control == self.control && *action == self.action.name)
    }
}

/// Observes and may veto actions and commands, for the whole app ([`ActionBus::add_interceptor`]) or
/// one window ([`ActionBus::add_interceptor_in`]). Hooks can read the app, so they can
/// consult a store for permission checks or recording. Every method has a default that lets
/// the action through.
pub trait Interceptor {
    /// Before the action is applied or the command runs; an error rejects it.
    fn before(&self, _call: &ActionCall<'_>, _cx: &App) -> Result<(), ActionError> {
        Ok(())
    }
    /// After the action was applied or rejected.
    fn after(&self, _call: &ActionCall<'_>, _result: &Result<Outcome, ActionError>, _cx: &App) {}
    /// A batch starts; its actions follow as ordinary `before`/`after` calls.
    fn begin_group(&self, _group: &Group<'_>, _cx: &App) {}
    /// The batch ended, after its last applied or rejected action. If that action panicked
    /// the whole batch has been taken back.
    fn end_group(&self, _group: &Group<'_>, _result: &Result<(), ActionError>, _cx: &App) {}
}

bitflags::bitflags! {
    /// The shared actions offered by a registered control.
    /// Bits 12 through 63 are reserved for future shared actions.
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
    use guiraffe_gpui::{AppContext, Empty, Entity, TestAppContext};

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
            cx: &mut ActionContext<'_, Self>,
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
            let id =
                ActionBus::register_in("p", &toggle, "toggle", Capabilities::TOGGLE, window, cx);
            assert!(ActionBus::describe_in(id, window, cx).is_ok());
            assert!(ActionBus::controls_in(window, cx).any(|e| e.id == id));
            drop(toggle);
            assert!(ActionBus::describe_in(id, window, cx).is_err());
            assert!(!ActionBus::controls_in(window, cx).any(|e| e.id == id));
        });
    }

    #[guiraffe_gpui::test]
    fn a_displaced_owners_release_leaves_the_new_occupant(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let old = vcx.update(|window, cx| {
            let old = cx.new(|_| Toggle(false));
            ActionBus::register_in("p", &old, "toggle", Capabilities::TOGGLE, window, cx);
            old
        });
        let (id, _new) = vcx.update(|window, cx| {
            let new = cx.new(|_| Toggle(true));
            let id = ActionBus::register_in("p", &new, "toggle", Capabilities::TOGGLE, window, cx);
            (id, new)
        });
        drop(old);
        vcx.update(|_, _| {});
        vcx.update(|window, cx| {
            window.simulate_next_frame(cx);
            assert_eq!(
                ActionBus::query_in(id, window, cx).map(|s| s.checked),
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
            let id = ActionBus::register_in(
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
                ActionBus::query_in(first_id, window, cx),
                Err(ActionError::UnknownTarget)
            );
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register_in(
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
                ActionBus::query_in(id, window, cx).map(|s| s.checked),
                Ok(Some(false))
            );
            assert_eq!(
                ActionBus::controls_in(window, cx)
                    .map(|c| (c.id, c.kind))
                    .collect::<Vec<_>>(),
                [(id, "toggle")]
            );
        });
    }

    #[guiraffe_gpui::test]
    fn denied_dispatch_preserves_state_and_reports_outcome(cx: &mut TestAppContext) {
        struct Deny(std::cell::Cell<usize>);
        impl Interceptor for Deny {
            fn before(&self, _: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
                Err(ActionError::ReadOnly)
            }
            fn after(&self, _: &ActionCall<'_>, result: &Result<Outcome, ActionError>, _: &App) {
                assert_eq!(result, &Err(ActionError::ReadOnly));
                self.0.set(self.0.get() + 1);
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        let (entity, id) = vcx.update(|window, cx| {
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register_in(
                "panel/control",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            let deny = Rc::new(Deny(std::cell::Cell::new(0)));
            ActionBus::add_interceptor_in(deny.clone(), window, cx);
            let action = Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch_in(id, &action, Source::Mcp, window, cx),
                Err(ActionError::ReadOnly)
            );
            assert_eq!(deny.0.get(), 1);
            assert!(!entity.read(cx).0);
            (entity, id)
        });
        vcx.update(|_, _| drop(entity));
        vcx.run_until_parked();
        vcx.update(|window, cx| assert!(ActionBus::describe_in(id, window, cx).is_err()));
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
            let id = ActionBus::register_in(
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
                    ActionBus::dispatch_in(id, &action, source, window, cx),
                    Ok(Outcome(Value::Bool(i % 2 == 0)))
                );
                assert_eq!(
                    ActionBus::query_in(id, window, cx).map(|s| s.checked),
                    Ok(Some(i % 2 == 0))
                );
            }
            let invalid = Action {
                name: names::OPEN.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch_in(id, &invalid, Source::Mcp, window, cx),
                Err(ActionError::Unsupported)
            );
            assert_eq!(
                ActionBus::query_in(id, window, cx).map(|s| s.checked),
                Ok(Some(false))
            );
            let stranger = cx.new(|_| Toggle(false));
            assert!(!ActionBus::unregister(id, &stranger, cx));
            assert!(ActionBus::unregister(id, &entity, cx));
            assert_eq!(
                ActionBus::dispatch_in(id, &action, Source::Script, window, cx),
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
            fn before(&self, call: &ActionCall<'_>, cx: &App) -> Result<(), ActionError> {
                // Read access: a permission check can consult current state.
                let on = self.target.borrow().as_ref().map(|e| e.read(cx).0);
                self.log
                    .borrow_mut()
                    .push(format!("before {} {on:?}", call.action().name));
                if call.action().name == names::OPEN {
                    return Err(ActionError::ReadOnly);
                }
                Ok(())
            }
            fn after(&self, _: &ActionCall<'_>, result: &Result<Outcome, ActionError>, _: &App) {
                self.log.borrow_mut().push(format!("after {result:?}"));
            }
            fn begin_group(&self, group: &Group<'_>, _: &App) {
                self.log
                    .borrow_mut()
                    .push(format!("begin {} {:?}", group.len(), group.source()));
            }
            fn end_group(&self, _: &Group<'_>, result: &Result<(), ActionError>, _: &App) {
                self.log.borrow_mut().push(format!("end {result:?}"));
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, cx| {
            let entity = cx.new(|_| Toggle(false));
            let id = ActionBus::register_in(
                "grid/steps",
                &entity,
                "toggle",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            let hook = Rc::new(Record::default());
            *hook.target.borrow_mut() = Some(entity.clone());
            ActionBus::add_interceptor_in(hook.clone(), window, cx);
            let toggle = Action {
                name: names::TOGGLE.into(),
                payload: Value::Null,
            };
            let open = Action {
                name: names::OPEN.into(),
                payload: Value::Null,
            };
            assert_eq!(
                ActionBus::dispatch_batch_in(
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
                ActionBus::dispatch_batch_in(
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
                cx: &mut ActionContext<'_, Self>,
            ) -> Result<(), ActionError> {
                self.seen.borrow_mut().push(ActionBus::current_source(cx));
                if let Some(inner) = self.inner {
                    let action = Action {
                        name: names::ACTIVATE.into(),
                        payload: Value::Null,
                    };
                    ActionBus::dispatch(inner, &action, Source::Script, cx)?;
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
            let inner_id = ActionBus::register_in(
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
            let outer_id = ActionBus::register_in(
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
            assert!(ActionBus::dispatch_in(outer_id, &action, Source::Mcp, window, cx).is_ok());
            assert_eq!(ActionBus::current_source(cx), None);
            assert!(
                ActionBus::dispatch_batch_in(outer_id, &[action], Source::Ribbon, window, cx)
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
                _: &mut ActionContext<'_, Self>,
            ) -> Result<(), ActionError> {
                self.1 = Some(index);
                Ok(())
            }
        }
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, cx| {
            let entity = cx.new(|_| Items(vec!["a", "b"], None));
            let id =
                ActionBus::register_in("items", &entity, "items", Capabilities::SELECT, window, cx);
            let pick = |name: &'static str| Action {
                name: names::SELECT.into(),
                payload: Value::Str(name.into()),
            };
            assert_eq!(
                ActionBus::dispatch_in(id, &pick("b"), Source::Mcp, window, cx),
                Ok(Outcome::EMPTY)
            );
            assert_eq!(entity.read(cx).1, Some(1));
            assert_eq!(
                ActionBus::dispatch_in(id, &pick("z"), Source::Mcp, window, cx),
                Err(ActionError::Invalid("no such item"))
            );
            assert_eq!(entity.read(cx).1, Some(1));
        });
    }
}
