# Live values: `LiveCell`, `LivePulse`, `LiveRing` and the frame publisher (#244)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `LiveCell`, `LiveValue`, `LivePulse`, `LiveRing`, `LivePublisher`, `LiveWaker` (`guiraffe_core::live`) | IN PROGRESS (`danielytics/blk-live-244`, built) |
| gpui-fast `Window::observe_frames`; overlay splice fixes | IN PROGRESS (`danielytics/blk-live-244`, built) |
| `live_view`, `pulse_view` (readers are `PaintView`s) | IN PROGRESS (`danielytics/blk-live-244`, built on `danielytics/blk-compose`) |
| Workstation stress gate (`bench/tests/workstation.rs`) | IN PROGRESS (`danielytics/blk-live-244`, passing) |
| The five feeds rebuilt on `LiveCell`/`LiveRing` and deleted (§7); `LevelBar`, meters as level bars (#253); readers attach the publisher (§2.2) | IN PROGRESS (`danielytics/fin-meterlive`) |

Part of [building blocks](../building-blocks.md). Readers are the [compositing](compositing.md)
blocks.

## 1. Problem

Five toolkit types write a value without a context and then publish a repaint of one view:

| Type | Where | Value |
|---|---|---|
| `SampleBuffer` | `crates/timeline/src/signal.rs:44` | ring of frames, versioned |
| `MeterFeed` | `crates/components/src/meter.rs:352` | levels, GR, LUFS |
| `LiveFeed` | `crates/components/src/controls/value.rs:321` | `Option<f64>` marker |
| `XyLiveFeed` | `crates/components/src/controls/xypad.rs:821` | position + trail |
| `StepPlayheadFeed` | `crates/components/src/step_grid.rs:285` | `Option<usize>` column |

Passage has a sixth, `Readout<T>` (`ui/readouts.rs:15`), which goes through `Entity::update`
and so counts as a write on gpui-fast (api-conventions §6.2). All of them are `Rc`/`RefCell`:
the host must copy every value from the engine onto the UI thread itself, in a ticker
(Passage's `after_tick`, 25 Hz), and then decide what to repaint (Passage's `root_signature`,
a hash of everything the root paints, and a root `cx.notify()` when it changes).

Passage needs, during playback:

1. **Overlays** (playhead, rubber band, played-note highlight) moving at 25-60 Hz over heavy,
   rarely-changing content (a piano roll with tens of thousands of notes, the step grid, the
   waveform editor, the tracks view) to cost only the overlay: no layout, prepaint or paint of
   the content, no ancestor render.
2. **Live values** (gain reduction, sparklines, meters, CPU, position) inside larger views, at
   25-60 Hz, hundreds at once, each repainting only itself.
3. **Events from the audio thread** (a note-on lights a trigger button, clip-launch state, the
   MIDI activity dot), bursty up to hundreds per second, updating only the widget concerned.

## 2. The model

```
 any thread (audio callback, MIDI, analyser, UI)          UI thread, once per display frame
 ───────────────────────────────────────────────          ─────────────────────────────────
 cell.set(v)    ── atomic store ──┐                        LivePublisher (frame hook)
 pulse.fire()   ── atomic add  ───┼─► dirty bit (atomic) ─► one atomic load: anything dirty?
 ring.push(x)   ── atomic store ──┘    + "any dirty" flag    no  → nothing (no alloc, no notify)
                                                            yes → for each dirty cell:
                                                                    snapshot pulses,
                                                                    cx.notify(reader) for each
                                                                    watching view
                                                                  → GPUI draws: only those
                                                                    readers paint
```

- **Writers never touch GPUI.** A write is a few atomic operations on memory allocated when the
  cell was created. No lock, no allocation, no syscall, no `cx`. Safe in a real-time audio
  callback.
- **GUIraffe publishes, not the host.** The `LivePublisher` (one per `App`, a `Global`) is driven
  by window frames. It notifies exactly the views that watch a dirty cell, at most once per
  display frame, coalescing any number of writes. The host has no per-tick pump and never
  notifies its root for live data.
- **Readers are render-only** (`PaintView`, `Fused` owners, overlays). Reading is a plain atomic
  load at paint time on the UI thread.

### 2.1 Threading and real-time rules

| Operation | Thread | Cost / guarantee |
|---|---|---|
| `LiveCell::new`, `LivePulse::new`, `LiveRing::new`, `watch`, `unwatch` | UI | allocates (once) |
| `LiveCell::set` / `store` / `update` | any | wait-free for `T` up to 8 bytes (one `AtomicU64`); lock-free seqlock for larger `T` (≤ 64 bytes, see below); never allocates or syscalls |
| `LivePulse::fire` / `set_held` | any | wait-free (`fetch_add` / `store`) |
| `LiveRing::push` / `push_slice` | one producer thread | wait-free; overwrites the oldest |
| `get`, `frame`, `latest_into` | UI, at paint | wait-free reads |
| `LivePublisher::publish`, frame hook | UI | O(dirty words + dirty readers); no allocation |
| `LiveWaker::wake` | any **non-real-time** thread | may syscall (posts to the main thread) |
| clone / drop of a handle | any | refcount only: a handle dropped on the audio thread never frees (the publisher's registry owns one reference and frees on the UI thread) |

`T` for `LiveCell<T>` is a `LiveValue`: `Copy + PartialEq + Send`, encoded as 1 to 8 `u64`
words by a safe `encode`/`decode` pair (implemented for the scalars, `bool`, `Option`s of them,
`[f32; N]` and `[f64; N]`; a small struct such as `MeterLevels` implements it by packing its
fields; no `unsafe`, no padding bytes). One-word values live in one `AtomicU64`. Larger values
(up to 8 words, checked at compile time) use a per-cell **seqlock**: the writer bumps the
sequence to odd, copies the bytes as relaxed atomic words, bumps it to even; a reader retries
on a torn read. Concurrent writers to one large cell serialise with a CAS on the sequence (a
bounded spin, never a sleep); a single writer per cell, the normal case, never spins. Readers
never block writers. Strings and growable data are not live values: write the numbers, format
at paint (§6).

### 2.2 When the publisher wakes

The publisher is **hot** while cells are changing and **cold** when idle:

- **Hot**: it keeps a gpui-fast frame hook armed (`Window::observe_frames`, below), so it runs
  at the start of every display frame. A clean frame costs one atomic load. It stays hot for
  `linger` (default 1 s) after the last dirty frame, so steady playback keeps it hot with no
  wake-ups at all.
- **Cold**: no frame demand; the window sleeps. A write from any thread is still recorded (the
  dirty bit); it is picked up by whichever comes first:
  - `LiveWaker::wake()`, called by a non-real-time writer (MIDI input thread, analyser, UI);
  - the idle poll, a UI-thread timer (default 50 ms; `set_idle_poll(None)` turns it off).

  A real-time writer never wakes anything; at worst its first write after a second of silence
  shows one idle-poll period late, then the publisher is hot.

The publisher attaches itself: every GUIraffe live reader (`live_view`, `pulse_view`,
`LevelBar`, `MeterBank`, the value and XY live markers, the step grid's playhead, `Scope`,
`Spectrum`, `Wavetable`) calls `LivePublisher::ensure_attached(window, cx)` when it paints (one
global lookup after the first), so the first window that shows a live reader drives the
publisher and an app never attaches by hand. A custom reader (a `Painter` of its own)
placed with `paint_view` does the same. When that window closes the publisher detaches, and the
next reader to paint attaches it to its own window. `LivePublisher::attach(window, cx)` still
picks a window explicitly. A headless test or bench that draws frames itself
(`window.draw(cx)`) delivers no frames to the hook: call `LivePublisher::publish(cx)` before
drawing.

**gpui-fast additions.** `Window::on_next_frame` boxes a closure and reallocates the callback
list every frame. The publisher instead registers one persistent hook:

```rust
// crates/gpui-core: window.rs
pub enum FrameDemand { Continue, Idle }
impl Window {
    /// Runs `f` at the start of every delivered frame, before the draw decision, so views it
    /// notifies are drawn in this frame. `Continue` keeps frames coming (a display-link
    /// request each vsync without drawing); `Idle` lets the window sleep until something else
    /// invalidates it or `request_frames` is called. Allocates once, here.
    pub fn observe_frames(&self, f: impl FnMut(&mut Window, &mut App) -> FrameDemand + 'static)
        -> Subscription;
    /// Re-arms frame delivery for the observers (after `Idle`).
    pub fn request_frames(&self);
    pub fn frames_requested(&self) -> bool;
    /// Runs the observers once, as a delivered frame does (tests and benches drive frames).
    pub fn run_frame_observers(&mut self, cx: &mut App);
}
```

**gpui-fast fixes found by the gate.** A view placed as a `Decorate` overlay is laid out as the
root of its own layout tree in its host's prepaint. gpui-fast could not rebuild such a view on
its own, so notifying the playhead overlay rendered the root view every frame (1,148
allocations and about 9.5 ms per frame in the debug bench). Two changes in `crates/gpui-core`:

- `Window::parent_layout_key` (`fast/layout_key.rs`) returns, at the root of a tree, the
  prepaint-scope key that `push_layout_key` derives the root's key from (it returned `None`), so
  such a view records a `Rebuild` like any nested view;
- `splice_layout` (`fast/splice.rs`) accepts a dirty nested view under a separate layout root
  when it re-lays out unchanged (no node, style or measurement change) and falls back to
  building the ancestor otherwise; it used to fall back always.

After them the same frame renders only the overlay: 38 allocations, about 2.4 ms. Tests:
`crates/layout/tests/live.rs` (the spliced frame equals a full redraw) and the workstation
gate.

## 3. API

```rust
// guiraffe_core::live  (no widgets; GPUI only for EntityId, App and Window)

/// A `Copy` value written from any thread and read at paint. Cloning shares it; handles are
/// `Send + Sync`. Created on the UI thread (registers a dirty bit with the app's publisher).
#[derive(Clone)]
pub struct LiveCell<T: LiveValue> { .. }

pub trait LiveValue: Copy + PartialEq + Send + 'static {
    const WORDS: usize;                       // 1..=MAX_WORDS (8)
    fn encode(self, out: &mut [u64]);
    fn decode(words: &[u64]) -> Self;
}

impl<T: LiveValue> LiveCell<T> {
    pub fn new(value: T, cx: &mut App) -> Self;
    /// Store `value`; marks the cell dirty only if it differs. Any thread; RT-safe.
    pub fn set(&self, value: T);
    /// Store `value` and mark dirty unconditionally. Any thread; RT-safe.
    pub fn store(&self, value: T);
    /// `set(f(get()))`: marks dirty if the result differs. Any thread; RT-safe. Not atomic
    /// across two writers of one cell (last writer wins).
    pub fn update(&self, f: impl FnOnce(T) -> T);
    /// The latest value. Any thread; readers call it at paint.
    pub fn get(&self) -> T;
    /// Increments on every dirtying write.
    pub fn version(&self) -> u64;
    /// `view` repaints whenever the cell is published dirty. UI thread, once per reader (in the
    /// reader's constructor, never in render). Several cells may share one reader.
    pub fn watch(&self, view: EntityId, cx: &mut App);
    pub fn unwatch(&self, view: EntityId, cx: &mut App);
}

/// Discrete events (note-on, trigger, clip launch, MIDI activity). Latching: an event is shown
/// for at least one frame even if it started and ended between two frames.
#[derive(Clone)]
pub struct LivePulse { .. }

impl LivePulse {
    pub fn new(cx: &mut App) -> Self;
    /// Keep the pulse lit for at least `hold` after its last event (a trigger LED that should
    /// visibly blink). Default: one frame.
    pub fn with_hold(self, hold: Duration) -> Self;
    /// One event. Any thread; RT-safe (`fetch_add`).
    pub fn fire(&self);
    /// A gate: `true` on note-on, `false` on note-off. Turning it on also counts an event, so
    /// on-then-off inside one frame still lights the pulse for a frame. Any thread; RT-safe.
    pub fn set_held(&self, held: bool);
    /// This frame's state, snapshotted once by the publisher at the start of the frame, so
    /// every reader in the frame sees the same answer. UI thread.
    pub fn frame(&self) -> PulseFrame;
    pub fn watch(&self, view: EntityId, cx: &mut App);
    pub fn unwatch(&self, view: EntityId, cx: &mut App);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PulseFrame {
    /// Draw it lit: held, or an event since the last frame, or inside `hold`.
    pub lit: bool,
    /// The gate is on now.
    pub held: bool,
    /// Events since the previous frame ("activity since last frame").
    pub count: u32,
}

/// A stream (scope, sparkline history, waveform tail): a fixed-capacity ring written by one
/// producer, read by the UI. Replaces `SampleBuffer`'s storage.
#[derive(Clone)]
pub struct LiveRing<T: LiveValue> { .. }        // one-word values (checked at compile time)

impl<T: LiveValue> LiveRing<T> {
    pub fn new(capacity: usize, cx: &mut App) -> Self;      // allocates the slots, once
    pub fn capacity(&self) -> usize;
    /// Append one value; marks dirty. One producer thread; RT-safe; overwrites the oldest.
    pub fn push(&self, value: T);
    pub fn push_slice(&self, values: &[T]);
    /// Total values ever pushed (a version for "new data since last paint").
    pub fn written(&self) -> u64;
    /// Copies up to `n` most recent values, oldest first, into `out` (cleared first; reuse
    /// it so painting allocates nothing). Values overwritten during the copy are dropped.
    pub fn latest_into(&self, n: usize, out: &mut Vec<T>);
    pub fn watch(&self, view: EntityId, cx: &mut App);
    pub fn unwatch(&self, view: EntityId, cx: &mut App);
}

/// The app's publisher (a `Global`). All functions are UI-thread.
pub struct LivePublisher;
impl LivePublisher {
    /// Drive publishing from `window`'s frames (frame-driven mode). Idempotent.
    pub fn attach(window: &mut Window, cx: &mut App);
    /// Notify the readers of every dirty cell now; returns how many views were notified.
    /// Tests and hosts that want manual control call this; frame-driven mode calls it for you.
    pub fn publish(cx: &mut App) -> usize;
    /// A `Send + Sync` handle a non-real-time thread uses to wake a cold publisher.
    pub fn waker(cx: &mut App) -> LiveWaker;
    /// Hot linger after the last dirty frame (default 1 s).
    pub fn set_linger(linger: Duration, cx: &mut App);
    /// Cold poll period (default 50 ms); `None`: only frames and `LiveWaker::wake`.
    pub fn set_idle_poll(period: Option<Duration>, cx: &mut App);
    /// Whether it runs every frame (hot).
    pub fn is_hot(cx: &mut App) -> bool;
    /// Counters for gates and devtools.
    pub fn stats(cx: &mut App) -> PublishStats;
}

#[derive(Clone)]
pub struct LiveWaker { .. }                  // Send + Sync
impl LiveWaker { pub fn wake(&self); }       // non-RT threads; coalesced: one post per frame

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PublishStats { pub frames: u64, pub dirty_frames: u64, pub sources_published: u64, pub views_notified: u64 }
```

Removed from the earlier draft: `LiveSet` (the publisher tracks dirtiness for every cell, so
there is nothing to group) and `LiveCell::publish` / `with` (non-`Copy` values are not live
values; streams are `LiveRing`).

### 3.1 Readers

```rust
// guiraffe_layout::compose::live  (next to PaintView; needs blk-compose)

/// A `PaintView` that reads `cell` at paint and watches it.
pub fn live_view<T, F>(cell: &LiveCell<T>, paint: F, cx: &mut App) -> Entity<PaintView<LivePainter<T, F>>>
where T: LiveValue, F: FnMut(T, &mut PaintContext<'_>) + 'static;

/// A `PaintView` that reads `pulse.frame()` at paint (a trigger button's light, the MIDI dot).
pub fn pulse_view<F>(pulse: &LivePulse, paint: F, cx: &mut App) -> Entity<PaintView<PulsePainter<F>>>
where F: FnMut(PulseFrame, &mut PaintContext<'_>) + 'static;
```

- **One value, one view**: `live_view` / `pulse_view`, placed with `paint_view(&v)`. A change
  paints that leaf only: no layout (its node is reused), no render of its host.
- **Hundreds of small readouts in one view**: a `Fused` owner. The owner view `watch`es each
  cell it shows (a few hundred `watch` calls at construction); its painter reads every cell at
  paint. Any number of dirty cells in a frame notify the owner once and cost one paint of the
  owner (N small paint calls); the hosts holding `fused.cell(i)` never render.
- **State, several sources, streams or animation**: a `LiveLayer` (`live_layer`, or `live_paint`
  for a closure). It names its sources in `watch`, keeps its own buffers and answers
  `Motion::Moving` while it animates. See the [guide](../../guides/live-blocks.md).
- **Text**: `LiveText`, a layer that formats one value.

### 3.2 The overlay pattern

```rust
// Heavy content: cached, rarely changes (20,000 notes).
let notes = cx.new(|cx| PianoNotes::new(..));                 // renders a CachedCanvas
// The playhead: a live cell written by the transport (audio thread), read by a PaintView.
let position: LiveCell<f64> = LiveCell::new(0.0, cx);         // ticks
let playhead = live_view(&position, move |ticks, p| {
    let (bounds, x) = (p.bounds(), transform.x(ticks));       // ViewTransform, f64 → px
    p.paint_quad(fill(Bounds::new(point(bounds.left() + x, bounds.top()), size(px(1.), bounds.size.height)), ink));
}, cx);

region(&notes).size_full()
    .with_overlay(paint_view(&playhead).size_full())          // Decorate; input passes through
```

Moving the playhead (`position.set(t)` from the audio thread) dirties one cell; the publisher
notifies one `PaintView`; GPUI paints that view's leaf. The notes view is a cached region: it
is not rendered, laid out, prepainted or painted again; its last frame's scene is copied. The
root never renders. The rubber band and the played-note highlight are the same: one
`PaintView` overlay each (the highlight reads a `LiveCell<Option<NoteId>>` or a
`LiveRing<NoteId>` of recent notes).

### Store, bus and undo

A live value is **not** state: it is never in a `Store`, never undone, never recorded or
replayed, and not addressable on the bus. It shows what the engine is doing. The *parameter* a
live marker decorates lives in the Store as usual; only the effective value flows through the
cell. Devtools may read `get()` / `frame()`.

## 4. Composition

Mixer strip: fader = `ValueControl` with `ValueStyle::FADER` (bound to the Store); the live
fader position under automation = its `live_cell()` (a `LiveCell<Option<f64>>`); the meters =
one `Fused` owner watching every strip's `LiveCell<MeterLevels>`; the peak readout =
`live_view(&peak, paint_db, cx)`; the clip-launch light = `pulse_view(&launched, ..)`. The
engine writes all of them from its own threads; nobody publishes.

## 5. Cost model (gated)

| Event | Cost |
|---|---|
| `set` with an equal value | one atomic load and compare |
| a dirtying write | ≤ 4 atomic RMW (value, version, dirty word, any-dirty flag) |
| a clean frame (hot) | one atomic load; 0 allocations |
| a dirty frame | one `swap` per 64 cells + one `cx.notify` per (dirty cell, reader) pair, deduplicated by GPUI; 0 allocations |
| a reader repaint | that `PaintView`'s paint (or the `Fused` owner's); no layout, no ancestor render |

**Workstation gate** (`bench/tests/workstation.rs`): a root view holding a heavy content region
(20,000 note rectangles, cached), a playhead `PaintView` overlay moved every frame (60 Hz),
256 meters and 64 sparklines as live cells in `Fused` owners (a few changing per frame), and a
`std::thread` firing 200 trigger pulses per second. Per frame it asserts: root and content
render 0 and paint 0; only the overlay and the owners of dirty cells paint; layout does not run
for unchanged sizes; allocations per frame are bounded and constant across frames. The writer
thread asserts its writes allocate nothing (a thread-local allocation counter) and never block
(time per write bounded). The test prints the numbers.

Measured (debug build, 2026-12-01, 120 frames paced at 60 Hz): root and content 0 renders, 0
paints in every frame; per frame the playhead paints once, exactly the 4 changed meters paint,
the sparkline view paints once (64 items), 0 to 4 trigger views paint; views built = views
painted; layout nodes created, styles written, child lists written: 0. Allocations per frame
144 to 187, about 34 plus 10 per painted view, identical (within 3) across frames painting the
same views. Writer thread: about 450 pulse writes (3 operations each), 0 allocations, longest
write 30 to 70 us (scheduler noise; no write waits). Frame time median about 8 to 10 ms in the
debug build (dominated by copying the 20,000-quad scene, not by any render or paint).

## 6. Passage migration

Today (`passage-gui/src/main.rs:718`, `:952`; `ui/transport.rs:158`; `ui/readouts.rs`): a 40 ms
ticker calls `tick()` (copies levels, position, stats, GR, scope and spectrum from the engine
into `Demo`), then `after_tick()` feeds meters, readouts and playheads, and hashes
`root_signature` to decide whether to `cx.notify()` the root.

After:

| Today | Becomes |
|---|---|
| `tick()` copying levels, peak, GR, CPU, position from the engine | the engine (or its non-RT analyser thread) writes `LiveCell`s it was handed at startup: `LiveCell<StripLevel>` per track, `LiveCell<f32>` for GR and CPU, `LiveCell<f64>` for the position in ticks |
| `Readout<SharedString>` + `feed_readouts` | `live_layer(LiveText::new(&cell, format), cx)` per readout; `Readout`, `Readouts::new`'s entities and `feed_readouts` are deleted |
| scope, spectrum `Readout`s | `LiveRing<f32>` (scope samples) and `LiveCell<[f32; N]>` or a ring of bins, read by a `LiveLayer` |
| `meters.feed(..)` + `cx.notify()` | meters `watch` their cells; deleted |
| playheads (`sync_dope_playhead`, `set_clip_timeline_playhead`, `root_playhead_key`) | one `LiveCell<f64>` position; given to each GUIraffe editor with `set_playhead_cell`; the app's own editors place a live layer as a `with_overlay` |
| `midi_active()` in the signature | `LivePulse` fired by the MIDI input thread; the dot is a `pulse_view` |
| rack trigger buttons lit by the playhead | `LivePulse::with_hold(80 ms)` per trigger, fired on note-on from the audio thread; the light is a `pulse_view` overlay on the button |
| transport playing, armed track, audio status, errors, export progress, audition | discrete UI state: written to the UI store when they change (they are events from the engine's control channel, not per-tick values); the store notifies the views that show them |
| `chain.hash_live` (GR, control sparklines) | `LiveCell<f32>` per GR readout, `LiveRing<f32>` per sparkline |
| `root_signature`, `root_signature_seen`, the root `cx.notify()` in `after_tick` | deleted |
| `after_tick` | shrinks to the non-live chores (autosave, MIDI device polling, committing the master), which can move to their own slower timers |
| the 40 ms ticker driving the UI | deleted for live data; `LivePublisher::attach(window, cx)` once at startup (done by the window helper) |

What Passage must change is listed in the CHANGELOG under 0.3.0 Changed when the
implementation lands.

## 7. What it replaces in GUIraffe

| Today | Becomes |
|---|---|
| `SampleBuffer` (`signal.rs:44`) | one `LiveRing<f32>` per channel (`Scope::new(&[l, r], ..)`); a spectrum's bins and a wavetable are one `LiveRing<f32>` written with `LiveRing::replace` |
| `MeterFeed` (`meter.rs:352`) | `LiveCell<MeterLevels>` (`MeterBank::level_cell`) watched by the bank's one view; LUFS a `LiveCell<Option<f32>>` (`MeterBank::lufs_cell`) watched by its readout |
| `LiveFeed` (`value.rs:321`) | `LiveCell<Option<f64>>` from `ValueControl::live_cell`; the marker is a `PaintView` |
| `XyLiveFeed` (`xypad.rs:821`) | `LiveCell<Option<[f64; 2]>>` from `XyPadControl::live_cell`; the marker is a `PaintView` whose painter keeps the trail (the positions it painted, bounded) |
| `StepPlayheadFeed` (`step_grid.rs:285`, now `crates/app-widgets`) | `LiveCell<Option<usize>>` from `StepGrid::playhead` |
| Passage `Readout<T>` (`ui/readouts.rs:15`) | `live_view` over a `LiveCell<T>` |

Each `*_feed()` accessor becomes `*_cell()`; `feed.set(v); feed.publish(cx)` becomes
`cell.set(v)` (from any thread; no publish). The old types are deleted; the CHANGELOG (0.3.0
Changed) lists the migration.

**Deviations from the plan, found while building it.** The XY trail is not a `LiveRing`: a
trail is what the overlay drew, one point per painted frame, which the painter keeps itself
(bounded, allocated once); a ring would record every write and need a second source per pad.
A spectrum or wavetable *replaces* its contents, so `LiveRing` gained `replace`, `clear` and
`len` (a producer-side base position; a reader racing a replace may see the old values before
the new ones for that one read). Meters must be written with `store`, not `set`: the
ballistics treat every write as fresh input, and `set` skips a level equal to the last one,
which would let a steady level decay.

### 7.1 Meters as level bars (#253)

A meter channel is a general `LevelBar` (`guiraffe_components::level_bar`): a value filling
from one end (the falling peak, translucent), a secondary value drawn solid and narrower (RMS),
a marker (the peak hold) and a latch at the far end (the clip light), coloured by `LevelZone`
stops, with an optional shared `LevelScale` column. `MeterOptions::level_bar()` maps a meter's
dB options onto the bar's (gain reduction fills from the far end over `0..=range_db`).
`MeterBank` is N such bars painted by one view with `paint_level_bar`, side by side or at its
`Fused` cells; ballistics (`ChannelState`) and the LUFS readout are the meter layer above the
bar's value API. The fed-bank allocation gates are unchanged.
