//! Scope: an oscilloscope over [`LiveRing`]s of samples (one per channel), reduced to a min/max
//! band per pixel column, repainted per frame without rebuilding its plot.
//!
//! The engine pushes samples into the rings from any one producer thread, the audio callback
//! included; GUIraffe's live publisher repaints the trace once per frame in which they
//! changed. Only the trace view repaints: the graticule (a [`PlotSurface`] with a [`ScopeGrid`] layer), the control and the
//! host's views are not rendered again. Dense windows (thousands of samples per frame) draw one
//! band per column ([`min_max_columns`]); a window narrower than the plot draws a line.
//!
//! ```ignore
//! let left = LiveRing::new(8192, cx);
//! let right = LiveRing::new(8192, cx);
//! let scope = Scope::new(&[left.clone(), right.clone()], ScopeOptions::default().channels(2).window(4096), cx);
//! // every audio block, on the audio thread:
//! left.push_slice(&block_left);
//! right.push_slice(&block_right);
//! ```
//!
//! A click freezes and unfreezes the trace, as does the `toggle` bus action once the scope is
//! registered ([`Scope::register`]). [`ScopeLayer`] draws the same trace as a plain
//! [`Layer`] for a host composing its own plot, at the cost of rebuilding it per frame.

use crate::{
    Axis,
    plot::{Ink, Layer, PlotContext, PlotSurface, Primitive},
};
use guiraffe_core::live::{LivePublisher, LiveRing};
use guiraffe_core::{
    FillPaint, GuiraffeTheme, Size, SurfaceKind,
    protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlId, ControlSnapshot,
        Drive, Observe, Source, names,
    },
    widget_value::Value,
};
use guiraffe_gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
    point, prelude::FluentBuilder, px, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Where the shown window starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trigger {
    /// The newest samples, wherever they fall.
    #[default]
    Free,
    /// The latest rising zero crossing of the first channel that still leaves a full window, so
    /// a periodic signal stands still. Free-runs when there is none.
    RisingZero,
}

/// The index the shown window of `window` samples starts at.
pub fn trigger_start(samples: &[f32], window: usize, trigger: Trigger) -> usize {
    let last = samples.len().saturating_sub(window);
    match trigger {
        Trigger::Free => last,
        Trigger::RisingZero => (1..=last)
            .rev()
            .find(|&i| {
                matches!(
                    (samples.get(i - 1), samples.get(i)),
                    (Some(a), Some(b)) if *a < 0.0 && *b >= 0.0
                )
            })
            .unwrap_or(last),
    }
}

/// Reduce `samples` to `min(columns, out.len())` columns and return that count.
///
/// With at least one sample per column, each column holds the exact minimum and maximum of its
/// share of the samples (column `c` covers `c·n/columns .. (c+1)·n/columns`). With fewer
/// samples than columns, each column holds the signal at its centre, linearly interpolated
/// between the neighbouring samples, as `(v, v)`: a line. NaN samples are skipped; a column with
/// no finite sample (or an empty buffer) is `(NaN, NaN)`, a gap.
pub fn min_max_columns(samples: &[f32], columns: usize, out: &mut [(f32, f32)]) -> usize {
    let columns = columns.min(out.len());
    let out = out.get_mut(..columns).unwrap_or_default();
    let n = samples.len();
    if n == 0 {
        out.fill((f32::NAN, f32::NAN));
    } else if n >= columns {
        for (c, slot) in out.iter_mut().enumerate() {
            let share = samples
                .get(c * n / columns..(c + 1) * n / columns)
                .unwrap_or_default();
            let (lo, hi) = share
                .iter()
                .filter(|v| !v.is_nan())
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(*v), hi.max(*v))
                });
            *slot = if lo <= hi {
                (lo, hi)
            } else {
                (f32::NAN, f32::NAN)
            };
        }
    } else {
        let last = (n - 1) as f64;
        for (c, slot) in out.iter_mut().enumerate() {
            let at = ((c as f64 + 0.5) * n as f64 / columns as f64 - 0.5).clamp(0.0, last);
            let i = at.floor() as usize;
            let t = (at - i as f64) as f32;
            let a = samples.get(i).copied().unwrap_or(f32::NAN);
            let v = if t == 0.0 {
                a
            } else {
                let b = samples.get(i + 1).copied().unwrap_or(a);
                a + (b - a) * t
            };
            *slot = (v, v);
        }
    }
    columns
}

/// Join neighbouring columns: a column wholly above or below the one before it reaches back to
/// it, so the trace is continuous. Gaps (`NaN`) stay gaps.
pub fn bridge_columns(columns: &mut [(f32, f32)]) {
    let mut prev: Option<(f32, f32)> = None;
    for column in columns.iter_mut() {
        let original = *column;
        if original.0.is_nan() || original.1.is_nan() {
            prev = None;
            continue;
        }
        if let Some((lo, hi)) = prev {
            column.0 = column.0.min(hi);
            column.1 = column.1.max(lo);
        }
        prev = Some(original);
    }
}

/// How a scope looks and reads its buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopeOptions {
    /// Lanes drawn, one per buffer channel from the first (clamped to the buffer's channels).
    pub channels: usize,
    /// Samples shown across the width. Give the buffer about twice this, so the trigger finds a
    /// crossing that still leaves a full window.
    pub window: usize,
    pub trigger: Trigger,
    /// The values at the bottom and top of each lane; samples outside are clamped.
    pub range: (f32, f32),
    /// Vertical graticule divisions across the width (0 for none).
    pub divisions: usize,
    /// The trace's ink, resolved against the surface (the theme's primary colour by default).
    pub ink: Ink,
    /// The surface the scope sits on: its well, and what inks are resolved against.
    pub surface: SurfaceKind,
    /// Paint the well (on by default). Off: the host paints what is behind the scope.
    pub background: bool,
}

impl Default for ScopeOptions {
    fn default() -> Self {
        Self {
            channels: 1,
            window: 1024,
            trigger: Trigger::Free,
            range: (-1.0, 1.0),
            divisions: 8,
            ink: Ink::Accent,
            surface: SurfaceKind::Sunken,
            background: true,
        }
    }
}

impl ScopeOptions {
    pub fn channels(mut self, channels: usize) -> Self {
        self.channels = channels;
        self
    }
    pub fn window(mut self, samples: usize) -> Self {
        self.window = samples;
        self
    }
    pub fn trigger(mut self, trigger: Trigger) -> Self {
        self.trigger = trigger;
        self
    }
    pub fn range(mut self, lo: f32, hi: f32) -> Self {
        self.range = (lo, hi);
        self
    }
    pub fn ink(mut self, ink: Ink) -> Self {
        self.ink = ink;
        self
    }
    pub fn surface(mut self, surface: SurfaceKind) -> Self {
        self.surface = surface;
        self
    }
    pub fn background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }

    /// The options with bad values clamped (a window of at least 1 sample, a non-empty
    /// range, 1 to 16 channels).
    pub fn sanitized(mut self) -> Self {
        let (lo, hi) = self.range;
        let valid = lo.is_finite() && hi.is_finite() && hi > lo;
        debug_assert!(valid && self.window > 0, "bad scope options: {self:?}");
        if !valid {
            self.range = (-1.0, 1.0);
        }
        self.window = self.window.max(1);
        self.channels = self.channels.clamp(1, 16);
        self
    }

    /// The `y` of `value` within lane `lane` of `lanes`, in a plot `height` tall.
    pub fn lane_y(&self, value: f32, lane: usize, lanes: usize, height: f32) -> f32 {
        let (lo, hi) = self.range;
        let h = height / lanes.max(1) as f32;
        let t = ((hi - value) / (hi - lo)).clamp(0.0, 1.0);
        let t = if t.is_nan() { 0.5 } else { t };
        lane as f32 * h + t * h
    }
}

/// A scope's working storage, reused frame to frame: the captured window of each channel and
/// its columns. Allocates only when the buffer, channel count or width grows.
#[derive(Debug, Default)]
pub struct ScopeColumns {
    window: Vec<f32>,
    capacity: usize,
    lanes: usize,
    /// The shown samples: `start..end` of each captured channel.
    shown: (usize, usize),
    columns: Vec<(f32, f32)>,
    width: usize,
    /// One lane's latest samples, reused.
    scratch: Vec<f32>,
}

impl ScopeColumns {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reduce the channels' rings to `width` columns per lane (the first
    /// `options.channels` of them). With `capture` off, the last captured window is reduced
    /// again (a frozen scope that was resized).
    pub fn update(
        &mut self,
        channels: &[LiveRing<f32>],
        options: &ScopeOptions,
        width: usize,
        capture: bool,
    ) {
        let lanes = options.channels.clamp(1, channels.len().max(1));
        let capacity = channels.iter().map(LiveRing::capacity).min().unwrap_or(0);
        self.update_with(
            lanes,
            capacity,
            options,
            width,
            capture,
            |lane, out| match channels.get(lane) {
                Some(ring) => ring.latest_into(capacity, out),
                None => out.clear(),
            },
        );
    }

    /// [`ScopeColumns::update`] over any source: `read(lane, out)` fills `out` with up to
    /// `capacity` of the lane's latest samples, oldest first.
    pub fn update_with(
        &mut self,
        lanes: usize,
        capacity: usize,
        options: &ScopeOptions,
        width: usize,
        capture: bool,
        mut read: impl FnMut(usize, &mut Vec<f32>),
    ) {
        if capture || self.capacity == 0 {
            self.window.resize(lanes * capacity, 0.0);
            let mut held = 0;
            let mut scratch = std::mem::take(&mut self.scratch);
            // Room for a full ring up front, so a filling ring never regrows it.
            scratch.reserve(capacity.saturating_sub(scratch.len()));
            for (lane, window) in self.window.chunks_exact_mut(capacity.max(1)).enumerate() {
                read(lane, &mut scratch);
                let n = scratch.len().min(window.len());
                if let (Some(dst), Some(src)) = (window.get_mut(..n), scratch.get(..n)) {
                    dst.copy_from_slice(src);
                }
                held = if lane == 0 { n } else { held.min(n) };
            }
            self.scratch = scratch;
            let first = self.window.get(..held).unwrap_or_default();
            let start = trigger_start(first, options.window, options.trigger);
            self.shown = (start, (start + options.window).min(held));
            self.capacity = capacity;
            self.lanes = lanes;
        }
        self.width = width;
        self.columns
            .resize(self.lanes * width, (f32::NAN, f32::NAN));
        if width == 0 || self.capacity == 0 {
            return;
        }
        let (start, end) = self.shown;
        for (samples, out) in self
            .window
            .chunks_exact(self.capacity)
            .zip(self.columns.chunks_exact_mut(width))
        {
            min_max_columns(samples.get(start..end).unwrap_or_default(), width, out);
            bridge_columns(out);
        }
    }

    pub fn lanes(&self) -> usize {
        self.lanes
    }

    /// Lane `lane`'s columns as of the last update.
    pub fn lane(&self, lane: usize) -> &[(f32, f32)] {
        let w = self.width;
        self.columns
            .get(lane * w..(lane + 1) * w)
            .unwrap_or_default()
    }

    /// Each column of every lane as `(column, top, height)` in a plot `height` tall.
    fn runs(&self, options: &ScopeOptions, height: f32, mut emit: impl FnMut(usize, f32, f32)) {
        for lane in 0..self.lanes {
            for (c, (lo, hi)) in self.lane(lane).iter().enumerate() {
                if lo.is_nan() || hi.is_nan() {
                    continue;
                }
                let top = options.lane_y(*hi, lane, self.lanes, height);
                let bottom = options.lane_y(*lo, lane, self.lanes, height);
                emit(c, top, (bottom - top).max(1.0));
            }
        }
    }
}

/// The scope graticule: a centre line per lane, lane separators and vertical divisions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopeGrid {
    pub lanes: usize,
    pub options: ScopeOptions,
}

impl Layer for ScopeGrid {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        let (w, h) = (p.x.width, p.height);
        let lanes = self.lanes.max(1);
        for d in 1..self.options.divisions {
            let x = (w * d as f64 / self.options.divisions as f64).round();
            out.push(Primitive::Line {
                from: (x, 0.),
                to: (x, h),
                ink: Ink::Minor,
            });
        }
        let (lo, hi) = self.options.range;
        let centre = if lo < 0.0 && hi > 0.0 {
            0.0
        } else {
            (lo + hi) / 2.0
        };
        for lane in 0..lanes {
            let y = f64::from(self.options.lane_y(centre, lane, lanes, h as f32));
            out.push(Primitive::Line {
                from: (0., y),
                to: (w, y),
                ink: Ink::Border,
            });
            if lane > 0 {
                let y = (h * lane as f64 / lanes as f64).round();
                out.push(Primitive::Line {
                    from: (0., y),
                    to: (w, y),
                    ink: Ink::Minor,
                });
            }
        }
    }
}

/// The scope trace as a [`Layer`], for a host that composes its own [`PlotSurface`]: reads the
/// rings at prepaint and draws a band per column. The plot is rebuilt whenever it repaints;
/// [`Scope`] repaints the trace alone.
pub struct ScopeLayer {
    channels: Rc<[LiveRing<f32>]>,
    options: ScopeOptions,
    columns: RefCell<ScopeColumns>,
}

impl ScopeLayer {
    pub fn new(channels: &[LiveRing<f32>], options: ScopeOptions) -> Self {
        Self {
            channels: channels.into(),
            options: options.sanitized(),
            columns: RefCell::default(),
        }
    }
}

impl Layer for ScopeLayer {
    fn prepaint(&self, p: &PlotContext, out: &mut Vec<Primitive>) {
        let Ok(mut columns) = self.columns.try_borrow_mut() else {
            return;
        };
        let width = p.x.width.max(0.) as usize;
        columns.update(&self.channels, &self.options, width, true);
        let ink = self.options.ink;
        columns.runs(&self.options, p.height as f32, |c, top, height| {
            out.push(Primitive::Rect {
                x: c as f64,
                y: f64::from(top),
                w: 1.,
                h: f64::from(height),
                ink,
            })
        });
    }
}

/// Emitted when a user freezes or unfreezes the trace (a click or the `toggle` action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeEvent {
    Frozen { frozen: bool, source: Source },
}

/// What the trace view shares with its control.
struct TraceShared {
    options: Cell<ScopeOptions>,
    frozen: Cell<bool>,
    /// Renders of the trace view (diagnostics and render-count tests).
    renders: Cell<usize>,
}

/// The trace: the only part of a scope that renders per block.
struct ScopeTrace {
    channels: Rc<[LiveRing<f32>]>,
    shared: Rc<TraceShared>,
    columns: Rc<RefCell<ScopeColumns>>,
    /// The ink resolved for the theme last seen.
    color: Option<(GuiraffeTheme, Ink, Hsla)>,
}

impl Render for ScopeTrace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        LivePublisher::ensure_attached(window, cx);
        let shared = self.shared.clone();
        shared.renders.set(shared.renders.get() + 1);
        let options = shared.options.get();
        let theme = GuiraffeTheme::global(cx);
        let color = match &self.color {
            Some((seen, ink, color)) if seen == theme && *ink == options.ink => *color,
            _ => {
                let well = theme.surfaces().of(options.surface);
                let color = options.ink.resolve(theme, well).to_hsla();
                self.color = Some((theme.clone(), options.ink, color));
                color
            }
        };
        let channels = self.channels.clone();
        let columns = self.columns.clone();
        FillPaint::new(
            move |bounds: guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>,
                  window: &mut Window,
                  _: &mut App| {
                let Ok(mut columns) = columns.try_borrow_mut() else {
                    return;
                };
                let width = f32::from(bounds.size.width).max(0.0) as usize;
                columns.update(&channels, &options, width, !shared.frozen.get());
                let origin = bounds.origin;
                columns.runs(&options, f32::from(bounds.size.height), |c, top, height| {
                    window.paint_quad(guiraffe_gpui::fill(
                        guiraffe_gpui::Bounds::new(
                            point(origin.x + px(c as f32), origin.y + px(top)),
                            size(px(1.0), px(height)),
                        ),
                        color,
                    ));
                });
            },
        )
    }
}

/// An oscilloscope over one [`LiveRing`] of samples per channel. Renders once; its trace
/// repaints alone, once per frame in which a ring changed. Fills its parent.
pub struct Scope {
    channels: Rc<[LiveRing<f32>]>,
    shared: Rc<TraceShared>,
    columns: Rc<RefCell<ScopeColumns>>,
    trace: Entity<ScopeTrace>,
    id: Option<ControlId>,
}

impl EventEmitter<ScopeEvent> for Scope {}

impl Scope {
    /// A scope over `channels` (one ring per channel; give them equal capacities, about
    /// twice the window, and push the same number of samples to each).
    pub fn new(channels: &[LiveRing<f32>], options: ScopeOptions, cx: &mut App) -> Entity<Self> {
        let channels: Rc<[LiveRing<f32>]> = channels.into();
        cx.new(|cx| {
            let shared = Rc::new(TraceShared {
                options: Cell::new(options.sanitized()),
                frozen: Cell::new(false),
                renders: Cell::new(0),
            });
            let columns = Rc::new(RefCell::new(ScopeColumns::new()));
            let trace = cx.new(|_| ScopeTrace {
                channels: channels.clone(),
                shared: shared.clone(),
                columns: columns.clone(),
                color: None,
            });
            let trace_id = trace.entity_id();
            for ring in channels.iter() {
                ring.watch(trace_id, cx);
            }
            let rings = channels.clone();
            guiraffe_gpui::App::observe_release(cx, &trace, move |_, cx| {
                for ring in rings.iter() {
                    ring.unwatch(trace_id, cx);
                }
            })
            .detach();
            Self {
                channels,
                shared,
                columns,
                trace,
                id: None,
            }
        })
    }

    /// The channels' rings.
    pub fn channels(&self) -> &[LiveRing<f32>] {
        &self.channels
    }

    pub fn options(&self) -> ScopeOptions {
        self.shared.options.get()
    }

    pub fn frozen(&self) -> bool {
        self.shared.frozen.get()
    }

    /// The trace view's id: the view the rings repaint.
    pub fn trace_id(&self) -> EntityId {
        self.trace.entity_id()
    }

    /// Lane `lane`'s columns as of the last repaint, `(min, max)` each.
    pub fn columns<R>(&self, lane: usize, read: impl FnOnce(&[(f32, f32)]) -> R) -> Option<R> {
        let columns = self.columns.try_borrow().ok()?;
        Some(read(columns.lane(lane)))
    }

    /// Times the trace has rendered (render-count tests).
    pub fn trace_renders(&self) -> usize {
        self.shared.renders.get()
    }

    /// Host write: freeze or unfreeze, without an event. Needs no window.
    pub fn set_frozen(&mut self, frozen: bool, cx: &mut Context<Self>) {
        if self.shared.frozen.replace(frozen) != frozen {
            guiraffe_gpui::App::notify(cx, self.trace.entity_id());
        }
    }

    /// Host write: every option. Repaints the trace, and the graticule when it changed.
    pub fn set_options(&mut self, options: ScopeOptions, cx: &mut Context<Self>) {
        let options = options.sanitized();
        let old = self.shared.options.replace(options);
        if old == options {
            return;
        }
        guiraffe_gpui::App::notify(cx, self.trace.entity_id());
        if (
            old.channels,
            old.range,
            old.divisions,
            old.surface,
            old.background,
        ) != (
            options.channels,
            options.range,
            options.divisions,
            options.surface,
            options.background,
        ) {
            cx.notify();
        }
    }

    pub fn set_trigger(&mut self, trigger: Trigger, cx: &mut Context<Self>) {
        self.set_options(self.options().trigger(trigger), cx);
    }

    pub fn set_window(&mut self, samples: usize, cx: &mut Context<Self>) {
        self.set_options(self.options().window(samples), cx);
    }

    pub fn set_range(&mut self, lo: f32, hi: f32, cx: &mut Context<Self>) {
        self.set_options(self.options().range(lo, hi), cx);
    }

    /// User action: freeze or unfreeze, emitting [`ScopeEvent::Frozen`] tagged with the bus
    /// dispatch's source (`Host` outside one). Returns the new state.
    pub fn toggle_frozen(&mut self, cx: &mut Context<Self>) -> bool {
        let source = ActionBus::current_source(cx).unwrap_or(Source::Host);
        self.toggle_from(source, cx)
    }

    fn toggle_from(&mut self, source: Source, cx: &mut Context<Self>) -> bool {
        let frozen = !self.frozen();
        self.set_frozen(frozen, cx);
        cx.emit(ScopeEvent::Frozen { frozen, source });
        frozen
    }

    /// Register on the window's action bus at `path`: `toggle` (or `activate`) then freezes
    /// from shortcuts, scripts or MCP, and a click goes through the bus too.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register_in(path, view, "scope", Capabilities::TOGGLE, window, cx);
        view.update(cx, |s, _| s.id = Some(id));
        id
    }

    fn route_toggle(owner: &WeakEntity<Self>, source: Source, window: &mut Window, cx: &mut App) {
        let Some(scope) = owner.upgrade() else { return };
        match scope.read(cx).id {
            Some(id) => {
                ActionBus::dispatch_in(id, &toggle_action(), source, window, cx).ok();
            }
            None => {
                scope.update(cx, |s, cx| s.toggle_from(source, cx));
            }
        }
    }
}

fn toggle_action() -> Action {
    Action {
        name: SharedString::new_static(names::TOGGLE),
        payload: Value::Null,
    }
}

impl Observe for Scope {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot {
            checked: Some(self.frozen()),
            ..Default::default()
        }
    }
}

impl Drive for Scope {
    type Action = ();
    type Output = ();
    fn decode(action: &Action) -> Result<(), ActionError> {
        match action.name.as_ref() {
            names::TOGGLE | names::ACTIVATE => Ok(()),
            _ => Err(ActionError::Unsupported),
        }
    }
    fn apply(&mut self, (): (), cx: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
        self.toggle_frozen(cx);
        Ok(())
    }
}

impl Render for Scope {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.options();
        let theme = GuiraffeTheme::global(cx).clone();
        let well = theme.surfaces().of(options.surface).to_hsla();
        let mut plot = PlotSurface::new(Axis::new(0., 1., 1.));
        plot.surface = options.surface;
        plot.add_layer(ScopeGrid {
            lanes: options.channels.clamp(1, self.channels.len().max(1)),
            options,
        });
        let owner = cx.weak_entity();
        div()
            .id("scope")
            .debug_selector(|| "scope".into())
            .relative()
            .size_full()
            .cursor_pointer()
            .when(options.background, |d| {
                d.bg(well).rounded(px(Size::Sm.radius()))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                Scope::route_toggle(&owner, Source::Pointer, window, cx);
            })
            .child(plot.element(theme, false, 1., 0.))
            .child(self.trace.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(samples: &[f32], columns: usize) -> Vec<(f32, f32)> {
        let mut out = vec![(0.0, 0.0); columns];
        assert_eq!(min_max_columns(samples, columns, &mut out), columns);
        out
    }

    #[test]
    fn each_column_holds_the_exact_min_and_max_of_its_samples() {
        let samples = [0.1, -0.5, 0.9, 0.2, -0.3, -0.1, 0.4, 0.0, 0.7];
        // 9 samples over 3 columns: three each.
        assert_eq!(cols(&samples, 3), [(-0.5, 0.9), (-0.3, 0.2), (0.0, 0.7)]);
        // 9 over 2: 0..4 and 4..9.
        assert_eq!(cols(&samples, 2), [(-0.5, 0.9), (-0.3, 0.7)]);
        // One column covers everything.
        assert_eq!(cols(&samples, 1), [(-0.5, 0.9)]);
        // Columns are capped by the output.
        let mut short = [(0.0, 0.0); 2];
        assert_eq!(min_max_columns(&samples, 5, &mut short), 2);
    }

    #[test]
    fn fewer_samples_than_columns_interpolate_a_line() {
        let line = cols(&[0.0, 1.0], 4);
        // Column centres at sample positions -0.25, 0.25, 0.75, 1.25 (clamped).
        assert_eq!(line, [(0.0, 0.0), (0.25, 0.25), (0.75, 0.75), (1.0, 1.0)]);
        assert_eq!(cols(&[0.5], 3), [(0.5, 0.5); 3]);
    }

    #[test]
    fn an_empty_buffer_and_nan_samples_are_gaps() {
        assert!(cols(&[], 3).iter().all(|(a, b)| a.is_nan() && b.is_nan()));
        let nan = f32::NAN;
        let c = cols(&[nan, nan, 0.5, nan, -0.5, 0.25], 3);
        assert!(c[0].0.is_nan() && c[0].1.is_nan(), "all NaN: a gap");
        assert_eq!(c[1], (0.5, 0.5), "NaN skipped");
        assert_eq!(c[2], (-0.5, 0.25));
        // Infinities are values (clamped when drawn), not gaps.
        assert_eq!(cols(&[f32::INFINITY, 0.0], 1), [(0.0, f32::INFINITY)]);
    }

    #[test]
    fn bridged_columns_touch_their_neighbour_and_gaps_stay() {
        let mut c = [
            (0.0, 0.1),
            (0.5, 0.6),
            (-0.2, -0.1),
            (f32::NAN, f32::NAN),
            (0.9, 0.9),
        ];
        bridge_columns(&mut c);
        assert_eq!(c[0], (0.0, 0.1));
        assert_eq!(c[1], (0.1, 0.6), "reaches down to the previous top");
        assert_eq!(c[2], (-0.2, 0.5), "reaches up to the previous bottom");
        assert!(c[3].0.is_nan());
        assert_eq!(c[4], (0.9, 0.9), "no bridge across a gap");
    }

    #[test]
    fn the_trigger_finds_the_latest_rising_crossing_that_leaves_a_window() {
        let s = [0.5, -0.5, 0.5, -0.5, -0.2, 0.3, 0.6, 0.2, -0.1, 0.4];
        assert_eq!(trigger_start(&s, 4, Trigger::Free), 6);
        // Crossings at 2 and 5 (and 9, which leaves no window of 4).
        assert_eq!(trigger_start(&s, 4, Trigger::RisingZero), 5);
        assert_eq!(trigger_start(&s, 6, Trigger::RisingZero), 2);
        assert_eq!(
            trigger_start(&[0.1; 8], 4, Trigger::RisingZero),
            4,
            "free-runs"
        );
        assert_eq!(trigger_start(&s, 20, Trigger::RisingZero), 0);
    }

    #[test]
    fn scope_columns_follow_the_samples_and_freeze() {
        let mut lanes = [vec![0.1, 0.2, 0.3, 0.4], vec![-0.1, -0.2, -0.3, -0.4]];
        let options = ScopeOptions::default().channels(2).window(4);
        let mut columns = ScopeColumns::new();
        let read = |lanes: &[Vec<f32>; 2]| {
            let lanes = lanes.clone();
            move |lane: usize, out: &mut Vec<f32>| {
                out.clear();
                if let Some(l) = lanes.get(lane) {
                    let from = l.len().saturating_sub(8);
                    out.extend_from_slice(&l[from..]);
                }
            }
        };
        columns.update_with(2, 8, &options, 2, true, read(&lanes));
        assert_eq!(columns.lanes(), 2);
        assert_eq!(columns.lane(0), [(0.1, 0.2), (0.2, 0.4)]);
        assert_eq!(columns.lane(1), [(-0.2, -0.1), (-0.4, -0.2)]);
        lanes[0].push(0.9);
        lanes[1].push(0.9);
        // Frozen: a resize reduces the captured window again; new samples are ignored.
        columns.update_with(2, 8, &options, 1, false, read(&lanes));
        assert_eq!(columns.lane(0), [(0.1, 0.4)]);
        columns.update_with(2, 8, &options, 1, true, read(&lanes));
        assert_eq!(columns.lane(0), [(0.2, 0.9)]);
    }

    #[test]
    fn lanes_split_the_height_and_values_clamp() {
        let o = ScopeOptions::default();
        assert_eq!(o.lane_y(1.0, 0, 1, 100.), 0.0);
        assert_eq!(o.lane_y(0.0, 0, 1, 100.), 50.0);
        assert_eq!(o.lane_y(-4.0, 0, 1, 100.), 100.0);
        assert_eq!(o.lane_y(0.0, 1, 2, 100.), 75.0);
        let bad = ScopeOptions::default().range(1.0, 1.0);
        if !cfg!(debug_assertions) {
            assert_eq!(bad.sanitized().range, (-1.0, 1.0));
        }
    }
}
