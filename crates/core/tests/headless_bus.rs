//! The action bus without a window: app-level targets, controls of open windows driven from
//! outside them, and what happens when a window is already being updated.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_core::protocol::*;
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{App, AppContext, Empty, Entity, FocusHandle, PanicPolicy, TestAppContext};
use std::{cell::RefCell, rc::Rc};

/// Counts, and focuses itself when asked: one action that needs a window, others that do not.
struct Counter {
    value: f64,
    had_window: Vec<bool>,
    focus: FocusHandle,
}
enum Step {
    Set(f64),
    Focus,
}
impl Observe for Counter {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::Num(self.value)),
            ..Default::default()
        }
    }
}
impl Drive for Counter {
    type Action = Step;
    type Output = Value;
    fn decode(action: &Action) -> Result<Step, ActionError> {
        match (action.name.as_ref(), &action.payload) {
            (names::SET_VALUE, Value::Num(v)) => Ok(Step::Set(*v)),
            (names::SET_VALUE, _) => Err(ActionError::Invalid("value")),
            (names::FOCUS, _) => Ok(Step::Focus),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(
        &mut self,
        action: Step,
        cx: &mut ActionContext<'_, Self>,
    ) -> Result<Value, ActionError> {
        match action {
            Step::Set(value) => {
                self.value = value;
                self.had_window.push(cx.window().is_some());
                cx.notify();
                Ok(Value::Num(value))
            }
            Step::Focus => {
                let focus = self.focus.clone();
                let (window, cx) = cx.require_window()?;
                window.focus(&focus, cx);
                Ok(Value::Null)
            }
        }
    }
}

fn counter(cx: &mut App) -> Entity<Counter> {
    cx.new(|cx| Counter {
        value: 0.0,
        had_window: Vec::new(),
        focus: cx.focus_handle(),
    })
}
const CAPS: Capabilities = Capabilities::SET_VALUE;
fn set(value: f64) -> Action {
    Action {
        name: names::SET_VALUE.into(),
        payload: Value::Num(value),
    }
}
fn focus() -> Action {
    Action {
        name: names::FOCUS.into(),
        payload: Value::Null,
    }
}

#[guiraffe_gpui::test]
fn an_app_level_target_needs_no_window_at_all(cx: &mut TestAppContext) {
    let entity = cx.update(counter);
    cx.update(|cx| {
        let id = ActionBus::register("engine", &entity, "engine", CAPS, cx);
        assert_eq!(
            ActionBus::dispatch(id, &set(3.0), Source::Script, cx),
            Ok(Outcome(Value::Num(3.0)))
        );
        assert_eq!(
            ActionBus::query(id, cx).unwrap().value,
            Some(Value::Num(3.0))
        );
        assert_eq!(
            ActionBus::dispatch(id, &focus(), Source::Script, cx),
            Err(ActionError::NeedsWindow)
        );
        let info = ActionBus::describe(id, cx).unwrap();
        assert_eq!((info.kind, info.window), ("engine", None));
        assert_eq!(ActionBus::controls(cx).count(), 1);
        drop(entity);
        assert_eq!(ActionBus::query(id, cx), Err(ActionError::UnknownTarget));
    });
}

#[guiraffe_gpui::test]
fn a_control_in_an_open_window_is_driven_from_outside_it(cx: &mut TestAppContext) {
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    let (entity, id) = vcx.update(|window, cx| {
        let entity = counter(cx);
        let id = ActionBus::register_in("gain", &entity, "counter", CAPS, window, cx);
        (entity, id)
    });
    vcx.cx.update(|cx| {
        ActionBus::dispatch(id, &set(1.0), Source::Mcp, cx).unwrap();
        ActionBus::dispatch(id, &focus(), Source::Mcp, cx).unwrap();
        assert_eq!(entity.read(cx).had_window, [true], "entered its window");
        let batch = ActionBus::dispatch_batch(id, &[set(2.0), set(4.0)], Source::Mcp, cx);
        assert_eq!(batch.into_result().unwrap().len(), 2);
        assert_eq!(
            ActionBus::query(id, cx).unwrap().value,
            Some(Value::Num(4.0))
        );
    });
    vcx.update(|window, cx| assert!(entity.read(cx).focus.is_focused(window)));
}

#[guiraffe_gpui::test]
fn inside_an_update_of_its_window_a_control_runs_without_it(cx: &mut TestAppContext) {
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    vcx.update(|window, cx| {
        let entity = counter(cx);
        let id = ActionBus::register_in("gain", &entity, "counter", CAPS, window, cx);
        ActionBus::dispatch(id, &set(1.0), Source::Host, cx).unwrap();
        assert_eq!(entity.read(cx).had_window, [false]);
        assert_eq!(
            ActionBus::dispatch(id, &focus(), Source::Host, cx),
            Err(ActionError::NeedsWindow),
            "the window is held further up the stack"
        );
        ActionBus::dispatch_in(id, &focus(), Source::Host, window, cx).unwrap();
        assert!(entity.read(cx).focus.is_focused(window));
    });
}

#[guiraffe_gpui::test]
fn a_path_in_two_windows_must_name_one(cx: &mut TestAppContext) {
    let mut open = || {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        vcx.update(|window, cx| {
            let entity = counter(cx);
            let id = ActionBus::register_in("gain", &entity, "counter", CAPS, window, cx);
            (entity, id, window.window_handle())
        })
    };
    let (first, id, _) = open();
    let (second, same, window) = open();
    assert_eq!(id, same);
    cx.update(|cx| {
        assert_eq!(ActionBus::query(id, cx), Err(ActionError::Ambiguous));
        assert_eq!(
            ActionBus::dispatch(id, &set(1.0), Source::Script, cx),
            Err(ActionError::Ambiguous)
        );
        ActionBus::dispatch(id.at(window), &set(1.0), Source::Script, cx).unwrap();
        assert_eq!((first.read(cx).value, second.read(cx).value), (0.0, 1.0));
        drop(first);
    });
    cx.update(|cx| assert!(ActionBus::query(id, cx).is_ok(), "one holder is left"));
}

#[guiraffe_gpui::test]
fn app_interceptors_see_every_window_and_window_ones_only_theirs(cx: &mut TestAppContext) {
    #[derive(Default)]
    struct Log(RefCell<Vec<(Source, bool)>>);
    impl Interceptor for Log {
        fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
            self.0
                .borrow_mut()
                .push((call.source(), call.window().is_some()));
            Ok(())
        }
    }
    let (app_log, window_log) = (Rc::new(Log::default()), Rc::new(Log::default()));
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    let keep = vcx.update(|window, cx| {
        let shown = counter(cx);
        let id = ActionBus::register_in("shown", &shown, "counter", CAPS, window, cx);
        ActionBus::add_interceptor(app_log.clone(), cx);
        ActionBus::add_interceptor_in(window_log.clone(), window, cx);
        (shown, id)
    });
    vcx.cx.update(|cx| {
        let engine = counter(cx);
        let engine_id = ActionBus::register("engine", &engine, "engine", CAPS, cx);
        ActionBus::dispatch(engine_id, &set(1.0), Source::Script, cx).unwrap();
        ActionBus::dispatch(keep.1, &set(1.0), Source::Mcp, cx).unwrap();
    });
    assert_eq!(
        *app_log.0.borrow(),
        [(Source::Script, false), (Source::Mcp, true)]
    );
    assert_eq!(*window_log.0.borrow(), [(Source::Mcp, true)]);
}

#[guiraffe_gpui::test]
fn a_recording_replays_with_no_window(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let entity = counter(cx);
        let id = ActionBus::register("engine", &entity, "engine", CAPS, cx);
        let recorder = Rc::new(Recorder::default());
        ActionBus::add_interceptor(recorder.clone(), cx);
        ActionBus::dispatch(id, &set(5.0), Source::Pointer, cx).unwrap();
        let log = recorder.take();
        entity.update(cx, |counter, _| counter.value = 0.0);
        replay(&log, cx).unwrap();
        assert_eq!(entity.read(cx).value, 5.0);
    });
}

#[guiraffe_gpui::test]
fn a_panic_without_a_window_is_an_answer(cx: &mut TestAppContext) {
    struct Fragile;
    impl Observe for Fragile {
        type Snapshot = ControlSnapshot;
        fn snapshot(&self, _: &App) -> ControlSnapshot {
            panic!("snapshot exploded")
        }
    }
    impl Drive for Fragile {
        type Action = ();
        type Output = ();
        fn decode(_: &Action) -> Result<(), ActionError> {
            Ok(())
        }
        fn apply(&mut self, (): (), cx: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
            panic!("exploded with a window: {}", cx.window().is_some())
        }
    }
    let panics = Rc::new(RefCell::new(Vec::new()));
    let seen = panics.clone();
    cx.update(|cx| {
        cx.set_panic_policy(PanicPolicy::Contain);
        cx.on_contained_panic(move |panic, _| {
            seen.borrow_mut().push(panic.message.to_string());
        })
        .detach();
    });
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    let kept = vcx.update(|window, cx| {
        let entities = [(); 2].map(|()| cx.new(|_| Fragile));
        ActionBus::register("engine", &entities[0], "engine", CAPS, cx);
        ActionBus::register_in("gain", &entities[1], "counter", CAPS, window, cx);
        entities
    });
    vcx.cx.update(|cx| {
        // The second time shows that the control and its window were put back.
        for path in ["engine", "gain", "engine", "gain"] {
            let id = ControlId::lookup(path, cx).unwrap();
            let failed = |name: &'static str| ActionError::HandlerPanicked {
                control: Some(id),
                action: name.into(),
            };
            assert_eq!(
                ActionBus::dispatch(id, &set(1.0), Source::Mcp, cx),
                Err(failed(names::SET_VALUE))
            );
            assert_eq!(ActionBus::query(id, cx), Err(failed("query")));
        }
    });
    let (app, window) = (
        "exploded with a window: false",
        "exploded with a window: true",
    );
    assert_eq!(*panics.borrow(), [app, window, app, window]);
    drop(kept);
}
