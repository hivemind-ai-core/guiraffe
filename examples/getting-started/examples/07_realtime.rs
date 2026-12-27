//! Step 7: a realtime app. An engine thread writes a position and a level many times a second;
//! the controls edit a store; nothing on screen renders unless its own value changed.
//!
//! `cargo run -p getting-started-examples --example 07_realtime`
//! `cargo test -p getting-started-examples --example 07_realtime` counts the renders.

use std::{
    f64::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use guiraffe_commands::{
    Command, CommandContext, CommandId, CommandScope, Commands, Error, Keybinding, Param, Payload,
};
use guiraffe_components::controls::{ToggleControl, ToggleStyle, ValueControl, ValueStyle};
use guiraffe_components::{LiveText, Title};
use guiraffe_core::{
    GuiraffeTheme, PaintContext, Size,
    live::LiveCell,
    signal::{Ballistics, Envelope},
};
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, Render, Styled, Subscription,
    TextAlign, Window, WindowOptions, div, fill, px, size,
};
use guiraffe_layout::{LiveFrame, LiveHandle, LiveLayer, Motion, Sources, live_layer};
use guiraffe_state::{Store, store};
use guiraffe_ui::ui;

// ---------------------------------------------------------------- state

store! {
    pub Song {
        gain: f64 = 0.8 where 0.0..=1.0 #[bus],
        playing: bool = true #[no_undo] #[bus],
    }
}

// ---------------------------------------------------------------- commands

/// Offer the song to scripts by name, and add a command with a shortcut and one with an argument.
fn install(song: &Store<Song>, commands: &Commands, cx: &mut App) -> Result<(), Error> {
    song.expose("song", Song::bus(), cx);

    let target = song.clone();
    let play = Command::new(
        CommandId::parse("song.play")?,
        "Play or pause",
        move |_: &Payload, cx: &mut CommandContext<'_>| {
            let playing = target.state(cx).playing;
            target.set(Song::playing, !playing, cx);
        },
    )
    .keybinding(Keybinding::parse("secondary+p")?);
    commands.register(play, cx)?;

    let target = song.clone();
    let trim = Command::new(
        CommandId::parse("song.trim")?,
        "Trim the gain",
        move |payload: &Payload, cx: &mut CommandContext<'_>| -> Result<(), Error> {
            let gain = target.state(cx).gain * payload.number("factor")?;
            target.set(Song::gain, gain, cx);
            Ok(())
        },
    )
    .param(Param::number("factor", "Factor", 0.0..=2.0, 0.1));
    commands.register(trim, cx)
}

// ---------------------------------------------------------------- the engine

/// What the engine thread and the interface share. The interface writes the parameters, the
/// engine writes the cells. Neither waits for the other.
#[derive(Clone)]
struct Engine {
    gain: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    seconds: LiveCell<f64>,
    level: LiveCell<f32>,
}

impl Engine {
    fn new(cx: &mut App) -> Self {
        Self {
            gain: Arc::default(),
            playing: Arc::default(),
            seconds: LiveCell::new(0.0, cx),
            level: LiveCell::new(0.0, cx),
        }
    }

    fn set(&self, gain: f64, playing: bool) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
        self.playing.store(playing, Ordering::Relaxed);
    }

    /// One block of 5 ms: move the position and measure a pulsing tone.
    fn block(&self) {
        if !self.playing.load(Ordering::Relaxed) {
            return;
        }
        let seconds = self.seconds.get() + 0.005;
        let gain = f64::from_bits(self.gain.load(Ordering::Relaxed));
        let pulse = (1.0 - (seconds * 2.0).fract()) * (seconds * TAU).cos().abs();
        self.seconds.set(seconds);
        self.level.set((pulse * gain) as f32);
    }

    fn run(self) {
        std::thread::spawn(move || {
            loop {
                self.block();
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }
}

// ---------------------------------------------------------------- a live layer

/// A level meter: it rises at once, falls smoothly, and stops asking for frames at rest.
struct Meter {
    level: LiveCell<f32>,
    shown: Envelope,
}

const FALL: Ballistics = Ballistics::release(1.5);

impl LiveLayer for Meter {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.level);
    }

    fn paint(&mut self, frame: &LiveFrame<'_>, p: &mut PaintContext<'_>) -> Motion {
        let now = frame.time();
        self.shown = self.shown.feed(self.level.get(), now, 0.0, &FALL);
        let area = p.bounds();
        let filled = size(
            area.size.width * self.shown.value(now, &FALL).clamp(0.0, 1.0),
            area.size.height,
        );
        let color = p.theme().surfaces().text.to_hsla();
        p.paint_quad(fill(Bounds::new(area.origin, filled), color));
        Motion::moving_if(!self.shown.settled(now, 0.0, &FALL))
    }
}

// ---------------------------------------------------------------- the view

struct Transport {
    commands: Commands,
    song: Store<Song>,
    clock: LiveHandle<LiveText<f64>>,
    meter: LiveHandle<Meter>,
    renders: usize,
    _engine: Subscription,
}

impl Transport {
    fn new(song: Store<Song>, commands: Commands, engine: &Engine, cx: &mut Context<Self>) -> Self {
        // The engine follows the store, whoever changed it.
        let parameters = engine.clone();
        let _engine = song.follow(
            cx,
            |song| (song.gain, song.playing),
            move |&(gain, playing), _| parameters.set(gain, playing),
        );
        let clock = LiveText::new(&engine.seconds, |s| format!("{s:.2} s").into());
        let meter = Meter {
            level: engine.level.clone(),
            shown: Envelope::default(),
        };
        Self {
            commands,
            clock: live_layer(clock.align(TextAlign::Right), cx),
            meter: live_layer(meter, cx),
            song,
            renders: 0,
            _engine,
        }
    }
}

impl Render for Transport {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let s = GuiraffeTheme::global(cx).surfaces();
        let song = self.song.clone();
        let controls = ui! {
            store(song) {
                div {
                    .flex() .flex_col() .gap(px(12.))
                    ToggleControl { checked <=> playing  .style(ToggleStyle::SWITCH)  .path("song/playing")  .label("Play") }
                    ValueControl { value <=> gain  .style(ValueStyle::SLIDER)  .path("song/gain")  .range(0., 1.)  .label("Gain") }
                }
            }
        };
        CommandScope::new(&self.commands)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(Size::Xl.spacing()))
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .child(Title::new("Realtime").order(2))
            .child(div().w(px(120.)).h(px(24.)).child(&self.clock))
            .child(
                div()
                    .w(px(320.))
                    .h(px(12.))
                    .bg(s.sunken.to_hsla())
                    .child(&self.meter),
            )
            .child(controls)
    }
}

fn main() {
    guiraffe_gpui::application()
        .with_assets(guiraffe_icons::GuiraffeAssets::default())
        .run(|cx: &mut App| {
            guiraffe_components::init(cx);
            guiraffe_commands::init(cx);
            let song = Song::store(cx);
            song.enable_undo(100, cx);
            let commands = Commands::new(cx);
            if let Err(error) = install(&song, &commands, cx) {
                eprintln!("a command was refused: {error}");
            }
            let engine = Engine::new(cx);
            engine.clone().run();
            let opened = cx.open_window(WindowOptions::default(), |window, cx| {
                let view = cx.new(|cx| Transport::new(song, commands, &engine, cx));
                cx.new(|cx| guiraffe_core::root::Root::new(view, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("could not open the window: {error}");
                cx.quit();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_core::{
        live::LivePublisher,
        protocol::{Action, ActionBus, ControlId, Source},
        widget_value::Value,
    };
    use guiraffe_gpui::{TestAppContext, VisualTestContext};
    use guiraffe_state::UndoEvent;

    /// The engine writes a block, and the window draws a frame.
    fn frame(engine: &Engine, cx: &mut VisualTestContext) {
        engine.block();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            LivePublisher::publish(cx);
        });
        cx.run_until_parked();
    }

    /// Playback and an edit repaint the clock, the meter and the slider, never the view.
    #[guiraffe_gpui::test]
    fn playback_and_edits_do_not_render_the_view(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::init);
        let (song, engine) = cx.update(|cx| (Song::store(cx), Engine::new(cx)));
        let (view, cx) = cx.add_window_view(|_, cx| {
            let commands = Commands::new(cx);
            Transport::new(song.clone(), commands, &engine, cx)
        });
        frame(&engine, cx); // the window has opened and settled
        let before = view.read_with(cx, |view, _| view.renders);

        for _ in 0..59 {
            frame(&engine, cx);
        }
        cx.update(|_, cx| song.set(Song::gain, 0.25, cx));
        cx.run_until_parked();

        assert_eq!(view.read_with(cx, |view, _| view.renders), before);
        let shown = view.read_with(cx, |view, _| view.clock.read(|text| text.text().clone()));
        assert_eq!(shown, "0.30 s");
        assert_eq!(f64::from_bits(engine.gain.load(Ordering::Relaxed)), 0.25);
    }

    /// Commands and scripts edit the same store, with its rules and undo, and need no window.
    #[guiraffe_gpui::test]
    fn a_command_and_a_script_edit_the_song_without_a_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            guiraffe_commands::init(cx);
            let song = Song::store(cx);
            song.enable_undo(10, cx);
            let commands = Commands::new(cx);
            install(&song, &commands, cx).expect("installed");

            let trim = CommandId::parse("song.trim").expect("an id");
            commands
                .invoke(&trim)
                .arg("factor", 0.5)
                .run(cx)
                .expect("ran");
            assert_eq!(song.state(cx).gain, 0.4);
            let play = CommandId::parse("song.play").expect("an id");
            commands.execute(&play, Source::Host, cx).expect("ran");
            assert!(!song.state(cx).playing);

            let target = ControlId::lookup("song", cx).expect("exposed");
            let set = Action {
                name: "set".into(),
                payload: Value::record([("gain", Value::from(0.9))]),
            };
            ActionBus::dispatch(target, &set, Source::Script, cx).expect("set");
            assert_eq!(song.state(cx).gain, 0.9);

            song.dispatch_now(UndoEvent, cx);
            assert_eq!(song.state(cx).gain, 0.4);
        });
    }
}
