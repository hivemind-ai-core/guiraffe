# Commands, scripting and MCP

Everything a user can do in your app can also be done by a command, a script, a test or an MCP
client. They all use the same path: the **action bus**. A control or a store registered on it
has a path, a state to read and named actions. Nothing here needs an open window.

| You want | Use |
|---|---|
| A control others can drive | `.path("mixer/gain")` on its builder, or `ActionBus::register_in` |
| App state others can read and change | `store.expose(path, actions, cx)` |
| A titled action with a shortcut, menu entry and arguments | [`guiraffe-commands`](../../crates/commands/README.md) |
| Any of these from another process | [`guiraffe-mcp`](../../crates/mcp/README.md) |

## Drive a target

```rust
use guiraffe_core::protocol::{Action, ActionBus, ControlId, Source};

let gain = ControlId::lookup("mixer/gain", cx).ok_or("no such control")?;
let action = Action { name: "set_value".into(), payload: (-6.0).into() };

ActionBus::dispatch(gain, &action, Source::Script, cx)?;
let state = ActionBus::query(gain, cx)?; // value, checked, selected, open, …
```

- `ActionBus::controls(cx)` lists every target. `ActionBus::actions(id, cx)` lists the actions a
  target has of its own, with their payload fields.
- `dispatch_batch` applies several actions as one undo step and stops at the first refused one.
- When two windows hold the same path, name one: `dispatch(gain.at(window), …)`. Without a
  window the answer is `ActionError::Ambiguous`.
- Code that already holds a `Window` uses the `_in` functions (`dispatch_in`, `query_in`, …).
  They look in that window first, then in the app. The plain `dispatch` works there too, but a
  window can't be entered twice, so an action that needs it answers `NeedsWindow`.

## Put a store on the bus

Mark what you want to offer. Everything else stays private.

```rust
store! {
    pub Song {
        title: String = "Untitled".into()  #[bus],
        gain: f32 = 0.0 where -60.0..=6.0  #[bus],
        bars: u32 = 4                      #[bus(read)],
        cache: Peaks = Peaks::default(),
    }
    events {
        #[bus]
        InsertBars(count: u32) => |s| s.bars += count,
    }
}

let song = Song::store(cx);
song.expose("song", Song::bus(), cx);
```

A client now sees `{"title": "Untitled", "gain": 0, "bars": 4}` at `song`, and can send:

| Action | Payload |
|---|---|
| `insert_bars` | `{"count": 8}` |
| `set` | `{"title": "Dawn", "gain": -3}`: validated together, one undo step |
| `undo`, `redo` | none; there when the store keeps history |

The rules are the ones your own events follow: `where` checks, `#[no_undo]`, interceptors and
the event's `Source`. An action renders only the views whose selected value changed. A store
that isn't exposed pays nothing.

Without the macro, or to add to it, build the offer yourself:

```rust
let actions = Song::bus()
    .query("clip_count", |song| song.clips.len())
    .field_as("reverb.mix", Song::reverb.then(Reverb::mix))
    .event("rename_clip", ["id", "name"], |args| {
        Ok(RenameClip(args.get("id")?, args.get("name")?))
    });
song.expose("song", actions, cx);
```

Arguments and fields can be `bool`, any integer or float, `String`, `SharedString`, and `Option`
and `Vec` of them. Implement `ToValue` and `FromValue` (in `guiraffe_core::widget_value`) for
your own types, or use `Value::from_serialize` and `Value::deserialize` for serde types.

## Write a command

```rust
let command = Command::new(
    CommandId::parse("song.insert-bars")?,
    "Insert bars",
    move |payload: &Payload, cx: &mut CommandContext<'_>| -> Result<Value, Error> {
        let bars = payload.integer("bars")?;
        song.dispatch_now(InsertBars(bars as u32), cx);
        Ok(Value::from(bars))
    },
)
.param(Param::integer("bars", "Bars", 1..=64))
.keybinding(Keybinding::parse("secondary+shift+b")?);
commands.register(command, cx)?;
```

A handler may return nothing, a `Value`, or a `Result` of either. `CommandContext` derefs to
`App`. Ask it for a window with `cx.require_window()?` only when the command needs one; then it
answers `Error::NeedsWindow` when there is none. For a command that always needs one, such as
one that moves focus, register `Handler::in_window(|payload, window, cx| …)` with
`register_handler`.

Run it from anywhere:

```rust
commands.execute(&id, Source::Host, cx)?;                // no arguments
let result = commands.invoke(&id).arg("bars", 8i64).source(Source::Script).run(cx)?;
```

Spotlight and the ribbon ask for the same arguments with a prompt. Out-of-range or missing
arguments never reach the handler.

## Serve MCP clients and scripts

Nothing listens until you start a server:

```rust
use guiraffe_commands::CommandTools; // feature `mcp`
use guiraffe_mcp::{AppServer, AppTools};

// The bus, and the commands of the app's default registry.
let tools = AppTools::new().with(CommandTools::default());

// The client starts the app and talks over stdin and stdout.
self.mcp = Some(AppServer::stdio(tools, |cx| cx.quit(), cx)?);
// Or: a running app on a Unix socket that only this user can open.
self.mcp = Some(AppServer::socket(&path, tools, cx)?);
```

Keep the `AppServer`: dropping it stops the server. The tools over the bus are
`list_targets`, `query`, `apply` and `apply_batch`; `CommandTools` adds `list_commands` and
`run_command`, and `CommandTools::new(&commands)` offers one service's. To limit a client:

- `AppTools::new().read_only()` offers only the tools that look.
- An `Interceptor` sees every action and every command with its `Source` and can refuse it:

```rust
struct NoScriptedDeletes;
impl Interceptor for NoScriptedDeletes {
    fn before(&self, call: &ActionCall<'_>, _: &App) -> Result<(), ActionError> {
        let deletes = call.action().name == "delete" || call.command() == Some("song.delete");
        match call.source() {
            Source::Mcp if deletes => Err(ActionError::ReadOnly),
            _ => Ok(()),
        }
    }
}
ActionBus::add_interceptor(Rc::new(NoScriptedDeletes), cx);
```

Each call reaches an interceptor once:

| What runs | `call.control()` | `call.command()` | `call.action()` |
|---|---|---|---|
| An action | its target | `None` | the action |
| A command with a handler | `None` | its id | the id as name, a record of the arguments as payload |
| A command declared with `Handler::apply` | its target | its id | the control's action |

`call.path(cx)` is the control's path, or else the command's id. A refused command answers
`Error::Refused` and its handler does not run. What a handler dispatches on the bus is
intercepted too, with the source the handler gives it: pass `payload.source()` on when a rule
should apply to it. Store events a handler sends straight to a `Store` are not on the bus, so a
rule about them belongs on the command.

An interceptor added with `add_interceptor_in` sees the commands run in its window. A command
may also run in another window or in none, so put permission rules in the app-wide
`add_interceptor`.

A tool that panics answers with an error, its changes to stores are taken back, and the server
goes on ([Panics](../architecture.md#panics)).

For tools of your own, implement `guiraffe_mcp::Toolset` and add it with `AppTools::with`. To
serve something other than an app, implement `Host` and answer requests with `respond`, over a
`Socket` or `serve_stdio`.

## Record and replay

`Recorder` is an interceptor that keeps every action and command. `replay(&log, cx)` applies the
log again, with batches still grouped. What a command dispatched while it ran is not kept beside
it, because replaying the command does it again. The app must have registered the commands. Together they make a macro recorder or a regression test:

```rust
let recorder = Rc::new(Recorder::default());
ActionBus::add_interceptor(recorder.clone(), cx);
// … the user works …
replay(&recorder.take(), cx)?;
```

## Write a control of your own

Implement `Observe` for its state and `Drive` for its actions. `apply` gets an `ActionContext`,
which derefs to the control's `Context` and carries the action's source:

```rust
fn apply(&mut self, on: bool, cx: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
    self.on = on;
    cx.emit(Changed(on, cx.source()));
    cx.notify();
    Ok(())
}
```

Change state without asking for a window. Use `cx.require_window()?` only for what lives in one,
such as focus. Override `Drive::actions` to list actions beyond the shared ones, so clients can
discover them.
