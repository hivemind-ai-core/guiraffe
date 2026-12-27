//! Commands pass through the action bus's interceptors and are recorded, and a command that
//! panics leaves no trace. No window is open unless a test says so.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_commands::{
    Command, CommandContext, CommandId, Commands, Error, Handler, Param, Payload,
};
use guiraffe_core::protocol::{
    Action, ActionBus, ActionCall, ActionError, ControlId, Interceptor, Outcome, Recorder, Source,
    replay, replay_in,
};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{App, Empty, PanicPolicy, TestAppContext};
use guiraffe_state::{Store, UndoEvent, store};
use std::{cell::RefCell, rc::Rc};

store! {
    Song {
        bars: u32 = 4,
        runs: u32 = 0,
    }
    events {
        #[bus]
        InsertBars(count: u32) => |s| s.bars += count,
        Ran => |s| s.runs += 1,
    }
}

/// `song.insert` runs a handler that counts itself off the bus and inserts bars twice through
/// it; `song.panic` does too, and panics; `song.fail` fails after them; `song.undo` is a
/// declared control action.
fn setup(cx: &mut App) -> (Store<Song>, Commands) {
    cx.set_panic_policy(PanicPolicy::Contain);
    let store = Song::store(cx);
    store.enable_undo(10, cx);
    store.expose("song", Song::bus(), cx);
    let commands = Commands::new(cx);
    for (id, end) in [
        ("song.insert", ""),
        ("song.panic", "panic"),
        ("song.fail", "fail"),
    ] {
        let store = store.clone();
        let handler = move |payload: &Payload, cx: &mut CommandContext<'_>| {
            let bars = payload.integer("bars")?;
            store.dispatch_now(Ran, cx);
            let song = ControlId::lookup("song", cx).unwrap();
            for _ in 0..2 {
                ActionBus::dispatch(song, &insert(bars), Source::Host, cx).unwrap();
            }
            match end {
                "panic" => panic!("command exploded"),
                "fail" => Err(Error::failed("no more room")),
                _ => Ok(Value::from(bars)),
            }
        };
        let command = Command::new(self::id(id), id, handler);
        let command = command.param(Param::integer("bars", "Bars", 1..=8));
        commands.register(command, cx).unwrap();
    }
    let undo = Handler::apply("song", action("undo", Value::Null));
    let undo = Command::new(id("song.undo"), "Undo", undo);
    commands.register_handler(undo, cx).unwrap();
    (store, commands)
}

fn id(id: &str) -> CommandId {
    CommandId::parse(id).unwrap()
}

fn action(name: &'static str, payload: Value) -> Action {
    Action {
        name: name.into(),
        payload,
    }
}

fn insert(count: i64) -> Action {
    action(
        "insert_bars",
        Value::record([("count", Value::from(count))]),
    )
}

fn run(commands: &Commands, name: &str, source: Source, cx: &mut App) -> Result<Outcome, Error> {
    let id = id(name);
    commands
        .invoke(&id)
        .arg("bars", 2i64)
        .source(source)
        .run(cx)
}

/// Writes down every call, and refuses commands and actions by name.
#[derive(Default)]
struct Watch {
    seen: RefCell<Vec<String>>,
    refuse: &'static str,
}
impl Interceptor for Watch {
    fn before(&self, call: &ActionCall<'_>, cx: &App) -> Result<(), ActionError> {
        let what = match (call.control(), call.command()) {
            (Some(_), Some(command)) => format!("{command} as"),
            (Some(_), None) => "action".into(),
            (None, _) => "command".into(),
        };
        let action = call.action();
        self.seen.borrow_mut().push(format!(
            "{what} {} {} {} {:?}",
            call.path(cx).unwrap(),
            action.name,
            action.payload.to_json(),
            call.source(),
        ));
        if call.command() == Some(self.refuse) {
            return Err(ActionError::ReadOnly);
        }
        Ok(())
    }
    fn after(&self, call: &ActionCall<'_>, result: &Result<Outcome, ActionError>, _: &App) {
        if let Err(error) = result {
            let seen = format!("{} failed: {error}", call.action().name);
            self.seen.borrow_mut().push(seen);
        }
    }
}

#[guiraffe_gpui::test]
fn interceptors_see_a_command_once_and_what_it_dispatches(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (store, commands) = setup(cx);
        let watch = Rc::new(Watch::default());
        ActionBus::add_interceptor(watch.clone(), cx);
        let result = run(&commands, "song.insert", Source::Script, cx);
        assert_eq!(result, Ok(Outcome(Value::from(2i64))));
        assert_eq!(
            watch.seen.take(),
            [
                r#"command song.insert song.insert {"bars":2} Script"#,
                r#"action song insert_bars {"count":2} Host"#,
                r#"action song insert_bars {"count":2} Host"#,
            ]
        );
        // Declared as a control action: one call, with both names.
        commands
            .execute(&id("song.undo"), Source::Shortcut, cx)
            .unwrap();
        assert_eq!(watch.seen.take(), ["song.undo as song undo null Shortcut"]);
        // Addressed as a control action: that action and nothing else.
        let _ = commands.execute(&id("control.song.undo"), Source::Mcp, cx);
        assert_eq!(watch.seen.take(), ["action song undo null Mcp"]);
        assert_eq!(store.state(cx).bars, 4);

        let failed = run(&commands, "song.fail", Source::Script, cx);
        assert_eq!(failed, Err(Error::Failed("no more room".into())));
        assert_eq!(watch.seen.borrow()[3], "song.fail failed: no more room");
    });
}

#[guiraffe_gpui::test]
fn a_refused_command_does_not_run(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (store, commands) = setup(cx);
        for refuse in ["song.insert", "song.undo"] {
            let watch = Watch {
                refuse,
                ..Watch::default()
            };
            ActionBus::add_interceptor(Rc::new(watch), cx);
        }
        store.dispatch_now(InsertBars(1), cx);
        let refused = run(&commands, "song.insert", Source::Mcp, cx);
        assert_eq!(refused, Err(Error::Refused(ActionError::ReadOnly)));
        let refused = commands.execute(&id("song.undo"), Source::Mcp, cx);
        let error = ActionError::ReadOnly;
        let path = "song".into();
        assert_eq!(refused, Err(Error::Action { path, error }));
        assert_eq!((store.state(cx).bars, store.state(cx).runs), (5, 0));
    });
}

#[guiraffe_gpui::test]
fn a_windows_interceptor_sees_the_commands_run_in_it(cx: &mut TestAppContext) {
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    vcx.update(|window, cx| {
        let (store, commands) = setup(cx);
        let ran = store.clone();
        let command = Command::new(
            id("song.count"),
            "Count",
            move |_: &Payload, cx: &mut CommandContext<'_>| ran.dispatch_now(Ran, cx),
        );
        commands.register(command, cx).unwrap();
        let watch = Rc::new(Watch {
            refuse: "song.count",
            ..Watch::default()
        });
        ActionBus::add_interceptor_in(watch.clone(), window, cx);
        let refused = commands.execute_in(&id("song.count"), Source::Pointer, window, cx);
        assert_eq!(refused, Err(Error::Refused(ActionError::ReadOnly)));
        // Also when the window is busy, so the command runs without it.
        let count = id("song.count");
        let run = commands.invoke(&count).window(window.window_handle());
        assert_eq!(run.run(cx), Err(Error::Refused(ActionError::ReadOnly)));
        assert_eq!(watch.seen.borrow().len(), 4);
        assert_eq!(store.state(cx).runs, 0);
    });
}

#[guiraffe_gpui::test]
fn a_panicking_command_is_taken_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (store, commands) = setup(cx);
        store.dispatch_now(InsertBars(1), cx);
        let recorder = Recorder::new();
        for _ in 0..2 {
            let result = run(&commands, "song.panic", Source::Host, cx);
            assert_eq!(result, Err(Error::HandlerPanicked("song.panic".into())));
            assert_eq!((store.state(cx).bars, store.state(cx).runs), (5, 0));
            // The second round has interceptors, which takes another path.
            ActionBus::add_interceptor(recorder.clone(), cx);
        }
        assert!(recorder.is_empty(), "nothing it did stands");
        store.dispatch_now(UndoEvent, cx);
        assert_eq!(store.state(cx).bars, 4);
        assert!(!store.can_undo(cx));

        // An interceptor that cannot decide is a veto.
        struct Explode;
        impl Interceptor for Explode {
            fn before(&self, _: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
                panic!("rule exploded")
            }
        }
        ActionBus::add_interceptor(Rc::new(Explode), cx);
        let result = run(&commands, "song.insert", Source::Host, cx);
        assert_eq!(result, Err(Error::HandlerPanicked("song.insert".into())));
        assert_eq!(store.state(cx).runs, 0);
    });
}

#[guiraffe_gpui::test]
fn a_recorded_command_replays_once(cx: &mut TestAppContext) {
    let log = cx.update(|cx| {
        let (store, commands) = setup(cx);
        let recorder = Recorder::new();
        ActionBus::add_interceptor(recorder.clone(), cx);
        run(&commands, "song.insert", Source::Spotlight, cx).unwrap();
        commands
            .execute(&id("song.undo"), Source::Shortcut, cx)
            .unwrap();
        // It failed, but the two actions it had applied stand.
        run(&commands, "song.fail", Source::Host, cx).unwrap_err();
        assert_eq!((store.state(cx).bars, store.state(cx).runs), (10, 2));
        recorder.take()
    });
    let kept: Vec<_> = log
        .iter()
        .map(|entry| {
            (
                entry.command,
                entry.path.as_ref(),
                entry.action.name.as_ref(),
            )
        })
        .collect();
    assert_eq!(
        kept,
        [
            (true, "song.insert", "song.insert"),
            (false, "song", "undo"),
            (false, "song", "insert_bars"),
            (false, "song", "insert_bars"),
        ]
    );

    let mut fresh = cx.new_app();
    fresh.update(|cx| {
        let (store, _commands) = setup(cx);
        let recorder = Recorder::new();
        ActionBus::add_interceptor(recorder.clone(), cx);
        replay(&log, cx).unwrap();
        assert_eq!((store.state(cx).bars, store.state(cx).runs), (10, 1));
        assert!(recorder.is_empty(), "replays are not recorded again");
    });
    let (_, vcx) = fresh.add_window_view(|_, _| Empty);
    vcx.update(|window, cx| {
        let (store, _commands) = setup(cx);
        replay_in(&log[..1], window, cx).unwrap();
        assert_eq!(store.state(cx).bars, 8, "the newest service runs it");
        let mut unknown = log[0].clone();
        unknown.action.name = "song.gone".into();
        assert_eq!(
            replay(&[log[1].clone(), unknown], cx),
            Err((1, ActionError::UnknownTarget))
        );
    });
}
