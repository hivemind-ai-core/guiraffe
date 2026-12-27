//! Commands with no window: typed arguments, a result, and a clear error for the commands
//! that do need a window.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_commands::{
    Args, Command, CommandContext, CommandId, Commands, Error, Handler, Param, Payload, When,
};
use guiraffe_core::protocol::{Outcome, Source};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{AppContext, Empty, Entity, TestAppContext};

struct Song {
    bars: i64,
    gain: f64,
}
fn id(id: &str) -> CommandId {
    CommandId::parse(id).unwrap()
}
fn install(cx: &mut TestAppContext) -> (Commands, Entity<Song>) {
    cx.update(|cx| {
        let commands = Commands::new(cx);
        let song = cx.new(|_| Song { bars: 0, gain: 0.0 });
        let target = song.clone();
        let insert = Command::new(
            id("song.insert-bars"),
            "Insert bars",
            move |payload: &Payload, cx: &mut CommandContext<'_>| -> Result<Value, Error> {
                let (bars, gain) = (payload.integer("bars")?, payload.number("gain")?);
                if payload.bool("dry-run")? {
                    return Ok(Value::Null);
                }
                Ok(target.update(cx, |song, _| {
                    song.bars += bars;
                    song.gain = gain;
                    Value::from(song.bars)
                }))
            },
        )
        .param(Param::integer("bars", "Bars", 1..=64))
        .param(Param::number("gain", "Gain", -60.0..=6.0, 0.5))
        .param(Param::bool("dry-run", "Dry run"));
        commands.register(insert, cx).unwrap();
        let close = Command::new(
            id("window.close"),
            "Close",
            Handler::in_window(|_, window, _| window.remove_window()),
        );
        commands.register_handler(close, cx).unwrap();
        (commands, song)
    })
}

#[guiraffe_gpui::test]
fn a_command_takes_typed_arguments_and_returns_a_result(cx: &mut TestAppContext) {
    let (commands, song) = install(cx);
    let bars = id("song.insert-bars");
    cx.update(|cx| {
        let run = |count: i64, cx: &mut _| {
            commands
                .invoke(&bars)
                .arg("bars", count)
                .arg("gain", -3.0)
                .arg("dry-run", false)
                .source(Source::Script)
                .run(cx)
        };
        assert_eq!(run(4, cx), Ok(Outcome(Value::Num(4.0))));
        assert_eq!(run(8, cx), Ok(Outcome(Value::Num(12.0))));
        assert_eq!(song.read(cx).gain, -3.0);
        assert!(matches!(run(65, cx), Err(Error::InvalidArguments(_))));
        assert!(
            matches!(
                commands.execute(&bars, Source::Script, cx),
                Err(Error::InvalidArguments(_))
            ),
            "arguments are required"
        );
        assert_eq!(song.read(cx).bars, 12);
    });
}

#[guiraffe_gpui::test]
fn arguments_can_arrive_as_json(cx: &mut TestAppContext) {
    let (commands, _) = install(cx);
    let bars = id("song.insert-bars");
    cx.update(|cx| {
        let json = serde_json::json!({"bars": 2, "gain": 0, "dry-run": false});
        let args = Args::from_json(&json).unwrap();
        let run = commands
            .invoke(&bars)
            .args(args)
            .source(Source::Mcp)
            .run(cx);
        assert_eq!(run, Ok(Outcome(Value::Num(2.0))));
        let wrong =
            Args::from_json(&serde_json::json!({"bars": "two", "gain": 0, "dry-run": false}));
        assert!(commands.invoke(&bars).args(wrong.unwrap()).run(cx).is_err());
    });
}

#[guiraffe_gpui::test]
fn a_window_command_says_so_or_runs_in_the_open_window(cx: &mut TestAppContext) {
    let (commands, _) = install(cx);
    let close = id("window.close");
    let run =
        |cx: &mut TestAppContext| cx.update(|cx| commands.execute(&close, Source::Script, cx));
    assert_eq!(run(cx), Err(Error::NeedsWindow));
    let window = cx.add_window(|_, _| Empty);
    assert_eq!(run(cx), Ok(Outcome::EMPTY));
    cx.run_until_parked();
    assert!(window.update(cx, |_, _, _| ()).is_err(), "it closed");
}

#[guiraffe_gpui::test]
fn contexts_and_disabled_commands_still_guard_headless_runs(cx: &mut TestAppContext) {
    let (commands, _) = install(cx);
    cx.update(|cx| {
        let command = Command::new(
            id("editor.format"),
            "Format",
            |_: &Payload, _: &mut CommandContext<'_>| {},
        )
        .when(When::parse("Editor").unwrap());
        commands.register(command, cx).unwrap();
        assert!(
            commands
                .execute(&id("editor.format"), Source::Script, cx)
                .is_err()
        );
    });
}
