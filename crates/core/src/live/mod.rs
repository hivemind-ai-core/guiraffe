//! Live values (#244): values written from any thread, including a real-time
//! audio callback, and repainted by GUIraffe once per display frame.
//!
//! - [`LiveCell`] holds a small `Copy` value ([`LiveValue`]): a level, a
//!   position, a gain reduction. Writing is a few atomic stores.
//! - [`LivePulse`] holds discrete events (a note-on, a trigger, MIDI activity);
//!   an event is shown for at least one frame ([`PulseFrame`]).
//! - [`LiveRing`] holds a stream (a scope, a sparkline's history).
//!
//! Writers never touch GPUI: no lock, no allocation, no syscall. Readers are
//! render-only views that [`watch`](LiveCell::watch) a source. The app's
//! [`LivePublisher`], attached to a window, notifies exactly the views that
//! watch a dirty source, at most once per display frame. See
//! `docs/design/blocks/live-value.md`.

mod dirty;
mod pulse;
mod ring;
mod source;
mod value;

pub use pulse::PulseFrame;
pub use source::{LiveSource, Watched};
pub use value::{LiveValue, MAX_WORDS};

use dirty::{Mark, PAGE, Page};
use guiraffe_gpui::{
    AnyWindowHandle, App, EntityId, FrameDemand, Global, Subscription, Task, Window,
};
use pulse::{PulseClock, PulseShared};
use smallvec::SmallVec;
use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Sources

struct CellInner<T> {
    slot: value::Slot,
    version: AtomicU64,
    mark: Mark,
    id: u32,
    _value: PhantomData<fn() -> T>,
}

/// A `Copy` value written from any thread and read at paint.
///
/// Cloning shares it; handles are `Send + Sync`, so the engine can hold one.
/// Writes ([`set`](Self::set), [`store`](Self::store), [`update`](Self::update))
/// are real-time safe: atomic stores only. Views that [`watch`](Self::watch)
/// the cell repaint once per frame in which it changed.
///
/// Dropping a handle on any thread only decrements a count: the publisher
/// keeps one reference and frees the cell on the UI thread.
pub struct LiveCell<T: LiveValue> {
    inner: Arc<CellInner<T>>,
}

impl<T: LiveValue> Clone for LiveCell<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: LiveValue + std::fmt::Debug> std::fmt::Debug for LiveCell<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveCell")
            .field("value", &self.get())
            .field("version", &self.version())
            .finish()
    }
}

impl<T: LiveValue> LiveCell<T> {
    /// A cell holding `value`. UI thread; allocates once.
    pub fn new(value: T, cx: &mut App) -> Self {
        const {
            assert!(
                T::WORDS >= 1 && T::WORDS <= MAX_WORDS,
                "a LiveValue takes 1 to 8 words"
            );
        }
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        let (id, mark) = registry.reserve();
        let inner = Arc::new(CellInner {
            slot: value::Slot::new(value),
            version: AtomicU64::new(0),
            mark,
            id,
            _value: PhantomData,
        });
        registry.fill(id, inner.clone(), None);
        Self { inner }
    }

    /// Stores `value` if it differs from the current one, and marks the cell
    /// dirty. Any thread; real-time safe.
    pub fn set(&self, value: T) {
        if self.get() != value {
            self.store(value);
        }
    }

    /// Stores `value` and marks the cell dirty. Any thread; real-time safe.
    pub fn store(&self, value: T) {
        self.inner.slot.write(value);
        self.inner.version.fetch_add(1, Ordering::Release);
        self.inner.mark.mark();
    }

    /// Replaces the value with `f(value)`, marking dirty if it changed. Any
    /// thread; real-time safe. Not atomic across concurrent writers of one cell
    /// (last writer wins).
    pub fn update(&self, f: impl FnOnce(T) -> T) {
        self.set(f(self.get()));
    }

    /// The latest value. Any thread; readers call it at paint.
    pub fn get(&self) -> T {
        self.inner.slot.read()
    }

    /// Increments with every write that dirtied the cell.
    pub fn version(&self) -> u64 {
        self.inner.version.load(Ordering::Acquire)
    }

    /// Repaints `view` whenever the cell is published dirty. UI thread; call
    /// once per reader, never in render.
    pub fn watch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().watch(self.inner.id, view);
    }

    /// Stops repainting `view` for this cell.
    pub fn unwatch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().unwatch(self.inner.id, view);
    }

    /// How many views watch this cell (diagnostics and tests).
    pub fn watchers(&self, cx: &mut App) -> usize {
        live_registry(cx).borrow_mut().watchers(self.inner.id)
    }
}

struct PulseInner {
    shared: PulseShared,
    hold_nanos: AtomicU64,
    mark: Mark,
    id: u32,
}

/// Discrete events from any thread: a note-on, a trigger, a clip launch, MIDI
/// activity. Latching: an event is shown for at least one frame even if it
/// began and ended between two frames.
///
/// Writers call [`fire`](Self::fire) or [`set_held`](Self::set_held)
/// (real-time safe); readers call [`frame`](Self::frame) at paint.
#[derive(Clone)]
pub struct LivePulse {
    inner: Arc<PulseInner>,
}

impl std::fmt::Debug for LivePulse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LivePulse").field(&self.frame()).finish()
    }
}

impl LivePulse {
    /// A pulse with no events. UI thread; allocates once.
    pub fn new(cx: &mut App) -> Self {
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        let (id, mark) = registry.reserve();
        let inner = Arc::new(PulseInner {
            shared: PulseShared::default(),
            hold_nanos: AtomicU64::new(0),
            mark,
            id,
        });
        registry.fill(id, inner.clone(), Some(inner.clone()));
        Self { inner }
    }

    /// Keeps the pulse lit for at least `hold` after its last event (a trigger
    /// light that should visibly blink). Default: one frame.
    pub fn with_hold(self, hold: Duration) -> Self {
        let nanos = u64::try_from(hold.as_nanos()).unwrap_or(u64::MAX);
        self.inner.hold_nanos.store(nanos, Ordering::Relaxed);
        self
    }

    /// One event. Any thread; real-time safe.
    pub fn fire(&self) {
        self.inner.shared.fire();
        self.inner.mark.mark();
    }

    /// A gate: `true` on note-on, `false` on note-off. Turning it on counts an
    /// event, so on-then-off inside one frame still lights it for a frame. Any
    /// thread; real-time safe.
    pub fn set_held(&self, held: bool) {
        if self.inner.shared.set_held(held) {
            self.inner.mark.mark();
        }
    }

    /// This frame's state, taken once by the publisher at the start of the
    /// frame, so every reader in a frame sees the same answer.
    pub fn frame(&self) -> PulseFrame {
        self.inner.shared.frame()
    }

    /// Repaints `view` whenever the pulse's frame changes. UI thread.
    pub fn watch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().watch(self.inner.id, view);
    }

    /// Stops repainting `view` for this pulse.
    pub fn unwatch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().unwatch(self.inner.id, view);
    }
}

struct RingInner<T> {
    ring: ring::Ring,
    mark: Mark,
    id: u32,
    _value: PhantomData<fn() -> T>,
}

/// A stream written by one producer thread (a scope, a sparkline's history, a
/// waveform tail) and read by the UI: a fixed-capacity ring of one-word values
/// that overwrites the oldest.
pub struct LiveRing<T: LiveValue> {
    inner: Arc<RingInner<T>>,
}

impl<T: LiveValue> Clone for LiveRing<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: LiveValue> std::fmt::Debug for LiveRing<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveRing")
            .field("capacity", &self.capacity())
            .field("written", &self.written())
            .finish()
    }
}

impl<T: LiveValue> LiveRing<T> {
    /// A ring of `capacity` values (at least 1). UI thread; allocates once.
    pub fn new(capacity: usize, cx: &mut App) -> Self {
        const { assert!(T::WORDS == 1, "a LiveRing holds one-word values") }
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        let (id, mark) = registry.reserve();
        let inner = Arc::new(RingInner {
            ring: ring::Ring::new(capacity),
            mark,
            id,
            _value: PhantomData,
        });
        registry.fill(id, inner.clone(), None);
        Self { inner }
    }

    pub fn capacity(&self) -> usize {
        self.inner.ring.capacity()
    }

    /// Appends one value and marks the ring dirty. One producer thread;
    /// real-time safe.
    pub fn push(&self, value: T) {
        self.push_slice(&[value]);
    }

    /// Appends `values`, oldest first. One producer thread; real-time safe.
    pub fn push_slice(&self, values: &[T]) {
        if values.is_empty() {
            return;
        }
        self.inner.ring.push(values);
        self.inner.mark.mark();
    }

    /// Values held: those pushed since the last [`clear`](Self::clear) or
    /// [`replace`](Self::replace), at most the capacity. Any thread.
    pub fn len(&self) -> usize {
        self.inner.ring.len()
    }

    /// Whether the ring holds no values.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops every value held and marks the ring dirty. The producer thread;
    /// real-time safe.
    pub fn clear(&self) {
        self.inner.ring.clear();
        self.inner.mark.mark();
    }

    /// Replaces the contents with `values`, oldest first (a frame of spectrum
    /// bins, a wavetable), and marks the ring dirty. The producer thread;
    /// real-time safe. Values beyond the capacity keep the newest.
    pub fn replace(&self, values: &[T]) {
        self.inner.ring.replace(values);
        self.inner.mark.mark();
    }

    /// Values ever pushed: a version for "new data since the last paint".
    pub fn written(&self) -> u64 {
        self.inner.ring.written()
    }

    /// Copies up to `n` most recent values, oldest first, into `out` (cleared
    /// first; reuse it so painting allocates nothing).
    pub fn latest_into(&self, n: usize, out: &mut Vec<T>) {
        self.inner.ring.latest_into(n, out);
    }

    /// Repaints `view` whenever values are pushed. UI thread.
    pub fn watch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().watch(self.inner.id, view);
    }

    /// Stops repainting `view` for this ring.
    pub fn unwatch(&self, view: EntityId, cx: &mut App) {
        live_registry(cx).borrow_mut().unwatch(self.inner.id, view);
    }

    /// How many views watch this ring (diagnostics and tests).
    pub fn watchers(&self, cx: &mut App) -> usize {
        live_registry(cx).borrow_mut().watchers(self.inner.id)
    }
}

// ---------------------------------------------------------------------------
// The publisher

/// Counters for gates and devtools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PublishStats {
    /// Frames the publisher ran on (hot frames and manual publishes).
    pub frames: u64,
    /// Of those, frames that found a dirty source.
    pub dirty_frames: u64,
    /// Sources published (dirty, or a pulse whose frame changed).
    pub sources_published: u64,
    /// Views notified (deduplicated per frame).
    pub views_notified: u64,
}

struct Entry {
    watchers: SmallVec<[EntityId; 2]>,
    /// The registry's reference, keeping the source alive until every handle
    /// is gone (then the UI thread frees it).
    keep: Arc<dyn Any + Send + Sync>,
    /// References the registry holds itself.
    own_refs: usize,
    pulse: Option<(Arc<PulseInner>, PulseClock)>,
}

/// Wakes the publisher's UI task from another thread.
#[derive(Default)]
struct Signal {
    flag: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Signal {
    fn wake(&self) {
        if !self.flag.swap(true, Ordering::AcqRel)
            && let Ok(waker) = self.waker.lock()
            && let Some(waker) = waker.as_ref()
        {
            waker.wake_by_ref();
        }
    }

    fn poll(&self, cx: &mut std::task::Context<'_>) -> Poll<()> {
        if self.flag.swap(false, Ordering::AcqRel) {
            return Poll::Ready(());
        }
        if let Ok(mut waker) = self.waker.lock() {
            match waker.as_ref() {
                Some(w) if w.will_wake(cx.waker()) => {}
                _ => *waker = Some(cx.waker().clone()),
            }
        }
        if self.flag.swap(false, Ordering::AcqRel) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// Wakes a cold [`LivePublisher`] from a non-real-time thread (a MIDI input
/// thread, an analyser). `Send + Sync`. Coalesced: a burst of wakes posts once.
/// May syscall; real-time threads only write and let the publisher find it.
#[derive(Clone)]
pub struct LiveWaker {
    signal: Arc<Signal>,
}

impl std::fmt::Debug for LiveWaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveWaker")
    }
}

impl LiveWaker {
    pub fn wake(&self) {
        self.signal.wake();
    }
}

struct Registry {
    entries: Vec<Option<Entry>>,
    free: Vec<u32>,
    pages: Vec<Arc<Page>>,
    any: Arc<AtomicBool>,
    signal: Arc<Signal>,
    /// Pulses that change again without a new event (releases, holds).
    pending: Vec<u32>,
    pending_next: Vec<u32>,
    dirty: Vec<u32>,
    views: Vec<EntityId>,
    stats: PublishStats,
    linger: Duration,
    idle_poll: Option<Duration>,
    epoch: Option<Instant>,
    last_active: Duration,
    hot: bool,
    window: Option<AnyWindowHandle>,
    observer: Option<Subscription>,
    /// Detaches when the attached window closes, so a reader in another
    /// window attaches there.
    closed: Option<Subscription>,
    task: Option<Task<()>>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            free: Vec::new(),
            pages: Vec::new(),
            any: Arc::new(AtomicBool::new(false)),
            signal: Arc::new(Signal::default()),
            pending: Vec::new(),
            pending_next: Vec::new(),
            dirty: Vec::new(),
            views: Vec::new(),
            stats: PublishStats::default(),
            linger: Duration::from_secs(1),
            idle_poll: Some(Duration::from_millis(50)),
            epoch: None,
            last_active: Duration::ZERO,
            hot: false,
            window: None,
            observer: None,
            closed: None,
            task: None,
        }
    }
}

/// The app's registry, shared through a global read immutably: a mutable global
/// access queues a global-change effect, which publishing must not cost every frame.
#[derive(Default)]
struct LiveRegistry(Rc<RefCell<Registry>>);

impl Global for LiveRegistry {}

/// The app's registry, made on first use.
fn live_registry(cx: &mut App) -> Rc<RefCell<Registry>> {
    if let Some(r) = cx.try_global::<LiveRegistry>() {
        return r.0.clone();
    }
    let r = LiveRegistry::default();
    let shared = r.0.clone();
    cx.set_global(r);
    shared
}

impl Registry {
    /// A free id and its dirty bit.
    fn reserve(&mut self) -> (u32, Mark) {
        if self.free.is_empty() && self.entries.len() % 64 == 63 {
            self.sweep();
        }
        let id = match self.free.pop() {
            Some(id) => id,
            None => {
                self.entries.push(None);
                u32::try_from(self.entries.len() - 1).unwrap_or(u32::MAX)
            }
        };
        let page_index = id as usize / PAGE;
        while self.pages.len() <= page_index {
            self.pages.push(Arc::new(Page::new()));
        }
        let page = self.pages[page_index].clone();
        (id, Mark::new(page, id as usize, self.any.clone()))
    }

    fn fill(&mut self, id: u32, keep: Arc<dyn Any + Send + Sync>, pulse: Option<Arc<PulseInner>>) {
        let own_refs = 1 + usize::from(pulse.is_some());
        if let Some(slot) = self.entries.get_mut(id as usize) {
            *slot = Some(Entry {
                watchers: SmallVec::new(),
                keep,
                own_refs,
                pulse: pulse.map(|p| (p, PulseClock::default())),
            });
        }
    }

    /// Frees sources no handle refers to any more. UI thread.
    fn sweep(&mut self) {
        for (id, slot) in self.entries.iter_mut().enumerate() {
            if slot
                .as_ref()
                .is_some_and(|e| Arc::strong_count(&e.keep) <= e.own_refs)
            {
                *slot = None;
                self.free.push(u32::try_from(id).unwrap_or(u32::MAX));
            }
        }
    }

    fn watch(&mut self, id: u32, view: EntityId) {
        if let Some(Some(entry)) = self.entries.get_mut(id as usize)
            && !entry.watchers.contains(&view)
        {
            entry.watchers.push(view);
        }
    }

    fn watchers(&self, id: u32) -> usize {
        match self.entries.get(id as usize) {
            Some(Some(entry)) => entry.watchers.len(),
            _ => 0,
        }
    }

    fn unwatch(&mut self, id: u32, view: EntityId) {
        if let Some(Some(entry)) = self.entries.get_mut(id as usize) {
            entry.watchers.retain(|w| *w != view);
        }
    }

    /// Takes the dirty sources and fills `self.views` with the views to
    /// notify. Returns whether anything was dirty or pending.
    fn collect(&mut self, now: Duration) -> bool {
        self.stats.frames += 1;
        self.views.clear();
        let any = self.any.swap(false, Ordering::AcqRel);
        if !any && self.pending.is_empty() {
            return false;
        }
        self.stats.dirty_frames += 1;
        self.dirty.clear();
        if any {
            for (p, page) in self.pages.iter().enumerate() {
                let dirty = &mut self.dirty;
                page.take(|i| dirty.push(u32::try_from(p * PAGE + i).unwrap_or(u32::MAX)));
            }
        }
        self.dirty.append(&mut self.pending);
        self.dirty.sort_unstable();
        self.dirty.dedup();
        self.pending_next.clear();
        for &id in &self.dirty {
            let Some(Some(entry)) = self.entries.get_mut(id as usize) else {
                continue;
            };
            if let Some((pulse, clock)) = entry.pulse.as_mut() {
                clock.hold = Duration::from_nanos(pulse.hold_nanos.load(Ordering::Relaxed));
                let (events, held) = pulse.shared.take();
                let (frame, again) = clock.advance(events, held, now);
                if again {
                    self.pending_next.push(id);
                }
                if frame == pulse.shared.frame() {
                    continue;
                }
                pulse.shared.set_frame(frame);
            }
            self.stats.sources_published += 1;
            self.views.extend_from_slice(&entry.watchers);
        }
        std::mem::swap(&mut self.pending, &mut self.pending_next);
        self.views.sort_unstable();
        self.views.dedup();
        self.stats.views_notified += self.views.len() as u64;
        true
    }
}

/// Time since the registry first asked (the executor's clock, so tests can
/// advance it).
fn clock(cx: &mut App) -> Duration {
    let at = cx.background_executor().now();
    let shared = live_registry(cx);
    let mut registry = shared.borrow_mut();
    let epoch = *registry.epoch.get_or_insert(at);
    at.saturating_duration_since(epoch)
}

/// The app's publisher of live values. All functions are UI-thread.
///
/// Attached to a window ([`LivePublisher::attach`]), it runs at the start of
/// every display frame while sources are changing (one atomic load when
/// nothing changed) and notifies the views watching dirty sources, so they
/// draw in that frame. After `linger` without changes it goes idle and the
/// window sleeps; a write is then found by the idle poll or a
/// [`LiveWaker::wake`]. Without an attached window, call
/// [`LivePublisher::publish`].
pub struct LivePublisher;

impl LivePublisher {
    /// Publishes from `window`'s frames. Idempotent; attaching another window
    /// moves the publisher there.
    pub fn attach(window: &mut Window, cx: &mut App) {
        let handle = window.window_handle();
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        if registry.window == Some(handle) {
            return;
        }
        registry.window = Some(handle);
        registry.hot = true;
        let spawned = registry.task.is_some();
        let signal = registry.signal.clone();
        drop(registry);
        let observer = window.observe_frames(|_, cx| Self::frame(cx));
        let window_id = handle.window_id();
        let closed = cx.on_window_closed(move |cx, closed| {
            let shared = live_registry(cx);
            let mut registry = shared.borrow_mut();
            if closed == window_id && registry.window.map(|w| w.window_id()) == Some(window_id) {
                registry.window = None;
                registry.hot = false;
                registry.observer = None;
            }
        });
        let task = (!spawned).then(|| {
            cx.spawn(async move |cx| {
                loop {
                    let (hot, poll) = cx.update(|cx| {
                        let shared = live_registry(cx);
                        let r = shared.borrow_mut();
                        (r.hot, r.idle_poll)
                    });
                    let mut timer = match (hot, poll) {
                        (false, Some(period)) => Some(cx.background_executor().timer(period)),
                        _ => None,
                    };
                    std::future::poll_fn(|task_cx| {
                        if signal.poll(task_cx).is_ready() {
                            return Poll::Ready(());
                        }
                        match timer.as_mut() {
                            Some(t) => std::pin::Pin::new(t).poll(task_cx),
                            None => Poll::Pending,
                        }
                    })
                    .await;
                    cx.update(Self::wake_if_dirty);
                }
            })
        });
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        registry.observer = Some(observer);
        registry.closed = Some(closed);
        if let Some(task) = task {
            registry.task = Some(task);
        }
    }

    /// Attaches to `window` unless the publisher already publishes from a
    /// window: what GUIraffe's live readers call when they paint, so an app
    /// never attaches by hand. Cheap after the first call (one global lookup).
    pub fn ensure_attached(window: &mut Window, cx: &mut App) {
        // A read-only lookup: a mutable one would queue a global-change effect every paint.
        if cx
            .try_global::<LiveRegistry>()
            .is_some_and(|r| r.0.borrow().window.is_some())
        {
            return;
        }
        Self::attach(window, cx);
    }

    /// Whether the publisher publishes from a window's frames.
    pub fn is_attached(cx: &mut App) -> bool {
        cx.try_global::<LiveRegistry>()
            .is_some_and(|r| r.0.borrow().window.is_some())
    }

    /// Requests frames if a source is dirty while the publisher is idle.
    fn wake_if_dirty(cx: &mut App) {
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        if registry.hot || !registry.any.load(Ordering::Acquire) {
            return;
        }
        let Some(window) = registry.window else {
            return;
        };
        registry.hot = true;
        drop(registry);
        let woke = window.update(cx, |_, window, _| window.request_frames());
        if woke.is_err() {
            let shared = live_registry(cx);
            let mut registry = shared.borrow_mut();
            registry.hot = false;
            registry.window = None;
            registry.observer = None;
        }
    }

    /// One frame: publish, then stay hot while sources changed within
    /// `linger`.
    fn frame(cx: &mut App) -> FrameDemand {
        Self::publish(cx);
        let now = clock(cx);
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        if !registry.pending.is_empty()
            || now.saturating_sub(registry.last_active) < registry.linger
        {
            return FrameDemand::Continue;
        }
        registry.hot = false;
        // Re-arm the idle poll.
        registry.signal.wake();
        FrameDemand::Idle
    }

    /// Notifies the views watching every dirty source now; returns how many
    /// views were notified. Frame-driven publishing calls this each frame;
    /// tests and hosts that want manual control call it themselves.
    pub fn publish(cx: &mut App) -> usize {
        let now = clock(cx);
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        if !registry.collect(now) {
            return 0;
        }
        registry.last_active = now;
        let views = std::mem::take(&mut registry.views);
        drop(registry);
        for view in &views {
            cx.notify(*view);
        }
        let count = views.len();
        live_registry(cx).borrow_mut().views = views;
        count
    }

    /// A handle a non-real-time thread uses to wake an idle publisher.
    pub fn waker(cx: &mut App) -> LiveWaker {
        LiveWaker {
            signal: live_registry(cx).borrow_mut().signal.clone(),
        }
    }

    /// How long the publisher stays hot after the last change (default 1 s).
    pub fn set_linger(linger: Duration, cx: &mut App) {
        live_registry(cx).borrow_mut().linger = linger;
    }

    /// The idle poll period (default 50 ms); `None` relies on frames drawn for
    /// other reasons and [`LiveWaker::wake`].
    pub fn set_idle_poll(period: Option<Duration>, cx: &mut App) {
        let shared = live_registry(cx);
        let mut registry = shared.borrow_mut();
        registry.idle_poll = period;
        registry.signal.wake();
    }

    /// Whether the publisher is running every frame.
    pub fn is_hot(cx: &mut App) -> bool {
        live_registry(cx).borrow_mut().hot
    }

    /// Counters since the app started.
    pub fn stats(cx: &mut App) -> PublishStats {
        live_registry(cx).borrow_mut().stats
    }
}
