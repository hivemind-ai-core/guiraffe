//! Checks that nothing depends on unwinding to be correct: an app built with
//! `panic = "abort"` runs the action bus and stores as any other, and its first panic writes
//! a crash report and ends the process.
//!
//! Cargo ignores `panic` for test targets, so this is a program:
//! `cargo run --profile abort -p guiraffe-abort-tests`.

use guiraffe_core::{crash, protocol::*, widget_value::Value};
use guiraffe_gpui::{App, AppContext, Context, Empty, TestAppContext, Window};
use guiraffe_state::{Store, UndoEvent, store};
use std::{path::PathBuf, process::Command, rc::Rc};

store! {
    pub Doc { n: u32 = 0 }
    events { SetN(n: u32) => |s| s.n = n }
}

/// `set_value(n)` writes `n`; `open` nests a dispatch; `close` panics.
struct Control {
    store: Store<Doc>,
    inner: Option<ControlId>,
}
impl Observe for Control {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        ControlSnapshot {
            value: Some(Value::Num(f64::from(self.store.state(cx).n))),
            ..ControlSnapshot::default()
        }
    }
}
impl Drive for Control {
    type Action = Action;
    type Output = ();
    fn decode(action: &Action) -> Result<Action, ActionError> {
        Ok(action.clone())
    }
    fn apply(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        match (action.name.as_ref(), &action.payload, self.inner) {
            (names::SET_VALUE, Value::Num(n), _) => {
                self.store.dispatch_now(SetN(*n as u32), cx);
                Ok(())
            }
            (names::OPEN, _, Some(inner)) => {
                ActionBus::dispatch(inner, &set(77), Source::Script, window, cx).map(drop)
            }
            (names::CLOSE, ..) => {
                self.store.dispatch_now(SetN(99), cx);
                panic!("control exploded")
            }
            _ => Err(ActionError::Unsupported),
        }
    }
}

struct Veto;
impl Interceptor for Veto {
    fn before(
        &self,
        _: ControlId,
        action: &Action,
        _: Source,
        _: &Window,
        _: &App,
    ) -> Result<(), ActionError> {
        if action.payload == Value::Num(13.) {
            return Err(ActionError::ReadOnly);
        }
        Ok(())
    }
    fn after(
        &self,
        _: ControlId,
        _: &Action,
        _: Source,
        _: &Result<Outcome, ActionError>,
        _: &Window,
        _: &App,
    ) {
    }
}

fn set(n: u32) -> Action {
    Action {
        name: names::SET_VALUE.into(),
        payload: Value::Num(f64::from(n)),
    }
}

fn named(name: &'static str) -> Action {
    Action {
        name: name.into(),
        payload: Value::Null,
    }
}

fn with_bus(f: impl FnOnce(&Store<Doc>, ControlId, ControlId, &mut Window, &mut App)) {
    let mut cx = TestAppContext::single();
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    vcx.update(|window, cx| {
        let store = Store::new(Doc::default(), cx);
        store.enable_undo(50, cx);
        let control = |inner, cx: &mut App| {
            cx.new(|_| Control {
                store: store.clone(),
                inner,
            })
        };
        let all = Capabilities::all();
        let inner_entity = control(None, cx);
        let inner = ActionBus::register("inner", &inner_entity, "control", all, window, cx);
        let outer_entity = control(Some(inner), cx);
        let outer = ActionBus::register("outer", &outer_entity, "control", all, window, cx);
        f(&store, inner, outer, window, cx);
    });
}

fn bus_works() {
    with_bus(|store, inner, outer, window, cx| {
        let n = |cx: &App| store.state(cx).n;
        assert!(ActionBus::dispatch(inner, &set(1), Source::Test, window, cx).is_ok());
        assert_eq!(n(cx), 1);
        let batch = ActionBus::dispatch_batch(inner, &[set(2), set(3)], Source::Test, window, cx);
        assert!(batch.into_result().is_ok());
        assert_eq!(n(cx), 3);
        store.dispatch_now(UndoEvent, cx);
        assert_eq!(n(cx), 1, "the batch is one step");
        assert!(ActionBus::dispatch(outer, &named(names::OPEN), Source::Test, window, cx).is_ok());
        assert_eq!(n(cx), 77);
        ActionBus::add_interceptor(Rc::new(Veto), window, cx);
        assert_eq!(
            ActionBus::dispatch(inner, &set(13), Source::Test, window, cx),
            Err(ActionError::ReadOnly)
        );
        assert!(ActionBus::dispatch(inner, &set(5), Source::Test, window, cx).is_ok());
        assert_eq!(
            ActionBus::query(inner, window, cx).map(|s| s.value),
            Ok(Some(Value::Num(5.)))
        );
    });
}

/// The child: a panicking action must end the process, having reported first.
fn explode(report: PathBuf) {
    crash::install(move |crash| {
        let _ = std::fs::write(&report, crash.to_json().to_string());
    });
    with_bus(|_, inner, _, window, cx| {
        let _ = ActionBus::dispatch(inner, &named(names::CLOSE), Source::Test, window, cx);
    });
}

fn panic_reports_then_aborts() -> Result<(), Box<dyn std::error::Error>> {
    let program = std::env::current_exe()?;
    // Next to the program, so it stays in the target directory.
    let report = program.with_extension("crash.json");
    let _ = std::fs::remove_file(&report);
    let child = Command::new(&program).arg(&report).output()?;
    assert!(!child.status.success(), "the child survived a panic");
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert!(
            child.status.signal().is_some(),
            "not an abort: {}",
            child.status
        );
    }
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&report)?)?;
    assert_eq!(json["message"], "control exploded");
    assert_eq!(json["actions"][0]["name"], names::CLOSE);
    std::fs::remove_file(&report)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(report) = std::env::args_os().nth(1) {
        explode(report.into());
        return Ok(());
    }
    if cfg!(not(panic = "abort")) {
        return Err("run with --profile abort, or this checks nothing".into());
    }
    bus_works();
    panic_reports_then_aborts()?;
    println!("abort build: ok");
    Ok(())
}
