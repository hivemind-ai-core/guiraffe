//! Recording is an interceptor; replay is a source (design section 6).
use super::{
    Action, ActionBus, ActionCall, ActionError, Batch, ControlId, Group, Interceptor, Outcome,
    Source,
};
use guiraffe_gpui::{App, Window};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// One applied action, addressed by its control path so it replays in a fresh app.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub path: Rc<str>,
    pub action: Action,
    pub source: Source,
    /// Actions of one `dispatch_batch` share a group number and replay as one batch.
    pub group: Option<u32>,
}

/// Records every action the bus applied successfully, except replays.
/// Install with [`ActionBus::add_interceptor_in`]; read with [`Recorder::take`].
#[derive(Default)]
pub struct Recorder {
    log: RefCell<Vec<Recorded>>,
    group: Cell<Option<u32>>,
    next_group: Cell<u32>,
}

impl Recorder {
    pub fn new() -> Rc<Self> {
        Rc::default()
    }
    /// The recording so far, oldest first.
    pub fn log(&self) -> Vec<Recorded> {
        self.log.borrow().clone()
    }
    pub fn take(&self) -> Vec<Recorded> {
        self.log.take()
    }
    pub fn len(&self) -> usize {
        self.log.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.log.borrow().is_empty()
    }
}

impl Interceptor for Recorder {
    fn after(&self, call: &ActionCall<'_>, result: &Result<Outcome, ActionError>, cx: &App) {
        if call.source() == Source::Replay || result.is_err() {
            return;
        }
        let Some(path) = call.id().path(cx) else {
            return;
        };
        self.log.borrow_mut().push(Recorded {
            path: path.into(),
            action: call.action().clone(),
            source: call.source(),
            group: self.group.get(),
        });
    }
    fn begin_group(&self, group: &Group<'_>, _: &App) {
        if group.source() == Source::Replay {
            return;
        }
        let next = self.next_group.get();
        self.next_group.set(next.wrapping_add(1));
        self.group.set(Some(next));
    }
    fn end_group(&self, _: &Group<'_>, _: &Result<(), ActionError>, _: &App) {
        self.group.set(None);
    }
}

/// Dispatch a recording again with [`Source::Replay`]. Stops at the first rejection and
/// returns its position. Targets are resolved by path, wherever they are registered.
pub fn replay(log: &[Recorded], cx: &mut App) -> Result<(), (usize, ActionError)> {
    run(
        log,
        cx,
        |id, actions, cx| ActionBus::dispatch_batch(id, actions, Source::Replay, cx),
        |id, action, cx| ActionBus::dispatch(id, action, Source::Replay, cx),
    )
}

/// [`replay`] on the controls of `window` and those registered with the app.
pub fn replay_in(
    log: &[Recorded],
    window: &mut Window,
    cx: &mut App,
) -> Result<(), (usize, ActionError)> {
    let window = RefCell::new(window);
    run(
        log,
        cx,
        |id, actions, cx| {
            ActionBus::dispatch_batch_in(id, actions, Source::Replay, &mut window.borrow_mut(), cx)
        },
        |id, action, cx| {
            ActionBus::dispatch_in(id, action, Source::Replay, &mut window.borrow_mut(), cx)
        },
    )
}

fn run(
    log: &[Recorded],
    cx: &mut App,
    batch: impl Fn(ControlId, &[Action], &mut App) -> Batch,
    single: impl Fn(ControlId, &Action, &mut App) -> Result<Outcome, ActionError>,
) -> Result<(), (usize, ActionError)> {
    let mut at = 0;
    while at < log.len() {
        let first = &log[at];
        let id = ControlId::lookup(&first.path, cx).ok_or((at, ActionError::UnknownTarget))?;
        let len = match first.group {
            Some(group) => log[at..]
                .iter()
                .take_while(|r| r.group == Some(group) && r.path == first.path)
                .count(),
            None => 1,
        };
        if first.group.is_some() {
            let actions: Vec<Action> = log[at..at + len].iter().map(|r| r.action.clone()).collect();
            batch(id, &actions, cx)
                .into_result()
                .map_err(|e| (at + e.index, e.error))?;
        } else {
            single(id, &first.action, cx).map_err(|e| (at, e))?;
        }
        at += len;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use super::*;
    use crate::{
        protocol::{ActionContext, Capabilities, ControlSnapshot, Drive, Observe, names},
        widget_value::Value,
    };
    use guiraffe_gpui::{AppContext, Empty, TestAppContext};

    /// A counter with a free-form value, so order matters on replay.
    struct Counter(f64);
    impl Observe for Counter {
        type Snapshot = ControlSnapshot;
        fn snapshot(&self, _: &App) -> ControlSnapshot {
            ControlSnapshot {
                value: Some(Value::Num(self.0)),
                ..Default::default()
            }
        }
    }
    impl Drive for Counter {
        type Action = Option<f64>;
        type Output = ();
        fn decode(action: &Action) -> Result<Option<f64>, ActionError> {
            match (action.name.as_ref(), &action.payload) {
                (names::INCREMENT, _) => Ok(None),
                (names::SET_VALUE, Value::Num(n)) => Ok(Some(*n)),
                _ => Err(ActionError::Unsupported),
            }
        }
        fn apply(
            &mut self,
            action: Option<f64>,
            cx: &mut ActionContext<'_, Self>,
        ) -> Result<(), ActionError> {
            self.0 = action.unwrap_or(self.0 + 1.);
            cx.notify();
            Ok(())
        }
    }
    fn action(name: &str, payload: Value) -> Action {
        Action {
            name: name.to_owned().into(),
            payload,
        }
    }

    #[guiraffe_gpui::test]
    fn recorded_session_replays_to_identical_state(cx: &mut TestAppContext) {
        let paths = ["doc/a", "doc/b"];
        let (_, first) = cx.add_window_view(|_, _| Empty);
        let (recorder, original, _keep) = first.update(|window, cx| {
            let recorder = Recorder::new();
            ActionBus::add_interceptor_in(recorder.clone(), window, cx);
            let keep: Vec<_> = paths
                .iter()
                .map(|path| {
                    let entity = cx.new(|_| Counter(0.));
                    ActionBus::register_in(
                        path,
                        &entity,
                        "counter",
                        Capabilities::INCREMENT | Capabilities::SET_VALUE,
                        window,
                        cx,
                    );
                    entity
                })
                .collect();
            let [a, b] = paths.map(|p| ControlId::lookup(p, cx).unwrap());
            ActionBus::dispatch_in(
                a,
                &action(names::SET_VALUE, Value::Num(5.)),
                Source::Pointer,
                window,
                cx,
            )
            .unwrap();
            ActionBus::dispatch_in(
                b,
                &action(names::INCREMENT, Value::Null),
                Source::Shortcut,
                window,
                cx,
            )
            .unwrap();
            ActionBus::dispatch_batch_in(
                a,
                &[
                    action(names::INCREMENT, Value::Null),
                    action(names::INCREMENT, Value::Null),
                ],
                Source::Mcp,
                window,
                cx,
            )
            .into_result()
            .unwrap();
            // Rejected actions are not part of the session.
            assert!(
                ActionBus::dispatch_in(
                    b,
                    &action(names::OPEN, Value::Null),
                    Source::Script,
                    window,
                    cx
                )
                .is_err()
            );
            ActionBus::dispatch_in(
                b,
                &action(names::SET_VALUE, Value::Num(-2.)),
                Source::Spotlight,
                window,
                cx,
            )
            .unwrap();
            let state: Vec<_> = [a, b]
                .map(|id| ActionBus::query_in(id, window, cx).unwrap())
                .into();
            (recorder, state, keep)
        });
        let log = recorder.log();
        assert_eq!(log.len(), 5);
        assert_eq!(log[2].group, log[3].group);
        assert!(log[2].group.is_some());

        // A fresh window with fresh controls, as a new app session.
        let (_, second) = cx.add_window_view(|_, _| Empty);
        second.update(|window, cx| {
            let _keep: Vec<_> = paths
                .iter()
                .map(|path| {
                    let entity = cx.new(|_| Counter(0.));
                    ActionBus::register_in(
                        path,
                        &entity,
                        "counter",
                        Capabilities::INCREMENT | Capabilities::SET_VALUE,
                        window,
                        cx,
                    );
                    entity
                })
                .collect();
            let watch = Recorder::new();
            ActionBus::add_interceptor_in(watch.clone(), window, cx);
            replay_in(&log, window, cx).unwrap();
            let replayed: Vec<_> = paths
                .map(|p| {
                    ActionBus::query_in(ControlId::lookup(p, cx).unwrap(), window, cx).unwrap()
                })
                .into();
            assert_eq!(replayed, original);
            assert!(watch.is_empty(), "replays are not recorded again");
        });
    }
}
