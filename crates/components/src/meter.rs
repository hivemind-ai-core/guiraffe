//! Meter: level and gain-reduction meters, a composition of general level bars (#253).
//!
//! A meter channel is a [`LevelBar`](crate::LevelBar)-style bar: its peak, RMS, peak hold
//! and clip latch are a [`LevelReading`] drawn with the bar's general options
//! ([`MeterOptions::level_bar`]). What makes it a meter lives in this small layer above the
//! bar's value API: ballistics (decay and peak hold, pure functions of time in
//! [`ChannelState`], so they look the same at any frame rate) and the LUFS readout.
//!
//! A [`MeterBank`] is N meters painted by one view. Each meter's input is a
//! [`LiveCell<MeterLevels>`](guiraffe_core::live::LiveCell) the engine writes from any
//! thread, the audio callback included (atomic stores; no `cx`, no lock, no allocation).
//! The bank is built on the live blocks: its meters are painted by one
//! [`LiveLayer`](crate::LiveLayer) over the bank's element, which watches every cell. The
//! live publisher repaints that layer alone once per display frame in which a cell changed;
//! the bank's view, the scale, the LUFS readouts and the host are not rendered, and the
//! layer keeps animating a release on its own after the engine stops writing, then idles.
//!
//! ```ignore
//! // One meter is a bank of one.
//! let meter = MeterBank::new(1, MeterOptions::stereo(), cx);
//! let levels = meter.read(cx).level_cell(0)?;
//! // every audio block, on any thread:
//! levels.store(MeterLevels::stereo(Level::new(peak_l, rms_l), Level::new(peak_r, rms_r)));
//! ```
//!
//! Write with [`LiveCell::store`](guiraffe_core::live::LiveCell::store): every write is
//! fresh input to the ballistics, even a level equal to the last one. Without new writes
//! the peak falls.
//!
//! Ballistics ([`Ballistics`]) are time-based: an attack and a release rate
//! ([`Ballistics::with_times`]), a peak-hold tick with a hold time and decay
//! ([`Ballistics::with_hold`]) and the clip threshold. Without new input the bank asks for
//! its own frames while a release or hold tick moves, then goes idle
//! ([`MeterBank::is_animating`]). Each meter paints in a paint layer of its own, so a repaint
//! is patched into the last frame.
//!
//! Hovering a meter shows its value and peak in a tooltip that follows the value live
//! ([`MeterBank::set_readout`] sets the formatter or turns it off). The clip light emits
//! [`ClipLatched`] when it comes on and [`ClipReset`] when it is reset.
//!
//! The clip latch resets on a click in a meter's clip area (its top, or its right end when
//! horizontal), or with the `reset_clip` bus action once the bank is registered
//! ([`MeterBank::register`]), so shortcuts and scripts can reset it too.

use guiraffe_layout::{Decorate, Fused};

/// A meter's stable key in a [`MeterBank`] (a track id, say); see [`MeterBank::set_cells`].
pub type MeterKey = guiraffe_layout::FusedKey;
use std::{cell::Cell, rc::Rc};

use crate::level_bar::{
    LevelBarOptions, LevelColors, LevelReading, LevelScale, LevelZone, ScaleSide, paint_level_bar,
};
use crate::live_layer::LiveLayer;
use crate::live_readout::{LiveReadout, Probe};
use gpui_kit::{
    App, AppContext, Bounds, Context, Element, ElementId, Entity, EventEmitter, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Length, MouseButton, ParentElement, Pixels, Render,
    SharedString, Style, Styled, WeakEntity, Window, div, point, prelude::*, px, relative, size,
};
use guiraffe_core::{
    ColorName, GuiraffeTheme, Rgb,
    live::{LiveCell, LivePublisher, LiveValue},
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Source,
    },
    signal,
    widget_value::Value,
};

/// Decibels of a linear amplitude (`1.0` is 0 dBFS; silence is very low, never `-inf`).
pub fn db(amplitude: f32) -> f32 {
    20.0 * amplitude.abs().max(1e-9).log10()
}

/// One channel's input for a frame, in dBFS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
}

impl Level {
    pub const SILENT: Level = Level {
        peak: f32::NEG_INFINITY,
        rms: f32::NEG_INFINITY,
    };

    pub fn new(peak_db: f32, rms_db: f32) -> Self {
        Self {
            peak: peak_db,
            rms: rms_db,
        }
    }

    /// From linear amplitudes.
    pub fn linear(peak: f32, rms: f32) -> Self {
        Self::new(db(peak), db(rms))
    }
}

impl Default for Level {
    fn default() -> Self {
        Self::SILENT
    }
}

/// How the display follows the input: attack and release, peak hold and the clip threshold.
///
/// Every curve is a function of time anchored at the last input, so the display at time `t`
/// depends only on the inputs and `t`, never on the frame rate. Without new input the bar
/// releases on its own and, once it and the hold tick are at the floor, the meter goes idle
/// (no further frames).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ballistics {
    /// How fast the bar rises to a louder input, in dB per second. Infinite (the default)
    /// or not positive: at once.
    pub attack_db_per_s: f32,
    /// How fast the bar falls (releases), in dB per second.
    pub fall_db_per_s: f32,
    /// How long the peak-hold tick stays before it falls.
    pub hold_s: f32,
    /// How fast the tick falls once released, in dB per second.
    pub hold_fall_db_per_s: f32,
    /// A peak at or above this latches the clip indicator.
    pub clip_db: f32,
}

impl Default for Ballistics {
    fn default() -> Self {
        Self {
            attack_db_per_s: f32::INFINITY,
            fall_db_per_s: 24.0,
            hold_s: 1.5,
            hold_fall_db_per_s: 12.0,
            clip_db: 0.0,
        }
    }
}

impl Ballistics {
    /// The span [`Ballistics::with_times`] measures attack and release over, in dB.
    pub const TIME_SPAN_DB: f32 = 20.0;

    /// Attack and release as times: the seconds the bar takes to rise, and to fall,
    /// [`Ballistics::TIME_SPAN_DB`] (20 dB). A time of zero or less is instant.
    pub fn with_times(mut self, attack_s: f32, release_s: f32) -> Self {
        let rate = |s: f32| {
            if s > 0.0 {
                Self::TIME_SPAN_DB / s
            } else {
                f32::INFINITY
            }
        };
        self.attack_db_per_s = rate(attack_s);
        self.fall_db_per_s = rate(release_s);
        self
    }

    /// Peak hold: the tick stays `hold_s` seconds, then falls at `fall_db_per_s`.
    pub fn with_hold(mut self, hold_s: f32, fall_db_per_s: f32) -> Self {
        self.hold_s = hold_s;
        self.hold_fall_db_per_s = fall_db_per_s;
        self
    }

    /// The bar's ballistics as a [`signal::Ballistics`](guiraffe_core::signal::Ballistics).
    pub fn envelope(&self) -> signal::Ballistics {
        signal::Ballistics {
            attack_per_s: self.attack_db_per_s,
            release_per_s: self.fall_db_per_s,
        }
    }

    /// The tick's hold as a [`signal::PeakHold`](guiraffe_core::signal::PeakHold).
    pub fn peak_hold(&self) -> signal::PeakHold {
        signal::PeakHold::new(self.hold_s, self.hold_fall_db_per_s)
    }
}

/// A channel's displayed state, composed of the signal blocks: an
/// [`Envelope`](signal::Envelope) for the bar, a [`Held`](signal::Held) peak tick and a
/// [`ClipLatch`](signal::ClipLatch). The display at time `t` depends only on the inputs and
/// `t`, never on how often it was sampled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelState {
    bar: signal::Envelope,
    held: signal::Held,
    clip: signal::ClipLatch,
    pub rms: f32,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            bar: signal::Envelope::default(),
            held: signal::Held::default(),
            clip: signal::ClipLatch::new(0.0),
            rms: f32::NEG_INFINITY,
        }
    }
}

impl ChannelState {
    /// The displayed bar at time `now` (seconds), before any new input.
    pub fn peak_at(&self, now: f64, b: &Ballistics) -> f32 {
        self.bar.value(now, &b.envelope())
    }

    /// The peak-hold tick at time `now`: held for `hold_s`, then falling, never under the bar.
    pub fn hold_at(&self, now: f64, b: &Ballistics) -> f32 {
        self.held
            .value(now, &b.peak_hold())
            .max(self.peak_at(now, b))
    }

    /// Take `input` at time `now`. Pure: returns the next state (see [`signal::Envelope::feed`];
    /// `floor` is the meter's rest level).
    pub fn advance(self, input: Level, now: f64, floor: f32, b: &Ballistics) -> Self {
        let mut next = self;
        next.bar = self.bar.feed(input.peak, now, floor, &b.envelope());
        next.held = self.held.feed(input.peak, now, &b.peak_hold());
        if !input.rms.is_nan() {
            next.rms = input.rms;
        }
        next.clip.threshold = b.clip_db;
        next.clip.feed(input.peak);
        next
    }

    /// Whether anything would still move at `now` without new input. False is idle.
    pub fn animating(&self, now: f64, floor: f32, b: &Ballistics) -> bool {
        !self.bar.settled(now, floor, &b.envelope())
            || !self.held.settled(now, floor, &b.peak_hold())
    }

    /// Whether the clip latch is lit.
    pub fn clipped(&self) -> bool {
        self.clip.is_lit()
    }

    pub fn reset_clip(&mut self) {
        self.clip.reset();
    }
}

/// Bar direction (meters default to [`Orientation::Vertical`]).
pub use guiraffe_core::Orientation;

/// What the bars show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MeterMode {
    /// Peak and RMS levels, filling from the bottom (left).
    Level,
    /// Gain reduction in dB, filling from the top (right) over `0..=range_db`.
    GainReduction { range_db: f32 },
}

/// Everything about a meter except its levels.
#[derive(Debug, Clone, PartialEq)]
pub struct MeterOptions {
    pub orientation: Orientation,
    /// 1 (mono) or 2 (a stereo pair).
    pub channels: usize,
    pub mode: MeterMode,
    /// The scale's bottom and top, in dBFS.
    pub floor_db: f32,
    pub ceiling_db: f32,
    /// Bands from the bottom up, in dB; levels above the last band use `clip_color`.
    pub zones: Vec<LevelZone>,
    pub clip_color: ColorName,
    /// The track behind the bars; `None` uses the theme's sunken surface.
    pub well: Option<Rgb>,
    pub ballistics: Ballistics,
    /// dB marks drawn beside the bars (empty: no scale).
    pub ticks: Vec<f32>,
    /// Draw the labels of `ticks` as a shared scale on this side of the meters (`None`: no
    /// scale). [`MeterBank::set_scale`] changes it later.
    pub scale: Option<ScaleSide>,
    /// Show a LUFS readout under (vertical) or beside (horizontal) each meter.
    pub lufs: bool,
    /// Bar thickness and length in pixels.
    pub thickness: f32,
    pub length: f32,
    /// Fill the parent along the bar instead of `length` (a track header, an inspector).
    /// Pure layout: the meter repaints at the laid-out size, the parent never re-renders.
    pub fill: bool,
}

impl Default for MeterOptions {
    fn default() -> Self {
        Self {
            orientation: Orientation::Vertical,
            channels: 1,
            mode: MeterMode::Level,
            floor_db: -60.0,
            ceiling_db: 6.0,
            zones: vec![
                LevelZone::new(-6.0, ColorName::Green),
                LevelZone::new(0.0, ColorName::Orange),
            ],
            clip_color: ColorName::Red,
            well: None,
            ballistics: Ballistics::default(),
            ticks: vec![0.0, -6.0, -12.0, -24.0, -48.0],
            scale: None,
            lufs: false,
            thickness: 10.0,
            length: 160.0,
            fill: false,
        }
    }
}

impl MeterOptions {
    pub fn stereo() -> Self {
        Self {
            channels: 2,
            ..Self::default()
        }
    }

    pub fn horizontal(mut self) -> Self {
        self.orientation = Orientation::Horizontal;
        self
    }

    pub fn gain_reduction(mut self, range_db: f32) -> Self {
        self.mode = MeterMode::GainReduction { range_db };
        self
    }

    /// Fill the parent along the bar (see [`MeterOptions::fill`]).
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Draw the tick scale on `side` (see [`MeterOptions::scale`]).
    pub fn with_scale(mut self, side: ScaleSide) -> Self {
        self.scale = Some(side);
        self
    }

    pub fn with_lufs(mut self) -> Self {
        self.lufs = true;
        self
    }

    /// `db` as a fraction of the scale, clamped to `0..=1`.
    pub fn unit(&self, db: f32) -> f32 {
        self.level_bar().unit(db)
    }

    /// The zone color for a level.
    pub fn zone(&self, db: f32) -> ColorName {
        self.level_bar().zone(db)
    }

    /// The general [`LevelBarOptions`] one channel of a meter is drawn with: its range and
    /// zones in dB, a translucent peak with the RMS solid inside it, a peak-hold marker and
    /// the clip latch. Gain reduction fills from the far end over `0..=range_db`.
    pub fn level_bar(&self) -> LevelBarOptions {
        let base = LevelBarOptions {
            orientation: self.orientation,
            well: self.well,
            track_alpha: 0.6,
            ticks: self.ticks.clone(),
            thickness: self.thickness,
            length: self.length,
            fill: self.fill,
            ..LevelBarOptions::default()
        };
        match self.mode {
            MeterMode::Level => LevelBarOptions {
                min: self.floor_db,
                max: self.ceiling_db,
                zones: self.zones.clone(),
                color: self.clip_color,
                value_alpha: 0.45,
                ..base
            },
            MeterMode::GainReduction { range_db } => LevelBarOptions {
                min: 0.0,
                max: range_db.max(0.1),
                from_end: true,
                color: ColorName::Orange,
                ..base
            },
        }
    }
}

/// A meter's input for a frame: one or two channels' levels and the gain reduction. A
/// [`LiveValue`] (three words): the engine writes it into the meter's
/// [`LiveCell<MeterLevels>`] from any thread, the audio callback included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterLevels {
    /// Channel 0 (left or mono) and channel 1 (right).
    pub channels: [Level; 2],
    /// Gain reduction in dB (positive), for [`MeterMode::GainReduction`].
    pub gain_reduction: f32,
}

impl Default for MeterLevels {
    fn default() -> Self {
        Self::SILENT
    }
}

impl MeterLevels {
    pub const SILENT: MeterLevels = MeterLevels {
        channels: [Level::SILENT; 2],
        gain_reduction: 0.0,
    };

    pub fn mono(level: Level) -> Self {
        Self {
            channels: [level, Level::SILENT],
            gain_reduction: 0.0,
        }
    }

    pub fn stereo(left: Level, right: Level) -> Self {
        Self {
            channels: [left, right],
            gain_reduction: 0.0,
        }
    }

    /// Gain reduction alone, in dB.
    pub fn gain_reduction(db: f32) -> Self {
        Self {
            gain_reduction: db,
            ..Self::SILENT
        }
    }
}

impl LiveValue for MeterLevels {
    const WORDS: usize = 3;
    fn encode(self, out: &mut [u64]) {
        let [l, r] = self.channels;
        [l.peak, l.rms, r.peak, r.rms, self.gain_reduction].encode(out);
    }
    fn decode(words: &[u64]) -> Self {
        let [lp, lr, rp, rr, gr] = <[f32; 5]>::decode(words);
        Self {
            channels: [Level::new(lp, lr), Level::new(rp, rr)],
            gain_reduction: gr,
        }
    }
}

/// Emitted when the clip latch is reset (by a click or the `reset_clip` action).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipReset;

/// Emitted when meter `key`'s clip latch lights (on the repaint that takes the input).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipLatched {
    pub key: MeterKey,
}

/// What a meter's hover readout shows: its levels as displayed at the last repaint, in dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterReadout {
    pub key: MeterKey,
    /// 1 or 2; only the first `channels` entries of each array mean anything.
    pub channels: usize,
    pub mode: MeterMode,
    /// The bar per channel, after ballistics (in [`MeterMode::GainReduction`], the gain
    /// reduction in `level[0]`).
    pub level: [f32; 2],
    pub rms: [f32; 2],
    /// The peak-hold tick per channel.
    pub peak: [f32; 2],
    pub clipped: bool,
}

impl MeterReadout {
    /// The readout at 0.1 dB: the formatter runs only when this changes.
    fn quantised(mut self) -> Self {
        let q = |v: &mut f32| {
            *v = if v.is_finite() {
                (*v * 10.0).round() / 10.0
            } else {
                f32::NEG_INFINITY
            }
        };
        for v in self
            .level
            .iter_mut()
            .chain(self.rms.iter_mut())
            .chain(self.peak.iter_mut())
        {
            q(v);
        }
        self
    }

    fn from_frame(key: MeterKey, mode: MeterMode, frame: &Frame) -> Self {
        let r = &frame.readings;
        let or_silent = |v: Option<f32>| v.unwrap_or(f32::NEG_INFINITY);
        Self {
            key,
            channels: frame.channels,
            mode,
            level: [r[0].value, r[1].value],
            rms: [or_silent(r[0].secondary), or_silent(r[1].secondary)],
            peak: [or_silent(r[0].marker), or_silent(r[1].marker)],
            clipped: r[0].latched,
        }
    }
}

/// Formats a [`MeterReadout`] for the hover tooltip ([`MeterBank::set_readout`]). It runs
/// only when the readout changes at 0.1 dB, not every frame.
pub type ReadoutFormat = Rc<dyn Fn(&MeterReadout) -> SharedString>;

/// The hovered meter's readout from the bank's last frames.
fn hovered_readout(
    shared: &BankShared,
    frames: &std::cell::RefCell<Vec<Frame>>,
) -> Option<MeterReadout> {
    let (key, _) = shared.hover.get()?;
    let index = shared.index_of(key)?;
    let frames = frames.borrow();
    Some(MeterReadout::from_frame(
        key,
        shared.options.mode,
        frames.get(index)?,
    ))
}

/// The readout's formatter, reading the bank's current [`ReadoutFormat`].
fn readout_format(
    format: Rc<std::cell::RefCell<Option<ReadoutFormat>>>,
) -> impl Fn(&Option<MeterReadout>) -> SharedString + 'static {
    move |r| match (r, format.borrow().as_ref()) {
        (Some(r), Some(f)) => f(r),
        _ => SharedString::default(),
    }
}

/// A dB value for a readout: one decimal, `-inf` for silence.
pub fn readout_db(db: f32) -> String {
    if db.is_finite() && db > -200.0 {
        format!("{db:.1}")
    } else {
        "-inf".to_owned()
    }
}

/// The built-in readout: `-12.3 dB · peak -6.0` (mono), `L -12.3 R -10.1 dB · peak -6.0 /
/// -4.0` (stereo), `GR 4.0 dB` (gain reduction), with `· clip` while the latch is lit.
pub fn default_readout(r: &MeterReadout) -> SharedString {
    let clip = if r.clipped { " · clip" } else { "" };
    let text = match (r.mode, r.channels) {
        (MeterMode::GainReduction { .. }, _) => format!("GR {} dB", readout_db(r.level[0])),
        (MeterMode::Level, 2) => format!(
            "L {} R {} dB · peak {} / {}{clip}",
            readout_db(r.level[0]),
            readout_db(r.level[1]),
            readout_db(r.peak[0]),
            readout_db(r.peak[1]),
        ),
        (MeterMode::Level, _) => format!(
            "{} dB · peak {}{clip}",
            readout_db(r.level[0]),
            readout_db(r.peak[0]),
        ),
    };
    text.into()
}

/// The hovered meter and where the pointer entered it.
type Hover = Rc<Cell<Option<(MeterKey, gpui_kit::Point<Pixels>)>>>;

/// What the bank paints for one meter this frame (copied; no allocation).
#[derive(Clone, Copy)]
struct Frame {
    channels: usize,
    readings: [LevelReading; 2],
}

/// One meter of a bank: its cells and displayed state.
struct MeterSlot {
    levels: LiveCell<MeterLevels>,
    /// The LUFS cell and its readout, with [`MeterOptions::lufs`].
    lufs: Option<(LiveCell<Option<f32>>, Entity<LufsLabel>)>,
    states: [ChannelState; 2],
    /// The levels cell's version at the last render: a newer one is fresh input.
    seen: u64,
}

impl MeterSlot {
    /// A silent meter (the bank's layer watches its levels cell).
    fn new(options: &MeterOptions, cx: &mut App) -> Self {
        let levels = LiveCell::new(MeterLevels::SILENT, cx);
        let lufs = options.lufs.then(|| {
            let cell = LiveCell::new(None, cx);
            let label = cx.new(|_| LufsLabel {
                cell: cell.clone(),
                shown: Some(f32::NAN),
                text: SharedString::default(),
            });
            cell.watch(label.entity_id(), cx);
            (cell, label)
        });
        Self {
            seen: levels.version(),
            levels,
            lufs,
            states: [ChannelState::default(); 2],
        }
    }

    /// Stops repainting the bank's layer and the readout for this meter's cells.
    fn release(&self, layer: &LiveLayer, cx: &mut App) {
        layer.unwatch(&self.levels, cx);
        if let Some((cell, label)) = &self.lufs {
            cell.unwatch(label.entity_id(), cx);
        }
    }

    /// Take the meter's input at `now`: the frame to paint and whether a decay is still
    /// moving. A write since the last render is fresh input; without one the peak falls and
    /// the RMS stays (a stale reading never latches the clip again).
    fn advance(&mut self, options: &MeterOptions, now: f64) -> (Frame, bool) {
        let version = self.levels.version();
        let fresh = version != self.seen;
        self.seen = version;
        let input = self.levels.get();
        advance(input, fresh, &mut self.states, options, now)
    }
}

/// [`MeterSlot::advance`]'s pure part.
fn advance(
    input: MeterLevels,
    fresh: bool,
    states: &mut [ChannelState; 2],
    options: &MeterOptions,
    now: f64,
) -> (Frame, bool) {
    let b = options.ballistics;
    let channels = options.channels.clamp(1, 2);
    let mut frame = Frame {
        channels,
        readings: [LevelReading::default(); 2],
    };
    let mut animating = false;
    let mut clipped = false;
    for (i, slot) in states.iter_mut().enumerate().take(channels) {
        let level = if fresh {
            input.channels[i]
        } else {
            Level::new(f32::NEG_INFINITY, f32::NAN)
        };
        let state = slot.advance(level, now, options.floor_db, &b);
        *slot = state;
        frame.readings[i] = LevelReading::new(state.peak_at(now, &b))
            .secondary(state.rms)
            .marker(state.hold_at(now, &b));
        clipped |= state.clipped();
        animating |= state.animating(now, options.floor_db, &b);
    }
    for reading in frame.readings.iter_mut().take(channels) {
        *reading = match options.mode {
            MeterMode::Level => reading.latched(clipped),
            MeterMode::GainReduction { .. } => LevelReading::new(input.gain_reduction),
        };
    }
    (frame, animating)
}

/// The gap between the two lanes of a stereo meter, in pixels.
const LANE_GAP: f32 = 2.0;

/// Paints one meter (its one or two lanes, each a level bar) into `bounds`.
fn paint_meter(
    bounds: Bounds<Pixels>,
    bar: &LevelBarOptions,
    colors: &LevelColors,
    frame: &Frame,
    window: &mut Window,
) {
    let vertical = bar.orientation == Orientation::Vertical;
    let lanes = frame.channels as f32;
    let across = f32::from(if vertical {
        bounds.size.width
    } else {
        bounds.size.height
    });
    let lane = (across - LANE_GAP * (lanes - 1.0)).max(1.0) / lanes;
    for (i, reading) in frame.readings.iter().enumerate().take(frame.channels) {
        let offset = i as f32 * (lane + LANE_GAP);
        let lane_bounds = if vertical {
            Bounds::new(
                bounds.origin + point(px(offset), px(0.)),
                size(px(lane), bounds.size.height),
            )
        } else {
            Bounds::new(
                bounds.origin + point(px(0.), px(offset)),
                size(bounds.size.width, px(lane)),
            )
        };
        paint_level_bar(lane_bounds, bar, colors, *reading, window);
    }
}

/// The LUFS readout: renders when its cell changes; reshapes its text only when the value
/// changes at 0.1 LU.
pub(crate) struct LufsLabel {
    cell: LiveCell<Option<f32>>,
    shown: Option<f32>,
    text: SharedString,
}

impl Render for LufsLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self
            .cell
            .get()
            .filter(|v| v.is_finite())
            .map(|l| (l * 10.0).round() / 10.0);
        if value != self.shown {
            self.shown = value;
            self.text = match value {
                Some(v) => format!("{v:.1} LUFS").into(),
                None => "— LUFS".into(),
            };
        }
        let theme = GuiraffeTheme::global(cx);
        div()
            .text_size(px(10.))
            .text_color(theme.surfaces().dimmed.to_hsla())
            .child(self.text.clone())
    }
}

/// The erased `reset_clip` action.
pub fn reset_clip_action() -> Action {
    Action {
        name: SharedString::new_static(RESET_CLIP),
        payload: Value::Null,
    }
}

/// The bus action that resets a meter's clip latch.
pub const RESET_CLIP: &str = "reset_clip";

/// The gap between a bank's meters drawn side by side, in pixels.
const BANK_GAP: f32 = 6.0;

/// A bank's state: its options, meters and placement.
struct BankShared {
    options: Rc<MeterOptions>,
    /// The options each channel's bar is drawn with.
    bar: Rc<LevelBarOptions>,
    /// The meters' keys, in order; `slots` follows it.
    keys: std::cell::RefCell<Vec<MeterKey>>,
    slots: std::cell::RefCell<Vec<MeterSlot>>,
    /// Set once the host takes the bank's cells ([`MeterBank::cells`]): the bars then paint
    /// each meter where its cell was drawn instead of side by side.
    placed: std::cell::RefCell<Option<Fused>>,
    /// Time zero for the ballistics.
    epoch: std::time::Instant,
    /// The meter under the pointer, set by the bank's and the cells' mouse listeners.
    hover: Hover,
}

impl BankShared {
    /// The position of meter `key`.
    fn index_of(&self, key: MeterKey) -> Option<usize> {
        self.keys.borrow().iter().position(|k| *k == key)
    }

    fn len(&self) -> usize {
        self.keys.borrow().len()
    }

    /// One meter's thickness across: its lanes and the gap between them.
    fn width(&self) -> f32 {
        let lanes = self.options.channels.clamp(1, 2) as f32;
        self.options.thickness * lanes + LANE_GAP * (lanes - 1.0)
    }
}

/// Level or gain-reduction meters (each mono or a stereo pair) drawn with one
/// [`MeterOptions`]: N level bars in one keyed view. A single meter is a bank of one
/// (`MeterBank::new(1, options, cx)`).
///
/// Each meter reads a [`LiveCell<MeterLevels>`] ([`MeterBank::level_cell`]) written from
/// any thread. The bank's one live layer watches every cell, so any number of writes in a
/// frame repaint that layer once, whatever N is; neither the bank's view nor its host renders. Meters sit
/// side by side, or each in a container of the host's own through [`MeterBank::cells`].
/// Options add a shared dB scale ([`MeterOptions::scale`], or [`MeterBank::set_scale`]) and
/// a LUFS readout under each meter ([`MeterOptions::lufs`], fed by
/// [`MeterBank::lufs_cell`]); both are views of their own that the bank places and never
/// renders again.
pub struct MeterBank {
    shared: Rc<BankShared>,
    /// Reused every paint: no allocation per frame.
    frames: Rc<std::cell::RefCell<Vec<Frame>>>,
    /// The one live layer that advances and paints every meter: a level write repaints it
    /// alone (not this view, not the host).
    layer: LiveLayer,
    /// Where the bars were last painted (side by side), for tests and hosts.
    bars_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    id: Option<ControlId>,
    /// Repaints the bars when a placed cell moves or goes away.
    _watch: Option<gpui_kit::Task<()>>,
    /// The shared scale view, made on first use ([`MeterBank::scale`]).
    scale: Option<Entity<LevelScale>>,
    /// Where the bank draws its scale beside its meters, if at all.
    scale_side: Option<ScaleSide>,
    /// The hover readout's formatter; `None` turns the readout off.
    readout: Rc<std::cell::RefCell<Option<ReadoutFormat>>>,
    /// The hover readout: a [`LiveReadout`] probing the hovered meter's displayed levels.
    tip: LiveReadout<Option<MeterReadout>>,
}

impl EventEmitter<ClipReset> for MeterBank {}
impl EventEmitter<ClipLatched> for MeterBank {}

impl MeterBank {
    /// `count` meters keyed `0..count`, drawn with `options`.
    pub fn new(count: usize, options: MeterOptions, cx: &mut App) -> Entity<Self> {
        Self::keyed(0..count as MeterKey, options, cx)
    }

    /// Meters with these keys (a track id each, say), in this order, drawn with `options`.
    /// A repeated key counts once.
    pub fn keyed(
        keys: impl IntoIterator<Item = MeterKey>,
        options: MeterOptions,
        cx: &mut App,
    ) -> Entity<Self> {
        let epoch = cx.background_executor().now();
        let mut unique: Vec<MeterKey> = Vec::new();
        for key in keys {
            if !unique.contains(&key) {
                unique.push(key);
            }
        }
        let count = unique.len();
        cx.new(|cx| {
            let scale_side = options.scale;
            let slots: Vec<MeterSlot> = (0..count).map(|_| MeterSlot::new(&options, cx)).collect();
            let shared = Rc::new(BankShared {
                bar: Rc::new(options.level_bar()),
                options: Rc::new(options),
                keys: std::cell::RefCell::new(unique),
                slots: std::cell::RefCell::new(slots),
                placed: std::cell::RefCell::new(None),
                epoch,
                hover: Rc::new(Cell::new(None)),
            });
            let frames = Rc::new(std::cell::RefCell::new(Vec::with_capacity(count)));
            let readout: Rc<std::cell::RefCell<Option<ReadoutFormat>>> =
                Rc::new(std::cell::RefCell::new(Some(Rc::new(default_readout))));
            let tip = {
                let (shared, frames) = (shared.clone(), frames.clone());
                LiveReadout::new(
                    move |_| Probe {
                        value: hovered_readout(&shared, &frames).map(MeterReadout::quantised),
                        moving: false,
                    },
                    readout_format(readout.clone()),
                    cx,
                )
            };
            let mut painter = BankPainter {
                shared: shared.clone(),
                frames: frames.clone(),
                colors: None,
                owner: cx.weak_entity(),
                tip: tip.clone(),
                readout: readout.clone(),
            };
            let layer = LiveLayer::new(move |f, window, cx| painter.paint(f, window, cx), cx);
            for slot in shared.slots.borrow().iter() {
                layer.watch_more(&slot.levels, cx);
            }
            Self {
                shared,
                frames,
                layer,
                bars_bounds: Rc::new(Cell::new(None)),
                id: None,
                _watch: None,
                scale: None,
                scale_side,
                readout,
                tip,
            }
        })
    }

    pub fn options(&self) -> &MeterOptions {
        &self.shared.options
    }

    /// The general bar options each meter channel is drawn with
    /// ([`MeterOptions::level_bar`]).
    pub fn level_bar(&self) -> &LevelBarOptions {
        &self.shared.bar
    }

    /// The meters' keys, in order.
    pub fn keys(&self) -> Vec<MeterKey> {
        self.shared.keys.borrow().clone()
    }

    /// Resizes the bank in place: the meters are now `keys`, in that order (a repeated key
    /// counts once). New keys get fresh meters; missing ones go away; survivors keep their
    /// cells, readouts, ballistics, peak hold and clip latch whatever their position. Only
    /// this view is drawn again: a placed bank's hosts place the new cells themselves, and
    /// a bank in a [`region`](guiraffe_layout::region) lays out inside it.
    pub fn set_cells(&mut self, keys: impl IntoIterator<Item = MeterKey>, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        let old_keys = shared.keys.borrow().clone();
        let mut keys_out: Vec<MeterKey> = Vec::with_capacity(old_keys.len());
        for key in keys {
            if !keys_out.contains(&key) {
                keys_out.push(key);
            }
        }
        if keys_out == old_keys {
            return;
        }
        let mut old: Vec<Option<MeterSlot>> = std::mem::take(&mut *shared.slots.borrow_mut())
            .into_iter()
            .map(Some)
            .collect();
        let mut slots = Vec::with_capacity(keys_out.len());
        for key in &keys_out {
            let survivor = old_keys
                .iter()
                .position(|k| k == key)
                .and_then(|i| old.get_mut(i)?.take());
            slots.push(survivor.unwrap_or_else(|| {
                let slot = MeterSlot::new(&shared.options, cx);
                self.layer.watch_more(&slot.levels, cx);
                slot
            }));
        }
        for gone in old.into_iter().flatten() {
            gone.release(&self.layer, cx);
        }
        if let Some(placed) = shared.placed.borrow().as_ref() {
            placed.set_keys(keys_out.iter().copied());
        }
        *shared.keys.borrow_mut() = keys_out;
        *shared.slots.borrow_mut() = slots;
        cx.notify();
    }

    /// Draw a shared dB scale (the labels of `options.ticks`) beside the bank's meters, on
    /// `side`, aligned with their length; `None` removes it. Starts as
    /// [`MeterOptions::scale`]. The scale is a view of its own ([`LevelScale`]): it renders
    /// once, and writing levels repaints the meters alone. A bank whose cells are placed
    /// ([`MeterBank::cells`]) draws nothing in its own place; its host puts
    /// [`MeterBank::scale`] where it wants it instead.
    pub fn set_scale(&mut self, side: Option<ScaleSide>, cx: &mut Context<Self>) {
        if self.scale_side != side {
            self.scale_side = side;
            cx.notify();
        }
    }

    /// The side the bank draws its scale on ([`MeterBank::set_scale`]).
    pub fn scale_side(&self) -> Option<ScaleSide> {
        self.scale_side
    }

    /// The bank's shared scale view, for a host to place (beside a row of placed cells, say).
    /// One view per bank, built once with the bank's options; cheap to call again.
    pub fn scale(view: &Entity<Self>, cx: &mut App) -> Entity<LevelScale> {
        view.update(cx, |bank, cx| bank.scale_view(cx))
    }

    fn scale_view(&mut self, cx: &mut App) -> Entity<LevelScale> {
        match &self.scale {
            Some(scale) => scale.clone(),
            None => {
                // The dB scale reads the level mapping, also beside gain-reduction bars.
                let options = MeterOptions {
                    mode: MeterMode::Level,
                    ..(*self.shared.options).clone()
                };
                let scale = LevelScale::shared(Rc::new(options.level_bar()), cx);
                self.scale = Some(scale.clone());
                scale
            }
        }
    }

    /// Meter `key`'s LUFS readout, for a host that places cells ([`MeterBank::cells`]) to
    /// put beside its cell; `None` without [`MeterOptions::lufs`]. It renders only when its
    /// cell ([`MeterBank::lufs_cell`]) changes.
    pub fn lufs_readout(&self, key: MeterKey) -> Option<gpui_kit::AnyView> {
        let index = self.shared.index_of(key)?;
        let slots = self.shared.slots.borrow();
        let (_, label) = slots.get(index)?.lufs.as_ref()?;
        Some(label.clone().into())
    }

    /// The bank's cells, to place one by one in the host's own containers (a mixer strip, a
    /// track header row): [`MeterCells::cell`] is a plain element the host puts anywhere.
    /// The bank still does all the per-frame work: a level write repaints the bank's one
    /// view, which paints every cell where it was last drawn, and the hosts holding the
    /// cells are not rendered again.
    ///
    /// Once the cells are taken the bank draws nothing in its own place (its host places the
    /// scale and any [`MeterBank::lufs_readout`]): render the bank's view after the hosts (a
    /// later sibling, so its meters paint over their backgrounds) and where no ancestor clips
    /// it; each cell is clipped as its host clips it. When a host moves a cell (scrolls,
    /// resizes), an idle bank repaints it on the next frame; a fed bank paints it in place
    /// on the same frame. A cell the host stops drawing disappears.
    pub fn cells(view: &Entity<Self>, cx: &mut App) -> MeterCells {
        view.update(cx, |bank, cx| {
            let existing = bank.shared.placed.borrow().clone();
            let placed = match existing {
                Some(placed) => placed,
                None => {
                    let placed = Fused::keyed(bank.shared.keys.borrow().iter().copied());
                    bank._watch = Some(placed.watch(cx));
                    *bank.shared.placed.borrow_mut() = Some(placed.clone());
                    cx.notify();
                    placed
                }
            };
            MeterCells {
                placed,
                options: bank.shared.options.clone(),
                width: bank.shared.width(),
                owner: cx.weak_entity(),
                hover: bank.shared.hover.clone(),
            }
        })
    }

    /// Where meter `key`'s cell was last drawn (window coordinates), if it is placed.
    pub fn cell_bounds(&self, key: MeterKey) -> Option<Bounds<Pixels>> {
        let placed = self.shared.placed.borrow();
        placed.as_ref()?.place(key).map(|p| p.bounds)
    }

    /// Where the meters were last painted side by side (window coordinates); `None` before
    /// the first paint or once the cells are placed ([`MeterBank::cell_bounds`]).
    pub fn bars_bounds(&self) -> Option<Bounds<Pixels>> {
        if self.shared.placed.borrow().is_some() {
            return None;
        }
        self.bars_bounds.get()
    }

    /// Meter `key`'s input: write [`MeterLevels`] into it from any thread
    /// ([`LiveCell::store`] every block). It stays meter `key`'s across
    /// [`MeterBank::set_cells`].
    pub fn level_cell(&self, key: MeterKey) -> Option<LiveCell<MeterLevels>> {
        let index = self.shared.index_of(key)?;
        Some(self.shared.slots.borrow().get(index)?.levels.clone())
    }

    /// Every meter's input, in order.
    pub fn level_cells(view: &Entity<Self>, cx: &App) -> Vec<LiveCell<MeterLevels>> {
        let bank = view.read(cx);
        bank.shared
            .slots
            .borrow()
            .iter()
            .map(|s| s.levels.clone())
            .collect()
    }

    /// Meter `key`'s integrated loudness for its readout (`None` clears it); `None` without
    /// [`MeterOptions::lufs`]. Write it from any thread; the readout repaints alone.
    pub fn lufs_cell(&self, key: MeterKey) -> Option<LiveCell<Option<f32>>> {
        let index = self.shared.index_of(key)?;
        let slots = self.shared.slots.borrow();
        Some(slots.get(index)?.lufs.as_ref()?.0.clone())
    }

    /// Set the hover readout's formatter, or turn the readout off with `None`. On by
    /// default with [`default_readout`]. Hovering a meter shows its readout in a
    /// [`LiveReadout`] tooltip that follows the value live: a level write repaints the bank
    /// and the tooltip, never the host. The formatter runs only when the readout changes at
    /// 0.1 dB.
    pub fn set_readout(&mut self, format: Option<ReadoutFormat>, cx: &mut Context<Self>) {
        *self.readout.borrow_mut() = format;
        self.tip
            .set_format(readout_format(self.readout.clone()), cx);
        cx.notify();
    }

    /// The meter under the pointer, if any.
    pub fn hovered(&self) -> Option<MeterKey> {
        self.shared.hover.get().map(|(key, _)| key)
    }

    /// Meter `key`'s levels as displayed at the last repaint.
    pub fn readout(&self, key: MeterKey) -> Option<MeterReadout> {
        let index = self.shared.index_of(key)?;
        let frames = self.frames.borrow();
        let frame = frames.get(index)?;
        Some(MeterReadout::from_frame(
            key,
            self.shared.options.mode,
            frame,
        ))
    }

    /// The hover tooltip's text while a meter is hovered and the readout is on.
    pub fn readout_text(view: &Entity<Self>, cx: &mut App) -> Option<SharedString> {
        let bank = view.read(cx);
        bank.hovered()?;
        bank.readout.borrow().as_ref()?;
        let tip = bank.tip.clone();
        Some(tip.text(cx))
    }

    /// Whether the last repaint asked for another frame: a release or a hold tick still
    /// moving. False once every meter is at rest (idle: no frames until new input).
    pub fn is_animating(&self) -> bool {
        self.layer.is_moving()
    }

    /// The live layer the meters paint in (its paint count, its view), for tests and budgets.
    pub fn layer(&self) -> &LiveLayer {
        &self.layer
    }

    /// Point the hover at meter `key` (`None`: no meter); repaints the bank alone when it
    /// changes.
    fn set_hover(
        &mut self,
        hover: Option<(MeterKey, gpui_kit::Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        if self.hovered() != hover.map(|(key, _)| key) {
            self.shared.hover.set(hover);
            cx.notify();
        }
    }

    /// Hover listeners' entry: points the bank's hover at `key` if it changed.
    fn hover_from(
        owner: &WeakEntity<Self>,
        hover: &Hover,
        key: Option<MeterKey>,
        position: gpui_kit::Point<Pixels>,
        cx: &mut App,
    ) {
        if hover.get().map(|(k, _)| k) == key {
            return;
        }
        if let Some(bank) = owner.upgrade() {
            bank.update(cx, |b, cx| b.set_hover(key.map(|k| (k, position)), cx));
        }
    }

    /// The readout's view while a meter is hovered and the readout is on.
    fn hover_tip(&self) -> Option<gpui_kit::AnyView> {
        self.readout.borrow().as_ref()?;
        self.hovered()?;
        Some(self.tip.view())
    }

    pub fn len(&self) -> usize {
        self.shared.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shared.len() == 0
    }

    /// Meter `key`'s channels as displayed at the last repaint.
    pub fn channel_states(&self, key: MeterKey) -> Option<[ChannelState; 2]> {
        let index = self.shared.index_of(key)?;
        self.shared.slots.borrow().get(index).map(|s| s.states)
    }

    /// Whether meter `key`'s clip latch is set.
    pub fn clipped(&self, key: MeterKey) -> bool {
        self.channel_states(key)
            .is_some_and(|s| s.iter().any(|c| c.clipped()))
    }

    /// Reset meter `key`'s clip latch, or every meter's with `None` (a user action; emits
    /// [`ClipReset`] when one was set).
    pub fn reset_clip(&mut self, key: Option<MeterKey>, cx: &mut Context<Self>) -> bool {
        let index = match key {
            Some(key) => match self.shared.index_of(key) {
                Some(index) => Some(index),
                None => return false,
            },
            None => None,
        };
        let reset = {
            let mut slots = self.shared.slots.borrow_mut();
            let mut states: Vec<[ChannelState; 2]> = slots.iter().map(|s| s.states).collect();
            let reset = reset_latches(&mut states, index);
            for (slot, s) in slots.iter_mut().zip(states) {
                slot.states = s;
            }
            reset
        };
        if reset {
            cx.emit(ClipReset);
            cx.notify();
        }
        reset
    }

    /// Register on the bus: `reset_clip` with a meter key (a number), or `null` (and
    /// `activate`) for all.
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(path, view, "meter-bank", Capabilities::ACTIVATE, window, cx);
        view.update(cx, |m, _| m.id = Some(id));
        id
    }

    fn route_reset(owner: &WeakEntity<Self>, key: MeterKey, window: &mut Window, cx: &mut App) {
        let Some(bank) = owner.upgrade() else { return };
        match bank.read(cx).id {
            Some(id) => {
                let action = Action {
                    name: SharedString::new_static(RESET_CLIP),
                    payload: Value::Num(key as f64),
                };
                ActionBus::dispatch(id, &action, Source::Pointer, window, cx).ok();
            }
            None => {
                bank.update(cx, |b, cx| b.reset_clip(Some(key), cx));
            }
        }
    }
}

/// Clear the clip latch of meter `index`, or of every meter with `None`. True when one was
/// set. Pure.
fn reset_latches(states: &mut [[ChannelState; 2]], index: Option<usize>) -> bool {
    let mut reset = false;
    for (i, channels) in states.iter_mut().enumerate() {
        if index.is_none_or(|n| n == i) {
            for s in channels.iter_mut() {
                reset |= s.clipped();
                s.reset_clip();
            }
        }
    }
    reset
}

impl Observe for MeterBank {
    type Snapshot = ControlSnapshot;
    /// `selected`: the keys of the meters whose latch is set; `checked`: whether any is.
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        let clipped: Vec<usize> = self
            .keys()
            .into_iter()
            .filter(|k| self.clipped(*k))
            .map(|k| k as usize)
            .collect();
        ControlSnapshot {
            checked: Some(!clipped.is_empty()),
            selected: Some(clipped.into()),
            ..Default::default()
        }
    }
}

impl Drive for MeterBank {
    type Action = Option<MeterKey>;
    type Output = ();
    fn decode(action: &Action) -> Result<Option<MeterKey>, ActionError> {
        if action.name.as_ref() == guiraffe_core::protocol::names::ACTIVATE {
            return Ok(None);
        }
        if action.name.as_ref() != RESET_CLIP {
            return Err(ActionError::Unsupported);
        }
        match &action.payload {
            Value::Null => Ok(None),
            Value::Num(n) if *n >= 0.0 && n.fract() == 0.0 => Ok(Some(*n as MeterKey)),
            _ => Err(ActionError::Invalid("meter key")),
        }
    }
    fn apply(
        &mut self,
        key: Option<MeterKey>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.reset_clip(key, cx);
        Ok(())
    }
}

impl Render for MeterBank {
    /// The meters' layout, input and scale; the per-frame work is the bank's live layer. The scale and LUFS
    /// readouts are views of their own, placed here and never rendered again.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        LivePublisher::ensure_attached(window, cx);
        let shared = self.shared.clone();
        // Rendering is rare (options, cells, placement, hover): repaint the layer with it.
        self.layer.wake(cx);
        let tip = self.hover_tip();
        let placed = shared.placed.borrow().clone();
        let side = self.scale_side.filter(|_| placed.is_none());
        let readouts = shared.options.lufs && placed.is_none();
        let bank = BankElement {
            options: shared.options.clone(),
            count: shared.len(),
            width: shared.width(),
            gap: BANK_GAP,
            owner: cx.weak_entity(),
            placed,
            painted: self.bars_bounds.clone(),
            hover: shared.hover.clone(),
            tip,
        }
        .with_overlay(self.layer.region());
        if side.is_none() && !readouts {
            // The common case: the meters alone, no wrapper.
            return bank.into_any_element();
        }
        let scale = side.map(|_| self.scale_view(cx));
        let o = &*shared.options;
        let vertical = o.orientation == Orientation::Vertical;
        let filled = |d: gpui_kit::Div| match (o.fill, vertical) {
            (false, _) => d,
            (true, true) => d.h_full(),
            (true, false) => d.w_full(),
        };
        // Meters and scale along one axis; the LUFS readouts after them on the other.
        let row = div()
            .flex()
            .gap(px(2.))
            .when(!vertical, |d| d.flex_col())
            .map(filled)
            .when(o.fill, |d| d.flex_1())
            .when(side == Some(ScaleSide::Start), |d| {
                d.children(scale.clone())
            })
            .child(bank)
            .when(side == Some(ScaleSide::End), |d| d.children(scale));
        let readouts = readouts.then(|| {
            div()
                .flex()
                .gap(px(BANK_GAP))
                .when(!vertical, |d| d.flex_col())
                .children(
                    shared
                        .slots
                        .borrow()
                        .iter()
                        .filter_map(|s| s.lufs.as_ref().map(|(_, label)| label.clone())),
                )
        });
        div()
            .flex()
            .gap(px(2.))
            .when(vertical, |d| d.flex_col())
            .map(filled)
            .child(row)
            .children(readouts)
            .into_any_element()
    }
}

/// The bank's live layer: advances every meter at the frame's time and paints them, side by
/// side in the layer's bounds or at their placed cells. One layer, whatever the count.
struct BankPainter {
    shared: Rc<BankShared>,
    frames: Rc<std::cell::RefCell<Vec<Frame>>>,
    /// The bars' colours resolved for the current theme.
    colors: Option<(GuiraffeTheme, LevelColors)>,
    owner: WeakEntity<MeterBank>,
    tip: LiveReadout<Option<MeterReadout>>,
    readout: Rc<std::cell::RefCell<Option<ReadoutFormat>>>,
}

impl BankPainter {
    /// Returns whether a release or hold tick still moves (the layer then asks for frames).
    fn paint(&mut self, f: &crate::LiveFrame<'_>, window: &mut Window, cx: &mut App) -> bool {
        let shared = self.shared.clone();
        let now = cx
            .background_executor()
            .now()
            .saturating_duration_since(shared.epoch)
            .as_secs_f64();
        let mut animating = false;
        // Allocates only on the frame a latch lights.
        let mut latched: Vec<MeterKey> = Vec::new();
        {
            let mut frames = self.frames.borrow_mut();
            frames.clear();
            let keys = shared.keys.borrow();
            for (slot, key) in shared.slots.borrow_mut().iter_mut().zip(keys.iter()) {
                let was = slot.states.iter().any(|c| c.clipped());
                let (frame, moving) = slot.advance(&shared.options, now);
                if !was && slot.states.iter().any(|c| c.clipped()) {
                    latched.push(*key);
                }
                frames.push(frame);
                animating |= moving;
            }
        }
        if !latched.is_empty()
            && let Some(bank) = self.owner.upgrade()
        {
            bank.update(cx, |_, cx| {
                for key in latched {
                    cx.emit(ClipLatched { key });
                }
            });
        }
        if shared.hover.get().is_some() && self.readout.borrow().is_some() {
            self.tip.wake(cx);
        }
        let theme = GuiraffeTheme::global(cx);
        let colors = match &self.colors {
            Some((seen, colors)) if seen == theme => *colors,
            _ => {
                let colors = LevelColors::resolve(theme, &shared.bar);
                self.colors = Some((theme.clone(), colors));
                colors
            }
        };
        let frames = self.frames.borrow();
        let bar = &*shared.bar;
        if let Some(placed) = shared.placed.borrow().as_ref() {
            placed.paint_each(window, |i, bounds, window| {
                let Some(frame) = frames.get(i) else { return };
                // Each meter in a paint layer of its own, patched into last frame.
                window.paint_layer(bounds, |window| {
                    paint_meter(bounds, bar, &colors, frame, window)
                });
            });
            return animating;
        }
        let bounds = f.bounds;
        let vertical = shared.options.orientation == Orientation::Vertical;
        let width = shared.width();
        let step = width + BANK_GAP;
        for (i, frame) in frames.iter().enumerate() {
            let offset = i as f32 * step;
            let meter = if vertical {
                Bounds::new(
                    bounds.origin + point(px(offset), px(0.)),
                    size(px(width), bounds.size.height),
                )
            } else {
                Bounds::new(
                    bounds.origin + point(px(0.), px(offset)),
                    size(bounds.size.width, px(width)),
                )
            };
            window.paint_layer(meter, |window| {
                paint_meter(meter, bar, &colors, frame, window)
            });
        }
        animating
    }
}

/// All of a bank's meters as one element.
struct BankElement {
    options: Rc<MeterOptions>,
    count: usize,
    width: f32,
    gap: f32,
    owner: WeakEntity<MeterBank>,
    /// Placed cells: paint each where it was drawn, take no room here.
    placed: Option<Fused>,
    /// Where the meters were painted side by side.
    painted: Rc<Cell<Option<Bounds<Pixels>>>>,
    hover: Hover,
    /// The hover readout's tooltip, while a meter is hovered.
    tip: Option<gpui_kit::AnyView>,
}

/// Depth of a meter's clip area from its top (vertical) or right end (horizontal).
pub const CLIP_AREA: f32 = 12.0;

/// The meter under the bank-local point `(x, y)`, and its distance from the meter's far
/// end (its top, or its right end when horizontal). Pure.
fn bank_meter_at(
    (x, y): (f32, f32),
    count: usize,
    width: f32,
    gap: f32,
    length: f32,
    orientation: Orientation,
) -> Option<(usize, f32)> {
    let (across, along) = match orientation {
        Orientation::Vertical => (x, y),
        Orientation::Horizontal => (y, length - x),
    };
    if !(0.0..=length).contains(&along) || across < 0.0 {
        return None;
    }
    let step = width + gap;
    let index = (across / step) as usize;
    (index < count && across - index as f32 * step <= width).then_some((index, along))
}

/// The meter under the bank-local point `(x, y)` (the hover readout's target), if any. Pure.
pub fn bank_meter_hit(
    point: (f32, f32),
    count: usize,
    width: f32,
    gap: f32,
    length: f32,
    orientation: Orientation,
) -> Option<usize> {
    bank_meter_at(point, count, width, gap, length, orientation).map(|(i, _)| i)
}

/// The meter whose clip area holds the bank-local point `(x, y)`, if any. Pure.
pub fn bank_clip_hit(
    point: (f32, f32),
    count: usize,
    width: f32,
    gap: f32,
    length: f32,
    orientation: Orientation,
) -> Option<usize> {
    bank_meter_at(point, count, width, gap, length, orientation)
        .and_then(|(i, along)| (along <= CLIP_AREA).then_some(i))
}

impl IntoElement for BankElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for BankElement {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if self.placed.is_some() {
            let style = Style {
                position: gpui_kit::Position::Absolute,
                size: size(px(0.).into(), px(0.).into()),
                ..Style::default()
            };
            return (window.request_layout(style, [], cx), ());
        }
        let n = self.count as f32;
        let extent = n * self.width + (n - 1.0).max(0.0) * self.gap;
        let length: Length = if self.options.fill {
            relative(1.).into()
        } else {
            px(self.options.length).into()
        };
        let style = Style {
            size: if self.options.orientation == Orientation::Vertical {
                size(px(extent).into(), length)
            } else {
                size(length, px(extent).into())
            },
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        // The hover readout: a window tooltip over the hovered meter, repainted alone.
        if let (Some(view), Some((_, mouse_position))) = (self.tip.take(), self.hover.get()) {
            let hover = self.hover.clone();
            window.set_tooltip(gpui_kit::AnyTooltip {
                view,
                mouse_position,
                check_visible_and_update: Rc::new(move |_, _, _| hover.get().is_some()),
            });
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        // The meters are painted by the bank's live layer, over this element.
        if self.placed.is_some() {
            return;
        }
        self.painted.set(Some(bounds));
        // A click in a meter's clip area resets that meter (one listener for the bank).
        let owner = self.owner.clone();
        let (count, width, gap) = (self.count, self.width, self.gap);
        // The laid-out length, which is the parent's when the bank fills it.
        let orientation = self.options.orientation;
        let length = f32::from(match orientation {
            Orientation::Vertical => bounds.size.height,
            Orientation::Horizontal => bounds.size.width,
        });
        window.on_mouse_event(move |e: &gpui_kit::MouseDownEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !bounds.contains(&e.position)
            {
                return;
            }
            let local = (
                f32::from(e.position.x - bounds.origin.x),
                f32::from(e.position.y - bounds.origin.y),
            );
            if let Some(index) = bank_clip_hit(local, count, width, gap, length, orientation)
                && let Some(key) = owner
                    .upgrade()
                    .and_then(|bank| bank.read(cx).shared.keys.borrow().get(index).copied())
            {
                MeterBank::route_reset(&owner, key, window, cx);
            }
        });
        // The hover readout follows the meter under the pointer.
        let owner = self.owner.clone();
        let hover = self.hover.clone();
        window.on_mouse_event(move |e: &gpui_kit::MouseMoveEvent, phase, _, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble {
                return;
            }
            let local = (
                f32::from(e.position.x - bounds.origin.x),
                f32::from(e.position.y - bounds.origin.y),
            );
            let index = bounds
                .contains(&e.position)
                .then(|| bank_meter_hit(local, count, width, gap, length, orientation))
                .flatten();
            let key = index.and_then(|i| {
                let bank = owner.upgrade()?;
                bank.read(cx).shared.keys.borrow().get(i).copied()
            });
            MeterBank::hover_from(&owner, &hover, key, e.position, cx);
        });
    }
}

/// A placed bank's cells ([`MeterBank::cells`]): cheap to clone, kept by the host and used in
/// its renders without reading the bank (so a bank repaint never renders the host).
#[derive(Clone)]
pub struct MeterCells {
    placed: Fused,
    options: Rc<MeterOptions>,
    width: f32,
    owner: WeakEntity<MeterBank>,
    hover: Hover,
}

impl MeterCells {
    /// Meter `key`'s cell: an element the host places anywhere. It takes the meter's size
    /// (its thickness across, `MeterOptions::length` along, or the parent's length when
    /// filling) and paints nothing itself; the bank paints the meter there. A click in its
    /// clip area resets that meter's latch. Draw each cell in one place at a time.
    pub fn cell(&self, key: MeterKey) -> MeterBankCell {
        MeterBankCell {
            cells: self.clone(),
            key,
        }
    }

    pub fn len(&self) -> usize {
        self.placed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }
}

/// One placed meter of a [`MeterBank`] (see [`MeterCells::cell`]).
pub struct MeterBankCell {
    cells: MeterCells,
    key: MeterKey,
}

impl IntoElement for MeterBankCell {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for MeterBankCell {
    type RequestLayoutState = ();
    type PrepaintState = Option<gpui_kit::Hitbox>;
    fn id(&self) -> Option<ElementId> {
        Some(self.cells.placed.cell_id(self.key))
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let o = &self.cells.options;
        let across: Length = px(self.cells.width).into();
        let along: Length = if o.fill {
            relative(1.).into()
        } else {
            px(o.length).into()
        };
        let style = Style {
            size: if o.orientation == Orientation::Vertical {
                size(across, along)
            } else {
                size(along, across)
            },
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Option<gpui_kit::Hitbox> {
        let global_id = global_id?;
        self.cells.placed.index_of(self.key)?;
        self.cells
            .placed
            .record(self.key, global_id, bounds, window);
        Some(window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal))
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Option<gpui_kit::Hitbox>,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(hitbox) = hitbox.take() else {
            return;
        };
        let hover_box = hitbox.clone();
        // A click in the clip area resets this meter, through the bank.
        let owner = self.cells.owner.clone();
        let key = self.key;
        let orientation = self.cells.options.orientation;
        window.on_mouse_event(move |e: &gpui_kit::MouseDownEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !hitbox.is_hovered(window)
            {
                return;
            }
            if cell_clip_hit(bounds, (e.position.x, e.position.y), orientation) {
                MeterBank::route_reset(&owner, key, window, cx);
            }
        });
        // The hover readout: this cell takes the hover when the pointer is over it and
        // gives it up when it leaves.
        let owner = self.cells.owner.clone();
        let hover = self.cells.hover.clone();
        window.on_mouse_event(move |e: &gpui_kit::MouseMoveEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Bubble {
                return;
            }
            let current = hover.get().map(|(k, _)| k);
            if hover_box.is_hovered(window) {
                MeterBank::hover_from(&owner, &hover, Some(key), e.position, cx);
            } else if current == Some(key) {
                MeterBank::hover_from(&owner, &hover, None, e.position, cx);
            }
        });
    }
}

/// Whether the window point `(x, y)` is in the clip area of a meter cell at `bounds`. Pure.
fn cell_clip_hit(
    bounds: Bounds<Pixels>,
    (x, y): (Pixels, Pixels),
    orientation: Orientation,
) -> bool {
    let local = (
        f32::from(x - bounds.origin.x),
        f32::from(y - bounds.origin.y),
    );
    let (width, length) = match orientation {
        Orientation::Vertical => (bounds.size.width, bounds.size.height),
        Orientation::Horizontal => (bounds.size.height, bounds.size.width),
    };
    bank_clip_hit(
        local,
        1,
        f32::from(width),
        0.0,
        f32::from(length),
        orientation,
    )
    .is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_zones_clear_3_to_1_on_their_well_in_both_schemes() {
        use crate::level_bar::{LEVEL_INK_CONTRAST, level_well, zone_color};
        for scheme in [guiraffe_core::Scheme::Light, guiraffe_core::Scheme::Dark] {
            let theme = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let options = MeterOptions::default();
            let well = level_well(&theme, &options.level_bar());
            assert_eq!(
                well,
                theme.surfaces().sunken,
                "the default well is the sunken surface"
            );
            for zone in &options.zones {
                let ink = zone_color(&theme, zone, well);
                assert!(
                    ink.contrast(well) >= LEVEL_INK_CONTRAST,
                    "{scheme:?} {:?}: {:.2}:1",
                    zone.color,
                    ink.contrast(well)
                );
            }
            let clip = zone_color(
                &theme,
                &LevelZone::new(f32::INFINITY, options.clip_color),
                well,
            );
            assert!(clip.contrast(well) >= LEVEL_INK_CONTRAST, "{scheme:?} clip");
        }
    }

    #[test]
    fn a_meter_channel_is_a_level_bar_reading() {
        let o = MeterOptions::stereo();
        let mut states = [ChannelState::default(); 2];
        let input = MeterLevels::stereo(Level::new(-6.0, -12.0), Level::new(1.0, -3.0));
        let (frame, moving) = advance(input, true, &mut states, &o, 0.0);
        assert!(moving);
        assert_eq!(frame.channels, 2);
        assert_eq!(
            frame.readings[0],
            LevelReading::new(-6.0)
                .secondary(-12.0)
                .marker(-6.0)
                .latched(true),
            "the clip latch lights both lanes"
        );
        let bar = o.level_bar();
        assert_eq!((bar.min, bar.max, bar.from_end), (-60.0, 6.0, false));
        // No new write: the peak falls and the RMS stays.
        let (frame, _) = advance(input, false, &mut states, &o, 0.5);
        assert_eq!(frame.readings[0].value, -18.0);
        assert_eq!(frame.readings[0].secondary, Some(-12.0));
        // Gain reduction fills from the far end over its range.
        let gr = MeterOptions::default().gain_reduction(12.0);
        let (frame, _) = advance(
            MeterLevels::gain_reduction(4.0),
            true,
            &mut states,
            &gr,
            1.0,
        );
        assert_eq!(frame.channels, 1);
        assert_eq!(frame.readings[0], LevelReading::new(4.0));
        let bar = gr.level_bar();
        assert_eq!((bar.min, bar.max, bar.from_end), (0.0, 12.0, true));
    }

    #[test]
    fn meter_levels_round_trip_through_their_words() {
        let levels = MeterLevels {
            channels: [Level::new(-6.0, -12.0), Level::SILENT],
            gain_reduction: 3.5,
        };
        let mut words = [0u64; 3];
        levels.encode(&mut words);
        assert_eq!(MeterLevels::decode(&words), levels);
    }

    use super::*;

    fn b() -> Ballistics {
        Ballistics::default()
    }

    #[test]
    fn the_peak_falls_at_its_rate_and_rises_at_once() {
        let s = ChannelState::default().advance(Level::new(-6.0, -12.0), 0.0, -60.0, &b());
        assert_eq!(s.peak_at(0.0, &b()), -6.0);
        assert_eq!(s.peak_at(0.5, &b()), -18.0, "24 dB/s");
        let s = s.advance(Level::new(-20.0, -30.0), 0.5, -60.0, &b());
        assert_eq!(
            s.peak_at(0.5, &b()),
            -18.0,
            "a lower input doesn't pull it down"
        );
        let s = s.advance(Level::new(-3.0, -10.0), 0.6, -60.0, &b());
        assert_eq!(s.peak_at(0.6, &b()), -3.0);
        assert_eq!(s.rms, -10.0, "rms follows the input");
    }

    #[test]
    fn hold_stays_then_falls() {
        let s = ChannelState::default().advance(Level::new(-6.0, -12.0), 0.0, -60.0, &b());
        assert_eq!(s.hold_at(1.0, &b()), -6.0, "held for 1.5 s");
        assert_eq!(s.hold_at(2.5, &b()), -18.0, "then 12 dB/s");
        let s = s.advance(Level::new(-30.0, -40.0), 2.0, -60.0, &b());
        assert_eq!(
            s.hold_at(2.0, &b()),
            -12.0,
            "a lower input doesn't reset the hold"
        );
    }

    #[test]
    fn decay_is_independent_of_frame_rate() {
        // A burst at 0..0.2 s, then silence, sampled at 30, 60, 144 and 240 Hz.
        let input = |t: f64| {
            if t < 0.2 {
                Level::new(-3.0 - t as f32 * 10.0, -9.0)
            } else {
                Level::SILENT
            }
        };
        let run = |hz: f64| {
            let mut s = ChannelState::default();
            let mut t = 0.0;
            let mut probes = Vec::new();
            for probe in [0.5, 1.0, 2.0, 3.0] {
                while t < probe {
                    s = s.advance(input(t), t, -60.0, &b());
                    t += 1.0 / hz;
                }
                probes.push((s.peak_at(probe, &b()), s.hold_at(probe, &b())));
            }
            probes
        };
        let reference = run(240.0);
        for hz in [30.0, 60.0, 144.0] {
            for ((p, h), (rp, rh)) in run(hz).iter().zip(&reference) {
                // The burst's top is sampled at slightly different times per rate; after
                // it, the curves are the same lines.
                assert!(
                    (p - rp).abs() < 0.5 && (h - rh).abs() < 0.5,
                    "{hz} Hz: {p} {h} vs {rp} {rh}"
                );
            }
        }
    }

    #[test]
    fn the_clip_latch_holds_until_reset() {
        let mut s = ChannelState::default().advance(Level::new(0.5, -3.0), 0.0, -60.0, &b());
        assert!(s.clipped());
        s = s.advance(Level::new(-30.0, -40.0), 5.0, -60.0, &b());
        assert!(s.clipped(), "latched");
        s.reset_clip();
        assert!(!s.clipped());
    }

    #[test]
    fn bank_clicks_hit_the_clip_area_of_one_meter() {
        let hit = |p| bank_clip_hit(p, 4, 10.0, 6.0, 160.0, Orientation::Vertical);
        assert_eq!(hit((5.0, 4.0)), Some(0));
        assert_eq!(hit((20.0, 11.0)), Some(1));
        assert_eq!(hit((13.0, 4.0)), None, "the gap between meters");
        assert_eq!(hit((5.0, 40.0)), None, "below the clip area");
        assert_eq!(hit((70.0, 4.0)), None, "past the last meter");
        let h = |p| bank_clip_hit(p, 2, 10.0, 6.0, 160.0, Orientation::Horizontal);
        assert_eq!(h((155.0, 20.0)), Some(1), "the right end of the second row");
        assert_eq!(h((20.0, 20.0)), None);
    }

    #[test]
    fn a_cells_clip_area_is_its_far_end() {
        let bounds = Bounds::new(point(px(100.), px(50.)), size(px(22.), px(80.)));
        let hit = |x: f32, y: f32| cell_clip_hit(bounds, (px(x), px(y)), Orientation::Vertical);
        assert!(hit(105., 55.), "the top of a vertical cell");
        assert!(hit(121., 61.));
        assert!(!hit(105., 90.), "the middle");
        assert!(!hit(95., 55.), "left of it");
        let wide = Bounds::new(point(px(0.), px(0.)), size(px(80.), px(6.)));
        let h = |x: f32, y: f32| cell_clip_hit(wide, (px(x), px(y)), Orientation::Horizontal);
        assert!(h(75., 3.), "the right end of a horizontal cell");
        assert!(!h(10., 3.));
    }

    #[test]
    fn attack_rises_at_its_rate_then_releases() {
        // 20 dB in 0.1 s up, 20 dB in 1 s down.
        let b = Ballistics::default().with_times(0.1, 1.0);
        assert_eq!((b.attack_db_per_s, b.fall_db_per_s), (200.0, 20.0));
        let s = ChannelState::default().advance(Level::new(-20.0, -30.0), 0.0, -60.0, &b);
        assert_eq!(s.peak_at(0.0, &b), -60.0, "a rise starts at the floor");
        assert!((s.peak_at(0.1, &b) - -40.0).abs() < 1e-4, "200 dB/s");
        assert!(
            (s.peak_at(0.2, &b) - -20.0).abs() < 1e-4,
            "reaches the input"
        );
        assert!(
            (s.peak_at(0.7, &b) - -30.0).abs() < 1e-4,
            "then releases at 20 dB/s"
        );
        assert_eq!(
            s.hold_at(0.0, &b),
            -20.0,
            "the hold tick marks the peak at once"
        );
        // A louder input mid-rise rises on from where the bar is.
        let s = s.advance(Level::new(-6.0, -10.0), 0.1, -60.0, &b);
        assert!((s.peak_at(0.1, &b) - -40.0).abs() < 1e-4);
        assert!((s.peak_at(0.27, &b) - -6.0).abs() < 1e-3);
        // Zero times are instant.
        let i = Ballistics::default().with_times(0.0, 0.0);
        assert!(i.attack_db_per_s.is_infinite() && i.fall_db_per_s.is_infinite());
    }

    #[test]
    fn attack_is_independent_of_frame_rate() {
        let b = Ballistics::default().with_times(0.3, 1.5);
        let run = |hz: f64| {
            // A steady -12 dB tone for 0.5 s, then silence, sampled at `hz`.
            let input = |t: f64| {
                if t < 0.5 {
                    Level::new(-12.0, -18.0)
                } else {
                    Level::SILENT
                }
            };
            let mut s = ChannelState::default();
            let mut t = 0.0;
            let mut probes = Vec::new();
            for probe in [0.1, 0.3, 0.45, 1.0, 2.0] {
                while t <= probe {
                    s = s.advance(input(t), t, -60.0, &b);
                    t += 1.0 / hz;
                }
                probes.push(s.peak_at(probe, &b));
            }
            probes
        };
        let reference = run(240.0);
        for hz in [30.0, 60.0, 144.0] {
            for (p, r) in run(hz).iter().zip(&reference) {
                assert!((p - r).abs() < 0.6, "{hz} Hz: {p} vs {r}");
            }
        }
    }

    #[test]
    fn the_release_ends_and_the_meter_goes_idle() {
        let o = MeterOptions::default();
        let b = o.ballistics;
        let s = ChannelState::default().advance(Level::new(-6.0, -12.0), 0.0, o.floor_db, &b);
        assert!(s.animating(0.5, o.floor_db, &b));
        // The bar reaches -60 at 54/24 s; the tick holds 1.5 s then falls 54 dB at 12 dB/s.
        assert!(
            s.animating(5.9, o.floor_db, &b),
            "the hold tick still falls"
        );
        assert!(!s.animating(6.01, o.floor_db, &b), "idle: nothing moves");
        let mut states = [ChannelState::default(); 2];
        let input = MeterLevels::mono(Level::new(-6.0, -12.0));
        let (_, moving) = advance(input, true, &mut states, &o, 0.0);
        assert!(moving);
        let (_, moving) = advance(input, false, &mut states, &o, 7.0);
        assert!(!moving, "no new input: the bank stops asking for frames");
    }

    #[test]
    fn readouts_format_only_what_changed() {
        let r = MeterReadout {
            key: 0,
            channels: 1,
            mode: MeterMode::Level,
            level: [-12.34, f32::NEG_INFINITY],
            rms: [-20.0, f32::NEG_INFINITY],
            peak: [-6.0, f32::NEG_INFINITY],
            clipped: false,
        };
        assert_eq!(default_readout(&r).as_ref(), "-12.3 dB · peak -6.0");
        let stereo = MeterReadout {
            channels: 2,
            level: [-12.0, f32::NEG_INFINITY],
            peak: [-3.0, -9.5],
            clipped: true,
            ..r
        };
        assert_eq!(
            default_readout(&stereo).as_ref(),
            "L -12.0 R -inf dB · peak -3.0 / -9.5 · clip"
        );
        let gr = MeterReadout {
            mode: MeterMode::GainReduction { range_db: 12.0 },
            level: [4.0, 0.0],
            ..r
        };
        assert_eq!(default_readout(&gr).as_ref(), "GR 4.0 dB");
        let nudged = MeterReadout {
            level: [-12.31, f32::NEG_INFINITY],
            ..r
        };
        assert_eq!(
            r.quantised(),
            nudged.quantised(),
            "0.01 dB doesn't reformat"
        );
    }

    #[test]
    fn hovering_hits_the_whole_meter() {
        let hit = |p| bank_meter_hit(p, 4, 10.0, 6.0, 160.0, Orientation::Vertical);
        assert_eq!(hit((5.0, 100.0)), Some(0));
        assert_eq!(hit((20.0, 150.0)), Some(1));
        assert_eq!(hit((13.0, 100.0)), None, "the gap");
        assert_eq!(hit((5.0, 170.0)), None, "past the end");
        let h = |p| bank_meter_hit(p, 2, 10.0, 6.0, 160.0, Orientation::Horizontal);
        assert_eq!(h((20.0, 20.0)), Some(1));
    }

    #[test]
    fn zones_and_units() {
        let o = MeterOptions::default();
        assert_eq!(o.zone(-20.0), ColorName::Green);
        assert_eq!(o.zone(-3.0), ColorName::Orange);
        assert_eq!(o.zone(0.0), ColorName::Red, "at clip");
        assert_eq!(o.unit(-60.0), 0.0);
        assert_eq!(o.unit(6.0), 1.0);
        assert_eq!(o.unit(f32::NEG_INFINITY), 0.0);
        assert!((o.unit(-27.0) - 0.5).abs() < 1e-6);
        assert!((db(1.0)).abs() < 1e-6);
        assert!((db(0.5) + 6.0206).abs() < 1e-3);
    }
}
