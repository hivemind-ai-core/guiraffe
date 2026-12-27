# Build a realtime app

An audio workstation, a monitor or a simulation shows values that change all the time inside an
interface that mostly does not. This guide builds a small one: an engine on its own thread, a
clock, a meter and two controls. While it plays, only the clock and the meter are painted.

The whole program is [07_realtime.rs](../../examples/getting-started/examples/07_realtime.rs). Run it
with `cargo run -p getting-started-examples --example 07_realtime`.

## Two kinds of state

| | A document or setting | A signal |
|---|---|---|
| Examples | gain, clips, colours, what is selected | position, level, spectrum |
| Changes | when somebody edits it | many times a second |
| Lives in | a [store](stores.md) | a `LiveCell` or `LiveRing` |
| Undo, commands, scripts | yes | no |
| A change costs | rendering the controls that show it | painting the layers that show it |

Choosing the right column for each value is most of the work. The rest follows.

## The state

```rust
store! {
    pub Song {
        gain: f64 = 0.8 where 0.0..=1.0 #[bus],
        playing: bool = true #[no_undo] #[bus],
    }
}
```

A field's range holds for every write: a slider, a script and undo. `playing` is not something to
undo. `#[bus]` offers a field to scripts by name.

## The engine

The engine shares two kinds of things with the interface. It reads parameters and writes cells:

```rust
#[derive(Clone)]
struct Engine {
    gain: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    seconds: LiveCell<f64>,
    level: LiveCell<f32>,
}
```

```rust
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
```

A write to a `LiveCell` takes no lock and allocates nothing, so it is safe on an audio thread.
Write as often as you like. The screen shows the newest value once per frame.

`follow` hands the parameters over. It runs now and whenever one of them changes, whether a slider,
a script or undo changed it:

```rust
let parameters = engine.clone();
let _engine = song.follow(
    cx,
    |song| (song.gain, song.playing),
    move |&(gain, playing), _| parameters.set(gain, playing),
);
```

## The layers

`LiveText` paints a value as text. A meter is a few lines of your own:

```rust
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
```

- `watch` names what repaints it.
- `paint` gets a [`PaintContext`](live-blocks.md#painting-paintcontext) and draws.
- `Motion` says whether to paint again next frame. When the meter has fallen to rest, it stops.

Make the layers once, in the view's constructor, and keep the handles:

```rust
let clock = LiveText::new(&engine.seconds, |s| format!("{s:.2} s").into());
let meter = Meter {
    level: engine.level.clone(),
    shown: Envelope::default(),
};
```

Place a handle like any element with `.child(&self.meter)`. To paint over or under something, use
`.with_overlay(&layer)` or `.with_underlay(&layer)`. The content beneath keeps its paint.

## The controls

```rust
let controls = ui! {
    store(song) {
        div {
            .flex() .flex_col() .gap(px(12.))
            ToggleControl { checked <=> playing  .style(ToggleStyle::SWITCH)  .path("song/playing")  .label("Play") }
            ValueControl { value <=> gain  .style(ValueStyle::SLIDER)  .path("song/gain")  .range(0., 1.)  .label("Gain") }
        }
    }
};
```

`<=>` reads the field and writes edits back. When the gain changes, that slider renders. The view
around it does not. `.path(..)` puts a control on the action bus, where commands, scripts and MCP
clients reach it.

## Commands, scripts and MCP

A command has a title, a shortcut and arguments. Its handler edits the store, so it needs no window:

```rust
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
```

Show the shortcuts' scope with `CommandScope::new(&self.commands)` around the view. Menus, the
ribbon and Spotlight list the same commands, and prompt for the arguments.

After `song.expose("song", Song::bus(), cx)`, a script or a test can set the same fields:

```rust
let target = ControlId::lookup("song", cx).expect("exposed");
let set = Action {
    name: "set".into(),
    payload: Value::record([("gain", Value::from(0.9))]),
};
ActionBus::dispatch(target, &set, Source::Script, cx).expect("set");
```

Ranges, undo and `follow` work the same whichever way an edit arrives, and only the controls that
show the value render. [Commands, scripting and MCP](scripting.md) also shows how to let another
program, such as an AI assistant, use them, and how to limit what it may do.

## Check that nothing else renders

Count the renders in a test. This is the quickest way to notice when a change made a view
render on every frame:

```rust
frame(&engine, cx); // the window has opened and settled
let before = view.read_with(cx, |view, _| view.renders);

for _ in 0..59 {
    frame(&engine, cx);
}
cx.update(|_, cx| song.set(Song::gain, 0.25, cx));
cx.run_until_parked();

assert_eq!(view.read_with(cx, |view, _| view.renders), before);
```

## Larger apps

- **Use the ready-made views.** `TracksView`, `DopeSheet`, `WaveformView` and `TimeRuler` take a
  playhead cell. Share one between them with `set_playhead_cell` and write it once per tick.
- **Draw your own content in them** with a `ClipPainter` or a live layer
  ([clip content](tracks-clip-content.md), [extending the bases](extending-bases.md)).
- **Put many meters in one layer or one `MeterBank`.** One layer paints any number of them.
- **Send a lot of data through a `LiveRing`**, for scopes and spectra
  ([scope and spectrum](scope-and-spectrum.md)).
- [What redraws, and when](rendering.md) lists the cost of each kind of change.
