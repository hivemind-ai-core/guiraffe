//! The crash hook is process-wide, so this file has one test.
use guiraffe_core::{
    crash::{self, CRASH_ACTIONS, CrashReport},
    protocol::*,
    widget_value::Value,
};
use guiraffe_gpui::{
    App, AppContext, Context, Empty, PanicPolicy, TestAppContext, VisualTestContext, Window,
};
use std::sync::{Arc, Mutex};

struct Control;
impl Observe for Control {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot::default()
    }
}
impl Drive for Control {
    type Action = f64;
    type Output = ();
    fn decode(action: &Action) -> Result<f64, ActionError> {
        match action.payload {
            Value::Num(n) => Ok(n),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(&mut self, n: f64, _: &mut Window, _: &mut Context<Self>) -> Result<(), ActionError> {
        assert!(n < 40., "control exploded at {n}");
        Ok(())
    }
}

#[guiraffe_gpui::test]
fn a_crash_report_has_the_message_location_and_last_actions(cx: &mut TestAppContext) {
    let reports: Arc<Mutex<Vec<CrashReport>>> = Arc::default();
    crash::install(|_| unreachable!("replaced by the next install"));
    let sink = reports.clone();
    crash::install(move |report| sink.lock().expect("reports").push(report.clone()));
    cx.update(|cx| cx.set_panic_policy(PanicPolicy::Contain));
    let (_, vcx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| Empty);
    vcx.update(|window, cx| {
        let control = cx.new(|_| Control);
        let id = ActionBus::register("main/gain", &control, "k", Capabilities::all(), window, cx);
        for n in 0..=40 {
            let action = Action {
                name: names::SET_VALUE.into(),
                payload: Value::Num(f64::from(n)),
            };
            let result = ActionBus::dispatch(id, &action, Source::Mcp, window, cx);
            assert_eq!(result.is_ok(), n < 40);
        }
    });
    let taken = std::mem::take(&mut *reports.lock().expect("reports"));
    let [report] = taken.as_slice() else {
        panic!("one report, not {taken:?}")
    };
    assert_eq!(report.message, "control exploded at 40");
    let location = report.location.as_deref().unwrap_or_default();
    assert!(location.contains("tests/crash.rs:"), "{location}");
    assert_eq!(report.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(report.actions.len(), CRASH_ACTIONS);
    let payloads: Vec<_> = report
        .actions
        .iter()
        .map(|a| a["payload"].as_f64())
        .collect();
    let expected: Vec<_> = (9..=40).map(|n| Some(f64::from(n))).collect();
    assert_eq!(payloads, expected);
    let json = report.to_json();
    assert_eq!(json["message"], "control exploded at 40");
    assert_eq!(json["actions"][31]["path"], "main/gain");
    assert_eq!(json["actions"][31]["name"], "set_value");
    assert_eq!(json["actions"][31]["source"], "Mcp");

    // Another thread reports too, without this thread's actions.
    let _ = std::thread::spawn(|| panic!("elsewhere")).join();
    let taken = reports.lock().expect("reports");
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].message, "elsewhere");
    assert!(taken[0].actions.is_empty());
}
