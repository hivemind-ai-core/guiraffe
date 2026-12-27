//! An MCP client over an app: a store, a control in an open window, and commands, with no
//! window needed and over a live socket.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_commands::{
    Command, CommandContext, CommandId, CommandTools, Commands, Param, Payload,
};
use guiraffe_core::protocol::{
    Action, ActionBus, ActionCall, ActionContext, ActionError, Capabilities, ControlSnapshot,
    Drive, Interceptor, Observe, Source, names,
};
use guiraffe_core::widget_value::Value as BusValue;
use guiraffe_gpui::{App, AppContext, Empty, PanicPolicy, TestAppContext};
use guiraffe_mcp::{AppTools, Tool, Toolset, respond};
use guiraffe_state::{Store, store};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

store! {
    Song {
        title: String = "Untitled".into() #[bus],
        bars: u32 = 4 #[bus(read)],
    }
    events {
        #[bus]
        InsertBars(count: u32) => |s| s.bars += count,
        #[bus]
        Explode => |s| {
            s.bars = 99;
            panic!("event exploded")
        },
    }
}

/// Call a tool and read the JSON document it answers, or the text of its error.
fn call(tools: &AppTools, name: &str, arguments: Value, cx: &mut App) -> Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments },
    });
    let answer = respond(&request.to_string(), &mut tools.host(cx)).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    if let Some(error) = answer.get("error") {
        return Err(error["message"].as_str().unwrap().into());
    }
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    if answer["result"]["isError"] == true {
        Err(text.into())
    } else {
        Ok(serde_json::from_str(text).unwrap())
    }
}

fn song(cx: &mut App) -> Store<Song> {
    let store = Song::store(cx);
    store.enable_undo(10, cx);
    store.expose("song", Song::bus(), cx);
    store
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
impl Drive for Toggle {
    type Action = ();
    type Output = BusValue;
    fn decode(action: &Action) -> Result<(), ActionError> {
        (action.name == names::TOGGLE)
            .then_some(())
            .ok_or(ActionError::Unsupported)
    }
    fn apply(&mut self, _: (), cx: &mut ActionContext<'_, Self>) -> Result<BusValue, ActionError> {
        self.0 = !self.0;
        cx.notify();
        Ok(self.0.into())
    }
}

#[guiraffe_gpui::test]
fn a_client_finds_reads_and_drives_a_store_headless(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = song(cx);
        let tools = AppTools::new();
        assert_eq!(
            call(&tools, "list_targets", json!({"prefix": "so"}), cx).unwrap(),
            json!([{
                "path": "song", "kind": "store", "actions": [
                    {"name": "insert_bars", "payload": ["count"]},
                    {"name": "explode", "payload": []},
                    {"name": "set", "payload": ["title"]},
                    {"name": "undo", "payload": []},
                    {"name": "redo", "payload": []},
                ],
            }])
        );
        let action = json!({"name": "insert_bars", "payload": {"count": 4}});
        let apply = json!({"path": "song", "action": action});
        assert_eq!(
            call(&tools, "apply", apply, cx).unwrap(),
            json!({"outcome": null})
        );
        assert_eq!(
            call(&tools, "query", json!({"path": "song"}), cx).unwrap(),
            json!({"value": {"title": "Untitled", "bars": 8}})
        );
        let batch = json!({"path": "song", "actions": [action, action]});
        call(&tools, "apply_batch", batch, cx).unwrap();
        assert_eq!(store.state(cx).bars, 16);
        let undo = json!({"path": "song", "action": {"name": "undo"}});
        call(&tools, "apply", undo, cx).unwrap();
        assert_eq!(store.state(cx).bars, 8, "the batch was one step");

        let partly = json!({"path": "song", "actions": [action, {"name": "nope"}]});
        let error = call(&tools, "apply_batch", partly, cx).unwrap_err();
        assert!(error.starts_with("action 1 was refused"), "{error}");
        for (path, name) in [("nowhere", "undo"), ("song", "nope")] {
            let wrong = json!({"path": path, "action": {"name": name}});
            assert!(call(&tools, "apply", wrong, cx).is_err());
        }
        let wrong = json!({"path": "song", "window": 99});
        assert!(call(&tools, "query", wrong, cx).is_err());
    });
}

#[guiraffe_gpui::test]
fn a_client_drives_a_control_of_an_open_window(cx: &mut TestAppContext) {
    let (_, vcx) = cx.add_window_view(|_, _| Empty);
    let toggle = vcx.update(|window, cx| {
        let toggle = cx.new(|_| Toggle(false));
        ActionBus::register_in("mute", &toggle, "toggle", Capabilities::TOGGLE, window, cx);
        toggle
    });
    vcx.cx.update(|cx| {
        let tools = AppTools::new();
        let listed = call(&tools, "list_targets", json!({}), cx).unwrap();
        assert_eq!(listed[0]["actions"], json!([{"name": "toggle"}]));
        let window = listed[0]["window"].clone();
        let toggle_it = json!({"path": "mute", "window": window, "action": {"name": "toggle"}});
        assert_eq!(
            call(&tools, "apply", toggle_it, cx).unwrap(),
            json!({"outcome": true})
        );
        assert!(toggle.read(cx).0);
    });
}

#[guiraffe_gpui::test]
fn a_client_lists_and_runs_commands(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let commands = Commands::new(cx);
        let ran = Rc::new(RefCell::new(Vec::new()));
        let log = ran.clone();
        let command = Command::new(
            CommandId::parse("song.transpose").unwrap(),
            "Transpose",
            move |payload: &Payload, _: &mut CommandContext<'_>| {
                log.borrow_mut().push(payload.source());
                payload.integer("by").map(BusValue::from)
            },
        )
        .param(Param::integer("by", "Semitones", -12..=12));
        commands.register(command, cx).unwrap();

        let tools = AppTools::new().with(CommandTools::new(&commands));
        let listed = call(&tools, "list_commands", json!({}), cx).unwrap();
        assert_eq!(listed[0]["id"], "song.transpose");
        assert_eq!(listed[0]["arguments"]["required"], json!(["by"]));
        assert_eq!(listed[0]["arguments"]["properties"]["by"]["maximum"], 12);
        let run = json!({"id": "song.transpose", "arguments": {"by": 3}});
        assert_eq!(
            call(&tools, "run_command", run, cx).unwrap(),
            json!({"result": 3})
        );
        let wrong = json!({"id": "song.transpose", "arguments": {"by": 30}});
        assert!(call(&tools, "run_command", wrong, cx).is_err());
        assert_eq!(*ran.borrow(), [Source::Mcp]);

        let looking = tools.read_only();
        assert!(call(&looking, "list_commands", json!({}), cx).is_ok());
        let run = json!({"id": "song.transpose", "arguments": {"by": 3}});
        let error = call(&looking, "run_command", run, cx).unwrap_err();
        assert!(error.contains("no tool"), "{error}");
        assert_eq!(ran.borrow().len(), 1);
    });
}

#[guiraffe_gpui::test]
fn the_app_decides_what_a_client_may_do(cx: &mut TestAppContext) {
    struct NoMcp;
    impl Interceptor for NoMcp {
        fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
            match call.source() {
                Source::Mcp => Err(ActionError::ReadOnly),
                _ => Ok(()),
            }
        }
    }
    cx.update(|cx| {
        let store = song(cx);
        let apply = json!({
            "path": "song", "action": {"name": "insert_bars", "payload": {"count": 1}},
        });
        let looking = AppTools::new().read_only();
        assert!(call(&looking, "query", json!({"path": "song"}), cx).is_ok());
        let error = call(&looking, "apply", apply.clone(), cx).unwrap_err();
        assert!(error.contains("no tool"), "{error}");

        ActionBus::add_interceptor(Rc::new(NoMcp), cx);
        assert!(call(&AppTools::new(), "apply", apply.clone(), cx).is_err());
        assert_eq!(store.state(cx).bars, 4);
        let script = AppTools::new().source(Source::Script);
        call(&script, "apply", apply, cx).unwrap();
        assert_eq!(store.state(cx).bars, 5);
    });
}

#[cfg(unix)]
#[guiraffe_gpui::test]
async fn a_running_app_answers_over_its_socket(cx: &mut TestAppContext) {
    use std::io::{BufRead, BufReader, Write};
    cx.executor().allow_parking();
    cx.update(|cx| cx.set_panic_policy(PanicPolicy::Contain));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.sock");
    let (store, server) = cx.update(|cx| {
        let store = song(cx);
        let server = guiraffe_mcp::AppServer::socket(&path, AppTools::new(), cx).unwrap();
        (store, server)
    });
    let client_path = path.clone();
    let (sender, answers) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let mut client = std::os::unix::net::UnixStream::connect(client_path).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        // The notification gets no answer; the requests do, in order.
        let lines = [
            json!({"method": "notifications/initialized"}),
            json!({"id": 1, "method": "tools/call", "params": {"name": "apply", "arguments": {
                "path": "song", "action": {"name": "explode"},
            }}}),
            json!({"id": 2, "method": "tools/call", "params": {"name": "apply", "arguments": {
                "path": "song", "action": {"name": "insert_bars", "payload": {"count": 2}},
            }}}),
        ];
        for line in &lines {
            writeln!(client, "{line}").unwrap();
        }
        let answers = [0, 1].map(|_| {
            let mut answer = String::new();
            reader.read_line(&mut answer).unwrap();
            serde_json::from_str::<Value>(&answer).unwrap()["id"].clone()
        });
        let _ = sender.send(answers);
    });
    assert_eq!(answers.await.unwrap(), [json!(1), json!(2)]);
    cx.update(|cx| assert_eq!(store.state(cx).bars, 6));
    drop(server);
    assert!(!path.exists(), "dropping the server closes the socket");
}

#[guiraffe_gpui::test]
fn a_rule_against_clients_covers_commands(cx: &mut TestAppContext) {
    struct NoDeletes;
    impl Interceptor for NoDeletes {
        fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
            let deletes = call.action().name.ends_with("delete");
            match call.source() {
                Source::Mcp if deletes => Err(ActionError::ReadOnly),
                _ => Ok(()),
            }
        }
    }
    cx.update(|cx| {
        let store = song(cx);
        let commands = Commands::new(cx);
        let ran = store.clone();
        let delete = Command::new(
            CommandId::parse("song.delete").unwrap(),
            "Delete",
            move |_: &Payload, cx: &mut CommandContext<'_>| ran.dispatch_now(InsertBars(1), cx),
        );
        commands.register(delete, cx).unwrap();
        ActionBus::add_interceptor(Rc::new(NoDeletes), cx);
        let run = json!({"id": "song.delete"});
        let tools = AppTools::new().with(CommandTools::new(&commands));
        assert_eq!(
            call(&tools, "run_command", run.clone(), cx).unwrap_err(),
            "the command was refused: the target is read-only"
        );
        assert_eq!(store.state(cx).bars, 4);
        call(&tools.source(Source::Script), "run_command", run, cx).unwrap();
        assert_eq!(store.state(cx).bars, 5);
    });
}

#[guiraffe_gpui::test]
fn a_panicking_request_is_an_error_and_changes_nothing(cx: &mut TestAppContext) {
    struct Fragile(Store<Song>);
    impl Toolset for Fragile {
        fn tools(&self, _: bool, _: &App) -> Vec<Tool> {
            vec![Tool::new("fragile", "Panics.", json!({"type": "object"}))]
        }
        fn call(
            &self,
            _: &str,
            _: &Value,
            _: Source,
            cx: &mut App,
        ) -> Option<Result<Value, String>> {
            self.0.dispatch_now(InsertBars(1), cx);
            panic!("tool exploded")
        }
    }
    struct Unlisted;
    impl Toolset for Unlisted {
        fn tools(&self, _: bool, _: &App) -> Vec<Tool> {
            panic!("listing exploded")
        }
        fn call(
            &self,
            _: &str,
            _: &Value,
            _: Source,
            _: &mut App,
        ) -> Option<Result<Value, String>> {
            None
        }
    }
    cx.update(|cx| {
        cx.set_panic_policy(PanicPolicy::Contain);
        let store = song(cx);
        let commands = Commands::new(cx);
        let ran = store.clone();
        let explode = Command::new(
            CommandId::parse("song.explode").unwrap(),
            "Explode",
            move |_: &Payload, cx: &mut CommandContext<'_>| ran.dispatch_now(Explode, cx),
        );
        commands.register(explode, cx).unwrap();
        let tools = AppTools::new()
            .with(CommandTools::new(&commands))
            .with(Unlisted)
            .with(Fragile(store.clone()));
        for (tool, arguments) in [
            (
                "apply",
                json!({"path": "song", "action": {"name": "explode"}}),
            ),
            ("run_command", json!({"id": "song.explode"})),
            ("fragile", json!({})),
        ] {
            let error = call(&tools, tool, arguments, cx).unwrap_err();
            assert!(error.contains("panicked"), "{tool}: {error}");
            assert_eq!(store.state(cx).bars, 4, "{tool}");
            assert!(!store.can_undo(cx), "{tool}");
        }
        assert!(call(&tools, "query", json!({"path": "song"}), cx).is_ok());
    });
}
